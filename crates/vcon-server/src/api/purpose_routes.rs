// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `GET /vcons/{uuid}` of a tenant that requires consent: the `Purpose`
//! header, the refusals and the views a record's scope allows.

use reqwest::Method;
use serde_json::{Value, json};
use time::Duration;
use time::format_description::well_known::Rfc3339;

use super::reveal_routes::{UUID, call, get, recorded, stored};
use super::tests::pipeline::{Server, problem, server};
use crate::access::Scope;
use crate::audit::Actor;
use crate::clock::Clock;

fn path(view: &str) -> String {
    match view {
        "plain" => format!("/vcons/{UUID}"),
        "masked" => format!("/vcons/{UUID}?view=masked"),
        part => format!("/vcons/{UUID}?reveal={part}"),
    }
}

/// Every way a read asks for the vCon.
const VIEWS: [&str; 4] = ["plain", "masked", "subject", "all"];

fn require(s: &Server, on: bool) {
    s.tenants
        .set_settings(Actor::Cli, s.tenant, &json!({ "consent_required": on }))
        .expect("the setting");
}

async fn consent(s: &Server, record: &Value) {
    let answer = s
        .client()
        .put(s.url(&format!("/vcons/{UUID}/consent")))
        .bearer_auth(s.key(&[Scope::Write]))
        .json(record)
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 200, "the record is set");
}

async fn read(s: &Server, view: &str, token: &str, purpose: Option<&str>) -> reqwest::Response {
    let mut request = s.client().get(s.url(&path(view))).bearer_auth(token);
    if let Some(purpose) = purpose {
        request = request.header("Purpose", purpose);
    }
    request.send().await.expect("an answer")
}

async fn refused(answer: reqwest::Response, status: u16, name: &str, what: &str) {
    assert_eq!(answer.status(), status, "{what}: status");
    assert_eq!(problem(answer).await, name, "{what}: problem");
}

#[tokio::test]
async fn a_tenant_that_does_not_require_consent_reads_as_before() {
    let s = server().await;
    stored(&s).await;
    let reader = s.key(&[Scope::Read]);
    for view in VIEWS {
        for purpose in [None, Some("anything"), Some("support")] {
            let answer = read(&s, view, &reader, purpose).await;
            assert_eq!(answer.status(), 200, "{view} with {purpose:?}, consent off");
        }
    }
}

#[tokio::test]
async fn a_purpose_that_is_not_one_token_is_refused_whether_or_not_consent_is_required() {
    let s = server().await;
    stored(&s).await;
    let reader = s.key(&[Scope::Read]);
    for on in [false, true] {
        require(&s, on);
        for bad in [
            "",
            "Support",
            "two words",
            "a,b",
            "support;x",
            &"a".repeat(65),
        ] {
            refused(
                read(&s, "plain", &reader, Some(bad)).await,
                400,
                "purpose-required",
                &format!("{bad:?}, required: {on}"),
            )
            .await;
        }
        let twice = s
            .client()
            .get(s.url(&path("plain")))
            .bearer_auth(&reader)
            .header("Purpose", "support")
            .header("Purpose", "qa")
            .send()
            .await
            .expect("an answer");
        refused(twice, 400, "purpose-required", "two headers").await;
    }
}

#[tokio::test]
async fn every_read_of_a_tenant_that_requires_consent_needs_the_header() {
    let s = server().await;
    stored(&s).await;
    consent(&s, &json!({"purposes": ["support"], "scope": "full"})).await;
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    for view in VIEWS {
        refused(
            read(&s, view, &reader, None).await,
            400,
            "purpose-required",
            view,
        )
        .await;
    }
}

#[tokio::test]
async fn no_record_a_revoked_one_and_an_expired_one_are_no_consent() {
    let s = server().await;
    stored(&s).await;
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    for view in VIEWS {
        refused(
            read(&s, view, &reader, Some("support")).await,
            403,
            "consent-required",
            &format!("{view}, no record"),
        )
        .await;
    }

    consent(&s, &json!({"purposes": ["support"], "scope": "full"})).await;
    assert_eq!(
        read(&s, "plain", &reader, Some("support")).await.status(),
        200,
        "with a record in force"
    );
    let revoked = call(
        &s,
        Method::DELETE,
        &format!("/vcons/{UUID}/consent"),
        &s.key(&[Scope::Write]),
    )
    .await;
    assert_eq!(revoked.status(), 204, "revoked");
    for view in VIEWS {
        refused(
            read(&s, view, &reader, Some("support")).await,
            403,
            "consent-required",
            &format!("{view}, revoked"),
        )
        .await;
    }

    let soon = (s.clock.now() + Duration::hours(1))
        .format(&Rfc3339)
        .expect("a time");
    consent(
        &s,
        &json!({"purposes": ["support"], "scope": "full", "expires_at": soon}),
    )
    .await;
    assert_eq!(
        read(&s, "plain", &reader, Some("support")).await.status(),
        200,
        "a set clears the revocation, and the end is ahead"
    );
    s.clock.set(s.clock.now() + Duration::hours(2));
    for view in VIEWS {
        refused(
            read(&s, view, &reader, Some("support")).await,
            403,
            "consent-required",
            &format!("{view}, expired"),
        )
        .await;
    }
}

#[tokio::test]
async fn a_purpose_the_record_does_not_list_is_refused() {
    let s = server().await;
    stored(&s).await;
    consent(&s, &json!({"purposes": ["support", "qa"], "scope": "full"})).await;
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    for view in VIEWS {
        refused(
            read(&s, view, &reader, Some("marketing")).await,
            403,
            "purpose-not-allowed",
            view,
        )
        .await;
        for listed in ["support", "qa"] {
            assert_eq!(
                read(&s, view, &reader, Some(listed)).await.status(),
                200,
                "{view} for {listed}"
            );
        }
    }
}

#[tokio::test]
async fn a_summary_record_allows_the_masked_view_and_bars_the_rest() {
    let s = server().await;
    stored(&s).await;
    consent(&s, &json!({"purposes": ["support"], "scope": "summary"})).await;
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    assert_eq!(
        read(&s, "masked", &reader, Some("support")).await.status(),
        200,
        "the masked view"
    );
    for view in ["plain", "subject", "all"] {
        refused(
            read(&s, view, &reader, Some("support")).await,
            403,
            "consent-scope",
            view,
        )
        .await;
    }
}

#[tokio::test]
async fn a_full_record_is_read_as_the_tenant_read_before_and_the_read_is_recorded_as_before() {
    let s = server().await;
    let tag = stored(&s).await;
    let reader = s.key(&[Scope::Read]);
    let before = read(&s, "plain", &reader, None).await;
    let was = (before.status(), before.bytes().await.expect("body"));
    consent(&s, &json!({"purposes": ["support"], "scope": "full"})).await;
    require(&s, true);
    let answer = read(&s, "plain", &reader, Some("support")).await;
    assert_eq!(answer.headers()["etag"], tag, "the same tag");
    assert_eq!(
        (answer.status(), answer.bytes().await.expect("body")),
        was,
        "the same answer"
    );
    let reads: Vec<_> = recorded(&s)
        .into_iter()
        .filter(|(action, ..)| action == "read")
        .map(|(_, status, ..)| status)
        .collect();
    assert_eq!(
        reads,
        [200, 200],
        "each read recorded as the read, status 200"
    );
}

#[tokio::test]
async fn each_refusal_is_recorded_under_the_action_of_the_read() {
    let s = server().await;
    stored(&s).await;
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    read(&s, "plain", &reader, None).await;
    read(&s, "masked", &reader, Some("support")).await;
    consent(&s, &json!({"purposes": ["support"], "scope": "summary"})).await;
    read(&s, "subject", &reader, Some("marketing")).await;
    read(&s, "all", &reader, Some("support")).await;
    let log: Vec<_> = recorded(&s)
        .into_iter()
        .filter(|(action, ..)| action.starts_with("read") || action.starts_with("reveal"))
        .map(|(action, status, ..)| (action, status))
        .collect();
    assert_eq!(
        log,
        [
            ("read".to_owned(), 400),
            ("read_masked".to_owned(), 403),
            ("reveal_subject".to_owned(), 403),
            ("reveal_all".to_owned(), 403),
        ],
        "a refusal is a record of the action, with the status it was answered"
    );
}

#[tokio::test]
async fn turning_the_setting_off_again_lets_a_read_through_without_a_header() {
    let s = server().await;
    stored(&s).await;
    let reader = s.key(&[Scope::Read]);
    require(&s, true);
    refused(
        read(&s, "plain", &reader, None).await,
        400,
        "purpose-required",
        "on",
    )
    .await;
    require(&s, false);
    assert_eq!(read(&s, "plain", &reader, None).await.status(), 200, "off");
}

#[tokio::test]
async fn the_legal_routes_the_list_and_the_search_are_not_asked_for_a_purpose() {
    let s = server().await;
    stored(&s).await;
    require(&s, true);
    let legal = s.key(&[Scope::Legal]);
    let reader = s.key(&[Scope::Read]);
    assert_eq!(
        get(&s, &format!("/legal/vcons/{UUID}"), &legal)
            .await
            .status(),
        200,
        "a legal read is not a consent read"
    );
    assert_eq!(
        get(&s, "/vcons", &reader).await.status(),
        200,
        "the list names vCons and holds none of their content"
    );
}

#[tokio::test]
async fn a_read_by_a_tenant_that_does_not_require_consent_asks_the_registry_nothing() {
    let s = server().await;
    stored(&s).await;
    let reader = s.key(&[Scope::Read]);
    assert_eq!(read(&s, "plain", &reader, None).await.status(), 200, "off");
    // As if another server sharing the registry had turned it on.
    s.tenants
        .put_setting_unseen_for_test(s.tenant, "consent_required", "true");
    assert_eq!(
        read(&s, "plain", &reader, None).await.status(),
        200,
        "the table this server holds answers, not a read of the registry"
    );
    s.tenants.age_limits();
    let before = s.tenants.limit_refreshes();
    assert_eq!(
        read(&s, "plain", &reader, None).await.status(),
        200,
        "the request that finds the table stale is served from it"
    );
    for _ in 0..200 {
        if s.tenants.limit_refreshes() > before {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    refused(
        read(&s, "plain", &reader, None).await,
        400,
        "purpose-required",
        "once the table is refreshed",
    )
    .await;
}

#[tokio::test]
async fn a_tenant_whose_stored_settings_do_not_read_back_is_held_to_consent_and_no_other() {
    let s = server().await;
    stored(&s).await;
    let reader = s.key(&[Scope::Read]);
    assert_eq!(read(&s, "plain", &reader, None).await.status(), 200, "off");
    s.tenants
        .put_setting_unseen_for_test(s.tenant, "no.such.setting", "1");
    s.tenants.age_limits();
    let before = s.tenants.limit_refreshes();
    read(&s, "plain", &reader, None).await;
    for _ in 0..200 {
        if s.tenants.limit_refreshes() > before {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    refused(
        read(&s, "plain", &reader, None).await,
        400,
        "purpose-required",
        "damaged settings",
    )
    .await;
}

/// The records of the tenant's log, whole.
fn records(s: &Server) -> Vec<Value> {
    s.tenants.store(s.tenant).expect("its store").records()
}

/// Each record of `action` as `(status, purpose)`.
fn purposes(s: &Server, action: &str) -> Vec<(u64, Option<String>)> {
    records(s)
        .into_iter()
        .filter(|r| r["action"] == action)
        .map(|r| {
            (
                r["status"].as_u64().expect("a status"),
                r.get("purpose")
                    .map(|p| p.as_str().expect("text").to_owned()),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_read_a_masked_read_and_a_reveal_record_the_purpose_they_named() {
    let s = server().await;
    stored(&s).await;
    consent(&s, &json!({"purposes": ["support"], "scope": "full"})).await;
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    for view in ["plain", "masked", "subject"] {
        let answer = read(&s, view, &reader, Some("support")).await;
        assert_eq!(answer.status(), 200, "{view} is allowed");
    }
    let named = |status| (status, Some("support".to_owned()));
    assert_eq!(purposes(&s, "read"), [named(200)], "the read");
    assert_eq!(purposes(&s, "read_masked"), [named(200)], "the masked read");
    assert_eq!(purposes(&s, "reveal_subject"), [named(200)], "the reveal");
}

#[tokio::test]
async fn a_read_that_named_no_purpose_records_none() {
    let s = server().await;
    stored(&s).await;
    let reader = s.key(&[Scope::Read]);
    for view in VIEWS {
        read(&s, view, &reader, None).await;
    }
    assert!(
        records(&s).iter().all(|r| r.get("purpose").is_none()),
        "no record states a purpose when none was sent"
    );
}

#[tokio::test]
async fn each_kind_of_refusal_after_the_purpose_is_admitted_records_it() {
    let s = server().await;
    stored(&s).await;
    require(&s, true);
    let reader = s.key(&[Scope::Read]);
    // No consent record at all.
    read(&s, "plain", &reader, Some("support")).await;
    consent(&s, &json!({"purposes": ["support"], "scope": "summary"})).await;
    // A purpose the record does not list.
    read(&s, "masked", &reader, Some("marketing")).await;
    // A scope that bars the view.
    read(&s, "subject", &reader, Some("support")).await;
    // Not one token: not a purpose to state.
    read(&s, "all", &reader, Some("Two Words")).await;
    assert_eq!(
        purposes(&s, "read"),
        [(403, Some("support".to_owned()))],
        "no consent record"
    );
    assert_eq!(
        purposes(&s, "read_masked"),
        [(403, Some("marketing".to_owned()))],
        "a purpose not listed"
    );
    assert_eq!(
        purposes(&s, "reveal_subject"),
        [(403, Some("support".to_owned()))],
        "a scope that bars the view"
    );
    assert_eq!(
        purposes(&s, "reveal_all"),
        [(400, None)],
        "a malformed purpose is stated by no record"
    );
}
