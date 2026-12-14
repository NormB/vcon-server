// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Export lines read back: each member of a record of the tree and of a
//! record from before it, and each way a line is refused.

use serde_json::{Value, json};

use super::{Line, LineError, Wrong, entries, legacy, parse};

const LEAF: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

fn leaf() -> [u8; 32] {
    std::array::from_fn(|i| (i % 16) as u8 * 0x11)
}

/// A line of the tree, as the export writes one.
fn chained() -> Value {
    json!({
        "seq": 7, "at": "2026-11-27T05:00:00Z", "actor": "0101010101010101",
        "action": "read", "target": "u-1", "version": "v-1", "status": 200,
        "count": 1, "n": 3, "leaf": LEAF, "counted": false, "closes": null,
    })
}

/// A line from before the tree.
fn before() -> Value {
    json!({
        "seq": 2, "at": "2026-11-26T05:00:00Z", "actor": "cli", "action": "health",
        "target": null, "version": null, "status": 200, "count": 9,
        "n": null, "leaf": null, "counted": true, "closes": null,
    })
}

fn text(lines: &[Value]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

fn with(mut line: Value, name: &str, value: Value) -> Value {
    line[name] = value;
    line
}

fn without(mut line: Value, name: &str) -> Value {
    line.as_object_mut().expect("an object").remove(name);
    line
}

fn refused(lines: &[Value]) -> LineError {
    parse(&text(lines)).expect_err("refused")
}

// What must work.

#[test]
fn a_line_of_the_tree_gives_each_member() {
    let lines = parse(&text(&[chained()])).expect("parses");
    assert_eq!(
        lines,
        [Line {
            seq: 7,
            n: Some(3),
            leaf: Some(leaf()),
            at: "2026-11-27T05:00:00Z".to_owned(),
            actor: "0101010101010101".to_owned(),
            action: "read".to_owned(),
            target: Some("u-1".to_owned()),
            version: Some("v-1".to_owned()),
            status: Some(200),
            counted: false,
            count: 1,
            closes: None,
            purpose: None,
            signer: None,
            fingerprint: None,
        }],
        "every member read"
    );
}

#[test]
fn a_line_from_before_the_tree_has_no_place_and_no_leaf() {
    let lines = parse(&text(&[before()])).expect("parses");
    assert_eq!(lines[0].n, None, "no place");
    assert_eq!(lines[0].leaf, None, "no leaf");
    assert!(lines[0].counted, "counted read");
    assert_eq!(lines[0].count, 9, "count read");
}

#[test]
fn the_record_of_a_line_holds_its_fields() {
    let lines = parse(&text(&[with(chained(), "closes", json!(1))])).expect("parses");
    let record = lines[0].record();
    assert_eq!(record.at, "2026-11-27T05:00:00Z", "at");
    assert_eq!(record.actor, "0101010101010101", "actor");
    assert_eq!(record.action, "read", "action");
    assert_eq!(record.target, Some("u-1"), "target");
    assert_eq!(record.version, Some("v-1"), "version");
    assert_eq!(record.status, Some(200), "status");
    assert!(!record.counted, "counted");
    assert_eq!(record.count, 1, "count");
    assert_eq!(record.closes, Some(1), "closes");
}

#[test]
fn entries_are_the_records_of_the_tree_in_order() {
    let lines = parse(&text(&[
        before(),
        with(chained(), "n", json!(0)),
        with(with(chained(), "n", json!(1)), "seq", json!(8)),
    ]))
    .expect("parses");
    let got: Vec<(u64, i64)> = entries(&lines).iter().map(|e| (e.n, e.seq)).collect();
    assert_eq!(got, [(0, 7), (1, 8)], "the two of the tree, in order");
    assert_eq!(entries(&lines)[0].leaf, leaf(), "the stored leaf");
}

#[test]
fn a_line_built_with_a_leaf_and_no_place_is_no_entry() {
    // parse refuses such a line; one a caller builds is still not placed.
    let mut line = parse(&text(&[chained()])).expect("parses").remove(0);
    line.n = None;
    assert!(
        entries(std::slice::from_ref(&line)).is_empty(),
        "an entry has a place"
    );
}

#[test]
fn legacy_is_the_records_from_before_the_tree_in_order() {
    let lines = parse(&text(&[
        before(),
        with(before(), "seq", json!(3)),
        chained(),
    ]))
    .expect("parses");
    let got: Vec<i64> = legacy(&lines).iter().map(|r| r.count).collect();
    assert_eq!(got, [9, 9], "both legacy records, none of the tree");
    assert_eq!(legacy(&lines).len(), 2, "two");
}

#[test]
fn several_lines_keep_their_order() {
    let lines = parse(&text(&[
        with(chained(), "seq", json!(1)),
        with(chained(), "seq", json!(2)),
        with(chained(), "seq", json!(3)),
    ]))
    .expect("parses");
    let seqs: Vec<i64> = lines.iter().map(|l| l.seq).collect();
    assert_eq!(seqs, [1, 2, 3], "in the order written");
}

#[test]
fn members_in_another_order_are_read_the_same() {
    let reordered: Value =
        serde_json::from_str(&format!("{{\"leaf\":\"{LEAF}\",\"n\":3,\"seq\":7,\"closes\":null,\"counted\":false,\"count\":1,\"status\":200,\"version\":\"v-1\",\"target\":\"u-1\",\"action\":\"read\",\"actor\":\"0101010101010101\",\"at\":\"2026-11-27T05:00:00Z\"}}"))
            .expect("JSON");
    assert_eq!(
        parse(&text(&[reordered])).expect("parses"),
        parse(&text(&[chained()])).expect("parses"),
        "members are found by name"
    );
}

// What must be refused.

#[test]
fn a_line_that_is_not_json_is_refused() {
    assert_eq!(
        parse("{\"seq\":\n").expect_err("refused"),
        LineError {
            line: 1,
            what: Wrong::NotAnObject
        },
        "line 1"
    );
}

#[test]
fn a_json_array_is_refused() {
    assert_eq!(
        refused(&[json!([1, 2])]),
        LineError {
            line: 1,
            what: Wrong::NotAnObject
        },
        "an array is no record"
    );
}

#[test]
fn a_line_without_seq_is_refused_by_name() {
    assert_eq!(
        refused(&[chained(), without(chained(), "seq")]),
        LineError {
            line: 2,
            what: Wrong::Member("seq")
        },
        "line 2, seq"
    );
}

#[test]
fn a_line_without_count_is_refused_by_name() {
    assert_eq!(
        refused(&[without(chained(), "count")]).what,
        Wrong::Member("count"),
        "count"
    );
}

#[test]
fn a_leaf_of_63_digits_is_refused() {
    assert_eq!(
        refused(&[with(chained(), "leaf", json!(&LEAF[1..]))]).what,
        Wrong::Member("leaf"),
        "63 digits"
    );
}

#[test]
fn a_leaf_in_capitals_is_refused() {
    assert_eq!(
        refused(&[with(chained(), "leaf", json!(LEAF.to_uppercase()))]).what,
        Wrong::Member("leaf"),
        "the export writes lowercase only"
    );
}

#[test]
fn a_leaf_with_a_letter_past_f_is_refused() {
    let bad = format!("g{}", &LEAF[1..]);
    assert_eq!(
        refused(&[with(chained(), "leaf", json!(bad))]).what,
        Wrong::Member("leaf"),
        "g is no hex digit"
    );
}

#[test]
fn a_negative_place_is_refused() {
    assert_eq!(
        refused(&[with(chained(), "n", json!(-1))]).what,
        Wrong::Member("n"),
        "a place is 0 or more"
    );
}

#[test]
fn a_place_without_a_leaf_is_refused() {
    assert_eq!(
        refused(&[with(chained(), "leaf", Value::Null)]).what,
        Wrong::HalfChained,
        "n and leaf go together"
    );
}

#[test]
fn a_leaf_without_a_place_is_refused() {
    assert_eq!(
        refused(&[with(chained(), "n", Value::Null)]).what,
        Wrong::HalfChained,
        "n and leaf go together"
    );
}

#[test]
fn counted_as_a_number_is_refused() {
    assert_eq!(
        refused(&[with(chained(), "counted", json!(1))]).what,
        Wrong::Member("counted"),
        "counted is true or false"
    );
}

#[test]
fn a_status_in_quotes_is_refused() {
    assert_eq!(
        refused(&[with(chained(), "status", json!("200"))]).what,
        Wrong::Member("status"),
        "a status is a number or null"
    );
}

#[test]
fn an_empty_line_is_refused() {
    assert_eq!(
        parse(&format!("{}\n\n", chained())).expect_err("refused"),
        LineError {
            line: 2,
            what: Wrong::NotAnObject
        },
        "the export writes no empty line"
    );
}

#[test]
fn a_negative_close_is_refused() {
    assert_eq!(
        refused(&[with(chained(), "closes", json!(-2))]).what,
        Wrong::Member("closes"),
        "a close names a place"
    );
}

// The limits and odd inputs.

#[test]
fn no_text_is_no_lines() {
    assert_eq!(parse("").expect("parses"), Vec::<Line>::new(), "none");
}

#[test]
fn a_last_line_without_its_newline_is_read() {
    let one = parse(&chained().to_string()).expect("parses");
    assert_eq!(one.len(), 1, "one record");
}

#[test]
fn a_record_that_answers_no_request_has_no_status() {
    let lines = parse(&text(&[with(chained(), "status", Value::Null)])).expect("parses");
    assert_eq!(lines[0].status, None, "null is no status");
}

#[test]
fn a_target_of_other_scripts_is_kept_byte_for_byte() {
    let target = "\u{00e9}\u{4e2d}\u{1f600}".repeat(40);
    let lines = parse(&text(&[with(chained(), "target", json!(target))])).expect("parses");
    assert_eq!(lines[0].target.as_deref(), Some(target.as_str()), "kept");
}

#[test]
fn the_largest_place_is_read() {
    let lines = parse(&text(&[with(chained(), "n", json!(u64::MAX))])).expect("parses");
    assert_eq!(lines[0].n, Some(u64::MAX), "u64::MAX");
}

#[test]
fn no_target_and_no_version_are_read_as_absent() {
    let line = with(
        with(chained(), "target", Value::Null),
        "version",
        Value::Null,
    );
    let lines = parse(&text(&[line])).expect("parses");
    assert_eq!(
        (lines[0].target.clone(), lines[0].version.clone()),
        (None, None),
        "absent"
    );
}

#[test]
fn a_member_the_reader_does_not_know_is_ignored() {
    let lines = parse(&text(&[with(chained(), "later", json!("x"))])).expect("parses");
    assert_eq!(
        lines,
        parse(&text(&[chained()])).expect("parses"),
        "additive"
    );
}

#[test]
fn the_error_names_its_line_and_what_is_wrong() {
    let error = LineError {
        line: 4,
        what: Wrong::Member("leaf"),
    };
    assert_eq!(
        error.to_string(),
        "line 4: member leaf is missing or wrong",
        "the text"
    );
}

#[test]
fn a_purpose_and_a_signer_are_read_when_the_line_has_them() {
    let line = with(
        with(chained(), "purpose", json!("support")),
        "signer",
        json!({"alg": "ES256", "kid": "key-1", "check": "verified"}),
    );
    let parsed = parse(&text(&[line])).expect("parses");
    assert_eq!(parsed[0].purpose.as_deref(), Some("support"), "the purpose");
    let signer = parsed[0].signer.as_ref().expect("a signer");
    assert_eq!(
        (signer.kid.as_str(), signer.alg.as_str(), signer.check),
        ("key-1", "ES256", Some(crate::audit::chain::Check::Verified)),
        "the signer"
    );
}

#[test]
fn a_signer_with_no_check_is_read_with_none() {
    let line = with(chained(), "signer", json!({"alg": "EdDSA", "kid": "k"}));
    let parsed = parse(&text(&[line])).expect("parses");
    assert_eq!(
        parsed[0].signer.as_ref().expect("a signer").check,
        None,
        "no check member, no check"
    );
}

#[test]
fn a_line_with_neither_has_neither() {
    let parsed = parse(&text(&[chained(), before()])).expect("parses");
    assert!(
        parsed
            .iter()
            .all(|l| l.purpose.is_none() && l.signer.is_none()),
        "a line an old server wrote states neither"
    );
}

#[test]
fn a_purpose_or_a_signer_of_the_wrong_kind_is_refused_by_name() {
    let bad = [
        ("purpose", json!(7), "purpose"),
        ("signer", json!("key-1"), "signer"),
        ("signer", json!({"alg": "ES256"}), "signer"),
        ("signer", json!({"kid": "k"}), "signer"),
        (
            "signer",
            json!({"alg": "a", "kid": "k", "check": "maybe"}),
            "signer",
        ),
        (
            "signer",
            json!({"alg": "a", "kid": "k", "check": 1}),
            "signer",
        ),
    ];
    for (member, value, named) in bad {
        assert_eq!(
            refused(&[with(chained(), member, value.clone())]).what,
            Wrong::Member(named),
            "{member} = {value}"
        );
    }
}
