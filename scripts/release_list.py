# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The one list of the releases whose data this build must open, and the
parts of the docs written from it.

THE SOURCE is scripts/docs-test-pins.txt: a release is listed when its
x86_64 archive is pinned there, from 0.4.0 on (the first release the
on-disk format rule covers). Pinning a release's assets is the first step
of adding it, since nothing can be made from an archive not pinned. Read
from this one list:

- scripts/make-format-fixtures.py's RELEASES and PG_RELEASES;
- the size tables of website/content/docs/on-disk-format.md (the bytes of
  every file under each release's fixture directory, between the markers
  `<!-- release_list.py: data sizes -->` or
  `<!-- release_list.py: postgres data sizes -->` and
  `<!-- release_list.py: end -->`);
- the release ranges of website/content/docs/production-checklist.md;
- the `release!` and `pg_release!` lines of
  crates/vcon-server/tests/formats.rs, one test module a release (with
  `older` when the release wrote a `catalog` version below the one the
  page states for this build), between the lines
  `// release_list.py: release lines` or
  `// release_list.py: postgres release lines` and
  `// release_list.py: end`. They stay one test a release and case, not
  one loop over the releases: the PostgreSQL cases take up to 16 s a
  release on CI, so a loop over 14 releases would pass nextest's 180 s
  limit for one test.

formats.rs holds the fixture directories to the pinned releases
(every_released_binary_since_0_4_0_has_a_fixture) and the lines to the
directories (every_fixture_has_its_test_module_and_every_module_a_fixture).

  python3 -I scripts/release_list.py write [--root DIR]   writes the pages
  python3 -I scripts/release_list.py check [--root DIR]   fails when a page
                                                          is not what write
                                                          would make

Exit status 0 when it passes, 1 when a page is behind or an input is
missing (each reason on stderr), 2 on a wrong command line.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PINS = "scripts/docs-test-pins.txt"
FORMATS = "crates/vcon-server/tests/data/formats"
PG_FORMATS = "crates/vcon-server/tests/data/formats-postgres"
PAGE = "website/content/docs/on-disk-format.md"
CHECKLIST = "website/content/docs/production-checklist.md"
FORMATS_RS = "crates/vcon-server/tests/formats.rs"

# The first release the on-disk format rule covers, and the first release
# binary with the `postgres` feature (`strings` finds tokio-postgres in
# 0.4.6's binary and in none before it).
FIRST = (0, 4, 0)
PG_FIRST = (0, 4, 6)

ARCHIVE = re.compile(
    r"^[0-9a-f]{64}  https://github\.com/NormB/vcon-server/releases/download/"
    r"v(?P<release>\d+\.\d+\.\d+)/vcon-server-(?P=release)-x86_64-unknown-linux-gnu\.tar\.gz$"
)
END = "<!-- release_list.py: end -->"
BLOCKS = {
    "data sizes": FORMATS,
    "postgres data sizes": PG_FORMATS,
}
# The checklist's sentences: (pattern, which list's range).
RANGES = (
    (re.compile(r"released binary from \d+\.\d+\.\d+ to \d+\.\d+\.\d+;"), "released binary from {first} to {last};", False),
    (re.compile(r"From \d+\.\d+\.\d+ to \d+\.\d+\.\d+ it"), "From {first} to {last} it", True),
)


class ReleaseListError(Exception):
    """An input the pages cannot be written from."""


def order(release):
    return tuple(int(part) for part in release.split("."))


def releases(pins_text):
    """The releases with a pinned x86_64 archive, from 0.4.0 on, oldest first."""
    found = set()
    for line in pins_text.splitlines():
        matched = ARCHIVE.match(line.strip())
        if matched and order(matched["release"]) >= FIRST:
            found.add(matched["release"])
    return tuple(sorted(found, key=order))


def postgres_releases(listed):
    """The releases of `listed` whose binaries have the `postgres` feature."""
    return tuple(r for r in listed if order(r) >= PG_FIRST)


def tree_bytes(path):
    """The total size of the regular files under `path`."""
    return sum(p.stat().st_size for p in pathlib.Path(path).rglob("*") if p.is_file())


def size_table(directory, listed):
    """A table of each release of `listed` and the bytes of its fixture."""
    rows = ["| Release | Bytes |", "|---|---|"]
    for release in listed:
        fixture = pathlib.Path(directory) / release
        if not fixture.is_dir():
            raise ReleaseListError(
                f"{release} is pinned, and {fixture} does not exist: write it with "
                "scripts/make-format-fixtures.py (website/content/docs/on-disk-format.md, "
                "\"Adding a release\")"
            )
        rows.append(f"| {release} | {tree_bytes(fixture):,} |")
    return "\n".join(rows) + "\n"


def fill_block(text, name, body, where):
    begin = f"<!-- release_list.py: {name} -->"
    if text.count(begin) != 1:
        raise ReleaseListError(f"{where}: {text.count(begin)} markers {begin!r}, not one ({name})")
    head, rest = text.split(begin, 1)
    if END not in rest:
        raise ReleaseListError(f"{where}: no {END!r} after {begin!r} ({name})")
    _, tail = rest.split(END, 1)
    # Blank lines around the table, so Markdown ends it before the marker.
    return f"{head}{begin}\n\n{body}\n{END}{tail}"


def fill_ranges(text, listed, where):
    for pattern, template, postgres in RANGES:
        chosen = postgres_releases(listed) if postgres else listed
        if len(pattern.findall(text)) != 1:
            raise ReleaseListError(f"{where}: {len(pattern.findall(text))} sentences match {pattern.pattern!r}, not one")
        text = pattern.sub(template.format(first=chosen[0], last=chosen[-1]), text)
    return text


def table_rows(text, heading):
    """The rows of the first table under the line `heading`, each a list of
    its cells with backquotes and spaces trimmed, the header first."""
    lines = text.splitlines()
    if heading not in lines:
        return []
    rows = []
    for line in lines[lines.index(heading) + 1:]:
        if line.startswith("|"):
            if not line.startswith("|---"):
                rows.append([cell.strip().strip("`") for cell in line.strip().strip("|").split("|")])
        elif rows or line.startswith("#"):
            break
    return rows


def catalog_versions(page_text):
    """(the `catalog` version this build writes, {release: the `catalog`
    version it wrote}), from the page's two tables."""
    formats = table_rows(page_text, "## The formats")
    current = [row for row in formats[1:] if row and row[0] == "catalog"]
    if not formats or len(current) != 1 or "Version" not in formats[0]:
        raise ReleaseListError(f"{PAGE}: no `catalog` row with a Version under \"## The formats\"")
    wrote = table_rows(page_text, "## What each release wrote")
    if not wrote or "catalog" not in wrote[0]:
        raise ReleaseListError(f"{PAGE}: no `catalog` column under \"## What each release wrote\"")
    at = wrote[0].index("catalog")
    return current[0][formats[0].index("Version")], {row[0]: row[at] for row in wrote[1:]}


def older_releases(wrote, current):
    """The releases of `wrote` whose `catalog` version is below `current`:
    only their data can test a migration of it."""
    return {release for release, version in wrote.items() if int(version) < int(current)}


def module_lines(listed, wrote, current):
    """The `release!` lines of tests/formats.rs, one a release, oldest first."""
    missing = [r for r in listed if r not in wrote]
    if missing:
        raise ReleaseListError(
            f"{', '.join(missing)} pinned, and not in {PAGE}'s table \"## What each release wrote\": "
            "add a row for each"
        )
    older = older_releases({r: wrote[r] for r in listed}, current)
    lines = []
    for release in listed:
        flag = ", older" if release in older else ""
        lines.append(f'release!(release_{release.replace(".", "_")}, "{release}"{flag});')
    return "\n".join(lines) + "\n"


def pg_module_lines(listed):
    """The `pg_release!` lines of tests/formats.rs."""
    lines = [f'pg_release!(pg_release_{r.replace(".", "_")}, "{r}");' for r in postgres_releases(listed)]
    return "\n".join(lines) + "\n"


def fill_lines(text, name, body):
    """`body` between the line `// release_list.py: <name>` and the next
    `// release_list.py: end` line of tests/formats.rs."""
    begin = f"// release_list.py: {name}\n"
    end = "// release_list.py: end\n"
    if text.count(begin) != 1:
        raise ReleaseListError(f"{FORMATS_RS}: {text.count(begin)} lines {begin.strip()!r}, not one ({name})")
    head, rest = text.split(begin, 1)
    if end not in rest:
        raise ReleaseListError(f"{FORMATS_RS}: no {end.strip()!r} after {begin.strip()!r} ({name})")
    _, tail = rest.split(end, 1)
    return f"{head}{begin}{body}{end}{tail}"


def render(root):
    """{path: text} of each page as `write` makes it, from the files under root."""
    root = pathlib.Path(root)
    listed = releases((root / PINS).read_text())
    if not listed:
        raise ReleaseListError(f"{PINS} pins no vcon-server x86_64 archive from 0.4.0 on")
    page = (root / PAGE).read_text()
    for name, directory in BLOCKS.items():
        chosen = postgres_releases(listed) if directory == PG_FORMATS else listed
        page = fill_block(page, name, size_table(root / directory, chosen), PAGE)
    checklist = fill_ranges((root / CHECKLIST).read_text(), listed, CHECKLIST)
    current, wrote = catalog_versions(page)
    tests = fill_lines((root / FORMATS_RS).read_text(), "release lines", module_lines(listed, wrote, current))
    tests = fill_lines(tests, "postgres release lines", pg_module_lines(listed))
    return {PAGE: page, CHECKLIST: checklist, FORMATS_RS: tests}


def main(argv):
    usage = "usage: release_list.py write|check [--root DIR]"
    if not argv or argv[0] not in ("write", "check") or len(argv) not in (1, 3) or (
        len(argv) == 3 and argv[1] != "--root"
    ):
        print(usage, file=sys.stderr)
        return 2
    root = pathlib.Path(argv[2]) if len(argv) == 3 else ROOT
    try:
        pages = render(root)
    except (ReleaseListError, OSError) as error:
        print(f"release_list: {error}", file=sys.stderr)
        return 1
    behind = [path for path, text in pages.items() if (root / path).read_text() != text]
    if argv[0] == "write":
        for path in behind:
            (root / path).write_text(pages[path])
        return 0
    for path in behind:
        print(f"release_list: {path} is not what the pinned releases and their fixtures give; "
              "run python3 -I scripts/release_list.py write", file=sys.stderr)
    return 1 if behind else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
