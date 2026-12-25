# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/live_pg.py: which pushes need the live PostgreSQL suites
(`needed`), the stamps a run leaves, what .githooks/pre-push accepts
(`check`), and how a run starts, tests and removes the servers (`push`,
with every command it runs recorded instead of run). One test runs `check`
whole in a git repository of its own, as pre-push runs it.

Run with: python3 -I scripts/test_live_pg.py
"""

import contextlib
import io
import os
import pathlib
import subprocess
import sys
import tempfile
import tomllib
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))
import live_pg  # noqa: E402

C = "crates/vcon-server/"
SHA_A = "a" * 40
SHA_B = "b" * 40
SHA_C = "c" * 40

CI = """\
name: CI
jobs:
  rust:
    runs-on: ubuntu-24.04
    steps:
      - run: echo rust
  backends-postgres:
    name: catalog backends (PostgreSQL ${{ matrix.postgres.major }})
    runs-on: ubuntu-24.04
    strategy:
      matrix:
        postgres:
          - major: '18'
            image: postgres@sha256:1818
    env:
      RUSTFS_IMAGE: rustfs/rustfs@sha256:rfrf
      VCON_TEST_S3_ENDPOINT: http://127.0.0.1:9000
      VCON_TEST_S3_ACCESS_KEY: vcontest
      VCON_TEST_S3_SECRET_KEY: vcon-ci-only-secret
    steps:
      - name: Catalog backend tests
        run: |
          set -euo pipefail
          sudo prlimit --pid $$ --memlock=unlimited:unlimited
          scripts/nextest.sh run -p vcon-server --locked --features postgres,backend-tests --no-fail-fast --lib "backend::postgres::" "config::"
          scripts/nextest.sh run -p vcon-server --locked --features postgres,backend-tests --no-fail-fast --test serve "postgres::"
"""

LOCK = """\
version = 4

[[package]]
name = "tokio-postgres"
version = "0.7.18"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaa"

[[package]]
name = "serde"
version = "1.0.200"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bbbb"
"""

PG = {"tokio-postgres", "postgres-protocol"}


def texts(mapping):
    """A `before`/`after` reader: the text of a path, or None."""
    return lambda path: mapping.get(path)


def need(paths, before=None, after=None, pg=PG):
    return live_pg.needed(paths, texts(before or {}), texts(after or {}), lambda: pg)


class FakeGit:
    """The git questions `check` asks, answered from dicts."""

    def __init__(self, commits, changed, diffs=None, files=None, ancestors=()):
        self._commits, self._changed = commits, changed
        self.diffs, self.files, self.ancestors = diffs or {}, files or {}, set(ancestors)

    def commits(self, ref, remote):
        return self._commits

    def changed(self, ref, remote):
        return self._changed

    def diff(self, a, b):
        return self.diffs[(a, b)]

    def show(self, sha, path):
        return self.files.get((sha, path))

    def is_ancestor(self, a, b):
        return (a, b) in self.ancestors


def ref(local=SHA_B, remote_sha=SHA_A, remote_ref="refs/heads/main"):
    """A pushed ref, to main unless `remote_ref` names another: only the
    push to main, the landing, needs the suites to have passed (class
    BranchPush)."""
    return live_pg.Ref("refs/heads/fix", local, remote_ref, remote_sha)


def run_check(git, stamps=None, ci=None, refs=None):
    stamps = stamps or {}
    out = io.StringIO()
    rc = live_pg.check(
        refs or [ref()],
        git=git,
        read=lambda sha: stamps.get(sha),
        stamped=lambda: list(stamps),
        ci=ci or (lambda tip, majors, pull_requests_ok: ({}, {m: "no CI job" for m in majors})),
        out=out,
        pg_crates=lambda: PG,
    )
    return rc, out.getvalue()


def ci_files(*shas):
    return {(sha, ".github/workflows/ci.yml"): CI for sha in shas}


class Recorder:
    """A `run` that records each command and answers from a rule."""

    def __init__(self, fail_on=None):
        self.calls, self.fail_on = [], fail_on

    def __call__(self, argv, **kw):
        self.calls.append(list(argv))
        joined = " ".join(argv)
        rc = 1 if self.fail_on and self.fail_on in joined else 0
        stdout = ""
        if argv[:2] == ["docker", "port"]:
            stdout = "127.0.0.1:41000\n"
        if argv[:2] == ["git", "rev-parse"]:
            stdout = SHA_B + "\n"
        if argv[:1] == ["scripts/pull-image.sh"]:
            stdout = f"mirror.example/{argv[1]}\n"
        return subprocess.CompletedProcess(argv, rc, stdout, "")


def run_push(recorder, env=None, changed=(C + "src/backend/postgres.rs",), git_dir=None):
    out = io.StringIO()
    with tempfile.TemporaryDirectory() as d:
        gd = git_dir or d
        rc = live_pg.push(
            SHA_B,
            "origin/main",
            run=recorder,
            env=env or {},
            out=out,
            ci_text=CI,
            changed=lambda: list(changed),
            before=texts({}),
            after=texts({}),
            pg_crates=lambda: PG,
            git_dir=gd,
            pg_env=lambda pgdir: {"VCON_TEST_PG_PORT": "55432", "VCON_TEST_PG_DIR": pgdir},
            clean=lambda: True,
            head=lambda: SHA_B,
        )
        stamp = live_pg.read_stamp(SHA_B, gd)
    return rc, out.getvalue(), stamp


class Success(unittest.TestCase):
    def test_a_backend_file_needs_the_suites(self):
        self.assertTrue(need([C + "src/backend/postgres/registry.rs"]), "the backend's code")

    def test_the_backend_root_file_needs_them(self):
        self.assertTrue(need([C + "src/backend/postgres.rs"]), "backend/postgres.rs")

    def test_a_migration_needs_them(self):
        self.assertTrue(need([C + "src/backend/postgres/schema_v16.sql"]), "a schema migration")

    def test_a_trait_file_needs_them(self):
        self.assertTrue(need([C + "src/backend.rs"]), "the traits the backend implements")

    def test_a_conformance_suite_needs_them(self):
        self.assertTrue(need([C + "src/backend/registry_conformance.rs"]), "a conformance suite")

    def test_the_live_helpers_need_them(self):
        for path in (C + "tests/pg/mod.rs", C + "tests/support/live_deadline.rs"):
            self.assertTrue(need([path]), path)

    def test_a_postgres_fixture_needs_them(self):
        self.assertTrue(need([C + "tests/data/formats-postgres/0.4.18/dump.sql"]), "a fixture")

    def test_the_server_script_and_this_runner_need_them(self):
        for path in ("scripts/pg-test-server.sh", "scripts/live_pg.py"):
            self.assertTrue(need([path]), path)

    def test_a_change_to_the_ci_job_needs_them(self):
        changed = CI.replace("--test serve", "--test serve --test rotation")
        reasons = need([".github/workflows/ci.yml"], {".github/workflows/ci.yml": CI}, {".github/workflows/ci.yml": changed})
        self.assertTrue(reasons, "the job's commands changed")

    def test_a_lock_change_of_a_postgres_crate_needs_them(self):
        new = LOCK.replace('version = "0.7.18"', 'version = "0.7.19"')
        reasons = need(["Cargo.lock"], {"Cargo.lock": LOCK}, {"Cargo.lock": new})
        self.assertTrue(any("tokio-postgres" in r for r in reasons), f"names the crate: {reasons}")

    def test_a_reason_names_the_path(self):
        reasons = need([C + "src/backend/postgres/pool.rs"])
        self.assertTrue(any("src/backend/postgres/pool.rs" in r for r in reasons), reasons)

    def test_a_stamp_reads_back_as_written(self):
        with tempfile.TemporaryDirectory() as d:
            live_pg.write_stamp(SHA_B, ["18"], d)
            self.assertEqual(live_pg.read_stamp(SHA_B, d), ["18"], "the version")

    def test_the_plan_reads_the_jobs_versions_images_and_commands(self):
        p = live_pg.plan(CI)
        self.assertEqual(p["versions"], [("18", "postgres@sha256:1818")], "the matrix")
        self.assertEqual(p["rustfs"], "rustfs/rustfs@sha256:rfrf", "the RustFS image of the job's env")
        self.assertEqual(p["rustfs_env"], {"RUSTFS_ACCESS_KEY": "vcontest", "RUSTFS_SECRET_KEY": "vcon-ci-only-secret"}, "the keys the tests use")
        self.assertEqual(len(p["commands"]), 2, "the two nextest lines")
        self.assertEqual(p["commands"][0][:2], ["scripts/nextest.sh", "run"], "a nextest command")

    def test_the_plan_of_the_real_ci_file_has_18_only(self):
        p = live_pg.plan((ROOT / ".github/workflows/ci.yml").read_text())
        self.assertEqual([m for m, _ in p["versions"]], ["18"], "CI's matrix")
        self.assertTrue(all(c[0] == "scripts/nextest.sh" for c in p["commands"]), p["commands"])

    def test_the_trait_files_are_where_the_backends_traits_are_defined(self):
        # The real tree holds the backend; scripts/test-hooks.sh's fixture
        # does not, and then no file is found.
        package = tomllib.loads((ROOT / C / "Cargo.toml").read_text())["package"]["name"]
        want = sorted(live_pg.TRAIT_FILES) if package == "vcon-server" else []
        self.assertEqual(sorted(live_pg.trait_files_in(ROOT)), want, "held to the source")

    def test_a_tree_without_the_backend_has_no_trait_files(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, C, "src"))
            pathlib.Path(d, C, "Cargo.toml").write_text('[package]\nname = "hook-fixture"\n')
            pathlib.Path(d, C, "src/lib.rs").write_text("pub trait Catalog {}\n")
            self.assertEqual(live_pg.trait_files_in(d), [], "a fixture crate implements no trait")

    def test_vcon_server_without_its_backend_file_fails_loudly(self):
        # A moved or renamed backend must not make the rule find no trait
        # files and stamp anyway.
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, C, "src/backend/postgres"))
            pathlib.Path(d, C, "Cargo.toml").write_text('[package]\nname = "vcon-server"\n')
            pathlib.Path(d, C, "src/backend/postgres/pool.rs").write_text("impl Catalog for Pg {}\n")
            with self.assertRaises(live_pg.LiveError) as caught:
                live_pg.trait_files_in(d)
            self.assertIn("backend/postgres.rs", str(caught.exception), "names the file")

    def test_the_real_tree_has_trait_files_when_it_is_vcon_server(self):
        package = tomllib.loads((ROOT / C / "Cargo.toml").read_text())["package"]["name"]
        if package == "vcon-server":
            self.assertTrue(live_pg.trait_files_in(ROOT), "the backend implements the catalog's traits")

    def test_the_postgres_only_crates_hold_the_postgres_features_dependencies(self):
        # From the tree the test runs in: the real one, or test-hooks.sh's
        # fixture, whose package has another name and other dependencies.
        manifest = tomllib.loads((ROOT / C / "Cargo.toml").read_text())
        feature = manifest.get("features", {}).get("postgres", [])
        direct = {d.removeprefix("dep:") for d in feature if d.startswith("dep:")}
        found = live_pg.pg_only_crates()
        if "tokio-postgres" in direct:
            self.assertIn("tokio-postgres", found, "the backend's driver, which no other build links")
        self.assertNotIn("serde", found, "linked by every build")

    def test_the_package_cargo_tree_asks_for_is_read_from_its_manifest(self):
        asked = []

        def run(argv, **kw):
            asked.append(argv)
            return subprocess.CompletedProcess(argv, 0, "", "")

        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, C))
            pathlib.Path(d, C, "Cargo.toml").write_text('[package]\nname = "hook-fixture"\n')
            live_pg.pg_only_crates(run=run, cwd=d)
        self.assertTrue(asked and all(a[a.index("-p") + 1] == "hook-fixture" for a in asked), asked)

    def test_check_accepts_a_stamp_of_the_tip(self):
        git = FakeGit([SHA_B], [C + "src/backend/postgres.rs"], files=ci_files(SHA_B))
        rc, said = run_check(git, {SHA_B: ["18"]})
        self.assertEqual(rc, 0, said)
        self.assertIn("passed on", said, "says where it passed")

    def test_check_accepts_an_older_stamp_the_diff_does_not_touch(self):
        git = FakeGit([SHA_B], [C + "src/backend/postgres.rs"], diffs={(SHA_C, SHA_B): ["README.md"]}, files=ci_files(SHA_B, SHA_C))
        rc, said = run_check(git, {SHA_C: ["18"]})
        self.assertEqual(rc, 0, said)
        self.assertIn(SHA_C, said, "names the commit whose stamp holds")

    def test_check_accepts_ci_green_on_the_tip(self):
        git = FakeGit([SHA_B], [C + "src/backend/postgres.rs"], files=ci_files(SHA_B))
        ok = lambda tip, majors, pull_requests_ok: ({m: f"CI passed {m}" for m in majors}, {})
        rc, said = run_check(git, {}, ok)
        self.assertEqual(rc, 0, said)

    def test_check_says_not_needed_for_an_unrelated_push(self):
        git = FakeGit([SHA_B], ["README.md"], files=ci_files(SHA_B))
        rc, said = run_check(git)
        self.assertEqual(rc, 0, said)
        self.assertIn("not needed", said, said)

    def test_push_runs_the_version_and_stamps(self):
        rec = Recorder()
        rc, said, stamp = run_push(rec)
        self.assertEqual(rc, 0, said)
        self.assertEqual(stamp, ["18"], "one line a version")

    def test_push_runs_each_ci_command_with_four_threads(self):
        rec = Recorder()
        run_push(rec)
        tests = [c for c in rec.calls if c[:2] == ["scripts/nextest.sh", "run"]]
        self.assertEqual(len(tests), 2, "the two commands of the one version")
        self.assertTrue(all("--test-threads" in c and c[c.index("--test-threads") + 1] == "4" for c in tests), tests)

    def test_push_starts_the_version_with_its_pinned_image(self):
        rec = Recorder()
        run_push(rec)
        starts = [c for c in rec.calls if c[:2] == ["scripts/pg-test-server.sh", "start"]]
        self.assertEqual([c[2] for c in starts], ["mirror.example/postgres@sha256:1818"], "from the source pull-image.sh found")
        rustfs = [c for c in rec.calls if c[:2] == ["docker", "run"]]
        self.assertEqual([c[-1] for c in rustfs], ["mirror.example/rustfs/rustfs@sha256:rfrf"], "RustFS the same way")

    def test_push_needs_nothing_for_an_unrelated_change(self):
        rec = Recorder()
        rc, said, stamp = run_push(rec, changed=["README.md"])
        self.assertEqual(rc, 0, said)
        self.assertFalse([c for c in rec.calls if c[:1] == ["docker"]], "no server is started")


class Failure(unittest.TestCase):
    def test_an_unrelated_source_file_needs_nothing(self):
        self.assertEqual(need([C + "src/serve.rs"]), [], "not on the list")

    def test_a_page_needs_nothing(self):
        self.assertEqual(need(["website/content/docs/postgres-catalog.md"]), [], "a page")

    def test_a_ci_change_outside_the_job_needs_nothing(self):
        changed = CI.replace("echo rust", "echo rust2")
        reasons = need([".github/workflows/ci.yml"], {".github/workflows/ci.yml": CI}, {".github/workflows/ci.yml": changed})
        self.assertEqual(reasons, [], "another job")

    def test_a_lock_change_of_another_crate_needs_nothing(self):
        new = LOCK.replace('version = "1.0.200"', 'version = "1.0.201"')
        self.assertEqual(need(["Cargo.lock"], {"Cargo.lock": LOCK}, {"Cargo.lock": new}), [], "serde")

    def test_check_refuses_without_a_stamp_or_ci(self):
        git = FakeGit([SHA_B], [C + "src/backend/postgres.rs"], files=ci_files(SHA_B))
        rc, said = run_check(git)
        self.assertEqual(rc, 1, said)
        self.assertIn("live_pg.py push", said, "names the command that runs them")

    def test_check_refuses_an_older_stamp_the_diff_touches(self):
        git = FakeGit(
            [SHA_B], [C + "src/backend/postgres.rs"],
            diffs={(SHA_C, SHA_B): [C + "src/backend/postgres/pool.rs"]}, files=ci_files(SHA_B, SHA_C),
        )
        rc, said = run_check(git, {SHA_C: ["18"]})
        self.assertEqual(rc, 1, said)
        self.assertIn("pool.rs", said, "names the file that differs")

    def test_check_refuses_ci_that_failed(self):
        git = FakeGit([SHA_B], [C + "src/backend/postgres.rs"], files=ci_files(SHA_B))
        failed = lambda tip, majors, pull_requests_ok: ({}, {"18": "CI failed 18"})
        rc, said = run_check(git, {}, failed)
        self.assertEqual(rc, 1, said)

    def test_a_cut_short_stamp_is_refused(self):
        with self.assertRaises(live_pg.LiveError):
            live_pg.parse_stamp(b"postgres 18", "x")

    def test_a_stamp_line_that_is_not_a_version_is_refused(self):
        with self.assertRaises(live_pg.LiveError):
            live_pg.parse_stamp(b"postgres sixteen\n", "x")

    def test_a_stamp_that_is_not_text_is_refused(self):
        with self.assertRaises(live_pg.LiveError):
            live_pg.parse_stamp(b"\xff\xfe\n", "x")

    def test_an_empty_stamp_is_refused(self):
        with self.assertRaises(live_pg.LiveError):
            live_pg.parse_stamp(b"", "x")

    def test_push_refuses_in_the_quick_slot(self):
        rec = Recorder()
        rc, said, stamp = run_push(rec, env={"NEXTEST_TEST_THREADS": "4"})
        self.assertEqual(rc, 2, said)
        self.assertIn("main slot", said, said)
        self.assertEqual(rec.calls, [], "nothing is run")

    def test_a_failed_suite_writes_no_stamp_and_still_stops_the_servers(self):
        rec = Recorder(fail_on="--test serve")
        rc, said, stamp = run_push(rec)
        self.assertEqual(rc, 1, said)
        self.assertIsNone(stamp, "no stamp")
        self.assertTrue([c for c in rec.calls if c[:2] == ["scripts/pg-test-server.sh", "stop"]], "stopped")

    def test_a_server_that_does_not_start_fails_the_run(self):
        rec = Recorder(fail_on="pg-test-server.sh start")
        rc, said, stamp = run_push(rec)
        self.assertEqual(rc, 1, said)
        self.assertIsNone(stamp, "no stamp")

    def test_an_image_no_source_gives_fails_the_run(self):
        rec = Recorder(fail_on="pull-image.sh rustfs")
        rc, said, stamp = run_push(rec)
        self.assertEqual(rc, 1, said)
        self.assertIn("an image could not be pulled", said, said)
        self.assertIsNone(stamp, "no stamp")
        self.assertFalse([c for c in rec.calls if c[:2] == ["scripts/pg-test-server.sh", "start"]], "no server is started")

    def test_leftover_databases_fail_the_run(self):
        rec = Recorder(fail_on="pg-test-server.sh leftovers")
        rc, said, stamp = run_push(rec)
        self.assertEqual(rc, 1, said)
        self.assertIsNone(stamp, "no stamp")

    def test_a_ci_file_without_the_job_is_refused(self):
        with self.assertRaises(live_pg.LiveError):
            live_pg.plan(CI.split("  backends-postgres:")[0])

    def test_a_job_without_the_test_step_is_refused(self):
        with self.assertRaises(live_pg.LiveError):
            live_pg.plan(CI.replace("Catalog backend tests", "Other step"))

    def test_a_test_step_that_runs_no_nextest_command_is_refused(self):
        stripped = "\n".join(l for l in CI.splitlines() if "scripts/nextest.sh" not in l) + "\n"
        with self.assertRaises(live_pg.LiveError):
            live_pg.plan(stripped)

    def test_push_of_a_commit_that_is_not_checked_out_is_refused(self):
        out = io.StringIO()
        with tempfile.TemporaryDirectory() as d:
            rc = live_pg.push(
                SHA_B, "origin/main", run=Recorder(), env={}, out=out, ci_text=CI,
                changed=lambda: [C + "src/backend/postgres.rs"], before=texts({}), after=texts({}),
                pg_crates=lambda: PG, git_dir=d, pg_env=lambda p: {}, clean=lambda: True, head=lambda: SHA_C,
            )
        self.assertEqual(rc, 2, out.getvalue())
        self.assertIn(SHA_C, out.getvalue(), "names what is checked out")


class Edge(unittest.TestCase):
    def test_a_lookalike_path_is_not_the_backend(self):
        self.assertEqual(need([C + "src/backend/postgresql_notes.rs"]), [], "a prefix of a name is not the directory")

    def test_no_change_needs_nothing(self):
        self.assertEqual(need([]), [], "nothing changed")

    def test_a_crate_added_to_the_lock_is_a_change(self):
        added = LOCK + '\n[[package]]\nname = "postgres-protocol"\nversion = "0.6.9"\nsource = "x"\nchecksum = "cccc"\n'
        self.assertIn("postgres-protocol", live_pg.lock_changes(LOCK, added), "a new entry")

    def test_a_crate_removed_from_the_lock_is_a_change(self):
        removed = LOCK.split("[[package]]\nname = \"serde\"")[0]
        self.assertIn("serde", live_pg.lock_changes(LOCK, removed), "a removed entry")

    def test_a_lock_that_is_new_or_gone_counts_every_crate(self):
        self.assertEqual(live_pg.lock_changes(None, LOCK), {"tokio-postgres", "serde"}, "all new")

    def test_two_versions_of_one_crate_are_both_read(self):
        two = LOCK + '\n[[package]]\nname = "serde"\nversion = "0.9.0"\nsource = "x"\nchecksum = "dddd"\n'
        self.assertEqual(len(live_pg.lock_entries(two)["serde"]), 2, "two entries")

    def test_the_pg_crates_are_asked_only_for_a_lock_change(self):
        asked = []
        live_pg.needed([C + "src/serve.rs"], texts({}), texts({}), lambda: asked.append(1) or PG)
        self.assertEqual(asked, [], "no cargo tree for a push that does not touch Cargo.lock")

    def test_a_sha256_stamp_reads_back(self):
        sha = "d" * 64
        with tempfile.TemporaryDirectory() as d:
            live_pg.write_stamp(sha, ["18"], d)
            self.assertEqual(live_pg.read_stamp(sha, d), ["18"], "a SHA-256 commit")

    def test_no_stamp_reads_as_none(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertIsNone(live_pg.read_stamp(SHA_A, d), "no file")

    def test_the_quick_slots_rust_threads_alone_are_refused_too(self):
        self.assertIsNotNone(live_pg.quick_slot({"RUST_TEST_THREADS": "4"}), "either variable")

    def test_a_main_slot_environment_is_not_the_quick_slot(self):
        self.assertIsNone(live_pg.quick_slot({"PATH": "/usr/bin"}), "neither variable")

    def test_a_deleted_backend_file_needs_the_suites(self):
        self.assertTrue(need([C + "src/backend/postgres/old.rs"], {C + "src/backend/postgres/old.rs": "x"}, {}), "deleted")

    def test_check_skips_a_ref_with_no_commits(self):
        git = FakeGit([], [], files=ci_files(SHA_B))
        rc, said = run_check(git)
        self.assertEqual(rc, 0, said)

    def test_check_counts_pull_request_runs_only_for_a_fast_forward_of_main(self):
        seen = []
        ci = lambda tip, majors, pull_requests_ok: (seen.append(pull_requests_ok) or ({}, {m: "x" for m in majors}))
        git = FakeGit([SHA_B], [C + "src/backend/postgres.rs"], files=ci_files(SHA_B), ancestors={(SHA_A, SHA_B)})
        run_check(git, {}, ci, refs=[ref(remote_ref="refs/heads/main")])
        run_check(git, {}, ci, refs=[ref(remote_sha=SHA_C, remote_ref="refs/heads/main")])
        self.assertEqual(seen, [True, False], "main, fast-forward: yes; main from outside its line: no")


def no_stamps(*_):
    raise AssertionError("a stamp was read")


def no_ci(tip, majors, pull_requests_ok):
    raise AssertionError(f"CI was asked about {tip}")


def branch_check(git, refs):
    """check() for pushes that must ask neither the stamps nor CI."""
    out = io.StringIO()
    rc = live_pg.check(refs, git=git, read=no_stamps, stamped=no_stamps, ci=no_ci, out=out, pg_crates=lambda: PG)
    return rc, out.getvalue()


BACKEND = [C + "src/backend/postgres.rs"]


class BranchPush(unittest.TestCase):
    """Only the push to refs/heads/main, the landing, needs the live suites
    to have passed before it (on a stamp or in CI on its tip). A push to any
    other ref names why they are needed and passes: CI's catalog backends
    jobs run on every branch's pull request, and CI success, which the
    landing waits for, needs them. Measured by the gate audit of
    2026-12-02: a local run took 1424 s (median) and waited 872 s for the
    main slot, on every push that needed it."""

    # Success.
    def test_a_branch_push_that_needs_the_suites_passes_without_a_stamp_or_ci(self):
        git = FakeGit([SHA_B], BACKEND, files=ci_files(SHA_B))
        rc, said = branch_check(git, [ref(remote_ref="refs/heads/fix")])
        self.assertEqual(rc, 0, said)

    def test_a_branch_push_names_the_jobs_ci_runs_on_its_tip(self):
        git = FakeGit([SHA_B], BACKEND, files=ci_files(SHA_B))
        rc, said = branch_check(git, [ref(remote_ref="refs/heads/fix")])
        self.assertIn(
            f"live PostgreSQL suites: not required before a push to refs/heads/fix; CI runs them on {SHA_B} "
            "(catalog backends (PostgreSQL 18)), and the push to refs/heads/main "
            "needs them passed on its tip",
            said, said,
        )

    def test_a_branch_push_still_says_why_they_are_needed(self):
        git = FakeGit([SHA_B], BACKEND, files=ci_files(SHA_B))
        rc, said = branch_check(git, [ref(remote_ref="refs/heads/fix")])
        self.assertIn("live PostgreSQL suites: needed:", said, said)

    def test_a_new_branch_passes_without_a_stamp(self):
        git = FakeGit([SHA_B], BACKEND, files=ci_files(SHA_B))
        rc, said = branch_check(git, [ref(remote_sha=live_pg.ZERO_SHA, remote_ref="refs/heads/fix")])
        self.assertEqual(rc, 0, said)

    def test_a_branch_push_that_needs_nothing_says_so(self):
        git = FakeGit([SHA_B], ["README.md"], files=ci_files(SHA_B))
        rc, said = branch_check(git, [ref(remote_ref="refs/heads/fix")])
        self.assertEqual(rc, 0, said)
        self.assertIn("not needed for refs/heads/fix", said, said)

    def test_the_rule_is_docs_tests_one_rule(self):
        self.assertIs(live_pg.landing, live_pg.docs_test.landing, "one rule for both checks")

    # Failure.
    def test_the_push_to_main_without_a_stamp_or_ci_is_refused(self):
        git = FakeGit([SHA_B], BACKEND, files=ci_files(SHA_B))
        rc, said = run_check(git, refs=[ref(remote_ref="refs/heads/main")])
        self.assertEqual(rc, 1, said)
        self.assertIn("live_pg.py push", said, said)

    def test_a_branch_and_the_landing_together_are_refused_for_the_landing(self):
        git = FakeGit([SHA_B], BACKEND, files=ci_files(SHA_B))
        rc, said = run_check(git, refs=[ref(remote_ref="refs/heads/fix"), ref(remote_ref="refs/heads/main")])
        self.assertEqual(rc, 1, said)
        self.assertIn("not required before a push to refs/heads/fix", said, said)
        self.assertIn("not passed on", said, "the landing is held")

    def test_a_branch_push_whose_ci_file_has_no_job_is_still_refused(self):
        git = FakeGit([SHA_B], BACKEND, files={(SHA_B, ".github/workflows/ci.yml"): "jobs: {}\n"})
        rc, said = branch_check(git, [ref(remote_ref="refs/heads/fix")])
        self.assertEqual(rc, 1, said)
        self.assertIn("refused", said, said)

    def test_a_git_failure_on_a_branch_push_is_still_refused(self):
        class Broken(FakeGit):
            def changed(self, ref, remote):
                raise live_pg.docs_test.PageError("fatal: bad revision")

        rc, said = branch_check(Broken([SHA_B], BACKEND, files=ci_files(SHA_B)), [ref(remote_ref="refs/heads/fix")])
        self.assertEqual(rc, 1, said)
        self.assertIn("cannot judge the commits pushed to refs/heads/fix", said, said)

    # Edge cases.
    def test_a_ref_that_only_ends_in_main_is_a_branch(self):
        for name in ("refs/heads/main2", "refs/heads/x/main", "refs/tags/main", "refs/heads/Main", "main"):
            with self.subTest(name=name):
                git = FakeGit([SHA_B], BACKEND, files=ci_files(SHA_B))
                rc, said = branch_check(git, [ref(remote_ref=name)])
                self.assertEqual(rc, 0, said)
                self.assertIn(f"not required before a push to {name}", said, said)

    def test_a_branch_push_with_no_commits_says_nothing(self):
        rc, said = branch_check(FakeGit([], [], files=ci_files(SHA_B)), [ref(remote_ref="refs/heads/fix")])
        self.assertEqual((rc, said), (0, ""), "nothing is sent")

    def test_the_landing_of_a_tip_a_branch_push_just_sent_still_reads_its_stamp(self):
        git = FakeGit([SHA_B], BACKEND, files=ci_files(SHA_B))
        read = []
        out = io.StringIO()
        rc = live_pg.check(
            [ref(remote_ref="refs/heads/fix"), ref(remote_ref="refs/heads/main")], git=git,
            read=lambda sha: (read.append(sha), ["18"])[1], stamped=lambda: [], ci=no_ci, out=out,
            pg_crates=lambda: PG,
        )
        self.assertEqual(rc, 0, out.getvalue())
        self.assertEqual(read, [SHA_B], "one stamp read, for the landing only")


def isolated(env):
    """`env` for a test's own repository: without git's GIT_* variables,
    which a hook sets and which would turn the test's git commands on the
    repository the hook belongs to."""
    return {k: v for k, v in env.items() if not k.startswith("GIT_")}


def ci_api(jobs, path):
    """A gh_api stand-in: one push run of `path` on SHA_B with `jobs` as
    (name, conclusion)."""

    def api(url):
        if "/jobs" in url:
            return [{"jobs": [{"name": n, "head_sha": SHA_B, "status": "completed", "conclusion": c} for n, c in jobs]}]
        return [{"workflow_runs": [{"id": 7, "path": path, "head_sha": SHA_B, "event": "push", "created_at": "2026-12-17T10:00:00Z"}]}]

    return api


class CiResults(unittest.TestCase):
    """CI's jobs count from ci.yml's runs and from ci-full.yml's call of it,
    whose jobs GitHub names "ci / <job>"."""

    def test_ci_fulls_call_counts(self):
        api = ci_api([(f"ci / {live_pg.ci_job_name('18')}", "success")], ".github/workflows/ci-full.yml")
        passed, problems = live_pg.ci_results(SHA_B, ["18"], pull_requests_ok=False, api=api)
        self.assertEqual((sorted(passed), problems), (["18"], {}))

    def test_a_failed_job_of_the_call_fails(self):
        api = ci_api([(f"ci / {live_pg.ci_job_name('18')}", "failure")], ".github/workflows/ci-full.yml")
        passed, problems = live_pg.ci_results(SHA_B, ["18"], pull_requests_ok=False, api=api)
        self.assertEqual((sorted(passed), sorted(problems)), ([], ["18"]))

    def test_another_workflow_does_not_count(self):
        api = ci_api([(live_pg.ci_job_name("18"), "success")], ".github/workflows/other.yml")
        passed, _ = live_pg.ci_results(SHA_B, ["18"], pull_requests_ok=False, api=api)
        self.assertEqual(passed, {})


class Whole(unittest.TestCase):
    """`check` run as pre-push runs it, in a repository of its own."""

    def git(self, repo, env, *args):
        return subprocess.run(["git", *args], cwd=repo, env=env, capture_output=True, text=True, check=True).stdout.strip()

    def flow(self, env):
        """A base and a tip that changes the backend, checked before and
        after a stamp of the tip: (first rc and output, second rc and output)."""
        env = isolated(env)
        with tempfile.TemporaryDirectory() as repo:
            ident = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]
            self.git(repo, env, "init", "-q")
            os.makedirs(os.path.join(repo, ".github/workflows"))
            pathlib.Path(repo, ".github/workflows/ci.yml").write_text(CI)
            self.git(repo, env, "add", ".")
            self.git(repo, env, *ident, "commit", "-q", "-m", "base")
            base = self.git(repo, env, "rev-parse", "HEAD")
            os.makedirs(os.path.join(repo, C + "src/backend"))
            pathlib.Path(repo, C + "src/backend/postgres.rs").write_text("// x\n")
            self.git(repo, env, "add", ".")
            self.git(repo, env, *ident, "commit", "-q", "-m", "tip")
            tip = self.git(repo, env, "rev-parse", "HEAD")
            line = f"refs/heads/fix {tip} refs/heads/main {base}\n"
            cmd = [sys.executable, "-I", str(HERE / "live_pg.py"), "check", "--repo", repo, "--offline"]
            first = subprocess.run(cmd, input=line, env=env, capture_output=True, text=True)
            live_pg.write_stamp(tip, ["18"], self.git(repo, env, "rev-parse", "--absolute-git-dir"))
            second = subprocess.run(cmd, input=line, env=env, capture_output=True, text=True)
        return (first.returncode, first.stdout + first.stderr), (second.returncode, second.stdout + second.stderr)

    def test_pre_push_refuses_then_accepts_once_stamped(self):
        (rc1, said1), (rc2, said2) = self.flow(os.environ)
        self.assertEqual(rc1, 1, said1)
        self.assertEqual(rc2, 0, said2)

    def test_a_hooks_git_variables_do_not_reach_another_repository(self):
        # Inside a hook git sets GIT_DIR and GIT_INDEX_FILE: on 2026-11-27
        # this test, run by the commit hook, committed its fixture onto the
        # branch being committed and set core.bare = true in its config.
        with tempfile.TemporaryDirectory() as decoy:
            clean = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
            subprocess.run(["git", "init", "-q", decoy], env=clean, check=True)
            subprocess.run(
                ["git", "-C", decoy, "-c", "user.name=d", "-c", "user.email=d@example.com", "-c", "commit.gpgsign=false",
                 "commit", "-q", "--allow-empty", "-m", "decoy"], env=clean, check=True,
            )
            dot = pathlib.Path(decoy, ".git")
            names = ("HEAD", "config", "index")
            before = {n: (dot / n).read_bytes() if (dot / n).exists() else None for n in names}
            head = subprocess.run(["git", "-C", decoy, "rev-parse", "HEAD"], env=clean, capture_output=True, text=True).stdout
            # What a linked worktree's hook exports: the two, no work tree.
            hooked = {**os.environ, "GIT_DIR": str(dot), "GIT_INDEX_FILE": str(dot / "index")}
            try:
                self.flow(hooked)
            except subprocess.CalledProcessError:
                pass
            after = {n: (dot / n).read_bytes() if (dot / n).exists() else None for n in names}
            self.assertEqual(after, before, "the decoy's HEAD, config and index are as they were")
            now = subprocess.run(["git", "-C", decoy, "rev-parse", "HEAD"], env=clean, capture_output=True, text=True).stdout
            self.assertEqual(now, head, "no commit was made on the decoy's branch")

    def test_a_short_sha_is_resolved_to_the_commit(self):
        env = isolated(os.environ)
        with tempfile.TemporaryDirectory() as repo:
            self.git(repo, env, "init", "-q")
            self.git(repo, env, "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false",
                     "commit", "-q", "--allow-empty", "-m", "one")
            full = self.git(repo, env, "rev-parse", "HEAD")
            old = os.environ.copy()
            try:
                os.environ.clear()
                os.environ.update(env)
                self.assertEqual(live_pg.resolve(repo, full[:12]), full, "a short sha names the commit")
                self.assertIsNone(live_pg.resolve(repo, "0" * 12), "an unknown sha names nothing")
            finally:
                os.environ.clear()
                os.environ.update(old)

    def test_the_pre_push_hook_calls_check(self):
        hook = (ROOT / ".githooks/pre-push").read_text()
        self.assertIn("scripts/live_pg.py\" check", hook, "pre-push runs the check")

    def test_the_commit_hook_runs_these_tests(self):
        hook = (ROOT / ".githooks/pre-commit").read_text()
        self.assertIn("python3 -I scripts/test_live_pg.py", hook, "the hook runs this file")


if __name__ == "__main__":
    unittest.main()
