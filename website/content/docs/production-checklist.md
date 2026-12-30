+++
title = "The 1.0 checklist"
description = "The work planned before vcon-server's release 1.0, the first stable release: each item's state, what is left, and the evidence."
weight = 82

[extra]
group = "project"
+++

Release 1.0 is the first stable release of vcon-server: from it on, a release
that breaks a surface of the [contract](@/docs/stability.md) is a new major
version. These are the things planned before it. Each item states what is done and what is left, and
links its evidence: a page of this site, a file in the repository, a test
or a CI job. An item is stated as done only when a CI job runs its
evidence. [What is built](@/docs/status.md) says what works today, and the
[roadmap](@/docs/roadmap.md) lists the next milestones.

A test in the repository holds this page to the code: each link must lead
to a page and heading of the site, a file in the repository, a test its
file defines or a job its workflow defines.

## Several servers on one PostgreSQL database

**State:** Partly done.

The catalogs can be kept in PostgreSQL, a preview behind the `postgres`
cargo feature, which the release binaries have. CI runs the store's
conformance suite and a server on PostgreSQL 18. Several servers
serve one database: each store or replace, tenant create and new pack
file records itself under way, recovery keeps what another server may
still have under way for an hour, and one server at a time holds the
purge sweep and the pack run under a lease timed by the database's
clock. CI runs two server processes on one database on PostgreSQL 18.

`catalog move --to postgres` (since 0.6.1) moves a data directory's
tenants into PostgreSQL, and `catalog move --to local` (since 0.6.2) moves
them back; a tenant with packed versions does not move.

From release 0.7.6 a server that is without its lock on the database, as after
a failover, refuses requests until it has the lock again.

Left: moving packed versions; and tests in CI that cut the connection to
PostgreSQL at each step of a write and fail over from a primary to a standby,
with every acknowledged write read back once.

Evidence:

- [the limits of the preview](@/docs/postgres-catalog.md#the-limits-of-the-preview)
- CI job `backends-postgres` in
  [ci.yml](https://github.com/NormB/vcon-server/blob/main/.github/workflows/ci.yml)
- test `a_second_server_on_another_host_serves_the_database_beside_the_first` in
  [serve.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/serve.rs)
- [move the data directory's catalogs into PostgreSQL](@/docs/postgres-catalog.md#move-the-data-directory-s-catalogs-into-postgresql)
- test `a_deployment_moves_into_postgres_and_back_whole` in
  [catalog_move.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/catalog_move.rs)
- the rule for writes under way in
  [pending.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/src/store/pending.rs)
- test `a_postgres_catalog_with_s3_objects_conforms` in
  [catalog_tests.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/src/backend/postgres/tests/catalog_tests.rs),
  which runs the conformance suite's checks of writes under way on
  PostgreSQL
- [schema versions](@/docs/postgres-catalog.md#schema-versions) of the
  PostgreSQL catalog: version 14 added the writes under way

## A backup restored in CI

**State:** Partly done.

CI follows the backup how-to on a live server in three setups: with its
objects in the data directory (on Debian and Fedora, and under systemd),
in a MinIO bucket, and packed in Parquet files in a RustFS bucket. Each time it backs the data directory up, changes
it, restores the backup with the objects in the data directory, checks the
restored copy, serves it and reads the page's vCon back byte for byte. A
test takes a backup while vCons are being written, checks it and serves it.

Left: the same in CI with the catalogs in PostgreSQL; a backup taken
before a master key rotation; a backup made by the previous release; and,
in each, a comparison of every restored vCon with what was stored.

Evidence:

- [restore the data directory](@/docs/backup-and-restore.md#restore-the-data-directory)
- [objects in an S3 bucket](@/docs/backup-and-restore.md#objects-in-an-s3-bucket),
  which CI runs in its scenarios `s3` (RustFS, Parquet storage) and
  `s3-minio`
- CI job `docs` in
  [ci.yml](https://github.com/NormB/vcon-server/blob/main/.github/workflows/ci.yml),
  which runs each how-to against a live server
- the how-tos each CI run follows, in
  [docs_test.py](https://github.com/NormB/vcon-server/blob/main/scripts/docs_test.py)
- test `a_backup_taken_under_write_load_checks_whole_and_serves` in
  [serve.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/serve.rs)

## Keys kept in a KMS or an HSM

**State:** Partly done.

The master key is a file the server reads at start and keeps in locked
memory. Since 0.4.18 the registry reaches the root of the key hierarchy
through one interface for wrapping keys, `KeyWrap`, whose one backend,
`FileWrap`, is the master key file. Since 0.4.19 the library also has
`BackendWrap`, which puts a key backend (a KMS or an HSM, whose key never
leaves it) at the root: the registry gets a random root key of its own,
which the backend wraps and the on-disk format `key-wrap` keeps, and each
tenant key is wrapped under a key-encryption key of its own that the
backend wraps. Since 0.6.2 two key backends ship, OpenBao and HashiCorp
Vault Transit (their transit engines, `key_wrap.backend =
"openbao-transit"` or `"vault-transit"`): the server and every command open a data directory
whose root one of them wraps, `rekey master --to-backend` moves a data
directory's root to it and back to a master key file, and CI tests both
against a local service (see
[keep the root key in OpenBao or Vault](@/docs/openbao-transit.md)).

Left: backends for PKCS#11 (for HSMs), AWS KMS, Azure Key Vault and Google
Cloud KMS; a key backend with the catalogs in PostgreSQL; rewrapping every
key under a backend's newest key version; an inventory of the keys and
their cryptoperiods; and a key rotation drill for each backend. CI is to test
the first three against a local service. Google Cloud KMS has no local service:
CI tests its backend against recorded responses, and a maintainer runs
its drill by hand.

Evidence:

- [keys](@/docs/security.md#keys)
- the key file and the derivation, in
  [envelope.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/src/envelope.rs)
- `KeyWrap`, `FileWrap`, `Backend` and `BackendWrap`, in
  [key_wrap.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/src/key_wrap.rs)
- test `a_root_made_then_opened_is_the_same_key` in
  [backend_tests.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/src/key_wrap/backend_tests.rs)
- [the formats](@/docs/on-disk-format.md#the-formats), with `key-wrap`
- [key rotation](@/docs/command-line.md#key-rotation), with
  `rekey master --to-backend file`

## An outside review of the cryptography

**State:** Not started.

The threat model, the trust boundaries and the evidence for them are in
the assurance case. No reviewer from outside the project has read the
envelope format, the key hierarchy, key rotation or purge.

Left: a specification of the envelope format and the key hierarchy, with
test vectors that a second implementation checks in CI; and the review
itself. What it finds is fixed in a release before the project says that
the review is done.

Evidence:

- [the threat model](@/docs/assurance-case.md#threat-model)
- the security policy, in
  [SECURITY.md](https://github.com/NormB/vcon-server/blob/main/SECURITY.md)

## Published scale numbers

**State:** Partly done.

The scale harness, `vcon-scale`, measures the ingest rate, the read
latency percentiles, the bytes on disk per vCon and the server's peak
memory against a running server over HTTPS. CI runs it at 100,000 vCons on
each change and each night, and
fails on any request answered with an error. The
[scale numbers](@/docs/scale.md) page shows each committed result with its
machine and commit; a test holds the page to the result files. CI also
tests the number of round trips each call of the store makes to
PostgreSQL.

Left: runs at 10 million and 100 million vCons on stated hardware, and
runs with S3, Parquet and PostgreSQL storage.

Evidence:

- [the scale numbers](@/docs/scale.md#results)
- CI job `scale` in
  [ci.yml](https://github.com/NormB/vcon-server/blob/main/.github/workflows/ci.yml)
- test `the_page_table_is_the_committed_results` in
  [page.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-scale/tests/page.rs)
- the driver script,
  [scale-run.sh](https://github.com/NormB/vcon-server/blob/main/scripts/scale-run.sh)

- test `a_store_call_costs_a_fixed_number_of_round_trips` in
  [catalog_tests.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/src/backend/postgres/tests/catalog_tests.rs)

## A frozen HTTP API, configuration and on-disk format

**State:** Partly done.

The HTTP API is described in OpenAPI, and a test holds every route to the
HTTP API page. Every table of the configuration file refuses a key it does
not know. [On-disk formats](@/docs/on-disk-format.md) lists every on-disk
format with its version and what each release wrote, and a test holds the
page to the code. The repository keeps a data directory written by each
released binary from 0.4.0 to 0.7.6; on every change, CI opens each one
with the new build, checks it, reads every kept version back byte-equal,
and refuses a catalog one version past the build. From 0.4.6 to 0.7.6 it
also keeps each release's deployment with its catalogs in PostgreSQL and
its objects in Parquet storage, which CI restores and opens the same way on
PostgreSQL 18. CI also upgrades the previous release to this one and
back. Each week, and on each pull request that changes the pinned releases,
a CI job runs the upgrade and downgrade matrix: each release from 0.4.0 to
the newest stores a set of vCons on the data directory, and from 0.4.6 on
PostgreSQL 18; the next release (this build for the newest) reads
each back byte-equal; the release is started again on that data; and this
build reads each back last. A test holds the matrix to the downgrade
sentences of the [upgrade](@/docs/upgrading.md) page. [Stability](@/docs/stability.md) states what 1.0 keeps unchanged
and which changes break a client, and `scripts/contract_diff.py` tells a
breaking change from an additive one, against any release tag, for the
HTTP API and its problem types, the command line and its exit codes, the
configuration keys, types and defaults, the MCP tools and their
arguments, the environment variables, the on-disk formats and the audit
records. The command line, the configuration, the MCP tools, the
environment variables, the on-disk formats and the audit records each
have a snapshot under `contract/`, which a test writes from its source and
holds equal to it. The `Contract` job
runs the comparison against the newest release tag on every pull request
and prints each change; it does not block a merge yet.

Left: the `Contract` job made a required check, so that a breaking change
cannot merge, which is the 1.0 step itself.

Evidence:

- [Stability](@/docs/stability.md#which-changes-break-a-client)
- the classifier, in
  [contract_diff.py](https://github.com/NormB/vcon-server/blob/main/scripts/contract_diff.py)
- its tests, in
  [test_contract_diff.py](https://github.com/NormB/vcon-server/blob/main/scripts/test_contract_diff.py)
- CI job `contract` in
  [contract.yml](https://github.com/NormB/vcon-server/blob/main/.github/workflows/contract.yml)
- the configuration snapshot, in
  [config.json](https://github.com/NormB/vcon-server/blob/main/contract/config.json)
- the command-line snapshot, in
  [cli.json](https://github.com/NormB/vcon-server/blob/main/contract/cli.json)

- the OpenAPI description, in
  [openapi.json](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/openapi.json)
- test `every_route_is_on_the_http_api_page_and_every_row_is_a_route` in
  [docs_pages.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/docs_pages.rs)
- [on-disk formats](@/docs/on-disk-format.md#what-each-release-wrote)
- test `every_format_of_this_build_is_on_the_page_with_its_version` in
  [formats.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/formats.rs)
- the data of each release, in
  [manifest.json](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/data/formats/0.4.0/manifest.json)
  and the directories beside it
- [the data in PostgreSQL and Parquet storage](@/docs/on-disk-format.md#the-data-in-postgresql-and-parquet-storage)
- the PostgreSQL data of each release, in
  [manifest.json](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/data/formats-postgres/0.4.6/manifest.json)
  and the directories beside it
- test `every_fixture_has_its_test_module_and_every_module_a_fixture` in
  [formats.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/formats.rs)
- CI job `backends-postgres` in
  [ci.yml](https://github.com/NormB/vcon-server/blob/main/.github/workflows/ci.yml),
  which restores each release's PostgreSQL data on PostgreSQL 18
- [before you upgrade](@/docs/upgrading.md#before-you-upgrade)
- test `a_failed_upgrade_from_0_4_2_keeps_none_of_its_steps` in
  [v6_tests.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/src/catalog/v6_tests.rs)
- CI job `docs` in
  [ci.yml](https://github.com/NormB/vcon-server/blob/main/.github/workflows/ci.yml),
  which runs the upgrade how-to from the previous release
- CI job `upgrade-matrix` in
  [upgrade-matrix.yml](https://github.com/NormB/vcon-server/blob/main/.github/workflows/upgrade-matrix.yml),
  which measures the upgrade and downgrade of each release
- the measured matrix, in
  [upgrade-matrix.json](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/data/upgrade-matrix.json)
- test `the_upgrade_page_states_each_downgrade_as_measured` in
  [upgrade_matrix.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/upgrade_matrix.rs)
