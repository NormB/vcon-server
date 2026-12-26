// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The purpose of a read of a vCon: the `Purpose` header, and the check
//! that a tenant requiring consent makes before `GET /vcons/{uuid}`
//! answers (src/consent.rs, [`decide`](crate::consent::decide)). A list and
//! a search name their purpose the same way ([`asked`]); which vCons they
//! show is decided vCon by vCon, in the store.

use std::sync::Arc;

use axum::http::HeaderMap;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use super::{Admitted, Problem, blocking, failed};
use crate::consent::{self, Asked, Refusal, View};
use crate::store::Store;

/// The purpose a request names: None without the header. A header that
/// is not one token (`[a-z0-9_.-]`, 1 to 64 characters), or two headers,
/// is [`Problem::PurposeRequired`], whether or not the tenant requires
/// consent: a request with a header that cannot be a purpose is wrong.
pub(super) fn named(headers: &HeaderMap) -> Result<Option<&str>, Problem> {
    let mut all = headers.get_all("purpose").iter();
    let Some(first) = all.next() else {
        return Ok(None);
    };
    if all.next().is_some() {
        return Err(Problem::PurposeRequired);
    }
    first
        .to_str()
        .map_err(|_| Problem::PurposeRequired)
        .and_then(token)
        .map(Some)
}

/// What a list or a search of `admitted` is asked for: the purpose its
/// headers name, and whether its tenant requires one.
pub(super) fn asked(admitted: &Admitted, headers: &HeaderMap) -> Result<Asked, Problem> {
    let asked = Asked {
        purpose: named(headers)?.map(str::to_owned),
        required: admitted.limits.consent_required,
    };
    if asked.required && asked.purpose.is_none() {
        return Err(Problem::PurposeRequired);
    }
    Ok(asked)
}

/// The answer to a list or a search refused as `problem`. For want of a
/// purpose of a tenant that requires consent it says where one goes and
/// which ones there are ([`choices`]).
pub(super) async fn refused(admitted: &Admitted, problem: Problem) -> Response {
    if !(matches!(problem, Problem::PurposeRequired) && admitted.limits.consent_required) {
        return problem.into_response();
    }
    (
        problem.status(),
        [(CONTENT_TYPE, "application/problem+json")],
        choices(&admitted.store, "the header Purpose")
            .await
            .to_string(),
    )
        .into_response()
}

/// The document of [`Problem::PurposeRequired`] with two members more:
/// `detail` names `place`, where the purpose goes, and `purposes` lists
/// those that the tenant's consent records in force name. A key that may
/// list may read those records too, so this tells it nothing new.
/// `purposes` is left out when they cannot be read.
pub(crate) async fn choices(store: &Arc<Store>, place: &str) -> Value {
    let store = store.clone();
    let known = blocking(move || store.known_purposes()).await;
    let mut document = Problem::PurposeRequired.document();
    document["detail"] = format!(
        "This tenant requires consent. Name what the request is for in {place}: one of the \
         purposes that the vCons' consent records list."
    )
    .into();
    if let Ok(known) = known {
        document["purposes"] = known.into();
    }
    document
}

/// `text` when it is one purpose token, else [`Problem::PurposeRequired`]:
/// the one rule of the header and of the MCP tool's `purpose`.
pub(crate) fn token(text: &str) -> Result<&str, Problem> {
    if consent::is_token(text) {
        Ok(text)
    } else {
        Err(Problem::PurposeRequired)
    }
}

/// The problem a refusal of the record is answered as: no consent in
/// force (no record, revoked, expired) is one problem.
fn problem_of(refusal: Refusal) -> Problem {
    match refusal {
        Refusal::NoRecord | Refusal::Revoked | Refusal::Expired => Problem::ConsentRequired,
        Refusal::PurposeNotAllowed => Problem::PurposeNotAllowed,
        Refusal::ScopeTooNarrow => Problem::ConsentScope,
    }
}

/// Lets a read of `uuid` for `purpose` of `view` through, or says why
/// not. A tenant that does not require consent lets every read through.
/// One that does needs the header, and a record in force that lists the
/// purpose and whose scope allows the view. It writes no record of its
/// own: the caller records the refusal, or the read.
pub(super) async fn guard(
    admitted: &Admitted,
    uuid: uuid::Uuid,
    purpose: Option<&str>,
    view: View,
) -> Result<(), Problem> {
    // The table every request read to be rated carries the flag: a tenant
    // that does not require consent costs this read nothing more.
    if !admitted.limits.consent_required {
        return Ok(());
    }
    decide(&admitted.store, uuid, purpose, view).await
}

/// The decision of a tenant that requires consent: the purpose must be
/// named, and the record in force must list it and allow `view`.
pub(crate) async fn decide(
    store: &Arc<Store>,
    uuid: uuid::Uuid,
    purpose: Option<&str>,
    view: View,
) -> Result<(), Problem> {
    let purpose = purpose.ok_or(Problem::PurposeRequired)?.to_owned();
    let store = store.clone();
    blocking(move || store.consent_decision(uuid, &purpose, view))
        .await
        .map_err(failed)?
        .map_err(problem_of)
}
