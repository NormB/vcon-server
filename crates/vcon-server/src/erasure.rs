// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rewrite behind per-party erasure: a function of bytes that takes the
//! plaintext body of one vCon and the index of a party, and returns the body
//! with that party's data removed, or a refusal. It touches no store, no
//! catalog and no file.
//!
//! The rule is the table in `website/content/docs/per-party-erasure.md`
//! ("What the first version will erase"): `parties[i]` becomes `{}` in place,
//! so no index moves; a dialog, an analysis or an attachment that belongs to
//! the party keeps only the members its allow-list names and loses every
//! other member, extensions included; whatever the vCon does not attribute to
//! the party is not touched.
//!
//! The body is edited as text, not parsed and written again: a small scanner
//! records the byte span of every member and element, and the erasure is a
//! list of span edits. Each byte outside an erased span is the input's byte,
//! so member order, spacing and the text of numbers are kept.

use std::borrow::Cow;
use std::ops::Range;

use serde_json::Value;

use crate::envelope::{self, Key};

#[cfg(test)]
mod tests;

/// Containers may nest this deep. A body that nests deeper is refused, so
/// the scanner's recursion has a bound.
const MAX_DEPTH: usize = 64;

/// A dialog keeps these members and no others.
const DIALOG_KEEP: &[&str] = &[
    "type",
    "start",
    "duration",
    "parties",
    "originator",
    "mediatype",
    "disposition",
    "recordings",
    "recording_set",
    "original",
    "consultation",
    "target_dialog",
    "transferee",
    "transferor",
    "transfer_target",
    "voice_signal",
];

/// An analysis keeps these members and no others.
const ANALYSIS_KEEP: &[&str] = &[
    "type",
    "dialog",
    "attachment",
    "vendor",
    "product",
    "schema",
    "mediatype",
];

/// An attachment keeps these members and no others.
const ATTACHMENT_KEEP: &[&str] = &["purpose", "start", "party", "dialog", "mediatype"];

/// The members of a dialog that point at a party by index.
const DIALOG_PARTY_MEMBERS: &[&str] =
    &["originator", "transferee", "transferor", "transfer_target"];

/// What the caller asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The index in `parties` of the party to erase.
    pub party: usize,
    /// Whether the request said `"shared": "erase"`: the content of parts
    /// the party shares with another party may be erased too.
    pub shared: bool,
}

/// What a successful rewrite did. Indices only, never content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Erased {
    /// The new plaintext JSON body.
    pub body: Vec<u8>,
    /// Where the party was in the input, the bytes of the object erased;
    /// None when it was already `{}`.
    pub party: Option<Range<usize>>,
    /// The dialogs whose content was erased, ascending.
    pub dialog: Vec<usize>,
    /// The analyses erased, ascending.
    pub analysis: Vec<usize>,
    /// The attachments erased, ascending.
    pub attachments: Vec<usize>,
    /// The analyses that name no dialog, which the rewrite leaves alone.
    pub not_attributed_analysis: Vec<usize>,
    /// The attachments that name no party and no dialog, which the rewrite
    /// leaves alone.
    pub not_attributed_attachments: Vec<usize>,
    /// The erased dialogs that had a `url`: the files stay where they are.
    pub external: Vec<usize>,
    /// Whether the body changed. It is false when everything to erase was
    /// already erased, and then `body` equals the input.
    pub changed: bool,
}

/// Why the rewrite was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The body is not one JSON object, nests too deep, or repeats a member
    /// name in an object the rewrite reads.
    NotAnObject,
    /// The vCon has an `amended` member, and core-04 forbids a vCon that has
    /// both `amended` and `redacted`.
    Amended,
    /// `parties` is missing, is not an array, or has no such index.
    PartyNotFound,
    /// Parts shared with another party would be erased, and the request did
    /// not say `"shared": "erase"`. The indices are those parts'.
    Shared {
        /// The shared dialogs.
        dialog: Vec<usize>,
        /// The shared analyses.
        analysis: Vec<usize>,
        /// The shared attachments.
        attachments: Vec<usize>,
    },
}

/// Erases party `request.party` from the vCon in `body`, the plaintext JSON
/// of an unsigned, unencrypted vCon.
///
/// # Errors
///
/// A [`Refusal`] says why: the body is not one JSON object, the vCon has an
/// `amended` member, the party does not exist, or a part shared with another
/// party would be erased without `request.shared`.
pub fn erase_party(body: &[u8], request: Request) -> Result<Erased, Refusal> {
    let src = std::str::from_utf8(body).map_err(|_| Refusal::NotAnObject)?;
    let root = Parser::parse(src).ok_or(Refusal::NotAnObject)?;
    let Kind::Object(top) = &root.kind else {
        return Err(Refusal::NotAnObject);
    };
    if !unique(src, top) {
        return Err(Refusal::NotAnObject);
    }
    if find(src, top, "amended").is_some() {
        return Err(Refusal::Amended);
    }
    let party = match find(src, top, "parties").map(|m| &m.value.kind) {
        Some(Kind::Array(items)) => items.get(request.party),
        _ => None,
    }
    .ok_or(Refusal::PartyNotFound)?;

    let mut edits = Vec::new();
    // The party is replaced in place, whatever it holds.
    let span = (!matches!(&party.kind, Kind::Object(members) if members.is_empty()))
        .then_some(party.start..party.end);
    if span.is_some() {
        edits.push(Edit::replace(party, "{}"));
    }

    // Dialogs: those that name the party. For the analyses and attachments
    // below, every one of them counts as erased, shared or not; a shared one
    // with content to lose is refused further down unless the request allows.
    let dialogs = items(src, top, "dialog");
    let mut named = vec![false; dialogs.len()];
    let mut dialog = Found::default();
    let mut external = Vec::new();
    for (n, node) in dialogs.iter().enumerate() {
        let Kind::Object(members) = &node.kind else {
            continue;
        };
        if !unique(src, members) {
            return Err(Refusal::NotAnObject);
        }
        let names = dialog_names(src, members, request.party);
        if !names.has_party {
            continue;
        }
        named[n] = true;
        let gone = removable(src, members, DIALOG_KEEP);
        if gone.iter().any(|&d| d) {
            remove_members(&mut edits, node, members, &gone);
            dialog.erased.push(n);
            if find(src, members, "url").is_some() {
                external.push(n);
            }
            if names.has_other {
                dialog.shared.push(n);
            }
        }
    }

    let mut analysis = Found::default();
    let mut not_attributed_analysis = Vec::new();
    for (n, node) in items(src, top, "analysis").iter().enumerate() {
        let Kind::Object(members) = &node.kind else {
            continue;
        };
        if !unique(src, members) {
            return Err(Refusal::NotAnObject);
        }
        let Some(refs) = dialog_refs(src, members) else {
            not_attributed_analysis.push(n);
            continue;
        };
        let inside = refs
            .iter()
            .filter(|&&d| named.get(d).copied().unwrap_or(false))
            .count();
        if inside == 0 {
            continue;
        }
        let gone = removable(src, members, ANALYSIS_KEEP);
        if gone.iter().any(|&d| d) {
            remove_members(&mut edits, node, members, &gone);
            analysis.erased.push(n);
            if inside < refs.len() {
                analysis.shared.push(n);
            }
        }
    }

    let mut attachments = Found::default();
    let mut not_attributed_attachments = Vec::new();
    for (n, node) in items(src, top, "attachments").iter().enumerate() {
        let Kind::Object(members) = &node.kind else {
            continue;
        };
        if !unique(src, members) {
            return Err(Refusal::NotAnObject);
        }
        let owner = find(src, members, "party").and_then(|m| as_index(src, &m.value));
        let dialogs = dialog_refs(src, members);
        if owner.is_none() && dialogs.is_none() {
            not_attributed_attachments.push(n);
            continue;
        }
        let refs = dialogs.unwrap_or_default();
        let inside = refs
            .iter()
            .filter(|&&d| named.get(d).copied().unwrap_or(false))
            .count();
        if owner != Some(request.party) && inside == 0 {
            continue;
        }
        let gone = removable(src, members, ATTACHMENT_KEEP);
        if gone.iter().any(|&d| d) {
            remove_members(&mut edits, node, members, &gone);
            attachments.erased.push(n);
            if owner != Some(request.party) && (owner.is_some() || inside < refs.len()) {
                attachments.shared.push(n);
            }
        }
    }

    if !request.shared
        && !(dialog.shared.is_empty()
            && analysis.shared.is_empty()
            && attachments.shared.is_empty())
    {
        return Err(Refusal::Shared {
            dialog: dialog.shared,
            analysis: analysis.shared,
            attachments: attachments.shared,
        });
    }

    // A vCon that lost content says so, unless it already says something.
    if !edits.is_empty() && find(src, top, "redacted").is_none() {
        edits.extend(redacted_member(src, &root, top));
    }

    let changed = !edits.is_empty();
    let body = apply(body, edits)?;
    Ok(Erased {
        body,
        party: span,
        dialog: dialog.erased,
        analysis: analysis.erased,
        attachments: attachments.erased,
        not_attributed_analysis,
        not_attributed_attachments,
        external,
        changed,
    })
}

/// The text of party `index` of the vCon in `body`, as the body holds it.
///
/// # Errors
///
/// [`Refusal::NotAnObject`] when the body is not one JSON object, and
/// [`Refusal::PartyNotFound`] when it has no such party.
pub fn party_text(body: &[u8], index: usize) -> Result<&str, Refusal> {
    let src = std::str::from_utf8(body).map_err(|_| Refusal::NotAnObject)?;
    let root = Parser::parse(src).ok_or(Refusal::NotAnObject)?;
    let Kind::Object(top) = &root.kind else {
        return Err(Refusal::NotAnObject);
    };
    let party = match find(src, top, "parties").map(|m| &m.value.kind) {
        Some(Kind::Array(items)) => items.get(index),
        _ => None,
    }
    .ok_or(Refusal::PartyNotFound)?;
    Ok(&src[party.start..party.end])
}

/// Whether `party`, a party's JSON text, is the placeholder an erasure
/// leaves: an object with no member.
#[must_use]
pub fn is_placeholder(party: &str) -> bool {
    matches!(serde_json::from_str::<Value>(party), Ok(Value::Object(members)) if members.is_empty())
}

/// The keyed fingerprint of an erased party, as an `erase_party` record
/// states it: the id of `key` (16 hex digits), a colon, and the
/// HMAC-SHA256 under `key` of the party's canonical JSON (64 hex digits).
/// `key` is the tenant's fingerprint key (`envelope::fingerprint_key`), so
/// the fingerprint names no one to a reader without the tenant key, and
/// the same party gives the same fingerprint however its text is spaced
/// or its members ordered. None when `party` is not JSON.
#[must_use]
pub fn fingerprint(key: &Key, party: &str) -> Option<String> {
    let value: Value = serde_json::from_str(party).ok()?;
    let mut text = String::with_capacity(party.len());
    canonical(&value, &mut text);
    let mac = envelope::hmac_sha256(key, text.as_bytes());
    Some(format!("{}:{}", key.id(), crate::audit::chain::hex(&mac)))
}

/// `value` as canonical JSON, appended to `out`: no white space, the
/// members of each object sorted by their names' UTF-8 bytes, a string as
/// serde_json escapes it (`"`, `\` and control characters only), and a
/// number as serde_json writes it (an integer in decimal, any other number
/// in the shortest form that reads back as the same double).
fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(members) => {
            let mut sorted: Vec<_> = members.iter().collect();
            sorted.sort_unstable_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            out.push('{');
            for (i, (name, item)) in sorted.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                string(name, out);
                out.push(':');
                canonical(item, out);
            }
            out.push('}');
        }
    }
}

/// `s` as a JSON string, as serde_json writes one.
fn string(s: &str, out: &mut String) {
    out.push_str(&serde_json::to_string(s).expect("a string always serializes"));
}

/// The parts of one kind that the rewrite erased, and which of them are
/// shared with another party.
#[derive(Default)]
struct Found {
    erased: Vec<usize>,
    shared: Vec<usize>,
}

/// One change to the body: the bytes `start..end` become `text`.
struct Edit {
    start: usize,
    end: usize,
    text: Cow<'static, str>,
}

impl Edit {
    fn replace(node: &Node, text: &'static str) -> Edit {
        Edit {
            start: node.start,
            end: node.end,
            text: Cow::Borrowed(text),
        }
    }

    fn delete(start: usize, end: usize) -> Edit {
        Edit {
            start,
            end,
            text: Cow::Borrowed(""),
        }
    }
}

/// Applies `edits` to `body`. The edits never overlap by construction; if
/// two did, the body is refused rather than written with data left in it.
fn apply(body: &[u8], mut edits: Vec<Edit>) -> Result<Vec<u8>, Refusal> {
    edits.sort_by_key(|e| (e.start, e.end));
    let mut out = Vec::with_capacity(body.len());
    let mut cursor = 0;
    for edit in &edits {
        if edit.start < cursor || edit.end < edit.start {
            return Err(Refusal::NotAnObject);
        }
        out.extend_from_slice(&body[cursor..edit.start]);
        out.extend_from_slice(edit.text.as_bytes());
        cursor = edit.end;
    }
    out.extend_from_slice(&body[cursor..]);
    Ok(out)
}

/// The edit that adds `"redacted": {"type": "party-erasure"}` as the new
/// last member of the top-level object, which has at least one member. The
/// separator and spacing are those of the member before it, so a formatted
/// body stays formatted.
fn redacted_member(src: &str, root: &Node, top: &[Member]) -> Option<Edit> {
    let (separator, at) = match top {
        [.., prev, last] => (src[prev.value.end..last.start].to_owned(), last.value.end),
        [only] => (
            format!(",{}", &src[root.start + 1..only.start]),
            only.value.end,
        ),
        [] => return None,
    };
    let space = if separator.bytes().any(is_space) {
        " "
    } else {
        ""
    };
    Some(Edit {
        start: at,
        end: at,
        text: Cow::Owned(format!(
            "{separator}\"redacted\":{space}{{\"type\":{space}\"party-erasure\"}}"
        )),
    })
}

/// Which members of an object the allow-list `keep` does not name.
fn removable(src: &str, members: &[Member], keep: &[&str]) -> Vec<bool> {
    members
        .iter()
        .map(|m| !keep.contains(&key(src, m).as_ref()))
        .collect()
}

/// Edits that remove the members flagged in `gone` from the object `node`,
/// together with the comma and white space that join them to their
/// neighbours, and leave the separators between kept members as they were.
/// An object that loses every member becomes `{}`.
fn remove_members(edits: &mut Vec<Edit>, node: &Node, members: &[Member], gone: &[bool]) {
    if gone.iter().all(|&d| d) {
        edits.push(Edit::replace(node, "{}"));
        return;
    }
    let mut k = 0;
    while k < members.len() {
        if !gone[k] {
            k += 1;
            continue;
        }
        let first = k;
        while k < members.len() && gone[k] {
            k += 1;
        }
        let end = members[k - 1].value.end;
        match (
            members.get(k),
            first.checked_sub(1).and_then(|p| members.get(p)),
        ) {
            // A run with a member after it goes with the white space up to
            // that member's key.
            (Some(next), _) => edits.push(Edit::delete(members[first].start, next.start)),
            // The last run goes with the comma and white space before it.
            (None, Some(prev)) => edits.push(Edit::delete(prev.value.end, end)),
            // Not reached: an object that loses every member is replaced
            // above.
            (None, None) => edits.push(Edit::replace(node, "{}")),
        }
    }
}

/// What a dialog says about a party.
struct Names {
    /// It names the party being erased.
    has_party: bool,
    /// It names another party.
    has_other: bool,
}

/// Which parties a dialog names: through `parties`, `originator`,
/// `transferee`, `transferor`, `transfer_target` and `party_history[].party`.
fn dialog_names(src: &str, members: &[Member], party: usize) -> Names {
    let mut found = Vec::new();
    for m in members {
        let name = key(src, m);
        match name.as_ref() {
            // An index, or one entry per channel: an index, an array of
            // indices, or null.
            "parties" => index_leaves(src, &m.value, 2, &mut found),
            n if DIALOG_PARTY_MEMBERS.contains(&n) => index_leaves(src, &m.value, 0, &mut found),
            "party_history" => {
                if let Kind::Array(entries) = &m.value.kind {
                    for entry in entries {
                        if let Kind::Object(fields) = &entry.kind {
                            for f in fields.iter().filter(|f| key(src, f) == "party") {
                                index_leaves(src, &f.value, 0, &mut found);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Names {
        has_party: found.contains(&party),
        has_other: found.iter().any(|&p| p != party),
    }
}

/// The dialogs an analysis or attachment names by its `dialog` member, or
/// none if it names no dialog.
fn dialog_refs(src: &str, members: &[Member]) -> Option<Vec<usize>> {
    let member = find(src, members, "dialog")?;
    let mut found = Vec::new();
    index_leaves(src, &member.value, 1, &mut found);
    (!found.is_empty()).then_some(found)
}

/// Pushes the indices `node` holds: itself if it is an index, and, for
/// `levels` levels of arrays, the indices of its elements. Anything else,
/// such as a null, a string or a number that is not a non-negative whole
/// one, names no party and no dialog.
fn index_leaves(src: &str, node: &Node, levels: usize, out: &mut Vec<usize>) {
    match &node.kind {
        Kind::Number => out.extend(as_index(src, node)),
        Kind::Array(elements) if levels > 0 => {
            for element in elements {
                index_leaves(src, element, levels - 1, out);
            }
        }
        _ => {}
    }
}

/// The value of a number node written as a non-negative whole number. Text
/// with a sign, a fraction or an exponent does not parse as one.
fn as_index(src: &str, node: &Node) -> Option<usize> {
    match node.kind {
        Kind::Number => src[node.start..node.end].parse().ok(),
        _ => None,
    }
}

/// The elements of the top-level array `name`, none if it is missing or not
/// an array.
fn items<'a>(src: &str, top: &'a [Member], name: &str) -> &'a [Node] {
    match find(src, top, name).map(|m| &m.value.kind) {
        Some(Kind::Array(elements)) => elements,
        _ => &[],
    }
}

/// The first member called `name`.
fn find<'a>(src: &str, members: &'a [Member], name: &str) -> Option<&'a Member> {
    members.iter().find(|m| key(src, m) == name)
}

/// Whether no two members have the same name.
fn unique(src: &str, members: &[Member]) -> bool {
    let mut names: Vec<Cow<'_, str>> = members.iter().map(|m| key(src, m)).collect();
    names.sort_unstable();
    names.windows(2).all(|pair| pair[0] != pair[1])
}

/// A member's name, with its escapes resolved.
fn key<'a>(src: &'a str, member: &Member) -> Cow<'a, str> {
    let raw = &src[member.start + 1..member.key_end - 1];
    if raw.contains('\\') {
        Cow::Owned(unescape(raw))
    } else {
        Cow::Borrowed(raw)
    }
}

/// The text of a JSON string's inside, which the scanner has checked. A
/// surrogate that has no partner becomes U+FFFD.
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let high = hex4(&mut chars);
                let unit = match high {
                    Some(0xd800..=0xdbff) => {
                        let mut ahead = chars.clone();
                        let low = (ahead.next() == Some('\\') && ahead.next() == Some('u'))
                            .then(|| hex4(&mut ahead))
                            .flatten()
                            .filter(|l| (0xdc00..=0xdfff).contains(l));
                        match (high, low) {
                            (Some(h), Some(l)) => {
                                chars = ahead;
                                Some(0x10000 + ((h - 0xd800) << 10) + (l - 0xdc00))
                            }
                            _ => None,
                        }
                    }
                    other => other,
                };
                out.push(unit.and_then(char::from_u32).unwrap_or('\u{FFFD}'));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Four hexadecimal digits as a number.
fn hex4(chars: &mut std::str::Chars<'_>) -> Option<u32> {
    let mut value = 0;
    for _ in 0..4 {
        value = value * 16 + chars.next()?.to_digit(16)?;
    }
    Some(value)
}

const fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

/// A scanned JSON value and the bytes it spans.
struct Node {
    start: usize,
    end: usize,
    kind: Kind,
}

enum Kind {
    Object(Vec<Member>),
    Array(Vec<Node>),
    Number,
    /// A string, `true`, `false` or `null`: nothing the rewrite reads.
    Other,
}

/// An object member: `start` is its key's opening quote, `key_end` is just
/// after the key's closing quote.
struct Member {
    start: usize,
    key_end: usize,
    value: Node,
}

/// A strict JSON scanner that records spans.
struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    /// Scans `src`, which must be one JSON value and nothing else.
    fn parse(src: &str) -> Option<Node> {
        let mut p = Parser {
            bytes: src.as_bytes(),
            pos: 0,
        };
        p.space();
        let node = p.value(1)?;
        p.space();
        (p.pos == p.bytes.len()).then_some(node)
    }

    fn space(&mut self) {
        while self.bytes.get(self.pos).copied().is_some_and(is_space) {
            self.pos += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.bytes.get(self.pos) == Some(&byte);
        if found {
            self.pos += 1;
        }
        found
    }

    fn value(&mut self, depth: usize) -> Option<Node> {
        if depth > MAX_DEPTH {
            return None;
        }
        let start = self.pos;
        let kind = match *self.bytes.get(self.pos)? {
            b'{' => self.object(depth)?,
            b'[' => self.array(depth)?,
            b'"' => {
                self.string()?;
                Kind::Other
            }
            b't' => self.word(b"true")?,
            b'f' => self.word(b"false")?,
            b'n' => self.word(b"null")?,
            b'-' | b'0'..=b'9' => {
                self.number()?;
                Kind::Number
            }
            _ => return None,
        };
        Some(Node {
            start,
            end: self.pos,
            kind,
        })
    }

    fn word(&mut self, word: &[u8]) -> Option<Kind> {
        let end = self.pos + word.len();
        if self.bytes.get(self.pos..end)? == word {
            self.pos = end;
            Some(Kind::Other)
        } else {
            None
        }
    }

    fn object(&mut self, depth: usize) -> Option<Kind> {
        self.pos += 1;
        let mut members = Vec::new();
        self.space();
        if self.eat(b'}') {
            return Some(Kind::Object(members));
        }
        loop {
            self.space();
            let start = self.pos;
            if self.bytes.get(start) != Some(&b'"') {
                return None;
            }
            self.string()?;
            let key_end = self.pos;
            self.space();
            if !self.eat(b':') {
                return None;
            }
            self.space();
            let value = self.value(depth + 1)?;
            members.push(Member {
                start,
                key_end,
                value,
            });
            self.space();
            if self.eat(b'}') {
                return Some(Kind::Object(members));
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<Kind> {
        self.pos += 1;
        let mut elements = Vec::new();
        self.space();
        if self.eat(b']') {
            return Some(Kind::Array(elements));
        }
        loop {
            self.space();
            elements.push(self.value(depth + 1)?);
            self.space();
            if self.eat(b']') {
                return Some(Kind::Array(elements));
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }

    fn string(&mut self) -> Option<()> {
        self.pos += 1;
        loop {
            match *self.bytes.get(self.pos)? {
                b'"' => {
                    self.pos += 1;
                    return Some(());
                }
                b'\\' => match *self.bytes.get(self.pos + 1)? {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => self.pos += 2,
                    b'u' => {
                        let digits = self.bytes.get(self.pos + 2..self.pos + 6)?;
                        if !digits.iter().all(u8::is_ascii_hexdigit) {
                            return None;
                        }
                        self.pos += 6;
                    }
                    _ => return None,
                },
                0..=0x1f => return None,
                _ => self.pos += 1,
            }
        }
    }

    fn digits(&mut self) -> Option<()> {
        let from = self.pos;
        while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
            self.pos += 1;
        }
        (self.pos > from).then_some(())
    }

    fn number(&mut self) -> Option<()> {
        self.eat(b'-');
        if !self.eat(b'0') {
            if !matches!(self.bytes.get(self.pos), Some(b'1'..=b'9')) {
                return None;
            }
            self.digits()?;
        }
        if self.eat(b'.') {
            self.digits()?;
        }
        if self.eat(b'e') || self.eat(b'E') {
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            self.digits()?;
        }
        Some(())
    }
}
