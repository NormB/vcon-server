// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The renewal route of a vCon: `POST /vcons/{uuid}/renew`. A key with
//! `write` renews a live vCon, so a tenant's `live_retention` counts its
//! period from now. The renewal is metadata beside the vCon: the route
//! makes no version and changes no ETag. A tenant that does not set
//! `live_retention` has nothing to renew against, and the route still
//! answers, as the renewal is kept for when it does.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path as UriPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use super::{App, Problem, StoreCaller, admit, blocking, failed, refusal};
use crate::access::Scope;
use crate::audit::Action;

/// `POST /vcons/{uuid}/renew`: sets the vCon's renewal time to now.
/// Answers 204; 404 for a uuid never stored, 410 for one deleted or
/// purged (an expired vCon is deleted).
pub(super) async fn renew(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::Renew;
    let admitted = match admit(&app, &headers, body, Scope::Write, action).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let Some(uuid) = vcon::parse_uuid(&uuid) else {
        let refused = Problem::BadPathUuid;
        let entry = refusal(admitted.caller.key, action, refused);
        return app
            .refuse(Some(admitted.tenant), entry, refused)
            .await
            .into_response();
    };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    // Store records its own outcomes.
    match blocking(move || store.renew(&StoreCaller { key }, uuid)).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use reqwest::Method;
    use serde_json::Value;

    use super::super::reveal_routes::{UUID, call, get, recorded, stored};
    use super::super::tests::pipeline::{problem, server};
    use crate::access::Scope;

    const OTHER: &str = "0199e5c6-0d7a-7c11-8000-000000000001";

    fn path(uuid: &str) -> String {
        format!("/vcons/{uuid}/renew")
    }

    #[tokio::test]
    async fn a_live_vcon_is_renewed_with_no_body_and_a_recorded_renew() {
        let s = server().await;
        stored(&s).await;
        let writer = s.key(&[Scope::Write]);

        let answer = call(&s, Method::POST, &path(UUID), &writer).await;

        assert_eq!(answer.status(), 204, "renewed");
        assert!(answer.bytes().await.expect("body").is_empty(), "no body");
        let log = recorded(&s);
        assert!(
            log.contains(&("renew".to_owned(), 204, UUID.into(), Value::Null)),
            "recorded: {log:?}"
        );
    }

    #[tokio::test]
    async fn a_renewal_changes_neither_the_vcon_nor_its_tag() {
        let s = server().await;
        let tag = stored(&s).await;
        let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
        let before = get(&s, &format!("/vcons/{UUID}"), &reader).await;
        let before = before.bytes().await.expect("body");

        call(&s, Method::POST, &path(UUID), &writer).await;

        let after = get(&s, &format!("/vcons/{UUID}"), &reader).await;
        assert_eq!(after.headers()["etag"].to_str().expect("tag"), tag, "tag");
        assert_eq!(after.bytes().await.expect("body"), before, "the same bytes");
    }

    #[tokio::test]
    async fn only_a_key_with_write_renews() {
        let s = server().await;
        stored(&s).await;
        let others = s.key(&[Scope::Read, Scope::Delete, Scope::Legal]);

        let answer = call(&s, Method::POST, &path(UUID), &others).await;

        assert_eq!(answer.status(), 403, "no write scope");
        let log = recorded(&s);
        assert!(
            !log.iter()
                .any(|(action, status, _, _)| action == "renew" && *status == 204),
            "nothing was renewed: {log:?}"
        );
    }

    #[tokio::test]
    async fn a_missing_key_is_401_and_a_bad_uuid_is_400() {
        let s = server().await;
        let answer = s
            .client()
            .post(s.url(&path(UUID)))
            .send()
            .await
            .expect("an answer");
        assert_eq!(answer.status(), 401, "no key");
        let writer = s.key(&[Scope::Write]);
        let answer = call(&s, Method::POST, &path("not-a-uuid"), &writer).await;
        assert_eq!(answer.status(), 400, "a bad uuid");
        assert_eq!(problem(answer).await, "bad-path-uuid", "its problem");
    }

    #[tokio::test]
    async fn a_uuid_never_stored_is_404_and_a_deleted_one_is_410() {
        let s = server().await;
        stored(&s).await;
        let (writer, deleter) = (s.key(&[Scope::Write]), s.key(&[Scope::Delete]));

        let answer = call(&s, Method::POST, &path(OTHER), &writer).await;
        assert_eq!(answer.status(), 404, "never stored");
        assert_eq!(problem(answer).await, "not-found", "its problem");

        let answer = call(&s, Method::DELETE, &format!("/vcons/{UUID}"), &deleter).await;
        assert_eq!(answer.status(), 204, "the vCon is deleted");
        let answer = call(&s, Method::POST, &path(UUID), &writer).await;
        assert_eq!(answer.status(), 410, "deleted");
        assert_eq!(problem(answer).await, "gone", "its problem");
        let log = recorded(&s);
        for status in [404, 410] {
            assert!(
                log.iter()
                    .any(|(action, got, _, _)| action == "renew" && *got == status),
                "a renew of {status} is recorded: {log:?}"
            );
        }
    }
}
