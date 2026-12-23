+++
title = "Glossary"
description = "The words these pages use with a meaning of their own: tenant, the two kinds of key, scope, role, operator, version, warning, hold and more, each with the page that says the rest."
weight = 73

[extra]
group = "reference"
+++

Some words on these pages mean one thing here, or two things on different
pages. Each entry says what the word means and links the page that says the
rest.

## Tenants and keys

- **Tenant.** One customer, department or application whose vCons are kept
  apart from everyone else's: its own encryption key, directory, retention
  period and audit log. A uuid is unique within its tenant only. See
  [tenants and keys](@/docs/tenants-and-keys.md#tenants).
- **API key**, or **key**. The bearer token a request carries,
  `vcs_<key id>_<secret>`. The server keeps only its SHA-256, so the token
  is shown once, when the key is made. There are two kinds, tenant keys
  and operator keys. See
  [tenants and keys](@/docs/tenants-and-keys.md#keys-and-scopes).
- **Tenant key.** Two things, and the page says which:
  - an API key that belongs to one tenant and holds any of the scopes
    `write`, `read`, `delete`, `legal`, `audit` and `tenant_admin`. This is
    the meaning on the how-to pages, in "a tenant's key", and in
    [use keys and scopes](@/docs/keys-and-scopes.md);
  - the tenant's encryption key: 256 bits, wrapped by the master key, which
    wraps the data key of each of the tenant's versions. This is the
    meaning in [security](@/docs/security.md#keys) and
    [revoke and rotate keys](@/docs/rotate-keys.md).
- **Operator key.** An API key that belongs to no tenant and holds `admin`
  (tenants, their keys, the admin audit log), `metrics` (`GET /metrics`
  only) or `inventory` (`GET /admin/inventory` only). It never reaches a tenant's vCons, and it is made only on the
  server's host. See
  [tenants and keys](@/docs/tenants-and-keys.md#keys-and-scopes).
- **Operator.** The person who runs the server and holds its operator keys
  and its master key, as opposed to a tenant's administrator.
- **Operator listener.** A second address, set with `[operator] listen`,
  that serves operator keys only, while `listen` serves tenant keys only.
  See [the operator listener](@/docs/operator-listener.md).
- **Scope.** What a key may do: each route needs one scope, and a key
  holds one or more. A request whose key lacks it is refused with
  [`forbidden`](@/problems/forbidden.md). See
  [tenants and keys](@/docs/tenants-and-keys.md#keys-and-scopes).
- **Key expiry.** A new key expires 90 days after it is made, unless its
  maker names 1 to 365 days or no expiry. An expired key is refused with
  [`key-expired`](@/problems/key-expired.md). See
  [operations](@/docs/operations.md#key-expiry).
- **Role**, **membership**, **role cap.** A membership puts a user in a
  tenant with roles, and each role gives one scope; a role cap limits the
  roles a tenant's memberships may be given. They are a preview: no
  request is allowed by a membership until a release adds a sign-in
  method. See [roles and scopes](@/docs/roles-and-scopes.md) and
  [users and memberships](@/docs/users-and-memberships.md).
- **Master key.** A 32-byte file that the server reads at start and never
  stores. It wraps each tenant's encryption key, so whoever holds it and
  the data directory can read every vCon. See
  [security](@/docs/security.md#keys) and
  [revoke and rotate keys](@/docs/rotate-keys.md).
- **Root key.** The key at the top of the key hierarchy: the master key, or,
  since 0.6.2, a random key that the transit engine of OpenBao or HashiCorp
  Vault wraps and `registry.key` in the data directory holds. See
  [keep the root key in OpenBao or Vault](@/docs/openbao-transit.md).
- **Data key.** The key that seals one stored version's body, wrapped by
  the tenant's encryption key. See [security](@/docs/security.md#keys).

## vCons and their versions

- **vCon.** A JSON document that records a conversation: its parties,
  dialog, analysis and attachments, in the form of the IETF vCon core
  draft. See [storing vCons](@/docs/storing-vcons.md).
- **Version**, in three senses:
  - a **stored version**: one body the server keeps for a uuid, named by a
    32-hex-digit id and sent as the strong `ETag`. Replacing a vCon makes a
    new version and hides the old one. See
    [storing vCons](@/docs/storing-vcons.md#versions);
  - the vCon's **`vcon` member**, `"0.5.0"` or `"0.4.0"`: which draft of
    the vCon core (-05 or -04) the document follows. See
    [storing vCons](@/docs/storing-vcons.md#what-is-accepted);
  - a **release** of the server, such as 0.6.0. See [what is built](@/docs/status.md)
    and [upgrading](@/docs/upgrading.md).
- **uuid.** A vCon's id. Draft -05 asks for a version 8 uuid; another
  version gets a warning, not a refusal. See
  [producers](@/docs/producers.md#make-a-version-8-uuid).
- **Warning.** Something the draft asks with SHOULD that the vCon does
  not do. A store or replace still succeeds, and its answer carries the
  warnings in a JSON body. See
  [storing vCons](@/docs/storing-vcons.md#warnings).
- **Problem type.** The `type` of a refusal's `application/problem+json`
  body. Each has a page that says why it happens and what to do: see
  [problem types](@/problems/_index.md).

## Keeping and erasing

- **Retention period.** How long a hidden version (deleted or replaced) is
  kept before it is **purged**, erased for good, counted from when it was
  stored. A live version is never purged. See
  [retention and holds](@/docs/retention-and-holds.md#the-rule).
- **Legal hold.** A mark on a uuid, set with the `legal` scope, that keeps
  every version of it from being purged until the hold is lifted. See
  [retention and holds](@/docs/retention-and-holds.md#legal-holds).
- **Erasure of a party.** Rewriting a vCon's current version with one
  party's parts replaced by a placeholder, and destroying the data keys of
  its older versions, while the vCon stays. See
  [erase one party's data](@/docs/erase-party.md) and
  [per-party erasure](@/docs/per-party-erasure.md).
- **Audit log.** Each tenant's log, in its catalog, records every request
  made with the tenant's keys, refused ones included, the host commands
  that act on the tenant (such as `key create`), and what the server does
  on its own: purges, expiries and a restore's erasures. The admin log, in
  `server.sqlite`, records administration:
  tenants and keys made, changed and removed. See
  [audit logs](@/docs/audit-logs.md).

## The server's files

- **Data directory.** `data_dir`: the server's catalog (`server.sqlite`),
  each tenant's directory and the `lock` file that keeps a second server
  out. See [operations](@/docs/operations.md#the-data-directory).
- **Catalog.** The SQLite database (or, as a preview, the PostgreSQL
  database) that holds a tenant's versions, their wrapped data keys and its
  audit log; `server.sqlite` holds the tenants, the API keys and the
  wrapped tenant keys. See
  [on-disk format](@/docs/on-disk-format.md) and
  [keep the catalogs in PostgreSQL](@/docs/postgres-catalog.md).
