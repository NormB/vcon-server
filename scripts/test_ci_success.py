# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/ci_success.py: the "CI success" job of
.github/workflows/ci.yml passes only when every tier-1 job of the workflow
succeeded, "CI extended success" when every tier-2 job did, "CI full
success" when every tier did, and ci-full.yml runs all of ci.yml but for
what a pull request proved, and names what it did.

Run with: python3 -I scripts/test_ci_success.py
"""

import importlib.util
import pathlib
import sys
import unittest

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("ci_success", HERE / "ci_success.py")
ci_success = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci_success)

# The jobs of ci.yml on 2026-11-05.
JOBS = ["rust", "coverage", "fuzz-targets", "fuzz", "clients", "scan", "hooks", "messages", "deny", "site", "brand", "console", "docs-binary", "docs"]


def needs(**results):
    """`needs` as toJSON(needs) gives it: every job succeeded, except the
    results given (a job id's dashes written as underscores)."""
    out = {job: {"result": "success", "outputs": {}} for job in JOBS}
    for job, result in results.items():
        out[job.replace("_", "-")]["result"] = result
    return out


def aggregator(**changes):
    job = {
        "name": "CI success",
        "if": ci_success.NAME_IF,
        "needs": list(JOBS),
        "runs-on": "ubuntu-latest",
        "steps": [
            {"uses": "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1"},
            {"name": "Every job above succeeded", "env": {"NEEDS": "${{ toJSON(needs) }}"}, "run": "python3 -I scripts/ci_success.py verdict"},
        ],
    }
    job.update(changes)
    return job


def workflow(**changes):
    jobs = {job: {"name": job, "runs-on": "ubuntu-latest", "steps": [{"run": "true"}]} for job in JOBS}
    jobs["fuzz"]["needs"] = "fuzz-targets"
    jobs["docs"]["needs"] = "docs-binary"
    jobs["ci-success"] = aggregator(**changes)
    return {"name": "CI", "jobs": jobs}


class Verdict(unittest.TestCase):
    def test_every_job_succeeded_passes(self):
        self.assertEqual(ci_success.failures(needs()), [])

    def test_a_failed_how_to_scenario_fails(self):
        self.assertEqual(ci_success.failures(needs(docs="failure")), ["docs: failure"])

    def test_a_failed_fuzz_target_fails(self):
        self.assertEqual(ci_success.failures(needs(fuzz="failure")), ["fuzz: failure"])

    def test_a_skipped_job_fails(self):
        # No job of ci.yml has a condition of its own (see Workflow below),
        # so a skip only ever means a job it needs did not succeed.
        self.assertEqual(ci_success.failures(needs(docs="skipped")), ["docs: skipped"])

    def test_a_cancelled_job_fails(self):
        self.assertEqual(ci_success.failures(needs(fuzz="cancelled")), ["fuzz: cancelled"])

    def test_the_build_failing_reports_it_and_the_scenarios_it_stopped(self):
        self.assertEqual(
            ci_success.failures(needs(docs_binary="failure", docs="skipped")),
            ["docs: skipped", "docs-binary: failure"],
        )

    def test_a_job_with_no_result_fails(self):
        given = needs()
        del given["deny"]["result"]
        self.assertEqual(ci_success.failures(given), ["deny: no result"])

    def test_no_jobs_at_all_fails(self):
        self.assertEqual(ci_success.failures({}), ["no job results: the job needs nothing"])


class Workflow(unittest.TestCase):
    def test_the_aggregator_as_written_passes(self):
        self.assertEqual(ci_success.workflow_problems(workflow()), [])

    def test_a_job_left_out_of_needs_is_found(self):
        self.assertEqual(
            ci_success.workflow_problems(workflow(needs=[j for j in JOBS if j not in ("docs", "fuzz")])),
            ["ci-success does not need: docs, fuzz"],
        )

    def test_a_job_named_in_needs_that_does_not_exist_is_found(self):
        self.assertEqual(ci_success.workflow_problems(workflow(needs=JOBS + ["gone"])), ["ci-success needs jobs ci.yml lacks: gone"])

    def test_a_single_need_written_as_a_string_is_read(self):
        wf = workflow(needs="rust")
        self.assertIn("ci-success does not need: " + ", ".join(sorted(j for j in JOBS if j != "rust")), ci_success.workflow_problems(wf))

    def test_without_always_a_failure_would_skip_the_aggregator_and_a_skip_passes(self):
        for found in ("success()", "${{ !cancelled() }}"):
            self.assertEqual(ci_success.workflow_problems(workflow(**{"if": found})), [f"ci-success must run with if: {ci_success.NAME_IF}, not {found}"])

    def test_a_missing_condition_is_found(self):
        wf = workflow()
        del wf["jobs"]["ci-success"]["if"]
        self.assertEqual(ci_success.workflow_problems(wf), [f"ci-success must run with if: {ci_success.NAME_IF}, not (none)"])

    def test_the_check_name_the_ruleset_requires_is_kept(self):
        self.assertEqual(ci_success.workflow_problems(workflow(name="CI ok")), ["ci-success must be named 'CI success', not 'CI ok'"])

    def test_the_verdict_must_be_given_the_results(self):
        steps = [{"run": "python3 -I scripts/ci_success.py verdict"}]
        self.assertEqual(ci_success.workflow_problems(workflow(steps=steps)), ["ci-success has no step running 'scripts/ci_success.py verdict' with NEEDS: ${{ toJSON(needs) }}"])

    def test_a_missing_aggregator_is_found(self):
        wf = workflow()
        del wf["jobs"]["ci-success"]
        self.assertEqual(ci_success.workflow_problems(wf), ["ci.yml has no ci-success job"])

    def test_a_job_with_its_own_condition_must_be_decided_here(self):
        # The verdict fails a skipped job. A job that may skip by its own
        # rule would then fail every run it skips, so it is refused until
        # the verdict is given a rule for it.
        wf = workflow()
        wf["jobs"]["coverage"]["if"] = "github.event_name == 'push'"
        self.assertEqual(ci_success.workflow_problems(wf), ["coverage has a condition of its own (if: github.event_name == 'push'); the verdict fails a skipped job"])


def tiered():
    """workflow() with coverage and hooks in tier 2 and fuzz in tier 3."""
    wf = workflow(needs=[j for j in JOBS if j not in ("coverage", "hooks", "fuzz-targets", "fuzz")])
    jobs = wf["jobs"]
    for j in ("coverage", "hooks"):
        jobs[j]["if"] = ci_success.TIER2
    for j in ("fuzz-targets", "fuzz"):
        jobs[j]["if"] = ci_success.TIER3
    jobs["ci-extended-success"] = aggregator(name="CI extended success", needs=["coverage", "hooks"])
    jobs["ci-extended-success"]["if"] = ci_success.EXTENDED_IF
    jobs["ci-full-success"] = aggregator(name="CI full success", needs=["ci-success", "ci-extended-success", "fuzz-targets", "fuzz"])
    jobs["ci-full-success"]["if"] = ci_success.RELEASE_IF
    return wf


class Tiers(unittest.TestCase):
    def test_the_tiers_as_written_pass(self):
        self.assertEqual(ci_success.workflow_problems(tiered()), [])

    def test_ci_success_needing_a_tier_2_job_is_found(self):
        # A fork's pull request skips it, and the verdict would fail.
        wf = tiered()
        wf["jobs"]["ci-success"]["needs"].append("coverage")
        self.assertEqual(ci_success.workflow_problems(wf), ["ci-success needs jobs of another tier: coverage"])

    def test_a_tier_2_job_left_out_of_its_verdict_is_found(self):
        wf = tiered()
        wf["jobs"]["ci-extended-success"]["needs"] = ["coverage"]
        self.assertEqual(ci_success.workflow_problems(wf), ["ci-extended-success does not need: hooks"])

    def test_tier_2_without_its_verdict_is_found(self):
        wf = tiered()
        del wf["jobs"]["ci-extended-success"]
        wf["jobs"]["ci-full-success"]["needs"].remove("ci-extended-success")
        self.assertEqual(ci_success.workflow_problems(wf), ["ci.yml has no ci-extended-success job, which tier 2 needs"])

    def test_the_tier_2_verdict_runs_always_and_only_where_tier_2_does(self):
        wf = tiered()
        wf["jobs"]["ci-extended-success"]["if"] = "always()"
        self.assertEqual(
            ci_success.workflow_problems(wf),
            [f"ci-extended-success must run with if: {ci_success.EXTENDED_IF}, not always()"],
        )

    def test_a_tier_1_job_that_needs_a_tier_3_job_is_found(self):
        wf = tiered()
        wf["jobs"]["docs"]["needs"] = ["docs-binary", "fuzz"]
        self.assertEqual(ci_success.workflow_problems(wf), ["docs (tier 1) needs fuzz of a later tier, which a run of its tier skips"])


class ReleasePullRequest(unittest.TestCase):
    """`CI full success` of ci.yml, a release pull request's verdict."""

    def test_it_needs_every_tier_3_job_and_both_verdicts(self):
        for left_out in ("fuzz", "ci-success", "ci-extended-success"):
            wf = tiered()
            wf["jobs"]["ci-full-success"]["needs"].remove(left_out)
            self.assertEqual(ci_success.workflow_problems(wf), [f"ci-full-success does not need: {left_out}"])

    def test_tier_3_without_its_verdict_is_found(self):
        wf = tiered()
        del wf["jobs"]["ci-full-success"]
        self.assertEqual(ci_success.workflow_problems(wf), ["ci.yml has no ci-full-success job, which tier 3 needs"])

    def test_it_runs_always_and_only_on_a_release_pull_request(self):
        wf = tiered()
        wf["jobs"]["ci-full-success"]["if"] = "always()"
        self.assertEqual(ci_success.workflow_problems(wf), [f"ci-full-success must run with if: {ci_success.RELEASE_IF}, not always()"])

    def test_only_a_release_x_y_0_runs_tier_3(self):
        # GitHub's functions, on the names of release branches.
        def runs(branch, same=True):
            rule = ci_success.RELEASE_PR.replace("||", "or").replace("&&", "and")
            rule = rule.replace("github.event.pull_request.head.repo.full_name == github.repository", str(same)).replace("github.head_ref", repr(branch))
            return eval(rule, {"startsWith": str.startswith, "endsWith": str.endswith})

        for branch in ("release/0.8.0", "release-1.0.0"):
            self.assertTrue(runs(branch), branch)
            self.assertFalse(runs(branch, same=False), f"{branch} of a fork")
        for branch in ("release/0.7.4", "release/0.7.10", "feature/0.8.0"):
            self.assertFalse(runs(branch), branch)


def full(**changes):
    steps = [{"env": {"NEEDS": "${{ toJSON(needs) }}", "EVENT": "${{ github.event_name }}", "NAME": ci_success.FULL_DISPLAY}, "run": "python3 -I scripts/ci_success.py round"}]
    jobs = {
        "proof": {"steps": []},
        "ci": {"uses": "./.github/workflows/ci.yml", "needs": ["proof"], "if": ci_success.CALL_IF, "with": dict(ci_success.CALL_WITH), "secrets": "inherit"},
        "ci-full-success": {"name": ci_success.FULL_DISPLAY, "if": "always()", "needs": ["proof", "ci"], "steps": steps},
        "night": {"if": "failure()", "needs": ["ci-full-success"], "steps": [{"run": "true"}]},
    }
    jobs["ci-full-success"].update(changes)
    return {"name": "CI full", "jobs": jobs}


class Full(unittest.TestCase):
    def test_ci_full_as_written_passes(self):
        self.assertEqual(ci_success.full_problems(full()), [])

    def test_the_call_must_ask_for_every_tier(self):
        for given in ({}, {"full": False}, {"full": True, "other": True}):
            wf = full()
            wf["jobs"]["ci"]["with"] = given
            self.assertEqual(ci_success.full_problems(wf), [f"ci-full.yml job ci does not call ci.yml with {ci_success.CALL_WITH}"])

    def test_the_call_is_left_out_only_when_a_pull_request_proved_the_tree(self):
        for change in ({"if": "needs.proof.outputs.proven != 'full'"}, {"needs": []}):
            wf = full()
            wf["jobs"]["ci"].update(change)
            self.assertEqual(ci_success.full_problems(wf), [f"ci-full.yml job ci must need proof and run with if: {ci_success.CALL_IF}"])

    def test_the_verdict_must_need_the_call_and_the_proof(self):
        self.assertEqual(ci_success.full_problems(full(needs=[])), ["ci-full-success does not need: ci, proof"])

    def test_without_always_a_failed_call_would_skip_the_verdict(self):
        self.assertEqual(ci_success.full_problems(full(**{"if": "success()"})), ["ci-full-success must run with if: always(), not success()"])

    def test_the_verdict_must_say_what_was_proven_and_check_it(self):
        self.assertEqual(len(ci_success.full_problems(full(name="CI full success"))), 1)
        wf = full()
        wf["jobs"]["ci-full-success"]["steps"][0]["env"]["NAME"] = "CI full success"
        self.assertEqual(ci_success.full_problems(wf), ["ci-full-success's step must get EVENT and, as NAME, the job's own name"])

    def test_the_proof_must_not_be_skipped(self):
        wf = full()
        wf["jobs"]["proof"]["if"] = "github.event_name == 'push'"
        self.assertEqual(len(ci_success.full_problems(wf)), 1)

    def test_no_call_is_found(self):
        wf = full()
        del wf["jobs"]["ci"]
        self.assertEqual(ci_success.full_problems(wf), ["ci-full.yml calls ./.github/workflows/ci.yml in the jobs [], not once in 'ci'"])


class Round(unittest.TestCase):
    """The verdict of ci-full.yml's round."""

    BY = "PR #7, head " + "c" * 40

    def problems(self, proof, ci, proven="", event="push", name=None, by=None):
        by = self.BY if by is None and proven else by or ""
        given = {"proof": {"result": proof, "outputs": {"proven": proven, "by": by} if proven or by else {}}, "ci": {"result": ci, "outputs": {}}}
        return ci_success.round_failures(given, event, ci_success.full_name(proven, by) if name is None else name)

    def test_what_passes(self):
        self.assertEqual(self.problems("success", "success"), [], "nothing proven, everything ran")
        self.assertEqual(self.problems("success", "skipped", "tiers"), [], "tier 3 left to the night")
        self.assertEqual(self.problems("success", "skipped", "full"), [], "all proven")
        for event in ("schedule", "workflow_dispatch"):
            self.assertEqual(self.problems("success", "success", event=event), [], event)

    def test_a_skipped_call_passes_only_when_the_tree_is_proven(self):
        self.assertEqual(self.problems("success", "skipped"), ["ci: skipped, not success"])

    def test_a_red_call_fails_whatever_was_proven(self):
        for proven, expected in (("", "success"), ("tiers", "skipped"), ("full", "skipped")):
            for result in ("failure", "cancelled"):
                self.assertEqual(self.problems("success", result, proven), [f"ci: {result}, not {expected}"])

    def test_a_refused_commit_message_fails_a_proven_round(self):
        self.assertEqual(self.problems("failure", "skipped", "full"), ["proof: failure"])
        self.assertEqual(self.problems("skipped", "success"), ["proof: skipped"])

    def test_a_name_that_says_something_else_fails(self):
        self.assertEqual(len(self.problems("success", "skipped", "full", name="CI full success")), 1)
        self.assertEqual(len(self.problems("success", "success", "", name="CI full proven by " + self.BY)), 1)

    def test_a_proof_with_no_pull_request_or_off_a_push_fails(self):
        self.assertTrue(self.problems("success", "skipped", "full", by=""))
        self.assertTrue(self.problems("success", "skipped", "full", event="schedule"))
        self.assertTrue(self.problems("success", "success", "some"))


if __name__ == "__main__":
    unittest.main()
