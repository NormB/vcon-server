+++
title = "The vcon library"
description = "Read, check and write vCons in your own Rust code with the vcon crate."
weight = 66

[extra]
group = "reference"
+++

`vcon` is the Rust library vcon-server uses to check every vCon it receives.
It reads and checks a vCon: which of the three forms it is in (unsigned,
signed or encrypted), whether it is gzipped, its uuid, and whether it needs
extensions the caller does not support. Reading does no I/O and returns no
bytes. The API may change in any release before 1.0.

This page describes vcon 0.4.27. In 0.1.0, the first release,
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
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "created_at": "2026-10-23T00:00:00Z",
  "parties": []
}"#;
let found = inspect(body, Some("application/vcon"), &limits, &supported)
    .expect("the body is a vCon");
assert_eq!(found.form, Form::Unsigned);
assert!(!found.gzip);
assert_eq!(found.uuid.to_string(), "01a07da8-c2bb-83e5-b9a2-279e0d16bc46");

// A vCon that needs an extension the caller does not support is refused,
// with the names it lists.
let needs = br#"{
  "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
  "created_at": "2026-10-23T00:00:00Z",
  "critical": ["example-extension"]
}"#;
assert_eq!(
    inspect(needs, None, &limits, &supported),
    Err(Rejection::UnsupportedCritical(vec!["example-extension".to_string()]))
);

// A body that is not a vCon is refused too.
assert_eq!(inspect(b"[]", None, &limits, &supported), Err(Rejection::NotJson));
```

## Write a vCon

`vcon::write` builds a vCon from the core draft's object model: the
constructor takes what the draft requires, and the rest is checked when the
vCon is written. `to_json` writes it unsigned and `to_gzip` gzipped;
`vcon::read::inspect` reads back either, with the same uuid. The caller
passes every uuid and time, so the output is the same on every run. This
example is the one in the module's documentation, which runs as a doc test.
It is written for the release after 0.4.27, which writes the syntax of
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

Releases up to 0.4.27 write the syntax of draft -04, `0.4.0`. The release
after it writes the syntax of draft -05 only: every vCon it writes has
`"vcon": "0.5.0"` as its first member. The writer's API changed with the
draft, with no alias for what was removed:

| 0.4.27 and earlier | After 0.4.27 |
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

An encrypted vCon is written as section 6.3 of that draft lays it out:
`enc`, `cty` and the vCon's `uuid`, in the lower-case hyphenated form, in
`unprotected`; each recipient's `alg` in its `header`; no protected header,
so no name is in two headers. A recipient's `encrypted_key` is left out
when its `KeyEncrypter` returns an empty key, as an algorithm that wraps no
key does (section 6.3.2); releases up to 0.4.27 wrote an empty string
there. Reading takes the `unprotected.uuid` of an encrypted vCon with or
without its hyphens, and `Inspection::uuid` is the same for both.

## Migrate a 0.4.0 vCon

`vcon::migrate::to_0_5_0`, after 0.4.27, gives the 0.5.0 vCon that an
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
same function on a file.

## Sign and encrypt with the draft's algorithms

The core draft recommends `RS256` for the signature, `RSA-OAEP` for each
recipient's copy of the content key and `A256CBC-HS512` for the content.
From 0.4.26, the crate's `aws-lc` feature, off by default, provides all
three, made with AWS-LC:

```toml
[dependencies]
vcon = { version = "0.4", features = ["aws-lc"] }
```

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

CI checks the output with [jwcrypto](https://github.com/latchset/jwcrypto),
a JOSE library this crate does not use: it verifies each signature, opens
each recipient's copy of the encrypted vCon, and refuses each with one byte
changed.

The whole API, with each `Rejection` and what causes it, is on
[docs.rs](https://docs.rs/vcon). The crate's page is
[crates.io/crates/vcon](https://crates.io/crates/vcon).
