+++
title = "Tenants and keys"
description = "How tenants keep their data apart, what each key scope allows, and how keys are made and revoked."
weight = 49

[extra]
group = "concepts"
+++

## Tenants

A tenant is one customer, department or application whose vCons must be kept
apart from everyone else's. Each tenant has:

- its own **tenant key**, wrapped by the master key, which wraps the data key
  of each of its stored versions and keys its catalog;
- with the catalogs in the data directory, the default, its own
  **directory** under `data_dir/tenants/`, holding its catalog
  (`catalog.sqlite`) and its sealed object files, or, with
  [S3 storage](@/docs/s3-storage.md), its catalog only, with its objects
  under `tenants/<tenant id>/objects/` in the bucket. With the
  [catalogs in PostgreSQL](@/docs/postgres-catalog.md), its catalog is rows
  of the database;
- its own **retention period**, or the server default;
- its own **audit log**, inside its catalog.

A tenant's name is 1 to 128 characters, with no control characters and no
space at either end, and unique on the server. Its id is 32 hexadecimal
digits, chosen by the server.

A uuid is unique within its tenant: two tenants may each hold a vCon with the
same uuid, and neither can tell.

## Keys and scopes

Every API request but the [session routes](@/docs/session-origin.md) carries a bearer key:

```http
Authorization: Bearer vcs_0123456789abcdef_<43 characters>
```

A token is `vcs_`, a 16-hex-digit key id, `_`, and a 32-byte random secret in
base64url without padding. The server keeps only the SHA-256 of the token, so
a token is shown once, when the key is made, and cannot be recovered. The key
id in the token is not secret; it names the key in lists and audit records.

A **tenant key** belongs to one tenant and holds any of six scopes:

| Scope | Allows |
|---|---|
| `write` | `POST /vcons` and `PUT /vcons/{uuid}`; `POST /vcons/{uuid}/renew`; `PUT` and `DELETE /vcons/{uuid}/consent` |
| `read` | `GET /vcons` and `GET /vcons/{uuid}`, `GET /vcons/{uuid}/consent`, and `POST /vcons/search` when [search](@/docs/search-text.md) is on |
| `delete` | `DELETE /vcons/{uuid}` and `POST /vcons/{uuid}/erase-party` |
| `legal` | the `/legal/` routes: reads of deleted vCons and old versions, restore, legal holds |
| `audit` | `GET /audit`: the tenant's own [audit log](@/docs/audit-logs.md), and `GET /audit/checkpoints` and `GET /audit/checkpoint-keys`: its signed checkpoints and their keys |
| `tenant_admin` | the `/tenant/` routes: a tenant's settings, its usage, its keys and its memberships, for the tenant's administrator; the role `tenant-admin` gives it; see [administer a tenant with a key](@/docs/tenant-administration.md) |

An **operator key** belongs to no tenant and holds one scope: `admin`, which
allows the `/admin/` routes but one: tenants, their keys and the admin audit
log; `metrics`, which allows [`GET /metrics`](@/docs/http-api.md#metrics) and
nothing else, for a metrics scraper; or, since 0.6.2, `inventory`, which
allows `GET /admin/inventory` and nothing else, for
[a fleet's reader](@/docs/fleet.md). A tenant key can never hold one of the
three, and an operator key can never reach a tenant's vCons.

Any valid key may ask `GET /key`, which answers with the key's own id,
tenant and scopes, `GET /health` and `GET /openapi.json`.

Give each producer, reader and process its own key with only the scopes it
needs, and a label that says who holds it. A request whose key lacks the scope
is refused with [`forbidden`](@/problems/forbidden.md) and recorded.

## Making and revoking keys

- **Operator keys** are made only on the server's host, with
  `vcon-server key create --operator`, with `--scope metrics` added for a
  scraper or `--scope inventory` for a fleet's reader, never over HTTP. A leaked operator key cannot be
  used to make another. See the [command line](@/docs/command-line.md).
- **Tenant keys** are made with `POST /admin/tenants/{id}/keys` (or
  `vcon-server key create --tenant`), or by the tenant's administrator with
  `POST /tenant/keys`. The answer carries the token once, with
  `Cache-Control: no-store`.
- **Expiry:** a new key expires 90 days after it is made, unless its maker
  names 1 to 365 days or no expiry; `keys.no_expiry = false` refuses a key
  with no expiry. A key past its expiry is refused with
  [`key-expired`](@/problems/key-expired.md). A key made before release
  0.4.4 has no expiry.
- **Revoking** a key (`DELETE /admin/keys/{id}`, or `DELETE /tenant/keys/{id}`
  by the tenant's administrator) refuses its next request; a request
  already under way finishes.
- **Removing a tenant** revokes its keys in the same step.
- **Rates:** with [`[limits.rate]`](@/docs/tenant-limits.md) configured, a
  key or a tenant past its rate is refused with
  [`rate-limited`](@/problems/rate-limited.md) (429) before the request's
  body is read.

## Removing a tenant

`DELETE /admin/tenants/{id}` removes a tenant that keeps no version; one
that keeps a version is refused with
[`holds-vcons`](@/problems/holds-vcons.md). With `?force=true` it also
removes one that does, with its vCons, unless a vCon of the tenant is under
a legal hold: then it is refused with
[`under-hold`](@/problems/under-hold.md). Over HTTP nothing
passes a legal hold; only `vcon-server tenant remove --force --override-holds`,
run with the server stopped, can.

While a tenant is being removed, its keys get [`unavailable`](@/problems/unavailable.md)
(503); once it is gone they get [`unauthorized`](@/problems/unauthorized.md) (401).
