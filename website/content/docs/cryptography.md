+++
title = "Cryptography"
description = "Every use of cryptography in vcon-server: the algorithm, the standard that approves it, and the library that runs it. How to build the server on the system's OpenSSL in place of AWS-LC, how to see which library a binary has, and what may be said about FIPS."
weight = 78

[extra]
group = "reference"
+++

This page lists each use of cryptography in the server: the algorithm, the
standard it is in, and the library that computes it. What the keys are and
what each one protects is on [security](@/docs/security.md).

**vcon-server is not FIPS validated.** Validation under FIPS 140-3 is given
to a cryptographic module, never to a program that uses one, and no release
or build described here runs its cryptography in a validated module.
"Approved" below means that a NIST standard has the algorithm, and no more.

## Which library runs it

A build has exactly one library for its own cryptography, chosen when it is
compiled. A build with both, or with none, stops with an error.

| What differs | `aws-lc`, the default | `openssl`, since release 0.6.6 |
|---|---|---|
| Library | AWS-LC, compiled in | OpenSSL 3.5 or later, the system's |
| Release binaries and `cargo install` | yes | no: [build it yourself](#build-it-on-openssl) |
| Who updates the library | a new release of vcon-server | your distribution |
| The catalogs' SQLCipher | a second library: an OpenSSL compiled in | the same OpenSSL |

Data moves freely between the two: no stored format names a library, and CI
reads with each build what the other wrote.

Since release 0.6.6, `vcon-server --version` names the library on a second
line. A release binary prints:

```text
vcon-server <version>
cryptography: AWS-LC; catalogs: OpenSSL 4.0.4 1 Dec 2026
```

A build on OpenSSL names one library twice, here on Debian 13:

```text
vcon-server <version>
cryptography: OpenSSL 3.5.10 1 Dec 2026; catalogs: OpenSSL 3.5.10 1 Dec 2026
```

`vcon-server -V` prints the first line alone. The summary line of
[`check`](@/docs/command-line.md#checking) has the same two names, `crypto`
and `openssl`.

## Uses and standards

A = approved; N = in no NIST standard; – = not used for protection.

| Use | Algorithm | Standard | State | Run by |
|---|---|---|---|---|
| Bodies, tenant keys and data keys at rest; sealed columns of the PostgreSQL catalog | AES-256-GCM, a random 96-bit nonce made by the library | [FIPS 197](https://csrc.nist.gov/pubs/fips/197/final), [SP 800-38D](https://csrc.nist.gov/pubs/sp/800/38/d/final) 8.2.2 | A | the build's library |
| Catalog keys, column keys, fingerprint keys from a parent key | HKDF with SHA-256 | [SP 800-56C](https://csrc.nist.gov/pubs/sp/800/56/c/r2/final) | A as a function; that standard is written for shared secrets, not for stored keys | the build's library |
| Values the PostgreSQL catalog is searched by; an erased party's fingerprint; since release 0.7.4 the cursor of a list under consent that ends early, under a key made from the tenant's | HMAC with SHA-256 | [FIPS 198-1](https://csrc.nist.gov/pubs/fips/198-1/final) | A | the build's library |
| Token hashes, session ids, the audit logs' hash trees | SHA-256 | [FIPS 180-4](https://csrc.nist.gov/pubs/fips/180-4/upd1/final) | A | the build's library |
| `content_hash` of the files a vCon refers to | SHA-512, SHA-384, SHA-256 | FIPS 180-4 | A | the build's library |
| Signed audit checkpoints | Ed25519 | [FIPS 186-5](https://csrc.nist.gov/pubs/fips/186-5/final) | A | the build's library |
| | ML-DSA-44, ML-DSA-65, ML-DSA-87, since release 0.7.0 | [FIPS 204](https://csrc.nist.gov/pubs/fips/204/final) | A | the build's library |
| Signatures of signed vCons | RS256, ES256, ES384, EdDSA (Ed25519) | FIPS 186-5 | A | the build's library |
| | ML-DSA-44, ML-DSA-65, ML-DSA-87, since release 0.7.0 | FIPS 204 | A | the build's library |
| Encrypted vCons opened with a tenant's key | RSA-OAEP with SHA-1 or SHA-256; A256CBC-HS512 | [SP 800-56B](https://csrc.nist.gov/pubs/sp/800/56/b/r2/final); [SP 800-38A](https://csrc.nist.gov/pubs/sp/800/38/a/final), FIPS 198-1 | A; the draft names RSA-OAEP with SHA-1 | the build's library |
| Sealed backups, since release 0.7.0: a key for each recipient | ML-KEM-1024 and ECDH on P-384, both | [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final), [SP 800-56A](https://csrc.nist.gov/pubs/sp/800/56/a/r3/final) | A | the build's library |
| | the two joined by the one-step KDF with HMAC-SHA-384 | SP 800-56C, [SP 800-227](https://csrc.nist.gov/pubs/sp/800/227/final) 4.6.2 | A | the build's library |
| | the backup's own keys from the KDF in counter mode with HMAC-SHA-384 | [SP 800-108](https://csrc.nist.gov/pubs/sp/800/108/r1/upd1/final) | A | the build's library |
| | AES-256-GCM, a random 96-bit nonce made by the library | FIPS 197, SP 800-38D 8.2.2 | A | the build's library |
| | signed with ML-DSA-87; hashes with SHA-384 | [FIPS 204](https://csrc.nist.gov/pubs/fips/204/final), FIPS 180-4 | A | the build's library |
| | a key file's passphrase: PBKDF2 with HMAC-SHA-512 | [SP 800-132](https://csrc.nist.gov/pubs/sp/800/132/final) | A | the build's library |
| Keys, nonces, tokens and ids | the library's random generator | [SP 800-90A](https://csrc.nist.gov/pubs/sp/800/90/a/r1/final) | A | the build's library |
| TLS records | AES-128-GCM, AES-256-GCM | FIPS 197, SP 800-38D | A | the build's library |
| | ChaCha20-Poly1305, under `hybrid` | none | **N** | the build's library |
| TLS key exchange | X25519MLKEM768 | [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final), [SP 800-227](https://csrc.nist.gov/pubs/sp/800/227/final) | A for its ML-KEM half | the build's library |
| | secp256r1, secp384r1 | [SP 800-56A](https://csrc.nist.gov/pubs/sp/800/56/a/r3/final) | A | the build's library |
| | X25519 alone, under `hybrid` | none | **N** | the build's library |
| | SecP256r1MLKEM768, with `tls.allow_classical_tls = false` | FIPS 203, SP 800-56A | A | the build's library |
| | ML-KEM-1024, under `cnsa2` | FIPS 203 | A | the build's library |
| The certificate and keys `cert create` makes (since 0.6.6) | ECDSA on P-256 with SHA-256 | [FIPS 186-5](https://csrc.nist.gov/pubs/fips/186-5/final) | A | the build's library |
| | ML-DSA-65 or ML-DSA-87, since release 0.7.1 | [FIPS 204](https://csrc.nist.gov/pubs/fips/204/final) | A | the build's library |
| TLS certificates | ECDSA, RSA from 2048 bits, Ed25519 | FIPS 186-5 | A | the build's library |
| | ML-DSA-44, ML-DSA-65, ML-DSA-87 | [FIPS 204](https://csrc.nist.gov/pubs/fips/204/final) | A | the build's library |
| The local catalogs | AES-256-CBC, HMAC with SHA-512 | SP 800-38A, FIPS 198-1 | A | SQLCipher, on OpenSSL |
| PostgreSQL password login | SCRAM-SHA-256: HMAC, PBKDF2 | FIPS 198-1, [SP 800-132](https://csrc.nist.gov/pubs/sp/800/132/final) | A | the Rust crates `sha2` and `hmac` |
| S3 request signatures | HMAC with SHA-256 | FIPS 198-1 | A | the Rust crates `sha2` and `hmac` |
| MCP session ids; the nonce of the PostgreSQL login | ChaCha20 as a random generator | none | **N**; it makes no key | the Rust crate `rand` |
| S3 checksums; a version 8 uuid | CRC, MD5, SHA-1 | | – | Rust crates |

`vcon-client` is a program of its own, always on AWS-LC: it has the three TLS
profiles, and hashes its journal with the Rust crate `sha2`.

The two rows of TLS marked **N** leave with
`tls.profile = "approved"`, since release 0.6.6, which
[becomes the default later](@/docs/post-quantum-tls.md#the-coming-default).

**What a build on OpenSSL does not run there.** S3 request signatures, the
PostgreSQL password login and the two rows under it use other code, as the
last column says. For the login, a client certificate
(`catalog.postgres.client_cert_file`) in place of a password leaves it to
TLS.

## Post-quantum or classical

A quantum computer large enough would break RSA, elliptic curves and
Diffie-Hellman. What is encrypted with them can be recorded today and read
then; a signature is safe until then. This is what each use has:

| Use | Post-quantum | What stays classical, and why |
|---|---|---|
| TLS key exchange | X25519MLKEM768 (FIPS 203), offered first under every profile but `cnsa2`, which takes ML-KEM-1024 alone | `hybrid` and `approved` still take a peer that has only a classical group, unless [`tls.allow_classical_tls = false`](@/docs/post-quantum-tls.md#refuse-a-classical-key-exchange) (since release 0.7.1). `cnsa2` refuses it |
| TLS certificates | ML-DSA (FIPS 204), the server's own and a peer's | RSA and ECDSA certificates are accepted too, since Let's Encrypt does not issue ML-DSA ones yet. `cnsa2` takes ML-DSA-87 alone |
| Signed vCons | ML-DSA, since release 0.7.0 | `RS256`, which the vCon draft recommends, `ES256`, `ES384` and `EdDSA` count unless [`signatures.algorithms`](@/docs/configuration.md#post-quantum-signatures) leaves them out |
| Signed audit checkpoints | ML-DSA, since release 0.7.0, with [`audit.signature_algorithm`](@/docs/audit-logs.md#the-signature-of-a-checkpoint) | Ed25519 is the default: its signature has 64 bytes, and one of ML-DSA-65 has 3309 |
| Encrypted vCons | none | RSA-OAEP wraps the content key. JOSE has no standard for ML-KEM: the IETF draft that was to bring one covers COSE alone since July 2026 |
| Sealed backups | ML-KEM-1024 for the key and ML-DSA-87 for the signature, since release 0.7.0 | ECDH on P-384 stands beside ML-KEM: who would open the seal must break both |
| Data at rest | AES-256 and SHA-2, which a quantum computer weakens and does not break | |
| Release signatures | none | the releases are signed through Sigstore, with ECDSA |

## Build it on OpenSSL

**Purpose:** a server whose TLS, data at rest and catalogs all use the
OpenSSL of the system, which the distribution updates.

**Prerequisites:** release 0.6.6 or later; OpenSSL 3.5 or later
with its headers, which Debian 13 (`libssl-dev`), AlmaLinux 9
(`openssl-devel`) and Fedora 44 have, and Debian 12 and Ubuntu 24.04 do not;
and what [build from source](@/docs/install.md#build-from-source) asks for.

**Steps:** on Debian 13, in a clone of the repository:

<!-- docs-test: skip CI's job "server on OpenSSL (Debian 13)" builds it with these features -->
```sh
sudo apt-get install -y libssl-dev pkg-config
cargo build --release --locked -p vcon-server --no-default-features --features openssl,s3,tui,postgres,fleet
```

**Verify:**

<!-- docs-test: skip it needs the build above -->
```sh
./target/release/vcon-server --version
ldd target/release/vcon-server | grep libcrypto
```

The first prints `cryptography: OpenSSL` with a version from 3.5 on, and the
second one line with `libcrypto.so.3`.

**Undo:** install a release binary again. The data needs no change.

| What you see | Why | What to do |
|---|---|---|
| `vcon-server: this build needs OpenSSL 3.5 or later, and the system's is OpenSSL 3.0.17 1 Jul 2025` | The program runs on another system than it was built on | Run it on a system with OpenSSL 3.5 or later, or use a release binary |
| The dynamic linker says ``version `OPENSSL_3.5.0' not found`` | The same | The same |
| The build says `the cargo features aws-lc and openssl are both on` | The default features are on | Add `--no-default-features`, and name the features you want |
| The build says `needs a cryptographic library` | `--no-default-features` without a library | Add `aws-lc` or `openssl` to `--features` |

The server reads no `openssl.cnf` in either build, and no provider that one
names. So a system set to use a FIPS provider does not make this server use
it.

## What changes with the library

Accepted and refused are the same in both builds: tests hold each to the same
answer on changed, cut and foreign signatures, keys and sealed values. Two
rules are the server's own, since the libraries differ there: an Ed25519 key
of small order, and an RSA key with an exponent of more than 33 bits, are
refused as trusted keys.

Every call to a library is in one place in the source, `crypto.rs` of the
crates `vcon-server` and `vcon`, and a test refuses a library's name
elsewhere.
