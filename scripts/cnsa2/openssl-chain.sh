#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Makes an ML-DSA-87 chain with OpenSSL 3.5 or later: a private CA, a
# server certificate for localhost and 127.0.0.1, and a client certificate,
# in the directory given (default: the current one). The same commands as
# website/content/docs/cnsa2-tls.md, so the fixtures are what an operator
# who follows that page gets.
#
# Run by scripts/make-cnsa2-fixtures.sh inside a container pinned by digest;
# never on a host's own OpenSSL, which may be older than 3.5.
set -euo pipefail
out="${1:-.}"
cd "$out"
openssl version

# The CA: self-signed, ML-DSA-87, for 100 years so the committed copy does
# not expire under the tests.
openssl req -x509 -newkey ML-DSA-87 -nodes -days 36500 \
  -keyout ca.key -out ca.pem -subj "/CN=vcon-server cnsa2 test CA" \
  -addext "basicConstraints=critical,CA:TRUE" \
  -addext "keyUsage=critical,keyCertSign,cRLSign"

# The server's certificate, signed by the CA with ML-DSA-87.
openssl req -new -newkey ML-DSA-87 -nodes \
  -keyout server.key -out server.csr -subj "/CN=localhost" \
  -addext "subjectAltName=DNS:localhost,IP:127.0.0.1" \
  -addext "basicConstraints=critical,CA:FALSE" \
  -addext "keyUsage=critical,digitalSignature" \
  -addext "extendedKeyUsage=serverAuth"
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -days 36500 \
  -copy_extensions copyall -out server.pem

# A client certificate, for a server that asks for one.
openssl req -new -newkey ML-DSA-87 -nodes \
  -keyout client.key -out client.csr -subj "/CN=vcon-server cnsa2 test client" \
  -addext "basicConstraints=critical,CA:FALSE" \
  -addext "keyUsage=critical,digitalSignature" \
  -addext "extendedKeyUsage=clientAuth"
openssl x509 -req -in client.csr -CA ca.pem -CAkey ca.key -days 36500 \
  -copy_extensions copyall -out client.pem

# What was made: every certificate's key and signature are ML-DSA-87.
for cert in ca.pem server.pem client.pem; do
  openssl x509 -in "$cert" -noout -text | grep -E "Signature Algorithm|Public Key Algorithm" | sort -u
done
openssl verify -CAfile ca.pem server.pem client.pem
rm -f ca.key server.csr client.csr ca.srl
