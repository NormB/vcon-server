+++
title = "Upgrade"
description = "Move a running server to a newer release: check the new binary, stop the server, copy the data directory, install the binary, check the data with it, start it, and go back to the old version if you need to."
weight = 27

[extra]
group = "how-to"
+++

An upgrade replaces the binary. The data directory, the configuration and
the keys stay as they are. A newer binary opens the data of an older one.
`vcon-server migrate` brings its catalogs up to the binary's schema
version, each in one transaction; `serve` and every other command do the
same the first time they open a catalog. `check` migrates
nothing: on data of an older schema it names the version and `migrate`,
and changes no file. An older binary refuses a catalog with
a newer schema version than its own. From 0.4.20, a tenant catalog's
version is named in `check`, in the refused start and in a command on the
tenant, for example `its catalog cannot be opened: schema version 18 is not
one this build knows`; 0.4.19 and earlier print `Io` there. So the way back
from an upgrade is the copy of the data directory taken just before it.

**Install the [latest release](https://github.com/NormB/vcon-server/releases/latest).
It contains the current security fixes.**

CI runs the commands on this page against the server built from each
change, but for those of [a container](#in-a-container). On each push to `main`, each night and on each release pull
request it also installs the previous release, sets it up as
[getting started](@/docs/getting-started.md) does, upgrades it to the
server built from the commit, and goes back again.
Each week a second CI job runs every release from 0.4.0 on: it stores
vCons with that release, on the data directory and, from 0.4.6, on
PostgreSQL 18, upgrades them to the next release, and starts the
release again on the upgraded data. Each section below states that
downgrade as the job measured it.

## From 0.7.6 to 0.7.7

The upgrade is the binary alone: the catalogs stay at schema version 18, a
PostgreSQL database at schema version 23, and no format version changes.
Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.7.7 and start it. Your certificate, your configuration and your
systemd unit stay.

A downgrade is possible: install 0.7.6 again and start it on the same
data directory.

What is different in 0.7.7:

- **A vCon with a recording is checked and shown several times faster.** What is
  taken, what is refused and what is shown stays the same.
- **Audit log downloads and the expiry of many vCons** take less time.
- **`libvcon` is 0.1.4.** It checks a vCon with a recording faster, and does what
  0.1.3 does. A program that uses the library need not be compiled again.
- **A read that is sent a large body it does not need** is answered. Before, the
  answer could be 503 `unavailable`.

## From 0.7.5 to 0.7.6

The upgrade is the binary alone: the catalogs stay at schema version 18, a
PostgreSQL database at schema version 23, and no format version changes.
Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.7.6 and start it. Your certificate and your configuration stay.

**Under systemd, add two lines** to the `[Service]` part of
`/etc/systemd/system/vcon-server.service`, after 0.7.6 is installed:
`Type=notify` and `TimeoutStartSec=infinity`. Then
`sudo systemctl daemon-reload` and start the server. `systemctl start` now waits
until the server takes requests, and fails when it does not start. Without
the two lines all is as before.

A downgrade is possible: **take these two lines out first**, and run
`sudo systemctl daemon-reload`. An earlier release tells systemd nothing, so its
start would wait for ever. Then install 0.7.5 again and start it on the same
data directory.

Look at this before you upgrade:

- **This release contains security fixes. Please update.**
- **With the catalogs in PostgreSQL, a server without its lock refuses
  requests** with 503 [`unavailable`](@/problems/unavailable.md) while a command
  that runs alone has the database, such as a rotation or a migration. After a
  failover it takes the lock again by itself. A request that is under way at
  that moment fails with 500 or 503: send it again. See
  [commands beside a server, and alone](@/docs/postgres-catalog.md#commands-beside-a-server-and-alone).
- **If a key was rotated while a server was without its lock, restart that
  server.** Until then it answers 500 for that tenant, or for all of them after
  `rekey master`.
- **Removing a tenant that is busy,** with PostgreSQL, answers 503 with
  `Retry-After` after 30 seconds. Try again later.
- **An MCP client whose vCon and file never have room together** gets 413
  [`too-large`](@/problems/too-large.md), and not 503: it must not send that
  again, but use `POST /vcons`.
- **A count of masked views in the audit log** can grow. One that is refused
  after the read has a second record, with the status that was answered
  ([audit log records](@/docs/audit-log-records.md)).
- **A client that takes nothing of its answer** loses the connection after
  `limits.timeouts.idle` seconds, over HTTP/2 with every number of requests open.
- **Finish a key rotation that 0.7.3 began with 0.7.3,** before the upgrade, if you
  can. `rekey tenant` of this release finishes it too. When it cannot, it stops,
  keeps the old key, and the log says why.

What is different in 0.7.6:

- **A port in use is named with the setting,** and with the command that finds
  the other program.
- **`GET /metrics` has `vcon_catalog_lock_losses_total`,** which counts how often
  a server lost its lock on the PostgreSQL database.
- **A call to a database host that is gone without a word** fails after about 15
  seconds.
- **An MCP client can read a vCon that is larger than its tenant's part** of
  `limits.body_memory`.
- **The pages of the site are written for newcomers,** with a
  [glossary](@/docs/glossary.md).
- **`libvcon` is 0.1.3.** It does what 0.1.2 does. A program that uses the
  library need not be compiled again.

## From 0.7.4 to 0.7.5

The upgrade is the binary alone: the catalogs stay at schema version 18, a
PostgreSQL database at schema version 23, and no format version changes.
Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.7.5 and start it. Your certificate and your configuration stay.

A downgrade is possible: install 0.7.4 again and start it on the same
data directory. `vcon-server mcp` of 0.7.4 needs a `url` that ends in `/mcp`:
put that back if you took it out of a client file.

Look at this before you upgrade:

- **A tenant that erases many parties at once** can get 503
  [`unavailable`](@/problems/unavailable.md) with `Retry-After`: it waits that
  long and sends again. At most 16 of its erasures run at one time, or one for
  each CPU when that is more
  ([fixed limits](@/docs/configuration.md#fixed-limits)).
- **A client that takes no unknown member** in a refusal must learn one:
  [`forbidden`](@/problems/forbidden.md) and
  [`invalid-arguments`](@/problems/invalid-arguments.md) now have a `detail`. Its
  words can change. Decide by `type` and `status`.
- **A count of `erase_party` in the audit log** can grow: an erasure that fails
  has a record with its status ([audit log records](@/docs/audit-log-records.md)).
- **A script that reads what `vcon-server mcp` or `vcon-client` prints** when the
  server is not reached needs a look. `mcp` no longer prints
  `error sending request for url`, and `vcon-client` prints a line to standard
  error when it begins to repeat a request.
- **A check of a release's provenance that asks for the tag** must ask for the
  branch `main`. The commands in
  [SECURITY.md](https://github.com/NormB/vcon-server/blob/main/SECURITY.md#verifying-a-release)
  stay the same.

What is different in 0.7.5:

- **The tenants' requests take turns when vCons are read.** Each tenant waits in
  a line of its own.
- **An erasure whose cleaning fails is answered 200,** since the party is erased.
  The server logs a warning, and the next purge or start removes the old files.
- **A client that does not reach the server says why:** the certificate, the name
  or the port. See [the command line](@/docs/command-line.md).
- **One client file serves `vcon-server mcp`, `vcon-server tui` and
  `vcon-client`.** `mcp` adds `/mcp` to an address without a path.
- **A refusal says what to change:** the scope that a request needs, or the
  argument that an MCP tool misses. An MCP client is also told which tools that
  write it can call.
- **Each [problem page](@/problems/_index.md) has one form:** the answer, its
  causes in the order to check, the repair, and whether to send the request
  again.
- **`libvcon` is 0.1.2.** Checking a small vCon takes less work. A program that
  uses the library need not be compiled again.

## From 0.7.3 to 0.7.4

The upgrade is the binary alone: the catalogs stay at schema version 18, a
PostgreSQL database at schema version 23, and no format version changes.
Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.7.4 and start it. Your certificate and your configuration stay.

A downgrade is possible: install 0.7.3 again and start it on the same
data directory. Take out of the configuration what 0.7.3 does not know:
`limits.body_memory`. Begin again a list under consent that ended early: 0.7.3
does not read the `next` of 0.7.4.

Look at this before you upgrade:

- **Finish a key rotation that 0.7.3 began.** `vcon-server check`, with the server
  stopped, prints `"rotation_stopped": true` for a tenant whose `rekey tenant`
  stopped part way: run it again with 0.7.3, until it ends.
- **With the catalogs in PostgreSQL, upgrade every server** that shares the
  database, and stop them all before a key rotation.
- **If you set `LimitMEMLOCK` to a number,** work it out again. To the sum of
  0.7.3 add `limits.body_memory`; for each tenant that is active at one moment
  twice `limits.body` and, if you set `url_fetch.hosts`, `url_fetch.max_bytes`;
  and for each CPU twice `limits.inflated` and 64 MiB. For the host of the
  example it is now `5G`
  ([locked memory](@/docs/operations.md#locked-memory) has the formula and the
  numbers). With `infinity` there is nothing to do.
- **A client that sends many large vCons at once** can get 503
  [`unavailable`](@/problems/unavailable.md) with `Retry-After`: it waits that
  long and sends again. So can one that reads many: a read with no room is in the
  audit log with 503. Unless you set it, `limits.body_memory` is 256 MiB, or room
  for four of the largest requests when that is more: 384 MiB with
  `url_fetch.hosts` and the other defaults. The largest request is twice
  `limits.body`, and one fetched file.
- **A vCon with a million small JSON values or more** is refused as
  [`too-large`](@/problems/too-large.md): its values may take 64 MiB of memory
  ([fixed limits](@/docs/configuration.md#fixed-limits)). A vCon that is stored
  already stays.
- **A page of a list under consent can end early.** Go on while `next` is not
  `null`.
- **A `next` that 0.7.3 gave** still works. With the catalogs in PostgreSQL, one
  of a list under consent that ended early can give some vCons of that one
  moment again. None is left out.
- **A client that stops reading its answer** loses the connection after
  `limits.timeouts.idle` seconds, 120 unless you set it, also over HTTP/2.
- **A tenant whose `catalog.sqlite` is missing or empty stops the start.** The
  message names the tenant. Put back the newest copy of the file, or remove the
  tenant (see [the data directory](@/docs/operations.md#the-data-directory)).
- **Without `audit.anchor.file` each start logs a warning.** Set it to a file on
  another disk.
- **`rekey tenant` is refused for a tenant whose catalog was put back from an
  older copy.** Put back the newest copy first.

What is different in 0.7.4:

- **This release contains security fixes. Please update.**
- **A refusal for a number says it.** With more than 16 signatures, 64
  recipients or 16 `crit` names, `detail` gives how many there are and how many
  are taken.
- **`vcon-client verify` compares a vCon that is past those limits,** which the
  server stored before 0.7.3.
- **`audit erasures-missing` reads the exported log once,** and no longer again
  for each erasure in it.
- **`libvcon` is 0.1.1.** If you have 0.1.0, [install 0.1.1](@/docs/libvcon.md#install-it) and restart the
  programs that use it. They need not be compiled again.

## From 0.7.2 to 0.7.3

The upgrade is the binary alone: the catalogs stay at schema version 18, a
PostgreSQL database at schema version 23, and no format version changes.
Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.7.3 and start it. Your certificate and your configuration stay.

A downgrade is possible: install 0.7.2 again and start it on the same
data directory. Its lists and searches ask for no purpose.

Look at this before you upgrade:

- **Breaking: a tenant with `consent_required` on needs a purpose for its lists
  and searches.** Without one they answer 400
  [`purpose-required`](@/problems/purpose-required.md), which says where the
  purpose goes and lists those that the tenant's consent records name. Send the header `Purpose` with `GET /vcons` and
  `POST /vcons/search`, the argument `purpose` with `vcon_list` and
  `vcon_search`, and `--purpose` with `vcon-client list`. They then show only
  vCons whose consent record allows it. A tenant that does not have the setting
  on sees no change.
- **A client that takes no unknown member** in the answer of `erase-party` must
  learn two: `subject` under `erased` and under `not_attributed`.
- **A vCon with more than 16 signatures in one layer, or more than 64
  recipients, is refused** as [`bad-jws`](@/problems/bad-jws.md) or
  [`bad-jwe`](@/problems/bad-jwe.md). One stored before stays and is read (see
  [fixed limits](@/docs/configuration.md#fixed-limits)). For such a vCon
  `vcon-client verify` of 0.7.3 answers `not-a-vcon`, and `vcon-server recheck`
  reports it under `breaks` and exits non-zero; neither changes it. To compare
  its bytes, get it with `curl` and compare the files, or use the
  `vcon-client` of 0.7.4, which compares it.

What is different in 0.7.3:

- **This release contains security fixes. Please update.**
- **An erasure can take the `subject` and the exact times too** (see
  [erasing one party's data](@/docs/http-api.md#erasing-one-party-s-data)).
- **`export parquet --omit-names`** leaves out the columns that hold names and
  numbers, which each export now names (see
  [choose the metadata level](@/docs/export-parquet.md#choose-the-metadata-level)).
- **`check` counts the vCons whose `uuid` holds a time**, as
  `uuids_with_time` (see
  [a uuid can hold the time of a call](@/docs/audit-logs.md#a-uuid-can-hold-the-time-of-a-call)).
- **A warning at start** counts the tenants that have not set
  `live_retention` (see
  [expiry of live vCons](@/docs/retention-and-holds.md#expiry-of-live-vcons)).

## From 0.7.1 to 0.7.2

The upgrade is the binary alone: the catalogs stay at schema version 18, a
PostgreSQL database at schema version 23, and no format version changes.
Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.7.2 and start it. Your certificate and your configuration stay.

A downgrade is possible: install 0.7.1 again and start it on the same
data directory. Take out of the configuration what 0.7.1 does not know:
`signatures.refuse_unsigned`.

Look at this before you upgrade:

- **An argument with a line break, or a key or a token itself, is not taken.** A
  script that gives one names the file that holds it, as with `--config`.
- **A message about a wrong command line has another form.** A script that reads
  it looks at the exit code, 2, in its place.

What is different in 0.7.2:

- **`signatures.refuse_unsigned = true`** refuses a vCon with no signature.
  `signatures.require` alone takes it (see
  [only signed vCons](@/docs/configuration.md#only-signed-vcons)).
- **`vcon-server jwk`** makes the file of `signatures.trusted_keys` from keys
  and certificates in PEM (see
  [the key of a signer](@/docs/command-line.md#the-key-of-a-signer)).
- **`vcon-client` is in the release**, as an archive and as a Debian package
  (see [install the client](@/docs/install.md#install-the-client)).

## From 0.7.0 to 0.7.1

The upgrade is the binary alone: the catalogs stay at schema version 18, a
PostgreSQL database at schema version 23, and no format version changes.
Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.7.1 and start it. Your certificate and your configuration stay.

A downgrade is possible: install 0.7.0 again and start it on the same
data directory. Take out of the configuration what 0.7.0 does not know:
`tls.allow_classical_tls`. Leave one certificate and its key in the files of
`tls.cert` and `tls.key`, for 0.7.0 looks at the first key alone.

Look at these before you upgrade:

- **Two private keys in the file of `tls.key` are two certificates.** 0.7.0
  used the first and passed over the second. Now one must be an ML-DSA key and
  the other a classical one, each with its certificate in `tls.cert`; anything
  else stops the start. A file with one key is as before.
- **`cert create` makes two certificates in the same files**, a classical one
  and one with ML-DSA-65. A script that expects one gives
  `--algorithm es256`.
- **A signature with a `crit` parameter does not verify**, and an encrypted
  vCon with one does not open. With `signatures.require = true`, or a tenant's
  decryption key, such a vCon is now refused, with
  [`bad-signature`](@/problems/bad-signature.md) or
  [`undecryptable`](@/problems/undecryptable.md).

What is different in 0.7.1:

- **This release contains security fixes. Please update.**
- **`tls.allow_classical_tls = false`** refuses every TLS peer without a
  post-quantum key exchange, on the listeners and on every connection the
  server makes. The default still takes them (see
  [refuse a classical key exchange](@/docs/post-quantum-tls.md#refuse-a-classical-key-exchange)).
- **A listener can serve an ML-DSA certificate beside a classical one**, and
  each client gets the one it can check (see
  [a post-quantum certificate](@/docs/post-quantum-tls.md#a-post-quantum-certificate)).
- **The inventory lists each certificate of a listener**, and
  `fleet inventory --tls-days` warns of each and names its algorithm.

## From 0.6.6 to 0.7.0

The upgrade is not the binary alone: the catalogs move to schema version
18, and a PostgreSQL database to schema version 23. Release 0.6.6 refuses
data that 0.7.0 has opened, so there is no downgrade except by the backup
taken before the upgrade. In this order:

1. **Read the list below**, and change the configuration.
2. **Stop every server.**
3. **Back up.** Copy the data directory, as in
   [copy the data directory](#copy-the-data-directory). With
   `catalog.backend = "postgres"`, also back up the database, with the
   bucket and the master key file, as
   [back it up](@/docs/postgres-catalog.md#back-it-up) says. That backup
   is the only way back.
4. **Install 0.7.0.** The first start, or `vcon-server migrate`, makes the
   tables of the audit checkpoints again, with room for ML-DSA signatures.
   No vCon, checkpoint or key changes.
5. **On PostgreSQL, run `vcon-server migrate`** with the new binary before
   any server starts. Its line says `"from":22` and `"to":23`.
6. **Start the server.**

To go back, stop every server, restore the data directory (and, on
PostgreSQL, the database) from the backup taken before the upgrade,
install 0.6.6 again and start it. Everything stored since that backup is
lost.

Look at these before you upgrade, for 0.7.0 refuses what 0.6.6 took:

- **Plain HTTP to another machine stops the start.** `allow_http`
  in `[storage.s3]` and `[export.s3]` now reaches only 127.0.0.0/8, `::1`
  and names that resolve to nothing else. Give the service a certificate, set
  its `https://` address, and name its authority in `ca_file` (see
  [plain HTTP](@/docs/configuration.md#plain-http-to-a-test-service)).
- **The MCP tools that write are off.** An agent that stores or deletes gets
  [`unknown-tool`](@/problems/unknown-tool.md) until the configuration names
  its tool, such as `write_tools = ["vcon_store"]` in `[mcp]` (see
  [tools that write](@/docs/mcp.md#tools-that-write)). The tools that read do
  not change.
- **An MCP client may ask before more tools**: `vcon_replace`,
  `legal_release` and `admin_tenant_retention` now say that they are
  destructive.
- **A new key's label is 1 to 128 characters**, with no control character and
  no space at either end. Keys that exist keep their labels.

What is different in 0.7.0:

- **This release contains security fixes. Please update.**
- **`backup` can seal a backup to custodians**, whose private keys the server
  never has (see [seal backups to a custodian](@/docs/sealed-backups.md)). A
  plain backup works as before and prints a warning. From 1.0 on it is
  refused unless the configuration says `backup.require_sealed = false`.
- **`rekey master` stops when sealed backups need the old root key**, and
  lists them. It goes on with `--acknowledge-backups`.
- **Signed vCons may be signed with ML-DSA**, and
  `audit.signature_algorithm` signs the audit checkpoints with it. The
  defaults do not change (see
  [post-quantum or classical](@/docs/cryptography.md#post-quantum-or-classical)).
- **The MCP audit tools say when a page ends before the log does**, in the
  member `truncated`.
- **`libvcon`** checks and builds vCons from a program in C (see
  [its page](@/docs/libvcon.md)).

## From 0.6.5 to 0.6.6

The upgrade is the binary alone: the catalogs stay at schema version 17, a
PostgreSQL database at schema version 22, and no format version changes.
Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.6.6 and start it. Your certificate and your configuration stay.

A downgrade is possible: install 0.6.5 again and start it on the same
data directory. The way back still ends at 0.6.3, as
[from 0.6.4 to 0.6.5](#from-0-6-4-to-0-6-5) says. Take out of the
configuration what the older release does not know: `tls.profile =
"approved"`.

Look at these before you upgrade:

- **`vcon-server --version` prints a second line**, which names the
  cryptographic library. A script that reads the version uses
  `vcon-server -V`, which prints one line.
- **A `storage.s3.prefix` with `.` or `..` between slashes is refused** at the
  start. If the start names a key of `signatures.trusted_keys`, replace that key.
- **A build of your own without the default features** names its cryptographic
  library: add `aws-lc` or `openssl` to `--features` (see
  [cryptography](@/docs/cryptography.md)).

What is different in 0.6.6:

- **This release contains security fixes. Please update.**
- **Two stores of the same bytes that overlap both succeed.** 0.6.5 could
  refuse one of them with 409.
- **X25519 alone and ChaCha20-Poly1305 leave the default TLS profile in a
  later release.** Nothing changes yet: the log names each peer that used one
  of the two. Try `tls.profile = "approved"`, which leaves both out (see
  [the coming default](@/docs/post-quantum-tls.md#the-coming-default)).
- **A start warns of plain HTTP**: one line for each service the server
  reaches without HTTPS, and one for an S3 table without `access_key_id`
  (see [on the wire](@/docs/security.md#on-the-wire)).
- **`cert create`** makes a certificate for a first try or a private network
  (see [certificates](@/docs/command-line.md#certificates)). A server with a
  certificate has no use for it.
- **A client program, `vcon-client`**, uses a server from another machine
  (see [its page](@/docs/vcon-client.md)).

## From 0.6.4 to 0.6.5

**If OpenBao or Vault holds the root key, repair your backups first.**
A backup made by 0.6.2, 0.6.3 or 0.6.4 needs one more file, `registry.key`, to
open. Copy `registry.key` from the data
directory into each of them, before the next `rekey master`, as in
[repair a backup](@/docs/openbao-transit.md#repair-a-backup-made-by-0-6-2-to-0-6-4),
and take a new backup after the upgrade. A server with a master key file is
not affected, and neither is a copy made with `tar`, as below.

The upgrade is the binary alone: the catalogs stay at schema version 17, a
PostgreSQL database at schema version 22, and no format version changes.
Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.6.5 and start it.

A downgrade is possible, to 0.6.4 or to 0.6.3 and no further: install that
release again and start it on the same data directory; it reads every object
file 0.6.5 wrote. **Do not go back to 0.6.2 or earlier on a data directory
in which 0.6.5 has stored a vCon.** Such a release looks for each object
file in `objects/` alone. It starts and serves the vCons stored before the
upgrade, but answers [`damaged`](@/problems/damaged.md) for each one 0.6.5
stored, and its `check` counts each as damaged. It does not remove the
files: 0.6.3 or later on the same directory reads them again. To go back
further than 0.6.3, use the copy taken before the upgrade. An upgrade may
skip 0.6.3 and 0.6.4; the way back still ends at 0.6.3. Prefer 0.6.4.

What is different in 0.6.5:

- **A new object file goes into one of 256 directories**,
  `objects/<first two digits>/<version id>`, and no longer into `objects/`
  itself, so a tenant can hold far more files than one ext4 directory takes
  (see
  [the directory limit of ext4](@/docs/scale.md#the-directory-limit-of-ext4)).
  Files stored before stay where they are, and are read there. `backup`
  writes its copy the same way, so restore such a backup with 0.6.3 or
  later. With the objects in an S3 bucket the bucket's names do not change.
- **`check` names the OpenSSL compiled into the server**, in the member
  `openssl` of its summary line (see
  [checking](@/docs/command-line.md#checking)).
- **`backup` copies `registry.key`**, and opens every copy it makes before
  it exits 0. Its output also names the key the copy needs and the files
  it did not copy (see [the command line](@/docs/command-line.md#backup)).
  After a downgrade, `backup` leaves the file out again: copy it by hand.
- **A `registry.key` that other users may read or change is refused.** The
  server makes it with mode 0600; run `chmod 600` on one that was copied in
  another way.
- **A backup with `registry.key` opens for whoever may decrypt with the
  service's key.** Keep the two with different people (see
  [who may open a backup](@/docs/openbao-transit.md#who-may-open-a-backup)).
- **No storage quota refuses the erasure of a party.**
- **`key_wrap.idle_close_after` closes a tenant no request uses** (see
  [bound the open tenants](@/docs/bound-open-tenants.md)).
- **A refused MCP `legal_release` is recorded in the audit log as `release`.**

## From 0.6.3 to 0.6.4

**This release contains security fixes. Please update.** The upgrade is the
binary alone: the catalogs stay at schema version 17, a PostgreSQL database at
schema version 22, and no format changes. Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.6.4 and start it.

A downgrade is possible: install 0.6.3 again and start it on the same
data directory; it opens the data 0.6.4 wrote.

What is different in 0.6.4:

- **SQLCipher uses OpenSSL 4.0.4**, where 0.6.3 has 3.6.3, whose support
  ended on 2026-11-01. The catalogs' file format is the same.
- **The systemd unit of [getting started](@/docs/getting-started.md#start-it-with-systemd)
  has three more settings.** Add them to the unit you run:
  `PrivateTmp=yes`, `NoNewPrivileges=yes` and `ProtectSystem=full`.

## From 0.6.2 to 0.6.3

The upgrade is the binary alone: the catalogs stay at schema version 17, a
PostgreSQL database at schema version 22, and no format changes. Copy the
data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.6.3 and start it.

A downgrade is possible: install 0.6.2 again and start it on the same
data directory; it opens the data 0.6.3 wrote. If you set
`log.catalog_holds`, take the whole `[log]` table out of the configuration
first: 0.6.2 does not know the table and refuses to start with it.

What is different in 0.6.3:

- **The purge sweep and the audit checkpoint let a large tenant's requests in
  between**: they read its catalog in steps (see
  [a tenant of ten million vCons](@/docs/scale.md#a-tenant-of-ten-million-vcons)).
- **A request waits at most 30 seconds for its tenant's catalog.** Then it
  is answered 503 [`unavailable`](@/problems/unavailable.md) with
  `Retry-After: 10`, and nothing is stored. A client should send such a
  request again.
- **A directory that takes no more files is answered 507
  [`directory-full`](@/problems/directory-full.md)**, where 0.6.2 answers
  500 (see [directory full](@/docs/troubleshooting.md#directory-full)).
- **The log says which job held a tenant's catalog**, for each hold of a
  second or longer (see
  [who holds a catalog](@/docs/operations.md#who-holds-a-catalog)).
- **An object file is read in either of two places**, in its tenant's
  `objects/` or one directory below it. 0.6.3 writes the first only; this
  prepares a later release that writes the second.

## From 0.6.1 to 0.6.2

The upgrade is the binary alone: the catalogs stay at schema version 17, a
PostgreSQL database at schema version 22, and no format changes. Copy the
data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.6.2 and start it.

A downgrade is possible: install 0.6.1 again and start it on the same
data directory. Two things 0.6.2 can do change what 0.6.1 reads:

- **A root key moved to OpenBao or Vault.** 0.6.1 refuses to open the data
  directory, and says that the root key is wrapped by that key backend.
  Before the downgrade, move the root back to a master key file with
  `rekey master --to-backend file`, as in
  [keep the root key in OpenBao or Vault](@/docs/openbao-transit.md).
- **An access key with the `inventory` scope.** 0.6.1 does not know the
  scope. It starts, serves and passes `check`, but `vcon-server key list`
  fails with `the data could not be read or written`, and revoking the key
  first does not change that. Make such a key only once you no longer need
  to go back.

What is different in 0.6.2:

- **The server warns 31 days before a key expires, not 14.** To keep the
  14 days of 0.6.1, set `keys.expiry_warning_days = 14` (see
  [key expiry](@/docs/operations.md#key-expiry)).
- **The root key can be held in the transit engine of OpenBao or HashiCorp
  Vault** (see
  [keep the root key in OpenBao or Vault](@/docs/openbao-transit.md)).
- **`vcon-server audit verify` checks an audit log** and names its first
  broken record (see
  [verify an audit log](@/docs/read-audit-logs.md#verify-an-audit-log)).
- **`GET /admin/inventory` and `vcon-server fleet inventory` report on one
  server and on several**, off until the configuration says
  `fleet.inventory = true` (see
  [read several servers as a fleet](@/docs/fleet.md)).
- **`vcon-server catalog move --to local` moves the catalogs from
  PostgreSQL back to a data directory** (see
  [move them back](@/docs/postgres-catalog.md#move-them-back)).
- **Removing a tenant works with `catalog.postgres.pool = 2`**, the
  smallest pool a server accepts. In 0.6.1 such a removal deletes the
  tenant's objects and then fails; repeat it on 0.6.2 and it finishes.

## From 0.6.0 to 0.6.1

The upgrade is the binary alone: the catalogs stay at schema version 17, a
PostgreSQL database at schema version 22, and no format changes. Copy the
data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.6.1 and start it.

A downgrade is possible: install 0.6.0 again and start it on the same
data directory; it opens the data 0.6.1 wrote.

What is different in 0.6.1:

- **`vcon-server stop --config <file>` stops one server and no other**:
  the server that holds that configuration's data directory, then it waits
  until that server has exited (see
  [the command line](@/docs/command-line.md#serving)). The server keeps
  its process id in the data directory's `lock` file, and every other
  command leaves that file as it was.
- **`vcon-server catalog move --to postgres` moves a data directory's
  catalogs into PostgreSQL** (see
  [move the data directory's catalogs into PostgreSQL](@/docs/postgres-catalog.md#move-the-data-directory-s-catalogs-into-postgresql)).
- **The server warns of each key that expires within 14 days**, once a
  day in its log, and `GET /metrics` gives their number as
  `vcon_keys_expiring_soon` (see
  [key expiry](@/docs/operations.md#key-expiry)). Since 0.6.2 the period
  is `keys.expiry_warning_days`, 31 days by default.
- **A path no route serves, a method its route does not take and
  `POST /vcons/search` while search is off are answered with a problem
  document**: [`no-route`](@/problems/no-route.md) and
  [`method-not-allowed`](@/problems/method-not-allowed.md), where 0.6.0
  answers with a status and no body. A client that reads the status alone
  needs no change.
- **PostgreSQL 18 is the one release supported for the catalogs.** On
  PostgreSQL 17 or earlier the server still starts, and logs a warning
  such as `PostgreSQL 16 is not supported; 18 is`; `check` counts it in
  `catalog_problem` (see
  [what was tested](@/docs/postgres-catalog.md#what-was-tested-and-what-was-not)).
- **`backup` and `export parquet` take a bare directory name**, such as
  `backup-1`, made in the directory the command runs in.

## From 0.5.0 to 0.6.0

Release 0.6.0 refuses bodies that 0.5.0 stored, so the version moves from
0.5 to 0.6. Nothing stored changes until `recheck --apply` is run, and no
catalog moves.

- **A vCon with no `vcon` member is refused** with
  [`bad-version`](@/problems/bad-version.md), rule `4.1.1-present`: both
  drafts give the member no "(optional)" mark. A tenant whose producers do
  not write it yet sets `unversioned_vcons` to `accept` with
  `PUT /tenant/settings` and the body `{"unversioned_vcons":"accept"}`;
  such a vCon is then stored as 0.5.0 stored it, with a warning.
- **A 0.5.0 vCon with a member no draft defines is refused** with
  [`bad-extensions`](@/problems/bad-extensions.md) while its `extensions`
  lists no extension, rule `4.1.3-members`, and so is one whose member has
  an upper-case letter in its name (camel case, or a defined name but for
  case), rule `2.5-member-name`. The body `{"unlisted_members":"accept"}` stores them,
  with a warning. See
  [members no draft defines](@/docs/storing-vcons.md#members-no-draft-defines).
- **An attachment without `start` and an analysis without `type` are
  refused**, in a vCon of either draft: neither member has an "(optional)"
  mark, and the schema of each draft requires both.
- **A placeholder dialog of a consultative call that is not a `recording`
  or `incomplete` dialog is refused** (core-05 section 4.5).
- **A recording of two channels or more is refused unless its `parties`
  has one entry per channel**, rule `4.5.4-channels` (`4.3.4-channels` of
  draft -04), with [`bad-dialog`](@/problems/bad-dialog.md): the server
  now counts the channels of an inline WAV, FLAC, Ogg Opus, Ogg Vorbis or
  MP3 body from its header. A single `parties` index for a stereo file,
  the mix of both parties, was stored by 0.5.0; write `[0, 1]`, or one
  entry for each channel.
- **A tenant may have the files at a `url` fetched and checked**, with
  the new setting `url_fetch` (`off` while unset) and the operator's new
  [`[url_fetch]`](@/docs/configuration.md#files-at-a-url) table. Nothing
  is fetched until both are set.
- **`POST /vcons` and `PUT /vcons/{uuid}` answer with a JSON body** of
  the vCon's [warnings](@/docs/storing-vcons.md#warnings) when it has
  any, where 0.5.0 sent none. A vCon with none gets the answer 0.5.0
  gave. A client that ignores the body needs no change.
- **`vcon-server convert` sets `updated_at`** to the time of the
  conversion.
- **An operator may give a tenant's private key to the server**, in
  [`[decryption]`](@/docs/configuration.md#encrypted-vcons-a-tenant-s-key-opens),
  to have that tenant's encrypted vCons opened and the vCon inside
  checked; one the key does not open is refused with
  [`undecryptable`](@/problems/undecryptable.md). Without the table,
  encrypted vCons are stored or refused as in 0.5.0.
- **The vCons 0.5.0 stored stay as they were.** After the upgrade, run
  [`vcon-server recheck`](@/docs/command-line.md#recheck-stored-vcons)
  with the server stopped to list those the new rules refuse and the
  0.4.0 ones `convert` would rewrite; back up, then run it with `--apply`
  to store the rewrites.

On disk the upgrade is the binary alone: the catalogs stay at schema
version 17, a PostgreSQL database at schema version 22, and no format
changes. Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.6.0 and start it.

A downgrade is possible: install 0.5.0 again and start it on the same
data directory; it opens the data 0.6.0 wrote, and a version that
`recheck --apply` stored is a vCon of 0.5.0, which it reads. What 0.5.0
does not know comes out first:

- The `[url_fetch]` and `[decryption]` tables of the configuration file:
  0.5.0 refuses a configuration that holds a key it does not know.
- The settings `unversioned_vcons`, `unlisted_members` and `url_fetch` of
  each tenant that set one: `PUT /tenant/settings` with, for example, the
  body `{"unversioned_vcons":null}`. Release 0.5.0 reads the settings of a
  tenant that still has one as damaged, and holds that tenant to its
  strictest rules.

## From 0.4.27 to 0.5.0

Release 0.5.0 follows
[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/).
It refuses bodies that 0.4.27 stored, and its `vcon` library writes
another syntax, so the version moves from 0.4 to 0.5. The release 0.5.0
and the vCon syntax `"0.5.0"` of that draft are two things with one
number: this page writes "release 0.5.0" for the first and "a vCon of
0.5.0" for the second.

The catalogs stay at schema version 17, a PostgreSQL database at schema
version 22. A downgrade is possible: 0.4.27 opens a data directory or a
PostgreSQL catalog that 0.5.0 has served, and reads back every version
stored before the upgrade.

Read these five before you upgrade:

- **What is refused now that was stored before.** A create or a replace
  is answered 422 for a vCon that breaks a rule of the draft its `vcon`
  member names, for a signed or an encrypted vCon whose members and
  headers break the rules of its draft, and for an encrypted vCon in a
  tenant that requires a check of content. The three sections below list
  each case with its problem type:
  [what 0.5.0 refuses that 0.4.27 stores](#what-0-5-0-refuses-that-0-4-27-stores),
  [signed and encrypted vCons](#signed-and-encrypted-vcons-that-are-refused-after-0-4-27)
  and
  [encrypted vCons](#encrypted-vcons-that-are-refused-after-0-4-27).
  Fix each producer first. A vCon already stored is not checked again,
  and a vCon of 0.4.0 that keeps the rules of draft -04 is stored as
  before.
- **The `vcon` library writes `"vcon": "0.5.0"`.** `vcon::write` of
  release 0.5.0 writes the syntax of draft -05 only, with sessions and
  events, and its API changed with the draft, with no alias for what was
  removed; see
  [the object model of draft -05](@/docs/library.md#the-object-model-of-draft-05).
  The server writes into a vCon only when it erases a party, and it
  writes the syntax the vCon is stored in.
- **The tenant setting `encrypted_vcons`, `auto` while unset.** With
  `auto`, an encrypted vCon is stored as received unless the tenant's
  `analysis_sources` or `voice_metadata` is `require`, or the server's
  `signatures.require` is `true`; then it is refused. `accept` stores it
  whatever is in force, and `refuse` refuses every one. See
  [the tenant's settings](@/docs/tenant-administration.md#read-the-tenant-s-settings).
- **The configuration key `recording_law.acknowledged`, `false` while
  unset.** Each start of `serve` logs one `WARN` line on recording law
  until the configuration sets the key to `true`; the key changes nothing
  else. See [recording law](@/docs/configuration.md#recording-law).
- **The command `vcon-server convert`.** It prints the 0.5.0 syntax of
  the unsigned 0.4.0 vCon in a file and changes nothing stored: the
  upgrade migrates no stored vCon. It reads the server configuration, so
  it needs `--config`: `vcon-server convert --config
  /etc/vcon-server/vcon-server.toml old.json`. A `text` or `incomplete`
  dialog keeps only its sender in `parties`; a `recording` dialog keeps
  all its parties. See
  [convert a 0.4.0 vCon](@/docs/command-line.md#convert-a-0-4-0-vcon).

One thing changes on the listeners, with no setting: the key-exchange
group of a TLS 1.3 connection. Release 0.4.27 took the first group in the
client's list that it supports. Release 0.5.0 takes the strongest one,
wherever the client lists it: X25519MLKEM768 for a client that has it,
then secp384r1, then the first of X25519 and secp256r1 in the client's
order. A client without the hybrid group that sent an X25519 key share,
as OpenSSL 3.4 and earlier do by default, is asked for a secp384r1 share
and pays one more round trip; a monitor that expects X25519 on such a
connection reads secp384r1. See
[post-quantum TLS](@/docs/post-quantum-tls.md).

On disk the upgrade is the binary alone: the catalogs stay at schema
version 17, a PostgreSQL database at schema version 22, and no format
changes. Copy the data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.5.0 and start it.

To go back, install 0.4.27 again and start it on the same data directory;
it opens the data 0.5.0 wrote. Two things come out first, since 0.4.27
does not know them:

- The `[recording_law]` table of the configuration file: 0.4.27 refuses a
  configuration that holds a key it does not know.
- The setting `encrypted_vcons` of each tenant that set it:
  `PUT /tenant/settings` with the body `{"encrypted_vcons":null}`. Release
  0.4.27 reads the settings of a tenant that still has it as damaged, and
  holds that tenant to its strictest rules.

## Signed and encrypted vCons that are refused after 0.4.27

From release 0.5.0, the server checks the
members and headers of every signed or encrypted vCon it is asked to
store. A signature is judged by the version of the vCon it signs:
`"vcon": "0.5.0"` by section 6.2 of
[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/),
`"vcon": "0.4.0"` by section 5.2 of draft -04, and a vCon that does not
say its version by either. Release 0.4.27 stored these bodies; release
0.5.0 answers each with 422:

| What the body has | Problem type |
|---|---|
| A signature with neither `x5c` nor `x5u` in its `header` | [`missing-chain`](@/problems/missing-chain.md) |
| An `x5c` that is not an array of base64 strings, or an `x5u` that is not an https URL | [`bad-chain`](@/problems/bad-chain.md) |
| A signature with `alg` in neither header; an encrypted vCon with no `enc`, or no `alg` for a recipient | [`missing-algorithm`](@/problems/missing-algorithm.md) |
| A signature of a `0.5.0` vCon whose `alg` is `none` | [`alg-none`](@/problems/alg-none.md) |
| A parameter in two headers with two different values; in a `0.5.0` vCon, a parameter in both headers of a signature at all | [`repeated-header-parameter`](@/problems/repeated-header-parameter.md) |
| A signature with no `header` or no `signature`; a signature of a `0.4.0` vCon with no `protected` member; a signature of a `0.5.0` vCon with an empty one | [`bad-jws`](@/problems/bad-jws.md) |
| An encrypted vCon without `unprotected`, `recipients`, `iv`, `ciphertext` or `tag` | [`bad-jwe`](@/problems/bad-jwe.md) |

Two bodies that were refused before change their problem type. A signed
vCon whose `signatures` is not an array of objects answered
[`bad-payload`](@/problems/bad-payload.md) and answers `bad-jws`. An
encrypted vCon with no `unprotected` object answered
[`missing-uuid`](@/problems/missing-uuid.md) and answers `bad-jwe`.

Before you upgrade, check what your producers send:

- A producer that signs with a key found by `kid` alone, with no
  certificate, must add `x5c` or `x5u` to each signature's `header`. This
  holds with `signatures.require` on too.
- A producer of `0.5.0` vCons must sign with an algorithm other than
  `none`, and write each header parameter in one header.
- A producer of encrypted vCons must write each header parameter in one
  of the protected header, `unprotected` and a recipient's `header`: a
  parameter in two of them is refused with
  [`repeated-header-parameter`](@/problems/repeated-header-parameter.md)
  even when its values agree, as `enc` is in the encrypted example of
  draft -04.
- What sipnab signs and encrypts is stored as before, and so is the
  signed example of draft -04. The exception is a vCon
  signed by sipnab 0.5.217 or 0.5.218: those two releases put `x5c` in the
  protected header alone, where neither draft allows it, and such a vCon
  answers `missing-chain`. A later sipnab signs it again with `x5c` in
  `header`.

Nothing stored changes. A signed or encrypted vCon that an earlier release
stored is read, listed, searched, exported and erased as before, whatever
its headers hold; the rules apply to a create and to a replace. The exact
rules are on
[storing vCons](@/docs/storing-vcons.md#the-members-and-headers-of-a-signed-or-encrypted-vcon).

## Encrypted vCons that are refused after 0.4.27

From release 0.5.0, an encrypted (JWE) vCon
is refused with [`encrypted-refused`](@/problems/encrypted-refused.md)
(422) when a check that has to read a vCon is in force: the tenant's
setting `analysis_sources` or `voice_metadata` is `require`, or the
server's `signatures.require` is `true`: the server cannot read an
encrypted vCon. The answer names the setting in its `unchecked` member.

A tenant with none of the three is not affected: its encrypted vCons are
stored as before, and each store is now logged and counted in
`vcon_encrypted_vcons_total{outcome="stored_unchecked"}`.

To keep storing encrypted vCons unchecked in a tenant that has one of
those checks on, a tenant administrator sets `encrypted_vcons` to
`accept`: `PUT /tenant/settings` with the body
`{"encrypted_vcons":"accept"}`, as
[the tenant's settings](@/docs/tenant-administration.md#read-the-tenant-s-settings)
shows for any setting.

A vCon already stored is not touched. See
[encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons).

## What 0.5.0 refuses that 0.4.27 stores

Release 0.5.0 checks a vCon
against every rule of the draft its `vcon` member names (see
[storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft)),
where 0.4.27 checks the form, `uuid`, `created_at` and `critical` only.
Nothing changes for the vCons already stored: they are not checked again,
and are read, exported and erased as before. What changes is what a
producer may send. Each of these is stored by 0.4.27 and answered 422 by
0.5.0, with the rule's id and the place in the answer:

- **A body with `uuid` and `created_at` and none of `parties`, `dialog`,
  `analysis`, `attachments`, `sessions` and `events`**:
  [`no-form`](@/problems/no-form.md). Send `"parties": []`.
- **A signed or an encrypted vCon with one of those six members beside its
  `payload` or `ciphertext`**:
  [`ambiguous-form`](@/problems/ambiguous-form.md).
- **A `vcon` member that is neither `"0.4.0"` nor `"0.5.0"`**, such as
  `"0.3.0"` or `"0.0.1"`: [`bad-version`](@/problems/bad-version.md). A
  vCon with no `vcon` member is still taken, when it keeps the rules of
  either version.
- **A date that is not an RFC 3339 date and time**: `created_at`,
  `updated_at`, a `start`, an event's `time`. A date with no time, a time
  with no offset and a space in place of `T` are refused:
  [`bad-date`](@/problems/bad-date.md).
- **An index that names nothing**: a dialog's `parties`, an attachment's
  `party` or `dialog`, an analysis's `dialog`, and every other index, past
  the end of its array, negative, or written `7.0` or `"7"`:
  [`bad-index`](@/problems/bad-index.md).
- **An analysis with no `vendor`**:
  [`bad-analysis`](@/problems/bad-analysis.md), whatever the tenant's
  `analysis_sources` is. With `analysis_sources` set to `require`, an entry
  with no `dialog` is still
  [`analysis-unsourced`](@/problems/analysis-unsourced.md); in a vCon of
  0.5.0, `sessions`, `attachment` or `analysis` is a source too.
- **An attachment with no `party`**, or in a vCon of 0.4.0 with no
  `dialog`, and in one of 0.5.0 with neither `dialog` nor `session`:
  [`bad-attachment`](@/problems/bad-attachment.md).
- **A dialog with no `type`**, an `incomplete` dialog with no
  `disposition` or with content, a `recording` or `text` dialog with a
  `body` and no `mediatype`: [`bad-dialog`](@/problems/bad-dialog.md).
- **A `body` with no `encoding`**, a `url` with no `content_hash`, a `url`
  that is not `https`, a `content_hash` that is not an algorithm, a hyphen
  and a base64url digest, and a `content_hash` beside a `body` and no `url`
  that is not the hash of the body:
  [`bad-content`](@/problems/bad-content.md).
- **A `mediatype` with no slash**:
  [`bad-mediatype`](@/problems/bad-mediatype.md).
- **Both `redacted` and `amended`** (in 0.5.0, `redacted_from` and
  `amended_from`), a redaction link with no `type`, or a link with a `url`
  and no `content_hash`:
  [`bad-prior-version`](@/problems/bad-prior-version.md).
- **`parties`, `dialog`, `analysis` or `attachments` that is not an array
  of objects**: [`bad-member-type`](@/problems/bad-member-type.md).
- **In a vCon that says `"0.5.0"`**: a dialog or an event with no session
  ([`missing-session`](@/problems/missing-session.md)); `redacted`,
  `amended`, `group`, a `transfer` or `recording-set` dialog,
  `party_history` or `originator` in a dialog
  ([`not-in-version`](@/problems/not-in-version.md)); an event without the
  members of its type ([`bad-event`](@/problems/bad-event.md)); and a name
  in `critical` that `extensions` does not list
  ([`bad-extensions`](@/problems/bad-extensions.md)).
- **In a vCon that says `"0.5.0"`, a `redacted_strings` that is not a
  list of entries**, an entry with no `ref` or one outside 1 to 99999, two
  entries with one `ref`, or a `type` or an `orig` that is not a string:
  [`bad-redacted-string`](@/problems/bad-redacted-string.md). A redacted
  segment of a recording with no `start` or no `end`
  ([`bad-dialog`](@/problems/bad-dialog.md)), or with a `parties` that
  names no party ([`bad-index`](@/problems/bad-index.md)). A reference in
  the text, `__REDACTED_REF_` and digits, is never refused.
- **In a vCon that says `"0.5.0"`, for a tenant whose `voice_metadata` is
  `require`**: a dialog with `voice_signal` in a vCon whose `extensions`
  does not list `voice_signal`:
  [`voice-unspecified`](@/problems/voice-unspecified.md).
- **In a vCon that says `"0.4.0"`**: a dialog `type` other than
  `recording`, `recording-set`, `text`, `transfer` and `incomplete`, a
  member Table 1 of the draft forbids for the dialog's type, and a
  `party_history` entry without `party`, `time` or `event`
  ([`bad-dialog`](@/problems/bad-dialog.md),
  [`bad-index`](@/problems/bad-index.md),
  [`bad-date`](@/problems/bad-date.md)).

One thing changes for a vCon that is already stored, if it says
`"0.5.0"` and has `redacted_strings`: a reference with an entry,
`__REDACTED_REF_n`, is no longer read as text of the conversation. A
search does not match the reference, the masked view says `number
redacted`, `address redacted` or `name redacted` for a party's member that
holds one, and a Parquet export at the level `full` writes
`[redacted TYPE]` in its place. The stored bytes do not change, and a read
returns them as before.

The answer of `POST /vcons/{uuid}/erase-party`, and the `shared` member
of [`party-shared`](@/problems/party-shared.md), have two more lists,
`sessions` and `events`, which are empty for a vCon of 0.4.0. A vCon of
0.5.0 is erased by core-05's party model and marked `redacted_from`;
[per-party erasure](@/docs/per-party-erasure.md#a-vcon-of-0-5-0) has the
rules. A client that reads the answer with a closed list of members must
take the two.

To find what a producer sends that 0.5.0 refuses, send its vCons to a
server of release 0.5.0 on a data directory of its own, and read the
`rule` and `pointer` of each 422. The `vcon` library does the same check
without a server: `vcon::read::inspect`, or `vcon::rules::check` on a
parsed vCon.

## From 0.4.26 to 0.4.27

The upgrade is the binary alone: the catalogs stay at schema version 17, a
PostgreSQL database at schema version 22, and no format changes. Copy the
data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.4.27 and start it.

A downgrade is possible: install 0.4.26 again and start it on the same
data directory; it opens the data 0.4.27 wrote. Release 0.4.26 refuses a
`signatures.trusted_keys` file that holds an `RSA` key: take such keys out
before going back.

What is different in 0.4.27:

- **Signed vCons verify with `RS256`, and with `alg` in either header**
  (see [signed vCons](@/docs/configuration.md#signed-vcons)):
  `signatures.trusted_keys` takes `RSA` keys. Under `signatures.require`,
  a signed vCon whose signature object has no `header` member, or names a
  member in both headers, no longer verifies and is refused.
- **The `vcon` library writes a signature's `alg` in its protected
  header**, and refuses a signer whose `alg` is `none` (see
  [the vcon library](@/docs/library.md)).

## From 0.4.25 to 0.4.26

The upgrade is not the binary alone: the catalogs move to schema version
17, and a PostgreSQL database to schema version 22. Release 0.4.25 refuses
data that 0.4.26 has opened, so there is no downgrade except by the backup
taken before the upgrade. In this order:

1. **Stop every server.** With `catalog.backend = "postgres"`, `migrate`
   is refused while a server or a command holds the database's locks.
2. **Back up.** Copy the data directory, as in
   [copy the data directory](#copy-the-data-directory). With
   `catalog.backend = "postgres"`, also back up the database, with the
   bucket and the master key file, as
   [back it up](@/docs/postgres-catalog.md#back-it-up) says. That backup
   is the only way back.
3. **Install 0.4.26.** It brings every catalog in the data directory from
   schema version 16 to 17, each in one transaction: `server.sqlite` the
   first time `serve`, `check` or any other command opens it, and each
   tenant's catalog the first time that tenant's data is opened after it.
   The version adds one empty column to each audit log, for an erasure's
   fingerprint. No row is read or rewritten, so it takes no longer for a
   large log.
4. **On PostgreSQL, run `vcon-server migrate`** with the new binary before
   any server starts, as
   [after an upgrade from 0.4.5](@/docs/postgres-catalog.md#after-an-upgrade-from-0-4-5)
   shows. Its line says `"from":21` and `"to":22`. Until then a 0.4.26
   server stops with `the database schema is version 21, older than this
   binary's 22: run vcon-server migrate`.
5. **Start the server.**

To go back, stop every server, restore the data directory (and, on
PostgreSQL, the database) from the backup taken before the upgrade,
install 0.4.25 again and start it. Everything stored since that backup is
lost. Release 0.4.25 on a data directory that 0.4.26 has opened stops with
`the registry cannot be opened: … schema version 17 is not one this build
knows`, and on a database at version 22 with `the database schema is newer
than this binary (version 22, this binary 21): upgrade this server`.

What is different in 0.4.26:

- **The record of an erasure states a fingerprint** of the party it erased
  (see
  [the fingerprint of an erased party](@/docs/audit-log-records.md#the-fingerprint-of-an-erased-party)),
  and `vcon-server audit erasures-missing` finds the erasures, deletions
  and key revocations a restore undid.
- **A new route, `GET /metrics`**, for an operator key that holds the
  `metrics` scope alone (see [metrics](@/docs/http-api.md#metrics)).
- **Every record written before stays valid.** A record with no
  fingerprint keeps its line and its leaf, byte for byte, so a log and its
  checkpoints verify as they did.
- **A record that states a fingerprint is a leaf of a third form**
  (`vcon-server/audit-leaf/3`). A verifier from 0.4.25 or earlier reads
  such a line without the member, computes the leaf of form 1 or 2, and
  reports a break at the first erasure made after the upgrade. Export the
  log and verify it with a build that knows the member; do not take the
  break for tampering by itself.

## From 0.4.24 to 0.4.25

The upgrade is the binary alone: the catalogs stay at schema version 16, a
PostgreSQL database at schema version 21, and no format changes. Copy the
data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.4.25 and start it.

A downgrade is possible: install 0.4.24 again and start it on the same
data directory; it opens the data 0.4.25 wrote.

What is different in 0.4.25:

- **Nothing in the API, the configuration or the data.** The server is
  built with tokio-postgres 0.7.19, and the site has a how-to,
  [erase one party's data](@/docs/erase-party.md).

## From 0.4.23 to 0.4.24

The upgrade is the binary alone: the catalogs stay at schema version 16, a
PostgreSQL database at schema version 21, and no format changes. Copy the
data directory first, as in
[copy the data directory](#copy-the-data-directory), stop the server,
install 0.4.24 and start it.

A downgrade is possible: install 0.4.23 again and start it on the same
data directory; it opens the data 0.4.24 wrote. An erasure 0.4.24 made stays: 0.4.23 reads
the new version and has no route to erase again. Its audit log keeps the
`erase_party` records, and a 0.4.23 verifier checks them, since an action
is text in the record and its leaf form is unchanged.

What is different in 0.4.24:

- **A new route, `POST /vcons/{uuid}/erase-party`**, for a key with
  `delete` (see [per-party erasure](@/docs/per-party-erasure.md)). Nothing
  is erased unless it is called.

## From 0.4.22 to 0.4.23

The upgrade is not the binary alone: the catalogs move to schema version
16, and a PostgreSQL database to schema version 21. Release 0.4.22 refuses
data that 0.4.23 has opened, so there is no downgrade except by the backup
taken before the upgrade. In this order:

1. **Stop every server.** With `catalog.backend = "postgres"`, `migrate`
   is refused while a server or a command holds the database's locks.
2. **Back up.** Copy the data directory, as in
   [copy the data directory](#copy-the-data-directory). With
   `catalog.backend = "postgres"`, also back up the database, with the
   bucket and the master key file, as
   [back it up](@/docs/postgres-catalog.md#back-it-up) says. That backup
   is the only way back.
3. **Install 0.4.23.** It brings every catalog in the data directory from
   schema version 13 to 16, each in one transaction: `server.sqlite` the
   first time `serve`, `check` or any other command opens it, and each
   tenant's catalog the first time that tenant's data is opened after it.
   The versions add empty columns: the consent record and the renewal time
   of a vCon, and an audit record's purpose and signer. No row is read or
   rewritten, so it takes no longer for a large log.
4. **On PostgreSQL, run `vcon-server migrate`** with the new binary before
   any server starts, as
   [after an upgrade from 0.4.5](@/docs/postgres-catalog.md#after-an-upgrade-from-0-4-5)
   shows. Its line says `"from":18` and `"to":21`. Until then a 0.4.23
   server stops with `the database schema is version 18, older than this
   binary's 21: run vcon-server migrate`.
5. **Start the server.**

To go back, stop every server, restore the data directory (and, on
PostgreSQL, the database) from the backup taken before the upgrade,
install 0.4.22 again and start it. Everything stored since that backup is
lost. Release 0.4.22 on a data directory that 0.4.23 has opened stops with
`the registry cannot be opened: … schema version 16 is not one this build
knows`, and on a database at version 21 with `the database schema is newer
than this binary (version 21, this binary 18): upgrade this server`. It
also refuses a configuration with a key it does not know: take
`[signatures]` out before going back.

What is different in 0.4.23:

- **Every record written before stays valid.** An audit record with no
  purpose and no signer keeps its line and its leaf, byte for byte, so a
  log and its checkpoints verify as they did.
- **A record that states a purpose or a signer is a leaf of a second
  form** (`vcon-server/audit-leaf/2`; see
  [what a record states](@/docs/audit-log-records.md#what-a-record-states-about-a-read-and-a-store)).
  A verifier from 0.4.22 or earlier reads such a line without the new
  member, computes the leaf of the first form, and reports a break at
  `leaf` at the first record that states a purpose or a signer. Export the
  log and verify it with a build that knows the members; do not take the
  break for tampering by itself.
- **New settings are off until set.** The `[signatures]` table of the
  configuration (`trusted_keys` and `require`; see
  [signed vCons](@/docs/configuration.md#signed-vcons)), and four tenant
  settings a tenant administrator sets with `PUT /tenant/settings`:
  `consent_required`, `analysis_sources`, `voice_metadata` and
  `live_retention`, which are `false`, `off`, `off` and `off` until set.
  Nothing is refused or expires that was not.
- **A behavior that changes.** A tenant with trusted keys in
  `[signatures]` and `require` off now has each signed vCon it stores
  recorded as `verified` or `unverified`; nothing is refused that was not.

## From 0.4.21 to 0.4.22

The upgrade is the binary alone. The catalogs stay at schema version 13,
a PostgreSQL database at schema version 18, and the configuration is read
as it was, so `vcon-server migrate` has nothing to do. Back up as
[copy the data directory](#copy-the-data-directory) says, install 0.4.22
and start it. A downgrade is possible: install 0.4.21 again, and it opens
the same data.
Release 0.4.21 refuses a configuration with `profile` in `[tls]`, so take
that line out before you go back.

Two things are different in 0.4.22: `tls.profile = "cnsa2"` holds every
connection to the [CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md), and the
default stays `hybrid`; a tenant whose catalog was put back from an older
copy is answered 503 `audit-rolled-back`, not `unavailable`.

## From 0.4.20 to 0.4.21

The upgrade is the binary alone. The catalogs stay at schema version 13,
a PostgreSQL database at schema version 18, and the configuration is read
as it was, so `vcon-server migrate` has nothing to do. Back up as
[copy the data directory](#copy-the-data-directory) says, install 0.4.21
and start it. A downgrade is possible: install 0.4.20 again, and it opens
the same data.

One thing is different in 0.4.21: the log names each TLS key-exchange
group the listeners agree on, once per group since the start, so a client
that does not offer X25519MLKEM768 shows (see
[post-quantum key exchange](https://github.com/NormB/vcon-server/blob/main/SECURITY.md#post-quantum-key-exchange)).

## From 0.4.19 to 0.4.20

The upgrade is not the binary alone: the catalogs move to schema version
13, and a PostgreSQL database to schema version 18. Release 0.4.19 refuses
data that 0.4.20 has opened, so there is no downgrade except by the backup
taken before the upgrade. The configuration is read as it was. In this
order:

1. **Stop every server.** With `catalog.backend = "postgres"`, `migrate`
   is refused while a server or a command holds the database's locks.
2. **Back up.** Copy the data directory, as in
   [copy the data directory](#copy-the-data-directory). With
   `catalog.backend = "postgres"`, also back up the database, with the
   bucket and the master key file, as
   [back it up](@/docs/postgres-catalog.md#back-it-up) says. That backup
   is the only way back.
3. **Install 0.4.20.** It brings every catalog in the data directory from
   schema version 11 to 13, each in one transaction: `server.sqlite` the
   first time `serve`, `check` or any other command opens it, and each
   tenant's catalog the first time that tenant's data is opened after it.
   Version 12 adds a tenant catalog's storage counter, with no row until
   the server first counts the tenant. Version 13 makes every audit log a
   hash tree: each new record has its place and its leaf. No record
   written before the upgrade is changed; a log's first record after it,
   `audit_chain_start`, counts them.
4. **On PostgreSQL, run `vcon-server migrate`** with the new binary before
   any server starts, as
   [after an upgrade from 0.4.5](@/docs/postgres-catalog.md#after-an-upgrade-from-0-4-5)
   shows. Its line says `"from":16` and `"to":18`. Version 17 adds each
   tenant's storage counter and the table of tenant limits, and version 18
   the hash tree of every audit log and the tables of its signed
   checkpoints (see
   [schema versions](@/docs/postgres-catalog.md#schema-versions)). Until
   then a 0.4.20 server stops with `the database schema is version 16,
   older than this binary's 18: run vcon-server migrate`.
5. **Start the server.**

To go back, stop every server, restore the data directory (and, on
PostgreSQL, the database) from the backup taken before the upgrade,
install 0.4.19 again and start it. Everything stored since that backup is
lost. Release 0.4.19 on a data directory that 0.4.20 has opened stops with
`the registry cannot be opened: … schema version 13 is not one this build
knows`, and on a database at version 18 with `the database schema is newer
than this binary (version 18, this binary 16): upgrade this server`. It
also refuses a configuration with a key it does not know: remove
`[search]`, `[audit]`, `[limits.rate]`, `[limits.quota]`,
`key_wrap.idle_close_after` and `key_wrap.max_open_tenants` before going
back.

Two other things are different in 0.4.20:

- **`mcp` and `tui` take their client file with `--client`.** `--config`
  names the server configuration file on every command, before or after
  it. On `mcp` and `tui`, `--config` still names the client file and prints
  a warning, up to this release; a later one may refuse it. See
  [move mcp and tui to --client](@/docs/command-line.md#move-mcp-and-tui-to-client).
- **New settings are off until configured.** Request rates
  (`[limits.rate]`), a storage quota (`[limits.quota]`), text search
  (`[search]`) and the bounds on open tenants
  (`key_wrap.idle_close_after`, `key_wrap.max_open_tenants`) change
  nothing until set. The job that signs checkpoints of the audit logs
  runs without a setting, every 60 seconds unless
  `audit.checkpoint_interval` says otherwise; see
  [checkpoints and signing keys](@/docs/http-api.md#checkpoints-and-signing-keys).

## From 0.4.18 to 0.4.19

The upgrade is not the binary alone: the catalogs move to schema version
11, and a PostgreSQL database to schema version 16. Release 0.4.18 refuses
data that 0.4.19 has opened, so there is no downgrade except by the backup
taken before the upgrade. The configuration is read as it was. In this
order:

1. **Stop every server.** With `catalog.backend = "postgres"`, `migrate`
   is refused while a server or a command holds the database's locks.
2. **Back up.** Copy the data directory, as in
   [copy the data directory](#copy-the-data-directory). With
   `catalog.backend = "postgres"`, also back up the database, with the
   bucket and the master key file, as
   [back it up](@/docs/postgres-catalog.md#back-it-up) says. That backup
   is the only way back.
3. **Install 0.4.19.** It brings every catalog in the data directory from
   schema version 10 to 11, each in one transaction: `server.sqlite` the
   first time `serve`, `check` or any other command opens it, and each
   tenant's catalog the first time that tenant's data is opened after it.
   `server.sqlite` gains, for each tenant, the columns of a key that a key
   backend wrapped, NULL for every tenant there is; every tenant stays
   under the master key file.
4. **On PostgreSQL, run `vcon-server migrate`** with the new binary before
   any server starts, as
   [after an upgrade from 0.4.5](@/docs/postgres-catalog.md#after-an-upgrade-from-0-4-5)
   shows. Its line says `"from":15` and `"to":16`. Version 16 adds the
   columns of a key backend to `tenant` and `registry_key`, NULL in every
   row there is (see
   [schema versions](@/docs/postgres-catalog.md#schema-versions)). Until
   then a 0.4.19 server stops with `the database schema is version 15,
   older than this binary's 16: run vcon-server migrate`.
5. **Start the server.**

To go back, stop every server, restore the data directory (and, on
PostgreSQL, the database) from the backup taken before the upgrade,
install 0.4.18 again and start it. Everything stored since that backup is
lost. Release 0.4.18 on a data directory that 0.4.19 has opened stops with
`the registry cannot be opened: … schema version 11 is not one this build
knows`, and on a database at version 16 with `the database schema is newer
than this binary (version 16, this binary 15): upgrade this server`. It
also refuses a configuration with a `[key_wrap]` table, because an unknown
key is an error there: remove the table before going back.

Three other things are different in 0.4.19:

- **A server with local object storage shares disk syncs again.** 0.4.18
  servers on local object storage synced every tenant commit inside the
  commit, so each request of a tenant waited for every other request's
  sync. 0.4.19 shares the syncs again. Each answered request is on disk as
  before. Servers with objects in a bucket, or on PostgreSQL, were not
  affected. See [durability](@/docs/durability.md).
- **A `[key_wrap]` table names the root key's backend.** It is optional.
  `key_wrap.backend` takes only `file`, the master key file, and
  `key_wrap.start_parallel` sets how many tenant keys a start unwraps at
  once, 8 unless configured. See
  [configuration](@/docs/configuration.md).
- **`rekey master --to-backend file` moves the registry root to a key
  file.** Every tenant key moves under the new master key file. See
  [key rotation](@/docs/command-line.md#key-rotation).

## From 0.4.17 to 0.4.18

For a deployment with its catalogs in the data directory, the upgrade is
the binary alone. No stored data, configuration or schema changes there:
the catalogs keep schema version 10. A downgrade is possible: 0.4.17 opens
a data directory that 0.4.18 has served. Copy the data directory before
the upgrade all the same, as in
[copy the data directory](#copy-the-data-directory).

A deployment with `catalog.backend = "postgres"` moves its database from
schema version 14 to 15, and there is no downgrade for it: 0.4.17
refuses a database at version 15.
Version 15 adds the tables `pending_tenant`, `pending_file` and `lease`,
each empty (see
[schema versions](@/docs/postgres-catalog.md#schema-versions)). In this
order:

1. **Stop every server.** `migrate` is refused while a server or a command
   holds the database's locks.
2. **Back up the database**, with the bucket and the master key file, as
   [back it up](@/docs/postgres-catalog.md#back-it-up) says. That backup
   is the only way back.
3. **Install 0.4.18**, then run `vcon-server migrate` with it, as
   [after an upgrade from 0.4.5](@/docs/postgres-catalog.md#after-an-upgrade-from-0-4-5)
   shows. Its line says `"from":14` and `"to":15`. Until then a 0.4.18
   server stops with `the database schema is version 14, older than this
   binary's 15: run vcon-server migrate`. A `migrate` that fails part way
   stops at the last version it finished, and running `migrate` again
   continues from there; the backup is still the way back.
4. **Start the server.**

To go back, stop every server, restore the database from the backup taken
before `migrate`, install 0.4.17 again and start it. Everything stored
since that backup is lost. A 0.4.17 server on a database at version 15
stops with `the database schema is newer than this binary (version 15,
this binary 14): upgrade this server`.

Four other things are different in 0.4.18:

- **Several servers can serve one PostgreSQL database.** Each runs 0.4.18
  on a host of its own, with a data directory of its own and the same
  master key file, `[catalog.postgres]` and bucket; one of them at a time
  runs the purge sweep, and one the pack run, for all. A server of 0.4.17
  or earlier serves a database alone, so it is refused beside a server of
  0.4.18 and a server of 0.4.18 is refused beside it: upgrade every server
  of a database together, as above. Every time one server writes and
  another judges is the database's clock; a time that 0.4.17 or earlier
  wrote keeps that server's clock. See
  [several servers on one database](@/docs/postgres-catalog.md#several-servers-on-one-database).
- **A stop waits for a running purge sweep or pack run.** The run ends
  after the tenant it is on, then the server releases the data directory
  and logs `stopped`, so a stop can take as long as one tenant's purge or
  pack step. Under systemd, add `TimeoutStopSec=10min` to the unit, as
  [the unit in getting started](@/docs/getting-started.md#start-it-with-systemd)
  does, so that systemd does not kill the server after its default 90
  seconds; then run `systemctl daemon-reload`. See
  [stopping](@/docs/operations.md#stopping).
- **An older Parquet manifest stays for the reader grace.** A start-up, a
  delete or a sweep no longer removes it inside
  `storage.parquet.reader_grace`, unless a purge rewrites a pack file it
  names. See [Parquet storage](@/docs/parquet-storage.md).
- **The library has a `KeyWrap` trait.** `vcon_server::key_wrap` holds
  `KeyWrap` and `FileWrap`, the master key file backend the server uses.
  Stored data is unchanged.

## From 0.4.16 to 0.4.17

There is no downgrade from 0.4.17 for a data directory: release 0.4.16
refuses one that 0.4.17 has opened. Copy the data directory before the
upgrade, as in [copy the data directory](#copy-the-data-directory); that
copy is the only way back. The configuration is read as it was, and no
`vcon-server migrate` is needed. Three things are different in 0.4.17:

- **The catalogs move to schema version 10.** The new binary brings every
  catalog in the data directory from schema version 9 to 10, each in one
  transaction: `server.sqlite` the first time `serve`, `check` or any other
  command opens it, and each tenant's catalog the first time that tenant's
  data is opened after it. Every audit log gains the mark of the records a
  count made, the only ones a later count adds to; see
  [counted records](@/docs/audit-logs.md#counted-records). Release 0.4.16
  then stops with `the registry cannot be opened: … schema version 10 is
  not one this build knows`. With `catalog.backend = "postgres"` the
  database stays at schema version 14: the upgrade there is the binary
  alone. A downgrade is possible there: 0.4.16 opens a database that 0.4.17
  has served.
- **A tenant's SQLite catalog serves concurrent writes and reads faster.**
  Commits of a tenant made at once share one disk sync, and every request
  is still answered only after its commit is on disk. See
  [durability](@/docs/durability.md).
- **A failed disk sync stops the tenant until a restart.** After a sync
  of a tenant's catalog fails, that tenant's requests are answered
  `internal` until the server is restarted. See
  [when a sync fails](@/docs/durability.md#when-a-sync-fails).

## From 0.4.15 to 0.4.16

The upgrade is the binary alone. No stored data, configuration or schema
changes: the catalogs in the data directory keep schema version 9, and a
PostgreSQL catalog keeps version 14, so no `vcon-server migrate` is
needed. A downgrade is possible: 0.4.15 opens a data directory or a
PostgreSQL database that 0.4.16 has served. Copy the data directory, or
back up the database, before the upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). One thing is
different in 0.4.16:

- **Quitting the terminal UI no longer waits for a request under way.**
  Quitting while the server had not yet answered a request could hold the
  exit for up to the request's 15 s timeout; the UI now ends every request
  under way and exits at once. See [use it](@/docs/tui.md#use-it).

## From 0.4.14 to 0.4.15

For a deployment with its catalogs in the data directory, the upgrade is
the binary alone. No stored data, configuration or schema changes there:
the catalogs keep schema version 9. A downgrade is possible: 0.4.14 opens
a data directory that 0.4.15 has served. Copy the data directory before
the upgrade all the same, as in
[copy the data directory](#copy-the-data-directory).

A deployment with `catalog.backend = "postgres"` moves its database from
schema version 13 to 14, and there is no downgrade for it: 0.4.14 refuses
a database at version 14.
Version 14 adds the table `pending_write`, empty, and the column
`removing` to `tenant_lock`, false for every row (see
[schema versions](@/docs/postgres-catalog.md#schema-versions)). In this
order:

1. **Stop the server.** `migrate` is refused while a server or a command
   holds the database's locks.
2. **Back up the database**, with the bucket and the master key file, as
   [back it up](@/docs/postgres-catalog.md#back-it-up) says. That backup
   is the only way back.
3. **Install 0.4.15**, then run `vcon-server migrate` with it, as
   [after an upgrade from 0.4.5](@/docs/postgres-catalog.md#after-an-upgrade-from-0-4-5)
   shows. Its line says `"from":13` and `"to":14`. Until then a 0.4.15
   server stops with `the database schema is version 13, older than this
   binary's 14: run vcon-server migrate`. A `migrate` that fails part way
   stops at the last version it finished, and running `migrate` again
   continues from there; the backup is still the way back.
4. **Start the server.**

To go back, stop the server, restore the database from the backup taken
before `migrate`, install 0.4.14 again and start it. Everything stored
since that backup is lost. A 0.4.14 server on a database at version 14
stops with `the database schema is newer than this binary (version 14,
this binary 13): upgrade this server`.

Four other things are different in 0.4.15:

- **Reads that arrive together share one disk sync of their audit
  records.** Each read is still answered only after its own record is on
  disk. See [scale numbers](@/docs/scale.md).
- **On PostgreSQL, a read no longer waits for a write of its tenant to
  start.** See
  [reads while the tenant is written](@/docs/scale.md#reads-while-the-tenant-is-written).
- **Stores and reads cost the server less CPU** with the SQLite catalog.
  Nothing is to be configured.
- **A read that races its tenant's removal is no longer answered as
  damaged.** With several servers on one PostgreSQL database, such a read
  could fail with `A stored version is damaged`; the tenant is now
  refused as a removed tenant's from the removal's first step.

## From 0.4.13 to 0.4.14

The upgrade is the binary alone. No stored data, configuration or schema
changes: the catalogs in the data directory keep schema version 9, and a
PostgreSQL catalog keeps version 13. A downgrade is possible: 0.4.13 opens
a data directory that 0.4.14 has served. Copy the data directory before
the upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). Three things are
different in 0.4.14:

- **A read during a pack run no longer reports an intact vCon as
  damaged.** With Parquet storage on, a read that met its version's first
  pack failed with `A stored version is damaged`; it now reads the version
  again from its pack file. See
  [Parquet storage](@/docs/parquet-storage.md#check-that-the-server-packs-its-objects).
- **This release contains security fixes. Please update.** Nothing is to be
  configured.
- **url 2.5.9 and parquet 60.2.0** are in the build.

## From 0.4.12 to 0.4.13

The upgrade is the binary alone. No stored data, configuration or schema
changes: the catalogs in the data directory keep schema version 9, and a
PostgreSQL catalog keeps version 13. A downgrade is possible: 0.4.12 opens
a data directory that 0.4.13 has served. Copy the data directory before
the upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). One thing is
different in 0.4.13:

- **Answers no longer wait for the client's acknowledgement.** The server
  sets TCP_NODELAY on each connection, so a short answer is sent at once.
  In the scale pilot of 10,000 vCons with 8 clients, the slowest one read
  in a hundred took 50.4 ms or more without it and 4.9 ms or more with it
  (read p99). Nothing is to be configured. See
  [scale numbers](@/docs/scale.md).

## From 0.4.11 to 0.4.12

The upgrade is the binary alone. No stored data, configuration or schema
changes: the catalogs in the data directory keep schema version 9, and a
PostgreSQL catalog keeps version 13. A downgrade is possible: 0.4.11 opens
a data directory that 0.4.12 has served. Copy the data directory before
the upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). One thing is
different in 0.4.12:

- **A secret file another account owns is refused without that account's
  uid.** The error says "the file is owned by another user" where 0.4.11
  named the owner's uid; it still names the uid the server runs as and the
  `chown` to run. See [secret files](@/docs/configuration.md#secret-files).

## From 0.4.10 to 0.4.11

The upgrade is the binary alone. No stored data, configuration or schema
changes: the catalogs in the data directory keep schema version 9, and a
PostgreSQL catalog keeps version 13. A downgrade is possible: 0.4.10 opens
a data directory that 0.4.11 has served. Copy the data directory before
the upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). One thing is
different in 0.4.11:

- **The problem `type` is a list that may grow.** In openapi.json, the
  `type` member of a problem document carries
  `"x-vcon-server-open-enum": true`; release 0.4.10 does not mark it. A
  client handles a problem type it does not know by the response's status
  code. See
  [problem types and open lists](@/docs/stability.md#problem-types-and-open-lists).

## From 0.4.9 to 0.4.10

The upgrade is the binary alone. No stored data, configuration or schema
changes: the catalogs in the data directory keep schema version 9, and a
PostgreSQL catalog keeps version 13. A downgrade is possible: 0.4.9 opens a
data directory that 0.4.10 has served. Copy the data directory before the
upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). One thing is
different in 0.4.10:

- **A server whose log reader stops reading goes on answering.** It keeps the
  lines on a queue, and drops and counts those that find it full. See
  [when the log's reader goes away](@/docs/operations.md#when-the-log-s-reader-goes-away).

## From 0.4.8 to 0.4.9

The upgrade is the binary alone. No stored data, configuration or schema
changes: the catalogs in the data directory keep schema version 9, and a
PostgreSQL catalog keeps version 13. A downgrade is possible: 0.4.8 opens a
data directory that 0.4.9 has served. Copy the data directory before the
upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). One thing is
different in 0.4.9:

- **A server whose standard error is closed goes on answering.** It drops
  the log lines it cannot write. See
  [when the log's reader goes away](@/docs/operations.md#when-the-log-s-reader-goes-away).

## From 0.4.7 to 0.4.8

The upgrade is the binary alone. No stored data, configuration or schema
changes: the catalogs in the data directory keep schema version 9, and a
PostgreSQL catalog keeps version 13. A downgrade is possible: 0.4.7 opens a
data directory that 0.4.8 has served. Copy the data directory before the
upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). Two things are
different in 0.4.8:

- **The console opens a vCon by the server's masked view.** Opening a vCon
  in the [console](@/docs/console.md#open-a-vcon-masked) is recorded as
  `read_masked`, not `read`, and finding one in its Legal view as
  `legal_read_masked`, not `legal_read`; an alert or a report that counts
  console opens needs the new names. Reload a console page that was open
  during the upgrade.
- **The audit log has a new action, `legal_read_masked`.** Each read of a
  vCon's [masked view](@/docs/http-api.md#masked-view) through a legal
  route is recorded under it, so an alert, a report or a filter that lists
  actions needs it.

## From 0.4.6 to 0.4.7

The upgrade is the binary alone. No stored data, configuration or schema
changes: the catalogs in the data directory keep schema version 9, and a
PostgreSQL catalog keeps version 13. A downgrade is possible: 0.4.6 opens a
data directory that 0.4.7 has served. Copy the data directory before the
upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). Two things are
different in 0.4.7:

- **The audit log has a new action, `read_masked`.** Each read of a vCon's
  [masked view](@/docs/http-api.md#masked-view) is recorded under it, so
  an alert, a report or a filter that lists actions needs it.
- **`serving` is logged before the first purge sweep's line.** Release
  0.4.6 could log the sweep's line first; see
  [logs](@/docs/operations.md#logs).

## From 0.4.5 to 0.4.6

For a deployment with its catalogs in the data directory, the upgrade is
the binary alone. No stored data and no schema changes: the catalogs keep
schema version 9. A 0.4.5 configuration is read as it was. A downgrade is
possible: 0.4.5 opens a data directory that 0.4.6 has served. Copy the
data directory before the upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). Two things are
different in 0.4.6:

- **The release binaries hold the PostgreSQL catalog preview.** They are
  built with the `postgres` cargo feature, and are about 2 MB larger. The
  feature does nothing until `catalog.backend` is `"postgres"`. Read
  [the limits of the preview](@/docs/postgres-catalog.md#the-limits-of-the-preview)
  before setting it.
- **A deployment that set `catalog.backend = "postgres"` on 0.4.5 runs
  `vcon-server migrate` first.** On 0.4.5 its server stopped at start.
  Release 0.4.6 serves from the database, which is empty of tenants: the
  tenants of the data directory are not in it. The preview's schema goes
  from version 6 to 13, so run `migrate` with the new binary before the
  first start, as
  [after an upgrade from 0.4.5](@/docs/postgres-catalog.md#after-an-upgrade-from-0-4-5)
  shows.

## From 0.4.4 to 0.4.5

The upgrade is the binary alone. No stored data and no schema changes: the
catalogs keep schema version 9, and the
[PostgreSQL preview](@/docs/postgres-catalog.md) keeps schema version 6. A
0.4.4 configuration is read as it was. A downgrade is possible: 0.4.4
opens a data directory that 0.4.5 has served. Copy the data directory
before the upgrade all the same, as in
[copy the data directory](#copy-the-data-directory). Three things look
different after the upgrade:

- **The terminal UI's last line names only the keys that act.** On each
  screen of [`vcon-server tui`](@/docs/tui.md) the last line lists the
  keys that do something in the state shown: `? help  q quit` while
  connecting or loading, `r refresh  ? help  q quit` for an empty tenant
  or a failure, no `n more` when every vCon is read, and no
  `j down  k up` for a list of one. Release 0.4.4 showed the list's keys
  on each of these screens.
- **Two failure screens say what can be done.** For an operator key, and
  for a key without the `read` scope, the screen says `Press q to quit.`
  where 0.4.4 said `Press r to try again, or q to quit.`: `r` cannot read
  another key. While a message stands in place of the list, the keys that
  select and open do nothing.
- **`expires_at` of a new key is a whole second.** A key made by 0.4.5
  has an expiry with no fraction of a second, such as
  `2027-02-10T12:00:00Z`, and the answer that makes it is 136 bytes. A
  key made by 0.4.4 keeps the expiry it has, which may carry a fraction
  of a second, so a client must still read both forms. See
  [set a key's expiry](@/docs/tenant-administration.md#set-a-key-s-expiry-and-see-when-it-was-last-used).

## From 0.4.3 to 0.4.4

There is no downgrade from 0.4.4: release 0.4.3 refuses a data directory
that 0.4.4 has opened. Copy the data directory before the upgrade, as in
[copy the data directory](#copy-the-data-directory); that copy is the
only way back. A 0.4.3 configuration is read as it was. Four things need
a look before the upgrade:

- **The catalogs change.** See
  [schema version 9](#schema-version-9-and-no-way-back-without-the-copy)
  first.
- **New keys expire.** A key made by 0.4.4 expires 90 days after it is
  made, unless its request names 1 to 365 days or asks for no expiry.
  Keys that exist keep working with no expiry. See
  [keys made before the upgrade have no expiry](#keys-made-before-the-upgrade-have-no-expiry).
- **A request that carries both a key and the session cookie is
  refused.** Every route answers 400
  [`key-and-session`](@/problems/key-and-session.md) to a request with an
  `Authorization` header and a cookie named `__Host-vcs_session`. No
  release before 0.4.4 set that cookie, so a client is affected only if
  it sends a cookie of that name itself.
- **Sessions and users have no sign-in method.** 0.4.4 keeps users,
  memberships and sessions, and nothing in it starts a session, so nobody
  can sign in as a user; API keys work as before. The
  [status](@/docs/status.md) page says what is built.

### Schema version 9, and no way back without the copy

The new binary brings every catalog from schema version 4 to schema version
9, each in one transaction: `server.sqlite` the first time `serve`, `check`
or any other command opens it, and each tenant's catalog the first time
that tenant's data is opened after it. A catalog whose change fails stays
whole at version 4, and the command says why.

- `server.sqlite` gains two tables, `user_account` and `membership`, for
  [users and memberships](@/docs/users-and-memberships.md). Both start
  empty.
- The `tenant` table of `server.sqlite` gains the column `role_cap`, for a
  tenant's [role cap](@/docs/roles-and-scopes.md). It starts empty for every
  tenant: no cap, so every tenant role may be granted, as before.
- `server.sqlite` gains the table `tenant_setting`, for the settings a
  [tenant's administrator](@/docs/tenant-administration.md) sets. It starts
  empty: every tenant has every default.
- `server.sqlite` gains the table `session`, for the
  [sessions](@/docs/session-origin.md) of users who signed in. It starts
  empty, and holds the SHA-256 of each session's id and of its CSRF
  token, never the id or the token.
- The `api_key` table of `server.sqlite` gains the columns `expires_at`
  and `last_used_at`. Both start empty for every key there is: no expiry,
  and no last-used time until the key's next request.
- Every audit log, the admin log and each tenant's, can hold a record
  with no status. A log at schema version 4 could not. Release 0.4.3
  writes one for a listener that filled (`listener_full`), and at version 4
  keeps the number 0 in the place of its status. The upgrade writes each log again,
  with no status where a 0 was, under the same sequence numbers, whether or
  not the log holds such a record. `audit export` and `GET /audit` showed
  `null` for such a record before and show `null` after. The copy takes
  time in proportion to the number of records in the log, and while it runs
  the catalog file and its `-wal` file hold both copies: before you start,
  have free space of at least twice the size of the largest catalog file.

Release 0.4.3, and every release before it, refuses a catalog at schema
version 9. Once the new binary has opened a data directory, 0.4.3's
`check`, `serve` and every other command stop with `vcon-server: the
registry cannot be opened: opening /var/lib/vcon-server/server.sqlite
failed: schema version 9 is not one this build knows`. There is no
downgrade. The only way back is the copy of the data directory taken
before the upgrade, as in
[go back to the old version](#go-back-to-the-old-version); everything
stored after the copy is lost. Before you install the new binary, keep:

- a copy of the data directory, taken with the server stopped, as in
  [copy the data directory](#copy-the-data-directory);
- the master key, apart from that copy;
- the configuration file, and the TLS certificate and its key;
- the 0.4.3 binary, to go back to.

With the [PostgreSQL catalog preview](@/docs/postgres-catalog.md), the
database's schema goes from version 1 to version 6, and only
`vcon-server migrate` changes it: run it after you install the new binary
and before you start a server. Until then a server stops with `the database
schema is version 1, older than this binary's 6: run vcon-server migrate`.
Version 2 adds the same two tables and lets both audit tables hold no
status, version 3 adds the role cap's column to the tenant table, version
4 adds the table of the settings a tenant's administrator sets, version
5 adds the table of sessions, and version 6 adds the two columns of a
key's expiry and last-used time. A 0.4.3
binary refuses a database at version 2, 3, 4, 5 or 6 as `newer than this
binary`; the way back is a copy of the database taken before `migrate`.

### Keys made before the upgrade have no expiry

From this version a new key expires. `key create`, `POST
/admin/tenants/{id}/keys`, `POST /tenant/keys` and the MCP tool
`admin_key_create` make a key that expires 90 days after it is made,
unless the request names 1 to 365 days or asks for no expiry. A request
by an expired key is answered `401`
[`key-expired`](@/problems/key-expired.md).

The upgrade changes no key that exists. Every key made by 0.4.3 or
earlier keeps working after the upgrade with no expiry, and `key list`
shows its `expires_at` as `null`. No client is refused because of the
upgrade. To put such a key under an expiry, make a new key, move the
client to it and revoke the old one, as in
[rotate keys](@/docs/rotate-keys.md).

A script that makes a key and never replaces it stops working 90 days
later. Either replace its key on a schedule shorter than the key's life,
or make its key with `--no-expiry` (`"no_expiry": true` over HTTP). To
refuse keys with no expiry, set `no_expiry = false` in the `[keys]` table
of the [configuration](@/docs/configuration.md); keys made earlier are
not changed by that setting.

## From 0.4.2 to 0.4.3

The upgrade is the binary alone: the catalogs keep their schema version. A
downgrade is possible: 0.4.2 opens a data directory that 0.4.3 has served,
and a 0.4.2 configuration is read as it was. Four things need a look before it, and a
fifth is new and optional.

- **Readers of the audit log.** The console marks each Reveal, so a
  tenant's log holds `reveal_parties`, `reveal_subject`, `reveal_dialog`,
  `reveal_analysis`, `reveal_links`, `reveal_all` and `reveal_audio`
  where 0.4.2 wrote `read`, and the `legal_reveal_` actions with the same
  seven endings where it wrote `legal_read`. Before you install the new
  binary, add the fourteen names to any rule, parser or report that lists
  actions; see [reveals](@/docs/audit-logs.md#reveals).
- **A proxy that passes the console's paths by name.** The console has two
  more files, `/console/player.html` and `/console/player.js`, for its
  [recording player](@/docs/console.md#play-a-recording). Pass both, and
  pass each answer's `Content-Security-Policy` header unchanged: the
  player's page has a policy of its own.
- **Clients that hold many connections, or hold them long.**
  The server now holds at most 512 connections on a
  listener, closes one that has waited 120 seconds for its next request
  (an HTTP/2 connection after a GOAWAY frame), and closes one whose TLS
  handshake takes more than 10 seconds or whose request head more than 30.
  An HTTP client opens a new connection when it finds one closed, so most
  need no change. Before you install the new binary, count the connections
  your clients and proxies hold open at once: for more than 512, set
  `limits.connections`, and keep the process's limit on open files above
  it. A proxy that keeps idle connections to the server should keep them
  for less than 120 seconds, or `limits.timeouts.idle` should be raised
  above the proxy's own time. An idle HTTP/1.1 connection is kept up to
  120 seconds. To close idle connections
  sooner, for example after 30 seconds, set `idle = 30` in
  `[limits.timeouts]`; to keep them as long as the key allows, set
  `idle = 3600`. `limits.timeouts.head` covers only a request head that
  has begun. A reader of the audit
  log that knows a fixed list of actions must add `listener_full`, and
  must take `null` as that action's `status`. See
  [connection limits](@/docs/configuration.md#connection-limits).
- **A proxy or a monitor that holds the console's headers, and readers of
  the audit log.** Both `Content-Security-Policy` values of the console
  now end with `; report-uri /console/csp-report`. A check that compares
  either policy byte for byte needs the new value; a proxy that passes only
  listed paths must pass `POST /console/csp-report`, which takes no key. A
  reader of the audit log that knows a fixed list of actions must add
  `csp_report`. See
  [reports of a broken policy](@/docs/console.md#reports-of-a-broken-policy).
- **The operator listener, if you turn it on.** A configuration without an
  `[operator]` table serves as before: one listener, both kinds of key.
  With the table, operator keys work only at the new address, so every
  script, client file and console bookmark that uses one must move there,
  and a proxy rule that passes `/admin/` on the public name can go. The
  audit log gains the action `wrong_listener`. See
  [the operator listener](@/docs/operator-listener.md).

## From 0.4.1 to 0.4.2

Nothing in 0.4.2 needs a step of its own: the steps below, with the new
binary, are the whole upgrade. The catalogs keep their schema version. A
downgrade is possible: 0.4.1 opens a data directory that 0.4.2 has served,
and the configuration and the HTTP API's routes are as they were. `vcon-server migrate` is new and
is for the [PostgreSQL catalog preview](@/docs/postgres-catalog.md) only; a
server with the default catalogs does not run it.

Two things look different after the upgrade. The
[console](@/docs/console.md) opens a vCon masked, and shows its text only
after a reveal, which the audit log records as a read. Its page loads one
more file, `/console/format.js`, so a proxy that passes the console's paths
by name must pass that one too. And the binary has a new command,
[`vcon-server tui`](@/docs/tui.md).

## From 0.4.0 to 0.4.1: the secret-file rule

From 0.4.1, every file that holds a secret is held to one rule: the master
key, the TLS key, the S3 and export secret access key files, the PostgreSQL
password and client key, and the MCP stdio key file (see
[secret files](@/docs/configuration.md#secret-files)). A file that other
users may read, or that its group may change, or that another user owns, now
stops the server at start, and stops each command that reads it.
**This is a breaking change:** a host whose
master key is `0644` starts under 0.4.0 and does not start under 0.4.1.

Before you install the new binary, list the mode and the owner of each
secret file the configuration names. The master key and the TLS key, as the
configuration of [getting started](@/docs/getting-started.md) names them:

```sh
SECRET_FILES=$(sudo sed -n -e 's/^master_key = "\(.*\)"$/\1/p' -e 's/^key = "\(.*\)"$/\1/p' /etc/vcon-server/vcon-server.toml)
sudo stat -c '%a %U' $SECRET_FILES
```

```text
400 vcon
<mode> vcon
```

The TLS key's mode is `600` when `cert create` made it, and `400` when it
was installed as getting started shows. Add each `secret_access_key_file`, `password_file` and `client_key_file`
the configuration sets. Each file passes when its group cannot write it
and other users have no access (for example mode `600`, `400`, `640` or
`440`), and its owner is the server's account or root. For one that does not,
run the command its error names, for example:

- `sudo chmod 600 /etc/vcon-server/master.key` for a mode such as `644`;
- `sudo chown vcon /etc/vcon-server/master.key` for a file another account
  owns.

The catalogs keep their schema version. A downgrade is possible: 0.4.0
opens a data directory that 0.4.1 has served.

## From 0.3.0 to 0.4.0

0.4.0 brings every catalog, `server.sqlite` and each tenant's, from schema
version 2 to schema version 4 the first time it opens it. 0.3.0 refuses a
catalog at schema version 3 or 4. So once 0.4.0 has opened a data directory,
as `serve` and `check` do, 0.3.0 cannot open that directory again: there is
no downgrade. 0.3.0's `check` and `tenant list`, for example, stop with
`vcon-server: the registry cannot be opened: opening
/var/lib/vcon-server/server.sqlite failed: schema version 4 is not one this
build knows`. The only way back to 0.3.0 is the copy of the data directory
taken before the upgrade, as in [go back to the old
version](#go-back-to-the-old-version); everything stored after the copy is
lost.

Before you install 0.4.0, keep:

- a copy of the data directory, taken with the server stopped, as in
  [copy the data directory](#copy-the-data-directory);
- the master key, apart from that copy;
- the configuration file, and the TLS certificate and its key;
- the 0.3.0 binary, to go back to.

## Before you upgrade

- Read the [changelog](https://github.com/NormB/vcon-server/blob/main/CHANGELOG.md)
  for every version after yours. Each version lists what it adds, changes
  and fixes.
- Know the version you run:

  ```sh
  vcon-server -V
  ```

  ```text
  vcon-server <version>
  ```

- One shell for every step: later steps use variables that earlier steps set.

```sh
URL=https://vcon.example.com:8443
CONFIG=/etc/vcon-server/vcon-server.toml
TENANT=$(sudo -u vcon vcon-server tenant list --config $CONFIG | jq -r 'select(.name == "acme") | .id')
KEY=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope write --scope read --label upgrade-check \
  --config $CONFIG | jq -r .token)
```

Store a vCon to read back after the upgrade:

```sh
UUID=$(cat /proc/sys/kernel/random/uuid)
printf '{"vcon":"0.4.0","uuid":"%s","created_at":"2026-10-27T12:00:00Z","parties":[{"tel":"+15555550106"}],"dialog":[],"attachments":[],"analysis":[]}' \
  "$UUID" > upgrade.vcon
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" \
  -H "Authorization: Bearer $KEY" -H "Content-Type: application/vcon" --data-binary @upgrade.vcon
```

```text
201
```

## Get the new binary

Download the new release and check it, as on [install](@/docs/install.md#download-a-release),
but do not install it yet. The commands use their own variable names, so
they do not change the ones from install:

```sh
NEW_VERSION=0.7.7
NEW_ARCHIVE=vcon-server-$NEW_VERSION-$(uname -m)-unknown-linux-gnu.tar.gz
curl -fsSLO https://github.com/NormB/vcon-server/releases/download/v$NEW_VERSION/$NEW_ARCHIVE
curl -fsSL -o SHA256SUMS-$NEW_VERSION.txt https://github.com/NormB/vcon-server/releases/download/v$NEW_VERSION/SHA256SUMS.txt
sha256sum -c SHA256SUMS-$NEW_VERSION.txt --ignore-missing
tar -xzf "$NEW_ARCHIVE"
```

```text
vcon-server-<version>-<cpu>-unknown-linux-gnu.tar.gz: OK
```

The new binary is in the archive's directory. With a binary from
[cargo install](@/docs/install.md#install-with-cargo) or a
[source build](@/docs/install.md#build-from-source), set `NEW` to its path
instead:

```sh
NEW=${NEW_ARCHIVE%.tar.gz}/vcon-server
"$NEW" -V
```

```text
vcon-server <version>
```

## Stop the server

A stop waits for a purge sweep or pack run that is going to finish the
item it is on (one version's purge, or one pack file's upload), so it can
take longer than a few seconds; see
[stopping](@/docs/operations.md#stopping). Under systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl stop vcon-server
```

Or, without systemd, when the new binary is 0.6.1 or later, with its `stop`:
it sends SIGTERM to the server that holds this configuration's data
directory, whatever its release, and to no other process, then waits
until it has exited. With 0.6.0 as the new binary, which has no `stop`,
run `sudo pkill -TERM -u vcon -x vcon-server` (it signals every
`vcon-server` the `vcon` account runs on this host) and wait until
`pgrep -u vcon -x vcon-server` prints nothing. Since 0.6.1:

<!-- docs-test: only no-systemd -->
```sh
sudo "$NEW" stop --config $CONFIG
```

```text
{"pid":<pid>,"stopped":true}
```

## Copy the data directory

Copy the data directory with the server stopped. The copy holds the data
directory's two lock files, `lock` and `lock.commands`, as a command that
runs alone does, so no server or command can start while it runs. It works
with every version, including those without `vcon-server backup`.
`/backup` stands for your backup storage. The copy goes in a directory of
its own there, for root alone: `/backup` itself stays open to the service
account, which writes its [backups](@/docs/backup-and-restore.md) under it:

```sh
sudo install -d -m 0700 /backup/stopped
BEFORE=/backup/stopped/vcon-server-before-$NEW_VERSION.tar
sudo flock --nonblock /var/lib/vcon-server/lock flock --nonblock /var/lib/vcon-server/lock.commands \
  tar -C /var/lib -cf "$BEFORE" vcon-server
sudo tar -tf "$BEFORE" | sed -n 's|^vcon-server/\(lock[^/]*\)$|\1|p' | sort
```

```text
lock
lock.commands
```

`flock` exits 1, and copies nothing, if a server or a command still holds
the directory. The copy holds nothing readable without the master key. Keep
it away from the master key's copies. Keep the old binary too:

```sh
sudo cp -p /usr/local/bin/vcon-server /usr/local/bin/vcon-server.previous
```

## Install the new binary and check the data with it

```sh
sudo install -m 0755 "$NEW" /usr/local/bin/vcon-server
vcon-server -V
```

```text
vcon-server <version>
```

Bring the catalogs to the new binary's schema version. Each line names a
catalog; `"migrated":false` on the `server.sqlite` line alone means there
was nothing to do:

```sh
sudo -u vcon vcon-server migrate --config $CONFIG | jq -c 'select(.catalog == "server.sqlite") | {catalog, to}'
```

```text
{"catalog":"server.sqlite","to":<schema>}
```

`check` opens every catalog and every stored version with the new binary.
It migrates nothing, so run it after `migrate`; before it, on a catalog of
an older schema, it names the version and `migrate`:

```sh
sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name == null) | {problems}'
```

```text
{"problems":0}
```

## Start it

Under systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done' && echo answering
```

```text
answering
```

Or, without systemd:

<!-- docs-test: only no-systemd; background serving -->
```sh
sudo -u vcon vcon-server serve --config /etc/vcon-server/vcon-server.toml
```

```text
<time>  INFO vcon_server::serve: serving listen=0.0.0.0:8443
…
```

The vCon stored before the upgrade reads back the same:

```sh
curl -sS --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons/$UUID" -H "Authorization: Bearer $KEY" -o upgraded.vcon
cmp upgraded.vcon upgrade.vcon && echo "the same bytes"
```

```text
the same bytes
```

## Go back to the old version

Go back only with the copy taken before the upgrade: the new binary may have
brought the catalogs to a schema the old one refuses. Everything stored
since the copy is lost. Stop the server. Under systemd:

<!-- docs-test: only systemd -->
```sh
sudo systemctl stop vcon-server
```

Without systemd, with the new binary's `stop`, which came in 0.6.1; with
0.6.0, use `pkill` as in [stop the server](#stop-the-server):

<!-- docs-test: only no-systemd -->
```sh
sudo -u vcon vcon-server stop --config /etc/vcon-server/vcon-server.toml
```

```text
{"pid":<pid>,"stopped":true}
```

Put back the data directory and the old binary, and check:

```sh
sudo mv /var/lib/vcon-server /var/lib/vcon-server.upgraded
sudo tar -C /var/lib -xpf "$BEFORE"
sudo install -m 0755 /usr/local/bin/vcon-server.previous /usr/local/bin/vcon-server
sudo -u vcon vcon-server check --config $CONFIG | jq -c 'select(.name == null) | {problems}'
```

```text
{"problems":0}
```

`tar -p`, run as root, keeps the files' owner and modes. Start the server
as above. Once it runs as it should, remove `/var/lib/vcon-server.upgraded`.

## In a container

Build an image for the new version, as in
[running it in a container](@/docs/container.md#build-the-image), then
replace the container. The volumes keep the data and the configuration.
Copy the data volume first, with the container stopped:

<!-- docs-test: skip the container scenario builds one version only -->
```sh
docker build -q --build-arg VERSION=$NEW_VERSION -t vcon-server:$NEW_VERSION .
docker stop vcon-server
docker run --rm -v vcon-data:/var/lib/vcon-server -v vcon-backup:/backup debian:trixie-slim \
  tar -C /var/lib -cf /backup/before-$NEW_VERSION.tar vcon-server
docker rm vcon-server
docker run -d --name vcon-server --restart unless-stopped --ulimit memlock=-1 -p 8443:8443 \
  -v vcon-etc:/etc/vcon-server -v vcon-data:/var/lib/vcon-server -v vcon-backup:/backup \
  vcon-server:$NEW_VERSION
```

## With the objects in an S3 bucket

S3 storage is in release 0.4.0 and later (see
[keep vCons in an S3 bucket](@/docs/s3-storage.md)). For a server that keeps
its objects in a bucket:

- **An upgrade does not move objects.** Adding a `[storage]` table to a
  server that has stored vCons is a change of storage, not an upgrade: its
  stored versions stay in the data directory and answer `500` until
  `vcon-server storage move-objects`, run with the server stopped, moves
  them (see [move objects stored in the data directory](@/docs/s3-storage.md#move-objects-stored-in-the-data-directory)).
- **The copy of the data directory does not hold the objects.** The copy
  taken before the upgrade holds the catalogs and `storage.claim`; the
  objects stay in the bucket. Going back to that copy keeps the claim, so
  the old binary starts on the same prefix. Its start-up recovery then
  removes every object stored after the copy, since no row of the copy
  names it, and logs how many it removed.
- **Release 0.3.0 cannot go back to a bucket.** It refuses the `[storage]`
  table (see [the build has no S3 support](@/docs/s3-storage.md#the-build-has-no-s3-support)),
  so a server whose objects are in a bucket cannot go back to 0.3.0.

CI runs this page with the objects in the data directory only.

## When a step fails

- **`flock` exits 1 and the copy is not made:** the server, or a command,
  still holds the data directory. [Stop the server](#stop-the-server) and
  run the copy again.
- **`check` with the new binary exits 1:** its report names each problem.
  Do not start the server on that data. Install the old binary again and
  put back the copy, as in
  [go back to the old version](#go-back-to-the-old-version).
- **The new server refuses to start, and names a secret file:** from 0.4.1
  a secret file that other users may read, that its group may change, or
  that another user owns stops the server; see
  [from 0.4.0 to 0.4.1](#from-0-4-0-to-0-4-1-the-secret-file-rule).
- **The old binary stops with `schema version 18 is not one this build knows`,
  or the same with a lower number:** a newer binary has opened the data
  directory, and the number is the schema version it wrote. The old one
  reads only the copy taken before the upgrade; see
  [go back to the old version](#go-back-to-the-old-version).
- **A failed request after the start:** see [when a request fails](@/docs/getting-started.md#when-a-request-fails).

## Clean up

Revoke the key this page made:

```sh
KEY_ID=$(sudo -u vcon vcon-server key list --tenant "$TENANT" --config $CONFIG | jq -r 'select(.label == "upgrade-check") | .id')
sudo -u vcon vcon-server key revoke "$KEY_ID" --config $CONFIG
```
