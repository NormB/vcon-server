+++
title = "Command line"
description = "Every vcon-server command: what it does, what it prints, its exit codes, and which may run beside a serving server."
weight = 67

[extra]
group = "reference"
+++

Every command but `mcp`, `tui`, `fleet inventory`, `cert create`,
`audit verify --log` and the three a [custodian](@/docs/glossary.md#custodian) of
[sealed backups](#sealed-backups) runs takes `--config <file>`, the server configuration file
`serve` reads, before or after the subcommand
(`vcon-server --config <file> tenant list` and `vcon-server tenant list --config <file>`
are the same command), and acts on the data directory it names. `mcp` and
`tui` read a client file instead, named with `--client <file>` (see
[which file a command reads](#which-file-a-command-reads)), and
`fleet inventory` a hosts file, named with `--hosts <file>`.
[`cert create`](#certificates) reads no file, and `audit verify
--log` reads only the files it names and no key, so neither takes `--config`
or needs locked memory. Every other command, like `serve`, turns core dumps off and
locks its memory before it reads a key, so it needs the same memory-lock
allowance (see [getting started](@/docs/getting-started.md#allow-it-to-lock-its-memory)).
Run each as the service account that owns the data directory, never as root.

With the objects in an S3 bucket (`storage.objects = "s3"`; see
[keep vCons in an S3 bucket](@/docs/s3-storage.md)),
every command but `mcp`, `tui`, `stop`, `convert`, `rekey master` (which
touches only `server.sqlite`) and, with the [catalogs](@/docs/glossary.md#catalog) in PostgreSQL,
`migrate` also reads the secret key file, reaches the bucket,
reads its versioning and checks the claim on its prefix before it does
anything else, and exits 1 with `the storage cannot be used:` and the reason
when one of these fails. So the bucket must be reachable from the host
where the commands run, as from the server. `check` reads every object, one
request for each version, and `backup` copies every object from the bucket
into files.

Since 0.6.2, with the [root key](@/docs/glossary.md#root-key) in the transit engine of OpenBao or Vault
(`key_wrap.backend`; see
[keep the root key in OpenBao or Vault](@/docs/openbao-transit.md)), every
command but `mcp`, `tui`, `stop` and `convert` reads the token's file and
asks the service to unwrap the root key before it opens the data, and exits
1 when the service cannot be reached or refuses. So the service must be
reachable from the host where the commands run, as from the server.

## Serving

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `serve --config <file>` | log lines on standard error; nothing on standard output | no |
| `stop --config <file>` (since 0.6.1) | `{"pid":<pid>,"stopped":true}`, or `{"stopped":false}` when no server holds the data directory | yes |

`serve` runs the server until SIGTERM or SIGINT, then exits 0. It refuses to
start, with exit code 1 and the reason, when the configuration, the [master
key](@/docs/glossary.md#master-key), the data directory, the certificate or the storage cannot be used.
[Getting started](@/docs/getting-started.md) runs it under systemd, and
[operations](@/docs/operations.md#logs) lists the lines it logs. One of
them, at each start, is a warning that recording conversations and keeping
them is regulated and yours to determine; `serve --help` says the same, and
[recording_law.acknowledged`](@/docs/configuration.md#recording-law) ends
it.

`stop` came in 0.6.1: release 0.6.0 does not have it. Stop a 0.6.0 server
with `systemctl stop vcon-server`, or by sending SIGTERM to the
`vcon-server serve` process that holds the data directory.

`stop` stops the server that holds the configuration's data directory,
and no other process. Since 0.6.1, while a server runs, it keeps its
process id in the data directory's `lock` file. Only a server writes that
file: a command leaves it as it was, so `check` changes no byte of the data
directory, and the id a stopped server left stays there until the next
server starts. (Release 0.6.0's server leaves `lock` empty, and its
`check`, like every command that runs alone, empties it.)
`stop` does not read that id. It finds the process that holds the lock
in `/proc/locks`, and checks that its command line is `serve`. It then
sends that process SIGTERM, waits until the lock is free and the process
has exited, and exits 0. If the server has not exited after 10 minutes,
`stop` exits 1; run it again to wait longer. A server of an earlier release
is found the same way. Another `vcon-server` on the host, with another
data directory or in a container, is never signalled. `stop` also exits 1
when the lock is held by a command that runs alone, or by a server it
cannot see, such as one in another PID namespace; stop that one where it
runs. Under systemd, use `systemctl stop vcon-server`.

## Output and exit codes

- Each command prints what the matching [admin route](@/docs/http-api.md#admin)
  answers: one JSON object per line, so the output can be piped to `jq` or
  read line by line. A command with nothing to report prints nothing.
- **0:** done.
- **1:** refused or failed. Nothing is printed on standard output (except by
  `check`, `recheck`, `audit erasures-missing`, `audit verify` and
  `fleet inventory`, which print their report first);
  standard error says why, as `vcon-server: <reason>`.
- **2:** the command line does not parse, such as a missing `--config` or
  `--override-holds` without `--force`. From 0.7.2 this includes an argument
  with a line break, and a key or a token given itself: name the file it is in.

The exit codes, the commands and their flags are surfaces of the
[stability contract](@/docs/stability.md#the-command-line).

## Certificates

Since 0.6.6. The server speaks HTTPS only, so it needs a certificate. For a
first try or a private network, this command makes one:

| Command (since 0.6.6) | Prints | Runs beside `serve` |
|---|---|---|
| `cert create --name <name> [--name <name>...] --dir <dir> [--days <n>] [--algorithm <a>]` | `{"cert", "key", "ca", "names", "algorithms", "expires_at"}`; `--algorithm` and `algorithms` since 0.7.1 | yes |

Since 0.6.6, for a server that clients reach by a name and by an address, good
for a year:

```sh
sudo -u vcon vcon-server cert create --name vcon.example.com --name 192.0.2.10 \
  --days 365 --dir /etc/vcon-server
# {"algorithms":["ECDSA P-256","ML-DSA-65"],"ca":"/etc/vcon-server/ca.pem","cert":"/etc/vcon-server/cert.pem","expires_at":"…","key":"/etc/vcon-server/key.pem","names":["vcon.example.com","192.0.2.10"]}
```

- **What it makes.** Three files, in a directory that exists: a
  certificate, `cert.pem` (mode 0644), its private key, `key.pem` (mode
  0600), and the certificate authority that signed it, `ca.pem` (mode 0644).
  The certificate names what `--name` gives and nothing else.
- **With which keys.** Since 0.7.1 each file holds two: one with ECDSA P-256,
  and one with ML-DSA-65, the post-quantum signature of
  [FIPS 204](https://csrc.nist.gov/pubs/fips/204/final). The server gives each
  client the one it can check
  ([a post-quantum certificate](@/docs/post-quantum-tls.md#a-post-quantum-certificate)).
  `--algorithm es256`, `ml-dsa-65` or `ml-dsa-87` makes one alone; a client
  without ML-DSA cannot connect to a server that has only one with it. 0.6.6
  and 0.7.0 make the first alone.
- **Who trusts it.** A client that is given a copy of `ca.pem`: `ca` in a
  [client file](#mcp-for-an-ai-agent), `--cacert` for curl. Send `key.pem`
  to no one. The authority is made for this one certificate, and its own
  key is written nowhere, so no one can sign another with it.
- **When it ends.** After 90 days, or the `--days` given, from 1 to 825; the
  line printed says when. Before then, move the three files away, run the
  command again, restart the server, and give the clients the new `ca.pem`.
- **What it leaves alone.** A file of these names that is there already: the
  command exits 1 and changes nothing.

It reads no configuration, and refuses `--config`. It needs no memory-lock
allowance, since the key goes to a file as it is. A server the internet
reaches is better served by a certificate that every client trusts:
[get a Let's Encrypt certificate](@/docs/lets-encrypt.md). For
`tls.profile = "cnsa2"`, give `--algorithm ml-dsa-87` (since 0.7.1), or make
the certificate [with OpenSSL](@/docs/cnsa2-tls.md).

## The key of a signer

Since 0.7.2. [`signatures.trusted_keys`](@/docs/configuration.md#signed-vcons)
names a file with a JWK Set. OpenSSL and the programs that sign vCons give
their keys as PEM, and this command turns one into the other:

| Command (since 0.7.2) | Prints | Runs beside `serve` |
|---|---|---|
| `jwk [--kid <kid>] <file>...` | `{"keys": [...]}`, a JWK Set with one key for each file | yes |

From 0.7.2, for one signer with an ML-DSA certificate:

```sh
vcon-server jwk signer.pem | sudo tee /etc/vcon-server/trusted-keys.jwks
# {"keys":[{"alg":"ML-DSA-65","kid":"…","kty":"AKP","pub":"…"}]}
```

- **What a file holds.** One public key, certificate or private key, in PEM:
  RSA, EC on P-256 or P-384, Ed25519, or ML-DSA. Give the public key or the
  certificate when you have it: the private key belongs with the signer alone.
  Nothing private is printed.
- **More than one key in a file** is refused, since the file does not say which
  one signs. Of a certificate chain, give the first certificate alone: trusting
  the key of an authority would be wrong.
- **For several signers,** name all their files in one command. The set replaces
  the file, and the server reads it at the next start.
- **The `kid`** is the key's thumbprint
  ([RFC 7638](https://www.rfc-editor.org/rfc/rfc7638)). A signature that names
  no `kid` verifies with it. When the signer writes a `kid` of its own into its
  signatures, give that one with `--kid`, or its vCons are refused.
- **A certificate** is only the envelope of its key: its names, dates and issuer
  are not checked, here or when a vCon is stored.

It reads no configuration, needs no locked memory, and runs on any machine.

## Tenants

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `tenant create <name> [--retention <period>]` | `{"id"}` | no |
| `tenant list` | `{"id", "name", "retention", "metadata"}` per tenant, by name | yes |
| `tenant set-retention <id> <period or default>` | `{"id", "retention"}` | yes |
| `tenant set-metadata <id> <none, counts or full>` | `{"id", "metadata"}` | yes |
| `tenant set-role-cap <id> --role <r> [--role <r>...]` | `{"id", "role_cap"}` | yes |
| `tenant set-role-cap <id> --all` | `{"id", "role_cap"}` | yes |
| `tenant role-cap <id>` | `{"id", "role_cap"}` | yes |
| `tenant limits <id> [--rate <v>] [--rate-burst <v>] [--key-rate <v>] [--key-burst <v>] [--bytes <v>] [--vcons <v>]` | `{"id", "limits"}` | yes |
| `tenant limits <id>` | `{"id", "limits", "usage"}` | yes |
| `tenant recount <id>` | `{"id", "usage"}` | yes |
| `tenant remove <id> [--force [--override-holds]]` | nothing | no |

`[tenant](@/docs/glossary.md#tenant) remove` without `--force` removes only a tenant that keeps no
version. `--force` also removes one that does, unless a uuid of it is under a
legal hold. `--override-holds` destroys even held vCons; it exists only here,
never over HTTP, and only with the server stopped. Since 0.7.4 it is also the
only way to remove a tenant whose `catalog.sqlite` is lost, since nobody can
then say what it kept.

`tenant set-metadata` sets which clear columns the tenant's Parquet exports
carry: `none` (the default), `counts` or `full`. See
[export to Parquet](@/docs/export-parquet.md#choose-the-metadata-level).

`tenant set-role-cap` sets the roles a membership in the tenant may be
given, and `--all` removes the cap; `tenant role-cap` prints it. `role_cap`
is the cap's roles, or `null` for a tenant with no cap. See
[roles, scopes and a tenant's role cap](@/docs/roles-and-scopes.md).

`tenant limits` sets the tenant's own request rates and storage quota over
the server's `[limits.rate]` and `[limits.quota]`: each flag is a number,
`none` for no limit, or `default` for the server's value, and a flag left
out keeps its value. The two bursts, `--rate-burst` and `--key-burst`, take a
number or `default` only: `none` is refused. With no flag it prints the limits and the tenant's
usage. `limits` holds each of `rate`, `rate_burst`, `key_rate`,
`key_burst`, `bytes` and `vcons` as `{"value", "source"}`: the value in
force (`null` for no limit) and `tenant` or `server`. A running server takes
the change within about 10 seconds. `tenant recount` counts the tenant's
storage again from its rows and keeps the count as its counter, for a
counter `check` reports as differing. See
[tenant limits](@/docs/tenant-limits.md).

## Keys

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `key create --tenant <id> --scope <s> [--scope <s>...] --label <label> [--expires-days <n> \| --no-expiry]` | `{"id", "token", "expires_at"}` | yes |
| `key create --operator [--scope metrics \| --scope inventory] --label <label> [--expires-days <n> \| --no-expiry]` | `{"id", "token", "expires_at"}` | yes |
| `key list [--tenant <id>]` | `{"id", "tenant", "scopes", "label", "created_at", "revoked_at", "expires_at", "last_used_at"}` per key, oldest first | yes |
| `key revoke <id>` | nothing | yes |

A token is printed once and never again; the server keeps only its hash.
`key create --operator` is the only way to make an operator key, which is
what the admin routes need. With `--scope metrics` the key holds `metrics`
alone, which reaches [`GET /metrics`](@/docs/http-api.md#metrics) and,
of the other routes, only those any valid key reaches. Since 0.6.2,
`--scope inventory` makes a key that holds `inventory` alone, which reaches
[`GET /admin/inventory`](@/docs/http-api.md#inventory) and, of the other
routes, only those any valid key reaches. An operator key holds one of
`admin`, `metrics` and `inventory`.
`key list` without `--tenant` lists every key, operator keys included
(their `tenant` is `null`).

## Users and memberships

New in 0.4.4; release 0.4.3 does not have these commands. A user is a
person who will sign in; a membership gives a user roles in a tenant, or
the operator role. These commands are the only way to make either. No
sign-in uses them yet; the one request that reads them is
`GET /tenant/memberships`, a tenant administrator's list of the tenant's
memberships. See
[add users and memberships](@/docs/users-and-memberships.md).

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `user add <label> [--issuer <url> --subject <subject>]` | `{"id"}` | yes |
| `user list` | `{"id", "label", "issuer", "subject", "created_at", "deactivated_at", "memberships"}` per user, oldest first | yes |
| `user deactivate <id>` | nothing | yes |
| `membership grant <user> --tenant <id> --role <r> [--role <r>...]` | `{"user", "tenant", "roles"}` | yes |
| `membership grant <user> --operator` | `{"user", "tenant", "roles"}` | yes |
| `membership revoke <user> --tenant <id> [--role <r>...]` | `{"user", "tenant", "roles"}` | yes |
| `membership revoke <user> --operator` | `{"user", "tenant", "roles"}` | yes |

`--issuer` and `--subject` go together: the issuer of an identity provider
and the subject it gives the user. Without them the user is a local
account. A tenant role is `reader`, `producer`, `records`, `legal`,
`auditor` or `tenant-admin`; an operator membership holds `operator` alone.
`[membership](@/docs/glossary.md#role) grant` and `membership revoke` print the roles the membership
holds afterwards, and `tenant` is `null` for the operator membership.
`membership revoke` without `--role` takes every role. A membership with no
role left is removed. `user deactivate` removes the user's memberships;
the user stays in `user list`, and its issuer and subject may be given to
a new user. Each entry of `memberships` is `{"tenant", "roles", "[scopes](@/docs/glossary.md#scope)",
"granted_at"}`: `scopes` are what the membership lets its user do, the scopes
of those of its roles that the tenant's role cap allows.

## Audit logs

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `audit export --admin [--since <seq>]` | the admin log's records | yes |
| `audit export --tenant <id> [--since <seq>]` | the tenant's log's records | yes |
| `audit verify (--tenant <id> \| --admin) [--witness <file>]... [--trusted-key <hex>]...` (since 0.6.2) | one line, the report | yes |
| `audit verify (--tenant <id> \| --admin) --log <file> [--checkpoints <file> --keys <file>] [--witness <file>]... [--trusted-key <hex>]...` (since 0.6.2) | one line, the report | needs no data directory |
| `audit erasures-missing --tenant <id> --log <file> [--since <time>] [--apply [--trust-index] [--erase-shared]]` | one line per record a restore undid, then the counts | no |

Records are written oldest first, after `--since` if given; keep the last
`seq` you read and pass it next time. See
[audit log records](@/docs/audit-log-records.md) for the fields, and
[read the audit logs](@/docs/read-audit-logs.md) for the steps.

`audit verify` (since 0.6.2) checks a log against its leaves and its signed
checkpoints and stops at the first record that breaks it. Without `--log`
it reads the live log, its checkpoints and their keys from the catalogs.
With `--log`, an `audit export` of the log, it reads the files alone:
`--checkpoints` and `--keys` are what `GET /audit/checkpoints` and
`GET /audit/checkpoint-keys` (or their `/admin/audit/` twins) served, and
it takes no `--config`. Each `--witness` is a copy of checkpoint lines kept
outside the server: the log's root at each of its places must be the
same. With `--trusted-key`, a checkpoint signed by any other key breaks
the log. The report is `{"log", "records", "legacy", "[checkpoints](@/docs/glossary.md#checkpoint)",
"verified_to", "signed_by", "unsigned_tail", "open_counts", "warnings",
"break"}`: `verified_to` is the place the last checkpoint that verified
covers, `signed_by` (since 0.7.0) the `key_id` and `alg` of the key that
signed it, `null` when none did,
`unsigned_tail` the records after it, and `break` is `null` or
`{"kind", "n", "seq"}`, the first break. The command exits 1 on a break.
[Verify an audit log](@/docs/read-audit-logs.md#verify-an-audit-log)
lists each kind.

`audit erasures-missing` reads `--log`, an `audit export --tenant` of the
tenant's log taken before a restore, and the restored data directory,
and refuses an export whose hash chain does not hold. It
takes the export's records after the newest one the restored log still
holds, or after `--since`, an RFC 3339 time, and reports each `erase_party`,
`delete`, `expire`, `key_revoke` and `export` among them with what the
restored data holds now. It exits 1 while an erasure, a deletion or a
revocation is still undone. `--apply` erases each missing party again,
recorded as `erase_party` by the actor `restore`, with the refusals of
`POST /vcons/{uuid}/erase-party`; it refuses a party whose fingerprint is
not the record's, and one whose record has no fingerprint unless
`--trust-index` is given. `--erase-shared` erases parts the party shares.
See [back up and restore](@/docs/backup-and-restore.md#find-what-the-restore-undid).

## Key rotation

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `rekey tenant <id>` | nothing | no |
| `rekey master --new-master <file> [--acknowledge-backups]` | `{"master_key_id", "next"}` | no |
| `rekey master --to-backend file --new-master <file>` | `{"backend", "master_key_id", "moved", "tenants", "next"}` | no |
| `rekey master --to-backend openbao-transit` or `vault-transit` (since 0.6.2) | `{"backend", "key", "moved", "tenants", "next"}` | no |

`rekey tenant` gives the tenant a new key: every stored version's data key is
rewrapped under it, in batches, and the tenant's catalog is re-encrypted under
it, so the old key opens nothing the tenant keeps. Bodies are not
re-encrypted. A run that stops, for any reason, is finished by running it
again. It is refused, with nothing changed, for a tenant whose
catalog was put back from an older copy
([`audit-rolled-back`](@/problems/audit-rolled-back.md)): put back the newest
copy first.

`rekey master` rewraps every tenant key, and every key a stopped
`rekey tenant` left pending, under the master key in `--new-master`. It works
on a copy of `server.sqlite` under the new key and renames the copy over the
original only once it is complete, so until then the original is untouched. A
run stopped before the rename starts again; one stopped after it has nothing
left to do. Afterwards, point `master_key` in the configuration at the new
file; the old key no longer opens anything. The full procedure is in
[operations](@/docs/operations.md#key-rotation).

`rekey master --to-backend file` moves the registry root to the master key
file in `--new-master` in the same way. Its line says whether this run moved
`server.sqlite` (`"moved": true`, with `tenants`, how many it moved) or a run
before it had (`"moved": false`); on PostgreSQL, which moves in one
transaction, the line has neither. Since 0.6.2 it also moves a root that the
transit engine of OpenBao or Vault holds back to a master key file.

Since 0.6.2, `rekey master --to-backend openbao-transit` (or
`vault-transit`) moves the root to a new root key that a key in the transit
engine of OpenBao (or HashiCorp Vault) wraps, kept in `registry.key`, with
the settings of the configuration's `[key_wrap.openbao-transit]` (or
`[key_wrap.vault-transit]`) table; it takes no `--new-master`. Its line
names the backend and its `key`, and says `moved` and `tenants` as above. A
move stopped part way is finished by running it again with the same
backend. It runs only with the catalogs in the data directory. See
[keep the root key in OpenBao or Vault](@/docs/openbao-transit.md). The
other key backends' names (`aws-kms`, `gcp-kms`, `azure-key-vault`,
`pkcs11`) are refused before anything is read or written.

## Checking

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `check` | one line per tenant, then a summary | no |

`check`, like `recheck` and `audit erasures-missing`, prints its report and
still exits 1 when it found a problem: the report says what. It opens every stored version and
prints one JSON line per tenant and a summary line. It migrates no catalog:
on a `server.sqlite` of an older schema version it stops with
`schema version <old> is older than this build's <new>, and check does not
migrate it: run vcon-server migrate`, and a tenant's catalog of an older
version is a problem of that tenant, in the same words. Every file stays
as it was, so the release that wrote it still opens it. A tenant's line
gives:

- `tenant` and `name`: the tenant's id and its name;
- `versions` kept, and `damaged`: the versions whose sealed file is missing or
  does not open;
- `packed`: the versions packed into Parquet files (see
  [Parquet storage](@/docs/parquet-storage.md));
- `uuids_with_time`, since 0.7.3: the vCons kept whose `uuid` is of version 1,
  6 or 7, or of version 8 with a time from 2000 on in its first 48 bits, which
  a random one passes for about once in 300 times (see
  [a uuid can hold the time of a call](@/docs/audit-logs.md#a-uuid-can-hold-the-time-of-a-call));
- `leftovers`: files a crash left that no row names (the next start removes
  them; `check` only reports them);
- `past_due` and `oldest_past_due`: versions due for purge, and since when;
- `purges_awaiting_rotation` and `oldest_purge_awaiting_rotation`: purges
  since the tenant's key was last rotated;
- `rotation_stopped`: a `rekey tenant` that stopped part way;
- `usage`: the `bytes`, `versions` and `vcons` the tenant keeps, counted
  from its rows (see [Tenant limits](@/docs/tenant-limits.md));
- `usage_counter`: the same three as the counter the server keeps for the
  storage quota, or `null` for a tenant it has not counted yet;
- `problems`: what needs the operator.

The summary gives `tenants`, the number of tenants;
`removed_tenants_awaiting_master_rotation` and
`oldest_removal_awaiting_master_rotation`, the tenants removed since the
master key was last rotated, and since when; `master_key_wraps`, the wraps
counted against the master key, and `master_key_problem`, the problem of a
master key with 2^31 or more of them (`null` below); `catalog_problem` (since 0.6.1),
with the catalogs in PostgreSQL on a release before 18, such as
`PostgreSQL 16 is not supported; 18 is` (`null` otherwise); `openssl` (from
0.6.5), the OpenSSL that encrypts the catalogs, as the library names itself;
`crypto` (since release 0.6.6), the library that does the rest, `AWS-LC` or the
same OpenSSL ([cryptography](@/docs/cryptography.md#which-library-runs-it));
and the total `problems`. A problem is damage, a catalog that does not open (under its
tenant key, or at all, with the path and the system's error, such as
`Permission denied (os error 13)`), objects that the storage did not read,
packed versions with no `[storage.parquet]` in the configuration (`serve`
refuses to start then), a stopped rotation, a storage counter that differs
from the rows, a tenant key or the master key with 2^31 or more wraps
counted (half the 2^32 after which its writes are refused; rotate it), a
version that has waited
longer than `purge_interval` (a sweep that is not keeping up), or an audit
log behind, or different from, what the newest server checkpoint holds of it
(the tenant's catalog was put back from an older copy, and `serve` refuses
the tenant's requests, all but `GET /health`, with
[`audit-rolled-back`](@/problems/audit-rolled-back.md)), or an audit log
that could not be read to compare it with the newest server checkpoint
(`serve` refuses the tenant's requests until a request finds its log
readable and whole). Leftovers and work waiting for rotation are
reported but are not problems.

Objects that cannot be read, such as files the service account may not read
or a bucket key refused `s3:GetObject`, are reported with the error's kind
and, when the system gives one, its error number, as the server's
`a stored version's object could not be read` log line gives them, and
never with an object's key:

```text
its objects cannot be read: permission denied (os error 13)
```

A service that does not answer gives a kind alone, such as
`its objects cannot be read: timed out`. `check` exits 1, after printing its report, when it
found a problem.

## Backup

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `backup <dir>` | `{"backend", "master_key_id", "not_copied", "tenants", "tries", "versions"}` | yes |

`backup` writes a consistent copy of the data directory to `<dir>`, which
must not exist yet, while the server runs. Since 0.6.1 `<dir>` may be a
bare name such as `backup-1`, made in the directory the command runs in.
Release 0.6.0's `backup` and `export parquet` refuse a bare name after
writing part of it: give them `./backup-1` or an absolute path. See
[back up and restore](@/docs/operations.md#back-up-and-restore) for what it
copies, how to restore the copy, and what to keep apart from it.

Since 0.6.5 it opens the copy before it exits 0, and exits 1 and removes it
if it does not open. It names the key without which the copy never opens
again: `backend` is `file`, with the master key's id in `master_key_id`, or
`openbao-transit` or `vault-transit`, with, in place of `master_key_id`, the
service's key in `key` and each version of it that the copy needs in
`key_versions`. `not_copied` lists the files in the data directory that
the server did not make, which the copy does not hold. Releases 0.6.2 to
0.6.4 leave `registry.key` out of the copy:
[repair such a backup](@/docs/openbao-transit.md#repair-a-backup-made-by-0-6-2-to-0-6-4).

### Sealed backups

Since 0.7.0. The how-to is [seal backups to a custodian](@/docs/sealed-backups.md).

| Command | Prints | Reads the configuration |
|---|---|---|
| `backup <target> [--seal-to <file>]... [--single-recipient] [--signing-key <file>] [--receipt <file>] [--plain]` | `{"made", "to", "backup", "series", "number", "history", "sealed_to", "needs_root", "sealed_bytes", "receipt", "contents"}` | yes; runs beside `serve` |
| `backup seal <target> <file or directory>... [--seal-to <file>]... [--single-recipient] [--signing-key <file>] [--receipt <file>]` | the same | yes; runs beside `serve` |
| `backup seal <target> --name <name> -- <program> [<argument>...]` | the same | yes; runs beside `serve` |
| `backup keygen --out <file> [--signing] [--passphrase-file <file>] [--no-passphrase]` | `{"id", "kind", "private", "public"}` | no |
| `backup verify <backup> --signer <file> [--newest <receipt>] [--recipient <id>]` | the statement, and `checks` | no |
| `restore <backup> <dir> --key <file> --signer <file> [--newest <receipt>] [--passphrase-file <file>] [--unknown-signer] [--salvage]` | the statement, `contents`, `to` and `checks` | no |
| `restore <backup> --rehearse --key <file> --signer <file>` | the same, with `"to": null` | no |
| `check --restored <dir>` | as `check` | yes, for the root key only |

- `<target>` is a new file, a directory that gets one, or `-` for standard
  output, with the report on standard error. `<backup>` may be `-` for
  standard input.
- `backup` is plain, with a warning, when nothing names a recipient. A
  subcommand's name is not a target: write `./verify` for a directory of
  that name.
- `--seal-to <file>`, repeated, names public seal keys in place of
  `backup.recipients`; `--signing-key <file>` replaces `backup.signing_key`;
  `--single-recipient` accepts one recipient; `--receipt <file>` also writes
  the receipt there; `--plain` asks for a plain copy although recipients
  are configured, and is refused with `backup.require_sealed`.
- `keygen` shows a new passphrase at the terminal; `--passphrase-file`
  takes one from a file, and `--no-passphrase` uses none. `restore` asks for
  it at the terminal, or takes `--passphrase-file`.
- Each check in `checks` is `proven`, `not proven` or `not checked`.
- `restore` writes to `<dir>.partial` and renames it to `<dir>` once every
  check passed. `--unknown-signer` opens a backup whose signer's public key
  is lost: neither signature is checked, and it exits 1 after writing.
  `--salvage` writes the undamaged files of a damaged backup with
  `SALVAGED.json` beside them, and exits 1. Since 0.7.4 a backup that holds
  a file of that name is salvaged too: the report then has the first free
  name of `SALVAGED-1.json` and on, which `mark` in the output tells.
- A receipt that cannot be written makes `backup` exit 1 after the backup is
  made and recorded: the report holds the receipt.
- `rekey master` lists the sealed backups that open only with the old root
  key, and those of `backup seal`, with `"root":"not known"`, as far as the
  journal beside `backup.signing_key` goes back. It stops unless
  `--acknowledge-backups` is given. Without a journal it warns that it
  cannot list them.

## Export

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `export parquet --tenant <id> --to <dir or s3://bucket/prefix> [--since <time>] [--until <time>] [--omit-names]` | `{"tenant", "metadata", "personal", "to", "manifest", "seq", "files", "rows", "bytes", "skipped", "unread"}` | yes |

`export parquet` writes a copy of the tenant's kept versions, current and
hidden, as Parquet files under `tenant=<id>/date=<yyyy-mm-dd>/`, and then a
manifest, `tenant=<id>/manifest/<seq>.json`, that names them. It reads the
store and changes nothing in it but one `export` record in the tenant's audit
log. `--since` and `--until` are RFC 3339 times; a version stored at or after
`--since` and before `--until` is exported. Since 0.7.4 a `--since` before 1677
or an `--until` after 2262, such as `9999-12-31T23:59:59Z`, is no bound, and the
other way round nothing is exported.
Since 0.7.3 `personal` lists the columns that hold names and numbers in clear,
and `--omit-names` leaves them out. See
[export to Parquet](@/docs/export-parquet.md).

## Storage

| Command | Prints | Beside a server |
|---|---|---|
| `storage move-objects` | `{"tenant", "moved", "missing"}` per tenant, then `{"moved"}` | no |

`storage move-objects` moves every tenant's sealed objects from the data
directory to the bucket that `storage.objects = "s3"` names (see
[keep vCons in an S3 bucket](@/docs/s3-storage.md#move-objects-stored-in-the-data-directory)).
Each object is written to the bucket, read back and compared byte for byte
before its file is removed, so a run that stops loses nothing: run it again
to move the rest. `missing` counts the versions `check` finds without an
object afterwards. It is refused when the configuration keeps the objects in
the data directory.

| Command | Prints | Beside a server |
|---|---|---|
| `catalog move --to postgres [--dry-run]` | `{"to", "tenants", "versions", "audit_records", "moved", "next"}`; with `--dry-run`, `"dry_run": true` and no `moved` | no |
| `catalog move --to local [--dry-run]` (since 0.6.2) | the same | no |

`catalog move --to postgres` moves the registry and every tenant's catalog
from the data directory into the empty PostgreSQL database the
configuration names, under the configuration the servers will run under
after it (`catalog.backend = "postgres"`). It compares every row and every
kept version's bytes before it gives the database the bucket prefix's
claim, and a run that stops before then leaves the data directory in
charge (see
[move the data directory's catalogs into PostgreSQL](@/docs/postgres-catalog.md#move-the-data-directory-s-catalogs-into-postgresql)).
`catalog move --to local` (since 0.6.2) moves them back, from the database into a data
directory that holds no catalogs and no claim file, under the same
configuration, and gives the data directory the bucket prefix: then remove
the `[catalog]` tables. `--dry-run` runs its refusals only and writes
nothing. A run after a move that stopped once the comparison had passed
finishes it, and prints `{"to", "moved", "next"}`.

| Command | Prints | Beside a server |
|---|---|---|
| `migrate`, catalogs in PostgreSQL | `{"from", "message", "migrated", "to"}` | no |
| `migrate`, catalogs in the data directory | `{"catalog", "from", "migrated", "to"}` per catalog | no |

`migrate` applies the migrations a PostgreSQL catalog's database has not
yet, as `vcon_owner`, one transaction per schema version (see
[keep the catalogs in PostgreSQL](@/docs/postgres-catalog.md#make-the-schema)).
It needs no data directory or master key, and takes a configuration whose
`[catalog.postgres]` names a role that may act as `vcon_owner`. A server
never migrates a database at start; every new connection refuses a schema
other than the binary's.

With the catalogs in the data directory, `migrate` runs alone, as
`check` does, and brings `server.sqlite` and then each tenant's catalog to
the binary's schema version, each in one transaction. It prints a line
for `server.sqlite` (`"catalog":"server.sqlite"`) and one for each
tenant's catalog it migrated (`"catalog"` is the tenant's id); a second
run prints the first line alone, with `"migrated":false`. `serve`, and
every other command, still migrate a catalog the first time they open
it; `check` never does.

## Convert a 0.4.0 vCon

| Command | Prints | Beside a server |
|---|---|---|
| `convert --config <FILE> <file>` | the vCon in 0.5.0 syntax, as one line of JSON | yes |

`convert` reads the unsigned vCon in `<file>`, JSON or gzipped, written in
the 0.4.0 syntax of draft-ietf-vcon-vcon-core-04, and prints what Appendix
A.1 of draft -05 makes of it: `"vcon": "0.5.0"`, a Session Object for all
dialogs and one for each, each `party_history` entry and each `transfer`
dialog as Event Objects, `redacted_from` and `amended_from`. The indices of
parties, dialogs, attachments and analysis do not change. A `text` or an
`incomplete` dialog's `parties` is reduced to its sender, since its Session
Object lists all parties of the session; a `recording` dialog keeps all its
parties. Where the appendix leaves a choice open, the command takes the one the
[Lean model](@/docs/formal-model.md#migration-from-0-4-0) takes.

It reads the configuration for `limits.inflated` and `supported_critical`
only. It opens no data directory and needs no master key, so it changes
nothing stored: a stored 0.4.0 vCon stays as it was stored until a client
sends the converted one with `POST /vcons`, which stores it as a new
version, or until [`recheck --apply`](#recheck-stored-vcons) rewrites it.

It is refused, with nothing printed, for:

- a signed or an encrypted vCon, whose bytes cannot change: convert the
  unsigned vCon it was made from, then sign or encrypt the result;
- a `vcon` member other than `"0.4.0"`, or a name only 0.5.0 defines, such
  as `sessions`;
- a `transfer` dialog without `start`, `transferor`, `transferee` or
  `original`, which 0.4.0 lets it leave out and every transfer event of
  0.5.0 must have; standard error names the dialog and the member;
- a member 0.4.0 does not define when the vCon lists no extension, because
  0.5.0 requires the name of every extension used;
- a dialog type 0.4.0 does not define;
- a vCon that breaks a 0.4.0 rule the conversion rests on, such as an index
  that names no party; standard error names the member.

## Recheck stored vCons

| Command | Prints | Beside a server |
|---|---|---|
| `recheck --config <FILE> [--tenant <ID>] [--apply]` | one line per vCon that needs attention, one per tenant, then a summary | no |

A release that checks more than the one before it leaves the vCons stored
earlier as they were. `recheck` reads the current version of every vCon of
every tenant, or of the one `--tenant` names, as `POST /vcons` would read it
now, under the tenant's settings `unversioned_vcons` and `unlisted_members`,
the server's `supported_critical`, and, for an encrypted vCon, the tenant's
key in [`decryption.key_dir`](@/docs/configuration.md#encrypted-vcons-a-tenant-s-key-opens).
It prints one JSON line for each vCon that needs attention:

- `uuid`, `version` (the stored version's id), `form` and `vcon`, the
  version of the syntax, when it was read;
- `breaks`: the problem document a store would answer now, such as
  `bad-version` with `rule` `4.1.1-present` for a vCon with no `vcon`
  member;
- `migrates`: `true` for an unsigned 0.4.0 vCon that
  [`convert`](#convert-a-0-4-0-vcon) would rewrite; `false`, with `why`,
  for a 0.4.0 vCon that cannot be rewritten: a signed or an encrypted one,
  whose bytes cannot change, or one `convert` refuses;
- `unchecked`: an encrypted vCon whose tenant has no key in
  `decryption.key_dir`.

Then one line per tenant counts `checked`, `breaking`, `to_migrate`,
`migrated`, `not_migrated`, `unchecked` and `attention`, and a last line
gives the total `attention`. It exits 1 when any vCon still breaks a rule
or waits to be migrated, so a script can tell.

Without `--apply` it changes nothing. With `--apply` it stores the
rewrite of each unsigned 0.4.0 vCon, with `updated_at` set to now, as that
vCon's new version, after reading the rewrite as a store would; its line
gains `new_version`, or `not_applied` and why. The old version is kept as
any replaced version is, for legal reads until it is purged, and each
rewrite is a `replace` record in the tenant's audit log, with the actor
`cli`. A signed or an encrypted vCon is never rewritten. Back the data
directory up first; see [backup](#backup).

## MCP for an AI agent

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `mcp --client <client file>` | MCP messages on standard output | yes |

`mcp` is for an AI agent that starts its MCP servers as commands. It reads MCP
messages on standard input, sends each to a running server's `/mcp` with one
API key, and writes the server's answers to standard output, so the agent
reaches the same tools, scopes and audit log as over HTTPS. It reads a client
file instead of the server's configuration, and it opens no data directory
and no master key, so it can run on another machine. It stops with exit code
0 when standard input ends.

```toml
url = "https://vcon.example.com:8443"
key_file = "/home/agent/.config/vcon-server/agent.token"
ca = "/home/agent/.config/vcon-server/ca.pem"
```

- `url`: the server's address. It must start with `https://`. `mcp` adds `/mcp`
  to an address without a path, so one client file serves `mcp`, `tui` and
  `vcon-client`. Up to release 0.7.4 write `/mcp` yourself, in a file for
  `mcp` alone. That is still taken.
- `key_file`: a file holding one API token and nothing else. The token is
  never on the command line or in the environment.
- `ca`: optional. PEM certificates to trust for the server, such as a private
  CA's; without it, the system's trusted roots are used.
- `tls_profile`: optional. `"hybrid"` (the default), `"approved"` (from
  release 0.6.6) or `"cnsa2"`, the algorithms the connection may use, as the
  server's `tls.profile`; see
  [the coming default](@/docs/post-quantum-tls.md#the-coming-default) and
  [the CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md).
- `allow_classical_tls`: optional, since release 0.7.1. `false` refuses a
  server without a post-quantum key exchange; see
  [refuse a classical key exchange](@/docs/post-quantum-tls.md#refuse-a-classical-key-exchange).

The command connects directly, through no proxy. It exits with code 1 when the
client file or the key file cannot be read, when the server cannot be reached,
or when the server refuses the key: `vcon-server: the server refused the key
(401)`. Like the other commands it locks its memory, so the account that runs
it needs the same memory-lock allowance.

When it does not reach the server, the message says why:

- `no certificate this client trusts signed it`: set `ca` to the file of the
  server's certificate authority, such as the `ca.pem` of getting started.
- `it is not for the name in url`: use a name that the certificate holds.
- `it has expired`: renew the server's certificate, or correct the clock of this
  machine.
- `failed to lookup address information`: correct the name in `url`.
- `Connection refused`: correct the port in `url`, or start the server.

## The terminal UI

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `tui --client <client file>` | a full-screen view of a tenant's vCons | yes |

`tui` shows the vCons of one key's tenant in the terminal, read from a
running server over its HTTP API: the list, and each vCon's uuid, version,
times and masked view, with no content until a reveal key shows one part,
which the audit log records. Like `mcp` it reads a client file (`url`, the
server's address; `key_file`; and the optional `ca`, `tls_profile` and `allow_classical_tls`) instead of the server's
configuration, opens no data directory and no master key, and locks its
memory. The release binaries, `cargo install` and a build from source carry
it (the cargo feature `tui`, on by default); a build made with
`--no-default-features` exits with code 1 and
`this build has no terminal UI`. It exits with code 0
when the user quits, and code 1 when the client file or the key file cannot
be used, or when standard input or standard output is not a terminal
(`a terminal is required`). See [the terminal UI](@/docs/tui.md).

## A fleet of servers

| Command | Prints | Runs beside `serve` |
|---|---|---|
| `fleet inventory --hosts <file> [--json] [--allow-loopback] [--tls-days <n>] [--purge-days <n>]` | a line for each server, a line for each archive of two or more, and a line for each finding; with `--json`, one object `{"servers", "archives", "findings"}` | yes |

Since 0.6.2, in a build with the cargo feature `fleet` (the release
binaries have it; another build exits 1 with
`this build has no fleet support`). It reads
[`GET /admin/inventory`](@/docs/http-api.md#inventory) from every server
its hosts file names, with the `inventory` key the file names for each,
and reads no server configuration and no data directory. It asks at most
64 servers at once, gives each 10 seconds, at most 64 header lines of
16 KiB together and a body of 1 MiB, and follows no redirect. A server's
name must resolve to no link-local, multicast, broadcast or unspecified
address, and to a loopback address only with `--allow-loopback`; the
connection goes to the address checked. Each text a server sends is
printed with its control characters replaced by U+FFFD. It exits 0 when
every server answered and nothing was found, and 1 otherwise. See
[read several servers as a fleet](@/docs/fleet.md), which lists the
findings.

## Which file a command reads

There are two files, and each has one flag:

- `--config <file>`: the server configuration file, with `listen`, `tls`,
  `data_dir` and `master_key`. Every command but `mcp`, `tui`,
  `fleet inventory`, `cert create` and `audit verify --log` reads it.
  It goes before or after the subcommand.
- `--client <file>`: the client file, with `url`, `key_file`, `ca` and
  `tls_profile`. Only
  `mcp` and `tui` read it. It goes after `mcp` or `tui`.

Each command's `--help` names the file it reads. A command without its file
exits 2 and names the flag to add:
`` `vcon-server tenant list` reads the server configuration file: add --config FILE ``,
or `` `vcon-server mcp` reads a client file: add --client FILE ``. A file of
the other kind exits 1 and names both kinds, decided from the keys it has:

```text
vcon-server: configuration: mcp.toml is a client file (it has url, key_file), not the server configuration file --config names (listen, tls, data_dir, master_key); mcp and tui read a client file, with --client
vcon-server: client file: vcon-server.toml is a server configuration file (it has listen, tls, data_dir, master_key), not a client file (url, key_file, ca, tls_profile, allow_classical_tls); the other commands read it, with --config
```

### Move mcp and tui to --client

Earlier releases took the client file of `mcp` and `tui` with `--config`.
That form still works in this release: the command prints one line,
`vcon-server: warning: --config on mcp names the client file; use --client`
(or `on tui`), and runs. A later release may refuse it, so change each
command line now.

Prerequisites: nothing changes on the server, and the client file and its key
file stay where they are. A command line kept outside this host changes there
too: an AI agent's MCP server settings (such as the `args` in a
`.mcp.json`), a script, or a systemd unit that starts `mcp` or `tui`.

1. Find every command line that runs `vcon-server mcp --config` or
   `vcon-server tui --config`.
2. On those lines only, replace `--config` with `--client`. Every other
   command keeps `--config`.

   ```sh
   vcon-server mcp --client ~/.config/vcon-server/mcp.toml
   vcon-server tui --client ~/.config/vcon-server/tui.toml
   ```

   In an agent's settings, the arguments become
   `["mcp", "--client", "/home/agent/.config/vcon-server/mcp.toml"]`.

To check it, run the command or restart the agent: standard error has no
`warning:` line, `tui` shows its screen, and the agent lists the server's
tools (see [connect an AI agent over MCP](@/docs/connect-mcp.md)).

If it fails:

- `--client goes after mcp or tui: vcon-server mcp --client FILE`: the flag
  was put before the subcommand; move it after `mcp` or `tui`.
- `` `vcon-server mcp` reads only the client file (--client); drop --config ``:
  the line has both flags; remove `--config`.
- `client file: <file> is a server configuration file`: `--client` names the
  server's file; name the client file the agent used before.
- `` reads the server configuration file: use --config FILE, not --client ``:
  `--client` was put on another command; that command keeps `--config`.

## Running beside the server

Commands marked "no" refuse while `serve`, or any other command, holds the
data directory, with exit code 1 and `the data directory is in use; stop the
server and any other command first`. The others run beside the server, and
the server sees their changes at its next request: a revoked key is refused at
once. A tenant's limits are the exception: the server reads them again within
about 10 seconds. See [operations](@/docs/operations.md#one-server-per-directory).

## A first tenant, from nothing

```sh
sudo -u vcon vcon-server tenant create acme --config /etc/vcon-server/vcon-server.toml
# {"id":"3f0c…"}
sudo -u vcon vcon-server key create --operator --label ops --config /etc/vcon-server/vcon-server.toml
# {"expires_at":"…","id":"…","token":"vcs_…"}   keep this token: it manages tenants over HTTP
sudo -u vcon vcon-server key create --tenant 3f0c… --scope write --label recorder-1 \
  --config /etc/vcon-server/vcon-server.toml
# {"expires_at":"…","id":"…","token":"vcs_…"}   give this one to the producer
```
