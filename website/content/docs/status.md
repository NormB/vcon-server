+++
title = "What is built"
description = "Which parts of vcon-server work today, and which are being built."
weight = 79

[extra]
group = "project"
+++

vcon-server 0.7.7 is released: the `vcon` and `vcon-server` crates are on
crates.io, and the server for Linux on x86_64 and aarch64 is on
[GitHub](https://github.com/NormB/vcon-server/releases).
[The 1.0 checklist](@/docs/production-checklist.md) lists the work planned
before release 1.0. This page says what works
today; each other page describes only what is built, unless it says
otherwise.

## On `main` only

The site is built from the `main` branch, so a page can describe what no
release holds yet. Release 0.7.7 does not have this; it comes in the next
one:

- **Find a person:** `vcon-client person find` lists the vCons of a person,
  with the new route `POST /legal/person-find`. See
  [Find a person](@/docs/vcon-client.md#find-a-person).

## Feature status

Each cargo feature and each client below has one of two statuses:

- **supported**: maintained, and new features may be added.
- **frozen**: maintained for security and correctness, no new features until a user asks.

A feature is frozen when no user has asked for it or is known to use it.
A frozen feature is still built, tested, documented and released. To ask
for new work on one, open an
[issue](https://github.com/NormB/vcon-server/issues) that says how you use
it. A test holds this table to the code: each cargo feature and each
directory under `clients/` needs a row.

| Feature | Status | Code |
|---|---|---|
| Objects in an S3-compatible bucket | supported | `s3`, `crates/vcon-server/src/backend/s3` |
| The draft's JOSE algorithms in the `vcon` library | supported | `aws-lc`, `crates/vcon/src/write/algorithms.rs` |
| The server and the library on the system's OpenSSL | supported | `openssl`, `crates/vcon-server/src/crypto/openssl.rs`, `crates/vcon/src/crypto/openssl.rs` |
| The store's conformance suite against real services | supported | `backend-tests` |
| Fleet support: the inventory and `fleet inventory` | supported | `fleet`, `crates/vcon-server/src/inventory.rs`, `crates/vcon-server/src/fleet.rs` |
| The client program and library, `vcon-client` | supported | `cli`, `crates/vcon-client` |
| The C library, `libvcon` | supported | `capi`, `crates/vcon-capi` |
| The PostgreSQL catalog preview | frozen | `postgres`, `crates/vcon-server/src/backend/postgres` |
| The terminal UI | frozen | `tui`, `crates/vcon-server/src/tui` |
| The MCP server | frozen | `crates/vcon-server/src/mcp` |
| The console | frozen | `crates/vcon-server/console` |
| Parquet export | frozen | `crates/vcon-server/src/export` |
| The scale harness | frozen | `crates/vcon-scale` |
| The curl client example | frozen | `clients/curl` |
| The Go client example | frozen | `clients/go` |
| The Python client example | frozen | `clients/python` |
| The Rust client example | frozen | `clients/rust` |
| The TypeScript client example | frozen | `clients/typescript` |

## Built and tested

- **Input checks.** The three vCon forms (unsigned, signed, encrypted), plain
  or gzipped, with bounded inflation, duplicate JSON members refused, and the
  `critical` extension list honored. These checks are a separate library
  crate, [`vcon`](@/docs/library.md). Both crates, `vcon` and `vcon-server`,
  are published on crates.io.
- **Writing vCons** in the `vcon` library, released in vcon 0.3.0:
  `vcon::write` builds a vCon from the core draft's object model and writes
  it unsigned or gzipped, refusing what the draft does not allow, or signed
  (a JWS) or encrypted (a JWE) through signers and encrypters the caller
  provides; the draft's examples A.4, A.8 and A.9 are built with it. From
  0.5.0 it writes the syntax of draft -05 (`"vcon": "0.5.0"`, with
  sessions and events) and builds that draft's examples B.1, B.4, B.8 and
  B.9; the writer's API changed with it.
  vcon-server writes one of its own only on request: the erasure of a party,
  `recheck --apply` and `convert` each write a vCon from one it was given.
- **Encrypted storage.** AES-256-GCM per version under a per-version data key,
  tenant keys wrapped by the master key, SQLCipher catalogs, crash-safe writes
  and start-up recovery.
- **Objects in an S3-compatible bucket**, from 0.4.0: RustFS, MinIO or AWS S3
  keeps each version's sealed object, with path-style or virtual-hosted
  addressing, a key from a file or from the AWS credential chain, a private
  certificate authority, versioned buckets refused, and one data directory
  for each bucket and prefix. The store's conformance suite, the how-to and
  the backup and restore how-to run against RustFS 1.0.4 and MinIO
  RELEASE.2025-09-07T16-13-09Z in CI;
  AWS S3 is checked against its documented API only. See
  [keep vCons in an S3 bucket](@/docs/s3-storage.md).
- **Parquet storage in the bucket**, from 0.4.0: the
  objects packed into Parquet files by tenant and store date, a read by
  uuid fetching one row with a ranged read, and a purge that rewrites the
  file and deletes the old one, confirmed with HeadObject, before it is
  done. Versioned and Object Lock buckets are refused. Numbered manifests
  name the files and the live versions for outside readers, small files are
  merged, and a merged file stays for a reader grace that a purge overrides.
  The files hold no clear column; queryable columns come from the export.
  The store's conformance suite
  runs on it against RustFS and MinIO in CI, and the how-to and the backup
  and restore how-to against RustFS.
  See [keep vCons as Parquet files in a bucket](@/docs/parquet-storage.md).
- **Parquet export**, from 0.4.0: `vcon-server export parquet` writes a
  copy of a tenant's kept versions as Parquet files, to a directory or a
  bucket, beside a running server, with the clear columns the tenant's
  metadata level allows. See [export to Parquet](@/docs/export-parquet.md).
- **The HTTP API over TLS.** Create, read, replace and delete; the legal
  routes (reads of deleted vCons, version history, restore, legal holds); the
  admin routes (tenants and their keys); health.
- **The client API.** `GET /vcons` lists a tenant's vCons a page at a time,
  `GET /audit` and `GET /admin/audit` read the audit logs, and
  `GET /openapi.json` describes every route
  ([HTTP API](@/docs/http-api.md)). The [client examples](@/docs/clients.md),
  in curl, Python, TypeScript, Go and Rust, run against a live server in CI.
- **The console:** a web page at `/console/`, signed in with an API key
  held in page memory only; it shows the key's own id, tenant and scopes
  (`GET /key`), lists, reads, stores and deletes vCons as the key's scopes
  allow; the legal view (versions, holds, restore), the audit logs, and for
  an operator key the tenants and their keys.
- **The MCP server** for AI agents, at `/mcp` and through `vcon-server mcp`:
  tools that read, list, store, replace and delete vCons, the legal tools, the
  audit logs, and for an operator key the tenants and their keys; each passes
  one gate for rate, concurrency and scope, and leaves the records its HTTP
  route leaves. See [MCP](@/docs/mcp.md).
- **The terminal UI:** `vcon-server tui`, in the release binaries from
  0.4.2 on, lists the vCons of one key's tenant and shows each one's uuid,
  version and times, read over the HTTP API with a `read` key. It reads
  only. Releases 0.4.2 to 0.4.6 read no vCon content; from 0.4.7 on it also
  shows each vCon's masked view, with no content until a reveal key shows
  one part, recorded in the audit log. From 0.4.5 on, the last line of each
  screen names only the keys that act on it; releases 0.4.2 to 0.4.4 show
  the list's keys on the connecting screen, an empty tenant and every
  failure. See [the terminal UI](@/docs/tui.md).
- **Reveals in the audit log**, from 0.4.3:
  `GET /vcons/{uuid}?reveal=<part>`, and the same parameter on the two
  legal read routes, records the read as `reveal_<part>` or
  `legal_reveal_<part>`, and the console marks each of its reveals that
  way. Release 0.4.2 has no `reveal` parameter: it passes the query over
  and records `read` or `legal_read`. See
  [reveals](@/docs/http-api.md#reveals).
- **A vCon's masked view**, from 0.4.7: `GET /vcons/{uuid}?view=masked`
  answers what a vCon holds without any name, subject, full number,
  address or content, recorded as `read_masked`. Release 0.4.6 passes the
  `view` parameter over and answers the whole vCon. See
  [masked view](@/docs/http-api.md#masked-view).
- **The console opens a vCon by the masked view**, from 0.4.8: the
  [console](@/docs/console.md#open-a-vcon-masked) asks the server for a
  vCon's masked view, so the browser receives no name, number, subject or
  content until a Reveal, Play or Download. The legal read routes take
  `?view=masked`, recorded as `legal_read_masked`, and the view's
  `recordings` field lists the recordings the console plays. Release 0.4.7
  sends the console the whole vCon, which the console masks in the
  browser, and refuses `view` on the legal routes.
- **An operator listener**, from 0.4.3: with an `[operator]` table in the
  configuration, the server listens on a second address that serves
  operator keys only, and `listen` serves tenant keys only; a valid key at
  the other address is refused with `wrong-listener`. Release 0.4.2 has
  one listener for both kinds of key, and refuses a configuration with
  that table. See [the operator listener](@/docs/operator-listener.md).
- **A recording player in the console**, from 0.4.3: a dialog's recording
  that is inside the vCon plays in a tab of its own,
  `/console/player.html`, whose policy alone lets a blob play and lets the
  page make no request. Each Play is recorded as `reveal_audio` or
  `legal_reveal_audio`. Release 0.4.2 has no Play button and no such page.
  See [play a recording](@/docs/console.md#play-a-recording).
- **Connection limits**, from 0.4.3: a listener holds at most
  `limits.connections` connections at once, and closes a connection that
  stalls in its TLS handshake or in a request head, or that waits longer
  than `limits.timeouts.idle` for its next request; a listener that fills
  is logged and counted in the admin audit log as `listener_full`. Release
  0.4.2 has none of the five keys (`limits.connections` and
  `limits.timeouts.handshake`, `first_head`, `head` and `idle`) and refuses
  a configuration that has one: it takes every connection it is offered
  and keeps each for as long as the client does. See
  [connection limits](@/docs/configuration.md#connection-limits).
- **Reports of a broken console policy**, from 0.4.3: both console
  policies name `POST /console/csp-report` as the place a browser reports
  a page that breaks them, and each report is counted in the admin audit
  log as `csp_report`. Release 0.4.2 sends policies with no reporting
  directive and answers 404 at that path. See
  [reports of a broken policy](@/docs/console.md#reports-of-a-broken-policy).
- **Users and memberships, and schema version 9**, from 0.4.4: the
  commands `user add`, `user list`, `user deactivate`, `membership grant`
  and `membership revoke` keep a list of people and their roles in a
  tenant or as an operator, on the host, in `server.sqlite`, with each
  change in the audit logs. No sign-in method exists yet, so nobody can
  sign in as a user. The catalogs move from schema version 4 to 9, which
  release 0.4.3 refuses to open: there is no downgrade, and the only way
  back is the copy of the data directory taken before the upgrade.
  Release 0.4.3 has none of these commands and keeps schema version 4.
  See [add users and memberships](@/docs/users-and-memberships.md) and
  [schema version 9](@/docs/upgrading.md#schema-version-9-and-no-way-back-without-the-copy).
- **Roles as scopes, and a tenant's role cap**, from 0.4.4: each role of
  a membership gives one scope, and `user list` prints a membership's
  `scopes` beside its `roles`. The commands `tenant set-role-cap` and
  `tenant role-cap` set and print the roles a membership in a tenant may
  be given, recorded as `role_cap_set` and `role_cap_read`. A tenant key
  may hold the new scope `tenant_admin`, which the role `tenant-admin`
  gives. Release 0.4.3 has neither command, and refuses `tenant_admin` as
  a key's scope. See
  [roles, scopes and a tenant's role cap](@/docs/roles-and-scopes.md).
- **Routes for a tenant's administrator**, from 0.4.4: a key of a tenant
  that holds `tenant_admin` reads and changes the tenant's settings at
  `/tenant/settings`, makes, lists and revokes the tenant's keys at
  `/tenant/keys`, within the tenant's role cap, and lists its memberships
  at `/tenant/memberships`. Each call is in the tenant's audit log, as
  `settings_read`, `settings_set`, `membership_list` or one of the key
  actions, and a change outside the list of settings is refused with
  `bad-setting`. The settings (`masking.<role>`, `session.idle_seconds`
  and `session.absolute_seconds`) are stored and answered; a session takes
  the two limits when it starts, and nothing reads the masking settings
  yet. Release 0.4.3 has none of these routes. See
  [administer a tenant with a key](@/docs/tenant-administration.md).
- **Sessions, with no way to start one yet**, from 0.4.4: the server
  keeps sessions in `server.sqlite`, by the SHA-256 of their ids, and
  serves `GET /session` and `POST /session/logout` to a request with the
  cookie `__Host-vcs_session` that comes from the listener's public
  origin (`public_origin`, `operator.public_origin`) and, for the
  sign-out, carries the session's CSRF token. A change of a user's roles,
  a deactivation and a change of a tenant's role cap end the sessions
  they touch. A request with both a key and the cookie is refused with
  `key-and-session`. No sign-in method exists in 0.4.4: nothing starts a
  session, no browser holds one, nobody can sign in as a user, and the
  routes that take a key take no session. Release 0.4.3 has none of
  this. See
  [set a listener's public origin for sessions](@/docs/session-origin.md).
- **Key expiry and last-used time**, from 0.4.4: a new key expires 90
  days after it is made, or in `expires_in_days` days (1 to 365), or
  never with `"no_expiry": true`; `key create` takes `--expires-days` and
  `--no-expiry`, and `keys.no_expiry` in the configuration can refuse new
  keys with no expiry. A request by an expired key is refused with
  `key-expired`, and an expiry a key cannot have with `bad-expiry`. Every
  list of keys shows `expires_at` and `last_used_at`, the minute of the
  key's latest accepted request. A key made by release 0.4.3 or earlier
  keeps working with no expiry. Release 0.4.3 has none of this. From
  0.4.5 on, the `expires_at` of a new key is a whole second; a key made
  by 0.4.4 may have one with a fraction of a second. See
  [administer a tenant with a key](@/docs/tenant-administration.md#set-a-key-s-expiry-and-see-when-it-was-last-used).
- **Tenants and keys.** Scoped bearer keys, revocation, tenant removal that
  never passes a legal hold.
- **Retention.** Calendar periods per tenant or server-wide, the purge sweep
  at start and on an interval, and the purge of a deleted vCon's due versions.
- **Audit logs.** One per tenant and one for administration.
- **Hardening.** Memory locked and out of swap, core dumps off, one server per
  data directory.
- **Configuration.** One TOML file; unknown keys refused; defaults measured
  from real vCons.
- **The command line** for tenants, keys (including operator keys) and
  audit export, with the rules on which commands may run beside the server.
- **Key rotation:** `rekey tenant` (data keys rewrapped and the tenant's
  catalog re-encrypted under a new tenant key) and `rekey master` (every
  tenant key rewrapped under a new master key, in a copy of `server.sqlite`
  that replaces it only once complete). A stopped run of either finishes when
  run again.
- **`check`:** every stored version opened, leftover files listed, versions
  past due and work waiting for key rotation reported; exit 1 when anything
  needs the operator.
- **Start-up refusals** for a tenant key wrapped under another key, a key
  rotation stopped part way, data under another key, or a tenant catalog
  the server may not open, with the system's error; the daily warning
  while key rotation is overdue; and a log line with the number of objects
  start-up recovery removed.
- **The operator guide.** [Getting started](@/docs/getting-started.md) takes
  a fresh host to a running server under systemd, from a release, from
  crates.io or from source; [operations](@/docs/operations.md) covers
  backups, restores and key rotation. On each change CI runs the
  [how-to guides](@/docs/how-to.md): in fresh
  Debian 13 and Fedora 44 containers with the server in the foreground, on
  Debian 13 under systemd, and with S3 and Parquet storage,
  PostgreSQL, OpenBao, containers and sipnab. The backup and restore how-to runs also with the objects in a
  MinIO bucket and in Parquet files in a RustFS bucket. The Let's Encrypt
  guide, and the install from crates.io and from source, run every night and
  when a change is to them.
- **Fuzzing.** Every parser of what a client or another server sends has a
  [fuzz target](@/docs/development.md#fuzzing), run in CI and by
  ClusterFuzzLite.
- **Releases.** Each release holds the server for Linux on x86_64 and
  aarch64, built to run on glibc 2.34 or later, a CycloneDX SBOM and
  checksums, every file with a signed build provenance attestation; from
  0.3.0 also a Sigstore signature over the checksums and the provenance as a
  file. The release workflow also publishes the crates to crates.io.
- **The stability page and its script**, from 0.4.11:
  [Stability](@/docs/stability.md) says which changes break a client, and
  `scripts/contract_diff.py` compares two releases. The openapi.json of
  0.4.11 marks the problem `type` as a list that may grow; that of release
  0.4.10 does not.
- **The scale harness and its numbers**, from 0.4.13:
  [Scale numbers](@/docs/scale.md) shows each measured run of `vcon-scale`,
  a crate of the repository that no release ships, and CI runs it at
  100,000 vCons. The server of 0.4.13 sets TCP_NODELAY on each connection;
  that of 0.4.12 does not.
- **The `KeyWrap` trait**, from 0.4.18: the library's
  `vcon_server::key_wrap` module holds `KeyWrap`, the interface of the
  backend that holds the root key and wraps tenant keys, and `FileWrap`,
  the master key file backend the server uses. Stored data is unchanged.
- **The `Backend` trait**, from 0.4.19: `BackendWrap` puts a key backend (a
  KMS or an HSM) at the root of the key hierarchy and wraps each tenant key
  under a key of its own. The first key backends that ship are those of 0.6.2,
  the transit engines of OpenBao and HashiCorp Vault.
- **`rekey master --to-backend file`**, from 0.4.19: moves the registry
  root, and every tenant key, to the master key file in `--new-master`. It
  was the only target until 0.6.2.
- **The `[key_wrap]` table**, from 0.4.19: `key_wrap.backend` takes `file`,
  and from 0.6.2 also `openbao-transit` and `vault-transit`, and
  `key_wrap.start_parallel` sets how many tenant keys a start
  unwraps at once.
- **The `key-wrap` format**, from 0.4.19: version 1 of the on-disk format
  that records a key a key backend wrapped, with the backend and its key
  named. Release 0.6.2 is the first that writes it.
- **Catalog schema version 11**, from 0.4.19: `server.sqlite` gains, for
  each tenant, the columns of the key-encryption key a key backend wrapped
  its tenant key under, NULL for every tenant there is. Release 0.4.18 and
  earlier refuse a data directory that 0.4.19 has opened.
- **Bounds on open tenants**, from 0.4.20: `key_wrap.idle_close_after`
  closes a tenant's Store no request used for that long, and
  `key_wrap.max_open_tenants` caps how many are open; a closed Store's
  keys are dropped. In the library, `Tenants::set_cache_bounds` and
  `Tenants::close_idle`.
- **Request rates for each key and each tenant, `[limits.rate]`**, from
  0.4.20: a key or a tenant past its rate is refused 429 `rate-limited`,
  with `Retry-After`, before the request's body is read. Off unless
  configured; each server of a database counts its own requests. See
  [tenant limits](@/docs/tenant-limits.md).
- **A storage quota for each tenant, `[limits.quota]`**, from 0.4.20: a
  store or replace past a tenant's bytes or vCons is refused 507
  `quota-exceeded` and keeps nothing, and `check` reports each tenant's
  usage. Off unless configured; deleted vCons count until they are purged.
- **One tenant's own rates and quota**, from 0.4.20: an operator sets them
  with `vcon-server tenant limits` or `PUT /admin/tenants/{id}/limits`,
  over the server's; a tenant's administrator reads its usage at
  `GET /tenant/usage`, and `tenant recount` counts a tenant again. A
  session's requests take from its tenant's rate. Another server takes a
  change within about 10 seconds.
- **Catalog schema version 12**, from 0.4.20: each tenant's
  `catalog.sqlite` gains its storage counter, with no row until the server
  first counts the tenant.
- **Text search**, from 0.4.20: `POST /vcons/search` and the MCP tool
  `vcon_search` find the vCons of a tenant's time window whose parties,
  subject, dialog or analysis hold a text, with nothing indexed; it is off
  until `[search]` turns it on. See
  [search vCon text](@/docs/search-text.md).
- **The hash tree of every audit log**, from 0.4.20: each new record has
  its place `n` and its `leaf`, which `audit export` and `GET /audit`
  print with `counted` and `closes`; a log's first record after the
  upgrade, `audit_chain_start`, counts the records written before it. The
  catalogs move to schema version 13, PostgreSQL to 18. Release 0.4.19 and
  earlier refuse a data directory that 0.4.20 has opened.
- **Signed checkpoints of every audit log**, from 0.4.20: a job signs a
  checkpoint of each log with new records every
  `audit.checkpoint_interval`, and a server checkpoint over all of them;
  `GET /audit/checkpoints` and `GET /audit/checkpoint-keys`, and their
  `/admin/audit/` twins, serve them. A start refuses a tenant whose
  catalog was put back from an older copy with `audit-rolled-back`, and
  `vcon-server check` names it.
- **A guide to the post-quantum key exchange**, from 0.4.22:
  [Post-quantum TLS](@/docs/post-quantum-tls.md) lists the key exchange of
  each TLS connection, what stays classical and where CNSA 2.0 differs, and
  checks the agreed group.
- **The CNSA 2.0 TLS profile**, from 0.4.22: `tls.profile = "cnsa2"` holds
  every connection to TLS 1.3, TLS_AES_256_GCM_SHA384, ML-KEM-1024 and
  ML-DSA-87; the client file's `tls_profile` and `vcon-scale
  --tls-profile` do the same for the clients. See
  [the CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md).
- **A check of signed vCons, off by default**, from 0.4.23. With
  `signatures.require`, a signed vCon that no key in
  `signatures.trusted_keys` signed is refused with
  [`bad-signature`](@/problems/bad-signature.md). See
  [signed vCons](@/docs/configuration.md#signed-vcons).
- **A page on the paper "When Voice Becomes Memory"**, from 0.4.23.
  [Governed memory](@/docs/governed-memory.md) says which of its guardrails
  the server meets and which it does not.
- **A consent record for each vCon**, from 0.4.23. `PUT`, `GET` and
  `DELETE` of `/vcons/{uuid}/consent` set, read and revoke what a vCon may
  be read for, recorded as `consent_set`, `consent_read` and
  `consent_revoke`. A tenant that sets `consent_required` enforces it. The
  catalogs move to schema version 16, PostgreSQL to 21: on PostgreSQL run
  `vcon-server migrate` first. See
  [consent records](@/docs/http-api.md#consent-records).
- **The purpose and the signer in the audit record**, from 0.4.23. A read
  that names a purpose is recorded with a `purpose` member, and the store
  of a signed vCon the server accepts with a `signer` member: its `kid`,
  its `alg` and, when signature checking is on, whether a trusted key
  signed it. A record with neither is unchanged, and so is its leaf; one
  with either is a leaf of a second form that an earlier verifier cannot
  check. See
  [audit log records](@/docs/audit-log-records.md#what-a-record-states-about-a-read-and-a-store).
- **A tenant setting `live_retention`**, from 0.4.23. A tenant
  administrator sets it to a period (`7y`, `18m`, `90d`), and the purge
  sweep then deletes a live vCon that period after the latest of its
  current version's store time, its last renewal and the time the setting
  was set or changed, recorded as `expire` by the actor `sweep`. Off while
  unset; nothing expires until one full period after it is set; a held
  vCon never expires. See
  [expiry of live vCons](@/docs/retention-and-holds.md#expiry-of-live-vcons).
- **A route to renew a live vCon**, from 0.4.23. `POST
  /vcons/{uuid}/renew` with a `write` key sets the vCon's renewal time to
  now, so its `live_retention` period starts again; it makes no version
  and no new `ETag`, and is recorded as `renew`. See
  [renewing a vCon](@/docs/http-api.md#renewing-a-vcon).
- **A tenant setting `consent_required`**, from 0.4.23. While it is on,
  `GET /vcons/{uuid}` needs a `Purpose` header that the vCon's consent
  record lists, a record in force and, for anything but `?view=masked`, a
  `full` scope; a refusal is
  [`purpose-required`](@/problems/purpose-required.md),
  [`consent-required`](@/problems/consent-required.md),
  [`purpose-not-allowed`](@/problems/purpose-not-allowed.md) or
  [`consent-scope`](@/problems/consent-scope.md). See
  [reading under consent](@/docs/http-api.md#reading-under-consent).
- **A `purpose` for the MCP tool `vcon_get`, and a prompt for one in the
  console and the terminal UI**, from 0.4.23. `vcon_get` takes an optional
  `purpose`, enforced as the `Purpose` header is. The console and the
  terminal UI ask the operator for a purpose when a read is refused as
  `purpose-required`, keep it for the session and read again, show the
  other refusals in words, and can show a vCon's consent record. See
  [the console](@/docs/console.md#open-a-vcon-of-a-tenant-that-requires-consent)
  and [the terminal UI](@/docs/tui.md#read-under-consent).
- **A check that insights name their source, off by default**, from
  0.4.23. A tenant's setting `analysis_sources` set to `require` makes
  create, replace and the MCP tools `vcon_store` and `vcon_replace` refuse
  a vCon whose `analysis` has an entry without a `dialog` index and a
  `vendor`, with [`analysis-unsourced`](@/problems/analysis-unsourced.md).
  The `vcon` crate gives the check as `vcon::read::sourcing`. See
  [what is checked](@/docs/storing-vcons.md#a-source-for-each-insight).
- **A convention for a recording's signal and speaker, and a check of the
  signal, off by default**, from 0.4.23. A dialog's `voice_signal` holds
  its codec and sampling rate, and a party's `voice_speaker` keeps the
  speaker apart from its `tel` or `sip`; the vCon draft has neither. A
  tenant's setting `voice_metadata` set to `require` makes create, replace
  and the MCP tools `vcon_store` and `vcon_replace` refuse a vCon with an
  audio recording that lacks a `codec` and a `sampling_rate_hz`, with
  [`voice-unspecified`](@/problems/voice-unspecified.md). The speaker is
  not checked. The `vcon` crate gives the check as `vcon::read::voice`.
  See [voice signal and speaker](@/docs/voice-signal.md).
- **Erasing one party's data from a stored vCon**, from 0.4.24.
  `POST /vcons/{uuid}/erase-party` writes a new version without the party's
  parts and destroys the data keys of every older version in one commit; a
  legal hold and a signed or encrypted vCon are refused, and so is a shared
  part unless the request says `"shared": "erase"`.
  [Per-party erasure](@/docs/per-party-erasure.md) says what stays.
- **The draft's recommended algorithms in the `vcon` library**, from
  0.4.26. The `aws-lc` cargo feature of the `vcon` crate, off by default,
  signs with `RS256` and encrypts with `RSA-OAEP` and `A256CBC-HS512` in
  `vcon::write`, made with AWS-LC; CI checks the output with jwcrypto, a
  JOSE library the crate does not use. See
  [sign and encrypt with the draft's algorithms](@/docs/library.md#sign-and-encrypt-with-the-draft-s-algorithms).
- **What a restore undid, found and redone, and the erased party's
  fingerprint**, from 0.4.26. `vcon-server audit erasures-missing` reads an
  export of a tenant's log taken before a restore, and reports the
  erasures, deletions, key revocations and exports made after the backup
  that the restored data directory misses; with `--apply` it erases each
  missing party again, recorded as `erase_party` with the actor `restore`.
  An `erase_party` record states a `fingerprint` of the party it erased, a
  leaf of a third form that an earlier verifier cannot check. The catalogs
  move to schema version 17, PostgreSQL to 22: Version 22 adds the column
  `fingerprint` to `audit` and `admin_audit`, NULL for every record there
  is; on PostgreSQL run `vcon-server migrate` first. See
  [back up and restore](@/docs/backup-and-restore.md#find-what-the-restore-undid).
- **Metrics for erasures and purges, `GET /metrics`**, from 0.4.26. An
  operator key that holds the scope `metrics`, and nothing else, reads in
  Prometheus's text format the erasures this process answered by outcome
  and each tenant's purges, those a key rotation completed and those
  awaiting one. Make the key with
  `vcon-server key create --operator --scope metrics`. Each scrape is
  counted in the admin log as action `metrics`, one record per key, status
  and minute. Release 0.4.25 never reads such a key: it refuses the
  catalogs 0.4.26 has opened (schema version 17, PostgreSQL 22), so go
  back to 0.4.25 from the copy of the data directory, or the dump of the
  database, taken before the upgrade. See
  [metrics](@/docs/http-api.md#metrics).
- **Conformance vectors for the vCon core draft**, from 0.4.26.
  `conformance/core-04/` holds 31 vCons, valid and invalid, each citing its
  section of the core draft, with a `manifest.json` any implementation can
  read; CI sends each to the server's `POST /vcons`. See
  [conformance vectors](@/docs/conformance.md).
- **A Lean model of the vCon core draft**, from 0.4.27. `formal/lean`
  holds a Lean 4 model of the structural rules of
  draft-ietf-vcon-vcon-core-05 for an unsigned vCon, with proofs that CI
  checks, and the vectors that compare the `vcon` library's reader with
  it. The reader itself is unchanged by it. See the
  [Lean model of the vCon draft](@/docs/formal-model.md).
- **A page on recording and data-protection law, and a notice on the home
  page**, from 0.4.27.
  [Recording and data-protection law](@/docs/recording-law.md) lists, by
  jurisdiction, what the cited law asks of whoever records conversations
  and keeps them, and which features of the server relate to each duty.
  It is not legal advice.
- **Signed vCons verify with `RS256`, and with `alg` in either header**,
  from 0.4.27. `signatures.trusted_keys` takes `RSA` keys of 2048 to 8192
  bits. The algorithm and `kid` of a signature are read from its protected
  header or else from `header`, and a signature with no `protected` member
  is verified, as draft-ietf-vcon-vcon-core-05 allows. A signature object
  with no `header`, or with a name in both headers, never verifies. See
  [signed vCons](@/docs/configuration.md#signed-vcons).
- **Conformance vectors for core-05, in `conformance/core-05/`**, from release 0.5.0. 151
  vCons, valid and invalid, each citing its section of
  draft-ietf-vcon-vcon-core-05, beside the `core-04` suite; CI sends each
  to the server's `POST /vcons`. The server refuses every invalid one:
  `vcon-server.json`, the list of those it still stores, is empty.
  See [conformance vectors](@/docs/conformance.md).
- **A vCon is checked against every rule of the draft it names**, from release 0.5.0. A vCon
  that says `"vcon": "0.5.0"` is held to every MUST of
  draft-ietf-vcon-vcon-core-05 for an unsigned vCon, one that says
  `"0.4.0"` to draft-ietf-vcon-vcon-core-04, and one with no `vcon` member
  is stored when it keeps the rules of either. Any other version is
  refused. A broken rule is answered 422 with the rule's id, its draft and
  a JSON Pointer to the place, by create, replace and the MCP tools alike.
  A vCon already stored is not checked again. A `content_hash` beside an
  inline `body` is compared with it; the file at a `url` is fetched only since
  0.6.0, for a tenant that asks for it with `url_fetch`.
  Release
  0.4.27 stores a vCon that breaks these rules, so read
  [what 0.5.0 refuses](@/docs/upgrading.md#what-0-5-0-refuses-that-0-4-27-stores)
  before you upgrade. The rules are in the `vcon` library, as
  `vcon::rules`. See
  [storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).
- **Sessions and events in the masked view**, from release 0.5.0. For a vCon that says
  `"vcon": "0.5.0"`, `GET /vcons/{uuid}?view=masked` answers how many
  Session Objects and Event Objects it has and one line for each, with
  times, lengths and the numbers of the parties, dialogs and sessions they
  name; a `session_id`, a `description` and a `button` are never shown.
  The console and the terminal UI show the lines. See the
  [masked view](@/docs/http-api.md#masked-view).
- **A reveal shows a redacted string as an export writes it**, from release 0.5.0. In the
  console and the terminal UI, a part of a vCon of 0.5.0 shows
  `[redacted TYPE]` where the text holds `__REDACTED_REF_n`, and never the
  entry's `orig`. The whole vCon is shown as stored, under a list that
  names each redacted string; that reveal and a download are the only
  places an `orig` appears, both under the `read` scope and recorded as
  `reveal_all`. See the [console](@/docs/console.md#open-a-vcon-masked).
- **An erasure sets `updated_at` in a core-05 vCon**, from release 0.5.0. The new version of
  an erased vCon says when it was changed, as section 4.1.6 of core-05
  asks. See [per-party erasure](@/docs/per-party-erasure.md#a-vcon-of-0-5-0).
- **The library holds fetched bytes to a `content_hash`**, from release 0.5.0.
  `ContentHash::matches` and `ContentHash::check` compare the bytes of a
  file your code fetched with the hashes beside its `url`, for SHA-512,
  SHA-384 and SHA-256, and `ContentHash::sha512` makes the hash to write.
  The server itself fetches a `url` only since 0.6.0, for a tenant whose
  `url_fetch` is `require`. See
  [the vcon library](@/docs/library.md#the-rules-of-each-draft).
- **The Lean model states 113 rules, and judges the migration**, from release 0.5.0.
  The model of `formal/lean` also holds the rules on the syntax of a date,
  a uuid, a media type, a content hash, a URL and a DID, on inline content
  and its SHA-512 hash, on parties and on redacted strings, and the reader
  agrees with it on about 6,900 vCons; two rules of the reader, on
  `must_support`, are not in it. A second set of vectors holds the
  library's migration to write what the model's writes. Release 0.4.27 has
  the 74 structural rules. See the
  [Lean model of the vCon draft](@/docs/formal-model.md).
- **String redaction in the `vcon` library**, from release 0.5.0. `Vcon::redact_string`
  replaces a substring with `__REDACTED_REF_n` in every string of a vCon
  and writes its entry in `redacted_strings`, as section 4.1.16 of draft
  -05 says; `Dialog::redacted_segments` writes the parts of a recording
  that were rewritten. See [the vcon library](@/docs/library.md).
- **Redacted strings are checked and read**, from release 0.5.0. In a vCon that says
  `"vcon": "0.5.0"`, `redacted_strings` must be an array of entries, each
  with a `ref` of its own from 1 to 99999, and a redacted segment of a
  recording must have `start` and `end`; a vCon that breaks this is
  answered 422 ([`bad-redacted-string`](@/problems/bad-redacted-string.md),
  [`bad-dialog`](@/problems/bad-dialog.md),
  [`bad-index`](@/problems/bad-index.md)). A reference with an entry is no
  longer text of the conversation: a search does not match it, the masked
  view says `number redacted`, `address redacted` or `name redacted`, and
  an export at `full` writes `[redacted TYPE]`. The library reads the
  entries with `vcon::read::RedactedStrings`. See
  [the vcon library](@/docs/library.md#redacted-strings).
- **What the server writes into a core-05 vCon is core-05**, from release 0.5.0. Erasing a
  party of a vCon of 0.5.0 follows core-05's sessions and events, marks
  the new version `redacted_from`, and leaves a vCon that keeps every rule
  of 0.5.0; the answer lists `sessions` and `events`. A vCon of 0.4.0 is
  erased as before. `analysis_sources` takes `sessions`, `attachment` and
  `analysis` as sources in a vCon of 0.5.0, `voice_metadata` asks it to
  list `voice_signal` in `extensions`, and the masked view names its
  dialogs by core-05's types. A `content_hash` beside an inline `body` is
  compared with the body, and a hash of other bytes is refused. See
  [per-party erasure](@/docs/per-party-erasure.md#a-vcon-of-0-5-0).
- **A warning on recording law at each start, and the setting that ends
  it**, from release 0.5.0. `serve` logs one `WARN` line after `serving`: you are responsible
  for determining that storing your conversations is lawful, with the
  address of [recording and data-protection law](@/docs/recording-law.md).
  `recording_law.acknowledged` in the configuration ends the line and does
  not make a recording lawful; `serve --help` and the foot of the console
  name the page too. See
  [configuration](@/docs/configuration.md#recording-law).
- **A tenant setting for encrypted vCons, and a count of them**, from release 0.5.0.
  The server cannot read an encrypted (JWE) vCon, so it stores one without
  any check of its content, its lawful basis or a consent recorded inside
  it. A tenant's setting `encrypted_vcons` set to `refuse` makes create,
  replace and the MCP tools `vcon_store` and `vcon_replace` refuse one with
  [`encrypted-refused`](@/problems/encrypted-refused.md). While it is
  unset, one is refused only when `analysis_sources`, `voice_metadata` or
  the server's `signatures.require` is in force, since none can be checked
  on it; `accept` stores it all the same. From 0.6.0, `url_fetch` set to
  `require` refuses one too, and a tenant whose key is in `[decryption]`
  has it opened and checked instead (see below). `GET /metrics` counts them
  in `vcon_encrypted_vcons_total` by outcome (stored unchecked, refused,
  skipped by a search, shown unread in a masked view), and each store
  writes a log line that says its lawful basis was not checked. See
  [encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons).
- **Bounded proofs of three decisions**, from release 0.5.0. `scripts/kani.sh` runs ten proofs
  under the Kani model checker: the scope check passes no key for a scope
  it lacks, the reader tells every combination of form members to be one
  form or refuses it and refuses every unsupported `critical` name, and
  opening a sealed blob of up to 64 bytes reads and writes only inside its
  buffers. CI runs them, and plants a fault for each to see it fail. See
  [proofs](@/docs/development.md#proofs) for the bounds and for what no
  proof covers.
- **Mutation testing of the security-critical modules**, from release 0.5.0.
  `scripts/mutants.sh` runs cargo-mutants over the scope check and the
  keys' rules, erasure, the sealing and wrapping of keys, signature
  verification and the `vcon` library: it changes the code one place at a
  time and lists each change no test notices. A workflow runs it each
  Sunday and keeps the list; there is no floor, and the server's mutants
  are judged by its unit tests alone. See
  [mutation testing](@/docs/development.md#mutation-testing).
- **`vcon-server convert`, and `vcon::migrate` in the library**, from release 0.5.0. The
  command prints the 0.5.0 syntax of the unsigned 0.4.0 vCon in a file, as
  Appendix A.1 of draft-ietf-vcon-vcon-core-05 describes, and changes
  nothing stored: a stored vCon stays as it was stored. A signed or an
  encrypted vCon is refused, and so is a vCon the appendix gives no valid
  0.5.0 form, with the member at fault named. See
  [convert a 0.4.0 vCon](@/docs/command-line.md#convert-a-0-4-0-vcon).
- **`vcon-server migrate` brings the catalogs in the data directory up to
  date**, from release 0.6.0, one line for `server.sqlite` and one for each tenant's catalog
  it migrated, and `check` migrates no catalog: on an older schema it
  names the version and `migrate`, and changes no file. See
  [the command line](@/docs/command-line.md#storage).
- **Warnings**, from release 0.6.0. `POST /vcons`, `PUT /vcons/{uuid}`, `vcon_store` and
  `vcon_replace` answer what the vCon's draft asks with SHOULD that it does
  not do, when it leaves any of it out, never refusing it. See
  [warnings](@/docs/storing-vcons.md#warnings).
- **The tenant settings `unversioned_vcons` and `unlisted_members`**, from release 0.6.0. A
  vCon with no `vcon` member, and a 0.5.0 vCon with a member no draft
  defines that `extensions` does not account for, are refused unless the
  tenant sets one of them to `accept`. See
  [members no draft defines](@/docs/storing-vcons.md#members-no-draft-defines).
- **26 more conformance vectors in `conformance/core-05/`**, from release 0.6.0, 177 in all.
  See [conformance vectors](@/docs/conformance.md).
- **The channels of a recording**, from release 0.6.0. A recording of two channels or more,
  counted from the header of an inline WAV, FLAC, Ogg Opus, Ogg Vorbis or
  MP3 body, needs a `parties` of one entry per channel. See
  [the rules of the vCon's draft](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft).
- **The tenant setting `url_fetch`, and `[url_fetch]` in the
  configuration**, from release 0.6.0. Each file a vCon refers to by `url` is fetched, from
  the hosts the operator lists, and held to its hash, its media type and
  its channels. See [files at a url](@/docs/storing-vcons.md#files-at-a-url).
- **Encrypted vCons a tenant's key opens**, from release 0.6.0. With a tenant's private key
  in `[decryption]`, each of its encrypted vCons is opened in memory and
  the vCon inside checked as any vCon is. See
  [encrypted vCons a tenant's key opens](@/docs/configuration.md#encrypted-vcons-a-tenant-s-key-opens).
  The library's `vcon::decrypt` does the same for a producer, with
  `RsaOaepKey` and `A256CbcHs512`; see
  [open an encrypted vCon](@/docs/library.md#open-an-encrypted-vcon).
- **`vcon-server recheck`**, from release 0.6.0. It reads every stored vCon again under the
  rules of this release, and with `--apply` rewrites each unsigned 0.4.0
  vCon in the syntax of 0.5.0, the old version kept. See
  [recheck stored vCons](@/docs/command-line.md#recheck-stored-vcons).
- **`vcon-server stop --config <file>` stops one server and no other**,
  since release 0.6.1: the server that holds the configuration's data
  directory, after which it waits until that server has exited. A
  `vcon-server` with another data directory, or in a container, is never
  signalled. See [the command line](@/docs/command-line.md#serving).
- **Only `serve` writes the data directory's `lock` file**, since release
  0.6.1, and it keeps its process id there; `check` and the other commands
  that run alone leave it as it was. See
  [the command line](@/docs/command-line.md#serving).
- **`backup` and `export parquet` take a bare directory name**, since
  release 0.6.1, such as `backup-1`, made in the directory the command runs
  in.
- **A warning before a key expires**, since release 0.6.1: the
  server logs each such key once a day, and `GET /metrics` counts them in
  `vcon_keys_expiring_soon`. Release 0.6.1 warns 14 days before; since
  0.6.2 the period is `keys.expiry_warning_days`, 31 days by default. See
  [key expiry](@/docs/operations.md#key-expiry).
- **`audit verify`** (since 0.6.2): `vcon-server audit verify` checks a
  tenant's log or the admin log end to end, live beside a server or as an
  export in files with no configuration, and names the first record that
  breaks it. See
  [verify an audit log](@/docs/read-audit-logs.md#verify-an-audit-log).
- **The inventory of a server, and `fleet inventory`** (since 0.6.2, cargo
  feature `fleet`, off until the configuration says
  `fleet.inventory = true`): `GET /admin/inventory` on the operator
  listener for a key of the new operator scope `inventory`, and
  `vcon-server fleet inventory`, which reads it from every server a hosts
  file names and reports what needs attention. See
  [read several servers as a fleet](@/docs/fleet.md).
- **The root key in the transit engine of OpenBao or HashiCorp Vault**
  (since 0.6.2): `key_wrap.backend = "openbao-transit"` or
  `"vault-transit"`, with its `[key_wrap.<backend>]` table, and
  `rekey master --to-backend openbao-transit` (or `vault-transit`) to move
  a data directory's root to it and `--to-backend file` to move it back,
  with the catalogs in the data directory. Its tests run against OpenBao
  2.7.4 and Vault 2.2.2 in CI. See
  [keep the root key in OpenBao or Vault](@/docs/openbao-transit.md).
- **The log says which job held a tenant's catalog** (since 0.6.3): one
  `WARN` line for each hold of a SQLite catalog's connection of a second or
  longer and, with `log.catalog_holds = true`, the time of each job and class
  of work once a minute. See
  [who holds a catalog](@/docs/operations.md#who-holds-a-catalog).
- **A bounded wait for a tenant's catalog** (since 0.6.3): a request that
  has waited 30 seconds for it is answered 503 `unavailable` with
  `Retry-After`, and nothing is stored; and the server's own scans of a
  large tenant let requests in between. See
  [a tenant of ten million vCons](@/docs/scale.md#a-tenant-of-ten-million-vcons).
- **Objects read from either place** (since 0.6.3): an object file is read
  and removed in its tenant's `objects/` or in the directory below it named
  by its id's first two digits. Release 0.6.3 writes the first place only; a
  later one can write the second and still go back to 0.6.3. A directory
  that takes no more files is answered 507 `directory-full`. See
  [directory full](@/docs/troubleshooting.md#directory-full).
- **SQLCipher's OpenSSL is compiled in** (4.0.4 since 0.6.4). It takes its
  settings from the server alone. See [keys](@/docs/security.md#keys).
- **A backup under OpenBao or Vault opens** (since 0.6.5): `backup` copies
  `registry.key`, opens the copy before it reports success, and names the key
  the copy needs. See
  [repair a backup](@/docs/openbao-transit.md#repair-a-backup-made-by-0-6-2-to-0-6-4).
- **Object files spread over 256 directories** (since 0.6.5): a new object
  file is written in the directory below its tenant's `objects/` named by
  its id's first two digits. A file that a release up to 0.6.4 wrote stays in
  `objects/` itself, and is read and removed there. A downgrade reaches back
  to 0.6.3 only. See
  [upgrade from 0.6.4](@/docs/upgrading.md#from-0-6-4-to-0-6-5).
- **`check` names the OpenSSL compiled into the server** (since 0.6.5), in
  the member `openssl` of its summary line. See
  [checking](@/docs/command-line.md#checking).
- **The client program** (since 0.6.6): `vcon-client` stores, reads, lists,
  checks and compares vCons on a server from another machine, and is a Rust
  library too. See
  [use a server from another machine](@/docs/vcon-client.md).
- **The words of a refusal in the `vcon` library** (since 0.6.6):
  `Rejection::slug` and `Rejection::title` give the problem type and the
  title vcon-server answers with.
- **A build on the system's OpenSSL** (since 0.6.6): the cargo feature
  `openssl`, in place of the default `aws-lc`
  (`--no-default-features --features openssl,s3,tui`), builds the server on
  OpenSSL 3.5 or later for TLS, data at rest and the catalogs. The release
  binaries stay on AWS-LC. `vcon-server --version` and `check` name the
  library. See [cryptography](@/docs/cryptography.md).
- **The TLS profile `approved`** (since 0.6.6): `tls.profile = "approved"`
  is `hybrid` without X25519 alone and ChaCha20-Poly1305, the two
  algorithms no NIST standard approves. It becomes the default in a later
  release; until then the log names each peer that used one of the two, and
  `GET /metrics` says when one was last used. See
  [the coming default](@/docs/post-quantum-tls.md#the-coming-default).
- **A certificate with one command** (since 0.6.6): `cert create` makes a
  certificate, its key and the authority that clients trust, for a first try
  or a private network. See
  [the command line](@/docs/command-line.md#certificates).
- **A warning for plain HTTP** (since 0.6.6): each start names every service
  the server reaches over plain HTTP, and says when an S3 table without
  `storage.s3.access_key_id` may do so. See
  [on the wire](@/docs/security.md#on-the-wire).
- **Sealed backups** (since 0.7.0): `backup` seals a backup to custodians
  whose private keys the server never has. `backup verify` checks one
  without a private key, `restore` opens one, and `check --restored <dir>`
  checks a restored directory with nothing but the root key. See
  [seal backups to a custodian](@/docs/sealed-backups.md).
- **The on-disk format `sealed-backup`** (since 0.7.0), version 1. See
  [the sealed backup format](@/docs/sealed-backup-format.md).
- **Post-quantum signatures** (since 0.7.0): signed vCons with ML-DSA
  (FIPS 204, RFC 9964) verify, `signatures.algorithms` says which
  algorithms count, the header `Vcon-Signature` names the algorithm of a
  stored one, and `audit.signature_algorithm` signs the audit
  checkpoints with ML-DSA. The catalogs move to schema version 18,
  PostgreSQL to 23, and an earlier release refuses a data directory this one
  has opened. The `vcon` library signs and verifies them too. See
  [post-quantum or classical](@/docs/cryptography.md#post-quantum-or-classical).
- **The C library** (since 0.7.0): `libvcon` checks a vCon and builds one from
  a finished call, for a program in C. See
  [libvcon for C](@/docs/libvcon.md).
- **A classical key exchange refused** (since 0.7.1):
  `tls.allow_classical_tls = false` leaves TLS 1.3 with X25519MLKEM768 or
  SecP256r1MLKEM768, on every listener and every connection the server makes;
  the clients have the setting too. See
  [refuse a classical key exchange](@/docs/post-quantum-tls.md#refuse-a-classical-key-exchange).
- **A certificate of each kind** (since 0.7.1): the files of `tls.cert` and
  `tls.key` may hold one with ML-DSA and a classical one, and each client gets
  the one it can check. `cert create` makes both. See
  [a post-quantum certificate](@/docs/post-quantum-tls.md#a-post-quantum-certificate).
- **`crit` heeded** (since 0.7.1): a signature or an encrypted vCon whose
  `crit` names an extension, or is malformed, does not verify or open, in the
  server and the `vcon` library. See
  [signed vCons](@/docs/configuration.md#signed-vcons).
- **Only signed vCons** (since 0.7.2): `signatures.refuse_unsigned` refuses a
  vCon with no signature, with [`unsigned`](@/problems/unsigned.md). See
  [only signed vCons](@/docs/configuration.md#only-signed-vcons).
- **The key of a signer** (since 0.7.2): `vcon-server jwk` prints the key of a
  PEM file as a JWK, for `signatures.trusted_keys`. See
  [the key of a signer](@/docs/command-line.md#the-key-of-a-signer).
- **The client program in each release** (since 0.7.2): `vcon-client` as an
  archive and as a Debian package. See
  [install the client](@/docs/install.md#install-the-client).
- **Lists and searches under consent** (since 0.7.3): while `consent_required`
  is on, `GET /vcons`, `POST /vcons/search` and their MCP tools need a purpose
  and show only vCons whose consent record allows it. See
  [reading under consent](@/docs/http-api.md#reading-under-consent).
- **The subject and the exact times in an erasure** (since 0.7.3):
  `erase-party` can also erase the vCon's `subject` and cut the times to the
  day. See [erasing one party's data](@/docs/http-api.md#erasing-one-party-s-data).
- **Names left out of an export** (since 0.7.3): `export parquet --omit-names`,
  and `personal`, the list of the columns that hold names and numbers. See
  [export to Parquet](@/docs/export-parquet.md#choose-the-metadata-level).
- **A warning about vCons that never expire** (since 0.7.3): one line at start
  counts the tenants that have not set `live_retention`. See
  [expiry of live vCons](@/docs/retention-and-holds.md#expiry-of-live-vcons).
- **A bound on the bodies held at once** (since 0.7.4): `limits.body_memory`,
  with half of it for one tenant at most. See
  [the bodies held at once](@/docs/configuration.md#the-bodies-held-at-once).
- **A bound on the memory of a vCon's JSON values** (since 0.7.4): 64 MiB, worked
  out before the JSON is parsed. See
  [fixed limits](@/docs/configuration.md#fixed-limits).

## The PostgreSQL catalog preview

Release 0.4.6 is the first that has these, all of the PostgreSQL catalog
preview and behind the `postgres` cargo feature. Release 0.4.5 does not
have them. The how-to states
[the limits of the preview](@/docs/postgres-catalog.md#the-limits-of-the-preview)
once, for every entry here:

- **The feature in the release binaries.** From 0.4.6 on, the release
  binaries have the `postgres` cargo feature: the release build names it.
  Release 0.4.5's binaries were built with the default features alone, and
  `cargo install` and a build from source get it with
  `--features postgres`. A deployment with its catalogs in the data
  directory is unchanged by it.
- **Schema version 23 of the PostgreSQL preview.** `vcon-server migrate`
  from release 0.7.0 on leaves the database at version 23; releases
  0.4.26 to 0.6.6 leave it at 22, releases 0.4.23 to
  0.4.25 leave it at 21, releases 0.4.20 to 0.4.22 leave it at 18, release
  0.4.19 at 16, release 0.4.18 at 15,
  releases 0.4.15 to 0.4.17 at 14, releases 0.4.6 to 0.4.14 at 13 and
  release 0.4.5 at 6, and their servers refuse a database at 23. Version 7
  adds the
  column `seq` to the `version` table and, on PostgreSQL 17 and later,
  grants `vcon_app` `MAINTAIN` on three tables. Version 8 adds triggers:
  the tables `audit` and `admin_audit` take new records and a larger
  `count` of a counted record, and nothing else, from every role, and
  PostgreSQL numbers each row's `seq` whatever the statement says.
  Version 9 is the rule for the count: any larger number, where version 8
  took one more. Version 10 lets a transaction of the registry read, and
  not write, the table `tenant_lock`, which has one row for each tenant
  that has a catalog. Version 11 gives each tenant's audit log a key of
  its own, kept in the table `audit_key` sealed under the tenant's
  catalog key; each record names the key that sealed its target.
  Version 12 adds the table `registry_key`, whose one row names the
  catalog key the registry is sealed under, and the table
  `admin_audit_key`, the key of the registry's audit log. Version 13
  adds the table `storage_claim`, whose one row holds the claim of the
  bucket prefix. Version 14 adds the table `pending_write`, where each
  store or replace records its write under way until its version's row
  is added. Version 15 adds the table `pending_tenant`, where each tenant
  create records itself under way until the tenant's row is added, and
  the table `pending_file`, where each pack run and purge rewrite records
  its new Parquet file under way until the file's row is added, and the
  table `lease`, which names the server that holds the purge sweep or
  the pack run, until a time by the database's clock. Version 16 adds the
  columns of a key backend to `tenant` and `registry_key`, NULL in every
  row there is. Version 17 adds the table `tenant_usage`, each tenant's
  storage counter, with no row until a server first counts the tenant, and
  the registry's table `tenant_limit`, with no row. Version 18 makes every
  audit log a hash tree: each record's place and leaf, the place a record
  closes, and the tables that name the records written before the tree.
  Version 19 adds the sealed column `consent_sealed` to `vcon`, NULL for
  every vCon there is. Version 20 adds the column `renewed_at` to `vcon`,
  NULL for every vCon there is. Version 21 adds the columns `purpose`,
  `signer_kid`, `signer_alg` and `signer_check` to `audit` and
  `admin_audit`, NULL for every record there is. Version 22 adds the
  column `fingerprint` to `audit` and `admin_audit`, NULL for every record
  there is. Version 23 lets a checkpoint and its key be of
  ML-DSA. See
  [after an upgrade from 0.4.5](@/docs/postgres-catalog.md#after-an-upgrade-from-0-4-5).
- **A server and the commands on a PostgreSQL catalog.** With
  `catalog.backend = "postgres"`, `serve` and every command keep the
  registry and every tenant's catalog in the database, with the objects in
  a bucket; release 0.4.5 connects, checks the server and stops. A server,
  a command beside it and a command that runs alone each hold advisory
  locks in the database, as they hold the data directory's lock files. The
  claim of the bucket prefix is a row of the database. The store's
  conformance suite passes on
  PostgreSQL 18, and CI starts a server on it, stores and reads
  through it, restarts it, and runs the key rotation with the binary.
- **Several servers on one database**, from 0.4.18. Servers of one release,
  each with a data directory of its own, share the servers' lock and serve
  the same tenants; one of them at a time, under a lease in the table
  `lease`, runs the purge sweep, and one the pack run, for all, and every
  time one server writes and another judges is read from the database's
  clock. A server of 0.4.17 or earlier serves a database alone. Tests run
  two server processes on one database. See
  [several servers on one database](@/docs/postgres-catalog.md#several-servers-on-one-database).
- **Moving a data directory's catalogs into PostgreSQL** (since 0.6.1).
  `vcon-server catalog move --to postgres` copies the registry and every
  tenant's catalog into an empty database, compares every row and every
  kept version's bytes, and only then gives the database the bucket
  prefix's claim; a move that stops before that leaves the data directory
  in charge. Tests move a deployment with replaced, erased, held, deleted
  and purged vCons on PostgreSQL 18, stop a move during its copy and after
  its comparison, and serve the database after. `catalog move --to local`
  (since 0.6.2) moves them back the same way, tested both ways and cut off
  part way. Packed versions do not move. See
  [move the data directory's catalogs into PostgreSQL](@/docs/postgres-catalog.md#move-the-data-directory-s-catalogs-into-postgresql).
- **Removing a tenant, and rotating a tenant key, in PostgreSQL.** A
  removal deletes the tenant's objects in the bucket and its rows, and
  keeps its audit records and the key of its audit log. A tenant's catalog
  is moved to a new tenant key in one transaction, which changes no audit
  record: the audit key does not rotate with the tenant key.
- **`rekey master` on a PostgreSQL catalog.** One transaction wraps every
  tenant key again under the new master key, makes the registry's sealed
  columns and lookup values again, seals the key of the registry's audit
  log again, replaces the rows of `master_key_use` with one for the new
  key, moves the id in `registry_key` and records `rekey_master`; it
  changes no audit record. The command holds the database's locks, so it
  runs with every server stopped.

## On `main` only

The site is built from the `main` branch, so a page can describe what no
release holds yet. Release 0.7.7 does not have this:

- **A container image of each release:** `ghcr.io/normb/vcon-server`, for
  amd64 and arm64. See
  [take the published image](@/docs/container.md#take-the-published-image).

## Being built

- **A PostgreSQL catalog**, a preview behind the `postgres` cargo feature,
  [frozen](#feature-status) until a user asks:
  `[catalog.postgres]` is read and checked, and a start reads its secret
  files once, connects over TLS with the certificate and host name
  verified, logs in by SCRAM-SHA-256 with channel binding or a client
  certificate, refuses a standby, a read-only server, a superuser and a role
  with `BYPASSRLS`, a role that can change the schema and a schema of any
  other version than the binary's; in release 0.4.5 it then stops, and from
  0.4.6 on it serves (see [the PostgreSQL catalog preview](#the-postgresql-catalog-preview)). `vcon-server migrate` makes the schema, with every
  table under row-level security that gives a query with no tenant no row and refuses it at the first row it examines. Its tests run against PostgreSQL 18 in CI, and its how-to against PostgreSQL 18 on Debian 13, from the PostgreSQL project's apt repository. See
  [keep the catalogs in PostgreSQL](@/docs/postgres-catalog.md).
- **Draft -05 of the vCon core.** The server and the `vcon` crate were
  written to draft -04. From 0.5.0, the writer writes the
  object model of -05, the reader holds a vCon of 0.5.0 to every MUST of
  the draft for an unsigned vCon, and the server reads redacted strings
  and erases a party by the vCon's version. From 0.6.0, the reader also
  holds a vCon to the SHOULDs as warnings, the server fetches and checks
  the file at a `url` for a tenant that asks, opens an encrypted vCon with
  a tenant's key, and `recheck` checks stored vCons again and migrates
  them. Left: only what cannot apply to a server.
  [Standards](@/standards.md#how-far-draft-05-is-followed) lists what is
  followed and what is not.
- **Review:** a review of the code against its design, a review of every
  feature against its tests, and a full fault-injection run. The reviews
  made so far, each of some changes, are recorded on
  [security reviews](@/docs/security-review.md).

The [commit history](https://github.com/NormB/vcon-server/commits/main)
records each change as it lands, with the reason in its message.
