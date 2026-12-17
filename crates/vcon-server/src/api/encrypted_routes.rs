// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Encrypted (JWE) vCons over HTTPS, as sections 6.3 to 6.4 of
//! draft-ietf-vcon-vcon-core-05 lay them out
//! (website/content/docs/storing-vcons.md, section Encrypted vCons): one is
//! filed by its `unprotected.uuid`, kept and returned byte for byte, and
//! deleted, held, expired and purged as any other vCon. The server cannot
//! read it, so whatever reads content passes it over with an answer, a
//! count and a log line, and a tenant may refuse to store one at all.

use std::io::Write;
use std::sync::{Arc, Mutex};

use reqwest::Method;
use serde_json::{Value, json};
use time::Duration;

use super::STORED_UNCHECKED;
use super::tests::pipeline::{START, Server, problem, server, server_searching, server_signing};
use crate::access::Scope;
use crate::audit::Actor;
use crate::metrics::{Encrypted, Purges};
use crate::retention::Retention;
use crate::store::Live;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
/// [`UUID`] as its digits alone, in upper case.
const BARE_UPPER: &str = "01A07DA8C2BB83E5B9A2279E0D16BC46";
const OTHER: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc47";
const THIRD: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc48";

/// An encrypted vCon whose `unprotected.uuid` is written as `uuid`: `enc`
/// in `unprotected` and `alg` in the recipient's header, as
/// `vcon::write::encrypt` writes one.
fn jwe(uuid: &str) -> Value {
    json!({
        "unprotected": {"cty": "application/vcon", "enc": "A256CBC-HS512", "uuid": uuid},
        "recipients": [{"header": {"alg": "RSA-OAEP"}, "encrypted_key": "aw"}],
        "iv": "aXY",
        "ciphertext": "Y3Q",
        "tag": "dGFn",
    })
}

fn bytes(vcon: &Value) -> Vec<u8> {
    vcon.to_string().into_bytes()
}

/// An unsigned vCon of [`OTHER`] with one party and one line of text.
fn unsigned() -> Vec<u8> {
    bytes(&json!({
        "vcon": "0.4.0",
        "uuid": OTHER,
        "created_at": "2026-10-23T12:00:00Z",
        "parties": [{"name": "Agent Example", "tel": "+15555550101"}],
        "dialog": [{"type": "text", "start": "2026-10-23T12:00:00Z", "parties": [0],
                    "mediatype": "text/plain", "encoding": "none", "body": "renewal"}],
    }))
}

fn gzip(body: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(body).expect("gzip");
    z.finish().expect("gzip")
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

async fn call(s: &Server, method: Method, path: &str, token: &str) -> reqwest::Response {
    s.client()
        .request(method, s.url(path))
        .bearer_auth(token)
        .send()
        .await
        .expect("an answer")
}

async fn get(s: &Server, token: &str, uuid: &str) -> reqwest::Response {
    call(s, Method::GET, &format!("/vcons/{uuid}"), token).await
}

/// Stores `jwe(UUID)` and returns its bytes and its entity tag.
async fn stored(s: &Server) -> (Vec<u8>, String) {
    let body = bytes(&jwe(UUID));
    let answer = post(s, &s.key(&[Scope::Write]), body.clone()).await;
    assert_eq!(answer.status(), 201, "an encrypted vCon is stored");
    let tag = answer.headers()["etag"].to_str().expect("etag").to_owned();
    (body, tag)
}

fn set(s: &Server, settings: &Value) {
    s.tenants
        .set_settings(Actor::Cli, s.tenant, settings)
        .expect("a setting");
}

fn count(s: &Server, outcome: Encrypted) -> u64 {
    s.tenants.metrics().encrypted_count(outcome)
}

/// The targets of the tenant's audit records of `action`, with each
/// record's status.
fn recorded(s: &Server, action: &str) -> Vec<(String, u64)> {
    s.tenant_log(action)
        .iter()
        .map(|r| {
            (
                r["target"].as_str().unwrap_or_default().to_owned(),
                r["status"].as_u64().unwrap_or_default(),
            )
        })
        .collect()
}

/// One log line: its message and its fields.
#[derive(Debug, Clone, Default)]
struct Line {
    message: String,
    fields: Vec<(String, String)>,
}

impl Line {
    fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }
}

impl tracing::field::Visit for Line {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.fields
            .push((field.name().to_owned(), value.to_owned()));
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else {
            self.fields
                .push((field.name().to_owned(), format!("{value:?}")));
        }
    }
}

/// Every line logged on this thread while its guard lives.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<Line>>>);

impl Lines {
    /// The lines whose message has `text` in it.
    fn saying(&self, text: &str) -> Vec<Line> {
        self.0
            .lock()
            .expect("not poisoned")
            .iter()
            .filter(|line| line.message.contains(text))
            .cloned()
            .collect()
    }
}

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = Line::default();
        event.record(&mut line);
        self.0.lock().expect("not poisoned").push(line);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[tokio::test]
async fn an_encrypted_vcon_reads_back_byte_for_byte_however_it_was_written() {
    let compact = bytes(&jwe(UUID));
    // The members in another order, spread over lines, with a member the
    // draft does not name and escapes a parser would rewrite.
    let spread = format!(
        "{{\n  \"tag\": \"dGFn\",\n  \"ciphertext\": \"Y3Q\",\n  \"iv\": \"aXY\",\n  \
         \"x-note\": \"caf\\u00e9 \\/ kept\",\n  \"recipients\": [ {{ \"encrypted_key\": \"aw\", \
         \"header\": {{ \"alg\": \"RSA-OAEP\" }} }} ],\n  \"unprotected\": {{ \"uuid\": \
         \"{UUID}\", \"enc\": \"A256CBC-HS512\" }}\n}}\n"
    )
    .into_bytes();
    let gzipped = gzip(&compact);
    for (what, media, body) in [
        ("compact", "application/vcon", compact.clone()),
        ("spread over lines", "application/vcon", spread),
        ("gzipped", "application/vcon+gzip", gzipped),
    ] {
        let s = server().await;
        let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
        let answer = s
            .client()
            .post(s.url("/vcons"))
            .bearer_auth(&writer)
            .header("content-type", media)
            .body(body.clone())
            .send()
            .await
            .expect("an answer");
        assert_eq!(answer.status(), 201, "{what}: stored");
        assert_eq!(
            answer.headers()["location"],
            format!("/vcons/{UUID}").as_str(),
            "{what}: filed by its unprotected.uuid"
        );
        let read = get(&s, &reader, UUID).await;
        assert_eq!(read.status(), 200, "{what}: read");
        assert_eq!(
            read.headers()["content-type"],
            media,
            "{what}: its media type"
        );
        assert_eq!(
            read.bytes().await.expect("the body").as_ref(),
            body.as_slice(),
            "{what}: the bytes that were sent"
        );
        assert_eq!(
            recorded(&s, "create"),
            [(UUID.to_owned(), 201)],
            "{what}: the audit log records the create under the uuid"
        );
    }
}

#[tokio::test]
async fn an_unprotected_uuid_without_hyphens_is_filed_under_the_canonical_uuid() {
    let s = server().await;
    let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
    let body = bytes(&jwe(BARE_UPPER));
    let answer = post(&s, &writer, body.clone()).await;
    assert_eq!(answer.status(), 201, "the digits alone name a uuid");
    assert_eq!(
        answer.headers()["location"],
        format!("/vcons/{UUID}").as_str(),
        "filed in the lower-case hyphenated form"
    );
    let read = get(&s, &reader, UUID).await;
    assert_eq!(read.status(), 200, "read under the canonical uuid");
    assert_eq!(
        read.bytes().await.expect("the body").as_ref(),
        body.as_slice(),
        "the member is returned as it was sent"
    );
    let again = post(&s, &writer, body).await;
    assert_eq!(again.status(), 200, "the same bytes are the same vCon");
    let other_spelling = post(&s, &writer, bytes(&jwe(UUID))).await;
    assert_eq!(
        other_spelling.status(),
        409,
        "another spelling of the uuid is the same uuid, and it is taken"
    );
    assert_eq!(
        problem(other_spelling).await,
        "conflict",
        "the two spellings never make two vCons"
    );
    let path = get(&s, &reader, &BARE_UPPER.to_lowercase()).await;
    assert_eq!(path.status(), 400, "a path takes the text form only");
    assert_eq!(problem(path).await, "bad-path-uuid", "as for any vCon");
}

#[tokio::test]
async fn storing_an_encrypted_vcon_is_counted_and_logged_as_unchecked() {
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    let lines = Lines::default();
    let _guard = tracing::subscriber::set_default(lines.clone());
    // The tests of one process share the log's callsites, and one that
    // another test's thread reached first can be off for this thread. A
    // first store reaches the callsite, and the interest in it is then
    // worked out again with this thread's subscriber.
    let first = post(&s, &writer, bytes(&jwe(THIRD))).await;
    assert_eq!(first.status(), 201, "an encrypted vCon is stored");
    tracing::callsite::rebuild_interest_cache();
    let before = lines.saying("lawful basis").len();

    let plain = post(&s, &writer, unsigned()).await;
    assert_eq!(plain.status(), 201, "an unsigned vCon is stored");
    assert_eq!(
        lines.saying("lawful basis").len(),
        before,
        "a vCon the server can read has no such line"
    );
    assert_eq!(
        count(&s, Encrypted::StoredUnchecked),
        1,
        "and is not counted"
    );

    let body = bytes(&jwe(UUID));
    let answer = post(&s, &writer, body.clone()).await;
    assert_eq!(answer.status(), 201, "stored unread");
    assert_eq!(count(&s, Encrypted::StoredUnchecked), 2, "counted once");
    let said = lines.saying("lawful basis");
    assert_eq!(
        said.len(),
        before + 1,
        "one line for the one vCon: {said:?}"
    );
    let line = said.last().expect("a line");
    assert_eq!(line.message, STORED_UNCHECKED, "the line the docs quote");
    for needed in ["NOT checked", "consent", "sender", "whoever decrypts"] {
        assert!(
            line.message.contains(needed),
            "the line says {needed:?}: {}",
            line.message
        );
    }
    assert_eq!(
        line.field("tenant"),
        Some(s.tenant.to_string().as_str()),
        "it names the tenant"
    );
    assert_eq!(
        line.field("uuid"),
        None,
        "and no uuid, which only the audit record of the store holds"
    );
    assert_eq!(
        recorded(&s, "create").last(),
        Some(&(UUID.to_owned(), 201)),
        "the audit record names the vCon"
    );
    assert_eq!(
        (line.field("encrypted_vcons"), line.field("unchecked")),
        (Some("auto"), Some("")),
        "the setting, and no check in force that it passed"
    );

    let same = post(&s, &writer, body).await;
    assert_eq!(same.status(), 200, "the same bytes again store nothing");
    assert_eq!(
        count(&s, Encrypted::StoredUnchecked),
        2,
        "so nothing more is counted"
    );
    assert_eq!(lines.saying("lawful basis").len(), before + 1, "or logged");

    set(
        &s,
        &json!({
            "encrypted_vcons": "accept",
            "analysis_sources": "require",
            "voice_metadata": "require",
        }),
    );
    let mut other = jwe(UUID);
    other["unprotected"]["uuid"] = json!("01a07da8-c2bb-83e5-b9a2-279e0d16bc49");
    let answer = post(&s, &writer, bytes(&other)).await;
    assert_eq!(
        answer.status(),
        201,
        "stored at the tenant's word, though two rules could not be checked"
    );
    let said = lines.saying("lawful basis");
    let line = said.last().expect("a line");
    assert_eq!(
        (line.field("encrypted_vcons"), line.field("unchecked")),
        (Some("accept"), Some("analysis_sources,voice_metadata")),
        "the line names each rule in force that was not applied"
    );
}

/// A server on which the named checks that have to read a vCon are in
/// force: the tenant's two rules, and the server's signature policy.
async fn checking(analysis: bool, voice: bool, signatures: bool) -> Server {
    let s = if signatures {
        server_signing(crate::signature::Policy {
            require: true,
            ..Default::default()
        })
        .await
    } else {
        server().await
    };
    let rule = |on: bool| if on { "require" } else { "off" };
    set(
        &s,
        &json!({"analysis_sources": rule(analysis), "voice_metadata": rule(voice)}),
    );
    s
}

/// Each state of `encrypted_vcons` (unset, `auto`, `accept`, `refuse`)
/// under no check that reads a vCon, under each one alone and under all
/// three, by `POST /vcons` and by `PUT /vcons/{uuid}`.
#[tokio::test]
async fn an_encrypted_vcon_is_stored_or_refused_by_the_setting_and_each_check_in_force() {
    for (analysis, voice, signatures) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (true, true, true),
    ] {
        let in_force: Vec<&str> = [
            (analysis, "analysis_sources"),
            (voice, "voice_metadata"),
            (signatures, "signatures.require"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        for state in [Value::Null, json!("auto"), json!("accept"), json!("refuse")] {
            let case = format!("encrypted_vcons {state}, in force {in_force:?}");
            let s = checking(analysis, voice, signatures).await;
            set(&s, &json!({"encrypted_vcons": state}));
            let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
            let stores = state == "accept" || (state != "refuse" && in_force.is_empty());
            // An explicit refusal names no check: it holds under any.
            let unchecked = if state == "refuse" {
                Vec::new()
            } else {
                in_force.clone()
            };
            let refusal = |doc: &Value, route: &str| {
                assert_eq!(
                    doc["type"], "https://vcon-server.com/problems/encrypted-refused",
                    "{case}: {route}: the problem type"
                );
                assert_eq!(
                    doc["unchecked"],
                    json!(unchecked),
                    "{case}: {route}: each check that cannot run"
                );
                let detail = doc["detail"].as_str().unwrap_or_default();
                if unchecked.is_empty() {
                    assert_eq!(
                        detail, "The tenant's setting encrypted_vcons is refuse.",
                        "{case}: {route}: the detail names the setting"
                    );
                } else {
                    for name in &unchecked {
                        assert!(
                            detail.contains(name),
                            "{case}: {route}: the detail names {name}: {detail}"
                        );
                    }
                    assert!(
                        detail.contains("set the tenant's setting encrypted_vcons to accept"),
                        "{case}: {route}: the detail names the override: {detail}"
                    );
                }
            };

            let answer = post(&s, &writer, bytes(&jwe(UUID))).await;
            if stores {
                assert_eq!(answer.status(), 201, "{case}: POST stores it");
                assert_eq!(
                    get(&s, &reader, UUID).await.status(),
                    200,
                    "{case}: and it reads back"
                );
            } else {
                assert_eq!(answer.status(), 422, "{case}: POST refuses it");
                refusal(&answer.json().await.expect("a problem"), "POST");
                assert_eq!(
                    recorded(&s, "create"),
                    [(String::new(), 422)],
                    "{case}: the refusal is in the audit log"
                );
                assert_eq!(
                    get(&s, &reader, UUID).await.status(),
                    404,
                    "{case}: nothing is kept"
                );
            }

            let made = post(&s, &writer, unsigned()).await;
            assert_eq!(made.status(), 201, "{case}: an unsigned vCon to replace");
            let tag = made.headers()["etag"].to_str().expect("etag").to_owned();
            let replaced = s
                .client()
                .put(s.url(&format!("/vcons/{OTHER}")))
                .bearer_auth(&writer)
                .header("content-type", "application/vcon")
                .header("if-match", &tag)
                .body(bytes(&jwe(OTHER)))
                .send()
                .await
                .expect("an answer");
            if stores {
                assert_eq!(replaced.status(), 200, "{case}: PUT stores it");
            } else {
                assert_eq!(replaced.status(), 422, "{case}: PUT refuses it");
                refusal(&replaced.json().await.expect("a problem"), "PUT");
                assert_eq!(
                    s.tenant_log("replace")
                        .iter()
                        .map(|r| r["status"].as_u64())
                        .collect::<Vec<_>>(),
                    [Some(422)],
                    "{case}: the refusal is in the audit log"
                );
                let kept = get(&s, &reader, OTHER).await;
                assert_eq!(
                    kept.bytes().await.expect("a body").to_vec(),
                    unsigned(),
                    "{case}: the unsigned version stays current"
                );
            }
            assert_eq!(
                (
                    count(&s, Encrypted::Refused),
                    count(&s, Encrypted::StoredUnchecked)
                ),
                if stores { (0, 2) } else { (2, 0) },
                "{case}: each store or refusal is counted once"
            );
        }
    }
}

#[tokio::test]
async fn a_tenant_that_refuses_encrypted_vcons_stores_none_and_the_refusal_is_recorded() {
    let s = server().await;
    set(&s, &json!({"encrypted_vcons": "refuse"}));
    let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
    for (what, body) in [
        ("as JSON", bytes(&jwe(UUID))),
        ("gzipped", gzip(&bytes(&jwe(UUID)))),
    ] {
        let answer = post(&s, &writer, body).await;
        assert_eq!(answer.status(), 422, "{what}: refused");
        assert_eq!(
            problem(answer).await,
            "encrypted-refused",
            "{what}: with its own problem type"
        );
    }
    assert_eq!(
        recorded(&s, "create"),
        [(String::new(), 422), (String::new(), 422)],
        "both refusals are in the audit log"
    );
    assert_eq!(get(&s, &reader, UUID).await.status(), 404, "nothing kept");
    assert_eq!(count(&s, Encrypted::Refused), 2, "the refusals are counted");
    assert_eq!(count(&s, Encrypted::StoredUnchecked), 0, "none was stored");

    let plain = post(&s, &writer, unsigned()).await;
    assert_eq!(plain.status(), 201, "a vCon the server can read is stored");

    set(&s, &json!({"encrypted_vcons": "accept"}));
    let answer = post(&s, &writer, bytes(&jwe(UUID))).await;
    assert_eq!(answer.status(), 201, "accepted at the next store");
}

#[tokio::test]
async fn each_tenant_has_its_own_setting_and_one_that_set_nothing_stores_encrypted_vcons() {
    let s = server().await;
    set(&s, &json!({"encrypted_vcons": "refuse"}));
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
    let answer = post(&s, &token, bytes(&jwe(UUID))).await;
    assert_eq!(
        answer.status(),
        201,
        "a tenant that set nothing, and requires no check, stores encrypted vCons"
    );
}

#[tokio::test]
async fn a_masked_view_of_an_encrypted_vcon_shows_its_form_only_and_is_counted() {
    let s = server().await;
    stored(&s).await;
    let (reader, legal) = (s.key(&[Scope::Read]), s.key(&[Scope::Legal]));
    for (n, (path, token)) in [
        (format!("/vcons/{UUID}?view=masked"), &reader),
        (format!("/legal/vcons/{UUID}?view=masked"), &legal),
    ]
    .into_iter()
    .enumerate()
    {
        let answer = call(&s, Method::GET, &path, token).await;
        assert_eq!(answer.status(), 200, "{path}: answered, not an error");
        let made: Value = answer.json().await.expect("a summary");
        assert_eq!(made["form"], "encrypted (JWE)", "{path}: the form");
        assert_eq!(made["subject"], "not readable", "{path}: no subject");
        assert_eq!(made["parties"], json!([]), "{path}: no party");
        assert_eq!(
            count(&s, Encrypted::MaskedViewUnread),
            n as u64 + 1,
            "{path}: counted"
        );
    }
}

#[tokio::test]
async fn a_search_passes_over_an_encrypted_vcon_and_counts_it() {
    let s = server_searching(crate::search::Settings {
        enabled: true,
        ..crate::search::Settings::DEFAULT
    })
    .await;
    stored(&s).await;
    let plain = post(&s, &s.key(&[Scope::Write]), unsigned()).await;
    assert_eq!(plain.status(), 201, "a vCon a search can read");
    let query = json!({
        "text": "renewal",
        "since": "2026-10-23T00:00:00Z",
        "until": "2026-10-24T00:00:00Z",
    });
    let answer = s
        .client()
        .post(s.url("/vcons/search"))
        .bearer_auth(s.key(&[Scope::Read]))
        .header("content-type", "application/json")
        .body(query.to_string())
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 200, "the search is answered");
    let found: Value = answer.json().await.expect("JSON");
    assert_eq!(found["scanned"], 2, "both vCons were met");
    assert_eq!(
        found["skipped"]["encrypted"], 1,
        "the answer counts the one it could not read"
    );
    assert_eq!(found["unreadable"], json!([]), "which is not damage");
    assert_eq!(
        found["hits"][0]["uuid"], OTHER,
        "and the readable one is found"
    );
    assert_eq!(
        count(&s, Encrypted::SearchSkipped),
        1,
        "the metrics count it too"
    );
}

#[tokio::test]
async fn per_party_erasure_refuses_an_encrypted_vcon_counts_it_and_changes_nothing() {
    let s = server().await;
    let (body, tag) = stored(&s).await;
    let answer = s
        .client()
        .post(s.url(&format!("/vcons/{UUID}/erase-party")))
        .bearer_auth(s.key(&[Scope::Delete]))
        .header("content-type", "application/json")
        .header("if-match", &tag)
        .body(json!({"party": 0}).to_string())
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 409, "its parties cannot be read");
    assert_eq!(problem(answer).await, "immutable", "the problem");
    assert_eq!(
        recorded(&s, "erase_party"),
        [(format!("{UUID}/0"), 409)],
        "the refusal is in the audit log"
    );
    let text = s.tenants.metrics().text(&Purges::default());
    assert!(
        text.contains("vcon_erase_party_total{outcome=\"immutable\"} 1\n"),
        "the refusal is counted by its outcome: {text}"
    );
    let read = get(&s, &s.key(&[Scope::Read]), UUID).await;
    assert_eq!(
        read.bytes().await.expect("the body").as_ref(),
        body.as_slice(),
        "the vCon is as it was"
    );
}

#[tokio::test]
async fn an_encrypted_vcon_is_listed_held_deleted_and_purged_as_any_other() {
    let s = server().await;
    let (body, _) = stored(&s).await;
    let (reader, legal) = (s.key(&[Scope::Read]), s.key(&[Scope::Legal]));
    let page: Value = call(&s, Method::GET, "/vcons", &reader)
        .await
        .json()
        .await
        .expect("a page");
    assert_eq!(page["vcons"][0]["uuid"], UUID, "it is listed");

    let hold = format!("/legal/vcons/{UUID}/hold");
    let legal_read = format!("/legal/vcons/{UUID}");
    assert_eq!(
        call(&s, Method::PUT, &hold, &legal).await.status(),
        204,
        "a legal hold is set"
    );
    s.tenants
        .set_retention(Actor::Cli, s.tenant, Some(Retention::Days(0)))
        .expect("a retention period");
    let deleted = call(
        &s,
        Method::DELETE,
        &format!("/vcons/{UUID}"),
        &s.key(&[Scope::Delete]),
    )
    .await;
    assert_eq!(deleted.status(), 204, "the whole vCon is deleted");
    assert_eq!(get(&s, &reader, UUID).await.status(), 410, "and hidden");
    let store = s.tenants.store(s.tenant).expect("its store");
    assert_eq!(
        store.purge_due(Retention::Days(0)).expect("swept").purged,
        0,
        "the hold keeps it from the purge"
    );
    let held = call(&s, Method::GET, &legal_read, &legal).await;
    assert_eq!(held.status(), 200, "a legal read still reads it");
    assert_eq!(
        held.bytes().await.expect("the body").as_ref(),
        body.as_slice(),
        "byte for byte"
    );

    assert_eq!(
        call(&s, Method::DELETE, &hold, &legal).await.status(),
        204,
        "the hold is released"
    );
    assert_eq!(
        store.purge_due(Retention::Days(0)).expect("swept").purged,
        1,
        "its retention period over, the version is purged"
    );
    assert_eq!(
        call(&s, Method::GET, &legal_read, &legal).await.status(),
        410,
        "and no read reaches it"
    );
    for (action, status) in [
        ("create", 201),
        ("hold", 204),
        ("delete", 204),
        ("release", 204),
    ] {
        assert_eq!(
            recorded(&s, action),
            [(UUID.to_owned(), status)],
            "the audit log records the {action}"
        );
    }
    assert_eq!(
        s.tenant_log("purge").len(),
        1,
        "the audit log records the purge"
    );
}

#[tokio::test]
async fn live_retention_expires_an_encrypted_vcon() {
    let s = server().await;
    stored(&s).await;
    let store = s.tenants.store(s.tenant).expect("its store");
    let live = Live {
        period: Retention::Days(1),
        since: START,
    };
    assert_eq!(
        store
            .expire_due_until(live, &|| false)
            .expect("a step")
            .expired,
        0,
        "not before its period has passed"
    );
    s.clock.set(START + Duration::days(2));
    assert_eq!(
        store
            .expire_due_until(live, &|| false)
            .expect("a step")
            .expired,
        1,
        "expired once it has"
    );
    assert_eq!(
        get(&s, &s.key(&[Scope::Read]), UUID).await.status(),
        410,
        "an expired vCon is deleted"
    );
    assert_eq!(
        s.tenant_log("expire").len(),
        1,
        "the expiry is in the audit log"
    );
}

/// The first body the server took for a uuid is the vCon: it cannot open
/// two encrypted bodies to see whether they hold the same one. A second
/// write stores nothing and moves no time, by any route.
#[tokio::test]
async fn a_second_write_of_an_encrypted_vcon_changes_neither_its_bytes_nor_its_times() {
    let s = server().await;
    let (body, tag) = stored(&s).await;
    let (reader, writer) = (s.key(&[Scope::Read]), s.key(&[Scope::Write]));
    let listed = || async {
        call(&s, Method::GET, "/vcons", &reader)
            .await
            .json::<Value>()
            .await
            .expect("a page")
    };
    let first = listed().await;
    assert_eq!(first["vcons"][0]["uuid"], UUID, "listed once");
    assert!(
        first["vcons"][0]["stored_at"].is_string(),
        "with the time it was first stored: {first}"
    );
    s.clock.set(START + Duration::days(1));

    let same = post(&s, &writer, body.clone()).await;
    assert_eq!(same.status(), 200, "the same bytes again are the same vCon");
    let mut again = jwe(BARE_UPPER);
    again["ciphertext"] = json!("b3RoZXI");
    let other = post(&s, &writer, bytes(&again)).await;
    assert_eq!(other.status(), 409, "another body for the uuid is refused");
    assert_eq!(problem(other).await, "conflict", "as a conflict");
    for (what, sent) in [
        ("the same bytes", body.clone()),
        ("other bytes", bytes(&again)),
    ] {
        let replaced = s
            .client()
            .put(s.url(&format!("/vcons/{UUID}")))
            .bearer_auth(&writer)
            .header("content-type", "application/vcon")
            .header("if-match", &tag)
            .body(sent)
            .send()
            .await
            .expect("an answer");
        assert_eq!(replaced.status(), 409, "a replace with {what} is refused");
        assert_eq!(
            problem(replaced).await,
            "immutable",
            "a replace with {what}: an encrypted version is never replaced"
        );
    }

    assert_eq!(
        listed().await,
        first,
        "the list shows one vCon, first stored and last changed when it was"
    );
    let read = get(&s, &reader, UUID).await;
    assert_eq!(
        read.headers()["etag"].to_str().expect("etag"),
        tag,
        "its version is the first"
    );
    assert_eq!(
        read.bytes().await.expect("a body").to_vec(),
        body,
        "and its bytes are those first received"
    );
    assert_eq!(
        count(&s, Encrypted::StoredUnchecked),
        1,
        "one encrypted vCon was stored, once"
    );
}

/// The members section 6.3 of core-05 asks of an encrypted vCon, as the
/// routes answer them.
#[tokio::test]
async fn an_encrypted_vcon_is_held_to_the_members_core_05_asks_of_it() {
    let s = server().await;
    let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
    let agreed = json!({"alg": "ECDH-ES", "epk": {"kty": "EC", "crv": "P-256"}});

    // 6.3.2: encrypted_key is there "when the JWE Encrypted Key is not
    // empty". Absent, or the empty string a JOSE library writes: stored.
    let mut empty = jwe(UUID);
    empty["recipients"] = json!([{"header": agreed, "encrypted_key": ""}]);
    let sent = bytes(&empty);
    let answer = post(&s, &writer, sent.clone()).await;
    assert_eq!(answer.status(), 201, "an empty encrypted_key is stored");
    assert_eq!(
        get(&s, &reader, UUID)
            .await
            .bytes()
            .await
            .expect("a body")
            .to_vec(),
        sent,
        "as sent, the empty string kept"
    );
    let mut absent = jwe(OTHER);
    absent["recipients"] = json!([{"header": agreed}]);
    let answer = post(&s, &writer, bytes(&absent)).await;
    assert_eq!(answer.status(), 201, "a recipient with no encrypted_key");
    let mut bare = jwe(THIRD);
    bare["unprotected"]["alg"] = json!("RSA-OAEP");
    bare["recipients"] = json!([{"encrypted_key": "aw"}]);
    let answer = post(&s, &writer, bytes(&bare)).await;
    assert_eq!(answer.status(), 201, "a recipient with no header");

    // 6.3: enc is in the protected header or the unprotected object.
    let mut in_recipient = jwe("01a07da8-c2bb-83e5-b9a2-279e0d16bc49");
    in_recipient["unprotected"]
        .as_object_mut()
        .expect("an object")
        .remove("enc");
    in_recipient["recipients"] = json!([
        {"header": {"alg": "RSA-OAEP", "enc": "A256CBC-HS512"}, "encrypted_key": "aw"}
    ]);
    let answer = post(&s, &writer, bytes(&in_recipient)).await;
    assert_eq!(answer.status(), 422, "enc in a recipient's header alone");
    assert_eq!(
        problem(answer).await,
        "missing-algorithm",
        "enc in a recipient's header does not count"
    );

    // 6.3: iv, ciphertext and tag are there.
    for member in ["iv", "tag"] {
        let mut without = jwe("01a07da8-c2bb-83e5-b9a2-279e0d16bc49");
        without.as_object_mut().expect("an object").remove(member);
        let answer = post(&s, &writer, bytes(&without)).await;
        assert_eq!(answer.status(), 422, "no {member}");
        assert_eq!(problem(answer).await, "bad-jwe", "no {member}");
    }
    assert_eq!(
        get(&s, &reader, "01a07da8-c2bb-83e5-b9a2-279e0d16bc49")
            .await
            .status(),
        404,
        "none of the refused bodies was stored"
    );
}

/// The server's consent record is kept beside the vCon and not inside it,
/// so a tenant that requires consent has it for an encrypted vCon as for
/// any other. What cannot be checked is a lawful basis written inside.
#[tokio::test]
async fn a_tenant_that_requires_consent_requires_it_to_read_an_encrypted_vcon() {
    let s = server().await;
    let (body, _) = stored(&s).await;
    set(&s, &json!({"consent_required": true}));
    let (reader, writer) = (s.key(&[Scope::Read]), s.key(&[Scope::Write]));
    let bare = get(&s, &reader, UUID).await;
    assert_eq!(bare.status(), 400, "a read with no purpose is refused");
    assert_eq!(problem(bare).await, "purpose-required", "the problem");
    let with_purpose = || {
        s.client()
            .get(s.url(&format!("/vcons/{UUID}")))
            .bearer_auth(&reader)
            .header("purpose", "support")
            .send()
    };
    let unrecorded = with_purpose().await.expect("an answer");
    assert_eq!(
        problem(unrecorded).await,
        "consent-required",
        "a purpose with no consent record is refused"
    );
    let granted = s
        .client()
        .put(s.url(&format!("/vcons/{UUID}/consent")))
        .bearer_auth(&writer)
        .header("content-type", "application/json")
        .body(json!({"purposes": ["support"], "scope": "full"}).to_string())
        .send()
        .await
        .expect("an answer");
    assert!(
        granted.status().is_success(),
        "a consent record is kept for it: {granted:?}"
    );
    let read = with_purpose().await.expect("an answer");
    assert_eq!(read.status(), 200, "then the read is answered");
    assert_eq!(
        read.bytes().await.expect("the body").as_ref(),
        body.as_slice(),
        "with the bytes that were sent"
    );
}
