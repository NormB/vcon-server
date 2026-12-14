+++
title = "Conformance vectors"
description = "The vCons that test a reader of the vCon core draft: valid ones it must take, invalid ones it must refuse, each citing the draft's section, and how vcon-server answers each."
weight = 69

[extra]
group = "reference"
+++

The directory
[`conformance/core-04/`](https://github.com/NormB/vcon-server/tree/main/conformance/core-04)
holds vCons that test a reader of
[draft-ietf-vcon-vcon-core-04](https://datatracker.ietf.org/doc/draft-ietf-vcon-vcon-core/04/).
Each one cites the section and the requirement it tests. The valid vCons
must be taken; the invalid ones must be refused. The vectors are files, and
any implementation can read them. vcon-server runs every one against its
own `POST /vcons` in CI, and the last section of this page says which ones
it does not refuse yet.

This is the first part of the
[conformance suite](@/docs/roadmap.md#milestones) the roadmap plans for
April 2027. It covers what a reader checks before it stores a vCon: the
three forms, gzip, `uuid`, `created_at` and `critical`. It does not yet
have a vector for each MUST and SHOULD of the draft, or a table of results
from other implementations. The vectors are in the repository from 0.4.26.

## What the directory holds

- `manifest.json`: one entry for each vector, described below.
- `valid/`: the vCons a reader must take, each in a file named for its id.
- `invalid/`: the vCons a reader must refuse.
- `keys/signer.pem`: the certificate of the key that signed the signed
  vectors. Its key is in each signed vector's `x5c` too, so a reader that
  verifies signatures can check them.
- `keys/recipient.jwk`: the RSA private key that opens the `encrypted`
  vector, as a JWK. It is a test key, published so that a reader can
  decrypt that vector. Never use it for anything else.
- `vcon-server.json`: this server's own gaps, one entry for each vector it
  does not answer as the draft asks, with the reason.

The signed vectors are signed with `RS256`. The encrypted vector is
encrypted with `RSA-OAEP` and `A256CBC-HS512`, the algorithms the draft
recommends.

## The manifest

`manifest.json` names the draft it tests and lists the vectors. Each entry
has these members:

| Member | What it holds |
|---|---|
| `id` | The vector's name, which is also its file's name without `.vcon` |
| `file` | The file, relative to the manifest |
| `section` | The section of the draft that the vector tests |
| `level` | The requirement's keyword: `MUST`, `SHOULD` or `MAY` |
| `level_inferred` | When `true`, the section has no keyword for this rule; `level` is inferred from what the section says |
| `requirement` | The requirement, quoted or summarized from the section |
| `media_type` | The `Content-Type` to send the vector with; when it is absent, send none |
| `gzip` | When `true`, gzip the file before sending it |
| `expect` | `accept` or `refuse` |
| `form` | For a vector to accept: `unsigned`, `signed` or `encrypted` |
| `problem` | For a vector to refuse: the problem type vcon-server answers with |
| `note` | What a reader may do otherwise and still conform |

A `problem` names one of vcon-server's
[problem types](@/problems/_index.md). Another
implementation maps them to its own errors. A vector to refuse with no
`problem` is one that vcon-server does not refuse yet.

## The vectors

Expected is `stored` for a vector to accept. For a vector to refuse, it is
`refused` and the problem type. A level marked inferred has no keyword in
its section.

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
| `no-form` | 5.4 | SHOULD | refused |
| `signed-and-encrypted` | 5.4 | SHOULD | refused, `ambiguous-form` |
| `not-an-object` | 3 | MUST (inferred) | refused, `not-json` |
| `not-json` | 3 | MUST (inferred) | refused, `not-json` |
| `duplicate-member` | 3 | SHOULD (inferred) | refused, `duplicate-member` |
| `gzip-media-type-not-gzip` | 6.2 | MUST (inferred) | refused, `bad-gzip` |
| `signed-payload-not-a-vcon` | 5.2 | MUST | refused, `bad-payload` |
| `signed-header-uuid-mismatch` | 5.2.2 | SHOULD | refused, `uuid-mismatch` |
| `signed-vcon-missing-created-at` | 4.1.5 | MUST | refused, `missing-created-at` |
| `encrypted-without-uuid` | 5.3.1 | SHOULD | refused, `missing-uuid` |
| `created-at-not-a-date` | 2.2 | MUST | refused |
| `signed-without-chain` | 5.2.2 | MUST | refused |

Three vectors test a SHOULD: `no-form`, `signed-header-uuid-mismatch` and
`encrypted-without-uuid`. Refusing them is this suite's choice, and their
entries say so in `note`: a reader that takes them still conforms.
vcon-server refuses an encrypted vCon with no unprotected `uuid`, which it
cannot file, and a header `uuid` that differs from the vCon's. It stores
`no-form`, as the last section says.

## Run the vectors against vcon-server

A test sends each vector to `POST /vcons` of a server, as its entry says. A
vector to accept must be stored (201). A vector to refuse must be refused
422 with the entry's problem type. The one exception is a vector listed in
`vcon-server.json`, which must still be stored. A gap therefore cannot be
closed without the list changing, and a new refusal cannot go unnoticed. A
second test reads each vector to accept with the `vcon` library and checks
its form and gzip against the entry. From a clone:

```sh
cargo test -p vcon-server --lib conformance_routes
```

CI runs both tests on every pull request. A third test,
`crates/vcon-server/tests/conformance_page.rs`, checks that every file has
an entry and every entry has its file, and that the tables on this page are
the same as the manifest and `vcon-server.json`.

## Run them against another implementation

Read `manifest.json`. For each entry, send or pass the file's bytes,
gzipped when `gzip` is `true`, with `media_type` when it is present. Then
compare what your implementation does with `expect`. The draft does not
define error codes. Compare a refusal with `problem` only if your
implementation names its errors the same way.

## What vcon-server does not check yet

vcon-server stores these vectors, although the draft says they are
invalid. Each is listed in `conformance/core-04/vcon-server.json`.

| Vector | Section | Why it is stored |
|---|---|---|
| `created-at-not-a-date` | 2.2 | created_at is checked for presence only; its value is stored as sent. |
| `signed-without-chain` | 5.2.2 | A signed vCon's headers are not checked for x5c or x5u. |
| `no-form` | 5.4 | A body with a uuid and created_at, but none of the members of a form, is stored as an unsigned vCon. |

Refusing them would change which vCons the server takes, and some
producers may already send such vCons. That change waits for a decision of
its own.
