#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Opens an issue for a scheduled run that failed, or comments on the one
still open, so a break no push caused is seen the next morning. The last job
of each scheduled workflow runs it when a job before it failed.

    night_issue.py NAME

NAME is the workflow's name; the issue is "Nightly <NAME> failed". It reads
GITHUB_REPOSITORY, GITHUB_SHA, GITHUB_SERVER_URL and GITHUB_RUN_ID, which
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


def gh(cmd):
    """The output of a gh command; raises when it failed."""
    done = gh_rate_limit.run_gh(cmd, capture_output=True, text=True, timeout=60)
    if done.returncode != 0:
        raise RuntimeError((done.stderr or "").strip() or f"gh exited {done.returncode}")
    return done.stdout


def report(name: str, env, run=gh) -> str:
    """Opens the issue or comments on it; what was done."""
    repo, title = env["GITHUB_REPOSITORY"], f"Nightly {name} failed"
    url = f"{env['GITHUB_SERVER_URL']}/{repo}/actions/runs/{env['GITHUB_RUN_ID']}"
    body = f"The scheduled run of {name} on {env['GITHUB_SHA']} failed: {url}"
    # Pull requests are in GitHub's list of issues, by their own key.
    issues = json.loads(run(["gh", "api", f"repos/{repo}/issues?state=open&per_page=100"]))
    ours = [i["number"] for i in issues if i["title"] == title and "pull_request" not in i]
    if ours:
        run(["gh", "issue", "comment", str(ours[0]), "--repo", repo, "--body", body])
        return f"commented on issue #{ours[0]}"
    return "opened " + run(["gh", "issue", "create", "--repo", repo, "--title", title, "--body", body]).strip()


def main(argv) -> int:
    if len(argv) != 2 or not argv[1]:
        print("usage: night_issue.py NAME", file=sys.stderr)
        return 2
    try:
        print(f"night_issue: {report(argv[1], os.environ)}")
    except (RuntimeError, OSError, subprocess.TimeoutExpired, ValueError, KeyError) as e:
        print(f"night_issue: the failed run could not be reported: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
