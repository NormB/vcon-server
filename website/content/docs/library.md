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
example is the one in the module's documentation, which runs as a doc test:

```rust
use vcon::write::{Channel, Content, ContentHash, Date, Dialog, Parties, Party, Vcon};

let uuid = vcon::write::uuid_v8(1_655_833_980_000, 0x3e5, "vcon.example.com");
let created: Date = "2022-06-21T13:53:00-04:00".parse().expect("an RFC 3339 date");
let mut v = Vcon::new(uuid, created);
let alice = v.add_party(Party::new().name("Alice"));
let bob = v.add_party(Party::new().name("Bob"));
let hash = ContentHash::try_new("sha512", &[1, 2, 3]).expect("a hash");
v.add_dialog(
    Dialog::recording(Content::External {
        url: "https://example.com/call.mp3".to_owned(),
        hashes: vec![hash],
    })
    .parties(Parties::Channels(vec![Channel::One(alice), Channel::One(bob)])),
);
let json = v.to_json().expect("the vCon is valid");
assert!(
    json.starts_with(br#"{"uuid":""#),
    "the uuid is the first member"
);

// The same vCon gzipped, read back as vcon-server reads it.
let gzipped = v.to_gzip().expect("the vCon is valid");
let limits = vcon::read::Limits::new(1 << 20);
let found = vcon::read::inspect(&gzipped, None, &limits, &Default::default())
    .expect("what vcon::write writes, vcon::read reads");
assert!(found.gzip, "the body is gzipped");
assert_eq!(found.uuid, uuid, "with the uuid it was written with");
```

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
algorithms, and verifies or decrypts nothing.

CI checks the output with [jwcrypto](https://github.com/latchset/jwcrypto),
a JOSE library this crate does not use: it verifies each signature, opens
each recipient's copy of the encrypted vCon, and refuses each with one byte
changed.

The whole API, with each `Rejection` and what causes it, is on
[docs.rs](https://docs.rs/vcon). The crate's page is
[crates.io/crates/vcon](https://crates.io/crates/vcon).
