# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Runs the live PostgreSQL suites before a push that needs them, and holds
pre-push to their result.

    heavy-run -- python3 -I scripts/live_pg.py push <sha> --since origin/main
    python3 -I scripts/live_pg.py check [--remote origin]   (refs on stdin)
    python3 -I scripts/live_pg.py needed <base> <sha>

WHY. The run of `nextest -p vcon-server --features postgres` (CI's
"fmt, clippy, tests" job; the commit hook ran it until 2026-12-02) skips
every live PostgreSQL test: they need the servers
scripts/pg-test-server.sh starts and an S3 store. Only CI's "catalog
backends (PostgreSQL N)" jobs ran them, so a change to the PostgreSQL
backend passed every local gate and failed there (2026-11-24, twice; on
2026-11-26 the PG 18 failures showed only in a separate run, and a schema
renumber was never followed by a live run). Backlog
LOCAL-HOOK-MISSES-LIVE-PG-TESTS.

THE RULE (`needed`, the one place). A push needs the live suites when its
commits change:
- the PostgreSQL backend: crates/vcon-server/src/backend/postgres.rs and
  everything under src/backend/postgres/ (its migrations, schema*.sql and
  schema.rs, and its tests);
- the code it implements and is tested by: the files that define the
  traits it implements (TRAIT_FILES, held to the source by a test) and the
  conformance suites (src/backend/*conformance*.rs);
- the live helpers and fixtures: tests/pg/mod.rs,
  tests/support/live_deadline.rs, tests/data/formats-postgres/,
  scripts/pg-test-server.sh and this script;
- CI's backends-postgres job in .github/workflows/ci.yml (the job, not the
  rest of the file);
- in Cargo.lock, an entry of a crate only the PostgreSQL backend links: the
  crates of `cargo tree -p vcon-server --features postgres -e normal` that
  the build without the feature does not have (tokio-postgres and what it
  alone brings in). Asked of cargo only when Cargo.lock changed.

`push` is a whole suite: run it in a MAIN-slot job (`heavy-run -- ...`,
never --quick, which it refuses). For each PostgreSQL version of the CI
job's matrix it starts the servers (pg-test-server.sh start, with the job's
pinned image) and a RustFS container of the job's pinned image on a free
loopback port, each image pulled by scripts/pull-image.sh, runs the job's
"Catalog backend tests" commands at 4 test threads, checks that no test left
a database, and removes all of it, the removal also after a failure. When
every version passes it writes <git dir>/live-pg-<sha>.pass, one line per
version.

`check` (.githooks/pre-push) holds only the push to main, the landing
(docs_test.landing): a push to any other ref names why the suites are
needed and the CI jobs that run them on its tip, and passes; CI success,
which the landing waits for, needs those jobs. It accepts the push to main
when it needs the suites and one of these holds for its tip: a stamp of the
tip; a stamp of
another commit (of the range, or any in the git dir) whose difference to
the tip needs no live run by the rule above, so a rebase onto unrelated
changes needs no new run; or CI's "catalog backends (PostgreSQL N)" job
green on the tip itself for every version (a pull_request run counts only
for a fast-forward push to main, as for the how-to scenarios). It runs no
test itself.

Tests: scripts/test_live_pg.py.
"""

from __future__ import annotations

import argparse
import importlib.util
import os
import re
import shlex
import subprocess
import sys
import time
import tomllib

sys.dont_write_bytecode = True

import yaml  # noqa: E402  (PyYAML, as scripts/check_test_runner.py)

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
_spec = importlib.util.spec_from_file_location("docs_test", os.path.join(HERE, "docs_test.py"))
docs_test = importlib.util.module_from_spec(_spec)
# Its dataclasses look their module up by name while they are made.
sys.modules.setdefault("docs_test", docs_test)
_spec.loader.exec_module(docs_test)

Ref = docs_test.Ref
ZERO_SHA = docs_test.ZERO_SHA
# Which push needs the suites passed before it: the one rule of docs_test.
landing = docs_test.landing

CRATE = "crates/vcon-server/"
CI_FILE = ".github/workflows/ci.yml"
JOB = "backends-postgres"
STEP = "Catalog backend tests"
THREADS = "4"

# The files that define the traits the PostgreSQL backend implements
# (`trait_files_in` finds them from the source; a test holds the two equal).
TRAIT_FILES = (
    CRATE + "src/audit/tree.rs",
    CRATE + "src/backend.rs",
    CRATE + "src/backend/s3/claim.rs",
)
LIVE_FILES = frozenset(
    {
        CRATE + "src/backend/postgres.rs",
        CRATE + "tests/pg/mod.rs",
        CRATE + "tests/support/live_deadline.rs",
        "scripts/pg-test-server.sh",
        "scripts/live_pg.py",
        *TRAIT_FILES,
    }
)
LIVE_DIRS = (CRATE + "src/backend/postgres/", CRATE + "tests/data/formats-postgres/")
CONFORMANCE = re.compile(r"^crates/vcon-server/src/backend/[^/]*conformance[^/]*\.rs$")

STAMP_FILE = re.compile(r"^live-pg-([0-9a-f]{40}|[0-9a-f]{64})\.pass$")
STAMP_LINE = re.compile(r"^postgres ([0-9]+)$")


class LiveError(Exception):
    """Why the live suites cannot be judged or run."""


# ---- the rule ---------------------------------------------------------------


def lock_entries(text: str) -> dict:
    """Cargo.lock's packages as {name: {(version, source, checksum), ...}}."""
    try:
        lock = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise LiveError(f"Cargo.lock is not TOML: {e}") from None
    found: dict = {}
    for p in lock.get("package", []):
        found.setdefault(p.get("name"), set()).add((p.get("version"), p.get("source"), p.get("checksum")))
    return found


def lock_changes(old: str | None, new: str | None) -> set[str]:
    """The crates whose Cargo.lock entries differ between `old` and `new`
    (None for a lock that is not there): added, removed or changed."""
    a = lock_entries(old) if old is not None else {}
    b = lock_entries(new) if new is not None else {}
    return {n for n in set(a) | set(b) if a.get(n) != b.get(n)}


def ci_job(text: str | None) -> dict | None:
    """CI's backends-postgres job of a ci.yml text, or None."""
    if text is None:
        return None
    try:
        jobs = (yaml.safe_load(text) or {}).get("jobs") or {}
    except yaml.YAMLError:
        return None
    return jobs.get(JOB)


def needed(changed, before, after, pg_crates) -> list[str]:
    """Why a change needs the live suites, one reason a line; [] when it
    does not. `changed` is its paths, `before`/`after` give a path's text on
    each side (None when absent), and `pg_crates()` the crates only the
    PostgreSQL backend links, asked only for a Cargo.lock change."""
    reasons = []
    for path in sorted(set(changed)):
        if path in LIVE_FILES or path.startswith(LIVE_DIRS) or CONFORMANCE.match(path):
            reasons.append(f"{path} is read by the live PostgreSQL tests")
        elif path == CI_FILE:
            if ci_job(before(path)) != ci_job(after(path)):
                reasons.append(f"{CI_FILE}: the {JOB} job changed")
        elif path == "Cargo.lock":
            crates = sorted(lock_changes(before(path), after(path)) & set(pg_crates()))
            if crates:
                reasons.append(f"Cargo.lock changes {', '.join(crates)}, which only the PostgreSQL backend links")
    return reasons


def pg_only_crates(run=subprocess.run, cwd=ROOT) -> set[str]:
    """The crates `cargo tree -p vcon-server --features postgres -e normal`
    lists that the same tree without the feature does not."""

    # The package's name, from its manifest: scripts/test-hooks.sh's fixture
    # names its own.
    with open(os.path.join(cwd, CRATE, "Cargo.toml"), "rb") as f:
        package = tomllib.load(f)["package"]["name"]

    def tree(*features: str) -> set[str]:
        argv = ["cargo", "tree", "-p", package, *features, "-e", "normal", "--prefix", "none", "--locked", "-f", "{p}"]
        done = run(argv, cwd=cwd, capture_output=True, text=True, timeout=300)
        if done.returncode != 0:
            raise LiveError(f"{' '.join(argv)}: {(done.stderr or '').strip()}")
        return {line.split()[0] for line in done.stdout.splitlines() if line.strip()}

    return tree("--features", "postgres") - tree()


def trait_files_in(root) -> list[str]:
    """The files of the crate that define the traits the PostgreSQL backend
    implements (`impl <Trait> for`), found from the source."""
    src = os.path.join(str(root), CRATE, "src")
    root_file = os.path.join(src, "backend", "postgres.rs")
    # Only another package (scripts/test-hooks.sh's fixture crate) may lack
    # the backend: vcon-server without it is a moved or renamed file, which
    # must not let the rule find no trait files and stamp anyway.
    with open(os.path.join(str(root), CRATE, "Cargo.toml"), "rb") as f:
        package = tomllib.load(f)["package"]["name"]
    if not os.path.exists(root_file):
        if package == "vcon-server":
            raise LiveError(f"{CRATE}src/backend/postgres.rs is not there: the rule's paths need updating")
        return []
    backend = [root_file]
    for d, _, names in os.walk(os.path.join(src, "backend", "postgres")):
        backend += [os.path.join(d, n) for n in names if n.endswith(".rs")]
    traits = set()
    for path in backend:
        with open(path, encoding="utf-8") as f:
            for m in re.finditer(r"^impl(?:<[^>]*>)? (?:[\w:]+::)?(\w+)(?:<[^>]*>)? for ", f.read(), re.M):
                traits.add(m.group(1))
    defined = set()
    for d, _, names in os.walk(src):
        for n in names:
            if not n.endswith(".rs"):
                continue
            path = os.path.join(d, n)
            with open(path, encoding="utf-8") as f:
                text = f.read()
            for t in traits:
                if re.search(rf"^\s*pub(?:\([\w:]+\))? trait {t}\b", text, re.M):
                    defined.add(CRATE + os.path.relpath(path, os.path.join(str(root), CRATE)).replace(os.sep, "/"))
    return sorted(defined)


def plan(ci_text: str) -> dict:
    """What CI's backends-postgres job runs: its versions (major, image),
    the RustFS image, the job's environment, and the commands of its
    "Catalog backend tests" step."""
    job = ci_job(ci_text)
    if not job:
        raise LiveError(f"{CI_FILE} has no {JOB} job")
    try:
        versions = [(str(v["major"]), str(v["image"])) for v in job["strategy"]["matrix"]["postgres"]]
        env = {k: str(v) for k, v in job["env"].items()}
        rustfs = env["RUSTFS_IMAGE"]
        rustfs_env = {
            "RUSTFS_ACCESS_KEY": env["VCON_TEST_S3_ACCESS_KEY"],
            "RUSTFS_SECRET_KEY": env["VCON_TEST_S3_SECRET_KEY"],
        }
    except (KeyError, TypeError) as e:
        raise LiveError(f"{CI_FILE}: the {JOB} job has no {e} in its matrix or env") from None
    steps = [s for s in job.get("steps") or [] if s.get("name") == STEP]
    if len(steps) != 1:
        raise LiveError(f"{CI_FILE}: the {JOB} job has {len(steps)} steps named {STEP!r}, not one")
    lines = [l.strip() for l in (steps[0].get("run") or "").splitlines()]
    commands = [shlex.split(l) for l in lines if l.startswith("scripts/nextest.sh run")]
    if not commands or not versions:
        raise LiveError(f"{CI_FILE}: the {JOB} job's {STEP!r} step runs no nextest command, or no version")
    return {
        "versions": versions,
        "rustfs": rustfs,
        "rustfs_env": rustfs_env,
        "env": env,
        "commands": commands,
        "memlock": any("prlimit" in l for l in lines),
    }


# ---- stamps -----------------------------------------------------------------


def _stamp_path(sha: str, git_dir: str) -> str:
    return os.path.join(git_dir, f"live-pg-{sha}.pass")


def parse_stamp(data: bytes, where: str) -> list[str]:
    """The versions of a stamp's bytes; a LiveError for bytes write_stamp
    never writes (not UTF-8, cut short, empty, or a line that is not
    `postgres <major>`)."""
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        raise LiveError(f"{where} is not UTF-8 text") from None
    if not text.endswith("\n"):
        raise LiveError(f"{where} is empty or ends without a newline, so its writing was cut short")
    majors = []
    for number, line in enumerate(text.splitlines(), 1):
        m = STAMP_LINE.match(line)
        if not m:
            raise LiveError(f"{where}: line {number} is not `postgres <major>`: {line!r}")
        majors.append(m.group(1))
    if not majors:
        raise LiveError(f"{where} names no version")
    return majors


def write_stamp(sha: str, majors, git_dir: str) -> None:
    """Records that the live suites passed on `sha` for each of `majors`,
    written beside its place and renamed in."""
    path = _stamp_path(sha, git_dir)
    with open(f"{path}.tmp", "w", encoding="utf-8") as f:
        f.write("".join(f"postgres {m}\n" for m in majors))
    os.replace(f"{path}.tmp", path)


def read_stamp(sha: str, git_dir: str) -> list[str] | None:
    """The versions that passed on `sha`, or None for no stamp."""
    path = _stamp_path(sha, git_dir)
    try:
        with open(path, "rb") as f:
            data = f.read()
    except FileNotFoundError:
        return None
    except OSError as e:
        raise LiveError(f"{path} cannot be read: {e.strerror or e}") from None
    return parse_stamp(data, path)


def stamp_shas(git_dir: str) -> list[str]:
    """The commits with a stamp in `git_dir`, the newest stamp first."""
    try:
        names = os.listdir(git_dir)
    except OSError:
        return []
    found = []
    for name in names:
        m = STAMP_FILE.match(name)
        if m:
            try:
                found.append((-os.path.getmtime(os.path.join(git_dir, name)), m.group(1)))
            except OSError:
                continue
    return [sha for _, sha in sorted(found)]


# ---- check ------------------------------------------------------------------


def ci_job_name(major: str) -> str:
    return f"catalog backends (PostgreSQL {major})"


def ci_results(tip: str, majors, *, pull_requests_ok: bool, api=None) -> tuple[dict, dict]:
    """Which versions' CI jobs passed on `tip` itself, by the rule of
    docs_test.ci_results: runs of ci.yml (or ci-full.yml's call of it) on
    `tip`, the newest run with the
    job decides, a pull_request run only when `pull_requests_ok`."""
    api = api or docs_test.gh_api
    passed, problems, left = {}, {}, list(majors)
    try:
        pages = api(f"repos/{docs_test.REPO}/actions/runs?head_sha={tip}&per_page=100")
        runs = [
            r
            for p in pages
            for r in p.get("workflow_runs", [])
            if r.get("path") in docs_test.CI_WORKFLOWS
            and r.get("head_sha") == tip
            and (r.get("event") in docs_test.EXACT_EVENTS or (r.get("event") == "pull_request" and pull_requests_ok))
        ]
        runs.sort(key=lambda r: (r.get("created_at") or "", r.get("id") or 0), reverse=True)
        for r in runs:
            if not left:
                break
            # ci-full.yml's call of ci.yml names its jobs "ci / <job>".
            jobs = docs_test.ci_jobs_by_name(api(f"repos/{docs_test.REPO}/actions/runs/{r['id']}/jobs?per_page=100"))
            for m in list(left):
                j = jobs.get(ci_job_name(m))
                if j is None:
                    continue
                left.remove(m)
                if j.get("head_sha") == tip and j.get("status") == "completed" and j.get("conclusion") == "success":
                    passed[m] = f'CI\'s job "{ci_job_name(m)}" passed on {tip} (run {r["id"]})'
                else:
                    problems[m] = f"CI's newest job for PostgreSQL {m} on {tip} (run {r['id']}) is {j.get('conclusion') or j.get('status')}"
    except (docs_test.PageError, KeyError, TypeError, AttributeError) as e:
        return {}, {m: f"CI's results for {tip} cannot be read: {e}" for m in majors}
    for m in left:
        problems[m] = f"CI has run no {ci_job_name(m)!r} job on {tip}"
    return passed, problems


def check(refs, *, git, read, stamped, ci, out, pg_crates, remote: str = "origin") -> int:
    """What .githooks/pre-push asks of each pushed ref: 0 when the ref needs
    no live run, or one holds for its tip (module docstring); 1 otherwise,
    naming why and the command that runs the suites."""

    def say(line: str) -> None:
        print(line, file=out, flush=True)

    refused = False
    listed = None
    for r in refs:
        tip = r.local_sha
        try:
            commits = git.commits(r, remote)
            if not commits:
                continue
            base = r.remote_sha if r.remote_sha != ZERO_SHA else f"{commits[-1]}^"
            reasons = needed(git.changed(r, remote), lambda p: git.show(base, p), lambda p: git.show(tip, p), pg_crates)
        except (docs_test.PageError, LiveError) as e:
            say(f"live PostgreSQL suites: refused: cannot judge the commits pushed to {r.remote_ref}: {e}")
            refused = True
            continue
        if not reasons:
            say(f"live PostgreSQL suites: not needed for {r.remote_ref}: the push changes nothing they read")
            continue
        for why in reasons:
            say(f"live PostgreSQL suites: needed: {why}")
        try:
            majors = [m for m, _ in plan(git.show(tip, CI_FILE))["versions"]]
        except LiveError as e:
            say(f"live PostgreSQL suites: refused: {e}")
            refused = True
            continue
        if not landing(r):
            jobs = ", ".join(ci_job_name(m) for m in majors)
            say(
                f"live PostgreSQL suites: not required before a push to {r.remote_ref}; CI runs them on {tip} "
                f"({jobs}), and the push to {docs_test.LANDING_REF} needs them passed on its tip"
            )
            continue
        if listed is None:
            listed = list(stamped())
        held, notes = None, []
        for sha in dict.fromkeys([tip, *commits, *listed]):
            try:
                versions = read(sha)
            except LiveError as e:
                notes.append(f"the stamp of {sha} cannot be read: {e}")
                continue
            if versions is None:
                continue
            missing = [m for m in majors if m not in versions]
            if missing:
                notes.append(f"the stamp of {sha} lacks PostgreSQL {', '.join(missing)}")
                continue
            if sha != tip:
                try:
                    differs = needed(git.diff(sha, tip), lambda p: git.show(sha, p), lambda p: git.show(tip, p), pg_crates)
                except (docs_test.PageError, LiveError) as e:
                    notes.append(f"the stamp of {sha} cannot be compared with {tip}: {e}")
                    continue
                if differs:
                    notes.append(f"the stamp of {sha} does not hold for {tip}: {'; '.join(differs)}")
                    continue
            held = sha
            break
        if held:
            where = f"passed on {tip} before this push" if held == tip else f"passed on {held}, whose difference to {tip} they do not read"
            say(f"live PostgreSQL suites: {where} (PostgreSQL {', '.join(majors)})")
            continue
        for n in notes:
            say(f"live PostgreSQL suites: {n}")
        try:
            fast_forward = landing(r) and r.remote_sha != ZERO_SHA and git.is_ancestor(r.remote_sha, tip)
        except docs_test.PageError:
            fast_forward = False
        passed, problems = ci(tip, majors, pull_requests_ok=fast_forward)
        for m in majors:
            say(f"live PostgreSQL suites: PostgreSQL {m}: {passed.get(m) or problems.get(m, 'not passed')}")
        if all(m in passed for m in majors):
            continue
        refused = True
        say(
            f"live PostgreSQL suites: not passed on {tip}; run them first, from a checkout of that commit, in the main "
            f"slot: heavy-run -- python3 -I scripts/live_pg.py push {tip} --since origin/main"
        )
    return 1 if refused else 0


# ---- push -------------------------------------------------------------------


def quick_slot(env) -> str | None:
    """Why the environment is heavy-run's quick slot (it sets the test
    thread variables there), or None."""
    for name in ("NEXTEST_TEST_THREADS", "RUST_TEST_THREADS"):
        if env.get(name):
            return f"{name} is set, as heavy-run's quick slot sets it"
    return None


def pg_env_of(pgdir: str) -> dict:
    """The VCON_TEST_PG_* lines pg-test-server.sh wrote to <pgdir>/env."""
    found = {}
    with open(os.path.join(pgdir, "env"), encoding="utf-8") as f:
        for line in f:
            key, _, value = line.strip().partition("=")
            if key:
                found[key] = value
    return found


def push(sha, since, *, run, env, out, ci_text, changed, before, after, pg_crates, git_dir, pg_env, clean, head, clock=time.monotonic) -> int:
    """Runs the live suites for `sha` (module docstring); 0 and a stamp when
    every version passed or none is needed, 1 when one failed, 2 when the
    run is refused before it starts."""

    def say(line: str) -> None:
        print(line, file=out, flush=True)

    why = quick_slot(env)
    if why:
        say(f"live_pg: refused: {why}; these suites run in the main slot: heavy-run -- python3 -I scripts/live_pg.py push ...")
        return 2
    checked_out = head()
    if checked_out != sha:
        say(f"live_pg: refused: {checked_out} is checked out, not {sha}")
        return 2
    if not clean():
        say("live_pg: refused: the checkout has changes git does not hold for that commit")
        return 2
    reasons = needed(changed(), before, after, pg_crates)
    if not reasons:
        say(f"live_pg: not needed: the change since {since} touches nothing the live PostgreSQL tests read")
        return 0
    for r in reasons:
        say(f"live_pg: needed: {r}")
    p = plan(ci_text)
    if p["memlock"]:
        run(["sudo", "prlimit", "--pid", str(os.getpid()), "--memlock=unlimited:unlimited"], cwd=ROOT)
    passed = []
    for major, image in p["versions"]:
        started = clock()
        pgdir = os.path.join(git_dir, f"live-pg-servers-{major}-{os.getpid()}")
        name = f"vcon-live-pg-{major}-{os.getpid()}"
        ok = False
        try:
            pulls = [run(["scripts/pull-image.sh", i], cwd=ROOT, stdout=subprocess.PIPE, text=True) for i in (image, p["rustfs"])]
            if any(pull.returncode != 0 for pull in pulls):
                say(f"live_pg: PostgreSQL {major}: an image could not be pulled")
                continue
            pg_image, rustfs_image = (pull.stdout.strip() for pull in pulls)
            if run(["scripts/pg-test-server.sh", "start", pg_image, pgdir], cwd=ROOT).returncode != 0:
                say(f"live_pg: PostgreSQL {major}: the servers did not start")
                continue
            # Host port 0: any free one on the loopback address, written as
            # pg-test-server.sh writes it.
            rustfs = ["docker", "run", "-d", "--name", name, "-p", "127.0.0.1:0:9000"]
            for k, v in p["rustfs_env"].items():
                rustfs += ["-e", f"{k}={v}"]
            if run([*rustfs, rustfs_image], cwd=ROOT, capture_output=True, text=True).returncode != 0:
                say(f"live_pg: PostgreSQL {major}: the RustFS container did not start")
                continue
            port = run(["docker", "port", name, "9000"], cwd=ROOT, capture_output=True, text=True).stdout.split(":")[-1].strip()
            test_env = {**env, **p["env"], **pg_env(pgdir), "VCON_TEST_S3_ENDPOINT": f"http://127.0.0.1:{port}"}
            if run(["scripts/wait-for-s3.sh", "RustFS"], cwd=ROOT, env=test_env).returncode != 0:
                say(f"live_pg: PostgreSQL {major}: RustFS did not answer")
                continue
            failed = [c for c in p["commands"] if run([*c, "--test-threads", THREADS], cwd=ROOT, env=test_env).returncode != 0]
            if failed:
                say(f"live_pg: PostgreSQL {major}: failed: {' '.join(shlex.quote(w) for w in failed[0])}")
                continue
            if run(["scripts/pg-test-server.sh", "leftovers", pgdir], cwd=ROOT).returncode != 0:
                say(f"live_pg: PostgreSQL {major}: a test left a database on the server")
                continue
            ok = True
        finally:
            run(["scripts/pg-test-server.sh", "stop", pgdir], cwd=ROOT)
            run(["docker", "rm", "-f", name], cwd=ROOT, capture_output=True, text=True)
            took = clock() - started
            say(f"live_pg: PostgreSQL {major}: {'passed' if ok else 'FAILED'} in {took:.0f} s")
        passed.append(major)
    if len(passed) != len(p["versions"]):
        say(f"live_pg: no stamp: not every version passed on {sha}")
        return 1
    write_stamp(sha, passed, git_dir)
    say(f"live_pg: stamped {sha}: PostgreSQL {', '.join(passed)}")
    return 0


# ---- the command line ---------------------------------------------------------


def _git(repo: str, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run(["git", *args], cwd=repo, capture_output=True, text=True)


def resolve(repo: str, sha: str) -> str | None:
    """The full sha of the commit `sha` names (a short sha too), or None."""
    done = _git(repo, "rev-parse", "--verify", "--quiet", f"{sha}^{{commit}}")
    return done.stdout.strip() if done.returncode == 0 else None


def _show(repo: str, sha: str, path: str) -> str | None:
    done = _git(repo, "show", f"{sha}:{path}")
    return done.stdout if done.returncode == 0 else None


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("check")
    c.add_argument("--remote", default="origin")
    c.add_argument("--repo", default=ROOT)
    c.add_argument("--offline", action="store_true", help="do not ask GitHub for CI's results")
    p = sub.add_parser("push")
    p.add_argument("sha")
    p.add_argument("--since", required=True)
    n = sub.add_parser("needed")
    n.add_argument("base")
    n.add_argument("sha")
    args = parser.parse_args(argv)
    repo = getattr(args, "repo", ROOT)
    git_dir = _git(repo, "rev-parse", "--absolute-git-dir").stdout.strip()
    crates: list = []

    def pg_crates() -> set[str]:
        if not crates:
            crates.append(pg_only_crates(cwd=repo))
        return crates[0]

    try:
        if args.cmd == "check":
            # As bytes, as docs_test reads them: text mode would take the
            # locale's encoding (scripts/test_scan_forbidden.py's rule).
            refs = docs_test.parse_refs(sys.stdin.buffer.read().decode("utf-8", errors="surrogateescape").splitlines())
            offline = lambda tip, majors, pull_requests_ok: ({}, {m: "not asked (--offline)" for m in majors})
            return check(
                refs, git=docs_test.Git(cwd=repo), read=lambda sha: read_stamp(sha, git_dir),
                stamped=lambda: stamp_shas(git_dir), ci=offline if args.offline else ci_results,
                out=sys.stdout, pg_crates=pg_crates, remote=args.remote,
            )
        full = resolve(repo, args.sha)
        if full is None:
            print(f"live_pg: {args.sha} names no commit", file=sys.stderr)
            return 2
        args.sha = full
        base = _git(repo, "merge-base", args.since if args.cmd == "push" else args.base, args.sha).stdout.strip()
        changed = lambda: _git(repo, "diff", "--name-only", base, args.sha).stdout.splitlines()
        before = lambda path: _show(repo, base, path)
        after = lambda path: _show(repo, args.sha, path)
        if args.cmd == "needed":
            reasons = needed(changed(), before, after, pg_crates)
            print("\n".join(reasons) if reasons else "not needed")
            return 0
        with open(os.path.join(repo, CI_FILE), encoding="utf-8") as f:
            ci_text = f.read()
        return push(
            args.sha, args.since, run=subprocess.run, env=dict(os.environ), out=sys.stdout, ci_text=ci_text,
            changed=changed, before=before, after=after, pg_crates=pg_crates, git_dir=git_dir, pg_env=pg_env_of,
            clean=lambda: _git(repo, "status", "--porcelain", "--untracked-files=no").stdout == "",
            head=lambda: _git(repo, "rev-parse", "HEAD").stdout.strip(),
        )
    except LiveError as e:
        print(f"live_pg: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
