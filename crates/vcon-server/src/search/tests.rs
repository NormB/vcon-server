// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rule of search.rs: the request, the text matched, the gate.

use std::io::Write;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::macros::datetime;

use super::{Counts, Examined, Gate, Parts, Query, Refused, Settings, TEXT_LIMIT, examine};
use crate::ids::{KeyId, TenantId};

const NOW: OffsetDateTime = datetime!(2026-11-24 12:00 UTC);

fn settings() -> Settings {
    Settings {
        enabled: true,
        ..Settings::DEFAULT
    }
}

/// A request for `text` over the last day, with `extra` fields.
fn asking(text: &str, extra: &Value) -> Value {
    let mut body = json!({"text": text, "since": "2026-11-23T12:00:00Z"});
    if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        body.extend(extra.clone());
    }
    body
}

fn query(text: &str, extra: &Value) -> Query {
    Query::from_json(&asking(text, extra), &settings(), NOW).expect("a query")
}

fn refused(body: &Value) -> bool {
    Query::from_json(body, &settings(), NOW).is_err()
}

/// A vCon with these parts, as stored bytes.
fn body(parts: &Value) -> Vec<u8> {
    let mut vcon = json!({
        "vcon": "0.4.0",
        "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
        "created_at": "2026-11-23T12:00:00Z",
        "parties": [],
    });
    if let (Some(vcon), Some(parts)) = (vcon.as_object_mut(), parts.as_object()) {
        vcon.extend(parts.clone());
    }
    serde_json::to_vec(&vcon).expect("JSON")
}

fn counts(parts: &Value, q: &Query) -> Examined {
    examine(&body(parts), false, vcon::Form::Unsigned, 1 << 20, q)
}

fn read(parts: &Value, q: &Query) -> Counts {
    match counts(parts, q) {
        Examined::Read(counts) => counts,
        other => panic!("not read: {other:?}"),
    }
}

fn analysis(body: &Value, encoding: &str) -> Value {
    json!({"analysis": [{"type": "transcript", "vendor": "example", "encoding": encoding, "body": body}]})
}

// Success.

#[test]
fn a_party_name_is_matched_under_parties() {
    let got = read(
        &json!({"parties": [{"name": "Alice Example"}]}),
        &query("alice", &json!({})),
    );
    assert_eq!(got.parties, 1, "one party field matched: {got:?}");
    assert!(got.is_hit(), "a hit");
}

#[test]
fn a_party_tel_is_matched_under_parties() {
    let got = read(
        &json!({"parties": [{"tel": "+12025550123"}]}),
        &query("5550123", &json!({})),
    );
    assert_eq!(got.parties, 1, "the tel matched: {got:?}");
}

#[test]
fn a_party_mailto_is_matched_under_parties() {
    let parties = json!({"parties": [{"mailto": "mailto:bob@example.com"}]});
    let got = read(&parties, &query("bob@example.com", &json!({})));
    assert_eq!(got.parties, 1, "the mailto matched: {got:?}");
}

#[test]
fn the_subject_is_matched_under_subject() {
    let got = read(
        &json!({"subject": "Billing dispute"}),
        &query("dispute", &json!({})),
    );
    assert_eq!(
        got,
        Counts {
            subject: 1,
            ..Counts::default()
        },
        "the subject only"
    );
}

#[test]
fn a_text_dialog_body_is_matched_under_dialog() {
    let dialog = json!({"dialog": [{"type": "text", "mediatype": "text/plain", "body": "the refund was sent", "encoding": "none"}]});
    let got = read(&dialog, &query("refund", &json!({})));
    assert_eq!(got.dialog, 1, "the dialog body: {got:?}");
}

#[test]
fn an_analysis_body_without_encoding_is_matched_under_analysis() {
    let got = read(
        &analysis(&json!("a refund was promised"), "none"),
        &query("promised", &json!({})),
    );
    assert_eq!(got.analysis, 1, "the analysis body: {got:?}");
}

#[test]
fn a_json_encoded_analysis_string_has_its_string_values_matched() {
    let inner =
        json!({"transcript": {"text": "We hear arguments next", "speaker": "chief"}}).to_string();
    let got = read(
        &analysis(&json!(inner), "json"),
        &query("arguments", &json!({})),
    );
    assert_eq!(
        got.analysis, 1,
        "the transcript text inside the JSON string: {got:?}"
    );
}

#[test]
fn an_analysis_object_body_has_its_string_values_matched() {
    let body = json!({"segments": [{"text": "first"}, {"text": "the second refund"}]});
    let got = read(&analysis(&body, "json"), &query("refund", &json!({})));
    assert_eq!(got.analysis, 1, "one string value matched: {got:?}");
}

#[test]
fn insensitive_matching_lowers_unicode_on_both_sides() {
    let got = read(
        &json!({"subject": "École Primaire"}),
        &query("ÉCOLE", &json!({})),
    );
    assert_eq!(got.subject, 1, "É and é match: {got:?}");
}

#[test]
fn the_parts_asked_for_are_the_only_parts_matched() {
    let parts = json!({"subject": "refund", "parties": [{"name": "refund desk"}]});
    let got = read(&parts, &query("refund", &json!({"parts": ["subject"]})));
    assert_eq!(
        got,
        Counts {
            subject: 1,
            ..Counts::default()
        },
        "parties not matched"
    );
}

#[test]
fn a_regular_expression_matches() {
    let q = query("ref(und|unded)", &json!({"match": "regex"}));
    let got = read(&json!({"subject": "Refunded twice"}), &q);
    assert_eq!(
        got.subject, 1,
        "the regex matched case-insensitively: {got:?}"
    );
}

#[test]
fn a_signed_vcons_payload_is_matched() {
    let payload = URL_SAFE_NO_PAD.encode(body(&json!({"subject": "signed refund"})));
    let jws = json!({"payload": payload, "signatures": [{"protected": "e30", "signature": "AA"}]});
    let stored = serde_json::to_vec(&jws).expect("JSON");
    let got = examine(
        &stored,
        false,
        vcon::Form::Signed,
        1 << 20,
        &query("refund", &json!({})),
    );
    assert_eq!(
        got,
        Examined::Read(Counts {
            subject: 1,
            ..Counts::default()
        }),
        "the payload"
    );
}

#[test]
fn a_gzipped_body_is_inflated_and_matched() {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&body(&json!({"subject": "zipped refund"})))
        .expect("gzip");
    let stored = gz.finish().expect("gzip");
    let got = examine(
        &stored,
        true,
        vcon::Form::Unsigned,
        1 << 20,
        &query("refund", &json!({})),
    );
    assert_eq!(
        got,
        Examined::Read(Counts {
            subject: 1,
            ..Counts::default()
        }),
        "inflated"
    );
}

#[test]
fn a_request_with_every_field_is_read() {
    let q = Query::from_json(
        &json!({"text": " refund ", "match": "substring", "case": "sensitive",
                "parts": ["dialog", "analysis"], "since": "2026-11-01T00:00:00Z",
                "until": "2026-11-20T00:00:00Z", "scan": 50, "hits": 5, "cursor": null}),
        &settings(),
        NOW,
    )
    .expect("a query");
    assert_eq!((q.scan, q.hits), (50, 5), "the bounds asked");
    assert_eq!(q.until, datetime!(2026-11-20 0:00 UTC), "the end asked");
    assert!(q.is_match("a refund"), "the text is trimmed");
    assert!(!q.is_match("a Refund"), "case-sensitive");
    assert_eq!(
        q.parts,
        Parts {
            parties: false,
            subject: false,
            dialog: true,
            analysis: true
        },
        "parts"
    );
}

#[test]
fn a_request_without_until_ends_now_with_the_default_bounds() {
    let q = query("refund", &json!({}));
    assert_eq!(q.until, NOW, "now");
    assert_eq!((q.scan, q.hits), (1000, 100), "the defaults");
    assert_eq!(q.parts, Parts::ALL, "every part");
}

// Failure.

#[test]
fn a_request_without_since_is_refused() {
    assert!(refused(&json!({"text": "refund"})), "since is required");
}

#[test]
fn a_window_that_ends_before_it_starts_is_refused() {
    let body = asking("refund", &json!({"until": "2026-11-23T12:00:00Z"}));
    assert!(refused(&body), "until equal to since");
}

#[test]
fn a_window_longer_than_the_longest_is_refused() {
    let body = json!({"text": "refund", "since": "2025-01-01T00:00:00Z"});
    assert!(refused(&body), "over 31 days");
}

#[test]
fn an_empty_text_is_refused() {
    assert!(refused(&asking("   ", &json!({}))), "blank after trimming");
}

#[test]
fn a_text_longer_than_the_limit_is_refused() {
    assert!(
        refused(&asking(&"x".repeat(TEXT_LIMIT + 1), &json!({}))),
        "257 characters"
    );
    assert!(
        !refused(&asking(&"é".repeat(TEXT_LIMIT), &json!({}))),
        "256 characters, 512 bytes"
    );
}

#[test]
fn an_unknown_field_is_refused() {
    assert!(
        refused(&asking("refund", &json!({"limit": 5}))),
        "limit is the list's"
    );
}

#[test]
fn a_regular_expression_that_does_not_compile_is_refused() {
    assert!(
        refused(&asking("ref(", &json!({"match": "regex"}))),
        "unclosed group"
    );
}

#[test]
fn a_regular_expression_over_the_size_limit_is_refused() {
    let huge = "(?:a{1000}){1000}";
    assert!(
        refused(&asking(huge, &json!({"match": "regex"}))),
        "a million states"
    );
    assert!(
        !refused(&asking("(?:a{10}){10}", &json!({"match": "regex"}))),
        "a hundred"
    );
}

#[test]
fn bounds_outside_their_range_are_refused() {
    for extra in [
        json!({"scan": 0}),
        json!({"scan": 1001}),
        json!({"hits": 0}),
        json!({"hits": 101}),
    ] {
        assert!(refused(&asking("refund", &extra)), "{extra}");
    }
}

#[test]
fn a_bad_cursor_part_or_mode_is_refused() {
    for extra in [
        json!({"cursor": "nope"}),
        json!({"parts": ["links"]}),
        json!({"match": "glob"}),
        json!({"case": "upper"}),
        json!({"parts": []}),
    ] {
        assert!(refused(&asking("refund", &extra)), "{extra}");
    }
}

#[test]
fn a_body_that_is_not_an_object_is_refused() {
    for body in [json!("refund"), json!(["refund"]), json!(null)] {
        assert!(refused(&body), "{body}");
    }
}

// Edge.

#[test]
fn json_keys_are_never_matched() {
    let inner = json!({"text": "nothing here"}).to_string();
    let got = read(&analysis(&json!(inner), "json"), &query("text", &json!({})));
    assert!(!got.is_hit(), "the key `text` is not text: {got:?}");
}

#[test]
fn an_encrypted_vcon_is_not_read() {
    let jwe = br#"{"ciphertext": "refund", "protected": "e30", "iv": "AA", "tag": "AA"}"#;
    let got = examine(
        jwe,
        false,
        vcon::Form::Encrypted,
        1 << 20,
        &query("refund", &json!({})),
    );
    assert_eq!(got, Examined::Encrypted, "never decoded");
}

#[test]
fn a_base64url_text_body_is_decoded_and_matched() {
    let dialog = json!({"dialog": [{"type": "text", "mediatype": "text/plain", "encoding": "base64url",
                                    "body": URL_SAFE_NO_PAD.encode("a refund")}]});
    assert_eq!(
        read(&dialog, &query("refund", &json!({}))).dialog,
        1,
        "decoded text"
    );
}

#[test]
fn a_base64url_recording_is_never_matched() {
    let dialog = json!({"dialog": [{"type": "recording", "mediatype": "audio/x-wav", "encoding": "base64url",
                                    "body": URL_SAFE_NO_PAD.encode("refund refund")}]});
    assert!(
        !read(&dialog, &query("refund", &json!({}))).is_hit(),
        "audio is not text"
    );
}

#[test]
fn content_held_at_a_url_is_never_matched() {
    let dialog = json!({"dialog": [{"type": "recording", "mediatype": "audio/x-wav",
                                    "url": "https://example.com/refund.wav"}]});
    assert!(
        !read(&dialog, &query("refund", &json!({}))).is_hit(),
        "the url is not content"
    );
}

#[test]
fn a_redacted_reference_and_attachments_are_not_matched() {
    let parts = json!({"redacted": {"uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc47", "type": "refund"},
                       "attachments": [{"type": "tags", "encoding": "none", "body": "refund"}]});
    assert!(
        !read(&parts, &query("refund", &json!({}))).is_hit(),
        "neither is searched"
    );
}

#[test]
fn a_reference_to_a_redacted_string_is_not_text_that_matches() {
    let vcon = json!({
        "vcon": "0.5.0",
        "subject": "Closing account __REDACTED_REF_1 today",
        "parties": [{"name": "__REDACTED_REF_2"}, {"name": "__REDACTED_REF_3 said Bob"}],
        "dialog": [{"type": "text", "encoding": "none", "mediatype": "text/plain",
                    "body": "my number is __REDACTED_REF_1, thanks"}],
        "analysis": [{"type": "transcript", "vendor": "Example", "encoding": "json",
                      "body": {"text": "number __REDACTED_REF_1"}}],
        "redacted_strings": [
            {"ref": 1, "type": "FIN_ID_NUM", "orig": "293827344"},
            {"ref": 2, "type": "CONTACT_INFO"}
        ]
    });
    for word in [
        "REF_1",
        "FIN_ID_NUM",
        "293827344",
        "account  today",
        "REF_2",
    ] {
        assert!(
            !read(&vcon, &query(word, &json!({}))).is_hit(),
            "{word:?} is of a reference, of its entry or across one: not what was said"
        );
    }
    assert_eq!(
        read(&vcon, &query("account", &json!({}))),
        Counts {
            subject: 1,
            ..Counts::default()
        },
        "the text beside a reference is matched"
    );
    assert_eq!(
        read(&vcon, &query("number", &json!({}))),
        Counts {
            dialog: 1,
            analysis: 1,
            ..Counts::default()
        },
        "in a text body and in a JSON body"
    );
    assert_eq!(
        read(&vcon, &query("REF_3", &json!({}))),
        Counts {
            parties: 1,
            ..Counts::default()
        },
        "a reference with no entry is what was said, and is matched"
    );
    let mut legacy = vcon;
    legacy["vcon"] = json!("0.4.0");
    assert!(
        read(&legacy, &query("REF_1", &json!({}))).is_hit(),
        "core-04 has no redacted strings: the text is matched as written"
    );
}

#[test]
fn a_body_larger_than_the_limit_is_too_large() {
    let stored = body(&json!({"subject": "refund"}));
    let limit = u64::try_from(stored.len() - 1).expect("small");
    let got = examine(
        &stored,
        false,
        vcon::Form::Unsigned,
        limit,
        &query("refund", &json!({})),
    );
    assert_eq!(got, Examined::TooLarge, "one byte over");
}

#[test]
fn a_gzipped_body_that_inflates_past_the_limit_is_too_large() {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&body(&json!({"subject": "x".repeat(10_000)})))
        .expect("gzip");
    let stored = gz.finish().expect("gzip");
    let got = examine(
        &stored,
        true,
        vcon::Form::Unsigned,
        5000,
        &query("x", &json!({})),
    );
    assert_eq!(got, Examined::TooLarge, "inflated past 5000");
}

#[test]
fn a_body_that_is_not_a_vcon_object_is_not_json() {
    for stored in [&b"not json"[..], b"[1,2]", b"\"refund\""] {
        let got = examine(
            stored,
            false,
            vcon::Form::Unsigned,
            1 << 20,
            &query("refund", &json!({})),
        );
        assert_eq!(got, Examined::NotJson, "{stored:?}");
    }
}

#[test]
fn sensitive_matching_tells_case_apart() {
    let q = query("Refund", &json!({"case": "sensitive"}));
    assert!(
        !read(&json!({"subject": "refund"}), &q).is_hit(),
        "lower case differs"
    );
    assert!(
        read(&json!({"subject": "Refund"}), &q).is_hit(),
        "same case matches"
    );
}

#[test]
fn a_window_of_exactly_the_longest_is_taken() {
    let body = json!({"text": "refund", "since": "2026-10-24T12:00:00Z"});
    assert!(!refused(&body), "31 days to the second");
    let body = json!({"text": "refund", "since": "2026-10-24T11:59:59Z"});
    assert!(refused(&body), "one second more");
}

#[test]
fn matching_counts_each_field_once() {
    let parties = json!({"parties": [{"name": "refund refund"}, {"name": "x", "tel": "refund"}]});
    assert_eq!(
        read(&parties, &query("refund", &json!({}))).parties,
        2,
        "two fields"
    );
}

// The gate.

fn key(n: u8) -> KeyId {
    KeyId([n; 8])
}

fn tenant(n: u8) -> TenantId {
    TenantId([n; 16])
}

#[test]
fn a_key_makes_its_minutes_calls_and_then_is_limited() {
    let (gate, now, s) = (Gate::default(), Instant::now(), settings());
    for call in 0..s.per_key {
        assert!(gate.take(key(1), tenant(1), &s, now).is_ok(), "call {call}");
    }
    match gate.take(key(1), tenant(1), &s, now + Duration::from_secs(20)) {
        Err(Refused::Limited { retry, first }) => {
            assert_eq!(retry, Duration::from_secs(40), "the minute's rest");
            assert!(first, "the first refusal is recorded");
        }
        other => panic!("not limited: {other:?}"),
    }
    assert_eq!(
        gate.take(key(1), tenant(1), &s, now + Duration::from_secs(21))
            .map(drop),
        Err(Refused::Limited {
            retry: Duration::from_secs(39),
            first: false
        }),
        "the second is counted"
    );
    assert!(
        gate.take(key(2), tenant(1), &s, now).is_ok(),
        "another key is not limited"
    );
    assert!(
        gate.take(key(1), tenant(1), &s, now + Duration::from_secs(60))
            .is_ok(),
        "a new minute"
    );
}

#[test]
fn a_tenants_keys_share_the_tenants_minute() {
    let (gate, now) = (Gate::default(), Instant::now());
    let s = Settings {
        per_key: 10,
        per_tenant: 3,
        ..settings()
    };
    for n in 0..3 {
        assert!(gate.take(key(n), tenant(1), &s, now).is_ok(), "key {n}");
    }
    assert!(
        matches!(
            gate.take(key(9), tenant(1), &s, now),
            Err(Refused::Limited { .. })
        ),
        "the tenant's fourth"
    );
    assert!(
        gate.take(key(9), tenant(2), &s, now).is_ok(),
        "another tenant"
    );
}

#[test]
fn a_tenant_runs_one_search_and_the_server_its_limit() {
    let (gate, now) = (Gate::default(), Instant::now());
    let s = Settings {
        concurrent: 2,
        ..settings()
    };
    let first = gate.take(key(1), tenant(1), &s, now).expect("a place");
    assert_eq!(
        gate.take(key(2), tenant(1), &s, now).map(drop),
        Err(Refused::Busy),
        "the tenant's one"
    );
    let second = gate
        .take(key(3), tenant(2), &s, now)
        .expect("another tenant");
    assert_eq!(
        gate.take(key(4), tenant(3), &s, now).map(drop),
        Err(Refused::Busy),
        "the server's two"
    );
    drop(first);
    assert!(
        gate.take(key(2), tenant(1), &s, now).is_ok(),
        "freed when dropped"
    );
    drop(second);
}

#[test]
fn a_busy_refusal_does_not_spend_a_call() {
    let (gate, now) = (Gate::default(), Instant::now());
    let s = Settings {
        per_key: 1,
        ..settings()
    };
    let held = gate.take(key(1), tenant(1), &s, now).expect("a place");
    assert_eq!(
        gate.take(key(2), tenant(1), &s, now).map(drop),
        Err(Refused::Busy),
        "busy"
    );
    drop(held);
    assert!(
        gate.take(key(2), tenant(1), &s, now).is_ok(),
        "key 2 still has its call"
    );
}
