# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""What scripts/libvcon.sh holds the built libvcon to, read from the output
of the tools it runs:

  symbols HEADER   (nm -D --defined-only on standard input) the library
                   exports the functions the header declares and nothing else
  needed VERSION   (readelf -d on standard input) it needs the C library and
                   libgcc_s alone, and its soname is the one of VERSION
  quiet TRACE      (a file of strace -f) between the two getppid calls of
                   tests/c/quiet.c the process asks the system for memory
                   and for nothing else
  abi STATUS OLD NEW   (abidiff's report, with nothing suppressed, on
                   standard input) the exit status of abidiff with
                   tests/abi.suppr and the two sonames: a change of the ABI
                   needs a new soname, and so does a member added in padding,
                   since the `size` of its structure does not tell of it
  version TAG OLD NEW   (git diff --name-only from TAG, of the crates vcon and
                   vcon-capi, on standard input) the version is above the one
                   of the release TAG when a file the library is built from
                   changed, and never below it
  page PAGE OUTPUT     the page shows, in the text block after the example,
                   what the example printed

Each exits 1 naming what is wrong. Tested by scripts/test_libvcon_rules.py.
"""

import pathlib
import re
import sys

# A function the header declares: its name before the parenthesis, at the
# start of a line.
DECLARED = re.compile(r"^[a-z][a-z_ ]*[ *](vcon_[a-z_]+)\(", re.MULTILINE)
LIBRARIES = re.compile(r"libc\.so\.6|libgcc_s\.so\.1|ld-linux-[a-z0-9-]+\.so\.[0-9]+")
# Calls about the process's own memory. mmap is read closer: one of a file
# is no such call.
MEMORY = {"brk", "mmap", "munmap", "mremap", "madvise", "mprotect"}
CALL = re.compile(r"^(?:\[pid +)?\d+\]? +(?:<\.\.\. )?([a-z0-9_]+)")


def symbols(header, nm):
    declared = set(DECLARED.findall(header))
    exported = {line.split()[-1] for line in nm.splitlines() if line.strip()}
    if not declared:
        return ["the header declares no function"]
    return [f"{name} is exported and not in the header" for name in sorted(exported - declared)] + [
        f"{name} is in the header and not exported" for name in sorted(declared - exported)
    ]


def soname_of(version):
    """cargo-c's rule: 0.y.z gives .so.0.y, and x.y.z after it .so.x."""
    major, minor, _ = version.split(".")
    return f"libvcon.so.0.{minor}" if major == "0" else f"libvcon.so.{major}"


def needed(version, dynamic):
    libraries = re.findall(r"\(NEEDED\).*\[(.*)\]", dynamic)
    sonames = re.findall(r"\(SONAME\).*\[(.*)\]", dynamic)
    found = [f"it needs {name}" for name in libraries if not LIBRARIES.fullmatch(name)]
    if not libraries:
        found.append("it names no library it needs: this is no output of readelf -d")
    if sonames != [soname_of(version)]:
        found.append(f"its soname is {sonames}, not {soname_of(version)}")
    return found


def quiet(trace):
    lines = trace.splitlines()
    marks = [i for i, line in enumerate(lines) if (m := CALL.match(line)) and m[1] == "getppid"]
    if len(marks) != 2:
        return [f"the trace has {len(marks)} getppid calls, not 2"]
    found = []
    for line in lines[marks[0] + 1 : marks[1]]:
        m = CALL.match(line)
        if not m or m[1] not in MEMORY or (m[1] == "mmap" and "MAP_ANONYMOUS" not in line):
            found.append(f"a call that is not about memory: {line}")
    return found


PADDED = re.compile(r"type size hasn't changed\n\s*\d+ data member insertion")


def abi(status, old, new, report):
    # abidiff's exit status is bits: 1 an error, 2 a wrong use, 4 a change
    # of the ABI, 8 one that surely breaks it.
    if not old or not new:
        return ["a library has no soname"]
    if status & 3:
        return [f"abidiff failed with status {status}"]
    if old == new and PADDED.search(report):
        return ["a member was added and the size of its structure is the same: make it one that changes the size"]
    if status and old == new:
        return [f"the ABI changed and the soname is still {new}: raise the version of crates/vcon-capi for a break (0.y: y)"]
    return []


# What the library is built from: the sources of both crates, their manifests
# and the header it is installed with.
BUILT = re.compile(r"crates/(vcon|vcon-capi)/(src/.*\.rs|Cargo\.toml)|crates/vcon-capi/assets/vcon\.h")
# Sources that no build of the library reads: they are there for `cargo test`,
# `cargo kani` and `scripts/libvcon.sh panic` alone.
ASIDE = re.compile(r".*/(tests|ietf_examples|proofs|planted)\.rs|.*/src/(.*/)?tests/.*")
VERSION = re.compile(r"(\d+)\.(\d+)\.(\d+)")


def version(tag, old, new, changed):
    parts = [VERSION.fullmatch(number) for number in (old, new)]
    if None in parts:
        return [f"{old!r} in {tag} and {new!r} here are not two versions x.y.z"]
    before, now = (tuple(map(int, match.groups())) for match in parts)
    if now < before:
        return [f"the version is {new}, below the {old} of {tag}"]
    built = [path for path in changed.splitlines() if BUILT.fullmatch(path) and not ASIDE.fullmatch(path)]
    if now > before or not built:
        return []
    return [
        f"the library changed since {tag} and its version is still {old}, so nobody can tell the two apart: "
        "raise the version in crates/vcon-capi/Cargo.toml (in 0.y.z: y for a break of the ABI, z for the rest). "
        "Changed: " + ", ".join(built)
    ]


def shown_output(page):
    """The text block that follows the page's first C block."""
    after = page.partition("\n```c\n")[2]
    block = re.search(r"^```text\n(.*?)^```$", after, re.MULTILINE | re.DOTALL)
    return block[1] if block else None


def page(text, printed):
    shown = shown_output(text)
    if shown is None:
        return ["the page has no text block after its C example"]
    return [] if shown == printed else [f"the page shows\n{shown}and the example prints\n{printed}"]


def main(argv):
    match argv[1:]:
        case ["symbols", header]:
            found = symbols(pathlib.Path(header).read_text(), sys.stdin.buffer.read().decode())
        case ["needed", number]:
            found = needed(number, sys.stdin.buffer.read().decode())
        case ["quiet", trace]:
            found = quiet(pathlib.Path(trace).read_text())
        case ["abi", status, old, new]:
            found = abi(int(status), old, new, sys.stdin.buffer.read().decode())
        case ["version", tag, old, new]:
            found = version(tag, old, new, sys.stdin.buffer.read().decode())
        case ["page", path, output]:
            found = page(pathlib.Path(path).read_text(), pathlib.Path(output).read_text())
        case _:
            print(__doc__, file=sys.stderr)
            return 2
    for problem in found:
        print(f"libvcon {argv[1]}: {problem}", file=sys.stderr)
    if not found:
        print(f"libvcon {argv[1]}: ok")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
