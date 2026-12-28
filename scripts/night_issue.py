#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Opens an issue for what a scheduled run found, so it is seen the next
morning.

    night_issue.py NAME

reports that the run of the workflow NAME failed: the issue "Nightly <NAME>
failed", or a comment on the one still open. The last job of each scheduled
workflow runs it when a job before it failed.

    night_issue.py --baseline FILE

reports that the performance gate counted less than its baseline holds, with
FILE, the new baseline, in the issue BETTER; the one still open gets the text
of this night. Such a night is not red.

It reads GITHUB_REPOSITORY, GITHUB_SHA, GITHUB_SERVER_URL and GITHUB_RUN_ID, which
GitHub sets, and needs GH_TOKEN with issues: write.

Tests: scripts/test_night_issue.py.
"""

import importlib.util
import json
import os
import pathlib
import subprocess
import sys

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("gh_rate_limit", pathlib.Path(__file__).resolve().parent / "gh_rate_limit.py")
gh_rate_limit = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(gh_rate_limit)


BETTER = "The performance baseline can go down"


def gh(cmd):
    """The output of a gh command; raises when it failed."""
    done = gh_rate_limit.run_gh(cmd, capture_output=True, text=True, timeout=60)
    if done.returncode != 0:
        raise RuntimeError((done.stderr or "").strip() or f"gh exited {done.returncode}")
    return done.stdout


def run_url(env) -> str:
    return f"{env['GITHUB_SERVER_URL']}/{env['GITHUB_REPOSITORY']}/actions/runs/{env['GITHUB_RUN_ID']}"


def failed(name: str, env, run=gh) -> str:
    """Reports the failed run of `name`; what was done."""
    return report(f"Nightly {name} failed", f"The scheduled run of {name} on {env['GITHUB_SHA']} failed: {run_url(env)}", env["GITHUB_REPOSITORY"], run)


def better(baseline: str, env, run=gh) -> str:
    """Reports the new `baseline`; what was done."""
    body = (
        f"On {env['GITHUB_SHA']} the performance gate counted less than `scripts/perf-baseline.json` holds: {run_url(env)}\n\n"
        "Until the file is this one, a change may cost as much as the gain and pass. "
        f"It is also in the run's artifact `perf-measured`.\n\n```json\n{baseline.strip()}\n```\n"
    )
    return report(BETTER, body, env["GITHUB_REPOSITORY"], run, replace=True)


def report(title: str, body: str, repo: str, run, replace=False) -> str:
    """Opens the issue; when it is open, comments on it or, with `replace`,
    gives it the new text. What was done."""
    # Pull requests are in GitHub's list of issues, by their own key.
    issues = json.loads(run(["gh", "api", f"repos/{repo}/issues?state=open&per_page=100"]))
    ours = [i["number"] for i in issues if i["title"] == title and "pull_request" not in i]
    if ours and replace:
        run(["gh", "issue", "edit", str(ours[0]), "--repo", repo, "--body", body])
        return f"updated issue #{ours[0]}"
    if ours:
        run(["gh", "issue", "comment", str(ours[0]), "--repo", repo, "--body", body])
        return f"commented on issue #{ours[0]}"
    return "opened " + run(["gh", "issue", "create", "--repo", repo, "--title", title, "--body", body]).strip()


def main(argv) -> int:
    counted = argv[1:2] == ["--baseline"]
    if len(argv) != 2 + counted or not argv[-1]:
        print("usage: night_issue.py NAME | --baseline FILE", file=sys.stderr)
        return 2
    try:
        done = better(pathlib.Path(argv[2]).read_text(encoding="utf-8"), os.environ) if counted else failed(argv[1], os.environ)
        print(f"night_issue: {done}")
    except (RuntimeError, OSError, subprocess.TimeoutExpired, ValueError, KeyError) as e:
        print(f"night_issue: the run could not be reported: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
