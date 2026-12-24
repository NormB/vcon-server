# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests of scripts/check_install_commands.py, with no network.

Run with: python3 -I scripts/test_check_install_commands.py
"""

import contextlib
import importlib.util
import io
import pathlib
import sys
import tempfile
import unittest

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
_HERE = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("check_install_commands", _HERE / "check_install_commands.py")
check = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(check)


class Named(unittest.TestCase):
    def test_an_install_command_names_its_crates(self):
        for text, names in [
            ("cargo install vcon-client", {"vcon-client"}),
            ("run `cargo install --locked vcon-client@7` now", {"locked", "vcon-client"}),
            ("cargo install \\\n  vcon-client\n", {"vcon-client"}),
            ("cargo binstall vcon-client", {"vcon-client"}),
        ]:
            self.assertEqual(check.named(text), names, text)

    def test_a_link_names_its_crate(self):
        for text in ["https://crates.io/crates/vcon", "https://docs.rs/vcon/latest/", "https://docs.rs/crate/vcon"]:
            self.assertEqual(check.named(text), {"vcon"}, text)

    def test_a_build_from_elsewhere_names_none(self):
        for text in ["cargo install --git https://example.com/x vcon-client", "cargo install --path crates/vcon-client",
                     "cargo build -p vcon-client", "the program `vcon-client`"]:
            self.assertEqual(check.named(text), set(), text)


class Tree(unittest.TestCase):
    def run_on(self, page, ask):
        with tempfile.TemporaryDirectory() as made:
            root = pathlib.Path(made)
            (root / "Cargo.toml").write_text('[workspace]\nmembers = ["crates/a"]\n')
            (root / "crates/a").mkdir(parents=True)
            (root / "crates/a/Cargo.toml").write_text('[package]\nname = "a-tool"\n')
            (root / "website/content/docs").mkdir(parents=True)
            (root / "website/content/docs/a.md").write_text(page)
            out = io.StringIO()
            with contextlib.redirect_stderr(out), contextlib.redirect_stdout(out):
                return check.main(root, ask), out.getvalue()

    def test_a_crate_that_is_not_there_is_refused_with_its_page(self):
        code, said = self.run_on("cargo install a-tool", lambda crate: None)
        self.assertEqual(code, 1)
        self.assertIn("website/content/docs/a.md", said)

    def test_a_crate_of_a_stranger_is_refused(self):
        self.assertEqual(self.run_on("https://docs.rs/a-tool", lambda crate: ["someone"])[0], 1)

    def test_a_crate_of_ours_passes(self):
        self.assertEqual(self.run_on("cargo install a-tool", lambda crate: ["normb"])[0], 0)

    def test_crates_of_others_are_not_asked_for(self):
        def ask(crate):
            raise AssertionError(crate)

        self.assertEqual(self.run_on("cargo install cargo-nextest", ask)[0], 0)

    def test_no_answer_is_no_pass(self):
        def ask(crate):
            raise OSError("down")

        self.assertEqual(self.run_on("cargo install a-tool", ask)[0], 2)

    def test_the_pages_name_only_crates_that_were_released(self):
        # Until its first release (development.md, "The first version of a
        # crate"), step 5 of which takes this crate out of here.
        self.assertNotIn("vcon-client", check.named_by(check.ROOT))


if __name__ == "__main__":
    unittest.main()
