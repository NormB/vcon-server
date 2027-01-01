#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests of scripts/release_run.py: which run of main a release tag takes its
files from, and that it takes no others.

Run with: python3 -I scripts/test_release_run.py
"""

import importlib.util
import io
import pathlib
import sys
import tempfile
import unittest

import yaml

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("release_run", HERE / "release_run.py")
rr = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(rr)

SHA = "a" * 40
FILES = "vcon-server-0.7.5"
UNREADABLE = rr.proven_tree.Unreadable("HTTP 502")


def run(status="completed", conclusion="success", id=1, sha=SHA, branch="main", event="push"):
    return {"id": id, "status": status, "conclusion": conclusion, "head_sha": sha, "head_branch": branch, "event": event, "html_url": f"https://x/{id}"}


def job(name, conclusion="success"):
    return {"name": name, "conclusion": conclusion}


def artifact(name, expired=False):
    return {"name": name, "expired": expired}


PASSED = [job("version"), *map(job, rr.PROVING)]
EVERY = [artifact("build-x86_64-unknown-linux-gnu"), artifact(FILES)]


class FakeGitHub:
    """Gives each look at the runs in turn, the last one again and again."""

    def __init__(self, looks, artifacts=EVERY, jobs=PASSED):
        self.looks, self.artifacts, self.jobs = list(looks), artifacts, jobs

    def pages(self, path, key, **query):
        if key == "artifacts":
            return self.artifacts
        if key == "jobs":
            assert query == {"filter": "latest"}, query
            return self.jobs
        look = self.looks.pop(0) if len(self.looks) > 1 else self.looks[0]
        if isinstance(look, Exception):
            raise look
        return look


class Find(unittest.TestCase):
    def find(self, looks, artifacts=EVERY, max_wait=60, jobs=PASSED):
        self.slept, self.out, now = [], io.StringIO(), [0]

        def sleep(s):
            self.slept.append(s)
            now[0] += s

        return rr.find(FakeGitHub(looks, artifacts, jobs), SHA, FILES, max_wait, 20, clock=lambda: now[0], sleep=sleep, out=self.out)

    def test_the_successful_run_of_the_commit_on_main_is_taken(self):
        self.assertEqual(self.find([[run(id=7)]]), 7)
        self.assertEqual(self.slept, [])

    def test_a_run_still_going_is_waited_for(self):
        self.assertEqual(self.find([[run("queued", None)], [run("in_progress", None)], [run()]]), 1)
        self.assertEqual(self.slept, [20, 20])

    def test_a_run_that_does_not_end_in_time_is_not_taken(self):
        self.assertIsNone(self.find([[run("in_progress", None)]]))
        self.assertEqual(sum(self.slept), 60)

    def test_a_run_that_failed_is_not_waited_for(self):
        for red in ("failure", "cancelled", "timed_out", "skipped"):
            self.assertIsNone(self.find([[run(conclusion=red)]]), red)
            self.assertEqual(self.slept, [])

    def test_the_newest_run_decides(self):
        self.assertIsNone(self.find([[run(id=1), run(id=2, conclusion="failure")]]))

    def test_another_commit_branch_or_event_is_not_taken(self):
        for other in (run(sha="c" * 40), run(branch="v0.7.5"), run(branch="release/0.7.5", event="pull_request"), run(event="workflow_dispatch")):
            self.assertIsNone(self.find([[other]]), other)

    def test_the_files_of_this_version_must_still_be_there(self):
        for held in ([], [artifact(FILES, expired=True)], [artifact("vcon-server-0.7.4")]):
            self.assertIsNone(self.find([[run()]], held), held)

    def test_a_green_attempt_that_ran_nothing_does_not_vouch_for_the_files_of_an_earlier_one(self):
        # As run 51922345530: the second attempt is green, every artifact is
        # the first one's, which failed.
        self.assertIsNone(self.find([[run()]], jobs=[job("version"), *(job(n, "skipped") for n in rr.PROVING)]))
        self.assertIn("latest attempt", self.out.getvalue())
        self.assertIsNone(self.find([[run()]], jobs=[job("version")]))

    def test_each_proving_job_must_have_passed(self):
        for name in rr.PROVING:
            for conclusion in ("skipped", "failure", "cancelled", None):
                jobs = [job(n, conclusion if n == name else "success") for n in rr.PROVING]
                self.assertIsNone(self.find([[run()]], jobs=jobs), (name, conclusion))

    def test_the_proving_jobs_are_named_as_release_yml_names_them(self):
        # Another name there, and every tag would build all again.
        jobs = yaml.safe_load((HERE.parent / ".github/workflows/release.yml").read_text())["jobs"]
        tried = [jobs["smoke"]["name"].replace("${{ matrix.target }}", leg["target"]) for leg in jobs["smoke"]["strategy"]["matrix"]["include"]]
        tried += [jobs["image-try"]["name"].replace("${{ matrix.arch }}", leg["arch"]) for leg in jobs["image-try"]["strategy"]["matrix"]["include"]]
        self.assertEqual(sorted(rr.PROVING), sorted([jobs["reproduced"]["name"], *tried, jobs["attest"]["name"]]))

    def test_an_answer_that_cannot_be_read_is_asked_again_and_then_gives_none(self):
        self.assertEqual(self.find([UNREADABLE, [run()]]), 1)
        self.assertIsNone(self.find([UNREADABLE]))

    def test_the_output_is_the_run_or_empty(self):
        with tempfile.TemporaryDirectory() as d:
            for looks, want in (([[run(id=7)]], "run=7\n"), ([[]], "run=\n")):
                path = pathlib.Path(d, "out")
                path.write_text("")
                code = rr.main(["release_run.py", "o/r", SHA, FILES, "--github-output", str(path)], github=lambda repo: FakeGitHub(looks), out=io.StringIO())
                self.assertEqual((code, path.read_text()), (0, want))


if __name__ == "__main__":
    unittest.main()
