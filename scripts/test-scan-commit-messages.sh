#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Tests scripts/scan-commit-messages.sh in a throwaway repository: a clean
# message passes; an AI credit on a line that starts with #, a plan task id
# and a real-looking email address are each refused and named, with the
# commit; one bad commit among clean ones fails the whole run. GitHub's
# own service address, which Dependabot signs with, passes; any other
# address at github.com does not. A Signed-off-by line naming a GitHub
# noreply address passes, and the same address elsewhere in a message does
# not. Then .githooks/commit-msg itself: it refuses what the scan refuses,
# and refuses a message with no DCO sign-off the required `DCO` job would
# accept, unless `dco.exempt` is set, and refuses a message for a commit
# that moves the pin of CHANGELOG.md's released part and does not name it.
# Forbidden samples are assembled at run time, so this file holds none.
set -euo pipefail
src="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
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
cd "$work"
git init -q -b main
case "$(git rev-parse --absolute-git-dir)" in
  "$work"/*) ;;
  *) echo "test-scan-commit-messages: refusing: the throwaway repository is not inside $work" >&2; exit 1 ;;
esac
git config user.name "Test User"
git config user.email "test@example.com"
git config commit.gpgsign false
pass=0 fail=0
# commit <message>: one new commit, no hooks; prints its id. It runs in a
# command substitution, so the file changes by the message, not a counter.
commit() { printf '%s\n' "$1" >> f; git add f; git commit -q --no-verify -m "$1"; git rev-parse HEAD; }
# expect <0|1> <description> <text the output must hold, or ""> <commit>...
expect() {
  local want="$1" what="$2" holds="$3" rc=0; shift 3
  bash "$src/scan-commit-messages.sh" "$@" > out 2>&1 || rc=$?
  if [ "$rc" = "$want" ] && { [ -z "$holds" ] || grep -qF -- "$holds" out; }; then
    pass=$((pass + 1))
  else
    fail=$((fail + 1))
    echo "FAIL (exit $want and '$holds' expected, got exit $rc): $what"
    sed 's/^/    /' out | tail -8
  fi
}
c=cl a=an
tool="${c}aude" co="${a}thropic"
clean="$(commit "Explain the change

# a line that starts with #, with nothing forbidden")"
hashed="$(commit "Fix it

# Co-Authored-By: ${tool^} <noreply@${co}.com>")"
plan="$(commit "Finish P""0.3")"
mail="$(commit "Ask someone@gm""ail.com")"
# What Dependabot writes: GitHub's own service address is not personal data.
bot="$(commit "deps: bump a package

Signed-off-by: dependabot[bot] <support@github.com>")"
staff="$(commit "Ask someone@git""hub.com")"
expect 0 "a clean message, # line included" "" "$clean"
expect 1 "an AI credit on a # line" "<commit message>: AI tool name:" "$hashed"
expect 1 "the refused commit is named" "refused: $hashed" "$hashed"
expect 1 "a plan task id" "<commit message>: plan task id:" "$plan"
expect 1 "an email address" "<commit message>: email address:" "$mail"
expect 0 "Dependabot's sign-off with GitHub's service address" "" "$bot"
expect 1 "anyone else's address at github.com" "<commit message>: email address:" "$staff"
expect 1 "one bad commit among clean ones" "refused: $plan" "$clean" "$plan" "$clean"
expect 1 "a commit that does not exist" "cannot read" "0000000000000000000000000000000000000000"
# A DCO sign-off may name a GitHub noreply address, on a Signed-off-by line
# only (scripts/scan_forbidden.py); any other address stays refused.
nr="users.noreply.""github.com"
noreply="12345+contributor@$nr"
gmail="someone@gm""ail.com"
signed="$(commit "Change it

Signed-off-by: A Contributor <$noreply>")"
signed_real="$(commit "Change it

Signed-off-by: A Contributor <$gmail>")"
loose="$(commit "Ask $noreply about it")"
expect 0 "a sign-off naming a GitHub noreply address" "" "$signed"
expect 1 "a sign-off naming a real address" "<commit message>: email address:" "$signed_real"
expect 1 "a noreply address outside a sign-off line" "<commit message>: email address:" "$loose"
# No trailer names an address, a reserved one included; the body may hold a
# reserved one.
reserved_sign_off="$(commit "Change it

Signed-off-by: A Person <person@example.com>")"
reserved_body="$(commit "Change it

Reproduce with alice@example.com as the caller.")"
expect 1 "a sign-off naming a reserved address" "<commit message>: email address in a trailer:" "$reserved_sign_off"
expect 0 "a reserved address in the body" "" "$reserved_body"
# The commit-msg hook: the same scan, then a refusal of a message without a
# sign-off the required DCO job would accept. It runs against the scripts
# of the repository it is in, so they are copied in.
mkdir -p scripts
cp "$src/scan_forbidden.py" "$src/check_dco.py" "$src/check_changelog_released.py" scripts/
# hook <0|1> <description> <text the output must hold, or "" for none> <message>
hook() {
  local want="$1" what="$2" holds="$3" rc=0
  printf '%s\n' "$4" > msg
  bash "$src/../.githooks/commit-msg" msg > out 2>&1 || rc=$?
  if [ "$rc" = "$want" ] && { if [ -z "$holds" ]; then [ ! -s out ]; else grep -qF -- "$holds" out; fi; }; then
    pass=$((pass + 1))
  else
    fail=$((fail + 1))
    echo "FAIL (exit $want and '${holds:-no output}' expected, got exit $rc): $what"
    sed 's/^/    /' out | tail -8
  fi
}
git config user.email "$noreply"
hook 1 "the hook refuses a message without a sign-off" "commit-msg: refused: no Signed-off-by line" "Change it"
hook 0 "the hook is silent on a noreply sign-off of the author" "" "Change it

Signed-off-by: A Contributor <$noreply>"
hook 1 "the hook refuses a sign-off of another noreply address" "commit-msg: refused: no Signed-off-by line" "Change it

Signed-off-by: B <9+other@$nr>"
hook 1 "the hook refuses a sign-off naming a real address" "commit-msg: refused" "Change it

Signed-off-by: A Contributor <$gmail>"
git config dco.exempt true
hook 0 "the hook is silent for a maintainer with dco.exempt" "" "Change it"
hook 1 "dco.exempt does not skip the personal-data scan" "<commit message>: email address:" "Ask $gmail"
hook 1 "dco.exempt does not skip the trailer-address scan" "<commit message>: email address in a trailer:" "Change it

Signed-off-by: A Person <person@example.com>"
git config dco.exempt false
hook 1 "dco.exempt set to false refuses an unsigned message" "commit-msg: refused: no Signed-off-by line" "Change it"
git config --unset dco.exempt
git config user.email "test@example.com"
hook 1 "the hook refuses an author email that is not noreply" "not a GitHub noreply address" "Change it

Signed-off-by: Test User <test@example.com>"
hook 1 "the same message is also refused for the address in its trailer" "<commit message>: email address in a trailer:" "Change it

Signed-off-by: Test User <test@example.com>"
# A commit that moves the pin of the released part of CHANGELOG.md, a
# deliberate edit of released text, names the pin file in its message
# (scripts/check_changelog_released.py).
git config dco.exempt true
mkdir -p .config
printf '%s\n' 0123 > .config/changelog-released.sha256
git add .config/changelog-released.sha256
hook 1 "the hook refuses a moved pin the message does not name" "does not name .config/changelog-released.sha256" "Reword 0.1.0"
hook 0 "the hook is silent on a moved pin the message names" "" "Reword 0.1.0

Moves .config/changelog-released.sha256."
git rm -q --cached .config/changelog-released.sha256
hook 0 "the hook is silent when the pin does not move" "" "Reword nothing"
git config --unset dco.exempt
echo "test-scan-commit-messages: $pass of $((pass + fail)) passed"
[ "$fail" -eq 0 ]
