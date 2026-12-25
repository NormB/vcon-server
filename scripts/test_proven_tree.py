#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests of scripts/proven_tree.py: a push to main is proven by its pull
request only when every point of the rule holds, and everything runs when
one does not or cannot be read. GitHub is a stand-in; no test asks it.

Run with: python3 -I scripts/test_proven_tree.py
"""

import copy
import importlib.util
import io
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("proven_tree", HERE / "proven_tree.py")
pt = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(pt)

MERGE, BEFORE, HEAD, TREE = "a" * 40, "b" * 40, "c" * 40, "d" * 40
GHA, SCANNING = 15368, 57789
REQUIRED = [("CI success", GHA), ("DCO", GHA), ("CodeQL", SCANNING)]


def commit(**changes):
    c = {
        "oid": MERGE,
        "tree": {"oid": TREE},
        "parents": {"nodes": [{"oid": BEFORE}]},
        "associatedPullRequests": {"totalCount": 1, "nodes": [{
            "number": 7, "merged": True, "baseRefName": "main", "headRefOid": HEAD, "isCrossRepository": False,
            "mergeCommit": {"oid": MERGE},
            "commits": {"nodes": [{"commit": {"oid": HEAD, "tree": {"oid": TREE}}}]},
            "timelineItems": {"filteredCount": 0, "nodes": []},
        }]},
    }
    c.update(changes)
    return c


def pull(c):
    return c["associatedPullRequests"]["nodes"][0]


def check(name, conclusion="success", status="completed", app=GHA, id=1):
    return {"id": id, "name": name, "status": status, "conclusion": conclusion, "app": {"id": app, "slug": "github-actions" if app == GHA else "other"}}


def green(*more):
    return [check("CI success"), check("CI extended success"), check("DCO"), check("CodeQL", app=SCANNING), check("scale", "skipped"), *more]


class FakeGitHub:
    """GitHub's answers, from memory; a value that is an exception is raised."""

    def __init__(self, commit_=None, checks=None, required=REQUIRED, compare_=None, lists=None):
        self.c = commit_ if commit_ is not None else commit()
        self.checks = green() if checks is None else checks
        self.r, self.cmp = required, compare_ or {"status": "ahead", "behind_by": 0}
        self.lists, self.slept, self.asked = lists or {}, [], []

    @staticmethod
    def give(value):
        if isinstance(value, Exception):
            raise value
        return value

    def commit(self, sha):
        self.asked.append(sha)
        c = self.c.pop(0) if isinstance(self.c, list) and len(self.c) > 1 else self.c
        return self.give(c[0] if isinstance(c, list) else c)

    def compare(self, base, head):
        assert (base, head) == (BEFORE, HEAD), (base, head)
        return self.give(self.cmp)

    def required(self):
        return self.give(self.r)

    def check_runs(self, sha):
        assert sha == HEAD, sha
        return self.give(self.checks)

    def sleep(self, seconds):
        self.slept.append(seconds)

    def pages(self, path, key, **query):
        return self.give(self.lists[path])


class TheRule(unittest.TestCase):
    def proof(self, before=BEFORE, **kw):
        return pt.prove(FakeGitHub(**kw), MERGE, before)

    def refused(self, why, **kw):
        proof = self.proof(**kw)
        self.assertEqual((proof.level, proof.by, proof.head), ("", "", ""), proof.why)
        self.assertIn(why, proof.why)

    def test_the_two_first_tiers_are_proven_by_a_green_head_of_the_same_tree(self):
        proof = self.proof()
        self.assertEqual((proof.level, proof.pr, proof.head), ("tiers", 7, HEAD))
        self.assertEqual(proof.by, f"PR #7, head {HEAD}")

    def test_a_full_run_on_the_head_proves_every_tier(self):
        self.assertEqual(self.proof(checks=green(check("CI full success"))).level, "full")

    def test_a_full_success_another_app_reports_is_no_full_run(self):
        self.assertEqual(self.proof(checks=green(check("CI full success", app=99))).level, "tiers")

    def test_a_merge_commit_of_the_head_counts_as_a_squash_does(self):
        self.assertEqual(self.proof(commit_=commit(parents={"nodes": [{"oid": BEFORE}, {"oid": HEAD}]})).level, "tiers")

    def test_a_merge_of_anything_else_proves_nothing(self):
        for parents in ([BEFORE, "e" * 40], [BEFORE, HEAD, "e" * 40]):
            self.refused("merges something else", commit_=commit(parents={"nodes": [{"oid": p} for p in parents]}))

    def test_a_push_of_more_than_the_merge_proves_nothing(self):
        self.refused("more than the merge", before="e" * 40)
        self.refused("more than the merge", commit_=commit(parents={"nodes": []}))

    def test_a_direct_push_proves_nothing(self):
        self.refused("not the merge of one", commit_=commit(associatedPullRequests={"totalCount": 0, "nodes": []}))

    def test_a_pull_request_that_is_not_the_merge_of_the_commit_proves_nothing(self):
        for key, value in (("merged", False), ("baseRefName", "release/1"), ("mergeCommit", {"oid": "e" * 40}), ("mergeCommit", None)):
            c = commit()
            pull(c)[key] = value
            self.refused("not the merge of one", commit_=c)

    def test_two_pull_requests_of_one_merge_or_an_unread_one_prove_nothing(self):
        c = commit()
        c["associatedPullRequests"] = {"totalCount": 2, "nodes": [pull(commit()), pull(commit())]}
        self.refused("not the merge of one", commit_=c)
        c = commit()
        c["associatedPullRequests"]["totalCount"] = 21
        self.refused("than were read", commit_=c)

    def test_a_fork_proves_nothing(self):
        c = commit()
        pull(c)["isCrossRepository"] = True
        self.refused("fork", commit_=c)

    def test_another_tree_proves_nothing(self):
        self.refused("the tree is not the one", commit_=commit(tree={"oid": "e" * 40}))

    def test_a_head_that_is_not_the_last_commit_proves_nothing(self):
        c = commit()
        pull(c)["commits"]["nodes"][0]["commit"]["oid"] = "e" * 40
        self.refused("not its last commit", commit_=c)

    def test_a_pull_request_that_had_another_base_proves_nothing(self):
        for events in ({"filteredCount": 1, "nodes": [{"__typename": "BaseRefChangedEvent"}]}, {"filteredCount": 0, "nodes": [{}]}, {"filteredCount": 1, "nodes": []}):
            c = commit()
            pull(c)["timelineItems"] = events
            self.refused("base of PR #7 was changed", commit_=c)

    def test_a_head_that_lacks_mains_last_commit_proves_nothing(self):
        for answer in ({"status": "diverged", "behind_by": 1}, {"status": "behind", "behind_by": 0}, {"status": "ahead", "behind_by": 2}):
            self.refused("did not hold main's commit", compare_=answer)

    def test_a_required_check_that_is_missing_or_not_green_proves_nothing(self):
        self.refused("'DCO' has 0 results", checks=[c for c in green() if c["name"] != "DCO"])
        for state in ("failure", "skipped", "neutral", "cancelled", "timed_out"):
            self.refused(f"'DCO' is {state}", checks=[c for c in green() if c["name"] != "DCO"] + [check("DCO", state)])
        self.refused("'DCO' is in_progress", checks=[c for c in green() if c["name"] != "DCO"] + [check("DCO", None, "in_progress")])

    def test_a_required_check_of_another_app_does_not_count(self):
        self.refused("'CodeQL' has 0 results", checks=[c for c in green() if c["name"] != "CodeQL"] + [check("CodeQL")])

    def test_a_ruleset_that_requires_nothing_proves_nothing(self):
        self.refused("requires no check", required=[])

    def test_a_red_or_unfinished_job_that_is_not_required_proves_nothing(self):
        self.refused("'AddressSanitizer' is failure", checks=green(check("AddressSanitizer", "failure")))
        self.refused("'AddressSanitizer' is queued", checks=green(check("AddressSanitizer", None, "queued")))
        self.refused("'AddressSanitizer' is cancelled", checks=green(check("AddressSanitizer", "cancelled")))

    def test_the_advisory_contract_check_may_be_red(self):
        self.assertEqual(self.proof(checks=green(check("Contract", "failure"))).level, "tiers")

    def test_the_second_tier_must_have_run(self):
        for state in ("skipped", "failure"):
            checks = [c for c in green() if c["name"] != "CI extended success"] + [check("CI extended success", state)]
            self.refused("CI extended success", checks=checks)

    def test_the_newest_run_of_a_check_counts(self):
        self.assertEqual(self.proof(checks=green(check("DCO", "failure", id=0))).level, "tiers")
        self.refused("'DCO' is failure", checks=green(check("DCO", "failure", id=2)))

    def test_an_unreadable_answer_proves_nothing(self):
        for part in ("commit_", "checks", "required", "compare_"):
            self.refused("could not be read: HTTP 502", **{part: pt.Unreadable("HTTP 502")})

    def test_an_answer_of_another_form_proves_nothing(self):
        for part, value in (("commit_", {"oid": MERGE}), ("checks", [{}]), ("required", [1]), ("compare_", {"x": 1})):
            proof = self.proof(**{part: value})
            self.assertEqual(proof.level, "", part)
            self.assertIn("another form", proof.why, part)

    def test_a_pull_request_named_late_is_waited_for(self):
        late = commit(associatedPullRequests={"totalCount": 0, "nodes": []})
        github = FakeGitHub(commit_=[late, late, commit()])
        self.assertEqual(pt.prove(github, MERGE, BEFORE).level, "tiers")
        self.assertEqual(github.slept, [pt.PAUSE] * 2)
        github = FakeGitHub(commit_=late)
        self.assertEqual(pt.prove(github, MERGE, BEFORE).level, "")
        self.assertEqual(len(github.asked), pt.LOOKS, "then it gives up")


class TheCommands(unittest.TestCase):
    def run_it(self, args, github):
        out, err = io.StringIO(), io.StringIO()
        with tempfile.TemporaryDirectory() as d:
            path = pathlib.Path(d, "output")
            path.touch()
            code = pt.main(["proven_tree.py", *args, "--github-output", str(path)], github=lambda repo: github, out=out, err=err)
            return code, dict(line.split("=", 1) for line in path.read_text().splitlines()), out.getvalue() + err.getvalue()

    def test_round_names_the_pull_request_that_proved_the_tree(self):
        code, output, said = self.run_it(["round", "o/r", MERGE, "--before", BEFORE], FakeGitHub())
        self.assertEqual((code, output), (0, {"proven": "tiers", "pr": "7", "head": HEAD, "by": f"PR #7, head {HEAD}"}))
        self.assertIn(f"::notice title=Proven by PR #7, head {HEAD}::", said)

    def test_round_leaves_every_output_empty_and_passes_when_nothing_is_proven(self):
        code, output, said = self.run_it(["round", "o/r", MERGE, "--before", BEFORE], FakeGitHub(checks=pt.Unreadable("HTTP 500")))
        self.assertEqual((code, output), (0, {"proven": "", "pr": "", "head": "", "by": ""}))
        self.assertIn("everything runs", said)

    BOTH = [{"name": n, "expired": False} for n in ("suite-output", "coverage-summary")]

    def runs(self, **own):
        return {
            "actions/runs/5/artifacts": own.get("own", []),
            "actions/workflows/ci.yml/runs": [{"id": 8, "head_sha": HEAD, "conclusion": "success"}, {"id": 9, "head_sha": HEAD, "conclusion": "success"}],
            "actions/runs/9/artifacts": own.get("newest", self.BOTH),
            "actions/runs/8/artifacts": self.BOTH,
        }

    def test_artifacts_of_a_round_that_ran_are_its_own(self):
        code, output, _ = self.run_it(["artifacts", "o/r", MERGE, "5"], FakeGitHub(lists=self.runs(own=self.BOTH), commit_=pt.Unreadable("not asked")))
        self.assertEqual((code, output), (0, {"run": "5"}))

    def test_artifacts_of_a_proven_round_are_the_pull_requests(self):
        code, output, said = self.run_it(["artifacts", "o/r", MERGE, "5"], FakeGitHub(lists=self.runs()))
        self.assertEqual((code, output), (0, {"run": "9"}), said)
        expired = [{**a, "expired": True} for a in self.BOTH]
        code, output, _ = self.run_it(["artifacts", "o/r", MERGE, "5"], FakeGitHub(lists=self.runs(newest=expired)))
        self.assertEqual((code, output), (0, {"run": "8"}), "an expired artifact is none")

    def test_artifacts_of_an_unproven_round_without_them_are_refused(self):
        code, output, said = self.run_it(["artifacts", "o/r", MERGE, "5"], FakeGitHub(lists=self.runs(), checks=[]))
        self.assertEqual((code, output), (1, {}))
        self.assertIn("no pull request proves", said)

    def test_artifacts_that_cannot_be_read_are_refused(self):
        lists = {"actions/runs/5/artifacts": pt.Unreadable("HTTP 502")}
        self.assertEqual(self.run_it(["artifacts", "o/r", MERGE, "5"], FakeGitHub(lists=lists))[0], 1)

    def test_wrong_arguments_exit_2(self):
        self.assertEqual(pt.main(["proven_tree.py", "round", "o/r", MERGE], github=None), 2)


class TheReads(unittest.TestCase):
    def github(self, *answers):
        todo = list(answers)

        def run(cmd, **kw):
            self.commands.append(cmd)
            answer = todo.pop(0)
            code = 0 if not isinstance(answer, str) else 1
            return subprocess.CompletedProcess(cmd, code, json.dumps(answer) if code == 0 else "", answer if code else "")

        self.commands = []
        return pt.GitHub("o/r", run=run, clock=lambda: 0, sleep=lambda s: None, err=io.StringIO())

    def test_a_list_is_read_to_its_last_page(self):
        g = self.github({"total_count": 3, "check_runs": [1, 2]}, {"total_count": 3, "check_runs": [3]})
        self.assertEqual(g.check_runs(HEAD), [1, 2, 3])
        self.assertIn("filter=latest", self.commands[0][2])
        self.assertIn("page=2", self.commands[1][2])

    def test_a_list_that_ends_early_is_unreadable(self):
        g = self.github({"total_count": 3, "check_runs": [1]}, {"total_count": 3, "check_runs": []})
        self.assertRaises(pt.Unreadable, g.check_runs, HEAD)

    def test_a_failed_read_and_a_graphql_error_are_unreadable(self):
        self.assertRaises(pt.Unreadable, self.github("gh: Not Found (HTTP 404)").compare, BEFORE, HEAD)
        self.assertRaises(pt.Unreadable, self.github({"errors": [{"message": "no"}], "data": None}).commit, MERGE)

    def test_the_required_checks_are_the_rulesets_with_their_app(self):
        rules = [{"type": "deletion"}, {"type": "required_status_checks", "parameters": {"required_status_checks": [{"context": "DCO", "integration_id": 1}, {"context": "x"}]}}]
        self.assertEqual(self.github(rules).required(), [("DCO", 1), ("x", None)])

    def test_the_answer_of_a_real_read_has_the_form_the_rule_reads(self):
        g = self.github({"data": {"repository": {"object": commit()}}})
        self.assertEqual(g.commit(MERGE), commit())
        self.assertEqual(self.commands[0][2], "graphql")


if __name__ == "__main__":
    unittest.main()
