// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The reader against the Lean model of draft-ietf-vcon-vcon-core-05.
//!
//! `formal/lean` holds a model of the draft's rules on an unsigned vCon,
//! with proofs about the structural ones, and an executable that judges a
//! few thousand small vCons with it. Its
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
//! reader has and the model does not, each with the reason. `inspect`
//! refuses for every rule of the model. The test fails
//! when the two differ on anything else, and when a listed entry no longer
//! describes the reader.
//!
//! `formal/lean/vectors/migrate.jsonl` holds 0.4.0 vCons with what the
//! model's migration makes of each. [`vcon::migrate::to_0_5_0`] must write
//! that vCon wherever it writes one, and may refuse what the model migrates
//! only for a reason in [`REFUSALS`].

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;
use vcon::migrate::{MigrateError, to_0_5_0};
use vcon::read::{Limits, Rejection, inspect};
use vcon::rules::{Version, rules, violations};

/// Why the reader and the model differ on a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The model has no such rule: it does not read what the rule is on.
    /// The reader refuses what the model accepts, and the second field of
    /// the entry says what the model leaves out.
    ReaderOnly,
}

/// Every rule on which the reader and the model differ.
const DISAGREEMENTS: &[(&str, &str, Side)] = &[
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
    (
        "4.1.3-names",
        "the model reads no extension name's characters; a name's syntax is a rule on a \
         string, which the model leaves to the reader (Rules.lean, its preamble)",
        Side::ReaderOnly,
    ),
    (
        "4.5.4-channels",
        "the channels of a recording are read from the bytes of its inline body, and the \
         model holds no content's bytes: inline content is the reader's (Rules.lean, its \
         preamble)",
        Side::ReaderOnly,
    ),
    (
        "4.5-consultation",
        "not stated in the model yet: the model's proof that the migration keeps every rule \
         (MigrateProof.lean) would have to cover the dialogs of a consultation session, \
         which a 0.4.0 transfer dialog's consultation becomes",
        Side::ReaderOnly,
    ),
    (
        "4.6.2-start",
        "not stated in the model yet: the model's 0.4.0 rules (valid04) do not require it of \
         the attachments the migration carries over, so its proof would have to",
        Side::ReaderOnly,
    ),
    (
        "4.7.1-type",
        "not stated in the model yet: the model's 0.4.0 rules (valid04) do not require it of \
         the analyses the migration carries over, so its proof would have to",
        Side::ReaderOnly,
    ),
    (
        "4.1.3-members",
        "not stated in the model yet: it needs the member names of each object of the \
         draft, and the model's proof that the migration keeps every rule would have to \
         cover the members a 0.4.0 vCon carries over",
        Side::ReaderOnly,
    ),
    (
        "2.5-member-name",
        "a member name's syntax is a rule on a string, which the model leaves to the \
         reader (Rules.lean, its preamble)",
        Side::ReaderOnly,
    ),
];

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

    let mut count = 0usize;
    let mut differ: Vec<String> = Vec::new();
    let mut refused_for: BTreeSet<String> = BTreeSet::new();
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

        // inspect holds a vCon to the version it names, and refuses one
        // that names none: every vector names 0.5.0, what is no version, or
        // none.
        let expected = vcon.contains_key("vcon") && found.is_empty();
        if read.is_ok() != expected {
            differ.push(format!(
                "vector {id}: the reader's rules say {}, inspect says {read:?}",
                if expected { "take it" } else { "refuse it" }
            ));
            continue;
        }
        match (&read, of_model.as_slice()) {
            (Ok(_), []) => {}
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
    // Every rule of the model is shown to refuse: some vector that breaks
    // it was refused.
    let unproved: Vec<&String> = model_rules
        .iter()
        .filter(|rule| !refused_for.contains(*rule))
        .collect();
    assert!(
        unproved.is_empty(),
        "no vector that breaks these rules was refused by the reader: {unproved:?}"
    );
    // The model's own vectors add a `must_support` that is no array, so the
    // reader's rule on its type is seen; this guards the count of the
    // reader's own rules above against a table that is never consulted.
    assert!(
        own_seen.contains("4.1.4-legacy-type"),
        "the reader's own rules are run on the vectors: {own_seen:?}"
    );
}

/// Why the migration refuses a 0.4.0 vCon that the model migrates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Refusal {
    /// [`MigrateError::Rejected`].
    Reader,
    /// [`MigrateError::Invalid`].
    Rule,
    /// [`MigrateError::LaterName`].
    LaterName,
    /// [`MigrateError::UnlistedExtension`].
    Unlisted,
}

/// Every way the migration refuses what the model's `valid04` and
/// `migratable` take. Each makes the migration stricter than the model, and
/// none writes another vCon than the model's.
const REFUSALS: &[(Refusal, &str)] = &[
    (
        Refusal::Reader,
        "the reader holds a 0.4.0 vCon to every rule of 0.4.0 before it is migrated; the \
         model's valid04 states only the rules of 0.4.0 that the migration rests on",
    ),
    (
        Refusal::Rule,
        "the migration takes only the five dialog types 0.4.0 defines; the model's valid04 \
         takes any string, and migrates a dialog of another type as it is",
    ),
    (
        Refusal::LaterName,
        "a 0.4.0 vCon with a top-level `sessions` or `events` member: the model's migration \
         writes over it, and the migration refuses rather than drop what it cannot read",
    ),
    (
        Refusal::Unlisted,
        "a member 0.4.0 does not define in a vCon that lists no extension: the model cannot \
         tell which members a draft defines, and keeps every member",
    ),
];

#[test]
fn the_migration_writes_what_the_lean_model_writes() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/lean/vectors/migrate.jsonl");
    let text = std::fs::read_to_string(&path).expect("read the migration vector file");
    let mut lines = text.lines();
    let header: Value =
        serde_json::from_str(lines.next().expect("a header line")).expect("the header is JSON");
    assert_eq!(
        header["from"].as_str(),
        Some("0.4.0"),
        "the migration vectors are 0.4.0 vCons"
    );
    let supported: BTreeSet<String> = strings(&header["supported"]).into_iter().collect();
    let flag = |vector: &Value, name: &str| {
        vector[name]
            .as_bool()
            .unwrap_or_else(|| panic!("a vector has a boolean {name}"))
    };

    let mut count = 0usize;
    let mut equal = 0usize;
    let mut unversioned = 0usize;
    let mut differ: Vec<String> = Vec::new();
    let mut seen: BTreeSet<Refusal> = BTreeSet::new();

    for line in lines {
        count += 1;
        let vector: Value = serde_json::from_str(line).expect("a vector line is JSON");
        let id = vector["id"].as_u64().expect("a vector id");
        let valid04 = flag(&vector, "valid04");
        let migratable = flag(&vector, "migratable");
        let valid05 = flag(&vector, "valid05");
        let body = vector["vcon"].to_string();

        match to_0_5_0(body.as_bytes(), &LIMITS, &supported) {
            Ok(written) => {
                let written: Value =
                    serde_json::from_slice(&written).expect("the migration writes JSON");
                // A vCon with no `vcon` member is taken as 0.4.0; the model's
                // valid04 requires the member, and its migration writes it.
                let no_version = vector["vcon"].get("vcon").is_none();
                if written != vector["migrated"] {
                    differ.push(format!(
                        "vector {id}: the migration wrote {written}, the model {}",
                        vector["migrated"]
                    ));
                } else if !migratable || !valid05 || (!valid04 && !no_version) {
                    differ.push(format!(
                        "vector {id}: migrated, and the model says valid04 {valid04}, \
                         migratable {migratable}, valid05 {valid05}"
                    ));
                } else {
                    equal += 1;
                    unversioned += usize::from(no_version);
                }
            }
            // The migration gives nothing the reader refuses, so this is a
            // vCon it could not write right.
            Err(MigrateError::Result(why)) => differ.push(format!(
                "vector {id}: the reader refuses what the migration wrote: {why:?}"
            )),
            Err(error) if valid04 && migratable => {
                seen.insert(match error {
                    MigrateError::Rejected(_) => Refusal::Reader,
                    MigrateError::Invalid { .. } => Refusal::Rule,
                    MigrateError::LaterName { .. } => Refusal::LaterName,
                    MigrateError::UnlistedExtension { .. } => Refusal::Unlisted,
                    other => {
                        differ.push(format!(
                            "vector {id}: the model migrates it, the migration says {other}"
                        ));
                        continue;
                    }
                });
            }
            // A valid 0.4.0 vCon the model's migration is not defined for:
            // it has a name only 0.5.0 defines, or a transfer that lacks a
            // member every transfer event must have.
            Err(error) if valid04 => {
                if !matches!(
                    error,
                    MigrateError::LaterName { .. } | MigrateError::TransferWithout { .. }
                ) {
                    differ.push(format!(
                        "vector {id}: the model's migration is not defined for it, the \
                         migration says {error}"
                    ));
                }
            }
            // Neither takes it.
            Err(_) => {}
        }
    }

    assert_eq!(
        Some(count as u64),
        header["vectors"].as_u64(),
        "the migration vector file holds another number of vectors than its header says"
    );
    assert!(
        differ.is_empty(),
        "the migration and the model differ ({} vectors); the first: {:?}",
        differ.len(),
        first_few(&differ)
    );
    assert!(
        equal >= 600,
        "only {equal} of {count} vectors were migrated to the model's vCon"
    );
    assert!(
        unversioned > 0,
        "no vector without a vcon member was migrated"
    );
    let listed: BTreeSet<Refusal> = REFUSALS.iter().map(|(refusal, _)| *refusal).collect();
    assert_eq!(
        seen, listed,
        "REFUSALS lists every way the migration refuses what the model migrates, and each \
         is seen on a vector"
    );
}
