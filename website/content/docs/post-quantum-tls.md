+++
title = "Post-quantum TLS"
description = "Your server's connections are protected against a later quantum computer without any setup, when the other side can do it too. See which key exchange a connection used, and refuse old ones."
weight = 20

[extra]
group = "how-to"
+++

**You need to do nothing.** Somebody can record encrypted traffic today and keep it until a quantum computer can open
it. vcon-server is made against that: each of its connections offers a key exchange made to withstand such a
computer, and uses it if the other side has it too. See it for one connection:

```text
$ openssl s_client -connect vcon.example.com:8443 -CAfile $CA </dev/null 2>&1 | grep 'TLS1.3 group'
Negotiated TLS1.3 group: X25519MLKEM768
```

`X25519MLKEM768` is the name to look for. It joins an exchange of today (X25519) with a new one (ML-KEM-768). Whoever
wants the keys has to break both. This is called a [hybrid](@/docs/glossary.md#hybrid) key exchange.

| Your question | Answer |
|---|---|
| Which clients have it? | Those built on OpenSSL 3.5 or later, such as `curl` on Debian 13, and `vcon-server`, `vcon-client` and sipnab |
| What happens with an older client? | It still connects, with a classical exchange. A recording of that connection can be opened one day |
| How do I find such a client? | The server logs the first connection of each kind: [check it](#check-it) |
| Can I refuse it? | Yes, with one setting: [refuse a classical key exchange](#refuse-a-classical-key-exchange) |
| Somebody asks me for CNSA 2.0 | That is stricter: [the CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md) |

The first half of this page checks a server. The second half has the details, for those who must know them.

## Before you start

- **The server** from [getting started](@/docs/getting-started.md): the file of its certificate authority is
  `/usr/local/share/vcon-server/ca.pem`, and its name is `vcon.example.com`.
- **OpenSSL 3.5 or later** on the machine you check from, for the
  `openssl s_client` steps. Debian 13 and Fedora 44 have it. OpenSSL 3.0
  refuses the hybrid group's name (see [when a step fails](#when-a-step-fails)).
- **Changes on other systems:**
  - A client gets the hybrid group only if its TLS library has it. sipnab
    0.5.283 and later (`--vcon-forward` and its other clients of the API)
    offer X25519MLKEM768 first by default. Other clients need a library
    with ML-KEM hybrids, such as OpenSSL 3.5 or rustls with aws-lc-rs.
  - A reverse proxy that ends TLS in front of the server agrees its own key
    exchange with the client. The hybrid group protects that hop only if
    the proxy has it, and the hop from the proxy to the server only if the
    proxy offers it there.
  - A PostgreSQL server picks the group of the catalog connection. It
    agrees on the hybrid group only when it is PostgreSQL 18,
    built with OpenSSL 3.5 or later, with `ssl_groups` listing
    X25519MLKEM768, for example
    `ssl_groups = 'X25519MLKEM768:X25519:prime256v1'`
    ([`ssl_groups`](https://www.postgresql.org/docs/18/runtime-config-connection.html)).
    PostgreSQL 18's default, `X25519:prime256v1`, gives X25519.
    PostgreSQL 17 and earlier take one curve in `ssl_ecdh_curve`, by
    default `prime256v1` (secp256r1), and refuse the hybrid group's name.
- **One shell for the steps.** Later steps use the variable that the first step sets.

## Steps

1. Set the variable the steps use:

   ```sh
   CA=/usr/local/share/vcon-server/ca.pem
   ```

2. Connect with the hybrid group alone, checking the certificate and its
   name, and read the group the server agreed:

   ```sh
   openssl s_client -connect vcon.example.com:8443 -CAfile $CA -verify_return_error -verify_hostname vcon.example.com -groups X25519MLKEM768 </dev/null 2>&1 | grep -E '^(Negotiated TLS1.3 group|Peer Temp Key|Protocol|Verify return code):'
   ```

   ```text
   Negotiated TLS1.3 group: X25519MLKEM768
   Protocol: TLSv1.3
   Verify return code: 0 (ok)
   ```

3. Connect as a client without the hybrid group would, with X25519 alone.
   The server falls back to it:

   ```sh
   openssl s_client -connect vcon.example.com:8443 -CAfile $CA -verify_return_error -verify_hostname vcon.example.com -groups X25519 </dev/null 2>&1 | grep -E '^(Negotiated TLS1.3 group|Peer Temp Key|Protocol|Verify return code):'
   ```

   ```text
   Peer Temp Key: X25519, 253 bits
   Protocol: TLSv1.3
   Verify return code: 0 (ok)
   ```

Step 2 has passed only when it prints all three lines above. `openssl`
prints the group line even when the certificate check fails, and
`Verify return code: 0 (ok)` even when the handshake failed before a
certificate arrived; the pipe hides its exit status.

## Check it

The server logs the first connection its listeners accept on each group
since it started, once, at info: at most five lines a run. The log covers
the connections its listeners accept, not the ones it makes to PostgreSQL
or S3. Under systemd, the groups agreed since the last start:

<!-- docs-test: only systemd -->
```sh
timeout 30 sh -c 'until sudo journalctl _SYSTEMD_INVOCATION_ID="$(systemctl show -p InvocationID --value vcon-server)" -o cat | grep -q "group=X25519$"; do sleep 1; done'
sudo journalctl _SYSTEMD_INVOCATION_ID="$(systemctl show -p InvocationID --value vcon-server)" -o cat | grep 'agree on this key-exchange group' | grep -o 'group=[A-Za-z0-9]*' | sort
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
no classical connection to its listeners. A line with another group means
a client, or a proxy, without the hybrid group connected. The line does
not name the client; a capture of the handshakes does.

To see the group on the wire, capture the handshakes on either side for a
minute and read the group of each ServerHello with Wireshark's `tshark`:

<!-- docs-test: skip it needs a capture of the server's port, which the guide's container cannot take -->
```sh
sudo tshark -i any -f 'tcp port 8443' -a duration:60 -Y 'tls.handshake.type == 2' -T fields -e ip.dst -e ipv6.dst -e tls.handshake.extensions_key_share_group
```

It prints the client's address and `4588` for X25519MLKEM768 or `29` for
X25519, one line for each connection captured in that time; a connection
that needed a second ClientHello (a HelloRetryRequest) prints one more
line, with no group.

The catalog's PostgreSQL connections are not in the log, and PostgreSQL's
`pg_stat_ssl` view has no column for the group. To see the group the
PostgreSQL server picks, connect to it the same way from the vcon-server
host. OpenSSL 3.5 offers the same first two groups as the catalog client:

<!-- docs-test: skip the guide's scenarios have no PostgreSQL server with TLS at db.example.com -->
```sh
openssl s_client -starttls postgres -connect db.example.com:5432 </dev/null 2>&1 | grep -E '^(Negotiated TLS1.3 group|Peer Temp Key|Protocol):'
```

`Negotiated TLS1.3 group: X25519MLKEM768` means the catalog connection
agrees on the hybrid group. `Peer Temp Key: X25519, 253 bits` or
`Peer Temp Key: ECDH, prime256v1, 256 bits` means it agrees on a
classical group.

## When a step fails

| What you see | Why | What to do |
|---|---|---|
| Step 2 prints nothing; without the pipe into `grep` the command prints `Call to SSL_CONF_cmd(-groups, X25519MLKEM768) failed` | The `openssl` command is older than 3.5 and does not have the hybrid group | Run the step from a machine with OpenSSL 3.5 or later, or read the server's log lines instead |
| Step 2 prints `Negotiated TLS1.3 group: <NULL>`, still followed by `Verify return code: 0 (ok)`; without the pipe into `grep` it also shows `alert handshake failure` | The handshake failed: with only the hybrid group offered, a server without it has no group in common and ends the handshake. A proxy in front of the server, or another TLS server on that address, does not have the hybrid group | Connect to the server's own address, not the proxy's |
| A step prints `Verify return code` with a number other than 0, such as `18 (self-signed certificate)` or `62 (hostname mismatch)`, even with a group line above it | The certificate could not be checked, and `-verify_return_error` makes `openssl` exit with 1: the CA file is not the one that issued the server's certificate, or the name is not the certificate's | Use the `ca.pem` of [getting started](@/docs/getting-started.md), or your own CA's file, and the name in the certificate |
| The log shows `group=secp384r1`, `group=X25519` or `group=secp256r1` for a client you expected to be hybrid | The client's TLS library has no hybrid group, or its list of groups leaves it out; or the client speaks TLS 1.2 | Update the client (sipnab 0.5.283 or later; OpenSSL 3.5 or later), or add X25519MLKEM768 to its list of groups |
| The PostgreSQL check prints `Peer Temp Key: X25519` or `ECDH, prime256v1` | The PostgreSQL server picks a classical group: PostgreSQL 18 with its default `ssl_groups`, or PostgreSQL 17 or earlier, or a build with OpenSSL before 3.5 | Nothing on the vcon-server side. On PostgreSQL 18 built with OpenSSL 3.5 or later, set `ssl_groups = 'X25519MLKEM768:X25519:prime256v1'` and reload PostgreSQL |

## Refuse a classical key exchange

Under `hybrid` and `approved`, a peer without a post-quantum key exchange
still connects, and whoever records that connection now can read it once a
quantum computer breaks elliptic curves. Since release 0.7.1 one setting
refuses such peers:

```text
[tls]
allow_classical_tls = false
```

- It holds for every listener and for every connection the server makes: to
  PostgreSQL, S3, OpenBao or Vault, and to the hosts of `[url_fetch]`.
- What is left is TLS 1.3 with one of two groups, X25519MLKEM768 or
  SecP256r1MLKEM768 ([RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html)).
  Both need ML-KEM-768 of
  [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final). There is no fallback:
  TLS 1.2 has no such group, so it is off.
- The default is `true`: many clients and servers in use have no ML-KEM yet.
  Before you set `false`, look in the server's log for a first connection of
  a classical group ([check it](#check-it)), and check each server it
  connects to. PostgreSQL 18 needs X25519MLKEM768 in its `ssl_groups`.

| `tls.profile` | with `allow_classical_tls = false` |
|---|---|
| `hybrid` | the two groups above; its cipher suites of TLS 1.3, ChaCha20-Poly1305 among them |
| `approved` | the two groups above; AES-GCM alone |
| `cnsa2` | nothing changes: it has ML-KEM-1024 alone, with or without the setting |

A client refuses a classical server with `allow_classical_tls = false` in the
client file of `vcon-server mcp`, `vcon-server tui` and `vcon-client`, or at
the top of the hosts file of `vcon-server fleet inventory`.
`vcon-client --no-classical-tls` does it for one run, and
`--allow-classical-tls` overrides the file; `vcon-scale` has
`--allow-classical-tls false`.

A refused connection ends in the handshake, before any data. The listener logs
the first one for each reason since the start, and a connection the server
makes fails with the reason in its error:

```text
[tls] allow_classical_tls = false requires TLS 1.3 and a post-quantum key exchange with ML-KEM (FIPS 203): X25519MLKEM768 or SecP256r1MLKEM768
```

When the other end refuses, only its alert is seen:

```text
the peer refused the handshake; [tls] allow_classical_tls = false offers only TLS 1.3 and a post-quantum key exchange with ML-KEM (FIPS 203), so the peer may have none
```

sipnab and scitt-server have the same setting under the same name.

## The coming default

`hybrid` offers two algorithms that no NIST standard approves: X25519 on
its own, and the cipher ChaCha20-Poly1305. X25519 inside X25519MLKEM768
stays, since that hybrid is approved for its ML-KEM half. The profile `tls.profile = "approved"` leaves the two out, and it
becomes the default in a coming release. Until then nothing changes
unless you set it.

| Offered | `hybrid`, the default today | `approved`, the coming default |
|---|---|---|
| Key exchange | X25519MLKEM768, X25519, secp256r1, secp384r1 | X25519MLKEM768, secp256r1, secp384r1 |
| Cipher suites | AES-GCM and ChaCha20-Poly1305 | AES-GCM |
| Versions, certificates | TLS 1.3 and 1.2; any the server took before | the same |

**Who has to act.** A peer keeps its connection when it has secp256r1 or
secp384r1 and AES-GCM as well; it then uses those. Every complete TLS 1.3
implementation has both: AES-128-GCM and secp256r1 are the two it must
have ([RFC 9846, section 9.1](https://www.rfc-editor.org/rfc/rfc9846.html#section-9.1)).
A peer configured for X25519 alone or ChaCha20 alone, as some small devices
are, gets no connection any more. Neither does a PostgreSQL server with
`ssl_groups = 'X25519'`. A server with X25519 and secp256r1, which is
PostgreSQL 18's default, agrees on secp256r1 with no extra round trip.

**Which peers used one of the two.** The server logs one
warning for each, with the peer's address, and `GET /metrics` says when each
algorithm was last used. The metrics name no peer, since a key that reads
them may read nothing else:

```text
WARN vcon_server::tls::unapproved: a TLS connection used an algorithm that tls.profile = "approved", the default of a coming release, does not offer: see https://vcon-server.com/docs/post-quantum-tls/#the-coming-default peer=192.0.2.7 direction="inbound" algorithm="X25519"
```

```text
vcon_tls_unapproved_last_use_timestamp_seconds{direction="inbound",algorithm="X25519"} 1798012800
```

- `inbound` is a client of a listener. `outbound` is a server this one
  connects to: PostgreSQL, S3, OpenBao or Vault, or a host of `[url_fetch]`.
- The log names the first 100 pairs of peer and algorithm. Every other peer
  is `other`.
- A named peer used one of the two. It may have others too, and then it
  changes over by itself.
- Not seen: an outbound connection over TLS 1.2, and ChaCha20 with an
  outbound server that sends no session ticket. The test below finds both.

**Try it.** Set `profile = "approved"` in `[tls]`, restart, and watch the
log for a day. A handshake refused for it is logged once for each reason,
as `the first TLS handshake since the start that tls.profile = "approved"
refused for this requirement`. To go back, set `profile = "hybrid"`. That
value keeps its meaning after the default changes, so a server that needs
the two algorithms can set it today and is not touched by the change.

## A post-quantum certificate

The certificate proves who the server is, and its signature is classical when
its key is RSA, ECDSA or Ed25519. A key for ML-DSA
([FIPS 204](https://csrc.nist.gov/pubs/fips/204/final)) makes that signature
post-quantum too. The server takes such a certificate from a peer, and
presents one that you give it. Let's Encrypt does not issue them yet, so this
is for a private network.

Since release 0.7.1 one listener serves two certificates, and
[`cert create`](@/docs/command-line.md#certificates) makes them: one with
ML-DSA-65, and one with ECDSA for clients that have no ML-DSA in TLS.

- The file of `tls.cert` holds the two certificates and the file of `tls.key`
  the two keys. Put one pair after the other, each certificate before those
  between it and its authority. The order of the pairs does not matter; other
  programs that read the files mostly take the first.
- A client that says it checks ML-DSA gets that certificate. Every other
  client gets the classical one, and so does a client of TLS 1.2.
- So a client with ML-DSA has to trust the authority of that certificate.
  `ca.pem` holds both authorities. If yours are two, give the clients both
  before you start the server with two certificates.
- Two keys of one kind, or a key without its certificate, stop the start.
- Each expires on its own. The [inventory](@/docs/fleet.md) lists both, and
  `vcon-server fleet inventory --tls-days` warns of each.

A client that trusts both authorities still trusts the classical one: whoever
breaks ECDSA can pretend to be the server. To close that, make the ML-DSA
certificate alone, with `--algorithm ml-dsa-65`, once every client can check
it.

## What it protects, and what it does not

- **The hybrid group.** X25519MLKEM768 runs X25519 and ML-KEM-768 in the
  same handshake and derives the connection's keys from both secrets. An
  attacker has to break both to learn the keys. ML-KEM-768 is the key
  encapsulation that NIST standardized in FIPS 203, the middle of its three
  parameter sets (ML-KEM-512, ML-KEM-768, ML-KEM-1024); RFC 10024 defines
  the hybrid for TLS 1.3, with the code point 4588 (`0x11EC`).
- **What it protects.** Traffic recorded today, against decryption later
  with a quantum computer ("harvest now, decrypt later"). A key agreed by
  X25519 or another elliptic curve alone is exposed to that; to learn a key
  agreed by the hybrid group, an attacker also has to break ML-KEM-768.
  It protects the confidentiality of what the connection carries: tokens,
  [vCons](@/docs/glossary.md#vcon), and, when the PostgreSQL server agrees on the hybrid group, the
  [catalog](@/docs/glossary.md#catalog)'s queries.
- **What can stay classical.** The server's certificate and its
  signature, when the certificate is RSA or ECDSA, as one from Let's Encrypt is.
  [Getting started](@/docs/getting-started.md) makes two, one with ML-DSA and one
  with ECDSA ([a post-quantum certificate](#a-post-quantum-certificate)). Certificates and signatures authenticate the handshake as it
  happens. Breaking the signature algorithm later does not decrypt recorded
  traffic: every public-key key exchange in TLS 1.3 is ephemeral, and the
  server resumes a session only with a new key exchange (`psk_dhe_ke`)
  ([RFC 8446, sections 1.2](https://www.rfc-editor.org/rfc/rfc8446.html#section-1.2)
  and [4.2.9](https://www.rfc-editor.org/rfc/rfc8446.html#section-4.2.9)).
  Breaking it would let an attacker impersonate the server in new
  connections. See
  [certificates and compatible peers](#certificates-and-compatible-peers).
  TLS 1.2 has no hybrid group, so a TLS 1.2 connection uses a classical
  group.
- **The fallback.** Under `hybrid`, a peer without the hybrid group, such
  as a client built on OpenSSL before 3.5, agrees on a classical group
  (X25519, secp256r1 or secp384r1), and the connection goes ahead. `cnsa2`
  has no fallback.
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
- The Cryptography Incident Review Group's
  [initial assessment](https://cirg.org/statements/1/) of 2026-11-30, of
  newly reported quantum attacks on module-lattice problems, found that
  "the reported attack falls far short of compromising the current NIST
  standards". It recommended "continuing the transition to post-quantum
  cryptography" and that those adopting the standards "choose the highest
  security level each application can support", and encouraged "hybrids
  that combine schemes based on different mathematical foundations".
  X25519MLKEM768 is such a hybrid: it keeps the connection as strong as
  X25519 even if ML-KEM were weakened. It uses ML-KEM-768, the middle
  level, not the highest.

None of this shows that anyone can break classical TLS today. The hybrid
group is about traffic recorded now and kept until a quantum computer that
can break X25519 exists.

## Certificates and compatible peers

The key exchange does not depend on the certificate's type: the steps
above agree on X25519MLKEM768 with either certificate of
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
  server; one on OpenSSL 3.4 or earlier agrees on secp384r1, which its
  default groups include, after one retry.
- **wolfSSL.** wolfSSL 5.9.4 (2026-09-25) names the TLS groups
  X25519MLKEM768 (4588), SecP384r1MLKEM1024 (4589) and ML-KEM-1024 (514)
  in its `wolfssl/ssl.h`. Its `configure` builds ML-KEM by default unless
  SHA-3 or SHAKE is turned off, or the build is a FIPS build below version
  7. ML-KEM alone as a TLS key exchange, without the hybrid, is off by
  default (`--enable-tls-mlkem-standalone`).
  wolfCLU 0.2.0 (2026-05-28) makes certificates that carry a conventional
  and a post-quantum signature, and signs and verifies with ML-DSA.
  wolfSSL is licensed under GPL-3.0 (with a GPL-2.0 exception for the
  software its LICENSING file lists) or commercially. vcon-server does not
  link it, and talks to a wolfSSL peer over TLS only.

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
- that the connection fail when any of these cannot be met, where
  interoperability with peers that are not CNSA compliant is not intended.
  Otherwise the draft does not require it to fail, and it is not CNSA
  compliant.

**Status today:** the server's default, X25519MLKEM768 with a classical
fallback, is not [CNSA 2.0](@/docs/glossary.md#cnsa) compliant. It also accepts TLS 1.2, and the
certificates of [getting started](@/docs/getting-started.md) are ML-DSA-65 and ECDSA.

**The trade-off.** CNSA 2.0's ML-KEM-1024 alone drops the X25519 half that
a hybrid group keeps, so the connection rests on ML-KEM alone. The
[CIRG assessment](https://cirg.org/statements/1/) of 2026-11-30 asks both
for the highest security level each application can support, which
ML-KEM-1024 is, and for hybrids, which X25519MLKEM768 is, at the middle
level.

**What to do for it:** set the profile `tls.profile =
"cnsa2"`. It holds every connection to TLS 1.3, TLS_AES_256_GCM_SHA384,
ML-KEM-1024 and ML-DSA-87 and refuses S3 and a catalog in PostgreSQL at
start; see [the CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md). It needs
ML-DSA-87 certificates from a private CA: OpenSSL 3.5 and later make them
(`openssl req -x509 -newkey ML-DSA-87`). Let's Encrypt does not issue
ML-DSA certificates yet (see
[certificates and compatible peers](#certificates-and-compatible-peers)).

Two options are recorded and not approved to build:

- **A FIPS build.** A separate build with aws-lc-rs's `fips` feature, so
  that TLS runs in AWS-LC's FIPS module, in its approved mode. On Linux
  x86_64 and aarch64 that feature links the module statically, and
  `aws-lc-fips-sys` 0.14.5 or later, which the aws-lc-rs 1.20.0 of this
  release would take, builds AWS-LC FIPS 4.3.0 (its README still names
  3.0.x). The NIST CMVP
  [certificate #5596](https://csrc.nist.gov/projects/cryptographic-module-validation-program/certificate/5596),
  "AWS-LC 4 Cryptographic Module (static)" (FIPS 140-3, validated
  2026-11-19, "When operated in approved mode"), lists ML-KEM; its Security
  Policy names version AWS-LC FIPS 4.0.0. Which version a FIPS build uses,
  and whether a certificate covers it, has to be checked first. The
  project's recommendation is to build it only if regulated deployments
  need it. It would add build tooling, build time and binary size. Today's
  releases are not built in FIPS mode.
- **SecP384r1MLKEM1024.** RFC 10024 also defines this hybrid of P-384 and
  ML-KEM-1024. rustls 0.23.49, which this release is built with, has it
  (`SECP384R1MLKEM1024`); vcon-server does not offer or accept it, and
  whether to offer it by default will be measured and decided.

## What each connection uses

| Connection | Side | Built in | Key exchange |
|---|---|---|---|
| The API listener (`listen`) and the operator listener (`operator.listen`) | server | `crates/vcon-server/src/api.rs` | `tls::provider()` under the default profile, through `Profile::server_config` of `tls.profile`: takes X25519MLKEM768 wherever the client lists it, then secp384r1, then the first of X25519 and secp256r1 in the client's order; a client that sent no key share for that group is asked for one (a HelloRetryRequest) |
| The PostgreSQL catalog (`catalog.postgres`, with TLS) | client | `crates/vcon-server/src/backend/postgres/connect.rs` | `tls::provider()` under the default profile, through `Profile::client_builder` of `tls.profile`: offers X25519MLKEM768 first, with shares for it and X25519; the PostgreSQL server picks the group |
| `vcon-server mcp` (the MCP stdio proxy) and `vcon-server tui` | client | `crates/vcon-server/src/mcp/stdio.rs` | `tls::provider()` under the default profile, made the process default for reqwest by `tls::install_default` with the client file's `tls_profile`: offers X25519MLKEM768 first |
| `vcon-server fleet inventory`, to each server of its hosts file | client | `crates/vcon-server/src/fleet.rs` | `tls::provider()` under the default profile, through the client builder of the MCP proxy with the hosts file's `tls_profile`: offers X25519MLKEM768 first |
| OpenBao or Vault, when it holds the root key (`key_wrap.backend`) | client | `crates/vcon-server/src/key_wrap/transit.rs` | `tls::provider()` under the default profile, through `Profile::client_builder` of `tls.profile`: offers X25519MLKEM768 first; the service picks the group |
| The file at a `url` (`[url_fetch]`) | client | `crates/vcon-server/src/fetch.rs` | `tls::provider()` under the default profile, through `Profile::client_builder` of `tls.profile`: offers X25519MLKEM768 first; the host picks the group |
| `vcon-scale` | client | `crates/vcon-scale/src/main.rs` | `tls::provider()` under the default profile, made the process default for reqwest by `tls::install_default` with `--tls-profile`: offers X25519MLKEM768 first |
| An S3 bucket (`storage.s3`, and `export.s3` for a Parquet export) | client | `crates/vcon-server/src/backend/s3/http.rs` | `tls::provider()` under the default profile, through `Profile::client_builder` of `tls.profile`: offers X25519MLKEM768 first |
| AWS credentials from the default chain over HTTPS (STS, for web identity and assumed roles) | client | `crates/vcon-server/src/backend/s3/http.rs` | the same client as for the bucket, with `tls::provider()`, but with the system's authorities whatever `ca_file` says. The instance metadata service and the ECS credential endpoint are plain HTTP on a link-local address by default |

Under `tls.profile = "approved"` every row takes
[that profile's provider](#the-coming-default).

With `tls.allow_classical_tls = false` (since release 0.7.1) every row takes
[the two groups with ML-KEM](#refuse-a-classical-key-exchange) alone.

Under `tls.profile = "cnsa2"` (the client file's `tls_profile = "cnsa2"`,
`vcon-scale --tls-profile cnsa2`) the listeners and those clients take
that profile's provider instead, with ML-KEM-1024 alone, and the server
refuses to start with S3 or a catalog in PostgreSQL, so the PostgreSQL,
S3 and AWS credentials rows do not apply.

`tls::provider()` is in `crates/vcon-server/src/tls.rs`. It names the
groups in this order: X25519MLKEM768, X25519, secp256r1, secp384r1. A test
(`crates/vcon-server/tests/post_quantum_docs.rs`) fails when a file of the
server calls the provider and this table does not name it, or when a row
names the provider for a file that does not call it. Another, in
`crates/vcon-server/src/tls/tests.rs`, fails when a file under `crates/`
outside the `tls` module contains `default_provider()`, `CryptoProvider {`,
`ClientConfig::builder()` or `ServerConfig::builder()`. Both tests are
text matches: a TLS configuration built another way is not caught.

These are outside this page: vCon JOSE (RS256, ES256, RSA-OAEP), whose
algorithms the vCon draft names, and the encryption at rest, which is
symmetric with 256-bit keys. [SECURITY.md](https://github.com/NormB/vcon-server/blob/main/SECURITY.md#post-quantum-key-exchange)
lists each and why.

## Next

- [Get a Let's Encrypt certificate](@/docs/lets-encrypt.md): one that every client trusts.
- [The CNSA 2.0 TLS profile](@/docs/cnsa2-tls.md): only when a rule asks for it.
- [Cryptography](@/docs/cryptography.md): every algorithm the server uses, and where.
