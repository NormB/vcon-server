// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The purpose of a read of a vCon: the `Purpose` header, and the check
//! that a tenant requiring consent makes before `GET /vcons/{uuid}`
//! answers (src/consent.rs, [`decide`](crate::consent::decide)).

use axum::http::HeaderMap;

use super::{Admitted, Problem, blocking, failed};
use crate::consent::{self, Refusal, View};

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
    store: &std::sync::Arc<crate::store::Store>,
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
