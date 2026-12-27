+++
title = "Per-party erasure"
description = "How the server erases one party's data from a stored vCon: the design, the six questions it settles, what stays after an erasure, and what was built from it."
weight = 61

[extra]
group = "concepts"
+++

**This page is the design of the erasure of one party's data, and what was
built from it.** The route `POST /vcons/{uuid}/erase-party` is in releases
from 0.4.24; release 0.4.23 and earlier have no route, setting, audit action
or format for it and erase a vCon whole: a delete, then a purge once the
tenant's retention period has passed, and a legal hold stops the purge
([retention and holds](@/docs/retention-and-holds.md)). The roadmap's June
2027 item, "erasure of one party's data by crypto-shredding, refused under a
legal hold" ([roadmap](@/docs/roadmap.md)), is this work, and
[issue 368](https://github.com/NormB/vcon-server/issues/368) asked the six
questions it answers. The owner approved building the design as written, with
its recommendations for the open questions. [What was built](#what-was-built)
says where the code differs from the design.

The sections from [In short](#in-short) to
[The pull requests](#the-pull-requests) keep the design's wording, written
before the code, so a sentence in the future tense ("will") describes what the
code now does unless [What was built](#what-was-built) says otherwise.
The sentences about "today's server" were checked against release 0.4.23.
The list [what this page does not claim](#what-this-page-does-not-claim) is
the last section.

## In short

The design differs from the issue's two options in one respect, and the
rest follows from it.

1. **The unit of erasure is the party's parts of a vCon; the unit of key
   destruction stays the version.** The design adds no per-party key and no
   sidecar. It rewrites the current version into a new version in which the
   party's parts are a placeholder, and destroys the data keys of every
   older version of that vCon in the same transaction, as a purge does.
   [The unit of erasure](#the-unit-of-erasure) gives the reasons.
2. **A signed or encrypted vCon is refused.** The server cannot rewrite
   bytes a signature covers, and cannot read a JWE at all.
3. **A party that shares a dialog with another party cannot be separated
   from it.** The request is refused unless it says the shared dialogs'
   content may be erased too.
4. **The erasure is a new version of the same uuid**, with a new `ETag`,
   made under `If-Match`. It does not renew the vCon, and it is refused
   under a legal hold.
5. **The audit record is `erase_party`, with the party index in its
   `target`.** No leaf form and no catalog schema changes.
6. **No sealed format, key hierarchy or catalog schema changes.** A backup
   taken before an erasure still holds the erased data; what the operator
   can do about it is what the operator can do about a purge today.
7. **Erasing a person across vCons is not in the first version.** It needs
   the blind indexes the roadmap plans for August 2027.

If the owner wants a per-party key in the body, as the issue's first option
says, items 1, 2 and 6 change, and the body format and the key hierarchy
change with them. [Open questions for review](#open-questions-for-review)
says what is needed to decide that.

## What was built

All four pull requests of the plan are built, in one change, with these
answers to the open questions: rewrite-and-destroy is the meaning of
crypto-shredding (1), every older version is destroyed (2), `target` is
`<uuid>/<index>` (3), the scope is `delete` (4), a signed or encrypted vCon is
refused (5), `"shared": "erase"` is the way to erase a shared part (6), a
deleted vCon is `gone` (7), no acknowledgement of a `url` is asked (8), no
list of references to other vCons is given (9), the residuals in records are
left (10), no erasure ledger is kept apart from the data directory (11), and
the body's text is edited, not parsed and written again (13). Question 12, a
reading of the draft's text, is still open.

Where the code differs from the design or settles what it left open:

- **The module is `erasure.rs`** (the rewrite, apart from the store),
  `store/erase.rs` (the transaction) and `api/erase_routes.rs` (the route).
  The answer's lists name only what this call erased.
- **A part that has nothing left to lose is not shared.** A dialog that
  names two parties and already holds only the members the table keeps is not
  refused with `party-shared` and is not listed as erased. The problem's
  `shared` member lists the shared parts that still hold content, whether or
  not the request allows them.
- **Nothing erased, no placeholder.** When the party is already `{}` and no
  part is left to erase, the body is not changed and no `redacted` member is
  added; the call writes no version, still records `erase_party`, and answers
  with the current version.
- **Duplicate member names** in the vCon, in the top-level object or in a
  dialog, an analysis, an attachment, a session, an event or an entry of
  `redacted_strings`, make the rewrite refuse with `erasure-unsupported`: the server cannot tell which one is meant.
- **No storage quota refuses an erasure.** Since 0.6.5 none is asked: the
  one version left takes the place of every other, and a tenant that is full
  must be able to erase. Releases 0.4.24 to 0.6.4 did not count the version
  replaced as freed, and refused a full tenant's vCon of one version with
  507 `quota-exceeded`.
- **The masked view is unchanged.** An erased party is `{}`, which the masked
  view shows as "no number, address or name", the line it shows for any party
  that holds none of those. A party a producer stored as `{}` cannot be told
  from an erased one, so the view does not label it.
- **Tests.** The rewrite has 79 unit tests; pull request
  [#372](https://github.com/NormB/vcon-server/pull/372), which added the
  rewrite, describes its tests as including 25 injected faults. The store has tests for each refusal, the races
  with a hold and a replace, the counter, a cut before the commit and at the
  file step, and the truncated write-ahead log. The conformance suite has one
  check that runs on the local, Parquet-storage, S3 and PostgreSQL
  combinations. The rewrite is compared with the shape of the draft's
  examples and `vcon::read::inspect`, not with `vcon::write`'s output for the
  same removals. The rotation test of
  `crates/vcon-server/tests/rotation.rs` plays an erasure and the key
  rotation that completes its purge with the binary, and the how-to
  [erase one party's data from a stored
  vCon](@/docs/erase-party.md) runs each step against a live server in CI.
- **After 0.4.25, the erasures a restore undid**
  ([issue 378](https://github.com/NormB/vcon-server/issues/378)). The
  record of an erasure that erased a party states a `fingerprint` of it: an
  HMAC, under a key derived from the tenant key, of the party object in
  canonical JSON
  ([the fingerprint of an erased party](@/docs/audit-log-records.md#the-fingerprint-of-an-erased-party)).
  It is a member of a third leaf form, so the catalogs move to schema
  version 17 and PostgreSQL to 22, which items 5 and 6 of
  [in short](#in-short) ruled out for the first version.
  `vcon-server audit erasures-missing` reads an export of the log taken
  before a restore and reports the erasures the restored data misses; with
  `--apply` it runs each one again, refused where the party at the index is
  not the one the fingerprint names. It replaces the operator's replay
  [below](#backups-exports-and-replicas).

- **Since 0.7.3, the subject and the exact times on request.** The design
  leaves the vCon's `subject` and the times of the party's parts, since they
  belong to no one party. A request can now say `"subject": "erase"` and
  `"times": "coarse"`. Both stay off: a subject can be the only thing that
  tells what a vCon is about, and a time is the other party's as well. A
  coarse time is the start of its day in the offset it was written in, and a
  coarse duration is a whole number of minutes, rounded up. Two records,
  `erase_subject` and `coarsen_times`, let a restore repeat them. What still
  tells the time: the `uuid`, when it is of version 7 or 8
  ([the audit log keeps it](@/docs/audit-logs.md#a-uuid-can-hold-the-time-of-a-call)),
  the time the server stored the vCon, and the audit log's own times.

## What the server does today

Each of these is the ground the design stands on.

- **A stored version is one sealed body.** The body is sealed with
  AES-256-GCM under a data key of its own, made when the version is
  written. The data key is wrapped under the tenant's key, and the wrapped
  key is in the version's row in the tenant's catalog
  ([security](@/docs/security.md#keys),
  [storing vCons](@/docs/storing-vcons.md#on-disk)). No key is shared by
  two versions, and none belongs to a party.
- **The body is the request body, byte for byte**
  ([stored exactly as received](@/docs/storing-vcons.md#stored-exactly-as-received)).
  It is a JSON object, a JWS or a JWE, gzipped or not. The server holds no
  producer's key, so it cannot read a JWE, and it checks a JWS only when
  `signatures.require` is set.
- **A version's name is its `ETag`.** A replace needs `If-Match`, and a
  signed or encrypted current version is never replaced
  ([`immutable`](@/problems/immutable.md)), because its signature would no
  longer hold for what is served
  ([versions](@/docs/storing-vcons.md#versions)).
- **A purge is a row deletion that destroys a key.** One transaction
  deletes the version's row, which is the only copy of its wrapped data
  key, and records the purge. The object file is removed after the commit,
  a pack file that held the version is rewritten without it, and the
  catalog's write-ahead log is checkpointed and truncated so that no page
  that held the key stays in it. The catalog is SQLCipher with
  `secure_delete` on. Start-up recovery removes an object that no row
  names ([what erasure means on
  disk](@/docs/retention-and-holds.md#what-erasure-means-on-disk)).
- **A purge does not reach copies.** A copy made earlier (an old disk, a
  backup) still holds the sealed file and the wrapped key, readable with
  the tenant key and the master key of that time. A key rotation, with the
  old master key destroyed afterwards, makes those copies unreadable
  ([key rotation](@/docs/operations.md#key-rotation),
  [rotate the tenant key and the master
  key](@/docs/rotate-keys.md#rotate-the-tenant-key-and-the-master-key)).
  `vcon-server check` counts the purges that wait for a rotation, and
  `serve` warns when the oldest waits longer than `rotation_warn`
  ([configuration](@/docs/configuration.md)).
- **A legal hold stops a purge, not a delete.** The problem
  [`under-hold`](@/problems/under-hold.md) (409) exists, but today only the
  removal of a tenant with `force=true` answers it.
- **Two clocks run on a vCon.** A version is purged when it is hidden and
  the tenant's retention has passed since it was stored; a tenant that sets
  `live_retention` has a live vCon expire after a period counted from the
  latest of its current version's store time, its last renewal and the
  setting's last change ([expiry of live
  vCons](@/docs/retention-and-holds.md#expiry-of-live-vcons)). A replace
  starts that period again.
- **A consent record is metadata beside the vCon**, found by its uuid. It
  makes no version, and a purge removes it with the vCon. Its `granted_by`
  is text its setter wrote and the server never interprets
  ([consent records](@/docs/http-api.md#consent-records)).
- **An audit record holds no vCon content.** Its members are `seq`, `at`,
  `actor`, `action`, `target`, `version`, `status`, `count` and the hash
  tree's `n`, `leaf`, `counted` and `closes`, and, when there is one, a
  `purpose` and a `signer`
  ([audit log records](@/docs/audit-log-records.md#a-record)). A leaf has
  two forms; the second adds exactly those two members
  ([the leaf of a record](@/docs/audit-log-records.md#the-leaf-of-a-record)).
  The catalog columns for them came with schema version 16 (PostgreSQL
  21), and an earlier verifier reports a break at the first record that
  has either ([upgrading](@/docs/upgrading.md#from-0-4-22-to-0-4-23)).
- **A search keeps nothing.** It opens each vCon of a time window in memory
  and keeps no index, cache or file
  ([search](@/docs/search-text.md)).
- **A backup is a copy of the catalogs and objects, apart from the master
  key**, taken while the server runs; a restore brings back everything as
  of the backup, a revoked key included
  ([back up and restore](@/docs/backup-and-restore.md#what-the-restore-brings-back)).
  An [export to Parquet](@/docs/export-parquet.md) holds each version's
  sealed body, and at the metadata level `full` the parties' addresses and
  names in clear.
- **Nothing erases part of a vCon.** There is no per-party key, no sidecar,
  no redaction route, and no index of people across vCons: a search scans.

## What a party's data is

The vCon core draft's party model decides what the server can attribute to
a party. The server and the `vcon` crate write draft core-05, the syntax
`0.5.0`, and the crate keeps that draft's own examples as test fixtures
(the redacted example is Appendix B.8, the amended one B.9). The design was
first written for core-04, the syntax `0.4.0` that the crate's writer wrote
up to vcon 0.4.27, where the members named below as `originator`,
`party_history` and the transfer members are on the dialog; core-05 moves
them to Session and Event Objects. A vCon is erased by the rules of the
syntax it is stored in: [a vCon of 0.5.0](#a-vcon-of-0-5-0) has rules of
its own, below, and the list and the first table here are those of a vCon
of 0.4.0.

- `parties` is an array of party objects. The members both drafts define
  (section 4.4 of core-05, 4.2 of core-04) are `tel`, `sip`, `stir`,
  `mailto`, `name`, `did`, `validation`, `gmlpos`, `civicaddress`, `uuid`,
  `type`, `org` and `dept`. A producer may add members of its own, such as
  [`voice_speaker`](@/docs/voice-signal.md).
- In a vCon of 0.4.0, everything else points at a party by its **index in that array**: a
  dialog's `parties` (one index, or an array with one entry per channel,
  an entry being an index, an array of indices mixed into the channel, or
  `null` for a channel with no party), its `originator`, `transferee`,
  `transferor` and `transfer_target`, its `party_history` entries (a
  `party`, a `time` and an `event`), and an attachment's `party`.
- An analysis names the dialogs it was derived from by `dialog`, an index
  or an array of indices.
- A dialog may have its content inline (`body`, `encoding`) or outside the
  server (`url` and `content_hash`), and a `session_id` per party.

Two consequences shape the design. **An index is a position.** Removing a
party from the array would move every later index and make every
reference wrong, so a party is replaced in place and never removed.
**The server can attribute only what a vCon attributes.** It cannot find
Alice's name inside Bob's words in a transcript, or in an analysis that
names no dialog.

### What the first version will erase

Party `i` is the party the request names. A dialog **names** `i` when `i`
is in its `parties`, `originator`, `transferee`, `transferor`,
`transfer_target` or `party_history`. It is **alone** when `i` is the only
party it names, and **shared** when it names another party too, which
includes a recording with one channel for each of two parties.

| Part | Rule | First version |
|---|---|---|
| `parties[i]` | the object | Every member is removed; the object stays in its place as `{}` |
| A dialog alone with `i` | `parties` and the other members above | Kept: `type`, `start`, `duration`, `parties`, `originator`, `mediatype`, `disposition`, the members that hold only an index (`recordings`, `recording_set`, `original`, `consultation`, `target_dialog`, `transferee`, `transferor`, `transfer_target`), and `voice_signal`. Every other member is removed, extensions included |
| A dialog shared with another party | the same | Refused with `party-shared`, unless the request says `"shared": "erase"`; then it is treated as alone, and the other party's content in it is lost too |
| An analysis whose `dialog` names only erased dialogs | `dialog` | Kept: `type`, `dialog`, `attachment`, `vendor`, `product`, `schema`, `mediatype`. Every other member is removed |
| An analysis whose `dialog` names an erased dialog and one that is not | `dialog` | Shared, as a dialog is |
| An analysis with no `dialog` | | Not erased; its index is listed in the answer as not attributed |
| An attachment whose `party` is `i` | `party` | Kept: `purpose`, `start`, `party`, `dialog`, `mediatype`. Every other member is removed |
| An attachment that names an erased dialog but another party | `dialog` | Shared, as a dialog is |
| An attachment with neither `party` nor `dialog` | | Not erased; listed as not attributed |
| `subject`, `group`, `amended`, `redacted`, other top-level members, other parties | | Not touched |

The rule for a dialog, an analysis and an attachment is an allow-list, not
a deny-list: a member the rule does not name is removed, so a member a
producer invented cannot carry the party's data through.

### A vCon of 0.5.0

A vCon that says `"vcon": "0.5.0"`, or says no version and has a member
only core-05 defines (`sessions`, `events`, `redacted_from`,
`amended_from`, `redacted_strings`), is erased by core-05's party model,
and the version the erasure writes keeps every rule the reader holds a
vCon of 0.5.0 to. A vCon of 0.4.0 is erased by the table above, as before,
and stays a vCon of 0.4.0.

In core-05 a party is named, by index, by a session's `parties` and
`originator`, by an event's `party`, `transferee`, `transfer_target` and
`contributors`, by a dialog's `parties` and by an attachment's `party`. A
dialog **names** `i` when its own `parties` does, when a session that
lists the dialog names `i`, or when an event of `i` points at the dialog.
Shared and alone mean what they mean above.

| Part | Rule | What the erasure does |
|---|---|---|
| `parties[i]` | the object | Every member is removed; the object stays as `{}` |
| A session that names `i` | `parties`, `originator` | Kept: `start`, `duration`, `parties`, `originator`, `dialog`, and of each entry of `sessions` its `session` and `type`. Every other member is removed: the `session_id`, a reference's `description`, extensions |
| An event that names `i` and has only the members core-05 gives an event's indices and time | `party`, `transferee`, `transfer_target`, `contributors` | Not touched: `type`, `time`, `sessions`, `party`, `dialog`, `channel`, `contributors`, `transferee`, `transfer_target`, `consultation`, `target_session` say when and between which indices, and nothing else |
| An event that names `i` and has any other member | the same | Removed from `events` whole: the `button` of a key event is what the party pressed, and a member of an extension is not known. Nothing in a vCon points at an event by index, so none moves |
| A dialog that names `i` | above | Kept: `type`, `start`, `duration`, `parties`, `mediatype`, `disposition`, `voice_signal`. Every other member is removed |
| An analysis of an erased dialog, session, attachment or analysis | `dialog`, `sessions`, `attachment`, `analysis` | Kept: `type`, `dialog`, `sessions`, `attachment`, `analysis`, `vendor`, `product`, `schema`, `mediatype`. An analysis of an erased analysis is erased too, however long the chain |
| An attachment of `i`, or of an erased dialog or session | `party`, `dialog`, `session` | Kept: `purpose`, `start`, `party`, `dialog`, `session`, `mediatype` |
| An entry of `redacted_strings` | every `__REDACTED_REF_n` that named it was in a member the erasure removed | Its `orig` is removed; `ref` and `type` stay. An entry still referenced from text that stays is not touched |
| `subject`, `redacted_from`, `extensions`, `critical`, other top-level members, other parties | | Not touched |

A session, an analysis or an attachment that is shared is refused with
`party-shared` unless the request says `"shared": "erase"`, as a dialog
is. The answer and the problem list `sessions` and `events` beside
`dialog`, `analysis` and `attachments`: for `events`, the indices in the
version that was read of the events that were removed.

The new version is marked `"redacted_from": {"type": "party-erasure"}`,
the member core-05 has in place of `redacted`; a `redacted_from` that is
there already is kept. A vCon with `amended_from` is refused with
`erasure-unsupported`, as one of 0.4.0 with `amended` is.

The new version's `updated_at` is the time of the erasure, by the
server's clock, in UTC and to the second (`2026-11-05T04:03:02Z`):
section 4.1.6 of core-05 says an unsigned vCon's `updated_at` should be
updated as the vCon is modified. An `updated_at` that is there is
replaced where it is; one that is not is added before the mark.
`created_at` does not change. An erasure that finds nothing left to
erase writes no version and so sets no time. A vCon of 0.4.0 keeps its
`updated_at`, or its lack of one, as before.

What the first version will **not** erase, and the answer will say so where
it can:

- A name, a number or a voice in the content of a dialog or an analysis
  that is not erased. The server searches no text for identifiers.
- A shared recording's other channel, and a recording mixed into one
  channel. Taking one party's voice out of a shared recording needs the
  audio decoded and re-encoded, and the server never opens audio
  ([the signal of each audio
  recording](@/docs/storing-vcons.md#the-signal-of-each-audio-recording)).
  So the design refuses, or erases the whole dialog's content; there is
  no third thing the server can do. A caller that wants a party's voice
  erased from a two-party call sends `"shared": "erase"`, and the other
  party's side is lost with it.
- What a `url` points at. The new version drops the `url` and the
  `content_hash` of an erased dialog, but the file stays where it is. The
  answer lists the erased dialogs that had a `url`, so the operator can
  delete the files.
- Another vCon that references this one (`amended_from`, `redacted_from`;
  `amended`, `redacted` and `group` in 0.4.0), and another vCon of the
  same person.

## The unit of erasure

**Question 1 of the issue:** a per-party data key, with the party's parts
sealed under it inside the body, or a per-party sidecar sealed apart from
the body?

**The design:** neither. The party's parts are removed by rewriting, and
keys are destroyed per version, as they are today.

| Question | Per-party key inside the body | Sidecar | The design: rewrite, destroy the old versions' keys |
|---|---|---|---|
| Changes the sealed body format | Yes: the body becomes a set of sealed parts | Yes, unless the body is rewritten at each store | No |
| Keeps "stored exactly as received" | No: the server must take the vCon apart at store | No: it must strip the party's members at store | Yes for every version but the one an erasure writes |
| Works on a signed vCon | No: the signature covers the bytes the server would split | No | No: refused |
| Old bodies stay readable | Only with a second reader for the old form | Yes, but the identifiers stay in them until they are rewritten | Yes |
| Adds keys to back up and rotate | One per party per version | One per party | None |
| Leaves history | Yes: other versions keep their other content | Yes | No: older versions of the uuid are destroyed |
| What the key deletion proves | The party's parts are unreadable | The same | Every older version is unreadable; the new one holds a placeholder |

Why the design takes the third column:

- **The server never takes a vCon apart.** Every part of today's server
  that reads a body, the masked view, the reveals and the search, reads
  the whole sealed body. A per-party key makes the body a set of sealed
  parts, which changes each of them and the format of every stored
  version. It also ends the rule that a read returns the bytes that were
  sent, and a signed vCon cannot be split at all.
- **The keys that exist are enough.** Each version already has a data key
  that nothing else shares, and a purge already destroys it atomically
  and durably. What an erasure adds is a new version that holds no data of
  the party, and the destruction of the keys of the versions that do.
- **The cryptographic surface stays small.** The sealed body format, the
  wrapping, the rotation and the purge are the things the September 2027
  outside review is to read
  ([an outside review of the
  cryptography](@/docs/production-checklist.md#an-outside-review-of-the-cryptography)).
  The design adds a way to use them, not a new one.

What it costs: this is crypto-shredding in the sense that a purge is. A key
is destroyed, and the ciphertext it opened is unreadable. It is not
crypto-shredding in the sense of a key that is the party's. And the history
of the uuid is cut: every older version goes.
[The design cuts the history](#how-an-erasure-runs) because the server
cannot tell whether party `i` of an older version is the same person; that
is a real loss of non-party data, and the second of the open questions.

The alternative the design rejects but does not forget: a per-party key
would be the right unit if the project ever stores vCons as sets of parts
for other reasons, such as encrypted per-field search. Then the erasure
becomes the deletion of a key row, and the rewrite is not needed.

## How an erasure runs

The design follows the two operations that exist: the replace, which writes
a new version under `If-Match`, and the purge, which destroys keys.

1. **Check, in memory.** Read the current version. Refuse if it is signed
   or encrypted, if the uuid is under a legal hold, deleted or purged, if
   the version is not the one `If-Match` names, if the vCon has an
   `amended_from` member (`amended` in a vCon of 0.4.0), or if the body is
   not one JSON object. Find the
   party's parts by the table above, and refuse if a shared part exists and
   the request did not allow its erasure. The plaintext stays in the
   process's memory, which is locked against swap and kept out of core
   dumps ([security](@/docs/security.md#in-memory)).
2. **Make the new body.** Edit the text of the body so that each byte
   outside the erased spans is the byte that was there. The design does
   not parse and write the whole object again: that would reorder members
   and rewrite the text of numbers, and then "the rest of the vCon is
   untouched" would hold only in meaning. The new body is gzipped if the
   version it replaces was.
3. **First transaction**, as a replace does it, but with no check of the
   tenant's quota, since an erasure must not be refused for a tenant that is
   full: a count of the wrap of the tenant key, and a row that names the
   write in progress.
4. **Write the new object** under a new data key, wrapped under the tenant
   key, as a replace does.
5. **Second transaction**, which is the whole effect:
   - the checks of step 1 again, now under the lock: a hold that was set,
     a replace that won, or a delete, ends the request with a refusal;
   - the new version is inserted and made current. Its `stored_at` is the
     replaced version's, and the vCon's renewal time is not touched
     ([below](#legal-holds-retention-and-consent));
   - every other version row of the uuid is deleted, with its wrapped key,
     as a purge deletes it. A row the sweep deleted first is not an error;
   - the audit records are written: one `purge` for each version deleted,
     then one `erase_party`;
   - commit.
6. **After the commit**, as after a purge: remove the old objects, rewrite
   the pack files that held old versions, and checkpoint and truncate the
   write-ahead log.

### Failure modes

| The crash or failure is | What is left |
|---|---|
| Before the first transaction commits | Nothing changed |
| After it, before the object is written, or after the object, before the second commit | The old versions, whole. The new object has no row, and start-up recovery removes it, as it removes one a failed replace leaves |
| After the second commit, before the old objects are removed | The erasure is done: no wrapped key of an old version is left in the catalog. The old objects are ciphertext no key opens, and start-up recovery removes them |
| After the commit, before a pack file is rewritten | The same for the packed versions: the file is listed as pending, and start-up recovery or the next sweep rewrites it |
| After the commit, before the checkpoint | The checkpoint is owed and made by the next purge or the next start; until then pages that held the old keys may stay in the write-ahead log, as after a purge today |
| `limit-reached` (the tenant key's wrap count is at its limit) | The erasure is refused, as a replace is. The operator rotates the key and the caller tries again |
| The object cannot be written | The request answers `internal` and nothing is changed |

So an erasure is all or nothing at one commit, as a purge is, and what
follows the commit is cleaning of data that no longer has a key. The test
strategy below puts a fault at each of these points.

**Idempotent.** An erasure of a party that is already `{}`, when every part
the request would erase is already erased, writes no new version, deletes
nothing, and answers as if it had: the same `ETag`, with nothing in the
answer's lists. It is still recorded. A caller that retries after a lost
answer, with the `If-Match` it sent first, gets `precondition-failed`,
because the version it named is gone: the tag it needs is the current one,
which a `GET` shows, with the placeholder in place.

**Concurrent.** A replace and an erasure of one uuid are settled in the
catalog, as two replaces are: one wins and the other is refused with
`precondition-failed`. This matters more than for a replace, because the
index means a different party in a version a replace has reordered:
`If-Match` is what keeps the erasure on the party the caller meant.

## A vCon that stays a vCon

**Question 2 of the issue:** how does the vCon stay valid, and its hash
chain and signatures honest?

**What hash chains exist.** The server keeps none per vCon. The hash trees
it keeps are the audit logs'. An erasure appends records to a log and
never edits one, so the trees and their signed checkpoints stay honest
([the hash tree and signed
checkpoints](@/docs/audit-logs.md#the-hash-tree-and-signed-checkpoints)).
A vCon's own hashes are `content_hash` members of dialogs, analyses and
attachments, which say what an outside file or an inline body hashes to.
The new version drops the `content_hash` of what it erases, and keeps the
rest, which still match what they hash.

**A signed or encrypted vCon is refused.** The signature of a JWS covers
the payload the server would have to change, and the server has no key to
sign again. A JWE cannot be read. The design answers the existing
[`immutable`](@/problems/immutable.md) (409), whose reason is the same, and
the answer says that the only erasure of such a vCon is the whole one, by
a delete and a purge. A way to erase a party of a signed vCon would need
the producer's cooperation, or a form that keeps a signature over what is
left; neither exists in the draft this page read, and the design does not
invent one.

**A shred is a new version.** The `ETag` of a version is its name, and a
strong validator must change when the bytes change, so the rewrite cannot
replace a version's bytes in place. The new version has a new id and a
new `ETag`. A reader of the old `ETag` gets `precondition-failed` on a
replace, as after any replace. Versions are not edited; an erasure writes
one and destroys others.

**What the placeholder is.** The design uses only what the draft already
has for redaction, as the `vcon` crate's writer renders it (core-05
section 4.1.8, `redacted_from`, and Table 5 for the members of a dialog;
core-04 has the same as `redacted`, in its section 4.1.8 and Table 1):

- the party object becomes `{}`, which is what the writer leaves when a
  party is removed, so no index moves;
- an erased dialog keeps its type and its shape and loses its content;
  the writer accepts a dialog, analysis or attachment with no content only
  in a vCon that has a `redacted_from` member (a dialog that keeps nothing
  but its type is the one exception), and so the new version gets one:
  `"redacted_from": {"type": "party-erasure"}`. The draft's
  Redacted_from Object may have only its `type`, which the crate documents
  as "the less redacted version is not available or does not exist". The
  design never names a less redacted version, because there is none;
- if the vCon already has a `redacted_from` member, it is kept as it is.
  If it has an `amended_from` member, the writer refuses a vCon that has
  both, so the erasure is refused with `erasure-unsupported`;
- a vCon of 0.4.0 gets `"redacted": {"type": "party-erasure"}`, the
  member core-04 has for the same thing, and one with `amended` is
  refused. The reader refuses `redacted` in a vCon of 0.5.0, so each
  version is marked in its own syntax.

An example of the effect, for the erasure of party 0 of a vCon whose
dialogs are a text message from party 0 and a recording of both, in one
session of both parties, with `"shared": "erase"`. Before:

```json
{
  "vcon": "0.5.0",
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "created_at": "2022-06-21T13:53:00-04:00",
  "parties": [
    {"tel": "+15555550100", "name": "Alice"},
    {"tel": "+15555550101", "name": "Bob"}
  ],
  "sessions": [
    {"start": "2022-06-21T17:53:26.000+00:00", "parties": [0, 1],
     "dialog": [0, 1]}
  ],
  "dialog": [
    {"type": "text", "start": "2022-06-21T17:53:26.000+00:00", "parties": 0,
     "mediatype": "text/plain", "body": "Hello", "encoding": "none"},
    {"type": "recording", "start": "2022-06-21T17:53:30.000+00:00",
     "duration": 33.12, "parties": [0, 1], "mediatype": "audio/x-mp3",
     "url": "https://media.example.com/ab_call.mp3",
     "content_hash": "sha512-GLy6IPaIUM1GqzZqfIPZlWjaDsNgNvZM0iCONNThnH0a75fhUM6cYzLZ5GynSbahNBmA_UbvbeNTb9IhDDJVrg"}
  ],
  "analysis": [],
  "attachments": []
}
```

After, as the server writes it, with each byte outside the erased spans
as it was, and the added `updated_at`, the time of the erasure, and
`redacted_from`. The session keeps its members, which hold only indices
and a time:

```json
{
  "vcon": "0.5.0",
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "created_at": "2022-06-21T13:53:00-04:00",
  "parties": [
    {},
    {"tel": "+15555550101", "name": "Bob"}
  ],
  "sessions": [
    {"start": "2022-06-21T17:53:26.000+00:00", "parties": [0, 1],
     "dialog": [0, 1]}
  ],
  "dialog": [
    {"type": "text", "start": "2022-06-21T17:53:26.000+00:00", "parties": 0,
     "mediatype": "text/plain"},
    {"type": "recording", "start": "2022-06-21T17:53:30.000+00:00",
     "duration": 33.12, "parties": [0, 1], "mediatype": "audio/x-mp3"}
  ],
  "analysis": [],
  "attachments": [],
  "updated_at": "2026-11-05T04:03:02Z",
  "redacted_from": {"type": "party-erasure"}
}
```

A vCon of 0.4.0 is erased the same way, without the session and
`updated_at`, and is marked `"redacted": {"type": "party-erasure"}`.

**What a reader sees.** The new version, as any version: a `GET` returns
it. A reader sees `{}` where party 0 was, dialogs with their times and
types and no content, and `redacted_from` naming `party-erasure`. It never sees
the erased content, because the older versions are gone and the new one
never held it. The [masked view](@/docs/http-api.md#masked-view) will show
the party as erased; its rule and its cases are one file the console and
the terminal UI both read, so that is a change to the cases.

**Whether it validates.** The server today checks the form, the uuid, the
creation time and `critical`
([what is checked](@/docs/storing-vcons.md#what-is-checked)); it checks
no schema, and an erasure does not store through that path. The design's
claim is that the result is a vCon the writer of the `vcon` crate would
write for a redaction. That is a claim for a test to hold, not one this
page can: the conformance test below reads each result with
`vcon::read::inspect` and compares its shape with what the writer makes
for the same removals. The April 2027 conformance suite of the draft's
rules is on the [roadmap](@/docs/roadmap.md).

**Tenant checks do not run again.** `analysis_sources`, `voice_metadata`
and `signatures.require` are checks of what a client sends. The erasure
keeps the members the first two read (`dialog`, `vendor`, `voice_signal`),
so a vCon that passed them would pass them again, but it does not ask.

## Identity across vCons

**Question 3 of the issue.** A party is an object of one vCon. The server
has no table of people: it cannot say that the `tel` of one vCon's party 2
is the person of another's party 0, and a shared line or a second number
would make any guess wrong.

**The design:** the first version erases by `(uuid, party index)`. The
request names both.

What "erase this person" needs, and the design does not build:

- a lookup from an identifier to the vCons that hold it. The roadmap's
  August 2027 item plans per-tenant blind (HMAC) indexes of party phone,
  email and name; it has no page yet;
- a decision of who is the same person, which no index makes. Two parties
  with one `tel` may be two people;
- a preview and a confirmation, because the erasure is irreversible, and a
  bulk one needs a way to see what it will touch first.

**What the operator can do today** is search for the identifier, which
scans a time window of vCons in memory and names each vCon and the part it
matched, then read each candidate's parties with a reveal, which is
recorded, find the index, and erase each `(uuid, index)`
([search](@/docs/search-text.md), [reveals](@/docs/audit-logs.md#reveals)).
It is slow and it is the operator's judgment of who is who, and that is
why it is not hidden in a route.

**Rejected:** an "erase by identifier" route that scans. It would take the
search's cost for each request, it would decide identity by string
equality, and it could not show what it would erase before it did.

## What the audit log holds

**Question 4 of the issue:** an action `erase_party` with the party index,
never the content, in the leaf format that already has optional members.

**The design:** the action is `erase_party`, in the tenant's log. The
record's members are:

| Member | Holds |
|---|---|
| `actor` | the key that asked |
| `action` | `erase_party` |
| `target` | the uuid, then `/`, then the party index in decimal: `<uuid>/0` |
| `version` | the new version, or the current one for an erasure that changed nothing |
| `status` | the status answered: 200, or the refusal's, such as 409 for a hold |

Each version the erasure destroys also gets a `purge` record, with the
uuid as `target` and that version as `version`, as a delete's purge does.
So `vcon-server check`'s count of purges that wait for a key rotation
includes them, and `rotation_warn` applies, with no new code.

**Does the party index fit the leaf?** The leaf's members are `at`,
`actor`, `action`, `target`, `version`, `status`, `counted`, `count` and
`closes`, and, in the second form, `purpose` and the signer's `kid`, `alg`
and `check`. None is for a party. `target` can hold it: the log already
composes a `target` from parts for other actions (for `settings_set`, the
tenant id and the names of the settings changed after a `/`; for
`membership_grant`, the user id, the tenant and the roles joined by `/`
([a record](@/docs/audit-log-records.md#a-record))). The design takes that,
and changes no leaf form and no catalog column.

**Rejected:** a new member `party`, in a third leaf form. It is cleaner,
and `target` stays a bare uuid for every action on a vCon. It also costs
what the signer's member cost in 0.4.23: a catalog schema bump (16 to 17,
PostgreSQL 21 to 22), a migration, a row on the
[formats page](@/docs/on-disk-format.md#the-formats), and an earlier
verifier that reports a break at the first erasure. The price of the
design's choice is a different one: the documented filter that finds a
vCon's records by `select(.target == $uuid)`
([read the audit logs](@/docs/read-audit-logs.md)) does not match an
`erase_party` record, which has to be found with the action or a prefix.
The owner decides which price to pay.

**Since built:** the party index stays in `target`, and the third leaf form
came with another member, the `fingerprint` of the party erased, which an
erasure run again after a restore needs (see
[what was built](#what-was-built)). The catalog schema bump, the migration
and the earlier verifier's break are the ones this paragraph names.

**Does an audit record hold the party's data today?** The members above
hold none. `actor` is a key id, a user id (never a label, issuer or
subject), `sweep` or `cli`; `target` is a uuid, a tenant, key or user id,
the window of a search or the settings' names; no member holds a value of a
party object. Two members hold a value a person outside the server chose:
`purpose`, a token the reader chose, and the signer's `kid` and `alg`, the
values the signed vCon's own header claims, cut at 32 and 128 characters.
A producer that signs with a key named for a person would put that name in
the record of the store, and the log is a hash tree whose past records the
design does not rewrite. That is a residual of the log, stated under
[what erased means](#what-erased-means). An `erase_party` record's
`fingerprint` is computed from the party object, under a key derived from
the tenant key: it names no one to a reader of the log, and once the
tenant key of its time is destroyed by a rotation, no one can test a party
against it.

## Legal holds, retention and consent

**Question 5 of the issue:** the hold's problem, and whether retention, live
retention and consent interact with an erasure.

- **A legal hold refuses the erasure.** The answer is the existing
  [`under-hold`](@/problems/under-hold.md) (409), recorded as an
  `erase_party` with status 409, and it is given before anything is
  written and again under the lock of the second transaction. The page of
  the problem will say that a request to erase part of a vCon, as well as
  the removal of a tenant, is refused with it. Nothing over HTTP passes a
  hold, as today. The reason is the one a hold has for a purge: a hold
  exists to keep what it covers, and an erasure destroys every older
  version of the uuid.
- **An erasure purges earlier than the retention rule does.** Today a
  version is purged only when it is hidden and its period has passed (a
  removal of a tenant aside). An erasure purges the older versions of a
  live vCon at once. The hold is the check that stands where the period
  was.
- **Retention keeps its clock.** The new version takes the replaced
  version's `stored_at` and the renewal time stays, so an erasure does not
  extend the life of what is left: a replace starts the `live_retention`
  period again, and an erasure is not a replace in that sense. The record
  in the log has the true time.
- **Live retention and consent are independent.** An erasure leaves the
  consent record as it is and does not revoke it, and a revocation does not
  erase anything: the record's `purposes` and `scope` govern who may read,
  and the erasure governs what there is to read. The `granted_by` of a
  record is free text; the server cannot know that it names a party, so
  the design advises producers not to put a name there.
- **An erasure of a deleted vCon is refused with `gone`**, as a consent
  record's routes are. A deleted vCon's versions stay for legal reads until
  the retention period ends, with the party's data in them. Today's way to
  erase it earlier is the one that exists: a key with the `legal` scope
  restores it, a key with `delete` erases the party, and a delete follows.
  The erasure destroys the older versions at its commit, and only the
  placeholder version is then kept for the retention period. The design
  adds no route for a deleted vCon, and the owner may want one.
- **Purge of a vCon that was erased** is the purge of any vCon. Its
  placeholder version is purged by the rule, and nothing special marks it.
- **A vCon that expires or is deleted after an erasure** does so as any
  other.

## Backups, exports and replicas

**Question 6 of the issue:** the shredded key must also leave the backups'
key material, or the guarantee is stated honestly.

**The design states it honestly, because it cannot do otherwise.**

A backup is the data directory, which holds each version's sealed object
and its wrapped data key, and the master key file kept apart
([back up and restore](@/docs/backup-and-restore.md)). A backup taken
before an erasure holds the old versions and their wrapped keys. Anyone who
has that backup and the master key of its time can read the party's data.
No key can be removed from a copy the server does not hold. A per-party
key would be in the same position: it would be in the catalog, and the
catalog is in the backup.

What is true, then:

- **The live system, and every backup taken after the erasure's commit,
  hold no key of the erased versions.** A backup copies each catalog as one
  commit left it and the files the copy names, so a backup begun after the
  commit holds neither the rows nor the objects.
- **A backup taken before the erasure holds the data until it is
  destroyed, or its keys are.** The operator has the two choices that exist
  for a purge: destroy the old backups on a schedule that meets the
  operator's rule, or rotate the tenant key and the master key and destroy
  every copy of the old master key, which makes those backups unreadable, and
  with them everything else in them. [What a key rotation does to
  backups](@/docs/operations.md#what-a-key-rotation-does-to-backups) says
  that, and the rotation's own test, `crates/vcon-server/tests/rotation.rs`,
  plays it with a copy of the data directory. The erasure's `purge` records
  count in the report `vcon-server check` gives of purges awaiting
  rotation, so the operator is told. With the root key in OpenBao or Vault
  the second choice is not a rotation: the backups open until the service's
  key of their time is deleted
  ([what opens an old backup](@/docs/openbao-transit.md#what-opens-an-old-backup)).
  A backup [sealed to a custodian](@/docs/sealed-backups.md) (since 0.7.0)
  is no different: the erased data is in it, for a custodian and an operator
  together, until it is destroyed. Destroying every copy of the private seal
  keys it was sealed to makes it unreadable, with every other backup sealed
  to them.
- **A restore from a backup taken before an erasure brings the data back.**
  The restore brings back everything as of the backup, and the audit
  records of an erasure made after it are gone. The design cannot prevent
  it. The operator keeps an export of the audit log made before the
  restore, and runs `vcon-server audit erasures-missing` on the restored
  data directory with the server stopped: it lists the erasures made after
  the backup that the restored vCons miss, with the deletions and key
  revocations the restore undid and the `export` runs whose files are
  outside the server, and `--apply` erases each missing party again,
  recorded with the actor `restore`
  ([back up and restore](@/docs/backup-and-restore.md#erasures-a-restore-undid)).
  A record names the uuid and the party's index; from the release after
  0.4.25 it also states the party's fingerprint, so the command refuses
  a party at that index that is not the one erased, as in a vCon replaced
  after the backup. A record of 0.4.24 or 0.4.25 has no fingerprint: the
  command runs it again only with `--trust-index`, once the operator has
  read the restored vCon and seen that party `i` is the party meant.
- **Exports are outside the server.** `export parquet` writes each version's
  sealed body, which is unreadable after the key is destroyed, and, at the
  metadata level `full`, the parties' addresses and names in clear. An
  erasure does not reach a file made earlier. The operator finds the files
  by the `export` records in the log and removes them
  ([export](@/docs/export-parquet.md)).
- **Objects in a bucket, and a replica or a dump of PostgreSQL.** A purge
  sends `DeleteObject`; what the storage service keeps after that, in
  replicas or its own backups, the server cannot see
  ([on an S3 bucket](@/docs/retention-and-holds.md#on-an-s3-bucket)). A dump
  of the PostgreSQL catalog is a backup
  ([catalogs in PostgreSQL](@/docs/postgres-catalog.md)). The same two
  choices apply. On PostgreSQL the deleted rows leave the table files when
  the server runs `VACUUM` (with the `MAINTAIN` grant of schema version 7) or
  autovacuum does.

**How the operator proves an erasure.** The server can show: the
`erase_party` record and the `purge` records, in a hash tree whose signed
checkpoints the operator keeps outside the server; a `GET` of the vCon that
shows the placeholder; and a `vcon-server check` that finds no damage. It
cannot show that a copy it never held is gone. That is an inventory of the
operator's backups, exports and replicas, and the destruction of the keys
that open them. A key rotation is recorded as `rekey_tenant` and
`rekey_master`; those records show the rotation was made and not that an
old master key file was destroyed.

**Key lifecycle under the design.** The server makes a data key for each
version at write, wraps it under the tenant key, and counts the wrap
against the tenant key's limit of 2^32. An erasure makes one new data key.
It destroys the wrapped keys of the old versions by deleting their rows. A
tenant key rotation rewraps the data keys that remain. No key is added to
the hierarchy.

## What erased means

For the threat model the design assumes the one the
[assurance case](@/docs/assurance-case.md#threat-model) states, and adds
nothing to it.

| Who | After an erasure, can they read the party's data? |
|---|---|
| A key of the tenant, of any scope, `legal` included | No: the current version holds a placeholder and no older version exists |
| Someone who takes the running server's disk after the commit | No: the wrapped keys' rows are deleted from a catalog with `secure_delete` and its log is checkpointed; the old objects are ciphertext without a key, and the new one holds no data of the party |
| Someone who takes the server's memory later | No: bodies and keys are held in locked pages, never swapped, and keys are zeroed on drop. A process that has the plaintext in memory during the rewrite is what the host's trust already covers |
| Someone with a backup, export or replica made before, and the keys of that time | Yes, everything in it |
| Someone with such a backup or replica but no key | No |
| Someone with a Parquet export made before at the metadata level `full`, and no key | The names, numbers, addresses and subjects: they are columns in clear, which no key rotation reaches. Find the files by the `export` records and remove them |
| Someone who read the vCon before | Yes, and no server can change that |

What **remains** after an erasure, and is meant to:

- the uuid, `created_at`, the number of parties, dialogs, analyses and
  attachments, and each index;
- each erased dialog's type, `start`, `duration`, `mediatype`,
  `disposition` and parties' indices, and the version's store time;
- each erased analysis's `type`, `vendor`, `product` and `schema`, each
  erased attachment's `purpose` and `start`, each dialog's `voice_signal`,
  and the times and indices of sessions and events;
- the vCon's `subject`, which the erasure does not touch, and an analysis or
  attachment that names no dialog or party, which the answer lists in
  `not_attributed`: read both, since they can name the person;
- everything about other parties and about dialogs, analyses and
  attachments that were not erased, what another party said about the
  person included;
- the placeholder and the `redacted_from` member (`redacted` in a vCon of
  0.4.0);
- the audit records of the fact, and the earlier records of the vCon's
  creation, replacements and reads, with the keys' ids and any `signer`
  they hold, and the consent record.

What is **not** said: that someone cannot be re-identified from a time, a
duration and the other parties. An erasure removes the members that
identify, not the circumstances. Whether that meets a rule of law is for
the operator; the roadmap's pages that map the server to GDPR, CCPA and
the others are planned for June 2027, and this page says nothing about
what any law requires.

## The route

A proposal, in the shape the consent and renew routes have: a sub-resource
of `/vcons/{uuid}` named for what it does, a scope that exists, the
problems of [RFC 9457](https://www.rfc-editor.org/rfc/rfc9457) with a page
each, and an audit record for every call, a refused one included.

| Part | Proposal |
|---|---|
| Route | `POST /vcons/{uuid}/erase-party` |
| Scope | `delete` (the role `records` gives it) |
| Headers | `If-Match: "<current version>"`, one strong tag, as a replace needs |
| Body | JSON: `party`, a whole number, required; `shared`, optional, the one value `"erase"`. Any other member, a null, or a number that is not a whole one is [`invalid-body`](@/problems/invalid-body.md) (422) |
| Answers | `200` with a new `ETag` and a JSON body, below |
| Recorded | `erase_party` and one `purge` for each version destroyed, in the tenant's log |

```json
{
  "version": "<the new version, as the ETag names it>",
  "party": 0,
  "erased": {"dialog": [0, 1], "sessions": [], "events": [],
             "analysis": [], "attachments": []},
  "not_attributed": {"analysis": [2], "attachments": []},
  "external": [1],
  "versions_purged": 2
}
```

The answer holds indices and counts only: no content, no member's value,
and no uuid beyond the one in the path. `external` lists erased dialogs
that had a `url`, whose files the server cannot erase.

**The scope.** `delete` is the scope that erases a whole vCon, and
`records` is the role for a person who keeps records. A producer's `write`
key must not be able to destroy data, so `write` is wrong. `legal` is for
the person who holds, not the one who destroys. **Rejected:** a new scope
`erase`. It would separate the duty cleanly, and it would add a scope to
every key, role, role cap, the console and the OpenAPI document for a
distinction that `delete` already makes. The open questions ask the owner.

**The refusals.** The existing ones are
[`unauthorized`](@/problems/unauthorized.md) (401),
[`forbidden`](@/problems/forbidden.md) (403),
[`bad-path-uuid`](@/problems/bad-path-uuid.md) (400),
[`not-found`](@/problems/not-found.md) (404) for a uuid never stored,
[`gone`](@/problems/gone.md) (410),
[`precondition-required`](@/problems/precondition-required.md) (428),
[`precondition-failed`](@/problems/precondition-failed.md) (412),
[`immutable`](@/problems/immutable.md) (409) for a signed or encrypted
current version, [`under-hold`](@/problems/under-hold.md) (409),
[`limit-reached`](@/problems/limit-reached.md) (503) and
[`rate-limited`](@/problems/rate-limited.md) (429). The design adds three,
each with a page and a status, none repeating any part of the vCon:

- `party-not-found` (404): the version has no party at that index;
- `party-shared` (409): a session, dialog, event, analysis or attachment that the
  erasure would touch is shared; the answer lists their indices and the request
  may be sent again with `"shared": "erase"`;
- `erasure-unsupported` (422): the vCon is not one JSON object, or has an
  `amended_from` member (`amended` in a vCon of 0.4.0), or a member name
  twice where the erasure reads.

Since 0.6.3 a tenant's directory that takes no more files is
[`directory-full`](@/problems/directory-full.md) (507). Since 0.7.4 the vCon
takes room among
[the bodies held at once](@/docs/configuration.md#the-bodies-held-at-once), and
without room the answer is [`unavailable`](@/problems/unavailable.md) (503) with
`Retry-After`.

**MCP.** No tool, as no tool sets a consent record. The destruction of data
is for a person who sent an HTTP request.

### Names it adds

Each of these is in the code, the contract files, the OpenAPI document and
the problem pages. A test holds the page to that, so a name the page lists
that no file has fails.

| Kind | Name | What it is |
|---|---|---|
| route | `POST /vcons/{uuid}/erase-party` | the request that erases one party's data from the current version |
| action | `erase_party` | the audit action of that request |
| problem | `party-not-found` | the version has no party at that index |
| problem | `party-shared` | a shared session, dialog, event, analysis or attachment would be touched |
| problem | `erasure-unsupported` | the vCon cannot be rewritten: it is amended, or not an object |
| type | `party-erasure` | the `type` of the `redacted_from` member the new version carries (`redacted` in a vCon of 0.4.0) |

## What changes in the formats

**Neither a new sealed-body format, nor a new catalog schema.** The
[formats](@/docs/on-disk-format.md#the-formats) the design touches are
the following, and it changes none of them:

| Format | Version | Changed by the design |
|---|---|---|
| `envelope` | 1 | No: the new version is sealed as any is |
| `key-wrap` | 1 | No |
| `catalog` | 16 | No: a version row, a deleted row and an audit row |
| `postgres` | 21 | No |
| The audit leaf | forms 1 and 2 | No: `erase_party` has no purpose and no signer, so it is form 1 |
| `parquet-storage`, `export-manifest`, `export-columns` | 1 | No |

*As built:* the erasure's `fingerprint` added a third leaf form, so
`catalog` is 17 and `postgres` 22 from release 0.4.26
([what was built](#what-was-built)).

Two contracts grow: the HTTP API gains a route, and the audit contract
gains an action, which the project counts as additive
([stability](@/docs/stability.md#the-audit-records)).

**What an older binary does with such data.** The design expects it to
open the data directory, since no version rose: a build refuses only a
version newer than its own. A vCon that has an erased party reads as any
vCon, with `{}` where the party was. The audit export's line reader keeps
an action as text, and the verifier computes a leaf from the members of
the record, so it should not care that it does not know the action. The
design does not assert that: the audit pull request adds a test that
verifies the export of a log holding the action with the release that does
not have it.

## How it will be tested

The repository's rules are test first, then faults injected
([AI policy](https://github.com/NormB/vcon-server/blob/main/AI_POLICY.md),
[how the code is tested](@/docs/development.md#how-the-code-is-tested)):
each behavior's test is written before the code and seen to fail for the
right reason, then the code is broken on purpose, one fault at a time, and
the tests must fail for each.

- **The rewrite, as a function of bytes.** Fixtures: the five examples of
  the draft the `vcon` crate keeps, and vCons made with the crate's writer.
  Properties, in the style of `crates/vcon/tests/write_properties.rs`: the
  bytes outside the erased spans are the input's; every index in the output
  resolves; no member of party `i` survives; the output is read by
  `vcon::read::inspect`; the rewrite of an output is the output. Each
  refusal is a case: signed, encrypted, amended, not an object, duplicate
  members, a shared part without `"shared": "erase"`.
- **The conformance of the shape.** The shapes of `{}`, of an erased
  dialog and of the `redacted_from` member (`redacted` in 0.4.0) are
  compared with what
  `vcon::write` makes for the same removals.
- **The store, with the hooks it has.** The store's tests can stop a write
  between its first transaction and its object and between the work done
  outside the lock and the transaction that confirms it. They add a stop at
  each row of the failure table above, and after each one reopen the store
  (so that start-up recovery runs) and assert: the new version is whole or
  absent; once the second commit is made, no `wrapped_key` of another
  version of the uuid is in the catalog; `check` finds no damage; no
  object is left. The model is the purge's tests and
  `store/pack_pending_tests.rs`.
- **Conformance on every backend.** `backend/conformance.rs` runs one suite
  against the local catalog, the local catalog with Parquet storage, S3 and
  the PostgreSQL catalog. The erasure's checks go in that suite, so they run
  on each: the hold, `If-Match`, the kept `stored_at`, the old versions and
  their keys gone, the records, idempotence, a packed old version and the
  wrap limit.
- **The route**, in the style of the renew route's tests: each scope, the
  missing key, a bad uuid, an unknown and a deleted uuid, each problem, the
  recording of a refusal, and that no answer repeats content.
- **The rotation, end to end.** `tests/rotation.rs` copies the data
  directory, purges a vCon, rotates, destroys the old master key and tries
  every key that remains. It gains an erasure, and shows that the copy
  taken before it cannot open the erased version afterwards, and that it
  can before.
- **Faults.** Each of these breaks one thing, and a test must fail: skip
  the hold check; check the hold only before the lock; leave an old
  version's row; leave an old pack file; keep an old object; give the new
  version the time of the erasure; renew the vCon; drop `If-Match`;
  remove the party from the array instead of replacing it; keep `url`;
  keep a member a producer invented; record the party's value in the
  record; write the record before the commit; skip the checkpoint.

## The pull requests

In order. Each lands with its tests, and each says in its description
which of the questions it settles.

1. **The rewrite.** A module of the server (not of the public `vcon`
   crate, whose API is a promise) that takes a body, a party index and the
   `shared` choice, and returns the new body and what it erased, or a
   refusal. No store, no route. It must prove the properties above on
   every fixture. This stands where the issue says "format": the design
   changes no stored format, and the layer it adds is the shape of a body.
2. **The store, and the audit record.** `Store::erase_party` with the
   transaction above, the action `erase_party`, `contract/audit.json`, and
   the rows of [audit log records](@/docs/audit-log-records.md#every-action).
   It must prove the failure table with a fault at each point, the
   conformance suite on every backend, the rotation test, and that the
   previous release's verifier checks a log that has the action.
3. **The route.** The scope, the three problems and their pages, the
   widened [`under-hold`](@/problems/under-hold.md) page, `openapi.json`,
   the [HTTP API](@/docs/http-api.md) page, the masked view's treatment of
   an erased party, and the fuzzing configuration's knowledge of the route.
   It must prove each status and that no answer holds content.
4. **The documents.** This page becomes a description, and its test the
   test of that description. The pages
   [governed memory](@/docs/governed-memory.md), [retention and
   holds](@/docs/retention-and-holds.md), [back up and
   restore](@/docs/backup-and-restore.md) (what a restore brings back),
   [rotate keys](@/docs/rotate-keys.md) and the [roadmap](@/docs/roadmap.md)
   say what is built. A how-to that runs against a live server in CI, with
   the erasure, the read of the placeholder and the record, belongs here.
   The CHANGELOG and the status page name the release.

The outside review of the cryptography in September 2027 is given the
mechanism of this page (the rewrite, the destruction of the keys of the
older versions in one transaction, and the statement about copies) after
pull request 2, so that it reads built code and not a plan.

## Open questions for review

For the owner, and for the outside review.

1. **Is rewrite-and-destroy the meaning of "crypto-shredding" the roadmap
   wants?** It adds no key and changes no sealed format. If the owner wants
   a key per party, the issue's first option, the body format changes, a
   signed vCon still cannot be split, and the review has more to read.
2. **Should an erasure destroy every older version?** The server cannot
   know that party `i` of an older version is the same person, so the design
   destroys them all and loses their non-party content. Keeping an older
   version that provably lacks the party is not possible without the
   identity this page does not have.
3. **`target` as `<uuid>/<index>`, or a third leaf form?** The first leaves
   the formats alone and breaks the documented uuid filter for this action;
   the second keeps `target` a uuid and costs a schema bump and a verifier
   break.
4. **`delete` or a new scope `erase`?**
5. **Is refusing a signed or encrypted vCon enough?** Their only erasure
   remains the whole one. Is there a case where the owner wants more, such
   as a stub that keeps a version's metadata and destroys its body?
6. **The meaning of `"shared": "erase"`.** It destroys another party's
   content in a shared dialog. Is that acceptable as an explicit request,
   or should a shared recording make the erasure impossible?
7. **A deleted vCon with a party to erase.** The design says to restore,
   erase and delete again. Should the route accept a deleted uuid for a key
   with `legal`?
8. **Files at a `url`.** The server drops the `url` and cannot touch the
   file. Should an erasure of a dialog that had a `url` be refused unless
   the request acknowledges it?
9. **References to other vCons.** `amended_from` and `redacted_from`
   (`amended`, `redacted` and `group` in 0.4.0) name other vCons that may
   hold the same party. Should the answer list them?
10. **Residuals in records.** The signer's `kid` in the record of a store,
    and the consent record's `granted_by`, can name a person. The design
    leaves both. Is a rule for the producers enough?
11. **A restore brings the data back.** Is the operator's replay of the
    erasures it lists enough, or should an erasure ledger be kept outside
    the data directory, as `audit.anchor.file` keeps checkpoints, so that a
    restore cannot remove it?
    *Since built:* the command `audit erasures-missing` finds and repeats
    them from an export of the log; no ledger is kept.
12. **The draft.** This page read the redaction rules through the `vcon`
    crate's writer and the draft's examples, not through the draft's text;
    the crate's party members do not include a `timezone`. A reader who has
    the text should check section 4.1.8 of core-05 (`redacted_from`; core-04
    section 4.1.8 and Table 1 for `redacted`), Table 5, and the rule that a
    vCon with `redacted_from` may be without content.
13. **Bytes outside the spans.** The design edits the text of the body.
    The outside review should say whether that is worth the extra
    scanner over reading and writing the object again.

## What this page does not claim

- **It is not in a release before 0.4.24.** Release 0.4.23 has neither the
  route nor the action, and a test holds the names this page lists to being
  in the code.
- **It does not say a law is met.** It says nothing about what GDPR, CCPA,
  HIPAA or any other rule requires, and no compliance follows from it.
- **It does not claim data leaves backups, exports or replicas.** It says
  the opposite: a copy made before an erasure keeps the data until the
  copy or its keys are destroyed.
- **It does not claim an erased person cannot be found again.** A time, a
  duration, the other parties and the counts stay.
- **It does not claim the placeholder validates against the draft.** The
  tests check the shape the draft's examples show, and the page's author
  read the draft through its examples and the `vcon` crate, not its text.
- **It does not erase a person across vCons**, find the party in content
  the vCon does not attribute to a party, separate one voice from a shared
  recording, reach a file at a `url`, or touch a signed or encrypted vCon.
- **It has not been reviewed from outside the project.** The September 2027
  review of the cryptography has not read it.
