+++
title = "Retention and legal holds"
description = "How long a deleted vCon is kept, when it is erased, how a legal hold stops that, and what the legal routes can read and restore."
weight = 52

[extra]
group = "concepts"
recording_law = true
+++

## The rule

A version is **purged**, erased for good, when all of these hold:

- it is hidden: its uuid was deleted, or a newer version replaced it;
- its uuid is not under a legal hold;
- its tenant's retention period has passed since the version was **stored**.

The period counts from when the version was stored, not from when it was
deleted. So deleting an old vCon erases it at once (unless it is held), and
deleting a new one keeps it, hidden, until its period runs out. A live
version is never purged, however old; only a tenant that sets
[`live_retention`](#expiry-of-live-vcons) has its live vCons expire, by
deleting them.

A purge removes the version's catalog row, with its wrapped data key, and its
object file. The catalog is a SQLCipher database with `secure_delete` on, so
the row's bytes are overwritten. When a deleted uuid's last version goes, a
tombstone keeps the uuid, so it stays [`gone`](@/problems/gone.md) and cannot
be stored again. The tombstone replaces the uuid's row, so a
[consent record](@/docs/http-api.md#consent-records) the uuid had goes with
it: a purge leaves none behind.

A purge erases a whole version. To erase one party's data and keep the vCon,
`POST /vcons/{uuid}/erase-party` writes a new version without the party's
parts and destroys the data keys of every older version in one commit, as a
purge does ([per-party erasure](@/docs/per-party-erasure.md)). It does not
wait for the retention period, and a legal hold refuses it.

## The period

Each tenant has its own period, or the server's `retention_default` (`7y`
unless configured). A period is calendar years, months or days, such as
`7y`, `18m` or `90d`, added to the stored time in UTC. Set a tenant's with
`PATCH /admin/tenants/{id}` (`{"retention": "10y"}`, or `null` for the server
default). A change applies to every version the tenant keeps, at the next
sweep.

## When purges run

- **The sweep:** at start, then `purge_interval` after each sweep ends
  (an hour unless configured), every tenant is swept. A tenant that sets
  [`live_retention`](#expiry-of-live-vcons) first has its due live vCons
  expired, then its due versions purged. A tenant that cannot be swept is
  counted in the sweep's log line and tried again next time. The line counts
  the versions `purged` and the vCons `expired`.
- **On delete:** `DELETE /vcons/{uuid}` purges that uuid's versions that are
  already due, before it answers. With a `0d` period a delete erases the vCon
  inside the request.

## Expiry of live vCons

The rule above never touches a live vCon, however old, unless the tenant opts
in. A tenant administrator sets the tenant setting `live_retention` (off while
unset) to a period of at least one year, month or day, such as `7y`, `18m` or
`90d` ([tenant administration](@/docs/tenant-administration.md#change-settings)).
With it set, a live vCon **expires** when that period has passed since the
latest of:

- when its current version was stored, so a replace starts the period again;
- when it was last renewed, by `POST /vcons/{uuid}/renew` or by a
  [legal restore](#legal-reads);
- when the setting was last turned on or changed.

The last is a floor: **turning the setting on expires nothing until one full
period has passed**, whatever the age of what the tenant already keeps, and a
change to another period counts from the change. Setting the same period again
is no change; turning the setting off and on again is a new start. A uuid
under a [legal hold](#legal-holds) never expires; one released after its
period has passed is due at the next sweep.

The sweep expires a vCon by deleting it exactly as `DELETE /vcons/{uuid}`
does: it becomes hidden and answers [`gone`](@/problems/gone.md), and the
audit log records `expire` with the actor `sweep`. Its versions are then purged
by the rule above, when the tenant's `retention` has passed since each was
stored. So when `retention` is shorter than `live_retention` (say `90d` and
`7y`), a vCon's versions are already past it when it expires, and the sweep
purges them in the same run: the vCon is erased as it expires. When `retention`
is longer (`7y` and `90d`), the expired vCon waits hidden, readable by the
legal routes and restorable, until `retention` has passed. A consent record
of an expired vCon stays with its row, and goes with it at the purge; nothing
else is done for it.

To keep a vCon, renew it before its period ends (`$URL` and the
certificate as in [the HTTP API's basics](@/docs/http-api.md#basics)):

```sh
# Sets the renewal time to now; the log records renew. No new version, the ETag is unchanged.
curl -X POST $URL/vcons/$UUID/renew -H "Authorization: Bearer $KEY"   # 204
```

`renew` needs the `write` scope. A uuid never stored is
[`not-found`](@/problems/not-found.md) (404), and a deleted, expired or purged
one is [`gone`](@/problems/gone.md) (410): an expired vCon is not renewed back,
only restored. The renewal time is catalog metadata beside the vCon. It is no
version and no part of the sealed body, and a purge removes it with the row.

What to know:

- Since 0.7.3 the server warns when it starts if a tenant never set
  `live_retention`, because its vCons are then kept until somebody deletes
  them: `2 of 5 tenants have not set live_retention, …`. The line counts
  tenants and names none. Setting the value to `off` says that this is meant,
  and such a tenant is not counted.
- The sweep reads the setting afresh for each tenant, and again before each
  vCon, so a change is in force at the next sweep, up to `purge_interval`
  later. A sweep under way when the setting changes ends that tenant's step
  after the vCon in hand; the vCon in hand may have been judged by the setting
  before.
- A vCon expires up to one `purge_interval` after its period ends.
- A tenant whose stored settings cannot be read expires nothing, and is
  counted as failed in the sweep's log line.
- The times are the catalog's clock: a database's clock on PostgreSQL, the
  server's on a data directory.

## Legal holds

A legal hold is set on a uuid, live or deleted, by a key with the `legal`
scope:

```sh
curl -X PUT    $URL/legal/vcons/$UUID/hold -H "Authorization: Bearer $LEGAL_KEY"   # 204
curl -X DELETE $URL/legal/vcons/$UUID/hold -H "Authorization: Bearer $LEGAL_KEY"   # 204
```

While it is held, none of its versions is purged, by the sweep or by a delete.
A hold does not stop a delete: the vCon is hidden from ordinary reads, and kept.
A tenant with a held uuid cannot be removed over HTTP, even with `force`.
A hold also refuses an erasure of one party's data from the uuid
([`under-hold`](@/problems/under-hold.md)), which would destroy its older
versions.
A uuid already purged answers [`gone`](@/problems/gone.md) (410).

## Legal reads

With the `legal` scope:

| Route | Answers |
|---|---|
| `GET /legal/vcons/{uuid}` | the current version, or for a deleted uuid the latest kept one, with `Vcon-State: live` or `deleted` |
| `GET /legal/vcons/{uuid}/versions` | every kept version, oldest first: id, `stored_at`, `hidden_at` (RFC 3339, UTC) and whether it is current |
| `GET /legal/vcons/{uuid}/versions/{version}` | that kept version, as stored |
| `POST /legal/vcons/{uuid}/restore` | makes a deleted uuid live again, with its latest kept version; `200` with that version's `ETag` |

Restoring a uuid that is not deleted is [`not-deleted`](@/problems/not-deleted.md)
(409). A restore also counts as a renewal, so a vCon the sweep expired gets a
full `live_retention` period again instead of expiring at once for the age of
its version. Every legal request is recorded in the tenant's audit log, like
every other request.

## What erasure means on disk

A purge erases the version from the live system. Copies made before it
(old disks, freed blocks, backups) still hold the sealed file and the wrapped
key, readable with the tenant key and master key of that time.
[Key rotation](@/docs/operations.md#key-rotation) closes that: after a rotation, the keys that
could open those copies are destroyed.

After a sweep or delete that purged a version, the server checkpoints the
tenant catalog's write-ahead log, `catalog.sqlite-wal`, and truncates it, so
no page that held a purged key stays in it. A reader that holds the log open,
such as a long read, a backup or a client that does not finish, holds up the
checkpoint. The server waits up to 5 seconds for it, or less if the server is
stopping. It then leaves the checkpoint to the next purge or the next start,
and logs `the WAL checkpoint after a purge was left for the next purge`. Until
then, purged keys can stay in that file.

### On an S3 bucket

With the objects in an S3 bucket (see
[keep vCons in an S3 bucket](@/docs/s3-storage.md)), a purge deletes the
version's row and wrapped data key from the catalog, then sends
`DeleteObject` for its object. What happens to the object's bytes after
that is up to the storage service: it may keep them on its disks, in its
replicas or in its own backups for a time the server cannot see or change.
The server refuses a bucket whose versioning is on or suspended unless
`storage.s3.allow_versioning` is set, because such a bucket keeps the
deleted object as a noncurrent version. Without the catalog row the object
cannot be opened, since its data key was kept only in that row, so a copy
the service keeps is in the same place as an old disk: key rotation makes
it unreadable. An object that is already missing when the purge runs does
not stop the purge.
