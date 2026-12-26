// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A search's scan of the tenant's live vCons (search.rs holds the rule
//! for what is matched). Three steps, as a read takes two:
//!
//! 1. A snapshot reads the next rows of the window, at most [`CHUNK`], and
//!    their version rows, then ends: it is never held while a body is
//!    decrypted.
//! 2. Outside any transaction, each body is opened, matched and dropped,
//!    one at a time, until the window or a bound ends the scan.
//! 3. One transaction checks that each hit is still the uuid's current
//!    version, records each hit kept and the search, and commits. Only
//!    then is the answer returned, as a read is answered only once its
//!    record is kept.
//!
//! For a tenant that requires consent only vCons whose record allows the
//! whole vCon for the purpose named are read at all: a hit tells that the
//! text holds the words. The others are in no count, and no cursor names
//! one.
//!
//! Nothing is written but the records: no index, no cache, no file.

use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::list::{page_for, rfc3339};
use super::{
    Caller, Cursor, ListQuery, Listed, State, Store, StoreError, commit, state, version_row,
};
use crate::audit::chain::Detail;
use crate::audit::{Action, Actor, Entry};
use crate::consent::View;
use crate::ids::VersionId;
use crate::search::{Counts, Examined, Query, Settings, examine};

/// The most rows one snapshot of the scan reads.
pub(crate) const CHUNK: u32 = 64;

/// A vCon that matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub uuid: Uuid,
    /// The version matched: the current one when the answer was recorded.
    pub version: VersionId,
    /// When the uuid was first stored.
    pub stored_at: OffsetDateTime,
    /// When the version was stored.
    pub updated_at: OffsetDateTime,
    /// The fields matched, by part.
    pub counts: Counts,
}

/// Why a scan stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// The window has no more vCons.
    End,
    /// It scanned as many vCons as the call asked.
    Scan,
    /// It found as many hits as the call asked.
    Hits,
    /// It read the most bytes a call reads.
    Bytes,
    /// It ran the longest a call runs.
    Time,
}

impl Stopped {
    const ALL: [Stopped; 5] = [
        Stopped::End,
        Stopped::Scan,
        Stopped::Hits,
        Stopped::Bytes,
        Stopped::Time,
    ];

    fn name(self) -> &'static str {
        match self {
            Stopped::End => "end",
            Stopped::Scan => "scan",
            Stopped::Hits => "hits",
            Stopped::Bytes => "bytes",
            Stopped::Time => "time",
        }
    }
}

/// What a search found, and what it could not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub hits: Vec<Hit>,
    /// The vCons looked at.
    pub scanned: u32,
    /// Encrypted (JWE) vCons, not read.
    pub encrypted: u32,
    /// vCons larger than a search reads.
    pub too_large: u32,
    /// vCons that are not a vCon object a search reads.
    pub not_json: u32,
    /// Live vCons whose object did not open: damage, named.
    pub unreadable: Vec<Uuid>,
    /// Hits dropped because the vCon changed before the last step.
    pub changed: u32,
    pub stopped: Stopped,
    /// Where the next call goes on, unless the window ended.
    pub next: Option<Cursor>,
    pub since: OffsetDateTime,
    pub until: OffsetDateTime,
}

impl Found {
    /// The answer as `POST /vcons/search` sends it, times in RFC 3339 UTC.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let hits: Vec<Value> = self.hits.iter().map(hit_json).collect();
        json!({
            "hits": hits,
            "scanned": self.scanned,
            "skipped": {
                "encrypted": self.encrypted,
                "too_large": self.too_large,
                "not_json": self.not_json,
            },
            "unreadable": self.unreadable.iter().map(Uuid::to_string).collect::<Vec<_>>(),
            "changed": self.changed,
            "stopped": self.stopped.name(),
            "next": self.next.map(|c| c.to_string()),
            "window": {"since": rfc3339(self.since), "until": rfc3339(self.until)},
        })
    }
}

/// The latest time RFC 3339 writes, with every digit of its fraction: the
/// longest time an answer holds.
/// Built without `time::macros`, which only the tests enable.
const LATEST: OffsetDateTime = match (
    time::Date::from_calendar_date(9999, time::Month::December, 31),
    time::Time::from_hms_nano(23, 59, 59, 999_999_999),
) {
    (Ok(date), Ok(at)) => time::PrimitiveDateTime::new(date, at).assume_utc(),
    _ => panic!("9999-12-31 23:59:59.999999999 is a time"),
};

fn text_len(value: &Value) -> usize {
    serde_json::to_string(value).map_or(usize::MAX, |text| text.len())
}

/// The longest compact JSON text one hit adds to an answer, the comma
/// before it included: every part matched, each count at its largest. An
/// unreadable vCon's uuid adds less.
#[must_use]
pub(crate) fn hit_most() -> usize {
    let most = u32::MAX;
    let longest = Hit {
        uuid: Uuid::max(),
        version: VersionId([0xff; 16]),
        stored_at: LATEST,
        updated_at: LATEST,
        counts: Counts {
            parties: most,
            subject: most,
            dialog: most,
            analysis: most,
        },
    };
    text_len(&hit_json(&longest)) + 1
}

/// The longest compact JSON text of an answer with no hit and no
/// unreadable vCon: each count at its largest, the longest `stopped`, a
/// cursor (always 32 characters) and the longest window.
#[must_use]
pub(crate) fn frame_most() -> usize {
    let most = u32::MAX;
    Stopped::ALL
        .into_iter()
        .map(|stopped| {
            let longest = Found {
                hits: Vec::new(),
                scanned: most,
                encrypted: most,
                too_large: most,
                not_json: most,
                unreadable: Vec::new(),
                changed: most,
                stopped,
                next: Some(Cursor::ANY),
                since: LATEST,
                until: LATEST,
            };
            text_len(&longest.to_json())
        })
        .max()
        .unwrap_or(usize::MAX)
}

/// The most entries (hits and unreadable vCons together) an answer of at
/// most `budget` bytes always holds, whatever they are.
fn entries_within(budget: usize) -> usize {
    budget.saturating_sub(frame_most()) / hit_most()
}

/// The most hits an answer of at most `budget` bytes always holds; None
/// when not even one does.
#[must_use]
pub(crate) fn hits_within(budget: usize) -> Option<u32> {
    match entries_within(budget) {
        0 => None,
        n => Some(u32::try_from(n).unwrap_or(u32::MAX)),
    }
}

fn hit_json(hit: &Hit) -> Value {
    json!({
        "uuid": hit.uuid.to_string(),
        "version": hit.version.to_string(),
        "stored_at": rfc3339(hit.stored_at),
        "updated_at": rfc3339(hit.updated_at),
        "parts": hit.counts,
    })
}

/// The `search` record's target: the window, as an RFC 3339 interval.
fn window(query: &Query) -> String {
    format!("{}/{}", rfc3339(query.since), rfc3339(query.until))
}

impl Store {
    /// Searches the tenant's live vCons first stored in `query`'s window,
    /// newest first, within `settings`' bounds. Every outcome is recorded:
    /// a scan's `search` record and one `search_hit` per hit, committed
    /// before the answer; a failure's `search` record with its status.
    ///
    /// # Errors
    ///
    /// [`StoreError::AuditFailed`] when the records cannot be kept, so no
    /// hit is answered; another error when the catalog fails.
    pub fn search(
        &self,
        who: &Caller,
        query: &Query,
        settings: &Settings,
    ) -> Result<Found, StoreError> {
        let found = self.scan(query, settings);
        let found = match found {
            Ok(found) => found,
            Err(error) => {
                let entry = Entry {
                    actor: Actor::Key(who.key),
                    action: Action::Search,
                    target: Some(window(query)),
                    version: None,
                    status: 500,
                };
                self.log_for(&entry, query.asked.purpose.as_deref())?;
                return Err(error);
            }
        };
        self.confirm(who, query, found)
    }

    /// Steps 1 and 2: the scan, without a record.
    fn scan(&self, query: &Query, settings: &Settings) -> Result<Found, StoreError> {
        let max_time = time::Duration::try_from(settings.max_time).unwrap_or(time::Duration::MAX);
        let deadline = self.clock.now().saturating_add(max_time);
        let mut found = Found {
            hits: Vec::new(),
            scanned: 0,
            encrypted: 0,
            too_large: 0,
            not_json: 0,
            unreadable: Vec::new(),
            changed: 0,
            stopped: Stopped::End,
            next: None,
            since: query.since,
            until: query.until,
        };
        let mut cursor = query.cursor;
        let mut bytes: u64 = 0;
        // Each vCon adds at most one entry, a hit or an unreadable uuid.
        let entries = query.answer_bytes.map(entries_within);
        loop {
            let want = CHUNK.min(query.scan - found.scanned);
            let (rows, next) = {
                let mut tx = self.catalog.snapshot()?;
                let listing = page_for(
                    &mut tx,
                    &ListQuery {
                        limit: want,
                        cursor,
                        since: Some(query.since),
                        until: Some(query.until),
                    },
                    &query.asked,
                    View::Full,
                    self.clock.now(),
                )?;
                let mut rows = Vec::with_capacity(listing.vcons.len());
                for listed in listing.vcons {
                    rows.push((listed, version_row(&mut tx, listed.version)));
                }
                (rows, listing.next)
            };
            let more = next.is_some();
            let count = rows.len();
            #[cfg(test)]
            {
                let hook = self.hooks.chunk.lock().expect("hook").clone();
                if let Some(hook) = hook {
                    hook(count);
                }
            }
            for (at, (listed, row)) in rows.into_iter().enumerate() {
                let stop = if self.clock.now() >= deadline {
                    Some(Stopped::Time)
                } else if bytes >= settings.max_bytes
                    || entries.is_some_and(|most| {
                        found.hits.len() + found.unreadable.len() >= most && found.scanned > 0
                    })
                {
                    Some(Stopped::Bytes)
                } else {
                    None
                };
                if let Some(stop) = stop {
                    found.stopped = stop;
                    return Ok(found);
                }
                bytes = bytes
                    .saturating_add(self.examine_one(&listed, row, query, settings, &mut found));
                found.next = Some(Cursor::after(&listed));
                #[cfg(test)]
                {
                    let hook = self.hooks.scanned.lock().expect("hook").clone();
                    if let Some(hook) = hook {
                        hook();
                    }
                }
                let last_of_window = at + 1 == count && !more;
                let stop = if u32::try_from(found.hits.len()).unwrap_or(u32::MAX) >= query.hits {
                    Some(Stopped::Hits)
                } else if found.scanned >= query.scan {
                    Some(Stopped::Scan)
                } else {
                    None
                };
                if let Some(stop) = stop {
                    if last_of_window {
                        found.next = None;
                    } else {
                        found.stopped = stop;
                    }
                    return Ok(found);
                }
            }
            // The page's own cursor: under consent a page may end below the
            // last vCon it gave, or give none.
            found.next = next;
            if !more {
                return Ok(found);
            }
            if self.clock.now() >= deadline {
                found.stopped = Stopped::Time;
                return Ok(found);
            }
            cursor = next;
        }
    }

    /// Opens and matches one listed vCon, counting it in `found`, and
    /// returns the bytes it decrypted.
    fn examine_one(
        &self,
        listed: &Listed,
        row: Result<super::VersionRow, StoreError>,
        query: &Query,
        settings: &Settings,
        found: &mut Found,
    ) -> u64 {
        found.scanned += 1;
        let Ok(row) = row else {
            found.unreadable.push(listed.uuid);
            return 0;
        };
        if row.form == vcon::Form::Encrypted {
            found.encrypted += 1;
            return 0;
        }
        let body = match self.open_version(listed.uuid, listed.version, &row) {
            Ok(body) => Zeroizing::new(body),
            Err(_) => {
                found.unreadable.push(listed.uuid);
                return 0;
            }
        };
        match examine(&body, row.gzip, row.form, settings.max_vcon_bytes, query) {
            Examined::Read(counts) if counts.is_hit() => found.hits.push(Hit {
                uuid: listed.uuid,
                version: listed.version,
                stored_at: listed.stored_at,
                updated_at: listed.updated_at,
                counts,
            }),
            Examined::Read(_) => {}
            Examined::Encrypted => found.encrypted += 1,
            Examined::TooLarge => found.too_large += 1,
            Examined::NotJson => found.not_json += 1,
        }
        u64::try_from(body.len()).unwrap_or(u64::MAX)
    }

    /// Step 3: keeps the hits still current, records them and the search,
    /// and commits.
    fn confirm(&self, who: &Caller, query: &Query, mut found: Found) -> Result<Found, StoreError> {
        let mut tx = self.catalog.immediate()?;
        let mut kept = Vec::with_capacity(found.hits.len());
        let now = self.clock.now();
        for hit in found.hits.drain(..) {
            // A scan takes a while: a consent revoked during it is heeded.
            if query.asked.required
                && !query
                    .asked
                    .allows(tx.consent(hit.uuid)?.as_ref(), View::Full, now)
            {
                continue;
            }
            if matches!(state(&mut tx, hit.uuid)?, State::Live(now) if now == hit.version) {
                kept.push(hit);
            } else {
                found.changed += 1;
            }
        }
        let mut unreadable = Vec::with_capacity(found.unreadable.len());
        for uuid in found.unreadable.drain(..) {
            if matches!(state(&mut tx, uuid)?, State::Live(_)) {
                unreadable.push(uuid);
            }
        }
        found.unreadable = unreadable;
        let detail = Detail {
            purpose: query.asked.purpose.as_deref(),
            ..Detail::NONE
        };
        for hit in &kept {
            self.record_with(
                &mut tx,
                &Entry {
                    actor: Actor::Key(who.key),
                    action: Action::SearchHit,
                    target: Some(hit.uuid.to_string()),
                    version: Some(hit.version),
                    status: 200,
                },
                detail,
            )?;
        }
        self.record_with(
            &mut tx,
            &Entry {
                actor: Actor::Key(who.key),
                action: Action::Search,
                target: Some(window(query)),
                version: None,
                status: 200,
            },
            detail,
        )?;
        commit(tx)?;
        found.hits = kept;
        Ok(found)
    }
}
