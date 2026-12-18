# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests of scripts/ci_full_gate.py, the release gate on `CI full success`,
and of the step of release.yml that runs it.

Run with: python3 -I scripts/test_ci_full_gate.py
"""

import importlib.util
import io
import json
import pathlib
import subprocess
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


class Verdict(unittest.TestCase):
    def test_a_success_passes(self):
        self.assertEqual(gate.verdict([run()])[0], "pass")

    def test_a_success_beside_an_older_failure_passes(self):
        # A failed run, then its rerun that passed.
        self.assertEqual(gate.verdict([run(conclusion="failure", id=1), run(id=2)])[0], "pass")

    def test_no_check_yet_waits(self):
        self.assertEqual(gate.verdict([])[0], "wait")

    def test_a_running_check_waits(self):
        self.assertEqual(gate.verdict([run(status="in_progress", conclusion=None)])[0], "wait")

    def test_a_failure_with_a_rerun_in_progress_waits(self):
        self.assertEqual(gate.verdict([run(conclusion="failure"), run(status="queued", conclusion=None, id=2)])[0], "wait")

    def test_only_failures_fail(self):
        state, why = gate.verdict([run(conclusion="failure", id=1, at="2026-12-17T09:00:00Z"), run(conclusion="cancelled", id=2)])
        self.assertEqual(state, "fail")
        self.assertIn("cancelled", why, "the newest ending is named")

    def test_a_skipped_check_does_not_pass(self):
        # A skipped aggregator would pass a ruleset; it must not pass here.
        self.assertEqual(gate.verdict([run(conclusion="skipped")])[0], "fail")

    def test_another_apps_check_of_that_name_does_not_count(self):
        self.assertEqual(gate.verdict([run(app="someone-else")])[0], "wait")

    def test_another_check_does_not_count(self):
        self.assertEqual(gate.verdict([run(name="CI success")])[0], "wait")


class Clock:
    def __init__(self):
        self.now = 0.0
        self.slept = []

    def __call__(self):
        return self.now

    def sleep(self, s):
        self.slept.append(s)
        self.now += s


class Wait(unittest.TestCase):
    def go(self, answers, max_wait=300, poll=60):
        clock, out, err = Clock(), io.StringIO(), io.StringIO()
        answers = list(answers)
        reads = []

        def read(repo, sha):
            reads.append((repo, sha))
            return answers.pop(0) if len(answers) > 1 else answers[0]

        code = gate.wait("NormB/vcon-server", SHA, max_wait, poll, read=read, clock=clock, sleep=clock.sleep, out=out, err=err)
        return code, clock, out.getvalue(), err.getvalue(), reads

    def test_it_waits_for_the_run_to_pass(self):
        code, clock, out, _, reads = self.go([[], [run(status="in_progress", conclusion=None)], [run()]])
        self.assertEqual(code, 0)
        self.assertEqual(clock.slept, [60, 60])
        self.assertEqual(reads[0], ("NormB/vcon-server", SHA))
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
        code, _, _, _, reads = self.go([None, [run()]])
        self.assertEqual((code, len(reads)), (0, 2))

    def test_unreadable_until_the_end_refuses(self):
        code, _, _, err, _ = self.go([None], max_wait=60)
        self.assertEqual(code, 1)
        self.assertIn("could not be read", err)


class Reading(unittest.TestCase):
    def test_the_query_names_the_check_and_the_answer_is_read(self):
        seen = []

        def fake(cmd, **kw):
            seen.append(cmd)
            return subprocess.CompletedProcess(cmd, 0, json.dumps({"total_count": 1, "check_runs": [run()]}), "")

        runs = gate.read_check_runs("NormB/vcon-server", SHA, run=fake, err=io.StringIO())
        self.assertEqual(runs, [run()])
        self.assertEqual(seen[0][:2], ["gh", "api"])
        self.assertIn(f"repos/NormB/vcon-server/commits/{SHA}/check-runs?check_name=CI+full+success", seen[0][2])

    def test_a_failed_read_is_none(self):
        def fake(cmd, **kw):
            return subprocess.CompletedProcess(cmd, 1, "", "gh: Not Found (HTTP 404)")

        err = io.StringIO()
        self.assertIsNone(gate.read_check_runs("NormB/vcon-server", SHA, run=fake, err=err))
        self.assertIn("404", err.getvalue())

    def test_bad_arguments_exit_2(self):
        err = io.StringIO()
        self.assertEqual(gate.main(["ci_full_gate.py", "wait", "r", SHA, "--poll", "0"], err=err), 2)


class TheReleaseWorkflow(unittest.TestCase):
    """release.yml's version job runs the gate for a tag, before any build."""

    def test_the_version_job_runs_the_gate_on_the_tagged_commit(self):
        import yaml

        wf = yaml.safe_load((HERE.parent / ".github/workflows/release.yml").read_text(encoding="utf-8"))
        version = wf["jobs"]["version"]
        steps = [s for s in version["steps"] if "scripts/ci_full_gate.py wait" in str(s.get("run", ""))]
        self.assertEqual(len(steps), 1, "one step runs the gate")
        step = steps[0]
        self.assertIn('"$GITHUB_SHA"', step["run"])
        self.assertIn("refs/tags/", str(step.get("if", "")), "only a tag is held to it")
        self.assertEqual((version.get("permissions") or {}).get("checks"), "read")
        self.assertGreater(version["timeout-minutes"], gate.DEFAULT_MAX_WAIT // 60, "the job outlasts the wait")
        for job in wf["jobs"].values():
            if job is not version:
                needs = job.get("needs") or []
                needs = [needs] if isinstance(needs, str) else needs
                self.assertTrue(needs, "every other job comes after the version job")


if __name__ == "__main__":
    unittest.main()
