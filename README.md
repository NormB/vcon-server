# vcon-server

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/lockup-dark.svg">
  <img src="assets/brand/lockup-light.svg" alt="vcon-server" height="48">
</picture>

[![CI](https://github.com/NormB/vcon-server/actions/workflows/ci.yml/badge.svg)](https://github.com/NormB/vcon-server/actions/workflows/ci.yml)
[![OpenSSF Scorecard](https://api.securityscorecards.dev/projects/github.com/NormB/vcon-server/badge)](https://scorecard.dev/viewer/?uri=github.com/NormB/vcon-server)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/15941/badge)](https://www.bestpractices.dev/projects/15941)
[![codecov](https://codecov.io/gh/NormB/vcon-server/graph/badge.svg)](https://codecov.io/gh/NormB/vcon-server)
[![XERJ Corpus Hub contributor](https://hub.xerj.org/contributors/NormB/badge.svg)](https://hub.xerj.org/contributors/NormB)

A server that stores [vCons](https://datatracker.ietf.org/wg/vcon/about/), the
IETF conversation-record format, encrypted at rest, and returns them only to
the keys allowed to see them.

> [!WARNING]
> **Check that you may record and keep these conversations.** Recording
> conversations, and keeping the recordings, transcripts and personal data in
> them, is regulated. If you run vcon-server, you are responsible for
> determining that capturing and storing your conversations is lawful where
> you and each party are.
> [Recording and data-protection law](https://vcon-server.com/docs/recording-law/)
> lists the rules by jurisdiction, with their sources. It is not legal advice.

A vCon holds a conversation: who took part, the dialog itself, and what was
learned from it. That is some of the most sensitive data a business keeps,
and much of it must be kept for a fixed time and then destroyed, unless a
court says otherwise. vcon-server is the place a producer sends vCons to and
the place they are read back from: an HTTP API over an encrypted store, with
tenants kept apart, every API request recorded, and retention periods and
legal holds applied to each vCon.

This vcon-server, an encrypted vCon store with retention, legal holds and an
audit log, is not the vCon Conserver. The Conserver, a pipeline that runs
vCons through chains of processing steps, is at
[github.com/vcon-dev/vcon-server](https://github.com/vcon-dev/vcon-server).

Post-quantum hybrid key exchange (X25519MLKEM768) on by default, with an
opt-in [CNSA 2.0 profile](https://vcon-server.com/docs/cnsa2-tls/) that uses
ML-KEM-1024 alone. See [post-quantum TLS](https://vcon-server.com/docs/post-quantum-tls/).

**Status: 0.7.4 released.** The `vcon` and
`vcon-server` crates are on crates.io, and the server for Linux on x86_64 and
aarch64 is on [GitHub](https://github.com/NormB/vcon-server/releases).
[What is built](https://vcon-server.com/docs/status/) says what works today,
and [the 1.0 checklist](https://vcon-server.com/docs/production-checklist/)
the work planned before release 1.0.

**Known limitations in 0.7:**

- The PostgreSQL catalog is a preview: read
  [its limits](https://vcon-server.com/docs/postgres-catalog/#the-limits-of-the-preview).
- No HSM and no cloud KMS: the root key is held by a file on the server's
  host or, with the catalogs in the data directory, by
  [the transit engine of OpenBao or HashiCorp Vault](https://vcon-server.com/docs/openbao-transit/)
  ([what is left](https://vcon-server.com/docs/production-checklist/#keys-kept-in-a-kms-or-an-hsm)).
- No sign-in: [users, memberships and sessions](https://vcon-server.com/docs/session-origin/)
  are set up, but no request is allowed by one yet; a request is allowed
  only by an API key.
- One server per data directory; several servers only on the PostgreSQL
  preview ([several servers](https://vcon-server.com/docs/production-checklist/#several-servers-on-one-postgresql-database)).
- Scale is published to 100,000 vCons on a GitHub-hosted runner with 4
  virtual CPUs, the server and the harness together
  ([scale numbers](https://vcon-server.com/docs/scale/)).

The documentation is at [vcon-server.com](https://vcon-server.com/docs/).

By default (the `hybrid` TLS profile), every TLS connection the server makes
offers the hybrid key exchange X25519MLKEM768 first, and its listeners agree
on it with a client that offers it: X25519 combined with ML-KEM-768, the
NIST-standard key encapsulation of FIPS 203, as RFC 10024 defines it for TLS
1.3. A peer without it agrees on a classical group, and the connection goes
ahead: the server prefers secp384r1, then the client's first of X25519 and
secp256r1. A client that sent only an X25519 key share, as OpenSSL 3.4 and
earlier do by default, takes one extra round trip (a HelloRetryRequest)
for secp384r1. A connection that agrees on the
hybrid group is protected against decryption later by a quantum computer;
the certificates and their signatures stay classical. The opt-in
[CNSA 2.0 profile](https://vcon-server.com/docs/cnsa2-tls/) (`tls.profile = "cnsa2"`) uses
ML-KEM-1024 alone.
[Post-quantum TLS](https://vcon-server.com/docs/post-quantum-tls/) lists each connection and
how to check the group a connection agreed.

## What is built

The same list as [what is built](https://vcon-server.com/docs/status/),
where each item is described in full. Features no user has asked for are
frozen: maintained for security and correctness, no new features until a user asks.
[Feature status](https://vcon-server.com/docs/status/#feature-status)
says which they are.

In short: the server seals every stored version under its own AES-256-GCM
key, keeps tenants and their keys apart, records every API request in an
audit log kept as a hash tree with signed checkpoints, and purges what the
retention periods say to purge, unless a legal hold stops it. Around that
store sit the HTTP API, the console, the terminal UI, the MCP server for AI
agents, S3 and Parquet storage, and post-quantum TLS. The list below names
every part.

- **Input checks:** the three vCon forms, plain or gzipped, checked by the
  `vcon` library crate. An encrypted vCon is stored unread: the server
  cannot check its content, lawful basis or consent, which stay the
  sender's and the decrypter's to check, and it is refused where a tenant
  requires a check that needs to read it; see
  [encrypted vCons](https://vcon-server.com/docs/storing-vcons/#encrypted-vcons).
- **Writing vCons:** `vcon::write` builds a vCon and writes it unsigned,
  gzipped, signed or encrypted.
- **Encrypted storage:** AES-256-GCM per version, tenant keys wrapped by the
  master key, SQLCipher catalogs, crash-safe writes and start-up recovery.
- **Objects in an S3-compatible bucket:** RustFS, MinIO or AWS S3 keeps the
  sealed objects; see
  [keep vCons in an S3 bucket](https://vcon-server.com/docs/s3-storage/).
- **Parquet storage in the bucket:** the objects packed into Parquet files,
  each vCon read back by one ranged read, and a purge that deletes the old
  file before it is done, with manifests for outside readers and small
  files merged; see
  [keep vCons as Parquet files in a bucket](https://vcon-server.com/docs/parquet-storage/).
- **Parquet export:** a copy of a tenant's vCons as Parquet files, in a
  directory or a bucket, written beside a running server.
- **The HTTP API over TLS:** create, read, replace and delete, the legal
  routes, the admin routes and health.
- **The client API:** paged lists, the audit logs over HTTPS, the OpenAPI
  description, and client examples in five languages.
- **The console:** a web page at `/console/`.
- **The MCP server:** tools for AI agents, at `/mcp` and through
  `vcon-server mcp`.
- **The terminal UI:** `vcon-server tui` lists a tenant's vCons in a terminal:
  uuids, versions and times, and each vCon's masked view, with no content
  until a reveal key shows one part.
- **Reveals in the audit log:** a read that shows masked content is
  recorded under an action that names the part shown.
- **A vCon's masked view:** what a vCon holds, with no name, number,
  subject or content, for a client to show before a reveal.
- **The console opens a vCon by the masked view:** the browser receives
  no content until a Reveal, Play or Download.
- **An operator listener:** operator keys on an address of their own.
- **A recording player in the console:** a dialog's inline recording plays
  in a page with its own policy.
- **Connection limits:** a cap on a listener's connections, and time
  limits that close a stalled or idle one.
- **Reports of a broken console policy:** browsers' reports are taken at
  `/console/csp-report` and counted in the admin audit log.
- **Users and memberships, and schema version 9:** people and their roles
  in a tenant, made on the host. The catalogs move to schema version 9,
  which an older release refuses: there is no downgrade, so copy the data
  directory before an upgrade.
- **Roles as scopes, and a tenant's role cap:** each role gives one scope,
  and a tenant has a cap on the roles a membership may be given.
- **Routes for a tenant's administrator:** a key with the scope
  `tenant_admin` reads and changes its tenant's settings, makes, lists
  and revokes its keys, and lists its memberships.
- **Sessions, with no way to start one yet:** the server keeps sessions
  and serves two session routes. No sign-in method exists yet, so nobody
  can sign in as a user.
- **Key expiry and last-used time:** a new key expires 90 days after it
  is made unless its request says otherwise, and every list of keys shows
  when each key expires and when it was last used.
- **Tenants and keys:** scoped bearer keys, revocation and tenant removal.
- **Retention:** periods per tenant or server-wide, and the purge sweep.
- **Audit logs:** one per tenant and one for administration.
- **Hardening:** memory locked, core dumps off, one server per data
  directory.
- **Configuration:** one TOML file, unknown keys refused.
- **The command line:** tenants, keys, audit export, backup and `check`.
- **Key rotation:** `rekey tenant` and `rekey master`.
- **`check`:** every stored version opened and every problem reported.
- **Start-up refusals:** for keys, rotations and catalogs that do not hold
  together.
- **The operator guide:** how-to guides that CI runs, some on each change and
  all on each push to `main`.
- **Fuzzing:** every parser of outside input.
- **Releases:** Linux binaries, an SBOM, checksums with a Sigstore
  signature, and signed build provenance for each archive, the SBOM and
  the checksums.
- **The stability page and its script:** which changes break a client,
  and a comparison of two releases.
- **The scale harness and its numbers:** measured ingest rates and read
  latencies, and a CI run at 100,000 vCons.
- **The `KeyWrap` trait:** the library's interface of the backend that
  holds the root key and wraps tenant keys, with the master key file
  backend the server uses.
- **The `Backend` trait:** a key backend at the root of the key hierarchy,
  which wraps each tenant key under a key of its own.
- **`rekey master --to-backend file`:** moves the registry root, and every
  tenant key, to a new master key file.
- **The `[key_wrap]` table:** the root key's backend (a file, or the transit
  engine of OpenBao or HashiCorp Vault), and how many tenant keys a start
  unwraps at once.
- **The `key-wrap` format:** the on-disk record of a key a key backend
  wrapped.
- **Catalog schema version 11:** room in `server.sqlite` for a key a key
  backend wrapped; an earlier release refuses a data directory this
  release has opened.
- **Bounds on open tenants:** idle tenants' Stores closed, and a cap on
  how many are open, with their keys dropped.
- **Request rates for each key and each tenant, `[limits.rate]`:** past
  its rate, a key or a tenant is refused 429.
- **A storage quota for each tenant, `[limits.quota]`:** a store past a
  tenant's bytes or vCons is refused 507.
- **One tenant's own rates and quota:** set by an operator, read by the
  tenant's administrator.
- **Catalog schema version 12:** each tenant's storage counter.
- **Text search:** a tenant's vCons whose text holds a string, in a time
  window, with nothing indexed.
- **The hash tree of every audit log:** each record's place and leaf; the
  catalogs move to schema version 13, PostgreSQL to 18, and an earlier
  release refuses a data directory this release has opened.
- **Signed checkpoints of every audit log:** checked again at every start.
- **A guide to the post-quantum key exchange:** each TLS connection's key
  exchange, and how to check the agreed group.
- **The CNSA 2.0 TLS profile:** `tls.profile = "cnsa2"` holds every
  connection to TLS 1.3, AES-256-GCM, ML-KEM-1024 and ML-DSA-87.
- **A check of signed vCons, off by default:** `signatures.require`
  refuses a signed vCon that no trusted key signed.
- **A page on the paper "When Voice Becomes Memory":** which of its
  guardrails the server meets, and which it does not.
- **A consent record for each vCon:** set, read and revoke it by uuid; the
  catalogs move to schema version 16, PostgreSQL to 21, and an earlier
  release refuses a data directory this release has opened.
- **The purpose and the signer in the audit record:** a read's purpose and
  a signed store's signer, in a leaf of a second form.
- **A tenant setting `live_retention`:** the sweep deletes a live vCon
  that long after its latest store or renewal.
- **A route to renew a live vCon:** `POST /vcons/{uuid}/renew` starts the
  period again.
- **A tenant setting `consent_required`:** a read names a purpose the
  vCon's consent record lists, or is refused.
- **A check that insights name their source, off by default:** the tenant
  setting `analysis_sources`.
- **A convention for a recording's signal and speaker, and a check of the
  signal, off by default:** `voice_signal`, `voice_speaker` and the tenant
  setting `voice_metadata`.
- **Erasing one party's data from a stored vCon:**
  `POST /vcons/{uuid}/erase-party` keeps a new version without the party and
  destroys every older one with its key.
- **The draft's recommended algorithms in the `vcon` library:** RS256,
  RSA-OAEP and A256CBC-HS512 behind the `aws-lc` feature, off by default.
- **What a restore undid, found and redone, and the erased party's
  fingerprint:** `audit erasures-missing`; the catalogs move to schema
  version 17, PostgreSQL to 22, and an earlier release refuses a data
  directory this release has opened.
- **Metrics for erasures and purges, `GET /metrics`:** Prometheus text for
  an operator key that holds the `metrics` scope alone.
- **Conformance vectors for the vCon core draft:** 31 vCons in
  `conformance/core-04/`, which CI sends to the server.
- **A Lean model of the vCon core draft:** the structural rules of
  core-05 for an unsigned vCon, with proofs CI checks.
- **A page on recording and data-protection law, and a notice on the home
  page:** what the cited law asks, by jurisdiction; not legal advice.
- **Signed vCons verify with `RS256`, and with `alg` in either header:**
  `signatures.trusted_keys` takes `RSA` keys of 2048 to 8192 bits.
- **Conformance vectors for core-05, in `conformance/core-05/`:** 151
  vCons, which CI sends to the server; it refuses every invalid one.
- **A vCon is checked against every rule of the draft it names:** core-05
  or core-04, by its `vcon` member; a broken rule is answered 422.
- **Sessions and events in the masked view:** how many a vCon of core-05
  has, and one line for each.
- **A reveal shows a redacted string as an export writes it:**
  `[redacted TYPE]`, and never the entry's `orig`.
- **An erasure sets `updated_at` in a core-05 vCon:** the new version
  says when it was changed.
- **The library holds fetched bytes to a `content_hash`:**
  `ContentHash::check`, for SHA-512, SHA-384 and SHA-256.
- **The Lean model states 113 rules, and judges the migration:** the
  reader agrees with it on about 6,900 vCons.
- **String redaction in the `vcon` library:** `Vcon::redact_string` and
  `Dialog::redacted_segments`.
- **Redacted strings are checked and read:** a reference with an entry is
  not searched, shown or exported as text of the conversation.
- **What the server writes into a core-05 vCon is core-05:** the erasure
  of a party follows sessions and events and marks `redacted_from`.
- **A warning on recording law at each start, and the setting that ends
  it:** `recording_law.acknowledged`, which makes no recording lawful.
- **A tenant setting for encrypted vCons, and a count of them:**
  `encrypted_vcons`, and `vcon_encrypted_vcons_total` in `GET /metrics`.
- **Bounded proofs of three decisions:** ten proofs under the Kani model
  checker, run by CI.
- **Mutation testing of the security-critical modules:**
  `scripts/mutants.sh`, each Sunday.
- **`vcon-server convert`, and `vcon::migrate` in the library:** a vCon in
  the syntax of core-04 rewritten in that of core-05.
- **`vcon-server migrate` brings the catalogs in the data directory up to
  date:** `check` migrates none and names the command.
- **Warnings:** what the vCon's draft asks with SHOULD is answered in the
  body of a store or replace, never refused.
- **The tenant settings `unversioned_vcons` and `unlisted_members`:** a
  vCon with no `vcon` member, or with a member no draft defines outside
  `extensions`, is refused unless the tenant accepts it.
- **26 more conformance vectors in `conformance/core-05/`:** 177 in all.
- **The channels of a recording:** read from the header of an inline WAV,
  FLAC, Ogg Opus, Ogg Vorbis or MP3 body, one `parties` entry each.
- **The tenant setting `url_fetch`, and `[url_fetch]` in the
  configuration:** files at a `url` fetched from listed hosts and checked.
- **Encrypted vCons a tenant's key opens:** `[decryption]`, and
  `vcon::decrypt` in the library.
- **`vcon-server recheck`:** stored vCons read again under the rules, and
  with `--apply` unsigned core-04 vCons rewritten in core-05's syntax.
- **`vcon-server stop --config <file>` stops one server and no other:**
  the one that holds that data directory, and waits until it has exited.
- **Only `serve` writes the data directory's `lock` file:** with its
  process id; every other command leaves it as it was.
- **`backup` and `export parquet` take a bare directory name:** made in
  the directory the command runs in.
- **A warning before a key expires:** once a day in the log, and
  `vcon_keys_expiring_soon` in `GET /metrics`, `keys.expiry_warning_days`
  before, 31 days by default.
- **`audit verify`:** a tenant's log or the admin log checked end to end,
  live or as an export, and its first broken record named.
- **The inventory of a server, and `fleet inventory`:** `GET
  /admin/inventory` for a key of the `inventory` scope, and one command
  that reads it from every server a hosts file names.
- **The root key in the transit engine of OpenBao or HashiCorp Vault:**
  `rekey master --to-backend` moves it there, and back to a file.
- **The log says which job held a tenant's catalog:** one line for each
  hold of a second or longer.
- **A bounded wait for a tenant's catalog:** after 30 seconds a request is
  answered 503 with `Retry-After`, and nothing is stored.
- **Objects read from either place:** in a tenant's object directory, or in
  the directory below it named by the id's first two digits.
- **The host's OpenSSL configuration is not read:** the OpenSSL compiled in
  for the catalogs takes no provider of the host.
- **A backup under OpenBao or Vault opens:** it holds `registry.key`, and
  `backup` opens each copy before it reports success.
- **Object files spread over 256 directories:** a tenant can hold far more of
  them than one ext4 directory takes.
- **`check` names the OpenSSL compiled into the server:** in its summary line.
- **The client program:** `vcon-client` stores, reads, lists, checks and
  compares vCons on a server from another machine.
- **The words of a refusal in the `vcon` library:** the problem type and the
  title that the server answers with.
- **A build on the system's OpenSSL:** the cargo feature `openssl`, in place
  of AWS-LC.
- **The TLS profile `approved`:** only algorithms that a NIST standard
  approves.
- **A certificate with one command:** `vcon-server cert create`, for a first
  try or a private network.
- **A warning for plain HTTP:** each start names every service the server
  reaches without HTTPS.
- **Sealed backups:** a backup sealed to custodians, whose private keys the
  server never has, checked without a private key.
- **The on-disk format `sealed-backup`:** written down, so that another
  program can read one.
- **Post-quantum signatures:** ML-DSA for signed vCons and for the audit
  checkpoints.
- **The C library:** `libvcon` checks and builds vCons from a program in C.
- **A classical key exchange refused:** one setting refuses every TLS peer
  without a post-quantum key exchange.
- **A certificate of each kind:** one listener serves an ML-DSA certificate
  and a classical one, and each client gets the one it can check.
- **`crit` heeded:** a signature or an encrypted vCon that names an extension
  the server does not know is refused.
- **Only signed vCons:** `signatures.refuse_unsigned` refuses a vCon with no
  signature.
- **The key of a signer:** `vcon-server jwk` makes the file of trusted keys from
  PEM, ML-DSA included.
- **The client program in each release:** `vcon-client` as an archive and as a
  Debian package.
- **Lists and searches under consent:** a tenant that requires consent sees only
  vCons whose record allows the purpose.
- **The subject and the exact times in an erasure:** both can go too, on
  request.
- **Names left out of an export:** `export parquet --omit-names`.
- **A warning about vCons that never expire:** a line at start counts the tenants
  that never chose a period.
- **A bound on the bodies held at once:** `limits.body_memory`, half of it for
  one tenant at most.
- **A bound on the memory of a vCon's JSON values:** 64 MiB, worked out before
  the JSON is parsed.

## Install

A release holds the server as a `.tar.gz` archive for each CPU,
`SHA256SUMS.txt` with the SHA-256 of each file, and
`SHA256SUMS.txt.sigstore.json`, a keyless Sigstore signature over
`SHA256SUMS.txt`. Check the archive with `sha256sum` and the checksums with
`cosign verify-blob`. The
[install page](https://vcon-server.com/docs/install/#download-a-release) gives
each command and what it prints, and the other ways to install: cargo, a build
from source and a container.

## For AI agents

vcon-server serves MCP at `/mcp` on its TLS listener, and through
`vcon-server mcp` for an agent that starts its servers as commands. Each tool
does the work of one HTTP route, with the same API keys, scopes and audit
records. The [MCP page](https://vcon-server.com/docs/mcp/) lists every tool
with its parameters and an example.

## Building

The Rust toolchain is pinned in `rust-toolchain.toml`.

```sh
cargo build --release
scripts/nextest.sh install
scripts/nextest.sh run --workspace
cargo test --workspace --doc
```

The tests run under the pinned [cargo-nextest](https://nexte.st/), which ends
a test still running after 3 minutes and fails it by name; it does not run
doc tests, so `cargo test --doc` runs those.

[S3 object storage](https://vcon-server.com/docs/s3-storage/) and
[Parquet storage](https://vcon-server.com/docs/parquet-storage/), which packs
those objects into Parquet files in the same bucket, are in the release
binaries and in `cargo install`. Both need the `s3` cargo feature, which is
on by default; `cargo build --release -p vcon-server --no-default-features
--features aws-lc` leaves it out.

The [terminal UI](https://vcon-server.com/docs/tui/) is in the release
binaries and in `cargo install` too: the `tui` cargo feature is on by
default, and `--no-default-features` leaves it out as well.

The `postgres` cargo feature adds a preview of the
[PostgreSQL catalog](https://vcon-server.com/docs/postgres-catalog/):
`vcon-server migrate` makes the schema, and a server keeps its registry
and every tenant's catalog in PostgreSQL, reached over TLS, with the
objects in an S3 bucket. Several servers of one release can serve one
database, each with a data directory of its own. The release
binaries have the `postgres` and `fleet` features.
`cargo install` and a build from source get it with
`--features postgres,fleet`; `fleet` builds in the
[fleet inventory](https://vcon-server.com/docs/fleet/). The preview does
nothing until `catalog.backend` is `"postgres"`. Read
[the limits of the preview](https://vcon-server.com/docs/postgres-catalog/#the-limits-of-the-preview)
before using it.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) first. Every commit carries a DCO
sign-off ([Signing off commits](CONTRIBUTING.md#signing-off-commits)); the
[Contributor License Agreement](CLA.md) retired on 2026-11-18, and
contributions made before that day were made under it. [GOVERNANCE.md](GOVERNANCE.md) says who decides and how, and
[MAINTAINERS.md](MAINTAINERS.md) lists the maintainers. [AI_POLICY.md](AI_POLICY.md)
says how AI coding agents take part in the work and which gates every
change passes.

Enable the repository's git hooks once per clone:

```sh
git config core.hooksPath .githooks
```

Before each commit, `.githooks/pre-commit` refuses personal data and AI-tool
attribution in the staged changes (`scripts/scan_forbidden.py`) and checks
that git ignores every export of the private design documents and every
private spec or plan file (a name ending in .local.md), and that none is staged,
that git ignores the Python bytecode directories the script tests write, and that
the project's own files stay visible (`scripts/check-ignored-exports.sh`), and
that the staged CHANGELOG.md keeps the released sections of HEAD and of the
merge base with origin/main (`scripts/check_changelog_released.py index`). Then, on a copy of exactly what is
staged, it checks that every GitHub Action is pinned by commit
(`scripts/check_action_pins.py`) and that `deny.toml` refuses yanked
versions and GPL licenses (`scripts/test_deny_config.py`), runs the checks of the tree
that CI's scan job runs (`scripts/check_hook_steps.py`,
`scripts/check_runner_images.py`, `scripts/check_changelog.py`,
`scripts/check_test_runner.py`, `scripts/ci_success.py check`,
`scripts/clippy_features.py check`, `scripts/check_dependabot.py --walk`,
`scripts/check_test_names.py --walk`, `scripts/check_bundled_openssl.py`,
`scripts/check_glibc.py --docs .` and `scripts/release_list.py check`) and the
how-to runner's own tests, which read the how-to pages
(`scripts/test_docs_test.py`), and runs `scripts/rustfmt.sh --check`,
`scripts/check_style.py --walk`, the rules of the how-to pages
(`scripts/docs_test.py lint`),
`cargo clippy --workspace --all-targets --locked --quiet -- -D warnings`,
the same lint for each feature set CI lints, read from
`.github/clippy-feature-sets.txt` (`scripts/clippy_features.py run --quiet`),
builds the libraries and binaries with no test target, as the release build
makes them (`scripts/check_release_build.py`),
builds the documentation with rustdoc's warnings denied
(`cargo doc --workspace --no-deps --locked --quiet`) (on aarch64, linked by
`scripts/cc-lld.sh` with the toolchain's lld), lints the fuzz package, and runs the
tests of the scripts and `scripts/check_package.py`, which checks what each
crate would publish. The test suites (the workspace under nextest, the
server's tests with the `postgres` feature and the doc tests) run in CI's
"fmt, clippy, tests" job, which "CI success" needs, not in the hook. A commit
with HEAD's tree checks nothing, and a tree the hook passed before is not
checked again (`scripts/hook_stamp.py`). `.githooks/commit-msg` runs the same scan over the commit
message, refuses an email address in any of its trailers, and refuses it when
it has no DCO sign-off
(`scripts/check_dco.py`, see
[Signing off commits](CONTRIBUTING.md#signing-off-commits)). Before each push, `.githooks/pre-push` refuses any outgoing commit
that has no good signature from an allowed signer, whose author or committer
is not the pusher's configured name and email, or whose message
`scripts/scan-commit-messages.sh` refuses, and any that changes the released
sections of CHANGELOG.md against its parents
(`scripts/check_changelog_released.py`). It also refuses a push to `main`
that changes what the live PostgreSQL tests or the how-to scenarios read,
unless they have passed on its tip (`scripts/live_pg.py`,
`scripts/docs_test.py`); CI runs them on every other branch. The
[development page](https://vcon-server.com/docs/development/#gates) describes
each gate.

Test data uses reserved values only: `example.com` addresses, 555-01xx
numbers, and RFC 5737 and RFC 3849 IP addresses. The one exception is the IETF
draft's own examples in `crates/vcon/tests/fixtures/ietf/`, kept unchanged.
`scripts/test-hooks.sh` and `scripts/test-pre-push.sh` test the hooks
themselves, in CI. The commit hook checks a copy of the staged files that it
keeps between commits (`scripts/hook_copy.py`), so cargo builds only what
changed. It runs its tests
with git's `GIT_*` variables pointed at a decoy repository
(`scripts/hook-decoy.sh`), and refuses a test that changes it, so no test
can act on this repository through them; `scripts/test-hook-decoy.sh` tests
that.

## Support the project

[![Sponsor](https://img.shields.io/badge/Sponsor-%E2%9D%A4-db61a2?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/NormB)

## License

Licensed under either of

- [Apache License, Version 2.0](LICENSE-APACHE)
- [MIT License](LICENSE-MIT)

at your option. The same two texts are in [`LICENSES/`](LICENSES), named by
their SPDX identifiers.

Copyright 2026 [Norm Brandinger](https://www.linkedin.com/in/nbrandinger)
