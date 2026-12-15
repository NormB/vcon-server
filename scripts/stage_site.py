# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Copies into a website directory's static/ the files the site publishes
that are built and tracked elsewhere, so the repository holds one copy of
each. Every build of the site runs it first: scripts/check-site.sh,
scripts/test-site.sh and the Pages workflow (.github/workflows/pages.yml).
The copies are ignored by git (.gitignore).

  python3 -I scripts/stage_site.py <website directory>

Exit status 0 when every file was copied, 1 when the directory has no
static/ directory, 2 on a wrong command line.
"""

import pathlib
import shutil
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# The name under static/, and the tracked file it is copied from.
STAGED = {
    # GET /openapi.json serves this file (crates/vcon-server/src/api.rs,
    # include_str!), and the site publishes it at /openapi.json.
    "openapi.json": ROOT / "crates/vcon-server/openapi.json",
}


def stage(website):
    """Copies each staged file into website/static/ and returns the paths
    written. Exits with a message when website/static is not a directory."""
    static = pathlib.Path(website) / "static"
    if not static.is_dir():
        sys.exit(f"stage_site: {static} is not a directory")
    written = []
    for name, source in STAGED.items():
        target = static / name
        shutil.copyfile(source, target)
        written.append(target)
    return written


def main(arguments):
    if len(arguments) != 1:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    stage(arguments[0])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
