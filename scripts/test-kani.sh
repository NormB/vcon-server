#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Tests scripts/kani.sh: it runs Kani only at the pinned version; `prove`
# passes only when Kani verified as many proofs as the source holds;
# `plant` passes only when every proof a planted fault names fails by a
# failed check, needs a plant for every proof, and puts each file back as it
# was, whatever happens. A fake cargo stands in for cargo and Kani, and a
# small tree for the repository; the downloads are file:// URLs, so nothing
# leaves the machine.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
pass=0 fail=0
ok() { pass=$((pass + 1)); }
bad() { fail=$((fail + 1)); echo "FAIL ($1)"; [ -f "$work/err" ] && sed 's/^/    /' "$work/err"; return 0; }

pin="$(bash "$here/kani.sh" version)"
[[ "$pin" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] && ok || bad "version prints one x.y.z version, not '$pin'"

# A tree laid out like the repository: two packages, three proofs.
tree="$work/tree"
mkdir -p "$tree/scripts" "$tree/crates/vcon/src" "$tree/crates/vcon-server/src/access"
cat > "$tree/crates/vcon/src/proofs.rs" <<'RS'
#[kani::proof]
#[kani::unwind(3)]
fn one() {}
RS
cat > "$tree/crates/vcon/src/form.rs" <<'RS'
fn form() {
    let kept = 1;
}
RS
cat > "$tree/crates/vcon-server/src/access/proofs.rs" <<'RS'
#[kani::proof]
fn two() {}

    #[kani::proof]
    #[kani::stub(a, b)]
    fn three() {}
RS
printf 'fn access() {\n    check();\n}\n' > "$tree/crates/vcon-server/src/access.rs"
plants() { printf '%s\t%s\t%s\t%s\t%s\n' "$@" >> "$tree/scripts/kani-plants.txt"; }
all_plants() {
  : > "$tree/scripts/kani-plants.txt"
  echo "# a comment" >> "$tree/scripts/kani-plants.txt"
  plants vcon crates/vcon/src/form.rs 'let kept = 1;' 'let kept = 2;' 'proofs::one'
  plants vcon-server crates/vcon-server/src/access.rs 'check();' 'skip();' 'access::proofs::two access::proofs::three'
}
all_plants
cp -r "$tree" "$work/pristine"

# The fake cargo. `cargo kani --version` prints FAKE_VERSION's line. Any
# other `cargo kani` appends its arguments, one call per line, to FAKE_ARGS
# and copies the two files a plant changes to FAKE_SEEN, then answers as
# FAKE_MODE says: `verified` reports every proof FAKE_COUNT names verified;
# `failed` reports each --harness named as failed; `some` reports the first
# --harness named as verified and the rest failed; `timeout` reports each
# as failed by a timeout; `broken` fails with no summary, as a build error.
mkdir -p "$work/bin"
cat > "$work/bin/cargo" <<'SH'
#!/usr/bin/env bash
if [ "${1:-}" = kani ] && [ "${2:-}" = --version ]; then
  [ -n "${FAKE_VERSION:-}" ] || { echo "error: no such command: kani" >&2; exit 101; }
  printf 'Kani Rust Verifier %s (cargo plugin)\nCBMC 6.11.0\n' "$FAKE_VERSION"; exit 0
fi
[ "${1:-}" = kani ] || { echo "fake cargo: unexpected $*" >&2; exit 99; }
echo "$*" >> "$FAKE_ARGS"
mkdir -p "$FAKE_SEEN"
n=$(wc -l < "$FAKE_ARGS")
cp crates/vcon/src/form.rs "$FAKE_SEEN/form-$n"
cp crates/vcon-server/src/access.rs "$FAKE_SEEN/access-$n"
harnesses=()
while [ $# -gt 0 ]; do
  [ "$1" = --harness ] && harnesses+=("$2")
  shift
done
count=${#harnesses[@]}
case "${FAKE_MODE:-verified}" in
  verified)
    count="${FAKE_COUNT:-$count}"
    echo "Complete - $count successfully verified harnesses, 0 failures, $count total."
    exit 0 ;;
  failed)
    for h in "${harnesses[@]}"; do echo "Verification failed for - $h"; done
    echo "Complete - 0 successfully verified harnesses, $count failures, $count total."
    exit 1 ;;
  some)
    for h in "${harnesses[@]:1}"; do echo "Verification failed for - $h"; done
    echo "Complete - 1 successfully verified harnesses, $((count - 1)) failures, $count total."
    exit 1 ;;
  timeout)
    echo "CBMC timed out. You may want to rerun your proof with a larger timeout"
    for h in "${harnesses[@]}"; do echo "Verification failed for - $h"; done
    echo "Complete - 0 successfully verified harnesses, $count failures, $count total."
    exit 1 ;;
  broken)
    echo "error: could not compile" >&2
    exit 101 ;;
esac
SH
chmod +x "$work/bin/cargo"
export FAKE_ARGS="$work/args" FAKE_SEEN="$work/seen"
fake() { PATH="$work/bin:$PATH" KANI_ROOT="$tree" FAKE_VERSION="${FAKE_VERSION-$pin}" "$@"; }
fresh() { rm -rf "$tree" "$work/args" "$work/seen"; cp -r "$work/pristine" "$tree"; }
unchanged() { diff -r "$work/pristine/crates" "$tree/crates" > /dev/null; }

# list: every proof, named by its package and module path.
want=$(printf '%s\n' 'vcon proofs::one' 'vcon-server access::proofs::two' 'vcon-server access::proofs::three')
[ "$(fake bash "$here/kani.sh" list 2> "$work/err")" = "$want" ] && ok || bad "list names each proof by package and module path"
fresh
printf '#[kani::proof]\nstruct NotAFunction;\n' >> "$tree/crates/vcon/src/proofs.rs"
if fake bash "$here/kani.sh" list > /dev/null 2> "$work/err"; then bad "list refuses a #[kani::proof] with no fn after it"; else ok; fi

# prove: only at the pinned version, each package with its options, and
# only when the count Kani reports is the count in the source.
fresh
if FAKE_COUNT=1 fake bash "$here/kani.sh" prove vcon > /dev/null 2> "$work/err"; then
  grep -qx -- "kani -p vcon -Z unstable-options --harness-timeout 10m --output-format terse" "$work/args" \
    && ok || { cp "$work/args" "$work/err"; bad "prove vcon runs cargo kani on vcon with the time limit"; }
else bad "prove passes when Kani verified every proof of the package"; fi
fresh
if FAKE_COUNT=2 fake bash "$here/kani.sh" prove vcon-server > /dev/null 2> "$work/err"; then
  grep -qx -- "kani -p vcon-server --no-default-features --features aws-lc -Z stubbing -Z unstable-options --harness-timeout 10m --output-format terse" "$work/args" \
    && ok || { cp "$work/args" "$work/err"; bad "prove vcon-server leaves out the default features and allows stubbing"; }
else bad "prove passes for vcon-server's two proofs"; fi
fresh
if FAKE_COUNT=1 fake bash "$here/kani.sh" prove vcon-server > /dev/null 2> "$work/err"; then bad "prove fails when Kani verified fewer proofs than the source holds"
elif grep -q "the source holds 2 proofs" "$work/err"; then ok; else bad "the refusal says how many proofs the source holds"; fi
fresh
if FAKE_COUNT=1 fake bash "$here/kani.sh" prove > /dev/null 2> "$work/err"; then bad "prove with no package runs every package, and fails on the second's count"
elif [ "$(wc -l < "$work/args")" = 2 ]; then ok; else bad "prove with no package runs both packages"; fi
fresh
if FAKE_MODE=some fake bash "$here/kani.sh" prove vcon > /dev/null 2> "$work/err"; then bad "prove fails when cargo kani fails"; else ok; fi
fresh
if fake bash "$here/kani.sh" prove nothing > /dev/null 2> "$work/err"; then bad "prove refuses a package that holds no proofs"; else ok; fi
for v in 0.67.0 9.9.9 ""; do
  fresh
  if FAKE_VERSION="$v" fake bash "$here/kani.sh" prove > /dev/null 2> "$work/err"; then bad "prove refuses Kani '$v'"
  elif [ -e "$work/args" ]; then bad "nothing runs under Kani '$v'"
  elif grep -q "scripts/kani.sh install" "$work/err"; then ok
  else bad "the refusal of '$v' names the install command"; fi
done
if FAKE_VERSION="$pin" fake bash "$here/kani.sh" check > /dev/null 2> "$work/err"; then ok; else bad "check passes at the pinned version"; fi

# plant: each fault is in the file while its proofs run, and only then.
fresh
if FAKE_MODE=failed fake bash "$here/kani.sh" plant > "$work/out" 2> "$work/err"; then
  grep -qx "2 of 2 planted faults caught" "$work/out" && ok || bad "plant reports both faults caught"
  grep -q 'let kept = 2;' "$work/seen/form-1" && grep -q 'check();' "$work/seen/access-1" \
    && ok || bad "the first plant is in form.rs alone while its proof runs"
  grep -q 'let kept = 1;' "$work/seen/form-2" && grep -q '    skip();' "$work/seen/access-2" \
    && ok || bad "the second plant is in access.rs alone, with the line's indentation, and the first is put back"
  grep -qx -- "kani -p vcon -Z unstable-options --harness-timeout 10m --output-format terse --exact --harness proofs::one" "$work/args" \
    && grep -q -- "--exact --harness access::proofs::two --harness access::proofs::three$" "$work/args" \
    && ok || { cp "$work/args" "$work/err"; bad "plant runs exactly the proofs each fault names"; }
  unchanged && ok || bad "plant puts every file back as it was"
  [ ! -e "$tree/target/kani-plant" ] && ok || bad "plant leaves no copies behind"
else bad "plant passes when every named proof fails"; fi
fresh
if FAKE_MODE=failed fake bash "$here/kani.sh" plant vcon > "$work/out" 2> "$work/err"; then
  grep -qx "1 of 1 planted faults caught" "$work/out" && [ "$(wc -l < "$work/args")" = 1 ] && ok || bad "plant PACKAGE plants only that package's faults"
else bad "plant vcon passes"; fi

# A proof that still passes on the fault, a timeout and a build error are
# each a miss, and the files are put back all the same.
for mode in verified some timeout broken; do
  fresh
  if FAKE_MODE="$mode" fake bash "$here/kani.sh" plant > "$work/out" 2> "$work/err"; then bad "plant fails when Kani answers '$mode'"
  elif ! grep -q '^MISSED: ' "$work/err"; then bad "plant names the miss when Kani answers '$mode'"
  elif ! unchanged; then bad "plant puts the files back after '$mode'"
  else ok; fi
done

# Every proof needs a plant; a plant names only proofs that exist; a plant
# changes exactly one line.
fresh
: > "$tree/scripts/kani-plants.txt"
plants vcon crates/vcon/src/form.rs 'let kept = 1;' 'let kept = 2;' 'proofs::one'
plants vcon-server crates/vcon-server/src/access.rs 'check();' 'skip();' 'access::proofs::two'
if FAKE_MODE=failed fake bash "$here/kani.sh" plant > /dev/null 2> "$work/err"; then bad "plant refuses a proof with no plant"
elif grep -q "'access::proofs::three' of vcon-server has no plant" "$work/err" && [ ! -e "$work/args" ]; then ok
else bad "the refusal names the proof, and nothing runs"; fi
fresh
plants vcon crates/vcon/src/form.rs 'let kept = 1;' 'let kept = 3;' 'proofs::gone'
if FAKE_MODE=failed fake bash "$here/kani.sh" plant > /dev/null 2> "$work/err"; then bad "plant refuses a plant that names no proof"
elif grep -q "'proofs::gone', which is no proof of vcon" "$work/err"; then ok
else bad "the refusal names the missing proof"; fi
fresh
: > "$tree/scripts/kani-plants.txt"
plants vcon crates/vcon/src/form.rs 'let lost = 1;' 'let kept = 2;' 'proofs::one'
plants vcon-server crates/vcon-server/src/access.rs 'check();' 'skip();' 'access::proofs::two access::proofs::three'
if FAKE_MODE=failed fake bash "$here/kani.sh" plant > /dev/null 2> "$work/err"; then bad "plant refuses a line the file does not hold"
elif unchanged; then ok
else bad "a plant that does not apply changes nothing"; fi
fresh
: > "$tree/scripts/kani-plants.txt"
plants vcon crates/vcon/src/form.rs 'let kept = 1;' 'let kept = 1;' 'proofs::one'
plants vcon-server crates/vcon-server/src/access.rs 'check();' 'skip();' 'access::proofs::two access::proofs::three'
if FAKE_MODE=failed fake bash "$here/kani.sh" plant > /dev/null 2> "$work/err"; then bad "plant refuses a fault that changes nothing"; else ok; fi
# The same with a printf that waits after each line. A reader that ends at its
# match, such as grep -q, is gone by the next line, and under pipefail the
# plant was left out. Without the wait it is rare: 300 runs did not meet it.
if (
  printf() {
    local format="$1" one
    shift
    [ "$format" = '%s\n' ] || { builtin printf "$format" "$@"; return; }
    for one; do builtin printf '%s\n' "$one" || return; sleep 0.05; done
  }
  export -f printf
  FAKE_MODE=failed fake bash "$here/kani.sh" plant > /dev/null 2>&1
); then bad "plant leaves no fault out when a pipe's reader ends first"; else ok; fi

# A run that was killed with a fault planted is put right by the next one.
fresh
mkdir -p "$tree/target/kani-plant"
cp "$tree/crates/vcon/src/form.rs" "$tree/target/kani-plant/copy-1"
printf '%s\t%s\n' "$tree/crates/vcon/src/form.rs" "$tree/target/kani-plant/copy-1" > "$tree/target/kani-plant/planted"
echo "fn left_planted() {}" > "$tree/crates/vcon/src/form.rs"
if FAKE_MODE=failed fake bash "$here/kani.sh" plant > /dev/null 2> "$work/err" && unchanged; then ok
else bad "the next run puts back a file an earlier run left planted"; fi

# The repository's own plants: each names one line of its file, and every
# proof in the source has one. Read without Kani, so the commit hook holds
# a plant to the code it changes.
real="$(dirname "$here")"
if python3 -I - "$real" <<'PY' 2> "$work/err"
import pathlib, subprocess, sys
root = pathlib.Path(sys.argv[1])
proofs = set(subprocess.run(["bash", str(root / "scripts/kani.sh"), "list"], check=True, capture_output=True, text=True).stdout.splitlines())
named, problems = set(), []
for number, line in enumerate((root / "scripts/kani-plants.txt").read_text(encoding="utf-8").splitlines(), 1):
    if not line or line.startswith("#"):
        continue
    fields = line.split("\t")
    if len(fields) != 5:
        problems.append(f"line {number}: {len(fields)} fields, not 5")
        continue
    package, file, anchor, fault, harnesses = fields
    hits = sum(1 for text in (root / file).read_text(encoding="utf-8").split("\n") if text.strip() == anchor)
    if hits != 1:
        problems.append(f"line {number}: {hits} lines of {file} read {anchor!r}, not 1")
    if anchor == fault:
        problems.append(f"line {number}: the fault is the line itself")
    if not file.startswith(f"crates/{package}/src/"):
        problems.append(f"line {number}: {file} is not in {package}")
    for harness in harnesses.split(" "):
        if f"{package} {harness}" not in proofs:
            problems.append(f"line {number}: {harness} is no proof of {package}")
        named.add(f"{package} {harness}")
problems += [f"{proof} has no plant" for proof in sorted(proofs - named)]
if problems:
    sys.exit("\n".join(problems))
PY
then ok; else bad "scripts/kani-plants.txt fits the source"; fi

# The two pinned hashes are the release's own, as GitHub reports them; this
# reads them only from the script, so a pin moved without its hashes fails
# at the first install in CI.
n=$(grep -cE '^ *(x86_64|aarch64)\) sha=[0-9a-f]{64} ;;$' "$here/kani.sh" || true)
[ "$n" = 2 ] && ok || bad "one SHA-256 for each of x86_64 and aarch64, found $n"

# `pin` prints what .github/actions/kani hands to the pinned-download
# action, and the toolchain the bundle is built against.
if bash "$here/kani.sh" pin > "$work/pin" 2> "$work/err"; then
  file="kani-$pin-$(uname -m)-unknown-linux-gnu.tar.gz"
  grep -qx "version=$pin" "$work/pin" && grep -qE '^sha256=[0-9a-f]{64}$' "$work/pin" && grep -qx "file=$file" "$work/pin" \
    && grep -qE '^toolchain=nightly-[0-9]{4}-[0-9]{2}-[0-9]{2}$' "$work/pin" \
    && [ "$(wc -l < "$work/pin")" = 5 ] && ok || bad "pin prints version=, sha256=, url=, file= and toolchain= lines, got: $(tr '\n' ' ' < "$work/pin")"
  grep -qx "url=https://github.com/model-checking/kani/releases/download/kani-$pin/$file" "$work/pin" \
    && ok || bad "pin's url is the release bundle of the pinned version"
else bad "pin succeeds"; bad "pin's url"; fi

# install goes through scripts/fetch-pinned.sh before anything else: a
# bundle that does not match the pin exits 3 (do not re-run) and a missing
# one exits 4, and neither installs or sets up anything.
mkdir -p "$work/dl/kani-$pin"
echo "not the bundle" > "$work/dl/kani-$pin/kani-$pin-$(uname -m)-unknown-linux-gnu.tar.gz"
rm -f "$work/args"
rc=0; KANI_DOWNLOAD="file://$work/dl" fake bash "$here/kani.sh" install > /dev/null 2> "$work/err" || rc=$?
[ "$rc" = 3 ] && grep -q "do NOT re-run" "$work/err" && [ ! -e "$work/args" ] && ok || bad "a bundle with another SHA-256 exits 3, says not to re-run, and installs nothing (exit $rc)"
rc=0; KANI_DOWNLOAD="file://$work/absent" fake bash "$here/kani.sh" install > /dev/null 2> "$work/err" || rc=$?
[ "$rc" = 4 ] && ok || bad "a missing release bundle exits 4 (exit $rc)"

# The workflow's plant job runs once for each package in its matrix, and
# `plant <package>` looks only at that package: a package that holds proofs
# and is not in the matrix would have none of them checked.
matrix="$(sed -n 's/^ *package: \[\(.*\)\]$/\1/p' "$here/../.github/workflows/kani.yml" | tr -d ' ' | tr ',' '\n' | sort | paste -sd' ')"
held="$(bash "$here/kani.sh" list | cut -d' ' -f1 | sort -u | paste -sd' ')"
[ -n "$held" ] && [ "$matrix" = "$held" ] && ok || bad "kani.yml's matrix ($matrix) is the packages that hold proofs ($held)"

# Nothing in this script fetches a release asset except fetch-pinned.sh.
if grep -qE '\b(curl|wget)\b' <<<"$(grep -vE '^\s*#' "$here/kani.sh")"; then bad "kani.sh runs curl or wget itself"; else ok; fi

if bash "$here/kani.sh" frobnicate > /dev/null 2>&1; then bad "an unknown command is refused"; else ok; fi

rm -f "$work/err"
echo "test-kani: $pass of $((pass + fail)) passed"
[ "$fail" -eq 0 ]
