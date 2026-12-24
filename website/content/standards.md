+++
title = "Standards"
description = "The specifications vcon-server follows, and how far."
template = "page.html"
+++

| Specification | Where it applies |
|---|---|
| [draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/) | The vCon format, syntax `0.5.0`. From release 0.5.0, a vCon that says `"vcon": "0.5.0"` is held to every MUST of sections 2 and 4 for an unsigned vCon: the top-level members, sessions, events, parties, dialogs, attachments and analyses, redacted strings and segments, every date, index, media type, content hash and URL ([what is checked](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft)); from release 0.6.0 that is 122 rules, among them `vcon` itself and the members no draft defines, and what it asks with SHOULD is answered as warnings. All but nine of the rules are also stated in a [Lean model](@/docs/formal-model.md) that a test compares the reader with. A reference to a redacted string that has an entry is not shown, matched or exported as text of the conversation. A `content_hash` beside an inline `body` is compared with it; the file at a `url` is not fetched. The `vcon` library writes this syntax. Release 0.4.27 checks the three forms, `uuid`, `created_at` and `critical` only. [How far draft -05 is followed](#how-far-draft-05-is-followed) lists what is followed and what is not. |
| [draft-ietf-vcon-vcon-core-04](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/04/) | The vCon format, syntax `0.4.0`. From release 0.5.0, a vCon that says `"vcon": "0.4.0"` is held to every MUST of that draft for an unsigned vCon, 71 rules from release 0.6.0. A vCon with no `vcon` member is refused from release 0.6.0 unless its tenant's setting `unversioned_vcons` is `accept`; then, as in 0.5.0, it is stored when it keeps the rules of either draft. The draft's own examples are the `vcon` crate's test fixtures. `must_support`, `critical`'s name before syntax 0.4.0, is read too. |
| [RFC 7515](https://www.rfc-editor.org/rfc/rfc7515) JWS | Signed vCons, in general JSON serialization: the payload is read for the vCon's uuid, and each signature's members and headers are checked by the rules of the vCon's version: section 6.2 of [draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/) for `0.5.0` (`alg` present and not `none`, `x5c` or `x5u` in `header`, no parameter in both headers) and section 5.2 of draft -04 for `0.4.0`; see [storing vCons](@/docs/storing-vcons.md#the-members-and-headers-of-a-signed-or-encrypted-vcon). A signature is verified only when `signatures.require` is set: `RS256`, `ES256`, `ES384` and `EdDSA`, and from release 0.7.0 `ML-DSA-44`, `ML-DSA-65` and `ML-DSA-87`, against the keys of `signatures.trusted_keys` (JWK Set, RFC 7517; `RSA` of 2048 to 8192 bits, `EC` on `P-256` and `P-384`, `OKP` on `Ed25519`, RFC 7518 and RFC 8037; `AKP` of ML-DSA, RFC 9964), with `alg` in either header as draft-ietf-vcon-vcon-core-05 section 6.2.2 allows. |
| [RFC 9964](https://www.rfc-editor.org/rfc/rfc9964) ML-DSA for JOSE, with [FIPS 204](https://csrc.nist.gov/pubs/fips/204/final) | From release 0.7.0: the post-quantum signatures of a signed vCon, and their keys (`kty` `AKP`) in `signatures.trusted_keys`; the RFC's own examples are tests. |
| [RFC 7516](https://www.rfc-editor.org/rfc/rfc7516) JWE | Encrypted vCons, in general JSON serialization: stored as received; the uuid is read from the unprotected header, with or without its hyphens, and the members and the place of `alg` and `enc` are checked as section 6.3 of draft -05 writes them: `enc` in the protected header or the unprotected object, `iv`, `ciphertext` and `tag` present, a recipient's `header` and `encrypted_key` optional, and no parameter in more than one header. Without a key the version of the vCon inside cannot be read, so every encrypted vCon is held to draft -05 and stored unread, or refused, by the tenant's setting `encrypted_vcons`. From release 0.6.0 an operator may give a tenant's private key (`RSA-OAEP` or `RSA-OAEP-256`, with `A256CBC-HS512`): each encrypted vCon of that tenant is then decrypted in memory and the signed vCon inside checked. See [encrypted vCons](@/docs/storing-vcons.md#encrypted-vcons). |
| [RFC 1952](https://www.rfc-editor.org/rfc/rfc1952) gzip | Gzipped bodies, inflated within `limits.inflated` for checking only; stored as received. |
| [RFC 8259](https://www.rfc-editor.org/rfc/rfc8259) JSON | Bodies; an object that repeats a member name is refused, since section 4 leaves its meaning to each parser. |
| [RFC 9562](https://www.rfc-editor.org/rfc/rfc9562) UUIDs | A vCon's `uuid`, in text form, of any version. |
| [RFC 6901](https://www.rfc-editor.org/rfc/rfc6901) JSON Pointer | From release 0.5.0, the `pointer` of a refusal for a broken rule of the vCon's draft: where in the vCon the rule is broken. |
| [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110) HTTP semantics | Strong `ETag`s for versions; `If-Match` on replace (412 when it names another version). |
| [RFC 6585](https://www.rfc-editor.org/rfc/rfc6585) | 428 Precondition Required for a replace without `If-Match`. |
| [RFC 9457](https://www.rfc-editor.org/rfc/rfc9457) problem details | Every refusal of the HTTP API, each `type` a page under [/problems/](@/problems/_index.md), but for the MCP endpoint's own transport errors and the console's report route past its rate (a bare 429). Since 0.6.1 that includes a path no route serves and a method its route does not take; 0.6.0 answers those with a bare 404 or 405, and a path parameter that is not UTF-8 with a plain-text 400. |
| [RFC 6750](https://www.rfc-editor.org/rfc/rfc6750) bearer tokens | `Authorization: Bearer` on every API request; the console's page needs none, and the session routes take a cookie instead. |
| [RFC 3339](https://www.rfc-editor.org/rfc/rfc3339) | Every time the server writes, in UTC. From release 0.5.0, every date of a vCon it takes: `created_at`, `updated_at`, each `start`, an event's `time`; the date and the time are joined by `T`. |
| [RFC 8446](https://www.rfc-editor.org/rfc/rfc8446) TLS 1.3, [RFC 5246](https://www.rfc-editor.org/rfc/rfc5246) TLS 1.2 | The only transport. |
| [NIST SP 800-38D](https://csrc.nist.gov/pubs/sp/800/38/d/final) AES-GCM | Sealing bodies and wrapping keys, AES-256 with random 96-bit nonces; a key is retired before 2^32 uses (section 8.3). |
| [RFC 5869](https://www.rfc-editor.org/rfc/rfc5869) HKDF | Catalog keys, HKDF-SHA256 of the parent key. |

## How far draft -05 is followed

[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/)
(31 October 2026) defines syntax 0.5.0 of the vCon. The server and the
`vcon` crate were written to
[draft -04](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/04/)
(syntax 0.4.0). From release 0.5.0 they follow -05 for a vCon that says
`"vcon": "0.5.0"`, and still take a vCon of 0.4.0, held to -04. The
lists below are the state of release 0.6.0. Release 0.4.27 has a row only
where the row says so, or names no release. Section numbers are those of -05.

### Followed today

| Requirement of -05 | Section | Where |
|---|---|---|
| The form is told from the members present: the members of one form and of no other, and `uuid` alone marks none; gzip from the media type `application/vcon+gzip` or the gzip magic number | 6.4, 7.2 | the reader, at every store; release 0.4.27 takes `uuid` alone as an unsigned vCon |
| Every MUST of sections 2 and 4 for an unsigned vCon that says `"0.5.0"`, and for the vCon inside a signed one: the top-level members, sessions, events, parties, dialogs, attachments and analyses, with every date, index, media type, content hash and URL; `extensions` lists each extension the vCon uses and each name in `critical`; a name -05 removed or renamed is refused | 2, 4 | the reader, at every store, from release 0.5.0 ([the rules](@/docs/storing-vcons.md#the-rules-of-the-vcon-s-draft)); release 0.4.27 checks the form, `uuid`, `created_at` and `critical` only |
| `uuid` is present and in RFC 9562 text form; `created_at` is present | 4.1.2, 4.1.5 | the reader, at every store |
| `critical` is a list of names, and a vCon that lists an extension the reader does not support is refused | 2.5, 4.1.4 | the reader, at every store; the server supports the names in [`supported_critical`](@/docs/configuration.md#extensions-in-critical), none by default |
| `redacted_strings` is a list of entries, each with a `ref` of its own from 1 to 99999; a redacted segment has `start` and `end`, and its `parties` are indices of parties | 4.1.16, 4.5.12, 4.8 | the reader, at every store, from release 0.5.0 |
| A `__REDACTED_REF_n` that has an entry is not text of the conversation: a search does not match it, the masked view says the value is redacted, and an export at `full` writes `[redacted TYPE]`, never the `orig` | 4.1.16, 4.8 | the server, from release 0.5.0 |
| A signed vCon's payload is an unsigned vCon, plain or gzipped, or a vCon signed again; a `uuid` in a signature's header equals the vCon's | 6.2, 6.2.2, 6.2.3 | the reader, at every store |
| Each signature of a signed 0.5.0 vCon has `header` and `signature`, `alg` in one header and not `none`, `x5c` or an https `x5u` in `header`, no parameter in both headers, and `protected` only when its protected header is not empty | 6.2, 6.2.1, 6.2.2 | the reader, at every store, from release 0.5.0; release 0.4.27 reads only `uuid` from a signature's header. A signed 0.4.0 vCon is held to section 5.2 of draft -04; see [storing vCons](@/docs/storing-vcons.md#the-members-and-headers-of-a-signed-or-encrypted-vcon) |
| An encrypted vCon has `unprotected`, `recipients`, `iv`, `ciphertext` and `tag`, and `alg` and `enc` each in one place | 6.3, 6.3.1 to 6.3.3 | the reader, at every store, from release 0.5.0 |
| A signed vCon stays in its signed form | 6.3 | the server stores and returns every body as received |
| The media types `application/vcon` and `application/vcon+gzip` | 7.1, 7.2 | the HTTP API |
| A signature is verified with `alg` in either header, with or without a `protected` member, and under `RS256` | 6.2.1, 6.2.2 | the server, when `signatures.require` is set, from 0.4.27 |
| The erasure of a party from a 0.5.0 vCon keeps every rule of 0.5.0: it follows the party through sessions, events, dialogs, analyses and attachments, and marks the new version `redacted_from` | 4.1.8, 4.2, 4.3 | the server, from release 0.5.0 ([a vCon of 0.5.0](@/docs/per-party-erasure.md#a-vcon-of-0-5-0)); a 0.4.0 vCon is erased by -04 and marked `redacted` |
| An analysis is sourced by `dialog`, `sessions`, `attachment` or `analysis` | 4.7.2 to 4.7.5 | the server's `analysis_sources` check of a 0.5.0 vCon, from release 0.5.0; in a 0.4.0 vCon `dialog` alone is a source |
| A vCon that uses an extension lists it in `extensions` | 2.5, 4.1.3 | the [`voice_signal` check](@/docs/voice-signal.md) of a 0.5.0 vCon, when a tenant sets `voice_metadata` to `require`, from release 0.5.0 |
| The dialog types of -05, the empty Dialog Object among them | 4.5.1 | the masked view of a 0.5.0 vCon, from release 0.5.0: a `transfer` dialog is `other type` |
| A signature's `alg` is in its protected header, no name is in both headers, and `alg` `none` is refused | 6.2.2 | the writer, `vcon::write`, from 0.4.27 |
| `x5c` or an https `x5u`, and `uuid`, in each signature's `header` | 6.2, 6.2.2 | the writer |
| A vCon is signed first, then encrypted | 6.3 | the writer |
| `RS256`, `RSA-OAEP` and `A256CBC-HS512` | 6.2.2, 6.3.1, 6.3.3 | the writer, with the `vcon` crate's `aws-lc` feature |
| The object model of -05: `"vcon": "0.5.0"`, sessions and events, `redacted_from` and `amended_from`, the empty Dialog Object, the members Tables 2 to 5 give each type, an attachment's `session`, an analysis's `sessions` and `analysis`, and `extensions` listing every extension used | 4.1.1, 4.1.3, 4.1.8 to 4.1.10, 4.1.12, 4.2, 4.3, 4.5, 4.6, 4.7 | the writer, from release 0.5.0; release 0.4.27 writes the object model of -04 and no `vcon` member |
| String redaction, with an entry in `redacted_strings` for each `__REDACTED_REF_n`, and a recording's `redacted_segments` | 4.1.16, 4.5.12, 4.8, 5.3, 5.4 | the writer, from release 0.5.0 |
| An unsigned 0.4.0 vCon is rewritten in the syntax of 0.5.0 | Appendix A.1 | `vcon::migrate` in the library and [`vcon-server convert`](@/docs/command-line.md#convert-a-0-4-0-vcon), from release 0.5.0; a signed or an encrypted vCon is refused |
| Date, UnsignedInt, UnsignedFloat and ContentHash; `body` with `encoding`; `url`, https only, with `content_hash` | 2.2, 2.3, 2.4 | the writer |
| The members of the Party Object, which -05 leaves as they were in -04 | 4.4 | the writer; it does not check the value of `tel` or `type` |
| `updated_at` is set when an unsigned vCon is modified | 4.1.6 | the erasure of a party from a 0.5.0 vCon, from release 0.5.0; a stored 0.4.0 vCon keeps the `updated_at` it had |
| The Session Objects and Event Objects of a vCon are shown with its parties and dialogs | 4.2, 4.3 | the [masked view](@/docs/http-api.md#masked-view) of a 0.5.0 vCon, the console and the terminal UI, from release 0.5.0; a `session_id`, a `description` and a `button` are never shown |
| A reference to a redacted string is shown as `[redacted TYPE]` and its `orig` is not | 4.1.16, 4.8 | a revealed part in the console and the terminal UI, from release 0.5.0; the whole vCon as stored, under the `read` scope or on the legal routes under `legal`, is the one place an `orig` appears |
| The bytes of an externally referenced file are held to its `content_hash` | 2.4.2, 6.1 | `ContentHash::check` in the library, for SHA-512, SHA-384 and SHA-256, from release 0.5.0; the caller fetches the file |
| A vCon has `vcon`; a vCon without it is refused | 4.1.1 | the reader, at every store, from release 0.6.0; a tenant whose setting `unversioned_vcons` is `accept` stores one that keeps the rules of -05 or -04, with a warning |
| `extensions` lists an extension when any object of the vCon has a member no draft defines; such a member's name has no upper-case letter (snake case, not camel case; a hyphen is taken, as in the draft's own example); each extension name is a token, none twice but for case | 2.5, 4.1.3, 7.3.1, 7.4.1 | the reader, at every store, from release 0.6.0 ([members no draft defines](@/docs/storing-vcons.md#members-no-draft-defines)); which extension defines a member cannot be told, so one listed name is asked for; a tenant's `unlisted_members` at `accept` makes the member rules warnings |
| A placeholder dialog of a consultative call is a `recording` or an `incomplete` dialog | 4.5 | the reader, at every store, from release 0.6.0: a dialog with no content in the session a `consultation-start` or `consultative-transfer` event names |
| An attachment has `start` and an analysis has `type` | 4.6.2, 4.7.1 | the reader, at every store, in both drafts, from release 0.6.0 |
| What the draft asks with SHOULD and SHOULD NOT, as far as the vCon shows it: the members that should be present, the values that should be one of a list, a version 8 `uuid`, a Session Object for each role of a transfer, the time of a `channel-contributors` event, and the headers of a signed or encrypted vCon | 4 to 6.4 | the reader, from release 0.6.0: never refused, answered as [warnings](@/docs/storing-vcons.md#warnings) in the body of `POST /vcons` and `PUT /vcons/{uuid}` |
| A recording of two channels or more has a `parties` of one entry per channel | 4.5.4 | the reader, at every store, from release 0.6.0: the channels of an inline `base64url` body in WAV, FLAC, Ogg Opus, Ogg Vorbis or MP3 are counted from its header, and so are those of a file fetched for `url_fetch`; a recording in another format gets the warning `4.5.4-channels-unread`, since its channels cannot be counted without a decoder for it |
| The file at a `url` is the one its `content_hash` names, and a dialog or an attachment has `mediatype` where the file's HTTPS answer has no `Content-Type` | 2.4, 4.5.5, 4.6.6, 6.1 | the server, from release 0.6.0, for a tenant whose setting [`url_fetch`](@/docs/storing-vcons.md#files-at-a-url) is `require`: each file is fetched over HTTPS from the hosts the operator lists and checked before the vCon is stored. Fetching reaches out of the server to hosts the vCon names, so it is the tenant's and the operator's choice and off while unset; then a `content_hash` beside a `url` is checked for its form only. A `content_hash` beside an inline `body` is compared with it under `base64url` and `none`; a body under `json` has no bytes the draft names |
| `updated_at` is set when a vCon is modified | 4.1.6 | `vcon-server convert`, from release 0.6.0; `vcon::migrate` is a pure function and leaves the member to its caller |
| A redaction `type` that is not known is UNSPECIFIED | 4.8.2 | the `vcon` library, the masked view, exports, the console and the terminal UI |
| An encrypted vCon holds a signed vCon (signed first, then encrypted), whose `uuid` is the one in the unprotected header and which keeps every rule of its version | 6.3, 6.3.1 | the server, from release 0.6.0, for a tenant whose private key the operator gives in [`[decryption]`](@/docs/configuration.md#encrypted-vcons-a-tenant-s-key-opens): the vCon is decrypted in memory, checked as any vCon is, and its ciphertext stored as received |
| A vCon stored under earlier rules is read again, and a 0.4.0 one rewritten in 0.5.0 syntax as a new version | 4.1.1, Appendix A.1 | [`vcon-server recheck`](@/docs/command-line.md#recheck-stored-vcons), from release 0.6.0: it reports each stored vCon the rules of this release refuse and each 0.4.0 one `convert` would rewrite; `--apply` stores the rewrite of an unsigned one, the old version kept and the replace in the audit log |
| The rules are stated a second time, apart from the reader | 2, 4 | the [Lean model](@/docs/formal-model.md) states 113 of the reader's 122 rules of 0.5.0 from release 0.6.0 (of 115 in release 0.5.0), and the two agree on about 6,900 vCons; release 0.4.27 has 74 |

The server refuses every invalid vector of the
[conformance suite](@/docs/conformance.md) for -05, 177 vCons valid and
invalid from release 0.6.0 (151 in release 0.5.0).

### Stricter than the draft

An encrypted vCon with no `uuid` in its unprotected header is refused,
since the server could not file it, and so is a signed vCon whose header
`uuid` differs from the vCon's; the draft has a SHOULD for each (6.3.1,
6.2.2). `must_support`, which -05 does not define, is honored as
`critical` is. Where a rule can be read in two ways the stricter reading
is taken; [the vcon library](@/docs/library.md#the-rules-of-each-draft)
lists those.

### Not followed yet

Nothing the draft asks of a server that stores vCons. What is listed below
asks something of a vCon's producer, of whoever redacts, signs or hosts it,
or of a reader that holds a key the server is not given, and is not done
by the server for the reason given.

- **The vCon inside an encrypted vCon, without the tenant's key** (2, 4,
  6.3): only a recipient's private key opens a JWE. The server checks the
  vCon inside only when the operator gives it that key in `[decryption]`;
  without it, it can read only the JWE's own members.
- **String redaction** (4.1.16, 5.3, 5.4): choosing which strings of a
  conversation are PII to replace with `__REDACTED_REF_n` means reading
  and judging its content, which is whoever redacts it; the server never
  interprets the content of a vCon. Its one redaction is the erasure of a
  party at a client's request, which removes that party's content whole.
  The `vcon` crate's writer redacts strings for a producer.

### What the draft asks that is not done, by level

Section numbers are those of -05. What is not listed is checked by the
reader or done by the writer or the server. Each item asks something the
server cannot do, for the reason given.

MUST:

- **The unredacted vCon is encrypted and its URL restricted** (4.1.8, 6):
  this asks the one who keeps the unredacted vCon, and the host of its
  URL. A host elsewhere enforces its own access; the server, which holds
  no credentials of the parties, cannot tell who else may fetch a URL.
  An unredacted vCon stored in vcon-server is read only with a key of its
  tenant that holds the `read` scope, or the `legal` scope on the legal
  routes.
- **Signed first, then encrypted** (6.3), for a tenant without a key: the
  order is the writer's, and is checked by the server when it holds the
  tenant's key; without one, the plaintext is out of its reach.

SHOULD:

- **Signing when a vCon leaves a security domain, and signing a
  redaction** (4, 4.1.8, 6): the server returns, exports and backs up
  each vCon byte for byte as it was received, signed if its producer
  signed it; a signature of its own would change those bytes. Its one
  redaction, the erasure of a party, is not signed because a signed vCon
  cannot be changed without invalidating it (4.1.9): a signed erasure
  would stop the erasure of the next party who asks, which the law of
  many places requires. The `vcon` crate signs and encrypts for a
  producer.
- **`redacted_from` holds the `uuid` of the less redacted version**
  (4.1.8, 5): an erasure writes a new version under the vCon's own uuid
  and destroys the less redacted version, as the request asks; there is
  no other vCon to name, and naming the vCon itself would point to the
  data that was erased.
- **`amended_from` references the prior version** (4.1.9): an amendment
  is made by whoever adds to a vCon, and its `amended_from` comes with
  the vCon a client sends, where the reader checks it. The server's own
  writes are an erasure, a redaction marked `redacted_from`, and the 0.5.0
  rewrite of an unsigned 0.4.0 vCon by `recheck --apply`, which Appendix
  A.1 maps member for member and which keeps the vCon's uuid and the old
  version as history. The `vcon` crate writes `amended_from` for a
  producer.

Allowed, with no requirement keyword (2.3.2, 5.5):

- **Deriving a missing `encoding`** from the media type or the file name
  (2.3.2): the same section says `encoding` MUST be provided with a body
  that is not empty. The tolerance is for an application that uses the
  content; a server that stores the vCon as received would keep a vCon
  that breaks the MUST, so it refuses it and names the rule, and the
  producer adds the member.
- **Regenerating a vCon** so that no redaction shows (5.5): its goal is to
  hide that a redaction was done, which the server's audit log, kept for
  every vCon and every erasure, exists to show.
