// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `GET /vcons` and `POST /vcons/search` of a tenant that requires
//! consent: the purpose they need, which vCons they show, and that nothing
//! in an answer tells of the others.

use serde_json::{Value, json};

use super::reveal_routes::{call, stored_as};
use super::tests::pipeline::{Server, problem, server, server_searching};
use crate::access::Scope;
use crate::audit::Actor;
use crate::search::Settings;

fn uuid(n: u32) -> String {
    format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
}

fn require(s: &Server, on: bool) {
    s.tenants
        .set_settings(Actor::Cli, s.tenant, &json!({ "consent_required": on }))
        .expect("the setting");
}

/// Stores vCon `n`, which says "apples", with the consent record given.
async fn store(s: &Server, n: u32, record: Option<Value>) {
    let vcon = json!({
        "vcon": "0.4.0",
        "uuid": uuid(n),
        "created_at": "2026-10-23T12:00:00Z",
        "parties": [{"name": "Agent Example"}],
        "dialog": [{"type": "text", "start": "2026-10-23T12:00:00Z", "parties": [0],
                    "mediatype": "text/plain", "encoding": "none", "body": "about apples"}],
    });
    stored_as(s, "application/vcon", vcon.to_string().into_bytes()).await;
    if let Some(record) = record {
        let answer = s
            .client()
            .put(s.url(&format!("/vcons/{}/consent", uuid(n))))
            .bearer_auth(s.key(&[Scope::Write]))
            .json(&record)
            .send()
            .await
            .expect("an answer");
        assert_eq!(answer.status(), 200, "the record of {n} is set");
    }
}

/// Eight vCons, of which a list for `support` may show 1, 5 and 6 and a
/// search 1 and 6.
async fn eight(s: &Server) {
    let full = json!({"purposes": ["support"], "scope": "full"});
    store(s, 1, Some(full.clone())).await;
    store(s, 2, None).await;
    store(
        s,
        3,
        Some(json!({"purposes": ["billing"], "scope": "full"})),
    )
    .await;
    store(
        s,
        4,
        Some(json!({"purposes": ["support", "expired"], "scope": "full",
                            "expires_at": "2020-01-01T00:00:00Z"})),
    )
    .await;
    store(
        s,
        5,
        Some(json!({"purposes": ["support"], "scope": "summary"})),
    )
    .await;
    store(s, 6, Some(full)).await;
    let two = json!({"purposes": ["support", "revoked"], "scope": "full"});
    store(s, 7, Some(two)).await;
    let path = format!("/vcons/{}/consent", uuid(7));
    let revoked = call(s, reqwest::Method::DELETE, &path, &s.key(&[Scope::Write])).await;
    assert_eq!(revoked.status(), 204, "7 is revoked");
    store(s, 8, None).await;
}

async fn list(s: &Server, token: &str, query: &str, purpose: Option<&str>) -> reqwest::Response {
    let mut request = s
        .client()
        .get(s.url(&format!("/vcons{query}")))
        .bearer_auth(token);
    if let Some(purpose) = purpose {
        request = request.header("Purpose", purpose);
    }
    request.send().await.expect("an answer")
}

async fn search(
    s: &Server,
    token: &str,
    extra: &Value,
    purpose: Option<&str>,
) -> reqwest::Response {
    let mut body = json!({"text": "apples", "since": "2026-10-23T00:00:00Z",
                          "until": "2026-10-24T00:00:00Z"});
    body.as_object_mut()
        .expect("an object")
        .extend(extra.as_object().expect("an object").clone());
    let mut request = s
        .client()
        .post(s.url("/vcons/search"))
        .bearer_auth(token)
        .json(&body);
    if let Some(purpose) = purpose {
        request = request.header("Purpose", purpose);
    }
    request.send().await.expect("an answer")
}

/// The uuids of the entries of `name` in an answer, sorted.
async fn uuids(answer: reqwest::Response, name: &str) -> Vec<String> {
    assert_eq!(answer.status(), 200, "answered");
    named(&answer.json().await.expect("JSON"), name)
}

fn named(answer: &Value, name: &str) -> Vec<String> {
    let mut found: Vec<String> = answer[name]
        .as_array()
        .expect("an array")
        .iter()
        .map(|v| v["uuid"].as_str().expect("a uuid").to_owned())
        .collect();
    found.sort_unstable();
    found
}

fn searching() -> Settings {
    Settings {
        enabled: true,
        ..Settings::default()
    }
}

/// The records of `action`: each status and purpose.
fn records(s: &Server, action: &str) -> Vec<(u64, Value)> {
    let store = s.tenants.store(s.tenant).expect("its store");
    store
        .records()
        .into_iter()
        .filter(|r| r["action"] == action)
        .map(|r| {
            let purpose = r.get("purpose").cloned().unwrap_or(Value::Null);
            (r["status"].as_u64().expect("a status"), purpose)
        })
        .collect()
}

#[tokio::test]
async fn a_tenant_that_does_not_require_consent_lists_and_searches_as_before() {
    let s = server_searching(searching()).await;
    eight(&s).await;
    let reader = s.key(&[Scope::Read]);
    for purpose in [None, Some("anything")] {
        let listed = uuids(list(&s, &reader, "", purpose).await, "vcons").await;
        assert_eq!(listed.len(), 8, "every vCon, with {purpose:?}");
        let found = uuids(search(&s, &reader, &json!({}), purpose).await, "hits").await;
        assert_eq!(found.len(), 8, "every vCon, with {purpose:?}");
    }
    assert_eq!(
        records(&s, "list"),
        [(200, Value::Null), (200, json!("anything"))],
        "a purpose named is recorded"
    );
}

#[tokio::test]
async fn a_list_and_a_search_need_a_purpose_when_consent_is_required() {
    let s = server_searching(searching()).await;
    eight(&s).await;
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    for answer in [
        list(&s, &reader, "", None).await,
        search(&s, &reader, &json!({}), None).await,
    ] {
        assert_eq!(answer.status(), 400, "refused");
        assert_eq!(
            answer.headers()["content-type"],
            "application/problem+json",
            "with a problem document"
        );
        let told: Value = answer.json().await.expect("JSON");
        assert_eq!(
            told["type"], "https://vcon-server.com/problems/purpose-required",
            "that names the purpose"
        );
        assert!(
            told["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("the header Purpose")),
            "it says where the purpose goes: {told}"
        );
        // Not "expired" of 4, nor "revoked" of 7.
        assert_eq!(told["purposes"], json!(["billing", "support"]), "{told}");
    }
    // One that is no token is wrong on any tenant, as for a read.
    for on in [true, false] {
        require(&s, on);
        for answer in [
            list(&s, &reader, "", Some("two words")).await,
            search(&s, &reader, &json!({}), Some("two words")).await,
        ] {
            assert_eq!(problem(answer).await, "purpose-required", "required: {on}");
        }
    }
    for action in ["list", "search"] {
        assert_eq!(
            records(&s, action),
            [(400, Value::Null), (400, Value::Null), (400, Value::Null)],
            "{action}: each refusal is recorded"
        );
    }
}

#[tokio::test]
async fn a_list_shows_what_a_masked_view_would_and_a_search_what_a_full_read_would() {
    let s = server_searching(searching()).await;
    eight(&s).await;
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    let listed = uuids(list(&s, &reader, "", Some("support")).await, "vcons").await;
    assert_eq!(
        listed,
        [uuid(1), uuid(5), uuid(6)],
        "the list holds those whose record allows it"
    );
    let answer = search(&s, &reader, &json!({}), Some("support")).await;
    let answer: Value = answer.json().await.expect("JSON");
    assert_eq!(
        named(&answer, "hits"),
        [uuid(1), uuid(6)],
        "the search only those of scope full"
    );
    assert_eq!(answer["scanned"], 2, "the others are not counted: {answer}");
    assert_eq!(answer["stopped"], "end", "{answer}");
    for purpose in ["marketing", "billing."] {
        let listed = uuids(list(&s, &reader, "", Some(purpose)).await, "vcons").await;
        assert!(listed.is_empty(), "{purpose}: no record lists it");
    }
    assert_eq!(
        records(&s, "list")[0],
        (200, json!("support")),
        "the list is recorded with its purpose"
    );
    assert_eq!(
        records(&s, "search"),
        [(200, json!("support"))],
        "and so is the search"
    );
    assert_eq!(
        records(&s, "search_hit"),
        [(200, json!("support")), (200, json!("support"))],
        "and each hit"
    );
}

/// A page is full of what is allowed, however many others lie between, and
/// its cursor is that of a vCon it shows: a cursor is no secret, and holds
/// a uuid and a time.
#[tokio::test]
async fn pages_hold_each_allowed_vcon_once_and_no_cursor_names_another() {
    let s = server_searching(searching()).await;
    eight(&s).await;
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    let shown = [uuid(1), uuid(5), uuid(6)];
    let mut seen = Vec::new();
    let mut query = "?limit=1".to_owned();
    loop {
        let answer = list(&s, &reader, &query, Some("support")).await;
        let page: Value = answer.json().await.expect("JSON");
        let one = named(&page, "vcons");
        assert_eq!(one.len(), 1, "no page is short: {page}");
        seen.extend(one);
        let Some(next) = page["next"].as_str() else {
            break;
        };
        assert!(names_only(next, &shown), "{next}");
        query = format!("?limit=1&cursor={next}");
    }
    seen.sort_unstable();
    assert_eq!(seen, shown, "each once");

    let mut found = Vec::new();
    let mut extra = json!({"scan": 1});
    loop {
        let answer = search(&s, &reader, &extra, Some("support")).await;
        let page: Value = answer.json().await.expect("JSON");
        found.extend(named(&page, "hits"));
        let Some(next) = page["next"].as_str() else {
            break;
        };
        assert!(names_only(next, &shown), "{next}");
        extra = json!({"scan": 1, "cursor": next});
    }
    found.sort_unstable();
    assert_eq!(found, [uuid(1), uuid(6)], "both records allow it");
}

/// Whether the uuid in the text of `cursor` is one of `shown`.
fn names_only(cursor: &str, shown: &[String]) -> bool {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(cursor)
        .expect("base64url");
    let uuid = uuid::Uuid::from_slice(&bytes[8..]).expect("a uuid");
    shown.contains(&uuid.to_string())
}

/// More vCons without consent than one step of the scan reads.
#[tokio::test]
async fn a_long_run_of_vcons_without_consent_is_passed_over() {
    let s = server().await;
    let full = json!({"purposes": ["support"], "scope": "full"});
    store(&s, 1, Some(full)).await;
    for n in 2..140 {
        store(
            &s,
            n,
            Some(json!({"purposes": ["billing"], "scope": "full"})),
        )
        .await;
    }
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    let answer = list(&s, &reader, "?limit=1", Some("support")).await;
    let page: Value = answer.json().await.expect("JSON");
    assert_eq!(
        named(&page, "vcons"),
        [uuid(1)],
        "the vCon whose record allows it"
    );
    assert_eq!(page["next"], Value::Null, "and there is no more");
}
