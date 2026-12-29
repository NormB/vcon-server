// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon::migrate::to_0_5_0`: each item of Appendix A.1 of
//! draft-ietf-vcon-vcon-core-05 with a 0.4.0 vCon and what it becomes, the
//! examples of core-04, and each vCon that is refused.

use std::collections::BTreeSet;
use std::io::Write;

use serde_json::{Value, json};
use vcon::Form;
use vcon::migrate::{MigrateError, to_0_5_0};
use vcon::read::{Limits, inspect};

const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const LIMITS: Limits = Limits::new(1 << 20);

/// A 0.4.0 vCon with three parties and `dialog`, and the members of
/// `more` besides.
fn old(dialog: Value, more: Value) -> Value {
    let mut vcon = json!({
        "vcon": "0.4.0",
        "uuid": ID,
        "created_at": "2026-10-23T00:00:00Z",
        "parties": [{"tel": "+1-555-0100"}, {"tel": "+1-555-0101"}, {"tel": "+1-555-0102"}],
        "dialog": dialog,
    });
    for (name, value) in more.as_object().expect("an object of members") {
        vcon[name] = value.clone();
    }
    vcon
}

fn recording() -> Value {
    json!({"type": "recording", "start": "2026-10-23T00:00:00Z", "parties": [0, 1],
           "mediatype": "audio/x-wav", "url": "https://example.com/a.wav",
           "content_hash": "sha512-AA"})
}

fn text(parties: Value) -> Value {
    json!({"type": "text", "start": "2026-10-23T00:00:00Z", "parties": parties,
           "mediatype": "text/plain", "body": "hello", "encoding": "none"})
}

fn with(mut object: Value, more: Value) -> Value {
    for (name, value) in more.as_object().expect("an object of members") {
        object[name] = value.clone();
    }
    object
}

fn without(mut object: Value, name: &str) -> Value {
    object.as_object_mut().expect("an object").remove(name);
    object
}

fn migrate_with(vcon: &Value, supported: &[&str]) -> Result<Value, MigrateError> {
    let supported: BTreeSet<String> = supported.iter().map(|s| (*s).to_owned()).collect();
    to_0_5_0(vcon.to_string().as_bytes(), &LIMITS, &supported)
        .map(|bytes| serde_json::from_slice(&bytes).expect("the result is JSON"))
}

fn migrate(vcon: &Value) -> Result<Value, MigrateError> {
    migrate_with(vcon, &[])
}

fn migrated(vcon: &Value) -> Value {
    migrate(vcon).unwrap_or_else(|e| panic!("{vcon} is migrated: {e}"))
}

// ---- Each item of Appendix A.1. ----

#[test]
fn the_version_becomes_0_5_0_and_a_session_references_every_dialog() {
    let new = migrated(&old(json!([recording(), recording()]), json!({})));
    assert_eq!(new["vcon"], "0.5.0", "A.1: the vcon parameter value");
    assert_eq!(
        new["sessions"][0],
        json!({"dialog": [0, 1]}),
        "A.1: a Session Object which references all of its Dialog Objects"
    );
    assert_eq!(
        new["sessions"].as_array().map(Vec::len),
        Some(3),
        "and one Session Object for each Dialog Object"
    );
    assert_eq!(
        new["sessions"][2],
        json!({"dialog": [1], "parties": [0, 1]}),
        "the Session Object of dialog 1 holds it and its parties"
    );
    assert_eq!(new["dialog"][1], recording(), "a recording is unchanged");
    assert_eq!(
        new["events"],
        json!([]),
        "no party_history and no transfer: no events"
    );
}

#[test]
fn each_party_history_entry_becomes_an_event_of_the_dialogs_session() {
    let history = json!([
        {"party": 1, "time": "2026-10-23T00:00:01Z", "event": "join"},
        {"party": 0, "time": "2026-10-23T00:00:02Z", "event": "keydown", "button": "5"},
        {"party": 1, "time": "2026-10-23T00:00:03Z", "event": "hold", "button": "5"},
    ]);
    let new = migrated(&old(
        json!([
            recording(),
            with(recording(), json!({"party_history": history}))
        ]),
        json!({}),
    ));
    assert_eq!(
        new["events"],
        json!([
            {"type": "join", "time": "2026-10-23T00:00:01Z", "sessions": 2, "party": 1},
            {"type": "keydown", "time": "2026-10-23T00:00:02Z", "sessions": 2, "party": 0,
             "button": "5"},
            {"type": "hold", "time": "2026-10-23T00:00:03Z", "sessions": 2, "party": 1},
        ]),
        "A.1: event renamed to type, sessions the dialog's Session Object, no dialog \
         member; button kept for key events only (4.3.8)"
    );
    assert_eq!(
        new["dialog"][1],
        recording(),
        "party_history is removed from the Dialog Object"
    );
}

/// A transfer dialog at index 3, after two recordings and one more.
fn transfer(more: Value) -> Value {
    let transfer = with(
        json!({"type": "transfer", "start": "2026-10-23T00:01:00Z", "transferor": 1,
               "transferee": 0, "original": 0}),
        more,
    );
    old(
        json!([recording(), recording(), recording(), transfer]),
        json!({}),
    )
}

#[test]
fn a_transfer_with_a_target_and_a_target_dialog_becomes_a_blind_transfer() {
    let new = migrated(&transfer(json!({"transfer_target": 2, "target_dialog": 2})));
    assert_eq!(
        new["events"],
        json!([{"type": "blind-transfer", "time": "2026-10-23T00:01:00Z", "sessions": 1,
                "party": 1, "transferee": 0, "transfer_target": 2, "target_session": 3}]),
        "A.1: transferor becomes party; original and target_dialog are each referenced \
         through the Session Object of the dialog"
    );
    assert_eq!(
        new["dialog"][3],
        json!({}),
        "A.1: replaced by an empty Dialog Object"
    );
    assert_eq!(
        new["sessions"][4],
        json!({"dialog": [], "parties": []}),
        "the Session Object of the transfer holds no dialog"
    );
    assert_eq!(
        new["dialog"].as_array().map(Vec::len),
        Some(4),
        "A.1: the indices of the other Dialog Objects do not change"
    );
}

#[test]
fn a_transfer_with_a_consultation_becomes_two_events() {
    let new = migrated(&transfer(
        json!({"transfer_target": 2, "target_dialog": 2, "consultation": 1}),
    ));
    let shared = json!({"time": "2026-10-23T00:01:00Z", "sessions": 1, "party": 1,
                        "transferee": 0, "transfer_target": 2, "consultation": 2});
    assert_eq!(
        new["events"],
        json!([
            with(shared.clone(), json!({"type": "consultation-start"})),
            with(
                shared,
                json!({"type": "consultative-transfer", "target_session": 3})
            ),
        ]),
        "A.1: one or two Event Objects; consultation is the Session Object of dialog 1"
    );
}

#[test]
fn a_transfer_without_a_target_dialog_becomes_a_transfer_abandoned() {
    let new = migrated(&transfer(json!({"transfer_target": 2, "consultation": 1})));
    assert_eq!(
        new["events"],
        json!([{"type": "transfer-abandoned", "time": "2026-10-23T00:01:00Z", "sessions": 1,
                "party": 1, "transferee": 0, "transfer_target": 2, "consultation": 2}]),
        "no target_dialog: the transfer did not complete"
    );
}

#[test]
fn the_originator_moves_to_the_session() {
    let new = migrated(&old(
        json!([with(recording(), json!({"originator": 1}))]),
        json!({}),
    ));
    assert_eq!(
        new["sessions"][1],
        json!({"dialog": [0], "parties": [0, 1], "originator": 1}),
        "A.1: originator was moved to the Session Object"
    );
    assert_eq!(
        new["dialog"][0],
        recording(),
        "and is gone from the Dialog Object"
    );
}

#[test]
fn a_text_keeps_its_sender_and_the_session_takes_every_party() {
    let new = migrated(&old(
        json!([
            text(json!([1, 0, 2])),
            with(text(json!([1, 0, 2])), json!({"originator": 2}))
        ]),
        json!({}),
    ));
    assert_eq!(
        new["dialog"][0]["parties"], 1,
        "A.1: the first party is the sender unless originator was set"
    );
    assert_eq!(
        new["sessions"][1]["parties"],
        json!([1, 0, 2]),
        "A.1: all of its parties, including the sender, in the Session Object"
    );
    assert_eq!(
        new["dialog"][1]["parties"], 2,
        "the originator is the sender"
    );
    assert_eq!(
        new["sessions"][2],
        json!({"dialog": [1], "parties": [1, 0, 2], "originator": 2}),
        "the Session Object of the second text"
    );
}

#[test]
fn an_incomplete_dialog_keeps_its_originator_or_its_first_party() {
    let incomplete = json!({"type": "incomplete", "start": "2026-10-23T00:00:00Z",
                            "parties": [[2], [0, 1]], "disposition": "no-answer"});
    let new = migrated(&old(
        json!([
            incomplete,
            with(incomplete.clone(), json!({"originator": 0}))
        ]),
        json!({}),
    ));
    assert_eq!(new["dialog"][0]["parties"], 2, "A.1: the first party");
    assert_eq!(
        new["dialog"][1]["parties"], 0,
        "A.1: reduced to the originator"
    );
    assert_eq!(
        new["sessions"][1]["parties"],
        json!([2, 0, 1]),
        "the remaining parties are in the Session Object"
    );
    assert_eq!(
        new["dialog"][0]["disposition"], "no-answer",
        "the other members stay"
    );
}

#[test]
fn redacted_and_amended_are_renamed() {
    let prior = json!({"uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc47"});
    let new = migrated(&old(json!([]), json!({"amended": prior})));
    assert_eq!(
        new["amended_from"], prior,
        "A.1: amended was renamed to amended_from"
    );
    assert_eq!(new.get("amended"), None, "the old name is gone");

    let prior = with(prior, json!({"type": "PII"}));
    let new = migrated(&old(json!([]), json!({"redacted": prior})));
    assert_eq!(
        new["redacted_from"], prior,
        "A.1: redacted was renamed to redacted_from"
    );
    assert_eq!(new.get("redacted"), None, "the old name is gone");
}

#[test]
fn a_recording_set_becomes_a_session_of_its_recordings() {
    let member = with(recording(), json!({"recording_set": 2}));
    let set = json!({"type": "recording-set", "start": "2026-10-23T00:00:00Z",
                     "parties": [0, 1], "recordings": [0, 1]});
    let new = migrated(&old(json!([member, member, set]), json!({})));
    assert_eq!(
        new["sessions"][3],
        json!({"dialog": [0, 1], "parties": [0, 1]}),
        "A.1: a Session Object which references the Dialog Objects listed in recordings"
    );
    assert_eq!(
        new["dialog"][2],
        json!({}),
        "A.1: replaced by an empty Dialog Object"
    );
    assert_eq!(
        new["dialog"][0],
        recording(),
        "A.1: recording_set is removed from the recordings that referenced it"
    );
}

#[test]
fn each_critical_name_is_listed_in_extensions() {
    let new = migrate_with(
        &old(
            json!([]),
            json!({"critical": ["b", "a"], "extensions": ["a"]}),
        ),
        &["a", "b"],
    )
    .expect("both extensions are supported");
    assert_eq!(
        new["extensions"],
        json!(["a", "b"]),
        "A.1 with 4.1.3: each name of critical is also in extensions"
    );
    assert_eq!(new["critical"], json!(["b", "a"]), "critical is unchanged");
}

#[test]
fn a_member_0_4_0_does_not_define_needs_a_listed_extension() {
    let places = [
        (old(json!([]), json!({"x_note": 1})), "x_note"),
        (
            old(json!([with(recording(), json!({"x_note": 1}))]), json!({})),
            "dialog[0].x_note",
        ),
        (
            old(
                json!([]),
                json!({"parties": [{"tel": "+1-555-0100", "x_note": 1}]}),
            ),
            "parties[0].x_note",
        ),
        (
            old(
                json!([recording()]),
                json!({"analysis": [{"type": "summary", "vendor": "example", "dialog": 0,
                                     "x_note": 1}]}),
            ),
            "analysis[0].x_note",
        ),
    ];
    for (vcon, at) in places {
        assert_eq!(
            migrate(&vcon),
            Err(MigrateError::UnlistedExtension { at: at.to_owned() }),
            "A.1: 0.5.0 must list every extension, and {at} does not name one"
        );
        let listed = with(vcon, json!({"extensions": ["x"]}));
        let new = migrated(&listed);
        assert_eq!(
            new["extensions"],
            json!(["x"]),
            "with an extension listed, {at} is taken as its member"
        );
    }
}

#[test]
fn a_migrated_vcon_keeps_every_other_member() {
    let vcon = old(
        json!([recording()]),
        json!({
            "subject": "a call",
            "updated_at": "2026-10-24T00:00:00Z",
            "attachments": [{"purpose": "note", "start": "2026-10-23T00:00:00Z", "party": 0, "dialog": 0,
                             "mediatype": "text/plain", "body": "x", "encoding": "none"}],
            "analysis": [{"type": "summary", "vendor": "example", "dialog": [0],
                          "attachment": 0, "body": "x", "encoding": "none"}],
        }),
    );
    let new = migrated(&vcon);
    for name in [
        "uuid",
        "created_at",
        "updated_at",
        "subject",
        "parties",
        "attachments",
        "analysis",
    ] {
        assert_eq!(new[name], vcon[name], "{name} is as it was");
    }
}

// ---- The examples of core-04. ----

const EXAMPLES: [(&str, &[u8]); 3] = [
    ("A.4", include_bytes!("fixtures/ietf/ab_call_ext_rec.vcon")),
    (
        "A.6",
        include_bytes!("fixtures/ietf/ab_call_ext_rec_redacted.vcon"),
    ),
    (
        "A.7",
        include_bytes!("fixtures/ietf/ab_call_ext_rec_amended.vcon"),
    ),
];

#[test]
fn each_unsigned_example_of_core_04_is_migrated() {
    for (appendix, body) in EXAMPLES {
        let from: Value = serde_json::from_slice(body).expect("the example is JSON");
        let bytes = to_0_5_0(body, &LIMITS, &BTreeSet::new())
            .unwrap_or_else(|e| panic!("core-04 {appendix} is migrated: {e}"));
        let found = inspect(&bytes, None, &LIMITS, &BTreeSet::new())
            .unwrap_or_else(|e| panic!("the reader takes migrated {appendix}: {e:?}"));
        assert_eq!(
            found.form,
            Form::Unsigned,
            "{appendix}: the result is unsigned"
        );
        assert_eq!(
            found.uuid.to_string(),
            from["uuid"],
            "{appendix}: the uuid is unchanged"
        );
        let new: Value = serde_json::from_slice(&bytes).expect("the result is JSON");
        assert_eq!(
            new["vcon"], "0.5.0",
            "{appendix}: no vcon member is read as 0.4.0"
        );
        let dialogs = from["dialog"].as_array().expect("dialog").len();
        assert_eq!(
            new["sessions"].as_array().map(Vec::len),
            Some(dialogs + 1),
            "{appendix}: a Session Object for all dialogs and one for each"
        );
        for name in ["parties", "analysis", "attachments"] {
            assert_eq!(new[name], from[name], "{appendix}: {name} is as it was");
        }
        for (i, dialog) in from["dialog"]
            .as_array()
            .expect("dialog")
            .iter()
            .enumerate()
        {
            // A.1: a text keeps its sender, the first of its parties.
            let mut expected = dialog.clone();
            if dialog["type"] == "text" {
                expected["parties"] = dialog["parties"][0].clone();
            }
            assert_eq!(
                new["dialog"][i], expected,
                "{appendix}: dialog {i} keeps every member but the receivers of a text"
            );
            assert_eq!(
                new["sessions"][i + 1]["parties"],
                dialog["parties"],
                "{appendix}: the Session Object of dialog {i} has all of its parties"
            );
        }
        for (old, new_name) in [("redacted", "redacted_from"), ("amended", "amended_from")] {
            assert_eq!(
                new.get(new_name),
                from.get(old),
                "{appendix}: {old} is {new_name}"
            );
        }
    }
}

#[test]
fn a_signed_or_an_encrypted_vcon_is_refused_by_its_form() {
    let bodies: [(Form, &[u8]); 2] = [
        (
            Form::Signed,
            include_bytes!("fixtures/ietf/ab_call_ext_rec_signed.vcon"),
        ),
        (
            Form::Encrypted,
            include_bytes!("fixtures/ietf/ab_call_ext_rec_encrypted.vcon"),
        ),
    ];
    for (form, body) in bodies {
        let refused = to_0_5_0(body, &LIMITS, &BTreeSet::new());
        assert_eq!(
            refused,
            Err(MigrateError::NotUnsigned(form)),
            "a {form} vCon's bytes cannot change"
        );
        let said = refused.expect_err("refused").to_string();
        assert!(
            said.contains(&format!("the {form} form")) && said.contains("bytes cannot change"),
            "the message names the form and why: {said}"
        );
    }
}

// ---- What is refused. ----

#[test]
fn a_transfer_without_a_member_its_event_must_have_is_refused_by_name() {
    for member in ["start", "transferor", "transferee", "original"] {
        let mut vcon = transfer(json!({"transfer_target": 2, "target_dialog": 2}));
        vcon["dialog"][3] = without(vcon["dialog"][3].clone(), member);
        let refused = migrate(&vcon);
        assert_eq!(
            refused,
            Err(MigrateError::TransferWithout { dialog: 3, member }),
            "0.4.0 lets a transfer leave out {member}; a transfer event of 0.5.0 cannot"
        );
        let said = refused.expect_err("refused").to_string();
        assert!(
            said.contains("dialog[3]") && said.contains(member),
            "the message names the dialog and the member: {said}"
        );
    }
}

#[test]
fn a_vcon_of_another_version_is_refused() {
    for version in [json!("0.5.0"), json!("0.3.0"), json!(4)] {
        let vcon = old(json!([]), json!({"vcon": version}));
        assert_eq!(
            migrate(&vcon),
            Err(MigrateError::Version(version.to_string())),
            "only 0.4.0 is migrated, not {version}"
        );
    }
    let again = migrated(&old(json!([recording()]), json!({})));
    assert_eq!(
        migrate(&again),
        Err(MigrateError::Version("\"0.5.0\"".to_owned())),
        "a migrated vCon is not migrated again"
    );
}

#[test]
fn a_name_only_0_5_0_defines_is_refused() {
    let attachment =
        json!({"purpose": "note", "start": "2026-10-23T00:00:00Z", "party": 0, "dialog": 0});
    let analysis = json!({"type": "summary", "vendor": "example"});
    let cases = [
        (old(json!([]), json!({"sessions": []})), "sessions"),
        (old(json!([]), json!({"events": []})), "events"),
        (
            old(json!([]), json!({"redacted_from": {}})),
            "redacted_from",
        ),
        (old(json!([]), json!({"amended_from": {}})), "amended_from"),
        (old(json!([]), json!({"group": []})), "group"),
        (
            old(
                json!([with(recording(), json!({"redacted_segments": []}))]),
                json!({}),
            ),
            "dialog[0].redacted_segments",
        ),
        (
            old(
                json!([recording()]),
                json!({"attachments": [with(attachment, json!({"session": 0}))]}),
            ),
            "attachments[0].session",
        ),
        (
            old(
                json!([]),
                json!({"analysis": [with(analysis.clone(), json!({"sessions": 0}))]}),
            ),
            "analysis[0].sessions",
        ),
        (
            old(
                json!([]),
                json!({"analysis": [with(analysis, json!({"analysis": 0}))]}),
            ),
            "analysis[0].analysis",
        ),
    ];
    for (vcon, at) in cases {
        let listed = with(vcon, json!({"extensions": ["x"]}));
        assert_eq!(
            migrate(&listed),
            Err(MigrateError::LaterName { at: at.to_owned() }),
            "{at} means something in 0.5.0 that a 0.4.0 vCon cannot mean"
        );
    }
}

#[test]
fn a_vcon_that_breaks_a_0_4_0_rule_the_migration_rests_on_is_refused() {
    let history = |entry: Value| {
        old(
            json!([with(recording(), json!({"party_history": [entry]}))]),
            json!({}),
        )
    };
    let attachment =
        json!({"purpose": "note", "start": "2026-10-23T00:00:00Z", "party": 0, "dialog": 0});
    let cases = [
        (
            old(json!([without(recording(), "type")]), json!({})),
            "dialog[0].type",
        ),
        (
            old(
                json!([with(recording(), json!({"type": "x-kind"}))]),
                json!({"extensions": ["x"]}),
            ),
            "dialog[0].type",
        ),
        (
            old(
                json!([with(recording(), json!({"parties": [0, 3]}))]),
                json!({}),
            ),
            "dialog[0].parties",
        ),
        (
            old(
                json!([with(recording(), json!({"parties": "0"}))]),
                json!({}),
            ),
            "dialog[0].parties",
        ),
        (
            old(
                json!([with(recording(), json!({"originator": 3}))]),
                json!({}),
            ),
            "dialog[0].originator",
        ),
        (
            old(
                json!([with(recording(), json!({"originator": -1}))]),
                json!({}),
            ),
            "dialog[0].originator",
        ),
        (
            old(
                json!([with(recording(), json!({"recordings": [1]}))]),
                json!({}),
            ),
            "dialog[0].recordings",
        ),
        (
            transfer(json!({"target_dialog": 4})),
            "dialog[3].target_dialog",
        ),
        (
            transfer(json!({"transfer_target": 3})),
            "dialog[3].transfer_target",
        ),
        (
            history(json!({"time": "2026-10-23T00:00:01Z", "event": "join"})),
            "dialog[0].party_history[0].party",
        ),
        (
            history(json!({"party": 0, "event": "join"})),
            "dialog[0].party_history[0].time",
        ),
        (
            history(json!({"party": 0, "time": "2026-10-23T00:00:01Z", "event": "wave"})),
            "dialog[0].party_history[0].event",
        ),
        (
            history(json!({"party": 0, "time": "2026-10-23T00:00:01Z", "event": "keyup"})),
            "dialog[0].party_history[0].button",
        ),
        (
            old(json!([{"type": "incomplete", "parties": [0]}]), json!({})),
            "dialog[0].disposition",
        ),
        (
            old(
                json!([{"type": "incomplete", "parties": [0], "disposition": "busy", "body": "x"}]),
                json!({}),
            ),
            "dialog[0].body",
        ),
        (old(json!({}), json!({})), "dialog"),
        (old(json!([1]), json!({})), "dialog"),
        (
            old(
                json!([recording()]),
                json!({"attachments": [without(attachment.clone(), "party")]}),
            ),
            "attachments[0].party",
        ),
        (
            old(
                json!([recording()]),
                json!({"attachments": [without(attachment.clone(), "dialog")]}),
            ),
            "attachments[0].dialog",
        ),
        (
            old(
                json!([recording()]),
                json!({"attachments": [with(attachment, json!({"dialog": 1}))]}),
            ),
            "attachments[0].dialog",
        ),
        (
            old(json!([]), json!({"analysis": [{"type": "summary"}]})),
            "analysis[0].vendor",
        ),
        (
            old(
                json!([]),
                json!({"analysis": [{"type": "summary", "vendor": "example", "dialog": [0]}]}),
            ),
            "analysis[0].dialog",
        ),
        (
            old(json!([]), json!({"redacted": {"uuid": ID}})),
            "redacted.type",
        ),
        (
            old(
                json!([]),
                json!({"amended": {"url": "https://example.com/v"}}),
            ),
            "amended.content_hash",
        ),
        (old(json!([]), json!({"amended": {}})), "amended.uuid"),
        (
            old(
                json!([]),
                json!({"amended": {"uuid": ID}, "redacted": {"uuid": ID, "type": "PII"}}),
            ),
            "redacted",
        ),
        (old(json!([]), json!({"extensions": "x"})), "extensions"),
        (old(json!([]), json!({"updated_at": 1})), "updated_at"),
    ];
    for (vcon, at) in cases {
        match migrate(&vcon) {
            Err(MigrateError::Invalid { at: found, rule }) => {
                assert_eq!(found, at, "the member that breaks the rule: {rule}");
                assert!(!rule.is_empty(), "{at}: the rule is said");
            }
            other => panic!("{at} breaks a 0.4.0 rule, so {vcon} is refused: {other:?}"),
        }
    }
}

#[test]
fn what_the_reader_refuses_is_refused_with_its_reason() {
    let no_uuid = without(old(json!([]), json!({})), "uuid");
    assert_eq!(
        migrate(&no_uuid),
        Err(MigrateError::Rejected(vcon::read::Rejection::MissingUuid)),
        "the reader's refusal of the body is given with its reason"
    );
    let critical = old(json!([]), json!({"critical": ["x"]}));
    assert_eq!(
        migrate(&critical),
        Err(MigrateError::Rejected(
            vcon::read::Rejection::UnsupportedCritical(vec!["x".to_owned()])
        )),
        "a critical extension this reader does not support"
    );
}

#[test]
fn a_gzipped_vcon_is_migrated_to_plain_json() {
    let vcon = old(json!([recording()]), json!({}));
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(vcon.to_string().as_bytes()).expect("compress");
    let body = gz.finish().expect("finish");
    let bytes = to_0_5_0(&body, &LIMITS, &BTreeSet::new()).expect("a gzipped vCon is read");
    let new: Value = serde_json::from_slice(&bytes).expect("the result is plain JSON");
    assert_eq!(
        new,
        migrated(&vcon),
        "the same result as from the plain body"
    );
}

#[test]
fn a_channel_with_no_party_is_kept() {
    let parties = json!([0, null, [1, 2]]);
    let vcon = old(
        json!([with(recording(), json!({"parties": parties.clone()}))]),
        json!({}),
    );
    assert_eq!(
        migrated(&vcon)["dialog"][0]["parties"],
        parties,
        "null is a channel nobody is known of"
    );
}

#[test]
fn an_index_past_its_array_is_refused_naming_the_array() {
    let analysis = |member: Value| {
        let summary = json!({"type": "summary", "vendor": "example"});
        old(json!([]), json!({"analysis": [with(summary, member)]}))
    };
    let originator = with(recording(), json!({"originator": 3}));
    for (vcon, into) in [
        (old(json!([originator]), json!({})), "into parties"),
        (analysis(json!({"attachment": 0})), "into attachments"),
        (analysis(json!({"dialog": 0})), "into dialog"),
    ] {
        match migrate(&vcon) {
            Err(MigrateError::Invalid { at, rule }) => {
                assert!(rule.ends_with(into), "{at} is an index {into}: {rule}");
            }
            other => panic!("an index {into} is refused: {other:?}"),
        }
    }
}
