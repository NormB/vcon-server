// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The lines `audit export` and `GET /audit` write, read back: what a
//! check of the hash tree needs from each record. A line is a JSON object
//! with the members the export writes; a record of the tree has its place
//! `n` and its `leaf` (64 lowercase hex digits), and a record from before
//! the tree has neither. A record has `purpose`, `signer` and `fingerprint`
//! only when it has a value for them; a member this reader does not know
//! is ignored, which is why a record that has one fails the leaf of a
//! build that does not know it.

use std::fmt;

use serde_json::Value;

use super::chain::{Check, Detail, Hash, Record, Signer};
use super::checkpoint::{Payload, SignatureScheme};
use super::verify::{Entry, Key, Signed};

/// One record, as its line holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub seq: i64,
    /// The place in the tree, and the stored leaf; both None for a record
    /// from before the tree.
    pub n: Option<u64>,
    pub leaf: Option<Hash>,
    pub at: String,
    pub actor: String,
    pub action: String,
    pub target: Option<String>,
    pub version: Option<String>,
    pub status: Option<i64>,
    pub counted: bool,
    pub count: i64,
    pub closes: Option<u64>,
    /// The purpose a read named, when the record has one.
    pub purpose: Option<String>,
    /// The signer a stored vCon claimed, when the record has one.
    pub signer: Option<Signer>,
    /// The fingerprint of the party an erasure erased, when the record has
    /// one.
    pub fingerprint: Option<String>,
}

/// Why a text is not lines of an export: the line (from 1) and what is
/// wrong with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineError {
    pub line: usize,
    pub what: Wrong,
}

/// What is wrong with a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    /// The line is not a JSON object.
    NotAnObject,
    /// The member is missing, or its value is not of its kind.
    Member(&'static str),
    /// A record has a place and no leaf, or a leaf and no place.
    HalfChained,
}

impl fmt::Display for LineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.what {
            Wrong::NotAnObject => write!(f, "line {} is not a JSON object", self.line),
            Wrong::Member(name) => {
                write!(f, "line {}: member {name} is missing or wrong", self.line)
            }
            Wrong::HalfChained => write!(
                f,
                "line {} has only one of the members n and leaf",
                self.line
            ),
        }
    }
}

impl std::error::Error for LineError {}

impl Line {
    /// The fields the record's leaf covers.
    pub fn record(&self) -> Record<'_> {
        Record {
            at: &self.at,
            actor: &self.actor,
            action: &self.action,
            target: self.target.as_deref(),
            version: self.version.as_deref(),
            status: self.status,
            counted: self.counted,
            count: self.count,
            closes: self.closes,
            detail: Detail {
                purpose: self.purpose.as_deref(),
                signer: self.signer.as_ref(),
                fingerprint: self.fingerprint.as_deref(),
            },
        }
    }

    /// The record as a record of the tree; None for a record from before
    /// the tree.
    pub fn entry(&self) -> Option<Entry<'_>> {
        Some(Entry {
            n: self.n?,
            seq: self.seq,
            leaf: self.leaf?,
            record: self.record(),
        })
    }
}

/// Every line of `text`, in order; an empty line ends no record and is
/// refused, as the export writes none.
pub fn parse(text: &str) -> Result<Vec<Line>, LineError> {
    text.lines()
        .enumerate()
        .map(|(i, line)| parse_line(i + 1, line))
        .collect()
}

/// The line numbered `number` (from 1), read.
pub fn parse_line(number: usize, text: &str) -> Result<Line, LineError> {
    one(text).map_err(|what| LineError { line: number, what })
}

/// A line of `GET /audit/checkpoints` read back: its payload and
/// signature. The other members repeat what the payload holds, or prove
/// it is covered by a server checkpoint, and a check of the log does not
/// need them.
pub fn checkpoint(number: usize, text: &str) -> Result<Signed, LineError> {
    let wrong = |what| LineError { line: number, what };
    let value: Value =
        crate::small_json::read(text.as_bytes()).ok_or_else(|| wrong(Wrong::NotAnObject))?;
    let object = value.as_object().ok_or(wrong(Wrong::NotAnObject))?;
    let bytes = |name: &'static str| {
        object
            .get(name)
            .and_then(Value::as_str)
            .and_then(unhex_bytes)
            .ok_or(wrong(Wrong::Member(name)))
    };
    let payload =
        Payload::from_bytes(&bytes("payload")?).map_err(|_| wrong(Wrong::Member("payload")))?;
    Ok(Signed {
        payload,
        signature: bytes("signature")?,
    })
}

/// A line of `GET /audit/checkpoint-keys` read back: the key's id and its
/// public part.
pub fn key(number: usize, text: &str) -> Result<Key, LineError> {
    let wrong = |what| LineError { line: number, what };
    let value: Value =
        crate::small_json::read(text.as_bytes()).ok_or_else(|| wrong(Wrong::NotAnObject))?;
    let object = value.as_object().ok_or(wrong(Wrong::NotAnObject))?;
    let sized = |name: &'static str| {
        object
            .get(name)
            .and_then(Value::as_str)
            .and_then(unhex_bytes)
            .ok_or(wrong(Wrong::Member(name)))
    };
    Ok(Key {
        key_id: sized("key_id")?
            .try_into()
            .map_err(|_| wrong(Wrong::Member("key_id")))?,
        public: sized("public")
            .ok()
            .filter(|public| SignatureScheme::of_public(public).is_some())
            .ok_or(wrong(Wrong::Member("public")))?,
    })
}

/// One line read.
fn one(text: &str) -> Result<Line, Wrong> {
    let value: Value = crate::small_json::read(text.as_bytes()).ok_or(Wrong::NotAnObject)?;
    let object = value.as_object().ok_or(Wrong::NotAnObject)?;
    let member = |name: &'static str| object.get(name).ok_or(Wrong::Member(name));
    let text = |name: &'static str| {
        member(name)?
            .as_str()
            .map(str::to_owned)
            .ok_or(Wrong::Member(name))
    };
    let maybe_text = |name: &'static str| match member(name)? {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        _ => Err(Wrong::Member(name)),
    };
    let int = |name: &'static str| member(name)?.as_i64().ok_or(Wrong::Member(name));
    let maybe = |name: &'static str| match member(name)? {
        Value::Null => Ok(None),
        v => v.as_i64().map(Some).ok_or(Wrong::Member(name)),
    };
    let place = |name: &'static str| match member(name)? {
        Value::Null => Ok(None),
        v => v.as_u64().map(Some).ok_or(Wrong::Member(name)),
    };
    let leaf = match member("leaf")? {
        Value::Null => None,
        Value::String(digits) => Some(unhex(digits).ok_or(Wrong::Member("leaf"))?),
        _ => return Err(Wrong::Member("leaf")),
    };
    let n = place("n")?;
    if n.is_some() != leaf.is_some() {
        return Err(Wrong::HalfChained);
    }
    Ok(Line {
        seq: int("seq")?,
        n,
        leaf,
        at: text("at")?,
        actor: text("actor")?,
        action: text("action")?,
        target: maybe_text("target")?,
        version: maybe_text("version")?,
        status: maybe("status")?,
        counted: member("counted")?
            .as_bool()
            .ok_or(Wrong::Member("counted"))?,
        count: int("count")?,
        closes: place("closes")?,
        purpose: absent_or_text(object, "purpose")?,
        signer: signer(object)?,
        fingerprint: absent_or_text(object, "fingerprint")?,
    })
}

/// A text member a record has only when it has a value for it: `purpose`,
/// or `fingerprint`.
fn absent_or_text(
    object: &serde_json::Map<String, Value>,
    name: &'static str,
) -> Result<Option<String>, Wrong> {
    match object.get(name) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(Wrong::Member(name)),
    }
}

/// The `signer` member, an object of `alg` and `kid` (text) and, when
/// checking was on, `check`, which a record has only for a signed vCon.
fn signer(object: &serde_json::Map<String, Value>) -> Result<Option<Signer>, Wrong> {
    let Some(member) = object.get("signer") else {
        return Ok(None);
    };
    let wrong = || Wrong::Member("signer");
    let signer = member.as_object().ok_or_else(wrong)?;
    let text = |name: &str| signer.get(name).and_then(Value::as_str).map(str::to_owned);
    let check = match signer.get("check") {
        None => None,
        Some(Value::String(word)) => Some(Check::named(word).ok_or_else(wrong)?),
        Some(_) => return Err(wrong()),
    };
    Ok(Some(Signer {
        kid: text("kid").ok_or_else(wrong)?,
        alg: text("alg").ok_or_else(wrong)?,
        check,
    }))
}

/// A hash from its 64 lowercase hex digits, as the export writes it.
pub fn unhex(digits: &str) -> Option<Hash> {
    let bytes = digits.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut hash = [0_u8; 32];
    let (pairs, _) = bytes.as_chunks::<2>();
    for (out, [high, low]) in hash.iter_mut().zip(pairs) {
        *out = digit(*high)? << 4 | digit(*low)?;
    }
    Some(hash)
}

/// Bytes from their lowercase hex digits, two to a byte.
pub fn unhex_bytes(digits: &str) -> Option<Vec<u8>> {
    let (pairs, odd) = digits.as_bytes().as_chunks::<2>();
    if !odd.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|[high, low]| Some(digit(*high)? << 4 | digit(*low)?))
        .collect()
}

/// The value of one lowercase hex digit.
fn digit(d: u8) -> Option<u8> {
    match d {
        b'0'..=b'9' => Some(d - b'0'),
        b'a'..=b'f' => Some(d - b'a' + 10),
        _ => None,
    }
}

/// The records of the tree, in the order of the lines.
pub fn entries(lines: &[Line]) -> Vec<Entry<'_>> {
    lines.iter().filter_map(Line::entry).collect()
}

/// The records from before the tree, in the order of the lines.
pub fn legacy(lines: &[Line]) -> Vec<Record<'_>> {
    lines
        .iter()
        .filter(|line| line.n.is_none())
        .map(Line::record)
        .collect()
}

#[cfg(test)]
mod tests;
