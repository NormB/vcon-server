+++
title = "Producers"
description = "Sending vCons to vcon-server from a recorder, a conserver or any other producer: keys, retries, and what each answer means."
weight = 56

[extra]
group = "concepts"
recording_law = true
+++

A producer is anything that makes vCons: a call recorder, a contact-center
platform, a conserver pipeline, a capture tool. vcon-server takes them over
one route, `POST /vcons`, with a bearer key. The vCon Conserver, at
[github.com/vcon-dev/vcon-server](https://github.com/vcon-dev/vcon-server),
is one such pipeline and a separate project from this server.
[Store sipnab's calls](@/docs/sipnab.md) sets up one capture tool,
sipnab, from its package to a stored vCon.

## Give each producer its own key

Make a tenant key with only the `write` scope, labeled with the producer's
name. The examples send to `$URL`, such as `https://vcon.example.com:8443`
for the server [getting started](@/docs/getting-started.md) sets up, with
its certificate trusted as in [the HTTP API's basics](@/docs/http-api.md#basics):

```sh
curl $URL/admin/tenants/$TENANT/keys \
  -H "Authorization: Bearer $OPERATOR_KEY" -H "Content-Type: application/json" \
  -d '{"scopes": ["write"], "label": "recorder-east-1"}'
# 201 {"expires_at":"…","id":"…","token":"vcs_…"}
```

The token is shown once, and the key expires 90 days after it is made
unless the request asks otherwise (`expires_in_days`, from 1 to 365, or
`no_expiry`); give the producer a new key before then, as
[key expiry](@/docs/operations.md#key-expiry) shows. A producer that also
reads back what it sent needs `read` too. One that replaces vCons as
analysis arrives needs only `write` while it replaces with the `ETag` of its
own last store or replace; to read the current version after a `412`, it
needs `read` as well (see [updating a vCon](#updating-a-vcon)).

## Send

```sh
curl $URL/vcons \
  -H "Authorization: Bearer $VCON_KEY" \
  -H "Content-Type: application/vcon" \
  --data-binary @call.vcon
```

Send gzipped bodies as `application/vcon+gzip`. Send signed or encrypted vCons
as they are: they are stored byte for byte, so signatures stay valid.

## Make a version 8 uuid

Draft -05 section 4.1.2 asks for a version 8 uuid: a version 7 layout (48
bits of Unix time in milliseconds, then 12 random bits) whose last 62 bits
are the high 62 bits of the SHA-1 of the producer's host name. Any other
version is stored with the warning `4.1.2-should-v8`. In Python:

```python
import hashlib, secrets, time, uuid

def uuid_v8(fqhn="recorder.example.com"):
    ms = time.time_ns() // 1_000_000
    rand_b = int.from_bytes(hashlib.sha1(fqhn.encode()).digest()[:8], "big") >> 2
    value = (ms << 80) | (0x8 << 76) | (secrets.randbits(12) << 64) | (0b10 << 62) | rand_b
    return str(uuid.UUID(int=value))
```

The time in it stays in the server's audit log after the vCon is erased:
[send a random one](@/docs/audit-logs.md#a-uuid-can-hold-the-time-of-a-call)
where that must not tell when a call took place.

Two uuids made in the same millisecond differ only in their 12 random bits,
so a producer that makes many a millisecond waits for the next one, as the
[client examples](@/docs/clients.md) do. Each has the same function:
`new_uuid` in `clients/curl/vcon-client.sh`, `uuid_v8` in
`clients/python/vcon_client.py`, `uuidV8` in
`clients/typescript/vcon-client.ts`, `newUUID` in
`clients/go/vcon-client/main.go`, and, in Rust, `vcon::write::uuid_v8` from
the [vcon library](@/docs/library.md#write-a-vcon). The how-to pages make
theirs with the bash function `uuid_v8` of
[store your first vCon](@/docs/first-vcon.md#write-a-vcon).

## Read the warnings

A `201` or `200` to a store, and a `200` to a replace, has no body when the
vCon follows every rule its draft states with SHOULD. When it does not, the
answer has a body, `application/json`, listing each rule it leaves out:

```json
{"warnings":[{"detail":"validation SHOULD be provided when name is.","draft":"draft-ietf-vcon-vcon-core-05","pointer":"/parties/0/validation","rule":"4.4.7-should-validation"}]}
```

A warning never refuses the vCon: it is stored. Log the warnings, or show
them to whoever runs the producer, and fix what they name in the producer.
The OpenAPI description gives the body as the `Warnings` schema, and
[storing vCons](@/docs/storing-vcons.md#warnings) lists the rules.

## What each answer means

| Answer | Meaning | What to do |
|---|---|---|
| `201` | stored; `ETag` is its version | done |
| `200` | the same bytes were already stored | done: this is a safe retry |
| `409` [`conflict`](@/problems/conflict.md) | another vCon already has this uuid | a bug upstream: two vCons share a uuid, or this one changed and needs `PUT` |
| `410` [`gone`](@/problems/gone.md) | this uuid was deleted | do not resend; a deleted uuid stays deleted |
| `413` [`too-large`](@/problems/too-large.md) | over `limits.body`, or inflates past `limits.inflated` | send the recording by URL instead of inline |
| `422` (format problems) | the body is not a vCon the server can store | fix the producer; resending will not help |
| `401` [`unauthorized`](@/problems/unauthorized.md) / `403` [`forbidden`](@/problems/forbidden.md) | the key is wrong, revoked, or lacks `write` | fix the key |
| `401` [`key-expired`](@/problems/key-expired.md) | the key is past its `expires_at` | give the producer a new key; an expired key is never taken again |
| `429` [`rate-limited`](@/problems/rate-limited.md) | the key's or the tenant's request rate is spent; nothing ran | wait the `Retry-After` seconds (or `retry_after_ms` in the body), then send again |
| `507` [`quota-exceeded`](@/problems/quota-exceeded.md) | the store would take the tenant past its storage quota; nothing was kept | stop sending; the tenant's administrator or an operator frees space or raises the quota |
| `507` [`directory-full`](@/problems/directory-full.md) | since 0.6.3: the tenant's directory on the server takes no more files; nothing was kept | stop sending; the operator has to act |
| `503` [`unavailable`](@/problems/unavailable.md) | the server cannot read what the request needs now, the tenant's catalog was busy for 30 seconds (since 0.6.3, with `Retry-After`), or the tenant is being removed | retry with backoff; a key of a removed tenant soon answers `401` |
| `408` [`timeout`](@/problems/timeout.md), other `503`s, connection errors | the request may not have been carried out | retry with backoff: a retry of the same bytes is safe |

Because the same bytes answer `200`, a producer can retry any request whose
answer it did not see, without creating a duplicate. Retry with backoff:
wait longer after each failure, up to a ceiling, with some random jitter,
and on a `429` wait at least the `Retry-After` the answer gives. A `422`,
a `409`, a `410` and a `507` are not helped by a retry.

## Keep recordings by URL

vCons let a recording be held inline (base64url in the dialog body) or by
URL with a content hash. Of 25,471 recordings in the vCons measured in
October 2026 to set the defaults (see
[where the defaults come from](@/docs/configuration.md#where-the-defaults-come-from)),
all but 26 were by URL. Inline audio costs about 43 kB a second
of an 8 kHz 16-bit stereo WAV, so the 16 MiB default body holds about six
and a half minutes. Long calls belong in object storage, referenced by URL.

## Updating a vCon

When analysis arrives after the call, replace the vCon with `PUT
/vcons/{uuid}` and `If-Match` set to the `ETag` of the version it is based
on: the one the producer's own store or last replace answered, which needs
only `write`. A `412` means someone else replaced it first: read the current
version and its `ETag` (this needs `read`), merge, and replace again.
Signed and encrypted vCons are never replaced: send a new vCon instead.
