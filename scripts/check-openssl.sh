#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Checks the server built on the system's OpenSSL (the cargo feature openssl)
# beside the one built on AWS-LC:
#
#   - its lint, warnings denied, and the vcon library's;
#   - the programs hold one cryptographic library: no AWS-LC in the one, and
#     no OpenSSL compiled in, but the system's named by the dynamic linker;
#   - a build with both libraries, or with none, stops and says so;
#   - what each build writes the other reads (scripts/cross_library.py).
#
# The tests run beside it, in ci.yml's job openssl. Needs OpenSSL 3.5 or
# later with its headers: libssl-dev of Debian 13, or another one that
# OPENSSL_DIR names (with LD_LIBRARY_PATH for the programs it links).
#
# Run with: bash scripts/check-openssl.sh
set -euo pipefail
cd "$(dirname "$0")/.."

"${OPENSSL_DIR:+$OPENSSL_DIR/bin/}openssl" version
server=(-p vcon-server --locked --no-default-features --features "openssl,s3,tui,postgres,fleet")
cargo clippy "${server[@]}" --all-targets -- -D warnings
cargo clippy -p vcon --locked --features openssl --all-targets -- -D warnings

if cargo tree "${server[@]}" --edges normal,build --prefix none | grep -E '^(aws-lc|ring |openssl-src)'; then
  echo "check-openssl: the server on OpenSSL holds a second cryptographic library" >&2
  exit 1
fi

# refused <words of the message> <cargo arguments>: a build that must stop.
refused() {
  local words="$1" said
  shift
  if said="$(cargo check -p vcon-server --lib --locked "$@" 2>&1)"; then
    echo "check-openssl: a build with $* passed" >&2
    exit 1
  fi
  if ! grep -qF "$words" <<<"$said"; then
    printf 'check-openssl: a build with %s stopped, but not for its library:\n%s\n' "$*" "$said" >&2
    exit 1
  fi
}
refused "vcon-server needs a cryptographic library" --no-default-features
refused "the cargo features aws-lc and openssl are both on" --features openssl

cargo build "${server[@]}"
built="${CARGO_TARGET_DIR:-target}/debug/vcon-server"
cp "$built" "$built-openssl"
ldd "$built-openssl" | grep -F libcrypto.so.3
cargo build -p vcon-server --locked
if ldd "$built" | grep -F libcrypto; then
  echo "check-openssl: the server on AWS-LC links the system's OpenSSL" >&2
  exit 1
fi
"$built" --version
"$built-openssl" --version
python3 -I scripts/cross_library.py "$built" "$built-openssl"
echo "check-openssl: ok"
