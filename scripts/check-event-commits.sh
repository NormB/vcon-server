#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
#
# The message check of each commit a push or a pull request brings, for a
# workflow job with the whole history checked out: ci.yml's job "commit
# messages", and ci-full.yml's first job. The second runs on every push to
# main, also when the pull request proved the tree: the message of a squash
# is new. On 0.7.0 (#503) the pull request was green, and the squash moved
# the changelog's pin without naming it.
#
# EVENT is the event's name; PR_BASE and PR_HEAD a pull request's commits,
# BEFORE and AFTER a push's.
set -euo pipefail
zero=0000000000000000000000000000000000000000
case "$EVENT" in
  pull_request) range=("$PR_BASE..$PR_HEAD") ;;
  push) if [ -n "$BEFORE" ] && [ "$BEFORE" != "$zero" ]; then range=("$BEFORE..$AFTER"); else range=(-1 "$AFTER"); fi ;;
  *) range=(-1 "$AFTER") ;;
esac
# A command substitution, so a range git cannot read stops the check.
listed="$(git rev-list "${range[@]}")"
# Every push and pull request brings a commit; none found means the range
# is wrong, not that there is nothing to check.
[ -n "$listed" ] || { echo "::error::no commits in ${range[*]}"; exit 1; }
mapfile -t commits <<< "$listed"
echo "scanning ${#commits[@]} commit message(s): ${range[*]}"
# The whole message (%B), # lines included: a commit made with --no-verify
# or by another tool never ran the commit-msg hook.
scripts/scan-commit-messages.sh "${commits[@]}"
# Each commit keeps the released part of CHANGELOG.md of its parents, and
# one that moves the pin names it in its message: a rebase runs no commit
# hook (scripts/check_changelog_released.py).
python3 -I scripts/check_changelog_released.py commits "${commits[@]}"
