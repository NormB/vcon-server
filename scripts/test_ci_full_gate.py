# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests of scripts/ci_full_gate.py, the release gate on `CI full success`,
and of the step of release.yml that runs it.

Run with: python3 -I scripts/test_ci_full_gate.py
"""

import datetime
import importlib.util
import io
import pathlib
import sys
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("ci_full_gate", HERE / "ci_full_gate.py")
gate = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(gate)

SHA = "0123456789abcdef0123456789abcdef01234567"


def run(status="completed", conclusion="success", name="CI full success", app="github-actions", at="2026-12-17T10:00:00Z", id=1):
    return {"id": id, "name": name, "status": status, "conclusion": conclusion, "completed_at": at, "app": {"slug": app}, "html_url": f"https://x/{id}"}


HEAD = "c" * 40
BY = f"PR #7, head {HEAD}"
FULL, TIERS = f"CI full proven by {BY}", f"CI tiers 1 and 2 proven by {BY}, tier 3 left to the night"


def proof(level="full", pr=7, head=HEAD, why=""):
    return gate.proven_tree.Proof(level, pr, head, why)


def no_proof():
    raise AssertionError("a round that ran needs no proof")


def verdict(check_runs, prove, tier_3=False):
    return gate.verdict(check_runs, prove, tier_3)


class ProvenRounds(unittest.TestCase):
    """The names that say a pull request proved the round are checked."""

    def test_a_round_proven_whole_passes_when_the_proof_holds(self):
        for tier_3 in (False, True):
            self.assertEqual(verdict([run(name=FULL)], proof, tier_3)[0], "pass")

    def test_tiers_1_and_2_are_enough_for_a_patch_release_alone(self):
        self.assertEqual(verdict([run(name=TIERS)], lambda: proof("tiers"))[0], "pass")
        state, why = verdict([run(name=TIERS)], lambda: proof("tiers"), True)
        self.assertEqual(state, "fail")
        self.assertIn("tier 3 did not run on the tree", why)

    def test_tier_3_passed_later_on_the_head_or_the_commit_is_enough_for_any(self):
        self.assertEqual(verdict([run(name=TIERS)], lambda: proof("full"), True)[0], "pass")
        self.assertEqual(verdict([run(name=TIERS), run(id=2)], lambda: proof("tiers"), True)[0], "pass")
        running = run(status="in_progress", conclusion=None, id=2)
        self.assertEqual(verdict([run(name=TIERS), running], lambda: proof("tiers"), True)[0], "wait")

    def test_which_tags_need_tier_3(self):
        for tag, needed in (("v0.8.0", True), ("v1.0.0", True), ("v0.8.0-rc.1", True), ("v0.7.4", False), ("v0.7.10", False), ("v0.7.4-rc.0", False)):
            self.assertIs(gate.needs_tier_3(tag), needed, tag)

    def test_a_name_that_claims_more_than_the_proof_gives_does_not_pass(self):
        state, why = verdict([run(name=FULL)], lambda: proof("tiers"))
        self.assertEqual(state, "wait")
        self.assertIn("the proof does not hold", why)

    def test_another_pull_request_or_head_does_not_pass(self):
        for other in (proof(pr=8), proof(head="e" * 40), proof("", None, "", "another tree")):
            self.assertEqual(verdict([run(name=FULL)], lambda: other)[0], "wait", other)

    def test_a_red_proven_round_fails(self):
        self.assertEqual(verdict([run(name=FULL, conclusion="failure")], no_proof)[0], "fail")

    def test_a_name_that_only_begins_so_is_another_check(self):
        for name in (FULL + "0", "x " + FULL, "CI full proven by PR #7", "ci / CI full success"):
            self.assertEqual(verdict([run(name=name)], no_proof), ("wait", "no CI full success check on the commit yet"), name)

    def test_the_names_are_those_ci_full_yml_reports(self):
        said = [gate.ci_success.full_name(level, BY) for level in ("", "tiers", "full")]
        self.assertEqual([gate.claim(n) for n in said], [("", ""), ("tiers", BY), ("full", BY)])


class Verdict(unittest.TestCase):
    def test_a_success_passes(self):
        self.assertEqual(verdict([run()], no_proof)[0], "pass")

    def test_a_success_beside_an_older_failure_passes(self):
        # A failed run, then its rerun that passed.
        self.assertEqual(verdict([run(conclusion="failure", id=1), run(id=2)], no_proof)[0], "pass")

    def test_no_check_yet_waits(self):
        self.assertEqual(verdict([], no_proof)[0], "wait")

    def test_a_running_check_waits(self):
        self.assertEqual(verdict([run(status="in_progress", conclusion=None)], no_proof)[0], "wait")

    def test_a_failure_with_a_rerun_in_progress_waits(self):
        self.assertEqual(verdict([run(conclusion="failure"), run(status="queued", conclusion=None, id=2)], no_proof)[0], "wait")

    def test_only_failures_fail(self):
        state, why = verdict([run(conclusion="failure", id=1, at="2026-12-17T09:00:00Z"), run(conclusion="cancelled", id=2)], no_proof)
        self.assertEqual(state, "fail")
        self.assertIn("cancelled", why, "the newest ending is named")

    def test_a_skipped_check_does_not_pass(self):
        # A skipped aggregator would pass a ruleset; it must not pass here.
        self.assertEqual(verdict([run(conclusion="skipped")], no_proof)[0], "fail")

    def test_another_apps_check_of_that_name_does_not_count(self):
        self.assertEqual(verdict([run(app="someone-else")], no_proof)[0], "wait")

    def test_another_check_does_not_count(self):
        self.assertEqual(verdict([run(name="CI success")], no_proof)[0], "wait")


class Clock:
    def __init__(self):
        self.now = 0.0
        self.slept = []

    def __call__(self):
        return self.now

    def sleep(self, s):
        self.slept.append(s)
        self.now += s


class FakeGitHub:
    """Answers `pages` and `gh` from memory; an exception is raised."""

    repo = "NormB/vcon-server"

    def __init__(self, checks=(), runs=None, pulls=()):
        self.checks, self.runs, self.reads, self.pulls = list(checks), runs or {}, [], pulls

    @staticmethod
    def give(value):
        if isinstance(value, Exception):
            raise value
        return value

    def pages(self, path, key, **query):
        self.reads.append((path, key, query))
        return self.give(self.checks.pop(0) if len(self.checks) > 1 else self.checks[0])

    def commit(self, sha):
        nodes = self.give(self.pulls)
        return {"oid": sha, "associatedPullRequests": {"totalCount": len(nodes), "nodes": list(nodes)}}

    def gh(self, path):
        self.reads.append(path)
        workflow = path.split("/workflows/")[1].split("/")[0]
        assert "status=" not in path, "a run that is not finished must be seen"
        if "branch=main" in path:
            return {"workflow_runs": self.give(self.runs[workflow, "main"])}
        return {"workflow_runs": self.give(self.runs.get((workflow, "head"), []))}


UNREADABLE = gate.proven_tree.Unreadable("HTTP 502")


class Wait(unittest.TestCase):
    def go(self, answers, max_wait=300, poll=60):
        clock, out, err, github = Clock(), io.StringIO(), io.StringIO(), FakeGitHub(answers)
        code = gate.wait(github, SHA, "v0.7.4", max_wait, poll, clock=clock, sleep=clock.sleep, out=out, err=err)
        return code, clock, out.getvalue(), err.getvalue(), github.reads

    def test_it_waits_for_the_run_to_pass(self):
        code, clock, out, _, reads = self.go([[], [run(status="in_progress", conclusion=None)], [run()]])
        self.assertEqual(code, 0)
        self.assertEqual(clock.slept, [60, 60])
        self.assertEqual(reads[0], (f"commits/{SHA}/check-runs", "check_runs", {"filter": "all"}))
        self.assertIn("ok", out)

    def test_a_failure_refuses_at_once(self):
        code, clock, _, err, _ = self.go([[run(conclusion="failure")]])
        self.assertEqual((code, clock.slept), (1, []))
        self.assertIn("rerun", err)

    def test_it_gives_up_after_the_wait(self):
        code, clock, _, err, _ = self.go([[]], max_wait=150)
        self.assertEqual(code, 1)
        self.assertEqual(sum(clock.slept), 150, "it waits the whole time and no longer")
        self.assertIn("gh workflow run ci-full.yml --ref main", err)

    def test_an_unreadable_answer_is_read_again(self):
        code, _, _, _, reads = self.go([UNREADABLE, [run()]])
        self.assertEqual((code, len(reads)), (0, 2))

    def test_unreadable_until_the_end_refuses(self):
        code, _, _, err, _ = self.go([UNREADABLE], max_wait=60)
        self.assertEqual(code, 1)
        self.assertIn("could not be read", err)

    def test_bad_arguments_exit_2(self):
        err = io.StringIO()
        self.assertEqual(gate.main(["ci_full_gate.py", "wait", "r", SHA, "v0.7.4", "--poll", "0"], github=FakeGitHub, err=err), 2)


NOW = datetime.datetime(2026, 12, 25, 12, tzinfo=datetime.timezone.utc)


OLDER = "e" * 40


def night(conclusion="success", at="2026-12-25T03:17:00Z", event="schedule", id=1, sha=OLDER, **more):
    """A finished run of main on a commit before the tagged one."""
    return {"id": id, "event": event, "status": "completed", "conclusion": conclusion, "created_at": at, "html_url": f"https://x/{id}", "head_sha": sha, **more}


def on_pr(conclusion="success", at="2026-12-25T08:00:00Z", event="pull_request", **more):
    return night(conclusion, at, event, sha=HEAD, id=2, **more)


def merged(**changes):
    return {"merged": True, "baseRefName": "main", "headRefOid": HEAD, "mergeCommit": {"oid": SHA}, **changes}


class Nights(unittest.TestCase):
    """A tag waits until no nightly check of main is red."""

    def problem(self, on_main, on_head=(), workflow="kani.yml", proven=HEAD):
        return gate.night_problem(workflow, SHA, on_main, list(on_head), lambda: proven, NOW)

    def test_a_green_night_allows_the_tag(self):
        self.assertIsNone(self.problem([night(), night("failure", "2026-12-24T03:17:00Z")]))

    def test_a_red_night_refuses_whatever_came_before_it(self):
        for red in ("failure", "timed_out", "startup_failure", None):
            self.assertIn(f"ended {red}", self.problem([night(red), night(at="2026-12-24T03:17:00Z")]))

    def test_a_night_its_time_limit_cancelled_is_red(self):
        self.assertIn("ended cancelled", self.problem([night("cancelled"), night(at="2026-12-24T03:17:00Z")]))

    def test_a_red_or_running_check_of_the_merged_head_holds_the_tag(self):
        # Main's green night ran before the merge, on a tree without it.
        for red in ("failure", "cancelled", "timed_out"):
            self.assertIn(f"tagged tree ended {red}", self.problem([night()], [on_pr(red)]))
        for status in ("queued", "in_progress"):
            self.assertIn(f"tagged tree is {status}", self.problem([night()], [on_pr(None, status=status)]))

    def test_a_night_still_running_on_the_tagged_commit_holds_the_tag(self):
        for status in ("queued", "in_progress"):
            running = night(None, "2026-12-25T03:17:00Z", status=status, sha=SHA, id=3)
            before = night(at="2026-12-24T03:17:00Z")
            self.assertIn(f"tagged tree is {status}", self.problem([running, before]))
            self.assertIn(f"tagged tree is {status}", self.problem([running, before], [on_pr(at="2026-12-24T22:00:00Z")]))

    def test_a_night_still_running_on_another_commit_leaves_the_last_finished_one_to_judge(self):
        running = night(None, "2026-12-25T03:17:00Z", status="in_progress", id=3)
        self.assertIsNone(self.problem([running, night(at="2026-12-24T03:17:00Z")]))
        self.assertIn("ended failure", self.problem([running, night("failure", "2026-12-24T03:17:00Z")]))
        self.assertIn("no finished run", self.problem([running]))

    def test_a_later_green_night_of_an_older_commit_does_not_clear_the_head(self):
        self.assertIn("tagged tree ended failure", self.problem([night()], [on_pr("failure", "2026-12-24T22:00:00Z")]))

    def test_a_later_success_on_the_tagged_tree_clears_the_head(self):
        self.assertIsNone(self.problem([night(at="2026-12-25T10:00:00Z", event="workflow_dispatch", sha=SHA)], [on_pr("failure")]))
        self.assertIsNone(self.problem([night()], [on_pr("failure"), on_pr(at="2026-12-25T09:00:00Z", event="workflow_dispatch")]))

    def test_a_later_attempt_of_a_run_counts_by_its_own_time(self):
        rerun = on_pr("failure", "2026-12-24T01:00:00Z", run_started_at="2026-12-25T11:00:00Z")
        self.assertIn("tagged tree ended failure", self.problem([night(at="2026-12-25T10:00:00Z", sha=SHA)], [rerun]))

    def test_no_run_or_an_old_one_refuses(self):
        self.assertIn("no finished run", self.problem([]))
        self.assertIn("no finished run", self.problem([night(event="pull_request")]))
        self.assertIn("2 days ago", self.problem([night(at="2026-12-23T03:17:00Z")]))
        self.assertIsNone(self.problem([night(at="2026-12-24T03:17:00Z")]), "last night's has not run yet")

    def test_only_a_later_success_on_the_proven_head_clears_a_red_night(self):
        self.assertIsNone(self.problem([night("failure")], [on_pr()]))
        self.assertIsNotNone(self.problem([night("failure")], [on_pr(at="2026-12-24T08:00:00Z")]))
        self.assertIsNotNone(self.problem([night("failure")], [on_pr("failure")]))
        self.assertIsNotNone(self.problem([night("failure")], [on_pr()], proven=""))

    def test_a_minute_of_fuzzing_does_not_clear_a_red_hour(self):
        self.assertIn("ended failure", self.problem([night("failure")], [on_pr()], "clusterfuzzlite.yml"))
        self.assertIsNone(self.problem([night("failure")], [on_pr(event="workflow_dispatch")], "clusterfuzzlite.yml"))
        # Nor an hour that failed on the same head.
        hour = on_pr("failure", event="workflow_dispatch")
        self.assertIn("tagged tree ended failure", self.problem([night()], [hour, on_pr(at="2026-12-25T09:00:00Z")], "clusterfuzzlite.yml"))
        self.assertIsNone(self.problem([night()], [on_pr()], "clusterfuzzlite.yml"), "a green one holds nothing")

    def test_a_push_run_of_ci_full_says_nothing_of_tier_3(self):
        push = night(at="2026-12-25T10:00:00Z", event="push", id=3)
        self.assertIn("ended failure", self.problem([push, night("failure")], workflow="ci-full.yml"))
        self.assertIsNone(self.problem([push, night("failure")]), "kani.yml's runs what it always runs")
        # After a fast-forward merge the head is the tagged commit, and the
        # push run is one of the head's.
        of_head = on_pr(at="2026-12-25T10:00:00Z", event="push")
        self.assertIn("ended failure", self.problem([push, night("failure")], [of_head], "ci-full.yml", proven=SHA))
        self.assertIn("ended failure", self.problem([push, night("failure")], [of_head], "ci-full.yml"))
        by_hand = on_pr(event="workflow_dispatch")
        self.assertIsNone(self.problem([night("failure")], [by_hand], "ci-full.yml"))

    def go(self, pulls=(), head=None, check=TIERS, **changed):
        every = (*gate.NIGHTS, gate.TIER3_NIGHT)
        runs = {(w, "main"): [night()] for w in every} | {(k, "main"): v for k, v in changed.items()} | {(k, "head"): v for k, v in (head or {}).items()}
        out, err = io.StringIO(), io.StringIO()
        return gate.nights(FakeGitHub([[run(name=check)]], runs, pulls), SHA, now=NOW, out=out, err=err), err.getvalue()

    def test_a_red_night_of_tier_3_holds_only_a_tree_tier_3_did_not_pass_on(self):
        red = {"ci-full.yml": [night("failure")]}
        code, err = self.go(**red)
        self.assertEqual(code, 1)
        self.assertIn("gh workflow run ci-full.yml --ref main", err)
        self.assertEqual(self.go(check="CI full success", **red), (0, ""))

    def test_a_red_check_of_the_merged_head_is_found_though_nothing_is_proven(self):
        for fork in (False, True):
            code, err = self.go([merged(isCrossRepository=fork)], {"kani.yml": [on_pr("failure")]})
            self.assertEqual(code, 1, err)
            self.assertIn("kani.yml's newest run on the tagged tree ended failure", err)
        self.assertEqual(self.go([merged()], {"kani.yml": [on_pr()]}), (0, ""))

    def test_a_pull_request_that_is_not_the_merge_holds_nothing(self):
        for other in (merged(merged=False), merged(mergeCommit={"oid": OLDER}), merged(baseRefName="release/1")):
            self.assertEqual(self.go([other], {"kani.yml": [on_pr("failure")]}), (0, ""))

    def test_a_merge_that_cannot_be_read_refuses(self):
        code, err = self.go(UNREADABLE)
        self.assertEqual(code, 1)
        self.assertIn("could not be read", err)

    def test_every_workflow_is_asked_and_one_red_is_enough(self):
        self.assertEqual(self.go(), (0, ""))
        for workflow in (*gate.NIGHTS, gate.TIER3_NIGHT):
            prove, gate.proven_tree.prove = gate.proven_tree.prove, lambda github, sha: proof("", None, "")
            try:
                code, err = self.go(**{workflow: [night("failure")]})
            finally:
                gate.proven_tree.prove = prove
            self.assertEqual(code, 1, workflow)
            self.assertIn(f"gh workflow run {workflow} --ref main", err)

    def test_runs_that_cannot_be_read_refuse(self):
        code, err = self.go(**{"kani.yml": UNREADABLE})
        self.assertEqual(code, 1)
        self.assertIn("could not be read", err)


class TheReleaseWorkflow(unittest.TestCase):
    """release.yml's version job runs the gate for a tag, before any build."""

    def test_the_version_job_runs_the_gate_on_the_tagged_commit(self):
        import yaml

        wf = yaml.safe_load((HERE.parent / ".github/workflows/release.yml").read_text(encoding="utf-8"))
        version = wf["jobs"]["version"]
        steps = [s for s in version["steps"] if "scripts/ci_full_gate.py wait" in str(s.get("run", ""))]
        self.assertEqual(len(steps), 1, "one step runs the gate")
        step = steps[0]
        self.assertIn('"$GITHUB_SHA" "$GITHUB_REF_NAME"', step["run"])
        self.assertIn("refs/tags/", str(step.get("if", "")), "only a tag is held to it")
        self.assertEqual(version["permissions"], {"contents": "read", "checks": "read", "pull-requests": "read", "actions": "read"})
        nights = [s for s in version["steps"] if "scripts/ci_full_gate.py nights" in str(s.get("run", ""))]
        self.assertEqual(len(nights), 1, "one step reads the nights")
        self.assertIn("refs/tags/", str(nights[0].get("if", "")))
        self.assertGreater(version["timeout-minutes"], gate.DEFAULT_MAX_WAIT // 60, "the job outlasts the wait")
        for job in wf["jobs"].values():
            if job is not version:
                needs = job.get("needs") or []
                needs = [needs] if isinstance(needs, str) else needs
                self.assertTrue(needs, "every other job comes after the version job")


if __name__ == "__main__":
    unittest.main()
