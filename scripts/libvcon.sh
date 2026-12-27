#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Builds libvcon, the C library of crates/vcon-capi, and tests it as a C
# program meets it: installed, found with pkg-config. One script, so CI, the
# release and a developer build it the same way.
#
#   scripts/libvcon.sh pin TOOL         name, version, sha256, URL and file of
#                                       this CPU's cargo-c or cbindgen, as
#                                       key=value lines
#   scripts/libvcon.sh tools [DIR]      put both in target/libvcon/bin, from
#                                       DIR/<tool>/<file> when it is there
#   scripts/libvcon.sh header [--write] compare assets/vcon.h with the header
#                                       cbindgen makes, or write it
#   scripts/libvcon.sh install DEST     build it, installed under
#                                       DEST/usr/local
#   scripts/libvcon.sh test DEST        the C tests on an installed copy:
#                                       C and C++, the page's example, fork,
#                                       valgrind, no side effects, the names
#                                       it exports and the libraries it needs
#   scripts/libvcon.sh system           the page's example with the library the
#                                       system has installed
#   scripts/libvcon.sh panic            a build with a planted panic answers
#                                       VCON_INTERNAL
#   scripts/libvcon.sh asan             the C tests against a build with
#                                       AddressSanitizer, leaks included
#   scripts/libvcon.sh abi              compare the ABI with the newest
#                                       release that has the library
#   scripts/libvcon.sh version          fail when the library changed since that
#                                       release and its version did not
#   scripts/libvcon.sh cost DEST        what one call costs
#   scripts/libvcon.sh archive TARGET OUT   the release archive
#   scripts/libvcon.sh deb ARCHIVE OUT  the Debian packages of an archive
#
# cargo-c sets the soname and writes vcon.pc. The library keeps panic =
# "unwind", which it needs to answer VCON_INTERNAL: nothing here may set
# -Cpanic=abort.
set -euo pipefail
# The files of an archive or a package are readable by all, writable by one.
umask 022

cargo_c_version=0.10.28
cbindgen_version=0.29.4

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
crate="$root/crates/vcon-capi"
work="${CARGO_TARGET_DIR:-$root/target}/libvcon"
c="$crate/tests/c"
warnings=(-O1 -g -Wall -Wextra -Werror)

die() { echo "libvcon.sh: $*" >&2; exit 1; }
rules() { python3 -I "$root/scripts/libvcon_rules.py" "$@"; }

# The version a Cargo.toml on standard input gives. All of it is read: a
# writer whose reader ends early fails, and with it the pipe.
number() { sed -n 's/^version = "\(.*\)"$/\1/p' | sed -n 1p; }

version() { number < "$crate/Cargo.toml"; }

# The tag of the newest release that has the library, of those this commit
# comes after: a branch that keeps an older line is held to its own.
last_release() {
  local tag
  for tag in $(git -C "$root" tag --merged HEAD --list 'v[0-9]*' --sort=-v:refname); do
    case "$tag" in *-*) continue ;; esac
    if git -C "$root" cat-file -e "$tag:crates/vcon-capi/Cargo.toml" 2>/dev/null; then
      echo "$tag"
      return
    fi
  done
  die "no tag of a release that has libvcon is here; run git fetch --tags (in a fork, from NormB/vcon-server)"
}

# The pinned asset of tool $1 for this CPU: ver, sha, url and file. The
# hashes are those GitHub lists for the release's assets.
asset() {
  case "$1-$(uname -m)" in
    cargo-c-x86_64) sha=debde8114216946e3f48cd8ec0c92e79734ec728baacd73e99d2889b56f18b3b ;;
    cargo-c-aarch64) sha=8a04c74e5e430a8d508142cdbe6174583b9f268f16904484484d75bbffcb01c0 ;;
    cbindgen-x86_64) sha=27ac237e2ad3ffaffc8ecce0c03e3caa1d1b09e691906c3cb0967367ff6d783d ;;
    cbindgen-aarch64) sha=1838dfc7ddfb7e941556505fa6eebc5c28553eb03118980262c760594e240bdb ;;
    *) die "no pinned $1 for $(uname -m)" ;;
  esac
  if [ "$1" = cargo-c ]; then
    ver="$cargo_c_version"
    file="cargo-c-$(uname -m)-unknown-linux-musl.tar.gz"
    url="https://github.com/lu-zero/cargo-c/releases/download/v$ver/$file"
  else
    ver="$cbindgen_version"
    file="cbindgen-ubuntu22.04"
    [ "$(uname -m)" = x86_64 ] || file+="-$(uname -m)"
    url="https://github.com/mozilla/cbindgen/releases/download/$ver/$file"
  fi
}

cmd_pin() {
  asset "$1"
  printf '%s\n' "name=$1" "version=$ver" "sha256=$sha" "url=$url" "file=$file"
}

cmd_tools() {
  local tool from
  mkdir -p "$work/bin" "$work/archives"
  for tool in cargo-c cbindgen; do
    asset "$tool"
    from="${1:-$work/archives}/$tool/$file"
    "$root/scripts/fetch-pinned.sh" --url "$url" --sha256 "$sha" --dest "$from"
    case "$tool" in
      cargo-c) tar xzf "$from" -C "$work/bin" ;;
      cbindgen) install -m 0755 "$from" "$work/bin/cbindgen" ;;
    esac
  done
}

need() {
  local have=""
  export PATH="$work/bin:$PATH"
  asset "$1"
  case "$1" in
    cargo-c) have="$(cargo-cinstall --version 2>/dev/null || true)" ;;
    cbindgen) have="$(cbindgen --version 2>/dev/null || true)" ;;
  esac
  case " $have " in
    *" $ver"[\ +]*) ;;
    *) die "$1 $ver is not there; run scripts/libvcon.sh tools" ;;
  esac
}

cmd_header() {
  need cbindgen
  local made="$work/vcon.h"
  cbindgen --quiet --config "$crate/cbindgen.toml" "$crate/src/lib.rs" -o "$made"
  if [ "${1:-}" = --write ]; then
    cp "$made" "$crate/assets/vcon.h"
  elif ! diff -u "$crate/assets/vcon.h" "$made"; then
    die "assets/vcon.h is not the header of src/lib.rs; run scripts/libvcon.sh header --write"
  else
    echo "libvcon.sh: assets/vcon.h is the header of src/lib.rs"
  fi
}

# cinstall DEST [ARGS...]: from the tree $tree, the one of this script unless
# said otherwise.
cinstall() {
  local dest="$1"
  shift
  (cd "${tree:-$root}" && cargo cinstall --release --locked -p vcon-capi \
    --destdir "$dest" --prefix /usr/local --libdir /usr/local/lib "$@")
}

cmd_install() {
  need cargo-c
  mkdir -p "$1"
  cinstall "$(cd "$1" && pwd)"
}

# Points pkg-config, the compiler and the loader at the copy under $1, or
# with no argument at the system's.
use() {
  mkdir -p "$work/tests"
  if [ -n "${1:-}" ]; then
    local dest
    dest="$(cd "$1" && pwd)"
    export PKG_CONFIG_PATH="$dest/usr/local/lib/pkgconfig" PKG_CONFIG_SYSROOT_DIR="$dest"
    export LD_LIBRARY_PATH="$dest/usr/local/lib"
  fi
  read -ra flags < <(pkg-config --cflags --libs vcon)
}

# program NAME: the C test NAME, linked with the library in use.
program() {
  cc -std=c11 "${warnings[@]}" "$c/$1.c" -o "$work/tests/$1" "${flags[@]}"
}

cmd_test() {
  local dest="$1" lib="$1/usr/local/lib" out="$work/tests" name
  use "$dest"
  [ "$(pkg-config --modversion vcon)" = "$(version)" ] || die "vcon.pc names another version"

  echo "== the names it exports and the libraries it needs"
  nm -D --defined-only "$lib/libvcon.so" | rules symbols "$crate/assets/vcon.h"
  readelf -d "$lib/libvcon.so" | rules needed "$(version)"
  ldd "$lib/libvcon.so"

  echo "== every function, from C, from C++ and linked statically"
  for name in all fork quiet; do program "$name"; done
  "$out/all" "$(version)"
  c++ -x c++ -std=c++17 "${warnings[@]}" "$c/all.c" -o "$out/all-cxx" "${flags[@]}"
  "$out/all-cxx" "$(version)"
  cc -std=c11 "${warnings[@]}" -I"$dest/usr/local/include" "$c/all.c" "$lib/libvcon.a" \
    -o "$out/all-static" -lpthread -ldl -lm
  env -u LD_LIBRARY_PATH "$out/all-static" "$(version)"

  echo "== the example of the page"
  example

  echo "== in a program that forks"
  "$out/fork" parent
  "$out/fork" child

  echo "== under valgrind"
  for name in all example; do
    (cd "$out" && valgrind --quiet --leak-check=full --show-leak-kinds=all \
      --errors-for-leak-kinds=all --error-exitcode=1 "./$name" "$(version)" >/dev/null)
  done
  echo "valgrind: no error and no leak"

  echo "== no side effects"
  strace -f -o "$out/quiet.trace" "$out/quiet"
  rules quiet "$out/quiet.trace"
}

# Compiles the page's example with the flags the page gives, runs it, and
# compares what it prints with the page.
example() {
  cc -Wall -Werror "$crate/examples/hangup.c" -o "$work/tests/example" "${flags[@]}"
  (cd "$work/tests" && ./example > example.out)
  rules page "$root/website/content/docs/libvcon.md" "$work/tests/example.out"
}

cmd_system() {
  use
  example
}

cmd_panic() {
  need cargo-c
  # A target directory and an install of its own: this build must not be
  # taken for the real one.
  local dest="$work/panic/dest"
  mkdir -p "$dest"
  RUSTFLAGS="${RUSTFLAGS:-} --cfg vcon_capi_panic" CARGO_TARGET_DIR="$work/panic/target" cinstall "$dest"
  use "$dest"
  program panic
  "$work/tests/panic"
}

cmd_asan() {
  local nightly host lib name std=()
  nightly="$(sed -n 's/^channel = "\(nightly-[0-9-]*\)"$/\1/p' "$root/fuzz/rust-toolchain.toml")"
  host="$(uname -m)-unknown-linux-gnu"
  mkdir -p "$work/tests"
  # The standard library is rebuilt with the sanitizer too, but not on
  # aarch64: there the sanitizer's own start calls Rust's atomics, which
  # would look for its shadow memory before it is there. The sanitizer itself
  # comes from clang, which links the program.
  [ "$(uname -m)" = aarch64 ] || std=(-Zbuild-std)
  (cd "$root" && RUSTFLAGS="-Zsanitizer=address -Zexternal-clangrt" CARGO_TARGET_DIR="$work/asan" \
    cargo "+$nightly" rustc --locked -p vcon-capi --lib --crate-type staticlib \
    "${std[@]}" --target "$host")
  lib="$work/asan/$host/debug/libvcon_capi.a"
  export ASAN_OPTIONS=detect_leaks=1:detect_stack_use_after_return=1
  for name in all fork quiet; do
    clang -std=c11 "${warnings[@]}" -fsanitize=address -I"$crate/assets" "$c/$name.c" "$lib" \
      -o "$work/tests/$name-asan" -lpthread -ldl -lm
  done
  "$work/tests/all-asan" "$(version)"
  "$work/tests/quiet-asan"
  "$work/tests/fork-asan" parent
}

# The library of the tree $1, with the debugging information abidiff reads.
with_types() {
  tree="$1" CARGO_PROFILE_RELEASE_DEBUG=2 CARGO_PROFILE_RELEASE_STRIP=none \
    CARGO_TARGET_DIR="$work/abi/target" cinstall "$2"
}

# abi_verdict OLD NEW: 0 unless the ABI is broken under one soname.
abi_verdict() {
  local status=0
  abidiff --no-added-syms --suppressions "$crate/tests/abi.suppr" "$1" "$2" || status=$?
  # The whole report too: the suppression also hides a member that went into
  # padding, which leaves the size of its structure as it was.
  { abidiff --no-added-syms "$1" "$2" || true; } | rules abi "$status" "$(readelf -d "$1" | sed -n 's/.*soname: \[\(.*\)\]/\1/p')" \
    "$(readelf -d "$2" | sed -n 's/.*soname: \[\(.*\)\]/\1/p')"
}

# The verdict on small libraries with one change each, so that a comparison
# that sees nothing cannot pass.
abi_plants() {
  local dir="$work/abi/plants" name want flags
  mkdir -p "$dir"
  while read -r name want flags; do
    # shellcheck disable=SC2086  # the flags are words, split on purpose
    cc -shared -fPIC -g -Wl,-soname,libplant.so.0 $flags "$c/abi_plant.c" -o "$dir/$name.so"
    local got=broken
    if abi_verdict "$dir/base.so" "$dir/$name.so" > "$dir/$name.txt"; then got=kept; fi
    if [ "$got" != "$want" ]; then
      cat "$dir/$name.txt" >&2
      die "the ABI check says $got of the plant $name, which is $want"
    fi
  done <<'PLANTS'
base kept
added-function kept -DADDED_FUNCTION
grown-call kept -DGROWN_CALL
grown-in-padding broken -DGROWN_IN_PADDING
wider-argument broken -DWIDER_ARGUMENT
moved-member broken -DMOVED_MEMBER
grown-party broken -DGROWN_PARTY
no-function broken -DNO_FUNCTION
new-soname kept -DWIDER_ARGUMENT -Wl,-soname,libplant.so.1
PLANTS
  echo "abi: each planted change has its verdict"
}

cmd_abi() {
  need cargo-c
  abi_plants
  local last old="$work/abi/old"
  last="$(last_release)"
  rm -rf "$work/abi/tree" "$old" "$work/abi/new"
  mkdir -p "$work/abi/tree" "$old" "$work/abi/new"
  git -C "$root" archive "$last" | tar x -C "$work/abi/tree"
  with_types "$work/abi/tree" "$old"
  with_types "$root" "$work/abi/new"
  echo "== the ABI of $last and of this tree"
  abi_verdict "$old/usr/local/lib/libvcon.so" "$work/abi/new/usr/local/lib/libvcon.so"
}

cmd_version() {
  local last old
  last="$(last_release)"
  old="$(git -C "$root" show "$last:crates/vcon-capi/Cargo.toml" | number)"
  git -C "$root" diff --name-only --no-renames "$last" -- crates/vcon crates/vcon-capi \
    | rules version "$last" "$old" "$(version)"
}

cmd_cost() {
  use "$1"
  cc -std=c11 -O2 -Wall -Wextra -Werror "$c/cost.c" -o "$work/tests/cost" "${flags[@]}"
  "$work/tests/cost"
}

cmd_archive() {
  need cargo-c
  local target="$1" out="$2" name stage
  [ "$target" = "$(rustc -vV | sed -n 's/^host: //p')" ] || die "$target is not this machine"
  name="libvcon-$(version)-$target"
  mkdir -p "$out"
  out="$(cd "$out" && pwd)"
  stage="$work/archive"
  rm -rf "$stage"
  mkdir -p "$stage/$name"
  # On aarch64 rustc's own linker, as scripts/reproducible-build.sh has it:
  # .cargo/config.toml names another for test builds.
  RUSTFLAGS="$(bash "$root/scripts/reproducible-build.sh" rustflags)" \
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=cc \
    CARGO_TARGET_DIR="$work/release" cinstall "$stage"
  mv "$stage"/usr/local/* "$stage/$name/"
  install -D -m 0644 -t "$stage/$name/share/doc/libvcon" \
    "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$crate/README.md" "$crate/examples/hangup.c"
  # One commit gives one archive: names sorted, no owner, the commit's time.
  tar --sort=name --owner=0 --group=0 --numeric-owner \
    --mtime="@$(bash "$root/scripts/reproducible-build.sh" epoch)" \
    -C "$stage" -c "$name" | gzip -n > "$out/$name.tar.gz"
  printf '%s\n' "$out/$name.tar.gz"
}

cmd_deb() {
  local archive="$1" out="$2" name version target arch multiarch so stage
  name="$(basename "$archive" .tar.gz)"
  version="$(sed -E 's/^libvcon-([0-9.]+)-.*/\1/' <<< "$name")"
  target="${name#"libvcon-$version-"}"
  case "$target" in
    x86_64-*) arch=amd64 multiarch=x86_64-linux-gnu ;;
    aarch64-*) arch=arm64 multiarch=aarch64-linux-gnu ;;
    *) die "$archive is of no target that has a package" ;;
  esac
  mkdir -p "$out"
  stage="$(mktemp -d)"
  tar xzf "$archive" -C "$stage"
  local from="$stage/$name" run="$stage/run" dev="$stage/dev" lib="usr/lib/$multiarch"
  so="$(readelf -d "$from/lib/libvcon.so" | sed -n 's/.*soname: \[libvcon\.so\.\(.*\)\]/\1/p')"
  [ -n "$so" ] || die "$archive holds a library with no soname"
  mkdir -p "$run/$lib" "$dev/$lib/pkgconfig" "$dev/usr/include"
  cp -P "$from/lib/libvcon.so."* "$run/$lib/"
  cp -P "$from/lib/libvcon.so" "$from/lib/libvcon.a" "$dev/$lib/"
  cp "$from/include/vcon.h" "$dev/usr/include/"
  sed -e 's|^prefix=.*|prefix=/usr|' -e "s|^libdir=.*|libdir=\${prefix}/lib/$multiarch|" \
    "$from/lib/pkgconfig/vcon.pc" > "$dev/$lib/pkgconfig/vcon.pc"
  chmod 0644 "$run/$lib/libvcon.so.$version"
  deb "$run" "libvcon$so" libs "libc6 (>= ${GLIBC_FLOOR:-2.34}), libgcc-s1" \
    "checks and builds vCons (the library)"
  echo "activate-noawait ldconfig" > "$run/DEBIAN/triggers"
  # What dpkg-shlibdeps writes for a program that links the library: at least
  # the version of the header, whose sizes the library checks.
  echo "libvcon $so libvcon$so (>= $version)" > "$run/DEBIAN/shlibs"
  deb "$dev" libvcon-dev libdevel "libvcon$so (= $version-1)" \
    "checks and builds vCons (header and static library)"
  local package
  for package in "$run" "$dev"; do
    find "$package" -type d -exec chmod 0755 {} +
    dpkg-deb --root-owner-group --build "$package" "$out"
  done
  rm -rf "$stage"
}

# deb DIR PACKAGE SECTION DEPENDS SUMMARY: the control file and the licence.
deb() {
  local doc="$1/usr/share/doc/$2"
  mkdir -p "$1/DEBIAN" "$doc"
  cat "$from/share/doc/libvcon/LICENSE-MIT" > "$doc/copyright"
  printf '\nOr, at your option, the Apache License, Version 2.0:\n\n' >> "$doc/copyright"
  cat "$from/share/doc/libvcon/LICENSE-APACHE" >> "$doc/copyright"
  cat > "$1/DEBIAN/control" <<CONTROL
Package: $2
Version: $version-1
Architecture: $arch
Multi-Arch: same
Section: $3
Priority: optional
Depends: $4
Maintainer: The vcon-server contributors
Homepage: https://vcon-server.com/docs/libvcon/
Description: $5
 libvcon checks a vCon by the rules of vcon-server, and builds one from a
 finished call. It keeps no state, opens nothing and starts no thread.
CONTROL
}

usage() { sed -n 's/^#   \(scripts\/libvcon.sh .*\)/\1/p' "$0" >&2; exit 2; }

command="${1:-}"
shift || true
case "$command:$#" in
  pin:1 | tools:[01] | header:[01] | install:1 | test:1 | system:0 | panic:0 | asan:0 | abi:0 | version:0 | cost:1 | archive:2 | deb:2)
    "cmd_$command" "$@" ;;
  *) usage ;;
esac
