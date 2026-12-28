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
    ANY_ROOM, Caller, Room, State, Store, StoreError, Tx, VersionId, added, commit, form_name, io,
    kept, state, version_row,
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

/// What an erasure is asked: by whom, and of which version of which vCon.
#[derive(Debug, Clone, Copy)]
struct Wanted {
    actor: Actor,
    uuid: Uuid,
    if_match: VersionId,
    request: Request,
}

impl Wanted {
    fn entry(&self, status: u16, version: Option<VersionId>) -> Entry {
        Entry {
            actor: self.actor,
            action: Action::EraseParty,
            target: Some(format!("{}/{}", self.uuid, self.request.party)),
            version,
            status,
        }
    }

    /// Why the state does not allow this erasure, with the status recorded
    /// for it; None when it does.
    fn refusal(&self, tx: &mut Tx) -> Result<Option<(u16, EraseError)>, StoreError> {
        Ok(match state(tx, self.uuid)? {
            State::Absent => Some((404, StoreError::NotFound.into())),
            State::Gone => Some((410, StoreError::Gone.into())),
            State::Live(current) if version_row(tx, current)?.form != vcon::Form::Unsigned => {
                Some((409, StoreError::Immutable.into()))
            }
            State::Live(current) if current != self.if_match => {
                Some((412, StoreError::PreconditionFailed.into()))
            }
            State::Live(_) if tx.live_clock(self.uuid)?.is_some_and(|clock| clock.held) => {
                Some((409, EraseError::UnderHold))
            }
            State::Live(_) => None,
        })
    }
}

/// A vCon read for an erasure ([`Store::to_erase`]), as it is stored.
pub(crate) struct ToErase {
    wanted: Wanted,
    body: Vec<u8>,
    gzip: bool,
    stored_at: i64,
}

/// An erasure worked out and not yet written ([`Store::rewrite`]), or why
/// it is refused or failed, with the status to record.
pub(crate) struct Rewritten {
    wanted: Wanted,
    gzip: bool,
    stored_at: i64,
    made: Result<Made, Box<(u16, EraseError)>>,
}

struct Made {
    /// What the answer says, with the version erased from until there is a
    /// new one.
    done: Erasure,
    /// The new version's body; None when there was nothing left to erase.
    body: Option<Vec<u8>>,
    /// The fingerprint of the party erased, for the record; None when it
    /// was already `{}`.
    fingerprint: Option<String>,
}

impl Store {
    /// Erases the request's party of the current version of `uuid`, if it is
    /// `if_match`, unsigned and unencrypted, and the uuid is live and not
    /// under a legal hold: the new version is the current one with the
    /// party's parts removed (`crate::erasure`), takes the replaced
    /// version's store time, and every other version of the uuid is
    /// deleted with its wrapped data key in the same commit. The audit log
    /// gets one `purge` for each version destroyed, then one
    /// `erase_party`; a refusal is recorded too, and so is an erasure that
    /// the storage or a damaged vCon made fail. No storage quota refuses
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
    /// An [`EraseError`] naming the refusal; the catalog is unchanged. A
    /// failure of the catalog itself is answered and not recorded.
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
    /// fingerprint of the party at the index: its three steps, one after
    /// the other.
    fn erase(
        &self,
        actor: Actor,
        uuid: Uuid,
        if_match: VersionId,
        request: Request,
        expect: Option<&str>,
        limit: u64,
    ) -> Result<Erasure, EraseError> {
        let read = self.to_erase(actor, uuid, if_match, request, ANY_ROOM)?;
        self.write_erasure(self.rewrite(read, expect, limit))
    }

    /// The first step of an erasure: the version `if_match` of `uuid`, read
    /// if the state allows the erasure and there is `room` for its body. It
    /// waits for the catalog and for the storage. A refusal is recorded, and
    /// so is a version that cannot be read.
    ///
    /// It holds no write lock. The version is current and versions never
    /// change, so what is read stays right as long as the last step finds it
    /// still current.
    pub(crate) fn to_erase(
        &self,
        actor: Actor,
        uuid: Uuid,
        if_match: VersionId,
        request: Request,
        room: Room<'_>,
    ) -> Result<ToErase, EraseError> {
        let wanted = Wanted {
            actor,
            uuid,
            if_match,
            request,
        };
        let read = self
            .read(|tx| {
                if let Some(refused) = wanted.refusal(tx)? {
                    return Ok(Err(refused));
                }
                let row = version_row(tx, if_match)?;
                let stored_at = tx.live_clock(uuid)?.ok_or(StoreError::Damaged)?.stored_at;
                if !room(row.size) {
                    return Ok(Err((503, StoreError::NoRoom.into())));
                }
                Ok(self
                    .open_version(uuid, if_match, &row)
                    .map(|body| ToErase {
                        wanted,
                        body,
                        gzip: row.gzip,
                        stored_at,
                    })
                    .map_err(failure))
            })
            .or_else(|error| match error {
                StoreError::Damaged => Ok(Err(failure(error))),
                error => Err(error),
            })?;
        read.map_err(|(status, error)| self.refused(&wanted.entry(status, None), error))
    }

    /// The second step of an erasure: the new body, of a vCon that inflates
    /// to `limit` bytes at most. It is work for a CPU with several copies of
    /// the vCon in memory, and it waits for nothing. A refusal is left for
    /// the last step to record and answer, and so is a body that does not
    /// inflate.
    pub(crate) fn rewrite(&self, read: ToErase, expect: Option<&str>, limit: u64) -> Rewritten {
        let ToErase {
            wanted,
            body,
            gzip,
            stored_at,
        } = read;
        let plain = if gzip {
            inflate(&body, limit).map_err(|error| Box::new(failure(error)))
        } else {
            Ok(body)
        };
        Rewritten {
            wanted,
            gzip,
            stored_at,
            made: plain.and_then(|plain| self.made(&wanted, &plain, gzip, expect)),
        }
    }

    fn made(
        &self,
        wanted: &Wanted,
        plain: &[u8],
        gzip: bool,
        expect: Option<&str>,
    ) -> Result<Made, Box<(u16, EraseError)>> {
        let party = wanted.request.party;
        // The party the record names, before anything about the rest of
        // the vCon is said: a party that is not found is the erasure's
        // refusal below.
        if let Some(expected) = expect
            && let Ok(text) = erasure::party_text(plain, party)
            && (erasure::is_placeholder(text)
                || self.fingerprint(text).map_err(failure)? != expected)
        {
            return Err(Box::new((409, EraseError::NotTheParty)));
        }
        let erased = match erasure::erase_party(plain, wanted.request, self.clock.now()) {
            Ok(erased) => erased,
            Err(refusal) => {
                return Err(Box::new(match refusal {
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
                }));
            }
        };
        let fingerprint = erased
            .party
            .map(|span| {
                std::str::from_utf8(&plain[span])
                    .map_err(|_| StoreError::Damaged)
                    .and_then(|text| self.fingerprint(text))
            })
            .transpose()
            .map_err(failure)?;
        let body = match (erased.changed, gzip) {
            (false, _) => None,
            (true, true) => Some(deflate(&erased.body).map_err(failure)?),
            (true, false) => Some(erased.body),
        };
        Ok(Made {
            done: Erasure {
                version: wanted.if_match,
                party,
                dialog: erased.dialog,
                sessions: erased.sessions,
                events: erased.events,
                analysis: erased.analysis,
                attachments: erased.attachments,
                not_attributed_analysis: erased.not_attributed_analysis,
                not_attributed_attachments: erased.not_attributed_attachments,
                external: erased.external,
                subject: erased.subject,
                subject_kept: erased.subject_kept,
                versions_purged: 0,
            },
            body,
            fingerprint,
        })
    }

    /// The last step of an erasure: the new version is stored and every
    /// other one destroyed, if the state still allows it, and what was done
    /// or refused is recorded. It waits for the catalog and for the storage.
    #[allow(
        clippy::too_many_lines,
        reason = "one transaction protocol, kept whole beside replace"
    )]
    pub(crate) fn write_erasure(&self, rewritten: Rewritten) -> Result<Erasure, EraseError> {
        let Rewritten {
            wanted,
            gzip,
            stored_at,
            made,
        } = rewritten;
        let Wanted {
            actor,
            uuid,
            if_match,
            request,
        } = wanted;
        let Made {
            done,
            body,
            fingerprint,
        } = made.map_err(|refused| {
            let (status, error) = *refused;
            self.refused(&wanted.entry(status, None), error)
        })?;
        let detail = Detail {
            fingerprint: fingerprint.as_deref(),
            ..Detail::NONE
        };
        let Some(body) = body else {
            // Nothing left to erase: recorded, and nothing written.
            let mut tx = self.catalog.immediate()?;
            if let Some((status, error)) = wanted.refusal(&mut tx)? {
                self.record(&mut tx, &wanted.entry(status, None))?;
                commit(tx)?;
                return Err(error);
            }
            let entry = wanted.entry(200, Some(if_match));
            self.record_with(&mut tx, &entry, detail)?;
            self.record_asked(&mut tx, &entry, request)?;
            commit(tx)?;
            return Ok(done);
        };
        let size = u64::try_from(body.len()).map_err(io)?;
        let key_id = self.tenant_key.id();
        let version = VersionId::generate();

        {
            let mut tx = self.catalog.immediate()?;
            let next = match wanted.refusal(&mut tx)? {
                None => self
                    .wrap(&mut tx, key_id)?
                    .ok_or((503, StoreError::LimitReached.into())),
                Some(refused) => Err(refused),
            };
            let wrap = match next {
                Ok(wrap) => wrap,
                Err((status, error)) => {
                    self.record(&mut tx, &wanted.entry(status, None))?;
                    commit(tx)?;
                    return Err(error);
                }
            };
            tx.add_pending(version, nanos(self.clock.now()))?;
            self.begin_write(tx, key_id, wrap)?;
        }
        self.begun();

        let wrapped = self.write_version(uuid, version, &body).map_err(|error| {
            let (status, error) = failure(error);
            self.refused(&wanted.entry(status, None), error)
        })?;
        self.pause();

        let unknown = std::cell::Cell::new(false);
        let committed = (|| -> Result<Vec<(VersionId, bool)>, EraseError> {
            let mut tx = self.catalog.immediate()?;
            let mine = tx.drop_pending(version)?;
            if let Some((status, error)) = wanted.refusal(&mut tx)? {
                self.record(&mut tx, &wanted.entry(status, None))?;
                commit(tx)?;
                return Err(error);
            }
            if !mine {
                // As in `replace`: recovery removed the object.
                self.record(&mut tx, &wanted.entry(500, None))?;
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
            let entry = wanted.entry(200, Some(version));
            self.record_with(&mut tx, &entry, detail)?;
            self.record_asked(&mut tx, &entry, request)?;
            kept(tx.commit(), &unknown)?;
            Ok(gone)
        })();
        self.drop_unless_kept(committed.is_err(), unknown.get(), version);
        let gone = committed?;

        // The erasure is done and recorded, whatever becomes of its cleaning:
        // a failure answered here would have the client send it again.
        if let Err(error) = self.clean_after(&gone) {
            tracing::warn!(
                ?error,
                "an erasure is done, and the cleaning after it is not: the next purge or start ends it"
            );
        }
        Ok(Erasure {
            version,
            versions_purged: gone.len() as u64,
            ..done
        })
    }

    /// The cleaning after an erasure's commit, which left no wrapped key of
    /// the versions in `gone`, packed or not: it removes ciphertext that no
    /// key opens, as a purge does. After an object that cannot be removed it
    /// goes on with the others.
    fn clean_after(&self, gone: &[(VersionId, bool)]) -> Result<(), StoreError> {
        let mut removed = Ok(());
        for &(old, packed) in gone {
            if packed {
                continue;
            }
            match self.objects.remove(old) {
                Ok(()) | Err(ObjectError::Missing) => {}
                Err(e) => removed = Err(io(e)),
            }
        }
        holds::finishing(|| {
            self.finish_purges_until(&Between::new(&between::never))?;
            self.checkpoint_after_purge(&Between::new(&between::never))
        })?;
        removed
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

/// A failure of the storage or of what is stored, with the status it is
/// recorded and answered with.
fn failure(error: StoreError) -> (u16, EraseError) {
    let status = match error {
        StoreError::DirectoryFull => 507,
        _ => 500,
    };
    (status, error.into())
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
