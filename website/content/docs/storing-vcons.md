+++
title = "Storing vCons"
description = "What vcon-server accepts, what it checks, how versions, deletes and replaces work, and what it never does to a vCon."
weight = 51

[extra]
group = "concepts"
recording_law = true
+++

## What is accepted

A [vCon](@/docs/glossary.md#vcon) is sent as one of three forms, as the IETF vCon draft defines them:

- **unsigned:** a JSON object with `uuid`, `created_at` and at least one of
  `parties`, `dialog`, `analysis`, `attachments`, `sessions` and `events`;
- **signed:** a JWS in general JSON serialization whose payload is the vCon,
  itself possibly signed again;
- **encrypted:** a JWE in general JSON serialization.

The members and headers of a signed or [encrypted vCon](@/docs/glossary.md#encrypted-vcon) are checked too; see
[the members and headers of a signed or encrypted vCon](#the-members-and-headers-of-a-signed-or-encrypted-vcon).

Each may be gzipped. The request's `Content-Type` is `application/vcon`,
`application/vcon+gzip` or `application/json` (any case, any parameters), or
absent; anything else is refused with
[`unsupported-media-type`](@/problems/unsupported-media-type.md). A body is
treated as gzip when its media type says so or it starts with the gzip magic
number.

## What is checked

The checks are in the `vcon` crate, which reads a body without changing
it. In order:

1. Gzip, if any, inflates cleanly ([`bad-gzip`](@/problems/bad-gzip.md)) and
   within `limits.inflated` ([`too-large`](@/problems/too-large.md)). Every
   gzip layer, nested signed payloads included, shares that one limit.
2. The body is one JSON object ([`not-json`](@/problems/not-json.md)) in which
   no object repeats a member name ([`duplicate-member`](@/problems/duplicate-member.md))
   and no more arrays and objects are open at once than the
   [fixed limit](@/docs/configuration.md#fixed-limits) ([`too-deep`](@/problems/too-deep.md)).
   Before that, since 0.7.4: its values take at most 64 MiB of memory
   ([`too-large`](@/problems/too-large.md)).
   Parsers disagree on which duplicate wins, so a vCon with one could mean
   different things to different readers.
3. The form is clear: the members of one of the three forms
   ([`no-form`](@/problems/no-form.md)) and of no other
   ([`ambiguous-form`](@/problems/ambiguous-form.md)). `uuid` alone marks
   no form.
4. The vCon is found: an unsigned one is the body; a signed one is inside
   the payload ([`bad-payload`](@/problems/bad-payload.md)) of at most the
   [fixed number](@/docs/configuration.md#fixed-limits) of signed layers
   ([`too-deep`](@/problems/too-deep.md)). The signatures of each signed
   layer are checked before its payload is read, and the members of an
   encrypted vCon before its uuid, as
   [a later section](#the-members-and-headers-of-a-signed-or-encrypted-vcon)
   says. An encrypted vCon cannot be read: only those members and the uuid
   in its unprotected header are checked.
5. The vCon keeps every rule of the draft it is written to, as
   [the next section](#the-rules-of-the-vcon-s-draft) says. Among them:
   `uuid` is there, in RFC 9562 text form
   ([`missing-uuid`](@/problems/missing-uuid.md), [`bad-uuid`](@/problems/bad-uuid.md)),
   `created_at` is there ([`missing-created-at`](@/problems/missing-created-at.md)),
   and `critical` (or `must_support`) is a list of names
   ([`bad-critical`](@/problems/bad-critical.md)), each one supported
   ([`unsupported-extension`](@/problems/unsupported-extension.md)).
6. Every uuid a signature header names is the vCon's
   ([`uuid-mismatch`](@/problems/uuid-mismatch.md)).

### The rules of the vCon's draft

This section describes release 0.6.0. Release 0.5.0 takes a vCon with no
`vcon` member, does not check the members no draft defines, and returns no
warnings. Release 0.4.27 checks the form, `uuid`, `created_at` and
`critical` only, and stores a vCon that breaks any other rule.

A vCon names the version of the syntax it is written in, in its `vcon`
member, and is held to every MUST of that version's draft:

| `vcon` | Held to |
|---|---|
| `"0.5.0"` | [draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/) |
| `"0.4.0"` | [draft-ietf-vcon-vcon-core-04](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/04/) |
| absent | refused, [`bad-version`](@/problems/bad-version.md), rule `4.1.1-present`: the member has no "(optional)" mark in either draft. A tenant whose setting [`unversioned_vcons`](@/docs/tenant-administration.md#read-the-tenant-s-settings) is `accept` stores it when it keeps the rules of one of the two, with a warning |
| anything else | refused, [`bad-version`](@/problems/bad-version.md) |

The same holds for create, replace and the MCP tools `vcon_store` and
`vcon_replace`, and for the vCon inside a signed one. A vCon already
stored is never checked again: it is read, exported and erased as it was
stored.

A vCon that breaks a rule is refused 422, and the answer names the rule,
its draft and the place:

```json
{
  "type": "https://vcon-server.com/problems/missing-session",
  "title": "A dialog or an event has no session",
  "status": 422,
  "rule": "4.1.10-session-must",
  "draft": "draft-ietf-vcon-vcon-core-05",
  "pointer": "/sessions",
  "detail": "sessions holds a Session Object when dialog or events holds an object. Stricter reading: an empty Dialog Object counts."
}
```

`rule` is the section of the draft that states the rule, and a word. The
problem type says what kind of rule it is:

| Problem type | What is wrong |
|---|---|
| [`bad-version`](@/problems/bad-version.md) | `vcon` is missing, or is neither `"0.4.0"` nor `"0.5.0"` |
| [`bad-date`](@/problems/bad-date.md) | A date is not an RFC 3339 date and time |
| [`bad-extensions`](@/problems/bad-extensions.md) | `extensions` does not list what the vCon uses, a member no draft defines has a name the draft's naming rules do not allow, or a name in `extensions` or `critical` is not a token |
| [`bad-member-type`](@/problems/bad-member-type.md) | A member is not of the JSON type its draft gives it |
| [`bad-prior-version`](@/problems/bad-prior-version.md) | `redacted_from` or `amended_from` is not well formed |
| [`not-in-version`](@/problems/not-in-version.md) | A member or a type is one the vCon's version does not have |
| [`missing-session`](@/problems/missing-session.md) | A dialog or an event is there and no session is |
| [`bad-index`](@/problems/bad-index.md) | An index names no element of its array |
| [`bad-session`](@/problems/bad-session.md) | A session or a session reference is not well formed |
| [`bad-event`](@/problems/bad-event.md) | An event lacks a member of its type, or has one of another |
| [`bad-party`](@/problems/bad-party.md) | A member of a party is not well formed |
| [`bad-dialog`](@/problems/bad-dialog.md) | A dialog is not well formed |
| [`bad-attachment`](@/problems/bad-attachment.md) | An attachment is not well formed |
| [`bad-analysis`](@/problems/bad-analysis.md) | An analysis is not well formed |
| [`bad-content`](@/problems/bad-content.md) | Inline or external content is not well formed |
| [`bad-mediatype`](@/problems/bad-mediatype.md) | A `mediatype` is not a type and a subtype |
| [`bad-redacted-string`](@/problems/bad-redacted-string.md) | `redacted_strings` is not a list of entries, each with a `ref` of its own from 1 to 99999 |

The rules, and the places where a draft can be read in two ways and the
stricter reading is taken, are listed with
[the vcon library](@/docs/library.md#the-rules-of-each-draft). A
`content_hash` beside a `body`, with no `url`, is compared with the body:
with its decoded bytes under `base64url`, with its text under `none`,
for SHA-512, SHA-384 and SHA-256, and a hash that differs is refused with
[`bad-content`](@/problems/bad-content.md). A body under `json`, and a hash
of another algorithm, are not compared: the draft names no bytes for a JSON
value. The file at a `url` is fetched only for a [tenant](@/docs/glossary.md#tenant) whose
`url_fetch` is `require` ([files at a url](#files-at-a-url)); otherwise
its `content_hash` is checked for its form only, and so is one beside
both a `url` and a `body`, which is the hash of the file at the URL.

A recording whose `body`, under `base64url`, is a WAV (RIFF, RF64 or
BW64), FLAC, Ogg Opus, Ogg Vorbis or MP3 file has its channels counted
from the file's header, and one of two channels or more needs a `parties`
array of one entry per channel, as section 4.5.4 asks with MUST (4.3.4
of draft -04): rule `4.5.4-channels`, refused with
[`bad-dialog`](@/problems/bad-dialog.md). Only the header is decoded,
never the audio. A recording of one channel whose `parties` has the form
of several (an array that holds an array or `null`) gets the warning
`4.5.4-should-single-channel`, and a recording in another format, whose
channels the server cannot count, the warning `4.5.4-channels-unread`
(`4.3.4-channels-unread` in a 0.4.0 vCon): vcon-server's note, not a
statement of the draft. The
[conformance vectors](@/docs/conformance.md) list the vCons that test each
rule, and the ones still stored.

### A vCon of call data alone

A vCon need not hold what was said. When someone did not agree to a recording,
another legal basis can still cover who called whom, when, for how long and how
it ended. Such a vCon is stored, listed, searched by number, read, masked,
erased and exported like any other. In a vCon of 0.5.0 the call is a session
with no dialog:

```json
{
  "vcon": "0.5.0",
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc55",
  "created_at": "2026-12-01T12:00:00Z",
  "parties": [{"tel": "+15555550100"}, {"tel": "+15555550101"}],
  "sessions": [{"start": "2026-12-01T12:00:00Z", "duration": 61,
                "parties": [0, 1], "originator": 0}]
}
```

The outcome of a call that did not go through is a dialog of the type
`incomplete`, with a `disposition` such as `no-answer` or `busy`.

### Members no draft defines

A 0.5.0 vCon may carry a member that no draft defines, at any level: an
extension's (sections 2.5 and 4.1.3). Then `extensions` must list the
extension. Which extension defines a member cannot be told from the vCon,
so the server asks that `extensions` lists one name at least, rule
`4.1.3-members`; the answer's `pointer` names the object that holds the
member, never the member's own name. The name itself must have no
upper-case letter, rule `2.5-member-name`: the draft asks for snake case
"as opposed to camel case", so `xNote` is refused and so is `Name` beside
`name`. A hyphen is taken, since the draft's own example of a tool call
(section 4.1.16) has `input-params`. Each name in `extensions` and `critical` is a token of
RFC 9110, and no two names in `extensions` are the same but for case, rule
`4.1.3-names`. Each is refused with
[`bad-extensions`](@/problems/bad-extensions.md).

A tenant whose producers write members of their own without listing them
sets [`unlisted_members`](@/docs/tenant-administration.md#read-the-tenant-s-settings) to
`accept`: such a vCon is then stored with a warning for each of the two
member rules. The value of a member the draft gives no structure, such as
a `body` under `json` or a `civicaddress`, is content, and is not read for
member names. A 0.4.0 vCon is held to draft -04, which asks for
`extensions` with SHOULD only.

### Warnings

What the draft asks with SHOULD or SHOULD NOT is checked too, as far as the
vCon alone shows it, and is never a refusal. `POST /vcons` and
`PUT /vcons/{uuid}` answer, beside their status and headers, with a JSON
body of the warnings, and the MCP tools `vcon_store` and `vcon_replace`
with a `warnings` member, when the vCon has any:

```json
{
  "warnings": [
    {
      "rule": "4.2.1-should-start",
      "draft": "draft-ietf-vcon-vcon-core-05",
      "pointer": "/sessions/0/start",
      "detail": "A session's start SHOULD be present."
    }
  ]
}
```

Each names the first place the vCon leaves the advice out. A vCon that
follows all of it gets the answer it got before warnings were checked:
no body, and no `warnings` member in the tools' results. Checked, for a
0.5.0 vCon:

| `rule` | What the draft asks |
|---|---|
| `4-should-content` | one of `parties`, `dialog`, `analysis`, `attachments` |
| `4.1.2-should-v8` | a version 8 `uuid` |
| `4.1.8-should-uuid`, `4.1.9-should-uuid` | `uuid` in `redacted_from` and `amended_from` |
| `4.2.1-should-start`, `4.2.3-should-parties` | a session's `start` and `parties` |
| `4.2.7-should-dialog` | every dialog in the `dialog` of a session |
| `4.3.1-should-roles` | a Session Object of its own for each role of a transfer |
| `4.3.1-should-time` | a `channel-contributors` event's `time` within its dialog's `start` and `duration` |
| `4.3.1-should-not-dialog` | no `dialog` in a party, key or transfer event |
| `4.4.1-should-tel` | a party's `tel` a TEL URL (RFC 3966) |
| `4.4.7-should-validation` | `validation` beside `name` |
| `4.4.11-should-type` | a party's `type` `person`, `bot` or `organization` |
| `4.5.2-should-start`, `4.5.4-should-parties` | a dialog's `start`, and a recording's or a text's `parties` |
| `4.5.4-should-single-channel` | a single-channel recording's `parties` an index or an array of indices |
| `4.5.4-channels-unread` | not the draft's: a recording in a format whose channels the server cannot count, so `4.5.4-channels` was not checked |
| `4.5.5-should-mediatype` | a dialog's media type one of the eight the draft lists |
| `4.5.7-should-content`, `4.6.8-should-content`, `4.7.11-should-content` | content in a recording or text dialog, an attachment and an analysis, but in a redacted vCon |
| `4.5.8-should-not-disposition` | no `disposition` in a recording or text dialog |
| `4.5.9-should-session-id` | `local` and `remote` session identifiers of RFC 7989 |
| `4.5.12-should-segments`, `4.5.12-should-not-segments` | `redacted_segments` in a recording of a redacted vCon, and none in a text dialog |
| `4.7.1-should-type` | an analysis's `type` one of the six the draft lists |
| `4.7.2-should-scope` | one of `dialog`, `sessions`, `attachment`, `analysis` in an analysis |
| `4.7.6-should-mediatype`, `4.7.11-should-format` | an inline analysis's `mediatype`, and `schema` and `product` where the media type does not tell the format |
| `6.2.2-should-protected-alg`, `6.2.2-should-rs256`, `6.2.2-should-uuid` | a signature's `alg` in its protected header, `RS256`, and `uuid` in its header |
| `6.3.1-should-cty`, `6.3.1-should-enc`, `6.3.3-should-rsa-oaep` | an encrypted vCon's `cty`, `A256CBC-HS512` and `RSA-OAEP` |
| `6.4-should-gzip-type` | a gzipped vCon sent as `application/vcon+gzip` where a media type is given |
| `4.7.6-should-url-type` | an analysis's `mediatype` where its file at a `url` was answered with no `Content-Type`; only when the file is [fetched](#files-at-a-url) |

A rule a tenant's setting relaxes (`4.1.1-present`, `4.1.3-members`,
`2.5-member-name`) is a warning too, under its own id. Draft -04 is
superseded, so a 0.4.0 vCon gets warnings for relaxed rules and
`4.3.4-channels-unread` only.

### Files at a url

A tenant's administrator can set `url_fetch` to `require` (it is `off`
while unset; see [the tenant's settings](@/docs/tenant-administration.md#read-the-tenant-s-settings)).
Then create, replace and the MCP tools `vcon_store` and `vcon_replace`
fetch each file the vCon refers to by `url`, in a dialog, an attachment,
an analysis, or `redacted_from` and `amended_from` (`redacted` and
`amended` in a 0.4.0 vCon), and hold it to the rules only the file can
judge:

| Rule | Refused with | What the draft asks |
|---|---|---|
| `2.4-integrity` | [`bad-content`](@/problems/bad-content.md) | each `content_hash` of SHA-512, SHA-384 or SHA-256 is the hash of the file (2.4, 6.1). Stricter reading: a file that no hash of these covers is refused, since its integrity cannot be checked |
| `4.5.5-url-type`, `4.6.6-url-type` (`4.3.8-url-type`, `4.4.5-url-type` of -04) | [`bad-mediatype`](@/problems/bad-mediatype.md) | a dialog or an attachment has `mediatype` when the file's HTTPS answer has no `Content-Type` |
| `4.5.4-channels` (`4.3.4-channels` of -04) | [`bad-dialog`](@/problems/bad-dialog.md) | a recording of two channels or more has a `parties` of one entry per channel, counted from the file's header as for an inline body |

An analysis with neither gets the warning `4.7.6-should-url-type`, and a
recording whose channels cannot be counted the warning
`4.5.4-channels-unread`. The server fetches only where the operator's
[`[url_fetch]`](@/docs/configuration.md#files-at-a-url) table lets it:
over HTTPS, from a host it lists, never from an address that is not
public, following a redirect only to the same host, within a size and a
time limit, and at most `url_fetch.max_files` files of one vCon. A file
it cannot fetch refuses the vCon with
[`url-unfetched`](@/problems/url-unfetched.md) (422), whose `pointer`
names the `url` and whose `detail` says why; the URL itself is never
repeated or logged, since it may hold a token. The file is not stored:
the vCon is stored as received, and the next reader fetches the file
again. An encrypted vCon cannot be read, so it is refused while
`url_fetch` is `require` unless the tenant's `encrypted_vcons` is
`accept`.

### The members and headers of a signed or encrypted vCon

These are the rules a server without the producer's keys can check. No
signature is verified here and nothing is decrypted.

A signature is judged by the version of the vCon it signs, which the vCon
says in its `vcon` member: `"0.5.0"` is
[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/)
(section 6.2), and `"0.4.0"` is
[draft-ietf-vcon-vcon-core-04](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/04/)
(section 5.2). A vCon with no `vcon` member is taken when its signatures
meet the rules of either version, and is then held to one version in
both: signatures that only draft -05 allows around a vCon that only draft
-04 allows are refused, for the rule of draft -04 the signatures break,
and the other way round. A vCon with another value in `vcon` is refused
([`bad-version`](@/problems/bad-version.md)). Every signed layer of a vCon
that was signed again is judged by the version of the one vCon inside.

For every Signature Object, in both versions:

- `signatures` holds one object or more, at most the
  [fixed number](@/docs/configuration.md#fixed-limits); each has a `header` object and a
  `signature` in base64url; `protected`, when present, is empty or
  base64url of a JSON object ([`bad-jws`](@/problems/bad-jws.md)).
- `alg` is in the protected header or in `header`
  ([`missing-algorithm`](@/problems/missing-algorithm.md)).
- `header` has `x5c` or `x5u` ([`missing-chain`](@/problems/missing-chain.md)).
  An `x5c` is an array of one base64 string or more, and an `x5u` an https
  URL ([`bad-chain`](@/problems/bad-chain.md)). The certificates are not
  read.
- No parameter is in both headers with two different values
  ([`repeated-header-parameter`](@/problems/repeated-header-parameter.md)).

Where the two versions differ:

| Rule | A `0.4.0` vCon | A `0.5.0` vCon | Refused with |
|---|---|---|---|
| The `protected` member | must be there, even for an empty protected header | must be absent for an empty protected header | [`bad-jws`](@/problems/bad-jws.md) |
| `alg` of `none`, in any case of its letters | stored | refused | [`alg-none`](@/problems/alg-none.md) |
| A parameter in both headers with one value | stored | refused | [`repeated-header-parameter`](@/problems/repeated-header-parameter.md) |

In an encrypted vCon:

- `unprotected` is an object; `iv`, `ciphertext` and `tag` are there, in
  base64url; `recipients` holds one object or more, at most the
  [fixed number](@/docs/configuration.md#fixed-limits); `protected`, when
  present, is base64url of a JSON object with at least one parameter
  ([`bad-jwe`](@/problems/bad-jwe.md)).
- A recipient's `header` and `encrypted_key` may each be absent (section
  6.3.2 of draft -05). An `encrypted_key` is base64url or the empty
  string, which is stored as sent: JOSE libraries write `""` for an
  algorithm that wraps no key, such as direct key agreement
  ([`bad-jwe`](@/problems/bad-jwe.md) for anything else).
- `enc` is in the protected header or in `unprotected`, and `alg` is in
  one of those or in the `header` of every recipient
  ([`missing-algorithm`](@/problems/missing-algorithm.md)).
- No parameter is in more than one of the protected header, `unprotected`
  and a recipient's `header`, with one value or with two
  ([`repeated-header-parameter`](@/problems/repeated-header-parameter.md)).
  Two recipients may each name a parameter in their own `header`.

The version of the vCon inside an encrypted vCon cannot be read. So an
encrypted vCon is held to section 6.3 of draft -05 alone, which allows
every header that section 5.3 of draft -04 gives `alg` and `enc`. What
Appendix A.1 of draft -05 lets a reader take of a `0.4.0` vCon is not
taken of an encrypted one: a parameter in two headers is refused even with
one value, and so is the encrypted example of draft -04, which has `enc`
in three.

How the server reads the drafts where they leave a choice:

- Section 5.2.2 of draft -04 asks for `alg` in `header`. The server also
  takes a `0.4.0` vCon whose `alg` is in the protected header alone, as
  RFC 7515 advises, draft -05 allows and sipnab writes: the signature then
  covers the algorithm.
- Appendix A.1 of draft -05 lets a reader take a `0.4.0` vCon that repeats
  a header parameter with one value, and the server does for a [signed
  vCon](@/docs/glossary.md#signed-vcon), which says its version: the signed example of draft -04 is such a
  vCon. With two values it is refused in every version.
- A chain in the protected header alone does not count: both drafts ask
  for `x5c` or `x5u` in the unprotected header.
- `enc` in a recipient's `header` alone does not count, and the vCon is
  refused with [`missing-algorithm`](@/problems/missing-algorithm.md):
  section 6.3 of draft -05 names the protected header and `unprotected`
  for it, and RFC 7516 has one content encryption for every recipient.
- A `signature` of no octets is refused, except under `none`, the one
  algorithm that makes such a signature.
- Draft -04 does not forbid `none`, so a `0.4.0` vCon signed with it is
  stored as before. It is not a signature: with `signatures.require` it
  never verifies. Appendix A.1 of draft -05 says such a vCon is signed
  again to become `0.5.0`.

The rules apply when a vCon is stored or replaced. A vCon stored by release
0.4.27 or earlier is read, listed, exported and erased as before, whatever
its headers hold.

### Signatures and decryption

By default vcon-server does not verify signatures, and it does not decrypt
an encrypted vCon: it holds no producer's keys, unless the operator gives
it a tenant's private key
([with the tenant's key](#with-the-tenant-s-key)). With
`signatures.require` it refuses a signed vCon that no trusted key signed
([`bad-signature`](@/problems/bad-signature.md); see
[signed vCons](@/docs/configuration.md#signed-vcons)), and with
`signatures.refuse_unsigned` as well (since 0.7.2) an unsigned one too
([`unsigned`](@/problems/unsigned.md)). It stores the others as
received, so whoever does hold the keys can verify or decrypt them later.

### A source for each insight

A tenant's administrator can set `analysis_sources` to `require` (it is `off`
while unset; see [the tenant's settings](@/docs/tenant-administration.md#read-the-tenant-s-settings)).
Then a vCon is stored, by create, replace or the MCP tools `vcon_store` and
`vcon_replace`, only if every entry of its `analysis` array is an object that
has both:

- a `dialog`: the index of a dialog the insight was derived from, or a
  non-empty array of such indices, each less than the number of entries in
  the vCon's `dialog` array (the IETF draft's "index or indices of the
  dialog(s) the analysis was derived from");
- a `vendor` that is a non-empty string.

In a vCon of 0.5.0 the source may be any of the four members core-05 has
for it (sections 4.7.2 to 4.7.5): `dialog`, `sessions`, `attachment` or
`analysis`, each an index or a non-empty array of indices of its own
array. One of them must be there, each that is there must name entries
that exist, and an analysis is not its own source. In a vCon of 0.4.0
only `dialog` is a source.

A vCon with no `analysis`, or an empty one, passes. Any other is refused with
[`analysis-unsourced`](@/problems/analysis-unsourced.md) (422), the refusal
is recorded in the [audit log](@/docs/glossary.md#audit-log), and nothing is stored. The problem names no
entry and repeats no part of the body.

The limits:

- The check is on storing only. A vCon already stored is not touched. A
  change of the setting is in force at once on the server that made it, and
  on another server that shares the registry within about 10 seconds.
- A signed vCon is checked on the vCon inside its innermost signature, which
  is read but not verified.
- An encrypted vCon cannot be read without its key, so it cannot be
  checked. While `analysis_sources` is `require` it is refused with
  [`encrypted-refused`](@/problems/encrypted-refused.md), unless the
  tenant's `encrypted_vcons` is `accept`: then it is stored unchecked. See
  [encrypted vCons](#encrypted-vcons).
- Only the presence and shape of `dialog` and `vendor` are checked, not what
  the insight says: the server cannot tell a true summary from a false one,
  and the `dialog` an insight names may be the wrong one.
- There is no marker for a human review of an insight.

### The signal of each audio recording

A tenant's administrator can set `voice_metadata` to `require` (it is `off`
while unset; see [the tenant's settings](@/docs/tenant-administration.md#read-the-tenant-s-settings)).
Then a vCon is stored, by create, replace or the MCP tools `vcon_store` and
`vcon_replace`, only if every dialog of `type` `recording` whose `mediatype`
is `audio/*` has a `voice_signal` object with:

- a `codec` that is a string with something other than spaces in it;
- a `sampling_rate_hz` that is a positive whole number.

The vCon draft has no field for either, so `voice_signal` is the project's
own extension, described with the convention for who spoke in
[voice signal and speaker](@/docs/voice-signal.md). Any other vCon is
refused with [`voice-unspecified`](@/problems/voice-unspecified.md) (422),
the refusal is recorded in the audit log, and nothing is stored. The problem
names no dialog and repeats no part of the body.

The limits are those of the check on insights above: on storing only, a signed
vCon judged on the vCon it signs, and an encrypted one refused unless the
tenant's `encrypted_vcons` is `accept`.
Besides, the server does not open the audio, so it checks that the codec and
rate are written down and not that the file has them; a recording with no
`mediatype`, a video recording and the speaker are not checked.

## Encrypted vCons

An encrypted vCon is a JWE in general JSON serialization, as sections 6.3
to 6.4 of
[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/)
lay it out: a body with both `ciphertext` and `recipients`. By default
the server holds no key and never decrypts one; an operator may give a
tenant's private key to the server, and then the vCon inside is checked
(see [with the tenant's key](#with-the-tenant-s-key) below). It is sent
to the same routes as any other vCon, `POST /vcons` and
`PUT /vcons/{uuid}`, and to the MCP tools `vcon_store` and
`vcon_replace`.

**Its uuid.** The draft says the `uuid` in `unprotected` SHOULD be
provided. vcon-server requires it: the server cannot decrypt the vCon to
find its uuid, and has nothing else to file it by. A body without one is
refused with [`missing-uuid`](@/problems/missing-uuid.md) (422), and one
that is not a uuid with [`bad-uuid`](@/problems/bad-uuid.md) (422). The
uuid is taken with or without its hyphens, in either case of its letters:
`01a07da8-c2bb-83e5-b9a2-279e0d16bc46` and
`01A07DA8C2BB83E5B9A2279E0D16BC46` name one vCon. It is filed, listed and
logged in the lower-case hyphenated form, which is the one a path takes
(`GET /vcons/01a07da8-c2bb-83e5-b9a2-279e0d16bc46`). The two spellings
never make two vCons: a second body for the uuid is the same bytes (`200`)
or a [`conflict`](@/problems/conflict.md) (409). The braced and
`urn:uuid:` forms are refused. A `uuid` member beside `ciphertext` does not
count. An unsigned or signed vCon's own `uuid` is taken in the hyphenated
form only.

**Its bytes.** It is stored and returned byte for byte, like every vCon:
the member order, the white space, the spelling of the uuid and any member
the draft does not name are those that were sent. A backup holds the same
bytes.

**The first body is the vCon.** The server cannot open two encrypted bodies
to see whether they hold the same vCon, so it never merges or replaces one.
Whatever is sent for a uuid after its first body, by `POST /vcons`,
`PUT /vcons/{uuid}`, `vcon_store` or `vcon_replace`, leaves the bytes first
received, the time the uuid was first stored (`stored_at` in a list) and
the time of its version (`updated_at`) as they were:

- the same bytes again answer `200` and store nothing, also when the two
  requests overlap (up to 0.6.5 one of two such requests is answered
  `409`);
- other bytes for the uuid, such as the same vCon encrypted again, are a
  [`conflict`](@/problems/conflict.md) (409);
- a replace is [`immutable`](@/problems/immutable.md) (409), with the same
  bytes or with others;
- a delete followed by a legal restore brings back the version first
  stored, at its first times;
- a restart, another server on the same data, and a backup restored read
  the same one version.

None of these leaves a second stored object, or one that no [catalog](@/docs/glossary.md#catalog) row
names, in the data directory, an S3 bucket or a Parquet pack file, with
the catalogs in the data directory or in PostgreSQL: the storage test
suite that every backend runs checks it. A uuid that was deleted is not
stored again ([`gone`](@/problems/gone.md)), so a vCon that was encrypted
again is stored under a new uuid.

**Whoever is given its uuid is given ciphertext.** The uuid of an encrypted
vCon is in every place a uuid is: `GET /vcons` and the MCP tool
`vcon_list`, the audit log, the [Parquet export](@/docs/export-parquet.md)
at `full`, and a backup. A program that takes a uuid from one of them and
reads the vCon (`GET /vcons/{uuid}`, the legal read, `vcon_get`) gets the
JWE as stored, not a vCon it can parse: it must look for `ciphertext` and
`recipients` before it reads `parties` or `dialog`, and it needs the
recipient's key to go further. A list does not say which form a vCon is
in. The export does, in its `form` column (`encrypted`), and so does the
[masked view](@/docs/http-api.md#masked-view) (`encrypted (JWE)`). A
search never returns one. The server sends no webhook and pushes no vCon
to another system.

**Its lawful basis and consent are not checked.** The server cannot read
an encrypted vCon, so nothing that looks inside a vCon runs on one:

- no lawful basis and no consent recorded inside the vCon (an attachment,
  a party's member) is looked for or checked;
- the tenant's [`analysis_sources`](#a-source-for-each-insight) and
  [`voice_metadata`](#the-signal-of-each-audio-recording) cannot be
  applied;
- its `critical` list is not read;
- the signature inside it is not seen, so
  [`signatures.require`](@/docs/configuration.md#signed-vcons) cannot be
  applied.

**Whether it is stored** is the tenant's setting `encrypted_vcons` (see
[the tenant's settings](@/docs/tenant-administration.md#read-the-tenant-s-settings)):

| `encrypted_vcons` | An encrypted vCon is |
|---|---|
| `auto`, as it is while unset | stored unchecked, unless the tenant's `analysis_sources`, `voice_metadata` or `url_fetch` is `require`, or the server's `signatures.require` is `true`: then it is refused |
| `accept` | stored unchecked, whatever is in force |
| `refuse` | refused |

A tenant or an operator that set one of those three asked for a guarantee
about every vCon stored. An encrypted vCon stored unread would break it
without a word, so while `encrypted_vcons` is unset the server refuses the
vCon. The refusal is
[`encrypted-refused`](@/problems/encrypted-refused.md) (422); its `detail`
and its `unchecked` member name each setting that cannot be checked, and
say which setting stores the vCon all the same:

```json
{"type":"https://vcon-server.com/problems/encrypted-refused","title":"The tenant does not store encrypted vCons","status":422,"detail":"The server cannot read an encrypted vCon, so voice_metadata cannot be checked on it. To store it unchecked, set the tenant's setting encrypted_vcons to accept.","unchecked":["voice_metadata"]}
```

Setting `encrypted_vcons` to `accept` is the tenant administrator's written
word that encrypted vCons are stored unchecked. With `refuse`, `unchecked`
is empty and the `detail` names the setting. Every refusal is recorded in
the audit log and counted under `outcome="refused"`. A tenant whose stored
settings cannot be read is held to `refuse`. The rule is the same for
`POST /vcons`, `PUT /vcons/{uuid}`, `vcon_store` and `vcon_replace`.
Before an upgrade from 0.4.27, see
[upgrade](@/docs/upgrading.md#encrypted-vcons-that-are-refused-after-0-4-27).

The sender answers for the lawful basis of an encrypted vCon, and whoever
decrypts it must run those checks then. So that this never passes
silently, each encrypted vCon stored is counted in
[`vcon_encrypted_vcons_total{outcome="stored_unchecked"}`](@/docs/http-api.md#metrics)
and written to the server's log at `INFO`, with the tenant, its
`encrypted_vcons` and, in `unchecked`, each setting in force that was not
applied (`analysis_sources`, `voice_metadata`, `signatures.require`; empty
when none is):

```text
stored an encrypted vCon as received; the server cannot read it, so its lawful basis and any consent recorded inside it were NOT checked, and neither were analysis_sources, voice_metadata, critical or its signature; the sender answers for them, and whoever decrypts the vCon must check them
```

The line names no uuid, as no log line does. The audit record of the store,
the `create` or `replace` of any vCon, holds it; that record does not state
the form.

The server's own [consent record](@/docs/http-api.md#reading-under-consent)
is kept beside a vCon, not inside it, so a tenant whose `consent_required`
is `true` has it for an encrypted vCon as for any other: a read needs a
`Purpose` header and a record in force.

**What passes it over, and what does not.** Nothing below fails on an
encrypted vCon, and nothing reports a success it did not have:

| Operation | On an encrypted vCon |
|---|---|
| Read, list, legal read | as any vCon; the body as stored |
| [Masked view](@/docs/http-api.md#masked-view) | `200` with `form` `encrypted (JWE)`, `subject` `not readable` and no party; counted under `outcome="masked_view_unread"` and logged |
| [Search](@/docs/search-text.md) | passed over; the answer counts it in `skipped.encrypted`, the metric under `outcome="search_skipped"`, and the log says how many |
| [Erasing one party](@/docs/per-party-erasure.md) | refused, [`immutable`](@/problems/immutable.md) (409), recorded in the audit log and counted in `vcon_erase_party_total{outcome="immutable"}`; delete the whole vCon instead |
| `analysis_sources`, `voice_metadata`, `signatures.require` | cannot be applied: the vCon is refused while one is in force, unless `encrypted_vcons` is `accept`; see above |
| [Parquet export](@/docs/export-parquet.md) | a row with `form`, `gzip`, `size` and, at `full`, `uuid`; every column read from the body is NULL |
| Delete, retention and purge, `live_retention`, renewal | as any vCon |
| Legal hold and restore | as any vCon |
| Audit log | as any vCon: each create, read, delete, hold and purge is a record |
| Backup and restore | as any vCon: the sealed object is copied |
| Replace | a signed or encrypted current version is never replaced ([`immutable`](@/problems/immutable.md)) |

### With the tenant's key

When the operator gave the tenant's private key to the server
([`[decryption]`](@/docs/configuration.md#encrypted-vcons-a-tenant-s-key-opens))
and `encrypted_vcons` is not `refuse`, none of the above about checks
holds: the server decrypts the vCon in memory and holds the signed vCon
inside to the draft (6.3, 6.3.1): the key must open it
([`undecryptable`](@/problems/undecryptable.md)), it must be signed
([`bad-jwe`](@/problems/bad-jwe.md)), its `uuid` must be the one in the
unprotected header ([`uuid-mismatch`](@/problems/uuid-mismatch.md)), and it
must keep every [rule of its version](#the-rules-of-the-vcon-s-draft),
`critical`, `analysis_sources`, `voice_metadata`, `url_fetch` and
`signatures.require`, as an unencrypted vCon does. Its warnings are in the
answer. The ciphertext is stored as received, and the plaintext is dropped,
zeroed. Such a vCon is not counted under `stored_unchecked`. Each refusal is
recorded in the audit log.

## Stored exactly as received

The stored body is the request body, byte for byte: never re-serialized,
re-compressed or normalized. A read returns those bytes, with
`Content-Type: application/vcon+gzip` if they were gzipped and
`application/vcon` if not.

## Versions

Every stored body is a **version**, named by a random 32-hex-digit id and
returned as a strong `ETag`, such as `"9f2c…"`. A uuid has one current
version.

- **Create** (`POST /vcons`) stores a new uuid: `201` with `Location` and
  `ETag`. The same bytes again answer `200` with the same `ETag`, so a
  producer can retry without fear. Other bytes for a uuid that exists are
  [`conflict`](@/problems/conflict.md) (409).
- **Replace** (`PUT /vcons/{uuid}`) needs `If-Match` naming the current
  version, with one strong tag; without it the answer is
  [`precondition-required`](@/problems/precondition-required.md) (428), and
  with any other tag [`precondition-failed`](@/problems/precondition-failed.md)
  (412). The body's uuid must be the path's
  ([`path-uuid-mismatch`](@/problems/path-uuid-mismatch.md)). A signed or
  encrypted current version is never replaced
  ([`immutable`](@/problems/immutable.md)): its signature would no longer hold
  for what is served. The old version is hidden and kept for legal reads until
  it is [purged](@/docs/glossary.md#purge).
- **Delete** (`DELETE /vcons/{uuid}`) hides the uuid and all its versions at
  once: reads then answer [`gone`](@/problems/gone.md) (410), and so does a
  create with that uuid. Deleting again answers `204` again. The versions stay
  for [legal reads](@/docs/retention-and-holds.md) until they are purged.

Two requests racing on one uuid are settled in the catalog: one wins, and the
other gets the answer it would have had after it.

## On disk

Each version is a file under the tenant's `objects/` directory, named by its
version id and sealed with AES-256-GCM under its own [data key](@/docs/glossary.md#data-key). From 0.6.5 a
new file goes into the directory there named by the first two digits of the
id; up to 0.6.4 it goes into `objects/` itself. The catalog
row holds that key, wrapped by the tenant key. A write goes to a temporary
file, is synced, renamed and the directory synced, before the catalog row
commits; a crash at any point leaves either the whole version or nothing that
start-up recovery does not remove. See [security](@/docs/security.md).

With the objects in an S3 bucket (see
[keep vCons in an S3 bucket](@/docs/s3-storage.md)), each version is an
object named `<prefix>tenants/<tenant id>/objects/<version id>` instead,
holding the same sealed bytes. The object is written with one `PutObject`
before the catalog row commits. A store whose object cannot be written
answers [`internal`](@/problems/internal.md) and stores nothing. An object
written by a request that then fails before its commit is removed at once;
one left by a crash, or by a commit whose outcome is unknown and whose row
was not kept, is removed by start-up recovery at the next start, which logs
how many objects it removed.
