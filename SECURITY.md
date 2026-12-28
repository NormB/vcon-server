# Security policy

**Install the [latest release](https://github.com/NormB/vcon-server/releases/latest).
It contains the current security fixes.**

## Reporting a vulnerability

**Do not open a public issue for a security problem.**

Report it privately through GitHub: on this repository, open the Security
tab and choose "Report a vulnerability". Include:

- what the problem is,
- how to reproduce it, or a proof of concept,
- what an attacker could do with it,
- a name or handle for credit, if you want one.

## Response

| Stage | Target |
|---|---|
| Acknowledgment | 48 hours |
| Initial assessment | 7 days |
| Fix for a critical problem | 30 days |
| Public disclosure | After the fix is released |

## Supported versions

Fixes are made on `main` and ship in the next release. Only the newest
release is supported: upgrade to it to receive a fix. Reports are taken
against the newest release and `main`.

## Scope

The server's guarantees are on the [security page](https://vcon-server.com/docs/security/).
A report that one of them does not hold is in scope, for example:

- **Tenant isolation**: a key, a request or a command that reads, changes,
  lists or learns of another tenant's vCons, keys or audit records.
- **Scopes**: a key doing what its scopes do not allow; an admin action
  without an operator key; a legal read, restore or hold without the legal
  scope.
- **Encryption at rest**: a vCon body, a data key, a tenant key or a catalog
  row written to disk unencrypted, or readable with a key that should not
  open it, including after a key rotation (`rekey`).
- **Keys and tokens leaking**: the master key, a tenant or data key, or an API
  token in a log, an audit record, a problem document, a core dump, swap, or
  any response other than the one that creates the token.
- **Retention and legal holds**: a vCon purged before its retention period
  ends or while held, or still readable after it was due and purged.
- **Audit log**: a request or command that leaves no audit record, or a way
  to change or remove a record.
- **Parsing**: a vCon, JWS, JWE or gzip body that crashes the server, makes it
  panic, or makes it use memory or time far beyond the configured limits.
- **TLS and HTTP**: a way past TLS, a request smuggled between two others, or
  a header that changes what the server does in a way it should not.

Out of scope: problems that need the data directory together with the master
key file or the right to decrypt with the key in OpenBao or Vault, or root on
the host, since those already hold every vCon; problems that need write
access to the data directory, whose holder can destroy it (reading a vCon
that way, without the key, is in scope);
denial of service by sending more traffic than the configured limits allow;
reports from automated scanners without a demonstrated impact.

## Post-quantum key exchange

Every TLS connection vcon-server makes or accepts that can take a crypto
provider uses the one of its TLS profile, `Profile::provider()` in
`crates/vcon-server/src/tls.rs`: aws-lc-rs, with its key-exchange groups
named in that function. Under the default profile, `tls.profile =
"hybrid"`, they are, in order:

1. X25519MLKEM768 (the hybrid of X25519 and ML-KEM-768),
2. X25519,
3. secp256r1,
4. secp384r1.

Its cipher suites are AES-GCM and ChaCha20-Poly1305. `tls.profile =
"approved"` leaves out X25519 alone and ChaCha20-Poly1305, which no NIST
standard approves; it becomes the default in a later release
([the coming default](https://vcon-server.com/docs/post-quantum-tls/#the-coming-default)).

From 0.7.1, `tls.allow_classical_tls = false` refuses every peer without a
post-quantum key exchange, under both: what is left is TLS 1.3 with
X25519MLKEM768 or SecP256r1MLKEM768, with no fallback.

That covers every listener (the API listener and the operator listener) and
every client (the PostgreSQL catalog client, the client of OpenBao or Vault,
the `[url_fetch]` client, the MCP stdio proxy, the TUI, `fleet inventory`
and `vcon-scale`). `vcon-client`, which does not contain the server, has the
same profiles in `crates/vcon-client/src/tls.rs`, and a test holds them equal
to the server's. A test refuses any other provider in `crates/`. The S3
client and the AWS credential chain's HTTPS requests (STS; the chain reaches
the instance metadata service and the ECS credential endpoint over plain
HTTP by default, and this build has no SSO provider) take it too: the AWS
SDK sends them through the server's own HTTPS client,
`crates/vcon-server/src/backend/s3/http.rs`. The Rust client
example (`clients/rust`) builds rustls with `prefer-post-quantum`, which
offers X25519MLKEM768 first too.

- **As a client**, under `hybrid`, vcon-server offers X25519MLKEM768 first
  and sends its key share, plus an X25519 share, in the first ClientHello. A
  server with the hybrid group agrees on it; a server without it agrees on a
  classical group,
  with no extra round trip when that group is X25519. PostgreSQL is such a
  server unless it is configured for the hybrid: PostgreSQL 18 agrees on it
  only when built with OpenSSL 3.5 or later and `ssl_groups` lists
  X25519MLKEM768 (its default, `X25519:prime256v1`, gives X25519).
  PostgreSQL 17 and earlier take one curve in `ssl_ecdh_curve` (default
  `prime256v1`, so secp256r1) and refuse the hybrid group's name.
- **As a server**, under `hybrid`, vcon-server takes the strongest group
  in the client's list that it supports, wherever the client lists it
  (rustls 0.23.49 and later choose so): X25519MLKEM768 for a client that
  has it, then secp384r1, then the first of X25519 and secp256r1 in the
  client's order. A client that sent no key share for that group is asked
  for one, at the cost of one round trip: a client on OpenSSL 3.4 or
  earlier with its default groups sends an X25519 share and is moved to
  secp384r1.
- **TLS 1.2** has no hybrid group, so a TLS 1.2 connection uses a classical
  group.

**sipnab to vcon-server.** sipnab releases after 0.5.282 (`--vcon-forward`,
and its other clients of this API) use the same groups in the same order by
default, so when both ends are on `hybrid` a link between them agrees on
X25519MLKEM768 every time over TLS 1.3. A classical group there means
sipnab is 0.5.282 or older (its TLS used ring,
which has no ML-KEM), or a proxy between them lacks the hybrid group. To
check it, read
the server's log: the first connection to agree on each group since the
server started is logged once at info, as `the first TLS connection since
the start to agree on this key-exchange group` with `group=X25519MLKEM768`
(or `group=X25519`, and so on). A server that logs only `X25519MLKEM768`
has had no classical connection to its listeners since it started. The log
covers the connections its listeners accept, not the ones it makes to
PostgreSQL or S3.

The hybrid group protects the confidentiality of recorded traffic against a
future quantum computer ("harvest now, decrypt later"). The tests in
`crates/vcon-server/src/tls/tests.rs`, `src/backend/postgres/connect.rs`
and `src/backend/s3.rs` assert the agreed group for each connection and
for the classical fallbacks.

### The CNSA 2.0 profile

`tls.profile = "cnsa2"` (the client file's `tls_profile`, and
`vcon-scale --tls-profile`) replaces that provider with one of TLS 1.3,
TLS_AES_256_GCM_SHA384, ML-KEM-1024 and ML-DSA-87 alone, after
draft-becker-cnsa2-tls-profile-06. There is no classical group and no
fallback: the profile is for the case of the draft's section 5 where
interoperability with peers that are not compliant is not intended, so a
peer without those algorithms gets no connection, and the refusal names
the requirement it failed. The server refuses to start with a
certificate, chain or key that is not ML-DSA-87, and with S3 storage or
an S3 export, since no S3 service is known that meets the profile; a
PostgreSQL catalog needs S3 objects, so it is refused too.
The TLS connections it may still make, to OpenBao or Vault for the root key
and to the hosts of `[url_fetch]`, are held to the profile. The certificate status
the draft's section 11 requires of a server (CRL distribution points, or
OCSP with or without stapling) is not provided. The tests are in
`crates/vcon-server/src/tls/cnsa2_tests.rs`;
the steps, the checks and the reasons not to use it are on
[the CNSA 2.0 TLS profile](https://vcon-server.com/docs/cnsa2-tls/).

These parts stay classical under `hybrid`:

| Item | Why it stays classical |
|---|---|
| TLS certificates (RSA, ECDSA), the server's and PostgreSQL client certificates | Let's Encrypt does not issue ML-DSA certificates yet. `cnsa2` takes ML-DSA-87 certificates from a private CA. A signature is checked during the handshake, so it cannot be recorded now and forged later. |
| The catalogs' at-rest encryption (SQLCipher 4, with a raw 256-bit key) | Symmetric, with a 256-bit key: a quantum computer leaves it about 128-bit strength. |
| Envelope encryption of bodies and keys (AES-256-GCM, HKDF-SHA256) | Symmetric, with 256-bit keys, so not exposed to "harvest now, decrypt later". |
| Audit checkpoint signatures (Ed25519), the default | A signature cannot be harvested now and decrypted later. A future quantum forger could rewrite an old checkpoint: `audit.signature_algorithm` signs with ML-DSA instead, since 0.7.0. |
| Signed vCons (RS256, ES256, ES384, EdDSA) | The vCon draft recommends RS256. From 0.7.0 ML-DSA signatures verify too, and `signatures.algorithms` can leave the classical ones out. |
| Encrypted vCons (RSA-OAEP) | An encrypted vCon wraps its content key with RSA-OAEP, so it is exposed to "harvest now, decrypt later". JOSE has no standard for ML-KEM; a change waits for one. |

## Verifying a release

From 0.3.0, each release attaches two files that prove where the release came
from. `.github/workflows/release.yml` makes both from its own short-lived
OpenID Connect identity: the job `attest` the provenance, in the run that
builds the files, and the job `sign` the signature, in the tag's run. No
signing key is stored anywhere.

| File | What it is |
|---|---|
| `SHA256SUMS.txt.sigstore.json` | A keyless Sigstore signature over `SHA256SUMS.txt` |
| `vcon-server-<version>.intoto.jsonl` | The SLSA build provenance for every archive and the SBOM, as a Sigstore bundle |

Check the signature with
[cosign](https://docs.sigstore.dev/cosign/system_config/installation/),
then check the download against the signed list:

```sh
cosign verify-blob SHA256SUMS.txt \
  --bundle SHA256SUMS.txt.sigstore.json \
  --certificate-identity-regexp '^https://github\.com/NormB/vcon-server/\.github/workflows/release\.yml@refs/tags/v' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
sha256sum -c SHA256SUMS.txt --ignore-missing
```

Check the provenance of one archive against the attached file, with the
[GitHub CLI](https://cli.github.com/) 2.49 or newer:

```sh
gh attestation verify vcon-server-$VERSION-x86_64-unknown-linux-gnu.tar.gz \
  --bundle vcon-server-$VERSION.intoto.jsonl --repo NormB/vcon-server
```

The provenance of a release after 0.7.4 names the branch `main` and the
release's commit: its files are built and attested when that commit lands. Up
to 0.7.4 it names the tag. The commands above are the same for both. The
signature is the tag's in every release: a build of `main` that was never
released has provenance, and no such signature.

The `sign` job runs both checks before the release exists, and asks for an
attestation of the tagged commit for every file, so a release
whose files do not verify is never published. A run of the workflow started
by hand runs the same jobs, signs and verifies the same way, and creates no
release.

## Disclosure

A fix is released first. The advisory is then published on GitHub with
credit to the reporter, unless they ask not to be named. It says which versions
are affected, which release has the fix and how severe the problem is, and asks
you to install the latest release. It does not describe the problem.
