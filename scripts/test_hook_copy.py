# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/hook_copy.py: the copy equals its source after each run, and
a file that did not change keeps its time, which is what cargo reads.

Run with: python3 -I scripts/test_hook_copy.py
"""

import importlib.util
import os
import pathlib
import sys
import tempfile
import unittest

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("hook_copy", HERE / "hook_copy.py")
hook_copy = importlib.util.module_from_spec(spec)
spec.loader.exec_module(hook_copy)

OLD = 1_000_000_000


def tree(root, files):
    for name, text in files.items():
        path = pathlib.Path(root, name)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")


def read(root):
    return {str(p.relative_to(root)): p.read_text(encoding="utf-8") for p in pathlib.Path(root).rglob("*") if p.is_file()}


class Copy(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.a, self.b = pathlib.Path(held.name, "a"), pathlib.Path(held.name, "b")

    def first(self, files):
        """The copy of <files>, each with an old time, and a new source."""
        tree(self.a, files)
        hook_copy.sync(self.a, self.b)
        for path in self.b.rglob("*"):
            os.utime(path, (OLD, OLD), follow_symlinks=False)
        self.a = self.a.with_name("next")

    def test_only_a_file_that_changed_gets_a_new_time(self):
        self.first({"src/lib.rs": "one", "docs/page.md": "old"})
        tree(self.a, {"src/lib.rs": "one", "docs/page.md": "new"})
        self.assertEqual(hook_copy.sync(self.a, self.b), 1)
        self.assertEqual(read(self.b), {"src/lib.rs": "one", "docs/page.md": "new"})
        self.assertEqual((self.b / "src/lib.rs").stat().st_mtime, OLD)
        self.assertGreater((self.b / "docs/page.md").stat().st_mtime, OLD)

    def test_the_same_length_and_time_do_not_hide_a_change(self):
        self.first({"lib.rs": "one"})
        tree(self.a, {"lib.rs": "two"})
        os.utime(self.a / "lib.rs", (OLD, OLD))
        hook_copy.sync(self.a, self.b)
        self.assertEqual(read(self.b), {"lib.rs": "two"})

    def test_what_is_no_longer_staged_goes(self):
        self.first({"gone.rs": "x", "dir/gone.rs": "x", "kept.rs": "x"})
        tree(self.a, {"kept.rs": "x"})
        hook_copy.sync(self.a, self.b)
        self.assertEqual(read(self.b), {"kept.rs": "x"})

    def test_a_file_and_a_directory_change_places(self):
        self.first({"a": "file", "b/in": "x"})
        tree(self.a, {"a/in": "x", "b": "file"})
        hook_copy.sync(self.a, self.b)
        self.assertEqual(read(self.b), {"a/in": "x", "b": "file"})

    def test_the_mode_and_a_link_are_part_of_a_file(self):
        self.first({"run.sh": "x", "to": "x", "link": "x"})
        tree(self.a, {"run.sh": "x", "to": "x"})
        (self.a / "run.sh").chmod(0o755)
        (self.a / "link").symlink_to("to")
        hook_copy.sync(self.a, self.b)
        self.assertTrue(os.access(self.b / "run.sh", os.X_OK))
        self.assertEqual(os.readlink(self.b / "link"), "to")


if __name__ == "__main__":
    unittest.main()
