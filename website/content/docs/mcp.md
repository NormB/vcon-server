+++
title = "MCP"
description = "The tools an AI agent gets from vcon-server over MCP: what each does and which scope it needs, how to connect, and every argument with an example."
weight = 65

[extra]
group = "reference"
recording_law = true
+++

vcon-server speaks the Model Context Protocol (MCP), so an AI agent can read, list and store
[vCons](@/docs/glossary.md#vcon) without a program of yours in between. Each tool does the work of one
[HTTP API](@/docs/http-api.md) route. It needs the same [scope](@/docs/glossary.md#scope), stays in the same
[tenant](@/docs/glossary.md#tenant), and leaves the same record in the [audit log](@/docs/audit-logs.md).

To connect an agent step by step, follow [the guide](@/docs/connect-mcp.md). This page is for
looking things up.

| The agent wants to … | Tools | Scope | On at the start |
|---|---|---|---|
| find and read vCons | [`vcon_list`](#vcon-list), [`vcon_get`](#vcon-get), [`vcon_search`](#vcon-search) | `read` | yes; `vcon_search` when [search](@/docs/search-text.md) is on |
| store or replace a vCon | [`vcon_store`](#vcon-store), [`vcon_replace`](#vcon-replace) | `write` | no |
| delete a vCon | [`vcon_delete`](#vcon-delete) | `delete` | no |
| read old versions and deleted vCons | [`legal_versions`](#legal-versions), [`legal_get`](#legal-get) | `legal` | yes |
| hold, release or restore a vCon | [`legal_hold`](#legal-hold), [`legal_release`](#legal-release), [`legal_restore`](#legal-restore) | `legal` | no |
| read the tenant's audit log | [`audit_read`](#audit-read) | `audit` | yes |
| see tenants, keys and the admin log | [`admin_tenant_list`](#admin-tenant-list), [`admin_key_list`](#admin-key-list), [`admin_audit_read`](#admin-audit-read) | `admin` | yes |
| change tenants and keys | [`admin_tenant_create`](#admin-tenant-create), [`admin_tenant_retention`](#admin-tenant-retention), [`admin_tenant_remove`](#admin-tenant-remove), [`admin_key_create`](#admin-key-create), [`admin_key_revoke`](#admin-key-revoke) | `admin` | no |

A tool that is not on must be named in the configuration first: see
[tools that write](#tools-that-write).

## Connect over HTTPS

The server answers MCP at `POST /mcp` on its TLS listener, the same address as
the HTTP API. Send the API key as `Authorization: Bearer <token>`, as on every
route. Each request carries one JSON-RPC message and gets one JSON answer;
there is no session. The server takes protocol versions 2024-11-05 to
2025-11-25 through `initialize`, and 2026-07-28 through `server/discover`. It
names itself `vcon-server` with its version, and its `instructions` say which
tools that write it serves.

- No key, or a malformed, unknown or revoked one: 401 with
  `WWW-Authenticate: Bearer`.
- A request with an `Origin` header, as a web page sends: 403.
- `GET /mcp` and `DELETE /mcp`: 405. There is no event stream and no session
  to end.
- A body over `limits.body`: 413 [too-large](@/problems/too-large.md). Since
  0.7.4 the same for one of so many small values that they would take more than
  64 MiB of memory, or more than the tenant may hold
  ([the bodies held at once](@/docs/configuration.md#the-bodies-held-at-once)).

Every `POST` to `/mcp` is counted in the key's audit log under the action
`mcp`, with its status, or, past the key's request rate, under
`rate_limited`; a `GET` or `DELETE` is answered `405` before a key is read,
and not counted; an [operator key](@/docs/glossary.md#operator-key)'s requests are counted in the admin
log. See [audit logs](@/docs/audit-logs.md).

## Connect over stdio

An agent that starts its MCP servers as commands runs
`vcon-server mcp --client <client file>`. The command reads MCP messages on
standard input, sends each to a running server's `/mcp` with the one key its
client file names, and writes the answers to standard output. It opens no data
directory and no master key, so it can run on another machine. The
[command line](@/docs/command-line.md#mcp-for-an-ai-agent) page describes the
client file and the exit codes.

## Client configuration

The configuration blocks an agent's client reads, for a client that starts
`vcon-server mcp` and for one that connects over HTTPS itself, are a step of
the guide: see
[point the agent at it](@/docs/connect-mcp.md#point-the-agent-at-it).

## Tools that write

A server serves the tools that only read. Each of the 11 others must be named
in the [configuration](@/docs/configuration.md) (since 0.7.0):

```toml
[mcp]
write_tools = ["vcon_store", "legal_hold"]
```

A key's scopes say what its holder may do. An agent also reads text that other
people wrote, and such text can ask it to delete a vCon or to release a [legal
hold](@/docs/glossary.md#legal-hold). So name only the tools an agent needs, and give it a key with only the
scopes they need. `admin_key_create` puts a new key's token into the model's
context, and `admin_key_revoke` lets the model choose the key.

A tool that is not named is not listed, and a call to it is refused as
[unknown-tool](@/problems/unknown-tool.md). The `instructions` that an agent
gets when it connects say which tools that write are served, and that the
operator can name others. The HTTP API does not change.

## Tool calls

Each `tools/call` passes one gate before the tool runs. The gate checks, in
this order:

| Check | Refusal | Status | JSON-RPC code |
|---|---|---|---|
| More than `mcp.calls_per_second` calls by one key in one second (default 100) | [rate-limited](@/problems/rate-limited.md) | 429 | -32000 |
| More than `mcp.concurrent` calls running on the server (default 100) | [at-capacity](@/problems/at-capacity.md) | 503 | -32000 |
| A tool the server does not have, or one that writes and that `mcp.write_tools` does not name | [unknown-tool](@/problems/unknown-tool.md) | 404 | -32602 |
| A tool the key's scopes do not allow | [forbidden](@/problems/forbidden.md) | 403 | -32001 |
| An argument of the wrong type, or one the tool does not take (`vcon_search` answers a tool result with `isError` and [bad-query](@/problems/bad-query.md), 400) | [invalid-arguments](@/problems/invalid-arguments.md) | 422 | -32602 |

- **A refusal** is a JSON-RPC error whose `data` is the
  [problem document](@/problems/_index.md) the HTTP API answers with, its
  status included. A rate-limited one also gives `retry_after_ms`, the wait
  until the key's one-second window ends. A call past either limit is refused
  at once, never queued. A `forbidden` one says in `detail` which scope the
  tool needs.
- **Arguments.** An `invalid-arguments` refusal says in `detail` which argument is
  missing or has the wrong form, and which ones the tool takes. It never repeats
  what was sent, also not the name of an argument that the tool does not know.
- **Records.** Every refusal is written to the key's audit log under the
  tool's action, or under `mcp` for a tool the server does not have:
  rate-limited and at-capacity are counted, the others recorded one row each.
  A refusal that cannot be written answers
  [audit-failed](@/problems/audit-failed.md) instead.
- **Scopes.** `tools/list` shows a key only the tools it may call. A tool's
  scope follows from its name and its hints: a `vcon_` tool needs read when
  it is read-only, delete when it is destructive, and write otherwise; a
  `legal_` tool needs legal; an `audit_` tool needs audit; an `admin_` tool
  needs admin. `vcon_replace` is the exception: its hint says destructive,
  since a new version takes the place of the last, and it needs write.

The limits are set in the [configuration](@/docs/configuration.md).

## What every tool shares

- **Its tenant and scope.** A tenant key's tools act only in its own tenant,
  and a uuid another tenant holds answers as one nobody holds. Each tool needs
  one scope, below; `tools/list` shows a key only the tools it may call.
- **Results.** What the tool's own work answers, such as not-found or
  precondition-failed, is a result with `isError: true` whose
  `structuredContent` is the problem document, with the type and status the
  HTTP API uses. Every tool call is recorded in the audit log under the
  action of the HTTP route whose work it does.
- **Pages.** A result holds at most `max_bytes` bytes of JSON, or
  `mcp.response_bytes` (1 MiB) when that is smaller or not given, but always
  at least one row, or one character of a text. An answer holds the result
  twice, as text and as `structuredContent`, so it can be a little over twice
  that long. A longer
  result says `truncated: true` and gives `next_cursor`; call again with
  `cursor` set to it for the rest (`audit_read` and `admin_audit_read` take
  it as a number, in `after`). A list is cut between rows; a vCon's text
  is cut between characters, and each page says which version it is.
- **Fenced text.** Text written by a vCon's producer or by an administrator
  (a vCon, a tenant's name, a key's label, the `kid` and `alg` of a signature
  in an audit record) is returned between
  `⟦untrusted-vcon-data⟧` and `⟦/untrusted-vcon-data⟧`, and every
  such result says so in `provenance`. Inside the markers, the two marker
  brackets, bidirectional controls, U+2028, U+2029 and U+007F to U+009F are
  written as JSON escapes such as `\u202e`, which leaves every JSON value of a vCon as it
  was stored. The exact stored bytes are read over HTTP.
- **Compatibility.** Each tool's name, arguments, hints and scope are part
  of the contract: [Stability](@/docs/stability.md#the-mcp-tools) says which
  of their changes break a client.

## Tools

| Tool | Scope | Hints |
|---|---|---|
| [`vcon_store`](#vcon-store) | write | idempotent, open-world |
| [`vcon_get`](#vcon-get) | read | read-only, idempotent |
| [`vcon_list`](#vcon-list) | read | read-only, idempotent |
| [`vcon_search`](#vcon-search) | read | read-only, idempotent |
| [`vcon_replace`](#vcon-replace) | write | destructive, open-world |
| [`vcon_delete`](#vcon-delete) | delete | destructive, idempotent |
| [`legal_versions`](#legal-versions) | legal | read-only, idempotent |
| [`legal_get`](#legal-get) | legal | read-only, idempotent |
| [`legal_hold`](#legal-hold) | legal | idempotent |
| [`legal_release`](#legal-release) | legal | destructive, idempotent |
| [`legal_restore`](#legal-restore) | legal | none |
| [`audit_read`](#audit-read) | audit | read-only |
| [`admin_tenant_create`](#admin-tenant-create) | admin | none |
| [`admin_tenant_list`](#admin-tenant-list) | admin | read-only, idempotent |
| [`admin_tenant_retention`](#admin-tenant-retention) | admin | destructive, idempotent |
| [`admin_key_create`](#admin-key-create) | admin | none |
| [`admin_key_list`](#admin-key-list) | admin | read-only, idempotent |
| [`admin_key_revoke`](#admin-key-revoke) | admin | destructive, idempotent |
| [`admin_audit_read`](#admin-audit-read) | admin | read-only |
| [`admin_tenant_remove`](#admin-tenant-remove) | admin | destructive |

A tool with the hint open-world may reach another service: with
[`url_fetch`](@/docs/configuration.md#files-at-a-url) on, the server fetches
the files that a stored vCon names.

## vCon tools

### `vcon_store`

Stores a new vCon, given as its JSON text, in the key's tenant, and returns its uuid, version id and created: true; the same bytes already current give created: false and the current version. warnings, present only when there are any, lists what the vCon's draft asks with SHOULD that it does not do, and the relaxed rules it breaks. signature, present only for a signed vCon, names its algorithm (alg) and, when the server checks signatures, what the check found (check: verified or unverified).

Scope: write. Hints: idempotent, open-world.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `vcon` | string | yes | The vCon's JSON text, stored byte for byte as given. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "vcon": "{\"created_at\":\"2026-10-25T09:30:00Z\",\"parties\":[{\"name\":\"Example Caller\",\"tel\":\"+1-555-0100\"}],\"subject\":\"Order 4417 follow-up\",\"uuid\":\"01a07da8-c2bb-83e5-b9a2-279e0d16bc46\",\"vcon\":\"0.5.0\"}"
  },
  "name": "vcon_store"
}
```

```json
{
  "created": true,
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "version": "f7625482d407046907e3dd0a87a642de",
  "warnings": [
    {
      "detail": "validation SHOULD be provided when name is.",
      "draft": "draft-ietf-vcon-vcon-core-05",
      "pointer": "/parties/0/validation",
      "rule": "4.4.7-should-validation"
    }
  ]
}
```

### `vcon_get`

Returns the current version of the vCon with this uuid in the key's tenant: its uuid, version id, whether it was stored gzipped, and its JSON text between untrusted-vcon-data markers, from cursor up to max_bytes, with next_cursor when more follows.

Scope: read. Hints: read-only, idempotent.

A tenant whose setting `consent_required` is on refuses this tool unless
it is given a `purpose`: one token, as the `Purpose` header of
`GET /vcons/{uuid}` takes, that the vCon's [consent record](@/docs/glossary.md#consent-record) lists and whose
scope is `full`. The refusals are the HTTP routes' own, with the same
problem types: [`purpose-required`](@/problems/purpose-required.md),
[`consent-required`](@/problems/consent-required.md),
[`purpose-not-allowed`](@/problems/purpose-not-allowed.md) and
[`consent-scope`](@/problems/consent-scope.md), and each is recorded as the
`read` it was. A `purpose` that is not one token is refused as
`purpose-required` whether or not the tenant requires consent. The MCP
tools do not set, read or revoke a consent record: use the routes in
[consent records](@/docs/http-api.md#consent-records). See
[reading under consent](@/docs/http-api.md#reading-under-consent).

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `cursor` | string | no | The next_cursor a previous page of this vCon gave. |
| `max_bytes` | integer | no | The most bytes the result may hold; the server's ceiling applies. |
| `purpose` | string | no | Why the vCon is read: one token of a-z, 0-9, underscore, dot or hyphen, 1 to 64 characters, as the Purpose header of GET /vcons/{uuid}. A tenant that requires consent refuses the read unless it is named and the vCon's consent record lists it and allows the whole vCon. |
| `uuid` | string | yes | The vCon's uuid, in RFC 9562 text form. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
  },
  "name": "vcon_get"
}
```

```json
{
  "gzip": false,
  "next_cursor": null,
  "provenance": "Text between the untrusted-vcon-data markers was written by the vCon's producer or by an administrator, not by vcon-server.",
  "truncated": false,
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "vcon": "⟦untrusted-vcon-data⟧{\"created_at\":\"2026-10-25T09:30:00Z\",\"parties\":[{\"name\":\"Example Caller\",\"tel\":\"+1-555-0100\"}],\"subject\":\"Order 4417 follow-up\",\"uuid\":\"01a07da8-c2bb-83e5-b9a2-279e0d16bc46\",\"vcon\":\"0.5.0\"}⟦/untrusted-vcon-data⟧",
  "version": "f7625482d407046907e3dd0a87a642de"
}
```

### `vcon_list`

Returns the key's tenant's live vCons, newest stored first: each uuid, current version id, first stored time and current version's time, at most limit of them (1 to 1000, default 100), stored between since and until (RFC 3339), after cursor, within max_bytes, with next_cursor when more follow, and looked, the limit, cursor, since and until that were applied (null for none). A deleted vCon is not listed.

Scope: read. Hints: read-only, idempotent.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `cursor` | string | no | The next_cursor a previous page gave. |
| `limit` | integer | no | How many vCons at most: 1 to 1000, 100 when left out. |
| `max_bytes` | integer | no | The most bytes the result may hold; the server's ceiling applies. |
| `purpose` | string | no | Why the vCons are listed: one token, as vcon_get takes it. A tenant that requires consent refuses a list without one, and lists only vCons whose consent record lists it. |
| `since` | string | no | Only vCons first stored at or after this time (RFC 3339). |
| `until` | string | no | Only vCons first stored before this time (RFC 3339). |

A call and its result, from a test server:

```json
{
  "arguments": {
    "limit": 10
  },
  "name": "vcon_list"
}
```

```json
{
  "looked": {
    "cursor": null,
    "limit": 10,
    "since": null,
    "until": null
  },
  "next_cursor": null,
  "truncated": false,
  "vcons": [
    {
      "stored_at": "2026-10-25T12:00:00Z",
      "updated_at": "2026-10-25T12:00:00Z",
      "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
      "version": "f7625482d407046907e3dd0a87a642de"
    }
  ]
}
```

### `vcon_search`

Searches the key's tenant's live vCons first stored between since (included) and until (not included, now when left out, RFC 3339) for text in their parties, subject, dialog and analysis, and returns each hit's uuid, version, times and the count of fields matched by part, never the text, with next when the scan stopped before the window's end. Each search and each hit is recorded.

Scope: read. Hints: read-only, idempotent.

Listed only while search is on (`search.enabled`); see [search vCon text](@/docs/search-text.md) for the bounds and what is matched. The tool and `POST /vcons/search` share one rate and one count of running searches.

The result is held to `mcp.response_bytes`, not cut into pages: `hits` is lowered to the hits that fit at their longest (278 bytes each, after 302 bytes for the rest of the answer), and a scan whose `unreadable` uuids would pass the budget stops with `stopped: "bytes"` and `next`. With search on, the server refuses to start with `mcp.response_bytes` under 580 bytes, one answer with one hit. `POST /vcons/search` is held by the `[search]` bounds only.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `case` | string | no | insensitive (the default) or sensitive. |
| `cursor` | string | no | The next an earlier answer gave, to go on in the same window. |
| `hits` | integer | no | Hits to answer in this call, at most the server's search.max_hits. |
| `match` | string | no | substring (the default) or regex, matched in linear time. |
| `parts` | array | no | Any of parties, subject, dialog, analysis; all four when left out. |
| `purpose` | string | no | Why the vCons are searched: one token, as vcon_get takes it. A tenant that requires consent refuses a search without one, and searches only vCons whose consent record lists it and allows the whole vCon. |
| `scan` | integer | no | vCons to scan in this call, at most the server's search.max_scan. |
| `since` | string | yes | The window's start by first stored time, included (RFC 3339). |
| `text` | string | yes | What to find: 1 to 256 characters after trimming. |
| `until` | string | no | The window's end, not included (RFC 3339); now when left out. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "since": "2026-10-25T00:00:00Z",
    "text": "order 4417",
    "until": "2026-10-26T00:00:00Z"
  },
  "name": "vcon_search"
}
```

```json
{
  "changed": 0,
  "hits": [
    {
      "parts": {
        "subject": 1
      },
      "stored_at": "2026-10-25T12:00:00Z",
      "updated_at": "2026-10-25T12:00:00Z",
      "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
      "version": "f7625482d407046907e3dd0a87a642de"
    }
  ],
  "next": null,
  "scanned": 1,
  "skipped": {
    "encrypted": 0,
    "not_json": 0,
    "too_large": 0
  },
  "stopped": "end",
  "unreadable": [],
  "window": {
    "since": "2026-10-25T00:00:00Z",
    "until": "2026-10-26T00:00:00Z"
  }
}
```

### `vcon_replace`

Replaces the current version of the vCon with this uuid in the key's tenant, which version must name, with the JSON text given, and returns the uuid, the new version id and any warnings and signature, as vcon_store gives them. The replaced version is kept for legal reads until its retention period, counted from when it was stored, ends.

Scope: write. Hints: destructive, open-world.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `uuid` | string | yes | The vCon's uuid, in RFC 9562 text form; the new text must hold it. |
| `vcon` | string | yes | The new version's JSON text, stored byte for byte as given. |
| `version` | string | yes | The current version's id, as vcon_get or vcon_store gave it. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
    "vcon": "{\"created_at\":\"2026-10-25T09:30:00Z\",\"parties\":[{\"name\":\"Example Caller\",\"tel\":\"+1-555-0100\"}],\"subject\":\"Order 4417 follow-up, resolved\",\"uuid\":\"01a07da8-c2bb-83e5-b9a2-279e0d16bc46\",\"vcon\":\"0.5.0\"}",
    "version": "f7625482d407046907e3dd0a87a642de"
  },
  "name": "vcon_replace"
}
```

```json
{
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "version": "c97c13fd2fca224d88b48c32b5b76aae",
  "warnings": [
    {
      "detail": "validation SHOULD be provided when name is.",
      "draft": "draft-ietf-vcon-vcon-core-05",
      "pointer": "/parties/0/validation",
      "rule": "4.4.7-should-validation"
    }
  ]
}
```

### `vcon_delete`

Deletes the vCon with this uuid in the key's tenant, hiding it from vCon reads at once, and returns the uuid; a legal key can still read or restore it until its retention period ends, and a deleted uuid answers the same again.

Scope: delete. Hints: destructive, idempotent.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `uuid` | string | yes | The vCon's uuid, in RFC 9562 text form. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
  },
  "name": "vcon_delete"
}
```

```json
{
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
}
```


## Legal tools

### `legal_versions`

Returns every kept version of the vCon with this uuid in the key's tenant, oldest first: each version id, when it was stored and hidden (RFC 3339, null while current), and whether it is current; from cursor, within max_bytes, with next_cursor when more follow.

Scope: legal. Hints: read-only, idempotent.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `cursor` | string | no | The next_cursor a previous page gave. |
| `max_bytes` | integer | no | The most bytes the result may hold; the server's ceiling applies. |
| `uuid` | string | yes | The vCon's uuid, in RFC 9562 text form. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
  },
  "name": "legal_versions"
}
```

```json
{
  "next_cursor": null,
  "truncated": false,
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "versions": [
    {
      "current": false,
      "hidden_at": "2026-10-25T12:00:00Z",
      "stored_at": "2026-10-25T12:00:00Z",
      "version": "f7625482d407046907e3dd0a87a642de"
    },
    {
      "current": false,
      "hidden_at": "2026-10-25T12:00:00Z",
      "stored_at": "2026-10-25T12:00:00Z",
      "version": "c97c13fd2fca224d88b48c32b5b76aae"
    }
  ]
}
```

### `legal_get`

Returns a kept version of the vCon with this uuid in the key's tenant, deleted or not: the version named, else the current one, else the latest kept. Gives its uuid, version id, state (live or deleted), whether it was stored gzipped, and its JSON text between untrusted-vcon-data markers, from cursor up to max_bytes, with next_cursor when more follows.

Scope: legal. Hints: read-only, idempotent.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `cursor` | string | no | The next_cursor a previous page of this version gave. |
| `max_bytes` | integer | no | The most bytes the result may hold; the server's ceiling applies. |
| `uuid` | string | yes | The vCon's uuid, in RFC 9562 text form. |
| `version` | string | no | A kept version's id, from legal_versions. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
  },
  "name": "legal_get"
}
```

```json
{
  "gzip": false,
  "next_cursor": null,
  "provenance": "Text between the untrusted-vcon-data markers was written by the vCon's producer or by an administrator, not by vcon-server.",
  "state": "deleted",
  "truncated": false,
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "vcon": "⟦untrusted-vcon-data⟧{\"created_at\":\"2026-10-25T09:30:00Z\",\"parties\":[{\"name\":\"Example Caller\",\"tel\":\"+1-555-0100\"}],\"subject\":\"Order 4417 follow-up, resolved\",\"uuid\":\"01a07da8-c2bb-83e5-b9a2-279e0d16bc46\",\"vcon\":\"0.5.0\"}⟦/untrusted-vcon-data⟧",
  "version": "c97c13fd2fca224d88b48c32b5b76aae"
}
```

### `legal_hold`

Puts the vCon with this uuid in the key's tenant under a legal hold, so no version of it is purged until the hold is released, and returns the uuid and held: true.

Scope: legal. Hints: idempotent.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `uuid` | string | yes | The vCon's uuid, in RFC 9562 text form. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
  },
  "name": "legal_hold"
}
```

```json
{
  "held": true,
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
}
```

### `legal_release`

Releases the legal hold on the vCon with this uuid in the key's tenant, and returns the uuid and held: false. A version past its retention period is then erased at the next purge.

Scope: legal. Hints: destructive, idempotent.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `uuid` | string | yes | The vCon's uuid, in RFC 9562 text form. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
  },
  "name": "legal_release"
}
```

```json
{
  "held": false,
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
}
```

### `legal_restore`

Makes the deleted vCon with this uuid in the key's tenant live again, with its latest kept version current, and returns the uuid and that version id.

Scope: legal. Hints: none.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `uuid` | string | yes | The vCon's uuid, in RFC 9562 text form. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
  },
  "name": "legal_restore"
}
```

```json
{
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "version": "c97c13fd2fca224d88b48c32b5b76aae"
}
```


## Audit tool

### `audit_read`

Returns records of the key's tenant's audit log after the sequence number after (0, the default, is the start), oldest first, at most limit of them (1 to 10000, default 1000), within max_bytes: each record as audit export writes it, but for a signer's kid and alg, which stand between untrusted-vcon-data markers; truncated, whether more records follow; next_cursor, the seq of the last record returned; and the after that was read from.

Scope: audit. Hints: read-only.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `after` | integer | no | Records after this sequence number; 0 when left out. |
| `limit` | integer | no | How many records at most: 1 to 10000, 1000 when left out. |
| `max_bytes` | integer | no | The most bytes the result may hold; the server's ceiling applies. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "after": 0,
    "limit": 2
  },
  "name": "audit_read"
}
```

```json
{
  "after": 0,
  "next_cursor": "2",
  "provenance": "Text between the untrusted-vcon-data markers was written by the vCon's producer or by an administrator, not by vcon-server.",
  "records": [
    {
      "action": "key_create",
      "actor": "cli",
      "at": "2026-10-25T12:00:00Z",
      "closes": null,
      "count": 1,
      "counted": false,
      "leaf": "ace99721b76a4f9fd27155fbe037e590cef4685e67dd02c2b4d716202697b016",
      "n": 0,
      "seq": 1,
      "status": 201,
      "target": "862ff4a9c64a7378",
      "version": null
    },
    {
      "action": "create",
      "actor": "862ff4a9c64a7378",
      "at": "2026-10-25T12:00:00Z",
      "closes": null,
      "count": 1,
      "counted": false,
      "leaf": "b9c8ab34253fe727bdd0ee733e23731cdd3a58afa13db829cd3d7b6a5b9004a1",
      "n": 1,
      "seq": 2,
      "status": 201,
      "target": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
      "version": "d72dd7ab4e585d12120d7af66cc4a687"
    }
  ],
  "truncated": true
}
```


## Admin tools

### `admin_tenant_create`

Makes a tenant with this name (1 to 128 characters) and, if given, its own retention period (such as 7y, 18m or 90d; the server default when left out or null), and returns its id.

Scope: admin. Hints: none.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `name` | string | yes | The tenant's name: 1 to 128 characters, no control character, no white space at either end. |
| `retention` | string | no | Its own retention period, such as 7y, 18m or 90d; the server default when left out or null. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "name": "beta",
    "retention": "18m"
  },
  "name": "admin_tenant_create"
}
```

```json
{
  "id": "2066d6bdaa5181619164bbad61f2dd0e"
}
```

### `admin_tenant_list`

Returns every tenant, by name: its id, its name between untrusted-vcon-data markers, its own retention period (null for the server default) and its metadata level for Parquet exports; from cursor, within max_bytes, with next_cursor when more follow.

Scope: admin. Hints: read-only, idempotent.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `cursor` | string | no | The next_cursor a previous page gave. |
| `max_bytes` | integer | no | The most bytes the result may hold; the server's ceiling applies. |

A call and its result, from a test server:

```json
{
  "arguments": {},
  "name": "admin_tenant_list"
}
```

```json
{
  "next_cursor": null,
  "provenance": "Text between the untrusted-vcon-data markers was written by the vCon's producer or by an administrator, not by vcon-server.",
  "tenants": [
    {
      "id": "643b6670aea8bd662f1ab8ce2791c5d3",
      "metadata": "none",
      "name": "⟦untrusted-vcon-data⟧acme⟦/untrusted-vcon-data⟧",
      "retention": null
    },
    {
      "id": "2066d6bdaa5181619164bbad61f2dd0e",
      "metadata": "none",
      "name": "⟦untrusted-vcon-data⟧beta⟦/untrusted-vcon-data⟧",
      "retention": "18m"
    }
  ],
  "truncated": false
}
```

### `admin_tenant_retention`

Sets the tenant's own retention period, or with null returns it to the server default, and returns the tenant's id and its period. A shorter period can erase kept versions at the next purge.

Scope: admin. Hints: destructive, idempotent.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `id` | string | yes | The tenant's id. |
| `retention` | string or null | yes | The period, such as 7y, 18m or 90d, or null for the server default; it must be given. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "id": "2066d6bdaa5181619164bbad61f2dd0e",
    "retention": "90d"
  },
  "name": "admin_tenant_retention"
}
```

```json
{
  "id": "2066d6bdaa5181619164bbad61f2dd0e",
  "retention": "90d"
}
```

### `admin_key_create`

Makes a key for the tenant holding these scopes (write, read, delete, legal, audit, tenant_admin) with this label (1 to 128 characters), and returns its id, its token and its expiry. The token is returned this once; only its hash is kept. The key expires in 90 days, or in expires_in_days days (1 to 365), or never with no_expiry.

Scope: admin. Hints: none.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `expires_in_days` | integer | no | The days until the key expires, from 1 to 365; 90 when absent. |
| `label` | string | yes | Who holds the key: 1 to 128 characters, no control character, no white space at either end. |
| `no_expiry` | boolean | no | True for a key that never expires, where the configuration allows one. |
| `scopes` | array | yes | The scopes it holds: write, read, delete, legal, audit, tenant_admin. |
| `tenant` | string | yes | The tenant the key belongs to. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "label": "transcriber",
    "scopes": [
      "read"
    ],
    "tenant": "2066d6bdaa5181619164bbad61f2dd0e"
  },
  "name": "admin_key_create"
}
```

```json
{
  "expires_at": "2027-01-23T12:00:00Z",
  "id": "9c55ce1f43c2da8c",
  "token": "vcs_9c55ce1f43c2da8c_aShPX8ohqSmZ7iPf_8mmbctooWO5xQZSxSQeUc7T0IE"
}
```

### `admin_key_list`

Returns the tenant's keys, oldest first: each id, tenant, scopes, label between untrusted-vcon-data markers, and times made, revoked, of expiry and of last use (RFC 3339, null for a time the key does not have); never a token. From cursor, within max_bytes, with next_cursor when more follow.

Scope: admin. Hints: read-only, idempotent.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `cursor` | string | no | The next_cursor a previous page gave. |
| `max_bytes` | integer | no | The most bytes the result may hold; the server's ceiling applies. |
| `tenant` | string | yes | The tenant whose keys to list. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "tenant": "2066d6bdaa5181619164bbad61f2dd0e"
  },
  "name": "admin_key_list"
}
```

```json
{
  "keys": [
    {
      "created_at": "2026-10-25T12:00:00Z",
      "expires_at": "2027-01-23T12:00:00Z",
      "id": "9c55ce1f43c2da8c",
      "label": "⟦untrusted-vcon-data⟧transcriber⟦/untrusted-vcon-data⟧",
      "last_used_at": null,
      "revoked_at": null,
      "scopes": [
        "read"
      ],
      "tenant": "2066d6bdaa5181619164bbad61f2dd0e"
    }
  ],
  "next_cursor": null,
  "provenance": "Text between the untrusted-vcon-data markers was written by the vCon's producer or by an administrator, not by vcon-server.",
  "truncated": false
}
```

### `admin_key_revoke`

Revokes the key with this id, so its next request is refused, and returns the id; a key already revoked answers the same.

Scope: admin. Hints: destructive, idempotent.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `id` | string | yes | The key's id. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "id": "9c55ce1f43c2da8c"
  },
  "name": "admin_key_revoke"
}
```

```json
{
  "id": "9c55ce1f43c2da8c"
}
```

### `admin_audit_read`

Returns records of the admin log after the sequence number after (0, the default, is the start), oldest first, at most limit of them (1 to 10000, default 1000), within max_bytes: each record as audit export --admin writes it, but for a signer's kid and alg, which stand between untrusted-vcon-data markers; truncated, whether more records follow; next_cursor, the seq of the last record returned; and the after that was read from.

Scope: admin. Hints: read-only.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `after` | integer | no | Records after this sequence number; 0 when left out. |
| `limit` | integer | no | How many records at most: 1 to 10000, 1000 when left out. |
| `max_bytes` | integer | no | The most bytes the result may hold; the server's ceiling applies. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "after": 0,
    "limit": 2
  },
  "name": "admin_audit_read"
}
```

```json
{
  "after": 0,
  "next_cursor": "2",
  "provenance": "Text between the untrusted-vcon-data markers was written by the vCon's producer or by an administrator, not by vcon-server.",
  "records": [
    {
      "action": "tenant_create",
      "actor": "cli",
      "at": "2026-10-25T12:00:00Z",
      "closes": null,
      "count": 1,
      "counted": false,
      "leaf": "ce2965fb483ef0a1cd8f72cdb76a5e9939f6c752e7a5c5cb8dd7e964cb75d7a6",
      "n": 0,
      "seq": 1,
      "status": 201,
      "target": "e7433acd251294efab3abc22a667ba0e",
      "version": null
    },
    {
      "action": "key_create",
      "actor": "cli",
      "at": "2026-10-25T12:00:00Z",
      "closes": null,
      "count": 1,
      "counted": false,
      "leaf": "666bb2359fffc59960ae644cfeeada6d4825e2c4b5818969b66aa6b87bff5354",
      "n": 1,
      "seq": 2,
      "status": 201,
      "target": "30ef4e46b601180a",
      "version": null
    }
  ],
  "truncated": true
}
```

### `admin_tenant_remove`

Removes a tenant that keeps no vCon, or with force one that does unless a vCon of it is under a legal hold, destroying its keys and data, and returns its id.

Scope: admin. Hints: destructive.

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `force` | boolean | no | Remove it even while it keeps vCons; a legal hold still refuses. |
| `id` | string | yes | The tenant's id. |

A call and its result, from a test server:

```json
{
  "arguments": {
    "id": "2066d6bdaa5181619164bbad61f2dd0e"
  },
  "name": "admin_tenant_remove"
}
```

```json
{
  "id": "2066d6bdaa5181619164bbad61f2dd0e"
}
```
