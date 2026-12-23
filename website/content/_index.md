+++
title = "vcon-server"
[extra]
tagline = "encrypted, multi-tenant, audited storage for vCons"
headline = "Encrypted, multi-tenant, audited storage for vCons"
# Under the lead, inline markdown: which project this is, and the link to
# the vCon Conserver for a reader who came for it. README.md carries the
# same sentence (crates/vcon-server/tests/readme_sync.rs).
notice = "This vcon-server, an encrypted vCon store with retention, legal holds and an audit log, is not the vCon Conserver. The Conserver, a pipeline that runs vCons through chains of processing steps, is at [github.com/vcon-dev/vcon-server](https://github.com/vcon-dev/vcon-server)."
# Under the notice, inline markdown, one line: the post-quantum key
# exchange. README.md carries the same line
# (crates/vcon-server/tests/post_quantum_docs.rs).
pq_line = "Post-quantum hybrid key exchange (X25519MLKEM768) on by default, with an opt-in [CNSA 2.0 profile](@/docs/cnsa2-tls.md) that uses ML-KEM-1024 alone. See [post-quantum TLS](@/docs/post-quantum-tls.md)."
# Above the hero, the first thing on the page, a note of its own: recording
# and keeping conversations is regulated, and whoever runs the server
# answers for it. `recording_title` is its heading, plain text;
# `recording_notice` is inline markdown, one line: two sentences, the link
# and what the page is not. README.md carries both in an alert block under
# its first paragraph, and so does the server crate's README
# (crates/vcon-server/tests/recording_law_docs.rs).
recording_title = "Check that you may record and keep these conversations"
recording_notice = "Recording conversations, and keeping the recordings, transcripts and personal data in them, is regulated. If you run vcon-server, you are responsible for determining that capturing and storing your conversations is lawful where you and each party are. [Recording and data-protection law](@/docs/recording-law.md) lists the rules by jurisdiction, with their sources. It is not legal advice."
# The hero, after the headline: a line of facts above it, one sentence
# under it, and one command under the buttons. `lead` and `quick_note` are
# inline markdown; the others are plain text.
eyebrow = "Open source · Written in Rust · One binary for Linux"
lead = "Send vCons, the IETF format for conversation records ([draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/)), over an HTTP API. vcon-server keeps each one encrypted under its tenant's keys, purges a deleted or replaced version once its tenant's retention period has passed and no legal hold is on it, and records every request to its API's routes."
quick_label = "Install with one command"
quick_command = "cargo install vcon-server --locked"
quick_note = "Needs Rust 1.99 or later, a C compiler, make and perl; the build takes several minutes. Or [download a signed release](@/docs/install.md#download-a-release) for Linux on x86_64 or aarch64."
features_intro = "Each guarantee is a property of the code, tested in CI on every change, with the page that explains it."
# "Get started in three steps": the first-visit path, one card per page.
start_intro = "Three pages, in order. Each gives every command to paste and what it prints, and CI runs each from top to bottom on each push to main, each night and on each release pull request."
# The encryption section: its first panel, one line per link of the key
# chain; the second panel is the body's post-quantum section.
encryption_intro = "Every stored version has its own key, every key is wrapped by the one above it, and every connection prefers a key exchange that a quantum computer cannot break later."
# The closing call to action, plain text.
closing_title = "Ready to store your first vCon?"
closing_body = "Install the binary, start the server, and send it a vCon with a key that may write. Each step is a page of commands to paste."

# The texts around "A first look", inline markdown.
first_look_intro = "Send a draft -05 vCon (`\"vcon\": \"0.5.0\"`) with a key that holds the `write` scope, then read it back with one that holds `read`. The commands follow [getting started](@/docs/getting-started.md), whose server listens on port 8443 with its own self-signed certificate, and [store your first vCon](@/docs/first-vcon.md), which makes the keys `$WRITER` and `$READER`."
first_look_outro = "The `201` carries a warning: the party has a `name` and no `validation`, and draft -05 advises a `validation` wherever there is a `name`. A warning never stops a store; see [storing vCons](@/docs/storing-vcons.md). Sending the same bytes again answers `200` with the same version, so a producer can retry safely."
# The terminal UI section, inline markdown; its screen comes from
# data/tui-screens.json.
tui_intro = "`vcon-server tui` lists a tenant's vCons in a terminal, over the HTTP API, with one key that holds the `read` scope."
tui_label = "The vcon-server tui list view: the server, the tenant and connected on the first line, then a vCon on each line with its uuid and the times it was stored and updated, the third one selected, and the keys on the last line."
tui_outro = "It shows what `GET /vcons` lists and each vCon's masked view, with no content until a reveal key shows one part, and the server's scopes and audit log apply to it as to any client."
# The Install and How-to sections: their text is the docs' (see the how-to
# pages); the layout is the template's. Plain text, not markdown. Every plain
# key sits above the first [[...]] table, or TOML puts it inside that table.
install_intro = "vcon-server is one binary for Linux on x86_64 or aarch64. These are the release path's steps on Debian or Ubuntu. The install page also covers Fedora, cargo install, a build from source and a container, and what to do when a step fails. CI runs every one of these commands on each push to main, each night and on each release pull request."
howto_intro = "Each guide gives every command and what it prints, and CI runs each against a live server."

[[extra.start]]
title = "Install"
body = "Download a signed release for Linux on x86_64 or aarch64 and check it, or build it with cargo."
code = "vcon-server --version"
link = "@/docs/install.md"
link_text = "Install"

[[extra.start]]
title = "Start it"
body = "Make the master key, a certificate, the configuration and the first tenant's keys, then start it under systemd or in the foreground."
code = "curl -sS --cacert /usr/local/share/vcon-server/ca.pem https://vcon.example.com:8443/health -H \"Authorization: Bearer $MONITOR\""
link = "@/docs/getting-started.md"
link_text = "Getting started"

[[extra.start]]
title = "Store your first vCon"
body = "Store one, read it back, list it and delete it, with a key for each scope, and see what each key is refused."
code = "curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem \"$URL/vcons\" -H \"Authorization: Bearer $WRITER\" -H \"Content-Type: application/vcon\" --data-binary @call.vcon"
link = "@/docs/first-vcon.md"
link_text = "Store your first vCon"

# The encryption section's key chain, from the root down. `body` is inline
# markdown.
[[extra.encryption]]
title = "The master key"
body = "A 32-byte file the server reads at start and never stores. It wraps each tenant key."

[[extra.encryption]]
title = "Each tenant's key"
body = "Wraps a data key for each stored version. The key of the tenant's catalog (a SQLCipher database, or PostgreSQL tables in the PostgreSQL catalog preview) is derived from it."

[[extra.encryption]]
title = "Each version's data key"
body = "Seals that version with AES-256-GCM, bound to its tenant, uuid and version, so a sealed body moved elsewhere does not open."

[[extra.encryption]]
title = "In memory"
body = "The process locks its memory, writes no core dump, and zeroes each key when it is dropped."

# "What it guarantees": one card each. `body` is inline markdown; `icon` names
# a drawing in templates/components.html.
[[extra.features]]
title = "Encrypted at rest, key by key"
icon = "lock"
body = "Each stored version is sealed with AES-256-GCM under its own data key, wrapped by its tenant's key, which is wrapped by the master key. The catalogs are SQLCipher databases (PostgreSQL tables in the PostgreSQL catalog preview)."
link = "@/docs/security.md"
link_text = "Security"

[[extra.features]]
title = "Stored exactly as received"
icon = "file"
body = "Unsigned, signed (JWS, [draft -05 section 6.2](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/)) and encrypted (JWE, section 6.3) vCons, plain or gzipped, are checked and stored byte for byte. Nothing is rewritten, so a signature stays valid."
link = "@/docs/storing-vcons.md"
link_text = "Storing vCons"

[[extra.features]]
title = "Tenants kept apart"
icon = "tenants"
body = "Each tenant has its own key, catalog, files, retention period and audit log. A tenant key belongs to one tenant and reaches nothing else, and an operator key reaches no tenant's vCons."
link = "@/docs/tenants-and-keys.md"
link_text = "Tenants and keys"

[[extra.features]]
title = "Kept as long as required, then erased"
icon = "clock"
body = "A deleted vCon is hidden at once and purged once its tenant's retention period has passed since it was stored. A legal hold stops the purge."
link = "@/docs/retention-and-holds.md"
link_text = "Retention and legal holds"

[[extra.features]]
title = "Every API request recorded"
icon = "log"
body = "Each tenant has an append-only audit log, and the server keeps one for its own administration. Every request to a route of the API is recorded, refused ones included; health checks, metrics scrapes and failed authentications are counted, in one record per key, action, status and minute. Each record written since 0.4.20 is a leaf of its log's hash tree, and the server signs checkpoints of every log. No log holds vCon content or a token."
link = "@/docs/audit-logs.md"
link_text = "Audit logs"

[[extra.features]]
title = "Errors you can act on"
icon = "alert"
body = "A refusal by the HTTP API is an RFC 9457 problem document whose `type` is a page on this site, but for the MCP endpoint's own transport errors and the console's report route past its rate (a bare `429`). Since 0.6.1 that includes a path no route serves and a method its route does not take; 0.6.0 answers those with a bare `404` or `405`, and a path parameter that is not UTF-8 with a plain-text `400`."
link = "@/problems/_index.md"
link_text = "Problem types"

# "A first look": one framed code block per step.

[[extra.first_look]]
title = "Write a vCon"
code = """
cat > call.vcon <<'EOF'
{"vcon":"0.5.0","uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2026-12-17T12:00:00Z",
 "parties":[{"tel":"+15555550101","name":"Caller Example"}]}
EOF"""
note = "Its uuid is version 8, as draft -05 advises; any other version stores with a warning."

[[extra.first_look]]
title = "Store it"
code = """
URL=https://vcon.example.com:8443
curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons" \\
  -H "Authorization: Bearer $WRITER" \\
  -H "Content-Type: application/vcon" \\
  --data-binary @call.vcon"""
note = "The etag is a random id for the stored version, so it and the date differ on each server."
output = """
HTTP/2 201
content-type: application/json
location: /vcons/01a07da8-c2bb-83e5-b9a2-279e0d16bc46
etag: "81a9ddbf9933860d8ae020ea227c5b3e"
content-length: 177
date: Fri, 18 Dec 2026 04:14:56 GMT

{"warnings":[{"detail":"validation SHOULD be provided when name is.","draft":"draft-ietf-vcon-vcon-core-05","pointer":"/parties/0/validation","rule":"4.4.7-should-validation"}]}"""

[[extra.first_look]]
title = "Read it back"
code = """
curl -sS -i --cacert /usr/local/share/vcon-server/ca.pem "$URL/vcons/01a07da8-c2bb-83e5-b9a2-279e0d16bc46" \\
  -H "Authorization: Bearer $READER\""""
output = """
HTTP/2 200
content-type: application/vcon
etag: "81a9ddbf9933860d8ae020ea227c5b3e"
content-length: 160
date: Fri, 18 Dec 2026 04:14:56 GMT

{"vcon":"0.5.0","uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2026-12-17T12:00:00Z",
 "parties":[{"tel":"+15555550101","name":"Caller Example"}]}"""

[[extra.install]]
title = "Install what a minimal system lacks"
code = """
apt-get update -qq
apt-get install -y -qq sudo curl ca-certificates tar gzip >/dev/null"""
note = "As root, on Debian or Ubuntu. A minimal image has no sudo, curl or CA certificates."

[[extra.install]]
title = "Download the release and check it"
code = """
VERSION=0.6.5
ARCHIVE=vcon-server-$VERSION-$(uname -m)-unknown-linux-gnu.tar.gz
curl -fsSLO https://github.com/NormB/vcon-server/releases/download/v$VERSION/$ARCHIVE
curl -fsSLO https://github.com/NormB/vcon-server/releases/download/v$VERSION/SHA256SUMS.txt
sha256sum -c SHA256SUMS.txt --ignore-missing"""
note = "sha256sum prints the archive's name and OK. The 0.6.5 binaries need glibc 2.34 or later, such as Debian 12 or 13, Ubuntu 22.04 or 24.04, or Fedora 44; on an older system, install with cargo or build from source."

[[extra.install]]
title = "Unpack it"
code = """
tar -xzf "$ARCHIVE"
ls "${ARCHIVE%.tar.gz}""""
note = "The archive holds vcon-server, its README and the two license files."

[[extra.install]]
title = "Install it"
code = """
sudo install -m 0755 "${ARCHIVE%.tar.gz}/vcon-server" /usr/local/bin/vcon-server
vcon-server --version"""
note = "It prints vcon-server and its version. The install page also checks the archive's build provenance with gh attestation verify."

[[extra.install]]
title = "Set it up and start it"
note = "Getting started makes the service account, the master key, a certificate, the configuration and the first keys, then starts the server under systemd or in the foreground."

[[extra.howto]]
title = "Get a Let's Encrypt certificate"
link = "@/docs/lets-encrypt.md"
summary = "A free, publicly trusted certificate by HTTP-01 or DNS-01 with certbot, renewed automatically, so clients need no CA file."

[[extra.howto]]
title = "Store your first vCon"
link = "@/docs/first-vcon.md"
summary = "Store it, store it again, see a conflict refused, read it back, list it and delete it, with a key for each scope."

[[extra.howto]]
title = "Use keys and scopes"
link = "@/docs/keys-and-scopes.md"
summary = "A key for each scope, what each one may do, and what each one is refused."

[[extra.howto]]
title = "Add a second tenant"
link = "@/docs/second-tenant.md"
summary = "A tenant made over the admin API, its key, and its data kept apart from the first."

[[extra.howto]]
title = "Revoke and rotate keys"
link = "@/docs/rotate-keys.md"
summary = "Revoke an API key, replace one without a gap, and rotate the tenant key and the master key."

[[extra.howto]]
title = "Back up and restore"
link = "@/docs/backup-and-restore.md"
summary = "The master key and the data directory, a restore, and what the restore brings back."

[[extra.howto]]
title = "Run it in a container"
link = "@/docs/container.md"
summary = "An image built from a checked release, named volumes, and the memory-lock limit a container needs."

[[extra.howto]]
title = "Upgrade"
link = "@/docs/upgrading.md"
summary = "A new binary over a running server, the data checked with it, and the way back."

[[extra.howto]]
title = "Connect an AI agent over MCP"
link = "@/docs/connect-mcp.md"
summary = "A key for the agent, the handshake and the tool list over HTTPS and through vcon-server mcp."

[[extra.howto]]
title = "All the guides"
link = "@/docs/how-to.md"
summary = "Every how-to guide, with the install and getting-started pages."
+++

> **Status: 0.6.5 released.** The store, the HTTP API
> with its client routes and OpenAPI description, tenants and their keys,
> retention and the purge sweep, legal holds, the audit logs, the console, the
> terminal UI, the command line, key rotation, `check` and the MCP server
> with its tools are built and tested. From 0.4.0 the sealed objects can be kept in an S3 bucket
> (RustFS, MinIO or AWS S3) and packed there into Parquet files, and a
> tenant's vCons can be exported as Parquet files. See
> [what is built](@/docs/status.md), and
> [the 1.0 checklist](@/docs/production-checklist.md) for the work planned
> before release 1.0.
>
> **Known limitations in 0.6:**
>
> - The PostgreSQL catalog is a preview: read
>   [its limits](@/docs/postgres-catalog.md#the-limits-of-the-preview).
> - No HSM and no cloud KMS: the root key is held by a file on the server's
>   host or, with the catalogs in the data directory, by
>   [the transit engine of OpenBao or HashiCorp Vault](@/docs/openbao-transit.md)
>   ([what is left](@/docs/production-checklist.md#keys-kept-in-a-kms-or-an-hsm)).
> - No sign-in: [users, memberships and sessions](@/docs/session-origin.md)
>   are set up, but no request is allowed by one yet; a request is allowed
>   only by an API key.
> - One server per data directory; several servers only on the PostgreSQL
>   preview ([several servers](@/docs/production-checklist.md#several-servers-on-one-postgresql-database)).
> - Scale is published to 100,000 vCons on a GitHub-hosted runner with 4
>   virtual CPUs, the server and the harness together
>   ([scale numbers](@/docs/scale.md)).

## What it is for

A vCon holds a conversation: who took part, the dialog itself (text, or a
recording inline or by URL), and what was learned from it (transcripts,
summaries, analysis). That is some of the most sensitive data a business keeps,
and much of it must be kept for a fixed time and then destroyed, unless a
court says otherwise.

vcon-server is the place a producer sends vCons to and the place they are read
back from: an HTTP API over an encrypted store, with tenants kept apart, every
API request recorded, and retention periods and legal holds applied to each vCon.

## Who it is for

- **Operators** who run the server on Linux: [install](@/docs/install.md)
  it, follow [getting started](@/docs/getting-started.md) to a running
  server, [store a first vCon](@/docs/first-vcon.md), then read
  [operations](@/docs/operations.md).
- **Developers** of the recorders, conservers and applications that send
  vCons and read them back: [producers](@/docs/producers.md), the
  [HTTP API](@/docs/http-api.md) and the
  [client examples](@/docs/clients.md) in five languages.
- **Compliance and legal staff** who set how long a conversation is kept
  and who may see it: [retention and legal holds](@/docs/retention-and-holds.md),
  [audit logs](@/docs/audit-logs.md), [security](@/docs/security.md) and
  [recording and data-protection law](@/docs/recording-law.md).
- **AI agents**, and the people who connect them:
  [connect an AI agent over MCP](@/docs/connect-mcp.md).

## Post-quantum key exchange first

By default (the `hybrid` TLS profile), every TLS connection the server makes
offers the hybrid key exchange X25519MLKEM768 first, and its listeners agree
on it with a client that offers it: X25519 combined with ML-KEM-768, the
NIST-standard key encapsulation of FIPS 203, as RFC 10024 defines it for TLS
1.3. A peer without it agrees on a classical group, and the connection goes
ahead: the server prefers secp384r1, then the client's first of X25519 and
secp256r1. A client that sent only an X25519 key share, as OpenSSL 3.4 and
earlier do by default, takes one extra round trip (a HelloRetryRequest)
for secp384r1. A connection that agrees on the
hybrid group is protected against decryption later by a quantum computer;
the certificates and their signatures stay classical. The opt-in
[CNSA 2.0 profile](@/docs/cnsa2-tls.md) (`tls.profile = "cnsa2"`) uses
ML-KEM-1024 alone.
[Post-quantum TLS](@/docs/post-quantum-tls.md) lists each connection and
how to check the group a connection agreed.
