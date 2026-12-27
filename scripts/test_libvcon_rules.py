# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/libvcon_rules.py on output that keeps each rule and on
output that breaks it.

Run with: python3 -I scripts/test_libvcon_rules.py
"""

import importlib.util
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("libvcon_rules", HERE / "libvcon_rules.py")
rules = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rules)

# As cbindgen writes vcon.h, shortened: a comment that names a function, a type
# that is no function, and one declaration of each form.
HEADER = """/**
 * Bytes to give back with vcon_free.
 */
typedef struct {
  char *data;
} vcon_buf;

int vcon_check(const vcon_check_opts *opts,
               vcon_error *error);

int vcon_build(const vcon_call *call, vcon_buf *out, vcon_error *error);

int vcon_make_uuid(uint64_t unix_ms, uint16_t seq, vcon_str host, char out[37]);

void vcon_free(vcon_buf *buf);

const char *vcon_version(void);
"""
NAMES = ["vcon_build", "vcon_check", "vcon_free", "vcon_make_uuid", "vcon_version"]


def nm(names):
    return "".join(f"00000000000{i:05x} T {name}\n" for i, name in enumerate(names))


class Symbols(unittest.TestCase):
    def test_the_functions_of_the_header_and_no_other(self):
        self.assertEqual(rules.symbols(HEADER, nm(NAMES)), [])

    def test_an_export_more_or_less_is_named(self):
        self.assertEqual(rules.symbols(HEADER, nm([*NAMES, "rust_eh_personality"])), ["rust_eh_personality is exported and not in the header"])
        self.assertEqual(rules.symbols(HEADER, nm(NAMES[1:])), ["vcon_build is in the header and not exported"])

    def test_a_header_of_nothing_is_refused(self):
        self.assertTrue(rules.symbols("", ""))


def dynamic(libraries, soname):
    lines = [f" 0x0000000000000001 (NEEDED)             Shared library: [{name}]\n" for name in libraries]
    return "".join(lines) + f" 0x000000000000000e (SONAME)             Library soname: [{soname}]\n"


class Needed(unittest.TestCase):
    def test_the_c_library_and_libgcc_alone(self):
        for loader in ("ld-linux-x86-64.so.2", "ld-linux-aarch64.so.1"):
            self.assertEqual(rules.needed("0.1.0", dynamic(["libgcc_s.so.1", "libc.so.6", loader], "libvcon.so.0.1")), [])

    def test_another_library_is_named(self):
        self.assertEqual(rules.needed("0.1.0", dynamic(["libc.so.6", "libssl.so.4"], "libvcon.so.0.1")), ["it needs libssl.so.4"])

    def test_the_soname_follows_the_version(self):
        for version, soname in [("0.1.7", "libvcon.so.0.1"), ("0.2.0", "libvcon.so.0.2"), ("1.4.2", "libvcon.so.1")]:
            self.assertEqual(rules.needed(version, dynamic(["libc.so.6"], soname)), [], version)
        self.assertTrue(rules.needed("0.2.0", dynamic(["libc.so.6"], "libvcon.so.0.1")))
        self.assertTrue(rules.needed("0.1.0", ""), "no output at all")


def trace(*calls):
    return "".join(f"4711  {call}\n" for call in ["openat(AT_FDCWD, \"/etc/x\") = 3", "getppid() = 1", *calls, "getppid() = 1", "write(1, \"ok\", 2) = 2"])


class Quiet(unittest.TestCase):
    def test_memory_is_taken_and_given_back(self):
        calls = ["brk(0x1) = 0x1", "mmap(NULL, 1, PROT_READ, MAP_PRIVATE|MAP_ANONYMOUS, -1, 0) = 0x2", "munmap(0x2, 1) = 0", "mremap(0x2, 1, 2, MREMAP_MAYMOVE) = 0x3"]
        self.assertEqual(rules.quiet(trace(*calls)), [])

    def test_each_side_effect_is_named(self):
        for call in ["openat(AT_FDCWD, \"/x\", O_RDONLY) = 3", "socket(AF_INET, SOCK_STREAM, 0) = 3", "clone3({flags=CLONE_VM}, 88) = 9",
                     "clock_nanosleep(CLOCK_REALTIME, 0, {}, NULL) = 0", "getrandom(\"\", 8, 0) = 8", "futex(0x1, FUTEX_WAKE, 1) = 0",
                     "mmap(NULL, 1, PROT_READ, MAP_PRIVATE, 3, 0) = 0x2", "write(2, \"x\", 1) = 1", "--- SIGCHLD {} ---"]:
            self.assertEqual(len(rules.quiet(trace(call))), 1, call)

    def test_a_trace_without_its_marks_is_refused(self):
        self.assertTrue(rules.quiet("4711  brk(0x1) = 0x1\n"))
        self.assertTrue(rules.quiet(trace("getppid() = 1")))


GROWN = """        in pointed to type 'struct vcon::vcon_error':
          type size changed from 3840 to 3904 (in bits)
          1 data member insertion:
            'u64 more', at offset 3840 (in bits)
"""
PADDED = """        in pointed to type 'struct vcon::vcon_error':
          type size hasn't changed
          1 data member insertion:
            'i32 more', at offset 3808 (in bits)
"""


class Abi(unittest.TestCase):
    def test_a_change_needs_a_new_soname(self):
        self.assertEqual(rules.abi(0, "a.so.0.1", "a.so.0.1", ""), [])
        for status in (4, 8, 12):
            self.assertTrue(rules.abi(status, "a.so.0.1", "a.so.0.1", ""), status)
            self.assertEqual(rules.abi(status, "a.so.0.1", "a.so.0.2", ""), [], status)

    def test_a_structure_grows_only_when_its_size_does(self):
        self.assertEqual(rules.abi(0, "a.so.0.1", "a.so.0.1", GROWN), [])
        self.assertTrue(rules.abi(0, "a.so.0.1", "a.so.0.1", PADDED))
        self.assertTrue(rules.abi(0, "a.so.0.1", "a.so.0.1", GROWN + PADDED))
        self.assertEqual(rules.abi(0, "a.so.0.1", "a.so.0.2", PADDED), [], "a new soname")

    def test_a_comparison_that_failed_is_no_pass(self):
        for status in (1, 2, 3, 5):
            self.assertTrue(rules.abi(status, "a.so.0.1", "a.so.0.2", ""), status)
        self.assertTrue(rules.abi(0, "", "", ""), "no soname")


class Version(unittest.TestCase):
    def test_a_changed_library_needs_a_higher_version(self):
        for path in ("crates/vcon/src/read.rs", "crates/vcon/src/rules/checks.rs", "crates/vcon/Cargo.toml",
                     "crates/vcon-capi/src/lib.rs", "crates/vcon-capi/assets/vcon.h"):
            found = rules.version("v0.7.3", "0.1.0", "0.1.0", f"{path}\n")
            self.assertEqual(len(found), 1, path)
            self.assertIn(path, found[0], "the message names the file")
            for raised in ("0.1.1", "0.2.0", "1.0.0"):
                self.assertEqual(rules.version("v0.7.3", "0.1.0", raised, f"{path}\n"), [], f"{path}, {raised}")

    def test_what_is_not_in_the_library_needs_none(self):
        aside = ["crates/vcon/README.md", "crates/vcon/tests/bounded_work.rs", "crates/vcon/src/verify/tests.rs",
                 "crates/vcon/src/verify/tests/rfc9964.rs", "crates/vcon/src/ietf_examples.rs", "crates/vcon/src/proofs.rs",
                 "crates/vcon-capi/src/tests.rs", "crates/vcon-capi/src/planted.rs", "crates/vcon-capi/tests/c/all.c"]
        self.assertEqual(rules.version("v0.7.3", "0.1.0", "0.1.0", "\n".join(aside)), [])
        self.assertEqual(rules.version("v0.7.3", "0.1.0", "0.1.0", ""), [], "nothing changed")

    def test_versions_are_compared_as_numbers(self):
        self.assertEqual(rules.version("v0.9.0", "0.1.9", "0.1.10", "crates/vcon/src/read.rs\n"), [])
        self.assertTrue(rules.version("v0.9.0", "0.1.10", "0.1.9", ""), "a version never falls")

    def test_a_version_that_was_not_found_is_no_pass(self):
        self.assertTrue(rules.version("v0.7.3", "", "0.1.1", ""))
        self.assertTrue(rules.version("v0.7.3", "0.1.0", "", ""))


class VersionCommand(unittest.TestCase):
    """scripts/libvcon.sh version in a throwaway repository."""

    # A git hook sets GIT_DIR and GIT_INDEX_FILE to the repository it runs for.
    ENV = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")} | {
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_SYSTEM": os.devnull, "GIT_CEILING_DIRECTORIES": tempfile.gettempdir(),
        "GIT_AUTHOR_NAME": "Test User", "GIT_AUTHOR_EMAIL": "test@example.com",
        "GIT_COMMITTER_NAME": "Test User", "GIT_COMMITTER_EMAIL": "test@example.com",
    }

    def setUp(self):
        self.root = pathlib.Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        (self.root / "scripts").mkdir()
        for name in ("libvcon.sh", "libvcon_rules.py"):
            shutil.copy(HERE / name, self.root / "scripts" / name)
        self.write("crates/vcon/src/read.rs", "// one\n")
        self.write("crates/vcon-capi/Cargo.toml", '[package]\nversion = "0.1.0"\n')
        self.git("init", "-q", "-b", "main")
        self.git("add", ".")
        self.git("commit", "-q", "-m", "one")

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def git(self, *arguments):
        subprocess.run(["git", *arguments], cwd=self.root, env=self.ENV, check=True, capture_output=True)

    def version(self):
        return subprocess.run(["bash", "scripts/libvcon.sh", "version"], cwd=self.root, env=self.ENV, capture_output=True, text=True, check=False)

    def test_the_newest_release_is_compared(self):
        for tag in ("v0.9.0", "v0.10.0", "v0.11.0-rc.1"):
            self.git("tag", tag)
        self.assertEqual(self.version().returncode, 0, "nothing changed")
        self.write("crates/vcon/src/read.rs", "// two\n")
        run = self.version()
        self.assertEqual(run.returncode, 1, run.stdout)
        self.assertIn("since v0.10.0", run.stderr, "the newest release, by number, and no candidate")
        self.write("crates/vcon-capi/Cargo.toml", '[package]\nversion = "0.1.1"\n')
        self.assertEqual(self.version().returncode, 0, "the version was raised")

    def test_a_branch_of_an_older_line_is_held_to_its_own_release(self):
        self.git("tag", "v0.9.0")
        self.git("checkout", "-q", "-b", "next")
        self.write("crates/vcon-capi/Cargo.toml", '[package]\nversion = "0.2.0"\n')
        self.git("commit", "-q", "-a", "-m", "two")
        self.git("tag", "v0.10.0")
        self.git("checkout", "-q", "main")
        self.write("crates/vcon/src/read.rs", "// two\n")
        self.assertIn("since v0.9.0", self.version().stderr, "v0.10.0 is not in this branch")
        self.write("crates/vcon-capi/Cargo.toml", '[package]\nversion = "0.1.1"\n')
        run = self.version()
        self.assertEqual(run.returncode, 0, run.stderr)

    def test_a_clone_without_tags_is_no_pass(self):
        run = self.version()
        self.assertEqual(run.returncode, 1, run.stdout)
        self.assertIn("git fetch --tags", run.stderr, "the message says what to do")


class Page(unittest.TestCase):
    PAGE = "a\n```text\nfirst\n```\n\n```c\nint x;\n```\n\n```sh\ncc x.c\n```\n\n```text\none\ntwo\n```\n"

    def test_the_block_after_the_example_is_what_it_prints(self):
        self.assertEqual(rules.page(self.PAGE, "one\ntwo\n"), [])

    def test_another_output_or_no_block_is_refused(self):
        self.assertTrue(rules.page(self.PAGE, "one\n"))
        self.assertTrue(rules.page("```c\nint x;\n```\n", ""))


if __name__ == "__main__":
    unittest.main()
