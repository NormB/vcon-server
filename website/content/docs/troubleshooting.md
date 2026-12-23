+++
title = "Troubleshooting"
description = "Where to look when something fails: the server that does not start, the request that is refused, the problem type in the answer, the log, and each page's own list of what goes wrong and what to do."
weight = 74

[extra]
group = "reference"
+++

Each page that has you run commands ends with what to do when a step
fails. This page gathers them, and says where to look first.

## Where to look first

- **The server does not start.** It says why on standard error and exits.
  Under systemd, read it with `journalctl -u vcon-server`.
  [Getting started](@/docs/getting-started.md#when-it-does-not-start)
  lists the usual causes: the configuration, a master key that is not the
  data directory's, memory that cannot be locked, a second server on the
  same data directory, and a key rotation stopped part way.
- **A request is refused.** The answer is an `application/problem+json`
  body. Its `type` names a [problem type](@/problems/_index.md), whose page
  says why it happens and what to do. The usual ones, such as a missing or
  expired key, a missing scope, or a wrong name, port or certificate, are in
  [getting started](@/docs/getting-started.md#when-a-request-fails).
- **A store succeeds with warnings.** The vCon was kept; the body lists
  what the draft asks for that it does not do. See
  [storing vCons](@/docs/storing-vcons.md#warnings).
- **The server's own log.** It writes structured lines on standard error:
  one per request with its status, and a line for each background job.
  See [operations](@/docs/operations.md#logs).
- **The data itself.** `vcon-server check`, run with the server stopped,
  opens every stored version and reports each problem. See
  [operations](@/docs/operations.md#checking-the-data).
- **A key about to expire.** Since 0.6.1 the server warns before it: 14
  days before in 0.6.1; since 0.6.2 `keys.expiry_warning_days` days before,
  31 by default. See [operations](@/docs/operations.md#key-expiry). With 0.6.0, list the
  keys (`vcon-server key list`) and read each one's `expires_at`.

## Directory full

`directory-full` in an answer (507), or in the server's log since 0.6.3
`the tenant's objects directory takes no more files, though the disk has
room`: the file system refuses another name in one tenant's
`tenants/<tenant id>/objects/` or a directory in it, while `df` shows free
space. On ext4 the kernel says so too: `journalctl -k` shows
`Directory (ino: …) index full`.
Nothing of a refused store is kept, and what is stored is still read. Up to
0.6.2 the answer is 500 `internal`, with no line that names the cause.

1. Check that it is the directory and not the disk: `df -h` and `df -i` of
   the data directory both show room.
2. Up to 0.6.4 all of a tenant's files are in one directory. From 0.6.5 new
   ones are spread over 256 directories, so
   [upgrade](@/docs/upgrading.md) to store again. In an ext4 directory
   that had reached its limit, made with 1 KiB blocks for a test, all 256
   could still be made.
3. If the server is at 0.6.5 or later already: with it stopped, move the
   objects to
   [an S3 bucket](@/docs/s3-storage.md#move-objects-stored-in-the-data-directory);
   or copy the data directory to an ext4 file system made with
   `mke2fs -t ext4 -O large_dir`, and serve it from there.

[The directory limit of ext4](@/docs/scale.md#the-directory-limit-of-ext4)
says when to expect it.

## Each page's own list

Start here:

- [Install](@/docs/install.md)
- [Getting started: when it does not start](@/docs/getting-started.md#when-it-does-not-start)
  and [when a request fails](@/docs/getting-started.md#when-a-request-fails)
- [Store your first vCon](@/docs/first-vcon.md#when-a-step-fails)

Keys, tenants and TLS:

- [Use keys and scopes](@/docs/keys-and-scopes.md#when-a-step-fails)
- [Add a second tenant](@/docs/second-tenant.md#when-a-step-fails)
- [Revoke and rotate keys](@/docs/rotate-keys.md#when-a-step-fails)
- [Administer a tenant with a key](@/docs/tenant-administration.md#when-a-step-fails)
- [Tenant limits](@/docs/tenant-limits.md#when-a-step-fails)
- [Bound the open tenants](@/docs/bound-open-tenants.md#when-a-step-fails)
- [Keep the root key in OpenBao or Vault](@/docs/openbao-transit.md#when-a-step-fails)
- [Operator listener](@/docs/operator-listener.md#when-a-step-fails)
- [Post-quantum TLS](@/docs/post-quantum-tls.md#when-a-step-fails)
- [CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md#when-it-does-not-work)
- [Get a Let's Encrypt certificate](@/docs/lets-encrypt.md#when-it-does-not-work)

Data, backups and upgrades:

- [Back up and restore](@/docs/backup-and-restore.md#when-a-step-fails)
- [Upgrade](@/docs/upgrading.md#when-a-step-fails)
- [Uninstall vcon-server](@/docs/uninstall.md#when-a-step-fails)
- [Erase one party's data from a stored vCon](@/docs/erase-party.md#when-a-step-fails)
- [Search vCon text](@/docs/search-text.md#when-a-step-fails)
- [Read the audit logs](@/docs/read-audit-logs.md#when-a-step-fails)
- [Durability: when a sync fails](@/docs/durability.md#when-a-sync-fails)

Storage:

- [Keep vCons in an S3 bucket](@/docs/s3-storage.md#when-it-does-not-start)
- [Keep vCons as Parquet files in a bucket](@/docs/parquet-storage.md#when-it-does-not-start),
  and [when a pack run or a purge fails](@/docs/parquet-storage.md#when-a-pack-run-or-a-purge-fails)
- [Export to Parquet](@/docs/export-parquet.md#troubleshooting)
- [Keep the catalogs in PostgreSQL](@/docs/postgres-catalog.md#when-it-does-not-start)

Running it:

- [Run it in a container](@/docs/container.md#when-a-step-fails)
- [Connect an AI agent over MCP](@/docs/connect-mcp.md#when-a-step-fails)
- [Console](@/docs/console.md#when-something-does-not-work)
- [Terminal UI](@/docs/tui.md#when-it-does-not-work)
- [Store sipnab's calls](@/docs/sipnab.md#when-a-step-fails), and
  [when the server refuses the key](@/docs/sipnab.md#when-the-server-refuses-the-key)
- [Scale numbers: when a run fails](@/docs/scale.md#when-a-run-fails)
- [Stability: when the check fails](@/docs/stability.md#when-the-check-fails)

Preview features, which no request uses yet:

- [Add users and memberships](@/docs/users-and-memberships.md#when-a-step-fails)
- [Roles, scopes and a tenant's role cap](@/docs/roles-and-scopes.md#when-a-step-fails)
- [Set a listener's public origin for sessions](@/docs/session-origin.md#when-a-step-fails)

The words these pages use are in the [glossary](@/docs/glossary.md).
