#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Tests scripts/mutants.sh: it runs cargo-mutants only at the pinned
# version; a run passes however many mutants are missed and fails when the
# tests fail before any mutant, when cargo-mutants fails or when the time
# limit ends it; the matrix is every shard of every group; and the summary
# counts what was tested and lists each missed mutant. A fake cargo stands
# in for cargo and cargo-mutants, and a small tree for the repository; the
# download is a file:// URL, so nothing leaves the machine.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
pass=0 fail=0
ok() { pass=$((pass + 1)); }
bad() { fail=$((fail + 1)); echo "FAIL ($1)"; [ -f "$work/err" ] && sed 's/^/    /' "$work/err"; return 0; }

pin="$(bash "$here/mutants.sh" version)"
[[ "$pin" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] && ok || bad "version prints one x.y.z version, not '$pin'"

# A tree laid out like the repository, with two groups.
tree="$work/tree"
mkdir -p "$tree/scripts"
{
  echo "# a comment"
  echo
  printf '%s\t%s\t%s\t%s\n' scope vcon-server 2 'crates/vcon-server/src/access.rs crates/vcon-server/src/roles.rs'
  printf '%s\t%s\t%s\t%s\n' vcon vcon 1 'crates/vcon/src/**/*.rs'
} > "$tree/scripts/mutants-groups.txt"

# The fake cargo. `cargo mutants --version` prints FAKE_VERSION's line, and
# `cargo nextest --version` that of FAKE_NEXTEST. Any other `cargo mutants`
# appends its arguments, one call per line, to FAKE_ARGS, writes the runner
# of the test programs to FAKE_ARGS.runner and a mutants.out under its
# --output as FAKE_MODE says, and
# exits as cargo-mutants does: `caught` 0, every mutant caught; `missed` 2,
# one of three missed; `timeout` 3, one of three out of time; `baseline` 4,
# no mutant tested; `slow` sleeps past any time limit after testing one of
# three; `broken` 1 with nothing written.
mkdir -p "$work/bin"
cat > "$work/bin/cargo" <<'SH'
#!/usr/bin/env bash
if [ "${1:-}" = mutants ] && [ "${2:-}" = --version ]; then
  [ -n "${FAKE_VERSION:-}" ] || { echo "error: no such command: mutants" >&2; exit 101; }
  echo "cargo-mutants $FAKE_VERSION"; exit 0
fi
if [ "${1:-}" = nextest ] && [ "${2:-}" = --version ]; then echo "cargo-nextest $FAKE_NEXTEST"; exit 0; fi
[ "${1:-}" = mutants ] || { echo "fake cargo: unexpected $*" >&2; exit 99; }
echo "$*" >> "$FAKE_ARGS"
env | sed -n 's/^\(CARGO_TARGET_.*_RUNNER=\)/\1/p' > "$FAKE_ARGS.runner"
out=""
list=0
while [ $# -gt 0 ]; do
  [ "$1" = --output ] && out="$2/mutants.out"
  [ "$1" = --list ] && list=1
  shift
done
if [ "$list" = 1 ]; then echo "src/a.rs:1:1: replace a -> bool with true"; exit 0; fi
[ "${FAKE_MODE:-caught}" != broken ] || { echo "error: could not copy the tree" >&2; exit 1; }
mkdir -p "$out/log"
echo '[{"name":"a"},{"name":"b"},{"name":"c"}]' > "$out/mutants.json"
: > "$out/caught.txt"; : > "$out/missed.txt"; : > "$out/timeout.txt"; : > "$out/unviable.txt"
case "${FAKE_MODE:-caught}" in
  caught) printf 'a\nb\n' > "$out/caught.txt"; echo c > "$out/unviable.txt"; exit 0 ;;
  missed) printf 'a\nc\n' > "$out/caught.txt"; echo "src/b.rs:2:3: replace < with <= in b" > "$out/missed.txt"; exit 2 ;;
  timeout) printf 'a\nb\n' > "$out/caught.txt"; echo "src/c.rs:9:1: replace c with ()" > "$out/timeout.txt"; exit 3 ;;
  baseline) echo "test access::tests::a ... FAILED" > "$out/log/baseline.log"; exit 4 ;;
  slow) echo a > "$out/caught.txt"; exec sleep 600 ;;
esac
SH
cat > "$work/bin/rustc" <<'SH'
#!/usr/bin/env bash
printf 'rustc 1.0.0\nhost: x86_64-unknown-linux-gnu\n'
SH
chmod +x "$work/bin/cargo" "$work/bin/rustc"
export FAKE_ARGS="$work/args"
nextest="$(bash "$here/nextest.sh" version)"
fake() { PATH="$work/bin:$PATH" MUTANTS_ROOT="$tree" MUTANTS_OUT="$work/out" FAKE_VERSION="${FAKE_VERSION-$pin}" FAKE_NEXTEST="${FAKE_NEXTEST-$nextest}" "$@"; }
fresh() { rm -rf "$work/args" "$work/args.runner" "$work/out"; }

# groups and matrix: every shard of every group, and no other.
[ "$(fake bash "$here/mutants.sh" groups)" = "$(printf '%s\n' 'scope vcon-server 2' 'vcon vcon 1')" ] && ok || bad "groups prints each group, its package and its shards"
want='{"include":[{"group":"scope","shard":"0/2"},{"group":"scope","shard":"1/2"},{"group":"vcon","shard":"0/1"}]}'
[ "$(fake bash "$here/mutants.sh" matrix 2> "$work/err")" = "$want" ] && ok || bad "matrix is every shard of every group"
[ "$(fake bash "$here/mutants.sh" matrix "" "" 2> "$work/err")" = "$want" ] && ok || bad "matrix with two empty arguments, as a scheduled run gives, is every shard too"
[ "$(fake bash "$here/mutants.sh" matrix vcon 2> "$work/err")" = '{"include":[{"group":"vcon","shard":"0/1"}]}' ] && ok || bad "matrix of one group is its shards"
[ "$(fake bash "$here/mutants.sh" matrix scope 3/40 2> "$work/err")" = '{"include":[{"group":"scope","shard":"3/40"}]}' ] && ok || bad "matrix of one shard is that shard"
fake bash "$here/mutants.sh" matrix | python3 -I -c 'import json, sys; json.load(sys.stdin)' 2> "$work/err" && ok || bad "matrix is JSON"
for refused in "nope" "scope 2/2" "scope x" "scope 1/0" "scope 01/2"; do
  # shellcheck disable=SC2086  # two words, split on purpose
  if fake bash "$here/mutants.sh" matrix $refused > /dev/null 2> "$work/err"; then bad "matrix refuses '$refused'"; else ok; fi
done
if fake bash "$here/mutants.sh" matrix "" 0/2 > /dev/null 2> "$work/err"; then bad "a shard with no group is refused"; else ok; fi

# The repository's own groups: each names files that exist, a package of
# the workspace, and a count of shards.
if python3 -I - "$here/.." <<'PY' 2> "$work/err"
import pathlib, sys
root = pathlib.Path(sys.argv[1]).resolve()
problems, names = [], []
for n, line in enumerate((root / "scripts/mutants-groups.txt").read_text(encoding="utf-8").split("\n"), 1):
    if not line or line.startswith("#"):
        continue
    fields = line.split("\t")
    if len(fields) != 4:
        problems.append(f"line {n}: {len(fields)} fields, not 4")
        continue
    group, package, shards, files = fields
    names.append(group)
    if not (root / "crates" / package / "Cargo.toml").is_file():
        problems.append(f"line {n}: no package crates/{package}")
    if not shards.isdigit() or int(shards) < 1:
        problems.append(f"line {n}: shards is {shards!r}")
    for glob in files.split(" "):
        if not glob.startswith(f"crates/{package}/src/"):
            problems.append(f"line {n}: {glob} is not under crates/{package}/src/")
        elif not any(root.glob(glob)):
            problems.append(f"line {n}: {glob} matches no file")
if not names:
    problems.append("no group")
if len(set(names)) != len(names):
    problems.append("a group is named twice")
if problems:
    sys.exit("\n".join(problems))
PY
then ok; else bad "scripts/mutants-groups.txt fits the source"; fi

# check and run refuse any other version, before cargo-mutants runs.
fresh
if FAKE_VERSION=1.0.0 fake bash "$here/mutants.sh" check > /dev/null 2> "$work/err"; then bad "check refuses another version"; else
  grep -q "1.0.0 is installed; this repository runs $pin" "$work/err" && ok || bad "check names both versions"; fi
if FAKE_VERSION="" fake bash "$here/mutants.sh" run vcon > /dev/null 2> "$work/err"; then bad "run refuses a missing cargo-mutants"; else
  [ ! -e "$work/args" ] && ok || bad "nothing ran without the pinned cargo-mutants"; fi
fake bash "$here/mutants.sh" check > /dev/null 2> "$work/err" && ok || bad "check accepts the pinned version"

# run: the command line. One group's files and package, a fixed order, the
# mutants profile, the proofs left out, the shard, and for vcon-server the
# library's unit tests alone.
fresh
fake bash "$here/mutants.sh" run scope 1/2 > "$work/stdout" 2> "$work/err" && ok || bad "a run with every mutant caught passes"
line="$(cat "$work/args" 2> /dev/null || true)"
for word in "--no-shuffle" "--package vcon-server" "--file crates/vcon-server/src/access.rs" "--file crates/vcon-server/src/roles.rs" \
  "--exclude **/proofs.rs" "--exclude **/live.rs" "--exclude **/crypto/openssl.rs" "--exclude **/crypto/hashes.rs" "--test-tool nextest" "--shard 1/2" "--profile mutants" "--jobs 1" "--output $work/out/scope-1-of-2"; do
  case " $line " in *" $word "*) ok ;; *) bad "the run's command holds '$word': $line" ;; esac
done
case "$line" in *" -- --lib") ok ;; *) bad "vcon-server's mutants are judged by --lib: $line" ;; esac
runner="$(cat "$work/args.runner" 2> /dev/null || true)"
[ "$runner" = "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=prlimit --data=3221225472 --" ] && ok || bad "a test program's memory is limited: '$runner'"
fresh
if FAKE_NEXTEST=0.0.1 fake bash "$here/mutants.sh" run scope 1/2 > /dev/null 2> "$work/err"; then bad "run refuses another cargo-nextest"; else
  [ ! -e "$work/args" ] && ok || bad "nothing ran without the pinned cargo-nextest"; fi
grep -q "scope 1/2: 3 of 3 mutants tested: 2 caught, 0 missed, 0 timed out, 1 unviable" "$work/stdout" && ok || bad "a run prints its counts: $(cat "$work/stdout")"
fresh
fake bash "$here/mutants.sh" run vcon > /dev/null 2> "$work/err" && ok || bad "a run of a whole group passes"
line="$(cat "$work/args" 2> /dev/null || true)"
case "$line" in *" -- "* | *"--shard"*) bad "vcon's mutants are judged by every test, in no shard: $line" ;; *) ok ;; esac
case " $line " in *" --features aws-lc "*) ok ;; *) bad "vcon's mutants are judged with a cryptographic library: $line" ;; esac
case " $line " in *" --test-tool "*) bad "vcon's doc tests judge its mutants too, which nextest does not run: $line" ;; *) ok ;; esac
case " $line " in *" --file crates/vcon/src/**/*.rs "*) ok ;; *) bad "a glob reaches cargo-mutants as written: $line" ;; esac
[ -f "$work/out/vcon/mutants.out/mutants.json" ] && ok || bad "a whole group's results are under its name"

# No floor: missed mutants and timeouts pass. What misleads fails.
fresh
FAKE_MODE=missed fake bash "$here/mutants.sh" run vcon > "$work/stdout" 2> "$work/err" && grep -q "2 caught, 1 missed" "$work/stdout" && ok || bad "a run with a missed mutant passes and counts it"
FAKE_MODE=timeout fake bash "$here/mutants.sh" run vcon > "$work/stdout" 2> "$work/err" && grep -q "1 timed out" "$work/stdout" && ok || bad "a run with a mutant out of time passes and counts it"
if FAKE_MODE=baseline fake bash "$here/mutants.sh" run vcon > /dev/null 2> "$work/err"; then bad "a run whose tests fail before any mutant fails"; else
  grep -q "before any mutant" "$work/err" && grep -q "access::tests::a ... FAILED" "$work/err" && ok || bad "a failed baseline says so and shows its log"; fi
if FAKE_MODE=broken fake bash "$here/mutants.sh" run vcon > /dev/null 2> "$work/err"; then bad "a run fails when cargo-mutants does"; else ok; fi
rc=0; MUTANTS_TIME_LIMIT=1s FAKE_MODE=slow fake bash "$here/mutants.sh" run vcon > /dev/null 2> "$work/err" || rc=$?
[ "$rc" = 1 ] && grep -q "stopped at the time limit (1s) with 1 of 3 mutants tested" "$work/err" && ok || bad "a run the time limit ends fails and says how far it got (exit $rc)"
[ -f "$work/out/vcon/mutants.out/caught.txt" ] && ok || bad "a run the time limit ends keeps its results"
if fake bash "$here/mutants.sh" run nope > /dev/null 2> "$work/err"; then bad "run refuses an unknown group"; else ok; fi

# list builds nothing: it asks cargo-mutants for the list.
fresh
fake bash "$here/mutants.sh" list scope 0/2 > "$work/stdout" 2> "$work/err" && grep -q "replace a" "$work/stdout" && grep -q -- "--shard 0/2 --list$" "$work/args" && ok || bad "list prints a shard's mutants"

# summary and missed, over two runs: one complete with a missed mutant, one
# the time limit ended.
fresh
FAKE_MODE=missed fake bash "$here/mutants.sh" run scope 0/2 > /dev/null 2>&1 || true
MUTANTS_TIME_LIMIT=1s FAKE_MODE=slow fake bash "$here/mutants.sh" run scope 1/2 > /dev/null 2>&1 || true
if bash "$here/mutants.sh" summary "$work/out/scope-0-of-2" "$work/out/scope-1-of-2/mutants.out" > "$work/summary" 2> "$work/err"; then
  grep -qx '| scope-0-of-2 | 3 | 3 | 2 | 1 | 0 | 0 |' "$work/summary" && grep -qx '| scope-1-of-2 | 3 | 1 | 1 | 0 | 0 | 0 |' "$work/summary" \
    && grep -qx '| all | 6 | 4 | 3 | 1 | 0 | 0 |' "$work/summary" && ok || bad "summary counts each run and the whole: $(cat "$work/summary")"
  grep -qx 'src/b.rs:2:3: replace < with <= in b' "$work/summary" && grep -q '^### Missed mutants (1)$' "$work/summary" && ok || bad "summary lists each missed mutant"
  grep -qx -- '- scope-1-of-2: 2 of 3 mutants were not tested' "$work/summary" && ok || bad "summary says which run did not test every mutant"
else bad "summary succeeds"; bad "summary lists"; bad "summary says"; fi
[ "$(bash "$here/mutants.sh" missed "$work/out/scope-0-of-2" "$work/out/scope-1-of-2" 2> "$work/err")" = 'src/b.rs:2:3: replace < with <= in b' ] && ok || bad "missed prints the missed mutants alone"
if bash "$here/mutants.sh" summary "$work/absent" > /dev/null 2> "$work/err"; then bad "summary refuses a directory with no results"; else ok; fi
if bash "$here/mutants.sh" summary > /dev/null 2> "$work/err"; then bad "summary needs a directory"; else ok; fi

# The pinned hash is in the script, and `pin` prints what the workflow
# hands to the pinned-download action.
if bash "$here/mutants.sh" pin > "$work/pin" 2> "$work/err"; then
  file="cargo-mutants-x86_64-unknown-linux-gnu.tar.gz"
  grep -qx "version=$pin" "$work/pin" && grep -qE '^sha256=[0-9a-f]{64}$' "$work/pin" && grep -qx "file=$file" "$work/pin" \
    && grep -qx "url=https://github.com/sourcefrog/cargo-mutants/releases/download/v$pin/$file" "$work/pin" \
    && [ "$(wc -l < "$work/pin")" = 4 ] && ok || bad "pin prints version=, sha256=, url= and file= lines, got: $(tr '\n' ' ' < "$work/pin")"
else bad "pin succeeds"; fi

# install goes through scripts/fetch-pinned.sh before anything else: an
# asset that does not match the pin exits 3 (do not re-run) and a missing
# one exits 4, and neither installs anything. Only where the release has an
# asset; elsewhere install says how to build it.
if [ "$(uname -sm)" = "Linux x86_64" ]; then
  mkdir -p "$work/dl/v$pin" "$work/cargo-home"
  echo "not the asset" > "$work/dl/v$pin/cargo-mutants-x86_64-unknown-linux-gnu.tar.gz"
  rc=0; CARGO_HOME="$work/cargo-home" MUTANTS_DOWNLOAD="file://$work/dl" fake bash "$here/mutants.sh" install > /dev/null 2> "$work/err" || rc=$?
  [ "$rc" = 3 ] && grep -q "do NOT re-run" "$work/err" && [ ! -e "$work/cargo-home/bin/cargo-mutants" ] && ok || bad "an asset with another SHA-256 exits 3, says not to re-run, and installs nothing (exit $rc)"
  rc=0; CARGO_HOME="$work/cargo-home" MUTANTS_DOWNLOAD="file://$work/absent" fake bash "$here/mutants.sh" install > /dev/null 2> "$work/err" || rc=$?
  [ "$rc" = 4 ] && ok || bad "a missing release asset exits 4 (exit $rc)"
else
  rc=0; fake bash "$here/mutants.sh" install > /dev/null 2> "$work/err" || rc=$?
  [ "$rc" = 1 ] && grep -q "cargo install --locked cargo-mutants --version $pin" "$work/err" && ok || bad "install on a machine with no asset says how to build it (exit $rc)"
  ok
fi

# Nothing in this script fetches a release asset except fetch-pinned.sh.
if grep -qE '\b(curl|wget)\b' <<<"$(grep -vE '^\s*#' "$here/mutants.sh")"; then bad "mutants.sh runs curl or wget itself"; else ok; fi

# The workflow never runs on a pull request or a push, and has no floor to
# trip: its triggers are the schedule and a run by hand.
if python3 -I - "$here/../.github/workflows/mutants.yml" <<'PY' 2> "$work/err"
import sys, yaml
doc = yaml.safe_load(open(sys.argv[1], encoding="utf-8"))
triggers = doc.get("on", doc.get(True))
if sorted(triggers) != ["schedule", "workflow_dispatch"]:
    sys.exit(f"mutants.yml runs on {sorted(triggers)}, not on a schedule and by hand alone")
PY
then ok; else bad "mutants.yml runs on a schedule and by hand, never on a pull request or a push"; fi

if bash "$here/mutants.sh" frobnicate > /dev/null 2>&1; then bad "an unknown command is refused"; else ok; fi

rm -f "$work/err"
echo "test-mutants: $pass of $((pass + fail)) passed"
[ "$fail" -eq 0 ]
