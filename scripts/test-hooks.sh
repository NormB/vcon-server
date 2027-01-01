#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Tests the git hooks in a throwaway repository: each forbidden item, staged
# or written in the commit message, must be refused; clean changes and the
# reserved test values (RFC 2606 domains, 555-01xx numbers, RFC 5737 and
# RFC 3849 addresses) must pass. Forbidden samples are assembled at run time
# so that this file never contains them itself.
set -euo pipefail
src="$(git rev-parse --show-toplevel)"
# A git hook runs with GIT_DIR, GIT_INDEX_FILE and other GIT_* variables
# set (in a linked worktree, to absolute paths). Left set, every git command
# below acts on the caller's repository instead of the throwaway one: run
# by a worktree's commit hook on 2026-10-28, scan-commit-messages' test
# wrote its test identity and commit.gpgsign = false into the real
# repository's config, set core.bare, and committed its samples there.
# Every GIT_* variable goes, and each throwaway repository is checked to
# be inside this test's own directory before it is used.
while IFS='=' read -r name _; do
  case "$name" in GIT_*) unset "$name" ;; esac
done < <(env)
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export CARGO_TARGET_DIR="$work/target"

repo="$work/repo"
mkdir -p "$repo/crates/vcon-server/src" "$repo/crates/vcon/src"
cd "$repo"
git init -q -b main
case "$(git rev-parse --absolute-git-dir)" in
  "$work"/*) ;;
  *) echo "test-hooks: refusing: the throwaway repository is not inside $work" >&2; exit 1 ;;
esac
git config user.name "Test User"
git config user.email "test@example.com"
git config commit.gpgsign false
git config core.hooksPath .githooks
# The commit-msg hook refuses a message without a DCO sign-off; these cases
# test the scans, so the fixture skips that step as the owner's clone does.
# scripts/test-scan-commit-messages.sh tests the sign-off step itself.
git config dco.exempt true
# .config holds nextest's deadline, .cargo the linker config and .github the
# workflows, which the tests of the hook's scripts read. CHANGELOG.md is
# what scripts/test_release_notes.py makes each release's text from.
cp -R "$src/.githooks" "$src/scripts" "$src/.config" "$src/.cargo" "$src/.github" "$src/.gitignore" "$src/rust-toolchain.toml" "$src/CHANGELOG.md" .
# The how-to pages and the home page, which the hook's checks of the pages
# read (scripts/test_docs_test.py, scripts/docs_test.py lint,
# scripts/check_glibc.py --docs).
mkdir -p website/content
cp -R "$src/website/content/docs" website/content/
cp "$src/website/content/_index.md" website/content/
# The site's security.txt and what scripts/test_check_security_txt.py holds
# it to: the site's configuration (base_url, repo) and SECURITY.md. The
# configuration's author line is left out here, for the case below that
# adds it.
mkdir -p website/static/.well-known
cp "$src/website/static/.well-known/security.txt" website/static/.well-known/
# The site's script and styles, which scripts/test_check_site_links.py holds
# to each other.
mkdir -p website/static/js website/sass
cp "$src/website/static/js/nav.js" website/static/js/
cp "$src/website/sass/style.scss" website/sass/
grep -v '^author = ' "$src/website/config.toml" > website/config.toml
cp "$src/SECURITY.md" .
# A workspace shaped like the real one: one crate under crates/, ready to
# publish, so the hook's package check has a package to read.
cat > Cargo.toml <<'TOML'
[workspace]
resolver = "3"
members = ["crates/vcon-server", "crates/vcon-client", "crates/vcon"]

# The version release.yml and scripts/advertised_release.py read, as the
# real manifest holds it.
[workspace.package]
version = "0.1.0"

[workspace.metadata]
published = ["hook-fixture"]
TOML
cat > crates/vcon-server/Cargo.toml <<'TOML'
[package]
name = "hook-fixture"
version = "0.1.0"
edition = "2024"
rust-version = "1.99"
description = "A crate the hook tests commit."
license = "MIT OR Apache-2.0"
repository = "https://github.com/NormB/vcon-server"
homepage = "https://vcon-server.com"
documentation = "https://docs.rs/hook-fixture"
readme = "README.md"
keywords = ["fixture"]
categories = ["development-tools::testing"]
include = ["/src/**/*.rs", "/README.md", "/LICENSE-MIT", "/LICENSE-APACHE"]
# tests/formats.rs is copied below for scripts/release_list.py to read; it
# is the real crate's test and does not build against this one.
autotests = false

[features]
aws-lc = []
backend-tests = []
postgres = []
TOML
# The rows of .github/clippy-feature-sets.txt for the vcon library lint a
# crate of that name, unpublished, with each feature those rows name.
cat > crates/vcon/Cargo.toml <<'TOML'
[package]
name = "vcon"
version = "0.1.0"
edition = "2024"
publish = false

[features]
aws-lc = []
TOML
printf '//! The library the hook tests lint with its features.\n' > crates/vcon/src/lib.rs
# The row that lints vcon-client's library without the program names a
# package of that name, and scripts/docs_test.py reads whether the test of its
# how-to page is there and names the page.
mkdir -p crates/vcon-client/src crates/vcon-client/tests
cat > crates/vcon-client/Cargo.toml <<'TOML'
[package]
name = "vcon-client"
version = "0.1.0"
edition = "2024"
publish = false
autotests = false

[features]
default = ["cli"]
cli = []
TOML
printf '//! The library the hook tests lint without its default feature.\n' > crates/vcon-client/src/lib.rs
printf '//! A stand-in for the test of website/content/docs/vcon-client.md.\n' > crates/vcon-client/tests/page.rs
# The hook lints each feature set of .github/clippy-feature-sets.txt. The
# fixture keeps the list's rows, for its own package, which has each feature
# the rows name; a feature added to the list is added above.
sed 's/-p vcon-server /-p hook-fixture /' "$src/.github/clippy-feature-sets.txt" > .github/clippy-feature-sets.txt
if grep -q 'vcon-server' .github/clippy-feature-sets.txt || ! grep -q -- '-p hook-fixture ' .github/clippy-feature-sets.txt; then
  echo "FAIL: the fixture's list of feature sets does not name the fixture's package in every row"; exit 1
fi
# CI's rust job runs the server's tests with each feature that is off by
# default (scripts/check_test_runner.py reads the package from
# crates/vcon-server/Cargo.toml, where the fixture keeps its crate). The
# fixture's workflow runs them for the fixture's package.
pg_run='scripts/nextest.sh run -p vcon-server --locked --features postgres --no-fail-fast'
sed "s|^\( *\)$pg_run\$|\1${pg_run/vcon-server/hook-fixture}|" "$src/.github/workflows/ci.yml" > .github/workflows/ci.yml
if grep -qF -- "$pg_run" .github/workflows/ci.yml || ! grep -qF -- "${pg_run/vcon-server/hook-fixture}" .github/workflows/ci.yml; then
  echo "FAIL: the fixture's rust job does not run the fixture's package with the postgres feature"; exit 1
fi
printf '# hook-fixture\n\nSee [the site](https://vcon-server.com/).\n' > crates/vcon-server/README.md
cp "$src/LICENSE-MIT" "$src/LICENSE-APACHE" .
cp "$src/LICENSE-MIT" "$src/LICENSE-APACHE" crates/vcon-server/
# The HTTP API's OpenAPI document, the problem pages and the snapshots of
# the command line, the configuration, the MCP tools, the environment
# variables, the on-disk formats and the audit records, and the accepted
# breaking changes (contract/accepted.json), which
# scripts/test_contract_diff.py reads.
cp "$src/crates/vcon-server/openapi.json" crates/vcon-server/
# The sample sealed backup, which scripts/test_read_sealed_backup.py opens.
mkdir -p crates/vcon-server/tests/data
cp -R "$src/crates/vcon-server/tests/data/sealed-backup" crates/vcon-server/tests/data/
# The search's settings, whose CEILING scripts/test_api_fuzz.py reads for
# the fuzz server's search rates. No module of the fixture's lib.rs names
# it, so it is not built.
cp "$src/crates/vcon-server/src/search.rs" crates/vcon-server/src/
# The files scripts/kani-plants.txt plants its faults in and the files that
# hold the Kani proofs, which scripts/test-kani.sh holds that list to. No
# module of the fixture names them either.
(cd "$src" && { grep -vE '^(#|$)' scripts/kani-plants.txt | cut -f2; grep -rl --include='*.rs' -F '#[kani::proof' crates; } | sort -u) \
  | while read -r file; do
    mkdir -p "$(dirname "$file")"
    cp "$src/$file" "$file"
  done
# A stand-in for each file scripts/mutants-groups.txt names, which
# scripts/test-mutants.sh holds that list to: the name is all it reads. A
# file the fixture already has stays, and no module of the fixture names
# the others, so they are not built.
(cd "$src" && shopt -s globstar nullglob && printf '%s\n' $(grep -vE '^(#|$)' scripts/mutants-groups.txt | cut -f4)) \
  | while read -r file; do
    [ ! -e "$file" ] || continue
    mkdir -p "$(dirname "$file")"
    printf '//! A stand-in for a file the mutation testing groups name.\n' > "$file"
  done
mkdir -p contract
cp "$src/contract/cli.json" "$src/contract/config.json" "$src/contract/mcp.json" \
  "$src/contract/env.json" "$src/contract/formats.json" "$src/contract/audit.json" \
  "$src/contract/accepted.json" contract/
mkdir -p website/content/problems
cp -R "$src/website/content/problems/." website/content/problems/
# What `scripts/release_list.py check` (the hook, and its test
# test_release_list.py) reads besides the pages and the pins: the release
# lines of tests/formats.rs and a data directory for each kept release,
# whose sizes it sums into on-disk-format.md. Without them the fixture's
# first commit failed that check (the train after 0.4.20, its first push).
# The kept directories themselves are not copied: they are binary, and the
# first commit's scan reads every byte of every file it adds. Each release
# gets a directory of one small text file, and release_list.py writes the
# fixture's pages from them, so the check runs on a tree that agrees.
mkdir -p crates/vcon-server/tests
cp "$src/crates/vcon-server/tests/formats.rs" crates/vcon-server/tests/
for kind in formats formats-postgres; do
  for kept in "$src/crates/vcon-server/tests/data/$kind"/*/; do
    release="$(basename -- "$kept")"
    mkdir -p "crates/vcon-server/tests/data/$kind/$release"
    printf 'The hook tests stand-in for the %s data directory of %s.\n' "$kind" "$release" \
      > "crates/vcon-server/tests/data/$kind/$release/stand-in.txt"
  done
done
python3 -I scripts/release_list.py write --root .
# cargo-deny's rules and the OSV ignores, which scripts/test_deny_config.py
# reads.
cp "$src/deny.toml" "$src/osv-scanner.toml" .
# The lockfile scripts/check_bundled_openssl.py names the bundled OpenSSL
# from: the fixture's own Cargo.lock has none.
mkdir -p fuzz
cp "$src/fuzz/Cargo.lock" fuzz/
cat > crates/vcon-server/src/lib.rs <<'RS'
/// Adds one.
pub fn add_one(x: u32) -> u32 {
    x + 1
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds_one() {
        assert_eq!(super::add_one(1), 2, "one more than one is two");
    }
}
RS
# The hook checks that every path the Best Practices answers link to exists.
links="https://github.com/NormB/vcon-server/blob/main"
printf '{"build": "%s/Cargo.toml"}\n' "$links" > .bestpractices.json
cargo generate-lockfile -q
git add -A
git commit -q -m "Start the fixture" >"$work/first" 2>&1 || { echo "FAIL: the clean first commit was refused"; sed "s/^/    /" "$work/first"; exit 1; }
# The hook builds the staged copy in a directory of its own, even when the
# caller set CARGO_TARGET_DIR: a test binary records the directory it was
# built from, so one shared with the caller's builds would later run against
# the deleted copy.
if [ -d "$CARGO_TARGET_DIR/debug" ] || [ ! -d "$CARGO_TARGET_DIR/pre-commit/debug" ]; then
  echo "FAIL: the hook did not build in \$CARGO_TARGET_DIR/pre-commit"; exit 1
fi
# That first commit ran every script's own test as it is. From here each one
# no case exercises is a stand-in that records its name and passes
# (scripts/hook_fixture.py): run for real once per case, each second a
# script test takes cost this test about 25 seconds, and CI runs it twice.
export HOOK_FIXTURE_CALLS="$work/calls"
python3 -I "$src/scripts/hook_fixture.py" stub "$repo" >"$work/stubbed" || { echo "FAIL: the script tests were not replaced"; exit 1; }
git add -A scripts
git commit -q --no-verify -m "Replace the script tests with stand-ins"

pass=0
fail=0
n=0
# expect <accept|refuse> <description> <file> <content> [message]
# A refusal must be the one the case is about: set why to text its finding
# prints (why='notes.txt: AI tool name:' expect refuse ...). A commit
# refused only by some other check fails the case.
expect() {
  local want="$1" what="$2" file="$3" content="$4" msg="${5:-Change a file}"
  n=$((n + 1))
  mkdir -p "$(dirname "$file")"
  printf '%s\n' "$content" > "$file"
  git add -f -- "$file"
  if git commit -q -m "$msg" >"$work/out" 2>&1; then got=accept; else got=refuse; fi
  if [ "$got" = "$want" ] && { [ "$want" = accept ] || { [ -n "${why:-}" ] && grep -qF -- "$why" "$work/out"; }; }; then
    pass=$((pass + 1))
  else
    fail=$((fail + 1))
    if [ "$got" = "$want" ]; then
      echo "FAIL (refused, but not with '${why:-<no why given>}'): $what"
    else
      echo "FAIL ($want expected, got $got): $what"
    fi
    sed 's/^/    /' "$work/out" | tail -15
  fi
  git reset -q --hard HEAD
  git clean -qfdx -e target
}

# expect_accepted_together <description> <file> <content> [<description> <file> <content>]...
# Cases that each change one file the hook must accept, committed together:
# each commit the hook accepts runs the whole hook, about 4 to 9 seconds
# here, and 14 such cases one commit each took about 110 of this test's 290
# seconds on 2026-11-24. Every file is its own case's and no two are the
# same path, so a refusal names the case it is about. A refused commit
# fails every case in it, since the hook stops at its first refusal and the
# others were not seen to pass; the failure says which cases' files the
# findings name.
expect_accepted_together() {
  local -a whats=() files=()
  local file
  while [ "$#" -gt 0 ]; do
    [ "$#" -ge 3 ] || { echo "FAIL: expect_accepted_together takes a description, a file and a content per case"; exit 1; }
    for file in "${files[@]}"; do
      [ "$file" != "$2" ] || { echo "FAIL: expect_accepted_together: two cases change $2"; exit 1; }
    done
    whats+=("$1")
    files+=("$2")
    n=$((n + 1))
    mkdir -p "$(dirname "$2")"
    printf '%s\n' "$3" > "$2"
    git add -f -- "$2"
    shift 3
  done
  if git commit -q -m "Change some files" >"$work/out" 2>&1; then
    pass=$((pass + ${#files[@]}))
  else
    # Some checks name a file by its base name (the package check prints
    # README.md for crates/vcon-server/README.md), so a case is named by
    # its path or its base name, followed by ": ".
    local i
    for i in "${!files[@]}"; do
      fail=$((fail + 1))
      if grep -qF -e "${files[$i]}: " -e "$(basename -- "${files[$i]}"): " "$work/out"; then
        echo "FAIL (accept expected, got refuse, naming ${files[$i]}): ${whats[$i]}"
      else
        echo "FAIL (accept expected, the commit with it was refused): ${whats[$i]}"
      fi
    done
    # The findings, which the build's output after them would push out of
    # the last lines, then the last lines.
    grep -E 'refused|FAIL|error|: ' "$work/out" | grep -v '^ *Summary' | sed 's/^/    /' | head -20 || true
    sed 's/^/    /' "$work/out" | tail -15
  fi
  git reset -q --hard HEAD
  git clean -qfdx -e target
}

c=cl; a=an
ai_word="${c}aude"; ai_co="${a}thropic"
sur="br""andinger"
robot="$(printf '\xf0\x9f\xa4\x96')"

expect accept "clean change" notes.txt "plain words"
# The hook that accepted it ran each stand-in once: no script test was left
# out of the hook's run, and none ran twice.
python3 -I "$src/scripts/hook_fixture.py" check "$repo" "$work/calls" 1 || { echo "FAIL: the hook did not run each script test once for the clean change"; exit 1; }
# An entry put under the first released heading, as a rebase did with no
# conflict on 2026-11-26 (scripts/check_changelog_released.py).
moved="$(awk '{ print } /^## \[[0-9]/ && !done { print ""; print "- **Moved.**"; print "  - Effect: x."; done = 1 }' CHANGELOG.md)"
why='check_changelog_released: refused:' expect refuse "an entry moved under a released heading" CHANGELOG.md "$moved"
why='notes.txt: AI tool name:' expect refuse "AI tool named" notes.txt "written by ${ai_word^}"
why='notes.txt: AI company name:' expect refuse "AI company named" notes.txt "see ${ai_co}.com"
why='notes.txt: robot emoji:' expect refuse "robot emoji" notes.txt "done $robot"
why='notes.txt: email address:' expect refuse "real-looking email" notes.txt "mail someone@gm""ail.com"
why='notes.txt: phone number:' expect refuse "phone number" notes.txt "call 212-867-""5309"
why='notes.txt: phone number:' expect refuse "E.164 phone" notes.txt "call +44207""9460000"
why='notes.txt: IP address:' expect refuse "public IPv4" notes.txt "host 8.8.""4.4"
why='notes.txt: IP address:' expect refuse "private IPv4" notes.txt "host 172.31.""78.11"
why='notes.txt: IP address:' expect refuse "public IPv6" notes.txt "host 2606:47""00:4700:"":1111"
why="notes.txt: owner's name:" expect refuse "owner surname" notes.txt "by Norm ${sur^}"
why='test_every_path_bestpractices_links_to_exists' expect refuse "Best Practices answer linking to a file that moved" .bestpractices.json "{\"a\": \"$links/src/gone.rs\"}"
why="website/content/a.md: owner's name:" expect refuse "owner surname in a site page" website/content/a.md "by Norm ${sur^}"
why="crates/x/README.md: owner's name:" expect refuse "owner surname in a nested README" crates/x/README.md "by Norm ${sur^}"
why='notes.txt: design rule id:' expect refuse "design rule id" notes.txt "see FMT""-3"
why='notes.txt: design rule id:' expect refuse "design rule id in lower case" notes.txt "see sto""-4"
why='notes.txt: design rule id:' expect refuse "backend design rule id" notes.txt "see BKD""-4"
why='crates/x/src/a.rs: design rule id:' expect refuse "design rule id in a name" crates/x/src/a.rs "fn written_in_the_sto""_3_order() {}"
why='notes.txt: design decision id:' expect refuse "design decision id" notes.txt "see CD""8"
why='notes.txt: scope decision id:' expect refuse "scope decision id" notes.txt "see D""40"
why='notes.txt: plan task id:' expect refuse "plan task id" notes.txt "done P""0.3"
why='notes.txt: plan task id:' expect refuse "plan task id past phase ten" notes.txt "done P""11.7"
why='notes.txt: plan task id:' expect refuse "plan task id in phase fourteen" notes.txt "see P""14.12"
why="README.md: relative link 'docs/guide.md'" expect refuse "crate README with a relative link" crates/vcon-server/README.md "# hook-fixture

See [the guide](docs/guide.md)."
# Ids of any length: phases and tasks past the first ten, and decisions and
# rules past 99, are as private as the first ones.
why='notes.txt: plan task id:' expect refuse "plan task id in phase 11" notes.txt "done P""11.4"
why='notes.txt: plan task id:' expect refuse "plan task id in phase 13" notes.txt "done P""13.7"
why='notes.txt: plan task id:' expect refuse "plan task id with a two-digit task" notes.txt "done P""14.10"
why='notes.txt: plan task id:' expect refuse "plan task id in phase 100" notes.txt "done P""100.1"
why='notes.txt: plan task id:' expect refuse "plan task id with a three-digit task" notes.txt "done P""2.100"
why='notes.txt: design decision id:' expect refuse "design decision id past 99" notes.txt "see CD""100"
why='notes.txt: scope decision id:' expect refuse "scope decision id past 99" notes.txt "see D""100"
why='notes.txt: design rule id:' expect refuse "design rule id past 99" notes.txt "see FMT""-100"
why='notes.txt: private draft number:' expect refuse "draft number" notes.txt "from draft ""6.8"
ietf_tel="+1234567""8901"
why='notes.txt: phone number:' expect refuse "IETF example number elsewhere" notes.txt "tel $ietf_tel"
why='crates/x/tests/fixtures/ietf/b.vcon: phone number:' expect refuse "other number in IETF fixtures" crates/x/tests/fixtures/ietf/b.vcon "call 212-867-""5309"
why='crates/x/tests/fixtures/ietf/d.vcon: phone number:' expect refuse "other E.164 number in IETF fixtures" crates/x/tests/fixtures/ietf/d.vcon "tel +44207""9460000"
why='crates/x/tests/fixtures/c.json: phone number:' expect refuse "IETF example number in other fixtures" crates/x/tests/fixtures/c.json "tel $ietf_tel"
# What the hook must accept, one commit for all of them (see
# expect_accepted_together): reserved values, the owner's credit where the
# owner asked for it, links that resolve, and words and ids the scan's
# rules allow.
expect_accepted_together \
  "reserved email" reserved-email.txt "mail someone@example.com" \
  "reserved .invalid email" reserved-invalid-email.txt "mail a@host.invalid" \
  "reserved 555-01xx" reserved-phone.txt "call 212-555-0100" \
  "RFC 5737 IPv4" rfc5737.txt "host 192.0.2.10" \
  "loopback IPv4" loopback.txt "bind 127.0.0.1" \
  "RFC 3849 IPv6" rfc3849.txt "host 2001:db8::5" \
  "owner's credit in the README" README.md "Copyright 2026 Norm ${sur^}" \
  "owner's credit in the site config" website/config.toml "$(sed "/^\[extra\]\$/a author = \"Norm ${sur^}\"" website/config.toml)" \
  "Best Practices answer linking to a file in the tree" .bestpractices.json "{\"a\": \"$links/crates/vcon-server/src/lib.rs\"}" \
  "word ending in a rule prefix" crates/x/src/b.rs "let restore_2 = histo_3;" \
  "crate README with absolute links" crates/vcon-server/README.md "# hook-fixture

See [the docs](https://docs.rs/hook-fixture)." \
  "names like plan ids" plan-like-names.txt "RFC 9457, P-256, P256, XP11.4, HTTP/1.1, 0.1.0, AES-256-GCM, D-Bus" \
  "IETF example number in IETF fixtures" crates/x/tests/fixtures/ietf/a.vcon "{\"tel\": \"$ietf_tel\"}" \
  "ids allowed in fixtures" crates/x/tests/fixtures/a.json '{"k": "D''40 FMT''-3"}'
why='pre-commit: refused: private document export staged: vcon-server — Notes.md' expect refuse "export staged by force" "vcon-server — Notes.md" "words"
why='TRACKED PRIVATE FILE: docs/plan.local.md' expect refuse "plan staged by force" docs/plan.local.md "words"
why='TRACKED PRIVATE FILE: spec.local.md' expect refuse "spec at the root staged by force" spec.local.md "words"
why='<commit message>: AI tool name:' expect refuse "AI trailer in message" notes.txt "message case one" "Fix it

Co-Authored-By: ${ai_word^} <noreply@${ai_co}.com>"
# git commit -m keeps lines that start with # (cleanup mode whitespace),
# so a # line is stored in the commit and must be scanned too.
why='<commit message>: AI tool name:' expect refuse "AI trailer on a # line in message" notes.txt "message case six" "Fix it

# Co-Authored-By: ${ai_word^} <noreply@${ai_co}.com>"
why='<commit message>: plan task id:' expect refuse "plan task id in message" notes.txt "message case two" "Finish P""0.3"
why='<commit message>: plan task id:' expect refuse "later plan task id in message" notes.txt "message case five" "Finish P""14.10"
why='<commit message>: email address:' expect refuse "email in message" notes.txt "message case three" "Ask someone@gm""ail.com"
expect accept "clean message" notes.txt "message case four" "Explain the change"
why='Diff in' expect refuse "unformatted code" crates/vcon-server/src/lib.rs "pub fn add_one(x:u32)->u32{x+1}"
why='clippy::needless_return' expect refuse "clippy warning" crates/vcon-server/src/lib.rs '/// Adds one.
pub fn add_one(x: u32) -> u32 {
    let y = x;
    return y + 1;
}'
# Code the default features leave out is linted too, for each feature set
# of .github/clippy-feature-sets.txt: on 2026-11-12 an unused `mut` in code
# only the postgres feature compiles passed this hook and failed CI's lint.
# Each case keeps the fixture's test, so the test run has a test to run and
# the lint is the only check that can refuse the change.
lib_tests='#[cfg(test)]
mod tests {
    #[test]
    fn adds_one() {
        assert_eq!(super::add_one(1), 2, "one more than one is two");
    }
}'
why='variable does not need to be mutable' expect refuse "clippy warning in code only the postgres feature compiles" crates/vcon-server/src/lib.rs '/// Adds one.
pub fn add_one(x: u32) -> u32 {
    x + 1
}

/// Adds two, in a build with the PostgreSQL catalog.
#[cfg(feature = "postgres")]
pub fn add_two(x: u32) -> u32 {
    let mut y = x;
    y + 2
}
'"$lib_tests"
why='variable does not need to be mutable' expect refuse "clippy warning in code only the backend-tests feature set compiles" crates/vcon-server/src/lib.rs '/// Adds one.
pub fn add_one(x: u32) -> u32 {
    x + 1
}

/// Adds two, in a build that has the backend tests and no PostgreSQL catalog.
#[cfg(all(feature = "backend-tests", not(feature = "postgres")))]
pub fn add_two(x: u32) -> u32 {
    let mut y = x;
    y + 2
}
'"$lib_tests"
expect accept "clean code only the postgres feature compiles" crates/vcon-server/src/lib.rs '/// Adds one.
pub fn add_one(x: u32) -> u32 {
    x + 1
}

/// Adds two, in a build with the PostgreSQL catalog.
#[cfg(feature = "postgres")]
pub fn add_two(x: u32) -> u32 {
    x + 2
}
'"$lib_tests"
# A failing test is CI's to find: its job "fmt, clippy, tests" runs the
# suites, and this hook runs none since the gate audit of 2026-12-02.
expect accept "failing test, which CI's rust job runs" crates/vcon-server/src/lib.rs '/// Adds one.
pub fn add_one(x: u32) -> u32 {
    x + 2
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds_one() {
        assert_eq!(super::add_one(1), 2, "one more than one is two");
    }
}'
why='crates/vcon-server/src/lib.rs: 1 assertion(s) without a message' expect refuse "assertion without a message" crates/vcon-server/src/lib.rs '/// Adds one.
pub fn add_one(x: u32) -> u32 {
    x + 1
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds_one() {
        assert_eq!(super::add_one(1), 2);
    }
}'
why='glob-import: ' expect refuse "glob import" crates/vcon-server/src/lib.rs '/// Adds one.
pub fn add_one(x: u32) -> u32 {
    use std::ops::*;
    x.add(1)
}'

# A deny.toml that no longer refuses yanked versions
# (scripts/test_deny_config.py), with the real test in place of its
# stand-in, limited to the one test the change fails.
python3 -I "$src/scripts/hook_fixture.py" only "$repo" "$src/scripts/test_deny_config.py" test_success_a_yanked_version_is_denied >/dev/null || { echo "FAIL: the real test of deny.toml's advisories was not put in"; exit 1; }
git add scripts/test_deny_config.py
why='test_success_a_yanked_version_is_denied' expect refuse "deny.toml without the yanked check" deny.toml '[licenses]
allow = ["MIT", "Apache-2.0"]'

# What CI's script steps check, the hook checks first: on 2026-11-13 a how-to
# page lost a line of a step's expected output, the hook accepted the commit
# and CI's how-to job, the first to run scripts/test_docs_test.py, refused
# it. This case commits that change with the real test in place of its
# stand-in, limited to the one test the change fails (the first commit ran
# the whole module); the reset after the case puts the stand-in back.
python3 -I "$src/scripts/hook_fixture.py" only "$repo" "$src/scripts/test_docs_test.py" test_the_terminal_ui_page_opens_each_view_on_the_live_server >/dev/null || { echo "FAIL: the real test of the terminal UI page was not put in"; exit 1; }
git add scripts/test_docs_test.py
why='test_the_terminal_ui_page_opens_each_view_on_the_live_server' expect refuse "how-to page that lost a line of expected output" website/content/docs/tui.md "$(grep -v '^  ?      Show or close this help$' "$src/website/content/docs/tui.md")"
# The other checks of the tree that CI's scan job runs, each refused by the
# hook with the check's own finding.
why='docs/install.md says glibc 9.99 or later' expect refuse "install page that states another glibc floor" website/content/docs/install.md "$(sed 's/glibc [0-9.]* or later/glibc 9.99 or later/' "$src/website/content/docs/install.md")"
why='test_a is defined again' expect refuse "Python test module that defines a test twice" scripts/test_twice.py 'def test_a():
    pass


def test_a():
    pass'
why='OpenSSL 3.6.3: branch 3.6 is not in' expect refuse "lockfile with an OpenSSL out of support" fuzz/Cargo.lock "$(sed '/^name = "openssl-src"$/{n;s/".*"/"300.6.1+3.6.3"/}' "$src/fuzz/Cargo.lock")"
why='tools/package-lock.json: no npm entry for' expect refuse "lockfile Dependabot does not watch" tools/package-lock.json '{}'
extra_workflow='name: Extra
on: push
permissions: {}
jobs:
  extra:
    runs-on: ubuntu-24.04
    steps:
      - run: '
why='`cargo test` has no per-test deadline' expect refuse "workflow that runs cargo test with no deadline" .github/workflows/extra.yml "${extra_workflow}cargo test --workspace"
why='runs `scripts/check_new.py`, which no hook runs' expect refuse "workflow that runs a script no hook runs" .github/workflows/extra.yml "${extra_workflow}python3 -I scripts/check_new.py"
# A floating runner image: on 2026-11-13 ubuntu-latest began to give jobs
# Ubuntu 26.04, and the website job failed on main.
why='jobs.extra.runs-on: `ubuntu-latest` is a floating runner image' expect refuse "workflow on a floating runner image" .github/workflows/extra.yml "$(printf '%s' "${extra_workflow}true" | sed 's/ubuntu-24.04/ubuntu-latest/')"
why='no workflow runs the group `extra`' expect refuse "feature set no CI job lints" .github/clippy-feature-sets.txt "$(cat .github/clippy-feature-sets.txt)
extra: -p hook-fixture --all-targets --locked --features postgres --no-default-features"
why='ci-success must run with if: always(), not success()' expect refuse "CI success job that a failed job would skip" .github/workflows/ci.yml "$(sed '/^  ci-success:$/,/^    if: /s/^    if: .*/    if: success()/' .github/workflows/ci.yml)"

# The pass stamps (scripts/hook_stamp.py). check_stamp <description> <want
# accept|refuse> <text in the output> <calls: none|some> <command...>: runs
# the command; it must end as wanted, print the text and run the stand-in
# script tests (some) or none of them.
check_stamp() {
  local what="$1" want="$2" text="$3" calls="$4" got
  shift 4
  n=$((n + 1))
  : > "$work/calls"
  if "$@" >"$work/out" 2>&1; then got=accept; else got=refuse; fi
  if [ "$got" = "$want" ] && grep -qF -- "$text" "$work/out" \
    && { { [ "$calls" = some ] && [ -s "$work/calls" ]; } || { [ "$calls" = none ] && [ ! -s "$work/calls" ]; }; }; then
    pass=$((pass + 1))
  else
    fail=$((fail + 1))
    echo "FAIL ($want expected, got $got; '$text' printed: $(grep -cF -- "$text" "$work/out"); stand-ins run: $(wc -l < "$work/calls"), expected $calls): $what"
    sed 's/^/    /' "$work/out" | tail -15
  fi
}
# A commit that changes no file has HEAD's tree: the merge train's
# --allow-empty records cost 608 to 845 s each for nothing (gate audit,
# 2026-12-02).
check_stamp "a commit with HEAD's tree checks nothing" accept "pre-commit: the staged tree is HEAD's tree" none \
  git commit -q --allow-empty -m "Record nothing"
# A tree the hook passed by hand is not checked again by the commit of it.
printf 'stamped once\n' > stamped.txt
git add stamped.txt
check_stamp "a hand run of the hook checks a new tree" accept "no stamp for this tree" some bash .githooks/pre-commit
check_stamp "the commit of a tree the hook passed is not checked again" accept "passed every check" none \
  git commit -q -m "Commit a stamped tree"
# Any change to the tree is checked: the stamp is of the tree, not the branch.
printf 'stamped twice\n' > stamped.txt
git add stamped.txt
check_stamp "a changed tree is checked again" accept "no stamp for this tree" some git commit -q -m "Change the stamped file"
# VCON_HOOK_NO_CACHE=1 runs every check on a tree that has a stamp.
printf 'stamped three times\n' > stamped.txt
git add stamped.txt
check_stamp "a hand run stamps the tree" accept "no stamp for this tree" some bash .githooks/pre-commit
check_stamp "VCON_HOOK_NO_CACHE=1 checks a stamped tree again" accept "VCON_HOOK_NO_CACHE is set" some \
  env VCON_HOOK_NO_CACHE=1 git commit -q -m "Check it again"
# A refused tree gets no stamp: its next run checks it again.
printf 'see %s.com\n' "$ai_co" > stamped.txt
git add stamped.txt
check_stamp "a refused tree is refused" refuse "AI company name" none bash .githooks/pre-commit
check_stamp "a refused tree is refused again" refuse "AI company name" none bash .githooks/pre-commit
git reset -q --hard HEAD
# A stamp is of the hook that ran too: an edited hook checks the tree again.
printf 'stamped four times\n' > stamped.txt
git add stamped.txt
check_stamp "a hand run stamps the tree for this hook" accept "no stamp for this tree" some bash .githooks/pre-commit
printf '\n# edited\n' >> .githooks/pre-commit
check_stamp "an edited hook checks a stamped tree again" accept "no stamp for this tree" some bash .githooks/pre-commit
git checkout -q -- .githooks/pre-commit
git reset -q --hard HEAD

echo "test-hooks: $pass of $n passed"
[ "$fail" -eq 0 ]
