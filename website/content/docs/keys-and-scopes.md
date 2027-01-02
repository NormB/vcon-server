+++
title = "Use keys and scopes"
description = "Give each program a key that can do only its own job: which scope to choose, how to make the key, and what the server answers when a key may not do something."
weight = 21

[extra]
group = "how-to"
+++

Give each program and each person a key of its own. A key holds [scopes](@/docs/glossary.md#scope), and a scope
is the right to do one kind of thing. If a key is lost, you revoke that one, and what it
could do was limited from the start.

| Who needs the key | Scope |
|---|---|
| a recorder that sends vCons | `write` |
| a report or an AI agent that reads them | `read` |
| a program that adds a transcript to a stored vCon | `read` and `write` |
| a program that deletes vCons, or erases a person's data | `delete` |
| the legal department: old versions, deleted vCons, holds, the search for a person | `legal` |
| an auditor | `audit` |
| a department that manages its own keys | `tenant_admin`: see [its guide](@/docs/tenant-administration.md) |
| you, to manage tenants | an operator key with `admin` |
| your monitoring | an operator key with `metrics` |

[Tenants and keys](@/docs/tenants-and-keys.md) lists every scope with its routes. This page
makes one key for each scope, and shows what it may do and what it is refused.

## Before you start

You need the server from [getting started](@/docs/getting-started.md), with its tenant `acme`,
and a shell on the same machine. Use one shell for the whole page: later steps use what
earlier steps set. `export CURL_CA_BUNDLE=…` tells `curl` which certificate to trust. Leave
that line out if yours comes from a public authority.

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
  | jq -r 'select(.name == "acme") | .id')
```

## Make a key for each scope

A key of a [tenant](@/docs/glossary.md#tenant) is made on the server's host, with the server running or not.
You give it its scopes, and a label that says who holds it. The answer shows the
key once. This loop makes one for each scope. It is written for bash:

```bash
for scope in write read delete legal audit; do
  token=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope $scope \
    --label "scopes-$scope" --config $CONFIG | jq -r .token)
  declare "KEY_${scope^^}=$token"
done
```

Now `KEY_WRITE`, `KEY_READ`, `KEY_DELETE`, `KEY_LEGAL` and `KEY_AUDIT` are set. Each key ends
after 90 days. `--expires-days` sets another number.

An [operator key](@/docs/glossary.md#operator-key) belongs to no tenant. It can be made here only, never over HTTP:

```sh
KEY_ADMIN=$(sudo -u vcon vcon-server key create --operator \
  --label scopes-admin --config $CONFIG | jq -r .token)
```

## Ask a key what it holds

Not sure which key you hold? `GET /key` tells you its id, its tenant and its scopes:

```sh
curl -sS "$URL/key" -H "Authorization: Bearer $KEY_LEGAL"
```

```text
{"id":"<key id>","scopes":["legal"],"tenant":"<tenant id>"}
```

An operator key's `tenant` is `null`:

```sh
curl -sS "$URL/key" -H "Authorization: Bearer $KEY_ADMIN"
```

```text
{"id":"<key id>","scopes":["admin"],"tenant":null}
```

## write: store and replace

The write key stores a vCon. The first line makes a new uuid for this page. For real vCons,
[make one from the time](@/docs/first-vcon.md#write-a-vcon):

```sh
UUID=01a2b7e8-aa01-8$(openssl rand -hex 2 | cut -c2-)-bb82-041452eb905f
printf '{"vcon":"0.5.0","uuid":"%s","created_at":"2026-10-27T12:00:00Z","parties":[{"tel":"+15555550102"}]}' \
  "$UUID" > scopes.vcon
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" \
  -H "Authorization: Bearer $KEY_WRITE" -H "Content-Type: application/vcon" \
  --data-binary @scopes.vcon
```

```text
201
```

It cannot read one back:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $KEY_WRITE"
```

```text
403
```

## read: read and list

The read key reads the vCon and lists the tenant's vCons:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $KEY_READ"
curl -sS "$URL/vcons" -H "Authorization: Bearer $KEY_READ" \
  | jq -r --arg u "$UUID" '.vcons[] | select(.uuid == $u) | .uuid'
```

```text
200
<uuid>
```

It cannot store one:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" \
  -H "Authorization: Bearer $KEY_READ" -H "Content-Type: application/vcon" \
  --data-binary @scopes.vcon
```

```text
403
```

## delete: delete

The read key cannot delete the vCon. The delete key can:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' -X DELETE "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $KEY_READ"
curl -sS -o /dev/null -w '%{http_code}\n' -X DELETE "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $KEY_DELETE"
```

```text
403
204
```

The delete key cannot read what it deleted, and neither can the read key:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $KEY_DELETE"
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $KEY_READ"
```

```text
403
410
```

## legal: read what was deleted, hold it, restore it

A deleted vCon is hidden first, and destroyed later. Until then the legal key can read it.
The header `vcon-state` says that it is deleted:

```sh
curl -sS -i "$URL/legal/vcons/$UUID" \
  -H "Authorization: Bearer $KEY_LEGAL" | grep -i -e '^HTTP' -e '^vcon-state'
```

```text
HTTP/2 200
vcon-state: deleted
```

It lists the vCon's kept versions, oldest first:

```sh
curl -sS "$URL/legal/vcons/$UUID/versions" -H "Authorization: Bearer $KEY_LEGAL" \
  | jq -c '.[] | {current, hidden: (.hidden_at != null)}'
```

```text
{"current":false,"hidden":true}
```

A [legal hold](@/docs/glossary.md#legal-hold) keeps every version of the uuid from being [purged](@/docs/glossary.md#purge), whatever its
[retention period](@/docs/glossary.md#retention-period). Hold it, restore it, and release the hold:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' -X PUT "$URL/legal/vcons/$UUID/hold" \
  -H "Authorization: Bearer $KEY_LEGAL"
curl -sS -o /dev/null -w '%{http_code}\n' -X POST "$URL/legal/vcons/$UUID/restore" \
  -H "Authorization: Bearer $KEY_LEGAL"
curl -sS -o /dev/null -w '%{http_code}\n' -X DELETE "$URL/legal/vcons/$UUID/hold" \
  -H "Authorization: Bearer $KEY_LEGAL"
```

```text
204
200
204
```

The restored vCon is live again for the read key:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $KEY_READ"
```

```text
200
```

The read key cannot use the legal routes:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/legal/vcons/$UUID" \
  -H "Authorization: Bearer $KEY_READ"
```

```text
403
```

[Retention and legal holds](@/docs/retention-and-holds.md) describes when a
deleted vCon is purged and what a hold stops.

## audit: the tenant's audit log

The audit key reads the tenant's [audit log](@/docs/glossary.md#audit-log), one JSON record a line, oldest
first. Each request above is in it, refusals included. The hold, the
restore and the release are recorded as `hold`, `restore` and `release`:

```sh
curl -sS "$URL/audit?limit=10000" -H "Authorization: Bearer $KEY_AUDIT" \
  | jq -c 'select(.action == "hold" or .action == "restore" or .action == "release") | {action, status}'
```

```text
{"action":"hold","status":204}
{"action":"restore","status":200}
{"action":"release","status":204}
```

A key without `audit` is refused:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/audit" -H "Authorization: Bearer $KEY_LEGAL"
```

```text
403
```

[Audit logs](@/docs/audit-logs.md) describes every field of a record.

## admin: tenants and keys, never a vCon

The operator key lists the tenants:

```sh
curl -sS "$URL/admin/tenants" -H "Authorization: Bearer $KEY_ADMIN" | jq -r '.[].name'
```

```text
acme
```

It cannot read a vCon, and a tenant key cannot use the admin routes:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $KEY_ADMIN"
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/admin/tenants" \
  -H "Authorization: Bearer $KEY_AUDIT"
```

```text
403
403
```

## A key with more than one scope

A program that adds a transcript reads the vCon first, and then writes it. Give `--scope`
once for each:

```sh
KEY_RW=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --scope read \
  --label scopes-rw \
  --config $CONFIG | jq -r .token)
curl -sS "$URL/key" -H "Authorization: Bearer $KEY_RW" | jq -c .scopes
```

```text
["write","read"]
```

A request with a key that lacks the scope answers
[`forbidden`](@/problems/forbidden.md), and the audit log keeps the refusal.

## When a step fails

- **A `curl` error, or `401` or `503` where this page shows another
  answer:** see [when a request fails](@/docs/getting-started.md#when-a-request-fails).
- **`403` where this page shows `200`, `201` or `204`, or the other way
  around:** the variable holds another key's token.
  [Ask the key what it holds](#ask-a-key-what-it-holds): `GET /key` answers
  with the id, tenant and scopes of the token sent.
- **Every request with one key answers `401`:** the key was revoked, by
  [clean up](#clean-up) in an earlier run or by an operator. Make the key
  again, as in [make a key for each scope](#make-a-key-for-each-scope).

## Clean up

Revoke the keys of this page:

```sh
sudo -u vcon vcon-server key list --config $CONFIG \
  | jq -r 'select(.label | startswith("scopes-")) | .id' \
  | while read -r id; do sudo -u vcon vcon-server key revoke "$id" --config $CONFIG; done
sudo -u vcon vcon-server key list --config $CONFIG \
  | jq -r 'select(.label | startswith("scopes-")) | select(.revoked_at == null) | .label'
unset CURL_CA_BUNDLE
```

The second command prints nothing: no key of this page is left.

## Next

- [Send vCons from a program](@/docs/producers.md) with a key that may only write.
- [Replace a key](@/docs/rotate-keys.md) before it ends, without a gap.
- [Let a department manage its own keys](@/docs/tenant-administration.md).
