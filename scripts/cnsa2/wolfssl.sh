#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Builds wolfSSL and wolfCLU from their release tarballs, checked by SHA-256,
# and then does what the arguments ask, in order:
#
#   fixtures         make an ML-DSA-87 CA, server and client chain in /out:
#                    the CA certificate and the requests by wolfCLU, the
#                    keys and the leaves' signatures by OpenSSL 3.5
#                    (wolfclu.log records every command)
#   interop PORT     connect wolfSSL's example client to a vcon-server on
#                    127.0.0.1:PORT whose tls.profile is "cnsa2", trusting
#                    /ca/ca.pem, with ML-KEM-1024, TLS_AES_256_GCM_SHA384 and
#                    TLS 1.3 only, and print what it agreed
#
# Runs INSIDE the container scripts/cnsa2-wolfssl.sh starts, never on a
# host. wolfSSL is GPL-3.0 (with a GPL-2.0 exception for the programs its
# LICENSING file lists) or commercial, and wolfCLU's sources say GPL-3.0 or
# later: here each is an outside program and a test peer
# only, and is never linked into vcon-server (Apache-2.0).
#
# wolfCLU 0.2.0's limits with ML-DSA, which the fixtures step runs and
# records in wolfclu.log (the lines that start "LIMIT"), so each stays
# checkable:
#   a. `wolfssl genkey ml-dsa` writes the private key as the expanded key
#      alone, which wolfSSL 5.9.4 imports without its public key, so
#      `wolfssl req` with it fails: the keys come from OpenSSL 3.5.
#   b. `wolfssl ca` signs with RSA and ECDSA keys only: the leaves are
#      signed by OpenSSL 3.5 with the wolfCLU CA certificate's key.
#   c. `wolfssl ca -config` with a file without [CA_default] fails.
#   e. "basicConstraints = critical,CA:TRUE,pathlen:0" gives CA:FALSE, so
#      the CA's extensions name no path length.
#   f. With subjectKeyIdentifier = hash, for an ML-DSA key, the certificate
#      is written with no extensions at all, so the CA's extensions name
#      no subject key identifier.
#
#   WOLFSSL_TAG, WOLFSSL_SHA256, WOLFCLU_TAG, WOLFCLU_SHA256   pinned sources
#   OPENSSL_PKG  the Debian openssl package version
#   UID_GID      the owner to give /out's files
set -euo pipefail

apt-get update -qq >/dev/null
apt-get install -qq -y --no-install-recommends \
  ca-certificates curl build-essential autoconf automake libtool pkg-config \
  "openssl=${OPENSSL_PKG}" >/dev/null

mkdir -p /build && cd /build
curl -sSL -o wolfssl.tgz "https://github.com/wolfSSL/wolfssl/archive/refs/tags/${WOLFSSL_TAG}.tar.gz"
curl -sSL -o wolfclu.tgz "https://github.com/wolfSSL/wolfCLU/archive/refs/tags/${WOLFCLU_TAG}.tar.gz"
echo "${WOLFSSL_SHA256}  wolfssl.tgz" | sha256sum -c -
echo "${WOLFCLU_SHA256}  wolfclu.tgz" | sha256sum -c -
tar xzf wolfssl.tgz
tar xzf wolfclu.tgz

cd /build/wolfssl-*
./autogen.sh >/dev/null 2>&1
# --enable-tls-mlkem-standalone: ML-KEM-1024 alone as a TLS group, which
# wolfSSL 5.9.4 leaves out by default (the example client then refuses
# --pqc ML_KEM_1024). --enable-ticket-nonce-malloc: --enable-wolfclu turns
# session tickets on, rustls sends a 32-byte session ticket nonce, and a
# build with tickets takes 8 bytes at most (TLS13_TICKET_NONCE_STATIC_SZ),
# so its first read after the handshake fails with -425 (INVALID_PARAMETER).
# A build without session tickets never sends that error.
# --enable-jobserver=4: the build's own default is one job more than the
# host has cores, and the host is shared.
./configure --quiet --enable-wolfclu --enable-dilithium --enable-mlkem \
  --enable-tls-mlkem-standalone --enable-ticket-nonce-malloc \
  --enable-experimental --enable-dual-alg-certs \
  --enable-tls13 --enable-certgen --enable-certreq --enable-certext \
  --enable-jobserver=4 >/dev/null
make -s -j4 >/dev/null 2>&1
make -s install >/dev/null
ldconfig
client="$PWD/examples/client/client"

cd /build/wolfCLU-*
./autogen.sh >/dev/null 2>&1
./configure --quiet >/dev/null
make -s -j4 >/dev/null 2>&1
make -s install >/dev/null

fixtures() {
  cd /out
  trap 'chown -R "$UID_GID" /out' EXIT
  rm -f ./*.pem ./*.key ./*.csr wolfclu.log
  exec 3>wolfclu.log
  log() { echo "+ $*" >&3; "$@" >&3 2>&1; }
  wolfssl -v >&3 2>&1 || true
  openssl version >&3
  local days=36500 conf=/in/wolfclu-req.conf

  # 0. The limits of wolfCLU 0.2.0 with ML-DSA, each run and recorded.
  mkdir -p /tmp/limits
  (
    cd /tmp/limits
    # a. A key wolfCLU makes cannot sign a request.
    log wolfssl genkey ml-dsa -level 5 -out k -output keypair -outform PEM
    if wolfssl req -new -key k.priv -subj O=t/CN=t -out k.csr >&3 2>&1; then
      echo "LIMIT a: wolfCLU genkey key: req WORKED (the limit is gone)" >&3
    else
      echo "LIMIT a: wolfCLU genkey key: req failed, rc=$?" >&3
    fi
    # b. `wolfssl ca` with an ML-DSA CA key writes no signed certificate.
    openssl genpkey -algorithm ML-DSA-87 -out lca.key
    wolfssl req -new -x509 -key lca.key -days 1 -subj O=t/CN=ca \
      -config "$conf" -extensions v3_ca -out lca.pem >&3 2>&1
    openssl genpkey -algorithm ML-DSA-87 -out leaf.key
    wolfssl req -new -key leaf.key -subj O=t/CN=leaf -out leaf.csr >&3 2>&1
    touch index.txt
    echo 01 >serial
    rc=0
    wolfssl ca -in leaf.csr -config /in/wolfclu-ca.conf -out leaf.pem >&3 2>&1 || rc=$?
    if [ -s leaf.pem ] && openssl verify -CAfile lca.pem leaf.pem >&3 2>&1; then
      echo "LIMIT b: wolfssl ca (rc=$rc) signed an ML-DSA leaf (the limit is gone)" >&3
    else
      echo "LIMIT b: wolfssl ca (rc=$rc) wrote no certificate that verifies" >&3
      [ ! -s leaf.pem ] || openssl asn1parse -in leaf.pem -i 2>&1 | sed -n '1,4p' >&3
    fi
    # c. `wolfssl ca -config` without a [CA_default] section.
    rc=0
    wolfssl ca -in leaf.csr -keyfile lca.key -cert lca.pem -days 1 \
      -config /in/wolfclu-no-ca-default.conf -out leaf2.pem >&3 2>&1 || rc=$?
    echo "LIMIT c: wolfssl ca -config without [CA_default]: rc=$rc" >&3
    # e. A CA certificate asked for with "CA:TRUE,pathlen:0".
    wolfssl req -new -x509 -key lca.key -days 1 -subj O=t/CN=pathlen \
      -config /in/wolfclu-pathlen.conf -extensions v3_ca -out pathlen.pem >&3 2>&1 || true
    echo "LIMIT e: CA:TRUE,pathlen:0 gives: $(openssl x509 -in pathlen.pem -noout -ext basicConstraints 2>&1 | tr '\n' ' ')" >&3
    # f. A CA certificate asked for with subjectKeyIdentifier = hash.
    rc=0
    wolfssl req -new -x509 -key lca.key -days 1 -subj O=t/CN=ski \
      -config /in/wolfclu-ski.conf -extensions v3_ca -out ski.pem >&3 2>&1 || rc=$?
    echo "LIMIT f: subjectKeyIdentifier = hash: rc=$rc, gives: $(openssl x509 -in ski.pem -noout -ext subjectKeyIdentifier 2>&1 | tr '\n' ' ')" >&3
  )

  # 1. The CA: an OpenSSL ML-DSA-87 key, a self-signed wolfCLU certificate.
  log openssl genpkey -algorithm ML-DSA-87 -out ca.key
  log wolfssl req -new -x509 -key ca.key -days "$days" \
    -subj "O=vcon-server test/CN=vcon-server cnsa2 wolfCLU test CA" \
    -config "$conf" -extensions v3_ca -out ca.pem
  openssl x509 -in ca.pem -noout -ext basicConstraints,keyUsage >&3
  grep -q "CA:TRUE" <<<"$(openssl x509 -in ca.pem -noout -ext basicConstraints)" || {
    echo "wolfssl.sh: wolfCLU's CA certificate is not CA:TRUE" | tee /dev/fd/3 >&2
    exit 1
  }
  # 2. The server: an OpenSSL key, a wolfCLU request, and the CA's
  # signature by OpenSSL, since `wolfssl ca` cannot sign with ML-DSA.
  log openssl genpkey -algorithm ML-DSA-87 -out server.key
  log wolfssl req -new -key server.key -subj "O=vcon-server test/CN=localhost" -out server.csr
  log openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -days "$days" \
    -extfile "$conf" -extensions v3_server -out server.pem
  # 3. The client, the same way.
  log openssl genpkey -algorithm ML-DSA-87 -out client.key
  log wolfssl req -new -key client.key -subj "O=vcon-server test/CN=client.example.com" -out client.csr
  log openssl x509 -req -in client.csr -CA ca.pem -CAkey ca.key -days "$days" \
    -extfile "$conf" -extensions v3_client -out client.pem

  # wolfCLU's own verify, recorded whatever its outcome; OpenSSL's is the
  # check that must pass.
  for leaf in server.pem client.pem; do
    if wolfssl verify -CAfile ca.pem "$leaf" >&3 2>&1; then
      echo "wolfssl verify $leaf: OK" >&3
    else
      echo "LIMIT d: wolfssl verify -CAfile ca.pem $leaf failed, rc=$?" >&3
    fi
  done
  log openssl verify -CAfile ca.pem server.pem client.pem
  for cert in ca.pem server.pem client.pem; do
    openssl x509 -in "$cert" -noout -text | grep -E "Signature Algorithm|Public Key Algorithm" | sort -u >&3
  done
  # The CA's key is not kept: the tests need only its certificate.
  rm -f ca.key ca.srl server.csr client.csr
  chmod 0600 server.key client.key
  cd /build
}

interop() {
  local port="$1"
  cd "$(dirname "$client")/../.."
  echo "wolfSSL $(sed -n 's/^#define LIBWOLFSSL_VERSION_STRING "\(.*\)"$/\1/p' wolfssl/version.h)"
  # -v 4: TLS 1.3 only. -l: the one cipher suite. --pqc: the one group.
  # -g: an HTTP GET, so the answer shows the handshake finished.
  "$client" -v 4 -l TLS13-AES256-GCM-SHA384 --pqc ML_KEM_1024 \
    -A /ca/ca.pem -h 127.0.0.1 -p "$port" -g 2>&1
}

while [ $# -gt 0 ]; do
  case "$1" in
    fixtures) fixtures; shift ;;
    interop) interop "$2"; shift 2 ;;
    *) echo "wolfssl.sh: unknown step '$1' (fixtures, interop PORT)" >&2; exit 2 ;;
  esac
done
