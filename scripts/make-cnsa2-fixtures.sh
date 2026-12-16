#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Regenerates the ML-DSA-87 chains the cnsa2 TLS profile's tests use
# (crates/vcon-server/tests/data/cnsa2/<tool>/), each made by an outside tool
# in a container pinned by digest, as an operator would make them:
#
#   openssl  OpenSSL 3.5 (scripts/cnsa2/openssl-chain.sh), in the
#            ci-docs-debian image that the how-to scenarios run in
#   wolfclu  wolfCLU 0.2.0 on wolfSSL 5.9.4 (scripts/cnsa2/wolfssl.sh),
#            built from tarballs checked by SHA-256 (scripts/cnsa2-pins.sh)
#
# rcgen makes the other tests' certificates inside the tests; these show
# that the chains a tool makes work too. The CA's key is not kept.
# Nothing is installed on the host, and wolfSSL (GPL-3.0) is never linked
# into vcon-server: it runs as an outside program in the container.
#
# Usage: bash scripts/make-cnsa2-fixtures.sh [openssl|wolfclu]...  (default: both)
set -euo pipefail
root="$(git rev-parse --show-toplevel)"
cd "$root"
# shellcheck source=scripts/cnsa2-pins.sh
. scripts/cnsa2-pins.sh

# The ci-docs-debian image of scripts/docs_test.py's PINNED_IMAGES: Debian
# trixie, with OpenSSL 3.5.
image="ghcr.io/normb/vcon-server/ci-docs-debian@sha256:025bd69984f3dabe27c63434b21fe44243b24c4bf81a4ac35a6f75141c891d86"
grep -qF "$image" scripts/docs_test.py || {
  echo "make-cnsa2-fixtures: $image is not docs_test.py's pinned image" >&2
  exit 1
}

openssl_chain() {
  local out="crates/vcon-server/tests/data/cnsa2/openssl"
  mkdir -p "$out"
  rm -f "$out"/*.pem "$out"/*.key
  docker run --rm --user "$(id -u):$(id -g)" \
    -v "$root/scripts/cnsa2/openssl-chain.sh:/make.sh:ro" \
    -v "$root/$out:/out" \
    --entrypoint bash "$image" /make.sh /out
  chmod 0600 "$out"/*.key
  ls -l "$out"
}

wolfclu_chain() {
  local out="crates/vcon-server/tests/data/cnsa2/wolfclu"
  mkdir -p "$out"
  cnsa2_wolfssl -v "$root/$out:/out" -- fixtures
  ls -l "$out"
}

[ $# -gt 0 ] || set -- openssl wolfclu
for tool in "$@"; do
  case "$tool" in
    openssl) openssl_chain ;;
    wolfclu) wolfclu_chain ;;
    *) echo "make-cnsa2-fixtures: unknown tool '$tool' (openssl, wolfclu)" >&2; exit 2 ;;
  esac
done
