// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `POST /legal/person-find` over HTTPS: who may ask, what is refused, and
//! that a withdrawn consent hides nobody.

use serde_json::{Value, json};

use super::tests::pipeline::{Server, problem, server};
use crate::access::Scope;
use crate::audit::Actor;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

async fn store(s: &Server) {
    let vcon = json!({
        "vcon": "0.4.0", "uuid": UUID, "created_at": "2026-10-23T12:00:00Z",
        "parties": [{"name": "Caller Example", "tel": "+15555550101"}],
    });
    let answer = s
        .client()
        .post(s.url("/vcons"))
        .bearer_auth(s.key(&[Scope::Write]))
        .header("content-type", "application/vcon")
        .body(vcon.to_string())
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 201, "stored");
}

async fn ask(s: &Server, token: &str, media: &str, body: String) -> reqwest::Response {
    s.client()
        .post(s.url("/legal/person-find"))
        .bearer_auth(token)
        .header("content-type", media)
        .body(body)
        .send()
        .await
        .expect("an answer")
}

fn caller() -> Value {
    json!({"person": {"tel": ["001 555 555 0101"]}})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_legal_key_finds_the_person_and_reads_no_number() {
    let s = server().await;
    store(&s).await;
    let answer = ask(
        &s,
        &s.key(&[Scope::Legal]),
        "application/json",
        caller().to_string(),
    )
    .await;
    assert_eq!(answer.status(), 200, "answered");
    let text = answer.text().await.expect("text");
    assert!(
        !text.contains("0101") && !text.contains("Caller"),
        "nobody is named: {text}"
    );
    let found: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(found["found"][0]["uuid"], UUID, "the vCon");
    assert_eq!(
        found["found"][0]["parties"],
        json!([{"party": 0, "match": "certain", "by": ["tel"], "erase": "ready"}]),
        "the place"
    );
    assert_eq!(
        (&found["looked_at"], &found["next"]),
        (&json!(1), &Value::Null),
        "all of it"
    );
}

/// Whoever withdraws consent often asks for erasure next.
#[tokio::test(flavor = "multi_thread")]
async fn a_withdrawn_consent_and_a_missing_one_hide_nobody() {
    let s = server().await;
    s.tenants
        .set_settings(Actor::Cli, s.tenant, &json!({"consent_required": true}))
        .expect("the setting");
    store(&s).await;
    let key = s.key(&[Scope::Write, Scope::Legal]);
    let path = s.url(&format!("/vcons/{UUID}/consent"));
    for withdrawn in [false, true] {
        if withdrawn {
            let record = json!({"purposes": ["support"], "scope": "full"});
            let set = s
                .client()
                .put(&path)
                .bearer_auth(&key)
                .json(&record)
                .send()
                .await;
            assert_eq!(set.expect("an answer").status(), 200, "set");
            let gone = s.client().delete(&path).bearer_auth(&key).send().await;
            assert_eq!(gone.expect("an answer").status(), 204, "withdrawn");
        }
        let answer = ask(&s, &key, "application/json", caller().to_string()).await;
        let found: Value = answer.json().await.expect("JSON");
        assert_eq!(found["found"][0]["uuid"], UUID, "withdrawn: {withdrawn}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn another_key_may_not_ask() {
    let s = server().await;
    for scope in [Scope::Read, Scope::Write, Scope::Delete, Scope::Audit] {
        let answer = ask(
            &s,
            &s.key(&[scope]),
            "application/json",
            caller().to_string(),
        )
        .await;
        assert_eq!(answer.status(), 403, "{scope:?}");
        assert_eq!(problem(answer).await, "forbidden", "{scope:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_cannot_be_read_is_refused() {
    let s = server().await;
    let key = s.key(&[Scope::Legal]);
    for body in [
        "{}".to_owned(),
        "no JSON".to_owned(),
        json!({"person": {"tel": ["call me"]}}).to_string(),
        json!({"person": {"tel": ["+15555550101"]}, "after": "x"}).to_string(),
        // The mark of another person's run.
        json!({"person": {"tel": ["+15555550101"]},
            "after": format!("{}.{}", "A".repeat(32), "0".repeat(16))})
        .to_string(),
        json!({"person": {"tel": ["+15555550101"]}, "until": "2026"}).to_string(),
        json!({"person": {"name": ["a".repeat(20_000)]}}).to_string(),
    ] {
        let answer = ask(&s, &key, "application/json", body).await;
        assert_eq!(answer.status(), 400, "refused");
        assert_eq!(problem(answer).await, "bad-query", "refused");
    }
    let answer = ask(&s, &key, "text/plain", caller().to_string()).await;
    assert_eq!(answer.status(), 415, "the media type");
    assert_eq!(
        problem(answer).await,
        "unsupported-media-type",
        "the media type"
    );
}
