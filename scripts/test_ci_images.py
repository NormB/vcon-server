"""Tests scripts/ci_images.py: the CI images' table, the build matrix, the
label that ties an image to its Dockerfile, and the references the
workflows and the how-to runner make to each image.

Run with: python3 -I scripts/test_ci_images.py
"""

import importlib.util
import json
import pathlib
import sys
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

    def test_a_line_of_four_fields_is_refused(self):
        with self.assertRaisesRegex(ValueError, "three fields"):
            ci.load_table("ci-a a.Dockerfile - extra\n")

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
        names = [image.name for image in ci.load_table((ROOT / ci.TABLE).read_text(encoding="utf-8"))]
        self.assertEqual(ci.ref_findings(ci.reference_texts(ROOT), names), [])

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
