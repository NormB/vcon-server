#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# The cnsa2 TLS profile against outside TLS stacks: starts a vcon-server with
# tls.profile = "cnsa2" on the loopback address, with the OpenSSL-made
# ML-DSA-87 chain of crates/vcon-server/tests/data/cnsa2/openssl/, and
# connects to it with
#
#   openssl  OpenSSL 3.5's s_client, in the ci-docs-debian image
#   wolfssl  wolfSSL 5.9.4's example client (scripts/cnsa2/wolfssl.sh),
#            built from a tarball checked by SHA-256 (scripts/cnsa2-pins.sh)
#
# each limited to TLS 1.3, TLS_AES_256_GCM_SHA384 and ML-KEM-1024. It prints
# what each agreed, and the server's log line for the group, and fails when
# a client did not agree ML-KEM-1024 and TLS_AES_256_GCM_SHA384 or the
# server did not log group=MLKEM1024. Each client runs in a container pinned
# by digest; nothing is installed on the host. wolfSSL (GPL-3.0) is never
# linked into vcon-server: it is an outside program here.
#
# A repeatable check, not a CI job: building wolfSSL takes minutes, and the
# containers need the network to fetch packages and the tarballs.
#
# Usage: bash scripts/cnsa2-interop.sh [BINARY] [openssl|wolfssl]...
#   BINARY: the vcon-server to start (default: target/release/vcon-server)
set -euo pipefail
root="$(git rev-parse --show-toplevel)"
cd "$root"
# shellcheck source=scripts/cnsa2-pins.sh
. scripts/cnsa2-pins.sh

binary="target/release/vcon-server"
if [ $# -gt 0 ] && [ -x "$1" ]; then
  binary="$1"
  shift
fi
[ $# -gt 0 ] || set -- openssl wolfssl
image="ghcr.io/normb/vcon-server/ci-docs-debian@sha256:025bd69984f3dabe27c63434b21fe44243b24c4bf81a4ac35a6f75141c891d86"
fixtures="$root/crates/vcon-server/tests/data/cnsa2/openssl"

work="$(mktemp -d)"
server=""
cleanup() {
  [ -z "$server" ] || kill "$server" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

# The server: its own data directory, master key and a copy of the key
# readable by this user only, as the server requires.
install -m 0600 "$fixtures/server.key" "$work/key.pem"
install -m 0644 "$fixtures/server.pem" "$work/cert.pem"
head -c 32 /dev/urandom >"$work/master.key"
chmod 0400 "$work/master.key"
mkdir -m 0700 "$work/data"
port=$((20000 + RANDOM % 20000))
cat >"$work/vcon-server.toml" <<EOF
listen = "127.0.0.1:$port"
data_dir = "$work/data"
master_key = "$work/master.key"

[tls]
cert = "$work/cert.pem"
key = "$work/key.pem"
profile = "cnsa2"
EOF
"$binary" serve --config "$work/vcon-server.toml" >"$work/server.log" 2>&1 &
server=$!
for _ in $(seq 1 100); do
  grep -q "serving" "$work/server.log" && break
  kill -0 "$server" 2>/dev/null || { cat "$work/server.log"; exit 1; }
  sleep 0.1
done
grep -q "serving" "$work/server.log" || { cat "$work/server.log"; exit 1; }
echo "vcon-server $("$binary" --version | cut -d' ' -f2) serving with tls.profile = \"cnsa2\" on 127.0.0.1:$port"

failed=0
for client in "$@"; do
  case "$client" in
    openssl)
      out="$(docker run --rm --network host -v "$fixtures/ca.pem:/ca.pem:ro" --entrypoint openssl "$image" \
        s_client -connect "127.0.0.1:$port" -CAfile /ca.pem -tls1_3 \
        -groups MLKEM1024 -ciphersuites TLS_AES_256_GCM_SHA384 -sigalgs mldsa87 -brief </dev/null 2>&1 || true)"
      echo "== OpenSSL s_client"
      echo "$out"
      grep -q "Negotiated TLS1.3 group: MLKEM1024" <<<"$out" \
        && grep -q "Ciphersuite: TLS_AES_256_GCM_SHA384" <<<"$out" \
        && grep -q "Verification: OK" <<<"$out" || failed=1
      ;;
    wolfssl)
      out="$(cnsa2_wolfssl --network host -v "$fixtures/ca.pem:/ca/ca.pem:ro" -- interop "$port" || true)"
      echo "== wolfSSL example client"
      echo "$out"
      # The server's answer to the GET shows the connection carried data
      # after the handshake, not only that the handshake ended.
      grep -q "SSL curve name is ML_KEM_1024" <<<"$out" \
        && grep -q "SSL cipher suite is TLS_AES_256_GCM_SHA384" <<<"$out" \
        && grep -q "HTTP/1.[01] [0-9][0-9][0-9]" <<<"$out" \
        && ! grep -q "SSL_read failed" <<<"$out" || failed=1
      ;;
    *) echo "cnsa2-interop: unknown client '$client' (openssl, wolfssl)" >&2; exit 2 ;;
  esac
done

echo "== the server's log"
grep -E "group=|requirement=" "$work/server.log" || true
grep -q "group=MLKEM1024" "$work/server.log" || failed=1
if [ "$failed" -ne 0 ]; then
  echo "cnsa2-interop: a client did not agree ML-KEM-1024 and TLS_AES_256_GCM_SHA384" >&2
  exit 1
fi
echo "cnsa2-interop: every client agreed ML-KEM-1024 (0x0202) and TLS_AES_256_GCM_SHA384 (0x1302)"
