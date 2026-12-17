// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A tenant's own limits over HTTPS: `PUT` and `GET
//! /admin/tenants/{id}/limits` for an operator, and `GET /tenant/usage`
//! for the tenant's administrator. A change is in force on this server at
//! once, and on another server of the registry after its table's refresh,
//! which a request starts in the background.

use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use super::tests::pipeline::{Server, problem, server, server_quota, server_rating};
use crate::access::{Scope, Scopes};
use crate::audit::Actor;
use crate::config::RateLimits;
use crate::ids::TenantId;
use crate::limits::{Quota, Rate};
use crate::tenants::Removal;

fn operator(s: &Server) -> String {
    s.tenants
        .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
        .expect("an operator key")
        .token
}

fn admin_of(s: &Server, tenant: TenantId) -> String {
    s.tenants
        .create_key(
            Actor::Cli,
            Some(tenant),
            Scopes::of(&[Scope::TenantAdmin]),
            "admin",
        )
        .expect("a tenant administrator's key")
        .token
}

async fn call(
    s: &Server,
    method: Method,
    path: &str,
    token: &str,
    body: Option<Value>,
) -> reqwest::Response {
    let mut request = s.client().request(method, s.url(path)).bearer_auth(token);
    if let Some(body) = body {
        request = request
            .header("content-type", "application/json")
            .body(body.to_string());
    }
    request.send().await.expect("an answer")
}

async fn put(s: &Server, token: &str, tenant: TenantId, body: Value) -> reqwest::Response {
    let path = format!("/admin/tenants/{tenant}/limits");
    call(s, Method::PUT, &path, token, Some(body)).await
}

async fn get(s: &Server, token: &str, tenant: TenantId) -> reqwest::Response {
    let path = format!("/admin/tenants/{tenant}/limits");
    call(s, Method::GET, &path, token, None).await
}

async fn json_of(answer: reqwest::Response) -> Value {
    assert_eq!(answer.status(), StatusCode::OK, "{answer:?}");
    serde_json::from_slice(&answer.bytes().await.expect("a body")).expect("JSON")
}

fn admin_log(s: &Server, action: &str) -> Vec<Value> {
    s.tenants
        .admin_records()
        .into_iter()
        .filter(|r| r["action"] == action && r["actor"] != "cli")
        .collect()
}

fn vcon(n: u8) -> String {
    format!(
        r#"{{"vcon": "0.4.0", "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc{n:02x}", "created_at": "2026-10-23T12:00:00Z", "subject": "s", "parties": []}}"#
    )
}

async fn store(s: &Server, token: &str, n: u8) -> reqwest::Response {
    s.client()
        .post(s.url("/vcons"))
        .bearer_auth(token)
        .header("content-type", "application/vcon")
        .body(vcon(n))
        .send()
        .await
        .expect("an answer")
}

async fn list(s: &Server, token: &str) -> StatusCode {
    s.client()
        .get(s.url("/vcons"))
        .bearer_auth(token)
        .send()
        .await
        .expect("an answer")
        .status()
}

// Success.

#[tokio::test]
async fn a_put_sets_the_values_and_answers_each_with_its_source() {
    let s = server().await;
    let op = operator(&s);
    let body = json!({"rate": 10, "rate_burst": 20, "bytes": "none"});
    let answer = json_of(put(&s, &op, s.tenant, body).await).await;
    assert_eq!(answer["id"], s.tenant.to_string(), "{answer}");
    let limits = &answer["limits"];
    assert_eq!(
        limits["rate"],
        json!({"value": 10, "source": "tenant"}),
        "{answer}"
    );
    assert_eq!(
        limits["rate_burst"],
        json!({"value": 20, "source": "tenant"}),
        "{answer}"
    );
    assert_eq!(
        limits["bytes"],
        json!({"value": null, "source": "tenant"}),
        "{answer}"
    );
    assert_eq!(
        limits["vcons"],
        json!({"value": null, "source": "server"}),
        "{answer}"
    );
}

#[tokio::test]
async fn a_put_is_recorded_in_the_admin_log_and_the_tenant_s() {
    let s = server().await;
    let op = operator(&s);
    json_of(put(&s, &op, s.tenant, json!({"vcons": 5})).await).await;
    let admin = admin_log(&s, "tenant_limits");
    assert_eq!(admin.len(), 1, "one record: {admin:?}");
    assert_eq!(admin[0]["status"], 200, "{admin:?}");
    assert_eq!(admin[0]["target"], s.tenant.to_string(), "{admin:?}");
    let own = s.tenant_log("limits");
    assert_eq!(own.len(), 1, "the tenant's copy: {own:?}");
    assert_eq!(own[0]["status"], 200, "{own:?}");
}

#[tokio::test]
async fn a_get_answers_the_values_their_sources_and_the_usage() {
    let s = server_quota(Quota {
        bytes: Some(1 << 20),
        vcons: None,
    })
    .await;
    let op = operator(&s);
    let writer = s.key(&[Scope::Write]);
    assert_eq!(
        store(&s, &writer, 1).await.status(),
        StatusCode::CREATED,
        "stored"
    );
    json_of(put(&s, &op, s.tenant, json!({"vcons": 3})).await).await;
    let answer = json_of(get(&s, &op, s.tenant).await).await;
    let limits = &answer["limits"];
    assert_eq!(
        limits["bytes"],
        json!({"value": 1 << 20, "source": "server"}),
        "{answer}"
    );
    assert_eq!(
        limits["vcons"],
        json!({"value": 3, "source": "tenant"}),
        "{answer}"
    );
    assert_eq!(answer["usage"]["vcons"], 1, "{answer}");
    assert_eq!(answer["usage"]["versions"], 1, "{answer}");
    assert!(answer["usage"]["bytes"].as_u64() > Some(0), "{answer}");
    assert_eq!(
        admin_log(&s, "tenant_limits_read")[0]["status"],
        200,
        "recorded"
    );
}

#[tokio::test]
async fn a_tenant_rate_is_in_force_at_once() {
    let s = server_rating(RateLimits::default()).await;
    let op = operator(&s);
    let reader = s.key(&[Scope::Read]);
    assert_eq!(list(&s, &reader).await, StatusCode::OK, "no rate yet");
    assert_eq!(list(&s, &reader).await, StatusCode::OK, "still none");
    json_of(put(&s, &op, s.tenant, json!({"rate": 1})).await).await;
    assert_eq!(list(&s, &reader).await, StatusCode::OK, "the burst of one");
    let answer = s
        .client()
        .get(s.url("/vcons"))
        .bearer_auth(&reader)
        .send()
        .await
        .expect("an answer");
    assert_eq!(
        answer.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "the tenant's rate"
    );
    let body: Value = serde_json::from_slice(&answer.bytes().await.expect("body")).expect("JSON");
    assert_eq!(body["limit"], "tenant", "{body}");
}

#[tokio::test]
async fn none_removes_the_server_rate_for_one_tenant() {
    let one = Some(Rate {
        per_second: 1,
        burst: 1,
    });
    let s = server_rating(RateLimits {
        key: one,
        tenant: one,
    })
    .await;
    let op = operator(&s);
    json_of(
        put(
            &s,
            &op,
            s.tenant,
            json!({"rate": "none", "key_rate": "none"}),
        )
        .await,
    )
    .await;
    let reader = s.key(&[Scope::Read]);
    for n in 0..5 {
        assert_eq!(
            list(&s, &reader).await,
            StatusCode::OK,
            "request {n} is not limited"
        );
    }
}

#[tokio::test]
async fn a_tenant_quota_refuses_a_store_past_it() {
    let s = server().await;
    let op = operator(&s);
    json_of(put(&s, &op, s.tenant, json!({"vcons": 1})).await).await;
    let writer = s.key(&[Scope::Write]);
    assert_eq!(
        store(&s, &writer, 1).await.status(),
        StatusCode::CREATED,
        "the first"
    );
    let answer = store(&s, &writer, 2).await;
    assert_eq!(
        answer.status(),
        StatusCode::INSUFFICIENT_STORAGE,
        "the second"
    );
    assert_eq!(
        problem(answer).await,
        "quota-exceeded",
        "the tenant's quota"
    );
}

#[tokio::test]
async fn null_returns_a_value_to_the_server_default() {
    let s = server().await;
    let op = operator(&s);
    json_of(put(&s, &op, s.tenant, json!({"vcons": 1})).await).await;
    let answer = json_of(put(&s, &op, s.tenant, json!({"vcons": null})).await).await;
    assert_eq!(
        answer["limits"]["vcons"],
        json!({"value": null, "source": "server"}),
        "{answer}"
    );
    let writer = s.key(&[Scope::Write]);
    for n in 1..=2 {
        assert_eq!(
            store(&s, &writer, n).await.status(),
            StatusCode::CREATED,
            "{n}"
        );
    }
}

#[tokio::test]
async fn the_tenant_admin_reads_its_own_usage() {
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    assert_eq!(
        store(&s, &writer, 1).await.status(),
        StatusCode::CREATED,
        "stored"
    );
    let admin = admin_of(&s, s.tenant);
    let answer = json_of(call(&s, Method::GET, "/tenant/usage", &admin, None).await).await;
    assert_eq!(answer["usage"]["vcons"], 1, "{answer}");
    assert_eq!(answer["limits"]["bytes"]["source"], "server", "{answer}");
    let own = s.tenant_log("usage_read");
    assert_eq!(own.len(), 1, "recorded in the tenant's log: {own:?}");
}

#[tokio::test]
async fn a_change_written_by_another_server_is_in_force_after_the_refresh() {
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    // The first request reads the table.
    assert_eq!(
        store(&s, &writer, 1).await.status(),
        StatusCode::CREATED,
        "no quota"
    );
    // Another server, or the command line, writes the row.
    s.tenants
        .conn_for_test()
        .execute(
            "INSERT INTO tenant_limit (tenant, name, value) VALUES (?1, 'vcons', '1')",
            [s.tenant.0],
        )
        .expect("a row");
    assert_eq!(
        store(&s, &writer, 2).await.status(),
        StatusCode::CREATED,
        "not seen yet"
    );
    s.tenants.age_limits();
    // This request is served from the table it found, and starts the
    // refresh in the background.
    assert_eq!(
        store(&s, &writer, 3).await.status(),
        StatusCode::CREATED,
        "served at once"
    );
    let mut refused = false;
    for _ in 0..200 {
        if store(&s, &writer, 4).await.status() == StatusCode::INSUFFICIENT_STORAGE {
            refused = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(refused, "the refreshed quota is in force");
}

// Failure.

#[tokio::test]
async fn a_tenant_key_cannot_set_or_read_limits() {
    let s = server().await;
    let admin = admin_of(&s, s.tenant);
    let answer = put(&s, &admin, s.tenant, json!({"bytes": 1})).await;
    assert_eq!(
        answer.status(),
        StatusCode::FORBIDDEN,
        "a tenant does not set its own"
    );
    assert_eq!(
        get(&s, &admin, s.tenant).await.status(),
        StatusCode::FORBIDDEN,
        "nor reads"
    );
    assert_eq!(
        s.tenants.limits_of(s.tenant).expect("read").0,
        Default::default(),
        "unset"
    );
}

#[tokio::test]
async fn a_bad_body_is_422_invalid_body_recorded_and_changes_nothing() {
    let s = server().await;
    let op = operator(&s);
    json_of(put(&s, &op, s.tenant, json!({"vcons": 4})).await).await;
    for body in [
        json!({"vcons": 0}),
        json!({"speed": 1}),
        json!({"rate_burst": 3}),
        json!([1]),
    ] {
        let answer = put(&s, &op, s.tenant, body.clone()).await;
        assert_eq!(answer.status(), StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(problem(answer).await, "invalid-body", "{body}");
    }
    let refused: Vec<Value> = admin_log(&s, "tenant_limits")
        .into_iter()
        .filter(|r| r["status"] == 422)
        .collect();
    assert_eq!(refused.len(), 4, "each refusal recorded");
    let answer = json_of(get(&s, &op, s.tenant).await).await;
    assert_eq!(answer["limits"]["vcons"]["value"], 4, "unchanged: {answer}");
}

#[tokio::test]
async fn a_body_that_is_not_json_is_422() {
    let s = server().await;
    let op = operator(&s);
    let path = format!("/admin/tenants/{}/limits", s.tenant);
    let answer = s
        .client()
        .put(s.url(&path))
        .bearer_auth(&op)
        .header("content-type", "application/json")
        .body("{rate")
        .send()
        .await
        .expect("an answer");
    assert_eq!(
        answer.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "not JSON"
    );
    assert_eq!(problem(answer).await, "invalid-body", "the problem");
}

#[tokio::test]
async fn an_unknown_tenant_is_404() {
    let s = server().await;
    let op = operator(&s);
    let nobody = TenantId([0x5a; 16]);
    let answer = put(&s, &op, nobody, json!({"vcons": 1})).await;
    assert_eq!(answer.status(), StatusCode::NOT_FOUND, "no such tenant");
    assert_eq!(problem(answer).await, "unknown-tenant", "the problem");
    assert_eq!(
        get(&s, &op, nobody).await.status(),
        StatusCode::NOT_FOUND,
        "nor its view"
    );
    let refused = admin_log(&s, "tenant_limits");
    assert_eq!(refused[0]["status"], 404, "recorded: {refused:?}");
}

#[tokio::test]
async fn a_tenant_being_removed_is_503() {
    let s = server().await;
    let op = operator(&s);
    s.tenants.close(s.tenant);
    let answer = put(&s, &op, s.tenant, json!({"vcons": 1})).await;
    assert_eq!(answer.status(), StatusCode::SERVICE_UNAVAILABLE, "closing");
    assert_eq!(problem(answer).await, "unavailable", "the problem");
}

#[tokio::test]
async fn a_change_whose_record_cannot_be_written_is_refused_and_not_made() {
    let s = server().await;
    let op = operator(&s);
    s.tenants.break_audit();
    let answer = put(&s, &op, s.tenant, json!({"vcons": 1})).await;
    assert_eq!(
        answer.status(),
        StatusCode::SERVICE_UNAVAILABLE,
        "no record, no change"
    );
    assert_eq!(problem(answer).await, "audit-failed", "the problem");
    assert!(
        s.tenants.limit_rows_for_test(s.tenant).is_empty(),
        "no row was written"
    );
    assert_eq!(
        s.tenants.limits_of(s.tenant).expect("read").0,
        Default::default(),
        "nothing in force"
    );
}

#[tokio::test]
async fn a_tenant_admin_reads_its_own_usage_and_no_other_tenant_s() {
    let s = server().await;
    let writer = s.key(&[Scope::Write]);
    for n in 1..=3 {
        assert_eq!(
            store(&s, &writer, n).await.status(),
            StatusCode::CREATED,
            "acme {n}"
        );
    }
    let beta = s
        .tenants
        .create(Actor::Cli, "beta", None)
        .expect("a second tenant");
    let beta_admin = admin_of(&s, beta);
    let answer = json_of(call(&s, Method::GET, "/tenant/usage", &beta_admin, None).await).await;
    assert_eq!(
        answer["usage"]["vcons"], 0,
        "beta's own, not acme's: {answer}"
    );
    assert_eq!(answer["usage"]["bytes"], 0, "{answer}");
    let other = get(&s, &beta_admin, s.tenant).await;
    assert_eq!(
        other.status(),
        StatusCode::FORBIDDEN,
        "no route to acme's usage"
    );
}

#[tokio::test]
async fn the_usage_needs_the_tenant_admin_scope() {
    let s = server().await;
    let writer = s.key(&[Scope::Write, Scope::Read]);
    let answer = call(&s, Method::GET, "/tenant/usage", &writer, None).await;
    assert_eq!(
        answer.status(),
        StatusCode::FORBIDDEN,
        "not an administrator"
    );
    let op = operator(&s);
    let answer = call(&s, Method::GET, "/tenant/usage", &op, None).await;
    assert_eq!(
        answer.status(),
        StatusCode::FORBIDDEN,
        "an operator has no tenant"
    );
}

// Edges.

#[tokio::test]
async fn an_empty_change_answers_the_values_and_changes_none() {
    let s = server().await;
    let op = operator(&s);
    json_of(put(&s, &op, s.tenant, json!({"bytes": 9000})).await).await;
    let answer = json_of(put(&s, &op, s.tenant, json!({})).await).await;
    assert_eq!(answer["limits"]["bytes"]["value"], 9000, "{answer}");
    assert_eq!(admin_log(&s, "tenant_limits").len(), 2, "both recorded");
}

#[tokio::test]
async fn removing_a_tenant_leaves_none_of_its_limits() {
    let s = server().await;
    let op = operator(&s);
    let beta = s.tenants.create(Actor::Cli, "beta", None).expect("made");
    json_of(put(&s, &op, beta, json!({"vcons": 2, "rate": 5})).await).await;
    s.tenants
        .remove(Actor::Cli, beta, Removal::Empty)
        .expect("removed");
    assert!(
        s.tenants.limit_rows_for_test(beta).is_empty(),
        "no row is left"
    );
    assert_eq!(
        s.tenants.limits_of(beta).expect("read").0,
        Default::default(),
        "nothing in force"
    );
}

#[tokio::test]
async fn a_quota_lowered_below_the_usage_refuses_writes_and_deletes_nothing() {
    let s = server().await;
    let op = operator(&s);
    let writer = s.key(&[Scope::Write, Scope::Read]);
    for n in 1..=3 {
        assert_eq!(
            store(&s, &writer, n).await.status(),
            StatusCode::CREATED,
            "{n}"
        );
    }
    json_of(put(&s, &op, s.tenant, json!({"vcons": 1})).await).await;
    assert_eq!(
        store(&s, &writer, 4).await.status(),
        StatusCode::INSUFFICIENT_STORAGE,
        "over the new quota"
    );
    let answer = json_of(get(&s, &op, s.tenant).await).await;
    assert_eq!(answer["usage"]["vcons"], 3, "nothing deleted: {answer}");
}

#[tokio::test]
async fn the_bounds_are_taken_at_their_ends() {
    let s = server().await;
    let op = operator(&s);
    let body = json!({"rate": 1_000_000, "rate_burst": 1, "bytes": i64::MAX, "vcons": 1});
    let answer = json_of(put(&s, &op, s.tenant, body).await).await;
    assert_eq!(answer["limits"]["rate"]["value"], 1_000_000, "{answer}");
    assert_eq!(answer["limits"]["bytes"]["value"], i64::MAX, "{answer}");
    let over = put(&s, &op, s.tenant, json!({"rate": 1_000_001})).await;
    assert_eq!(
        over.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "one past the bound"
    );
}

#[tokio::test]
async fn many_stale_requests_start_one_refresh_and_none_waits_for_it() {
    let s = server().await;
    let reader = s.key(&[Scope::Read]);
    assert_eq!(list(&s, &reader).await, StatusCode::OK, "the table is read");
    s.tenants.age_limits();
    let before = s.tenants.limit_refreshes();
    let mut calls = tokio::task::JoinSet::new();
    for _ in 0..20 {
        let (client, url, token) = (s.client(), s.url("/vcons"), reader.clone());
        calls.spawn(async move {
            let answer = client.get(url).bearer_auth(token).send().await;
            answer.expect("an answer").status()
        });
    }
    while let Some(status) = calls.join_next().await {
        let status = status.expect("the request ran");
        assert_eq!(status, StatusCode::OK, "served from the table it found");
    }
    let mut after = s.tenants.limit_refreshes();
    for _ in 0..200 {
        if after > before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        after = s.tenants.limit_refreshes();
    }
    assert_eq!(after - before, 1, "one refresh for every stale request");
}
