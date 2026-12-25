#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Packages vcon-client, the client program, for a release (release.yml).
#
#   scripts/client-package.sh archive BIN VERSION TARGET OUT
#       OUT/vcon-client-VERSION-TARGET.tar.gz: the program BIN, its README and
#       the two license files. Prints the archive's path.
#   scripts/client-package.sh deb ARCHIVE OUT
#       the Debian package vcon-client of that archive, in OUT, so the package
#       and the archive hold one binary. It needs dpkg-deb. Prints the
#       package's path.
#
# The oldest glibc is GLIBC_FLOOR, 2.34 unless set; release.yml holds the
# binary to it before it is packaged.
set -euo pipefail

die() { printf 'client-package: %s\n' "$*" >&2; exit 1; }

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)

cmd_archive() {
  [ $# -eq 4 ] || die "usage: $0 archive <binary> <version> <target> <out>"
  local bin="$1" name="vcon-client-$2-$3" out="$4" stage
  [ -x "$bin" ] || die "no program at $bin"
  mkdir -p "$out"
  stage="$(mktemp -d)"
  mkdir "$stage/$name"
  cp "$bin" "$stage/$name/vcon-client"
  cp "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$ROOT/crates/vcon-client/README.md" "$stage/$name/"
  tar czf "$out/$name.tar.gz" -C "$stage" "$name"
  rm -rf "$stage"
  printf '%s\n' "$out/$name.tar.gz"
}

cmd_deb() {
  [ $# -eq 2 ] || die "usage: $0 deb <archive> <out>"
  local archive="$1" out="$2" name arch version stage root doc package
  name="$(basename "$archive" .tar.gz)"
  case "$name" in
    vcon-client-*-x86_64-unknown-linux-gnu) arch=amd64 ;;
    vcon-client-*-aarch64-unknown-linux-gnu) arch=arm64 ;;
    *) die "$archive is not an archive of vcon-client for a target that has a package" ;;
  esac
  version="${name#vcon-client-}"
  version="${version%-*-unknown-linux-gnu}"
  # A run by hand builds 0.7.2-dev.<commit>: `~` sorts it before 0.7.2.
  version="$(tr - '~' <<< "$version")"
  mkdir -p "$out"
  stage="$(mktemp -d)"
  tar xzf "$archive" -C "$stage"
  root="$stage/root" doc="$stage/root/usr/share/doc/vcon-client"
  mkdir -p "$root/DEBIAN" "$root/usr/bin" "$doc"
  install -m 0755 "$stage/$name/vcon-client" "$root/usr/bin/vcon-client"
  install -m 0644 "$stage/$name/README.md" "$doc/README.md"
  {
    cat "$stage/$name/LICENSE-MIT"
    printf '\nOr, at your option, the Apache License, Version 2.0:\n\n'
    cat "$stage/$name/LICENSE-APACHE"
  } > "$doc/copyright"
  chmod 0644 "$doc/copyright"
  cat > "$root/DEBIAN/control" <<CONTROL
Package: vcon-client
Version: $version-1
Architecture: $arch
Section: net
Priority: optional
Depends: libc6 (>= ${GLIBC_FLOOR:-2.34}), libgcc-s1
Recommends: ca-certificates
Maintainer: The vcon-server contributors
Homepage: https://vcon-server.com/docs/vcon-client/
Description: uses a vcon-server from another machine
 vcon-client stores vCons on a running vcon-server, reads them back, lists
 them, checks them before they are sent, and compares files with what the
 server holds. It is for the vcon-server of github.com/NormB/vcon-server, not
 for the Conserver of vcon-dev, whose API differs.
CONTROL
  find "$root" -type d -exec chmod 0755 {} +
  package="$out/vcon-client_$version-1_$arch.deb"
  dpkg-deb --root-owner-group --build "$root" "$package" >&2
  rm -rf "$stage"
  printf '%s\n' "$package"
}

case "${1:-}" in
  archive) shift; cmd_archive "$@" ;;
  deb) shift; cmd_deb "$@" ;;
  *) die "usage: $0 archive <binary> <version> <target> <out> | deb <archive> <out>" ;;
esac
