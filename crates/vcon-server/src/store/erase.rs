// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Erasing one party's data from a live vCon: the rewrite of the current
//! version with the party's parts as a placeholder, and the destruction of
//! every older version's data key, in one commit, as a purge destroys it
//! (website/content/docs/per-party-erasure.md).

use std::io::{Read, Write};

use uuid::Uuid;

use super::between::{self, Between};
use super::{
    Caller, State, Store, StoreError, Tx, VersionId, added, commit, form_name, io, kept, state,
    version_row,
};
use crate::audit::chain::Detail;
use crate::audit::{Action, Actor, Entry};
use crate::backend::{NewVersion, ObjectError, UsageChange};
use crate::clock::nanos;
use crate::erasure::{self, Refusal, Request};
use crate::{envelope, holds};

/// The parts of a vCon that a request would erase and that are shared
/// with another party: the request is refused unless it allows them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shared {
    pub dialog: Vec<usize>,
    /// Sessions of a 0.5.0 vCon.
    pub sessions: Vec<usize>,
    /// Events of a 0.5.0 vCon.
    pub events: Vec<usize>,
    pub analysis: Vec<usize>,
    pub attachments: Vec<usize>,
}

/// Why an erasure was refused or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EraseError {
    /// A refusal or failure any Store call has.
    Store(StoreError),
    /// The uuid is under a legal hold.
    UnderHold,
    /// The current version has no party at that index.
    PartyNotFound,
    /// A dialog, session, event, analysis or attachment the erasure would
    /// touch is shared with another party.
    PartyShared(Shared),
    /// The vCon cannot be rewritten: it is not one JSON object, or it has
    /// an `amended` member (`amended_from` in a vCon of 0.5.0).
    Unsupported,
    /// The party at the index is not the one the erasure being run again
    /// erased: its fingerprint is not the record's ([`Store::reapply_erasure`]).
    NotTheParty,
}

impl From<StoreError> for EraseError {
    fn from(error: StoreError) -> EraseError {
        EraseError::Store(error)
    }
}

/// Whether a uuid is live, as a restored data directory holds it
/// ([`Store::look`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// No version of the uuid was ever stored here.
    Absent,
    /// The uuid was deleted, or purged.
    Deleted,
    /// The uuid is live, at this current version.
    Live(VersionId),
}

/// The party at an index of a live vCon's version ([`Store::look_party`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartyAt {
    /// The vCon is signed or encrypted: its parties are not read here, and
    /// an erasure refuses it.
    Sealed,
    /// The body is not one JSON object, or has no party at the index.
    NotFound,
    /// The party is `{}`, as an erasure leaves it.
    Erased,
    /// A party, with its fingerprint under the tenant's key of now.
    Present { fingerprint: String },
}

/// What an erasure did: indices and counts only, never content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Erasure {
    /// The version now current: the new one, or the current one when
    /// there was nothing left to erase.
    pub version: VersionId,
    pub party: usize,
    pub dialog: Vec<usize>,
    /// The sessions of a 0.5.0 vCon that lost members.
    pub sessions: Vec<usize>,
    /// The events of a 0.5.0 vCon that were taken out, by their index in
    /// the version erased from.
    pub events: Vec<usize>,
    pub analysis: Vec<usize>,
    pub attachments: Vec<usize>,
    pub not_attributed_analysis: Vec<usize>,
    pub not_attributed_attachments: Vec<usize>,
    /// Erased dialogs that had a `url`: the files stay where they are.
    pub external: Vec<usize>,
    /// Whether the vCon's `subject` was erased.
    pub subject: bool,
    /// Whether a `subject` stays, which the request did not ask to erase.
    pub subject_kept: bool,
    /// How many older versions were destroyed.
    pub versions_purged: u64,
}

impl Store {
    /// Erases the request's party of the current version of `uuid`, if it is
    /// `if_match`, unsigned and unencrypted, and the uuid is live and not
    /// under a legal hold: the new version is the current one with the
    /// party's parts removed (`crate::erasure`), takes the replaced
    /// version's store time, and every other version of the uuid is
    /// deleted with its wrapped data key in the same commit. The audit log
    /// gets one `purge` for each version destroyed, then one
    /// `erase_party`; a refusal is recorded too. No storage quota refuses
    /// it: the one version left takes the place of every other, and a
    /// tenant that is full must be able to erase. `limit` bounds the
    /// inflated size of a gzipped body.
    ///
    /// An erasure with nothing left to erase writes nothing and answers
    /// with the current version, still recorded.
    ///
    /// The record of an erasure that changed the vCon states the
    /// fingerprint of the party it erased ([`erasure::fingerprint`]),
    /// under the tenant's key of the time. An erasure that was asked to
    /// erase the subject or to make times coarse has one more record for
    /// each, `erase_subject` and `coarsen_times`, with the same target and
    /// version: a restore from an earlier backup brings those back too.
    ///
    /// # Errors
    ///
    /// An [`EraseError`] naming the refusal; the catalog is unchanged
    /// unless the error comes from the cleaning after the commit.
    pub fn erase_party(
        &self,
        who: &Caller,
        uuid: Uuid,
        if_match: VersionId,
        request: Request,
        limit: u64,
    ) -> Result<Erasure, EraseError> {
        self.erase(Actor::Key(who.key), uuid, if_match, request, None, limit)
    }

    /// Runs again, as the actor `restore`, an erasure that a restore from
    /// an earlier backup undid: [`Store::erase_party`] of `request` of
    /// `uuid` at `if_match`, with the same refusals, and refused with
    /// [`EraseError::NotTheParty`] when `fingerprint`, the one the
    /// erasure's record states, is not that of the party now at the index.
    /// With no fingerprint (a record written before there was one) the
    /// party at the index is taken to be the one meant.
    ///
    /// # Errors
    ///
    /// An [`EraseError`] naming the refusal, as [`Store::erase_party`].
    pub fn reapply_erasure(
        &self,
        uuid: Uuid,
        if_match: VersionId,
        request: Request,
        fingerprint: Option<&str>,
        limit: u64,
    ) -> Result<Erasure, EraseError> {
        self.erase(Actor::Restore, uuid, if_match, request, fingerprint, limit)
    }

    /// Whether `uuid` is live, and at which version, read and recorded
    /// nowhere.
    ///
    /// # Errors
    ///
    /// A [`StoreError`] when the catalog cannot be read.
    pub fn look(&self, uuid: Uuid) -> Result<Look, StoreError> {
        self.read(|tx| {
            Ok(match state(tx, uuid)? {
                State::Absent => Look::Absent,
                State::Gone => Look::Deleted,
                State::Live(current) => Look::Live(current),
            })
        })
    }

    /// The party at index `party` of version `version` of `uuid`, read
    /// and recorded nowhere, with its fingerprint under the tenant's key
    /// of now. `limit` bounds the inflated size of a gzipped body.
    ///
    /// # Errors
    ///
    /// A [`StoreError`] when the catalog or the version cannot be read.
    pub fn look_party(
        &self,
        uuid: Uuid,
        version: VersionId,
        party: usize,
        limit: u64,
    ) -> Result<PartyAt, StoreError> {
        let Some(plain) = self.plain(uuid, version, limit)? else {
            return Ok(PartyAt::Sealed);
        };
        Ok(match erasure::party_text(&plain, party) {
            Err(_) => PartyAt::NotFound,
            Ok(text) if erasure::is_placeholder(text) => PartyAt::Erased,
            Ok(text) => PartyAt::Present {
                fingerprint: self.fingerprint(text)?,
            },
        })
    }

    /// Whether `request` would still change version `version` of `uuid`:
    /// what an erasure after a restore has to do for a party that is
    /// already `{}`, but whose `subject` or exact times came back. Read and
    /// recorded nowhere.
    ///
    /// # Errors
    ///
    /// A [`StoreError`] when the catalog or the version cannot be read.
    pub fn erasure_left(
        &self,
        uuid: Uuid,
        version: VersionId,
        request: Request,
        limit: u64,
    ) -> Result<bool, StoreError> {
        let request = Request {
            shared: true,
            ..request
        };
        Ok(self.plain(uuid, version, limit)?.is_some_and(|plain| {
            erasure::erase_party(&plain, request, self.clock.now()).is_ok_and(|done| done.changed)
        }))
    }

    /// The JSON body of version `version` of `uuid`; None when it is signed
    /// or encrypted. `limit` bounds the inflated size of a gzipped body.
    fn plain(
        &self,
        uuid: Uuid,
        version: VersionId,
        limit: u64,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        let read = self.read(|tx| {
            let row = version_row(tx, version)?;
            (row.form == vcon::Form::Unsigned)
                .then(|| {
                    self.open_version(uuid, version, &row)
                        .map(|body| (body, row.gzip))
                })
                .transpose()
        })?;
        read.map(|(sealed, gzip)| {
            if gzip {
                inflate(&sealed, limit)
            } else {
                Ok(sealed)
            }
        })
        .transpose()
    }

    /// The fingerprint of `party`, a party's JSON text, under the tenant's
    /// key of now.
    fn fingerprint(&self, party: &str) -> Result<String, StoreError> {
        let key = envelope::fingerprint_key(&self.tenant_key).map_err(|_| StoreError::Io)?;
        erasure::fingerprint(&key, party).ok_or(StoreError::Damaged)
    }

    /// [`Store::erase_party`] as `actor`, refused when `expect` is not the
    /// fingerprint of the party at the index.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "one transaction protocol, kept whole beside replace"
    )]
    fn erase(
        &self,
        actor: Actor,
        uuid: Uuid,
        if_match: VersionId,
        request: Request,
        expect: Option<&str>,
        limit: u64,
    ) -> Result<Erasure, EraseError> {
        let party = request.party;
        let entry = |status, version| Entry {
            actor,
            action: Action::EraseParty,
            target: Some(format!("{uuid}/{party}")),
            version,
            status,
        };
        let key_id = self.tenant_key.id();
        let version = VersionId::generate();
        // Why the state does not allow this erasure, if it does not.
        let refusal = |tx: &mut Tx| -> Result<Option<(u16, EraseError)>, StoreError> {
            Ok(match state(tx, uuid)? {
                State::Absent => Some((404, StoreError::NotFound.into())),
                State::Gone => Some((410, StoreError::Gone.into())),
                State::Live(current) if version_row(tx, current)?.form != vcon::Form::Unsigned => {
                    Some((409, StoreError::Immutable.into()))
                }
                State::Live(current) if current != if_match => {
                    Some((412, StoreError::PreconditionFailed.into()))
                }
                State::Live(_) if tx.live_clock(uuid)?.is_some_and(|clock| clock.held) => {
                    Some((409, EraseError::UnderHold))
                }
                State::Live(_) => None,
            })
        };

        // Read the current version outside any write lock. It is `if_match`
        // and versions never change, so what is read stays right as long
        // as the first transaction below finds it still current.
        let read = self.read(|tx| {
            if let Some(refused) = refusal(tx)? {
                return Ok(Err(refused));
            }
            let row = version_row(tx, if_match)?;
            let stored_at = tx.live_clock(uuid)?.ok_or(StoreError::Damaged)?.stored_at;
            Ok(Ok((
                self.open_version(uuid, if_match, &row)?,
                row.gzip,
                stored_at,
            )))
        })?;
        let (sealed, gzip, stored_at) = match read {
            Ok(read) => read,
            Err((status, error)) => return Err(self.refused(&entry(status, None), error)),
        };
        let plain = if gzip {
            inflate(&sealed, limit)?
        } else {
            sealed
        };

        // The party the record names, before anything about the rest of
        // the vCon is said: a party that is not found is the erasure's
        // refusal below.
        if let Some(expected) = expect
            && let Ok(text) = erasure::party_text(&plain, party)
            && (erasure::is_placeholder(text) || self.fingerprint(text)? != expected)
        {
            return Err(self.refused(&entry(409, None), EraseError::NotTheParty));
        }
        let erased = match erasure::erase_party(&plain, request, self.clock.now()) {
            Ok(erased) => erased,
            Err(refusal) => {
                let (status, error) = match refusal {
                    Refusal::NotAnObject | Refusal::Amended => (422, EraseError::Unsupported),
                    Refusal::PartyNotFound => (404, EraseError::PartyNotFound),
                    Refusal::Shared {
                        dialog,
                        sessions,
                        events,
                        analysis,
                        attachments,
                    } => (
                        409,
                        EraseError::PartyShared(Shared {
                            dialog,
                            sessions,
                            events,
                            analysis,
                            attachments,
                        }),
                    ),
                };
                return Err(self.refused(&entry(status, None), error));
            }
        };
        // The fingerprint of the party erased, for the record; none when
        // it was already `{}`.
        let fingerprint = erased
            .party
            .clone()
            .map(|span| {
                std::str::from_utf8(&plain[span])
                    .map_err(|_| StoreError::Damaged)
                    .and_then(|text| self.fingerprint(text))
            })
            .transpose()?;
        let detail = Detail {
            fingerprint: fingerprint.as_deref(),
            ..Detail::NONE
        };
        let report = |version, purged| Erasure {
            version,
            party,
            dialog: erased.dialog.clone(),
            sessions: erased.sessions.clone(),
            events: erased.events.clone(),
            analysis: erased.analysis.clone(),
            attachments: erased.attachments.clone(),
            not_attributed_analysis: erased.not_attributed_analysis.clone(),
            not_attributed_attachments: erased.not_attributed_attachments.clone(),
            external: erased.external.clone(),
            subject: erased.subject,
            subject_kept: erased.subject_kept,
            versions_purged: purged,
        };
        if !erased.changed {
            // Nothing left to erase: recorded, and nothing written.
            let mut tx = self.catalog.immediate()?;
            if let Some((status, error)) = refusal(&mut tx)? {
                self.record(&mut tx, &entry(status, None))?;
                commit(tx)?;
                return Err(error);
            }
            self.record_with(&mut tx, &entry(200, Some(if_match)), detail)?;
            self.record_asked(&mut tx, &entry(200, Some(if_match)), request)?;
            commit(tx)?;
            return Ok(report(if_match, 0));
        }
        let body = if gzip {
            deflate(&erased.body)?
        } else {
            erased.body.clone()
        };
        let size = u64::try_from(body.len()).map_err(io)?;

        {
            let mut tx = self.catalog.immediate()?;
            let next = match refusal(&mut tx)? {
                None => self
                    .wrap(&mut tx, key_id)?
                    .ok_or((503, StoreError::LimitReached.into())),
                Some(refused) => Err(refused),
            };
            let wrap = match next {
                Ok(wrap) => wrap,
                Err((status, error)) => {
                    self.record(&mut tx, &entry(status, None))?;
                    commit(tx)?;
                    return Err(error);
                }
            };
            tx.add_pending(version, nanos(self.clock.now()))?;
            self.begin_write(tx, key_id, wrap)?;
        }
        self.begun();

        let wrapped = self.write_version(uuid, version, &body)?;
        self.pause();

        let unknown = std::cell::Cell::new(false);
        let committed = (|| -> Result<Vec<(VersionId, bool)>, EraseError> {
            let mut tx = self.catalog.immediate()?;
            let mine = tx.drop_pending(version)?;
            if let Some((status, error)) = refusal(&mut tx)? {
                self.record(&mut tx, &entry(status, None))?;
                commit(tx)?;
                return Err(error);
            }
            if !mine {
                // As in `replace`: recovery removed the object.
                self.record(&mut tx, &entry(500, None))?;
                commit(tx)?;
                return Err(StoreError::Io.into());
            }
            tx.insert_counted_version(
                &NewVersion {
                    version,
                    uuid,
                    form: form_name(vcon::Form::Unsigned),
                    gzip,
                    size: i64::try_from(body.len()).map_err(io)?,
                    stored_at,
                    key: key_id,
                    wrapped: &wrapped,
                },
                added(size, 0)?,
            )?;
            tx.set_current(uuid, version)?;
            // Every other version of the uuid goes, with its wrapped key:
            // a pack file that held one is listed to be rewritten without
            // it, as a purge lists it.
            let mut gone = Vec::new();
            let mut files = Vec::new();
            for old in tx.kept(uuid)? {
                if old.version == version {
                    continue;
                }
                let packed = tx
                    .version_row(old.version)?
                    .and_then(|row| row.place)
                    .map(|place| place.file);
                if let Some(file) = packed
                    && !files.contains(&file)
                {
                    files.push(file);
                    tx.add_purge_pending(file)?;
                }
                let freed = tx
                    .delete_version_sized(old.version)?
                    .ok_or(StoreError::Damaged)?;
                tx.add_usage(UsageChange {
                    bytes: -i64::try_from(freed).map_err(|_| StoreError::Damaged)?,
                    versions: -1,
                    vcons: 0,
                })?;
                self.record(
                    &mut tx,
                    &Entry {
                        actor,
                        action: Action::Purge,
                        target: Some(uuid.to_string()),
                        version: Some(old.version),
                        status: 200,
                    },
                )?;
                gone.push((old.version, packed.is_some()));
            }
            self.record_with(&mut tx, &entry(200, Some(version)), detail)?;
            self.record_asked(&mut tx, &entry(200, Some(version)), request)?;
            kept(tx.commit(), &unknown)?;
            Ok(gone)
        })();
        self.drop_unless_kept(committed.is_err(), unknown.get(), version);
        let gone = committed?;

        // After the commit no wrapped key of an old version is left: what
        // follows removes ciphertext that no key opens, as a purge does.
        for &(old, packed) in &gone {
            if packed {
                continue;
            }
            match self.objects.remove(old) {
                Ok(()) | Err(ObjectError::Missing) => {}
                Err(e) => return Err(io(e).into()),
            }
        }
        holds::finishing(|| {
            self.finish_purges_until(&Between::new(&between::never))?;
            self.checkpoint_after_purge(&Between::new(&between::never))
        })?;
        Ok(report(version, gone.len() as u64))
    }

    /// Records beside `done`, the record of an erasure, what else its
    /// request asked for.
    fn record_asked(&self, tx: &mut Tx, done: &Entry, request: Request) -> Result<(), StoreError> {
        for (asked, action) in [
            (request.subject, Action::EraseSubject),
            (request.coarse_times, Action::CoarsenTimes),
        ] {
            if asked {
                self.record(
                    tx,
                    &Entry {
                        action,
                        ..done.clone()
                    },
                )?;
            }
        }
        Ok(())
    }

    /// Records a refusal in a transaction of its own and answers `error`,
    /// or the failure to record it.
    fn refused(&self, entry: &Entry, error: EraseError) -> EraseError {
        let recorded = (|| {
            let mut tx = self.catalog.immediate()?;
            self.record(&mut tx, entry)?;
            commit(tx)
        })();
        match recorded {
            Ok(()) => error,
            Err(failure) => failure.into(),
        }
    }
}

/// `sealed` inflated, at most `limit` bytes.
fn inflate(sealed: &[u8], limit: u64) -> Result<Vec<u8>, StoreError> {
    let mut plain = Vec::new();
    flate2::read::MultiGzDecoder::new(sealed)
        .take(limit.saturating_add(1))
        .read_to_end(&mut plain)
        .map_err(|_| StoreError::Damaged)?;
    // A body was stored within the same limit; one past it is damage.
    if plain.len() as u64 > limit {
        return Err(StoreError::Damaged);
    }
    Ok(plain)
}

/// `plain` gzipped.
fn deflate(plain: &[u8]) -> Result<Vec<u8>, StoreError> {
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(plain).map_err(io)?;
    z.finish().map_err(io)
}
