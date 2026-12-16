# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/ci_images.py: the CI images' table, the build matrix, the
label that ties an image to its Dockerfile, and the references the
workflows and the how-to runner make to each image.

Run with: python3 -I scripts/test_ci_images.py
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
ROOT = HERE.parent
spec = importlib.util.spec_from_file_location("ci_images", HERE / "ci_images.py")
ci = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci)

DIGEST_A = "sha256:" + "1" * 64
DIGEST_B = "sha256:" + "2" * 64
NS = "ghcr.io/normb/vcon-server"

TABLE = """\
# a comment
ci-one  one.Dockerfile  first
ci-two  one.Dockerfile  second

ci-three  three.Dockerfile  -
"""


def ref(name, digest=DIGEST_A):
    return f"{NS}/{name}@{digest}"


class Table(unittest.TestCase):
    """The table of images."""

    def test_each_line_is_an_image(self):
        images = ci.load_table(TABLE)
        self.assertEqual(
            images,
            [ci.Image("ci-one", "one.Dockerfile", "first"), ci.Image("ci-two", "one.Dockerfile", "second"), ci.Image("ci-three", "three.Dockerfile", None)],
        )

    def test_a_dash_is_the_last_stage(self):
        self.assertIsNone(ci.load_table("ci-a a.Dockerfile -\n")[0].target)

    def test_the_real_table_reads(self):
        images = ci.load_table((ROOT / ci.TABLE).read_text(encoding="utf-8"))
        self.assertGreaterEqual(len(images), 9, "the nine images of 2026-12-03")
        for image in images:
            self.assertTrue((ROOT / ".github/images" / image.dockerfile).is_file(), image)

    def test_a_line_of_two_fields_is_refused(self):
        with self.assertRaisesRegex(ValueError, ":1: .*three fields"):
            ci.load_table("ci-a a.Dockerfile\n")

    def test_a_fourth_field_other_than_the_mark_is_refused(self):
        with self.assertRaisesRegex(ValueError, "three fields"):
            ci.load_table("ci-a a.Dockerfile - extra\n")

    def test_a_line_of_five_fields_is_refused(self):
        with self.assertRaisesRegex(ValueError, "three fields"):
            ci.load_table("ci-a a.Dockerfile - unpublished extra\n")

    def test_the_unpublished_mark_is_read(self):
        images = ci.load_table("ci-a a.Dockerfile - unpublished\nci-b b.Dockerfile -\n")
        self.assertEqual([(i.name, i.published) for i in images], [("ci-a", False), ("ci-b", True)], "the mark, per image")

    def test_an_image_is_published_without_the_mark(self):
        self.assertTrue(all(i.published for i in ci.load_table(TABLE)), "three fields: published")

    def test_an_unpublished_image_is_still_built(self):
        jobs = ci.matrix(ci.load_table("ci-a a.Dockerfile - unpublished\n"))
        self.assertEqual(len(jobs), 2, "both platforms: the push publishes it")

    def test_the_mark_in_capitals_is_refused(self):
        with self.assertRaisesRegex(ValueError, "three fields"):
            ci.load_table("ci-a a.Dockerfile - UNPUBLISHED\n")

    def test_a_name_without_the_prefix_is_refused(self):
        with self.assertRaisesRegex(ValueError, "docs-a"):
            ci.load_table("docs-a a.Dockerfile -\n")

    def test_an_upper_case_name_is_refused(self):
        with self.assertRaisesRegex(ValueError, "ci-A"):
            ci.load_table("ci-A a.Dockerfile -\n")

    def test_a_name_written_twice_is_refused(self):
        with self.assertRaisesRegex(ValueError, ":2: ci-a is written twice"):
            ci.load_table("ci-a a.Dockerfile x\nci-a a.Dockerfile y\n")

    def test_a_file_that_is_not_a_dockerfile_is_refused(self):
        with self.assertRaisesRegex(ValueError, "a.txt"):
            ci.load_table("ci-a a.txt -\n")

    def test_a_path_out_of_the_directory_is_refused(self):
        with self.assertRaisesRegex(ValueError, "../a.Dockerfile"):
            ci.load_table("ci-a ../a.Dockerfile -\n")

    def test_an_empty_table_is_refused(self):
        with self.assertRaisesRegex(ValueError, "no image"):
            ci.load_table("# nothing\n\n")

    def test_one_file_and_target_twice_is_refused(self):
        with self.assertRaisesRegex(ValueError, "ci-b builds what ci-a builds"):
            ci.load_table("ci-a a.Dockerfile x\nci-b a.Dockerfile x\n")


class Recipe(unittest.TestCase):
    """The label value that ties an image to its Dockerfile and target."""

    def test_the_recipe_is_a_sha256(self):
        self.assertRegex(ci.recipe("FROM x\n", "first"), r"^[0-9a-f]{64}$")

    def test_the_same_text_and_target_give_the_same_recipe(self):
        self.assertEqual(ci.recipe("FROM x\n", "a"), ci.recipe("FROM x\n", "a"))

    def test_another_text_gives_another_recipe(self):
        self.assertNotEqual(ci.recipe("FROM x\n", "a"), ci.recipe("FROM y\n", "a"))

    def test_another_target_gives_another_recipe(self):
        self.assertNotEqual(ci.recipe("FROM x\n", "a"), ci.recipe("FROM x\n", "b"))

    def test_the_last_stage_differs_from_a_named_one(self):
        self.assertNotEqual(ci.recipe("FROM x\n", None), ci.recipe("FROM x\n", "-"))


class Matrix(unittest.TestCase):
    """The build jobs: one an image and platform, each on its own runner."""

    def test_each_image_is_built_on_both_platforms(self):
        jobs = ci.matrix(ci.load_table(TABLE))
        self.assertEqual(len(jobs), 6)
        self.assertEqual({(j["name"], j["platform"]) for j in jobs}, {(n, p) for n in ("ci-one", "ci-two", "ci-three") for p in ("linux/amd64", "linux/arm64")})

    def test_each_platform_has_its_runner(self):
        runners = {j["platform"]: j["runner"] for j in ci.matrix(ci.load_table(TABLE))}
        self.assertEqual(runners, {"linux/amd64": "ubuntu-24.04", "linux/arm64": "ubuntu-24.04-arm"})

    def test_a_job_names_its_file_and_target(self):
        job = ci.matrix(ci.load_table(TABLE))[0]
        self.assertEqual((job["dockerfile"], job["target"], job["arch"]), (".github/images/one.Dockerfile", "first", "amd64"))

    def test_the_last_stage_has_an_empty_target(self):
        jobs = [j for j in ci.matrix(ci.load_table(TABLE)) if j["name"] == "ci-three"]
        self.assertEqual({j["target"] for j in jobs}, {""})

    def test_the_matrix_is_json(self):
        self.assertEqual(json.loads(json.dumps(ci.matrix(ci.load_table(TABLE))))[0]["name"], "ci-one")


class Refs(unittest.TestCase):
    """The references to the images in workflows and scripts."""

    def test_a_reference_by_digest_is_read(self):
        self.assertEqual(ci.refs(f"image: {ref('ci-one')}\n"), [("ci-one", DIGEST_A)])

    def test_a_reference_without_a_digest_is_read(self):
        self.assertEqual(ci.refs(f"image: {NS}/ci-one:latest\n"), [("ci-one", None)])

    def test_every_reference_of_a_text_is_read_in_order(self):
        text = f"{ref('ci-two', DIGEST_B)} and\n  {ref('ci-one')}"
        self.assertEqual(ci.refs(text), [("ci-two", DIGEST_B), ("ci-one", DIGEST_A)])

    def test_another_registry_is_not_a_reference(self):
        self.assertEqual(ci.refs(f"ghcr.io/normb/sipnab/ci-one@{DIGEST_A} docker.io/library/debian"), [])

    def test_a_short_digest_is_no_digest(self):
        self.assertEqual(ci.refs(f"{NS}/ci-one@sha256:1234"), [("ci-one", None)])

    def test_good_references_have_no_finding(self):
        texts = {"a.yml": f"{ref('ci-one')}\n{ref('ci-two', DIGEST_B)}", "b.py": ref("ci-one")}
        self.assertEqual(ci.ref_findings(texts, ["ci-one", "ci-two"]), [])

    def test_a_reference_without_a_digest_is_refused(self):
        texts = {"a.yml": f"{NS}/ci-one:latest", "b.yml": ref("ci-one")}
        self.assertEqual(ci.ref_findings(texts, ["ci-one"]), ["a.yml: ci-one is not named by its digest"])

    def test_two_digests_for_one_image_are_refused(self):
        texts = {"a.yml": ref("ci-one"), "b.yml": ref("ci-one", DIGEST_B)}
        self.assertEqual(ci.ref_findings(texts, ["ci-one"]), [f"ci-one is named by two digests: a.yml {DIGEST_A}, b.yml {DIGEST_B}"])

    def test_an_image_the_table_lacks_is_refused(self):
        texts = {"a.yml": ref("ci-one") + " " + ref("ci-gone")}
        self.assertEqual(ci.ref_findings(texts, ["ci-one"]), [f"a.yml: ci-gone is not in {ci.TABLE}"])

    def test_an_image_nothing_runs_is_refused(self):
        texts = {"a.yml": ref("ci-one")}
        self.assertEqual(ci.ref_findings(texts, ["ci-one", "ci-two"]), ["ci-two: no workflow or script runs it"])

    def test_no_text_refuses_every_image(self):
        self.assertEqual(ci.ref_findings({}, ["ci-a"]), ["ci-a: no workflow or script runs it"])

    def test_the_same_digest_in_many_files_passes(self):
        texts = {f"{n}.yml": ref("ci-one") for n in range(5)}
        self.assertEqual(ci.ref_findings(texts, ["ci-one"]), [])

    def test_the_real_tree_holds_every_rule(self):
        images = ci.load_table((ROOT / ci.TABLE).read_text(encoding="utf-8"))
        names = [image.name for image in images]
        unpublished = {image.name for image in images if not image.published}
        self.assertEqual(ci.ref_findings(ci.reference_texts(ROOT), names, unpublished), [])

    # A new image: its first push publishes it, so no file can name its
    # digest before then. The mark lets the table hold it until then.
    def test_an_unpublished_image_nothing_runs_passes(self):
        texts = {"a.yml": ref("ci-one")}
        self.assertEqual(ci.ref_findings(texts, ["ci-one", "ci-new"], {"ci-new"}), [])

    def test_an_unpublished_image_named_by_digest_is_refused(self):
        texts = {"a.yml": ref("ci-one") + " " + ref("ci-new", DIGEST_B)}
        self.assertEqual(
            ci.ref_findings(texts, ["ci-one", "ci-new"], {"ci-new"}),
            [f"a.yml: ci-new is marked unpublished in {ci.TABLE}; remove the mark now that its digest is pinned"],
        )

    def test_an_unpublished_image_named_without_a_digest_is_refused(self):
        texts = {"a.yml": ref("ci-one") + f" {NS}/ci-new:latest"}
        found = ci.ref_findings(texts, ["ci-one", "ci-new"], {"ci-new"})
        self.assertEqual(found, ["a.yml: ci-new is not named by its digest"], "a tag is no pin, marked or not")

    def test_the_mark_does_not_excuse_another_image(self):
        texts = {"a.yml": ref("ci-one")}
        self.assertEqual(ci.ref_findings(texts, ["ci-one", "ci-two", "ci-new"], {"ci-new"}), ["ci-two: no workflow or script runs it"])

    def test_an_unpublished_name_the_table_lacks_changes_nothing(self):
        texts = {"a.yml": ref("ci-one")}
        self.assertEqual(ci.ref_findings(texts, ["ci-one"], {"ci-gone"}), [])

    def test_the_real_table_marks_only_images_no_file_names(self):
        images = ci.load_table((ROOT / ci.TABLE).read_text(encoding="utf-8"))
        named = {n for text in ci.reference_texts(ROOT).values() for n, _ in ci.refs(text)}
        self.assertEqual({i.name for i in images if not i.published} & named, set(), "a pinned image carries no mark")

    # The landing: CI's check-refs runs with landing=True, so a mark cannot
    # reach main and stay there with nothing running its image.
    def test_a_mark_is_refused_at_the_landing(self):
        texts = {"a.yml": ref("ci-one")}
        self.assertEqual(
            ci.ref_findings(texts, ["ci-one", "ci-new"], {"ci-new"}, landing=True),
            [f"ci-new is marked unpublished in {ci.TABLE}: publish it and pin its digest before the landing"],
        )

    def test_no_mark_passes_at_the_landing(self):
        texts = {"a.yml": ref("ci-one")}
        self.assertEqual(ci.ref_findings(texts, ["ci-one"], set(), landing=True), [])

    def test_the_landing_keeps_every_other_rule(self):
        self.assertEqual(ci.ref_findings({}, ["ci-a"], set(), landing=True), ["ci-a: no workflow or script runs it"])

    def test_ci_runs_check_refs_for_the_landing(self):
        text = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        self.assertIn("python3 -I scripts/ci_images.py check-refs --landing", text, "CI holds the PR head to the landing rule")

    def _tree(self, table):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = pathlib.Path(tmp.name)
        (root / ".github/images").mkdir(parents=True)
        (root / ".github/workflows").mkdir(parents=True)
        (root / "scripts").mkdir()
        (root / ci.TABLE).write_text(table, encoding="utf-8")
        (root / ".github/workflows/x.yml").write_text(f"image: {ref('ci-one')}\n", encoding="utf-8")
        (root / "scripts/docs_test.py").write_text("", encoding="utf-8")
        return root

    def test_the_command_refuses_a_mark_with_landing(self):
        root = self._tree("ci-one one.Dockerfile -\nci-new new.Dockerfile - unpublished\n")
        with contextlib.redirect_stderr(io.StringIO()) as err:
            self.assertEqual(ci.main(["check-refs", "--landing"], root=root), 1, "the mark fails the landing")
        self.assertIn("ci-new is marked unpublished", err.getvalue(), "names the image")

    def test_the_command_accepts_a_mark_without_landing(self):
        root = self._tree("ci-one one.Dockerfile -\nci-new new.Dockerfile - unpublished\n")
        self.assertEqual(ci.main(["check-refs"], root=root), 0, "the commit that adds the image")

    def test_the_command_passes_a_tree_without_a_mark_at_the_landing(self):
        root = self._tree("ci-one one.Dockerfile -\n")
        self.assertEqual(ci.main(["check-refs", "--landing"], root=root), 0, "published and pinned")

    def test_check_refs_takes_only_the_landing_flag(self):
        self.assertEqual(ci.main(["check-refs", "--other"]), 2, "an unknown flag is a usage error")

    def test_labels_skip_an_unpublished_image(self):
        images = ci.load_table("ci-a a.Dockerfile - unpublished\n")
        self.assertEqual(ci.labels_to_check(images, {}), [], "nothing to read from the registry yet")

    def test_labels_check_a_published_image_that_is_not_pinned(self):
        images = ci.load_table("ci-a a.Dockerfile -\n")
        self.assertEqual(ci.labels_to_check(images, {}), [("ci-a", None)], "a published image is checked, pinned or not")

    def test_the_reference_files_are_the_workflows_and_the_runner(self):
        paths = set(ci.reference_texts(ROOT))
        self.assertIn(".github/workflows/release.yml", paths)
        self.assertIn("scripts/docs_test.py", paths)


class Labels(unittest.TestCase):
    """An image's label against its Dockerfile, from `imagetools inspect`."""

    def inspect(self, labels):
        return {p: {"config": {"Labels": dict(labels)}} for p in ("linux/amd64", "linux/arm64")}

    def test_both_platforms_with_the_recipe_pass(self):
        self.assertEqual(ci.label_findings("ci-one", "abc", self.inspect({ci.LABEL: "abc"})), [])

    def test_another_recipe_is_refused(self):
        found = ci.label_findings("ci-one", "abc", self.inspect({ci.LABEL: "old"}))
        self.assertEqual(found, [f"ci-one linux/amd64: built from another {ci.LABEL} (old), not this tree's (abc); rebuild it and pin the new digest", f"ci-one linux/arm64: built from another {ci.LABEL} (old), not this tree's (abc); rebuild it and pin the new digest"])

    def test_a_missing_label_is_refused(self):
        found = ci.label_findings("ci-one", "abc", self.inspect({}))
        self.assertEqual(len(found), 2)
        self.assertIn("(none)", found[0])

    def test_a_missing_platform_is_refused(self):
        inspect = self.inspect({ci.LABEL: "abc"})
        del inspect["linux/arm64"]
        self.assertEqual(ci.label_findings("ci-one", "abc", inspect), ["ci-one: no linux/arm64 image"])

    def test_a_single_platform_answer_is_refused(self):
        # imagetools answers one config, not a map, for a single image.
        self.assertEqual(ci.label_findings("ci-one", "abc", {"config": {"Labels": {ci.LABEL: "abc"}}}), ["ci-one: no linux/amd64 image", "ci-one: no linux/arm64 image"])

    def test_an_image_with_no_labels_at_all_is_refused(self):
        inspect = {p: {"config": {}} for p in ("linux/amd64", "linux/arm64")}
        self.assertEqual(len(ci.label_findings("ci-one", "abc", inspect)), 2)

    def test_another_platform_beside_both_passes(self):
        inspect = self.inspect({ci.LABEL: "abc"})
        inspect["linux/riscv64"] = {"config": {}}
        self.assertEqual(ci.label_findings("ci-one", "abc", inspect), [])


if __name__ == "__main__":
    unittest.main()
