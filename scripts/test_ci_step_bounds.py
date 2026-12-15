# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests that every CI step that runs a test suite ends before its job
does, and that the PostgreSQL test step runs the memory sampler and keeps
its samples.

Why (backlog CI-PG16-JOB-LOST): on 2026-11-20 a PostgreSQL test step
stopped reporting and ran out its job's 45 minutes; the job was cancelled,
no post step ran and its log was lost. A step that has its own
`timeout-minutes` below the job's is ended by the runner instead, and the
steps after it that run `if: always()` still run.

Run with: python3 -I scripts/test_ci_step_bounds.py (needs PyYAML).
"""

import pathlib
import re
import unittest

import yaml

ROOT = pathlib.Path(__file__).resolve().parent.parent
CI = ROOT / ".github/workflows/ci.yml"

# A step whose run text holds one of these runs a test suite.
SUITE = re.compile(r"scripts/nextest\.sh run\b|\bcargo test\b|\bcargo llvm-cov nextest\b")


def unbounded_test_steps(workflow):
    """`job: step` for each step that runs a test suite with no
    `timeout-minutes` below its job's."""
    problems = []
    for job_id, job in (workflow.get("jobs") or {}).items():
        job_limit = job.get("timeout-minutes")
        for step in job.get("steps") or []:
            if not SUITE.search(str(step.get("run", ""))):
                continue
            name = step.get("name", "(no name)")
            limit = step.get("timeout-minutes")
            if not isinstance(limit, int) or isinstance(limit, bool):
                problems.append(f"{job_id}: {name}: runs a test suite with no timeout-minutes of its own")
            elif not isinstance(job_limit, int) or limit >= job_limit:
                problems.append(f"{job_id}: {name}: timeout-minutes {limit} is not below the job's {job_limit}")
    return problems


def sampler_problems(job):
    """What is wrong with the sampler around a job's PostgreSQL test step."""
    steps = job.get("steps") or []
    index = next((i for i, s in enumerate(steps) if "postgres::" in str(s.get("run", "")) and SUITE.search(str(s.get("run", "")))), None)
    if index is None:
        return ["no step runs the PostgreSQL tests"]
    run = str(steps[index]["run"])
    problems = []
    if "scripts/ci_sampler.py" not in run:
        problems.append("the test step does not start scripts/ci_sampler.py")
    elif run.index("scripts/ci_sampler.py") > SUITE.search(run).start():
        problems.append("the sampler starts after the tests")
    if "trap " not in run:
        problems.append("the test step does not end the sampler on exit")
    upload = [s for s in steps[index + 1:] if str(s.get("uses", "")).startswith("actions/upload-artifact@")]
    if not upload:
        problems.append("no step after the tests uploads the samples")
    elif "always()" not in str(upload[0].get("if", "")):
        problems.append("the upload of the samples does not run when the tests fail or time out")
    return problems


class TheWorkflow(unittest.TestCase):
    def setUp(self):
        self.ci = yaml.safe_load(CI.read_text(encoding="utf-8"))

    def test_success_every_test_step_ends_before_its_job(self):
        self.assertEqual(unbounded_test_steps(self.ci), [], "ci.yml")

    def test_success_the_postgresql_tests_run_the_sampler_and_keep_its_samples(self):
        self.assertEqual(sampler_problems(self.ci["jobs"]["backends-postgres"]), [], "backends-postgres")

    def test_success_the_workflow_has_test_steps(self):
        steps = [s for j in self.ci["jobs"].values() for s in j.get("steps") or [] if SUITE.search(str(s.get("run", "")))]
        self.assertGreaterEqual(len(steps), 5, "the rule reads the test steps")


def wf(*steps, job_limit=45):
    return {"jobs": {"j": {"timeout-minutes": job_limit, "steps": list(steps)}}}


class Bounds(unittest.TestCase):
    def test_success_a_step_below_its_job(self):
        self.assertEqual(unbounded_test_steps(wf({"name": "t", "run": "scripts/nextest.sh run -p x", "timeout-minutes": 30})), [], "30 < 45")

    def test_success_a_step_that_runs_no_tests_needs_no_bound(self):
        self.assertEqual(unbounded_test_steps(wf({"name": "b", "run": "cargo build"})), [], "a build")

    def test_failure_a_test_step_with_no_bound(self):
        self.assertEqual(
            unbounded_test_steps(wf({"name": "t", "run": "scripts/nextest.sh run -p x"})),
            ["j: t: runs a test suite with no timeout-minutes of its own"],
            "no bound",
        )

    def test_failure_a_bound_equal_to_the_job(self):
        self.assertEqual(
            unbounded_test_steps(wf({"name": "t", "run": "cargo test --doc", "timeout-minutes": 45})),
            ["j: t: timeout-minutes 45 is not below the job's 45"],
            "equal",
        )

    def test_failure_a_bound_above_the_job(self):
        self.assertEqual(len(unbounded_test_steps(wf({"name": "t", "run": "cargo llvm-cov nextest --workspace", "timeout-minutes": 60}))), 1, "above")

    def test_failure_a_job_with_no_bound_of_its_own(self):
        found = unbounded_test_steps({"jobs": {"j": {"steps": [{"name": "t", "run": "cargo test", "timeout-minutes": 10}]}}})
        self.assertEqual(found, ["j: t: timeout-minutes 10 is not below the job's None"], "no job bound")

    def test_failure_each_suite_command_is_seen(self):
        for run in ("scripts/nextest.sh run --workspace", "cargo test --workspace --doc", "cargo llvm-cov nextest --lcov"):
            with self.subTest(run=run):
                self.assertEqual(len(unbounded_test_steps(wf({"name": "t", "run": run}))), 1, run)

    def test_edge_a_bound_that_is_an_expression_is_refused(self):
        found = unbounded_test_steps(wf({"name": "t", "run": "cargo test", "timeout-minutes": "${{ env.T }}"}))
        self.assertEqual(found, ["j: t: runs a test suite with no timeout-minutes of its own"], "an expression cannot be checked")

    def test_edge_a_check_of_the_runner_is_not_a_suite(self):
        self.assertEqual(unbounded_test_steps(wf({"name": "c", "run": "scripts/nextest.sh check"})), [], "check only")

    def test_edge_a_step_with_uses_and_no_run(self):
        self.assertEqual(unbounded_test_steps(wf({"uses": "./.github/actions/nextest"})), [], "an action")


GOOD = {
    "steps": [
        {"name": "t", "timeout-minutes": 30, "run": "python3 -I scripts/ci_sampler.py \"$F\" &\ntrap 'kill $s' EXIT\nscripts/nextest.sh run --test formats \"postgres::\""},
        {"name": "u", "if": "always()", "uses": "actions/upload-artifact@abc # v7"},
    ]
}


class Sampler(unittest.TestCase):
    def test_success_a_good_job(self):
        self.assertEqual(sampler_problems(GOOD), [], "good")

    def test_failure_no_sampler(self):
        job = {"steps": [dict(GOOD["steps"][0], run="trap x EXIT\nscripts/nextest.sh run \"postgres::\""), GOOD["steps"][1]]}
        self.assertEqual(sampler_problems(job), ["the test step does not start scripts/ci_sampler.py"], "no sampler")

    def test_failure_the_sampler_after_the_tests(self):
        job = {"steps": [dict(GOOD["steps"][0], run="trap x EXIT\nscripts/nextest.sh run \"postgres::\"\npython3 -I scripts/ci_sampler.py f &"), GOOD["steps"][1]]}
        self.assertEqual(sampler_problems(job), ["the sampler starts after the tests"], "after")

    def test_failure_no_trap(self):
        job = {"steps": [dict(GOOD["steps"][0], run="python3 -I scripts/ci_sampler.py f &\nscripts/nextest.sh run \"postgres::\""), GOOD["steps"][1]]}
        self.assertEqual(sampler_problems(job), ["the test step does not end the sampler on exit"], "no trap")

    def test_failure_no_upload(self):
        self.assertEqual(sampler_problems({"steps": [GOOD["steps"][0]]}), ["no step after the tests uploads the samples"], "no upload")

    def test_failure_an_upload_only_on_success(self):
        job = {"steps": [GOOD["steps"][0], {"name": "u", "uses": "actions/upload-artifact@abc"}]}
        self.assertEqual(sampler_problems(job), ["the upload of the samples does not run when the tests fail or time out"], "on success only")

    def test_edge_no_postgresql_step(self):
        self.assertEqual(sampler_problems({"steps": [{"run": "cargo build"}]}), ["no step runs the PostgreSQL tests"], "none")

    def test_edge_an_upload_before_the_tests_does_not_count(self):
        job = {"steps": [GOOD["steps"][1], GOOD["steps"][0]]}
        self.assertEqual(sampler_problems(job), ["no step after the tests uploads the samples"], "before")


if __name__ == "__main__":
    unittest.main()
