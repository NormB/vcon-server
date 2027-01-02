+++
title = "Audit log records"
description = "The members of an audit record, and every action a record can name, with what it records and which log holds it."
weight = 71

[extra]
group = "reference"
+++

Each line of an audit log is one record. This page lists a record's
members and every action. [Audit logs](@/docs/audit-logs.md) explains what
is recorded and why, and [read the audit logs](@/docs/read-audit-logs.md)
shows how to read them.

## A record

| Field | Holds |
|---|---|
| `seq` | the record's number in its log, rising |
| `at` | when, RFC 3339 in UTC |
| `actor` | the key id; `user:` and the user id for a request by session; `sweep` for the purge sweep; `cli` for a command on the host; `restore` for an erasure that `audit erasures-missing --apply` ran again after a restore; empty for a token that did not parse or names no known key, for a request by session refused before its session is known, and for what no key asked: `listener_full`, `csp_report`, `audit_chain_start`, `count_closed` and `checkpoint_key` |
| `action` | what was asked: one of the [actions](#every-action) below |
| `target` | the uuid, tenant id, key id or user id acted on, if any; for `listener_full`, the configuration key of the listener, `listen` or `operator.listen`; for `membership_grant` and `membership_revoke`, the user id, then the tenant id or `operator`, then the roles the command named if it named any, joined by `/`; for `role_cap_set`, the tenant id, then the cap's roles or `all`, joined by `/`; for `settings_set`, the tenant id, then after a `/` the names of the settings changed, joined by `,`, and never a value |
| `version` | the version id involved, if any |
| `status` | the HTTP status answered, or `null` for a record that answers no request (`listener_full`, and since 0.4.20 `audit_chain_start`, `count_closed` and `checkpoint_key`) |
| `count` | how many requests the record stands for; for `listener_full`, how many times the listener became full, not how many connections waited; for `audit_chain_start`, how many records the log held before its hash tree |
| `n` | the record's place in its log's hash tree, from 0 with no gap; `null` for a record written before the tree, by release 0.4.19 or earlier |
| `leaf` | the record's leaf in the hash tree, 64 hex digits: the SHA-256 of its place, its log, and every member but `seq`, `n` and `leaf` as this line holds them, with a counted record's `count` taken as 0; `null` with `n`. [The leaf of a record](#the-leaf-of-a-record) gives the bytes |
| `counted` | `true` for a [counted](@/docs/audit-logs.md#counted-records) record, whose `count` grows during its minute and is not part of its leaf; `false` otherwise |
| `closes` | the place `n` of the counted record this record closes; `null` for every other record |
| `purpose` | the purpose a read named; absent unless the record is of a read that named one. See [what a record states](#what-a-record-states-about-a-read-and-a-store) |
| `signer` | an object of `alg`, `kid` and, when signature checking is on, `check`; absent unless the record is of an accepted store of a signed vCon |
| `fingerprint` | the [fingerprint of the party](#the-fingerprint-of-an-erased-party) an `erase_party` record erased, or of the person a `person_find` record looked for; absent from every other record, from a refusal, and from an erasure of a party that was already `{}` |

## The fingerprint of an erased party

An `erase_party` record that erased a party states which party it was,
without naming it: `fingerprint` is the id of a key (16 hex digits), a
colon, and the HMAC-SHA256 under that key (64 hex digits) of the party
object as it was before the erasure, in canonical JSON. The key is derived
from the tenant key by HKDF-SHA256 with no salt and the info
`vcon-server/v1 party fingerprint`, is never stored, and its id is the
first 8 bytes of its SHA-256. Canonical JSON has no white space, the
members of each object sorted by the bytes of their names, strings with
only `"`, `\` and the control characters escaped, an integer that fits in
64 bits as its decimal digits, and any other number as the shortest text
that reads back as the same double. So the same party gives the same
fingerprint however its text was spaced or ordered, but `1` and `1.0` are
two texts (`1.0` and `1e0` are one), and a party whose numbers were
rewritten in another form has another fingerprint.

Without the tenant key the fingerprint names no one: a party cannot be
found from it, nor tried against it. With the key, `vcon-server audit
erasures-missing` compares it with the party at the record's index in a
restored vCon, so that an erasure run again
[after a restore](@/docs/backup-and-restore.md#erasures-a-restore-undid)
erases the party meant. A rotation of the tenant key changes the key, and
the key's id in the fingerprint says which key made it.

A record holds no vCon content, no token and no client address, and nothing
of a user but its id: no label, issuer or subject.

## What a record states about a read and a store

Two members appear only when a record has a value for them. A record that
has none leaves the member out of its line, so the line and its leaf are
what every earlier release wrote.

- **`purpose`** is the purpose a read named in its `Purpose` header (or an
  MCP call's `purpose`), one token as the server's rule for a purpose
  allows. It is on the `read`, `read_masked` and `reveal_*` records of a
  read that named one, and on a refusal of such a read made once the
  purpose is admitted: a refusal for a missing or revoked consent record,
  for a purpose the record does not list, for a scope that bars the view,
  or for a bad path or query. Since 0.7.3 it is also on the `list`, `search`
  and `search_hit` records of a list or a search that named one. A read that
  names none carries none. A
  purpose that is not a token is refused and stated by no record.
- **`signer`** is an object that states who a signed vCon says signed it:
  `alg` and `kid`, the values of the outermost signature's protected
  header, or else of its `header`, as the vCon wrote them (cut at 32 and
  128 characters; a value that is not text is empty), and `check`,
  `verified` or `unverified`,
  when signature checking is on, which is when trusted keys are set or
  `signatures.require` is on. It is on a `create` or `replace` record
  that the server accepted, including a store of the bytes already
  current. The signer is the first signature that verified, else the first.
  A signature object with no `header`, with a `protected` member that
  cannot be read or decodes to an empty object, or with a name in both
  headers states no signer.
  `unverified` is a claim no trusted key bore out, accepted because
  `signatures.require` is off; with it on, such a store is refused and its
  record states no signer. A record never holds the signature or a key.

What is not stated: a refusal before the route runs (a token refused, a
scope missing, a rate limit), and a refusal recorded in the admin log
because the tenant's log could not be opened, name no purpose. The legal
routes take no purpose. A read through MCP's `vcon_get` states its purpose
when it is allowed; a refusal of an MCP call names none.
The masked view of a signed vCon shows only the claimed `alg`, `kid` and
`x5t` of its first signature, with no `verified` label: a label needs a
trusted-key lookup and a signature check on every read, which the read
path does not pay for.

## The leaf of a record

The `leaf` is the SHA-256 of the byte `0x00` and these bytes: the form
name, a byte for the kind of log (0 for a tenant's, 1 for the admin log),
the log's 16-byte id (zeros for the admin log), the place `n` as 8 bytes
in big-endian, and then each of the members `at`, `actor`, `action`,
`target`, `version`, `status`, `counted`, `count` and `closes`, in that
order. A member that is there is the byte 1, its length as 4 bytes in
big-endian, and its bytes (a number as its decimal digits, `counted` as
`1` or `0`, a counted record's `count` as `0`); one that is absent is the
byte 0. There are three forms:

| Form name | Used for | After `closes` |
|---|---|---|
| `vcon-server/audit-leaf/1` followed by a zero byte | a record with no purpose and no signer: every record written before 0.4.23, and every record written since that has none | nothing |
| `vcon-server/audit-leaf/2` followed by a zero byte | a record with a purpose, a signer or both, and no fingerprint | four members as above: `purpose`, the signer's `kid`, the signer's `alg`, the signer's `check` |
| `vcon-server/audit-leaf/3` followed by a zero byte | a record with a fingerprint: an `erase_party` record written after 0.4.25, or a `person_find` record | the four members of form 2, then `fingerprint` |

A verifier that knows only form 1 reads a record with a `purpose` or a
`signer` as one that has neither, computes a different leaf, and reports a
break at the first such record. It does not skip the member. See
[upgrading](@/docs/upgrading.md#from-0-4-22-to-0-4-23). A verifier that
knows forms 1 and 2 reports a break, in the same way, at the first record
with a `fingerprint`; see
[upgrading](@/docs/upgrading.md#from-0-4-25-to-0-4-26).

## What a search for a person leaves

A `person_find` record has a `fingerprint` too. It is made with the same key as that of an
erased party, of the numbers, addresses, names and DIDs as the server read them. So the same person has the same fingerprint however a number is written,
and nobody can tell from it who it was without the tenant key and a guess.

The `person_find_hit` records beside it name the vCons that the person is in. **They stay after
the vCons are erased**, as every record does, and [an export of the log](@/docs/audit-logs.md)
has them too. So the log tells for good that one person, whose name it does not hold, was in
these vCons. If you have to erase that as well, ask your lawyer what the log must keep.

## Every action

Each action, what it records, and the log it is in. "The key's log" is the
tenant log of the key's tenant, or the admin log for an operator key. An
action through MCP is recorded as its HTTP route records it.

| Action | Records | Log |
|---|---|---|
| `create` | a vCon stored (`POST /vcons`) | the tenant's |
| `replace` | a vCon replaced by a new version (`PUT /vcons/{uuid}`) | the tenant's |
| `read` | a vCon read (`GET /vcons/{uuid}`) | the tenant's |
| `read_masked` | a vCon's [masked view](@/docs/http-api.md#masked-view) read, which holds no content (`GET /vcons/{uuid}?view=masked`). Since 0.7.6 a view that the server then could not make, or had no room for, has a second record with the status of that refusal | the tenant's |
| `reveal_parties` | a vCon read as a [reveal](@/docs/audit-logs.md#reveals) of the parties (`GET /vcons/{uuid}?reveal=parties`) | the tenant's |
| `reveal_subject` | a vCon read as a [reveal](@/docs/audit-logs.md#reveals) of the subject (`GET /vcons/{uuid}?reveal=subject`) | the tenant's |
| `reveal_dialog` | a vCon read as a [reveal](@/docs/audit-logs.md#reveals) of the dialog (`GET /vcons/{uuid}?reveal=dialog`) | the tenant's |
| `reveal_analysis` | a vCon read as a [reveal](@/docs/audit-logs.md#reveals) of the analysis (`GET /vcons/{uuid}?reveal=analysis`) | the tenant's |
| `reveal_links` | a vCon read as a [reveal](@/docs/audit-logs.md#reveals) of the links (`GET /vcons/{uuid}?reveal=links`) | the tenant's |
| `reveal_all` | a vCon read as a [reveal](@/docs/audit-logs.md#reveals) of the whole vCon (`GET /vcons/{uuid}?reveal=all`) | the tenant's |
| `reveal_audio` | a vCon read as a [reveal](@/docs/audit-logs.md#reveals) of one dialog's recording, to play it (`GET /vcons/{uuid}?reveal=audio`) | the tenant's |
| `delete` | a vCon deleted (`DELETE /vcons/{uuid}`) | the tenant's |
| `list` | a page of the vCon list (`GET /vcons`) | the tenant's |
| `search` | a [search of vCon text](@/docs/search-text.md) (`POST /vcons/search`); its target is the window searched as `<since>/<until>`, never the text | the tenant's |
| `search_hit` | a vCon a search answered as a hit, under its version; one record each, before the answer is sent | the tenant's |
| `person_find` | a [look for a person](@/docs/http-api.md#find-a-person) (`POST /legal/person-find`), one record for each call; its target says in numbers what was found and left out, such as `certain=2 possible=1 mentioned=0 looked_at=500 left_out=0 more=false`, and its `fingerprint` says [who was looked for](#what-a-search-for-a-person-leaves). The number or name is in no record | the tenant's |
| `person_find_hit` | a version that the person is in, or may be in, under its uuid and version; one record each, before the answer is sent | the tenant's |
| `purge` | a version erased, by the purge sweep (actor `sweep`), or at once by a delete when the period is `0d` | the tenant's |
| `legal_read` | a read through the legal routes of the latest kept version or of one version (`GET /legal/vcons/{uuid}`, `GET /legal/vcons/{uuid}/versions/{version}`) | the tenant's |
| `legal_read_masked` | the [masked view](@/docs/http-api.md#masked-view) of that version read through a legal route, which holds no content (`?view=masked` on either legal read route); new in 0.4.8. A refusal after the read is recorded as for `read_masked` | the tenant's |
| `legal_reveal_parties` | a legal read as a [reveal](@/docs/audit-logs.md#reveals) of the parties (`?reveal=parties` on either legal read route) | the tenant's |
| `legal_reveal_subject` | a legal read as a [reveal](@/docs/audit-logs.md#reveals) of the subject (`?reveal=subject` on either legal read route) | the tenant's |
| `legal_reveal_dialog` | a legal read as a [reveal](@/docs/audit-logs.md#reveals) of the dialog (`?reveal=dialog` on either legal read route) | the tenant's |
| `legal_reveal_analysis` | a legal read as a [reveal](@/docs/audit-logs.md#reveals) of the analysis (`?reveal=analysis` on either legal read route) | the tenant's |
| `legal_reveal_links` | a legal read as a [reveal](@/docs/audit-logs.md#reveals) of the links (`?reveal=links` on either legal read route) | the tenant's |
| `legal_reveal_all` | a legal read as a [reveal](@/docs/audit-logs.md#reveals) of the whole vCon (`?reveal=all` on either legal read route) | the tenant's |
| `legal_reveal_audio` | a legal read as a [reveal](@/docs/audit-logs.md#reveals) of one dialog's recording, to play it (`?reveal=audio` on either legal read route) | the tenant's |
| `legal_versions` | a read of a vCon's version history | the tenant's |
| `restore` | a deleted vCon made live again | the tenant's |
| `hold` | a legal hold placed | the tenant's |
| `release` | a legal hold released | the tenant's |
| `consent_set` | a vCon's [consent record](@/docs/http-api.md#consent-records) set or replaced (`PUT /vcons/{uuid}/consent`); the record is not in the log | the tenant's |
| `consent_revoke` | a vCon's consent record revoked (`DELETE /vcons/{uuid}/consent`) | the tenant's |
| `consent_read` | a vCon's consent record read (`GET /vcons/{uuid}/consent`) | the tenant's |
| `renew` | a live vCon renewed (`POST /vcons/{uuid}/renew`), so its `live_retention` period starts again; a refused call is recorded too | the tenant's |
| `erase_party` | one party's data erased from a live vCon (`POST /vcons/{uuid}/erase-party`); the `target` is the uuid, a slash and the party's index (`<uuid>/0`), and the `version` is the new version, or the current one when nothing was left to erase; a refused call is recorded too, with its status, and since 0.7.5 one that failed because the vCon could not be read or its new version not written, with 500 or 507. An erasure that erased a party states its [`fingerprint`](#the-fingerprint-of-an-erased-party); one that `audit erasures-missing --apply` ran again after a restore has the actor `restore`. Each version the erasure destroys also gets a `purge` record, before this one | the tenant's |
| `erase_subject` | since 0.7.3: the vCon's `subject` erased by an erasure that asked for it, with the `target` and `version` of its `erase_party` record, which it follows | the tenant's |
| `coarsen_times` | since 0.7.3: the times cut to the day by an erasure that asked for it, with the `target` and `version` of its `erase_party` record, which it follows | the tenant's |
| `expire` | a live vCon expired by the purge sweep under the tenant's [`live_retention`](@/docs/retention-and-holds.md#expiry-of-live-vcons) and deleted as `DELETE /vcons/{uuid}` deletes it (actor `sweep`) | the tenant's |
| `audit_read` | a page of a log read over HTTPS or MCP (`GET /audit`, `GET /admin/audit`) | the log read |
| `retention` | the tenant's retention period changed, copied from the admin log's `tenant_retention` | the tenant's |
| `metadata` | the tenant's metadata level changed, copied from the admin log's `tenant_metadata` | the tenant's |
| `limits` | the tenant's own limits changed, copied from the admin log's `tenant_limits` | the tenant's |
| `export` | a run of `vcon-server export parquet`, with its outcome (actor `cli`) | the tenant's |
| `key_info` | a key reading what it may do (`GET /key`) | the key's |
| `openapi` | a read of `GET /openapi.json` | the key's |
| `health` | a health check, [counted](@/docs/audit-logs.md#counted-records) | the key's |
| `auth_failed` | a request whose token was refused (status 401); a request with both a key and the session cookie (400); a request by session refused for its cookie (401), its origin (403) or its CSRF token (403); [counted](@/docs/audit-logs.md#counted-records) | the key's tenant's when the key is known, and the session's tenant's, under `user:` and the user id, for a wrong CSRF token; otherwise the admin log with an empty actor |
| `mcp` | a request to `/mcp`, [counted](@/docs/audit-logs.md#counted-records) | the key's |
| `wrong_listener` | a valid key, or a live session, refused because it came to the listener that serves the other kind, on a server with an [operator listener](@/docs/operator-listener.md), [counted](@/docs/audit-logs.md#counted-records) | the admin log for an operator key or session; the tenant's for a tenant key or session, or the admin log when the tenant's cannot be opened |
| `listener_full` | a listener that held [`limits.connections`](@/docs/configuration.md#the-most-connections-at-once) connections and took no more until one ended. The record describes a state of the listener and answers no request: its actor is empty, its `status` is `null`, and its `count` is the times the listener became full in the minute, not the connections that waited; [counted](@/docs/audit-logs.md#counted-records) | admin |
| `rate_limited` | requests of a key refused 429 [`rate-limited`](@/problems/rate-limited.md) by a rate of [`[limits.rate]`](@/docs/tenant-limits.md), the key's or its tenant's, before their route ran. The actor is the key and `status` is 429; one record for each key a minute, written when the minute ends or by the server's first refusal of a later minute, whose `count` is how many were refused. A session's request past its tenant's rate is counted under the user (`user:<id>`) in the tenant's log; [counted](@/docs/audit-logs.md#counted-records) | tenant; admin for an operator key |
| `csp_report` | a request to `POST /console/csp-report`, where a browser reports that a [console](@/docs/console.md#reports-of-a-broken-policy) page broke its content-security policy. The route takes no key, so the actor is empty; `status` is 204 for a report taken, 400, 408, 413 or 415 for a request refused, or 429 for the requests refused in the minute past the listener's number of reports (one record, written when the minute ends); nothing the report says is kept; [counted](@/docs/audit-logs.md#counted-records) | admin |
| `inventory` | since 0.6.2, a request to [`GET /admin/inventory`](@/docs/http-api.md#inventory) by a valid key, where the inventory is served, under the status that answered it: 200, 403 for a key without the `inventory` scope, or 503; [counted](@/docs/audit-logs.md#counted-records), as a scrape of the metrics is | the admin log for an operator key; a tenant key's tenant's |
| `metrics` | a request to [`GET /metrics`](@/docs/http-api.md#metrics) by a valid key, under the status that answered it: 200, 403 for a key without the `metrics` scope, or 503; [counted](@/docs/audit-logs.md#counted-records), since a scraper asks every few seconds | the admin log for an operator key; a tenant key's tenant's |
| `audit_chain_start` | the start of the log's hash tree, at place `n` 0, written before the first record of a log that holds records from before the tree. It answers no request: its actor is empty, its `target`, `version` and `status` are `null`, and its `count` is how many records came before it. A log made by this release has no such record | each log, the tenant's and the admin log |
| `count_closed` | the close of a counted record, written by the log's checkpoint once the record's minute has ended: `closes` names the record, and `count` is the count it ends with; a later request of the same kind starts a new counted record. It answers no request: its actor is empty, and its `target`, `version` and `status` are `null` | each log, the tenant's and the admin log |
| `checkpoint_key` | the publication of the key that signs the log's checkpoints, written by the first checkpoint that uses it: the `target` is the key's id in hex. It answers no request: its actor is empty, and its `version` and `status` are `null` | each log, the tenant's and the admin log |
| `key_create` | a key made, over the admin API, at `POST /tenant/keys` or by `vcon-server key create` | admin, copied to the tenant's for a tenant key |
| `key_revoke` | a key revoked, over the admin API, at `DELETE /tenant/keys/{id}` or by `vcon-server key revoke` | admin, copied to the tenant's for a tenant key, and for a refusal at `DELETE /tenant/keys/{id}` to the log of the tenant whose key asked |
| `key_list` | the keys listed | admin, copied to the tenant's for `GET /tenant/keys` |
| `user_add` | a user made by `vcon-server user add`; the target is the new user's id, and a refused one has none | admin |
| `user_list` | the users listed by `vcon-server user list` | admin |
| `user_deactivate` | a user deactivated and its memberships removed, by `vcon-server user deactivate` | admin, copied to the log of each tenant the user held a membership in |
| `membership_grant` | roles given to a user in a tenant, or the operator role, by `vcon-server membership grant` | admin, copied to the tenant's for a tenant membership |
| `membership_revoke` | roles taken from a user's membership, by `vcon-server membership revoke` | admin, copied to the tenant's for a tenant membership |
| `role_cap_set` | a tenant's role cap set or removed, by `vcon-server tenant set-role-cap` | admin, copied to the tenant's |
| `role_cap_read` | a tenant's role cap read, by `vcon-server tenant role-cap` | admin |
| `settings_read` | a tenant's settings read, at `GET /tenant/settings`; the target is the tenant id | admin, copied to the tenant's |
| `settings_set` | a tenant's settings changed, at `PUT /tenant/settings`; a refused change is recorded too | admin, copied to the tenant's |
| `membership_list` | a tenant's memberships listed, at `GET /tenant/memberships`; the target is the tenant id | admin, copied to the tenant's |
| `usage_read` | a tenant's usage and limits read by its administrator, at `GET /tenant/usage`; the target is the tenant id | admin, copied to the tenant's |
| `session_start` | a session started for a user who signed in; the actor is `user:` and the user id, and the target is the user id, then the tenant id or `operator`, joined by `/`; a refused start is recorded too. No sign-in method starts one yet | admin, copied to the tenant's |
| `session_read` | a session read by its own browser, at `GET /session`, one record for each user and minute | the tenant's; admin for an operator's session |
| `session_end` | a session ended by its user, at `POST /session/logout`; actor and target as for `session_start` | admin, copied to the tenant's |
| `tenant_create` | a tenant made | admin |
| `tenant_list` | the tenants listed | admin |
| `tenant_retention` | a tenant's retention period changed | admin |
| `tenant_metadata` | a tenant's metadata level changed (`PUT /admin/tenants/{id}/metadata`, `vcon-server tenant set-metadata`) | admin |
| `tenant_limits` | a tenant's own limits changed, or the change refused with its status (`PUT /admin/tenants/{id}/limits`, `vcon-server tenant limits` with a flag); see [tenant limits](@/docs/tenant-limits.md) | admin |
| `tenant_limits_read` | a tenant's limits and usage read by an operator (`GET /admin/tenants/{id}/limits`, `vcon-server tenant limits` with no flag) | admin |
| `tenant_remove` | a tenant removed | admin |
| `rekey_tenant` | a tenant key rotated (`vcon-server rekey tenant`) | admin, and a copy in the tenant's own |
| `rekey_master` | the master key rotated (`vcon-server rekey master`) | admin |
| `catalog_move` | the catalogs moved between the data directory and PostgreSQL (`vcon-server catalog move`, since 0.6.1; `--to local` since 0.6.2); the target is where they went, `postgres` or `local`. Written twice: last in the log moved from, and first after the copy in the log moved to | admin |
| `backup` | a run of `vcon-server backup`, with its outcome; since 0.7.0, for one that was sealed, the target is its series, its number and the SHA-384 of its statement, joined by `/` | admin |
