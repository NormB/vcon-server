# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/check_build_paths.py: a release binary that names a
directory of the machine that built it is refused.

Run with: python3 -I scripts/test_check_build_paths.py
"""

import contextlib
import importlib.util
import io
import pathlib
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("check_build_paths", HERE / "check_build_paths.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


class TheRule(unittest.TestCase):
    def test_a_path_of_each_build_directory_is_found(self):
        for path in (
            "/tmp/build/out/lib",
            "/home/runner/.cargo/registry/src/a.rs",
            "/__w/vcon-server/vcon-server/target",
            "/github/home/.cargo",
            "/root/.rustup/toolchains",
        ):
            self.assertEqual(check.build_paths(b'\0DIR: "' + path.encode() + b'"\0'), [path], "a quoted path")
            self.assertEqual(check.build_paths(b"\0" + path.encode() + b"\0"), [path], "a path of its own")

    def test_what_a_server_names_itself_is_not_a_build_path(self):
        held = b"\0/tmp\0/var/tmp\0/usr/local/ssl\0/cargo/registry/src/a.rs\0/vcon-server/crates\0/srv/home/data\0"
        self.assertEqual(check.build_paths(held), [], "bare /tmp, mapped names and other directories")


class TheCommand(unittest.TestCase):
    def run_on(self, data):
        with tempfile.TemporaryDirectory() as directory:
            binary = pathlib.Path(directory) / "server"
            binary.write_bytes(data)
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
                status = check.main(["check_build_paths.py", str(binary)])
        return status, out.getvalue()

    def test_a_clean_binary_passes_and_one_with_a_path_fails(self):
        status, out = self.run_on(b"\x7fELF\0/usr/local/ssl\0")
        self.assertEqual(status, 0, out)
        status, out = self.run_on(b"\x7fELF\0/home/runner/work/a\0")
        self.assertEqual(status, 1, out)
        self.assertIn("names /home/runner/work/a", out, "the path is named")

    def test_a_file_that_is_no_binary_fails(self):
        status, out = self.run_on(b"")
        self.assertEqual(status, 1, out)
        self.assertIn("is no ELF file", out, "an empty file proves nothing")


if __name__ == "__main__":
    unittest.main()
