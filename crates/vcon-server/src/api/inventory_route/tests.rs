// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `GET /admin/inventory` through the whole pipeline: who is answered,
//! what is counted, and what the answer never holds.

use reqwest::Method;
use serde_json::{Value, json};

use super::super::reveal_routes::{call, stored_as};
use super::super::tests::pipeline::{Server, problem, server, server_on};
use crate::access::{Plane, Scope, Scopes};
use crate::audit::Actor;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

/// An operator key holding `scopes`, labelled `label`, made as the
/// command line makes one.
fn operator(s: &Server, scopes: &[Scope], label: &str) -> String {
    s.tenants
        .create_key(Actor::Cli, None, Scopes::of(scopes), label)
        .expect("an operator key")
        .token
}

async fn inventory(s: &Server, token: Option<&str>) -> reqwest::Response {
    let mut request = s.client().get(s.url("/admin/inventory"));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    request.send().await.expect("an answer")
}

/// The counted records of the inventory in the admin log: (status, count).
fn counted(s: &Server) -> Vec<(u64, u64)> {
    s.tenants
        .admin_records()
        .iter()
        .filter(|r| r["action"] == "inventory")
        .map(|r| {
            assert_eq!(r["counted"], true, "a counted record: {r}");
            (
                r["status"].as_u64().expect("a status"),
                r["count"].as_u64().expect("a count"),
            )
        })
        .collect()
}

fn vcon() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "vcon": "0.4.0",
        "uuid": UUID, "created_at": "2026-10-23T12:00:00Z", "subject": "CANARY-SUBJECT",
        "parties": [{"tel": "+15555550100", "name": "CANARY-PARTY"}],
        "dialog": [], "analysis": [], "attachments": []
    }))
    .expect("json")
}

#[tokio::test]
async fn an_inventory_key_reads_it_and_each_read_is_counted() {
    let s = server().await;
    let fleet = operator(&s, &[Scope::Inventory], "fleet");
    for _ in 0..2 {
        let answer = inventory(&s, Some(&fleet)).await;
        assert_eq!(answer.status(), 200, "the inventory key is answered");
        assert_eq!(
            answer.headers()["content-type"],
            "application/json",
            "a JSON document"
        );
        let body: Value = answer.json().await.expect("JSON");
        assert_eq!(body["product"], "vcon-server", "the product");
        assert_eq!(body["schema_version"], 1, "the form's version");
        assert_eq!(
            body["build"]["version"],
            env!("CARGO_PKG_VERSION"),
            "this build's version"
        );
        assert_eq!(body["tenants"]["count"], 1, "the server's one tenant");
        assert_eq!(
            body["catalog"]["schema_version"],
            crate::catalog::SCHEMA_VERSION,
            "the catalogs' schema"
        );
        assert_eq!(
            body["keys"]["access"]["expiry_warning_days"]["days"],
            s.tenants.expiry_warning_days(),
            "the server's own warning period"
        );
    }
    assert_eq!(counted(&s), [(200, 2)], "two reads, one counted record");
}

/// Least privilege: only the scope reads the inventory, `admin` and
/// `metrics` included, and it reaches no other admin route.
#[tokio::test]
async fn only_an_inventory_key_is_answered_and_it_reaches_nothing_else() {
    let s = server().await;
    let fleet = operator(&s, &[Scope::Inventory], "fleet");
    let admin = operator(&s, &[Scope::Admin], "admin");
    let metrics = operator(&s, &[Scope::Metrics], "scraper");
    let reader = s.key(&[Scope::Read]);
    for (token, who) in [
        (&admin, "an admin key"),
        (&metrics, "a metrics key"),
        (&reader, "a tenant key"),
    ] {
        let answer = inventory(&s, Some(token)).await;
        assert_eq!(answer.status(), 403, "{who}");
        assert_eq!(problem(answer).await, "forbidden", "{who}");
    }
    assert_eq!(
        inventory(&s, None).await.status(),
        401,
        "no key: unauthorized"
    );
    for (method, path) in [
        (Method::GET, "/admin/tenants".to_owned()),
        (Method::POST, "/admin/tenants".to_owned()),
        (Method::GET, format!("/admin/tenants/{}/keys", s.tenant)),
        (Method::GET, format!("/admin/tenants/{}/limits", s.tenant)),
        (Method::GET, "/admin/audit".to_owned()),
        (Method::GET, "/admin/audit/checkpoints".to_owned()),
        (Method::GET, "/metrics".to_owned()),
        (Method::GET, format!("/vcons/{UUID}")),
    ] {
        let answer = call(&s, method.clone(), &path, &fleet).await;
        assert_eq!(answer.status(), 403, "{method} {path}");
    }
    assert_eq!(
        counted(&s),
        [(403, 1), (403, 1)],
        "the admin and metrics keys' refusals are counted in the admin log, one record per key"
    );
    let reader_log: Vec<(Value, Value)> = s
        .tenant_log("inventory")
        .iter()
        .map(|r| (r["status"].clone(), r["count"].clone()))
        .collect();
    assert_eq!(
        reader_log,
        [(json!(403), json!(1))],
        "the tenant key's refusal is counted in its tenant's log"
    );
}

/// Seeded canaries: a tenant's name, key labels, tokens, a stored vCon's
/// uuid and content; none is in the answer.
#[tokio::test]
async fn no_name_label_token_or_uuid_is_in_the_answer() {
    let s = server().await;
    stored_as(&s, "application/vcon", vcon()).await;
    s.tenants
        .create(Actor::Cli, "CANARY-TENANT", None)
        .expect("a second tenant");
    let reader = s
        .tenants
        .create_key(
            Actor::Cli,
            Some(s.tenant),
            Scopes::of(&[Scope::Read]),
            "CANARY-TENANT-KEY",
        )
        .expect("a key")
        .token;
    let fleet = operator(&s, &[Scope::Inventory], "CANARY-OPERATOR-KEY");
    let text = inventory(&s, Some(&fleet))
        .await
        .text()
        .await
        .expect("text");
    for canary in [
        "acme",
        "CANARY",
        UUID,
        reader.as_str(),
        fleet.as_str(),
        "vcs_",
    ] {
        assert!(!text.contains(canary), "{canary} is in {text}");
    }
    let body: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(body["tenants"]["count"], 2, "both tenants are counted");
}

/// The inventory is not served on a listener of tenant keys: there the
/// path is one no route serves, answered before any key is read.
#[tokio::test]
async fn a_tenant_listener_has_no_inventory() {
    let s = server_on(Plane::Tenant).await;
    let answer = inventory(&s, None).await;
    assert_eq!(answer.status(), 404, "no route, though no key was sent");
    assert_eq!(problem(answer).await, "no-route", "the no-route problem");
    assert!(
        s.tenants
            .admin_records()
            .iter()
            .all(|r| r["action"] != "auth_failed" && r["action"] != "inventory"),
        "nothing is counted: no key was read"
    );
}
