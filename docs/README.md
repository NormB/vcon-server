# vcon-server documentation

The documentation is published at https://vcon-server.com/docs/. Its
source is the Markdown in [`website/content/docs/`](../website/content/docs/),
which the site is built from; this file lists every page of it. The links
below open each page's source in the repository.

- [Documentation](../website/content/docs/_index.md): Running vcon-server, sending vCons to it, and working on its code.

## Installing

- [Install](../website/content/docs/install.md): Put the vcon-server binary on a Linux host: download a release and check it, install it with cargo, build it from source, or run it in a container. Each path lists what to install first on Debian, Ubuntu and Fedora, what each step prints, and what to do when a step fails.
- [Getting started](../website/content/docs/getting-started.md): From an installed binary to a running server: the service account, memory locking, the master key, a certificate, the configuration, the first tenant and its keys, and the server started under systemd or in the foreground.
- [Get a Let's Encrypt certificate](../website/content/docs/lets-encrypt.md): Replace the self-signed certificate with a free, publicly trusted one from Let's Encrypt, by HTTP-01 or DNS-01 with certbot, and renew it automatically with a hook that installs it for the server and restarts it.
- [Post-quantum TLS](../website/content/docs/post-quantum-tls.md): Which key exchange each TLS connection of the server uses: by default the hybrid X25519MLKEM768 first, a classical group for a peer without it. What that protects and what stays classical, how to check the group a connection agreed, and what to do when it is classical.
- [CNSA 2.0 TLS profile](../website/content/docs/cnsa2-tls.md): Hold every TLS connection to TLS 1.3, TLS_AES_256_GCM_SHA384, ML-KEM-1024 and ML-DSA-87 with tls.profile = "cnsa2": when to use it and when not, ML-DSA-87 certificates from OpenSSL 3.5 or wolfCLU, the configuration and restart, the checks with curl, OpenSSL and wolfSSL, the way back, and what each refusal means.
- [Run it in a container](../website/content/docs/container.md): Build a container image from a checked release, keep the configuration and the data in volumes, allow the server to lock its memory, make the first keys, run it, back it up, and stop it, with Docker or Docker Compose.
- [Upgrade](../website/content/docs/upgrading.md): Move a running server to a newer release: check the new binary, stop the server, copy the data directory, install the binary, check the data with it, start it, and go back to the old version if you need to.
- [Uninstall vcon-server](../website/content/docs/uninstall.md): Take vcon-server off a host: stop the server, remove the program, its systemd unit and its service account, and decide on purpose what becomes of the data, the master key, the configuration and the backups, which stay until you remove them.
- [How-to guides](../website/content/docs/how-to.md): Step-by-step guides for installing and running vcon-server. Each shows every command and its output, and CI runs each against a live server.

## Using

- [Store your first vCon](../website/content/docs/first-vcon.md): A first vCon end to end: store it, store it again, see a conflict refused, read it back byte for byte, list it, and delete it, each with a key that holds only the scope it needs, and every answer shown.
- [Storing vCons](../website/content/docs/storing-vcons.md): What vcon-server accepts, what it checks, how versions, deletes and replaces work, and what it never does to a vCon.
- [Producers](../website/content/docs/producers.md): Sending vCons to vcon-server from a recorder, a conserver or any other producer: keys, retries, and what each answer means.
- [Use a server from another machine](../website/content/docs/vcon-client.md): Store, read, list, check and compare vCons on a vcon-server from another machine with the program vcon-client: its settings, each command, how a stopped run goes on, what verify proves, and the exit codes.
- [Client examples](../website/content/docs/clients.md): Programs in curl, Python, TypeScript, Go and Rust that work through the HTTP API and MCP: store, gzip, list with a cursor, replace, legal hold, audit, admin and MCP calls, and delete.
- [HTTP API](../website/content/docs/http-api.md): Every route: the scope it needs, what it takes, and what it answers.
- [Console](../website/content/docs/console.md): Open the web console the server serves, sign in with an API key, and what the console does and does not keep.
- [Terminal UI](../website/content/docs/tui.md): Look at a tenant's vCons in a terminal with vcon-server tui: set it up on one machine or two, use it task by task, and look up every key, setting and message.
- [MCP](../website/content/docs/mcp.md): Connecting an AI agent to vcon-server over MCP, and every tool with its parameters and an example.
- [Connect an AI agent over MCP](../website/content/docs/connect-mcp.md): Give an AI agent its own key, then check the MCP endpoint by hand: the handshake and the tool list over HTTPS, the refusals, and the same through vcon-server mcp.
- [Add a second tenant](../website/content/docs/second-tenant.md): Make a second tenant over the admin API while the server runs, give it a key, see that its data and acme's stay apart, change its retention period, and remove it.
- [Operator listener](../website/content/docs/operator-listener.md): Give operator keys a listener of their own, on an address only operators reach, so the address tenants use serves tenant keys only: the configuration, the restart, the checks, and what to change in proxies and clients.
- [Read several servers as a fleet](../website/content/docs/fleet.md): Since 0.6.2: turn on each server's inventory, give it a key of the inventory scope, and read every server at once with vcon-server fleet inventory: which servers share an archive, and the keys, certificates, catalogs, purges and releases that need attention.
- [Add users and memberships](../website/content/docs/users-and-memberships.md): Make a user on the server's host, give it roles in a tenant or the operator role, list the users, take roles away, deactivate a user, and find each change in the audit logs.
- [Roles, scopes and a tenant's role cap](../website/content/docs/roles-and-scopes.md): See which scope each role of a membership gives, read a membership's scopes, set the roles a tenant's memberships may be given, and find each change in the audit logs.
- [Administer a tenant with a key](../website/content/docs/tenant-administration.md): Give a tenant's administrator a key, then read and change the tenant's settings, issue and revoke the tenant's keys within its role cap, list its memberships, and find each call in the tenant's audit log.
- [Set a listener's public origin for sessions](../website/content/docs/session-origin.md): Tell the server the origin browsers reach each listener at, so it can serve sessions: the configuration key, the restart, the checks a request by session passes, the refusals, and what to change in proxies and DNS.
- [Bound the open tenants](../website/content/docs/bound-open-tenants.md): Close a tenant's Store when no request has used it for a while, or past a number of open tenants, so its keys leave memory: the two configuration keys, the restart, the check of locked memory, the memory-lock limit to set, and what a bound costs.
- [Tenant limits](../website/content/docs/tenant-limits.md): Limit how many requests a second each key and each tenant may send, and how much storage each tenant may keep: the configuration, the restart, the refusals a client sees, one tenant's own limits, the usage, and how to take the limits away.
- [The vcon library](../website/content/docs/library.md): Read, check and write vCons in your own Rust code with the vcon crate.
- [libvcon for C](../website/content/docs/libvcon.md): Check and build vCons from a C program, such as a SIP proxy, with libvcon: build and install it, a complete example, who owns which memory, what a program that forks must share, the results, and what a call costs.
- [Command line](../website/content/docs/command-line.md): Every vcon-server command: what it does, what it prints, its exit codes, and which may run beside a serving server.
- [Configuration](../website/content/docs/configuration.md): Every key of the configuration file, its default, and why the default is what it is.
- [Conformance vectors](../website/content/docs/conformance.md): The vCons that test a reader of the vCon core draft: valid ones it must take, invalid ones it must refuse, each citing the draft's section, and how vcon-server answers each.
- [Glossary](../website/content/docs/glossary.md): The words these pages use with a meaning of their own: tenant, the two kinds of key, scope, role, operator, version, warning, hold and more, each with the page that says the rest.
- [Troubleshooting](../website/content/docs/troubleshooting.md): Where to look when something fails: the server that does not start, the request that is refused, the problem type in the answer, the log, and each page's own list of what goes wrong and what to do.

## Operating

- [Operations](../website/content/docs/operations.md): Running vcon-server day to day: the data directory, what may run beside the server, the purge sweep, logs, health checks and backups.
- [Durability](../website/content/docs/durability.md): When an answered request is on disk: how the SQLite catalog syncs its commits, what a killed process and a power cut keep, what happens when a sync fails, and how to run the crash test.
- [Governed memory](../website/content/docs/governed-memory.md): Which guardrails of the vCon Foundation paper "When Voice Becomes Memory" the server meets today, which it does not meet yet, and where the roadmap covers the rest.
- [Voice signal and speaker](../website/content/docs/voice-signal.md): How to record, in a vCon, the codec and sampling rate of an audio recording and who spoke, apart from the line the call came in on, and the tenant setting that refuses a recording that does not say.
- [Per-party erasure](../website/content/docs/per-party-erasure.md): How the server erases one party's data from a stored vCon: the design, the six questions it settles, what stays after an erasure, and what was built from it.
- [Recording and data-protection law](../website/content/docs/recording-law.md): What the law asks of whoever records conversations and keeps them: the questions an operator must answer, the recording and data-protection rules of each jurisdiction with their sources, the sector rules, and which features of vcon-server relate to each duty. Not legal advice.
- [Back up and restore](../website/content/docs/backup-and-restore.md): Back up the master key and the data directory while the server runs, restore the data directory, check it, find what the restore undid, and see what a restore brings back, revoked keys and erasures included.
- [Seal backups to a custodian](../website/content/docs/sealed-backups.md): Make backups that the server cannot open: a custodian's key on another machine, sealed backups, checking one without a private key, a restore, and the rehearsal that shows the key works.
- [Keep the root key in OpenBao or Vault](../website/content/docs/openbao-transit.md): Move the root of the key hierarchy from the master key file to a key in the transit engine of OpenBao or HashiCorp Vault: the key, policy and token on the service's side, the configuration, the move with rekey master --to-backend, the check, the way back to a master key file, and what each refusal means.
- [Keep vCons in an S3 bucket](../website/content/docs/s3-storage.md): Keep each version's sealed object in an S3-compatible bucket (RustFS, MinIO or AWS S3) instead of the data directory: the bucket and its keys on the storage side, the configuration, a check that the objects go there and that a purge removes them, what each refusal means, and how to clean up.
- [Keep vCons as Parquet files in a bucket](../website/content/docs/parquet-storage.md): Turn on Parquet storage over an S3 bucket: what the bucket must be, the configuration, a check that the server packs its objects into Parquet files and still reads each vCon back, a read of the files with DuckDB, what a purge removes from the bucket and from the storage's disks, and what each refusal means.
- [Keep the catalogs in PostgreSQL](../website/content/docs/postgres-catalog.md): Preview: keep the registry and every tenant's catalog in a PostgreSQL database, reached over TLS, served by one server or several: the database's side, the roles, the schema and `migrate`, TLS and client certificates, the configuration, the secret files, the first start, the commands, backups, key rotation, and what each refusal means.
- [Export to Parquet](../website/content/docs/export-parquet.md): Write a copy of a tenant's vCons as Parquet files, to a directory or an S3 bucket, beside a running server: choose which clear columns the files carry, read them with DuckDB, check the export, and see what each refusal means.
- [Revoke and rotate keys](../website/content/docs/rotate-keys.md): Revoke an API key over HTTP or on the host, replace a key without a gap, and rotate a tenant's key and the master key, with every command and its output.
- [Tenants and keys](../website/content/docs/tenants-and-keys.md): How tenants keep their data apart, what each key scope allows, and how keys are made and revoked.
- [Retention and legal holds](../website/content/docs/retention-and-holds.md): How long a deleted vCon is kept, when it is erased, how a legal hold stops that, and what the legal routes can read and restore.
- [Audit logs](../website/content/docs/audit-logs.md): What vcon-server records about each request, where, and what it never records.
- [Audit log records](../website/content/docs/audit-log-records.md): The members of an audit record, and every action a record can name, with what it records and which log holds it.
- [On-disk formats](../website/content/docs/on-disk-format.md): Every format vcon-server writes to disk or to a bucket, with its version; what each release since 0.4.0 wrote; the rule a new build keeps for the data of an older one; and how a release's data is kept in the repository and tested.
- [The sealed backup format](../website/content/docs/sealed-backup-format.md): Every byte of a sealed backup, version 1, for another program that reads or writes one: the header, the encrypted chunks, the records, the signed statement, the checks a reader makes, and test vectors.
- [Stability](../website/content/docs/stability.md): What a release keeps compatible with the release before it: the surfaces of the contract, which changes break a client and which do not, and how to compare the HTTP API, the command line, the configuration file, the MCP tools, the environment variables, the on-disk formats and the audit records of two releases, and the check CI runs on each pull request.
- [Read the audit logs](../website/content/docs/read-audit-logs.md): Read a tenant's audit log and the admin log, with a command on the host and over HTTPS a page at a time, and list who revealed which part of a vCon. Every command and what it prints is shown.
- [Erase one party's data from a stored vCon](../website/content/docs/erase-party.md): Erase one party's data from a stored vCon with POST /vcons/{uuid}/erase-party: If-Match and a delete key, the refusal of a shared dialog and its retry, the vCon and its versions after, the audit records, the erasure run again after a restore, and the key rotation that completes the purge.
- [Store sipnab's calls](../website/content/docs/sipnab.md): Store each call sipnab captures as a vCon: sipnab's Debian package, a key that may only write, a capture rule that writes each call to a spool, the forwarder that posts the spool to vcon-server, a test call with SIPp, the stored vCon read back, and a key replaced without a gap.
- [Search vCon text](../website/content/docs/search-text.md): Find the vCons of a time window whose parties, subject, dialog or analysis hold a word or a pattern, with nothing indexed: turn search on, search over HTTPS and MCP, follow the cursor, and read what the audit log records.

## Security

- [Security policy](../SECURITY.md): reporting a vulnerability, the response, supported versions, scope, the post-quantum key exchange, verifying a release, and disclosure.
- [Security](../website/content/docs/security.md): The key hierarchy, what is encrypted with what, how the process protects keys in memory, and what an attacker gets from each thing they might steal.
- [Cryptography](../website/content/docs/cryptography.md): Every use of cryptography in vcon-server: the algorithm, the standard that approves it, and the library that runs it. How to build the server on the system's OpenSSL in place of AWS-LC, how to see which library a binary has, and what may be said about FIPS.
- [Use keys and scopes](../website/content/docs/keys-and-scopes.md): Make a key for each scope, see what each one may do and what it is refused, and make a key with more than one scope. Every request and its answer is shown.
- [Assurance case](../website/content/docs/assurance-case.md): Why vcon-server's security requirements are met: the threat model, the trust boundaries, how the design principles are applied, and how the common weaknesses are countered.
- [Security reviews](../website/content/docs/security-review.md): The security reviews made of vcon-server, each with its date, what was reviewed, how it was tested, what it found and the pull requests that fixed it, and the checks that review every change.

## Developing

- [Development](../website/content/docs/development.md): The code's layout, how it is tested, the gates every commit passes, and how to work on this site.
- [What is built](../website/content/docs/status.md): Which parts of vcon-server work today, and which are being built.
- [Roadmap](../website/content/docs/roadmap.md): What vcon-server plans to do through December 2027, by target month, and what it does not plan to do.
- [The 1.0 checklist](../website/content/docs/production-checklist.md): The work planned before vcon-server's release 1.0, the first stable release: each item's state, what is left, and the evidence.
- [Scale numbers](../website/content/docs/scale.md): Measured ingest rates, read latencies and disk use, each with the machine, the commit and the vCon count, and how to run the harness that measures them.
- [Lean model of the vCon draft](../website/content/docs/formal-model.md): A Lean 4 model of the rules of draft-ietf-vcon-vcon-core-05 for an unsigned vCon: what it models, what is proved of it, the vectors it judges, how the reader and the migration are compared with it, and what it does not cover.
