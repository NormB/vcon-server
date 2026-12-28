+++
title = "Scale numbers"
description = "Measured ingest rates, read latencies and disk use, each with the machine, the commit and the vCon count, and how to run the harness that measures them."
weight = 83

[extra]
group = "project"
+++

The scale harness, `vcon-scale`, stores synthetic vCons in a running
server over HTTPS, reads some of them back, follows list pages, and
writes a result file. This page shows every result file in the
repository. A test holds the table to the files. CI runs the harness at
100,000 vCons on each push to main, every night and on each release pull
request; each run's result is kept 90 days as the
job's `scale-t0` artifact, and the run on a release's commit is published
here, named for the release. The [1.0 checklist](@/docs/production-checklist.md#published-scale-numbers)
names what is left: 10 million and 100 million vCons.

Each synthetic vCon is one a draft -05 producer writes: `"vcon":"0.5.0"`,
a version 8 uuid, two parties, one text dialog and the session that lists
it, so a store draws no warning. The two pilot runs and the run of 0.6.0
were made before the harness did so: their vCons said 0.4.0, with a version 4
uuid and no session.

The numbers of a release come from CI's `scale` job, on a GitHub-hosted
runner: a virtual machine with 4 virtual CPUs, which the harness and the
server share. The processor in the row is the one of the machine below it,
so "AMD EPYC 7763 64-Core Processor" is not a server with 64 cores. GitHub
gives each run a machine of its choice: 0.6.0 to 0.7.4 ran on five
different processors, so a difference between two releases may be the
processor's. Two single runs on rented machines can differ by a third with
nothing changed in the server, so compare only runs of one machine.

The rows of 0.6.5 and 0.6.6 show it: 1,514 and 1,067 stores a second on the same
model of processor, and slowest reads (p99.9) of 63.2 ms and 160.7 ms. Side by
side on one runner, six rounds each, the two releases are equal (2026-12-24, run
51552373436): 1,658 and 1,658 stores a second on one machine, 1,736 and 1,738 on
another, with median p99.9 reads of 6.5 and 6.2 ms, and 3.9 and 3.8 ms. One of
those 24 runs had a p99.9 of 20 ms.

## Results

| Run | Machine | vCons | Clients | Stores a second | Read p50 | Read p99 | Read p99.9 | Errors | Bytes per vCon | Peak server memory | Commit |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pilot-10k-jetson-agx-thor-tcp-nodelay | NVIDIA Jetson AGX Thor Developer Kit, aarch64, 14 CPUs, 123 GiB, CT4000T710SSD8 nvme | 10,000 | 8 | 1,026 | 2.9 ms | 4.9 ms | 7.9 ms | 0 | 20,280 | 106 MiB | `ee35aeb` |
| pilot-10k-jetson-agx-thor | NVIDIA Jetson AGX Thor Developer Kit, aarch64, 14 CPUs, 123 GiB, CT4000T710SSD8 nvme | 10,000 | 8 | 383 | 4.0 ms | 50.4 ms | 53.2 ms | 0 | 20,281 | 131 MiB | `42faa9d` |
| release-0.6.0-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of AMD EPYC 7763 64-Core Processor, 16 GiB, Virtual Disk | 100,000 | 8 | 1,349 | 2.1 ms | 8.7 ms | 15.5 ms | 0 | 19,406 | 112 MiB | `f4fa422` |
| release-0.6.1-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of AMD EPYC 7763 64-Core Processor, 16 GiB, Virtual Disk | 100,000 | 8 | 1,550 | 2.1 ms | 6.2 ms | 8.5 ms | 0 | 19,346 | 110 MiB | `ab77997` |
| release-0.6.2-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of INTEL(R) XEON(R) PLATINUM 8573C, 16 GiB, Virtual Disk | 100,000 | 8 | 1,514 | 2.0 ms | 4.8 ms | 8.9 ms | 0 | 19,346 | 112 MiB | `7eadf20` |
| release-0.6.3-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of Intel(R) Xeon(R) 6975P-C, 15 GiB, unknown disk | 100,000 | 8 | 1,772 | 1.3 ms | 3.4 ms | 4.1 ms | 0 | 19,345 | 99 MiB | `8866b28` |
| release-0.6.4-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of Intel(R) Xeon(R) 6975P-C, 15 GiB, unknown disk | 100,000 | 8 | 1,756 | 1.3 ms | 3.9 ms | 4.9 ms | 0 | 19,345 | 95 MiB | `23dfcba` |
| release-0.6.5-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of AMD EPYC 9V74 80-Core Processor, 16 GiB, MSFT NVMe Accelerator v1.0 nvme | 100,000 | 8 | 1,514 | 1.5 ms | 9.3 ms | 63.2 ms | 0 | 19,347 | 104 MiB | `c2da678` |
| release-0.6.6-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of AMD EPYC 9V74 80-Core Processor, 16 GiB, MSFT NVMe Accelerator v1.0 nvme | 100,000 | 8 | 1,067 | 1.7 ms | 68.3 ms | 160.7 ms | 0 | 19,346 | 103 MiB | `c975004` |
| release-0.7.0-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of AMD EPYC 9V45 96-Core Processor, 16 GiB, MSFT NVMe Accelerator v1.0 nvme | 100,000 | 8 | 1,866 | 1.3 ms | 4.7 ms | 6.7 ms | 0 | 19,346 | 98 MiB | `10024ad` |
| release-0.7.1-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of AMD EPYC 9V74 80-Core Processor, 16 GiB, MSFT NVMe Accelerator v1.0 nvme | 100,000 | 8 | 1,081 | 1.5 ms | 65.1 ms | 181.5 ms | 0 | 19,346 | 105 MiB | `11c4d0f` |
| release-0.7.2-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of Intel(R) Xeon(R) 6975P-C, 15 GiB, unknown disk | 100,000 | 8 | 1,713 | 1.2 ms | 3.1 ms | 4.0 ms | 0 | 19,345 | 109 MiB | `4fd20e1` |
| release-0.7.3-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of AMD EPYC 9V45 96-Core Processor, 16 GiB, MSFT NVMe Accelerator v1.0 nvme | 100,000 | 8 | 1,911 | 1.3 ms | 4.6 ms | 5.8 ms | 0 | 19,345 | 104 MiB | `e7425cf` |
| release-0.7.4-100k-github-ubuntu-24.04 | GitHub-hosted runner, x86_64, 4 virtual CPUs of AMD EPYC 7763 64-Core Processor, 16 GiB, Virtual Disk | 100,000 | 8 | 1,517 | 2.1 ms | 6.6 ms | 10.2 ms | 0 | 19,346 | 103 MiB | `a5294c0` |

The result files:

- [release-0.6.1-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.6.1-100k-github-ubuntu-24.04.json)
  (2026-12-18, run 50399959561, commit `ab77997`),
  [release-0.6.2-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.6.2-100k-github-ubuntu-24.04.json)
  (2026-12-22, run 50963018373, commit `7eadf20`),
  [release-0.6.3-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.6.3-100k-github-ubuntu-24.04.json)
  (2026-12-22, run 51127893591, commit `8866b28`),
  [release-0.6.4-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.6.4-100k-github-ubuntu-24.04.json)
  (2026-12-23, run 51218862282, commit `23dfcba`),
  [release-0.6.5-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.6.5-100k-github-ubuntu-24.04.json)
  (2026-12-23, run 51298440198, commit `c2da678`),
  [release-0.6.6-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.6.6-100k-github-ubuntu-24.04.json)
  (2026-12-24, run 51511102325, commit `c975004`),
  [release-0.7.0-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.7.0-100k-github-ubuntu-24.04.json)
  (2026-12-24, run 51587884327, commit `10024ad`),
  [release-0.7.1-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.7.1-100k-github-ubuntu-24.04.json)
  (2026-12-24, run 51650178845, commit `11c4d0f`),
  [release-0.7.2-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.7.2-100k-github-ubuntu-24.04.json)
  (2026-12-25, run 51834718786, commit `4fd20e1`),
  [release-0.7.3-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.7.3-100k-github-ubuntu-24.04.json)
  (2026-12-26, run 51898186021, commit `e7425cf`) and
  [release-0.7.4-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.7.4-100k-github-ubuntu-24.04.json)
  (2026-12-27, run 52152835839, commit `a5294c0`): the `scale-t0` artifacts
  of CI's runs on the commits of releases 0.6.1 to 0.7.4, each with its label
  alone changed, as the next one; 10,000 reads, 1-minute loads 3.8, 3.7, 3.5,
  3.8, 3.5, 4.5, 3.4, 3.8, 3.5, 3.0 and 3.9 at the start. The runs of 0.7.2 and
  0.7.3 are those of their pull requests, whose files are those of the
  releases, `5797e3e` and `b666cfa`.
- [release-0.6.0-100k-github-ubuntu-24.04.json](https://vcon-server.com/scale/release-0.6.0-100k-github-ubuntu-24.04.json):
  release 0.6.0, which added the warnings: on every store, the check of
  what the draft asks with SHOULD. It is the `scale-t0`
  artifact of CI's run on the release's commit, `f4fa422`, on 2026-12-17
  (run 50160960701), with its label renamed from `t0-github-ubuntu-24.04`;
  10,000 reads, 1-minute load 3.0 at the start, on a GitHub-hosted runner
  that runs nothing else.
- [pilot-10k-jetson-agx-thor-tcp-nodelay.json](https://vcon-server.com/scale/pilot-10k-jetson-agx-thor-tcp-nodelay.json)
  (2026-11-21, 10,000 reads, 1-minute load 6.4 at the start) and
  [pilot-10k-jetson-agx-thor.json](https://vcon-server.com/scale/pilot-10k-jetson-agx-thor.json)
  (2026-11-20, 10,000 reads, 1-minute load 20.1 at the start): two pilot
  runs of builds between releases, `ee35aeb` (four commits before 0.4.13)
  and `42faa9d` (one commit before 0.4.12), so neither has the warnings
  check.

The server of the older pilot did not set TCP_NODELAY on its connections,
so about one read in twenty waited about 40 ms for the client's delayed
acknowledgement: its read p95 was 42.6 ms. The newer pilot's server sets
it. The two pilots ran at different loads, so they differ by more than
that change. Back-to-back runs of the same build at a 1-minute load of
about 10, with the option off and on, run by hand on the same machine
(their result files were not kept), gave read p95 43.5 ms and 4.2 ms,
and 463 and 947 stores a second.

Each row is one run of one server, built in release mode from the commit
in the last column, on the machine the row names:

- **Stores a second:** the vCons stored over the run's wall time, with
  that many clients sending at once over HTTPS.
- **Read p50, p99 and p99.9:** the time from sending a `GET /vcons/{uuid}`
  to the last byte of its answer. Half of the reads name a vCon picked
  at random from all stored, half one of the newest hundredth.
- **Bytes per vCon:** the server's data directory after the stores, over
  the vCons stored. It holds the sealed bodies and the catalogs.
- **Peak server memory:** the server's peak resident memory (`VmHWM`).

The vCons follow a size mix of 70% at 2 KiB, 25% at 16 KiB and 5% at
256 KiB, each a text dialog between two parties with example.com
addresses and 555-01xx numbers. The data directory is on local disk, with
the catalogs in SQLite. The harness and the server share the machine.

The machine of the pilot rows is a shared development host that runs
other builds and tests at the same time, so its numbers vary from run to
run. The harness refuses to start there while the 1-minute load is above
28.

## Before you run the harness

- A Linux machine with `openssl`, `jq`, `lsblk` and `findmnt`, and the
  toolchain of `rust-toolchain.toml`.
- Free disk for the vCons: the count times the bytes per vCon of a row
  above, for the same mix. In the tcp-nodelay pilot's run, 10,000 vCons
  at the default mix took 202,798,208 bytes.
- A memory lock limit large enough for the server, which locks all of its
  memory and refuses to start if it cannot (`ulimit -l`; see
  [getting started](@/docs/getting-started.md#allow-it-to-lock-its-memory)).

## Run it

Build the server and the harness in release mode, and run the driver
script with the two binaries, the vCon count and the result file:

```sh
cargo build --locked --release -p vcon-server -p vcon-scale
SCALE_LABEL=my-run scripts/scale-run.sh target/release/vcon-server \
  target/release/vcon-scale 10000 my-run.json
```

The script makes a data directory, a master key, a CA and a server
certificate, a tenant and a key in a new directory under `$TMPDIR` (or
under a fifth argument, the parent directory), starts `vcon-server
serve`, and runs `vcon-scale run`. It deletes that directory, the stored
vCons with it, when the run ends, whatever the outcome.

Flags after `--` go to `vcon-scale run`:

| Flag | Default | What it sets |
|---|---|---|
| `--concurrency` | 8 | the clients that send at once (1 to 256) |
| `--reads` | 1000 | the reads after the stores |
| `--list-pages` | 10 | the list pages of 100 to follow, from the newest page again after the last |
| `--seed` | 1 | the generator's seed: the same seed makes the same vCons |
| `--mix` | `70:2048,25:16384,5:262144` | the size mix, as `weight:bytes` parts |
| `--max-load` | 28 | the highest 1-minute load at which a run starts |
| `--tls-profile` | `hybrid` | `approved` (since release 0.6.6) leaves out X25519 alone and ChaCha20-Poly1305; `cnsa2` holds the run's connections to TLS 1.3, TLS_AES_256_GCM_SHA384, ML-KEM-1024 and ML-DSA-87, for a server with `tls.profile = "cnsa2"` and its ML-DSA-87 CA in `--ca` ([CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md)); the script's own server is on `hybrid` |
| `--allow-classical-tls` | `true` | `false` (since release 0.7.1) refuses a server without a post-quantum key exchange ([refuse a classical key exchange](@/docs/post-quantum-tls.md#refuse-a-classical-key-exchange)) |

### What a run leaves beside its result

Since 0.6.3 a run explains itself, whether it ends well or not. For
`my-run.json`:

- **`my-run-series.jsonl`** is written by `vcon-scale` as the run goes, one
  JSON object a line. Each failed request has a `failure` line: `at`, the
  time it failed, its `index`, `latency_us` and `error`. Each minute of the
  stores and of the reads has a `minute` line: the requests that ended in it,
  `errors`, `per_second` and `latency_us`. A minute in which no request ended
  has its line too.
- **`my-run-server.log`** is the server's log without its request lines. The
  script sets `log.catalog_holds = true`, so it says each minute
  [which job held the tenants' catalogs](@/docs/operations.md#who-holds-a-catalog),
  and names every hold of a second or longer.

`SCALE_HOLDS=0` leaves that setting out, which a server before 0.6.3 needs.
`SCALE_PURGE_INTERVAL` sets the server's `purge_interval` in seconds: a run
shorter than the default hour otherwise has one sweep, at its start.

### Reads while the tenant is written

To measure reads while other clients write to the same tenant, set
`SCALE_WRITERS` to a number of writers:

```sh
SCALE_WRITERS=2 SCALE_LABEL=contended scripts/scale-run.sh target/release/vcon-server \
  target/release/vcon-scale 5000 contended.json -- --reads 10000
```

Each writer (`scripts/contend_writes.py`, which needs `python3`) stores a
vCon of its own and replaces it, one replacement after another, until
`vcon-scale` ends; the writers run through both the stores and the reads.
Their summary goes beside the result file, in `contended-writes.json`:
the writes, writes a second, and the write latency p50 and p99 in
milliseconds. A writer that fails fails the run, and its error is printed.

### A noisy neighbor

To measure one tenant's reads while another tenant writes, set
`SCALE_NEIGHBOR_WRITERS` to a number of writers: the run makes a second
tenant, `neighbor`, and its writers store and replace vCons there for the
whole run. Set `SCALE_NEIGHBOR_RATE` to a number of requests a second to
hold that tenant to its own rate (it is set with
`vcon-server tenant limits`, see [tenant limits](@/docs/tenant-limits.md)),
or leave it out for no limit of its own. The neighbor's writers wait a 429's
`Retry-After` and send again, so a refusal does not end them. Their summary
goes beside the result file with `-neighbor.json` in place of `.json`, and
counts the refusals as `refused`. Compare the measured tenant's read p99
with the neighbor limited, with it not limited, and with no neighbor.

To run against another catalog, set `SCALE_CATALOG` to a file whose text
is added to the end of the server's configuration, for example the
`[storage]` and `[catalog]` tables of
[the PostgreSQL catalog](@/docs/postgres-catalog.md). The script does not
make or migrate that database: give each run an empty, migrated database
and a bucket prefix nothing else uses.

To start the server through another program, set `SCALE_SERVE_WRAP` to
an executable file: the script runs `FILE SERVER serve --config ...` in
place of `SERVER serve --config ...`. The
[performance gate](@/docs/development.md#the-performance-gate) sets it to
`scripts/perf-serve.sh`, which runs the server under valgrind. A server
run that way takes longer to start: `SCALE_START_SECONDS` is how long the
script waits for it to say where it listens (600 unless set; see below for
why).

### Many tenants

To spread the stores over several tenants, set `SCALE_TENANTS` to the
number of tenants (1 unless set). The script makes that many tenants, one
API key each, and passes them to `vcon-scale` as `--key-dir`, a directory
of key files read in file-name order: vCon `i` goes to tenant `i` mod the
number of tenants, and its read is sent with the same tenant's key. The
list pages, and the writers, use the first tenant. The result file states
`tenants`, and `server.locked_kib`, the server's locked memory (`VmLck`)
at the end of the run. To bound the open tenants, give `SCALE_CATALOG` a
file with a `[key_wrap]` table, for example `max_open_tenants = 64`.
The server opens every tenant's Store before it listens, so its start
takes longer with more tenants; the script waits for it while it runs, up
to `SCALE_START_SECONDS` (600 unless set). `SCALE_ACTIVE` (every tenant
unless set, and at most `SCALE_TENANTS`) stores only into the first that
many tenants; the others are made, and the server opens them at start,
but no request names them.

Making 1,000 tenants and their keys takes several minutes of each run. To
make them once, set `SCALE_PREPARE` to a new directory: the script makes
the tenants, a key file for each and the master key there, leaves them
read-only, and ends without serving; each run makes its own certificates,
which last a day. Set
`SCALE_PREPARED` to that directory in each run after: the run copies it,
makes no tenant, and serves the copy, so the preparation stays as it was;
its tenants are the preparation's, and `SCALE_ACTIVE` takes the first key
files. A run from a preparation serves the same catalog as one that makes
its own (tests/scale_prepared.rs). Runs compared against each other use
the same preparation. Remove one with `chmod -R u+w` and then `rm -r`.

The measurements from here to the end of
[threads and locked memory](#threads-and-locked-memory) were run by hand
on the development host. Only the three result files of
[the results](#results) are kept in the repository, so the numbers below
are as they were written down on the day of each run.

Measured on 2026-11-24 on the Jetson AGX Thor of the first row, 2,000
stores then 10,000 reads, 8 clients and 2 writers in one tenant, with
release builds from just before and just after the change that stopped a
read's first step from taking the tenant's lock ("before" and "after"
below), their runs interleaved:

- **PostgreSQL 16** (a test server with `fsync`, `full_page_writes` and
  `synchronous_commit` off, which makes writes cheaper than in
  production; objects in RustFS), 7 runs each at 1-minute loads of 13.9
  to 25.9: reads a second 289 before
  (248 to 334) and 502 after (371 to 617); read p99 55.4 ms before (37.2 to
  85.9) and 33.1 ms after (19.9 to 57.9); 27 to 32 writes a second in
  both.
- **PostgreSQL 16 with those three settings on**, 1 run each, at loads of
  19.5 to 22.8: 132 reads a second before and 220 after; read p99 126.3 ms
  before and 76.4 ms after.
- **SQLite** (the default catalog), 6 runs before and 4 after, at loads of
  13.4 to 26.7: 195 and 198
  reads a second, read p99 80.6 and 75.0 ms: no change, since the SQLite
  catalog serves each tenant on one connection and a read waits for that
  tenant's writes either way.

Measured again on 2026-11-24 on the same machine, SQLite only, with
release builds of `09a93d0` ("before") and of the change that syncs a
tenant's commits together, after its connection is let go ("after"; see
[durability](@/docs/durability.md)): 1,000 stores then 2,000 reads, 8
clients, 4 interleaved runs each with 0, 1 and 2 writers, at 1-minute
loads of 13.4 to 23.8; medians:

- **No writers:** 406 reads a second before and 896 after; read p99 46.4
  ms and 36.2 ms; 56.8 stores a second and 193.7.
- **1 writer:** 232 reads a second before and 562 after; read p99 77.5 ms
  and 28.2 ms; 10.4 writes a second and 31.7; write p50 65.0 ms and 27.6
  ms, write p99 287.5 ms and 73.5 ms.
- **2 writers:** 170 reads a second before and 485 after; read p99 95.4 ms
  and 30.8 ms; 17.2 writes a second and 54.4; write p50 78.0 ms and 33.7
  ms, write p99 325.2 ms and 71.8 ms.
- **Instructions:** the server's user-space instructions for 1,000 stores
  and 5,000 reads with no writers, median of 3 runs each: 3.623 billion
  before and 3.615 billion after.

## Threads and locked memory

`serve` runs at most `limits.blocking_threads` threads for catalog and
file work (128 unless set) and limits glibc's malloc to two arenas. Up to
release 0.4.19 the bound was tokio's own, 512 threads, and glibc's arena
limit was eight for each CPU. Each thread's stack and each arena's 64 MiB
reservation is locked memory. These runs used the harness with one tenant,
on the Jetson AGX Thor of the first row, built in release mode; each cell
is the median of 3 runs, interleaved, with the 1-minute load at each start
between 13 and 57.

Bound sweep, 256 clients, 10,000 stores and 5,000 reads (2026-11-27, a
build that read the bound from its environment):

| Blocking threads | Stores a second | Threads | Locked memory |
|---|---|---|---|
| 32 | 850 | 48 | 3.2 GB |
| 64 | 1,019 | 80 | 5.4 GB |
| 128 | 1,128 | 144 | 7.6 GB |
| 512, first run of each round | 1,189 | 230-249 | 7.8 GB |
| 512, last run of each round | 1,066 | 230-249 | 7.8 GB |

The sweep kept glibc's own arena limit, so its locked memory is mostly
arena reservations. Two arenas against four, both at 128 threads: 1,621
and 1,578 stores a second at 256 clients, with 418 MB and 545 MB locked;
367 and 354 at 8 clients, with 170 MB and 297 MB locked.

The bounded build against 0.4.19's server (2026-11-30, two runs of 0.4.19
in each round):

| Clients | 0.4.19, first run | 0.4.19, second run | Bounded | Locked memory, 0.4.19 | Locked memory, bounded |
|---|---|---|---|---|---|
| 8 | 1,614 | 1,557 | 1,534 | 2.0-2.3 GB | 166-175 MB |
| 256 | 2,148 | 2,087 | 1,907 | 7.80-7.85 GB | 416-418 MB |

To tell the two changes apart, a second session ran the bounded build
with `MALLOC_ARENA_MAX=112`, glibc's own limit on 14 CPUs, which keeps the
thread bound and lifts the arena limit (256 clients, 2026-11-30, two runs
of 0.4.19 in each round):

| Build | Stores a second | Threads | Locked memory |
|---|---|---|---|
| 0.4.19, first run | 1,781 | 228-264 | 7.8-7.9 GB |
| 0.4.19, second run | 1,759 | 228-264 | 7.8-7.9 GB |
| Bounded, glibc's arena limit | 1,754 | 144 | 7.6 GB |
| Bounded, two arenas | 1,727 | 144 | 416-417 MB |

Against the median of the six 0.4.19 runs, 1,770, the thread bound alone
stored 0.9% fewer vCons a second and both changes 2.4% fewer; the two
0.4.19 runs differed by 1.2%. In the session above, both changes stored
9.9% fewer, and one of the three runs was 1,437.

Between 33 threads at 8 clients and 144 at 256, the bounded build's locked
memory grew by 2,208 kB for each thread, which leaves 99,400 kB for the
rest; between servers of 100 and 300 tenants it grew by 368 kB for each
tenant. These are the numbers of the
[locked memory](@/docs/operations.md#locked-memory) formula.

## A tenant of ten million vCons

A run of 10,000,000 vCons in one tenant, made on 2026-12-20 with a build
between 0.6.1 and 0.6.2 (`0a00c32`), failed and is not in the table: 72
stores had no answer within the client's 120 seconds or an error, and the
rate was 130 stores a second over the 21 hours, against about 1,000 at
10,000 vCons. What the runs and benchmarks of 2026-12-22 found, on the same
machine, by hand:

- **The stall was the purge sweep.** Each sweep first repeats the tenant's
  recovery, which read every version's row, in the order of its random id,
  in one hold of the tenant's one connection. Of SQLCipher catalogs filled
  for the purpose, that read took 9.9 seconds at 1,000,000 rows and 186
  seconds at 10,000,000. Since 0.6.3 it reads the rows in the order they
  lie, 4,096 in a hold.
- **The audit checkpoint read the whole log each minute** in one hold: 0.5
  seconds at 1,000,000 records and 10 seconds at 10,000,000. Since 0.6.3 it
  reads what is new since its last run.

| 1,000,000 vCons, a sweep every 5 minutes | Before | Since 0.6.3 |
|---|---|---|
| Longest hold by recovery | 6.8 s | 10 ms |
| Audit checkpoint's hold, first and last minute | 102 ms, 497 ms | 63 ms, 44 ms |
| Slowest store | 7.3 s | 0.32 s |
| Store p99 | 28.4 ms | 22.4 ms |
| Stores a second | 1,154 | 1,252 |

Each column is one run, at 1-minute loads near 30, so the last two rows are
within what the machine varies by.

- **The rate fell with the disk, not with the tenant.** The catalog's own
  time for a store did not grow: 0.30 ms at 1,000,000 rows and 0.29 ms at
  10,000,000, and a larger SQLite page cache changed it by less than a tenth.
  Nor did an object file's write grow with its directory: 2.8 ms at 1,000
  files and 2.9 ms at 8,000,000. But this machine's disk syncs slower once
  it has been written to without a pause. Object files written as the server
  writes them, with no server, went from 1,700 to 3,000 a second in the first
  7 minutes to 550 to 610 a second in minutes 12 to 19, past 24 GB; a file's
  sync went from 0.9 to 4.9 ms, while the machine's load fell. After 7
  minutes of rest the disk was as fast as before.
- **The server shows the same.** A run of 1,000,000 vCons of 44 GB in all,
  with the scans fixed, stored 1,809 a second in its first minute and 244 to
  798 in minutes 11 to 26. An object's write went from 2.1 ms to between 5
  and 16 ms and took nearly all of a store's time. The machine's load rose in
  that run, from 18 to 50, so its other work had a part in it.

Three syncs bound a store: its object file, that file's directory and the
catalog's WAL. So measure a disk by its syncs after an hour of writing, not
by its first minutes.

### The directory limit of ext4

With the objects in the data directory, each stored version is one file,
under a name of 32 characters. An ext4 file system made without the
`large_dir` feature, which `mke2fs` leaves out unless asked, refuses new
names in a directory once its index is full, however much space is left.
Releases up to 0.6.4 keep all of a tenant's files in one directory. The run
above, on such a release, reached the limit in its last minutes, near ten
million files, and a benchmark that only made files reached it before ten
million; both on ext4 with 4 KiB blocks, the only file system measured. The
kernel logs `Directory index full`, and what is stored stays readable.
Stores are refused: with 500 [`internal`](@/problems/internal.md) up to
0.6.2, and since 0.6.3 with 507
[`directory-full`](@/problems/directory-full.md), with the reason in the
server's log.

From 0.6.5 new files are spread over 256 directories below `objects/`, so
each holds about one in 256 of them. No run has reached the limit of such a
directory. Files that a release up to 0.6.4 wrote stay in `objects/` itself.

## Check the result

The harness prints one line, the count, the rate, the read p99 and the
result file:

```text
vcon-scale: <count> stored at <rate> a second; reads p99 <microseconds> us; result in <file>
```

It exits 0 when no request failed. The result file holds each phase's
requests, errors, wall time, rate and latency percentiles in
microseconds, the data directory's bytes, the server's peak memory and
CPU time, and the machine: its model, CPU architecture and count, memory,
kernel and disk. To add a run to this page, copy the file to
`website/static/scale/<label>.json` and paste the row that the test
`the_page_table_is_the_committed_results` prints into the table above.

## When a run fails

- **`vcon-scale: the 1-minute load is <load>, above the cap of 28: not started`:**
  the machine is busy. Wait, or name a cap that suits the machine with
  `--max-load`.
- **`vcon-scale: the size mix part "<part>" is not weight:bytes`:** each
  part of `--mix` is two whole numbers with a colon between them.
- **Exit 1 and `vcon-scale: ingest: <errors> of <requests> failed`:** the
  server refused or dropped requests. A failed read or list phase is named
  the same way, `reads:` or `lists:`, after a `;`. The line
  `vcon-scale: first error: <reason>` names the first one, and the script
  prints the server's last 20 log lines.
- **`scale-run: the server stopped`:** the server did not start. The
  script prints its log, which names the reason, for example a memory lock
  limit too small for the server.
