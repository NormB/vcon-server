// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The request rates over HTTPS (`[limits.rate]`): a key past its rate,
//! or a tenant past its, is answered 429 `rate-limited` before its body is
//! read or its route runs, and the refusals of a minute are counted as one
//! record. The gate's clock stands still in these tests and moves only when
//! a test moves it.

use std::time::Duration;

use reqwest::StatusCode;
use serde_json::Value;

use super::tests::pipeline::{LIMIT, START, Server, server_rating};
use crate::access::{Scope, Scopes};
use crate::audit::Actor;
use crate::config::RateLimits;
use crate::limits::Rate;

fn rate(per_second: u32, burst: u32) -> Option<Rate> {
    Some(Rate { per_second, burst })
}

fn keys(rate: Option<Rate>) -> RateLimits {
    RateLimits {
        key: rate,
        tenant: None,
    }
}

fn tenants(rate: Option<Rate>) -> RateLimits {
    RateLimits {
        key: None,
        tenant: rate,
    }
}

async fn list(s: &Server, token: &str) -> reqwest::Response {
    s.client()
        .get(s.url("/vcons"))
        .bearer_auth(token)
        .send()
        .await
        .expect("an answer")
}

/// The problem document of a 429, after checking its status and headers.
async fn refused(answer: reqwest::Response) -> (Value, String) {
    assert_eq!(answer.status(), StatusCode::TOO_MANY_REQUESTS, "{answer:?}");
    assert_eq!(
        answer.headers()["content-type"],
        "application/problem+json",
        "a 429 is a problem document"
    );
    let retry = answer
        .headers()
        .get("retry-after")
        .expect("a 429 says when to come back")
        .to_str()
        .expect("text")
        .to_owned();
    let body: Value = serde_json::from_str(&answer.text().await.expect("text")).expect("JSON");
    assert_eq!(
        body["type"], "https://vcon-server.com/problems/rate-limited",
        "the type is rate-limited"
    );
    assert_eq!(body["status"], 429, "the document's status");
    (body, retry)
}

fn operator(s: &Server) -> String {
    s.tenants
        .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
        .expect("an operator key")
        .token
}

/// The counted rate-limited records of the tenant's log.
fn counted(s: &Server) -> Vec<Value> {
    s.tenant_log("rate_limited")
}

// Success.

#[tokio::test]
async fn a_key_within_its_rate_is_answered() {
    let s = server_rating(keys(rate(1, 3))).await;
    let token = s.key(&[Scope::Read]);
    for n in 1..=3 {
        assert_eq!(
            list(&s, &token).await.status(),
            StatusCode::OK,
            "request {n} of a burst of 3"
        );
    }
}

#[tokio::test]
async fn a_key_is_answered_again_once_its_bucket_refills() {
    let s = server_rating(keys(rate(1, 1))).await;
    let token = s.key(&[Scope::Read]);
    assert_eq!(list(&s, &token).await.status(), StatusCode::OK, "the first");
    assert_eq!(
        list(&s, &token).await.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "the second at the same instant"
    );
    s.app.rates.advance(Duration::from_secs(1));
    assert_eq!(
        list(&s, &token).await.status(),
        StatusCode::OK,
        "a second later the key is answered"
    );
}

#[tokio::test]
async fn an_operator_key_has_no_tenant_rate() {
    let s = server_rating(tenants(rate(1, 1))).await;
    let token = operator(&s);
    for n in 1..=3 {
        let answer = s
            .client()
            .get(s.url("/admin/tenants"))
            .bearer_auth(&token)
            .send()
            .await
            .expect("an answer");
        assert_eq!(answer.status(), StatusCode::OK, "operator request {n}");
    }
}

#[tokio::test]
async fn with_no_rate_every_request_is_answered() {
    let s = server_rating(RateLimits::default()).await;
    let token = s.key(&[Scope::Read]);
    for n in 1..=20 {
        assert_eq!(
            list(&s, &token).await.status(),
            StatusCode::OK,
            "request {n}"
        );
    }
    assert!(counted(&s).is_empty(), "no refusal is counted");
}

// Failure.

#[tokio::test]
async fn a_key_past_its_burst_is_refused_with_its_limit_and_wait() {
    let s = server_rating(keys(rate(1, 2))).await;
    let token = s.key(&[Scope::Read]);
    for _ in 0..2 {
        assert_eq!(
            list(&s, &token).await.status(),
            StatusCode::OK,
            "within the burst"
        );
    }
    let (body, retry) = refused(list(&s, &token).await).await;
    assert_eq!(body["limit"], "key", "the key's own rate refused it");
    assert_eq!(body["retry_after_ms"], 1000, "one interval of 1 s is left");
    assert_eq!(retry, "1", "Retry-After is whole seconds");
}

#[tokio::test]
async fn a_tenant_past_its_rate_refuses_its_other_keys() {
    let s = server_rating(tenants(rate(2, 1))).await;
    let (one, two) = (s.key(&[Scope::Read]), s.key(&[Scope::Read]));
    assert_eq!(list(&s, &one).await.status(), StatusCode::OK, "key one");
    let (body, retry) = refused(list(&s, &two).await).await;
    assert_eq!(
        body["limit"], "tenant",
        "the tenant's shared rate refused key two"
    );
    assert_eq!(
        body["retry_after_ms"], 500,
        "at 2 a second, 500 ms are left"
    );
    assert_eq!(retry, "1", "a wait under a second is 1");
}

#[tokio::test]
async fn a_refused_post_is_not_read() {
    let s = server_rating(keys(rate(1, 1))).await;
    let token = s.key(&[Scope::Read, Scope::Write]);
    assert_eq!(
        list(&s, &token).await.status(),
        StatusCode::OK,
        "uses the one token"
    );
    // The head declares a body the size of the limit and sends none of it:
    // a server that read the body would wait for it and answer 408.
    let head = format!(
        "POST /vcons HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/vcon\r\nContent-Length: {LIMIT}\r\n\r\n"
    );
    let status = s.raw_request(&head, b"").await;
    assert!(
        status.starts_with("HTTP/1.1 429"),
        "answered 429 before the body: {status}"
    );
}

#[tokio::test]
async fn a_refused_write_reaches_no_route() {
    let s = server_rating(keys(rate(1, 1))).await;
    let token = s.key(&[Scope::Read, Scope::Write]);
    assert_eq!(
        list(&s, &token).await.status(),
        StatusCode::OK,
        "uses the one token"
    );
    let answer = s
        .client()
        .post(s.url("/vcons"))
        .bearer_auth(&token)
        .header("content-type", "application/vcon")
        .body(format!(
            r#"{{"vcon": "0.4.0", "uuid": "{}", "created_at": "2026-10-23T12:00:00Z", "parties": []}}"#,
            uuid::Uuid::new_v4()
        ))
        .send()
        .await
        .expect("an answer");
    refused(answer).await;
    assert!(
        s.tenant_log("create").is_empty(),
        "Store never saw the create"
    );
}

#[tokio::test]
async fn mcp_past_the_tenant_rate_is_refused_before_rmcp() {
    let s = server_rating(tenants(rate(1, 1))).await;
    let token = s.key(&[Scope::Read]);
    assert_eq!(
        list(&s, &token).await.status(),
        StatusCode::OK,
        "uses the tenant's token"
    );
    let answer = s
        .client()
        .post(s.url("/mcp"))
        .bearer_auth(&token)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
        .send()
        .await
        .expect("an answer");
    let (body, _) = refused(answer).await;
    assert_eq!(
        body["limit"], "tenant",
        "the tenant rate refused the MCP request"
    );
}

#[tokio::test]
async fn a_refusal_by_the_tenant_leaves_the_keys_own_tokens() {
    let s = server_rating(RateLimits {
        key: rate(1, 2),
        tenant: rate(1, 1),
    })
    .await;
    let (one, two) = (s.key(&[Scope::Read]), s.key(&[Scope::Read]));
    assert_eq!(
        list(&s, &one).await.status(),
        StatusCode::OK,
        "empties the tenant"
    );
    let (body, _) = refused(list(&s, &two).await).await;
    assert_eq!(body["limit"], "tenant", "the tenant refuses key two");
    s.app.rates.advance(Duration::from_secs(1));
    assert_eq!(
        list(&s, &two).await.status(),
        StatusCode::OK,
        "the tenant refilled"
    );
    s.app.rates.advance(Duration::from_secs(1));
    assert_eq!(
        list(&s, &two).await.status(),
        StatusCode::OK,
        "key two still had its second token: the refusal cost it none"
    );
}

// Edge.

#[tokio::test]
async fn the_refusals_of_a_minute_are_one_counted_record() {
    let s = server_rating(keys(rate(1, 1))).await;
    let token = s.key(&[Scope::Read]);
    assert_eq!(
        list(&s, &token).await.status(),
        StatusCode::OK,
        "uses the one token"
    );
    for _ in 0..5 {
        refused(list(&s, &token).await).await;
    }
    // The first refusal of a later minute writes the earlier minute's.
    s.clock.set(START + time::Duration::MINUTE);
    refused(list(&s, &token).await).await;
    let records = counted(&s);
    assert_eq!(
        records.len(),
        1,
        "one record for the first minute: {records:?}"
    );
    assert_eq!(records[0]["count"], 5, "it counts the minute's 5 refusals");
    assert_eq!(
        records[0]["status"], 429,
        "under the status that answered them"
    );
}

#[tokio::test]
async fn a_429_lists_in_the_description_of_every_route_it_reaches() {
    // log_request asserts in tests that each answer is one the description
    // lists: a 429 on each kind of route proves it is listed there.
    let s = server_rating(keys(rate(1, 1))).await;
    let token = s.key(&[Scope::Read, Scope::Write, Scope::Audit]);
    let op = operator(&s);
    for (method, path, token) in [
        ("GET", "/vcons", &token),
        ("GET", "/key", &token),
        ("GET", "/audit", &token),
        ("GET", "/health", &token),
        ("GET", "/openapi.json", &token),
        ("GET", "/admin/tenants", &op),
    ] {
        s.app.rates.advance(Duration::from_secs(1));
        let send = |method: &str| {
            s.client()
                .request(method.parse().expect("a method"), s.url(path))
                .bearer_auth(token)
        };
        let first = send(method).send().await.expect("an answer");
        assert_ne!(
            first.status(),
            StatusCode::TOO_MANY_REQUESTS,
            "{method} {path} first"
        );
        let second = send(method).send().await.expect("an answer");
        assert_eq!(
            second.status(),
            StatusCode::TOO_MANY_REQUESTS,
            "{method} {path} second, at the same instant"
        );
    }
}

/// Every operation that asks for a key can be refused for its rate, and the
/// description says so: `rated` stands before the routes, not in each.
#[test]
fn the_description_lists_429_for_every_operation_that_takes_a_key() {
    let api: serde_json::Value = serde_json::from_str(super::OPENAPI).expect("JSON");
    let mut without = Vec::new();
    for (path, item) in api["paths"].as_object().expect("paths") {
        for (method, operation) in item.as_object().expect("a path's operations") {
            let responses = &operation["responses"];
            if responses["401"].is_object() && !responses["429"].is_object() {
                without.push(format!("{method} {path}"));
            }
        }
    }
    assert!(without.is_empty(), "no 429 listed: {without:?}");
}
