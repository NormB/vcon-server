# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""scripts/pg-test-server.sh labels what it starts, and `sweep` finds it again.

PG-TEST-SERVER-UNLABELED-CONTAINERS: on 2026-11-27 a `start` whose `stop`
never ran left three containers and a network for hours, unnamed and
unlabeled, so nothing but the start's own directory could say whose they
were. Every container and network now carries `vcon-pg-test=<absolute dir>`
and `vcon-pg-test.started=<epoch seconds>`, and `sweep [--older-than <s>]`
removes the labeled ones whose directory is gone or that are older.

docker is a fake on PATH that keeps its containers and networks in a JSON
file: these tests start no container. openssl is the real one, as `start`
makes its certificates with it.

Run with: python3 -I scripts/test_pg_test_server.py
"""

import json
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
SCRIPT = HERE / "pg-test-server.sh"
LABEL = "vcon-pg-test"
# The bound on each run of the script: a start makes keys with openssl.
RUN_BOUND = 120

FAKE_DOCKER = r'''#!/usr/bin/env python3
import json, os, signal, sys
state_path = os.environ["FAKE_DOCKER_STATE"]
try:
    with open(state_path) as f:
        state = json.load(f)
except FileNotFoundError:
    state = {"containers": {}, "networks": {}, "runs": 0}

def save():
    with open(state_path + ".tmp", "w") as f:
        json.dump(state, f)
    os.replace(state_path + ".tmp", state_path)

def labels(args):
    out = {}
    for i, a in enumerate(args):
        if a == "--label":
            k, _, v = args[i + 1].partition("=")
            out[k] = v
    return out

def listing(items, args):
    key = None
    for i, a in enumerate(args):
        if a == "--filter" and args[i + 1].startswith("label="):
            key = args[i + 1][len("label="):]
    for ident, item in items.items():
        if key is None or key in item["labels"]:
            print("\t".join([ident, item["labels"].get("vcon-pg-test", ""), item["labels"].get("vcon-pg-test.started", "")]))

a = sys.argv[1:]
if a[:2] == ["network", "create"]:
    state["networks"][a[-1]] = {"labels": labels(a)}
    save(); print(a[-1])
elif a[:2] == ["network", "rm"]:
    for n in a[2:]:
        state["networks"].pop(n, None)
    save()
elif a[:2] == ["network", "ls"]:
    listing(state["networks"], a)
elif a[0] == "run":
    state["runs"] += 1
    ident = "c%04d" % state["runs"]
    state["containers"][ident] = {"labels": labels(a)}
    save(); print(ident)
    if os.environ.get("FAKE_DOCKER_KILL_AFTER_RUN") == str(state["runs"]):
        os.killpg(os.getpgid(0), signal.SIGKILL)
elif a[0] == "ps":
    listing(state["containers"], a)
elif a[0] == "rm":
    for c in a[1:]:
        if c != "-f":
            state["containers"].pop(c, None)
    save()
elif a[:2] == ["image", "inspect"]:
    print("PG_MAJOR=18"); print("PATH=/usr/bin")
elif a[0] == "port":
    print("127.0.0.1:40001"); print("[::1]:40002")
elif a[0] in ("exec", "logs"):
    pass
else:
    sys.exit("fake docker: no " + " ".join(a))
'''


class Harness:
    def __init__(self):
        self.tmp = pathlib.Path(tempfile.mkdtemp(prefix="pg-test-server-"))
        self.bin = self.tmp / "bin"
        self.bin.mkdir()
        docker = self.bin / "docker"
        docker.write_text(FAKE_DOCKER, encoding="utf-8")
        docker.chmod(0o755)
        self.state = self.tmp / "docker.json"

    def env(self, **extra):
        env = {k: v for k, v in os.environ.items() if not k.startswith("FAKE_DOCKER")}
        env.update(PATH=f"{self.bin}:{os.environ['PATH']}", FAKE_DOCKER_STATE=str(self.state), **extra)
        return env

    def run(self, *args, cwd=None, **extra):
        proc = subprocess.Popen(["bash", str(SCRIPT), *args], cwd=cwd or self.tmp, env=self.env(**extra),
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
        try:
            out, err = proc.communicate(timeout=RUN_BOUND)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.communicate()
            raise AssertionError(f"pg-test-server.sh {' '.join(args)} ran past {RUN_BOUND} s") from None
        return proc.returncode, out, err

    def docker(self):
        return json.loads(self.state.read_text()) if self.state.exists() else {"containers": {}, "networks": {}}

    def add(self, kind, ident, labels):
        st = self.docker()
        st.setdefault("runs", 0)
        st[kind][ident] = {"labels": labels}
        self.state.write_text(json.dumps(st))

    def close(self):
        shutil.rmtree(self.tmp, ignore_errors=True)


class Labels(unittest.TestCase):
    def setUp(self):
        self.h = Harness()
        self.addCleanup(self.h.close)
        self.dir = self.h.tmp / "pg"

    def start(self, **extra):
        return self.h.run("start", "postgres:18", str(self.dir), **extra)

    def test_success_every_container_carries_its_dir(self):
        rc, _, err = self.start()
        self.assertEqual(rc, 0, err)
        cs = self.h.docker()["containers"]
        self.assertEqual(len(cs), 3, cs)
        self.assertEqual({c["labels"].get(LABEL) for c in cs.values()}, {str(self.dir)})

    def test_success_the_network_carries_its_dir(self):
        self.start()
        nets = self.h.docker()["networks"]
        self.assertEqual([n["labels"].get(LABEL) for n in nets.values()], [str(self.dir)])

    def test_success_each_carries_its_start_time(self):
        before = int(time.time())
        self.start()
        st = self.h.docker()
        for item in [*st["containers"].values(), *st["networks"].values()]:
            self.assertGreaterEqual(int(item["labels"][f"{LABEL}.started"]), before, item)

    def test_success_stop_still_removes_all_it_started(self):
        self.start()
        rc, _, err = self.h.run("stop", str(self.dir))
        st = self.h.docker()
        self.assertEqual((rc, st["containers"], st["networks"], self.dir.exists()), (0, {}, {}, False), err)

    def test_edge_a_relative_dir_is_labeled_absolute(self):
        rc, _, err = self.h.run("start", "postgres:18", "pg", cwd=self.h.tmp)
        self.assertEqual(rc, 0, err)
        labels = {c["labels"].get(LABEL) for c in self.h.docker()["containers"].values()}
        self.assertEqual(labels, {str(self.h.tmp / "pg")})

    def test_failure_a_start_killed_after_its_first_run_leaves_only_labeled_containers(self):
        rc, _, _ = self.start(FAKE_DOCKER_KILL_AFTER_RUN="1")
        self.assertNotEqual(rc, 0)
        cs = self.h.docker()["containers"]
        self.assertEqual(len(cs), 1, cs)
        self.assertEqual([c["labels"].get(LABEL) for c in cs.values()], [str(self.dir)])


class Sweep(unittest.TestCase):
    def setUp(self):
        self.h = Harness()
        self.addCleanup(self.h.close)
        self.dir = self.h.tmp / "pg"

    def started(self):
        rc, _, err = self.h.run("start", "postgres:18", str(self.dir))
        self.assertEqual(rc, 0, err)

    def test_success_a_sweep_after_the_dir_is_gone_removes_everything(self):
        self.started()
        shutil.rmtree(self.dir)
        rc, out, err = self.h.run("sweep")
        st = self.h.docker()
        self.assertEqual((rc, st["containers"], st["networks"]), (0, {}, {}), err)
        self.assertEqual(out.count("removed container"), 3, out)
        self.assertEqual(out.count("removed network"), 1, out)

    def test_success_the_sweep_names_the_dir_and_why(self):
        self.started()
        shutil.rmtree(self.dir)
        _, out, _ = self.h.run("sweep")
        self.assertIn(f"({self.dir} is gone)", out)

    def test_success_older_than_removes_a_live_dirs_old_containers(self):
        old = str(int(time.time()) - 7200)
        self.h.add("containers", "old1", {LABEL: str(self.dir), f"{LABEL}.started": old})
        self.dir.mkdir()
        rc, out, err = self.h.run("sweep", "--older-than", "3600")
        self.assertEqual((rc, self.h.docker()["containers"]), (0, {}), err)
        self.assertIn("older than 3600 s", out)

    def test_success_a_killed_start_is_swept_once_its_dir_is_gone(self):
        self.h.run("start", "postgres:18", str(self.dir), FAKE_DOCKER_KILL_AFTER_RUN="2")
        shutil.rmtree(self.dir, ignore_errors=True)
        self.h.run("sweep")
        st = self.h.docker()
        self.assertEqual((st["containers"], st["networks"]), ({}, {}))

    def test_failure_a_sweep_leaves_a_live_dirs_containers_alone(self):
        self.started()
        rc, out, _ = self.h.run("sweep")
        self.assertEqual((rc, len(self.h.docker()["containers"]), out), (0, 3, ""))

    def test_failure_older_than_needs_a_number(self):
        rc, _, err = self.h.run("sweep", "--older-than", "soon")
        self.assertEqual(rc, 1)
        self.assertIn("--older-than takes a number of seconds", err)

    def test_failure_the_usage_names_sweep(self):
        rc, _, err = self.h.run("nonsense")
        self.assertEqual(rc, 1)
        self.assertIn("sweep [--older-than <s>]", err)

    def test_failure_a_young_container_is_kept_under_older_than(self):
        self.h.add("containers", "new1", {LABEL: str(self.dir), f"{LABEL}.started": str(int(time.time()))})
        self.dir.mkdir()
        self.h.run("sweep", "--older-than", "3600")
        self.assertIn("new1", self.h.docker()["containers"])

    def test_edge_nothing_labeled_is_nothing_to_do(self):
        rc, out, err = self.h.run("sweep")
        self.assertEqual((rc, out), (0, ""), err)

    def test_edge_an_unlabeled_container_is_never_touched(self):
        self.h.add("containers", "theirs", {})
        self.h.run("sweep", "--older-than", "0")
        self.assertIn("theirs", self.h.docker()["containers"])

    def test_edge_a_network_alone_whose_dir_is_gone_is_removed(self):
        self.h.add("networks", "vcon-pg-test-x", {LABEL: str(self.h.tmp / "gone"), f"{LABEL}.started": "1"})
        _, out, _ = self.h.run("sweep")
        self.assertEqual(self.h.docker()["networks"], {}, out)

    def test_edge_a_label_without_a_start_time_is_swept_only_when_its_dir_is_gone(self):
        self.h.add("containers", "nostart", {LABEL: str(self.dir)})
        self.dir.mkdir()
        self.h.run("sweep", "--older-than", "0")
        self.assertIn("nostart", self.h.docker()["containers"])


if __name__ == "__main__":
    unittest.main()
