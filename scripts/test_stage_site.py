# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/stage_site.py: the site publishes files that are built and
tracked elsewhere (crates/vcon-server/openapi.json), and the site's builds
copy each one into the website's static/ directory, so the repository holds
one copy of each; and the footer's version is the one in Cargo.toml.

Run with: python3 -I scripts/test_stage_site.py
"""

import importlib.util
import pathlib
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
SCRIPT = HERE / "stage_site.py"
spec = importlib.util.spec_from_file_location("stage_site", SCRIPT)
stage_site = importlib.util.module_from_spec(spec)
spec.loader.exec_module(stage_site)

OPENAPI = ROOT / "crates/vcon-server/openapi.json"


def run(*args):
    return subprocess.run(
        [sys.executable, "-I", str(SCRIPT), *args],
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


class Website(unittest.TestCase):
    """A website directory of the test's own, with a static/ directory."""

    def setUp(self):
        self.dir = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.dir)
        self.site = self.dir / "website"
        (self.site / "static").mkdir(parents=True)


class Success(Website):
    def test_it_copies_the_compiled_openapi_description_byte_for_byte(self):
        stage_site.stage(self.site)
        staged = self.site / "static/openapi.json"
        self.assertEqual(
            staged.read_bytes(),
            OPENAPI.read_bytes(),
            "the staged description is the crate's",
        )

    def test_it_replaces_a_stale_copy(self):
        stale = self.site / "static/openapi.json"
        stale.write_text("{}\n")
        stage_site.stage(self.site)
        self.assertEqual(stale.read_bytes(), OPENAPI.read_bytes(), "the stale copy is replaced")

    def test_it_returns_each_path_it_wrote(self):
        written = stage_site.stage(self.site)
        self.assertEqual(
            written, [self.site / "static/openapi.json", self.site / "data/release.toml"], "the paths written"
        )

    def test_the_release_named_is_the_workspaces_version(self):
        (self.site / "data").mkdir()
        release = self.site / "data/release.toml"
        release.write_text('version = "0.0.1"\n')
        stage_site.stage(self.site)
        workspace = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
        self.assertEqual(
            tomllib.loads(release.read_text()), {"version": workspace}, "a stale version is replaced"
        )

    def test_the_command_line_stages_into_the_directory_named(self):
        done = run(str(self.site))
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(
            (self.site / "static/openapi.json").read_bytes(),
            OPENAPI.read_bytes(),
            "the command line staged the description",
        )

    def test_a_second_run_leaves_the_same_bytes(self):
        stage_site.stage(self.site)
        stage_site.stage(self.site)
        self.assertEqual(
            (self.site / "static/openapi.json").read_bytes(),
            OPENAPI.read_bytes(),
            "staging twice is staging once",
        )


class Failure(Website):
    def test_a_directory_without_static_is_refused(self):
        shutil.rmtree(self.site / "static")
        with self.assertRaises(SystemExit, msg="no static/ directory is an error"):
            stage_site.stage(self.site)
        self.assertFalse((self.site / "static").exists(), "nothing was created")

    def test_the_command_line_refuses_a_missing_directory_with_a_message(self):
        done = run(str(self.dir / "absent"))
        self.assertNotEqual(done.returncode, 0, "a missing website directory fails")
        self.assertIn("static", done.stderr, "the message names the static/ directory")

    def test_the_command_line_needs_exactly_one_argument(self):
        done = run()
        self.assertEqual(done.returncode, 2, done.stderr)
        done = run(str(self.site), str(self.site))
        self.assertEqual(done.returncode, 2, done.stderr)


class Edge(Website):
    def test_every_staged_source_exists(self):
        self.assertTrue(stage_site.STAGED, "at least one file is staged")
        for name, source in stage_site.STAGED.items():
            self.assertTrue(source.is_file(), f"{name}: {source} exists")

    def test_every_destination_is_a_plain_name_inside_static(self):
        for name in stage_site.STAGED:
            self.assertEqual(pathlib.PurePosixPath(name).name, name, f"{name} has no directory part")
            self.assertNotIn(name, ("", ".", ".."), f"{name!r} is a file name")

    def test_a_static_that_is_a_file_is_refused(self):
        shutil.rmtree(self.site / "static")
        (self.site / "static").write_text("not a directory\n")
        with self.assertRaises(SystemExit, msg="static/ must be a directory"):
            stage_site.stage(self.site)
        self.assertEqual(
            (self.site / "static").read_text(), "not a directory\n", "the file is left as it was"
        )

    def test_a_relative_website_path_is_read_from_the_current_directory(self):
        done = subprocess.run(
            [sys.executable, "-I", str(SCRIPT), "website"],
            cwd=self.dir,
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertTrue((self.site / "static/openapi.json").is_file(), "staged under ./website")


if __name__ == "__main__":
    unittest.main()
