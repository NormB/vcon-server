// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The reader against the Lean model of draft-ietf-vcon-vcon-core-05.
//!
//! `formal/lean` holds a model of the draft's structural rules with proofs,
//! and an executable that judges a few thousand small vCons with it. Its
//! output is committed as `formal/lean/vectors/core-05.jsonl`; CI builds the
//! model, runs the executable again and fails when the file differs.
//!
//! This test gives each vector to [`vcon::read::inspect`] and compares the
//! two verdicts. The model and the reader were written apart from the same
//! text, so where they differ one of them is wrong against the draft, or
//! one of them does not cover the rule. Every such difference is listed in
//! [`DISAGREEMENTS`], by rule id, and the test fails:
//!
//! - when the two differ on a rule that is not listed,
//! - when the reader starts to refuse what a listed rule forbids, so that
//!   the entry is removed with the change that closes the gap, and
//! - when no vector shows a listed difference any more.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;
use vcon::read::{Limits, Rejection, inspect};

/// Why the reader and the model differ on a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The draft states the rule and the reader does not check it yet: the
    /// reader accepts what the model refuses. The second field of the entry
    /// is the row of the -05 gap analysis that records it as missing. A
    /// row named for a fourth-level section has that level after a colon
    /// (`4.2.8:1` for the first subsection of 4.2.8), since the commit scan
    /// reads four numbers joined by dots as an address.
    ReaderLacks,
    /// The reader refuses what the model accepts. The second field of the
    /// entry says which of the two is right against the draft.
    ReaderStricter,
}

/// Every rule on which the reader and the model differ today. The first
/// field is the rule id the oracle prints, or, for the form of a body and
/// for a refusal the model does not have, an id given by [`form_difference`]
/// and [`stricter`].
const DISAGREEMENTS: &[(&str, &str, Side)] = &[
    // The form (-05 section 6.4).
    (
        "6.4-unsigned-marker",
        "4-contain-one/R: the reader takes `uuid` alone as the unsigned marker; \
         the model takes the six markers of section 6.4 only",
        Side::ReaderLacks,
    ),
    (
        "6.4-sessions-events",
        "6.4-forms: the reader does not take `sessions` or `events` as an unsigned marker",
        Side::ReaderLacks,
    ),
    (
        "6.4-one-form",
        "6.4-forms: the reader reads a body with an unsigned marker and the signed or the \
         encrypted pair as signed or encrypted; the model refuses it as ambiguous, the stricter reading",
        Side::ReaderLacks,
    ),
    // The unsigned vCon, in the order of the draft.
    ("4.1.1-present", "4.1.1-value/R", Side::ReaderLacks),
    ("4.1.1-value", "4.1.1-value/R", Side::ReaderLacks),
    ("4.1.3-type", "4.1.3-present", Side::ReaderLacks),
    (
        "4.1.3-critical-subset",
        "4.1.3-critical-subset/R",
        Side::ReaderLacks,
    ),
    ("4.1.5-type", "4.1.5-type", Side::ReaderLacks),
    ("4.1.6-type", "2.2-date/R", Side::ReaderLacks),
    ("4.1.8-exclusive", "4.1.8-exclusive/R", Side::ReaderLacks),
    ("4.1.8-from-type", "4.1.8:1-type", Side::ReaderLacks),
    ("4.1.8-from-hash", "4.1.8:1-hash", Side::ReaderLacks),
    ("4.1.9-from-uuid", "4.1.9-ref", Side::ReaderLacks),
    ("4.1.9-from-hash", "4.1.9:1-hash", Side::ReaderLacks),
    ("4.1.8-renamed", "4-refer-prior", Side::ReaderLacks),
    ("4.1.9-renamed", "4-refer-prior", Side::ReaderLacks),
    (
        "7.3.2-group-reserved",
        "2.12 vCon `group`",
        Side::ReaderLacks,
    ),
    ("4.1.10-type", "2.12 vCon `sessions`", Side::ReaderLacks),
    ("4.1.11-type", "2.12 vCon `parties`", Side::ReaderLacks),
    ("4.1.12-type", "2.12 vCon `events`", Side::ReaderLacks),
    ("4.1.13-type", "2.12 vCon `dialog`", Side::ReaderLacks),
    ("4.1.14-type", "2.12 vCon `analysis`", Side::ReaderLacks),
    ("4.1.15-type", "2.12 vCon `attachments`", Side::ReaderLacks),
    (
        "4.1.10-session-must",
        "4.1.10-session-must",
        Side::ReaderLacks,
    ),
    ("4.2.3-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.2.4-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.2.6-type", "2.12 Session `sessions`", Side::ReaderLacks),
    ("4.2.7-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.2.8-session", "4.2.8:1-session", Side::ReaderLacks),
    ("4.2.8-type", "4.2.8:2-type", Side::ReaderLacks),
    ("4.3.1-type", "4.3.1-type", Side::ReaderLacks),
    ("4.3.2-time", "4.3.2-time", Side::ReaderLacks),
    ("4.3.3-present", "4.3.3-present", Side::ReaderLacks),
    ("4.3.3-single", "4.3.3-single", Side::ReaderLacks),
    ("4.3.3-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.3.4-party", "4.3.4-party", Side::ReaderLacks),
    ("4.3.4-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.3.5-dialog", "4.3.5-dialog", Side::ReaderLacks),
    ("4.3.5-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.3.5-recording", "4.3.5-recording", Side::ReaderLacks),
    ("4.3.6-present", "4.3.6-present", Side::ReaderLacks),
    (
        "4.3.7-contributors",
        "4.3.7-contributors",
        Side::ReaderLacks,
    ),
    ("4.3.7-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.3.8-button", "4.3.8-button", Side::ReaderLacks),
    ("4.3.9-transferee", "4.3.9-transferee", Side::ReaderLacks),
    ("4.3.9-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.3.10-target", "4.3.10-target", Side::ReaderLacks),
    ("4.3.10-range", "2.2-uint/R", Side::ReaderLacks),
    (
        "4.3.11-consultation",
        "4.3.11-consultation",
        Side::ReaderLacks,
    ),
    ("4.3.11-range", "2.2-uint/R", Side::ReaderLacks),
    (
        "4.3.12-target-session",
        "4.3.12-target-session",
        Side::ReaderLacks,
    ),
    ("4.3.12-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.5.1-empty", "4.5.1-empty/R", Side::ReaderLacks),
    ("4.5.1-type", "4.5.1-type/R", Side::ReaderLacks),
    (
        "4.5-removed-transfer",
        "4.5-removed-transfer",
        Side::ReaderLacks,
    ),
    ("4.5-removed-set", "4.5-removed-set", Side::ReaderLacks),
    (
        "4.5-removed-history",
        "4.5-removed-history",
        Side::ReaderLacks,
    ),
    (
        "4.5-removed-originator",
        "4.5-removed-originator",
        Side::ReaderLacks,
    ),
    ("4.5.4-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.5.1-table5-x", "4.5.1:4-T5-X/R", Side::ReaderLacks),
    ("4.5.8-must", "4.5.8/R", Side::ReaderLacks),
    ("4.6.3-party", "4.6.3-party/R", Side::ReaderLacks),
    ("4.6.3-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.6.4-either", "4.6.4-either/R", Side::ReaderLacks),
    ("4.6.4-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.6.5-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.7.2-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.7.3-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.7.4-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.7.5-range", "2.2-uint/R", Side::ReaderLacks),
    ("4.7.5-no-self", "4.7.5-no-self", Side::ReaderLacks),
    ("4.7.8-vendor", "4.7.8-vendor/R", Side::ReaderLacks),
    // Refusals the model does not have.
    (
        "4.1.2-uuid-syntax",
        "the reader is right: it wants the RFC 9562 text form; to the model a uuid is any String",
        Side::ReaderStricter,
    ),
    (
        "4.1.4-legacy",
        "4.1.4-legacy: the reader reads `must_support` as `critical`; -05 has no such \
         member, so the model ignores it; the reader keeps it on purpose",
        Side::ReaderStricter,
    ),
];

/// The rules of the model that the reader checks: a vector that breaks one
/// is refused by both.
const READER_CHECKS: &[&str] = &[
    "4.1.2-present",
    "4.1.2-type",
    "4.1.4-type",
    "2.5-critical-refuse",
    "4.1.5-present",
];

const LIMITS: Limits = Limits::new(1 << 20);

/// What the reader makes of the form of a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReaderForm {
    None,
    Ambiguous,
    Found,
}

/// The id of the listed difference between the model's form and the
/// reader's, `Ok(None)` when they agree, and `Err` when they differ in a way
/// no entry describes.
fn form_difference(model: &str, reader: ReaderForm) -> Result<Option<&'static str>, ()> {
    match (model, reader) {
        ("none", ReaderForm::None) | ("ambiguous", ReaderForm::Ambiguous) => Ok(None),
        ("unsigned" | "signed" | "encrypted", ReaderForm::Found) => Ok(None),
        ("none", ReaderForm::Found) => Ok(Some("6.4-unsigned-marker")),
        ("unsigned", ReaderForm::None) => Ok(Some("6.4-sessions-events")),
        ("ambiguous", ReaderForm::Found) => Ok(Some("6.4-one-form")),
        _ => Err(()),
    }
}

/// The id of the refusal the model does not have, when `refusal` is one.
fn stricter(vcon: &Value, refusal: &Rejection) -> Option<&'static str> {
    match refusal {
        Rejection::BadUuid if vcon.get("uuid").is_some_and(Value::is_string) => {
            Some("4.1.2-uuid-syntax")
        }
        Rejection::BadCritical | Rejection::UnsupportedCritical(_)
            if vcon.get("must_support").is_some() =>
        {
            Some("4.1.4-legacy")
        }
        _ => None,
    }
}

/// The text of the vCon of one line of the vector file, byte for byte as the
/// oracle printed it. `"vcon"` is the last member of the line's object, and
/// no member before it holds that text.
fn vcon_text(line: &str) -> &str {
    let key = "\"vcon\":";
    let start = line.find(key).expect("a vector line has a vcon member") + key.len();
    &line[start..line.len() - 1]
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("an array of strings")
        .iter()
        .map(|s| s.as_str().expect("a string").to_owned())
        .collect()
}

#[test]
fn the_reader_and_the_lean_model_differ_only_on_the_listed_rules() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/lean/vectors/core-05.jsonl");
    let text = std::fs::read_to_string(&path).expect("read the vector file");
    let mut lines = text.lines();
    let header: Value =
        serde_json::from_str(lines.next().expect("a header line")).expect("the header is JSON");
    let supported: BTreeSet<String> = strings(&header["supported"]).into_iter().collect();
    let model_rules = strings(&header["rules"]);

    let listed: BTreeMap<&str, Side> = DISAGREEMENTS
        .iter()
        .map(|(id, _, side)| (*id, *side))
        .collect();
    assert_eq!(
        listed.len(),
        DISAGREEMENTS.len(),
        "a rule id is listed twice in DISAGREEMENTS"
    );
    // Every rule of the model is on exactly one side: the reader checks it,
    // or it is listed. A rule added to the model has to be placed.
    for rule in &model_rules {
        let checked = READER_CHECKS.contains(&rule.as_str());
        let lacking = listed.get(rule.as_str()) == Some(&Side::ReaderLacks);
        assert!(
            checked != lacking,
            "model rule {rule} must be in READER_CHECKS or in DISAGREEMENTS as ReaderLacks, not both"
        );
    }
    for rule in READER_CHECKS {
        assert!(
            model_rules.iter().any(|r| r == rule),
            "READER_CHECKS names {rule}, which is not a rule of the model"
        );
    }

    let mut count = 0usize;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut refused_for: BTreeSet<String> = BTreeSet::new();
    let mut unlisted: Vec<String> = Vec::new();
    let mut now_refused: BTreeSet<String> = BTreeSet::new();

    for line in lines {
        count += 1;
        let vector: Value = serde_json::from_str(line).expect("a vector line is JSON");
        let id = vector["id"].as_u64().expect("a vector id");
        let model_form = vector["form"].as_str().expect("a form");
        let verdict = vector["verdict"].as_str().expect("a verdict");
        let broken = strings(&vector["rules"]);
        let vcon = &vector["vcon"];

        let read = inspect(vcon_text(line).as_bytes(), None, &LIMITS, &supported);
        let reader_form = match &read {
            Err(Rejection::NoForm) => ReaderForm::None,
            Err(Rejection::AmbiguousForm) => ReaderForm::Ambiguous,
            _ => ReaderForm::Found,
        };
        match form_difference(model_form, reader_form) {
            Ok(None) => {}
            Ok(Some(difference)) => {
                seen.insert(difference);
                continue;
            }
            Err(()) => {
                unlisted.push(format!(
                    "vector {id}: the model's form is {model_form}, the reader's {reader_form:?}"
                ));
                continue;
            }
        }
        if model_form != "unsigned" {
            // The model reads no signed or encrypted content, and both took
            // a body with no form, or with two, as such.
            continue;
        }

        let extra = read
            .as_ref()
            .err()
            .and_then(|refusal| stricter(vcon, refusal));
        match (verdict, &read) {
            ("valid", Ok(_)) => {}
            ("valid", Err(refusal)) => match extra {
                Some(difference) => {
                    seen.insert(difference);
                }
                None => unlisted.push(format!(
                    "vector {id}: the model accepts it, the reader refuses it as {refusal:?}"
                )),
            },
            ("invalid", _) => {
                let reader_should_refuse = broken
                    .iter()
                    .any(|rule| listed.get(rule.as_str()) != Some(&Side::ReaderLacks));
                match (reader_should_refuse, &read) {
                    (true, Err(_)) => refused_for.extend(broken.iter().cloned()),
                    (true, Ok(_)) => unlisted.push(format!(
                        "vector {id}: the reader accepts it, the model refuses it for {broken:?}"
                    )),
                    (false, Ok(_)) => {
                        for rule in &broken {
                            let (listed_id, _) = listed
                                .get_key_value(rule.as_str())
                                .expect("every broken rule is listed here");
                            seen.insert(listed_id);
                        }
                    }
                    (false, Err(_)) => match extra {
                        Some(difference) => {
                            seen.insert(difference);
                        }
                        None => {
                            now_refused.insert(format!("{broken:?}"));
                        }
                    },
                }
            }
            (other, _) => {
                panic!("vector {id} has the verdict {other}, which this test does not know")
            }
        }
    }

    assert_eq!(
        Some(count as u64),
        header["vectors"].as_u64(),
        "the vector file holds another number of vectors than its header says"
    );
    assert!(count >= 3000, "the vector file holds only {count} vectors");
    assert!(
        unlisted.is_empty(),
        "the reader and the model differ where DISAGREEMENTS lists nothing ({} vectors); \
         the first: {:?}",
        unlisted.len(),
        &unlisted[..unlisted.len().min(10)]
    );
    assert!(
        now_refused.is_empty(),
        "the reader now refuses vectors that break only listed rules; remove from DISAGREEMENTS \
         the rule it now checks, among: {now_refused:?}"
    );
    let stale: Vec<&str> = DISAGREEMENTS
        .iter()
        .map(|(id, _, _)| *id)
        .filter(|id| !seen.contains(id))
        .collect();
    assert!(
        stale.is_empty(),
        "no vector shows these listed differences any more; remove them from DISAGREEMENTS: {stale:?}"
    );
    let unproved: Vec<&&str> = READER_CHECKS
        .iter()
        .filter(|rule| !refused_for.contains(**rule))
        .collect();
    assert!(
        unproved.is_empty(),
        "no vector that breaks these rules was refused by the reader: {unproved:?}"
    );
}
