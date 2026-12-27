// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The members and headers of a signed or encrypted vCon over HTTPS
//! (website/content/docs/storing-vcons.md): a body outside the rules of
//! its version of the vCon core draft is refused 422 with its own problem
//! type and nothing is kept; what sipnab signs, and the draft's own
//! examples, are stored; and a body stored before the rules were checked
//! is read back as it was.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

use super::tests::pipeline::{Server, problem, server};
use crate::access::Scope;
use crate::store::Caller as StoreCaller;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
/// The encrypted example of core-05, Appendix B.7.
const ENCRYPTED_05: &[u8] =
    include_bytes!("../../../vcon/tests/fixtures/ietf/core-05/ab_call_ext_rec_encrypted.vcon");
/// An `x5u` that is not over https.
const PLAIN_URL: &str = "http://example.com/chain.pem";

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// An unsigned vCon of `uuid` that says it is written in `version`, or
/// does not say.
fn vcon(uuid: &str, version: Option<&str>) -> Value {
    let mut vcon = json!({"uuid": uuid, "created_at": "2026-10-23T12:00:00Z", "parties": []});
    if let Some(version) = version {
        vcon["vcon"] = json!(version);
    }
    vcon
}

/// A JWS whose payload is the vCon of `uuid` and `version` and whose one
/// Signature Object is `entry`.
fn jws_of(uuid: &str, version: Option<&str>, entry: Value) -> Vec<u8> {
    json!({
        "payload": b64(vcon(uuid, version).to_string().as_bytes()),
        "signatures": [entry],
    })
    .to_string()
    .into_bytes()
}

fn jws(version: Option<&str>, entry: Value) -> Vec<u8> {
    jws_of(UUID, version, entry)
}

/// A Signature Object both versions of the draft take: `alg` in the
/// protected header, the chain in `header`.
fn signature() -> Value {
    json!({
        "header": {"x5c": ["Yw=="], "uuid": UUID},
        "protected": b64(br#"{"alg":"RS256"}"#),
        "signature": "cw",
    })
}

/// `signature()` with `member` set to `value`, or removed for null.
fn signature_with(member: &str, value: Value) -> Value {
    let mut entry = signature();
    let object = entry.as_object_mut().expect("an object");
    if value.is_null() {
        object.remove(member);
    } else {
        object.insert(member.to_owned(), value);
    }
    entry
}

/// An encrypted vCon as core-04 5.3 lays it out and sipnab writes it:
/// `enc` in `unprotected`, `alg` in the recipient's header.
fn jwe() -> Value {
    json!({
        "unprotected": {"cty": "application/vcon", "enc": "A256CBC-HS512", "uuid": UUID},
        "recipients": [{"header": {"alg": "RSA-OAEP"}, "encrypted_key": "aw"}],
        "iv": "aXY",
        "ciphertext": "Y3Q",
        "tag": "dGFn",
    })
}

fn jwe_with(member: &str, value: Value) -> Vec<u8> {
    let mut body = jwe();
    let object = body.as_object_mut().expect("an object");
    if value.is_null() {
        object.remove(member);
    } else {
        object.insert(member.to_owned(), value);
    }
    body.to_string().into_bytes()
}

async fn post(s: &Server, token: &str, body: Vec<u8>) -> reqwest::Response {
    s.client()
        .post(s.url("/vcons"))
        .bearer_auth(token)
        .header("content-type", "application/vcon")
        .body(body)
        .send()
        .await
        .expect("an answer")
}

async fn get(s: &Server, token: &str, uuid: &str) -> reqwest::Response {
    s.client()
        .get(s.url(&format!("/vcons/{uuid}")))
        .bearer_auth(token)
        .send()
        .await
        .expect("an answer")
}

#[tokio::test]
async fn a_signature_outside_the_rules_of_every_version_is_refused() {
    let cases = [
        (
            "no x5c or x5u",
            signature_with("header", json!({"uuid": UUID})),
            "missing-chain",
        ),
        (
            "the chain in the protected header alone, as sipnab 0.5.217 and 0.5.218 wrote it",
            json!({
                "header": {"uuid": UUID},
                "protected": b64(br#"{"alg":"RS256","x5c":["Yw=="]}"#),
                "signature": "cw",
            }),
            "missing-chain",
        ),
        (
            "x5u over http",
            signature_with("header", json!({"x5u": PLAIN_URL})),
            "bad-chain",
        ),
        (
            "x5c that is no base64",
            signature_with("header", json!({"x5c": ["a certificate"]})),
            "bad-chain",
        ),
        (
            "alg in neither header",
            signature_with("protected", json!(b64(br#"{"typ":"JWT"}"#))),
            "missing-algorithm",
        ),
        (
            "alg in both headers with two values",
            signature_with("header", json!({"alg": "ES256", "x5c": ["Yw=="]})),
            "repeated-header-parameter",
        ),
        (
            "no header",
            signature_with("header", Value::Null),
            "bad-jws",
        ),
        (
            "no signature",
            signature_with("signature", Value::Null),
            "bad-jws",
        ),
        (
            "a protected header that is no JSON object",
            signature_with("protected", json!(b64(b"[]"))),
            "bad-jws",
        ),
    ];
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    let reader = s.key(&[Scope::Read]);
    for version in [Some("0.4.0"), Some("0.5.0"), None] {
        for (what, entry, expected) in &cases {
            let answer = post(&s, &writer, jws(version, entry.clone())).await;
            assert_eq!(answer.status(), 422, "{what}, {version:?}");
            assert_eq!(&problem(answer).await, expected, "{what}, {version:?}");
        }
    }
    assert_eq!(
        get(&s, &reader, UUID).await.status(),
        404,
        "nothing of a refused body is kept"
    );
    let refused = s.tenant_log("create");
    assert_eq!(refused.len(), 3 * cases.len(), "each refusal is recorded");
    assert!(
        refused.iter().all(|r| r["status"] == 422),
        "each as a 422: {refused:?}"
    );
}

#[tokio::test]
async fn a_signature_is_judged_by_the_version_of_its_vcon() {
    let in_header = json!({"alg": "RS256", "x5c": ["Yw=="]});
    // What POST answers for a 0.4.0 vCon, a 0.5.0 one, and one that does
    // not say its version: 201, or the problem type of a 422.
    let cases = [
        (
            "no protected member",
            json!({"header": in_header, "signature": "cw"}),
            ["bad-jws", "201", "201"],
        ),
        (
            "an empty protected member",
            json!({"header": in_header, "protected": "", "signature": "cw"}),
            ["201", "bad-jws", "201"],
        ),
        (
            "alg none",
            json!({
                "header": {"x5c": ["Yw=="]},
                "protected": b64(br#"{"alg":"none"}"#),
                "signature": "",
            }),
            ["201", "alg-none", "201"],
        ),
        (
            "alg in both headers with one value",
            json!({
                "header": in_header,
                "protected": b64(br#"{"alg":"RS256"}"#),
                "signature": "cw",
            }),
            ["201", "repeated-header-parameter", "201"],
        ),
        (
            "alg protected, the chain in header",
            signature_with("header", json!({"x5c": ["Yw=="]})),
            ["201"; 3],
        ),
    ];
    let s = server().await;
    // A vCon that does not say its version is refused unless the tenant
    // takes one; this tenant does, so that its signature is judged.
    s.tenants
        .set_settings(
            crate::audit::Actor::Cli,
            s.tenant,
            &json!({"unversioned_vcons": "accept"}),
        )
        .expect("a setting");
    let writer = s.key(&[Scope::Write]);
    let mut n = 0;
    for (what, entry, expected) in cases {
        for (version, want) in [Some("0.4.0"), Some("0.5.0"), None]
            .into_iter()
            .zip(expected)
        {
            // A uuid of its own, so that a stored body does not make the
            // next one a conflict. No header names a uuid.
            n += 1;
            let uuid = format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc{n:02x}");
            let answer = post(&s, &writer, jws_of(&uuid, version, entry.clone())).await;
            let got = match answer.status().as_u16() {
                201 => "201".to_owned(),
                422 => problem(answer).await,
                other => panic!("{what}, {version:?}: status {other}"),
            };
            assert_eq!(got, want, "{what}, {version:?}");
        }
    }
}

#[tokio::test]
async fn an_encrypted_vcon_outside_the_rules_is_refused() {
    let cases = [
        (
            "no unprotected",
            jwe_with("unprotected", Value::Null),
            "bad-jwe",
        ),
        ("no iv", jwe_with("iv", Value::Null), "bad-jwe"),
        ("no tag", jwe_with("tag", Value::Null), "bad-jwe"),
        (
            "a ciphertext that is no base64url",
            jwe_with("ciphertext", json!("x")),
            "bad-jwe",
        ),
        ("no recipient", jwe_with("recipients", json!([])), "bad-jwe"),
        (
            "no enc",
            jwe_with("unprotected", json!({"uuid": UUID})),
            "missing-algorithm",
        ),
        (
            "no alg for the recipient",
            jwe_with("recipients", json!([{"encrypted_key": "aw"}])),
            "missing-algorithm",
        ),
        (
            "enc in two headers with two values",
            jwe_with("protected", json!(b64(br#"{"enc":"A256GCM"}"#))),
            "repeated-header-parameter",
        ),
        (
            "no uuid, once its members are in order",
            jwe_with(
                "unprotected",
                json!({"cty": "application/vcon", "enc": "A256CBC-HS512"}),
            ),
            "missing-uuid",
        ),
    ];
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    for (what, body, expected) in cases {
        let answer = post(&s, &writer, body).await;
        assert_eq!(answer.status(), 422, "{what}");
        assert_eq!(problem(answer).await, expected, "{what}");
    }
    let answer = post(&s, &writer, jwe().to_string().into_bytes()).await;
    assert_eq!(
        answer.status(),
        201,
        "the same vCon with every member is stored"
    );
}

/// The client is told how many there are and how many the server takes, so
/// it need not guess which of a vCon's many rules it broke.
#[tokio::test]
async fn too_many_signatures_or_recipients_are_told_with_the_limit() {
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    let vcon = vcon(UUID, None).to_string();
    let signed = json!({
        "payload": b64(vcon.as_bytes()),
        "signatures": vec![signature(); 17],
    });
    let recipient = json!({"header": {"alg": "RSA-OAEP"}, "encrypted_key": "aw"});
    for (body, title, count, limit) in [
        (signed.to_string().into_bytes(), "bad-jws", "17", "16"),
        (
            jwe_with("recipients", json!(vec![recipient; 65])),
            "bad-jwe",
            "65",
            "64",
        ),
    ] {
        let answer = post(&s, &writer, body).await;
        assert_eq!(answer.status(), 422, "{title}");
        let document: Value =
            serde_json::from_str(&answer.text().await.expect("text")).expect("JSON");
        assert_eq!(
            document["type"],
            format!("https://vcon-server.com/problems/{title}"),
            "the type"
        );
        let detail = document["detail"].as_str().expect("a detail");
        for number in [count, limit] {
            assert!(
                detail
                    .split(|c: char| !c.is_ascii_digit())
                    .any(|n| n == number),
                "{number} in {detail:?}"
            );
        }
    }
}

/// The documented path from sipnab: what its `sign_only` rule writes
/// (crates/vcon/tests/fixtures/sipnab/README.md) is stored, and read back
/// byte for byte.
#[tokio::test]
async fn a_vcon_signed_by_sipnab_is_stored() {
    let body = include_bytes!("../../../vcon/tests/fixtures/sipnab/call_signed.vcon");
    let uuid =
        serde_json::from_slice::<Value>(body).expect("JSON")["signatures"][0]["header"]["uuid"]
            .as_str()
            .expect("sipnab names the uuid in header")
            .to_owned();
    let s = server().await;
    let answer = post(&s, &s.key(&[Scope::Write]), body.to_vec()).await;
    assert_eq!(answer.status(), 201, "a vCon signed by sipnab is stored");
    assert_eq!(
        answer.headers()["location"],
        format!("/vcons/{uuid}"),
        "under the uuid of the vCon inside"
    );
    let read = get(&s, &s.key(&[Scope::Read]), &uuid).await;
    assert_eq!(read.status(), 200, "and read back");
    assert_eq!(
        read.bytes().await.expect("the body").as_ref(),
        body,
        "byte for byte"
    );
}

/// The examples of both drafts. Core-04's signed one repeats a header
/// parameter with one value, which a reader may take of a 0.4.0 vCon;
/// core-05's follow its own rules. Core-04's encrypted one has `enc` in
/// three headers: its version cannot be read, so it is held to core-05
/// 6.3 and refused.
#[tokio::test]
async fn the_examples_of_both_drafts_are_stored_but_the_encrypted_one_of_core_04() {
    let s = server().await;
    let a7: &[u8] =
        include_bytes!("../../../vcon/tests/fixtures/ietf/ab_call_ext_rec_encrypted.vcon");
    let answer = post(&s, &s.key(&[Scope::Write]), a7.to_vec()).await;
    assert_eq!(answer.status(), 422, "core-04 A.7 repeats enc");
    assert_eq!(
        problem(answer).await,
        "repeated-header-parameter",
        "core-04 A.7"
    );
    let examples: [(&str, &[u8]); 3] = [
        (
            "core-04 A.6",
            include_bytes!("../../../vcon/tests/fixtures/ietf/ab_call_ext_rec_signed.vcon"),
        ),
        (
            "core-05 B.6",
            include_bytes!("../../../vcon/tests/fixtures/ietf/core-05/ab_call_ext_rec_signed.vcon"),
        ),
        ("core-05 B.7", ENCRYPTED_05),
    ];
    for (example, body) in examples {
        // Each draft's examples share one uuid, so each has its own server.
        // The payload of core-04 A.6 has no `vcon` member, as the draft
        // writes it.
        let s = server().await;
        s.take_unversioned();
        let answer = post(&s, &s.key(&[Scope::Write]), body.to_vec()).await;
        assert_eq!(answer.status(), 201, "{example}");
    }
}

/// A signed vCon stored by a release that did not check the headers: the
/// store holds it as that release put it there, and a read gives it back.
/// Only a create or a replace judges a body.
#[tokio::test]
async fn a_signed_vcon_stored_before_the_rules_is_still_read() {
    let old = jws(
        None,
        json!({"header": {"alg": "none", "uuid": UUID}, "signature": ""}),
    );
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    let refused = post(&s, &writer, old.clone()).await;
    assert_eq!(refused.status(), 422, "today the body is refused");
    assert_eq!(problem(refused).await, "missing-chain", "for its chain");
    // What the earlier release learned of the body is what a body that
    // passes today holds: the form and the uuid. Its payload names no
    // version, as the earlier release took it.
    let found = vcon::read::inspect_allowing(
        &jws(None, signature()),
        None,
        &vcon::read::Limits::new(1 << 20),
        &std::collections::BTreeSet::new(),
        vcon::rules::Allow::default().with_unversioned(true),
    )
    .expect("a signed vCon");
    s.tenants
        .store(s.tenant)
        .expect("its store")
        .create(
            &StoreCaller {
                key: crate::ids::KeyId([9; 8]),
            },
            &found,
            &old,
        )
        .expect("stored as the earlier release stored it");
    let read = get(&s, &s.key(&[Scope::Read]), UUID).await;
    assert_eq!(read.status(), 200, "the stored body is read");
    assert_eq!(
        read.bytes().await.expect("the body").as_ref(),
        old.as_slice(),
        "byte for byte"
    );
    let again = post(&s, &writer, old).await;
    assert_eq!(again.status(), 422, "and a new store of it is still judged");
}
