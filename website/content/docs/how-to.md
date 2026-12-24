+++
title = "How-to guides"
description = "Step-by-step guides for installing and running vcon-server. Each shows every command and its output, and CI runs each against a live server."
weight = 18

[extra]
group = "how-to"
+++

Each guide gives every command to paste, in order, and what the command
prints. CI runs the commands of each guide against a live server on each
push to `main`, each night and on each release pull request. Each pull
request runs those of the guides that need no bucket, PostgreSQL
database, container, certificate authority or sipnab, on Debian and
Fedora in the foreground and on Debian under systemd. CI fails when a
command prints something other than the guide shows. `scripts/docs_test.py` runs them. See
[development](@/docs/development.md#the-how-to-pages-are-tested).

## Install and start

- [Install](@/docs/install.md): download a release and check it, install
  with cargo, or build from source, with what each Linux distribution needs
  first.
- [Getting started](@/docs/getting-started.md): the service account, the
  master key, a certificate, the configuration and the first keys. Then the
  server is started under systemd or in the foreground.
- [Get a Let's Encrypt certificate](@/docs/lets-encrypt.md): a free,
  publicly trusted certificate in place of the self-signed one, by HTTP-01
  or DNS-01 with certbot, and its renewal with a hook that installs it and
  restarts the server. Clients then need no CA file. CI runs it with
  Pebble, Let's Encrypt's test server, in Let's Encrypt's place.
- [Post-quantum TLS](@/docs/post-quantum-tls.md): the hybrid key exchange
  X25519MLKEM768 that by default every connection the server makes offers first, and
  its listeners agree on with a client that offers it, the classical
  fallback, each connection's status and CNSA 2.0, then a check of the
  group a connection agreed with `openssl s_client` and the server's log.
- [Use the CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md): every connection
  held to TLS 1.3, TLS_AES_256_GCM_SHA384, ML-KEM-1024 and ML-DSA-87 with
  `tls.profile = "cnsa2"`; when not to use it, ML-DSA-87 certificates from
  OpenSSL or wolfCLU, the checks with curl, OpenSSL and wolfSSL, and the
  way back to `hybrid`.

- [Keep vCons in an S3 bucket](@/docs/s3-storage.md): RustFS, MinIO or AWS
  S3 for the sealed objects, the bucket and its key on the storage side, a
  check that the objects go there and that a purge removes them, what each
  refusal at start means, and the clean-up. CI runs it with RustFS and with
  MinIO.
- [Keep vCons as Parquet files in a bucket](@/docs/parquet-storage.md): the
  objects in the bucket packed into Parquet files, a check that each vCon
  still reads back, a read with DuckDB, what a purge removes from the bucket
  and from the storage's disks, and what each refusal means. CI runs it with
  RustFS.
- [Keep the catalogs in PostgreSQL](@/docs/postgres-catalog.md), a
  preview: the database's side, the roles, the schema and
  `vcon-server migrate`, TLS and client certificates, the configuration and
  the secret files, the first start, the commands, backups, key rotation,
  and what each refusal means. Its
  [limits](@/docs/postgres-catalog.md#the-limits-of-the-preview) come
  first. CI runs it on Debian 13 with PostgreSQL 18 from the PostgreSQL
  project's apt repository and a server built with the `postgres` feature.

## Use it

- [Store your first vCon](@/docs/first-vcon.md): store, store again, see a
  conflict refused, read, list and delete a vCon, with a key for each scope.
- [Use keys and scopes](@/docs/keys-and-scopes.md): a key for each scope,
  what each may do and what it is refused, and a key with two scopes.
- [Add a second tenant](@/docs/second-tenant.md): a tenant made over the
  admin API, its key, its data kept apart, its retention period, and its
  removal.
- [Use a server from another machine](@/docs/vcon-client.md): the program
  `vcon-client` stores a folder of vCons, goes on after an error, reads,
  lists, checks without a network, and compares files with the server.
- [Store sipnab's calls](@/docs/sipnab.md): sipnab's capture and its
  forwarder as systemd services, with a key that may only write, a test
  call made with SIPp, the stored vCon read back, and the key replaced
  without a gap.
- [Browse vCons in a terminal](@/docs/tui.md): `vcon-server tui` on the
  server's machine or another one, each task with its screen, and every
  key, setting and message.

## Run it

- [Revoke and rotate keys](@/docs/rotate-keys.md): revoke an API key,
  replace one without a gap, and rotate the tenant key and the master key.
- [Back up and restore](@/docs/backup-and-restore.md): the master key and
  the data directory, a restore, and what it brings back.
- [Seal backups to a custodian](@/docs/sealed-backups.md): keys the server
  never has, a sealed backup, a check without a private key, and the
  rehearsal of a restore by two people.
- [Read the audit logs](@/docs/read-audit-logs.md): a tenant's log and the
  admin log, with a command on the host and over HTTPS a page at a time,
  and who revealed which part of a vCon.
- [Erase one party's data from a stored vCon](@/docs/erase-party.md):
  `POST /vcons/{uuid}/erase-party` with `If-Match` and a `delete` key, a
  shared dialog refused and then erased, the vCon and its versions after,
  the audit records, and the key rotation that completes the purge.
- [Search vCon text](@/docs/search-text.md): turn search on, find the
  vCons of a time window whose parties, subject, dialog or analysis hold a
  text, over HTTPS and MCP, follow the cursor, and read the audit records.
- [Export to Parquet](@/docs/export-parquet.md): a tenant's vCons as
  Parquet files in a directory or a bucket, beside a running server, the
  clear columns each metadata level adds, a read with DuckDB, and what each
  refusal means.
- [Run it in a container](@/docs/container.md): an image built from a checked
  release, volumes, the memory-lock limit, Docker and Docker Compose.
- [Upgrade](@/docs/upgrading.md): a new binary over a running server, the
  data checked with it, and the way back.
- [Uninstall vcon-server](@/docs/uninstall.md): the server stopped, the
  program, its unit and its service account removed, and what to do on
  purpose with the data, the master key and the backups that stay.
- [Limit each tenant's requests and storage](@/docs/tenant-limits.md): a
  rate for each key and each tenant, a storage quota for each tenant, the
  refusals a client sees, and each tenant's usage in `check`.
- [Give operator keys their own listener](@/docs/operator-listener.md): a
  second address that serves operator keys only, so the address tenants
  use refuses them, with what to change in proxies and clients.
- [Read several servers as a fleet](@/docs/fleet.md): since 0.6.2, each
  server's inventory turned on and read with a key of its own scope, and
  `vcon-server fleet inventory` over every server at once.
- [Administer a tenant with a key](@/docs/tenant-administration.md): a key
  with the scope `tenant_admin` reads and changes its tenant's settings,
  issues and revokes the tenant's keys, and lists its memberships.
- [Bound the open tenants](@/docs/bound-open-tenants.md): close a
  tenant's Store unused for a while, or past a number of open tenants, so
  its keys leave memory; size the memory-lock limit, and see what a cap
  below the active tenants costs.
- [Keep the root key in OpenBao or Vault](@/docs/openbao-transit.md):
  since 0.6.2, move the root of the key hierarchy to a key in the transit
  engine of OpenBao or HashiCorp Vault, and back to a master key file.

## Connect an AI agent

- [Connect an AI agent over MCP](@/docs/connect-mcp.md): a key for the
  agent, the handshake and the tool list over HTTPS and through
  `vcon-server mcp`, and the refusals. The tool list holds the tools the
  key's scopes allow.
- [MCP](@/docs/mcp.md), the reference: the endpoint, the stdio command, the
  gate each tool call passes, and every tool with its parameters and an
  example.

## Preview: features no request uses yet

These guides set up what sign-in will use. No sign-in method exists yet, so
no request is allowed by a user, a membership or a session today. CI runs
them as it runs the others.

- [Add users and memberships](@/docs/users-and-memberships.md): users made
  on the host, roles in a tenant or the operator role, and each change in
  the audit logs. No request is allowed by one yet.
- [Roles, scopes and a tenant's role cap](@/docs/roles-and-scopes.md): the
  scope each role gives, a membership's scopes, and the roles a tenant's
  memberships may be given. No request is allowed by one yet.
- [Set a listener's public origin for sessions](@/docs/session-origin.md):
  the configuration key a listener needs before it serves a session, what
  a request by session must carry, and each refusal. No sign-in method
  starts a session yet.
