# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Checks that a release binary names no directory of the machine that
built it.

    python3 -I scripts/check_build_paths.py BINARY...

A path of the build means nothing where the binary runs, and ties its bytes
to where it was built. scripts/reproducible-build.sh maps the checkout and
CARGO_HOME to fixed names; this finds what a C library or a build script
compiled in beside them. It fails when a binary is no ELF file, or holds a
path below a directory in ROOTS: temporary and home directories, and the
work directories of GitHub's runners and job containers.

release.yml runs it on each binary it builds. Tested by
scripts/test_check_build_paths.py.
"""

import pathlib
import re
import sys

ROOTS = ("/tmp", "/var/tmp", "/home", "/root", "/github", "/__w", "/__t", "/__e", "/opt/hostedtoolcache")
PATH = re.compile(
    rb"(?:" + b"|".join(re.escape(root.encode()) for root in ROOTS) + rb")/[A-Za-z0-9._][A-Za-z0-9._+/-]*"
)


def build_paths(data):
    """Each path below a directory of ROOTS that `data` holds, once, sorted.
    A match that continues a longer path (/srv/home/x) is not one."""
    return sorted(
        {m[0].decode() for m in PATH.finditer(data) if not re.match(rb"[A-Za-z0-9._-]", data[max(m.start() - 1, 0) : m.start()])}
    )


def main(argv):
    if len(argv) < 2:
        print("usage: check_build_paths.py BINARY...", file=sys.stderr)
        return 2
    bad = False
    for binary in argv[1:]:
        data = pathlib.Path(binary).read_bytes()
        problems = [f"names {path}" for path in build_paths(data)]
        if not data.startswith(b"\x7fELF"):
            problems = ["is no ELF file"]
        for problem in problems:
            print(f"check_build_paths: {binary} {problem}", file=sys.stderr)
        if problems:
            bad = True
        else:
            print(f"check_build_paths: {binary}: ok, it names no directory of the build")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
