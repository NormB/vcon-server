// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The vCon tools, for tenant keys: the same work as the `/vcons` routes.

use rmcp::model::JsonObject;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Hints, Outcome, Running, Server, Spec, arguments, budget, opened, text_result, tool};
use crate::access::{Caller, Scope};
use crate::api::{self, Problem};
use crate::audit::Action;
use crate::consent::Asked;
use crate::ids::{TenantId, VersionId};
use crate::store::{Created, Cursor, ListQuery, Room, Stored};

/// The vCon tools.
pub(super) fn specs() -> Vec<Spec> {
    let read = Hints {
        read_only: true,
        idempotent: true,
        ..Hints::NONE
    };
    vec![
        Spec {
            tool: tool::<GetArgs>(
                "vcon_get",
                "Returns the current version of the vCon with this uuid in the key's tenant: \
                 its uuid, version id, whether it was stored gzipped, and its JSON text \
                 between untrusted-vcon-data markers, from cursor up to max_bytes, with \
                 next_cursor when more follows.",
                read,
            ),
            action: Action::Read,
            run: get,
        },
        Spec {
            tool: tool::<ListArgs>(
                "vcon_list",
                "Returns the key's tenant's live vCons, newest stored first: each uuid, \
                 current version id, first stored time and current version's time, at most \
                 limit of them (1 to 1000, default 100), stored between since and until \
                 (RFC 3339), after cursor, within max_bytes, with next_cursor when more \
                 follow, and looked, the limit, cursor, since and until that were applied \
                 (null for none). A deleted vCon is not listed.",
                read,
            ),
            action: Action::List,
            run: list,
        },
        Spec {
            tool: tool::<SearchArgs>(
                "vcon_search",
                "Searches the key's tenant's live vCons first stored between since \
                 (included) and until (not included, now when left out, RFC 3339) for text \
                 in their parties, subject, dialog and analysis, and returns each hit's \
                 uuid, version, times and the count of fields matched by part, never the \
                 text, with next when the scan stopped before the window's end. Each \
                 search and each hit is recorded.",
                read,
            ),
            action: Action::Search,
            run: search,
        },
        Spec {
            tool: tool::<StoreArgs>(
                "vcon_store",
                "Stores a new vCon, given as its JSON text, in the key's tenant, and returns \
                 its uuid, version id and created: true; the same bytes already current give \
                 created: false and the current version. warnings, present only when there \
                 are any, lists what the vCon's draft asks with SHOULD that it does not do, \
                 and the relaxed rules it breaks. signature, present only for a signed vCon, \
                 names its algorithm (alg) and, when the server checks signatures, what the \
                 check found (check: verified or unverified).",
                Hints {
                    idempotent: true,
                    // With url_fetch on, the server fetches the files the
                    // vCon refers to.
                    open_world: true,
                    ..Hints::NONE
                },
            ),
            action: Action::Create,
            run: store,
        },
        Spec {
            tool: tool::<ReplaceArgs>(
                "vcon_replace",
                "Replaces the current version of the vCon with this uuid in the key's \
                 tenant, which version must name, with the JSON text given, and returns the \
                 uuid, the new version id and any warnings and signature, as vcon_store gives \
                 them. The replaced version is kept for legal reads until its retention \
                 period, counted from when it was stored, ends.",
                Hints {
                    destructive: true,
                    open_world: true,
                    ..Hints::NONE
                },
            ),
            action: Action::Replace,
            run: replace,
        },
        Spec {
            tool: tool::<UuidArgs>(
                "vcon_delete",
                "Deletes the vCon with this uuid in the key's tenant, hiding it from vCon \
                 reads at once, and returns the uuid; a legal key can still read or restore \
                 it until its retention period ends, and a deleted uuid answers the same \
                 again.",
                Hints {
                    destructive: true,
                    idempotent: true,
                    ..Hints::NONE
                },
            ),
            action: Action::Delete,
            run: delete,
        },
    ]
}

/// The arguments of `vcon_search`: the body of `POST /vcons/search`. The
/// tool reads them by that route's one rule (`search::Query::from_json`);
/// this type gives the schema `tools/list` shows.
#[derive(Debug, Clone, Deserialize, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
#[expect(
    dead_code,
    reason = "the schema only: search::Query::from_json reads the arguments"
)]
pub(super) struct SearchArgs {
    /// What to find: 1 to 256 characters after trimming.
    text: String,
    /// substring (the default) or regex, matched in linear time.
    #[serde(rename = "match")]
    mode: Option<String>,
    /// insensitive (the default) or sensitive.
    case: Option<String>,
    /// Any of parties, subject, dialog, analysis; all four when left out.
    parts: Option<Vec<String>>,
    /// The window's start by first stored time, included (RFC 3339).
    since: String,
    /// The window's end, not included (RFC 3339); now when left out.
    until: Option<String>,
    /// vCons to scan in this call, at most the server's search.max_scan.
    scan: Option<u64>,
    /// Hits to answer in this call, at most the server's search.max_hits.
    hits: Option<u64>,
    /// The next an earlier answer gave, to go on in the same window.
    cursor: Option<String>,
    /// Why the vCons are searched: one token, as vcon_get takes it. A tenant that requires
    /// consent refuses a search without one, and searches only vCons whose consent record
    /// lists it and allows the whole vCon.
    purpose: Option<String>,
}

/// What a list or a search of `tenant` is asked for: the purpose its
/// arguments name, and whether the tenant requires one.
async fn asked(server: &Server, tenant: TenantId, purpose: Option<&str>) -> Result<Asked, Outcome> {
    let purpose = purpose
        .map(api::purpose::token)
        .transpose()
        .map_err(Outcome::Refused)?
        .map(str::to_owned);
    let required = consent_required(server, tenant).await?;
    if required && purpose.is_none() {
        return Err(Outcome::Refused(Problem::PurposeRequired));
    }
    Ok(Asked { purpose, required })
}

/// Whether `tenant` requires consent, read now.
async fn consent_required(server: &Server, tenant: TenantId) -> Result<bool, Outcome> {
    let tenants = server.app.tenants.clone();
    api::blocking(move || tenants.consent_required(tenant))
        .await
        .map_err(|e| Outcome::Refused(Problem::Tenant(e)))
}

fn search<'a>(server: &'a Server, caller: Caller, mut args: JsonObject) -> Running<'a> {
    Box::pin(async move {
        // The purpose is no part of the request rule, which the route's
        // body shares: there it is a header.
        let purpose = match args.remove("purpose") {
            None | Some(Value::Null) => None,
            Some(Value::String(purpose)) => Some(purpose),
            Some(_) => return Err(Outcome::Arguments),
        };
        let at = opened(server, caller, Scope::Read).await?;
        let tenant = at.tenant;
        let asked = asked(server, tenant, purpose.as_deref()).await?;
        let body = Value::Object(args);
        let budget = Some(server.app.mcp.response_bytes);
        api::search_route::searched(
            &server.app,
            caller.key,
            tenant,
            at.store,
            &body,
            budget,
            asked,
        )
        .await
        .map_err(|unanswered| {
            if unanswered.kept {
                Outcome::Answered(unanswered.problem)
            } else {
                Outcome::Refused(unanswered.problem)
            }
        })
    })
}

/// The arguments of `vcon_store`.
#[derive(Debug, Clone, Deserialize, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(super) struct StoreArgs {
    /// The vCon's JSON text, stored byte for byte as given.
    vcon: String,
}

fn store<'a>(server: &'a Server, caller: Caller, args: JsonObject) -> Running<'a> {
    Box::pin(async move {
        let args: StoreArgs = arguments(args)?;
        let body = axum::body::Bytes::from(args.vcon);
        let allow = match caller.tenant {
            Some(tenant) => {
                server
                    .app
                    .tenant_limits(tenant)
                    .await
                    .map_err(Outcome::Refused)?
                    .allow
            }
            None => vcon::rules::Allow::default(),
        };
        let (mut found, signer) =
            api::read_vcon(&server.app, caller.tenant, body.clone(), None, allow)
                .await
                .map_err(Outcome::Refused)?;
        let at = opened(server, caller, Scope::Write).await?;
        let tenant = at.tenant;
        let limits = server
            .app
            .tenant_limits(tenant)
            .await
            .map_err(Outcome::Refused)?;
        let warnings = api::check_stored(
            &server.app,
            tenant,
            limits,
            body.clone(),
            &found,
            server.message.as_ref(),
        )
        .await
        .map_err(Outcome::Refused)?;
        found.warnings.extend(warnings);
        // Store records its own outcome; the inspection comes back for the
        // result.
        let (made, found, signer) = api::blocking(move || {
            let made = at
                .store
                .create_signed(&at.who, &found, signer.as_ref(), &body, at.quota);
            (made, found, signer)
        })
        .await;
        let made = made.map_err(|e| Outcome::Answered(Problem::Store(e)))?;
        let (version, created) = match made {
            Created::New(version) => (version, true),
            Created::Same(version) => (version, false),
        };
        if created {
            api::stored_unchecked(&server.app, tenant, limits, &found);
            api::stored_signed(tenant, signer.as_ref());
        }
        Ok(described(
            json!({
                "uuid": found.uuid.to_string(),
                "version": version.to_string(),
                "created": created,
            }),
            &found,
            signer.as_ref(),
        ))
    })
}

/// The arguments of `vcon_replace`.
#[derive(Debug, Clone, Deserialize, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(super) struct ReplaceArgs {
    /// The vCon's uuid, in RFC 9562 text form; the new text must hold it.
    uuid: String,
    /// The current version's id, as vcon_get or vcon_store gave it.
    version: String,
    /// The new version's JSON text, stored byte for byte as given.
    vcon: String,
}

fn replace<'a>(server: &'a Server, caller: Caller, args: JsonObject) -> Running<'a> {
    Box::pin(async move {
        let args: ReplaceArgs = arguments(args)?;
        let uuid = vcon::parse_uuid(&args.uuid).ok_or(Outcome::Malformed("uuid"))?;
        let current = VersionId::parse(&args.version).ok_or(Outcome::Malformed("version"))?;
        let body = axum::body::Bytes::from(args.vcon);
        let allow = match caller.tenant {
            Some(tenant) => {
                server
                    .app
                    .tenant_limits(tenant)
                    .await
                    .map_err(Outcome::Refused)?
                    .allow
            }
            None => vcon::rules::Allow::default(),
        };
        let (mut found, signer) =
            api::read_vcon(&server.app, caller.tenant, body.clone(), None, allow)
                .await
                .map_err(Outcome::Refused)?;
        if found.uuid != uuid {
            return Err(Outcome::Refused(Problem::PathUuidMismatch));
        }
        let at = opened(server, caller, Scope::Write).await?;
        let tenant = at.tenant;
        let limits = server
            .app
            .tenant_limits(tenant)
            .await
            .map_err(Outcome::Refused)?;
        let warnings = api::check_stored(
            &server.app,
            tenant,
            limits,
            body.clone(),
            &found,
            server.message.as_ref(),
        )
        .await
        .map_err(Outcome::Refused)?;
        found.warnings.extend(warnings);
        let (replaced, found, signer) = api::blocking(move || {
            let replaced =
                at.store
                    .replace_signed(&at.who, current, &found, signer.as_ref(), &body, at.quota);
            (replaced, found, signer)
        })
        .await;
        let version = replaced.map_err(|e| Outcome::Answered(Problem::Store(e)))?;
        api::stored_unchecked(&server.app, tenant, limits, &found);
        api::stored_signed(tenant, signer.as_ref());
        Ok(described(
            json!({"uuid": uuid.to_string(), "version": version.to_string()}),
            &found,
            signer.as_ref(),
        ))
    })
}

/// A store's or replace's `result`, with `warnings` added when the vCon has
/// any, as the HTTP answer has a body only then, and `signature` when it is
/// signed: what the HTTP answer's header `Vcon-Signature` says.
fn described(
    mut result: Value,
    found: &vcon::read::Inspection,
    signer: Option<&crate::audit::chain::Signer>,
) -> Value {
    if !found.warnings.is_empty() {
        result["warnings"] = api::warnings_json(found);
    }
    if let Some(signer) = signer {
        result["signature"] = json!({"alg": api::claimed_algorithm(signer)});
        if let Some(check) = signer.check {
            result["signature"]["check"] = check.as_str().into();
        }
    }
    result
}

/// The arguments of a tool that takes only a uuid.
#[derive(Debug, Clone, Deserialize, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(super) struct UuidArgs {
    /// The vCon's uuid, in RFC 9562 text form.
    pub(super) uuid: String,
}

fn delete<'a>(server: &'a Server, caller: Caller, args: JsonObject) -> Running<'a> {
    Box::pin(async move {
        let args: UuidArgs = arguments(args)?;
        let uuid = vcon::parse_uuid(&args.uuid).ok_or(Outcome::Malformed("uuid"))?;
        let at = opened(server, caller, Scope::Delete).await?;
        // The tenant's own period, else the server's, read now, as
        // DELETE /vcons/{uuid} reads it; unread, nothing is deleted.
        let tenants = server.app.tenants.clone();
        let tenant = at.tenant;
        let retention = api::blocking(move || tenants.retention(tenant))
            .await
            .map_err(|_| Outcome::Refused(Problem::Unavailable))?
            .unwrap_or(server.app.retention_default);
        api::blocking(move || at.store.delete(&at.who, uuid, retention))
            .await
            .map_err(|e| Outcome::Answered(Problem::Store(e)))?;
        Ok(json!({"uuid": uuid.to_string()}))
    })
}

/// The arguments of `vcon_get`.
#[derive(Debug, Clone, Deserialize, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(super) struct GetArgs {
    /// The vCon's uuid, in RFC 9562 text form.
    uuid: String,
    /// The next_cursor a previous page of this vCon gave.
    cursor: Option<String>,
    /// The most bytes the result may hold; the server's ceiling applies.
    max_bytes: Option<u64>,
    /// Why the vCon is read: one token of a-z, 0-9, underscore, dot or hyphen, 1 to 64
    /// characters, as the Purpose header of GET /vcons/{uuid}. A tenant that requires
    /// consent refuses the read unless it is named and the vCon's consent record lists it
    /// and allows the whole vCon.
    purpose: Option<String>,
}

fn get<'a>(server: &'a Server, caller: Caller, args: JsonObject) -> Running<'a> {
    Box::pin(async move {
        let args: GetArgs = arguments(args)?;
        let uuid = vcon::parse_uuid(&args.uuid).ok_or(Outcome::Malformed("uuid"))?;
        // A purpose that is not one token is wrong whether or not the
        // tenant requires consent, as a Purpose header is.
        let purpose = args
            .purpose
            .as_deref()
            .map(api::purpose::token)
            .transpose()
            .map_err(Outcome::Refused)?;
        let room = budget::resolve(args.max_bytes, server.app.mcp.response_bytes);
        let at = opened(server, caller, Scope::Read).await?;
        // A tenant that requires consent is refused a read that names no
        // purpose, or one its record does not allow, as GET /vcons/{uuid}
        // refuses it; the tool returns the whole vCon, so the full view's
        // rule applies. A refusal is recorded as the read it was.
        let tenant = at.tenant;
        if consent_required(server, tenant).await? {
            api::purpose::decide(&at.store, uuid, purpose, crate::consent::View::Full)
                .await
                .map_err(Outcome::Refused)?;
        }
        // Store records the read, with the purpose it named, before any of
        // its text is returned.
        let stated = purpose.map(str::to_owned);
        let inflated = server.app.limits.inflated;
        super::stored_page(
            server,
            tenant,
            move |space: Room<'_>| {
                at.store
                    .read_as(&at.who, uuid, Action::Read, stated.as_deref(), space)
            },
            move |stored: &Stored| {
                let text = super::vcon_text(stored, inflated)?;
                let head = json!({
                    "uuid": uuid.to_string(),
                    "version": stored.version.to_string(),
                    "gzip": stored.gzip,
                });
                text_result(head, &text, args.cursor.as_deref(), room)
            },
        )
        .await
    })
}

/// The arguments of `vcon_list`.
#[derive(Debug, Clone, Deserialize, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(super) struct ListArgs {
    /// How many vCons at most: 1 to 1000, 100 when left out.
    limit: Option<u64>,
    /// The next_cursor a previous page gave.
    cursor: Option<String>,
    /// Only vCons first stored at or after this time (RFC 3339).
    since: Option<String>,
    /// Only vCons first stored before this time (RFC 3339).
    until: Option<String>,
    /// The most bytes the result may hold; the server's ceiling applies.
    max_bytes: Option<u64>,
    /// Why the vCons are listed: one token, as vcon_get takes it. A tenant that requires
    /// consent refuses a list without one, and lists only vCons whose consent record lists it.
    purpose: Option<String>,
}

fn list<'a>(server: &'a Server, caller: Caller, args: JsonObject) -> Running<'a> {
    Box::pin(async move {
        let args: ListArgs = arguments(args)?;
        // The values' one rule, as GET /vcons reads them.
        let query = ListQuery::new(
            args.limit,
            args.cursor.as_deref(),
            args.since.as_deref(),
            args.until.as_deref(),
        )
        .map_err(|_| Outcome::Refused(Problem::BadQuery))?;
        let looked = json!({
            "cursor": args.cursor,
            "limit": args.limit.unwrap_or(ListQuery::DEFAULT_LIMIT.into()),
            "since": args.since,
            "until": args.until,
        });
        let room = budget::resolve(args.max_bytes, server.app.mcp.response_bytes);
        let at = opened(server, caller, Scope::Read).await?;
        let tenant = at.tenant;
        let asked = asked(server, tenant, args.purpose.as_deref()).await?;
        api::blocking(move || {
            let listing = at
                .store
                .list_for(&at.who, &query, &asked)
                .map_err(|e| Outcome::Answered(Problem::Store(e)))?;
            let rows = match listing.to_json()["vcons"].take() {
                Value::Array(rows) => rows,
                _ => Vec::new(),
            };
            let page = |kept: usize| {
                let next = if kept < rows.len() {
                    Some(Cursor::after(&listing.vcons[kept - 1]))
                } else {
                    listing.next
                };
                json!({
                    "looked": looked,
                    "vcons": rows[..kept],
                    "truncated": next.is_some(),
                    "next_cursor": next.map(|c| c.to_string()),
                })
            };
            let kept = budget::rows_that_fit(rows.len(), |n| budget::size(&page(n)) <= room);
            Ok(page(kept))
        })
        .await
    })
}
