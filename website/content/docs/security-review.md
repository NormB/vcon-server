+++
title = "Security reviews"
description = "How vcon-server is reviewed for security: what a review does, which parts were reviewed and when, and the checks that every change passes."
weight = 84

[extra]
group = "project"
+++

**Install the [latest release](https://github.com/NormB/vcon-server/releases/latest).
It contains the current security fixes.**

This page says how vcon-server is reviewed for security, which parts were
reviewed and when, and which checks every change passes. It does not say what a
review found: what had to be repaired is repaired in the latest release. The
[assurance case](@/docs/assurance-case.md) argues why the security
requirements are met.

To report a security problem, write privately, as the
[security page](@/docs/security.md#reporting-a-vulnerability) says.

## How a change is reviewed

These are reviews of chosen changes, not of all of them. The maintainer does
not read every change before it reaches `main`: a change merges when it has
passed every gate. CONTRIBUTING.md's
[code review](https://github.com/NormB/vcon-server/blob/main/CONTRIBUTING.md#code-review)
says which points a tool enforces and which only a review checks.

A review reads the code. Most also test the merged change from outside, as a
user would meet it:

- **The built binary, in full scenarios.** The release build runs the
  feature end to end against real services, and the result is read back
  with the server's own commands, such as `vcon-server check`.
- **Faults injected.** The change's code is broken on purpose, one fault
  at a time, and the tests must fail for each. Where they do not, a test is
  written.
- **Other implementations.** Cryptographic output is checked with
  libraries the code does not use.
- **Tampering.** Signed, encrypted and hash-chained data is changed and
  must be refused.
- **The old binary.** The previous release runs the same steps, to compare.

## What was reviewed

| Date | Parts | How |
|---|---|---|
| 2026-12-25 | the storage, the PostgreSQL catalog, the tenants and the key rotation; the listener, the export, the sealed backups and the terminal UI | by reading the source |
| 2026-12-13 | `vcon-server audit erasures-missing`; `GET /metrics`; the JOSE algorithms of the `vcon` crate; the pre-push hook | on a built server, against PostgreSQL 16 and 18 and a Prometheus 3.5.0, with faults injected and the release before |
| 2026-12-04 | the [post-quantum TLS](@/docs/post-quantum-tls.md) page, the [security](@/docs/security.md) page and the assurance case | each statement held to the code and to measured connections |
| 2026-12-03 | the audit log's hash tree, its signed checkpoints and the check at the start | with a TLA+ model, in [`docs/formal`](https://github.com/NormB/vcon-server/tree/main/docs/formal); the checkpoint tests write traces that the model checks |

The reviews of 2026-12-13 and 2026-12-25 were made under the maintainer's
direction by AI coding agents other than the ones that wrote the changes. In
that of 2026-12-25 no person from outside the project took part.
[AI_POLICY.md](https://github.com/NormB/vcon-server/blob/main/AI_POLICY.md)
says how AI coding agents take part in the work.

## The checks that review every change

Beside these reviews, every pull request passes the tests, CodeQL's
security queries (code scanning's `CodeQL` check is required on `main`),
OSV-Scanner and cargo-deny over the dependencies. A pull request that
changes the crates also runs AddressSanitizer and ClusterFuzzLite; every
push to `main` runs the fuzz targets, and one that changes the crates
runs Miri and AddressSanitizer too
([assurance case](@/docs/assurance-case.md#evidence)).
