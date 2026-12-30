+++
title = "On-disk formats"
description = "Every format vcon-server writes to disk or to a bucket, with its version; what each release since 0.4.0 wrote; the rule a new build keeps for the data of an older one; and how a release's data is kept in the repository and tested."
weight = 72

[extra]
group = "reference"
+++

vcon-server keeps its data in a few formats. Each one carries a version
number. This page lists them, the versions each release wrote, and the rule
every build keeps. To move a server to a newer release, see
[upgrade](@/docs/upgrading.md).

## The rule

- A build opens the data directory of every release since 0.4.0. It
  brings each catalog up to its own version the first time it opens it,
  each in one transaction, so a migration that fails leaves the old
  version whole. A PostgreSQL catalog is brought up to date by
  `vcon-server migrate`, never by a server at start.
- A build refuses a version newer than its own, and names it: `schema
  version 18 is not one this build knows` for a catalog in the data
  directory, `the database schema is newer than this binary` for
  PostgreSQL. So an older binary cannot open data that a newer one has
  opened, and the way back from an upgrade is a copy taken before it.
- A change to a format raises its version. The same change adds the
  migration, the version's row on this page and a CHANGELOG entry, and the
  next release adds its own data to the repository (see
  [the data of each release](#the-data-of-each-release)).

The rule covers 0.4.0 and later. Release 0.3.0 and earlier are not tested.

## The formats

| Format | What it is | Version | Where |
|---|---|---|---|
| `catalog` | The SQLite catalogs, encrypted with SQLCipher: `server.sqlite` (tenants, their limits, keys, users, sessions and its audit log) and each tenant's `catalog.sqlite` (its vCons, versions, tombstones, storage counter, consent records, renewal times and audit log). The version is SQLite's `user_version`. | 18 | the data directory |
| `postgres` | The schema of the [PostgreSQL catalog](@/docs/postgres-catalog.md), a preview, in place of the catalogs above. | 23 | the database |
| `envelope` | The first byte of every sealed blob (an object, a wrapped key, and in PostgreSQL a sealed column): AES-256-GCM with a 12-byte nonce and a 16-byte tag. | 1 | objects and catalogs |
| `key-wrap` | The first byte of a key that a key backend other than the master key file wrapped: the backend's kind, the reference of its key, and the backend's ciphertext. Written since 0.6.2, when the root key moves to OpenBao or Vault: the root key's in `registry.key`, and each tenant's key-encryption key's in `server.sqlite`. The kind and the reference (the mount and the key's name) are in clear; see [security](@/docs/security.md#registry-key-and-a-backup-that-holds-it). | 1 | `registry.key` and `server.sqlite` in the data directory |
| `parquet-storage` | The `format` of each manifest of [Parquet storage](@/docs/parquet-storage.md) in a bucket. | vcon-server.parquet-storage/1 | the bucket |
| `sealed-backup` | A backup that [`backup`](@/docs/sealed-backups.md) sealed, from 0.7.0 on: the version in its header. [Its page](@/docs/sealed-backup-format.md) describes every byte. | 1 | where `backup` writes it |
| `export-manifest` | The `format` of the manifest that [`export parquet`](@/docs/export-parquet.md) writes. | 1 | the export directory |
| `export-columns` | The `vcon-server.schema` value in the key-value metadata of each Parquet file `export parquet` writes: the columns. | 1 | the export directory |

The server reads back the first six. The two export formats are written
for other programs, such as DuckDB, and the server never reads them.

### Where an object file is

With the objects in the data directory, a version's sealed blob is one file
below `tenants/<tenant id>/objects/`. Its place is no format with a version:

| Release | Writes | Reads and removes |
|---|---|---|
| up to 0.6.2 | `objects/<version id>` | that place only |
| 0.6.3 and 0.6.4 | `objects/<version id>` | both places |
| from 0.6.5 | `objects/<first two digits>/<version id>` | both places |

The two digits are the first of the version id, so there are at most 256
such directories. Each is made when its first file is written. No file is
moved from one place to the other. So 0.6.2 or earlier opens a data
directory that 0.6.5 wrote, its catalogs being of a version it knows, but
reports each vCon 0.6.5 stored as damaged: see
[upgrade from 0.6.4](@/docs/upgrading.md#from-0-6-4-to-0-6-5). A backup's
object files are in the place the release that wrote it uses.

The key of each catalog is HKDF-SHA256 of its parent key, with no salt and
the info `vcon-server/v1 catalog`: the master key's for `server.sqlite`, the
tenant key's for a tenant's catalog. [Security](@/docs/security.md)
describes the key hierarchy.

## What each release wrote

| Release | `catalog` | `postgres` | `envelope` | `key-wrap` | `parquet-storage` | `sealed-backup` | `export-manifest` | `export-columns` |
|---|---|---|---|---|---|---|---|---|
| 0.4.0 | 4 | none | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.1 | 4 | none | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.2 | 4 | none | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.3 | 4 | none | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.4 | 9 | none | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.5 | 9 | none | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.6 | 9 | 13 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.7 | 9 | 13 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.8 | 9 | 13 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.9 | 9 | 13 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.10 | 9 | 13 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.11 | 9 | 13 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.12 | 9 | 13 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.13 | 9 | 13 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.14 | 9 | 13 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.15 | 9 | 14 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.16 | 9 | 14 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.17 | 10 | 14 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.18 | 10 | 15 | 1 | none | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.19 | 11 | 16 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.20 | 13 | 18 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.21 | 13 | 18 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.22 | 13 | 18 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.23 | 16 | 21 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.24 | 16 | 21 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.25 | 16 | 21 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.26 | 17 | 22 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.4.27 | 17 | 22 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.5.0 | 17 | 22 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.6.0 | 17 | 22 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.6.1 | 17 | 22 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.6.2 | 17 | 22 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.6.3 | 17 | 22 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.6.4 | 17 | 22 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.6.5 | 17 | 22 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.6.6 | 17 | 22 | 1 | 1 | vcon-server.parquet-storage/1 | none | 1 | 1 |
| 0.7.0 | 18 | 23 | 1 | 1 | vcon-server.parquet-storage/1 | 1 | 1 | 1 |
| 0.7.1 | 18 | 23 | 1 | 1 | vcon-server.parquet-storage/1 | 1 | 1 | 1 |
| 0.7.2 | 18 | 23 | 1 | 1 | vcon-server.parquet-storage/1 | 1 | 1 | 1 |
| 0.7.3 | 18 | 23 | 1 | 1 | vcon-server.parquet-storage/1 | 1 | 1 | 1 |
| 0.7.4 | 18 | 23 | 1 | 1 | vcon-server.parquet-storage/1 | 1 | 1 | 1 |
| 0.7.5 | 18 | 23 | 1 | 1 | vcon-server.parquet-storage/1 | 1 | 1 | 1 |
| 0.7.6 | 18 | 23 | 1 | 1 | vcon-server.parquet-storage/1 | 1 | 1 | 1 |

`none` under `key-wrap` or `sealed-backup`: the release has no such format. Releases 0.4.19 to
0.6.1 read it and write none; 0.6.2 is the first that writes it. `none` under
`postgres`: the release binary has no PostgreSQL catalog. The `postgres`
feature, a preview, is in the release binaries from 0.4.6 on. A build from
source with that feature made schema version 1 at 0.4.2 and 0.4.3, and 6 at
0.4.4 and 0.4.5.

## The data of each release

The repository keeps a data directory written by each release's own binary,
under
[crates/vcon-server/tests/data/formats](https://github.com/NormB/vcon-server/tree/main/crates/vcon-server/tests/data/formats),
one directory per release. Each holds:

- `data/`: the data directory as the release left it;
- `master.key`: its master key, the SHA-256 of a fixed text and the release
  number. The key protects test data only;
- `manifest.json`: every version kept, with the SHA-256 of its body; every
  uuid purged; and what made the directory (the release archive's sha256,
  the binary's sha256, the container image).

The workload is the same for each release: two tenants, one with the
default retention period and one with `0d`, ten vCons each; replaced vCons
(hidden versions), deleted vCons (kept under the default period, purged in
the request under `0d`), legal holds on a live, a deleted and a replaced
vCon, a restart whose sweep purges what is due, and the audit records of
every step. From 0.4.4, which added users, it also makes two users with
memberships. The size of each release's data, the bytes of every file
under its directory (written by `scripts/release_list.py` from the
directories themselves):

<!-- release_list.py: data sizes -->

| Release | Bytes |
|---|---|
| 0.4.0 | 246,084 |
| 0.4.1 | 246,084 |
| 0.4.2 | 246,084 |
| 0.4.3 | 246,084 |
| 0.4.4 | 299,479 |
| 0.4.5 | 299,479 |
| 0.4.6 | 299,479 |
| 0.4.7 | 299,479 |
| 0.4.8 | 299,479 |
| 0.4.9 | 299,479 |
| 0.4.10 | 299,480 |
| 0.4.11 | 299,480 |
| 0.4.12 | 299,480 |
| 0.4.13 | 299,480 |
| 0.4.14 | 299,480 |
| 0.4.15 | 299,480 |
| 0.4.16 | 299,480 |
| 0.4.17 | 299,480 |
| 0.4.18 | 299,480 |
| 0.4.19 | 299,480 |
| 0.4.20 | 405,976 |
| 0.4.21 | 405,976 |
| 0.4.22 | 405,976 |
| 0.4.23 | 422,360 |
| 0.4.24 | 422,360 |
| 0.4.25 | 422,360 |
| 0.4.26 | 422,360 |
| 0.4.27 | 422,360 |
| 0.5.0 | 422,359 |
| 0.6.0 | 422,359 |
| 0.6.1 | 422,361 |
| 0.6.2 | 422,361 |
| 0.6.3 | 422,361 |
| 0.6.4 | 422,361 |
| 0.6.5 | 422,361 |
| 0.6.6 | 422,361 |
| 0.7.0 | 422,361 |
| 0.7.1 | 422,361 |
| 0.7.2 | 422,361 |
| 0.7.3 | 422,361 |
| 0.7.4 | 422,361 |
| 0.7.5 | 422,361 |
| 0.7.6 | 422,361 |

<!-- release_list.py: end -->

The test
[formats.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/tests/formats.rs)
runs on every change, against a copy of each release's data. For each
release:

- for a release whose catalog version is older than this build's, `check`
  on the release's data, before anything else, refuses it, names its
  version and `vcon-server migrate`, and changes no file;
- `migrate` brings `server.sqlite` to this build's version; then `check`
  passes and counts each tenant's kept versions, and a second `check`
  changes no file;
- every kept version reads back byte-equal to the body the release stored,
  in the order the release kept them, and each purged uuid stays gone;
- `server.sqlite` set to one version past this build is refused by name,
  and the data is left as it was; the wrong master key changes nothing;
- for every release whose catalog version is older than this build's
  (0.4.0 to 0.4.25), a migration made to fail leaves the release's own
  version whole, and opens once the cause is gone;
- every object starts with the `envelope` version this page states, and
  the `catalog` version this page states is the one the release wrote.

The test also holds this page to the list of formats in the code
([formats.rs](https://github.com/NormB/vcon-server/blob/main/crates/vcon-server/src/formats.rs)).

## The data in PostgreSQL and Parquet storage

Each release from 0.4.6, the first built with the `postgres` feature, also
has a deployment with its catalogs in PostgreSQL and its objects in an S3
bucket with Parquet storage on, under
[crates/vcon-server/tests/data/formats-postgres](https://github.com/NormB/vcon-server/tree/main/crates/vcon-server/tests/data/formats-postgres).
The release's own binary wrote it against RustFS 1.0.4 and PostgreSQL:
16.15 for the releases 0.4.6 to 0.6.0, and 18.6, the image of CI's
`backends-postgres` job, for each later one. Each directory holds:

- `dump.sql`: `pg_dump --inserts` of the database, which loads into
  PostgreSQL 18;
- `bucket/`: every object the bucket held, by its key: the Parquet files
  of the pack run at start, the versions stored after it as objects, the
  storage manifests and the claim;
- `data/`: the lock files; `master.key`, made as above;
- `manifest.json`: every version kept, with the SHA-256 of its body and
  where it is (a Parquet file or an object); every uuid purged; the schema
  version the release wrote; and what made the directory.

The workload is the one above, then a restart with Parquet storage on,
whose pack run packs every object, then two more vCons in each tenant,
stored as objects. The size of each release's deployment, the bytes of
every file under its directory (written by `scripts/release_list.py`):

<!-- release_list.py: postgres data sizes -->

| Release | Bytes |
|---|---|
| 0.4.6 | 159,496 |
| 0.4.7 | 159,500 |
| 0.4.8 | 159,490 |
| 0.4.9 | 159,493 |
| 0.4.10 | 159,657 |
| 0.4.11 | 159,497 |
| 0.4.12 | 159,489 |
| 0.4.13 | 159,494 |
| 0.4.14 | 159,494 |
| 0.4.15 | 160,747 |
| 0.4.16 | 160,906 |
| 0.4.17 | 160,751 |
| 0.4.18 | 163,649 |
| 0.4.19 | 164,626 |
| 0.4.20 | 195,405 |
| 0.4.21 | 195,399 |
| 0.4.22 | 195,401 |
| 0.4.23 | 200,220 |
| 0.4.24 | 200,223 |
| 0.4.25 | 200,223 |
| 0.4.26 | 201,238 |
| 0.4.27 | 201,241 |
| 0.5.0 | 201,242 |
| 0.6.0 | 201,246 |
| 0.6.1 | 201,294 |
| 0.6.2 | 201,301 |
| 0.6.3 | 201,293 |
| 0.6.4 | 201,295 |
| 0.6.5 | 201,300 |
| 0.6.6 | 201,333 |
| 0.7.0 | 201,541 |
| 0.7.1 | 201,533 |
| 0.7.2 | 201,814 |
| 0.7.3 | 201,539 |
| 0.7.4 | 201,527 |
| 0.7.5 | 201,531 |
| 0.7.6 | 201,811 |

<!-- release_list.py: end -->

On every change, the same test checks each release's files without a
database: the dump has no psql meta-command, every object starts with the
`envelope` version, every Parquet file starts and ends with Parquet's
magic bytes, and each
storage manifest states the `parquet-storage` format this page states.
In CI's `backends-postgres` job, on PostgreSQL 18, it loads each
dump into a database of its own and the objects into a bucket of its own,
and:

- `check` passes; every kept version, packed or an object, reads back
  byte-equal, in the order the release kept them, and each purged uuid
  stays gone;
- `migrate` finds the schema current and changes nothing; a schema set to
  one version past this build is refused by name; the wrong master key
  opens nothing;
- the restored deployment stores and reads a new vCon, a missing object is
  named damaged by `check`, and `serve` without the `[storage.parquet]`
  table is refused;
- held versions outlive the start-up sweep under a `0d` period, and the
  pack run at start packs the late objects, each still read back.

## Add the data of a new release

After each release, add its data, so every later build opens it.

Before you start, you need:

- Docker, and the container image the script names (`debian:trixie-slim`,
  pinned by its digest in the script);
- `openssl` and Python 3 on the host;
- the release's archives pinned in `scripts/docs-test-pins.txt`.

Steps:

1. Pin the release's archives in `scripts/docs-test-pins.txt`. That file is
   the one list of releases: `scripts/release_list.py` reads it for the
   fixture script, the test modules of `tests/formats.rs`, the size tables
   above and the ranges of the
   [production checklist](@/docs/production-checklist.md).
2. Write its data. The script downloads the pinned archive for this host's
   architecture through `scripts/fetch-pinned.sh`, which checks its
   sha256, and runs the binary in throw-away containers:

   ```sh
   python3 -I scripts/make-format-fixtures.py --cache ~/.cache/vcon-format-fixtures --release 0.4.9
   ```

3. Write its PostgreSQL deployment. The script starts the servers of
   `scripts/pg-test-server.sh` and a RustFS container, and removes them
   after:

   ```sh
   python3 -I scripts/make-format-fixtures.py --cache ~/.cache/vcon-format-fixtures --postgres --release 0.4.9
   ```

4. Add a row for the release to the table of what each release wrote, and
   write the test modules of `tests/formats.rs`, the size tables and the
   checklist's ranges again:

   ```sh
   python3 -I scripts/release_list.py write
   ```

5. Commit the new directories with the pins, the pages and the test.

Verify: `cargo test -p vcon-server --test formats` passes; with the
servers of `scripts/pg-test-server.sh` and an S3 store named in the
`VCON_TEST_S3_*` variables, so does
`cargo test -p vcon-server --features postgres,backend-tests --test formats postgres::`.
`python3 -I scripts/release_list.py check`, which the commit hook runs,
passes.

When it does not work:

- `release_list: 0.4.9 is pinned, and .../formats/0.4.9 does not exist`:
  the release's archives are pinned and its data is not written yet. Run
  steps 2 and 3.

- `0 pins name /v0.4.9/vcon-server-0.4.9-...`: the release's archives are
  not in `scripts/docs-test-pins.txt` yet. Add them first.
- `serve exited 1`: the release refused the configuration or the data
  directory. The message ends with the server's last log lines.
- A test names the release and a version: the page's row states another
  version than the release wrote. Correct the row; never edit the data.
- `the pack run left N objects`: Parquet storage did not pack every object
  in the time a start is given. The server's log lines say why.
- `--postgres takes only ...`: the release is older than 0.4.6, which has
  no `postgres` feature.
