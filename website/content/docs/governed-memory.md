+++
title = "Governed memory"
description = "Which guardrails of the vCon Foundation paper \"When Voice Becomes Memory\" the server meets today, which it does not meet yet, and where the roadmap covers the rest."
weight = 53

[extra]
group = "concepts"
+++

"When Voice Becomes Memory" (Jeff Pulver, vCon Foundation, version 1.55,
10 February 2026) argues that stored conversations become a person's memory,
and that this memory needs limits: it must be kept to what is needed, be
shared in parts, say who may use it and for what, and show where each claim
in it came from. Section 9 lists five guardrails: against surveillance,
against false summaries, consent, identity and voice, and provenance.

This page says what vcon-server does for each of them today and what it does
not do. It describes the server as it is; it makes no promise about the
future beyond what the [roadmap](@/docs/roadmap.md) says. A test holds the
table below to the audit actions and pages it names.

## What the server does today

| Guardrail | Feature | Audit actions | Page |
|---|---|---|---|
| Share a part, not everything (9.1) | A masked view answers a vCon without names, subject, full numbers, addresses or content. A client reveals one part at a time, and each reveal is recorded under its own action. | `read_masked`, `reveal_parties`, `reveal_subject`, `reveal_dialog`, `reveal_analysis`, `reveal_links`, `reveal_all`, `reveal_audio` | [Masked view](@/docs/http-api.md#masked-view), [Reveals](@/docs/audit-logs.md#reveals) |
| Kept private at rest | Every version's body is sealed with AES-256-GCM under its own key, wrapped by a key of its tenant. A tenant cannot open another's data. | | [Security](@/docs/security.md), [Tenants and keys](@/docs/tenants-and-keys.md) |
| Auditable use (9.3) | Each tenant has an audit log of every request made with its keys, refused ones included. Each record is a leaf of a hash tree, and the server signs checkpoints of the tree. A record holds no vCon content. | `read`, `list`, `search`, `search_hit`, `legal_read` | [Audit logs](@/docs/audit-logs.md), [Audit log records](@/docs/audit-log-records.md) |
| Limited retention (9.1) | Each tenant has a retention period. A sweep erases hidden versions whose period has passed, and a legal hold stops it for one uuid. | `purge`, `hold`, `delete` | [Retention and holds](@/docs/retention-and-holds.md) |
| Signed and encrypted vCons kept as received (9.5) | A signed (JWS) or encrypted (JWE) vCon is stored exactly as it arrived. With `signatures.require`, a signed vCon that no trusted key signed is refused. The masked view of a signed vCon names the `alg`, `kid` and `x5t` its first signature claims. A replacement is a new version, and the older one stays until it is purged. | `create`, `replace` | [Storing vCons](@/docs/storing-vcons.md), [Signed vCons](@/docs/configuration.md#signed-vcons), [Masked view](@/docs/http-api.md#masked-view), [Standards](@/standards.md) |
| An agent recalls only what its key allows | An AI agent reads through MCP with a key whose scopes limit it, and each read is recorded under its HTTP route's action. | `read`, `mcp` | [Connect MCP](@/docs/connect-mcp.md), [Keys and scopes](@/docs/keys-and-scopes.md) |

## What the server does not do yet

- **Consent and purpose (9.1, 9.3).** The server holds no consent: nothing
  says who agreed to what, for which purpose and until when, and a read does
  not state a purpose. An audit record names the action and the key, not the
  reason. The roadmap plans a lawful basis stored with each vCon and checked
  at each read.
- **Who signed what (9.5).** Signature checking is off unless the operator
  turns it on, and only at storing. With `signatures.require` and a set of
  trusted keys, the server refuses a signed vCon that no trusted key signed
  ([signed vCons](@/docs/configuration.md#signed-vcons)). Without it, the
  `kid` and `x5t` the masked view shows are what the vCon claims, not what
  was proved. The server does not record the signer in the audit log, and the
  masked view shows the first signature only. A SCITT receipt at ingest is on
  the roadmap; today nothing issues one.
- **Expiry of a live vCon (9.1).** A live version is never purged, however
  old. Retention applies only to versions that were deleted or replaced, so a
  vCon does not expire by default and has no renewal.
- **Checks on insights (9.2).** On ingest the server checks the form, the
  `uuid` and `created_at`, not the analysis. It does not require an analysis
  to name the dialog it came from, and a vCon has no marker for a human
  review. Replacing a vCon keeps its earlier versions, which is the only
  history of an insight.
- **Voice and identity (9.4).** A dialog's `mediatype` is stored as sent. The
  server records no codec or sampling rate, and it does not tell a speaker's
  identity apart from the number the call came from.
- **JLINC.** The paper names JLINC as its governance layer. The server has
  no JLINC integration, and nothing here describes JLINC's own format.

## Where consent and purpose would fit

This is a sketch, not a feature. What the paper asks of a consent record
meets the server's parts like this: *who* may read is a key's scopes and its
tenant, *which part* is the masked view and the reveals, and *for how long*
is the retention period. *Why* is the missing piece, and so is *whether the
person agreed*. A record of both would belong to the server, beside the vCon
and keyed by its uuid, rather than inside it, so that revoking a consent
stops later reads without making a new version of the vCon. Each read would
name its purpose, and the audit record would carry it. Any such record has to
be added to the audit log's hash tree like every other.
