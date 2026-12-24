# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Refuses a page that sends its reader to a crate this project does not own.

A crate that is new in the repository is not on crates.io until its first
release, and its name is free: whoever registers it first has it. A page that
says `cargo install <crate>` before then would give its reader a stranger's
program, and the reader gives that program a key. So each crate that a page
tells its reader to install, or links on crates.io or docs.rs, and that is a
package of this workspace, must be on crates.io with OWNER as an owner.

Read: README.md, CHANGELOG.md, GOVERNANCE.md, SECURITY.md, each crate's
README.md, and every .md, .html and .txt file under website/content,
website/templates and website/static.

Run with: python3 -I scripts/check_install_commands.py
Exits 0 when every crate named is ours, 1 naming each one that is not and
where it is named, 2 when crates.io did not answer (nothing was checked).
pages.yml runs it before it builds the site.
"""

import json
import pathlib
import re
import sys
import tomllib
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
OWNER = "NormB"
AGENT = "vcon-server page check (https://github.com/NormB/vcon-server)"
PAGES = ("README.md", "CHANGELOG.md", "GOVERNANCE.md", "SECURITY.md")
TREES = ("website/content", "website/templates", "website/static")
ENDINGS = (".md", ".html", ".txt")

# The words after `cargo install` to the end of the command: options and
# crates. A command from a path or from git takes nothing from crates.io.
INSTALL = re.compile(r"cargo\s+(?:b?install)\s+((?:\\\n|[^\n`|;&<#])*)")
LINK = re.compile(r"https://(?:(?:www\.)?crates\.io/crates|docs\.rs(?:/crate)?)/([A-Za-z0-9_-]+)")
ELSEWHERE = re.compile(r"--(?:git|path)\b")


def named(text):
    """The names a page tells its reader to install or links, each once."""
    found = set(LINK.findall(text))
    for command in INSTALL.findall(text):
        if not ELSEWHERE.search(command):
            found.update(word.split("@")[0] for word in re.findall(r"[A-Za-z][A-Za-z0-9_@.-]*", command))
    return {name.replace("_", "-") for name in found}


def packages(root):
    """The names of the workspace's packages."""
    members = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["members"]
    return {
        tomllib.loads((root / member / "Cargo.toml").read_text(encoding="utf-8"))["package"]["name"]
        for member in members
    }


def pages(root):
    """The files read, in order."""
    found = [root / name for name in PAGES] + sorted(root.glob("crates/*/README.md"))
    for tree in TREES:
        found += sorted(p for p in (root / tree).rglob("*") if p.suffix in ENDINGS)
    return [p for p in found if p.is_file()]


def named_by(root):
    """Each package of the workspace that a page names, with those pages."""
    ours = packages(root)
    out = {}
    for page in pages(root):
        for name in named(page.read_text(encoding="utf-8")) & ours:
            out.setdefault(name, []).append(str(page.relative_to(root)))
    return out


def owners(crate):
    """The logins of the crate's owners on crates.io; None when it is not
    there."""
    request = urllib.request.Request(
        f"https://crates.io/api/v1/crates/{crate}/owners", headers={"User-Agent": AGENT}
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as answer:
            return [user["login"] for user in json.load(answer)["users"]]
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return None
        raise


def problems(found, ask):
    """What is wrong with the crates `found` names, by `ask`'s owners."""
    out = []
    for crate, where in sorted(found.items()):
        who = ask(crate)
        if who is None:
            out.append(f"{crate} is not on crates.io, and anyone can register it; named in {', '.join(where)}")
        elif OWNER.lower() not in (login.lower() for login in who):
            out.append(f"{crate} on crates.io is not {OWNER}'s; named in {', '.join(where)}")
    return out


def main(root=ROOT, ask=owners):
    found = named_by(root)
    try:
        wrong = problems(found, ask)
    except (OSError, ValueError, KeyError) as error:
        print(f"check_install_commands: crates.io did not answer; nothing was checked: {error}", file=sys.stderr)
        return 2
    for problem in wrong:
        print(f"check_install_commands: {problem}", file=sys.stderr)
    if not wrong:
        print(f"check_install_commands: ok ({', '.join(sorted(found)) or 'no crate'} of {OWNER})")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
