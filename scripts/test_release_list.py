# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/release_list.py: the one list of the releases whose data
this build must open, read from scripts/docs-test-pins.txt, and the parts
of the docs written from it and from the fixtures.

Run with: python3 -I scripts/test_release_list.py
"""

import importlib.util
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
SCRIPT = HERE / "release_list.py"
spec = importlib.util.spec_from_file_location("release_list", SCRIPT)
rl = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rl)

BASE = "https://github.com/NormB/vcon-server/releases/download"
SHA = "a" * 64


def archive(release, arch="x86_64"):
    return f"{SHA}  {BASE}/v{release}/vcon-server-{release}-{arch}-unknown-linux-gnu.tar.gz"


def pins(*releases):
    return "\n".join(["# a comment naming v0.4.99", ""] + [archive(r) for r in releases]) + "\n"


SIZES_BEGIN = "<!-- release_list.py: data sizes -->"
SIZES_END = "<!-- release_list.py: end -->"
PG_BEGIN = "<!-- release_list.py: postgres data sizes -->"

PAGE = f"""intro

## The formats

| Format | What it is | Version | Where |
|---|---|---|---|
| `envelope` | each blob | 1 | the objects |
| `catalog` | the catalogs | 9 | the data directory |

## What each release wrote

| Release | `catalog` | `postgres` |
|---|---|---|
| 0.4.0 | 4 | none |
| 0.4.6 | 9 | 13 |
| 0.4.10 | 9 | 13 |

{SIZES_BEGIN}
stale
{SIZES_END}

middle

{PG_BEGIN}
stale
{SIZES_END}

outro
"""

LINES_BEGIN = "// release_list.py: release lines"
PG_LINES_BEGIN = "// release_list.py: postgres release lines"
LINES_END = "// release_list.py: end"

FORMATS_RS = f"""fn before() {{}}

{LINES_BEGIN}
release!(stale, "9.9.9");
{LINES_END}

fn between() {{}}

{PG_LINES_BEGIN}
{LINES_END}
"""

CHECKLIST = (
    "The repository keeps a data directory written by each\n"
    "released binary from 0.4.0 to 0.4.1; on every change, CI opens each one.\n"
    "From 0.4.6 to 0.4.1 it also keeps each release's deployment.\n"
)


class Tree(unittest.TestCase):
    """A repository of the test's own: pins, fixtures and the two pages."""

    def setUp(self):
        self.root = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root)
        (self.root / "scripts").mkdir()
        (self.root / "website/content/docs").mkdir(parents=True)
        (self.root / rl.FORMATS_RS).parent.mkdir(parents=True)
        (self.root / rl.FORMATS_RS).write_text(FORMATS_RS)
        self.write_pins("0.4.0", "0.4.6", "0.4.10")
        self.fixture("formats", "0.4.0", 1000)
        self.fixture("formats", "0.4.6", 2500)
        self.fixture("formats", "0.4.10", 1234567)
        self.fixture("formats-postgres", "0.4.6", 300)
        self.fixture("formats-postgres", "0.4.10", 4000)
        (self.root / rl.PAGE).write_text(PAGE)
        (self.root / rl.CHECKLIST).write_text(CHECKLIST)

    def write_pins(self, *releases):
        (self.root / rl.PINS).write_text(pins(*releases))

    def fixture(self, kind, release, size):
        """A fixture of `size` bytes in two files, one in a subdirectory."""
        top = self.root / "crates/vcon-server/tests/data" / kind / release
        (top / "data").mkdir(parents=True, exist_ok=True)
        (top / "manifest.json").write_bytes(b"m" * (size // 2))
        (top / "data/server.sqlite").write_bytes(b"s" * (size - size // 2))

    def page(self):
        return (self.root / rl.PAGE).read_text()

    def checklist(self):
        return (self.root / rl.CHECKLIST).read_text()

    def formats_rs(self):
        return (self.root / rl.FORMATS_RS).read_text()


class Success(Tree):
    def test_the_releases_are_the_pinned_archives_in_release_order(self):
        text = pins("0.4.10", "0.4.2", "0.4.9", "0.4.0")
        self.assertEqual(rl.releases(text), ("0.4.0", "0.4.2", "0.4.9", "0.4.10"), "0.4.10 after 0.4.9")

    def test_each_release_is_listed_once_for_all_its_assets(self):
        text = pins("0.4.1") + archive("0.4.1", "aarch64") + "\n"
        text += f"{SHA}  {BASE}/v0.4.1/SHA256SUMS.txt\n"
        self.assertEqual(rl.releases(text), ("0.4.1",), "one entry for three assets")

    def test_the_postgres_releases_are_those_from_0_4_6_on(self):
        self.assertEqual(
            rl.postgres_releases(("0.4.0", "0.4.5", "0.4.6", "0.4.10")),
            ("0.4.6", "0.4.10"),
            "the release binaries with the postgres feature",
        )

    def test_a_size_table_states_each_release_with_thousands_separated(self):
        table = rl.size_table(self.root / rl.FORMATS, ("0.4.0", "0.4.10"))
        self.assertEqual(
            table,
            "| Release | Bytes |\n|---|---|\n| 0.4.0 | 1,000 |\n| 0.4.10 | 1,234,567 |\n",
            "one row per release, the bytes of every file under its directory",
        )

    def test_write_fills_both_size_tables(self):
        self.assertEqual(rl.main(["write", "--root", str(self.root)]), 0, "write passes")
        page = self.page()
        self.assertIn(f"{SIZES_BEGIN}\n\n| Release | Bytes |\n|---|---|\n| 0.4.0 | 1,000 |\n| 0.4.6 | 2,500 |\n"
                      f"| 0.4.10 | 1,234,567 |\n\n{SIZES_END}", page, "the data sizes, a blank line around")
        self.assertIn(f"{PG_BEGIN}\n\n| Release | Bytes |\n|---|---|\n| 0.4.6 | 300 |\n| 0.4.10 | 4,000 |\n\n{SIZES_END}",
                      page, "the PostgreSQL data sizes, a blank line around")
        self.assertTrue(page.startswith("intro\n") and page.endswith("outro\n"), "the rest is kept")
        self.assertIn("middle", page, "the text between the tables is kept")

    def test_write_fills_the_checklist_ranges(self):
        self.assertEqual(rl.main(["write", "--root", str(self.root)]), 0, "write passes")
        checklist = self.checklist()
        self.assertIn("released binary from 0.4.0 to 0.4.10;", checklist, "the range of every release")
        self.assertIn("From 0.4.6 to 0.4.10 it", checklist, "the range of the PostgreSQL releases")

    def test_write_fills_the_test_modules_of_formats_rs(self):
        rl.main(["write", "--root", str(self.root)])
        text = self.formats_rs()
        self.assertIn(
            f"{LINES_BEGIN}\n"
            'release!(release_0_4_0, "0.4.0", older);\n'
            'release!(release_0_4_6, "0.4.6");\n'
            'release!(release_0_4_10, "0.4.10");\n'
            f"{LINES_END}",
            text,
            "one line a release; `older` where its catalog is older than the page's current one",
        )
        self.assertIn(
            f"{PG_LINES_BEGIN}\n"
            'pg_release!(pg_release_0_4_6, "0.4.6");\n'
            'pg_release!(pg_release_0_4_10, "0.4.10");\n'
            f"{LINES_END}",
            text,
            "one line a PostgreSQL release",
        )
        self.assertTrue(text.startswith("fn before() {}\n") and "fn between() {}" in text, "the rest is kept")

    def test_the_catalog_version_decides_older_by_number(self):
        self.assertEqual(rl.older_releases({"0.4.0": "4", "0.4.4": "10", "0.4.6": "13"}, "13"),
                         {"0.4.0", "0.4.4"}, "10 is older than 13 as numbers, not text")

    def test_check_passes_once_written(self):
        rl.main(["write", "--root", str(self.root)])
        self.assertEqual(rl.main(["check", "--root", str(self.root)]), 0, "nothing to write")

    def test_a_new_pinned_release_with_its_fixtures_is_picked_up(self):
        rl.main(["write", "--root", str(self.root)])
        self.write_pins("0.4.0", "0.4.6", "0.4.10", "0.4.11")
        self.fixture("formats", "0.4.11", 7)
        self.fixture("formats-postgres", "0.4.11", 8)
        (self.root / rl.PAGE).write_text(self.page().replace("| 0.4.10 | 9 | 13 |\n", "| 0.4.10 | 9 | 13 |\n| 0.4.11 | 9 | 13 |\n"))
        self.assertEqual(rl.main(["check", "--root", str(self.root)]), 1, "the pages are behind")
        rl.main(["write", "--root", str(self.root)])
        self.assertIn("from 0.4.0 to 0.4.11;", self.checklist(), "the range ends at it")
        self.assertIn('release!(release_0_4_11, "0.4.11");', self.formats_rs(), "its test module")
        self.assertIn('pg_release!(pg_release_0_4_11, "0.4.11");', self.formats_rs(), "its PostgreSQL test module")

    def test_a_new_release_gets_its_rows_in_both_size_tables(self):
        self.write_pins("0.4.0", "0.4.6", "0.4.10", "0.4.11")
        self.fixture("formats", "0.4.11", 7)
        self.fixture("formats-postgres", "0.4.11", 8)
        (self.root / rl.PAGE).write_text(self.page().replace("| 0.4.10 | 9 | 13 |\n", "| 0.4.10 | 9 | 13 |\n| 0.4.11 | 9 | 13 |\n"))
        rl.main(["write", "--root", str(self.root)])
        self.assertIn("| 0.4.11 | 7 |", self.page(), "its data size")
        self.assertIn("| 0.4.11 | 8 |", self.page(), "its PostgreSQL data size")

    def test_the_repository_pages_are_current(self):
        # The gate itself: the committed pages are what the pins and the
        # committed fixtures give.
        done = subprocess.run([sys.executable, "-I", str(SCRIPT), "check"], cwd=ROOT,
                              capture_output=True, text=True, timeout=120, check=False)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)


class Failure(Tree):
    def test_check_names_each_page_that_is_behind(self):
        done = subprocess.run([sys.executable, "-I", str(SCRIPT), "check", "--root", str(self.root)],
                              capture_output=True, text=True, timeout=120, check=False)
        self.assertEqual(done.returncode, 1, done.stderr)
        self.assertIn(rl.CHECKLIST, done.stderr, "the checklist is named")
        self.assertIn(rl.FORMATS_RS, done.stderr, "the test file is named")
        self.assertIn("release_list.py write", done.stderr, "the command that writes them is named")
        self.assertEqual(self.checklist(), CHECKLIST, "check writes nothing")

    def test_check_names_the_size_page_when_it_is_behind(self):
        done = subprocess.run([sys.executable, "-I", str(SCRIPT), "check", "--root", str(self.root)],
                              capture_output=True, text=True, timeout=120, check=False)
        self.assertEqual(done.returncode, 1, done.stderr)
        self.assertIn(rl.PAGE, done.stderr, "the page is named")
        self.assertEqual(self.page(), PAGE, "check writes nothing")

    def test_a_pinned_release_without_its_fixture_is_refused_by_name(self):
        self.write_pins("0.4.0", "0.4.6", "0.4.10", "0.4.11")
        with self.assertRaises(rl.ReleaseListError) as caught:
            rl.render(self.root)
        self.assertIn("0.4.11", str(caught.exception), "the release is named")
        self.assertIn("make-format-fixtures.py", str(caught.exception), "the way to make it is named")

    def test_a_pinned_release_without_its_row_is_refused_by_name(self):
        self.write_pins("0.4.0", "0.4.6", "0.4.10", "0.4.11")
        self.fixture("formats", "0.4.11", 7)
        self.fixture("formats-postgres", "0.4.11", 8)
        with self.assertRaises(rl.ReleaseListError) as caught:
            rl.render(self.root)
        self.assertIn("0.4.11", str(caught.exception), "the release is named")
        self.assertIn("What each release wrote", str(caught.exception), "the table to add it to is named")

    def test_a_page_without_the_current_catalog_version_is_refused(self):
        (self.root / rl.PAGE).write_text(self.page().replace("| `catalog` | the catalogs | 9 |", "| `other` | x | 9 |"))
        with self.assertRaises(rl.ReleaseListError) as caught:
            rl.render(self.root)
        self.assertIn("catalog", str(caught.exception), "the missing row is named")

    def test_formats_rs_without_its_markers_is_refused(self):
        (self.root / rl.FORMATS_RS).write_text(FORMATS_RS.replace(PG_LINES_BEGIN, "// gone"))
        with self.assertRaises(rl.ReleaseListError) as caught:
            rl.render(self.root)
        self.assertIn("postgres release lines", str(caught.exception), "the missing marker is named")

    def test_check_names_formats_rs_when_it_is_behind(self):
        rl.main(["write", "--root", str(self.root)])
        (self.root / rl.FORMATS_RS).write_text(self.formats_rs().replace('release!(release_0_4_6, "0.4.6");\n', ""))
        done = subprocess.run([sys.executable, "-I", str(SCRIPT), "check", "--root", str(self.root)],
                              capture_output=True, text=True, timeout=120, check=False)
        self.assertEqual(done.returncode, 1, done.stderr)
        self.assertIn(rl.FORMATS_RS, done.stderr, "the test file is named")

    def test_a_postgres_release_without_its_fixture_is_refused_by_name(self):
        shutil.rmtree(self.root / rl.PG_FORMATS / "0.4.10")
        with self.assertRaises(rl.ReleaseListError) as caught:
            rl.render(self.root)
        self.assertIn("0.4.10", str(caught.exception), "the release is named")

    def test_a_page_without_its_markers_is_refused(self):
        (self.root / rl.PAGE).write_text(PAGE.replace(PG_BEGIN, "<!-- something else -->"))
        with self.assertRaises(rl.ReleaseListError) as caught:
            rl.render(self.root)
        self.assertIn("postgres data sizes", str(caught.exception), "the missing marker is named")

    def test_a_checklist_without_its_sentence_is_refused(self):
        (self.root / rl.CHECKLIST).write_text("The ranges were reworded.\n")
        with self.assertRaises(rl.ReleaseListError) as caught:
            rl.render(self.root)
        self.assertIn(rl.CHECKLIST, str(caught.exception), "the page is named")

    def test_no_pinned_release_is_refused(self):
        (self.root / rl.PINS).write_text("# nothing pinned\n")
        with self.assertRaises(rl.ReleaseListError, msg="an empty list is an error, not an empty table"):
            rl.render(self.root)

    def test_a_wrong_command_line_exits_2(self):
        for argv in ([], ["read"], ["check", "--root"]):
            with self.subTest(argv=argv):
                done = subprocess.run([sys.executable, "-I", str(SCRIPT), *argv], cwd=self.root,
                                      capture_output=True, text=True, timeout=120, check=False)
                self.assertEqual(done.returncode, 2, done.stderr)

    def test_a_marker_given_twice_is_refused(self):
        (self.root / rl.PAGE).write_text(PAGE + f"\n{SIZES_BEGIN}\nagain\n{SIZES_END}\n")
        with self.assertRaises(rl.ReleaseListError, msg="one block per marker"):
            rl.render(self.root)


class Edge(Tree):
    def test_releases_before_0_4_0_and_other_repositories_are_not_listed(self):
        text = pins("0.3.0", "0.4.0")
        text += f"{SHA}  https://github.com/getzola/zola/releases/download/v0.4.1/zola.tar.gz\n"
        self.assertEqual(rl.releases(text), ("0.4.0",), "0.4.0 is the first release the rule covers")

    def test_a_comment_or_blank_line_names_no_release(self):
        self.assertEqual(rl.releases("# v0.4.3\n\n"), (), "comments are not pins")

    def test_a_release_with_only_a_checksum_file_pinned_is_not_listed(self):
        text = f"{SHA}  {BASE}/v0.4.2/SHA256SUMS.txt\n"
        self.assertEqual(rl.releases(text), (), "no archive, no binary to make a fixture with")

    def test_write_twice_is_write_once(self):
        rl.main(["write", "--root", str(self.root)])
        first = (self.page(), self.checklist())
        rl.main(["write", "--root", str(self.root)])
        self.assertEqual((self.page(), self.checklist()), first, "the second write changes nothing")

    def test_a_release_of_another_minor_is_ordered_by_number(self):
        self.assertEqual(rl.releases(pins("0.10.0", "0.5.0", "0.4.20", "1.0.0")),
                         ("0.4.20", "0.5.0", "0.10.0", "1.0.0"), "ordered as numbers, not text")

    def test_an_empty_fixture_counts_zero_bytes(self):
        empty = self.root / rl.FORMATS / "0.4.0"
        shutil.rmtree(empty)
        empty.mkdir()
        self.assertIn("| 0.4.0 | 0 |", rl.size_table(self.root / rl.FORMATS, ("0.4.0",)), "an empty directory")

    def test_the_real_pins_list_0_4_0_first(self):
        listed = rl.releases((ROOT / rl.PINS).read_text())
        self.assertEqual(listed[0], "0.4.0", "the first release the rule covers")
        self.assertEqual(len(listed), len(set(listed)), "each once")


if __name__ == "__main__":
    unittest.main()
