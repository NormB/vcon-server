# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The floor of mutation testing: the missed mutants that are known, and no other.

    mutants_floor.py ACCEPTED MISSED

MISSED is what a run found, one mutant a line, as cargo-mutants writes missed.txt.
ACCEPTED is the list in the repository, the same lines without line and column, so
that moving code changes nothing. A mutant that is there twice needs two lines.

Exits 1 when MISSED has a mutant that ACCEPTED has not: a test is missing for it, or
the mutant is equivalent to the code. A line of ACCEPTED that the run did not miss
is only named, since a run of one part misses only its own: take it out after a
whole run.
"""

import collections
import pathlib
import re
import sys

PLACE = re.compile(r"^([^:]+):\d+:\d+: ")


def mutants(text):
    """How often each mutant is there, without its place."""
    lines = (line.strip() for line in text.splitlines())
    return collections.Counter(PLACE.sub(r"\1: ", line) for line in lines if line and not line.startswith("#"))


def main(arguments):
    if len(arguments) != 2:
        print("usage: mutants_floor.py ACCEPTED MISSED", file=sys.stderr)
        return 2
    accepted, missed = (mutants(pathlib.Path(name).read_text(encoding="utf-8")) for name in arguments)
    new, gone = missed - accepted, accepted - missed
    for name in sorted(gone.elements()):
        print(f"not missed in this run: {name}")
    for name in sorted(new.elements()):
        print(f"::error::no test notices this change: {name}")
    print(f"mutants_floor: {missed.total()} missed, {accepted.total()} accepted, {new.total()} new")
    return 1 if new else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
