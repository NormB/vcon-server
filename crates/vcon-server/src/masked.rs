// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The masked view of a vCon (`GET /vcons/{uuid}?view=masked`, and
//! `?view=masked` on the two legal reads): what it holds, without any name,
//! subject, full number, address or content, so a client can show a vCon
//! before anyone reveals a part of it.
//!
//! THIS MODULE IS THE ONE RULE. The console and the terminal UI both show
//! the view the server makes here; neither makes a summary of its own.
//! tests/data/masked-cases.json holds the cases the rule is tested against
//! here, and console-tests/tests/masked-view.spec.js shows each case's
//! summary through the console's display. A change to the rule is a change
//! to the cases.
//!
//! The view also lists the recordings the console plays (`recordings`), so
//! the console offers Play without receiving any content; their types and
//! size limit are the console player's (console/format.js), held equal by
//! tests here.
//!
//! The parts a reveal shows (`section`, `links`, `redaction_notes`) are
//! here and in console/format.js, for the terminal UI, which shows a reveal
//! as the console does. tests/data/reveal-cases.json holds the cases both
//! are tested against.
//!
//! A reference to a redacted string (`__REDACTED_REF_n` with an entry in
//! `redacted_strings`, core-05 4.1.16) is shown in a part as `[redacted
//! TYPE]`, the words an export writes ([`RedactedStrings::shown`]). No
//! part shows an entry's `orig`: only the whole vCon as stored holds it.

use std::borrow::Cow;

use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::{Engine, alphabet};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};
use time::{Date, Month, PrimitiveDateTime, Time, UtcOffset};
use vcon::read::RedactedStrings;
use vcon::rules::Version;

use crate::query::{self, BadQuery};
use crate::reveal::Part;

/// The query parameter that asks a read for a view of the vCon.
pub const PARAMETER: &str = "view";

/// The one view there is: the vCon masked.
pub const MASKED: &str = "masked";

/// Whether a read's query asks for the masked view. A query that does not
/// name the parameter is the read it always was.
///
/// # Errors
///
/// [`BadQuery`] if the query names the parameter and it is not exactly
/// `view=masked`, alone and once.
pub fn from_query(query: Option<&str>) -> Result<bool, BadQuery> {
    if !query::names(query, PARAMETER) {
        return Ok(false);
    }
    let read = query::pairs(query, &[PARAMETER])?;
    match read.get(PARAMETER).map(String::as_str) {
        Some(MASKED) => Ok(true),
        _ => Err(BadQuery),
    }
}

/// The form of each kind of body, and what the subject of an unread one is.
const UNSIGNED: &str = "unsigned";
const SIGNED: &str = "signed (JWS)";
const ENCRYPTED: &str = "encrypted (JWE)";
const NOT_JSON: &str = "not JSON";
const NOT_OBJECT: &str = "not a JSON object";
const NOT_READABLE: &str = "not readable";

/// The dialog types a vCon of 0.4.0 is shown with; any other is not shown.
const DIALOG_TYPES_0_4_0: [&str; 4] = ["recording", "text", "transfer", "incomplete"];

/// The dialog types core-05 defines. It has no `transfer` dialog: a
/// transfer is an event of a session.
const DIALOG_TYPES_0_5_0: [&str; 3] = ["recording", "text", "incomplete"];

/// The Session_Reference types core-05 4.2.8 defines; any other is not
/// shown.
const SESSION_REFERENCE_TYPES: [&str; 4] = ["child", "peer", "precursor", "breakout"];

/// The Event Object types core-05 4.3.1 defines; any other is not shown.
const EVENT_TYPES: [&str; 13] = [
    "join",
    "drop",
    "hold",
    "unhold",
    "mute",
    "unmute",
    "keydown",
    "keyup",
    "consultation-start",
    "blind-transfer",
    "consultative-transfer",
    "transfer-abandoned",
    "channel-contributors",
];

/// The fewest digits a number needs before its last four may be shown.
const MASKABLE_DIGITS: usize = 8;

/// The encodings under which a body is media, not text to read.
const MEDIA_ENCODINGS: [&str; 2] = ["base64url", "base64"];

/// The parts of a vCon that may hold a link, and what one item is called.
const LINKED: [(&str, &str); 3] = [
    ("dialog", "dialog"),
    ("attachments", "attachment"),
    ("analysis", "analysis"),
];

/// Base64url as a browser's `atob` reads it: no padding needed, and bits
/// after the last whole byte ignored.
pub(crate) const FORGIVING: GeneralPurpose = GeneralPurpose::new(
    &alphabet::URL_SAFE,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// A value's items when it is an array, or none.
fn items(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// A field of an object when it is text.
fn text_field<'a>(object: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    object.get(name).and_then(Value::as_str)
}

/// `text` as JSON, or none when it is not that or its values would take more
/// memory than a vCon's may.
pub(crate) fn json(text: &str) -> Option<Value> {
    vcon::read::json_memory(text.as_bytes(), vcon::read::MAX_JSON_MEMORY)?;
    serde_json::from_str(text).ok()
}

/// Base64url JSON as an object, or none when it is anything else. A
/// leading byte order mark is dropped, as a browser's text decoder drops it.
pub(crate) fn decoded(value: Option<&Value>) -> Option<Map<String, Value>> {
    let text = value?.as_str()?;
    // The decoder refuses every other byte that is not of the alphabet.
    if text.is_empty() || text.as_bytes().contains(&b'=') {
        return None;
    }
    let bytes = FORGIVING.decode(text).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    match json(text.strip_prefix('\u{feff}').unwrap_or(text))? {
        Value::Object(object) => Some(object),
        _ => None,
    }
}

/// The vCon object a body holds, for reading its parts: the body itself,
/// or a signed vCon's payload. None for an encrypted vCon and for anything
/// that is not a JSON object ([`json`]). Search (search.rs) reads vCons by
/// this rule too.
pub(crate) fn readable(text: &str) -> Option<Map<String, Value>> {
    let Some(Value::Object(vcon)) = json(text) else {
        return None;
    };
    if vcon.contains_key("ciphertext") {
        return None;
    }
    if vcon.contains_key("payload") && vcon.contains_key("signatures") {
        return decoded(vcon.get("payload"));
    }
    Some(vcon)
}

/// A summary of nothing, in the given form.
fn empty(form: &str, subject: &str) -> Summary {
    Summary {
        form: form.to_owned(),
        created: String::new(),
        subject: subject.to_owned(),
        parties: Vec::new(),
        dialogs: 0,
        dialog: Vec::new(),
        sessions: None,
        session: Vec::new(),
        events: None,
        event: Vec::new(),
        seconds: 0.0,
        attachments: 0,
        analyses: 0,
        links: 0,
        signature: None,
        recordings: Vec::new(),
    }
}

/// The counts and masked parties of an unsigned vCon object.
fn counted(vcon: &Map<String, Value>, form: &str) -> Summary {
    let dialog = items(vcon.get("dialog"));
    let seconds = dialog
        .iter()
        .filter_map(|d| d.get("duration").and_then(Value::as_f64))
        .filter(|duration| *duration > 0.0)
        .fold(0.0, |sum, duration| sum + duration);
    let subject = match text_field(vcon, "subject") {
        Some(subject) if !subject.is_empty() => "present, hidden",
        _ => "none",
    };
    let redacted = RedactedStrings::of(vcon);
    let version = vcon::rules::stored_version(vcon);
    // Sessions and events are parts of a vCon of 0.5.0 alone: in any
    // other vCon a member of that name is not one the view reads.
    let lines = |name: &str, line: fn(&Value, usize) -> String| {
        (version == Version::V0_5_0).then(|| {
            items(vcon.get(name))
                .iter()
                .enumerate()
                .map(|(index, item)| line(item, index))
                .collect::<Vec<String>>()
        })
    };
    let session = lines("sessions", session_line);
    let event = lines("events", event_line);
    Summary {
        form: form.to_owned(),
        created: vcon.get("created_at").map(instant).unwrap_or_default(),
        subject: subject.to_owned(),
        parties: items(vcon.get("parties"))
            .iter()
            .enumerate()
            .map(|(index, party)| party_line_of(party, index, &redacted))
            .collect(),
        dialogs: dialog.len(),
        dialog: dialog
            .iter()
            .enumerate()
            .map(|(index, d)| dialog_line(d, index, version))
            .collect(),
        sessions: session.as_ref().map(Vec::len),
        session: session.unwrap_or_default(),
        events: event.as_ref().map(Vec::len),
        event: event.unwrap_or_default(),
        seconds,
        attachments: items(vcon.get("attachments")).len(),
        analyses: items(vcon.get("analysis")).len(),
        links: links_of(vcon).len(),
        signature: None,
        recordings: recordings_within(vcon, AUDIO_LIMIT),
    }
}

/// Every link in a vCon object, with where it is.
fn links_of(vcon: &Map<String, Value>) -> Vec<Link> {
    let mut found = Vec::new();
    for (part, noun) in LINKED {
        for (index, item) in items(vcon.get(part)).iter().enumerate() {
            if let Some(url) = item.as_object().and_then(|item| text_field(item, "url"))
                && !url.is_empty()
            {
                found.push(Link {
                    place: format!("{noun} {}", index.saturating_add(1)),
                    url: url.to_owned(),
                });
            }
        }
    }
    found
}

/// A vCon's form and counts, its parties masked: the answer of the masked
/// view, with the fields and the words of the console's summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// `unsigned`, `signed (JWS)`, `encrypted (JWE)`, `not JSON` or `not a
    /// JSON object`.
    pub form: String,
    /// When it was made, in UTC (see [`instant`]); empty when not a time.
    pub created: String,
    /// `present, hidden`, `none`, or `not readable`.
    pub subject: String,
    /// One line for each party, masked (see [`party_line`]).
    pub parties: Vec<String>,
    /// How many dialogs it holds.
    pub dialogs: usize,
    /// One line for each dialog, with no content (see [`dialog_line`]).
    pub dialog: Vec<String>,
    /// How many sessions a vCon of 0.5.0 holds; none for any other vCon,
    /// which has no sessions, and from a server older than the field.
    #[serde(default)]
    pub sessions: Option<usize>,
    /// One line for each session of a vCon of 0.5.0, with no content (see
    /// [`session_line`]).
    #[serde(default)]
    pub session: Vec<String>,
    /// How many events a vCon of 0.5.0 holds; none for any other vCon.
    #[serde(default)]
    pub events: Option<usize>,
    /// One line for each event of a vCon of 0.5.0, with no content (see
    /// [`event_line`]).
    #[serde(default)]
    pub event: Vec<String>,
    /// The sum of the dialogs' positive lengths, in seconds.
    #[serde(serialize_with = "as_js_number")]
    pub seconds: f64,
    /// How many attachments it holds.
    pub attachments: usize,
    /// How many analyses it holds.
    pub analyses: usize,
    /// How many links to outside the server it holds.
    pub links: usize,
    /// A signed vCon's first signature header, else none.
    pub signature: Option<Signature>,
    /// The dialogs that hold, inside the vCon, a recording of a type in
    /// [`AUDIO_TYPES`] or [`AUDIO_ALIASES`] and of at most [`AUDIO_LIMIT`]
    /// bytes: the recordings the console plays.
    #[serde(default)]
    pub recordings: Vec<Recording>,
}

/// A recording the console plays: the dialog that holds it, counted from
/// one, and the type it plays as, one of [`AUDIO_TYPES`]. No text of the
/// vCon is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recording {
    /// The dialog's number, counted from one.
    pub dialog: usize,
    /// The type it plays as.
    #[serde(rename = "type")]
    pub r#type: String,
}

/// The most bytes of one recording the console plays: 100 MiB, as
/// `AUDIO_LIMIT` in console/format.js.
pub const AUDIO_LIMIT: u64 = 100 * 1024 * 1024;

/// The audio types the console plays, as `AUDIO_TYPES` in
/// console/format.js.
pub const AUDIO_TYPES: [&str; 4] = ["audio/wav", "audio/mpeg", "audio/ogg", "audio/opus"];

/// Other names producers give the types the console plays, each with the
/// type it is a name for, as `AUDIO_ALIASES` in console/format.js.
pub const AUDIO_ALIASES: [(&str, &str); 6] = [
    ("audio/x-wav", "audio/wav"),
    ("audio/wave", "audio/wav"),
    ("audio/vnd.wave", "audio/wav"),
    ("audio/x-mp3", "audio/mpeg"),
    ("audio/mp3", "audio/mpeg"),
    ("audio/x-ogg", "audio/ogg"),
];

/// The dialogs of `vcon` that hold, inside the vCon, a recording the
/// console plays, of at most `limit` bytes, read without decoding any, as
/// `offered` in console/format.js reads them before a Play.
fn recordings_within(vcon: &Map<String, Value>, limit: u64) -> Vec<Recording> {
    items(vcon.get("dialog"))
        .iter()
        .enumerate()
        .filter_map(|(index, dialog)| {
            let played = played_within(dialog.as_object()?, limit)?;
            Some(Recording {
                dialog: index + 1,
                r#type: played.to_owned(),
            })
        })
        .collect()
}

/// The type a dialog's recording plays as, when the dialog holds, inside
/// the vCon, an encoded recording of a type the console plays and of at
/// most `limit` bytes; else none.
fn played_within(dialog: &Map<String, Value>, limit: u64) -> Option<&'static str> {
    let body = dialog
        .get("body")?
        .as_str()
        .filter(|body| !body.is_empty())?;
    let encoding = dialog.get("encoding")?.as_str()?;
    if !MEDIA_ENCODINGS.contains(&encoding) {
        return None;
    }
    // As format.js: `mediatype` when the dialog names it, else `mimetype`,
    // the name older vCons use; without its parameters, in lower case.
    let declared = match dialog.get("mediatype") {
        Some(named) => named,
        None => dialog.get("mimetype")?,
    };
    let declared = declared
        .as_str()?
        .split(';')
        .next()
        .unwrap_or_default()
        .trim_matches(trimmed_by_javascript)
        .to_lowercase();
    let played = AUDIO_TYPES
        .into_iter()
        .find(|known| *known == declared)
        .or_else(|| {
            AUDIO_ALIASES
                .into_iter()
                .find(|(name, _)| *name == declared)
                .map(|(_, played)| played)
        })?;
    // The size format.js counts: three bytes for each four characters
    // (UTF-16 code units) of the body without its padding.
    let body = body.trim_end_matches('=');
    let characters = if body.is_ascii() {
        body.len()
    } else {
        body.encode_utf16().count()
    } as u64;
    (characters * 3 / 4 <= limit).then_some(played)
}

/// The fields of a signature's headers the view names, each read from the
/// protected header or else from `header` (core-05 6.2.2 allows either);
/// each is empty when neither holds it as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    /// The signing algorithm, such as `ES256`.
    pub alg: String,
    /// The id of the signing key.
    pub kid: String,
    /// The thumbprint of the signing certificate.
    pub x5t: String,
}

/// A number as JSON writes it in JavaScript: a whole number without a
/// fraction, so `30` and not `30.0`.
fn as_js_number<S: Serializer>(value: &f64, to: S) -> Result<S::Ok, S::Error> {
    /// Below this every whole number is exact in a JavaScript number.
    const EXACT: f64 = 9_007_199_254_740_992.0;
    if value.fract() == 0.0 && value.abs() < EXACT {
        // The value is whole and within the exact range, so the
        // conversion keeps it.
        #[expect(clippy::cast_possible_truncation, reason = "whole and below 2^53")]
        to.serialize_i64(*value as i64)
    } else {
        to.serialize_f64(*value)
    }
}

/// A body as the text a browser reads from it: UTF-8, any byte that is not
/// replaced, and a leading byte order mark dropped.
#[must_use]
pub fn text_of(body: &[u8]) -> String {
    text_in(body).into_owned()
}

/// [`text_of`], which copies the body only when it is not UTF-8.
pub(crate) fn text_in(body: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(body.strip_prefix("\u{feff}".as_bytes()).unwrap_or(body))
}

/// What a vCon body holds, without any name, subject, full number or
/// address: its form, counts and masked parties. A signed vCon's payload is
/// read; an encrypted one is not decoded.
#[must_use]
pub fn summary(text: &str) -> Summary {
    let Some(value) = json(text) else {
        return empty(NOT_JSON, NOT_READABLE);
    };
    let Value::Object(vcon) = value else {
        return empty(NOT_OBJECT, NOT_READABLE);
    };
    if vcon.contains_key("ciphertext") {
        return empty(ENCRYPTED, NOT_READABLE);
    }
    if vcon.contains_key("payload") && vcon.contains_key("signatures") {
        let first = items(vcon.get("signatures"))
            .first()
            .and_then(Value::as_object);
        let protected = first.and_then(|first| decoded(first.get("protected")));
        let header = first
            .and_then(|first| first.get("header"))
            .and_then(Value::as_object);
        let field = |name: &str| {
            protected
                .as_ref()
                .and_then(|protected| text_field(protected, name))
                .or_else(|| header.and_then(|header| text_field(header, name)))
                .unwrap_or_default()
                .to_owned()
        };
        let mut made = decoded(vcon.get("payload")).map_or_else(
            || empty(SIGNED, NOT_READABLE),
            |payload| counted(&payload, SIGNED),
        );
        made.signature = Some(Signature {
            alg: field("alg"),
            kid: field("kid"),
            x5t: field("x5t"),
        });
        return made;
    }
    counted(&vcon, UNSIGNED)
}

/// The numbers of an RFC 3339 date-time, `YYYY-MM-DDTHH:MM:SS`, any
/// fraction, then `Z` or `+HH:MM`/`-HH:MM` (either letter in either case):
/// year, month, day, hour, minute, second and the offset in minutes. None
/// for text of any other shape.
fn date_time_numbers(text: &str) -> Option<([u16; 6], i32)> {
    let bytes = text.as_bytes();
    let number = |from: usize, to: usize| -> Option<u16> {
        let digits = bytes.get(from..to)?;
        digits
            .iter()
            .all(u8::is_ascii_digit)
            .then(|| std::str::from_utf8(digits).ok()?.parse().ok())?
    };
    let at = |index: usize, wanted: &[u8]| bytes.get(index).is_some_and(|b| wanted.contains(b));
    if !(at(4, b"-") && at(7, b"-") && at(10, b"Tt") && at(13, b":") && at(16, b":")) {
        return None;
    }
    let fields = [
        number(0, 4)?,
        number(5, 7)?,
        number(8, 10)?,
        number(11, 13)?,
        number(14, 16)?,
        number(17, 19)?,
    ];
    let mut rest = 19;
    if at(rest, b".") {
        let digits = bytes
            .get(rest.saturating_add(1)..)?
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits == 0 {
            return None;
        }
        rest = rest.saturating_add(1).saturating_add(digits);
    }
    let zone = bytes.get(rest..)?;
    let offset = match zone {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let hours = number(rest.saturating_add(1), rest.saturating_add(3))?;
            let minutes = number(rest.saturating_add(4), rest.saturating_add(6))?;
            if hours > 23 || minutes > 59 {
                return None;
            }
            let minutes = i32::from(hours) * 60 + i32::from(minutes);
            if *sign == b'-' { -minutes } else { minutes }
        }
        _ => return None,
    };
    Some((fields, offset))
}

/// A vCon's time as `YYYY-MM-DD HH:MM:SS UTC+00:00`, or empty when it is
/// not an RFC 3339 date-time of a day that exists, in the years 1 to 9999
/// once in UTC. Text that is not a time is never shown.
#[must_use]
pub fn instant(value: &Value) -> String {
    let read = || {
        let (fields, offset) = date_time_numbers(value.as_str()?)?;
        let [year, month, day, hour, minute, second] = fields;
        let date = Date::from_calendar_date(
            i32::from(year),
            Month::try_from(u8::try_from(month).ok()?).ok()?,
            u8::try_from(day).ok()?,
        )
        .ok()?;
        let time = Time::from_hms(
            u8::try_from(hour).ok()?,
            u8::try_from(minute).ok()?,
            u8::try_from(second).ok()?,
        )
        .ok()?;
        let offset = UtcOffset::from_whole_seconds(offset.checked_mul(60)?).ok()?;
        let at = PrimitiveDateTime::new(date, time)
            .assume_offset(offset)
            .checked_to_offset(UtcOffset::UTC)?;
        (1..=9999).contains(&at.year()).then(|| {
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC+00:00",
                at.year(),
                u8::from(at.month()),
                at.day(),
                at.hour(),
                at.minute(),
                at.second()
            )
        })
    };
    read().unwrap_or_default()
}

/// A telephone number as its last four digits, or hidden whole.
#[must_use]
pub fn mask_tel(value: &Value) -> String {
    let digits: Vec<char> = value
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    match digits.len().checked_sub(4) {
        Some(from) if digits.len() >= MASKABLE_DIGITS => {
            let last: String = digits.get(from..).unwrap_or_default().iter().collect();
            format!("number ending {last}")
        }
        _ => "number hidden".to_owned(),
    }
}

/// Whether JavaScript's `trim` removes `c`: its white space and line
/// terminators, the byte order mark among them.
fn trimmed_by_javascript(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

/// An email address as its domain, or hidden whole.
#[must_use]
pub fn mask_mail(value: &Value) -> String {
    let Some(address) = value.as_str() else {
        return "address hidden".to_owned();
    };
    match address.rfind('@') {
        Some(at) if at > 0 => {
            let domain = address
                .get(at.saturating_add(1)..)
                .unwrap_or_default()
                .trim_matches(trimmed_by_javascript)
                .to_lowercase();
            if domain.is_empty() {
                "address hidden".to_owned()
            } else {
                format!("address at {domain}")
            }
        }
        _ => "address hidden".to_owned(),
    }
}

/// Party `index` (from 0) as a line that names what it holds and shows none
/// of it.
#[must_use]
pub fn party_line(party: &Value, index: usize) -> String {
    party_line_of(party, index, &RedactedStrings::default())
}

/// [`party_line`] of a party of a vCon whose redacted strings are
/// `redacted`. A number, an address or a name that holds a reference to
/// one (core-05 4.1.16) is not the party's: the digits of a reference are
/// not the last digits of a number. The line says it is redacted, and
/// shows no part of it and nothing of its entry.
fn party_line_of(party: &Value, index: usize, redacted: &RedactedStrings<'_>) -> String {
    let label = format!("Party {}", index.saturating_add(1));
    let Some(party) = party.as_object() else {
        return format!("{label}: not an object");
    };
    let gone = |value: &Value| value.as_str().is_some_and(|text| redacted.redacts(text));
    let mut parts = Vec::new();
    if let Some(tel) = party.get("tel") {
        parts.push(if gone(tel) {
            "number redacted".to_owned()
        } else {
            mask_tel(tel)
        });
    }
    if let Some(mailto) = party.get("mailto") {
        parts.push(if gone(mailto) {
            "address redacted".to_owned()
        } else {
            mask_mail(mailto)
        });
    }
    if let Some(name) = party.get("name") {
        parts.push(
            if gone(name) {
                "name redacted"
            } else {
                "name hidden"
            }
            .to_owned(),
        );
    }
    if parts.is_empty() {
        format!("{label}: no number, address or name")
    } else {
        format!("{label}: {}", parts.join("; "))
    }
}

/// A value as a party's place in the parties list, if it is one: a whole
/// number, zero or more.
fn place(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .filter(|number| number.fract() == 0.0 && *number >= 0.0)
}

/// A place in a list as its number, counted from one.
fn number_of(place: f64) -> String {
    js_number(place + 1.0)
}

/// A member that holds one place in a list, or a list of them that is not
/// empty, as their numbers counted from one: `party 1`, `parties 1, 2`. A
/// list of one place reads as the one place. None for any other value, and
/// for no value.
fn places(value: Option<&Value>, one: &str, many: &str) -> Option<String> {
    let value = value?;
    if let Some(at) = place(value) {
        return Some(format!("{one} {}", number_of(at)));
    }
    let places: Vec<f64> = value
        .as_array()
        .filter(|list| !list.is_empty())?
        .iter()
        .map(place)
        .collect::<Option<_>>()?;
    let numbers: Vec<String> = places.into_iter().map(number_of).collect();
    let noun = if numbers.len() == 1 { one } else { many };
    Some(format!("{noun} {}", numbers.join(", ")))
}

/// A dialog's or a session's parties as their numbers, counted from one.
fn parties_of(parties: Option<&Value>) -> String {
    places(parties, "party", "parties").unwrap_or_else(|| "no parties".to_owned())
}

/// The member `name` of a part as a time ([`instant`]), or `none` when it
/// is not one.
fn time_of(part: &Map<String, Value>, name: &str, none: &str) -> String {
    let at = part.get(name).map(instant).unwrap_or_default();
    if at.is_empty() { none.to_owned() } else { at }
}

/// The positive `duration` of a dialog or a session, in seconds.
fn length_of(part: &Map<String, Value>) -> String {
    part.get("duration")
        .and_then(Value::as_f64)
        .filter(|duration| *duration > 0.0)
        .map_or_else(|| "no length".to_owned(), |d| format!("{} s", js_number(d)))
}

/// Dialog `index` (from 0) of a vCon stored in the syntax of `version`, as
/// a line with its type, start, length and parties, and whether it has
/// content, never the content or a link. The types named are those of the
/// vCon's own draft: `transfer` is a dialog type of core-04 only. The
/// empty Dialog Object of core-05, which holds the place of a dialog that
/// is not in the vCon, is `empty`.
#[must_use]
pub fn dialog_line(dialog: &Value, index: usize, version: Version) -> String {
    let label = format!("Dialog {}", index.saturating_add(1));
    let Some(dialog) = dialog.as_object() else {
        return format!("{label}: not an object");
    };
    let types: &[&str] = if version == Version::V0_5_0 {
        if dialog.is_empty() {
            return format!("{label}: empty");
        }
        &DIALOG_TYPES_0_5_0
    } else {
        &DIALOG_TYPES_0_4_0
    };
    let kind = text_field(dialog, "type")
        .filter(|kind| types.contains(kind))
        .unwrap_or("other type");
    let start = time_of(dialog, "start", "no start");
    let length = length_of(dialog);
    let present = |name: &str| text_field(dialog, name).is_some_and(|text| !text.is_empty());
    let content = if present("body") {
        "content hidden"
    } else if present("url") {
        "content at a link outside the server"
    } else {
        "no content"
    };
    format!(
        "{label}: {kind}, {start}, {length}, {}; {content}",
        parties_of(dialog.get("parties"))
    )
}

/// Session `index` (from 0) of a vCon of 0.5.0, as a line with its start,
/// length, parties and dialogs, then its originator, the sessions it
/// refers to with the type of each reference, and whether it has a
/// `session_id`, each when it has one. A session's `session_id` names the
/// call and a reference's `description` is free text: neither is shown.
/// A reference's type is named when it is one core-05 4.2.8 defines.
#[must_use]
pub fn session_line(session: &Value, index: usize) -> String {
    let label = format!("Session {}", index.saturating_add(1));
    let Some(session) = session.as_object() else {
        return format!("{label}: not an object");
    };
    let mut line = format!(
        "{label}: {}, {}, {}; {}",
        time_of(session, "start", "no start"),
        length_of(session),
        parties_of(session.get("parties")),
        places(session.get("dialog"), "dialog", "dialogs")
            .unwrap_or_else(|| "no dialogs".to_owned())
    );
    if let Some(originator) = session.get("originator").and_then(place) {
        line.push_str(&format!("; originator party {}", number_of(originator)));
    }
    let referred: Vec<String> = items(session.get("sessions"))
        .iter()
        .filter_map(|reference| {
            let reference = reference.as_object()?;
            let to = reference.get("session").and_then(place)?;
            let kind = text_field(reference, "type")
                .filter(|kind| SESSION_REFERENCE_TYPES.contains(kind))
                .unwrap_or("other type");
            Some(format!("session {} ({kind})", number_of(to)))
        })
        .collect();
    if !referred.is_empty() {
        line.push_str(&format!("; refers to {}", referred.join(", ")));
    }
    if session.contains_key("session_id") {
        line.push_str("; session id hidden");
    }
    line
}

/// Event `index` (from 0) of a vCon of 0.5.0, as a line with its type and
/// time, then each member of core-05 4.3 it has that holds an index, by
/// its number counted from one: the sessions, the party, the dialog, the
/// channel, the contributors, the transferee, the transfer target, the
/// consultation and the target session. The `button` of a key event is
/// what the party pressed, and is said to be there, never shown; a type
/// core-05 4.3.1 does not define and the members of an extension are not
/// shown.
#[must_use]
pub fn event_line(event: &Value, index: usize) -> String {
    let label = format!("Event {}", index.saturating_add(1));
    let Some(event) = event.as_object() else {
        return format!("{label}: not an object");
    };
    let kind = text_field(event, "type")
        .filter(|kind| EVENT_TYPES.contains(kind))
        .unwrap_or("other type");
    let mut line = format!("{label}: {kind}, {}", time_of(event, "time", "no time"));
    let one = |name: &str, what: &str| {
        event
            .get(name)
            .and_then(place)
            .map(|at| format!("{what} {}", number_of(at)))
    };
    let contributors = match event.get("contributors") {
        Some(Value::Null) => Some("no contributors".to_owned()),
        named => places(named, "party", "parties").map(|who| format!("contributors {who}")),
    };
    let parts = [
        places(event.get("sessions"), "session", "sessions"),
        one("party", "party"),
        one("dialog", "dialog"),
        one("channel", "channel"),
        contributors,
        event
            .contains_key("button")
            .then(|| "button hidden".to_owned()),
        one("transferee", "transferee party"),
        one("transfer_target", "target party"),
        one("consultation", "consultation session"),
        one("target_session", "target session"),
    ];
    for part in parts.into_iter().flatten() {
        line.push_str("; ");
        line.push_str(&part);
    }
    line
}

/// A number as JavaScript writes it in text: `30`, `12.5`, `1e+21`.
#[must_use]
pub fn js_number(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let size = value.abs();
    if size >= 1e21 || size < 1e-6 {
        let written = format!("{value:e}");
        return match written.split_once('e') {
            Some((digits, power)) if !power.starts_with('-') => format!("{digits}e+{power}"),
            _ => written,
        };
    }
    format!("{value}")
}

/// A link of a vCon: where it is (`dialog 1`, `attachment 2`, `analysis
/// 3`) and the address, which is never loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Where the link is, as `dialog 1`.
    pub place: String,
    /// Where it points.
    pub url: String,
}

/// Every link in a vCon body, in the order of the console; none when the
/// body cannot be read in parts. A reference to a redacted string in an
/// address is shown as `[redacted TYPE]`.
#[must_use]
pub fn links(text: &str) -> Vec<Link> {
    let Some(vcon) = readable(text) else {
        return Vec::new();
    };
    let redacted = RedactedStrings::of(&vcon);
    let mut found = links_of(&vcon);
    for link in &mut found {
        if let Cow::Owned(shown) = redacted.shown(&link.url) {
            link.url = shown;
        }
    }
    found
}

/// Every string in `value`, at any depth, with each reference to a
/// redacted string written `[redacted TYPE]`. Member names are not text
/// of the conversation and are left as they are.
fn resolve(value: &mut Value, redacted: &RedactedStrings<'_>) {
    match value {
        Value::String(text) => {
            if let Cow::Owned(shown) = redacted.shown(text) {
                *text = shown;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| resolve(item, redacted)),
        Value::Object(members) => members
            .values_mut()
            .for_each(|item| resolve(item, redacted)),
        _ => {}
    }
}

/// The most entries of `redacted_strings` that [`redaction_notes`] names.
pub const REDACTIONS_NAMED: usize = 20;

/// What a reveal of the whole vCon says above its text when the vCon has
/// redacted strings: how many, and for each of the first
/// [`REDACTIONS_NAMED`], by `ref`, the reference and what it stands for,
/// in the words of a part's reveal and of an export. The text of the vCon
/// is shown as stored, references and `redacted_strings` included, so an
/// entry's `orig` is in it where the vCon keeps one; a line here says
/// which entries do, and shows none. No lines for a vCon without redacted
/// strings and for a body that cannot be read in parts.
#[must_use]
pub fn redaction_notes(text: &str) -> Vec<String> {
    let Some(vcon) = readable(text) else {
        return Vec::new();
    };
    let redacted = RedactedStrings::of(&vcon);
    if redacted.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![format!(
        "Redacted strings: {}. Each reference in the text below stands for text that was \
         taken out of the vCon:",
        redacted.len()
    )];
    lines.extend(redacted.iter().take(REDACTIONS_NAMED).map(|entry| {
        format!(
            "__REDACTED_REF_{} is [redacted {}]{}",
            entry.reference,
            entry.kind,
            if entry.orig.is_some() {
                "; its entry in redacted_strings holds the original text"
            } else {
                ""
            }
        )
    }));
    if let Some(more) = redacted
        .len()
        .checked_sub(REDACTIONS_NAMED)
        .filter(|n| *n > 0)
    {
        lines.push(format!("and {more} more"));
    }
    lines
}

/// The most characters of a vCon shown at once: 2 MiB, as in the console.
pub const DISPLAY_LIMIT: usize = 2 * 1024 * 1024;

/// `text` cut at [`DISPLAY_LIMIT`] characters, and how many were left out.
#[must_use]
pub fn shown(text: &str) -> (&str, usize) {
    match text.char_indices().nth(DISPLAY_LIMIT) {
        Some((cut, _)) => {
            let (kept, left) = text.split_at(cut);
            (kept, left.chars().count())
        }
        None => (text, 0),
    }
}

/// Items as indented JSON, with inline media named by its size, not shown,
/// and each reference to a redacted string written `[redacted TYPE]`;
/// `none` for no items.
fn listed(value: Option<&Value>, redacted: &RedactedStrings<'_>) -> String {
    let made = items(value);
    if made.is_empty() {
        return "none".to_owned();
    }
    let readable: Vec<Value> = made
        .iter()
        .map(|item| {
            let mut item = item.clone();
            if let Some(object) = item.as_object_mut()
                && let Some(encoding) = text_field(object, "encoding")
                    .filter(|encoding| MEDIA_ENCODINGS.contains(encoding))
                    .map(str::to_owned)
                && let Some(length) =
                    text_field(object, "body").map(|body| body.encode_utf16().count())
            {
                object.insert(
                    "body".to_owned(),
                    Value::String(format!("[{length} characters of {encoding}, not shown]")),
                );
            }
            if !redacted.is_empty() {
                resolve(&mut item, redacted);
            }
            item
        })
        .collect();
    let text = serde_json::to_string_pretty(&readable).unwrap_or_default();
    shown(&text).0.to_owned()
}

/// One part of a vCon body as text, as the console shows a reveal of it:
/// the parties, the dialog or the analysis as indented JSON with inline
/// media named by its size, or the subject. A reference to a redacted
/// string is written `[redacted TYPE]` in each, and no part holds
/// `redacted_strings`, so none shows an `orig`. None for any other part
/// and for a body that cannot be read in parts.
#[must_use]
pub fn section(text: &str, part: Part) -> Option<String> {
    let vcon = readable(text)?;
    let redacted = RedactedStrings::of(&vcon);
    match part {
        Part::Parties => Some(listed(vcon.get("parties"), &redacted)),
        Part::Dialog => Some(listed(vcon.get("dialog"), &redacted)),
        Part::Analysis => Some(listed(vcon.get("analysis"), &redacted)),
        Part::Subject => Some(
            text_field(&vcon, "subject")
                .filter(|subject| !subject.is_empty())
                .map_or_else(
                    || "none".to_owned(),
                    // Cut as the other parts are, by `listed`.
                    |subject| shown(&redacted.shown(subject)).0.to_owned(),
                ),
        ),
        Part::Links | Part::All | Part::Audio => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The cases of the rule; the console's display is tested against them
    /// too (console-tests/tests/masked-view.spec.js).
    const CASES: &str = include_str!("../tests/data/masked-cases.json");

    fn cases() -> Vec<(String, String, Value)> {
        let cases: Vec<Value> = serde_json::from_str(CASES).expect("the cases are JSON");
        cases
            .into_iter()
            .map(|case| {
                (
                    case["name"].as_str().expect("a name").to_owned(),
                    case["body"].as_str().expect("a body").to_owned(),
                    case["summary"].clone(),
                )
            })
            .collect()
    }

    fn masked(vcon: &Value) -> Summary {
        summary(&vcon.to_string())
    }

    // Success.

    #[test]
    fn each_case_is_summarized_as_the_case_states() {
        let cases = cases();
        assert!(cases.len() > 20, "there are cases to compare");
        for (name, body, wanted) in cases {
            let made = serde_json::to_value(summary(&body)).expect("a summary is JSON");
            assert_eq!(made, wanted, "the case {name}");
        }
    }

    /// A payload is of the base64url alphabet alone: padding and every other
    /// byte are refused, wherever they stand.
    #[test]
    fn a_payload_holds_no_character_outside_the_alphabet() {
        // {"a":1}, then with a space so that it ends in two digits.
        for payload in ["eyJhIjoxfQ", "eyJhIjoxfSA"] {
            let read = |text: String| decoded(Some(&Value::String(text))).is_some();
            assert!(read(payload.to_owned()), "{payload} is read");
            for c in (0..=0xff_u8).map(char::from) {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    continue;
                }
                for at in 0..=payload.len() {
                    let (start, end) = payload.split_at(at);
                    assert!(!read(format!("{start}{c}{end}")), "{c:?} at {at}");
                    assert!(!read(format!("{start}{c}{c}{end}")), "two {c:?} at {at}");
                }
            }
        }
        assert!(decoded(Some(&json!(""))).is_none(), "empty");
    }

    #[test]
    fn a_body_is_read_as_a_browser_reads_it() {
        for (body, text) in [
            (b"{}".as_slice(), "{}"),
            (b"\xef\xbb\xbf{}", "{}"),
            (b"\xef\xbb\xbf\xef\xbb\xbf{}", "\u{feff}{}"),
            (b"\xef\xbb\xbf\xff{}", "\u{fffd}{}"),
            (b"\xef\xbb", "\u{fffd}"),
            (b"", ""),
        ] {
            assert_eq!(text_of(body), text, "{body:?}");
        }
    }

    #[test]
    fn view_masked_alone_asks_for_the_masked_view() {
        assert_eq!(from_query(Some("view=masked")), Ok(true), "the view");
    }

    #[test]
    fn a_read_without_the_parameter_is_not_the_masked_view() {
        for query in [None, Some(""), Some("reveal=all"), Some("viewed=masked")] {
            assert_eq!(from_query(query), Ok(false), "{query:?}");
        }
    }

    #[test]
    fn a_number_shows_its_last_four_digits() {
        assert_eq!(
            mask_tel(&json!("+1 212 555 0142")),
            "number ending 0142",
            "masked"
        );
    }

    #[test]
    fn an_address_shows_its_domain_in_lower_case() {
        assert_eq!(
            mask_mail(&json!("ada@Example.COM")),
            "address at example.com",
            "masked"
        );
    }

    #[test]
    fn a_party_line_names_number_address_and_name_in_that_order() {
        let party =
            json!({"name": "Ada Example", "mailto": "ada@example.com", "tel": "+12125550142"});
        assert_eq!(
            party_line(&party, 2),
            "Party 3: number ending 0142; address at example.com; name hidden",
            "the line"
        );
    }

    #[test]
    fn a_dialog_line_shows_type_start_length_and_parties_and_no_content() {
        let dialog = json!({"type": "text", "start": "2026-11-10T09:15:05Z", "duration": 30,
            "parties": [0, 1], "body": "Ada said hello"});
        let line = dialog_line(&dialog, 0, Version::V0_4_0);
        assert_eq!(
            line,
            "Dialog 1: text, 2026-11-10 09:15:05 UTC+00:00, 30 s, parties 1, 2; content hidden",
            "the line"
        );
        assert!(!line.contains("hello"), "no content");
    }

    #[test]
    fn a_dialog_of_0_5_0_is_named_by_the_types_core_05_has() {
        let transfer = json!({"type": "transfer", "start": "2026-11-10T09:15:05Z",
            "duration": 30, "parties": [0, 1]});
        assert_eq!(
            dialog_line(&transfer, 0, Version::V0_4_0),
            "Dialog 1: transfer, 2026-11-10 09:15:05 UTC+00:00, 30 s, parties 1, 2; no content",
            "core-04 has a transfer dialog"
        );
        assert_eq!(
            dialog_line(&transfer, 0, Version::V0_5_0),
            "Dialog 1: other type, 2026-11-10 09:15:05 UTC+00:00, 30 s, parties 1, 2; no content",
            "core-05 has none: a transfer is an event"
        );
        assert_eq!(
            dialog_line(&json!({}), 2, Version::V0_5_0),
            "Dialog 3: empty",
            "the empty Dialog Object of core-05 holds a place"
        );
        let summary = masked(&json!({
            "vcon": "0.5.0",
            "sessions": [{"dialog": [1]}],
            "dialog": [{}, {"type": "text", "parties": 0}]
        }));
        assert_eq!(summary.dialogs, 2, "both entries are counted");
        assert_eq!(
            summary.dialog[0], "Dialog 1: empty",
            "the place that is held"
        );
    }

    #[test]
    fn a_time_with_an_offset_is_shown_in_utc() {
        assert_eq!(
            instant(&json!("2026-11-10T11:15:00+02:00")),
            "2026-11-10 09:15:00 UTC+00:00",
            "in UTC"
        );
    }

    #[test]
    fn a_whole_number_of_seconds_is_written_without_a_fraction() {
        let made =
            serde_json::to_string(&masked(&json!({"dialog": [{"duration": 30}]}))).expect("JSON");
        assert!(made.contains(r#""seconds":30,"#), "{made}");
    }

    #[test]
    fn numbers_are_written_as_javascript_writes_them() {
        for (number, text) in [
            (30.0, "30"),
            (12.5, "12.5"),
            (1e21, "1e+21"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (1e20, "100000000000000000000"),
            (0.1 + 0.2, "0.30000000000000004"),
        ] {
            assert_eq!(js_number(number), text, "{number}");
        }
    }

    #[test]
    fn a_signed_vcons_header_names_its_algorithm_key_and_thumbprint() {
        let cases = cases();
        let (_, body, _) = cases
            .iter()
            .find(|(name, _, _)| name == "a signed vCon")
            .expect("the signed case");
        let made = summary(body);
        assert_eq!(made.form, "signed (JWS)", "the form");
        assert_eq!(
            made.signature,
            Some(Signature {
                alg: "ES256".to_owned(),
                kid: "key-1".to_owned(),
                x5t: "x5t-example".to_owned()
            }),
            "the header"
        );
    }

    /// core-05 6.2.2: `alg` is in either header, and the chain's `x5t`
    /// beside `x5c` in `header`.
    #[test]
    fn a_signature_is_named_from_either_header() {
        let cases = cases();
        for (name, signature) in [
            (
                "a signed vCon with alg protected and the rest in its header",
                ("RS256", "key-3", "x5t-example"),
            ),
            (
                "a signed vCon with no protected header",
                ("RS256", "key-4", ""),
            ),
            (
                "a signed vCon whose protected header is preferred to its header",
                ("ES256", "key-5", "x5t-example"),
            ),
        ] {
            let (_, body, _) = cases
                .iter()
                .find(|(case, _, _)| case == name)
                .unwrap_or_else(|| panic!("the case {name:?}"));
            let (alg, kid, x5t) = signature;
            assert_eq!(
                summary(body).signature,
                Some(Signature {
                    alg: alg.to_owned(),
                    kid: kid.to_owned(),
                    x5t: x5t.to_owned()
                }),
                "{name}"
            );
        }
    }

    #[test]
    fn links_say_where_they_are_in_the_consoles_order() {
        let vcon = json!({"analysis": [{"url": "https://a.example.com/t"}],
            "dialog": [{"url": "https://media.example.com/a.wav"}, {"body": "x"}],
            "attachments": [{}, {"url": "https://files.example.com/x.pdf"}]});
        let found: Vec<(String, String)> = links(&vcon.to_string())
            .into_iter()
            .map(|link| (link.place, link.url))
            .collect();
        assert_eq!(
            found,
            [
                (
                    "dialog 1".to_owned(),
                    "https://media.example.com/a.wav".to_owned()
                ),
                (
                    "attachment 2".to_owned(),
                    "https://files.example.com/x.pdf".to_owned()
                ),
                (
                    "analysis 1".to_owned(),
                    "https://a.example.com/t".to_owned()
                ),
            ],
            "the links"
        );
    }

    #[test]
    fn a_section_shows_the_part_with_inline_media_named_by_its_size() {
        let vcon = json!({"dialog": [{"type": "recording", "encoding": "base64url", "body": "AAAABBBB"}],
            "subject": "Renewal", "parties": [{"name": "Ada Example"}]});
        let text = vcon.to_string();
        let dialog = section(&text, Part::Dialog).expect("a dialog section");
        assert!(
            dialog.contains("[8 characters of base64url, not shown]"),
            "{dialog}"
        );
        assert!(!dialog.contains("AAAABBBB"), "{dialog}");
        assert_eq!(
            section(&text, Part::Subject).as_deref(),
            Some("Renewal"),
            "the subject"
        );
        let parties = section(&text, Part::Parties).expect("a parties section");
        assert!(parties.contains("Ada Example"), "{parties}");
    }

    // Failure.

    #[test]
    fn a_view_other_than_masked_is_refused() {
        for query in ["view=whole", "view=MASKED", "view=masked2", "view="] {
            assert_eq!(from_query(Some(query)), Err(BadQuery), "{query}");
        }
    }

    #[test]
    fn the_view_given_twice_is_refused() {
        for query in ["view=masked&view=masked", "view=masked&view=whole"] {
            assert_eq!(from_query(Some(query)), Err(BadQuery), "{query}");
        }
    }

    /// The masked view and a reveal are two answers: one read cannot ask
    /// for both.
    #[test]
    fn the_view_beside_a_reveal_or_another_parameter_is_refused() {
        for query in [
            "view=masked&reveal=all",
            "reveal=parties&view=masked",
            "limit=3&view=masked",
        ] {
            assert_eq!(from_query(Some(query)), Err(BadQuery), "{query}");
        }
    }

    #[test]
    fn the_parameter_with_no_value_is_refused() {
        for query in ["view", "view&x=1"] {
            assert_eq!(from_query(Some(query)), Err(BadQuery), "{query}");
        }
    }

    #[test]
    fn text_that_is_not_json_is_not_read() {
        let made = summary("{\"subject\":");
        assert_eq!(
            (made.form.as_str(), made.subject.as_str()),
            ("not JSON", "not readable"),
            "not read"
        );
    }

    #[test]
    fn an_encrypted_vcon_is_not_decoded() {
        let made =
            masked(&json!({"ciphertext": "x", "subject": "Renewal", "parties": [{"name": "Ada"}]}));
        assert_eq!(made.form, "encrypted (JWE)", "the form");
        assert!(made.parties.is_empty(), "no party is read");
    }

    #[test]
    fn a_number_too_short_or_not_text_is_hidden_whole() {
        for value in [
            json!("555-0101"),
            json!(2_125_550_142_u64),
            json!(null),
            json!(""),
        ] {
            assert_eq!(mask_tel(&value), "number hidden", "{value}");
        }
    }

    #[test]
    fn an_address_without_a_local_part_or_a_domain_is_hidden_whole() {
        for value in [
            json!("@example.com"),
            json!("ada@"),
            json!("ada@  "),
            json!("ada"),
            json!(7),
        ] {
            assert_eq!(mask_mail(&value), "address hidden", "{value}");
        }
    }

    #[test]
    fn text_that_is_not_a_date_time_is_never_shown() {
        for value in [
            "Ada called about her account",
            "1",
            "Jan 2 2026",
            "2026-11-10T09:15Z",
            "2026-11-10 09:15:00Z",
            "2026-11-10T09:15:00",
            "2026-11-10T09:15:00.Z",
            "x UTC+00:00",
        ] {
            assert_eq!(instant(&json!(value)), "", "{value}");
        }
    }

    #[test]
    fn a_day_hour_second_or_offset_that_does_not_exist_is_no_time() {
        for value in [
            "2026-02-30T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:60:00Z",
            "2026-01-01T23:59:60Z",
            "2026-01-01T00:00:00+24:00",
            "2026-01-01T00:00:00+01:60",
        ] {
            assert_eq!(instant(&json!(value)), "", "{value}");
        }
    }

    #[test]
    fn a_party_or_dialog_that_is_not_an_object_is_named_and_not_read() {
        assert_eq!(
            party_line(&json!("Ada Example"), 0),
            "Party 1: not an object",
            "party"
        );
        assert_eq!(
            dialog_line(&json!(["hello"]), 1, Version::V0_4_0),
            "Dialog 2: not an object",
            "dialog"
        );
    }

    #[test]
    fn a_body_that_cannot_be_read_in_parts_has_no_section_and_no_links() {
        for text in ["{\"ciphertext\":\"x\"}", "[1]", "not JSON"] {
            assert_eq!(section(text, Part::Parties), None, "{text}");
            assert_eq!(links(text), [], "{text}");
        }
    }

    #[test]
    fn only_the_four_parts_have_a_section() {
        let text = json!({"subject": "Renewal"}).to_string();
        for part in [Part::Links, Part::All, Part::Audio] {
            assert_eq!(section(&text, part), None, "{part:?}");
        }
    }

    // Edge.

    #[test]
    fn an_encoded_parameter_is_the_parameter() {
        for query in ["%76iew=masked", "view=%6Dasked", "vi%65w=mask%65d"] {
            assert_eq!(from_query(Some(query)), Ok(true), "{query}");
        }
    }

    #[test]
    fn an_empty_piece_beside_the_view_names_nothing() {
        for query in ["view=masked&", "&view=masked", "&&view=masked&&"] {
            assert_eq!(from_query(Some(query)), Ok(true), "{query}");
        }
    }

    #[test]
    fn a_fraction_of_a_second_is_dropped_not_rounded() {
        assert_eq!(
            instant(&json!("2026-11-10T09:15:00.999999999Z")),
            "2026-11-10 09:15:00 UTC+00:00",
            "dropped"
        );
    }

    #[test]
    fn lower_case_t_and_z_are_read() {
        assert_eq!(
            instant(&json!("2026-11-10t09:15:00z")),
            "2026-11-10 09:15:00 UTC+00:00",
            "read"
        );
    }

    #[test]
    fn a_time_outside_the_years_1_to_9999_in_utc_is_no_time() {
        for value in [
            "9999-12-31T23:30:00-01:00",
            "0001-01-01T00:30:00+01:00",
            "0000-06-01T00:00:00Z",
        ] {
            assert_eq!(instant(&json!(value)), "", "{value}");
        }
        assert_eq!(
            instant(&json!("0001-01-01T00:00:00Z")),
            "0001-01-01 00:00:00 UTC+00:00",
            "year 1"
        );
        assert_eq!(
            instant(&json!("9999-12-31T23:59:59Z")),
            "9999-12-31 23:59:59 UTC+00:00",
            "year 9999"
        );
    }

    #[test]
    fn a_leap_day_is_a_day() {
        assert_eq!(
            instant(&json!("2024-02-29T12:00:00Z")),
            "2024-02-29 12:00:00 UTC+00:00",
            "2024"
        );
        assert_eq!(instant(&json!("2026-02-29T12:00:00Z")), "", "2026 has none");
    }

    #[test]
    fn a_place_written_with_a_fraction_of_zero_is_a_place() {
        let line = dialog_line(
            &json!({"type": "text", "parties": [0.0, 2.0]}),
            0,
            Version::V0_4_0,
        );
        assert!(line.contains("parties 1, 3"), "{line}");
        let line = dialog_line(
            &json!({"type": "text", "parties": [0, 1.5]}),
            0,
            Version::V0_4_0,
        );
        assert!(line.contains("no parties"), "{line}");
    }

    #[test]
    fn a_body_with_a_byte_order_mark_is_read_as_a_browser_reads_it() {
        let text = text_of(b"\xef\xbb\xbf{\"subject\":\"Renewal\"}");
        assert_eq!(
            summary(&text).subject,
            "present, hidden",
            "the mark is dropped"
        );
        assert_eq!(
            text_of(b"{\"a\":\"\xff\"}"),
            "{\"a\":\"\u{fffd}\"}",
            "a bad byte is replaced"
        );
    }

    #[test]
    fn a_domain_loses_the_spaces_javascript_trims() {
        for value in [
            "ada@ example.com\u{a0}",
            "ada@\u{feff}example.com",
            "ada@\texample.com\n",
        ] {
            assert_eq!(
                mask_mail(&json!(value)),
                "address at example.com",
                "{value:?}"
            );
        }
    }

    #[test]
    fn digits_are_counted_across_punctuation_and_only_ascii_digits_count() {
        assert_eq!(
            mask_tel(&json!("+1 (212) 555-0199")),
            "number ending 0199",
            "punctuation"
        );
        assert_eq!(
            mask_tel(&json!("\u{661}\u{662}\u{663}\u{664}5550199")),
            "number hidden",
            "Arabic-Indic digits"
        );
    }

    #[test]
    fn the_summary_holds_no_name_subject_number_or_address() {
        let vcon = json!({"subject": "Ada's divorce", "created_at": "Ada's birthday",
            "parties": [{"name": "Ada Example", "tel": "+12125550142", "mailto": "ada@example.com"}],
            "dialog": [{"type": "text", "start": "Ada's call", "body": "Ada said hello"}]});
        let made = serde_json::to_string(&masked(&vcon)).expect("JSON");
        for hidden in ["Ada", "divorce", "2125550142", "ada@", "hello"] {
            assert!(!made.contains(hidden), "{hidden} in {made}");
        }
    }

    #[test]
    fn a_long_text_is_cut_at_the_limit_and_says_what_was_left_out() {
        let text = "x".repeat(DISPLAY_LIMIT + 5);
        let (kept, left) = shown(&text);
        assert_eq!((kept.len(), left), (DISPLAY_LIMIT, 5), "cut");
        assert_eq!(shown("short"), ("short", 0), "kept whole");
    }

    #[test]
    fn a_long_subject_is_cut_at_the_limit() {
        let text = json!({"subject": "x".repeat(DISPLAY_LIMIT + 5)}).to_string();
        assert_eq!(
            section(&text, Part::Subject).map(|shown| shown.len()),
            Some(DISPLAY_LIMIT),
            "as the other parts are"
        );
    }

    #[test]
    fn a_summary_read_back_is_the_summary() {
        let made =
            masked(&json!({"dialog": [{"duration": 12.5}], "parties": [{"tel": "+12125550142"}]}));
        let text = serde_json::to_string(&made).expect("JSON");
        let back: Summary = serde_json::from_str(&text).expect("read back");
        assert_eq!(back, made, "the same");
    }

    #[test]
    fn an_empty_list_section_says_none() {
        let text = json!({"analysis": []}).to_string();
        assert_eq!(
            section(&text, Part::Analysis).as_deref(),
            Some("none"),
            "no analysis"
        );
        assert_eq!(
            section(&text, Part::Subject).as_deref(),
            Some("none"),
            "no subject"
        );
    }

    // The recordings the console plays, listed by the view.

    /// A dialog holding `body` as an inline recording declared as `type`.
    fn inline(body: &str, declared: &str) -> Value {
        json!({"type": "recording", "body": body, "encoding": "base64url", "mediatype": declared})
    }

    fn listed(dialogs: &[Value], limit: u64) -> Vec<Recording> {
        let vcon = json!({ "dialog": dialogs });
        recordings_within(vcon.as_object().expect("an object"), limit)
    }

    fn recording(dialog: usize, played: &str) -> Recording {
        Recording {
            dialog,
            r#type: played.to_owned(),
        }
    }

    #[test]
    fn a_recording_the_console_plays_is_listed_by_its_dialog_number() {
        let made = masked(&json!({"dialog": [{"type": "text"}, inline("AAAA", "audio/wav")]}));
        assert_eq!(
            made.recordings,
            vec![recording(2, "audio/wav")],
            "the second dialog"
        );
    }

    #[test]
    fn a_recording_is_listed_as_the_type_it_plays_as_not_the_name_it_was_given() {
        for (declared, played) in [
            ("audio/x-wav", "audio/wav"),
            ("audio/wave", "audio/wav"),
            ("audio/vnd.wave", "audio/wav"),
            ("audio/x-mp3", "audio/mpeg"),
            ("audio/mp3", "audio/mpeg"),
            ("audio/x-ogg", "audio/ogg"),
            ("audio/opus", "audio/opus"),
        ] {
            assert_eq!(
                listed(&[inline("AAAA", declared)], 100),
                vec![recording(1, played)],
                "{declared}"
            );
        }
    }

    #[test]
    fn a_recording_of_the_size_limit_is_listed() {
        // Four characters of base64 are three bytes.
        assert_eq!(
            listed(&[inline("AAAA", "audio/wav")], 3),
            vec![recording(1, "audio/wav")],
            "at the limit"
        );
    }

    #[test]
    fn the_padding_of_a_body_is_not_counted_in_its_size() {
        // "AAA=" is two bytes once its padding is dropped.
        assert_eq!(
            listed(&[inline("AAA=", "audio/wav")], 2),
            vec![recording(1, "audio/wav")],
            "two bytes"
        );
    }

    #[test]
    fn the_view_lists_the_recordings_up_to_the_consoles_limit() {
        assert_eq!(AUDIO_LIMIT, 100 * 1024 * 1024, "100 MiB");
        let console = include_str!("../console/format.js");
        assert!(
            console.contains("export const AUDIO_LIMIT = 100 * 1024 * 1024;"),
            "format.js plays the same size"
        );
    }

    #[test]
    fn the_view_lists_the_types_and_names_the_console_plays() {
        let console = include_str!("../console/format.js");
        let types = AUDIO_TYPES
            .iter()
            .map(|t| format!("\"{t}\""))
            .collect::<Vec<_>>()
            .join(", ");
        assert!(
            console.contains(&format!(
                "export const AUDIO_TYPES = Object.freeze([{types}]);"
            )),
            "format.js plays {types}"
        );
        for (name, played) in AUDIO_ALIASES {
            assert!(
                console.contains(&format!("  \"{name}\": \"{played}\",\n")),
                "format.js plays {name} as {played}"
            );
        }
        assert_eq!(
            console.matches("\": \"audio/").count(),
            AUDIO_ALIASES.len(),
            "format.js has no other name"
        );
    }

    #[test]
    fn a_summary_without_recordings_reads_back_with_none() {
        let mut made = serde_json::to_value(masked(&json!({}))).expect("JSON");
        made.as_object_mut()
            .expect("an object")
            .remove("recordings");
        let back: Summary = serde_json::from_value(made).expect("read back");
        assert!(back.recordings.is_empty(), "none");
    }

    #[test]
    fn a_recording_reads_back_as_the_same_recording() {
        let made = masked(&json!({"dialog": [inline("AAAA", "audio/ogg")]}));
        let text = serde_json::to_string(&made).expect("JSON");
        assert!(
            text.contains(r#""recordings":[{"dialog":1,"type":"audio/ogg"}]"#),
            "{text}"
        );
        let back: Summary = serde_json::from_str(&text).expect("read back");
        assert_eq!(back, made, "the same");
    }

    #[test]
    fn a_recording_over_the_size_limit_is_not_listed() {
        assert_eq!(
            listed(&[inline("AAAA", "audio/wav")], 2),
            vec![],
            "one byte over"
        );
    }

    #[test]
    fn a_recording_kept_at_a_link_is_not_listed() {
        let dialog = json!({"type": "recording", "url": "https://media.example.com/a.wav", "mediatype": "audio/wav"});
        assert_eq!(listed(&[dialog], 100), vec![], "at a link");
    }

    #[test]
    fn a_body_that_is_not_encoded_media_is_not_listed() {
        for encoding in [
            json!("none"),
            json!("json"),
            json!(""),
            json!(null),
            json!(64),
        ] {
            let dialog = json!({"body": "AAAA", "encoding": encoding, "mediatype": "audio/wav"});
            assert_eq!(listed(&[dialog], 100), vec![], "{encoding}");
        }
    }

    #[test]
    fn a_body_that_is_not_text_is_not_listed() {
        for body in [json!(null), json!(7), json!(["AAAA"]), json!("")] {
            let dialog = json!({"body": body, "encoding": "base64", "mediatype": "audio/wav"});
            assert_eq!(listed(&[dialog], 100), vec![], "{body}");
        }
    }

    #[test]
    fn a_type_the_console_does_not_play_is_not_listed() {
        for declared in [
            "video/mp4",
            "application/ogg",
            "audio/flac",
            "audio",
            "",
            "  ",
        ] {
            assert_eq!(
                listed(&[inline("AAAA", declared)], 100),
                vec![],
                "{declared:?}"
            );
        }
    }

    #[test]
    fn a_recording_that_declares_no_type_is_not_listed() {
        let dialog = json!({"body": "AAAA", "encoding": "base64url"});
        assert_eq!(listed(&[dialog], 100), vec![], "no type");
    }

    #[test]
    fn a_media_type_that_is_not_text_hides_the_older_name() {
        // As in format.js: `mediatype` is read when present, so `mimetype`
        // is not read in its place.
        let dialog = json!({"body": "AAAA", "encoding": "base64url", "mediatype": 7, "mimetype": "audio/wav"});
        assert_eq!(listed(&[dialog], 100), vec![], "no type");
    }

    #[test]
    fn an_encrypted_or_unreadable_vcon_lists_no_recording() {
        for text in [
            json!({"ciphertext": "x", "dialog": [inline("AAAA", "audio/wav")]}).to_string(),
            "not JSON".to_owned(),
            "[]".to_owned(),
        ] {
            assert_eq!(summary(&text).recordings, vec![], "{text}");
        }
    }

    #[test]
    fn the_older_name_of_the_media_type_is_read_when_there_is_no_media_type() {
        let dialog = json!({"body": "AAAA", "encoding": "base64", "mimetype": "audio/mpeg"});
        assert_eq!(
            listed(&[dialog], 100),
            vec![recording(1, "audio/mpeg")],
            "mimetype"
        );
    }

    #[test]
    fn a_type_is_read_in_any_case_without_its_parameters() {
        for declared in ["AUDIO/WAV", " audio/wav ; codecs=1", "Audio/Wav;rate=8000"] {
            assert_eq!(
                listed(&[inline("AAAA", declared)], 100),
                vec![recording(1, "audio/wav")],
                "{declared:?}"
            );
        }
    }

    #[test]
    fn a_parameter_of_the_type_never_reaches_the_view() {
        let made = masked(&json!({"dialog": [inline("AAAA", "audio/wav; name=Ada Example")]}));
        let text = serde_json::to_string(&made).expect("JSON");
        assert!(!text.contains("Ada"), "{text}");
        assert_eq!(made.recordings, vec![recording(1, "audio/wav")], "listed");
    }

    #[test]
    fn dialogs_that_are_not_objects_keep_the_numbers_of_the_others() {
        assert_eq!(
            listed(&[json!("x"), json!(null), inline("AAAA", "audio/wav")], 100),
            vec![recording(3, "audio/wav")],
            "the third dialog"
        );
    }

    #[test]
    fn a_dialog_list_that_is_not_a_list_lists_no_recording() {
        let made = masked(&json!({"dialog": inline("AAAA", "audio/wav")}));
        assert_eq!(made.recordings, vec![], "not a list");
    }

    // Sessions and events of a vCon of 0.5.0.

    #[test]
    fn a_session_line_shows_times_and_places_and_never_an_id_or_a_description() {
        let session = json!({"start": "2026-11-10T09:15:05Z", "duration": 30, "parties": [0, 1],
            "originator": 1, "dialog": [0, 2],
            "session_id": {"local": "ZZ-local", "remote": "ZZ-remote"},
            "sessions": [{"session": 1, "type": "breakout", "description": "ZZ-description"}],
            "x-ext": "ZZ-extension"});
        let line = session_line(&session, 0);
        assert_eq!(
            line,
            "Session 1: 2026-11-10 09:15:05 UTC+00:00, 30 s, parties 1, 2; dialogs 1, 3; \
             originator party 2; refers to session 2 (breakout); session id hidden",
            "the line"
        );
        assert!(
            !line.contains("ZZ"),
            "nothing a party or an extension wrote"
        );
    }

    #[test]
    fn an_event_line_shows_its_type_time_and_places_and_never_a_button() {
        let event = json!({"type": "keyup", "time": "2026-11-10T09:15:05Z", "sessions": 0,
            "party": 1, "button": "ZZ-9", "x-ext": "ZZ-extension"});
        let line = event_line(&event, 4);
        assert_eq!(
            line,
            "Event 5: keyup, 2026-11-10 09:15:05 UTC+00:00; session 1; party 2; button hidden",
            "the line"
        );
        assert!(
            !line.contains("ZZ"),
            "nothing a party or an extension wrote"
        );
        assert_eq!(
            event_line(
                &json!({"type": "ZZ-tool-call", "time": "ZZ", "tool": "ZZ"}),
                0
            ),
            "Event 1: other type, no time",
            "a type the draft does not define is not shown, nor a time that is no time"
        );
    }

    #[test]
    fn only_a_vcon_of_0_5_0_has_counts_of_sessions_and_events() {
        let of = |vcon: Value| {
            let made = masked(&vcon);
            (made.sessions, made.events)
        };
        assert_eq!(
            of(json!({"vcon": "0.5.0", "parties": []})),
            (Some(0), Some(0)),
            "a vCon of 0.5.0 with neither has none of each"
        );
        assert_eq!(
            of(json!({"vcon": "0.4.0", "parties": [], "sessions": [{}], "events": [{}]})),
            (None, None),
            "a vCon of 0.4.0 has no sessions, whatever members it has"
        );
        assert_eq!(of(json!({"parties": []})), (None, None), "no version");
        for unread in ["not JSON", "[]", r#"{"ciphertext":"x"}"#] {
            let made = summary(unread);
            assert_eq!((made.sessions, made.events), (None, None), "{unread}");
        }
        let text = serde_json::to_string(&masked(&json!({"parties": []}))).expect("JSON");
        assert!(
            text.contains(r#""sessions":null,"session":[],"events":null,"event":[]"#),
            "the fields are always written: {text}"
        );
    }

    #[test]
    fn a_summary_from_an_older_server_has_no_sessions_and_no_events() {
        let mut older = serde_json::to_value(masked(&json!({"vcon": "0.5.0", "sessions": [{}]})))
            .expect("JSON");
        for name in ["sessions", "session", "events", "event"] {
            older.as_object_mut().expect("an object").remove(name);
        }
        let read: Summary = serde_json::from_value(older).expect("still a summary");
        assert_eq!((read.sessions, read.events), (None, None), "none of either");
        assert!(read.session.is_empty() && read.event.is_empty(), "no lines");
    }

    // References to redacted strings in a reveal.

    /// The cases of a reveal; console/format.js is tested against them too
    /// (console-tests/tests/format.spec.js).
    const REVEAL_CASES: &str = include_str!("../tests/data/reveal-cases.json");

    #[test]
    fn each_reveal_case_is_shown_as_the_case_states() {
        let cases: Vec<Value> = serde_json::from_str(REVEAL_CASES).expect("the cases are JSON");
        assert!(cases.len() > 3, "there are cases to compare");
        for case in cases {
            let name = case["name"].as_str().expect("a name");
            let body = case["body"].as_str().expect("a body");
            for (part, wanted) in case["sections"].as_object().expect("sections") {
                let part = Part::ALL
                    .into_iter()
                    .find(|known| known.name() == part)
                    .expect("a part");
                assert_eq!(
                    section(body, part).as_deref(),
                    wanted.as_str(),
                    "{name}: {part:?}"
                );
                assert!(
                    !section(body, part).expect("a section").contains("ZZ-ORIG"),
                    "{name}: {part:?} shows no orig"
                );
            }
            let linked: Vec<Value> = links(body)
                .into_iter()
                .map(|link| json!([link.place, link.url]))
                .collect();
            assert_eq!(Value::Array(linked), case["links"], "{name}: links");
            let notes = redaction_notes(body);
            assert_eq!(json!(notes), case["notes"], "{name}: notes");
            assert!(
                !notes.join("\n").contains("ZZ-ORIG"),
                "{name}: the notes show no orig"
            );
        }
    }

    #[test]
    fn the_notes_name_the_first_entries_by_ref_and_count_the_rest() {
        let entries: Vec<Value> = (1..=REDACTIONS_NAMED + 5)
            .rev()
            .map(|reference| json!({"ref": reference}))
            .collect();
        let notes =
            redaction_notes(&json!({"vcon": "0.5.0", "redacted_strings": entries}).to_string());
        assert_eq!(
            notes.len(),
            REDACTIONS_NAMED + 2,
            "a heading, the first, the rest"
        );
        assert_eq!(
            notes[1], "__REDACTED_REF_1 is [redacted UNSPECIFIED]",
            "by ref, ascending"
        );
        assert_eq!(
            notes.last().map(String::as_str),
            Some("and 5 more"),
            "the rest"
        );
    }

    #[test]
    fn a_body_that_cannot_be_read_in_parts_has_no_notes() {
        for text in [
            "",
            "not JSON",
            "[]",
            r#"{"ciphertext":"eA","redacted_strings":[{"ref":1}]}"#,
            r#"{"vcon":"0.5.0","parties":[]}"#,
        ] {
            assert!(redaction_notes(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_member_name_is_not_rewritten_in_a_reveal() {
        let text = json!({"vcon": "0.5.0",
            "parties": [{"__REDACTED_REF_1": "__REDACTED_REF_1"}],
            "redacted_strings": [{"ref": 1, "type": "LOC_INFO"}]})
        .to_string();
        assert_eq!(
            section(&text, Part::Parties).as_deref(),
            Some("[\n  {\n    \"__REDACTED_REF_1\": \"[redacted LOC_INFO]\"\n  }\n]"),
            "the value is shown by its type; the name stays"
        );
    }
}
