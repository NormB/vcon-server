// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `GET /admin/inventory`: the server's inventory (src/inventory.rs), for
//! an operator key that holds the `inventory` scope. Served only by a build
//! with the cargo feature `fleet` whose configuration says
//! `fleet.inventory = true`, and only where operator keys are served;
//! anywhere else the path is one no route serves.
//!
//! The key is checked from the headers before anything else is read, and
//! each answer is counted, one record per key, status and minute, as a
//! scrape of the metrics is.

use std::sync::Arc;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};

use super::{App, Problem};

/// `GET /admin/inventory`: 200 with the inventory for an operator key
/// holding `inventory`; 403 `forbidden` for any other key, `admin`
/// included; 503 `unavailable` when the registry cannot be read. The answer
/// is counted as `inventory` in the admin log, or a tenant key's refusal in
/// its tenant's log; one that cannot be counted is 503 `audit-failed`. 404
/// `no-route`, with no key read, where the inventory is not served.
#[cfg(feature = "fleet")]
pub(super) async fn inventory(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    use axum::http::StatusCode;

    use super::{authenticated, blocking, json_answer};
    use crate::access::{self, Scope};
    use crate::audit::{Action, Actor, Entry};

    let Some(inventory) = app.inventory.clone() else {
        return Problem::NoRoute.into_response();
    };
    let caller = match authenticated(&app, &headers).await {
        Ok(caller) => caller,
        Err(refused) => return refused.into_response(),
    };
    let allowed = access::require(&caller, Scope::Inventory).is_ok();
    let (tenants, quota) = (app.tenants.clone(), app.quotas.default_quota());
    let (read, counted) = blocking(move || {
        let read = allowed.then(|| inventory.document(&tenants, quota));
        let status = match &read {
            None => 403,
            Some(Ok(_)) => 200,
            Some(Err(_)) => 503,
        };
        let entry = Entry {
            actor: Actor::Key(caller.key),
            action: Action::Inventory,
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
        (None, true) => Problem::Forbidden(Some(Scope::Inventory)).into_response(),
        (Some(Err(_)), true) => Problem::Unavailable.into_response(),
        (Some(Ok(document)), true) => json_answer(StatusCode::OK, &document),
    }
}

/// `GET /admin/inventory` in a build without the cargo feature `fleet`: a
/// path no route serves.
#[cfg(not(feature = "fleet"))]
pub(super) async fn inventory(State(_app): State<Arc<App>>, _headers: HeaderMap) -> Response {
    Problem::NoRoute.into_response()
}

#[cfg(all(test, feature = "fleet"))]
mod tests;
