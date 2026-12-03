# A TLA+ model of the audit chain's checkpoints, anchor and restore

This directory holds a TLA+ model of how vcon-server detects that a tenant
catalog or `server.sqlite` was put back from an older copy, and the checks
TLC runs on it. It models the audit chain of branch `feat/audit-chain`:
its third commit ("3a"), the serve-side start check of "3b", and the
fixes TLC's findings led to (F1, F2, F3, F4 and F6; F5 is outside the
model). It covers the checkpoint job's tick, log appends, the commits,
the anchor-file append after the server checkpoint's commit, a crash at
any step, and a restore of one tenant catalog or of `server.sqlite` from
any older copy.

The commits are named by their place in the series, as the pull request
names them, not by hash, since a rebase changes every hash. Each is the
commit with this subject:

| Name | Commit subject |
| --- | --- |
| 3a | `feat(audit): signed checkpoints of every log, the server checkpoint and the start's refusal` |
| 3b | `feat(audit): the checkpoint job, its configuration, the start check and the checkpoint routes` |
| F1 | `fix(audit): write each anchor line after the last whole line` |
| F2 | `fix(audit): refuse a tenant the start cannot read until an open reads it` |
| F3 | `fix(audit): cover every log's newest checkpoint even while the logs are idle` |
| F4 | `fix(audit): compare the anchor line with server.sqlite's checkpoint of its n` |
| F5 | `fix(audit): sync the anchor file's directory after each line` |
| F6 | `fix(audit): a tenant ahead of the server checkpoint must still hold its covered checkpoint` |

Files:

- `AuditChain.tla`: the model, in PlusCal, with its TLA+ translation, the
  environment's actions (crash, restart, restore), the properties and the
  witnesses.
- `AuditChainTrace.tla`: the trace check, which asks TLC whether a sequence
  of events a test recorded is a behaviour of the model.
- `traces/*.jsonl`: event traces, one JSON object per line.
- `check.py`: runs every check below and says which expectation failed.

## What is modelled

Line numbers are those of commit 3a unless a line says "3b", which means
commit 3b. The `Fix*` constants switch on the fixes: all `TRUE` is the
code as written at F6, all `FALSE` is 3a.

| Model part | Code |
| --- | --- |
| A tenant catalog: its log and its checkpoints, each commit durable when it returns | `backend/local.rs:108-122` (group sync), `audit/tree.rs:171-260` (`checkpoint`) |
| `server.sqlite`: the admin log and the server checkpoints, `synchronous = FULL` | `catalog.rs:394`, `audit/server.rs:16-29` |
| Tick: the previous server checkpoint is read, then each tenant's checkpoint in a transaction of its own, then the admin log's | `tenants/checkpoint.rs:54-91` |
| A refused tenant keeps the previous server checkpoint's entry | `tenants.rs:1163-1166` (`store` answers `RolledBack`), `tenants/checkpoint.rs:256-259` (`note`) |
| A failed log checkpoint keeps the previous entry | `tenants/checkpoint.rs:256-259` |
| No server checkpoint when no log made one and one exists already | `tenants/checkpoint.rs:92-97` |
| The server checkpoint is numbered previous + 1 and committed | `tenants/checkpoint.rs:149-165`, `audit/server.rs:219-256` |
| Its line goes to the anchor file only after the commit returned; a failed write is logged and the tick goes on | `tenants/checkpoint.rs:98-108`, `272-279` (`append_line`) |
| Start: the anchor check first; anything but whole refuses the start | 3b `tenants/checkpoint.rs:239-246` (`audit_start`), 3b `serve.rs:305-318` |
| Start: each tenant the newest server checkpoint covers is compared with it; a tenant whose store or newest checkpoint cannot be read is skipped | `tenants/checkpoint.rs:170-199` (`audit_standing`), `205-210` (`refuse_rolled_back`) |
| A tenant's standing | `audit/server.rs:290-300` (`standing`) |
| The anchor's standing: only whole lines count, a cut last line is skipped | `audit/server.rs:307-333` (`anchor_standing`) |
| Crash: any step; the refused set and the tick's locals are lost | `tenants.rs:551` (`refused`, in memory) |
| Restore: while the process is down, one tenant catalog or `server.sqlite` from any state it had | the design's rollback threat: a whole older copy of a catalog or of `server.sqlite` put back |

A record, a checkpoint and a server checkpoint each get an id of their own in
the model; an id stands for a hash, so two checkpoints made at different
times never compare equal, as their payloads hold the time (`at`).

## Properties

| Property | Meaning | Code it checks |
| --- | --- | --- |
| `RolledBackNeverServed` | While the server serves, every tenant it does not refuse still holds every checkpoint of its log that a server checkpoint in `server.sqlite` covers | `audit_standing`, `refuse_rolled_back`, `standing`, the tick's held entries |
| `NoFalseRefusal` | Every refused tenant lacks such a checkpoint | the same |
| `CrashNeverLooksRolledBack` | With no restore, no crash or fault at any step refuses the start or a tenant | the order of the commits and the anchor append, `anchor_standing`'s cut-line rule |
| `AnchorCheckExact` | The anchor check answers behind exactly when the newest line written is past `server.sqlite`'s newest server checkpoint, and whole exactly when `server.sqlite` holds that line's server checkpoint | `anchor_standing` |
| `ServerRollbackNeverServed` | With an anchor file, a `server.sqlite` that lacks the server checkpoint of the newest line written is never served | `anchor_standing`, 3b `serve.rs:305-318` |
| `CoveredAfterCleanTick` | After a tick in which no log failed, every served tenant's newest checkpoint is covered by the newest server checkpoint | `tenants/checkpoint.rs:92-97`; the design's bound of one interval uncovered |

The witnesses `NeverRefusesATenant`, `NeverRefusesTheStart`,
`NeverTwoServerCheckpoints`, `NeverServesAfterARestore` and
`NeverAnAnchorLine` must each be violated: they show that the passing run
reaches a refused tenant, a refused start, two server checkpoints over
checkpointed tenants, serving after a restore, and an anchor file of two
lines.

## Bounds

Two tenants; at most 2 tenant records and 1 admin record appended, 2 stops
(a crash, a kill or a stop), 1 restore and 1 fault in one behaviour. The
faults are a torn anchor line (`write_all` stopped part way, by a crash or
an error), a lost anchor line (the open failed), a failed log checkpoint, a
failed server checkpoint commit and a tenant the start cannot read. The
checks of finding 4 and its fix use one tenant, 2 restores, 2 stops and 2
faults, since that finding needs two restores; so do the checks of finding
6. One more check runs the code as written with two tenants, two restores
and the base bounds otherwise. Ticks are unbounded: a tick with nothing to
do returns to a state already seen.

## Results (TLC 2.19 of tla2tools 1.7.4, `-workers 2`, 2026-12-01)

The code as written (F6, every fix in) holds every property:

- base bounds: 2,914,754 distinct states (4,295,926 generated), depth 74,
  33 s;
- one tenant, two restores: 84,181 distinct states, depth 60;
- two tenants, two restores: 13,252,810 distinct states (18,901,271
  generated), depth 76, 142 s.

Each witness is violated (each reached within depth 28), so the run does
not pass because nothing happens. Each planted bug, in a copy of the model
with the code as written, breaks the property named:

| Planted bug | Property TLC reports violated |
| --- | --- |
| The anchor line written before the server checkpoint's commit | `CrashNeverLooksRolledBack` |
| A tenant one checkpoint behind read as whole | `RolledBackNeverServed` |
| A tenant ahead of the server checkpoint read as different | `NoFalseRefusal`, and `CrashNeverLooksRolledBack` |
| The anchor's behind test off by one | `AnchorCheckExact` |
| An anchor line past `server.sqlite` read as whole | `ServerRollbackNeverServed` |
| A refused tenant's entry replaced by its own newest checkpoint | `RolledBackNeverServed` |
| No server checkpoint once one exists | `CoveredAfterCleanTick` |

3a kept `NoFalseRefusal`, `CrashNeverLooksRolledBack` and
`ServerRollbackNeverServed` under every fault but a torn anchor line
(1,873,451 distinct states, depth 68). The ordering the design asks for,
nothing leaves the process before the commit returned, is sound: the model
with the anchor line written before the commit fails at once. TLC found
four faults in 3a, each closed by its fix alone; each fix is now in the
code (commit named after each), and the `3a-*` checks keep each finding as
a check:

1. **A torn anchor line spoils the next line.** `append_line` appends to the
   file as it is, so after a crash or a write error part way through a line,
   the next tick's line is written onto the cut one and the two read as one
   whole line. `anchor_standing` then reads the cut line's start:
   - When the cut fell in `audit_checkpoint n=` or its number, the line does
     not parse and the start is refused as "differs" on a store that was
     never restored (`CrashNeverLooksRolledBack`, `AnchorCheckExact`).
     Shortest example: two ticks, the second's line cut after a few bytes,
     the third tick's line appended, a restart. Running the exact text of
     `anchor_standing` (`audit/server.rs:302-333`) on such files answered
     `Differs` for a cut inside `n=`, inside `audit_checkpoint` and for zero
     bytes before the next line.
   - When the cut fell after the number, the line reads as the cut line's
     n, which is older than the line written after it. A `server.sqlite` put
     back to a copy that lacks the newer server checkpoint is then served
     (`ServerRollbackNeverServed`): ticks 1 and 3 reach the anchor, line 1 is
     cut after its number, the crash comes before line 2, and line 3 is
     joined to line 1's fragment; `server.sqlite` restored to its state
     after tick 2 reads as ahead of n=1.
   - Fix (modelled as `FixTornTail`): before it appends, `append_line` cuts
     the file back to just after its last newline (`set_len`), then appends
     and syncs. A crash then leaves at most one cut line, the last, which the
     reader already skips. In the code: F1 (`append_line` and
     `whole_len`).
2. **A tenant the start cannot read is served.** `audit_standing` skips a
   tenant whose store does not open or whose newest checkpoint cannot be
   read (`tenants/checkpoint.rs:187-192`), so it is not refused; when the
   next open succeeds, its requests are served from the older copy, and the
   next tick covers that copy's checkpoint, which hides the restore. The
   example: a tenant catalog restored to an older copy, and its open fails
   once at the start. Fix (`FixUnreadable`): such a tenant is kept as not
   yet checked, refused until a later open checks it, and the tick leaves
   its entry as it is. In the code: F2 (`Standing::Unchecked`,
   `audit_refusal`, called first by `Tenants::store`).
3. **A checkpoint the crash left uncovered stays uncovered while the logs
   are idle.** A tick makes no server checkpoint when no log made a
   checkpoint and one exists (`tenants/checkpoint.rs:92-94`). After a crash
   between a tenant's checkpoint commit and the server checkpoint's commit,
   or a failed server checkpoint commit, the next ticks find every log idle
   and write nothing, so the tenant's newest checkpoint is covered by no
   server checkpoint until some log gets a new record. A restore of that
   tenant to the copy before it is not seen. The design bounds what goes
   unseen to one `checkpoint_interval`. Fix (`FixIdleCover`): a tick writes
   a server checkpoint when what it would cover differs from what the
   previous one covers. In the code: F3 (`covers_the_same`).
4. **The anchor check compares numbers only when `server.sqlite` is
   ahead.** When `server.sqlite`'s newest server checkpoint has a larger n
   than the anchor's newest line, it is whole (`audit/server.rs:326-328`)
   without asking whether the line's server checkpoint is in it. The
   example: line 1 is lost (the open failed) and the crash comes before line
   2; `server.sqlite` is restored to its empty copy, which the empty anchor
   file accepts, and a new server checkpoint 1 is made and its line written;
   then `server.sqlite` is restored to the copy that held the first
   checkpoints 1 and 2. It reads as ahead and is served without the newer
   checkpoint 1. Fix (`FixAnchorChain`): look up the server checkpoint with
   the line's n in `server.sqlite` and answer "differs" when its line is not
   the anchor's. In the code: F4 (`anchor_standing`'s third
   argument, `RegistryTx::server_checkpoint_at`).

TLC then found a fifth fault, with two restores, on the code with the
first four fixes (F4). It is named finding 6 (F5 is the anchor
directory's sync, which the model does not cover), and the
`f4-two-restores` check keeps it:

6. **A tenant's standing compares numbers only when the tenant is ahead.**
   `server::standing` (`audit/server.rs:307-317` at F4) answers
   whole for a tenant whose newest checkpoint has a larger n than its entry
   in the newest server checkpoint, without asking whether the tenant still
   holds that entry's checkpoint. This is finding 4's fault, for a tenant
   catalog. The example, one tenant: two records and a checkpoint at n=2
   are committed, and the crash comes before the server checkpoint covers
   it. The tenant catalog is restored to its copy with one record and no
   checkpoint; that restore is not seen, since no server checkpoint covered
   n=2. The server serves; a tick makes a checkpoint at n=1 and a server
   checkpoint covering it. After a crash, the catalog is restored to the
   copy holding the first checkpoint at n=2. It reads as ahead of n=1 and
   is served without the checkpoint at n=1. This run had no record left to
   append between the two restores; one written there would be lost the
   same way. Fix (`FixTenantChain`): when the tenant is
   ahead, look up its checkpoint with the entry's n and answer "differs"
   when its hash is not the entry's. In the code: F6
   (`standing`'s third argument, `CatalogTx::checkpoint_hash_at`, read in
   one snapshot with the newest checkpoint by
   `Store::checkpoint_and_hash_at`).

The trace checks pass on the code as written: the two traces of real tests
are behaviours of the model (68 and 63 distinct states), and the wrong
trace is not.

| Check | Result | Distinct states | Depth |
| --- | --- | --- | --- |
| `code-as-written` | pass | 2,914,754 | 74 |
| `code-as-written-two-restores` | pass | 84,181 | 60 |
| `code-as-written-two-restores-two-tenants` | pass | 13,252,810 | 76 |
| `f4-two-restores` | `RolledBackNeverServed` violated (finding 6) | 35,305 | 35 |
| `3a-kept` | pass | 1,873,451 | 68 |
| `3a-torn-anchor` | `CrashNeverLooksRolledBack` violated | 106,589 | 30 |
| `3a-torn-anchor-exact` | `AnchorCheckExact` violated | 116,138 | 30 |
| `3a-torn-anchor-missed` | `ServerRollbackNeverServed` violated | 1,392,508 | 53 |
| `3a-unreadable` | `RolledBackNeverServed` violated | 51,711 | 26 |
| `3a-idle-cover` | `CoveredAfterCleanTick` violated | 112,936 | 35 |
| `3a-anchor-fork` | `AnchorCheckExact` violated | 30,901 | 44 |
| `fix-torn-alone` | pass | 1,469,088 | 68 |
| `fix-unreadable-alone` | pass | 1,185,504 | 68 |
| `fix-idle-alone` | pass | 449,806 | 67 |
| `fix-anchor-chain-alone` | pass | 37,641 | 60 |

A violated check stops at its first counterexample; with two workers the
state count at that point varies a little from run to run.

## What the model does not catch

- Records after a tenant's newest checkpoint that a server checkpoint
  covers. A copy taken after that checkpoint looks whole; the design states
  this (at most `checkpoint_interval` of records).
- A restore of `server.sqlite` with no anchor file, or one whose lost server
  checkpoints never reached the anchor file (a crash between the commit and
  the append): nothing outside holds them.
- A restore of the anchor file itself, its loss, or its deletion: a file
  that does not exist reads as whole (`tenants/checkpoint.rs:222-226` at
  3a). The model does not model directory entries. In 3a the file's
  directory entry was not synced after its creation, so a power cut right
  after the first line could lose the file; since F5
  `append_line` syncs the file's directory after every line, and a failed
  sync is an error the tick logs and the next line tries again.
- Bytes a crash leaves that are not a prefix of the line (garbage after a
  power cut). Zero bytes are a case of "cut before the n ended" in the model;
  bytes that are not UTF-8 make `read_to_string` fail, which refuses the
  start with an error the model does not name.
- A restore while the server runs, several servers on one PostgreSQL
  database (3c's checkpoint lease), the closes of counted records, the
  signatures and the Merkle proofs: the model treats a checkpoint's hash as
  an opaque id.
- The admin log's own standing: it lives in `server.sqlite`, so a restore
  moves it with the server checkpoints, and the start does not check it.

## Running it

The tools are a Java 11 or later runtime and `tla2tools.jar` from TLA+
v1.7.4. Checked on 2026-11-30:

| File | Source | sha256 |
| --- | --- | --- |
| `tla2tools.jar` | https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar (the release notes publish sha1 `bee4a54f3ee3d4afc347c3240ec2d9e93b075104`, which it matches) | `936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88` |
| The Temurin 21 JRE archive for Linux on aarch64 (version 21.0.13, update 1, build 2) | Adoptium: the `binary.package.link` that `https://api.adoptium.net/v3/assets/latest/21/hotspot?architecture=aarch64&image_type=jre&os=linux&vendor=eclipse` answered on 2026-11-30, with this sha256 as its `checksum`; a later JRE answers with another hash | `52bc58323d9266538a6361a3cf8365fc1186dd9510d7f33f623681c4aabb7e72` |

Put `tla2tools.jar` in a directory, and the JRE unpacked as `jre/` beside
it (or `java` on `PATH`), then from the repository root:

```sh
python3 -I docs/formal/check.py --tools <that directory>
```

It checks that the TLA+ in `AuditChain.tla` is the translation of its
PlusCal, then runs TLC (`-workers 2`) once per check, each in a temporary
directory of its own, and exits 1 when any check's result is not the one
expected. `--list` names the checks, `--only <name>` runs one (it may be
given more than once). After a change to the PlusCal, translate it with
`java -cp tla2tools.jar pcal.trans -nocfg AuditChain.tla` in this directory
and delete the `AuditChain.old` it leaves.

## Trace check

`AuditChainTrace.tla` asks TLC for a behaviour of the model whose observable
steps are a recorded trace's events, in order. Steps no test can see (the
tick's labels, the start's checks before it ends, a restart) may fall
between two events. A trace the model allows makes TLC report
`TraceNotDone` violated (it reached the trace's end); a trace it does not
allow passes. `check.py` writes the trace into a `TraceData` module.

The tests write the traces themselves. `crates/vcon-server/src/tenants/trace.rs`
is a recorder that `tenants.rs` declares under `#[cfg(test)]`: a normal
build holds no recorder and no call to it, and a call outside
`#[cfg(test)]` would not compile there.
`trace_tests::production_code_reaches_the_recorder_only_under_cfg_test`
also holds every call in production code to a `#[cfg(test)]` line above it.

- The code reports the steps it takes, each after its commit or sync has
  returned:
  - in `tenants/checkpoint.rs`: a tenant's checkpoint (`cp`), the admin
    log's (`admin_cp`), the server checkpoint (`server_cp`), the anchor
    line (`anchor`);
  - the start's tenant check (`start`, with the tenants it refused and those
    it could not read), and an anchor check that refuses the start
    (`start_refused`).
- The tests report what the environment does (`tenants/checkpoint_tests.rs`):
  - `made` reports a tenant's name and its admin record (`admin`), and
    `record` a tenant record (`append`);
  - `roll_back` and the others report a copy (`trace::copied`), a stop
    (`stop`) and the restores (`restore_tenant`, `restore_server`).
- A test wrapped in `trace::traced(name, body)` records its own thread
  only. It compares its trace with `traces/<name>.jsonl` and fails on the
  first line that differs. With `AUDIT_TLA_TRACES=1` it writes the file
  instead; check the new trace with `check.py` before committing it.
- `check.py` runs every file in `traces/`. Its bounds for a trace are just
  what the trace does: its tenants, appends, admin records, stops and
  restores, and the anchor on when the trace writes or reads one. A trace
  named `wrong-*` is written by hand and must be refused:
  - `wrong-tenant-behind-served.jsonl` is
    `a_tenant_behind_the_server_checkpoint_is_refused` with the tenant
    served instead of refused;
  - `wrong-anchor-before-server-checkpoint.jsonl` is
    `the_anchor_file_keeps_each_line_in_order` with the second anchor line
    written before its server checkpoint's commit.

Events, one JSON object per line: `start` (`refused`, `unchecked`: tenant
names), `start_refused` (`result`: `behind` or `differs`), `append` (`t`),
`admin`, `cp` (`t`), `admin_cp`, `server_cp` (`n`), `anchor`, `stop`,
`restore_tenant` (`t`, `log`, `cps`: how many appends and checkpoints the
copy holds), `restore_server` (`scps`). Tenants are named `t1`, `t2` in the
order of their names, the order `Tenants::ids()` lists them in and the
code's ticks take them; `AuditChainTrace.tla` assumes the model's `TOrder`
is that order.

The traced tests are the start's checks, the refusals and the anchor tests
whose steps are all in the model. A test is not traced when it does
something the model has no action for: an anchor file or a checkpoint row
edited by hand, a store that fails to open, a checkpoint made outside a
tick (`checkpoint_alone`), or a second start check with no stop between.

## A CI job for it (proposed, not in `.github/` yet)

A job in `ci.yml`, run when `docs/formal/` or the files it models change.
The `pinned-download` action and `scripts/fetch-pinned.sh` are this
repository's rule for every pinned download. The job uses the runner's
own Java 21: the `ubuntu-24.04` image's readme (actions/runner-images,
`images/ubuntu/Ubuntu2404-Readme.md`, image version 20261122.23.1, read on
2026-11-30) lists Java 21.0.13+2 as `JAVA_HOME_21_X64`. Java 17 is that
image's default `java`, so the job names Java 21 by its variable.

```yaml
  tla:
    name: TLA+ model of the audit chain
    timeout-minutes: 30
    runs-on: ubuntu-24.04
    env:
      TLA_VERSION: 1.7.4
      TLA_SHA256: 936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7
        with:
          persist-credentials: false
      - name: Get the pinned tla2tools.jar
        id: tla
        uses: ./.github/actions/pinned-download
        with:
          name: tla2tools
          version: ${{ env.TLA_VERSION }}
          sha256: ${{ env.TLA_SHA256 }}
          url: https://github.com/tlaplus/tlaplus/releases/download/v${{ env.TLA_VERSION }}/tla2tools.jar
          file: tla2tools.jar
      - name: Check the model
        env:
          JAR: ${{ steps.tla.outputs.path }}
        run: |
          set -euo pipefail
          tools="$RUNNER_TEMP/tla"
          mkdir -p "$tools/jre/bin"
          cp "$JAR" "$tools/tla2tools.jar"
          ln -s "$JAVA_HOME_21_X64/bin/java" "$tools/jre/bin/java"
          python3 -I docs/formal/check.py --tools "$tools"
```
