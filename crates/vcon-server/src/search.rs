// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Search of a tenant's vCon text (`POST /vcons/search`, MCP `vcon_search`):
//! THE ONE RULE for what a search asks, what text of a vCon it matches,
//! and how many searches run. The scan itself is `Store::search`
//! (store/search.rs). Nothing here reads a file or the clock: every input
//! is an argument, so each rule is tested on its own.
//!
//! A search decrypts each vCon of a bounded window in memory, one at a
//! time, and keeps nothing: no index, no cache, no file. Its answer names
//! the vCons that match and the parts they match in, never their text.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Map, Value};
use time::OffsetDateTime;
use vcon::read::{MAX_JSON_MEMORY, json_memory};

use crate::consent::Asked;
use crate::ids::{KeyId, TenantId};
use crate::query::BadQuery;
use crate::reveal::Part;
use crate::store::Cursor;

#[cfg(test)]
mod tests;

/// The most bytes a search request's body may hold.
pub const BODY_LIMIT: usize = 4096;

/// The most characters a search text may hold, after trimming.
pub const TEXT_LIMIT: usize = 256;

/// The most bytes a regular expression's compiled program may take.
pub const REGEX_SIZE_LIMIT: usize = 1 << 20;

/// How a server's searches are bounded (`[search]` in the configuration).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Whether the route is served and the tool listed.
    pub enabled: bool,
    /// The longest window, `until - since`.
    pub max_window: Duration,
    /// The most vCons one call scans.
    pub max_scan: u32,
    /// The most hits one call answers.
    pub max_hits: u32,
    /// The most decrypted bytes one call reads.
    pub max_bytes: u64,
    /// The largest vCon, inflated, that a search reads; larger ones are
    /// skipped and counted.
    pub max_vcon_bytes: u64,
    /// The longest one call runs.
    pub max_time: Duration,
    /// Calls one key may make in a minute.
    pub per_key: u32,
    /// Calls one tenant's keys may make in a minute.
    pub per_tenant: u32,
    /// Searches running at once on the server; one tenant runs one.
    pub concurrent: u32,
}

const DAY: u64 = 86_400;

impl Settings {
    /// The settings of a configuration that sets none: turned off.
    pub const DEFAULT: Settings = Settings {
        enabled: false,
        max_window: Duration::from_secs(31 * DAY),
        max_scan: 1000,
        max_hits: 100,
        max_bytes: 256 << 20,
        max_vcon_bytes: 16 << 20,
        max_time: Duration::from_secs(5),
        per_key: 6,
        per_tenant: 30,
        concurrent: 2,
    };

    /// The most each bound may be set to. `max_vcon_bytes` is also held
    /// to `limits.inflated` and `concurrent` to the host's cores
    /// (config.rs).
    pub const CEILING: Settings = Settings {
        enabled: true,
        max_window: Duration::from_secs(366 * DAY),
        max_scan: 10_000,
        max_hits: 1000,
        max_bytes: 1 << 30,
        max_vcon_bytes: 1 << 30,
        max_time: Duration::from_secs(30),
        per_key: 600,
        per_tenant: 6000,
        concurrent: 1024,
    };
}

/// How the text is matched.
#[derive(Debug, Clone)]
enum Matcher {
    /// A substring; insensitive holds the text in lower case.
    Substring { text: String, sensitive: bool },
    /// A regular expression (regex-lite: linear time).
    Regex(regex_lite::Regex),
}

/// The parts a search matches in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parts {
    /// Party names, numbers and addresses.
    pub parties: bool,
    /// The subject.
    pub subject: bool,
    /// Dialog bodies held inline.
    pub dialog: bool,
    /// Analysis bodies held inline, transcripts among them.
    pub analysis: bool,
}

impl Parts {
    /// Every part a search can match in.
    pub const ALL: Parts = Parts {
        parties: true,
        subject: true,
        dialog: true,
        analysis: true,
    };
}

/// A search request, read and checked.
#[derive(Debug, Clone)]
pub struct Query {
    matcher: Matcher,
    /// The parts matched in.
    pub parts: Parts,
    /// The window's start, inclusive, by first stored time.
    pub since: OffsetDateTime,
    /// The window's end, exclusive.
    pub until: OffsetDateTime,
    /// The most vCons this call scans.
    pub scan: u32,
    /// The most hits this call answers.
    pub hits: u32,
    /// Where an earlier call stopped.
    pub cursor: Option<Cursor>,
    /// The longest answer, as compact JSON text, this call may give: MCP's
    /// `mcp.response_bytes`. None, as the request rule leaves it, for no
    /// such bound (REST).
    pub answer_bytes: Option<usize>,
    /// The purpose the search is for, and whether consent is required:
    /// named beside the request, not in it.
    pub asked: Asked,
}

impl Query {
    /// A search request from its JSON body, the one rule for it wherever
    /// it comes from: the route's body or the tool's arguments. `now` is
    /// the window's end when the request names none.
    ///
    /// # Errors
    ///
    /// [`BadQuery`] for anything the request may not ask (search.md).
    pub fn from_json(
        body: &Value,
        settings: &Settings,
        now: OffsetDateTime,
    ) -> Result<Query, BadQuery> {
        let raw: Raw = serde_json::from_value(body.clone()).map_err(|_| BadQuery)?;
        let text = raw.text.trim();
        if text.is_empty() || text.chars().count() > TEXT_LIMIT {
            return Err(BadQuery);
        }
        let sensitive = match raw.case.as_deref() {
            None | Some("insensitive") => false,
            Some("sensitive") => true,
            Some(_) => return Err(BadQuery),
        };
        let matcher = match raw.mode.as_deref() {
            None | Some("substring") => Matcher::Substring {
                text: if sensitive {
                    text.to_owned()
                } else {
                    text.to_lowercase()
                },
                sensitive,
            },
            Some("regex") => Matcher::Regex(
                regex_lite::RegexBuilder::new(text)
                    .case_insensitive(!sensitive)
                    .size_limit(REGEX_SIZE_LIMIT)
                    .build()
                    .map_err(|_| BadQuery)?,
            ),
            Some(_) => return Err(BadQuery),
        };
        let parts = match raw.parts {
            None => Parts::ALL,
            Some(names) => parts_named(&names)?,
        };
        let since = crate::store::time_bound(&raw.since)?;
        let until = raw
            .until
            .as_deref()
            .map(crate::store::time_bound)
            .transpose()?
            .unwrap_or(now);
        let longest = time::Duration::try_from(settings.max_window).map_err(|_| BadQuery)?;
        if until <= since || until - since > longest {
            return Err(BadQuery);
        }
        Ok(Query {
            matcher,
            parts,
            since,
            until,
            scan: bounded(raw.scan, settings.max_scan)?,
            hits: bounded(raw.hits, settings.max_hits)?,
            cursor: raw
                .cursor
                .map(|text| Cursor::parse(&text).ok_or(BadQuery))
                .transpose()?,
            answer_bytes: None,
            asked: Asked::default(),
        })
    }

    /// Whether `text` holds what the search looks for.
    #[must_use]
    pub fn is_match(&self, text: &str) -> bool {
        match &self.matcher {
            Matcher::Substring {
                text: wanted,
                sensitive: true,
            } => text.contains(wanted.as_str()),
            Matcher::Substring { text: wanted, .. } => {
                text.to_lowercase().contains(wanted.as_str())
            }
            Matcher::Regex(regex) => regex.is_match(text),
        }
    }
}

/// A request's fields, as sent.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    text: String,
    #[serde(rename = "match")]
    mode: Option<String>,
    case: Option<String>,
    parts: Option<Vec<String>>,
    since: String,
    until: Option<String>,
    scan: Option<u64>,
    hits: Option<u64>,
    cursor: Option<String>,
}

/// A count of 1 to `most`, or `most` when none is asked.
fn bounded(asked: Option<u64>, most: u32) -> Result<u32, BadQuery> {
    match asked {
        None => Ok(most),
        Some(n) => u32::try_from(n)
            .ok()
            .filter(|n| (1..=most).contains(n))
            .ok_or(BadQuery),
    }
}

/// The parts named: at least one, each a part a search matches in.
fn parts_named(names: &[String]) -> Result<Parts, BadQuery> {
    if names.is_empty() {
        return Err(BadQuery);
    }
    let mut parts = Parts {
        parties: false,
        subject: false,
        dialog: false,
        analysis: false,
    };
    for name in names {
        match name.as_str() {
            n if n == Part::Parties.name() => parts.parties = true,
            n if n == Part::Subject.name() => parts.subject = true,
            n if n == Part::Dialog.name() => parts.dialog = true,
            n if n == Part::Analysis.name() => parts.analysis = true,
            _ => return Err(BadQuery),
        }
    }
    Ok(parts)
}

/// How many text fields of each part matched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// Party fields matched.
    #[serde(skip_serializing_if = "is_zero")]
    pub parties: u32,
    /// 1 when the subject matched.
    #[serde(skip_serializing_if = "is_zero")]
    pub subject: u32,
    /// Dialog text fields matched.
    #[serde(skip_serializing_if = "is_zero")]
    pub dialog: u32,
    /// Analysis text fields matched.
    #[serde(skip_serializing_if = "is_zero")]
    pub analysis: u32,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's signature")]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Counts {
    /// Whether any part matched.
    #[must_use]
    pub fn is_hit(&self) -> bool {
        self.parties + self.subject + self.dialog + self.analysis > 0
    }
}

/// The party fields a search matches.
const PARTY_FIELDS: [&str; 5] = ["name", "tel", "mailto", "sip", "did"];

/// A query, and the redacted strings of the vCon it is matched in. A
/// reference to a redacted string (core-05 4.1.16) is not text of the
/// conversation: neither the reference nor its type is matched, text on
/// its two sides is matched apart, and the `orig` an entry may keep is
/// not searched.
struct Sought<'a> {
    query: &'a Query,
    redacted: vcon::read::RedactedStrings<'a>,
}

impl Sought<'_> {
    /// 1 when `text`, one string value of the vCon, matches.
    fn hit(&self, text: &str) -> u32 {
        if !self.redacted.redacts(text) {
            return u32::from(self.query.is_match(text));
        }
        u32::from(self.redacted.pieces(text).any(
            |piece| matches!(piece, vcon::read::Piece::Text(said) if self.query.is_match(said)),
        ))
    }
}

/// The fields of `vcon` that match `query`, counted by part.
fn counted(vcon: &Map<String, Value>, query: &Query) -> Counts {
    let mut counts = Counts::default();
    let matcher = Sought {
        query,
        redacted: vcon::read::RedactedStrings::of(vcon),
    };
    if query.parts.parties {
        for party in items(vcon.get("parties")) {
            for field in PARTY_FIELDS {
                if let Some(text) = party.get(field).and_then(Value::as_str) {
                    counts.parties += matcher.hit(text);
                }
            }
        }
    }
    if query.parts.subject
        && let Some(text) = vcon.get("subject").and_then(Value::as_str)
    {
        counts.subject = matcher.hit(text);
    }
    if query.parts.dialog {
        counts.dialog = bodies(items(vcon.get("dialog")), &matcher);
    }
    if query.parts.analysis {
        counts.analysis = bodies(items(vcon.get("analysis")), &matcher);
    }
    counts
}

fn items(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The text fields of the inline bodies of `items` (dialogs or analyses)
/// that match: a body by its encoding, never one held at a url. A body
/// under `base64url` is bytes, not a string of the vCon, so no reference
/// is read in it.
fn bodies(items: &[Value], matcher: &Sought<'_>) -> u32 {
    let mut matched = 0;
    for item in items {
        let encoding = item.get("encoding").and_then(Value::as_str);
        match item.get("body") {
            Some(Value::String(text)) => match encoding {
                Some("json") => match crate::masked::json(text) {
                    Some(inner) => matched += strings(&inner, matcher),
                    None => matched += matcher.hit(text),
                },
                Some("base64url") => {
                    let mediatype = item.get("mediatype").and_then(Value::as_str);
                    let textual = mediatype.is_some_and(|m| {
                        m.starts_with("text/") || m.starts_with("application/json")
                    });
                    if textual && let Ok(bytes) = crate::masked::FORGIVING.decode(text) {
                        matched +=
                            u32::from(matcher.query.is_match(&String::from_utf8_lossy(&bytes)));
                    }
                }
                _ => matched += matcher.hit(text),
            },
            Some(inner @ (Value::Object(_) | Value::Array(_))) => {
                matched += strings(inner, matcher);
            }
            _ => {}
        }
    }
    matched
}

/// The string values in `value` that match; keys never.
fn strings(value: &Value, matcher: &Sought<'_>) -> u32 {
    match value {
        Value::String(text) => matcher.hit(text),
        Value::Array(items) => items.iter().map(|item| strings(item, matcher)).sum(),
        Value::Object(object) => object.values().map(|item| strings(item, matcher)).sum(),
        _ => 0,
    }
}

/// What a search made of one stored body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Examined {
    /// An encrypted (JWE) vCon: the server cannot read it.
    Encrypted,
    /// Larger, inflated, than a search reads.
    TooLarge,
    /// Not a vCon object a search can read.
    NotJson,
    /// Read; the counts of its matches.
    Read(Counts),
}

/// Matches `query` in one stored body: gzipped as it arrived when `gzip`,
/// of `form`, read only up to `limit` bytes inflated.
#[must_use]
pub fn examine(body: &[u8], gzip: bool, form: vcon::Form, limit: u64, query: &Query) -> Examined {
    if form == vcon::Form::Encrypted {
        return Examined::Encrypted;
    }
    let inflated;
    let bytes: &[u8] = if gzip {
        let mut out = Vec::new();
        let mut reader = flate2::read::GzDecoder::new(body).take(limit.saturating_add(1));
        if reader.read_to_end(&mut out).is_err() {
            return Examined::NotJson;
        }
        inflated = zeroize::Zeroizing::new(out);
        &inflated
    } else {
        body
    };
    if u64::try_from(bytes.len()).map_or(true, |n| n > limit) {
        return Examined::TooLarge;
    }
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    match crate::masked::readable(text) {
        Some(vcon) => Examined::Read(counted(&vcon, query)),
        None if json_memory(text.as_bytes(), MAX_JSON_MEMORY).is_none() => Examined::TooLarge,
        None => Examined::NotJson,
    }
}

/// Why the gate refused a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The key or its tenant made its minute's calls; `first` is the first
    /// refusal of that window, which is recorded (the rest are counted).
    Limited {
        /// When the minute ends.
        retry: Duration,
        /// Whether this is the window's first refusal.
        first: bool,
    },
    /// The server's or the tenant's searches are all running.
    Busy,
}

/// A minute's calls, and whether a refusal was recorded in it.
#[derive(Debug, Clone, Copy)]
struct Window {
    start: Instant,
    calls: u32,
    refused: bool,
}

#[derive(Debug, Default)]
struct Held {
    keys: HashMap<KeyId, Window>,
    tenants: HashMap<TenantId, Window>,
    running: Vec<TenantId>,
}

/// The rate and the running searches, shared by the route and the tool.
#[derive(Debug, Clone, Default)]
pub struct Gate(Arc<Mutex<Held>>);

/// A running search's place; dropping it frees the place.
#[derive(Debug)]
pub struct Slot {
    gate: Gate,
    tenant: TenantId,
}

impl Drop for Slot {
    fn drop(&mut self) {
        // The gate holds counts only, each changed in one step, so a lock a
        // panic left behind still holds whole counts.
        let mut held = self.gate.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = held.running.iter().position(|t| *t == self.tenant) {
            held.running.swap_remove(at);
        }
    }
}

/// The length of a rate window.
const MINUTE: Duration = Duration::from_secs(60);

/// Past this many keys or tenants in a table, windows that have ended are
/// dropped.
const KEPT: usize = 4096;

/// The window of `id` in `table` at `now`: a new one once a minute ended.
fn window<K: std::hash::Hash + Eq + Copy>(
    table: &mut HashMap<K, Window>,
    id: K,
    now: Instant,
) -> &mut Window {
    if table.len() > KEPT {
        table.retain(|_, w| now.saturating_duration_since(w.start) < MINUTE);
    }
    let w = table.entry(id).or_insert(Window {
        start: now,
        calls: 0,
        refused: false,
    });
    if now.saturating_duration_since(w.start) >= MINUTE {
        *w = Window {
            start: now,
            calls: 0,
            refused: false,
        };
    }
    w
}

/// What is left of a window at `now`.
fn rest(w: &Window, now: Instant) -> Duration {
    MINUTE.saturating_sub(now.saturating_duration_since(w.start))
}

impl Gate {
    /// Takes a place for a search by `key` of `tenant` at `now`: one call
    /// of the key's and the tenant's minute, and a running place.
    ///
    /// # Errors
    ///
    /// [`Refused`] when the minute's calls are made or no place is free.
    pub fn take(
        &self,
        key: KeyId,
        tenant: TenantId,
        settings: &Settings,
        now: Instant,
    ) -> Result<Slot, Refused> {
        let mut guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let held = &mut *guard;
        let running = u32::try_from(held.running.len()).unwrap_or(u32::MAX);
        if held.running.contains(&tenant) || running >= settings.concurrent {
            return Err(Refused::Busy);
        }
        let tenant_window = *window(&mut held.tenants, tenant, now);
        let key_window = window(&mut held.keys, key, now);
        let key_full = key_window.calls >= settings.per_key;
        let tenant_full = tenant_window.calls >= settings.per_tenant;
        if key_full || tenant_full {
            let mut retry = Duration::ZERO;
            if key_full {
                retry = retry.max(rest(key_window, now));
            }
            if tenant_full {
                retry = retry.max(rest(&tenant_window, now));
            }
            let first = !key_window.refused;
            key_window.refused = true;
            return Err(Refused::Limited { retry, first });
        }
        key_window.calls += 1;
        window(&mut held.tenants, tenant, now).calls += 1;
        held.running.push(tenant);
        drop(guard);
        Ok(Slot {
            gate: self.clone(),
            tenant,
        })
    }
}

/// What App keeps for search: its settings and its gate.
#[derive(Debug, Clone, Default)]
pub struct Search {
    /// The configured bounds.
    pub settings: Settings,
    /// The rate and running searches.
    pub gate: Gate,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings::DEFAULT
    }
}
