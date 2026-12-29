#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Mutation testing of the security-critical modules, with cargo-mutants at
# one pinned version. cargo-mutants changes the code one place at a time (a
# function's body for a fixed value, one operator for another) and runs the
# tests on each change, a mutant. A mutant the tests still pass on is
# "missed": a place where the code can be wrong and no test says so.
#
#   scripts/mutants.sh version           print the pinned version
#   scripts/mutants.sh pin               the version, sha256, URL and file name
#                                        of the release asset, as key=value
#                                        lines (.github/workflows/mutants.yml
#                                        reads them)
#   scripts/mutants.sh install           install that version from the asset,
#                                        checked by its SHA-256 (x86_64 Linux,
#                                        the only one the release publishes;
#                                        elsewhere: cargo install --locked
#                                        cargo-mutants --version <version>)
#   scripts/mutants.sh check             fail unless cargo mutants is that
#                                        version
#   scripts/mutants.sh groups            the groups of scripts/mutants-groups.txt,
#                                        as "<group> <package> <shards>" lines
#   scripts/mutants.sh matrix [GROUP [K/N]]
#                                        the workflow's jobs as JSON: every
#                                        shard of every group, or of one
#                                        group, or the one shard K/N of it
#   scripts/mutants.sh list GROUP [K/N]  the mutants of a group, or of one
#                                        shard of it; builds nothing
#   scripts/mutants.sh run GROUP [K/N]   test them; the results are left in
#                                        target/mutants/<group>[-K-of-N]/mutants.out
#   scripts/mutants.sh summary DIR...    a Markdown summary of those results:
#                                        the counts, then each missed mutant
#                                        and each one that ran out of time
#   scripts/mutants.sh missed DIR...     the missed mutants alone, one a line
#
# There is no floor: `run` succeeds however many mutants are missed. A
# missed mutant is something to read, not a verdict: some are equivalent to
# the code (a `<` for a `<=` where the two never differ), and the list says
# where to look. `run` fails when the result would mislead: the tests fail
# before any mutant is made, cargo-mutants itself fails, or the time limit
# ($MUTANTS_TIME_LIMIT, as `timeout` reads it; none by default) ends the run
# before every mutant was tested.
#
# Which tests judge a mutant: for vcon-server, the library's unit tests
# (`--lib`), since a build and a run of its integration tests for each of
# some 700 mutants would take days; for vcon, all of its tests, with the
# aws-lc feature. Without a cryptographic library no signature is verified,
# and until 2026-12-27 each mutant of verify.rs was missed for that.
#
# vcon-server's tests run under cargo-nextest, each in a process of its own,
# as everywhere else. Under cargo test they share one, where a child that
# another test starts holds a copy of each open file until its exec: a lock
# just given up was still held, and on 2026-12-20 and 2026-12-27 a job ended
# at a test of datadir.rs, before any mutant.
#
# Each test program may take $MUTANTS_MEMORY bytes, 3 GiB by default. A
# mutant whose loop adds to a list for ever ends there, and is caught.
# Without the limit it takes all of the runner's memory, and a job whose
# runner is gone keeps no result.
#
# Tests in the profile `mutants` of Cargo.toml, the test
# profile without debug information, which no test reads and which is most
# of the time a build of one mutant takes.
#
# The version and the hash are pinned here and nowhere else. The hash is
# the one GitHub lists for the release's asset. The asset goes through
# scripts/fetch-pinned.sh, the one rule for a release asset.
set -euo pipefail
version="27.1.0"
sha="dfe6dc37d0342c891d2829b5a695aa57c2d0edecef7e7d0399a30cc6e206411e"
name="cargo-mutants-x86_64-unknown-linux-gnu.tar.gz"
here="$(cd "$(dirname "$0")" && pwd)"
# The tree under test: this checkout, or for the script's own tests
# (scripts/test-mutants.sh) a small tree laid out like it.
root="${MUTANTS_ROOT:-$(dirname "$here")}"
download="${MUTANTS_DOWNLOAD:-https://github.com/sourcefrog/cargo-mutants/releases/download}"
groups="$root/scripts/mutants-groups.txt"
out="${MUTANTS_OUT:-$root/target/mutants}"

check() {
  local have
  have="$(cargo mutants --version 2>/dev/null | sed -n '1s/^cargo-mutants \([^ ]*\).*/\1/p' || true)"
  if [ "$have" != "$version" ]; then
    echo "mutants.sh: cargo-mutants ${have:-is not installed}${have:+ is installed}; this repository runs $version. Run scripts/mutants.sh install" >&2
    exit 1
  fi
}

# The lines of the groups file that name a group.
lines() {
  grep -vE '^(#|$)' "$groups" || true
}

# group NAME: sets package, shards and files (an array) from its line.
group() {
  local line
  line="$(lines | awk -F'\t' -v g="$1" '$1 == g')"
  if [ -z "$line" ]; then
    echo "mutants.sh: no group named '$1' in scripts/mutants-groups.txt; the groups: $(lines | cut -f1 | paste -sd' ')" >&2
    exit 2
  fi
  IFS=$'\t' read -r _ package shards list <<<"$line"
  read -r -a files <<<"$list"
  if ! [[ "$shards" =~ ^[1-9][0-9]*$ ]] || [ "${#files[@]}" -eq 0 ]; then
    echo "mutants.sh: the line of group '$1' is not: group, package, shards, files" >&2
    exit 2
  fi
}

# shard K/N: refuses anything but one of N shards, counted from 0.
shard() {
  if ! [[ "$1" =~ ^(0|[1-9][0-9]*)/([1-9][0-9]*)$ ]] || [ "${BASH_REMATCH[1]}" -ge "${BASH_REMATCH[2]}" ]; then
    echo "mutants.sh: '$1' is not a shard: K/N, with K from 0 to N-1" >&2
    exit 2
  fi
}

# The tests that judge a package's mutants, as arguments of the test tool.
tests_of() {
  case "$1" in
    vcon-server) printf '%s\n' --lib ;;
    *) ;;
  esac
}

# How a package is built and tested, as cargo mutants arguments. nextest
# runs no doc test, so vcon keeps cargo test.
built_of() {
  case "$1" in
    vcon-server) printf '%s\n' --test-tool nextest ;;
    vcon) printf '%s\n' --features aws-lc ;;
    *) ;;
  esac
}

# limit_memory: every test program that cargo starts for this machine goes
# through prlimit. RLIMIT_DATA, not RLIMIT_AS: the C library reserves far
# more addresses for its threads than it uses.
limit_memory() {
  local host
  host="$(rustc -vV | sed -n 's/^host: //p' | tr 'a-z-' 'A-Z_')"
  [ -n "$host" ] || { echo "mutants.sh: rustc names no host" >&2; exit 1; }
  export "CARGO_TARGET_${host}_RUNNER=prlimit --data=${MUTANTS_MEMORY:-3221225472} --"
}

# command_of GROUP SHARD ARGS...: sets cmd, the cargo mutants command of one
# group, or of one shard of it when SHARD is not empty. The order is fixed,
# so a shard holds the same mutants on every run of one tree. What no test
# build here compiles is left out, since its mutants could never be caught:
# the Kani proofs (proofs.rs), the tests against live services (live.rs), and
# what a build has in place of AWS-LC, the code for OpenSSL and the hashes of
# a build with neither.
command_of() {
  local which="$2" file
  group "$1"
  shift 2
  cmd=(cargo mutants --no-shuffle --package "$package")
  for file in "${files[@]}"; do
    cmd+=(--file "$file")
  done
  cmd+=(--exclude '**/proofs.rs' --exclude '**/live.rs' --exclude '**/crypto/openssl.rs' --exclude '**/crypto/hashes.rs')
  if [ -n "$which" ]; then
    shard "$which"
    cmd+=(--shard "$which")
  fi
  cmd+=("$@")
}

run() {
  local name="$1" which="${2:-}" dir status=0 limit="${MUTANTS_TIME_LIMIT:-}" tests built
  dir="$out/$name${which:+-${which%/*}-of-${which#*/}}"
  group "$name"
  mapfile -t built < <(built_of "$package")
  [[ " ${built[*]} " != *" nextest "* ]] || bash "$here/nextest.sh" check >&2
  limit_memory
  command_of "$name" "$which" --profile mutants --jobs "${MUTANTS_JOBS:-1}" --output "$dir" "${built[@]}"
  mapfile -t tests < <(tests_of "$package")
  [ "${#tests[@]}" -eq 0 ] || cmd+=(-- "${tests[@]}")
  # `timeout` ends cargo-mutants as Ctrl-C would, so it stops its build or
  # test and leaves the results it has; 124 is `timeout`'s own exit code.
  [ -z "$limit" ] || cmd=(timeout --signal=INT --kill-after=120 "$limit" "${cmd[@]}")
  rm -rf "$dir"
  mkdir -p "$dir"
  local label="$name${which:+ $which}"
  (cd "$root" && "${cmd[@]}") || status=$?
  local results="$dir/mutants.out"
  case "$status" in
    # 0: every mutant caught. 2: some missed. 3: some ran out of time.
    0 | 2 | 3)
      echo "mutants.sh: $label: $(counts "$results")" ;;
    4)
      echo "mutants.sh: $label: the tests fail on the code as it is, before any mutant; $results/log/baseline.log ends:" >&2
      tail -n 100 "$results/log/baseline.log" >&2 || true
      return 1 ;;
    124 | 137)
      echo "mutants.sh: $label: stopped at the time limit ($limit) with $(counts "$results"); give the group more shards in scripts/mutants-groups.txt" >&2
      return 1 ;;
    *)
      echo "mutants.sh: $label: cargo mutants failed (exit $status)" >&2
      return "$status" ;;
  esac
}

# counts DIR: one line of a mutants.out's counts.
counts() {
  python3 -I - "$1" <<'PY'
import json, pathlib, sys
results = pathlib.Path(sys.argv[1])
def lines(name):
    path = results / name
    return [l for l in path.read_text(encoding="utf-8").splitlines() if l] if path.is_file() else []
try:
    total = len(json.loads((results / "mutants.json").read_text(encoding="utf-8")))
except (OSError, ValueError):
    total = 0
caught, missed, timeout, unviable = (len(lines(n + ".txt")) for n in ("caught", "missed", "timeout", "unviable"))
tested = caught + missed + timeout + unviable
print(f"{tested} of {total} mutants tested: {caught} caught, {missed} missed, {timeout} timed out, {unviable} unviable")
PY
}

# The results directories a command was given: each a mutants.out, or a
# directory that holds one.
results_of() {
  local dir
  [ $# -gt 0 ] || { echo "mutants.sh: name at least one results directory" >&2; exit 2; }
  for dir in "$@"; do
    [ -f "$dir/mutants.json" ] || dir="$dir/mutants.out"
    [ -f "$dir/mutants.json" ] || { echo "mutants.sh: no mutants.json in $dir" >&2; exit 2; }
    printf '%s\n' "$dir"
  done
}

summary() {
  mapfile -t dirs < <(results_of "$@")
  [ "${#dirs[@]}" -gt 0 ] || exit 2
  python3 -I - "${dirs[@]}" <<'PY'
import json, pathlib, sys
rows, missed, timed, short = [], [], [], []
sums = [0] * 6
for arg in sys.argv[1:]:
    results = pathlib.Path(arg)
    def lines(name):
        path = results / name
        return [l for l in path.read_text(encoding="utf-8").splitlines() if l] if path.is_file() else []
    total = len(json.loads((results / "mutants.json").read_text(encoding="utf-8")))
    lists = [lines(n + ".txt") for n in ("caught", "missed", "timeout", "unviable")]
    counts = [total, sum(len(l) for l in lists)] + [len(l) for l in lists]
    label = results.parent.name if results.name == "mutants.out" else results.name
    rows.append((label, counts))
    sums = [a + b for a, b in zip(sums, counts)]
    missed += lists[1]
    timed += lists[2]
    if counts[1] < total:
        short.append(f"{label}: {total - counts[1]} of {total} mutants were not tested")
print("## Mutation testing\n")
print("A missed mutant is a change to the code that no test noticed. "
      "There is no floor: the lists below are for reading.\n")
print("| Run | Mutants | Tested | Caught | Missed | Timed out | Unviable |")
print("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
for label, counts in sorted(rows) + ([("all", sums)] if len(rows) > 1 else []):
    print(f"| {label} | " + " | ".join(str(c) for c in counts) + " |")
if short:
    print("\n**Not every mutant was tested.**\n")
    print("\n".join(f"- {line}" for line in short))
def block(title, items):
    print(f"\n### {title} ({len(items)})\n")
    if items:
        print("```text")
        print("\n".join(sorted(items)))
        print("```")
    else:
        print("None.")
block("Missed mutants", missed)
block("Mutants that ran out of time", timed)
PY
}

missed() {
  mapfile -t dirs < <(results_of "$@")
  [ "${#dirs[@]}" -gt 0 ] || exit 2
  local dir
  for dir in "${dirs[@]}"; do
    [ ! -f "$dir/missed.txt" ] || cat "$dir/missed.txt"
  done | sort
}

matrix() {
  local only="${1:-}" which="${2:-}" name package shards rest k first=1
  if [ -n "$only" ]; then
    group "$only"
  elif [ -n "$which" ]; then
    echo "mutants.sh: a shard needs its group" >&2
    exit 2
  fi
  [ -z "$which" ] || shard "$which"
  printf '{"include":['
  while IFS=$'\t' read -r name package shards rest; do
    [ -z "$only" ] || [ "$name" = "$only" ] || continue
    if [ -n "$which" ]; then
      printf '{"group":"%s","shard":"%s"}' "$name" "$which"
      first=0
      continue
    fi
    for ((k = 0; k < shards; k++)); do
      [ "$first" = 1 ] || printf ','
      printf '{"group":"%s","shard":"%s/%s"}' "$name" "$k" "$shards"
      first=0
    done
  done < <(lines)
  printf ']}\n'
  [ "$first" = 0 ] || { echo "mutants.sh: scripts/mutants-groups.txt names no group" >&2; exit 2; }
}

case "${1:-}" in
  version)
    echo "$version" ;;
  pin)
    printf 'version=%s\nsha256=%s\nurl=%s\nfile=%s\n' "$version" "$sha" "$download/v$version/$name" "$name" ;;
  install)
    if [ "$(uname -sm)" != "Linux x86_64" ]; then
      echo "mutants.sh: the release has no asset for $(uname -sm); run: cargo install --locked cargo-mutants --version $version" >&2
      exit 1
    fi
    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT
    archive="${MUTANTS_ARCHIVE_DIR:-$tmp}/$name"
    bash "$here/fetch-pinned.sh" --url "$download/v$version/$name" --sha256 "$sha" --dest "$archive" >&2 \
      || { rc=$?; echo "mutants.sh: $name is not installed (fetch-pinned.sh exit $rc)" >&2; exit "$rc"; }
    tar -xzf "$archive" -C "$tmp"
    bin="$(find "$tmp" -type f -name cargo-mutants | sed -n 1p)"
    [ -n "$bin" ] || { echo "mutants.sh: no cargo-mutants in $name" >&2; exit 1; }
    install -D -m 0755 "$bin" "${CARGO_HOME:-$HOME/.cargo}/bin/cargo-mutants"
    check
    cargo mutants --version ;;
  check)
    check
    echo "mutants.sh: cargo-mutants $version" ;;
  groups)
    lines | awk -F'\t' '{ print $1, $2, $3 }' ;;
  matrix)
    [ $# -le 3 ] || { echo "usage: scripts/mutants.sh matrix [GROUP [K/N]]" >&2; exit 2; }
    matrix "${2:-}" "${3:-}" ;;
  list)
    [ $# -ge 2 ] && [ $# -le 3 ] || { echo "usage: scripts/mutants.sh list GROUP [K/N]" >&2; exit 2; }
    check
    command_of "$2" "${3:-}" --list
    (cd "$root" && "${cmd[@]}") ;;
  run)
    [ $# -ge 2 ] && [ $# -le 3 ] || { echo "usage: scripts/mutants.sh run GROUP [K/N]" >&2; exit 2; }
    check
    run "$2" "${3:-}" ;;
  summary)
    shift
    summary "$@" ;;
  missed)
    shift
    missed "$@" ;;
  *)
    echo "usage: scripts/mutants.sh {version|pin|install|check|groups|matrix [GROUP [K/N]]|list GROUP [K/N]|run GROUP [K/N]|summary DIR...|missed DIR...}" >&2
    exit 2 ;;
esac
