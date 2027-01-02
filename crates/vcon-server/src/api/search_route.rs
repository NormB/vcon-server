// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `POST /vcons/search`, and the search both it and the MCP tool
//! `vcon_search` run: one gate, one request rule (search.rs), one scan
//! (store/search.rs).

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::State;
use axum::http::header::{CONTENT_TYPE, RETRY_AFTER};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use super::{App, Problem, admit_with_body, blocking, json_answer, purpose, refusal};
use crate::access::Scope;
use crate::audit::Action;
use crate::consent::Asked;
use crate::ids::{KeyId, TenantId};
use crate::metrics::Encrypted;
use crate::search::{BODY_LIMIT, Query, Refused};
use crate::store::{Caller as StoreCaller, Store};

/// A search that was not answered: its problem, how long to wait when the
/// rate refused it, and whether it is already recorded or counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unanswered {
    pub(crate) problem: Problem,
    pub(crate) retry: Option<Duration>,
    /// True when its record or count is written (or could not be, as
    /// audit-failed); false when the caller records it.
    pub(crate) kept: bool,
}

impl Unanswered {
    fn unrecorded(problem: Problem) -> Unanswered {
        Unanswered {
            problem,
            retry: None,
            kept: false,
        }
    }
}

/// Runs the search `body` asks for, by `key` of `tenant` in `store`: a
/// place from the gate, the request read by its one rule, the scan, whose
/// records are kept before the answer is returned. With `answer_bytes`
/// (MCP's `mcp.response_bytes`), the answer's compact JSON text is held to
/// it: `hits` is cut to the hits that always fit, and the scan stops at
/// `bytes` before an entry that might not. `asked` is the purpose named
/// beside the request, without which a tenant that requires consent
/// searches nothing.
///
/// # Errors
///
/// [`Unanswered`]: the gate's refusals are recorded (the first of a key's
/// minute is left to the caller) or counted; a bad request is left to the
/// caller to record; a scan's failure is recorded by the Store.
pub(crate) async fn searched(
    app: &Arc<App>,
    key: KeyId,
    tenant: TenantId,
    store: Arc<Store>,
    body: &Value,
    answer_bytes: Option<usize>,
    asked: Asked,
) -> Result<Value, Unanswered> {
    let settings = app.search.settings;
    let slot = match app.search.gate.take(key, tenant, &settings, Instant::now()) {
        Ok(slot) => slot,
        Err(Refused::Limited { retry, first: true }) => {
            return Err(Unanswered {
                problem: Problem::SearchLimited,
                retry: Some(retry),
                kept: false,
            });
        }
        Err(Refused::Limited {
            retry,
            first: false,
        }) => {
            return Err(counted(store, key, Problem::SearchLimited, Some(retry)).await);
        }
        Err(Refused::Busy) => return Err(counted(store, key, Problem::SearchBusy, None).await),
    };
    if asked.required && asked.purpose.is_none() {
        return Err(Unanswered::unrecorded(Problem::PurposeRequired));
    }
    // A window that names no end ends at the catalog's clock: on a
    // database the database's, which every stored time is kept by, so a
    // vCon another server stored a moment ago is inside it whatever this
    // host's clock says.
    let now = {
        let store = Arc::clone(&store);
        blocking(move || store.catalog_time()).await
    }
    .map_err(|error| Unanswered::unrecorded(Problem::Store(error)))?;
    let query = Query::from_json(body, &settings, now)
        .map_err(|_| Unanswered::unrecorded(Problem::BadQuery))?;
    let mut query = held(query, answer_bytes);
    query.asked = asked;
    let who = StoreCaller { key };
    // Store records its own outcomes, before the answer is returned. The
    // place is held until the scan ends.
    blocking(move || {
        let found = store.search(&who, &query, &settings);
        drop(slot);
        found
    })
    .await
    .map(|found| {
        // A search reads content, and an encrypted vCon has none the
        // server can read: the answer counts them, and so do the metrics
        // and the log.
        if found.encrypted > 0 {
            app.tenants
                .metrics()
                .encrypted(Encrypted::SearchSkipped, u64::from(found.encrypted));
            tracing::info!(
                %tenant,
                encrypted = found.encrypted,
                "a search passed over encrypted vCons; the server cannot read them"
            );
        }
        found.to_json()
    })
    .map_err(|error| Unanswered {
        problem: Problem::Store(error),
        retry: None,
        kept: true,
    })
}

/// `query` held to an answer of at most `budget` bytes, when there is one:
/// as many hits as always fit, and the budget for the scan, which stops at
/// `bytes` when its unreadable vCons would pass it.
pub(super) fn held(mut query: Query, budget: Option<usize>) -> Query {
    if let Some(budget) = budget {
        query.answer_bytes = Some(budget);
        if let Some(fit) = crate::store::hits_within(budget) {
            query.hits = query.hits.min(fit);
        }
    }
    query
}

/// Counts a refusal in the tenant's log; audit-failed when it cannot be.
async fn counted(
    store: Arc<Store>,
    key: KeyId,
    problem: Problem,
    retry: Option<Duration>,
) -> Unanswered {
    let entry = refusal(key, Action::Search, problem);
    if blocking(move || store.count(&entry).is_ok()).await {
        Unanswered {
            problem,
            retry,
            kept: true,
        }
    } else {
        Unanswered {
            problem: Problem::AuditFailed,
            retry: None,
            kept: true,
        }
    }
}

/// Whether a request's media type is JSON.
pub(super) fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
}

/// Whole seconds to wait, at least one.
pub(super) fn retry_seconds(retry: Duration) -> u64 {
    let whole = retry.as_secs() + u64::from(retry.subsec_nanos() > 0);
    whole.max(1)
}

/// `POST /vcons/search`: a search of the key's tenant's vCon text. While
/// search is off, a request the pipeline admits answers `no-route` and
/// is not recorded, as a path no route serves. The key and its scope are
/// checked first, so a key that may not search is refused alike whether
/// search is on or off, and learns nothing of the route.
pub(super) async fn search(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::Search;
    let (admitted, body) = match admit_with_body(&app, &headers, body, Scope::Read, action).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    if !app.search.settings.enabled {
        return Problem::NoRoute.into_response();
    }
    let (key, tenant) = (admitted.caller.key, admitted.tenant);
    let asked = if !is_json(&headers) {
        Err(Problem::UnsupportedMediaType)
    } else if body.len() > BODY_LIMIT {
        Err(Problem::BadQuery)
    } else {
        serde_json::from_slice::<Value>(&body).map_err(|_| Problem::BadQuery)
    };
    let asked = asked.and_then(|body| Ok((body, purpose::asked(&admitted, &headers)?)));
    let outcome = match asked {
        // REST holds an answer by the search bounds alone.
        Ok((body, asked)) => {
            let store = admitted.store.clone();
            searched(&app, key, tenant, store, &body, None, asked).await
        }
        Err(problem) => Err(Unanswered::unrecorded(problem)),
    };
    match outcome {
        Ok(found) => json_answer(StatusCode::OK, &found),
        Err(unanswered) => {
            let problem = if unanswered.kept {
                unanswered.problem
            } else {
                let entry = refusal(key, Action::Search, unanswered.problem);
                app.refuse(Some(tenant), entry, unanswered.problem).await
            };
            let mut answer = purpose::refused(&admitted, problem).await;
            if let (Some(retry), Problem::SearchLimited) = (unanswered.retry, problem) {
                answer
                    .headers_mut()
                    .insert(RETRY_AFTER, retry_seconds(retry).into());
            }
            answer
        }
    }
}
