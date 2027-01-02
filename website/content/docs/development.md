+++
title = "Development"
description = "The code's layout, how it is tested, the gates every commit passes, and how to work on this site."
weight = 81

[extra]
group = "project"
+++

## Layout

```text
assets/brand/       the logo and its fonts, for the README and the site
clients/            one example client per language (see Client examples)
conformance/        the conformance vectors for the vCon core draft, and the
                    server's list of the ones it does not refuse yet
console-tests/      the console's browser tests (Playwright)
contract/           the command line, configuration, MCP tools, environment
                    variables, formats and audit records, as files a
                    release is compared by (see Stability)
crates/
├── vcon-capi/      libvcon, the C library: the border with C over vcon; not published
│                   on crates.io
├── vcon-client/    the client program and library, for a server on another machine; it
│                   holds nothing of the server and depends on vcon alone
├── vcon-scale/     the scale harness, a client of a running server; not published
├── vcon/           the vCon library: it reads and checks a vCon (form, gzip, uuid,
│                   critical) and writes one, with no I/O; the IETF examples are
│                   its fixtures
└── vcon-server/
    ├── console/           the console's page, script and styles, built into the binary
    └── src/
        ├── main.rs        the command line, a thin front end
        ├── command_line.rs  how a command line that does not parse is answered
        ├── cli_files.rs   which file a command reads, --config or --client, and the refusals
        ├── lib.rs         the program itself, which main.rs runs and the tests drive
        ├── commands.rs    the commands other than serve
        ├── api.rs         HTTP routes, the request pipeline, problem documents
        ├── console.rs     serves the console's files with their headers
        ├── mcp.rs         the MCP server at /mcp; mcp/stdio.rs, the stdio command
        ├── metrics.rs     the metrics GET /metrics serves, in Prometheus's text format
        ├── inventory.rs   what GET /admin/inventory answers about this server (since 0.6.2)
        ├── fleet.rs       vcon-server fleet inventory: reads several servers' inventories (since 0.6.2)
        ├── tui.rs         the terminal UI, a client of a running server
        ├── reveal.rs      the reveal marker on a read, for the audit log
        ├── masked.rs      a vCon's masked view: the one masking rule, for the console and the TUI
        ├── consent.rs     a vCon's consent record: what it may be read for, kept by uuid, and the rule that lets a read through
        ├── roles.rs       the roles a membership holds, and the scope each gives
        ├── small_json.rs  the JSON of requests that is no vCon, with a small bound on its values
        ├── json_memory_tests.rs  what JSON takes in memory once it is parsed, measured
        ├── settings.rs    the settings a tenant's administrator sets, and what each may hold
        ├── session.rs     a session's cookie, CSRF token and the origin a request must come from
        ├── signature.rs   whether a signed vCon needs a signature by a trusted key, and the signer the audit log names
        ├── access.rs      tokens, scopes, authentication
        ├── limits.rs      the request rate of each key and tenant, and each tenant's storage quota
        ├── stderr.rs      the one writer of standard error: a bounded queue and its own thread
        ├── runtime.rs     the async runtimes of the long-lived commands, with bounded threads
        ├── holds.rs       how long a local catalog's connection is held, by job and class, for the log
        ├── lock_rank.rs   the order the registry, catalog, queue, sync and pool locks are taken in, checked in debug builds
        ├── store.rs       one tenant's vCons: versions, deletes, purges, legal reads
        ├── backend.rs     where the data is kept: local files, an S3 bucket, PostgreSQL
        ├── export.rs      export parquet: a tenant's versions as Parquet files
        ├── tenants.rs     the registry: tenants, their keys, API keys, users, memberships, the admin log
        ├── envelope.rs    keys in locked memory; seal, wrap, HKDF
        ├── erasure.rs     the byte-exact rewrite that erases one party's data from a vCon body
        ├── fetch.rs       url_fetch: fetching the files a vCon refers to, from listed public hosts
        ├── decryption.rs  each tenant's private key that opens its encrypted vCons, [decryption]
        ├── key_wrap.rs    the backend that holds the root key and wraps tenant keys
        ├── catalog.rs     SQLCipher catalogs
        ├── formats.rs     every on-disk format and its version
        ├── seal.rs        sealed backups: the stream, its records, the keys, the journal
        ├── audit.rs       the audit log
        ├── retention.rs   calendar retention periods
        ├── search.rs      what a text search matches, its bounds and its gate
        ├── person.rs      whether a party is the person asked for
        ├── config.rs      the configuration file
        ├── secret_file.rs  the one rule for every secret file the configuration names
        ├── crypto.rs      the one place that calls a cryptographic library
        ├── toml_file.rs   reading the TOML files of an operator, and what a refusal of one says
        ├── tls.rs         the one TLS crypto provider, X25519MLKEM768 first
        ├── datadir.rs     who may use the data directory at once
        ├── serve.rs       the server and its purge sweep
        ├── ready.rs       tells systemd that the server serves
        ├── fs.rs, clock.rs  the filesystem and the clock, behind interfaces for tests
        ├── ids.rs         tenant, version and key ids
        ├── plain_http.rs  the one rule for allow_http: this machine only, with a warning at each start
        ├── perf_inputs.rs  the perf gate's measurement build: one fixed time, fixed id sequences
        ├── recording_law.rs  the notice on recording law that a start logs, and the key that ends it
        └── query.rs       query strings, read by one rule for every route
formal/lean/        a Lean 4 model of the vCon core draft's rules, with proofs, and the
                    vectors that compare the reader and the migration with it
fuzz/               cargo fuzz targets for everything the server reads from outside
scripts/            the checks the hooks and CI run, and their tests
site-tests/         this site's browser tests (Playwright)
website/            this site: its pages, templates and styles (Zola)
```

`crates/vcon-server/openapi.json` describes the HTTP API. It is written by
hand, and it is the one copy: every build of the site copies it into
`website/static/` (`scripts/stage_site.py`), and `scripts/check-site.sh`
checks that the built site publishes the same bytes. The unit tests
fail when a route, a status a test produces or a problem type is missing
from it.

The binary does almost nothing itself: everything it runs is in the library,
so tests drive the same code the binary does.

## Build and test

```sh
cargo build
scripts/nextest.sh install
scripts/nextest.sh run --workspace
cargo test --workspace --doc
```

The tests run under [cargo-nextest](https://nexte.st/), which runs each test
in a process of its own and ends a test still running at the deadline in
`.config/nextest.toml`: a test that runs for more than 60 seconds is
reported as `SLOW` by name, and after 3 minutes it is ended and fails as
`TIMEOUT`. `cargo test` has no such deadline, so one hung test would hang the
run. `scripts/nextest.sh` pins nextest's version; `scripts/nextest.sh install`
downloads that release for x86_64 or aarch64 Linux through
`scripts/fetch-pinned.sh` (see [pinned tool downloads](#pinned-tool-downloads)),
which checks it against its pinned SHA-256, and puts it in cargo's `bin`
directory, and `scripts/nextest.sh run` refuses to run another version. nextest does not run doc tests, so
`cargo test --doc` runs those. Arguments after `run` are nextest's, which
takes cargo's package and target options and a test-name filter, as
`cargo test` does.

The tests that run the real binary (`crates/vcon-server/tests/`) start a
server on a free port, with a temporary data directory and certificate, and
check what a client and an operator see: stores and reads, memory locked,
no core dumps, a second server refused, SIGTERM.

The console's browser tests, in `console-tests/`, drive headless Chromium
with [Playwright](https://playwright.dev/) against the real server.
`scripts/test-console.sh` builds the binary, starts it with a temporary data
directory, certificate and operator key, runs the tests and removes
everything it made. Install the pinned Playwright and its browser once:

```sh
npm ci --prefix console-tests
(cd console-tests && npx playwright install --only-shell chromium)
scripts/test-console.sh
```

Each test makes its own tenant and keys through the admin API, and fails on
any content-security violation in the page.

The store's conformance suite runs on every backend. With the
`backend-tests` feature it runs against a real S3-compatible service as
well, with the S3 backend's own tests and `serve` keeping its objects in a
bucket; CI's "storage backends (RustFS)" job runs them against RustFS, and
"storage backends (MinIO)" against MinIO, whose binary it checks against a
pinned SHA-256 (MinIO publishes no container image any more). The tests
fail, never skip, when the service is not there. Start a RustFS that
listens on the loopback address only, and give the tests its address and
keys:

```sh
docker run -d --rm --name vcon-rustfs -p 127.0.0.1:9000:9000 \
  -e RUSTFS_ACCESS_KEY=vcontest -e RUSTFS_SECRET_KEY=vcon-local-only-secret \
  ghcr.io/rustfs/rustfs@sha256:ed9210d6411d77ffceb70d94b964a3cb7d225983368bc25bebe01e995293dcc2
export VCON_TEST_S3_ENDPOINT=http://127.0.0.1:9000
export VCON_TEST_S3_ACCESS_KEY=vcontest VCON_TEST_S3_SECRET_KEY=vcon-local-only-secret
scripts/nextest.sh run -p vcon-server --features backend-tests --lib backend::
scripts/nextest.sh run -p vcon-server --features backend-tests --test serve s3::
docker stop vcon-rustfs
```

Each test makes a bucket of its own, so a run leaves buckets behind;
`docker stop` removes the container and them.

The PostgreSQL catalog's connector and pool (the `postgres` cargo feature, a
preview with
[limits](@/docs/postgres-catalog.md#the-limits-of-the-preview)) are tested
against real PostgreSQL servers as well. With both
`postgres` and `backend-tests`, the tests in `backend::postgres::` connect
to the servers `scripts/pg-test-server.sh` starts in containers: a primary
with TLS and one test role for each way of logging in, a hot standby of it,
and a server with ssl off. CI's "catalog backends (PostgreSQL N)" jobs run
them on PostgreSQL 18, the one release supported, its image pinned by
digest, with RustFS
beside them for `serve`'s test, since a PostgreSQL catalog needs its objects
in a bucket. As with S3, the tests fail, never skip, when the servers are
not there. With the RustFS above still running:

```sh
image=postgres@sha256:898c60cb390d1085bc97bdd6a1ae968757421df394b071848b52b1c09c89d6a5 # 18.6-alpine
scripts/pg-test-server.sh start "$image" "$PWD/target/pg-test"
set -a; . target/pg-test/env; set +a
scripts/nextest.sh run -p vcon-server --features postgres,backend-tests --lib backend::postgres::
scripts/nextest.sh run -p vcon-server --features postgres,backend-tests --test serve postgres::
scripts/pg-test-server.sh stop "$PWD/target/pg-test"
```

`stop` removes the containers and the network `start` made, by the ids
`start` recorded, and the directory.

Each container and the network carry the labels `vcon-pg-test=<dir>` and
`vcon-pg-test.started=<seconds since the epoch>`. When a `stop` never ran
(a run was killed, or its directory was deleted with a worktree), `sweep`
removes every labeled container and network whose directory is gone, and
names each one:

```sh
scripts/pg-test-server.sh sweep
scripts/pg-test-server.sh sweep --older-than 86400
```

With `--older-than`, it also removes those that started more than that many
seconds ago, even if their directory is still there. To check that nothing
is left, run `docker ps -a --filter label=vcon-pg-test`: the output must
have no lines after the header. `sweep` never touches a container without
the label, such as one a `start` made before the labels were added; find
those with `docker ps -a --filter network=<the name in <dir>/network>` and
remove them with `docker rm -f <id>`.

## Linking

Test and development builds on aarch64 Linux link with the Rust
toolchain's own lld: `.cargo/config.toml` names `scripts/cc-lld.sh` as the
linker for `aarch64-unknown-linux-gnu`, and it runs `cc -fuse-ld=lld` with
the toolchain's `lib/rustlib/<target>/bin/gcc-ld` directory. Measured on
2026-11-02 on an aarch64 host, the 118 MB `serve` test binary linked in
2.1 to 2.6 seconds with lld and in 3.6 to 4.4 with GNU ld. A toolchain without that directory (a Linux distribution's own rustc,
for example) links with plain `cc` and GNU ld, so nothing needs installing.
On x86_64 Linux rustc links with its own lld already, and the config names
no linker there. Release builds (`scripts/reproducible-build.sh`) set
plain `cc` for aarch64, so the binaries released are linked as before.

## How the code is tested

- **Test first.** Each behavior's test is written before the code and seen to
  fail for the right reason.
- **Faults injected.** After a change passes, its code is broken on purpose,
  one fault at a time (a condition inverted, a step skipped, a limit moved),
  and the tests must fail for each. A fault that survives means a missing
  test, which is then written.
- **Crashes simulated.** `fs.rs` has a test filesystem that can cut power at
  any step: what was not synced is lost, and the store must reopen whole.
- **Races forced.** Test hooks pause a request between its steps so another
  can run in the gap: two writers on one uuid, a purge during a restore, a
  removal during a request.
- **Time controlled.** Retention and the sweep run on a clock the tests set.
- **Fuzzed.** Every parser of outside input has a fuzz target; see below.
- **Proved, within bounds.** The scope check, the reader's form and
  `critical` decisions and the sealed blob's offsets have proofs that
  cover every input within a stated bound; see [proofs](#proofs).
- **The command line held to a snapshot.** contract/cli.json holds every
  command, flag and argument of the binary and the exit codes, read from
  `--help` and the [command line page](@/docs/command-line.md#output-and-exit-codes)
  by tests/cli_contract.rs, which fails when the file differs. After a
  change to the command line, write the file again with one command, and
  commit it with the change; [Stability](@/docs/stability.md#check-the-command-line-between-two-releases)
  says which of its changes break a script:

  ```sh
  VCON_SERVER_WRITE_CONTRACT=1 cargo test -p vcon-server --test cli_contract
  ```

- **The configuration file held to a snapshot.** contract/config.json holds
  every key of the configuration file, its type, whether a file must set it
  and its default, read from the full and least example files in
  config.rs's tests by the lib test `config::tests::contract`, which fails
  when the file differs. After a change to a key, write the file again with
  one command, and commit it with the change;
  [Stability](@/docs/stability.md#check-a-configuration-file-against-a-new-release)
  says which of its changes break a file:

  ```sh
  VCON_SERVER_WRITE_CONTRACT=1 cargo test -p vcon-server --lib config::tests::contract
  ```

- **The MCP tools held to a snapshot.** contract/mcp.json holds every MCP
  tool, its argument schema, its hints and the scope a key needs to call
  it, read from the server's tool list by the lib test
  `mcp::tests::contract`, which fails when the file differs. After a change
  to a tool, write the file again with one command, and commit it with the
  change; [Stability](@/docs/stability.md#check-the-mcp-tools-between-two-releases)
  says which of its changes break a client:

  ```sh
  VCON_SERVER_WRITE_CONTRACT=1 cargo test -p vcon-server --lib mcp::tests::contract
  ```

- **The environment variables held to a snapshot.** contract/env.json holds
  each variable on the [stability page's table](@/docs/stability.md#environment-variables),
  who reads it and what it means, written by tests/env_contract.rs. The
  same test walks each crate's module tree, leaves out what only a test
  build compiles, and fails on a `std::env::var` or `std::env::var_os` the
  table does not list, or one whose name is not a literal. After a change,
  write the file again with one command, and commit it with the change;
  [Stability](@/docs/stability.md#check-the-environment-between-two-releases)
  says which of its changes break a deployment:

  ```sh
  VCON_SERVER_WRITE_CONTRACT=1 cargo test -p vcon-server --test env_contract
  ```

- **The on-disk formats held to a snapshot.** contract/formats.json holds
  each format of `formats::FORMATS` with its version, whether the server
  reads it back, and the versions each release wrote, from
  [on-disk formats](@/docs/on-disk-format.md), written by tests/formats.rs.
  After a change to a format, write the file again with one command, and
  commit it with the change;
  [Stability](@/docs/stability.md#check-the-on-disk-formats-between-two-releases)
  says which of its changes break the data of a release:

  ```sh
  VCON_SERVER_WRITE_CONTRACT=1 cargo test -p vcon-server --test formats contract_snapshot
  ```

- **The audit records held to a snapshot.** contract/audit.json holds the
  members of a record, read from one the audit log writes, and every
  action [audit log records](@/docs/audit-log-records.md) lists, written by
  tests/audit_contract.rs. After a change to a record or an action, write
  the file again with one command, and commit it with the change;
  [Stability](@/docs/stability.md#check-the-audit-records-between-two-releases)
  says which of its changes break a log reader:

  ```sh
  VCON_SERVER_WRITE_CONTRACT=1 cargo test -p vcon-server --test audit_contract
  ```

## Unsafe code under Miri and AddressSanitizer

The compiler refuses unsafe code in `vcon`, `vcon-client`, `vcon-scale` and
the Rust client, and in `vcon-server` wherever an `allow` with a reason does
not stand beside it. What there is in `vcon-server` is for a call into C: the
system's, SQLCipher's or OpenSSL's. The other system calls go through the
crate rustix. The
[security page](@/docs/security.md#unsafe-code) lists each file with the
number of its places and why they stay, and `tests/unsafe_census.rs` compares
that table, and a list of its own for tests, with the tree: to add one, change
the number there and say why. Every one in `vcon-capi` is in
`border.rs`, which reads and writes the pointers of a C program, and in the
functions that hand them to it; [libvcon](#libvcon-the-c-library) says how it
is tested.
[`sanitizers.yml`](https://github.com/NormB/vcon-server/blob/main/.github/workflows/sanitizers.yml)
runs that code two ways: every night, by hand, and on a pull
request that changes one of those files, a module Miri runs, the C library
or a `Cargo` file. It is not a required check, since a workflow filtered by
path cannot be one; a red night stops the next release tag ([What runs
when](#what-runs-when)).

[Miri](https://github.com/rust-lang/miri) interprets the Rust and checks
every pointer, borrow and read of memory. It runs no C, and it knows only
some of the system's calls. It runs the tests of the three modules whose
calls it can run. The last two have had no unsafe code of their own since
0.7.2; Miri runs rustix's under them:

| Module | Calls | Under Miri |
| --- | --- | --- |
| `envelope/locked.rs` | The page a key lives in: `mmap`, `mlock`, `madvise`, `munmap`, and the reads and writes of the page. | Every test but the one of a real page: Miri does not support `madvise` with `MADV_DONTDUMP`, so the others run the same code on pages placed on the heap. |
| `datadir.rs` | `flock` on the data directory's lock file, and since 0.6.1 `kill` (SIGTERM) in `vcon-server stop`. | Every test but the one that stops a real server (Miri cannot start another program, here `python3`), so `kill` is not run under Miri. |
| `secret_file.rs` | `geteuid`, for the owner a secret file must have. | The tests of the rule and of each refusal; one, on a directory, reaches the call. Miri does not ask the system for the user: its `geteuid` is always 1000, while a file's owner is the real one, so the ten tests that read a file the process must own are ignored. So are the one that makes a FIFO (Miri cannot start another program, here `mkfifo`) and the one of a missing file's text (under Miri the text of an OS error holds its number twice). |

The last two read real files, so Miri's isolation from the system is off
for them (`-Zmiri-disable-isolation`) and only for them.

Miri does not run the rest. Each but `mlockall` and the calls of OpenSSL was
tried on the pinned nightly, on 2026-12-14, with a test of the one call:

| Unsafe code | In | Why Miri does not run it |
| --- | --- | --- |
| `mallopt` | `runtime.rs` | Miri does not know the call. |
| `faccessat` | `catalog.rs` | Miri does not know the call. |
| `mlockall` | `envelope.rs` | It takes flags and no pointer, so there is nothing for Miri to check. It goes through the C library, not rustix: AddressSanitizer replaces that call, and a raw one would lock its shadow memory. `tests/unsafe_census.rs` refuses rustix's. |
| `sqlite3_config`, `sqlite3_initialize`, `sqlite3_key_v2`, `sqlite3_next_stmt`, `sqlite3_sql`, `sqlite3_stmt_status` | `catalog.rs` | SQLCipher is C. |
| `gethostname` | `runtime.rs` | Miri runs the call, but it is built only with the `postgres` or `fleet` feature, which the job does not build. Its callers first draw random bytes from AWS-LC, which is C, or open SQLCipher catalogs. |
| `OPENSSL_init_crypto`, `OpenSSL_version` | `crypto.rs` | OpenSSL is C. |
| ML-KEM and the nonce of AES-GCM | `crypto/openssl.rs` | OpenSSL is C, and the job does not build the `openssl` feature. |

AddressSanitizer covers what Miri cannot: the crate's tests, the
library's and the binary's, run against a standard library built with the
sanitizer. It checks the Rust side of every call above and what the C
libraries copy and compare through the sanitizer's own `memcpy`, `strlen`
and the like. SQLCipher, OpenSSL and AWS-LC themselves are not built with
it. The workflow lists the tests left out, each with its reason.

To run Miri as CI does, with the nightly `fuzz/rust-toolchain.toml` names:

```sh
nightly="$(sed -n 's/^channel = "\(nightly-[0-9-]*\)"$/\1/p' fuzz/rust-toolchain.toml)"
rustup toolchain install "$nightly" --profile minimal --component miri,rust-src
cargo "+$nightly" miri test -p vcon-server --lib -- 'envelope::locked::'
MIRIFLAGS=-Zmiri-disable-isolation \
  cargo "+$nightly" miri test -p vcon-server --lib -- 'datadir::' 'secret_file::'
```

## libvcon, the C library

[`libvcon`](@/docs/libvcon.md) is the crate `crates/vcon-capi`.
`scripts/libvcon.sh` builds it with [cargo-c](https://github.com/lu-zero/cargo-c)
and tests it. The job `libvcon, the C library` of `ci.yml` runs it on every
pull request, and `sanitizers.yml` runs Miri and AddressSanitizer on it, on
a pull request that changes the crate and every night.

**Purpose:** a C program can load the library, call it in any way, fork, and
go on.

**Prerequisites:** a C compiler and pkg-config; for `test`, valgrind and
strace; for `abi`, abidiff (Debian's `abigail-tools`); for `asan`, clang.

**Steps:**

```sh
scripts/libvcon.sh tools             # the pinned cargo-c and cbindgen
scripts/libvcon.sh header --write    # after a change of src/lib.rs
scripts/libvcon.sh install build
scripts/libvcon.sh test build
scripts/libvcon.sh panic
scripts/libvcon.sh abi
scripts/libvcon.sh version           # needs the release tags, and builds nothing
scripts/libvcon.sh asan
```

| What is held | By |
|---|---|
| The committed `vcon.h` is the interface of `src/lib.rs` | `header` |
| Every function and result, NULL and wrong sizes, from C and from C++, and the example of the page | `test` |
| The verdict on every fixture and conformance vector is the reader's, and `vcon_check` takes what `vcon_build` writes | `crates/vcon-capi/tests/verdicts.rs`, and the fuzz target `capi_check` |
| 64 processes build 10,000 vCons each with no uuid twice | `test` |
| No error and no leak | `test` (valgrind), `asan`, and Miri on the unit tests |
| A panic is the result `VCON_INTERNAL` | `panic`, a build with a planted one |
| No file, socket, thread or sleep; only libc and libgcc_s; only `vcon_*` exported | `test` |
| The ABI of the newest release that has the library | `abi` |
| A new version when the code changed since that release | `version` |

**Verify:** each command ends with status 0.

**Troubleshoot:** when `abi` says that the ABI changed under one soname, the
change breaks programs that are already compiled. Make the change at the end of
a structure that has a `size`, with a member that changes its size, or raise the
version in
`crates/vcon-capi/Cargo.toml`: in 0.y.z, y gives the soname.

The version of `libvcon` is its own. `release.yml` puts its archives and Debian
packages in the server's release, built twice and compared as the server is.

Raise that version once in each release that changes the library: z in 0.y.z
when the ABI is kept. The library is built from `crates/vcon` too, so a change
there counts. `version` compares both crates with the tag of the newest release
in the history of the commit and names the files that changed; their test files
do not count. It does not see a dependency that changed in `Cargo.lock` alone:
raise the version for that when the library needs the update.

`version` and `abi` fail without the release tags. A fork may have none, and its
own CI runs then fail. With this repository as the remote `upstream`, run
`git fetch upstream --tags`, then `git push origin --tags`. A pull request to
this repository does not need them in the fork.

Change the number in
`crates/vcon-capi/Cargo.toml`, both `Cargo.lock` files, the README of the crate
and [libvcon for C](@/docs/libvcon.md).

## Fuzzing

Each target in `fuzz/fuzz_targets/` feeds random input, grown from its seeds,
to one thing the server reads from outside:

| Target | What it reads |
| --- | --- |
| `inspect` | any body as a vCon, with no media type; the same body gzipped must give the same answer |
| `inspect_gzip` | any body sent as `application/vcon+gzip`: the inflater and its limit |
| `inspect_signed` | any bytes as a JWS payload: base64url, a gzipped payload, nested signatures up to the layer limit, each layer's signature members and headers, header uuids; it must give what the payload gives on its own |
| `inspect_encrypted` | any JSON as a JWE's `unprotected` member, beside a protected header that names `alg` and `enc` |
| `capi_check` | any body through `libvcon`'s `vcon_check`, under each option; it must give the reader's verdict, rule and place |
| `parse_uuid` | any text as a uuid in a path |
| `token` | any text as an API token |
| `ids` | any text as a key, tenant or version id |
| `retention` | any text as a retention period, added to any time |
| `config` | any text as the configuration file |
| `query` | any text as a query string, as `GET /vcons` reads it (names, percent decoding, limit, cursor, time bounds) and as the audit routes read it |
| `sealed` | any bytes as a sealed vCon or a wrapped key read from disk; none may open |
| `sealed_backup` | since 0.7.0: any bytes as a sealed backup, as the records inside one, as its statement and manifest, and as a receipt and the key files; a path the records name never leaves the directory |
| `fleet_inventory` | since 0.6.2: any bytes as a server's answer to `GET /admin/inventory`, as `vcon-server fleet inventory` reads it; no text it keeps holds a control character or passes 256 bytes |
| `http_request` | any request to the API, served in-process: token, path, media type, `Content-Length`, `If-Match`, the body and inflation limits, every handler; no answer is 500 or more, and a body over a limit is answered 413 |

A target fails on a panic, on a failed check of what it reads, and on a
sanitizer error. Fuzzing needs the nightly toolchain named in
`fuzz/rust-toolchain.toml` and [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz)
0.13.2:

```sh
cargo install cargo-fuzz --version 0.13.2 --locked
scripts/fuzz.sh list                  # the targets
scripts/fuzz.sh run inspect 60        # run one target for 60 seconds
scripts/fuzz.sh smoke 60              # build once, run every target for 60 seconds
scripts/fuzz.sh plant inspect         # plant a panic, expect the target to find it
```

`scripts/fuzz.sh run` reads the seeds in `fuzz/seeds/<target>/` and, for
`inspect` and `inspect_gzip`, the IETF examples. What libFuzzer adds goes to
`fuzz/corpus/<target>/`, and a crash input to `fuzz/artifacts/<target>/`;
git ignores both. A crash is a defect: fix it with a regression test written
first, in the crate the crash is in.

The seeds hold no personal data: every email address and URL in them is
at `example.com`, a name reserved for examples. The vCons they were made
from (added on 2026-10-25) are synthetic, with every name, address, number
and URL replaced by a reserved value.

`scripts/fuzz.sh plant` checks the targets themselves. For each line of
`fuzz/plants.txt` it puts `panic!("planted fault");` before one line of the
code a target reads, runs that target (300 seconds at most, set by
`PLANT_SECONDS`), and expects the crash. It then puts the file back and
compares it with its copy, byte for byte. A target that misses its plant
fails the check.

## Proofs

Three decisions have bounded proofs, checked by the
[Kani](https://model-checking.github.io/kani/) model checker, version
0.68.0. A test tries the inputs someone thought of. A proof covers every
input within its bound, and on every path within that bound Kani also
checks that nothing panics, no arithmetic overflows and no index is out of
bounds. A proof says nothing about inputs beyond its bound, or about code
it does not run; each part below says what that leaves out.

A proof is a function marked `#[kani::proof]` in a module compiled only
under `cfg(kani)`, which only `cargo kani` sets. No other build, clippy run
or coverage run compiles one.

```sh
scripts/kani.sh install   # Kani 0.68.0, its bundle checked by sha256
scripts/kani.sh list      # the proofs, as "<package> <proof>"
scripts/kani.sh prove     # run every proof
scripts/kani.sh plant     # plant each fault, expect its proofs to fail
```

`scripts/kani.sh prove` fails unless Kani verified as many proofs as the
source holds, so a proof that a filter or a `cfg` left out is noticed.

### The scope check

`crates/vcon-server/src/access/proofs.rs` proves `access::require` and
`access::tenant_for`, the two functions every route asks whether a key may
do what the request wants, and the set of scopes they read (`Scopes::of`,
`contains`, `is_empty`, `with`, `within`).

| Proof | What holds | For |
| --- | --- | --- |
| `a_key_never_passes_for_a_scope_it_lacks` | A scope the key's list does not name is refused with `Forbidden` naming that scope, and `tenant_for` gives no tenant. | Every list of 0 to 9 scopes, every scope asked for, a key of any tenant or of the operator. |
| `no_scope_grants_another` | A key that holds exactly one scope passes for no other. | Every pair of the 9 scopes, either kind of key. |
| `the_check_passes_only_for_a_held_scope_of_the_keys_kind` | The check passes exactly when the set holds the scope and the scope is of the key's kind: `admin`, `metrics` and `inventory` for the operator's key, the other six for a tenant's. A refusal names the scope asked for. | All 65536 values of a set's two bytes, all 9 scopes, any tenant or none. |
| `the_tenant_of_a_request_is_the_keys_own` | `tenant_for` gives a tenant only when the check passes, and then the key's own; an operator's key gets none. | As above. |
| `a_set_holds_exactly_the_scopes_it_was_made_from` | A set holds a scope exactly when the list it was made from names it, is empty exactly when the list is, and holds no bit that is not a scope's. | Every list of 0 to 10 scopes, every scope. |
| `union_and_subset_add_no_scope` | A union holds a scope only if one side does; a set within another holds no scope the other lacks, and one not within it holds some scope beyond it. | Every pair of the 65536 sets, every scope; for the last rule, a first set of the 512 that hold no bit past the ninth scope's, the only ones the code makes. |

These have no bound beyond the types: a set is two bytes and there are 9
scopes, so every value is covered. A list is at most 10 long, one more than
there are scopes; the unwind bound of 11 is for that list. The other four
read no list and loop over no input; their bound of 18 is past the 16
bytes of an id, so a loop added to the code later fails the proof.

Not covered: authentication, which reads the key table and compares a
SHA-256 in AWS-LC, C code Kani does not read, so a revoked or expired key
is the tests' to refuse; which scopes a new key may hold, decided inside a
catalog transaction in `tenants/keys.rs`; which scope each route asks
for; a role's scopes (`roles.rs`); and sessions.

### The reader's two decisions

`crates/vcon/src/proofs.rs` proves two decisions `vcon::read::inspect`
makes on a body once it is parsed.

| Proof | What holds | For |
| --- | --- | --- |
| `every_combination_of_markers_is_one_form_or_refused` | A body is told to be exactly one form or is refused. The signed pair whole (`payload`, `signatures`), the encrypted pair whole (`ciphertext`, `recipients`) and any of `parties`, `dialog`, `analysis`, `attachments`, `sessions` or `events` each mark a form. Exactly one marked: that form. More than one: refused as ambiguous, never read as any. None: no form. The decision asks for no other member's name, so `uuid` marks nothing. | All 1,024 combinations of the ten members, present or absent. |
| `an_unsupported_critical_extension_is_always_refused` | The check of the extension names a vCon requires passes only when every name is supported; otherwise it refuses with `UnsupportedCritical`, naming each unsupported name and no other. | Every list of 0 to 3 required names, each any of three names, with every set of supported names among the three. |

Each proof starts after the read of the JSON, because Kani did not finish
on a `serde_json` value. `form_of` looks each member up in the object, and
the proof runs `form_by`, which is `form_of` with that lookup handed in:
an object of nine members, a search of the standard library's B-tree, had
no answer in ten minutes. `check_critical` reads `critical` and
`must_support` into one list of names, and the proof runs
`refuse_unsupported`, the rest of it: reading one name out of an array of
strings did not end in four minutes.

Not covered: that `critical` and `must_support` are both read, that a
value which is not an array of strings is refused as `BadCritical`, and
the lookups themselves; the unit tests of `critical.rs` and `form.rs` and
the [conformance vectors](@/docs/conformance.md) check those. Names longer
than one byte or lists longer than three. The bytes of a body, gzip and
the JSON parser, which the [fuzz targets](#fuzzing) read. An encrypted
vCon's `critical`, which cannot be read and is not checked.

### The sealed blob's layout

Every stored body and every wrapped key is a blob of one layout: the
format byte, a 12-byte nonce, the ciphertext and a 16-byte tag.
`envelope::open_into` splits a blob read from disk or from a bucket and
copies its ciphertext to where it is decrypted: for a wrapped key, the
locked page the key will live in. Since 0.7.4 a body that the server reads is
decrypted where it is (`open_in_place`). That works on the heap and has no
proof; a test holds it to what `open` answers. `crates/vcon-server/src/envelope/proofs.rs`
proves its lengths and offsets.

| Proof | What holds | For |
| --- | --- | --- |
| `opening_stays_inside_the_blob_and_the_output` | No arithmetic overflows, no index is out of bounds and nothing panics. A blob shorter than 13 bytes, or one whose ciphertext and tag are longer than the output, is refused before the cipher sees it and before a byte of the output changes. Otherwise the cipher gets the blob's own format byte and nonce and exactly the bytes after them, copied to the start of the output; no byte after them is written; and a plaintext's length is the blob's less 29, inside the output. | Every blob of 0 to 64 bytes and every output buffer of 0 to 64 bytes, with any bytes, any key and any context. |
| `the_buffer_open_makes_always_fits` | The buffer `open` allocates, the blob's length less 13 or nothing for a shorter blob, is never too short: every blob of 13 bytes or more reaches the cipher, and one under 29 bytes is refused. | Every blob of 0 to 64 bytes. |

The bound is 64 bytes for the blob and for the output. The layout has
three lengths that matter, 1, 13 and 29, and the longest value `unwrap`
accepts, a wrapped key, is 61 bytes; 64 is past all four. A blob of 65
bytes or more is not covered.

The cipher is not in the proofs. AES-256-GCM is AWS-LC's, C code Kani does
not read, so each proof puts a model in its place. The model records the
nonce, the format byte and the length it was handed, leaves the buffer as
it was, and answers by length as the cipher does: a buffer shorter than a
tag never opens, and one that opens gives the bytes before its tag.
Whether it opens is left free, so both answers are explored. Nothing here
says that the cipher decrypts or authenticates; the tests hold it to the
published vectors.

Not covered: `open` and `unwrap` themselves, which take a key in a locked
page that only `mmap` and `mlock` make (the page's own code runs under
Miri, in
[`sanitizers.yml`](https://github.com/NormB/vcon-server/blob/main/.github/workflows/sanitizers.yml));
the second proof states `open`'s buffer size again, so a change to it
there must be made in the proof too. Sealing
(`seal_with_nonce`), whose blob is built on the heap: Kani did not end in
six minutes on it for plaintexts of 0 to 64 bytes, and the tests check its
layout for the sizes they try. The column blobs of the catalogs
(`envelope/column.rs`) and the pack files' offsets.

### Proofs that fail on a fault

A proof that passes on broken code proves nothing, so
`scripts/kani.sh plant` checks the proofs themselves, as
`scripts/fuzz.sh plant` checks the fuzz targets. Each line of
`scripts/kani-plants.txt` names one line of the code under proof, a fault
to put in its place, and the proofs that must then fail. The script
plants the fault, runs those proofs, and expects each to fail by a failed
check: a build error or a time limit is not a failure of the proof. It
then puts the file back and compares it with its copy, byte for byte. A
proof with no plant fails the check.

| Fault planted | In | Proofs that fail |
| --- | --- | --- |
| A body with the members of more than one form is read as signed. | `form.rs` | `every_combination_of_markers_is_one_form_or_refused` |
| An unsigned marker beside the signed pair is read as unsigned. | `form.rs` | `every_combination_of_markers_is_one_form_or_refused` |
| A list of two or more required names is never refused. | `critical.rs` | `an_unsupported_critical_extension_is_always_refused` |
| A set that holds any scope holds every scope. | `access.rs` | `a_key_never_passes_for_a_scope_it_lacks`, `no_scope_grants_another`, `a_set_holds_exactly_the_scopes_it_was_made_from` |
| The check no longer asks whether a scope is of the key's kind. | `access.rs` | `the_check_passes_only_for_a_held_scope_of_the_keys_kind` |
| `tenant_for` ignores what the check answered. | `access.rs` | `the_tenant_of_a_request_is_the_keys_own`, `a_key_never_passes_for_a_scope_it_lacks` |
| A union also holds `write`. | `access.rs` | `union_and_subset_add_no_scope` |
| Opening takes one byte more of the output than the blob holds. | `envelope.rs` | `opening_stays_inside_the_blob_and_the_output`, `the_buffer_open_makes_always_fits` |

`.github/workflows/kani.yml` runs both commands every night, by hand, and
on a pull request that changes the code under proof, the script or
its plants ([What runs when](#what-runs-when)): one job for `prove`, and one
`plant` job for each package. It is not a required check, since a workflow
filtered by path cannot be one. `scripts/test-kani.sh`, which the commit
hook and CI's scan job run, tests the script with a stand-in for Kani and
holds each plant to one line of the source.

To bump Kani, change `version` in `scripts/kani.sh`, the two hashes (see
[pinned tool downloads](#pinned-tool-downloads)) and `toolchain`, which is
the nightly the new bundle's `rust-toolchain-version` file names.

## Mutation testing

A test suite can run every line and still not check what the line
computes. [cargo-mutants](https://mutants.rs/), version 27.1.0, measures
that: it changes the code one place at a time (a function's body for a
fixed value such as `Ok(())` or `true`, a `<` for a `<=`, a `&&` for a
`||`), builds, and runs the tests. A change the tests fail on is caught. A
change they pass on is a missed mutant: a place where the code could be
wrong and no test would say so.

`scripts/mutants-groups.txt` names the code it changes, the modules where
a wrong answer lets a caller read or change what it may not, leaves data
that was to be destroyed, or accepts what was to be refused:

| Group | Code | Mutants | Judged by |
| --- | --- | --- | --- |
| `scope` | `access.rs` (tokens, scopes, the check), `roles.rs`, and of `tenants/`: `keys.rs`, `key_life.rs` and `role_cap.rs` (what a new key may hold, when a key ends) | 222 | the unit tests of `vcon-server` |
| `erasure` | `erasure.rs`, the rewrite that erases one party from a body | 306 | the unit tests of `vcon-server` |
| `keys` | `envelope.rs` and `envelope/` (sealing, wrapping, the locked page, the column blobs), `key_wrap.rs` and `key_wrap/` (the root key's backend), `secret_file.rs` | 237 | the unit tests of `vcon-server` |
| `signature` | `signature.rs`, whether a signed vCon needs a signature by a trusted key; the verifying is in the `vcon` library | 17 | the unit tests of `vcon-server` |
| `vcon` | the `vcon` library: what the server accepts as a vCon (form, `critical`, gzip, JSON, uuid), whether a trusted key signed it, and what it writes | 1785 | every test of `vcon`, with the `aws-lc` feature |

The counts are of 2026-12-18; `scripts/mutants.sh list <group>` prints
today's. The code for OpenSSL and the tests against live services are left
out: no test build of these runs compiles them.

The unit tests of `vcon-server` run under cargo-nextest, each in a process
of its own. Each test program may take 3 GiB of memory (`MUTANTS_MEMORY`, in
bytes), so a mutant that takes memory without end is caught and does not
take the machine with it.

```sh
cargo install --locked cargo-mutants --version 27.1.0
scripts/mutants.sh list scope        # the mutants of one group; builds nothing
scripts/mutants.sh run scope 0/50    # test a fiftieth of them
scripts/mutants.sh summary target/mutants/scope-0-of-50
```

`scripts/mutants.sh install` installs the release's binary, checked by
its sha256, on x86_64 Linux, the only one the release publishes. A run of
a whole group takes hours: each mutant of `vcon-server` is a build of the
crate and a run of its unit tests, which took about two minutes a mutant
on the maintainer's 14-core build host when mutation testing was added
(2026-12-16), and was not re-measured since.

`.github/workflows/mutants.yml` runs every group each Sunday, and by hand
(`gh workflow run mutants.yml`, with `-f group=scope -f shard=0/50` for a
part of one group). It never runs on a pull request or a push. Each group
is split over the jobs its line of `scripts/mutants-groups.txt` asks for,
four jobs at a time. Each job writes its counts and its missed mutants to
its summary. The last job, `Surviving mutants`, writes one table and one
list for the whole run to its summary and keeps them for 90 days as the
artifact `surviving-mutants` (`surviving-mutants.txt`, a mutant a line,
and `surviving-mutants.md`). Each job's own artifact holds the diff of
every mutant for 30 days.

`scripts/mutants-accepted.txt` is the floor: the missed mutants that stay,
without their lines. The last job fails when a run misses a mutant that is
not there (`scripts/mutants_floor.py`), and names each accepted one that
the run did not miss, so that its line can go. No check of a pull request
reads the list. A job that tests mutants fails only when its result would
mislead: the tests fail on the code as it is, cargo-mutants fails, or it
reaches five hours before every mutant was tested, in which case it still
publishes what it found and the group needs more jobs.

To read the list, take a line such as
`crates/vcon-server/src/signature.rs:33:9: replace Policy::checking -> bool with true`,
make that change, and ask which test should have failed. Then one of
three is true. A test is missing: write it, see it fail on the mutant,
and the mutant is caught from then on. The mutant is equivalent, a change
that alters no answer (a bound no input reaches): leave it out by an
`exclude_re` line that says why in `.cargo/mutants.toml`, or, where such a
line would hide others, add it to `scripts/mutants-accepted.txt`. Or
the tests that would catch it are not the ones that judged it, which is
the first limit below.

What the list does not say:

- A missed mutant of `vcon-server` is one its unit tests miss. The
  integration tests under `crates/vcon-server/tests/`, which drive the
  server over HTTP, are not run on a mutant: a build and a run of them for
  each of some 850 mutants would take days. One of them may catch a mutant
  the list calls missed.
- A caught mutant says a test fails, not that the test checks the right
  thing.
- The mutants are cargo-mutants' own: one change at a time, of the kinds
  above. A fault that needs two changes, or a kind it does not make (a
  wrong constant, a missing call), is not tried.
- A mutant that does not build is unviable and says nothing. One that
  makes the tests run more than five times their usual time is counted as
  timed out, and listed apart.
- The request pipeline (`api.rs`), the store, the catalogs and the rest of
  `tenants/` are not mutated. The Kani proofs (`proofs.rs`), and what
  `vcon` has in place of AWS-LC (`crypto/openssl.rs`, `crypto/hashes.rs`),
  are left out: no test build of the run compiles them.

## Code style

The Rust code follows the
[Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html),
the [Rust Style Guide](https://doc.rust-lang.org/nightly/style-guide/) and,
for the published crates' public API, the
[Rust API Guidelines](https://rust-lang.github.io/api-guidelines/).

- **Format** with `scripts/rustfmt.sh`, not `cargo fmt`. `rustfmt.toml`
  sets options only a nightly rustfmt reads, so the script runs the nightly
  it pins, for formatting only; `scripts/rustfmt.sh install` installs it.
  Builds, clippy and tests use the stable toolchain.
- **`scripts/check_style.py`** checks what rustfmt and clippy do not: glob
  imports (allowed: `use super::*` in an inline module, `use Enum::*` in a
  function, `pub use sub::*` in a non-leaf module), a reason above each
  `#[rustfmt::skip]`, and a message on every assertion, tests included,
  saying why it holds. No assertion message, panic text or debug print
  (`println!`, `eprintln!`, `dbg!`) may show a value whose name holds the
  word `token`, `secret`, `cookie`, `bearer`, `password`, `passphrase` or
  `sid`, or the words `session` and `id`: such text reaches the test log
  and CI's log. Say which case failed in place of the value. A credential
  under another name (`key`, `made`, `body`) is not found by the check and
  is not to be shown either. Until every assertion has a message,
  `style/assert-message-baseline.txt` holds how many each file may still
  lack; a new file may lack none, and a file that gets better lowers its
  count with `scripts/check_style.py --write-baseline`, which never raises
  one.
- **Clippy and rustc lints** for the rest are set at deny in
  `[workspace.lints]` in `Cargo.toml`. Every package takes them, and
  `check_style.py` fails if one does not. A module that does not meet one
  yet carries `#[expect(lint, reason = "...")]` on its `mod` line in
  `lib.rs`; the expectation fails once the module is fixed, and is then
  removed. `expect()` is allowed: the Google guide prefers it to `unwrap()`,
  with the reason.

## Gates

Enable the repository's hooks once per clone:

```sh
git config core.hooksPath .githooks
```

- **pre-commit** refuses personal data and AI-tool attribution in staged
  changes (`scripts/scan_forbidden.py`), and checks that git ignores every
  export of the private design documents and every private spec or plan
  file (`*.local.md`), and that none is staged, that git ignores the
  Python bytecode directories the script tests write, and that the project's
  own files stay visible (`scripts/check-ignored-exports.sh`). It checks
  that the staged `CHANGELOG.md` keeps the released sections of HEAD and
  of the merge base with `origin/main`
  (`scripts/check_changelog_released.py index`, see
  [Changelog entries](#changelog-entries)). On a copy of exactly what is staged
  (kept per checkout under `~/.cache/vcon-server-hook`, with only the changed
  files written, `scripts/hook_copy.py`, so cargo builds only what they reach),
  it checks that every action is pinned by commit
  (`scripts/check_action_pins.py`, see
  [adding a GitHub Action](#adding-a-github-action)) and that `deny.toml`
  refuses yanked versions and GPL licenses
  (`scripts/test_deny_config.py`, see [Contributing](#contributing)). It runs the checks of the tree that CI's
  scan job runs: every script a workflow runs is run by a hook or listed
  with the reason it runs only in CI (`scripts/check_hook_steps.py`, see
  [Scripts only CI runs](#scripts-only-ci-runs)), every job names a fixed
  runner image (`scripts/check_runner_images.py`, see
  [Runner images](#runner-images)), every changelog entry has the outline
  form (`scripts/check_changelog.py`, see
  [Changelog entries](#changelog-entries)), every test run has the
  per-test deadline (`scripts/check_test_runner.py`), the "CI success" job
  needs every job of the workflow (`scripts/ci_success.py check`), a CI job
  lints every feature set (`scripts/clippy_features.py check`), Dependabot
  watches every dependency file (`scripts/check_dependabot.py --walk`), the
  bundled OpenSSL is a supported one (`scripts/check_bundled_openssl.py`, see
  [The bundled OpenSSL](#the-bundled-openssl)), no
  Python test module defines a name twice
  (`scripts/check_test_names.py --walk`), and the
  pages state the glibc floor the release is built for
  (`scripts/check_glibc.py --docs .`), and the parts written from the one
  release list, the pinned releases, are current
  (`scripts/release_list.py check`, see
  [On-disk formats](@/docs/on-disk-format.md)). It runs the how-to runner's own
  tests, which read the how-to pages (`scripts/test_docs_test.py`, about
  25 seconds), and
  `scripts/rustfmt.sh --check`, `scripts/check_style.py --walk`, the rules
  of the how-to pages (`scripts/docs_test.py lint`),
  `cargo clippy --workspace --all-targets --locked --quiet -- -D warnings`,
  the same lint for each feature set CI lints
  (`scripts/clippy_features.py run --quiet`, see
  [Feature sets clippy lints](#feature-sets-clippy-lints)),
  a build of the libraries and binaries with no test target
  (`scripts/check_release_build.py`: cargo check of the libraries and
  binaries for the workspace, for the server without default features and
  for each server feature that is off by default; a build with a test
  target turns on the features of `[dev-dependencies]`, so code that needs
  one of them passes every other step and fails the release build),
  the documentation with rustdoc's warnings denied
  (`cargo doc --workspace --no-deps --locked --quiet`), and the fuzz
  package's format and clippy. On aarch64 it links the builds with the
  staged `scripts/cc-lld.sh` (see [Linking](#linking)). It runs no test
  suite: CI's job "fmt, clippy, tests", which "CI success" needs, runs the
  workspace's tests under nextest (each test under the deadline in
  `.config/nextest.toml`), the doc tests and the fuzz package's own tests;
  the job "postgres and fleet feature tests", which "CI extended success"
  needs, runs the server's tests again with the `postgres` feature, which
  is off by default (every target; without `backend-tests` none of them
  needs a database, and `scripts/check_test_runner.py` holds CI to a run
  like it for each feature that is off by default) (see
  [Continuous integration](#continuous-integration)). The hook ran those too
  until the gate audit of 2026-12-02, which
  measured them at 173 seconds (workspace) and 153 seconds (`postgres`) a
  commit, a repeat of those jobs. Before a commit, run the tests of the
  files it touches (`scripts/tests_for_paths.py` lists them). It also checks that every
  path `.bestpractices.json` links to exists
  (`scripts/test_check_repo_links.py`), and what each crate would publish to
  crates.io (`scripts/check_package.py`):
  it packages each published crate, refuses any file in a `.crate` other
  than the sources, the files they include, the README and the two
  licenses, and builds each crate from its `.crate` alone; a missing README or license; a dependency taken by git or by
  path, in the manifest or the lock file; a relative link in the README; and
  anything the scan above refuses.

  It skips two kinds of run. A commit whose staged tree is HEAD's tree (a
  `git commit --allow-empty` record, or a merge that brings no change)
  prints `pre-commit: the staged tree is HEAD's tree (<tree>); nothing to
  check` and ends at once. When every step passes, the hook writes a pass
  stamp, `<git common dir>/vcon-hook-pass/<key>.json`; a later run whose key
  is the same prints `pre-commit: tree <tree> passed every check <n> min ago
  (stamp <path>); skipped` and ends after the scan, the export guards and
  the `CHANGELOG.md` check, which run on every commit. The key
  (`scripts/hook_stamp.py`) is a SHA-256 of the staged tree, the running
  hook file, the stamp script, the versions rustc and cargo report, the
  Python and PyYAML versions, the machine, and the `RUST*`, `CARGO_*`, `VCON_*` and
  `NEXTEST_*` variables other than those that only set where or how fast
  it builds (`CARGO_TARGET_DIR`, `CARGO_BUILD_JOBS` and the test threads). So
  a hand run of `bash .githooks/pre-commit` and the `git commit` of the same
  index check the tree once. A stamp stands for 7 days; the stamps are
  shared by the worktrees of a clone, since the key covers the tree.
  `VCON_HOOK_NO_CACHE=1 git commit ...` checks a stamped tree again.
- **commit-msg** refuses the same in the message, every line of it,
  including lines that start with `#`, which `git commit -m` keeps. It
  also refuses any email address in a trailer, a line that
  `git interpret-trailers --parse` reads as one, a reserved address
  included. In a trailer it lets through only a GitHub noreply address on a
  `Signed-off-by:` line and GitHub's service address that Dependabot signs
  with (see
  [Personal data in commit messages](https://github.com/NormB/vcon-server/blob/main/CONTRIBUTING.md#personal-data-in-commit-messages)).
  It then refuses a message that has no DCO
  sign-off that the required `DCO` check would accept
  (`scripts/check_dco.py`; see
  [Signing off commits](https://github.com/NormB/vcon-server/blob/main/CONTRIBUTING.md#signing-off-commits)).
  It refuses a message that does not name
  `.config/changelog-released.sha256` when the commit moves that pin
  (`scripts/check_changelog_released.py`).
- **pre-push** refuses any outgoing commit that is not signed by an allowed
  signer, whose author and committer are not the pusher's configured
  identity, or whose whole message the same scan refuses
  (`scripts/scan-commit-messages.sh`), so a commit made with `--no-verify`
  is still caught. It refuses an outgoing commit that changes the released
  sections of `CHANGELOG.md` against its parents
  (`scripts/check_changelog_released.py`): a rebase runs no
  commit hook. CI checks every commit of a push or pull request the same
  way. A push to a remote other than `origin`, such as a mirror, skips
  the commits GitHub's `main` already holds (`origin/main` as last
  fetched): they passed GitHub's required checks, and GitHub, not the
  pusher, made and signed their merges. It checks every other commit it
  sends in the same way, and so do the how-to and live PostgreSQL checks
  below. Fetch `origin` first, then
  `git push <mirror> origin/main:refs/heads/main`.

Inside a hook git exports `GIT_DIR` and `GIT_INDEX_FILE`. A test that runs
git in a temporary repository without removing them acts on the repository
the hook belongs to: on 2026-11-27 a new test set `core.bare = true` in its
config and committed onto the branch being committed. So **pre-commit**,
once it is in its copy of the staged files, sources `scripts/hook-decoy.sh`
and does three things:

- it points those variables at a decoy repository and unsets every other
  `GIT_*` variable;
- it runs every test through `isolated`, which refuses the commit with
  `pre-commit: refused: <test> changed a repository through git's GIT_*
  variables` when the decoy changed under that test;
- `scripts/check_hook_steps.py` refuses a test line that does not use
  `isolated`.

`scripts/test-hook-decoy.sh` tests the decoy. A test that needs the
repository itself is given its path explicitly. Each check after a test
took about 48 ms on the maintainer's build host when the decoy was added
(2026-11-27).

`scripts/test-hooks.sh` and `scripts/test-pre-push.sh` test the hooks
themselves, in throwaway repositories made from files of the tree. CI's
"git hooks" job runs them on every pull request, and `CI extended success`
needs it; no hook runs them. CI also runs both again from inside a
scratch hook; that check stays in CI only. Every commit on `main` is
signed and shows as verified on GitHub.

**pre-push** also refuses the push to `main` (the landing) whose how-to
scenarios have not passed on the pushed commit. A push to any other branch
names the scenarios it needs (`docs scenarios: <names>: not required before
a push to refs/heads/<branch>; CI runs them on <commit> ...`) and passes:
a pull request runs the scenarios of `PULL_REQUEST_JOBS`, which
"CI success" needs, and one of `NIGHT_SCENARIOS` when it changes that
scenario's own commands. CI full (`ci-full.yml`) runs every scenario at
night, and so does the pull request of a release X.Y.0 (see [What runs
when](#what-runs-when)). Until the gate audit of 2026-12-02 every
branch push needed them too, a repeat of those jobs that took 1086 seconds
(median) and waited 398 seconds for the build slot. A landing of a head CI
ran green needs no local run (CI's job on the tip counts, below). To run
the scenarios before a push to `main`, from a checkout of the commit:

```sh
python3 -I scripts/docs_test.py push "$(git rev-parse HEAD)" --since origin/main
```

That run stamps the commit (`docs-scenarios-<commit>.pass` in the git
directory, one scenario a line) when each ran as its pages say. The hook
runs nothing (`scripts/docs_test.py check`): `git push` holds its
connection to GitHub open while the hook runs, and GitHub closed it during
a 25-minute run on 2026-11-15. For each pushed branch it takes the
commits the push sends and works out the scenarios they need (the list
below); for the push to `main` it accepts each scenario on one of these:

- a stamp of the branch's newest commit (its tip) that names it;
- a stamp of an earlier commit of the push that names it, when what differs
  between that commit and the tip is nothing the scenario runs (its pages,
  the server it is given, the runner). A push of several commits needs one
  run: stamp the tip once with `--since origin/main`. After a run on one
  commit, a later commit that changes one page needs only that page's
  scenarios, and `push` runs only those;
- a stamp of any other commit in the git directory that names it, by the
  same rule: `git diff` of that commit and the tip changes nothing the
  scenario runs. After a rebase onto a `main` that changed only files no
  scenario reads (for example `.githooks/`, `README.md` or a script other
  than the runner), the stamp of the branch's old tip still holds, so the
  rebased branch needs no new run. A rebase onto a change to a page, to a
  file the server is built from or to the runner needs a new run of the
  scenarios that read it. A stamp of a commit that git no longer has, or a
  stamp file that cannot be read (not UTF-8, empty, cut short, or a line
  that is not `<scenario> [<release note>]`), holds nothing;
- CI's job `how-to <scenario> against a live server` on the tip itself,
  read with `gh api` (its login, or `GH_TOKEN`): a completed, successful job
  of the CI workflow's newest run on that commit that has the job. A run
  for a pull request tests GitHub's merge of the commit into `main`, which
  has the commit's tree only when that `main` is an ancestor of the commit,
  so such a run counts only for a fast-forward push to `main`, the landing
  push. The hook does not accept a failed, canceled, skipped or unfinished
  job, a job of another commit, or an answer `gh` cannot read, and says
  which it was. When it says CI's results cannot be read, `gh auth status`
  shows whether `gh` has a login.

A push needs:

- a scenario when the push changes one of its pages
  (`website/content/docs/<page>`);
- every scenario given the server under test when the push changes a
  file that server is built from: `Cargo.toml`, `Cargo.lock`,
  `rust-toolchain.toml`, `.cargo/`, or a file under `crates/` other than a
  crate's `tests/` directory and other than a file under `src/` that only
  `#[cfg(test)]` module declarations reach (each `mod` line of its module,
  in the parent module file of the pushed commit, has `#[cfg(test)]` or
  `#[cfg(all(test, ...))]` directly above it, or sits in a file that is
  itself test-only). A file with code beside its test module, a module
  declared with `#[path]`, and a file whose declaration cannot be found or
  read still count. A crate's readme (the file its `Cargo.toml` names in
  `readme`) does not count unless a build reads it: an `include!`,
  `include_str!` or `include_bytes!` in the crate sources names it (or names
  a path that is not one plain string), or the crate's build script names
  it. `crates/vcon/README.md` counts, since `crates/vcon/src/lib.rs`
  includes it as the crate's documentation; `crates/vcon-server/README.md`
  does not. The package check (`scripts/check_package.py`) still reads
  every readme;
- every scenario when the push changes the runner: `scripts/docs_test.py`
  or one of the files it reads: its pinned downloads, the script that
  fetches them and the one that pulls its images. A new CI image digest
  changes `scripts/docs_test.py`.

The run builds the server from the checkout with cargo, once for the
default features and once more for each feature set a scenario names, so
it refuses a checkout that is not the commit or has uncommitted changes. It
prints one line per scenario, `docs scenario <name>: ok in <n> s
(<why>)`, `FAILED` with the end of its report, or `passed on <commit> ...
not run again` for one a stamp already holds. When a scenario ran a
page's release variable with the newest pinned release, because the
release the page names is not published yet or its assets are not
pinned yet, the line ends `it ran
VERSION=<release> in place of the release its page names, not yet
published with pins`,
the stamp keeps that after the scenario's name
(`container VERSION=0.4.6`), and the hook repeats it. The hook prints, for each
scenario, the stamp or CI job it accepted, or why no stamp holds it (`no
stamp holds it for <commit>: ...`, naming the stamp and the file that
differs) and why CI's did not count, and
refuses with `pre-push: refused: the how-to scenarios this push needs have
not passed on its commit`, naming the scenarios still missing and the
command above. Both skip, and name, a scenario that may take longer than 15 minutes (the
`cargo-*` and `source-*` install scenarios build from source) and, when
`GH_TOKEN` is not set, a scenario whose steps call `gh attestation
verify`, `gh api` or `gh release` (the `release-*` scenarios and `upgrade`);
CI runs those. Each scenario runs in a fresh container, as in CI, so the
host needs Docker; `container` runs on the host's own Docker.

Measured 2026-11-15 on the maintainer's build host, and not re-measured
since: one run of every scenario it could run took about 25 minutes: `foreground` 62 s, `foreground-fedora`
57 s, `systemd` 67 s, `s3` 97 s, `s3-minio` 75 s, `postgres` 84 s,
`parquet` 32 s, `lets-encrypt-http` 296 s, `lets-encrypt-dns` 507 s and
`container` 91 s, after the builds. A change to the server's source needs
all of those but `container`, the `sipnab` and `openbao` scenarios added
since, and `upgrade` when `GH_TOKEN` is set.

**pre-push** also refuses the push to `main` whose live PostgreSQL tests
have not passed on its tip. Those tests need the servers that the
pg-test-server.sh script starts and an S3 store, so only CI's "catalog
backends (PostgreSQL 18)" job ran them. A push to any other branch
names why it needs them and the CI jobs that run them on its tip, and
passes (a local run took 1424 seconds, median, gate audit of 2026-12-02).
`scripts/live_pg.py` holds the rule for which pushes need them. A push
needs them when its commits change any of these:

- the PostgreSQL backend (`src/backend/postgres.rs` and
  `src/backend/postgres/`, with its migrations and tests);
- the files that define the traits it implements, or the conformance
  suites;
- `tests/pg/mod.rs`, `tests/support/live_deadline.rs`, the PostgreSQL
  format fixtures, the pg-test-server.sh script or `scripts/live_pg.py`;
- CI's `backends-postgres` job;
- in `Cargo.lock`, a crate only the PostgreSQL backend links.

Before such a push to `main` that CI has not run green on its tip, run the
suites on the commit, from a checkout of it (on the maintainer's build
host, under `heavy-run --` in its main slot; the command refuses
heavy-run's quick slot):

```sh
python3 -I scripts/live_pg.py push "$(git rev-parse HEAD)" --since origin/main
```

For each PostgreSQL version of the CI job's matrix, it does the
following:

1. Starts the servers and a RustFS container from the job's pinned images.
2. Runs the job's `Catalog backend tests` commands, read from `ci.yml`,
   at 4 test threads.
3. Checks that no test left a database.
4. Removes the servers and the container, after a failure too.

When every version passes, it writes `<git dir>/live-pg-<sha>.pass`.
`python3 -I scripts/live_pg.py check`, which pre-push runs, accepts any
of these:

- a stamp of the tip;
- a stamp of any commit in the same git dir whose difference to the tip
  needs no live run, so a rebase onto unrelated changes needs no new run;
- CI's job green on the tip itself for every version.

Otherwise it refuses with `pre-push: refused: the live PostgreSQL suites
this push needs have not passed on its commit`, naming why no stamp holds
and the command above. `python3 -I scripts/live_pg.py needed <base>
<sha>` prints why a change needs the suites, or `not needed`.

Measured 2026-11-27 on the maintainer's build host, and not re-measured
since: the first run, on PostgreSQL 16 and 18 as CI then ran, took
1409 s, after 106 s of builds. Its PostgreSQL 18 part took 686 s: the 1573
library tests in 241 s and the 273 integration tests in 411 s.

### Feature sets clippy lints

`cargo clippy --workspace` compiles the default features only. Code under
another feature set, such as `cfg(feature = "postgres")` or a build without
the default features, is linted only when clippy runs with that set.
`.github/clippy-feature-sets.txt` lists those sets, one row each:

```text
<group>: <arguments of cargo clippy>
```

`scripts/clippy_features.py run` runs clippy with each row's arguments and
with warnings denied (it adds `-- -D warnings`). The commit hook runs
every row (`run --quiet`). A CI job runs the rows of the group it names
(`run backend`, `run postgres`), in the job whose tests build the same
features. Both read the one list, so a lint that fails in CI for a listed
feature set fails in the commit hook first. Each row is one more clippy
run over the server crate: measured 2026-11-13 on a 14-core host under
load, and not re-measured since, the four rows it had then took 90 seconds of a hook run with the dependencies
built, and 114 seconds the first time; it has six rows now.

To lint another feature set:

1. Add a row to `.github/clippy-feature-sets.txt`. A row holds
   `--all-targets` and `--locked`, names its features (`--features <names>`
   or `--no-default-features`), and leaves out `--quiet`, `--` and the lint
   arguments, which the script adds.
2. For a row in a new group, add a step
   `python3 -I scripts/clippy_features.py run <group>` to a CI job.
3. If the row names a new feature, add that feature to the fixture crate's
   `[features]` in `scripts/test-hooks.sh`.
4. Run `python3 -I scripts/clippy_features.py check`. It prints the number
   of feature sets and groups and exits 0 when the list, the hook and the
   workflows agree.

`check` exits 1 and names each place that breaks the rule:

- `lints a feature set outside .github/clippy-feature-sets.txt`: a hook or
  a workflow runs `cargo clippy` with `--features`, `--no-default-features`
  or `--all-features` itself. Move the arguments to a row of the list.
- `no workflow runs the group`: add the step the message names.
- `runs the group ..., which .github/clippy-feature-sets.txt does not
  hold`: the step names a group with no row. Correct the name or add the
  row.
- `never runs`: the commit hook must hold the line
  `python3 -I scripts/clippy_features.py run --quiet`.

When the hook refuses a commit at this step, the last line names the command
that failed, for example
`clippy_features: failed: cargo clippy -p vcon-server --all-targets --locked --features postgres --quiet -- -D warnings`.
Run it without `--quiet` to see the build's progress, correct the code, stage
it and commit again. CI runs `check` and the script's tests
(`scripts/test_clippy_features.py`) in its scan job.

Test data uses reserved values only: `example.com` addresses, 555-01xx
numbers, RFC 5737 and RFC 3849 addresses. The one exception is the IETF
draft's own examples, kept unchanged under
`crates/vcon/tests/fixtures/ietf/`.

## This website

The site is [Zola](https://www.getzola.org/) 0.23.6, in `website/`. Preview it
with `zola serve` from that directory, after
`python3 -I scripts/stage_site.py website` copies in the files the site
publishes from elsewhere in the tree (`openapi.json`, from
`crates/vcon-server/`) and writes the version the footer names, from
`Cargo.toml`. Every build of the site runs that script first.

```sh
scripts/check-site.sh   # builds the site and checks it, as the deploy does
```

The check fails on a broken internal link, on any inline script, inline style
or event-handler attribute (the pages' content-security policy forbids them),
and when the [problem types](@/problems/_index.md) or the
[configuration](@/docs/configuration.md) page disagree with the code. Once
CI passes on a push to `main`, `.github/workflows/pages.yml` deploys the site
of that commit to GitHub Pages; Cloudflare fronts it.

### The release the site names

The pages name the version in `Cargo.toml` and give the download commands
of that release, so the site is deployed only from a commit whose version
has been released. The job `decide` of `pages.yml` runs
`scripts/advertised_release.py decide`, which finds the newest GitHub
release that is tagged `vX.Y.Z`, is not newer than the commit's version, is
neither a draft nor a prerelease, and has all six release files uploaded.
When that release is the commit's version, the site is built and deployed,
with the file `/advertised-release.txt` that holds the version. When the
commit's version is newer, the deploy is held: the run ends with success
and the notice `Site deploy held: main is at <version>, which has no
published release`, and the site keeps the pages of the release before,
download commands included. Marking a release as a prerelease takes it off
the site in the same way.

A release commit is held this way from the moment it lands until its
release exists. The last job of `release.yml`, `site`, runs after the
GitHub release and the crates.io job have succeeded: it runs `pages.yml`
by hand on `main` with the input `expect` set to the version, waits for
that run, and then reads `https://vcon-server.com/advertised-release.txt`
until it names the version, for at most 600 seconds. A challenge or an
error from the network in front of the site counts as not verified and
fails the job. The run by hand builds the newest commit of `main` whose CI
passed, so a docs change that landed while the deploy was held is
deployed with the release. If `main` is already at a later version by
then, the run fails with `expected to deploy the site for <version>, but
main is at <later version>` and the site keeps the release before; a later
version is set only by the next release commit.

Every day, `.github/workflows/site-release.yml` runs
`scripts/advertised_release.py daily`. It fails when the live
`/advertised-release.txt` does not name the newest complete release more
than 6 hours after that release was published, when it cannot be read, and
when `main`'s version has had no release for more than 6 hours. The 0.4.6
release took 108 minutes from its release commit to the published release,
so a release in progress stays under the bound, and an abandoned one fails
the next daily run. The message names both versions and what to do: finish
the release (push the tag, or run the failed release workflow again), or
set the version in `Cargo.toml` back to the released one.

`README.md` on GitHub is not the site: it names the new version from the
release commit on, before the release exists. It holds no download command
with a version.

The steps of a release are therefore: land the release commit (its Pages
run ends held), push the signed tag, and let `release.yml` run to its end,
its jobs `site` and `image-tag` included; the site names the release when
the first has passed, and the second gives [the container
image](#the-container-image) its version. The merge itself starts the release's builds: `release.yml` runs on
`main` when the version has no tag yet, and attests what it built. The tag's
run waits for CI full and for that run (`scripts/release_run.py` finds it,
and asks that its latest attempt compared, tried and attested the files),
verifies that each file has an attestation of this workflow for the tagged
commit, signs the checksums, and
publishes the GitHub release and the crates side by side. When that run
failed or its files are gone (they are kept for 30 days), the tag's run makes
its own.

When the tag's job `sign` refuses the files of `main`'s run, nothing is
published. To make the tag build its own, run all jobs of `main`'s run again:
the tag exists, so it builds nothing, and the tag no longer takes its files.
When it has ended, run all jobs of the tag's run again:

```sh
SHA=$(git rev-parse "v$VERSION^{commit}")
gh run list --workflow release.yml --commit "$SHA"    # both runs, with their ids
gh run rerun <id of main's run>
gh run watch <id of main's run>
gh run rerun <id of the tag's run>
```

A run by hand on `main` before the tag proves nothing more, unless
`release.yml` itself changed since the last release.

```sh
npm ci --prefix site-tests
npx --prefix site-tests playwright install --only-shell chromium
scripts/test-site.sh    # the built site in a browser
```

`scripts/test-site.sh` builds the site, serves it locally and runs the
Playwright tests in `site-tests/`. They check every page with axe-core
against WCAG 2.2 level AA, contrast and landmarks included, in light and dark
at 360 and 1440 pixels wide. They also check the home page at 768 pixels, that
it never scrolls sideways, that the browser logs no error (a refusal by the
content-security policy is one), and that it shows the sections it is built
from. On every page they check three WCAG 2.2 AA criteria axe does not:
nothing scrolls sideways at 320 pixels (reflow), no keyboard focus stop is
hidden under the pinned header, and a link to a place on a page shows it below
the header. The search tests check that the search box is labeled, that
what it finds is announced as a status, and that a page fetches the search
library and index only once the box is used: the index is the site's
largest file, over a megabyte, so no page loads it up front. The sidebar
tests check that it lists the pages under their group headings, marks the
page being read, and matches the documentation's index. On a screen too
narrow for the sidebar to sit beside the page, they check that
`website/static/js/nav.js` folds its links behind one button, so the
page's heading is on the first screen; that the button opens and closes
them with the keyboard, and Escape closes them; and that without
JavaScript the links are shown and there is no button. They also check
that the edge of the search box and of that button has a contrast of 3 to
1 or more against the page, and that no box that clips its contents cuts
the focus ring of a sidebar link or of a code block on the home page. For
the notice on [recording law](@/docs/recording-law.md), at 1280 by 720 and
390 by 844 pixels, they check that the home page shows it whole on the
first screen, above the hero; that every page shows the strip first under
the header, with the link in the top navigation; and that a page that
carries the callout shows it whole on the first screen, under its title.
CI runs it in the website job.

### Adding a documentation page

**Purpose:** a new page under `website/content/docs/` that the sidebar, the
indexes and the tests all know.

**Prerequisites:** Zola 0.23.6 for `scripts/check-site.sh`; nothing changes
on any other system until the page is deployed with the next push to `main`.

**Steps:**

1. Write the page with `title`, `description` and `weight` in its front
   matter, and its group under `[extra]`: `group = "start"`, `"how-to"`,
   `"concepts"`, `"reference"` or `"project"`. The groups, with the
   headings the sidebar shows, are `docs_groups` in `website/config.toml`.
2. Choose a `weight` no other page has, between the weights of the group's
   first and last pages: the sidebar lists the pages by weight.
3. Add a line for it to `docs/README.md`, with the page's title and
   description word for word, and to `website/static/llms.txt`.
4. A page in the `start` or `how-to` group is a guide: link it from
   [how-to guides](@/docs/how-to.md), and give it a heading that starts
   "Before you" (what to have first) and one that starts "When" (what to do
   when a step fails).
5. A page that tells its reader to store conversations, to send them to the
   server, or to copy or move what is stored sets `recording_law = true`
   under `[extra]`, and is added to `POINT_OF_USE` in
   `crates/vcon-server/tests/recording_law_docs.rs`. The page then shows
   the callout on [recording law](@/docs/recording-law.md) under its title.

**Verify:** `scripts/nextest.sh run -p vcon-server --test docs_index` passes,
and `scripts/check-site.sh` prints `check-site: ok`.

**Troubleshoot:** the `docs_index` tests name the page and what it lacks: a
group the sidebar does not show, a weight another page has, a page of one
group sorted among another's, a line missing from `docs/README.md` or
`llms.txt`, or a guide without one of its two headings.

The home page states the number of automated tests and the share of lines
they cover. Nobody types these numbers. The deploy downloads the test output
and the coverage summary from CI's run of the commit it deploys, derives the
numbers with `scripts/published_metrics.py`, and writes them to
`website/data/metrics.toml`, which git ignores. The page states exactly what
that file says, or no number when it is absent; the site check fails
otherwise, and also builds the site with a made-up file and requires the
page to state its numbers.

The logo and the favicons are drawn from `assets/brand/mark.svg` by
`scripts/icons.py`; see `assets/brand/README.md`. The check above also
refuses an SVG that holds a script, a style, a link or an embedded object.

## The how-to pages are tested

The [install](@/docs/install.md), [getting started](@/docs/getting-started.md)
and how-to pages are run, not only read. `scripts/docs_test.py` reads a page
from top to bottom, runs each `sh` block in one bash shell in a fresh
container, and compares what each block prints with the `text` block that
follows it on the page. In that `text` block, `<words>` stands for any text
on its line, such as a token or a date, and a line holding only `…` stands
for any number of lines. A block must exit 0, unless its marker says
otherwise.

An HTML comment on the line before a block changes how it runs:

| Marker | Effect |
|---|---|
| `<!-- docs-test: only apt release -->` | runs only in scenarios that have every tag named |
| `<!-- docs-test: skip <reason> -->` | never runs; the reason is required, and may not name a release |
| `<!-- docs-test: only !release -->` | runs only in scenarios without the tag after the `!` |
| `<!-- docs-test: since 0.3.0 -->` | runs only when the page's `VERSION` is that release or a later one; the text before the block must name the release |
| `<!-- docs-test: exit 1 -->` | the block must exit 1 |
| `<!-- docs-test: background serving -->` | runs in the background; the run waits until it prints `serving` |
| `<!-- docs-test: file <path> -->` | a block, such as TOML or a systemd unit, that the page says to save as `<path>` |
| `<!-- docs-test: always -->` | runs at the end, even after a failure |
| `<!-- docs-test: terminal <word> -->` | a full-screen command: it runs in a terminal of 80 columns by 24 lines (util-linux `script`), in a bash of its own that sees the exported variables only; when it writes `<word>`, `q` is typed; the text block after it is the screen it had when it ended |
| `<!-- docs-test: terminal <word>; keys Enter q -->` | the same, with these keys typed in place of `q`, one after the other: each is one character, or `Enter` |

The [problem pages](@/problems/_index.md) are run too, all in one scenario,
`problems`. Each shows the answer it is about, printed by a step that runs, or
says why no command brings it. Four members of the `[extra]` table of its front
matter serve that:

| Member | Effect |
|---|---|
| `needs` | what the example needs that the server of getting started does not have; the page shows it above the example |
| `before` | the commands that make that state, run before the page's steps and not shown |
| `after` | the commands that take it back |
| `no_example` | why the page has no answer that a step prints; the page shows it at its end |

`lint` refuses a problem page with neither an example nor `no_example`, and a
`before` or `after` without `needs`. A new page also names in `areas` what its
reader was doing, one or more of the list in `problems/_index.md`, which builds
the tables on that page.

A step that works only from some release on, such as checking a signature
that older releases do not have, is marked `since`, not `skip`. Until that
release is published and pinned, the runner uses the newest pinned one, so the step
does not run and the runner says so; from then on it runs. `lint` refuses a
`skip` whose reason names a release, and a `since` block whose text does
not name its release, so a reader on an older release is told to skip it.

A step that waits for a log line with `until ... grep` must wait for a word
of the last line its `text` block shows: a line after the one waited for
may not be written yet when the step reads the log. `lint` refuses a step
that waits for an earlier line, and a `text` block that shows a line of
serve's background jobs (`purge sweep`, `pack run`, the key rotation
warning) before the `serving` line of the same start, since the server
logs `serving` before it starts those jobs.

A step that waits for a pack run waits for that run's `pack run` line,
not for the objects to leave the bucket: a pack run removes each file's
objects as soon as the catalog records the file, then merges small files,
writes the manifest and logs the line. `lint` refuses a step whose loop
greps for the `objects/` keys.

A scenario names the pages it runs, the system it runs them on, and its
tags. The scenarios include Debian 13 and Fedora 44 with the server in the
foreground, Debian 13 under systemd, each install path on each distribution,
an upgrade from the previous release to the server under test and back,
the storage pages with RustFS and MinIO, the PostgreSQL page with Debian's
own PostgreSQL, and the container page with Docker on the runner. The
how-to scenarios get the server built from the commit under test; a
scenario whose pages need a cargo feature the default build lacks names it
(`features`), and CI gives it a server built with that feature
(`docs_test.py artifact <scenario>` names the artifact). A job of CI runs
the scenarios of one line of `docs_test.py jobs`, each also after another
failed: the run's page shows an error `how-to <scenario> failed` for each,
and the job's log has a group for it. The release scenarios download the release that the install page
names. Until that release is published and its assets are pinned, they
download the newest pinned release and say so.

A scenario under systemd runs its pages one after the other in one
container, and systemd refuses a unit's sixth start within 10 seconds
(`DefaultStartLimitBurst=5`, `DefaultStartLimitIntervalSec=10s`). An
operator runs each how-to on its own occasion, so where a page begins the
runner resets the start counter of each unit the steps start, stop or
restart (`systemctl reset-failed <unit>`). The starts of one page count
against each other as they do for an operator; the starts of earlier pages
do not. The unit file the pages install is not changed.

The runner keeps an outage elsewhere from failing a page whose commands are
right:

- A GitHub release asset a step downloads, such as a vcon-server release,
  cosign, RustFS, MinIO or DuckDB, comes through the runner's mirror. The
  mirror is an HTTP server on Docker's bridge address
  (`docker network inspect bridge`). The runner rewrites the step's
  `https://github.com/<owner>/<repo>/releases/download/` URL to the
  mirror's, and the mirror fetches that exact github.com URL with
  `scripts/fetch-pinned.sh`, checked against its sha256 in
  `scripts/docs-test-pins.txt`. A URL that the release does not have still
  fails the step, because the mirror answers `404` as github.com does.
  Before the first step the runner fetches every pinned asset the steps can
  name on this CPU, so the mirror answers each step at once: dnf gives up on
  a server that sends less than 1000 bytes a second for 30 seconds, and
  `fetch-pinned.sh` may wait out an outage for five minutes.
  `DOCS_TEST_PINNED` names the directory the mirror keeps the files in; CI
  restores it from the actions cache and saves it on `main`.
- Each image a scenario runs in, and each image a page builds `FROM`, is
  pinned by digest in `IMAGES` in `scripts/docs_test.py` and pulled by
  `scripts/pull-image.sh` (see [images of other
  owners](#images-of-other-owners)); an image a page builds from is then
  tagged with the name the page uses.
- In a container with apt, the runner sets `Acquire::Retries "3"` and
  `Acquire::http::Timeout "10"` before the first page, so apt retries each
  download and gives up one that stalls.
- The scenarios whose subject is the server run in a CI image
  (`Scenario.image`; see [the CI images](#the-ci-images)) that holds the
  packages their pages install and has no package source. A page's
  `apt-get` or `dnf` command runs as typed, finds each package installed
  and reads no mirror; a package the image lacks fails that step. The
  install paths (`install.md`, in the release, cargo, source and upgrade
  scenarios) run on the distribution's own image and its mirrors, because
  their package commands are what they test.

`lint` also fails on a page that downloads a release asset no line of
`scripts/docs-test-pins.txt` matches, and on a sha256 written on such a page
that is not one of the pins.

```sh
python3 -I scripts/test_docs_test.py                    # the runner's own tests
python3 -I scripts/docs_test.py lint                    # the rules every tested page keeps
python3 -I scripts/docs_test.py list                    # the scenarios
python3 -I scripts/docs_test.py jobs                    # CI's jobs of them
cargo build -p vcon-server
python3 -I scripts/docs_test.py run foreground --binary target/debug/vcon-server
```

It needs Docker. `lint` fails on a block that no scenario runs, on a guide
(a page in the sidebar's first two groups) that no scenario runs, on a
request to the server with no output shown after it, on a marker it does
not know, on a directory that one page makes for root alone and a page
writes under as the service account, and on an install step on the home
page whose code is not a run of lines in a block of the install page. A run prints one line per block, and for a failure, the block, what the
page says it prints, and what it printed. Each line ends with the time the
block started, counted from the first block, and how long it ran, such as
`(at 12.31 s, for 0.42 s)`. Under systemd, the run also records, when it
ends, each unit's `systemctl status`, its result, automatic restarts and
start limit (`systemctl show`), its last 200 journal lines, and every line
systemd wrote about it, each start, stop and exit with its time; a run with a
failure prints that record after the block lines, and `--keep <dir>` keeps
it as `out/systemd.txt`.

## Continuous integration

Every pull request runs `.github/workflows/ci.yml`, and
`.github/workflows/ci-full.yml` runs it whole every night and, on a push to
`main`, what the pull request did not pass on the same tree (see [What runs
when](#what-runs-when)): format and clippy as the commit
hook runs them, and the tests, which the commit hook leaves to this job:
the workspace, the doc tests and the fuzz package, and in tier 2 the
server with the `postgres` feature (each run keeps the test output and the
coverage summary for the deploy, and fails if the test output cannot be
counted); the console's
browser tests; the package check; the scan for AI attribution and personal
data over every tracked file; the `.bestpractices.json` link check; `scripts/check-site.sh`;
and `scripts/icons.py --check`. The checks that build nothing are steps of
one job, `scan`. A coverage job runs the same tests under
`cargo llvm-cov` and sends the result to Codecov. Each Friday, by hand,
and on a pull request that changes the workflow or
`scripts/published_metrics.py`, `.github/workflows/branch-coverage.yml`
runs them again on the
nightly `fuzz/rust-toolchain.toml` pins, with branch coverage on, and
writes the share of branches the tests take to the run's summary
(`scripts/published_metrics.py --branch-coverage`); it holds no floor yet,
and fails only when a test fails or no branch was counted. The how-to jobs run `scripts/docs_test.py`
for each scenario it lists, against the server built from the commit (see
[the how-to pages are tested](#the-how-to-pages-are-tested)). Every night,
four fuzz jobs run `scripts/fuzz.sh plant` for a quarter of the targets
each; the targets are
read from `fuzz/Cargo.toml`, so a new one joins with no list to edit.
`.github/workflows/kani.yml` runs the [proofs](#proofs) and their planted
faults.
[ClusterFuzzLite](https://google.github.io/clusterfuzzlite/) builds the same
targets in its own image (`.clusterfuzzlite/`) and runs them for an hour in
all every night. On a pull request that changes a module they call, the same
workflow (`.github/workflows/clusterfuzzlite.yml`) runs `scripts/fuzz.sh
smoke 60` instead, which builds the targets once and runs each for 60
seconds; a crash input is kept as a workflow artifact for 7 days. A change
to `.clusterfuzzlite/` is first built at night, or by hand on its branch:
`gh workflow run clusterfuzzlite.yml --ref <branch>`. Each action and
each downloaded tool is pinned by commit or by sha256; for actions, the scan
job and the commit hook check it (see
[adding a GitHub Action](#adding-a-github-action)), and for release assets,
`scripts/check_workflow_downloads.py` (see
[pinned tool downloads](#pinned-tool-downloads)).

### What runs when

**Purpose:** each change is checked once, on the tree that lands, and the
slow checks run where they do not hold a change up. Nothing is left out: what
a pull request does not run, the next night does, and a red night holds the
next release.

| Workflow | Pull request | Push to `main` | Schedule (UTC) |
|---|---|---|---|
| CI (`ci.yml`) | tiers 1 and 2; all three for a release X.Y.0 | as CI full | |
| CI full (`ci-full.yml`) | | all of it when no pull request proved the tree, and always the messages of the commits pushed | every night, all of it |
| CodeQL | yes | when no pull request proved the tree | every night |
| OSV-Scanner | yes | yes | Wednesdays |
| DCO, Contract | yes | | |
| Sanitizers (Miri, AddressSanitizer) | when it changes unsafe code, `libvcon` or a `Cargo` file | | every night |
| Kani proofs | when it changes the code under proof | | every night |
| ClusterFuzzLite | when it changes a module a fuzz target calls: each target for 60 seconds | | every night, an hour |
| Mutation testing | | | Sundays |
| Branch coverage, reproducible build, upgrade matrix | branch coverage and the matrix, when their own files change | | weekly |
| OpenSSF Scorecard | | yes | Mondays |
| CI images | when an image changes | when an image changes | |
| Website (`pages.yml`) | | after CI full passed | |
| Release (`release.yml`) | when it changes the build; nothing is published | when the version has no tag yet: the builds the tag will publish | a tag |

Every scheduled workflow also runs by hand:
`gh workflow run <file> --ref main`.

**When a push to `main` is proven.** The first job of CI full and of CodeQL
runs `scripts/proven_tree.py round`. The checks of a pull request count for
the push when GitHub's answers show all of this:

- the push is the merge or the squash of one pull request into `main`, from
  a branch of this repository, and nothing else;
- the commit's git tree is the tree of the pull request's head, by its id;
- the head held the commit `main` was at, and the pull request never had
  another base, so its checks ran on that very tree;
- each check the ruleset requires passed on the head, and no other job of
  GitHub Actions there is red or unfinished, but for the advisory
  `Contract`;
- `CI extended success` passed there, which proves tiers 1 and 2. When `CI
  full success` passed too, all three tiers are proven.

Tier 3 is left to the night when only the first two are proven.
Anything else proves nothing, and everything runs: a direct push, another
tree, a missing, skipped or red check, an answer that cannot be read.
A squash has a message no pull request checked, so CI full's first job
checks the messages of every push.

Write the squash's message yourself. Without one, GitHub joins the messages of
the commits, and can add a `Co-authored-by:` line with an email address. The
check refuses that line, and the site is not deployed until the next push
passes:

```sh
gh pr merge <N> --squash --match-head-commit <head sha> --body-file <file>
```

CI full's last job says in its name what happened, and
`scripts/ci_success.py round` fails it when the name and the results
differ:

| Name of the check | Meaning |
|---|---|
| `CI full success` | every tier ran on this commit |
| `CI tiers 1 and 2 proven by PR #N, head <sha>, tier 3 left to the night` | tiers 1 and 2 passed in the pull request; nothing ran on this commit |
| `CI full proven by PR #N, head <sha>` | every tier passed in the pull request |

To see why a push was not proven, read the step "Has the pull request passed
these checks on this tree" of the run, or ask again:

```sh
SHA=$(git rev-parse origin/main)
python3 -I scripts/proven_tree.py round NormB/vcon-server "$SHA" --before "$(git rev-parse "$SHA^")"
```

To run everything on a proven commit all the same, run CI full by hand:
`gh workflow run ci-full.yml --ref main`.

**When a night is red.** The run's last job opens the issue "Nightly
<workflow> failed", or comments on the one still open
(`scripts/night_issue.py`); a night that its time limit canceled counts as
failed. For Sanitizers, Kani, ClusterFuzzLite and, unless tier 3 passed on
the tagged tree, CI full,
`scripts/ci_full_gate.py nights` then refuses a release tag. It refuses one
too while the newest run on the tagged tree, on `main` or on the head of the
merged pull request, is red or still running, and when the last finished
night is more than 2 days old. The refusal names the command that runs the
workflow on `main` now, `gh workflow run <file> --ref main`: fix the cause,
run it, then run the release's failed job again; no need to wait for the
night. A later green run on a pull request's head whose tree is
the tagged one clears a red night as well, but for ClusterFuzzLite, which
runs each target of a pull request for a minute only.
`scripts/test_heavy_checks.py` holds the paths that start these workflows on
a pull request to the source: a file that gains `unsafe`, a proof or a fuzz
target must be on the list.

### CI's three tiers

A pull request waits for two required checks of `ci.yml`, `CI success` and,
from a branch of this repository, `CI extended success`. The jobs that
`CI success` needs took from 11 to 32 minutes in the pull requests'
green runs of 2026-12-18, by how busy GitHub's runners were: the account runs
20 jobs at once, over all its repositories, so a job saved is a wait saved.
Each job of `ci.yml` is in one tier, by its job-level condition
(`scripts/ci_success.py check` holds the rule):

| Tier | Runs | Verdict | Jobs |
|---|---|---|---|
| 1 | every pull request | `CI success`, required | fmt, clippy, tests; the client examples; the perf gate; the scan, with commit messages, the logo files and the CI images; cargo-deny; the website (two parts); the console; the Lean model; the JOSE cross-check; `libvcon`; the how-to scenarios of `PULL_REQUEST_JOBS`, in two jobs |
| 2 | a pull request from a branch of this repository, never a fork's | `CI extended success`, required; a fork's pull request skips it, which counts as passed | the `postgres` and `fleet` features' tests, the package check and the git hooks, on aarch64; coverage, RustFS, MinIO, the PostgreSQL catalog (18), the key backends (OpenBao and Vault transit), the API schema fuzz, the scale harness, and the server on the system's OpenSSL (Debian 13) |
| 3 | the pull request of a release X.Y.0 (head branch `release/X.Y.0` or `release-X.Y.0` of this repository), and `ci-full.yml`: each night at 02:07 UTC, by hand, and a push to `main` that no pull request proved | `CI full success` | every job of tiers 1 and 2; the planted panic of each fuzz target; the how-to scenarios of `NIGHT_SCENARIOS` (Let's Encrypt, and the install with cargo and from source) |

**The rule for tier 3** is at the top of `scripts/ci_success.py`: a check goes
there when it takes long and found nothing in 60 days that another check did
not find. The night runs it, and a red night is an issue and holds the next
tag. A how-to scenario of tier 3 also runs on the pull request that changes
its own commands. Which job is where follows what each caught in the 60
days before 2026-12-27.

A release tag is built only from a commit whose tree passed tiers 1 and 2,
and for a release X.Y.0 tier 3 too; for another release the newest night of
tier 3 must be green. `release.yml`'s version job runs
`scripts/ci_full_gate.py wait`,
which waits up to two hours for CI full's check of the GitHub Actions app on
the tagged commit and refuses the tag when it failed or did not come. When
the check's name says that a pull request proved the commit, the job makes
that proof again. When the tagged commit is `main`'s tip and has no run, or a
release X.Y.0 lacks tier 3, run
it by hand: `gh workflow run ci-full.yml --ref main`. `pages.yml` deploys
from CI full's run of the commit it deploys, and takes the home page's
numbers from the run that tested its tree
(`scripts/proven_tree.py artifacts`).

`.github/workflows/codeql.yml` runs one Analyze job per language
(`actions`, `javascript-typescript`, `rust`) on every pull request, every
night, and a push to `main` that no pull request proved ([What runs
when](#what-runs-when)), and uploads the results to code scanning.
The analyze action waits about 2.5 minutes for code scanning to process
them and passes when that wait ends. So each job ends with
`scripts/codeql_pr_gate.py check`. It fails the job when code scanning
does not report the upload processed within 15 minutes, and, on a pull
request, when the pull request's merge commit has an open CodeQL alert of
the job's language that `main` does not have. The refusal names each
alert, its rule, file, line and link. On #224 (2026-11-16) the JavaScript
upload was not processed, the pull request's `CodeQL` check concluded
neutral, which a required check accepts, and alert 77 opened on `main`
after the merge. `scripts/test_codeql_pr_gate.py` tests the step without
the GitHub API.

Other workflows run beside these. `.github/workflows/dco.yml` holds each
commit of a pull request to the sign-off rule of `scripts/check_dco.py`;
its `DCO` check is required on `main`.
`.github/workflows/osv-scanner.yml` matches every lockfile in the
repository against osv.dev on every pull request, every push to `main` and
each Wednesday; a finding fails the job, and the results go to code
scanning. `.github/workflows/scorecard.yml` runs OpenSSF Scorecard on every
push to `main`, each Monday and when a branch protection rule changes, and
publishes its findings to code scanning; it reports and fails no build.

### The CI images

The release build, the release smoke job and the how-to scenarios whose
subject is the server run in images that hold their packages, so these
jobs install no package from a live mirror. `.github/images/images.txt`
names each image and its Dockerfile. `.github/workflows/ci-images.yml`
builds each for linux/amd64 and linux/arm64 and, on a push, publishes it
to `ghcr.io/normb/vcon-server/<name>` with an attestation of its build
provenance. Jobs name each image by digest. To change an image, edit its
Dockerfile, push the branch, take the new digest from that run's summary,
and replace the old digest wherever
`python3 -I scripts/ci_images.py check-refs` finds it. CI's `scan` job
fails while a pinned image's label is not the sha256 of this tree's
Dockerfile and target.

A new image has no digest until its first push publishes it, and
`check-refs` refuses an image that no file names. So its line in
`images.txt` carries a fourth field, `unpublished`, in the commit that
adds it: `check-refs` then accepts it with no reference and refuses a
reference to it. Push the branch, take the digest from the `CI images`
run's summary, and in the next commit remove the mark and name the image
by that digest. CI runs `check-refs --landing`, which refuses any mark,
so a pull request lands only once the image is published and pinned.

Each `apt-get update` and `install` left in a workflow runs under
`timeout`, and each workflow step that installs packages over the network
(`apt-get`, `pip`, `npm`, Playwright) has a `timeout-minutes` of its own;
`scripts/check_workflow_downloads.py` fails one without.

### Images of other owners

A public registry limits how much one address may pull, and GitHub's
runners share their addresses. So each image CI takes from another owner
(PostgreSQL, RustFS, OpenBao, Vault, Rust, and the distributions the CI
images are built on) has more than one source. `scripts/image-sources.txt`
names them for each repository, and `scripts/pull-image.sh` asks one after
the other for the pinned digest, then all of them again after a wait. It
prints the reference to run the image by:

```sh
image="$(scripts/pull-image.sh "$IMAGE")"
```

A job's `container:` and `services:` images are pulled by the runner before
the first step, from one registry. So a job starts an image of another
owner in a step, and `scripts/test_pull_image.py` refuses one named under
those two keys, or pinned with fewer than two registries in the table.

To bump a pin, ask each source in the image's row for the new digest before
the commit; a source that does not have it cannot stand in for another:

```sh
docker buildx imagetools inspect "<source>@sha256:<digest>"
```

Two kinds of image have one source: the CI images, which only `ghcr.io`
has, and the images that the ClusterFuzzLite, OSV-Scanner and Scorecard
actions name in their own code, with ClusterFuzzLite's base image.

### The GitHub API budget

Purpose: a job that calls the GitHub API with the workflow's token draws
on one hourly budget that every job of every run of the repository shares.
On 2026-11-19 a ClusterFuzzLite build spent it, and CodeQL, OSV-Scanner,
Scorecard and CI's required-checks step on `main` failed on "API rate limit
exceeded for installation" for a cause outside the change. Two rules keep
that from turning `main` red again.

- The ClusterFuzzLite build step gets no token and keeps every target
  (`keep-unaffected-fuzz-targets: true`). To drop a target it looks for a
  coverage report by reading the list of every artifact of the repository,
  and that loop can run until the budget is gone. No run here makes a
  coverage report, so the build kept every target before this rule too.
- A call that meets a spent budget waits for the reset instead of failing:
  `scripts/gh_rate_limit.py` reads the budget (`gh api rate_limit`, which
  costs none of it) and waits for its reset plus 5 seconds, when that is at
  most 15 minutes away, then the call runs once more. `scripts/retry.sh`
  applies it to every `gh` command it runs, and `codeql_pr_gate.py`,
  `advertised_release.py` and `docs_test.py` call it directly.

Prerequisites: none beyond the workflow's token; the budget read needs no
other permission.

Steps, when you add a workflow step that reads the GitHub API:

1. Run the `gh` command through `scripts/retry.sh` (a step before any
   checkout first checks out `scripts/` alone, as `pages.yml`'s `decide`
   job does).
2. Give the job `timeout-minutes` of 20 or more, so the 15-minute wait fits.
3. Run `python3 -I scripts/test_gh_rate_limit.py`.

Verify: the test passes; it refuses a `gh api`, `gh run list`, `gh run
view`, `gh attestation verify`, `gh release view` or `gh release download`
outside `scripts/retry.sh` in any workflow, and a job with such a step and
a shorter deadline. Its one exemption is `release.yml`'s check that a
changed archive does not verify, where a retry would ask again for the
refusal the step expects.

Troubleshoot: a job log line `gh-rate-limit: 0 of <limit> requests left; the
budget resets at <time>, <n> s from now, more than the 900 s this call may
wait` means the budget was gone for longer than the wait; re-run the job
after that time. `cannot read the rate limit` means `gh` could not answer at
all; the call then fails, or retries, the way it would without the rule.

### The CodeQL version

Purpose: `.github/workflows/codeql.yml` analyzes with one CodeQL version,
named in its `env.CODEQL_VERSION`, and a new version reaches `main` only
through a pull request. Before 2026-11-20 the codeql-action chose its CLI at
run time from GitHub's settings, whatever the action's own pin: main's run
on `27e541e` used CLI 2.27.5 where the run the day before used 2.27.4, and 24
`rust/cleartext-logging` alerts opened on `main` in code no commit had
changed. The pull request before it had passed, because its analysis was
diff-informed and reported changed lines only.

- Each Analyze job fetches its language's bundle
  (`codeql-bundle-<language>-linux64.tar.zst` of release
  `codeql-bundle-v<version>` of `github/codeql-action`) through
  `.github/actions/pinned-download`, with the sha256 its matrix entry
  names, and gives it to the init step as `tools`.
- `CODEQL_ACTION_DIFF_INFORMED_QUERIES` is `"false"`, so the analysis of
  every pull request reports the whole tree, and `scripts/codeql_pr_gate.py`
  refuses an alert that the pull request opens anywhere, also one that a
  new CodeQL version finds in code the pull request did not change.
- `scripts/codeql_pin.py check` holds the workflow to that shape (the
  commit hook and CI run it through `scripts/test_codeql_pin.py`).
- Tuesday's scheduled run, after its analysis, runs `scripts/codeql_pin.py
  behind`: it fails while `github/codeql-action` has released a newer
  `codeql-bundle-vX.Y.Z` and prints the values to pin.
- The Rust analysis runs the repository's own copy of
  `rust/cleartext-logging` (`.github/codeql/rust.yml`), whose flow
  configuration is copied from the bundle's query into
  `.github/codeql/rust/CleartextLoggingQuery.qll`. The Rust job runs
  `scripts/codeql_pin.py upstream`, which fails when the pinned bundle's
  query differs from the sha256 in `.github/codeql/rust/upstream.sha256`.

Prerequisites: `gh`, signed in, to read the release's digests.

Steps, when the scheduled run fails on "CodeQL X.Y.Z is released", or to
move to a new version:

1. Read the version and the three sha256 values from the failed step's
   log, or from the release with `gh release view codeql-bundle-vX.Y.Z -R
   github/codeql-action --json assets`, each asset's `digest`.
2. In `codeql.yml`, set `CODEQL_VERSION` and each matrix entry's
   `bundle_sha256` (the digest without `sha256:`).
3. Run `python3 -I scripts/test_codeql_pin.py`.
4. Open the pull request. Its Analyze jobs run the new version on the whole
   tree; fix, in that pull request or one before it, each alert that the
   gate names.

Verify: the test passes; each Analyze job's "Initialize CodeQL" log says
`Using CodeQL CLI from local path`, and the job's SARIF names the new
version; the last step of Tuesday's scheduled run says `CodeQL X.Y.Z is the newest
bundle released`.

Troubleshoot: `pinned-download` exit `3` means the bytes do not match the
sha256: the value was copied wrong, or it is another language's. `behind`
exit `2` with `cannot be read` means `gh` could not read the release list;
re-run the job. An alert the gate names on a version change is a finding
of the new version: fix the code, as for any other alert. `upstream` exit
`1` on a version change means the bundle's `CleartextLogging.ql` changed:
bring the change into `CleartextLoggingQuery.qll`, run the query's tests
(`codeql test run --additional-packs .github/codeql
.github/codeql/rust-tests`), and write the sha256 the step printed into
`upstream.sha256`.

### The contract job

- **Purpose.** `.github/workflows/contract.yml` runs the job `Contract` on
  every pull request: `scripts/contract_job.py` picks the newest release
  tag and runs `scripts/contract_diff.py --against` it, so each change to
  the contract shows as breaking or additive
  ([Stability](@/docs/stability.md)). It is advisory until 1.0: the ruleset
  does not require it, and `ADVISORY` in `scripts/check_required_checks.py`
  lists it, so that gate accepts a job on every pull request that no
  required check needs. The change that requires it takes it off that list.
- **Prerequisites.** A clone with its tags (`git fetch --tags`) and Python
  3. The job calls no GitHub API: its checkout fetches the history and the
  tags, and the script reads the files at the tag with git.
- **Steps.** From the top of the clone:

  ```sh
  python3 -I scripts/contract_job.py
  ```

- **Verify.** The first line names the tag, then each surface prints its
  changes and a count, or `no baseline at <tag>`. Exit 0: no breaking
  change.
- **Troubleshoot.** Exit 1: a `breaking` line names the change; make it
  additive, as [when the check fails](@/docs/stability.md#when-the-check-fails)
  says. `contract: note:` says the tag's openapi.json lacks the open-enum
  mark of the problem `type`: until a release carries it, each problem type
  added since then reads as breaking. `no release tag`: the clone has no
  `vMAJOR.MINOR.PATCH` tag; the job compares nothing and passes.
  `scripts/test_contract_job.py`, run by the commit hook and CI, tests the
  script and the workflow without the GitHub API.

### The performance gate

- **Purpose.** The `perf gate, counts per operation` job of
  `.github/workflows/ci.yml` fails a change that makes a create, a read or
  a list page cost more. It holds counts that do not depend on the
  runner's CPU speed or on its load: the server's instructions, its
  syscalls, its fsyncs, the threads it starts, its heap allocations and
  its heap's growth steps (mprotect calls), each per operation, in
  `scripts/perf-baseline.json`. Wall time depends on both, so no job
  fails on it; the `scale` job reports it.
- **How it measures.** `scripts/perf_gate.py measure` runs
  `scripts/scale-run.sh` eight times, each with a fresh server built in
  release mode and one client (`--concurrency 1`, `--seed 7`, `--mix
  1:2048`). `SCALE_SERVE_WRAP=scripts/perf-serve.sh` runs the server
  under valgrind: cachegrind (`--cache-sim=no`, `--trace-syscalls=yes`)
  for the instructions and the syscalls, DHAT for the allocations. The
  four workloads are 500 stores (the base), 1,000 stores, 500 stores then
  500 reads, and 500 stores then 1,000 list pages of 100 (`vcon-scale`
  asks for the newest page again after the last). A count per operation
  is a workload's total less the base's, over the operations it added, so
  the start, the tenant's open and the shutdown cancel out. `fsyncs` counts fsync, fdatasync, syncfs and
  sync_file_range. On x86_64 the server runs with its code paths pinned
  to the CPU features every runner the gate has met shares, because the
  crypto libraries and glibc pick an implementation by CPUID and
  GitHub's runners differ in CPU model from job to job (without the
  pins, `list.instructions` measured 1.36% apart on unchanged server
  code). AVX2, AES-NI and PCLMULQDQ stay on, as in production.
  `OPENSSL_ia32cap`, which OpenSSL (inside SQLCipher) and aws-lc both
  read, turns off AVX-512, SHA-NI, VAES, VPCLMULQDQ, RDRAND and RDSEED;
  `GLIBC_TUNABLES` turns off glibc's AVX-512 routines, FSRM and RTM and
  fixes the cache sizes and copy thresholds glibc would read from the
  CPU. The wrapper logs
  each pin, and the measured file keeps them and the host's CPU model
  and flags (`pinned`, `cpu`), which no comparison reads. Rust code that
  detects CPU features itself reads valgrind's CPUID and is not pinned.
  `fsyncs` is not a whole number (on 2026-11-27, 4.036 a store,
  and 1.014 and 1.012 a read in two runs), but `compare` refuses a
  tolerance that would let one more sync per operation pass. Each count has the tolerance the baseline gives it.
  Two parts of a run follow the clock, not the work, and are left out:
  the instructions of aws-lc's CPU jitter entropy source (`jent_*` and
  its helpers), which runs as many rounds as the clock asks, and the
  calls that wait or read the clock (futex, epoll, clock_gettime, sleeps).
  On 2026-11-27, three runs of a base workload of 20 stores (the base is
  500 stores now) on the maintainer's build host
  ranged over 1.53 million instructions with the jitter source in and
  over 0.02 million without it. The syscalls leave out two more parts
  that follow the scheduling: the reads and writes on tokio's waker, an
  eventfd (3369 and 3451 of them in two runs of one workload, while the
  other writes were 1003 in both), and the start of a thread (clone,
  clone3, set_robust_list, rseq, sigaltstack). Threads are a count of
  their own, `threads` (clone and clone3), so a change that starts a
  thread per request fails the gate. The syscalls also leave out
  mprotect: glibc grows a malloc arena's heap with one mprotect per new
  high-water mark, and with the server's two arenas the phase a heap
  grows in follows which arena each thread lands on. Two runs of one
  server binary made 44 and 225 of them in the base workload and 232 and
  177 in the read workload. They are a count of their own, `mprotects`,
  which may fall when work is added, so a change that grows the heap one
  step more per operation fails the gate. A count of whole events
  (fsyncs, threads, mprotects) can be one or two more in a run, so its
  band may carry `slack`, an absolute part per operation, beside the
  tolerance; `compare` refuses a band of any of them that would let one
  more event per operation pass.
- **Prerequisites.** valgrind, Python 3, `jq` and `openssl` (for
  scale-run.sh), and the measurement build of `vcon-server` and
  `vcon-scale` (`python3 -I scripts/perf_gate.py build`: a release build
  whose server reads a fixed time and fixed ids, which no other build can).
  The baseline holds x86_64 counts, which is what CI's runners are. CI
  runs `measure` in the pinned `ci-perf` image
  (`.github/images/perf.Dockerfile`: valgrind 3.22.0, glibc 2.39), since
  the counts depend on valgrind's and the C library's versions; to measure
  as CI does, run the same `measure` command with
  `docker run --rm --ulimit memlock=-1:-1 --user "$(id -u):$(id -g)" -v
  "$PWD:/w" -w /w <the image ci.yml names>` in front of it.
- **Steps.** From the top of the clone:

  ```sh
  python3 -I scripts/perf_gate.py build
  python3 -I scripts/perf_gate.py measure --server target/release/vcon-server \
    --scale target/release/vcon-scale --out perf-measured.json
  python3 -I scripts/perf_gate.py compare scripts/perf-baseline.json perf-measured.json
  ```

  On another arch, add `--other-arch-report-only` to `compare`: it then
  prints each change and fails nothing, because instruction counts of one
  arch say nothing about another.
- **Verify.** `compare` prints one line per count, the baseline's number,
  the measured one and the change, then `every metric is inside its
  tolerance`, and exits 0.
- **Troubleshoot.** Exit 1 names each count that is `worse`
  past its tolerance, measured with other inputs, or not held. A change
  that costs more on purpose commits the new baseline: the file
  `perf-baseline.json` of the job's `perf-measured` artifact, which
  `compare` also prints on stdout, or `python3 -I scripts/perf_gate.py
  update scripts/perf-baseline.json perf-measured.json`. Both
  keep each tolerance. The commit says why the count moved; CI never
  writes the baseline. A count that is `better` past its tolerance passes,
  with a notice on the run's page and a new baseline that moves only such
  counts. Commit it with the next change: until then a regression can hide
  in the gap, so the night opens the issue "The performance baseline can go
  down" with that baseline in it, or updates it. That night is not red.
  Exit 2:
  a run failed or a file cannot be read, and the message says which.
  `scripts/test_perf_gate.py`, run by the commit hook, tests every rule
  without valgrind.

### The API schema fuzz

- **Purpose.** The `API schema fuzz against a live server` job of
  `.github/workflows/ci.yml` runs [schemathesis](https://schemathesis.readthedocs.io/)
  against a server built from the commit, from the OpenAPI document that
  server serves at `/openapi.json`. It fails on a 5xx answer, an answer
  the document does not describe (status, content type, headers or body),
  invalid input accepted, and the rules of this server below.
- **What it runs.** `scripts/api_fuzz.py run` makes a fresh server with
  two tenants, A and B, stores a vCon in each with a marker made at random
  for the run, and runs `st run` once per key:
  - `full`: a key of A with every tenant scope;
  - `read`: a key of A with `read` alone, which may change or administer
    nothing: such an operation answered 2xx fails;
  - `operator`: the operator key;
  - `inventory`: an operator key of the `inventory` scope alone, which
    `GET /admin/inventory` answers;
  - `none`: no key, where every operation the document marks with a
    security requirement must answer 401.

  Every pass also checks that no answer carries B's marker or B's vCon
  uuid, and that a masked view (`view=masked`) never carries A's content
  marker (`scripts/api_fuzz_hooks.py`). The seed (1) and the examples per
  operation (50) are fixed, and schemathesis keeps no examples between
  runs (`--generation-database none`), so a run is repeatable.
- **Prerequisites.** Python 3.12, `openssl`, a build of `vcon-server`, and
  the pinned schemathesis tree: every package by version and sha256 in
  `scripts/schemathesis-requirements.txt` (Dependabot's `pip` entry for
  `/scripts` proposes its updates).
- **Steps.** From the top of the clone:

  ```sh
  python3 -m venv .st
  .st/bin/pip install --require-hashes --no-deps --only-binary :all: -r scripts/schemathesis-requirements.txt
  cargo build --locked -p vcon-server --features fleet
  .st/bin/python -I scripts/api_fuzz.py run --server target/debug/vcon-server --st .st/bin/st --reports api-fuzz-reports
  ```

- **Verify.** Each pass prints `api-fuzz: pass <name>` and schemathesis's
  summary, then `api-fuzz: every pass passed`, exit 0.
- **Troubleshoot.** Exit 1 names each pass that failed; schemathesis
  prints each failure with a `curl` command that reproduces it, and the
  pass's JUnit and NDJSON reports are under `api-fuzz-reports/<pass>` (in
  CI, the `api-fuzz-reports` artifact). A failure is a defect: its fix
  starts with a test in the server's own suite that fails the same way.
  Exit 2: the server could not be made, and the message says why.
  `scripts/test_api_fuzz.py`, run by the commit hook, tests the rules and
  the hooks without schemathesis.

### The JOSE cross-check

- **Purpose.** The `vcon's JOSE algorithms, checked with jwcrypto` job of
  `.github/workflows/ci.yml` lints and tests the `vcon` crate's `aws-lc`
  feature (`RS256`, `RSA-OAEP`, `A256CBC-HS512`), which the default build
  leaves out, and checks what it writes with
  [jwcrypto](https://github.com/latchset/jwcrypto), a JOSE library the
  crate does not use.
- **What it runs.** `scripts/jose_interop.py run` makes an RS256 key with
  a certificate and two RSA-OAEP recipient keys, runs the crate's
  `jose_interop` example on them, and checks with jwcrypto: each signature
  names `RS256` in its protected header and repeats no name in `header`,
  and verifies under the certificate's key, with a payload that is the vCon;
  jwcrypto's own RS256 of the same input is the same bytes; each
  recipient's key opens the encrypted vCon to the signed one; and each
  output with one byte changed is refused. joserfc is not used: it reads
  no JWE without a `protected` member, and the draft's encrypted form has
  none.
- **Prerequisites.** Python 3.12 and the pinned jwcrypto tree: every
  package by version and sha256 in `scripts/jose-requirements.txt`
  (Dependabot's `pip` entry for `/scripts` proposes its updates).
- **Steps.** From the top of the clone:

  ```sh
  python3 -m venv .jose
  .jose/bin/pip install --require-hashes --no-deps --only-binary :all: -r scripts/jose-requirements.txt
  cargo build --locked -p vcon --features aws-lc --example jose_interop
  .jose/bin/python -I scripts/jose_interop.py run target/debug/examples/jose_interop
  ```

- **Verify.** Each output prints `jose_interop: <file>: jwcrypto agrees`,
  exit 0.
- **Troubleshoot.** Exit 1 names each output and the check it failed; a
  failure is a defect of the crate until a test in
  `crates/vcon/tests/write_aws_lc.rs` shows otherwise. Exit 2: the example
  did not run. `scripts/test_jose_interop.py`, run by the commit hook,
  tests the rules without jwcrypto.

### The Lean model

- **Purpose.** The `Lean model of the vCon core draft (proofs, vectors)`
  job of `.github/workflows/ci.yml` checks the proofs of `formal/lean` and
  that the committed vectors are the ones the model prints. The
  [Lean model](@/docs/formal-model.md) page says what the model covers.
- **What it runs.** `lake build` checks every proof and builds
  `VconCore05/Audit.lean`, which fails on a `sorry`, a `native_decide` or
  an axiom outside Lean's core. `lake exe oracle` prints the vectors and
  `lake exe oracle migrate` the migration vectors, and the job compares
  them byte for byte with `formal/lean/vectors/core-05.jsonl` and
  `formal/lean/vectors/migrate.jsonl`. The rust job replays the first file
  through the reader and the second through `vcon::migrate::to_0_5_0`
  (`crates/vcon/tests/lean_oracle.rs`).
- **Prerequisites.** [elan](https://github.com/leanprover/elan), which
  reads the version from `formal/lean/lean-toolchain`. CI does not use elan:
  it unpacks the same version's release archive, pinned by sha256
  (`LEAN_VERSION` and `LEAN_SHA256` in the job), and its first step fails
  when the two versions differ.
- **Steps.** From the top of the clone:

  ```sh
  cd formal/lean
  lake build
  lake exe oracle > vectors/core-05.jsonl
  lake exe oracle migrate > vectors/migrate.jsonl
  cd ../..
  scripts/nextest.sh run -p vcon --test lean_oracle
  ```

- **Verify.** `lake build` ends with `Build completed successfully` and
  prints the audit's line: the number of theorems, `no sorry, no axiom
  beyond` the three of Lean's core. `git diff --stat formal/lean/vectors`
  shows no change unless the rules or the generator changed.
- **Troubleshoot.** A failed proof names its file and line. The audit names
  each declaration that rests on a refused axiom. When the vectors differ,
  commit the new file with the change that caused it. When the replay test
  fails, its message names the vectors and the rule ids on which the reader
  and the model differ: one of the two is wrong against the draft. Change
  `DISAGREEMENTS` only for a rule that one of them does not have, with the
  reason, and `REFUSALS` only for a vCon the migration refuses and the
  model migrates.
- **Updating Lean.** Change `formal/lean/lean-toolchain`, `LEAN_VERSION`
  and `LEAN_SHA256` together; the digest is the one GitHub shows for
  `lean-<version>-linux.tar.zst` on the release.

### Runner images

Every job names a fixed runner image: `ubuntu-24.04`, or
`ubuntu-24.04-arm` for the aarch64 builds (`release.yml`,
`reproducible.yml` and `ci-images.yml`) and for the jobs "postgres feature
tests, packages" and "git hooks" of `ci.yml`. No job runs on macOS or
Windows. A label that ends in `-latest` moves to a new operating system
release on a day GitHub chooses, and a commit that passed can then fail
with no change of its own: on 2026-11-13 `ubuntu-latest` began to give
jobs Ubuntu 26.04, and the website job's Playwright install asked apt for
packages that release does not have.

`scripts/check_runner_images.py` fails, in the commit hook and in CI's
scan job, when a value of a workflow in `.github/workflows/` or of a
composite action in `.github/actions/` holds such a label: a job's
`runs-on`, a row of its matrix, an input, a default, an environment
value. It does not read a step's script, a name, a description or a
comment.

The release binaries do not take their glibc from the runner: the build
job of `release.yml` runs in an AlmaLinux 9 container pinned by digest
(glibc 2.34, the floor in `GLIBC_FLOOR`), and `scripts/check_glibc.py`
checks each binary against that floor. `scripts/check_build_paths.py`
fails when a binary names a directory of the build machine, below `/tmp`,
`/home`, `/root` or the runner's own. The runner image decides which
tools the other jobs find: apt packages, Docker, Node, Python.

To move to a newer image:

1. Change the label in every workflow in one commit, in a pull request.
2. Read the jobs that install packages or browsers first: the website
   and console jobs (`npx playwright install --with-deps`), the how-to
   jobs (Docker), the reproducible build and the release smoke tests.
3. Land it when every check passes on the new image.

Verify with:

```sh
python3 -I scripts/test_check_runner_images.py
python3 -I scripts/check_runner_images.py
```

The second command prints a line that starts `check_runner_images: ok`.
A finding has the form ``<file>: jobs.<job>.runs-on: `ubuntu-latest` is
a floating runner image``: replace the label with the fixed image the
other jobs name.

### The bundled OpenSSL

In a build on AWS-LC, the default, SQLCipher encrypts the catalogs with the
OpenSSL that the crate
`openssl-src` compiles in, and nothing else in the server calls it. The
version is the part of `openssl-src`'s version after the `+` in `Cargo.lock`
and `fuzz/Cargo.lock`: `400.0.3+4.0.4` holds OpenSSL 4.0.4. No advisory
database lists the OpenSSL inside the crate, so OSV-Scanner and cargo-deny
do not say when it is out of support.

`scripts/openssl-branches.toml` lists the OpenSSL branches a build may
bundle, each with the end of its support and the oldest release allowed.
`scripts/check_bundled_openssl.py` names the bundled OpenSSL and fails when
it is not in that table, and from 60 days before its branch's support ends.
It runs in the commit hook, in CI's scan job on every pull request, and each
night with CI full. `release.yml` runs it with `--binary` on each binary it
builds, which must hold that OpenSSL's version text and no other.

`openssl-src` releases only from its newest branch. In 2026 a patch release
of OpenSSL reached it between the same day and three weeks later. A new
OpenSSL branch can reach it before that branch's fixes do: 400.1.0 holds
4.1.0, without the fixes of 4.1.1, so the table refuses it and the build
stays on 4.0 until a later one is out.

To move to another OpenSSL:

1. Read the [releases of openssl-src](https://crates.io/crates/openssl-src/versions),
   OpenSSL's [roadmap](https://openssl-library.org/roadmap/) and its
   [vulnerabilities](https://openssl-library.org/news/vulnerabilities/).
2. Update the table, `read` included.
3. Take the version in both lockfiles, here 400.0.3:

   ```sh
   cargo update -p openssl-src --precise 400.0.3+4.0.4
   (cd fuzz && cargo update -p openssl-src --precise 400.0.3+4.0.4)
   ```

4. Run `ci-full.yml`, `kani.yml` and `upgrade-matrix.yml` on the branch: the
   matrix opens the data of every kept release with the new build, and each
   release its own data after it.

Verify with:

```sh
python3 -I scripts/test_check_bundled_openssl.py
python3 -I scripts/check_bundled_openssl.py
```

| Finding | Fix |
| --- | --- |
| `support for branch <branch> ends on <date>, <n> days from now` | Move to a newer branch, with the steps above. |
| `branch <branch> is not in scripts/openssl-branches.toml` | Add the branch if OpenSSL supports it; otherwise take another version. |
| `OpenSSL <version> is older than <oldest>` | Take the allowed release or a later one. |
| `the lockfiles hold different versions of openssl-src` | Run step 3 in both directories. |

### Scripts only CI runs

A check that only CI runs reports a failure after the push, on a commit the
hooks accepted. `scripts/check_hook_steps.py` reads every `run` step of the
workflows in `.github/workflows/` and of the composite actions in
`.github/actions/`, and every hook in `.githooks/`. It fails, in the commit
hook and in CI's scan job, when a workflow runs a `.py` or `.sh` file of
`scripts/` that no hook runs and that the list `CI_ONLY` in the script does
not hold. A script is compared with its subcommand, when the first argument
is a word of lower-case letters: the hook's
`scripts/clippy_features.py run --quiet` does not cover
`scripts/clippy_features.py check`. Options are not compared.

To add a script step to a workflow:

1. Add the step to the workflow.
2. If the script checks the tree and needs only Python, bash, git and cargo,
   add the same command to `.githooks/pre-commit`, before the `cargo` steps
   when it needs no build. The hook runs in a copy of the staged files,
   which is no git repository: a script that reads git's tracked files in
   a checkout takes `--walk` there and reads every file under the current
   directory (`scripts/tree_files.py` holds both listings).
   A script test (`scripts/test_*.py`, `scripts/test-*.sh`) is written as a
   whole line, `python3 -I scripts/test_<name>.py` or
   `scripts/test-<name>.sh`, which `scripts/hook_fixture.py` requires.
3. If the hook cannot run it (it needs a service, a tool the hook does not
   install, or the results of a CI run), or running it would repeat a CI
   job that "CI success" needs (the test suites, `scripts/nextest.sh run`),
   add a line to `CI_ONLY` in `scripts/check_hook_steps.py`: the script,
   with its subcommand, and the reason.
4. If the check reads files that `scripts/test-hooks.sh` does not copy into
   its throwaway repository, copy them there, and add a case that commits a
   change the check refuses.

Verify with:

```sh
python3 -I scripts/test_check_hook_steps.py
python3 -I scripts/check_hook_steps.py
```

The second command prints a line that starts `check_hook_steps: ok` and
counts the scripts the workflows run, those a hook runs and those only CI
runs.

Findings and what to do:

| Finding | Cause | Fix |
| --- | --- | --- |
| ``runs `scripts/<name>`, which no hook runs`` | A workflow step runs a script that no hook runs and `CI_ONLY` does not list. | Step 2 or step 3 above. |
| ``CI_ONLY lists `scripts/<name>`, which .githooks/<hook> runs`` | The hook now runs a script the list still holds. | Remove the line from `CI_ONLY`. |
| ``CI_ONLY lists `scripts/<name>`, which no workflow runs`` | The step left the workflows, or its subcommand changed. | Remove or correct the line in `CI_ONLY`. |
| ``CI_ONLY gives no reason for `scripts/<name>` `` | The reason is empty. | Write why no hook can run the script. |

### A release compares its binaries with a second build

`release.yml` builds each target twice: the server, and `vcon-client` in a
command of its own. The job `build` makes the binaries that go into the archives.
The job `rebuild` runs
`scripts/reproducible-build.sh rebuild <target> <directory>`, which clones
the same commit into another directory and builds it there with a
`CARGO_HOME` of its own, in the same container. The job `reproduced` takes
the binaries out of the archives and compares each with the second build:
`scripts/reproducible-build.sh compare <file> <file>` prints
`identical: <sha256>` and the path, or `NOT reproducible`, both digests and
the first bytes that differ, and then ends with exit code 1. The jobs that
attest, release and publish wait for `reproduced`, so a release whose two
builds differ publishes nothing. The comparison runs at the merge of a
release, for a pull request that changes what the build reads, for a run by
hand, and for a tag that finds no such run of its commit. The run that builds
attests, so the provenance names the run that made the files: `main`'s for a
release after 0.7.4. The signature over the checksums is made by the tag's
run, under the identity `release.yml@refs/tags/v<version>` that
[SECURITY.md](https://github.com/NormB/vcon-server/blob/main/SECURITY.md#verifying-a-release)
tells users to ask for.

From 0.7.2 `scripts/client-package.sh` packs the client: `archive` makes its
archive from the release build, and `deb` the Debian package of that archive.
`reproduced` installs the package on each run, and `attest` makes the ones that
are released, with their checksums, attestations and SBOM.

### The container image

`scripts/server-image.sh` makes `ghcr.io/normb/vcon-server` from `packaging/Dockerfile` and the binaries in the release
archives, for both CPUs at once, and compiles nothing. Two builds of one commit have the same digest. In `release.yml`:

| Job | What it does | When |
|---|---|---|
| `image` | makes the image as a file | in each run that builds |
| `image-try` | starts it on each CPU, as not root, with a read-only file system and no capability; stores a vCon, stops, starts, and reads it | after `image` |
| `attest` | waits for both, and attests the file with the archives | not on a pull request |
| `image-push` | verifies the file's attestation, uploads the image without a tag, and attests it in the registry | on a tag, after `sign` |
| `image-tag` | names it by its version | on a tag, when the GitHub release and the crates exist |

A tag that names another image already is not moved: the job fails. When `image-push` or `image-tag` fails, the
release is complete but for the image: run the failed job again.

To try a change on your machine, with the archives of a release in `dist/` (it needs Docker, and `skopeo` for `load`):

```sh
scripts/server-image.sh build dist "$VERSION" image.tar
scripts/server-image.sh load image.tar vcon-server:tried
scripts/server-image.sh try vcon-server:tried "$VERSION"
```

GitHub makes a new package private. After the first release with an image, its owner sets `vcon-server` to public once, in
the package's settings. Until then nobody else can pull it.

### What a build's log proves

What a run that built proves is in its log: an `identical:` line for each binary and target,
with the digest of the binary in that run's archive. Release 0.4.6 was
made before this job existed. Its `x86_64-unknown-linux-gnu` binary was
compared afterward by a run of `reproducible.yml` on the tag (the two
builds and the released binary have one digest); its
`aarch64-unknown-linux-gnu` binary was compared with no second build.

The binary holds the build time, which the script takes from the commit:
`SOURCE_DATE_EPOCH` is the time of the commit that is built unless the
caller sets one, and the build prints the commit and the time it used. A
pull request is built from its merge commit. That commit has a time of its
own, so the digest a pull request's run prints is the merge commit's and
never equals the digest of a release, even when the files are the same.

`reproducible.yml` builds each target twice, once a week (Fridays, 04:23
UTC), and by hand for
the branch or tag the run is started on, with any build time. To find a
release's digest again, or the digest a pull request's run printed:

```sh
gh workflow run reproducible.yml --repo NormB/vcon-server --ref v0.4.7
gh workflow run reproducible.yml --repo NormB/vcon-server --ref v0.4.7 \
  -f source_date_epoch=<seconds>
```

The first builds the tag with its commit's time. The second builds the
same files with another time, such as the merge commit's time of a pull
request (`git log -1 --format=%ct <merge commit>`). A run on a tag uses
the workflow as that tag holds it: from 0.4.7 on, that is this one. The
workflow takes no commit as an input, because a run by hand or on a
schedule runs with the main branch's cache, and code from a ref typed into
a form must not run there. The 0.4.6 proof was made from the branch of
pull request #211, before this was so: run 43687264721 built the v0.4.6
files with the time of the 0.4.6 pull request's merge commit and printed
the digest that pull request's run had printed.

### The first version of a crate

`release.yml` publishes `vcon`, `vcon-server` and `vcon-client` on crates.io
by trusted publishing, with no stored token. Trusted publishing cannot make a
crate: crates.io takes a trusted publisher only for a crate it has. So the
first version of a new crate is published by hand, once.

**Purpose:** a crate that is new in a release is on crates.io, and later
releases publish it without a person.

**Prerequisites:**

- The crate is in `published` in `Cargo.toml` and in the loop of the job
  `crates-io` in `release.yml`; `tests/release_workflow.rs` holds the two equal.
- An account on crates.io that owns the project's other crates, and a token
  of it with the scope `publish-new`, made for this and deleted after it.

**Steps:**

1. Push the tag as for any release. The job `crates-io` publishes the crates
   that crates.io knows, and then fails with `<crate> is not on crates.io
   yet`. The job `site` waits for it. A new crate that uses a new version of
   `vcon` can only be published now, once that version is there.
2. In a clean checkout of the tag, publish the new crate:

   ```sh
   git checkout v<version>
   cargo publish --locked -p <crate>
   ```

3. On crates.io, in the settings of the crate, add a trusted publisher:
   GitHub, the repository `NormB/vcon-server`, the workflow `release.yml` and
   the environment `crates-io`, as the other crates have. Delete the token.
4. Run the failed job of the release again: "Re-run failed jobs". It skips
   what is on crates.io, and the job `site` follows.

5. Now the site may name the install command. Until crates.io has the crate
   with `NormB` as an owner, a stranger could register the name, so no page may
   say `cargo install <crate>` or link the crate there:
   `scripts/check_install_commands.py` asks crates.io, and `pages.yml` deploys
   nothing while it fails. Add the command to the pages by a pull request.

**Verify:** the release run is green, the crate's page on crates.io shows the
version and `NormB` among its owners, and `python3 -I scripts/check_install_commands.py` prints `ok`.

**Troubleshoot:** the next release fails with a 403 for the crate when step 3
was left out: add the trusted publisher and run the job again. A version on
crates.io can never be replaced; publish the next patch release instead.

### The text of a GitHub release

`release.yml` makes the text of a release from `CHANGELOG.md`:
`scripts/release_notes.py <version> --repo <owner>/<name>` prints the
section of the version (what stands between `## [<version>] - <date>` and
the next `## ` heading), then the line that says how to verify a
download. A link the section writes by reference is written in full. A
paragraph or a list item that the changelog writes on several lines is
written on one, since GitHub shows each line break of a release's text;
the lines of a code block, a table and a quote stay as they are. The
script ends with exit code 1 and prints no text for a version with no
section or with two, for a section with no text, and for a text longer
than the 125000 characters a release holds. The workflow's first job runs
it for a tag, so a tag without its section stops before the builds; the
publish job gives its output to `gh release create --notes-file`. Before
a tag, see the text a release will have:

```sh
python3 -I scripts/release_notes.py 0.7.7 --repo NormB/vcon-server
```

`scripts/test_release_notes.py` tests the script, and that the workflow
calls it.

### Changelog entries

`CHANGELOG.md` is read by someone deciding whether to upgrade and what to
do after. An entry is an outline, and every line of it answers one of:
what changed, what must be done, what the limit is, where the detail is.

```text
- **Lead: what changed, in the user's terms.**
  - Effect: what the user sees or can now do.
  - Do: what the user must do, with the command or setting.
  - Limit: one limit or caveat.
  - Docs: [page title](link to the page that holds the detail).
```

- The lead is bold, is the whole top-level bullet, and has at most
  15 words. It states the effect, and the mechanism stays out of it.
- Under it are one to five sub-bullets, each one sentence of at most
  25 words that starts with a label: `Effect:`, `Do:`, `Limit:`, `Docs:`,
  or `Was:` in a Fixed entry, for what went wrong before. A label is used
  once, and `Effect:` or `Was:` is always there.
- An entry about sizes or limits may hold one table of at most six rows in
  place of the sub-bullets.
- There is no paragraph under a bullet and no third level. A line is at
  most 80 characters; a line that is one word, such as a link's address,
  is as long as it is.
- Internals stay out: schema versions step by step, the names of tables,
  columns, roles, triggers, functions and tests. A command, a flag, a
  setting, a path, an error's text or a number the user meets stays, in
  code font. The detail goes to the page it belongs to, and the entry
  links it.
- A change no user of the released binaries or of the site can see (a
  hook, a workflow, a runner image, a test, a gate) has no entry.
- Related changes of one release are one entry.
- No text stands between a release's heading and its first `###` heading.
  What an upgrade needs is an entry too, the first under the section's
  first heading, so that the release's text opens with it.
- Every heading below the file's first line has a blank line before it.
  A merge of two branches that each add an entry under `[Unreleased]` can
  join the first entry to the next heading when a `merge=union`
  attribute on `CHANGELOG.md` keeps both sides' lines: git counts the
  blank line that ends each side's entry as one line the two sides share.

`scripts/check_changelog.py` holds the shape, in the commit hook and in
CI's scan job, for every section from `[Unreleased]` down to the section
its `MARKER` names, `[0.1.0]`, the oldest: every section is judged. The
link definitions at the end of the file are not part of a section. The
script prints the section, the entry's lead and the rule for each problem:

| Message | Fix |
|---|---|
| `the entry does not start with a bold lead` | Start the bullet with `- **Lead.**`. |
| `the lead is the whole bullet` | Move what follows the lead into sub-bullets. |
| `the lead has <n> words, at most 15` | Shorten the lead. |
| `the entry has no sub-bullet and no table` | Add `Effect:`, or `Was:` for a fix. |
| `does not start with one of Effect:, Do:, Limit:, Docs:, Was:` | Start the sub-bullet with one of the labels. |
| `the <label>: sub-bullet has <n> words, at most 25` | Shorten it, or move the detail to a docs page and link it. |
| `a paragraph under the bullet` or `a third level of nesting` | Write it as sub-bullets of the entry. |
| `a line of <n> characters, at most 80` | Wrap the line. |
| `text outside an entry, under a heading` | Make it an entry. |
| `text before the section's first heading` | Write it as an entry, the first under the first heading. |
| `line <n>: <heading>: a heading needs a blank line before it` | Add a blank line before the heading. |

`scripts/test_check_changelog.py` tests the script.

#### Released sections stay as released

A merge or a rebase of `CHANGELOG.md` can move an `[Unreleased]` entry
under a released heading with no conflict: git merges the file line by
line. On 2026-11-26 a rebase of a branch onto the 0.4.18 release put the
branch's entry under `## [0.4.18] - 2026-11-26`, and
`scripts/check_changelog.py` passed the file.

The released part is the text from the first `## [x.y.z]` heading down to
the link definitions at the end of the file, with the definitions of
released versions. `scripts/check_changelog_released.py` refuses a commit
whose released part is not the end of its base's, byte for byte. Two
changes pass:

- A release, which turns `[Unreleased]` into a new section on top and adds
  that version's link definition.
- A deliberate edit of released text. The commit writes the sha256 the
  refusal prints to `.config/changelog-released.sha256` and names
  `.config/changelog-released.sha256` in its message. A pin that moves is
  always the sha256 of the released part beside it; a pin that does not
  move excuses nothing.

The script runs in three places:

| Where | Command | The base |
|---|---|---|
| pre-commit | `index` | HEAD, MERGE_HEAD during a merge, and the merge base of HEAD and `origin/main` |
| commit-msg | `message <file>` | HEAD's pin: a moved pin is named in the message |
| pre-push and CI's `scan` job | `commits <sha>...` | each parent of each commit |

A refusal names each line of the released part that differs, with its
line number and the release heading it is under:

```text
check_changelog_released: refused: the released part of CHANGELOG.md (from the first `## [x.y.z]` heading down) is not the end of the one of 9dc303b39285 (the merge base of HEAD and origin/main):
  line 18, under `## [0.4.18] - 2026-11-26`: `- **On-disk format `key-wrap` version 1 records a key a key backend wrapped.**`
```

To fix it, move the entry back to `[Unreleased]`, under its `###`
heading, until the released part is the base's byte for byte. A release
made after a deliberate edit, before that edit reaches `main`, writes the
pin again. `scripts/test_check_changelog_released.py` tests the script.

## Pinned tool downloads

CI installs cargo-nextest, DuckDB, MinIO, cargo-llvm-cov, cargo-deny,
cargo-mutants, Zola, resvg, cargo-fuzz, cargo-cyclonedx, Lean, Kani's bundle
and the CodeQL bundles from GitHub release assets, and the
how-to scenarios download vcon-server releases, cosign, RustFS, MinIO, mc and
DuckDB. Each one is pinned by version and by sha256.

On 2026-11-08, and again on 2026-11-09 from about 05:15Z, github.com
answered release downloads with HTTP 504 for most of an hour. Each install
step was one `curl` with about 25 seconds of retries, so main's CI on
`2cb225a` failed at every job that fetched one of them, while the code was
green.

Every such download now goes through one rule:

- `scripts/fetch-pinned.sh` puts the pinned bytes of one file at a destination.
  - It hashes a file already at the destination first. On a match it uses
    that file and fetches nothing. On a mismatch it deletes the file with a
    warning, then fetches it again.
  - It retries every HTTP status except 404 and 410, and timeouts, refused or
    reset connections and transfers cut short. That includes 5xx, 408, 429,
    401, 403 (GitHub's rate limits answer 403 or 429) and statuses no standard
    defines: on 2026-11-30 GitHub's asset host answered `HTTP 618` to
    downloads that worked minutes later. The delay starts at 5 seconds and
    doubles up to 60. It retries only while the time spent plus the next
    delay stays within 300 seconds, and curl's time limit bounds each attempt.
    Each attempt's line names its HTTP status, or says it had none.
  - Its exit status names the kind of failure: `1` is an outage, so a re-run
    can pass; `3` is bytes that do not match the pin, so a re-run cannot; `4`
    is a permanent refusal (HTTP 404 or 410, a missing file, a bad URL), so
    the URL or the version is wrong; `2` is wrong arguments. Each error names
    the URL and the last HTTP status or curl error.
- `.github/actions/pinned-download` runs that script between an `actions/cache` restore and save. The key is
  the tool's name, its version and its sha256. The script runs on every run,
  so it hashes a restored file before anything uses it. The save runs only
  after a miss, and only on `main`. The directory is the job's own
  `runner.temp`.
- `.github/actions/nextest` reads the version, sha256 and URL that
  `scripts/nextest.sh pin` prints, gets the archive through
  `pinned-download`, and runs `scripts/nextest.sh install`, which checks it
  again.
- `.github/actions/kani` does the same with `scripts/kani.sh pin` and
  `scripts/kani.sh install` for Kani's bundle (CBMC and Kani's compiler).
  The install then sets Kani up from that file, so Kani downloads no
  bundle of its own, and builds `cargo-kani`, the small program that finds
  the bundle, from crates.io at the same version with the `Cargo.lock` it
  was published with, on the nightly the script pins.
- `.github/actions/libvcon-tools` does the same with `scripts/libvcon.sh pin` and
  `scripts/libvcon.sh tools`, for cargo-c and cbindgen.
- `release.yml` runs the script for cargo-cyclonedx without the cache: a
  release runs on a tag, and a cache entry a tag run saves is readable only
  by that tag.
- `pages.yml` runs the script for Zola without the cache. It runs on
  `workflow_run`, in `main`'s context with `main`'s cache scope, so code it
  checks out must not write an entry that `main`'s jobs restore (CodeQL's
  `actions/cache-poisoning`).
- The how-to runner's mirror fetches each asset a page downloads with the
  same script (see [the how-to pages are tested](#the-how-to-pages-are-tested)).
- `scripts/check_workflow_downloads.py`, run by CI's scan job and the commit
  hook, fails a workflow or action step that names a `releases/download/`
  URL and does not go through the action or the script, a step that also
  runs `curl` or `wget` on one, and a script (other than a `scripts/test-*.sh`
  test) that names one and runs `curl` or `wget`. It also fails the combined
  `actions/cache` (which saves on every branch), an `actions/cache/save`
  whose `if:` is not main-only, any cache in a workflow run by
  `workflow_run`, a `pinned-download` action whose key or
  steps break the shape above, and a reading that finds fewer than 10
  release downloads through the rule.
- `scripts/test_fetch_pinned.py` drives the script against a local HTTP
  server (504s, stalls, cut-short transfers, redirects, substituted bytes)
  and `file://` fixtures.

To bump a tool in a workflow:

1. Change its `_VERSION` value. cargo-nextest's version and hashes are in
   `scripts/nextest.sh`; Kani's are in `scripts/kani.sh`; cargo-fuzz's are
   in `.github/actions/fuzz-setup/action.yml`.
2. Read the new asset's sha256 from GitHub, which computes one for every
   release asset:

   ```sh
   gh api repos/<owner>/<repo>/releases/tags/<tag> --jq '.assets[] | .name + " " + .digest'
   ```

   Where the release publishes a checksum file, compare the two.
3. Put the hash in the matching `_SHA256` value. The new version and hash
   are a new cache key, so the first run on `main` fetches and saves the
   asset.

To add a vcon-server release the how-to pages download, once it is
published (before then, and until these pins land, the scenarios use the
newest pinned release, so a release published before its pins fails no
how-to job), add
its four assets to `scripts/docs-test-pins.txt`: `SHA256SUMS.txt`,
`SHA256SUMS.txt.sigstore.json` and the x86_64 and aarch64 archives. Read the
hashes as in step 2, with `NormB/vcon-server` and the `v` tag, and check the
archives' against the release's `SHA256SUMS.txt`:

```sh
gh release download v<version> --repo NormB/vcon-server -p SHA256SUMS.txt -O -
```

Publish a release's scale run in the same pull request: the artifact goes
after 90 days, and a test (crates/vcon-scale/tests/page.rs) asks for the
run of each release from 0.6.0 on. Take the `scale-t0` artifact of the run
that tested the release's tree: CI's run of the release's pull request (after
a direct push, the "CI full" run of the commit). Change its label and
nothing else, and add the row the test prints and the file's entry to
[scale numbers](@/docs/scale.md#results):

```sh
COMMIT=$(git rev-parse "v<version>^{commit}")
HEAD=$(gh api "repos/NormB/vcon-server/commits/$COMMIT/pulls" --jq '.[0].head.sha')
RUN=$(gh run list --workflow ci.yml --event pull_request --status success --commit "$HEAD" --json databaseId --jq '.[0].databaseId')
gh run download "$RUN" -n scale-t0
sed 's/"t0-github-ubuntu-24.04"/"release-<version>-100k-github-ubuntu-24.04"/' scale-t0.json \
  > website/static/scale/release-<version>-100k-github-ubuntu-24.04.json
```

A run for a release with no pins stops before its first page and names the
file. A third-party tool a page downloads takes the same steps, and the
page's own hash for it must be the pin's, or `lint` fails.

To bump an image the how-to scenarios use, read the digest of its
multi-platform index, the `Digest:` line, and put it in `IMAGES` in
`scripts/docs_test.py`:

```sh
docker buildx imagetools inspect debian:trixie-slim
```

During a download outage:

- A step that fails with exit 1 from `fetch-pinned.sh` failed on the
  network. Re-run it once a manual `curl` of the URL succeeds:

  ```sh
  curl -sS -o /dev/null -w '%{http_code}\n' -L "<the URL in the error>"
  ```

- A job whose asset is in the cache does not reach github.com, so an outage
  reaches only pins that `main` has not yet saved.
- An exit 3 means the bytes served differ from the pin. Do not re-run.
  Download the asset and compare its hash with the release's own checksum
  file before changing the pin.
- A warning that a cached file does not match its pin names the entry.
  Delete it with `gh cache delete <key>`, because an entry is never
  overwritten.

## Adding a GitHub Action

A tag or a branch is a name its owner can move to other code at any time; a
commit id is not. So every `uses:` in `.github/workflows/` and in the
composite actions under `.github/actions/` is one of two forms, and
`scripts/check_action_pins.py` refuses any other:

- `./.github/actions/<name>` or `./.github/workflows/<file>.yml`: an action
  or reusable workflow in this repository, with no `@ref`. The path must
  exist.
- `owner/repo@<40-hex commit> # v<version>` (or
  `owner/repo/<path>@<40-hex commit> # v<version>` for an action in a
  subdirectory, or a reusable workflow): the full commit id, in lower case,
  and the tag it was taken at as a comment. Dependabot updates the two
  together.

It refuses a tag, a branch, a short commit id, a `docker://` image (by tag
or by digest), a commit without the `# v<version>` comment, a YAML alias in
place of the value, a value not on the `uses:` line, and `uses:` in a flow
mapping (`{ ... }`). It does not read comment lines or the contents of a
block such as `run: |`.

To add an action:

1. Choose a release (see [Contributing](#contributing)) and find the commit
   its tag names:

   ```sh
   gh api repos/actions/checkout/commits/v7 --jq .sha
   ```

   For an annotated tag this gives the commit the tag points to, which is
   the one to pin.
2. Write the step with that commit and the tag as a comment:

   ```yaml
   - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7
   ```

3. Check it, and run the check's own tests:

   ```sh
   python3 -I scripts/check_action_pins.py
   python3 -I scripts/test_check_action_pins.py
   ```

   The check prints `check_action_pins: ok (<n> uses in <m> files)`, or one
   line per refused `uses:` as `<file>:<line>: <reason>`, and exits 1.

If the check refuses a line: `@<ref> is not a commit` means a tag, a branch
or a short id (look up the full id as in step 1), or a `#` with no space
before it, or inside the quotes, which YAML reads as part of the value;
`no # v<version> comment` means the comment is missing or is not of the
form `v1`, `v1.2` or `v1.2.3` (a pre-release such as `v1.2.3-rc.1` is
accepted); `is not an action or workflow file in the repository` means a
local path that does not exist or leaves the repository.

## Contributing

- **A bug or a feature request:** open an issue at
  <https://github.com/NormB/vcon-server/issues>. For a bug, give the output
  of `vcon-server --version`, the commit you built, what you did, what you
  expected and what happened, and the log lines with every token removed.
- **A change:** send a pull request against `main`. Read
  [CONTRIBUTING.md](https://github.com/NormB/vcon-server/blob/main/CONTRIBUTING.md)
  first, and sign off each commit with a DCO sign-off
  ([Signing off commits](https://github.com/NormB/vcon-server/blob/main/CONTRIBUTING.md#signing-off-commits)).
  The [Contributor License Agreement](@/cla.md) retired on 2026-11-18;
  contributions made before that day were made under it. CONTRIBUTING.md's
  [Your first change](https://github.com/NormB/vcon-server/blob/main/CONTRIBUTING.md#your-first-change)
  takes a first pull request from a starter task to a merge.
- **Who decides:**
  [GOVERNANCE.md](https://github.com/NormB/vcon-server/blob/main/GOVERNANCE.md)
  sets out the roles, how a contributor becomes a committer and how the
  project decides;
  [MAINTAINERS.md](https://github.com/NormB/vcon-server/blob/main/MAINTAINERS.md)
  lists the maintainers.
- **AI coding agents:**
  [AI_POLICY.md](https://github.com/NormB/vcon-server/blob/main/AI_POLICY.md)
  says how they take part in the work, who is responsible for what merges,
  and which gates every change passes.
- **A new dependency or version:** take it as soon as it is released.
  Dependabot proposes it at once (no `cooldown` in
  `.github/dependabot.yml`; `scripts/check_dependabot.py` fails on one).
  CI's `deny` job refuses a crate under a license `deny.toml` does not
  allow, which holds no GPL license, and a crate version crates.io lists as
  yanked (`cargo-deny check advisories`, proved by
  `scripts/deny_yanked_probe.py`); `scripts/test_deny_config.py` holds
  both settings. CONTRIBUTING.md, "Dependency versions", gives the rule.
- **A security problem:** report it privately, never in an issue; see
  [reporting a vulnerability](@/docs/security.md#reporting-a-vulnerability).

## License

MIT OR Apache-2.0, at your option.
