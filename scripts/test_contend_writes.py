# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/contend_writes.py: the writers scripts/scale-run.sh runs
beside vcon-scale when SCALE_WRITERS is set, so reads are measured while
other clients of the same tenant replace vCons.

Each writer stores one vCon of its own and then replaces it again and
again, each replacement naming the version the one before returned. The
loop is driven here through a fake connection that answers what a test
gives it. scripts/scale-run.sh is run whole too, with a fake vcon-server
(a TLS server with the run's own certificate, answering stores and
replacements) and a fake vcon-scale (which ends once the fake server has
taken some replacements), so the writers' start, their TLS connection,
their stop and their summary are driven through the real script.

Run with: python3 -I scripts/test_contend_writes.py
"""

import importlib.util
import json
import os
import pathlib
import signal
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("contend_writes", HERE / "contend_writes.py")
cw = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cw)

UUID = "0b9c6a3e-2f41-4d5e-9a1b-7c8d9e0f1a2b"


class Fake:
    """A connection whose answers are (status, etag or None), in order."""

    def __init__(self, answers):
        self.answers = list(answers)
        self.sent = []

    def send(self, method, path, body, headers):
        self.sent.append((method, path, body, dict(headers)))
        if not self.answers:
            raise AssertionError("the writer sent more requests than the test answers")
        return self.answers.pop(0)


def stop_after(n):
    """A stop test that answers True once it has been asked `n` times."""
    asked = [0]

    def stop():
        asked[0] += 1
        return asked[0] > n

    return stop


class Clock:
    """A clock that moves `step` seconds each time it is read."""

    def __init__(self, step=0.001):
        self.now = 0.0
        self.step = step

    def __call__(self):
        self.now += self.step
        return self.now


class Loop(unittest.TestCase):
    def test_creates_then_replaces_naming_each_returned_version(self):
        fake = Fake([(201, '"v1"'), (200, '"v2"'), (200, '"v3"')])
        done = cw.write_loop(fake.send, UUID, stop_after(2), Clock(), "k")
        self.assertEqual(done.writes, 3, "one store and two replacements")
        self.assertIsNone(done.error, "no request failed")
        methods = [(m, p) for m, p, _, _ in fake.sent]
        self.assertEqual(
            methods,
            [("POST", "/vcons"), ("PUT", "/vcons/" + UUID), ("PUT", "/vcons/" + UUID)],
            "a store, then replacements of the same vCon",
        )
        self.assertNotIn("If-Match", fake.sent[0][3], "a store names no version")
        self.assertEqual(fake.sent[1][3]["If-Match"], '"v1"', "the first replacement names the stored version")
        self.assertEqual(fake.sent[2][3]["If-Match"], '"v2"', "each next one names the version the one before returned")

    def test_every_request_carries_the_key_and_the_vcon_media_type(self):
        fake = Fake([(201, '"v1"'), (200, '"v2"')])
        cw.write_loop(fake.send, UUID, stop_after(1), Clock(), "secret-token")
        for _, _, _, headers in fake.sent:
            self.assertEqual(headers["Authorization"], "Bearer secret-token", "the key is sent as a bearer token")
            self.assertEqual(headers["Content-Type"], "application/vcon", "the body is a vCon")

    def test_each_body_is_a_vcon_with_the_writers_uuid_and_a_new_subject(self):
        fake = Fake([(201, '"v1"'), (200, '"v2"'), (200, '"v3"')])
        cw.write_loop(fake.send, UUID, stop_after(2), Clock(), "k")
        bodies = [json.loads(body) for _, _, body, _ in fake.sent]
        self.assertTrue(all(b["uuid"] == UUID for b in bodies), "every body names the writer's vCon")
        subjects = [b["subject"] for b in bodies]
        self.assertEqual(len(set(subjects)), 3, f"each write changes the vCon: {subjects}")

    def test_a_stop_before_the_first_replacement_leaves_the_store_alone(self):
        fake = Fake([(201, '"v1"')])
        done = cw.write_loop(fake.send, UUID, stop_after(0), Clock(), "k")
        self.assertEqual(done.writes, 1, "only the store")
        self.assertEqual(len(fake.sent), 1, "no replacement was sent")

    def test_a_refused_store_ends_the_writer_with_the_status(self):
        fake = Fake([(503, None)])
        done = cw.write_loop(fake.send, UUID, stop_after(5), Clock(), "k")
        self.assertEqual(done.writes, 0, "nothing was written")
        self.assertIn("503", done.error, f"the error names the status: {done.error}")
        self.assertIn("POST", done.error, f"the error names the request: {done.error}")

    def test_a_refused_replacement_ends_the_writer_after_the_writes_before_it(self):
        fake = Fake([(201, '"v1"'), (200, '"v2"'), (412, None)])
        done = cw.write_loop(fake.send, UUID, stop_after(10), Clock(), "k")
        self.assertEqual(done.writes, 2, "the store and one replacement")
        self.assertIn("412", done.error, f"the error names the status: {done.error}")
        self.assertEqual(len(fake.sent), 3, "no request after the refused one")

    def test_an_answer_without_a_version_ends_the_writer(self):
        fake = Fake([(201, None)])
        done = cw.write_loop(fake.send, UUID, stop_after(5), Clock(), "k")
        self.assertIn("ETag", done.error, f"the error says the version is missing: {done.error}")
        self.assertEqual(len(fake.sent), 1, "no replacement without a version to name")

    def test_a_connection_error_ends_the_writer_with_its_text(self):
        def broken(method, path, body, headers):
            raise OSError("connection reset")

        done = cw.write_loop(broken, UUID, stop_after(5), Clock(), "k")
        self.assertEqual(done.writes, 0, "nothing was written")
        self.assertIn("connection reset", done.error, f"the error carries the cause: {done.error}")

    def test_each_write_has_its_latency_from_the_clock(self):
        fake = Fake([(201, '"v1"'), (200, '"v2"')])
        done = cw.write_loop(fake.send, UUID, stop_after(1), Clock(step=0.002), "k")
        self.assertEqual(len(done.latencies), 2, "one latency per write")
        for ms in done.latencies:
            self.assertAlmostEqual(ms, 2.0, places=6, msg="the time between the reads around the request, in ms")


class Rated(unittest.TestCase):
    """A writer of a rated tenant (--rated) waits a 429's Retry-After and
    sends the same request again, counting each refusal."""

    def test_a_rated_writer_waits_the_retry_after_and_sends_again(self):
        fake = Fake([(201, '"v1"'), (429, None, "2"), (200, '"v2"')])
        slept = []
        # The stop is asked after each write and after each refusal.
        done = cw.write_loop(fake.send, UUID, stop_after(2), Clock(), "k", rated=True, sleep=slept.append)
        self.assertIsNone(done.error, f"a 429 does not end a rated writer: {done.error}")
        self.assertEqual(done.writes, 2, "the store and the replacement taken after the wait")
        self.assertEqual(done.refused, 1, "one refusal counted")
        self.assertEqual(slept, [2.0], "the Retry-After seconds")
        self.assertEqual(fake.sent[2][3]["If-Match"], '"v1"', "the same replacement is sent again")

    def test_a_429_without_retry_after_waits_one_second(self):
        fake = Fake([(429, None), (201, '"v1"')])
        slept = []
        done = cw.write_loop(fake.send, UUID, stop_after(1), Clock(), "k", rated=True, sleep=slept.append)
        self.assertEqual(slept, [1.0], "one second when the server names no wait")
        self.assertEqual((done.writes, done.refused), (1, 1), "then the store")

    def test_an_unrated_writer_ends_on_a_429(self):
        fake = Fake([(429, None, "1")])
        done = cw.write_loop(fake.send, UUID, stop_after(5), Clock(), "k")
        self.assertIn("429", done.error, f"without --rated a refusal ends the writer: {done.error}")

    def test_a_refused_request_has_no_latency(self):
        fake = Fake([(429, None, "1"), (429, None, "1"), (201, '"v1"')])
        done = cw.write_loop(fake.send, UUID, stop_after(2), Clock(), "k", rated=True, sleep=lambda s: None)
        self.assertEqual(len(done.latencies), 1, "only the taken write is timed")
        self.assertEqual(done.refused, 2, "both refusals counted")

    def test_a_stop_during_refusals_ends_the_writer_without_an_error(self):
        fake = Fake([(201, '"v1"'), (429, None, "1")])
        done = cw.write_loop(fake.send, UUID, stop_after(1), Clock(), "k", rated=True, sleep=lambda s: None)
        self.assertIsNone(done.error, "stopped, not failed")
        self.assertEqual((done.writes, done.refused), (1, 1), "the store, then one refusal")
        self.assertEqual(len(fake.sent), 2, "no request after the stop")

    def test_the_summary_adds_the_refusals(self):
        a = cw.Done(writes=3, latencies=[1.0], error=None, refused=4)
        b = cw.Done(writes=1, latencies=[2.0], error=None)
        self.assertEqual(cw.summary([a, b], seconds=1.0)["refused"], 4, "every writer's refusals")

    def test_rated_is_read_from_the_command_line(self):
        base = ["--port", "1", "--ca", "c", "--key-file", "k", "--stop", "s", "--out", "o"]
        self.assertFalse(cw.parse(base).rated, "off by default")
        self.assertTrue(cw.parse(base + ["--rated"]).rated, "on with the flag")


class Summary(unittest.TestCase):
    def test_percentiles_are_nearest_rank(self):
        values = [float(v) for v in range(1, 101)]
        self.assertEqual(cw.percentile(values, 50), 50.0, "the 50th of 100 ranked values")
        self.assertEqual(cw.percentile(values, 99), 99.0, "the 99th of 100 ranked values")
        self.assertEqual(cw.percentile([7.0], 99), 7.0, "one value is every percentile")

    def test_percentile_of_no_values_is_none(self):
        self.assertIsNone(cw.percentile([], 50), "no writes have no latency")

    def test_percentile_does_not_depend_on_the_order(self):
        self.assertEqual(cw.percentile([3.0, 1.0, 2.0], 50), 2.0, "values are ranked first")

    def test_summary_adds_the_writers(self):
        a = cw.Done(writes=3, latencies=[1.0, 2.0, 3.0], error=None)
        b = cw.Done(writes=1, latencies=[4.0], error=None)
        s = cw.summary([a, b], seconds=2.0)
        self.assertEqual(s["writers"], 2, "two writers")
        self.assertEqual(s["writes"], 4, "every write counted")
        self.assertEqual(s["writes_per_s"], 2.0, "writes over the time the writers ran")
        self.assertEqual(s["p50_ms"], 2.0, "latency over all writers")
        self.assertEqual(s["p99_ms"], 4.0, "the largest of four at the 99th")
        self.assertEqual(s["errors"], [], "no writer failed")

    def test_summary_lists_each_failed_writer(self):
        a = cw.Done(writes=0, latencies=[], error="POST /vcons: 503")
        s = cw.summary([a], seconds=1.0)
        self.assertEqual(s["errors"], ["POST /vcons: 503"], "the error of each writer that stopped")

    def test_summary_of_no_time_has_no_rate(self):
        s = cw.summary([cw.Done(writes=0, latencies=[], error=None)], seconds=0.0)
        self.assertIsNone(s["writes_per_s"], "no rate without elapsed time")


class StopFile(unittest.TestCase):
    def test_stops_once_the_file_exists(self):
        with tempfile.TemporaryDirectory() as d:
            flag = pathlib.Path(d) / "stop"
            stop = cw.stop_when_exists(flag)
            self.assertFalse(stop(), "the file is not there yet")
            flag.touch()
            self.assertTrue(stop(), "the file is there")


class Args(unittest.TestCase):
    def test_refuses_no_writers(self):
        with self.assertRaises(SystemExit, msg="zero writers is refused"):
            cw.parse(["--port", "1", "--ca", "c", "--key-file", "k", "--stop", "s", "--out", "o", "--writers", "0"])

    def test_reads_every_option(self):
        a = cw.parse(["--port", "8443", "--ca", "c.pem", "--key-file", "k", "--stop", "s", "--out", "o", "--writers", "2"])
        self.assertEqual((a.port, a.ca, a.key_file, a.stop, a.out, a.writers), (8443, "c.pem", "k", "s", "o", 2), "each option kept")


FAKE_SERVER = textwrap.dedent(
    '''\
    #!/usr/bin/env python3
    """A stand-in for vcon-server: `tenant create`, `key create`, and a
    `serve` that answers stores and replacements over TLS with the run's
    certificate. Each replacement's count goes to $FAKE_DIR/puts."""
    import http.server, json, os, pathlib, ssl, sys, threading, time
    args = sys.argv[1:]
    rec = pathlib.Path(os.environ["FAKE_DIR"])
    config = args[args.index("--config") + 1]
    if args[0] == "tenant":
        if args[1] == "create":
            with open(rec / "tenants", "a") as f:
                f.write(args[2] + "\\n")
        with open(rec / "tenant-calls", "a") as calls:
            calls.write(" ".join(args[: args.index("--config")]) + "\\n")
        print(json.dumps({"id": "00112233445566778899aabbccddeeff"}))
        sys.exit(0)
    if args[0] == "key":
        print(json.dumps({"token": "fake-token"}))
        sys.exit(0)
    if args[0] != "serve":
        sys.exit(2)
    text = pathlib.Path(config).read_text()
    (rec / "config.toml").write_text(text)
    def value(name):
        line = [l for l in text.splitlines() if l.startswith(name + " = ")][0]
        return line.split(" = ", 1)[1].strip('"')
    fail_put = os.environ.get("FAKE_FAIL_PUT") == "1"
    lock = threading.Lock()
    puts = [0]
    def event(text):
        with lock, open(rec / "events", "a") as f:
            f.write("%.3f %s\\n" % (time.monotonic(), text))
    class Handler(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        def setup(self):
            super().setup()
            event("connection from port %d" % self.client_address[1])
        def parse_request(self):
            ok = super().parse_request()
            event("request %s %s from port %d" % (self.command, self.path, self.client_address[1]))
            return ok
        def answer(self, status, tag):
            event("answer %d to port %d" % (status, self.client_address[1]))
            self.send_response(status)
            if tag:
                self.send_header("ETag", tag)
            self.send_header("Content-Length", "0")
            self.end_headers()
        def well_formed(self):
            data = self.rfile.read(int(self.headers["Content-Length"]))
            return (
                self.headers.get("Authorization") == "Bearer fake-token"
                and self.headers.get("Content-Type") == "application/vcon"
                and bool(json.loads(data)["uuid"])
            )
        def do_POST(self):
            self.answer(201 if self.well_formed() else 400, '"v0"')
        def do_PUT(self):
            ok = self.well_formed() and self.headers.get("If-Match", "").startswith('"v')
            with lock:
                puts[0] += 1
                n = puts[0]
                (rec / "puts.tmp").write_text(str(n))
                os.replace(rec / "puts.tmp", rec / "puts")
            if fail_put:
                self.answer(500, None)
            else:
                self.answer(200 if ok else 400, '"v%d"' % n)
        def log_message(self, *args):
            pass
    # The fake ends when its script does, on every path: a script killed
    # with SIGKILL runs no cleanup, and this process is then handed to
    # another parent. It says so in $FAKE_DIR/orphaned, so a script that
    # failed to stop it is still seen.
    parent = os.getppid()
    def watch_parent():
        while os.getppid() == parent:
            time.sleep(0.1)
        event("orphaned")
        with open(rec / "orphaned", "a") as f:
            f.write("server\\n")
        os._exit(0)
    threading.Thread(target=watch_parent, daemon=True).start()
    # A server that takes this long to listen, as one under valgrind does,
    # or a real server that opens every tenant's Store first.
    time.sleep(float(os.environ.get("FAKE_START_DELAY", "0")))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(value("cert"), value("key"))
    server.socket = context.wrap_socket(server.socket, server_side=True)
    (rec / "server.pid.tmp").write_text(str(os.getpid()))
    os.replace(rec / "server.pid.tmp", rec / "server.pid")
    print("INFO serving listen=127.0.0.1:%d" % server.server_address[1], file=sys.stderr, flush=True)
    server.serve_forever()
    '''
)

FAKE_SCALE = textwrap.dedent(
    '''\
    #!/usr/bin/env python3
    """A stand-in for vcon-scale: ends once the fake server has taken
    $FAKE_PUTS replacements (at once for 0), then writes its result file;
    with $FAKE_SCALE_EXIT, fails at once with that code."""
    import os, pathlib, sys, time
    if os.environ.get("FAKE_SCALE_EXIT"):
        sys.exit(int(os.environ["FAKE_SCALE_EXIT"]))
    args = sys.argv[1:]
    out = args[args.index("--out") + 1]
    rec = pathlib.Path(os.environ["FAKE_DIR"])
    # The flags it was given, and with --key-dir each key file's name and
    # key, for the tenant tests: the work directory is gone after the run.
    (rec / "scale.args").write_text("\\n".join(args))
    if "--key-dir" in args:
        keys = pathlib.Path(args[args.index("--key-dir") + 1])
        (rec / "keys").write_text(
            "\\n".join(sorted(p.name + " " + p.read_text().strip() for p in keys.iterdir()))
        )
    want = int(os.environ.get("FAKE_PUTS", "3"))
    deadline = time.monotonic() + 60
    parent = os.getppid()
    (rec / "scale.pid.tmp").write_text(str(os.getpid()))
    os.replace(rec / "scale.pid.tmp", rec / "scale.pid")
    while want > 0:
        if os.getppid() != parent:
            # Its script ended without stopping it.
            with open(rec / "orphaned", "a") as f:
                f.write("scale\\n")
            sys.exit(6)
        puts = rec / "puts"
        if puts.exists() and int(puts.read_text()) >= want:
            break
        if time.monotonic() > deadline:
            sys.exit(5)
        time.sleep(0.01)
    pathlib.Path(out).write_text('{"fake": true}\\n')
    '''
)

SCALE_RUN = HERE / "scale-run.sh"

# How long one run of scale-run.sh may take: a run here takes under 2 s.
DEADLINE = 90

# How long a process may take to end once nothing it serves is left: the
# fake server looks for its parent every 0.1 s.
END_WITHIN = 10


def session_processes(sid):
    """Each process left in session `sid`, as "pid args": a process keeps
    its session when its parent ends and it is handed to pid 1, so this
    finds what a run left behind wherever it was reparented."""
    left = []
    for entry in pathlib.Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text()
            args = (entry / "cmdline").read_bytes().replace(b"\0", b" ").decode(errors="replace").strip()
        except OSError:
            continue  # ended while being read
        # The fields after the command's closing parenthesis: state, ppid,
        # pgrp, session.
        fields = stat.rsplit(")", 1)[1].split()
        if fields[0] != "Z" and int(fields[3]) == sid:
            left.append(f"{entry.name} {args}")
    return left


def running(pid):
    """Whether `pid` is a process that has not ended (a zombie has)."""
    try:
        stat = pathlib.Path(f"/proc/{pid}/stat").read_text()
    except OSError:
        return False
    return stat.rsplit(")", 1)[1].split()[0] != "Z"


def wait_until(predicate, seconds):
    """Polls `predicate` until it holds or `seconds` pass; its last answer."""
    deadline = time.monotonic() + seconds
    while not predicate():
        if time.monotonic() > deadline:
            return predicate()
        time.sleep(0.05)
    return True


class ScaleRun(unittest.TestCase):
    """scripts/scale-run.sh, run whole with the fakes above."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = pathlib.Path(self.tmp.name)
        self.rec = self.dir / "rec"
        self.rec.mkdir()
        self.parent = self.dir / "parent"
        self.parent.mkdir()
        for name, text in (("server", FAKE_SERVER), ("scale", FAKE_SCALE)):
            path = self.dir / name
            path.write_text(text)
            path.chmod(0o755)
        self.out = self.dir / "run.json"
        self.writes = self.dir / "run-writes.json"

    def start_script(self, **env):
        full = dict(os.environ, FAKE_DIR=str(self.rec), SCALE_DISK="test disk")
        for name in (
            "SCALE_WRITERS",
            "SCALE_CATALOG",
            "SCALE_SERVE_WRAP",
            "SCALE_TENANTS",
            "SCALE_START_SECONDS",
            "SCALE_ACTIVE",
            "SCALE_PREPARE",
            "SCALE_PREPARED",
        ):
            full.pop(name, None)
        full.update(env)
        # A session of its own, so the deadline ends the script and every
        # process it started, the fake server and the writers included, and
        # so what a run leaves behind can be found by its session.
        proc = subprocess.Popen(
            [str(SCALE_RUN), str(self.dir / "server"), str(self.dir / "scale"), "10", str(self.out), str(self.parent)],
            env=full,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            start_new_session=True,
        )
        # Whatever a test does to the run, nothing of its session outlives
        # the test. Cleanups run last in, first out: this one after the
        # test's own and before the temporary directory's (setUp).
        self.addCleanup(self.end_session, proc.pid)
        return proc

    def end_session(self, sid):
        try:
            os.killpg(sid, signal.SIGKILL)
        except ProcessLookupError:
            pass

    def assert_nothing_left(self, sid, orphans=()):
        """No process of the run's session is left once its script ended,
        and the fakes that ended by their own watch, because their script
        had ended without stopping them, are `orphans` (default none)."""
        self.assertTrue(
            wait_until(lambda: not session_processes(sid), END_WITHIN),
            f"processes of the run outlived scale-run.sh: {session_processes(sid)}",
        )
        orphaned = self.rec / "orphaned"
        self.assertEqual(
            sorted(orphaned.read_text().split()) if orphaned.exists() else [],
            sorted(orphans),
            "the fakes that ended because their script had ended without stopping them",
        )

    def server_pid(self):
        """The fake server's pid, once it listens."""
        pid = self.rec / "server.pid"
        self.assertTrue(wait_until(pid.exists, DEADLINE), "the fake server never listened")
        return int(pid.read_text())

    def run_script(self, **env):
        proc = self.start_script(**env)
        try:
            out, err = proc.communicate(timeout=DEADLINE)
        except subprocess.TimeoutExpired:
            left = subprocess.run(
                ["ps", "-o", "pid,ppid,stat,args", "-s", str(proc.pid)], capture_output=True, text=True
            ).stdout
            os.killpg(proc.pid, signal.SIGKILL)
            out, err = proc.communicate()
            events = self.rec / "events"
            self.fail(
                f"scale-run.sh did not end in {DEADLINE} s; its stderr: {err!r}; still running:\n{left}"
                "the fake server's events:\n" + (events.read_text() if events.exists() else "(none)")
            )
        self.assert_nothing_left(proc.pid)
        return subprocess.CompletedProcess(proc.args, proc.returncode, out, err)

    def test_the_fakes_of_a_script_that_was_killed_end_by_themselves(self):
        # SIGKILL runs no trap: the script's cleanup never stops its server.
        # FAKE_PUTS no run reaches keeps vcon-scale, and so the run, going.
        proc = self.start_script(FAKE_PUTS="1000000")
        server = self.server_pid()
        scale = self.rec / "scale.pid"
        self.assertTrue(wait_until(scale.exists, DEADLINE), "the fake vcon-scale never started")
        os.kill(proc.pid, signal.SIGKILL)
        # Not communicate(): a server left running holds the output pipes.
        proc.wait(timeout=DEADLINE)
        self.assertTrue(
            wait_until(lambda: not running(server), END_WITHIN),
            f"the fake server {server} outlived its killed script by {END_WITHIN} s",
        )
        self.assert_nothing_left(proc.pid, orphans=("scale", "server"))

    def test_a_hangup_stops_the_server_and_deletes_the_work(self):
        # bash runs the EXIT trap when a signal it does not trap ends it.
        proc = self.start_script(FAKE_PUTS="1000000")
        server = self.server_pid()
        scale = self.rec / "scale.pid"
        self.assertTrue(wait_until(scale.exists, DEADLINE), "the fake vcon-scale started")
        os.kill(proc.pid, signal.SIGHUP)
        proc.communicate(timeout=DEADLINE)
        self.assertEqual(proc.returncode, -signal.SIGHUP, "the hang-up ended the script")
        self.assertFalse(running(server), "the script's cleanup stopped its server")
        self.assertEqual(list(self.parent.iterdir()), [], "the work directory is gone")
        self.assert_nothing_left(proc.pid)

    def test_a_terminate_ends_the_run_at_once_and_stops_everything(self):
        # A trapped signal waits for the foreground command to end, so
        # vcon-scale must not be one.
        proc = self.start_script(SCALE_WRITERS="1", FAKE_PUTS="1000000")
        self.server_pid()
        scale = self.rec / "scale.pid"
        self.assertTrue(wait_until(scale.exists, DEADLINE), "the fake vcon-scale started")
        os.kill(proc.pid, signal.SIGTERM)
        self.assertTrue(
            wait_until(lambda: proc.poll() is not None, END_WITHIN),
            f"the script ended within {END_WITHIN} s of SIGTERM",
        )
        proc.communicate(timeout=DEADLINE)
        self.assertEqual(proc.returncode, 143, "the script ends through its TERM trap")
        self.assertEqual(list(self.parent.iterdir()), [], "the work directory is gone")
        self.assert_nothing_left(proc.pid)

    def test_a_reader_gone_stops_the_server_and_deletes_the_work(self):
        # The run's output has no reader once its caller ended, and the
        # script writes to it when vcon-scale fails.
        proc = self.start_script(FAKE_PUTS="1000000", FAKE_SCALE_EXIT="5")
        proc.stdout.close()
        proc.stderr.close()
        self.assertTrue(wait_until(lambda: proc.poll() is not None, DEADLINE), "the script ended")
        self.assertNotEqual(proc.returncode, 0, "the failed run fails")
        self.assertEqual(list(self.parent.iterdir()), [], "the work directory is gone")
        self.assert_nothing_left(proc.pid)

    def test_the_session_reader_finds_a_process_left_in_a_session(self):
        child = subprocess.Popen(["sleep", "30"], start_new_session=True)
        self.addCleanup(child.wait)
        self.addCleanup(child.kill)
        self.assertEqual(len(session_processes(child.pid)), 1, "the sleep is its session's one process")
        child.kill()
        child.wait()
        self.assertEqual(session_processes(child.pid), [], "an ended process is not listed")

    def test_writers_replace_vcons_while_the_run_goes_on(self):
        done = self.run_script(SCALE_WRITERS="2", FAKE_PUTS="6")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertTrue(self.out.exists(), "vcon-scale wrote its result")
        result = json.loads(self.writes.read_text())
        self.assertEqual(result["writers"], 2, f"two writers ran: {result}")
        self.assertGreaterEqual(result["writes"], 8, f"two stores and at least six replacements: {result}")
        self.assertEqual(result["errors"], [], f"no writer failed: {result}")
        self.assertIsNotNone(result["p99_ms"], f"the writes' latency is reported: {result}")

    def test_without_writers_no_writer_runs(self):
        done = self.run_script(FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertFalse(self.writes.exists(), "no writers' summary without SCALE_WRITERS")
        self.assertFalse((self.rec / "puts").exists(), "no replacement was sent")

    def test_a_failed_writer_fails_the_run(self):
        # Each writer ends at its first refused replacement: two in all.
        done = self.run_script(SCALE_WRITERS="2", FAKE_FAIL_PUT="1", FAKE_PUTS="2")
        self.assertNotEqual(done.returncode, 0, "a writer that failed fails the run")
        self.assertIn("500", done.stderr, f"the writer's error is shown: {done.stderr}")
        result = json.loads(self.writes.read_text())
        self.assertEqual(len(result["errors"]), 2, f"each writer's error is in the summary: {result}")

    def test_a_writer_count_that_is_not_a_number_is_refused(self):
        done = self.run_script(SCALE_WRITERS="two", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("SCALE_WRITERS", done.stderr, f"the message names the variable: {done.stderr}")
        self.assertFalse((self.rec / "config.toml").exists(), "no server was started")

    def test_tenants_spread_the_run_over_a_key_file_each(self):
        done = self.run_script(SCALE_TENANTS="3", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        args = (self.rec / "scale.args").read_text().split("\n")
        self.assertIn("--key-dir", args, f"the keys go as a directory: {args}")
        self.assertNotIn("--key-file", args, f"not as one file: {args}")
        self.assertEqual(
            (self.rec / "keys").read_text().split("\n"),
            ["000001.key fake-token", "000002.key fake-token", "000003.key fake-token"],
            "one key file a tenant, in name order",
        )

    def test_one_tenant_is_the_default_and_takes_a_key_file(self):
        done = self.run_script(FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        args = (self.rec / "scale.args").read_text().split("\n")
        self.assertIn("--key-file", args, f"one key file: {args}")
        self.assertFalse((self.rec / "keys").exists(), "no key directory")

    def test_a_tenant_count_that_is_not_a_number_is_refused(self):
        done = self.run_script(SCALE_TENANTS="three", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("SCALE_TENANTS", done.stderr, f"the message names the variable: {done.stderr}")
        self.assertFalse((self.rec / "config.toml").exists(), "no server was started")

    def test_a_tenant_count_of_zero_is_refused(self):
        done = self.run_script(SCALE_TENANTS="0", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("above 0", done.stderr, f"the message says why: {done.stderr}")

    def prepared(self, tenants):
        """A directory SCALE_PREPARE made with `tenants` tenants, and the
        fake's records cleared, so a later run's are its own."""
        where = self.dir / "prepared"
        done = self.run_script(SCALE_TENANTS=str(tenants), SCALE_PREPARE=str(where), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the preparation passes: {done.stderr}")
        for made in self.rec.iterdir():
            made.unlink()
        return where

    def listing(self, where):
        return sorted(str(p.relative_to(where)) for p in where.rglob("*"))

    def test_a_preparation_makes_the_runs_files_and_serves_nothing(self):
        where = self.dir / "prepared"
        done = self.run_script(SCALE_TENANTS="3", SCALE_PREPARE=str(where), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the preparation passes: {done.stderr}")
        # No certificate: it is made for a day, and each run makes its own.
        # Found on 2026-11-30: a preparation of 11-27 served a certificate
        # that had expired, and every request of the run failed.
        self.assertEqual(
            self.listing(where),
            ["data", "keys", "keys/000001.key", "keys/000002.key", "keys/000003.key", "master.key"],
            "the data directory, the master key and a key file a tenant",
        )
        self.assertEqual(len((self.rec / "tenants").read_text().split()), 3, "three tenants made")
        self.assertFalse((self.rec / "config.toml").exists(), "no server was started")
        self.assertFalse((self.rec / "scale.args").exists(), "vcon-scale did not run")
        self.assertEqual(list(self.parent.iterdir()), [], "the work directory is gone")

    def test_a_preparation_is_left_read_only(self):
        where = self.prepared(2)
        for path in [where, where / "data", where / "keys", where / "keys" / "000001.key"]:
            self.assertFalse(os.access(path, os.W_OK), f"{path} cannot be written")

    def test_a_preparation_makes_every_tenants_key_whatever_the_active_count(self):
        where = self.dir / "prepared"
        done = self.run_script(SCALE_TENANTS="3", SCALE_ACTIVE="1", SCALE_PREPARE=str(where), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the preparation passes: {done.stderr}")
        self.assertEqual(
            sorted(p.name for p in (where / "keys").iterdir()),
            ["000001.key", "000002.key", "000003.key"],
            "a key a tenant, so any active count can run it",
        )

    def test_a_prepared_run_makes_no_tenant_and_stores_into_every_one(self):
        where = self.prepared(3)
        done = self.run_script(SCALE_PREPARED=str(where), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertFalse((self.rec / "tenants").exists(), "no tenant was made")
        args = (self.rec / "scale.args").read_text().split("\n")
        self.assertIn("--key-dir", args, f"the keys go as a directory: {args}")
        self.assertEqual(
            (self.rec / "keys").read_text().split("\n"),
            ["000001.key fake-token", "000002.key fake-token", "000003.key fake-token"],
            "every prepared tenant's key",
        )

    def test_a_prepared_run_with_active_tenants_takes_the_first_keys(self):
        where = self.prepared(3)
        done = self.run_script(SCALE_PREPARED=str(where), SCALE_ACTIVE="2", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertEqual(
            (self.rec / "keys").read_text().split("\n"),
            ["000001.key fake-token", "000002.key fake-token"],
            "the first two keys only",
        )

    def test_a_prepared_run_serves_a_copy_and_leaves_the_preparation_as_it_was(self):
        where = self.prepared(2)
        before = self.listing(where)
        done = self.run_script(SCALE_PREPARED=str(where), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        config = (self.rec / "config.toml").read_text()
        data_dir = [l for l in config.splitlines() if l.startswith("data_dir = ")][0]
        self.assertNotIn(str(where), data_dir, f"the server's data is a copy: {data_dir}")
        self.assertIn(str(self.parent), data_dir, f"in the run's work directory: {data_dir}")
        self.assertEqual(self.listing(where), before, "the preparation is unchanged")
        self.assertEqual(list(self.parent.iterdir()), [], "the copy is gone")

    def test_a_preparation_of_one_tenant_runs(self):
        where = self.prepared(1)
        done = self.run_script(SCALE_PREPARED=str(where), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertEqual((self.rec / "keys").read_text().split("\n"), ["000001.key fake-token"], "one key")

    def test_a_few_active_tenants_of_a_large_preparation_run(self):
        # Found on 2026-11-27: with 1,000 prepared tenants and SCALE_ACTIVE=64
        # the run ended at once with status 141: the key list was cut short
        # by `head` under pipefail, and `sort` got SIGPIPE.
        # A preparation of one tenant, its certificates real, given 1,999
        # more key files: a list of paths longer than a pipe holds.
        where = self.prepared(1)
        (where / "keys").chmod(0o755)
        for i in range(2, 2001):
            (where / "keys" / f"{i:06d}.key").write_text("fake-token")
        done = self.run_script(SCALE_PREPARED=str(where), SCALE_ACTIVE="2", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertEqual(
            (self.rec / "keys").read_text().split("\n"),
            ["000001.key fake-token", "000002.key fake-token"],
            "the first two of 2,000 keys",
        )

    def test_a_prepared_run_that_stops_while_copying_leaves_nothing(self):
        # Found on 2026-11-27: a copy of the read-only data directory that
        # stopped before it was made writable stayed in the parent.
        where = self.prepared(2)
        # A data directory with something in it, as a real server's has,
        # read-only like the rest, and a file in it that cannot be read, so
        # the copy stops part way.
        for path in (where, where / "data"):
            path.chmod(0o755)
        (where / "data" / "tenants").mkdir()
        (where / "data" / "tenants" / "catalog").write_text("x")
        (where / "data" / "tenants" / "unreadable").write_text("x")
        (where / "data" / "tenants" / "unreadable").chmod(0o000)
        for path in (where / "data" / "tenants" / "catalog", where / "data" / "tenants", where / "data"):
            path.chmod(0o555 if path.is_dir() else 0o444)
        done = self.run_script(SCALE_PREPARED=str(where), FAKE_PUTS="0")
        self.assertNotEqual(done.returncode, 0, f"the copy fails: {done.stderr}")
        self.assertEqual(list(self.parent.iterdir()), [], "the work directory is gone, the copy with it")

    def test_a_prepared_directory_that_is_not_there_is_refused(self):
        done = self.run_script(SCALE_PREPARED=str(self.dir / "none"), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("SCALE_PREPARED", done.stderr, f"the message names the variable: {done.stderr}")
        self.assertFalse((self.rec / "config.toml").exists(), "no server was started")

    def test_a_preparation_into_a_directory_that_exists_is_refused(self):
        done = self.run_script(SCALE_PREPARE=str(self.parent), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("SCALE_PREPARE", done.stderr, f"the message names the variable: {done.stderr}")
        self.assertFalse((self.rec / "tenants").exists(), "no tenant was made")

    def test_preparing_and_running_a_preparation_at_once_is_refused(self):
        where = self.prepared(1)
        done = self.run_script(SCALE_PREPARE=str(self.dir / "other"), SCALE_PREPARED=str(where), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("SCALE_PREPARED", done.stderr, f"the message names both: {done.stderr}")
        self.assertFalse((self.dir / "other").exists(), "nothing prepared")

    def test_a_tenant_count_other_than_the_preparations_is_refused(self):
        where = self.prepared(2)
        done = self.run_script(SCALE_PREPARED=str(where), SCALE_TENANTS="3", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("2 tenants", done.stderr, f"the message names the preparation's count: {done.stderr}")
        self.assertFalse((self.rec / "config.toml").exists(), "no server was started")

    def test_the_active_tenants_take_the_stores_and_the_rest_are_only_made(self):
        done = self.run_script(SCALE_TENANTS="4", SCALE_ACTIVE="2", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertEqual(
            (self.rec / "tenants").read_text().split("\n")[:-1],
            ["scale", "scale-2", "scale-3", "scale-4"],
            "every tenant is made",
        )
        self.assertEqual(
            (self.rec / "keys").read_text().split("\n"),
            ["000001.key fake-token", "000002.key fake-token"],
            "only the active tenants have a key file",
        )

    def test_every_tenant_is_active_unless_set(self):
        done = self.run_script(SCALE_TENANTS="3", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertEqual(len((self.rec / "keys").read_text().split("\n")), 3, "a key file a tenant")

    def test_as_many_active_as_tenants_is_every_tenant(self):
        done = self.run_script(SCALE_TENANTS="3", SCALE_ACTIVE="3", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertEqual(len((self.rec / "keys").read_text().split("\n")), 3, "a key file a tenant")

    def test_more_active_tenants_than_tenants_are_refused(self):
        done = self.run_script(SCALE_TENANTS="2", SCALE_ACTIVE="3", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("SCALE_ACTIVE", done.stderr, f"the message names the variable: {done.stderr}")
        self.assertFalse((self.rec / "config.toml").exists(), "no server was started")

    def test_an_active_count_that_is_not_a_number_is_refused(self):
        done = self.run_script(SCALE_TENANTS="2", SCALE_ACTIVE="all", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("SCALE_ACTIVE", done.stderr, f"the message names the variable: {done.stderr}")

    def test_an_active_count_of_zero_is_refused(self):
        done = self.run_script(SCALE_TENANTS="2", SCALE_ACTIVE="0", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("above 0", done.stderr, f"the message says why: {done.stderr}")

    def test_a_server_that_takes_more_than_ten_seconds_to_listen_is_waited_for(self):
        # Found on 2026-11-27: a server with 1,000 tenants opens every
        # tenant's Store before it listens, and the script gave up after a
        # fixed 10 s ("the server never said where it listens").
        done = self.run_script(FAKE_START_DELAY="11", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes once the server listens: {done.stderr}")
        self.assertTrue((self.rec / "scale.args").exists(), "vcon-scale ran against the server")

    def test_a_start_bound_of_zero_is_refused(self):
        done = self.run_script(SCALE_START_SECONDS="0", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("above 0", done.stderr, f"the message says why: {done.stderr}")
        self.assertFalse((self.rec / "config.toml").exists(), "no server was started")
    def test_a_rated_neighbor_writes_in_a_tenant_of_its_own(self):
        done = self.run_script(SCALE_NEIGHBOR_WRITERS="1", SCALE_NEIGHBOR_RATE="5", FAKE_PUTS="3")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        result = json.loads((self.dir / "run-neighbor.json").read_text())
        self.assertEqual(result["writers"], 1, f"one neighbor writer ran: {result}")
        self.assertEqual(result["errors"], [], f"it did not fail: {result}")
        self.assertIn("refused", result, f"its refusals are counted: {result}")
        calls = (self.rec / "tenant-calls").read_text().splitlines()
        self.assertEqual(
            calls,
            [
                "tenant create scale",
                "tenant create neighbor",
                "tenant limits 00112233445566778899aabbccddeeff --rate 5",
            ],
            "the neighbor's own tenant, then its own rate",
        )
        self.assertFalse(self.writes.exists(), "the measured tenant's writers did not run")

    def test_a_neighbor_without_a_rate_keeps_the_servers_limits(self):
        done = self.run_script(SCALE_NEIGHBOR_WRITERS="1", FAKE_PUTS="2")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        calls = (self.rec / "tenant-calls").read_text()
        self.assertNotIn("tenant limits", calls, f"no limit of its own: {calls}")

    def test_a_neighbor_rate_that_is_not_a_number_is_refused(self):
        done = self.run_script(SCALE_NEIGHBOR_WRITERS="1", SCALE_NEIGHBOR_RATE="fast", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("SCALE_NEIGHBOR_RATE", done.stderr, f"the message names the variable: {done.stderr}")
        self.assertFalse((self.rec / "config.toml").exists(), "no server was started")

    def test_a_neighbor_count_that_is_not_a_number_is_refused(self):
        done = self.run_script(SCALE_NEIGHBOR_WRITERS="many", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"refused as a usage error: {done.stderr}")
        self.assertIn("SCALE_NEIGHBOR_WRITERS", done.stderr, f"the message names the variable: {done.stderr}")

    def test_the_catalog_file_is_added_to_the_servers_configuration(self):
        catalog = self.dir / "catalog.toml"
        catalog.write_text('[catalog]\nbackend = "postgres"\n')
        done = self.run_script(SCALE_CATALOG=str(catalog), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        config = (self.rec / "config.toml").read_text()
        self.assertTrue(config.endswith('[catalog]\nbackend = "postgres"\n'), f"the section ends the configuration: {config}")
        self.assertIn("[tls]", config, f"the run's own sections are kept: {config}")

    def wrapper(self):
        """A SCALE_SERVE_WRAP that records its arguments, then runs them."""
        path = self.dir / "wrap"
        path.write_text('#!/usr/bin/env bash\nprintf "%s\\n" "$@" > "$FAKE_DIR/wrapped"\nexec "$@"\n')
        path.chmod(0o755)
        return path

    def test_the_server_is_started_through_the_wrapper_with_its_arguments_whole(self):
        done = self.run_script(SCALE_SERVE_WRAP=str(self.wrapper()), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        wrapped = (self.rec / "wrapped").read_text().splitlines()
        self.assertEqual(wrapped[0], str((self.dir / "server").resolve()), f"the server first: {wrapped}")
        self.assertEqual(wrapped[1:3], ["serve", "--config"], f"then serve and its configuration: {wrapped}")
        self.assertTrue((self.rec / "config.toml").exists(), "the server ran")

    def test_without_a_wrapper_the_server_is_started_itself(self):
        done = self.run_script(FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertFalse((self.rec / "wrapped").exists(), "no wrapper ran")

    def test_a_wrapper_that_cannot_be_run_is_refused_before_anything_is_made(self):
        done = self.run_script(SCALE_SERVE_WRAP=str(self.dir / "no-such-wrapper"), FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"a usage error: {done.stderr}")
        self.assertIn("SCALE_SERVE_WRAP", done.stderr, f"the message names the variable: {done.stderr}")
        self.assertEqual(list(self.parent.iterdir()), [], "no work directory was made")

    def test_a_slow_server_is_waited_for_as_long_as_the_start_allows(self):
        done = self.run_script(SCALE_START_SECONDS="20", FAKE_START_DELAY="1.5", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")

    def test_a_server_slower_than_the_start_allows_fails_the_run(self):
        began = time.monotonic()
        done = self.run_script(SCALE_START_SECONDS="1", FAKE_START_DELAY="60", FAKE_PUTS="0")
        took = time.monotonic() - began
        self.assertEqual(done.returncode, 1, f"the run fails: {done.stderr}")
        self.assertIn("did not say where it listens within 1 s", done.stderr, f"and says why: {done.stderr}")
        self.assertLess(took, 10, f"the run ends at its bound, not after the old fixed 10 s: {took:.1f} s")
        self.assertFalse((self.rec / "scale.args").exists(), "vcon-scale did not run")

    def test_a_start_time_that_is_not_a_number_of_seconds_is_refused(self):
        done = self.run_script(SCALE_START_SECONDS="ten", FAKE_PUTS="0")
        self.assertEqual(done.returncode, 2, f"a usage error: {done.stderr}")
        self.assertIn("SCALE_START_SECONDS", done.stderr, f"the message names the variable: {done.stderr}")
        self.assertFalse((self.rec / "config.toml").exists(), "no server was started")

    def test_every_file_the_run_made_is_deleted(self):
        done = self.run_script(SCALE_WRITERS="1", FAKE_PUTS="2")
        self.assertEqual(done.returncode, 0, f"the run passes: {done.stderr}")
        self.assertEqual(list(self.parent.iterdir()), [], "the work directory, its stop file included, is gone")


if __name__ == "__main__":
    unittest.main()
