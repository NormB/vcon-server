// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The storage quota over HTTPS (`[limits.quota]`): a store or a replace
//! past it is answered 507 `quota-exceeded`, with the quota and the usage,
//! and keeps nothing; every other route works at the quota.

use reqwest::StatusCode;
use serde_json::Value;

use super::tests::pipeline::{Server, server_quota};
use crate::access::Scope;
use crate::limits::Quota;

/// A vCon of `n` whose body has the same length for every `n` under 256.
fn body(n: u8, subject: &str) -> String {
    format!(
        r#"{{"vcon": "0.4.0", "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc{n:02x}", "created_at": "2026-10-23T12:00:00Z", "subject": "{subject}", "parties": []}}"#
    )
}

async fn post(s: &Server, token: &str, body: String) -> reqwest::Response {
    s.client()
        .post(s.url("/vcons"))
        .bearer_auth(token)
        .header("content-type", "application/vcon")
        .body(body)
        .send()
        .await
        .expect("an answer")
}

async fn quota_problem(answer: reqwest::Response) -> Value {
    assert_eq!(
        answer.status(),
        StatusCode::INSUFFICIENT_STORAGE,
        "{answer:?}"
    );
    assert_eq!(
        answer.headers()["content-type"],
        "application/problem+json",
        "a 507 is a problem document"
    );
    let body: Value = serde_json::from_str(&answer.text().await.expect("text")).expect("JSON");
    assert_eq!(
        body["type"], "https://vcon-server.com/problems/quota-exceeded",
        "the type is quota-exceeded"
    );
    body
}

fn bytes(n: u64) -> Quota {
    Quota {
        bytes: Some(n),
        vcons: None,
    }
}

#[tokio::test]
async fn a_store_within_the_quota_is_created() {
    let one = body(1, "s").len() as u64;
    let s = server_quota(bytes(one)).await;
    let token = s.key(&[Scope::Write]);
    assert_eq!(
        post(&s, &token, body(1, "s")).await.status(),
        StatusCode::CREATED,
        "a body that exactly fills the quota"
    );
}

#[tokio::test]
async fn a_store_past_the_byte_quota_is_refused_with_its_figures() {
    let one = body(1, "s").len() as u64;
    let s = server_quota(bytes(one)).await;
    let token = s.key(&[Scope::Read, Scope::Write]);
    assert_eq!(
        post(&s, &token, body(1, "s")).await.status(),
        StatusCode::CREATED,
        "fills it"
    );
    let refused = quota_problem(post(&s, &token, body(2, "s")).await).await;
    assert_eq!(refused["limit"], "bytes", "the byte quota refused it");
    assert_eq!(refused["used"], one, "the usage before the write");
    assert_eq!(refused["quota"], one, "the quota");
    let listed = s
        .client()
        .get(s.url("/vcons"))
        .bearer_auth(&token)
        .send()
        .await
        .expect("an answer");
    assert_eq!(listed.status(), StatusCode::OK, "a list works at the quota");
    let page: Value = serde_json::from_str(&listed.text().await.expect("text")).expect("JSON");
    assert_eq!(
        page["vcons"].as_array().map(Vec::len),
        Some(1),
        "one vCon kept: {page}"
    );
}

#[tokio::test]
async fn a_store_past_the_vcon_quota_is_refused() {
    let s = server_quota(Quota {
        bytes: None,
        vcons: Some(1),
    })
    .await;
    let token = s.key(&[Scope::Write]);
    assert_eq!(
        post(&s, &token, body(1, "s")).await.status(),
        StatusCode::CREATED,
        "the one"
    );
    let refused = quota_problem(post(&s, &token, body(2, "s")).await).await;
    assert_eq!(refused["limit"], "vcons", "the vCon quota refused it");
    assert_eq!(
        (refused["used"].as_u64(), refused["quota"].as_u64()),
        (Some(1), Some(1)),
        "1 of 1"
    );
}

#[tokio::test]
async fn a_replace_past_the_quota_is_refused() {
    let one = body(1, "s").len() as u64;
    let s = server_quota(bytes(one + 5)).await;
    let token = s.key(&[Scope::Read, Scope::Write]);
    let created = post(&s, &token, body(1, "s")).await;
    assert_eq!(created.status(), StatusCode::CREATED, "the first version");
    let tag = created.headers()["etag"].to_str().expect("text").to_owned();
    let replaced = s
        .client()
        .put(s.url("/vcons/01a07da8-c2bb-83e5-b9a2-279e0d16bc01"))
        .bearer_auth(&token)
        .header("content-type", "application/vcon")
        .header("if-match", tag)
        .body(body(1, "t"))
        .send()
        .await
        .expect("an answer");
    let refused = quota_problem(replaced).await;
    assert_eq!(
        refused["limit"], "bytes",
        "the old version is kept, so the whole body counts"
    );
}

#[tokio::test]
async fn with_no_quota_stores_are_not_limited() {
    let s = server_quota(Quota::default()).await;
    let token = s.key(&[Scope::Write]);
    for n in 1..=5 {
        assert_eq!(
            post(&s, &token, body(n, "s")).await.status(),
            StatusCode::CREATED,
            "store {n}"
        );
    }
}
