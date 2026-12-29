+++
title = "Operations"
description = "Looking after a server that runs: what to look at once a week, its log, health checks, stopping, keys that end, backups, and how it uses the disk and the memory."
weight = 57

[extra]
group = "concepts"
+++

The server runs. Most days it needs nothing from you. These are the few things that go wrong slowly, and how to
see each one in time. Once a week, look at these, or better, let your monitoring do it:

| Look at | How | Act when |
|---|---|---|
| Does it answer? | `GET /health` with the monitor's key ([health checks](#health-checks)) | the answer is not `200` |
| The disk | `df -h /var/lib/vcon-server` | it could be full before your next look. On a full disk nothing more is stored |
| The last backup | `ls -lt /backup/vcon-server`, and `systemctl list-timers` for the [nightly job](@/docs/backup-and-restore.md#back-up-every-night) | the newest copy is older than it should be |
| Keys that end soon | `vcon_keys_expiring_soon` on `GET /metrics`, or `a key expires soon` in the log | it is above 0: [replace the key](@/docs/rotate-keys.md#replace-a-key-without-a-gap) |
| The certificate | `openssl x509 -enddate -noout -in /etc/vcon-server/cert.pem` | it ends within a month, and nothing renews it |
| The log | `journalctl -u vcon-server --since -7d`, and look for ` WARN ` and ` ERROR ` | a line is there that you do not know: [logs](#logs) says what they mean |
| The purge sweep | `failed=` in the `purge sweep` lines of the log | it stays above 0 ([the purge sweep](#the-purge-sweep)) |
| Key rotation | `key rotation overdue` in the log | it is there: [rotate the keys](@/docs/rotate-keys.md#rotate-the-tenant-key-and-the-master-key) |
| New releases | the [releases](https://github.com/NormB/vcon-server/releases) | one repairs something that you use: [upgrade](@/docs/upgrading.md) |

Three warnings come with every start of a new server, and each says how to end it: on recording law, on
`live_retention`, and on `audit.anchor.file`.

This page explains how the server behaves. The steps, with commands, are in the guides that it links.

## Health checks

`GET /health` with any valid key answers `200` while `server.sqlite` answers,
and `503` otherwise. Give the monitor an [operator key](@/docs/glossary.md#operator-key) with only the
`metrics` [scope](@/docs/glossary.md#scope) (`key create --operator --scope metrics`), as
[getting started](@/docs/getting-started.md#make-the-first-tenant-and-its-keys)
does: it reaches no tenant's vCons and no admin route, and the same key can
scrape `GET /metrics`. Health requests are counted in the audit log once
per minute per key and status, not one record each.

## Logs

Structured lines on standard error, so systemd's journal or any collector can
take them:

- `serving` with the address it listens on once it listens; with port 0 in
  `listen`, this names the port the system chose. It comes before the line
  of any background job (the purge sweep, the pack run, the key rotation
  warning), which starts only after it, so a script that waits for one of
  those lines finds `serving` above it;
- one `request` line per request: `request_id`, `method`, `route` (the route
  template, never the path), `status`, `duration_ms`;
- `purge sweep` lines (see [the purge sweep](#the-purge-sweep));
- `start-up recovery removed objects that no catalog row names`, with
  `removed`, the number of objects removed, when a tenant's start-up
  recovery removed any (a crash's leftovers; see [stopping](#stopping)):

  ```text
  2026-11-06T03:25:31.882438Z  INFO vcon_server::store: start-up recovery removed objects that no catalog row names removed=2
  ```

- `a stored version's object could not be read`, a `WARN` line with the
  failure's `kind` and, for a file, `os_error`, the system's error number,
  when a read's object file or S3 object could not be read for a reason
  other than its absence; the request answers
  [internal](@/problems/internal.md). The line holds no text of the error,
  since a service's message may name the object:

  ```text
  2026-11-06T04:36:06.578959Z  WARN vcon_server::store: a stored version's object could not be read kind=permission denied
  ```

- `a version's object could not be written`, when a store,
  a replace or an erasure could not write its file or S3 object: a `WARN`
  line with `kind` and `os_error` as above, or an `ERROR` line that says the
  tenant's directory takes no more files
  ([directory full](@/docs/troubleshooting.md#directory-full));
- a `WARN` line, at start and then daily, while key rotation is overdue,
  with counts only: `tenants_with_purges`, the tenants with purges since
  their key was last rotated; `purges`, those purges; and `removals`, the
  tenants removed since the master key was last rotated. It is overdue
  when the oldest of those is older than `rotation_warn`
  ([configuration](@/docs/configuration.md)). [Key rotation](#key-rotation)
  ends it:

  ```text
  2026-11-06T03:25:00.132913Z  WARN vcon_server::serve: key rotation overdue: purged vCons and removed tenants stay readable on old copies until it tenants_with_purges=1 purges=1 removals=0
  ```

  When the backlog cannot be read, the line is
  `WARN vcon_server::serve: the key rotation backlog could not be read`;
  run `vcon-server check` with the server stopped to see why;
- a `WARN` line from `vcon_server::recording_law` at each start, after
  `serving`, until the configuration sets `recording_law.acknowledged`: you
  are responsible for determining that storing your conversations is
  lawful. [Configuration](@/docs/configuration.md#recording-law) shows the
  line and the setting that ends it, which does not make a recording
  lawful;
- a `WARN` line from `vcon_server::plain_http` at each start,
  before anything is sent, for each service the server reaches over plain
  HTTP: one whose table sets `allow_http = true`, and the AWS role's
  credentials when `storage.s3` has no `access_key_id`
  ([security](@/docs/security.md#on-the-wire)). `export parquet` to an
  `s3://` target prints the same for `export.s3`;
- since 0.7.4, a `WARN` line from `vcon_server::audit::server` at each start,
  after `serving`, until `audit.anchor.file` is set: with it a start tells an
  older registry from the newest one
  ([the data directory](#the-data-directory));
- a `WARN` line from `vcon_server::holds` when a tenant's
  catalog was held for a second or longer (see
  [who holds a catalog](#who-holds-a-catalog));
- `stopped` after SIGTERM or SIGINT.

A server started, asked for its health with no key, and stopped (the
recording-law warning is shortened here):

```text
2026-10-25T15:44:58.370371Z  INFO vcon_server::serve: serving listen=127.0.0.1:18443
2026-10-25T15:44:58.370402Z  WARN vcon_server::recording_law: recording conversations and keeping them is regulated: … set recording_law.acknowledged = true in the configuration, which records that you have read it and does not make a recording lawful
2026-10-25T15:44:58.372109Z  INFO vcon_server::serve: purge sweep purged=0 <the other counts>
2026-10-25T15:45:00.310211Z  INFO vcon_server::tls: the first TLS connection since the start to agree on this key-exchange group group=X25519MLKEM768
2026-10-25T15:45:00.315964Z  INFO vcon_server::api: request request_id=15280239425010719166 method=GET route=/health status=401 duration_ms=5
2026-10-25T15:45:00.372646Z  INFO vcon_server::serve: stopped
```

No line holds a uuid, a token or any content. A tenant id appears on a
few lines only: the key-expiry warning, the `INFO` lines that
say an [encrypted vCon](@/docs/glossary.md#encrypted-vcon) was stored unchecked, shown only by its form or
passed over by a search, the `ERROR` line of a tenant's catalog that did
not sync as it closed, and `DEBUG` lines. Who did what is in
the [audit logs](@/docs/audit-logs.md), inside the encrypted catalogs.

### Who holds a catalog

With the catalogs in the data directory, each tenant's catalog
has one connection, and every request of the tenant waits for it. One that is
held for a second or longer is logged when it is let go:

```text
2026-12-22T06:10:12.301442Z  WARN vcon_server::holds: a tenant catalog's connection was held for long: the tenant's other requests waited job="recovery" class="read" held_ms=1840 commit_ms=0 waited_ms=3
```

- `job` is whose work it was: `request` (a request or a command),
  `purge sweep`, `recovery` (a tenant's start-up recovery, which each sweep
  repeats), `pack run`, `audit checkpoint` or `rotation warning`;
- `class` is `read`, `write`, `WAL checkpoint` or `copy` (a backup or an
  export);
- `held_ms` is the whole hold, `commit_ms` the part of it in COMMIT, and
  `waited_ms` how long this work itself waited for the connection.

No request waits for ever. One that has not got its tenant's catalog 30
seconds after the server began to work on it is answered 503
[`unavailable`](@/problems/unavailable.md) with `Retry-After: 10`, and
nothing is stored; the client sends it again. Since 0.7.4 an erasure of a party
can wait so long twice, before it reads the vCon and before it writes it. The 30
seconds bound the wait for other work, not the disk: a disk that does not answer still holds the
request that writes to it. The server's own work over a whole tenant (the
recovery and the purge of each sweep, and the look for counted audit records
to close) reads 4,096 rows at a time and lets requests in between.

To see where the time goes when no hold is that long, set
`log.catalog_holds = true` and restart the server. Once a minute it then
logs one line for each job and class that took any time, over all tenants:

```text
2026-12-22T06:11:00.120310Z  INFO vcon_server::holds: tenant catalogs' connections seconds=60 job="request" class="write" times=15630 took_ms=21400 longest_ms=41 waited_ms=98210
```

`commit` is a class of its own here, apart from its transaction's `write`,
and two classes hold no connection: `object write`, an object file written
and synced, and `WAL sync`, the sync that a commit waits for. `took_ms` is
the sum of the times, `longest_ms` the longest one. Work that outlasts the
minute is in the lines logged when it ends, and `seconds` says how long
those cover. The lines name no tenant.

### When the log's reader goes away

A line that cannot be written is dropped, and the server goes on serving: a
reader that closed standard error (a `vcon-server serve 2>&1 | tee` whose
`tee` ended, a log collector that restarted) loses the lines written while
it was gone. A command refused with its standard error closed still exits
with status 1.

A reader that stays open but stops reading (a paused pager, a collector
that hangs) does not stop the server either. No request writes to standard
error itself: each line goes on a queue of at most 1 MiB, and one thread of
the server writes the queue out. While the pipe is full the queue fills, and
a line that finds the queue full is dropped. When the reader reads again,
it gets the lines that waited, then one line in place of those dropped:

```text
vcon-server: 1830 log lines dropped: standard error was full
```

At exit, the server and the commands wait at most 2 seconds for their last
lines to be written, so a reader that does not read cannot hold the exit.

Only the log depends on standard error. The audit records are written with
the change they record, in the catalogs, and a dropped log line takes none
of them with it.

## Stopping

SIGTERM or SIGINT stops the server, which logs `stopped` and exits.
Under systemd, `systemctl stop vcon-server` sends it. Without systemd, use
[`vcon-server stop`](@/docs/command-line.md#serving): it sends the signal
to the server of one data directory only and waits until that server has
exited. A command such as `pkill -x vcon-server` would also signal every
other `vcon-server` on the host, one in a container included, because the
host sees the processes of its containers.

It first stops taking requests. A purge sweep or pack run that is going
when the signal comes finishes the item it is on and starts no other;
the server waits for it, and only then releases the data directory, so
no next server or command can start while that work still writes. The
stop logs `stopping: waiting for a background job's run to end`, with
the job's name, and logs a warning each 30 seconds it goes on waiting.

An item is one version's purge, one pack file's rewrite after a purge,
one object read into a pack file, one packed object's removal, or one
date's merge of small pack files. Each leaves nothing half done: a
version not yet purged waits whole for the next sweep, a pack file whose
objects were not all read is not written, and an object or a rewrite left
over is finished by start-up recovery or the next run. After the stop the
pack run still writes the manifest of the files it recorded. A purge
sweep's last step, the checkpoint of the tenant's write-ahead log, is tried
once; if a reader holds the log, the stop ends the wait and the checkpoint
is left for the next purge or start
([what erasure means on disk](@/docs/retention-and-holds.md#what-erasure-means-on-disk)).

So a stop waits for one item and not for a tenant's whole backlog. In one
measurement, with 5,000 deleted vCons in one tenant, a purge that was asked
to stop had returned after 11 ms, and a pack run after 5 ms. With S3, an item that puts
a pack file (up to 128 MiB) takes as long as that upload.

systemd kills a unit that has not stopped after `TimeoutStopSec` (90
seconds by default); the unit in [getting started](@/docs/getting-started.md#start-it-with-systemd)
sets 10 minutes, for a pack file's upload to a slow bucket. `docker stop -t`
sets how many seconds Docker waits. A kill in the middle of an item is a
crash, and start-up recovery handles it as it handles any other crash, so
raise the timeout only to let a stop finish its work.

Every write is crash-safe, so a kill or a power cut loses at most the requests
not yet answered; start-up recovery removes what they left.
[Durability](@/docs/durability.md) says why, and how to run the crash test.

## Key expiry

An access key expires 90 days after it is made unless `key create` was
given `--expires-days <n>` (1 to 365) or `--no-expiry`. From its
`expires_at` on, every request with it is refused with `401`
[`key-expired`](@/problems/key-expired.md): a producer whose key expires
stops storing. That includes the keys of
[getting started](@/docs/getting-started.md#make-the-first-tenant-and-its-keys), the
operator key and the monitor's.

The server warns from a set number of days before a key's expiry, in two ways, until the key expires or is
revoked. The number is `keys.expiry_warning_days` in `[keys]`, from 1 to 365 days, 31 by
default (see [configuration](@/docs/configuration.md#keys)):

```toml
[keys]
expiry_warning_days = 45
```

The two ways:

- At its start and then once a day it logs one warning line for each such
  key, with the key's id, its tenant (empty for an operator key) and the
  expiry, never its label:

  ```text
  WARN vcon_server::serve: a key expires soon: make its replacement and give it to whoever uses this one; from its expiry on, requests with it are refused with key-expired key=<key id> tenant=<tenant id> expires_at=<time>
  ```

- `GET /metrics` gives their number, `vcon_keys_expiring_soon`, so an alert can fire on it.

`key list` names them as well, with each key's `expires_at`.

To replace a key, make a new one with the same tenant and scopes, give it to
whoever uses the old one, then revoke the old one.
[Replace a key without a gap](@/docs/rotate-keys.md#replace-a-key-without-a-gap)
shows the steps, and how to list the keys that expire within the warning
period. A key cannot be extended: its expiry is fixed when it is made.

## Key rotation

A purge erases a version from the live system, but a copy made earlier (an
old disk, freed blocks, a backup) still holds its sealed file and wrapped
key. Rotation makes those copies unreadable, by destroying the keys that
open them. Run the `vcon-server` commands as the service account, with the
server stopped.

The steps, with every command and what it prints, are on
[revoke and rotate keys](@/docs/rotate-keys.md#rotate-the-tenant-key-and-the-master-key):
stop the server; rotate the key of each tenant that `check` lists with
purges since its key was last rotated; make a new master key file and
rotate the master key to it; point `master_key` in the configuration at the
new file and check that everything opens under it; back up the new master
key and the data directory, and prove that new backup by a restore and
`check`; start the server; and, only once each step before has succeeded,
retire the old master key. **Destroying it ends every backup made before
the rotation.** Keep it, in a storage of its own, until the last backup made
under it has expired and is destroyed, then destroy every copy of it.
Destroy it earlier only on purpose, to make those backups, and the data
purged before the rotation, unreadable
([what each choice costs](@/docs/rotate-keys.md#what-becomes-of-the-old-master-key)).
A step that failed and was not noticed must never lead to the destroy step:
until `rekey master` succeeds, the old key is the only one that opens the
data.

Once every copy of the old master key is destroyed, the data purged before
the rotation cannot be read from any copy taken before it. A step that
stops part way is finished by running it again.

A key also needs rotating when it nears its wrap limit. A tenant key or
the master key that has wrapped 2^31 keys (2,147,483,648), half the 2^32
NIST SP 800-38D allows, is warned about three ways: the server logs one
warning line when the count crosses 2^31, naming the key's id and the
command that rotates it; `check` lists it as a problem (the tenant's
line for a tenant key, `master_key_problem` in the summary for the
master key); and `GET /metrics` gives each count
(`vcon_tenant_key_wraps`, `vcon_master_key_wraps`) and the number of keys
past the warning (`vcon_keys_past_wrap_warning`), so an alert can fire
on it. At 2^32 the key's writes are refused, with
[`limit-reached`](@/problems/limit-reached.md) or
[`master-key-limit`](@/problems/master-key-limit.md), until it is rotated
with `rekey tenant` or `rekey master`. The count includes the wraps a
server reserves ahead, 64 at a time.

## Back up and restore

A backup is two things, kept in different places. With the
[root key in OpenBao or Vault](@/docs/openbao-transit.md) the second is the
service's key, which the service's own backup holds:

| What | Where | Changes |
|---|---|---|
| The data directory | `data_dir`, such as `/var/lib/vcon-server` | with every request |
| The master key file | `master_key`, such as `/etc/vcon-server/master.key` | only at a [key rotation](#key-rotation) |

Data without its master key is unreadable. Kept apart, the copies of an old
master key can be destroyed at a rotation while the data backups stay where
they are, and those backups become unreadable. A backup that holds both
opens everything it holds until it is destroyed.

### Back up the master key

Back it up when it is made and after each rotation. Copy the file to storage
that does not hold the data backups, and label the copy with the key's id,
the first 16 hexadecimal digits of its SHA-256. Keep a list of every copy,
so that each one can be found and destroyed after a rotation, once no data
backup needs it.
[Back up and restore](@/docs/backup-and-restore.md#back-up-the-master-key)
has the commands.

### Back up the data directory

`backup` writes a copy of the data directory to a new directory while the
server runs, as the service account, and prints one line with the numbers
of tenants, tries and versions, the key the copy needs and the files it did
not copy (`not_copied`).
[Back up and restore](@/docs/backup-and-restore.md#back-up-the-data-directory)
has the commands and what they print.

It copies `server.sqlite`, then each tenant's catalog, with SQLite's online
backup API, so each copy is its catalog as one commit left it; then it copies
every object file a copied catalog names. Requests and the purge sweep go on
meanwhile. Tenants are copied one after another, each as it was when its
catalog was copied. A version purged, or a tenant removed, while it is being
copied makes `backup` copy that part again; after 5 tries it exits 1 with
`tenants were removed or versions purged during each try; try again`. Every
directory it writes is mode `0700` and every file `0600`, whatever the
umask it runs under, and every file is synced before it exits 0. The admin log records each run as
`backup`, with its outcome. The copy holds nothing readable without the
master key, and it does not hold the master key: store it away from the
master key's copies.

With the root key in OpenBao or Vault, the copy holds `registry.key`, the
root as `server.sqlite` in the same copy is under. A copy made
with release 0.6.2, 0.6.3 or 0.6.4 lacks it: [repair it](@/docs/openbao-transit.md#repair-a-backup-made-by-0-6-2-to-0-6-4).

`backup` opens the copy before it exits 0: the root key, asked
of the service again when it holds the root, the registry, and every
tenant's catalog. A copy that does not open is removed, and `backup` exits
1 and names what did not open.

It leaves out on purpose: `lock` and `lock.commands`, which the server and
the commands make; `storage.claim`, so that a restored copy never takes the
bucket from the running server; `instance.id`, which a server makes again;
the `-wal` and `-shm` files, whose content is in the copied catalogs;
`backup-scratch`, where a sealed backup prepares its copies of the catalogs
(since 0.7.0); and the files of a `rekey master` or `catalog move` that stopped part way
(`registry.key.next`, `server.sqlite.rekey`, `storage.claim.moving`,
`storage.claim.moved`). Any other file in the data directory is named in
`not_copied`.

### Seal a backup

A plain backup opens for whoever has it and the master key, or the right to
use the transit key. Since 0.7.0 `backup` can seal it to one or more
custodians, whose private keys are never on the server, and sign it, so that
a change, a missing part or an older backup in place of a newer one is
found: [seal backups to a custodian](@/docs/sealed-backups.md). A plain
backup prints a warning; `backup.require_sealed = true` refuses it. From 1.0
on, a plain backup is refused unless `require_sealed = false` is written
([announced](@/docs/stability.md#changes-announced)).

### Or copy it with the server stopped

With the server stopped, the data directory can be copied with `tar`, while
`flock` holds its two lock files so that no server or command starts during
the copy. A server that stopped cleanly leaves no `-wal` file; the archive
holds `server.sqlite`, `lock`, `lock.commands`, `tenants/` and, with the
root key in OpenBao or Vault, `registry.key`; nothing in it is readable
without the master key, or the service's.
[Back up and restore](@/docs/backup-and-restore.md#copy-it-with-the-server-stopped)
has the commands.

Do not copy a running server's files with `tar` or `cp`. Each file is read
at a different moment, and a catalog copied in the middle of a transaction
"might contain some old and some new content, and thus be corrupt"
([SQLite](https://www.sqlite.org/howtocorrupt.html#_backup_or_restore_while_a_transaction_is_active)).
`backup` reads them consistently.

### Or take a filesystem snapshot

To back up while the server runs without `backup`, take an atomic snapshot of the filesystem
that holds the data directory (LVM, ZFS, btrfs). A snapshot holds what a
power cut at that moment would leave on disk, and start-up recovery opens
that state (see [stopping](#stopping)). Copy the data directory out of the snapshot, and
leave the master key out of that copy when the key is on the same
filesystem.

### Restore the data directory

Restore it with the server stopped, under the master key that was current
when the backup was taken, then run `check` on it before starting. Copied
as root with `cp -a` or `tar -p`, the files keep their owner and modes. A
directory `backup` wrote holds no lock files; the server and the commands
make them. Under any other master key, `check` and the server both refuse,
with `the master key is not the one server.sqlite was made under`.
[Back up and restore](@/docs/backup-and-restore.md#restore-the-data-directory)
has the commands.

The data directory is then as it was when the backup was taken:

- vCons, tenants and keys made since are gone, with their audit records;
- a vCon deleted or purged since is back;
- **a key revoked since is valid again.** Revoke it again with
  `vcon-server key revoke <id>`. The admin log records each revocation as
  `key_revoke`; an `audit export --admin` taken after the backup lists them.

Versions in the backup that are due for purge are purged again by the sweep
at start.

### What a key rotation does to backups

A data backup opens only under the master key that was current when it was
taken. Once every copy of that key is destroyed (the last step of a
[key rotation](#key-rotation)), the backup can no longer be read or
restored, and that includes every vCon purged before the rotation. When you
destroy the old key decides what the old backups are worth:

- **At once:** no backup made before the rotation can be restored, and what
  was purged is unreadable in every copy.
- **Once the last backup that needs it has expired:** those backups can be
  restored until then, and what was purged stays readable for whoever holds
  both. Keep the key apart from the backups meanwhile.

`backup` prints the id of the key its copy needs. In both cases:

- take a new data backup, and back up the new master key, right after a
  rotation;
- a backup taken before the rotation cannot be restored once no copy of the
  old key is left.

With the root key in OpenBao or Vault, no rotation has that effect: a backup
holds its own `registry.key` and opens for as long as the service decrypts
with the key version of its time, after a `rekey master` too. A purge or an
erasure is then complete only once the backups made before it are
destroyed, or the service's key that opens them is deleted. See
[what opens an old backup](@/docs/openbao-transit.md#what-opens-an-old-backup).

## Checking the data

`vcon-server check`, with the server stopped, opens every stored version and
prints one JSON line per tenant and a summary line. It reports damage,
catalogs that do not open, objects the storage did not read, leftover
files, versions past due for purge, work waiting for key rotation and audit
logs put back behind the newest server checkpoint or not readable to
compare with it, and
exits 1 when anything needs the operator. The restore, upgrade and key
rotation guides each run it before the server is started again. The
[command line](@/docs/command-line.md#checking) page says what each member
of the report means.

## The purge sweep

At start, then `purge_interval` seconds after each sweep ends, every tenant's
due versions are purged (see [retention](@/docs/retention-and-holds.md)).
With several servers on one PostgreSQL database, one of them sweeps for all
and the others log `purge sweep: another server holds it` (see
[several servers on one database](@/docs/postgres-catalog.md#several-servers-on-one-database)).
Each sweep logs one line with counts only:

```text
2026-10-25T15:44:58.372109Z  INFO vcon_server::serve: purge sweep purged=0 <the other counts>
```

- `purged` is the number of versions purged by this sweep, over every
  tenant. Each one is also in its tenant's audit log, as `purge` by actor
  `sweep`.
- `failed` counts tenants that could not be swept, such as one being removed,
  one whose [retention period](@/docs/glossary.md#retention-period) does not read back, or one whose purge failed
  part way; a failure to list the tenants counts as one. They are tried
  again at the next sweep. A `failed` that stays above zero needs a look:
  with the objects in an S3 bucket, a bucket that cannot be reached is one
  cause.

## The data directory

```text
data_dir/
├── lock                  held by the server, which writes its process id there
│                         (and by commands that run alone, which write
│                         nothing)
├── lock.commands         shared by commands that run beside the server
├── server.sqlite         tenants, keys, wrapped tenant keys, the admin log
├── registry.key          with the root key in OpenBao or Vault: the root key
│                         as the service wrapped it; without it, server.sqlite
│                         does not open
├── instance.id           with fleet.inventory = true: this server's random
│                         id, which its inventory reports
└── tenants/
    └── <tenant id>/
        ├── catalog.sqlite    versions, wrapped data keys, the tenant's audit log
        └── objects/
            └── <2 digits>/   the first two of the version id
                └── <version id>  one sealed file per stored version
```

The [catalogs](@/docs/glossary.md#catalog) are SQLCipher databases in WAL mode, so `-wal` and `-shm` files
sit beside them while the server runs. Nothing in the directory is readable
without the [master key](@/docs/glossary.md#master-key). Do not edit or move files by hand: start-up recovery
treats an object file with no catalog row as a crash's leftover and removes
it. It runs after the start's checks:

- a start that is refused has removed nothing;
- a [tenant](@/docs/glossary.md#tenant) that the start refuses with
  [`audit-rolled-back`](@/problems/audit-rolled-back.md) keeps every object,
  so its newest catalog can be put back;
- a tenant whose `catalog.sqlite` is missing or empty stops the start, with
  `the catalog of tenant <id> is missing or empty`. There are two ways on. Put
  back the newest copy of the file; or, if there is none, give up what the
  tenant kept, held [vCons](@/docs/glossary.md#vcon) too, with `vcon-server tenant remove <id> --force
  --override-holds`. The other tenants are served again after either.

Set [`audit.anchor.file`](@/docs/configuration.md) to a file on another disk:
a start then finds an older `server.sqlite` and stops. Each start without it logs
a warning. To go back to an older copy, restore the whole data directory, never
one file of it.

Older data can have object files in `objects/` itself. Such a
file stays where it is, and is read, checked, backed up and removed there.

## Objects in an S3 bucket

With `storage.objects = "s3"` (see
[configuration](@/docs/configuration.md#storage) and the how-to
[keep vCons in an S3 bucket](@/docs/s3-storage.md)), each
tenant's `objects/` directory is replaced by names in the bucket, under the
configured prefix:

```text
<prefix>tenants/<tenant id>/objects/<version id>
<prefix>vcon-server.claim
```

Each object holds the same sealed bytes the local file would. The
catalogs, `server.sqlite`, the lock files, `storage.claim` and the master
key stay in `data_dir`. At start, `serve` and every command but `mcp`,
`tui`, `stop`, `convert`, `rekey master` and, with the catalogs in
PostgreSQL, `migrate` read the secret key file, reach the bucket, read its
versioning, and check the claim; a
bucket with versioning on or suspended is refused unless
`storage.s3.allow_versioning` is set, because it keeps a removed object's
earlier version.

- Start-up recovery removes an object no catalog row names, and the objects
  of a tenant that has no row in `server.sqlite`. It does so only under a
  prefix this data directory claimed: a prefix that another data directory
  claimed, or that holds objects and no claim, is refused at start. It logs
  how many objects it removed (see [logs](#logs)).
- A purge removes the version's object from the bucket after its row is
  deleted. An object already missing does not stop the purge.
- `tenant remove` removes the tenant's objects from the bucket, a thousand
  at a time, then its directory.
- `check` reads every object, as it reads every local file: one request
  for each version.
- `backup` writes the local layout: it copies each object from the bucket
  into the backup's `objects/` directories. A server restored from it with
  no `[storage]` table keeps its objects as files. The backup holds no
  `storage.claim`, so a server restored from it with the same `[storage]`
  table refuses the prefix; its recovery would otherwise remove the objects
  of versions stored after the backup. See
  [back up and restore](@/docs/backup-and-restore.md#objects-in-an-s3-bucket).

The bucket's operator sees object names (random ids), sizes and times; no
object can be opened without the tenant key, which stays wrapped under the
master key in `server.sqlite`. The account the server uses needs to get,
put, delete and list objects in the bucket and read its versioning;
nothing else.

## One server per directory

`serve` takes `lock` exclusively and holds it while it runs. A second server
on the same directory refuses to start: two servers would each run start-up
recovery, and one could remove a write the other has under way.

The commands that change the registry wholesale, or read every catalog,
run alone: `tenant create`, `tenant remove`, `rekey tenant`, `rekey master`,
`check`, `recheck`, `migrate`, `audit erasures-missing`, `catalog move` and
`storage move-objects` refuse while the server or any other command runs.
The others that open the data directory (`tenant list` and the other
`tenant` settings, the `key`, `user` and `membership` commands,
`audit export`, `audit verify`, `export parquet` and `backup`) run beside the server, but
never beside a command that runs alone, so nothing they write can be lost
to a rewrite. Commands that run beside the server open the data
without start-up recovery, so they never mistake the server's work in progress
for a crash's leftovers. See the [command line](@/docs/command-line.md). While
the server runs, the admin API does the tenant work instead.

With the [catalogs in PostgreSQL](@/docs/postgres-catalog.md), a preview,
the rule is held in the database as well: a server, a command beside it
and a command that runs alone each hold advisory locks there for as long
as they run. Several servers, each with a data directory of its own,
share a database; a command that runs alone is refused while any of them
runs, on any host, as a second process on one host is. The data
directory then holds its two lock files and nothing else (and
`instance.id`, with `fleet.inventory = true`); the registry,
the catalogs and the claim of the bucket prefix are rows of the database.

## Locked memory

The server locks all of its memory, so that no key or vCon body can reach
swap. The lock limit (`LimitMEMLOCK` under systemd, `--ulimit memlock` in a
container) must cover all of it, or the server cannot start or grow.
`LimitMEMLOCK=infinity` always does. To set a finite limit, add up what the
server locks, as measured:

- 97 MiB for the binary, its first allocations and one malloc arena;
- 1.1 MiB for the catalogs' page cache, which the server gives SQLite at
  start (256 pages of 4,368 bytes);
- 2.2 MiB for each thread: `limits.workers`, `limits.blocking_threads`
  and 2 more, and 10 more with S3 storage and 10 more with a PostgreSQL
  catalog (each client's 2 workers and at most 8 blocking threads), and
  2 more with the root key in a transit engine (its client's
  1 worker and at most 1 blocking thread);
- 0.36 MiB for each tenant in the registry, since all are opened at start.

To that, add what requests may take at most. These follow from the limits
and were not measured:

- `limits.body_memory`, the bodies held at once (since 0.7.4). It counts both
  copies of a body that is stored, and each vCon from before it is read;
- one of the largest requests for each active tenant, which it gets also when
  others hold all of `body_memory`: twice `limits.body`, and with `url_fetch`
  one file of `url_fetch.max_bytes`. The keys of the operator count as one
  tenant;
- twice `limits.inflated` and 64 MiB for each CPU: that many vCons are read at
  once, each inflated and then held as JSON. The 64 MiB are the
  [fixed limit](@/docs/configuration.md#fixed-limits) on the memory of its
  values, since 0.7.4.

```text
LimitMEMLOCK >= 97 MiB + 1.1 MiB + (workers + blocking_threads + 2 + clients) x 2.2 MiB + tenants x 0.36 MiB
                + body_memory + active tenants x largest request
                + CPUs x (2 x inflated + 64 MiB)
```

where `clients` is 10 for S3 storage, 10 for a PostgreSQL catalog, 20 for
both and 0 for neither, plus 2 with the root key in a transit
engine.

An active tenant is one that sends or reads so much at one moment. Few do at
the same time, and only all of them together are the true bound: 1,000 tenants
at 32 MiB each are 31 GiB. Count those you expect.

Four kinds of work can take more. Over HTTP/2 a client can have sent up to 1 MiB
of bodies that the server has not read yet, for each connection, so the most is
`limits.connections` MiB for each listener. A message to `POST /mcp` has its text in
memory several times more while it is parsed, for as many messages at once as
there are `limits.workers`; how many times was not measured. A search holds one
vCon beside those the CPUs read, up to `search.max_vcon_bytes` twice and its
values, for each search that runs. An erasure holds the vCon's values in a
larger form, up to 1.6 times the 64 MiB, and in a vCon with `redacted_strings`
twice more beside it. If the tenants of the server are not all trusted, you can
also keep `LimitMEMLOCK=infinity` and bound the service with `MemoryMax=`, so
that it cannot take the host with it.

Add 25% for other hosts and other loads: the numbers were measured with a
release build on a 14-CPU aarch64 host (see [scale](@/docs/scale.md#threads-and-locked-memory)).
For example, with 14 CPUs and as many workers, the default 128 blocking
threads, 1,000 tenants of which 8 are active, the local storage and catalog,
and the default limits (`body_memory` 256 MiB, `body` 16 MiB, `inflated`
64 MiB, no `url_fetch`):

```text
at rest    97 + 1.1 + (14 + 128 + 2 + 0) x 2.2 + 1,000 x 0.36   =   774.9 MiB
requests   256 + 8 x 2 x 16 + 14 x (2 x 64 + 64)                = 3,200.0 MiB
together   3,974.9 MiB, and with 25% added 4,968.6 MiB: LimitMEMLOCK=5G
```

The thread count is bounded: `limits.workers` (one for each CPU, at most 16)
run the connections, and at most `limits.blocking_threads` (128) run the
catalog and file work; a call that finds them all busy waits for one. Each
thread's stack is locked. Lower `limits.blocking_threads` to lock less, or
raise it for more stores at once at 2.2 MiB each. What the bound costs in speed is on
[scale](@/docs/scale.md#threads-and-locked-memory).

Each binary sets glibc's malloc to at most two arenas. glibc's own limit is
eight for each CPU, and each arena past the main one reserves 64 MiB that
the lock counts. A `MALLOC_ARENA_MAX`, or `glibc.malloc.arena_max` in
`GLIBC_TUNABLES`, in the server's environment replaces that limit; each
arena it allows past two adds 64 MiB to the sum above.

The `VmLck` and `Threads` lines of the server's `/proc/<pid>/status` show
what it locks and how many threads it runs; that file belongs to root,
because the server forbids core dumps of itself. If the server cannot lock its memory at start, it stops with `memory cannot
be locked`. Raise the limit, or lower the thread keys. A limit reached
later, as the server grows, fails the allocation that reached it: raise the
limit to the formula's sum.

## Open tenants and their keys

A tenant's Store holds its tenant key and its catalog's key in locked
memory from the first request for the tenant, and a start opens every
tenant's Store to check its keys. Unless bounded, every Store stays open
until the server stops, so the locked memory grows with the tenants and
every tenant's key stays in memory. `key_wrap.idle_close_after` closes a
Store no request has used for a while, and `key_wrap.max_open_tenants`
keeps at most that many open; a closed Store's keys are zeroed, and the
next request opens it again. The purge sweep, the rotation warning and the
pack run go through every tenant on each pass. That is no use of
the tenant: a Store such a job opened closes as the job leaves it. The steps, the
memory-lock limit and the measured costs are on
[bound the open tenants](@/docs/bound-open-tenants.md).


## Next

- [Back up and restore](@/docs/backup-and-restore.md): the nightly job, and the restore.
- [Troubleshooting](@/docs/troubleshooting.md): when something does not work.
- [Command line](@/docs/command-line.md): every command.
