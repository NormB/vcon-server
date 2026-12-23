# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Checks that every test run of the commit hook and of the workflows has a
per-test deadline.

cargo test has none: on 2026-11-06 a deadlock in a test hung a run for nine
minutes, and in the commit hook it would have hung with no end. So the
tests run under cargo-nextest, which ends a test still running at the
deadline in .config/nextest.toml and fails it by name. The rule:

  .config/nextest.toml   [profile.default] slow-timeout is
                         { period = "60s", terminate-after = 3 }
  cargo [+tc] test       only with --doc (nextest does not run doc tests),
                         or as `cargo miri test` (Miri runs the tests in its
                         interpreter, which nextest cannot drive)
  cargo nextest          only through scripts/nextest.sh, which pins the
                         version and passes the config; a job that runs it
                         installs it first with `scripts/nextest.sh install`
                         or with the .github/actions/nextest step, which
                         runs that install after fetching the archive
                         through .github/actions/pinned-download
  cargo llvm-cov         only as `llvm-cov nextest` (or `report`), after
                         `scripts/nextest.sh check` in the same job, since
                         llvm-cov starts cargo nextest itself
  ci.yml's rust job      runs the workspace with `scripts/nextest.sh run
                         --workspace` and the doc tests with `cargo test
                         --workspace --doc`.
  ci.yml's rust-extended runs the vcon-server package's tests with each
                         cargo feature of crates/vcon-server/Cargo.toml
                         that is off by default (postgres), backend-tests
                         aside: `scripts/nextest.sh run -p vcon-server
                         --features postgres`, every target, no filter.
                         Without backend-tests none of those tests needs a
                         database. On 2026-11-16 a postgres-only test that
                         reads a how-to page failed in CI only. It is CI's
                         tier 2 (scripts/ci_success.py): the rust job ran
                         it until 2026-12-17.
  the commit hook        runs no test suite: until 2026-12-02 it ran the
                         three runs above, each a repeat of the rust job,
                         which CI success needs (gate audit: 173 s and
                         153 s a commit). scripts/check_hook_steps.py lists
                         `scripts/nextest.sh run` as CI-only, so a hook that
                         runs it again is refused.

Run with: python3 -I scripts/check_test_runner.py
(from anywhere in the repository; needs PyYAML). Exits 1 naming each place
that breaks the rule.
"""

import pathlib
import re
import shlex
import sys
import tomllib

DEADLINE = {"period": "60s", "terminate-after": 3}
# cargo, an optional +toolchain (quoted or not), then the subcommand.
CARGO = re.compile(r"""\bcargo\s+(?:["']?\+\S+?["']?\s+)?([a-z][a-z-]*)""")
SCRIPT = re.compile(r"\bscripts/nextest\.sh\s+(install|check|run|list)\b")
LLVM_COV_ALLOWED = {"nextest", "report"}
NEXTEST_ACTION = "./.github/actions/nextest"
# The install as the action runs it: the script's path may be quoted.
ACTION_INSTALL = re.compile(r"\bscripts/nextest\.sh[\"']?\s+install\b")


def nextest_action_problems(text):
    """.github/actions/nextest installs nextest with scripts/nextest.sh."""
    if ACTION_INSTALL.search("\n".join(l for l in text.splitlines() if not l.strip().startswith("#"))):
        return []
    return [".github/actions/nextest/action.yml: no step runs `scripts/nextest.sh install`"]


def commands(text):
    """Each logical line of a shell script (continuations joined), without
    comment lines."""
    out, buf = [], ""
    for line in (text or "").splitlines():
        if line.strip().startswith("#") and not buf:
            continue
        if line.rstrip().endswith("\\"):
            buf += line.rstrip()[:-1] + " "
            continue
        out.append(buf + line)
        buf = ""
    if buf:
        out.append(buf)
    return out


def command_problems(where, text):
    """(problems, uses nextest, uses llvm-cov nextest) for one script."""
    found, nextest, cov = [], False, False
    for line in commands(text):
        for m in CARGO.finditer(line):
            sub, rest = m.group(1), line[m.end():]
            if sub == "test" and not re.search(r"(^|\s)--doc(\s|$)", rest):
                found.append(f"{where}: `cargo test` has no per-test deadline; run it with scripts/nextest.sh run: {line.strip()}")
            elif sub == "nextest":
                found.append(f"{where}: cargo nextest called directly; use scripts/nextest.sh (pinned version, the repository's config): {line.strip()}")
            elif sub == "llvm-cov":
                word = rest.split()[0] if rest.split() else ""
                if word not in LLVM_COV_ALLOWED:
                    found.append(f"{where}: `cargo llvm-cov` runs cargo test; use `cargo llvm-cov nextest`: {line.strip()}")
                elif word == "nextest":
                    cov = True
        if SCRIPT.search(line) and SCRIPT.search(line).group(1) in ("run", "list", "check"):
            nextest = True
    return found, nextest, cov


def runs_workspace_and_doc_tests(where, text):
    found = []
    lines = commands(text)
    if not any(re.search(r"\bscripts/nextest\.sh\s+run\b.*--workspace", line) for line in lines):
        found.append(f"{where}: does not run the workspace's tests with `scripts/nextest.sh run --workspace`")
    if not any(re.search(r"\bcargo\s+test\b.*--workspace", line) and re.search(r"(^|\s)--doc(\s|$)", line) for line in lines):
        found.append(f"{where}: does not run the doc tests with `cargo test --workspace --doc`")
    return found


# Features whose tests need live services (backend/s3.rs, backend/postgres.rs):
# without the services the suite fails, so CI runs them beside the services.
SERVICE_FEATURES = {"backend-tests"}
# The server's cryptographic libraries: a build has exactly one, the first
# unless it leaves the default features out (crates/vcon-server/src/crypto.rs).
# The tests of a build on the second run in ci.yml's job openssl.
LIBRARY_FEATURES = ("aws-lc", "openssl")
MANIFEST = "crates/vcon-server/Cargo.toml"
# ci.yml's job "fmt, clippy, tests", which CI success needs.
RUST_JOB = "rust"
# ci.yml's tier-2 job that runs the tests of the features off by default.
FEATURE_JOB = "rust-extended"
RUN_FLAGS = {"--locked", "--no-fail-fast", "--cargo-quiet", "--workspace", "--no-default-features", "${nextest_quiet[@]}"}
RUN_OPTIONS = {"--status-level", "--final-status-level", "-p", "--package", "--features"}


def extra_features(cargo_text):
    """The server's cargo features that are not on by default and need no
    live service, sorted: the commit hook's workspace run does not compile
    the tests they add. A second cryptographic library is left out, since it
    cannot be added to the default features. Raises tomllib.TOMLDecodeError."""
    features = tomllib.loads(cargo_text).get("features") or {}
    default = set(features.get("default") or [])
    return sorted(f for f in features if f != "default" and f not in default and f not in SERVICE_FEATURES and f not in LIBRARY_FEATURES)


def default_library(cargo_text):
    """The cryptographic library that a build without the default features
    has to name, or None when the server has no such feature. Raises
    tomllib.TOMLDecodeError."""
    default = (tomllib.loads(cargo_text).get("features") or {}).get("default") or []
    return next((f for f in LIBRARY_FEATURES if f in default), None)


def package_name(cargo_text):
    """The [package] name of the server's manifest, or None. (The hook
    tests' fixture keeps a stand-in crate at the same path.) Raises
    tomllib.TOMLDecodeError."""
    name = (tomllib.loads(cargo_text).get("package") or {}).get("name")
    return name if isinstance(name, str) and name else None


def runs_feature(line, feature, package):
    """Whether one logical line runs every test of `package` with `feature`
    on: `scripts/nextest.sh run`, the package (or the whole workspace), the
    feature among --features, no service feature, and no option that
    narrows the run to some targets or tests."""
    try:
        words = shlex.split(line, comments=True)
    except ValueError:
        return False
    at = next((i for i, w in enumerate(words) if w.endswith("scripts/nextest.sh")), None)
    if at is None or words[at + 1 : at + 2] != ["run"]:
        return False
    packages, features, workspace = set(), set(), False
    rest = words[at + 2 :]
    while rest:
        word, rest = rest[0], rest[1:]
        name, eq, value = word.partition("=")
        if eq and name in RUN_OPTIONS:
            word, rest = name, [value, *rest]
        if word in RUN_FLAGS:
            workspace |= word == "--workspace"
        elif word in RUN_OPTIONS and rest:
            value, rest = rest[0], rest[1:]
            if word in ("-p", "--package"):
                packages.add(value)
            elif word == "--features":
                features |= {f for f in re.split(r"[,\s]+", value) if f}
        else:
            return False
    return (workspace or package in packages) and feature in features and not features & SERVICE_FEATURES


def feature_run_problems(where, hook_text, features, package):
    lines = commands(hook_text)
    return [
        f"{where}: does not run the tests the {f} feature compiles: add "
        f"`scripts/nextest.sh run -p {package} --locked --features {f}` (none needs a database without "
        "backend-tests)"
        for f in features
        if not any(runs_feature(line, f, package) for line in lines)
    ]


def problems(config_text, hook_text, workflows, cargo_toml=None):
    """One line per break of the rule. `workflows` maps a file name to its
    parsed YAML; `cargo_toml` is the server's manifest (None: its features
    are not asked of the hook)."""
    found = []
    ci_jobs = (workflows.get("ci.yml") or {}).get("jobs") or {}
    rust = ci_jobs.get(RUST_JOB)
    rust_text = "\n".join(str(s.get("run", "")) for s in ((rust or {}).get("steps") or []))
    if rust is None:
        found.append(f"ci.yml has no {RUST_JOB} job, which runs the workspace's tests")
    feature = ci_jobs.get(FEATURE_JOB)
    feature_text = "\n".join(str(s.get("run", "")) for s in ((feature or {}).get("steps") or []))
    if cargo_toml is not None:
        try:
            package = package_name(cargo_toml)
            if package is None:
                found.append(f"{MANIFEST} names no [package] name")
            elif feature is None:
                if extra_features(cargo_toml):
                    found.append(f"ci.yml has no {FEATURE_JOB} job, which runs the tests of the features off by default")
            else:
                found += feature_run_problems(f"ci.yml job {FEATURE_JOB}", feature_text, extra_features(cargo_toml), package)
        except tomllib.TOMLDecodeError as e:
            found.append(f"{MANIFEST} is not TOML: {e}")
    try:
        config = tomllib.loads(config_text)
    except tomllib.TOMLDecodeError as e:
        config = {}
        found.append(f".config/nextest.toml is not TOML: {e}")
    slow = ((config.get("profile") or {}).get("default") or {}).get("slow-timeout")
    if slow != DEADLINE:
        found.append(f".config/nextest.toml: [profile.default] slow-timeout must be {DEADLINE}, not {slow}")

    hook_found, _, _ = command_problems(".githooks/pre-commit", hook_text)
    found += hook_found

    for file, workflow in sorted(workflows.items()):
        for job_id, job in ((workflow or {}).get("jobs") or {}).items():
            where = f"{file} job {job_id}"
            installed = checked = False
            for step in (job or {}).get("steps") or []:
                if str(step.get("uses", "")) == NEXTEST_ACTION:
                    installed = True
                # Line by line, so an install or a check counts only for
                # what runs after it.
                for line in commands(str(step.get("run", ""))):
                    line_found, nextest, cov = command_problems(where, line)
                    found += line_found
                    if (nextest or cov) and not installed:
                        found.append(f"{where}: runs nextest before any step runs `scripts/nextest.sh install`")
                    if cov and not checked:
                        found.append(f"{where}: runs `cargo llvm-cov nextest` without `scripts/nextest.sh check` before it in the job")
                    for m in SCRIPT.finditer(line):
                        installed |= m.group(1) == "install"
                        checked |= m.group(1) in ("check", "run", "list")
            if file == "ci.yml" and job_id == RUST_JOB:
                found += runs_workspace_and_doc_tests(where, rust_text)
    return found


def repository_problems(root):
    import yaml  # Only the repository check needs it; the tests pass parsed data.

    root = pathlib.Path(root)
    workflows = {p.name: yaml.safe_load(p.read_text(encoding="utf-8")) for p in sorted((root / ".github/workflows").glob("*.yml"))}
    config = root / ".config/nextest.toml"
    manifest = root / MANIFEST
    found = problems(
        config.read_text(encoding="utf-8") if config.exists() else "",
        (root / ".githooks/pre-commit").read_text(encoding="utf-8"),
        workflows,
        manifest.read_text(encoding="utf-8") if manifest.is_file() else None,
    )
    if not manifest.is_file():
        found.append(f"{MANIFEST} is missing")
    action = root / ".github/actions/nextest/action.yml"
    uses = any(str(s.get("uses", "")) == NEXTEST_ACTION for w in workflows.values() for j in ((w or {}).get("jobs") or {}).values() for s in (j or {}).get("steps") or [])
    if uses:
        found += nextest_action_problems(action.read_text(encoding="utf-8")) if action.is_file() else [".github/actions/nextest/action.yml is missing, and a job uses it"]
    return found


def main():
    root = pathlib.Path(__file__).resolve().parent.parent
    found = repository_problems(root)
    for problem in found:
        print(f"check_test_runner: {problem}", file=sys.stderr)
    if found:
        return 1
    print("check_test_runner: ok (every test run has the per-test deadline)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
