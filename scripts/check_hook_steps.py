# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Checks that every script a workflow runs is run by a git hook too.

A check that only CI runs reports a failure 10 to 30 minutes after the push,
on a commit the hooks accepted. On 2026-11-13 a how-to page lost a line of
expected output; the commit hook and the push hook passed, and CI's how-to
job was the first to run scripts/test_docs_test.py, which refused it. No
rule compared what the workflows run with what the hooks run.

The rule: each script of scripts/ (a .py or .sh file) that a run step of a
workflow (.github/workflows/*.yml) or of a composite action
(.github/actions/*/action.yml) runs is run by a hook in .githooks/, or is
listed in CI_ONLY below with the reason it runs only in CI. An entry of
CI_ONLY that a hook runs, or that no workflow runs any more, is refused, so
the list holds no stale line.

A script is compared with its subcommand, when the first argument is one
(words of lower-case letters joined by hyphens, as `check-refs`): `scripts/clippy_features.py run`, which the
hook runs, does not cover `scripts/clippy_features.py check`. Options are
not compared: `scripts/check_style.py --walk` in the hook covers
`scripts/check_style.py` in CI. What follows a script in WRAPPERS is the
command it runs, not a subcommand.

Run with: python3 -I scripts/check_hook_steps.py
(from anywhere in the repository; needs PyYAML). Exits 1 naming each script
that breaks the rule.
"""

import pathlib
import re
import sys

SCRIPT = "scripts/check_hook_steps.py"
HOOKS = ".githooks"
HOOK = f"{HOOKS}/pre-commit"
WORKFLOWS = ".github/workflows"
ACTIONS = ".github/actions"

# Scripts whose first argument is no subcommand: another command
# (retry.sh).
WRAPPERS = ("scripts/retry.sh",)

# A script of scripts/ in a shell text, and the argument after it.
COMMAND = re.compile(r"(?<![A-Za-z0-9_.-])scripts/([A-Za-z0-9_-]+\.(?:py|sh))(?![A-Za-z0-9_.-])[\"']?(?:[ \t]+([^\s;|&<>()\"']+))?")
SUBCOMMAND = re.compile(r"[a-z]+(?:-[a-z]+)*")
COMMENT = re.compile(r"(?:^|\s)#.*$")
# A git hook's file name: words of lower-case letters joined by hyphens.
HOOK_NAME = re.compile(r"[a-z]+(?:-[a-z]+)*")

# What only CI runs, and why no hook runs it.
CI_ONLY = {
    # Tests of the hooks themselves: each commits in a throwaway repository,
    # which runs the commit hook, so the commit hook cannot run them.
    "scripts/test-hook-isolation.sh": "runs the two hook tests again from inside a real hook, in a scratch copy of the tree (166 s here on 2026-11-15)",
    "scripts/test-hooks.sh": "commits in a throwaway repository, one hook run a case: minutes on every push of a page until 2026-12-23",
    "scripts/test-pre-push.sh": "runs with scripts/test-hooks.sh, in CI's git hooks job",
    # Checks that need a tool, a service or a build the commit hook has none of.
    "scripts/check-openssl.sh": "builds and lints the server on the system's OpenSSL, which has to be 3.5 or later with its headers; a machine that commits need not have it",
    "scripts/check_build_paths.py": "reads the release binary the same job built; the hook runs scripts/test_check_build_paths.py, which tests the rule",
    "scripts/check_install_commands.py": "asks crates.io who owns each crate the pages name; the hook runs scripts/test_check_install_commands.py, which tests the rule with no network",
    "scripts/check-site.sh": "builds the site with zola, which the commit hook does not install",
    "scripts/test-site.sh": "needs zola, Node and the Playwright browser",
    "scripts/test-console.sh": "needs Node and the Playwright browser, and starts the server it builds",
    "scripts/icons.py": "needs the Python packages of scripts/icons-requirements.txt",
    "scripts/check_required_checks.py": "reads the main branch's ruleset from the GitHub API",
    "scripts/deny_yanked_probe.py": "runs the pinned cargo-deny, which reads crates.io's index and downloads a crate; the hook runs scripts/test_deny_config.py, which tests the probe's conversions",
    "scripts/ci_sampler.py": "samples the memory of CI's PostgreSQL test step until the step ends; the hook runs scripts/test_ci_sampler.py, which runs it on a directory laid out as /proc",
    "scripts/contract_job.py": "compares with the newest release tag through git, and the commit hook runs in a copy of the index without .git or tags; scripts/test_contract_job.py, which the hook runs, tests it",
    "scripts/codeql_pr_gate.py check": "reads code scanning's processing status and alerts for the SARIF an Analyze job uploaded, from the GitHub API",
    "scripts/ci_full_gate.py wait": "waits for the CI full success check of a tagged commit, from the GitHub API; the hook runs scripts/test_ci_full_gate.py, which tests every rule",
    "scripts/ci_full_gate.py nights": "reads the newest nightly runs of main from the GitHub API; the hook runs scripts/test_ci_full_gate.py, which tests every rule",
    "scripts/proven_tree.py round": "reads the pull request a push to main merged and its checks, from the GitHub API; the hook runs scripts/test_proven_tree.py, which tests every rule",
    "scripts/proven_tree.py artifacts": "finds the run that holds the numbers of a commit, from the GitHub API; the hook runs scripts/test_proven_tree.py",
    "scripts/night_issue.py": "reports a failed scheduled run as an issue; the hook runs scripts/test_night_issue.py",
    "scripts/check-event-commits.sh": "reads the messages of the commits of one push or pull request; the commit-msg hook holds each new message to the same rules",
    "scripts/codeql_extraction.py check": "reads the CodeQL database the Analyze step of the CodeQL job made; the hook runs scripts/test_codeql_extraction.py",
    "scripts/codeql_pin.py behind": "reads github/codeql-action's releases from the GitHub API; the hook runs scripts/test_codeql_pin.py, which runs `check` on codeql.yml",
    "scripts/codeql_pin.py upstream": "reads the queries of the CodeQL bundle the Analyze job downloads (about 1 GB), which the hook does not have; the hook runs scripts/test_codeql_pin.py, which tests the rule on bundles laid out as CodeQL's",
    "scripts/test-check-package.sh": "packages the crates in two more copies of the tree; the hook runs scripts/check_package.py once",
    "scripts/run-clients.sh": "runs each client example against a live server; needs go and node besides the build",
    "scripts/scale-run.sh": "stores 100,000 vCons in a live server built in release mode (the three phases of the pilot of 10,000 took 35 s here on 2026-11-20); crates/vcon-scale/tests, which the hook runs, test the harness's rules",
    "scripts/perf_gate.py build": "builds the measurement build (perf_gate.py MEASUREMENT_CFG), whose fresh RUSTFLAGS rebuild every dependency, for `measure` in the same job; the hook runs scripts/test_perf_gate.py, which tests its command and flag",
    "scripts/perf_gate.py measure":"runs eight release servers under valgrind (x86_64 counts; the baseline is CI's arch); the hook runs scripts/test_perf_gate.py, which tests every rule",
    "scripts/perf_gate.py compare": "compares the counts `measure` wrote in the same job with the baseline; the hook runs scripts/test_perf_gate.py, which tests the comparison",
    "scripts/api_fuzz.py run": "runs the pinned schemathesis against a live server for each key; the hook runs scripts/test_api_fuzz.py, which tests every rule and the hooks",
    "scripts/jose_interop.py run": "needs the Python packages of scripts/jose-requirements.txt and a build of the vcon crate's jose_interop example; the hook runs scripts/test_jose_interop.py, which tests its rules",
    "scripts/conformance_jose.py run": "needs the Python packages of scripts/jose-requirements.txt; CI's job that runs it installs them for jose_interop.py",
    "scripts/read_sealed_backup.py": "needs the packages of scripts/jose-requirements.txt; the hook runs its tests that need none",
    "scripts/docs_test.py run": "runs a how-to scenario in a container, against a built server",
    "scripts/upgrade_matrix.py run": "runs each pinned release and a release build in containers, on PostgreSQL and RustFS for two of its catalogs (about a minute a release here on 2026-12-17); the hook runs scripts/test_upgrade_matrix.py and tests/upgrade_matrix.rs holds the recorded matrix",
    "scripts/upgrade_matrix.py compare": "compares the result `run` measured in the same job with the recorded matrix; the hook runs its tests, scripts/test_upgrade_matrix.py",
    # The test suites: CI's job "fmt, clippy, tests" runs them on every pull
    # request and CI success needs it. The hook ran them too until the gate
    # audit of 2026-12-02 (workspace 173 s, postgres feature 153 s, fuzz).
    "scripts/nextest.sh run": "runs the test suites (workspace, postgres feature, fuzz, sanitizers), a repeat of CI's job \"fmt, clippy, tests\", which CI success needs; scripts/check_test_runner.py holds that job to every run",
    "scripts/fuzz.sh smoke": "runs every fuzz target for a fixed time on the nightly toolchain",
    "scripts/mutants.sh run": "tests each mutant of a group, a build and a test run apiece, hours for a group; the hook runs scripts/test-mutants.sh, which tests the script with a stand-in for cargo-mutants",
    "scripts/fuzz.sh plant": "plants a panic and runs a fuzz target until it finds it",
    "scripts/kani.sh prove": "runs the Kani proofs, which need Kani's bundle (CBMC and its compiler) and the nightly it names; the hook runs scripts/test-kani.sh, which tests the script with a stand-in for Kani",
    "scripts/kani.sh plant": "plants each fault of scripts/kani-plants.txt and runs Kani on it, one build of the package per fault; the hook runs scripts/test-kani.sh, which holds each plant to one line of the source",
    "scripts/libvcon.sh header": "compares vcon.h with the one the pinned cbindgen makes, which the hook does not install; CI's job libvcon runs it on every pull request",
    "scripts/libvcon.sh install": "builds libvcon in release mode with the pinned cargo-c, for `test` in the same job",
    "scripts/libvcon.sh test": "runs C programs on the library `install` built, two of them with 64 processes; it needs valgrind and strace. The hook runs scripts/test_libvcon_rules.py, which tests what it holds their output to",
    "scripts/libvcon.sh system": "runs the page's example with the Debian packages the job installed",
    "scripts/libvcon.sh panic": "builds libvcon a second time, with a planted panic",
    "scripts/libvcon.sh asan": "builds libvcon and the standard library with AddressSanitizer on the pinned nightly",
    "scripts/libvcon.sh abi": "builds libvcon of the newest release and of the tree and compares them with abidiff, which the hook does not install",
    "scripts/libvcon.sh version": "compares the tree with the tag of the newest release, which the hook's copy of the staged files does not have; the hook runs scripts/test_libvcon_rules.py, which runs it in a repository of its own",
    "scripts/libvcon.sh cost": "measures; it checks nothing",
    "scripts/reproducible-build.sh check": "builds the release binary twice in the release container",
    "scripts/advertised_release.py decide": "reads the repository's GitHub releases; the hook runs its tests, scripts/test_advertised_release.py",
    "scripts/advertised_release.py live": "reads the live website; the hook runs the script's tests",
    "scripts/advertised_release.py daily": "reads the GitHub releases and the live website; the hook runs the script's tests",
    "scripts/reproducible-build.sh rebuild": "builds the release binary a second time in the release container",
    "scripts/reproducible-build.sh compare": "compares the two release builds of a release run; tests/release_workflow.rs runs it on files of its own",
    # Steps that prepare or describe a CI job and check nothing of a commit.
    "scripts/retry.sh": "repeats a download of a CI job; the hook downloads nothing",
    "scripts/fetch-pinned.sh": "downloads a pinned file for a CI job",
    "scripts/pull-image.sh": "pulls a pinned image for a CI job; the hook runs its tests, scripts/test_pull_image.py",
    "scripts/server-image.sh build": "makes the container image of the release's archives with Docker; release.yml runs it on each pull request that changes it",
    "scripts/server-image.sh load": "gives Docker the image `build` made, for `try` in the same job",
    "scripts/server-image.sh try": "starts that image and stores a vCon in it, in release.yml's image jobs",
    "scripts/server-image.sh push": "uploads the image of a release",
    "scripts/server-image.sh tag": "names the image of a release by its version",
    "scripts/release-build-env.sh": "prepares the release build container",
    "scripts/ci_images.py matrix": "lists the build jobs of the CI images; the hook runs its tests, scripts/test_ci_images.py",
    "scripts/ci_images.py recipe": "prints the label a CI image is built with; the hook runs its tests",
    "scripts/upgrade_matrix.py images": "lists the pinned images the upgrade matrix job pulls; the hook runs its tests",
    "scripts/ci_images.py check-refs": "checks the references to the CI images; the hook runs the same rule on the tree through scripts/test_ci_images.py",
    "scripts/ci_images.py check-labels": "reads each pinned CI image's label from the registry",
    "scripts/reproducible-build.sh build": "builds the release binary",
    "scripts/release_notes.py": "writes the text of a GitHub release",
    "scripts/release_run.py": "reads the release runs of main; the hook runs the script's tests, scripts/test_release_run.py",
    "scripts/published_metrics.py": "derives the home page's numbers from the output of a CI run",
    "scripts/wait-for-s3.sh": "waits for the object store a CI job starts",
    "scripts/pg-test-server.sh start": "starts the PostgreSQL servers of a CI job",
    "scripts/pg-test-server.sh stop": "stops the PostgreSQL servers of a CI job",
    "scripts/pg-test-server.sh leftovers": "lists what the PostgreSQL tests of a CI job left behind",
    "scripts/rustfmt.sh install": "installs the pinned rustfmt on the runner",
    "scripts/libvcon.sh pin": "prints a pinned tool of libvcon for the step that downloads it",
    "scripts/libvcon.sh tools": "installs the pinned cargo-c and cbindgen on the runner",
    "scripts/client-package.sh archive": "makes the release archive of vcon-client from the release build",
    "scripts/client-package.sh deb": "makes the Debian package of that archive with dpkg-deb; release.yml installs it on each pull request that changes the build",
    "scripts/libvcon.sh archive": "builds the release archive of libvcon",
    "scripts/libvcon.sh deb": "makes the Debian packages of a libvcon archive",
    "scripts/kani.sh install": "installs the pinned Kani on the runner",
    "scripts/kani.sh pin": "prints the pinned Kani bundle for the step that downloads it",
    "scripts/mutants.sh install": "installs the pinned cargo-mutants on the runner",
    "scripts/mutants.sh pin": "prints the pinned cargo-mutants for the step that downloads it",
    "scripts/mutants.sh matrix": "prints the jobs of a mutation testing run for the job matrix",
    "scripts/mutants.sh summary": "writes the counts and the missed mutants of the results a mutation testing job made",
    "scripts/mutants_floor.py": "compares the missed mutants of a mutation testing run with the known ones; the hook runs its tests, scripts/test_mutants_floor.py",
    "scripts/mutants.sh missed": "lists the missed mutants of the results a mutation testing run made",
    "scripts/nextest.sh install": "installs the pinned cargo-nextest on the runner",
    "scripts/nextest.sh pin": "prints the pinned cargo-nextest for the step that downloads it",
    "scripts/nextest.sh check": "checks the cargo-nextest that the coverage job installed",
    "scripts/nextest.sh list": "lists the tests the sanitizer job then runs",
    "scripts/fuzz.sh list": "lists the fuzz targets for the job matrix",
    "scripts/docs_test.py jobs": "lists the how-to scenarios for the job matrix",
    "scripts/docs_test.py artifact": "names the artifact of a how-to scenario's job",
    "scripts/ci_success.py verdict": "reads the results of the jobs of one CI run",
    "scripts/ci_success.py round": "reads the results of the jobs of one CI full run",
}


def logical_lines(text):
    """The lines of a shell text, a line ending in a backslash joined to
    the next, comments left out."""
    lines = []
    pending = ""
    for raw in text.splitlines():
        line = pending + COMMENT.sub("", raw)
        if line.endswith("\\"):
            pending = line[:-1] + " "
            continue
        pending = ""
        lines.append(line)
    if pending:
        lines.append(pending)
    return lines


def units(text):
    """Each script the shell text runs, as `scripts/<name>` or
    `scripts/<name> <subcommand>`, once, in the order of first appearance."""
    found = []
    for line in logical_lines(text):
        position = 0
        while match := COMMAND.search(line, position):
            unit = f"scripts/{match.group(1)}"
            argument = match.group(2)
            is_subcommand = unit not in WRAPPERS and argument is not None and SUBCOMMAND.fullmatch(argument)
            if is_subcommand:
                unit = f"{unit} {argument}"
            if unit not in found:
                found.append(unit)
            # An argument that is no subcommand is read again: it may be a
            # script itself.
            position = match.end() if is_subcommand else match.end(1)
    return found


def run_texts(document):
    """The text of every run step of a parsed workflow or composite action."""
    if not isinstance(document, dict):
        return []
    jobs = document.get("jobs")
    step_lists = [(job or {}).get("steps") for job in jobs.values()] if isinstance(jobs, dict) else []
    runs = document.get("runs")
    if isinstance(runs, dict):
        step_lists.append(runs.get("steps"))
    return [str(step["run"]) for steps in step_lists for step in steps or [] if isinstance(step, dict) and "run" in step]


def problems(workflows, hooks, ci_only):
    """One line per script that breaks the rule.

    workflows: file name to parsed YAML, of each workflow and composite
    action. hooks: hook name to text. ci_only: unit to reason.
    """
    in_ci = {}
    for name in sorted(workflows):
        for text in run_texts(workflows[name]):
            for unit in units(text):
                files = in_ci.setdefault(unit, [])
                if name not in files:
                    files.append(name)
    in_hooks = {}
    for name in sorted(hooks):
        for unit in units(hooks[name]):
            in_hooks.setdefault(unit, name)
    found = []
    for unit in sorted(in_ci):
        if unit not in in_hooks and unit not in ci_only:
            found.append(
                f"{', '.join(in_ci[unit])}: runs `{unit}`, which no hook runs: add it to {HOOK}, "
                f"or to CI_ONLY in {SCRIPT} with the reason it runs only in CI"
            )
    for unit in sorted(ci_only):
        if unit in in_hooks:
            found.append(f"CI_ONLY lists `{unit}`, which {HOOKS}/{in_hooks[unit]} runs: remove it from the list")
        elif unit not in in_ci:
            found.append(f"CI_ONLY lists `{unit}`, which no workflow runs: remove it from the list")
        elif not ci_only[unit].strip():
            found.append(f"CI_ONLY gives no reason for `{unit}`")
    return found


def counts(workflows, ci_only):
    """How many scripts the workflows run, and how many of them only CI runs."""
    in_ci = {unit for document in workflows.values() for text in run_texts(document) for unit in units(text)}
    return len(in_ci), len(in_ci & set(ci_only))


def read_workflows(root):
    import yaml  # Only the repository check needs it; the tests pass parsed data.

    root = pathlib.Path(root)
    paths = sorted((root / WORKFLOWS).glob("*.yml")) + sorted((root / WORKFLOWS).glob("*.yaml"))
    if not paths:
        raise ValueError(f"{WORKFLOWS} holds no workflow")
    paths += sorted((root / ACTIONS).glob("*/action.yml"))
    workflows = {}
    for path in paths:
        name = path.relative_to(root).as_posix()
        try:
            workflows[name] = yaml.safe_load(path.read_text(encoding="utf-8"))
        except yaml.YAMLError as error:
            raise ValueError(f"{name} is not YAML: {' '.join(str(error).split())}") from error
    return workflows


def read_hooks(root):
    """Each hook of .githooks: a file git would run, by its name. A saved
    copy or a sample (pre-commit.orig, pre-commit.sample) runs nothing."""
    directory = pathlib.Path(root) / HOOKS
    if not directory.is_dir():
        return {}
    return {
        path.name: path.read_text(encoding="utf-8")
        for path in sorted(directory.iterdir())
        if path.is_file() and HOOK_NAME.fullmatch(path.name)
    }


def repository_problems(root, ci_only):
    return problems(read_workflows(root), read_hooks(root), ci_only)


# A line that runs a test: a script test (scripts/test_*.py,
# scripts/test-*.sh) or a test suite (nextest run, cargo test).
TEST_LINE = re.compile(r"scripts/test[_-][A-Za-z0-9_-]+\.(?:py|sh)\b|nextest\.sh run\b|\bcargo test\b")


def unisolated(text):
    """What the commit hook's text gets wrong about the decoy
    (scripts/hook-decoy.sh, TEST-GIT-ENV-LEAK-NOT-GATED): a hook with
    tests and no `decoy_start`, and each line after it that runs a test
    without `isolated` in front. A test run before the decoy is not held:
    the hook runs none there on purpose."""
    lines = text.splitlines()
    start = next((i for i, l in enumerate(lines) if l.strip().startswith("decoy_start ")), None)
    if start is None:
        if any(TEST_LINE.search(COMMENT.sub("", l)) for l in lines):
            return [f"{HOOK} runs tests but never calls decoy_start (scripts/hook-decoy.sh)"]
        return []
    found = []
    for number, line in enumerate(lines[start + 1 :], start + 2):
        code = COMMENT.sub("", line).strip()
        if TEST_LINE.search(code) and not code.startswith("isolated "):
            found.append(f"{HOOK}:{number} runs a test without isolated in front: {code}")
    return found


def main(root, ci_only):
    try:
        workflows = read_workflows(root)
        found = problems(workflows, read_hooks(root), ci_only)
    except ValueError as error:
        print(f"check_hook_steps: {error}", file=sys.stderr)
        return 1
    for problem in found:
        print(f"check_hook_steps: {problem}", file=sys.stderr)
    if found:
        return 1
    total, only = counts(workflows, ci_only)
    print(f"check_hook_steps: ok ({total} scripts run in workflows: {total - only} in a hook, {only} only in CI)")
    return 0


def isolation_main(root):
    """0 when the commit hook runs every test through `isolated` after
    `decoy_start` (unisolated); 1, naming each line, otherwise."""
    hook = pathlib.Path(root) / HOOK
    found = unisolated(hook.read_text(encoding="utf-8")) if hook.exists() else [f"{HOOK} is not there"]
    for problem in found:
        print(f"check_hook_steps: {problem}", file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    here = pathlib.Path(__file__).resolve().parent.parent
    sys.exit(main(here, CI_ONLY) or isolation_main(here))
