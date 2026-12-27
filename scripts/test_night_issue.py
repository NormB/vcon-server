#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests of scripts/night_issue.py, with gh a stand-in.

Run with: python3 -I scripts/test_night_issue.py
"""

import contextlib
import importlib.util
import io
import json
import pathlib
import sys
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("night_issue", HERE / "night_issue.py")
ni = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ni)

ENV = {"GITHUB_REPOSITORY": "o/r", "GITHUB_SHA": "abc", "GITHUB_SERVER_URL": "https://github.com", "GITHUB_RUN_ID": "5"}


class Report(unittest.TestCase):
    def report(self, issues, what=lambda run: ni.failed("Kani", ENV, run=run)):
        ran = []

        def run(cmd):
            ran.append(cmd)
            return json.dumps(issues) if cmd[1] == "api" else "https://github.com/o/r/issues/9\n"

        return what(run), ran

    def test_the_first_red_night_opens_an_issue_that_names_the_run(self):
        said, ran = self.report([{"number": 3, "title": "Nightly Sanitizers failed"}])
        self.assertEqual(ran[1][:3], ["gh", "issue", "create"])
        self.assertIn("Nightly Kani failed", ran[1])
        self.assertIn("https://github.com/o/r/actions/runs/5", ran[1][-1])
        self.assertIn("issues/9", said)

    def test_the_next_one_comments_on_it(self):
        _, ran = self.report([{"number": 4, "title": "Nightly Kani failed"}])
        self.assertEqual(ran[1][:4], ["gh", "issue", "comment", "4"])

    def test_a_pull_request_of_that_title_is_no_issue(self):
        _, ran = self.report([{"number": 4, "title": "Nightly Kani failed", "pull_request": {}}])
        self.assertEqual(ran[1][:3], ["gh", "issue", "create"])

    def test_a_better_count_opens_one_issue_with_the_new_baseline_and_updates_it(self):
        better = lambda run: ni.better('{"metrics": 1}\n', ENV, run=run)
        _, ran = self.report([{"number": 4, "title": "Nightly CI full failed"}], better)
        self.assertEqual(ran[1][:3], ["gh", "issue", "create"])
        self.assertIn('```json\n{"metrics": 1}\n```', ran[1][-1])
        self.assertIn("https://github.com/o/r/actions/runs/5", ran[1][-1])
        said, again = self.report([{"number": 6, "title": ni.BETTER}], better)
        self.assertEqual(again[1][:4], ["gh", "issue", "edit", "6"])
        self.assertEqual(again[1][-1], ran[1][-1], "the text of this night, not one comment a night")
        self.assertIn("#6", said)

    def test_wrong_arguments_exit_2(self):
        for wrong in ([], [""], ["--baseline"], ["--baseline", ""], ["Kani", "more"]):
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(ni.main(["night_issue.py", *wrong]), 2, wrong)


if __name__ == "__main__":
    unittest.main()
