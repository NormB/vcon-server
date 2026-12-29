// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The MCP server: the HTTP API's operations as MCP tools for AI agents.
//!
//! It is served at `/mcp` on the TLS listener, in rmcp's stateless mode with
//! JSON answers, behind the same authentication as every route. The stdio
//! command in [`stdio`] forwards to it, so both transports pass one gate.

mod admin;
mod audit;
pub mod budget;
pub mod fence;
mod gate;
mod legal;
mod misfit;
pub mod stdio;
mod vcons;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rmcp::handler::server::common::schema_for_type;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ErrorCode, Extensions, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, ServerHandler};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub use gate::scope;

use crate::access::{self, Caller};
use crate::api::{self, App, Place, Problem};
use crate::audit::{Action, Actor, Entry};
use crate::ids::TenantId;
use crate::store::{Room, StoreError};

/// What every client is told the server holds.
const INSTRUCTIONS: &str = "vcon-server stores vCons, encrypted at rest, and \
keeps an audit log of every action. Its tools act only within the tenant of \
the API key that calls them, and only within that key's scopes; each call is \
recorded in the audit log.";

/// [`INSTRUCTIONS`], and which of the tools that write are served, so that an
/// agent does not look for one the operator left out.
fn instructions(specs: &[Spec]) -> String {
    let writing: Vec<&str> = specs
        .iter()
        .filter(|spec| !spec.read_only())
        .map(|spec| &*spec.tool.name)
        .collect();
    let served = if writing.is_empty() {
        "No tool that writes is served; the operator of the server can name some in \
         mcp.write_tools."
            .to_owned()
    } else if writing.len() == WRITE_TOOLS.len() {
        format!(
            "Each tool that writes is served: {}.",
            misfit::listed(writing)
        )
    } else {
        format!(
            "Of the tools that write, only {} can be called; the operator of the server can name \
             others in mcp.write_tools.",
            misfit::listed(writing)
        )
    };
    format!("{INSTRUCTIONS} {served}")
}

/// The limits from configuration that the MCP server applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Tool calls one key may make in a one-second window.
    pub calls_per_second: u32,
    /// Tool calls in flight on the server.
    pub concurrent: u32,
    /// The largest result, in bytes: of each of the two copies an answer
    /// holds, its text and its structured content.
    pub response_bytes: usize,
    /// The tools that change something and are served (`mcp.write_tools`).
    pub write_tools: WriteTools,
}

impl Limits {
    /// sipnab's defaults for the same limits.
    pub const DEFAULT: Limits = Limits {
        calls_per_second: 100,
        concurrent: 100,
        response_bytes: 1 << 20,
        write_tools: WriteTools::NONE,
    };
}

/// Every tool that is not read-only, in name order. None is served unless
/// `mcp.write_tools` names it: a key's scopes say what its holder may do, and
/// not what a model that reads other people's text may do with it.
pub const WRITE_TOOLS: [&str; 11] = [
    "admin_key_create",
    "admin_key_revoke",
    "admin_tenant_create",
    "admin_tenant_remove",
    "admin_tenant_retention",
    "legal_hold",
    "legal_release",
    "legal_restore",
    "vcon_delete",
    "vcon_replace",
    "vcon_store",
];

/// Some of [`WRITE_TOOLS`], one bit for each place in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriteTools(u16);

impl WriteTools {
    /// None of them.
    pub const NONE: WriteTools = WriteTools(0);

    /// Every one, for the tests of what each does.
    #[cfg(test)]
    pub(crate) const ALL: WriteTools = WriteTools((1 << WRITE_TOOLS.len()) - 1);

    /// The tools `names` names.
    ///
    /// # Errors
    ///
    /// The first name that is not one of [`WRITE_TOOLS`].
    pub fn named(names: &[String]) -> Result<WriteTools, &str> {
        names
            .iter()
            .try_fold(WriteTools::NONE, |WriteTools(bits), name| {
                let at = WRITE_TOOLS.iter().position(|tool| tool == name);
                at.map(|at| WriteTools(bits | 1 << at)).ok_or(name.as_str())
            })
    }

    /// Whether `name` is among them.
    #[must_use]
    pub fn has(self, name: &str) -> bool {
        WRITE_TOOLS
            .iter()
            .position(|tool| *tool == name)
            .is_some_and(|at| self.0 & 1 << at != 0)
    }
}

/// The hints a tool states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hints {
    pub(crate) read_only: bool,
    pub(crate) destructive: bool,
    pub(crate) idempotent: bool,
    /// It may reach a service that is not this server.
    pub(crate) open_world: bool,
}

impl Hints {
    pub(crate) const NONE: Hints = Hints {
        read_only: false,
        destructive: false,
        idempotent: false,
        open_world: false,
    };
}

/// A tool named `name` taking `A` as its arguments, with `hints`.
pub(crate) fn tool<A: rmcp::schemars::JsonSchema + 'static>(
    name: &'static str,
    description: &'static str,
    hints: Hints,
) -> Tool {
    Tool::new(name, description, schema_for_type::<A>()).with_annotations(
        ToolAnnotations::new()
            .read_only(hints.read_only)
            .destructive(hints.destructive)
            .idempotent(hints.idempotent)
            .open_world(hints.open_world),
    )
}

/// Why a tool did not answer with a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub(crate) enum Outcome {
    /// Its arguments do not fit its type; the gate records
    /// invalid-arguments.
    Arguments,
    /// The text of the argument with this name is none the tool can read;
    /// the gate records invalid-arguments.
    Malformed(&'static str),
    /// The tool refused before the layer it calls saw the call; the gate
    /// records the problem, and the result carries it.
    Refused(Problem),
    /// The layer the tool calls refused or failed, and recorded it; the
    /// result carries the problem.
    Answered(Problem),
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Outcome::Arguments => f.write_str("the arguments do not fit the tool"),
            Outcome::Malformed(name) => write!(f, "the argument {name} has the wrong form"),
            Outcome::Refused(problem) => write!(f, "refused: {}", problem.name().1),
            Outcome::Answered(problem) => write!(f, "answered: {}", problem.name().1),
        }
    }
}

impl std::error::Error for Outcome {}

/// A tool's running call.
pub(crate) type Running<'a> = Pin<Box<dyn Future<Output = Result<Value, Outcome>> + Send + 'a>>;

/// What a tool does with its caller and arguments.
pub(crate) type Run = for<'a> fn(&'a Server, Caller, JsonObject) -> Running<'a>;

/// One registered tool: what clients are shown, the action it is recorded
/// under, and what it runs.
#[derive(Debug, Clone)]
pub(crate) struct Spec {
    /// The tool as `tools/list` shows it.
    pub(crate) tool: Tool,
    /// The action its calls are recorded under.
    pub(crate) action: Action,
    /// What a call runs.
    pub(crate) run: Run,
}

impl Spec {
    /// Whether the tool states that it changes nothing.
    fn read_only(&self) -> bool {
        let hints = self.tool.annotations.as_ref();
        hints.and_then(|hints| hints.read_only_hint) == Some(true)
    }
}

/// A tool's arguments as its type, or the refusal when they do not fit.
pub(crate) fn arguments<A: DeserializeOwned>(arguments: JsonObject) -> Result<A, Outcome> {
    serde_json::from_value(Value::Object(arguments)).map_err(|_| Outcome::Arguments)
}

/// The MCP server's routes: `/mcp`, behind authentication and counting,
/// with every tool that only reads and each other one the configuration
/// names. A tool left out is unknown to `tools/list` and `tools/call` alike.
pub fn router(app: Arc<App>) -> Router {
    let on = app.search.settings.enabled;
    let specs = tools()
        .into_iter()
        .filter(|spec| on || spec.tool.name != "vcon_search")
        .filter(|spec| spec.read_only() || app.mcp.write_tools.has(&spec.tool.name))
        .collect();
    router_with(app, specs)
}

/// Every tool, by area.
pub(crate) fn tools() -> Vec<Spec> {
    let mut all = vcons::specs();
    all.extend(legal::specs());
    all.extend(audit::specs());
    all.extend(admin::specs());
    all
}

/// The caller's Store and its caller for Store, for a tool needing `scope`;
/// a tenant being removed is unavailable.
pub(crate) struct Opened {
    pub(crate) store: Arc<crate::store::Store>,
    pub(crate) who: crate::store::Caller,
    /// The caller's tenant.
    pub(crate) tenant: TenantId,
    /// The storage quota the tenant's writes are held to.
    pub(crate) quota: crate::limits::Quota,
}

impl std::fmt::Debug for Opened {
    // The store holds the tenant's keys; only the caller is shown.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opened")
            .field("who", &self.who)
            .finish_non_exhaustive()
    }
}

pub(crate) async fn opened(
    server: &Server,
    caller: Caller,
    scope: access::Scope,
) -> Result<Opened, Outcome> {
    let tenant = access::tenant_for(&caller, scope)
        .map_err(|_| Outcome::Refused(Problem::Forbidden(Some(scope))))?;
    let tenants = server.app.tenants.clone();
    let store = api::blocking(move || tenants.store(tenant))
        .await
        .map_err(|error| Outcome::Refused(api::unopened(error)))?;
    // One read of the tenant's limits for the tool call; the request's
    // rate was taken in `admit`, from the table as it was then.
    let quota = server
        .app
        .quota_of(tenant)
        .await
        .map_err(Outcome::Refused)?;
    Ok(Opened {
        store,
        who: crate::store::Caller { key: caller.key },
        tenant,
        quota,
    })
}

/// A stored version's JSON text, inflated within `limit` when it was
/// stored gzipped, with the characters the fence never holds raw escaped.
pub(crate) fn vcon_text(stored: &crate::store::Stored, limit: u64) -> Result<String, Outcome> {
    let damaged = || Outcome::Answered(Problem::Store(StoreError::Damaged));
    let text = api::inflated(stored, limit).map_err(Outcome::Answered)?;
    let text = std::str::from_utf8(&text).map_err(|_| damaged())?;
    Ok(fence::escape_json(text))
}

/// A result made of a stored vCon of `tenant`: `read` reads it once there is
/// room for it, and records the read; `page` then makes the result, in a
/// turn, since it inflates the whole vCon.
pub(crate) async fn stored_page<T: Send + 'static>(
    server: &Server,
    tenant: TenantId,
    read: impl FnOnce(Room<'_>) -> Result<T, StoreError> + Send + 'static,
    page: impl FnOnce(&T) -> Result<Value, Outcome> + Send + 'static,
) -> Result<Value, Outcome> {
    let app = &server.app;
    let (found, place) = app
        .read_stored(tenant, server.message.as_ref(), read)
        .await
        .map_err(Outcome::Answered)?;
    let turn = app.bodies.turn(Some(tenant)).await;
    api::blocking(move || {
        let _held = (place, turn);
        page(&found)
    })
    .await
}

/// A result holding a piece of `text`: `head`'s members, the piece fenced,
/// whether more follows and where, and the provenance sentence; the piece
/// from `cursor`, a byte offset an earlier page gave, as long as `room`
/// allows.
pub(crate) fn text_result(
    head: Value,
    text: &str,
    cursor: Option<&str>,
    room: usize,
) -> Result<Value, Outcome> {
    let start = match cursor {
        None => 0,
        Some(cursor) => cursor
            .parse::<usize>()
            .ok()
            .filter(|&at| at <= text.len() && text.is_char_boundary(at))
            .ok_or(Outcome::Malformed("cursor"))?,
    };
    let build = |piece: &str, next: Option<usize>| {
        let mut result = head.clone();
        result["vcon"] = fence::fence(piece).into();
        result["truncated"] = next.is_some().into();
        result["next_cursor"] = next.map(|at| at.to_string()).into();
        result["provenance"] = fence::PROVENANCE.into();
        result
    };
    let (piece, next) = budget::piece(text, start, |piece, more| {
        // The result is longer than the piece, so one that is too long
        // already is not written to be measured. A following page's cursor
        // is at most the text's length.
        piece.len() <= room && budget::size(&build(piece, more.then_some(text.len()))) <= room
    });
    Ok(build(piece, next))
}

/// The MCP server's routes with the tools in `specs`.
pub(crate) fn router_with(app: Arc<App>, specs: Vec<Spec>) -> Router {
    let server = Server {
        app: app.clone(),
        instructions: instructions(&specs).into(),
        specs: Arc::new(specs),
        gate: Arc::new(gate::Gate::new(app.mcp)),
        message: None,
    };
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        // TLS and the bearer key already stop a page that rebinds a name to
        // this server, and a deployment's host name is its own.
        .disable_allowed_hosts()
        // A web page sends an Origin header; no page may call /mcp.
        .enforce_origin_validation()
        .with_max_request_body_bytes(app.limits.body);
    let service: StreamableHttpService<Server, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), Default::default(), config);
    // POST only: GET and DELETE answer 405 before any key is asked for, and
    // the layer wraps this one route, never the router's fallback.
    Router::new().route(
        "/mcp",
        axum::routing::post_service(service)
            .route_layer(axum::middleware::from_fn_with_state(app, admit)),
    )
}

/// The MCP request handler: the tools, and the gate every call passes.
#[derive(Clone)]
pub(crate) struct Server {
    pub(crate) app: Arc<App>,
    specs: Arc<Vec<Spec>>,
    instructions: Arc<str>,
    gate: Arc<gate::Gate>,
    /// Where the message of the call is counted: only a tool that runs has
    /// one.
    message: Option<Arc<Place>>,
}

impl std::fmt::Debug for Server {
    // The app holds keys and stores; the tools and the gate are shown.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let tools: Vec<&str> = self.specs.iter().map(|spec| &*spec.tool.name).collect();
        f.debug_struct("Server")
            .field("tools", &tools)
            .field("gate", &self.gate)
            .finish_non_exhaustive()
    }
}

/// The caller a request to `/mcp` was admitted with.
fn caller_of(extensions: &Extensions) -> Option<Caller> {
    extensions
        .get::<axum::http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<Caller>())
        .copied()
}

/// The room a request to `/mcp` was admitted with.
fn room_of(extensions: &Extensions) -> Option<Arc<Place>> {
    extensions
        .get::<axum::http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<Arc<Place>>())
        .cloned()
}

/// Whether `caller` may call the tool, by the scope rule; the refusal that
/// names the scope when it may not.
fn allowed(caller: &Caller, tool: &Tool) -> Result<(), Problem> {
    match scope(&tool.name, tool.annotations.as_ref()) {
        Some(scope) if access::require(caller, scope).is_ok() => Ok(()),
        needed => Err(Problem::Forbidden(needed)),
    }
}

impl Server {
    /// Records a refusal in the caller's log and returns it, or audit-failed
    /// when the record cannot be written.
    async fn recorded(&self, caller: Caller, action: Action, problem: Problem) -> ErrorData {
        let entry = refusal(caller, action, problem);
        gate::refused(self.app.refuse(caller.tenant, entry, problem).await, None)
    }

    /// Records invalid-arguments in the caller's log and returns it with
    /// `detail`, or audit-failed when the record cannot be written.
    async fn unfit(&self, caller: Caller, action: Action, detail: String) -> ErrorData {
        let mut error = self
            .recorded(caller, action, Problem::InvalidArguments)
            .await;
        if error.code == ErrorCode::INVALID_PARAMS
            && let Some(data) = &mut error.data
        {
            data["detail"] = detail.into();
        }
        error
    }

    /// The document of a tool's refusal. A list or a search refused for want
    /// of a purpose is told which ones there are, as on the HTTP routes.
    async fn refused(&self, caller: Caller, action: Action, problem: Problem) -> Value {
        if matches!(problem, Problem::PurposeRequired)
            && matches!(action, Action::List | Action::Search)
            && let Some(tenant) = caller.tenant
        {
            let tenants = self.app.tenants.clone();
            let store = api::blocking(move || match tenants.consent_required(tenant) {
                Ok(true) => tenants.store(tenant).ok(),
                _ => None,
            })
            .await;
            if let Some(store) = store {
                return api::purpose::choices(&store, "the argument purpose").await;
            }
        }
        problem.document()
    }

    /// Counts a refusal in the caller's log and returns it, or audit-failed
    /// when the count cannot be written.
    async fn counted(
        &self,
        caller: Caller,
        action: Action,
        problem: Problem,
        retry: Option<std::time::Duration>,
    ) -> ErrorData {
        if count(&self.app, caller.tenant, refusal(caller, action, problem)).await {
            gate::refused(problem, retry)
        } else {
            gate::refused(Problem::AuditFailed, None)
        }
    }
}

/// The record of a call the gate refused.
fn refusal(caller: Caller, action: Action, problem: Problem) -> Entry {
    Entry {
        actor: Actor::Key(caller.key),
        action,
        target: None,
        version: None,
        status: problem.status().as_u16(),
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        // rmcp's default names rmcp itself; the server names itself.
        info.server_info = Implementation::new("vcon-server", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(self.instructions.to_string());
        info
    }

    /// The tools the caller's key may call, by the scope rule.
    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let caller = caller_of(&context.extensions);
        let mut tools: Vec<Tool> = self
            .specs
            .iter()
            .filter(|spec| caller.is_some_and(|caller| allowed(&caller, &spec.tool).is_ok()))
            .map(|spec| spec.tool.clone())
            .collect();
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(ListToolsResult::with_all_items(tools))
    }

    /// The gate every tool call passes, in order: the key's rate, a free
    /// slot, a known tool, the tool's scope, then the tool with arguments
    /// that fit it. Each refusal is recorded, or counted for rate and
    /// capacity, before it is sent.
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some(caller) = caller_of(&context.extensions) else {
            // Every request reaches here through admit, which sets it.
            return Err(gate::refused(Problem::Unauthorized, None));
        };
        let spec = self
            .specs
            .iter()
            .find(|spec| spec.tool.name == request.name);
        let action = spec.map_or(Action::Mcp, |spec| spec.action);
        let limit = self.gate.limits.calls_per_second;
        if let Err(retry) = self.gate.windows.take(caller.key, limit, Instant::now()) {
            return Err(self
                .counted(caller, action, Problem::RateLimited, Some(retry))
                .await);
        }
        let Some(slot) = self.gate.slot() else {
            return Err(self
                .counted(caller, action, Problem::AtCapacity, None)
                .await);
        };
        let Some(spec) = spec else {
            return Err(self.recorded(caller, action, Problem::UnknownTool).await);
        };
        if let Err(refused) = allowed(&caller, &spec.tool) {
            return Err(self.recorded(caller, action, refused).await);
        }
        // The tool runs in its own task, so a panic in it is answered and
        // recorded as internal instead of leaving the request unanswered. It
        // goes on when the client is gone, with the arguments in memory: the
        // slot and the message's room are the task's.
        let (run, arguments) = (spec.run, request.arguments.unwrap_or_default());
        let server = Self {
            message: room_of(&context.extensions),
            ..self.clone()
        };
        let misfit = misfit::Misfit::of(&spec.tool, &arguments);
        let ran = tokio::spawn(async move {
            let _slot = slot;
            (run)(&server, caller, arguments).await
        })
        .await;
        let Ok(ran) = ran else {
            let failed = Problem::Store(StoreError::Io);
            let entry = refusal(caller, action, failed);
            let problem = self.app.refuse(caller.tenant, entry, failed).await;
            return Ok(CallToolResult::structured_error(problem.document()).into());
        };
        match ran {
            Ok(value) => Ok(CallToolResult::structured(value).into()),
            Err(Outcome::Arguments) => Err(self.unfit(caller, action, misfit.detail(None)).await),
            Err(Outcome::Malformed(name)) => {
                Err(self.unfit(caller, action, misfit.detail(Some(name))).await)
            }
            Err(Outcome::Refused(problem)) => {
                let entry = refusal(caller, action, problem);
                let problem = self.app.refuse(caller.tenant, entry, problem).await;
                let document = self.refused(caller, action, problem).await;
                Ok(CallToolResult::structured_error(document).into())
            }
            Err(Outcome::Answered(problem)) => {
                Ok(CallToolResult::structured_error(problem.document()).into())
            }
        }
    }
}

/// Counts `entry` in `tenant`'s log, or in the admin log for an operator key
/// or a tenant whose log cannot be opened; false when it cannot be.
async fn count(app: &Arc<App>, tenant: Option<TenantId>, entry: Entry) -> bool {
    let tenants = app.tenants.clone();
    api::blocking(move || match tenant.and_then(|t| tenants.store(t).ok()) {
        Some(store) => store.count(&entry).is_ok(),
        None => tenants.count_admin(&entry).is_ok(),
    })
    .await
}

/// Every request to `/mcp`, before rmcp reads it: the bearer key is
/// authenticated as on every route, the caller's tenant opened, the body
/// read within the limits, and the caller passed on inside the request.
/// Each answered request is then counted in the key's log; one that cannot
/// be counted answers audit-failed.
///
/// The body and the values rmcp makes of it have one place, which goes with
/// the request to the task the tool runs in: the message is counted until the
/// tool has ended. The text of a vCon to store is in the body, whose two
/// copies stand for that text and for its sealed copy once the body is gone.
async fn admit(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let (mut parts, body) = request.into_parts();
    let caller = match api::authenticated(&app, &parts.headers).await {
        Ok(caller) => caller,
        Err(refused) => return refused.into_response(),
    };
    // A tenant being removed, or refused by the start, answers 503 as on
    // every route ([`api::unopened`]), and is counted in the admin log,
    // since its own may already be gone.
    let tenants = app.tenants.clone();
    let unopened = caller
        .tenant
        .and_then(|tenant| tenants.store(tenant).err())
        .map(api::unopened);
    let answer = if let Some(refused) = unopened {
        refused.into_response()
    } else {
        let place = Arc::new(app.bodies.place(caller.tenant));
        match app.read_body_in(body, &parts.headers, &place).await {
            Ok(body) => {
                let json = is_json(&parts.headers);
                // rmcp parses a body of this type alone.
                let room = if json {
                    api::room_for_values(&body, &place)
                } else {
                    Ok(())
                };
                match room {
                    Ok(()) => {
                        parts.extensions.insert(caller);
                        parts.extensions.insert(place);
                        let request = Request::from_parts(parts, Body::from(body));
                        as_documented(next.run(request).await, json)
                    }
                    Err(refused) => refused.into_response(),
                }
            }
            Err(refused) => refused.into_response(),
        }
    };
    let entry = Entry {
        actor: Actor::Key(caller.key),
        action: Action::Mcp,
        target: None,
        version: None,
        status: answer.status().as_u16(),
    };
    if count(&app, caller.tenant, entry).await {
        answer
    } else {
        Problem::AuditFailed.into_response()
    }
}

/// Whether the request's media type is application/json, parameters aside.
fn is_json(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
}

/// The transport's answer, with the status openapi.json gives: it answers
/// 415 for application/json that is no JSON-RPC message, which the
/// document calls 400 (not one JSON-RPC message), keeping 415 for a body
/// that is not application/json.
fn as_documented(answer: Response, json: bool) -> Response {
    if !(json && answer.status() == axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE) {
        return answer;
    }
    let (mut parts, body) = answer.into_parts();
    parts.status = axum::http::StatusCode::BAD_REQUEST;
    Response::from_parts(parts, body)
}

#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod tests;
