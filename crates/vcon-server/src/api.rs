// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The HTTP API, served over TLS only.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{MatchedPath, Request, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, ETAG, IF_MATCH, LOCATION,
    RETRY_AFTER, WWW_AUTHENTICATE,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use http_body_util::LengthLimitError;
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde::de::{Deserialize, DeserializeOwned, Deserializer, Error as _};

use crate::access::{self, AuthError, Caller, Plane, Scope, Scopes};
use crate::audit::{Action, Actor, AuditQuery, Entry};
use crate::ids::{KeyId, TenantId, VersionId};
use crate::limits::TenantLimits;
use crate::metrics::Encrypted;
use crate::query::BadQuery;
use crate::retention::Retention;
use crate::reveal::Part;
use crate::settings::{EncryptedVcons, Rule};
use crate::store::{Caller as StoreCaller, Created, ListQuery, Room, Store, StoreError};
use crate::tenants::{KeyInfo, KeyLife, Removal, TenantError, TenantInfo, Tenants};
use crate::{consent, holds, masked};
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;
use vcon::read::{Inspection, Rejection};

mod bodies;
mod consent_routes;
mod csp_report;
mod erase_routes;
mod inventory_route;
mod listen;
mod metrics_route;
mod person_route;
pub(crate) mod purpose;
mod renew_routes;
mod report_gate;
pub(crate) mod search_route;
mod session_routes;
mod tenant_plane;
pub use bodies::Bodies;
pub(crate) use bodies::Place;
pub use listen::{
    Accept, AfterFailure, ConnectionLimits, after_failure, serve, serve_observed, serve_within,
};
pub use report_gate::{Gate as ReportGate, ReportLimits};

/// The limits from configuration that the API applies to every request.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The most bytes a request body may hold, as received.
    pub body: usize,
    /// The most bytes gzip inflation may produce while a body is inspected.
    pub inflated: u64,
    /// How long a request body may take to arrive.
    pub body_timeout: Duration,
}

/// What the API serves from.
pub struct App {
    pub tenants: Arc<Tenants>,
    pub limits: Limits,
    /// The room for the bodies held at once (`limits.body_memory`), which
    /// the server's listeners share.
    pub bodies: Arc<Bodies>,
    /// The must_support extensions this server supports.
    pub supported: BTreeSet<String>,
    /// What the server requires of the signature of a signed vCon it is
    /// asked to store (`[signatures]`).
    pub signatures: crate::signature::Policy,
    /// The retention period of a tenant that sets none.
    pub retention_default: Retention,
    /// The MCP server's limits.
    pub mcp: crate::mcp::Limits,
    /// Which keys the listener this serves on admits.
    pub plane: Plane,
    /// How many reports of a content-security-policy violation the
    /// listener takes in a minute (`limits.csp_reports`).
    pub reports: ReportGate,
    /// The request rates of each key and each tenant (`[limits.rate]`).
    pub rates: crate::limits::Gate,
    /// The storage quota of each tenant (`[limits.quota]`).
    pub quotas: crate::limits::Quotas,
    /// The listener's public origin (`public_origin` or
    /// `operator.public_origin`), which a request by session must come
    /// from. With None the listener serves no session.
    pub origin: Option<crate::session::Origin>,
    /// Whether search is on, its bounds, and the rate and running searches
    /// the route and the MCP tool share.
    pub search: crate::search::Search,
    /// Whose turn it is to look for a person (`POST /legal/person-find`).
    pub persons: crate::person::Turns,
    /// What fetches the files of a vCon for a tenant whose `url_fetch` is
    /// `require` (`[url_fetch]`).
    pub fetcher: crate::fetch::Fetcher,
    /// The private keys the encrypted vCons of some tenants are opened
    /// with, so the vCon inside is checked (`[decryption]`).
    pub decryption: crate::decryption::Keys,
    /// The server's inventory, on a listener that serves operator keys of
    /// a server whose configuration says `fleet.inventory = true`; None
    /// elsewhere, where `GET /admin/inventory` is a path no route serves.
    #[cfg(feature = "fleet")]
    pub inventory: Option<Arc<crate::inventory::Inventory>>,
}

/// The routes, served from `app`.
pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/vcons", post(create).get(list))
        .route("/vcons/search", post(search_route::search))
        .route("/vcons/{uuid}", get(read).put(replace).delete(delete))
        .route(
            "/vcons/{uuid}/consent",
            get(consent_routes::read)
                .put(consent_routes::set)
                .delete(consent_routes::revoke),
        )
        .route("/vcons/{uuid}/renew", post(renew_routes::renew))
        .route("/vcons/{uuid}/erase-party", post(erase_routes::erase_party))
        .route("/health", get(health))
        .route("/metrics", get(metrics_route::metrics))
        .route("/admin/inventory", get(inventory_route::inventory))
        .route("/key", get(key_info))
        .route("/audit", get(audit_read))
        .route("/audit/checkpoints", get(tenant_checkpoints_read))
        .route("/audit/checkpoint-keys", get(tenant_checkpoint_keys_read))
        .route("/admin/audit", get(admin_audit_read))
        .route("/admin/audit/checkpoints", get(admin_checkpoints_read))
        .route(
            "/admin/audit/checkpoint-keys",
            get(admin_checkpoint_keys_read),
        )
        .route("/openapi.json", get(openapi))
        .route("/legal/person-find", post(person_route::find))
        .route("/legal/vcons/{uuid}", get(legal_read))
        .route("/legal/vcons/{uuid}/versions", get(legal_versions))
        .route("/legal/vcons/{uuid}/versions/{version}", get(legal_version))
        .route("/legal/vcons/{uuid}/restore", post(legal_restore))
        .route("/legal/vcons/{uuid}/hold", put(hold_on).delete(hold_off))
        .route("/admin/tenants", post(tenant_create).get(tenant_list))
        .route(
            "/admin/tenants/{id}",
            patch(tenant_retention).delete(tenant_remove),
        )
        .route("/admin/tenants/{id}/metadata", put(tenant_metadata))
        .route(
            "/admin/tenants/{id}/limits",
            put(tenant_limits_set).get(tenant_limits_read),
        )
        .route("/admin/tenants/{id}/keys", post(key_create).get(key_list))
        .route("/admin/keys/{id}", axum::routing::delete(key_revoke))
        .route(
            "/tenant/settings",
            get(tenant_plane::settings_read).put(tenant_plane::settings_set),
        )
        .route(
            "/tenant/keys",
            get(tenant_plane::key_list).post(tenant_plane::key_create),
        )
        .route(
            "/tenant/keys/{id}",
            axum::routing::delete(tenant_plane::key_revoke),
        )
        .route("/tenant/memberships", get(tenant_plane::member_list))
        .route("/tenant/usage", get(tenant_plane::usage_read))
        .route("/session", get(session_routes::session_read))
        .route("/session/logout", post(session_routes::session_end))
        .merge(crate::console::router_with(post(csp_report::receive)))
        .with_state(app.clone())
        .merge(crate::mcp::router(app))
        .fallback(no_route)
        // After every route is added: it is the answer of each route
        // whose method router has none of its own (the console's has).
        .method_not_allowed_fallback(method_not_allowed)
        .layer(axum::middleware::from_fn(log_request))
}

/// The answer to a path no route serves. No key is read and nothing is
/// recorded.
pub(crate) async fn no_route() -> Problem {
    Problem::NoRoute
}

/// The path's parameters, as axum's `Path` reads them. A parameter that
/// is not UTF-8 once its escapes are decoded names no uuid, version or id,
/// so the request is refused `no-route`, as a path no route serves, before
/// any key is read; axum's own refusal is plain text.
#[derive(Debug)]
pub(crate) struct UriPath<T>(pub(crate) T);

impl<T, S> axum::extract::FromRequestParts<S> for UriPath<T>
where
    T: serde::de::DeserializeOwned + Send,
    S: Send + Sync,
{
    type Rejection = Problem;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Problem> {
        axum::extract::Path::<T>::from_request_parts(parts, state)
            .await
            .map(|axum::extract::Path(value)| UriPath(value))
            .map_err(|_| Problem::NoRoute)
    }
}

/// The answer to a method a route does not take; the router adds the
/// `Allow` header of the methods it takes. No key is read and nothing is
/// recorded.
pub(crate) async fn method_not_allowed() -> Problem {
    Problem::MethodNotAllowed
}

/// Logs each request once it is answered: a request id, the method, the
/// route template, never the path, which holds ids, the status and how
/// long it took. Bodies, tokens, uuids and tenant ids are in the audit
/// only.
async fn log_request(matched: Option<MatchedPath>, request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let route = matched
        .as_ref()
        .map_or("unmatched", MatchedPath::as_str)
        .to_owned();
    let answer = next.run(request).await;
    // In the unit tests every answer must be one the description lists, so
    // a route or status added without its description fails the test
    // that produced it. A method a path does not take (405) and a path no
    // route matches are the router's, not a route's.
    #[cfg(test)]
    if route != "unmatched" && answer.status() != StatusCode::METHOD_NOT_ALLOWED {
        let status = answer.status().as_u16();
        assert!(
            description::lists(method.as_str(), &route, status),
            "openapi.json does not list {status} for {method} {route}"
        );
    }
    let mut id = crate::crypto::random_bytes::<8>();
    crate::perf_inputs::fix_if_built(crate::perf_inputs::Stream::Request, &mut id);
    tracing::info!(
        request_id = %u64::from_be_bytes(id),
        %method,
        %route,
        status = answer.status().as_u16(),
        duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "request"
    );
    answer
}

/// The OpenAPI description of every route, as `GET /openapi.json` serves
/// it and the website publishes it.
pub const OPENAPI: &str = include_str!("../openapi.json");

/// `GET /openapi.json`: the description, to any valid key, recorded as
/// openapi in the key's tenant log or the admin log.
async fn openapi(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let caller = match authenticated(&app, &headers).await {
        Ok(caller) => caller,
        Err(refused) => return refused.into_response(),
    };
    let tenants = app.tenants.clone();
    let recorded = blocking(move || {
        let entry = |status| Entry {
            actor: Actor::Key(caller.key),
            action: Action::Openapi,
            target: None,
            version: None,
            status,
        };
        let logged = |done: bool, answer| {
            if done {
                answer
            } else {
                Err(Problem::AuditFailed)
            }
        };
        match caller.tenant.map(|t| tenants.store(t)) {
            Some(Ok(store)) => logged(store.log(&entry(200)).is_ok(), Ok(())),
            // A tenant being removed, or whose log cannot be opened, answers
            // 503 here too, recorded in the admin log.
            Some(Err(error)) => {
                let refused = unopened(error);
                logged(
                    tenants
                        .record_alone(&entry(refused.status().as_u16()))
                        .is_ok(),
                    Err(refused),
                )
            }
            None => logged(tenants.record_alone(&entry(200)).is_ok(), Ok(())),
        }
    })
    .await;
    match recorded {
        Ok(()) => (
            StatusCode::OK,
            [(CONTENT_TYPE, "application/json")],
            OPENAPI,
        )
            .into_response(),
        Err(refused) => refused.into_response(),
    }
}

/// `POST /vcons`: stores a new vCon, or answers 200 when the same bytes
/// are already current.
async fn create(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Response {
    let action = Action::Create;
    let (admitted, body) = match admit_with_body(&app, &headers, body, Scope::Write, action).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let (found, signer) = match inspect(&app, &admitted, &body, &headers, action).await {
        Ok(inspected) => inspected,
        Err(refused) => return refused.into_response(),
    };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    let quota = app.quotas.of(&admitted.limits);
    // Store records its own outcomes; the inspection comes back for the
    // answer.
    let create = move || {
        let made = store.create_signed(&StoreCaller { key }, &found, signer.as_ref(), &body, quota);
        (made, found, signer)
    };
    let (made, found, signer) = blocking(create).await;
    let answer = match made {
        Ok(Created::New(version)) => {
            stored_unchecked(&app, admitted.tenant, admitted.limits, &found);
            stored_signed(admitted.tenant, signer.as_ref());
            warned(
                StatusCode::CREATED,
                [
                    (LOCATION, format!("/vcons/{}", found.uuid)),
                    (ETAG, entity_tag(version)),
                ],
                &found,
            )
        }
        Ok(Created::Same(version)) => warned(StatusCode::OK, [(ETAG, entity_tag(version))], &found),
        Err(error) => return failed(error).into_response(),
    };
    naming_signature(answer, signer.as_ref())
}

/// The header of the answer to a store of a signed vCon that names the
/// signature's algorithm and what the check of it found.
const VCON_SIGNATURE: HeaderName = HeaderName::from_static("vcon-signature");

/// The algorithm `signer` claims, by its JOSE name, or `other` for one this
/// server does not check: the vCon's own text is not repeated.
pub(crate) fn claimed_algorithm(signer: &crate::audit::chain::Signer) -> &'static str {
    crate::signature::Algorithm::named(&signer.alg).map_or("other", |alg| alg.name())
}

/// `answer` with [`VCON_SIGNATURE`] when the vCon stored is signed: an item
/// of RFC 9651, the algorithm as a token, with the parameter `check` when
/// signatures are checked.
fn naming_signature(
    mut answer: Response,
    signer: Option<&crate::audit::chain::Signer>,
) -> Response {
    if let Some(signer) = signer {
        let alg = claimed_algorithm(signer);
        let value = match signer.check {
            None => alg.to_owned(),
            Some(check) => format!("{alg};check={}", check.as_str()),
        };
        let value = HeaderValue::from_str(&value).expect("tokens are ASCII");
        answer.headers_mut().insert(VCON_SIGNATURE, value);
    }
    answer
}

/// Writes to the log that a signed vCon of `tenant` was stored, with the
/// algorithm of its signature and what the check of it found. The line
/// names neither the uuid nor the `kid`: the audit record holds both.
pub(crate) fn stored_signed(tenant: TenantId, signer: Option<&crate::audit::chain::Signer>) {
    let Some(signer) = signer else { return };
    tracing::info!(
        %tenant,
        alg = claimed_algorithm(signer),
        check = signer.check.map_or("none", crate::audit::chain::Check::as_str),
        "stored a signed vCon"
    );
}

/// The warnings of a vCon that was stored, as an answer's body and the
/// MCP tools' results write them: for each, the rule or the advice of its
/// draft (`vcon::rules::stated`), the draft, a JSON Pointer to the first
/// place in the vCon, and what the draft asks. Nothing in it is the vCon's
/// own text.
pub(crate) fn warnings_json(found: &Inspection) -> serde_json::Value {
    found
        .warnings
        .iter()
        .map(|warning| {
            serde_json::json!({
                "rule": warning.rule,
                "draft": warning.version.draft(),
                "pointer": warning.at.to_string(),
                "detail": vcon::rules::stated(warning.version, warning.rule).unwrap_or_default(),
            })
        })
        .collect::<Vec<_>>()
        .into()
}

/// The answer to a store: `status` and `headers`, with no body when the
/// vCon has no warnings, and a JSON body of them when it has.
fn warned<H: axum::response::IntoResponseParts>(
    status: StatusCode,
    headers: H,
    found: &Inspection,
) -> Response {
    if found.warnings.is_empty() {
        return (status, headers, ()).into_response();
    }
    (
        status,
        headers,
        [(CONTENT_TYPE, "application/json")],
        serde_json::json!({ "warnings": warnings_json(found) }).to_string(),
    )
        .into_response()
}

/// What Format makes of `body`, sent as `content_type`, within the
/// configured inflation limit and supported extensions, and for a signed
/// vCon the signer it claims, as the signature policy reads it (`found`
/// is [`vcon::Form::Signed`], and the policy refuses it when it requires
/// a signature no trusted key made). An unsigned vCon is refused when the
/// policy says so; an encrypted one is judged by [`check_stored`]. The HTTP
/// routes and the MCP tools read every vCon through this, in a turn of
/// `tenant`. Records nothing.
pub(crate) async fn read_vcon(
    app: &Arc<App>,
    tenant: Option<TenantId>,
    body: Bytes,
    content_type: Option<String>,
    allow: vcon::rules::Allow,
) -> Result<(Inspection, Option<crate::audit::chain::Signer>), Problem> {
    let worker = app.clone();
    let turn = app.bodies.turn(tenant).await;
    blocking(move || {
        let _turn = turn;
        let limits = vcon::read::Limits::new(worker.limits.inflated);
        let found = vcon::read::inspect_allowing(
            &body,
            content_type.as_deref(),
            &limits,
            &worker.supported,
            allow,
        )
        .map_err(|r| rejected(&r))?;
        let signer = match found.form {
            vcon::Form::Signed => worker
                .signatures
                .assess(&body, found.gzip, worker.limits.inflated)
                .map_err(|why| Problem::Invalid(Invalid::BadSignature(why)))?,
            vcon::Form::Unsigned if worker.signatures.refuse_unsigned => {
                return Err(Problem::Invalid(Invalid::Unsigned));
            }
            _ => None,
        };
        Ok((found, signer))
    })
    .await
}

/// Refuses `body`, a vCon Format took, by the settings of the tenant that
/// say what is stored, which `limits`, the tenant's row of the table a
/// request has read already, carries:
///
/// - the vCon is encrypted and `encrypted_vcons` is `refuse`, or is `auto`
///   (as it is while unset) while a check in force would have to read the
///   vCon ([`Unchecked`]);
/// - `analysis_sources` is `require` and an `analysis` entry has no source:
///   no `dialog` naming dialogs of the vCon, or no `vendor`;
/// - `voice_metadata` is `require` and an audio `recording` dialog has no
///   `voice_signal` with a `codec` and a `sampling_rate_hz`;
/// - `url_fetch` is `require` and a file the vCon refers to by `url` cannot
///   be fetched as `[url_fetch]` allows ([`crate::fetch`]), or breaks a
///   rule only the file can judge (`vcon::external`): its hash, its media
///   type, the channels of a recording.
///
/// Answers the warnings the fetched files give, for the answer to add to
/// the vCon's own.
///
/// A signed vCon is judged by the vCon it signs. An encrypted one is opened
/// when the operator gave `tenant` a key (`[decryption]`) and
/// `encrypted_vcons` is not `refuse`: the vCon inside must open
/// ([`Invalid::Undecryptable`]), be signed, carry the same `uuid`, keep
/// every rule of its version and pass the signature policy and the checks
/// above, and its warnings are answered; the plaintext is zeroed once
/// checked. Without a key it cannot be read: a tenant that requires a check
/// of what it stores has it refused, unless the tenant has set
/// `encrypted_vcons` to `accept`. Then, and for a tenant that requires no
/// such check, it is stored unchecked, which [`stored_unchecked`] counts
/// and logs once it is stored.
/// While the checks are off nothing is read or allocated: the body is not
/// looked at. Records nothing in the audit log: the caller does. A refused
/// encrypted vCon is counted in the metrics here. `message` is the place of
/// the MCP message that `body` came in; an HTTP body and one file always
/// have room together.
pub(crate) async fn check_stored(
    app: &Arc<App>,
    tenant: TenantId,
    limits: TenantLimits,
    body: Bytes,
    found: &Inspection,
    message: Option<&Arc<Place>>,
) -> Result<Vec<vcon::rules::Violation>, Problem> {
    let readable = Readable::of(&limits);
    if found.form == vcon::Form::Encrypted
        && limits.encrypted_vcons != EncryptedVcons::Refuse
        && let Some(key) = app.decryption.of(tenant)
    {
        let (worker, uuid) = (app.clone(), found.uuid);
        let turn = app.bodies.turn(Some(tenant)).await;
        let (mut warnings, references) = blocking(move || {
            let _turn = turn;
            let limits = vcon::read::Limits::new(worker.limits.inflated);
            let opened = vcon::decrypt::open(
                &body,
                uuid,
                &*key,
                &[&vcon::write::A256CbcHs512::new()],
                &limits,
                &worker.supported,
                readable.allow,
            )
            .map_err(undecrypted)?;
            worker
                .signatures
                .assess(&opened.signed, false, worker.limits.inflated)
                .map_err(|why| Problem::Invalid(Invalid::BadSignature(why)))?;
            let references = readable.check(&opened.signed, &limits, opened.inspection.version)?;
            Ok::<_, Problem>((opened.inspection.warnings, references))
        })
        .await?;
        warnings.extend(fetched(app, tenant, references, message).await?);
        return Ok(warnings);
    }
    if found.form == vcon::Form::Encrypted {
        let unchecked = Unchecked::of(app, &limits);
        if limits.encrypted_vcons.stores(unchecked.any()) {
            return Ok(Vec::new());
        }
        app.tenants.metrics().encrypted(Encrypted::Refused, 1);
        // An explicit refusal names no check: it holds whatever is in force.
        let why = if limits.encrypted_vcons == EncryptedVcons::Refuse {
            Unchecked::default()
        } else {
            unchecked
        };
        return Err(Problem::Invalid(Invalid::EncryptedRefused(why)));
    }
    if !readable.any() {
        return Ok(Vec::new());
    }
    let inflated = app.limits.inflated;
    let version = found.version;
    let turn = app.bodies.turn(Some(tenant)).await;
    let references = blocking(move || {
        let _turn = turn;
        readable.check(&body, &vcon::read::Limits::new(inflated), version)
    })
    .await?;
    fetched(app, tenant, references, message).await
}

/// The tenant's checks of a store that read the vCon, and the rules it
/// relaxes.
#[derive(Debug, Clone, Copy)]
struct Readable {
    sources: bool,
    voice: bool,
    fetch: bool,
    allow: vcon::rules::Allow,
}

impl Readable {
    fn of(limits: &TenantLimits) -> Readable {
        Readable {
            sources: limits.analysis_sources == Rule::Require,
            voice: limits.voice_metadata == Rule::Require,
            fetch: limits.url_fetch == Rule::Require,
            allow: limits.allow,
        }
    }

    fn any(self) -> bool {
        self.sources || self.voice || self.fetch
    }

    /// Refuses `body`, a vCon of `version` in the unsigned or the signed
    /// form, by the checks on, and answers the files it refers to when
    /// `url_fetch` is on, for [`fetched`].
    fn check(
        self,
        body: &[u8],
        limits: &vcon::read::Limits,
        version: vcon::rules::Version,
    ) -> Result<Vec<vcon::external::Reference>, Problem> {
        if self.sources
            && vcon::read::sourcing(body, limits).map_err(|r| rejected(&r))?
                == vcon::read::Sourcing::Unsourced
        {
            return Err(Problem::Invalid(Invalid::UnsourcedAnalysis));
        }
        if self.voice
            && vcon::read::voice(body, limits).map_err(|r| rejected(&r))?
                == vcon::read::Voice::Unspecified
        {
            return Err(Problem::Invalid(Invalid::UnspecifiedVoice));
        }
        if !self.fetch {
            return Ok(Vec::new());
        }
        Ok(vcon::read::references(body, limits, version)
            .map_err(|r| rejected(&r))?
            .unwrap_or_default())
    }
}

/// Fetches each file of `references` and holds it to the rules only the
/// file can judge, in order; answers the warnings they give. A file takes
/// room as the body of a request of `tenant` does, beside `message`. One that
/// can have none beside it is refused as too large: to wait would not help.
async fn fetched(
    app: &Arc<App>,
    tenant: TenantId,
    references: Vec<vcon::external::Reference>,
    message: Option<&Arc<Place>>,
) -> Result<Vec<vcon::rules::Violation>, Problem> {
    let unfetched = |at, why| Problem::Invalid(Invalid::Unfetched(Unfetched { at, why }));
    if let Some(over) = references.get(app.fetcher.max_files()) {
        return Err(unfetched(over.at(), crate::fetch::Failure::TooManyFiles));
    }
    let mut warnings = Vec::new();
    for reference in references {
        let place = app.bodies.file(tenant, message);
        let never = AtomicBool::new(false);
        let room = |more| {
            let taken = place.take(more).is_ok();
            never.store(!taken && !place.can_ever_take(more), Ordering::Relaxed);
            taken
        };
        let file = app
            .fetcher
            .fetch_within(reference.url(), room)
            .await
            .map_err(|why| match why {
                crate::fetch::Failure::NoRoom if never.load(Ordering::Relaxed) => {
                    Problem::PastTheRoom
                }
                crate::fetch::Failure::NoRoom => Problem::NoRoom,
                why => unfetched(reference.at(), why),
            })?;
        // Hashing a file of up to url_fetch.max_bytes is CPU work.
        let checked = blocking(move || {
            let checked = reference.check(&file.bytes, file.content_type.as_deref());
            drop(file);
            drop(place);
            checked
        })
        .await;
        match checked {
            Ok(more) => warnings.extend(more),
            Err(broken) => {
                return Err(Problem::Invalid(Invalid::broken(
                    broken.kind,
                    broken.rule,
                    broken.version,
                    broken.at,
                )));
            }
        }
    }
    Ok(warnings)
}

/// A file a vCon refers to that was not fetched: where its `url` is, and
/// why. Nothing in it is the vCon's own text: the URL is not repeated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unfetched {
    at: vcon::rules::Location,
    why: crate::fetch::Failure,
}

/// The checks in force for a store that have to read the vCon, and so
/// cannot run on an encrypted one: the tenant's settings `analysis_sources`
/// and `voice_metadata` at `require`, and the server's
/// `signatures.require`. A tenant or an operator that turned one on asked
/// for a guarantee about every vCon stored, which an encrypted vCon stored
/// unread would break.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Unchecked {
    analysis_sources: bool,
    voice_metadata: bool,
    url_fetch: bool,
    signatures: bool,
}

impl Unchecked {
    /// The checks in force for a store by the tenant whose row is `limits`.
    fn of(app: &App, limits: &TenantLimits) -> Unchecked {
        Unchecked {
            analysis_sources: limits.analysis_sources == Rule::Require,
            voice_metadata: limits.voice_metadata == Rule::Require,
            url_fetch: limits.url_fetch == Rule::Require,
            signatures: app.signatures.require,
        }
    }

    /// Whether any such check is in force.
    fn any(self) -> bool {
        self.analysis_sources || self.voice_metadata || self.url_fetch || self.signatures
    }

    /// The name of each, as its setting is written.
    fn names(self) -> Vec<&'static str> {
        [
            (self.analysis_sources, "analysis_sources"),
            (self.voice_metadata, "voice_metadata"),
            (self.url_fetch, "url_fetch"),
            (self.signatures, "signatures.require"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }
}

/// What the server logs each time it stores an encrypted vCon.
pub(crate) const STORED_UNCHECKED: &str = "stored an encrypted vCon as received; the server cannot read it, so its lawful basis and any consent recorded inside it were NOT checked, and neither were analysis_sources, voice_metadata, critical or its signature; the sender answers for them, and whoever decrypts the vCon must check them";

/// Notes that `found`, a vCon of `tenant` just stored, is encrypted, and
/// does nothing for another form. The server holds no key of a producer,
/// so it stored the vCon without any check of its content: not `critical`,
/// not a signature, no lawful basis or consent the vCon may carry, and
/// none of the checks in force that `limits` and the server's signature
/// policy name, which the tenant overrode with `encrypted_vcons` at
/// `accept` ([`check_stored`]). That is counted in the metrics and written
/// to the log with the names of those checks, so that it never passes
/// silently. The line names the tenant and no uuid, which the catalogs
/// seal: the audit record of the store holds it.
pub(crate) fn stored_unchecked(
    app: &App,
    tenant: TenantId,
    limits: TenantLimits,
    found: &Inspection,
) {
    // With the tenant's key, check_stored opened and checked it.
    if found.form != vcon::Form::Encrypted || app.decryption.of(tenant).is_some() {
        return;
    }
    app.tenants
        .metrics()
        .encrypted(Encrypted::StoredUnchecked, 1);
    tracing::info!(
        %tenant,
        encrypted_vcons = limits.encrypted_vcons.as_str(),
        unchecked = %Unchecked::of(app, &limits).names().join(","),
        "{STORED_UNCHECKED}"
    );
}

/// Reads an admitted body as a vCon: its media type must be one a vCon is
/// sent as (415), and Format must take it (422, or 413 when it inflates
/// too far), and a tenant that requires the source of each insight or the
/// signal of each audio recording must have them (422). A refusal here is
/// recorded here, since Store never sees it.
async fn inspect(
    app: &Arc<App>,
    admitted: &Admitted,
    body: &Bytes,
    headers: &HeaderMap,
    action: Action,
) -> Result<(Inspection, Option<crate::audit::chain::Signer>), Problem> {
    let content_type = headers
        .get(CONTENT_TYPE)
        .map(|v| v.to_str().unwrap_or("\u{0}").to_owned());
    let found = if content_type.as_deref().is_none_or(is_vcon_media_type) {
        read_vcon(
            app,
            Some(admitted.tenant),
            body.clone(),
            content_type,
            admitted.limits.allow,
        )
        .await
    } else {
        Err(Problem::UnsupportedMediaType)
    };
    let found = match found {
        Ok((mut found, signer)) => check_stored(
            app,
            admitted.tenant,
            admitted.limits,
            body.clone(),
            &found,
            None,
        )
        .await
        .map(|warnings| {
            found.warnings.extend(warnings);
            (found, signer)
        }),
        Err(refused) => Err(refused),
    };
    match found {
        Ok(found) => Ok(found),
        Err(refused) => {
            let entry = refusal(admitted.caller.key, action, refused);
            Err(app.refuse(Some(admitted.tenant), entry, refused).await)
        }
    }
}

/// `GET /vcons`: a page of the tenant's live vCons, newest stored first,
/// as JSON, with the cursor of the next page.
async fn list(State(app): State<Arc<App>>, uri: Uri, headers: HeaderMap, body: Body) -> Response {
    let admitted = match admit(&app, &headers, body, Scope::Read, Action::List).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let read = ListQuery::from_query(uri.query())
        .map_err(|_| Problem::BadQuery)
        .and_then(|query| Ok((query, purpose::asked(&admitted, &headers)?)));
    let (query, asked) = match read {
        Ok(read) => read,
        Err(refused) => {
            let entry = refusal(admitted.caller.key, Action::List, refused);
            let refused = app.refuse(Some(admitted.tenant), entry, refused).await;
            return purpose::refused(&admitted, refused).await;
        }
    };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    // Store records its own outcomes.
    match blocking(move || store.list_for(&StoreCaller { key }, &query, &asked)).await {
        // The page's JSON text, written with no JSON tree (Listing::to_body).
        Ok(listing) => (
            StatusCode::OK,
            [(CONTENT_TYPE, "application/json")],
            listing.to_body(),
        )
            .into_response(),
        Err(error) => failed(error).into_response(),
    }
}

/// The media type of an audit page: JSON lines, one record a line.
const JSON_LINES: &str = "application/jsonl";

/// `GET /audit`: a page of the key's tenant's log, the lines `audit export`
/// writes for the same records.
async fn audit_read(
    State(app): State<Arc<App>>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let admitted = match admit(&app, &headers, body, Scope::Audit, Action::AuditRead).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let Ok(query) = AuditQuery::from_query(uri.query()) else {
        let refused = Problem::BadQuery;
        let entry = refusal(admitted.caller.key, Action::AuditRead, refused);
        return app
            .refuse(Some(admitted.tenant), entry, refused)
            .await
            .into_response();
    };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    // Store records its own outcomes.
    match blocking(move || store.audit_page(&StoreCaller { key }, &query)).await {
        Ok(lines) => (StatusCode::OK, [(CONTENT_TYPE, JSON_LINES)], lines).into_response(),
        Err(error) => failed(error).into_response(),
    }
}

/// `GET /admin/audit`: a page of the admin log, the lines
/// `audit export --admin` writes for the same records.
async fn admin_audit_read(
    State(app): State<Arc<App>>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::AuditRead;
    let read = async {
        let (key, _) = admin_admit(&app, &headers, body, action).await?;
        let Ok(query) = AuditQuery::from_query(uri.query()) else {
            let refused = Problem::BadQuery;
            return Err(app
                .refuse(None, refusal(key, action, refused), refused)
                .await);
        };
        let tenants = app.tenants.clone();
        // Tenants records its own outcomes.
        blocking(move || tenants.audit_page(Actor::Key(key), &query))
            .await
            .map_err(Problem::Tenant)
    };
    match read.await {
        Ok(lines) => (StatusCode::OK, [(CONTENT_TYPE, JSON_LINES)], lines).into_response(),
        Err(refused) => refused.into_response(),
    }
}

/// `after` of a checkpoint route's query, the only parameter the
/// checkpoint routes take (the key routes take none): the records a
/// served checkpoint covers more than; 0 when not named. At most
/// i64::MAX, the largest count a catalog holds, as GET /audit's `after`.
fn checkpoints_after(served: Served, text: Option<&str>) -> Result<u64, BadQuery> {
    let names: &[&str] = match served {
        Served::Checkpoints => &["after"],
        Served::Keys => &[],
    };
    let read = crate::query::pairs(text, names)?;
    let after = read
        .get("after")
        .map(|n| n.parse::<u64>().map_err(|_| BadQuery))
        .transpose()?
        .unwrap_or(0);
    if i64::try_from(after).is_err() {
        return Err(BadQuery);
    }
    Ok(after)
}

/// The checkpoint routes' answer: one JSON line each.
fn checkpoint_page(lines: String) -> Response {
    (StatusCode::OK, [(CONTENT_TYPE, JSON_LINES)], lines).into_response()
}

/// What a checkpoint route of a log serves: its checkpoints, each with
/// the server checkpoint that covers it, or its signing keys.
#[derive(Clone, Copy)]
enum Served {
    Checkpoints,
    Keys,
}

/// The lines of `served` from a log's `stored` checkpoints and `keys`.
fn served_lines(
    served: Served,
    log: crate::audit::chain::Log,
    stored: &[crate::audit::tree::Stored],
    keys: &[crate::audit::tree::PublicKey],
    servers: &[crate::audit::server::StoredServer],
) -> String {
    match served {
        Served::Checkpoints => stored
            .iter()
            .map(|c| crate::audit::server::checkpoint_line(log, c, servers))
            .collect(),
        Served::Keys => keys.iter().map(crate::audit::server::key_line).collect(),
    }
}

/// `GET /audit/checkpoints` and `GET /audit/checkpoint-keys`: the
/// tenant's log's checkpoints after `after`, or its signing keys. A read
/// of hashes and public keys, not recorded: an auditor that polls them
/// would otherwise make each idle log's next checkpoint.
async fn tenant_checkpoints(
    app: Arc<App>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
    served: Served,
) -> Response {
    let admitted = match admit(&app, &headers, body, Scope::Audit, Action::AuditRead).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let Ok(after) = checkpoints_after(served, uri.query()) else {
        let refused = Problem::BadQuery;
        let entry = refusal(admitted.caller.key, Action::AuditRead, refused);
        return app
            .refuse(Some(admitted.tenant), entry, refused)
            .await
            .into_response();
    };
    let (store, tenants, tenant) = (admitted.store.clone(), app.tenants.clone(), admitted.tenant);
    let read = blocking(move || {
        let (stored, keys) = store.checkpoints(after).map_err(failed)?;
        let servers = match served {
            Served::Checkpoints => tenants.server_checkpoints().map_err(Problem::Tenant)?,
            Served::Keys => Vec::new(),
        };
        let log = crate::audit::chain::Log::Tenant(tenant);
        Ok::<_, Problem>(served_lines(served, log, &stored, &keys, &servers))
    })
    .await;
    match read {
        Ok(lines) => checkpoint_page(lines),
        Err(refused) => refused.into_response(),
    }
}

async fn tenant_checkpoints_read(
    State(app): State<Arc<App>>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    tenant_checkpoints(app, uri, headers, body, Served::Checkpoints).await
}

async fn tenant_checkpoint_keys_read(
    State(app): State<Arc<App>>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    tenant_checkpoints(app, uri, headers, body, Served::Keys).await
}

/// `GET /admin/audit/checkpoints` and `GET /admin/audit/checkpoint-keys`:
/// the admin log's, as the tenant routes serve a tenant's.
async fn admin_checkpoints(
    app: Arc<App>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
    served: Served,
) -> Response {
    let action = Action::AuditRead;
    let read = async {
        let (key, _) = admin_admit(&app, &headers, body, action).await?;
        let Ok(after) = checkpoints_after(served, uri.query()) else {
            let refused = Problem::BadQuery;
            return Err(app
                .refuse(None, refusal(key, action, refused), refused)
                .await);
        };
        let tenants = app.tenants.clone();
        blocking(move || {
            let (stored, keys) = tenants.admin_checkpoints(after)?;
            let servers = match served {
                Served::Checkpoints => tenants.server_checkpoints()?,
                Served::Keys => Vec::new(),
            };
            let log = crate::audit::chain::Log::Admin;
            Ok(served_lines(served, log, &stored, &keys, &servers))
        })
        .await
        .map_err(Problem::Tenant)
    };
    match read.await {
        Ok(lines) => checkpoint_page(lines),
        Err(refused) => refused.into_response(),
    }
}

async fn admin_checkpoints_read(
    State(app): State<Arc<App>>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    admin_checkpoints(app, uri, headers, body, Served::Checkpoints).await
}

async fn admin_checkpoint_keys_read(
    State(app): State<Arc<App>>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    admin_checkpoints(app, uri, headers, body, Served::Keys).await
}

/// What a tenant or legal read asks for by its query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// The vCon as stored.
    Plain,
    /// The vCon as stored, recorded as a reveal of the part.
    Reveal(Part),
    /// The vCon's masked view (src/masked.rs).
    Masked,
}

/// The actions a read route records: its plain read, its masked view and
/// its reveal of a part.
#[derive(Clone, Copy)]
struct Actions {
    read: Action,
    masked: Action,
    reveal: fn(Part) -> Action,
}

/// The actions of `GET /vcons/{uuid}`.
const TENANT_READ: Actions = Actions {
    read: Action::Read,
    masked: Action::ReadMasked,
    reveal: Action::Reveal,
};

/// The actions of the two legal reads.
const LEGAL_READ: Actions = Actions {
    read: Action::LegalRead,
    masked: Action::LegalReadMasked,
    reveal: Action::LegalReveal,
};

/// What a read's query asks for, and the action of `actions` it is
/// recorded under. A query that asks for both the view and a reveal, or
/// for either wrongly, is refused, recorded as the plain read.
fn asked(uri: &Uri, actions: Actions) -> (Result<Asked, BadQuery>, Action) {
    let asked = match (
        masked::from_query(uri.query()),
        Part::from_query(uri.query()),
    ) {
        (Ok(true), Ok(None)) => Ok(Asked::Masked),
        (Ok(false), Ok(Some(part))) => Ok(Asked::Reveal(part)),
        (Ok(false), Ok(None)) => Ok(Asked::Plain),
        _ => Err(BadQuery),
    };
    let action = match asked {
        Ok(Asked::Masked) => actions.masked,
        Ok(Asked::Reveal(part)) => (actions.reveal)(part),
        Ok(Asked::Plain) | Err(BadQuery) => actions.read,
    };
    (asked, action)
}

/// A stored body as its JSON text's bytes: inflated within `limit` when it
/// was stored gzipped.
///
/// # Errors
///
/// [`Problem::TooLarge`] when it inflates past `limit`, and damaged when it
/// does not inflate.
pub(crate) fn inflated(
    stored: &crate::store::Stored,
    limit: u64,
) -> Result<Cow<'_, [u8]>, Problem> {
    use std::io::Read;
    if !stored.gzip {
        return Ok(Cow::Borrowed(&stored.body));
    }
    let mut inflated = Vec::new();
    flate2::read::MultiGzDecoder::new(stored.body.as_slice())
        .take(limit.saturating_add(1))
        .read_to_end(&mut inflated)
        .map_err(|_| Problem::Store(StoreError::Damaged))?;
    if inflated.len() as u64 > limit {
        return Err(Problem::TooLarge);
    }
    Ok(Cow::Owned(inflated))
}

/// The answer of the masked view of `stored`, a vCon of `tenant`: its
/// summary as JSON, with the version's tag, as the plain read gives it, and
/// with `state` as `Vcon-State` when the read is a legal one. An encrypted
/// vCon's summary is its form alone, which is counted in the metrics and
/// logged. The vCon is inflated and read off the async workers, and counted
/// in `place` until its summary takes its place there. The read is recorded
/// by then, so the caller records a refusal from here beside it.
async fn masked_answer(
    app: &Arc<App>,
    tenant: TenantId,
    stored: crate::store::Stored,
    place: bodies::Place,
    state: Option<&'static str>,
) -> Result<Response, Problem> {
    if stored.form == vcon::Form::Encrypted {
        app.tenants
            .metrics()
            .encrypted(Encrypted::MaskedViewUnread, 1);
        tracing::info!(
            %tenant,
            "a masked view of an encrypted vCon shows its form only; the server cannot read it"
        );
    }
    let (version, limit) = (stored.version, app.limits.inflated);
    let turn = app.bodies.turn(Some(tenant)).await;
    let json = blocking(move || {
        let _turn = turn;
        let summary = masked::summary(&masked::text_in(&inflated(&stored, limit)?));
        drop(stored);
        // A summary is text, numbers and lists of text, which always write.
        let json = serde_json::to_vec(&summary).expect("a summary writes as JSON");
        place.hold(json.len()).map_err(|_| Problem::NoRoom)?;
        Ok::<_, Problem>(Arc::new(place).keep(json))
    })
    .await?;
    let mut answer = (
        StatusCode::OK,
        [
            (CONTENT_TYPE, "application/json".to_owned()),
            (ETAG, entity_tag(version)),
        ],
        json,
    )
        .into_response();
    if let Some(state) = state {
        answer
            .headers_mut()
            .insert(VCON_STATE, HeaderValue::from_static(state));
    }
    Ok(answer)
}

/// `GET /vcons/{uuid}`: the current version, as stored. With
/// `?reveal=<part>` the answer is the same and the read is recorded as a
/// reveal of that part. With `?view=masked` the answer is the vCon's
/// masked view, recorded as `read_masked`.
async fn read(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (marker, action) = asked(&uri, TENANT_READ);
    let admitted = match admit(&app, &headers, body, Scope::Read, action).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    // The purpose the request names, if it names a good one: every refusal
    // of the read from here on states it, as the read itself does.
    let named = purpose::named(&headers);
    let stated = named.as_ref().ok().copied().flatten().map(str::to_owned);
    let refuse = async |refused| {
        let entry = refusal(admitted.caller.key, action, refused);
        app.refuse_for(Some(admitted.tenant), entry, stated.clone(), refused)
            .await
            .into_response()
    };
    let Some(uuid) = vcon::parse_uuid(&uuid) else {
        return refuse(Problem::BadPathUuid).await;
    };
    let Ok(asked) = marker else {
        return refuse(Problem::BadQuery).await;
    };
    let purpose = match named {
        Ok(purpose) => purpose,
        Err(refused) => return refuse(refused).await,
    };
    let view = if asked == Asked::Masked {
        consent::View::Masked
    } else {
        consent::View::Full
    };
    if let Err(refused) = purpose::guard(&admitted, uuid, purpose, view).await {
        return refuse(refused).await;
    }
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    let told = stated.clone();
    let read = app
        .read_stored(admitted.tenant, None, move |room: Room<'_>| {
            store.read_as(&StoreCaller { key }, uuid, action, told.as_deref(), room)
        })
        .await;
    match read {
        Ok((stored, place)) if asked == Asked::Masked => {
            match masked_answer(&app, admitted.tenant, stored, place, None).await {
                Ok(answer) => answer,
                Err(refused) => refuse(refused).await,
            }
        }
        Ok((stored, place)) => {
            let content_type = if stored.gzip {
                "application/vcon+gzip"
            } else {
                "application/vcon"
            };
            (
                StatusCode::OK,
                [
                    (CONTENT_TYPE, content_type.to_owned()),
                    (ETAG, entity_tag(stored.version)),
                ],
                Arc::new(place).keep(stored.body),
            )
                .into_response()
        }
        // Store records its own outcomes.
        Err(refused) => refused.into_response(),
    }
}

/// `PUT /vcons/{uuid}`: replaces the current version named by `If-Match`.
async fn replace(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::Replace;
    let (admitted, body) = match admit_with_body(&app, &headers, body, Scope::Write, action).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let (shared, key, tenant) = (&app, admitted.caller.key, admitted.tenant);
    let refuse = |refused| async move {
        let entry = refusal(key, Action::Replace, refused);
        shared
            .refuse(Some(tenant), entry, refused)
            .await
            .into_response()
    };
    let Some(uuid) = vcon::parse_uuid(&uuid) else {
        return refuse(Problem::BadPathUuid).await;
    };
    let current = match if_match(&headers) {
        None => return refuse(Problem::PreconditionRequired).await,
        Some(None) => return refuse(Problem::Store(StoreError::PreconditionFailed)).await,
        Some(Some(current)) => current,
    };
    let (found, signer) = match inspect(&app, &admitted, &body, &headers, action).await {
        Ok(inspected) => inspected,
        Err(refused) => return refused.into_response(),
    };
    if found.uuid != uuid {
        return refuse(Problem::PathUuidMismatch).await;
    }
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    let quota = app.quotas.of(&admitted.limits);
    // Store records its own outcomes; the inspection comes back for the
    // answer.
    let replace = move || {
        let made = store.replace_signed(
            &StoreCaller { key },
            current,
            &found,
            signer.as_ref(),
            &body,
            quota,
        );
        (made, found, signer)
    };
    let (replaced, found, signer) = blocking(replace).await;
    match replaced {
        Ok(version) => {
            stored_unchecked(&app, admitted.tenant, admitted.limits, &found);
            stored_signed(admitted.tenant, signer.as_ref());
            let answer = warned(StatusCode::OK, [(ETAG, entity_tag(version))], &found);
            naming_signature(answer, signer.as_ref())
        }
        Err(error) => failed(error).into_response(),
    }
}

/// The version an `If-Match` header names: None without the header, and
/// Some(None) when it is anything but one strong tag holding a version id,
/// such as `*`, a weak tag or a list, since that names no version this
/// server could replace.
fn if_match(headers: &HeaderMap) -> Option<Option<VersionId>> {
    let value = headers.get(IF_MATCH)?;
    Some(
        value
            .to_str()
            .ok()
            .and_then(|tag| tag.trim().strip_prefix('"')?.strip_suffix('"'))
            .and_then(VersionId::parse),
    )
}

/// `DELETE /vcons/{uuid}`: hides the vCon; also 204 when it is already
/// deleted or purged.
async fn delete(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let admitted = match admit(&app, &headers, body, Scope::Delete, Action::Delete).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let Some(uuid) = vcon::parse_uuid(&uuid) else {
        let refused = Problem::BadPathUuid;
        let entry = refusal(admitted.caller.key, Action::Delete, refused);
        return app
            .refuse(Some(admitted.tenant), entry, refused)
            .await
            .into_response();
    };
    // The tenant's own period, else the server's, read now so a change
    // counts from the next delete. Unread, nothing is deleted.
    let (tenants, tenant) = (app.tenants.clone(), admitted.tenant);
    let retention = match blocking(move || tenants.retention(tenant)).await {
        Ok(own) => own.unwrap_or(app.retention_default),
        Err(_) => {
            let refused = Problem::Unavailable;
            let entry = refusal(admitted.caller.key, Action::Delete, refused);
            return app
                .refuse(Some(tenant), entry, refused)
                .await
                .into_response();
        }
    };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    // Store records its own outcomes.
    match blocking(move || store.delete(&StoreCaller { key }, uuid, retention)).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error).into_response(),
    }
}

/// Whether a legal read is of a live or a deleted uuid.
const VCON_STATE: HeaderName = HeaderName::from_static("vcon-state");

/// The legal routes' shared start: a key with the legal scope, then the
/// path's uuid, each refusal recorded as `action`.
async fn legal_admit(
    app: &Arc<App>,
    headers: &HeaderMap,
    body: Body,
    action: Action,
    uuid: &str,
) -> Result<(Admitted, Uuid), Problem> {
    let admitted = admit(app, headers, body, Scope::Legal, action).await?;
    let Some(uuid) = vcon::parse_uuid(uuid) else {
        let refused = Problem::BadPathUuid;
        let entry = refusal(admitted.caller.key, action, refused);
        return Err(app.refuse(Some(admitted.tenant), entry, refused).await);
    };
    Ok((admitted, uuid))
}

/// `GET /legal/vcons/{uuid}`: the current version, or the latest kept one
/// of a deleted uuid, as stored, with `Vcon-State`. With `?reveal=<part>`
/// the answer is the same and the read is recorded as a legal reveal of
/// that part. With `?view=masked` the answer is that version's masked
/// view, recorded as `legal_read_masked`.
async fn legal_read(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (marker, action) = asked(&uri, LEGAL_READ);
    match legal_admit(&app, &headers, body, action, &uuid).await {
        Ok((admitted, uuid)) => legal_body(&app, &admitted, uuid, None, marker).await,
        Err(refused) => refused.into_response(),
    }
}

/// `GET /legal/vcons/{uuid}/versions/{version}`: that kept version, as
/// stored. With `?reveal=<part>` the answer is the same and the read is
/// recorded as a legal reveal of that part. With `?view=masked` the answer
/// is that version's masked view, recorded as `legal_read_masked`.
async fn legal_version(
    State(app): State<Arc<App>>,
    UriPath((uuid, version)): UriPath<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (marker, action) = asked(&uri, LEGAL_READ);
    let (admitted, uuid) = match legal_admit(&app, &headers, body, action, &uuid).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let Some(version) = VersionId::parse(&version) else {
        let refused = Problem::BadPathVersion;
        let entry = refusal(admitted.caller.key, action, refused);
        return app
            .refuse(Some(admitted.tenant), entry, refused)
            .await
            .into_response();
    };
    legal_body(&app, &admitted, uuid, Some(version), marker).await
}

/// A legal read's answer: the body as stored, or its masked view, with its
/// tag and the uuid's state. A query the route does not take is refused
/// here, after the path, and recorded as the legal read it is.
async fn legal_body(
    app: &Arc<App>,
    admitted: &Admitted,
    uuid: Uuid,
    version: Option<VersionId>,
    marker: Result<Asked, BadQuery>,
) -> Response {
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    let Ok(asked) = marker else {
        let refused = Problem::BadQuery;
        let entry = refusal(key, LEGAL_READ.read, refused);
        return app
            .refuse(Some(admitted.tenant), entry, refused)
            .await
            .into_response();
    };
    let action = match asked {
        Asked::Reveal(part) => (LEGAL_READ.reveal)(part),
        Asked::Masked => LEGAL_READ.masked,
        Asked::Plain => LEGAL_READ.read,
    };
    // Store records its own outcomes.
    let read = app
        .read_stored(admitted.tenant, None, move |room: Room<'_>| {
            store.legal_read_as(&StoreCaller { key }, uuid, version, action, room)
        })
        .await;
    match read {
        Ok((read, place)) => {
            let state = if read.deleted { "deleted" } else { "live" };
            if asked == Asked::Masked {
                return match masked_answer(app, admitted.tenant, read.stored, place, Some(state))
                    .await
                {
                    Ok(answer) => answer,
                    Err(refused) => app
                        .refuse(
                            Some(admitted.tenant),
                            refusal(key, action, refused),
                            refused,
                        )
                        .await
                        .into_response(),
                };
            }
            let content_type = if read.stored.gzip {
                "application/vcon+gzip"
            } else {
                "application/vcon"
            };
            (
                StatusCode::OK,
                [
                    (CONTENT_TYPE, content_type.to_owned()),
                    (ETAG, entity_tag(read.stored.version)),
                    (VCON_STATE, state.to_owned()),
                ],
                Arc::new(place).keep(read.stored.body),
            )
                .into_response()
        }
        Err(refused) => refused.into_response(),
    }
}

/// `GET /legal/vcons/{uuid}/versions`: every kept version, oldest first,
/// as JSON: its id, when it was stored and hidden (RFC 3339, UTC), and
/// whether it is current.
async fn legal_versions(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (admitted, uuid) =
        match legal_admit(&app, &headers, body, Action::LegalVersions, &uuid).await {
            Ok(admitted) => admitted,
            Err(refused) => return refused.into_response(),
        };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    match blocking(move || store.legal_versions(&StoreCaller { key }, uuid)).await {
        Ok(versions) => match versions_json(&versions) {
            Some(listed) => (
                StatusCode::OK,
                [(CONTENT_TYPE, "application/json")],
                serde_json::Value::Array(listed).to_string(),
            )
                .into_response(),
            None => failed(StoreError::Damaged).into_response(),
        },
        Err(error) => failed(error).into_response(),
    }
}

/// Kept versions as the legal routes and tools render them: each one's id,
/// when it was stored and hidden (RFC 3339, UTC; null while current), and
/// whether it is current. None when a time cannot be written.
pub(crate) fn versions_json(
    versions: &[crate::store::VersionInfo],
) -> Option<Vec<serde_json::Value>> {
    let time = |at: time::OffsetDateTime| at.format(&Rfc3339).ok();
    versions
        .iter()
        .map(|v| {
            let hidden_at = match v.hidden_at {
                Some(at) => Some(time(at)?),
                None => None,
            };
            Some(serde_json::json!({
                "version": v.version.to_string(),
                "stored_at": time(v.stored_at)?,
                "hidden_at": hidden_at,
                "current": v.current,
            }))
        })
        .collect()
}

/// `POST /legal/vcons/{uuid}/restore`: makes a deleted vCon live again and
/// answers 200 with the restored version's tag.
async fn legal_restore(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (admitted, uuid) = match legal_admit(&app, &headers, body, Action::Restore, &uuid).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    match blocking(move || store.restore(&StoreCaller { key }, uuid)).await {
        Ok(version) => (StatusCode::OK, [(ETAG, entity_tag(version))]).into_response(),
        Err(error) => failed(error).into_response(),
    }
}

/// `PUT /legal/vcons/{uuid}/hold`: puts the uuid under a legal hold.
async fn hold_on(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    hold(app, uuid, headers, body, true).await
}

/// `DELETE /legal/vcons/{uuid}/hold`: releases the uuid's legal hold.
async fn hold_off(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    hold(app, uuid, headers, body, false).await
}

async fn hold(app: Arc<App>, uuid: String, headers: HeaderMap, body: Body, on: bool) -> Response {
    // A release is its own action, so the log tells it from a hold.
    let action = if on { Action::Hold } else { Action::Release };
    let (admitted, uuid) = match legal_admit(&app, &headers, body, action, &uuid).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused.into_response(),
    };
    let (store, key) = (admitted.store.clone(), admitted.caller.key);
    match blocking(move || store.set_hold(&StoreCaller { key }, uuid, on)).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error).into_response(),
    }
}

/// The admin routes' shared start: an operator key holding the admin
/// scope, then the body within the limits, each refusal recorded as
/// `action`.
async fn admin_admit(
    app: &Arc<App>,
    headers: &HeaderMap,
    body: Body,
    action: Action,
) -> Result<(KeyId, Bytes), Problem> {
    let caller = authenticated(app, headers).await?;
    let entry = |refused| refusal(caller.key, action, refused);
    if access::require(&caller, Scope::Admin).is_err() {
        let refused = Problem::Forbidden(Some(Scope::Admin));
        return Err(app.refuse(caller.tenant, entry(refused), refused).await);
    }
    match app.read_body(body, headers, caller.tenant).await {
        Ok(body) => Ok((caller.key, body)),
        Err(refused) => Err(app.refuse(None, entry(refused), refused).await),
    }
}

/// An admin body as JSON, or the refusal recorded as `action`.
async fn admin_body<T: DeserializeOwned>(
    app: &Arc<App>,
    key: KeyId,
    action: Action,
    body: &Bytes,
) -> Result<T, Problem> {
    match crate::small_json::read(body) {
        Some(read) => Ok(read),
        None => {
            let refused = Problem::InvalidBody;
            Err(app
                .refuse(None, refusal(key, action, refused), refused)
                .await)
        }
    }
}

/// A retention period in a body: a string `Retention` reads, or null for
/// the server default.
fn period<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Retention>, D::Error> {
    Option::<String>::deserialize(d)?
        .map(|text| Retention::parse(&text).ok_or_else(|| D::Error::custom("a bad period")))
        .transpose()
}

/// The body of `POST /admin/tenants`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NewTenant {
    name: String,
    #[serde(default, deserialize_with = "period")]
    retention: Option<Retention>,
}

/// The body of `PATCH /admin/tenants/{id}`. The period must be there,
/// null included, so an empty body changes nothing by mistake.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NewRetention {
    #[serde(deserialize_with = "period")]
    retention: Option<Retention>,
}

/// The body of `PUT /admin/tenants/{id}/metadata`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NewMetadata {
    #[serde(deserialize_with = "level")]
    metadata: crate::export::Metadata,
}

/// A metadata level in a body: `none`, `counts` or `full`.
fn level<'de, D: Deserializer<'de>>(d: D) -> Result<crate::export::Metadata, D::Error> {
    let text = String::deserialize(d)?;
    crate::export::Metadata::parse(&text).ok_or_else(|| D::Error::custom("a bad level"))
}

/// A JSON answer.
fn json_answer(status: StatusCode, body: &serde_json::Value) -> Response {
    (
        status,
        [(CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

/// `POST /admin/tenants`: makes a tenant and answers 201 with its id.
async fn tenant_create(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Response {
    let action = Action::TenantCreate;
    let made = async {
        let (key, body) = admin_admit(&app, &headers, body, action).await?;
        let new: NewTenant = admin_body(&app, key, action, &body).await?;
        let tenants = app.tenants.clone();
        // Tenants records its own outcomes.
        blocking(move || tenants.create(Actor::Key(key), &new.name, new.retention))
            .await
            .map_err(Problem::Tenant)
    };
    match made.await {
        Ok(id) => json_answer(
            StatusCode::CREATED,
            &serde_json::json!({ "id": id.to_string() }),
        ),
        Err(refused) => refused.into_response(),
    }
}

/// `GET /admin/tenants`: every tenant by name, with its id and its own
/// retention period, null for the server default.
async fn tenant_list(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Response {
    let listed = async {
        let (key, _) = admin_admit(&app, &headers, body, Action::TenantList).await?;
        let tenants = app.tenants.clone();
        blocking(move || tenants.list(Actor::Key(key)))
            .await
            .map_err(Problem::Tenant)
    };
    match listed.await {
        Ok(listed) => {
            let listed: Vec<serde_json::Value> = listed.iter().map(TenantInfo::to_json).collect();
            json_answer(StatusCode::OK, &serde_json::Value::Array(listed))
        }
        Err(refused) => refused.into_response(),
    }
}

/// `PATCH /admin/tenants/{id}`: sets the tenant's retention period, or
/// with null returns it to the server default, and answers 200 with it.
async fn tenant_retention(
    State(app): State<Arc<App>>,
    UriPath(id): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::TenantRetention;
    let changed = async {
        let (key, body) = admin_admit(&app, &headers, body, action).await?;
        let Some(id) = TenantId::parse(&id) else {
            let refused = Problem::Tenant(TenantError::NotFound);
            return Err(app
                .refuse(None, refusal(key, action, refused), refused)
                .await);
        };
        let new: NewRetention = admin_body(&app, key, action, &body).await?;
        let tenants = app.tenants.clone();
        blocking(move || tenants.set_retention(Actor::Key(key), id, new.retention))
            .await
            .map_err(Problem::Tenant)?;
        Ok((id, new.retention))
    };
    match changed.await {
        Ok((id, retention)) => json_answer(
            StatusCode::OK,
            &serde_json::json!({
                "id": id.to_string(),
                "retention": retention.map(|r| r.to_string()),
            }),
        ),
        Err(refused) => refused.into_response(),
    }
}

/// `PUT /admin/tenants/{id}/metadata`: sets which clear columns the
/// tenant's Parquet files carry, and answers 200 with it.
async fn tenant_metadata(
    State(app): State<Arc<App>>,
    UriPath(id): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::TenantMetadata;
    let changed = async {
        let (key, body) = admin_admit(&app, &headers, body, action).await?;
        let Some(id) = TenantId::parse(&id) else {
            let refused = Problem::Tenant(TenantError::NotFound);
            return Err(app
                .refuse(None, refusal(key, action, refused), refused)
                .await);
        };
        let new: NewMetadata = admin_body(&app, key, action, &body).await?;
        let tenants = app.tenants.clone();
        blocking(move || tenants.set_metadata(Actor::Key(key), id, new.metadata))
            .await
            .map_err(Problem::Tenant)?;
        Ok((id, new.metadata))
    };
    match changed.await {
        Ok((id, level)) => json_answer(
            StatusCode::OK,
            &serde_json::json!({ "id": id.to_string(), "metadata": level.as_str() }),
        ),
        Err(refused) => refused.into_response(),
    }
}

/// The tenant a `/admin/tenants/{id}/...` route names, or its refusal,
/// recorded as `action`.
async fn named_tenant(
    app: &Arc<App>,
    key: KeyId,
    id: &str,
    action: Action,
) -> Result<TenantId, Problem> {
    match TenantId::parse(id) {
        Some(id) => Ok(id),
        None => {
            let refused = Problem::Tenant(TenantError::NotFound);
            Err(app
                .refuse(None, refusal(key, action, refused), refused)
                .await)
        }
    }
}

/// `PUT /admin/tenants/{id}/limits`: sets the tenant's own rates and
/// quota as the body says, and answers 200 with every limit in force on
/// it. The command line's `tenant limits` makes the same change.
async fn tenant_limits_set(
    State(app): State<Arc<App>>,
    UriPath(id): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::TenantLimits;
    let changed = async {
        let (key, body) = admin_admit(&app, &headers, body, action).await?;
        let id = named_tenant(&app, key, &id, action).await?;
        let change: serde_json::Value = admin_body(&app, key, action, &body).await?;
        let tenants = app.tenants.clone();
        // Tenants records its own outcomes.
        let limits = blocking(move || tenants.set_limits(Actor::Key(key), id, &change))
            .await
            .map_err(Problem::Tenant)?;
        Ok::<_, Problem>((id, limits))
    };
    match changed.await {
        Ok((id, limits)) => json_answer(
            StatusCode::OK,
            &serde_json::json!({ "id": id.to_string(), "limits": app.limits_view(&limits) }),
        ),
        Err(refused) => refused.into_response(),
    }
}

/// `GET /admin/tenants/{id}/limits`: every limit in force on the tenant,
/// whether each is its own or the server's, and its usage.
async fn tenant_limits_read(
    State(app): State<Arc<App>>,
    UriPath(id): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::TenantLimitsRead;
    let read = async {
        let (key, _) = admin_admit(&app, &headers, body, action).await?;
        let id = named_tenant(&app, key, &id, action).await?;
        let tenants = app.tenants.clone();
        // Tenants records its own outcomes.
        let (limits, usage) = blocking(move || tenants.limits_and_usage(Actor::Key(key), id))
            .await
            .map_err(Problem::Tenant)?;
        Ok::<_, Problem>((id, limits, usage))
    };
    match read.await {
        Ok((id, limits, usage)) => json_answer(
            StatusCode::OK,
            &serde_json::json!({
                "id": id.to_string(),
                "limits": app.limits_view(&limits),
                "usage": usage.to_json(),
            }),
        ),
        Err(refused) => refused.into_response(),
    }
}

/// `DELETE /admin/tenants/{id}`: removes a tenant that keeps no version,
/// or with `?force=true` one that does, unless a uuid of it is under a
/// legal hold; answers 204.
async fn tenant_remove(
    State(app): State<Arc<App>>,
    UriPath(id): UriPath<String>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::TenantRemove;
    let removed = async {
        let (key, _) = admin_admit(&app, &headers, body, action).await?;
        let refuse = |refused| app.refuse(None, refusal(key, action, refused), refused);
        let Some(id) = TenantId::parse(&id) else {
            return Err(refuse(Problem::Tenant(TenantError::NotFound)).await);
        };
        let Some(removal) = removal(uri.query()) else {
            return Err(refuse(Problem::BadQuery).await);
        };
        // Tenants records its own outcomes.
        remove_tenant(app.tenants.clone(), Actor::Key(key), id, removal)
            .await
            .map_err(Problem::Tenant)
    };
    match removed.await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => refused.into_response(),
    }
}

/// How far a removal asked over HTTP may go: with no query or
/// `force=false` only an empty tenant, with `force=true` its vCons too.
/// No query overrides a legal hold; that is the command line's alone.
fn removal(query: Option<&str>) -> Option<Removal> {
    match query {
        None | Some("force=false") => Some(Removal::Empty),
        Some("force=true") => Some(Removal::Force),
        Some(_) => None,
    }
}

/// The body of `POST /admin/tenants/{id}/keys` and of `POST
/// /tenant/keys`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NewKeyBody {
    scopes: Vec<String>,
    label: String,
    /// The days the key lives, from 1 to 365; 90 when absent.
    #[serde(default)]
    expires_in_days: Option<i64>,
    /// True for a key with no expiry.
    #[serde(default)]
    no_expiry: Option<bool>,
}

impl NewKeyBody {
    /// The scopes and the life the body asks for; the refusal when a
    /// scope has no name. A life no key can have is refused where the key
    /// is made, after its scopes.
    fn asked(&self) -> Result<(Scopes, KeyLife), TenantError> {
        let scopes = Scopes::named(&self.scopes).ok_or(TenantError::BadScopes)?;
        Ok((scopes, KeyLife::asked(self.expires_in_days, self.no_expiry)))
    }
}

/// `POST /admin/tenants/{id}/keys`: makes a key for the tenant and
/// answers 201 with its id, its token and its expiry. The token is shown
/// this once; only its hash is kept. The key expires in `expires_in_days`
/// days (1 to 365; 90 when absent), or never with `no_expiry` where the
/// configuration allows it; any other expiry is 422 `bad-expiry`.
async fn key_create(
    State(app): State<Arc<App>>,
    UriPath(id): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::KeyCreate;
    let made = async {
        let (key, body) = admin_admit(&app, &headers, body, action).await?;
        let refuse = |refused| app.refuse(None, refusal(key, action, refused), refused);
        let Some(id) = TenantId::parse(&id) else {
            return Err(refuse(Problem::Tenant(TenantError::NotFound)).await);
        };
        let new: NewKeyBody = admin_body(&app, key, action, &body).await?;
        let (scopes, life) = match new.asked() {
            Ok(asked) => asked,
            Err(refused) => return Err(refuse(Problem::Tenant(refused)).await),
        };
        let tenants = app.tenants.clone();
        // Tenants records its own outcomes.
        blocking(move || {
            tenants.create_key_for(Actor::Key(key), Some(id), scopes, &new.label, life)
        })
        .await
        .map_err(Problem::Tenant)
    };
    match made.await {
        Ok(made) => new_key_answer(&made),
        Err(refused) => refused.into_response(),
    }
}

/// The answer that shows a new key: 201 with its id, its token and its
/// expiry, never stored by a cache.
fn new_key_answer(made: &crate::tenants::NewKey) -> Response {
    let Some(body) = made.to_json() else {
        return Problem::Tenant(TenantError::Io).into_response();
    };
    let mut answer = json_answer(StatusCode::CREATED, &body);
    answer
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    answer
}

/// `GET /admin/tenants/{id}/keys`: the tenant's keys, oldest first, with
/// their ids, scopes, labels and times (RFC 3339, UTC), never a token.
async fn key_list(
    State(app): State<Arc<App>>,
    UriPath(id): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::KeyList;
    let listed = async {
        let (key, _) = admin_admit(&app, &headers, body, action).await?;
        let Some(id) = TenantId::parse(&id) else {
            let refused = Problem::Tenant(TenantError::NotFound);
            return Err(app
                .refuse(None, refusal(key, action, refused), refused)
                .await);
        };
        let tenants = app.tenants.clone();
        blocking(move || tenants.list_keys(Actor::Key(key), Some(id)))
            .await
            .map_err(Problem::Tenant)
    };
    let keys = match listed.await {
        Ok(keys) => keys,
        Err(refused) => return refused.into_response(),
    };
    let listed: Option<Vec<serde_json::Value>> = keys.iter().map(KeyInfo::to_json).collect();
    match listed {
        Some(listed) => json_answer(StatusCode::OK, &serde_json::Value::Array(listed)),
        None => Problem::Tenant(TenantError::Io).into_response(),
    }
}

/// `DELETE /admin/keys/{id}`: revokes the key, so its next request is
/// refused; 204 again for a key already revoked.
async fn key_revoke(
    State(app): State<Arc<App>>,
    UriPath(id): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::KeyRevoke;
    let revoked = async {
        let (key, _) = admin_admit(&app, &headers, body, action).await?;
        let Some(id) = KeyId::parse(&id) else {
            let refused = Problem::UnknownKey;
            return Err(app
                .refuse(None, refusal(key, action, refused), refused)
                .await);
        };
        let tenants = app.tenants.clone();
        // Tenants records its own outcomes.
        blocking(move || tenants.revoke_key(Actor::Key(key), id))
            .await
            .map_err(|error| match error {
                TenantError::NotFound => Problem::UnknownKey,
                error => Problem::Tenant(error),
            })
    };
    match revoked.await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => refused.into_response(),
    }
}

/// `GET /health`: any valid key may ask; 200 when server.sqlite answers,
/// and 503 for a key whose tenant is being removed.
///
/// Health requests are counted, one record per key, status and minute, in
/// the key's tenant log, or the admin log for an operator key or a tenant
/// whose log cannot be opened; a health request that cannot be counted is
/// not healthy.
async fn health(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let caller = match authenticated(&app, &headers).await {
        Ok(caller) => caller,
        Err(refused) => return refused.into_response(),
    };
    let tenants = app.tenants.clone();
    let (healthy, counted) = blocking(move || {
        // A tenant being removed answers 503 here too, as on every route.
        let store = caller.tenant.map(|t| tenants.store(t));
        let closing = matches!(store, Some(Err(TenantError::Closing)));
        let healthy = !closing && tenants.check().is_ok();
        let entry = Entry {
            actor: Actor::Key(caller.key),
            action: Action::Health,
            target: None,
            version: None,
            status: if healthy { 200 } else { 503 },
        };
        let counted = match store {
            Some(Ok(store)) => store.count(&entry).is_ok(),
            _ => tenants.count_admin(&entry).is_ok(),
        };
        (healthy, counted)
    })
    .await;
    match (healthy, counted) {
        (_, false) => Problem::AuditFailed.into_response(),
        (false, true) => Problem::Unavailable.into_response(),
        (true, true) => (
            StatusCode::OK,
            [(CONTENT_TYPE, "application/json")],
            r#"{"status":"ok"}"#,
        )
            .into_response(),
    }
}

/// `GET /key`: any valid key reads what it may do: its own id, its tenant
/// (null for an operator key) and its scopes, so a client can tell which
/// requests it may make.
///
/// The read is recorded before the answer, in the key's tenant log, or the
/// admin log for an operator key. A key whose tenant is being removed, or
/// whose tenant's log cannot be opened, is refused with 503 ([`unopened`]),
/// recorded in the admin log.
async fn key_info(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let caller = match authenticated(&app, &headers).await {
        Ok(caller) => caller,
        Err(refused) => return refused.into_response(),
    };
    let entry = |status| Entry {
        actor: Actor::Key(caller.key),
        action: Action::KeyInfo,
        target: Some(caller.key.to_string()),
        version: None,
        status,
    };
    let store = match caller.tenant {
        Some(t) => {
            let tenants = app.tenants.clone();
            match blocking(move || tenants.store(t)).await {
                Ok(store) => Some(store),
                Err(error) => {
                    let refused = unopened(error);
                    let entry = entry(refused.status().as_u16());
                    return app.refuse(None, entry, refused).await.into_response();
                }
            }
        }
        None => None,
    };
    let tenants = app.tenants.clone();
    let record = entry(200);
    let recorded = blocking(move || match store {
        Some(store) => store.log(&record).is_ok(),
        None => tenants.record_alone(&record).is_ok(),
    })
    .await;
    if !recorded {
        return Problem::AuditFailed.into_response();
    }
    let body = serde_json::json!({
        "id": caller.key.to_string(),
        "tenant": caller.tenant.map(|t| t.to_string()),
        "scopes": caller.scopes.names(),
    });
    let mut answer = json_answer(StatusCode::OK, &body);
    answer
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    answer
}

/// The refusal of a request whose tenant's Store did not open:
/// `audit-rolled-back` for a tenant the start refused because its catalog
/// was put back from an older copy, and `unavailable` for any other
/// reason, such as a tenant being removed. Both are 503.
pub(crate) fn unopened(error: TenantError) -> Problem {
    match error {
        TenantError::RolledBack => Problem::Tenant(error),
        _ => Problem::Unavailable,
    }
}

/// The audit record of a request refused before Store saw it.
fn refusal(key: KeyId, action: Action, refused: Problem) -> Entry {
    Entry {
        actor: Actor::Key(key),
        action,
        target: None,
        version: None,
        status: refused.status().as_u16(),
    }
}

/// A version id as a strong entity tag.
fn entity_tag(version: VersionId) -> String {
    format!("\"{version}\"")
}

/// Whether a request's media type is one a vCon may be sent as:
/// `application/vcon`, `application/vcon+gzip` or `application/json`, in
/// any case and with any parameters.
fn is_vcon_media_type(content_type: &str) -> bool {
    let essence = content_type.split(';').next().unwrap_or("").trim();
    [
        "application/vcon",
        "application/vcon+gzip",
        "application/json",
    ]
    .iter()
    .any(|taken| essence.eq_ignore_ascii_case(taken))
}

/// A request the pipeline let through.
struct Admitted {
    caller: Caller,
    tenant: TenantId,
    store: Arc<Store>,
    /// The tenant's own limits the request was rated under, whose quota
    /// its write is held to.
    limits: crate::limits::TenantLimits,
}

/// The steps every vCon request takes before its route's own work, in
/// order: authenticate, check the scope, open the caller's tenant, read
/// the body within the limits. A refusal at any step is recorded here,
/// since Store never sees the request.
///
/// For a route that takes no body: one that is sent all the same is let go
/// here, so it takes no room beside the vCon that the route reads.
async fn admit(
    app: &Arc<App>,
    headers: &HeaderMap,
    body: Body,
    scope: Scope,
    action: Action,
) -> Result<Admitted, Problem> {
    let (admitted, _) = admit_with_body(app, headers, body, scope, action).await?;
    Ok(admitted)
}

/// [`admit`], for a route that takes a body.
async fn admit_with_body(
    app: &Arc<App>,
    headers: &HeaderMap,
    body: Body,
    scope: Scope,
    action: Action,
) -> Result<(Admitted, Bytes), Problem> {
    let (caller, limits) = authenticated_with_limits(app, headers).await?;
    let entry = |refused| refusal(caller.key, action, refused);
    let Ok(tenant) = access::tenant_for(&caller, scope) else {
        let refused = Problem::Forbidden(Some(scope));
        return Err(app.refuse(caller.tenant, entry(refused), refused).await);
    };
    let tenants = app.tenants.clone();
    let store = match blocking(move || tenants.store(tenant)).await {
        Ok(store) => store,
        Err(error) => {
            let refused = unopened(error);
            return Err(app.refuse(None, entry(refused), refused).await);
        }
    };
    match app.read_body(body, headers, Some(tenant)).await {
        Ok(body) => {
            let admitted = Admitted {
                caller,
                tenant,
                store,
                limits,
            };
            Ok((admitted, body))
        }
        Err(refused) => Err(app.refuse(Some(tenant), entry(refused), refused).await),
    }
}

/// The caller a request's bearer key names: 401 for a missing or bad
/// key, 503 when the key table cannot be read, and 403 `wrong-listener`
/// for a valid key of the kind this listener does not serve
/// ([`Plane::admits`]), counted in the audit.
///
/// A request that carries a key and the session cookie is refused with
/// 400 `key-and-session` before the key is read, and counted in the audit
/// as a failed authentication with no actor: a script uses a key and a
/// browser a session, and a request with both is neither.
pub(crate) async fn authenticated(app: &Arc<App>, headers: &HeaderMap) -> Result<Caller, Problem> {
    Ok(authenticated_with_limits(app, headers).await?.0)
}

/// [`authenticated`], with the caller's tenant's own limits the request
/// was rated under, which the rest of the request then uses: one request
/// reads the table of limits once.
async fn authenticated_with_limits(
    app: &Arc<App>,
    headers: &HeaderMap,
) -> Result<(Caller, crate::limits::TenantLimits), Problem> {
    let authorization = headers
        .get(AUTHORIZATION)
        .map(|v| v.to_str().unwrap_or_default().to_owned());
    let (tenants, plane) = (app.tenants.clone(), app.plane);
    if authorization.is_some() && crate::session::cookie(headers) != crate::session::Cookie::Absent
    {
        blocking(move || tenants.count_session(Action::AuthFailed, 400, None)).await;
        return Err(Problem::KeyAndSession);
    }
    let caller = blocking(move || {
        // Before the key, which is read from the catalogs too.
        if !tenants.keep_lock() {
            return Err(Problem::LockLost);
        }
        let caller =
            access::authenticate(&tenants, authorization.as_deref()).map_err(|e| match e {
                AuthError::Io => Problem::Unavailable,
                AuthError::Expired => Problem::KeyExpired,
                _ => Problem::Unauthorized,
            })?;
        if plane.admits(&caller) {
            Ok(caller)
        } else {
            tenants.count_wrong_listener(caller.key, caller.tenant);
            Err(Problem::WrongListener)
        }
    })
    .await?;
    rated(app, caller).await
}

/// Takes `caller`'s request under the rates of `[limits.rate]`, or refuses
/// it 429 `rate-limited`. A refusal is not written on its own: the
/// minute's refusals are counted as one record a key when the minute ends,
/// or by the first refusal of a later minute, so a flood of them costs no
/// write each. The first refusal of a minute is also logged, without the
/// key or tenant, which only the audit names.
async fn rated(
    app: &Arc<App>,
    caller: Caller,
) -> Result<(Caller, crate::limits::TenantLimits), Problem> {
    let limits = match caller.tenant {
        Some(tenant) => app.tenant_limits(tenant).await?,
        None => crate::limits::TenantLimits::default(),
    };
    let Err(refused) = app.rates.admit(&caller, &limits) else {
        return Ok((caller, limits));
    };
    let now = app.tenants.now();
    let minute = report_gate::minute_of(now);
    let counted = app.rates.count_refusal(caller.key, caller.tenant, minute);
    write_refusals(app, counted.earlier).await;
    if counted.first {
        tracing::warn!(
            "requests were refused by limits.rate this minute; the audit log counts them by key"
        );
        let left = minute + time::Duration::MINUTE - now;
        let wait = Duration::try_from(left).unwrap_or(Duration::ZERO);
        let flushing = Arc::clone(app);
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let refusals = flushing.rates.take_refusals(minute);
            write_refusals(&flushing, refusals).await;
        });
    }
    Err(Problem::Rated(refused))
}

/// Writes each key's refusals of a minute as one counted record: in its
/// tenant's log, or the admin log for an operator key or a tenant whose
/// log cannot be opened. A failure to write changes no answer.
async fn write_refusals(app: &Arc<App>, refusals: Vec<crate::limits::Refusals>) {
    if refusals.is_empty() {
        return;
    }
    let tenants = Arc::clone(&app.tenants);
    blocking(move || {
        for refusal in refusals {
            let entry = Entry {
                actor: Actor::Key(refusal.key),
                action: Action::RateLimited,
                target: None,
                version: None,
                status: StatusCode::TOO_MANY_REQUESTS.as_u16(),
            };
            let (minute, count) = (refusal.minute, refusal.count);
            let in_tenant = refusal
                .tenant
                .and_then(|t| tenants.store(t).ok())
                .map(|store| store.count_many(&entry, minute, count).is_ok());
            if in_tenant != Some(true) {
                let _ = tenants.count_admin_many(&entry, minute, count);
            }
        }
    })
    .await;
}

impl App {
    /// Reads the body of a request of `tenant`, or of an operator key, within
    /// the limits and the room there is for bodies ([`read_body`]).
    pub(crate) async fn read_body(
        &self,
        body: Body,
        headers: &HeaderMap,
        tenant: Option<TenantId>,
    ) -> Result<Bytes, Problem> {
        let place = Arc::new(self.bodies.place(tenant));
        self.read_body_in(body, headers, &place).await
    }

    /// [`App::read_body`], counted in a `place` that the caller keeps too.
    pub(crate) async fn read_body_in(
        &self,
        body: Body,
        headers: &HeaderMap,
        place: &Arc<Place>,
    ) -> Result<Bytes, Problem> {
        read_body(body, headers, &self.limits, Some(Arc::clone(place))).await
    }

    /// What `read` reads of a stored vCon of `tenant`, and the place its
    /// bytes are counted in, beside `message`, the place of the MCP message
    /// that asks for it. `read` asks for the room once it has found the vCon,
    /// and touches its object only when there is some.
    pub(crate) async fn read_stored<T: Send + 'static>(
        &self,
        tenant: TenantId,
        message: Option<&Arc<Place>>,
        read: impl FnOnce(Room<'_>) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<(T, bodies::Place), Problem> {
        let place = self.bodies.answer(tenant, message);
        let (read, place) = blocking(move || {
            let read = read(&|bytes| place.hold(bytes).is_ok());
            (read, place)
        })
        .await;
        match read {
            Ok(read) => Ok((read, place)),
            Err(StoreError::NoRoom) => Err(Problem::NoRoom),
            Err(error) => Err(failed(error)),
        }
    }

    /// `tenant`'s own limits on this server. A table older than
    /// [`crate::limits::STALE`] answers at once and starts its one refresh
    /// on a blocking thread, which no request waits for: a change made on
    /// another server is in force here within that time. Only the table's
    /// first read, at the first request, waits for the registry.
    pub(crate) async fn tenant_limits(
        &self,
        tenant: TenantId,
    ) -> Result<crate::limits::TenantLimits, Problem> {
        let (limits, refresh) = match self.tenants.loaded_limits_of(tenant) {
            Some(found) => found,
            None => {
                let tenants = self.tenants.clone();
                blocking(move || tenants.limits_of(tenant))
                    .await
                    .map_err(Problem::Tenant)?
            }
        };
        if let Some(refresh) = refresh {
            let tenants = self.tenants.clone();
            // The refresh is not awaited: it puts what it reads in force
            // for the requests after it.
            drop(tokio::task::spawn_blocking(move || {
                tenants.refresh_limits(refresh);
            }));
        }
        Ok(limits)
    }

    /// The quota `tenant`'s writes are held to on this server.
    pub(crate) async fn quota_of(&self, tenant: TenantId) -> Result<crate::limits::Quota, Problem> {
        Ok(self.quotas.of(&self.tenant_limits(tenant).await?))
    }

    /// Each limit in force under `limits` on this server, with its source.
    pub(crate) fn limits_view(&self, limits: &crate::limits::TenantLimits) -> serde_json::Value {
        limits.to_json(self.rates.defaults(), self.quotas.default_quota())
    }

    /// Records a refusal in the tenant's log, or the admin log when there
    /// is no tenant or its log cannot be opened, and answers it; a refusal
    /// that cannot be recorded answers that the audit failed.
    pub(crate) async fn refuse(
        &self,
        tenant: Option<TenantId>,
        entry: Entry,
        refused: Problem,
    ) -> Problem {
        self.refuse_for(tenant, entry, None, refused).await
    }

    /// Records a refusal as [`App::refuse`] does, for a read that named
    /// `purpose`: the record of the refusal states it, in the tenant's
    /// log. The admin log, where a refusal goes when the tenant's log
    /// cannot be opened, holds none.
    pub(crate) async fn refuse_for(
        &self,
        tenant: Option<TenantId>,
        entry: Entry,
        purpose: Option<String>,
        refused: Problem,
    ) -> Problem {
        let tenants = self.tenants.clone();
        let recorded = blocking(move || match tenant.and_then(|t| tenants.store(t).ok()) {
            Some(store) => store.log_for(&entry, purpose.as_deref()).is_ok(),
            None => tenants.record_alone(&entry).is_ok(),
        })
        .await;
        if recorded {
            refused
        } else {
            Problem::AuditFailed
        }
    }
}

/// Reads a body within the size limit and the time limit. A declared
/// length over the limit is refused before anything is read, and a body
/// that passes it is refused as soon as it does. So is one that the room
/// for bodies does not take, when a `place` in it is given: the place is
/// kept as long as the body is.
pub(crate) async fn read_body(
    body: Body,
    headers: &HeaderMap,
    limits: &Limits,
    place: Option<Arc<Place>>,
) -> Result<Bytes, Problem> {
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|length| length > limits.body as u64) {
        return Err(Problem::TooLarge);
    }
    // At most `limits.body`, which is a usize.
    let length = declared.map_or(0, |length| usize::try_from(length).unwrap_or(usize::MAX));
    if place
        .as_ref()
        .is_some_and(|place| !place.fits(bodies::counted(length)))
    {
        return Err(Problem::NoRoom);
    }
    let body = match &place {
        Some(place) => Body::new(bodies::Counted::new(body, Arc::clone(place), limits.body)),
        None => body,
    };
    match tokio::time::timeout(limits.body_timeout, axum::body::to_bytes(body, limits.body)).await {
        Err(_) => Err(Problem::Timeout),
        Ok(Ok(body)) => Ok(match place {
            Some(place) if !body.is_empty() => place.keep(body),
            _ => body,
        }),
        Ok(Err(e)) if bodies::NoRoom::caused(&e) => Err(Problem::NoRoom),
        Ok(Err(e)) if std::error::Error::source(&e).is_some_and(|s| s.is::<LengthLimitError>()) => {
            Err(Problem::TooLarge)
        }
        Ok(Err(_)) => Err(Problem::BadBody),
    }
}

/// Counts in `place`, beside `body`, what its JSON becomes in memory: for a
/// parser that is not this server's own, which keeps what it made while the
/// request waits. It is counted twice, since such a parser can build one form
/// of the values from another. The text of the strings is not in it: the body
/// is counted for that.
pub(crate) fn room_for_values(body: &[u8], place: &Place) -> Result<(), Problem> {
    let memory =
        vcon::read::json_memory(body, vcon::read::MAX_JSON_MEMORY).ok_or(Problem::TooManyValues)?;
    place.take(2 * memory).map_err(|_| {
        if place.can_ever_take(2 * memory) {
            Problem::NoRoom
        } else {
            Problem::PastTheRoom
        }
    })
}

/// How often a removal looks whether its tenant's last request has let
/// the Store go.
const DRAIN_POLL: Duration = Duration::from_millis(1);

/// Removes tenant `id` for `who` (`Tenants::remove`), the one way a
/// request removes a tenant.
///
/// The wait for the tenant's requests in flight holds no blocking thread.
/// Those requests hold the tenant's Store across awaits, and each one's
/// next step needs a blocking thread: a removal that waited on one could,
/// with others, hold every blocking thread (`limits.blocking_threads`)
/// while the requests it waits for wait in the queue, and neither would
/// end. The removal goes on when the caller's task ends ([`to_the_end`]): a
/// tenant left closing would answer 503 until a restart.
pub(crate) async fn remove_tenant(
    tenants: Arc<Tenants>,
    who: Actor,
    id: TenantId,
    removal: Removal,
) -> Result<(), TenantError> {
    let removing = to_the_end(async move {
        let begin = tenants.clone();
        let draining = blocking(move || begin.begin_removal(who, id)).await?;
        while !draining.drained() {
            tokio::time::sleep(DRAIN_POLL).await;
        }
        blocking(move || tenants.finish_removal(who, draining, removal)).await
    });
    removing.await.unwrap_or(Err(TenantError::Io))
}

/// Runs `work`, of several steps, as a task of its own, so that it goes on to
/// its end when the caller's task ends, as [`blocking`] work does: the server
/// drops a request whose client is gone at the step it waits for. A panic in
/// `work` is passed on. None only when the runtime shuts down: the step that
/// runs then ends, and the next one does not begin.
async fn to_the_end<T: Send + 'static>(
    work: impl Future<Output = T> + Send + 'static,
) -> Option<T> {
    match tokio::spawn(work).await {
        Ok(done) => Some(done),
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(_) => None,
    }
}

/// Runs blocking work, SQLite and files, off the async workers.
/// What it asks of a tenant's catalog waits for it no longer than a request
/// may, counted from here (holds.rs).
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let until = std::time::Instant::now() + holds::PATIENCE;
    tokio::task::spawn_blocking(move || holds::waiting_until(until, work))
        .await
        .expect("blocking work does not panic")
}

/// An error answer: an RFC 9457 problem document with one type per error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Problem {
    Unauthorized,
    /// The key does not hold the scope the request needs; `None` for an MCP
    /// tool that no scope allows.
    Forbidden(Option<Scope>),
    /// The key is valid, and this listener serves the other kind of key.
    WrongListener,
    TooLarge,
    /// `too-large` for the memory that the values of the JSON would take.
    TooManyValues,
    /// `too-large` for a message that takes more memory than its tenant may
    /// ever hold (`limits.body_memory`), so that it is not sent again.
    PastTheRoom,
    Timeout,
    BadBody,
    Unavailable,
    /// `unavailable` while the server is without its lock on the catalog
    /// database, so that a command may be changing what is there.
    LockLost,
    AuditFailed,
    UnsupportedMediaType,
    /// The key's secret is right and the key is past its expiry.
    KeyExpired,
    /// The request carries both a key and the session cookie.
    KeyAndSession,
    /// A route of a session was asked with no cookie, or with one that
    /// names no live session.
    NoSession,
    /// A request by session does not come from the listener's public
    /// origin, or the listener has none.
    BadOrigin,
    /// A request by session has no CSRF token, or not the session's.
    BadCsrf,
    /// A uuid in the path is not in RFC 9562 text form.
    BadPathUuid,
    /// A version in the path is not a version id.
    BadPathVersion,
    /// A replacement came without `If-Match`.
    PreconditionRequired,
    /// The body's uuid is not the one in the path.
    PathUuidMismatch,
    /// Format refused the body.
    Invalid(Invalid),
    /// An admin body is not one the route takes.
    InvalidBody,
    /// The query is not one the route takes.
    BadQuery,
    /// No key has the id.
    UnknownKey,
    /// Store refused or failed the request.
    Store(StoreError),
    /// Tenants refused or failed the request.
    Tenant(TenantError),
    /// An MCP key made more tool calls than its allowance for this second.
    RateLimited,
    /// A key, or its tenant, past its rate of `[limits.rate]`: which, and
    /// the wait until a request would be taken.
    Rated(crate::limits::Refused),
    /// The server, or the tenant on it, holds as many bytes of bodies as it
    /// may (`limits.body_memory`).
    NoRoom,
    /// As many MCP tool calls are running as the server allows.
    AtCapacity,
    /// No MCP tool has the name called.
    UnknownTool,
    /// An MCP tool call's arguments do not fit the tool.
    InvalidArguments,
    /// The key or its tenant made its searches for this minute.
    SearchLimited,
    /// The server's searches, or the tenant's one, are running.
    SearchBusy,
    /// A read of a vCon of a tenant that requires consent has no
    /// `Purpose` header, or a header that is not one token (also refused
    /// when the tenant does not require consent).
    PurposeRequired,
    /// A read of a vCon of a tenant that requires consent finds no
    /// consent in force: no record, a revoked one, or an expired one.
    ConsentRequired,
    /// The consent record does not list the read's purpose.
    PurposeNotAllowed,
    /// The consent record's scope does not allow the view read.
    ConsentScope,
    /// The vCon is under a legal hold, which refuses an erasure of part of
    /// it.
    UnderHold,
    /// The vCon's current version has no party at the index.
    PartyNotFound,
    /// A dialog, analysis or attachment an erasure would touch is shared
    /// with another party (the answer lists them).
    PartyShared,
    /// The vCon cannot be rewritten: it is not one JSON object, or has an
    /// `amended` member.
    ErasureUnsupported,
    /// No route serves the path: no route has it, the console has no such
    /// file, or the route is search while search is off.
    NoRoute,
    /// A route has the path and does not take the method.
    MethodNotAllowed,
}

/// Why Format refused a body, one problem type each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Invalid {
    BadGzip,
    NotJson,
    DuplicateMember,
    AmbiguousForm,
    NoForm,
    MissingUuid,
    BadUuid,
    MissingCreatedAt,
    BadPayload,
    UuidMismatch,
    BadCritical,
    UnsupportedExtension,
    TooDeep,
    BadJws,
    /// `bad-jws` for the number of signatures, which it holds.
    TooManySignatures(usize),
    BadJwe,
    /// `bad-jwe` for the number of recipients, which it holds.
    TooManyRecipients(usize),
    MissingAlgorithm,
    AlgNone,
    RepeatedHeaderParameter,
    MissingChain,
    BadChain,
    /// No signature of a signed vCon verifies with a trusted key, and the
    /// server is set to require one (`signatures.require`): why not.
    BadSignature(crate::signature::Failure),
    /// The vCon is not signed, and the server is set to take signed ones
    /// alone (`signatures.refuse_unsigned`).
    Unsigned,
    /// The tenant's setting `analysis_sources` is `require`, and an
    /// `analysis` entry of the vCon has no usable `dialog` or `vendor`.
    UnsourcedAnalysis,
    /// The tenant's setting `voice_metadata` is `require`, and an audio
    /// `recording` dialog has no usable `voice_signal` with a `codec` and a
    /// `sampling_rate_hz`.
    UnspecifiedVoice,
    /// The vCon is encrypted, and the tenant's setting `encrypted_vcons`
    /// is `refuse`, or is `auto` while the checks named, which cannot run
    /// on it, are in force; an explicit `refuse` names none.
    EncryptedRefused(Unchecked),
    /// The tenant's setting `url_fetch` is `require`, and a file the vCon
    /// refers to was not fetched.
    Unfetched(Unfetched),
    /// The vCon is encrypted, the operator gave its tenant a decryption
    /// key, and the key does not open it.
    Undecryptable(vcon::decrypt::DecryptError),
    /// The vCon breaks a rule of the version of the syntax its `vcon`
    /// member names (`vcon::rules`), other than the ones named above.
    Rule(Broken),
    /// A refusal from the vcon crate that this server does not name.
    Other,
}

/// A rule of its version that a vCon breaks, and where. Nothing in it is
/// the vCon's own text: the rule's id and kind are the vcon crate's, and
/// the place is a JSON Pointer of member names its draft defines and of
/// array indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Broken {
    kind: vcon::rules::Kind,
    rule: &'static str,
    version: vcon::rules::Version,
    at: vcon::rules::Location,
}

impl Invalid {
    /// The refusal for the rule `rule` of `version`, of the kind `kind`,
    /// broken at `at`. The five kinds this server named before it checked
    /// every rule keep their problem types.
    fn broken(
        kind: vcon::rules::Kind,
        rule: &'static str,
        version: vcon::rules::Version,
        at: vcon::rules::Location,
    ) -> Invalid {
        use vcon::rules::Kind;
        match kind {
            Kind::MissingUuid => Invalid::MissingUuid,
            Kind::BadUuid => Invalid::BadUuid,
            Kind::MissingCreatedAt => Invalid::MissingCreatedAt,
            Kind::BadCritical => Invalid::BadCritical,
            Kind::UnsupportedExtension => Invalid::UnsupportedExtension,
            kind => Invalid::Rule(Broken {
                kind,
                rule,
                version,
                at,
            }),
        }
    }
}

/// The problem for an encrypted vCon its tenant's key did not open, or
/// whose vCon inside is refused.
pub(crate) fn undecrypted(refused: vcon::decrypt::OpenError) -> Problem {
    match refused {
        vcon::decrypt::OpenError::Decrypt(why) => Problem::Invalid(Invalid::Undecryptable(why)),
        vcon::decrypt::OpenError::Rejected(r) => rejected(&r),
        // A refusal a later vcon release adds, as in `rejected`.
        _ => Problem::Invalid(Invalid::Other),
    }
}

/// The problem for Format's refusal. Inflating past the limit is a body
/// too large; the others are unprocessable. No problem repeats the body,
/// so unsupported extensions are not named.
pub(crate) fn rejected(rejection: &Rejection) -> Problem {
    Problem::Invalid(match rejection {
        Rejection::TooLarge => return Problem::TooLarge,
        Rejection::TooManyValues => return Problem::TooManyValues,
        Rejection::BadGzip => Invalid::BadGzip,
        Rejection::NotJson => Invalid::NotJson,
        Rejection::DuplicateKey => Invalid::DuplicateMember,
        Rejection::AmbiguousForm => Invalid::AmbiguousForm,
        Rejection::NoForm => Invalid::NoForm,
        Rejection::MissingUuid => Invalid::MissingUuid,
        Rejection::BadUuid => Invalid::BadUuid,
        Rejection::MissingCreatedAt => Invalid::MissingCreatedAt,
        Rejection::BadPayload => Invalid::BadPayload,
        Rejection::UuidMismatch => Invalid::UuidMismatch,
        Rejection::BadCritical => Invalid::BadCritical,
        Rejection::UnsupportedCritical(_) => Invalid::UnsupportedExtension,
        Rejection::TooDeep => Invalid::TooDeep,
        Rejection::BadJws => Invalid::BadJws,
        Rejection::TooManySignatures(count) => Invalid::TooManySignatures(*count),
        Rejection::BadJwe => Invalid::BadJwe,
        Rejection::TooManyRecipients(count) => Invalid::TooManyRecipients(*count),
        Rejection::MissingAlgorithm => Invalid::MissingAlgorithm,
        Rejection::AlgNone => Invalid::AlgNone,
        Rejection::RepeatedHeaderParameter => Invalid::RepeatedHeaderParameter,
        Rejection::MissingChain => Invalid::MissingChain,
        Rejection::BadChain => Invalid::BadChain,
        Rejection::Rule(broken) => {
            Invalid::broken(broken.kind, broken.rule, broken.version, broken.at)
        }
        // A refusal a later vcon release adds, before this server names it.
        // Every refusal there is today is named above, so no test reaches
        // this arm; the problem it answers with is tested on its own.
        _ => Invalid::Other,
    })
}

/// The name and title of Format's refusal, which the vcon crate holds, so
/// that a client that checks a vCon before it sends it says the same.
fn words(rejection: &Rejection) -> (&'static str, &'static str) {
    (rejection.slug(), rejection.title())
}

/// The problem for Store's refusal or failure.
fn failed(error: StoreError) -> Problem {
    Problem::Store(error)
}

impl Problem {
    pub(crate) fn status(self) -> StatusCode {
        match self {
            Problem::Unauthorized => StatusCode::UNAUTHORIZED,
            Problem::Forbidden(_) | Problem::WrongListener => StatusCode::FORBIDDEN,
            Problem::UnknownKey => StatusCode::NOT_FOUND,
            Problem::TooLarge | Problem::TooManyValues | Problem::PastTheRoom => {
                StatusCode::PAYLOAD_TOO_LARGE
            }
            Problem::Timeout => StatusCode::REQUEST_TIMEOUT,
            Problem::NoSession | Problem::KeyExpired => StatusCode::UNAUTHORIZED,
            Problem::BadOrigin | Problem::BadCsrf => StatusCode::FORBIDDEN,
            Problem::BadBody
            | Problem::BadPathUuid
            | Problem::BadPathVersion
            | Problem::BadQuery
            | Problem::KeyAndSession => StatusCode::BAD_REQUEST,
            Problem::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            Problem::PathUuidMismatch => StatusCode::UNPROCESSABLE_ENTITY,
            Problem::Unavailable
            | Problem::LockLost
            | Problem::AuditFailed
            | Problem::NoRoom
            | Problem::AtCapacity => StatusCode::SERVICE_UNAVAILABLE,
            Problem::RateLimited | Problem::Rated(_) => StatusCode::TOO_MANY_REQUESTS,
            Problem::UnknownTool => StatusCode::NOT_FOUND,
            Problem::InvalidArguments => StatusCode::UNPROCESSABLE_ENTITY,
            Problem::SearchLimited => StatusCode::TOO_MANY_REQUESTS,
            Problem::SearchBusy => StatusCode::SERVICE_UNAVAILABLE,
            Problem::PurposeRequired => StatusCode::BAD_REQUEST,
            Problem::ConsentRequired | Problem::PurposeNotAllowed | Problem::ConsentScope => {
                StatusCode::FORBIDDEN
            }
            Problem::UnderHold | Problem::PartyShared => StatusCode::CONFLICT,
            Problem::PartyNotFound => StatusCode::NOT_FOUND,
            Problem::ErasureUnsupported => StatusCode::UNPROCESSABLE_ENTITY,
            Problem::NoRoute => StatusCode::NOT_FOUND,
            Problem::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Problem::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Problem::Invalid(_) | Problem::InvalidBody => StatusCode::UNPROCESSABLE_ENTITY,
            Problem::Store(error) => match error {
                StoreError::Conflict | StoreError::NotDeleted | StoreError::Immutable => {
                    StatusCode::CONFLICT
                }
                StoreError::Gone => StatusCode::GONE,
                StoreError::NotFound => StatusCode::NOT_FOUND,
                StoreError::PreconditionFailed => StatusCode::PRECONDITION_FAILED,
                StoreError::BadCursor => StatusCode::BAD_REQUEST,
                StoreError::LimitReached
                | StoreError::AuditFailed
                | StoreError::Busy
                | StoreError::NoRoom => StatusCode::SERVICE_UNAVAILABLE,
                StoreError::Damaged | StoreError::Io => StatusCode::INTERNAL_SERVER_ERROR,
                StoreError::OverQuota(_) | StoreError::DirectoryFull => {
                    StatusCode::INSUFFICIENT_STORAGE
                }
            },
            Problem::Tenant(error) => match error {
                TenantError::NotFound => StatusCode::NOT_FOUND,
                TenantError::NameTaken | TenantError::HoldsVcons | TenantError::UnderHold => {
                    StatusCode::CONFLICT
                }
                TenantError::BadName
                | TenantError::BadLabel
                | TenantError::BadScopes
                | TenantError::BadExpiry
                | TenantError::BadSetting(_)
                | TenantError::BadLimit(_) => StatusCode::UNPROCESSABLE_ENTITY,
                TenantError::CliOnly => StatusCode::FORBIDDEN,
                TenantError::LimitReached
                | TenantError::AuditFailed
                | TenantError::RolledBack
                | TenantError::Busy
                | TenantError::Closing => StatusCode::SERVICE_UNAVAILABLE,
                TenantError::WrongKey
                | TenantError::NoFileBackup
                | TenantError::UnknownSchema(_)
                | TenantError::Io => StatusCode::INTERNAL_SERVER_ERROR,
            },
        }
    }

    /// The last part of its type URI, and its title.
    pub(crate) fn name(self) -> (&'static str, &'static str) {
        match self {
            Problem::Unauthorized => ("unauthorized", "A valid bearer key is needed"),
            Problem::Forbidden(_) => ("forbidden", "The key does not allow this"),
            Problem::WrongListener => (
                "wrong-listener",
                "This listener does not serve this kind of key",
            ),
            Problem::KeyAndSession => (
                "key-and-session",
                "The request carries both a key and a session cookie",
            ),
            Problem::NoSession => ("no-session", "A live session is needed"),
            Problem::KeyExpired => ("key-expired", "The key has expired"),
            Problem::BadOrigin => (
                "bad-origin",
                "The request does not come from this listener's own pages",
            ),
            Problem::BadCsrf => ("bad-csrf", "The session's CSRF token is missing or wrong"),
            Problem::TooLarge | Problem::TooManyValues | Problem::PastTheRoom => {
                words(&Rejection::TooLarge)
            }
            Problem::Timeout => ("timeout", "The body did not arrive in time"),
            Problem::BadBody => ("bad-body", "The body could not be read"),
            Problem::BadPathUuid => (
                "bad-path-uuid",
                "The path's uuid is not in RFC 9562 text form",
            ),
            Problem::BadPathVersion => {
                ("bad-path-version", "The path's version is not a version id")
            }
            Problem::PreconditionRequired => (
                "precondition-required",
                "If-Match must name the current version",
            ),
            Problem::PathUuidMismatch => (
                "path-uuid-mismatch",
                "The body's uuid is not the one in the path",
            ),
            Problem::Unavailable | Problem::LockLost | Problem::NoRoom => {
                ("unavailable", "The service cannot answer now")
            }
            Problem::AuditFailed => ("audit-failed", "The audit record could not be written"),
            Problem::UnsupportedMediaType => {
                ("unsupported-media-type", "This media type is not taken")
            }
            Problem::Invalid(invalid) => match invalid {
                Invalid::BadGzip => words(&Rejection::BadGzip),
                Invalid::NotJson => words(&Rejection::NotJson),
                Invalid::DuplicateMember => words(&Rejection::DuplicateKey),
                Invalid::AmbiguousForm => words(&Rejection::AmbiguousForm),
                Invalid::NoForm => words(&Rejection::NoForm),
                Invalid::MissingUuid => words(&Rejection::MissingUuid),
                Invalid::BadUuid => words(&Rejection::BadUuid),
                Invalid::MissingCreatedAt => words(&Rejection::MissingCreatedAt),
                Invalid::BadPayload => words(&Rejection::BadPayload),
                Invalid::UuidMismatch => words(&Rejection::UuidMismatch),
                Invalid::BadCritical => words(&Rejection::BadCritical),
                Invalid::UnsupportedExtension => words(&Rejection::UnsupportedCritical(Vec::new())),
                Invalid::TooDeep => words(&Rejection::TooDeep),
                Invalid::BadJws | Invalid::TooManySignatures(_) => words(&Rejection::BadJws),
                Invalid::BadJwe | Invalid::TooManyRecipients(_) => words(&Rejection::BadJwe),
                Invalid::MissingAlgorithm => words(&Rejection::MissingAlgorithm),
                Invalid::AlgNone => words(&Rejection::AlgNone),
                Invalid::RepeatedHeaderParameter => words(&Rejection::RepeatedHeaderParameter),
                Invalid::MissingChain => words(&Rejection::MissingChain),
                Invalid::BadChain => words(&Rejection::BadChain),
                Invalid::BadSignature(_) => ("bad-signature", "No signature is by a trusted key"),
                Invalid::Unsigned => ("unsigned", "The vCon is not signed"),
                Invalid::UnsourcedAnalysis => (
                    "analysis-unsourced",
                    "An analysis entry does not name its dialog and vendor",
                ),
                Invalid::UnspecifiedVoice => (
                    "voice-unspecified",
                    "An audio recording does not name its codec and sampling rate",
                ),
                Invalid::EncryptedRefused(_) => (
                    "encrypted-refused",
                    "The tenant does not store encrypted vCons",
                ),
                Invalid::Unfetched(_) => (
                    "url-unfetched",
                    "A file the vCon refers to could not be fetched",
                ),
                Invalid::Undecryptable(_) => (
                    "undecryptable",
                    "The tenant's key does not open the encrypted vCon",
                ),
                Invalid::Rule(broken) => (broken.kind.slug(), broken.kind.title()),
                Invalid::Other => ("not-a-vcon", "The body is not a vCon this server can read"),
            },
            Problem::Store(error) => match error {
                StoreError::Conflict => ("conflict", "Another vCon holds the uuid"),
                StoreError::Gone => ("gone", "The vCon was deleted or purged"),
                StoreError::NotFound => ("not-found", "No vCon has the uuid"),
                StoreError::NotDeleted => ("not-deleted", "The vCon is not deleted"),
                StoreError::PreconditionFailed => (
                    "precondition-failed",
                    "If-Match does not name the current version",
                ),
                StoreError::Immutable => {
                    ("immutable", "A signed or encrypted vCon is not replaced")
                }
                StoreError::LimitReached => ("limit-reached", "The tenant key must be rotated"),
                StoreError::Damaged => ("damaged", "A stored version is damaged"),
                StoreError::AuditFailed => {
                    ("audit-failed", "The audit record could not be written")
                }
                StoreError::Busy | StoreError::NoRoom => {
                    ("unavailable", "The service cannot answer now")
                }
                StoreError::BadCursor => ("bad-query", "The query is not one this route takes"),
                StoreError::Io => ("internal", "The server failed"),
                StoreError::DirectoryFull => (
                    "directory-full",
                    "The tenant's directory takes no more files",
                ),
                StoreError::OverQuota(_) => (
                    "quota-exceeded",
                    "The write would pass the tenant's storage quota",
                ),
            },
            Problem::BadQuery => ("bad-query", "The query is not one this route takes"),
            Problem::RateLimited | Problem::Rated(_) => {
                ("rate-limited", "Too many requests from this key or tenant")
            }
            Problem::AtCapacity => ("at-capacity", "Too many tool calls are running"),
            Problem::UnknownTool => ("unknown-tool", "No tool has the name"),
            Problem::InvalidArguments => ("invalid-arguments", "The arguments do not fit the tool"),
            Problem::SearchLimited => (
                "search-limited",
                "Too many searches from this key or tenant",
            ),
            Problem::SearchBusy => ("search-busy", "Too many searches are running"),
            Problem::PurposeRequired => (
                "purpose-required",
                "The Purpose header is missing, or is not one token",
            ),
            Problem::ConsentRequired => (
                "consent-required",
                "The vCon has no consent in force: no record, revoked or expired",
            ),
            Problem::PurposeNotAllowed => (
                "purpose-not-allowed",
                "The consent record does not list this purpose",
            ),
            Problem::ConsentScope => (
                "consent-scope",
                "The consent record's scope does not allow this view",
            ),
            Problem::UnderHold => ("under-hold", "A vCon of the tenant is under a legal hold"),
            Problem::PartyNotFound => (
                "party-not-found",
                "The vCon's current version has no party at this index",
            ),
            Problem::PartyShared => (
                "party-shared",
                "A part the erasure would touch is shared with another party",
            ),
            Problem::ErasureUnsupported => (
                "erasure-unsupported",
                "The vCon cannot be rewritten: it is amended or is not one JSON object",
            ),
            Problem::UnknownKey => ("unknown-key", "No key has the id"),
            Problem::NoRoute => ("no-route", "No route serves the path"),
            Problem::MethodNotAllowed => {
                ("method-not-allowed", "The route does not take the method")
            }
            Problem::InvalidBody
            | Problem::Tenant(TenantError::BadName | TenantError::BadLabel) => {
                ("invalid-body", "The body is not one this route takes")
            }
            Problem::Tenant(error) => match error {
                TenantError::NotFound => ("unknown-tenant", "No tenant has the id"),
                TenantError::NameTaken => ("name-taken", "Another tenant has the name"),
                TenantError::HoldsVcons => (
                    "holds-vcons",
                    "The tenant holds vCons; removing them needs force",
                ),
                TenantError::UnderHold => {
                    ("under-hold", "A vCon of the tenant is under a legal hold")
                }
                TenantError::BadScopes => ("bad-scopes", "A tenant key cannot hold these scopes"),
                TenantError::BadExpiry => ("bad-expiry", "A key cannot have this expiry"),
                TenantError::BadSetting(_) => (
                    "bad-setting",
                    "A setting's name or value is not one a tenant may set",
                ),
                TenantError::BadLimit(_) => {
                    ("invalid-body", "The body is not one this route takes")
                }
                TenantError::CliOnly => ("forbidden", "The key does not allow this"),
                TenantError::LimitReached => ("master-key-limit", "The master key must be rotated"),
                TenantError::AuditFailed => {
                    ("audit-failed", "The audit record could not be written")
                }
                TenantError::RolledBack => (
                    "audit-rolled-back",
                    "The tenant's audit log is behind the server checkpoint",
                ),
                TenantError::Closing | TenantError::Busy => {
                    ("unavailable", "The service cannot answer now")
                }
                TenantError::BadName
                | TenantError::BadLabel
                | TenantError::WrongKey
                | TenantError::NoFileBackup
                | TenantError::UnknownSchema(_)
                | TenantError::Io => ("internal", "The server failed"),
            },
        }
    }
}

impl Problem {
    /// The problem document (RFC 9457): its type, title and status. The
    /// HTTP API answers it, and an MCP refusal carries it as its data.
    pub(crate) fn document(self) -> serde_json::Value {
        let (name, title) = self.name();
        let mut document = serde_json::json!({
            "type": format!("https://vcon-server.com/problems/{name}"),
            "title": title,
            "status": self.status().as_u16(),
        });
        if let Problem::Forbidden(Some(scope)) = self {
            // Both facts, since a key of the other kind may not hold the
            // scope at all. Which scope a route needs is public.
            let whose = if scope.of_operator() {
                "an operator's"
            } else {
                "a tenant's"
            };
            document["detail"] =
                format!("This needs {whose} key with the scope {}.", scope.name()).into();
        }
        if let Problem::Rated(refused) = self {
            document["limit"] = refused.limit.as_str().into();
            document["retry_after_ms"] = crate::limits::retry_after_ms(refused.wait).into();
        }
        if let Problem::NoRoom = self {
            document["detail"] = "The server holds as many bytes of bodies as it has room for, \
                                  in all or for this tenant. The same request can be sent again."
                .into();
        }
        if let Problem::LockLost = self {
            document["detail"] = "The server lost its lock on the catalog database and does \
                                  nothing until it has the lock again. The same request can be \
                                  sent again."
                .into();
        }
        if let Problem::PastTheRoom = self {
            document["detail"] = "The message would take more memory than its tenant may hold on \
                                  this server (limits.body_memory). Send a vCon this large to \
                                  POST /vcons."
                .into();
        }
        let counted = match self {
            Problem::TooManyValues => Rejection::TooManyValues.detail(),
            Problem::Invalid(Invalid::TooManySignatures(count)) => {
                Rejection::TooManySignatures(count).detail()
            }
            Problem::Invalid(Invalid::TooManyRecipients(count)) => {
                Rejection::TooManyRecipients(count).detail()
            }
            _ => None,
        };
        if let Some(detail) = counted {
            document["detail"] = detail.into();
        }
        if let Problem::Store(StoreError::OverQuota(over)) = self {
            document["limit"] = over.over.as_str().into();
            document["used"] = over.used.into();
            document["quota"] = over.quota.into();
        }
        if let Problem::Invalid(Invalid::EncryptedRefused(unchecked)) = self {
            let names = unchecked.names();
            document["detail"] = if names.is_empty() {
                "The tenant's setting encrypted_vcons is refuse.".to_owned()
            } else {
                format!(
                    "The server cannot read an encrypted vCon, so {} cannot be checked on it. \
                     To store it unchecked, set the tenant's setting encrypted_vcons to accept.",
                    names.join(" and ")
                )
            }
            .into();
            document["unchecked"] = names.into();
        }
        if let Problem::Invalid(Invalid::Rule(broken)) = self {
            document["rule"] = broken.rule.into();
            document["draft"] = broken.version.draft().into();
            document["pointer"] = broken.at.to_string().into();
            if let Some(text) = vcon::rules::stated(broken.version, broken.rule) {
                document["detail"] = text.into();
            }
        }
        if let Problem::Invalid(Invalid::BadSignature(why)) = self {
            document["detail"] =
                format!("The server requires a signature by a key it trusts: {why}.").into();
        }
        if let Problem::Invalid(Invalid::Unsigned) = self {
            document["detail"] = "The server stores only vCons that a key it trusts has \
                                  signed, and this one has no signature."
                .into();
        }
        if let Problem::Invalid(Invalid::Undecryptable(why)) = self {
            document["detail"] = format!(
                "The operator gave the tenant a decryption key, and the encrypted vCon was \
                 not opened with it: {why}."
            )
            .into();
        }
        if let Problem::Invalid(Invalid::Unfetched(unfetched)) = self {
            document["pointer"] = unfetched.at.to_string().into();
            document["detail"] = format!(
                "The tenant's setting url_fetch is require, and the file at this url was not \
                 fetched: {}.",
                unfetched.why
            )
            .into();
        }
        document
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let (status, body) = (self.status(), self.document());
        let mut answer = (
            status,
            [(CONTENT_TYPE, "application/problem+json")],
            body.to_string(),
        )
            .into_response();
        // A 401 names what the route takes: a key, or a session.
        let challenge = match self {
            Problem::Unauthorized | Problem::KeyExpired => Some("Bearer"),
            Problem::NoSession => Some("Session"),
            _ => None,
        };
        if let Some(challenge) = challenge {
            answer
                .headers_mut()
                .insert(WWW_AUTHENTICATE, HeaderValue::from_static(challenge));
        }
        let retry_after = match self {
            Problem::Rated(refused) => Some(crate::limits::retry_after_seconds(refused.wait)),
            Problem::Store(StoreError::Busy)
            | Problem::Tenant(TenantError::Busy)
            | Problem::LockLost => Some(holds::RETRY_AFTER),
            // Many are refused at once here. They come back spread over some
            // seconds, or they would meet and be refused again.
            Problem::NoRoom => {
                let [byte] = crate::crypto::random_bytes::<1>();
                Some(holds::RETRY_AFTER + u64::from(byte % 6))
            }
            _ => None,
        };
        if let Some(seconds) = retry_after {
            answer
                .headers_mut()
                .insert(RETRY_AFTER, HeaderValue::from(seconds));
        }
        answer
    }
}

/// Why the TLS configuration could not be made.
#[derive(Debug)]
pub enum TlsError {
    /// The certificate file could not be read, or holds no certificate. The
    /// text names the configuration key, the file and the kind of fault,
    /// and nothing of what is in the file.
    Certificate(String),
    /// The key file is not PEM, or holds no key; the text is as that of
    /// `Certificate`.
    Key(String),
    /// The key file breaks the secret-file rule or cannot be opened; the
    /// text names the configuration key, the file and the fix.
    KeyFile(String),
    /// rustls refused the pair, for instance a key that is not the
    /// certificate's.
    Refused(rustls::Error),
    /// The TLS profile (`tls.profile`) does not allow the certificate or
    /// key; the text names the requirement it fails.
    Profile(String),
    /// Two keys that are not one for ML-DSA and a classical one, each with
    /// its certificate; the text says why.
    Pairs(String),
}

/// The server's TLS configuration, of the default profile, from a PEM
/// certificate chain and a PEM private key, the files `tls.cert` and
/// `tls.key` name.
pub fn tls_config(certificate: &Path, key: &Path) -> Result<Arc<ServerConfig>, TlsError> {
    tls_config_named(certificate, key, "tls.key", crate::tls::Profile::default())
}

/// [`tls_config`], of the TLS profile `profile`, for a key file that the
/// configuration key `named` names, so a refusal of the file says which key
/// to look at.
pub fn tls_config_named(
    certificate: &Path,
    key: &Path,
    named: &str,
    profile: crate::tls::Profile,
) -> Result<Arc<ServerConfig>, TlsError> {
    listener_tls(certificate, key, named, profile).map(|tls| Arc::new(tls.config))
}

/// [`tls_config_named`], with the certificates it serves.
pub(crate) fn listener_tls(
    certificate: &Path,
    key: &Path,
    named: &str,
    profile: crate::tls::Profile,
) -> Result<crate::tls::Listening, TlsError> {
    let refused = |why: &str| {
        let named = named.strip_suffix("key").unwrap_or(named);
        TlsError::Certificate(format!("{named}cert {}: {why}", certificate.display()))
    };
    let pem = std::fs::read(certificate).map_err(|e| refused(&e.to_string()))?;
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&pem)
        .collect::<Result<_, _>>()
        .map_err(|_| refused(crate::tls::NOT_PEM))?;
    if chain.is_empty() {
        return Err(refused("the file holds no certificate"));
    }
    let bytes = crate::secret_file::read(key, named).map_err(TlsError::KeyFile)?;
    let refused = |why: &str| TlsError::Key(format!("{named} {}: {why}", key.display()));
    let keys: Vec<PrivateKeyDer<'static>> = PrivateKeyDer::pem_slice_iter(&bytes)
        .collect::<Result<_, _>>()
        .map_err(|_| refused(crate::tls::NOT_PEM))?;
    if keys.is_empty() {
        return Err(refused("the file holds no private key"));
    }
    let mut tls = profile.server_config(chain, keys).map_err(|e| match e {
        crate::tls::Refusal::Profile(why) => TlsError::Profile(why),
        crate::tls::Refusal::Pairs(why) => TlsError::Pairs(why),
        crate::tls::Refusal::Rustls(e) => TlsError::Refused(e),
    })?;
    tls.config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(tls)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::net::SocketAddr;
    use std::path::PathBuf;

    use axum::routing::get;
    use tokio::net::TcpListener;

    use super::*;

    /// A self-signed certificate for localhost and its key, as PEM files.
    struct Certificate {
        _dir: tempfile::TempDir,
        cert: PathBuf,
        key: PathBuf,
        pem: String,
    }

    fn certificate() -> Certificate {
        let dir = tempfile::tempdir().expect("temp dir");
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
            .expect("a certificate");
        let pem = made.cert.pem();
        let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
        std::fs::write(&cert, &pem).expect("write");
        std::fs::write(&key, made.signing_key.serialize_pem()).expect("write");
        std::fs::set_permissions(
            &key,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
        )
        .expect("chmod 0600");
        Certificate {
            _dir: dir,
            cert,
            key,
            pem,
        }
    }

    fn client(c: &Certificate, addr: SocketAddr) -> reqwest::Client {
        reqwest::Client::builder()
            .tls_certs_only([reqwest::Certificate::from_pem(c.pem.as_bytes()).expect("pem")])
            .resolve("localhost", addr)
            .no_proxy()
            .build()
            .expect("a client")
    }

    #[tokio::test]
    async fn the_listener_speaks_tls_only() {
        let c = certificate();
        let tls = tls_config(&c.cert, &c.key).expect("loads");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let app = Router::new().route("/ping", get(|| async { "pong" }));
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(serve(listener, tls, app, async {
            stopped.await.ok();
        }));
        let plain = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("a client")
            .get(format!("http://{addr}/ping"))
            .send()
            .await;
        assert!(plain.is_err(), "plain HTTP is not served: {plain:?}");
        let answer = client(&c, addr)
            .get(format!("https://localhost:{}/ping", addr.port()))
            .send()
            .await
            .expect("TLS is served, after a plain-HTTP attempt too");
        assert_eq!(answer.status(), 200);
        assert_eq!(answer.version(), reqwest::Version::HTTP_2, "h2 by ALPN");
        assert_eq!(answer.text().await.expect("body"), "pong");
        stop.send(()).expect("stop");
        server.await.expect("joins").expect("serves");
    }

    #[test]
    fn a_missing_or_unusable_certificate_or_key_is_refused() {
        let c = certificate();
        let other = certificate();
        let dir = tempfile::tempdir().expect("temp dir");
        let (missing, empty) = (dir.path().join("missing"), dir.path().join("empty"));
        std::fs::write(&empty, "").expect("write");
        std::fs::set_permissions(
            &empty,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
        )
        .expect("chmod 0600");
        for (file, why) in [
            (&missing, "No such file"),
            (&empty, "the file holds no certificate"),
        ] {
            assert!(
                matches!(tls_config(file, &c.key), Err(TlsError::Certificate(t)) if t.starts_with(&format!("tls.cert {}: {why}", file.display()))),
                "the file and why: {why}"
            );
        }
        assert!(
            matches!(tls_config(&c.cert, &missing), Err(TlsError::KeyFile(t)) if t.starts_with(&format!("tls.key {}: No such file", missing.display()))),
            "a missing key file is named with the key and the path"
        );
        assert!(
            matches!(tls_config(&c.cert, &empty), Err(TlsError::Key(t)) if t == format!("tls.key {}: the file holds no private key", empty.display())),
            "the key file and why"
        );
        assert!(matches!(
            tls_config(&c.cert, &other.key),
            Err(TlsError::Refused(_))
        ));
        assert!(tls_config(&c.cert, &c.key).is_ok());
    }

    pub(crate) mod pipeline {
        use std::net::SocketAddr;

        use serde_json::Value;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        use super::*;
        use crate::access::{Scope, Scopes};
        use crate::audit::Actor;
        use crate::clock::Clock;
        use crate::envelope::Key;
        use crate::fs::OsFs;
        use crate::ids::TenantId;

        pub(crate) const LIMIT: usize = 64 * 1024;

        /// The time every test server starts at.
        pub(crate) const START: time::OffsetDateTime =
            time::macros::datetime!(2026-10-23 12:00 UTC);

        /// The test servers' clock. It starts at START, and each reading
        /// moves it on by a microsecond, so times read one after another are
        /// in order and differ, as on a real clock, but no answer depends on
        /// when a test runs. A test may set it.
        pub(crate) struct TestClock(std::sync::Mutex<time::OffsetDateTime>);

        impl TestClock {
            pub(crate) fn set(&self, now: time::OffsetDateTime) {
                *self.0.lock().expect("clock") = now;
            }
        }

        impl Clock for TestClock {
            fn now(&self) -> time::OffsetDateTime {
                let mut next = self.0.lock().expect("clock");
                let now = *next;
                *next += time::Duration::MICROSECOND;
                now
            }
        }

        /// A server with one tenant, on a free port. Its registry and stores
        /// read the time from `clock`.
        pub(crate) struct Server {
            _dir: tempfile::TempDir,
            certificate: Certificate,
            addr: SocketAddr,
            pub(crate) clock: Arc<TestClock>,
            pub(crate) tenants: Arc<Tenants>,
            pub(crate) app: Arc<App>,
            pub(crate) tenant: TenantId,
            stop: Option<tokio::sync::oneshot::Sender<()>>,
        }

        impl Drop for Server {
            fn drop(&mut self) {
                if let Some(stop) = self.stop.take() {
                    let _ = stop.send(());
                }
            }
        }

        pub(crate) async fn server() -> Server {
            server_with(&[]).await
        }

        /// A server that supports the must_support extensions named.
        pub(crate) async fn server_with(supported: &[&str]) -> Server {
            server_from(supported, Retention::Years(7)).await
        }

        /// A server whose tenants that set no retention period keep
        /// vCons for `default`.
        pub(crate) async fn server_keeping(default: Retention) -> Server {
            server_from(&[], default).await
        }

        /// A server whose listener is of `plane`.
        pub(crate) async fn server_on(plane: Plane) -> Server {
            server_of(&[], Retention::Years(7), plane).await
        }

        async fn server_from(supported: &[&str], retention_default: Retention) -> Server {
            server_of(supported, retention_default, Plane::Both).await
        }

        async fn server_of(
            supported: &[&str],
            retention_default: Retention,
            plane: Plane,
        ) -> Server {
            server_built(supported, retention_default, plane, ReportLimits::DEFAULT).await
        }

        /// A server that takes the reports `reports` allows.
        pub(crate) async fn server_limiting(reports: ReportLimits) -> Server {
            server_built(&[], Retention::Years(7), Plane::Both, reports).await
        }

        /// A server whose listener has no public origin, so it serves no
        /// session.
        pub(crate) async fn server_without_origin() -> Server {
            let reports = ReportLimits::DEFAULT;
            server_made(&[], Retention::Years(7), Plane::Both, reports, false).await
        }

        /// A server under the request rates `rates`, on a gate whose clock
        /// stands still until a test moves it (`app.rates.advance`).
        pub(crate) async fn server_rating(rates: crate::config::RateLimits) -> Server {
            let reports = ReportLimits::DEFAULT;
            server_rated(&[], Retention::Years(7), Plane::Both, reports, true, rates).await
        }

        /// The fetcher of a server whose `[url_fetch]` lists no host.
        pub(crate) fn no_fetch() -> crate::fetch::Fetcher {
            crate::fetch::Fetcher::new(
                crate::fetch::Settings::default(),
                crate::tls::Profile::Hybrid,
            )
            .expect("a client")
        }

        /// A server that fetches the files of a vCon with `fetcher`.
        pub(crate) async fn server_fetching(fetcher: crate::fetch::Fetcher) -> Server {
            server_rated_searching(
                &[],
                Retention::Years(7),
                Plane::Both,
                ReportLimits::DEFAULT,
                true,
                crate::config::RateLimits::default(),
                searching(),
                Default::default(),
                fetcher,
                Default::default(),
            )
            .await
        }

        /// A server supporting the critical extensions `supported` that
        /// opens the tenant's encrypted vCons with `key`.
        pub(crate) async fn server_decrypting(
            supported: &[&str],
            key: vcon::decrypt::RsaOaepKey,
        ) -> Server {
            server_rated_searching(
                supported,
                Retention::Years(7),
                Plane::Both,
                ReportLimits::DEFAULT,
                true,
                crate::config::RateLimits::default(),
                searching(),
                Default::default(),
                no_fetch(),
                Some(key),
            )
            .await
        }

        /// A server under the signature policy `signatures`.
        pub(crate) async fn server_signing(signatures: crate::signature::Policy) -> Server {
            server_rated_searching(
                &[],
                Retention::Years(7),
                Plane::Both,
                ReportLimits::DEFAULT,
                true,
                crate::config::RateLimits::default(),
                searching(),
                signatures,
                no_fetch(),
                Default::default(),
            )
            .await
        }

        /// A server under the storage quota `quota`.
        pub(crate) async fn server_quota(quota: crate::limits::Quota) -> Server {
            let s = server_made(
                &[],
                Retention::Years(7),
                Plane::Both,
                ReportLimits::DEFAULT,
                true,
            )
            .await;
            s.app.quotas.set_default(quota);
            s
        }

        async fn server_built(
            supported: &[&str],
            retention_default: Retention,
            plane: Plane,
            reports: ReportLimits,
        ) -> Server {
            server_made(supported, retention_default, plane, reports, true).await
        }

        /// A server whose search `search` sets; every other maker here
        /// turns search on with its default bounds.
        pub(crate) async fn server_searching(search: crate::search::Settings) -> Server {
            let reports = ReportLimits::DEFAULT;
            let rates = crate::config::RateLimits::default();
            server_rated_searching(
                &[],
                Retention::Years(7),
                Plane::Both,
                reports,
                true,
                rates,
                search,
                Default::default(),
                no_fetch(),
                Default::default(),
            )
            .await
        }

        /// The server every other maker here makes. With `origin`, its
        /// public origin is the address its clients reach it at.
        async fn server_made(
            supported: &[&str],
            retention_default: Retention,
            plane: Plane,
            reports: ReportLimits,
            origin: bool,
        ) -> Server {
            let rates = crate::config::RateLimits::default();
            server_rated(supported, retention_default, plane, reports, origin, rates).await
        }

        /// Search on, with its default bounds: what every maker here but
        /// `server_searching` serves.
        fn searching() -> crate::search::Settings {
            crate::search::Settings {
                enabled: true,
                ..crate::search::Settings::DEFAULT
            }
        }

        /// The server every maker here but `server_searching` makes, under
        /// `rates`.
        async fn server_rated(
            supported: &[&str],
            retention_default: Retention,
            plane: Plane,
            reports: ReportLimits,
            origin: bool,
            rates: crate::config::RateLimits,
        ) -> Server {
            let search = searching();
            server_rated_searching(
                supported,
                retention_default,
                plane,
                reports,
                origin,
                rates,
                search,
                Default::default(),
                no_fetch(),
                Default::default(),
            )
            .await
        }

        /// The server every maker here makes, under `rates`, `search` and
        /// `signatures`.
        #[expect(
            clippy::too_many_arguments,
            reason = "a test server's settings, each one value"
        )]
        async fn server_rated_searching(
            supported: &[&str],
            retention_default: Retention,
            plane: Plane,
            reports: ReportLimits,
            origin: bool,
            rates: crate::config::RateLimits,
            search: crate::search::Settings,
            signatures: crate::signature::Policy,
            fetcher: crate::fetch::Fetcher,
            decryption: Option<vcon::decrypt::RsaOaepKey>,
        ) -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            let origin = origin.then(|| {
                crate::session::Origin::parse(&format!("https://localhost:{}", addr.port()))
                    .expect("an origin")
            });
            let dir = tempfile::tempdir().expect("temp dir");
            let clock = Arc::new(TestClock(std::sync::Mutex::new(START)));
            let tenants = Arc::new(
                Tenants::open(
                    dir.path(),
                    Key::generate().expect("master key"),
                    Arc::new(OsFs),
                    clock.clone(),
                )
                .expect("opens"),
            );
            let tenant = tenants.create(Actor::Cli, "acme", None).expect("a tenant");
            let app = Arc::new(App {
                tenants: tenants.clone(),
                limits: Limits {
                    body: LIMIT,
                    inflated: 1 << 20,
                    body_timeout: Duration::from_millis(300),
                },
                bodies: Arc::new(Bodies::new(4 * LIMIT, 2 * LIMIT)),
                supported: supported.iter().map(|s| (*s).to_owned()).collect(),
                signatures,
                retention_default,
                mcp: crate::mcp::Limits::DEFAULT,
                plane,
                reports: ReportGate::new(reports),
                rates: crate::limits::Gate::still(rates),
                quotas: crate::limits::Quotas::default(),
                origin,
                search: crate::search::Search {
                    settings: search,
                    gate: crate::search::Gate::default(),
                },
                persons: crate::person::Turns::default(),
                fetcher,
                decryption: decryption
                    .map(|key| crate::decryption::Keys::with(tenant, key))
                    .unwrap_or_default(),
                // Served where operator keys are, as serve.rs serves it.
                #[cfg(feature = "fleet")]
                inventory: (plane != Plane::Tenant).then(|| {
                    Arc::new(crate::inventory::Inventory::new(
                        crate::inventory::sample_facts(dir.path()),
                    ))
                }),
            });
            let certificate = certificate();
            let tls = tls_config(&certificate.cert, &certificate.key).expect("tls");
            let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
            tokio::spawn(serve(listener, tls, router(app.clone()), async {
                stopped.await.ok();
            }));
            Server {
                _dir: dir,
                certificate,
                addr,
                clock,
                tenants,
                app,
                tenant,
                stop: Some(stop),
            }
        }

        impl Server {
            pub(crate) fn dir(&self) -> &std::path::Path {
                self._dir.path()
            }

            /// Has the tenant take a vCon with no `vcon` member
            /// (`unversioned_vcons` at `accept`), as the examples of
            /// draft -04 and their signed form are written.
            pub(crate) fn take_unversioned(&self) {
                self.tenants
                    .set_settings(
                        Actor::Cli,
                        self.tenant,
                        &serde_json::json!({"unversioned_vcons": "accept"}),
                    )
                    .expect("a setting");
            }

            pub(crate) fn url(&self, path: &str) -> String {
                format!("https://localhost:{}{path}", self.addr.port())
            }

            pub(crate) fn client(&self) -> reqwest::Client {
                client(&self.certificate, self.addr)
            }

            /// A connection of its own through the TLS handshake, speaking
            /// HTTP/1.1, for a test that writes a request byte by byte.
            pub(crate) async fn tls_http1(
                &self,
            ) -> tokio_rustls::client::TlsStream<tokio::net::TcpStream> {
                self.tls_http1_on(crate::tls::provider()).await
            }

            /// [`Self::tls_http1`] on `provider`: a test client offering
            /// other key-exchange groups.
            pub(crate) async fn tls_http1_on(
                &self,
                provider: Arc<rustls::crypto::CryptoProvider>,
            ) -> tokio_rustls::client::TlsStream<tokio::net::TcpStream> {
                let mut roots = rustls::RootCertStore::empty();
                for cert in rustls::pki_types::CertificateDer::pem_slice_iter(
                    self.certificate.pem.as_bytes(),
                ) {
                    roots.add(cert.expect("pem")).expect("a root");
                }
                let mut config = rustls::ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()
                    .expect("versions")
                    .with_root_certificates(roots)
                    .with_no_client_auth();
                config.alpn_protocols = vec![b"http/1.1".to_vec()];
                let tcp = tokio::net::TcpStream::connect(self.addr)
                    .await
                    .expect("connects");
                tokio_rustls::TlsConnector::from(Arc::new(config))
                    .connect("localhost".try_into().expect("name"), tcp)
                    .await
                    .expect("handshake")
            }

            /// [`Self::client`], which speaks HTTP/1.1 only.
            pub(crate) fn client_http1(&self) -> reqwest::Client {
                let pem = self.certificate.pem.as_bytes();
                reqwest::Client::builder()
                    .tls_certs_only([reqwest::Certificate::from_pem(pem).expect("pem")])
                    .resolve("localhost", self.addr)
                    .no_proxy()
                    .http1_only()
                    .build()
                    .expect("a client")
            }

            /// A client that shows a redirect instead of following it.
            pub(crate) fn client_not_following(&self) -> reqwest::Client {
                let pem = self.certificate.pem.as_bytes();
                reqwest::Client::builder()
                    .tls_certs_only([reqwest::Certificate::from_pem(pem).expect("pem")])
                    .resolve("localhost", self.addr)
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .build()
                    .expect("a client")
            }

            pub(crate) fn key(&self, scopes: &[Scope]) -> String {
                self.tenants
                    .create_key(Actor::Cli, Some(self.tenant), Scopes::of(scopes), "test")
                    .expect("a key")
                    .token
            }

            pub(crate) fn tenant_log(&self, action: &str) -> Vec<Value> {
                let store = self.tenants.store(self.tenant).expect("its store");
                store
                    .records()
                    .into_iter()
                    .filter(|r| r["action"] == action)
                    .collect()
            }

            /// Sends a POST /vcons over HTTP/1.1 with a chunked body: the
            /// chunks given, and then, unless `finish`, nothing more while
            /// the connection stays open. Returns the status line.
            async fn chunked(&self, token: &str, chunks: &[usize], finish: bool) -> String {
                let mut body = String::new();
                for &size in chunks {
                    body.push_str(&format!("{size:x}\r\n{}\r\n", "x".repeat(size)));
                }
                if finish {
                    body.push_str("0\r\n\r\n");
                }
                self.raw(token, "transfer-encoding: chunked", body.as_bytes())
                    .await
            }

            /// Sends a POST /vcons over HTTP/1.1 with one header of the
            /// caller's and the bytes given, keeping the connection open.
            /// Returns the status line.
            async fn raw(&self, token: &str, header: &str, body: &[u8]) -> String {
                let head = format!(
                    "POST /vcons HTTP/1.1\r\nhost: localhost\r\nauthorization: Bearer {token}\r\n\
                     content-type: application/vcon\r\n{header}\r\n\r\n"
                );
                self.raw_request(&head, body).await
            }

            /// Sends a request head as written, then the bytes given, over
            /// HTTP/1.1, keeping the connection open. Returns the status
            /// line.
            pub(crate) async fn raw_request(&self, head: &str, body: &[u8]) -> String {
                let mut roots = rustls::RootCertStore::empty();
                for cert in CertificateDer::pem_slice_iter(self.certificate.pem.as_bytes()) {
                    roots.add(cert.expect("pem")).expect("a root");
                }
                let provider = crate::tls::provider();
                let mut config = rustls::ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()
                    .expect("versions")
                    .with_root_certificates(roots)
                    .with_no_client_auth();
                config.alpn_protocols = vec![b"http/1.1".to_vec()];
                let tcp = tokio::net::TcpStream::connect(self.addr)
                    .await
                    .expect("connect");
                let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config))
                    .connect("localhost".try_into().expect("name"), tcp)
                    .await
                    .expect("handshake");
                tls.write_all(head.as_bytes()).await.expect("head");
                // The server may answer and stop reading before all is sent.
                let _ = tls.write_all(body).await;
                let mut answer = vec![0; 4096];
                let read = tokio::time::timeout(Duration::from_secs(10), tls.read(&mut answer))
                    .await
                    .expect("an answer while the body is still open")
                    .expect("read");
                let answer = String::from_utf8_lossy(&answer[..read]).into_owned();
                answer.lines().next().unwrap_or_default().to_owned()
            }
        }

        async fn post(s: &Server, token: Option<&str>, body: Vec<u8>) -> reqwest::Response {
            let mut request = s
                .client()
                .post(s.url("/vcons"))
                .header("content-type", "application/vcon")
                .body(body);
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            request.send().await.expect("an answer")
        }

        /// Checks the answer is a problem document for its status, and
        /// returns its type's last part.
        pub(crate) async fn problem(answer: reqwest::Response) -> String {
            assert_eq!(
                answer.headers()["content-type"],
                "application/problem+json",
                "{answer:?}"
            );
            let status = answer.status().as_u16();
            let body: Value =
                serde_json::from_str(&answer.text().await.expect("text")).expect("JSON");
            assert_eq!(body["status"], status);
            assert!(body["title"].as_str().is_some_and(|t| !t.is_empty()));
            body["type"]
                .as_str()
                .and_then(|t| t.strip_prefix("https://vcon-server.com/problems/"))
                .expect("a type under the server's domain")
                .to_owned()
        }

        #[tokio::test]
        async fn a_request_without_a_valid_key_is_unauthorized() {
            let s = server().await;
            for token in [None, Some("vcs_nonsense")] {
                let answer = post(&s, token, b"{}".to_vec()).await;
                let sent = if token.is_some() {
                    "a bad key"
                } else {
                    "no key"
                };
                assert_eq!(answer.status(), 401, "{sent}");
                assert_eq!(answer.headers()["www-authenticate"], "Bearer");
                assert_eq!(problem(answer).await, "unauthorized");
            }
        }

        #[tokio::test]
        async fn a_key_table_that_cannot_be_read_makes_the_service_unavailable() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            s.tenants
                .conn_for_test()
                .execute_batch("ALTER TABLE api_key RENAME TO gone")
                .expect("lose the table");
            let answer = post(&s, Some(&writer), b"{}".to_vec()).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "unavailable");
        }

        #[tokio::test]
        async fn a_refusal_that_cannot_be_recorded_answers_that_the_audit_failed() {
            let s = server().await;
            let reader = s.key(&[Scope::Read]);
            s.tenants.store(s.tenant).expect("its store").break_audit();
            let answer = post(&s, Some(&reader), b"{}".to_vec()).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");

            let operator = s
                .tenants
                .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
                .expect("made")
                .token;
            s.tenants.break_audit();
            let answer = post(&s, Some(&operator), b"{}".to_vec()).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");
        }

        #[tokio::test]
        async fn a_key_without_the_scope_is_forbidden_and_recorded() {
            let s = server().await;
            let reader = s.key(&[Scope::Read]);
            let answer = post(&s, Some(&reader), b"{}".to_vec()).await;
            assert_eq!(answer.status(), 403);
            assert_eq!(problem(answer).await, "forbidden");
            let refused = s.tenant_log("create");
            assert_eq!(refused.len(), 1);
            assert_eq!(refused[0]["status"], 403);

            let operator = s
                .tenants
                .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
                .expect("made")
                .token;
            let answer = post(&s, Some(&operator), b"{}".to_vec()).await;
            assert_eq!(answer.status(), 403);
            let admin: Vec<Value> = s
                .tenants
                .admin_records()
                .into_iter()
                .filter(|r| r["action"] == "create")
                .collect();
            assert_eq!(admin.len(), 1, "an operator's refusal is in the admin log");
            assert_eq!(admin[0]["status"], 403);
        }

        /// The scope that each request needs, and the kind of key that can
        /// hold it, whichever of the two the key lacks.
        #[tokio::test]
        async fn a_forbidden_request_is_told_the_scope_and_the_kind_of_key() {
            use reqwest::Method;
            use serde_json::json;
            let s = server().await;
            let auditor = s.key(&[Scope::Audit]);
            let reader = s.key(&[Scope::Read]);
            let operator = s
                .tenants
                .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
                .expect("made")
                .token;
            let uuid = "/vcons/01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
            let legal = format!("/legal{uuid}/versions");
            for (key, method, path, needs) in [
                (
                    &reader,
                    Method::POST,
                    "/vcons",
                    "a tenant's key with the scope write",
                ),
                (
                    &auditor,
                    Method::GET,
                    "/vcons",
                    "a tenant's key with the scope read",
                ),
                (
                    &operator,
                    Method::GET,
                    "/vcons",
                    "a tenant's key with the scope read",
                ),
                (
                    &reader,
                    Method::DELETE,
                    uuid,
                    "a tenant's key with the scope delete",
                ),
                (
                    &reader,
                    Method::GET,
                    legal.as_str(),
                    "a tenant's key with the scope legal",
                ),
                (
                    &reader,
                    Method::GET,
                    "/audit",
                    "a tenant's key with the scope audit",
                ),
                (
                    &reader,
                    Method::GET,
                    "/tenant/settings",
                    "a tenant's key with the scope tenant_admin",
                ),
                (
                    &reader,
                    Method::GET,
                    "/admin/tenants",
                    "an operator's key with the scope admin",
                ),
                (
                    &operator,
                    Method::GET,
                    "/metrics",
                    "an operator's key with the scope metrics",
                ),
            ] {
                let answer = s
                    .client()
                    .request(method.clone(), s.url(path))
                    .bearer_auth(key)
                    .send()
                    .await
                    .expect("an answer");
                assert_eq!(answer.status(), 403, "{method} {path}");
                let body: Value =
                    serde_json::from_str(&answer.text().await.expect("text")).expect("JSON");
                assert_eq!(
                    body,
                    json!({
                        "type": "https://vcon-server.com/problems/forbidden",
                        "title": "The key does not allow this",
                        "status": 403,
                        "detail": format!("This needs {needs}."),
                    }),
                    "{method} {path}"
                );
            }
        }

        #[tokio::test]
        async fn a_closing_tenant_is_unavailable() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            s.tenants.close(s.tenant);
            let answer = post(&s, Some(&writer), b"{}".to_vec()).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "unavailable");
        }

        #[tokio::test]
        async fn a_declared_length_over_the_limit_is_refused_at_once() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let answer = post(&s, Some(&writer), vec![b'x'; LIMIT + 1]).await;
            assert_eq!(answer.status(), 413);
            assert_eq!(problem(answer).await, "too-large");
            assert_eq!(s.tenant_log("create")[0]["status"], 413);
            let declared = format!("content-length: {}", LIMIT + 1);
            assert_eq!(
                s.raw(&writer, &declared, b"").await,
                "HTTP/1.1 413 Payload Too Large",
                "refused on the declared length, with no byte of the body sent"
            );
        }

        #[tokio::test]
        async fn a_body_over_the_limit_is_refused_before_it_is_read_in_full() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let status = s.chunked(&writer, &[LIMIT / 2, LIMIT / 2 + 1], false).await;
            assert_eq!(status, "HTTP/1.1 413 Payload Too Large");
        }

        #[tokio::test]
        async fn a_body_that_stops_arriving_times_out() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let status = s.chunked(&writer, &[10], false).await;
            assert_eq!(status, "HTTP/1.1 408 Request Timeout");
            assert_eq!(s.tenant_log("create")[0]["status"], 408);
        }

        #[tokio::test]
        /// The body reaches Format whole: a body of x's at the limit is
        /// refused as not JSON, not as too large.
        async fn a_request_within_the_limits_goes_on_to_its_route() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let status = s.chunked(&writer, &[LIMIT / 2, LIMIT / 2], true).await;
            assert_eq!(status, "HTTP/1.1 422 Unprocessable Entity");
            let answer = post(&s, Some(&writer), b"{}".to_vec()).await;
            assert_eq!(answer.status(), 422);
            assert_eq!(problem(answer).await, "no-form");
        }
    }

    #[test]
    fn a_removal_query_is_none_or_force_true_or_false_and_nothing_else() {
        assert_eq!(removal(None), Some(Removal::Empty));
        assert_eq!(removal(Some("force=false")), Some(Removal::Empty));
        assert_eq!(removal(Some("force=true")), Some(Removal::Force));
        for query in [
            "",
            "force",
            "force=",
            "force=1",
            "Force=true",
            "force=true&",
        ] {
            assert_eq!(removal(Some(query)), None, "{query:?}");
        }
    }

    /// A refusal the vcon crate adds in a later release, which this
    /// server does not name yet, still has a problem: not-a-vcon. No test
    /// can send one, since every refusal there is today is named above; this
    /// holds the problem the catch-all arm answers with.
    #[test]
    fn a_refusal_this_server_does_not_name_is_not_a_vcon() {
        let problem = Problem::Invalid(Invalid::Other);
        assert_eq!(
            (problem.status().as_u16(), problem.name().0),
            (422, "not-a-vcon")
        );
    }

    /// A vCon that breaks a rule of its version is refused with the kind
    /// of the rule as the problem type, and the answer names the rule, its
    /// draft and the place, and says what the rule requires.
    #[test]
    fn a_broken_rule_is_named_with_its_draft_and_place() {
        let refused = |vcon: serde_json::Value| {
            let body = vcon.to_string();
            let limits = vcon::read::Limits::new(1 << 20);
            let rejection = vcon::read::inspect(body.as_bytes(), None, &limits, &BTreeSet::new())
                .expect_err("the vCon breaks a rule");
            rejected(&rejection).document()
        };
        let uuid = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
        let at = "2026-10-23T00:00:00Z";
        assert_eq!(
            refused(serde_json::json!({
                "vcon": "0.5.0", "uuid": uuid, "created_at": at, "parties": [{}],
                "sessions": [{}],
                "events": [{"type": "join", "time": at, "sessions": 0}]
            })),
            serde_json::json!({
                "type": "https://vcon-server.com/problems/bad-event",
                "title": "An event is not well formed",
                "status": 422,
                "rule": "4.3.4-party",
                "draft": "draft-ietf-vcon-vcon-core-05",
                "pointer": "/events/0/party",
                "detail": "party is present in an event of a type the draft defines, and \
                           absent from a channel-contributors event."
            }),
            "a rule of core-05, for a vCon that says it is 0.5.0"
        );
        let of_0_4_0 = refused(serde_json::json!({
            "vcon": "0.4.0", "uuid": uuid, "created_at": at, "parties": [],
            "dialog": [{"type": "recording", "start": "yesterday"}]
        }));
        assert_eq!(
            (
                &of_0_4_0["type"],
                &of_0_4_0["rule"],
                &of_0_4_0["draft"],
                &of_0_4_0["pointer"]
            ),
            (
                &serde_json::json!("https://vcon-server.com/problems/bad-date"),
                &serde_json::json!("4.3.2-date"),
                &serde_json::json!("draft-ietf-vcon-vcon-core-04"),
                &serde_json::json!("/dialog/0/start")
            ),
            "a rule of core-04, by that draft's section, for a vCon that says it is 0.4.0"
        );
        let old = refused(serde_json::json!({"vcon": "0.5.0", "created_at": at, "parties": []}));
        assert_eq!(
            (old["type"].as_str(), old.get("rule")),
            (Some("https://vcon-server.com/problems/missing-uuid"), None),
            "a refusal this server named before it checked every rule is answered as it was"
        );
    }

    #[tokio::test]
    async fn every_refusal_from_format_has_its_own_problem() {
        let cases = [
            (Rejection::TooLarge, 413, "too-large"),
            (Rejection::TooManyValues, 413, "too-large"),
            (Rejection::TooDeep, 422, "too-deep"),
            (Rejection::BadGzip, 422, "bad-gzip"),
            (Rejection::NotJson, 422, "not-json"),
            (Rejection::DuplicateKey, 422, "duplicate-member"),
            (Rejection::AmbiguousForm, 422, "ambiguous-form"),
            (Rejection::NoForm, 422, "no-form"),
            (Rejection::MissingUuid, 422, "missing-uuid"),
            (Rejection::BadUuid, 422, "bad-uuid"),
            (Rejection::MissingCreatedAt, 422, "missing-created-at"),
            (Rejection::BadPayload, 422, "bad-payload"),
            (Rejection::UuidMismatch, 422, "uuid-mismatch"),
            (Rejection::BadCritical, 422, "bad-critical"),
            (
                Rejection::UnsupportedCritical(vec!["secret-name".to_owned()]),
                422,
                "unsupported-extension",
            ),
            (Rejection::BadJws, 422, "bad-jws"),
            (Rejection::TooManySignatures(17), 422, "bad-jws"),
            (Rejection::BadJwe, 422, "bad-jwe"),
            (Rejection::TooManyRecipients(65), 422, "bad-jwe"),
            (Rejection::MissingAlgorithm, 422, "missing-algorithm"),
            (Rejection::AlgNone, 422, "alg-none"),
            (
                Rejection::RepeatedHeaderParameter,
                422,
                "repeated-header-parameter",
            ),
            (Rejection::MissingChain, 422, "missing-chain"),
            (Rejection::BadChain, 422, "bad-chain"),
        ];
        for (rejection, status, name) in &cases {
            let problem = rejected(rejection);
            assert_eq!(
                (problem.status().as_u16(), problem.name().0),
                (*status, *name),
                "{rejection:?}"
            );
            let body = axum::body::to_bytes(problem.into_response().into_body(), usize::MAX)
                .await
                .expect("the body");
            let answer = String::from_utf8(body.to_vec()).expect("UTF-8");
            assert!(answer.contains(&format!("\"status\":{status}")), "{answer}");
            if let Some(detail) = rejection.detail() {
                assert!(answer.contains(&*detail), "the number and limit: {answer}");
            }
            assert!(
                !answer.contains("secret-name"),
                "the name is not repeated: {answer}"
            );
        }
    }

    #[test]
    fn a_request_refused_for_a_busy_catalog_is_told_when_to_try_again() {
        let answer = Problem::Store(StoreError::Busy).into_response();
        assert_eq!(answer.status(), 503, "the service cannot answer now");
        assert_eq!(
            answer.headers().get(RETRY_AFTER).map(HeaderValue::as_bytes),
            Some(&b"10"[..]),
            "Retry-After, in seconds"
        );
        let without_lock = Problem::LockLost;
        assert!(
            without_lock.document()["detail"]
                .as_str()
                .is_some_and(|said| said.contains("lock on the catalog database")),
            "it says why, unlike the other reasons"
        );
        assert_eq!(
            without_lock.into_response().headers().get(RETRY_AFTER),
            Some(&HeaderValue::from_static("10")),
            "a failover passes"
        );
        assert!(
            !Problem::Unavailable
                .into_response()
                .headers()
                .contains_key(RETRY_AFTER),
            "a failure with no known end names no time"
        );
    }

    #[tokio::test]
    async fn a_request_s_work_waits_for_a_catalog_no_longer_than_its_patience() {
        let until = blocking(holds::limit).await.expect("a limit");
        let left = until.saturating_duration_since(std::time::Instant::now());
        assert!(
            left <= holds::PATIENCE && left > holds::PATIENCE / 2,
            "counted from when the work was given out: {left:?}"
        );
    }

    #[test]
    fn every_store_outcome_has_its_problem() {
        let cases = [
            (StoreError::Conflict, 409, "conflict"),
            (StoreError::Gone, 410, "gone"),
            (StoreError::NotFound, 404, "not-found"),
            (StoreError::NotDeleted, 409, "not-deleted"),
            (StoreError::PreconditionFailed, 412, "precondition-failed"),
            (StoreError::Immutable, 409, "immutable"),
            (StoreError::BadCursor, 400, "bad-query"),
            (StoreError::LimitReached, 503, "limit-reached"),
            (StoreError::Damaged, 500, "damaged"),
            (StoreError::AuditFailed, 503, "audit-failed"),
            (StoreError::Busy, 503, "unavailable"),
            (StoreError::NoRoom, 503, "unavailable"),
            (StoreError::DirectoryFull, 507, "directory-full"),
            (StoreError::Io, 500, "internal"),
        ];
        for (error, status, name) in cases {
            let problem = failed(error);
            assert_eq!(
                (problem.status().as_u16(), problem.name().0),
                (status, name),
                "{error:?}"
            );
        }
    }

    #[test]
    fn every_tenants_outcome_has_its_problem() {
        let cases = [
            (TenantError::NotFound, 404, "unknown-tenant"),
            (TenantError::NameTaken, 409, "name-taken"),
            (TenantError::BadName, 422, "invalid-body"),
            (TenantError::BadLabel, 422, "invalid-body"),
            (TenantError::HoldsVcons, 409, "holds-vcons"),
            (TenantError::UnderHold, 409, "under-hold"),
            (TenantError::LimitReached, 503, "master-key-limit"),
            (TenantError::AuditFailed, 503, "audit-failed"),
            (TenantError::RolledBack, 503, "audit-rolled-back"),
            (TenantError::Closing, 503, "unavailable"),
            (TenantError::Busy, 503, "unavailable"),
            (TenantError::CliOnly, 403, "forbidden"),
            (TenantError::BadScopes, 422, "bad-scopes"),
            (TenantError::BadExpiry, 422, "bad-expiry"),
            (
                TenantError::BadSetting(crate::settings::SettingError::UnknownName),
                422,
                "bad-setting",
            ),
            (TenantError::WrongKey, 500, "internal"),
            (TenantError::NoFileBackup, 500, "internal"),
            // The server's log names the version (tenants.rs, store_or_why).
            (TenantError::UnknownSchema(11), 500, "internal"),
            (TenantError::Io, 500, "internal"),
        ];
        for (error, status, name) in cases {
            let problem = Problem::Tenant(error);
            assert_eq!(
                (problem.status().as_u16(), problem.name().0),
                (status, name),
                "{error:?}"
            );
        }
    }

    mod vcons {
        use std::io::Write;

        use super::pipeline::{Server, problem, server};
        use crate::access::Scope;
        use crate::store::Caller as StoreCaller;
        use crate::store::testing::vcon;

        const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

        fn uuid(n: u8) -> String {
            format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc{n:02x}")
        }

        async fn post(
            s: &Server,
            token: &str,
            content_type: Option<&str>,
            body: Vec<u8>,
        ) -> reqwest::Response {
            let mut request = s
                .client()
                .post(s.url("/vcons"))
                .bearer_auth(token)
                .body(body);
            if let Some(content_type) = content_type {
                request = request.header("content-type", content_type);
            }
            request.send().await.expect("an answer")
        }

        fn gzip(body: &[u8]) -> Vec<u8> {
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(body).expect("gzip");
            encoder.finish().expect("gzip")
        }

        fn store_caller() -> StoreCaller {
            StoreCaller {
                key: crate::ids::KeyId([9; 8]),
            }
        }

        #[tokio::test]
        async fn a_new_vcon_is_created_with_its_location_and_tag() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let (found, body) = vcon(UUID, "first");
            let answer = post(&s, &writer, Some("application/vcon"), body.clone()).await;
            assert_eq!(answer.status(), 201);
            assert_eq!(answer.headers()["location"], format!("/vcons/{UUID}"));
            let tag = answer.headers()["etag"].to_str().expect("ascii").to_owned();
            let stored = s
                .tenants
                .store(s.tenant)
                .expect("its store")
                .get(&store_caller(), found.uuid)
                .expect("stored");
            assert_eq!(tag, format!("\"{}\"", stored.version), "a strong tag");
            assert_eq!(stored.body, body);

            let again = post(&s, &writer, Some("application/vcon"), body).await;
            assert_eq!(again.status(), 200, "the same bytes are already current");
            assert_eq!(again.headers()["etag"], tag.as_str());
        }

        /// The status, the content type and the body of an answer to a store.
        async fn answered(answer: reqwest::Response) -> (u16, Option<String>, String) {
            let status = answer.status().as_u16();
            let content_type = answer
                .headers()
                .get("content-type")
                .map(|v| v.to_str().expect("ascii").to_owned());
            (status, content_type, answer.text().await.expect("text"))
        }

        /// A store or a replace of a vCon with no warnings answers as it did
        /// before warnings were checked: no body and no content type.
        #[tokio::test]
        async fn a_store_or_replace_with_no_warnings_has_no_body() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let (_, body) = vcon(UUID, "first");
            let made = post(&s, &writer, None, body.clone()).await;
            let tag = made.headers()["etag"].to_str().expect("ascii").to_owned();
            assert_eq!(
                answered(made).await,
                (201, None, String::new()),
                "a new vCon with no warnings: 201 and no body"
            );
            assert_eq!(
                answered(post(&s, &writer, None, body).await).await,
                (200, None, String::new()),
                "the same bytes again: 200 and no body"
            );
            let (_, next) = vcon(UUID, "second");
            let replaced = s
                .client()
                .put(s.url(&format!("/vcons/{UUID}")))
                .bearer_auth(&writer)
                .header("if-match", tag)
                .body(next)
                .send()
                .await
                .expect("an answer");
            assert_eq!(
                answered(replaced).await,
                (200, None, String::new()),
                "a replace with no warnings: 200 and no body"
            );
        }

        /// A store or a replace of a vCon with warnings answers them in a
        /// JSON body.
        #[tokio::test]
        async fn a_store_or_replace_with_a_warning_answers_it_as_json() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            // A version 4 uuid, where the draft asks for version 8.
            const V4: &str = "01a07da8-c2bb-43e5-b9a2-279e0d16bc46";
            let bare = |subject: &str| {
                format!(
                    r#"{{"vcon": "0.5.0", "uuid": "{V4}", "created_at": "2026-10-23T12:00:00Z", "subject": "{subject}", "parties": []}}"#
                )
                .into_bytes()
            };
            let expected = serde_json::json!({"warnings": [{
                "rule": "4.1.2-should-v8",
                "draft": "draft-ietf-vcon-vcon-core-05",
                "pointer": "/uuid",
                "detail": vcon::rules::stated(vcon::rules::Version::V0_5_0, "4.1.2-should-v8")
                    .expect("the rule is stated"),
            }]});
            let made = post(&s, &writer, None, bare("first")).await;
            let tag = made.headers()["etag"].to_str().expect("ascii").to_owned();
            let (status, content_type, text) = answered(made).await;
            assert_eq!(
                (status, content_type.as_deref()),
                (201, Some("application/json")),
                "a new vCon with a warning: 201 and a JSON body"
            );
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&text).expect("JSON"),
                expected,
                "the body names the rule, its draft, where and what it asks"
            );
            let replaced = s
                .client()
                .put(s.url(&format!("/vcons/{V4}")))
                .bearer_auth(&writer)
                .header("if-match", tag)
                .body(bare("second"))
                .send()
                .await
                .expect("an answer");
            let (status, content_type, text) = answered(replaced).await;
            assert_eq!(
                (status, content_type.as_deref()),
                (200, Some("application/json")),
                "a replace with a warning: 200 and a JSON body"
            );
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&text).expect("JSON"),
                expected,
                "a replace answers the same warnings"
            );
        }

        #[tokio::test]
        async fn another_vcon_with_the_uuid_conflicts() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let (_, first) = vcon(UUID, "first");
            let (_, other) = vcon(UUID, "other");
            assert_eq!(post(&s, &writer, None, first).await.status(), 201);
            let answer = post(&s, &writer, None, other).await;
            assert_eq!(answer.status(), 409);
            assert_eq!(problem(answer).await, "conflict");
            let statuses: Vec<_> = s
                .tenant_log("create")
                .into_iter()
                .map(|r| r["status"].clone())
                .collect();
            assert_eq!(statuses, [201, 409], "Store records its own, once");
        }

        #[tokio::test]
        async fn a_vcon_needing_an_unsupported_extension_is_unprocessable() {
            let s = super::pipeline::server_with(&["known"]).await;
            let writer = s.key(&[Scope::Write]);
            let needing = |n: u8, extension: &str| {
                format!(
                    r#"{{"vcon": "0.4.0", "uuid": "{}", "created_at": "2026-10-23T12:00:00Z", "must_support": ["{extension}"], "parties": []}}"#,
                    uuid(n)
                )
                .into_bytes()
            };
            assert_eq!(
                post(&s, &writer, None, needing(1, "known")).await.status(),
                201
            );
            let answer = post(&s, &writer, None, needing(2, "unknown")).await;
            assert_eq!(answer.status(), 422);
            assert_eq!(problem(answer).await, "unsupported-extension");
        }

        #[tokio::test]
        async fn a_media_type_that_is_not_text_is_unsupported() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let (_, body) = vcon(UUID, "first");
            let answer = s
                .client()
                .post(s.url("/vcons"))
                .bearer_auth(&writer)
                .header(
                    "content-type",
                    reqwest::header::HeaderValue::from_bytes(b"application/vcon\xff")
                        .expect("a header value"),
                )
                .body(body)
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 415);
        }

        #[tokio::test]
        async fn a_deleted_vcon_is_gone() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let (found, body) = vcon(UUID, "first");
            assert_eq!(post(&s, &writer, None, body.clone()).await.status(), 201);
            s.tenants
                .store(s.tenant)
                .expect("its store")
                .delete(
                    &store_caller(),
                    found.uuid,
                    crate::retention::Retention::Years(7),
                )
                .expect("deleted");
            let answer = post(&s, &writer, None, body).await;
            assert_eq!(answer.status(), 410);
            assert_eq!(problem(answer).await, "gone");
        }

        #[tokio::test]
        async fn the_vcon_media_types_json_and_none_are_taken() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let cases: [(Option<&str>, bool); 6] = [
                (None, false),
                (Some("application/vcon"), false),
                (Some("application/vcon+gzip"), true),
                (Some("application/json"), false),
                (Some("Application/VCON; charset=utf-8"), false),
                (Some("APPLICATION/VCON+GZIP ; q=1"), true),
            ];
            for (n, (content_type, gzipped)) in cases.into_iter().enumerate() {
                let (_, body) = vcon(&uuid(n as u8), "typed");
                let body = if gzipped { gzip(&body) } else { body };
                let answer = post(&s, &writer, content_type, body).await;
                assert_eq!(answer.status(), 201, "{content_type:?}");
            }
        }

        #[tokio::test]
        async fn another_media_type_is_unsupported_and_recorded() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let (_, body) = vcon(UUID, "first");
            for content_type in ["text/plain", "application/vcon-json", "application/xml"] {
                let answer = post(&s, &writer, Some(content_type), body.clone()).await;
                assert_eq!(answer.status(), 415, "{content_type}");
                assert_eq!(problem(answer).await, "unsupported-media-type");
            }
            let refused: Vec<_> = s
                .tenant_log("create")
                .iter()
                .map(|r| r["status"].clone())
                .collect();
            assert_eq!(refused, [415, 415, 415], "one record per refusal");
        }

        #[tokio::test]
        async fn a_body_format_refuses_is_unprocessable_and_recorded() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let answer = post(&s, &writer, None, b"not json".to_vec()).await;
            assert_eq!(answer.status(), 422);
            assert_eq!(problem(answer).await, "not-json");
            let (_, body) = vcon(UUID, "first");
            let answer = post(&s, &writer, Some("application/vcon+gzip"), body).await;
            assert_eq!(answer.status(), 422);
            assert_eq!(problem(answer).await, "bad-gzip");
            let refused = s.tenant_log("create");
            assert_eq!(refused.len(), 2);
            assert_eq!(refused[0]["status"], 422);
        }

        #[tokio::test]
        async fn a_body_that_inflates_past_its_limit_is_too_large() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let bomb = gzip(&vec![b' '; 2 << 20]);
            assert!(bomb.len() < 64 * 1024, "small on the wire");
            let answer = post(&s, &writer, Some("application/vcon+gzip"), bomb).await;
            assert_eq!(answer.status(), 413);
            assert_eq!(problem(answer).await, "too-large");
        }

        /// A small value takes many times its text: 700 kB of these take more
        /// than 64 MiB, whatever `limits.inflated` allows.
        #[tokio::test]
        async fn a_body_of_very_many_values_is_too_large_before_it_is_parsed() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let many = [
                br#"{"vcon":"0.5.0","many":["#.as_slice(),
                &br#"{"":0},"#.repeat(100_000),
                b"0]}",
            ]
            .concat();
            assert!(many.len() < 1 << 20, "it is within limits.inflated");
            let answer = post(&s, &writer, Some("application/vcon+gzip"), gzip(&many)).await;
            assert_eq!(answer.status(), 413, "refused for its size");
            assert_eq!(problem(answer).await, "too-large", "by its name");
            assert_eq!(s.tenant_log("create")[0]["status"], 413, "and recorded");
        }

        #[tokio::test]
        async fn a_body_nested_too_deeply_is_unprocessable_and_recorded() {
            use base64::Engine;
            use base64::engine::general_purpose::URL_SAFE_NO_PAD;
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let (_, mut signed) = vcon(UUID, "first");
            for _ in 0..=vcon::read::MAX_SIGNED_LAYERS {
                signed = serde_json::json!({
                    "payload": URL_SAFE_NO_PAD.encode(gzip(&signed)),
                    "signatures": [{
                        "header": {"x5c": ["Yw=="]},
                        "protected": "eyJhbGciOiJSUzI1NiJ9",
                        "signature": "cw",
                    }],
                })
                .to_string()
                .into_bytes();
            }
            let open = "[".repeat(vcon::read::MAX_JSON_DEPTH);
            let close = "]".repeat(vcon::read::MAX_JSON_DEPTH);
            let json = format!(
                r#"{{"vcon": "0.4.0", "uuid":"{UUID}","created_at":"x","a":{open}{close}}}"#
            );
            for body in [signed, json.into_bytes()] {
                let answer = post(&s, &writer, None, body).await;
                assert_eq!(answer.status(), 422);
                assert_eq!(problem(answer).await, "too-deep");
            }
            let refused = s.tenant_log("create");
            assert_eq!(refused.len(), 2);
            assert!(refused.iter().all(|r| r["status"] == 422));
        }

        #[tokio::test]
        async fn a_create_whose_record_fails_is_unavailable() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            s.tenants.store(s.tenant).expect("its store").break_audit();
            let (_, body) = vcon(UUID, "first");
            let answer = post(&s, &writer, None, body).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");
        }
    }

    mod legal {
        use reqwest::Method;
        use serde_json::Value;

        use super::pipeline::{Server, problem, server};
        use crate::access::{Scope, Scopes};
        use crate::audit::Actor;
        use crate::ids::VersionId;
        use crate::retention::Retention;

        const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
        const NEVER: &str = "0199e5c6-0d7a-7c11-8000-000000000001";

        fn key(s: &Server, scopes: &[Scope]) -> String {
            s.tenants
                .create_key(Actor::Cli, Some(s.tenant), Scopes::of(scopes), "test")
                .expect("a key")
                .token
        }

        fn a4() -> Vec<u8> {
            std::fs::read_to_string(format!(
                "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
                env!("CARGO_MANIFEST_DIR")
            ))
            .expect("A.4")
            // A.4 has no `vcon` member, which the server asks for: it is
            // sent as a producer of 0.4.0 that names its version sends it.
            .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
            .into_bytes()
        }

        async fn call(s: &Server, method: Method, path: &str, token: &str) -> reqwest::Response {
            s.client()
                .request(method, s.url(path))
                .bearer_auth(token)
                .send()
                .await
                .expect("an answer")
        }

        /// Stores A.4 and returns its entity tag.
        async fn stored(s: &Server) -> String {
            let writer = key(s, &[Scope::Write]);
            let answer = s
                .client()
                .post(s.url("/vcons"))
                .bearer_auth(&writer)
                .header("content-type", "application/vcon")
                .body(a4())
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 201);
            answer.headers()["etag"].to_str().expect("tag").to_owned()
        }

        async fn deleted(s: &Server) {
            let deleter = key(s, &[Scope::Delete]);
            let path = format!("/vcons/{UUID}");
            assert_eq!(call(s, Method::DELETE, &path, &deleter).await.status(), 204);
        }

        /// Every legal route for `uuid`, with `version` for the one that
        /// names a version.
        fn routes(uuid: &str, version: &str) -> Vec<(Method, String)> {
            vec![
                (Method::GET, format!("/legal/vcons/{uuid}")),
                (Method::GET, format!("/legal/vcons/{uuid}/versions")),
                (
                    Method::GET,
                    format!("/legal/vcons/{uuid}/versions/{version}"),
                ),
                (Method::POST, format!("/legal/vcons/{uuid}/restore")),
                (Method::PUT, format!("/legal/vcons/{uuid}/hold")),
                (Method::DELETE, format!("/legal/vcons/{uuid}/hold")),
            ]
        }

        fn bare(tag: &str) -> String {
            tag.trim_matches('"').to_owned()
        }

        #[tokio::test]
        async fn every_legal_route_needs_the_legal_scope() {
            let s = server().await;
            let tag = stored(&s).await;
            let others = key(&s, &[Scope::Write, Scope::Read, Scope::Delete]);
            for (method, path) in routes(UUID, &bare(&tag)) {
                let answer = call(&s, method.clone(), &path, &others).await;
                assert_eq!(answer.status(), 403, "{method} {path}");
            }
        }

        #[tokio::test]
        async fn a_deleted_vcon_reads_back_byte_for_byte_with_a_legal_key() {
            let s = server().await;
            let tag = stored(&s).await;
            let legal = key(&s, &[Scope::Legal]);
            let path = format!("/legal/vcons/{UUID}");

            let live = call(&s, Method::GET, &path, &legal).await;
            assert_eq!(live.status(), 200);
            assert_eq!(live.headers()["vcon-state"], "live");

            deleted(&s).await;
            let answer = call(&s, Method::GET, &path, &legal).await;
            assert_eq!(answer.status(), 200);
            assert_eq!(answer.headers()["vcon-state"], "deleted");
            assert_eq!(answer.headers()["etag"], tag.as_str());
            assert_eq!(answer.headers()["content-type"], "application/vcon");
            assert_eq!(
                answer.bytes().await.expect("body").as_ref(),
                a4().as_slice()
            );
            assert_eq!(
                s.tenant_log("legal_read").last().expect("recorded")["status"],
                200
            );
        }

        #[tokio::test]
        async fn the_version_list_and_a_named_version() {
            let s = server().await;
            let tag = stored(&s).await;
            let legal = key(&s, &[Scope::Legal]);
            let live = call(
                &s,
                Method::GET,
                &format!("/legal/vcons/{UUID}/versions"),
                &legal,
            )
            .await;
            let live: Value =
                serde_json::from_slice(&live.bytes().await.expect("body")).expect("json");
            assert_eq!(live[0]["current"], true, "live, so current");
            assert!(live[0]["hidden_at"].is_null(), "not hidden while live");
            deleted(&s).await;

            let list = call(
                &s,
                Method::GET,
                &format!("/legal/vcons/{UUID}/versions"),
                &legal,
            )
            .await;
            assert_eq!(list.status(), 200);
            assert_eq!(list.headers()["content-type"], "application/json");
            let list: Value =
                serde_json::from_slice(&list.bytes().await.expect("body")).expect("json");
            let versions = list.as_array().expect("a list");
            assert_eq!(versions.len(), 1);
            assert_eq!(versions[0]["version"], bare(&tag));
            assert_eq!(versions[0]["current"], false);
            assert!(
                versions[0]["stored_at"]
                    .as_str()
                    .expect("a time")
                    .ends_with('Z')
            );
            assert!(versions[0]["hidden_at"].is_string(), "hidden by the delete");

            let one = format!("/legal/vcons/{UUID}/versions/{}", bare(&tag));
            let answer = call(&s, Method::GET, &one, &legal).await;
            assert_eq!(answer.status(), 200);
            assert_eq!(answer.headers()["etag"], tag.as_str());
            assert_eq!(
                answer.bytes().await.expect("body").as_ref(),
                a4().as_slice()
            );

            let unknown = format!("/legal/vcons/{UUID}/versions/{}", VersionId::generate());
            let answer = call(&s, Method::GET, &unknown, &legal).await;
            assert_eq!(answer.status(), 404);
            assert_eq!(problem(answer).await, "not-found");

            let bad = format!("/legal/vcons/{UUID}/versions/not-a-version");
            let answer = call(&s, Method::GET, &bad, &legal).await;
            assert_eq!(answer.status(), 400);
            assert_eq!(problem(answer).await, "bad-path-version");
            assert_eq!(
                s.tenant_log("legal_read").last().expect("recorded")["status"],
                400
            );
        }

        #[tokio::test]
        async fn restore_answers_its_tag_then_409_once_live() {
            let s = server().await;
            let tag = stored(&s).await;
            deleted(&s).await;
            let token = key(&s, &[Scope::Legal, Scope::Read]);
            let path = format!("/legal/vcons/{UUID}/restore");

            let answer = call(&s, Method::POST, &path, &token).await;
            assert_eq!(answer.status(), 200);
            assert_eq!(answer.headers()["etag"], tag.as_str());
            let read = call(&s, Method::GET, &format!("/vcons/{UUID}"), &token).await;
            assert_eq!(read.status(), 200, "live again");

            let again = call(&s, Method::POST, &path, &token).await;
            assert_eq!(again.status(), 409);
            assert_eq!(problem(again).await, "not-deleted");
        }

        #[tokio::test]
        async fn a_hold_is_set_and_released_with_204() {
            let s = server().await;
            stored(&s).await;
            let legal = key(&s, &[Scope::Legal]);
            let path = format!("/legal/vcons/{UUID}/hold");
            for method in [Method::PUT, Method::DELETE] {
                let answer = call(&s, method, &path, &legal).await;
                assert_eq!(answer.status(), 204);
                assert!(answer.bytes().await.expect("body").is_empty());
            }
            assert_eq!(s.tenant_log("hold").len(), 1, "the hold");
            assert_eq!(s.tenant_log("release").len(), 1, "the release, as itself");
        }

        #[tokio::test]
        async fn a_held_vcon_survives_a_zero_period_delete_until_released() {
            let s = server().await;
            stored(&s).await;
            let legal = key(&s, &[Scope::Legal]);
            let hold = format!("/legal/vcons/{UUID}/hold");
            let read = format!("/legal/vcons/{UUID}");
            assert_eq!(call(&s, Method::PUT, &hold, &legal).await.status(), 204);
            s.tenants
                .set_retention(Actor::Cli, s.tenant, Some(Retention::Days(0)))
                .expect("set");
            deleted(&s).await;
            assert_eq!(
                call(&s, Method::GET, &read, &legal).await.status(),
                200,
                "held"
            );

            assert_eq!(call(&s, Method::DELETE, &hold, &legal).await.status(), 204);
            s.tenants
                .store(s.tenant)
                .expect("its store")
                .purge_due(Retention::Days(0))
                .expect("swept");
            assert_eq!(
                call(&s, Method::GET, &read, &legal).await.status(),
                410,
                "released"
            );
        }

        #[tokio::test]
        async fn a_gzipped_vcon_reads_back_gzipped() {
            use std::io::Write;
            let s = server().await;
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            gz.write_all(&a4()).expect("gzip");
            let gzipped = gz.finish().expect("gzip");
            let writer = key(&s, &[Scope::Write]);
            let answer = s
                .client()
                .post(s.url("/vcons"))
                .bearer_auth(&writer)
                .header("content-type", "application/vcon+gzip")
                .body(gzipped.clone())
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 201);
            deleted(&s).await;
            let legal = key(&s, &[Scope::Legal]);
            let answer = call(&s, Method::GET, &format!("/legal/vcons/{UUID}"), &legal).await;
            assert_eq!(answer.status(), 200);
            assert_eq!(answer.headers()["content-type"], "application/vcon+gzip");
            assert_eq!(
                answer.bytes().await.expect("body").as_ref(),
                gzipped.as_slice()
            );
        }

        #[tokio::test]
        async fn a_purged_uuid_is_410_on_every_legal_route() {
            let s = server().await;
            let tag = stored(&s).await;
            s.tenants
                .set_retention(Actor::Cli, s.tenant, Some(Retention::Days(0)))
                .expect("set");
            deleted(&s).await;
            let legal = key(&s, &[Scope::Legal]);
            for (method, path) in routes(UUID, &bare(&tag)) {
                let answer = call(&s, method.clone(), &path, &legal).await;
                assert_eq!(answer.status(), 410, "{method} {path}");
                assert_eq!(problem(answer).await, "gone");
            }
        }

        #[tokio::test]
        async fn a_uuid_never_stored_is_404_and_a_bad_one_400_on_every_legal_route() {
            let s = server().await;
            let legal = key(&s, &[Scope::Legal]);
            let version = VersionId::generate().to_string();
            for (method, path) in routes(NEVER, &version) {
                let answer = call(&s, method.clone(), &path, &legal).await;
                assert_eq!(answer.status(), 404, "{method} {path}");
                assert_eq!(problem(answer).await, "not-found");
            }
            for (method, path) in routes("not-a-uuid", &version) {
                let answer = call(&s, method.clone(), &path, &legal).await;
                assert_eq!(answer.status(), 400, "{method} {path}");
                assert_eq!(problem(answer).await, "bad-path-uuid");
            }
            for action in ["legal_read", "legal_versions", "restore", "hold", "release"] {
                let last = s.tenant_log(action).last().expect("recorded").clone();
                assert_eq!(last["status"], 400, "{action}'s refusal is recorded");
            }
        }

        #[tokio::test]
        async fn damage_is_500_on_every_legal_route() {
            let s = server().await;
            let tag = stored(&s).await;
            deleted(&s).await;
            let legal = key(&s, &[Scope::Legal]);
            let store = s.tenants.store(s.tenant).expect("its store");
            store
                .conn_for_test()
                .execute_batch(
                    "UPDATE version SET wrapped_key = x'00', stored_at = 'x';
                     CREATE TEMP TRIGGER broken BEFORE UPDATE ON vcon
                     BEGIN SELECT RAISE(ABORT, 'the disk has failed'); END;",
                )
                .expect("damaged");
            for (method, path) in routes(UUID, &bare(&tag)) {
                let answer = call(&s, method.clone(), &path, &legal).await;
                assert_eq!(answer.status(), 500, "{method} {path}");
            }
        }

        #[tokio::test]
        async fn an_answer_that_cannot_be_recorded_is_503_on_every_legal_route() {
            let s = server().await;
            let tag = stored(&s).await;
            let legal = key(&s, &[Scope::Legal]);
            s.tenants.store(s.tenant).expect("its store").break_audit();
            for (method, path) in routes(UUID, &bare(&tag)) {
                let answer = call(&s, method.clone(), &path, &legal).await;
                assert_eq!(answer.status(), 503, "{method} {path}");
                assert_eq!(problem(answer).await, "audit-failed");
            }
        }
    }

    mod admin {
        use reqwest::Method;
        use serde_json::{Value, json};

        use super::pipeline::{Server, problem, server};
        use crate::access::{Scope, Scopes};
        use crate::audit::Actor;
        use time::format_description::well_known::Rfc3339;

        use crate::access;
        use crate::export::Metadata;
        use crate::ids::{KeyId, TenantId};
        use crate::retention::Retention;

        fn operator(s: &Server) -> String {
            s.tenants
                .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
                .expect("an operator key")
                .token
        }

        async fn call(
            s: &Server,
            method: Method,
            path: &str,
            token: Option<&str>,
            body: Option<&str>,
        ) -> reqwest::Response {
            let mut request = s.client().request(method, s.url(path));
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            if let Some(body) = body {
                request = request
                    .header("content-type", "application/json")
                    .body(body.to_owned());
            }
            request.send().await.expect("an answer")
        }

        async fn json(answer: reqwest::Response) -> Value {
            assert_eq!(answer.headers()["content-type"], "application/json");
            serde_json::from_slice(&answer.bytes().await.expect("body")).expect("JSON")
        }

        /// The admin log's records of `action` written for requests, not
        /// for the tests' own setup from the command line.
        fn admin_log(s: &Server, action: &str) -> Vec<Value> {
            s.tenants
                .admin_records()
                .into_iter()
                .filter(|r| r["action"] == action && r["actor"] != "cli")
                .collect()
        }

        fn key_id(token: &str) -> KeyId {
            access::parse(token).expect("a token")
        }

        /// Each admin route, with a body it takes, and its audit action.
        fn routes(
            id: TenantId,
            key: KeyId,
        ) -> Vec<(Method, String, Option<&'static str>, &'static str)> {
            vec![
                (
                    Method::POST,
                    "/admin/tenants".to_owned(),
                    Some(r#"{"name":"beta"}"#),
                    "tenant_create",
                ),
                (
                    Method::GET,
                    "/admin/tenants".to_owned(),
                    None,
                    "tenant_list",
                ),
                (
                    Method::PATCH,
                    format!("/admin/tenants/{id}"),
                    Some(r#"{"retention":"5y"}"#),
                    "tenant_retention",
                ),
                (
                    Method::PUT,
                    format!("/admin/tenants/{id}/metadata"),
                    Some(r#"{"metadata":"counts"}"#),
                    "tenant_metadata",
                ),
                (
                    Method::PUT,
                    format!("/admin/tenants/{id}/limits"),
                    Some(r#"{"bytes":1000}"#),
                    "tenant_limits",
                ),
                (
                    Method::GET,
                    format!("/admin/tenants/{id}/limits"),
                    None,
                    "tenant_limits_read",
                ),
                (
                    Method::DELETE,
                    format!("/admin/tenants/{id}"),
                    None,
                    "tenant_remove",
                ),
                (
                    Method::POST,
                    format!("/admin/tenants/{id}/keys"),
                    Some(r#"{"scopes":["read"],"label":"ingest"}"#),
                    "key_create",
                ),
                (
                    Method::GET,
                    format!("/admin/tenants/{id}/keys"),
                    None,
                    "key_list",
                ),
                (
                    Method::DELETE,
                    format!("/admin/keys/{key}"),
                    None,
                    "key_revoke",
                ),
            ]
        }

        #[tokio::test]
        async fn a_tenant_key_is_forbidden_and_no_key_unauthorized_on_every_admin_route() {
            let s = server().await;
            let every = [Scope::Write, Scope::Read, Scope::Delete, Scope::Legal];
            let tenant_key = s.key(&every);
            for (method, path, body, action) in routes(s.tenant, key_id(&tenant_key)) {
                let answer = call(&s, method.clone(), &path, Some(&tenant_key), body).await;
                assert_eq!(answer.status(), 403, "{method} {path}");
                assert_eq!(problem(answer).await, "forbidden");
                let refused: Vec<Value> = s
                    .tenant_log(action)
                    .into_iter()
                    .filter(|r| r["actor"] != "cli")
                    .collect();
                assert_eq!(refused.len(), 1, "{action} refusal in the tenant's log");
                assert_eq!(refused[0]["status"], 403);

                let answer = call(&s, method.clone(), &path, None, body).await;
                assert_eq!(answer.status(), 401, "{method} {path}");
            }
            assert_eq!(s.tenants.list(Actor::Cli).expect("listed").len(), 1);
            assert_eq!(s.tenants.retention(s.tenant), Ok(None), "nothing changed");
            let keys = s.tenants.list_keys(Actor::Cli, Some(s.tenant));
            let keys = keys.expect("listed");
            assert_eq!(keys.len(), 1, "no key made");
            assert_eq!(keys[0].revoked_at, None, "nor revoked");
        }

        #[tokio::test]
        async fn a_tenant_is_created_with_201_and_its_id_and_listed() {
            let s = server().await;
            let op = operator(&s);
            let body = r#"{"name":"beta","retention":"5y"}"#;
            let answer = call(&s, Method::POST, "/admin/tenants", Some(&op), Some(body)).await;
            assert_eq!(answer.status(), 201);
            let made = json(answer).await;
            let id = TenantId::parse(made["id"].as_str().expect("an id")).expect("a tenant id");
            assert_eq!(made, json!({ "id": id.to_string() }));
            assert_eq!(s.tenants.retention(id), Ok(Some(Retention::Years(5))));
            let created = admin_log(&s, "tenant_create");
            assert_eq!(created.last().expect("recorded")["status"], 201);

            let body = r#"{"name":"gamma"}"#;
            let answer = call(&s, Method::POST, "/admin/tenants", Some(&op), Some(body)).await;
            assert_eq!(answer.status(), 201);

            let answer = call(&s, Method::GET, "/admin/tenants", Some(&op), None).await;
            assert_eq!(answer.status(), 200);
            let listed = json(answer).await;
            let gamma = s
                .tenants
                .list(Actor::Cli)
                .expect("listed")
                .into_iter()
                .find(|t| t.name == "gamma")
                .expect("gamma")
                .id;
            assert_eq!(
                listed,
                json!([
                    { "id": s.tenant.to_string(), "name": "acme", "retention": null, "metadata": "none" },
                    { "id": id.to_string(), "name": "beta", "retention": "5y", "metadata": "none" },
                    { "id": gamma.to_string(), "name": "gamma", "retention": null, "metadata": "none" },
                ])
            );
            assert_eq!(admin_log(&s, "tenant_list")[0]["status"], 200);
        }

        #[tokio::test]
        async fn a_taken_name_is_409() {
            let s = server().await;
            let op = operator(&s);
            let body = r#"{"name":"acme"}"#;
            let answer = call(&s, Method::POST, "/admin/tenants", Some(&op), Some(body)).await;
            assert_eq!(answer.status(), 409);
            assert_eq!(problem(answer).await, "name-taken");
            assert_eq!(s.tenants.list(Actor::Cli).expect("listed").len(), 1);
        }

        #[tokio::test]
        async fn a_create_body_it_does_not_take_is_422_and_recorded_once() {
            let s = server().await;
            let op = operator(&s);
            let bodies = [
                "",
                "not json",
                "[]",
                "{}",
                r#"{"name":7}"#,
                r#"{"name":null}"#,
                r#"{"name":"beta","colour":"red"}"#,
                r#"{"name":"beta","name":"gamma"}"#,
                r#"{"name":"beta","retention":"7x"}"#,
                r#"{"name":"beta","retention":7}"#,
                r#"{"name":" beta"}"#,
                r#"{"name":""}"#,
            ];
            for body in bodies {
                let answer = call(&s, Method::POST, "/admin/tenants", Some(&op), Some(body)).await;
                assert_eq!(answer.status(), 422, "{body}");
                assert_eq!(problem(answer).await, "invalid-body", "{body}");
            }
            let refused = admin_log(&s, "tenant_create");
            assert_eq!(refused.len(), bodies.len(), "one per refusal");
            assert!(refused.iter().all(|r| r["status"] == 422));
            assert_eq!(s.tenants.list(Actor::Cli).expect("listed").len(), 1);
        }

        #[tokio::test]
        async fn a_create_past_the_master_keys_wrap_limit_is_503() {
            let s = server().await;
            let op = operator(&s);
            s.tenants
                .conn_for_test()
                .execute("UPDATE master_key_use SET wraps = ?1", [1_i64 << 32])
                .expect("at the limit");
            let body = r#"{"name":"beta"}"#;
            let answer = call(&s, Method::POST, "/admin/tenants", Some(&op), Some(body)).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "master-key-limit");
        }

        #[tokio::test]
        async fn a_retention_change_answers_200_with_the_period() {
            let s = server().await;
            let op = operator(&s);
            let path = format!("/admin/tenants/{}", s.tenant);
            let id = s.tenant.to_string();
            for (body, period, kept) in [
                (
                    r#"{"retention":"30d"}"#,
                    json!("30d"),
                    Some(Retention::Days(30)),
                ),
                (r#"{"retention":null}"#, Value::Null, None),
            ] {
                let answer = call(&s, Method::PATCH, &path, Some(&op), Some(body)).await;
                assert_eq!(answer.status(), 200, "{body}");
                assert_eq!(json(answer).await, json!({ "id": id, "retention": period }));
                assert_eq!(s.tenants.retention(s.tenant), Ok(kept), "{body}");
            }
            let changed = admin_log(&s, "tenant_retention");
            assert_eq!(changed.len(), 2);
            assert!(changed.iter().all(|r| r["status"] == 200));
            assert_eq!(s.tenant_log("retention").len(), 2, "the tenant's log too");
        }

        #[tokio::test]
        async fn a_retention_change_for_no_tenant_is_404_and_recorded() {
            let s = server().await;
            let op = operator(&s);
            let body = Some(r#"{"retention":"5y"}"#);
            let unknown = TenantId([7; 16]).to_string();
            for id in [
                unknown.as_str(),
                "acme",
                "0123",
                &s.tenant.to_string().to_uppercase(),
            ] {
                let path = format!("/admin/tenants/{id}");
                let answer = call(&s, Method::PATCH, &path, Some(&op), body).await;
                assert_eq!(answer.status(), 404, "{id}");
                assert_eq!(problem(answer).await, "unknown-tenant", "{id}");
            }
            let refused = admin_log(&s, "tenant_retention");
            assert_eq!(refused.len(), 4);
            assert!(refused.iter().all(|r| r["status"] == 404));
            assert_eq!(s.tenants.retention(s.tenant), Ok(None));
        }

        #[tokio::test]
        async fn a_retention_body_it_does_not_take_is_422_and_recorded() {
            let s = server().await;
            let op = operator(&s);
            let path = format!("/admin/tenants/{}", s.tenant);
            let bodies = [
                "",
                "{}",
                r#"{"retention":"7"}"#,
                r#"{"retention":"07y"}"#,
                r#"{"retention":5}"#,
                r#"{"retention":"5y","name":"beta"}"#,
            ];
            for body in bodies {
                let answer = call(&s, Method::PATCH, &path, Some(&op), Some(body)).await;
                assert_eq!(answer.status(), 422, "{body}");
                assert_eq!(problem(answer).await, "invalid-body", "{body}");
            }
            let refused = admin_log(&s, "tenant_retention");
            assert_eq!(refused.len(), bodies.len());
            assert!(refused.iter().all(|r| r["status"] == 422));
            assert_eq!(s.tenants.retention(s.tenant), Ok(None));
        }

        #[tokio::test]
        async fn a_metadata_change_answers_200_with_the_level() {
            let s = server().await;
            let op = operator(&s);
            let path = format!("/admin/tenants/{}/metadata", s.tenant);
            let id = s.tenant.to_string();
            for (level, kept) in [
                ("full", Metadata::Full),
                ("counts", Metadata::Counts),
                ("none", Metadata::None),
            ] {
                let body = format!(r#"{{"metadata":"{level}"}}"#);
                let answer = call(&s, Method::PUT, &path, Some(&op), Some(&body)).await;
                assert_eq!(answer.status(), 200, "{body}");
                assert_eq!(
                    json(answer).await,
                    json!({ "id": id, "metadata": level }),
                    "the answer names the tenant and its new level"
                );
                assert_eq!(s.tenants.metadata(s.tenant), Ok(kept), "{body}");
            }
            let changed = admin_log(&s, "tenant_metadata");
            assert_eq!(changed.len(), 3, "one admin record per change");
            assert!(
                changed.iter().all(|r| r["status"] == 200),
                "each change succeeded"
            );
            assert_eq!(s.tenant_log("metadata").len(), 3, "the tenant's log too");
        }

        #[tokio::test]
        async fn a_metadata_change_it_cannot_take_is_refused_and_recorded() {
            let s = server().await;
            let op = operator(&s);
            let path = format!("/admin/tenants/{}/metadata", s.tenant);
            let bodies = [
                "",
                "{}",
                r#"{"metadata":null}"#,
                r#"{"metadata":"most"}"#,
                r#"{"metadata":"Full"}"#,
                r#"{"metadata":"full","retention":"5y"}"#,
            ];
            for body in bodies {
                let answer = call(&s, Method::PUT, &path, Some(&op), Some(body)).await;
                assert_eq!(answer.status(), 422, "{body}");
                assert_eq!(problem(answer).await, "invalid-body", "{body}");
            }
            let unknown = format!("/admin/tenants/{}/metadata", TenantId([7; 16]));
            let body = Some(r#"{"metadata":"full"}"#);
            let answer = call(&s, Method::PUT, &unknown, Some(&op), body).await;
            assert_eq!(
                answer.status(),
                404,
                "a tenant id no tenant has is not found"
            );
            assert_eq!(problem(answer).await, "unknown-tenant", "its problem type");
            let refused = admin_log(&s, "tenant_metadata");
            assert_eq!(refused.len(), bodies.len() + 1, "every refusal is recorded");
            assert_eq!(
                s.tenants.metadata(s.tenant),
                Ok(Metadata::None),
                "unchanged"
            );
            s.tenants.close(s.tenant);
            let answer = call(&s, Method::PUT, &path, Some(&op), body).await;
            assert_eq!(
                answer.status(),
                503,
                "a closing tenant cannot change its level"
            );
            assert_eq!(problem(answer).await, "unavailable", "its problem type");
        }

        #[tokio::test]
        async fn a_retention_change_for_a_closing_tenant_is_503() {
            let s = server().await;
            let op = operator(&s);
            s.tenants.close(s.tenant);
            let path = format!("/admin/tenants/{}", s.tenant);
            let body = Some(r#"{"retention":"5y"}"#);
            let answer = call(&s, Method::PATCH, &path, Some(&op), body).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "unavailable");
        }

        #[tokio::test]
        async fn damage_is_500_on_every_admin_route() {
            let s = server().await;
            let op = operator(&s);
            let kept = key_id(&s.key(&[Scope::Read]));
            s.tenants
                .conn_for_test()
                .execute_batch(
                    "UPDATE tenant SET retention = 'x';
                     UPDATE api_key SET created_at = 'x' WHERE tenant IS NOT NULL;
                     CREATE TEMP TRIGGER no_key BEFORE INSERT ON api_key
                     BEGIN SELECT RAISE(ABORT, 'the disk has failed'); END;
                     CREATE TEMP TRIGGER no_revoke BEFORE UPDATE ON api_key
                     BEGIN SELECT RAISE(ABORT, 'the disk has failed'); END;
                     CREATE TEMP TRIGGER broken BEFORE INSERT ON tenant
                     BEGIN SELECT RAISE(ABORT, 'the disk has failed'); END;
                     CREATE TEMP TRIGGER broken_too BEFORE UPDATE ON tenant
                     BEGIN SELECT RAISE(ABORT, 'the disk has failed'); END;
                     CREATE TEMP TRIGGER broken_three BEFORE DELETE ON tenant
                     BEGIN SELECT RAISE(ABORT, 'the disk has failed'); END;",
                )
                .expect("damaged");
            // A stored limit the server cannot read is damage too, not a
            // bad body: the limits routes answer 500 for it.
            s.tenants
                .conn_for_test()
                .execute_batch(&format!(
                    "INSERT INTO tenant_limit (tenant, name, value) VALUES (x'{}', 'rate', 'x');",
                    s.tenant
                ))
                .expect("an unreadable limit");
            for (method, path, body, _) in routes(s.tenant, kept) {
                let answer = call(&s, method.clone(), &path, Some(&op), body).await;
                assert_eq!(answer.status(), 500, "{method} {path}");
                assert_eq!(problem(answer).await, "internal");
            }
        }

        #[tokio::test]
        async fn an_answer_that_cannot_be_recorded_is_503_on_every_admin_route() {
            let s = server().await;
            let op = operator(&s);
            let kept = key_id(&s.key(&[Scope::Read]));
            s.tenants.break_audit();
            for (method, path, body, _) in routes(s.tenant, kept) {
                let answer = call(&s, method.clone(), &path, Some(&op), body).await;
                assert_eq!(answer.status(), 503, "{method} {path}");
                assert_eq!(problem(answer).await, "audit-failed");
            }
            for body in ["{}", r#"{"retention":"5y"}"#] {
                let path = if body == "{}" {
                    "/admin/tenants".to_owned()
                } else {
                    format!("/admin/tenants/{}", TenantId([7; 16]))
                };
                let method = if body == "{}" {
                    Method::POST
                } else {
                    Method::PATCH
                };
                let answer = call(&s, method, &path, Some(&op), Some(body)).await;
                assert_eq!(problem(answer).await, "audit-failed", "a refusal too");
            }
            assert_eq!(
                s.tenants.list(Actor::Cli).err(),
                Some(crate::tenants::TenantError::AuditFailed)
            );
        }

        /// Stores A.4 in the server's tenant with a key of its own.
        async fn stored(s: &Server) {
            let body = std::fs::read_to_string(format!(
                "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
                env!("CARGO_MANIFEST_DIR")
            ))
            .expect("A.4")
            // A.4 has no `vcon` member, which the server asks for.
            .replacen("{", "{\"vcon\": \"0.4.0\", ", 1);
            let answer = s
                .client()
                .post(s.url("/vcons"))
                .bearer_auth(s.key(&[Scope::Write]))
                .header("content-type", "application/vcon")
                .body(body)
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 201);
        }

        fn listed(s: &Server) -> Vec<TenantId> {
            let tenants = s.tenants.list(Actor::Cli).expect("listed");
            tenants.into_iter().map(|t| t.id).collect()
        }

        #[tokio::test]
        async fn an_empty_tenant_is_removed_with_204_then_unknown() {
            let s = server().await;
            let op = operator(&s);
            let beta = s.tenants.create(Actor::Cli, "beta", None).expect("made");
            let path = format!("/admin/tenants/{beta}");
            let answer = call(&s, Method::DELETE, &path, Some(&op), None).await;
            assert_eq!(answer.status(), 204);
            assert_eq!(listed(&s), vec![s.tenant]);
            let answer = call(&s, Method::DELETE, &path, Some(&op), None).await;
            assert_eq!(answer.status(), 404);
            assert_eq!(problem(answer).await, "unknown-tenant");
            let removed = admin_log(&s, "tenant_remove");
            let statuses: Vec<&Value> = removed.iter().map(|r| &r["status"]).collect();
            assert_eq!(statuses, [204, 404]);
        }

        #[tokio::test]
        async fn a_tenant_holding_vcons_is_409_without_force_and_removed_with_it() {
            let s = server().await;
            let op = operator(&s);
            stored(&s).await;
            let reader = s.key(&[Scope::Read]);
            let path = format!("/admin/tenants/{}", s.tenant);
            for query in ["", "?force=false"] {
                let path = format!("{path}{query}");
                let answer = call(&s, Method::DELETE, &path, Some(&op), None).await;
                assert_eq!(answer.status(), 409, "{query}");
                assert_eq!(problem(answer).await, "holds-vcons", "{query}");
            }
            assert_eq!(listed(&s), vec![s.tenant], "still there");

            let forced = format!("{path}?force=true");
            let answer = call(&s, Method::DELETE, &forced, Some(&op), None).await;
            assert_eq!(answer.status(), 204);
            assert_eq!(listed(&s), Vec::<TenantId>::new());
            let health = s
                .client()
                .get(s.url("/health"))
                .bearer_auth(&reader)
                .send()
                .await
                .expect("an answer");
            assert_eq!(health.status(), 401, "its keys went with it");
        }

        #[tokio::test]
        async fn a_legal_hold_is_409_even_with_force() {
            let s = server().await;
            let op = operator(&s);
            stored(&s).await;
            let legal = s.key(&[Scope::Legal]);
            let hold = s
                .client()
                .put(s.url("/legal/vcons/01a07da8-c2bb-83e5-b9a2-279e0d16bc46/hold"))
                .bearer_auth(&legal)
                .send()
                .await
                .expect("an answer");
            assert_eq!(hold.status(), 204);
            let path = format!("/admin/tenants/{}?force=true", s.tenant);
            let answer = call(&s, Method::DELETE, &path, Some(&op), None).await;
            assert_eq!(answer.status(), 409);
            assert_eq!(problem(answer).await, "under-hold");
            assert_eq!(listed(&s), vec![s.tenant], "still there");
            let removed = admin_log(&s, "tenant_remove");
            assert_eq!(removed.len(), 1);
            assert_eq!(removed[0]["status"], 409);
            let read = s
                .client()
                .get(s.url("/legal/vcons/01a07da8-c2bb-83e5-b9a2-279e0d16bc46"))
                .bearer_auth(&legal)
                .send()
                .await
                .expect("an answer");
            assert_eq!(read.status(), 200, "the tenant is served again");
        }

        #[tokio::test]
        async fn a_query_it_does_not_take_is_400_and_recorded() {
            let s = server().await;
            let op = operator(&s);
            let queries = [
                "force=yes",
                "force=TRUE",
                "force",
                "force=",
                "force=true&force=true",
                "force=true&other=1",
                "other=1",
            ];
            for query in queries {
                let path = format!("/admin/tenants/{}?{query}", s.tenant);
                let answer = call(&s, Method::DELETE, &path, Some(&op), None).await;
                assert_eq!(answer.status(), 400, "{query}");
                assert_eq!(problem(answer).await, "bad-query", "{query}");
            }
            let refused = admin_log(&s, "tenant_remove");
            assert_eq!(refused.len(), queries.len());
            assert!(refused.iter().all(|r| r["status"] == 400));
            assert_eq!(listed(&s), vec![s.tenant]);
        }

        #[tokio::test]
        async fn a_removal_of_no_tenant_is_404_and_recorded() {
            let s = server().await;
            let op = operator(&s);
            let unknown = TenantId([7; 16]).to_string();
            for id in [unknown.as_str(), "acme"] {
                let path = format!("/admin/tenants/{id}?force=true");
                let answer = call(&s, Method::DELETE, &path, Some(&op), None).await;
                assert_eq!(answer.status(), 404, "{id}");
                assert_eq!(problem(answer).await, "unknown-tenant", "{id}");
            }
            let refused = admin_log(&s, "tenant_remove");
            assert_eq!(refused.len(), 2);
            assert!(refused.iter().all(|r| r["status"] == 404));
        }

        #[tokio::test]
        async fn a_removal_of_a_closing_tenant_is_503() {
            let s = server().await;
            let op = operator(&s);
            s.tenants.close(s.tenant);
            let path = format!("/admin/tenants/{}", s.tenant);
            let answer = call(&s, Method::DELETE, &path, Some(&op), None).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "unavailable");
        }

        async fn health(s: &Server, token: &str) -> u16 {
            let answer = s.client().get(s.url("/health")).bearer_auth(token).send();
            answer.await.expect("an answer").status().as_u16()
        }

        /// Issues a key over HTTP and returns its id and token.
        async fn issued(s: &Server, op: &str, body: &str) -> (String, String) {
            let path = format!("/admin/tenants/{}/keys", s.tenant);
            let answer = call(s, Method::POST, &path, Some(op), Some(body)).await;
            assert_eq!(answer.status(), 201, "{body}");
            assert_eq!(answer.headers()["cache-control"], "no-store");
            let made = json(answer).await;
            let id = made["id"].as_str().expect("an id").to_owned();
            let token = made["token"].as_str().expect("a token").to_owned();
            assert!(made["expires_at"].is_string(), "the expiry of the new key");
            assert_eq!(
                made.as_object().expect("an object").len(),
                3,
                "id, token and expires_at, nothing else"
            );
            assert_eq!(key_id(&token).to_string(), id, "the token names its key");
            (id, token)
        }

        async fn key_list(s: &Server, op: &str) -> (String, Value) {
            let path = format!("/admin/tenants/{}/keys", s.tenant);
            let answer = call(s, Method::GET, &path, Some(op), None).await;
            assert_eq!(answer.status(), 200);
            assert_eq!(answer.headers()["content-type"], "application/json");
            let text = answer.text().await.expect("text");
            let listed = serde_json::from_str(&text).expect("JSON");
            (text, listed)
        }

        #[tokio::test]
        async fn a_key_is_issued_with_201_and_its_token_shown_once() {
            let s = server().await;
            let op = operator(&s);
            let body = r#"{"scopes":["read","write"],"label":"ingest"}"#;
            let (id, token) = issued(&s, &op, body).await;
            assert_eq!(health(&s, &token).await, 200, "the token works");
            let (again, other) = issued(&s, &op, body).await;
            assert_ne!((&again, &other), (&id, &token), "each key is new");

            let (text, listed) = key_list(&s, &op).await;
            for token in [&token, &other] {
                // vcs_<key id>_<secret>: the secret is base64url, whose
                // alphabet includes `_`, so it is all after the second `_`.
                let secret = token.splitn(3, '_').nth(2).expect("a secret");
                assert_eq!(secret.len(), 43, "the whole 32-byte secret");
                assert!(!text.contains(secret), "no token is listed");
            }
            let first = &listed[0];
            assert_eq!(first["id"], id.as_str());
            assert_eq!(
                first["scopes"],
                json!(["write", "read"]),
                "in the fixed order"
            );
            assert_eq!(first["label"], "ingest");
            assert_eq!(first["revoked_at"], Value::Null);
            let stored = s.tenants.list_keys(Actor::Cli, Some(s.tenant));
            let stored = stored.expect("listed")[0].created_at;
            let stored = stored.format(&Rfc3339).expect("RFC 3339");
            assert_eq!(first["created_at"], stored.as_str());
            let fields: Vec<&String> = first.as_object().expect("an object").keys().collect();
            assert_eq!(
                fields,
                [
                    "created_at",
                    "expires_at",
                    "id",
                    "label",
                    "last_used_at",
                    "revoked_at",
                    "scopes",
                    "tenant"
                ]
            );
            assert_eq!(first["tenant"], s.tenant.to_string().as_str());

            let made = admin_log(&s, "key_create");
            assert_eq!(made.len(), 2);
            assert_eq!(made[0]["status"], 201);
            assert_eq!(made[0]["target"], id.as_str());
            let copied = s.tenant_log("key_create");
            assert_eq!(copied.len(), 2, "the tenant's log shows it");
            assert_eq!(copied[0]["target"], id.as_str());
            assert_eq!(admin_log(&s, "key_list")[0]["status"], 200);
        }

        #[tokio::test]
        async fn a_revoked_key_answers_401_and_the_tenants_log_shows_it() {
            let s = server().await;
            let op = operator(&s);
            let (id, token) = issued(&s, &op, r#"{"scopes":["read"],"label":"a"}"#).await;
            let (_, kept) = issued(&s, &op, r#"{"scopes":["read"],"label":"b"}"#).await;
            let path = format!("/admin/keys/{id}");
            for _ in 0..2 {
                let answer = call(&s, Method::DELETE, &path, Some(&op), None).await;
                assert_eq!(answer.status(), 204, "again too");
            }
            assert_eq!(health(&s, &token).await, 401);
            assert_eq!(health(&s, &kept).await, 200, "only that key");
            let (_, listed) = key_list(&s, &op).await;
            assert!(listed[0]["revoked_at"].is_string(), "{listed}");
            assert_eq!(listed[1]["revoked_at"], Value::Null);
            let revoked = s.tenant_log("key_revoke");
            assert_eq!(revoked.len(), 2);
            assert!(
                revoked
                    .iter()
                    .all(|r| r["status"] == 204 && r["target"] == id.as_str())
            );
            assert_eq!(admin_log(&s, "key_revoke").len(), 2);
        }

        #[tokio::test]
        async fn scopes_a_tenant_key_cannot_hold_are_422_and_recorded() {
            let s = server().await;
            let op = operator(&s);
            let path = format!("/admin/tenants/{}/keys", s.tenant);
            let scopes = [
                "[]",
                r#"["admin"]"#,
                r#"["read","admin"]"#,
                r#"["superuser"]"#,
                r#"["read","superuser"]"#,
                r#"["Read"]"#,
                r#"["read","read"]"#,
            ];
            for scopes in scopes {
                let body = format!(r#"{{"scopes":{scopes},"label":"x"}}"#);
                let answer = call(&s, Method::POST, &path, Some(&op), Some(&body)).await;
                assert_eq!(answer.status(), 422, "{scopes}");
                assert_eq!(problem(answer).await, "bad-scopes", "{scopes}");
            }
            let refused = admin_log(&s, "key_create");
            assert_eq!(refused.len(), scopes.len(), "each recorded once");
            assert!(refused.iter().all(|r| r["status"] == 422));
            let keys = s.tenants.list_keys(Actor::Cli, Some(s.tenant));
            assert_eq!(keys.expect("listed").len(), 0, "no key made");
        }

        #[tokio::test]
        async fn a_key_body_it_does_not_take_is_422_and_recorded() {
            let s = server().await;
            let op = operator(&s);
            let path = format!("/admin/tenants/{}/keys", s.tenant);
            let bodies = [
                "",
                "{}",
                r#"{"scopes":["read"]}"#,
                r#"{"label":"x"}"#,
                r#"{"scopes":"read","label":"x"}"#,
                r#"{"scopes":["read"],"label":7}"#,
                r#"{"scopes":["read"],"label":"x","tenant":"y"}"#,
            ];
            for body in bodies {
                let answer = call(&s, Method::POST, &path, Some(&op), Some(body)).await;
                assert_eq!(answer.status(), 422, "{body}");
                assert_eq!(problem(answer).await, "invalid-body", "{body}");
            }
            let refused = admin_log(&s, "key_create");
            assert_eq!(refused.len(), bodies.len());
            assert!(refused.iter().all(|r| r["status"] == 422));
        }

        #[tokio::test]
        async fn key_routes_for_no_tenant_or_no_key_are_404_and_recorded() {
            let s = server().await;
            let op = operator(&s);
            let body = Some(r#"{"scopes":["read"],"label":"x"}"#);
            let unknown = TenantId([7; 16]).to_string();
            for id in [unknown.as_str(), "acme"] {
                let path = format!("/admin/tenants/{id}/keys");
                let answer = call(&s, Method::POST, &path, Some(&op), body).await;
                assert_eq!(answer.status(), 404, "POST {id}");
                assert_eq!(problem(answer).await, "unknown-tenant");
                let answer = call(&s, Method::GET, &path, Some(&op), None).await;
                assert_eq!(answer.status(), 404, "GET {id}");
                assert_eq!(problem(answer).await, "unknown-tenant");
            }
            let unknown_key = KeyId([7; 8]).to_string();
            for id in [unknown_key.as_str(), "acme", &unknown_key.to_uppercase()] {
                let path = format!("/admin/keys/{id}");
                let answer = call(&s, Method::DELETE, &path, Some(&op), None).await;
                assert_eq!(answer.status(), 404, "DELETE {id}");
                assert_eq!(problem(answer).await, "unknown-key");
            }
            for (action, count) in [("key_create", 2), ("key_list", 2), ("key_revoke", 3)] {
                let refused = admin_log(&s, action);
                assert_eq!(refused.len(), count, "{action}");
                assert!(refused.iter().all(|r| r["status"] == 404), "{action}");
            }
        }

        #[tokio::test]
        async fn requests_during_a_removal_get_503_then_401() {
            let s = server().await;
            let op = operator(&s);
            stored(&s).await;
            let uuid = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
            let writer = s.key(&[Scope::Write]);
            let reader = s.key(&[Scope::Read]);
            let legal = s.key(&[Scope::Legal]);
            let a4 = std::fs::read_to_string(format!(
                "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
                env!("CARGO_MANIFEST_DIR")
            ))
            .expect("A.4")
            // A.4 has no `vcon` member, which the server asks for.
            .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
            .into_bytes();
            let requests = || {
                let client = s.client();
                [
                    client
                        .post(s.url("/vcons"))
                        .bearer_auth(&writer)
                        .header("content-type", "application/vcon")
                        .body(a4.clone()),
                    client
                        .get(s.url(&format!("/vcons/{uuid}")))
                        .bearer_auth(&reader),
                    client
                        .get(s.url(&format!("/legal/vcons/{uuid}")))
                        .bearer_auth(&legal),
                    client.get(s.url("/health")).bearer_auth(&reader),
                ]
            };

            // A request still holding the tenant keeps the removal draining.
            let in_flight = s.tenants.store(s.tenant).expect("its store");
            let removal = {
                let request = s
                    .client()
                    .delete(s.url(&format!("/admin/tenants/{}?force=true", s.tenant)))
                    .bearer_auth(&op);
                tokio::spawn(async move { request.send().await.expect("an answer").status() })
            };
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
            while s.tenants.store(s.tenant).is_ok() {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "the removal never began"
                );
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            for request in requests() {
                let answer = request.send().await.expect("an answer");
                let url = answer.url().path().to_owned();
                assert_eq!(answer.status(), 503, "{url} while removing");
                assert_eq!(problem(answer).await, "unavailable", "{url}");
            }
            assert!(!removal.is_finished(), "still draining");

            drop(in_flight);
            assert_eq!(removal.await.expect("joined"), 204);
            for request in requests() {
                let answer = request.send().await.expect("an answer");
                let url = answer.url().path().to_owned();
                assert_eq!(answer.status(), 401, "{url} once removed");
            }
        }

        #[tokio::test]
        async fn a_key_for_a_closing_tenant_is_503() {
            let s = server().await;
            let op = operator(&s);
            s.tenants.close(s.tenant);
            let path = format!("/admin/tenants/{}/keys", s.tenant);
            let body = Some(r#"{"scopes":["read"],"label":"x"}"#);
            let answer = call(&s, Method::POST, &path, Some(&op), body).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "unavailable");
        }

        #[tokio::test]
        async fn a_body_over_the_limit_is_413() {
            let s = server().await;
            let op = operator(&s);
            let body = format!(r#"{{"name":"{}"}}"#, "x".repeat(super::pipeline::LIMIT));
            let answer = call(&s, Method::POST, "/admin/tenants", Some(&op), Some(&body)).await;
            assert_eq!(answer.status(), 413);
            assert_eq!(problem(answer).await, "too-large");
        }
    }

    /// `signatures.require`: a signed vCon is stored only when a trusted
    /// key signed it.
    mod required_signatures {
        use super::pipeline::{Server, problem, server, server_signing};
        use crate::access::{Scope, Scopes};
        use crate::audit::Actor;
        use crate::signature::{Policy, TrustedKeys};
        use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
        use base64::Engine;
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use serde_json::json;

        const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
        const VCON: &str = r#"{"vcon": "0.4.0", "uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2026-01-01T00:00:00Z","parties":[]}"#;

        fn b64(bytes: &[u8]) -> String {
            URL_SAFE_NO_PAD.encode(bytes)
        }

        /// A signing key, and the policy that trusts it as `kid`.
        fn signer(kid: &str) -> (Ed25519KeyPair, Policy) {
            let pair = Ed25519KeyPair::generate().expect("generate");
            let set = json!({"keys": [{"kty": "OKP", "crv": "Ed25519", "kid": kid,
                "x": b64(pair.public_key().as_ref())}]});
            let keys = TrustedKeys::from_jwks(&set.to_string()).expect("a key set");
            (
                pair,
                Policy {
                    require: true,
                    refuse_unsigned: false,
                    keys,
                },
            )
        }

        /// `VCON` signed by `pair` under `kid`, as a JWS in general JSON.
        fn signed(pair: &Ed25519KeyPair, kid: &str) -> Vec<u8> {
            let protected = b64(json!({"alg": "EdDSA", "kid": kid}).to_string().as_bytes());
            let payload = b64(VCON.as_bytes());
            let proof = pair.sign(format!("{protected}.{payload}").as_bytes());
            json!({"payload": payload, "signatures": [{"protected": protected,
                "header": {"x5u": "https://example.com/chain.pem", "uuid": UUID},
                "signature": b64(proof.as_ref())}]})
            .to_string()
            .into_bytes()
        }

        /// Signs with RS256 as `vcon::write` asks, with a key made here.
        struct Rs256 {
            pair: aws_lc_rs::signature::RsaKeyPair,
            chain: vcon::write::Chain,
        }

        impl Rs256 {
            fn new() -> Rs256 {
                Rs256 {
                    pair: aws_lc_rs::signature::RsaKeyPair::generate(
                        aws_lc_rs::rsa::KeySize::Rsa2048,
                    )
                    .expect("generate"),
                    chain: vcon::write::Chain::X5u("https://example.com/chain.pem".to_owned()),
                }
            }

            /// The policy that requires a signature and trusts this key.
            fn policy(&self) -> Policy {
                let public = self.pair.public_key();
                let set = json!({"keys": [{"kty": "RSA", "kid": "rsa-1",
                    "n": b64(public.modulus().big_endian_without_leading_zero()),
                    "e": b64(public.exponent().big_endian_without_leading_zero())}]});
                Policy {
                    require: true,
                    refuse_unsigned: false,
                    keys: TrustedKeys::from_jwks(&set.to_string()).expect("a key set"),
                }
            }
        }

        impl vcon::write::Signer for Rs256 {
            fn alg(&self) -> &str {
                "RS256"
            }

            fn chain(&self) -> &vcon::write::Chain {
                &self.chain
            }

            fn sign(&self, input: &[u8]) -> Result<Vec<u8>, vcon::write::CryptoError> {
                let mut proof = vec![0; self.pair.public_modulus_len()];
                self.pair
                    .sign(
                        &aws_lc_rs::signature::RSA_PKCS1_SHA256,
                        &aws_lc_rs::rand::SystemRandom::new(),
                        input,
                        &mut proof,
                    )
                    .map_err(|_| vcon::write::CryptoError::new("the test key did not sign"))?;
                Ok(proof)
            }
        }

        /// A vCon `uuid` signed by the `vcon` library with `signer`.
        fn library_signed(signer: &dyn vcon::write::Signer, uuid: &str) -> Vec<u8> {
            let v = vcon::write::Vcon::new(
                uuid.parse().expect("a uuid"),
                "2026-01-01T00:00:00Z".parse().expect("a date"),
            );
            vcon::write::sign(
                &v,
                "2026-01-02T00:00:00Z".parse().expect("a date"),
                vcon::write::Compression::None,
                &[signer],
            )
            .expect("signed")
        }

        /// core-05 6.2.2: RS256 is the algorithm a signed vCon "SHOULD"
        /// use, with `alg` in either header.
        #[tokio::test]
        async fn a_vcon_the_library_signed_with_rs256_is_stored_in_each_header_layout() {
            let signer = Rs256::new();
            let s = server_signing(signer.policy()).await;
            let token = key(&s);
            let proof = |input: String| {
                b64(&vcon::write::Signer::sign(&signer, input.as_bytes()).expect("signed"))
            };
            let written = |uuid: &str| -> serde_json::Value {
                serde_json::from_slice(&library_signed(&signer, uuid)).expect("JSON")
            };
            // As the library writes it: alg in the protected header.
            let protected = written(UUID);
            // The layout core-04 asked for, and vector signed-alg-in-header.
            let from = written("01a07da8-c2bb-83e5-b9a2-279e0d16bc47");
            let payload = from["payload"].as_str().expect("payload");
            let cty = b64(br#"{"cty":"application/vcon"}"#);
            let mut header = from["signatures"][0]["header"].clone();
            header["alg"] = json!("RS256");
            let in_header = json!({"payload": payload, "signatures": [{"protected": cty,
                "header": header, "signature": proof(format!("{cty}.{payload}"))}]});
            // Every parameter in the header: vector signed-no-protected.
            let from = written("01a07da8-c2bb-83e5-b9a2-279e0d16bc48");
            let payload = from["payload"].as_str().expect("payload");
            let mut header = from["signatures"][0]["header"].clone();
            header["alg"] = json!("RS256");
            header["cty"] = json!("application/vcon");
            let no_protected = json!({"payload": payload, "signatures": [
                {"header": header, "signature": proof(format!(".{payload}"))}]});
            for (case, body, alg_in_header, has_protected) in [
                ("alg protected", protected, false, true),
                ("alg in the header", in_header, true, true),
                ("no protected member", no_protected, true, false),
            ] {
                let entry = &body["signatures"][0];
                assert_eq!(
                    (
                        entry["header"]["alg"].is_string(),
                        entry.get("protected").is_some()
                    ),
                    (alg_in_header, has_protected),
                    "{case}: the layout sent"
                );
                let answer = post(
                    &s,
                    &token,
                    "application/vcon",
                    body.to_string().into_bytes(),
                );
                assert_eq!(
                    answer.await.status(),
                    201,
                    "{case}: a trusted RSA key signed it"
                );
            }
            let signers: Vec<serde_json::Value> = s
                .tenant_log("create")
                .iter()
                .map(|record| record["signer"].clone())
                .collect();
            assert_eq!(
                signers,
                vec![json!({"alg": "RS256", "kid": "", "check": "verified"}); 3],
                "each record names RS256, verified"
            );
            let stranger = Rs256::new();
            let other = library_signed(&stranger, "01a07da8-c2bb-83e5-b9a2-279e0d16bc49");
            let answer = post(&s, &token, "application/vcon", other).await;
            assert_eq!(answer.status(), 422, "another RSA key signed it");
            assert_eq!(problem(answer).await, "bad-signature", "the problem type");
        }

        /// core-05 6.2.1: "The Signature Object MUST contain a header and
        /// signature parameter".
        #[tokio::test]
        async fn a_signature_object_without_a_header_is_refused() {
            let (pair, policy) = signer("k1");
            let s = server_signing(policy).await;
            let mut body: serde_json::Value =
                serde_json::from_slice(&signed(&pair, "k1")).expect("JSON");
            body["signatures"][0]
                .as_object_mut()
                .expect("an object")
                .remove("header");
            let token = key(&s);
            let answer = post(
                &s,
                &token,
                "application/vcon",
                body.to_string().into_bytes(),
            )
            .await;
            assert_eq!(
                answer.status(),
                422,
                "the trusted key signed it, with no header"
            );
            assert_eq!(
                problem(answer).await,
                "bad-jws",
                "the members are checked before any signature is verified"
            );
        }

        fn key(s: &Server) -> String {
            s.tenants
                .create_key(
                    Actor::Cli,
                    Some(s.tenant),
                    Scopes::of(&[Scope::Write]),
                    "test",
                )
                .expect("a key")
                .token
        }

        async fn post(
            s: &Server,
            token: &str,
            content_type: &str,
            body: Vec<u8>,
        ) -> reqwest::Response {
            s.client()
                .post(s.url("/vcons"))
                .bearer_auth(token)
                .header("content-type", content_type)
                .body(body)
                .send()
                .await
                .expect("an answer")
        }

        #[tokio::test]
        async fn a_vcon_a_trusted_key_signed_is_stored() {
            let (pair, policy) = signer("k1");
            let s = server_signing(policy).await;
            let answer = post(&s, &key(&s), "application/vcon", signed(&pair, "k1")).await;
            assert_eq!(answer.status(), 201, "signed by the trusted key");
            assert_eq!(
                s.tenant_log("create")[0]["status"],
                201,
                "the store is in the audit log"
            );
        }

        #[tokio::test]
        async fn a_vcon_another_key_signed_is_refused_and_recorded() {
            let (_, policy) = signer("k1");
            let (stranger, _) = signer("k1");
            let s = server_signing(policy).await;
            let answer = post(&s, &key(&s), "application/vcon", signed(&stranger, "k1")).await;
            assert_eq!(answer.status(), 422, "a signature by another key");
            assert_eq!(problem(answer).await, "bad-signature", "the problem type");
            assert_eq!(
                s.tenant_log("create")[0]["status"],
                422,
                "the refusal is in the audit log"
            );
            let read = s
                .client()
                .get(s.url(&format!("/vcons/{UUID}")))
                .bearer_auth(
                    s.tenants
                        .create_key(Actor::Cli, Some(s.tenant), Scopes::of(&[Scope::Read]), "r")
                        .expect("a key")
                        .token,
                )
                .send()
                .await
                .expect("an answer");
            assert_eq!(read.status(), 404, "nothing was stored");
        }

        #[tokio::test]
        async fn a_gzipped_signed_vcon_is_checked_inflated() {
            use std::io::Write;
            let (pair, policy) = signer("k1");
            let (stranger, _) = signer("k1");
            let s = server_signing(policy).await;
            let gzip = |body: Vec<u8>| {
                let mut z =
                    flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                z.write_all(&body).expect("gzip");
                z.finish().expect("gzip")
            };
            let token = key(&s);
            let good = post(
                &s,
                &token,
                "application/vcon+gzip",
                gzip(signed(&pair, "k1")),
            )
            .await;
            assert_eq!(good.status(), 201, "signed by the trusted key");
            let bad = post(
                &s,
                &token,
                "application/vcon+gzip",
                gzip(signed(&stranger, "k1")),
            )
            .await;
            assert_eq!(problem(bad).await, "bad-signature", "signed by another");
        }

        #[tokio::test]
        async fn an_unsigned_vcon_needs_no_signature() {
            let (_, policy) = signer("k1");
            let s = server_signing(policy).await;
            let answer = post(&s, &key(&s), "application/vcon", VCON.as_bytes().to_vec()).await;
            assert_eq!(answer.status(), 201, "there is no signature to check");
        }

        /// `signatures.refuse_unsigned`: leaving the signature out is no way
        /// past the rule, plain or gzipped, by a create or a replace, and the
        /// refusal is not that of a bad signature.
        #[tokio::test]
        async fn an_unsigned_vcon_is_refused_when_every_one_must_be_signed() {
            use std::io::Write;
            let (pair, policy) = signer("k1");
            let (stranger, _) = signer("k1");
            let s = server_signing(Policy {
                refuse_unsigned: true,
                ..policy
            })
            .await;
            let token = key(&s);
            let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            z.write_all(VCON.as_bytes()).expect("gzip");
            for (content_type, body) in [
                ("application/vcon", VCON.as_bytes().to_vec()),
                ("application/vcon+gzip", z.finish().expect("gzip")),
            ] {
                let answer = post(&s, &token, content_type, body).await;
                assert_eq!(answer.status(), 422, "{content_type}: no signature");
                let document: serde_json::Value = answer.json().await.expect("a problem");
                assert_eq!(
                    document["type"], "https://vcon-server.com/problems/unsigned",
                    "{content_type}: a reason of its own"
                );
                assert_eq!(
                    document["detail"],
                    "The server stores only vCons that a key it trusts has signed, and this one \
                     has no signature.",
                    "{content_type}: and what is missing"
                );
            }
            assert_eq!(
                s.tenant_log("create")[0]["status"],
                422,
                "the refusal is in the audit log"
            );
            let other = post(&s, &token, "application/vcon", signed(&stranger, "k1")).await;
            assert_eq!(problem(other).await, "bad-signature", "signed by another");
            let stored = post(&s, &token, "application/vcon", signed(&pair, "k1")).await;
            assert_eq!(stored.status(), 201, "signed by the trusted key");
            let version = stored.headers()["etag"].clone();
            let replaced = s
                .client()
                .put(s.url(&format!("/vcons/{UUID}")))
                .bearer_auth(&token)
                .header("content-type", "application/vcon")
                .header("if-match", version)
                .body(VCON)
                .send()
                .await
                .expect("an answer");
            assert_eq!(replaced.status(), 422, "a replace is held to it too");
            assert_eq!(problem(replaced).await, "unsigned", "for the same reason");
        }

        #[tokio::test]
        async fn a_server_that_does_not_require_signatures_stores_any_signed_vcon() {
            let (stranger, _) = signer("k1");
            let s = server().await;
            let answer = post(&s, &key(&s), "application/vcon", signed(&stranger, "k1")).await;
            assert_eq!(
                answer.status(),
                201,
                "a signed vCon is taken without the check"
            );
        }

        /// The `signer` member of the newest `create` record, if any.
        fn signer_of_last_create(s: &Server) -> Option<serde_json::Value> {
            s.tenant_log("create")
                .last()
                .expect("a create")
                .get("signer")
                .cloned()
        }

        #[tokio::test]
        async fn an_accepted_signed_store_records_its_signer_as_verified() {
            let (pair, policy) = signer("k1");
            let s = server_signing(policy).await;
            let token = key(&s);
            let first = post(&s, &token, "application/vcon", signed(&pair, "k1")).await;
            assert_eq!(first.status(), 201, "stored");
            let again = post(&s, &token, "application/vcon", signed(&pair, "k1")).await;
            assert!(
                again.status().is_success(),
                "the same bytes are taken again"
            );
            let log = s.tenant_log("create");
            let want = json!({"alg": "EdDSA", "kid": "k1", "check": "verified"});
            assert_eq!(log[0]["signer"], want, "the first store: its signer");
            assert_eq!(log.len(), 2, "both accepted stores are recorded");
            assert_eq!(
                log[1]["signer"], want,
                "the same bytes stored again: the signer of that accepted store"
            );
        }

        /// The `Vcon-Signature` header of an answer, if it has one.
        fn named(answer: &reqwest::Response) -> Option<String> {
            let value = answer.headers().get("vcon-signature")?;
            Some(value.to_str().expect("ASCII").to_owned())
        }

        /// A key of ML-DSA-65 that signs as the `vcon` library does, and
        /// the key set that holds it.
        fn ml_dsa() -> (vcon::write::MlDsa, TrustedKeys) {
            let chain = vcon::write::Chain::X5u("https://example.com/chain.pem".to_owned());
            let signer = vcon::write::MlDsa::from_seed("ML-DSA-65", &[7; 32], chain);
            let signer = signer.expect("a key");
            let set = json!({"keys": [{"kty": "AKP", "alg": "ML-DSA-65",
                "pub": b64(signer.public_key())}]});
            let keys = TrustedKeys::from_jwks(&set.to_string()).expect("a key set");
            (signer, keys)
        }

        #[tokio::test]
        async fn an_ml_dsa_signature_is_checked_recorded_and_named_in_the_answer() {
            let (signer, keys) = ml_dsa();
            let require = true;
            let s = server_signing(Policy {
                require,
                refuse_unsigned: false,
                keys,
            })
            .await;
            let token = key(&s);
            let body = library_signed(&signer, "01a07da8-c2bb-83e5-b9a2-279e0d16bc46");
            for status in [201, 200] {
                let answer = post(&s, &token, "application/vcon", body.clone()).await;
                assert_eq!(answer.status(), status, "stored, then the same bytes again");
                assert_eq!(
                    named(&answer).as_deref(),
                    Some("ML-DSA-65;check=verified"),
                    "the algorithm and the check"
                );
            }
            assert_eq!(
                signer_of_last_create(&s),
                Some(json!({"alg": "ML-DSA-65", "kid": "", "check": "verified"})),
                "the record names it too"
            );
        }

        /// A signature with a `crit` is refused with its reason, and one
        /// that cannot be used, for its `crit` or its algorithm, does not
        /// refuse a vCon that a trusted key signed too.
        #[tokio::test]
        async fn a_crit_or_an_unknown_algorithm_refuses_its_own_signature_alone() {
            let (signer, keys) = ml_dsa();
            let require = true;
            let s = server_signing(Policy {
                require,
                refuse_unsigned: false,
                keys,
            })
            .await;
            let token = key(&s);
            let body = |id: &str| -> serde_json::Value {
                serde_json::from_slice(&library_signed(&signer, id)).expect("JSON")
            };
            let mut critical = body("01a07da8-c2bb-83e5-b9a2-279e0d16bc46");
            let good = critical["signatures"][0].clone();
            let header =
                |header: serde_json::Value| json!(URL_SAFE_NO_PAD.encode(header.to_string()));
            critical["signatures"][0]["protected"] =
                header(json!({"alg": "ML-DSA-65", "ext": 1, "crit": ["ext"]}));
            let send = |body: &serde_json::Value| {
                post(
                    &s,
                    &token,
                    "application/vcon",
                    body.to_string().into_bytes(),
                )
            };
            let answer = send(&critical).await;
            assert_eq!(answer.status(), 422, "ext is not known");
            let problem: serde_json::Value = answer.json().await.expect("JSON");
            assert_eq!(
                (&problem["type"], &problem["detail"]),
                (
                    &json!("https://vcon-server.com/problems/bad-signature"),
                    &json!(
                        "The server requires a signature by a key it trusts: the signature's \
                         crit names an extension that is not known here."
                    )
                ),
                "it says why"
            );
            let mut unknown = critical["signatures"][0].clone();
            unknown["protected"] = header(json!({"alg": "XYZ512"}));
            let mut beside = critical.clone();
            beside["signatures"] = json!([critical["signatures"][0], unknown, good]);
            assert_eq!(
                send(&beside).await.status(),
                201,
                "the third signature is the trusted key's"
            );
        }

        /// With ML-DSA alone allowed, a classical signature is refused as
        /// such, by whomever it is, and nothing falls back to it.
        #[tokio::test]
        async fn a_classical_signature_is_refused_where_only_ml_dsa_is_allowed() {
            let (signer, keys) = ml_dsa();
            let keys = keys
                .allowing(&[crate::signature::Algorithm::MlDsa65])
                .expect("its own algorithm");
            let require = true;
            let s = server_signing(Policy {
                require,
                refuse_unsigned: false,
                keys,
            })
            .await;
            let token = key(&s);
            let refused = library_signed(&Rs256::new(), "01a07da8-c2bb-83e5-b9a2-279e0d16bc46");
            let answer = post(&s, &token, "application/vcon", refused).await;
            assert_eq!(answer.status(), 422, "RS256 is not allowed");
            assert_eq!(named(&answer), None, "nothing was stored");
            let body: serde_json::Value = answer.json().await.expect("JSON");
            assert_eq!(
                (&body["type"], &body["detail"]),
                (
                    &json!("https://vcon-server.com/problems/bad-signature"),
                    &json!(
                        "The server requires a signature by a key it trusts: the signature's \
                         algorithm is not allowed."
                    )
                ),
                "it says why"
            );
            let taken = library_signed(&signer, "01a07da8-c2bb-83e5-b9a2-279e0d16bc47");
            let answer = post(&s, &token, "application/vcon", taken).await;
            assert_eq!(answer.status(), 201, "ML-DSA-65 is");
        }

        #[tokio::test]
        async fn the_answer_repeats_no_text_of_the_vcon_and_names_no_check_that_was_not_made() {
            let s = server().await;
            let token = key(&s);
            let pair = Ed25519KeyPair::generate().expect("generate");
            let answer = post(&s, &token, "application/vcon", signed(&pair, "k1")).await;
            assert_eq!(answer.status(), 201, "stored unchecked");
            assert_eq!(named(&answer).as_deref(), Some("EdDSA"), "no check");
            let signer = |alg: &str| crate::audit::chain::Signer {
                kid: String::new(),
                alg: alg.to_owned(),
                check: None,
            };
            for odd in ["", "PS512", "RS256\r\nx: y", "\u{e9}"] {
                assert_eq!(
                    super::super::claimed_algorithm(&signer(odd)),
                    "other",
                    "{odd:?}"
                );
            }
        }

        #[tokio::test]
        async fn a_refused_signed_store_records_no_signer() {
            let (_, policy) = signer("k1");
            let (stranger, _) = signer("k1");
            let s = server_signing(policy).await;
            let answer = post(&s, &key(&s), "application/vcon", signed(&stranger, "k1")).await;
            assert_eq!(answer.status(), 422, "refused");
            assert_eq!(
                s.tenant_log("create")[0].get("signer"),
                None,
                "a refused store states no signer"
            );
        }

        #[tokio::test]
        async fn trusted_keys_without_require_label_the_signer_unverified_and_refuse_nothing() {
            let (_, mut policy) = signer("k1");
            policy.require = false;
            let (stranger, _) = signer("k1");
            let s = server_signing(policy).await;
            let answer = post(&s, &key(&s), "application/vcon", signed(&stranger, "k1")).await;
            assert_eq!(answer.status(), 201, "nothing is refused without require");
            assert_eq!(
                signer_of_last_create(&s),
                Some(json!({"alg": "EdDSA", "kid": "k1", "check": "unverified"})),
                "a signer no trusted key signed for is unverified"
            );
        }

        #[tokio::test]
        async fn with_no_check_on_the_claim_is_recorded_without_a_check() {
            let (pair, _) = signer("k1");
            let s = server().await;
            post(&s, &key(&s), "application/vcon", signed(&pair, "k1")).await;
            assert_eq!(
                signer_of_last_create(&s),
                Some(json!({"alg": "EdDSA", "kid": "k1"})),
                "the claimed kid and alg, and no check member"
            );
        }

        #[tokio::test]
        async fn an_unsigned_store_records_no_signer() {
            let (_, policy) = signer("k1");
            let s = server_signing(policy).await;
            post(&s, &key(&s), "application/vcon", VCON.as_bytes().to_vec()).await;
            assert_eq!(
                s.tenant_log("create")[0].get("signer"),
                None,
                "an unsigned vCon has no signer"
            );
        }

        #[tokio::test]
        async fn a_replace_with_a_signed_body_records_its_signer() {
            let (pair, policy) = signer("k1");
            let s = server_signing(policy).await;
            let token = key(&s);
            let created = post(&s, &token, "application/vcon", VCON.as_bytes().to_vec()).await;
            let tag = created.headers()["etag"].to_str().expect("tag").to_owned();
            let two = VCON.replace("}", r#","subject":"two"}"#);
            let protected = b64(json!({"alg": "EdDSA", "kid": "k1"}).to_string().as_bytes());
            let payload = b64(two.as_bytes());
            let proof = pair.sign(format!("{protected}.{payload}").as_bytes());
            let body = json!({"payload": payload, "signatures": [{"protected": protected,
                "header": {"x5u": "https://example.com/chain.pem", "uuid": UUID},
                "signature": b64(proof.as_ref())}]})
            .to_string();
            let answer = s
                .client()
                .put(s.url(&format!("/vcons/{UUID}")))
                .bearer_auth(&token)
                .header("content-type", "application/vcon")
                .header("if-match", tag)
                .body(body)
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 200, "replaced");
            assert_eq!(
                s.tenant_log("replace")[0]["signer"],
                json!({"alg": "EdDSA", "kid": "k1", "check": "verified"}),
                "the replace states its signer"
            );
        }
    }

    mod by_uuid {
        use super::pipeline::{self, START, Server, problem};
        use crate::access::{Scope, Scopes};
        use crate::audit::Actor;
        use crate::ids::TenantId;
        use crate::retention::Retention;

        const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

        /// A server whose tenant takes the examples of draft -04 as they
        /// are written, with no `vcon` member: this module sends them byte
        /// for byte, signed form included.
        async fn server() -> Server {
            let s = pipeline::server().await;
            s.take_unversioned();
            s
        }

        /// [`server`], keeping vCons for `default` when the tenant sets no
        /// retention period.
        async fn server_keeping(default: Retention) -> Server {
            let s = pipeline::server_keeping(default).await;
            s.take_unversioned();
            s
        }

        fn fixture(name: &str) -> Vec<u8> {
            let path = format!(
                "{}/../vcon/tests/fixtures/ietf/{name}",
                env!("CARGO_MANIFEST_DIR")
            );
            std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
        }

        fn gzip(body: &[u8]) -> Vec<u8> {
            use std::io::Write;
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(body).expect("gzip");
            encoder.finish().expect("gzip")
        }

        /// A key of this tenant's with these scopes.
        fn key_in(s: &Server, tenant: TenantId, scopes: &[Scope]) -> String {
            s.tenants
                .create_key(Actor::Cli, Some(tenant), Scopes::of(scopes), "test")
                .expect("a key")
                .token
        }

        async fn get(s: &Server, token: &str, uuid: &str) -> reqwest::Response {
            s.client()
                .get(s.url(&format!("/vcons/{uuid}")))
                .bearer_auth(token)
                .send()
                .await
                .expect("an answer")
        }

        async fn post(s: &Server, token: &str, content_type: &str, body: Vec<u8>) -> String {
            let answer = s
                .client()
                .post(s.url("/vcons"))
                .bearer_auth(token)
                .header("content-type", content_type)
                .body(body)
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 201);
            answer.headers()["etag"].to_str().expect("ascii").to_owned()
        }

        /// An encrypted vCon of the examples' uuid, as core-05 6.3 lays one
        /// out. Core-04's own encrypted example, A.7, has `enc` in three
        /// headers and is refused (api/jose_routes.rs).
        fn encrypted() -> Vec<u8> {
            serde_json::json!({
                "unprotected": {"cty": "application/vcon", "enc": "A256CBC-HS512", "uuid": UUID},
                "recipients": [{"header": {"alg": "RSA-OAEP"}, "encrypted_key": "aw"}],
                "iv": "aXY",
                "ciphertext": "Y3Q",
                "tag": "dGFn",
            })
            .to_string()
            .into_bytes()
        }

        /// The three share one uuid, so each runs in its own tenant.
        #[tokio::test]
        async fn the_core_examples_come_back_byte_for_byte_plain_and_gzipped() {
            let s = server().await;
            let bodies = [
                ("A.4", fixture("ab_call_ext_rec.vcon")),
                ("A.6", fixture("ab_call_ext_rec_signed.vcon")),
                ("an encrypted vCon", encrypted()),
            ];
            for (n, (file, plain)) in bodies.into_iter().enumerate() {
                for gzipped in [false, true] {
                    let tenant = s
                        .tenants
                        .create(Actor::Cli, &format!("t{n}{gzipped}"), None)
                        .expect("a tenant");
                    // A.4 and A.6 are sent as draft -04 writes them, with
                    // no `vcon` member.
                    s.tenants
                        .set_settings(
                            Actor::Cli,
                            tenant,
                            &serde_json::json!({"unversioned_vcons": "accept"}),
                        )
                        .expect("a setting");
                    let token = key_in(&s, tenant, &[Scope::Write, Scope::Read]);
                    let (sent, content_type) = if gzipped {
                        (gzip(&plain), "application/vcon+gzip")
                    } else {
                        (plain.clone(), "application/vcon")
                    };
                    let tag = post(&s, &token, content_type, sent.clone()).await;
                    let answer = get(&s, &token, UUID).await;
                    assert_eq!(answer.status(), 200, "{file} {gzipped}");
                    assert_eq!(answer.headers()["content-type"], content_type);
                    assert_eq!(answer.headers()["etag"], tag.as_str());
                    assert!(answer.headers().get("content-encoding").is_none());
                    let got = answer.bytes().await.expect("body");
                    assert_eq!(got.as_ref(), sent.as_slice(), "{file} {gzipped}");
                }
            }
        }

        #[tokio::test]
        async fn a_uuid_is_found_in_either_case() {
            let s = server().await;
            let token = key_in(&s, s.tenant, &[Scope::Write, Scope::Read]);
            post(
                &s,
                &token,
                "application/vcon",
                fixture("ab_call_ext_rec.vcon"),
            )
            .await;
            let answer = get(&s, &token, &UUID.to_uppercase()).await;
            assert_eq!(answer.status(), 200);
        }

        #[tokio::test]
        async fn a_uuid_never_stored_is_not_found_and_a_deleted_one_is_gone() {
            let s = server().await;
            let token = key_in(&s, s.tenant, &[Scope::Write, Scope::Read]);
            let answer = get(&s, &token, UUID).await;
            assert_eq!(answer.status(), 404);
            assert_eq!(problem(answer).await, "not-found");
            post(
                &s,
                &token,
                "application/vcon",
                fixture("ab_call_ext_rec.vcon"),
            )
            .await;
            s.tenants
                .store(s.tenant)
                .expect("its store")
                .delete(
                    &crate::store::Caller {
                        key: crate::ids::KeyId([9; 8]),
                    },
                    UUID.parse().expect("uuid"),
                    crate::retention::Retention::Years(7),
                )
                .expect("deleted");
            let answer = get(&s, &token, UUID).await;
            assert_eq!(answer.status(), 410);
            assert_eq!(problem(answer).await, "gone");
        }

        #[tokio::test]
        async fn a_path_uuid_not_in_text_form_is_a_bad_request_and_recorded() {
            let s = server().await;
            let token = key_in(&s, s.tenant, &[Scope::Read]);
            let simple = UUID.replace('-', "");
            for bad in [
                "not-a-uuid".to_owned(),
                simple.clone(),
                format!("%7B{UUID}%7D"),
                format!("urn:uuid:{UUID}"),
                format!("{UUID}0"),
            ] {
                let answer = get(&s, &token, &bad).await;
                assert_eq!(answer.status(), 400, "{bad}");
                assert_eq!(problem(answer).await, "bad-path-uuid");
            }
            let refused = s.tenant_log("read");
            assert_eq!(refused.len(), 5);
            assert_eq!(refused[0]["status"], 400);
        }

        #[tokio::test]
        async fn a_key_without_read_is_forbidden() {
            let s = server().await;
            let token = key_in(&s, s.tenant, &[Scope::Write]);
            let answer = get(&s, &token, UUID).await;
            assert_eq!(answer.status(), 403);
        }

        #[tokio::test]
        async fn a_read_whose_record_fails_sends_nothing() {
            let s = server().await;
            let token = key_in(&s, s.tenant, &[Scope::Write, Scope::Read]);
            post(
                &s,
                &token,
                "application/vcon",
                fixture("ab_call_ext_rec.vcon"),
            )
            .await;
            s.tenants.store(s.tenant).expect("its store").break_audit();
            let answer = get(&s, &token, UUID).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");
        }

        #[tokio::test]
        async fn a_version_whose_file_is_missing_is_damaged() {
            let s = server().await;
            let token = key_in(&s, s.tenant, &[Scope::Write, Scope::Read]);
            let tag = post(
                &s,
                &token,
                "application/vcon",
                fixture("ab_call_ext_rec.vcon"),
            )
            .await;
            let object = s
                .dir()
                .join("tenants")
                .join(s.tenant.to_string())
                .join("objects")
                .join(&tag.trim_matches('"')[..2])
                .join(tag.trim_matches('"'));
            std::fs::remove_file(&object).expect("remove the object file");
            let answer = get(&s, &token, UUID).await;
            assert_eq!(answer.status(), 500);
            assert_eq!(problem(answer).await, "damaged");
        }

        async fn put(
            s: &Server,
            token: &str,
            uuid: &str,
            if_match: Option<&str>,
            body: Vec<u8>,
        ) -> reqwest::Response {
            let mut request = s
                .client()
                .put(s.url(&format!("/vcons/{uuid}")))
                .bearer_auth(token)
                .header("content-type", "application/vcon")
                .body(body);
            if let Some(tag) = if_match {
                request = request.header("if-match", tag);
            }
            request.send().await.expect("an answer")
        }

        /// A writer and reader in the fixture's tenant, with A.4 stored.
        async fn stored_a4(s: &Server) -> (String, String) {
            let token = key_in(s, s.tenant, &[Scope::Write, Scope::Read]);
            let tag = post(
                s,
                &token,
                "application/vcon",
                fixture("ab_call_ext_rec.vcon"),
            )
            .await;
            (token, tag)
        }

        /// An unsigned vCon may be replaced by its signed form, and a signed
        /// one is replaced by nothing.
        #[tokio::test]
        async fn a4_then_a6_by_put_and_a7_after_a6_conflicts() {
            let s = server().await;
            let (token, a4) = stored_a4(&s).await;
            let a6 = fixture("ab_call_ext_rec_signed.vcon");
            let answer = put(&s, &token, UUID, Some(&a4), a6.clone()).await;
            assert_eq!(answer.status(), 200);
            let new_tag = answer.headers()["etag"].to_str().expect("ascii").to_owned();
            assert_ne!(new_tag, a4);
            let read = get(&s, &token, UUID).await;
            assert_eq!(read.headers()["etag"], new_tag.as_str());
            assert_eq!(read.bytes().await.expect("body").as_ref(), a6.as_slice());

            let answer = put(&s, &token, UUID, Some(&new_tag), encrypted()).await;
            assert_eq!(answer.status(), 409);
            assert_eq!(problem(answer).await, "immutable");
        }

        #[tokio::test]
        async fn a_put_without_if_match_is_refused_and_recorded() {
            let s = server().await;
            let (token, _) = stored_a4(&s).await;
            let a6 = fixture("ab_call_ext_rec_signed.vcon");
            let answer = put(&s, &token, UUID, None, a6).await;
            assert_eq!(answer.status(), 428);
            assert_eq!(problem(answer).await, "precondition-required");
            assert_eq!(s.tenant_log("replace")[0]["status"], 428);
        }

        #[tokio::test]
        async fn an_if_match_that_does_not_name_the_current_version_fails() {
            let s = server().await;
            let (token, a4) = stored_a4(&s).await;
            let a6 = fixture("ab_call_ext_rec_signed.vcon");
            let weak = format!("W/{a4}");
            let listed = format!("{a4}, \"00000000000000000000000000000000\"");
            let stale = format!("\"{}\"", crate::ids::VersionId([7; 16]));
            for tag in [
                "*",
                weak.as_str(),
                listed.as_str(),
                "garbage",
                stale.as_str(),
            ] {
                let answer = put(&s, &token, UUID, Some(tag), a6.clone()).await;
                assert_eq!(answer.status(), 412, "{tag}");
                assert_eq!(problem(answer).await, "precondition-failed");
            }
            let current = get(&s, &token, UUID).await;
            assert_eq!(current.headers()["etag"], a4.as_str(), "nothing replaced");
        }

        #[tokio::test]
        async fn a_body_naming_another_uuid_is_unprocessable() {
            let s = server().await;
            let (token, a4) = stored_a4(&s).await;
            let (_, other) =
                crate::store::testing::vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc47", "x");
            let answer = put(&s, &token, UUID, Some(&a4), other).await;
            assert_eq!(answer.status(), 422);
            assert_eq!(problem(answer).await, "path-uuid-mismatch");
            assert_eq!(s.tenant_log("replace")[0]["status"], 422);
        }

        #[tokio::test]
        async fn a_put_to_a_uuid_never_stored_or_deleted_or_badly_written() {
            let s = server().await;
            let token = key_in(&s, s.tenant, &[Scope::Write, Scope::Read]);
            let tag = format!("\"{}\"", crate::ids::VersionId([7; 16]));
            let a4 = fixture("ab_call_ext_rec.vcon");
            let answer = put(&s, &token, UUID, Some(&tag), a4.clone()).await;
            assert_eq!(answer.status(), 404);
            assert_eq!(problem(answer).await, "not-found");

            let answer = put(&s, &token, "not-a-uuid", Some(&tag), a4.clone()).await;
            assert_eq!(answer.status(), 400);
            assert_eq!(problem(answer).await, "bad-path-uuid");

            let a4_tag = post(&s, &token, "application/vcon", a4.clone()).await;
            s.tenants
                .store(s.tenant)
                .expect("its store")
                .delete(
                    &crate::store::Caller {
                        key: crate::ids::KeyId([9; 8]),
                    },
                    UUID.parse().expect("uuid"),
                    crate::retention::Retention::Years(7),
                )
                .expect("deleted");
            let answer = put(&s, &token, UUID, Some(&a4_tag), a4).await;
            assert_eq!(answer.status(), 410);
            assert_eq!(problem(answer).await, "gone");
        }

        #[tokio::test]
        async fn a_put_needs_write_and_a_vcon_media_type() {
            let s = server().await;
            let (_, a4) = stored_a4(&s).await;
            let reader = key_in(&s, s.tenant, &[Scope::Read]);
            let a6 = fixture("ab_call_ext_rec_signed.vcon");
            let answer = put(&s, &reader, UUID, Some(&a4), a6.clone()).await;
            assert_eq!(answer.status(), 403);
            let writer = key_in(&s, s.tenant, &[Scope::Write]);
            let answer = s
                .client()
                .put(s.url(&format!("/vcons/{UUID}")))
                .bearer_auth(&writer)
                .header("content-type", "text/plain")
                .header("if-match", &a4)
                .body(a6)
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 415);
        }

        async fn delete(s: &Server, token: &str, uuid: &str) -> reqwest::Response {
            s.client()
                .delete(s.url(&format!("/vcons/{uuid}")))
                .bearer_auth(token)
                .send()
                .await
                .expect("an answer")
        }

        #[tokio::test]
        async fn a_delete_answers_204_again_and_again() {
            let s = server().await;
            let token = key_in(&s, s.tenant, &[Scope::Write, Scope::Read, Scope::Delete]);
            post(
                &s,
                &token,
                "application/vcon",
                fixture("ab_call_ext_rec.vcon"),
            )
            .await;
            for _ in 0..2 {
                let answer = delete(&s, &token, UUID).await;
                assert_eq!(answer.status(), 204);
                assert!(answer.bytes().await.expect("body").is_empty());
            }
            assert_eq!(get(&s, &token, UUID).await.status(), 410);
            let deletes = s.tenant_log("delete");
            assert_eq!(deletes.len(), 2, "Store records each");
        }

        #[tokio::test]
        async fn a_delete_of_a_uuid_never_stored_or_badly_written() {
            let s = server().await;
            let token = key_in(&s, s.tenant, &[Scope::Delete]);
            let answer = delete(&s, &token, UUID).await;
            assert_eq!(answer.status(), 404);
            assert_eq!(problem(answer).await, "not-found");
            let answer = delete(&s, &token, "not-a-uuid").await;
            assert_eq!(answer.status(), 400);
            assert_eq!(problem(answer).await, "bad-path-uuid");
            assert_eq!(
                s.tenant_log("delete").last().expect("recorded")["status"],
                400
            );
        }

        #[tokio::test]
        async fn a_delete_needs_the_delete_scope_and_its_record() {
            let s = server().await;
            let (writer, _) = stored_a4(&s).await;
            let answer = delete(&s, &writer, UUID).await;
            assert_eq!(answer.status(), 403);
            let deleter = key_in(&s, s.tenant, &[Scope::Delete]);
            s.tenants.store(s.tenant).expect("its store").break_audit();
            let answer = delete(&s, &deleter, UUID).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");
        }

        /// The purge records of `s`'s tenant whose actor is `token`'s key.
        fn purged_by(s: &Server, token: &str) -> usize {
            s.tenant_log("purge")
                .iter()
                .filter(|r| r["actor"] == token[4..20])
                .count()
        }

        #[tokio::test]
        async fn a_delete_erases_at_once_under_the_tenants_zero_period() {
            let s = server().await;
            s.tenants
                .set_retention(Actor::Cli, s.tenant, Some(Retention::Days(0)))
                .expect("set");
            let (_, _) = stored_a4(&s).await;
            let deleter = key_in(&s, s.tenant, &[Scope::Delete]);
            assert_eq!(delete(&s, &deleter, UUID).await.status(), 204);
            assert_eq!(purged_by(&s, &deleter), 1);
        }

        #[tokio::test]
        async fn a_delete_uses_the_server_default_when_the_tenant_sets_none() {
            let s = server_keeping(Retention::Days(0)).await;
            let (_, _) = stored_a4(&s).await;
            let deleter = key_in(&s, s.tenant, &[Scope::Delete]);
            assert_eq!(delete(&s, &deleter, UUID).await.status(), 204);
            assert_eq!(purged_by(&s, &deleter), 1);
        }

        #[tokio::test]
        async fn a_delete_keeps_a_young_vcon_for_legal_reads() {
            let s = server().await;
            let (_, _) = stored_a4(&s).await;
            let deleter = key_in(&s, s.tenant, &[Scope::Delete]);
            assert_eq!(delete(&s, &deleter, UUID).await.status(), 204);
            assert_eq!(purged_by(&s, &deleter), 0);
        }

        #[tokio::test]
        async fn a_delete_whose_period_cannot_be_read_deletes_nothing() {
            let s = server().await;
            let (_, _) = stored_a4(&s).await;
            s.tenants
                .conn_for_test()
                .execute(
                    "UPDATE tenant SET retention = '7w' WHERE id = ?1",
                    [s.tenant.0],
                )
                .expect("damaged");
            let token = key_in(&s, s.tenant, &[Scope::Delete, Scope::Read]);
            let answer = delete(&s, &token, UUID).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "unavailable");
            assert_eq!(get(&s, &token, UUID).await.status(), 200);
            assert_eq!(
                s.tenant_log("delete").last().expect("recorded")["status"],
                503
            );
        }

        async fn health(s: &Server, token: Option<&str>) -> reqwest::Response {
            let mut request = s.client().get(s.url("/health"));
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            request.send().await.expect("an answer")
        }

        #[tokio::test]
        async fn health_needs_a_key_of_any_scope_and_is_counted() {
            let s = server().await;
            assert_eq!(health(&s, None).await.status(), 401);
            let reader = key_in(&s, s.tenant, &[Scope::Read]);
            for _ in 0..2 {
                let answer = health(&s, Some(&reader)).await;
                assert_eq!(answer.status(), 200);
                assert_eq!(answer.headers()["content-type"], "application/json");
            }
            let counted = s.tenant_log("health");
            assert_eq!(counted.len(), 1, "one record a minute");
            assert_eq!(counted[0]["count"], 2);
            assert_eq!(counted[0]["status"], 200);
            // The last second of the minute still counts in it; the next
            // minute starts a record of its own.
            s.clock.set(START + time::Duration::seconds(59));
            health(&s, Some(&reader)).await;
            s.clock.set(START + time::Duration::minutes(1));
            health(&s, Some(&reader)).await;
            let counted = s.tenant_log("health");
            assert_eq!(
                counted
                    .iter()
                    .map(|r| (
                        r["at"].as_str().expect("at"),
                        r["count"].as_u64().expect("count")
                    ))
                    .collect::<Vec<_>>(),
                [("2026-10-23T12:00:00Z", 3), ("2026-10-23T12:01:00Z", 1)],
                "a record counts the requests of its minute only"
            );

            let operator = s
                .tenants
                .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
                .expect("made")
                .token;
            assert_eq!(health(&s, Some(&operator)).await.status(), 200);
            let admin: Vec<_> = s
                .tenants
                .admin_records()
                .into_iter()
                .filter(|r| r["action"] == "health")
                .collect();
            assert_eq!(admin.len(), 1);
            assert_eq!(admin[0]["actor"], operator[4..20]);
        }

        #[tokio::test]
        async fn health_is_unavailable_when_the_catalog_does_not_answer() {
            let s = server().await;
            let reader = key_in(&s, s.tenant, &[Scope::Read]);
            s.tenants
                .conn_for_test()
                .execute_batch("ALTER TABLE tenant RENAME TO gone")
                .expect("lose the table");
            let answer = health(&s, Some(&reader)).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "unavailable");
        }

        #[tokio::test]
        async fn health_whose_count_fails_is_unavailable() {
            let s = server().await;
            let operator = s
                .tenants
                .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
                .expect("made")
                .token;
            s.tenants.break_audit();
            let answer = health(&s, Some(&operator)).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");
        }
    }

    /// `GET /openapi.json`: the description, to any valid key.
    mod openapi_route {
        use super::pipeline::{Server, problem, server};
        use crate::access::{Scope, Scopes};
        use crate::audit::Actor;

        async fn get(s: &Server, token: Option<&str>) -> reqwest::Response {
            let mut request = s.client().get(s.url("/openapi.json"));
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            request.send().await.expect("an answer")
        }

        fn admin_openapi_records(s: &Server) -> usize {
            let mut out = Vec::new();
            s.tenants.export_admin(None, &mut out).expect("export");
            String::from_utf8(out)
                .expect("UTF-8")
                .lines()
                .filter(|l| l.contains("\"action\":\"openapi\""))
                .count()
        }

        #[tokio::test]
        async fn any_valid_key_gets_the_description_as_compiled_and_it_is_recorded() {
            let s = server().await;
            let operator = s
                .tenants
                .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
                .expect("an operator key")
                .token;
            for token in [s.key(&[Scope::Read]), s.key(&[Scope::Write]), operator] {
                let answer = get(&s, Some(&token)).await;
                assert_eq!(answer.status(), 200);
                assert_eq!(answer.headers()["content-type"], "application/json");
                assert_eq!(answer.text().await.expect("text"), super::super::OPENAPI);
            }
            let recorded = s.tenant_log("openapi");
            assert_eq!(recorded.len(), 2, "the two tenant keys");
            assert!(recorded.iter().all(|r| r["status"] == 200));
            assert_eq!(admin_openapi_records(&s), 1, "the operator key");
        }

        #[tokio::test]
        async fn no_key_is_401_and_a_read_that_cannot_be_recorded_503() {
            let s = server().await;
            let answer = get(&s, None).await;
            assert_eq!(answer.status(), 401);
            assert_eq!(problem(answer).await, "unauthorized");
            let reader = s.key(&[Scope::Read]);
            s.tenants.store(s.tenant).expect("its store").break_audit();
            let answer = get(&s, Some(&reader)).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");
        }

        #[tokio::test]
        async fn a_key_of_a_closing_tenant_is_503() {
            let s = server().await;
            let reader = s.key(&[Scope::Read]);
            s.tenants.close(s.tenant);
            let answer = get(&s, Some(&reader)).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "unavailable");
        }
    }

    /// `GET /audit` and `GET /admin/audit`: a log a page at a time, as the
    /// command line exports it.
    mod audit_routes {
        use super::pipeline::{Server, problem, server};
        use crate::access::{Scope, Scopes};
        use crate::audit::Actor;
        use crate::store::testing::vcon;

        fn operator(s: &Server) -> String {
            s.tenants
                .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
                .expect("an operator key")
                .token
        }

        async fn get(s: &Server, path: &str, token: Option<&str>) -> reqwest::Response {
            let mut request = s.client().get(s.url(path));
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            request.send().await.expect("an answer")
        }

        async fn body(answer: reqwest::Response) -> Vec<u8> {
            assert_eq!(answer.status(), 200);
            assert_eq!(answer.headers()["content-type"], "application/jsonl");
            answer.bytes().await.expect("body").to_vec()
        }

        /// The tenant's log as `audit export --tenant` writes it.
        fn tenant_export(s: &Server, since: Option<i64>) -> Vec<u8> {
            let mut out = Vec::new();
            s.tenants
                .store(s.tenant)
                .expect("its store")
                .export(since, &mut out)
                .expect("export");
            out
        }

        fn admin_export(s: &Server) -> Vec<u8> {
            let mut out = Vec::new();
            s.tenants.export_admin(None, &mut out).expect("export");
            out
        }

        async fn three_stored(s: &Server) {
            let writer = s.key(&[Scope::Write]);
            for n in 1..=3 {
                let answer = s
                    .client()
                    .post(s.url("/vcons"))
                    .bearer_auth(&writer)
                    .header("content-type", "application/vcon")
                    .body(vcon(&format!("01a07da8-c2bb-83e5-b9a2-{n:012x}"), "x").1)
                    .send()
                    .await
                    .expect("an answer");
                assert_eq!(answer.status(), 201);
            }
        }

        #[tokio::test]
        async fn the_tenant_log_is_its_export_byte_for_byte_a_page_at_a_time() {
            let s = server().await;
            three_stored(&s).await;
            let auditor = s.key(&[Scope::Audit]);
            let before = tenant_export(&s, None);
            assert_eq!(body(get(&s, "/audit", Some(&auditor)).await).await, before);
            let lines: Vec<&[u8]> = before.split_inclusive(|b| *b == b'\n').collect();
            assert_eq!(
                body(get(&s, "/audit?after=1&limit=2", Some(&auditor)).await).await,
                lines[1..3].concat()
            );
            // The reads are recorded, each after its own page.
            let reads = s.tenant_log("audit_read");
            assert_eq!(reads.len(), 2);
            assert!(reads.iter().all(|r| r["status"] == 200));
            // The page is the log as it stood before the read, which then
            // records itself after it.
            let after = 3;
            let expected = tenant_export(&s, Some(after));
            assert!(
                !expected.is_empty(),
                "three stores and two reads leave records past seq 3"
            );
            let page = body(get(&s, &format!("/audit?after={after}"), Some(&auditor)).await).await;
            assert_eq!(
                page, expected,
                "the page is every record after seq 3, whole"
            );
        }

        #[tokio::test]
        async fn the_admin_log_is_its_export_byte_for_byte() {
            let s = server().await;
            let op = operator(&s);
            let before = admin_export(&s);
            assert!(!before.is_empty(), "the tenant's creation, at least");
            assert_eq!(body(get(&s, "/admin/audit", Some(&op)).await).await, before);
            let lines: Vec<&[u8]> = before.split_inclusive(|b| *b == b'\n').collect();
            assert_eq!(
                body(get(&s, "/admin/audit?limit=1", Some(&op)).await).await,
                lines[0]
            );
            let mut recorded = Vec::new();
            s.tenants.export_admin(None, &mut recorded).expect("export");
            let reads = String::from_utf8(recorded)
                .expect("UTF-8")
                .lines()
                .filter(|l| l.contains("\"action\":\"audit_read\""))
                .count();
            assert_eq!(reads, 2);
        }

        #[tokio::test]
        async fn the_tenant_log_needs_a_tenant_key_with_audit() {
            let s = server().await;
            assert_eq!(get(&s, "/audit", None).await.status(), 401);
            for scopes in [
                &[Scope::Read][..],
                &[Scope::Legal],
                &[Scope::Write, Scope::Delete],
            ] {
                let answer = get(&s, "/audit", Some(&s.key(scopes))).await;
                assert_eq!(answer.status(), 403, "{scopes:?}");
                assert_eq!(problem(answer).await, "forbidden");
            }
            let answer = get(&s, "/audit", Some(&operator(&s))).await;
            assert_eq!(answer.status(), 403, "an operator key");
            let refused = s.tenant_log("audit_read");
            assert_eq!(refused.len(), 3, "the tenant keys' refusals");
            assert!(refused.iter().all(|r| r["status"] == 403));
        }

        #[tokio::test]
        async fn the_admin_log_needs_an_operator_key() {
            let s = server().await;
            assert_eq!(get(&s, "/admin/audit", None).await.status(), 401);
            let every = s.key(&[
                Scope::Write,
                Scope::Read,
                Scope::Delete,
                Scope::Legal,
                Scope::Audit,
            ]);
            let answer = get(&s, "/admin/audit", Some(&every)).await;
            assert_eq!(answer.status(), 403);
            assert_eq!(problem(answer).await, "forbidden");
            assert_eq!(s.tenant_log("audit_read").len(), 1, "recorded");
        }

        #[tokio::test]
        async fn a_query_the_routes_do_not_take_is_a_bad_query_and_recorded() {
            let s = server().await;
            let auditor = s.key(&[Scope::Audit]);
            let op = operator(&s);
            let bad = [
                "?since=3",
                "?after=-1",
                "?limit=0",
                "?limit=10001",
                "?after=1&after=2",
            ];
            for query in bad {
                for (path, token) in [("/audit", &auditor), ("/admin/audit", &op)] {
                    let answer = get(&s, &format!("{path}{query}"), Some(token)).await;
                    assert_eq!(answer.status(), 400, "{path}{query}");
                    assert_eq!(problem(answer).await, "bad-query");
                }
            }
            let refused = s.tenant_log("audit_read");
            assert_eq!(refused.len(), bad.len());
            assert!(refused.iter().all(|r| r["status"] == 400));
            let mut admin = Vec::new();
            s.tenants.export_admin(None, &mut admin).expect("export");
            let admin_refused = String::from_utf8(admin)
                .expect("UTF-8")
                .lines()
                .filter(|l| l.contains("\"action\":\"audit_read\"") && l.contains("\"status\":400"))
                .count();
            assert_eq!(admin_refused, bad.len());
        }

        #[tokio::test]
        async fn a_read_that_cannot_be_recorded_is_503() {
            let s = server().await;
            let auditor = s.key(&[Scope::Audit]);
            let op = operator(&s);
            s.tenants.store(s.tenant).expect("its store").break_audit();
            let answer = get(&s, "/audit", Some(&auditor)).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");
            s.tenants.break_audit();
            let answer = get(&s, "/admin/audit", Some(&op)).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");
        }

        // The checkpoint routes.

        fn tick(s: &Server) {
            s.tenants.checkpoint_tick(
                std::time::Duration::from_secs(120),
                crate::audit::checkpoint::SignatureScheme::Ed25519,
                None,
                &|| false,
            );
        }

        fn lines(bytes: &[u8]) -> Vec<serde_json::Value> {
            std::str::from_utf8(bytes)
                .expect("text")
                .lines()
                .map(|l| serde_json::from_str(l).expect("a JSON line"))
                .collect()
        }

        #[tokio::test]
        async fn the_tenant_checkpoints_are_served_with_the_server_checkpoint_of_each() {
            let s = server().await;
            three_stored(&s).await;
            tick(&s);
            let auditor = s.key(&[Scope::Audit]);
            let served = lines(&body(get(&s, "/audit/checkpoints", Some(&auditor)).await).await);
            assert_eq!(served.len(), 1, "one checkpoint: {served:?}");
            let (n, _) = s
                .tenants
                .store(s.tenant)
                .expect("its store")
                .newest_checkpoint()
                .expect("read")
                .expect("one");
            assert_eq!(served[0]["n"], n, "the newest checkpoint");
            assert_eq!(served[0]["server"]["n"], 1, "covered by the first");
        }

        /// Held by mutation B26: a tenant checkpoint that a later server
        /// checkpoint covers again names the first.
        #[tokio::test]
        async fn a_checkpoint_covered_twice_names_the_first_server_checkpoint() {
            let s = server().await;
            three_stored(&s).await;
            tick(&s);
            // Only the admin log changes: the second server checkpoint
            // covers the tenant's same checkpoint.
            operator(&s);
            tick(&s);
            assert_eq!(
                s.tenants.server_checkpoints().expect("read").len(),
                2,
                "two server checkpoints"
            );
            let auditor = s.key(&[Scope::Audit]);
            let served = lines(&body(get(&s, "/audit/checkpoints", Some(&auditor)).await).await);
            assert_eq!(served.len(), 1, "one tenant checkpoint: {served:?}");
            assert_eq!(served[0]["server"]["n"], 1, "the first that covers it");
        }

        #[tokio::test]
        async fn the_tenant_checkpoints_after_a_number_are_served() {
            let s = server().await;
            three_stored(&s).await;
            tick(&s);
            three_stored_more(&s).await;
            tick(&s);
            let auditor = s.key(&[Scope::Audit]);
            let all = lines(&body(get(&s, "/audit/checkpoints", Some(&auditor)).await).await);
            assert_eq!(all.len(), 2, "two checkpoints: {all:?}");
            let first = all[0]["n"].as_u64().expect("n");
            let after = lines(
                &body(
                    get(
                        &s,
                        &format!("/audit/checkpoints?after={first}"),
                        Some(&auditor),
                    )
                    .await,
                )
                .await,
            );
            assert_eq!(after, all[1..].to_vec(), "only the second");
        }

        #[tokio::test]
        async fn a_tenant_with_no_checkpoint_gets_an_empty_page() {
            let s = server().await;
            let auditor = s.key(&[Scope::Audit]);
            assert_eq!(
                body(get(&s, "/audit/checkpoints", Some(&auditor)).await).await,
                b"",
                "nothing yet"
            );
        }

        #[tokio::test]
        async fn a_checkpoint_query_that_is_not_a_number_is_400() {
            let s = server().await;
            let (auditor, op) = (s.key(&[Scope::Audit]), operator(&s));
            for (path, token) in [
                ("/audit/checkpoints?after=x", &auditor),
                ("/audit/checkpoints?limit=1", &auditor),
                ("/admin/audit/checkpoints?after=-1", &op),
                ("/audit/checkpoint-keys?after=1", &auditor),
                ("/admin/audit/checkpoint-keys?after=1", &op),
            ] {
                let answer = get(&s, path, Some(token)).await;
                assert_eq!(answer.status(), 400, "{path}");
                assert_eq!(problem(answer).await, "bad-query", "{path}");
            }
        }

        // An after past i64::MAX is a number no log reaches and no catalog
        // reads (its count columns are i64): refused as bad-query, as
        // GET /audit's after is, not answered 503 audit-failed by the read
        // (found by the API schema fuzz on the audit-chain branch).
        #[tokio::test]
        async fn a_checkpoint_after_past_i64_max_is_400_on_both_routes() {
            let s = server().await;
            three_stored(&s).await;
            tick(&s);
            let (auditor, op) = (s.key(&[Scope::Audit]), operator(&s));
            for (path, token) in [
                ("/audit/checkpoints?after=9223372036854775808", &auditor),
                ("/admin/audit/checkpoints?after=9223372036854775808", &op),
            ] {
                let answer = get(&s, path, Some(token)).await;
                assert_eq!(answer.status(), 400, "{path}");
                assert_eq!(problem(answer).await, "bad-query", "{path}");
            }
        }

        #[tokio::test]
        async fn a_checkpoint_after_of_u64_max_is_400() {
            let s = server().await;
            let auditor = s.key(&[Scope::Audit]);
            let answer = get(
                &s,
                "/audit/checkpoints?after=18446744073709551615",
                Some(&auditor),
            )
            .await;
            assert_eq!(answer.status(), 400, "u64::MAX");
            assert_eq!(problem(answer).await, "bad-query", "u64::MAX");
        }

        #[tokio::test]
        async fn a_checkpoint_after_of_i64_max_is_served_and_covers_nothing() {
            let s = server().await;
            three_stored(&s).await;
            tick(&s);
            let (auditor, op) = (s.key(&[Scope::Audit]), operator(&s));
            for (path, token) in [
                ("/audit/checkpoints?after=9223372036854775807", &auditor),
                ("/admin/audit/checkpoints?after=9223372036854775807", &op),
            ] {
                let answer = get(&s, path, Some(token)).await;
                assert_eq!(answer.status(), 200, "{path}");
                assert!(
                    lines(&body(answer).await).is_empty(),
                    "no checkpoint covers more: {path}"
                );
            }
        }

        #[tokio::test]
        async fn the_tenant_signing_keys_are_served_and_sign_its_checkpoints() {
            let s = server().await;
            three_stored(&s).await;
            tick(&s);
            let auditor = s.key(&[Scope::Audit]);
            let keys = lines(&body(get(&s, "/audit/checkpoint-keys", Some(&auditor)).await).await);
            assert_eq!(keys.len(), 1, "one key: {keys:?}");
            assert_eq!(keys[0]["ordinal"], 0, "the first key");
            let served = lines(&body(get(&s, "/audit/checkpoints", Some(&auditor)).await).await);
            assert_eq!(
                served[0]["key_id"], keys[0]["key_id"],
                "the checkpoint names the key served"
            );
        }

        #[tokio::test]
        async fn the_admin_checkpoints_and_keys_are_served_to_an_operator() {
            let s = server().await;
            tick(&s);
            let op = operator(&s);
            let served = lines(&body(get(&s, "/admin/audit/checkpoints", Some(&op)).await).await);
            assert_eq!(served.len(), 1, "the admin log's checkpoint: {served:?}");
            assert_eq!(served[0]["server"]["n"], 1, "covered by the first");
            let keys = lines(&body(get(&s, "/admin/audit/checkpoint-keys", Some(&op)).await).await);
            assert_eq!(keys.len(), 1, "the admin log's key: {keys:?}");
            assert_eq!(served[0]["key_id"], keys[0]["key_id"], "it signs them");
        }

        #[tokio::test]
        async fn the_tenant_and_admin_checkpoints_differ() {
            let s = server().await;
            three_stored(&s).await;
            tick(&s);
            let (auditor, op) = (s.key(&[Scope::Audit]), operator(&s));
            assert_ne!(
                body(get(&s, "/audit/checkpoints", Some(&auditor)).await).await,
                body(get(&s, "/admin/audit/checkpoints", Some(&op)).await).await,
                "each route serves its own log"
            );
        }

        #[tokio::test]
        async fn the_checkpoint_routes_need_their_scope() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let auditor = s.key(&[Scope::Audit]);
            for path in ["/audit/checkpoints", "/audit/checkpoint-keys"] {
                assert_eq!(get(&s, path, None).await.status(), 401, "{path}");
                assert_eq!(get(&s, path, Some(&writer)).await.status(), 403, "{path}");
            }
            for path in ["/admin/audit/checkpoints", "/admin/audit/checkpoint-keys"] {
                assert_eq!(get(&s, path, None).await.status(), 401, "{path}");
                assert_eq!(get(&s, path, Some(&auditor)).await.status(), 403, "{path}");
            }
        }

        async fn three_stored_more(s: &Server) {
            let writer = s.key(&[Scope::Write]);
            for n in 4..=6 {
                let answer = s
                    .client()
                    .post(s.url("/vcons"))
                    .bearer_auth(&writer)
                    .header("content-type", "application/vcon")
                    .body(vcon(&format!("01a07da8-c2bb-83e5-b9a2-{n:012x}"), "x").1)
                    .send()
                    .await
                    .expect("an answer");
                assert_eq!(answer.status(), 201, "vCon {n} stored");
            }
        }
    }

    /// `GET /vcons`: a tenant's live vCons, a page at a time.
    mod list {
        use serde_json::Value;

        use super::pipeline::{START, Server, problem, server};
        use crate::access::{Scope, Scopes};
        use crate::audit::Actor;
        use crate::ids::TenantId;
        use crate::store::testing::vcon;

        fn uuid(n: u32) -> String {
            format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
        }

        fn key_of(s: &Server, tenant: TenantId, scopes: &[Scope]) -> String {
            s.tenants
                .create_key(Actor::Cli, Some(tenant), Scopes::of(scopes), "test")
                .expect("a key")
                .token
        }

        /// Stores vCon `n` with `writer` and returns its tag, unquoted.
        async fn stored(s: &Server, writer: &str, n: u32) -> String {
            let answer = s
                .client()
                .post(s.url("/vcons"))
                .bearer_auth(writer)
                .header("content-type", "application/vcon")
                .body(vcon(&uuid(n), "listed").1)
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 201);
            answer.headers()["etag"]
                .to_str()
                .expect("text")
                .trim_matches('"')
                .to_owned()
        }

        async fn list(s: &Server, token: Option<&str>, query: &str) -> reqwest::Response {
            let mut request = s.client().get(s.url(&format!("/vcons{query}")));
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            request.send().await.expect("an answer")
        }

        async fn page(s: &Server, reader: &str, query: &str) -> Value {
            let answer = list(s, Some(reader), query).await;
            assert_eq!(answer.status(), 200, "{query}");
            assert_eq!(answer.headers()["content-type"], "application/json");
            serde_json::from_str(&answer.text().await.expect("text")).expect("JSON")
        }

        fn uuids(page: &Value) -> Vec<String> {
            page["vcons"]
                .as_array()
                .expect("a list")
                .iter()
                .map(|v| v["uuid"].as_str().expect("a uuid").to_owned())
                .collect()
        }

        /// Every vCon the reader's pages list, following `next`.
        async fn every_page(s: &Server, reader: &str, limit: u32) -> Vec<String> {
            let mut seen = Vec::new();
            let mut query = format!("?limit={limit}");
            for _ in 0..100 {
                let page = page(s, reader, &query).await;
                seen.extend(uuids(&page));
                match page["next"].as_str() {
                    Some(cursor) => query = format!("?limit={limit}&cursor={cursor}"),
                    None => return seen,
                }
            }
            panic!("the cursors end")
        }

        #[tokio::test]
        async fn the_list_is_newest_first_with_each_tag_and_time() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            let mut tags = Vec::new();
            for n in 1..=3 {
                tags.push(stored(&s, &writer, n).await);
            }
            let reader = s.key(&[Scope::Read]);
            let page = page(&s, &reader, "").await;
            assert_eq!(uuids(&page), [3, 2, 1].map(uuid));
            assert_eq!(page["next"], Value::Null);
            for (listed, tag) in page["vcons"]
                .as_array()
                .expect("a list")
                .iter()
                .zip(tags.iter().rev())
            {
                assert_eq!(listed["version"], tag.as_str());
                assert_eq!(listed["stored_at"], listed["updated_at"]);
                let at = listed["stored_at"].as_str().expect("a time");
                assert!(at.ends_with('Z'), "{at}");
            }
            let recorded = s.tenant_log("list");
            assert_eq!(recorded.len(), 1);
            assert_eq!(recorded[0]["status"], 200);
        }

        #[tokio::test]
        async fn paging_returns_each_vcon_once_and_a_deleted_one_never() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            for n in 1..=7 {
                stored(&s, &writer, n).await;
            }
            let deleted = s
                .client()
                .delete(s.url(&format!("/vcons/{}", uuid(4))))
                .bearer_auth(s.key(&[Scope::Delete]))
                .send()
                .await
                .expect("an answer");
            assert_eq!(deleted.status(), 204);
            let reader = s.key(&[Scope::Read]);
            for limit in [1, 2, 3, 6, 7, 100] {
                assert_eq!(
                    every_page(&s, &reader, limit).await,
                    [7, 6, 5, 3, 2, 1].map(uuid),
                    "limit {limit}"
                );
            }
        }

        #[tokio::test]
        async fn a_tenant_lists_its_own_vcons_never_another_tenants() {
            let s = server().await;
            let beta = s.tenants.create(Actor::Cli, "beta", None).expect("made");
            let acme_writer = s.key(&[Scope::Write]);
            let beta_writer = key_of(&s, beta, &[Scope::Write]);
            // Stored a second apart, acme's first: 1, 3, 5, then beta's
            // 2, 3, 4. vCon 3 is held by both tenants, each its own.
            let mut at = START;
            for (writer, n) in [(&acme_writer, 1), (&acme_writer, 3), (&acme_writer, 5)]
                .into_iter()
                .chain([(&beta_writer, 2), (&beta_writer, 3), (&beta_writer, 4)])
            {
                at += time::Duration::SECOND;
                s.clock.set(at);
                stored(&s, writer, n).await;
            }
            let acme = s.key(&[Scope::Read]);
            let beta_reader = key_of(&s, beta, &[Scope::Read]);
            assert_eq!(every_page(&s, &acme, 1).await, [5, 3, 1].map(uuid));
            assert_eq!(every_page(&s, &beta_reader, 1).await, [4, 3, 2].map(uuid));
            // A cursor from the other tenant's list only sets a place.
            let beta_page = page(&s, &beta_reader, "?limit=1").await;
            let cursor = beta_page["next"].as_str().expect("a cursor");
            // Beta's first, vCon 4, was stored after all of acme's, so the
            // place is before every acme vCon.
            let mixed = page(&s, &acme, &format!("?cursor={cursor}")).await;
            assert_eq!(
                uuids(&mixed),
                [5, 3, 1].map(uuid),
                "a foreign cursor sets a place in this tenant's list, and lists all of it after"
            );
        }

        #[tokio::test]
        async fn since_and_until_bound_the_first_store_time() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            stored(&s, &writer, 1).await;
            let reader = s.key(&[Scope::Read]);
            let first = page(&s, &reader, "").await;
            let at = first["vcons"][0]["stored_at"]
                .as_str()
                .expect("a time")
                .to_owned();
            let at = at.replace(':', "%3A");
            assert_eq!(
                uuids(&page(&s, &reader, &format!("?since={at}")).await),
                vec![uuid(1)]
            );
            assert_eq!(
                uuids(&page(&s, &reader, &format!("?until={at}")).await),
                Vec::<String>::new()
            );
        }

        /// A time past the nanoseconds the catalog holds (about 1677 to
        /// 2262) is still an RFC 3339 time, as openapi.json says: it was
        /// 400 bad-query (API-FUZZ-9, found by the API schema fuzz). Such a
        /// bound now means what it says of every stored vCon.
        #[tokio::test]
        async fn a_time_past_the_catalogs_range_bounds_as_it_says() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            stored(&s, &writer, 1).await;
            let reader = s.key(&[Scope::Read]);
            let all = vec![uuid(1)];
            let none = Vec::<String>::new();
            for (query, want) in [
                ("?since=2263-01-01T00%3A00%3A00Z", &none),
                ("?until=2263-01-01T00%3A00%3A00Z", &all),
                ("?since=1600-01-01T00%3A00%3A00Z", &all),
                ("?until=1600-01-01T00%3A00%3A00Z", &none),
                (
                    "?since=9999-12-31T23%3A59%3A59Z&until=0001-01-01T00%3A00%3A00Z",
                    &none,
                ),
            ] {
                assert_eq!(&uuids(&page(&s, &reader, query).await), want, "{query}");
            }
        }

        #[tokio::test]
        async fn a_query_the_route_does_not_take_is_a_bad_query_and_recorded() {
            let s = server().await;
            let reader = s.key(&[Scope::Read]);
            let bad = [
                "?offset=2",
                "?limit=0",
                "?limit=1001",
                "?limit=ten",
                "?limit=1&limit=2",
                "?cursor=nope",
                "?since=yesterday",
                "?until=2026-10-25",
            ];
            for query in bad {
                let answer = list(&s, Some(&reader), query).await;
                assert_eq!(answer.status(), 400, "{query}");
                assert_eq!(problem(answer).await, "bad-query", "{query}");
            }
            let recorded = s.tenant_log("list");
            assert_eq!(recorded.len(), bad.len());
            assert!(recorded.iter().all(|r| r["status"] == 400));
        }

        #[tokio::test]
        async fn the_list_needs_a_tenant_key_with_read() {
            let s = server().await;
            let answer = list(&s, None, "").await;
            assert_eq!(answer.status(), 401);
            for scopes in [&[Scope::Write][..], &[Scope::Delete], &[Scope::Legal]] {
                let answer = list(&s, Some(&s.key(scopes)), "").await;
                assert_eq!(answer.status(), 403, "{scopes:?}");
                assert_eq!(problem(answer).await, "forbidden");
            }
            let operator = s
                .tenants
                .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
                .expect("an operator key")
                .token;
            let answer = list(&s, Some(&operator), "").await;
            assert_eq!(answer.status(), 403);
            let recorded = s.tenant_log("list");
            assert_eq!(recorded.len(), 3, "the tenant keys' refusals");
            assert!(recorded.iter().all(|r| r["status"] == 403));
        }

        #[tokio::test]
        async fn damage_is_500_and_a_list_that_cannot_be_recorded_503() {
            let s = server().await;
            let writer = s.key(&[Scope::Write]);
            stored(&s, &writer, 1).await;
            let reader = s.key(&[Scope::Read]);
            let store = s.tenants.store(s.tenant).expect("its store");
            store
                .conn_for_test()
                .execute("DELETE FROM version", [])
                .expect("damaged");
            let answer = list(&s, Some(&reader), "").await;
            assert_eq!(answer.status(), 500);
            assert_eq!(problem(answer).await, "damaged");
            store.break_audit();
            let answer = list(&s, Some(&reader), "").await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");
        }
    }

    /// `GET /key`: a key learns its own id, tenant and scopes, and the
    /// request is recorded before the answer goes out.
    mod key_info {
        use serde_json::Value;

        use super::pipeline::{Server, problem, server};
        use crate::access::{self, Scope, Scopes};
        use crate::audit::Actor;

        async fn key(s: &Server, token: Option<&str>) -> reqwest::Response {
            let mut request = s.client().get(s.url("/key"));
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            request.send().await.expect("an answer")
        }

        /// What the key may do, and nothing else: its id, tenant and scopes.
        fn own(token: &str, tenant: Option<String>, scopes: &[&str]) -> Value {
            let id = access::parse(token).expect("a token").to_string();
            serde_json::json!({ "id": id, "tenant": tenant, "scopes": scopes })
        }

        #[tokio::test]
        async fn a_tenant_key_reads_its_own_record_and_the_read_is_recorded() {
            let s = server().await;
            let token = s.key(&[Scope::Read, Scope::Delete]);
            let answer = key(&s, Some(&token)).await;
            assert_eq!(answer.status(), 200);
            assert_eq!(answer.headers()["content-type"], "application/json");
            assert_eq!(answer.headers()["cache-control"], "no-store");
            let body: Value =
                serde_json::from_slice(&answer.bytes().await.expect("body")).expect("JSON");
            let tenant = Some(s.tenant.to_string());
            assert_eq!(body, own(&token, tenant, &["read", "delete"]));
            let records = s.tenant_log("key_info");
            assert_eq!(records.len(), 1, "one record per request");
            assert_eq!(records[0]["status"], 200);
            assert_eq!(records[0]["actor"], token[4..20]);
            assert_eq!(records[0]["target"], token[4..20], "the key read");
        }

        #[tokio::test]
        async fn an_operator_key_reads_its_record_in_the_admin_log() {
            let s = server().await;
            let token = s
                .tenants
                .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "op")
                .expect("made")
                .token;
            let answer = key(&s, Some(&token)).await;
            assert_eq!(answer.status(), 200);
            let body: Value =
                serde_json::from_slice(&answer.bytes().await.expect("body")).expect("JSON");
            assert_eq!(body, own(&token, None, &["admin"]));
            let records: Vec<_> = s
                .tenants
                .admin_records()
                .into_iter()
                .filter(|r| r["action"] == "key_info")
                .collect();
            assert_eq!(records.len(), 1);
            assert_eq!(records[0]["status"], 200);
            assert_eq!(records[0]["target"], token[4..20]);
            assert!(s.tenant_log("key_info").is_empty(), "no tenant's log");
        }

        #[tokio::test]
        async fn no_key_or_a_bad_one_is_401() {
            let s = server().await;
            for token in [None, Some("vcs_nonsense")] {
                let answer = key(&s, token).await;
                let sent = if token.is_some() {
                    "a bad key"
                } else {
                    "no key"
                };
                assert_eq!(answer.status(), 401, "{sent}");
                assert_eq!(problem(answer).await, "unauthorized");
            }
        }

        #[tokio::test]
        async fn a_read_that_cannot_be_recorded_shows_nothing() {
            let s = server().await;
            let token = s.key(&[Scope::Read]);
            s.tenants.store(s.tenant).expect("its store").break_audit();
            let answer = key(&s, Some(&token)).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "audit-failed");
        }

        #[tokio::test]
        async fn a_key_whose_tenant_is_closing_is_503() {
            let s = server().await;
            let token = s.key(&[Scope::Read]);
            s.tenants.close(s.tenant);
            let answer = key(&s, Some(&token)).await;
            assert_eq!(answer.status(), 503);
            assert_eq!(problem(answer).await, "unavailable");
            let refused: Vec<_> = s
                .tenants
                .admin_records()
                .into_iter()
                .filter(|r| r["action"] == "key_info")
                .collect();
            assert_eq!(refused.len(), 1, "the refusal is recorded");
            assert_eq!(refused[0]["status"], 503);
        }
    }

    /// The console's files are served through the API's own router, with
    /// its headers, and the API itself never asks a browser to keep or
    /// share anything.
    mod console {
        use super::pipeline::{self, server};
        use crate::access::Scope;

        #[tokio::test]
        async fn the_router_serves_the_console_without_a_key() {
            let s = server().await;
            for (file, _, media_type) in crate::console::FILES {
                let path = &crate::console::path_of(file);
                let answer = s.client().get(s.url(path)).send().await.expect("an answer");
                assert_eq!(answer.status(), 200, "{path}");
                assert_eq!(answer.headers()["content-type"], media_type, "{path}");
                // The player's page has a policy of its own, which
                // api::player_routes holds; every other header is shared.
                let shared = usize::from(path == crate::console::PLAYER_PATH);
                for (name, value) in &crate::console::HEADERS[shared..] {
                    assert_eq!(answer.headers()[*name], *value, "{path} {name}");
                }
                let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("console")
                    .join(file);
                let source = std::fs::read(source).expect("the source file");
                assert_eq!(answer.bytes().await.expect("body"), source, "{path}");
            }
        }

        /// Every answer under /console carries the headers, a refusal too.
        #[tokio::test]
        async fn every_other_console_answer_carries_the_headers() {
            let s = server().await;
            let client = s.client_not_following();
            let answers = [
                (client.get(s.url("/console/other.js")), 404),
                (client.get(s.url("/console/a/b")), 404),
                (client.post(s.url("/console/")), 405),
                (client.get(s.url("/console")), 308),
            ];
            for (request, status) in answers {
                let answer = request.send().await.expect("an answer");
                assert_eq!(answer.status(), status, "{answer:?}");
                for (name, value) in crate::console::HEADERS {
                    assert_eq!(answer.headers()[name], value, "{status} {name}");
                }
                match status {
                    308 => assert_eq!(answer.headers()["location"], "/console/"),
                    404 => assert_eq!(pipeline::problem(answer).await, "no-route", "a 404"),
                    _ => {
                        assert_eq!(answer.headers()["allow"], "GET,HEAD", "the methods");
                        assert_eq!(
                            pipeline::problem(answer).await,
                            "method-not-allowed",
                            "a 405"
                        );
                    }
                }
            }
            let elsewhere = client
                .get(s.url("/consoles"))
                .send()
                .await
                .expect("an answer");
            assert_eq!(elsewhere.status(), 404);
            assert!(
                !elsewhere.headers().contains_key("content-security-policy"),
                "only console answers carry its headers"
            );
        }

        #[tokio::test]
        async fn no_answer_sets_a_cookie_or_allows_another_origin() {
            let s = server().await;
            let token = s.key(&[Scope::Read]);
            for path in ["/console/", "/health", "/key", "/vcons/nonsense"] {
                let answer = s
                    .client()
                    .get(s.url(path))
                    .bearer_auth(&token)
                    .header("origin", "https://elsewhere.example.com")
                    .send()
                    .await
                    .expect("an answer");
                let headers = answer.headers();
                assert!(!headers.contains_key("set-cookie"), "{path}");
                assert!(
                    !headers.contains_key("access-control-allow-origin"),
                    "{path}"
                );
            }
        }
    }
}

/// The website documents every problem type at the URL the type names, so
/// a client following a `type` finds what it means. These tests hold the
/// pages to the code.
#[cfg(test)]
mod analysis_routes;

#[cfg(test)]
mod fetch_routes;

#[cfg(test)]
mod voice_routes;

#[cfg(test)]
mod decrypt_routes;
#[cfg(test)]
mod encrypted_routes;

#[cfg(test)]
mod conformance_routes;

#[cfg(test)]
mod jose_routes;

#[cfg(test)]
mod reveal_routes;

#[cfg(test)]
mod person_tests;
#[cfg(test)]
mod search_tests;

#[cfg(test)]
mod masked_routes;

#[cfg(test)]
mod legal_masked_routes;

#[cfg(test)]
mod player_routes;

#[cfg(test)]
mod plane_routes;

#[cfg(test)]
mod policy_tests;

#[cfg(test)]
mod removal_tests;

#[cfg(test)]
mod tenant_routes;

#[cfg(test)]
mod limit_routes;
#[cfg(test)]
mod rate_routes;

#[cfg(test)]
mod purpose_routes;

#[cfg(test)]
mod consent_lists_tests;

#[cfg(test)]
mod call_data_tests;

#[cfg(test)]
mod quota_routes;

#[cfg(test)]
mod session_tests;

#[cfg(test)]
mod key_life_tests;

#[cfg(test)]
mod description_pattern;

#[cfg(test)]
mod site_pages {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::*;

    /// One of every problem the API can answer. Each list sits behind an
    /// exhaustive match, so a new kind of problem fails to compile here
    /// until it is listed, and then fails the test until it has its page.
    pub(super) fn every_problem() -> Vec<Problem> {
        let mut all = vec![
            Problem::Unauthorized,
            Problem::Forbidden(Some(Scope::Read)),
            Problem::WrongListener,
            Problem::TooLarge,
            Problem::TooManyValues,
            Problem::PastTheRoom,
            Problem::Timeout,
            Problem::BadBody,
            Problem::Unavailable,
            Problem::LockLost,
            Problem::AuditFailed,
            Problem::UnsupportedMediaType,
            Problem::KeyExpired,
            Problem::KeyAndSession,
            Problem::NoSession,
            Problem::BadOrigin,
            Problem::BadCsrf,
            Problem::BadPathUuid,
            Problem::BadPathVersion,
            Problem::PreconditionRequired,
            Problem::PathUuidMismatch,
            Problem::InvalidBody,
            Problem::BadQuery,
            Problem::UnknownKey,
            Problem::RateLimited,
            Problem::Rated(crate::limits::Refused {
                limit: crate::limits::Limit::Key,
                wait: Duration::from_secs(1),
            }),
            Problem::NoRoom,
            Problem::AtCapacity,
            Problem::UnknownTool,
            Problem::InvalidArguments,
            Problem::SearchLimited,
            Problem::SearchBusy,
            Problem::PurposeRequired,
            Problem::ConsentRequired,
            Problem::PurposeNotAllowed,
            Problem::ConsentScope,
            Problem::UnderHold,
            Problem::PartyNotFound,
            Problem::PartyShared,
            Problem::ErasureUnsupported,
            Problem::NoRoute,
            Problem::MethodNotAllowed,
        ];
        for problem in &all {
            match problem {
                Problem::Unauthorized
                | Problem::Forbidden(_)
                | Problem::WrongListener
                | Problem::TooLarge
                | Problem::TooManyValues
                | Problem::PastTheRoom
                | Problem::Timeout
                | Problem::BadBody
                | Problem::Unavailable
                | Problem::LockLost
                | Problem::AuditFailed
                | Problem::UnsupportedMediaType
                | Problem::KeyExpired
                | Problem::KeyAndSession
                | Problem::NoSession
                | Problem::BadOrigin
                | Problem::BadCsrf
                | Problem::BadPathUuid
                | Problem::BadPathVersion
                | Problem::PreconditionRequired
                | Problem::PathUuidMismatch
                | Problem::InvalidBody
                | Problem::BadQuery
                | Problem::UnknownKey
                | Problem::RateLimited
                | Problem::Rated(_)
                | Problem::NoRoom
                | Problem::AtCapacity
                | Problem::UnknownTool
                | Problem::InvalidArguments
                | Problem::SearchLimited
                | Problem::SearchBusy
                | Problem::PurposeRequired
                | Problem::ConsentRequired
                | Problem::PurposeNotAllowed
                | Problem::ConsentScope
                | Problem::UnderHold
                | Problem::PartyNotFound
                | Problem::PartyShared
                | Problem::ErasureUnsupported
                | Problem::NoRoute
                | Problem::MethodNotAllowed
                | Problem::Invalid(_)
                | Problem::Store(_)
                | Problem::Tenant(_) => {}
            }
        }
        let invalid = [
            Invalid::BadGzip,
            Invalid::NotJson,
            Invalid::DuplicateMember,
            Invalid::AmbiguousForm,
            Invalid::NoForm,
            Invalid::MissingUuid,
            Invalid::BadUuid,
            Invalid::MissingCreatedAt,
            Invalid::BadPayload,
            Invalid::UuidMismatch,
            Invalid::BadCritical,
            Invalid::UnsupportedExtension,
            Invalid::TooDeep,
            Invalid::BadJws,
            Invalid::TooManySignatures(17),
            Invalid::BadJwe,
            Invalid::TooManyRecipients(65),
            Invalid::MissingAlgorithm,
            Invalid::AlgNone,
            Invalid::RepeatedHeaderParameter,
            Invalid::MissingChain,
            Invalid::BadChain,
            Invalid::BadSignature(crate::signature::Failure::Mismatch),
            Invalid::Unsigned,
            Invalid::UnsourcedAnalysis,
            Invalid::UnspecifiedVoice,
            Invalid::EncryptedRefused(Unchecked::default()),
            Invalid::Unfetched(Unfetched {
                at: vcon::rules::Location::default(),
                why: crate::fetch::Failure::Timeout,
            }),
            Invalid::Undecryptable(vcon::decrypt::DecryptError::NoRecipient),
            Invalid::Other,
        ];
        // The kinds of rule of the vcon crate: five of them are refusals
        // above, and each of the others is a problem type of its own.
        let rules = vcon::rules::Kind::ALL
            .into_iter()
            .map(|kind| {
                Invalid::broken(
                    kind,
                    "4.1.1-value",
                    vcon::rules::Version::V0_5_0,
                    vcon::rules::Location::default(),
                )
            })
            .filter(|invalid| matches!(invalid, Invalid::Rule(_)));
        for kind in invalid.into_iter().chain(rules) {
            match kind {
                Invalid::BadGzip
                | Invalid::NotJson
                | Invalid::DuplicateMember
                | Invalid::AmbiguousForm
                | Invalid::NoForm
                | Invalid::MissingUuid
                | Invalid::BadUuid
                | Invalid::MissingCreatedAt
                | Invalid::BadPayload
                | Invalid::UuidMismatch
                | Invalid::BadCritical
                | Invalid::UnsupportedExtension
                | Invalid::TooDeep
                | Invalid::BadJws
                | Invalid::TooManySignatures(_)
                | Invalid::BadJwe
                | Invalid::TooManyRecipients(_)
                | Invalid::MissingAlgorithm
                | Invalid::AlgNone
                | Invalid::RepeatedHeaderParameter
                | Invalid::MissingChain
                | Invalid::BadChain
                | Invalid::BadSignature(_)
                | Invalid::Unsigned
                | Invalid::UnsourcedAnalysis
                | Invalid::UnspecifiedVoice
                | Invalid::EncryptedRefused(_)
                | Invalid::Unfetched(_)
                | Invalid::Undecryptable(_)
                | Invalid::Rule(_)
                | Invalid::Other => all.push(Problem::Invalid(kind)),
            }
        }
        let store = [
            StoreError::Conflict,
            StoreError::Gone,
            StoreError::NotFound,
            StoreError::NotDeleted,
            StoreError::PreconditionFailed,
            StoreError::Immutable,
            StoreError::BadCursor,
            StoreError::LimitReached,
            StoreError::Damaged,
            StoreError::AuditFailed,
            StoreError::Busy,
            StoreError::NoRoom,
            StoreError::DirectoryFull,
            StoreError::Io,
            StoreError::OverQuota(crate::limits::OverQuota {
                over: crate::limits::Over::Bytes,
                used: 1,
                quota: 1,
            }),
        ];
        for error in store {
            match error {
                StoreError::Conflict
                | StoreError::Gone
                | StoreError::NotFound
                | StoreError::NotDeleted
                | StoreError::PreconditionFailed
                | StoreError::Immutable
                | StoreError::BadCursor
                | StoreError::LimitReached
                | StoreError::Damaged
                | StoreError::AuditFailed
                | StoreError::Busy
                | StoreError::NoRoom
                | StoreError::DirectoryFull
                | StoreError::Io
                | StoreError::OverQuota(_) => all.push(Problem::Store(error)),
            }
        }
        let tenant = [
            TenantError::NotFound,
            TenantError::NameTaken,
            TenantError::BadName,
            TenantError::BadLabel,
            TenantError::HoldsVcons,
            TenantError::UnderHold,
            TenantError::LimitReached,
            TenantError::AuditFailed,
            TenantError::RolledBack,
            TenantError::Closing,
            TenantError::Busy,
            TenantError::CliOnly,
            TenantError::BadScopes,
            TenantError::BadExpiry,
            TenantError::BadSetting(crate::settings::SettingError::UnknownName),
            TenantError::BadLimit(crate::limits::BadLimit::NotAnObject),
            TenantError::WrongKey,
            TenantError::NoFileBackup,
            TenantError::UnknownSchema(11),
            TenantError::Io,
        ];
        for error in tenant {
            match error {
                TenantError::NotFound
                | TenantError::NameTaken
                | TenantError::BadName
                | TenantError::BadLabel
                | TenantError::HoldsVcons
                | TenantError::UnderHold
                | TenantError::LimitReached
                | TenantError::AuditFailed
                | TenantError::RolledBack
                | TenantError::Closing
                | TenantError::Busy
                | TenantError::CliOnly
                | TenantError::BadScopes
                | TenantError::BadExpiry
                | TenantError::BadSetting(_)
                | TenantError::BadLimit(_)
                | TenantError::WrongKey
                | TenantError::NoFileBackup
                | TenantError::UnknownSchema(_)
                | TenantError::Io => all.push(Problem::Tenant(error)),
            }
        }
        all
    }

    fn pages() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../website/content/problems")
    }

    #[test]
    fn every_problem_type_has_its_page_with_its_status_and_title() {
        for problem in every_problem() {
            let (name, title) = problem.name();
            let page = pages().join(format!("{name}.md"));
            let text = std::fs::read_to_string(&page)
                .unwrap_or_else(|e| panic!("{problem:?}: {}: {e}", page.display()));
            let status = problem.status().as_u16();
            for line in [
                format!("title = \"{name}\""),
                format!("status = {status}"),
                format!("problem_title = \"{title}\""),
            ] {
                assert!(
                    text.lines().any(|l| l == line),
                    "{}: no line `{line}`",
                    page.display()
                );
            }
        }
    }

    /// No page outlives its problem type.
    #[test]
    fn every_problem_page_is_a_problem_type() {
        let names: BTreeSet<String> = every_problem()
            .into_iter()
            .map(|p| p.name().0.to_owned())
            .collect();
        let pages: BTreeSet<String> = std::fs::read_dir(pages())
            .expect("the problem pages")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .filter(|f| f != "_index.md")
            .map(|f| f.strip_suffix(".md").unwrap_or(&f).to_owned())
            .collect();
        assert_eq!(pages, names);
    }

    /// The `application/vcon` media types `text` names, each with the
    /// `+suffix` that follows it, if any.
    fn vcon_media_types(text: &str) -> Vec<&str> {
        const NAME: &str = "application/vcon";
        let mut found = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find(NAME) {
            let from = &rest[at..];
            let end = from[NAME.len()..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '+' || c == '-'))
                .map_or(from.len(), |n| NAME.len() + n);
            found.push(&from[..end]);
            rest = &from[end..];
        }
        found
    }

    #[test]
    fn the_media_type_reader_takes_each_name_with_its_suffix() {
        assert_eq!(
            vcon_media_types(
                "Send `application/vcon`, or \"application/vcon+gzip\"; not application/vcon+json."
            ),
            [
                "application/vcon",
                "application/vcon+gzip",
                "application/vcon+json"
            ],
            "each name ends where its suffix does"
        );
        assert!(
            vcon_media_types("application/json and text/plain").is_empty(),
            "other media types are not read"
        );
    }

    /// Every Markdown file under `dir`.
    fn markdown_under(dir: &std::path::Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                markdown_under(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "md") {
                found.push(path);
            }
        }
    }

    /// A reader copies a media type from an example into a request. One the
    /// API does not take would be refused with `unsupported-media-type`.
    /// Found on 0.4.2: the `vcon` crate's README and the library page passed
    /// `application/vcon+json`, which the vCon draft does not register.
    #[test]
    fn every_vcon_media_type_the_pages_name_is_one_the_api_takes() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = vec![
            root.join("README.md"),
            root.join("crates/vcon/README.md"),
            root.join("crates/vcon-server/README.md"),
            root.join("website/static/llms.txt"),
        ];
        markdown_under(&root.join("website/content"), &mut files);
        assert!(
            files.iter().any(|f| f.ends_with("docs/library.md")),
            "the walk reached the docs pages"
        );
        let mut named = 0;
        let mut refused = Vec::new();
        for file in &files {
            let text =
                std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            for media_type in vcon_media_types(&text) {
                named += 1;
                if !is_vcon_media_type(media_type) {
                    refused.push(format!("{}: {media_type}", file.display()));
                }
            }
        }
        assert!(
            named > 10,
            "the reader found the pages' media types: {named}"
        );
        assert!(
            refused.is_empty(),
            "the pages name media types the API refuses: {refused:#?}"
        );
    }
}

/// Reading the description, for the tests that hold it to the code.
#[cfg(test)]
mod description {
    use std::sync::OnceLock;

    use serde_json::Value;

    fn parsed() -> &'static Value {
        static PARSED: OnceLock<Value> = OnceLock::new();
        PARSED.get_or_init(|| serde_json::from_str(super::OPENAPI).expect("openapi.json is JSON"))
    }

    /// Whether the description lists `status` for `method` on `route`, a
    /// route template as the router writes it. The router's `{*name}`, the
    /// rest of a path, is OpenAPI's `{name}`.
    pub(super) fn lists(method: &str, route: &str, status: u16) -> bool {
        let path = route.replace("{*", "{");
        parsed()["paths"][path.as_str()][method.to_ascii_lowercase()]["responses"]
            .get(status.to_string())
            .is_some()
    }

    /// Whether the operation needs a key: it does unless it says
    /// `security: []`, or names a way that is not the bearer key, as the
    /// session routes do.
    pub(super) fn keyed(method: &str, path: &str) -> bool {
        parsed()["paths"][path][method.to_ascii_lowercase()]["security"]
            .as_array()
            .is_none_or(|ways| ways.iter().any(|way| way.get("bearer").is_some()))
    }

    /// Every path and its methods, as the description names them, that
    /// this build serves: `GET /admin/inventory` only with the cargo
    /// feature `fleet`; without it the path is one no route serves (404).
    pub(super) fn operations() -> Vec<(String, String)> {
        let mut all = Vec::new();
        for (path, item) in parsed()["paths"].as_object().expect("paths") {
            if path == "/admin/inventory" && !cfg!(feature = "fleet") {
                continue;
            }
            for method in item.as_object().expect("a path item").keys() {
                if ["get", "put", "post", "delete", "patch"].contains(&method.as_str()) {
                    all.push((method.to_ascii_uppercase(), path.clone()));
                }
            }
        }
        all
    }

    pub(super) fn document() -> &'static Value {
        parsed()
    }
}

/// The description against the code: the published copy, the version, the
/// problem types and every route and method. Statuses are checked on every
/// answer the unit tests produce, in `log_request`.
#[cfg(test)]
mod openapi_description {
    use std::collections::BTreeSet;

    use reqwest::Method;

    use super::description::{document, keyed, lists, operations};
    use super::site_pages::every_problem;
    use super::tests::pipeline::server;
    use super::*;

    #[test]
    fn it_is_openapi_3_1_for_this_version() {
        let doc = document();
        assert!(
            doc["openapi"]
                .as_str()
                .is_some_and(|v| v.starts_with("3.1.")),
            "{}",
            doc["openapi"]
        );
        assert_eq!(doc["info"]["version"], env!("CARGO_PKG_VERSION"));
        assert!(doc["info"]["title"].as_str().is_some_and(|t| !t.is_empty()));
    }

    // Where the document allowed what the server refuses, found by the API
    // schema fuzz (scripts/api_fuzz.py) and held here: API-FUZZ-1, 2, 3,
    // 5, 6 and 8.

    fn parameter(name: &str) -> &'static serde_json::Value {
        &document()["components"]["parameters"][name]["schema"]
    }

    /// Whether `text` is one of `pattern`'s strings, for the patterns these
    /// tests hold: `^`, then classes or literals each with an optional
    /// `{n}` or `{m,n}`, then `$`. A pattern of another form fails the test
    /// that reads it, so a change to it is seen.
    fn matches(pattern: &str, text: &str) -> bool {
        super::description_pattern::matches(pattern, text)
            .unwrap_or_else(|| panic!("{pattern} is no pattern of the form these tests read"))
    }

    #[test]
    fn the_checkpoint_after_bound_is_the_largest_count_the_server_reads() {
        assert_eq!(
            parameter("checkpointAfter")["maximum"].as_u64(),
            Some(i64::MAX as u64),
            "an after above i64::MAX is refused as bad-query"
        );
        assert_eq!(
            super::checkpoints_after(
                super::Served::Checkpoints,
                Some("after=9223372036854775807")
            ),
            Ok(i64::MAX as u64),
            "the maximum is read"
        );
        assert!(
            super::checkpoints_after(
                super::Served::Checkpoints,
                Some("after=9223372036854775808")
            )
            .is_err(),
            "one past it is refused"
        );
    }

    #[test]
    fn the_audit_after_bound_is_the_largest_seq_the_server_reads() {
        assert_eq!(
            parameter("after")["maximum"].as_u64(),
            Some(i64::MAX as u64),
            "an after above i64::MAX is refused as bad-query"
        );
        assert!(
            crate::audit::AuditQuery::new(Some(i64::MAX as u64), None).is_ok(),
            "the maximum is read"
        );
        assert!(
            crate::audit::AuditQuery::new(Some(i64::MAX as u64 + 1), None).is_err(),
            "one more is not"
        );
    }

    /// A change of one tenant limit alone, with the rate a burst needs.
    fn one_limit(name: crate::limits::Name, value: serde_json::Value) -> serde_json::Value {
        use crate::limits::Name;
        let mut body = serde_json::Map::new();
        let rate = match name {
            Name::RateBurst => Some("rate"),
            Name::KeyBurst => Some("key_rate"),
            _ => None,
        };
        if let Some(rate) = rate {
            body.insert(rate.to_owned(), 1.into());
        }
        body.insert(name.as_str().to_owned(), value);
        body.into()
    }

    /// API-FUZZ-11 (found by the API schema fuzz on 2026-12-01: a vcons of
    /// 9223372036854775808 was 422 invalid-body): each value of a tenant's
    /// limits change is described with the bounds the server takes, and
    /// `none` only where the server takes it.
    #[test]
    fn each_tenant_limit_is_described_with_the_bounds_the_server_takes() {
        let properties = &document()["components"]["schemas"]["TenantLimitsChange"]["properties"];
        let current = crate::limits::TenantLimits::default();
        for name in crate::limits::Name::ALL {
            let branches = properties[name.as_str()]["oneOf"]
                .as_array()
                .unwrap_or_else(|| panic!("{}: a oneOf", name.as_str()));
            let number = branches
                .iter()
                .find(|b| b["type"] == "integer")
                .unwrap_or_else(|| panic!("{}: an integer branch", name.as_str()));
            let least = number["minimum"].as_u64().expect("a minimum");
            let most = number["maximum"]
                .as_u64()
                .unwrap_or_else(|| panic!("{}: no maximum in {number}", name.as_str()));
            for (value, taken) in [(least, true), (least - 1, false), (most, true)] {
                assert_eq!(
                    current.changed(&one_limit(name, value.into())).is_ok(),
                    taken,
                    "{} = {value}",
                    name.as_str()
                );
            }
            if let Some(over) = most.checked_add(1) {
                assert!(
                    current.changed(&one_limit(name, over.into())).is_err(),
                    "{} = {over} is past the maximum and refused",
                    name.as_str()
                );
            }
            let described = branches
                .iter()
                .any(|b| b["enum"] == serde_json::json!(["none"]));
            assert_eq!(
                current.changed(&one_limit(name, "none".into())).is_ok(),
                described,
                "{}: none is described exactly where it is taken",
                name.as_str()
            );
        }
    }

    fn search_request(name: &str) -> &'static serde_json::Value {
        &document()["components"]["schemas"]["SearchRequest"]["properties"][name]
    }

    /// A search request of `extra` beside a text and a one-day window, read
    /// at the ceilings of every bound.
    fn search_taken(extra: &serde_json::Value) -> bool {
        let mut body = serde_json::json!({
            "text": "refund",
            "since": "2026-10-01T00:00:00Z",
            "until": "2026-10-02T00:00:00Z",
        });
        for (k, v) in extra.as_object().expect("an object") {
            body[k] = v.clone();
        }
        crate::search::Query::from_json(
            &body,
            &crate::search::Settings::CEILING,
            time::macros::datetime!(2026-10-03 00:00 UTC),
        )
        .is_ok()
    }

    /// The API schema fuzz found search requests the schema allowed and
    /// the server refused (PR #324): each bound the schema can state is
    /// stated, and is the server's.
    #[test]
    fn the_search_parts_are_described_as_one_at_least() {
        assert_eq!(
            search_request("parts")["minItems"].as_u64(),
            Some(1),
            "parts: minItems"
        );
        assert!(
            !search_taken(&serde_json::json!({"parts": []})),
            "no part is refused"
        );
        assert!(
            search_taken(&serde_json::json!({"parts": ["subject"]})),
            "one part is taken"
        );
    }

    #[test]
    fn the_search_text_is_described_as_one_character_at_least() {
        assert_eq!(
            search_request("text")["minLength"].as_u64(),
            Some(1),
            "text: minLength"
        );
        assert!(
            !search_taken(&serde_json::json!({"text": ""})),
            "no text is refused"
        );
        assert!(
            search_taken(&serde_json::json!({"text": "r"})),
            "one character is taken"
        );
    }

    #[test]
    fn scan_and_hits_are_described_with_the_bounds_the_server_takes() {
        let ceiling = crate::search::Settings::CEILING;
        for (name, most) in [("scan", ceiling.max_scan), ("hits", ceiling.max_hits)] {
            let schema = search_request(name);
            assert_eq!(schema["minimum"].as_u64(), Some(1), "{name}: minimum");
            assert_eq!(
                schema["maximum"].as_u64(),
                Some(u64::from(most)),
                "{name}: maximum, the ceiling no setting passes"
            );
            for (value, taken) in [(0, false), (1, true), (most, true), (most + 1, false)] {
                assert_eq!(
                    search_taken(&serde_json::json!({ name: value })),
                    taken,
                    "{name} = {value} at the ceiling"
                );
            }
        }
    }

    #[test]
    fn the_search_cursor_is_described_as_a_list_cursor() {
        assert_eq!(
            search_request("cursor")["pattern"],
            parameter("cursor")["pattern"],
            "one cursor, one pattern (store::Cursor)"
        );
        assert!(
            !search_taken(&serde_json::json!({"cursor": "abc"})),
            "a text no pattern takes is refused"
        );
    }

    #[test]
    fn the_search_window_rules_are_stated_in_prose() {
        let description = document()["components"]["schemas"]["SearchRequest"]["description"]
            .as_str()
            .unwrap_or_default();
        for rule in ["until", "after since", "search.max_window_days"] {
            assert!(
                description.contains(rule),
                "SearchRequest's description states {rule:?}: {description:?}"
            );
        }
        assert!(
            !search_taken(&serde_json::json!({"until": "2026-10-01T00:00:00Z"})),
            "until equal to since is refused"
        );
        assert!(
            !search_taken(&serde_json::json!({"until": "2027-10-03T00:00:00Z"})),
            "a window past the longest is refused"
        );
    }

    #[test]
    fn a_vcon_sent_as_json_is_described_as_one_object() {
        for (path, method) in [("/vcons", "post"), ("/vcons/{uuid}", "put")] {
            let schema = &document()["paths"][path][method]["requestBody"]["content"]["application/json"]
                ["schema"];
            assert_eq!(
                schema["type"], "object",
                "{method} {path}: a body that is no object is 422 not-json"
            );
        }
    }

    #[test]
    fn the_cursor_pattern_is_the_text_of_every_cursor_and_nothing_else() {
        let pattern = parameter("cursor")["pattern"]
            .as_str()
            .expect("a cursor pattern");
        let uuid = uuid::Uuid::from_bytes([0xab; 16]);
        let written = crate::store::Cursor::after(&crate::store::Listed {
            uuid,
            version: crate::ids::VersionId([7; 16]),
            stored_at: time::OffsetDateTime::UNIX_EPOCH,
            updated_at: time::OffsetDateTime::UNIX_EPOCH,
        })
        .to_string();
        assert!(
            matches(pattern, &written),
            "{written}: a cursor the server writes"
        );
        for text in [
            "",
            "abc",
            &written[1..],
            &format!("{written}A"),
            &written.replace('A', "+"),
        ] {
            assert!(
                crate::store::Cursor::parse(text).is_none(),
                "{text:?} is no cursor"
            );
            assert!(
                !matches(pattern, text),
                "{text:?}: the pattern refuses it too"
            );
        }
        for text in ["A".repeat(32), "_-".repeat(16)] {
            assert_eq!(
                crate::store::Cursor::parse(&text).is_some(),
                matches(pattern, &text),
                "{text}: the server and the pattern agree"
            );
        }
    }

    #[test]
    fn mcp_documents_the_accept_header_its_transport_needs() {
        let op = &document()["paths"]["/mcp"]["post"];
        assert!(lists("POST", "/mcp", 406), "406 without that Accept");
        let said = op["description"].as_str().unwrap_or_default();
        assert!(
            said.contains("application/json") && said.contains("text/event-stream"),
            "the description names both media types: {said}"
        );
    }

    #[test]
    fn the_retention_pattern_is_the_parsers_rule() {
        let pattern =
            document()["components"]["schemas"]["NewTenant"]["properties"]["retention"]["pattern"]
                .as_str()
                .expect("a retention pattern");
        for text in ["7y", "18m", "90d", "0d", "999999999y"] {
            assert!(
                crate::retention::Retention::parse(text).is_some(),
                "{text} parses"
            );
            assert!(matches(pattern, text), "{text}: the pattern takes it");
        }
        for text in ["", "y", "07y", "7w", "-7d", "7 d", "1000000000d", "7Y"] {
            assert!(!matches(pattern, text), "{text:?}: the pattern refuses it");
        }
        let patch = &document()["components"]["schemas"]["NewRetention"]["properties"]["retention"]
            ["pattern"];
        assert_eq!(
            patch.as_str(),
            Some(pattern),
            "the change of a tenant says the same"
        );
    }

    /// The server reads a null expiry member as an absent one, as
    /// key_life_tests::null_expiry_fields_are_as_absent_ones holds since
    /// keys had an expiry; the document said neither is nullable.
    #[test]
    fn a_null_expiry_member_is_described_as_an_absent_one() {
        let members = &document()["components"]["schemas"]["NewKeyRequest"]["properties"];
        for (name, kind) in [("expires_in_days", "integer"), ("no_expiry", "boolean")] {
            assert_eq!(
                members[name]["type"],
                serde_json::json!([kind, "null"]),
                "{name}"
            );
            let said = members[name]["description"].as_str().unwrap_or_default();
            assert!(said.contains("Null is as absent"), "{name}: {said}");
        }
    }

    #[test]
    fn if_match_is_described_as_one_strong_tag_of_a_version() {
        let pattern = parameter("ifMatch")["pattern"]
            .as_str()
            .expect("an If-Match pattern");
        let tag = entity_tag(crate::ids::VersionId([0x5a; 16]));
        assert!(matches(pattern, &tag), "{tag}: the ETag the server answers");
        for text in [
            "",
            "*",
            "W/\"5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\"",
            "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a",
        ] {
            assert!(
                !matches(pattern, text),
                "{text:?}: names no version this server replaces"
            );
        }
    }

    /// Every entry of contract/accepted.json is a breaking change of the
    /// document that the server already refused: its proof, a request the
    /// document at that tag allowed, is sent here and answered with the
    /// status and problem type the entry gives (scripts/contract_diff.py,
    /// ACCEPTED_PATH). A release that holds the change empties that file,
    /// so the proofs of released changes stay in
    /// contract/refusal-proofs.json and are sent on every run too.
    #[tokio::test]
    async fn accepted_contract_changes_are_refusals() {
        use crate::access::{Scope, Scopes};
        let read = |name: &str, key: &str| -> Vec<serde_json::Value> {
            let text = std::fs::read_to_string(format!(
                "{}/../../contract/{name}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap_or_else(|e| panic!("contract/{name}: {e}"));
            let file: serde_json::Value =
                serde_json::from_str(&text).unwrap_or_else(|e| panic!("contract/{name}: {e}"));
            file[key]
                .as_array()
                .unwrap_or_else(|| panic!("contract/{name} has the list {key}"))
                .clone()
        };
        let mut entries = read("accepted.json", "entries");
        entries.extend(read("refusal-proofs.json", "proofs"));
        let entries = &entries;
        let s = server().await;
        let operator = s
            .tenants
            .create_key(
                crate::audit::Actor::Cli,
                None,
                Scopes::of(&[Scope::Admin]),
                "op",
            )
            .expect("an operator key")
            .token;
        let writer = s.key(&[Scope::Write]);
        let a4 = std::fs::read_to_string(format!(
            "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("A.4")
        // A.4 has no `vcon` member, which the server asks for.
        .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
        .into_bytes();
        let uuid = serde_json::from_slice::<serde_json::Value>(&a4).expect("A.4 is JSON")["uuid"]
            .as_str()
            .expect("a uuid")
            .to_owned();
        let stored = s
            .client()
            .post(s.url("/vcons"))
            .bearer_auth(&writer)
            .header("content-type", "application/vcon")
            .body(a4)
            .send()
            .await
            .expect("an answer");
        assert_eq!(
            stored.status(),
            201,
            "the vCon the proofs replace is stored"
        );
        let etag = stored.headers()["etag"].to_str().expect("a tag").to_owned();
        let fill = |text: &str| {
            text.replace("{tenant}", &s.tenant.to_string())
                .replace("{uuid}", &uuid)
                .replace("{etag}", &etag)
        };
        assert!(
            !entries.is_empty(),
            "accepted.json and refusal-proofs.json hold proofs"
        );
        // An intended change of a response has no proof
        // (scripts/contract_diff.py, INTENDED): the server refuses nothing.
        for entry in entries.iter().filter(|e| e.get("intended").is_none()) {
            let proof = &entry["proof"];
            let token = match proof["key"].as_str().expect("a key") {
                "operator" => operator.clone(),
                "write" => writer.clone(),
                "read" => s.key(&[Scope::Read]),
                "audit" => s.key(&[Scope::Audit]),
                other => panic!("{other} is no key these proofs know"),
            };
            let method = Method::from_bytes(proof["method"].as_str().expect("a method").as_bytes())
                .expect("a method");
            let mut request = s
                .client()
                .request(
                    method,
                    s.url(&fill(proof["path"].as_str().expect("a path"))),
                )
                .bearer_auth(token);
            if let Some(tag) = proof["if_match"].as_str() {
                request = request.header("if-match", fill(tag));
            }
            if let Some(body) = proof["body"].as_str() {
                request = request
                    .header(
                        "content-type",
                        proof["content_type"].as_str().expect("a content type"),
                    )
                    .body(body.to_owned());
            }
            let answer = request.send().await.expect("an answer");
            let status = answer.status().as_u16();
            let change = entry["change"].as_str().unwrap_or_default();
            assert_eq!(
                Some(u64::from(status)),
                proof["status"].as_u64(),
                "{change}"
            );
            assert_eq!(
                super::tests::pipeline::problem(answer).await,
                proof["problem"].as_str().expect("a problem type"),
                "{change}"
            );
        }
    }

    #[test]
    fn its_problem_types_are_the_ones_the_api_answers() {
        let described: BTreeSet<String> =
            document()["components"]["schemas"]["Problem"]["properties"]["type"]["enum"]
                .as_array()
                .expect("the Problem type list")
                .iter()
                .map(|t| t.as_str().expect("a URL").to_owned())
                .collect();
        let answered: BTreeSet<String> = every_problem()
            .into_iter()
            .map(|p| format!("https://vcon-server.com/problems/{}", p.name().0))
            .collect();
        assert_eq!(described, answered);
    }

    /// A path template with sample values, so it reaches its route.
    fn concrete(path: &str) -> String {
        path.replace("{uuid}", "01a07da8-c2bb-83e5-b9a2-279e0d16bc46")
            .replace("{version}", "00112233445566778899aabbccddeeff")
            .replace("{id}", "00112233445566778899aabbccddeeff")
            .replace("{other}", "no-such-file")
    }

    /// Every operation the description names is routed (one that needs a
    /// key asks for it; one that needs none answers a status it lists), and
    /// every other method on its paths is not (405).
    #[tokio::test]
    async fn every_described_route_is_routed_and_no_other_method() {
        let s = server().await;
        let described: BTreeSet<(String, String)> = operations().into_iter().collect();
        assert!(!described.is_empty());
        let paths: BTreeSet<&String> = described.iter().map(|(_, p)| p).collect();
        for path in paths {
            for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
                // Not following redirects, so each answer is the route's own.
                let answer = s
                    .client_not_following()
                    .request(
                        Method::from_bytes(method.as_bytes()).expect("a method"),
                        s.url(&concrete(path)),
                    )
                    .send()
                    .await
                    .expect("an answer");
                let status = answer.status().as_u16();
                if !described.contains(&(method.to_owned(), path.clone())) {
                    assert_eq!(status, 405, "{method} {path}");
                } else if keyed(method, path) {
                    assert_eq!(status, 401, "{method} {path}");
                } else {
                    assert!(lists(method, path, status), "{method} {path}: {status}");
                }
            }
        }
    }
}
