+++
title = "Governed memory"
description = "Which guardrails of the vCon Foundation paper \"When Voice Becomes Memory\" the server meets today, which it does not meet yet, and where the roadmap covers the rest."
weight = 59

[extra]
group = "concepts"
+++

"When Voice Becomes Memory" (Jeff Pulver, vCon Foundation, version 1.55,
10 February 2026) argues that stored conversations become a person's memory,
and that this memory needs limits: it must be kept to what is needed, be
shared in parts, say who may use it and for what, and show where each claim
in it came from. Section 9 names five failure modes, memory becoming
surveillance, false summaries, ambiguous consent, identity and voice, and
weak provenance, and lists guardrails for each.

This page says what vcon-server does for each of them today and what it does
not do. It describes the server as it is; it makes no promise about the
future beyond what the [roadmap](@/docs/roadmap.md) says. A test holds the
table below to the audit actions and pages it names.

## What the server does today

| Guardrail | Feature | Audit actions | Page |
|---|---|---|---|
| Share a part, not everything (9.1) | A masked view answers a vCon without names, subject, full numbers, addresses or content. A client reveals one part at a time, and each reveal is recorded under its own action. | `read_masked`, `reveal_parties`, `reveal_subject`, `reveal_dialog`, `reveal_analysis`, `reveal_links`, `reveal_all`, `reveal_audio` | [Masked view](@/docs/http-api.md#masked-view), [Reveals](@/docs/audit-logs.md#reveals) |
| Kept private at rest | Every version's body is sealed with AES-256-GCM under its own key, wrapped by a key of its tenant. A tenant cannot open another's data. | | [Security](@/docs/security.md), [Tenants and keys](@/docs/tenants-and-keys.md) |
| Auditable use (9.3) | Each tenant has an audit log of the requests made with its keys, refused ones included ([what is not recorded](@/docs/audit-logs.md#what-is-not-recorded)). Each record is a leaf of a hash tree, and the server signs checkpoints of the tree. A record holds no vCon content. | `read`, `list`, `search`, `search_hit`, `legal_read` | [Audit logs](@/docs/audit-logs.md), [Audit log records](@/docs/audit-log-records.md) |
| The purpose and the signer in the audit record (9.3, 9.5) | A read that names a purpose (the `Purpose` header) is recorded with it: the `read`, `read_masked` and `reveal_*` records state the purpose, and so does a refusal made once the purpose is admitted, a purpose the record does not list or a scope that bars the view among them. A read that names none carries none. A store of a signed vCon that the server accepts, by create, replace or an MCP store tool, is recorded with the `kid` and `alg` of its outermost signature, as the vCon claims them, and, when signature checking is on (trusted keys are set, or `signatures.require`), `verified` or `unverified`. An unsigned vCon, and a store the server refuses, carry no signer. A record states no signature and no key. A record with neither is hashed as it always was, so a log written before this verifies as before; one with either is a leaf of a second form that an older verifier cannot check. | `read`, `read_masked`, `reveal_all`, `create`, `replace` | [Audit log records](@/docs/audit-log-records.md), [Upgrading](@/docs/upgrading.md) |
| A consent record for each vCon, enforced on request (9.1, 9.3) | A vCon can have a record beside it, found by its uuid: the purposes it may be read for, a scope of `summary` or `full`, an optional expiry and who granted it. A key with `write` sets or revokes it and one with `read` reads it. A tenant whose setting `consent_required` is on has each `GET /vcons/{uuid}` name its purpose in a `Purpose` header, and refuses it unless the record is in force, lists the purpose and has a scope that allows the view: `summary` allows the masked view only. Since 0.7.3 a list or a search names its purpose too, and shows only vCons whose record allows it. A refusal is recorded like any other. | `consent_set`, `consent_revoke`, `consent_read`, `read`, `read_masked` | [Consent records](@/docs/http-api.md#consent-records), [Reading under consent](@/docs/http-api.md#reading-under-consent) |
| Erasure of one party's data (9.1) | `POST /vcons/{uuid}/erase-party` writes a new version of a live vCon in which one party's parts are a placeholder, and destroys the data keys of every older version in the same commit. A signed or encrypted vCon and a vCon under a legal hold are refused, and so is a part shared with another party unless the request says `"shared": "erase"`. Since 0.7.3 the request can also erase the `subject` and cut the times to the day. A copy made before it, such as a backup, keeps the data until the copy or its keys are destroyed. | `erase_party`, `erase_subject`, `coarsen_times`, `purge` | [Per-party erasure](@/docs/per-party-erasure.md) |
| Limited retention (9.1) | Each tenant has a retention period. A sweep erases hidden versions whose period has passed, and a legal hold stops it for one uuid. | `purge`, `hold`, `delete` | [Retention and holds](@/docs/retention-and-holds.md) |
| Expiry of a live vCon, with explicit renewal (9.1) | A tenant that sets `live_retention` (`7y`, `18m`, `90d`) has each live vCon expire once that period has passed since its current version was stored, since its last renewal, or since the setting was last set or changed, whichever is latest. The purge sweep then deletes it as `DELETE /vcons/{uuid}` does, and the normal retention rule purges its versions. `POST /vcons/{uuid}/renew`, with `write`, renews one. Opt-in and per tenant: turning it on expires nothing until one full period has passed, a uuid under a legal hold never expires, and a change of the setting is in force at the next sweep. | `expire`, `renew`, `purge`, `hold` | [Expiry of live vCons](@/docs/retention-and-holds.md#expiry-of-live-vcons), [Tenant administration](@/docs/tenant-administration.md#read-the-tenant-s-settings) |
| Signed and encrypted vCons kept as received (9.5) | A signed (JWS) or encrypted (JWE) vCon is stored exactly as it arrived. With `signatures.require`, a signed vCon that no trusted key signed is refused. The masked view of a signed vCon names the `alg`, `kid` and `x5t` its first signature claims. A replacement is a new version, and the older one stays until it is purged. An encrypted vCon is opened only for a tenant whose private key the operator put in `[decryption]`: the vCon inside is then checked like any other, and the ciphertext is what is stored. Without such a key it is never read, so no lawful basis or consent inside it is checked; each one stored is logged and counted, and a tenant that sets `analysis_sources`, `voice_metadata` or `url_fetch` to `require`, or a server that sets `signatures.require`, has it refused unless the tenant's setting `encrypted_vcons` is `accept`; `refuse` refuses them always. | `create`, `replace` | [Storing vCons](@/docs/storing-vcons.md), [Encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons), [Signed vCons](@/docs/configuration.md#signed-vcons), [Masked view](@/docs/http-api.md#masked-view), [Standards](@/standards.md) |
| Insights that name their source (9.2) | A tenant's setting `analysis_sources`, set to `require`, makes the server refuse to store a vCon, by create, replace or an MCP store tool, unless every `analysis` entry names its source (a `dialog` index, or in a vCon of 0.5.0 a `sessions`, `attachment` or `analysis` index) and a `vendor`. The refusal is `analysis-unsourced`, and it is recorded. Off while unset. | `create`, `replace` | [A source for each insight](@/docs/storing-vcons.md#a-source-for-each-insight), [Tenant administration](@/docs/tenant-administration.md#read-the-tenant-s-settings) |
| Signal of a voice recording, kept apart from the line (5, 9.4) | A tenant's setting `voice_metadata`, set to `require`, makes the server refuse to store a vCon, by create, replace or an MCP store tool, that has an audio `recording` dialog with no `voice_signal` holding a `codec` and a `sampling_rate_hz`. The refusal is `voice-unspecified`, and it is recorded. Opt-in and per tenant, `off` while unset. The page gives a convention for the entries, and for a speaker kept in a member of its own, apart from a party's `tel` or `sip`; the server does not check who spoke. | `create`, `replace` | [Voice signal and speaker](@/docs/voice-signal.md), [Tenant administration](@/docs/tenant-administration.md#read-the-tenant-s-settings) |
| An agent recalls only what its key allows | An AI agent reads through MCP with a key whose scopes limit it, and each read is recorded under its HTTP route's action. | `read`, `mcp` | [Connect MCP](@/docs/connect-mcp.md), [Keys and scopes](@/docs/keys-and-scopes.md) |

## What the server does not do yet

- **Consent where the rule does not reach (9.1, 9.3).** The rule covers
  `GET /vcons/{uuid}` and its masked view and reveals, since 0.7.3 the list
  and the search, and the MCP tools `vcon_get`, `vcon_list` and
  `vcon_search`, which take a `purpose` argument; the console and the
  terminal UI ask the operator for a purpose when a read is refused
  without one. The legal routes are not asked for a purpose. The roadmap plans a lawful basis
  stored with each vCon and checked at each read.
- **Who signed what (9.5).** Signature checking is off unless the operator
  turns it on, and only at storing. With `signatures.require` and a set of
  trusted keys, the server refuses a signed vCon that no trusted key signed
  ([signed vCons](@/docs/configuration.md#signed-vcons)). Without it, the
  `kid` and `x5t` the masked view shows are what the vCon claims, not what
  was proved: the masked view shows the first signature's claim only, with
  no `verified` label, because a label needs a trusted-key lookup and a
  signature check on every read. The audit log records the claim and, where
  checking is on, the outcome, at storing only. A SCITT receipt for each
  signed audit checkpoint, off by default and not one per vCon, is on the
  roadmap; today nothing issues one.
- **Expiry by default (9.1).** The paper asks that a vCon expire unless it is
  renewed. The server expires a live vCon only for a tenant that sets
  `live_retention`, which is off while unset, so a tenant that sets nothing
  keeps its live vCons for ever, as before. Retention still erases only
  versions that were deleted or replaced.
- **Checks on insights (9.2).** The server checks that an insight names its
  source only when a tenant turns the check on: `analysis_sources` is `off`
  while unset. It then checks only that each `analysis` entry has a `dialog`
  index below the number of dialogs (in a vCon of 0.5.0, or an index of
  `sessions`, `attachment` or `analysis`) and a non-empty `vendor`. It does not
  check what an insight says, nor that the dialog named is the one it came
  from, and an encrypted vCon is checked only when the operator gave its
  tenant a decryption key (`[decryption]`); without one it is not read,
  and is refused while the check is on unless the tenant's
  `encrypted_vcons` is `accept`. Nothing marks a vCon as reviewed
  by a human: the vCon draft has no field for it, so human review is still
  not done. Replacing a vCon keeps its earlier versions, which is the only
  history of an insight.
- **Voice and identity (9.4).** The server records a recording's codec and
  sampling rate only where a tenant asks: `voice_metadata` is `off` while
  unset. With `require` it checks that an audio recording has a
  `voice_signal` with a non-blank `codec` and a positive `sampling_rate_hz`.
  It does not open the audio, so it cannot tell that the file has them, and
  it does not ask for them of a video recording, of a recording with
  neither a `mediatype` nor a `mimetype` of `audio/*`, or of an encrypted
  vCon that its tenant has no decryption key for (`[decryption]`), which
  is refused while the check is on unless the tenant's `encrypted_vcons`
  is `accept`. Who spoke is a convention only: the
  page [voice signal and speaker](@/docs/voice-signal.md) says to keep a
  speaker in a member apart from a party's `tel` or `sip`, but the server
  never infers a speaker from a number, reads no speaker and checks none,
  and stores a vCon that conflates the two.
- **JLINC.** The paper names JLINC as its governance layer. The server has
  no JLINC integration, and nothing here describes JLINC's own format.

## What consent and purpose still need

What the paper asks of a consent record meets the server's parts like this:
*who* may read is a key's scopes and its tenant, *which part* is the masked
view and the reveals, *for how long* is the retention period, and *the
person's agreement and the purposes* are the [consent
record](@/docs/http-api.md#consent-records), which the server keeps beside
the vCon, keyed by its uuid, so that revoking it makes no new version. A
tenant that sets `consent_required` has each read of a vCon name its
purpose and be refused unless the record is in force, lists it, and has a
scope that allows the view; the masked view and the reveals follow the
record's scope. The audit record of such a read states the purpose it
named, so the log shows what each read was for. The MCP tool `vcon_get`
(argument `purpose`), the console and the terminal UI each state a purpose
for a tenant that requires consent, as `GET /vcons/{uuid}` does; see
[reading under consent](@/docs/http-api.md#reading-under-consent) for what
each does.
