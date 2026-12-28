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
# The hero, after the headline: a line of facts above it, and under it what a
# vCon is and what the server does with it. `lead` is inline markdown.
eyebrow = "Open source · Written in Rust · One program for Linux"
lead = "A [vCon](@/docs/what-a-vcon-is.md) is one file that holds one conversation: who took part, what was said, and what was made of it. vcon-server keeps these files: your programs send them over HTTPS, and only the keys that you hand out can read them."
# "A first look", inline markdown. Its steps are those of
# docs/first-vcon.md, which CI runs; `scripts/docs_test.py lint` holds them
# to it.
first_look_intro = "This is all that a program has to do. The server is the one from [getting started](@/docs/getting-started.md), and `$WRITER` and `$READER` hold two keys: one may only store, the other may only read. `$ID` is the `uuid` in the file."
first_look_outro = "[Store your first vCon](@/docs/first-vcon.md) shows how to make the keys, and what else the server can answer."
# How people look at what is stored, inline markdown. The links under it are
# the template's.
ways_intro = "You first see a masked view of a vCon: what it holds, without a name or a word of it. In the terminal, a reveal key shows more."

# "How it works": the way of a vCon, one card per station. Plain text.
[[extra.way]]
title = "Your program makes a vCon"
body = "A telephone system, a call recorder, a chat, or a script of yours."

[[extra.way]]
title = "vcon-server keeps it"
body = "It checks the file, encrypts it, and never changes a byte of it."

[[extra.way]]
title = "Somebody with a key reads it"
body = "A program, a person in the browser, or an AI agent. Each request is written down."

# "Get started": the first-visit path, one card per page. The index of the
# documentation shows the same cards.
[[extra.start]]
title = "Install"
body = "Download the release and check it. The 0.7.5 binaries need glibc 2.34 or later, such as Debian 12 or Ubuntu 22.04, on x86_64 or aarch64."
link = "@/docs/install.md"
link_text = "Install"

[[extra.start]]
title = "Start it"
body = "Make a key, a certificate and a small configuration file, then start the server."
link = "@/docs/getting-started.md"
link_text = "Getting started"

[[extra.start]]
title = "Store your first vCon"
body = "Store one, read it back, and see what the server says when something is wrong."
link = "@/docs/first-vcon.md"
link_text = "Store your first vCon"

# "What you get": one card each. `body` is inline markdown; `icon` names a
# drawing in templates/components.html.
[[extra.features]]
title = "Encrypted on the disk"
icon = "lock"
body = "A stolen disk shows nobody a conversation. Each stored version has a key of its own."
link = "@/docs/security.md"
link_text = "Security"

[[extra.features]]
title = "Kept exactly as sent"
icon = "file"
body = "You read back what you sent, byte for byte. A signature on it stays good."
link = "@/docs/storing-vcons.md"
link_text = "Storing vCons"

[[extra.features]]
title = "Customers kept apart"
icon = "tenants"
body = "Each customer or department is a tenant, with keys and data of its own. No key of one reaches another."
link = "@/docs/tenants-and-keys.md"
link_text = "Tenants and keys"

[[extra.features]]
title = "Really erased"
icon = "clock"
body = "A deleted vCon is hidden at once, and erased after the time that you set, unless a legal hold keeps it."
link = "@/docs/retention-and-holds.md"
link_text = "Retention and legal holds"

[[extra.features]]
title = "Every request written down"
icon = "log"
body = "An audit log says who did what, refused requests too, without any content."
link = "@/docs/audit-logs.md"
link_text = "Audit logs"

[[extra.features]]
title = "Errors that help"
icon = "alert"
body = "Each error of the API names a page on this site that says what to do."
link = "@/problems/_index.md"
link_text = "Problem types"

[[extra.first_look]]
title = "Write a vCon"
code = """
cat > call.vcon <<'EOF'
{
  "vcon": "0.5.0",
  "uuid": "01a2b7e8-bb00-83a7-bb82-041452eb905f",
  "created_at": "2026-12-27T14:30:12Z",
  "parties": [{"tel": "+15555550101"}, {"mailto": "help@example.com"}],
  "sessions": [{"start": "2026-12-27T14:28:05Z", "parties": [0, 1], "dialog": [0]}],
  "dialog": [
    {"type": "text", "start": "2026-12-27T14:28:05Z", "parties": 0,
     "mediatype": "text/plain", "encoding": "none", "body": "Has my order been sent?"}
  ]
}
EOF"""

[[extra.first_look]]
title = "Store it"
code = """
curl -sS -i "$URL/vcons" \\
  -H "Authorization: Bearer $WRITER" \\
  -H "Content-Type: application/vcon" \\
  --data-binary @call.vcon"""
output = """
HTTP/2 201
location: /vcons/01a2b7e8-bb00-83a7-bb82-041452eb905f
etag: "<version>"
content-length: 0
date: <date>"""

[[extra.first_look]]
title = "Read it back"
code = """
curl -sS "$URL/vcons/$ID" \\
  -H "Authorization: Bearer $READER" | jq -r '.dialog[0].body'"""
output = """
Has my order been sent?"""
+++

## Who it is for

- **You run servers:** [install](@/docs/install.md) it,
  [set it up](@/docs/getting-started.md), and
  [store a first vCon](@/docs/first-vcon.md).
- **You write programs** that make or read vCons:
  [send vCons from a program](@/docs/producers.md), the
  [HTTP API](@/docs/http-api.md), and
  [examples](@/docs/clients.md) in five languages.
- **You answer for the data:** [how long it stays](@/docs/retention-and-holds.md),
  [who saw it](@/docs/audit-logs.md), and
  [what the law asks](@/docs/recording-law.md).
- **You connect AI agents:** [give one access over MCP](@/docs/connect-mcp.md).

## Post-quantum key exchange first

By default, vcon-server and a client that can do so agree on the keys of their
connection with X25519MLKEM768. It is made to hold against a quantum computer
too, so that nobody can record the traffic today and read it later. A client
without it connects in the usual way.
[Post-quantum TLS](@/docs/post-quantum-tls.md) shows how to check a connection.
The opt-in [CNSA 2.0 profile](@/docs/cnsa2-tls.md) uses ML-KEM-1024 alone.

## What works today

> **Status: 0.7.5 released.** Everything on this page works, and so do the
> console, the terminal UI and the tools for AI agents.
> [What is built](@/docs/status.md) lists all of it, and
> [the 1.0 checklist](@/docs/production-checklist.md) what is left to do before
> release 1.0.

It cannot do these yet:

- **Sign in with a name and a password.** Every request needs an API key.
- **Several servers on the same data,** but for a
  [preview with PostgreSQL](@/docs/postgres-catalog.md#the-limits-of-the-preview).
- **A master key in an HSM or a cloud KMS.** It is a file, or it is in
  [OpenBao or HashiCorp Vault](@/docs/openbao-transit.md).

It is [measured](@/docs/scale.md) with up to 100,000 vCons.
