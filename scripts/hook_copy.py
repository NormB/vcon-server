# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Makes one directory equal to another, and leaves what is equal alone.

The commit hook checks a copy of exactly what is staged. That copy was a new
temporary directory each time, so cargo, which knows a file by its path and
its time, built every crate of the workspace again in each of the hook's
eight cargo runs: a commit of one line of a page took 16 to 30 minutes on
2026-12-23. The copy now stays in one place, and this script writes only the
files that differ, so cargo builds only what they reach.

Run with: python3 -I scripts/hook_copy.py <from> <to>
Files are moved out of <from>, which the caller deletes.
"""

import filecmp
import os
import shutil
import stat
import sys


def kind(path):
    """What a path is, without following a link: its type and, for a file,
    whether it can be run; None when nothing is there."""
    try:
        mode = os.lstat(path).st_mode
    except FileNotFoundError:
        return None
    return stat.S_IFMT(mode), bool(mode & stat.S_IXUSR) if stat.S_ISREG(mode) else None


def same(a, b):
    """Whether two paths that are no directories hold the same."""
    if kind(a) != kind(b):
        return False
    if os.path.islink(a):
        return os.readlink(a) == os.readlink(b)
    return filecmp.cmp(a, b, shallow=False)


def remove(path):
    if os.path.isdir(path) and not os.path.islink(path):
        shutil.rmtree(path)
    else:
        os.remove(path)


def sync(source, target):
    """Makes <target> hold what <source> holds; returns how many entries it
    wrote or removed."""
    os.makedirs(target, exist_ok=True)
    changed = 0
    names = set(os.listdir(source))
    for name in set(os.listdir(target)) - names:
        remove(os.path.join(target, name))
        changed += 1
    for name in names:
        a, b = os.path.join(source, name), os.path.join(target, name)
        directory = os.path.isdir(a) and not os.path.islink(a)
        if directory and os.path.isdir(b) and not os.path.islink(b):
            changed += sync(a, b)
            continue
        if not directory and same(a, b):
            continue
        if os.path.lexists(b):
            remove(b)
        shutil.move(a, b)
        changed += 1
    return changed


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("usage: hook_copy.py <from> <to>")
    sync(sys.argv[1], sys.argv[2])
