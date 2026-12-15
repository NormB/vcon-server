+++
title = "Storing vCons"
description = "What vcon-server accepts, what it checks, how versions, deletes and replaces work, and what it never does to a vCon."
weight = 48

[extra]
group = "concepts"
recording_law = true
+++

## What is accepted

A vCon is sent as one of three forms, as the IETF vCon draft defines them:

- **unsigned:** a JSON object with at least `uuid` and `created_at`;
- **signed:** a JWS in general JSON serialization whose payload is the vCon,
  itself possibly signed again;
- **encrypted:** a JWE in general JSON serialization.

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
   Parsers disagree on which duplicate wins, so a vCon with one could mean
   different things to different readers.
3. The form is clear: not both signed and encrypted
   ([`ambiguous-form`](@/problems/ambiguous-form.md)), and one of the three
   ([`no-form`](@/problems/no-form.md)).
4. The uuid is found: in an unsigned vCon, `uuid` in RFC 9562 text form
   ([`missing-uuid`](@/problems/missing-uuid.md), [`bad-uuid`](@/problems/bad-uuid.md))
   and `created_at` present ([`missing-created-at`](@/problems/missing-created-at.md));
   in a signed one, inside the payload ([`bad-payload`](@/problems/bad-payload.md))
   of at most the [fixed number](@/docs/configuration.md#fixed-limits) of
   signed layers ([`too-deep`](@/problems/too-deep.md)),
   and every uuid a signature header names must agree
   ([`uuid-mismatch`](@/problems/uuid-mismatch.md)); in an encrypted one,
   from its unprotected header.
5. `critical` (or `must_support`) is a list of names
   ([`bad-critical`](@/problems/bad-critical.md)), each one supported
   ([`unsupported-extension`](@/problems/unsupported-extension.md)). An
   encrypted vCon's list cannot be read, so it is not checked.

By default vcon-server does not verify signatures, and it cannot decrypt an
encrypted vCon: it holds no producer's keys. With `signatures.require` it
refuses a signed vCon that no trusted key signed
([`bad-signature`](@/problems/bad-signature.md); see
[signed vCons](@/docs/configuration.md#signed-vcons)). It stores both as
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

A vCon with no `analysis`, or an empty one, passes. Any other is refused with
[`analysis-unsourced`](@/problems/analysis-unsourced.md) (422), the refusal
is recorded in the audit log, and nothing is stored. The problem names no
entry and repeats no part of the body.

The limits:

- The check is on storing only. A vCon already stored is not touched. A
  change of the setting is in force at once on the server that made it, and
  on another server that shares the registry within about 10 seconds.
- A signed vCon is checked on the vCon inside its innermost signature, which
  is read but not verified.
- An encrypted vCon cannot be read without its key, so it is stored
  unchecked.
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
vCon judged on the vCon it signs and an encrypted one stored unchecked.
Besides, the server does not open the audio, so it checks that the codec and
rate are written down and not that the file has them; a recording with no
`mediatype`, a video recording and the speaker are not checked.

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
  it is purged.
- **Delete** (`DELETE /vcons/{uuid}`) hides the uuid and all its versions at
  once: reads then answer [`gone`](@/problems/gone.md) (410), and so does a
  create with that uuid. Deleting again answers `204` again. The versions stay
  for [legal reads](@/docs/retention-and-holds.md) until they are purged.

Two requests racing on one uuid are settled in the catalog: one wins, and the
other gets the answer it would have had after it.

## On disk

Each version is a file under the tenant's `objects/` directory, named by its
version id and sealed with AES-256-GCM under its own data key. The catalog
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
