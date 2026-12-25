#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Builds the release binaries, vcon-server and vcon-client, so that one commit
# gives the same bytes wherever it is built, and checks that it does.
#
# Usage:
#   reproducible-build.sh build <target-triple>
#       the release build: `cargo build --release --locked -p vcon-server
#       --features postgres,fleet` for <target-triple> (the default features,
#       the PostgreSQL catalog preview and fleet support;
#       tests/release_features.rs reads the feature list from the command
#       below and holds the pages and CI to it), with the path remaps
#       appended to RUSTFLAGS, SOURCE_DATE_EPOCH set to the commit's time,
#       VCON_SERVER_COMMIT set to the commit (the inventory's build.commit),
#       and the target directory at $TARGET_DIR below; then `cargo build
#       --release --locked -p vcon-client`, on its own, so that no feature of
#       the server is in the client. Prints the path of vcon-server last;
#       vcon-client is beside it. release.yml builds through this.
#   reproducible-build.sh check <target-triple> <workdir> [<rev>]
#       clones <rev> (default HEAD) into <workdir>/a and <workdir>/b, builds
#       each with `build`, the second with a CARGO_HOME of its own, and
#       compares the two of each binary byte for byte. Exits 1 with the evidence
#       when they differ. <workdir> is deleted on success, kept on failure.
#   reproducible-build.sh rebuild <target-triple> <workdir>
#       the second build of a release: clones HEAD into <workdir>/b and
#       builds it there with `build` and a CARGO_HOME of its own, as
#       `check` builds its b. Prints the path of vcon-server last;
#       vcon-client is beside it. release.yml compares both with the
#       binaries of the archives before it publishes.
#   reproducible-build.sh compare <file-a> <file-b>
#       the verdict `check` uses: 0 when identical, else 1 and the evidence.
#   reproducible-build.sh epoch
#       prints the SOURCE_DATE_EPOCH a build here uses: the one set, else
#       the commit's time.
#   reproducible-build.sh rustflags
#       prints the path remaps, for the build of libvcon (scripts/libvcon.sh
#       archive).
#
# Modeled on sipnab's scripts/reproducible-build.sh. Measured on the
# runners on 2026-10-27: two plain release builds of one commit, in two
# checkouts with two CARGO_HOMEs, differed in 15199184 bytes. Three causes,
# each removed here:
#
#   1. Panic locations in registry crates name $CARGO_HOME/registry/src.
#      Remapped for rustc with --remap-path-prefix.
#   2. The vendored OpenSSL compiles its install prefix into libcrypto.
#      openssl-src before 400.0.3 put it in cargo's target directory, so
#      the target directory is one fixed path, $TARGET_DIR, for every build.
#      Now the prefix is fixed too, and scripts/check_build_paths.py holds
#      each release binary to naming no directory of the build.
#   3. OpenSSL writes its build date into the library, from
#      SOURCE_DATE_EPOCH when it is set (util/mkbuildinf.pl), else from the
#      clock. Set here to the commit's time.
#
# Not done, and why: sipnab also passes the remaps to the C compiler as
# -ffile-prefix-map in CFLAGS. Here that makes the builds differ, because
# OpenSSL records its compiler flags in the library ("compiler: cc ..."),
# so the checkout's path entered the binary through them (seen in the run
# that tried it). Without them the two builds are identical: cargo's
# release profile strips the debug information that would name the C
# sources' paths.
#
# A rebuild must also hold fixed the Rust toolchain (rust-toolchain.toml)
# and the C compiler and linker: release.yml and reproducible.yml build in
# the AlmaLinux 9 container they name by digest, prepared by
# scripts/release-build-env.sh, which also sets the glibc floor (2.34).

set -euo pipefail

die() { printf 'reproducible-build: %s\n' "$*" >&2; exit 1; }

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
# Fixed for the reason in 2 above. Not under the checkout, so two checkouts
# share it; `check` builds one at a time and empties it in between.
TARGET_DIR=/tmp/vcon-server-release-target

# THE rule: each prefix that varies between builders and the fixed name it
# becomes. The checkout is last: rustc applies the last remap that matches.
remap_pairs() {
  local cargo_home="${CARGO_HOME:-$HOME/.cargo}" p
  for p in "$ROOT" "$cargo_home"; do
    case "$p" in
      *[[:space:]]*) die "cannot remap '$p': RUSTFLAGS is split on whitespace. Build from a path without it." ;;
    esac
  done
  printf '%s=/cargo\n' "$cargo_home"
  printf '%s=/vcon-server\n' "$ROOT"
}

rustflags() {
  local out="" p
  for p in $(remap_pairs); do out="${out:+$out }--remap-path-prefix=$p"; done
  printf '%s\n' "$out"
}

# THE build time: SOURCE_DATE_EPOCH as the caller set it, else the time of
# the commit that is built. An empty value is no value (a run by hand that
# fills no input). The binary holds this time (cause 3 above), so two
# commits with one tree give two binaries: a pull request is built from
# its merge commit, whose time is not the time of the commit a release is
# tagged on, and its digest never equals the release's.
build_epoch() {
  local epoch="${SOURCE_DATE_EPOCH:-}"
  if [ -z "$epoch" ]; then
    epoch=$(git -C "$ROOT" log -1 --format=%ct HEAD 2>/dev/null) \
      || die "$ROOT is not a git checkout, so there is no commit time for SOURCE_DATE_EPOCH. Build from a checkout, or set it."
  fi
  case "$epoch" in
    ''|*[!0-9]*) die "SOURCE_DATE_EPOCH must be a whole number of seconds, not '$epoch'" ;;
  esac
  printf '%s\n' "$epoch"
}

cmd_epoch() {
  [ $# -eq 0 ] || die "usage: $0 epoch"
  build_epoch
}

# Clones commit $2 into $1/$3, builds it there for target $4 with the
# CARGO_HOME $5, and copies the binaries to $1/$3-dist. The
# target directory must not exist before and does not exist after.
build_in_clone() {
  local work="$1" head="$2" d="$3" target="$4" cargo_home="$5" bin
  git clone --quiet --no-checkout "$ROOT" "$work/$d"
  git -C "$work/$d" checkout --quiet --detach "$head"
  printf '== build %s in %s (CARGO_HOME=%s)\n' "$d" "$work/$d" "$cargo_home" >&2
  bin=$(CARGO_HOME="$cargo_home" bash "$work/$d/scripts/reproducible-build.sh" build "$target" | tail -1)
  mkdir -p "$work/$d-dist"
  cp "$bin" "${bin%/*}/vcon-client" "$work/$d-dist/"
  rm -rf "$TARGET_DIR"
}

cmd_rebuild() {
  [ $# -eq 2 ] || die "usage: $0 rebuild <target-triple> <workdir>"
  local target="$1" work="$2" head
  [ ! -e "$work" ] || die "$work exists; give rebuild a new directory"
  # Never removes a directory it did not make.
  [ ! -e "$TARGET_DIR" ] || die "$TARGET_DIR exists; rebuild needs it empty. Remove it first."
  head=$(git -C "$ROOT" rev-parse --verify 'HEAD^{commit}')
  # The time of the commit here, handed to the clone's build as it is.
  SOURCE_DATE_EPOCH=$(build_epoch)
  export SOURCE_DATE_EPOCH
  mkdir -p "$work"
  work=$(cd "$work" && pwd -P)
  build_in_clone "$work" "$head" b "$target" "$work/cargo-home-b"
  printf '%s\n' "$work/b-dist/vcon-server"
}

cmd_build() {
  [ $# -eq 1 ] || die "usage: $0 build <target-triple>"
  local target="$1"
  cd "$ROOT"
  SOURCE_DATE_EPOCH=$(build_epoch)
  export SOURCE_DATE_EPOCH
  # The commit the binary names as build.commit in GET /admin/inventory
  # (src/inventory.rs reads it at compile time). The same for every build
  # of one commit, so it keeps the build reproducible.
  VCON_SERVER_COMMIT=$(git -C "$ROOT" rev-parse --verify 'HEAD^{commit}') \
    || die "$ROOT is not a git checkout, so there is no commit for VCON_SERVER_COMMIT. Build from a checkout."
  export VCON_SERVER_COMMIT
  # The inputs beyond the tree, so a log shows why two digests differ.
  printf 'reproducible-build: commit %s, SOURCE_DATE_EPOCH=%s\n' \
    "$VCON_SERVER_COMMIT" "$SOURCE_DATE_EPOCH" >&2
  # Appended, never replacing what the caller set.
  RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }$(rustflags)"
  export RUSTFLAGS
  export CARGO_TARGET_DIR="$TARGET_DIR"
  # The linker is held fixed: .cargo/config.toml names scripts/cc-lld.sh for
  # test builds on aarch64, and a release binary is linked by rustc's
  # default for its target, as before. That default is cc on aarch64; on
  # x86_64 it is left alone, since naming any linker there would change how
  # rustc picks its own lld.
  case "$target" in
    aarch64-unknown-linux-gnu) export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=cc ;;
  esac
  cargo build --release --locked -p vcon-server --features postgres,fleet --target "$target" >&2
  cargo build --release --locked -p vcon-client --target "$target" >&2
  printf '%s\n' "$TARGET_DIR/$target/release/vcon-server"
}

cmd_compare() {
  [ $# -eq 2 ] || die "usage: $0 compare <file-a> <file-b>"
  local a="$1" b="$2"
  [ -f "$a" ] || die "no such file: $a"
  [ -f "$b" ] || die "no such file: $b"
  if cmp -s "$a" "$b"; then
    printf 'identical: %s  %s\n' "$(sha256sum "$a" | cut -d' ' -f1)" "$a"
    return 0
  fi
  printf 'NOT reproducible: %s and %s differ\n' "$a" "$b"
  sha256sum "$a" "$b"
  printf 'differing bytes: %s (the first ones: offset, octal a, octal b)\n' \
    "$(cmp -l "$a" "$b" | wc -l | tr -d ' ')"
  cmp -l "$a" "$b" | head -10 || true
  printf 'strings that differ (< a, > b):\n'
  diff <(strings -n 6 "$a") <(strings -n 6 "$b") | head -40 || true
  return 1
}

cmd_check() {
  [ $# -eq 2 ] || [ $# -eq 3 ] || die "usage: $0 check <target-triple> <workdir> [<rev>]"
  local target="$1" work="$2" head d cargo_home ok=0
  [ ! -e "$work" ] || die "$work exists; give check a new directory"
  # Never removes a directory it did not make.
  [ ! -e "$TARGET_DIR" ] || die "$TARGET_DIR exists; check needs it empty for each build. Remove it first."
  head=$(git -C "$ROOT" rev-parse --verify "${3:-HEAD}^{commit}")
  mkdir -p "$work"
  work=$(cd "$work" && pwd -P)
  for d in a b; do
    # A CARGO_HOME of its own for b, so the registry's path varies as well
    # as the checkout's. rustup's toolchains are found through RUSTUP_HOME.
    if [ "$d" = a ]; then cargo_home="${CARGO_HOME:-$HOME/.cargo}"; else cargo_home="$work/cargo-home-b"; fi
    build_in_clone "$work" "$head" "$d" "$target" "$cargo_home"
  done
  for d in vcon-server vcon-client; do
    cmd_compare "$work/a-dist/$d" "$work/b-dist/$d" || ok=1
  done
  if [ "$ok" -ne 0 ]; then
    printf 'kept %s for inspection\n' "$work" >&2
    return 1
  fi
  rm -rf "$work"
}

main() {
  case "${1:-}" in
    build) shift; cmd_build "$@" ;;
    check) shift; cmd_check "$@" ;;
    compare) shift; cmd_compare "$@" ;;
    rebuild) shift; cmd_rebuild "$@" ;;
    epoch) shift; cmd_epoch "$@" ;;
    rustflags) rustflags ;;
    *) die "usage: $0 build <target> | rebuild <target> <workdir> | check <target> <workdir> [<rev>] | compare <a> <b> | epoch | rustflags" ;;
  esac
}

main "$@"
