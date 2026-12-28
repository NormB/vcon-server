+++
title = "Roadmap"
description = "What vcon-server plans to do through December 2027, by target month, and what it does not plan to do."
weight = 80

[extra]
group = "project"
+++

The plan on this page runs through December 2027. It lists the milestones
by target month, the work that has no month yet, and what the project
does not plan to do. Each month is a target, not a promise: work can move,
and this page changes when it does. Work on a feature that is
[frozen](@/docs/status.md#feature-status), such as the scale harness or
the PostgreSQL catalog preview, waits until a user asks for it.
[What is built](@/docs/status.md) says what works today, and
[the 1.0 checklist](@/docs/production-checklist.md) the work planned before
release 1.0, the first stable release.

## Milestones

- **January 2027: scale numbers at 10 million and 100 million vCons.**
  - Work: runs of the scale harness on stated hardware, with S3, Parquet
    and PostgreSQL storage, for ingest rate and read latency.
  - Status: the scale harness and the PostgreSQL catalog preview are
    [frozen](@/docs/status.md#feature-status), so this milestone waits
    until a user asks for it, and the month moves with it. CI runs the
    harness at 100,000 vCons today. A run by hand at 10 million vCons
    reached the number of files one ext4 directory takes; from 0.6.5 a
    tenant's new object files are spread over 256 directories. The
    [scale numbers](@/docs/scale.md#results) page shows each measured run,
    and the [1.0 checklist](@/docs/production-checklist.md#published-scale-numbers)
    tracks the rest.
- **February 2027: more maintainers and more ways to install.**
  - Work: two maintainers with merge rights besides the current one,
    signed multi-arch container images on GitHub Container Registry, a
    Helm chart, a signed APT repository, and a static musl build.
  - Status: [MAINTAINERS.md](https://github.com/NormB/vcon-server/blob/main/MAINTAINERS.md)
    lists one maintainer. The release binaries need
    [glibc 2.34 or later](@/docs/install.md#what-the-host-needs), and
    [Run it in a container](@/docs/container.md) builds an image from a
    release.
- **February 2027: keys kept in a KMS or an HSM.**
  - Work: one interface for wrapping keys, with the key file as one
    backend, and backends for HashiCorp Vault Transit, OpenBao, PKCS#11
    (for HSMs), AWS KMS, Azure Key Vault and Google Cloud KMS. Each has a
    key rotation drill. CI tests the first five against a local service,
    and Google Cloud KMS, which has no local service, against recorded
    responses.
  - Status: the interface for wrapping keys is built, and since 0.6.2 the
    root key can be held by the transit engine of OpenBao or HashiCorp Vault
    ([how to](@/docs/openbao-transit.md)), which CI tests against a local
    service. The other backends are not built. [Keys kept in a KMS or an HSM](@/docs/production-checklist.md#keys-kept-in-a-kms-or-an-hsm),
    an item of the 1.0 checklist, tracks the rest.
- **April 2027: a conformance suite for the vCon core draft.**
  - Work: a test for each MUST and SHOULD of the core draft, published for
    other implementations to run, and a public pass and fail matrix of runs
    against other vCon implementations.
  - Status: the first part is in 0.4.26:
    [conformance vectors](@/docs/conformance.md) for the three forms,
    gzip, `uuid`, `created_at` and `critical`, each citing its section,
    which CI runs against the server. From 0.5.0, a second suite has
    vectors for what draft -05 adds, and the server, with the suite's key in
    `[decryption]`, refuses every invalid vector of both.
    [Standards](@/standards.md) lists the
    drafts the server follows today, and
    [how far draft -05 is followed](@/standards.md#how-far-draft-05-is-followed).
- **April 2027: events, metrics and traces.**
  - Work: events for ingest, redaction, hold, release, purge and key
    rotation, sent to HMAC-signed webhooks, NATS JetStream and Kafka, with
    identifiers and metadata only, never content. Prometheus metrics,
    OpenTelemetry traces, and a Grafana dashboard with alert rules.
  - Status: a first slice of the metrics is in 0.4.26:
    [`GET /metrics`](@/docs/http-api.md#metrics) serves the erasures by
    outcome and each tenant's purges, those a key rotation completed and
    those awaiting one, in Prometheus's text format, to an operator key
    that holds the `metrics` scope alone. No events, traces or dashboard
    yet.
- **June 2027: the companion drafts.**
  - Work, in this order: a proof that one audit record is in a signed
    checkpoint, then a SCITT receipt for each signed audit checkpoint, off
    by default, and not one per vCon, since a permanent entry for a vCon
    would outlive its erasure; a lawful basis stored with each vCon and
    checked at each read; the Contact Center extension's fields indexed; the
    World Transcription Format and the SIP Signaling and STIR/SHAKEN
    extensions checked and stored.
  - Status: [Standards](@/standards.md) gains a row for each draft as it
    ships.
- **June 2027: answers for compliance.**
  - Work: Redaction of card numbers and US Social Security numbers,
    recorded as a vCon redaction. Pages that map the server to GDPR, CCPA,
    HIPAA, PCI DSS, SOC 2 and the US two-party consent laws: what the
    server covers, and what is left to the operator.
  - Status: erasure of one party's data is built, by rewriting the current
    version and destroying the keys of the older ones
    ([per-party erasure](@/docs/per-party-erasure.md)); [Retention and
    holds](@/docs/retention-and-holds.md) describes erasure of a whole vCon
    and legal holds.
    [Recording and data-protection law](@/docs/recording-law.md) lists the
    rules of each jurisdiction, the two-party consent laws among them, and
    the features that relate to each. The redaction of card numbers and
    Social Security numbers, and a page on SOC 2, are not built.
- **August 2027: search for compliance.**
  - Work: per-tenant blind (HMAC) indexes of party phone, email and name,
    tags, subject, analysis types and extensions. An optional encrypted
    per-tenant full-text search over transcripts. An eDiscovery export with
    an audit trail and a chain of custody.
  - Status: no page yet.
- **August 2027: a demonstration with sipnab.**
  - Work: one Docker Compose stack of OpenSIPS, Asterisk, sipnab capture,
    vcon-server, PostgreSQL, RustFS, a local whisper.cpp transcription
    worker and queries over MCP. A five-minute walkthrough from a placed
    call to questions about it, and talk submissions to conferences.
  - Status: sipnab's capture stores each call in vcon-server, as
    [store sipnab's calls](@/docs/sipnab.md) shows and CI runs; the stack
    and the walkthrough are not built.
- **September 2027: an outside review of the cryptography, then release 1.0.**
  - Work: a review, from outside the project, of the envelope format, the
    key hierarchy, key rotation, purge and the
    [sealed backups](@/docs/sealed-backup-format.md). What it finds is fixed
    in a release before the project says that the review is done. Release 1.0
    follows when every item of the 1.0 checklist is done. From it on,
    `backup` refuses a plain copy unless the configuration says
    `backup.require_sealed = false`
    ([announced](@/docs/stability.md#changes-announced)).
  - Status: [An outside review of the cryptography](@/docs/production-checklist.md#an-outside-review-of-the-cryptography)
    and the other items of the [1.0 checklist](@/docs/production-checklist.md).

## Planned, with no target month

- **The rest of a server's inventory.** Since 0.6.2,
  [`GET /admin/inventory`](@/docs/http-api.md#inventory) reports a server
  to the operator of several (see
  [read several servers as a fleet](@/docs/fleet.md)). Left: a digest of
  the configuration as it takes effect, with each secret replaced by its
  own digest; the admin log's head as of the answer and how far
  checkpoints lag behind it; the holders of the sweep, pack and checkpoint
  leases on a PostgreSQL database, with their expiry by the database's
  clock; and the counts of refused keys and rate-limited requests since
  the last report.

- **A PostgreSQL catalog out of preview.** From 0.4.6 on, a server keeps
  the registry and the catalogs in PostgreSQL, as a preview behind the
  `postgres` cargo feature, which the release build names (see
  [what is built](@/docs/status.md#the-postgresql-catalog-preview) and
  [the limits of the preview](@/docs/postgres-catalog.md#the-limits-of-the-preview)).
  The command that moves a data directory's tenants into PostgreSQL and
  back is built:
  [`catalog move --to postgres`](@/docs/postgres-catalog.md#move-the-data-directory-s-catalogs-into-postgresql)
  since 0.6.1, and [`catalog move --to local`](@/docs/postgres-catalog.md#move-them-back)
  since 0.6.2. Left: moving packed versions, which a move refuses today.
  The catalog stays a preview until packed versions move and the move
  has served a deployment in use for a week. Several servers on one
  database is
  [an item of the 1.0 checklist](@/docs/production-checklist.md#several-servers-on-one-postgresql-database).

## Not planned

- **A new name.** The project keeps the name vcon-server, and its site
  stays at vcon-server.com.
- **A processing pipeline.** vcon-server stores vCons and returns them. It
  does not run vCons through chains of processing steps, as the
  [vCon Conserver](https://github.com/vcon-dev/vcon-server) does. A worker
  such as a transcriber reads and writes through the HTTP API.
- **Windows builds.** The server is built and tested on Linux on x86_64 and
  aarch64 only (see [what the host needs](@/docs/install.md#what-the-host-needs)).
  No Windows work is planned. Pull requests that add Windows support are
  welcome.
- **Native UTCP support.** The server serves its OpenAPI document at
  `GET /openapi.json` (see [the HTTP API](@/docs/http-api.md)), which a
  client can read.
- **A JavaScript framework or generated user interface in the console.**
  The [web console](@/docs/console.md) stays plain JavaScript under a
  strict Content-Security-Policy, and sends no data it shows to a language
  model.

A milestone moves to [What is built](@/docs/status.md) when it ships. The
[commit history](https://github.com/NormB/vcon-server/commits/main) records
each change as it lands.
