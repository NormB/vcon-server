+++
title = "Retention and legal holds"
description = "How long the server keeps a vCon after it is deleted, when it erases it for good, how a legal hold stops that, and how the legal department reads and restores what others can no longer see."
weight = 52

[extra]
group = "concepts"
recording_law = true
+++

A deleted [vCon](@/docs/glossary.md#vcon) does not go at once. It is hidden, and the server erases it when the
retention period of its [tenant](@/docs/glossary.md#tenant) is over. Until then the legal department can read it and
bring it back. An example with a period of 90 days:

| Day | What happens | Who can read the vCon |
|---|---|---|
| 1 January | It is stored. The period begins | a key with the scope `read` |
| 1 February | It is deleted: hidden, not erased | a key with the scope `legal` only |
| 1 April | 90 days have passed since it was **stored**. The next sweep erases it | nobody |

A [legal hold](#legal-holds) stops the last step for as long as it stands. The default period is 7
years, and [each tenant can have its own](#the-period).

## The rule

A version is **[purged](@/docs/glossary.md#purge)**, erased for good, when all of these hold:

- it is hidden: its uuid was deleted, or a newer version replaced it;
- its uuid is not under a legal hold;
- its tenant's retention period has passed since the version was **stored**.

The period counts from when the version was stored, not from when it was
deleted. So deleting an old vCon erases it at once (unless it is held), and
deleting a new one keeps it, hidden, until its period runs out. A live
version is never purged, however old; only a tenant that sets
[`live_retention`](#expiry-of-live-vcons) has its live vCons expire, by
deleting them.

A deleted uuid stays deleted, also after the purge: the server remembers it, answers
[`gone`](@/problems/gone.md), and does not store it again. A
[consent record](@/docs/http-api.md#consent-records) that the uuid had goes with the purge.

A purge erases a whole version. To erase one party's data and keep the vCon, use
[per-party erasure](@/docs/erase-party.md). It does not wait for the retention period, and a legal hold
refuses it.

## The period

Each tenant has its own period, or the server's
[`retention_default`](@/docs/configuration.md), which is `7y` unless you change it. A period is a number
of calendar years, months or days, such as `7y`, `18m` or `90d`. An
[operator key](@/docs/glossary.md#operator-key) sets it, here to 10 years:

```sh
curl -sS -X PATCH "$URL/admin/tenants/$TENANT" \
  -H "Authorization: Bearer $OPS" -H "Content-Type: application/json" \
  -d '{"retention": "10y"}'
```

```text
{"id":"9cdc827d4f2eec764eb6679c289a9b94","retention":"10y"}
```

`null` in place of `"10y"` goes back to the server's. The change is for every version that the tenant
keeps, from the next sweep on. **A shorter period can erase versions at that sweep**, and nothing but a
backup brings them back.

On this page, `$URL` and the certificate are set as in
[the HTTP API's basics](@/docs/http-api.md#basics).

## When purges run

- **The sweep:** at start, and then an hour after each sweep ends, the server goes through every tenant.
  `purge_interval` sets another time. A tenant that sets [`live_retention`](#expiry-of-live-vcons) first
  has its due live vCons expired, then its due versions purged. A tenant that cannot be swept is tried
  again at the next sweep. The log has one line for each sweep, with the numbers `purged`, `expired` and
  `failed`.
- **On delete:** `DELETE /vcons/{uuid}` purges the versions of that uuid that are due already, before it
  answers. With a period of `0d` a delete erases the vCon at once.

## Legal holds

Somebody goes to court, and nothing about the case may be erased. Set a hold on the uuid, live or
deleted, with a key that has the scope `legal`:

```sh
curl -sS -w '%{http_code}\n' -X PUT "$URL/legal/vcons/$UUID/hold" \
  -H "Authorization: Bearer $LEGAL_KEY"
```

```text
204
```

While the hold stands, no version of the vCon is purged, by the sweep or by a delete. A hold does not stop
a delete: the vCon is hidden from ordinary reads, and kept. Two other things are refused:

- to erase one party's data from the vCon ([`under-hold`](@/problems/under-hold.md)), because that would
  destroy its older versions;
- to remove the tenant over HTTP, even with `force`.

Take the hold away with `DELETE` at the same address, which answers `204` too. What is due then goes with
the next sweep. A uuid that is purged already answers [`gone`](@/problems/gone.md) (410).

## Legal reads

A key with the scope `legal` reads what ordinary keys no longer see. This vCon is deleted:

```sh
curl -sS -i "$URL/legal/vcons/$UUID" -H "Authorization: Bearer $LEGAL_KEY"
```

```text
HTTP/2 200
content-type: application/vcon
etag: "1ec025c22936bc04fb293da381aa5871"
vcon-state: deleted
content-length: 133
date: Mon, 28 Dec 2026 15:09:42 GMT

{"vcon": "0.5.0", "uuid": "01a2b7e8-0801-8abc-bb82-041452eb905f", "created_at": "2026-12-01T12:00:00Z", "parties": [{"name": "Bob"}]}
```

Its versions, the oldest first. The first was replaced by the second, and the second was hidden by the
delete:

```sh
curl -sS "$URL/legal/vcons/$UUID/versions" -H "Authorization: Bearer $LEGAL_KEY" | jq .
```

```text
[
  {
    "current": false,
    "hidden_at": "2026-12-28T15:09:41.694564362Z",
    "stored_at": "2026-12-28T15:09:41.301987113Z",
    "version": "ba9c621583b3be60c10bbe8d11a1179e"
  },
  {
    "current": false,
    "hidden_at": "2026-12-28T15:09:42.309913522Z",
    "stored_at": "2026-12-28T15:09:41.694564362Z",
    "version": "1ec025c22936bc04fb293da381aa5871"
  }
]
```

| Route | Answers |
|---|---|
| `GET /legal/vcons/{uuid}` | the current version, or for a deleted uuid the latest kept one, with `Vcon-State: live` or `deleted` |
| `GET /legal/vcons/{uuid}/versions` | every kept version, oldest first: id, `stored_at`, `hidden_at` (RFC 3339, UTC) and whether it is current |
| `GET /legal/vcons/{uuid}/versions/{version}` | that kept version, as stored |
| `POST /legal/vcons/{uuid}/restore` | makes a deleted uuid live again, with its latest kept version; `200` with that version's `ETag` |

To restore a uuid that is not deleted is [`not-deleted`](@/problems/not-deleted.md) (409). A restore also
counts as a renewal, so a vCon that expired gets a full `live_retention` period again. Every legal request
is in the tenant's [audit log](@/docs/glossary.md#audit-log), like every other request.

## Expiry of live vCons

Without a setting, a vCon that nobody deletes stays for ever. A tenant administrator can change that with
the tenant setting `live_retention`: a period such as `7y`, `18m` or `90d`
([how to set it](@/docs/tenant-administration.md#change-settings)). A live vCon then **expires** when that
period has passed since the latest of:

- when its current version was stored, so a replace starts the period again;
- when it was last renewed, by `POST /vcons/{uuid}/renew` or by a
  [legal restore](#legal-reads);
- when the setting was last turned on or changed.

The last one protects you: **turning the setting on expires nothing until one full
period has passed**, whatever the age of what the tenant already keeps. A
change to another period counts from the change. Setting the same period again
is no change; turning the setting off and on again is a new start. A uuid
under a [legal hold](#legal-holds) never expires; one released after its
period has passed is due at the next sweep.

To expire is to be deleted, by the sweep in place of a person. The vCon is hidden and answers
[`gone`](@/problems/gone.md), and the audit log has the action `expire` with the actor `sweep`. Then
[the rule](#the-rule) decides when it is erased:

| `live_retention` | Retention period | An expired vCon |
|---|---|---|
| `7y` | `90d` | is erased in the same sweep, because its versions are past 90 days already |
| `90d` | `7y` | waits hidden, and the legal department can read and restore it, until 7 years have passed |

To keep a vCon for longer, renew it before its period ends. The key needs the scope `write`. No new version
is made, and the `ETag` stays:

```sh
curl -sS -w '%{http_code}\n' -X POST "$URL/vcons/$UUID/renew" -H "Authorization: Bearer $KEY"
```

```text
204
```

A uuid that was never stored is [`not-found`](@/problems/not-found.md) (404). One that is deleted, expired
or purged is [`gone`](@/problems/gone.md) (410): it can be restored, not renewed.

What to know:

- Since 0.7.3 the server warns when it starts if a tenant never set
  `live_retention`, because its vCons are then kept until somebody deletes
  them: `2 of 5 tenants have not set live_retention, …`. The line counts
  tenants and names none. Setting the value to `off` says that this is meant,
  and such a tenant is not counted.
- The sweep reads the setting afresh for each tenant, and again before each
  vCon, so a change is in force at the next sweep, up to `purge_interval`
  later. If the setting changes while a sweep is in that tenant, the sweep ends that tenant's
  step after the vCon in hand, which may have been judged by the setting before.
- A vCon expires up to one `purge_interval` after its period ends.
- A tenant whose stored settings cannot be read expires nothing, and is
  counted as failed in the sweep's log line.
- The times are the catalog's clock: a database's clock on PostgreSQL, the
  server's on a data directory.

## What erasure means on disk

A purge erases the version from the server that runs. Copies made before it, such as backups, old disks and
freed blocks, still hold the encrypted file and the key that opens it. They can be read with the tenant key
and the [master key](@/docs/glossary.md#master-key) of that time. **[Key rotation](@/docs/operations.md#key-rotation) closes that:** it
destroys those keys.

Inside the server:

- The purge removes the version's row from the [catalog](@/docs/glossary.md#catalog), with its [data key](@/docs/glossary.md#data-key), and then its file.
  The catalog is a SQLCipher database with `secure_delete` on, so the bytes of the row are overwritten.
- After it, the server empties the catalog's write-ahead log, `catalog.sqlite-wal`, so that no key stays in
  that file. Something that reads the catalog for long, such as a backup, holds that up. The server waits up
  to 5 seconds for it, or less if the server is stopping. Then it leaves it to the next purge or the next
  start, and logs `the WAL checkpoint after a purge was left for the next purge`. Until then, purged keys can
  stay in that file.

### On an S3 bucket

With the objects in an S3 bucket (see
[keep vCons in an S3 bucket](@/docs/s3-storage.md)), a purge deletes the
version's row and data key from the catalog, then sends
`DeleteObject` for its object. What happens to the object's bytes after
that is up to the storage service: it may keep them on its disks, in its
replicas or in its own backups for a time the server cannot see or change.

The server refuses a bucket whose versioning is on or suspended unless
`storage.s3.allow_versioning` is set, because such a bucket keeps the
deleted object as a noncurrent version. Without the catalog row the object
cannot be opened, since its data key was kept only in that row. So a copy that
the service keeps is in the same place as an old disk: key rotation makes
it unreadable. An object that is already missing when the purge runs does
not stop the purge.

## Next

- [Erase one party's data](@/docs/erase-party.md): when a person asks for it.
- [Administer a tenant with a key](@/docs/tenant-administration.md): set `live_retention`.
- [Revoke and rotate keys](@/docs/rotate-keys.md): make old copies unreadable.
