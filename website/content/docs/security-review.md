+++
title = "Security reviews"
description = "The security reviews made of vcon-server, each with its date, what was reviewed, how it was tested, what it found and the pull requests that fixed it, and the checks that review every change."
weight = 84

[extra]
group = "project"
+++

This page records the security reviews made of vcon-server: what each
looked at, how, what it found, and where the fixes are. Each entry links
the pull requests that hold the evidence, but for the one of 2026-12-25: it was
private until the release with the fixes was out. The
[assurance case](@/docs/assurance-case.md) argues why the security
requirements are met; this page records the work that checked it.

The reviews of 2026-12-13 and 2026-12-25 were made under the maintainer's
direction by AI coding agents other than the ones that wrote the changes.
[AI_POLICY.md](https://github.com/NormB/vcon-server/blob/main/AI_POLICY.md)
says how AI coding agents take part in the work. Each finding of 2026-12-13 was
fixed in a pull request of its own.

These are reviews of chosen changes, not of all of them. The maintainer does
not read every change before it reaches `main`: a change merges when it has
passed every gate. CONTRIBUTING.md's
[code review](https://github.com/NormB/vcon-server/blob/main/CONTRIBUTING.md#code-review)
says which points a tool enforces and which only a review checks.

## How a change is reviewed

Each review below, but for the one of 2026-12-25, tested the merged change from
outside, as a user would meet it, beside reading its code:

- **The built binary, in full scenarios.** The release build runs the
  feature end to end against real services, and the result is read back
  with the server's own commands, such as `vcon-server check`.
- **Faults injected.** The change's code is broken on purpose, one fault
  at a time, and the tests must fail for each. A fault that survives is a
  missing test, which is then written.
- **Other implementations.** Cryptographic output is checked with
  libraries the code does not use.
- **Tampering.** Signed, encrypted and hash-chained data is changed and
  must be refused.
- **The old binary.** The previous release runs the same steps, which
  tells a regression from a fault that was there before.

## 2026-12-25: storage, tenants, the listener and the terminal UI

A private review of the code of 0.7.3, in two parts: the storage, the
PostgreSQL catalog, the tenants and the key rotation; and the listener, the
export, the sealed backups and the terminal UI. AI coding agents made it by
reading the source, and ran nothing; no person from outside the project took
part. It found no way for one tenant to read, change or delete another
tenant's data. All it found is fixed in 0.7.4.

| Rated | Found | Since |
|---|---|---|
| High | the bodies of requests held at once had no total | 0.1.0 |
| High | PostgreSQL: a server that had lost its lock stored vCons under a key that a rotation then removed | 0.4.6 |
| Medium | over HTTP/2, an answer that the client did not take kept its connection without a time limit | 0.1.0 |
| Medium | a date before 1677 or after 2262 in a vCon stopped the tenant's export to Parquet | 0.4.0 |
| Medium | a start removed the objects that an older catalog did not name before it found that the catalog was older | 0.1.0 |
| Medium | PostgreSQL: a tenant could be removed with a vCon or a legal hold that another server had just stored | 0.4.18 |
| Low | a very long line in a vCon stopped the terminal UI | 0.4.7 |
| Low | one tenant's changes held back the limits of other tenants on another server | 0.4.20 |

Three smaller points were fixed with them: the number of an export's manifest,
the report of `restore --salvage`, and the order in which `rekey master` makes
its files durable.

A third part looked at the repairs of 0.7.3 itself. It found these, fixed in
0.7.4 too:

| Rated | Found | Since |
|---|---|---|
| High | the memory that the values of a JSON text take had no bound | 0.1.0 |
| Medium | a list under consent held the tenant's catalog while it passed over any number of vCons | 0.7.3 |
| Low | `vcon` signed and encrypted for more signers and recipients than its reader takes | 0.7.3 |
| Low | `audit erasures-missing` took time by the length of the log times its erasures | 0.7.3 |
| Low | `audit erasures-missing --since --apply` could remove a subject set after the erasure | 0.7.3 |

The review did not reach the console's own code, the source of the HTTP
libraries, or the code that moves catalogs between SQLite and PostgreSQL.

## 2026-12-13: erasures a restore undid, metrics, JOSE algorithms, the push hook

Four changes merged on 2026-12-13 were reviewed together, on a built
server, against PostgreSQL 16 and 18, a real Prometheus 3.5.0 and release
0.4.25 ([#391](https://github.com/NormB/vcon-server/pull/391)).

| Change | Verdict | Found | Fixed in |
|---|---|---|---|
| [#381](https://github.com/NormB/vcon-server/pull/381) `vcon-server audit erasures-missing` | Signed off after the fixes | two faults no test caught; an exported log used without checking its hash chain; refusals by the fingerprint check not recorded | [#391](https://github.com/NormB/vcon-server/pull/391), [#392](https://github.com/NormB/vcon-server/pull/392) |
| [#383](https://github.com/NormB/vcon-server/pull/383) `GET /metrics` | Signed off after the fixes | one fault no test caught; three statements in the pages the server does not bear out | [#391](https://github.com/NormB/vcon-server/pull/391) |
| [#385](https://github.com/NormB/vcon-server/pull/385) the `vcon` crate's `aws-lc` feature | Signed off | the RSA key-size bounds held, but only a 1024-bit key was tested | [#389](https://github.com/NormB/vcon-server/pull/389) |
| [#386](https://github.com/NormB/vcon-server/pull/386) the pre-push hook's range | Signed off after the fix | a stranger's unsigned commit, fetched from another branch, was no longer refused on a push to `main` | [#390](https://github.com/NormB/vcon-server/pull/390) |

### #381: erasures a restore undid

- **The built binary.** `audit erasures-missing` was run, with and without
  `--apply`, on a data directory restored from a backup taken before the
  erasures, against an export of the log taken before the restore.
- **Faults injected.** Two survived: a deleted vCon in the restored data
  treated as not missing, and refused (non-2xx) `erase_party` records
  counted as erasures. With `--trust-index` and `--erase-shared` the second
  erased a party that had never been erased. #391 added a test for each,
  and each fails under its fault.
- **Tampering.** The command read the exported log as given. #392 checks
  the export's hash chain with the server's own verifier before any record
  is read. On the built binary it refuses a record pointed at another
  party, a record taken out, a cut head, and fingerprints stripped without
  new leaves. An export cut at its end cannot be told from a shorter log;
  the [backup page](@/docs/backup-and-restore.md) says so. #392 also
  records each refusal of the fingerprint check as `erase_party` 409 by the
  actor `restore`, as the store's own refusals are.

### #383: metrics for erasures and purges

- **A real scrape.** Prometheus 3.5.0 scraped the endpoint with a metrics
  key.
- **Every route.** A metrics key was sent to each of the 52 routes of the
  OpenAPI description. Every scoped route answers 403. It also reaches
  `/health`, `/key`, `/openapi.json` and `POST /mcp`, which lists it no
  tool: the pages had said it reaches `/metrics` alone, and #391 corrects
  them.
- **Faults injected.** A purge count kept for ever passed every test;
  #391 adds a test that a reading a minute old is read again.
- **The old binary.** Release 0.4.25 never reads a metrics key: it refuses
  the catalogs of schema version 17 first. The status page had said it
  answers such a key 503; #391 corrects it, and the canonical-number rule
  of the [audit log records](@/docs/audit-log-records.md).

### #385: the draft's JOSE algorithms

- **Two other libraries.** CI checks the output with jwcrypto
  ([#385](https://github.com/NormB/vcon-server/pull/385), the job
  `vcon's JOSE algorithms, checked with jwcrypto`). The review added a
  second, panva/jose 6.3.1 on Node 22, which opened the output made with
  each key size taken below.
- **Tampering.** The CI check changes one byte of the signature, payload,
  ciphertext or tag of each output, and each changed copy must be
  refused.
- **Key sizes.** Keys made by OpenSSL, through the `jose_interop` example:
  1024 and 2047 bits refused, 2048, 3073, 4096 and 8192 taken, 8193
  refused, as signing key and as recipient key. #389 adds the 2047, 8192
  and 8193-bit cases as tests, each seen to fail with its key swapped for
  one across the bound.

### #386: the pre-push hook

- **A real push.** Pushes to a local bare remote, beside
  `scripts/test-pre-push.sh`: a branch rebased over GitHub's merge commits
  is accepted, and an unsigned commit of the branch's own is still
  refused.
- **Found.** A stranger's unsigned commit, taken from another branch on the
  remote, was accepted onto `main`, which the hook before #386 refused.
  #390 checks every commit `main` lacks on a push to `main`; with that rule
  taken out, its new case in `scripts/test-pre-push.sh` fails.

## 2026-12-04: the post-quantum TLS page and the security pages

- An independent review, then a second one, of the
  [post-quantum TLS](@/docs/post-quantum-tls.md) page found statements
  that were wrong or lacked context. Each was checked again before it was
  changed: which releases agree on X25519MLKEM768, what PostgreSQL 17 and
  18 agree on (measured with `openssl s_client -starttls postgres`), forward
  secrecy, the FIPS module, and the AWS credential paths. The corrections
  are in [#345](https://github.com/NormB/vcon-server/pull/345).
- The [security](@/docs/security.md) and assurance pages were held to the
  code as built: SQLCipher's ciphers, the key wrapping, the audit logs'
  signed checkpoints and key expiry
  ([#346](https://github.com/NormB/vcon-server/pull/346)).

## 2026-12-03: the audit log's hash chain

The tamper-evident audit logs (hash tree, signed checkpoints, rollback
check) came with a TLA+ model of the chain and its checks, in
[`docs/formal`](https://github.com/NormB/vcon-server/tree/main/docs/formal)
([#325](https://github.com/NormB/vcon-server/pull/325)). Since
[#339](https://github.com/NormB/vcon-server/pull/339) the checkpoint tests
write traces that the model checks.

## The checks that review every change

Beside these reviews, every pull request passes the tests, CodeQL's
security queries (code scanning's `CodeQL` check is required on `main`),
OSV-Scanner and cargo-deny over the dependencies. A pull request that
changes the crates also runs AddressSanitizer and ClusterFuzzLite; every
push to `main` runs the fuzz targets, and one that changes the crates
runs Miri and AddressSanitizer too
([assurance case](@/docs/assurance-case.md#evidence)).
