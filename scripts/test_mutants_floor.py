# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests of scripts/mutants_floor.py.

Run with: python3 -I scripts/test_mutants_floor.py
"""

import contextlib
import io
import pathlib
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import mutants_floor  # noqa: E402

KNOWN = "a.rs: replace < with <= in f"


def missed(line):
    return f"a.rs:{line}:9: replace < with <= in f"


class Floor(unittest.TestCase):
    def floor(self, accepted, found):
        out = io.StringIO()
        with tempfile.TemporaryDirectory() as directory, contextlib.redirect_stdout(out):
            paths = [pathlib.Path(directory, name) for name in ("accepted", "missed")]
            for path, lines in zip(paths, (accepted, found)):
                path.write_text("".join(f"{line}\n" for line in lines), encoding="utf-8")
            status = mutants_floor.main([str(path) for path in paths])
        return status, out.getvalue()

    def test_known_mutants_pass_wherever_they_moved(self):
        for accepted, found in [([], []), (["# a note", KNOWN], [missed(7)]), ([KNOWN, KNOWN], [missed(7), missed(70)])]:
            with self.subTest(accepted=accepted, found=found):
                self.assertEqual(self.floor(accepted, found)[0], 0)

    def test_a_new_mutant_fails_and_is_named(self):
        for accepted, found in [([], [missed(7)]), ([KNOWN], [missed(7), missed(8)]), ([KNOWN.replace("a.rs", "b.rs")], [missed(7)])]:
            with self.subTest(accepted=accepted, found=found):
                status, out = self.floor(accepted, found)
                self.assertEqual(status, 1)
                self.assertIn(f"::error::no test notices this change: {KNOWN}", out)

    def test_a_mutant_that_is_caught_now_is_named_and_passes(self):
        status, out = self.floor([KNOWN], [])
        self.assertEqual(status, 0)
        self.assertIn(f"not missed in this run: {KNOWN}", out)


if __name__ == "__main__":
    unittest.main()
