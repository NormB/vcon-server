+++
title = "Add a second tenant"
description = "Decide whether you need a second tenant, then make one while the server runs, give it a key, see that its data stays apart, and remove it again."
weight = 22

[extra]
group = "how-to"
+++

A [tenant](@/docs/glossary.md#tenant) is a closed room on the server. Add one when a second customer or department
must never see the vCons of the first.

| Your case | What you need |
|---|---|
| Two customers, or two departments with their own data | a tenant for each |
| Data that must be kept for a different time | a tenant with its own retention period |
| A test beside the real data | a tenant for the test |
| Two programs that work on the same vCons | one tenant, and [a key for each program](@/docs/keys-and-scopes.md) |

There is no way to read across tenants, and a vCon cannot be moved from one to another. So use
one tenant for data that belongs together. This page adds the tenant `globex` beside `acme`,
with the server running.

## Before you start

You need the server from [getting started](@/docs/getting-started.md), with its tenant `acme`,
and a shell on the same machine. Use one shell for the whole page: later steps use what
earlier steps set. `export CURL_CA_BUNDLE=…` tells `curl` which certificate to trust. Leave
that line out if yours comes from a public authority.

```sh
URL=https://vcon.example.com:8443
export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
CONFIG=/etc/vcon-server/vcon-server.toml
ACME=$(sudo -u vcon vcon-server tenant list --config $CONFIG \
  | jq -r 'select(.name == "acme") | .id')
```

The requests below need an [operator key](@/docs/glossary.md#operator-key). Only the server's host can make one:

```sh
OPS=$(sudo -u vcon vcon-server key create --operator \
  --label second-tenant-ops --config $CONFIG | jq -r .token)
```

## Make the tenant

Give it a name. `retention` says how long a deleted vCon is still kept, here 90 days. Leave it
out to take the server's own period:

```sh
curl -sS -i -X POST "$URL/admin/tenants" \
  -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" \
  -d '{"name": "globex", "retention": "90d"}'
```

```text
HTTP/2 201
content-type: application/json
content-length: 41
date: <date>

{"id":"<tenant id>"}
```

A name can be used once. A second `globex` is refused:

```sh
curl -sS -X POST "$URL/admin/tenants" \
  -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" -d '{"name": "globex"}'
```

```text
{"status":409,"title":"Another tenant has the name","type":"https://vcon-server.com/problems/name-taken"}
```

List the tenants, by name:

```sh
curl -sS "$URL/admin/tenants" -H "Authorization: Bearer $OPS" | jq -c '.[] | {name, retention}'
```

```text
{"name":"acme","retention":null}
{"name":"globex","retention":"90d"}
```

`null` means the server's own period. The next steps need the id of globex:

```sh
GLOBEX=$(curl -sS "$URL/admin/tenants" -H "Authorization: Bearer $OPS" \
  | jq -r '.[] | select(.name == "globex") | .id')
```

## Give it a key

This makes a key for globex over HTTP. The answer shows the key once, so the command keeps it
in a file:

```sh
curl -sS -i -X POST "$URL/admin/tenants/$GLOBEX/keys" \
  -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" \
  -d '{"scopes": ["write", "read"], "label": "globex-app"}' | tee globex-key.txt | grep -v '"token"'
```

```text
HTTP/2 201
content-type: application/json
cache-control: no-store
content-length: 136
date: <date>
```

The last line of the answer is left out above. It holds the key:
`{"expires_at":"…","id":"…","token":"vcs_…"}`. The key ends after 90 days, unless the body names
`expires_in_days` or `no_expiry`. Take the key, delete the file, and ask the key what it holds:

```sh
GLOBEX_KEY=$(tail -n 1 globex-key.txt | jq -r .token)
rm globex-key.txt
curl -sS "$URL/key" -H "Authorization: Bearer $GLOBEX_KEY" \
  | jq -c --arg g "$GLOBEX" '{scopes, tenant: (.tenant == $g)}'
```

```text
{"scopes":["write","read"],"tenant":true}
```

## Its data and acme's stay apart

Make a key for acme too. Then store the same vCon, with the same new
uuid, with each key:

```sh
ACME_KEY=$(sudo -u vcon vcon-server key create --tenant "$ACME" --scope write --scope read \
  --label second-tenant-acme \
  --config $CONFIG | jq -r .token)
UUID=01a2b7e8-ab01-8$(openssl rand -hex 2 | cut -c2-)-bb82-041452eb905f
printf '{"vcon":"0.5.0","uuid":"%s","created_at":"2026-10-27T12:00:00Z","parties":[{"tel":"+15555550103"}]}' \
  "$UUID" > shared-uuid.vcon
for key in "$ACME_KEY" "$GLOBEX_KEY"; do
  curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" \
  -H "Authorization: Bearer $key" -H "Content-Type: application/vcon" \
      --data-binary @shared-uuid.vcon
done
```

```text
201
201
```

Both answer `201`: neither tenant can tell that the other has this uuid. The list of globex
holds only its own vCon:

```sh
curl -sS "$URL/vcons" -H "Authorization: Bearer $GLOBEX_KEY" | jq '.vcons | length'
```

```text
1
```

Now store one for acme only. For globex it does not exist:

```sh
OTHER=01a2b7e8-ab02-8$(openssl rand -hex 2 | cut -c2-)-bb82-041452eb905f
printf '{"vcon":"0.5.0","uuid":"%s","created_at":"2026-10-27T12:00:00Z","parties":[]}' \
  "$OTHER" > acme-only.vcon
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" \
  -H "Authorization: Bearer $ACME_KEY" -H "Content-Type: application/vcon" \
  --data-binary @acme-only.vcon
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$OTHER" \
  -H "Authorization: Bearer $GLOBEX_KEY"
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$OTHER" \
  -H "Authorization: Bearer $ACME_KEY"
```

```text
201
404
200
```

## Change its retention period

A deleted vCon is hidden first. It is destroyed when the retention period has passed since it
was stored. A change counts for everything the tenant keeps, from the next
[purge](@/docs/glossary.md#purge) on:

```sh
curl -sS -X PATCH "$URL/admin/tenants/$GLOBEX" \
  -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" -d '{"retention": "1y"}' \
  | jq -c '{retention}'
```

```text
{"retention":"1y"}
```

`{"retention": null}` sets the server's own period again. See
[retention and legal holds](@/docs/retention-and-holds.md).

## Remove it

A tenant that still keeps a vCon is not removed by accident:

```sh
curl -sS -X DELETE "$URL/admin/tenants/$GLOBEX" -H "Authorization: Bearer $OPS"
```

```text
{"status":409,"title":"The tenant holds vCons; removing them needs force","type":"https://vcon-server.com/problems/holds-vcons"}
```

`?force=true` removes the tenant **with all its vCons and keys. This cannot be undone.** Only a
[legal hold](@/docs/glossary.md#legal-hold) still stops it:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' -X DELETE "$URL/admin/tenants/$GLOBEX?force=true" \
  -H "Authorization: Bearer $OPS"
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons" -H "Authorization: Bearer $GLOBEX_KEY"
```

```text
204
401
```

The key of globex is refused at once. The vCon of acme is still there:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/vcons/$UUID" \
  -H "Authorization: Bearer $ACME_KEY"
```

```text
200
```

## When a step fails

- **A `curl` error, or `401` or `503` where this page shows another
  answer:** see [when a request fails](@/docs/getting-started.md#when-a-request-fails).
- **`403`, [`forbidden`](@/problems/forbidden.md), on an `/admin/` route:**
  the token is a tenant key's. The admin routes take an operator key, made
  on the server's host with `vcon-server key create --operator`.
- **The first `POST /admin/tenants` answers `409`,
  [`name-taken`](@/problems/name-taken.md):** a tenant named `globex`
  exists, for example from an earlier run that stopped before
  [remove it](#remove-it). Remove that tenant first, or use another name
  in every step.
- **The removal answers `409`, [`holds-vcons`](@/problems/holds-vcons.md):**
  the tenant keeps a version, and the request has no `?force=true`.
- **The removal answers `409`, [`under-hold`](@/problems/under-hold.md),
  with `?force=true`:** a vCon of the tenant is under a legal hold. Release
  the hold with a key of that tenant that holds `legal`
  (`DELETE /legal/vcons/{uuid}/hold`), then remove the tenant. See
  [retention and legal holds](@/docs/retention-and-holds.md#legal-holds).

## Clean up

Revoke the two keys this page made on the host:

```sh
sudo -u vcon vcon-server key list --config $CONFIG \
  | jq -r 'select(.label | startswith("second-tenant-")) | .id' \
  | while read -r id; do sudo -u vcon vcon-server key revoke "$id" --config $CONFIG; done
curl -sS -o /dev/null -w '%{http_code}\n' "$URL/admin/tenants" -H "Authorization: Bearer $OPS"
unset CURL_CA_BUNDLE
```

```text
401
```

## The same with the command line

With the server stopped, `vcon-server tenant create` makes a tenant, as
[getting started](@/docs/getting-started.md#make-the-first-tenant-and-its-keys)
does. With the server running or not, `key create --tenant` makes its keys
and `tenant set-retention` changes its period. `tenant remove` runs only
with the server stopped. See the [command line](@/docs/command-line.md).

## Next

- [Let the new tenant manage its own keys](@/docs/tenant-administration.md).
- [Set a rate and a quota](@/docs/tenant-limits.md) for each tenant.
