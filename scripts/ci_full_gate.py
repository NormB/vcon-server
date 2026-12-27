#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The release gate: a tag is released only from a commit whose tree passed
CI, and never while a nightly check of main is red.

release.yml's version job runs both commands before any build.

    ci_full_gate.py wait REPO SHA TAG [--max-wait SECONDS] [--poll SECONDS]

reads the check runs on SHA that the GitHub Actions app reported (another
app's check does not count) and judges the verdict of ci-full.yml, which has
one of three names (scripts/ci_success.py, FULL_NAMES):

  `CI full success`                                 every tier ran there
  `CI full proven by PR #N, head <sha>`             none ran there
  `CI tiers 1 and 2 proven by PR #N, head <sha>, tier 3 left to the night`
                                                    none ran there

A name is a claim, so for the last two the proof is made again, by the rule
of scripts/proven_tree.py, and must give the same pull request, head and
tiers. The last is enough for the tag of a patch release alone: a release
X.Y.0 (ci_success.TIER3_ENDING) needs tier 3 on its own tree. `verdict`
then says:

  pass  one of them completed with success: go on.
  wait  none has, and one is still queued or running, or none is there yet
        (the tag can be pushed before main's CI full run of the commit has
        started), or the proof cannot be made: read again after --poll
        seconds, for at most --max-wait seconds in all (default 7200: a CI
        full run takes about an hour when GitHub's runners are busy), then
        exit 1.
  fail  every one of them completed, none with success or none with what the
        tag needs: exit 1 at once.

    ci_full_gate.py nights REPO SHA

judges each workflow of NIGHTS, and ci-full.yml's nights when tier 3 did not
pass on SHA's tree. These checks are too slow for each change, so they run
every night, by hand, and on a pull request that changes the code they check
(website/content/docs/development.md, "What runs when"). It refuses while

  - the newest run on SHA itself, or on the head of the pull request merged
    as SHA, has not succeeded: it is red, cancelled or still running. A
    night of main from before the merge says nothing of SHA's tree, so it
    does not clear this;
  - the newest finished run on main is not a success (one that its time
    limit cancelled counts as red), or is older than MAX_AGE_DAYS (GitHub
    stops the schedules of a quiet repository). A later success on the head
    that proved SHA clears it, since it ran on SHA's tree, but for a pull
    request's run of a workflow of SHORT_ON_PR. Of ci-full.yml only nights
    and runs by hand count, on main and on the head.

Every refusal names what to run. A spent API budget is waited for by
scripts/gh_rate_limit.py's rule; any other failed read is retried at the
next poll, and is a refusal in the end.

Tests: scripts/test_ci_full_gate.py.
"""

from __future__ import annotations

import argparse
import datetime
import importlib.util
import pathlib
import re
import sys
import time

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("proven_tree", pathlib.Path(__file__).resolve().parent / "proven_tree.py")
proven_tree = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(proven_tree)
_spec = importlib.util.spec_from_file_location("ci_success", pathlib.Path(__file__).resolve().parent / "ci_success.py")
ci_success = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ci_success)

CHECK = "CI full success"
APP = "github-actions"
BY = r"(PR #\d+, head [0-9a-f]{40})"
# The two other names, with the tiers each says were proven.
PROVEN_NAMES = ((re.compile(rf"CI full proven by {BY}"), "full"), (re.compile(rf"CI tiers 1 and 2 proven by {BY}, tier 3 left to the night"), "tiers"))
DEFAULT_MAX_WAIT = 7200
DEFAULT_POLL = 60
NIGHTS = ("sanitizers.yml", "kani.yml", "clusterfuzzlite.yml")
NIGHT_EVENTS = ("schedule", "workflow_dispatch", "push")
# Tier 3's nights. Its run of a push to main may have run nothing, so only
# the two others say how tier 3 is.
TIER3_NIGHT = "ci-full.yml"
TIER3_EVENTS = ("schedule", "workflow_dispatch")
# A pull request's run of these checks less than a night's: there each fuzz
# target runs for a minute, at night all of them for an hour.
SHORT_ON_PR = frozenset({"clusterfuzzlite.yml"})
# All of these run every night. When GitHub leaves nights out, the refusal
# names the command that runs one now.
MAX_AGE_DAYS = 2


def claim(name: str) -> tuple[str, str] | None:
    """What a check's name says of ci-full.yml's verdict: (tiers proven, by
    whom), both empty for CHECK; None for another check."""
    if name == CHECK:
        return "", ""
    for pattern, level in PROVEN_NAMES:
        if found := pattern.fullmatch(name):
            return level, found.group(1)
    return None


def needs_tier_3(tag: str) -> bool:
    """Whether the release of `tag` needs tier 3 on its own tree: vX.Y.0."""
    return tag.partition("-")[0].endswith(ci_success.TIER3_ENDING)


def verdict(check_runs, prove, tier_3: bool) -> tuple[str, str]:
    """("pass" | "wait" | "fail", why) for the check runs of one commit;
    `prove()` makes the proof of the commit again, and `tier_3` says that
    tiers 1 and 2 alone are not enough."""
    ours = [c for c in check_runs if claim(c.get("name") or "") and (c.get("app") or {}).get("slug") == APP]
    done = [c for c in ours if c.get("status") == "completed"]
    doubt = short = None
    for c in (c for c in done if c.get("conclusion") == "success"):
        level, by = claim(c["name"])
        where = c.get("html_url") or c.get("id")
        if not level:
            return "pass", f"{CHECK} passed ({where})"
        proof = prove()
        if proof.by == by and proof.level in ("full", level):
            if proof.level == "full" or not tier_3:
                return "pass", f"'{c['name']}' passed and the proof holds ({where})"
            short = f"tier 3 did not run on the tree, which a release X.Y.0 needs ({where})"
            continue
        doubt = f"'{c['name']}' passed, but the proof does not hold: {proof.why or proof.by}"
    if doubt:
        return "wait", doubt
    if not ours:
        return "wait", f"no {CHECK} check on the commit yet"
    if len(done) < len(ours):
        return "wait", f"{CHECK} is {next(c for c in ours if c.get('status') != 'completed').get('status')}"
    if short:
        return "fail", short
    newest = max(done, key=lambda c: (c.get("completed_at") or "", c.get("id") or 0))
    return "fail", f"{CHECK} ended {newest.get('conclusion')} ({newest.get('html_url') or newest.get('id')})"


def check_verdict(github, sha: str, tier_3: bool) -> tuple[str, str]:
    """`verdict` for `sha` as GitHub gives its check runs now."""
    return verdict(github.pages(f"commits/{sha}/check-runs", "check_runs", filter="all"), lambda: proven_tree.prove(github, sha), tier_3)


def wait(github, sha: str, tag: str, max_wait: int, poll: int, clock=time.monotonic, sleep=time.sleep, out=sys.stdout, err=sys.stderr) -> int:
    """0 once CI full's verdict on `sha` allows `tag`; 1 when it refuses it,
    or did not come within `max_wait` seconds."""
    start = clock()
    while True:
        try:
            state, why = check_verdict(github, sha, needs_tier_3(tag))
        except (proven_tree.Unreadable, KeyError, TypeError) as e:
            state, why = "wait", f"{CHECK} could not be read: {e}"
        if state == "pass":
            print(f"ci_full_gate: ok: {why} on {sha}", file=out)
            return 0
        if state == "fail":
            print(
                f"ci_full_gate: refused: {why} on {sha}. Re-run its failed jobs (gh run rerun --failed <run>), or on main's tip "
                "run every tier (gh workflow run ci-full.yml --ref main), and tag again.",
                file=err,
            )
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


def order(run) -> tuple[str, int]:
    """Later runs, and later attempts of a run, compare greater."""
    return run.get("run_started_at") or run["created_at"], run["id"]


def night_problem(workflow: str, sha: str, on_main, on_head, proven_head, now: datetime.datetime) -> str | None:
    """Why the runs of `workflow` refuse a tag on `sha`, or None. `on_main`
    are its runs of main, `on_head` those on the head of the
    pull request merged as `sha`, and `proven_head()` that head when it
    proved the tree of `sha`, else ""."""
    events = TIER3_EVENTS if workflow == TIER3_NIGHT else NIGHT_EVENTS
    ours = [r for r in on_main if r["event"] in events]
    judged = [r for r in ours if r["status"] == "completed"]
    if workflow == TIER3_NIGHT:
        # After a fast-forward merge main's push run is one of the head's.
        on_head = [r for r in on_head if r["event"] in events]
    # A short run's success clears nothing, a longer run's failure included.
    clears = lambda r: r["conclusion"] == "success" and not (workflow in SHORT_ON_PR and r["event"] == "pull_request")
    here = [r for r in ours if r["head_sha"] == sha] + [r for r in on_head if clears(r) or r["conclusion"] != "success"]
    if here:
        last = max(here, key=order)
        if last["conclusion"] != "success":
            return f"{workflow}'s newest run on the tagged tree {'ended ' + last['conclusion'] if last['conclusion'] else 'is ' + last['status']} ({last['html_url']})"
    if not judged:
        return f"{workflow} has no finished run on main"
    newest = max(judged, key=order)
    age = now - datetime.datetime.fromisoformat(order(newest)[0].replace("Z", "+00:00"))
    if newest["conclusion"] == "success":
        if age <= datetime.timedelta(days=MAX_AGE_DAYS):
            return None
        problem = f"{workflow} last ran on main {age.days} days ago"
    else:
        problem = f"{workflow}'s newest run on main ended {newest['conclusion']} ({newest['html_url']})"
    later = [r for r in on_head if clears(r) and order(r) > order(newest)]
    if later and proven_head() in {r["head_sha"] for r in later}:
        return None
    return problem


def nights(github, sha: str, now=None, out=sys.stdout, err=sys.stderr) -> int:
    """0 when each workflow of NIGHTS allows a tag on `sha`, and tier 3
    passed on its tree or is green at night."""
    now = now or datetime.datetime.now(datetime.timezone.utc)
    problems = []

    def runs(workflow, **query):
        # The newest hundred, which is more than a week of nights.
        where = "&".join(f"{k}={v}" for k, v in query.items())
        return github.gh(f"repos/{github.repo}/actions/workflows/{workflow}/runs?per_page=100&{where}")["workflow_runs"]

    try:
        # Of any merged pull request, also a fork's or one that proves
        # nothing: a red run there is a red run of what was merged.
        heads = [p["headRefOid"] for p in proven_tree.merges(github.commit(sha))]
        judged = NIGHTS if check_verdict(github, sha, True)[0] == "pass" else (*NIGHTS, TIER3_NIGHT)
    except (proven_tree.Unreadable, KeyError, TypeError) as e:
        print(f"ci_full_gate: refused: the checks of {sha} or of the pull request merged as it could not be read: {e}", file=err)
        return 1
    for workflow in judged:
        try:
            on_head = [r for head in heads for r in runs(workflow, head_sha=head) if r["head_sha"] == head]
            problem = night_problem(workflow, sha, runs(workflow, branch="main"), on_head, lambda: proven_tree.prove(github, sha).head, now)
        except (proven_tree.Unreadable, KeyError, TypeError, ValueError) as e:
            problem = f"{workflow}'s runs could not be read: {e}"
        if problem:
            problems.append(problem)
            print(f"ci_full_gate: refused: {problem}. Do not wait for the night: gh workflow run {workflow} --ref main, and when it has passed run this job again", file=err)
    if problems:
        return 1
    print(f"ci_full_gate: ok: no nightly check is red ({', '.join(judged)})", file=out)
    return 0


def main(argv, github=proven_tree.GitHub, clock=time.monotonic, sleep=time.sleep, out=sys.stdout, err=sys.stderr) -> int:
    parser = argparse.ArgumentParser(prog="ci_full_gate.py")
    sub = parser.add_subparsers(dest="command", required=True)
    w, n = sub.add_parser("wait"), sub.add_parser("nights")
    for p in (w, n):
        p.add_argument("repo")
        p.add_argument("sha")
    w.add_argument("tag")
    w.add_argument("--max-wait", type=int, default=DEFAULT_MAX_WAIT)
    w.add_argument("--poll", type=int, default=DEFAULT_POLL)
    try:
        args = parser.parse_args(argv[1:])
    except SystemExit as e:
        return 2 if e.code else 0
    if args.command == "nights":
        return nights(github(args.repo), args.sha, out=out, err=err)
    if args.max_wait < 0 or args.poll < 1:
        print("ci_full_gate: --max-wait must be 0 or more and --poll 1 or more", file=err)
        return 2
    return wait(github(args.repo), args.sha, args.tag, args.max_wait, args.poll, clock=clock, sleep=sleep, out=out, err=err)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
