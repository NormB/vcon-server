# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/check_bundled_openssl.py: the OpenSSL a build bundles is
named from the lockfiles, is one the table allows, and is refused from 60
days before its branch's support ends.

The rules are tested on made-up lockfiles and a given day; the tracked ones
are judged by the script itself, in the commit hook and in CI.

Run with: python3 -I scripts/test_check_bundled_openssl.py
"""

import contextlib
import datetime as dt
import importlib.util
import io
import pathlib
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("check_bundled_openssl", HERE / "check_bundled_openssl.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

TABLE = """read = 2026-12-22
[branches."4.0"]
oldest = "4.0.4"
supported_until = 2027-05-14
[branches."4.1"]
oldest = "4.1.1"
supported_until = 2027-11-23
"""
TODAY = dt.date(2026, 12, 22)


def lock(crate):
    """A lockfile that holds openssl-src `crate`, or none of it."""
    text = '[[package]]\nname = "openssl-sys"\nversion = "0.9.119"\n'
    return text + (f'\n[[package]]\nname = "openssl-src"\nversion = "{crate}"\n' if crate else "")


def text_of(version, date="1 Dec 2026"):
    return b"\0OpenSSL " + version.encode() + b" " + date.encode() + b"\0"


class TheCheck(unittest.TestCase):
    def run_on(self, workspace, fuzz, today=TODAY, binary=None):
        """(exit status, what it printed) on a tree with these lockfiles."""
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            (root / "fuzz").mkdir()
            (root / "scripts").mkdir()
            (root / "Cargo.lock").write_text(lock(workspace), encoding="utf-8")
            (root / "fuzz/Cargo.lock").write_text(lock(fuzz), encoding="utf-8")
            (root / check.TABLE).write_text(TABLE, encoding="utf-8")
            argv = ["--root", str(root)]
            if binary is not None:
                (root / "server").write_bytes(binary)
                argv += ["--binary", str(root / "server")]
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
                status = check.main(argv, today)
        return status, out.getvalue()

    def refused(self, why, *args, **kwargs):
        status, out = self.run_on(*args, **kwargs)
        self.assertEqual(status, 1, out)
        self.assertIn(why, out, "the refusal says why")

    def test_a_supported_openssl_is_named_with_its_dates(self):
        status, out = self.run_on("400.0.3+4.0.4", "400.0.3+4.0.4")
        self.assertEqual(status, 0, out)
        self.assertEqual(
            out,
            "check_bundled_openssl: openssl-src 400.0.3+4.0.4: OpenSSL 4.0.4, branch 4.0 supported "
            "until 2027-05-14; this check fails from 2027-03-15\n",
            "the version, the end of support and the day this starts to fail",
        )

    def test_it_fails_from_60_days_before_the_end_of_support(self):
        pinned = ("400.0.3+4.0.4", "400.0.3+4.0.4")
        status, out = self.run_on(*pinned, today=dt.date(2027, 3, 14))
        self.assertEqual(status, 0, f"61 days are left: {out}")
        self.refused("ends on 2027-05-14, 60 days from now", *pinned, today=dt.date(2027, 3, 15))
        self.refused("ends on 2027-05-14, 0 days from now", *pinned, today=dt.date(2027, 5, 14))
        self.refused("ended on 2027-05-14", *pinned, today=dt.date(2027, 5, 15))

    def test_a_branch_the_table_does_not_list_is_refused(self):
        self.refused("branch 3.6 is not in", "300.6.1+3.6.3", "300.6.1+3.6.3")

    def test_a_release_without_the_branch_s_fixes_is_refused(self):
        self.refused("OpenSSL 4.1.0 is older than 4.1.1", "400.1.0+4.1.0", "400.1.0+4.1.0")

    def test_each_branch_of_the_tracked_table_is_read(self):
        text = (check.REPO / check.TABLE).read_text(encoding="utf-8")
        named = [line for line in text.splitlines() if line.startswith("[branches.")]
        self.assertEqual(len(check.ROW.findall(text)), len(named), f"a branch is written otherwise: {named}")
        self.assertTrue(named, "the table has branches")

    def test_patch_releases_compare_as_numbers(self):
        status, out = self.run_on("400.0.9+4.0.10", "400.0.9+4.0.10")
        self.assertEqual(status, 0, f"4.0.10 is newer than 4.0.4: {out}")

    def test_lockfiles_that_differ_are_refused(self):
        self.refused("different versions of openssl-src: 400.0.3+4.0.4 in Cargo.lock; 400.1.1+4.1.1 in fuzz/Cargo.lock", "400.0.3+4.0.4", "400.1.1+4.1.1")

    def test_no_openssl_src_or_one_that_names_no_release_is_refused(self):
        self.refused("cannot be named", None, None)
        self.refused("does not name the OpenSSL release", "400.0.3", "400.0.3")

    def test_a_binary_must_hold_the_locked_version_and_no_other(self):
        pinned = ("400.0.3+4.0.4", "400.0.3+4.0.4")
        status, out = self.run_on(*pinned, binary=b"\x7fELF" + text_of("4.0.4"))
        self.assertEqual(status, 0, out)
        self.refused("holds OpenSSL 3.6.3, not OpenSSL 4.0.4", *pinned, binary=text_of("3.6.3", "9 Jun 2026"))
        self.refused("holds OpenSSL 3.6.3, 4.0.4, not", *pinned, binary=text_of("3.6.3") + text_of("4.0.4"))
        self.refused("holds no OpenSSL version text", *pinned, binary=b"\x7fELF")


if __name__ == "__main__":
    unittest.main()
