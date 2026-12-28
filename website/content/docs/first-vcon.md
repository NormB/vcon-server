+++
title = "Store your first vCon"
description = "A first vCon end to end: store it, store it again, see a conflict refused, read it back byte for byte, list it, and delete it, each with a key that holds only the scope it needs, and every answer shown."
weight = 12

[extra]
group = "start"
recording_law = true
+++

This how-to stores one vCon and follows it to its deletion. Each step shows
the request and the server's whole answer, headers included. It uses three
tenant keys, one per scope, so each refusal shows what a scope allows.

CI runs every command on this page against a live server, after
[getting started](@/docs/getting-started.md), and checks each answer.

## Before you start

- A running server, set up as in [getting started](@/docs/getting-started.md),
  with the tenant `acme`.
- `/usr/local/share/vcon-server/ca.pem`, the copy of the certificate for clients that it installs.
  With a certificate from a public authority, leave out `--cacert /usr/local/share/vcon-server/ca.pem`.
- One shell for every step: later steps use variables that earlier steps set.

## Make a key for each scope

The tenant's id names it in `key create`:

```sh
TENANT=$(sudo -u vcon vcon-server tenant list --config /etc/vcon-server/vcon-server.toml | jq -r 'select(.name == "acme") | .id')
```

Make three keys for the tenant: one that may only store, one that may only
read, and one that may only delete. `key create` runs beside the server:

```sh
WRITER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --label first-vcon-writer \
  --config /etc/vcon-server/vcon-server.toml | jq -r .token)
READER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --label first-vcon-reader \
  --config /etc/vcon-server/vcon-server.toml | jq -r .token)
DELETER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope delete --label first-vcon-deleter \
  --config /etc/vcon-server/vcon-server.toml | jq -r .token)
```

Set the server's address once:

```sh
URL=https://vcon.example.com:8443
```

## Write a vCon

A vCon is a JSON object. This one is in the syntax of draft -05,
`"vcon":"0.5.0"`, and has two parties and no dialog yet.

Its `uuid` is a version 8 uuid, as draft -05 section 4.1.2 asks: 48 bits of
Unix time in milliseconds, the version `8`, 12 random bits, then the
variant and the high 62 bits of the SHA-1 of this host's name. A uuid of
another version is stored with a warning. This bash function makes one;
[producers](@/docs/producers.md#make-a-version-8-uuid) shows it in other
languages:

```bash
uuid_v8() {
  local h u
  h=$(printf %s "$HOSTNAME" | sha1sum | cut -c1-16)
  u=$(printf '%012x8%03x%016x' "$(date +%s%3N)" $((RANDOM % 4096)) \
    $(((16#$h >> 2) & 0x3fffffffffffffff | 0x8000000000000000)))
  echo "${u:0:8}-${u:8:4}-${u:12:4}-${u:16:4}-${u:20:12}"
}
```

The `uuid` is new each time you make the file, so you can run the steps
again:

```sh
UUID=$(uuid_v8)
cat > call.vcon <<EOF
{"vcon":"0.5.0","uuid":"$UUID","created_at":"2026-10-27T12:00:00Z","parties":[{"tel":"+15555550101","name":"Caller Example"},{"mailto":"agent@example.com","name":"Agent Example"}],"dialog":[],"attachments":[],"analysis":[]}
EOF
jq -r .uuid call.vcon
```

```text
<uuid>
```

[Storing vCons](@/docs/storing-vcons.md) lists what the server checks in a
body before it stores it.

## Store it

Send it with the write key. `-i` prints the answer's status line and
headers:

```sh
curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" \
  -H "Authorization: Bearer $WRITER" \
  -H "Content-Type: application/vcon" \
  --data-binary @call.vcon
```

```text
HTTP/2 201
content-type: application/json
location: /vcons/<uuid>
etag: "<version>"
content-length: 177
date: <date>

{"warnings":[{"detail":"validation SHOULD be provided when name is.","draft":"draft-ietf-vcon-vcon-core-05","pointer":"/parties/0/validation","rule":"4.4.7-should-validation"}]}
```

`201 Created`: the server stored the vCon. `location` is its path, and
`etag` names the version stored. A version is one stored body. Replacing
the vCon later stores a new version.

The body lists a warning: the parties have a `name` and no `validation`,
which draft -05 asks for with SHOULD. A warning never refuses a vCon; it
names what a producer could add. A vCon that follows every such rule is
answered with no body and `content-length: 0`.
[Producers](@/docs/producers.md#read-the-warnings) says what to do with
them.

## Store the same bytes again

A producer that did not see the answer sends the vCon again. The same bytes
answer `200`, with the same `etag`, and nothing new is stored:

```sh
curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" \
  -H "Authorization: Bearer $WRITER" \
  -H "Content-Type: application/vcon" \
  --data-binary @call.vcon
```

```text
HTTP/2 200
content-type: application/json
etag: "<version>"
content-length: 177
date: <date>

{"warnings":[{"detail":"validation SHOULD be provided when name is.","draft":"draft-ietf-vcon-vcon-core-05","pointer":"/parties/0/validation","rule":"4.4.7-should-validation"}]}
```

So a producer can retry any `POST /vcons` without making a duplicate.

## Store other bytes under the same uuid

A different body with a uuid already stored is refused with `409`, as the
[`conflict`](@/problems/conflict.md) problem:

```sh
sed 's/Caller Example/Caller Changed/' call.vcon > changed.vcon
curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" \
  -H "Authorization: Bearer $WRITER" \
  -H "Content-Type: application/vcon" \
  --data-binary @changed.vcon
```

```text
HTTP/2 409
content-type: application/problem+json
content-length: 103
date: <date>

{"status":409,"title":"Another vCon holds the uuid","type":"https://vcon-server.com/problems/conflict"}
```

Every refusal is an RFC 9457 problem document, and its `type` is a page on
this site. To change a stored vCon, replace it with `PUT /vcons/{uuid}` and
`If-Match` (see the [HTTP API](@/docs/http-api.md#vcons)).

## Read it back

Reading needs the `read` scope. The write key is refused with `403`, as
[`forbidden`](@/problems/forbidden.md):

```sh
curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons/$UUID" -H "Authorization: Bearer $WRITER"
```

```text
HTTP/2 403
content-type: application/problem+json
content-length: 162
date: <date>

{"detail":"This needs a tenant's key with the scope read.","status":403,"title":"The key does not allow this","type":"https://vcon-server.com/problems/forbidden"}
```

The read key gets the body as it was stored:

```sh
curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons/$UUID" -H "Authorization: Bearer $READER"
```

```text
HTTP/2 200
content-type: application/vcon
etag: "<version>"
content-length: 255
date: <date>

{"vcon":"0.5.0","uuid":"<uuid>","created_at":"2026-10-27T12:00:00Z","parties":[{"tel":"+15555550101","name":"Caller Example"},{"mailto":"agent@example.com","name":"Agent Example"}],"dialog":[],"attachments":[],"analysis":[]}
```

The server stores a body byte for byte and never rewrites it, so a signed
vCon keeps its signature. Compare the bytes:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons/$UUID" -H "Authorization: Bearer $READER" -o read.vcon
cmp read.vcon call.vcon && echo "the same bytes"
```

```text
the same bytes
```

## List the tenant's vCons

`GET /vcons` lists the key's tenant's vCons, newest first, a page at a time:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" -H "Authorization: Bearer $READER" | jq .
```

```text
{
  "next": null,
  "vcons": [
    {
      "stored_at": "<time>",
      "updated_at": "<time>",
      "uuid": "<uuid>",
      "version": "<version>"
    }
  ]
}
```

`next` is `null` on the last page. [Listing](@/docs/http-api.md#listing)
describes the paging and the time bounds.

## Delete it

Deleting needs the `delete` scope. Neither the write key nor the read key
holds it:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem -X DELETE "$URL/vcons/$UUID" -H "Authorization: Bearer $WRITER"
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem -X DELETE "$URL/vcons/$UUID" -H "Authorization: Bearer $READER"
```

```text
403
403
```

The delete key deletes it. The answer is `204`, with no body:

```sh
curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem -X DELETE "$URL/vcons/$UUID" -H "Authorization: Bearer $DELETER"
```

```text
HTTP/2 204
date: <date>
```

## After the delete

The vCon is hidden at once. A read answers `410`, as
[`gone`](@/problems/gone.md):

```sh
curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons/$UUID" -H "Authorization: Bearer $READER"
```

```text
HTTP/2 410
content-type: application/problem+json
content-length: 102
date: <date>

{"status":410,"title":"The vCon was deleted or purged","type":"https://vcon-server.com/problems/gone"}
```

The list leaves it out:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" -H "Authorization: Bearer $READER" | jq -c .
```

```text
{"next":null,"vcons":[]}
```

A deleted uuid stays deleted: storing it again answers `410` too, even with
the same bytes:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" \
  -H "Authorization: Bearer $WRITER" -H "Content-Type: application/vcon" --data-binary @call.vcon
```

```text
410
```

The server keeps the deleted version, hidden, until the tenant's retention
period has passed since it was stored, then purges it. A key with the
`legal` scope can still read it, and restore it, until then. See
[retention and legal holds](@/docs/retention-and-holds.md).

## A request without a key

Every API route needs a key; only the console's own pages and its report
route take none. Without one, or with a token the server does not
know, the answer is `401`, as [`unauthorized`](@/problems/unauthorized.md):

```sh
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons"
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" \
  -H "Authorization: Bearer vcs_0000000000000000_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
```

```text
401
401
```

## When a step fails

- **A `curl` error, `401`, `403` or `503` where this page shows another
  answer:** see [when a request fails](@/docs/getting-started.md#when-a-request-fails).
- **`$TENANT` is empty:** no tenant is named `acme`.
  `sudo -u vcon vcon-server tenant list --config /etc/vcon-server/vcon-server.toml`
  prints each tenant with its name; use that name, or make the tenant as
  [getting started](@/docs/getting-started.md#make-the-first-tenant-and-its-keys)
  does.
- **The store answers `415`,
  [`unsupported-media-type`](@/problems/unsupported-media-type.md):** the
  `Content-Type` is not `application/vcon`, `application/vcon+gzip` or
  `application/json`.
- **The store answers `422`:** the body is not a vCon the server can store.
  The problem's `type` names the check that failed;
  [storing vCons](@/docs/storing-vcons.md#what-is-checked) lists the checks.
- **The first store answers `410`, [`gone`](@/problems/gone.md):** a vCon
  with this uuid was stored and deleted before. A deleted uuid stays
  deleted. Run [write a vCon](#write-a-vcon) again for a new uuid.

## Clean up

The three keys were for this how-to. Revoke them, with the commands that run
beside the server:

```sh
for label in first-vcon-writer first-vcon-reader first-vcon-deleter; do
  id=$(sudo -u vcon vcon-server key list --tenant "$TENANT" --config /etc/vcon-server/vcon-server.toml \
    | jq -r --arg l "$label" 'select(.label == $l) | .id')
  sudo -u vcon vcon-server key revoke "$id" --config /etc/vcon-server/vcon-server.toml
done
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" -H "Authorization: Bearer $READER"
```

```text
401
```

A revoked key is refused at its next request.

## Next

- [Use keys and scopes](@/docs/keys-and-scopes.md): what each scope allows.
- [Add a second tenant](@/docs/second-tenant.md): a tenant made over the
  admin API, and its data kept apart from acme's.
- [Revoke and rotate keys](@/docs/rotate-keys.md): revoke a key over HTTP,
  after which it gets `401`.
- [Tenants and keys](@/docs/tenants-and-keys.md): every scope, and what an
  operator key may do.
- [Producers](@/docs/producers.md): what a producer does with each answer.
- [The HTTP API](@/docs/http-api.md): every route.
