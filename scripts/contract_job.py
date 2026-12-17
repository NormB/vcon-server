#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The advisory `Contract` job (.github/workflows/contract.yml): compares
this tree's contract with the newest release tag.

    python3 -I scripts/contract_job.py

It picks the newest release tag (`vMAJOR.MINOR.PATCH`, compared as
numbers; a tag with a suffix such as `-rc1` is not a release), says which
one, and runs `scripts/contract_diff.py --against <tag>`, whose output and
exit status it keeps: 0 no breaking change, 1 at least one, 2 nothing was
decided. With no release tag it compares nothing and exits 0.

Releases up to 0.4.10 do not mark the problem `type` member of
openapi.json as an open list (`x-vcon-server-open-enum`). While the tag
compared lacks the mark, the job says so first: each problem type added
since then reads as a breaking change to the responses that can carry a
problem document, until a release carries the mark.

A release pull request, whose `Cargo.toml` version is newer than the
newest release tag, makes the release that holds the changes accepted
against that tag (contract/accepted.json). Once its tag exists, the next
pull request compares with it, and each such entry is stale. So the job
refuses a release pull request while accepted.json holds an entry against
the newest tag, and names the edit: move the entry to
contract/refusal-proofs.json with `"released_in": "vX.Y.Z"` (the version
being released) in place of `"against"`. On that pull request the proofs
released in its version are accepted against the newest tag as the
entries were, so the release pull request and the first pull request
after its tag both pass.

It reads the tags and the files at the tag with git only, from the clone
the job's checkout made, and calls no GitHub API.
"""

from __future__ import annotations

import importlib.util
import json
import pathlib
import re
import sys

# No bytecode beside the scripts for the module loaded by path
# (scripts/test_no_bytecode.py).
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
RELEASE = re.compile(r"v(\d+)\.(\d+)\.(\d+)")
# The version of the work tree: the first `version` line of Cargo.toml,
# which is [workspace.package]'s.
VERSION = re.compile(r'^version = "(\d+\.\d+\.\d+)"$', re.M)
CARGO_PATH = "Cargo.toml"
PROOFS_PATH = "contract/refusal-proofs.json"


def _contract_diff():
    spec = importlib.util.spec_from_file_location("contract_diff", HERE / "contract_diff.py")
    module = importlib.util.module_from_spec(spec)
    # A dataclass with postponed annotations finds its module in sys.modules.
    sys.modules["contract_diff"] = module
    spec.loader.exec_module(module)
    return module


cd = _contract_diff()


def newest_tag(names) -> str | None:
    """The newest release tag of `names` (one tag name each), or None."""
    best = None
    for name in names:
        m = RELEASE.fullmatch(name.strip())
        if m:
            key = tuple(int(p) for p in m.groups())
            if best is None or key > best[0]:
                best = (key, name.strip())
    return best[1] if best else None


def _number(tag: str) -> tuple:
    return tuple(int(p) for p in RELEASE.fullmatch(tag).groups())


def releasing(cargo_text: str | None, tag: str) -> str | None:
    """The tag the work tree will be released as (`vX.Y.Z` of its
    Cargo.toml version) when that is newer than `tag`, the newest release
    tag; None for any other tree."""
    m = VERSION.search(cargo_text or "")
    if m is None:
        return None
    version = f"v{m.group(1)}"
    return version if _number(version) > _number(tag) else None


def released_proofs(proofs_text: str | None, version: str, tag: str) -> list:
    """The proofs of PROOFS_PATH (its text, or None without the file)
    released in `version`, as accepted entries against `tag`."""
    if proofs_text is None:
        return []
    proofs = json.loads(proofs_text).get("proofs")
    if not isinstance(proofs, list):
        raise cd.ContractError(f"{PROOFS_PATH} has no `proofs` list")
    return [{**p, "against": tag} for p in proofs if p.get("released_in") == version]


def held_entries(entries: list, version: str, tag: str) -> list[str]:
    """One line for each accepted entry against `tag` that the release
    `version` holds, with the edit that retires it."""
    return [f"contract: {version} holds this change accepted against {tag}: move its entry from "
            f"{cd.ACCEPTED_PATH} to {PROOFS_PATH}, with \"released_in\": \"{version}\" in place of "
            f"\"against\": {e.get('change')}"
            for e in entries if e.get("against") == tag]


def _text(path: pathlib.Path) -> str | None:
    return path.read_text(encoding="utf-8") if path.exists() else None


def open_enum_note(tag: str, openapi_text: str | None) -> str | None:
    """The note the job prints when the openapi.json at `tag` (its text, or
    None when the tag has none) lacks the open-enum mark."""
    if openapi_text is None or cd.OPEN_ENUM in openapi_text:
        return None
    return (f"contract: note: {tag}'s openapi.json does not mark the problem `type` as an open list "
            f"({cd.OPEN_ENUM}), as releases up to 0.4.10 do not. Each problem type added since then "
            "is reported as breaking for every response that can carry a problem document, until the "
            "newest release tag carries the mark.")


def run(root, git) -> int:
    """The job on the work tree `root`, reading git through
    `git(args) -> (code, stdout)`. Returns the exit status."""
    rc, out = git(["tag", "--list", "v*"])
    if rc != 0:
        print("contract: git could not list the tags; nothing was decided", file=sys.stderr)
        return 2
    tag = newest_tag(out.splitlines())
    if tag is None:
        print("contract: no release tag (vMAJOR.MINOR.PATCH); nothing to compare")
        return 0
    print(f"contract: comparing the work tree with {tag}, the newest release tag")
    rc, text = git(["show", f"{tag}:{cd.OPENAPI_PATH}"])
    note = open_enum_note(tag, text if rc == 0 else None)
    if note:
        print(note)
    root = pathlib.Path(root)
    version = releasing(_text(root / CARGO_PATH), tag)
    if version is None:
        return cd.against(tag, root, git)
    print(f"contract: the work tree is {version}, a release not tagged yet: no change accepted "
          f"against {tag} may stay in {cd.ACCEPTED_PATH}")
    try:
        held = held_entries(cd._accepted_entries(root), version, tag)
        extra = released_proofs(_text(root / PROOFS_PATH), version, tag)
    except (OSError, ValueError, cd.ContractError) as e:
        print(f"contract: {e}; nothing was decided", file=sys.stderr)
        return 2
    rc = cd.against(tag, root, git, extra)
    for line in held:
        print(line)
    if rc == 2:
        return 2
    return 1 if held or rc else 0


def main(argv: list[str]) -> int:
    if argv:
        print("usage: contract_job.py", file=sys.stderr)
        return 2
    root = HERE.parent
    return run(root, cd.git_runner(root))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
