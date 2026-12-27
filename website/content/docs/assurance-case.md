+++
title = "Assurance case"
description = "Why vcon-server's security requirements are met: the threat model, the trust boundaries, how the design principles are applied, and how the common weaknesses are countered."
weight = 55

[extra]
group = "concepts"
+++

The claim: a vCon stored in vcon-server is readable only through a key
allowed to read it, and no copy of the data at rest, alone, gives anyone its
contents. This page sets out why that holds. The mechanisms are described on
the [security page](@/docs/security.md); this page argues from them.

## Threat model

What is protected:

- the vCons each tenant stores, and their earlier versions,
- the keys that open them: the master key, each tenant key and each data key,
- the API tokens that grant access, and the audit records of that access.

Who the server defends against:

- a client on the network without a valid key, or with a key used beyond its
  scopes;
- a tenant reaching for another tenant's data;
- an operator with an operator key, who manages tenants and keys but has no
  reason to read a vCon;
- someone who obtains the data directory, a backup of it, or the request log,
  without the master key or, with the root key in OpenBao or Vault, without
  the right to decrypt with the service's key;
- with [S3 storage](@/docs/s3-storage.md), someone who reads the bucket or
  holds the server's S3 key;
- with [sealed backups](@/docs/sealed-backups.md) (since 0.7.0), someone who
  obtains a backup and the master key or the transit key together, someone
  who takes over the server after the backup was made, and someone who
  changes, cuts or replaces a backup;
- crafted input: a malformed vCon, an oversized or deeply nested body, or a
  hostile request.

Out of scope: an attacker who holds both the data and the master key at the
same time, or a copy of the data and the right to decrypt with the transit
key that wraps its root (a sealed backup is no such copy without a
custodian's key), or who controls the host while the server runs. The table in
[What each theft gives](@/docs/security.md#what-each-theft-gives) says what
each stolen part gives.

## Trust boundaries

| Boundary | What crosses it | What guards it |
|---|---|---|
| Network to server | every HTTP request | TLS only (rustls; under the default `tls.profile = "hybrid"`, TLS 1.2 and 1.3 and the key-exchange groups X25519MLKEM768, X25519, secp256r1 and secp384r1 in that order, see [post-quantum TLS](@/docs/post-quantum-tls.md); under `"cnsa2"`, TLS 1.3 with TLS_AES_256_GCM_SHA384, ML-KEM-1024 and ML-DSA-87 only, see [the CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md)); a bearer key (or, from a browser, a session) on every API request, checked against its scopes and its expiry; the console's own files and its policy-report route take none |
| Tenant to tenant | nothing | each key belongs to one tenant; each tenant has its own tenant key and catalog |
| Operator key to vCons | nothing | an operator key holds `admin`, `metrics` or `inventory`, one of them, and can never reach a vCon |
| Server to disk | sealed bodies, wrapped keys, catalogs | AES-256-GCM bound to tenant, uuid and version; SQLCipher catalogs; the master key is never stored by the server |
| Server to a backup | what is on the disk: sealed bodies, wrapped keys, catalogs, and with a transit key `registry.key`, the root key as the service wrapped it | the same sealing; directories of mode 0700 and files of mode 0600; never the master key file. A backup with the right to decrypt opens, so the two are kept in [different hands](@/docs/openbao-transit.md#who-may-open-a-backup) |
| Server to a [sealed backup](@/docs/security.md#sealed-backups) (since 0.7.0) | one encrypted stream; in clear, its ids, number, claimed time, recipients and the name of the root key it needs | a key for each backup, wrapped with ML-KEM-1024 and ECDH P-384 for each custodian; AES-256-GCM chunks bound to their number and to the last one; ML-DSA-87 over the header and over a statement of every byte. The server keeps no key that opens it |
| Custodian to operator, in a restore | a data directory still encrypted under the master key | no command takes the seal key and the master key together; `check --restored` takes only the root key from the configuration |
| Server to the transit engine of OpenBao or Vault (since 0.6.2) | the root key and each tenant's key-encryption key, to be wrapped or unwrapped; no vCon, no uuid and no tenant key | TLS, with the certificate checked against `ca_file` or the system's authorities; a token whose policy allows encryption and decryption with one key |
| Server to an S3 bucket | sealed bodies only, named by random ids; no key and no uuid | TLS, with the certificate checked against the system's authorities or `storage.s3.ca_file`; the same AES-256-GCM sealing; a claim that keeps each bucket prefix to one data directory |
| Server to a [PostgreSQL catalog](@/docs/postgres-catalog.md) (preview) | catalog rows: sealed columns and HMACs of uuids; times, holds, counts and random ids in the clear, and each audit record's time, actor, action, version and status | TLS, with the certificate checked against `catalog.postgres.ca_file` or the system's authorities; with a password, SCRAM-SHA-256 with channel binding only; row-level security that gives a transaction only the rows of the tenant it names in `vcon.tenant` |
| Server to swap and core dumps | nothing | all memory locked (`mlockall`), core dumps off, each key in its own locked page |
| Server to browser | the console's pages and the data it shows | a content-security policy allowing only the console's own script; data shown as text |
| Host operator to data | commands run as the service account | the master key file (mode 0400) and the data directory (mode 0700), owned by that account, as [Getting started](@/docs/getting-started.md) sets them up |

## Secure design principles

- **Deny by default, complete mediation:** every API request needs a key
  (or, from a browser, a session), and every route checks the key's
  scopes; only the console's own files and its policy-report route
  (`POST /console/csp-report`) take no key, and they return no stored
  data. A request without the scope is refused with
  [`forbidden`](@/problems/forbidden.md) and recorded.
- **Least privilege:** six tenant scopes (`write`, `read`, `delete`,
  `legal`, `audit`, `tenant_admin`), each given only where needed; an operator key cannot
  read a vCon or make another operator key
  ([Tenants and keys](@/docs/tenants-and-keys.md)).
- **Separation:** each tenant's data is sealed under its own keys, and a
  sealed body moved to another tenant, uuid or version does not open.
- **Economy of mechanism:** one cryptographic library (AWS-LC, through
  `aws-lc-rs`; in a build with the cargo feature `openssl`, the system's
  OpenSSL) for the server's own cryptography and for TLS, called from one
  place in the source, and one
  construction for every encryption the server does itself (AES-256-GCM
  with a random nonce and the context bound in). The exceptions are
  SQLCipher, which encrypts the catalogs with the OpenSSL the build
  compiles in, and the PostgreSQL login (SCRAM-SHA-256) and the S3 request
  signatures (SigV4), which the `sha2` and `hmac` crates compute
  ([Security](@/docs/security.md#keys)).
- **Fail safe:** the server refuses to start if it cannot lock its memory,
  and refuses writes once a wrapping key nears the NIST nonce limit, until
  the key is rotated.
- **Accountability:** every request made with a key or a session, and
  every failed authentication, is recorded in the audit log, but for the
  [few that are not](@/docs/audit-logs.md#what-is-not-recorded) (health
  checks, failed authentications and MCP requests as counts per minute,
  reports of a broken console policy as counts); requests for the
  console's own files and for paths no route has are not recorded
  ([Audit logs](@/docs/audit-logs.md)). Each record is a leaf of its log's
  hash tree, and the server signs checkpoints of every log, so a change to
  a record shows against a copy of the checkpoints kept outside the
  server. The request log holds only a random request id, the method, the
  route template, the status and the time taken.

## Common weaknesses countered

| Weakness | Countered by |
|---|---|
| Missing or broken authentication (CWE-287, CWE-306) | a bearer key (or, from a browser, a session) on every API request, the console's own files and its policy-report route taking none; tokens stored only as SHA-256 and compared by it |
| Missing authorization (CWE-862, CWE-863) | scopes checked on every API route; tenant keys cannot hold `admin`; operator keys cannot reach vCons |
| Cleartext storage or transmission (CWE-312, CWE-319) | sealed bodies and encrypted catalogs on disk; TLS only on the wire |
| Weak or misused cryptography (CWE-327, CWE-330) | AES-256-GCM, HKDF-SHA256, HMAC-SHA256, SHA-256, Ed25519 and ML-DSA from AWS-LC; keys and nonces from its random generator; the catalogs' AES-256-CBC with HMAC-SHA512 from SQLCipher 4; none of these is MD5, SHA-1, RC4 or DES |
| Sensitive data in logs (CWE-532) | an audit record holds no vCon content, no token and no client address; the request log holds the route template, never the path ([Audit logs](@/docs/audit-logs.md)) |
| SQL injection (CWE-89) | catalog statements bind their values as parameters. The values written into a statement's text are ones the server makes and that hold no quote: a schema version number in a PRAGMA, and on PostgreSQL a tenant's id (32 hex digits) in `SET LOCAL vcon.tenant` and in one cursor; and a batch size in `FETCH`. Other statements built as text join fixed column and table names |
| Cross-site scripting (CWE-79) | the console shows server data as text, under a content-security policy with no inline code |
| Memory-safety errors (CWE-119, CWE-416) | Rust; the [unsafe code](@/docs/security.md#unsafe-code) is confined to C calls: the system's (the lock on all memory, the locked pages that hold keys, the malloc arena limit, an access check and the host name), SQLite's (its page cache at start and SQLCipher's key) and OpenSSL's (its configuration and its version; in a build on the system's OpenSSL, ML-KEM and a nonce too); and, outside the server, to the pointers a C program gives `libvcon`. A test holds the count of each file; the tests run under AddressSanitizer, and the locked-memory code and `libvcon` under Miri, with the data directory's lock and the secret-file rule |
| Uncontrolled resource use (CWE-400, CWE-674) | request bodies bounded by `limits.body`, and all the bodies held at once by `limits.body_memory` (since 0.7.4); gzip inflation by `limits.inflated`, the memory of a body's JSON values by 64 MiB (since 0.7.4), JSON nesting and signed layers to 64 deep; connections by `limits.connections` and the `limits.timeouts`; catalog and file threads by `limits.blocking_threads`; and, when configured, each key's and tenant's request rate by `[limits.rate]` and each tenant's storage by `[limits.quota]` ([Tenant limits](@/docs/tenant-limits.md)) |
| Malformed input (CWE-20) | the vCon reader refuses anything outside the format, with a problem document naming why |

## Evidence

- The tests, run on every pull request, on every push to `main` whose tree
  no pull request passed them on, and every night
  ([Development](@/docs/development.md)), with the test for each change
  written first.
- AddressSanitizer over the tests, and Miri over the unsafe code it can
  run, the locked-memory page and the border of `libvcon`, and over the data
  directory's lock and the secret-file rule, every night and on a pull
  request that changes such code; a red night stops the next release
  ([`sanitizers.yml`](https://github.com/NormB/vcon-server/blob/main/.github/workflows/sanitizers.yml);
  [Development](@/docs/development.md#unsafe-code-under-miri-and-addresssanitizer)
  lists what Miri cannot run, and why).
- Bounded proofs, by the Kani model checker, of the scope check, of the
  reader's form and `critical` decisions and of the offsets a sealed blob
  is read by, each checked to fail on a planted fault
  ([Development](@/docs/development.md#proofs) says what each covers and
  what it does not).
- Fifteen fuzz targets, over the vCon reader and its C interface, the request
  and query parsers, the configuration, tokens, ids, retention, a fleet's
  inventory, the sealed format and sealed backups, in CI and in
  ClusterFuzzLite
  ([`fuzz/fuzz_targets`](https://github.com/NormB/vcon-server/tree/main/fuzz/fuzz_targets)).
- CodeQL's security queries and clippy with warnings as errors, on every
  pull request, on every push to `main` whose tree no pull request passed
  them on, and every night. Code scanning's `CodeQL` check is required on
  `main`: a pull request with a new CodeQL alert in the code it changes
  does not merge until the alert is fixed or dismissed with its reason.
- The [security reviews](@/docs/security-review.md) made of changes, each
  with what it tested, what it found and the pull requests that fixed it.
- The [security policy](https://github.com/NormB/vcon-server/blob/main/SECURITY.md)
  for reporting what this page has missed, and the site's
  [security.txt](https://vcon-server.com/.well-known/security.txt) that
  points to it.
