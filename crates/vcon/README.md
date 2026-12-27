# vcon

A Rust library for [vCons](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/),
the IETF conversation-record format.

It reads and checks a vCon: which of the three forms it is in (unsigned,
signed or encrypted), whether it is gzipped, its uuid, whether it keeps
every rule of the vCon core draft it is written to, and whether it needs
extensions the caller does not support. If the vCon is refused, it says why.
Reading does no I/O and returns no bytes, so the caller can keep the body
exactly as received.

It also writes vCons, in `vcon::write`: an object model of the
vCon core draft (draft-ietf-vcon-vcon-core-05: sessions, events, dialogs,
analyses and attachments), written unsigned, gzipped, signed (a JWS) or
encrypted (a JWE). It writes the syntax of draft -05, `"vcon": "0.5.0"`; earlier releases wrote that of draft -04. The cryptography is the caller's, through the `Signer`,
`ContentEncrypter` and `KeyEncrypter` traits, or, with the `aws-lc`
feature, the draft's recommended algorithms: `Rs256`, `RsaOaep` and
`A256CbcHs512`, made with AWS-LC (or, with the `openssl` feature in its
place, with the system's OpenSSL). What the draft does not allow
is refused, with the JSON path at fault, and `read::inspect` reads every
output back. The examples are in the
[`vcon::write` documentation](https://docs.rs/vcon/latest/vcon/write/).

`migrate::to_0_5_0` rewrites an unsigned vCon in the syntax of draft -04
in that of draft -05, as Appendix A.1 of the draft describes, or says why
it cannot.

`read::fields` reads the members a Parquet export copies into clear columns:
`created_at`, `updated_at`, `subject`, each party's `tel`, `mailto` and
`name`, and the number of dialogs.

**Status: 0.7.4 released.** The API may change in
any release before 1.0.

[vcon-server](https://crates.io/crates/vcon-server) uses this crate to check
every vCon it receives.

## Example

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

## What it checks

- The body is gzip when its media type is `application/vcon+gzip` or it
  starts with the gzip magic number; inflation is bounded by `read::Limits`, and
  every gzipped layer inside a signed vCon shares the same bound.
- The body is exactly one JSON object, no object in it repeats a member
  name, and no JSON text read has more than `read::MAX_JSON_DEPTH` (64) arrays and
  objects open at once.
- The JSON values take at most `read::MAX_JSON_MEMORY` (64 MiB) of memory beside
  the text of their strings, in the body and every signed payload together. This
  is worked out from the text before it is parsed (`read::json_memory`), and
  more is refused as `read::Rejection::TooManyValues`. If another crate of your
  program turns on `preserve_order` of `serde_json`, small objects can take some
  2.5 times what is counted.
- A signed vCon has at most `read::MAX_SIGNATURES` (16) signatures in a layer,
  and an encrypted one at most `read::MAX_RECIPIENTS` (64) recipients. The
  refusals of more, `read::Rejection::TooManySignatures` and
  `TooManyRecipients`, hold the number found.
- The form, told from the members present: `payload` and `signatures` for a
  signed vCon (a JWS), `ciphertext` and `recipients` for an encrypted one (a
  JWE), and for an unsigned vCon any of `parties`, `dialog`, `analysis`,
  `attachments`, `sessions` and `events`. A body with the members of no
  form, or of more than one, is refused; `uuid` alone marks no form.
- The uuid, in RFC 9562 text form: from the vCon itself, from the innermost
  signed payload, or from the unprotected header of an encrypted vCon. A
  `uuid` in a JWS header must match the signed vCon's. Nested signed layers
  are read in a loop, at most `read::MAX_SIGNED_LAYERS` (64) of them; deeper
  nesting is `read::Rejection::TooDeep`.
- The members and headers of a signed or encrypted vCon, in every signed
  layer: each signature has `header` and `signature`, an `alg`, and `x5c`
  or `x5u` in `header`; an encrypted vCon has `unprotected`, `recipients`,
  `iv`, `ciphertext` and `tag`, with `alg` and `enc` each in a header the
  draft permits. A signature is judged by the syntax its vCon names in
  `vcon`: by section 6.2 of draft-ietf-vcon-vcon-core-05 for that draft's
  syntax (no `alg` of `none`, no parameter in both headers), by section
  5.2 of draft-ietf-vcon-vcon-core-04 for that one's (a `protected`
  member), and by either for a vCon that names none.
- Every rule of the draft the vCon is written to, for an unsigned vCon and
  for the vCon inside a signed one. The `vcon` member names the syntax
  version, and so the draft: draft-ietf-vcon-vcon-core-05 or
  draft-ietf-vcon-vcon-core-04. A vCon with no `vcon` member is taken when
  it keeps the rules of either, and any other version is refused.
  `vcon::rules` lists the rules of each draft, each under the section that
  states it; a broken one is `read::Rejection::Rule`, with the rule's id and
  a JSON Pointer to the place. Among them: `uuid` and `created_at` are
  present, every date is an RFC 3339 date and time, every index names an
  element of its array, and an Event Object has the members of its type.
  A signed vCon that names no version keeps the rules of one draft in both
  its signatures and its body.
- `critical` (and `must_support`, its earlier name) lists only extensions the
  caller supports. An encrypted vCon cannot be read, so only the uuid in its
  unprotected header is checked.

It does not verify signatures or decrypt.

## Links

- [Documentation](https://docs.rs/vcon)
- [Source](https://github.com/NormB/vcon-server/tree/main/crates/vcon)
- [vcon-server.com](https://vcon-server.com/)
- [AI policy](https://github.com/NormB/vcon-server/blob/main/AI_POLICY.md): how AI
  coding agents take part in the project

## License

Licensed under either of the [Apache License, Version 2.0](https://github.com/NormB/vcon-server/blob/main/LICENSE-APACHE)
or the [MIT License](https://github.com/NormB/vcon-server/blob/main/LICENSE-MIT),
at your option.
