# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Sourced by .githooks/pre-commit: points git's GIT_* variables at a decoy
# repository before the hook runs its tests, and refuses, by name, a test
# that changed it. Backlog TEST-GIT-ENV-LEAK-NOT-GATED.
#
# Why: inside a hook git exports GIT_DIR and GIT_INDEX_FILE (absolute in a
# linked worktree). A test that runs git in a temporary repository of its
# own without dropping them acts on the repository the hook belongs to: on
# 2026-10-28 one wrote its identity, commit.gpgsign = false and core.bare =
# true into this repository's config; on 2026-11-27 a new test set
# core.bare = true and committed its fixture onto the branch being
# committed. scripts/test-hook-isolation.sh checks only the scripts named
# to it, so a new test was never checked. Here every test the hook runs is.
#
#   decoy_start <dir>   make a decoy repository at <dir> (a commit, a
#                       branch), unset every GIT_* variable, and point
#                       GIT_DIR and GIT_INDEX_FILE at the decoy, as a
#                       linked worktree's hook would at the real one
#   isolated <cmd...>   run <cmd>, keep its status, and refuse (exit 1)
#                       when the decoy changed under it
#   decoy_print         the decoy's fingerprint: every file under it
#   decoy_pool <n>      from here on `isolated` starts <cmd> and returns: at
#                       most <n> run at once, each with a decoy of its own
#   decoy_wait          wait for them all; print what each that failed
#                       printed, by name, and return 1 when one failed
#
# Tests: scripts/test-hook-decoy.sh.

DECOY=
DECOY_PRINT=
DECOY_POOL=0
DECOY_NAMES=()

decoy_print() {
  (cd "$DECOY" && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum)
}

decoy_start() {
  local dir=$1 v
  # No directory: git init refuses it, and so does this.
  for v in $(compgen -e); do
    case "$v" in GIT_*) unset "$v" ;; esac
  done
  git init -q "$dir" || { echo "hook-decoy: cannot make the decoy repository $dir" >&2; return 2; }
  git -C "$dir" update-ref HEAD "$(git -C "$dir" -c user.name=decoy -c user.email=decoy@example.com \
    -c commit.gpgsign=false commit-tree -m decoy "$(git -C "$dir" write-tree)")" \
    || { echo "hook-decoy: cannot commit in the decoy repository $dir" >&2; return 2; }
  DECOY=$dir
  export GIT_DIR="$dir/.git" GIT_INDEX_FILE="$dir/.git/index"
  DECOY_PRINT=$(decoy_print)
}

isolated() {
  local rc now
  if [ -z "$DECOY" ]; then
    echo "hook-decoy: isolated before decoy_start" >&2
    exit 1
  fi
  if [ "$DECOY_POOL" -gt 0 ]; then
    decoy_queue "$@"
    return
  fi
  "$@"
  rc=$?
  now=$(decoy_print)
  if [ "$now" != "$DECOY_PRINT" ]; then
    echo "pre-commit: refused: $* changed a repository through git's GIT_* variables (GIT_DIR=$GIT_DIR); run its git commands with every GIT_* variable removed" >&2
    exit 1
  fi
  return "$rc"
}

decoy_pool() {
  DECOY_POOL=$1
}

# Starts one test of the pool. Its status goes to a file, so a job `wait -n`
# has collected is still known to decoy_wait.
decoy_queue() {
  local own="$DECOY.${#DECOY_NAMES[@]}"
  while [ "$(jobs -rp | wc -l)" -ge "$DECOY_POOL" ]; do
    wait -n || true
  done
  DECOY_NAMES+=("$*")
  rm -rf "$own"
  cp -R "$DECOY" "$own"
  (
    DECOY=$own DECOY_POOL=0
    export GIT_DIR="$own/.git" GIT_INDEX_FILE="$own/.git/index"
    rc=0
    (isolated "$@") || rc=$?
    echo "$rc" > "$own.rc"
  ) > "$own.out" 2>&1 < /dev/null &
}

decoy_wait() {
  local i rc bad=0
  wait
  for i in "${!DECOY_NAMES[@]}"; do
    rc=$(cat "$DECOY.$i.rc" 2>/dev/null) || rc="none"
    [ "$rc" = 0 ] && continue
    cat "$DECOY.$i.out" >&2 || true
    echo "pre-commit: failed (status $rc): ${DECOY_NAMES[$i]}" >&2
    bad=1
  done
  DECOY_NAMES=()
  return "$bad"
}
