// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The walk that finds a person (person.rs holds the rule for what counts
//! as one) in every version the tenant keeps: live, replaced or deleted,
//! whatever its consent record says. It is for a legal key; access decides
//! who holds one.
//!
//! One call lists the next versions in the order they were stored, in one
//! short transaction, then opens and looks into one after the other outside
//! any. One last transaction says what each version found is by then (a
//! version purged since is dropped), records the call and what it found,
//! and commits. Only then is the answer returned.
//!
//! A version stored while the walk goes on has a later time, so the walk
//! comes to it: a write reads the clock after it has the tenant's lock, in
//! either catalog, and only a clock that is set back hides one. An erasure is the exception. It puts a new version at the
//! time of the one it replaces, where the walk has been. So a listed version
//! that is gone by the end of the call is looked for under its time, and the
//! one that took its place is looked into ([`Store::follow`]). If that one
//! is gone too, the answer names it.

use std::io::Read as _;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::list::rfc3339;
use super::{Caller, KeptVersion, Store, StoreError, commit};
use crate::audit::chain::Detail;
use crate::audit::{Action, Actor, Entry};
use crate::backend::{CatalogTx, KeptRow};
use crate::clock::{from_nanos, nanos};
use crate::envelope;
use crate::erasure::{self, Refusal};
use crate::ids::VersionId;
use crate::person::{Person, Seen, Sure};

/// Where one call ends, and the next goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// The most versions one call looks at.
    pub versions: u32,
    /// The most bytes one call opens; the last one may pass it.
    pub bytes: u64,
    /// The longest one call looks.
    pub time: Duration,
    /// The most versions one call finds.
    pub hits: usize,
    /// The largest vCon, inflated, that is looked into.
    pub inflated: u64,
}

impl Bounds {
    /// The bounds of every call, for vCons of at most `inflated` bytes.
    #[must_use]
    pub const fn new(inflated: u64) -> Bounds {
        Bounds {
            versions: 10_000,
            bytes: 1 << 30,
            time: Duration::from_secs(10),
            hits: 500,
            inflated,
        }
    }
}

/// The last version a call looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    stored_at: i64,
    version: VersionId,
}

impl Place {
    /// The place `Display` wrote, or None for any other text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Place> {
        let bytes: [u8; 24] = URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()?;
        let (at, version) = bytes.split_at(8);
        Some(Place {
            stored_at: i64::from_be_bytes(at.try_into().ok()?),
            version: VersionId(version.try_into().ok()?),
        })
    }
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut bytes = [0; 24];
        bytes[..8].copy_from_slice(&self.stored_at.to_be_bytes());
        bytes[8..].copy_from_slice(&self.version.0);
        f.write_str(&URL_SAFE_NO_PAD.encode(bytes))
    }
}

/// What a version is of its uuid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// What a read answers.
    Live,
    /// Replaced, and kept.
    Old,
    /// Its uuid is deleted.
    Deleted,
}

impl Standing {
    fn name(self) -> &'static str {
        match self {
            Standing::Live => "live",
            Standing::Old => "old",
            Standing::Deleted => "deleted",
        }
    }
}

/// A version the person is in, or may be in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub uuid: Uuid,
    pub version: VersionId,
    pub stored_at: OffsetDateTime,
    pub signed: bool,
    pub standing: Standing,
    /// Whether its uuid is under a legal hold.
    pub held: bool,
    pub seen: Seen,
}

/// Why a version was not looked into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeftOut {
    /// It is encrypted for somebody else.
    Encrypted,
    /// It is larger, or has more values, than is looked into.
    TooLarge,
    /// Its object did not open.
    Damaged,
    /// It is no vCon that can be read.
    NotAVcon,
    /// It was rewritten during the call, and again when the call looked at
    /// what took its place.
    Changed,
}

impl LeftOut {
    const ALL: [LeftOut; 5] = [
        LeftOut::Encrypted,
        LeftOut::TooLarge,
        LeftOut::Damaged,
        LeftOut::NotAVcon,
        LeftOut::Changed,
    ];

    fn name(self) -> &'static str {
        match self {
            LeftOut::Encrypted => "encrypted",
            LeftOut::TooLarge => "too_large",
            LeftOut::Damaged => "damaged",
            LeftOut::NotAVcon => "not_a_vcon",
            LeftOut::Changed => "changed",
        }
    }
}

/// What one call found, and what it did not look into.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Walked {
    pub found: Vec<Found>,
    /// The versions looked at, those left out included.
    pub looked_at: u64,
    pub left_out: Vec<(LeftOut, Uuid, VersionId)>,
    pub recordings_without_text: u64,
    pub files: u64,
    pub elsewhere: u64,
    /// Where the next call goes on; None at the end.
    pub next: Option<Place>,
}

impl Walked {
    /// The answer, without a number, an address or a name. `mark` is of who
    /// was looked for ([`Store::person_mark`]).
    #[must_use]
    pub fn to_json(&self, mark: &str) -> Value {
        let left_out: Map<String, Value> = LeftOut::ALL
            .into_iter()
            .map(|why| {
                let of: Vec<Value> = self
                    .left_out
                    .iter()
                    .filter(|(reason, ..)| *reason == why)
                    .map(|(_, uuid, version)| {
                        json!({"uuid": uuid.to_string(), "version": version.to_string()})
                    })
                    .collect();
                (why.name().to_owned(), of.into())
            })
            .collect();
        json!({
            "found": self.found.iter().map(Found::to_json).collect::<Vec<_>>(),
            "looked_at": self.looked_at,
            "not_looked_into": left_out,
            "recordings_without_text": self.recordings_without_text,
            "files": self.files,
            "elsewhere": self.elsewhere,
            "next": self.next.map(|place| format!("{place}.{mark}")),
        })
    }

    /// What the audit log says of the call, as its record's target.
    fn summary(&self) -> String {
        let count = |sure| {
            self.found
                .iter()
                .filter(|f| f.seen.sure() == Some(sure))
                .count()
        };
        format!(
            "certain={} possible={} mentioned={} looked_at={} left_out={} more={}",
            count(Sure::Certain),
            count(Sure::Possible),
            count(Sure::Mentioned),
            self.looked_at,
            self.left_out.len(),
            self.next.is_some(),
        )
    }
}

impl Found {
    fn to_json(&self) -> Value {
        json!({
            "uuid": self.uuid.to_string(),
            "version": self.version.to_string(),
            "state": self.standing.name(),
            "stored_at": rfc3339(self.stored_at),
            "form": if self.signed { "signed" } else { "unsigned" },
            "held": self.held,
            "match": self.seen.sure(),
            "parties": self.seen.parties,
            "more_parties": self.seen.more_parties,
            "mentioned": self.seen.mentioned,
            "not_attributed": self.seen.not_attributed,
        })
    }
}

/// What a look into one body gave.
enum Look {
    Seen(Seen),
    LeftOut(LeftOut),
}

/// One call on its way: what it found so far, and the listed versions that
/// were gone when it came to them.
pub(super) struct Walk {
    pub(super) walked: Walked,
    gone: Vec<Gone>,
    deadline: OffsetDateTime,
}

/// A version that was listed and is gone.
#[derive(Clone, Copy)]
struct Gone {
    uuid: Uuid,
    version: VersionId,
    stored_at: i64,
}

/// The version that took the place of `gone`, with its time; None when it
/// was purged.
fn successor(tx: &mut dyn CatalogTx, gone: Gone) -> Result<Option<KeptRow>, StoreError> {
    let kept = tx.kept(gone.uuid)?;
    Ok(kept
        .into_iter()
        .find(|row| row.stored_at == gone.stored_at && row.version != gone.version))
}

/// Looks for `person` in `body`, as it is stored. `stop` says when the call
/// has no more time.
fn look(
    body: Vec<u8>,
    kept: &KeptVersion,
    person: &Person,
    limit: u64,
    stop: &dyn Fn() -> bool,
) -> Look {
    let body = Zeroizing::new(body);
    let inflated;
    let bytes: &[u8] = if kept.gzip {
        let mut out = Zeroizing::new(Vec::new());
        let mut reader =
            flate2::read::GzDecoder::new(body.as_slice()).take(limit.saturating_add(1));
        if reader.read_to_end(&mut out).is_err() {
            return Look::LeftOut(LeftOut::NotAVcon);
        }
        inflated = out;
        &inflated
    } else {
        &body
    };
    if u64::try_from(bytes.len()).map_or(true, |n| n > limit) {
        return Look::LeftOut(LeftOut::TooLarge);
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Look::LeftOut(LeftOut::NotAVcon);
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(vcon) = crate::masked::readable(text) else {
        let fits = vcon::read::json_memory(text.as_bytes(), vcon::read::MAX_JSON_MEMORY).is_some();
        return Look::LeftOut(if fits {
            LeftOut::NotAVcon
        } else {
            LeftOut::TooLarge
        });
    };
    let mut seen = person.look(&vcon);
    if kept.live {
        let signed = kept.form == vcon::Form::Signed.as_str();
        let parties: Vec<usize> = seen.parties.iter().map(|party| party.party).collect();
        let answers = if signed {
            Vec::new()
        } else {
            erasure::erasable(text, &parties, stop)
        };
        let mut answers = answers.into_iter();
        for party in &mut seen.parties {
            party.erase = Some(match answers.next() {
                _ if signed => "signed",
                Some(Ok(())) => "ready",
                Some(Err(Refusal::Shared { .. })) => "shared",
                Some(Err(_)) => "unsupported",
                None => "unknown",
            });
        }
    }
    Look::Seen(seen)
}

impl Store {
    /// The keyed fingerprint of `text`, which is JSON.
    fn person_fingerprint(&self, text: &str) -> Result<String, StoreError> {
        let key = envelope::fingerprint_key(&self.tenant_key).map_err(|_| StoreError::Io)?;
        erasure::fingerprint(&key, text).ok_or(StoreError::Io)
    }

    /// A short keyed mark of who is looked for: the place where a run goes
    /// on carries it, so that it is no place of a run for somebody else. It
    /// shares nothing with the fingerprint in the audit log.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`] when the key cannot be derived.
    pub fn person_mark(&self, person: &Person) -> Result<String, StoreError> {
        let text = serde_json::json!({ "person_mark": person.asked() }).to_string();
        let mut mark = self.person_fingerprint(&text)?;
        // The key's id, a colon, and the start of the HMAC.
        Ok(mark.split_off(17).chars().take(16).collect())
    }

    /// Looks for `person` in the versions kept, from `after` on, up to one
    /// of `bounds`. The call is recorded with a keyed fingerprint of what
    /// was asked and what it found in numbers, and each version found has a
    /// record of its own.
    ///
    /// # Errors
    ///
    /// [`StoreError::AuditFailed`] when the records cannot be kept, so that
    /// nothing is answered; another error when the catalog or the storage
    /// fails.
    pub fn person_find(
        &self,
        who: &Caller,
        person: &Person,
        after: Option<Place>,
        bounds: &Bounds,
    ) -> Result<Walked, StoreError> {
        let fingerprint = self.person_fingerprint(&person.asked())?;
        let detail = Detail {
            fingerprint: Some(&fingerprint),
            ..Detail::NONE
        };
        let entry = |target, status| Entry {
            actor: Actor::Key(who.key),
            action: Action::PersonFind,
            target,
            version: None,
            status,
        };
        let walked = self.walk(person, after, bounds).and_then(|mut walk| {
            self.follow(&mut walk, person, bounds)?;
            Ok(walk.walked)
        });
        match walked {
            Ok(walked) => self.settle(who, walked, detail, entry),
            Err(error) => {
                let mut tx = self.catalog.immediate()?;
                self.record_with(&mut tx, &entry(None, 500), detail)?;
                commit(tx)?;
                Err(error)
            }
        }
    }

    /// Lists and looks, without a record.
    pub(super) fn walk(
        &self,
        person: &Person,
        after: Option<Place>,
        bounds: &Bounds,
    ) -> Result<Walk, StoreError> {
        let kept = self.kept_after(after.map(|p| (p.stored_at, p.version)), bounds.versions)?;
        let more = kept.len() >= usize::try_from(bounds.versions).unwrap_or(usize::MAX);
        // From here on: a long list is no reason to look at one version alone.
        let longest = time::Duration::try_from(bounds.time).unwrap_or(time::Duration::MAX);
        let mut walk = Walk {
            walked: Walked::default(),
            gone: Vec::new(),
            deadline: self.clock.now().saturating_add(longest),
        };
        let mut opened = 0u64;
        let last = kept.len().saturating_sub(1);
        for (at, kept) in kept.iter().enumerate() {
            walk.walked.looked_at += 1;
            if !self.take_in(&mut walk, kept, person, bounds)? {
                walk.gone.push(Gone {
                    uuid: kept.uuid,
                    version: kept.version,
                    stored_at: kept.stored_at,
                });
            }
            opened = opened.saturating_add(u64::try_from(kept.size).unwrap_or(0));
            let full = opened >= bounds.bytes
                || walk.walked.found.len() >= bounds.hits
                || self.clock.now() >= walk.deadline;
            if (full && at < last) || (at == last && more) {
                walk.walked.next = Some(Place {
                    stored_at: kept.stored_at,
                    version: kept.version,
                });
                break;
            }
        }
        Ok(walk)
    }

    /// Looks into what took the place of each listed version that is gone
    /// by now: one that could not be opened, and one that was found.
    pub(super) fn follow(
        &self,
        walk: &mut Walk,
        person: &Person,
        bounds: &Bounds,
    ) -> Result<(), StoreError> {
        let mut gone = std::mem::take(&mut walk.gone);
        let unopened = gone.len();
        let (lost, next) = self.read(|tx| {
            let mut lost = Vec::new();
            for found in &walk.walked.found {
                if !tx.has_version(found.version, found.uuid)? {
                    lost.push(Gone {
                        uuid: found.uuid,
                        version: found.version,
                        stored_at: nanos(found.stored_at),
                    });
                }
            }
            let mut next = Vec::new();
            for &gone in gone.iter().chain(&lost) {
                let Some(row) = successor(tx.as_mut(), gone)? else {
                    next.push(None);
                    continue;
                };
                let version = tx.version_row(row.version)?.ok_or(StoreError::Damaged)?;
                let current = tx.vcon_row(gone.uuid)?;
                next.push(Some(KeptVersion {
                    version: row.version,
                    uuid: gone.uuid,
                    form: version.form,
                    gzip: version.gzip,
                    size: i64::try_from(version.size).map_err(|_| StoreError::Damaged)?,
                    stored_at: row.stored_at,
                    live: current
                        .is_some_and(|c| c.deleted_at.is_none() && c.current == Some(row.version)),
                    wrapped: version.wrapped,
                    place: version.place,
                }));
            }
            Ok((lost, next))
        })?;
        walk.walked
            .found
            .retain(|found| !lost.iter().any(|gone| gone.version == found.version));
        gone.extend(lost);
        for (at, next) in next.into_iter().enumerate() {
            match next {
                // It was purged, and never looked at.
                None if at < unopened => walk.walked.looked_at -= 1,
                None => {}
                Some(kept) => {
                    let taken = self.take_in(walk, &kept, person, bounds)?;
                    if !taken {
                        walk.walked
                            .left_out
                            .push((LeftOut::Changed, kept.uuid, kept.version));
                    }
                }
            }
        }
        Ok(())
    }

    /// Looks into `kept` and adds what it saw to `walk`; false when the
    /// version is gone.
    fn take_in(
        &self,
        walk: &mut Walk,
        kept: &KeptVersion,
        person: &Person,
        bounds: &Bounds,
    ) -> Result<bool, StoreError> {
        let Walk {
            walked, deadline, ..
        } = walk;
        if kept.form == vcon::Form::Encrypted.as_str() {
            walked
                .left_out
                .push((LeftOut::Encrypted, kept.uuid, kept.version));
            return Ok(true);
        }
        let stop = || self.clock.now() >= *deadline;
        match self.look_into(kept, person, bounds.inflated, &stop)? {
            None => return Ok(false),
            Some(Look::LeftOut(why)) => walked.left_out.push((why, kept.uuid, kept.version)),
            Some(Look::Seen(seen)) => {
                walked.recordings_without_text += seen.recordings_without_text;
                walked.files += seen.files;
                walked.elsewhere += seen.elsewhere;
                if seen.sure().is_some() {
                    walked.found.push(Found {
                        uuid: kept.uuid,
                        version: kept.version,
                        stored_at: from_nanos(kept.stored_at).ok_or(StoreError::Damaged)?,
                        signed: kept.form == vcon::Form::Signed.as_str(),
                        standing: Standing::Live,
                        held: false,
                        seen,
                    });
                }
            }
        }
        Ok(true)
    }

    /// Opens one version and looks into it; None when it was purged since
    /// it was listed. A storage that fails ends the call: its versions are
    /// not damaged, and the next try may read them.
    fn look_into(
        &self,
        kept: &KeptVersion,
        person: &Person,
        limit: u64,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<Look>, StoreError> {
        let body = match self.sealed_of(kept) {
            Ok(None) => return Ok(None),
            Ok(Some(sealed)) => self.open_sealed(kept, &sealed),
            Err(error) => Err(error),
        };
        match body {
            Ok(body) => Ok(Some(look(body, kept, person, limit, stop))),
            Err(StoreError::Damaged) => Ok(Some(Look::LeftOut(LeftOut::Damaged))),
            Err(error) => Err(error),
        }
    }

    /// [`Store::settle`] of a call that found `walked`.
    #[cfg(test)]
    pub(super) fn settle_for_test(
        &self,
        who: &Caller,
        walked: Walked,
    ) -> Result<Walked, StoreError> {
        self.settle(who, walked, Detail::NONE, |target, status| Entry {
            actor: Actor::Key(who.key),
            action: Action::PersonFind,
            target,
            version: None,
            status,
        })
    }

    /// Says what each version found is now, records the call, and commits.
    fn settle(
        &self,
        who: &Caller,
        mut walked: Walked,
        detail: Detail<'_>,
        entry: impl Fn(Option<String>, u16) -> Entry,
    ) -> Result<Walked, StoreError> {
        let mut tx = self.catalog.immediate()?;
        let mut kept = Vec::with_capacity(walked.found.len());
        for mut found in walked.found.drain(..) {
            if !tx.has_version(found.version, found.uuid)? {
                let gone = Gone {
                    uuid: found.uuid,
                    version: found.version,
                    stored_at: nanos(found.stored_at),
                };
                if let Some(row) = successor(tx.as_mut(), gone)? {
                    walked
                        .left_out
                        .push((LeftOut::Changed, found.uuid, row.version));
                }
                continue;
            }
            let Some(row) = tx.vcon_row(found.uuid)? else {
                continue;
            };
            found.standing = if row.deleted_at.is_some() {
                Standing::Deleted
            } else if row.current == Some(found.version) {
                Standing::Live
            } else {
                Standing::Old
            };
            // Of a hidden version its own row says it.
            found.held = match found.standing {
                Standing::Live => tx.live_clock(found.uuid)?.is_some_and(|clock| clock.held),
                _ => tx.hidden_row(found.version)?.is_some_and(|row| row.held),
            };
            for party in &mut found.seen.parties {
                party.erase = match found.standing {
                    Standing::Live if found.held => Some("held"),
                    Standing::Live => party.erase,
                    Standing::Old | Standing::Deleted => None,
                };
            }
            self.record_with(
                &mut tx,
                &Entry {
                    actor: Actor::Key(who.key),
                    action: Action::PersonFindHit,
                    target: Some(found.uuid.to_string()),
                    version: Some(found.version),
                    status: 200,
                },
                Detail::NONE,
            )?;
            kept.push(found);
        }
        walked.found = kept;
        self.record_with(&mut tx, &entry(Some(walked.summary()), 200), detail)?;
        commit(tx)?;
        Ok(walked)
    }
}
