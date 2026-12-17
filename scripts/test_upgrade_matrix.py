# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/upgrade_matrix.py: the plan of the cells a run measures,
the images it starts, and the comparison of a measured result with the
recorded matrix.

The steps that run release binaries in Docker are not reachable here; the
CI job upgrade-matrix runs them, and crates/vcon-server/tests/upgrade_matrix.rs
holds the recorded matrix to the fixtures and to the upgrade page.

Run with: python3 -I scripts/test_upgrade_matrix.py
"""

import contextlib
import importlib.util
import io
import json
import pathlib
import sys
import tempfile
import unittest

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("upgrade_matrix", HERE / "upgrade_matrix.py")
um = importlib.util.module_from_spec(spec)
spec.loader.exec_module(um)

RELEASES = ["0.4.0", "0.4.5", "0.4.6", "0.4.10", "0.5.0"]


class Plan(unittest.TestCase):
    # success
    def test_each_release_goes_to_the_next_and_the_newest_to_this_build(self):
        self.assertEqual(
            um.plan(RELEASES, "sqlite"),
            [("0.4.0", "0.4.5"), ("0.4.5", "0.4.6"), ("0.4.6", "0.4.10"), ("0.4.10", "0.5.0"), ("0.5.0", "head")],
            "every release of the window, in order",
        )

    def test_postgres_covers_the_releases_from_0_4_6_only(self):
        self.assertEqual(
            um.plan(RELEASES, "postgres-18"),
            [("0.4.6", "0.4.10"), ("0.4.10", "0.5.0"), ("0.5.0", "head")],
            "0.4.6 is the first release with the postgres feature",
        )

    def test_a_named_release_keeps_its_next_of_the_whole_window(self):
        self.assertEqual(um.plan(RELEASES, "sqlite", ["0.4.5"]), [("0.4.5", "0.4.6")], "0.4.5 goes to 0.4.6")

    # failure
    def test_a_release_outside_the_catalogs_window_is_refused(self):
        with self.assertRaises(um.MatrixError, msg="0.4.5 has no postgres feature"):
            um.plan(RELEASES, "postgres-16", ["0.4.5"])

    def test_an_unknown_catalog_is_refused(self):
        with self.assertRaises(um.MatrixError, msg="no such catalog"):
            um.plan(RELEASES, "mysql")

    # edge
    def test_a_window_of_one_release_goes_to_this_build(self):
        self.assertEqual(um.plan(["0.5.0"], "sqlite"), [("0.5.0", "head")], "the newest goes to head")


class Images(unittest.TestCase):
    def test_sqlite_starts_the_release_image_only(self):
        self.assertEqual(um.images("sqlite"), [um.fixtures.IMAGE], "the debian image")

    def test_postgres_starts_its_major_and_rustfs(self):
        got = um.images("postgres-18")
        self.assertEqual(got[1], um.PG_IMAGES["postgres-18"], "PostgreSQL 18")
        self.assertIn(um.fixtures.RUSTFS_IMAGE, got, "RustFS for the objects")

    def test_each_pg_image_is_pinned_by_digest(self):
        for catalog, image in um.PG_IMAGES.items():
            self.assertRegex(image, r"^postgres@sha256:[0-9a-f]{64}$", catalog)

    def test_an_unknown_catalog_has_no_images(self):
        with self.assertRaises(um.MatrixError, msg="no such catalog"):
            um.images("oracle")


RECORDED = {
    "window": ["0.4.5", "0.4.6"],
    "cells": {
        "0.4.5": {"to": "0.4.6", "sqlite": "refused"},
        "0.4.6": {"to": "head", "sqlite": "possible", "postgres-16": "refused"},
    },
}


class Differences(unittest.TestCase):
    # success
    def test_a_measured_result_the_file_records_has_no_difference(self):
        measured = {"catalog": "sqlite", "cells": {"0.4.5": {"to": "0.4.6", "downgrade": "refused"}}}
        self.assertEqual(um.differences(RECORDED, measured), [], "the same outcome")

    # failure
    def test_another_outcome_is_named(self):
        measured = {"catalog": "postgres-16", "cells": {"0.4.6": {"to": "head", "downgrade": "possible"}}}
        self.assertEqual(
            um.differences(RECORDED, measured),
            ["0.4.6 on postgres-16: recorded 'refused', measured 'possible'"],
            "the cell and both outcomes",
        )

    def test_another_next_release_is_named(self):
        measured = {"catalog": "sqlite", "cells": {"0.4.5": {"to": "head", "downgrade": "refused"}}}
        self.assertEqual(
            um.differences(RECORDED, measured),
            ["0.4.5: recorded next '0.4.6', measured 'head'"],
            "a release was added to the window",
        )

    # edge
    def test_a_release_the_file_does_not_record_is_named(self):
        measured = {"catalog": "sqlite", "cells": {"0.5.0": {"to": "head", "downgrade": "possible"}}}
        self.assertEqual(
            um.differences(RECORDED, measured),
            ["0.5.0: recorded next None, measured 'head'", "0.5.0 on sqlite: recorded None, measured 'possible'"],
            "a new release must be recorded",
        )


class Compare(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.recorded = pathlib.Path(self.dir.name) / "upgrade-matrix.json"
        self.recorded.write_text(json.dumps(RECORDED))
        self.old = um.RECORDED
        um.RECORDED = self.recorded
        self.addCleanup(setattr, um, "RECORDED", self.old)

    def measured(self, outcome):
        path = pathlib.Path(self.dir.name) / "measured.json"
        path.write_text(
            json.dumps({"catalog": "sqlite", "cells": {"0.4.5": {"to": "0.4.6", "downgrade": outcome}}})
        )
        return str(path)

    def run_compare(self, path):
        err = io.StringIO()
        with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
            code = um.main(["compare", "--measured", path])
        return code, err.getvalue()

    def test_a_matching_result_exits_0(self):
        code, said = self.run_compare(self.measured("refused"))
        self.assertEqual((code, said), (0, ""), "nothing to say")

    def test_a_differing_result_exits_1_and_names_the_cell(self):
        code, said = self.run_compare(self.measured("possible"))
        self.assertEqual(code, 1, said)
        self.assertIn("0.4.5 on sqlite: recorded 'refused', measured 'possible'", said, "the cell")


class Recorded(unittest.TestCase):
    def test_the_recorded_matrix_is_one_the_comparison_reads(self):
        doc = json.loads(um.RECORDED.read_text())
        self.assertEqual(sorted(doc), ["cells", "window"], "the two members")
        self.assertEqual(list(doc["cells"]), doc["window"], "a cell for each release, in order")


if __name__ == "__main__":
    unittest.main()
