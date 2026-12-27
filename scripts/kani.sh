#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Runs the Kani proofs under crates/ with Kani at one pinned version. One
# script, so CI, the planted-fault check and a developer run a proof the
# same way.
#
#   scripts/kani.sh version          print the pinned version
#   scripts/kani.sh pin              the version, sha256, URL and file name of
#                                    this CPU's release bundle, as key=value
#                                    lines (.github/workflows/kani.yml reads
#                                    them)
#   scripts/kani.sh install          install that version: cargo-kani from
#                                    crates.io, and its release bundle (CBMC,
#                                    the Kani compiler), checked by its SHA-256
#   scripts/kani.sh check            fail unless cargo kani is that version
#   scripts/kani.sh list             the proofs, as "<package> <harness>" lines
#   scripts/kani.sh prove [PACKAGE]  run every proof, or one package's
#   scripts/kani.sh plant [PACKAGE]  plant each fault of scripts/kani-plants.txt
#                                    in the code, run the proofs it names,
#                                    expect each to fail
#
# A proof is a function marked #[kani::proof] in a module compiled only
# under cfg(kani), which only `cargo kani` sets: no other build, clippy run
# or coverage run sees one. Kani builds the crate with its own compiler, a
# nightly its bundle names; the release is still built by the stable
# toolchain of rust-toolchain.toml.
#
# `prove` fails unless Kani verified as many proofs as the source holds, so
# a proof that a filter or a cfg left out is noticed.
#
# Each plant is a line of scripts/kani-plants.txt: package, file, the text
# of exactly one line of that file, the text to put in its place (both
# without indentation), and the proofs that must then fail, separated by
# tabs; the proofs are separated by spaces. A proof must fail by a failed
# check: a build error or a timeout is not a failure of the proof. The file
# is then put back and compared with its copy taken before the plant, byte
# for byte. The copies are kept in target/kani-plant/ until then, so a run
# that is killed is put right by the next one. Every proof needs a plant.
#
# The version, the toolchain and the two hashes are pinned here and nowhere
# else. The hashes are those GitHub lists for the release's assets; the
# toolchain is the one the bundle's rust-toolchain-version file names.
# The bundle goes through scripts/fetch-pinned.sh, the one rule for a
# release asset.
set -euo pipefail
version="0.68.0"
toolchain="nightly-2026-08-21"
here="$(cd "$(dirname "$0")" && pwd)"
# The tree the proofs are in: this checkout, or for the script's own tests
# (scripts/test-kani.sh) a small tree laid out like it.
root="${KANI_ROOT:-$(dirname "$here")}"
download="${KANI_DOWNLOAD:-https://github.com/model-checking/kani/releases/download}"
plants="$root/scripts/kani-plants.txt"
# One proof may take this long before Kani ends it and fails the run.
harness_timeout="${KANI_HARNESS_TIMEOUT:-10m}"

packages=(vcon vcon-server)

# The cargo kani options of one package. vcon-server: the proofs reach
# neither the S3 client nor the terminal UI, so the default features are
# left out of the build; and its proofs of the sealed blob's layout put a
# model in place of the cipher (envelope/proofs.rs), which needs stubbing.
options() {
  case "$1" in
    vcon) ;;
    vcon-server) printf '%s\n' --no-default-features --features aws-lc -Z stubbing ;;
    *) echo "kani.sh: no package named '$1' holds proofs" >&2; return 2 ;;
  esac
}

# This CPU's release bundle: its name and pinned SHA-256.
asset() {
  case "$(uname -m)" in
    x86_64) sha=32e2b484d73ede0bbf64a2cf0879c4259422497d8aec4ee67d448de9ae7843d3 ;;
    aarch64) sha=0042d2688bf1550270def4a79c96aaeea138631818cb4ab5480120f2d51a942c ;;
    *) echo "kani.sh: no pinned Kani bundle for $(uname -m)" >&2; exit 1 ;;
  esac
  name="kani-$version-$(uname -m)-unknown-linux-gnu.tar.gz"
}

check() {
  local have
  have="$(cargo kani --version 2>/dev/null | sed -n '1s/^Kani Rust Verifier \([^ ]*\).*/\1/p' || true)"
  if [ "$have" != "$version" ]; then
    echo "kani.sh: Kani ${have:-is not installed}${have:+ is installed}; this repository runs $version. Run scripts/kani.sh install" >&2
    exit 1
  fi
}

# The proofs in the source, as "<package> <harness>" lines: every function
# under a #[kani::proof] in a file of a package's src/, named as Kani names
# it, by its module path. The files are found by walking the tree, not
# through git: the commit hook runs in a copy of the staged files.
proofs() {
  python3 -I -c '
import pathlib, re, sys
root = pathlib.Path(sys.argv[1])
found = []
for file in sorted(root.glob("crates/*/src/**/*.rs")):
    path = file.relative_to(root).as_posix()
    text = file.read_text(encoding="utf-8")
    if "#[kani::proof]" not in text:
        continue
    _, package, _, *module = path[: -len(".rs")].split("/")
    if module[-1] == "mod":
        module.pop()
    names = re.findall(r"#\[kani::proof\]\n(?:[ \t]*#\[[^\n]*\]\n)*[ \t]*fn ([a-z0-9_]+)\(", text)
    if len(names) != text.count("#[kani::proof]"):
        sys.exit(f"kani.sh: {path}: a #[kani::proof] is not followed by its attributes and a fn")
    found += [package + " " + "::".join(module + [name]) for name in names]
if not found:
    sys.exit("kani.sh: no #[kani::proof] under crates/")
print("\n".join(found))
' "$root"
}

# kani PACKAGE [ARGS...]: cargo kani on one package, with its options.
kani() {
  local package="$1" opts
  shift
  opts="$(options "$package")"
  # shellcheck disable=SC2086  # the options are words, split on purpose
  (cd "$root" && cargo kani -p "$package" $opts -Z unstable-options \
    --harness-timeout "$harness_timeout" --output-format terse "$@")
}

prove() {
  local list package want status
  list="$(proofs)"
  # Not a local: the trap runs once this function has returned.
  log="$(mktemp)"
  trap 'rm -f "$log"' EXIT
  for package in "$@"; do
    want="$(printf '%s\n' "$list" | grep -c "^$package " || true)"
    if [ "$want" -eq 0 ]; then
      echo "kani.sh: package '$package' holds no proof" >&2
      return 2
    fi
    status=0
    kani "$package" 2>&1 | tee "$log" || status=$?
    if [ "$status" -ne 0 ]; then
      echo "kani.sh: $package: a proof failed (cargo kani exit $status)" >&2
      return 1
    fi
    if ! grep -qx "Complete - $want successfully verified harnesses, 0 failures, $want total." "$log"; then
      echo "kani.sh: $package: the source holds $want proofs, and Kani did not report $want verified:" >&2
      grep '^Complete - ' "$log" >&2 || echo "  (no summary line)" >&2
      return 1
    fi
    echo "kani.sh: $package: $want of $want proofs verified"
  done
}

# Puts a planted file back and proves it is the file as it was. The copy
# keeps no timestamp: a restored file must look newer than the planted
# build, or cargo would keep using that build.
restore() {
  cp "$2" "$1"
  touch "$1"
  if ! cmp -s "$1" "$2"; then
    echo "kani.sh: RESTORE FAILED for $1; its copy is $2" >&2
    trap - EXIT
    exit 3
  fi
  : >"$scratch/restored-$(basename "$2")"
}

# On any exit, puts back every file still planted.
restore_all() {
  [ -f "$scratch/planted" ] || return 0
  local path copy
  while IFS=$'\t' read -r path copy; do
    [ -e "$scratch/restored-$(basename "$copy")" ] || restore "$path" "$copy"
  done <"$scratch/planted"
}

plant() {
  local wanted=("$@") list failed=0
  list="$(proofs)"
  # Every proof has a plant, so none can go unchecked, and every plant
  # names proofs that exist.
  local package harness
  while read -r package harness; do
    if ! awk -F'\t' -v p="$package" -v h="$harness" '
      $1 == p { n = split($5, hs, " "); for (i = 1; i <= n; i++) if (hs[i] == h) found = 1 }
      END { exit !found }' "$plants"; then
      echo "kani.sh: proof '$harness' of $package has no plant in scripts/kani-plants.txt" >&2
      failed=1
    fi
  done <<<"$list"
  local file anchor fault harnesses
  while IFS=$'\t' read -r package file anchor fault harnesses; do
    case "$package" in '' | '#'*) continue ;; esac
    for harness in $harnesses; do
      if ! grep -qxF -- "$package $harness" <<<"$list"; then
        echo "kani.sh: a plant names '$harness', which is no proof of $package" >&2
        failed=1
      fi
    done
  done <"$plants"
  [ "$failed" = 0 ] || return 1

  scratch="$root/target/kani-plant"
  if [ -f "$scratch/planted" ]; then
    echo "kani.sh: an earlier run left files planted; putting them back" >&2
    restore_all
  fi
  rm -rf "$scratch"
  mkdir -p "$scratch"
  trap 'restore_all; rm -rf "$scratch"' EXIT
  trap 'exit 130' INT TERM
  local n=0 caught=0
  while IFS=$'\t' read -r package file anchor fault harnesses; do
    case "$package" in '' | '#'*) continue ;; esac
    # No `printf | grep -q`: grep ends at its match, and under pipefail a
    # printf that still writes then fails, and the plant would be left out.
    case " ${wanted[*]} " in *" $package "*) ;; *) continue ;; esac
    n=$((n + 1))
    local path="$root/$file" copy="$scratch/copy-$n"
    cp -p "$path" "$copy"
    printf '%s\t%s\n' "$path" "$copy" >>"$scratch/planted"
    if ! python3 -I - "$path" "$anchor" "$fault" <<'PLANT'
import sys
path, anchor, fault = sys.argv[1:]
lines = open(path, encoding="utf-8").read().split("\n")
hits = [i for i, line in enumerate(lines) if line.strip() == anchor]
if len(hits) != 1:
    sys.exit(f"{len(hits)} lines of {path} read {anchor!r}, not 1")
i = hits[0]
indent = lines[i][: len(lines[i]) - len(lines[i].lstrip())]
lines[i] = indent + fault
open(path, "w", encoding="utf-8").write("\n".join(lines))
PLANT
    then
      echo "kani.sh: plant $n ($file) did not apply" >&2
      return 1
    fi
    if cmp -s "$path" "$copy"; then
      echo "kani.sh: plant $n ($file) left the file unchanged" >&2
      return 1
    fi
    local log="$scratch/log-$n" args=() count=0
    for harness in $harnesses; do
      args+=(--harness "$harness")
      count=$((count + 1))
    done
    set +e
    kani "$package" --exact "${args[@]}" </dev/null >"$log" 2>&1
    local status=$?
    set -e
    restore "$path" "$copy"
    # Each proof named must fail, and by a failed check: Kani's summary
    # counts them, and a build error or a proof Kani ended at its time
    # limit gives no such count.
    local missed=0
    [ "$status" -ne 0 ] || missed=1
    grep -qx "Complete - 0 successfully verified harnesses, $count failures, $count total." "$log" || missed=1
    ! grep -q 'timed out' "$log" || missed=1
    for harness in $harnesses; do
      grep -qxF "Verification failed for - $harness" "$log" || missed=1
    done
    if [ "$missed" = 0 ]; then
      caught=$((caught + 1))
      echo "caught: $file: '$anchor' as '$fault' fails $harnesses"
    else
      echo "MISSED: $file: '$anchor' as '$fault' (cargo kani exit $status); the log ends:" >&2
      tail -n 40 "$log" >&2
      failed=1
    fi
    rm -f "$log"
  done <"$plants"
  if [ "$n" -eq 0 ]; then
    echo "kani.sh: no plant is in ${wanted[*]}" >&2
    return 1
  fi
  echo "$caught of $n planted faults caught"
  return "$failed"
}

# The packages a command names, or all of them.
chosen() {
  if [ $# -eq 0 ]; then
    printf '%s\n' "${packages[@]}"
  else
    options "$1" >/dev/null
    printf '%s\n' "$1"
  fi
}

case "${1:-}" in
  version)
    echo "$version" ;;
  pin)
    asset
    printf 'version=%s\nsha256=%s\nurl=%s\nfile=%s\ntoolchain=%s\n' \
      "$version" "$sha" "$download/kani-$version/$name" "$name" "$toolchain" ;;
  install)
    asset
    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT
    archive="${KANI_ARCHIVE_DIR:-$tmp}/$name"
    bash "$here/fetch-pinned.sh" --url "$download/kani-$version/$name" --sha256 "$sha" --dest "$archive" >&2 \
      || { rc=$?; echo "kani.sh: $name is not installed (fetch-pinned.sh exit $rc)" >&2; exit "$rc"; }
    # The compiler Kani is built against. Kani's setup installs it too;
    # here it is fetched first, with retries.
    "$here/retry.sh" rustup toolchain install "$toolchain" --profile minimal
    # cargo-kani itself, a small program that finds the bundle: built from
    # crates.io at the pinned version with the Cargo.lock it was published
    # with, each crate checked by cargo against that file's checksum, by
    # the nightly above, so no toolchain a machine happens to have builds
    # it. From outside the workspace, whose lints are not its own.
    (cd "$tmp" && "$here/retry.sh" cargo "+$toolchain" install --locked kani-verifier --version "$version")
    (cd "$tmp" && cargo kani setup --use-local-bundle "$archive")
    named="$(sed 's/-[a-z0-9_]*-unknown-linux-gnu$//' "${KANI_HOME:-$HOME/.kani}/kani-$version/rust-toolchain-version")"
    if [ "$named" != "$toolchain" ]; then
      echo "kani.sh: the bundle names the toolchain $named, and this script $toolchain" >&2
      exit 1
    fi
    check
    cargo kani --version ;;
  check)
    check
    echo "kani.sh: Kani $version" ;;
  list)
    proofs ;;
  prove)
    [ $# -le 2 ] || { echo "usage: scripts/kani.sh prove [PACKAGE]" >&2; exit 2; }
    shift
    check
    mapfile -t run < <(chosen "$@")
    [ "${#run[@]}" -gt 0 ] || exit 2
    prove "${run[@]}" ;;
  plant)
    [ $# -le 2 ] || { echo "usage: scripts/kani.sh plant [PACKAGE]" >&2; exit 2; }
    shift
    check
    mapfile -t run < <(chosen "$@")
    [ "${#run[@]}" -gt 0 ] || exit 2
    plant "${run[@]}" ;;
  *)
    echo "usage: scripts/kani.sh version | pin | install | check | list | prove [PACKAGE] | plant [PACKAGE]" >&2
    exit 2 ;;
esac
