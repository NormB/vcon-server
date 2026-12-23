# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Copies into a website directory's static/ the files the site publishes
that are built and tracked elsewhere, so the repository holds one copy of
each, and writes data/release.toml, the version the footer of each page
names. That is the version of the root Cargo.toml, read as
scripts/advertised_release.py reads it: the Pages workflow deploys a tree
only when its version is the newest published release. Every build of the
site runs this first: scripts/check-site.sh, scripts/test-site.sh and the
Pages workflow (.github/workflows/pages.yml). What it writes is ignored by
git (.gitignore).

  python3 -I scripts/stage_site.py <website directory>

Exit status 0 when every file was written, 1 when the directory has no
static/ directory, 2 on a wrong command line.
"""

import importlib.util
import pathlib
import shutil
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# python3 -I does not search this directory, so the script is loaded by its
# path; loading it must not leave its bytecode in scripts/
# (scripts/test_no_bytecode.py).
sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("advertised_release", ROOT / "scripts/advertised_release.py")
advertised_release = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(advertised_release)

# The name under static/, and the tracked file it is copied from.
STAGED = {
    # GET /openapi.json serves this file (crates/vcon-server/src/api.rs,
    # include_str!), and the site publishes it at /openapi.json.
    "openapi.json": ROOT / "crates/vcon-server/openapi.json",
}


def stage(website):
    """Copies each staged file into website/static/, writes
    website/data/release.toml and returns the paths written. Exits with a
    message when website/static is not a directory."""
    static = pathlib.Path(website) / "static"
    if not static.is_dir():
        sys.exit(f"stage_site: {static} is not a directory")
    written = []
    for name, source in STAGED.items():
        target = static / name
        shutil.copyfile(source, target)
        written.append(target)
    release = pathlib.Path(website) / "data/release.toml"
    release.parent.mkdir(exist_ok=True)
    version = advertised_release.tree_version((ROOT / "Cargo.toml").read_text())
    release.write_text(f'version = "{version}"\n')
    written.append(release)
    return written


def main(arguments):
    if len(arguments) != 1:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    stage(arguments[0])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
