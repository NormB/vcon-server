+++
title = "Conformance vectors"
description = "The vCons that test a reader of the vCon core draft: valid ones it must take, invalid ones it must refuse, each citing the draft's section, and how vcon-server answers each."
weight = 75

[extra]
group = "reference"
+++

The directory
[`conformance/`](https://github.com/NormB/vcon-server/tree/main/conformance)
holds vCons that test a reader of the vCon core draft, in one suite for
each draft:

- [`core-05/`](https://github.com/NormB/vcon-server/tree/main/conformance/core-05)
  tests
  [draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/),
  whose vCons say `"vcon": "0.5.0"`.
- [`core-04/`](https://github.com/NormB/vcon-server/tree/main/conformance/core-04)
  tests
  [draft-ietf-vcon-vcon-core-04](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/04/),
  whose unsigned valid vCons say `"vcon": "0.4.0"`; its signed vectors and
  all of its invalid ones have no `vcon` member, as the section below on
  versions says.

Each vector cites the section and the requirement it tests. The valid vCons
must be taken; the invalid ones must be refused. The vectors are files, and
any implementation can read them. vcon-server runs every one of both suites
against its own `POST /vcons` in CI, and the last sections of this page say
which ones it does not refuse yet.

This is the first part of the
[conformance suite](@/docs/roadmap.md#milestones) the roadmap plans for
April 2027. `core-05` is the suite of the draft vcon-server writes and
teaches. It covers what a reader checks before it stores a vCon (the three
forms, gzip, `uuid`, `created_at` and `critical`) and what core-05 added
or changed: sessions, events, the dialog, attachment and analysis rules,
`redacted_from` and `amended_from`, redacted strings, and where a signed
or an encrypted vCon carries `alg` and `enc`. `core-04` covers the first
of those for a reader of `0.4.0` vCons. Neither suite has a table of
results from other implementations yet. The `core-05` vectors are in the
repository from 0.5.0; the `core-04` vectors from 0.4.26.

vcon-server takes a vCon of either draft, so both suites stay. Five vectors
of `core-05`, named `legacy-0-4-0-` and what they hold, say
`"vcon": "0.4.0"` and use members that core-05 removed. Taking them is
vcon-server's choice, and their entries say so in `note`: a reader of
core-05 alone refuses them.

From release 0.6.0 vcon-server refuses a vCon with no `vcon` member, as
both drafts ask, unless the tenant's setting `unversioned_vcons` is
`accept` ([storing vCons](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft)).
The signed vectors of `core-04`, and the invalid ones that test another
rule, were written before that and have no `vcon` member. A signed
payload cannot be given one without signing it again, and `core-04`
publishes no private key, only the certificate of `keys/signer.pem`. So
CI runs the `core-04` suite against a tenant with `unversioned_vcons` at
`accept`, and the `core-05` suite against one with the default, `refuse`;
the `core-05` vector `vcon-missing` tests the refusal. The unsigned valid
vectors of `core-04` say `"vcon": "0.4.0"`.

## What a suite holds

- `manifest.json`: one entry for each vector, described below.
- `valid/`: the vCons a reader must take, each in a file named for its id.
- `invalid/`: the vCons a reader must refuse.
- `keys/signer.pem`: the certificate of the key that signed the signed
  vectors. It is in each signed vector's `x5c` too, where the vector has
  one, so a reader that verifies signatures can check them.
- `keys/signer.jwk`, in `core-05` only: the RSA private key that signed
  them, as a JWK. It is a test key, published so that anyone can sign a
  new vector. Never use it for anything else.
- `keys/recipient.jwk`: the RSA private key that opens the encrypted
  vectors, as a JWK. It is a test key, published so that a reader can
  decrypt those vectors. Never use it for anything else.
- `keys/recipient.pem`, in `core-05` only: the same test key in PKCS #8
  PEM, the form vcon-server's [`[decryption]`](@/docs/configuration.md#encrypted-vcons-a-tenant-s-key-opens)
  takes. Never use it for anything else.
- `vcon-server.json`: this server's own gaps, one entry for each vector it
  does not answer as the draft asks, with the reason and the work that
  closes it.

The signed vectors are signed with `RS256`. The encrypted vectors are
encrypted with `RSA-OAEP` and `A256CBC-HS512`, the algorithms the draft
recommends.

## The manifest

`manifest.json` names the draft it tests in `draft` and lists the vectors
in `vectors`. The manifest of `core-05` also has `supported_critical`: the
extension names the reader under test is set to support, for the vectors
whose `critical` lists one. Each entry of `vectors` has these members:

| Member | What it holds |
|---|---|
| `id` | The vector's name, which is also its file's name without `.vcon` |
| `file` | The file, relative to the manifest |
| `section` | The section of the draft that the vector tests |
| `level` | The requirement's keyword: `MUST`, `MUST NOT`, `SHOULD`, `SHOULD NOT` or `MAY` |
| `level_inferred` | When `true`, the section has no keyword for this rule; `level` is inferred from what the section says |
| `requirement` | The requirement, quoted or summarized from the section |
| `media_type` | The `Content-Type` to send the vector with; when it is absent, send none |
| `gzip` | When `true`, gzip the file before sending it |
| `expect` | `accept` or `refuse` |
| `form` | For a vector to accept: `unsigned`, `signed` or `encrypted` |
| `problem` | For a vector to refuse: the problem type vcon-server answers with |
| `rule` | For a vector that breaks a rule of its draft: the rule's id, which vcon-server answers in the problem's `rule` |
| `jose_defect` | When `true`, the vector breaks a rule of JWS or JWE itself, so a JOSE library refuses it too |
| `note` | What a reader may do otherwise and still conform, or how the vector reads the draft |

A `problem` names one of vcon-server's
[problem types](@/problems/_index.md). Another
implementation maps them to its own errors. A vector to refuse with no
`problem` is one that vcon-server does not refuse yet. A `rule` is the id
of a rule of the [vcon library](@/docs/library.md): the section of the
draft that states it, and a word, such as `4.3.8-button`.

A `section` has at most three numbers. Core-05 has subsections one level
deeper, such as the Redacted_from Object under `redacted_from`. A vector
that tests one cites the section above it, and its `requirement` starts
with the subsection's title.

## The core-05 vectors

Expected is `stored` for a vector to accept. For a vector to refuse, it is
`refused` and the problem type. A level marked inferred has no keyword in
its section.

| Vector | Section | Level | Expected |
|---|---|---|---|
| `unsigned-version-0-5-0` | 4.1.1 | MUST | stored |
| `unsigned-parties` | 4.1.2 | MUST | stored |
| `unsigned-created-at` | 4.1.5 | MUST | stored |
| `unsigned-date-forms` | 2.2 | MUST | stored |
| `unsigned-critical-empty` | 4.1.4 | MUST (inferred) | stored |
| `unsigned-critical-supported` | 4.1.4 | MUST | stored |
| `unsigned-extension-not-critical` | 4.1.3 | MUST | stored |
| `unsigned-extension-type-not-critical` | 2.5 | SHOULD | stored |
| `unsigned-extension-encoding` | 2.3.2 | MUST | stored |
| `unsigned-analysis-only` | 6.4 | SHOULD (inferred) | stored |
| `unsigned-sessions-only` | 6.4 | SHOULD (inferred) | stored |
| `unsigned-events-only` | 4.1.10 | MUST | stored |
| `unsigned-gzip-media-type` | 7.2 | SHOULD | stored |
| `unsigned-gzip-magic` | 6.4 | SHOULD (inferred) | stored |
| `unsigned-dialog-with-session` | 4.1.10 | MUST | stored |
| `unsigned-session-tree` | 4.2.8 | MUST | stored |
| `unsigned-empty-dialog` | 4.5.1 | MUST | stored |
| `unsigned-dialog-inline-recording` | 2.3 | MUST | stored |
| `unsigned-dialog-external` | 2.4 | MUST | stored |
| `unsigned-content-hash-array` | 2.4.2 | MAY (inferred) | stored |
| `unsigned-inline-content-hash` | 2.4.2 | MAY (inferred) | stored |
| `unsigned-dialog-incomplete` | 4.5.8 | MUST | stored |
| `unsigned-party-did` | 4.4.6 | MUST | stored |
| `unsigned-events-party-and-key` | 4.3.1 | MUST | stored |
| `unsigned-events-transfer` | 4.3.1 | MUST | stored |
| `unsigned-event-channel-contributors` | 4.3.1 | MUST | stored |
| `unsigned-events-out-of-order` | 4.1.12 | MAY | stored |
| `unsigned-redacted-from` | 4.1.8 | SHOULD | stored |
| `unsigned-redacted-from-type-only` | 4.1.8 | MAY (inferred) | stored |
| `unsigned-redacted-from-url` | 4.1.8 | MUST | stored |
| `unsigned-amended-from` | 4.1.9 | SHOULD | stored |
| `unsigned-amended-from-url` | 4.1.9 | MUST | stored |
| `unsigned-redacted-strings` | 4.1.16 | MUST | stored |
| `unsigned-redacted-ref-literal` | 4.1.16 | MUST | stored |
| `unsigned-redacted-ref-inside-string` | 4.1.16 | MUST | stored |
| `unsigned-redacted-string-other-type` | 4.8.2 | MAY | stored |
| `unsigned-redacted-segments` | 4.5.12 | SHOULD | stored |
| `unsigned-attachment-by-session` | 4.6.4 | MUST | stored |
| `unsigned-attachment-by-dialog` | 4.6.4 | MUST | stored |
| `unsigned-analysis-of-sessions-and-analysis` | 4.7.2 | SHOULD | stored |
| `signed` | 6.2 | MUST | stored |
| `signed-gzip-payload` | 6.2 | MUST | stored |
| `signed-again` | 6.2.3 | MAY (inferred) | stored |
| `signed-alg-protected` | 6.2.2 | SHOULD | stored |
| `signed-alg-in-header` | 6.2.2 | MUST | stored |
| `signed-no-protected` | 6.2.1 | MUST | stored |
| `signed-x5u` | 6.2.2 | MUST | stored |
| `signed-two-signatures` | 6.2 | MAY (inferred) | stored |
| `signed-vcon-with-sessions` | 6.2 | MUST | stored |
| `encrypted` | 6.3 | MUST | stored |
| `encrypted-protected-alg-enc` | 6.3 | MUST | stored |
| `encrypted-recipient-without-header` | 6.3.2 | MAY (inferred) | stored |
| `encrypted-uuid-without-hyphens` | 6.3.1 | MAY (inferred) | stored |
| `encrypted-uuid-upper-case` | 6.3.1 | MAY (inferred) | stored |
| `legacy-0-4-0-party-history` | 4.1.1 | MAY (inferred) | stored |
| `legacy-0-4-0-transfer` | 4.1.1 | MAY (inferred) | stored |
| `legacy-0-4-0-recording-set` | 4.1.1 | MAY (inferred) | stored |
| `legacy-0-4-0-redacted` | 4.1.1 | MAY (inferred) | stored |
| `legacy-0-4-0-amended` | 4.1.1 | MAY (inferred) | stored |
| `missing-uuid` | 4.1.2 | MUST | refused, `missing-uuid` |
| `uuid-not-text-form` | 4.1.2 | MUST (inferred) | refused, `bad-uuid` |
| `uuid-not-a-string` | 4.1.2 | MUST | refused, `bad-uuid` |
| `missing-created-at` | 4.1.5 | MUST | refused, `missing-created-at` |
| `critical-unsupported` | 4.1.4 | MUST | refused, `unsupported-extension` |
| `critical-not-names` | 4.1.4 | MUST | refused, `bad-critical` |
| `no-form` | 6.4 | SHOULD | refused, `no-form` |
| `signed-and-encrypted` | 6.4 | SHOULD (inferred) | refused, `ambiguous-form` |
| `not-an-object` | 3 | MUST (inferred) | refused, `not-json` |
| `not-json` | 3 | MUST (inferred) | refused, `not-json` |
| `duplicate-member` | 3 | SHOULD (inferred) | refused, `duplicate-member` |
| `gzip-media-type-not-gzip` | 7.2 | MUST (inferred) | refused, `bad-gzip` |
| `signed-payload-not-a-vcon` | 6.2 | MUST | refused, `bad-payload` |
| `signed-header-uuid-mismatch` | 6.2.2 | SHOULD | refused, `uuid-mismatch` |
| `signed-vcon-missing-created-at` | 4.1.5 | MUST | refused, `missing-created-at` |
| `encrypted-without-uuid` | 6.3.1 | SHOULD | refused, `missing-uuid` |
| `encrypted-uuid-not-a-uuid` | 6.3.1 | SHOULD (inferred) | refused, `bad-uuid` |
| `created-at-not-a-date` | 2.2 | MUST | refused, `bad-date` |
| `updated-at-not-a-date` | 2.2 | MUST | refused, `bad-date` |
| `version-not-0-5-0` | 4.1.1 | MUST | refused, `bad-version` |
| `critical-not-in-extensions` | 4.1.3 | MUST | refused, `bad-extensions` |
| `redacted-from-and-amended-from` | 4.1.8 | MUST (inferred) | refused, `bad-prior-version` |
| `redacted-from-url-without-content-hash` | 4.1.8 | MUST | refused, `bad-prior-version` |
| `amended-from-url-without-content-hash` | 4.1.9 | MUST | refused, `bad-prior-version` |
| `party-did-not-a-did` | 4.4.6 | MUST | refused, `bad-party` |
| `dialog-without-session` | 4.1.10 | MUST | refused, `missing-session` |
| `events-without-session` | 4.1.10 | MUST | refused, `missing-session` |
| `session-reference-without-session` | 4.2.8 | MUST | refused, `bad-session` |
| `signed-vcon-dialog-without-session` | 4.1.10 | MUST | refused, `missing-session` |
| `event-without-time` | 4.3.2 | MUST | refused, `bad-event` |
| `event-without-type` | 4.3.1 | MUST | refused, `bad-event` |
| `event-join-without-party` | 4.3.4 | MUST | refused, `bad-event` |
| `event-join-without-sessions` | 4.3.3 | MUST | refused, `bad-event` |
| `event-join-with-button` | 4.3.8 | MUST NOT | refused, `bad-event` |
| `event-keydown-without-button` | 4.3.8 | MUST | refused, `bad-event` |
| `event-join-with-channel` | 4.3.6 | MUST NOT | refused, `bad-event` |
| `event-join-with-contributors` | 4.3.7 | MUST NOT | refused, `bad-event` |
| `event-transfer-sessions-array` | 4.3.3 | MUST | refused, `bad-event` |
| `event-transfer-without-transferee` | 4.3.9 | MUST | refused, `bad-event` |
| `event-transfer-without-transfer-target` | 4.3.10 | MUST | refused, `bad-event` |
| `event-consultation-start-without-consultation` | 4.3.11 | MUST | refused, `bad-event` |
| `event-blind-transfer-with-consultation` | 4.3.11 | MUST NOT | refused, `bad-event` |
| `event-blind-transfer-without-target-session` | 4.3.1 | MUST | refused, `bad-event` |
| `event-consultation-start-with-target-session` | 4.3.1 | MUST NOT | refused, `bad-event` |
| `event-channel-contributors-with-party` | 4.3.4 | MUST NOT | refused, `bad-event` |
| `event-channel-contributors-with-sessions` | 4.3.3 | MUST NOT | refused, `bad-event` |
| `event-channel-contributors-without-dialog` | 4.3.5 | MUST | refused, `bad-event` |
| `event-channel-contributors-on-text-dialog` | 4.3.5 | MUST | refused, `bad-event` |
| `event-channel-contributors-without-channel` | 4.3.6 | MUST | refused, `bad-event` |
| `event-channel-contributors-channel-out-of-range` | 4.3.6 | MUST | refused, `bad-event` |
| `event-channel-contributors-channel-on-single-channel` | 4.3.6 | MUST | refused, `bad-event` |
| `dialog-without-type` | 4.5.1 | MUST | refused, `bad-dialog` |
| `dialog-incomplete-without-disposition` | 4.5.8 | MUST | refused, `bad-dialog` |
| `dialog-incomplete-with-mediatype` | 4.5.5 | MUST NOT | refused, `bad-dialog` |
| `dialog-incomplete-with-filename` | 4.5.6 | MUST NOT | refused, `bad-dialog` |
| `dialog-incomplete-with-message-id` | 4.5.11 | MUST NOT | refused, `bad-dialog` |
| `dialog-incomplete-with-body` | 4.5.7 | MUST NOT | refused, `bad-dialog` |
| `dialog-inline-without-encoding` | 2.3.2 | MUST | refused, `bad-content` |
| `dialog-inline-without-mediatype` | 4.5.5 | MUST | refused, `bad-dialog` |
| `dialog-url-without-content-hash` | 2.4 | MUST | refused, `bad-content` |
| `dialog-url-not-https` | 2.4.1 | MUST | refused, `bad-content` |
| `inline-content-hash-mismatch` | 2.4.2 | MUST (inferred) | refused, `bad-content` |
| `content-hash-uppercase-algorithm` | 2.2 | MUST | refused, `bad-content` |
| `content-hash-without-hyphen` | 2.2 | MUST | refused, `bad-content` |
| `mediatype-not-type-subtype` | 2.2 | MUST | refused, `bad-mediatype` |
| `attachment-without-party` | 4.6.3 | MUST | refused, `bad-attachment` |
| `attachment-without-dialog-or-session` | 4.6.4 | MUST | refused, `bad-attachment` |
| `attachment-inline-without-mediatype` | 4.6.6 | MUST | refused, `bad-attachment` |
| `analysis-references-itself` | 4.7.5 | MUST NOT | refused, `bad-analysis` |
| `dialog-not-an-array` | 4.1.13 | MUST (inferred) | refused, `bad-member-type` |
| `dialog-party-out-of-range` | 4.5.4 | MUST (inferred) | refused, `bad-index` |
| `dialog-type-transfer` | 4.5.1 | MUST | refused, `not-in-version` |
| `redacted-string-ref-zero` | 4.8.1 | MUST (inferred) | refused, `bad-redacted-string` |
| `redacted-string-ref-too-large` | 4.8.1 | MUST (inferred) | refused, `bad-redacted-string` |
| `redacted-string-without-ref` | 4.8.1 | MUST | refused, `bad-redacted-string` |
| `redacted-strings-not-an-array` | 4.1.16 | MUST (inferred) | refused, `bad-redacted-string` |
| `redacted-string-ref-not-a-number` | 4.8.1 | MUST | refused, `bad-redacted-string` |
| `redacted-string-ref-twice` | 4.1.16 | MUST (inferred) | refused, `bad-redacted-string` |
| `redacted-string-type-not-a-string` | 4.8.2 | MUST (inferred) | refused, `bad-redacted-string` |
| `redacted-segment-without-end` | 4.5.12 | MUST | refused, `bad-dialog` |
| `redacted-segment-party-out-of-range` | 4.5.12 | MUST (inferred) | refused, `bad-index` |
| `signed-alg-none` | 6.2.2 | MUST NOT | refused, `alg-none` |
| `signed-without-alg` | 6.2.2 | MUST | refused, `missing-algorithm` |
| `signed-alg-in-both-headers` | 6.2.2 | MUST NOT | refused, `repeated-header-parameter` |
| `signed-without-chain` | 6.2.2 | MUST | refused, `missing-chain` |
| `signed-x5u-not-https` | 6.2.2 | MUST | refused, `bad-chain` |
| `signed-signature-without-header` | 6.2.1 | MUST | refused, `bad-jws` |
| `signed-signature-without-signature` | 6.2.1 | MUST | refused, `bad-jws` |
| `signed-empty-protected-present` | 6.2.1 | MUST | refused, `bad-jws` |
| `encrypted-without-enc` | 6.3 | MUST | refused, `missing-algorithm` |
| `encrypted-without-alg` | 6.3 | MUST | refused, `missing-algorithm` |
| `encrypted-enc-in-two-places` | 6.3 | MUST NOT | refused, `repeated-header-parameter` |
| `encrypted-inner-uuid-differs` | 6.3.1 | MUST (inferred) | refused, `uuid-mismatch` |
| `encrypted-inner-unsigned` | 6.3 | MUST | refused, `bad-jwe` |
| `encrypted-inner-breaks-rule` | 4.5.4 | MUST (inferred) | refused, `bad-index` |
| `encrypted-tag-changed` | 6.3 | MUST | refused, `undecryptable` |
| `unsigned-member-of-an-extension` | 4.1.3 | MUST | stored |
| `unsigned-consultation-placeholder-incomplete` | 4.5 | MUST | stored |
| `unsigned-consultation-placeholder-recording` | 4.5 | MUST | stored |
| `unsigned-should-only` | 4.2.1 | SHOULD | stored |
| `vcon-missing` | 4.1.1 | MUST | refused, `bad-version` |
| `member-not-listed` | 4.1.3 | MUST | refused, `bad-extensions` |
| `member-not-listed-in-a-dialog` | 4.1.3 | MUST | refused, `bad-extensions` |
| `member-name-not-snake-case` | 2.5 | MUST | refused, `bad-extensions` |
| `member-name-a-defined-name-but-for-case` | 7.3.1 | MUST | refused, `bad-extensions` |
| `extension-name-not-a-token` | 7.4.1 | MUST | refused, `bad-extensions` |
| `extension-names-same-but-for-case` | 7.4.1 | MUST | refused, `bad-extensions` |
| `consultation-placeholder-text` | 4.5 | MUST | refused, `bad-dialog` |
| `attachment-without-start` | 4.6.2 | MUST | refused, `bad-attachment` |
| `analysis-without-type` | 4.7.1 | MUST | refused, `bad-analysis` |
| `unsigned-recording-wav-two-channels` | 4.5.4 | MUST | stored |
| `recording-wav-two-channels-one-entry` | 4.5.4 | MUST | refused, `bad-dialog` |
| `unsigned-recording-flac-two-channels` | 4.5.4 | MUST | stored |
| `recording-flac-two-channels-one-entry` | 4.5.4 | MUST | refused, `bad-dialog` |
| `unsigned-recording-opus-two-channels` | 4.5.4 | MUST | stored |
| `recording-opus-two-channels-one-entry` | 4.5.4 | MUST | refused, `bad-dialog` |
| `unsigned-recording-mp3-two-channels` | 4.5.4 | MUST | stored |
| `recording-mp3-two-channels-one-entry` | 4.5.4 | MUST | refused, `bad-dialog` |

Six vectors this suite refuses have the level SHOULD. Four of them,
`no-form`, `signed-header-uuid-mismatch`, `encrypted-without-uuid` and
`encrypted-uuid-not-a-uuid`, are refused by this suite's choice, and their
entries say so in `note`: a reader that takes them still conforms. vcon-server refuses an encrypted vCon with no
unprotected `uuid`, or one that is not a uuid, which it cannot file, and a
header `uuid` that differs from the vCon's. It refuses `no-form` too: a
`uuid` alone marks no form. The other two have no `note`:
`signed-and-encrypted` has the members of two forms, where a vCon is in
one, and `duplicate-member` names a member twice, which RFC 8259 leaves a
reader unable to read the same way as another.

Two vectors are taken by this suite's choice: `encrypted-uuid-without-hyphens`
and `encrypted-uuid-upper-case` write the unprotected `uuid` of an encrypted
vCon without its hyphens and in upper case. The draft says a String and no
more; vcon-server files both under the lower-case hyphenated uuid, as
[encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons) says.

Where core-05 can be read in two ways, a vector takes the stricter one and
its `note` says which:

- `unsigned-redacted-ref-inside-string` has a reference in the middle of a
  string value. The draft's regular expression ends with `$`, while its
  prose says a reference is any substring; the `$` is taken for the end of
  the digits. `unsigned-redacted-strings` ends each string value with its
  reference, so it is one under either reading.
- `redacted-string-ref-twice` gives two entries one `ref`. The draft says
  a `ref` uniquely identifies its substring, and does not say what a
  reader does with two.
- `inline-content-hash-mismatch` has a `content_hash` beside an inline
  `body` and no `url`, and the hash is of other bytes. The draft defines
  the hash for a file at a `url` and is silent on one beside a body; a hash
  that is there is taken to be of the body. No vector asks a reader to
  fetch a `url` and compare.
- `event-blind-transfer-without-target-session` and
  `event-consultation-start-with-target-session` follow Table 3. The
  section on `target_session` ends in the middle of its sentence.
- `signed-empty-protected-present` has a `protected` member that encodes
  an empty object, which the draft says MUST be absent.
- `dialog-type-transfer` says `"vcon": "0.5.0"` and has the `transfer`
  dialog of core-04, which core-05 replaced with transfer events. The
  draft does not say what a reader does with a removed type.

## The core-04 vectors

| Vector | Section | Level | Expected |
|---|---|---|---|
| `unsigned-parties` | 4.1.2 | MUST | stored |
| `unsigned-created-at` | 4.1.5 | MUST | stored |
| `unsigned-dialog-only` | 5.4 | SHOULD | stored |
| `unsigned-analysis-only` | 5.4 | SHOULD | stored |
| `unsigned-attachments-only` | 5.4 | SHOULD | stored |
| `unsigned-gzip-media-type` | 6.2 | SHOULD | stored |
| `unsigned-gzip-magic` | 5.4 | SHOULD | stored |
| `unsigned-critical-empty` | 4.1.4 | MUST | stored |
| `unsigned-extension-not-critical` | 4.1.3 | SHOULD | stored |
| `signed` | 5.2 | MUST | stored |
| `signed-gzip-payload` | 5.2 | MUST | stored |
| `signed-again` | 5.2.3 | MAY (inferred) | stored |
| `encrypted` | 5.3 | MUST | stored |
| `missing-uuid` | 4.1.2 | MUST | refused, `missing-uuid` |
| `uuid-not-text-form` | 4.1.2 | MUST | refused, `bad-uuid` |
| `uuid-not-a-string` | 4.1.2 | MUST | refused, `bad-uuid` |
| `missing-created-at` | 4.1.5 | MUST | refused, `missing-created-at` |
| `critical-unsupported` | 4.1.4 | MUST | refused, `unsupported-extension` |
| `critical-not-names` | 4.1.4 | MUST | refused, `bad-critical` |
| `no-form` | 5.4 | SHOULD | refused, `no-form` |
| `signed-and-encrypted` | 5.4 | SHOULD | refused, `ambiguous-form` |
| `not-an-object` | 3 | MUST (inferred) | refused, `not-json` |
| `not-json` | 3 | MUST (inferred) | refused, `not-json` |
| `duplicate-member` | 3 | SHOULD (inferred) | refused, `duplicate-member` |
| `gzip-media-type-not-gzip` | 6.2 | MUST (inferred) | refused, `bad-gzip` |
| `signed-payload-not-a-vcon` | 5.2 | MUST | refused, `bad-payload` |
| `signed-header-uuid-mismatch` | 5.2.2 | SHOULD | refused, `uuid-mismatch` |
| `signed-vcon-missing-created-at` | 4.1.5 | MUST | refused, `missing-created-at` |
| `encrypted-without-uuid` | 5.3.1 | SHOULD | refused, `missing-uuid` |
| `created-at-not-a-date` | 2.2 | MUST | refused, `bad-date` |
| `signed-without-chain` | 5.2.2 | MUST | refused, `missing-chain` |

Five vectors this suite refuses have the level SHOULD. Three,
`no-form`, `signed-header-uuid-mismatch` and `encrypted-without-uuid`, are
refused by the same choice as in `core-05`, and their entries say so in
`note`; `signed-and-encrypted` and `duplicate-member` are refused as in
`core-05`, with no `note`.

## Run the vectors against vcon-server

A test sends each vector of each suite to `POST /vcons` of a server, as its
entry says. The server supports the extensions the suite's
`supported_critical` names, and for `core-04` its tenant takes a vCon
with no `vcon` member, as said above. For `core-05` the tenant has the
suite's private key in [`[decryption]`](@/docs/storing-vcons.md#encrypted-vcons).
A tenant without it stores four vectors that are invalid inside their
encryption, since the server cannot read them:
`encrypted-inner-uuid-differs`, `encrypted-inner-unsigned`,
`encrypted-inner-breaks-rule` and `encrypted-tag-changed`. A vector to accept must be stored
(201). A vector to refuse must be refused 422 with the entry's problem
type, and
with the entry's `rule` when it has one. The one
exception is a vector listed in the suite's `vcon-server.json`, which must
still be stored. A gap therefore cannot be closed without the list
changing, and a new refusal cannot go unnoticed. A second test reads each
vector to accept with the `vcon` library and checks its form and gzip
against the entry. From a clone:

```sh
cargo test -p vcon-server --lib conformance_routes
```

CI runs both tests on every pull request. A third test,
`crates/vcon-server/tests/conformance_page.rs`, checks that every file has
an entry and every entry has its file, and that the tables on this page are
the same as each manifest and each `vcon-server.json`.

CI also checks the signed and the encrypted vectors with jwcrypto, a JOSE
library that shares no code with vcon-server. It verifies each signature
with `keys/signer.pem` and opens each encrypted vector with
`keys/recipient.jwk`. It must refuse each vector whose entry says
`jose_defect`. With the Python packages of `scripts/jose-requirements.txt`
installed:

```sh
python3 scripts/conformance_jose.py run
```

## Run them against another implementation

Read a suite's `manifest.json`. Set your implementation to support the
extensions in `supported_critical`. For each entry, send or pass the file's
bytes, gzipped when `gzip` is `true`, with `media_type` when it is present.
Then compare what your implementation does with `expect`. The draft does
not define error codes. Compare a refusal with `problem` only if your
implementation names its errors the same way.

## The work that closes the gaps

Each suite's `vcon-server.json` lists the vectors vcon-server stores
although the draft says they are invalid, and names for each the piece of
work that makes the server refuse it. Both lists are empty: the server,
with the key above, refuses every invalid vector of both suites.

| Work | What it adds |
|---|---|

A piece of work changes which vCons the server takes: a producer that
sends such a vCon is answered 422 from the release that has the work. When
it lands, its vectors leave the list and gain a `problem`.

## What vcon-server does not check yet of core-05

Nothing in the suite: with the suite's key in `[decryption]`, the server
refuses every invalid vector of core-05,
and the table has no row.

| Vector | Section | Closed by | Why it is stored |
|---|---|---|---|

## What vcon-server does not check yet of core-04

Nothing in the suite: the server refuses every invalid vector of core-04,
and the table has no row.

| Vector | Section | Closed by | Why it is stored |
|---|---|---|---|
