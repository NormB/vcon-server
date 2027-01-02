+++
title = "Tenants and keys"
description = "How the server keeps the data of each customer or department apart, which keys there are, and what each scope allows."
weight = 50

[extra]
group = "concepts"
+++

Two questions come up when more than one program or customer uses a server: whose data is it,
and who may do what with it? A [tenant](@/docs/glossary.md#tenant) answers the first, and a key answers the second.

```text
server
├── tenant acme
│   ├── vCons, audit log, retention period
│   ├── key "recorder"      write
│   ├── key "reports"       read
│   └── key "auditor"       audit
├── tenant globex
│   ├── vCons, audit log, retention period
│   └── key "app"           write, read
└── operator keys           manage tenants and their keys; read no vCon
```

Most servers start with one tenant, and [getting started](@/docs/getting-started.md) makes it.
[Do I need a second tenant?](@/docs/second-tenant.md) To make keys step by step, see
[use keys and scopes](@/docs/keys-and-scopes.md).

## Tenants

A tenant is one customer, department or application whose [vCons](@/docs/glossary.md#vcon) are kept apart from all
others. Each tenant has its own vCons, its own keys, its own
[retention period](@/docs/retention-and-holds.md) and its own [audit log](@/docs/audit-logs.md).

A request names no tenant. The key belongs to one tenant, and so the request works in that
tenant and nowhere else. A vCon of another tenant answers `404`, as one that does not exist.

A tenant's name is 1 to 128 characters, with no control characters and no
space at either end, and unique on the server. Its id is 32 hexadecimal
digits, chosen by the server.

A uuid is unique within its tenant. Two tenants may each hold a vCon with the same uuid, and
neither can tell.

## Keys and scopes

Every API request but the [session routes](@/docs/session-origin.md) carries a bearer key:

```http
Authorization: Bearer vcs_0123456789abcdef_<43 characters>
```

The token is the whole text from `vcs_` on. It is shown once, when the key is made. The server
keeps only its SHA-256, so a lost token cannot be shown again: make a new key. The first part,
16 hexadecimal digits, is the id of the key. It is no secret, and it names the key in lists and
audit logs. The second part is the secret, 32 random bytes.

A **tenant key** belongs to one tenant and holds any of six scopes:

| Scope | Allows |
|---|---|
| `write` | `POST /vcons` and `PUT /vcons/{uuid}`; `POST /vcons/{uuid}/renew`; `PUT` and `DELETE /vcons/{uuid}/consent` |
| `read` | `GET /vcons` and `GET /vcons/{uuid}`, `GET /vcons/{uuid}/consent`, and `POST /vcons/search` when [search](@/docs/search-text.md) is on |
| `delete` | `DELETE /vcons/{uuid}` and `POST /vcons/{uuid}/erase-party` |
| `legal` | the `/legal/` routes: reads of deleted vCons and old versions, restore, legal holds, and [the search for a person](@/docs/http-api.md#find-a-person) |
| `audit` | `GET /audit`: the tenant's own [audit log](@/docs/audit-logs.md), and `GET /audit/checkpoints` and `GET /audit/checkpoint-keys`: its signed checkpoints and their keys |
| `tenant_admin` | the `/tenant/` routes: a tenant's settings, its usage, its keys and its memberships, for the tenant's administrator; the role `tenant-admin` gives it; see [administer a tenant with a key](@/docs/tenant-administration.md) |

An **[operator key](@/docs/glossary.md#operator-key)** belongs to no tenant, and holds one of three scopes:

| Scope | Allows |
|---|---|
| `admin` | the `/admin/` routes: tenants, their keys and the admin audit log |
| `metrics` | [`GET /metrics`](@/docs/http-api.md#metrics), for your monitoring |
| `inventory` | `GET /admin/inventory`, to [read several servers as a fleet](@/docs/fleet.md) |

An operator key never reaches the vCons of a tenant, and a tenant key never holds one of these
three scopes.

Any valid key may ask `GET /key`, which answers with the key's own id,
tenant and scopes, `GET /health` and `GET /openapi.json`.

Give each program and each person a key of its own, with only the scopes it needs, and a label
that says who holds it. A request whose key lacks the scope answers
[`forbidden`](@/problems/forbidden.md), and is recorded.

## Making and revoking keys

- **Operator keys** are made on the server's host only, with
  `vcon-server key create --operator`, and never over HTTP. So a leaked operator key cannot make
  another one. Add `--scope metrics` or `--scope inventory` for those two.
- **Tenant keys** are made on the host with `vcon-server key create --tenant`, over HTTP by the
  operator with `POST /admin/tenants/{id}/keys`, or by the tenant's own administrator with
  `POST /tenant/keys`.
- **Expiry:** a new key expires 90 days after it is made, unless its maker
  names 1 to 365 days or no expiry; `keys.no_expiry = false` refuses a key
  with no expiry. A key past its expiry is refused with
  [`key-expired`](@/problems/key-expired.md).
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
a [legal hold](@/docs/glossary.md#legal-hold): then it is refused with
[`under-hold`](@/problems/under-hold.md). Over HTTP nothing
passes a legal hold; only `vcon-server tenant remove --force --override-holds`,
run with the server stopped, can.

While a tenant is being removed, its keys get [`unavailable`](@/problems/unavailable.md)
(503); once it is gone they get [`unauthorized`](@/problems/unauthorized.md) (401).

## Where a tenant's data is kept

Each tenant has its own **tenant key**. It is wrapped by the server's
[master key](@/docs/glossary.md#master-key), and it wraps the key of each stored version. So a file of one tenant cannot be
opened with the key of another. [Security](@/docs/security.md) describes the encryption.

| Setup | The tenant's [catalog](@/docs/glossary.md#catalog) | Its sealed vCons |
|---|---|---|
| as installed | `data_dir/tenants/<tenant id>/catalog.sqlite` | files beside it |
| [S3 storage](@/docs/s3-storage.md) | the same | `tenants/<tenant id>/objects/` in the bucket |
| [catalogs in PostgreSQL](@/docs/postgres-catalog.md) | rows of the database | files or the bucket |

## Next

- [Use keys and scopes](@/docs/keys-and-scopes.md)
- [Add a second tenant](@/docs/second-tenant.md)
- [Revoke and rotate keys](@/docs/rotate-keys.md)
