+++
title = "Audit logs"
description = "What vcon-server records about each request, where, and what it never records."
weight = 53

[extra]
group = "concepts"
+++

## Two kinds of log

- **Each tenant's log** lives in that tenant's catalog and records every
  request made with that tenant's keys, refused ones included (but for
  [the few that are not recorded](#what-is-not-recorded)), the purges of
  its versions, and each [`export parquet`](@/docs/export-parquet.md) run
  (action `export`, actor `cli`, status 200 or 500).
- **The admin log** lives in `server.sqlite` and records administration:
  tenants made, listed, changed and removed, keys made, listed and revoked,
  backups, and requests that cannot be tied to a tenant.

A change that concerns a tenant, such as a key made for it, its retention
changed or its metadata level set, is recorded in the admin log and copied to
the tenant's own log.
The admin log's record commits with the change, so a failure between the two
can lose only the copy; the request then answers
[`audit-failed`](@/problems/audit-failed.md) (503), though the change stands.

A request whose record cannot be written is not carried out: it answers
[`audit-failed`](@/problems/audit-failed.md). Records are only ever added.
No route changes them.

## A record

A record is one JSON object with twelve members: its number in the log,
when, who asked, what was asked, on what, which version, the status
answered, how many requests it stands for, and four that place it in the
log's [hash tree](#the-hash-tree-and-signed-checkpoints). A read that named
a purpose has a thirteenth, `purpose`, and the store of a signed vCon has
`signer`, which states the `kid`, the `alg` and whether a trusted key
signed it; an erasure of a party has `fingerprint`, a keyed hash of the
party erased that names no one without the tenant key; a record with none
has the twelve. It holds no vCon content, no token, no signature and no
client address.
[Audit log records](@/docs/audit-log-records.md#a-record) describes each
member.

### A uuid can hold the time of a call

A record names the vCon by its `uuid`, and the log keeps its records for ever,
also after the vCon is erased and purged. A `uuid` of version 7 or 8 begins with
the time it was made, in milliseconds, and a recorder often makes it as the
call ends. So the log can tell when a call took place that the server no longer
holds. (Versions 1 and 6 hold a time too.)

Where that matters, as for a call whose record is cut because somebody did not
agree, send a `uuid` with no time in it: one of version 4, or one of version 8
whose first 48 bits are random. The server stores both. It answers the store of
version 4 with the [warning](@/docs/storing-vcons.md#warnings)
`4.1.2-should-v8`, since the draft asks for version 8. The record's own time,
`at`, stays: a vCon sent as the call ends has a `create` record of that time,
so send it later if that time must not be known.

[`vcon-server check`](@/docs/command-line.md#checking) counts in
`uuids_with_time`, since 0.7.3, the vCons kept whose `uuid` holds a time. It
does not change what the log already holds.

## The hash tree and signed checkpoints

From 0.4.20 each new record is a leaf of its log's hash tree, at a place
`n` that counts from 0 with no gap. The leaf is the SHA-256 of the
record's place, its log and every member but `seq`, `n` and `leaf` (a
record with a purpose, a signer or a fingerprint includes them, in a form
of its own:
[the leaf of a record](@/docs/audit-log-records.md#the-leaf-of-a-record)), and
the tree is built as RFC 9162 builds one. Every
`audit.checkpoint_interval` (60 seconds unless configured) the server
signs a [checkpoint](#the-signature-of-a-checkpoint) of each log that
has new records: the root of the tree over its first `n` records. It then
signs a server checkpoint over the newest checkpoint of every log, and
appends it to `audit.anchor.file` when that is set, a file outside the data
directory.

- A record a checkpoint covers that is changed or removed later no longer
  matches it. A counted record's `count` is not part of its leaf; the
  `count_closed` record that closes it holds the final count.
- Each start checks the anchor file against the newest server checkpoint,
  and refuses to start when the file is ahead of it or differs from it.
  It checks each tenant's log against the newest server checkpoint too: a
  tenant whose catalog was put back from an older copy is refused with
  [`audit-rolled-back`](@/problems/audit-rolled-back.md), the start logs a
  warning, and `vcon-server check` names it.
- The keys that sign are kept in the catalogs, encrypted as the logs are.
  A copy of the checkpoints kept outside the server, such as the anchor
  file or an auditor's copy of `GET /audit/checkpoints`, shows a change;
  someone who holds both the master key and the data could sign new
  checkpoints.
- Records written before the upgrade to 0.4.20 have no place: the first
  record after it, `audit_chain_start`, counts them.

[Checkpoints and signing keys](@/docs/http-api.md#checkpoints-and-signing-keys)
gives the routes that serve the checkpoints and the public keys. Since
0.6.2, `vcon-server audit verify` checks a log, live or exported, against
them and names the first record that breaks it (see
[verify an audit log](@/docs/read-audit-logs.md#verify-an-audit-log)).


### The signature of a checkpoint

A checkpoint is signed with Ed25519 unless `audit.signature_algorithm` says
otherwise. From release 0.7.0 it may name `ML-DSA-44`, `ML-DSA-65` or
`ML-DSA-87`, the signatures of
[FIPS 204](https://csrc.nist.gov/pubs/fips/204/final) that are made to
resist a quantum computer. Someone who had one could otherwise forge a
checkpoint of an old log and rewrite the log under it. A copy of the
checkpoints kept outside the server shows that with either signature.

- After a change of the setting and a restart, each log gets a new signing
  key with its next checkpoint, and a `checkpoint_key` record names it. A log
  with no new record makes no checkpoint, so it keeps the old key until then.
- The old keys stay published at `GET /audit/checkpoint-keys`, and what they
  signed still verifies. `vcon-server audit verify` checks each checkpoint by
  the algorithm of its own key. To verify an export, use 0.7.0 or later.
- Once a new key has signed, a checkpoint by an older key breaks the log. But
  someone who can forge Ed25519 could sign the whole log again with the old
  key. So after a change to ML-DSA, keep a copy of the new key's line from
  `GET /audit/checkpoint-keys` outside the server, and check that `signed_by`
  in the report of `audit verify` names that key. Its signature covers every
  record before it.
- An ML-DSA-65 signature has 3309 bytes in place of 64. A log with a new
  record in every minute grows by up to 5 MB more a day.

## Every action

The routes, the commands that change something and the purge sweep write a
record under an action of their own, such as `create`, `read`, `purge` or
`key_revoke`.
[Audit log records](@/docs/audit-log-records.md#every-action) lists every
action, what it records and which log holds it.

### What is not recorded

- **A read of the signed checkpoints or their keys** (`GET /audit/checkpoints`,
  `GET /audit/checkpoint-keys` and the two under `/admin/audit/`) that is
  answered: it shows no vCon, and a record of it would call for a new
  checkpoint each time. A refused one is recorded.
- **A request that no route takes** (`404` with the problem type `no-route`)
  or whose method the route does not take (`405`), `GET /mcp` and
  `DELETE /mcp` among them, and the console's own files: they are answered
  before a key is read.
- **`vcon-server tenant recount` and `storage move-objects`**, which change
  no vCon, key or setting: the first counts a tenant's rows again, the second
  moves sealed files to the bucket.

## Reveals

Reveals are new in 0.4.3: release 0.4.2 records each of these reads as
`read` or `legal_read`, and never writes a `reveal_` or `legal_reveal_`
action.

A client that shows a vCon masked, as the [console](@/docs/console.md)
does, reads it once for its summary and again each time a person chooses
to see a part of it. That second read carries a marker, `?reveal=<part>`,
and is recorded as `reveal_<part>` in place of `read`, or as
`legal_reveal_<part>` in place of `legal_read` on the legal read routes.
The parts are `parties`, `subject`, `dialog`, `analysis`, `links`, `all`
(the whole vCon) and `audio` (one dialog's recording, to play it).

The marker changes the record's action and nothing else. The route, the
scope the key needs and the answer are those of the read without it: the
answer is the whole vCon either way, so a marker gives a key nothing it
could not already read, and a read without a marker is recorded as `read`,
as before. A record still holds no content: it names the part, never what
the part held. The server records what the client says it showed; a client
that reads without the marker and shows everything is recorded as a `read`.

A client can also read the summary from the server: `?view=masked`
answers the vCon's [masked view](@/docs/http-api.md#masked-view), which
holds no content, and is recorded as `read_masked`, or as
`legal_read_masked` on the legal read routes. The
[terminal UI](@/docs/tui.md) and, from 0.4.8 on, the
[console](@/docs/console.md) open a vCon that way, so their log shows
`read_masked` (or `legal_read_masked` in the console's Legal view) for
each vCon opened and a `reveal_<part>` for each part shown. Release 0.4.6
and earlier never write `read_masked`; release 0.4.7 and earlier never
write `legal_read_masked`.

### See who revealed what

The steps that list the reveals of one vCon, with the key that made each
and the part it showed, are on
[read the audit logs](@/docs/read-audit-logs.md#see-who-revealed-what).

## Counted records

Health checks and failed authentications could flood a log, so they are
counted instead: one record per actor, action, status and minute, whose
`count` rises. A health request whose count cannot be written is answered
as unhealthy. Failures by tokens that name no known key are counted with an
empty actor, so made-up tokens cannot grow the log without bound.

A count adds only to a record that a count made. The record of a single
request keeps its `count` of 1, even when its time is the start of a
minute and a counted record of the same kind follows it. Up to release
0.4.16, the SQLite catalogs could add the count to such a record. The first
open by a later build marks the records that a count made and leaves every
other record as it is; a record that a count already added to keeps the
sum.

Requests to the MCP server at `/mcp` are counted the same way, as action `mcp`
with the status each was answered, in the key's tenant log or, for an
operator key, the admin log. A request whose count cannot be written is
answered 503 audit-failed.

On a server with an [operator listener](@/docs/operator-listener.md), a
valid key refused because it came to the listener that serves the other
kind of key is counted as action `wrong_listener`, with status 403, under
the key's id. The request is refused whether or not the count could be
written. The action is new in 0.4.3.

Each time a listener fills, that is, holds
[`limits.connections`](@/docs/configuration.md#the-most-connections-at-once)
connections and takes no more until one ends, is counted in the admin log
as action `listener_full`, with an empty actor and the listener's
configuration key (`listen` or `operator.listen`) as the target: one
record for each listener and minute. The record describes a state of the
listener and answers no request, so its `status` is `null`, as is that of
the records the server writes about the log itself (`audit_chain_start`,
`count_closed`, `checkpoint_key`). Its `count` is the times the listener became
full, not the connections that waited: the listener cannot see how many
wait in the system's queue. No caller is recorded, since the connections
that wait have not been taken. The listener goes on whether or not the
count could be written. The action is new in 0.4.3.

A browser's report that a [console](@/docs/console.md) page broke the
page's content-security policy, sent to `POST /console/csp-report`, is
counted in the admin log as action `csp_report`, with an empty actor and
no target, under the status that answered it: 204 for a report taken,
429 for the reports refused in a minute past `limits.csp_reports` or
`limits.csp_reports_per_address` (written once for the minute, not for
each request), or
400, 408, 413 or 415 for a request refused. A browser sends a report with
no key, so the route takes none; one record for each status and minute is
all a sender can add. Nothing a report says is stored. The request is
answered whether or not the count could be written. See
[reports of a broken policy](@/docs/console.md#reports-of-a-broken-policy).
The action is new in 0.4.3.

A request to [`GET /metrics`](@/docs/http-api.md#metrics) is counted as
action `metrics`, under the key's id and the status that answered it, in
the admin log, or a tenant key's refusal in its tenant's log. A scraper
asks every few seconds, so a record of each scrape would fill the admin
log; the count says how often each key scraped in each minute and how it
was answered. A request whose count cannot be written is answered 503
audit-failed.

## Reading the logs

`vcon-server audit export (--tenant <id> | --admin) [--since <seq>]` writes a
log as JSON lines, oldest first, from after `seq`. It runs beside a serving
server. An export from the command line is not itself recorded.

Over HTTPS, a tenant key with the `audit` scope reads its tenant's log with
`GET /audit`, and an operator key reads the admin log with
`GET /admin/audit`, a page at a time from after a `seq`. Each page is the
same lines `audit export` writes for those records, byte for byte. Each read
over HTTPS is recorded, as `audit_read`, in the log it read. See the
[HTTP API](@/docs/http-api.md#audit-logs). [Read the audit logs](@/docs/read-audit-logs.md) shows both
ways, with every command and what it prints.

## The request log is not the audit log

The server also writes one structured line per request to standard error:
a random request id, the method, the route template (never the path), the
status and the duration. It never holds a uuid, a tenant id, a token or any
content, so it can go to a log system that is less trusted than the data.
