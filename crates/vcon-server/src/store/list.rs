// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Listing a tenant's live vCons, newest stored first, a page at a time.
//! The HTTP route, the MCP tools and the console all list through here,
//! so they take the same parameters and leave the same audit record. A
//! tenant that requires consent lists only vCons whose record allows the
//! purpose named; the others are not in the page, not counted, and no
//! cursor names one.

use std::collections::BTreeSet;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use super::search::CHUNK;
use super::{Caller, Store, StoreError, Tx, commit, io};
use crate::audit::chain::Detail;
use crate::audit::{Action, Actor, Entry};
use crate::backend::{Before, ListedRow, PageQuery};
use crate::clock::{from_nanos, nanos};
use crate::consent::{Asked, View};
use crate::envelope::{Key, cursor_key, hmac_sha256};
use crate::ids::VersionId;
use crate::query::{self, BadQuery};

/// Where a page ends. Clients get it as opaque text and send it back
/// unchanged. A client can read it all the same, so it says nothing of a
/// vCon the client is not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor(End);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// After the last vCon listed: its first stored time and its uuid.
    Vcon { stored_at: i64, uuid: Uuid },
    /// After every vCon first stored at a time, which is sealed since none
    /// of them is shown: [`seal`].
    Sealed([u8; SEALED]),
}

/// The bytes of a sealed time: [`SEAL_NONCE`] random ones, [`SEAL_WORD`] that
/// prove it and the time's own, hidden.
const SEALED: usize = SEAL_NONCE + 2 * SEAL_WORD;
const SEAL_NONCE: usize = 4;
const SEAL_WORD: usize = 8;

/// The first bytes of a sealed cursor. Read as the first of a time they
/// name 1677, before any vCon.
const SEALED_MARK: [u8; 4] = [0x80, 0, 0, 0];

/// HMAC-SHA256 of `parts` under `key`, cut to [`SEAL_WORD`] bytes.
fn word(key: &Key, parts: &[&[u8]]) -> [u8; SEAL_WORD] {
    std::array::from_fn({
        let mac = hmac_sha256(key, &parts.concat());
        move |at| mac[at]
    })
}

/// `time` sealed under `key`: a random nonce, a proof made of the nonce and
/// the time, and the time under a pad made of both. Two seals of one time
/// differ, so that no one can learn a time by comparing.
fn seal(key: &Key, time: i64) -> [u8; SEALED] {
    let time = time.to_be_bytes();
    let nonce = crate::crypto::random_bytes::<SEAL_NONCE>();
    let proof = word(key, &[&[1], &nonce, &time]);
    let pad = word(key, &[&[2], &nonce, &proof]);
    let mut sealed = [0; SEALED];
    sealed[..SEAL_NONCE].copy_from_slice(&nonce);
    sealed[SEAL_NONCE..SEAL_NONCE + SEAL_WORD].copy_from_slice(&proof);
    for (at, byte) in sealed[SEAL_NONCE + SEAL_WORD..].iter_mut().enumerate() {
        *byte = time[at] ^ pad[at];
    }
    sealed
}

/// The time [`seal`] sealed under `key`, or None for any other bytes.
fn open(key: &Key, sealed: &[u8; SEALED]) -> Option<i64> {
    let (nonce, rest) = sealed.split_at(SEAL_NONCE);
    let (proof, hidden) = rest.split_at(SEAL_WORD);
    let pad = word(key, &[&[2], nonce, proof]);
    let time: [u8; SEAL_WORD] = std::array::from_fn(|at| hidden[at] ^ pad[at]);
    crate::crypto::same(&word(key, &[&[1], nonce, &time]), proof).then(|| i64::from_be_bytes(time))
}

impl Cursor {
    /// A cursor to size an answer by: every cursor's text has the same
    /// length, 24 bytes in unpadded base64url.
    pub(crate) const ANY: Cursor = Cursor::at(i64::MAX, Uuid::max());

    const fn at(stored_at: i64, uuid: Uuid) -> Cursor {
        Cursor(End::Vcon { stored_at, uuid })
    }

    /// The cursor of a page that ends at `last`.
    pub fn after(last: &Listed) -> Cursor {
        Cursor::at(nanos(last.stored_at), last.uuid)
    }

    /// The cursor `Display` wrote, or None for any other text.
    pub fn parse(text: &str) -> Option<Cursor> {
        // The engine refuses padding and spare bits, so one cursor has one
        // text.
        let bytes: [u8; 24] = URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()?;
        if let Some(sealed) = bytes.strip_prefix(&SEALED_MARK) {
            return Some(Cursor(End::Sealed(sealed.try_into().ok()?)));
        }
        let (at, uuid) = bytes.split_at(8);
        Some(Cursor::at(
            i64::from_be_bytes(at.try_into().ok()?),
            Uuid::from_slice(uuid).ok()?,
        ))
    }
}

impl std::fmt::Display for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut bytes = [0; 24];
        match &self.0 {
            End::Vcon { stored_at, uuid } => {
                bytes[..8].copy_from_slice(&stored_at.to_be_bytes());
                bytes[8..].copy_from_slice(uuid.as_bytes());
            }
            End::Sealed(sealed) => {
                bytes[..SEALED_MARK.len()].copy_from_slice(&SEALED_MARK);
                bytes[SEALED_MARK.len()..].copy_from_slice(sealed);
            }
        }
        // Encoded straight into the formatter: a page body takes its cursor
        // with no block of its own, and the only error is the formatter's.
        std::fmt::Display::fmt(
            &base64::display::Base64Display::new(&bytes, &URL_SAFE_NO_PAD),
            f,
        )
    }
}

/// What a list asks for: at most `limit` vCons, after `cursor`, first
/// stored at or after `since` and before `until`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListQuery {
    pub limit: u32,
    pub cursor: Option<Cursor>,
    pub since: Option<OffsetDateTime>,
    pub until: Option<OffsetDateTime>,
}

impl ListQuery {
    pub const DEFAULT_LIMIT: u32 = 100;
    pub const MAX_LIMIT: u32 = 1000;

    /// A list query from its parameters' values, the one rule for them
    /// wherever they come from: a limit of 1 to `MAX_LIMIT`, a cursor
    /// `Cursor::parse` reads, and RFC 3339 times.
    pub fn new(
        limit: Option<u64>,
        cursor: Option<&str>,
        since: Option<&str>,
        until: Option<&str>,
    ) -> Result<ListQuery, BadQuery> {
        let limit = match limit {
            None => ListQuery::DEFAULT_LIMIT,
            Some(n) => u32::try_from(n)
                .ok()
                .filter(|n| (1..=ListQuery::MAX_LIMIT).contains(n))
                .ok_or(BadQuery)?,
        };
        let cursor = cursor
            .map(|text| Cursor::parse(text).ok_or(BadQuery))
            .transpose()?;
        Ok(ListQuery {
            limit,
            cursor,
            since: since.map(time_bound).transpose()?,
            until: until.map(time_bound).transpose()?,
        })
    }

    /// A list query from an HTTP query string, which may name `limit`,
    /// `cursor`, `since` and `until`, each at most once.
    pub fn from_query(query: Option<&str>) -> Result<ListQuery, BadQuery> {
        let mut read = query::pairs(query, &["limit", "cursor", "since", "until"])?;
        let limit = read
            .remove("limit")
            .map(|n| n.parse::<u64>().map_err(|_| BadQuery))
            .transpose()?;
        ListQuery::new(
            limit,
            read.get("cursor").map(String::as_str),
            read.get("since").map(String::as_str),
            read.get("until").map(String::as_str),
        )
    }
}

/// A live vCon as the list shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listed {
    pub uuid: Uuid,
    /// Its current version.
    pub version: VersionId,
    /// When the uuid was first stored.
    pub stored_at: OffsetDateTime,
    /// When its current version was stored.
    pub updated_at: OffsetDateTime,
}

/// One page of a list, and the cursor of the next one, None on the last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub vcons: Vec<Listed>,
    pub next: Option<Cursor>,
}

impl Listing {
    /// The page as `GET /vcons` answers it, times in RFC 3339 UTC.
    pub fn to_json(&self) -> serde_json::Value {
        let vcons: Vec<serde_json::Value> = self
            .vcons
            .iter()
            .map(|v| {
                serde_json::json!({
                    "uuid": v.uuid.to_string(),
                    "version": v.version.to_string(),
                    "stored_at": rfc3339(v.stored_at),
                    "updated_at": rfc3339(v.updated_at),
                })
            })
            .collect();
        serde_json::json!({
            "vcons": vcons,
            "next": self.next.map(|c| c.to_string()),
        })
    }

    /// The page as `GET /vcons` answers it: the bytes of [`Self::to_json`]'s
    /// text, written straight into one buffer sized for the page, with no
    /// JSON tree. The tree took a block for every key, value and entry, and
    /// raised the server's heap by about 0.5 MB on its first page: one
    /// heap-growth step (mprotect) a page of 4 KiB in a secondary malloc
    /// arena (gdb trace of the perf gate's list workload, main a910bc9).
    ///
    /// # Panics
    ///
    /// Never in practice: writing to a `Vec` cannot fail, and every value
    /// of a page serializes.
    #[must_use]
    pub fn to_body(&self) -> Vec<u8> {
        let mut body = Vec::with_capacity(BODY_FRAME_MOST + self.vcons.len() * ENTRY_MOST);
        serde_json::to_writer(&mut body, &PageBody(self))
            .expect("a page body is written to memory");
        body
    }
}

/// The most bytes of a page body around its entries:
/// `{"next":"<32 characters>","vcons":[]}`.
const BODY_FRAME_MOST: usize = 54;
/// The most bytes of one entry and the comma before it, at the longest
/// times a catalog holds (nanoseconds in full, 30 characters each):
/// `,{"stored_at":"…","updated_at":"…","uuid":"<36>","version":"<32>"}`.
const ENTRY_MOST: usize = 184;

/// A page in `to_json`'s shape. serde_json's maps keep their keys sorted,
/// so the fields are written in that order: next, vcons; stored_at,
/// updated_at, uuid, version.
struct PageBody<'a>(&'a Listing);

impl serde::Serialize for PageBody<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut page = serializer.serialize_struct("Listing", 2)?;
        page.serialize_field("next", &self.0.next.as_ref().map(Text))?;
        page.serialize_field("vcons", &Entries(&self.0.vcons))?;
        page.end()
    }
}

struct Entries<'a>(&'a [Listed]);

impl serde::Serialize for Entries<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(ListedBody))
    }
}

struct ListedBody<'a>(&'a Listed);

impl serde::Serialize for ListedBody<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let listed = self.0;
        let mut entry = serializer.serialize_struct("Listed", 4)?;
        entry.serialize_field("stored_at", &Text(&Rfc3339Text(listed.stored_at)))?;
        entry.serialize_field("updated_at", &Text(&Rfc3339Text(listed.updated_at)))?;
        entry.serialize_field("uuid", &Text(&listed.uuid))?;
        entry.serialize_field("version", &Text(&listed.version))?;
        entry.end()
    }
}

/// A value written as a JSON string of its Display text, with no block of
/// its own (serde_json's collect_str writes it through the formatter).
struct Text<'a, T: std::fmt::Display>(&'a T);

impl<T: std::fmt::Display> serde::Serialize for Text<'_, T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self.0)
    }
}

/// A time as [`rfc3339`] writes it, written from its parts into the
/// formatter: `YYYY-MM-DDTHH:MM:SS`, a fraction with its trailing zeros
/// dropped when there is one, then `Z`. It returns no error of its own
/// (tests/stderr_rule.rs: a Display that fails breaks the log). A catalog's
/// times are 1677 to 2262, four-digit years, as RFC 3339 needs.
struct Rfc3339Text(OffsetDateTime);

impl std::fmt::Display for Rfc3339Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let at = self.0.to_offset(time::UtcOffset::UTC);
        write!(
            f,
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            at.year(),
            u8::from(at.month()),
            at.day(),
            at.hour(),
            at.minute(),
            at.second()
        )?;
        let mut fraction = at.nanosecond();
        if fraction != 0 {
            let mut digits = 9;
            while fraction.is_multiple_of(10) {
                fraction /= 10;
                digits -= 1;
            }
            write!(f, ".{fraction:0digits$}")?;
        }
        f.write_str("Z")
    }
}

impl Store {
    /// A page of the tenant's live vCons, newest first by when each uuid
    /// was first stored, then by uuid. The page and its audit record are
    /// one transaction.
    pub fn list(&self, who: &Caller, query: &ListQuery) -> Result<Listing, StoreError> {
        self.list_for(who, query, &Asked::default())
    }

    /// [`Store::list`] for a purpose, which its record states. When the
    /// tenant requires consent the page holds only vCons whose record
    /// allows the masked view for it: what a list tells of a vCon is less
    /// than that view does. They are found before the record's transaction,
    /// in steps that each end their own (`Store::page_for`); a record
    /// revoked in between is, as for a read, one revoked just after.
    pub fn list_for(
        &self,
        who: &Caller,
        query: &ListQuery,
        asked: &Asked,
    ) -> Result<Listing, StoreError> {
        let consented = asked
            .required
            .then(|| self.listed_under_consent(query, asked, LOOKED_AT));
        let mut tx = self.catalog.immediate()?;
        let listing = consented.unwrap_or_else(|| self.page(&mut tx, query));
        let status = match &listing {
            Ok(_) => 200,
            Err(StoreError::BadCursor) => 400,
            Err(_) => 500,
        };
        self.record_with(
            &mut tx,
            &Entry {
                actor: Actor::Key(who.key),
                action: Action::List,
                target: None,
                version: None,
                status,
            },
            Detail {
                purpose: asked.purpose.as_deref(),
                ..Detail::NONE
            },
        )?;
        commit(tx)?;
        listing
    }
}

#[cfg(test)]
impl Store {
    /// A page under consent that ends early after `most` vCons, for the
    /// checks each catalog has to pass.
    pub(crate) fn page_ending_after(
        &self,
        query: &ListQuery,
        asked: &Asked,
        most: usize,
    ) -> Result<Listing, StoreError> {
        self.listed_under_consent(query, asked, most)
    }
}

/// A time a query bounds the list by: RFC 3339, within what the catalog's
/// nanoseconds hold.
pub(crate) fn time_bound(text: &str) -> Result<OffsetDateTime, BadQuery> {
    let at = OffsetDateTime::parse(text, &Rfc3339).map_err(|_| BadQuery)?;
    crate::clock::from_nanos(crate::clock::nanos_within(at)).ok_or(BadQuery)
}

pub(super) fn rfc3339(at: OffsetDateTime) -> String {
    at.to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .expect("every time a catalog holds formats")
}

impl Store {
    /// The purposes that the consent records of the tenant's newest
    /// `KNOWN_VCONS` vCons list, sorted, at most `KNOWN_PURPOSES`: what a
    /// caller that named none is told to choose from. A record revoked or
    /// expired allows nothing, so its purposes are not among them.
    pub fn known_purposes(&self) -> Result<Vec<String>, StoreError> {
        let mut tx = self.catalog.snapshot()?;
        let found = tx.page(&PageQuery {
            before: None,
            since: None,
            until: None,
            rows: KNOWN_VCONS,
            consented: true,
        })?;
        let now = self.clock.now();
        let known: BTreeSet<String> = found
            .into_iter()
            .filter_map(|row| row.consent)
            .filter(|record| record.in_force(now))
            .flat_map(|record| record.purposes)
            .collect();
        Ok(known.into_iter().take(KNOWN_PURPOSES).collect())
    }
}

/// How many vCons [`Store::known_purposes`] looks at, with or without a
/// record: a refusal must stay cheap, and a tenant has few purposes.
const KNOWN_VCONS: i64 = 1_000;

/// How many purposes a refusal names at most.
const KNOWN_PURPOSES: usize = 64;

/// How many vCons one page under consent looks at before it ends early, those
/// without a record too. The ones it leaves out are not told, so without a
/// bound a page of a tenant whose records allow little would read every row
/// it has.
const LOOKED_AT: usize = if cfg!(test) { 150 } else { 50_000 };

/// The vCons of a page, each with what was read of it beside, and the cursor of
/// the next page.
type PageWith<T> = (Vec<(Listed, T)>, Option<Cursor>);

/// The most rows of one step of a page under consent. A tenant catalog in a
/// file has one connection, which a step holds.
const STEP_MOST: u32 = 2_048;

impl Store {
    /// The place `cursor` names in the list. One that release 0.7.3 gave for
    /// the end of a time holds the nil uuid, and is read as the place of the
    /// vCon with that uuid: a catalog in PostgreSQL may then give some vCons
    /// of that one time again, and none is left out.
    fn place(&self, cursor: Option<Cursor>) -> Result<Option<Before>, StoreError> {
        match cursor {
            None => Ok(None),
            Some(Cursor(End::Vcon { stored_at, uuid })) => Ok(Some(Before::Vcon(stored_at, uuid))),
            Some(Cursor(End::Sealed(sealed))) => {
                let key = cursor_key(&self.tenant_key).map_err(io)?;
                let time = open(&key, &sealed).ok_or(StoreError::BadCursor)?;
                Ok(Some(Before::Time(time)))
            }
        }
    }

    /// The page itself, read in `tx`. One row past the limit says whether a
    /// next page exists.
    fn page(&self, tx: &mut Tx, query: &ListQuery) -> Result<Listing, StoreError> {
        let found = tx.page(&PageQuery {
            before: self.place(query.cursor)?,
            since: query.since.map(nanos),
            until: query.until.map(nanos),
            rows: i64::from(query.limit) + 1,
            consented: false,
        })?;
        // Sized at once: collecting into a Result would grow it step by step.
        let mut vcons = Vec::with_capacity(found.len());
        for row in &found {
            vcons.push(listed(row)?);
        }
        cut(vcons, query.limit)
    }

    /// The page of what `asked` is shown of each vCon's `view` at `now`, and
    /// the cursor of the next one: the page itself for a tenant that does not
    /// require consent, and for one that does as many of the vCons allowed as
    /// the limit takes. After [`LOOKED_AT`] vCons it ends with what it has,
    /// which may be nothing, and a cursor to go on with that says nothing of
    /// the vCons passed over. With each vCon comes what `with` reads of it,
    /// in the transaction that found it.
    ///
    /// The caller holds no transaction: this one takes its own.
    pub(super) fn page_for<T>(
        &self,
        query: &ListQuery,
        asked: &Asked,
        view: View,
        now: OffsetDateTime,
        mut with: impl FnMut(&mut Tx, &Listed) -> T,
    ) -> Result<PageWith<T>, StoreError> {
        if asked.required {
            return self.consented_page(query, asked, view, now, LOOKED_AT, with);
        }
        let mut tx = self.catalog.snapshot()?;
        let listing = self.page(&mut tx, query)?;
        let mut rows = Vec::with_capacity(listing.vcons.len());
        for listed in listing.vcons {
            let more = with(&mut tx, &listed);
            rows.push((listed, more));
        }
        Ok((rows, listing.next))
    }

    /// The page a list under consent gives, ending early after `most` vCons.
    fn listed_under_consent(
        &self,
        query: &ListQuery,
        asked: &Asked,
        most: usize,
    ) -> Result<Listing, StoreError> {
        let now = self.clock.now();
        let (rows, next) = self.consented_page(query, asked, View::Masked, now, most, |_, _| ())?;
        let vcons = rows.into_iter().map(|(listed, ())| listed).collect();
        Ok(Listing { vcons, next })
    }

    /// [`Store::page_for`] under consent, ending early after `most` vCons.
    /// Each step is a transaction of its own, so that none is long. A request
    /// that waits for the catalog can get it between two, and need not: the
    /// next step asks for it at once, and no one is served in order.
    fn consented_page<T>(
        &self,
        query: &ListQuery,
        asked: &Asked,
        view: View,
        now: OffsetDateTime,
        most: usize,
        mut with: impl FnMut(&mut Tx, &Listed) -> T,
    ) -> Result<PageWith<T>, StoreError> {
        let limit = usize::try_from(query.limit).map_err(io)?;
        // The first step is as long as the page, and each one after it longer:
        // a step is a round trip on PostgreSQL.
        let mut rows = query.limit.max(CHUNK) + 1;
        let mut before = self.place(query.cursor)?;
        let mut vcons: Vec<(Listed, T)> = Vec::new();
        let mut looked: usize = 0;
        loop {
            #[cfg(test)]
            {
                let hook = self.hooks.page_step.lock().expect("hook").clone();
                if let Some(hook) = hook {
                    hook();
                }
            }
            let mut tx = self.catalog.snapshot()?;
            let found = tx.page(&PageQuery {
                before,
                since: query.since.map(nanos),
                until: query.until.map(nanos),
                rows: i64::from(rows),
                consented: true,
            })?;
            let end = found.len() < usize::try_from(rows).map_err(io)?;
            for row in &found {
                // Between two times, so that the cursor passes over no vCon.
                if looked >= most
                    && let Some(last) = before.map(Before::at)
                    && last != row.stored_at
                {
                    let key = cursor_key(&self.tenant_key).map_err(io)?;
                    let next = Some(Cursor(End::Sealed(seal(&key, last))));
                    return Ok((vcons, next));
                }
                looked += 1;
                if asked.allows(row.consent.as_deref(), view, now) {
                    // One more than the page holds: there is a next one.
                    if vcons.len() == limit {
                        let next = vcons.last().map(|(last, _)| Cursor::after(last));
                        return Ok((vcons, next));
                    }
                    let listed = listed(row)?;
                    let more = with(&mut tx, &listed);
                    vcons.push((listed, more));
                }
                before = Some(Before::Vcon(row.stored_at, row.uuid));
            }
            if end {
                return Ok((vcons, None));
            }
            rows = rows.saturating_mul(4).min(rows.max(STEP_MOST));
        }
    }
}

/// A catalog's row as the list shows it. A live uuid whose current version
/// has no row is damage, never left out quietly.
fn listed(row: &ListedRow) -> Result<Listed, StoreError> {
    let (Some(first), Some(Some(current))) =
        (from_nanos(row.stored_at), row.updated_at.map(from_nanos))
    else {
        return Err(StoreError::Damaged);
    };
    Ok(Listed {
        uuid: row.uuid,
        version: row.version,
        stored_at: first,
        updated_at: current,
    })
}

/// `vcons` as a page of at most `limit`: one more than that says that a
/// next page exists, after the last one kept.
fn cut(mut vcons: Vec<Listed>, limit: u32) -> Result<Listing, StoreError> {
    let limit = usize::try_from(limit).map_err(io)?;
    let next = if vcons.len() > limit {
        vcons.truncate(limit);
        vcons.last().map(Cursor::after)
    } else {
        None
    };
    Ok(Listing { vcons, next })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::json;
    use time::macros::datetime;

    use super::super::testing::vcon;
    use super::super::tests::{Fixture, fixture};
    use super::*;
    use crate::consent::{Consent, Scope};
    use crate::retention::Retention;
    use crate::store::Created;

    fn uuid(n: u32) -> String {
        format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
    }

    fn at(minute: u8) -> OffsetDateTime {
        datetime!(2026-10-25 12:00 UTC)
            .replace_minute(minute)
            .expect("a minute")
    }

    /// Stores vCon `n` at `when`, and returns its version.
    fn store(f: &Fixture, n: u32, when: OffsetDateTime) -> VersionId {
        f.clock.set(when);
        let (found, body) = vcon(&uuid(n), "listed");
        match f.store.create(&f.caller, &found, &body) {
            Ok(Created::New(version)) => version,
            other => panic!("vCon {n}: {other:?}"),
        }
    }

    fn query(limit: u32) -> ListQuery {
        ListQuery {
            limit,
            cursor: None,
            since: None,
            until: None,
        }
    }

    /// Every page of `query`, followed through its cursors.
    fn pages(f: &Fixture, first: ListQuery) -> Vec<Listing> {
        let mut pages = Vec::new();
        let mut next = Some(first);
        while let Some(query) = next {
            let page = f.store.list(&f.caller, &query).expect("a page");
            next = page.next.map(|cursor| ListQuery {
                cursor: Some(cursor),
                ..query
            });
            pages.push(page);
            assert!(pages.len() < 100, "the cursors end");
        }
        pages
    }

    fn uuids(listing: &[Listing]) -> Vec<String> {
        listing
            .iter()
            .flat_map(|p| p.vcons.iter().map(|v| v.uuid.to_string()))
            .collect()
    }

    fn records(f: &Fixture, action: &str) -> Vec<serde_json::Value> {
        f.store
            .records()
            .into_iter()
            .filter(|r| r["action"] == action)
            .collect()
    }

    /// Consent to `purpose` for vCon `n`.
    fn allow(f: &Fixture, n: u32, purpose: &str) {
        let record = Consent {
            purposes: vec![purpose.to_owned()],
            scope: Scope::Summary,
            expires_at: None,
            granted_by: None,
            revoked_at: None,
        };
        let uuid = uuid(n).parse().expect("a uuid");
        f.store
            .set_consent(&f.caller, uuid, &record)
            .expect("a record");
    }

    #[test]
    fn a_page_under_consent_ends_after_so_many_records_and_goes_on_from_there() {
        let f = fixture();
        // Newest first: 9 and 8 at one time, 7 to 1. Only 1 and 6 are allowed.
        for n in 1..=9 {
            store(&f, n, at(u8::try_from(n.min(8)).expect("a minute")));
            allow(&f, n, "billing");
        }
        allow(&f, 1, "support");
        allow(&f, 6, "support");
        let asked = Asked {
            purpose: Some("support".to_owned()),
            required: true,
        };
        let mut next = Some(None);
        let mut pages = Vec::new();
        while let Some(cursor) = next {
            let query = ListQuery { cursor, ..query(5) };
            let page = f
                .store
                .page_ending_after(&query, &asked, 1)
                .expect("a page");
            next = page.next.map(Some);
            if let Some(cursor) = page.next {
                assert!(
                    matches!(cursor, Cursor(End::Sealed(_))),
                    "the cursor says nothing of a vCon: {cursor:?}"
                );
            }
            pages.push(page);
            assert!(pages.len() < 20, "the cursors end");
        }
        assert_eq!(uuids(&pages), [uuid(6), uuid(1)], "both, each once");
        assert_eq!(
            pages.len(),
            8,
            "one time to a page, though two vCons share one"
        );
        assert!(pages[0].vcons.is_empty(), "a page may hold nothing");
    }

    /// vCons without a record are looked at too, and count: a page of a
    /// tenant that has hardly any record would else pass over all its rows.
    #[test]
    fn a_page_under_consent_counts_the_vcons_without_a_record() {
        let f = fixture();
        for n in 1..=9 {
            store(&f, n, at(u8::try_from(n).expect("a minute")));
        }
        allow(&f, 1, "support");
        let asked = Asked {
            purpose: Some("support".to_owned()),
            required: true,
        };
        let page = |cursor| {
            let query = ListQuery { cursor, ..query(5) };
            f.store
                .page_ending_after(&query, &asked, 5)
                .expect("a page")
        };
        let first = page(None);
        assert!(first.vcons.is_empty(), "9 to 5 have no record");
        assert!(first.next.is_some(), "it ended after five");
        let second = page(first.next);
        assert_eq!(second.next, None, "the end");
        assert_eq!(uuids(&[second]), [uuid(1)], "with the one allowed");
    }

    /// A page is found in few steps, and each starts where the last one ended:
    /// the catalog goes to that place by its index, and from there passes over
    /// no row twice. Without a bound on the time it would begin each step at
    /// the newest vCon.
    #[test]
    fn a_page_under_consent_visits_rows_linear_in_the_records() {
        let f = fixture();
        for n in 1..=400 {
            store(&f, n, at(0) + time::Duration::seconds(i64::from(n)));
        }
        let asked = Asked {
            purpose: Some("support".to_owned()),
            required: true,
        };
        let steps = |most: usize| {
            let work = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&work);
            *f.store.hooks.page_step.lock().expect("hook") = Some(Arc::new(move || {
                counted.fetch_add(1, Ordering::Relaxed);
            }));
            let page = f
                .store
                .page_ending_after(&query(1), &asked, most)
                .expect("a page");
            assert!(page.vcons.is_empty(), "no vCon has a record");
            work.load(Ordering::Relaxed)
        };
        // 65, 260 and 1,040 rows.
        assert_eq!(steps(60), 1, "one step");
        assert_eq!(steps(300), 2, "the second is longer");
        assert_eq!(steps(390), 3, "and so is the third");
        *f.store.hooks.page_step.lock().expect("hook") = None;

        f.store.list(&f.caller, &query(1)).expect("a page");
        let conn = f.store.conn();
        let pages: Vec<String> = crate::catalog::testing::prepared(&conn)
            .into_values()
            .filter(|sql| sql.contains("ORDER BY vcon.stored_at DESC"))
            .collect();
        assert_eq!(pages.len(), 2, "with the record and without: {pages:?}");
        for sql in pages {
            let mut statement = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .expect("a statement");
            let mut rows = statement.raw_query();
            let mut plan = Vec::new();
            while let Some(row) = rows.next().expect("a row") {
                plan.push(row.get::<_, String>(3).expect("its text"));
            }
            assert!(
                plan[0].contains("vcon_listed (stored_at>? AND stored_at<?)"),
                "both ends by the index: {plan:?}"
            );
            assert!(
                !plan.iter().any(|step| step.contains("TEMP")),
                "nothing is sorted: {plan:?}"
            );
        }
    }

    /// A tenant's catalog in a file has one connection, and a list that looks
    /// through many vCons gives it back after each step. The write here is made
    /// between two, on the same thread, which would wait for itself if the list
    /// held the connection. It does not show that a thread that waits gets it.
    #[test]
    fn the_catalog_is_free_between_the_steps_of_a_list_under_consent() {
        let f = Arc::new(fixture());
        for n in 1..=140 {
            store(&f, n, at(0) + time::Duration::seconds(i64::from(n)));
        }
        allow(&f, 1, "support");
        let asked = Asked {
            purpose: Some("support".to_owned()),
            required: true,
        };
        let writes = Arc::new(AtomicUsize::new(0));
        let (inner, made) = (Arc::downgrade(&f), Arc::clone(&writes));
        *f.store.hooks.page_step.lock().expect("hook") = Some(Arc::new(move || {
            let f = inner.upgrade().expect("the store is open");
            let n = made.fetch_add(1, Ordering::Relaxed);
            store(&f, 1_000 + u32::try_from(n).expect("small"), at(30));
        }));
        let page = f
            .store
            .list_for(&f.caller, &query(5), &asked)
            .expect("a page");
        *f.store.hooks.page_step.lock().expect("hook") = None;
        assert_eq!(writes.load(Ordering::Relaxed), 2, "before each step");
        assert_eq!(uuids(&[page]), [uuid(1)], "the list is as it would be");
    }

    #[test]
    fn a_sealed_cursor_tells_no_time_and_opens_under_its_own_key_alone() {
        let key = |byte| Key::from_bytes([byte; 32]);
        let time = nanos(at(7));
        let one = seal(&key(1), time);
        assert_eq!(open(&key(1), &one), Some(time), "the time it seals");
        assert_eq!(open(&key(2), &one), None, "another tenant's key");
        assert_ne!(seal(&key(1), time), one, "one time gives many cursors");
        assert!(
            !one.windows(4).any(|part| part == &time.to_be_bytes()[..4]),
            "nor is the time in it"
        );
        for at in 0..SEALED {
            let mut changed = one;
            changed[at] ^= 1;
            assert_eq!(open(&key(1), &changed), None, "byte {at} changed");
        }
        let cursor = Cursor(End::Sealed(one));
        let text = cursor.to_string();
        assert_eq!(text.len(), 32, "as long as every cursor");
        assert_eq!(Cursor::parse(&text), Some(cursor), "it reads back");
    }

    #[test]
    fn a_sealed_cursor_that_does_not_open_is_refused_and_recorded_as_a_bad_query() {
        let f = fixture();
        store(&f, 1, at(1));
        let cursor = Some(Cursor(End::Sealed([7; SEALED])));
        assert_eq!(
            f.store.list(&f.caller, &ListQuery { cursor, ..query(5) }),
            Err(StoreError::BadCursor),
            "never read as an end or a start"
        );
        assert_eq!(records(&f, "list")[0]["status"], 400, "as the answer says");
    }

    /// Release 0.7.3 gave this cursor for the end of a time.
    #[test]
    fn a_cursor_of_an_early_end_of_release_0_7_3_goes_on_below_its_time() {
        let f = fixture();
        for (n, minute) in [(1, 1), (2, 2), (3, 2), (4, 3)] {
            store(&f, n, at(minute));
        }
        let text = Cursor::at(nanos(at(2)), Uuid::nil()).to_string();
        let page = f.store.list(
            &f.caller,
            &ListQuery {
                cursor: Cursor::parse(&text),
                ..query(5)
            },
        );
        assert_eq!(uuids(&[page.expect("a page")]), [uuid(1)], "the rest");
    }

    #[test]
    fn a_cursor_reads_back_from_its_text_and_from_nothing_else() {
        let cursor = Cursor::at(
            1_792_929_600_123_456_789,
            Uuid::parse_str(&uuid(7)).expect("uuid"),
        );
        let text = cursor.to_string();
        assert_eq!(text.len(), 32, "24 bytes in base64url without padding");
        assert!(
            text.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert_eq!(Cursor::parse(&text), Some(cursor));
        let negative = Cursor::at(-1, Uuid::nil());
        assert_eq!(Cursor::parse(&negative.to_string()), Some(negative));
        let mut other_last = text.clone().into_bytes();
        // The last character carries no spare bits at 24 bytes, so any
        // change to it is another cursor; a character outside the
        // alphabet is none.
        other_last[31] = b'!';
        for bad in [
            String::new(),
            text[..31].to_owned(),
            format!("{text}A"),
            format!("{text}="),
            String::from_utf8(other_last).expect("ASCII"),
            text.replace(['-', '_'], "+"),
        ] {
            if bad == text {
                continue;
            }
            assert_eq!(Cursor::parse(&bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_query_takes_a_limit_of_1_to_1000_a_cursor_and_rfc_3339_times() {
        let cursor = Cursor::at(5, Uuid::nil());
        assert_eq!(ListQuery::new(None, None, None, None), Ok(query(100)));
        assert_eq!(ListQuery::new(Some(1), None, None, None), Ok(query(1)));
        assert_eq!(
            ListQuery::new(Some(1000), None, None, None),
            Ok(query(1000))
        );
        for limit in [0, 1001, u64::MAX] {
            assert_eq!(
                ListQuery::new(Some(limit), None, None, None),
                Err(BadQuery),
                "{limit}"
            );
        }
        assert_eq!(
            ListQuery::new(
                None,
                Some(&cursor.to_string()),
                Some("2026-10-25T13:00:00+01:00"),
                Some("2026-10-26T00:00:00.5Z"),
            ),
            Ok(ListQuery {
                limit: 100,
                cursor: Some(cursor),
                since: Some(datetime!(2026-10-25 12:00 UTC)),
                until: Some(datetime!(2026-10-26 00:00:00.5 UTC)),
            })
        );
        assert_eq!(
            ListQuery::new(None, Some("not-a-cursor"), None, None),
            Err(BadQuery)
        );
        for time in ["2026-10-25", "yesterday", "", "2026-10-25T12:00:00"] {
            assert_eq!(
                ListQuery::new(None, None, Some(time), None),
                Err(BadQuery),
                "{time}"
            );
            assert_eq!(
                ListQuery::new(None, None, None, Some(time)),
                Err(BadQuery),
                "{time}"
            );
        }
        // Valid RFC 3339, but past what the catalog's nanoseconds hold: the
        // end of that range (API-FUZZ-9; it was BadQuery, which
        // openapi.json's date-time does not say).
        let last = OffsetDateTime::from_unix_timestamp_nanos(i128::from(i64::MAX)).expect("a time");
        let first =
            OffsetDateTime::from_unix_timestamp_nanos(i128::from(i64::MIN)).expect("a time");
        assert_eq!(
            ListQuery::new(
                None,
                None,
                Some("2263-01-01T00:00:00Z"),
                Some("1600-01-01T00:00:00Z")
            ),
            Ok(ListQuery {
                since: Some(last),
                until: Some(first),
                ..query(100)
            }),
            "each taken as the end it is past"
        );
    }

    #[test]
    fn a_query_string_names_each_parameter_at_most_once() {
        assert_eq!(ListQuery::from_query(None), Ok(query(100)));
        assert_eq!(
            ListQuery::from_query(Some("limit=7&since=2026-10-25T12%3A00%3A00Z")),
            Ok(ListQuery {
                since: Some(datetime!(2026-10-25 12:00 UTC)),
                ..query(7)
            })
        );
        for bad in [
            "limit=abc",
            "limit=-1",
            "limit=1.5",
            "limit=",
            "offset=5",
            "limit=5&limit=6",
            "cursor=",
            "until=2026-10-25",
        ] {
            assert_eq!(ListQuery::from_query(Some(bad)), Err(BadQuery), "{bad}");
        }
    }

    #[test]
    fn an_empty_store_lists_nothing_and_records_the_list() {
        let f = fixture();
        let page = f.store.list(&f.caller, &query(10)).expect("a page");
        assert_eq!(
            page,
            Listing {
                vcons: vec![],
                next: None
            }
        );
        let listed = records(&f, "list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["actor"], f.caller.key.to_string());
        assert_eq!(listed[0]["status"], 200);
        assert_eq!(listed[0]["target"], serde_json::Value::Null);
        assert_eq!(listed[0]["version"], serde_json::Value::Null);
    }

    #[test]
    fn the_list_is_newest_first_by_first_store_and_leaves_out_deleted_vcons() {
        let f = fixture();
        let v1 = store(&f, 1, at(1));
        let v2 = store(&f, 2, at(2));
        store(&f, 3, at(3));
        // Replacing vCon 1 later changes its version, not its place.
        f.clock.set(at(10));
        let (found, body) = vcon(&uuid(1), "replaced");
        let v1b = f
            .store
            .replace(&f.caller, v1, &found, &body)
            .expect("replaced");
        f.store
            .delete(&f.caller, found_uuid(3), Retention::Years(7))
            .expect("deleted");
        let page = f.store.list(&f.caller, &query(10)).expect("a page");
        assert_eq!(
            page.vcons,
            vec![
                Listed {
                    uuid: found_uuid(2),
                    version: v2,
                    stored_at: at(2),
                    updated_at: at(2),
                },
                Listed {
                    uuid: found_uuid(1),
                    version: v1b,
                    stored_at: at(1),
                    updated_at: at(10),
                },
            ]
        );
        assert_eq!(page.next, None);
        // A restored vCon comes back in its first place.
        f.store.restore(&f.caller, found_uuid(3)).expect("restored");
        let page = f.store.list(&f.caller, &query(10)).expect("a page");
        assert_eq!(uuids(&[page]), vec![uuid(3), uuid(2), uuid(1)]);
    }

    fn found_uuid(n: u32) -> Uuid {
        Uuid::parse_str(&uuid(n)).expect("uuid")
    }

    /// Nine vCons, some stored in the same instant, so ties fall to the
    /// uuid: newest first, then the higher uuid first.
    fn nine(f: &Fixture) -> Vec<String> {
        for (n, minute) in [
            (1, 1),
            (2, 2),
            (3, 2),
            (4, 2),
            (5, 3),
            (6, 4),
            (7, 4),
            (8, 5),
            (9, 6),
        ] {
            store(f, n, at(minute));
        }
        [9, 8, 7, 6, 5, 4, 3, 2, 1].map(uuid).to_vec()
    }

    #[test]
    fn paging_at_every_size_returns_each_vcon_exactly_once_in_order() {
        let f = fixture();
        let all = nine(&f);
        for limit in 1..=10 {
            let pages = pages(&f, query(limit));
            assert_eq!(uuids(&pages), all, "limit {limit}");
            let full = usize::try_from(limit).expect("small");
            for page in &pages[..pages.len() - 1] {
                assert_eq!(page.vcons.len(), full, "limit {limit}");
                assert!(page.next.is_some());
            }
            assert_eq!(pages.last().expect("a page").next, None, "limit {limit}");
            assert_eq!(
                pages.len(),
                all.len().div_ceil(full).max(1),
                "limit {limit}"
            );
        }
    }

    #[test]
    fn changes_between_pages_move_no_other_vcon() {
        let f = fixture();
        nine(&f);
        let first = f.store.list(&f.caller, &query(3)).expect("a page");
        assert_eq!(uuids(std::slice::from_ref(&first)), [9, 8, 7].map(uuid));
        // Between pages: a new vCon, vCon 5 replaced, vCon 4 deleted, and
        // vCon 8, already listed, deleted then restored.
        store(&f, 10, at(30));
        f.clock.set(at(31));
        let current = f
            .store
            .list(&f.caller, &query(10))
            .expect("a page")
            .vcons
            .iter()
            .find(|v| v.uuid == found_uuid(5))
            .expect("vCon 5")
            .version;
        let (found, body) = vcon(&uuid(5), "replaced");
        f.store
            .replace(&f.caller, current, &found, &body)
            .expect("replaced");
        f.store
            .delete(&f.caller, found_uuid(4), Retention::Years(7))
            .expect("deleted");
        f.store
            .delete(&f.caller, found_uuid(8), Retention::Years(7))
            .expect("deleted");
        f.store.restore(&f.caller, found_uuid(8)).expect("restored");
        let rest = pages(
            &f,
            ListQuery {
                cursor: first.next,
                ..query(3)
            },
        );
        let mut seen = uuids(std::slice::from_ref(&first));
        seen.extend(uuids(&rest));
        assert_eq!(seen, [9, 8, 7, 6, 5, 3, 2, 1].map(uuid));
        let unique: BTreeSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), seen.len(), "no vCon twice");
    }

    #[test]
    fn since_is_inclusive_and_until_exclusive() {
        let f = fixture();
        nine(&f);
        let between = |since: Option<u8>, until: Option<u8>| {
            uuids(&pages(
                &f,
                ListQuery {
                    since: since.map(at),
                    until: until.map(at),
                    ..query(2)
                },
            ))
        };
        assert_eq!(between(Some(2), Some(4)), [5, 4, 3, 2].map(uuid));
        assert_eq!(between(Some(4), None), [9, 8, 7, 6].map(uuid));
        assert_eq!(between(None, Some(2)), vec![uuid(1)]);
        assert_eq!(between(Some(4), Some(4)), Vec::<String>::new());
        assert_eq!(between(Some(5), Some(2)), Vec::<String>::new());
    }

    #[test]
    fn a_live_vcon_whose_version_row_is_missing_is_damage_and_recorded() {
        let f = fixture();
        store(&f, 1, at(1));
        f.store
            .conn_for_test()
            .execute("DELETE FROM version", [])
            .expect("damaged");
        assert_eq!(
            f.store.list(&f.caller, &query(10)),
            Err(StoreError::Damaged)
        );
        let listed = records(&f, "list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["status"], 500);
    }

    #[test]
    fn a_list_whose_record_fails_lists_nothing() {
        let f = fixture();
        store(&f, 1, at(1));
        f.store.break_audit();
        assert_eq!(
            f.store.list(&f.caller, &query(10)),
            Err(StoreError::AuditFailed)
        );
    }

    #[test]
    fn a_page_as_json() {
        let cursor = Cursor::at(1, Uuid::nil());
        let version = VersionId([0xab; 16]);
        let page = Listing {
            vcons: vec![Listed {
                uuid: found_uuid(1),
                version,
                stored_at: datetime!(2026-10-25 12:00 UTC),
                updated_at: datetime!(2026-10-25 12:30:00.25 UTC),
            }],
            next: Some(cursor),
        };
        assert_eq!(
            page.to_json(),
            json!({
                "vcons": [{
                    "uuid": uuid(1),
                    "version": version.to_string(),
                    "stored_at": "2026-10-25T12:00:00Z",
                    "updated_at": "2026-10-25T12:30:00.25Z",
                }],
                "next": cursor.to_string(),
            })
        );
        let last = Listing {
            vcons: vec![],
            next: None,
        };
        assert_eq!(last.to_json(), json!({"vcons": [], "next": null}));
    }

    /// The longest time a catalog holds as RFC 3339: nanoseconds in full.
    const LONGEST_TIME: OffsetDateTime = datetime!(2262-04-11 23:47:16.854775807 UTC);

    fn listed(n: u32, stored_at: OffsetDateTime, updated_at: OffsetDateTime) -> Listed {
        Listed {
            uuid: found_uuid(n),
            version: VersionId([u8::try_from(n % 256).expect("a byte"); 16]),
            stored_at,
            updated_at,
        }
    }

    /// Pages of every shape a list answers: empty, one vCon, a full page
    /// of 100 and of 1,000, with and without a next cursor, times in whole
    /// seconds, in fractions and at the ends of what a catalog holds.
    fn shapes() -> Vec<Listing> {
        let cursor = Cursor::at(1_766_000_000_123_456_789, found_uuid(7));
        let times = [
            datetime!(2026-10-25 12:00 UTC),
            datetime!(2026-10-25 12:30:00.25 UTC),
            datetime!(2026-10-25 12:30:00.000000001 UTC),
            datetime!(1677-09-21 00:12:43.145224192 UTC),
            LONGEST_TIME,
        ];
        let full = |count: u32| -> Vec<Listed> {
            (0..count)
                .map(|n| {
                    let at = times[n as usize % times.len()];
                    listed(n, at, times[(n as usize + 1) % times.len()])
                })
                .collect()
        };
        vec![
            Listing {
                vcons: vec![],
                next: None,
            },
            Listing {
                vcons: vec![],
                next: Some(cursor),
            },
            Listing {
                vcons: vec![listed(1, times[0], times[1])],
                next: None,
            },
            Listing {
                vcons: vec![listed(1, times[0], times[1])],
                next: Some(cursor),
            },
            Listing {
                vcons: full(100),
                next: Some(cursor),
            },
            Listing {
                vcons: full(100),
                next: None,
            },
            Listing {
                vcons: full(1000),
                next: Some(cursor),
            },
        ]
    }

    /// `GET /vcons` answers `to_body`: byte for byte the text of `to_json`,
    /// the answer before the body was written with no JSON tree.
    #[test]
    fn a_page_body_is_byte_for_byte_the_json_text() {
        for page in shapes() {
            let body = page.to_body();
            let text = page.to_json().to_string();
            assert_eq!(
                String::from_utf8(body).expect("UTF-8"),
                text,
                "{} vCons, next {:?}",
                page.vcons.len(),
                page.next
            );
        }
    }

    /// Every field is ASCII from a fixed alphabet (hex, digits, RFC 3339's
    /// punctuation, base64url): no value of a page ever needs an escape,
    /// and no byte of a page is outside ASCII.
    #[test]
    fn a_page_body_needs_no_escape_and_is_ascii() {
        for page in shapes() {
            let body = page.to_body();
            assert!(body.is_ascii(), "{} vCons: ASCII", page.vcons.len());
            assert!(
                !body.contains(&b'\\'),
                "{} vCons: no escape",
                page.vcons.len()
            );
        }
    }

    /// The buffer's size bounds are exact: an entry at the longest times
    /// takes ENTRY_MOST bytes with its comma, and a page of none with a
    /// cursor takes BODY_FRAME_MOST.
    #[test]
    fn the_body_bounds_are_the_longest_entry_and_frame() {
        let longest = |count: u32| Listing {
            vcons: (0..count)
                .map(|n| listed(n, LONGEST_TIME, LONGEST_TIME))
                .collect(),
            next: Some(Cursor::at(i64::MAX, found_uuid(100))),
        };
        let (none, one, two) = (
            longest(0).to_body(),
            longest(1).to_body(),
            longest(2).to_body(),
        );
        assert_eq!(none.len(), BODY_FRAME_MOST, "the frame");
        assert_eq!(two.len() - one.len(), ENTRY_MOST, "an entry and its comma");
        assert_eq!(
            one.len() - none.len(),
            ENTRY_MOST - 1,
            "the first entry has no comma"
        );
    }

    /// The body is written into one block, sized before the first byte: a
    /// page of 100 vCons with the longest times allocates once. The JSON
    /// tree it replaced allocated a block per key, value and entry, and
    /// raised the server's heap by about 0.5 MB on its first page (gdb
    /// trace of the perf gate's list workload, main a910bc9).
    #[test]
    fn a_full_page_body_is_one_allocation() {
        let page = Listing {
            vcons: (0..100)
                .map(|n| listed(n, LONGEST_TIME, LONGEST_TIME))
                .collect(),
            next: Some(Cursor::at(i64::MAX, found_uuid(100))),
        };
        let before = crate::store::group_tests::allocated();
        let body = page.to_body();
        let blocks = crate::store::group_tests::allocated() - before;
        assert!(!body.is_empty(), "a body");
        assert_eq!(blocks, 1, "one block for a body of {} bytes", body.len());
    }

    /// The columns of the vcon table, with their types, defaults and
    /// whether each takes NULL.
    fn vcon_columns(f: &Fixture) -> Vec<(String, String, Option<String>, bool)> {
        let conn = f.store.conn_for_test();
        let mut rows = conn.prepare("PRAGMA table_info(vcon)").expect("prepare");
        rows.query_map([], |r| Ok((r.get(1)?, r.get(2)?, r.get(4)?, r.get(3)?)))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows")
    }

    #[test]
    fn a_version_1_catalog_is_upgraded_with_each_uuids_first_store_time() {
        let mut f = fixture();
        let fresh = vcon_columns(&f);
        let v1 = store(&f, 1, at(1));
        store(&f, 2, at(2));
        f.clock.set(at(20));
        let (found, body) = vcon(&uuid(1), "replaced");
        f.store
            .replace(&f.caller, v1, &found, &body)
            .expect("replaced");
        let before = f.store.list(&f.caller, &query(10)).expect("a page");
        // Back to version 1: no stored_at column and no index, and none of
        // version 4's places and pack tables.
        f.store
            .conn_for_test()
            .execute_batch(&format!(
                "{}
                 DROP INDEX vcon_listed;
                 ALTER TABLE vcon DROP COLUMN stored_at;
                 PRAGMA user_version = 1;",
                crate::store::packed::tests::BEFORE_PACKS
            ))
            .expect("made version 1");
        f.reopen();
        let version: i64 = f
            .store
            .conn_for_test()
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("version");
        assert_eq!(
            version,
            crate::catalog::SCHEMA_VERSION,
            "the catalog is brought to the current version"
        );
        assert_eq!(vcon_columns(&f), fresh, "the same table as a new catalog");
        let after = f.store.list(&f.caller, &query(10)).expect("a page");
        assert_eq!(after, before, "the first store times come back");
        let indexed: i64 = f
            .store
            .conn_for_test()
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'vcon_listed'",
                [],
                |r| r.get(0),
            )
            .expect("index");
        assert_eq!(indexed, 1);
    }
}
