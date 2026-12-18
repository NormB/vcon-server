// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `POST /vcons/search` over HTTPS: who may search, every bound and
//! refusal, and what is recorded. The scan itself is tested in
//! store/search_tests.rs, the request rule in search/tests.rs.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::tests::pipeline::{START, Server, problem, server, server_searching};
use crate::access::{Scope, Scopes};
use crate::audit::Actor;
use crate::search::{BODY_LIMIT, Settings};

/// The window every test searches: the day around the test clock's start.
const SINCE: &str = "2026-10-23T00:00:00Z";
const UNTIL: &str = "2026-10-24T00:00:00Z";

fn uuid(n: u32) -> String {
    format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
}

/// vCon `n` with this subject and dialog text.
fn vcon(n: u32, subject: &str, said: &str) -> Value {
    json!({
        "vcon": "0.4.0",
        "uuid": uuid(n),
        "created_at": "2026-10-23T12:00:00Z",
        "subject": subject,
        "parties": [{"name": "Agent Example", "tel": "+15555550101"}],
        "dialog": [{"type": "text", "start": "2026-10-23T12:00:00Z", "parties": [0],
                    "mediatype": "text/plain", "encoding": "none", "body": said}],
    })
}

/// Stores vCon `n` with a key of the server's tenant.
async fn store(s: &Server, n: u32, subject: &str, said: &str) {
    store_with(s, &s.key(&[Scope::Write]), n, subject, said).await;
}

async fn store_with(s: &Server, token: &str, n: u32, subject: &str, said: &str) {
    let answer = s
        .client()
        .post(s.url("/vcons"))
        .bearer_auth(token)
        .header("content-type", "application/vcon")
        .body(vcon(n, subject, said).to_string())
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 201, "vCon {n} is stored");
}

/// A search body for `text` over the test window, with `extra` fields.
fn body(text: &str, extra: &Value) -> Value {
    let mut body = json!({"text": text, "since": SINCE, "until": UNTIL});
    if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        body.extend(extra.clone());
    }
    body
}

async fn post_raw(s: &Server, token: &str, media: &str, bytes: Vec<u8>) -> reqwest::Response {
    s.client()
        .post(s.url("/vcons/search"))
        .bearer_auth(token)
        .header("content-type", media)
        .body(bytes)
        .send()
        .await
        .expect("an answer")
}

async fn post(s: &Server, token: &str, body: &Value) -> reqwest::Response {
    post_raw(s, token, "application/json", body.to_string().into_bytes()).await
}

/// The 200 answer to a search, as JSON.
async fn found(s: &Server, token: &str, body: &Value) -> Value {
    let answer = post(s, token, body).await;
    assert_eq!(answer.status(), 200, "answered: {answer:?}");
    serde_json::from_str(&answer.text().await.expect("text")).expect("JSON")
}

fn hit_uuids(found: &Value) -> Vec<String> {
    found["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .map(|h| h["uuid"].as_str().expect("a uuid").to_owned())
        .collect()
}

fn reader(s: &Server) -> String {
    s.key(&[Scope::Read])
}

/// Settings turned on, with room for many calls a minute.
fn roomy() -> Settings {
    Settings {
        enabled: true,
        per_key: 600,
        per_tenant: 6000,
        ..Settings::DEFAULT
    }
}

/// Every file under `dir`, by path.
fn files(dir: &Path) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(at) = todo.pop() {
        for entry in std::fs::read_dir(&at).expect("a directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                todo.push(path);
            } else {
                all.insert(path.display().to_string());
            }
        }
    }
    all
}

// Success.

#[tokio::test]
async fn a_search_answers_the_hits_of_its_window_newest_first() {
    let s = server().await;
    store(&s, 1, "refund asked", "hello").await;
    store(&s, 2, "other", "nothing").await;
    store(&s, 3, "other", "the refund was sent").await;
    let got = found(&s, &reader(&s), &body("refund", &json!({}))).await;
    assert_eq!(hit_uuids(&got), vec![uuid(3), uuid(1)], "newest first");
    assert_eq!(
        got["hits"][0]["parts"],
        json!({"dialog": 1}),
        "3 in its dialog"
    );
    assert_eq!(
        got["hits"][1]["parts"],
        json!({"subject": 1}),
        "1 in its subject"
    );
    assert_eq!(
        (got["scanned"].clone(), got["stopped"].clone()),
        (json!(3), json!("end")),
        "all scanned"
    );
    assert_eq!(
        got["window"],
        json!({"since": SINCE, "until": UNTIL}),
        "the window"
    );
}

#[tokio::test]
async fn a_search_is_recorded_with_its_window_and_each_hit_with_its_version() {
    let s = server().await;
    store(&s, 1, "refund", "x").await;
    let got = found(&s, &reader(&s), &body("refund", &json!({}))).await;
    let searches = s.tenant_log("search");
    assert_eq!(searches.len(), 1, "one search record: {searches:?}");
    assert_eq!(searches[0]["status"], 200, "answered");
    assert_eq!(
        searches[0]["target"],
        format!("{SINCE}/{UNTIL}"),
        "the window"
    );
    let hits = s.tenant_log("search_hit");
    assert_eq!(hits.len(), 1, "one hit record: {hits:?}");
    assert_eq!(hits[0]["target"], uuid(1), "the hit");
    assert_eq!(
        hits[0]["version"], got["hits"][0]["version"],
        "under the version answered"
    );
}

#[tokio::test]
async fn a_party_number_is_found() {
    let s = server().await;
    store(&s, 1, "other", "x").await;
    let got = found(
        &s,
        &reader(&s),
        &body("555-0101", &json!({"match": "substring"})),
    )
    .await;
    assert!(hit_uuids(&got).is_empty(), "the stored form has no hyphens");
    let got = found(&s, &reader(&s), &body("+15555550101", &json!({}))).await;
    assert_eq!(
        got["hits"][0]["parts"],
        json!({"parties": 1}),
        "the tel matched"
    );
}

#[tokio::test]
async fn following_next_covers_the_window_exactly_once() {
    let s = server_searching(roomy()).await;
    for n in 1..=5 {
        store(&s, n, "refund", "x").await;
    }
    let token = reader(&s);
    let (mut seen, mut cursor) = (Vec::new(), Value::Null);
    for call in 0..10 {
        let got = found(
            &s,
            &token,
            &body("refund", &json!({"scan": 2, "cursor": cursor})),
        )
        .await;
        seen.extend(hit_uuids(&got));
        cursor = got["next"].clone();
        if cursor.is_null() {
            assert_eq!(got["stopped"], "end", "the last call ends the window");
            break;
        }
        assert!(call < 9, "the cursors end");
    }
    assert_eq!(
        seen,
        (1..=5).rev().map(uuid).collect::<Vec<_>>(),
        "each once, newest first"
    );
}

#[tokio::test]
async fn a_window_without_until_ends_at_the_servers_clock() {
    let s = server().await;
    store(&s, 1, "refund", "x").await;
    s.clock.set(START + time::Duration::hours(1));
    let got = found(&s, &reader(&s), &json!({"text": "refund", "since": SINCE})).await;
    assert_eq!(hit_uuids(&got), vec![uuid(1)], "stored before now");
    // The test clock moves on a microsecond at each reading.
    let until = got["window"]["until"].as_str().expect("a time");
    assert!(
        until.starts_with("2026-10-23T13:00:00"),
        "now ends the window: {until}"
    );
}

/// One hour, in the nanoseconds the catalog's clock is stepped by.
const HOUR_NANOS: i64 = 3_600_000_000_000;

#[tokio::test]
async fn a_window_without_until_ends_at_the_catalogs_clock() {
    // A database keeps stored times by its own clock, which can be ahead
    // of this host's: the default end is that clock, or a vCon stored a
    // moment ago by another server would be outside the window.
    let s = server().await;
    store(&s, 1, "refund", "x").await;
    s.tenants
        .store(s.tenant)
        .expect("its store")
        .step_clock(vec![HOUR_NANOS]);
    let got = found(&s, &reader(&s), &json!({"text": "refund", "since": SINCE})).await;
    let until = got["window"]["until"].as_str().expect("a time");
    assert!(
        until.starts_with("2026-10-23T13:00:00"),
        "the catalog's clock, an hour past this host's, ends the window: {until}"
    );
    assert_eq!(
        hit_uuids(&got),
        vec![uuid(1)],
        "stored before the catalog's now"
    );
}

#[tokio::test]
async fn a_catalog_clock_behind_this_hosts_ends_the_window_before_a_later_vcon() {
    // The other way: a vCon stored at the catalog's clock is outside a
    // window that ends at an earlier reading of it, whatever this host's
    // clock says.
    let s = server().await;
    s.clock.set(START + time::Duration::hours(1));
    store(&s, 1, "refund", "x").await;
    s.tenants
        .store(s.tenant)
        .expect("its store")
        .step_clock(vec![-2 * HOUR_NANOS]);
    let got = found(&s, &reader(&s), &json!({"text": "refund", "since": SINCE})).await;
    let until = got["window"]["until"].as_str().expect("a time");
    assert!(
        until.starts_with("2026-10-23T11:00:00"),
        "the catalog's clock, two hours behind this host's, ends the window: {until}"
    );
    assert_eq!(
        hit_uuids(&got),
        Vec::<String>::new(),
        "stored after the window's end"
    );
}

#[tokio::test]
async fn a_regular_expression_and_the_parts_asked_are_honored() {
    let s = server().await;
    store(&s, 1, "invoice 4711", "x").await;
    store(&s, 2, "other", "invoice 4712").await;
    let token = reader(&s);
    let got = found(
        &s,
        &token,
        &body("invoice [0-9]{4}", &json!({"match": "regex"})),
    )
    .await;
    assert_eq!(
        hit_uuids(&got),
        vec![uuid(2), uuid(1)],
        "both match the pattern"
    );
    let got = found(&s, &token, &body("invoice", &json!({"parts": ["subject"]}))).await;
    assert_eq!(hit_uuids(&got), vec![uuid(1)], "the subject only");
}

#[tokio::test]
async fn an_empty_window_answers_and_is_recorded() {
    let s = server().await;
    let got = found(&s, &reader(&s), &body("refund", &json!({}))).await;
    assert_eq!(
        (got["scanned"].clone(), got["hits"].clone()),
        (json!(0), json!([])),
        "nothing"
    );
    assert_eq!(s.tenant_log("search").len(), 1, "recorded");
}

#[tokio::test]
async fn a_body_of_exactly_the_limit_is_read() {
    let s = server().await;
    let mut asked = body("refund", &json!({})).to_string();
    let pad = BODY_LIMIT - asked.len();
    asked.insert_str(1, &" ".repeat(pad));
    assert_eq!(asked.len(), BODY_LIMIT, "the limit exactly");
    let answer = post_raw(&s, &reader(&s), "application/json", asked.into_bytes()).await;
    assert_eq!(answer.status(), 200, "read");
}

// Failure.

#[tokio::test]
async fn without_a_key_a_search_is_unauthorized() {
    let s = server().await;
    let answer = s
        .client()
        .post(s.url("/vcons/search"))
        .send()
        .await
        .expect("an answer");
    assert_eq!(problem(answer).await, "unauthorized", "no key");
    let answer = post(&s, "not-a-key", &body("refund", &json!({}))).await;
    assert_eq!(problem(answer).await, "unauthorized", "a bad key");
}

#[tokio::test]
async fn an_operator_key_may_not_search() {
    let s = server().await;
    let operator = s
        .tenants
        .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
        .expect("a key")
        .token;
    let answer = post(&s, &operator, &body("refund", &json!({}))).await;
    assert_eq!(problem(answer).await, "forbidden", "no tenant to search");
    assert!(s.tenant_log("search").is_empty(), "no tenant record");
}

#[tokio::test]
async fn a_key_without_read_is_refused_and_recorded() {
    let s = server().await;
    let answer = post(&s, &s.key(&[Scope::Write]), &body("refund", &json!({}))).await;
    assert_eq!(problem(answer).await, "forbidden", "read is needed");
    let searches = s.tenant_log("search");
    assert_eq!(searches.len(), 1, "recorded: {searches:?}");
    assert_eq!(searches[0]["status"], 403, "as refused");
}

#[tokio::test]
async fn each_bad_request_is_a_bad_query_and_recorded() {
    let s = server_searching(roomy()).await;
    let token = reader(&s);
    let long = "x".repeat(257);
    let bad = [
        json!({"text": "refund"}),
        json!({"text": "refund", "since": UNTIL, "until": SINCE}),
        json!({"text": "refund", "since": SINCE, "until": SINCE}),
        json!({"text": "refund", "since": "2026-01-01T00:00:00Z", "until": UNTIL}),
        body("  ", &json!({})),
        body(&long, &json!({})),
        body("refund", &json!({"limit": 5})),
        body("(", &json!({"match": "regex"})),
        body("a{1000}{1000}", &json!({"match": "regex"})),
        body("refund", &json!({"scan": 0})),
        body("refund", &json!({"scan": 1001})),
        body("refund", &json!({"hits": 101})),
        body("refund", &json!({"parts": []})),
        body("refund", &json!({"parts": ["links"]})),
        body("refund", &json!({"cursor": "not-a-cursor"})),
        body("refund", &json!({"case": "upper"})),
        body("refund", &json!({"since": "yesterday"})),
    ];
    for asked in &bad {
        let answer = post(&s, &token, asked).await;
        assert_eq!(problem(answer).await, "bad-query", "{asked}");
    }
    let searches = s.tenant_log("search");
    assert_eq!(searches.len(), bad.len(), "each recorded");
    assert!(
        searches.iter().all(|r| r["status"] == 400),
        "as 400: {searches:?}"
    );
}

#[tokio::test]
async fn a_body_that_is_not_json_or_too_long_is_a_bad_query() {
    let s = server().await;
    let token = reader(&s);
    let answer = post_raw(&s, &token, "application/json", b"text=refund".to_vec()).await;
    assert_eq!(problem(answer).await, "bad-query", "not JSON");
    let mut asked = body("refund", &json!({})).to_string();
    asked.insert_str(1, &" ".repeat(BODY_LIMIT + 1 - asked.len()));
    let answer = post_raw(&s, &token, "application/json", asked.into_bytes()).await;
    assert_eq!(
        problem(answer).await,
        "bad-query",
        "one byte past the limit"
    );
    assert_eq!(s.tenant_log("search").len(), 2, "both recorded");
}

#[tokio::test]
async fn a_body_not_sent_as_json_is_refused_and_recorded() {
    let s = server().await;
    let asked = body("refund", &json!({})).to_string().into_bytes();
    let answer = post_raw(&s, &reader(&s), "text/plain", asked).await;
    assert_eq!(problem(answer).await, "unsupported-media-type", "JSON only");
    assert_eq!(s.tenant_log("search")[0]["status"], 415, "recorded");
}

// Edge: the MCP budget's conversion, Retry-After's rounding, the JSON
// media type's parameters.

/// The request rule's query for `extra`, on the settings full search uses.
fn ruled(extra: &Value) -> crate::search::Query {
    let settings = Settings {
        enabled: true,
        ..Settings::DEFAULT
    };
    crate::search::Query::from_json(&body("refund", extra), &settings, START).expect("a query")
}

#[test]
fn a_budget_gives_the_scan_its_bytes_and_cuts_hits_to_what_fits() {
    use super::search_route::held;
    let budget = crate::store::frame_most() + 3 * crate::store::hit_most();
    let query = held(ruled(&json!({})), Some(budget));
    assert_eq!(
        query.answer_bytes,
        Some(budget),
        "the scan holds the budget"
    );
    assert_eq!(
        query.hits, 3,
        "the hits that fit, under the 100 asked by default"
    );
}

#[test]
fn a_budget_keeps_fewer_hits_asked_than_fit() {
    use super::search_route::held;
    let query = held(ruled(&json!({"hits": 2})), Some(1 << 20));
    assert_eq!(
        (query.hits, query.answer_bytes),
        (2, Some(1 << 20)),
        "the two asked"
    );
}

#[test]
fn no_budget_leaves_the_query_as_the_rule_read_it() {
    use super::search_route::held;
    let query = held(ruled(&json!({"hits": 7})), None);
    assert_eq!(
        (query.hits, query.answer_bytes),
        (7, None),
        "as asked, no answer budget"
    );
}

#[test]
fn retry_after_rounds_a_part_second_up() {
    use super::search_route::retry_seconds;
    assert_eq!(
        retry_seconds(Duration::from_millis(1500)),
        2,
        "1.5 s waits 2"
    );
    assert_eq!(
        retry_seconds(Duration::from_nanos(59_000_000_001)),
        60,
        "just past 59 s waits 60"
    );
}

#[test]
fn retry_after_keeps_whole_seconds_and_is_never_zero() {
    use super::search_route::retry_seconds;
    assert_eq!(
        retry_seconds(Duration::from_secs(7)),
        7,
        "whole seconds as they are"
    );
    assert_eq!(retry_seconds(Duration::ZERO), 1, "at least one second");
    assert_eq!(
        retry_seconds(Duration::from_nanos(1)),
        1,
        "a nanosecond waits one"
    );
}

#[tokio::test]
async fn a_json_media_type_with_parameters_or_another_case_is_read() {
    let s = server().await;
    let token = reader(&s);
    store(&s, 1, "refund asked", "x").await;
    for media in [
        "application/json; charset=utf-8",
        "Application/JSON ;charset=utf-8",
    ] {
        let asked = body("refund", &json!({})).to_string().into_bytes();
        let answer = post_raw(&s, &token, media, asked).await;
        assert_eq!(answer.status().as_u16(), 200, "{media:?} is JSON");
    }
}

// Failure, continued.

#[tokio::test]
async fn a_key_past_its_minute_is_limited_with_retry_after_and_recorded_once() {
    let s = server_searching(Settings {
        enabled: true,
        per_key: 2,
        ..Settings::DEFAULT
    })
    .await;
    let token = reader(&s);
    for _ in 0..2 {
        found(&s, &token, &body("refund", &json!({}))).await;
    }
    for _ in 0..3 {
        let answer = post(&s, &token, &body("refund", &json!({}))).await;
        let retry: u64 = answer.headers()["retry-after"]
            .to_str()
            .expect("ascii")
            .parse()
            .expect("seconds");
        assert!((1..=60).contains(&retry), "within the minute: {retry}");
        assert_eq!(problem(answer).await, "search-limited", "the key's minute");
    }
    let limited: Vec<Value> = s
        .tenant_log("search")
        .into_iter()
        .filter(|r| r["status"] == 429)
        .collect();
    assert_eq!(
        limited.len(),
        2,
        "the first recorded, the rest counted in one: {limited:?}"
    );
    assert_eq!(
        limited
            .iter()
            .map(|r| r["count"].as_u64().unwrap_or(1))
            .sum::<u64>(),
        3,
        "all three"
    );
}

#[tokio::test]
async fn a_tenant_past_its_minute_is_limited_for_every_key() {
    let s = server_searching(Settings {
        enabled: true,
        per_tenant: 2,
        ..Settings::DEFAULT
    })
    .await;
    found(&s, &reader(&s), &body("refund", &json!({}))).await;
    found(&s, &reader(&s), &body("refund", &json!({}))).await;
    let answer = post(&s, &reader(&s), &body("refund", &json!({}))).await;
    assert!(
        answer.headers().contains_key("retry-after"),
        "a time to wait"
    );
    assert_eq!(
        problem(answer).await,
        "search-limited",
        "the tenant's minute"
    );
}

#[tokio::test]
async fn a_search_while_the_tenants_search_runs_is_busy_and_counted() {
    let s = server().await;
    let token = reader(&s);
    let key = crate::access::parse(&token).expect("a token");
    let held = s
        .app
        .search
        .gate
        .take(key, s.tenant, &s.app.search.settings, Instant::now())
        .expect("a place");
    for _ in 0..3 {
        let answer = post(&s, &token, &body("refund", &json!({}))).await;
        assert_eq!(
            problem(answer).await,
            "search-busy",
            "one at a time per tenant"
        );
    }
    drop(held);
    let busy: Vec<Value> = s
        .tenant_log("search")
        .into_iter()
        .filter(|r| r["status"] == 503)
        .collect();
    assert_eq!(busy.len(), 1, "one record of the minute: {busy:?}");
    assert_eq!(busy[0]["count"], 3, "counted, all three: {busy:?}");
    found(&s, &token, &body("refund", &json!({}))).await;
}

#[tokio::test]
async fn the_tenants_place_is_held_until_its_scan_ends() {
    let s = server().await;
    store(&s, 1, "refund", "x").await;
    let token = reader(&s);
    let key = crate::access::parse(&token).expect("a token");
    let holders = Arc::strong_count(&s.app);
    let (app, tenant) = (Arc::downgrade(&s.app), s.tenant);
    let during = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = during.clone();
    s.tenants
        .store(s.tenant)
        .expect("its store")
        .on_scanned(Arc::new(move || {
            // None: the App was gone during the scan.
            let taken = app.upgrade().map(|app| {
                app.search
                    .gate
                    .take(key, tenant, &app.search.settings, Instant::now())
                    .is_ok()
            });
            seen.lock().expect("lock").push(taken);
        }));
    // The store keeps the hook and the App keeps the store, so a hook that
    // holds the App is a cycle nothing frees: LeakSanitizer reported the
    // whole server leaked (CI run 46805494356, AddressSanitizer job).
    assert_eq!(Arc::strong_count(&s.app), holders, "the hook holds no App");
    found(&s, &token, &body("refund", &json!({}))).await;
    assert_eq!(
        *during.lock().expect("lock"),
        vec![Some(false)],
        "no second place during the scan"
    );
}

#[tokio::test]
async fn a_search_whose_record_fails_answers_audit_failed_and_no_hit() {
    let s = server().await;
    store(&s, 1, "refund", "x").await;
    let token = reader(&s);
    s.tenants.store(s.tenant).expect("its store").break_audit();
    let answer = post(&s, &token, &body("refund", &json!({}))).await;
    assert_eq!(
        problem(answer).await,
        "audit-failed",
        "no answer without its record"
    );
}

#[tokio::test]
async fn search_turned_off_is_no_route_and_records_nothing() {
    let s = server_searching(Settings::DEFAULT).await;
    store(&s, 1, "refund", "x").await;
    let answer = post(&s, &reader(&s), &body("refund", &json!({}))).await;
    let off = (answer.status().as_u16(), problem(answer).await);
    let unknown = s
        .client()
        .post(s.url("/no-such-route"))
        .bearer_auth(reader(&s))
        .send()
        .await
        .expect("an answer");
    assert_eq!(
        off,
        (unknown.status().as_u16(), problem(unknown).await),
        "answered as a path no route serves"
    );
    assert_eq!(off, (404, "no-route".to_owned()), "the problem names it");
    assert!(s.tenant_log("search").is_empty(), "no record");
}

#[tokio::test]
async fn search_off_or_on_refuses_a_key_that_may_not_search_alike() {
    let on = Settings {
        enabled: true,
        ..Settings::DEFAULT
    };
    for (search, state) in [(Settings::DEFAULT, "off"), (on, "on")] {
        let s = server_searching(search).await;
        let answer = s
            .client()
            .post(s.url("/vcons/search"))
            .send()
            .await
            .expect("an answer");
        assert_eq!(
            (answer.status().as_u16(), problem(answer).await),
            (401, "unauthorized".to_owned()),
            "search {state}: no key is refused before the route is told"
        );
        let writer = s.key(&[Scope::Write]);
        let answer = post(&s, &writer, &body("refund", &json!({}))).await;
        assert_eq!(
            (answer.status().as_u16(), problem(answer).await),
            (403, "forbidden".to_owned()),
            "search {state}: a key without read is refused before the route is told"
        );
    }
}

// Edge.

#[tokio::test]
async fn another_tenants_vcons_are_neither_hits_nor_scanned() {
    let s = server().await;
    let beta = s
        .tenants
        .create(Actor::Cli, "beta", None)
        .expect("a tenant");
    let beta_key = |scopes: &[Scope]| {
        s.tenants
            .create_key(Actor::Cli, Some(beta), Scopes::of(scopes), "beta")
            .expect("a key")
            .token
    };
    store(&s, 1, "refund", "x").await;
    store_with(&s, &beta_key(&[Scope::Write]), 2, "refund", "x").await;
    store_with(&s, &beta_key(&[Scope::Write]), 3, "refund", "x").await;
    let got = found(&s, &reader(&s), &body("refund", &json!({}))).await;
    assert_eq!(
        (hit_uuids(&got), got["scanned"].clone()),
        (vec![uuid(1)], json!(1)),
        "acme's only"
    );
    let got = found(&s, &beta_key(&[Scope::Read]), &body("refund", &json!({}))).await;
    assert_eq!(
        (hit_uuids(&got), got["scanned"].clone()),
        (vec![uuid(3), uuid(2)], json!(2)),
        "beta's only"
    );
}

#[tokio::test]
async fn a_deleted_vcon_is_not_searched() {
    let s = server().await;
    store(&s, 1, "refund", "x").await;
    store(&s, 2, "refund", "x").await;
    let answer = s
        .client()
        .delete(s.url(&format!("/vcons/{}", uuid(1))))
        .bearer_auth(s.key(&[Scope::Delete]))
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 204, "deleted");
    let got = found(&s, &reader(&s), &body("refund", &json!({}))).await;
    assert_eq!(
        (hit_uuids(&got), got["scanned"].clone()),
        (vec![uuid(2)], json!(1)),
        "the live one"
    );
}

#[tokio::test]
async fn the_hits_bound_stops_with_a_cursor() {
    let s = server().await;
    for n in 1..=3 {
        store(&s, n, "refund", "x").await;
    }
    let got = found(&s, &reader(&s), &body("refund", &json!({"hits": 2}))).await;
    assert_eq!(
        (hit_uuids(&got).len(), got["stopped"].clone()),
        (2, json!("hits")),
        "two"
    );
    assert!(got["next"].is_string(), "a cursor to go on");
}

#[tokio::test]
async fn the_search_text_is_in_no_record_and_no_answer() {
    let s = server().await;
    store(&s, 1, "zebra-term", "x").await;
    let answer = post(&s, &reader(&s), &body("zebra-term", &json!({}))).await;
    let text = answer.text().await.expect("text");
    assert!(!text.contains("zebra"), "the answer holds no text: {text}");
    let store = s.tenants.store(s.tenant).expect("its store");
    let all = serde_json::to_string(&store.records()).expect("JSON");
    assert!(!all.contains("zebra"), "no record holds the text: {all}");
}

#[tokio::test]
async fn a_search_writes_no_file() {
    let s = server().await;
    store(&s, 1, "refund", "x").await;
    let token = reader(&s);
    found(&s, &token, &body("other", &json!({}))).await;
    let before = files(s.dir());
    let got = found(&s, &token, &body("refund", &json!({}))).await;
    assert_eq!(hit_uuids(&got), vec![uuid(1)], "the search ran");
    assert_eq!(files(s.dir()), before, "no file made or removed");
}

#[tokio::test]
async fn get_on_the_search_route_is_not_allowed() {
    let s = server().await;
    let answer = s
        .client()
        .get(s.url("/vcons/search"))
        .bearer_auth(reader(&s))
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 405, "POST only; search is no uuid");
}
