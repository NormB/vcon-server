// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The consent routes of a vCon: `PUT`, `GET` and `DELETE`
//! `/vcons/{uuid}/consent`. A key with `write` sets or revokes the record,
//! a key with `read` reads it. The record is metadata beside the vCon
//! (src/consent.rs): none of these routes makes a version or changes an
//! ETag. A tenant that requires consent reads the record at each read of
//! the vCon (src/api/purpose.rs); these routes only store and show it.

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use super::{
    Admitted, App, Problem, StoreCaller, UriPath, admit_with_body, blocking, failed, refusal,
};
use crate::access::Scope;
use crate::audit::Action;
use crate::consent::Consent;

/// The route's shared start: the key, its scope, then the path's uuid;
/// each refusal is recorded as `action`. A body is let go.
async fn admitted(
    app: &Arc<App>,
    headers: &HeaderMap,
    body: Body,
    scope: Scope,
    action: Action,
    uuid: &str,
) -> Result<(Admitted, uuid::Uuid), Problem> {
    let (admitted, uuid, _) = admitted_with_body(app, headers, body, scope, action, uuid).await?;
    Ok((admitted, uuid))
}

/// [`admitted`], for the route that takes a body.
async fn admitted_with_body(
    app: &Arc<App>,
    headers: &HeaderMap,
    body: Body,
    scope: Scope,
    action: Action,
    uuid: &str,
) -> Result<(Admitted, uuid::Uuid, Bytes), Problem> {
    let (admitted, body) = admit_with_body(app, headers, body, scope, action).await?;
    let Some(uuid) = vcon::parse_uuid(uuid) else {
        let refused = Problem::BadPathUuid;
        let entry = refusal(admitted.caller.key, action, refused);
        return Err(app.refuse(Some(admitted.tenant), entry, refused).await);
    };
    Ok((admitted, uuid, body))
}

/// A record as an answer: its JSON, as it is kept.
fn record_answer(record: &Consent) -> Response {
    (
        StatusCode::OK,
        [(CONTENT_TYPE, "application/json")],
        record.to_json(),
    )
        .into_response()
}

/// `PUT /vcons/{uuid}/consent`: replaces the record with the body's and
/// clears a revocation. Answers the record as kept.
pub(super) async fn set(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::ConsentSet;
    let found = admitted_with_body(&app, &headers, body, Scope::Write, action, &uuid).await;
    let (admitted, uuid, body) = match found {
        Ok(found) => found,
        Err(refused) => return refused.into_response(),
    };
    let Ok(record) = Consent::from_request(&body) else {
        let refused = Problem::InvalidBody;
        let entry = refusal(admitted.caller.key, action, refused);
        return app
            .refuse(Some(admitted.tenant), entry, refused)
            .await
            .into_response();
    };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    // Store records its own outcomes.
    match blocking(move || store.set_consent(&StoreCaller { key }, uuid, &record)).await {
        Ok(kept) => record_answer(&kept),
        Err(error) => failed(error).into_response(),
    }
}

/// `GET /vcons/{uuid}/consent`: the record, as kept, revoked or expired
/// or not; 404 when the vCon has none.
pub(super) async fn read(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::ConsentRead;
    let (admitted, uuid) = match admitted(&app, &headers, body, Scope::Read, action, &uuid).await {
        Ok(found) => found,
        Err(refused) => return refused.into_response(),
    };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    match blocking(move || store.consent(&StoreCaller { key }, uuid)).await {
        Ok(record) => record_answer(&record),
        Err(error) => failed(error).into_response(),
    }
}

/// `DELETE /vcons/{uuid}/consent`: revokes the record, which stays with
/// its `revoked_at`; 404 when the vCon has none. Also 204 for a record
/// already revoked, which keeps its first time.
pub(super) async fn revoke(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::ConsentRevoke;
    let (admitted, uuid) = match admitted(&app, &headers, body, Scope::Write, action, &uuid).await {
        Ok(found) => found,
        Err(refused) => return refused.into_response(),
    };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    match blocking(move || store.revoke_consent(&StoreCaller { key }, uuid)).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use reqwest::Method;
    use serde_json::{Value, json};

    use super::super::reveal_routes::{UUID, call, get, recorded, stored};
    use super::super::tests::pipeline::{Server, problem, server};
    use crate::access::Scope;

    const OTHER: &str = "0199e5c6-0d7a-7c11-8000-000000000001";

    fn path(uuid: &str) -> String {
        format!("/vcons/{uuid}/consent")
    }

    async fn put(s: &Server, uuid: &str, token: &str, body: &Value) -> reqwest::Response {
        s.client()
            .put(s.url(&path(uuid)))
            .bearer_auth(token)
            .json(body)
            .send()
            .await
            .expect("an answer")
    }

    fn grant() -> Value {
        json!({
            "purposes": ["support", "qa.review"],
            "scope": "summary",
            "expires_at": "2027-01-02T03:04:05Z",
            "granted_by": "ticket 42"
        })
    }

    #[tokio::test]
    async fn a_record_is_set_read_and_revoked() {
        let s = server().await;
        stored(&s).await;
        let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));

        let set = put(&s, UUID, &writer, &grant()).await;
        assert_eq!(set.status(), 200, "set");
        assert_eq!(
            set.headers()["content-type"],
            "application/json",
            "set: media type"
        );
        assert_eq!(
            set.json::<Value>().await.expect("json"),
            grant(),
            "set body"
        );

        let read = get(&s, &path(UUID), &reader).await;
        assert_eq!(read.status(), 200, "read");
        assert_eq!(read.json::<Value>().await.expect("json"), grant(), "read");

        let revoked = call(&s, Method::DELETE, &path(UUID), &writer).await;
        assert_eq!(revoked.status(), 204, "revoke");
        assert!(revoked.bytes().await.expect("body").is_empty(), "no body");

        let read = get(&s, &path(UUID), &reader).await;
        assert_eq!(read.status(), 200, "a revoked record is still read");
        let shown = read.json::<Value>().await.expect("json");
        assert_eq!(shown["purposes"], grant()["purposes"], "kept");
        assert!(
            shown["revoked_at"]
                .as_str()
                .is_some_and(|at| at.ends_with('Z')),
            "revoked_at, set by the server: {shown}"
        );
    }

    #[tokio::test]
    async fn a_set_replaces_the_record_and_clears_the_revocation() {
        let s = server().await;
        stored(&s).await;
        let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
        put(&s, UUID, &writer, &grant()).await;
        call(&s, Method::DELETE, &path(UUID), &writer).await;

        let second = json!({"purposes": ["billing"], "scope": "full"});
        assert_eq!(put(&s, UUID, &writer, &second).await.status(), 200, "set");

        let shown = get(&s, &path(UUID), &reader).await;
        assert_eq!(
            shown.json::<Value>().await.expect("json"),
            second,
            "only the second record, not revoked"
        );
    }

    #[tokio::test]
    async fn the_scopes_are_write_to_set_and_revoke_and_read_to_read() {
        let s = server().await;
        stored(&s).await;
        let (writer, reader, other) = (
            s.key(&[Scope::Write]),
            s.key(&[Scope::Read]),
            s.key(&[Scope::Delete, Scope::Legal]),
        );
        put(&s, UUID, &writer, &grant()).await;
        for (method, token, want) in [
            (Method::PUT, &reader, 403),
            (Method::PUT, &other, 403),
            (Method::DELETE, &reader, 403),
            (Method::DELETE, &other, 403),
            (Method::GET, &writer, 403),
            (Method::GET, &other, 403),
            (Method::GET, &reader, 200),
        ] {
            let answer = if method == Method::PUT {
                put(&s, UUID, token, &grant()).await
            } else {
                call(&s, method.clone(), &path(UUID), token).await
            };
            assert_eq!(answer.status(), want, "{method} with the wrong scope");
        }
        let log = recorded(&s);
        assert!(
            !log.iter()
                .any(|(action, status, _, _)| action == "consent_revoke" && *status == 204),
            "a refused revoke changed nothing: {log:?}"
        );
        assert_eq!(
            get(&s, &path(UUID), &reader)
                .await
                .json::<Value>()
                .await
                .expect("json"),
            grant(),
            "the record is not revoked"
        );
    }

    #[tokio::test]
    async fn a_missing_key_is_401_and_a_bad_uuid_is_400() {
        let s = server().await;
        let answer = s
            .client()
            .get(s.url(&path(UUID)))
            .send()
            .await
            .expect("an answer");
        assert_eq!(answer.status(), 401, "no key");
        let writer = s.key(&[Scope::Write]);
        let answer = put(&s, "not-a-uuid", &writer, &grant()).await;
        assert_eq!(answer.status(), 400, "a bad uuid");
        assert_eq!(problem(answer).await, "bad-path-uuid", "its problem");
    }

    #[tokio::test]
    async fn a_body_that_is_not_a_record_is_422_and_sets_nothing() {
        let s = server().await;
        stored(&s).await;
        let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
        let many: Vec<String> = (0..17).map(|n| format!("p{n}")).collect();
        for body in [
            json!({}),
            json!({"purposes": [], "scope": "full"}),
            json!({"purposes": many, "scope": "full"}),
            json!({"purposes": ["a", "a"], "scope": "full"}),
            json!({"purposes": ["Not A Token"], "scope": "full"}),
            json!({"purposes": ["a"], "scope": "everything"}),
            json!({"purposes": ["a"], "scope": "full", "expires_at": "soon"}),
            json!({"purposes": ["a"], "scope": "full", "granted_by": "x".repeat(257)}),
            json!({"purposes": ["a"], "scope": "full", "revoked_at": "2027-01-02T03:04:05Z"}),
            json!("a string"),
        ] {
            let answer = put(&s, UUID, &writer, &body).await;
            assert_eq!(answer.status(), 422, "{body}");
            assert_eq!(problem(answer).await, "invalid-body", "{body}");
        }
        let not_json = s
            .client()
            .put(s.url(&path(UUID)))
            .bearer_auth(&writer)
            .body("not json")
            .send()
            .await
            .expect("an answer");
        assert_eq!(not_json.status(), 422, "not JSON");
        assert_eq!(
            get(&s, &path(UUID), &reader).await.status(),
            404,
            "no refused body set a record"
        );
        let refused = recorded(&s)
            .into_iter()
            .filter(|(action, status, _, _)| action == "consent_set" && *status == 422)
            .count();
        assert_eq!(refused, 11, "each refusal is recorded");
    }

    #[tokio::test]
    async fn a_vcon_with_no_record_has_none_to_read_or_revoke() {
        let s = server().await;
        stored(&s).await;
        let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
        let answer = get(&s, &path(UUID), &reader).await;
        assert_eq!(answer.status(), 404, "read");
        assert_eq!(problem(answer).await, "not-found", "read: problem");
        let answer = call(&s, Method::DELETE, &path(UUID), &writer).await;
        assert_eq!(answer.status(), 404, "revoke");
    }

    #[tokio::test]
    async fn a_uuid_never_stored_is_404_and_a_deleted_one_is_410() {
        let s = server().await;
        stored(&s).await;
        let (writer, reader, deleter) = (
            s.key(&[Scope::Write]),
            s.key(&[Scope::Read]),
            s.key(&[Scope::Delete]),
        );
        put(&s, UUID, &writer, &grant()).await;
        for (method, uuid, want) in [
            (Method::PUT, OTHER, 404),
            (Method::GET, OTHER, 404),
            (Method::DELETE, OTHER, 404),
        ] {
            let token = if method == Method::GET {
                &reader
            } else {
                &writer
            };
            let answer = if method == Method::PUT {
                put(&s, uuid, token, &grant()).await
            } else {
                call(&s, method.clone(), &path(uuid), token).await
            };
            assert_eq!(answer.status(), want, "{method} of a uuid never stored");
        }
        let answer = call(&s, Method::DELETE, &format!("/vcons/{UUID}"), &deleter).await;
        assert_eq!(answer.status(), 204, "the vCon is deleted");
        for method in [Method::PUT, Method::GET, Method::DELETE] {
            let token = if method == Method::GET {
                &reader
            } else {
                &writer
            };
            let answer = if method == Method::PUT {
                put(&s, UUID, token, &grant()).await
            } else {
                call(&s, method.clone(), &path(UUID), token).await
            };
            assert_eq!(answer.status(), 410, "{method} of a deleted vCon");
            assert_eq!(problem(answer).await, "gone", "{method}: problem");
        }
    }

    #[tokio::test]
    async fn consent_changes_neither_the_vcon_nor_its_tag() {
        let s = server().await;
        let tag = stored(&s).await;
        let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
        let before = get(&s, &format!("/vcons/{UUID}"), &reader).await;
        let before = (
            before.headers()["etag"].to_str().expect("tag").to_owned(),
            before.bytes().await.expect("body"),
        );
        put(&s, UUID, &writer, &grant()).await;
        call(&s, Method::DELETE, &path(UUID), &writer).await;

        let after = get(&s, &format!("/vcons/{UUID}"), &reader).await;
        assert_eq!(after.status(), 200, "a vCon with revoked consent reads");
        assert_eq!(after.headers()["etag"].to_str().expect("tag"), tag, "tag");
        assert_eq!(
            (tag, after.bytes().await.expect("body")),
            before,
            "the same bytes"
        );
    }

    #[tokio::test]
    async fn each_call_is_recorded_under_its_action() {
        let s = server().await;
        stored(&s).await;
        let (writer, reader) = (s.key(&[Scope::Write]), s.key(&[Scope::Read]));
        put(&s, UUID, &writer, &grant()).await;
        get(&s, &path(UUID), &reader).await;
        call(&s, Method::DELETE, &path(UUID), &writer).await;

        let log = recorded(&s);
        for (action, status) in [
            ("consent_set", 200),
            ("consent_read", 200),
            ("consent_revoke", 204),
        ] {
            assert!(
                log.contains(&(action.to_owned(), status, UUID.into(), Value::Null)),
                "{action}: {log:?}"
            );
        }
    }
}
