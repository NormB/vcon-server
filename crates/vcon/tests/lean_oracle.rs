// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The reader against the Lean model of draft-ietf-vcon-vcon-core-05.
//!
//! `formal/lean` holds a model of the draft's structural rules with proofs,
//! and an executable that judges a few thousand small vCons with it. Its
//! output is committed as `formal/lean/vectors/core-05.jsonl`; CI builds the
//! model, runs the executable again and fails when the file differs.
//!
//! The reader states the same rules, under the same ids, in
//! [`vcon::rules`]. The two were written apart from the same text, so where
//! they differ one of them is wrong against the draft. This test gives each
//! vector to both ends of the reader:
//!
//! - [`vcon::rules::violations`] must name, of the model's rules, exactly
//!   the ones the model says the vector breaks, and the first of them must
//!   be the model's first;
//! - [`vcon::read::inspect`] must tell the form the model tells, and must
//!   take the vector when it breaks no rule and refuse it when it breaks
//!   one.
//!
//! What is left of a difference is in [`DISAGREEMENTS`]: the rules the
//! reader has and the model does not, each with the reason, and the one
//! rule of the model that `inspect` does not refuse for. The test fails
//! when the two differ on anything else, and when a listed entry no longer
//! describes the reader.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;
use vcon::read::{Limits, Rejection, inspect};
use vcon::rules::{Version, rules, violations};

/// Why the reader and the model differ on a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The model has no such rule: it does not read what the rule is on.
    /// The reader refuses what the model accepts, and the second field of
    /// the entry says what the model leaves out.
    ReaderOnly,
    /// The model has the rule and [`violations`] reports it, but [`inspect`]
    /// does not refuse a vCon that breaks it alone. The second field says
    /// why.
    InspectTakes,
}

/// What the model leaves out, by the kind of thing.
const SYNTAX: &str = "the model's String is any text; it has no syntax of a date, a uuid, a \
                      DID, a media type, a hash or a URL";
const CONTENT: &str = "the model does not read inline or external content: body, encoding, \
                       url, content_hash, mediatype";
const SCALAR: &str = "the model gives a type to the members that hold an index or an array \
                      of objects, and to no other";
const PARTY: &str = "the model reads no member of a Party Object";
const REDACTION: &str = "the model reads neither redacted_strings nor the members of a \
                         Redacted_segments Object";

/// Every rule on which the reader and the model differ.
const DISAGREEMENTS: &[(&str, &str, Side)] = &[
    (
        "4.1.1-present",
        "a vCon with no `vcon` member is taken when it keeps the rest of the rules of 0.5.0 \
         or of 0.4.0, so that what was written before the member was required still reads; \
         the model, of 0.5.0 alone, refuses it",
        Side::InspectTakes,
    ),
    ("4.1.2-uuid-syntax", SYNTAX, Side::ReaderOnly),
    (
        "4.1.4-legacy-type",
        "core-05 has no `must_support`, so the model does not read it; the reader reads it \
         as `critical`, on purpose",
        Side::ReaderOnly,
    ),
    (
        "4.1.4-legacy",
        "core-05 has no `must_support`, so the model does not read it; the reader reads it \
         as `critical`, on purpose",
        Side::ReaderOnly,
    ),
    ("4.1.5-date", SYNTAX, Side::ReaderOnly),
    ("4.1.6-date", SYNTAX, Side::ReaderOnly),
    ("4.1.7-type", SCALAR, Side::ReaderOnly),
    ("4.1.16-type", REDACTION, Side::ReaderOnly),
    (
        "4.1.3-present",
        "the model takes any token for a type, a disposition and an encoding; the reader \
         wants `extensions` to name an extension when a token is not one the draft defines",
        Side::ReaderOnly,
    ),
    ("4.2.1-date", SYNTAX, Side::ReaderOnly),
    ("4.2.2-duration", SCALAR, Side::ReaderOnly),
    ("4.2.5-session-id", SCALAR, Side::ReaderOnly),
    ("4.2.8-description", SCALAR, Side::ReaderOnly),
    ("4.3.2-date", SYNTAX, Side::ReaderOnly),
    (
        "4.3.6-range",
        "the model does not count the channels of a recording",
        Side::ReaderOnly,
    ),
    ("4.3.8-type", SCALAR, Side::ReaderOnly),
    ("4.4-types", PARTY, Side::ReaderOnly),
    ("4.4.6-did", PARTY, Side::ReaderOnly),
    ("4.4.9-civic", PARTY, Side::ReaderOnly),
    ("4.5.2-date", SYNTAX, Side::ReaderOnly),
    ("4.5.3-duration", SCALAR, Side::ReaderOnly),
    ("4.5.5-inline", CONTENT, Side::ReaderOnly),
    ("4.5.9-session-id", SCALAR, Side::ReaderOnly),
    ("4.5.12-type", REDACTION, Side::ReaderOnly),
    ("4.5.12-members", REDACTION, Side::ReaderOnly),
    ("4.5.12-date", SYNTAX, Side::ReaderOnly),
    ("4.5.12-range", REDACTION, Side::ReaderOnly),
    ("4.5-types", SCALAR, Side::ReaderOnly),
    ("4.6.2-date", SYNTAX, Side::ReaderOnly),
    ("4.6.6-inline", CONTENT, Side::ReaderOnly),
    ("4.6-types", SCALAR, Side::ReaderOnly),
    ("4.7-types", SCALAR, Side::ReaderOnly),
    ("4.8.1-ref", REDACTION, Side::ReaderOnly),
    ("4.8.1-unique", REDACTION, Side::ReaderOnly),
    ("4.8-types", REDACTION, Side::ReaderOnly),
    ("2.2-mediatype", SYNTAX, Side::ReaderOnly),
    ("2.2-content-hash", SYNTAX, Side::ReaderOnly),
    ("2.3.2-encoding", CONTENT, Side::ReaderOnly),
    ("2.3.2-body", CONTENT, Side::ReaderOnly),
    ("2.4-content-hash", CONTENT, Side::ReaderOnly),
    ("2.4.1-https", SYNTAX, Side::ReaderOnly),
    ("2.4.2-inline", CONTENT, Side::ReaderOnly),
];

/// The rule of the model that `inspect` does not refuse for.
const VERSION_PRESENT: &str = "4.1.1-present";

const LIMITS: Limits = Limits::new(1 << 20);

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

/// The first few of `items`, for a failure message.
fn first_few(items: &[String]) -> &[String] {
    &items[..items.len().min(10)]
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
    let in_model = |rule: &str| model_rules.iter().any(|r| r == rule);

    // Every rule of the reader is a rule of the model, in the model's
    // order, or is listed as the reader's own; and nothing else is listed.
    let reader_rules: Vec<&str> = rules(Version::V0_5_0)
        .iter()
        .map(|rule| rule.id())
        .collect();
    let shared: Vec<&str> = reader_rules
        .iter()
        .copied()
        .filter(|rule| in_model(rule))
        .collect();
    assert_eq!(
        shared, model_rules,
        "the reader states every rule of the model, under its id and in its order"
    );
    let own: Vec<&str> = reader_rules
        .iter()
        .copied()
        .filter(|rule| !in_model(rule))
        .collect();
    let listed_own: Vec<&str> = DISAGREEMENTS
        .iter()
        .filter(|(_, _, side)| *side == Side::ReaderOnly)
        .map(|(id, _, _)| *id)
        .collect();
    assert_eq!(
        own, listed_own,
        "DISAGREEMENTS lists the rules the reader has and the model does not, in the reader's order"
    );
    let taken: Vec<&str> = DISAGREEMENTS
        .iter()
        .filter(|(_, _, side)| *side == Side::InspectTakes)
        .map(|(id, _, _)| *id)
        .collect();
    assert_eq!(
        taken,
        [VERSION_PRESENT],
        "inspect takes a vCon that breaks one rule of the model, and no other"
    );

    let mut count = 0usize;
    let mut differ: Vec<String> = Vec::new();
    let mut refused_for: BTreeSet<String> = BTreeSet::new();
    let mut taken_without_version = 0usize;
    let mut own_seen: BTreeSet<&str> = BTreeSet::new();

    for line in lines {
        count += 1;
        let vector: Value = serde_json::from_str(line).expect("a vector line is JSON");
        let id = vector["id"].as_u64().expect("a vector id");
        let model_form = vector["form"].as_str().expect("a form");
        let verdict = vector["verdict"].as_str().expect("a verdict");
        let broken = strings(&vector["rules"]);

        let read = inspect(vcon_text(line).as_bytes(), None, &LIMITS, &supported);
        let reader_form = match &read {
            Err(Rejection::NoForm) => "none",
            Err(Rejection::AmbiguousForm) => "ambiguous",
            Ok(found) => found.form.as_str(),
            // A refusal past the form: the form was told, and only an
            // unsigned vCon or a signed one is read further.
            Err(_) => model_form,
        };
        if reader_form != model_form {
            differ.push(format!(
                "vector {id}: the model's form is {model_form}, the reader's {reader_form}"
            ));
            continue;
        }
        if model_form != "unsigned" {
            // The model reads no signed or encrypted content.
            continue;
        }

        let Value::Object(vcon) = &vector["vcon"] else {
            panic!("vector {id} is not an object")
        };
        let found = violations(vcon, Version::V0_5_0, &supported);
        let of_model: Vec<&str> = found
            .iter()
            .map(|v| v.rule)
            .filter(|rule| in_model(rule))
            .collect();
        own_seen.extend(found.iter().map(|v| v.rule).filter(|rule| !in_model(rule)));
        if of_model != broken {
            differ.push(format!(
                "vector {id}: the model says it breaks {broken:?}, the reader {of_model:?}"
            ));
            continue;
        }
        match (verdict, broken.is_empty()) {
            ("valid", true) | ("invalid", false) => {}
            _ => panic!("vector {id} has the verdict {verdict} and breaks {broken:?}"),
        }
        if vector["rule"].as_str() != broken.first().map(String::as_str) {
            panic!("vector {id}: the model's first rule is not the first of its rules");
        }

        // inspect holds a vCon to the version it names. Every vector that
        // names one names 0.5.0 or what is no version; one that names none
        // is taken when all it breaks, of 0.5.0 or of 0.4.0, is the rule
        // that requires the member.
        let only_version = |version| {
            violations(vcon, version, &supported)
                .iter()
                .all(|v| v.rule == VERSION_PRESENT)
        };
        let expected = if vcon.contains_key("vcon") {
            found.is_empty()
        } else {
            only_version(Version::V0_5_0) || only_version(Version::V0_4_0)
        };
        if read.is_ok() != expected {
            differ.push(format!(
                "vector {id}: the reader's rules say {}, inspect says {read:?}",
                if expected { "take it" } else { "refuse it" }
            ));
            continue;
        }
        match (&read, of_model.as_slice()) {
            (Ok(_), []) => {}
            (Ok(_), [VERSION_PRESENT]) => taken_without_version += 1,
            (Ok(_), _) => differ.push(format!(
                "vector {id}: inspect takes it, the model refuses it for {broken:?}"
            )),
            (Err(_), _) => refused_for.extend(broken.iter().cloned()),
        }
    }

    assert_eq!(
        Some(count as u64),
        header["vectors"].as_u64(),
        "the vector file holds another number of vectors than its header says"
    );
    assert!(count >= 3000, "the vector file holds only {count} vectors");
    assert!(
        differ.is_empty(),
        "the reader and the model differ where DISAGREEMENTS lists nothing ({} vectors); \
         the first: {:?}",
        differ.len(),
        first_few(&differ)
    );
    assert!(
        taken_without_version > 0,
        "no vector without a vcon member was taken; remove {VERSION_PRESENT} from DISAGREEMENTS"
    );
    // Every rule of the model but the one inspect takes is shown to refuse:
    // some vector that breaks it was refused.
    let unproved: Vec<&String> = model_rules
        .iter()
        .filter(|rule| *rule != VERSION_PRESENT && !refused_for.contains(*rule))
        .collect();
    assert!(
        unproved.is_empty(),
        "no vector that breaks these rules was refused by the reader: {unproved:?}"
    );
    // The model's own vectors hold a hash that is no hash (`sha512-x`), so
    // the reader's rule on its syntax is seen; this guards the count of the
    // reader's own rules above against a table that is never consulted.
    assert!(
        own_seen.contains("2.2-content-hash"),
        "the reader's own rules are run on the vectors: {own_seen:?}"
    );
}
