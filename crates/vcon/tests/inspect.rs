// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `inspect` through the crate's public API only.

use std::collections::BTreeSet;
use std::io::Write;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Value, json};
use uuid::Uuid;
use vcon::Form;
use vcon::read::{Limits, Rejection};

/// `vcon::read::inspect` for the vCons here, most with no `vcon` member as
/// a producer of 0.4.0 wrote them: the caller allows that
/// ([`vcon::rules::Allow::unversioned`]), which `inspect` alone does not.
fn inspect(
    body: &[u8],
    content_type: Option<&str>,
    limits: &Limits,
    supported: &BTreeSet<String>,
) -> Result<vcon::read::Inspection, Rejection> {
    let unversioned = vcon::rules::Allow::default().with_unversioned(true);
    vcon::read::inspect_allowing(body, content_type, limits, supported, unversioned)
}

const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const LIMITS: Limits = Limits::new(1 << 20);

fn gz(bytes: &[u8]) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::default());
    e.write_all(bytes).expect("compress");
    e.finish().expect("finish")
}

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn unsigned() -> Value {
    json!({"uuid": ID, "created_at": "2026-10-23T00:00:00Z", "parties": []})
}

/// The members every Signature Object carries: `alg`, a chain and a
/// signature. Nothing here verifies one, so they are placeholders.
fn signature(uuid: Option<&str>) -> Value {
    let mut header = json!({"alg": "RS256", "x5c": ["Yw=="]});
    if let Some(uuid) = uuid {
        header["uuid"] = json!(uuid);
    }
    json!({"header": header, "signature": "cw"})
}

fn sign(inner: &[u8]) -> Value {
    json!({"payload": b64(inner), "signatures": [signature(Some(ID))]})
}

/// A JWE with the members core-05 6.3 lists, `enc` in `unprotected` and
/// `alg` in the recipient's header.
fn encrypted() -> Value {
    json!({
        "unprotected": {"uuid": ID, "enc": "A256CBC-HS512"},
        "recipients": [{"header": {"alg": "RSA-OAEP"}, "encrypted_key": "aw"}],
        "iv": "aXY",
        "ciphertext": "Y3Q",
        "tag": "dGFn",
    })
}

/// What `inspect` found, as its fields, which a test outside the crate can
/// read but not build.
fn run(body: &[u8]) -> Result<(Form, bool, Uuid), Rejection> {
    inspect(body, None, &LIMITS, &BTreeSet::new()).map(|i| (i.form, i.gzip, i.uuid))
}

fn ok(form: Form, gzip: bool) -> Result<(Form, bool, Uuid), Rejection> {
    Ok((form, gzip, ID.parse().expect("test uuid")))
}

#[test]
fn reads_each_form() {
    let text = unsigned().to_string();
    assert_eq!(
        run(text.as_bytes()),
        ok(Form::Unsigned, false),
        "plain JSON with a uuid and created_at is an unsigned vCon"
    );
    assert_eq!(
        run(&gz(text.as_bytes())),
        ok(Form::Unsigned, true),
        "gzip is found from the magic number and changes only the gzip flag"
    );
    assert_eq!(
        run(sign(text.as_bytes()).to_string().as_bytes()),
        ok(Form::Signed, false),
        "a JWS whose payload is that vCon is the signed form, with its uuid"
    );
    assert_eq!(
        run(encrypted().to_string().as_bytes()),
        ok(Form::Encrypted, false),
        "a JWE is the encrypted form, identified by its unprotected uuid"
    );
}

#[test]
fn reads_the_ietf_examples() {
    assert_eq!(
        run(include_bytes!("fixtures/ietf/ab_call_ext_rec.vcon")),
        ok(Form::Unsigned, false),
        "core-04 A.4"
    );
    // The uuid core-05 gives its examples B.4, B.6 and B.7.
    let id = "01a16b86-96e7-80a8-b9a2-279e0d16bc46"
        .parse()
        .expect("the draft's uuid");
    let cases: [(&[u8], Form); 2] = [
        (
            include_bytes!("fixtures/ietf/core-05/ab_call_ext_rec_signed.vcon"),
            Form::Signed,
        ),
        (
            include_bytes!("fixtures/ietf/core-05/ab_call_ext_rec_encrypted.vcon"),
            Form::Encrypted,
        ),
    ];
    for (body, form) in cases {
        assert_eq!(run(body), Ok((form, false, id)), "core-05, {form:?}");
    }
}

/// The signed and the encrypted example of core-04 repeat header
/// parameters with one value: `alg` and `x5c` in both headers of A.6's
/// signature, `enc` in all three headers of A.7. Core-05 Appendix A.1 lets
/// a reader take such a 0.4.0 vCon, and this reader takes the signed one,
/// which says its version. The encrypted one does not, so it is held to
/// core-05 6.3 and refused.
#[test]
fn reads_the_core_04_examples_that_repeat_a_header_parameter() {
    assert_eq!(
        run(include_bytes!("fixtures/ietf/ab_call_ext_rec_signed.vcon")),
        ok(Form::Signed, false),
        "core-04 A.6, a signed 0.4.0 vCon"
    );
    let a7: &[u8] = include_bytes!("fixtures/ietf/ab_call_ext_rec_encrypted.vcon");
    assert_eq!(
        run(a7),
        Err(Rejection::RepeatedHeaderParameter),
        "core-04 A.7, whose version cannot be read"
    );
}

/// A call as sipnab 0.5.292 signs it (fixtures/sipnab/README.md): a vCon
/// that says it is 0.4.0, in a JWS whose protected header holds `alg`
/// alone, with `x5c` and `uuid` in `header`.
#[test]
fn reads_a_vcon_signed_by_sipnab() {
    let body = include_bytes!("fixtures/sipnab/call_signed.vcon");
    let jws: Value = serde_json::from_slice(body).expect("JSON");
    let entry = &jws["signatures"][0];
    let payload = URL_SAFE_NO_PAD
        .decode(jws["payload"].as_str().expect("a payload"))
        .expect("base64url");
    let inner: Value = serde_json::from_slice(&payload).expect("the vCon");
    assert_eq!(inner["vcon"], "0.4.0", "sipnab writes syntax 0.4.0");
    assert_eq!(
        URL_SAFE_NO_PAD
            .decode(entry["protected"].as_str().expect("protected"))
            .expect("base64url"),
        br#"{"alg":"RS256"}"#,
        "alg is in the protected header alone"
    );
    assert_eq!(
        entry["header"]
            .as_object()
            .expect("a header")
            .keys()
            .collect::<Vec<_>>(),
        ["uuid", "x5c"],
        "the chain and the uuid are in header, and alg is not"
    );
    let found = inspect(body, Some("application/vcon"), &LIMITS, &BTreeSet::new())
        .expect("a vCon signed by sipnab is taken");
    assert_eq!(found.form, Form::Signed, "its form");
    assert_eq!(
        Some(found.uuid.to_string().as_str()),
        inner["uuid"].as_str(),
        "its uuid is the vCon's"
    );
}

/// Each defect of a signed or encrypted vCon has its own refusal, read
/// through the public API as a caller reads it. The signed vCon says it
/// is 0.5.0, so the rules are those of core-05.
#[test]
fn refuses_jose_members_and_headers_outside_the_profile() {
    let mut vcon = unsigned();
    vcon["vcon"] = json!("0.5.0");
    let text = vcon.to_string();
    let jws = |entry: Value| {
        json!({"payload": b64(text.as_bytes()), "signatures": [entry]})
            .to_string()
            .into_bytes()
    };
    let jwe = |member: &str, value: Value| {
        let mut body = encrypted();
        body[member] = value;
        body.to_string().into_bytes()
    };
    let cases = [
        (
            "no x5c or x5u",
            jws(json!({"header": {"alg": "RS256", "uuid": ID}, "signature": "cw"})),
            Rejection::MissingChain,
        ),
        (
            "x5u over http",
            jws(json!({
                "header": {"alg": "RS256", "x5u": "http://example.com/chain.pem"},
                "signature": "cw"
            })),
            Rejection::BadChain,
        ),
        (
            "no alg",
            jws(json!({"header": {"x5c": ["Yw=="]}, "signature": "cw"})),
            Rejection::MissingAlgorithm,
        ),
        (
            "alg none",
            jws(json!({"header": {"alg": "none", "x5c": ["Yw=="]}, "signature": "cw"})),
            Rejection::AlgNone,
        ),
        (
            "alg in both headers",
            jws(json!({
                "header": {"alg": "RS256", "x5c": ["Yw=="]},
                "protected": b64(br#"{"alg":"RS256"}"#),
                "signature": "cw"
            })),
            Rejection::RepeatedHeaderParameter,
        ),
        (
            "no header",
            jws(json!({"protected": b64(br#"{"alg":"RS256"}"#), "signature": "cw"})),
            Rejection::BadJws,
        ),
        (
            "no signature",
            jws(json!({"header": {"alg": "RS256", "x5c": ["Yw=="]}})),
            Rejection::BadJws,
        ),
        (
            "an empty protected header that is present",
            jws(json!({
                "header": {"alg": "RS256", "x5c": ["Yw=="]},
                "protected": b64(b"{}"),
                "signature": "cw"
            })),
            Rejection::BadJws,
        ),
        (
            "no enc",
            jwe("unprotected", json!({"uuid": ID})),
            Rejection::MissingAlgorithm,
        ),
        (
            "no alg for the recipient",
            jwe("recipients", json!([{"encrypted_key": "aw"}])),
            Rejection::MissingAlgorithm,
        ),
        (
            "enc in two headers with two values",
            jwe("protected", json!(b64(br#"{"enc":"A256GCM"}"#))),
            Rejection::RepeatedHeaderParameter,
        ),
        ("no tag", jwe("tag", Value::Null), Rejection::BadJwe),
        (
            "no recipient",
            jwe("recipients", json!([])),
            Rejection::BadJwe,
        ),
    ];
    for (what, body, expected) in cases {
        assert_eq!(run(&body), Err(expected), "{what}");
    }
}

/// A body stored by a release that did not check the headers is still
/// read: only `inspect`, which decides what is stored, refuses it.
#[test]
fn a_stored_signed_vcon_outside_the_profile_is_still_read() {
    let inner = json!({
        "uuid": ID,
        "created_at": "2026-10-23T00:00:00Z",
        "subject": "kept",
        "dialog": [{"type": "recording", "mediatype": "audio/wav"}],
        "analysis": [{"vendor": "example", "dialog": 0}],
    });
    let stored = json!({
        "payload": b64(inner.to_string().as_bytes()),
        "signatures": [{"header": {"alg": "none"}, "protected": "", "signature": ""}],
    })
    .to_string();
    assert_eq!(
        run(stored.as_bytes()),
        Err(Rejection::MissingChain),
        "inspect refuses the body today"
    );
    let fields = vcon::read::fields(stored.as_bytes(), &LIMITS)
        .expect("fields reads a stored body")
        .expect("a signed vCon has fields");
    assert_eq!(
        fields.subject.as_deref(),
        Some("kept"),
        "its fields are read from the payload"
    );
    assert_eq!(
        vcon::read::sourcing(stored.as_bytes(), &LIMITS),
        Ok(vcon::read::Sourcing::Sourced),
        "its analysis is judged"
    );
    assert_eq!(
        vcon::read::voice(stored.as_bytes(), &LIMITS),
        Ok(vcon::read::Voice::Unspecified),
        "its recordings are judged"
    );
}

/// Every example of the two drafts keeps the rules of its own draft: the
/// examples of core-04, which name no version, and those of core-05. The
/// encrypted example of core-04 is not here: its version cannot be read,
/// and it is refused by core-05 6.3.
#[test]
fn every_example_of_both_drafts_is_taken() {
    let examples: [(&str, &[u8], Form); 10] = [
        (
            "core-04, unsigned",
            include_bytes!("fixtures/ietf/ab_call_ext_rec.vcon"),
            Form::Unsigned,
        ),
        (
            "core-04, redacted",
            include_bytes!("fixtures/ietf/ab_call_ext_rec_redacted.vcon"),
            Form::Unsigned,
        ),
        (
            "core-04, amended",
            include_bytes!("fixtures/ietf/ab_call_ext_rec_amended.vcon"),
            Form::Unsigned,
        ),
        (
            "core-04, signed",
            include_bytes!("fixtures/ietf/ab_call_ext_rec_signed.vcon"),
            Form::Signed,
        ),
        (
            "core-05, unsigned",
            include_bytes!("fixtures/ietf/core-05/ab_call_ext_rec.vcon"),
            Form::Unsigned,
        ),
        (
            "core-05, inline recording",
            include_bytes!("fixtures/ietf/core-05/ab_call_int_rec.vcon"),
            Form::Unsigned,
        ),
        (
            "core-05, redacted",
            include_bytes!("fixtures/ietf/core-05/ab_call_ext_rec_redacted.vcon"),
            Form::Unsigned,
        ),
        (
            "core-05, amended",
            include_bytes!("fixtures/ietf/core-05/ab_call_ext_rec_amended.vcon"),
            Form::Unsigned,
        ),
        (
            "core-05, signed",
            include_bytes!("fixtures/ietf/core-05/ab_call_ext_rec_signed.vcon"),
            Form::Signed,
        ),
        (
            "core-05, encrypted",
            include_bytes!("fixtures/ietf/core-05/ab_call_ext_rec_encrypted.vcon"),
            Form::Encrypted,
        ),
    ];
    for (what, body, form) in examples {
        assert_eq!(
            run(body).map(|(form, _, _)| form),
            Ok(form),
            "the draft's own example is taken: {what}"
        );
    }
}

#[test]
fn the_media_type_and_supported_list_are_used() {
    let text = unsigned().to_string();
    assert_eq!(
        inspect(
            text.as_bytes(),
            Some("application/vcon+gzip"),
            &LIMITS,
            &BTreeSet::new()
        ),
        Err(Rejection::BadGzip),
        "the gzip media type makes plain JSON a bad gzip stream"
    );
    let mut critical = unsigned();
    critical["critical"] = json!(["x"]);
    let critical = critical.to_string();
    assert_eq!(
        run(critical.as_bytes()),
        Err(Rejection::UnsupportedCritical(vec!["x".to_owned()])),
        "an extension in critical is refused when the caller does not support it"
    );
    let supported = BTreeSet::from(["x".to_owned()]);
    assert_eq!(
        inspect(critical.as_bytes(), None, &LIMITS, &supported).map(|i| (i.form, i.gzip, i.uuid)),
        ok(Form::Unsigned, false),
        "an extension in critical is accepted when the caller supports it"
    );
}

#[test]
fn a_vcon_is_held_to_the_rules_of_the_version_it_names() {
    let rule = |vcon: &Value| match run(vcon.to_string().as_bytes()) {
        Err(Rejection::Rule(broken)) => Some((broken.rule, broken.at.to_string())),
        _ => None,
    };
    let mut vcon = unsigned();
    vcon["dialog"] = json!([{
        "type": "recording", "start": "2026-10-23T00:00:00Z", "parties": 0, "originator": 0
    }]);
    vcon["parties"] = json!([{"name": "Alice"}]);
    assert_eq!(
        run(vcon.to_string().as_bytes()),
        ok(Form::Unsigned, false),
        "with no vcon member, where that is allowed, it is taken: it keeps the rules of 0.4.0"
    );
    vcon["vcon"] = json!("0.4.0");
    assert_eq!(
        run(vcon.to_string().as_bytes()),
        ok(Form::Unsigned, false),
        "named 0.4.0 it is held to core-04, which has an originator in a dialog"
    );
    vcon["vcon"] = json!("0.5.0");
    assert_eq!(
        rule(&vcon),
        Some(("4.1.10-session-must", "/sessions".to_owned())),
        "named 0.5.0 it is held to core-05, where a dialog needs a session"
    );
    vcon["sessions"] = json!([{"originator": 0, "dialog": [0]}]);
    assert_eq!(
        rule(&vcon),
        Some(("4.5-removed-originator", "/dialog/0/originator".to_owned())),
        "core-05 moved the originator to the session"
    );
    vcon["dialog"][0]
        .as_object_mut()
        .expect("a dialog")
        .remove("originator");
    assert_eq!(
        run(vcon.to_string().as_bytes()),
        ok(Form::Unsigned, false),
        "and takes the vCon once it is written as core-05 has it"
    );
    vcon["created_at"] = json!("23 October 2026");
    assert_eq!(
        rule(&vcon),
        Some(("4.1.5-date", "/created_at".to_owned())),
        "created_at is an RFC 3339 date and time"
    );
    vcon["created_at"] = json!("2026-10-23T00:00:00Z");
    vcon["vcon"] = json!("0.3.0");
    assert_eq!(
        rule(&vcon),
        Some(("4.1.1-value", "/vcon".to_owned())),
        "a version that is neither 0.4.0 nor 0.5.0 is refused"
    );
    let signed = sign(vcon.to_string().as_bytes()).to_string();
    assert!(
        matches!(
            run(signed.as_bytes()),
            Err(Rejection::Rule(broken)) if broken.rule == "4.1.1-value"
        ),
        "the vCon inside a signed one is held to the same rules"
    );
}

#[test]
fn the_body_and_every_payload_share_one_inflation_budget() {
    let mut padded = unsigned();
    padded["subject"] = json!(" ".repeat(3000));
    let padded = padded.to_string();
    let signed = json!({"payload": b64(&gz(padded.as_bytes())), "signatures": [signature(None)]})
        .to_string();
    let body = gz(signed.as_bytes());
    let total = (padded.len() + signed.len()) as u64;
    assert_eq!(
        inspect(&body, None, &Limits::new(total), &BTreeSet::new())
            .map(|i| (i.form, i.gzip, i.uuid)),
        ok(Form::Signed, true),
        "a limit of the body's and the payload's inflated sizes together is enough"
    );
    assert_eq!(
        inspect(&body, None, &Limits::new(total - 1), &BTreeSet::new()),
        Err(Rejection::TooLarge),
        "one byte less is not: the body and the payload draw on one budget"
    );
}

#[test]
fn a_vcon_with_no_vcon_member_is_refused_unless_the_caller_allows_it() {
    let body = unsigned().to_string();
    let strict = vcon::read::inspect(body.as_bytes(), None, &LIMITS, &BTreeSet::new());
    assert!(
        matches!(&strict, Err(Rejection::Rule(broken)) if broken.rule == "4.1.1-present"),
        "inspect refuses it for rule 4.1.1-present: {strict:?}"
    );
    let taken = inspect(body.as_bytes(), None, &LIMITS, &BTreeSet::new()).expect("allowed");
    assert!(
        taken
            .warnings
            .iter()
            .any(|warning| warning.rule == "4.1.1-present"),
        "taken where allowed, with a warning for the rule: {:?}",
        taken.warnings
    );
}

/// The advice of chapter 6 of core-05, on the headers and the media type,
/// that `body` is given: each with its place.
fn advice(body: &[u8], content_type: Option<&str>) -> Vec<String> {
    inspect(body, content_type, &LIMITS, &BTreeSet::new())
        .expect("a vCon that is taken")
        .warnings
        .iter()
        .filter(|warning| warning.rule.starts_with("6."))
        .map(|warning| format!("{} {}", warning.rule, warning.at))
        .collect()
}

/// An unsigned vCon that names `version`.
fn versioned(version: &str) -> Value {
    let mut vcon = unsigned();
    vcon["vcon"] = json!(version);
    vcon
}

#[test]
fn a_signature_is_advised_of_what_core_05_asks_and_it_leaves_out() {
    const ALG: &str = "6.2.2-should-protected-alg /signatures/0/protected";
    let good = json!({
        "protected": b64(br#"{"alg":"RS256"}"#),
        "header": {"x5c": ["Yw=="], "uuid": ID},
        "signature": "cw",
    });
    let es256 = json!({
        "protected": b64(br#"{"alg":"ES256"}"#),
        "header": {"x5c": ["Yw=="]},
        "signature": "cw",
    });
    let cases: [(&str, Value, &[&str]); 6] = [
        ("0.5.0", json!([good]), &[]),
        ("0.5.0", json!([signature(Some(ID))]), &[ALG]),
        (
            "0.5.0",
            json!([es256]),
            &[
                "6.2.2-should-rs256 /signatures/0/header/alg",
                "6.2.2-should-uuid /signatures/0/header/uuid",
            ],
        ),
        (
            "0.5.0",
            json!([good, es256, es256]),
            &[
                "6.2.2-should-rs256 /signatures/1/header/alg",
                "6.2.2-should-uuid /signatures/1/header/uuid",
            ],
        ),
        ("0.4.0", json!([good]), &[]),
        ("0.4.0", json!([es256]), &[]),
    ];
    for (version, signatures, expected) in cases {
        let payload = b64(versioned(version).to_string().as_bytes());
        let body = json!({"payload": payload, "signatures": signatures}).to_string();
        assert_eq!(
            advice(body.as_bytes(), None),
            expected,
            "each advice once, at its first place, and none for 0.4.0: {version}, {signatures}"
        );
    }
}

#[test]
fn an_encrypted_vcon_is_advised_of_what_core_05_asks_and_it_leaves_out() {
    const CTY: &str = "6.3.1-should-cty /unprotected/cty";
    let with = |unprotected: Value| {
        let mut jwe = encrypted();
        for (name, value) in unprotected.as_object().expect("an object") {
            jwe["unprotected"][name] = value.clone();
        }
        jwe
    };
    let vcon = json!({"cty": "application/vcon"});
    let mut protected = encrypted();
    protected["protected"] = json!(b64(br#"{"cty":"application/vcon"}"#));
    let mut others = with(vcon.clone());
    others["recipients"] = json!([
        {"header": {"alg": "RSA-OAEP"}, "encrypted_key": "aw"},
        {"header": {"alg": "RSA-OAEP-256"}, "encrypted_key": "aw"},
        {"header": {"alg": "ECDH-ES"}, "encrypted_key": "aw"},
    ]);
    let mut shared = with(json!({"cty": "application/vcon", "alg": "RSA-OAEP"}));
    shared["recipients"] = json!([{"encrypted_key": "aw"}]);
    let cases: [(Value, &[&str]); 8] = [
        (with(vcon), &[]),
        (with(json!({"cty": "application/vcon+gzip"})), &[]),
        (protected, &[]),
        (shared, &[]),
        (encrypted(), &[CTY]),
        (with(json!({"cty": "application/json"})), &[CTY]),
        (
            with(json!({"cty": "application/vcon", "enc": "A256GCM"})),
            &["6.3.1-should-enc /unprotected/enc"],
        ),
        (others, &["6.3.3-should-rsa-oaep /recipients/1/header/alg"]),
    ];
    for (jwe, expected) in cases {
        assert_eq!(
            advice(jwe.to_string().as_bytes(), None),
            expected,
            "each advice once, at its first place: {jwe}"
        );
    }
}

#[test]
fn a_gzipped_vcon_of_0_5_0_under_another_media_type_is_advised() {
    let plain = |version: &str| versioned(version).to_string().into_bytes();
    let (new, old) = (gz(&plain("0.5.0")), gz(&plain("0.4.0")));
    let advised = ["6.4-should-gzip-type "];
    let none: [&str; 0] = [];
    assert_eq!(advice(&new, Some("application/vcon")), advised, "not named");
    for (body, content_type, what) in [
        (&new, None, "no media type is given"),
        (&new, Some("application/vcon+gzip"), "it is named"),
        (&new, Some("Application/VCON+gzip; v=1"), "in any case"),
        (&old, Some("application/vcon"), "core-04 does not ask it"),
        (&plain("0.5.0"), Some("application/vcon"), "it is no gzip"),
    ] {
        assert_eq!(advice(body, content_type), none, "{what}");
    }
}

/// RFC 7516, section 7.2.1: an empty protected header has no `protected`.
#[test]
fn an_encrypted_vcon_with_an_empty_protected_header_is_refused() {
    let mut jwe = encrypted();
    jwe["protected"] = json!(b64(b"{}"));
    assert_eq!(
        run(jwe.to_string().as_bytes()),
        Err(Rejection::BadJwe),
        "the member is there for nothing"
    );
}

#[test]
fn the_files_a_vcon_refers_to_are_listed_through_its_signature() {
    let mut vcon = versioned("0.5.0");
    vcon["attachments"] = json!([{"url": "https://example.com/a"}]);
    let text = vcon.to_string();
    let signed = sign(text.as_bytes()).to_string();
    let listed = |body: &[u8]| {
        vcon::read::references(body, &LIMITS, vcon::rules::Version::V0_5_0)
            .expect("a vCon")
            .map(|found| {
                found
                    .iter()
                    .map(|file| (file.url().to_owned(), file.at().to_string()))
                    .collect::<Vec<_>>()
            })
    };
    let one = vec![(
        "https://example.com/a".to_owned(),
        "/attachments/0/url".to_owned(),
    )];
    assert_eq!(listed(text.as_bytes()), Some(one.clone()), "unsigned");
    assert_eq!(listed(&gz(text.as_bytes())), Some(one.clone()), "gzipped");
    assert_eq!(listed(signed.as_bytes()), Some(one), "signed");
    assert_eq!(
        listed(encrypted().to_string().as_bytes()),
        None,
        "of an encrypted one nothing is known, which is not that it has none"
    );
}
