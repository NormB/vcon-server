+++
title = "Bound the open tenants"
description = "Serve many tenants with less memory, and keep the keys of quiet tenants out of it: close a tenant that nobody uses, and set how many may be open at once."
weight = 44

[extra]
group = "how-to"
+++

When a request comes for a [tenant](@/docs/glossary.md#tenant), the server opens that tenant: it unwraps the tenant's
keys and connects to its [catalog](@/docs/glossary.md#catalog). By default it then stays open until the server stops.
Each open tenant takes about 0.3 MiB of locked memory, and its keys are in memory all that time.

| You have | What to do |
|---|---|
| up to some hundred tenants | Nothing. 100 tenants take about 30 MiB |
| a thousand or more, and most are quiet | Close the quiet ones. 1,000 open tenants took 393 MiB in all, and 64 of them 156 MiB |
| a rule that keys must not stay in memory when nobody uses them | Close them after some minutes |

Two settings do it. This page sets both, and checks the memory after that:

```toml
[key_wrap]
idle_close_after = 900    # close a tenant that no request has used for 15 minutes
max_open_tenants = 64     # keep at most 64 open, and close the one used longest ago
```

Nothing is lost when a tenant closes. The keys are wiped from memory, and the next request opens the tenant again.
That request takes longer. If the number is lower than the tenants that are busy, nearly every request does, and the
server stores far less: see [what a bound costs](#what-a-bound-costs).

## Before you start

- **The server** from [getting started](@/docs/getting-started.md), and a shell on its host with `sudo`.
  The configuration changes and the server restarts.
  Requests wait or fail for the few seconds that takes.
- **How many tenants are active**: the tenants that take requests within
  the idle bound. A lower number makes most requests open a tenant.
- **Changes on other systems:** none. Under systemd, the unit's
  `LimitMEMLOCK` is the only setting that may change, and only if you give
  it a number in place of `infinity`.
- **One shell for the steps.** Later steps use variables that earlier steps set. `export CURL_CA_BUNDLE=…` tells
  `curl` which certificate to trust. Leave it out if yours comes from a public authority.

## Steps

1. See how many tenants there are, and what the server locks now: the locked memory in KiB, and its threads. The
   running server keeps its process id in the file `lock` of the data directory:

   ```sh
   CONFIG=/etc/vcon-server/vcon-server.toml
   export CURL_CA_BUNDLE=/usr/local/share/vcon-server/ca.pem
   sudo -u vcon vcon-server tenant list --config $CONFIG | jq -s length
   awk '/^(VmLck|Threads):/ {print $1, $2}' /proc/$(sudo cat /var/lib/vcon-server/lock)/status
   ```

   ```text
   <tenants>
   VmLck: <kib>
   Threads: <threads>
   ```

2. Add the two settings at the end of the configuration. Choose the number of open tenants from the active ones,
   not from all:

   ```sh
   printf '\n[key_wrap]\nidle_close_after = 900\nmax_open_tenants = 64\n' | sudo tee -a $CONFIG >/dev/null
   tail -n 3 $CONFIG
   ```

   ```text
   [key_wrap]
   idle_close_after = 900
   max_open_tenants = 64
   ```

3. Restart the server. Under systemd:

   <!-- docs-test: only systemd -->
   ```sh
   sudo systemctl restart vcon-server
   timeout 30 sh -c 'until curl -s -o /dev/null https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
   ```

   ```text
   answering
   ```

   Or, without systemd, stop it and start it again:

   <!-- docs-test: only no-systemd -->
   ```sh
   sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
   ```

   ```text
   {"pid":<pid>,"stopped":true}
   ```

   <!-- docs-test: only no-systemd; background serving -->
   ```sh
   sudo -u vcon vcon-server serve --config /etc/vcon-server/vcon-server.toml
   ```

   ```text
   <time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
   …
   ```

## Check it

The server started, so it took both settings: it refuses a value out of range by name
(see [when a step fails](#when-a-step-fails)). Compare its locked memory
with the formula, for its threads, the one arena past the main one that
the server allows itself and the cap of 64, plus the 25% that
[locked memory](@/docs/operations.md#locked-memory) adds for other hosts
and loads:

```sh
awk '/^VmLck:/ {l = $2} /^Threads:/ {t = $2}
  END {limit = int((40960 + 1092 + 2048 * t + 65536 + 300 * 64) * 5 / 4)
       print (l <= limit ? "within the bound" : "over the bound: " l " KiB, more than " limit)}' \
  /proc/$(sudo cat /var/lib/vcon-server/lock)/status
```

```text
within the bound
```

The server looks at least once a minute, so a tenant closes at most a minute late. It logs nothing then.

## Go back to no bounds

Take the table out and restart the server. Every tenant then stays open from its first request until the server
stops:

```sh
sudo sed -i '/^\[key_wrap\]$/,/^max_open_tenants = /d' $CONFIG
grep -c key_wrap $CONFIG || true
```

```text
0
```

<!-- docs-test: only systemd -->
```sh
sudo systemctl restart vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
```

```text
answering
```

Without systemd:

<!-- docs-test: only no-systemd -->
```sh
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

```text
{"pid":<pid>,"stopped":true}
```

<!-- docs-test: only no-systemd; background serving -->
```sh
sudo -u vcon vcon-server serve --config /etc/vcon-server/vcon-server.toml
```

```text
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
…
```

At last, let `curl` trust public certificates again:

```sh
unset CURL_CA_BUNDLE
```

## What a bound costs

On this page, a tenant's *Store* is what the server has open for it. A request for a tenant whose Store
is closed opens it first and, at the cap, closes the one used longest ago. With the cap at or above the tenants that take requests, few requests
open a Store; with a cap far below them, most do. Measured on a 14-core
Jetson AGX Thor with the [scale harness](@/docs/scale.md) (2,000 stores
then 2,000 reads, 8 clients, the SQLite catalog), all on 2026-11-30, at
1-minute loads of 12 to 27; the runs of 1,000 tenants used one prepared
data directory. The runs were made by hand and their result files were
not kept:

| Tenants | Taking requests | `max_open_tenants` | Stores a second | Read p99 | Start, to serving |
|---|---|---|---|---|---|
| 1,000 | 1,000 | none | 1,058 (median of 3) | 4.8 ms (median of 3) | 1 to 2 s |
| 1,000 | 64 | none | 1,378 | 7.2 ms | 1 s |
| 1,000 | 64 | 64 | 301 | 17.6 ms | 2 s |
| 1,000 | 1,000 | 64 | 206 | 46.0 ms | 2 s |
| 1,000 | 1,000 | 1 | 196 | 102.3 ms | 1 s |
| 100 | 100 | none | 960 | 11.8 ms | under 1 s |
| 100 | 100 | 64 | 260 | 16.3 ms | under 1 s |

Each run lasted 5 to 25 seconds, so the passes of the background jobs at
start, below, fall inside it: under a cap those passes open most of the
other tenants' Stores while the run stores. On the same machine a
different day gave different figures for the same runs, so compare rows
of one table only.

A start opens every tenant's Store once to check its keys, closing the
least recently used past the cap as it goes. Three background jobs also go
through every tenant on each pass: the [purge](@/docs/glossary.md#purge) sweep (at start and each
`purge_interval`), the rotation warning (at start and once a day) and,
with Parquet storage, the pack run. So does a scrape of `GET /metrics` with
a `metrics` key, and `GET /admin/inventory`. A pass opens each closed Store
in turn, and closes it again as it leaves it: it neither keeps a
tenant's keys in memory nor takes the place of a Store that requests use.

The audit [checkpoint](@/docs/glossary.md#checkpoint) job runs most often, each `audit.checkpoint_interval`
(60 seconds). It opens a closed Store only when the tenant's
catalog has changed since the job last found nothing to do in it. With the
catalogs in PostgreSQL it opens each closed Store at every run.

## How much memory the server locks

The server locks every page it maps, so `LimitMEMLOCK` must cover all of
its memory, not only its keys: the program, each thread's stack (2 MiB),
the C library's memory arenas (up to 64 MiB each, counted in full whether
used or not), and each open tenant's Store. `LimitMEMLOCK=infinity`, as
[getting started](@/docs/getting-started.md) sets it, needs no sizing and
is what this page recommends. For a number, in KiB:

```text
40,960 + 1,092 + 2,048 x threads + 65,536 x arenas + 300 x open tenants
```

- **40,960:** the program, its libraries and its first allocations, for a
  release build; a debug build of the same code maps about 22 MiB more.
- **1,092:** the catalogs' page cache, which the server gives SQLite at
  start: 256 pages of 4,368 bytes each. SQLite takes pages from it before
  it asks for more memory.
- **threads:** the server's threads (`Threads:` in
  `/proc/<pid>/status`): at most `limits.workers`, plus
  `limits.blocking_threads` for disk and catalog work, plus 2, plus 10
  with S3 storage and 10 with a PostgreSQL catalog (each client's own 2
  workers and at most 8 blocking threads), and 2 with the
  [root key](@/docs/glossary.md#root-key) in a transit engine (its client's 1 worker and at most 1
  blocking thread). See
  [locked memory](@/docs/operations.md#locked-memory) for both keys and
  the limit they set.
- **arenas:** the C library's arenas past the main one. The server limits
  malloc to two arenas unless its environment sets `MALLOC_ARENA_MAX`, or
  `glibc.malloc.arena_max` in `GLIBC_TUNABLES`, so count 1; with a larger
  setting, count that number less one.
- **open tenants:** `max_open_tenants`, or every tenant without it.

Measured by hand on the machine above on 2026-11-27 (the result files
were not kept), `VmLck` at the end of a run,
with a build from before the server limited its arenas, so the rows with
`MALLOC_ARENA_MAX` not set show the C library's own limit:

| Tenants | `max_open_tenants` | `MALLOC_ARENA_MAX` | Threads | `VmLck` |
|---|---|---|---|---|
| 1 | none | 2 | 30 | 164,412 KiB |
| 1,000 | none | 2 | 29 | 402,428 KiB |
| 1,000 | 64 | 2 | 28 | 159,708 KiB |
| 1 | none | not set | 32 | 2,132,940 KiB (31 arenas) |
| 1,000 | 1 | not set | 28 | 1,862,348 KiB (27 arenas) |

Each open tenant added about 306 KiB: the difference between the first
two rows, less one thread's stack and the one arena only the first row
had, over 999 tenants; the formula's 300 is within the 25% that
[check it](#check-it) adds. [Locked memory](@/docs/operations.md#locked-memory)
gives another measurement, from servers of 100 and 300 tenants: 2.2 MiB
a thread and 0.36 MiB a tenant. Where the two sums differ, use the
larger. The run at a cap of 64 locked 159,708 KiB, under the
formula's 184,132 for its 28 threads and one arena; how much of that the
closed Stores left behind was not measured, so keep the formula's arena
term even where a run showed none.

## When a step fails

- **`vcon-server: configuration: key_wrap.max_open_tenants = 0: 1 to
  1000000 tenants' Stores may be open at once`:** the cap is out of range.
  Give a number from 1 to 1000000.
- **`vcon-server: configuration: key_wrap.idle_close_after = 0: a tenant's
  Store closes after 1 to 31536000 seconds unused`:** the idle bound is out
  of range. Give a number of seconds from 1 to 31536000 (a year).
- **`duplicate key`, pointing at `[key_wrap]`:** the configuration already
  has a `[key_wrap]` table. Put the two keys in that table in place of a
  second one.
- **`vcon-server: memory cannot be locked: …`:** the memory-lock limit is
  below what the server locks. Raise it as in
  [how much memory the server locks](#how-much-memory-the-server-locks), or
  set `LimitMEMLOCK=infinity`.
- **Requests slow down after the change:** the cap is below the number of
  active tenants, so most requests open a Store, and each open closes
  another. Raise `max_open_tenants` above the active tenants, or remove it
  and keep `idle_close_after` alone.
- **The check prints `over the bound`:** more threads or tenants are open
  than the formula's numbers allow for, or the environment allows more
  arenas. Compare `Threads` with `limits.workers` and
  `limits.blocking_threads`, check `MALLOC_ARENA_MAX` in the server's
  environment, and read the formula's terms again.

## Next

- [Limit each tenant's requests and storage](@/docs/tenant-limits.md).
- [Locked memory](@/docs/operations.md#locked-memory): every number that goes into the limit.
- [Scale](@/docs/scale.md): how much one server stores and answers.
