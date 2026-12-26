// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The MCP tool `vcon_search`: the route's search (api/search_route.rs),
//! listed only while search is on.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::tests::{Server, list_tools, server, serving_searching};
use crate::access::{Plane, Scope};
use crate::api;
use crate::search::Settings;
use crate::store::Caller as StoreCaller;

const SINCE: &str = "2026-10-25T00:00:00Z";
const UNTIL: &str = "2026-10-26T00:00:00Z";
const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

/// Stores a vCon with this subject in the server's tenant.
fn store(s: &Server, subject: &str) {
    let body = serde_json::to_vec(&json!({
        "vcon": "0.4.0",
        "uuid": UUID,
        "created_at": "2026-10-25T12:00:00Z",
        "subject": subject,
        "parties": [],
    }))
    .expect("JSON");
    let found = vcon::read::inspect(
        &body,
        None,
        &vcon::read::Limits::new(1 << 20),
        &BTreeSet::new(),
    )
    .expect("a vCon");
    let key = crate::access::parse(&s.key(&[Scope::Write])).expect("a key");
    let store = s.tenants.store(s.tenant).expect("a store");
    store
        .create(&StoreCaller { key }, &found, &body)
        .expect("stored");
}

fn call(arguments: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 12,
        "method": "tools/call",
        "params": {"name": "vcon_search", "arguments": arguments},
    })
}

fn asked(text: &str) -> Value {
    json!({"text": text, "since": SINCE, "until": UNTIL})
}

fn named(name: &str) -> String {
    format!("https://vcon-server.com/problems/{name}")
}

/// The tool's result object, asserting it is not an error.
async fn result(s: &Server, token: &str, arguments: &Value) -> Value {
    let a = s.post(Some(token), &call(arguments), &[]).await;
    let result = &a.body["result"];
    assert_ne!(result["isError"], true, "{result}");
    result["structuredContent"].clone()
}

/// The problem a call answered with, as a result or as a refusal.
async fn problem(s: &Server, token: &str, arguments: &Value) -> Value {
    let a = s.post(Some(token), &call(arguments), &[]).await;
    if a.body["result"]["isError"] == true {
        a.body["result"]["structuredContent"]["type"].clone()
    } else {
        a.body["error"]["data"]["type"].clone()
    }
}

async fn tool_names(s: &Server, token: &str) -> Vec<String> {
    let a = s.post(Some(token), &list_tools(), &[]).await;
    a.body["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|t| t["name"].as_str().expect("a name").to_owned())
        .collect()
}

async fn off() -> Server {
    serving_searching(
        api::router,
        crate::mcp::Limits::DEFAULT,
        Plane::Both,
        Settings::DEFAULT,
    )
    .await
}

// Success.

#[tokio::test]
async fn vcon_search_answers_the_hits_and_records_them() {
    let s = server().await;
    store(&s, "refund asked");
    let got = result(&s, &s.key(&[Scope::Read]), &asked("refund")).await;
    assert_eq!(got["hits"][0]["uuid"], UUID, "the hit");
    assert_eq!(
        got["hits"][0]["parts"],
        json!({"subject": 1}),
        "in its subject"
    );
    assert_eq!(
        (got["scanned"].clone(), got["stopped"].clone()),
        (json!(1), json!("end")),
        "the window"
    );
    assert_eq!(s.tenant_log("search").len(), 1, "the search recorded");
    assert_eq!(s.tenant_log("search_hit").len(), 1, "the hit recorded");
}

#[tokio::test]
async fn vcon_search_needs_a_purpose_and_finds_only_what_it_allows() {
    let s = server().await;
    store(&s, "refund asked");
    let reader = s.key(&[Scope::Read]);
    let key = crate::access::parse(&s.key(&[Scope::Write])).expect("a key");
    let record =
        crate::consent::Consent::from_request(br#"{"purposes":["support"],"scope":"full"}"#)
            .expect("a record");
    s.tenants
        .store(s.tenant)
        .expect("a store")
        .set_consent(&StoreCaller { key }, UUID.parse().expect("a uuid"), &record)
        .expect("the record is kept");
    s.tenants
        .set_settings(
            crate::audit::Actor::Cli,
            s.tenant,
            &json!({"consent_required": true}),
        )
        .expect("the setting");
    assert_eq!(
        problem(&s, &reader, &asked("refund")).await,
        named("purpose-required"),
        "no purpose"
    );
    for (purpose, count) in [("support", 1), ("billing", 0)] {
        let mut arguments = asked("refund");
        arguments["purpose"] = json!(purpose);
        let got = result(&s, &reader, &arguments).await;
        assert_eq!(got["hits"].as_array().map(Vec::len), Some(count), "{got}");
        assert_eq!(got["scanned"], count, "{purpose}: nor is it counted");
    }
}

#[tokio::test]
async fn vcon_search_is_listed_for_a_read_key_while_search_is_on() {
    let s = server().await;
    let search = "vcon_search".to_owned();
    assert!(
        tool_names(&s, &s.key(&[Scope::Read]))
            .await
            .contains(&search),
        "listed"
    );
    assert!(
        !tool_names(&s, &s.key(&[Scope::Write]))
            .await
            .contains(&search),
        "read only"
    );
}

// Failure.

#[tokio::test]
async fn with_search_off_the_tool_is_not_listed_and_a_call_is_unknown() {
    let s = off().await;
    let token = s.key(&[Scope::Read]);
    assert!(
        !tool_names(&s, &token)
            .await
            .contains(&"vcon_search".to_owned()),
        "not listed"
    );
    assert_eq!(
        problem(&s, &token, &asked("refund")).await,
        named("unknown-tool"),
        "unknown"
    );
    assert!(s.tenant_log("search").is_empty(), "no search record");
}

#[tokio::test]
async fn a_bad_search_is_a_bad_query_recorded_as_search() {
    let s = server().await;
    let token = s.key(&[Scope::Read]);
    for bad in [
        json!({"text": "refund"}),
        json!({"text": "refund", "since": SINCE, "limit": 1}),
    ] {
        assert_eq!(problem(&s, &token, &bad).await, named("bad-query"), "{bad}");
    }
    let searches = s.tenant_log("search");
    assert_eq!(searches.len(), 2, "both recorded: {searches:?}");
    assert!(searches.iter().all(|r| r["status"] == 400), "as 400");
}

#[tokio::test]
async fn an_operator_key_may_not_call_vcon_search() {
    let s = server().await;
    assert_eq!(
        problem(&s, &s.operator(), &asked("refund")).await,
        named("forbidden"),
        "no tenant"
    );
    assert!(s.tenant_log("search").is_empty(), "no tenant record");
}

#[tokio::test]
async fn a_key_past_its_minute_is_limited_over_mcp_too() {
    let settings = Settings {
        enabled: true,
        per_key: 1,
        ..Settings::DEFAULT
    };
    let s = serving_searching(
        api::router,
        crate::mcp::Limits::DEFAULT,
        Plane::Both,
        settings,
    )
    .await;
    let token = s.key(&[Scope::Read]);
    result(&s, &token, &asked("refund")).await;
    for _ in 0..2 {
        assert_eq!(
            problem(&s, &token, &asked("refund")).await,
            named("search-limited"),
            "limited"
        );
    }
    let limited: Vec<Value> = s
        .tenant_log("search")
        .into_iter()
        .filter(|r| r["status"] == 429)
        .collect();
    let total: u64 = limited
        .iter()
        .map(|r| r["count"].as_u64().unwrap_or(1))
        .sum();
    assert_eq!(
        total, 2,
        "the first recorded, the second counted: {limited:?}"
    );
}

// Edge: the answer is held to mcp.response_bytes.

/// Stores `n` vCons whose subject holds "refund", uuids ending 1..=n.
fn refunds(s: &Server, n: u32) {
    let key = crate::access::parse(&s.key(&[Scope::Write])).expect("a key");
    let store = s.tenants.store(s.tenant).expect("a store");
    for k in 1..=n {
        let body = serde_json::to_vec(&json!({
            "vcon": "0.4.0",
            "uuid": format!("01a07da8-c2bb-83e5-b9a2-{k:012x}"),
            "created_at": "2026-10-25T12:00:00Z",
            "subject": "refund asked",
            "parties": [],
        }))
        .expect("JSON");
        let found = vcon::read::inspect(
            &body,
            None,
            &vcon::read::Limits::new(1 << 20),
            &BTreeSet::new(),
        )
        .expect("a vCon");
        store
            .create(&StoreCaller { key }, &found, &body)
            .expect("stored");
    }
}

/// A server with search on whose MCP answers are held to `bytes`.
async fn held_to(bytes: usize) -> Server {
    let limits = crate::mcp::Limits {
        response_bytes: bytes,
        ..crate::mcp::Limits::DEFAULT
    };
    let settings = Settings {
        enabled: true,
        ..Settings::DEFAULT
    };
    serving_searching(api::router, limits, Plane::Both, settings).await
}

/// The budget of an answer with room for exactly `hits` hits.
fn room_for(hits: usize) -> usize {
    crate::store::frame_most() + hits * crate::store::hit_most()
}

fn text_len(value: &Value) -> usize {
    serde_json::to_string(value).expect("JSON").len()
}

#[tokio::test]
async fn an_answer_at_exactly_the_response_budget_holds_the_hits_that_fit() {
    let budget = room_for(3);
    let s = held_to(budget).await;
    refunds(&s, 5);
    let got = result(&s, &s.key(&[Scope::Read]), &asked("refund")).await;
    assert_eq!(
        got["hits"].as_array().map(Vec::len),
        Some(3),
        "three fit: {got}"
    );
    assert_eq!(got["stopped"], "hits", "stopped at the hits that fit");
    assert!(got["next"].is_string(), "a cursor to go on: {got}");
    assert!(text_len(&got) <= budget, "{} <= {budget}", text_len(&got));
}

#[tokio::test]
async fn an_answer_one_byte_under_the_budget_holds_one_hit_fewer() {
    let budget = room_for(3) - 1;
    let s = held_to(budget).await;
    refunds(&s, 5);
    let got = result(&s, &s.key(&[Scope::Read]), &asked("refund")).await;
    assert_eq!(
        got["hits"].as_array().map(Vec::len),
        Some(2),
        "two fit: {got}"
    );
    assert_eq!(got["stopped"], "hits", "stopped at the hits that fit");
    assert!(text_len(&got) <= budget, "{} <= {budget}", text_len(&got));
}

#[tokio::test]
async fn a_caller_asking_fewer_hits_than_fit_gets_what_it_asked() {
    let s = held_to(room_for(3)).await;
    refunds(&s, 5);
    let mut args = asked("refund");
    args["hits"] = json!(1);
    let got = result(&s, &s.key(&[Scope::Read]), &args).await;
    assert_eq!(
        got["hits"].as_array().map(Vec::len),
        Some(1),
        "the one asked: {got}"
    );
}

#[tokio::test]
async fn following_next_under_the_budget_covers_every_hit_once() {
    let s = held_to(room_for(2)).await;
    refunds(&s, 5);
    let token = s.key(&[Scope::Read]);
    let (mut args, mut seen) = (asked("refund"), Vec::new());
    for _ in 0..5 {
        let got = result(&s, &token, &args).await;
        let hits = got["hits"].as_array().expect("hits").clone();
        seen.extend(
            hits.iter()
                .map(|h| h["uuid"].as_str().expect("a uuid").to_owned()),
        );
        match got["next"].as_str() {
            Some(next) => args["cursor"] = json!(next),
            None => break,
        }
    }
    let mut sorted = seen.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(
        (seen.len(), sorted.len()),
        (5, 5),
        "each of five once: {seen:?}"
    );
}

#[tokio::test]
async fn rest_is_not_held_to_mcps_response_budget() {
    let s = held_to(room_for(1)).await;
    refunds(&s, 5);
    let answer = s
        .client()
        .post(s.url().replace("/mcp", "/vcons/search"))
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", s.key(&[Scope::Read])))
        .body(asked("refund").to_string())
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status().as_u16(), 200, "answered");
    let got: Value = answer.json().await.expect("JSON");
    assert_eq!(
        got["hits"].as_array().map(Vec::len),
        Some(5),
        "all five over REST: {got}"
    );
}

#[tokio::test]
async fn the_search_text_is_in_no_record_over_mcp() {
    let s = server().await;
    store(&s, "zebra-term");
    result(&s, &s.key(&[Scope::Read]), &asked("zebra-term")).await;
    let all = serde_json::to_string(&s.tenants.store(s.tenant).expect("a store").records())
        .expect("JSON");
    assert!(!all.contains("zebra"), "{all}");
}
