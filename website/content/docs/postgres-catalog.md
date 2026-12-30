+++
title = "Keep the catalogs in PostgreSQL"
description = "Preview: keep the registry and every tenant's catalog in a PostgreSQL database, reached over TLS, served by one server or several: the database's side, the roles, the schema and `migrate`, TLS and client certificates, the configuration, the secret files, the first start, the commands, backups, key rotation, and what each refusal means."
weight = 33

[extra]
group = "how-to"
+++

**This page is a preview.** With `catalog.backend = "postgres"` the server
keeps its registry ([tenants](@/docs/glossary.md#tenant), keys, users, the admin log) and every
tenant's [catalog](@/docs/glossary.md#catalog) (which [vCons](@/docs/glossary.md#vcon) and versions it holds, their keys, its [audit
log](@/docs/glossary.md#audit-log)) in a PostgreSQL database, in place of the SQLCipher files in the data
directory. The sealed objects stay in the S3 bucket, and what the database
holds of a vCon is sealed or keyed as the files were.

**Purpose.** The catalogs are then backed up, replicated and failed over
with PostgreSQL's own tools, on a host other than the server's. What it
does not change: the API, the keys, the bucket's contents, and the [master
key](@/docs/glossary.md#master-key) file, which never leaves the server's host.

**What the database holds.** The uuid of a vCon is kept as an HMAC and a
sealed copy. A version's form, gzip flag and size, an audit record's
target and a vCon's [consent record](@/docs/glossary.md#consent-record) are sealed. Times, holds, counts and
random ids are in the clear, and so are an audit record's actor, action and
status, the purpose a read named, the id and algorithm of the key a stored
vCon's signer claimed, and the fingerprint of an erased party. A tenant that
is removed keeps its audit records.

It is a preview because of
[the limits below](#the-limits-of-the-preview): read them before using it.

CI runs the commands on this page on each push to main, every night and
on release pull requests, but for eight that its one host cannot run or
that would change what the next steps need: the check of the package
source, the login with a client certificate, the upgrade of an older
schema, the question for the `MAINTAIN` grant, the attempt to empty a log,
the second host's start, the list of leases, and the move back. It runs
them after
[getting started](@/docs/getting-started.md) and
[keep vCons in an S3 bucket](@/docs/s3-storage.md), on Debian 13 with
PostgreSQL 18 from the PostgreSQL project's apt repository, the database
on the server's own host, and a
server built with the `postgres` feature. The messages under
[when it does not start](#when-it-does-not-start) that no step here prints
were printed by the server built from this release's source.

**Which builds have it.** From 0.4.6 on, the release binaries have the
`postgres` cargo feature, so a server installed from one of them needs
nothing more. Release 0.4.5's binaries were built before that: a server
from one of them stops with
[the build has no PostgreSQL support](#the-build-has-no-postgresql-support).
`cargo install vcon-server` and a build from source build the default
features, and `postgres` is outside them:
[install with cargo](@/docs/install.md#install-with-cargo) gives the
command that adds it.

## The limits of the preview

The other pages link here for these and do not repeat them.

- **Every server of a database runs the same release.** Several servers
  serve one database (see
  [several servers on one database](#several-servers-on-one-database)),
  but a server of 0.4.17 or earlier serves a database alone, so a server
  of a later release beside it is refused at start, and it is refused
  beside one.
- **Tenants move with `catalog move`.**
  [`catalog move --to postgres`](#move-the-data-directory-s-catalogs-into-postgresql)
  moves a data directory's catalogs into an empty database, and the
  bucket prefix's claim with them; `catalog move --to local` (since 0.6.2)
  moves them back (see [move them back](#move-them-back)). A tenant with
  packed versions does not move either way. Setting
  `catalog.backend` to `"postgres"` alone moves nothing: the server then
  serves the database, which has no tenant, and the data directory's
  claim keeps it from the deployment's prefix.
- **A new database needs a bucket prefix of its own.** The prefix a data
  directory claimed is refused to a database until `catalog move` gives
  it the claim (see
  [the bucket prefix belongs to something else](#the-bucket-prefix-belongs-to-something-else)).
- **The backup is PostgreSQL's.** A backup is `pg_dump` of the database or
  a base backup, the bucket, and the master key file, kept together (see
  [back it up](#back-it-up)). `vcon-server backup` is refused, and so is
  `storage move-objects`, each with what to use.
- **Nine commands need every server stopped:** `rekey master`,
  `rekey tenant`, `tenant create`, `tenant remove`, `check`, `recheck`,
  `audit erasures-missing`, `catalog move` and `migrate` (see [commands beside a server, and alone](#commands-beside-a-server-and-alone)).
- **No connection pooler in transaction mode.** A session's lock would be
  held by no connection (the same section says why). No pooler was tested,
  in any mode.
- **Tested on PostgreSQL 18, and not on managed services**
  (Amazon RDS, Cloud SQL, Azure):
  [what was tested, and what was not](#what-was-tested-and-what-was-not)
  gives the versions and what ran on each.
- **`catalog.postgres.pool` is at least 2.** One connection holds the
  locks for as long as the server runs (see
  [the pool is too small](#the-pool-is-too-small)).
- **Run `migrate` first after an upgrade.** A new binary refuses a
  database of an older schema version. A database that release 0.4.5
  migrated is at version 6, one that releases 0.4.6 to 0.4.14 migrated is
  at version 13, one that releases 0.4.15 to 0.4.17 migrated is at
  version 14, one that release 0.4.18 migrated is at version 15, one that
  release 0.4.19 migrated is at version 16, one that releases 0.4.20 to
  0.4.22 migrated is at version 18, one that releases 0.4.23 to 0.4.25
  migrated is at version 21, one that releases 0.4.26 to 0.6.6
  migrated is at version 22, and `main` uses version 23 (see
  [after an upgrade from 0.4.5](#after-an-upgrade-from-0-4-5)).
- **The data directory stays.** It holds the two lock files of
  [the commands](#commands-beside-a-server-and-alone) and nothing else.

## Upgrading from 0.4.5

- **A deployment with its catalogs in the data directory** (no `[catalog]`
  table in its configuration, or `backend = "local"`): nothing changes.
  The feature does nothing until `catalog.backend` is `"postgres"`.
- **A deployment that set `catalog.backend = "postgres"` on 0.4.5:** on
  0.4.5 its server stopped at start, a release binary because it had no
  PostgreSQL support and a build with the feature after it had checked
  the database. Release 0.4.6 serves from the database, which is
  empty of tenants. Run `migrate` before the first start, as
  [after an upgrade from 0.4.5](#after-an-upgrade-from-0-4-5) shows, and
  read the limits above: the tenants of the data directory are not in
  the database.

## What was tested, and what was not

- **PostgreSQL 18.6.** CI runs the connector's and the pool's tests
  against it on each push to main, each pull request from a branch of
  this repository, and every night, in containers with TLS: a primary with one
  test role for each way of logging in, a hot standby of it, and a server
  with ssl off. PostgreSQL 18 is the one release supported.
- **PostgreSQL 18 on Debian 13, from the PostgreSQL project's apt
  repository.** CI runs this page's steps against it: one server, logged
  in to with a password.
- **An older release is not supported.** Since 0.6.1, on PostgreSQL 17 or
  earlier the server still starts, and logs a warning such as `PostgreSQL 16 is not
  supported; 18 is`; `check` counts the same text as a problem, in its
  summary's `catalog_problem`.
- **Not tested:** PostgreSQL 17 and earlier, managed services (Amazon RDS,
  Cloud SQL, Azure), connection poolers, and a server certificate with an
  Ed25519 key (see [TLS](#tls)).

## Before you start

- PostgreSQL 18, with `ssl = on` and a server certificate whose
  subject alternative names hold every host name or address the
  configuration gives in `hosts`.
- The sealed objects in an S3-compatible bucket: `storage.objects = "s3"`,
  as [keep vCons in an S3 bucket](@/docs/s3-storage.md) sets up. A
  catalog in PostgreSQL is refused with objects in the data directory,
  since every server that shares the catalog must be able to read the
  objects it names.
- On the database host, `pg_hba.conf` lines that let the server's role in
  only over TLS (`hostssl`), and only with SCRAM-SHA-256 or a client
  certificate.
- A superuser on the database host, to make the roles and the database.
  The steps below run on one host that holds PostgreSQL and vcon-server
  both; with two hosts, each heading says which host its steps are for.
- One shell for the steps: later steps use variables that earlier steps
  set, and `$MONITOR` of [getting started](@/docs/getting-started.md).

## On the database host

Install PostgreSQL 18. Debian 13 packages PostgreSQL 17, so add the
PostgreSQL project's apt repository first, with the script Debian's
`postgresql-common` package holds for it:

<!-- docs-test: skip the scenario's image holds PostgreSQL 18 from this repository, and the scenario reads no package source -->
```sh
sudo apt-get install -y -qq postgresql-common >/dev/null
sudo /usr/share/postgresql-common/pgdg/apt.postgresql.org.sh -y
```

Then install it:

<!-- docs-test: only apt -->
```sh
sudo apt-get install -y -qq postgresql-18 >/dev/null
```

The package starts the server on a host. Where it does not, as in a
container whose image stops packages from starting services, start it; the
second command waits until it answers:

```sh
sudo systemctl start postgresql
timeout 30 sh -c 'until sudo -u postgres psql -Atc "SELECT 1" 2>/dev/null; do sleep 1; done'
```

```text
1
```

Find where this server keeps its configuration and its data:

```sh
PGETC=$(dirname "$(sudo -u postgres psql -Atc 'SHOW config_file')")
PGDATA=$(sudo -u postgres psql -Atc 'SHOW data_directory')
sudo -u postgres psql -Atc 'SHOW server_version_num' | cut -c1-2
```

```text
18
```

Give the server a certificate that holds the name vcon-server reaches it
by, here `db1.example.com`. With a certificate from your certificate
authority, install it and its key as `server.crt` and `server.key` in the
data directory. To try it without one, make a self-signed certificate; the
`-addext` options mark it as a TLS server's and not an authority's, which
vcon-server requires:

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 365 \
  -subj /CN=db1.example.com -addext subjectAltName=DNS:db1.example.com \
  -addext basicConstraints=critical,CA:FALSE -addext keyUsage=critical,digitalSignature -addext extendedKeyUsage=serverAuth \
  -keyout pg-server.key -out pg-server.pem 2>/dev/null
sudo install -m 0600 -o postgres -g postgres pg-server.key "$PGDATA/server.key"
sudo install -m 0644 -o postgres -g postgres pg-server.pem "$PGDATA/server.crt"
```

Turn TLS on with that certificate, and store passwords as SCRAM (the
default since PostgreSQL 14). Debian's `postgresql.conf` reads every file in
`conf.d`; elsewhere, put the four lines in `postgresql.conf` itself. Then
restart PostgreSQL:

```sh
printf '%s\n' "ssl = on" "ssl_cert_file = 'server.crt'" "ssl_key_file = 'server.key'" "password_encryption = 'scram-sha-256'" \
  | sudo tee "$PGETC/conf.d/vcon.conf" >/dev/null
sudo systemctl restart postgresql
timeout 30 sh -c 'until sudo -u postgres psql -Atc "SHOW ssl" 2>/dev/null; do sleep 1; done'
```

```text
on
```

Make three roles and a database, as a superuser. Each login role gets a
random password, kept in a shell variable until it is installed in a file:

```sh
PG_PASSWORD=$(openssl rand -hex 24)
PG_MIGRATE_PASSWORD=$(openssl rand -hex 24)
sudo -u postgres psql -q -v ON_ERROR_STOP=1 \
  -c "CREATE ROLE vcon_owner NOLOGIN NOSUPERUSER NOBYPASSRLS" \
  -c "CREATE ROLE vcon_app LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '$PG_PASSWORD'" \
  -c "CREATE ROLE vcon_migrate LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '$PG_MIGRATE_PASSWORD'" \
  -c "GRANT vcon_owner TO vcon_migrate" \
  -c "CREATE DATABASE vcon OWNER vcon_owner"
sudo -u postgres psql -Atc "SELECT rolname FROM pg_roles WHERE rolname LIKE 'vcon\_%' ORDER BY 1"
```

```text
vcon_app
vcon_migrate
vcon_owner
```

- `vcon_owner` owns the schema; nobody logs in as it.
- `vcon_app` is the role the server logs in as. It reads and writes rows,
  never the schema. Row-level security gives a statement from it with no
  tenant set no row, to read or to change, and refuses the statement at the
  first row it examines. A statement that examines no row, such as a
  prepared statement on a table with no rows, can end with nothing in place
  of the refusal.
- `vcon_migrate` is the role `vcon-server migrate` logs in as. Keep its
  password apart from the server's: a server that logs in with a role that
  owns the tables, or can act as `vcon_owner`, is refused. If your server
  must log in as another role name, make that role a member of `vcon_app`.

Then let the two roles in, over TLS and with SCRAM only. The lines go at
the top of `pg_hba.conf`, before any line that would match the roles with
another method:

```sh
sudo sed -i '1i hostssl vcon vcon_app 0.0.0.0/0 scram-sha-256\nhostssl vcon vcon_app ::/0 scram-sha-256\nhostssl vcon vcon_migrate 0.0.0.0/0 scram-sha-256\nhostssl vcon vcon_migrate ::/0 scram-sha-256' "$PGETC/pg_hba.conf"
sudo -u postgres psql -Atc 'SELECT pg_reload_conf()'
sudo -u postgres psql -Atc "SELECT type, user_name, auth_method FROM pg_hba_file_rules WHERE database = '{vcon}' AND error IS NULL"
```

```text
t
hostssl|{vcon_app}|scram-sha-256
hostssl|{vcon_app}|scram-sha-256
hostssl|{vcon_migrate}|scram-sha-256
hostssl|{vcon_migrate}|scram-sha-256
```

Narrow `0.0.0.0/0` and `::/0` to the servers' addresses. With vcon-server
on another host, also set `listen_addresses` in `postgresql.conf` to an
address that host reaches, and restart PostgreSQL.

## TLS

Every connection is TLS. There is no setting that turns TLS off or stops
the checks:

- The server's certificate chain must lead to an authority in
  `catalog.postgres.ca_file`, or, without that key, to one of the system's.
- The certificate must hold the host name or IP address the connection was
  made to, as written in `hosts`.
- A server that answers without TLS is refused, and so is a Unix socket
  host, which has none.

With a password, the server accepts only SCRAM-SHA-256 with channel binding
(`SCRAM-SHA-256-PLUS`), which binds the password exchange to the TLS
connection, so a machine in the middle with another certificate cannot
relay it. A server that asks for `md5`, for a plain `password`, or for
nothing (`trust`) is refused before the password is sent. The channel
binding is a hash of the server's certificate, which tokio-postgres-rustls
0.14.0 computes for RSA and ECDSA certificates and, by its source, not for
Ed25519 ones; with an Ed25519 server certificate every password login is
refused (not tested here).

### Client certificates

A client certificate can replace the password, or go with it. Its subject's
common name (CN) is the role name. In `pg_hba.conf`:

```text
hostssl vcon vcon_app 0.0.0.0/0 cert
```

for the certificate alone, or, for the certificate and the password:

```text
hostssl vcon vcon_app 0.0.0.0/0 scram-sha-256 clientcert=verify-full
```

The server's `ssl_ca_file` must hold the authority that signed the client
certificate. With a certificate and no password, the server's answer to a
`cert` line and to a `trust` line is the same, so vcon-server cannot tell
them apart: check `pg_hba.conf` for a `trust` line that matches the role.

## The secret files

These steps, and the rest of the page, are for the vcon-server host.

The password and the client certificate's key are each in a file that
gives other users no access: no bit of `0007` set. The group may read it,
for a file owned by root and readable by the service's group. Install each
password on one line, and the certificate vcon-server is to trust for the
database (your authority's, or the self-signed one from above):

```sh
printf %s "$PG_PASSWORD" | sudo install -m 0600 -o vcon -g vcon /dev/stdin /etc/vcon-server/pg.password
printf %s "$PG_MIGRATE_PASSWORD" | sudo install -m 0600 -o vcon -g vcon /dev/stdin /etc/vcon-server/pg-migrate.password
sudo install -m 0644 -o vcon -g vcon pg-server.pem /etc/vcon-server/pg-ca.pem
unset PG_PASSWORD PG_MIGRATE_PASSWORD
sudo stat -c '%a %U %n' /etc/vcon-server/pg.password /etc/vcon-server/pg-migrate.password
```

```text
600 vcon /etc/vcon-server/pg.password
600 vcon /etc/vcon-server/pg-migrate.password
```

A client certificate's key is installed the same way, as the file
`client_key_file` names:

<!-- docs-test: skip the run logs in with a password, not a client certificate -->
```sh
sudo install -m 0600 -o vcon -g vcon pg-client.key /etc/vcon-server/pg-client.key
```

The server reads every file `[catalog.postgres]` names once, when it
starts, before it connects, and never again: each new connection is made
from what it read. A message never holds the password or the key.

The certificate names `db1.example.com`. Until DNS gives that name to the
database host, add it to `/etc/hosts` on the vcon-server host:

```sh
echo '127.0.0.1 db1.example.com' | sudo tee -a /etc/hosts
```

```text
127.0.0.1 db1.example.com
```

## The configuration

Add the `[catalog]` table to the configuration, beside the `[storage]`
table of the bucket. Every key, with its default, is on the
[configuration page](@/docs/configuration.md#catalog-in-postgresql). A
whole configuration, with two database hosts and a client certificate:

```toml
listen = "0.0.0.0:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"

[storage]
objects = "s3"

[storage.s3]
endpoint = "https://objects.example.com:9000"
region = "us-east-1"
bucket = "vcon"
path_style = true
access_key_id = "vcon-server"
secret_access_key_file = "/etc/vcon-server/s3.secret"

[catalog]
backend = "postgres"

[catalog.postgres]
hosts = ["db1.example.com", "db2.example.com"]
dbname = "vcon"
user = "vcon_app"
ca_file = "/etc/vcon-server/pg-ca.pem"
password_file = "/etc/vcon-server/pg.password"
client_cert_file = "/etc/vcon-server/pg-client.pem"
client_key_file = "/etc/vcon-server/pg-client.key"
```

The steps here add the two tables to the configuration that
[keep vCons in an S3 bucket](@/docs/s3-storage.md) left, with one host and
a password. Stop the server first: the configuration is read at start.

The bucket's prefix changes too. The data directory claimed the prefix it
serves, and a database is refused a prefix that a data directory or
another database claimed, so the database gets the prefix `pg/` of the
same bucket (`storage.s3.prefix`), which nothing has written to:

```sh
sudo systemctl stop vcon-server
sudo sed -i '/^bucket = /a prefix = "pg/"' /etc/vcon-server/vcon-server.toml
printf '%s\n' '' '[catalog]' 'backend = "postgres"' '' '[catalog.postgres]' 'hosts = ["db1.example.com"]' \
  'dbname = "vcon"' 'user = "vcon_app"' 'ca_file = "/etc/vcon-server/pg-ca.pem"' \
  'password_file = "/etc/vcon-server/pg.password"' \
  | sudo tee -a /etc/vcon-server/vcon-server.toml >/dev/null
sudo tail -n 9 /etc/vcon-server/vcon-server.toml
```

```text
[catalog]
backend = "postgres"

[catalog.postgres]
hosts = ["db1.example.com"]
dbname = "vcon"
user = "vcon_app"
ca_file = "/etc/vcon-server/pg-ca.pem"
password_file = "/etc/vcon-server/pg.password"
```

- **Hosts.** Each is a DNS name in ASCII, an internationalized name in its
  `xn--` form, or an IP address (an IPv6 address without brackets). They
  are tried in order, each for at most `connect_timeout` seconds. A standby
  is passed over for the next host.
- **Names.** `dbname` and `user` may hold any character but NUL, up to 63
  bytes: PostgreSQL would cut a longer name and name another database or
  role.
- **Timeouts.** `statement_timeout` and `lock_timeout` are set on every
  connection, in whole seconds, up to 2147483, the longest PostgreSQL
  holds.
- **A database host that is gone without a word.** Since 0.7.6 a call to it
  fails after about 15 seconds, or `lock_timeout` and 5 seconds if that is
  longer. A statement that
  takes long is not cut: only packets that nobody acknowledges count. On a
  system other than Linux the limit holds for a connection that waits, and not
  for bytes just sent.
- **The pool.** At most `pool` connections are open at once. A request
  waits at most `connect_timeout` seconds for a free one.

## Make the schema

Until the schema is made, the server and every command refuse the
database, and say what to run:

<!-- docs-test: exit 1 -->
```sh
sudo -u vcon vcon-server check --config /etc/vcon-server/vcon-server.toml
```

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the database has no vCon schema: run vcon-server migrate
```

`vcon-server migrate` makes the catalog's schema in the database, as
`vcon_owner`, one transaction per schema version. A `migrate` that fails
part way stops at the last version it finished, and running `migrate`
again continues from there; the backup taken before it is still the way
back. It needs no data
directory or master key, only `[catalog.postgres]`, so run it with a copy
of the configuration whose `user` and `password_file` are `vcon_migrate`'s:

```sh
sudo sed -e 's/^user = "vcon_app"/user = "vcon_migrate"/' -e 's|/pg\.password"|/pg-migrate.password"|' /etc/vcon-server/vcon-server.toml \
  | sudo install -m 0400 -o vcon -g vcon /dev/stdin /etc/vcon-server/vcon-migrate.toml
sudo -u vcon vcon-server migrate --config /etc/vcon-server/vcon-migrate.toml
```

It takes the two locks every server and command shares and refuses if
another holds them, so no server may run during a migration. It says what
it found and what it left:

```text
{"from":0,"message":"schema version 0 to schema version <version>","migrated":true,"to":<version>}
```

Run it again after an upgrade of the binary; a schema already at the
binary's version is left alone:

```sh
sudo -u vcon vcon-server migrate --config /etc/vcon-server/vcon-migrate.toml | jq -c '{migrated, same: (.from == .to)}'
```

```text
{"migrated":false,"same":true}
```

The server never migrates at start: with several instances, one starting
up would change the schema under the others. After each migration, every
new connection reads the schema's version and refuses any other than the
binary's.

### After an upgrade from 0.4.5

Releases 0.4.4 and 0.4.5 leave the schema at version 6. A build of 0.4.2 or
0.4.3 with the `postgres` feature, which no release binary had, leaves it at
version 1.
Releases 0.4.6 to 0.4.14 make version 13, releases 0.4.15 to 0.4.17
make version 14, release 0.4.18 makes version 15, release 0.4.19 makes
version 16, and releases 0.4.20 to 0.4.22 make version 18.
Releases 0.4.23 to 0.4.25 make version 21.
Releases 0.4.26 to 0.6.6 make version 22.
Release 0.7.7 makes version 23, as releases 0.7.0 to 0.7.6 do, so a
database that a release before 0.7.0 migrated needs the command once
more, with the new binary and before any server starts:

<!-- docs-test: skip the run starts from a new database, which the step above brought to this build's version -->
```sh
sudo -u vcon vcon-server migrate --config /etc/vcon-server/vcon-migrate.toml
```

```text
{"from":6,"message":"schema version 6 to schema version 23","migrated":true,"to":23}
```

From version 13 the line says `"from":13`, from version 14 `"from":14`,
from version 15 `"from":15`, from version 16 `"from":16`, from version 18
`"from":18`, from version 21 `"from":21`, and from version 22 `"from":22`. Until then a server stops
with
`the database schema is version 6, older than this binary's 23: run vcon-server migrate`.

### Schema versions

What each version of the schema after 6 changes, for an operator who
reads the database or grants on it. Versions 7 to 17 change no row there
is. Version 7 changes two things:

- The `version` table gains the column `seq`, a number PostgreSQL gives
  each version as it is stored. Two versions of one vCon can hold the same
  time of storing, and the order of a vCon's versions is read by that time
  and then by `seq`.
- `vcon_app` is granted `MAINTAIN` on the tables `version`, `vcon` and
  `tombstone`. After a purge the server will run `VACUUM` on those three,
  so the bytes of the deleted rows leave the table files sooner. A
  database that version 7 migrated on PostgreSQL 16 or earlier, which has
  no such privilege, was not granted it, and the server's `VACUUM` there
  is skipped with a warning in PostgreSQL's log while autovacuum does the
  same work later; after moving it to PostgreSQL 18, grant it as the
  database's owner with
  `GRANT MAINTAIN ON vcon.version, vcon.vcon, vcon.tombstone TO vcon_app`.
  To check the grant:

<!-- docs-test: skip the scenario runs migrate and does not ask PostgreSQL for the grant -->
```sh
sudo -u postgres psql -At -d vcon -c "SELECT has_table_privilege('vcon_app', 'vcon.version', 'MAINTAIN')"
```

```text
t
```

Version 8 adds triggers and grants nothing:

- PostgreSQL numbers each row of the tables `version`, `manifest`, `audit`
  and `admin_audit` in their column `seq`, whatever the statement that
  stores the row says, and keeps the number when the row is updated.
  The newest version of a vCon is read by it. The numbers of a table rise
  by two for each row: they give an order, not a count.
- The audit logs, the tables `audit` and `admin_audit`, take new records.
  A record there is changes in one way: the `count` of a record the server
  counts requests in goes up. Every other `UPDATE`, every `DELETE`
  and every `TRUNCATE` is refused, for `vcon_owner` as for `vcon_app`. The
  owner of a table can drop its triggers, which is one reason no server
  logs in as `vcon_owner`.

Version 9 replaces the function those triggers run, and makes no table
and no trigger. Under version 8 an `UPDATE` passed when it added exactly
one to a count. Under version 9 it passes when the record is one the
server counts requests in, the new `count` is larger than the old one,
and no other column is different, so the server writes the refused
requests of a minute with one statement. The count only grows: an
`UPDATE` that sets it to the same number or to a smaller one is refused.

Version 10 changes who reads the table `tenant_lock`, which holds one
row for each tenant that has a catalog. A transaction of the registry
now reads every row of it, and writes none: the server lists with it
the tenants that have a catalog, to remove one that a cut-off create or
removal left with no row in the registry. A tenant's transaction reads
and writes its own row and no other, as before. No other table changes.

Version 11 gives each tenant's audit log a key of its own. The table
`audit_key` holds that key, sealed under the tenant's catalog key, and
each record in `audit` names the key that sealed its target, in the new
column `key_id`. Before version 11 a record's target was sealed under
the catalog key itself, and a rotation of the tenant key would have had
to write every record again, which version 8 refuses. `vcon_app` reads
an audit key, makes one and seals one again; no role is granted a
`DELETE` there, a record cannot name a key its tenant does not have, and
a key that a record names cannot be deleted. The registry's log,
`admin_audit`, is not changed. A database of the preview holds no audit
record, since its server stops after it connects, so version 11 converts
none.

Version 12 makes the table `registry_key`, whose one row names the
catalog key the registry's columns are sealed under, and gives the
registry's audit log a key of its own. The registry is the part of the
database that belongs to no tenant: the tenants, the API keys, the users
and their sessions. The id in `registry_key` is the id of a key derived
from the master key: a server that opens the registry under another
master key is refused with what it finds there, and a rotation of the
master key moves the id with the columns. The table `admin_audit_key`
holds the key of the registry's log, sealed under the registry's keys,
and each record in `admin_audit` names the key that sealed its target,
in the new column `key_id`, as a tenant's record does since version 11.
`vcon_app` reads the id, writes it once and changes it; it reads an
audit key, makes one and seals one again; no role is granted a `DELETE`
on either table, a record cannot name a key the log does not have, and a
key that a record names cannot be deleted. A database of the preview
holds no row of the registry, so version 12 converts none.

The statements of a rotation of the master key move the registry in one
transaction, with the registry's lock held. Every tenant key, a pending
one too, is wrapped again under the new master key. The sealed columns
and the lookup values of the tenants, API keys, users, memberships,
settings and sessions are made again under the new key, and the key of
the registry's log is sealed again. The rows of `master_key_use` give
way to one row for the new key, the id in `registry_key` is moved, and
the rotation is recorded in `admin_audit`. The transaction changes all
of them or none, and no record of the log is changed. A registry that is
under the new key already is left as it is, so a rotation can be asked
for again; a registry under neither key is refused. `vcon-server rekey
master` runs those statements, with every server stopped (see
[rotate the keys](#rotate-the-keys)).

Version 13 makes the table `storage_claim`, whose one row holds the
claim of the bucket prefix: the random id that binds a prefix to one set
of catalogs, as [the bucket's claim](@/docs/s3-storage.md#one-server-per-bucket-and-prefix)
describes. Catalogs in a data directory keep the id in the file
`storage.claim`; catalogs in PostgreSQL keep it in this row, so every
server on the database reads the same claim, and a server on another
database is refused the prefix. The table takes one row, and an id is 32
lowercase hexadecimal digits. `vcon_app` reads the claim and writes it
once, in a transaction of the registry; no role is granted an `UPDATE`
or a `DELETE` there. A database of the preview holds no claim, so the
table starts empty.

Version 14 makes the table `pending_write`, where a tenant's writes
under way are recorded. A store or a replace adds a row, the version's
id and the time the write began, before it writes the version's object
to the bucket, and deletes the row in the transaction that adds the
version's row. Start-up recovery removes an object that no row of
`version` names; a row of `pending_write` younger than an hour marks
the object of a write under way, which recovery keeps when other
servers may be writing: a server always assumes they may, and a command
that runs alone, which no server runs beside, takes every such row for a
cut-off write's. A write whose row recovery took
adds no row of its own and fails. `vcon_app` reads, adds and deletes the
rows and is granted no `UPDATE`; the id and the time are in the clear,
and the table starts empty. Version 14 also adds the column `removing`
to `tenant_lock`, false for every row. A tenant's removal sets it in its
first transaction, which waits for every write of the tenant under way,
and only then deletes the tenant's objects and rows. A write, and the
last step of a read, on any server refuse a tenant whose row is marked,
as a removed tenant's, so a read that races the removal is never
answered as damaged. A removal cut off leaves the row marked, and the
next start removes the tenant again. The mark is set in the
transaction that removes the tenant's row from the registry, together with
the last look for a version or a [legal hold](@/docs/glossary.md#legal-hold) that refuses the removal.
Since 0.7.6 a removal that finds the tenant busy lets go of the registry after
100 ms and tries again, for 30 seconds in all, so that keys and other tenants
can be changed meanwhile. After that the answer is 503 with `Retry-After`, and
the tenant is served as before.

Version 15 makes the table `pending_tenant`, where the registry records
its tenant creates under way. A create adds a row, the tenant's id and
the time the create began, before it makes the tenant's space (its row
of `tenant_lock` and its prefix in the bucket), and deletes the row in
the transaction that adds the tenant's row. Start-up recovery removes a
space that no row of `tenant` names; a row of `pending_tenant` younger
than an hour marks the space of a create under way, which recovery keeps
when other servers may be writing. A create whose row recovery took adds
no tenant and fails. The rows are the registry's, read and written in
its transactions only; `vcon_app` reads, adds and deletes them and is
granted no `UPDATE`. The id and the time are in the clear, and the table
starts empty.

Version 15 also makes the table `pending_file`, where each tenant
records its pack files under way. A pack run, and the rewrite of a
purge, add a row, the file's id and the time its writing began, before
they put a new Parquet file in the bucket, and delete the row in the
transaction that records the file in `parquet_file`. Start-up recovery
removes a pack file that no row of `parquet_file` names; a row of
`pending_file` younger than an hour marks a file under way, which
recovery keeps when other servers may be writing. A run whose row
recovery took records nothing, and its versions stay in their objects
for the next run. The rows are the tenant's, under the policy of
`pending_write`; `vcon_app` reads, adds and deletes them and is granted
no `UPDATE`. The file id and the time are in the clear, and the table
starts empty.

From version 15 every time that one server writes and another judges is
the database's clock: each transaction reads `clock_timestamp()` once,
in the batch that begins it and after the tenant's lock, and writes and
judges by that one reading. That covers the rows of `pending_write`,
`pending_tenant` and `pending_file`, a version's and a vCon's store
time, the time a pack file is unnamed, the time a manifest is written, a
session's times, an access key's expiry and last use, the start of a
tenant key's and of the master key's use, and the time of an audit
record. So servers whose clocks differ still agree on which write is
under way, which version is due for purge, when a session or a key has
ended, and when a reader's grace is over. A time an earlier release
wrote keeps its server's clock, and is judged by the database's from
version 15 on.

Version 15 also makes the table `lease`, where the registry records
which server does a job that one server does for all: the purge sweep,
the pack run and the audit checkpoint. A row holds the job's name, its holder, the time it
was taken and the time it ends. Both times are by the database's clock
(`now()` in the one statement that takes or renews a lease), and no
server's own clock is read, so servers whose clocks disagree still agree
on the holder. The holder is 128 random bits made at each start, then
the host name and process id: a server that starts again is a new
holder and waits for its earlier lease to end. The rows are the
registry's; `vcon_app` reads, adds, changes and deletes them. The table
starts empty.

Version 16 adds the columns of a key backend, a KMS or an HSM that wraps
keys in place of the master key file. Each row of `tenant` gains
`wrap_ref` and `wrapped_kek`: the backend's key, as `kind:key`, and the
`key-wrap` blob of the key-encryption key its tenant key is wrapped
under, with `pending_wrap_ref` and `pending_wrapped_kek` for the pending
key of a rotation. A CHECK keeps each pair whole: both NULL, the key
under the master key file, or both set. The one row of `registry_key`
gains `wrapped_root` and `pending_wrapped_root`, the blob of the root the
registry's keys are derived from when a backend holds it. `vcon_app` may
update those two columns. Every row there is keeps NULL in each new
column, so no row is rewritten. This build writes none: it refuses to move
the root key of a registry in PostgreSQL to a key backend, which it does
only for a registry in the data directory.

Version 17 adds the table `tenant_usage`, each tenant's storage counter
for [tenant limits](@/docs/tenant-limits.md): one row a tenant at most,
with the `bytes` of every kept version as it was received, the kept
`versions`, and the `vcons` that hold one, in the clear as the other
counts of the catalog are. A write that adds or purges a version changes
the row in its own transaction, under the tenant's lock row, so every
server of the database keeps it exact. The migration adds no row: a
version's size is sealed, so a server counts a tenant's rows under its
lock when it first needs the figure, and no row means the tenant is not
counted yet. The table has row-level security as the other tables of a
tenant do, and `vcon_app` may select, insert, update and delete its rows.
Version 17 also adds the table `tenant_limit`, the limits an operator
sets for one tenant: one row a tenant and name, its value sealed as a
setting's is. The rows are the registry's, as `tenant_setting`'s are, so
a tenant's transaction cannot read or change them. The migration adds no
row; `vcon-server tenant limits` and `PUT /admin/tenants/{id}/limits` write
them.

Version 18 makes every audit log a hash tree. Each row of `audit` and
`admin_audit` gains `n`, its place in its log's tree from 0, `leaf`, the
32-byte SHA-256 leaf of the record, and `closes`, the place of the
counted record it closes. A unique index holds one record at each place
of a log, and the server writes a record only at the place one past the
log's last. The tables `audit_chain` (one row for each tenant, under the
tenant's policy) and `admin_audit_chain` (one row) name the records
written before the tree, by their largest seq and their number; the
server writes the row with the log's first record of the tree, and
`vcon_app` reads and adds them only. The rule of version 9 is narrower:
no count is added to a counted record that a record closes. The server
adds a count only to an open counted record of the tree, so a counted
record written before the tree keeps its count. Every record
there is keeps NULL in each new column, so the migration reads and
rewrites no row, and its time does not grow with a log.

Version 18 also makes the tables of the signed checkpoints.
`audit_checkpoint` (by tenant, under the tenant's policy) and
`admin_audit_checkpoint` hold each checkpoint of a log: the records it
covers, the roots of the tree it folds the next records onto, its
payload, its signature, the id of the key that signed it, and its
time. `audit_signing_key` and `admin_audit_signing_key` hold each log's
signing keys by ordinal: the key id, the public key, and the key's seed
sealed under the tenant's catalog key (the registry's for the admin
log), as the audit key is sealed. A rotation of that key seals each seed
again. `server_checkpoint` holds the server checkpoints, each one root
over the newest checkpoint of every log, signed by the admin log's key,
and `audit_deployment` holds the installation's id. `vcon_app` reads and
adds rows of these six tables, and changes only the sealed seed of a
signing key; a trigger refuses every `UPDATE`, `DELETE` and `TRUNCATE`
of a checkpoint, from every role.

Version 19 adds the column `consent_sealed` to `vcon`: the JSON of the
uuid's consent record sealed under the tenant's column keys, bound to the
row's tenant, table, column and `uuid_mac`, as a version's form and size
are, so the purposes and `granted_by` are not in the clear. NULL means no
record, which is every uuid there is, so the migration reads and rewrites
no row, and its time does not grow with a tenant. The record is part of
the uuid's row: a purge deletes the row and the record with it, and a
re-seal of the tenant's uuids (`vcon-server rekey tenant`) seals the
record again with the row's new MAC. `vcon_app` reads and changes the
column as it does the others of the table.

Version 20 adds the column `renewed_at` to `vcon`: when the uuid was last
renewed (`POST /vcons/{uuid}/renew`) or restored, in nanoseconds since the
epoch as `stored_at` and `deleted_at` are, so it is in the clear, as the
row's other times are. NULL means never renewed, which is every uuid there
is, so the migration reads and rewrites no row, and its time does not grow
with a tenant. The time is part of the uuid's row: a purge deletes the row
and the time with it. `vcon_app` reads and changes the column as it does
the others of the table.

Version 21 adds the columns `purpose`, `signer_kid`, `signer_alg` and
`signer_check` to `audit` and to `admin_audit`: the purpose a read named,
and the `kid`, the `alg` and the check (`verified` or `unverified`) of the
signer a stored vCon claimed. All four are nullable and in the clear, as
the record's actor and action are; a signer has both its `kid` and its
`alg`, and a check needs a signer. NULL is every record there is, so the
migration reads, hashes and rewrites no row, and its time does not grow
with a log. The trigger of version 18 that refuses every change to a
record covers the new columns as it is, and `vcon_app` reads and inserts
them as it does the others. A record with a value is a leaf of a second
form: see [the leaf of a record](@/docs/audit-log-records.md#the-leaf-of-a-record).

Version 22 adds the column `fingerprint` to `audit` and to `admin_audit`:
the [fingerprint of the party](@/docs/audit-log-records.md#the-fingerprint-of-an-erased-party)
an `erase_party` record erased, the id of a key derived from the tenant
key and an HMAC under it. It is nullable and in the clear, as `purpose`
is: without the tenant key it names no one. NULL is every record there
is, so the migration reads, hashes and rewrites no row. The trigger of
version 18 covers the column as it is, and `vcon_app` reads and inserts
it as it does the others. A record with a fingerprint is a leaf of a
third form.

Version 23 lets a signature of a checkpoint and the public key of a signing
key be as long as those of ML-DSA, which
[`audit.signature_algorithm`](@/docs/audit-logs.md#the-signature-of-a-checkpoint)
chooses. It changes the constraints of the five tables that hold them, reads
each of those tables once, and rewrites no row.

The audit key does not rotate with the tenant key: a rotation seals the
same audit key under the new catalog key and changes no audit record.
The statements of that rotation move a tenant's catalog to the new key
in one transaction: the sealed columns and the lookup values of its
vCons, versions and purge records are made again under the new key, and
the transaction changes either all of them or none. `vcon-server rekey
tenant` runs those statements. Giving a log a new audit key is not written: the
column `key_id` is there so that the records before such a change stay
readable under the key they name.

A tenant's audit records are never deleted: the statements that remove a
tenant delete its rows from every table but `audit`, `audit_key`,
`audit_chain`, `audit_checkpoint` and `audit_signing_key`, and
the database refuses a `DELETE` of a record from every role. A tenant's
removal runs those statements. A kept record shows its time, actor, action,
status and count to a transaction that sets `vcon.tenant` to the removed
tenant's id. Its target is sealed under the log's audit key, the audit
key is sealed under a key made from the tenant's key, and a removal
deletes the tenant's key with the tenant's row in the registry.

To check the second, try to empty a log as the owner:

<!-- docs-test: skip the scenario runs migrate and does not try to empty a log -->
```sh
sudo -u postgres psql -d vcon -c "SET ROLE vcon_owner" -c "TRUNCATE vcon.audit"
```

```text
SET
ERROR:  an audit log is not emptied
```

`migrate` gives up its two locks before it ends, so a server can be
started as soon as the command returns.

## Check it

Run `check` with the server's configuration. It connects as the server
does, takes the locks of a command that runs alone, opens the registry
under the master key, and examines every tenant. A new database has none:

```sh
sudo -u vcon vcon-server check --config /etc/vcon-server/vcon-server.toml | jq -c '{tenants, problems}'
```

```text
{"tenants":0,"problems":0}
```

That first open wrote the id of the master key's catalog key into the
database. From here on the database opens under this master key only.

The next two steps make two of the refusals of
[when it does not start](#when-it-does-not-start) on purpose. A server
that logs in as the role that can change the schema:

<!-- docs-test: exit 1 -->
```sh
sudo -u vcon vcon-server check --config /etc/vcon-server/vcon-migrate.toml
```

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the role "vcon_migrate" owns the catalog's tables or is a member of the role that does; a server logs in as vcon_app
```

And `migrate` run with the server's role, which may not act as the owner:

<!-- docs-test: exit 1 -->
```sh
sudo -u vcon vcon-server migrate --config /etc/vcon-server/vcon-server.toml
```

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the role "vcon_app" cannot act as vcon_owner, which migrate needs; run GRANT vcon_owner TO "vcon_app" as a superuser, for a role the server does not use
```

## Start the server

Make the first tenant and a key for it. `tenant create` runs alone, so it
comes before the server starts, as on a data directory:

```sh
sudo -u vcon vcon-server tenant create acme --config /etc/vcon-server/vcon-server.toml >/dev/null
PG_TENANT=$(sudo -u vcon vcon-server tenant list --config /etc/vcon-server/vcon-server.toml | jq -r 'select(.name == "acme") | .id')
PG_KEY=$(sudo -u vcon vcon-server key create --tenant "$PG_TENANT" --scope write --scope read --label pg-check \
  --config /etc/vcon-server/vcon-server.toml | jq -r .token)
sudo -u vcon vcon-server tenant list --config /etc/vcon-server/vcon-server.toml | jq -c '{name}'
```

```text
{"name":"acme"}
```

Start the server and wait for it to answer. Before its `serving` line it
logs the database server it reached and the role it logged in as:

```sh
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done'
sudo journalctl -u vcon-server --no-pager -o cat | grep -o 'the catalogs are in PostgreSQL catalog=.* over TLS' | tail -n 1
```

```text
the catalogs are in PostgreSQL catalog=PostgreSQL <version> at db1.example.com:5432 as vcon_app over TLS
```

## Verify

The vCons on this page get their `uuid` from `uuid_v8`, the bash function
of [store your first vCon](@/docs/first-vcon.md#write-a-vcon): a version 8
uuid, as draft -05 asks:

```bash
uuid_v8() {
  local h u
  h=$(printf %s "$HOSTNAME" | sha1sum | cut -c1-16)
  u=$(printf '%012x8%03x%016x' "$(date +%s%3N)" $((RANDOM % 4096)) \
    $(((16#$h >> 2) & 0x3fffffffffffffff | 0x8000000000000000)))
  echo "${u:0:8}-${u:8:4}-${u:12:4}-${u:16:4}-${u:20:12}"
}
```

Store a vCon with the new key and read it back:

```sh
PG_UUID=$(uuid_v8)
cat > pg-call.vcon <<EOF
{"vcon":"0.5.0","uuid":"$PG_UUID","created_at":"2026-10-27T12:00:00Z","parties":[{"tel":"+15555550101","name":"Caller Example"}],"dialog":[],"attachments":[],"analysis":[]}
EOF
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/vcons \
  -H "Authorization: Bearer $PG_KEY" -H "Content-Type: application/vcon" --data-binary @pg-call.vcon
curl -sS --cacert /usr/local/share/vcon-server/ca.pem "https://vcon.example.com:8443/vcons/$PG_UUID" \
  -H "Authorization: Bearer $PG_KEY" | jq -c '{parties: (.parties | length)}'
```

```text
201
{"parties":1}
```

The version is a row of the database. A superuser reads the count; the
server's role sees a tenant's rows only inside a transaction that names
the tenant:

```sh
sudo -u postgres psql -At -d vcon -c "SELECT count(*) FROM vcon.version"
```

```text
1
```

A command that runs beside a server reads the same registry while the
server runs:

```sh
sudo -u vcon vcon-server key list --config /etc/vcon-server/vcon-server.toml | jq -r .label
```

```text
pg-check
```

## Several servers on one database

Several servers can serve one database, each on a host of its own, so
that a client may reach any of them. They store and read the same
tenants and vCons. One of them at a time does the purge sweep, and one the
pack run, for all of them.

What each server needs:

- **The same release.** A server of release 0.4.17 or earlier serves a
  database alone and refuses to start beside another; stop every such
  server and run `migrate` with the new binary first (see
  [another process holds the database](#another-process-holds-the-database)).
- **A data directory of its own**, as on the first host, with its own
  `lock` files. Two servers never share a data directory.
- **The same master key file, `[catalog.postgres]` and bucket.** Copy the
  master key file with its mode 0600, the configuration, the secret files
  and the CA as on the first host. The objects' prefix is the database's
  (see [the bucket prefix belongs to something else](#the-bucket-prefix-belongs-to-something-else)).
- **A direct connection to PostgreSQL, or session pooling.** Each server
  holds the servers' lock on a connection of its own for as long as it
  runs.

The hosts' clocks need not agree. Every time one server writes and
another judges is read from the database's clock, so with hosts' clocks
hours or days apart:

- a version is purged when its retention has passed, whichever server
  stored it and whichever server sweeps;
- a session or an access key ends at its limit on every server, and a
  key's last use is the database's minute;
- a pack file that a compaction stopped naming, and an older manifest,
  stay for `storage.parquet.reader_grace` (15 minutes by default) by the
  database's clock;
- the vCons list in the order they were stored, and the versions of a
  vCon in the order they were written;
- who does each job and until when, and which write is still under way,
  are decided by the database's clock alone;
- the warning that key rotation is overdue, and what `vcon-server check`
  reports as due or stalled, are judged at the database's clock.

A host's clock still sets the minute of a counted audit record (such as
a refused request) and the times only shown, such as when a key was
revoked or a user deactivated.

On the second host, with the files copied, start the server as on the
first (see [start the server](#start-the-server)):

<!-- docs-test: skip the scenario has one host -->
```sh
sudo systemctl start vcon-server
```

To verify, read on the second host a vCon stored through the first, as in
[verify](#verify), and see which server holds each job. A superuser reads
the leases; each row names its holder as random digits, then the host and
the process id, and ends two intervals after its holder last renewed it,
by the database's clock:

<!-- docs-test: skip the holder's digits, host and process id change on each start -->
```sh
sudo -u postgres psql -At -d vcon -c "SELECT name, holder, expires_at > now() FROM vcon.lease ORDER BY name"
```

```text
checkpoint|5b0e9c1f6a2d4e8b9c7a3f1e0d2b4c6a@vcon-a.example.com:4242|t
pack|5b0e9c1f6a2d4e8b9c7a3f1e0d2b4c6a@vcon-a.example.com:4242|t
sweep|5b0e9c1f6a2d4e8b9c7a3f1e0d2b4c6a@vcon-a.example.com:4242|t
```

The `pack` row is there with `[storage.parquet]` only. The other servers
log `purge sweep: another server holds it`, `pack run: another server
holds it` and `audit checkpoint: another server holds it` at each interval. Each server's start, and the holder of the
sweep before each sweep, keeps any create, write or pack file another
server has under way for an hour, and removes the leftovers of one that
was cut off.

A tenant can be removed over HTTP while other servers serve it. The
server that removes it looks for vCons and legal holds in the
transaction that closes the tenant to every server. A vCon stored, or a
hold placed, through another server before that is seen, and the removal
answers `409`; a later one is refused. Every server of the database must be of
release 0.7.4 or later.

If it does not work:

- **A server is refused at start** with a message naming a server of
  release 0.4.17 or earlier: an older server still runs; see
  [another process holds the database](#another-process-holds-the-database).
- **No server sweeps after the holder stopped.** A server that stops gives
  its leases up, and another takes them at its next interval. A server
  that was killed, or lost its connection, keeps them until they end: two
  intervals of the job (`purge_interval`, `storage.parquet.pack_interval`,
  `audit.checkpoint_interval`), at least a minute.
- **A session, a key or a [retention period](@/docs/glossary.md#retention-period) ends early or late, by the
  hosts' clocks.** It ends by the database's clock, which a superuser
  reads with `SELECT now()`. A time that release 0.4.17 or earlier wrote
  keeps that server's clock, and is judged by the database's: a host
  clock that was off then moves that one time by as much.
- **A command that runs alone is refused** while any server runs: stop
  every server first (see
  [commands beside a server, and alone](#commands-beside-a-server-and-alone)).

## Commands beside a server, and alone

The commands keep the rule they have on a data directory, and hold it in
two places: the lock files `lock` and `lock.commands` in `data_dir`, and
two advisory locks in the database, held on one connection for as long as
the process runs. The database's locks are what stop a second host.

| Work | Runs | Refused while |
|---|---|---|
| `serve` | beside other servers and the commands beside a server | a command that runs alone, `migrate`, or a server of release 0.4.17 or earlier holds the database |
| `tenant list`, the `tenant set-` commands, `tenant role-cap`, `tenant limits`, `tenant recount`, `key create`, `key list`, `key revoke`, the `user` and `membership` commands, `audit export`, `audit verify`, `export parquet` | beside a server and beside each other | a command that runs alone, or `migrate`, holds the database |
| `tenant create`, `tenant remove`, `rekey tenant`, `rekey master`, `check`, `recheck`, `audit erasures-missing`, `catalog move` | alone | a server or any other command holds the database |
| `migrate` | alone | a server or any command holds the database |

A lock is tried once and never waited for: the refused process says what
may hold the database and exits 1. A server that stops gives its lock up
before it ends, so the next start finds the database free. PostgreSQL
frees the lock of a process that was killed when it closes that process's
connection.

A restart or a failover of the database, or a dropped connection, ends the
session that holds a server's lock. From release 0.7.6 the server asks for the
lock again by itself, on a new connection, and closes those it had. A request
that is under way at that moment fails with 500 or 503:

- it gets the lock when no command runs alone, and serves on. A failover is
  over for its clients as soon as the database answers. **If a key was rotated
  meanwhile, restart the server:** it still has the old one, and answers
  `500` for that tenant, or for all of them after `rekey master`;
- while a command that runs alone has the database, or once `migrate` has
  changed the schema to a version the server does not know, each request is
  answered [`unavailable`](@/problems/unavailable.md) (503) and nothing is
  read or written. It asks again at most once a second;
- the log has one warning for the loss and one for why the lock is refused,
  and says when it is held again. From release 0.7.6
  `vcon_catalog_lock_losses_total` in the
  [metrics](@/docs/http-api.md#metrics) counts the losses;
- a command that loses its lock fails. Run it again.

**After a restart or a failover of the database, stop every server yourself
before a command that runs alone.** After a rotation:

- a server that was running answers `500` until it is started again;
- when `rekey tenant` fails since a vCon is still under the old key, the old
  key is kept. Stop every server and run the command again.

A connection pooler in transaction mode (PgBouncer's `pool_mode =
transaction`) gives each transaction another server connection, and a
session's advisory lock would then be held by none of them: connect the
server to PostgreSQL directly, or through a pooler in session mode. No
pooler was tested.

## Back it up

Three things together are a backup: the catalog database, the bucket, and
the master key file.

- **The database.** Use PostgreSQL's tools: `pg_dump` of the database
  `vcon`, or a base backup with WAL archiving for a restore to a point in
  time. They are the operator's to run and to test.
- **The bucket.** As [keep vCons in an S3 bucket](@/docs/s3-storage.md)
  says. A dump taken at one time and a bucket copied at another may
  disagree by the writes between them: `vcon-server check` on the restored
  pair names each version whose object is missing.
- **The master key file**, kept apart from both, as
  [backup and restore](@/docs/backup-and-restore.md) says.

`vcon-server backup` copies a data directory's files and is refused here,
before anything is left at the path it was given:

```text
vcon-server: the catalogs are in PostgreSQL, which backup does not copy into a directory: back up the catalog database with pg_dump or a base backup with WAL archiving, and keep the bucket and the master key file with it
```

A purged vCon is unreadable from an old dump once its tenant's key and the
master key have been rotated and the old master key destroyed, as with a
copy of a data directory: keep no dump longer than `rotation_warn`.

## Rotate the keys

[Rotate the keys](@/docs/rotate-keys.md) applies as it stands: stop the
server, `rekey tenant` for each tenant, `rekey master --new-master`, point
`master_key` at the new file and check, start the server, and destroy the
old key only once each step before has succeeded, with that page's guarded
last step.

Look on every host for a server that still runs before you begin, and stop it
([commands beside a server and alone](#commands-beside-a-server-and-alone)).

`rekey master` makes every row of the registry again under the new key in
one transaction, with the database's locks held: it either moved the whole
registry or changed nothing. Run again after it succeeded, with the same
two key files, it changes nothing and exits 0. Until `master_key` names
the new file, the server and every command stop with:

```text
vcon-server: the master key is not the one the registry in the catalog database was made under
```

## Serve from the data directory again

The data directory's own catalogs were not touched by the steps above.
Remove the `[catalog]` and `[catalog.postgres]` tables and the `prefix`
line to serve them again. Both tables must go: `backend = "local"` beside
a `[catalog.postgres]` table is refused, with
`catalog.postgres is set but catalog.backend is not "postgres"`, so that a
table left behind is never silently unused. The steps above put the two
tables at the end of the file, so this removes them. The tenants and the
vCons of the database stay in the database and under the prefix `pg/`:
the data directory's server does not see them. Then start the server, and
ask for its health:

```sh
sudo systemctl stop vcon-server
sudo sed -i -e '/^prefix = "pg\/"$/d' -e '/^\[catalog\]$/,$d' /etc/vcon-server/vcon-server.toml
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done'
curl -sS --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health -H "Authorization: Bearer $MONITOR"
```

```text
{"status":"ok"}
```

## Move the data directory's catalogs into PostgreSQL

`vcon-server catalog move --to postgres` (since 0.6.1) moves a deployment
that keeps its catalogs in the data directory into a database: the registry (the
tenants, their keys and settings, the access keys, the users and their
memberships, the admin log) and every tenant's catalog (its vCons and
versions, holds, retention, erasures, purges and its audit log). The
objects are not copied: they are in the bucket already, and stay where
they are. The bucket prefix moves with the catalogs, so the deployment
keeps its prefix and needs no `prefix` line of its own.

What it needs:

- The objects in the bucket (`storage.objects = "s3"`). A deployment
  that keeps them in the data directory moves them first with
  `vcon-server storage move-objects`.
- No pack files: a tenant with packed versions (`[storage.parquet]`) is
  refused, and this release does not move them.
- An empty database that `migrate` made, and every server stopped.
- The configuration the servers will run under after the move:
  `catalog.backend = "postgres"` and its `[catalog.postgres]` table, with
  the data directory, the master key file and the bucket of the
  deployment to move.

What it does, in order:

1. It refuses, and writes nothing, unless all of the above hold.
   `--dry-run` stops here and says what would move.
2. It copies: the registry in one transaction, then each tenant's catalog.
   The data directory is only read.
3. It compares: every row read back out of the database against the data
   directory's, and every kept version read through both catalogs, byte
   for byte. A difference stops the move, and the data directory stays in
   charge.
4. It moves the claim of the bucket prefix: it records the move in the
   data directory's admin log, renames the data directory's
   `storage.claim` to `storage.claim.moved`, so that no server serves the
   data directory's catalogs again, and gives the database the claim. It
   records the move in the database's admin log (action `catalog_move`).

A move that stops before step 4 leaves the data directory in charge: a
server with the data directory's configuration serves it as before, and
a server on the database is refused the bucket prefix. The database then
holds part of a copy, which a second run refuses: make the database
again, run `migrate`, and run the move again. A move that stops during
step 4 is finished by the next run, which finds `storage.claim.moved`.

What changes for the API and the logs: nothing a client sees, with one
exception. Every audit record keeps its place in its log's hash tree, its
leaf and every field, and the signed checkpoints are kept, so a log
checked before the move checks the same after it. A record's `seq` is
numbered again, since the database numbers the records of every tenant
in one sequence: a reader that pages a log by `since` starts again from
0. The sessions of users who signed in end with the move.

This page's data directory holds tenant acme, served again by the step
above. Store a vCon in it, and make a key that reads, to read it after
the move:

```sh
MOVE_UUID=$(uuid_v8)
sed "s/$PG_UUID/$MOVE_UUID/" pg-call.vcon > move-call.vcon
curl -sS -o /dev/null -w '%{http_code}\n' --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/vcons \
  -H "Authorization: Bearer $RECORDER" -H "Content-Type: application/vcon" --data-binary @move-call.vcon
MOVE_READER=$(sudo -u vcon vcon-server key create --tenant "$TENANT" --scope read --label move-check \
  --config /etc/vcon-server/vcon-server.toml | jq -r .token)
```

```text
201
```

Make an empty database for it, as a superuser, and let the two roles in
to it over TLS:

```sh
sudo -u postgres psql -q -v ON_ERROR_STOP=1 -c "CREATE DATABASE vcon_moved OWNER vcon_owner"
sudo sed -i '1i hostssl vcon_moved vcon_app 0.0.0.0/0 scram-sha-256\nhostssl vcon_moved vcon_app ::/0 scram-sha-256\nhostssl vcon_moved vcon_migrate 0.0.0.0/0 scram-sha-256\nhostssl vcon_moved vcon_migrate ::/0 scram-sha-256' "$PGETC/pg_hba.conf"
sudo -u postgres psql -Atc 'SELECT pg_reload_conf()'
```

```text
t
```

Stop the server, give the configuration the database, with no `prefix`
line, and make the schema:

```sh
sudo systemctl stop vcon-server
printf '%s\n' '' '[catalog]' 'backend = "postgres"' '' '[catalog.postgres]' 'hosts = ["db1.example.com"]' \
  'dbname = "vcon_moved"' 'user = "vcon_app"' 'ca_file = "/etc/vcon-server/pg-ca.pem"' \
  'password_file = "/etc/vcon-server/pg.password"' \
  | sudo tee -a /etc/vcon-server/vcon-server.toml >/dev/null
sudo sed -e 's/^user = "vcon_app"/user = "vcon_migrate"/' -e 's|/pg\.password"|/pg-migrate.password"|' /etc/vcon-server/vcon-server.toml \
  | sudo install -m 0400 -o vcon -g vcon /dev/stdin /etc/vcon-server/vcon-migrate.toml
sudo -u vcon vcon-server migrate --config /etc/vcon-server/vcon-migrate.toml | jq -c '{migrated}'
```

```text
{"migrated":true}
```

Ask what would move, then move it (`catalog move` came in 0.6.1):

```sh
sudo -u vcon vcon-server catalog move --to postgres --dry-run --config /etc/vcon-server/vcon-server.toml | jq -c '{dry_run, tenants}'
sudo -u vcon vcon-server catalog move --to postgres --config /etc/vcon-server/vcon-server.toml | jq -c '{moved, tenants}'
sudo ls /var/lib/vcon-server/storage.claim.moved
```

```text
{"dry_run":true,"tenants":1}
{"moved":true,"tenants":1}
/var/lib/vcon-server/storage.claim.moved
```

The line of the move also has `versions`, the versions it compared, and
`audit_records`, the records it copied. Start the server, and read the
vCon with the key made before the move:

```sh
sudo systemctl start vcon-server
timeout 30 sh -c 'until curl -s -o /dev/null --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health; do sleep 1; done'
curl -sS --cacert /usr/local/share/vcon-server/ca.pem "https://vcon.example.com:8443/vcons/$MOVE_UUID" \
  -H "Authorization: Bearer $MOVE_READER" | jq -c '{parties: (.parties | length)}'
```

```text
{"parties":1}
```

The data directory's catalogs are still in it, and no server serves them:
one started with the data directory's configuration is refused the bucket
prefix, since the data directory no longer holds its claim. Delete them
once a backup of the database holds what they held.

## Move them back

`vcon-server catalog move --to local` (since 0.6.2) is the same move the
other way: it
runs under the configuration with `catalog.backend = "postgres"`, every
server stopped, and copies the registry and every tenant's catalog from
the database into the configuration's data directory, compares them as
the move into PostgreSQL does, and gives the data directory the bucket
prefix. The data directory must hold no catalogs and no claim file
(`server.sqlite`, `tenants/`, `storage.claim`, `storage.claim.moved`), and
since 0.6.5 no `registry.key`, the root key of a registry that was under
OpenBao or Vault:
remove the ones an earlier move left once a backup holds them. The claim
moves in three steps: the data directory keeps a new claim in
`storage.claim.moving`, the bucket's claim object is written over with
it, and the file is renamed to `storage.claim`. A move that stops before
the bucket's claim is written over leaves the database in charge; its
servers may have written since, so the next run refuses the copy, and
says what to remove before moving again. A move that stops after it is
finished by the next run. Then remove the `[catalog]` and
`[catalog.postgres]` tables and start the servers; the database's
catalogs are no longer served.

<!-- docs-test: skip the scenario ends served from the database, and tests/catalog_move.rs moves it back -->
```sh
sudo -u vcon vcon-server catalog move --to local --config /etc/vcon-server/vcon-server.toml | jq -c '{moved, tenants}'
```

```text
{"moved":true,"tenants":1}
```

## Clean up

The working directory holds the server certificate's key and the vCons
of [verify](#verify) and of the move. PostgreSQL has its own copy of the
key; remove these:

```sh
rm -f pg-server.key pg-server.pem pg-call.vcon move-call.vcon
ls pg-server.key 2>/dev/null || echo "pg-server.key is gone"
```

```text
pg-server.key is gone
```

## When it does not start

The server stops with an error that names the setting or the server, and
exits 1. Each message below was printed by the server; host names, ports,
role names and paths are this page's. When several hosts are given, the message names
each with its reason, separated by `;`.

### The build has no PostgreSQL support

```text
vcon-server: the storage cannot be used: catalog.backend is "postgres", but this build has no PostgreSQL support (cargo feature postgres)
```

The binary was built with the default features, or is a release binary of
0.4.5 or an earlier release. Install a release binary that has the
feature, or build with `--features postgres`, as
[install with cargo](@/docs/install.md#install-with-cargo) shows.

### The catalog table does not hold together

The configuration is checked before anything is reached:

```text
vcon-server: configuration: catalog.backend = "postgres" needs storage.objects = "s3": a catalog in PostgreSQL names objects that every server must be able to read
vcon-server: configuration: catalog.postgres.hosts: "/var/run/postgresql" is a Unix socket, which carries no TLS; the catalog is reached over TCP with TLS only
vcon-server: configuration: set catalog.postgres.password_file, catalog.postgres.client_cert_file, or both: a server that asks for neither is not accepted
```

The first needs the bucket of [before you start](#before-you-start). For a
Unix socket, give the server's host name or address. The third needs a
way to log in. A key the server does not know, such as `sslmode`, is a
TOML error that names it.

### A secret file cannot be used

```text
vcon-server: the storage cannot be used: catalog.postgres.password_file /etc/vcon-server/pg.password: No such file or directory (os error 2)
vcon-server: the storage cannot be used: catalog.postgres.password_file /etc/vcon-server/pg.password: other users may read or change the file (mode 0644); run `chmod 600 /etc/vcon-server/pg.password`, or `chmod 640 /etc/vcon-server/pg.password` for a group that only reads it
```

Install the file again, as [above](#the-secret-files). The same messages
name `catalog.postgres.client_key_file` for the key.

### The server's certificate is not trusted

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: error performing TLS handshake: invalid peer certificate: UnknownIssuer: the server's certificate is not signed by an authority in catalog.postgres.ca_file (or the system's, without it)
```

`ca_file` must hold the authority that signed the server's certificate.
For a certificate that does not hold the host name it was reached by, the
reason ends `the server's certificate does not hold the host name it was
reached by` (from the tests; give the name the certificate holds, or a new
certificate).

### The server does not offer TLS

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: error performing TLS handshake: server does not support TLS: turn ssl on in the server's postgresql.conf
```

### The server asks for md5, a plain password or nothing

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: authentication error: server did not use channel binding: with a password, the only login accepted is SCRAM-SHA-256 with channel binding; give the role a scram-sha-256 line under hostssl in pg_hba.conf (md5, password and trust are refused)
```

The same message is printed for an `md5`, `password` or `trust` line in
`pg_hba.conf`, and for a server certificate with no channel-binding hash.
The password was not sent. Give the role a `scram-sha-256` line, and, if
the role's password was set while `password_encryption` was `md5`, set it
again.

### The password is wrong

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the server refused: password authentication failed for user "vcon_app" (SQLSTATE 28P01)
```

### The server refused the client certificate

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: error communicating with the server: received fatal alert: UnknownCA: the server refused the client certificate (catalog.postgres.client_cert_file): the server's ssl_ca_file must hold the authority that signed it
```

### The server asks for a password, and none is configured

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: invalid configuration: password missing: the server asked for a password, and catalog.postgres has no password_file
```

The role's `pg_hba.conf` line asks for SCRAM; set `password_file`, or give
the role a `cert` line.

### The role is a superuser or has BYPASSRLS

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the role "vcon_app" is a superuser, which passes row-level security; log in as a role that is not
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the role "vcon_app" has BYPASSRLS, which passes row-level security; log in as a role without it
```

The catalog will keep each tenant's rows apart with row-level security,
which such a role passes. `ALTER ROLE vcon_app NOSUPERUSER NOBYPASSRLS;`

### The server is a standby or read-only

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db2.example.com:5432: the server is a standby (pg_is_in_recovery() is true); name the primary
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the server takes only read-only transactions (transaction_read_only is on); name a primary that takes writes
```

A standby is in recovery and takes no writes. The second is a server, or a
role or database, with `default_transaction_read_only = on`. List the
primary in `hosts`; a standby before it is passed over.

### The schema is missing or the wrong version

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the database has no vCon schema: run vcon-server migrate
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the database schema is version 6, older than this binary's 23: run vcon-server migrate
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the database schema is newer than this binary (version 24, this binary 23): upgrade this server
```

Run `vcon-server migrate` with `vcon_migrate`'s configuration, or upgrade
the server.

### A statement on an audit log is refused

```text
ERROR:  an audit record is not deleted
ERROR:  an audit log is not emptied
ERROR:  an audit record is not changed, but for a larger count of a counted record
```

From schema version 8 the tables `audit` and `admin_audit` take new
records and nothing else, from every role, but for the `count` of a
record the server counts requests in. The count only grows: from schema
version 9 an `UPDATE` may make it larger, by any number, and change no
other column. A statement run by hand that deletes or rewrites a record,
or sets a count to the same number or a smaller one, is refused with one
of these; the server sends no such statement. Reading the log with `SELECT` is not refused.

### The role owns the catalog or may not use it

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the role "vcon_migrate" owns the catalog's tables or is a member of the role that does; a server logs in as vcon_app
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the role "vcon_x" may not use the vCon schema; make it a member of vcon_app, or log in as vcon_app
```

A server must not hold the role that can change the schema. Set `user` to
`vcon_app`, or to a role that is a member of `vcon_app` and not of
`vcon_owner`.

### migrate cannot act as the owner

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: the role "vcon_app" cannot act as vcon_owner, which migrate needs; run GRANT vcon_owner TO "vcon_app" as a superuser, for a role the server does not use
vcon-server: the storage cannot be used: catalog.postgres: another server or command holds the database's locks; stop every server and command and run migrate again
```

Run `migrate` with the login role that is a member of `vcon_owner` (the
first), with every server and command stopped (the second). A message
that a schema exists that vcon-server did not make means a `vcon` schema
is already there without its version table: remove it or use another
database. A migration that fails leaves the database at the version
before it; its message names the statement's error.

### The server cannot be reached

```text
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: error connecting to server: Connection refused (os error 111)
vcon-server: the storage cannot be used: catalog.postgres: no server could be used: db1.example.com:5432: error connecting to server: connection timed out
```

Nothing listens on the port, or no answer came within `connect_timeout`.
Check `hosts`, `port`, the server's `listen_addresses` and the firewall. A
server that takes the connection and then never answers is given up after
`connect_timeout` too, with `no answer within
catalog.postgres.connect_timeout`.

### Another process holds the database

```text
vcon-server: the storage cannot be used: catalog.postgres: a command that runs alone, a migration, or a server of release 0.4.17 or earlier holds this database's lock for itself; start this server when that command has ended, or stop the earlier release's server: every server of one database runs the same release
vcon-server: the storage cannot be used: catalog.postgres: a server or another command holds this database's locks; this command runs alone: stop every server, wait for the other commands to end, and run it again
vcon-server: the storage cannot be used: catalog.postgres: a command that runs alone, or a migration, holds this database's lock; run this command again when it has ended
vcon-server: the storage cannot be used: catalog.postgres: another server or command holds the database's locks; stop every server and command and run migrate again
```

The first is a server's, the second that of a command that runs alone,
the third that of a command beside a server, the fourth `migrate`'s. See
[commands beside a server, and alone](#commands-beside-a-server-and-alone).
To see which connection holds a lock, as a superuser on the database host:
`SELECT a.pid, a.client_addr, a.backend_start FROM pg_locks l JOIN
pg_stat_activity a USING (pid) WHERE l.locktype = 'advisory'`.

A server of release 0.4.15 to 0.4.17 serves its database alone: it holds
the servers' lock for itself, and a server of a later release, which
shares that lock with the other servers, is refused with the first
message. In practice the version is checked first: that database is at
schema version 14, so a server of this release is refused with
`the database schema is version 14, older than this binary's 23: run vcon-server migrate`,
and `migrate` is refused with the fourth message while the earlier
server runs. Stop every server of the earlier release,
run `migrate`, and start the servers of this release. An earlier
release's server started against a database this release serves is
refused by its own lock message, and by the schema version.

A second server on the same host and data directory is stopped by the
data directory's lock first, with `the data directory is in use by
another vcon-server or a command that runs alone`.

### The master key is not the database's

```text
vcon-server: the master key is not the one the registry in the catalog database was made under
```

The database names the key its registry was first opened under, or last
rotated to. Point `master_key` at that key's file. After `rekey master`
that is the new file.

### The bucket prefix belongs to something else

```text
vcon-server: the storage cannot be used: bucket "vcon", prefix "" belongs to another database (its claim is <claim>); start-up recovery here would remove that server's vCons. Give this server a prefix of its own, or point it at the database that claimed this one
```

The prefix holds the claim of other catalogs: a data directory's, or
another database's. The message names the kind of catalog that asked, here
a database. A database keeps its claim in its table `vcon.storage_claim`,
so every host that serves the database shares one claim. Give the database
a `storage.s3.prefix` of its own, as
[the configuration](#the-configuration) does.

### The pool is too small

```text
vcon-server: the storage cannot be used: catalog.postgres.pool is 1: a server needs at least 2 connections, one for the lock every server holds and one for a transaction
```

Set `catalog.postgres.pool` to 2 or more, or remove it for the default.

### backup or storage move-objects is refused

```text
vcon-server: the catalogs are in PostgreSQL, which backup does not copy into a directory: back up the catalog database with pg_dump or a base backup with WAL archiving, and keep the bucket and the master key file with it
vcon-server: the storage cannot be used: storage move-objects moves the objects of a data directory's catalogs to the bucket; with catalog.backend = "postgres" every object is in the bucket from its first write and there is nothing to move: to move a data directory's objects, run it with the [catalog] and [catalog.postgres] tables removed
```

See [back it up](#back-it-up). A PostgreSQL catalog never has objects in a
data directory.
