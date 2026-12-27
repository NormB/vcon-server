#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Tests scripts/hook-decoy.sh: inside the commit hook, the tests run with
# git's GIT_* variables pointed at a decoy repository, and `isolated` refuses,
# by name, a test that changed it. Backlog TEST-GIT-ENV-LEAK-NOT-GATED: on
# 2026-11-27 a new test run by the hook set core.bare = true in this
# repository's config and committed its fixture onto the branch being
# committed, because git had exported GIT_DIR and GIT_INDEX_FILE to it.
#
# Every case runs in a scratch directory; the "real" repository of a case
# is a scratch repository too, and each case checks that it is untouched.
# Run: scripts/test-hook-decoy.sh
set -uo pipefail
src="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
for v in $(compgen -e); do case "$v" in GIT_*) unset "$v" ;; esac; done
pass=0 fail=0 n_s=0 n_f=0 n_e=0

# check <kind S|F|E> <description> <shell condition>
check() {
  case "$1" in S) n_s=$((n_s + 1)) ;; F) n_f=$((n_f + 1)) ;; E) n_e=$((n_e + 1)) ;; esac
  if eval "$3"; then pass=$((pass + 1)); echo "ok   [$1] $2"; else fail=$((fail + 1)); echo "FAIL [$1] $2"; fi
}

# real_repo <dir>: a repository with one commit, standing for the one a hook
# belongs to; prints nothing.
real_repo() {
  git init -q "$1" && git -C "$1" update-ref HEAD \
    "$(git -C "$1" -c user.name=r -c user.email=r@example.com -c commit.gpgsign=false commit-tree -m real "$(git -C "$1" write-tree)")"
}
# The fixtures commit with plumbing (write-tree, commit-tree, update-ref),
# which runs no hook: it moves a branch as a commit would.
# print_of <dir>: a fingerprint of every file under <dir>.
print_of() { (cd "$1" && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum); }

# A test script that runs git in a temp repository of its own, leaving the
# GIT_* variables it was given in place (the offence).
cat_offender() {
  printf '#!/usr/bin/env bash\nd="$(mktemp -d)"\ncd "$d"\ngit init -q\ngit update-ref HEAD "$(git -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false commit-tree -m fixture "$(git write-tree)")"\nrm -rf "$d"\n' > "$1"
  chmod +x "$1"
}
# The same, with the GIT_* variables removed first (the cure).
cat_clean() {
  printf '#!/usr/bin/env bash\nfor v in $(compgen -e); do case "$v" in GIT_*) unset "$v" ;; esac; done\nd="$(mktemp -d)"\ncd "$d"\ngit init -q\ngit update-ref HEAD "$(git -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false commit-tree -m fixture "$(git write-tree)")"\nrm -rf "$d"\n' > "$1"
  chmod +x "$1"
}

# in_hook <case dir> <commands...>: runs the commands in a subshell standing
# for the hook: git's variables point at the case's real repository, then
# hook-decoy.sh is sourced and decoy_start called, as .githooks/pre-commit
# does; prints the subshell's status.
in_hook() {
  local c=$1; shift
  (
    export GIT_DIR="$c/real/.git" GIT_INDEX_FILE="$c/real/.git/index" GIT_PREFIX="" GIT_EDITOR=:
    # shellcheck source=hook-decoy.sh
    . "$src/scripts/hook-decoy.sh" || exit 90
    decoy_start "$c/decoy" || exit 91
    "$@"
  ) > "$c/out" 2>&1
  echo $?
}

new_case() { local c="$work/$1"; mkdir -p "$c"; real_repo "$c/real"; print_of "$c/real" > "$c/real.print"; echo "$c"; }
untouched() { [ "$(print_of "$1/real")" = "$(cat "$1/real.print")" ]; }

# ---- success ------------------------------------------------------------------
c=$(new_case clean); cat_clean "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check S "a test that drops GIT_* passes" '[ "$rc" = 0 ]'
check S "and the real repository is untouched" 'untouched "$c"'
check S "and nothing is said" '! grep -q refused "$c/out"'

c=$(new_case plain); printf '#!/bin/sh\necho hi\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check S "a test that starts no git passes" '[ "$rc" = 0 ] && grep -qx hi "$c/out"'

c=$(new_case two); cat_clean "$c/a.sh"; cat_clean "$c/b.sh"
rc=$(in_hook "$c" eval 'isolated "$c/a.sh" && isolated "$c/b.sh"')
check S "two clean tests in a row pass" '[ "$rc" = 0 ]'

c=$(new_case vars)
rc=$(in_hook "$c" eval '[ "$GIT_DIR" = "$c/decoy/.git" ] && [ "$GIT_INDEX_FILE" = "$c/decoy/.git/index" ]')
check S "decoy_start points GIT_DIR and GIT_INDEX_FILE at the decoy" '[ "$rc" = 0 ]'

c=$(new_case others)
rc=$(in_hook "$c" eval '[ -z "${GIT_PREFIX+x}" ] && [ -z "${GIT_EDITOR+x}" ]')
check S "decoy_start unsets every other GIT_* variable" '[ "$rc" = 0 ]'

c=$(new_case decoyrepo)
rc=$(in_hook "$c" git rev-parse --verify -q HEAD)
check S "the decoy is a repository with a commit" '[ "$rc" = 0 ]'

c=$(new_case status); printf '#!/bin/sh\nexit 0\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check S "isolated gives a passing test's status 0" '[ "$rc" = 0 ]'

c=$(new_case readonly); printf '#!/bin/sh\ngit rev-parse HEAD >/dev/null\ngit log -1 >/dev/null\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check S "a test that only reads the decoy passes" '[ "$rc" = 0 ] && untouched "$c"'

c=$(new_case pyclean)
printf 'import os, subprocess, tempfile\nenv = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}\nd = tempfile.mkdtemp()\nsubprocess.run(["git", "init", "-q", d], env=env, check=True)\n' > "$c/t.py"
rc=$(in_hook "$c" isolated python3 -I "$c/t.py")
check S "a Python test that drops GIT_* passes" '[ "$rc" = 0 ] && untouched "$c"'

# ---- failure ------------------------------------------------------------------
c=$(new_case offender); cat_offender "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check F "a test that leaves GIT_* in place is refused" '[ "$rc" != 0 ]'
check F "the refusal names the test" 'grep -qF "$c/t.sh" "$c/out"'
check F "the refusal says why" 'grep -qF "changed a repository through git'"'"'s GIT_" "$c/out"'
check F "the real repository is untouched" 'untouched "$c"'

c=$(new_case pyoffender)
printf 'import subprocess, tempfile\nd = tempfile.mkdtemp()\nsubprocess.run(["git", "init", "-q", d], check=True)\nsubprocess.run(["git", "-C", d, "config", "user.name", "x"], check=True)\n' > "$c/t.py"
rc=$(in_hook "$c" isolated python3 -I "$c/t.py")
check F "a Python test that leaves GIT_* in place is refused" '[ "$rc" != 0 ] && grep -qF "t.py" "$c/out"'
check F "and the real repository is untouched" 'untouched "$c"'

c=$(new_case dashc); printf '#!/bin/sh\nd=$(mktemp -d)\ngit init -q "$d"\ngit -C "$d" config user.name x\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check F "git -C <its own dir> with GIT_DIR set is caught too" '[ "$rc" != 0 ] && untouched "$c"'

c=$(new_case configonly); printf '#!/bin/sh\ngit config user.name changed\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check F "a test that only writes config is refused" '[ "$rc" != 0 ]'

c=$(new_case failing); printf '#!/bin/sh\nexit 3\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check F "a failing test keeps its status" '[ "$rc" = 3 ]'

c=$(new_case second); cat_clean "$c/a.sh"; cat_offender "$c/b.sh"
rc=$(in_hook "$c" eval 'isolated "$c/a.sh"; isolated "$c/b.sh"; echo after')
check F "an offender after a clean test is refused, and named" '[ "$rc" != 0 ] && grep -qF "$c/b.sh" "$c/out" && ! grep -qF "$c/a.sh changed" "$c/out"'
check F "the hook stops at the refusal" '! grep -qx after "$c/out"'

c=$(new_case pool); cat_clean "$c/a.sh"; printf '#!/bin/sh\necho lost words\nexit 3\n' > "$c/b.sh"; cat_offender "$c/c.sh"; chmod +x "$c/b.sh"
rc=$(in_hook "$c" eval 'decoy_pool 2; isolated "$c/a.sh"; isolated "$c/b.sh"; isolated "$c/c.sh"; decoy_wait')
check F "a pool with failing tests is refused" '[ "$rc" = 1 ]'
check F "each that failed is named, with its status and words" 'grep -qF "failed (status 3): $c/b.sh" "$c/out" && grep -qx "lost words" "$c/out"'
check F "the offender of a pool is named, and only it" 'grep -qF "$c/c.sh changed a repository" "$c/out" && ! grep -qF "a.sh" "$c/out"'
check F "the real repository is untouched by a pool" 'untouched "$c"'

c=$(new_case poolclean); cat_clean "$c/a.sh"
rc=$(in_hook "$c" eval 'decoy_pool 2; for i in 1 2 3 4 5; do isolated "$c/a.sh"; done; decoy_wait && decoy_wait && isolated "$c/a.sh" && decoy_wait')
check S "a pool of more clean tests than places passes, an empty one, and a second" '[ "$rc" = 0 ]'

c=$(new_case branchmove); printf '#!/bin/sh\ngit update-ref HEAD "$(git -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false commit-tree -m moved -p HEAD "$(git write-tree)")"\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check F "a test that commits on the decoy's branch is refused" '[ "$rc" != 0 ] && untouched "$c"'

c=$(new_case nostart)
rc=$( ( . "$src/scripts/hook-decoy.sh" && isolated true ) > "$c/out" 2>&1; echo $? )
check F "isolated without decoy_start refuses" '[ "$rc" != 0 ] && grep -q decoy_start "$c/out"'

c=$(new_case nodir)
rc=$( ( . "$src/scripts/hook-decoy.sh" && decoy_start "" ) > "$c/out" 2>&1; echo $? )
check F "decoy_start without a directory refuses" '[ "$rc" != 0 ]'

# ---- edge ---------------------------------------------------------------------
c=$(new_case untracked); printf '#!/bin/sh\necho x > "$GIT_DIR/../stray"\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check E "a file written into the decoy's work tree is a change" '[ "$rc" != 0 ]'

c=$(new_case pathspace); mkdir -p "$c/a dir"; cat_offender "$c/a dir/t.sh"
rc=$(in_hook "$c" isolated "$c/a dir/t.sh")
check E "a test path with a space is named whole" '[ "$rc" != 0 ] && grep -qF "$c/a dir/t.sh" "$c/out"'

c=$(new_case args); printf '#!/bin/sh\n[ "$1" = "two words" ] && [ "$2" = x ]\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh" "two words" x)
check E "isolated passes the test's arguments as given" '[ "$rc" = 0 ]'

c=$(new_case realgone)
rc=$(in_hook "$c" eval 'grep -q "$c/real" <<<"$(env)"')
check E "no variable names the real repository after decoy_start" '[ "$rc" != 0 ]'

c=$(new_case restart)
rc=$(in_hook "$c" eval 'decoy_start "$c/decoy2" && [ "$GIT_DIR" = "$c/decoy2/.git" ]')
check E "decoy_start again moves to the new decoy" '[ "$rc" = 0 ]'

c=$(new_case gitenvtest); printf '#!/bin/sh\n[ -n "$GIT_DIR" ]\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check E "a test sees GIT_DIR set, as inside any hook" '[ "$rc" = 0 ]'

c=$(new_case index); printf '#!/bin/sh\ngit update-index --add --cacheinfo "100644,$(git hash-object -w /dev/null),staged"\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$(in_hook "$c" isolated "$c/t.sh")
check E "writing the decoy's index is a change" '[ "$rc" != 0 ]'

c=$(new_case nogit); printf '#!/bin/sh\nexit 0\n' > "$c/t.sh"; chmod +x "$c/t.sh"
rc=$( ( PATH=/nonexistent; export PATH; . "$src/scripts/hook-decoy.sh" 2>/dev/null; decoy_start "$c/decoy" ) > "$c/out" 2>&1; echo $? )
check E "decoy_start without git on PATH refuses" '[ "$rc" != 0 ]'

c=$(new_case printstable)
rc=$(in_hook "$c" eval 'a=$(decoy_print); b=$(decoy_print); [ "$a" = "$b" ]')
check E "the fingerprint is the same when nothing changed" '[ "$rc" = 0 ]'

c=$(new_case worktree)
git -C "$c/real" worktree add -q "$c/linked" 2>/dev/null
wt_dir="$(git -C "$c/linked" rev-parse --absolute-git-dir)"
print_of "$c/real" > "$c/real.print"
cat_offender "$c/t.sh"
rc=$( ( export GIT_DIR="$wt_dir" GIT_INDEX_FILE="$wt_dir/index"
        . "$src/scripts/hook-decoy.sh" && decoy_start "$c/decoy" && isolated "$c/t.sh" ) > "$c/out" 2>&1; echo $? )
check E "a linked worktree's absolute GIT_DIR is replaced too" '[ "$rc" != 0 ] && untouched "$c"'

c=$(new_case empty)
rc=$(in_hook "$c" isolated true)
check E "a command with no output and no git passes" '[ "$rc" = 0 ] && [ ! -s "$c/out" ]'

echo "test-hook-decoy: $pass of $((pass + fail)) passed ($n_s success, $n_f failure, $n_e edge)"
[ "$fail" -eq 0 ]
