//! The purpose of a read of a vCon: the `Purpose` header, and the check
//! that a tenant requiring consent makes before `GET /vcons/{uuid}`
//! answers (src/consent.rs, [`decide`](crate::consent::decide)).

use axum::http::HeaderMap;

use super::{Admitted, App, Problem, blocking, failed};
use crate::consent::{self, Refusal, View};

/// The purpose a request names: None without the header. A header that
/// is not one token (`[a-z0-9_.-]`, 1 to 64 characters), or two headers,
/// is [`Problem::PurposeRequired`], whether or not the tenant requires
/// consent: a request with a header that cannot be a purpose is wrong.
pub(super) fn named(headers: &HeaderMap) -> Result<Option<String>, Problem> {
    let mut all = headers.get_all("purpose").iter();
    let Some(first) = all.next() else {
        return Ok(None);
    };
    if all.next().is_some() {
        return Err(Problem::PurposeRequired);
    }
    first
        .to_str()
        .ok()
        .filter(|text| consent::is_token(text))
        .map(|text| Some(text.to_owned()))
        .ok_or(Problem::PurposeRequired)
}

/// The problem a refusal of the record is answered as: no consent in
/// force (no record, revoked, expired) is one problem.
pub(super) fn problem_of(refusal: Refusal) -> Problem {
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
    app: &App,
    admitted: &Admitted,
    uuid: uuid::Uuid,
    purpose: Option<String>,
    view: View,
) -> Result<(), Problem> {
    let (tenants, tenant) = (app.tenants.clone(), admitted.tenant);
    let required = blocking(move || tenants.consent_required(tenant))
        .await
        .map_err(Problem::Tenant)?;
    if !required {
        return Ok(());
    }
    let purpose = purpose.ok_or(Problem::PurposeRequired)?;
    let store = admitted.store.clone();
    blocking(move || store.consent_decision(uuid, &purpose, view))
        .await
        .map_err(failed)?
        .map_err(problem_of)
}
