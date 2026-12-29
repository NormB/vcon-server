+++
title = "The vcon library"
description = "Read, check and write vCons in your own Rust code with the vcon crate."
weight = 69

[extra]
group = "reference"
+++

`vcon` is the Rust library vcon-server uses to check every vCon it receives.
It reads and checks a vCon: which of the three forms it is in (unsigned,
signed or encrypted), whether it is gzipped, its uuid, and whether it needs
extensions the caller does not support. Reading does no I/O and returns no
bytes. The API may change in any release before 1.0. A program in C uses it
through [`libvcon`](@/docs/libvcon.md).

This page describes vcon 0.7.6. In 0.1.0, the first release,
`inspect`, `Inspection`, `Limits`, `Rejection`,
`MAX_SIGNED_LAYERS` and `MAX_JSON_DEPTH` are at the crate root rather than in
`vcon::read`, and limits are written `Limits { inflated: 1 << 20 }`.

New in 0.3.0, `vcon::write` writes vCons: an object model of the vCon core
draft, written unsigned, gzipped, signed (a JWS) or encrypted (a JWE). The cryptography is the caller's, through the `Signer`,
`ContentEncrypter` and `KeyEncrypter` traits. What the draft does not allow
is refused, with the JSON path at fault, and `read::inspect` reads every
output back. The examples are in the
[`vcon::write` documentation](https://docs.rs/vcon/latest/vcon/write/).

New in 0.4.0, `vcon::read::fields` reads the members a
[Parquet export](@/docs/export-parquet.md) copies into clear columns, from
an unsigned vCon or the vCon inside a signed one: `created_at`,
`updated_at`, `subject`, each party's `tel`, `mailto` and `name`, and the
number of dialogs. An encrypted vCon gives `None`.

## Add it

```sh
cargo add vcon
```

## Read and check a vCon

`vcon::read::inspect` takes the body, its media type if one came with it, a bound on gzip
inflation, and the extension names the caller supports in `critical`. It
returns the form, whether the body was gzipped and the uuid, or a `Rejection`
that says why the vCon is refused.

```rust
use std::collections::BTreeSet;

use vcon::Form;
use vcon::read::{Limits, Rejection, inspect};

// Gzip inflation in one body may produce at most this many bytes.
let limits = Limits::new(1 << 20);
// The extensions this caller supports in `critical`: none.
let supported = BTreeSet::new();

let body = br#"{
  "vcon": "0.5.0",
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "created_at": "2026-10-23T00:00:00Z",
  "parties": []
}"#;
let found = inspect(body, Some("application/vcon"), &limits, &supported)
    .expect("the body is a vCon");
assert_eq!(found.form, Form::Unsigned);
assert!(!found.gzip);
assert_eq!(found.uuid.to_string(), "01a07da8-c2bb-83e5-b9a2-279e0d16bc46");
// It leaves out nothing the draft asks for with SHOULD.
assert!(found.warnings.is_empty());

// A vCon that needs an extension the caller does not support is refused,
// with the names it lists.
let needs = br#"{
  "vcon": "0.5.0",
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "created_at": "2026-10-23T00:00:00Z",
  "parties": [],
  "extensions": ["example-extension"],
  "critical": ["example-extension"]
}"#;
assert_eq!(
    inspect(needs, None, &limits, &supported),
    Err(Rejection::UnsupportedCritical(vec!["example-extension".to_string()]))
);

// A body that is not a vCon is refused too.
assert_eq!(inspect(b"[]", None, &limits, &supported), Err(Rejection::NotJson));
```

### The rules of each draft

`inspect` holds an unsigned vCon, and the vCon inside a signed one, to
every rule of the draft it is written to. Its `vcon` member names the
syntax version: `"0.5.0"` is
[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/)
and `"0.4.0"` is
[draft-ietf-vcon-vcon-core-04](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/04/).
A vCon with no `vcon` member is refused, rule `4.1.1-present`, and any
other value is refused. This is so from 0.6.0; 0.5.0 took a vCon with no
`vcon` member when it kept the rules of either, and 0.4.27 checks the
form, `uuid`, `created_at` and `critical` only.

`vcon::rules` holds the rules: 122 of core-05 and 71 of core-04.
`rules::rules(version)` lists them in the order of the draft. Each has an
id, which is the section of the draft that states it and a word, such as
`4.3.8-button`; the kind of fault it finds; and a sentence that says what
it requires. `rules::check` judges a parsed vCon and answers the version
whose rules it keeps, or the first rule it breaks as a `Violation`: the
rule's id, its version and kind, and a JSON Pointer (RFC 6901) to the
member that is wrong or missing, such as `/events/0/button`.
`rules::violations` lists every rule of one version that a vCon breaks.
`inspect` refuses with `Rejection::Rule` and the `Violation`; the refusals
it had before keep their names: `MissingUuid`, `BadUuid`,
`MissingCreatedAt`, `BadCritical` and `UnsupportedCritical`.

Of the 122 rules of core-05, 113 have the ids of the
[Lean model](@/docs/formal-model.md), which states them apart from this
code, and a test compares the two on about 6,900 vCons. Two of the other
nine are on `must_support`, the name `critical` had before 0.4.0, which
core-05 does not have and the reader still reads; the model's page names
the rest. A second set of vectors compares `migrate::to_0_5_0` with the
model's migration.

### Relaxed rules and warnings

`read::inspect_allowing` is `inspect` with an `Allow`, the rules its
caller relaxes: `Allow::default().with_unversioned(true)` takes a vCon
with no `vcon` member when it keeps the rules of either draft, and
`with_unlisted_members(true)` takes a 0.5.0 vCon with a member no draft
defines that `extensions` does not account for (`4.1.3-members`,
`2.5-member-name`). `rules::check_allowing` does the same on a parsed
vCon. A relaxed rule that is broken becomes a warning, never a refusal.

`Inspection::warnings` lists, as `Violation`s, the relaxed rules a vCon
breaks and what core-05 asks with SHOULD or SHOULD NOT that it does not
do: `rules::advice(version)` lists those rules, and `rules::stated(version,
id)` finds the sentence of any rule or advice by id. A vCon of 0.4.0 has
no advice, since core-05 replaced its draft, but for the crate's own
note `4.3.4-channels-unread`. From 0.6.0.

Where a draft can be read in two ways, the stricter reading is taken, and
the rule's sentence says so. The ones a producer is most likely to meet:

- A body with the members of more than one form is refused, and `uuid`
  alone marks no form.
- A member with no "(optional)" mark is required: `vcon`, `type` in
  `redacted_from` and in a session reference, an attachment's `start` and
  an analysis's `type`.
- In a vCon that says `"0.5.0"`, a name that core-05 removed or renamed is
  refused: `redacted`, `amended`, a `transfer` or `recording-set` dialog,
  `party_history` and `originator` in a dialog. The reserved `group` is
  refused too.
- An index is a JSON number with no fraction and no exponent: `7.0` is not
  one.
- A date and its time are joined by `T`, not by a space.
- `button`, `transferee`, `transfer_target` and `consultation` are refused
  in an event of any other type, an extension's type included.
- A dialog's `session_id` that is an array follows its `parties` entry for
  entry.
- A value that only an extension can define, such as a dialog `type` the
  draft does not list, needs a name in `extensions`.
- A `content_hash` beside an inline `body`, with no `url`, is the hash of
  the body: of its decoded bytes under `base64url`, of its text under
  `none`. The draft defines the hash for a file at a `url`. SHA-512,
  SHA-384 and SHA-256 are compared; a `json` body and a file at a `url`
  are not.

- A recording of two channels or more needs a `parties` of one entry per
  channel, and one without `parties` is refused too. The channels of an
  inline `base64url` body are counted from its header: `vcon::media`
  reads WAV, FLAC, Ogg Opus, Ogg Vorbis and MP3 headers, decoding only
  the header's bytes, never the audio.

The reader fetches no `url`. From 0.6.0, `external::references` (and
`read::references` for a body as received, signed or not) lists the files
a vCon refers to, and `Reference::check` holds the bytes your code
fetched, with the answer's `Content-Type`, to every rule only the file can
judge: its hashes (`2.4-integrity`, one of SHA-512, SHA-384 or SHA-256
needed), the media type of a dialog or an attachment that has no
`mediatype`, and the channels of a recording; it answers the warnings, or
the rule broken, with the place. For the bytes your own code fetched, from 0.5.0
`ContentHash::matches` says whether they have one hash, and
`ContentHash::check` what every hash of a `content_hash` says of them:
`Verified`, `Differs`, or `Unverified` when no hash is of an algorithm the
crate computes. `ContentHash::sha512` makes the hash to write beside a
`url`. Core-05 leaves two cases open, and the reader does this:

- **A `content_hash` beside both a `url` and a `body`.** The hash is of
  the file at the URL, by section 2.2, so it is not compared with the
  body.
- **A `content_hash` beside a `json` body.** A JSON value has more than
  one text and the draft names no canonical one, so no bytes are hashed
  and the hash is checked for its form only.

### Redacted strings

A vCon of 0.5.0 may replace a substring of any of its strings with
`__REDACTED_REF_n` and describe it in `redacted_strings` (section 4.1.16
of the draft). `inspect` holds the array to its shape: an array of
objects, each with a `ref` that is a whole number from 1 to 99999 and that
no other entry has, and a `type` and an `orig` that are strings. Two
entries with one `ref` are refused, the stricter reading of "uniquely
identifies". A reference in the text is never refused: the draft says that
one with no entry is what the conversation held.

`vcon::read::RedactedStrings::of` reads the entries of a parsed vCon.
`pieces` cuts a string value into the text between references and the
references that have an entry, and `shown` writes the string for a person,
with `[redacted TYPE]` in place of each such reference. A reference is the
prefix and the longest run of digits after it, anywhere in the string, as
the writer has it; digits with a leading zero, more than five digits and a
number with no entry are text. A `type` the draft does not define, and no
`type`, are read as `UNSPECIFIED`, and the `orig` an entry may keep is
never written by `shown`. A vCon that says `"0.4.0"` has no redacted
strings: core-04 does not define the member.

With the entry `{"ref": 1, "type": "FIN_ID_NUM"}` alone, `shown` writes
the subject `Account __REDACTED_REF_1, not __REDACTED_REF_3` as
`Account [redacted FIN_ID_NUM], not __REDACTED_REF_3`; the type's own
documentation has the example, which runs as a doc test.

`vcon::read::fields` gives the subject and the parties' members in that
form, from 0.5.0.

## Write a vCon

`vcon::write` builds a vCon from the core draft's object model: the
constructor takes what the draft requires, and the rest is checked when the
vCon is written. `to_json` writes it unsigned and `to_gzip` gzipped;
`vcon::read::inspect` reads back either, with the same uuid. The caller
passes every uuid and time, so the output is the same on every run. This
example is the one in the module's documentation, which runs as a doc test.
It is written for 0.5.0, which writes the syntax of
[draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/)
([below](#the-object-model-of-draft-05)); 0.4.27 has no `Session` and writes
no `vcon` member:

```rust
use vcon::write::{
    Channel, Content, ContentHash, Date, Dialog, Parties, Party, Session, Vcon,
};

let uuid = vcon::write::uuid_v8(1_655_833_980_000, 0x3e5, "vcon.example.com");
let created: Date = "2022-06-21T13:53:00-04:00".parse().expect("an RFC 3339 date");
let mut v = Vcon::new(uuid, created);
let alice = v.add_party(Party::new().name("Alice"));
let bob = v.add_party(Party::new().name("Bob"));
let hash = ContentHash::try_new("sha512", &[1, 2, 3]).expect("a hash");
let call = v.add_dialog(
    Dialog::recording(Content::External {
        url: "https://example.com/call.mp3".to_owned(),
        hashes: vec![hash],
    })
    .mediatype("audio/x-mp3")
    .parties(Parties::Channels(vec![Channel::One(alice), Channel::One(bob)])),
);
v.add_session(Session::new().parties(vec![alice, bob]).dialog(vec![call]));
let json = v.to_json().expect("the vCon is valid");
assert!(
    json.starts_with(br#"{"vcon":"0.5.0","uuid":""#),
    "the version, then the uuid"
);

// The same vCon gzipped, read back as vcon-server reads it.
let gzipped = v.to_gzip().expect("the vCon is valid");
let limits = vcon::read::Limits::new(1 << 20);
let found = vcon::read::inspect(&gzipped, None, &limits, &Default::default())
    .expect("what vcon::write writes, vcon::read reads");
assert!(found.gzip, "the body is gzipped");
assert_eq!(found.uuid, uuid, "with the uuid it was written with");
```

### The object model of draft -05

Releases up to 0.4.27 write the syntax of draft -04, `0.4.0`. Release
0.5.0 writes the syntax of draft -05 only: every vCon it writes has
`"vcon": "0.5.0"` as its first member. The writer's API changed with the
draft, with no alias for what was removed:

| 0.4.27 and earlier | From 0.5.0 |
|---|---|
| `set_redacted(type, prior)`, `set_redacted_without_prior(type)`, written as `redacted` | `set_redacted_from(RedactionType, prior)`, `set_redacted_from_without_prior(RedactionType)`, written as `redacted_from` |
| `set_amended(prior)`, written as `amended` | `set_amended_from(prior)`, written as `amended_from` |
| `Vcon::redact(prior, uuid, "text", link)` | `Vcon::redact(prior, uuid, RedactionType, link)`; `RedactionType::Other` takes any other text |
| `Dialog::recording_set`, `recordings`, `in_recording_set`, `DialogType::RecordingSet` | `Session` and `Vcon::add_session`: a session names its dialog |
| `Dialog::transfer` and its `transferee`, `transferor`, `transfer_target`, `original`, `consultation`, `target_dialog`; `DialogType::Transfer` | `Event::consultation_start`, `blind_transfer`, `consultative_transfer`, `transfer_abandoned`, each taking a `Transfer` |
| `Dialog::party_history`, `PartyHistory`, the `Event` enum | `Vcon::add_event` with `Event::party`, `Event::keydown`, `Event::keyup`; `Event::channel_contributors` is new |
| `Dialog::originator` | `Session::originator` |
| `Dialog::try_placeholder(kind)` | `Dialog::new(DialogType::Recording)`, `Dialog::incomplete(Disposition::Failed)`, or `Dialog::empty()` for `{}` |
| `remove_dialog` leaves `{"type": ...}` | `remove_dialog` leaves the empty Dialog Object, `{}` |
| `set_member(name, value)` | `set_member(extension, name, value)` on every object |
| `Attachment::new` only | also `Attachment::of_sessions` and `.sessions(...)` |
| `Analysis` with `dialog` and `attachment` | also `.sessions(...)` and `.analyses(...)` |

What the writer checks, each refusal a `WriteError` with the JSON path at
fault:

- A vCon with a dialog or an event has a session (section 4.1.10):
  `NoSession`. Every index names an entry: `UnknownIndex`.
- An event has the members Tables 2 to 4 give its type. The constructors
  take what a type requires and set nothing it excludes; a party or key
  event in no session is `MissingParameter`.
- A `channel-contributors` event names a recording, and a channel the
  recording has when its `parties` says how many: `NotARecording`,
  `BadChannel`.
- A dialog has what Table 5 gives its type. Only the empty Dialog Object
  has no `type`.
- An attachment has a dialog or a session (section 4.6.4), and an analysis
  does not name itself (section 4.7.5): `SelfReference`.
- `extensions` lists the extension of every member and type that comes
  from one (section 4.1.3). An extension's dialog type, event type or
  session relation is given with the extension's name, like a member:
  `Dialog::extension`, `Event::extension`, `SessionReference::extension`.

Where the draft's text leaves a choice, the writer takes the stricter
reading:

- `mediatype` is a type, a `/` and a subtype, each a token of RFC 2045
  section 5.1, with any parameters after a `;`: `BadMediatype`.
- `did` is a DID as W3C DID 1.0 section 3.1 writes one. A DID URL, with a
  path, a query or a fragment, is refused: `BadDid`.
- An array in a dialog's `session_id` has the shape of the dialog's
  `parties`, entry for entry: `BadSessionIds`.
- Nothing the draft says SHOULD NOT be present is written: a `disposition`
  outside an `incomplete` dialog is refused, and no constructor of a party,
  key or transfer event takes a `dialog`.

`Vcon::redact_string` redacts a substring (section 4.1.16): it replaces the
substring with `__REDACTED_REF_n` in every string of the vCon and writes
the entry of `n` in `redacted_strings`, with the type given.
`Vcon::identify_string` does the same and keeps the substring in the
entry's `orig`. A substring redacted again keeps its `ref`. The strings
are the text values: the subject, the members of each object, text and
JSON bodies, urls and the values of extension members. Member names,
dates, uuids, content hashes, base64url bodies and the tokens of a `type`
are not searched. `Dialog::redacted_segments` writes the parts of a
recording whose sound or picture was rewritten (section 4.5.12).

The draft gives a reference as the regular expression
`__REDACTED_REF_[1-9][0-9]{0,4}$` and says it replaces a substring. The
writer reads it as the prefix and the longest run of digits after it,
anywhere in a string, and takes the stricter side of each choice:

- A substring that stands directly before a digit is refused, since the
  digit would be read as part of the `ref`, and so is one whose removal
  would leave literal digits that name an entry: `AmbiguousRedaction`.
- A `ref` that a string already holds as literal text, such as a
  transcript that quotes `__REDACTED_REF_3`, is given to no entry.
- An entry is written only while a string holds its reference, every
  entry has a `type`, and no `ref` is given twice. The substring after
  the 99999th is refused: `TooManyRedactions`.
- `redacted_segments` is written in a recording only. A text dialog, where
  the draft says it SHOULD NOT be present, is refused like an incomplete
  one, and a segment that ends before it starts is `BadRedactedSegment`.

`vcon::read` reads a vCon of either syntax as before.

Signing (a JWS) and encrypting (a JWE) take a `Signer`, or a
`ContentEncrypter` and a `KeyEncrypter`, that the caller provides; their
examples are in the
[`vcon::write` documentation](https://docs.rs/vcon/latest/vcon/write/).

A signature's `alg` is written in its protected header, beside `cty`, so
the signature covers it; `x5c` or `x5u` and `uuid` are in `header`, and no
name is in both
([draft-ietf-vcon-vcon-core-05](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/05/),
section 6.2.2), from 0.4.27; releases up to 0.4.26 wrote `alg` in
`header`. A `Signer` whose `alg` is `none`, in any letter case, is refused
with `WriteError::AlgNone`.
[Standards](@/standards.md#how-far-draft-05-is-followed) says what else of
draft -05 the crate follows, and what it does not.

An encrypted vCon is written as section 6.3 of that draft lays it out:
`enc`, `cty` and the vCon's `uuid`, in the lower-case hyphenated form, in
`unprotected`; each recipient's `alg` in its `header`; no protected header,
so no name is in two headers. A recipient's `encrypted_key` is left out
when its `KeyEncrypter` returns an empty key, as an algorithm that wraps no
key does (section 6.3.2); releases up to 0.4.27 wrote an empty string
there. Reading takes the `unprotected.uuid` of an encrypted vCon with or
without its hyphens, and `Inspection::uuid` is the same for both.

## Migrate a 0.4.0 vCon

`vcon::migrate::to_0_5_0`, from release 0.5.0, gives the 0.5.0 vCon that an
unsigned 0.4.0 vCon becomes by Appendix A.1 of draft -05, as JSON text. It
takes the body, plain or gzipped, and the limits and supported extensions
that `read::inspect` takes, and it reads its own result back with
`read::inspect` before it gives it.

A vCon the appendix gives no valid image is refused with a `MigrateError`
that names the member: a signed or an encrypted vCon, a `transfer` dialog
without `start`, `transferor`, `transferee` or `original`, a member 0.4.0
does not define when no extension is listed, and a vCon that breaks a 0.4.0
rule the migration rests on. The choices it takes where the appendix leaves
one open are those of the
[Lean model](@/docs/formal-model.md#migration-from-0-4-0), and
[`vcon-server convert`](@/docs/command-line.md#convert-a-0-4-0-vcon) is the
same function on a file, and then sets `updated_at` to the time it runs.

## Sign and encrypt with the draft's algorithms

The core draft recommends `RS256` for the signature, `RSA-OAEP` for each
recipient's copy of the content key and `A256CBC-HS512` for the content.
From 0.4.26, the crate's `aws-lc` feature, off by default, provides all
three, made with AWS-LC:

```toml
[dependencies]
vcon = { version = "0.6", features = ["aws-lc"] }
```

Since release 0.6.6, the feature `openssl` in its place makes the same three
with the system's OpenSSL, 3.5 or later. A build has one of the two: with
both it stops.

- `vcon::write::Rs256::from_pkcs8(key, chain)` signs with an RSA private
  key in PKCS #8 DER, named in each signature's header by its certificate
  chain (`x5c` or an https `x5u`).
- `vcon::write::RsaOaep::from_spki(key)` wraps the content key for one
  recipient, from an RSA public key in SubjectPublicKeyInfo DER.
- `vcon::write::A256CbcHs512::new()` makes a new 64-byte content key and a
  new initialization vector for each vCon.

Each is one of the traits `sign` and `encrypt` take. An RSA key under 2048
bits, or over 8192, is refused when it is loaded. These are the only part
of the crate that draws random numbers. Reading is unchanged:
`vcon::read::inspect` reads the signed and encrypted forms whatever their
algorithms, except a signature of a `0.5.0` vCon whose `alg` is `none`,
and verifies or decrypts nothing.

### Sign with ML-DSA

From release 0.7.0 the same features have the post-quantum signature of
[FIPS 204](https://csrc.nist.gov/pubs/fips/204/final), as
[RFC 9964](https://www.rfc-editor.org/rfc/rfc9964) uses it in a JWS:

- `vcon::write::MlDsa::from_pkcs8(key, chain)` signs with an ML-DSA private
  key in PKCS #8 DER, which says whether it is one of `ML-DSA-44`,
  `ML-DSA-65` or `ML-DSA-87`.
- `vcon::write::MlDsa::from_seed(alg, seed, chain)` signs with the 32-byte
  seed of a key, the `priv` of its JWK. `public_key()` is the JWK's `pub`.

The vCon draft recommends `RS256`, and a reader may not know ML-DSA. `sign`
takes more than one signer, so one vCon can carry a signature of each. The
library has no default: the caller names the signer. Encryption has no
post-quantum choice, since JOSE has no standard for one.

## Verify a signed vCon

From release 0.7.0, with either feature, `vcon::verify` says whether a key
you trust made one of a signed vCon's signatures:

- `TrustedKeys::from_jwks(text)` reads a JWK Set of public keys: `RSA`, `EC`,
  `OKP` on `Ed25519`, and `AKP` of ML-DSA.
- `allowing(&[Algorithm::MlDsa65])` leaves only the algorithms you name.
- `verify(&jws)` answers the first signature that verified, with its key's
  `kid` and its algorithm, or a `Failure` that says why none did.

From release 0.7.1 a signature or an encrypted vCon with a `crit` parameter
(RFC 7515, section 4.1.11; RFC 7516, section 4.1.13) does not verify or open.
The reason is `UnknownCrit` when it names an extension, since the library
knows none, and `MalformedCrit` when it is not as the RFC says. Reading with
`inspect` does not look at `crit`.

From release 0.7.4 a refusal for a number says it: `TooManySignatures`,
`TooManyRecipients` and `TooManyCritNames` hold how many there are, and their
text says how many are taken. `Rejection::detail()` gives the text that
vcon-server answers as `detail`.

A signature should name its key with `kid`. For one that does not, `verify`
tries the trusted key that its first `x5c` certificate holds, then the others
of its algorithm. From release 0.7.4 it tries at most 64 keys for one vCon,
beyond the first for each signature, and answers `KeysUntried` when that was
not enough.

vcon-server checks
[signed vCons](@/docs/configuration.md#signed-vcons) with the same code. The
certificates a signature names are not checked: the keys you name are the ones
that count.

CI checks the output with [jwcrypto](https://github.com/latchset/jwcrypto),
a JOSE library this crate does not use: it verifies each `RS256` signature, opens
each recipient's copy of the encrypted vCon, and refuses each with one byte
changed. The examples of RFC 9964 are tests of ML-DSA.

## Open an encrypted vCon

`vcon::decrypt` opens what `encrypt` writes, with a recipient's private
key, from release 0.6.0 and with the `aws-lc` feature:

- `vcon::decrypt::RsaOaepKey::from_pkcs8(key)` unwraps the content key
  with an RSA private key of 2048 to 8192 bits in PKCS #8 DER, for
  `RSA-OAEP` and `RSA-OAEP-256`; its `Debug` shows the key's size only;
- `vcon::decrypt::decrypt(jwe, &key, &[&A256CbcHs512::new()], &limits)`
  answers the plaintext, the signed vCon, inflated when it is gzip and
  zeroed when dropped, once its tag shows it authentic, or a
  `DecryptError` saying why not;
- `vcon::decrypt::open(jwe, uuid, ...)` also reads the vCon inside as
  `inspect_allowing` reads a received one, and refuses it unless it is
  signed (`BadJwe`) and its `uuid` is the unprotected header's
  (`UuidMismatch`).

The JWE is read in the General or the Flattened JSON Serialization. Each
recipient whose `alg` the key takes is tried in turn. vcon-server opens a
tenant's encrypted vCons this way when the operator gives it the tenant's
key; see
[encrypted vCons a tenant's key opens](@/docs/configuration.md#encrypted-vcons-a-tenant-s-key-opens).

The whole API, with each `Rejection` and what causes it, is on
[docs.rs](https://docs.rs/vcon). The crate's page is
[crates.io/crates/vcon](https://crates.io/crates/vcon).
