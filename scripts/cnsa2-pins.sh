# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# The pinned sources of the cnsa2 TLS profile's outside tools, read by
# scripts/make-cnsa2-fixtures.sh and scripts/cnsa2-interop-wolfssl.sh.
# Sourced, not run.

# Debian 13 (trixie) slim, the digest scripts/docs_test.py pins, and the
# OpenSSL 3.5 package installed in it.
CNSA2_DEBIAN="debian:trixie-slim@sha256:a72b4433de1cf7d6bae0c4cee74d0547f58601a643b3375f070c51600d63b6b2"
CNSA2_OPENSSL_PKG="3.5.10-1~deb13u1"

# wolfSSL and wolfCLU source releases (the latest of each on 2026-12-04),
# checked by SHA-256 before they are built.
CNSA2_WOLFSSL_TAG="v5.9.4-stable"
CNSA2_WOLFSSL_SHA256="7256bfc89b183a75183806c7debfa203443873b0b4a562e1b80d68e01b45ac57"
CNSA2_WOLFCLU_TAG="v0.2.0-stable"
CNSA2_WOLFCLU_SHA256="15c6a80e33113519a71568b73d4d3b915d77fb2119e71a80c2ef45cf1c164988"

# Runs scripts/cnsa2/wolfssl.sh in the pinned Debian image, with the extra
# docker options before `--` and the script's steps after it.
cnsa2_wolfssl() {
  local opts=()
  while [ $# -gt 0 ] && [ "$1" != "--" ]; do
    opts+=("$1")
    shift
  done
  shift
  local image
  image="$("$root/scripts/pull-image.sh" "$CNSA2_DEBIAN")"
  docker run --rm \
    -e WOLFSSL_TAG="$CNSA2_WOLFSSL_TAG" -e WOLFSSL_SHA256="$CNSA2_WOLFSSL_SHA256" \
    -e WOLFCLU_TAG="$CNSA2_WOLFCLU_TAG" -e WOLFCLU_SHA256="$CNSA2_WOLFCLU_SHA256" \
    -e OPENSSL_PKG="$CNSA2_OPENSSL_PKG" -e UID_GID="$(id -u):$(id -g)" \
    -v "$root/scripts/cnsa2:/in:ro" \
    "${opts[@]}" \
    "$image" bash /in/wolfssl.sh "$@"
}
