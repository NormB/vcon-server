+++
title = "Post-quantum TLS"
description = "Which key exchange each TLS connection of the server uses: the hybrid X25519MLKEM768 first, a classical group for a peer without it. What that protects and what stays classical, how to check the group a connection agreed, and what to do when it is classical."
weight = 20

[extra]
group = "how-to"
+++

Every TLS connection vcon-server accepts or makes offers one hybrid key
exchange first, X25519MLKEM768, and falls back to a classical group for a
peer that does not have it. This page says what that protects, which
connections it covers, and how to check which group a connection agreed.
It applies from release 0.4.21.

- **The hybrid group.** X25519MLKEM768 runs X25519 and ML-KEM-768 in the
  same handshake and derives the connection's keys from both secrets. An
  attacker has to break both to learn the keys. ML-KEM-768 is the key
  encapsulation that NIST standardized in FIPS 203; RFC 10024 defines the
  hybrid for TLS 1.3, with the code point 4588 (`0x11EC`).
- **What it protects.** Traffic recorded today, against decryption later
  with a quantum computer ("harvest now, decrypt later"). A key agreed by
  X25519 or another elliptic curve alone is exposed to that; to learn a key
  agreed by the hybrid group, an attacker also has to break ML-KEM-768.
  It protects the confidentiality of what the connection carries: tokens,
  vCons, and the PostgreSQL catalog's queries.
- **What stays classical.** The certificates (RSA or ECDSA) and their
  signatures. Certificates and signatures authenticate the handshake as it
  happens. Breaking the signature algorithm later does not decrypt recorded
  traffic ([RFC 8446, section 4.4.3](https://www.rfc-editor.org/rfc/rfc8446.html#section-4.4.3)). See
  [certificates and compatible peers](#certificates-and-compatible-peers). TLS 1.2 has no hybrid group, so
  a TLS 1.2 connection uses a classical group.
- **The fallback.** A peer without the hybrid group, such as a client built
  on OpenSSL before 3.5, agrees on X25519, secp256r1 or secp384r1, and the
  connection goes ahead as it did before 0.4.21.
- **The implementation.** The ML-KEM and X25519 code is AWS-LC's, through
  rustls and its aws-lc-rs provider. vcon-server does not build AWS-LC in
  its FIPS mode, and is not a FIPS 140-3 validated module.

## Why it is first now

- NIST published ML-KEM as
  [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final) on 2024-08-13:
  "At present, ML-KEM is believed to be secure, even against adversaries
  who possess a quantum computer."
- The IETF published
  [RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html), the hybrid key
  agreements for TLS 1.3 that include X25519MLKEM768, as a Proposed
  Standard in August 2026.
- NIST published the final
  [NIST IR 8547](https://csrc.nist.gov/pubs/ir/8547/final), "Transition to
  Post-Quantum Cryptography Standards", on 2026-10-27; it names the
  quantum-vulnerable algorithms, among them the elliptic-curve key
  agreement that X25519 is, and the standards that replace them.
- After new quantum attacks on lattice problems were published on
  2026-11-30, the Cryptography Incident Review Group's
  [initial assessment](https://cirg.org/statements/1/) of the same day
  found that "the reported attack falls far short of compromising the
  current NIST standards", recommended "continuing the transition to
  post-quantum cryptography", and encouraged "hybrids that combine schemes
  based on different mathematical foundations". A hybrid group keeps the
  connection as strong as X25519 even if ML-KEM were weakened.

None of this shows that anyone can break classical TLS today. The hybrid
group is about traffic recorded now and kept until a quantum computer that
can break X25519 exists.

## Certificates and compatible peers

The key exchange does not depend on the certificate's type: the steps
below agree on X25519MLKEM768 with the ECDSA certificate of
[getting started](@/docs/getting-started.md).

- **Let's Encrypt.** Its
  [plans of 2026-12-03](https://letsencrypt.org/2026/12/03/crypto-algorithms)
  say it issues ECDSA (P-256, P-384) and RSA certificates, and recommend
  that ACME clients ask for P-384 when they ask for ECDSA. Those
  certificates work with the hybrid group
  ([get a Let's Encrypt certificate](@/docs/lets-encrypt.md)). It does not
  issue ML-DSA certificates yet, and aims to make ML-DSA Merkle Tree
  Certificates generally available in early February 2027.
- **OpenSSL.** OpenSSL 3.5.0 (2025-04-08) added ML-KEM, ML-DSA and
  SLH-DSA. Its [release notes](https://www.openssl-library.org/news/openssl-3.5-notes/)
  say its default TLS groups "include and prefer hybrid PQC KEM groups" and
  its default key shares are X25519MLKEM768 and X25519. So a client on
  OpenSSL 3.5 or later with its defaults agrees on X25519MLKEM768 with the
  server; one on OpenSSL 3.4 or earlier agrees on X25519.
- **wolfSSL.** wolfSSL 5.9.4 (2026-09-27) names the TLS groups
  X25519MLKEM768 (4588), SecP384r1MLKEM1024 (4589) and ML-KEM-1024 (514)
  in its `wolfssl/ssl.h`, and its `configure` builds ML-KEM by default
  unless SHA-3 or SHAKE is turned off.
  wolfCLU 0.2.0 (2026-05-28) makes certificates that carry a conventional
  and a post-quantum signature, and signs and verifies with ML-DSA.
  wolfSSL is licensed GPL-3.0; vcon-server does not link it, and talks to a
  wolfSSL peer over TLS only.

## CNSA 2.0

The Commercial National Security Algorithm (CNSA) Suite 2.0 is the US
Government's algorithm policy for national security systems. A profile of
TLS 1.3 for it,
[draft-becker-cnsa2-tls-profile-06](https://www.ietf.org/archive/id/draft-becker-cnsa2-tls-profile-06.txt)
(an Informational Internet-Draft of 2026-10-30, not an IETF standard, with
one of its two authors at the NSA), requires:

- TLS 1.3 only;
- the cipher suite TLS_AES_256_GCM_SHA384 only;
- ML-KEM-1024 (code point `0x0202`) alone as the key exchange, first in
  the client's list; a server must not accept any other group;
- ML-DSA-87 certificates and signatures;
- that the connection fail when any of these cannot be met.

**Status today:** the server's default, X25519MLKEM768 with a classical
fallback, is not CNSA 2.0 compliant. It also accepts TLS 1.2, and the
certificate of [getting started](@/docs/getting-started.md) is ECDSA.

**The trade-off.** CNSA 2.0's ML-KEM-1024 alone drops the X25519 half that
a hybrid group keeps, so the connection rests on ML-KEM alone. The
[CIRG assessment](https://cirg.org/statements/1/) of 2026-11-30
encourages "hybrids that combine schemes based on different mathematical
foundations".

**Planned:** an opt-in `cnsa2` TLS profile. No release has it yet. A
`cnsa2` deployment needs ML-DSA-87 certificates from a private CA:
OpenSSL 3.5 and later make them (`openssl req -x509 -newkey ML-DSA-87`).
Let's Encrypt does not issue ML-DSA certificates yet (see
[certificates and compatible peers](#certificates-and-compatible-peers)).

Two options are recorded and not approved to build:

- **A FIPS build.** A separate build with aws-lc-rs's `fips` feature, so
  that TLS runs in AWS-LC's FIPS module. The NIST CMVP
  [certificate #5595](https://csrc.nist.gov/projects/cryptographic-module-validation-program/certificate/5595),
  "AWS-LC 4 Cryptographic Module (dynamic)" (FIPS 140-3, validated
  2026-11-19), lists ML-KEM among its approved algorithms. The project's
  recommendation is to build it only if regulated deployments need it. It
  would add build tooling, build time and binary size. Today's releases are
  not built in FIPS mode.
- **SecP384r1MLKEM1024.** RFC 10024 also defines this hybrid of P-384 and
  ML-KEM-1024. rustls 0.23.46, which the server uses, does not have it.
  When rustls has it, whether to offer it by default will be measured and
  decided.

## What each connection uses

| Connection | Side | Built in | Key exchange |
|---|---|---|---|
| The API listener (`listen`) and the operator listener (`operator.listen`) | server | `crates/vcon-server/src/api.rs` | `tls::provider()`: takes the first group in the client's list that it has, so a client that lists X25519MLKEM768 first gets it |
| The PostgreSQL catalog (`catalog.postgres`, with TLS) | client | `crates/vcon-server/src/backend/postgres/connect.rs` | `tls::provider()`: offers X25519MLKEM768 first, with shares for it and X25519 |
| `vcon-server mcp` (the MCP stdio proxy) and `vcon-server tui` | client | `crates/vcon-server/src/mcp/stdio.rs` | `tls::provider()`, made the process default for reqwest: offers X25519MLKEM768 first |
| `vcon-scale` | client | `crates/vcon-scale/src/main.rs` | `tls::provider()`, made the process default for reqwest: offers X25519MLKEM768 first |
| An S3 bucket (`storage.s3`, and `export.s3` for a Parquet export) | client | `crates/vcon-server/Cargo.toml` | The AWS SDK's own AWS-LC client, which takes no provider of ours; its tests in `src/backend/s3.rs` find that it agrees on X25519MLKEM768 with a server that has it |

`tls::provider()` is in `crates/vcon-server/src/tls.rs`. It names the
groups in this order: X25519MLKEM768, X25519, secp256r1, secp384r1. A test
(`crates/vcon-server/tests/post_quantum_docs.rs`) fails when a file of the
server calls the provider and this table does not name it, or when a row
names the provider for a file that does not call it.

These are outside this page: vCon JOSE (RS256, ES256, RSA-OAEP), whose
algorithms the vCon draft names, and the encryption at rest, which is
symmetric with 256-bit keys. [SECURITY.md](https://github.com/NormB/vcon-server/blob/main/SECURITY.md#post-quantum-key-exchange)
lists each and why.

## Before you start

- **A running server** set up as [getting started](@/docs/getting-started.md)
  leaves it: release 0.4.21 or later, the certificate authority's copy for
  clients in `/usr/local/share/vcon-server/ca.pem`, and the name
  `vcon.example.com` for the server.
- **OpenSSL 3.5 or later** on the machine you check from, for the
  `openssl s_client` steps. Debian 13 and Fedora 44 have it. OpenSSL 3.0
  refuses the hybrid group's name (see [when a step fails](#when-a-step-fails)).
- **Changes on other systems:**
  - A client gets the hybrid group only if its TLS library has it. sipnab
    0.5.283 and later (`--vcon-forward` and its other clients of the API)
    offer X25519MLKEM768 first. Other clients need a library with ML-KEM
    hybrids, such as OpenSSL 3.5 or rustls with aws-lc-rs.
  - A reverse proxy that ends TLS in front of the server agrees its own key
    exchange with the client. The hybrid group protects that hop only if
    the proxy has it, and the hop from the proxy to the server only if the
    proxy offers it there.
  - A PostgreSQL server agrees on the hybrid group with the catalog client
    only if its TLS library has it (OpenSSL 3.5 or later); with an older
    one it agrees on X25519.
- One shell for the steps: later steps use the variable the first step
  sets.

## Steps

1. Set the variable the steps use:

   ```sh
   CA=/usr/local/share/vcon-server/ca.pem
   ```

2. Connect with the hybrid group alone, and read the group the server
   agreed:

   ```sh
   openssl s_client -connect vcon.example.com:8443 -CAfile $CA -verify_return_error -groups X25519MLKEM768 </dev/null 2>/dev/null | grep -E '^(Negotiated TLS1.3 group|Peer Temp Key|Protocol):'
   ```

   ```text
   Negotiated TLS1.3 group: X25519MLKEM768
   Protocol: TLSv1.3
   ```

3. Connect as a client without the hybrid group would, with X25519 alone.
   The server falls back to it:

   ```sh
   openssl s_client -connect vcon.example.com:8443 -CAfile $CA -verify_return_error -groups X25519 </dev/null 2>/dev/null | grep -E '^(Negotiated TLS1.3 group|Peer Temp Key|Protocol):'
   ```

   ```text
   Peer Temp Key: X25519, 253 bits
   Protocol: TLSv1.3
   ```

## Check it

The server logs the first connection that agrees on each group since it
started, once, at info: at most five lines a run. Under systemd, the
groups agreed since the last start:

<!-- docs-test: only systemd -->
```sh
timeout 30 sh -c 'until sudo journalctl _SYSTEMD_INVOCATION_ID="$(systemctl show -p InvocationID --value vcon-server)" -o cat | grep -q "group=X25519$"; do sleep 1; done'
sudo journalctl _SYSTEMD_INVOCATION_ID="$(systemctl show -p InvocationID --value vcon-server)" -o cat | grep 'agree on this key-exchange group' | grep -o 'group=X25519[A-Z0-9]*' | sort
```

```text
group=X25519
group=X25519MLKEM768
```

Without systemd, the lines are in the output of `vcon-server serve`, in
the terminal it runs in. Each line reads
`the first TLS connection since the start to agree on this key-exchange group`
and ends with the group, such as `group=X25519MLKEM768`.

A server that has logged only `group=X25519MLKEM768` since its start has had
no classical connection. A line with another group names a client, or a
proxy, without the hybrid group: find it by the time of the line in the
access records of the [audit logs](@/docs/audit-logs.md).

To see the group on the wire, capture the handshake on either side and read
the group of the ServerHello with Wireshark's `tshark`:

<!-- docs-test: skip it needs a capture of the server's port, which the guide's container cannot take -->
```sh
sudo tshark -i any -f 'tcp port 8443' -c 20 -Y 'tls.handshake.type == 2' -T fields -e tls.handshake.extensions_key_share_group
```

It prints `4588` for X25519MLKEM768 and `29` for X25519, one line for each
connection.

## When a step fails

| What you see | Why | What to do |
|---|---|---|
| `Call to SSL_CONF_cmd(-groups, X25519MLKEM768) failed` | The `openssl` command is older than 3.5 and does not have the hybrid group | Run the step from a machine with OpenSSL 3.5 or later, or read the server's log lines instead |
| Step 2 prints `Negotiated TLS1.3 group: <NULL>` | The handshake failed: with only the hybrid group offered, a server without it has no group in common and ends the handshake (`handshake failure`, without the `2>/dev/null`). The server is older than 0.4.21, or a proxy in front of it does not have the hybrid group | Check `vcon-server --version` on the server; connect to the server's own address, not the proxy's |
| `openssl s_client` exits with 1, and without the `2>/dev/null` it shows `verify error` | The certificate could not be checked, and `-verify_return_error` ends the handshake: the CA file is not the one that issued the server's certificate, or the name is not the certificate's | Use the `ca.pem` of [getting started](@/docs/getting-started.md), or your own CA's file, and the name in the certificate |
| The log shows `group=X25519` or `group=secp256r1` for a client you expected to be hybrid | The client's TLS library has no hybrid group, or lists a classical group first; or the client speaks TLS 1.2 | Update the client (sipnab 0.5.283 or later; OpenSSL 3.5 or later), or put X25519MLKEM768 first in its list of groups |
| The PostgreSQL catalog connection agrees on X25519 | The PostgreSQL server's OpenSSL is older than 3.5 | Nothing on the vcon-server side; the hybrid group follows an update of PostgreSQL's OpenSSL |
