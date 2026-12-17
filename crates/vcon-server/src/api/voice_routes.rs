// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `voice_metadata` over HTTPS: while a tenant's setting is `require`, a
//! vCon is stored only when every audio recording dialog carries the
//! `voice_signal` entry with a codec and a sampling rate; otherwise it is
//! refused 422 `voice-unspecified`, recorded, and nothing is kept.

use std::io::Write;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

use super::tests::pipeline::{Server, server};
use crate::access::Scope;
use crate::audit::Actor;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
/// Text only the refused body holds.
const MARKER: &str = "needle-7f3a91";

fn vcon(dialog: Value) -> Value {
    json!({
        "vcon": "0.4.0",
        "uuid": UUID,
        "created_at": "2026-10-23T12:00:00Z",
        "parties": [{"tel": "+12125550100"}, {"tel": "+12125550101"}],
        "dialog": dialog,
    })
}

fn signal() -> Value {
    json!({"codec": "AMR-WB", "sampling_rate_hz": 16000, "channels": 1})
}

fn recording(signal: Value) -> Value {
    let mut dialog = json!({
        "type": "recording",
        "parties": [0, 1],
        "mediatype": "audio/ogg",
        "url": format!("https://example.test/{MARKER}.ogg"),
        "content_hash": "sha512-AAAA",
    });
    if !signal.is_null() {
        dialog["voice_signal"] = signal;
    }
    dialog
}

fn specified() -> Value {
    json!([
        recording(signal()),
        {"type": "text", "mediatype": "text/plain", "body": "hello", "encoding": "none"}
    ])
}

fn unspecified() -> Value {
    json!([recording(signal()), recording(Value::Null)])
}

fn gzip(body: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(body).expect("gzip");
    z.finish().expect("gzip")
}

fn jws(inner: &[u8]) -> Vec<u8> {
    json!({
        "payload": URL_SAFE_NO_PAD.encode(inner),
        "signatures": [{
            "header": {"x5c": ["Yw=="], "uuid": UUID},
            "protected": "eyJhbGciOiJSUzI1NiJ9",
            "signature": "cw"
        }]
    })
    .to_string()
    .into_bytes()
}

fn jwe() -> Vec<u8> {
    json!({
        "unprotected": {"uuid": UUID, "enc": "A256CBC-HS512"},
        "recipients": [{"header": {"alg": "RSA-OAEP"}, "encrypted_key": "aw"}],
        "iv": "aXY",
        "ciphertext": "Y3Q",
        "tag": "dGFn"
    })
    .to_string()
    .into_bytes()
}

fn set(s: &Server, setting: &str) {
    s.tenants
        .set_settings(Actor::Cli, s.tenant, &json!({ "voice_metadata": setting }))
        .expect("a setting");
}

fn body_of(dialog: Value) -> Vec<u8> {
    vcon(dialog).to_string().into_bytes()
}

async fn post(s: &Server, token: &str, content_type: &str, body: Vec<u8>) -> reqwest::Response {
    s.client()
        .post(s.url("/vcons"))
        .bearer_auth(token)
        .header("content-type", content_type)
        .body(body)
        .send()
        .await
        .expect("an answer")
}

async fn put(s: &Server, token: &str, version: &str, body: Vec<u8>) -> reqwest::Response {
    s.client()
        .put(s.url(&format!("/vcons/{UUID}")))
        .bearer_auth(token)
        .header("content-type", "application/vcon")
        .header("if-match", version)
        .body(body)
        .send()
        .await
        .expect("an answer")
}

async fn get(s: &Server, token: &str) -> reqwest::Response {
    s.client()
        .get(s.url(&format!("/vcons/{UUID}")))
        .bearer_auth(token)
        .send()
        .await
        .expect("an answer")
}

/// The refusal's text: it must be `voice-unspecified`, 422, and free of the
/// request body.
async fn refused_text(answer: reqwest::Response, what: &str) -> String {
    assert_eq!(answer.status(), 422, "{what}");
    let text = answer.text().await.expect("text");
    let body: Value = serde_json::from_str(&text).expect("a problem");
    assert_eq!(
        body["type"], "https://vcon-server.com/problems/voice-unspecified",
        "{what}: the type"
    );
    assert!(
        !text.contains(MARKER),
        "{what}: the problem repeats the body: {text}"
    );
    text
}

#[tokio::test]
async fn a_tenant_that_set_nothing_stores_a_recording_with_no_signal() {
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    let answer = post(&s, &writer, "application/vcon", body_of(unspecified())).await;
    assert_eq!(answer.status(), 201, "the setting is off while unset");
}

#[tokio::test]
async fn a_required_signal_refuses_a_recording_without_one_records_it_and_keeps_nothing() {
    let s = server().await;
    set(&s, "require");
    let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
    let answer = post(&s, &writer, "application/vcon", body_of(unspecified())).await;
    refused_text(answer, "a recording with no voice_signal").await;
    let log = s.tenant_log("create");
    assert_eq!(log.len(), 1, "one record of the refused create: {log:?}");
    assert_eq!(log[0]["status"], 422, "the refusal is in the audit log");
    assert_eq!(get(&s, &reader).await.status(), 404, "nothing was stored");
}

#[tokio::test]
async fn a_required_signal_stores_a_vcon_whose_audio_recordings_all_have_one() {
    let bare =
        json!({"vcon": "0.4.0", "uuid": UUID, "created_at": "2026-10-23T12:00:00Z", "parties": []});
    let video = json!({"type": "recording", "mediatype": "video/mp4", "parties": [0]});
    let no_type = json!({
        "type": "recording", "parties": [0],
        "url": "https://example.test/a", "content_hash": "sha512-AAAA"
    });
    for (what, body) in [
        ("specified recordings", body_of(specified())),
        ("no dialog", body_of(json!([]))),
        ("no dialog member", bare.to_string().into_bytes()),
        (
            "text only",
            body_of(json!([{
                "type": "text", "mediatype": "text/plain", "body": "hi", "encoding": "none"
            }])),
        ),
        ("a video recording", body_of(json!([video]))),
        ("a recording with no mediatype", body_of(json!([no_type]))),
    ] {
        let s = server().await;
        set(&s, "require");
        let answer = post(&s, &s.key(&[Scope::Write]), "application/vcon", body).await;
        assert_eq!(answer.status(), 201, "{what}");
    }
}

#[tokio::test]
async fn each_kind_of_missing_signal_is_refused() {
    let s = server().await;
    set(&s, "require");
    let writer = s.key(&[Scope::Write]);
    for (what, signal) in [
        ("no entry", Value::Null),
        ("an entry that is no object", json!("AMR-WB")),
        ("no codec", json!({"sampling_rate_hz": 16000})),
        (
            "an empty codec",
            json!({"codec": "", "sampling_rate_hz": 16000}),
        ),
        ("no rate", json!({"codec": "opus"})),
        (
            "a rate of zero",
            json!({"codec": "opus", "sampling_rate_hz": 0}),
        ),
        (
            "a rate in text",
            json!({"codec": "opus", "sampling_rate_hz": "48000"}),
        ),
        (
            "a negative rate",
            json!({"codec": "opus", "sampling_rate_hz": -1}),
        ),
    ] {
        let answer = post(
            &s,
            &writer,
            "application/vcon",
            body_of(json!([recording(signal)])),
        )
        .await;
        refused_text(answer, what).await;
    }
}

#[tokio::test]
async fn a_gzipped_and_a_signed_vcon_are_checked_on_the_vcon_inside() {
    let s = server().await;
    set(&s, "require");
    let writer = s.key(&[Scope::Write]);
    let bad = body_of(unspecified());
    let bodies = [
        ("gzip", "application/vcon+gzip", gzip(&bad)),
        ("signed", "application/vcon", jws(&bad)),
        (
            "signed, gzipped inside",
            "application/vcon",
            jws(&gzip(&bad)),
        ),
        ("signed twice", "application/vcon", jws(&jws(&bad))),
    ];
    for (what, content_type, body) in bodies {
        let answer = post(&s, &writer, content_type, body).await;
        refused_text(answer, what).await;
    }
    let good = jws(&body_of(specified()));
    let answer = post(&s, &writer, "application/vcon", good).await;
    assert_eq!(
        answer.status(),
        201,
        "a signed vCon whose recordings are specified"
    );
}

#[tokio::test]
async fn an_encrypted_vcon_is_refused_unless_the_tenant_accepts_it_unchecked() {
    let s = server().await;
    set(&s, "require");
    let writer = s.key(&[Scope::Write]);
    let answer = post(&s, &writer, "application/vcon", jwe()).await;
    assert_eq!(
        answer.status(),
        422,
        "nothing in it can be read, so its recordings cannot be checked"
    );
    let doc: Value = answer.json().await.expect("a problem");
    assert_eq!(
        doc["unchecked"],
        json!(["voice_metadata"]),
        "the refusal names the setting: {doc}"
    );
    s.tenants
        .set_settings(
            Actor::Cli,
            s.tenant,
            &json!({ "encrypted_vcons": "accept" }),
        )
        .expect("a setting");
    let answer = post(&s, &writer, "application/vcon", jwe()).await;
    assert_eq!(
        answer.status(),
        201,
        "stored unchecked at the tenant's word"
    );
}

#[tokio::test]
async fn a_replace_is_checked_and_a_change_of_the_setting_holds_for_the_next_store() {
    let s = server().await;
    let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
    let first = post(&s, &writer, "application/vcon", body_of(unspecified())).await;
    assert_eq!(first.status(), 201, "stored while the setting is off");
    let version = first.headers()["etag"].to_str().expect("etag").to_owned();
    let before = get(&s, &reader).await.text().await.expect("text");

    set(&s, "require");
    assert_eq!(
        get(&s, &reader).await.status(),
        200,
        "a vCon already stored is read as before"
    );
    let answer = put(&s, &writer, &version, body_of(unspecified())).await;
    refused_text(answer, "a replace with a bare recording").await;
    let log = s.tenant_log("replace");
    assert_eq!(log.len(), 1, "the refused replace is recorded: {log:?}");
    assert_eq!(log[0]["status"], 422, "as 422");
    assert_eq!(
        get(&s, &reader).await.text().await.expect("text"),
        before,
        "the stored version is unchanged"
    );
    let answer = put(&s, &writer, &version, body_of(specified())).await;
    assert_eq!(
        answer.status(),
        200,
        "a replace whose recordings are specified"
    );

    set(&s, "off");
    let version = get(&s, &reader).await.headers()["etag"]
        .to_str()
        .expect("etag")
        .to_owned();
    let answer = put(&s, &writer, &version, body_of(unspecified())).await;
    assert_eq!(
        answer.status(),
        200,
        "off again: the next store is not checked"
    );
}

#[tokio::test]
async fn the_setting_is_a_tenants_own_and_is_not_analysis_sources() {
    let s = server().await;
    set(&s, "require");
    let beta = s.tenants.create(Actor::Cli, "beta", None).expect("made");
    let token = s
        .tenants
        .create_key(
            Actor::Cli,
            Some(beta),
            crate::access::Scopes::of(&[Scope::Write]),
            "beta",
        )
        .expect("a key")
        .token;
    let answer = post(&s, &token, "application/vcon", body_of(unspecified())).await;
    assert_eq!(answer.status(), 201, "another tenant never set it");

    let s = server().await;
    s.tenants
        .set_settings(
            Actor::Cli,
            s.tenant,
            &json!({ "analysis_sources": "require" }),
        )
        .expect("a setting");
    let answer = post(
        &s,
        &s.key(&[Scope::Write]),
        "application/vcon",
        body_of(unspecified()),
    )
    .await;
    assert_eq!(
        answer.status(),
        201,
        "requiring a source for insights does not require a signal"
    );
}

#[tokio::test]
async fn both_settings_on_refuse_with_the_problem_of_the_first_check_that_fails() {
    let s = server().await;
    set(&s, "require");
    s.tenants
        .set_settings(
            Actor::Cli,
            s.tenant,
            &json!({ "analysis_sources": "require" }),
        )
        .expect("a setting");
    let writer = s.key(&[Scope::Write]);
    let mut both = vcon(unspecified());
    both["analysis"] = json!([{"type": "summary", "vendor": "acme"}]);
    let answer = post(
        &s,
        &writer,
        "application/vcon",
        both.to_string().into_bytes(),
    )
    .await;
    assert_eq!(answer.status(), 422, "refused");
    let body: Value = answer.json().await.expect("a problem");
    assert_eq!(
        body["type"], "https://vcon-server.com/problems/analysis-unsourced",
        "the insight check is asked first"
    );
    let mut only_voice = vcon(unspecified());
    only_voice["analysis"] = json!([{"type": "summary", "dialog": 0, "vendor": "acme"}]);
    let answer = post(
        &s,
        &writer,
        "application/vcon",
        only_voice.to_string().into_bytes(),
    )
    .await;
    refused_text(answer, "sources are given, the signal is not").await;
}

/// The setting rides in the table of the tenants' limits that every request
/// already reads, so a store by a tenant that does not require a signal asks
/// the registry nothing and does not look at the body. Another server's
/// change (here, a row written behind this one's table) is in force once the
/// table is refreshed.
#[tokio::test]
async fn a_store_by_a_tenant_that_does_not_require_a_signal_asks_the_registry_nothing() {
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    let first = post(&s, &writer, "application/vcon", body_of(unspecified())).await;
    assert_eq!(
        first.status(),
        201,
        "off: the table this server holds says so"
    );
    s.tenants
        .put_setting_unseen_for_test(s.tenant, "voice_metadata", "require");
    let other = |n: u8| {
        let mut v = vcon(unspecified());
        v["uuid"] = json!(format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc{n:02x}"));
        v.to_string().into_bytes()
    };
    let kept = post(&s, &writer, "application/vcon", other(1)).await;
    assert_eq!(
        kept.status(),
        201,
        "the table this server holds answers, not a read of the registry"
    );
    s.tenants.age_limits();
    let before = s.tenants.limit_refreshes();
    let stale = post(&s, &writer, "application/vcon", other(2)).await;
    assert_eq!(
        stale.status(),
        201,
        "the request that finds the table stale is served from it"
    );
    for _ in 0..200 {
        if s.tenants.limit_refreshes() > before {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let after = post(&s, &writer, "application/vcon", other(3)).await;
    refused_text(after, "a store once the table is refreshed").await;
}

#[tokio::test]
async fn a_tenant_whose_stored_settings_do_not_read_back_is_held_to_a_signal_and_no_other() {
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    let beta = s.tenants.create(Actor::Cli, "beta", None).expect("made");
    let beta_key = s
        .tenants
        .create_key(
            Actor::Cli,
            Some(beta),
            crate::access::Scopes::of(&[Scope::Write]),
            "beta",
        )
        .expect("a key")
        .token;
    s.tenants
        .put_setting_unseen_for_test(s.tenant, "no.such.setting", "1");
    s.tenants.age_limits();
    let before = s.tenants.limit_refreshes();
    // The request that finds the table stale starts its refresh.
    post(&s, &beta_key, "application/vcon", body_of(specified())).await;
    for _ in 0..200 {
        if s.tenants.limit_refreshes() > before {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let held = post(&s, &writer, "application/vcon", body_of(unspecified())).await;
    refused_text(held, "a tenant with damaged settings").await;
    let free = post(&s, &beta_key, "application/vcon", body_of(unspecified())).await;
    assert_ne!(
        free.status(),
        422,
        "another tenant is not held: {}",
        free.status()
    );
}
