#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests of when the slow checks run: the workflows of ci_full_gate.NIGHTS
run every night on main and by hand, never on a push, and on a pull request
only when it changes the code they check. Each path list is held to the
source, so code that gains `unsafe`, a proof or a fuzz target is not left
to the night without anyone noticing.

Run with: python3 -I scripts/test_heavy_checks.py (needs PyYAML).
"""

import fnmatch
import importlib.util
import pathlib
import re
import sys
import tomllib
import unittest

import yaml

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
_spec = importlib.util.spec_from_file_location("ci_full_gate", HERE / "ci_full_gate.py")
gate = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(gate)

UNSAFE = re.compile(r"\bunsafe\s*(\{|fn\b|impl\b|extern\b)")
PROOF = re.compile(r"#\[kani::proof\]")
MIRI = re.compile(r"for module in ([a-z_ ]+); do")
# failure() is false after a job that its time limit cancelled.
NIGHT_IF = "always() && github.event_name == 'schedule' && (contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled'))"
CALL = re.compile(r"\b(vcon|vcon_server)::([a-z_]+)(?:::([a-z_]+))?")


def workflow(name):
    return yaml.safe_load((ROOT / ".github" / "workflows" / name).read_text(encoding="utf-8"))


def paths(name):
    return workflow(name)[True]["pull_request"]["paths"]


def matched(path, patterns):
    """GitHub's reading of the patterns used here: `dir/**` or a file."""
    assert all("*" not in p.removesuffix("/**") and not p.startswith("!") for p in patterns), patterns
    return any(fnmatch.fnmatchcase(path, p) for p in patterns)


def code(text):
    return "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))


def sources(pattern):
    """The files under crates/*/src whose code matches `pattern`."""
    files = sorted(f for f in ROOT.glob("crates/*/src/**/*.rs"))
    return [str(f.relative_to(ROOT)) for f in files if pattern.search(code(f.read_text(encoding="utf-8")))]


def module_file(crate, first, second):
    """The file under crates/ that holds the deepest module of a path."""
    src = f"crates/{crate.replace('_', '-')}/src"
    tried = [f"{src}/{first}/{second}.rs"] if second else []
    return next((p for p in [*tried, f"{src}/{first}.rs"] if (ROOT / p).is_file()), None)


class WhenTheyRun(unittest.TestCase):
    def test_every_night_and_by_hand_never_on_a_push(self):
        for name in gate.NIGHTS:
            on = workflow(name)[True]
            self.assertEqual(set(on), {"pull_request", "schedule", "workflow_dispatch"}, name)
            self.assertRegex(on["schedule"][0]["cron"], r"^\d+ \d+ \* \* \*$", f"{name}: every night")
            self.assertEqual(set(on["pull_request"]), {"paths"}, name)
            self.assertIn(f".github/workflows/{name}", paths(name))

    def test_a_red_night_is_reported_whichever_job_failed(self):
        for name in (*gate.NIGHTS, "ci-full.yml", "codeql.yml", "mutants.yml"):
            jobs = workflow(name)["jobs"]
            night = jobs["night"]
            self.assertEqual(night["if"], NIGHT_IF, name)
            needed, todo = set(), list(night["needs"])
            while todo:
                job = todo.pop()
                needed.add(job)
                needs = jobs[job].get("needs") or []
                todo += [needs] if isinstance(needs, str) else needs
            # `faster` reports no fault, and its own failure is none.
            self.assertEqual(needed, set(jobs) - {"night", "faster"}, name)
            self.assertTrue(any("scripts/night_issue.py" in str(s.get("run")) for s in night["steps"]), name)

    def test_a_run_of_main_is_not_cancelled_by_the_next(self):
        for name in gate.NIGHTS:
            self.assertEqual(workflow(name)["concurrency"]["cancel-in-progress"], "${{ github.event_name == 'pull_request' }}", name)


# The commit hook's own tests run this file in a small repository with another
# crate in the server's place (scripts/test-hooks.sh). It has none of the code
# these checks are for. In this repository a file that is gone is a finding.
PACKAGE = tomllib.loads((ROOT / "crates/vcon-server/Cargo.toml").read_text(encoding="utf-8"))["package"]["name"]


@unittest.skipUnless(PACKAGE == "vcon-server", f"the crate here is {PACKAGE}, not the server")
class WhatTheyCheck(unittest.TestCase):
    def held(self, files, name, least):
        self.assertGreaterEqual(len(files), least, "a reading that lost the source cannot pass")
        self.assertEqual([f for f in files if not matched(f, paths(name))], [], f"{name} does not run when these change")

    def test_the_sanitizers_run_when_unsafe_code_changes(self):
        self.held(sources(UNSAFE), "sanitizers.yml", 9)

    def test_miri_runs_when_a_module_it_runs_changes(self):
        found = MIRI.search((ROOT / ".github/workflows/sanitizers.yml").read_text(encoding="utf-8"))
        self.held([f"crates/vcon-server/src/{m}.rs" for m in found.group(1).split()], "sanitizers.yml", 2)

    def test_kani_runs_when_a_proof_or_the_module_it_is_of_changes(self):
        proofs = sources(PROOF)
        self.held(proofs + [str(pathlib.PurePosixPath(p).parent) + ".rs" for p in proofs if not p.endswith("/src/proofs.rs")], "kani.yml", 5)

    def test_the_fuzzer_runs_when_a_module_its_targets_call_changes(self):
        text = "\n".join(code(f.read_text(encoding="utf-8")) for f in sorted(ROOT.glob("fuzz/fuzz_targets/*.rs")))
        files = {module_file(*m) for m in CALL.findall(text)}
        self.held(sorted(f for f in files if f), "clusterfuzzlite.yml", 15)

    def test_every_fuzz_target_has_a_plant_that_still_applies(self):
        # The plants run at night. A change that moves the line one goes
        # before, or adds a target with none, must fail before it lands.
        lines = [p.split("\t") for p in (ROOT / "fuzz/plants.txt").read_text(encoding="utf-8").splitlines() if p and not p.startswith("#")]
        targets = {b["name"] for b in tomllib.loads((ROOT / "fuzz/Cargo.toml").read_text(encoding="utf-8"))["bin"]}
        self.assertEqual({target for target, _, _ in lines}, targets)
        for target, file, anchor in lines:
            found = [l for l in (ROOT / file).read_text(encoding="utf-8").splitlines() if l.strip() == anchor]
            self.assertEqual(len(found), 1, f"{target}: {len(found)} lines of {file} read {anchor!r}")

    def test_a_path_that_no_longer_exists_is_found(self):
        for name in gate.NIGHTS:
            gone = [p for p in paths(name) if not (ROOT / p.removesuffix("/**")).exists()]
            self.assertEqual(gone, [], name)


if __name__ == "__main__":
    unittest.main()
