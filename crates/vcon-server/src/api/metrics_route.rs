// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `GET /metrics`: the server's metrics in Prometheus's text format
//! (src/metrics.rs), for an operator key that holds the `metrics` scope.
//!
//! A scraper asks every few seconds, so each answer is counted, one record
//! per key, status and minute, as a health check is, not recorded one by
//! one.

use std::sync::Arc;

use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use super::{App, Problem, authenticated, blocking};
use crate::access::{self, Scope};
use crate::audit::{Action, Actor, Entry};

/// `GET /metrics`: 200 with the metrics for an operator key holding
/// `metrics`; 403 `forbidden` for any other key; 503 `unavailable` when
/// the registry cannot be read. The answer is counted as `metrics` in the
/// admin log, or a tenant key's refusal in its tenant's log; one that
/// cannot be counted is 503 `audit-failed`.
pub(super) async fn metrics(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let caller = match authenticated(&app, &headers).await {
        Ok(caller) => caller,
        Err(refused) => return refused.into_response(),
    };
    let allowed = access::require(&caller, Scope::Metrics).is_ok();
    let tenants = app.tenants.clone();
    let (read, counted) = blocking(move || {
        let read = allowed.then(|| tenants.metrics_text());
        let status = match &read {
            None => 403,
            Some(Ok(_)) => 200,
            Some(Err(_)) => 503,
        };
        let entry = Entry {
            actor: Actor::Key(caller.key),
            action: Action::Metrics,
            target: None,
            version: None,
            status,
        };
        let counted = match caller.tenant.map(|t| tenants.store(t)) {
            Some(Ok(store)) => store.count(&entry).is_ok(),
            _ => tenants.count_admin(&entry).is_ok(),
        };
        (read, counted)
    })
    .await;
    match (read, counted) {
        (_, false) => Problem::AuditFailed.into_response(),
        (None, true) => Problem::Forbidden(Some(Scope::Metrics)).into_response(),
        (Some(Err(_)), true) => Problem::Unavailable.into_response(),
        (Some(Ok(text)), true) => (
            StatusCode::OK,
            [(CONTENT_TYPE, crate::metrics::CONTENT_TYPE)],
            text,
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use reqwest::Method;
    use serde_json::json;

    use super::super::reveal_routes::{call, stored_as};
    use super::super::tests::pipeline::{Server, problem, server};
    use crate::access::{Scope, Scopes};
    use crate::audit::Actor;

    const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

    /// An operator key holding `scopes`, made as the command line makes
    /// one.
    fn operator(s: &Server, scopes: &[Scope]) -> String {
        s.tenants
            .create_key(Actor::Cli, None, Scopes::of(scopes), "scraper")
            .expect("an operator key")
            .token
    }

    async fn scrape(s: &Server, token: &str) -> reqwest::Response {
        s.client()
            .get(s.url("/metrics"))
            .bearer_auth(token)
            .send()
            .await
            .expect("an answer")
    }

    /// The value of the sample `line` names, such as
    /// `vcon_erase_party_total{outcome="done"}`; None when absent.
    fn sample(text: &str, line: &str) -> Option<u64> {
        text.lines()
            .find_map(|l| l.strip_prefix(line)?.strip_prefix(' '))
            .map(|v| v.parse().expect("a whole number"))
    }

    /// The counted records of `GET /metrics` in the admin log: (status,
    /// count).
    fn counted(s: &Server) -> Vec<(u64, u64)> {
        s.tenants
            .admin_records()
            .iter()
            .filter(|r| r["action"] == "metrics")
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
            "uuid": UUID, "created_at": "2026-10-23T12:00:00Z", "subject": "s",
            "parties": [{"tel": "+15555550100", "name": "Alice"},
                        {"tel": "+15555550101", "name": "Bob"}],
            "dialog": [{"type": "text", "start": "2026-10-23T12:00:01Z", "parties": 0,
                        "mediatype": "text/plain", "body": "hello", "encoding": "none"}],
            "analysis": [], "attachments": []
        }))
        .expect("json")
    }

    async fn erase(s: &Server, token: &str, tag: &str, party: u64) -> u16 {
        s.client()
            .post(s.url(&format!("/vcons/{UUID}/erase-party")))
            .bearer_auth(token)
            .header("if-match", tag)
            .json(&json!({"party": party}))
            .send()
            .await
            .expect("an answer")
            .status()
            .as_u16()
    }

    #[tokio::test]
    async fn a_metrics_key_reads_the_text_format_and_each_scrape_is_counted() {
        let s = server().await;
        let scraper = operator(&s, &[Scope::Metrics]);
        for _ in 0..3 {
            let answer = scrape(&s, &scraper).await;
            assert_eq!(answer.status(), 200, "the metrics key is answered");
            assert_eq!(
                answer.headers()["content-type"],
                "text/plain; version=0.0.4; charset=utf-8",
                "Prometheus's text format"
            );
            let text = answer.text().await.expect("text");
            assert_eq!(
                sample(&text, "vcon_erase_party_total{outcome=\"done\"}"),
                Some(0),
                "no erasure yet: {text}"
            );
            assert_eq!(
                sample(
                    &text,
                    &format!("vcon_purges_total{{tenant=\"{}\"}}", s.tenant)
                ),
                Some(0),
                "the tenant has a line: {text}"
            );
        }
        assert_eq!(counted(&s), [(200, 3)], "three scrapes, one counted record");
    }

    /// Least privilege: the scope reaches this route alone, and no other
    /// key reaches this route.
    #[tokio::test]
    async fn only_a_metrics_key_is_answered_and_it_reaches_nothing_else() {
        let s = server().await;
        let scraper = operator(&s, &[Scope::Metrics]);
        let admin = operator(&s, &[Scope::Admin]);
        let reader = s.key(&[Scope::Read]);
        for (token, who) in [(&admin, "an admin key"), (&reader, "a tenant key")] {
            let answer = scrape(&s, token).await;
            assert_eq!(answer.status(), 403, "{who}");
            assert_eq!(problem(answer).await, "forbidden", "{who}");
        }
        for (method, path) in [
            (Method::GET, "/admin/tenants".to_owned()),
            (Method::GET, format!("/admin/tenants/{}/keys", s.tenant)),
            (Method::GET, "/admin/audit".to_owned()),
            (Method::GET, format!("/vcons/{UUID}")),
            (Method::GET, "/vcons".to_owned()),
        ] {
            let answer = call(&s, method.clone(), &path, &scraper).await;
            assert_eq!(answer.status(), 403, "{method} {path}");
        }
        assert_eq!(
            counted(&s),
            [(403, 1)],
            "the admin key's refusal is counted"
        );
        let reader_log = s.tenant_log("metrics");
        assert_eq!(
            reader_log
                .iter()
                .map(|r| (r["status"].clone(), r["count"].clone()))
                .collect::<Vec<_>>(),
            [(json!(403), json!(1))],
            "the tenant key's refusal is counted in its tenant's log"
        );
    }

    /// A request the pipeline refuses, with no key, a bad key or a key
    /// that may not delete, is answered and not counted: only a caller
    /// with a delete key moves the erasure count.
    #[tokio::test]
    async fn an_erasure_refused_before_its_caller_is_admitted_is_not_counted() {
        let s = server().await;
        let tag = stored_as(&s, "application/vcon", vcon()).await;
        let metrics = operator(&s, &[Scope::Metrics]);
        for (token, status, who) in [
            ("bogus".to_owned(), 401, "a bad key"),
            (metrics.clone(), 403, "a metrics key"),
            (s.key(&[Scope::Read]), 403, "a read key"),
        ] {
            assert_eq!(erase(&s, &token, &tag, 0).await, status, "{who}");
        }
        let unkeyed = s
            .client()
            .post(s.url(&format!("/vcons/{UUID}/erase-party")))
            .header("if-match", &tag)
            .header("content-type", "application/json")
            .body(r#"{"party":0}"#)
            .send()
            .await
            .expect("an answer");
        assert_eq!(unkeyed.status(), 401, "no key");
        let text = scrape(&s, &metrics).await.text().await.expect("text");
        let erasures: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("vcon_erase_party_total{"))
            .collect();
        assert_eq!(
            erasures,
            ["vcon_erase_party_total{outcome=\"done\"} 0"],
            "no refusal before admission is counted: {text}"
        );
    }

    /// The erasures of this process by outcome, and the tenant's purges,
    /// which wait for a rotation: an erasure purges every older version.
    #[tokio::test]
    async fn erasures_are_counted_by_outcome_and_their_purges_await_rotation() {
        let s = server().await;
        let deleter = s.key(&[Scope::Delete]);
        let tag = stored_as(&s, "application/vcon", vcon()).await;
        assert_eq!(erase(&s, &deleter, &tag, 7).await, 404, "no party 7");
        assert_eq!(erase(&s, &deleter, "\"0\"", 0).await, 412, "an old tag");
        let replaced = s
            .client()
            .put(s.url(&format!("/vcons/{UUID}")))
            .bearer_auth(s.key(&[Scope::Write]))
            .header("if-match", &tag)
            .header("content-type", "application/vcon")
            .body(vcon())
            .send()
            .await
            .expect("an answer");
        assert_eq!(replaced.status(), 200, "a second version");
        let tag = replaced.headers()["etag"].to_str().expect("tag").to_owned();
        assert_eq!(erase(&s, &deleter, &tag, 0).await, 200, "erased");
        let text = scrape(&s, &operator(&s, &[Scope::Metrics]))
            .await
            .text()
            .await
            .expect("text");
        for (line, value) in [
            ("vcon_erase_party_total{outcome=\"done\"}", 1),
            ("vcon_erase_party_total{outcome=\"party-not-found\"}", 1),
            ("vcon_erase_party_total{outcome=\"precondition-failed\"}", 1),
        ] {
            assert_eq!(sample(&text, line), Some(value), "{line}: {text}");
        }
        let tenant = |name: &str| sample(&text, &format!("{name}{{tenant=\"{}\"}}", s.tenant));
        assert_eq!(
            tenant("vcon_purges_total"),
            Some(2),
            "both older versions: {text}"
        );
        assert_eq!(
            tenant("vcon_purges_awaiting_rotation"),
            Some(2),
            "no rotation since: {text}"
        );
        assert_eq!(tenant("vcon_purges_rotated_total"), Some(0), "{text}");
        assert_eq!(
            tenant("vcon_tenant_key_wraps"),
            Some(64),
            "one block of wraps reserved for its two versions: {text}"
        );
        assert_eq!(
            sample(&text, "vcon_keys_past_wrap_warning"),
            Some(0),
            "{text}"
        );
        assert_eq!(
            sample(&text, "vcon_metrics_tenants_unread"),
            Some(0),
            "{text}"
        );
    }
}
