// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
use std::collections::BTreeSet;

use serde_json::{Value, json};
use time::OffsetDateTime;
use time::macros::datetime;
use vcon::Form;
use vcon::read::Limits;

use super::{Edit, Erased, Refusal, Request, apply, erase_party, unescape};

/// The doc's example, before.
const DOC_BEFORE: &str = r#"{
  "vcon": "0.4.0",
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "created_at": "2022-06-21T13:53:00-04:00",
  "parties": [
    {"tel": "+15555550100", "name": "Alice"},
    {"tel": "+15555550101", "name": "Bob"}
  ],
  "dialog": [
    {"type": "text", "start": "2022-06-21T17:53:26.000+00:00", "parties": 0,
     "mediatype": "text/plain", "body": "Hello", "encoding": "none"},
    {"type": "recording", "start": "2022-06-21T17:53:30.000+00:00",
     "duration": 33.12, "parties": [0, 1], "mediatype": "audio/x-mp3",
     "url": "https://media.example.com/ab_call.mp3",
     "content_hash": "sha512-..."}
  ],
  "analysis": [],
  "attachments": []
}"#;

/// The doc's example, after.
const DOC_AFTER: &str = r#"{
  "vcon": "0.4.0",
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "created_at": "2022-06-21T13:53:00-04:00",
  "parties": [
    {},
    {"tel": "+15555550101", "name": "Bob"}
  ],
  "dialog": [
    {"type": "text", "start": "2022-06-21T17:53:26.000+00:00", "parties": 0,
     "mediatype": "text/plain"},
    {"type": "recording", "start": "2022-06-21T17:53:30.000+00:00",
     "duration": 33.12, "parties": [0, 1], "mediatype": "audio/x-mp3"}
  ],
  "analysis": [],
  "attachments": [],
  "redacted": {"type": "party-erasure"}
}"#;

/// The IETF draft's two-party example: pretty-printed, uuid last.
const IETF: &str = include_str!("../../../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon");
const IETF_AMENDED: &str =
    include_str!("../../../vcon/tests/fixtures/ietf/ab_call_ext_rec_amended.vcon");
const IETF_REDACTED: &str =
    include_str!("../../../vcon/tests/fixtures/ietf/ab_call_ext_rec_redacted.vcon");

/// Party 0 is the one erased in `RICH`; "ZZ0" marks what is hers, "ZZ1"
/// what is not. Parts, by index:
///
/// - dialog 0 is hers alone, 1 is shared with party 1 and has a `url`,
///   2 is party 1's alone, 3 is a transfer between parties 1 and 2;
/// - analysis 0 is of dialog 0, 1 of dialogs 0 and 2, 2 of dialog 2, 3 of
///   no dialog, 4 of the shared dialog 1;
/// - attachment 0 is party 0's, 1 is party 1's and of dialog 0, 2 is party
///   2's, 3 has neither party nor dialog, 4 is of dialog 0.
const RICH: &str = r#"{
  "vcon": "0.4.0",
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "created_at": "2022-06-21T13:53:00-04:00",
  "subject": "ZZ1-subject",
  "parties": [
    {"mailto": "ZZ0@example.com", "tel": "+15555550100", "x-ext": "ZZ0"},
    {"mailto": "ZZ1@example.com", "tel": "+15555550101"},
    {"mailto": "ZZ1b@example.com"}
  ],
  "dialog": [
    {"type": "text", "start": "2022-06-21T17:53:26.000+00:00", "parties": 0,
     "originator": 0, "mediatype": "text/plain", "body": "ZZ0-body",
     "encoding": "none", "session_id": {"local": "ZZ0", "remote": "ZZ0"},
     "x-ext": "ZZ0", "party_history": [{"party": 0, "time": "2022-06-21T17:53:26.000+00:00", "event": "join"}]},
    {"type": "recording", "start": "2022-06-21T17:53:30.000+00:00",
     "duration": 33.12, "parties": [0, 1], "mediatype": "audio/x-mp3",
     "url": "https://media.example.com/ZZ0.mp3", "content_hash": "sha512-ZZ0"},
    {"type": "text", "start": "2022-06-21T17:54:00.000+00:00", "parties": 1,
     "body": "ZZ1-body", "encoding": "none"},
    {"type": "transfer", "parties": [1, 2], "transferee": 1, "transferor": 2,
     "transfer_target": 2, "body": "ZZ1-transfer"}
  ],
  "analysis": [
    {"type": "summary", "dialog": 0, "vendor": "example", "body": "ZZ0-summary", "encoding": "none"},
    {"type": "summary", "dialog": [0, 2], "body": "ZZ0-mixed"},
    {"type": "summary", "dialog": 2, "body": "ZZ1-summary"},
    {"type": "summary", "body": "ZZ1-unattributed"},
    {"type": "summary", "dialog": [1], "schema": "s", "body": "ZZ0-shared-dialog"}
  ],
  "attachments": [
    {"purpose": "note", "party": 0, "body": "ZZ0-note", "encoding": "none"},
    {"purpose": "note", "party": 1, "dialog": 0, "body": "ZZ0-or-ZZ1"},
    {"purpose": "note", "party": 2, "body": "ZZ1-note"},
    {"purpose": "note", "body": "ZZ1-unattributed"},
    {"purpose": "note", "dialog": 0, "mediatype": "text/plain", "body": "ZZ0-dialog-note"}
  ]
}"#;

fn ask(party: usize, shared: bool) -> Request {
    Request {
        party,
        shared,
        ..Request::default()
    }
}

/// The time of every rewrite here but those that set their own.
const NOW: OffsetDateTime = datetime!(2026-10-24 09:30:15.25 UTC);

fn run(body: &str, party: usize, shared: bool) -> Result<Erased, Refusal> {
    erase_party(body.as_bytes(), ask(party, shared), NOW)
}

fn done(body: &str, party: usize, shared: bool) -> Erased {
    run(body, party, shared).expect("the erasure is allowed")
}

fn text(erased: &Erased) -> &str {
    std::str::from_utf8(&erased.body).expect("the output is UTF-8")
}

fn json_of(body: &[u8]) -> Value {
    serde_json::from_slice(body).expect("the output is JSON")
}

/// A vCon whose parties are two named ones and whose one dialog is `dialog`.
fn with_dialog(dialog: &str) -> String {
    format!(r#"{{"parties":[{{"name":"A"}},{{"name":"B"}}],"dialog":[{dialog}]}}"#)
}

/// What `with_dialog` becomes when party 0 is erased and the dialog becomes
/// `dialog`.
fn with_dialog_erased(dialog: &str) -> String {
    format!(
        r#"{{"parties":[{{}},{{"name":"B"}}],"dialog":[{dialog}],"redacted":{{"type":"party-erasure"}}}}"#
    )
}

fn inspected(body: &[u8]) -> Form {
    // The IETF example of core-04 has no `vcon` member.
    let unversioned = vcon::rules::Allow::default().with_unversioned(true);
    vcon::read::inspect_allowing(
        body,
        None,
        &Limits::new(1 << 24),
        &BTreeSet::new(),
        unversioned,
    )
    .expect("vcon reads the output")
    .form
}

// The doc's example

#[test]
fn the_docs_example_is_written_byte_for_byte() {
    let erased = done(DOC_BEFORE, 0, true);
    assert_eq!(text(&erased), DOC_AFTER, "the page's after");
    assert_eq!(erased.dialog, [0, 1], "both dialogs lose content");
    assert_eq!(erased.external, [1], "the recording had a url");
    assert!(erased.changed, "bytes changed");
}

#[test]
fn the_docs_example_is_refused_without_the_shared_choice() {
    assert_eq!(
        run(DOC_BEFORE, 0, false),
        Err(Refusal::Shared {
            dialog: vec![1],
            sessions: vec![],
            events: vec![],
            analysis: vec![],
            attachments: vec![]
        }),
        "the recording is shared with Bob"
    );
}

// Each row of the table

#[test]
fn the_party_becomes_an_empty_object_and_no_index_moves() {
    let erased = done(RICH, 1, true);
    let out = json_of(&erased.body);
    let parties = out["parties"].as_array().expect("parties stays an array");
    assert_eq!(parties.len(), 3, "no party is removed");
    assert_eq!(parties[0]["tel"], "+15555550100", "party 0 is not touched");
    assert_eq!(parties[1], json!({}), "party 1 is erased in place");
    assert_eq!(parties[2]["mailto"], "ZZ1b@example.com", "party 2 stays");
    assert!(
        text(&erased).contains("{}"),
        "the placeholder is literally an empty object"
    );
}

#[test]
fn a_dialog_alone_with_the_party_keeps_only_the_allow_list() {
    let kept = [
        r#""type":"recording""#,
        r#""start":"2022-06-21T17:53:26.000+00:00""#,
        r#""duration":1.5"#,
        r#""parties":[0]"#,
        r#""originator":0"#,
        r#""mediatype":"audio/x-mp3""#,
        r#""disposition":"no-answer""#,
        r#""recordings":[1]"#,
        r#""recording_set":[1]"#,
        r#""original":1"#,
        r#""consultation":1"#,
        r#""target_dialog":1"#,
        r#""transferee":0"#,
        r#""transferor":0"#,
        r#""transfer_target":0"#,
        r#""voice_signal":{"snr":1}"#,
    ];
    let lost = [
        r#""body":"ZZ""#,
        r#""encoding":"none""#,
        r#""url":"https://example.com/a""#,
        r#""content_hash":"sha512-x""#,
        r#""filename":"a.mp3""#,
        r#""session_id":{"local":"a","remote":"b"}"#,
        r#""party_history":[{"party":0,"time":"t","event":"join"}]"#,
        r#""x-extension":"ZZ""#,
        r#""meta":null"#,
    ];
    // Lost members sit between kept ones, before the first and after the last.
    let mut members = vec![lost[0]];
    for (n, keep) in kept.iter().enumerate() {
        members.push(keep);
        members.extend(lost.get(n + 1));
    }
    let input = with_dialog(&format!("{{{}}}", members.join(",")));
    let erased = done(&input, 0, true);
    assert_eq!(erased.dialog, [0], "the dialog is erased");
    assert_eq!(
        text(&erased),
        with_dialog_erased(&format!("{{{}}}", kept.join(","))),
        "exactly the allow-list is kept, in order"
    );
}

#[test]
fn a_dialog_that_names_the_party_through_any_member_is_erased() {
    let names = [
        r#""parties":0"#,
        r#""parties":[0]"#,
        r#""parties":[[0,1]]"#,
        r#""parties":[null,0]"#,
        r#""parties":[null,[0]]"#,
        r#""originator":0"#,
        r#""transferee":0"#,
        r#""transferor":0"#,
        r#""transfer_target":0"#,
        r#""party_history":[{"party":0,"time":"t","event":"join"}]"#,
    ];
    for name in names {
        let input = with_dialog(&format!(r#"{{"type":"text","body":"x",{name}}}"#));
        let erased = done(&input, 0, true);
        assert_eq!(erased.dialog, [0], "{name} names party 0");
    }
}

#[test]
fn a_dialog_that_does_not_name_the_party_is_not_touched() {
    let dialog = r#"{"type":"text","body":"x","parties":[null,1],"originator":1,"party_history":[{"party":1,"time":"t","event":"join"}]}"#;
    let input = with_dialog(dialog);
    let erased = done(&input, 0, true);
    assert!(erased.dialog.is_empty(), "no dialog is erased");
    assert_eq!(
        text(&erased),
        with_dialog_erased(dialog),
        "only the party changes, and the redaction is noted"
    );
}

#[test]
fn an_unattributed_dialog_is_not_touched() {
    let dialog = r#"{"type":"text","body":"x"}"#;
    let erased = done(&with_dialog(dialog), 0, true);
    assert!(
        erased.dialog.is_empty(),
        "a dialog that names nobody is nobody's"
    );
    assert!(text(&erased).contains(dialog), "its bytes are kept");
}

#[test]
fn a_shared_dialog_is_refused_and_erased_when_the_request_allows() {
    let shared = r#"{"type":"recording","parties":[0,1],"body":"x"}"#;
    let input = with_dialog(shared);
    assert_eq!(
        run(&input, 0, false),
        Err(Refusal::Shared {
            dialog: vec![0],
            sessions: vec![],
            events: vec![],
            analysis: vec![],
            attachments: vec![]
        }),
        "shared and not allowed"
    );
    let erased = done(&input, 0, true);
    assert_eq!(erased.dialog, [0], "shared and allowed");
    assert_eq!(
        text(&erased),
        with_dialog_erased(r#"{"type":"recording","parties":[0,1]}"#),
        "the other party's content is lost with it"
    );
}

#[test]
fn a_dialog_that_names_a_party_the_vcon_lacks_is_shared() {
    let input = with_dialog(r#"{"type":"text","parties":[0,9],"body":"x"}"#);
    assert!(
        matches!(run(&input, 0, false), Err(Refusal::Shared { .. })),
        "party 9 is another party, existing or not"
    );
}

#[test]
fn a_shared_dialog_with_nothing_to_erase_is_not_a_refusal() {
    let input = with_dialog(r#"{"type":"recording","parties":[0,1],"mediatype":"audio/x-mp3"}"#);
    let erased = done(&input, 0, false);
    assert!(erased.dialog.is_empty(), "it holds no content to lose");
    assert!(erased.changed, "the party is still erased");
}

#[test]
fn an_analysis_of_only_erased_dialogs_keeps_the_allow_list() {
    let analysis = r#"{"type":"summary","dialog":[0],"attachment":0,"vendor":"v","product":"p","schema":"s","mediatype":"text/plain","body":"ZZ","encoding":"none","extra":1}"#;
    let input = format!(
        r#"{{"parties":[{{}},{{}}],"dialog":[{{"parties":0,"body":"x"}}],"analysis":[{analysis}]}}"#
    );
    let erased = done(&input, 0, false);
    assert_eq!(erased.analysis, [0], "the analysis is erased");
    assert_eq!(
        text(&erased),
        r#"{"parties":[{},{}],"dialog":[{"parties":0}],"analysis":[{"type":"summary","dialog":[0],"attachment":0,"vendor":"v","product":"p","schema":"s","mediatype":"text/plain"}],"redacted":{"type":"party-erasure"}}"#,
        "exactly the allow-list is kept"
    );
}

#[test]
fn an_analysis_of_an_erased_dialog_and_another_is_shared() {
    let output = done(RICH, 0, true);
    assert_eq!(
        output.analysis,
        [0, 1, 4],
        "the mixed analysis is erased when allowed"
    );
    assert_eq!(
        run(RICH, 0, false),
        Err(Refusal::Shared {
            dialog: vec![1],
            sessions: vec![],
            events: vec![],
            analysis: vec![1],
            attachments: vec![1]
        }),
        "the mixed analysis, and the shared dialog and attachment, are listed"
    );
}

#[test]
fn an_analysis_with_no_dialog_is_listed_and_left_alone() {
    let erased = done(RICH, 0, true);
    assert_eq!(
        erased.not_attributed_analysis,
        [3],
        "analysis 3 has no dialog"
    );
    assert!(
        text(&erased).contains("ZZ1-unattributed"),
        "its content stays"
    );
    let empty_refs = r#"{"parties":[{}],"analysis":[{"type":"t","dialog":[],"body":"x"},{"type":"t","dialog":null,"body":"x"},{"type":"t","dialog":"zero","body":"x"}]}"#;
    let erased = done(empty_refs, 0, true);
    assert_eq!(
        erased.not_attributed_analysis,
        [0, 1, 2],
        "a dialog that names no dialog attributes nothing"
    );
    assert!(!erased.changed, "nothing was erased, so nothing changes");
}

#[test]
fn an_attachment_is_erased_by_party_or_by_dialog() {
    let erased = done(RICH, 0, true);
    assert_eq!(
        erased.attachments,
        [0, 1, 4],
        "party 0's, shared, and of dialog 0"
    );
    assert_eq!(
        erased.not_attributed_attachments,
        [3],
        "attachment 3 names nobody"
    );
    let out = json_of(&erased.body);
    assert_eq!(
        out["attachments"],
        json!([
            {"purpose": "note", "party": 0},
            {"purpose": "note", "party": 1, "dialog": 0},
            {"purpose": "note", "party": 2, "body": "ZZ1-note"},
            {"purpose": "note", "body": "ZZ1-unattributed"},
            {"purpose": "note", "dialog": 0, "mediatype": "text/plain"}
        ]),
        "each attachment keeps its allow-list, and party 2's and the unattributed one stay whole"
    );
}

#[test]
fn an_attachment_of_another_party_and_a_dialog_not_erased_is_not_touched() {
    let input = r#"{"parties":[{},{}],"dialog":[{"parties":1,"body":"x"}],"attachments":[{"purpose":"p","party":1,"dialog":0,"body":"x"}]}"#;
    let erased = done(input, 0, false);
    assert!(
        erased.attachments.is_empty(),
        "it is party 1's, on party 1's dialog"
    );
}

#[test]
fn the_other_top_level_members_are_not_touched() {
    let erased = done(RICH, 0, true);
    let out = json_of(&erased.body);
    let input = json_of(RICH.as_bytes());
    for member in ["uuid", "created_at", "subject"] {
        assert_eq!(out[member], input[member], "{member} stays");
    }
    assert_eq!(out["parties"][1], input["parties"][1], "party 1 stays");
    assert_eq!(out["dialog"][2], input["dialog"][2], "dialog 2 stays");
    assert_eq!(out["dialog"][3], input["dialog"][3], "dialog 3 stays");
    assert_eq!(out["analysis"][2], input["analysis"][2], "analysis 2 stays");
}

#[test]
fn the_erased_dialogs_that_had_a_url_are_listed() {
    let input = with_dialog(
        r#"{"type":"recording","parties":0,"url":"https://example.com/a.mp3"},{"type":"text","parties":0,"body":"x"}"#,
    );
    let erased = done(&input, 0, false);
    assert_eq!(erased.dialog, [0, 1], "both lose content");
    assert_eq!(erased.external, [0], "only the first had a file outside");
}

#[test]
fn an_erased_dialog_loses_url_and_content_hash() {
    let erased = done(DOC_BEFORE, 0, true);
    assert!(
        !text(&erased).contains("url") && !text(&erased).contains("content_hash"),
        "neither is on the allow-list"
    );
}

#[test]
fn a_redacted_member_is_added_last_when_there_is_none() {
    let erased = done(RICH, 0, true);
    let out = json_of(&erased.body);
    assert_eq!(
        out["redacted"],
        json!({"type": "party-erasure"}),
        "the placeholder says what happened"
    );
    assert!(
        text(&erased).ends_with("\"redacted\": {\"type\": \"party-erasure\"}\n}"),
        "as the last member, in the body's own layout"
    );
}

#[test]
fn an_existing_redacted_member_is_kept_as_it_is() {
    let erased = done(IETF_REDACTED, 1, true);
    let redacted = r#""redacted": {
    "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
    "type": "PII Redaction"
  }"#;
    assert!(erased.changed, "party 1 is erased");
    assert!(
        text(&erased).contains(redacted),
        "the redacted member's bytes are the input's"
    );
    assert_eq!(
        text(&erased).matches("\"redacted\":").count(),
        1,
        "no second redacted member"
    );
}

#[test]
fn a_rewrite_that_erases_nothing_changes_nothing() {
    let input = r#"{ "parties" : [ { } , {"name":"B"} ] , "dialog":[{"parties":1,"body":"x"}] }"#;
    let erased = done(input, 0, false);
    assert!(!erased.changed, "party 0 is already empty");
    assert_eq!(text(&erased), input, "the body is the input");
}

// Refusals

#[test]
fn a_body_that_is_not_one_object_is_refused() {
    let cases: [&[u8]; 14] = [
        b"",
        b"   ",
        b"[]",
        b"\"x\"",
        b"null",
        b"{",
        b"{} {}",
        b"{}x",
        b"{\"parties\":[{}],}",
        b"{\"parties\":[{}]",
        b"{'parties':[{}]}",
        b"{\"parties\":[01]}",
        b"{\"parties\":[\"a\nb\"]}",
        &[0xff, 0xfe, b'{', b'}'],
    ];
    for case in cases {
        assert_eq!(
            erase_party(case, ask(0, true), NOW),
            Err(Refusal::NotAnObject),
            "{case:?}"
        );
    }
}

#[test]
fn a_bad_escape_or_literal_is_refused() {
    for case in [
        r#"{"parties":[{}],"a":"\x"}"#,
        r#"{"parties":[{}],"a":"\u12G4"}"#,
        r#"{"parties":[{}],"a":"\u12"}"#,
        r#"{"parties":[{}],"a":tru}"#,
        r#"{"parties":[{}],"a":-}"#,
        r#"{"parties":[{}],"a":1.}"#,
        r#"{"parties":[{}],"a":1e}"#,
    ] {
        assert_eq!(run(case, 0, true), Err(Refusal::NotAnObject), "{case}");
    }
}

#[test]
fn a_literal_or_a_number_with_an_exponent_is_read() {
    for value in [
        "true", "false", "null", "0", "-0.5", "1e5", "1E+5", "1e-5", "12.5e-07",
    ] {
        let body = format!(r#"{{"parties":[{{"name":"A"}}],"x":{value}}}"#);
        assert_eq!(
            run(&body, 0, true).map(|erased| text(&erased).to_owned()),
            Ok(format!(
                r#"{{"parties":[{{}}],"x":{value},"redacted":{{"type":"party-erasure"}}}}"#
            )),
            "a vCon that holds {value} can be erased, and keeps it"
        );
    }
    for value in ["1e+-5", "1e--5", "fals"] {
        let body = format!(r#"{{"parties":[{{"name":"A"}}],"x":{value}}}"#);
        assert_eq!(
            run(&body, 0, true),
            Err(Refusal::NotAnObject),
            "{value} is not JSON"
        );
    }
}

#[test]
fn edits_that_overlap_or_run_backwards_are_refused() {
    let body = b"abcdef";
    let apart = &mut [Edit::delete(3, 5), Edit::delete(0, 1)];
    assert_eq!(
        apply(body, apart),
        Ok(b"bcf".to_vec()),
        "two edits apart, in any order"
    );
    for (what, mut edits) in [
        ("overlapping", [Edit::delete(0, 4), Edit::delete(2, 5)]),
        ("backwards", [Edit::delete(0, 1), Edit::delete(4, 3)]),
    ] {
        assert_eq!(
            apply(body, &mut edits),
            Err(Refusal::NotAnObject),
            "{what}: refused, and nothing is written"
        );
    }
}

#[test]
fn a_repeated_member_name_is_refused_where_it_matters() {
    let cases = [
        r#"{"parties":[{}],"parties":[{}]}"#,
        r#"{"parties":[{}],"dialog":[],"dialog":[]}"#,
        r#"{"parties":[{}],"par\u0074ies":[{}]}"#,
        r#"{"parties":[{}],"dialog":[{"parties":0,"parties":1}]}"#,
        r#"{"parties":[{}],"analysis":[{"dialog":0,"dialog":1}]}"#,
        r#"{"parties":[{}],"attachments":[{"party":0,"party":1}]}"#,
        r#"{"parties":[{}],"redacted":{},"redacted":{}}"#,
    ];
    for case in cases {
        assert_eq!(run(case, 0, true), Err(Refusal::NotAnObject), "{case}");
    }
}

#[test]
fn a_repeated_member_name_inside_a_value_the_rewrite_does_not_read_is_accepted() {
    let input = r#"{"parties":[{"name":"A","name":"B"}],"x":{"a":1,"a":2}}"#;
    assert!(
        run(input, 0, true).is_ok(),
        "only objects that decide are checked"
    );
}

#[test]
fn an_amended_vcon_is_refused() {
    assert_eq!(run(IETF_AMENDED, 0, true), Err(Refusal::Amended), "core-04");
    assert_eq!(
        run(r#"{"amended":null,"parties":[{}]}"#, 0, true),
        Err(Refusal::Amended),
        "any amended member"
    );
}

#[test]
fn amended_is_refused_before_the_party_is_looked_for() {
    assert_eq!(
        run(r#"{"amended":{"uuid":"x"},"parties":[]}"#, 5, true),
        Err(Refusal::Amended),
        "amended first"
    );
    assert_eq!(
        run(r#"{"amended":{"uuid":"x"}}"#, 0, true),
        Err(Refusal::Amended),
        "amended with no parties"
    );
}

#[test]
fn a_missing_party_is_not_found() {
    let cases = [
        r#"{"dialog":[]}"#,
        r#"{"parties":null}"#,
        r#"{"parties":{"0":{}}}"#,
        r#"{"parties":"x"}"#,
        r#"{"parties":[]}"#,
        r#"{"parties":[{}]}"#,
    ];
    for case in cases {
        assert_eq!(run(case, 1, true), Err(Refusal::PartyNotFound), "{case}");
    }
    assert_eq!(
        run(r#"{"parties":[{}]}"#, usize::MAX, true),
        Err(Refusal::PartyNotFound),
        "the largest index"
    );
}

#[test]
fn a_signed_or_encrypted_form_has_no_party() {
    for form in ["signed", "encrypted"] {
        let path = match form {
            "signed" => {
                include_str!("../../../vcon/tests/fixtures/ietf/ab_call_ext_rec_signed.vcon")
            }
            _ => include_str!("../../../vcon/tests/fixtures/ietf/ab_call_ext_rec_encrypted.vcon"),
        };
        assert_eq!(
            run(path, 0, true),
            Err(Refusal::PartyNotFound),
            "the {form} form is an object with no parties"
        );
    }
}

// The properties

#[test]
fn the_shared_refusal_lists_every_shared_part() {
    let input = r#"{"parties":[{},{}],"dialog":[{"parties":[0,1],"body":"x"},{"parties":0,"body":"x"},{"parties":[1,0],"body":"x"}],"analysis":[{"dialog":[1,2],"body":"x"},{"dialog":1,"body":"x"}],"attachments":[{"party":1,"dialog":1,"body":"x"},{"party":0,"body":"x"},{"dialog":[1,5],"body":"x"}]}"#;
    assert_eq!(
        run(input, 0, false),
        Err(Refusal::Shared {
            dialog: vec![0, 2],
            sessions: vec![],
            events: vec![],
            analysis: vec![],
            attachments: vec![0, 2]
        }),
        "dialogs 0 and 2 name party 1, attachment 0 is party 1's on dialog 1, attachment 2 names dialog 5 too"
    );
}

#[test]
fn the_rewrite_changes_only_the_erased_bytes() {
    let redacted = ",\n  \"redacted\": {\"type\": \"party-erasure\"}";
    for party in 0..3 {
        let erased = done(RICH, party, true);
        let output = text(&erased);
        assert!(
            output.contains(redacted),
            "the new member, in the body's layout"
        );
        let without = output.replacen(redacted, "", 1).replacen("{}", "", 1);
        assert!(
            is_subsequence(&without, RICH),
            "party {party}: every other output byte is an input byte, in order"
        );
    }
}

/// Whether the bytes of `part` occur in `whole`, in order.
fn is_subsequence(part: &str, whole: &str) -> bool {
    let mut rest = whole.bytes();
    part.bytes().all(|b| rest.any(|w| w == b))
}

#[test]
fn what_is_kept_is_kept_as_written() {
    let input = r#"{"parties":[{"n":1},{"n":2}],"dialog":[{"type":"text","duration":1.50e0,"parties":0,"start":"t" , "body":"x"}]}"#;
    let erased = done(input, 0, true);
    assert!(
        text(&erased).contains(r#""duration":1.50e0,"parties":0,"start":"t""#),
        "the text of a number and the spacing of a kept member are the input's"
    );
    assert!(
        text(&erased).contains(r#""t" }"#) || text(&erased).contains(r#""t"}"#),
        "the object still closes"
    );
}

#[test]
fn every_index_still_resolves() {
    for party in 0..3 {
        let erased = done(RICH, party, true);
        let before = json_of(RICH.as_bytes());
        let after = json_of(&erased.body);
        for section in ["parties", "dialog", "analysis", "attachments"] {
            assert_eq!(
                after[section].as_array().map(Vec::len),
                before[section].as_array().map(Vec::len),
                "{section} keeps its length, so no index moves"
            );
        }
        for (n, dialog) in after["dialog"]
            .as_array()
            .expect("dialogs")
            .iter()
            .enumerate()
        {
            assert_eq!(
                dialog["type"], before["dialog"][n]["type"],
                "dialog {n} keeps its type"
            );
        }
    }
}

#[test]
fn nothing_of_the_party_survives_and_nothing_of_the_others_is_lost() {
    let erased = done(RICH, 0, true);
    let output = text(&erased);
    assert!(
        !output.contains("ZZ0"),
        "no member of party 0's data survives"
    );
    for kept in [
        "ZZ1-subject",
        "ZZ1-body",
        "ZZ1-transfer",
        "ZZ1-summary",
        "ZZ1-unattributed",
        "ZZ1-note",
        "ZZ1@example.com",
        "ZZ1b@example.com",
    ] {
        assert!(output.contains(kept), "{kept} is not the party's");
    }
}

#[test]
fn the_output_is_read_by_vcon_and_has_the_shape_of_the_table() {
    let erased = done(RICH, 0, true);
    // RICH has every member an erasure touches, and so some that the
    // draft does not let stand together: it is read as a stored vCon is,
    // which is not judged again.
    assert!(
        vcon::read::fields(&erased.body, &Limits::new(1 << 24))
            .expect("vcon reads the output")
            .is_some(),
        "an unsigned vCon"
    );
    let out = json_of(&erased.body);
    assert_eq!(out["parties"][0], json!({}), "the placeholder");
    assert_eq!(
        out["dialog"][0],
        json!({"type": "text", "start": "2022-06-21T17:53:26.000+00:00", "parties": 0,
               "originator": 0, "mediatype": "text/plain"}),
        "an erased dialog"
    );
    assert_eq!(
        out["dialog"][1],
        json!({"type": "recording", "start": "2022-06-21T17:53:30.000+00:00",
               "duration": 33.12, "parties": [0, 1], "mediatype": "audio/x-mp3"}),
        "an erased shared dialog"
    );
    assert_eq!(
        out["analysis"][0],
        json!({"type": "summary", "dialog": 0, "vendor": "example"}),
        "an erased analysis"
    );
    assert_eq!(
        out["analysis"][4],
        json!({"type": "summary", "dialog": [1], "schema": "s"}),
        "an analysis of a shared dialog"
    );
}

#[test]
fn the_ietf_example_is_erased_in_its_own_layout() {
    let erased = done(IETF, 0, true);
    assert_eq!(inspected(&erased.body), Form::Unsigned, "an unsigned vCon");
    let tail = &IETF[IETF.rfind('}').expect("closing brace") + 1..];
    let expected = r#"{
  "created_at": "2022-06-21T13:53:00-04:00",
  "parties": [
    {},
    {
      "tel": "{BOB_TEL}",
      "name": "Bob"
    }
  ],
  "dialog": [
    {
      "type": "recording",
      "start": "2022-06-21T17:53:26.000+00:00",
      "duration": 33.12,
      "parties": [
        0,
        1
      ],
      "mediatype": "audio/x-mp3"
    }
  ],
  "analysis": [],
  "attachments": [],
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "redacted": {"type": "party-erasure"}
}"#;
    // Bob's number is the draft's own, read from the example.
    let bob_tel = IETF
        .split("\"tel\": \"")
        .nth(2)
        .and_then(|rest| rest.split('"').next())
        .expect("the second party's tel");
    let expected = expected.replace("{BOB_TEL}", bob_tel);
    assert_eq!(
        text(&erased),
        format!("{expected}{tail}"),
        "the draft's example"
    );
}

#[test]
fn erasing_twice_changes_nothing_the_second_time() {
    for (body, party, shared) in [
        (RICH, 0, true),
        (RICH, 1, true),
        (RICH, 2, true),
        (RICH, 0, false),
        (DOC_BEFORE, 0, true),
        (IETF, 1, true),
        (IETF_REDACTED, 0, true),
    ] {
        let Ok(first) = run(body, party, shared) else {
            continue;
        };
        let again = done(text(&first), party, shared);
        assert!(
            !again.changed,
            "party {party}, shared {shared}: nothing left to do"
        );
        assert_eq!(again.body, first.body, "the body is the same bytes");
        assert!(
            again.dialog.is_empty() && again.analysis.is_empty() && again.attachments.is_empty(),
            "nothing is reported erased again"
        );
        assert!(again.external.is_empty(), "no file is reported again");
        assert_eq!(
            again.not_attributed_analysis, first.not_attributed_analysis,
            "the unattributed ones are still unattributed"
        );
    }
}

#[test]
fn an_erasure_that_was_shared_is_done_when_asked_again_without_the_choice() {
    let first = done(RICH, 0, true);
    let again = done(text(&first), 0, false);
    assert!(!again.changed, "the shared parts hold nothing more to lose");
    assert_eq!(again.body, first.body, "the same bytes");
}

#[test]
fn a_party_already_empty_still_has_its_parts_erased() {
    let input = r#"{"parties":[{}],"dialog":[{"parties":0,"body":"x"}]}"#;
    let erased = done(input, 0, false);
    assert_eq!(erased.dialog, [0], "the dialog still holds content");
    assert_eq!(
        text(&erased),
        r#"{"parties":[{}],"dialog":[{"parties":0}],"redacted":{"type":"party-erasure"}}"#,
        "the party is left as it was"
    );
}

// Layout

#[test]
fn members_are_removed_from_the_first_the_last_and_the_middle() {
    let cases = [
        (r#"{"body":"x","parties":0}"#, r#"{"parties":0}"#, "first"),
        (r#"{"parties":0,"body":"x"}"#, r#"{"parties":0}"#, "last"),
        (
            r#"{"type":"t","body":"x","parties":0}"#,
            r#"{"type":"t","parties":0}"#,
            "middle",
        ),
        (
            r#"{"a":1,"type":"t","b":2,"c":3,"parties":0,"d":4,"e":5}"#,
            r#"{"type":"t","parties":0}"#,
            "several runs",
        ),
        (
            r#"{ "body" : "x" , "parties" : 0 , "u" : 1 }"#,
            r#"{ "parties" : 0 }"#,
            "spaced",
        ),
        (
            "{\n  \"a\": 1,\n  \"parties\": 0,\n  \"b\": [\n    1\n  ]\n}",
            "{\n  \"parties\": 0\n}",
            "formatted",
        ),
        (
            "{\"parties\":0,\t\"b\":2\r\n}",
            "{\"parties\":0\r\n}",
            "tab and carriage return",
        ),
    ];
    for (dialog, kept, which) in cases {
        let erased = done(&with_dialog(dialog), 0, true);
        assert_eq!(
            text(&erased),
            with_dialog_erased(kept),
            "{which} member removed"
        );
    }
}

#[test]
fn an_object_that_loses_every_member_becomes_an_empty_object() {
    let input =
        with_dialog(r#"{ "party_history": [ {"party": 0, "time": "t", "event": "join"} ] }"#);
    let erased = done(&input, 0, true);
    assert_eq!(erased.dialog, [0], "named by its history alone");
    assert_eq!(text(&erased), with_dialog_erased("{}"), "{{}} in its place");
}

#[test]
fn a_member_added_after_a_single_member_object_follows_its_layout() {
    let erased = done(r#"{"parties":[{"a":1}]}"#, 0, true);
    assert_eq!(
        text(&erased),
        r#"{"parties":[{}],"redacted":{"type":"party-erasure"}}"#,
        "a compact body stays compact"
    );
    let erased = done("{\n  \"parties\": [{\"a\":1}]\n}", 0, true);
    assert_eq!(
        text(&erased),
        "{\n  \"parties\": [{}],\n  \"redacted\": {\"type\": \"party-erasure\"}\n}",
        "a formatted body stays formatted"
    );
}

#[test]
fn a_party_in_an_array_with_newlines_is_replaced_in_place() {
    let input = "{\"parties\":[\n  {\n    \"name\": \"A\"\n  },\n  {\"name\":\"B\"}\n]}";
    let erased = done(input, 0, true);
    assert_eq!(
        text(&erased),
        "{\"parties\":[\n  {},\n  {\"name\":\"B\"}\n],\"redacted\":{\"type\":\"party-erasure\"}}",
        "only the object's bytes change"
    );
}

#[test]
fn a_party_that_is_not_an_object_is_still_replaced() {
    let erased = done(r#"{"parties":["A",null]}"#, 0, true);
    assert_eq!(
        text(&erased),
        r#"{"parties":[{},null],"redacted":{"type":"party-erasure"}}"#,
        "a string in the array is not kept either"
    );
}

// Escapes

#[test]
fn strings_with_escapes_and_brackets_scan_correctly() {
    let dialog = r#"{"type":"text","body":"say \"}\" and \\","parties":0,"note":"a\\","x":"]},{\"parties\":1}"}"#;
    let erased = done(&with_dialog(dialog), 0, true);
    assert_eq!(
        text(&erased),
        with_dialog_erased(r#"{"type":"text","parties":0}"#),
        "a quote, a backslash and brackets inside strings change nothing"
    );
}

#[test]
fn member_names_are_read_with_their_escapes_resolved() {
    // "par\u0074ies" is "parties", "\u0062ody" is "body", "t\u0079pe" is "type".
    let dialog = r#"{"t\u0079pe":"text","\u0062ody":"x","par\u0074ies":0}"#;
    let erased = done(&with_dialog(dialog), 0, true);
    assert_eq!(erased.dialog, [0], "the escaped name still names the party");
    assert_eq!(
        text(&erased),
        with_dialog_erased(r#"{"t\u0079pe":"text","par\u0074ies":0}"#),
        "an escaped allow-listed name is kept, an escaped other one is not"
    );
}

#[test]
fn surrogate_pairs_and_other_escapes_in_names_scan() {
    let dialog = r#"{"\ud83d\ude00":1,"\/\b\f\n\r\t\u00e9":2,"\ud83d":3,"parties":0}"#;
    let erased = done(&with_dialog(dialog), 0, true);
    assert_eq!(
        text(&erased),
        with_dialog_erased(r#"{"parties":0}"#),
        "names with escapes are not on the allow-list"
    );
}

#[test]
fn an_escaped_surrogate_pair_is_the_character_it_spells() {
    for (raw, spelled) in [
        (r"\ud83d\ude00", "\u{1f600}"),
        (r"\ud800\udc00", "\u{10000}"),
        (r"\udbff\udfff", "\u{10ffff}"),
        (r"a\ud83d\ude00b", "a\u{1f600}b"),
        // Half a pair is no character, and what follows it is kept.
        (r"\ud83dx", "\u{fffd}x"),
        (r"\ud83d\n", "\u{fffd}\n"),
        (r"\ud83d\u0041", "\u{fffd}A"),
        (r"\ude00", "\u{fffd}"),
    ] {
        assert_eq!(unescape(raw), spelled, "{raw}");
    }
    let twice = r#"{"parties":[{}],"\ud83d\ude00":1,"😀":2}"#;
    assert_eq!(
        run(twice, 0, true),
        Err(Refusal::NotAnObject),
        "one name, once escaped and once not, is a repeat"
    );
}

#[test]
fn two_escapes_that_spell_one_name_are_a_repeat() {
    let input = r#"{"parties":[{}],"\u0070arties":[{}]}"#;
    assert_eq!(
        run(input, 0, true),
        Err(Refusal::NotAnObject),
        "the same name twice"
    );
}

#[test]
fn text_that_is_not_ascii_passes_through() {
    let input = "{\"parties\":[{\"name\":\"Zoë\"},{\"name\":\"Zoë 2\"}],\"dialog\":[{\"parties\":1,\"body\":\"é\",\"ü\":1}]}";
    let erased = done(input, 1, true);
    assert_eq!(
        text(&erased),
        "{\"parties\":[{\"name\":\"Zoë\"},{}],\"dialog\":[{\"parties\":1}],\"redacted\":{\"type\":\"party-erasure\"}}",
        "multi-byte characters keep their bytes"
    );
}

// What names a party

#[test]
fn channels_with_null_entries_name_only_the_parties_they_hold() {
    let cases = [
        (r#"[null,null]"#, 0, false),
        (r#"[null,0]"#, 0, true),
        (r#"[null,1]"#, 0, false),
        (r#"[[0,1],null]"#, 0, true),
        (r#"[[1],[null]]"#, 0, false),
        (r#"null"#, 0, false),
    ];
    for (channels, party, named) in cases {
        let input = with_dialog(&format!(
            r#"{{"type":"text","parties":{channels},"body":"x"}}"#
        ));
        let erased = done(&input, party, true);
        assert_eq!(
            erased.dialog == [0],
            named,
            "parties {channels}: does it name party {party}?"
        );
    }
}

#[test]
fn a_channel_with_a_null_is_alone_when_only_the_party_is_in_it() {
    let input = with_dialog(r#"{"type":"text","parties":[0,null],"body":"x"}"#);
    let erased = done(&input, 0, false);
    assert_eq!(
        erased.dialog,
        [0],
        "null names nobody, so the dialog is alone with 0"
    );
}

#[test]
fn a_number_that_is_not_a_non_negative_whole_number_names_nobody() {
    let cases = [
        "-1",
        "0.5",
        "1.0",
        "1e0",
        "0e0",
        "-0",
        "18446744073709551616",
        "99999999999999999999999999999999999999",
        r#""0""#,
        "true",
        "{}",
        "[[[0]]]",
    ];
    for number in cases {
        let input = with_dialog(&format!(
            r#"{{"type":"text","parties":{number},"originator":{number},"body":"x"}}"#
        ));
        for party in [0, 1] {
            let erased = done(&input, party, false);
            assert!(erased.dialog.is_empty(), "{number} names party {party}");
        }
    }
}

#[test]
fn an_integer_written_with_a_leading_zero_is_not_json() {
    assert_eq!(
        run(&with_dialog(r#"{"parties":00}"#), 0, true),
        Err(Refusal::NotAnObject),
        "00 is not a number"
    );
}

// Bounds

#[test]
fn nesting_is_bounded() {
    let nested = |depth: usize| {
        format!(
            r#"{{"parties":[{{}}],"x":{}0{}}}"#,
            "[".repeat(depth),
            "]".repeat(depth)
        )
    };
    assert!(
        run(&nested(62), 0, true).is_ok(),
        "an object and 62 arrays: depth 64"
    );
    assert_eq!(
        run(&nested(63), 0, true),
        Err(Refusal::NotAnObject),
        "depth 65 is refused"
    );
    assert_eq!(
        run(&nested(200_000), 0, true),
        Err(Refusal::NotAnObject),
        "a deeply nested body is refused without recursing"
    );
}

#[test]
fn deeply_nested_objects_are_refused() {
    let body = format!(
        r#"{{"parties":[{{}}],"x":{}1{}}}"#,
        r#"{"a":"#.repeat(100_000),
        "}".repeat(100_000)
    );
    assert_eq!(
        run(&body, 0, true),
        Err(Refusal::NotAnObject),
        "objects too"
    );
}

#[test]
fn a_large_body_is_handled() {
    let dialogs = vec![r#"{"parties":[0,null],"body":"x"}"#; 20_000].join(",");
    let input = format!(r#"{{"parties":[{{}}],"dialog":[{dialogs}]}}"#);
    let erased = done(&input, 0, true);
    assert_eq!(erased.dialog.len(), 20_000, "every dialog is erased");
    assert!(!text(&erased).contains("body"), "none keeps its body");
}

#[test]
fn no_prefix_of_a_vcon_panics_or_is_accepted() {
    let body = RICH.replace("ZZ1-subject", "Zoë");
    let end = body.rfind('}').expect("closing brace");
    for cut in 0..end {
        let prefix = &body.as_bytes()[..cut];
        assert_eq!(
            erase_party(prefix, ask(0, true), NOW),
            Err(Refusal::NotAnObject),
            "a body cut at byte {cut} is not an object"
        );
    }
}

#[test]
fn damaged_bodies_never_panic() {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let source = DOC_BEFORE.as_bytes();
    for _ in 0..3000 {
        let mut body = source.to_vec();
        for _ in 0..1 + next() % 4 {
            let at = usize::try_from(next()).expect("fits") % body.len();
            match next() % 3 {
                0 => body[at] = u8::try_from(next() % 256).expect("a byte"),
                1 => {
                    body.remove(at);
                }
                _ => body.insert(
                    at,
                    b"{}[]\",:\\ \n0"[usize::try_from(next()).expect("fits") % 11],
                ),
            }
        }
        for party in [0, 1, 2] {
            for shared in [false, true] {
                if let Ok(erased) = erase_party(&body, ask(party, shared), NOW) {
                    assert!(
                        serde_json::from_slice::<Value>(&erased.body).is_ok(),
                        "an accepted body gives valid JSON"
                    );
                }
            }
        }
    }
}

#[test]
fn every_output_is_valid_json() {
    for party in 0..3 {
        for shared in [false, true] {
            for body in [RICH, DOC_BEFORE, IETF, IETF_REDACTED] {
                if let Ok(erased) = run(body, party, shared) {
                    assert!(
                        serde_json::from_slice::<Value>(&erased.body).is_ok(),
                        "party {party}, shared {shared}"
                    );
                }
            }
        }
    }
}

// The fingerprint of an erased party.

/// A fixed key, so a fingerprint can be pinned.
fn fixed_key() -> crate::envelope::Key {
    crate::envelope::fingerprint_key(&crate::envelope::Key::from_bytes([0x42; 32])).expect("a key")
}

#[test]
fn the_party_s_span_is_the_object_erased() {
    let erased = done(DOC_BEFORE, 0, true);
    let span = erased.party.clone().expect("a party that was not {}");
    assert_eq!(
        &DOC_BEFORE[span], r#"{"tel": "+15555550100", "name": "Alice"}"#,
        "the bytes of party 0 in the input"
    );
    let again = done(text(&erased), 0, true);
    assert_eq!(again.party, None, "a party already {{}} has no span");
}

#[test]
fn party_text_reads_the_party_and_refuses_what_has_none() {
    assert_eq!(
        super::party_text(DOC_BEFORE.as_bytes(), 1),
        Ok(r#"{"tel": "+15555550101", "name": "Bob"}"#),
        "party 1 as the body holds it"
    );
    assert_eq!(
        super::party_text(DOC_BEFORE.as_bytes(), 2),
        Err(Refusal::PartyNotFound),
        "no party 2"
    );
    assert_eq!(
        super::party_text(b"[1]", 0),
        Err(Refusal::NotAnObject),
        "not a vCon"
    );
}

#[test]
fn a_fingerprint_is_the_key_id_and_the_hmac_of_the_canonical_party() {
    let key = fixed_key();
    let fingerprint =
        super::fingerprint(&key, r#"{"tel": "+15555550100", "name": "Alice"}"#).expect("JSON");
    let (id, mac) = fingerprint.split_once(':').expect("a colon");
    assert_eq!(id, key.id().to_string(), "the key's id first");
    assert_eq!(mac.len(), 64, "then 64 hex digits: {fingerprint}");
    assert_eq!(
        mac,
        crate::audit::chain::hex(&crate::envelope::hmac_sha256(
            &key,
            br#"{"name":"Alice","tel":"+15555550100"}"#
        )),
        "the HMAC of the members sorted, with no white space"
    );
}

#[test]
fn a_fingerprint_ignores_spacing_and_member_order_and_nothing_else() {
    let key = fixed_key();
    let of = |party: &str| super::fingerprint(&key, party).expect("JSON");
    let alice = of(r#"{"tel": "+15555550100", "name": "Alice"}"#);
    assert_eq!(
        of("{ \"name\":\"Alice\",\n  \"tel\":\"+15555550100\" }"),
        alice,
        "the same party, spaced and ordered otherwise"
    );
    assert_ne!(
        of(r#"{"tel": "+15555550101", "name": "Alice"}"#),
        alice,
        "another number"
    );
    assert_ne!(
        of(r#"{"tel": "+15555550100", "name": "Alice", "role": "agent"}"#),
        alice,
        "one member more"
    );
    let other = crate::envelope::fingerprint_key(&crate::envelope::Key::from_bytes([0x43; 32]))
        .expect("a key");
    assert_ne!(
        super::fingerprint(&other, r#"{"tel": "+15555550100", "name": "Alice"}"#),
        Some(alice),
        "another tenant key, another fingerprint"
    );
    assert_eq!(super::fingerprint(&key, "{"), None, "text that is not JSON");
}

#[test]
fn canonical_json_sorts_nested_members_and_keeps_arrays_in_order() {
    let mut out = String::new();
    super::canonical(
        &serde_json::from_str::<Value>(
            r#"{"b": [3, {"z": null, "a": true}], "a": "\u00e9\n", "c": 1.5e0}"#,
        )
        .expect("JSON"),
        &mut out,
    );
    assert_eq!(
        out, "{\"a\":\"\u{e9}\\n\",\"b\":[3,{\"a\":true,\"z\":null}],\"c\":1.5}",
        "sorted at each level, arrays kept, strings escaped as serde_json escapes them"
    );
}

#[test]
fn only_an_object_with_no_member_is_the_placeholder() {
    assert!(super::is_placeholder("{}"), "{{}}");
    assert!(super::is_placeholder("{ }"), "{{ }} spaced");
    assert!(!super::is_placeholder(r#"{"a":1}"#), "a member");
    assert!(!super::is_placeholder("[]"), "an array");
}

// A vCon of 0.5.0: sessions, events, `redacted_from` and redacted strings.

/// A vCon that keeps every rule of core-05. Party 0 is the one erased;
/// "ZZ0" marks what is hers, "ZZ1" what is not. Parts, by index:
///
/// - session 0 is hers with party 1 and lists dialogs 0 to 2, session 1 is
///   of parties 1 and 2 and lists dialog 3;
/// - event 0 is her join, 1 a key she pressed, 2 a key party 1 pressed, 3
///   a transfer by party 1 of her, 4 says she is the voice of a channel of
///   dialog 1 and has a member of an extension;
/// - dialog 0 is a message she sent, 1 a recording of both, 2 a message
///   party 1 sent in her session, 3 a message in the other session;
/// - analysis 0 is of dialog 0, 1 of session 0, 2 of analysis 0, 3 of
///   analyses 2 and 4, 4 of dialog 3, 5 of nothing, 6 of attachment 0;
/// - attachment 0 is hers, 1 is party 1's on her session, 2 is party 2's
///   on the other session;
/// - redacted string 1 stands in her name alone, 2 in the subject.
const RICH_0_5_0: &str = r#"{
  "vcon": "0.5.0",
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "created_at": "2022-06-21T13:53:00-04:00",
  "subject": "ZZ1-subject __REDACTED_REF_2",
  "extensions": ["example-extension"],
  "parties": [
    {"mailto": "ZZ0@example.com", "tel": "+15555550100", "name": "__REDACTED_REF_1", "x_ext": "ZZ0"},
    {"mailto": "ZZ1@example.com", "tel": "+15555550101"},
    {"mailto": "ZZ1b@example.com"}
  ],
  "sessions": [
    {"start": "2022-06-21T17:53:26.000+00:00", "duration": 60, "parties": [0, 1],
     "originator": 0, "dialog": [0, 1, 2],
     "session_id": {"local": "ZZ0-local", "remote": "ZZ0-remote"},
     "sessions": [{"session": 1, "type": "child", "description": "ZZ0-description"}],
     "x_ext": "ZZ0"},
    {"start": "2022-06-21T17:54:26.000+00:00", "parties": [1, 2], "dialog": [3],
     "session_id": {"local": "ZZ1-local", "remote": "ZZ1-remote"}}
  ],
  "events": [
    {"type": "join", "time": "2022-06-21T17:53:26.000+00:00", "sessions": 0, "party": 0},
    {"type": "keydown", "time": "2022-06-21T17:53:27.000+00:00", "sessions": 0, "party": 0,
     "button": "ZZ0-button"},
    {"type": "keydown", "time": "2022-06-21T17:53:28.000+00:00", "sessions": 0, "party": 1,
     "button": "ZZ1-button"},
    {"type": "blind-transfer", "time": "2022-06-21T17:53:29.000+00:00", "sessions": 0,
     "party": 1, "transferee": 0, "transfer_target": 2, "target_session": 1},
    {"type": "channel-contributors", "time": "2022-06-21T17:53:30.000+00:00", "dialog": 1,
     "channel": 0, "contributors": [0], "x_ext": "ZZ0-contributor"}
  ],
  "dialog": [
    {"type": "text", "start": "2022-06-21T17:53:26.000+00:00", "parties": 0,
     "mediatype": "text/plain", "body": "ZZ0-body", "encoding": "none", "x_ext": "ZZ0"},
    {"type": "recording", "start": "2022-06-21T17:53:30.000+00:00",
     "duration": 33.12, "parties": [0, 1], "mediatype": "audio/x-mp3",
     "url": "https://media.example.com/ZZ0.mp3", "content_hash": "sha512-ZZ0"},
    {"type": "text", "start": "2022-06-21T17:53:40.000+00:00", "parties": 1,
     "mediatype": "text/plain", "body": "ZZ0-was-told-this", "encoding": "none"},
    {"type": "text", "start": "2022-06-21T17:54:30.000+00:00", "parties": 1,
     "mediatype": "text/plain", "body": "ZZ1-body", "encoding": "none"}
  ],
  "analysis": [
    {"type": "summary", "dialog": 0, "vendor": "example", "body": "ZZ0-summary", "encoding": "none"},
    {"type": "summary", "sessions": 0, "vendor": "example", "body": "ZZ0-of-session", "encoding": "none"},
    {"type": "summary", "analysis": 0, "vendor": "example", "body": "ZZ0-of-summary", "encoding": "none"},
    {"type": "summary", "analysis": [2, 4], "vendor": "example", "body": "ZZ0-mixed", "encoding": "none"},
    {"type": "summary", "dialog": 3, "vendor": "example", "body": "ZZ1-summary", "encoding": "none"},
    {"type": "summary", "vendor": "example", "body": "ZZ1-unattributed", "encoding": "none"},
    {"type": "summary", "attachment": 0, "vendor": "example", "body": "ZZ0-of-note", "encoding": "none"}
  ],
  "attachments": [
    {"purpose": "note", "start": "2026-10-23T12:00:00Z", "party": 0, "dialog": 0, "mediatype": "text/plain",
     "body": "ZZ0-note", "encoding": "none"},
    {"purpose": "note", "start": "2026-10-23T12:00:00Z", "party": 1, "session": 0, "mediatype": "text/plain",
     "body": "ZZ0-session-note", "encoding": "none"},
    {"purpose": "note", "start": "2026-10-23T12:00:00Z", "party": 2, "session": 1, "mediatype": "text/plain",
     "body": "ZZ1-note", "encoding": "none"}
  ],
  "redacted_strings": [
    {"ref": 1, "type": "CONTACT_INFO", "orig": "ZZ0-orig"},
    {"ref": 2, "type": "FIN_ID_NUM", "orig": "ZZ1-orig"}
  ]
}"#;

/// The version whose rules `body` keeps, as `vcon` judges it.
fn kept_rules(body: &[u8]) -> Result<vcon::rules::Version, vcon::rules::Violation> {
    let Value::Object(vcon) = json_of(body) else {
        panic!("a vCon is an object")
    };
    vcon::rules::check(&vcon, &BTreeSet::new())
}

#[test]
fn a_vcon_of_0_5_0_is_erased_in_the_syntax_of_core_05() {
    assert_eq!(
        kept_rules(RICH_0_5_0.as_bytes()),
        Ok(vcon::rules::Version::V0_5_0),
        "the fixture keeps every rule of core-05 before the erasure"
    );
    let erased = done(RICH_0_5_0, 0, true);
    assert_eq!(
        kept_rules(&erased.body),
        Ok(vcon::rules::Version::V0_5_0),
        "and after it"
    );
    assert_eq!(inspected(&erased.body), Form::Unsigned, "inspect takes it");
    let out = json_of(&erased.body);
    assert_eq!(
        out["redacted_from"],
        json!({"type": "party-erasure"}),
        "the marker of core-05, with no uuid: no less redacted version is left"
    );
    assert!(
        out.get("redacted").is_none(),
        "the member core-05 renamed is not written into a vCon of 0.5.0"
    );
    assert_eq!(out["parties"][0], json!({}), "the placeholder");
    assert_eq!(
        out["sessions"][0],
        json!({"start": "2022-06-21T17:53:26.000+00:00", "duration": 60, "parties": [0, 1],
               "originator": 0, "dialog": [0, 1, 2],
               "sessions": [{"session": 1, "type": "child"}]}),
        "her session keeps its indices and times, and loses its session_id and free text"
    );
    assert_eq!(
        out["sessions"][1],
        json_of(RICH_0_5_0.as_bytes())["sessions"][1],
        "a session she is not in is not touched"
    );
    let types: Vec<&str> = out["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|event| event["type"].as_str().expect("a type"))
        .collect();
    assert_eq!(
        types,
        ["join", "keydown", "blind-transfer"],
        "the key she pressed and the event with an extension's member are taken out; her \
         join and the transfer hold indices and a time only, and stay"
    );
    assert_eq!(
        out["events"][1]["party"],
        json!(1),
        "the key party 1 pressed"
    );
    assert_eq!(
        out["dialog"],
        json!([
            {"type": "text", "start": "2022-06-21T17:53:26.000+00:00", "parties": 0,
             "mediatype": "text/plain"},
            {"type": "recording", "start": "2022-06-21T17:53:30.000+00:00", "duration": 33.12,
             "parties": [0, 1], "mediatype": "audio/x-mp3"},
            {"type": "text", "start": "2022-06-21T17:53:40.000+00:00", "parties": 1,
             "mediatype": "text/plain"},
            {"type": "text", "start": "2022-06-21T17:54:30.000+00:00", "parties": 1,
             "mediatype": "text/plain", "body": "ZZ1-body", "encoding": "none"}
        ]),
        "every dialog of her session loses its content, the message she received included"
    );
    assert_eq!(
        out["redacted_strings"],
        json!([
            {"ref": 1, "type": "CONTACT_INFO"},
            {"ref": 2, "type": "FIN_ID_NUM", "orig": "ZZ1-orig"}
        ]),
        "the entry that stood in her name alone keeps no orig; one still referenced does"
    );
    assert_eq!(erased.sessions, [0], "sessions");
    assert_eq!(erased.events, [1, 4], "events, by their index before");
    assert_eq!(erased.dialog, [0, 1, 2], "dialogs");
    assert_eq!(erased.external, [1], "the recording had a url");
    assert_eq!(erased.analysis, [0, 1, 2, 3, 6], "analyses");
    assert_eq!(
        erased.not_attributed_analysis,
        [5],
        "an analysis of nothing"
    );
    assert_eq!(erased.attachments, [0, 1], "attachments");
    assert!(
        erased.not_attributed_attachments.is_empty(),
        "every attachment has a party"
    );
}

#[test]
fn nothing_of_the_party_survives_in_a_vcon_of_0_5_0() {
    let erased = done(RICH_0_5_0, 0, true);
    let output = text(&erased);
    assert!(
        !output.contains("ZZ0"),
        "no member of party 0's data survives: {output}"
    );
    for kept in [
        "ZZ1-subject",
        "ZZ1-body",
        "ZZ1-summary",
        "ZZ1-unattributed",
        "ZZ1-note",
        "ZZ1-button",
        "ZZ1-local",
        "ZZ1-orig",
        "ZZ1@example.com",
        "ZZ1b@example.com",
    ] {
        assert!(output.contains(kept), "{kept} is not the party's");
    }
    let again = done(output, 0, true);
    assert!(!again.changed, "a second erasure finds nothing to erase");
    assert_eq!(again.body, erased.body, "and writes the same bytes");
}

#[test]
fn the_parts_of_a_session_are_shared_with_its_other_parties() {
    assert_eq!(
        run(RICH_0_5_0, 0, false),
        Err(Refusal::Shared {
            dialog: vec![0, 1, 2],
            sessions: vec![0],
            events: vec![],
            analysis: vec![3],
            attachments: vec![1]
        }),
        "her session names party 1, so do its dialogs; analysis 3 is of an analysis that \
         is not hers too; attachment 1 is party 1's"
    );
    // Party 2 is in session 1 with party 1, and is the target of the
    // transfer: the transfer event holds indices only and is not touched.
    assert_eq!(
        run(RICH_0_5_0, 2, false),
        Err(Refusal::Shared {
            dialog: vec![3],
            sessions: vec![1],
            events: vec![],
            analysis: vec![3],
            attachments: vec![]
        }),
        "the other session and its dialog; analysis 3 is of analysis 4, which is of that \
         dialog, and of analysis 2, which is not"
    );
}

#[test]
fn an_attachment_of_0_5_0_is_the_party_s_by_party_dialog_or_session_alone() {
    // Party 0 has dialog 0 and session 0, party 1 has dialog 1 and session 1.
    let note = |more: Value| {
        let mut note = json!({"purpose": "note", "body": "ZZ"});
        if let (Value::Object(note), Value::Object(more)) = (&mut note, more) {
            note.extend(more);
        }
        note
    };
    let body = vcon_0_5_0(json!({
        "sessions": [{"parties": [0]}, {"parties": [1]}],
        "dialog": [{"type": "text", "parties": 0}, {"type": "text", "parties": 1}],
        "attachments": [
            note(json!({"party": 0})),
            note(json!({"dialog": 0})),
            note(json!({"session": 0})),
            note(json!({"dialog": [0, 1]})),
            note(json!({"dialog": 0, "session": 1})),
            note(json!({"party": 1})),
            note(json!({"dialog": 1})),
            note(json!({})),
        ]
    }))
    .to_string();
    let erased = done(&body, 0, true);
    assert_eq!(
        erased.attachments,
        [0, 1, 2, 3, 4],
        "one link to the party is enough, whichever it is"
    );
    assert_eq!(
        erased.not_attributed_attachments,
        [7],
        "only the attachment with no link at all is listed as nobody's"
    );
    assert_eq!(
        run(&body, 0, false),
        Err(Refusal::Shared {
            dialog: vec![],
            sessions: vec![],
            events: vec![],
            analysis: vec![],
            attachments: vec![3, 4],
        }),
        "shared are those that are of another's dialog or session too"
    );
}

#[test]
fn a_session_alone_with_the_party_is_erased_without_the_shared_choice() {
    let voicemail = r#"{"vcon":"0.5.0","uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
      "created_at":"2022-06-21T13:53:00-04:00",
      "parties":[{"name":"ZZ0"},{"name":"ZZ1"}],
      "sessions":[{"parties":[0],"dialog":[0],"session_id":{"local":"ZZ0","remote":"ZZ0"}},
                  {"parties":[1],"dialog":[1]}],
      "events":[{"type":"keyup","time":"2022-06-21T17:53:27Z","sessions":0,"party":0,"button":"ZZ0"}],
      "dialog":[{"type":"recording","start":"2022-06-21T17:53:26Z","parties":0,
                 "mediatype":"audio/x-wav","body":"WlowLWJvZHk","encoding":"base64url"},
                {"type":"text","start":"2022-06-21T17:53:26Z","parties":1,
                 "mediatype":"text/plain","body":"ZZ1","encoding":"none"}]}"#;
    let erased = done(voicemail, 0, false);
    let out = json_of(&erased.body);
    assert_eq!(
        out["sessions"][0],
        json!({"parties": [0], "dialog": [0]}),
        "the session"
    );
    assert_eq!(
        out["events"],
        json!([]),
        "the one event is taken out, and events stays an array"
    );
    assert_eq!(
        out["dialog"][0],
        json!({"type": "recording", "start": "2022-06-21T17:53:26Z", "parties": 0,
               "mediatype": "audio/x-wav"}),
        "the recording"
    );
    assert_eq!(
        kept_rules(&erased.body),
        Ok(vcon::rules::Version::V0_5_0),
        "the result keeps every rule of core-05"
    );
    assert!(!text(&erased).contains("ZZ0"), "nothing of hers is left");
}

#[test]
fn a_vcon_of_0_5_0_with_amended_from_is_refused() {
    let amended = RICH_0_5_0.replacen(
        "\"subject\"",
        "\"amended_from\": {\"uuid\": \"01a07da8-c2bb-83e5-b9a2-279e0d16bc47\"},\n  \"subject\"",
        1,
    );
    assert_eq!(
        run(&amended, 0, true),
        Err(Refusal::Amended),
        "core-05 forbids redacted_from beside amended_from"
    );
}

#[test]
fn an_existing_redacted_from_is_kept_as_it_is() {
    let marked = RICH_0_5_0.replacen(
        "\"subject\"",
        "\"redacted_from\": {\"uuid\": \"01a07da8-c2bb-83e5-b9a2-279e0d16bc47\", \"type\": \"FIN_ID_NUM\"},\n  \"subject\"",
        1,
    );
    let out = json_of(&done(&marked, 0, true).body);
    assert_eq!(
        out["redacted_from"],
        json!({"uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc47", "type": "FIN_ID_NUM"}),
        "the vCon already says it is redacted, and from what"
    );
}

#[test]
fn a_vcon_is_marked_in_the_syntax_it_is_stored_in() {
    let parts = r#""uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2022-06-21T13:53:00-04:00","parties":[{"name":"A"}]"#;
    for (head, marker, other) in [
        (r#""vcon":"0.4.0","#, "redacted", "redacted_from"),
        (r#""vcon":"0.5.0","#, "redacted_from", "redacted"),
        // No version, and nothing only core-05 defines: read as 0.4.0.
        ("", "redacted", "redacted_from"),
        // A version no draft names, as vCons stored before the check have.
        (r#""vcon":"0.0.1","#, "redacted", "redacted_from"),
        (r#""sessions":[],"#, "redacted_from", "redacted"),
        (
            r#""vcon":"0.0.1","events":[],"#,
            "redacted_from",
            "redacted",
        ),
    ] {
        let body = format!("{{{head}{parts}}}");
        let erased = done(&body, 0, false);
        let out = json_of(&erased.body);
        assert_eq!(
            out[marker],
            json!({"type": "party-erasure"}),
            "{body} is marked {marker}"
        );
        assert!(out.get(other).is_none(), "{body} is not marked {other}");
        if head.contains("0.4.0") || head.contains("0.5.0") {
            assert_eq!(
                inspected(&erased.body),
                Form::Unsigned,
                "{body}: the result is a vCon of the version it names"
            );
        }
    }
}

#[test]
fn a_vcon_of_0_5_0_that_keeps_members_of_core_04_has_them_read() {
    // Stored before the rules were checked: it says 0.5.0 and its dialog
    // names the party as core-04 did.
    let body = r#"{"vcon":"0.5.0","parties":[{"name":"ZZ0"},{"name":"B"}],
      "dialog":[{"type":"text","originator":0,"body":"ZZ0","encoding":"none"}]}"#;
    let erased = done(body, 0, false);
    assert_eq!(
        json_of(&erased.body)["dialog"][0],
        json!({"type": "text"}),
        "the dialog is hers, and keeps only what core-05 has for it"
    );
    assert!(!text(&erased).contains("ZZ0"), "nothing of hers is left");
}

#[test]
fn the_ietf_examples_of_core_05_are_erased_and_still_keep_its_rules() {
    for (name, body) in [
        (
            "ab_call_ext_rec",
            include_str!("../../../vcon/tests/fixtures/ietf/core-05/ab_call_ext_rec.vcon"),
        ),
        (
            "ab_call_int_rec",
            include_str!("../../../vcon/tests/fixtures/ietf/core-05/ab_call_int_rec.vcon"),
        ),
        (
            "ab_call_ext_rec_redacted",
            include_str!("../../../vcon/tests/fixtures/ietf/core-05/ab_call_ext_rec_redacted.vcon"),
        ),
    ] {
        assert_eq!(
            kept_rules(body.as_bytes()),
            Ok(vcon::rules::Version::V0_5_0),
            "{name} keeps the rules before"
        );
        for party in [0, 1] {
            assert!(
                matches!(run(body, party, false), Err(Refusal::Shared { .. })),
                "{name}: the two parties share the call"
            );
            let erased = done(body, party, true);
            assert_eq!(
                kept_rules(&erased.body),
                Ok(vcon::rules::Version::V0_5_0),
                "{name}, party {party}: the result keeps every rule of core-05"
            );
            let out = json_of(&erased.body);
            assert_eq!(out["parties"][party], json!({}), "{name}: the placeholder");
            assert!(
                out["dialog"][0].get("body").is_none() && out["dialog"][0].get("url").is_none(),
                "{name}: the recording of the call has no content left"
            );
            assert_eq!(
                out["parties"].as_array().map(Vec::len),
                Some(2),
                "{name}: no index moved"
            );
        }
    }
    let amended =
        include_str!("../../../vcon/tests/fixtures/ietf/core-05/ab_call_ext_rec_amended.vcon");
    assert_eq!(
        run(amended, 0, true),
        Err(Refusal::Amended),
        "the amended example is refused"
    );
}

// `updated_at` (core-05 4.1.6).

#[test]
fn a_vcon_of_0_5_0_that_is_erased_says_when_in_updated_at() {
    let erased = done(RICH_0_5_0, 0, true);
    let out = json_of(&erased.body);
    assert_eq!(
        out["updated_at"],
        json!("2026-10-24T09:30:15Z"),
        "the time of the rewrite, in UTC and to the second"
    );
    assert!(
        text(&erased).ends_with(
            ",\n  \"updated_at\": \"2026-10-24T09:30:15Z\",\n  \"redacted_from\": {\"type\": \"party-erasure\"}\n}"
        ),
        "the two members are added last, in the layout of the body: {}",
        text(&erased)
    );
    assert_eq!(
        kept_rules(&erased.body),
        Ok(vcon::rules::Version::V0_5_0),
        "the date is one the rules of core-05 take"
    );
}

#[test]
fn an_updated_at_that_is_there_is_replaced_where_it_is() {
    for old in [
        r#""2022-06-21T13:54:00-04:00""#,
        // Not a date, as a vCon stored before the rules were checked may have.
        "null",
        r#"{"at": [1, 2]}"#,
    ] {
        let body = RICH_0_5_0.replacen(
            "\"subject\"",
            &format!("\"updated_at\": {old},\n  \"subject\""),
            1,
        );
        let erased = done(&body, 0, true);
        let output = text(&erased);
        assert!(
            output.contains(
                "\"created_at\": \"2022-06-21T13:53:00-04:00\",\n  \"updated_at\": \"2026-10-24T09:30:15Z\",\n  \"subject\""
            ),
            "{old} is replaced in place: {output}"
        );
        assert_eq!(
            output.matches("\"updated_at\"").count(),
            1,
            "the member is written once"
        );
    }
    // The last member of the body: the mark still follows it.
    let last = r#"{"vcon":"0.5.0","parties":[{"name":"ZZ0"}],"updated_at":"2022-06-21T13:54:00Z"}"#;
    assert_eq!(
        text(&done(last, 0, false)),
        r#"{"vcon":"0.5.0","parties":[{}],"updated_at":"2026-10-24T09:30:15Z","redacted_from":{"type":"party-erasure"}}"#,
        "replaced, and the mark added after it"
    );
}

#[test]
fn updated_at_is_the_time_the_caller_gives_in_utc() {
    let body = r#"{"vcon":"0.5.0","parties":[{"name":"ZZ0"}],"redacted_from":{"type":"x"}}"#;
    let at = |now| {
        let erased = erase_party(body.as_bytes(), ask(0, false), now).expect("erased");
        json_of(&erased.body)["updated_at"].clone()
    };
    assert_eq!(
        at(datetime!(2027-01-02 03:04:05 +02:00)),
        json!("2027-01-02T01:04:05Z"),
        "a time with an offset is written in UTC"
    );
    assert_eq!(
        at(datetime!(2027-01-02 03:04:05.999999999 UTC)),
        json!("2027-01-02T03:04:05Z"),
        "the fraction of a second is cut, not rounded up"
    );
}

#[test]
fn a_vcon_of_0_4_0_is_given_no_updated_at() {
    let erased = done(RICH, 0, true);
    assert!(
        json_of(&erased.body).get("updated_at").is_none(),
        "a vCon of 0.4.0 is erased as it was before"
    );
    let dated = RICH.replacen(
        "\"subject\"",
        "\"updated_at\": \"2022-06-21T13:54:00-04:00\",\n  \"subject\"",
        1,
    );
    assert_eq!(
        json_of(&done(&dated, 0, true).body)["updated_at"],
        json!("2022-06-21T13:54:00-04:00"),
        "and one it has is kept as it is"
    );
}

#[test]
fn a_vcon_of_0_4_0_keeps_a_member_core_05_gave_a_meaning() {
    let body = r#"{"vcon":"0.4.0","parties":[{"name":"__REDACTED_REF_1"}],"redacted_strings":[{"ref":1,"type":"X","orig":"Zed"}]}"#;
    assert_eq!(
        text(&done(body, 0, true)),
        r#"{"vcon":"0.4.0","parties":[{}],"redacted_strings":[{"ref":1,"type":"X","orig":"Zed"}],"redacted":{"type":"party-erasure"}}"#,
        "redacted strings are of 0.5.0: in a vCon of 0.4.0 the member is not touched"
    );
}

/// Redacted strings are looked for only in a vCon of 0.5.0 that loses
/// something. Any other is not read again as JSON values, so a number that no
/// value holds, which the scanner passes over, does not refuse the erasure.
#[test]
fn redacted_strings_are_looked_for_only_in_a_changed_vcon_of_0_5_0() {
    let rest = r#""redacted_strings":[{"ref":1,"type":"X","orig":"Zed"}],"x":1e999"#;
    let of_0_4_0 = format!(r#"{{"vcon":"0.4.0","parties":[{{"name":"Zed"}}],{rest}}}"#);
    assert_eq!(
        run(&of_0_4_0, 0, true).map(|erased| text(&erased).to_owned()),
        Ok(format!(
            r#"{{"vcon":"0.4.0","parties":[{{}}],{rest},"redacted":{{"type":"party-erasure"}}}}"#
        )),
        "the party of a vCon of 0.4.0 is erased, and the rest is kept as it is written"
    );
    let empty = format!(r#"{{"vcon":"0.5.0","parties":[{{}}],{rest}}}"#);
    assert_eq!(
        run(&empty, 0, true).map(|erased| (erased.changed, text(&erased).to_owned())),
        Ok((false, empty.clone())),
        "a party of 0.5.0 that is erased already is no refusal, and nothing changes"
    );
}

#[test]
fn an_erasure_that_changes_nothing_does_not_set_updated_at() {
    let once = done(RICH_0_5_0, 0, true);
    let later =
        erase_party(&once.body, ask(0, true), datetime!(2027-03-04 05:06:07 UTC)).expect("erased");
    assert!(!later.changed, "nothing is left to erase");
    assert_eq!(
        later.body, once.body,
        "the vCon was not modified, so its updated_at is the first rewrite's"
    );
}

/// A call with no content: what is left when only its data is kept. Its
/// times are in the offset of the place it was made in.
const CALL_DATA: &str = r#"{"vcon":"0.5.0","uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2026-10-23T23:59:59.5-04:00","subject":"SIP call 4711@example.com","parties":[{"tel":"+15555550100"},{"tel":"+15555550101"}],"sessions":[{"start":"2026-10-23T23:58:01-04:00","duration":61.2,"parties":[0,1],"originator":0}],"events":[{"type":"join","time":"2026-10-23T23:58:01-04:00","sessions":[0],"party":0},{"type":"join","time":"2026-10-23T23:58:03-04:00","sessions":[0],"party":1}]}"#;

fn with(body: &str, request: Request) -> Result<Erased, Refusal> {
    erase_party(body.as_bytes(), request, NOW)
}

#[test]
fn the_subject_goes_only_when_the_request_asks_and_the_result_says_which() {
    let kept = with(CALL_DATA, ask(0, false)).expect("erased");
    assert!(text(&kept).contains("4711@example.com"), "it stays");
    assert_eq!(
        (kept.subject, kept.subject_kept),
        (false, true),
        "the subject is kept and said to be"
    );

    let request = Request {
        subject: true,
        ..ask(0, false)
    };
    let gone = with(CALL_DATA, request).expect("erased");
    assert!(!text(&gone).contains("subject"), "{}", text(&gone));
    assert!(!text(&gone).contains("4711"), "{}", text(&gone));
    assert_eq!(
        (gone.subject, gone.subject_kept),
        (true, false),
        "the subject is erased"
    );

    // A second request finds it for a party erased before, and a third
    // finds nothing.
    let later = with(text(&kept), request).expect("erased");
    assert!(later.changed && later.party.is_none(), "{later:?}");
    assert_eq!(later.body, gone.body, "the same vCon either way");
    let again = with(text(&later), request).expect("erased");
    assert!(
        !again.changed && !again.subject && !again.subject_kept,
        "a second erasure finds nothing"
    );
}

#[test]
fn a_subject_that_is_the_last_member_goes_and_the_marker_takes_its_place() {
    let body = r#"{"vcon": "0.4.0", "parties": [{"name": "Alice"}], "subject": "Alice calls"}"#;
    let request = Request {
        subject: true,
        ..ask(0, false)
    };
    assert_eq!(
        text(&with(body, request).expect("erased")),
        r#"{"vcon": "0.4.0", "parties": [{}], "redacted": {"type": "party-erasure"}}"#,
        "the marker is the last member now"
    );
}

#[test]
fn coarse_times_leave_the_day_and_whole_minutes_of_the_party_s_parts() {
    let request = Request {
        coarse_times: true,
        ..ask(0, true)
    };
    let done = with(CALL_DATA, request).expect("erased");
    assert_eq!(
        text(&done),
        r#"{"vcon":"0.5.0","uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2026-10-23T00:00:00-04:00","subject":"SIP call 4711@example.com","parties":[{},{"tel":"+15555550101"}],"sessions":[{"start":"2026-10-23T00:00:00-04:00","duration":120,"parties":[0,1],"originator":0}],"events":[{"type":"join","time":"2026-10-23T00:00:00-04:00","sessions":[0],"party":0},{"type":"join","time":"2026-10-23T23:58:03-04:00","sessions":[0],"party":1}],"updated_at":"2026-10-24T09:30:15Z","redacted_from":{"type":"party-erasure"}}"#,
        "the event of the other party alone keeps its time"
    );
    assert_eq!(done.sessions, [0], "the session lost its exact times");
    assert!(done.events.is_empty(), "no event was taken out");
    let again = with(text(&done), request).expect("erased");
    assert!(!again.changed, "coarse stays coarse");
}

#[test]
fn coarse_times_cut_the_updated_at_of_a_vcon_of_0_4_0_too() {
    let body = r#"{"vcon":"0.4.0","created_at":"2026-10-23T23:59:59.5-04:00","updated_at":"2026-10-24T01:02:03Z","parties":[{"name":"Alice"}]}"#;
    let request = Request {
        coarse_times: true,
        ..ask(0, false)
    };
    assert_eq!(
        text(&with(body, request).expect("erased")),
        r#"{"vcon":"0.4.0","created_at":"2026-10-23T00:00:00-04:00","updated_at":"2026-10-24T00:00:00Z","parties":[{}],"redacted":{"type":"party-erasure"}}"#,
        "both times the vCon says of itself keep only their day"
    );
}

#[test]
fn coarse_times_of_a_shared_part_need_the_request_to_allow_it() {
    assert!(with(CALL_DATA, ask(0, false)).is_ok(), "nothing else goes");
    let request = Request {
        coarse_times: true,
        ..ask(0, false)
    };
    assert_eq!(
        with(CALL_DATA, request),
        Err(Refusal::Shared {
            dialog: vec![],
            sessions: vec![0],
            events: vec![],
            analysis: vec![],
            attachments: vec![],
        }),
        "the shared session is named"
    );
}

#[test]
fn a_time_or_duration_that_cannot_be_read_goes_when_times_are_coarse() {
    let body = r#"{"vcon":"0.4.0","created_at":1700000000,"parties":[{"name":"Alice"}],"dialog":[{"type":"text","start":"yesterday at noon","duration":"PT5M","parties":0}]}"#;
    let request = Request {
        coarse_times: true,
        ..ask(0, false)
    };
    assert_eq!(
        text(&with(body, request).expect("erased")),
        r#"{"vcon":"0.4.0","parties":[{}],"dialog":[{"type":"text","parties":0}],"redacted":{"type":"party-erasure"}}"#,
        "a dialog keeps no time that cannot be read"
    );
}

#[test]
fn a_duration_is_rounded_up_and_a_day_is_the_writers() {
    for (seconds, coarse) in [
        ("0", Some("0")),
        ("0.2", Some("60")),
        ("60", Some("60")),
        ("60.0", Some("60")),
        ("61", Some("120")),
        ("3.6e3", Some("3600")),
        ("-1", None),
        ("1e300", None),
        ("null", None),
    ] {
        assert_eq!(
            super::coarse_duration(seconds).as_deref(),
            coarse,
            "{seconds}"
        );
    }
    for (time, day) in [
        ("2026-10-23T23:30:00Z", Some("2026-10-23T00:00:00Z")),
        (
            "2026-10-23T00:30:00+02:00",
            Some("2026-10-23T00:00:00+02:00"),
        ),
        (
            "2026-10-23T12:00:00.123456789-04:00",
            Some("2026-10-23T00:00:00-04:00"),
        ),
        ("2026-10-23", None),
        ("", None),
    ] {
        assert_eq!(super::day_of(time).as_deref(), day, "{time}");
    }
}

// The work of an erasure, by what a sender writes into the vCon.

/// The time one erasure may take: a test build does each in a second or
/// two, and work by the product of two lists would take minutes.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);

/// Erases party 0 of `vcon`, shared parts too, within [`PATIENCE`].
fn done_in_time(vcon: &Value) -> Erased {
    let body = vcon.to_string();
    let (done_with, finished) = std::sync::mpsc::channel();
    // thread-detached: work that is too slow is left behind when its test fails.
    std::thread::spawn(move || {
        // The receiver is gone once the test has failed.
        let _ = done_with.send(done(&body, 0, true));
    });
    finished
        .recv_timeout(PATIENCE)
        .expect("the erasure ends in time")
}

/// A vCon of 0.5.0 of two parties with the members of `more`.
fn vcon_0_5_0(more: Value) -> Value {
    let mut vcon = json!({
        "vcon": "0.5.0", "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
        "created_at": "2026-10-23T12:00:00Z",
        "parties": [{"name": "Alice"}, {"name": "Bob"}],
        "sessions": [], "dialog": [], "events": [], "analysis": [], "attachments": []
    });
    if let (Value::Object(vcon), Value::Object(more)) = (&mut vcon, more) {
        vcon.extend(more);
    }
    vcon
}

#[test]
fn erasing_with_repeated_indices_uses_memory_linear_in_the_body() {
    let many = vec![1; 4_000];
    let dialog = json!([{"type": "text", "body": "b", "encoding": "none"}]);
    let by_session = vcon_0_5_0(json!({
        "dialog": dialog,
        "sessions": [{"parties": many, "originator": 0, "dialog": vec![0; 4_000]}],
    }));
    let event = json!({
        "type": "channel-contributors", "time": "2026-10-23T12:00:00Z",
        "dialog": 0, "channel": 0, "contributors": vec![1; 40]
    });
    let by_event = vcon_0_5_0(json!({"dialog": dialog, "events": vec![event; 4_000]}));
    for (what, vcon, taken) in [
        ("a session", by_session, vec![0]),
        ("events", by_event, vec![]),
    ] {
        let body = vcon.to_string();
        let before = crate::store::allocated_bytes();
        let erased = done(&body, 0, true);
        let bytes = crate::store::allocated_bytes() - before;
        assert_eq!(erased.dialog, taken, "the dialog, by {what}");
        // The parsed body takes some hundred times its text.
        assert!(
            bytes < 400 * body.len(),
            "{what}: {bytes} bytes for a body of {}",
            body.len()
        );
    }
}

#[test]
fn erasing_follows_a_long_analysis_chain_in_linear_time() {
    let count = 60_000;
    let mut analysis: Vec<Value> = (1..count)
        .map(|next| json!({"type": "summary", "analysis": next, "body": "b"}))
        .collect();
    analysis.push(json!({"type": "summary", "dialog": 0, "body": "b"}));
    let erased = done_in_time(&vcon_0_5_0(json!({
        "dialog": [{"type": "text", "parties": 0, "body": "b", "encoding": "none"}],
        "analysis": analysis,
    })));
    assert_eq!(erased.analysis.len(), count, "each is of the party");
    assert_eq!(erased.not_attributed_analysis, [0; 0], "each has a source");
}

#[test]
fn erasing_many_references_to_redacted_strings_takes_linear_time() {
    let erased = done_in_time(&vcon_0_5_0(json!({
        "redacted_strings": [
            {"ref": 1, "type": "PERSON", "orig": "kept"},
            {"ref": 2, "type": "PERSON", "orig": "gone"}
        ],
        "dialog": [
            {"type": "text", "parties": 0, "body": "__REDACTED_REF_2 ".repeat(100_000),
             "encoding": "none"},
            {"type": "text", "parties": 1, "body": "__REDACTED_REF_1 ".repeat(100_000),
             "encoding": "none"}
        ],
    })));
    let after = json_of(&erased.body);
    assert_eq!(after["redacted_strings"][0]["orig"], "kept", "still named");
    assert_eq!(
        after["redacted_strings"][1].get("orig"),
        None,
        "no text is left that it stands for"
    );
}
