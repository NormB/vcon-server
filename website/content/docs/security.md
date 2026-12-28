+++
title = "Security"
description = "The key hierarchy, what is encrypted with what, how the process protects keys in memory, and what an attacker gets from each thing they might steal."
weight = 54

[extra]
group = "concepts"
+++

**Install the [latest release](https://github.com/NormB/vcon-server/releases/latest).
It contains the current security fixes.**

## Keys

```text
master key (32-byte file, never stored by the server)
├── wraps each tenant key            AES-256-GCM, bound to the tenant id
│   ├── wraps each version's data key AES-256-GCM, bound to tenant, uuid and version
│   │   └── seals that version's body AES-256-GCM, bound to tenant, uuid and version
│   └── derives the tenant catalog key HKDF-SHA256
└── derives the server catalog key     HKDF-SHA256 → server.sqlite
```

- Every key is 256 bits from the system's random source.
- Every encryption the server does itself uses AES-256-GCM with a random
  96-bit nonce, and binds its context in the associated data: a sealed
  body moved to another [tenant](@/docs/glossary.md#tenant), uuid or version does not open.
- A wrapping key is retired before it can wrap 2^32 keys, the limit NIST SP
  800-38D sets for random nonces: writes are refused with
  [`limit-reached`](@/problems/limit-reached.md) (or
  [`master-key-limit`](@/problems/master-key-limit.md)) until the key is
  rotated.
- Each wrap of a tenant key is counted before it is made. A server counts
  a tenant key's wraps 64 at a time, in a commit that is on disk before
  the first of them is made, so a crash or a restart leaves at most 63
  wraps per server counted and never made: the key reaches its limit
  sooner, never later. The refusal at 2^32 acts on that count, and no
  block is counted past 2^32. From 2^31 on, the key is warned about in
  the log, by `check` and on `GET /metrics`
  ([Operations](@/docs/operations.md#key-rotation)).
- [Catalogs](@/docs/glossary.md#catalog) are SQLCipher 4 databases keyed with HKDF-SHA256 of their parent
  key (no salt, info `vcon-server/v1 catalog`), with `secure_delete` on.
  SQLCipher encrypts each page with AES-256-CBC and an HMAC-SHA512, through
  the OpenSSL that the build compiles in. That
  OpenSSL reads no `openssl.cnf` and no provider of the host. With the
  [PostgreSQL catalog](@/docs/postgres-catalog.md) preview the catalogs are
  rows of the database instead, whose sensitive columns are sealed or kept
  as an HMAC.
- [Cryptography](@/docs/cryptography.md) lists each use with its standard,
  and how to build the server on the system's OpenSSL instead. In the
  release binaries, the server's own encryption, key derivation, HMACs,
  hashes and
  [checkpoint](@/docs/glossary.md#checkpoint) signatures use AWS-LC, through `aws-lc-rs`, and TLS uses
  rustls with AWS-LC as its provider. AWS-LC also makes the random nonce of
  each sealed value, inside the call that encrypts. Other code computes the
  rest: SQLCipher (above); the PostgreSQL
  client's SCRAM-SHA-256 login and TLS channel binding
  (`postgres-protocol`, `tokio-postgres-rustls`); and the S3 client's
  request signatures and checksums (`aws-sigv4`, `aws-smithy-checksums`).
  These use the RustCrypto `sha2`, `hmac`, `sha1` and `md-5` crates.
- The root of the hierarchy is held by a key-wrapping backend,
  `key_wrap.backend`: `file`, the [master key](@/docs/glossary.md#master-key) file; or, since 0.6.2, a key in
  the transit engine of OpenBao or HashiCorp Vault (`openbao-transit`,
  `vault-transit`; see [keep the root key in OpenBao or Vault](@/docs/openbao-transit.md)).
  With a transit key, the root is a random key that the service wraps,
  kept in `registry.key`, and each tenant key is wrapped under a random key
  of its own that the service wraps, bound to the tenant (the engine's
  associated data, `vcon-server/v1 tenant <id>`) as well as by the local
  AES-256-GCM wrap. The transit key never leaves the service. What
  `registry.key` shows and what it opens is
  [below](#registry-key-and-a-backup-that-holds-it). The keys'
  base64, sent and received, is built in buffers the server zeroes and an
  unwrapped key goes straight to its locked page; the copies the HTTP and
  TLS libraries make on the way are freed without being zeroed, and kept
  out of swap by the locked memory below. The cryptography of the wrap is
  the service's; a FIPS-validated module there covers that wrap only. A
  KMS or HSM backend over PKCS#11 or a cloud KMS is planned (see
  [the 1.0 checklist](@/docs/production-checklist.md#keys-kept-in-a-kms-or-an-hsm)).

### registry.key, and a backup that holds it

With the root key in OpenBao or Vault, `registry.key` holds the root key as
the service encrypted it, never in clear: 32 random bytes under the
service's key, bound to the associated data `vcon-server/v1 registry`. The
file is as strong as the service's key. With the type `aes256-gcm96` that
[the how-to](@/docs/openbao-transit.md#make-the-key-and-the-token) makes,
that is AES-256-GCM; the server does not check the type, so a key of a
weaker type wraps the root more weakly.

- **What it shows without the service:** the kind of the service, the mount
  and name of its key, and the key version, as in `vault:v1:`. Not its
  address, no tenant and no [vCon](@/docs/glossary.md#vcon). Name the key so that the name tells
  nothing.
- **What it opens with the service:** everything in the same copy. Since
  0.6.5 `vcon-server backup` copies it, since the copy cannot be opened
  without it. A copy made with `tar` or a snapshot always held it.
- **So a backup and the right to decrypt belong in different hands**, as a
  data backup and the master key file do. See
  [who may open a backup](@/docs/openbao-transit.md#who-may-open-a-backup).
- **Its mode is 0600** in the data directory and in the backup.
  A `registry.key` that other users may read or change, or that another
  account owns, is refused, by the rule for
  [every file that holds a secret](@/docs/configuration.md).

Tests hold a backup to this: no root key, tenant key or catalog key is in
any of its files in clear, and with a master key file, the master key is
not in it.

## In memory

- At start the process locks all its memory (`mlockall`), so no key or body
  is ever written to swap, and refuses to start if it cannot.
- It turns core dumps off (`RLIMIT_CORE` 0 and not dumpable), so a crash
  writes no memory to disk.
- Each key lives in its own locked page, excluded from core dumps, and is
  zeroed when dropped.

## On the wire

HTTPS only, on every listener: the API, [MCP](@/docs/glossary.md#mcp), the console, `/health` and
`/metrics` share one, and the [operator listener](@/docs/operator-listener.md)
is the other. There is no plain HTTP mode and no option for one: without a
certificate the server does not start. A reverse proxy on the same machine
reaches it over HTTPS too. The clients `mcp`, `tui` and `fleet inventory`
refuse an address that is not `https://`, and follow no redirect to one.

That holds on one machine as well. Any local program can take the server's
port while the server is down, and would be handed the tokens and the vCons.
A container or an SSH tunnel makes "the same machine" uncertain: what answers
on the loopback address may be somewhere else.

The server's own requests go over HTTPS, with two exceptions, and since 0.6.6
each start logs a warning for each one in use:

- **A service whose table sets `allow_http = true`:** an S3 service or a
  transit engine on this machine, for a test. From 0.7.0 an address of
  another machine is refused for every such table. See
  [plain HTTP to a test service](@/docs/configuration.md#plain-http-to-a-test-service).
- **The credentials of an AWS role**, when `storage.s3` or `export.s3` has no
  `access_key_id`. The AWS credential chain reads them from the instance's or
  the task's metadata service, at a link-local address, over plain HTTP: AWS
  offers no HTTPS there. To avoid it,
  set `access_key_id` and its secret file.
  `AWS_EC2_METADATA_DISABLED=true` in the server's environment turns off the
  request to the EC2 service, for a server that gets its credentials another
  way, such as web identity over HTTPS.

TLS is rustls with its safe default protocol versions (TLS 1.2 and 1.3),
with HTTP/2 and HTTP/1.1. By default (`tls.profile = "hybrid"`), every TLS
connection the server makes offers the [hybrid](@/docs/glossary.md#hybrid) key exchange X25519MLKEM768
first, and its listeners agree on it with a client that offers it; a
peer without it gets a classical group: see
[post-quantum TLS](@/docs/post-quantum-tls.md). Since release 0.6.6,
`tls.profile = "approved"` leaves out the two algorithms no NIST standard
approves, X25519 alone and ChaCha20-Poly1305
([the coming default](@/docs/post-quantum-tls.md#the-coming-default)). Since
release 0.7.1, `tls.allow_classical_tls = false` refuses every peer without a
post-quantum key exchange
([refuse a classical key exchange](@/docs/post-quantum-tls.md#refuse-a-classical-key-exchange)). With `tls.profile =
"cnsa2"`, every connection is TLS 1.3 with TLS_AES_256_GCM_SHA384,
ML-KEM-1024 and ML-DSA-87 only, and S3 and a catalog in PostgreSQL are
refused
([the CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md)). Tokens are compared by their SHA-256; the server
never stores a token. With its objects in an
[S3 bucket](@/docs/s3-storage.md), the server reaches the bucket over TLS
too, with the certificate checked against the system's authorities or
those in `storage.s3.ca_file`.

## In the browser

The [console](@/docs/console.md) holds the key it signs in with in page
memory only, shows everything the server sends as text, and is served with a
content-security policy that allows only its own script, no inline code and
no framing.

## In the audit logs

Each audit record is a leaf of its log's hash tree, and the server signs
checkpoints of every log, with Ed25519 or, since 0.7.0, with
[ML-DSA](@/docs/audit-logs.md#the-signature-of-a-checkpoint). A record that a checkpoint covers
cannot be changed or removed without the change showing against a copy of
the checkpoints kept outside the server. A start refuses a tenant whose
catalog alone was put back from an older copy, and, with
`audit.anchor.file` set, refuses to start on a data directory put back
from before the file's newest line. The signing keys are kept in the
encrypted catalogs, so someone who holds both the master key and the data
could sign new checkpoints. See
[the hash tree and signed checkpoints](@/docs/audit-logs.md#the-hash-tree-and-signed-checkpoints).

## Sealed backups

Since 0.7.0 a backup can be [sealed to a custodian](@/docs/sealed-backups.md):
encrypted under a key of its own, which is wrapped for each custodian with
ML-KEM-1024 and ECDH P-384 together, so it holds if either of the two holds.
Chunks are encrypted with AES-256-GCM. The server signs the header, and a
closing statement over every byte, with ML-DSA-87. All algorithms are
NIST-approved; no FIPS 140-3 validation is claimed.
[The format](@/docs/sealed-backup-format.md) is written down for other
programs.

| Someone who | Gets from a plain backup | Gets from a sealed one |
|---|---|---|
| steals it | tenant ids, file names, sizes and counts | its size, and the clear fields: ids of the backup, its series, the signer and the recipients; its number, the time the server claims, the hash of the statement before it, the number of chunks, and the name of the root key it needs |
| has it and the master key, or the right to use the transit key | **everything** | nothing more |
| has it and a private seal key | – | what a thief gets from a plain one |
| takes over the server | every backup it can reach | none that was finished before. It can read the live data, sign false backups with any date, change whom backups are sealed to, and delete what it can write to |
| changes, cuts, reorders or mixes it | mostly unnoticed | a refusal, also without a private key |
| puts an older one in its place | unnoticed | a refusal, if the verifier kept a newer receipt. Without one, nobody can tell, and the report says so |
| makes a false one with the public seal key | – | a refusal: the signer is not known |

What sealing does not protect against:

- **A lost key.** With every private seal key lost, every backup sealed to
  them is lost. With the master key or the transit key gone, so is what is
  inside.
- **A custodian who also has the master key**, and a server that was
  already false when it made the backup.
- **A plain copy.** The table holds for backups that exist sealed and
  nowhere else.
- **A dishonest custodian passing a backup on.** They know the key of the
  chunks. A restore refuses what they changed; `restore --salvage`, for
  damaged backups, cannot tell, and says so.

The keys of a backup are in locked memory pages and are wiped. While it is
made, the catalogs are copied into `backup-scratch` in the data directory,
still encrypted, and removed.

## What each theft gives

| Stolen | Gives |
|---|---|
| The data directory alone | nothing readable: sealed files and encrypted catalogs |
| A backup of the data directory | the same, until someone also has the master key of that time. `vcon-server backup` never copies the master key file |
| A sealed backup (since 0.7.0), with or without the master key | nothing readable, without a custodian's private key: see [sealed backups](#sealed-backups) |
| A custodian's private seal key | the seal of every backup made for it. What is inside still needs the master key or the transit key of its time |
| The signing key of sealed backups | no data. The power to make backups that pass as the server's: trust only those that match a receipt kept before |
| The master key alone | nothing without the data |
| Both | everything they cover, as of when they were taken |
| The data directory, or a backup made after a move to a transit key (since 0.6.2), with no access to the service | nothing readable: `registry.key`, which `vcon-server backup` copies since 0.6.5, and each tenant's wrapped key open only through the service's key, which never leaves it. `registry.key` names the service's kind, mount, key and key version in clear |
| Such a backup, and any token that may decrypt with the transit key | everything in the backup, as of when it was made: the holder asks the service for the root. It needs no access to the server's host. Each request is in the service's audit log, if it keeps one |
| The right to decrypt with the transit key, or the service itself, alone | nothing: the service holds no wrapped key and no data. With the data directory or any backup, everything in it |
| The token file of `key_wrap.openbao-transit` or `vault-transit` | with the data, while the token is valid and its policy allows it, the root and each tenant key, one request each, each in the service's audit log if it keeps one; revoking the token ends it, and data copied before then stays sealed |
| A tenant's API key (bearer token) | its scopes, for its tenant, until revoked or until it expires (90 days after it is made unless its maker chose otherwise). Not the tenant key of the diagram above, which no API key holds |
| An operator's API key | tenant and key management over HTTP, until revoked or until it expires; never any vCon, and never a new operator key. On a server with an [operator listener](@/docs/operator-listener.md), only at that listener's address: the address tenants use refuses it |
| The request log | for each request, its method, route template, status and timing; no uuid, key, token or body. The MCP library logs four more things a client sends: the `Origin` of a request it refuses, the JSON-RPC `id` of a request answered with an error and the name of a method it does not know, at `WARN`, and the parameters an MCP client sends when it starts (its protocol version, capabilities and `clientInfo`: name, version and any title or website), at `INFO` |
| The TLS private key | the server's identity: with a place on the network, someone can pose as the server, and take the bearer tokens and the vCons clients send to it, until the certificate is replaced and revoked. It opens no stored data |
| A `decryption.key_dir` private key | every encrypted (JWE) vCon of that tenant, wherever a copy of it is, stored here or not: it is the tenant's own key, so revoke it with whoever issued it |
| The PostgreSQL catalog's credentials, or a dump of the database | sealed columns and HMACs, with times, holds, counts and random ids in the clear: no vCon, no uuid, and no key that opens one. The credentials also allow rows to be changed or deleted: an audit log's hash tree shows a change, and a lost row is a version lost |
| The `audit.anchor.file` | the hashes of the server's checkpoints, nothing secret. Changed or deleted, it no longer catches a data directory put back from an older copy, until it is restored from its own copy |
| The S3 secret key and the master key | still no vCon: each object's data key is wrapped in its tenant's catalog, in the data directory or the PostgreSQL catalog. With the catalogs too, everything they cover, as for "Both" |
| The bucket of [S3 storage](@/docs/s3-storage.md) | sealed objects only, named by random ids: no vCon, no uuid, and no key that opens one |
| The S3 secret key | the same objects, and the power to delete them: no vCon, but a deleted object is a version lost, so keep the key as a secret and give it access to one bucket |

[Key rotation](@/docs/operations.md#key-rotation) shortens "as of when they
were taken": after it, old copies of the data cannot be opened with the new
keys, and the old ones are destroyed.

**Links in the data directory are followed.** The server opens the files in
its data directory by name, and a symbolic link there leads it to the file it
names. Making one needs the right to write in the directory, which only the
server's own user should have. No request, and no MCP tool, can make one.

## Unsafe code

Rust checks every use of memory, except in code marked `unsafe`, where a
person answers for it. What the server, `vcon-client` and `libvcon` ship has
55 places in 8 files. Release 0.7.1 had 92 in 17.

| File under `crates/` | Places | What, and why it stays |
|---|---|---|
| `vcon-capi/src/border.rs` | 20 | reads and writes the pointers a C program gives libvcon. C says nothing of what they point to; each is checked for NULL, its size and its length before it is used |
| `vcon-capi/src/lib.rs` | 7 | the functions C calls, which hand those pointers to `border.rs` |
| `vcon-server/src/catalog.rs` | 5 | SQLite's set-up and SQLCipher's key, which the crate rusqlite has no safe call for; and `faccessat`, which only the C library answers for the effective user before Linux 5.8 |
| `vcon-server/src/crypto.rs` | 4 | the OpenSSL inside SQLCipher: keeping the host's configuration out, and its version |
| `vcon-server/src/crypto/openssl.rs` | 6 | in a build on the system's OpenSSL alone: ML-KEM and the nonce of AES-GCM, which the crate openssl has no safe call for |
| `vcon-server/src/envelope.rs` | 1 | `mlockall`, which locks all memory at start: AddressSanitizer has to replace the C library's call in the tests, and does not see the safe one |
| `vcon-server/src/envelope/locked.rs` | 10 | the page of memory a key lives in: mapped, kept out of core dumps, locked, wiped and unmapped by hand |
| `vcon-server/src/runtime.rs` | 2 | `mallopt`, which only the C library has; and `gethostname`, since the safe call cannot say that it failed |

Counted are blocks, `impl`s of an unsafe trait and lists of foreign
functions. The other system calls, for files and their locks, limits, signals
and the terminal, go through the crate [rustix](https://docs.rs/rustix), whose
interface is safe.

A test counts the places of each file and compares them with this table, so a
new one fails until it is written here with its reason. The compiler refuses
unsafe code in `vcon`, in `vcon-client` and in the server's program file, and
in the server's library wherever no reason is given beside it.
The development page says
[how what is left is tested](@/docs/development.md#unsafe-code-under-miri-and-addresssanitizer).

## Reporting a vulnerability

Please report it privately through
[GitHub's security advisories](https://github.com/NormB/vcon-server/security/advisories/new)
for the repository, not in a public issue. The site's
[security.txt](https://vcon-server.com/.well-known/security.txt)
(RFC 9116) names the same place.
