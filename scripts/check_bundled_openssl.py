# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Names the OpenSSL a build bundles, and fails 60 days before the end of
its branch's support.

SQLCipher encrypts the catalogs with the OpenSSL that the crate openssl-src
compiles in. No advisory database lists what openssl-src holds, so nothing
else says when it is out of support: 3.6 ended on 2026-11-01 and the build
went on bundling it.

    python3 -I scripts/check_bundled_openssl.py [--root DIR]
    python3 -I scripts/check_bundled_openssl.py [--root DIR] --binary FILE

Without --binary it reads openssl-src's version, such as 400.0.3+4.0.4, from
Cargo.lock and fuzz/Cargo.lock. It fails when neither names it, when the two
differ, or when the OpenSSL is one scripts/openssl-branches.toml refuses:

- its branch is not in the table;
- it is older than the branch's `oldest`;
- 60 days or fewer are left of the branch's support.

With --binary it also fails unless FILE holds the version text of that
OpenSSL and of no other; release.yml checks each release binary so.

What to do when it fails: website/content/docs/development.md, "The bundled
OpenSSL". Tested by scripts/test_check_bundled_openssl.py.

release.yml runs it in the image of the glibc floor, whose Python has no
tomllib, so it reads both kinds of file by their lines.
"""

import argparse
import datetime as dt
import pathlib
import re
import sys

REPO = pathlib.Path(__file__).resolve().parent.parent
TABLE = "scripts/openssl-branches.toml"
LOCKFILES = ("Cargo.lock", "fuzz/Cargo.lock")
WARN_DAYS = 60

# A lockfile's entry, as cargo writes it.
LOCKED = re.compile(r'^name = "openssl-src"\nversion = "([^"]+)"$', re.MULTILINE)
# A branch of the table. One written otherwise is not read, so it is refused.
ROW = re.compile(
    r'^\[branches\."(\d+\.\d+)"\]\noldest = "(\d+\.\d+\.\d+)"\nsupported_until = (\d{4}-\d\d-\d\d)$', re.MULTILINE
)
# openssl-src's version: its own, then the OpenSSL release it holds.
CRATE_VERSION = re.compile(r"^\d+\.\d+\.\d+\+(\d+\.\d+\.\d+)$")
# What OpenSSL_version() returns, as the library holds it.
VERSION_TEXT = re.compile(rb"OpenSSL (\d+\.\d+\.\d+[^ \0]*) \d{1,2} [A-Z][a-z]{2} \d{4}\0")


class Refused(Exception):
    """The check fails; the message says why."""


def as_tuple(version):
    return tuple(int(part) for part in version.split("."))


def locked(texts):
    """The one openssl-src version the lockfiles name; `texts` is each
    lockfile's text by its path."""
    found = {}
    for path, text in texts.items():
        for version in LOCKED.findall(text):
            found.setdefault(version, []).append(path)
    if not found:
        raise Refused(f"no openssl-src in {' or '.join(texts)}: the bundled OpenSSL cannot be named")
    if len(found) > 1:
        each = "; ".join(f"{version} in {', '.join(paths)}" for version, paths in sorted(found.items()))
        raise Refused(f"the lockfiles hold different versions of openssl-src: {each}")
    return next(iter(found))


def bundled(crate):
    """The OpenSSL release that openssl-src `crate` holds."""
    match = CRATE_VERSION.match(crate)
    if not match:
        raise Refused(f"openssl-src {crate} does not name the OpenSSL release it holds")
    return match[1]


def judge(version, table, today):
    """The line that names `version` and its branch's support; `table` is
    the table's text."""
    branch = version.rpartition(".")[0]
    rows = {name: (oldest, until) for name, oldest, until in ROW.findall(table)}
    if branch not in rows:
        raise Refused(f"OpenSSL {version}: branch {branch} is not in {TABLE}")
    oldest, until = rows[branch]
    if as_tuple(version) < as_tuple(oldest):
        raise Refused(f"OpenSSL {version} is older than {oldest}, the oldest release of {branch} that {TABLE} allows")
    until = dt.date.fromisoformat(until)
    left = (until - today).days
    if left <= WARN_DAYS:
        state = f"ended on {until}" if left < 0 else f"ends on {until}, {left} days from now"
        raise Refused(f"OpenSSL {version}: support for branch {branch} {state}; move to a newer branch")
    last = until - dt.timedelta(days=WARN_DAYS)
    return f"OpenSSL {version}, branch {branch} supported until {until}; this check fails from {last}"


def binary_problem(data, version):
    """Why a binary's bytes are not a build with OpenSSL `version`, or None."""
    held = sorted({match.decode() for match in VERSION_TEXT.findall(data)})
    if held == [version]:
        return None
    return f"holds {'OpenSSL ' + ', '.join(held) if held else 'no OpenSSL version text'}, not OpenSSL {version}"


def main(argv=None, today=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n", 1)[0])
    parser.add_argument("--root", type=pathlib.Path, default=REPO)
    parser.add_argument("--binary", type=pathlib.Path)
    args = parser.parse_args(argv)
    today = today or dt.datetime.now(dt.timezone.utc).date()
    try:
        crate = locked({name: (args.root / name).read_text(encoding="utf-8") for name in LOCKFILES})
        version = bundled(crate)
        table = (args.root / TABLE).read_text(encoding="utf-8")
        line = judge(version, table, today)
        if args.binary and (problem := binary_problem(args.binary.read_bytes(), version)):
            raise Refused(f"{args.binary} {problem}")
    except (OSError, Refused) as error:
        print(f"check_bundled_openssl: {error}", file=sys.stderr)
        return 1
    print(f"check_bundled_openssl: openssl-src {crate}: {line}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
