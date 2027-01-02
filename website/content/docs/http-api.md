+++
title = "HTTP API"
description = "Every route: the scope it needs, what it takes, and what it answers."
weight = 63

[extra]
group = "reference"
recording_law = true
+++

## Basics

- **The examples** send to `$URL`, the server's address, and trust the
  certificate in `CURL_CA_BUNDLE`. For the server that
  [getting started](@/docs/getting-started.md) sets up, which listens on
  port 8443 with its own certificate:

  ```sh
  URL=https://vcon.example.com:8443
  export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
  ```

  With a certificate from a public authority, leave out the second line.
- **TLS only**, HTTP/2 or HTTP/1.1.
- **Every request carries a bearer key:** `Authorization: Bearer vcs_…`.
  The two [session routes](#sessions) alone take a session's cookie
  in its place.
  A missing, malformed, unknown or revoked key is
  [`unauthorized`](@/problems/unauthorized.md) (401); a key past its
  expiry is [`key-expired`](@/problems/key-expired.md) (401); a key without the
  route's [scope](@/docs/glossary.md#scope) is [`forbidden`](@/problems/forbidden.md) (403). See
  [tenants and keys](@/docs/tenants-and-keys.md).
- **One listener, or two.** By default one address serves every key. On a
  server with an [operator listener](@/docs/operator-listener.md), the
  address in `listen` serves tenant keys only and the address in
  `operator.listen` serves [operator keys](@/docs/glossary.md#operator-key) only; a valid key at the other
  address is [`wrong-listener`](@/problems/wrong-listener.md) (403) on
  every route. The operator listener is new in 0.4.3.
- **A key names its tenant.** No route takes a tenant id for [vCons](@/docs/glossary.md#vcon); the
  key decides.
- **MCP** is served at `POST /mcp` on the same listener, with the same keys:
  see [MCP](@/docs/mcp.md).
- **Bodies** are limited to `limits.body` bytes
  ([`too-large`](@/problems/too-large.md), 413, checked against
  `Content-Length` before anything is read) and must arrive within
  `limits.timeouts.read` seconds ([`timeout`](@/problems/timeout.md), 408).
- **Errors** are RFC 9457 problem documents, `application/problem+json`:

  ```json
  {
    "type": "https://vcon-server.com/problems/precondition-failed",
    "title": "If-Match does not name the current version",
    "status": 412
  }
  ```

  The `type` is a page on this site; [problem types](@/problems/_index.md)
  lists them all. No problem repeats any part of the request. From release 0.5.0, a
  vCon that breaks a rule of its draft is refused with four more members:
  `rule`, the rule's id; `draft`, the Internet-Draft that states it;
  `pointer`, a JSON Pointer to the place in the vCon; and `detail`, what
  the rule requires (see
  [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft)).
  A refusal with a type of its own, such as `missing-uuid`,
  `missing-created-at`, `bad-critical` or `unsupported-extension`, has none
  of the four. `forbidden` has a `detail` too: which scope, or which kind of
  key, the request needs.
  A later
  release may add types: handle a type you do not know by the status code
  ([stability](@/docs/stability.md#problem-types-and-open-lists)).
- **Requests are recorded** in an [audit log](@/docs/audit-logs.md), refused
  ones included, but for
  [a few](@/docs/audit-logs.md#what-is-not-recorded).
- **The console's own pages** (`/console` and below, and
  `POST /console/csp-report`) are served at the same address with no key:
  see [the console](@/docs/console.md).
- **An OpenAPI 3.1 description** of every route, status and problem type is
  at <https://vcon-server.com/openapi.json>, and each server answers its own
  release's file at `GET /openapi.json` to any valid key. The site's file
  follows the main branch, so it can be ahead of the latest release. Tests
  hold it to the code.
  Load it into an OpenAPI tool to generate a client:

  ```sh
  curl -s $URL/openapi.json -H "Authorization: Bearer $KEY" -o openapi.json
  ```

## vCons

| Route | Scope | Takes | Answers |
|---|---|---|---|
| `POST /vcons` | `write` | a vCon body | `201` with `Location: /vcons/{uuid}` and `ETag`; `200` with the same `ETag` when the same bytes are already current; each with no body, or a body of the vCon's [warnings](@/docs/storing-vcons.md#warnings), `{"warnings": [...]}`, when it has any; for a signed vCon, since 0.7.0, with [`Vcon-Signature`](#the-signature-of-a-stored-vcon) |
| `GET /vcons` | `read` | optional `limit`, `cursor`, `since`, `until` | `200` with a page of the tenant's live vCons, newest first; see [listing](#listing) |
| `POST /vcons/search` | `read` | a JSON body: `text`, `since` and optional fields; see [searching](#searching) | `200` with the hits of a time window, newest first; `404` to a `read` key while search is off |
| `GET /vcons/{uuid}` | `read` | optional `reveal` or `view`; see [reveals](#reveals) and [masked view](#masked-view); the header `Purpose`, needed when the tenant requires consent, see [reading under consent](#reading-under-consent) | `200` with the body as stored, `ETag`, and `Content-Type` `application/vcon` or `application/vcon+gzip`; with `view=masked`, the masked view as `application/json` |
| `PUT /vcons/{uuid}` | `write` | `If-Match: "<current version>"` and a vCon body with that uuid | `200` with the new `ETag`, and a body of the vCon's [warnings](@/docs/storing-vcons.md#warnings) when it has any |
| `DELETE /vcons/{uuid}` | `delete` | | `204`, also when already deleted or purged |
| `GET /vcons/{uuid}/consent` | `read` | | `200` with the vCon's [consent record](#consent-records) as kept, revoked or expired or not; `404` when it has none |
| `PUT /vcons/{uuid}/consent` | `write` | a JSON record: `purposes`, `scope`, optional `expires_at` and `granted_by` | `200` with the record as kept; it replaces any record and clears a revocation |
| `DELETE /vcons/{uuid}/consent` | `write` | | `204`; the record stays, with `revoked_at` set; `404` when the vCon has none |
| `POST /vcons/{uuid}/erase-party` | `delete` | `If-Match: "<current version>"` and a JSON body: `party`, optional `"shared": "erase"`; see [erasing one party's data](#erasing-one-party-s-data) | `200` with the new `ETag` and the indices erased; `409` for a signed or encrypted vCon, a legal hold or a part another party shares, `412` for a tag that is not current |
| `POST /vcons/{uuid}/renew` | `write` | | `204`; the vCon's renewal time is now, see [renewing](#renewing-a-vcon); `404` for a uuid never stored, `410` for one deleted or expired |

Request media types: `application/vcon`, `application/vcon+gzip`,
`application/json`, or none. What is checked, and the refusals, are on
[storing vCons](@/docs/storing-vcons.md).

Typical refusals: [`conflict`](@/problems/conflict.md),
[`gone`](@/problems/gone.md), [`not-found`](@/problems/not-found.md),
[`immutable`](@/problems/immutable.md),
[`precondition-required`](@/problems/precondition-required.md),
[`precondition-failed`](@/problems/precondition-failed.md),
[`path-uuid-mismatch`](@/problems/path-uuid-mismatch.md),
[`bad-path-uuid`](@/problems/bad-path-uuid.md), the format refusals
(422), and, for a tenant whose `analysis_sources` setting is `require`,
[`analysis-unsourced`](@/problems/analysis-unsourced.md) (422), or, for a
tenant whose `voice_metadata` setting is `require`,
[`voice-unspecified`](@/problems/voice-unspecified.md) (422), or, for a
tenant whose `url_fetch` setting is `require`,
[`url-unfetched`](@/problems/url-unfetched.md) (422) and the rule
refusals of [files at a url](@/docs/storing-vcons.md#files-at-a-url), or,
for an [encrypted vCon](@/docs/glossary.md#encrypted-vcon) that the tenant's `encrypted_vcons` setting does not
store, [`encrypted-refused`](@/problems/encrypted-refused.md) (422), or,
for one the tenant's key in `[decryption]` does not open,
[`undecryptable`](@/problems/undecryptable.md) (422), or, on a server set to
`signatures.refuse_unsigned` (since 0.7.2),
[`unsigned`](@/problems/unsigned.md) (422).

An encrypted (JWE) vCon is filed by its `unprotected.uuid`. For a tenant
with a key in [`[decryption]`](@/docs/storing-vcons.md#encrypted-vcons), the
server opens it, checks its content and signature as it checks any vCon, and
stores it as it was sent; the rest of this paragraph is about a tenant with
none. It is then stored without being read. The server does not check its content, its lawful
basis or any consent recorded inside it: the sender answers for them, and
whoever decrypts the vCon must check them. It is refused while the
tenant's `analysis_sources`, `voice_metadata` or `url_fetch` is
`require`, or the server's `signatures.require` is `true`, unless the tenant has set
`encrypted_vcons` to `accept`; and always while that setting is `refuse`.
See [encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons).

```sh
# Replace, naming the version you read
etag=$(curl -s -o /dev/null -D - $URL/vcons/$UUID -H "Authorization: Bearer $KEY" | awk -F': ' 'tolower($1)=="etag"{print $2}' | tr -d '\r')
curl -X PUT $URL/vcons/$UUID \
  -H "Authorization: Bearer $KEY" -H "If-Match: $etag" \
  -H "Content-Type: application/vcon" --data-binary @call-v2.vcon
```

### Consent records

A vCon can have one [consent record](@/docs/glossary.md#consent-record): what it may be read for, kept by the
server beside the vCon and found by its uuid. It is not part of the vCon.
Setting, replacing or revoking it makes no version and changes no `ETag`,
and a purge removes it with the vCon. A backup of the catalog holds it;
[`export parquet`](@/docs/export-parquet.md) does not.

| Member | Meaning |
|---|---|
| `purposes` | Required. One to 16 distinct tokens of `a` to `z`, `0` to `9`, `_`, `.` and `-`, each 1 to 64 characters. |
| `scope` | Required. `summary`, the [masked view](#masked-view) only, or `full`. |
| `expires_at` | Optional. An RFC 3339 time in UTC, written with `Z` or `+00:00`; a leap second is refused. `null` is refused, not read as absent. |
| `granted_by` | Optional. Text of at most 256 characters, as its setter wrote it. The server never interprets it. |
| `revoked_at` | Set by the server when the record is revoked, and shown in the answers; a body that sends it is refused. |

`PUT` needs the `write` scope and replaces the whole record, a revoked one
too. `GET` needs `read` and shows the record as kept: it does not say
whether the record is in force. `DELETE` needs `write` and sets
`revoked_at` to the time of the call; revoking a record already revoked
keeps its first time. A body that is not a record, with a missing member,
an unknown one, a bad purpose, a bad time or a long `granted_by`, is
[`invalid-body`](@/problems/invalid-body.md) (422). A uuid never stored is
[`not-found`](@/problems/not-found.md) (404), and a deleted or purged one
is [`gone`](@/problems/gone.md) (410), for all three routes, so a record
of a deleted vCon cannot be read or changed before its purge removes it.
A vCon with no record is `404` on `GET` and `DELETE`.

Each call is recorded under its own action, a refused one too:
`consent_set`, `consent_read` and `consent_revoke`; the record's content is
not in the audit log. A tenant that has not turned on `consent_required`
reads a vCon the same with a record, with none and with a revoked or
expired one. One that has turned it on reads a vCon only as
[reading under consent](#reading-under-consent) says. On a PostgreSQL
catalog the record is sealed in the database; in a local catalog the whole
file is encrypted.

```sh
# Allow a summary read for support until the end of 2027; the log records consent_set
curl -X PUT $URL/vcons/$UUID/consent \
  -H "Authorization: Bearer $KEY" -H "Content-Type: application/json" \
  -d '{"purposes": ["support"], "scope": "summary", "expires_at": "2027-12-31T23:59:59Z", "granted_by": "ticket 4217"}'
# Withdraw it; the record stays with revoked_at set, and the log records consent_revoke
curl -X DELETE $URL/vcons/$UUID/consent -H "Authorization: Bearer $KEY"
```

### Reading under consent

The tenant's setting `consent_required` is off while unset; the tenant
administrator turns it on with `PUT /tenant/settings`
([tenant administration](@/docs/tenant-administration.md#change-settings)).
A change holds for the next request on the server that took it, and
on another server sharing the registry once the server has refreshed the
tenants' limits, which it does at most every 10 seconds. While it is on, `GET /vcons/{uuid}` needs the header `Purpose: <token>` in each of
its forms: the body as stored, `?view=masked` and `?reveal=<part>`. The
token is of the same kind as a purpose in a record: 1 to 64 characters of
`a` to `z`, `0` to `9`, `_`, `.` and `-`. A request is refused at the
first of these that holds:

| What holds | Answer |
|---|---|
| No `Purpose` header; or a header that is not one token, or sent twice (refused also while the setting is off) | [`purpose-required`](@/problems/purpose-required.md) (400) |
| The vCon has no record, its record is revoked, or its `expires_at` has come (at that time and after) | [`consent-required`](@/problems/consent-required.md) (403) |
| The record does not list the purpose | [`purpose-not-allowed`](@/problems/purpose-not-allowed.md) (403) |
| The record's `scope` is `summary` and the read is the body as stored or a `reveal` | [`consent-scope`](@/problems/consent-scope.md) (403) |

A `summary` record allows `?view=masked` alone. The record is judged by
its uuid before the vCon is looked up, so for a tenant that requires
consent a uuid with no vCon is `consent-required`, not `not-found`. A
refusal is recorded like any other refusal, under the action of the read
(`read`, `read_masked` or `reveal_<part>`) with the status it was answered
with. A read that names a purpose is recorded with it, allowed or refused
for the purpose or the consent,
as the member `purpose` of its record (a purpose that is not one token is
refused and recorded with none, and so is a read the key's scopes do not
allow and a refused MCP `vcon_get`); a read that names none carries none. See
[audit log records](@/docs/audit-log-records.md#what-a-record-states-about-a-read-and-a-store).

```sh
# With the record above, a masked read for support is answered; the log records read_masked
curl "$URL/vcons/$UUID?view=masked" \
  -H "Authorization: Bearer $KEY" -H "Purpose: support"
```

**What the rule covers, and what it does not.**

| Path | While `consent_required` is on |
|---|---|
| `GET /vcons/{uuid}`, with `view=masked` and with `reveal` | Needs a purpose and a record, as above. |
| MCP `vcon_get` | Takes the optional argument `purpose`, the same token the header takes, and is refused as the route is: `purpose-required` without one, then `consent-required`, `purpose-not-allowed` and, since the tool returns the whole vCon, `consent-scope` for a record of scope `summary`. A refusal is recorded as a `read`. No MCP tool sets, reads or revokes a consent record. |
| `GET /legal/vcons/{uuid}` and the other legal reads, MCP `legal_get` | Not asked for a purpose: a legal read is not a consent read; it needs the `legal` scope. |
| `GET /vcons`, MCP `vcon_list` | Since 0.7.3 they need a purpose, and are refused as `purpose-required` without one. The list holds only vCons whose record is in force and lists the purpose, of either scope, as for the masked view. |
| `POST /vcons/search`, MCP `vcon_search` | Since 0.7.3 they need a purpose too. A hit tells what was said, so only vCons whose record also has the scope `full` are searched. |
| The console and the terminal UI | They read through `GET /vcons/{uuid}` and `GET /vcons`. When a read or the list is refused as `purpose-required` they ask the operator for a purpose, keep it until the session ends, and read again with it in the `Purpose` header. The other three refusals are shown in words. Both can show the vCon's consent record, read with `GET /vcons/{uuid}/consent`. See [the console](@/docs/console.md#open-a-vcon-of-a-tenant-that-requires-consent) and [the terminal UI](@/docs/tui.md#read-under-consent). |
| `vcon-server export`, `backup` and the other commands of the data directory | Not asked: they are the operator's, not a key's. |

A list or a search does not name the vCons it leaves out: `scanned` does not
count them, no cursor names one, and a purpose that no record lists gives an
empty list.

One page of a list looks at about 50,000 vCons at most. After that it
ends early, with fewer than `limit` or with none, and a `next` to go on with.
So a page may be empty and still have a `next`: only a `next` of `null` is the
end. The `next` of an early end is sealed, and is good until the tenant's key is
[rotated](@/docs/operations.md#key-rotation): after that it is refused as
[`bad-query`](@/problems/bad-query.md), and the list begins again without
`cursor`.

The 400 of a list or a search without a purpose says in `detail`
where the purpose goes, and lists in `purposes` those that the consent records
in force of the tenant's newest 1,000 vCons name, at most 64.

The check reads the record, then the vCon is read. A record revoked
between the two does not stop the read already past the check.

### Renewing a vCon

`POST /vcons/{uuid}/renew` needs the `write` scope and no body, and answers
`204`. It sets the vCon's renewal time to now, so a tenant that sets
[`live_retention`](@/docs/retention-and-holds.md#expiry-of-live-vcons) has the
vCon expire one full period after now at the earliest. The renewal is
metadata beside the vCon, as a consent record is: it makes no version,
changes no `ETag` and no sealed body, and a purge removes it with the vCon. A
uuid never stored is [`not-found`](@/problems/not-found.md) (404); a deleted,
expired or purged one is [`gone`](@/problems/gone.md) (410). A tenant that has
not set `live_retention` can renew too; nothing expires for it. Each call is
recorded as `renew`, a refused one too. The sweep's expiry of a vCon is
recorded as `expire`, with the actor `sweep`.

```sh
# Keep a vCon for another period; the log records renew
curl -X POST $URL/vcons/$UUID/renew -H "Authorization: Bearer $KEY"
```

### Erasing one party's data

`POST /vcons/{uuid}/erase-party` needs the `delete` scope, an `If-Match`
that names the current version, and a body of one JSON object: `party`, the
index of the party in `parties`, and optionally `"shared": "erase"` and, since
0.7.3, `"subject": "erase"` and `"times": "coarse"`. It writes
a new version of the vCon in which that party's parts are a placeholder, and
in the same commit destroys every older version of the uuid with its data
key. The new version takes the replaced version's store time, so the vCon is
not renewed. [Per-party erasure](@/docs/per-party-erasure.md) says what is
erased and what is not.

```sh
# Erase party 0; the log records purge for each old version, then erase_party
curl -X POST $URL/vcons/$UUID/erase-party \
  -H "Authorization: Bearer $KEY" -H "If-Match: $ETAG" \
  -H "Content-Type: application/json" -d '{"party": 0}'
```

The answer is `200` with the new `ETag` and indices and counts only, never
content:

```json
{
  "version": "0f3c9a6e2b1d4e5f8a7b6c5d4e3f2a1b",
  "party": 0,
  "erased": {"dialog": [0, 1], "sessions": [], "events": [],
             "analysis": [], "attachments": [], "subject": false},
  "not_attributed": {"analysis": [2], "attachments": [], "subject": true},
  "external": [1],
  "versions_purged": 2
}
```

`external` lists erased dialogs that had a `url`: the server drops the link,
and the file stays where it is. `not_attributed` lists analyses and
attachments that name no dialog or party, which the server does not erase.
`sessions` and `events` are of a vCon of 0.5.0, and empty for one of 0.4.0:
the sessions that lost their `session_id`, and the events that were taken
out, by their indices in the version that was read.

The `subject` belongs to no party, so it stays, and `not_attributed.subject`
is `true`, unless the request says `"subject": "erase"`. With
`"times": "coarse"` each `start`, `time` and `created_at` of the party's parts
and of the vCon is cut to its day (`2026-10-23T14:07:31Z` becomes
`2026-10-23T00:00:00Z`), and each `duration` is rounded up to whole minutes.
A time that cannot be read is removed. A part that another party shares needs
`"shared": "erase"` for it. The `uuid` is the vCon's name and stays: one of
version 7 or 8 holds the time it was made. Each of the two that was done has a
record of its own beside `erase_party`: `erase_subject` and `coarsen_times`.

The vCon is erased by the rules of its own version, and the new version
keeps them: a vCon of 0.5.0 is marked
`"redacted_from": {"type": "party-erasure"}`, one of 0.4.0
`"redacted": {"type": "party-erasure"}`.

The refusals, each recorded as `erase_party`:
[`immutable`](@/problems/immutable.md) (409) for a signed or encrypted
vCon, [`under-hold`](@/problems/under-hold.md) (409) for a [legal hold](@/docs/glossary.md#legal-hold),
[`party-shared`](@/problems/party-shared.md) (409) when a dialog, session,
event, analysis or attachment the erasure would touch is shared with another party,
with the indices in the problem's `shared` member,
[`not-found`](@/problems/not-found.md) (404) for a uuid never stored,
[`party-not-found`](@/problems/party-not-found.md) (404),
[`erasure-unsupported`](@/problems/erasure-unsupported.md) (422) for a vCon
with an `amended` or `amended_from` member, one with a member name twice
where the erasure reads, or a body that is not one JSON object,
[`limit-reached`](@/problems/limit-reached.md) (503) while the tenant key
must be rotated, [`directory-full`](@/problems/directory-full.md) (507),
[`precondition-required`](@/problems/precondition-required.md)
(428) and [`precondition-failed`](@/problems/precondition-failed.md) (412),
[`invalid-body`](@/problems/invalid-body.md) (422), and
[`gone`](@/problems/gone.md) (410) for a deleted vCon. Since 0.7.5 an erasure
that fails is recorded too: [`damaged`](@/problems/damaged.md) (500) when the
stored vCon cannot be read, and [`internal`](@/problems/internal.md) (500) when
the storage fails. Erasing a party that
is already erased writes nothing and answers with the current version.
No MCP tool erases a party: that is for a person who sends an HTTP request.

### Listing

`GET /vcons` answers a page of the key's tenant's vCons as JSON. Deleted
vCons are left out. The order is newest first by when each uuid was first
stored; a replace, a delete or a restore does not move a vCon.

```json
{
  "next": "GOHD-NKkTRUBoH2owruD5bmiJ54NFrxG",
  "vcons": [
    {
      "stored_at": "2026-10-25T12:00:00.123456789Z",
      "updated_at": "2026-10-25T12:30:00Z",
      "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
      "version": "4f0c4b0a1d2e3f405162738495a6b7c8"
    }
  ]
}
```

- `stored_at` is when the uuid was first stored, `updated_at` when its
  current version was, and `version` is the current version's `ETag`
  without quotes. Times are RFC 3339 in UTC.
- `next` is the cursor of the next page, `null` on the last. Send it back
  unchanged as `cursor`.
- `limit` is 1 to 1000 vCons a page (default 100).
- `since` (inclusive) and `until` (exclusive) are RFC 3339 times that bound
  `stored_at`. Send the same bounds with every page. Percent-encode `:` and
  `+` in them.
- A parameter the route does not take, one given twice, or a bad value is
  [`bad-query`](@/problems/bad-query.md) (400).

Paging with a cursor returns each vCon that stays live while you page
exactly once, whatever is stored, replaced, deleted or restored meanwhile.

```sh
# Every vCon stored on 25 October 2026 (UTC), 500 a page
query="limit=500&since=2026-10-25T00%3A00%3A00Z&until=2026-10-26T00%3A00%3A00Z"
page=$(curl -s "$URL/vcons?$query" -H "Authorization: Bearer $KEY")
while :; do
  echo "$page" | jq -r '.vcons[].uuid'
  next=$(echo "$page" | jq -r '.next // empty')
  [ -n "$next" ] || break
  page=$(curl -s "$URL/vcons?$query&cursor=$next" -H "Authorization: Bearer $KEY")
done
```

### Searching

`POST /vcons/search` finds the key's tenant's live vCons, first stored in a
time window, whose parties, subject, dialog or analysis hold a text. It is
off until `search.enabled` turns it on (see
[configuration](@/docs/configuration.md)). The server decrypts each vCon of
the window in memory and keeps no index. The answer names each hit and how
many text fields of each part matched, never the text:

```json
{
  "hits": [
    {
      "parts": {"dialog": 1},
      "stored_at": "2026-11-24T12:00:00Z",
      "updated_at": "2026-11-24T12:00:00Z",
      "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc90",
      "version": "4f0c4b0a1d2e3f405162738495a6b7c8"
    }
  ],
  "scanned": 1,
  "skipped": {"encrypted": 0, "too_large": 0, "not_json": 0},
  "unreadable": [],
  "changed": 0,
  "stopped": "end",
  "next": null,
  "window": {"since": "2026-11-24T00:00:00Z", "until": "2026-11-25T00:00:00Z"}
}
```

- The body is JSON of at most 4096 bytes, so the text is in no URL or access
  log. Its fields, the bounds and what is matched are on
  [search vCon text](@/docs/search-text.md).
- `stopped` is `end` when the window holds no more vCons, else `scan`,
  `hits`, `bytes` or `time`, with `next`: send the same body again with
  `cursor` set to it.
- `unreadable` names a live vCon whose object did not open; `changed` counts
  hits dropped because the vCon was replaced or deleted during the search.
- Each search is recorded as `search`, and each hit as `search_hit`, before
  the answer is sent.
- Refusals: [`bad-query`](@/problems/bad-query.md) (400),
  [`forbidden`](@/problems/forbidden.md) (403, also for an operator key),
  [`unsupported-media-type`](@/problems/unsupported-media-type.md) (415, for a
  `POST` whose `Content-Type` is not `application/json`),
  [`search-limited`](@/problems/search-limited.md) (429, with
  `Retry-After`), [`search-busy`](@/problems/search-busy.md) (503).

## Reveals

The `reveal` parameter is new in 0.4.3: release 0.4.2 passes the query
over and records each of these reads as `read` or `legal_read`.

The three routes that read a vCon, `GET /vcons/{uuid}`,
`GET /legal/vcons/{uuid}` and `GET /legal/vcons/{uuid}/versions/{version}`,
take one optional query parameter, `reveal`, for a client that shows a vCon
masked and reads it again when a person chooses to see a part of it:

```sh
# Read the vCon to show its parties; the log records reveal_parties
curl -s "$URL/vcons/$UUID?reveal=parties" -H "Authorization: Bearer $KEY"
```

| `reveal` | The audit log records | On a legal route |
|---|---|---|
| not given | `read` | `legal_read` |
| `parties` | `reveal_parties` | `legal_reveal_parties` |
| `subject` | `reveal_subject` | `legal_reveal_subject` |
| `dialog` | `reveal_dialog` | `legal_reveal_dialog` |
| `analysis` | `reveal_analysis` | `legal_reveal_analysis` |
| `links` | `reveal_links` | `legal_reveal_links` |
| `all` | `reveal_all` | `legal_reveal_all` |
| `audio` | `reveal_audio` | `legal_reveal_audio` |

The answer is the same with and without the parameter: the whole vCon, as
stored, with the same headers. The parameter needs no scope of its own and
lets a key read nothing it could not read without it. It only names, in
the [audit log](@/docs/audit-logs.md#reveals), the part the client is about
to show. A refused reveal (403, 404, 410) is recorded under its reveal
action too.

`reveal` must be the only parameter and be given once, with one of the seven
values, in lower case. Anything else is
[`bad-query`](@/problems/bad-query.md) (400): no vCon is sent, and the
refusal is recorded as a `read` or a `legal_read`. A query that names
neither `reveal` nor `view` is passed over, as it always was on these routes.

## Masked view

The `view` parameter is new in 0.4.7: release 0.4.6 and earlier pass
the query over, answer the whole vCon and record the read as `read`.

`GET /vcons/{uuid}?view=masked` answers what the vCon holds without any
name, subject, full number, address or content, so a client can show a vCon
before a person reveals a part of it. The [terminal UI](@/docs/tui.md)
and, from 0.4.8 on, the [console](@/docs/console.md) open a vCon this way.
The answer is `200` with `Content-Type` `application/json`, the same `ETag`
as the plain read, and this body:

```json
{
  "form": "unsigned",
  "created": "2026-11-10 09:15:00 UTC+00:00",
  "subject": "present, hidden",
  "parties": ["Party 1: number ending 0142; name hidden", "Party 2: address at example.com; name hidden"],
  "dialogs": 1,
  "dialog": ["Dialog 1: recording, 2026-11-10 09:15:05 UTC+00:00, 95 s, parties 1, 2; content hidden"],
  "seconds": 95,
  "attachments": 0,
  "analyses": 1,
  "links": 0,
  "signature": null,
  "recordings": [{"dialog": 1, "type": "audio/wav"}],
  "sessions": 1,
  "session": ["Session 1: 2026-11-10 09:15:05 UTC+00:00, no length, parties 1, 2; dialog 1"],
  "events": 0,
  "event": []
}
```

The last four fields are sent from release 0.5.0: release 0.4.27 does not send
them. An event's line reads
`Event 1: join, 2026-11-10 09:15:06 UTC+00:00; session 1; party 2`.

| Field | Holds |
|---|---|
| `form` | `unsigned`, `signed (JWS)`, `encrypted (JWE)`, `not JSON` or `not a JSON object`; a signed vCon's payload is read, an encrypted one is not |
| `created`, and the start in each `dialog` line | the time in UTC, shown only when it is an RFC 3339 date-time; otherwise empty, or `no start` |
| `subject` | `present, hidden`, `none`, or `not readable` |
| `parties` | for each party: the last four digits of a number of at least 8 digits, the domain of an address, and `name hidden` when it has a name. In a vCon of 0.5.0, a number, an address or a name that holds a reference to a redacted string is `number redacted`, `address redacted` or `name redacted`, with no part of it shown |
| `dialogs`, `dialog`, `seconds` | how many dialogs, one line for each (type, start, length, parties, whether it has content), and the sum of their lengths. The type is `recording`, `text`, `incomplete` or, in a vCon of 0.4.0, `transfer`; any other is `other type`. The empty Dialog Object of a vCon of 0.5.0 is `Dialog N: empty` |
| `attachments`, `analyses`, `links` | how many of each; a link is a `url` in the dialog, attachments or analysis |
| `signature` | a signed vCon's `alg`, `kid` and `x5t`, each from the first signature's protected header or else its `header`, and empty when neither holds it; `null` otherwise |
| `sessions`, `session` | for a vCon that says `"vcon": "0.5.0"`: how many Session Objects it has, and one line for each: start, length, parties, dialogs, then the originator, the sessions it refers to with each relation, and `session id hidden` when it has a `session_id`. A relation the draft does not define is `other type`. No `session_id` and no `description` is shown. `sessions` is `null` and `session` is empty for any other vCon |
| `events`, `event` | for a vCon of 0.5.0: how many Event Objects it has, and one line for each: type, time, then the sessions, the party, the dialog, the channel (counted from one), the contributors, `button hidden` for a key event, and the parties and sessions of a transfer. A type the draft does not define is `other type`. No `button` is shown. `events` is `null` and `event` is empty for any other vCon |
| `recordings` | the dialogs that hold, inside the vCon, a recording the [console plays](@/docs/console.md#play-a-recording): each dialog's number, counted from one, and the type it plays as (`audio/wav`, `audio/mpeg`, `audio/ogg` or `audio/opus`); new in 0.4.8, absent from 0.4.7's answer |

A dialog is listed in `recordings` when its `body` is text encoded as
`base64url` or `base64`, its `mediatype` (or, without one, `mimetype`)
names a type in the console's table without its case or parameters, and
the body is at most 104,857,600 bytes. The list is read without decoding
any body, and holds nothing of the vCon's text.

The view needs the `read` scope, as the plain read does, and is recorded
as `read_masked` in the [audit log](@/docs/audit-logs.md#reveals). A
refused view (403, 404, 410) is recorded as `read_masked` too. `view` must be
the only parameter and be given once, with the value `masked`: any other
value, or `view` beside `reveal`, is
[`bad-query`](@/problems/bad-query.md) (400), recorded as `read` or
`legal_read`, and no vCon is sent.

```sh
# The masked view; the log records read_masked
curl -s "$URL/vcons/$UUID?view=masked" -H "Authorization: Bearer $KEY"
```

From 0.4.8 on, the two legal reads take `view=masked` too:
`GET /legal/vcons/{uuid}?view=masked` and
`GET /legal/vcons/{uuid}/versions/{version}?view=masked` answer the [masked
view](@/docs/glossary.md#masked-view) of the version they read, with its `ETag` and `Vcon-State`. They need
the `legal` scope, and each is recorded as `legal_read_masked`, a refused
one (403, 404, 410) too. Release 0.4.7 refuses `view` on the legal routes
as `bad-query`.

```sh
# The masked view of the current or last kept version; the log records legal_read_masked
curl -s -i "$URL/legal/vcons/$UUID?view=masked" -H "Authorization: Bearer $LEGAL_KEY"
```

## The signature of a stored vCon

From release 0.7.0 the answer to a store or a replace of a [signed vCon](@/docs/glossary.md#signed-vcon) has
the header `Vcon-Signature`: the algorithm the signature names, then, when
the server [checks signatures](@/docs/configuration.md#signed-vcons), what
the check found:

```text
Vcon-Signature: ML-DSA-65;check=verified
```

`check` is `verified` when a trusted key made the signature and `unverified`
when none did; without it nothing was checked. An algorithm the server does
not check is `other`. When a vCon has more than one signature, it is the one
that verified, or the first. The MCP tools give the same in the member
`signature`: `{"alg": "ML-DSA-65", "check": "verified"}`.

## Legal

All need the `legal` scope. See [retention and legal holds](@/docs/retention-and-holds.md).

| Route | Answers |
|---|---|
| `POST /legal/person-find` | `200`: where a person is; see [find a person](#find-a-person) |
| `GET /legal/vcons/{uuid}` | `200`: the current version, or the latest kept version of a deleted uuid, with `ETag` and `Vcon-State: live` or `deleted`; with `view=masked`, its [masked view](#masked-view) |
| `GET /legal/vcons/{uuid}/versions` | `200`: JSON array, oldest first, of `{"version", "stored_at", "hidden_at", "current"}` |
| `GET /legal/vcons/{uuid}/versions/{version}` | `200`: that kept version, as stored, with `ETag` and `Vcon-State`; with `view=masked`, its [masked view](#masked-view) |
| `POST /legal/vcons/{uuid}/restore` | `200` with the restored version's `ETag`; [`not-deleted`](@/problems/not-deleted.md) if it is live |
| `PUT /legal/vcons/{uuid}/hold` | `204`: the uuid is held |
| `DELETE /legal/vcons/{uuid}/hold` | `204`: the hold is released |

A malformed version id is [`bad-path-version`](@/problems/bad-path-version.md)
(400); a purged uuid is [`gone`](@/problems/gone.md) (410).

`GET /legal/vcons/{uuid}` and `GET /legal/vcons/{uuid}/versions/{version}`
take the optional `reveal` parameter; see [reveals](#reveals).

### Find a person

`POST /legal/person-find` looks for a person in every version the tenant keeps: live, replaced
or deleted, also where consent was withdrawn. It finds their numbers, addresses, names and DIDs in
the parties, the texts, the transcripts and the attachments, and counts what it cannot read. It is for a person who asks what you hold, or asks
you to erase it. It changes nothing. [`vcon-client person find`](@/docs/vcon-client.md#find-a-person)
makes all the calls for you.

```json
{"person": {"tel": ["+15555550101"], "mailto": ["caller@example.com"], "country": "1"}}
```

`person` has one or more of the lists `tel`, `mailto`, `sip`, `name` and `did`, 100 entries at
most together. `country` is the country code of numbers that are written without one: every such
number, asked or stored, is then read as one of that country.

One call looks at 10,000 versions at most, or for about 10 seconds. While `next` in the answer is
not `null`, send the same person again with `"after": "<next>"`. Only then have you seen all.
What is stored meanwhile comes at the end, and is looked into too, unless the clock of the server
was set back. `next` is of this person alone. A version can be listed twice when a party of its
vCon was erased meanwhile.

| `match` | Means |
|---|---|
| `certain` | The same address, or the same number, however it is written: `+1 555 555 0101`, `001-555-555-0101` and `sip:+15555550101@pbx.example.com` are one. One side at least has the country code. With `country`, `(555) 555-0101` too. |
| `possible` | Look yourself, since it can be another person: a number without its country code, also when both sides have the same digits; an extension; the same name; a SIP user at another host. |
| `mentioned` | No party matches, but the subject, a text, a transcript or an attachment names the person. |

Each entry of `found` is one version:

| Member | Means |
|---|---|
| `uuid`, `version`, `stored_at` | Which one it is, and when it was stored. |
| `state` | `live`: what a read returns. `old`: it was replaced. `deleted`: its vCon is deleted. |
| `form` | `unsigned` or `signed`. |
| `held` | `true`: a [legal hold](@/docs/retention-and-holds.md#legal-holds) keeps it. |
| `match` | The surest match in it. |
| `parties` | The parties that match, 100 at most. `party` is the place in `parties`, and `by` names the members it was found by; `other` is any member but `tel`, `mailto`, `sip`, `name` and `did`. |
| `more_parties` | How many more parties match. |
| `mentioned` | The other parts that name the person: their places in `dialog`, `analysis` and the like, or `true` for another member. |
| `not_attributed` | Those of them in `analysis` and `attachments` that belong to no party, dialog or session. **Look at them yourself:** `erase-party` leaves them as they are. |

A party of a live version has `erase`: whether [`erase-party`](@/docs/erase-party.md) would take it
out (`ready`), or what is in the way (`shared`, `signed`, `held`, `unsupported`). `unknown` means
that there was no time to find out. No answer holds the number, the address or the name.

What was not searched is said beside `found`:

| Member | Means |
|---|---|
| `not_looked_into` | Each version that could not be read, by the reason: `encrypted`, `too_large`, `damaged`, `not_a_vcon`, or `changed` for one that was rewritten twice during the call. |
| `recordings_without_text` | Recordings and other sound with no transcript. |
| `files` | Parts that are no text that can be read: pictures, encrypted parts, and mail with a part in code. |
| `elsewhere` | Parts that are held at a `url`. |

A search of many calls keeps its turn from its first call to its last. One tenant has one turn, and
a server two. Another search is refused meanwhile with
[`search-busy`](@/problems/search-busy.md) (503). A turn ends 10 seconds after a call that no other
follows.

## Admin

All need an operator key (scope `admin`), but
[`GET /admin/inventory`](#inventory), since 0.6.2, which needs the
`inventory` scope instead. A tenant key gets
[`forbidden`](@/problems/forbidden.md). Bodies are JSON objects, and a member
a route does not take is refused with
[`invalid-body`](@/problems/invalid-body.md) (422), so a misspelled member never
goes unnoticed.

| Route | Takes | Answers |
|---|---|---|
| `POST /admin/tenants` | `{"name": "acme", "retention": "10y"}`; `retention` optional, `null` for the server default | `201` `{"id"}` |
| `GET /admin/tenants` | | `200` `[{"id", "name", "retention", "metadata"}]` by name; `retention` `null` means the server default |
| `PATCH /admin/tenants/{id}` | `{"retention": "90d"}` or `{"retention": null}`; the member is required | `200` `{"id", "retention"}` |
| `PUT /admin/tenants/{id}/metadata` | `{"metadata": "counts"}`: `none`, `counts` or `full` (see [export to Parquet](@/docs/export-parquet.md#choose-the-metadata-level)) | `200` `{"id", "metadata"}` |
| `PUT /admin/tenants/{id}/limits` | the tenant's own limits to change, of `rate`, `rate_burst`, `key_rate`, `key_burst`, `bytes` and `vcons`: a number, `"none"` for no limit (not for a burst), or `null` for the server's value, such as `{"rate": 10, "bytes": "none"}`; a member left out keeps its value (see [tenant limits](@/docs/tenant-limits.md#set-one-tenant-s-own-limits)) | `200` `{"id", "limits"}`, each limit `{"value", "source"}` |
| `GET /admin/tenants/{id}/limits` | | `200` `{"id", "limits", "usage"}`; `usage` is `{"bytes", "versions", "vcons"}` |
| `DELETE /admin/tenants/{id}` | optional `?force=true` (or `force=false`) | `204` |
| `POST /admin/tenants/{id}/keys` | `{"scopes": ["write", "read"], "label": "producer-1"}`; the label, since 0.7.0, 1 to 128 characters, with no control character and no space at either end; optional `"expires_in_days"` (1 to 365; 90 when absent) or `"no_expiry": true`, else `422` [`bad-expiry`](@/problems/bad-expiry.md) | `201` `{"id", "token", "expires_at"}` with `Cache-Control: no-store` |
| `GET /admin/tenants/{id}/keys` | | `200` `[{"id", "tenant", "scopes", "label", "created_at", "revoked_at", "expires_at", "last_used_at"}]`, oldest first; never a token |
| `DELETE /admin/keys/{id}` | | `204`, also when already revoked |

Refusals: [`unknown-tenant`](@/problems/unknown-tenant.md),
[`name-taken`](@/problems/name-taken.md), [`holds-vcons`](@/problems/holds-vcons.md),
[`under-hold`](@/problems/under-hold.md), [`bad-scopes`](@/problems/bad-scopes.md),
[`bad-query`](@/problems/bad-query.md), [`unknown-key`](@/problems/unknown-key.md),
[`master-key-limit`](@/problems/master-key-limit.md).

A tenant name is 1 to 128 characters, with no control characters and no
space at either end. A tenant key's scopes are one or more of `write`,
`read`, `delete`, `legal`, `audit` and `tenant_admin`, each named once; see
[roles and scopes](@/docs/roles-and-scopes.md).

## Tenant administration

All need a key of a tenant that holds the scope `tenant_admin`, and each
works in that key's tenant: no route takes a tenant's id. An operator key
and a tenant key without the scope get
[`forbidden`](@/problems/forbidden.md). See
[administer a tenant with a key](@/docs/tenant-administration.md).

| Route | Takes | Answers |
|---|---|---|
| `GET /tenant/settings` | | `200` an object of every setting: `masking.<role>` for the six tenant roles (`true` or `false`), `session.idle_seconds` and `session.absolute_seconds`, `consent_required` (`true` or `false`), `analysis_sources` (`"off"` or `"require"`), `live_retention` (`"off"` or a period such as `"90d"`), `voice_metadata` (`"off"` or `"require"`), `encrypted_vcons` (`"auto"`, `"accept"` or `"refuse"`), `unversioned_vcons` and `unlisted_members` (`"refuse"` or `"accept"`), and `url_fetch` (`"off"` or `"require"`) |
| `PUT /tenant/settings` | an object of the settings to change, each with its new value or `null` for its default, such as `{"masking.legal": false, "session.idle_seconds": 300}` | `200` every setting after the change |
| `GET /tenant/usage` | | `200` `{"usage", "limits"}`: the tenant's bytes, versions and vCons, and each limit in force on it as `{"value", "source"}`; a tenant cannot change its limits |
| `POST /tenant/keys` | `{"scopes": ["read"], "label": "reports"}`; the label as for the admin route; scopes within the tenant's role cap, never `tenant_admin`; optional `"expires_in_days"` (1 to 365; 90 when absent) or `"no_expiry": true`, else `422` [`bad-expiry`](@/problems/bad-expiry.md) | `201` `{"id", "token", "expires_at"}` with `Cache-Control: no-store` |
| `GET /tenant/keys` | | `200` `[{"id", "tenant", "scopes", "label", "created_at", "revoked_at", "expires_at", "last_used_at"}]`, oldest first; never a token |
| `DELETE /tenant/keys/{id}` | | `204`, also when already revoked; a key of another tenant is `404` |
| `GET /tenant/memberships` | | `200` `[{"user", "label", "roles", "scopes", "granted_at"}]`, oldest first |

Refusals: [`bad-setting`](@/problems/bad-setting.md),
[`bad-scopes`](@/problems/bad-scopes.md),
[`invalid-body`](@/problems/invalid-body.md),
[`unknown-key`](@/problems/unknown-key.md).

## Sessions

These two routes take a session's cookie, `__Host-vcs_session`, and no
key. A listener serves them once its public origin is configured; see
[set a listener's public origin for sessions](@/docs/session-origin.md).
No sign-in method starts a session yet.

| Route | Takes | Answers |
|---|---|---|
| `GET /session` | the cookie and `Sec-Fetch-Site: same-origin`; an `Origin` header, when sent, equal to the listener's public origin | `200` `{"user", "tenant", "scopes", "amr", "created_at", "last_seen_at", "idle_expires_at", "expires_at", "csrf_token"}` with `Cache-Control: no-store`; `tenant` is `null` for an operator's session |
| `POST /session/logout` | the cookie, an `Origin` header equal to the listener's public origin, and the session's `csrf_token` in `X-CSRF-Token`; the body is not read | `204` with a `Set-Cookie` header that removes the cookie |

Refusals: [`no-session`](@/problems/no-session.md) (401, with
`WWW-Authenticate: Session`), [`bad-origin`](@/problems/bad-origin.md),
[`bad-csrf`](@/problems/bad-csrf.md),
[`wrong-listener`](@/problems/wrong-listener.md) for a session of the
other plane, and [`key-and-session`](@/problems/key-and-session.md).

A request that carries both an `Authorization` header and the session
cookie is refused with `key-and-session` (400) on every route of this
page. The routes above this section take a key and no session: a request
with the cookie alone is `401` [`unauthorized`](@/problems/unauthorized.md)
on them.

## Audit logs

| Route | Scope | Answers |
|---|---|---|
| `GET /audit` | `audit` (a tenant key) | `200`: the key's tenant log |
| `GET /admin/audit` | `admin` (an operator key) | `200`: the admin log |

Both answer `Content-Type: application/jsonl`: one record a line, oldest
first, exactly the lines `vcon-server audit export` writes for the same
records (see [audit log records](@/docs/audit-log-records.md#a-record)).

- `after` is a `seq`: the page starts after it (default `0`, the start).
- `limit` is 1 to 10000 records a page (default 1000).
- A page shorter than `limit` reaches the end of the log. Ask for the next
  page with `after` set to the last `seq` you read.
- Each read is itself recorded, as `audit_read`, in the log it read, after
  the page is read; so the next page starts with it.
- A parameter the routes do not take, one given twice, or a bad value is
  [`bad-query`](@/problems/bad-query.md) (400).

```sh
# Copy a tenant's log, 1000 records a page, resuming from the last seq read
after=0
while :; do
  page=$(curl -s "$URL/audit?after=$after" -H "Authorization: Bearer $KEY")
  [ -n "$page" ] || break
  printf '%s\n' "$page" >> audit.jsonl
  [ "$(printf '%s\n' "$page" | wc -l)" -lt 1000 ] && break
  after=$(printf '%s\n' "$page" | tail -n 1 | jq .seq)
done
```

### Checkpoints and signing keys

| Route | Scope | Answers |
|---|---|---|
| `GET /audit/checkpoints` | `audit` (a tenant key) | `200`: the signed checkpoints of the key's tenant log |
| `GET /audit/checkpoint-keys` | `audit` (a tenant key) | `200`: the public keys that sign them |
| `GET /admin/audit/checkpoints` | `admin` (an operator key) | `200`: the signed checkpoints of the admin log |
| `GET /admin/audit/checkpoint-keys` | `admin` (an operator key) | `200`: the public keys that sign them |

Each answers `Content-Type: application/jsonl`, oldest first. The server
makes a checkpoint of each log that has new records every
`audit.checkpoint_interval` (see [configuration](@/docs/configuration.md)),
the first one that interval after it starts.

- A checkpoint line holds `n` (the records it covers), `at`, `key_id`,
  `payload` and `signature` (hex), and `frontier` (the subtree roots, hex).
  `server` is the first server checkpoint that covers it: its `n`,
  `payload`, `signature` and `key_id`, and the RFC 9162 inclusion proof of
  the log's leaf (`index`, `size`, `proof`); it is `null` until a server
  checkpoint covers it.
- A key line holds `ordinal` (0 for the log's first key), `key_id`, `alg`
  (`ed25519`, or from 0.7.0 `ML-DSA-44`, `ML-DSA-65` or `ML-DSA-87`) and
  `public` (hex).
- On the checkpoint routes, `after` is a number of records: only
  checkpoints that cover more are served (default `0`, every one), from
  0 to 9223372036854775807. The key routes take no parameter. A
  parameter a route does not take, one given twice, or a bad value
  (a larger `after` among them) is
  [`bad-query`](@/problems/bad-query.md) (400).
- These reads are not recorded: they serve hashes and public keys, and a
  record of each read would make the next checkpoint of a log no one
  writes to.

## Your key

| Route | Scope | Answers |
|---|---|---|
| `GET /key` | any valid key | `200` `{"id", "tenant", "scopes"}` of the key that sent the request, with `Cache-Control: no-store`; `tenant` is `null` for an operator key |

A client, such as the [console](@/docs/console.md), uses it to learn what its
key may do. Each request is recorded as `key_info`, in the key's tenant log,
or the admin log for an operator key. A key whose tenant is being removed,
or whose tenant's log cannot be opened, gets
[`unavailable`](@/problems/unavailable.md) (503), or
[`audit-rolled-back`](@/problems/audit-rolled-back.md) (503) when its
catalog was put back from an older copy.

```sh
curl $URL/key -H "Authorization: Bearer $KEY"
```

## Health and description

| Route | Scope | Answers |
|---|---|---|
| `GET /openapi.json` | any valid key | `200`: this API's OpenAPI description, `application/json`; recorded as `openapi` |
| `GET /health` | any valid key | `200` `{"status": "ok"}` when `server.sqlite` answers; [`unavailable`](@/problems/unavailable.md) (503) otherwise, and for a key whose tenant is being removed |

Health requests are counted in the audit log, one record per key, status and
minute. A health check that cannot be counted is answered as unhealthy.

## Metrics

| Route | Scope | Answers |
|---|---|---|
| `GET /metrics` | `metrics` (an operator key) | `200`: the metrics below in Prometheus's text format, `text/plain; version=0.0.4; charset=utf-8` |

| Metric | Type | Label | Counts |
|---|---|---|---|
| `vcon_erase_party_total` | counter | `outcome` | the answers of `POST /vcons/{uuid}/erase-party` to a key that may delete, by this server process since it started: `done`, always present, or the problem type of a refusal, such as `party-not-found`, `party-shared`, `under-hold` or `precondition-failed`; a request with no valid key, or a key without `delete`, is not counted |
| `vcon_encrypted_vcons_total` | counter | `outcome` | [encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons), which the server cannot read, by this server process since it started; the four outcomes are always present: `stored_unchecked` (stored as received, with no check of its content, lawful basis or consent), `refused` (by the tenant's `encrypted_vcons`), `search_skipped` (passed over by a search) and `masked_view_unread` (a masked view that shows the form alone) |
| `vcon_purges_total` | counter | `tenant` | the purges the tenant's audit log records: the purge sweep's, a delete's under a period of `0d`, and each version an erasure destroys |
| `vcon_purges_rotated_total` | counter | `tenant` | those made before the tenant key's last rotation, which destroyed their copies |
| `vcon_purges_awaiting_rotation` | gauge | `tenant` | those made since, whose copies stay readable on backups until the next `rekey tenant`: the `purges_awaiting_rotation` of [`check`](@/docs/command-line.md) |
| `vcon_tenant_key_wraps` | gauge | `tenant` | the wraps counted against the tenant key, reserved ones included: from 2147483648 (2^31) the key needs rotating with `rekey tenant`, and at 4294967296 (2^32) its writes are refused |
| `vcon_metrics_tenants_unread` | gauge | | the tenants whose catalog the reading could not open or read, such as one being removed, which have no purge lines |
| `vcon_master_key_wraps` | gauge | | the wraps counted against the master key: from 2^31 it needs rotating with `rekey master`, and at 2^32 tenant creations and rotations are refused |
| `vcon_keys_past_wrap_warning` | gauge | | the tenant keys and the master key with 2^31 or more wraps counted ([Operations](@/docs/operations.md#key-rotation)) |
| `vcon_keys_expiring_soon` | gauge | | the access keys, tenants' and operators', not revoked, that expire within the configured warning period and are still taken: 14 days in 0.6.1; since 0.6.2 `keys.expiry_warning_days`, 31 days by default ([Operations](@/docs/operations.md#key-expiry)); since 0.6.1: release 0.6.0 does not send it |
| `vcon_tls_unapproved_last_use_timestamp_seconds` | gauge | `direction`, `algorithm` | since release 0.6.6: when a TLS connection last used an algorithm that `tls.profile = "approved"` does not offer (`X25519` alone or `ChaCha20-Poly1305`), in seconds since 1970, by this server process since it started; `direction` is `inbound` for a client of a listener and `outbound` for a server this one connects to; no line while there is none. The server's log names the peers. See [the coming default](@/docs/post-quantum-tls.md#the-coming-default) |
| `vcon_catalog_lock_losses_total` | counter | | from release 0.7.6, with the [catalogs in PostgreSQL](@/docs/postgres-catalog.md#commands-beside-a-server-and-alone) only: how many times this server process lost its lock on the database since it started, such as by a restart or a failover. Without the lock every request is refused, this one included |

A tenant is labeled by its id, as `vcon-server tenant list` prints it. No
metric holds a uuid, a party or any content of a vCon.

- **The key.** An operator key that holds `metrics` holds nothing else.
  It reaches this route and the routes any valid key reaches
  (`GET /health`, `GET /key`, `GET /openapi.json`, and `POST /mcp`, which
  lists it no tool): no `/admin/` route and no vCon. It is made
  on the server's host only, with
  `vcon-server key create --operator --scope metrics --label <label>`. A
  key without the scope, an `admin` key and every tenant key included, gets
  [`forbidden`](@/problems/forbidden.md) (403). On a server with an
  [operator listener](@/docs/operator-listener.md), the route is served
  there.
- **Where each count comes from.** The erasure counts and the counts of
  encrypted vCons are the process's:
  they start at 0 when it starts, and each server sharing a catalog counts
  its own. The purge counts are read from each tenant's catalog, as `check`
  reads them, so every server answers the same and a restart or a
  `rekey tenant`, which runs with no server, changes nothing but the
  counts. The reading opens every tenant's catalog, so the server keeps it
  for 60 seconds: scrapes within a minute of a reading answer the purge
  counts it read.
- **The audit log.** A scraper asks every few seconds, and a record of each
  scrape would fill the admin log, so scrapes are not recorded one by one.
  Each answer is [counted](@/docs/audit-logs.md#counted-records) instead,
  as action `metrics`: one record per key, status and minute, in the admin
  log, or a tenant key's refusal in its tenant's log. An answer that cannot
  be counted is [`audit-failed`](@/problems/audit-failed.md) (503).

```sh
# Each tenant's purges that wait for a key rotation
curl $URL/metrics -H "Authorization: Bearer $METRICS_KEY" \
  | grep '^vcon_purges_awaiting_rotation'
```

## Inventory

Since 0.6.2, in a build with the cargo feature `fleet` (the release
binaries have it), and only when the configuration says
`fleet.inventory = true`: what an operator of several servers needs to
know of this one. Without both, the path is one no route serves (404
[`no-route`](@/problems/no-route.md)), and no key is read. The how-to is
[read several servers as a fleet](@/docs/fleet.md).

| Route | Scope | Answers |
|---|---|---|
| `GET /admin/inventory` | `inventory` (an operator key) | `200`: one JSON object, `schema_version` 1, below |

- **The key.** An operator key that holds `inventory` holds nothing else.
  It reaches this route and the routes any valid key reaches
  (`GET /health`, `GET /key`, `GET /openapi.json`, and `POST /mcp`, which
  lists it no tool): no other `/admin/` route, no metrics and no vCon. It
  is made on the server's host only, with
  `vcon-server key create --operator --scope inventory --label <label>`.
  Every other key, `admin` and `metrics` keys included, gets
  [`forbidden`](@/problems/forbidden.md) (403). On a server with an
  [operator listener](@/docs/operator-listener.md), the route is served
  there only: on the tenant listener it is a path no route serves.
- **A claim.** Every value is the server's own report of itself, and the
  object says so (`"self_reported": true`). Each text a server supplies is
  at most 256 bytes, with each control character replaced by U+FFFD.
- **What it never holds:** a tenant's name, a key's label, a token or its
  digest, a uuid, a key's bytes or any content of a vCon. Tenants and keys
  are named by their ids.
- **Where each block comes from.** Each block has `source`: `"live"`, read
  for this answer or at the server's start (the facts of the process, the
  configuration and the certificates); or `"cached"`, with `read_at`,
  from a reading of the registry and every tenant's catalog that the server
  keeps for 60 seconds, as it keeps the purge counts of
  [`GET /metrics`](#metrics). A value that could not be read is
  `"source": "unavailable"` with a `reason`.
- **The audit log.** Each answer is
  [counted](@/docs/audit-logs.md#counted-records) as action `inventory`:
  one record per key, status and minute, in the admin log, or a tenant
  key's refusal in its tenant's log. An answer that cannot be counted is
  [`audit-failed`](@/problems/audit-failed.md) (503); a registry that
  cannot be read is [`unavailable`](@/problems/unavailable.md) (503).
- **Compatibility.** A field may be added to `schema_version` 1, and a
  reader ignores the fields it does not know. Only a removed field, or one
  whose type or meaning changes, makes a new version.
- **Not reported yet.** The inventory does not report a digest of the
  configuration as it takes effect (only `file_sha256`, of the file's
  bytes), the admin log's head as of the answer (only as the newest
  checkpoint covers it) and how far checkpoints lag behind it, the
  holders of the sweep, pack and checkpoint leases on a PostgreSQL
  database, or the counts of refused keys and rate-limited requests.
  The [roadmap](@/docs/roadmap.md#planned-with-no-target-month) lists
  them.

| Block | Members |
|---|---|
| top level | `product` (`"vcon-server"`), `schema_version` (`1`), `self_reported` (`true`) |
| `identity` | `instance_id`: the server's random id, made by its first start with the inventory on, in `instance.id` in `data_dir` (mode 0600); `archive_id`: the installation's id, the same for every server on one PostgreSQL database, and the one each audit checkpoint names; `hostname`; `role` (`"primary"`); `fleet_group` (`fleet.group`, or `null`) |
| `clock` | `sent_at`: the server's clock when it answered |
| `build` | `version`; `commit` (the commit a release binary was built from, or `null` for another build); `target` (the processor and the operating system); `features` (the cargo features built in); `binary_sha256` (of the running binary's file); `signature` (`"unverified"`: the server does not vouch for its own binary) |
| `process` | `started_at`, `uptime_secs`, `pid`, `memory_locked` (`true`) and `core_dumps` (`false`): a server runs only with its memory locked and core dumps off; `stderr_dropped_lines`: the log lines dropped since the start because standard error was full |
| `config` | `file_sha256` (of the configuration file's bytes), `tls_profile`, since 0.7.1 `allow_classical_tls`, `listeners` (each `{"plane", "address"}`, `plane` `both`, `tenant` or `operator`), `checkpoint_interval_secs`, `anchor_file` (whether `audit.anchor.file` is set), `keys_no_expiry` |
| `retention` | `retention_default`, `purge_interval_secs`, `last_sweep`: the last purge sweep this server ran since it started, `{"at", "purged", "expired", "failed"}` (when it ended, the versions purged, the live vCons expired and the tenants that could not be swept), or `null` until this server runs one (on a PostgreSQL database, the server that holds the sweep's lease runs it) |
| `health` | `status`: `ok` when the registry answers a query, else `unavailable`: the test [`GET /health`](#health-and-description) makes for an operator key |
| `tls` | `certificates`: for each certificate of each listener (up to 0.7.0, the first of its file), `plane`, `not_after`, `subject_sha256` (of the certificate's subject) and `key_algorithm`, read at start |
| `catalog` | `backend` (`local` or `postgres`); `schema_version` (the catalogs' schema, which a server migrates its data directory's catalogs to as it opens them, and which a PostgreSQL database must be at for it to start); `tenant_catalogs`: `at_schema_version`, `older_schema`, `newer_schema` and `unread` (a tenant's catalog that did not open or could not be read); `pending_migration`: whether any is at an older schema |
| `tenants` | `count`, `unread` |
| `storage` | `backend` (`local`, `s3`, or `parquet` for objects packed in a bucket); `filesystem`: `total_bytes` and `free_bytes` of the file system that holds `data_dir`, read for each answer; `usage`: the tenants' counted `{"bytes", "versions", "vcons"}` added up; `uncounted_tenants`; `tenants_near_quota` (at 90% or more of a storage quota) |
| `keys` | `master`: `id`, `backend`, `wraps`, `past_wrap_warning` (2^31 wraps or more), `since` (when its use began, if recorded); `tenant_keys`: `past_wrap_warning` (a count), `oldest_rotation`; `purges_awaiting_rotation`: `purges`, `tenants` and `oldest`; `access`: `expiry_warning_days` (`{"days", "configurable": true}`, the server's `keys.expiry_warning_days`), `expiring_count` and `expiring` (the first 100 keys, not revoked, that expire within it, soonest first, each `{"id", "tenant", "expires_at"}`, `tenant` `null` for an operator key), `no_expiry` (keys taken with no expiry) and `taken` (keys neither revoked nor expired) |
| `audit` | `server_checkpoint`: the newest server checkpoint, `{"n", "at", "key_id", "payload_sha256", "signature"}`, or `null`; `admin_log`: the admin log as that checkpoint covers it, `{"n", "checkpoint_sha256"}`; `anchor_file` |
| `backup` | `last_at`: the time of the newest `backup` the admin log records as done, or `null` |

```sh
# The server's release, its catalogs' schema and the keys expiring soon
curl -sS $OPS_URL/admin/inventory -H "Authorization: Bearer $INVENTORY_KEY" \
  | jq '{version: .build.version, schema: .catalog.schema_version, expiring: .keys.access.expiring}'
```
