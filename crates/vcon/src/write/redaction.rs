// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! String redaction and redacted segments (core-05 4.1.16, 4.5.12, 4.8):
//! a substring of the vCon's strings replaced by `__REDACTED_REF_n`, with
//! its entry in `redacted_strings`, and the parts of a recording that were
//! rewritten.
//!
//! A reference is read here as the reader reads it: the prefix, then the
//! longest run of ASCII digits that follows it, anywhere in a string
//! value. The run names an entry when it is 1 to 5 digits with no leading
//! zero. The `$` of the draft's regular expression is taken for the end of
//! that run, since the draft's text replaces a substring.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;

use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::emit::{Node, Obj};
use super::{
    Analysis, Attachment, Body, Content, Counts, Date, Dialog, Event, Members, Party, PartyIndex,
    RedactionType, Reference, Session, SessionChannel, SessionId, SessionIds, Vcon, WriteError,
    index,
};

/// The text every reference to a redacted string starts with (core-05
/// 4.1.16).
pub(crate) const REDACTED_REF_PREFIX: &str = "__REDACTED_REF_";

/// The largest `ref` (core-05 4.1.16, 4.8.1): a vCon has at most this many
/// substrings redacted.
pub(crate) const MAX_REDACTED_REF: u32 = 99_999;

/// The prefix and the digits after it, somewhere in a string: where it is,
/// and the entry it names if the digits are a `ref`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    /// The bytes of the prefix and its digits.
    pub(crate) at: Range<usize>,
    /// The number, when the digits are 1 to 5 with no leading zero: 1 to
    /// [`MAX_REDACTED_REF`]. Text with any other digits is literal text.
    pub(crate) reference: Option<u32>,
}

/// Each place in `text` where the prefix stands, in order, with the longest
/// run of ASCII digits after it.
pub(crate) fn candidates(text: &str) -> impl Iterator<Item = Candidate> + '_ {
    let mut from = 0;
    std::iter::from_fn(move || {
        let start = from + text.get(from..)?.find(REDACTED_REF_PREFIX)?;
        let digits = start + REDACTED_REF_PREFIX.len();
        let run = text[digits..]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        let end = digits + run;
        // The prefix ends with the character it starts with, so another
        // may start inside one that no digit follows.
        from = if run == 0 { start + 1 } else { end };
        Some(Candidate {
            at: start..end,
            reference: number(&text[digits..end]),
        })
    })
}

/// The `ref` that `digits` writes: 1 to 5 digits with no leading zero.
fn number(digits: &str) -> Option<u32> {
    if digits.is_empty() || digits.len() > 5 || digits.starts_with('0') {
        return None;
    }
    digits.parse().ok()
}

/// A Redacted_string Object (core-05 4.8): the `ref` that stands in the
/// vCon's strings for a substring, the type of information it was, and
/// the substring itself when it was kept.
///
/// # Examples
///
/// ```
/// use vcon::write::{RedactionType, Vcon};
///
/// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
/// let mut v = Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
/// v.set_subject("Account 293827344");
/// let entry = v.redact_string("293827344", RedactionType::FinIdNum).expect("redacted");
/// assert_eq!(entry.reference(), 1, "the first ref");
/// assert_eq!(entry.placeholder(), "__REDACTED_REF_1", "what stands in its place");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RedactedString {
    reference: u32,
    kind: Option<RedactionType>,
    orig: Option<String>,
}

impl RedactedString {
    /// The entry with `reference`, if that is 1 to [`MAX_REDACTED_REF`].
    pub(crate) fn try_new(
        reference: u32,
        kind: Option<RedactionType>,
        orig: Option<String>,
    ) -> Option<RedactedString> {
        (1..=MAX_REDACTED_REF)
            .contains(&reference)
            .then_some(RedactedString {
                reference,
                kind,
                orig,
            })
    }

    /// Its `ref`: 1 to 99999.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::RedactionType;
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_subject("Call from Alice");
    /// let entry = v.redact_string("Alice", RedactionType::ContactInfo).expect("redacted");
    /// assert_eq!(entry.reference(), 1, "the first ref of the vCon");
    /// ```
    #[must_use]
    pub fn reference(&self) -> u32 {
        self.reference
    }

    /// Its `type`, if it has one. Without one it is read as
    /// `UNSPECIFIED`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::RedactionType;
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_subject("Call from Alice");
    /// let entry = v.redact_string("Alice", RedactionType::ContactInfo).expect("redacted");
    /// assert_eq!(entry.kind(), Some(&RedactionType::ContactInfo), "the type given");
    /// ```
    #[must_use]
    pub fn kind(&self) -> Option<&RedactionType> {
        self.kind.as_ref()
    }

    /// Its `orig`: the substring, when the entry identifies it and keeps
    /// it (core-05 4.8.3).
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::RedactionType;
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_subject("Call from Alice");
    /// let kept = v.identify_string("Alice", RedactionType::ContactInfo).expect("identified");
    /// assert_eq!(kept.orig(), Some("Alice"), "the substring is kept");
    /// ```
    #[must_use]
    pub fn orig(&self) -> Option<&str> {
        self.orig.as_deref()
    }

    /// The text that stands in the vCon's strings for the substring:
    /// `__REDACTED_REF_` and the `ref`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::RedactionType;
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_subject("Call from Alice");
    /// let entry = v.redact_string("Alice", RedactionType::ContactInfo).expect("redacted");
    /// assert_eq!(entry.placeholder(), "__REDACTED_REF_1", "the prefix and the ref");
    /// ```
    #[must_use]
    pub fn placeholder(&self) -> String {
        format!("{REDACTED_REF_PREFIX}{}", self.reference)
    }

    fn node(&self) -> Node {
        let mut obj = Obj::default();
        obj.put("ref", Node::Raw(self.reference.to_string()));
        if let Some(kind) = &self.kind {
            obj.put("type", Node::str(kind.as_str()));
        }
        obj.put_str("orig", &self.orig);
        obj.done()
    }
}

/// The substrings redacted in a vCon. Each is kept here, and written only
/// if its entry keeps it, so that the same substring redacted again takes
/// the same `ref` (core-05 4.1.16: an entry for every unique substring).
#[derive(Clone, Default, PartialEq)]
pub(super) struct Redactions {
    /// In the order made, which is the order of their refs.
    entries: Vec<RedactedString>,
    /// The entry of each substring.
    by_substring: BTreeMap<String, usize>,
    /// The highest ref given; none is given twice.
    given: u32,
}

impl fmt::Debug for Redactions {
    /// The entries as they are written: a substring that is not kept is
    /// not shown.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.entries).finish()
    }
}

impl Redactions {
    fn has(&self, reference: u32) -> bool {
        self.entries
            .binary_search_by_key(&reference, |entry| entry.reference)
            .is_ok()
    }

    /// The parts of `text` outside the references to this vCon's entries.
    fn open(&self, text: &str) -> Vec<Range<usize>> {
        let mut open = Vec::new();
        let mut from = 0;
        for candidate in candidates(text) {
            if candidate.reference.is_some_and(|n| self.has(n)) {
                open.push(from..candidate.at.start);
                from = candidate.at.end;
            }
        }
        open.push(from..text.len());
        open
    }

    /// `redacted_strings` for a vCon whose members so far are `top`: the
    /// entry of each ref a string of the vCon holds. An entry nothing
    /// refers to any more, because what held its reference was removed or
    /// replaced, is not written.
    pub(super) fn node(&self, top: &Obj) -> Option<Node> {
        if self.entries.is_empty() {
            return None;
        }
        let mut held = BTreeSet::new();
        top.each_string(&mut |text| {
            held.extend(candidates(text).filter_map(|candidate| candidate.reference));
        });
        let written: Vec<Node> = self
            .entries
            .iter()
            .filter(|entry| held.contains(&entry.reference))
            .map(RedactedString::node)
            .collect();
        (!written.is_empty()).then_some(Node::Arr(written))
    }
}

/// What reading the vCon's strings for a substring found.
#[derive(Default)]
struct Found {
    /// How many times the substring stands outside a reference.
    times: usize,
    /// Replacing it would change what some text names: it stands before
    /// an ASCII digit, which its reference's digits would run into, or it
    /// starts in the digits after a prefix and leaves the ref of an entry.
    ambiguous: bool,
    /// The numbers that follow the prefix as literal text once the
    /// substring is taken out.
    literal: BTreeSet<u32>,
}

impl Found {
    /// Notes what `piece`, text the redaction leaves as it is, names.
    fn keep(&mut self, piece: &str, redactions: &Redactions) {
        for n in candidates(piece).filter_map(|candidate| candidate.reference) {
            if redactions.has(n) {
                self.ambiguous = true;
            } else {
                self.literal.insert(n);
            }
        }
    }
}

impl Vcon {
    /// Redacts `substring`: replaces it, wherever it stands in a string of
    /// the vCon, with `__REDACTED_REF_n`, and adds the entry of `n` to
    /// `redacted_strings` with the type `kind` (core-05 4.1.16, 5.4). The
    /// substring itself is not written. A substring redacted before keeps
    /// its `ref` and the type it was first given.
    ///
    /// The strings are every text value the vCon holds: the subject, the
    /// members of parties, sessions, events, dialogs, attachments and
    /// analyses, text and JSON bodies, urls, and the values of extension
    /// members. Dates, uuids, content hashes, base64url bodies, the tokens
    /// the draft or an extension defines for a `type`, extension names and
    /// member names are not searched. A reference to another entry is
    /// left whole, whatever the substring is.
    ///
    /// An entry is written while a string of the vCon holds its reference.
    /// Text set later that reads as the reference of an entry is that
    /// reference.
    ///
    /// # Errors
    ///
    /// [`WriteError::NothingRedacted`] if `substring` is empty or stands
    /// in no string; [`WriteError::AmbiguousRedaction`] if it stands
    /// directly before a digit, which a reader would take for part of the
    /// `ref`, or cuts the digits of literal text down to the `ref` of an
    /// entry; [`WriteError::TooManyRedactions`] if the vCon has used its
    /// 99999 refs. The vCon is unchanged after an error.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Party, RedactionType, Vcon};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_subject("Alice asks about her bill");
    /// v.add_party(Party::new().name("Alice"));
    /// v.redact_string("Alice", RedactionType::ContactInfo).expect("redacted");
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""subject":"__REDACTED_REF_1 asks about her bill""#), "in the subject");
    /// assert!(json.contains(r#""parties":[{"name":"__REDACTED_REF_1"}]"#), "and in the party");
    /// assert!(json.contains(r#""redacted_strings":[{"ref":1,"type":"CONTACT_INFO"}]"#), "one entry");
    /// ```
    pub fn redact_string(
        &mut self,
        substring: &str,
        kind: RedactionType,
    ) -> Result<RedactedString, WriteError> {
        self.replace_string(substring, kind, false)
    }

    /// Identifies `substring` as [`Vcon::redact_string`] redacts it, and
    /// keeps it in the entry's `orig` (core-05 4.8.3): the vCon marks
    /// where the information is and of what type, and a later processor
    /// redacts it by removing `orig`.
    ///
    /// # Errors
    ///
    /// Those of [`Vcon::redact_string`].
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{RedactionType, Vcon};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_subject("Alice asks about her bill");
    /// v.identify_string("Alice", RedactionType::ContactInfo).expect("identified");
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(
    ///     json.contains(r#""redacted_strings":[{"ref":1,"type":"CONTACT_INFO","orig":"Alice"}]"#),
    ///     "the entry keeps the substring"
    /// );
    /// ```
    pub fn identify_string(
        &mut self,
        substring: &str,
        kind: RedactionType,
    ) -> Result<RedactedString, WriteError> {
        self.replace_string(substring, kind, true)
    }

    fn replace_string(
        &mut self,
        substring: &str,
        kind: RedactionType,
        keep: bool,
    ) -> Result<RedactedString, WriteError> {
        if substring.is_empty() {
            return Err(WriteError::NothingRedacted);
        }
        // Taken out while the strings are visited, which borrows the vCon.
        let mut redactions = std::mem::take(&mut self.redactions);
        let result = self.replace_with(&mut redactions, substring, kind, keep);
        self.redactions = redactions;
        result
    }

    fn replace_with(
        &mut self,
        redactions: &mut Redactions,
        substring: &str,
        kind: RedactionType,
        keep: bool,
    ) -> Result<RedactedString, WriteError> {
        let mut found = Found::default();
        self.each_string(&mut |text| {
            for open in redactions.open(text) {
                let bytes = text.as_bytes();
                // What is left of the part: the text between the places
                // where the substring stands.
                let mut left = open.start;
                for (at, _) in text[open.clone()].match_indices(substring) {
                    let start = open.start + at;
                    let end = start + substring.len();
                    found.times += 1;
                    found.ambiguous |= bytes.get(end).is_some_and(u8::is_ascii_digit);
                    found.keep(&text[left..start], redactions);
                    left = end;
                }
                found.keep(&text[left..open.end], redactions);
            }
        });
        let known = redactions.by_substring.get(substring).copied();
        if found.ambiguous {
            return Err(WriteError::AmbiguousRedaction);
        }
        let entry = match known.and_then(|i| redactions.entries.get(i)) {
            Some(entry) => entry.clone(),
            None if found.times == 0 => return Err(WriteError::NothingRedacted),
            None => {
                // The next ref that no string of the vCon will hold as
                // literal text: its entry would turn that text into a
                // reference.
                let free = (redactions.given + 1..=MAX_REDACTED_REF)
                    .find(|n| !found.literal.contains(n))
                    .ok_or(WriteError::TooManyRedactions)?;
                let orig = keep.then(|| substring.to_owned());
                RedactedString::try_new(free, Some(kind), orig)
                    .ok_or(WriteError::TooManyRedactions)?
            }
        };
        if found.times > 0 {
            let placeholder = entry.placeholder();
            self.each_string(&mut |text| {
                let open = redactions.open(text);
                if !open
                    .iter()
                    .any(|part| text[part.clone()].contains(substring))
                {
                    return;
                }
                let mut replaced = String::with_capacity(text.len());
                let mut from = 0;
                for part in open {
                    replaced.push_str(&text[from..part.start]);
                    replaced.push_str(&text[part.clone()].replace(substring, &placeholder));
                    from = part.end;
                }
                *text = replaced;
            });
        }
        if known.is_none() {
            redactions.given = entry.reference;
            redactions
                .by_substring
                .insert(substring.to_owned(), redactions.entries.len());
            redactions.entries.push(entry.clone());
        }
        Ok(entry)
    }

    /// Calls `visit` with each text value of the vCon that
    /// [`Vcon::redact_string`] searches.
    pub(super) fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        option(&mut self.subject, visit);
        if let Some(redacted) = &mut self.redacted_from
            && let Some(prior) = &mut redacted.prior
        {
            prior.each_string(visit);
        }
        if let Some(prior) = &mut self.amended_from {
            prior.each_string(visit);
        }
        for session in &mut self.sessions {
            session.each_string(visit);
        }
        for party in self.parties.iter_mut().flatten() {
            party.each_string(visit);
        }
        for event in &mut self.events {
            event.each_string(visit);
        }
        for dialog in &mut self.dialog {
            dialog.each_string(visit);
        }
        for analysis in self.analysis.iter_mut().flatten() {
            analysis.each_string(visit);
        }
        for attachment in self.attachments.iter_mut().flatten() {
            attachment.each_string(visit);
        }
        self.members.each_string(visit);
    }
}

fn option(text: &mut Option<String>, visit: &mut dyn FnMut(&mut String)) {
    if let Some(text) = text {
        visit(text);
    }
}

/// Each string in `value`: the values, not the names of an object's
/// members.
fn value(value: &mut Value, visit: &mut dyn FnMut(&mut String)) {
    match value {
        Value::String(text) => visit(text),
        Value::Array(items) => items.iter_mut().for_each(|item| self::value(item, visit)),
        Value::Object(members) => members
            .values_mut()
            .for_each(|item| self::value(item, visit)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

impl Members {
    fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        for member in &mut self.0 {
            value(&mut member.value, visit);
        }
    }
}

impl Reference {
    fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        option(&mut self.url, visit);
    }
}

impl Content {
    fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        match self {
            Content::Inline(Body::Text(text)) => visit(text),
            Content::Inline(Body::Json(json)) => value(json, visit),
            Content::External { url, .. } => visit(url),
            Content::Inline(Body::Bytes(_)) | Content::HashOnly(_) | Content::Absent => {}
        }
    }
}

impl SessionId {
    fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        if let Some((local, remote)) = &mut self.0 {
            visit(local);
            visit(remote);
        }
    }
}

impl Session {
    fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        if let Some(id) = &mut self.session_id {
            id.each_string(visit);
        }
        for reference in self.sessions.iter_mut().flatten() {
            option(&mut reference.description, visit);
            reference.members.each_string(visit);
        }
        self.members.each_string(visit);
    }
}

impl Party {
    fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        for text in [
            &mut self.tel,
            &mut self.sip,
            &mut self.stir,
            &mut self.mailto,
            &mut self.name,
            &mut self.did,
            &mut self.validation,
            &mut self.gmlpos,
        ] {
            option(text, visit);
        }
        if let Some(address) = &mut self.civicaddress {
            for (_, text) in &mut address.members {
                visit(text);
            }
        }
        for text in [
            &mut self.uuid,
            &mut self.kind,
            &mut self.org,
            &mut self.dept,
        ] {
            option(text, visit);
        }
        self.members.each_string(visit);
    }
}

impl Event {
    fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        option(&mut self.button, visit);
        self.members.each_string(visit);
    }
}

impl Dialog {
    fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        option(&mut self.mediatype, visit);
        option(&mut self.filename, visit);
        self.content.each_string(visit);
        match &mut self.session_id {
            Some(SessionIds::One(id)) => id.each_string(visit),
            Some(SessionIds::Channels(channels)) => {
                for channel in channels {
                    match channel {
                        SessionChannel::One(id) => id.each_string(visit),
                        SessionChannel::Mix(ids) => {
                            ids.iter_mut().for_each(|id| id.each_string(visit));
                        }
                    }
                }
            }
            None => {}
        }
        option(&mut self.application, visit);
        option(&mut self.message_id, visit);
        self.members.each_string(visit);
    }
}

impl Attachment {
    fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        option(&mut self.purpose, visit);
        option(&mut self.mediatype, visit);
        option(&mut self.filename, visit);
        self.content.each_string(visit);
        self.members.each_string(visit);
    }
}

impl Analysis {
    fn each_string(&mut self, visit: &mut dyn FnMut(&mut String)) {
        visit(&mut self.kind);
        option(&mut self.mediatype, visit);
        option(&mut self.filename, visit);
        visit(&mut self.vendor);
        option(&mut self.product, visit);
        option(&mut self.schema, visit);
        self.content.each_string(visit);
        self.members.each_string(visit);
    }
}

/// A Redacted_segments Object (core-05 4.5.12): a part of a recording
/// whose sound or picture was rewritten to hide what it held, from `start`
/// to `end`, and the parties whose content that was.
///
/// # Examples
///
/// ```
/// use vcon::write::{PartyIndex, RedactedSegment};
///
/// let start = "2022-06-21T17:53:40Z".parse().expect("RFC 3339");
/// let end = "2022-06-21T17:53:44Z".parse().expect("RFC 3339");
/// let beep = RedactedSegment::new(start, end).parties(vec![PartyIndex::new(0)]);
/// assert_eq!(beep.clone(), beep, "a segment");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RedactedSegment {
    start: Date,
    end: Date,
    parties: Vec<PartyIndex>,
}

impl RedactedSegment {
    /// The redaction of what the recording held from `start` to `end`.
    /// That `end` is not before `start` is checked when the vCon is
    /// written.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::RedactedSegment;
    ///
    /// let start: vcon::write::Date = "2022-06-21T17:53:40Z".parse().expect("RFC 3339");
    /// let end: vcon::write::Date = "2022-06-21T17:53:44Z".parse().expect("RFC 3339");
    /// let segment = RedactedSegment::new(start.clone(), end);
    /// assert_ne!(segment, RedactedSegment::new(start.clone(), start), "another end");
    /// ```
    #[must_use]
    pub fn new(start: Date, end: Date) -> RedactedSegment {
        RedactedSegment {
            start,
            end,
            parties: Vec::new(),
        }
    }

    /// Sets `parties`: the parties whose content was redacted, for a
    /// recording that mixes several. With none, `parties` is not written.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{PartyIndex, RedactedSegment};
    ///
    /// let start: vcon::write::Date = "2022-06-21T17:53:40Z".parse().expect("RFC 3339");
    /// let segment = RedactedSegment::new(start.clone(), start);
    /// assert_ne!(segment.clone().parties(vec![PartyIndex::new(1)]), segment, "the party is set");
    /// ```
    #[must_use]
    pub fn parties(mut self, parties: Vec<PartyIndex>) -> RedactedSegment {
        self.parties = parties;
        self
    }

    /// The segment at `path` as JSON.
    pub(super) fn node(&self, path: &str, counts: &Counts) -> Result<Node, WriteError> {
        let instant = |date: &Date| OffsetDateTime::parse(date.as_str(), &Rfc3339).ok();
        // Every Date was parsed when it was made, so both are instants.
        if instant(&self.end) < instant(&self.start) {
            return Err(WriteError::BadRedactedSegment {
                path: path.to_owned(),
            });
        }
        let mut obj = Obj::default();
        obj.put("start", Node::str(self.start.as_str()));
        obj.put("end", Node::str(self.end.as_str()));
        if !self.parties.is_empty() {
            let mut parties = Vec::new();
            for (k, party) in self.parties.iter().enumerate() {
                parties.push(index(
                    party.get(),
                    counts.parties,
                    format!("{path}/parties/{k}"),
                )?);
            }
            obj.put("parties", Node::Arr(parties));
        }
        Ok(obj.done())
    }
}

#[cfg(test)]
mod tests {
    use super::{Candidate, candidates};

    fn found(text: &str) -> Vec<(&str, Option<u32>)> {
        candidates(text)
            .map(|Candidate { at, reference }| (&text[at], reference))
            .collect()
    }

    #[test]
    fn a_reference_is_the_prefix_and_the_longest_run_of_digits() {
        assert_eq!(
            found("pay __REDACTED_REF_1 to __REDACTED_REF_99999."),
            [
                ("__REDACTED_REF_1", Some(1)),
                ("__REDACTED_REF_99999", Some(99_999))
            ],
            "the smallest and the largest ref, each inside a sentence"
        );
        assert_eq!(
            found("__REDACTED_REF_12x3"),
            [("__REDACTED_REF_12", Some(12))],
            "the run ends at the first character that is not a digit"
        );
    }

    #[test]
    fn digits_that_are_not_a_ref_are_literal_text() {
        for (text, token) in [
            ("__REDACTED_REF_", "__REDACTED_REF_"),
            ("__REDACTED_REF_x", "__REDACTED_REF_"),
            ("__REDACTED_REF_0", "__REDACTED_REF_0"),
            ("__REDACTED_REF_01", "__REDACTED_REF_01"),
            ("__REDACTED_REF_100000", "__REDACTED_REF_100000"),
            ("__REDACTED_REF_123456789", "__REDACTED_REF_123456789"),
        ] {
            assert_eq!(found(text), [(token, None)], "{text} names no entry");
        }
        assert_eq!(found("__redacted_ref_1"), [], "the prefix is in upper case");
        assert_eq!(found("_REDACTED_REF_1"), [], "with both underscores");
    }

    #[test]
    fn a_prefix_that_starts_inside_another_is_found() {
        assert_eq!(
            found("__REDACTED_REF__REDACTED_REF_7"),
            [("__REDACTED_REF_", None), ("__REDACTED_REF_7", Some(7))],
            "the two share one underscore"
        );
        assert_eq!(
            found("__REDACTED_REF___REDACTED_REF_7"),
            [("__REDACTED_REF_", None), ("__REDACTED_REF_7", Some(7))],
            "a prefix with no digit, then a reference"
        );
        assert_eq!(
            found("___REDACTED_REF_7"),
            [("__REDACTED_REF_7", Some(7))],
            "an underscore before the prefix"
        );
    }
}
