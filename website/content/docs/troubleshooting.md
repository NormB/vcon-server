+++
title = "Troubleshooting"
description = "Start here when something fails: what to look at first, the three most common faults with the commands that find them, and each page's own list."
weight = 77

[extra]
group = "reference"
+++

Something does not work. Start with what you have in front of you:

| What you see | Where to look |
|---|---|
| The answer has a `type` that ends in a name such as `forbidden` | [the page of that problem](@/problems/_index.md): why it happens and what to do |
| `curl` says that it cannot connect, or does not trust the certificate | [the server is not reached](#the-server-is-not-reached) |
| `401` or `403` | [the key is refused](#the-key-is-refused) |
| The server does not start, or stops at once | [the server does not start](#the-server-does-not-start) |
| `201`, but with `warnings` | The vCon is stored. The body lists what to improve in the next one: [warnings](@/docs/storing-vcons.md#warnings) |
| `503` or `429` with `Retry-After` | The server is busy, or a limit is reached. Wait that many seconds and send it again |
| A step of a guide prints something else | [the list of that page](#each-page-s-own-list) |

## The server does not start

The server says why, and exits. Read its last lines:

```sh
systemctl status vcon-server --no-pager
sudo journalctl -u vcon-server -n 20 --no-pager
```

[When it does not start](@/docs/getting-started.md#when-it-does-not-start) has the usual causes: a
mistake in the configuration, a [master key](@/docs/glossary.md#master-key) that is not the one of this data, memory that cannot
be locked, or a second server on the same data.

## The server is not reached

Send a request without a key:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health
```

```text
{"status":401,"title":"A valid bearer key is needed","type":"https://vcon-server.com/problems/unauthorized"}
```

This answer is good: the server is there, and the certificate is right. Only the key is missing.

| `curl` says | Do |
|---|---|
| `Could not resolve host` | The name is not known here. Use the name in the certificate, and enter it in DNS or in `/etc/hosts` |
| `Failed to connect` | The server is not running, or a firewall is in between |
| `SSL certificate problem` | Name the certificate with `--cacert`, as above |
| `no alternative certificate subject name matches` | The address in the URL is not a name in the certificate |

## The key is refused

Ask the key what it holds:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem \
  https://vcon.example.com:8443/key -H "Authorization: Bearer $KEY"
```

```text
{"id":"…","scopes":["read"],"tenant":"…"}
```

| The answer | Do |
|---|---|
| `401` [`unauthorized`](@/problems/unauthorized.md) | The key is mistyped or revoked, or the variable is empty. Check it with `echo "${#KEY}"`: a key has 64 characters |
| `401` [`key-expired`](@/problems/key-expired.md) | Make a new key: [rotate keys](@/docs/rotate-keys.md) |
| the scopes, without the one you need | Make a key [with that scope](@/docs/keys-and-scopes.md). A request without it answers `403` [`forbidden`](@/problems/forbidden.md) |
| the scopes, all right | The key is good. Read the `type` of the answer that was refused |

A key ends 90 days after it is made, unless you chose otherwise. The server warns 31 days before
in its log ([key expiry](@/docs/operations.md#key-expiry)).

## Where to look next

- **The server's log** has a line for each request with its status, and one for each background
  job. See [logs](@/docs/operations.md#logs).
- **The data itself:** `vcon-server check` opens every stored version and reports each problem. It
  runs with the server stopped. See [checking the data](@/docs/operations.md#checking-the-data).

## Directory full

[`directory-full`](@/problems/directory-full.md) (507) means that one directory of the data takes
no more files, though `df -h` and `df -i` show room. On ext4, `journalctl -k` says so too:
`Directory (ino: …) index full`. Nothing of the refused vCon is kept, and all that is stored can
be read.

Stop the server, and do one of these:

- Move the files to [an S3 bucket](@/docs/s3-storage.md#move-objects-stored-in-the-data-directory).
- Copy the data directory to an ext4 file system made with `mke2fs -t ext4 -O large_dir`.

[The directory limit of ext4](@/docs/scale.md#the-directory-limit-of-ext4) says when to expect
this.

## Each page's own list

Each page with commands ends with what to do when a step fails. Start here:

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

The [glossary](@/docs/glossary.md) explains the words. If nothing here helps, open an
[issue](https://github.com/NormB/vcon-server/issues), with the command, the answer and the lines of
the log. Take keys and personal data out first.
