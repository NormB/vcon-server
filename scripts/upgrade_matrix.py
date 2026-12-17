#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The upgrade and downgrade matrix: every release of the support window,
upgraded to the next release and to this build, and the release started
again on the upgraded data.

    python3 -I scripts/upgrade_matrix.py run --cache DIR --head BINARY
                                             --catalog CATALOG
                                             [--release X ...] [--arch ARCH]
                                             [--out FILE]
    python3 -I scripts/upgrade_matrix.py compare --measured FILE [FILE ...]
    python3 -I scripts/upgrade_matrix.py images --catalog CATALOG

THE WINDOW is every release scripts/release_list.py lists (each pinned
release from 0.4.0 on, the ones whose data this build must open);
crates/vcon-server/tests/data/upgrade-matrix.json records it with the
result of each cell, and tests/upgrade_matrix.rs holds that file to the
release list and to the downgrade sentences of
website/content/docs/upgrading.md.

`run` does, for each release R of the window and the catalog CATALOG
(`sqlite`, the data directory; or `postgres-16` / `postgres-18`, the
catalogs in that PostgreSQL major with the objects in a RustFS bucket, for
the releases from 0.4.6, the first with the `postgres` feature):

1. R's pinned binary (scripts/make-format-fixtures.py's containers and
   workload) makes the tenants and keys, stores the synthetic set, starts
   again (its start-up sweep purges what is due) and reads every kept
   version back;
2. NEXT, the release after R in the window (this build for the newest),
   is put in its place: on PostgreSQL it runs `migrate`; it serves the data
   and every kept version reads back byte-equal;
3. R is started again on that data: a start that refuses it is `refused`,
   a start that serves it with every kept version byte-equal is
   `possible`; a start that serves anything else fails the run;
4. this build serves the data last, and every kept version reads back
   byte-equal.

It writes {"catalog": CATALOG, "cells": {R: {"to": NEXT, "downgrade":
"possible" | "refused"}}} to --out (standard output by default) and exits 1
when a step fails. `compare` reads measured files and exits 1, naming each
cell, when one differs from the recorded file: the CI job upgrade-matrix
runs both, weekly and on each pull request that changes the pins. `images`
prints the pinned images a run of CATALOG starts, one a line, for CI to
pull with retries first.

The container and HTTP steps cannot run in a unit test (they need Docker
and the binaries); scripts/test_upgrade_matrix.py tests the parts that
plan the cells and compare the results.
"""

import argparse
import importlib.util
import json
import os
import pathlib
import shutil
import sys
import tarfile
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
RECORDED = ROOT / "crates" / "vcon-server" / "tests" / "data" / "upgrade-matrix.json"

# No bytecode beside the scripts for the modules loaded by path
# (scripts/test_no_bytecode.py).
sys.dont_write_bytecode = True


def _load(name, file):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / file)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


fixtures = _load("make_format_fixtures", "make-format-fixtures.py")

# The PostgreSQL images of CI's backends-postgres job, by catalog name.
PG_IMAGES = {
    "postgres-16": fixtures.PG_IMAGE,
    "postgres-18": "postgres@sha256:898c60cb390d1085bc97bdd6a1ae968757421df394b071848b52b1c09c89d6a5",
}
CATALOGS = ("sqlite", *PG_IMAGES)
HEAD = "head"
OUTCOMES = ("possible", "refused")


class MatrixError(Exception):
    """A step failed, or a result is not the recorded one; the message says
    which."""


def window(releases, catalog):
    """The releases of the window that `catalog` covers, oldest first."""
    if catalog == "sqlite":
        return list(releases)
    if catalog in PG_IMAGES:
        return fixtures.release_list.postgres_releases(releases)
    raise MatrixError(f"no catalog {catalog!r}: one of {', '.join(CATALOGS)}")


def plan(releases, catalog, only=None):
    """[(R, NEXT)] for each release R of the window `catalog` covers (or of
    `only`), NEXT being the release after it, or HEAD for the newest."""
    covered = window(releases, catalog)
    for release in only or []:
        if release not in covered:
            raise MatrixError(f"{release} is not in the window of {catalog}")
    pairs = [(r, covered[i + 1] if i + 1 < len(covered) else HEAD) for i, r in enumerate(covered)]
    return [p for p in pairs if not only or p[0] in only]


def images(catalog):
    """The pinned images a run of `catalog` starts."""
    if catalog == "sqlite":
        return [fixtures.IMAGE]
    if catalog in PG_IMAGES:
        return [fixtures.IMAGE, PG_IMAGES[catalog], fixtures.RUSTFS_IMAGE]
    raise MatrixError(f"no catalog {catalog!r}: one of {', '.join(CATALOGS)}")


def differences(recorded, measured):
    """Each cell of `measured` (a run's output) that the recorded file
    states otherwise, or does not state, as a line."""
    catalog = measured["catalog"]
    cells = recorded.get("cells", {})
    lines = []
    for release, got in sorted(measured["cells"].items(), key=lambda kv: fixtures.release_list.order(kv[0])):
        want = cells.get(release, {})
        if want.get("to") != got["to"]:
            lines.append(f"{release}: recorded next {want.get('to')!r}, measured {got['to']!r}")
        if want.get(catalog) != got["downgrade"]:
            lines.append(
                f"{release} on {catalog}: recorded {want.get(catalog)!r}, measured {got['downgrade']!r}"
            )
    return lines


# ---- The parts below need Docker and the binaries. ----


def binary_of(release, arch, cache):
    """The bytes of `release`'s pinned binary for `arch`, its archive
    fetched into `cache` by scripts/fetch-pinned.sh."""
    sha, url = fixtures.pin_for(fixtures.PINS.read_text(), release, arch)
    archive = pathlib.Path(cache) / url.rsplit("/", 1)[1]
    fixtures.run(["bash", str(fixtures.FETCH), "--url", url, "--sha256", sha, "--dest", str(archive)], timeout=400)
    with tarfile.open(archive) as tar:
        member = next(m for m in tar.getmembers() if m.name.endswith("/vcon-server") and m.isfile())
        return tar.extractfile(member).read()


def put_binary(rel, data):
    """Makes `data` the binary `rel`'s containers run."""
    binary = rel.work / "bin" / "vcon-server"
    binary.chmod(0o700)
    binary.write_bytes(data)
    binary.chmod(0o755)


class Data:
    """One release's synthetic set on one catalog, and what it must read
    back as: the containers of make-format-fixtures.py, in `work`."""

    def __init__(self, release, catalog, arch, cache, work):
        self.catalog = catalog
        self.rel = fixtures.Release(release, arch, cache, work)
        self.dep = None
        if catalog in PG_IMAGES:
            fixtures.PG_IMAGE = PG_IMAGES[catalog]
            self.dep = fixtures.Deployment(self.rel)
            listen = f"0.0.0.0:{fixtures.PORT}"
            (self.rel.work / "vcon-migrate.toml").write_text(fixtures.pg_config_text(listen, "vcon_migrate", False))
            (self.rel.work / "vcon-server.toml").write_text(fixtures.pg_config_text(listen, "vcon_app", False))
            self.migrate()
        _, self.keys, _ = fixtures.prepare(self.rel)
        http = self.rel.serve()
        self.sent = fixtures.store_workload(http, self.keys)
        self.rel.stop(http.name)
        self.want = fixtures.expected()
        self.read_back(f"{release} on its own data")

    def migrate(self):
        if self.dep is not None:
            self.rel.cli("migrate", config="vcon-migrate.toml")

    def read_back(self, what):
        """Serves the data with the binary in place and reads every kept
        version back byte-equal; the start-up sweep runs first."""
        try:
            http = self.rel.serve()
        except fixtures.FixtureError as e:
            name = self.rel.containers[-1] if self.rel.containers else None
            logs = fixtures.run(["docker", "logs", name], check=False).stderr[-2000:] if name else ""
            raise MatrixError(f"{what}: {e}: {logs}") from e
        try:
            fixtures.read_back(http, self.keys, self.sent, self.want)
        except fixtures.FixtureError as e:
            raise MatrixError(f"{what}: {e}") from e
        finally:
            self.rel.stop(http.name)

    def starts(self):
        """Whether a server of the binary in place starts on the data and
        answers: a refused start exits before /health answers."""
        name = f"{self.rel.name}-{len(self.rel.containers)}"
        self.rel.containers.append(name)
        fixtures.run(self.rel.serve_args(name))
        try:
            http = fixtures.Http.__new__(fixtures.Http)
            port = fixtures.run(["docker", "port", name, f"{fixtures.PORT}/tcp"], check=False).stdout.split()
            if not port:
                return False
            fixtures.Http.__init__(http, f"https://127.0.0.1:{port[0].rsplit(':', 1)[1]}", self.rel.work / "cert.pem", name)
        except fixtures.FixtureError:
            return False
        finally:
            fixtures.run(["docker", "rm", "-f", name], check=False)
            self.rel.containers.remove(name)
        return True

    def close(self):
        self.rel.cleanup()
        if self.dep is not None:
            self.dep.close()


def cell(release, nxt, catalog, arch, cache, head):
    """The downgrade outcome of `release` after `nxt` opened its data, with
    every byte read back under `nxt` and under this build."""
    work = pathlib.Path(tempfile.mkdtemp(prefix=f"matrix-{release}-", dir=cache))
    data = None
    try:
        data = Data(release, catalog, arch, cache, work)
        own = data.rel.work.joinpath("bin", "vcon-server").read_bytes()
        put_binary(data.rel, head if nxt == HEAD else binary_of(nxt, arch, cache))
        data.migrate()
        data.read_back(f"{nxt} on {release}'s data")
        put_binary(data.rel, own)
        if data.starts():
            data.read_back(f"{release} started again after {nxt}")
            outcome = "possible"
        else:
            outcome = "refused"
        if nxt != HEAD:
            put_binary(data.rel, head)
            data.migrate()
            data.read_back(f"this build on {release}'s data")
        return outcome
    finally:
        if data is not None:
            data.close()
        shutil.rmtree(work, ignore_errors=True)


def run_matrix(args):
    head = pathlib.Path(args.head).read_bytes()
    cache = fixtures.cache_dir(args.cache)
    cells = {}
    for release, nxt in plan(fixtures.RELEASES, args.catalog, args.release):
        cells[release] = {"to": nxt, "downgrade": cell(release, nxt, args.catalog, args.arch, cache, head)}
        print(f"{release} -> {nxt} on {args.catalog}: downgrade {cells[release]['downgrade']}", file=sys.stderr)
    text = json.dumps({"catalog": args.catalog, "cells": cells}, indent=1, sort_keys=True) + "\n"
    if args.out:
        pathlib.Path(args.out).write_text(text)
    else:
        sys.stdout.write(text)
    return 0


def compare(args):
    recorded = json.loads(RECORDED.read_text())
    lines = []
    for path in args.measured:
        lines += differences(recorded, json.loads(pathlib.Path(path).read_text()))
    for line in lines:
        print(f"upgrade-matrix: {line}", file=sys.stderr)
    if lines:
        print(f"upgrade-matrix: {RECORDED.name} and upgrading.md need the measured result",
              file=sys.stderr)
        return 1
    print(f"upgrade-matrix: {len(args.measured)} result file(s) match the recorded matrix")
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    r = sub.add_parser("run")
    r.add_argument("--cache", required=True)
    r.add_argument("--head", required=True, help="this build's vcon-server binary")
    r.add_argument("--catalog", required=True, choices=CATALOGS)
    r.add_argument("--release", action="append")
    r.add_argument("--arch", default=os.uname().machine)
    r.add_argument("--out")
    c = sub.add_parser("compare")
    c.add_argument("--measured", nargs="+", required=True)
    i = sub.add_parser("images")
    i.add_argument("--catalog", required=True, choices=CATALOGS)
    args = parser.parse_args(argv)
    if args.command == "images":
        print("\n".join(images(args.catalog)))
        return 0
    return run_matrix(args) if args.command == "run" else compare(args)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (MatrixError, fixtures.FixtureError) as e:
        print(f"upgrade-matrix: {e}", file=sys.stderr)
        sys.exit(1)
