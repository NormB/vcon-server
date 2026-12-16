# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/ci_sampler.py: what it reads from /proc, the line it
writes each period and the peak it keeps.

The tests drive the sampler on a directory laid out as /proc is, so they
read no process of the host. The loop in `main` and its signal handling
run in CI's backends-postgres job, which starts the sampler around its
test step; one test here runs `main` itself on such a directory for one
period, ended by SIGTERM.

Run with: python3 -I scripts/test_ci_sampler.py
"""

import importlib.util
import os
import pathlib
import signal
import subprocess
import sys
import tempfile
import time
import unittest

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("ci_sampler", HERE / "ci_sampler.py")
sampler = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sampler)

NAMES = ("vcon-server", "cargo-nextest")


def status(name, rss, lck, threads):
    """A /proc/<pid>/status text, sizes in kB."""
    return (
        f"Name:\t{name}\nUmask:\t0022\nState:\tS (sleeping)\nVmPeak:\t  9999999 kB\n"
        f"VmLck:\t{lck:>9} kB\nVmRSS:\t{rss:>9} kB\nThreads:\t{threads}\n"
    )


def proc(root, processes, available=8_192_000, total=16_384_000, load="1.50 1.00 0.50 2/300 4000"):
    """A directory laid out as /proc: meminfo, loadavg and one directory
    per (pid, status text)."""
    root = pathlib.Path(root)
    (root / "meminfo").write_text(f"MemTotal:       {total} kB\nMemFree:        1000 kB\nMemAvailable:   {available} kB\n", encoding="utf-8")
    (root / "loadavg").write_text(load + "\n", encoding="utf-8")
    (root / "self").mkdir(exist_ok=True)
    for pid, text in processes:
        (root / str(pid)).mkdir()
        (root / str(pid) / "status").write_text(text, encoding="utf-8")
    return root


class Parse(unittest.TestCase):
    def test_success_a_status_gives_name_sizes_and_threads(self):
        self.assertEqual(
            sampler.parse_status(status("vcon-server", 81_000, 1_253_232, 19)),
            {"name": "vcon-server", "rss_kib": 81_000, "lck_kib": 1_253_232, "threads": 19},
            "status",
        )

    def test_success_meminfo_gives_available_and_total(self):
        text = "MemTotal:       16384000 kB\nMemFree:        1000 kB\nMemAvailable:   8192000 kB\n"
        self.assertEqual(sampler.parse_meminfo(text), {"available_kib": 8_192_000, "total_kib": 16_384_000}, "meminfo")

    def test_success_loadavg_gives_the_one_minute_load(self):
        self.assertEqual(sampler.parse_loadavg("3.25 2.00 1.00 5/600 1234\n"), 3.25, "load")

    def test_edge_a_kernel_thread_has_no_sizes(self):
        self.assertEqual(
            sampler.parse_status("Name:\tkworker/0:1\nThreads:\t1\n"),
            {"name": "kworker/0:1", "rss_kib": 0, "lck_kib": 0, "threads": 1},
            "kernel thread",
        )

    def test_failure_a_status_with_no_name_is_none(self):
        self.assertIsNone(sampler.parse_status("Threads:\t1\n"), "no Name line")

    def test_failure_meminfo_without_available_is_none(self):
        self.assertIsNone(sampler.parse_meminfo("MemTotal: 1 kB\n"), "no MemAvailable")

    def test_failure_an_unreadable_load_is_none(self):
        self.assertIsNone(sampler.parse_loadavg("\n"), "empty")
        self.assertIsNone(sampler.parse_loadavg("x y z\n"), "not a number")


class Snapshot(unittest.TestCase):
    def test_success_the_named_processes_are_summed_by_name(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = proc(tmp, [
                (10, status("vcon-server", 100_000, 1_000_000, 20)),
                (11, status("vcon-server", 50_000, 2_000_000, 30)),
                (12, status("cargo-nextest", 20_000, 0, 8)),
                (13, status("bash", 4_000, 0, 1)),
            ])
            snap = sampler.snapshot(root, NAMES)
        self.assertEqual(snap["available_kib"], 8_192_000, "available")
        self.assertEqual(snap["total_kib"], 16_384_000, "total")
        self.assertEqual(snap["load"], 1.5, "load")
        self.assertEqual(
            snap["by_name"],
            {
                "vcon-server": {"count": 2, "rss_kib": 150_000, "lck_kib": 3_000_000, "threads": 50},
                "cargo-nextest": {"count": 1, "rss_kib": 20_000, "lck_kib": 0, "threads": 8},
            },
            "by name; bash is not named",
        )

    def test_edge_a_name_with_no_process_counts_zero(self):
        with tempfile.TemporaryDirectory() as tmp:
            snap = sampler.snapshot(proc(tmp, []), NAMES)
        self.assertEqual(snap["by_name"]["vcon-server"], {"count": 0, "rss_kib": 0, "lck_kib": 0, "threads": 0}, "none")

    def test_edge_a_process_that_ends_while_read_is_passed_over(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = proc(tmp, [(20, status("vcon-server", 1, 2, 3))])
            (root / "21").mkdir()  # its status went before it was read
            snap = sampler.snapshot(root, NAMES)
        self.assertEqual(snap["by_name"]["vcon-server"]["count"], 1, "the ended one is not counted")

    def test_edge_entries_that_are_not_processes_are_passed_over(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = proc(tmp, [(30, status("vcon-server", 1, 2, 3))])
            # /proc/self and /proc/thread-self are a process again.
            (root / "self" / "status").write_text(status("vcon-server", 1, 2, 3), encoding="utf-8")
            (root / "sys").mkdir()
            (root / "uptime").write_text("1 1\n", encoding="utf-8")
            snap = sampler.snapshot(root, NAMES)
        self.assertEqual(snap["by_name"]["vcon-server"]["count"], 1, "only numbered directories")

    def test_failure_no_meminfo_is_reported_as_unknown(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = proc(tmp, [])
            (root / "meminfo").unlink()
            snap = sampler.snapshot(root, NAMES)
        self.assertIsNone(snap["available_kib"], "unknown")


def snap(available, load, rss, lck, threads, count=1):
    return {
        "available_kib": available,
        "total_kib": 16_384_000,
        "load": load,
        "by_name": {
            "vcon-server": {"count": count, "rss_kib": rss, "lck_kib": lck, "threads": threads},
            "cargo-nextest": {"count": 0, "rss_kib": 0, "lck_kib": 0, "threads": 0},
        },
    }


class Peak(unittest.TestCase):
    def test_success_the_peak_keeps_the_least_available_and_the_most_of_each(self):
        peak = None
        for s in (snap(8_000_000, 2.0, 100, 1_000, 10), snap(4_000_000, 1.0, 300, 500, 40, 3), snap(6_000_000, 5.0, 200, 3_000, 20)):
            peak = sampler.update_peak(peak, s)
        self.assertEqual(peak["available_kib"], 4_000_000, "least available")
        self.assertEqual(peak["load"], 5.0, "most load")
        self.assertEqual(
            peak["by_name"]["vcon-server"],
            {"count": 3, "rss_kib": 300, "lck_kib": 3_000, "threads": 40},
            "most of each, each on its own",
        )

    def test_edge_the_first_sample_is_the_peak(self):
        s = snap(8_000_000, 2.0, 100, 1_000, 10)
        self.assertEqual(sampler.update_peak(None, s), s, "first")

    def test_edge_an_unknown_reading_does_not_replace_a_known_one(self):
        peak = sampler.update_peak(None, snap(8_000_000, 2.0, 1, 1, 1))
        unknown = snap(None, None, 1, 1, 1)
        peak = sampler.update_peak(peak, unknown)
        self.assertEqual((peak["available_kib"], peak["load"]), (8_000_000, 2.0), "kept")

    def test_edge_update_does_not_change_the_sample(self):
        s = snap(8_000_000, 2.0, 100, 1_000, 10)
        peak = sampler.update_peak(None, s)
        sampler.update_peak(peak, snap(1, 9.0, 999, 999, 999))
        self.assertEqual(s["available_kib"], 8_000_000, "the first sample is unchanged")


class Lines(unittest.TestCase):
    def test_success_a_line_gives_time_load_memory_and_each_name(self):
        s = snap(8_192_000, 1.5, 150 * 1024, 3_000 * 1024, 50, 2)
        self.assertEqual(
            sampler.line("04:40:30Z", s, s),
            "ci_sampler: 04:40:30Z load 1.50 available 8000 of 16000 MiB"
            " | vcon-server 2 rss 150 MiB lck 3000 MiB threads 50"
            " | cargo-nextest 0 rss 0 MiB lck 0 MiB threads 0"
            " | peak so far: available 8000 MiB, vcon-server rss 150 MiB lck 3000 MiB",
            "line",
        )

    def test_success_the_peak_line_names_every_peak(self):
        s = snap(4_096_000, 5.0, 300 * 1024, 2_048 * 1024, 40, 3)
        self.assertEqual(
            sampler.peak_line(s),
            "ci_sampler: peak: load 5.00, available at least 4000 of 16000 MiB"
            " | vcon-server at most 3, rss 300 MiB, lck 2048 MiB, threads 40"
            " | cargo-nextest at most 0, rss 0 MiB, lck 0 MiB, threads 0",
            "peak line",
        )

    def test_edge_unknown_readings_are_written_as_unknown(self):
        s = snap(None, None, 0, 0, 0, 0)
        self.assertIn("load unknown available unknown", sampler.line("00:00:00Z", s, s), "unknown")
        self.assertIn("load unknown, available unknown", sampler.peak_line(s), "unknown peak")

    def test_failure_no_sample_has_a_peak_line_that_says_so(self):
        self.assertEqual(sampler.peak_line(None), "ci_sampler: peak: no sample was taken", "none")


class Main(unittest.TestCase):
    def test_success_main_writes_lines_and_a_peak_line_when_ended(self):
        with tempfile.TemporaryDirectory() as tmp:
            fake = pathlib.Path(tmp) / "proc"
            fake.mkdir()
            root = proc(fake, [(40, status("vcon-server", 1024, 2048, 4))])
            out = pathlib.Path(tmp) / "samples.log"
            env = dict(os.environ, CI_SAMPLER_PROC=str(root))
            run = subprocess.Popen([sys.executable, "-I", str(HERE / "ci_sampler.py"), str(out), "--every", "0.1"],
                                   env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            deadline = time.monotonic() + 20
            while time.monotonic() < deadline and not (out.exists() and "ci_sampler:" in out.read_text(encoding="utf-8")):
                time.sleep(0.05)
            run.send_signal(signal.SIGTERM)
            stdout, stderr = run.communicate(timeout=20)
            written = out.read_text(encoding="utf-8")
        self.assertEqual(run.returncode, 0, stderr)
        self.assertIn("vcon-server 1 rss 1 MiB lck 2 MiB threads 4", written, "a sample line in the file")
        self.assertTrue(written.rstrip("\n").splitlines()[-1].startswith("ci_sampler: peak: "), written)
        self.assertEqual(stdout, written, "the job log gets the same lines as the file")

    # CI-SAMPLER-STOP-SPLITS-A-LINE: on 2026-12-02 the test above failed once in
    # #325's hook, the file holding one sample line more than stdout. The SIGTERM
    # handler raised at once, and a signal that arrived between the file's flush
    # and the print lost the stdout copy. These tests send the signal from inside
    # the echo, the point where it split the line, through the _echo seam: no
    # timing is involved.

    def _main_stopped_inside_the_echo(self, signum):
        with tempfile.TemporaryDirectory() as tmp:
            fake = pathlib.Path(tmp) / "proc"
            fake.mkdir()
            root = proc(fake, [(40, status("vcon-server", 1024, 2048, 4))])
            out = pathlib.Path(tmp) / "samples.log"
            echoed = []

            def echo(text, flush=False):
                if not echoed:
                    os.kill(os.getpid(), signum)
                echoed.append(text)

            saved = (sampler._echo, os.environ.get("CI_SAMPLER_PROC"))
            saved_handlers = (signal.getsignal(signal.SIGTERM), signal.getsignal(signal.SIGINT))
            sampler._echo = echo
            os.environ["CI_SAMPLER_PROC"] = str(root)
            try:
                code = sampler.main(["ci_sampler.py", str(out), "--every", "30"])
            finally:
                sampler._echo = saved[0]
                if saved[1] is None:
                    os.environ.pop("CI_SAMPLER_PROC", None)
                else:
                    os.environ["CI_SAMPLER_PROC"] = saved[1]
                signal.signal(signal.SIGTERM, saved_handlers[0])
                signal.signal(signal.SIGINT, saved_handlers[1])
            written = out.read_text(encoding="utf-8").splitlines()
        return code, written, echoed

    def test_success_a_sigterm_inside_the_echo_still_echoes_the_sample(self):
        code, written, echoed = self._main_stopped_inside_the_echo(signal.SIGTERM)
        self.assertEqual(code, 0)
        self.assertEqual(echoed, written, "the job log gets the same lines as the file")

    def test_success_a_sigint_inside_the_echo_still_echoes_the_sample(self):
        code, written, echoed = self._main_stopped_inside_the_echo(signal.SIGINT)
        self.assertEqual(echoed, written, "the job log gets the same lines as the file")

    def test_edge_a_stop_inside_the_first_echo_ends_after_that_sample_and_the_peak(self):
        code, written, echoed = self._main_stopped_inside_the_echo(signal.SIGTERM)
        self.assertEqual(len(written), 2, written)
        self.assertIn("vcon-server 1 rss 1 MiB", written[0], "the one sample")
        self.assertTrue(written[1].startswith("ci_sampler: peak: "), written)

    def test_edge_the_stop_signals_are_unblocked_after_a_line_is_written(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "f"
            with open(path, "w", encoding="utf-8") as out:
                saved = sampler._echo
                sampler._echo = lambda text, flush=False: None
                try:
                    sampler.write_line(out, "x")
                finally:
                    sampler._echo = saved
        blocked = signal.pthread_sigmask(signal.SIG_BLOCK, set())
        self.assertNotIn(signal.SIGTERM, blocked)
        self.assertNotIn(signal.SIGINT, blocked)

    def test_failure_main_without_a_file_is_refused(self):
        run = subprocess.run([sys.executable, "-I", str(HERE / "ci_sampler.py")], capture_output=True, text=True, timeout=20)
        self.assertEqual(run.returncode, 2, run.stderr)
        self.assertIn("usage", run.stderr, "usage")


if __name__ == "__main__":
    unittest.main()
