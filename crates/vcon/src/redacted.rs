// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Reading string redaction (core-05 4.1.16 and 4.8): the entries of a
//! vCon's `redacted_strings`, and the references to them in its strings.
//!
//! A reference is the text `__REDACTED_REF_` and the longest run of ASCII
//! digits after it, anywhere in a string value, as the writer of this
//! crate writes one. It stands for a redacted substring only when the run
//! is 1 to 5 digits with no leading zero and `redacted_strings` has an
//! entry with that `ref`; any other such text is what the conversation
//! held, and is read as it is written (core-05 4.1.16: "the literal
//! substring value is actually whatever matched").

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::rules::{Version, stored_version};
use crate::write::redaction::{Candidate, MAX_REDACTED_REF, candidates};

/// The values core-05 4.8.2 defines for the `type` of a redacted string.
/// The last is what any other value, and no value, is read as.
const TYPES: [&str; 10] = [
    "GOVT_ID_NUM",
    "FIN_ID_NUM",
    "MED_ID_NUM",
    "BIOMETRIC",
    "AUTH_DATA",
    "CONTACT_INFO",
    "LOC_INFO",
    "EMPL_INFO",
    "BELIEF_INFO",
    UNSPECIFIED,
];

/// The `type` of an entry that names none, or one this crate does not
/// know.
const UNSPECIFIED: &str = "UNSPECIFIED";

/// One entry of `redacted_strings`: a substring that was taken out of the
/// vCon's strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Redaction<'a> {
    /// Its `ref`: 1 to 99999.
    pub reference: u32,
    /// What kind of information it was: one of the ten values core-05
    /// 4.8.2 defines. An entry with no `type`, or with a value the draft
    /// does not define, is `UNSPECIFIED`, as the draft has a reader that
    /// does not know the value treat it.
    pub kind: &'static str,
    /// Its `orig`, the substring itself, when the vCon keeps it.
    pub orig: Option<&'a str>,
}

/// A part of a string value: text of the conversation, or a reference to
/// a redacted string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Piece<'a> {
    /// Text as the vCon holds it. A reference with no entry is text.
    Text(&'a str),
    /// A reference, and the entry it names.
    Redacted(Redaction<'a>),
}

/// The entries of a vCon's `redacted_strings`, by `ref`.
///
/// ```
/// use serde_json::{Value, json};
/// use vcon::read::{Piece, RedactedStrings};
///
/// let vcon = json!({
///     "vcon": "0.5.0",
///     "subject": "Account __REDACTED_REF_1, not __REDACTED_REF_3",
///     "redacted_strings": [{"ref": 1, "type": "FIN_ID_NUM"}]
/// });
/// let Value::Object(vcon) = vcon else { unreachable!() };
/// let redacted = RedactedStrings::of(&vcon);
/// let subject = vcon["subject"].as_str().expect("a string");
/// assert_eq!(
///     redacted.shown(subject),
///     "Account [redacted FIN_ID_NUM], not __REDACTED_REF_3",
///     "a reference with an entry is shown by its type; one without is text"
/// );
/// let pieces: Vec<Piece<'_>> = redacted.pieces(subject).collect();
/// assert_eq!(pieces.len(), 3, "text, the reference, text");
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RedactedStrings<'a> {
    entries: BTreeMap<u32, Redaction<'a>>,
}

impl<'a> RedactedStrings<'a> {
    /// The entries of `vcon`, an unsigned vCon. A vCon that says it is
    /// 0.4.0 has none: core-04 does not define the member, so its strings
    /// are read as written. An entry that is not an object with a `ref`
    /// from 1 to 99999 is left out, and of two entries with one `ref` the
    /// first is kept; a vCon of 0.5.0 that
    /// [`inspect`](crate::read::inspect) took has neither.
    #[must_use]
    pub fn of(vcon: &'a Map<String, Value>) -> RedactedStrings<'a> {
        let mut entries = BTreeMap::new();
        let listed = match vcon.get("redacted_strings") {
            Some(Value::Array(listed)) if stored_version(vcon) == Version::V0_5_0 => listed,
            _ => return RedactedStrings { entries },
        };
        for entry in listed {
            let reference = entry
                .get("ref")
                .and_then(Value::as_u64)
                .and_then(|reference| u32::try_from(reference).ok())
                .filter(|reference| (1..=MAX_REDACTED_REF).contains(reference));
            let Some(reference) = reference else {
                continue;
            };
            let named = entry.get("type").and_then(Value::as_str);
            let kind = TYPES
                .into_iter()
                .find(|known| named == Some(known))
                .unwrap_or(UNSPECIFIED);
            entries.entry(reference).or_insert(Redaction {
                reference,
                kind,
                orig: entry.get("orig").and_then(Value::as_str),
            });
        }
        RedactedStrings { entries }
    }

    /// Whether the vCon has no entry: no text of it is a reference.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many entries the vCon has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The entry with `reference`, if there is one.
    #[must_use]
    pub fn get(&self, reference: u32) -> Option<Redaction<'a>> {
        self.entries.get(&reference).copied()
    }

    /// Every entry, by `ref` ascending.
    ///
    /// ```
    /// use serde_json::{Value, json};
    /// use vcon::read::RedactedStrings;
    ///
    /// let vcon = json!({"vcon": "0.5.0", "redacted_strings": [
    ///     {"ref": 7, "type": "LOC_INFO"}, {"ref": 2, "orig": "Alice"}]});
    /// let Value::Object(vcon) = vcon else { unreachable!() };
    /// let refs: Vec<u32> = RedactedStrings::of(&vcon).iter().map(|e| e.reference).collect();
    /// assert_eq!(refs, [2, 7], "in the order of their refs");
    /// ```
    pub fn iter(&self) -> impl Iterator<Item = Redaction<'a>> + '_ {
        self.entries.values().copied()
    }

    /// The entry a candidate names, if it names one.
    fn named(&self, candidate: &Candidate) -> Option<Redaction<'a>> {
        candidate
            .reference
            .and_then(|reference| self.get(reference))
    }

    /// `text`, a string value of the vCon, in pieces: the text between
    /// references, and each reference that has an entry. Empty text has no
    /// piece, and no piece of text is empty.
    pub fn pieces<'t>(&'t self, text: &'t str) -> impl Iterator<Item = Piece<'t>> + 't
    where
        'a: 't,
    {
        let mut found = candidates(text);
        let mut from = 0;
        let mut held: Option<Redaction<'t>> = None;
        let mut done = false;
        std::iter::from_fn(move || {
            if let Some(entry) = held.take() {
                return Some(Piece::Redacted(entry));
            }
            if done {
                return None;
            }
            let next = if self.is_empty() {
                None
            } else {
                found
                    .by_ref()
                    .find_map(|candidate| self.named(&candidate).map(|entry| (candidate.at, entry)))
            };
            match next {
                Some((at, entry)) => {
                    let before = &text[from..at.start];
                    from = at.end;
                    if before.is_empty() {
                        Some(Piece::Redacted(entry))
                    } else {
                        held = Some(entry);
                        Some(Piece::Text(before))
                    }
                }
                None => {
                    done = true;
                    let rest = &text[from..];
                    (!rest.is_empty()).then_some(Piece::Text(rest))
                }
            }
        })
    }

    /// Whether `text` holds a reference that has an entry.
    #[must_use]
    pub fn redacts(&self, text: &str) -> bool {
        !self.is_empty() && candidates(text).any(|candidate| self.named(&candidate).is_some())
    }

    /// `text` as a person is shown it: each reference that has an entry is
    /// written `[redacted TYPE]`, with the entry's [`Redaction::kind`]. The
    /// `orig` of an entry is never written. Text with no such reference is
    /// returned as it is.
    #[must_use]
    pub fn shown<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if !self.redacts(text) {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        for piece in self.pieces(text) {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Redacted(entry) => {
                    out.push_str("[redacted ");
                    out.push_str(entry.kind);
                    out.push(']');
                }
            }
        }
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn object(value: Value) -> Map<String, Value> {
        let Value::Object(map) = value else {
            panic!("a test vCon is an object")
        };
        map
    }

    fn redacted() -> Map<String, Value> {
        object(json!({
            "vcon": "0.5.0",
            "redacted_strings": [
                {"ref": 1, "type": "FIN_ID_NUM"},
                {"ref": 2, "type": "CONTACT_INFO", "orig": "Alice"},
                {"ref": 7, "type": "x-example"},
                {"ref": 99999}
            ]
        }))
    }

    #[test]
    fn a_reference_with_an_entry_is_a_piece_of_its_own() {
        let vcon = redacted();
        let entries = RedactedStrings::of(&vcon);
        let pieces: Vec<Piece<'_>> = entries
            .pieces("__REDACTED_REF_2 closed __REDACTED_REF_1__REDACTED_REF_99999.")
            .collect();
        let entry = |reference| Piece::Redacted(entries.get(reference).expect("an entry"));
        assert_eq!(
            pieces,
            [
                entry(2),
                Piece::Text(" closed "),
                entry(1),
                entry(99999),
                Piece::Text(".")
            ],
            "references at the start, in the middle and side by side"
        );
        assert_eq!(
            entries.get(2).and_then(|entry| entry.orig),
            Some("Alice"),
            "the entry keeps the substring the vCon keeps"
        );
    }

    #[test]
    fn a_reference_without_an_entry_is_text() {
        let vcon = redacted();
        let entries = RedactedStrings::of(&vcon);
        for literal in [
            "typing __REDACTED_REF_3 hah",
            "__REDACTED_REF_",
            "__REDACTED_REF_0",
            "__REDACTED_REF_01",
            "__REDACTED_REF_100000",
            "__REDACTED_REF_12",
            "__redacted_ref_1",
        ] {
            assert_eq!(
                entries.pieces(literal).collect::<Vec<_>>(),
                [Piece::Text(literal)],
                "no entry is named by {literal:?}: it is what was said"
            );
            assert!(!entries.redacts(literal), "{literal:?} redacts nothing");
            assert_eq!(
                entries.shown(literal),
                literal,
                "{literal:?} is shown as it is"
            );
        }
        assert_eq!(entries.pieces("").count(), 0, "empty text has no piece");
    }

    #[test]
    fn a_reference_is_shown_by_its_type_and_never_by_its_substring() {
        let vcon = redacted();
        let entries = RedactedStrings::of(&vcon);
        assert_eq!(
            entries.shown(
                "__REDACTED_REF_2 gave __REDACTED_REF_1, __REDACTED_REF_7 and __REDACTED_REF_99999"
            ),
            "[redacted CONTACT_INFO] gave [redacted FIN_ID_NUM], [redacted UNSPECIFIED] and \
             [redacted UNSPECIFIED]",
            "a type the draft does not define, and no type, are UNSPECIFIED; orig is not shown"
        );
    }

    #[test]
    fn entries_that_are_not_well_formed_name_nothing() {
        let vcon = object(json!({
            "vcon": "0.5.0",
            "redacted_strings": [
                7,
                {"type": "FIN_ID_NUM"},
                {"ref": 0},
                {"ref": 100_000},
                {"ref": "3"},
                {"ref": 4.0},
                {"ref": 5, "type": "FIN_ID_NUM"},
                {"ref": 5, "type": "CONTACT_INFO"}
            ]
        }));
        let entries = RedactedStrings::of(&vcon);
        assert_eq!(
            entries.len(),
            1,
            "only the entry with a ref from 1 to 99999"
        );
        assert_eq!(
            entries.get(5).map(|entry| entry.kind),
            Some("FIN_ID_NUM"),
            "of two entries with one ref the first is read"
        );
    }

    #[test]
    fn a_vcon_of_0_4_0_has_no_redacted_strings() {
        let mut vcon = redacted();
        vcon.insert("vcon".to_owned(), json!("0.4.0"));
        let entries = RedactedStrings::of(&vcon);
        assert!(entries.is_empty(), "core-04 does not define the member");
        assert_eq!(
            entries.shown("Account __REDACTED_REF_1"),
            "Account __REDACTED_REF_1",
            "so the text is what the vCon holds"
        );
        vcon.remove("vcon");
        assert_eq!(
            RedactedStrings::of(&vcon).len(),
            4,
            "a vCon that names no version and has the member is read as 0.5.0"
        );
        let not_a_list = object(json!({"vcon": "0.5.0", "redacted_strings": {"ref": 1}}));
        assert!(
            RedactedStrings::of(&not_a_list).is_empty(),
            "a member that is no array has no entry"
        );
    }
}
