# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The release gate: a tag is released only from a commit on which
`CI full success` passed.

A pull request runs tier 1 of CI (`CI success`, required) and tier 2 (`CI
extended success`); every other job runs in ci-full.yml, on each push to
main, nightly, by hand and on a release pull request, and `CI full success`
needs all of them (website/content/docs/development.md, "CI's three
tiers"). release.yml's version job runs

    ci_full_gate.py wait REPO SHA [--max-wait SECONDS] [--poll SECONDS]

before any build. It reads the check runs named `CI full success` on SHA
that the GitHub Actions app reported (another app's check of that name does
not count) and judges them by `verdict`:

  pass  one of them completed with success: exit 0.
  wait  none has, and one is still queued or running, or none is there yet
        (the tag can be pushed before main's CI full run of the commit has
        started): read again after --poll seconds, for at most --max-wait
        seconds in all (default 7200: a CI full run takes about an hour
        when GitHub's runners are busy), then exit 1.
  fail  every one of them completed, none with success: exit 1 at once.

Every refusal names what to run: CI full by hand on main
(`gh workflow run ci-full.yml --ref main`) when the tagged commit is main's
tip, or a rerun of the failed run. A spent API budget is waited for by
scripts/gh_rate_limit.py's rule; any other failed read is retried at the
next poll and ends the wait as a refusal when the time is up.

Tests: scripts/test_ci_full_gate.py.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import pathlib
import subprocess
import sys
import time
import urllib.parse

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("gh_rate_limit", pathlib.Path(__file__).resolve().parent / "gh_rate_limit.py")
gh_rate_limit = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(gh_rate_limit)

CHECK = "CI full success"
APP = "github-actions"
DEFAULT_MAX_WAIT = 7200
DEFAULT_POLL = 60


def verdict(check_runs) -> tuple[str, str]:
    """("pass" | "wait" | "fail", why) for the check runs of one commit
    (the `check_runs` list of the API's answer)."""
    ours = [c for c in check_runs if c.get("name") == CHECK and (c.get("app") or {}).get("slug") == APP]
    done = [c for c in ours if c.get("status") == "completed"]
    passed = [c for c in done if c.get("conclusion") == "success"]
    if passed:
        return "pass", f"{CHECK} passed ({passed[0].get('html_url') or passed[0].get('id')})"
    if not ours:
        return "wait", f"no {CHECK} check on the commit yet"
    if len(done) < len(ours):
        return "wait", f"{CHECK} is {next(c for c in ours if c.get('status') != 'completed').get('status')}"
    newest = max(done, key=lambda c: (c.get("completed_at") or "", c.get("id") or 0))
    return "fail", f"{CHECK} ended {newest.get('conclusion')} ({newest.get('html_url') or newest.get('id')})"


def read_check_runs(repo: str, sha: str, run=subprocess.run, clock=time.time, sleep=time.sleep, err=sys.stderr):
    """The check runs named CHECK on `sha`, or None when they cannot be read."""
    query = urllib.parse.urlencode({"check_name": CHECK, "filter": "all", "per_page": 100})
    try:
        done = gh_rate_limit.run_gh(
            ["gh", "api", f"repos/{repo}/commits/{sha}/check-runs?{query}"],
            run=run, clock=clock, sleep=sleep, err=err, capture_output=True, text=True, timeout=60,
        )
    except (OSError, subprocess.TimeoutExpired) as e:
        print(f"ci_full_gate: reading the checks of {sha}: {e}", file=err)
        return None
    if done.returncode != 0:
        print(f"ci_full_gate: reading the checks of {sha}: {(done.stderr or '').strip() or f'gh exited {done.returncode}'}", file=err)
        return None
    try:
        return json.loads(done.stdout).get("check_runs") or []
    except (ValueError, AttributeError):
        print(f"ci_full_gate: reading the checks of {sha}: the answer is not a list of check runs", file=err)
        return None


def wait(repo: str, sha: str, max_wait: int, poll: int, read=read_check_runs, clock=time.monotonic, sleep=time.sleep, out=sys.stdout, err=sys.stderr) -> int:
    """0 once CHECK passed on `sha`; 1 when it failed, or did not pass
    within `max_wait` seconds."""
    start = clock()
    why = f"{CHECK} could not be read"
    while True:
        runs = read(repo, sha)
        if runs is not None:
            state, why = verdict(runs)
            if state == "pass":
                print(f"ci_full_gate: ok: {why} on {sha}", file=out)
                return 0
            if state == "fail":
                print(f"ci_full_gate: refused: {why} on {sha}. Re-run its failed jobs (gh run rerun --failed <run>) and tag again.", file=err)
                return 1
        left = max_wait - (clock() - start)
        if left <= 0:
            print(
                f"ci_full_gate: refused: {why} on {sha} after {max_wait} s. A release is tagged on a commit of main that "
                "ci-full.yml ran on; for main's tip, run it by hand: gh workflow run ci-full.yml --ref main",
                file=err,
            )
            return 1
        print(f"ci_full_gate: waiting: {why}; next look in {min(poll, int(left))} s", file=out, flush=True)
        sleep(min(poll, left))


def main(argv, read=read_check_runs, clock=time.monotonic, sleep=time.sleep, out=sys.stdout, err=sys.stderr) -> int:
    parser = argparse.ArgumentParser(prog="ci_full_gate.py")
    sub = parser.add_subparsers(dest="command", required=True)
    w = sub.add_parser("wait")
    w.add_argument("repo")
    w.add_argument("sha")
    w.add_argument("--max-wait", type=int, default=DEFAULT_MAX_WAIT)
    w.add_argument("--poll", type=int, default=DEFAULT_POLL)
    try:
        args = parser.parse_args(argv[1:])
    except SystemExit as e:
        return 2 if e.code else 0
    if args.max_wait < 0 or args.poll < 1:
        print("ci_full_gate: --max-wait must be 0 or more and --poll 1 or more", file=err)
        return 2
    return wait(args.repo, args.sha, args.max_wait, args.poll, read=read, clock=clock, sleep=sleep, out=out, err=err)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
