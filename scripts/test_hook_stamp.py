# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/hook_stamp.py: the commit hook's pass stamps, keyed on the
staged tree, the running hook, this script, the tools and the environment
that can change a verdict.

Run with: python3 -I scripts/test_hook_stamp.py
"""

import contextlib
import importlib.util
import io
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("hook_stamp", HERE / "hook_stamp.py")
hs = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(hs)

TREE = "a" * 40
TREE2 = "b" * 40
TOOLS = {"rustc": "rustc 1.99.0\nhost: x86_64-unknown-linux-gnu\n", "cargo": "cargo 1.99.0\n", "python": "3.12.3", "yaml": "6.0.1", "machine": "x86_64"}
NOW = 1_800_000_000.0


def key(tree=TREE, hook=b"hook", script=b"script", tools=None, env=None):
    return hs.compute_key(tree, hook, script, dict(TOOLS if tools is None else tools), dict(env or {}))


def run_main(*argv, environ=None):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = hs.main(list(argv), environ=environ or {}, now=lambda: NOW)
    return code, out.getvalue(), err.getvalue()


class Stamps(unittest.TestCase):
    def setUp(self):
        self.dir = pathlib.Path(self.enterContext(tempfile.TemporaryDirectory()))

    def stamps(self):
        return sorted(p.name for p in (self.dir / hs.STAMP_DIR).glob("*")) if (self.dir / hs.STAMP_DIR).is_dir() else []

    # Success.
    def test_a_stamp_written_for_a_key_is_a_hit_for_it(self):
        k = key()
        hs.write(self.dir, k, TREE, NOW)
        found, why = hs.hit(self.dir, k, NOW + 1, {})
        self.assertTrue(found, why)

    def test_the_hit_names_the_tree_and_its_age(self):
        k = key()
        hs.write(self.dir, k, TREE, NOW)
        found, why = hs.hit(self.dir, k, NOW + 120, {})
        self.assertIn(TREE, why, why)
        self.assertIn("2 min ago", why, why)

    def test_the_key_is_a_sha256_in_hex(self):
        self.assertRegex(key(), r"^[0-9a-f]{64}$", "64 hex digits")

    def test_the_same_inputs_give_the_same_key(self):
        self.assertEqual(key(), key(), "a key is a function of its inputs")

    def test_the_order_of_the_environment_does_not_change_the_key(self):
        a = key(env={"RUSTFLAGS": "-D x", "CARGO_PROFILE": "y"})
        b = key(env={"CARGO_PROFILE": "y", "RUSTFLAGS": "-D x"})
        self.assertEqual(a, b, "sorted before hashing")

    def test_a_stamp_is_written_by_rename_and_leaves_no_temporary_file(self):
        hs.write(self.dir, key(), TREE, NOW)
        self.assertEqual(self.stamps(), [f"{key()}.json"], "one stamp, no .tmp")

    def test_the_stamp_holds_the_schema_key_tree_and_time(self):
        hs.write(self.dir, key(), TREE, NOW)
        data = json.loads((self.dir / hs.STAMP_DIR / f"{key()}.json").read_text())
        self.assertEqual(data, {"schema": hs.SCHEMA, "key": key(), "tree": TREE, "written": NOW}, "what a stamp records")

    def test_writing_twice_keeps_one_stamp(self):
        hs.write(self.dir, key(), TREE, NOW)
        hs.write(self.dir, key(), TREE, NOW + 5)
        self.assertEqual(len(self.stamps()), 1, "replaced in place")

    def test_two_trees_keep_two_stamps(self):
        hs.write(self.dir, key(), TREE, NOW)
        hs.write(self.dir, key(tree=TREE2), TREE2, NOW)
        self.assertEqual(len(self.stamps()), 2, "one each")

    def test_the_environment_filter_keeps_what_can_change_a_verdict(self):
        env = {"RUSTFLAGS": "-D x", "RUSTDOCFLAGS": "-D y", "CARGO_PROFILE_DEV_DEBUG": "0", "VCON_TEST": "1", "PATH": "/bin", "HOME": "/h"}
        self.assertEqual(hs.cache_env(env), {"CARGO_PROFILE_DEV_DEBUG": "0", "RUSTDOCFLAGS": "-D y", "RUSTFLAGS": "-D x", "VCON_TEST": "1"}, "sorted, filtered")

    def test_the_tools_are_read_through_the_runner(self):
        asked = []

        def run(argv, **kw):
            asked.append(argv[0])
            return subprocess.CompletedProcess(argv, 0, f"{argv[0]} 1.0\n", "")

        got = hs.tools(run=run, cwd=str(self.dir))
        self.assertEqual(asked, ["rustc", "cargo"], "rustc -Vv and cargo -V")
        self.assertEqual(got["rustc"], "rustc 1.0\n", got)
        self.assertEqual(got["python"], sys.version, got)

    def test_the_command_line_writes_then_hits(self):
        k = key()
        self.assertEqual(run_main("pass", str(self.dir), k, TREE)[0], 0, "written")
        code, out, _ = run_main("hit", str(self.dir), k)
        self.assertEqual(code, 0, out)
        self.assertIn("passed", out, out)

    # Failure.
    def test_a_key_with_no_stamp_is_a_miss(self):
        found, why = hs.hit(self.dir, key(), NOW, {})
        self.assertFalse(found)
        self.assertIn("no stamp", why, why)

    def test_another_tree_is_another_key(self):
        self.assertNotEqual(key(), key(tree=TREE2), "the staged tree")

    def test_another_hook_is_another_key(self):
        self.assertNotEqual(key(), key(hook=b"hook2"), "the running hook, which may differ from the staged one")

    def test_another_version_of_this_script_is_another_key(self):
        self.assertNotEqual(key(), key(script=b"script2"), "the stamp's own rule")

    def test_another_compiler_is_another_key(self):
        self.assertNotEqual(key(), key(tools={**TOOLS, "rustc": "rustc 1.100.0\n"}), "rustc -Vv")

    def test_another_python_is_another_key(self):
        self.assertNotEqual(key(), key(tools={**TOOLS, "python": "3.13.0"}), "the scripts' interpreter")

    def test_another_rustflags_is_another_key(self):
        self.assertNotEqual(key(), key(env={"RUSTFLAGS": "-D warnings"}), "a flag can change clippy's verdict")

    def test_a_stamp_older_than_the_limit_is_a_miss(self):
        hs.write(self.dir, key(), TREE, NOW)
        found, why = hs.hit(self.dir, key(), NOW + hs.MAX_AGE + 1, {})
        self.assertFalse(found)
        self.assertIn("older than", why, why)

    def test_a_stamp_dated_in_the_future_is_a_miss(self):
        hs.write(self.dir, key(), TREE, NOW + hs.FUTURE_SLACK + 10)
        found, why = hs.hit(self.dir, key(), NOW, {})
        self.assertFalse(found)
        self.assertIn("future", why, why)

    def test_a_stamp_that_is_not_json_is_a_miss(self):
        (self.dir / hs.STAMP_DIR).mkdir()
        (self.dir / hs.STAMP_DIR / f"{key()}.json").write_text("{cut")
        found, why = hs.hit(self.dir, key(), NOW, {})
        self.assertFalse(found)
        self.assertIn("cannot be read", why, why)

    def test_a_stamp_whose_key_is_not_its_name_is_a_miss(self):
        (self.dir / hs.STAMP_DIR).mkdir()
        body = {"schema": hs.SCHEMA, "key": key(tree=TREE2), "tree": TREE, "written": NOW}
        (self.dir / hs.STAMP_DIR / f"{key()}.json").write_text(json.dumps(body))
        found, why = hs.hit(self.dir, key(), NOW, {})
        self.assertFalse(found)
        self.assertIn("another key", why, why)

    def test_a_stamp_of_another_schema_is_a_miss(self):
        (self.dir / hs.STAMP_DIR).mkdir()
        body = {"schema": hs.SCHEMA + 1, "key": key(), "tree": TREE, "written": NOW}
        (self.dir / hs.STAMP_DIR / f"{key()}.json").write_text(json.dumps(body))
        self.assertFalse(hs.hit(self.dir, key(), NOW, {})[0], "another schema")

    def test_no_cache_makes_every_lookup_a_miss(self):
        hs.write(self.dir, key(), TREE, NOW)
        found, why = hs.hit(self.dir, key(), NOW, {hs.NO_CACHE: "1"})
        self.assertFalse(found)
        self.assertIn(hs.NO_CACHE, why, why)

    def test_a_tool_that_fails_is_an_error(self):
        def run(argv, **kw):
            return subprocess.CompletedProcess(argv, 1, "", "no toolchain")

        with self.assertRaises(hs.StampError):
            hs.tools(run=run, cwd=str(self.dir))

    def test_a_tree_that_is_not_an_object_id_is_refused(self):
        with self.assertRaises(hs.StampError):
            key(tree="HEAD")

    def test_the_command_line_hit_without_a_stamp_exits_one(self):
        code, out, _ = run_main("hit", str(self.dir), key())
        self.assertEqual(code, 1, out)
        self.assertIn("every check runs", out, out)

    def test_an_unknown_command_is_a_usage_error(self):
        code, _, err = run_main("frob")
        self.assertEqual(code, 2, err)
        self.assertIn("usage", err, err)

    def test_a_key_that_is_not_hex_is_a_usage_error(self):
        code, _, err = run_main("hit", str(self.dir), "../../etc/passwd")
        self.assertEqual(code, 2, err)

    # Edge cases.
    def test_the_slot_build_jobs_do_not_change_the_key(self):
        # heavy-run gives the main slot 8 build jobs and the quick slot 4: a
        # hand run and the commit after it must share a key.
        self.assertEqual(hs.cache_env({"CARGO_BUILD_JOBS": "8"}), {}, "the parallelism, not the verdict")

    def test_the_target_directory_does_not_change_the_key(self):
        self.assertEqual(hs.cache_env({"CARGO_TARGET_DIR": "/x"}), {}, "where it builds")

    def test_the_test_threads_do_not_change_the_key(self):
        self.assertEqual(hs.cache_env({"RUST_TEST_THREADS": "4", "NEXTEST_TEST_THREADS": "4"}), {}, "quick-slot threads")

    def test_gits_hook_variables_do_not_change_the_key(self):
        self.assertEqual(hs.cache_env({"GIT_INDEX_FILE": "/i", "GIT_DIR": "/d"}), {}, "git commit sets them, a hand run does not")

    def test_no_cache_itself_is_not_in_the_key(self):
        self.assertEqual(hs.cache_env({hs.NO_CACHE: "1"}), {}, "a run with it writes a stamp later runs can use")

    def test_no_cache_set_to_empty_or_zero_still_uses_stamps(self):
        hs.write(self.dir, key(), TREE, NOW)
        for value in ("", "0"):
            with self.subTest(value=value):
                self.assertTrue(hs.hit(self.dir, key(), NOW, {hs.NO_CACHE: value})[0], value)

    def test_a_stamp_at_exactly_the_limit_still_holds(self):
        hs.write(self.dir, key(), TREE, NOW)
        self.assertTrue(hs.hit(self.dir, key(), NOW + hs.MAX_AGE, {})[0], "the limit is inclusive")

    def test_a_clock_a_little_behind_the_stamp_still_holds(self):
        hs.write(self.dir, key(), TREE, NOW + hs.FUTURE_SLACK)
        self.assertTrue(hs.hit(self.dir, key(), NOW, {})[0], "within the slack")

    def test_pruning_drops_old_stamps_and_keeps_the_newest(self):
        hs.write(self.dir, key(tree=TREE2), TREE2, NOW - hs.MAX_AGE - 10)
        for i in range(hs.MAX_COUNT + 3):
            hs.write(self.dir, key(env={"VCON_N": str(i)}), TREE, NOW + i)
        names = self.stamps()
        self.assertEqual(len(names), hs.MAX_COUNT, "the newest only")
        self.assertNotIn(f"{key(tree=TREE2)}.json", names, "expired")
        self.assertIn(f"{key(env={'VCON_N': str(hs.MAX_COUNT + 2)})}.json", names, "the newest kept")

    def test_pruning_drops_a_stale_temporary_file_and_keeps_a_fresh_one(self):
        d = self.dir / hs.STAMP_DIR
        d.mkdir()
        old, new = d / "x.json.1.tmp", d / "y.json.2.tmp"
        old.write_text("")
        new.write_text("")
        os.utime(old, (NOW - hs.TMP_MAX_AGE - 5, NOW - hs.TMP_MAX_AGE - 5))
        os.utime(new, (NOW, NOW))
        hs.prune(self.dir, NOW)
        self.assertFalse(old.exists(), "a writer that died")
        self.assertTrue(new.exists(), "a writer still at work")

    def test_a_file_of_another_name_in_the_directory_is_left_alone(self):
        d = self.dir / hs.STAMP_DIR
        d.mkdir()
        (d / "README").write_text("x")
        hs.write(self.dir, key(), TREE, NOW)
        self.assertIn("README", self.stamps(), "not a stamp, not removed")

    def test_a_sha256_tree_is_accepted(self):
        self.assertRegex(key(tree="c" * 64), r"^[0-9a-f]{64}$", "a SHA-256 repository's tree")

    def test_a_missing_yaml_module_is_an_empty_version(self):
        def run(argv, **kw):
            return subprocess.CompletedProcess(argv, 0, "v\n", "")

        self.assertIn("yaml", hs.tools(run=run, cwd=str(self.dir)), "always present, empty when not installed")


class Hook(unittest.TestCase):
    """The commit hook's use of the stamps, read from its text."""

    def setUp(self):
        self.hook = (HERE.parent / ".githooks" / "pre-commit").read_text(encoding="utf-8")

    def test_the_hook_ends_at_once_when_the_staged_tree_is_heads(self):
        self.assertTrue('if [ "$tree" = "$head_tree" ]; then' in self.hook, "the --allow-empty record")

    def test_the_hook_looks_up_the_stamp_before_the_copy(self):
        self.assertLess(self.hook.index("hook_stamp.py\" hit"), self.hook.index("git checkout-index"), "a hit skips the copy")

    def test_the_hook_writes_the_stamp_as_its_last_step(self):
        last = [l for l in self.hook.splitlines() if l.strip() and not l.lstrip().startswith("#")][-1]
        self.assertIn('hook_stamp.py" pass', last, last)

    def test_the_staged_copy_is_of_the_keyed_tree(self):
        self.assertLess(self.hook.index("tree=\"$(git write-tree)\""), self.hook.index("git checkout-index"), "keyed first")


if __name__ == "__main__":
    unittest.main()
