# vcon-server documentation

The documentation is published at https://vcon-server.com/docs/. Its
source is the Markdown in [`website/content/docs/`](../website/content/docs/),
which the site is built from; this file lists every page of it. The links
below open each page's source in the repository.

- [Documentation](../website/content/docs/_index.md): Running vcon-server, sending vCons to it, and working on its code.

## Installing

- [Install](../website/content/docs/install.md): Put the vcon-server program on a Linux machine: download the release and check it, in five commands. Below are the other ways: with cargo, from source, in a container, or the client alone.
- [Getting started](../website/content/docs/getting-started.md): From the installed program to a running server that answers over HTTPS: an account, a master key, a certificate, a small configuration file, a first tenant with its keys, and the start at boot.
- [Get a Let's Encrypt certificate](../website/content/docs/lets-encrypt.md): Give the server a free certificate that every client trusts, from Let's Encrypt with certbot, and have it renewed by itself.
- [Post-quantum TLS](../website/content/docs/post-quantum-tls.md): Your server's connections are protected against a later quantum computer without any setup, when the other side can do it too. See which key exchange a connection used, and refuse old ones.
- [CNSA 2.0 TLS profile](../website/content/docs/cnsa2-tls.md): For those whose rules ask for CNSA 2.0: hold every connection of the server to the algorithms of that list, make the certificates it needs, and check the result.
- [Run it in a container](../website/content/docs/container.md): Run vcon-server with Docker Compose: take the image or build one from a checked release, keep the data in volumes, make the first keys, start it, back it up, and update it. Plain docker run works too.
- [Upgrade](../website/content/docs/upgrading.md): Move a running server to a newer release: check the new binary, stop the server, copy the data directory, install the binary, check the data with it, start it, and go back to the old version if you need to.
- [Uninstall vcon-server](../website/content/docs/uninstall.md): Take vcon-server off a host: stop it, remove the program, its service and its account, and then decide what becomes of the data, the master key and the backups.
- [How-to guides](../website/content/docs/how-to.md): Find the guide for what you want to do: install, store and read vCons, manage keys and tenants, back up, upgrade, and connect other programs.

## Using

- [Store your first vCon](../website/content/docs/first-vcon.md): Write one small vCon, store it on your server and read it back. Then see the answers a program meets later: the same vCon twice, a changed one, a key that may not, and a deleted one.
- [What a vCon is](../website/content/docs/what-a-vcon-is.md): The format in one example: a small conversation as a vCon, explained line by line, what signed and encrypted mean, and what the server adds.
- [Storing vCons](../website/content/docs/storing-vcons.md): What vcon-server accepts, what it checks, how versions, deletes and replaces work, and what it never does to a vCon.
- [Send vCons from a program](../website/content/docs/producers.md): A short script that sends every vCon in a folder, tries again after an error, and sets a refused one aside with the reason. Then the rules behind it, for a program of your own.
- [Use a server from another machine](../website/content/docs/vcon-client.md): Store a folder of vCon files on your server from any Linux machine with one command, go on after an error, read them back, and compare your files with the server's.
- [Client examples](../website/content/docs/clients.md): Code to start your own program from: a few lines of Python that store a vCon, and whole example programs in curl, Python, TypeScript, Go and Rust.
- [HTTP API](../website/content/docs/http-api.md): Every route: the scope it needs, what it takes, and what it answers.
- [Console](../website/content/docs/console.md): The web page the server serves for people: open it, sign in with a key, look through vCons without showing names, play a recording, and manage tenants and keys.
- [Terminal UI](../website/content/docs/tui.md): Look at a tenant's vCons in a terminal with vcon-server tui: set it up on one machine or two, use it task by task, and look up every key, setting and message.
- [MCP](../website/content/docs/mcp.md): The tools an AI agent gets from vcon-server over MCP: what each does and which scope it needs, how to connect, and every argument with an example.
- [Connect an AI agent over MCP](../website/content/docs/connect-mcp.md): Let an AI agent read the vCons on your server: make it a key, give its client the configuration, and test the connection by hand before the agent uses it.
- [Add a second tenant](../website/content/docs/second-tenant.md): Decide whether you need a second tenant, then make one while the server runs, give it a key, see that its data stays apart, and remove it again.
- [Operator listener](../website/content/docs/operator-listener.md): Give operator keys an address of their own that the public cannot reach, so that a stolen operator key is of no use on the address your tenants use.
- [Read several servers as a fleet](../website/content/docs/fleet.md): Ask all your servers at once what they run and what needs attention: keys and certificates that end soon, old releases, and purges that wait.
- [Add users and memberships](../website/content/docs/users-and-memberships.md): Preview: enter the people who will sign in one day, and the roles each will have. Today no request is allowed by a user, so you can leave this out.
- [Roles, scopes and a tenant's role cap](../website/content/docs/roles-and-scopes.md): Limit what the administrator of a tenant may hand out: set the tenant's role cap, and see which scope each role stands for.
- [Administer a tenant with a key](../website/content/docs/tenant-administration.md): Let a department or a customer look after its own tenant: give it one administrator's key, and it makes and revokes its own keys, changes its settings and reads its usage.
- [Set a listener's public origin for sessions](../website/content/docs/session-origin.md): Preview: tell the server the address that browsers will use for it, so that it can keep sessions once people can sign in. Today there is no sign-in, so you can leave this out.
- [Bound the open tenants](../website/content/docs/bound-open-tenants.md): Serve many tenants with less memory, and keep the keys of quiet tenants out of it: close a tenant that nobody uses, and set how many may be open at once.
- [Tenant limits](../website/content/docs/tenant-limits.md): Stop one tenant from using the whole server: limit its requests a second and its storage, for all tenants or for one, and see what a client gets that is past a limit.
- [The vcon library](../website/content/docs/library.md): Read, check and write vCons in your own Rust code with the vcon crate.
- [libvcon for C](../website/content/docs/libvcon.md): Check and build vCons from a C program, such as a SIP proxy, with libvcon: build and install it, a complete example, who owns which memory, what a program that forks must share, the results, and what a call costs.
- [Command line](../website/content/docs/command-line.md): Every vcon-server command: what it does, what it prints, its exit codes, and which may run beside a serving server.
- [Configuration](../website/content/docs/configuration.md): Every key of the configuration file, its default, and why the default is what it is.
- [Conformance vectors](../website/content/docs/conformance.md): The vCons that test a reader of the vCon core draft: valid ones it must take, invalid ones it must refuse, each citing the draft's section, and how vcon-server answers each.
- [Glossary](../website/content/docs/glossary.md): The words these pages use with a meaning of their own: tenant, the two kinds of key, scope, role, operator, version, warning, hold and more, each with the page that says the rest.
- [Troubleshooting](../website/content/docs/troubleshooting.md): Start here when something fails: what to look at first, the three most common faults with the commands that find them, and each page's own list.

## Operating

- [Operations](../website/content/docs/operations.md): Looking after a server that runs: what to look at once a week, its log, health checks, stopping, keys that end, backups, and how it uses the disk and the memory.
- [Durability](../website/content/docs/durability.md): When an answered request is on disk: how the SQLite catalog syncs its commits, what a killed process and a power cut keep, what happens when a sync fails, and how to run the crash test.
- [Governed memory](../website/content/docs/governed-memory.md): Which guardrails of the vCon Foundation paper "When Voice Becomes Memory" the server meets today, which it does not meet yet, and where the roadmap covers the rest.
- [Voice signal and speaker](../website/content/docs/voice-signal.md): How to record, in a vCon, the codec and sampling rate of an audio recording and who spoke, apart from the line the call came in on, and the tenant setting that refuses a recording that does not say.
- [Per-party erasure](../website/content/docs/per-party-erasure.md): How the server erases one party's data from a stored vCon: the design, the six questions it settles, what stays after an erasure, and what was built from it.
- [Recording and data-protection law](../website/content/docs/recording-law.md): What the law asks of whoever records conversations and keeps them: the questions an operator must answer, the recording and data-protection rules of each jurisdiction with their sources, the sector rules, and which features of vcon-server relate to each duty. Not legal advice.
- [Back up and restore](../website/content/docs/backup-and-restore.md): Back up the server while it runs, every night if you like, test that the copy opens, and restore it: what comes back, what is lost, and what you must do again.
- [Seal backups to a custodian](../website/content/docs/sealed-backups.md): Make backups that a thief cannot open, not even with the server's own keys: a key that a second person keeps, how to check a backup without it, and how to rehearse the restore.
- [Keep the root key in OpenBao or Vault](../website/content/docs/openbao-transit.md): Let a service for secrets guard the key that opens everything: move it out of the file on the server into OpenBao or HashiCorp Vault, check it, back it up, and move it back.
- [Keep vCons in an S3 bucket](../website/content/docs/s3-storage.md): Store the contents of your vCons in a bucket of RustFS, MinIO or AWS S3 in place of the server's own disk: decide if you need it, set up the bucket, move what is there, and check it.
- [Keep vCons as Parquet files in a bucket](../website/content/docs/parquet-storage.md): For a bucket with very many small objects: let the server pack them into fewer, larger Parquet files, check that every vCon still reads back, and see what a purge removes.
- [Keep the catalogs in PostgreSQL](../website/content/docs/postgres-catalog.md): Preview: keep the registry and every tenant's catalog in a PostgreSQL database, reached over TLS, served by one server or several: the database's side, the roles, the schema and `migrate`, TLS and client certificates, the configuration, the secret files, the first start, the commands, backups, key rotation, and what each refusal means.
- [Export to Parquet](../website/content/docs/export-parquet.md): Ask questions about many vCons with DuckDB, Spark or Athena: write a copy of a tenant's vCons as Parquet files, choose how much they show, and read them.
- [Revoke and rotate keys](../website/content/docs/rotate-keys.md): Stop a key that was stolen, replace one before it ends, and rotate the keys that encrypt the data, so that old copies and backups can no longer be read.
- [Tenants and keys](../website/content/docs/tenants-and-keys.md): How the server keeps the data of each customer or department apart, which keys there are, and what each scope allows.
- [Retention and legal holds](../website/content/docs/retention-and-holds.md): How long the server keeps a vCon after it is deleted, when it erases it for good, how a legal hold stops that, and how the legal department reads and restores what others can no longer see.
- [Audit logs](../website/content/docs/audit-logs.md): What the server writes down about each request, where it keeps it, what it never writes down, and how you can prove that nobody changed it.
- [Audit log records](../website/content/docs/audit-log-records.md): The members of an audit record, and every action a record can name, with what it records and which log holds it.
- [On-disk formats](../website/content/docs/on-disk-format.md): Every format vcon-server writes to disk or to a bucket, with its version; what each release since 0.4.0 wrote; the rule a new build keeps for the data of an older one; and how a release's data is kept in the repository and tested.
- [The sealed backup format](../website/content/docs/sealed-backup-format.md): Every byte of a sealed backup, version 1, for another program that reads or writes one: the header, the encrypted chunks, the records, the signed statement, the checks a reader makes, and test vectors.
- [Stability](../website/content/docs/stability.md): What a release keeps compatible with the release before it: the surfaces of the contract, which changes break a client and which do not, and how to compare the HTTP API, the command line, the configuration file, the MCP tools, the environment variables, the on-disk formats and the audit records of two releases, and the check CI runs on each pull request.
- [Read the audit logs](../website/content/docs/read-audit-logs.md): Find out who stored, read, changed or deleted a vCon, copy a tenant's audit log over HTTPS, and prove that nobody changed it.
- [Erase one party's data from a stored vCon](../website/content/docs/erase-party.md): When a person asks you to erase their data: take one person out of a stored vCon, keep the rest, and make sure that no backup brings the data back.
- [Store sipnab's calls](../website/content/docs/sipnab.md): Store every phone call on a line as a vCon: sipnab watches the SIP traffic and sends each finished call to the server, with a key that may only write.
- [Search vCon text](../website/content/docs/search-text.md): Find the vCons in which a word was said: turn search on, search a time window over HTTPS or MCP, go on where an answer stopped, and see what a search costs.

## Security

- [Security policy](../SECURITY.md): reporting a vulnerability, the response, supported versions, scope, the post-quantum key exchange, verifying a release, and disclosure.
- [Security](../website/content/docs/security.md): The key hierarchy, what is encrypted with what, how the process protects keys in memory, and what an attacker gets from each thing they might steal.
- [Cryptography](../website/content/docs/cryptography.md): Every use of cryptography in vcon-server: the algorithm, the standard that approves it, and the library that runs it. How to build the server on the system's OpenSSL in place of AWS-LC, how to see which library a binary has, and what may be said about FIPS.
- [Use keys and scopes](../website/content/docs/keys-and-scopes.md): Give each program a key that can do only its own job: which scope to choose, how to make the key, and what the server answers when a key may not do something.
- [Assurance case](../website/content/docs/assurance-case.md): Why vcon-server's security requirements are met: the threat model, the trust boundaries, how the design principles are applied, and how the common weaknesses are countered.
- [Security reviews](../website/content/docs/security-review.md): How vcon-server is reviewed for security: what a review does, which parts were reviewed and when, and the checks that every change passes.

## Developing

- [Development](../website/content/docs/development.md): The code's layout, how it is tested, the gates every commit passes, and how to work on this site.
- [What is built](../website/content/docs/status.md): Which parts of vcon-server work today, and which are being built.
- [Roadmap](../website/content/docs/roadmap.md): What vcon-server plans to do through December 2027, by target month, and what it does not plan to do.
- [The 1.0 checklist](../website/content/docs/production-checklist.md): The work planned before vcon-server's release 1.0, the first stable release: each item's state, what is left, and the evidence.
- [Scale numbers](../website/content/docs/scale.md): Measured ingest rates, read latencies and disk use, each with the machine, the commit and the vCon count, and how to run the harness that measures them.
- [Lean model of the vCon draft](../website/content/docs/formal-model.md): A Lean 4 model of the rules of draft-ietf-vcon-vcon-core-05 for an unsigned vCon: what it models, what is proved of it, the vectors it judges, how the reader and the migration are compared with it, and what it does not cover.
