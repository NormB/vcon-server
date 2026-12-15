# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Checks the site's RFC 9116 security.txt, and that it is not near its Expires.

The file is website/static/.well-known/security.txt and the site serves it at
https://vcon-server.com/.well-known/security.txt. RFC 9116 requires a
`Contact` and exactly one `Expires` (sections 2.5.3 and 2.5.5); a file past
its `Expires` is stale and "should not be used" (section 5.3). This check
fails while 30 days or fewer are left, so the file is renewed before it
expires, and when `Expires` is more than 366 days away (the RFC recommends
less than a year).

It also holds the file to the project, so the two cannot drift apart:

- the first `Contact` is the private report form SECURITY.md sends a
  reporter to: <repo>/security/advisories/new, with <repo> the `repo` of
  website/config.toml's [extra];
- `Canonical` is the site's own URL of the file, from `base_url`;
- `Policy` is SECURITY.md on main, and `Preferred-Languages` is present.

    check_security_txt.py --file website/static/.well-known/security.txt
    check_security_txt.py --site <built site>   the tree zola built

`--site` also refuses any hidden path in the built tree other than
`.well-known/`: pages.yml uploads hidden paths (include-hidden-files) so
that `.well-known/` is deployed, and nothing else hidden may ride along.
scripts/check-site.sh runs `--site` on every build: CI's website job and
the deploy.

To renew: set `Expires` in the file to a date at most 366 days from today,
and commit it.

Run with: python3 -I scripts/check_security_txt.py (from anywhere). Exit
status 0 when the file passes, 1 when it does not (each problem on standard
error), 2 on a usage error. Tested by scripts/test_check_security_txt.py,
which the commit hook runs.
"""

import argparse
import datetime as dt
import pathlib
import re
import sys
import tomllib

sys.dont_write_bytecode = True

REPO = pathlib.Path(__file__).resolve().parent.parent
WELL_KNOWN = ".well-known"
PATH = "/.well-known/security.txt"
WARN_DAYS = 30
MAX_DAYS = 366

# Section 4 ABNF: the registered fields whose values are URIs.
URI_FIELDS = ("acknowledgments", "canonical", "contact", "encryption", "hiring", "policy")
NAMES = {
    "acknowledgments": "Acknowledgments",
    "canonical": "Canonical",
    "contact": "Contact",
    "encryption": "Encryption",
    "expires": "Expires",
    "hiring": "Hiring",
    "policy": "Policy",
    "preferred-languages": "Preferred-Languages",
}

# field-name (RFC 5322 section 3.6.8): printable US-ASCII except ":".
FIELD = re.compile(r"^([\x21-\x39\x3b-\x7e]+): (.*)$")
# URI (RFC 3986 section 3): a scheme, then only characters a URI may hold.
URI = re.compile(r"^[A-Za-z][A-Za-z0-9+.\-]*:(?:[A-Za-z0-9\-._~:/?#\[\]@!$&'()*+,;=]|%[0-9A-Fa-f]{2})*$")
# date-time (RFC 3339 section 5.6): the offset is required.
DATE_TIME = re.compile(r"^(\d{4})-(\d{2})-(\d{2})[Tt](\d{2}):(\d{2}):(\d{2})(\.\d+)?([Zz]|[+-]\d{2}:\d{2})$")
# Language-Tag (RFC 5646 section 2.1), the langtag shape.
LANG_TAG = re.compile(r"^[A-Za-z]{2,8}(?:-[A-Za-z0-9]{1,8})*$")
# The words with which SECURITY.md sends a reporter to the private form.
REPORT_ROUTE = '"Report a vulnerability"'


def parse_date_time(value):
    """The aware datetime an RFC 3339 date-time names, or None."""
    m = DATE_TIME.match(value)
    if not m:
        return None
    year, month, day, hour, minute, second = (int(g) for g in m.groups()[:6])
    frac = m.group(7) or ""
    micro = int((frac[1:] + "000000")[:6]) if frac else 0
    off = m.group(8)
    if off in ("Z", "z"):
        tz = dt.timezone.utc
    else:
        sign = 1 if off[0] == "+" else -1
        hours, minutes = int(off[1:3]), int(off[4:6])
        if hours > 23 or minutes > 59:
            return None
        tz = dt.timezone(sign * dt.timedelta(hours=hours, minutes=minutes))
    try:
        return dt.datetime(year, month, day, hour, minute, second, micro, tzinfo=tz)
    except ValueError:
        return None


def parse(data):
    """(fields, problems): fields as (line number, lower-case name, value)."""
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as e:
        return [], [f"the file is not UTF-8 ({e.reason} at byte {e.start})"]
    found, bad = [], []
    if text and not text.endswith("\n"):
        bad.append("the last line has no line end (RFC 9116 section 2.2)")
    for number, line in enumerate(text.split("\n"), start=1):
        line = line.removesuffix("\r").rstrip(" \t")
        if not line or line.startswith("#"):
            continue
        m = FIELD.match(line)
        if not m:
            bad.append(f"line {number} is not a field (`Name: value`) or a comment: {line[:60]!r}")
            continue
        found.append((number, m.group(1).lower(), m.group(2).strip(" \t")))
    return found, bad


def problems(data, now):
    """Every way `data` fails RFC 9116 or is near its Expires at `now`."""
    if now.tzinfo is None or now.utcoffset() is None:
        raise ValueError("now needs a time zone")
    found, bad = parse(data)
    by_name = {}
    for number, name, value in found:
        by_name.setdefault(name, []).append((number, value))

    if not by_name.get("contact"):
        bad.append("no Contact field (RFC 9116 section 2.5.3 requires one)")
    for name in URI_FIELDS:
        for number, value in by_name.get(name, []):
            label = NAMES[name]
            if not URI.match(value):
                bad.append(f"line {number}: {label} {value!r} is not a URI (an address needs `mailto:`)")
            elif re.match(r"^http:", value, re.I):
                bad.append(f"line {number}: {label} {value!r} is a web URI that does not begin with https://")

    langs = by_name.get("preferred-languages", [])
    if len(langs) > 1:
        bad.append(f"Preferred-Languages appears {len(langs)} times; RFC 9116 section 2.5.8 allows one")
    for number, value in langs:
        tags = [t.strip(" \t") for t in value.split(",")]
        if not all(tags) or not all(LANG_TAG.match(t) for t in tags):
            bad.append(f"line {number}: Preferred-Languages {value!r} is not a comma-separated list of language tags")

    expires = by_name.get("expires", [])
    if not expires:
        bad.append("no Expires field (RFC 9116 section 2.5.5 requires one)")
    elif len(expires) > 1:
        bad.append(f"Expires appears {len(expires)} times; RFC 9116 section 2.5.5 allows one")
    else:
        number, value = expires[0]
        when = parse_date_time(value)
        if when is None:
            bad.append(f"line {number}: Expires {value!r} is not an RFC 3339 date-time with a time zone")
        else:
            left = when - now
            if left <= dt.timedelta(0):
                bad.append(f"Expires {value} has passed: the file expired")
            elif left > dt.timedelta(days=MAX_DAYS):
                bad.append(f"Expires {value} is more than {MAX_DAYS} days away; RFC 9116 recommends less than a year")
            elif left <= dt.timedelta(days=WARN_DAYS):
                bad.append(
                    f"Expires {value} is {left.days} days away, within {WARN_DAYS}: renew the file "
                    f"(set Expires at most {MAX_DAYS} days out)"
                )
    return bad


def project_problems(data, security_md, base_url, repo):
    """How the file disagrees with SECURITY.md and the site's configuration."""
    found, _ = parse(data)
    values = {}
    for _, name, value in found:
        values.setdefault(name, []).append(value)
    bad = []
    report = f"{repo}/security/advisories/new"
    if REPORT_ROUTE not in security_md:
        bad.append(f"SECURITY.md no longer sends a reporter to {REPORT_ROUTE}; the Contact {report} is that form")
    contacts = values.get("contact", [])
    if not contacts or contacts[0] != report:
        bad.append(f"the first Contact must be {report}, the private report form SECURITY.md names; found {contacts}")
    canonical = base_url.rstrip("/") + PATH
    if canonical not in values.get("canonical", []):
        bad.append(f"no Canonical {canonical}, the site's URL of the file")
    policy = f"{repo}/blob/main/SECURITY.md"
    if policy not in values.get("policy", []):
        bad.append(f"no Policy {policy}")
    if not values.get("preferred-languages"):
        bad.append("no Preferred-Languages field")
    return bad


def hidden_paths(root):
    """Paths under `root` that start with a dot, other than `.well-known/`,
    each named once, relative to `root`; nothing below one is listed."""
    root = pathlib.Path(root)
    out = []

    def walk(directory):
        for entry in sorted(directory.iterdir()):
            rel = entry.relative_to(root).as_posix()
            if entry.name.startswith("."):
                if rel == WELL_KNOWN and entry.is_dir():
                    walk(entry)
                else:
                    out.append(rel)
            elif entry.is_dir() and not entry.is_symlink():
                walk(entry)

    walk(root)
    return out


def site_config(root):
    """(base_url, repo) from website/config.toml under `root`."""
    config = tomllib.loads((root / "website/config.toml").read_text(encoding="utf-8"))
    return config["base_url"], config["extra"]["repo"]


def judge(source, data, root, now):
    """Reports on one file's bytes; True when it passes."""
    base_url, repo = site_config(root)
    security_md = (root / "SECURITY.md").read_text(encoding="utf-8")
    bad = problems(data, now) + project_problems(data, security_md, base_url, repo)
    for p in bad:
        print(f"{source}: {p}", file=sys.stderr)
    if not bad:
        print(f"check_security_txt: {source} ok")
    return not bad


def main(argv=None, root=REPO, now=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--file", type=pathlib.Path, help="a security.txt file")
    mode.add_argument("--site", type=pathlib.Path, help="a built site tree")
    args = ap.parse_args(argv)
    now = now or dt.datetime.now(dt.timezone.utc)

    ok = True
    if args.site:
        path = args.site / WELL_KNOWN / "security.txt"
        for rel in hidden_paths(args.site):
            print(f"{args.site}: hidden path {rel} would be published; only {WELL_KNOWN}/ may start with a dot", file=sys.stderr)
            ok = False
    else:
        path = args.file
    try:
        data = path.read_bytes()
    except OSError as e:
        print(f"{path}: cannot read: {e.strerror}", file=sys.stderr)
        return 1
    ok = judge(str(path), data, root, now) and ok
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
