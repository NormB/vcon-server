#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Finds the run of release.yml that built, compared, tried and attested the
files of a release when its commit landed on main, so that the tag's run
publishes those instead of building them again.

    release_run.py REPO SHA ARTIFACT [--max-wait SECONDS] [--poll SECONDS]
                   [--github-output FILE]

writes `run`: the newest run of release.yml for the push of SHA to main, when
it ended with success, each job of PROVING passed in its latest attempt, and it
still holds ARTIFACT, the files of the release. The artifacts are those of all
attempts and the success is the last one's, so a run that failed and was run
again when it had nothing left to do is green and holds what an earlier attempt
did not find good. A run still going is waited for. `run` is empty for anything else, also for an
answer that cannot be read: the tag's run then builds the files itself. Exits
0. It says only where the files are; release.yml's job `sign` verifies the
attestation of each before anything is published.

Tests: scripts/test_release_run.py.
"""

from __future__ import annotations

import argparse
import importlib.util
import pathlib
import sys
import time

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("proven_tree", pathlib.Path(__file__).resolve().parent / "proven_tree.py")
proven_tree = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(proven_tree)


# The jobs of release.yml that compare the two builds, try them and attest them.
PROVING = (
    "both builds identical",
    "run on each distribution (x86_64-unknown-linux-gnu)",
    "run on each distribution (aarch64-unknown-linux-gnu)",
    "run the container image (amd64)",
    "run the container image (arm64)",
    "SBOM, checksums and attestations",
)


def find(github, sha: str, artifact: str, max_wait: int, poll: int, clock=time.monotonic, sleep=time.sleep, out=sys.stdout) -> int | None:
    """The run of main whose files a tag on `sha` can publish, or None."""
    start = clock()
    while True:
        try:
            runs = github.pages("actions/workflows/release.yml/runs", "workflow_runs", head_sha=sha, event="push", branch="main")
            ours = [r for r in runs if (r["head_sha"], r["event"], r["head_branch"]) == (sha, "push", "main")]
            if not ours:
                why = f"release.yml has no run of {sha} on main"
                break
            run = max(ours, key=lambda r: r["id"])
            if run["status"] == "completed":
                if run["conclusion"] != "success":
                    why = f"main's run {run['id']} ended {run['conclusion']}"
                    break
                passed = {j["name"] for j in github.pages(f"actions/runs/{run['id']}/jobs", "jobs", filter="latest") if j["conclusion"] == "success"}
                if lacking := [name for name in PROVING if name not in passed]:
                    why = f"in the latest attempt of main's run {run['id']} these did not pass: {', '.join(lacking)}"
                    break
                kept = {a["name"] for a in github.pages(f"actions/runs/{run['id']}/artifacts", "artifacts") if not a["expired"]}
                if artifact not in kept:
                    why = f"main's run {run['id']} no longer holds, or never had, {artifact}"
                    break
                print(f"release_run: the files of {sha} are those of main's run {run['id']}: {run.get('html_url')}", file=out)
                return run["id"]
            why = f"main's run {run['id']} is {run['status']}"
        except (proven_tree.Unreadable, KeyError, TypeError) as e:
            why = f"main's runs could not be read: {e}"
        left = max_wait - (clock() - start)
        if left <= 0:
            break
        print(f"release_run: waiting: {why}", file=out, flush=True)
        sleep(min(poll, left))
    print(f"::notice title=Release::This run builds the files itself: {why}.", file=out)
    return None


def main(argv, github=proven_tree.GitHub, out=sys.stdout) -> int:
    parser = argparse.ArgumentParser(prog="release_run.py")
    for name in ("repo", "sha", "artifact"):
        parser.add_argument(name)
    parser.add_argument("--max-wait", type=int, default=2400)
    parser.add_argument("--poll", type=int, default=20)
    parser.add_argument("--github-output", default="")
    try:
        args = parser.parse_args(argv[1:])
    except SystemExit as e:
        return 2 if e.code else 0
    run = find(github(args.repo), args.sha, args.artifact, args.max_wait, args.poll, out=out)
    proven_tree.write_output(args.github_output, run=run or "")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
