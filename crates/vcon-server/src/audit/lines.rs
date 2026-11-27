//! The lines `audit export` and `GET /audit` write, read back: what a
//! check of the hash tree needs from each record. A line is a JSON object
//! with the members the export writes; a record of the tree has its place
//! `n` and its `leaf` (64 lowercase hex digits), and a record from before
//! the tree has neither.

use std::fmt;

use serde_json::Value;

use super::chain::{Hash, Record};
use super::verify::Entry;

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
        }
    }
}

/// Every line of `text`, in order; an empty line ends no record and is
/// refused, as the export writes none.
pub fn parse(text: &str) -> Result<Vec<Line>, LineError> {
    text.lines()
        .enumerate()
        .map(|(i, line)| one(line).map_err(|what| LineError { line: i + 1, what }))
        .collect()
}

/// One line read.
fn one(text: &str) -> Result<Line, Wrong> {
    let value: Value = serde_json::from_str(text).map_err(|_| Wrong::NotAnObject)?;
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
    })
}

/// A hash from its 64 lowercase hex digits, as the export writes it.
fn unhex(digits: &str) -> Option<Hash> {
    let digit = |d: u8| match d {
        b'0'..=b'9' => Some(d - b'0'),
        b'a'..=b'f' => Some(d - b'a' + 10),
        _ => None,
    };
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

/// The records of the tree, in the order of the lines.
pub fn entries(lines: &[Line]) -> Vec<Entry<'_>> {
    lines
        .iter()
        .filter_map(|line| {
            Some(Entry {
                n: line.n?,
                seq: line.seq,
                leaf: line.leaf?,
                record: line.record(),
            })
        })
        .collect()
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
