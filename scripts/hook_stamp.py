# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Pass stamps for the commit hook: a staged tree the hook has passed is not
checked again.

    python3 -I scripts/hook_stamp.py key <tree> <hook file>      print the key
    python3 -I scripts/hook_stamp.py hit <git common dir> <key>  0 on a stamp, 1 without
    python3 -I scripts/hook_stamp.py pass <git common dir> <key> <tree>

WHY. The gate audit of 2026-12-02 measured the hook at 530 to 811 s a
commit, and the same tree was often checked twice: a hand run of
`bash .githooks/pre-commit` (the gates first), then `git commit` of the same
index. Each run checks a new temporary copy of the index, so cargo rebuilt
the workspace's crates every time. (sipnab's scripts/gate-cache.py does the
same for its hook; this is the same idea for a hook that checks only the
staged tree.)

THE KEY is a SHA-256 over every input the copied steps read:
- the staged tree (`git write-tree`): the hook checks a copy of exactly the
  index, so the tree covers every file those steps read, the scripts they
  run included;
- the running hook file (.githooks/pre-commit in the working tree, which
  may differ from the staged one) and this script;
- the tools: `rustc -Vv` and `cargo -V` (from the root, so the pinned
  toolchain of rust-toolchain.toml), the Python version, the PyYAML version
  and the machine;
- the environment variables that can change a verdict (`cache_env`): RUST*,
  CARGO_*, VCON_* and NEXTEST_*, but not those that change only where or
  how fast it builds (ENV_IGNORED).

The steps before the copy (the scan of the staged lines, the export
guards and the released part of CHANGELOG.md, which reads git's commits)
run on every commit; they take seconds.

A STAMP is <git common dir>/vcon-hook-pass/<key>.json, written by `pass`
after the last step passed, through a temporary file renamed into place;
the common git dir is shared by every worktree of the clone, which is safe
because the key covers the tree. A stamp that does not parse, names another
key or schema, is older than MAX_AGE or dated more than FUTURE_SLACK ahead
of the clock is no stamp. Every write prunes the directory: stamps older
than MAX_AGE, all but the newest MAX_COUNT, temporary files older than
TMP_MAX_AGE.

VCON_HOOK_NO_CACHE=1 makes every lookup a miss, so every step runs; a run
that passes still writes its stamp.

What the key cannot see: a check that reads the clock or state outside the
tree (a date-dependent rule) can change its verdict with the same key;
MAX_AGE bounds how long a stamp stands for it, and CI's full run on the
exact tree stays the authority before landing.

Tests: scripts/test_hook_stamp.py, and the cases in scripts/test-hooks.sh.
"""

from __future__ import annotations

import hashlib
import json
import os
import pathlib
import platform
import re
import subprocess
import sys
import time

sys.dont_write_bytecode = True

SCHEMA = 1
STAMP_DIR = "vcon-hook-pass"
MAX_AGE = 7 * 24 * 3600
MAX_COUNT = 64
TMP_MAX_AGE = 3600
FUTURE_SLACK = 60
NO_CACHE = "VCON_HOOK_NO_CACHE"
ENV_PREFIXES = ("RUST", "CARGO_", "VCON_", "NEXTEST_")
# Where and how fast it builds, not what it finds: heavy-run sets the build
# jobs and test threads per slot, and git commit sets GIT_* (no prefix here).
ENV_IGNORED = frozenset(
    {
        "CARGO_TARGET_DIR",
        "CARGO_BUILD_JOBS",
        "CARGO_HOME",
        "CARGO_TERM_COLOR",
        "CARGO_TERM_PROGRESS_WHEN",
        "CARGO_TERM_QUIET",
        "RUST_TEST_THREADS",
        "NEXTEST_TEST_THREADS",
        NO_CACHE,
    }
)
OBJECT_ID = re.compile(r"^(?:[0-9a-f]{40}|[0-9a-f]{64})$")
KEY = re.compile(r"^[0-9a-f]{64}$")
USAGE = "usage: hook_stamp.py key <tree> <hook file> | hit <git common dir> <key> | pass <git common dir> <key> <tree>"


class StampError(Exception):
    """An input of the key cannot be read."""


def cache_env(environ) -> dict:
    """The variables of `environ` that enter the key, sorted by name."""
    return {k: environ[k] for k in sorted(environ) if k.startswith(ENV_PREFIXES) and k not in ENV_IGNORED}


def tools(run=subprocess.run, cwd=None) -> dict:
    """The versions of the tools the copied steps run. Raises StampError
    when rustc or cargo cannot say."""
    found = {}
    for name, argv in (("rustc", ["rustc", "-Vv"]), ("cargo", ["cargo", "-V"])):
        try:
            done = run(argv, cwd=cwd, capture_output=True, text=True, timeout=60)
        except (OSError, subprocess.SubprocessError) as e:
            raise StampError(f"{' '.join(argv)}: {e}") from None
        if done.returncode != 0:
            raise StampError(f"{' '.join(argv)} exited {done.returncode}: {done.stderr.strip()}")
        found[name] = done.stdout
    try:
        import yaml

        found["yaml"] = str(getattr(yaml, "__version__", ""))
    except ImportError:
        found["yaml"] = ""
    found["python"] = sys.version
    found["machine"] = platform.machine()
    return found


def compute_key(tree: str, hook: bytes, script: bytes, tool_versions: dict, env: dict) -> str:
    """The SHA-256 of every input, in hex. Raises StampError when `tree`
    is no object id."""
    if not OBJECT_ID.match(tree or ""):
        raise StampError(f"not a tree id: {tree!r}")
    body = {
        "schema": SCHEMA,
        "tree": tree,
        "hook": hashlib.sha256(hook).hexdigest(),
        "script": hashlib.sha256(script).hexdigest(),
        "tools": dict(sorted(tool_versions.items())),
        "env": dict(sorted(env.items())),
    }
    return hashlib.sha256(json.dumps(body, sort_keys=True).encode()).hexdigest()


def _dir(common) -> pathlib.Path:
    return pathlib.Path(common) / STAMP_DIR


def _age(seconds: float) -> str:
    return f"{int(seconds // 60)} min ago" if seconds >= 60 else f"{int(seconds)} s ago"


def hit(common, key: str, now: float, environ) -> tuple[bool, str]:
    """(True, what passed) when a good stamp holds `key`; (False, why not)."""
    if environ.get(NO_CACHE, "") not in ("", "0"):
        return False, f"{NO_CACHE} is set"
    path = _dir(common) / f"{key}.json"
    if not path.is_file():
        return False, "no stamp for this tree and these tools"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
        schema, written, stamped, tree = data["schema"], float(data["written"]), data["key"], data["tree"]
    except (OSError, ValueError, KeyError, TypeError) as e:
        return False, f"the stamp {path.name} cannot be read: {e}"
    if schema != SCHEMA:
        return False, f"the stamp {path.name} is of schema {schema}, not {SCHEMA}"
    if stamped != key:
        return False, f"the stamp {path.name} holds another key"
    if written > now + FUTURE_SLACK:
        return False, f"the stamp {path.name} is dated in the future"
    if now - written > MAX_AGE:
        return False, f"the stamp {path.name} is older than {MAX_AGE // 86400} days"
    return True, f"tree {tree} passed every check {_age(max(0.0, now - written))} (stamp {path})"


def prune(common, now: float) -> None:
    """Drops stamps older than MAX_AGE, all but the newest MAX_COUNT, and
    temporary files older than TMP_MAX_AGE; leaves any other file."""
    d = _dir(common)
    if not d.is_dir():
        return
    stamps = []
    for p in d.iterdir():
        try:
            mtime = p.stat().st_mtime
        except OSError:
            continue
        if p.name.endswith(".tmp"):
            if now - mtime > TMP_MAX_AGE:
                p.unlink(missing_ok=True)
        elif KEY.match(p.name.removesuffix(".json")) and p.name.endswith(".json"):
            if now - mtime > MAX_AGE:
                p.unlink(missing_ok=True)
            else:
                stamps.append((mtime, p.name, p))
    stamps.sort(reverse=True)
    for _, _, p in stamps[MAX_COUNT:]:
        p.unlink(missing_ok=True)


def write(common, key: str, tree: str, now: float) -> pathlib.Path:
    """Writes the stamp of `key`, then prunes."""
    d = _dir(common)
    d.mkdir(parents=True, exist_ok=True)
    path = d / f"{key}.json"
    tmp = d / f"{key}.json.{os.getpid()}.tmp"
    tmp.write_text(json.dumps({"schema": SCHEMA, "key": key, "tree": tree, "written": now}), encoding="utf-8")
    os.utime(tmp, (now, now))
    os.replace(tmp, path)
    prune(common, now)
    return path


def main(argv, environ=os.environ, now=time.time) -> int:
    if argv[:1] == ["key"] and len(argv) == 3:
        try:
            hook = pathlib.Path(argv[2]).read_bytes()
            print(compute_key(argv[1], hook, pathlib.Path(__file__).read_bytes(), tools(cwd=os.getcwd()), cache_env(environ)))
        except (OSError, StampError) as e:
            print(f"hook_stamp: cannot key the tree: {e}", file=sys.stderr)
            return 2
        return 0
    if argv[:1] in (["hit"], ["pass"]) and len(argv) == (3 if argv[0] == "hit" else 4) and KEY.match(argv[2]):
        if argv[0] == "hit":
            found, why = hit(argv[1], argv[2], now(), environ)
            print(f"pre-commit: {why}; skipped" if found else f"pre-commit: {why}; every check runs")
            return 0 if found else 1
        if not OBJECT_ID.match(argv[3]):
            print(f"hook_stamp: not a tree id: {argv[3]!r}", file=sys.stderr)
            return 2
        try:
            write(argv[1], argv[2], argv[3], now())
        except OSError as e:
            print(f"hook_stamp: the stamp was not written: {e}", file=sys.stderr)
            return 2
        return 0
    print(USAGE, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
