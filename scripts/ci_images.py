# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The CI images: the table that names them, the build matrix, the label that
ties each published image to the Dockerfile and target it was built from,
and the rules for the references the workflows and the how-to runner make.

Each image is built once by .github/workflows/ci-images.yml, for linux/amd64
and linux/arm64, with the packages its jobs used to install from the
distributions' mirrors on every run, and is referenced by digest. A
reference without a digest, two digests for one image, a reference to an
image the table lacks, or an image nothing runs is refused (`check-refs`, in
the commit hook through scripts/test_ci_images.py). A pinned image whose
label is not the recipe of this tree's Dockerfile and target is refused too
(`check-labels`, in CI: it reads the registry): a Dockerfile change needs a
new build and a new digest.

Usage:
  python3 -I scripts/ci_images.py matrix              the build jobs, as JSON
  python3 -I scripts/ci_images.py recipe <name>       the label value for an image
  python3 -I scripts/ci_images.py check-refs          the reference rules, on this tree
  python3 -I scripts/ci_images.py check-refs --landing   and no image marked unpublished (CI)
  python3 -I scripts/ci_images.py check-labels        each pinned image's label (needs docker)
"""

import dataclasses
import hashlib
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
TABLE = ".github/images/images.txt"
IMAGES_DIR = ".github/images"
NAMESPACE = "ghcr.io/normb/vcon-server"
LABEL = "vcon-server.ci.recipe"
# Each platform, and the GitHub runner that builds it natively.
PLATFORMS = {"linux/amd64": "ubuntu-24.04", "linux/arm64": "ubuntu-24.04-arm"}
NAME = re.compile(r"ci-[a-z0-9]+(?:-[a-z0-9]+)*")
DOCKERFILE = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*\.Dockerfile")
REF = re.compile(re.escape(NAMESPACE) + r"/(" + NAME.pattern + r")(?![a-z0-9-])(?:@(sha256:[0-9a-f]{64})(?![0-9a-f]))?")


@dataclasses.dataclass(frozen=True)
class Image:
    name: str
    dockerfile: str
    target: str | None  # None: the Dockerfile's last stage
    published: bool = True


# The fourth field of a new image's line until its first push has published
# it: no file can name its digest before that push, so check-refs accepts
# the image with no reference while it is marked, refuses a reference to it,
# and, for the landing (CI), refuses the mark itself.
UNPUBLISHED = "unpublished"


def load_table(text, where=TABLE):
    """The images of the table in `text`, in its order. Raises ValueError on
    a line that is not `<name> <file> <target or -> [unpublished]`, a name without the
    `ci-` form, a file that is not a Dockerfile of the directory, a name
    written twice, two names for one file and target, or no image."""
    images = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        fields = line.split()
        if len(fields) not in (3, 4) or (len(fields) == 4 and fields[3] != UNPUBLISHED):
            raise ValueError(
                f"{where}:{n}: a line has three fields (name, Dockerfile, target or -), "
                f"and `{UNPUBLISHED}` as a fourth until the first publish: {line!r}"
            )
        name, dockerfile, target = fields[:3]
        if not NAME.fullmatch(name):
            raise ValueError(f"{where}:{n}: {name} is not a name of the form ci-<words>")
        if not DOCKERFILE.fullmatch(dockerfile):
            raise ValueError(f"{where}:{n}: {dockerfile} is not a <name>.Dockerfile of {IMAGES_DIR}")
        image = Image(name, dockerfile, None if target == "-" else target, len(fields) == 3)
        for other in images:
            if other.name == name:
                raise ValueError(f"{where}:{n}: {name} is written twice")
            if (other.dockerfile, other.target) == (image.dockerfile, image.target):
                raise ValueError(f"{where}:{n}: {name} builds what {other.name} builds")
        images.append(image)
    if not images:
        raise ValueError(f"{where}: no image")
    return images


def recipe(text, target):
    """The label value of an image built from Dockerfile `text` at `target`
    (None: the last stage): the sha256 of both."""
    return hashlib.sha256(f"{'' if target is None else 'target ' + target}\n{text}".encode()).hexdigest()


def matrix(images):
    """The build jobs: one an image and a platform."""
    return [
        {
            "name": image.name,
            "dockerfile": f"{IMAGES_DIR}/{image.dockerfile}",
            "target": image.target or "",
            "platform": platform,
            "arch": platform.split("/")[1],
            "runner": runner,
        }
        for image in images
        for platform, runner in PLATFORMS.items()
    ]


def refs(text):
    """Each reference to a CI image in `text`, in order: (name, digest or
    None)."""
    return [(m[1], m[2]) for m in REF.finditer(text)]


def ref_findings(texts, names, unpublished=frozenset(), landing=False):
    """What is wrong with the references in `texts` ({path: text}) to the
    images `names` of the table, of which `unpublished` carry the mark;
    `landing` refuses the mark itself."""
    found = []
    digests = {}
    for path, text in texts.items():
        for name, digest in refs(text):
            if name not in names:
                found.append(f"{path}: {name} is not in {TABLE}")
                continue
            if digest is None:
                found.append(f"{path}: {name} is not named by its digest")
                continue
            if name in unpublished:
                found.append(f"{path}: {name} is marked {UNPUBLISHED} in {TABLE}; remove the mark now that its digest is pinned")
                continue
            digests.setdefault(name, {}).setdefault(digest, path)
    for name in names:
        seen = digests.get(name, {})
        if name in unpublished:
            if landing:
                found.append(f"{name} is marked {UNPUBLISHED} in {TABLE}: publish it and pin its digest before the landing")
            continue
        if len(seen) > 1:
            found.append(f"{name} is named by two digests: " + ", ".join(f"{path} {digest}" for digest, path in seen.items()))
        elif not seen and not any(n == name for text in texts.values() for n, _ in refs(text)):
            found.append(f"{name}: no workflow or script runs it")
    return found


def labels_to_check(images, pinned):
    """(name, pinned digest or None) of each image check-labels reads: every
    published one; an unpublished image has nothing in the registry yet."""
    return [(i.name, pinned.get(i.name)) for i in images if i.published]


def reference_texts(root):
    """The files that may run a CI image: every workflow, and the how-to
    runner."""
    root = pathlib.Path(root)
    paths = sorted((root / ".github/workflows").glob("*.yml")) + [root / "scripts/docs_test.py"]
    return {str(p.relative_to(root)): p.read_text(encoding="utf-8") for p in paths}


def label_findings(name, want, inspect):
    """What is wrong with the image `name` as `docker buildx imagetools
    inspect --format '{{json .Image}}'` describes it (`inspect`: a map of
    platform to image config): each platform of PLATFORMS must be there,
    with the label LABEL equal to `want`."""
    found = []
    for platform in PLATFORMS:
        image = inspect.get(platform) if isinstance(inspect.get(platform), dict) else None
        if image is None:
            found.append(f"{name}: no {platform} image")
            continue
        got = (image.get("config") or {}).get("Labels") or {}
        if got.get(LABEL) != want:
            found.append(f"{name} {platform}: built from another {LABEL} ({got.get(LABEL) or '(none)'}), not this tree's ({want}); rebuild it and pin the new digest")
    return found


def _table(root=ROOT):
    return load_table((pathlib.Path(root) / TABLE).read_text(encoding="utf-8"))


def _recipe_of(image, root=ROOT):
    return recipe((pathlib.Path(root) / IMAGES_DIR / image.dockerfile).read_text(encoding="utf-8"), image.target)


def main(argv, root=ROOT):
    if not argv:
        print(__doc__, file=sys.stderr)
        return 2
    images = _table(root)
    if argv[0] == "matrix" and len(argv) == 1:
        print(json.dumps(matrix(images)))
        return 0
    if argv[0] == "recipe" and len(argv) == 2:
        for image in images:
            if image.name == argv[1]:
                print(_recipe_of(image, root))
                return 0
        print(f"ci_images: no image {argv[1]} in {TABLE}", file=sys.stderr)
        return 2
    if argv[0] == "check-refs" and argv[1:] in ([], ["--landing"]):
        found = ref_findings(
            reference_texts(root), [i.name for i in images], {i.name for i in images if not i.published},
            landing=argv[1:] == ["--landing"],
        )
        for line in found:
            print(f"ci_images: {line}", file=sys.stderr)
        return 1 if found else 0
    if argv[0] == "check-labels" and len(argv) == 1:
        pinned = {}
        for text in reference_texts(root).values():
            for name, digest in refs(text):
                if digest:
                    pinned[name] = digest
        found = []
        checked = labels_to_check(images, pinned)
        for name, digest in checked:
            if digest is None:
                found.append(f"{name}: not pinned anywhere")
                continue
            image = next(i for i in images if i.name == name)
            ref = f"{NAMESPACE}/{name}@{digest}"
            out = subprocess.run(
                ["docker", "buildx", "imagetools", "inspect", ref, "--format", "{{json .Image}}"],
                capture_output=True, text=True, timeout=120, check=False,
            )
            if out.returncode != 0:
                found.append(f"{ref}: cannot be read: {out.stderr.strip()}")
                continue
            found += label_findings(name, _recipe_of(image, root), json.loads(out.stdout))
        for line in found:
            print(f"ci_images: {line}", file=sys.stderr)
        if not found:
            print(f"ci_images: {len(checked)} images, each built from this tree's Dockerfile and target")
        return 1 if found else 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
