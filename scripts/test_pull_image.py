# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/pull-image.sh with a fake docker on PATH: which source it
asks, in which order, and what it prints; and holds the tree to its rule:
each image of another owner that a workflow, a CI image or a script pins has
two registries or more in scripts/image-sources.txt, and none is a job's
`container:` or service, which the runner pulls from one place.

Run with: python3 -I scripts/test_pull_image.py (needs PyYAML).
"""

import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

import yaml

ROOT = pathlib.Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "scripts/pull-image.sh"
TABLE = ROOT / "scripts/image-sources.txt"
OWN = "ghcr.io/normb/vcon-server/"
DIGEST = "sha256:" + "ab" * 32

# Answers `pull` and `image inspect` by the files beside it: `gives` lists
# the references a pull succeeds for, `here` the ones already pulled.
# `calls` gets each command, and a pull after `late` earlier ones succeeds.
FAKE_DOCKER = """\
#!/usr/bin/env bash
dir="$(dirname "$0")"
echo "$*" >> "$dir/calls"
ref="${!#}"
case "$1" in
  image) grep -qxF -- "$ref" "$dir/here" ;;
  pull)
    if [ "$(grep -c '^pull' "$dir/calls")" -gt "$(cat "$dir/late")" ] || grep -qxF -- "$ref" "$dir/gives"; then
      echo "$ref"
    else
      echo "toomanyrequests: Data limit exceeded" >&2
      exit 1
    fi ;;
  *) exit 9 ;;
esac
"""
ROW = "app  one.example/app two.example/lib/app three.example:5000/app\n"


class Fake:
    """The script beside a table of its own, and the fake docker."""

    def __init__(self, table=ROW, gives=(), here=(), late=99):
        self.dir = pathlib.Path(tempfile.mkdtemp(prefix="pull-image-"))
        shutil.copy(SCRIPT, self.dir)
        (self.dir / "image-sources.txt").write_text(table, encoding="utf-8")
        (self.dir / "gives").write_text("".join(f"{r}@{DIGEST}\n" for r in gives), encoding="utf-8")
        (self.dir / "here").write_text("".join(f"{r}@{DIGEST}\n" for r in here), encoding="utf-8")
        (self.dir / "late").write_text(str(late), encoding="utf-8")
        (self.dir / "calls").touch()
        docker = self.dir / "docker"
        docker.write_text(FAKE_DOCKER, encoding="utf-8")
        docker.chmod(0o755)

    def run(self, *args, delays="0"):
        return subprocess.run(
            ["bash", str(self.dir / "pull-image.sh"), *args], capture_output=True, text=True, timeout=60,
            env={"PATH": f"{self.dir}:/usr/bin:/bin", "PULL_DELAYS": delays},
        )

    def pulls(self):
        calls = (self.dir / "calls").read_text(encoding="utf-8").splitlines()
        return [c.split()[-1].removesuffix("@" + DIGEST) for c in calls if c.startswith("pull ")]


class Pull(unittest.TestCase):
    def fake(self, **kw):
        fake = Fake(**kw)
        self.addCleanup(shutil.rmtree, fake.dir)
        return fake

    # success
    def test_the_first_source_that_works_is_the_only_one_asked(self):
        fake = self.fake(gives=["one.example/app", "two.example/lib/app"])
        out = fake.run(f"app@{DIGEST}")
        self.assertEqual((out.returncode, out.stdout), (0, f"one.example/app@{DIGEST}\n"), out.stderr)
        self.assertEqual(fake.pulls(), ["one.example/app"], "one pull")

    def test_a_source_that_refuses_is_followed_by_the_next(self):
        fake = self.fake(gives=["two.example/lib/app"])
        out = fake.run(f"app@{DIGEST}")
        self.assertEqual((out.returncode, out.stdout), (0, f"two.example/lib/app@{DIGEST}\n"), out.stderr)
        self.assertEqual(fake.pulls(), ["one.example/app", "two.example/lib/app"], "in the table's order, with no wait")
        self.assertIn("toomanyrequests", out.stderr, "the registry's own words are in the log")

    def test_a_tag_beside_the_digest_does_not_change_the_row(self):
        out = self.fake(gives=["one.example/app"]).run(f"app:1-slim@{DIGEST}")
        self.assertEqual(out.stdout, f"one.example/app@{DIGEST}\n", out.stderr)

    def test_when_every_source_refuses_the_next_round_asks_them_again(self):
        fake = self.fake(late=3)
        out = fake.run(f"app@{DIGEST}")
        self.assertEqual((out.returncode, out.stdout), (0, f"one.example/app@{DIGEST}\n"), out.stderr)
        self.assertEqual(len(fake.pulls()), 4, "three refusals, then the first source")

    def test_an_image_already_here_from_any_source_is_not_pulled(self):
        fake = self.fake(here=["two.example/lib/app"])
        out = fake.run(f"app@{DIGEST}")
        self.assertEqual((out.returncode, out.stdout), (0, f"two.example/lib/app@{DIGEST}\n"), out.stderr)
        self.assertEqual(fake.pulls(), [], "no pull")

    # failure
    def test_no_source_at_all_is_exit_1_naming_each(self):
        fake = self.fake()
        out = fake.run(f"app@{DIGEST}", delays="0 0")
        self.assertEqual((out.returncode, out.stdout), (1, ""), "nothing to run is printed")
        self.assertEqual(len(fake.pulls()), 9, "three rounds of three sources")
        self.assertIn("in 3 rounds from: one.example/app two.example/lib/app three.example:5000/app", out.stderr, "the last line")

    def test_an_image_without_a_whole_digest_is_refused(self):
        for args in ((), ("app",), ("app:latest",), (f"app@{DIGEST[:-1]}",), (f"@{DIGEST}",), (f"app@{DIGEST}", "x"), (f"app@{DIGEST}\napp@{DIGEST}",)):
            with self.subTest(args=args):
                fake = self.fake()
                out = fake.run(*args)
                self.assertEqual((out.returncode, out.stdout, fake.pulls()), (2, "", []), out.stderr)

    # edge
    def test_a_repository_with_no_row_has_one_source_itself(self):
        fake = self.fake(gives=["ghcr.io/o/r/ci-x"])
        out = fake.run(f"ghcr.io/o/r/ci-x@{DIGEST}")
        self.assertEqual(out.stdout, f"ghcr.io/o/r/ci-x@{DIGEST}\n", out.stderr)

    def test_a_port_is_not_read_as_a_tag(self):
        out = self.fake(gives=["reg.example:5000/app"]).run(f"reg.example:5000/app@{DIGEST}")
        self.assertEqual(out.stdout, f"reg.example:5000/app@{DIGEST}\n", out.stderr)

    def test_a_name_that_only_begins_as_a_row_does_is_another_repository(self):
        out = self.fake(gives=["app-two"]).run(f"app-two@{DIGEST}")
        self.assertEqual(out.stdout, f"app-two@{DIGEST}\n", out.stderr)


# A pinned image: a repository, a tag or none, and the digest.
PIN = re.compile(r"([a-z0-9][a-z0-9./_-]*)(?::[A-Za-z0-9._-]+)?@sha256:[0-9a-f]{64}")


def rows():
    lines = [l.split() for l in TABLE.read_text(encoding="utf-8").splitlines() if l.strip() and not l.startswith("#")]
    return {line[0]: line[1:] for line in lines}, len(lines)


def pinned():
    """{repository of another owner: a file that pins it}. The base image in
    .clusterfuzzlite/ is not read: ClusterFuzzLite's own action builds on it."""
    files = [*(ROOT / ".github/workflows").glob("*.yml"), *(ROOT / ".github/images").glob("*.Dockerfile")]
    files += [p for p in (ROOT / "scripts").iterdir() if p.suffix in (".py", ".sh") and not p.name.startswith("test")]
    return {
        m[1]: path.name
        for path in files
        for m in PIN.finditer(path.read_text(encoding="utf-8"))
        if not m[1].startswith(OWN)
    }


class TheTree(unittest.TestCase):
    def test_each_pinned_image_of_another_owner_has_two_registries(self):
        table, _ = rows()
        for repository, path in pinned().items():
            hosts = {s.split("/")[0] for s in table.get(repository, [])}
            self.assertGreaterEqual(len(hosts), 2, f"{path} pins {repository}: name its sources in {TABLE.name}")

    def test_the_table_names_each_repository_once_and_only_pinned_ones(self):
        table, count = rows()
        self.assertEqual(len(table), count, "a repository has one row")
        self.assertEqual(sorted(table), sorted(pinned()), "no row without a pin")

    def test_each_source_names_its_registry_and_no_version(self):
        for repository, sources in rows()[0].items():
            for source in sources:
                self.assertRegex(source, r"^[a-z0-9.-]+\.[a-z]+/[a-z0-9./_-]+$", f"{repository}: the pin holds the version")

    def test_the_runner_pulls_no_image_of_another_owner(self):
        read = 0
        for path in (ROOT / ".github/workflows").glob("*.yml"):
            for name, job in (yaml.safe_load(path.read_text(encoding="utf-8")).get("jobs") or {}).items():
                images = [job.get("container"), *(job.get("services") or {}).values()]
                images = [i.get("image") if isinstance(i, dict) else i for i in images if i]
                if "${{ matrix.image }}" in images:
                    images += [row["image"] for row in job["strategy"]["matrix"]["include"]]
                    images.remove("${{ matrix.image }}")
                for image in images:
                    read += 1
                    self.assertTrue(image.startswith(OWN), f"{path.name}: {name}: {image}: run it in a step, through {SCRIPT.name}")
        self.assertGreaterEqual(read, 3, "the release build, its rebuild and the check of both")


if __name__ == "__main__":
    unittest.main()
