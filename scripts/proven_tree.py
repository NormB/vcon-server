#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Whether the checks of a push to main have already passed on its tree, in
the pull request it merged. Then they do not run a second time.

THE RULE (`judge`, the one place). A commit of main is proven when GitHub
says all of this:

1. It is the merge or the squash of exactly one pull request into main, from
   a branch of this repository, and its first parent is the commit main was
   at before the push.
2. Its git tree is the tree of the pull request's head, by its id.
3. The checks ran on that tree. A pull request's checks run on its head
   merged into the base, so the head must hold the first parent: then it
   held each earlier commit of main too, and the merge was the head's own
   tree whenever the checks ran. The pull request never had another base.
4. The newest run of each check the main branch's ruleset requires is a
   success on the head, by the app the ruleset names.
5. The newest run of every other job of GitHub Actions on the head has ended
   and is not red, but for the checks of ADVISORY.
6. `CI extended success` passed there: tiers 1 and 2 are proven ("tiers").
   When `CI full success` passed too, all three are ("full"), which the
   pull request of a release X.Y.0 runs.

Anything else proves nothing: another tree, a direct push, a check that is
missing, skipped, red or still running, an answer that cannot be read. Then
every job runs. Nothing is skipped on a doubt. Tier 3 that is not proven is
left to the night (scripts/ci_success.py).

    proven_tree.py round REPO SHA --before SHA [--github-output FILE]
        for the first job of a push. Writes `proven` (full, tiers or
        empty), `pr`, `head` and `by` ("PR #N, head <sha>"), and says why.
        Exits 0 also when nothing is proven.
    proven_tree.py artifacts REPO SHA RUN [--github-output FILE]
        writes `run`, the run that holds the test output and the coverage
        summary of the tree of SHA: RUN itself, the CI full run of SHA, or
        the CI run of the pull request that proved it. Exits 1 with neither.

Tests: scripts/test_proven_tree.py.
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
from typing import NamedTuple

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("gh_rate_limit", pathlib.Path(__file__).resolve().parent / "gh_rate_limit.py")
gh_rate_limit = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(gh_rate_limit)

ACTIONS = "github-actions"
EXTENDED = "CI extended success"
FULL = "CI full success"
# Red on purpose on a pull request that changes the contract
# (.github/workflows/contract.yml); no job of main repeats it.
ADVISORY = frozenset({"Contract"})
ENDED_WELL = ("success", "skipped", "neutral")
# What pages.yml takes from a run (ci.yml keeps both).
ARTIFACTS = frozenset({"suite-output", "coverage-summary"})
# GitHub may name the pull request of a new commit some seconds late.
LOOKS = 6
PAUSE = 10

QUERY = """
query($owner: String!, $name: String!, $sha: GitObjectID!) {
  repository(owner: $owner, name: $name) {
    object(oid: $sha) { ... on Commit {
      oid
      tree { oid }
      parents(first: 3) { nodes { oid } }
      associatedPullRequests(first: 20) { totalCount nodes {
        number merged baseRefName headRefOid isCrossRepository
        mergeCommit { oid }
        commits(last: 1) { nodes { commit { oid tree { oid } } } }
        timelineItems(first: 1, itemTypes: [BASE_REF_CHANGED_EVENT, BASE_REF_FORCE_PUSHED_EVENT]) { filteredCount nodes { __typename } }
      } }
    } }
  }
}
"""


class Unreadable(Exception):
    """An answer of GitHub that could not be had or read."""


class Proof(NamedTuple):
    """What the pull request `pr` proved at `head`: "full", "tiers", or ""
    with the reason in `why`."""

    level: str
    pr: int | None
    head: str
    why: str

    @property
    def by(self) -> str:
        return f"PR #{self.pr}, head {self.head}" if self.level else ""


def nothing(why: str) -> Proof:
    return Proof("", None, "", why)


def merges(commit):
    """The pull requests GitHub names whose merge into main is `commit`."""
    pulls = commit["associatedPullRequests"]
    if pulls["totalCount"] > len(pulls["nodes"]):
        raise Unreadable("more pull requests name the commit than were read")
    return [p for p in pulls["nodes"] if p["merged"] is True and p["baseRefName"] == "main" and (p["mergeCommit"] or {}).get("oid") == commit["oid"]]


def merged_pull(commit, before: str | None):
    """(the pull request whose merge `commit` is, None), or (None, why it is
    none): points 1 and 2 of the rule, and that the base never changed."""
    parents = [p["oid"] for p in commit["parents"]["nodes"]]
    if not parents or (before and parents[0] != before):
        return None, "the push holds more than the merge of one pull request"
    ours = merges(commit)
    if len(ours) != 1:
        return None, "the commit is not the merge of one pull request into main"
    pull = ours[0]
    named = f"PR #{pull['number']}"
    if pull["isCrossRepository"] is not False:
        return None, f"{named} comes from a fork, whose checks are fewer"
    # totalCount would count the events of every type.
    if pull["timelineItems"]["filteredCount"] != 0 or pull["timelineItems"]["nodes"] != []:
        return None, f"the base of {named} was changed, so its checks may have run on another tree"
    last = pull["commits"]["nodes"][0]["commit"]
    if last["oid"] != pull["headRefOid"]:
        return None, f"the head of {named} is not its last commit"
    if len(parents) > 2 or (len(parents) == 2 and parents[1] != pull["headRefOid"]):
        return None, f"the commit merges something else than the head of {named}"
    if last["tree"]["oid"] != commit["tree"]["oid"]:
        return None, f"the tree is not the one of {named}'s head {pull['headRefOid']}"
    return pull, None


def newest(check_runs):
    """The newest run of each check, by (app id, app slug, name)."""
    found = {}
    for run in check_runs:
        app = run.get("app") or {}
        key = (app.get("id"), app.get("slug"), run["name"])
        if key not in found or run["id"] > found[key]["id"]:
            found[key] = run
    return found


def state(run) -> str:
    return run.get("conclusion") or run.get("status") or "unknown"


def judged_checks(required, check_runs) -> tuple[str, str]:
    """("full" | "tiers" | "", why) for the checks of a head: points 4 to 6
    of the rule. `required` holds the (name, app id) pairs of the ruleset."""
    runs = newest(check_runs)
    if not required:
        return "", "the ruleset of main requires no check"
    for name, app in required:
        named = [r for (i, _, n), r in runs.items() if n == name and (app is None or i == app)]
        if len(named) != 1:
            return "", f"the required check '{name}' has {len(named)} results"
        if state(named[0]) != "success":
            return "", f"the required check '{name}' is {state(named[0])}"
    ours = {n: r for (_, slug, n), r in runs.items() if slug == ACTIONS}
    for name, run in sorted(ours.items()):
        if name not in ADVISORY and not (run.get("status") == "completed" and run.get("conclusion") in ENDED_WELL):
            return "", f"the job '{name}' is {state(run)}"
    passed = lambda name: name in ours and state(ours[name]) == "success"
    if not passed(EXTENDED):
        return "", f"'{EXTENDED}' did not pass"
    if passed(FULL):
        return "full", f"every tier passed ('{FULL}')"
    return "tiers", f"tiers 1 and 2 passed; '{FULL}' did not run"


def judge(commit, before, compare, required, check_runs) -> Proof:
    """THE RULE. `compare(base, head)`, `required()` and `check_runs(head)`
    read what the points after the first two need."""
    if not commit or not commit.get("oid"):
        return nothing("GitHub does not know the commit")
    pull, why = merged_pull(commit, before)
    if pull is None:
        return nothing(why)
    head, named = pull["headRefOid"], f"PR #{pull['number']}"
    held = compare(commit["parents"]["nodes"][0]["oid"], head)
    if held["behind_by"] != 0 or held["status"] not in ("ahead", "identical"):
        return nothing(f"{named}'s head did not hold main's commit before it, so its checks ran on another tree")
    level, why = judged_checks(required(), check_runs(head))
    if not level:
        return nothing(f"{named}, head {head}: {why}")
    return Proof(level, pull["number"], head, why)


class GitHub:
    """The reads the rule needs, through gh."""

    def __init__(self, repo, run=subprocess.run, clock=time.time, sleep=time.sleep, err=sys.stderr):
        self.repo, self.run, self.clock, self.sleep, self.err = repo, run, clock, sleep, err

    def gh(self, *args):
        try:
            done = gh_rate_limit.run_gh(
                ["gh", "api", *args], run=self.run, clock=self.clock, sleep=self.sleep, err=self.err, capture_output=True, text=True, timeout=60
            )
        except (OSError, subprocess.TimeoutExpired) as e:
            raise Unreadable(str(e)) from e
        if done.returncode != 0:
            raise Unreadable((done.stderr or "").strip() or f"gh exited {done.returncode}")
        try:
            return json.loads(done.stdout)
        except ValueError as e:
            raise Unreadable("the answer is not JSON") from e

    def commit(self, sha):
        owner, _, name = self.repo.partition("/")
        answer = self.gh("graphql", "-f", f"query={QUERY}", "-f", f"owner={owner}", "-f", f"name={name}", "-f", f"sha={sha}")
        if answer.get("errors"):
            raise Unreadable(str(answer["errors"][0].get("message")))
        return answer["data"]["repository"]["object"]

    def compare(self, base, head):
        return self.gh(f"repos/{self.repo}/compare/{base}...{head}?per_page=1")

    def required(self):
        rules = self.gh(f"repos/{self.repo}/rules/branches/main?per_page=100")
        return [
            (c["context"], c.get("integration_id"))
            for rule in rules
            if rule["type"] == "required_status_checks"
            for c in rule["parameters"]["required_status_checks"]
        ]

    def pages(self, path, key, **query):
        """Every item of a paged list; Unreadable when some are missing."""
        found, page = [], 1
        while True:
            answer = self.gh(f"repos/{self.repo}/{path}?{urllib.parse.urlencode({**query, 'per_page': 100, 'page': page})}")
            found += answer[key]
            if len(found) >= answer["total_count"]:
                return found
            if not answer[key]:
                raise Unreadable(f"{path} gave {len(found)} of {answer['total_count']}")
            page += 1

    def check_runs(self, sha):
        return self.pages(f"commits/{sha}/check-runs", "check_runs", filter="latest")


def prove(github, sha: str, before: str | None = None) -> Proof:
    """The proof of `sha`. An answer that cannot be read proves nothing."""
    try:
        proof = nothing("")
        for look in range(LOOKS):
            commit = github.commit(sha)
            if commit and not commit["associatedPullRequests"]["nodes"] and look + 1 < LOOKS:
                github.sleep(PAUSE)
                continue
            proof = judge(commit, before, github.compare, github.required, github.check_runs)
            break
        return proof
    except Unreadable as e:
        return nothing(f"GitHub could not be read: {e}")
    except (KeyError, TypeError, IndexError, AttributeError) as e:
        return nothing(f"an answer of GitHub has another form: {type(e).__name__} {e}")


def write_output(path, **values):
    if path:
        with open(path, "a", encoding="utf-8") as f:
            f.writelines(f"{k}={v}\n" for k, v in values.items())


def round_(github, sha, before, output, out) -> int:
    proof = prove(github, sha, before)
    write_output(output, proven=proof.level, pr=proof.pr or "", head=proof.head, by=proof.by)
    if proof.level:
        print(f"::notice title=Proven by {proof.by}::The tree of {sha} is the one the pull request's checks passed on: {proof.why}.", file=out)
    else:
        print(f"proven_tree: nothing is proven, so everything runs: {proof.why}", file=out)
    return 0


def artifacts(github, sha, run_id, output, out, err) -> int:
    def holds(run):
        named = {a["name"] for a in github.pages(f"actions/runs/{run}/artifacts", "artifacts") if not a["expired"]}
        return ARTIFACTS <= named

    try:
        found = run_id if holds(run_id) else None
        if found is None:
            proof = prove(github, sha)
            if not proof.level:
                print(f"proven_tree: run {run_id} holds no {' and '.join(sorted(ARTIFACTS))}, and no pull request proves {sha}: {proof.why}", file=err)
                return 1
            runs = github.pages("actions/workflows/ci.yml/runs", "workflow_runs", head_sha=proof.head, event="pull_request", status="success")
            for run in sorted(runs, key=lambda r: r["id"], reverse=True):
                if run["head_sha"] == proof.head and run["conclusion"] == "success" and holds(run["id"]):
                    found = run["id"]
                    break
            if found is None:
                print(f"proven_tree: no CI run of {proof.by} holds {' and '.join(sorted(ARTIFACTS))}", file=err)
                return 1
            print(f"proven_tree: the numbers of {sha} are of CI's run {found}, {proof.by}", file=out)
    except (Unreadable, KeyError, TypeError) as e:
        print(f"proven_tree: the artifacts of {sha} cannot be read: {e}", file=err)
        return 1
    write_output(output, run=found)
    return 0


def main(argv, github=GitHub, out=sys.stdout, err=sys.stderr) -> int:
    parser = argparse.ArgumentParser(prog="proven_tree.py")
    sub = parser.add_subparsers(dest="command", required=True)
    r = sub.add_parser("round")
    a = sub.add_parser("artifacts")
    for p in (r, a):
        p.add_argument("repo")
        p.add_argument("sha")
        p.add_argument("--github-output", default="")
    r.add_argument("--before", required=True)
    a.add_argument("run")
    try:
        args = parser.parse_args(argv[1:])
    except SystemExit as e:
        return 2 if e.code else 0
    if args.command == "round":
        return round_(github(args.repo), args.sha, args.before, args.github_output, out)
    return artifacts(github(args.repo), args.sha, args.run, args.github_output, out, err)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
