# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/perf_gate.py: the performance regression gate of CI's
"perf-gate" job.

The gate runs the server under valgrind through scripts/scale-run.sh, once
per workload and tool, and holds counts that do not depend on the CPU's
speed or the host's load (instructions, syscalls, fsyncs, heap
allocations, each per operation) to scripts/perf-baseline.json. These tests
drive each rule with text and numbers given here: the parsers of
valgrind's output, the per-operation differences, the comparison with its
tolerance and ratchet, the arch rule, the updated baseline, the valgrind
command lines and the measure step through a fake runner. No valgrind and
no server run here.

Run with: python3 -I scripts/test_perf_gate.py
"""

import copy
import importlib.util
import io
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("perf_gate", HERE / "perf_gate.py")
pg = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pg)

CACHEGRIND = """desc: I1 cache: 32768 B
cmd: /srv/vcon-server serve --config /w/vcon-server.toml
events: Ir
fl=/src/a.rs
fn=main
1 1284491
summary: 1284491
"""

SYSCALLS = """SYSCALL[17,1](214) sys_brk ( 0x0 ) --> [pre-success] Success(0x4042000)
SYSCALL[17,1](56) sys_openat ( -100, 0x4041be0(/x.so), 524288 ) --> [async] ...
SYSCALL[17,1](56) ... [async] --> Success(0x4)
SYSCALL[17,3](82) sys_fsync ( 5 ) --> [async] ...
SYSCALL[17,3](82) ... [async] --> Success(0x0)
SYSCALL[17,4](83) sys_fdatasync ( 6 ) --> [async] ...
SYSCALL[17,4](83) ... [async] --> Success(0x0)
SYSCALL[17,1](57) sys_close ( 4 )[sync] --> Success(0x0)
--17-- a line valgrind writes about something else
"""

DHAT = """==17== DHAT, a dynamic heap analysis tool
==17== Command: /srv/vcon-server serve
==17==
==17== Total:     1,234,567 bytes in 12,345 blocks
==17== At t-gmax: 99,000 bytes in 900 blocks
==17== At t-end:  0 bytes in 0 blocks
==17== Reads:     72,916 bytes
"""

INPUTS = {"count": 200, "reads": 400, "pages": 2, "seed": 7, "mix": "1:2048", "concurrency": 1}


def measured(**metrics):
    """A measured file: every metric 100.0 but those given."""
    values = {name: 100.0 for name in pg.metric_names()}
    values.update(metrics)
    return {"arch": "x86_64", "inputs": dict(INPUTS), "valgrind": "valgrind-3.22.0", "metrics": values}


def baseline(tolerance=0.02, exact=0.0, **metrics):
    """A baseline: every metric 100.0 but those given; the event counts
    (fsyncs, threads) held exactly, since a band of 100 would hold more
    than one more each."""
    values = {name: 100.0 for name in pg.metric_names()}
    values.update(metrics)
    return {
        "arch": "x86_64",
        "inputs": dict(INPUTS),
        "metrics": {
            name: {"value": value, "tolerance": exact if name.endswith(pg.EVENT_METRICS) else tolerance}
            for name, value in values.items()
        },
    }


class Cachegrind(unittest.TestCase):
    def test_reads_the_summary_line(self):
        self.assertEqual(pg.parse_cachegrind(CACHEGRIND), 1284491, "the Ir total")

    def test_a_file_without_a_summary_is_refused(self):
        with self.assertRaises(pg.GateError, msg="no summary: the run did not end cleanly"):
            pg.parse_cachegrind("events: Ir\nfn=main\n1 5\n")

    def test_two_summaries_are_refused(self):
        with self.assertRaises(pg.GateError, msg="two runs in one file"):
            pg.parse_cachegrind(CACHEGRIND + "summary: 5\n")

    def test_a_summary_that_is_not_a_number_is_refused(self):
        with self.assertRaises(pg.GateError, msg="not a count"):
            pg.parse_cachegrind("events: Ir\nsummary: lots\n")

    def test_a_file_of_another_event_is_refused(self):
        with self.assertRaises(pg.GateError, msg="the summary must count Ir alone"):
            pg.parse_cachegrind("events: Ir Dr\nsummary: 5 6\n")

    def test_a_file_that_counts_one_other_event_is_refused(self):
        with self.assertRaises(pg.GateError, msg="one number, but not of instructions"):
            pg.parse_cachegrind("events: Dr\nsummary: 5\n")

    def test_a_summary_of_zero_is_read(self):
        self.assertEqual(pg.parse_cachegrind("events: Ir\nsummary: 0\n"), 0, "zero is a count")


JITTER = """events: Ir
fl=???
fn=main
1 1000
2 500
fn=jent_keccakp_chi
1 300
fn=aws_lc_0_47_0_jent_sha3_update
5 40
fn=rol64
1 60
fl=/src/b.rs
fn=main
3 100
summary: 2000
"""


class Instructions(unittest.TestCase):
    """aws-lc seeds its random generator from CPU jitter: the jitter
    entropy source runs as many rounds as the clock asks, so its
    instructions differ from run to run (on 2026-11-27, by 0.68 million
    between two runs whose totals differed by 0.66 million). They are
    left out."""

    def test_sums_every_function_but_the_jitter_sources(self):
        self.assertEqual(pg.steady_instructions(JITTER), 1600, "2000 less 300, 40 and 60")

    def test_a_function_named_twice_is_summed_both_times(self):
        self.assertEqual(pg.function_instructions(JITTER)["main"], 1600, "two files, one name")

    def test_the_costs_must_add_up_to_the_summary(self):
        with self.assertRaises(pg.GateError, msg="a file read wrongly"):
            pg.steady_instructions(JITTER.replace("summary: 2000", "summary: 2001"))

    def test_a_cost_line_before_any_function_is_refused(self):
        with self.assertRaises(pg.GateError, msg="whose cost is it"):
            pg.steady_instructions("events: Ir\n1 5\nsummary: 5\n")

    def test_a_cost_line_that_is_not_two_numbers_is_refused(self):
        with self.assertRaises(pg.GateError, msg="not a cost line"):
            pg.steady_instructions("events: Ir\nfn=main\n1 x\nsummary: 1\n")

    def test_a_file_with_no_jitter_is_its_summary(self):
        self.assertEqual(pg.steady_instructions(CACHEGRIND), 1284491, "one function, all of it")

    def test_each_jitter_name_is_one_of_the_rule(self):
        for name in ("jent_memaccess", "aws_lc_0_48_0_jent_read_entropy", "xoshiro128starstar", "uint32rotl"):
            self.assertTrue(pg.is_jitter(name), name)
        for name in ("main", "jentry", "sha3_update", "<tokio::runtime::Handle>::spawn"):
            self.assertFalse(pg.is_jitter(name), name)


class Syscalls(unittest.TestCase):
    def test_counts_each_call_once_even_when_it_completes_later(self):
        counts = pg.parse_syscalls(SYSCALLS)
        self.assertEqual(counts["openat"], 1, "the [async] completion line is the same call")
        self.assertEqual(sum(counts.values()), 5, "five calls in the text")

    def test_names_every_call_without_its_prefix(self):
        self.assertEqual(
            sorted(pg.parse_syscalls(SYSCALLS)),
            ["brk", "close", "fdatasync", "fsync", "openat"],
            "the call names",
        )

    def test_fsyncs_are_fsync_and_fdatasync_together(self):
        self.assertEqual(pg.fsyncs(pg.parse_syscalls(SYSCALLS)), 2, "one of each")

    def test_fsyncs_count_sync_file_range_and_syncfs_too(self):
        counts = {"sync_file_range": 2, "syncfs": 1, "fsync": 1, "read": 9}
        self.assertEqual(pg.fsyncs(counts), 4, "every call that waits for the disk")

    def test_a_log_without_any_call_is_refused(self):
        with self.assertRaises(pg.GateError, msg="valgrind ran without --trace-syscalls"):
            pg.parse_syscalls("==17== Cachegrind\n")

    def test_lines_of_other_text_are_ignored(self):
        text = "SYSCALL[1,1](57) sys_close ( 4 )[sync] --> Success(0x0) \nprogram output sys_fsync ( 3 )\n"
        self.assertEqual(pg.parse_syscalls(text), {"close": 1}, "only valgrind's own lines count")

    def test_the_steady_calls_leave_out_the_ones_that_wait_or_read_the_clock(self):
        counts = {"clock_gettime": 900, "futex": 40, "epoll_pwait": 30, "sched_yield": 2,
                  "clock_nanosleep": 1, "nanosleep": 1, "epoll_wait": 1, "pwrite64": 7, "fsync": 2}
        self.assertEqual(pg.steady_syscalls(counts), 9, "pwrite64 and fsync")

    def test_the_steady_calls_leave_out_the_thread_lifecycle(self):
        counts = {"clone": 2, "clone3": 3, "set_robust_list": 5, "rseq": 5, "sigaltstack": 10, "pwrite64": 7}
        self.assertEqual(pg.steady_syscalls(counts), 7, "threads are their own metric")

    def test_the_steady_calls_leave_out_mprotect(self):
        counts = {"mprotect": 40, "pwrite64": 7, "mmap": 2}
        self.assertEqual(pg.steady_syscalls(counts), 9, "mprotect is the mprotects metric")

    def test_mprotects_are_the_mprotect_calls(self):
        self.assertEqual(pg.mprotects({"mprotect": 5, "mmap": 3, "munmap": 2}), 5, "mprotect alone")

    def test_mprotects_of_none_is_zero(self):
        self.assertEqual(pg.mprotects({"write": 3}), 0, "no mprotect at all")

    def test_the_wake_writes_are_taken_off(self):
        self.assertEqual(pg.steady_syscalls({"write": 10, "read": 3}, wake=8), 5, "13 less 8 wake-ups")

    def test_threads_are_clone_and_clone3(self):
        self.assertEqual(pg.threads({"clone": 2, "clone3": 3, "set_robust_list": 5}), 5, "each new thread once")

    def test_threads_of_none_is_zero(self):
        self.assertEqual(pg.threads({"write": 3}), 0, "no thread")

    def test_the_steady_calls_of_none_is_zero(self):
        self.assertEqual(pg.steady_syscalls({"futex": 3}), 0, "only waits")

    def test_fsyncs_of_none_is_zero(self):
        self.assertEqual(pg.fsyncs({"read": 3}), 0, "no sync at all")


WAKER = """SYSCALL[9,1](19) sys_eventfd2 ( 0, 526336 )[sync] --> Success(0x5)
SYSCALL[9,3](64) sys_write ( 5, 0x1f0, 8 ) --> [async] ...
SYSCALL[9,3](64) ... [async] --> Success(0x8)
SYSCALL[9,4](64) sys_write ( 7, 0x2f0, 120 ) --> [async] ...
SYSCALL[9,4](64) ... [async] --> Success(0x78)
SYSCALL[9,2](63) sys_read ( 5, 0x3f0, 8 ) --> [async] ...
SYSCALL[9,2](63) ... [async] --> Success(0x8)
SYSCALL[9,5](64) sys_write ( 5, 0x1f0, 8 )[sync] --> Success(0x8)
"""


class Waker(unittest.TestCase):
    """tokio's waker is an eventfd: its 8-byte writes and reads follow the
    scheduling, not the work (on 2026-11-27 every write that differed
    between two runs of one workload was one of them: 3369 and 3451 in all,
    1003 and 1003 the others)."""

    def test_counts_the_reads_and_writes_on_an_eventfd(self):
        self.assertEqual(pg.wake_io(WAKER), 3, "two writes and a read on fd 5")

    def test_other_writes_are_work(self):
        self.assertEqual(pg.wake_io(WAKER.replace("sys_eventfd2 ( 0, 526336 )[sync] --> Success(0x5)",
                                                  "sys_eventfd2 ( 0, 526336 )[sync] --> Success(0x6)")),
                         0, "fd 5 is then no eventfd")

    def test_an_eventfd_closed_is_no_longer_one(self):
        closed = WAKER + "SYSCALL[9,1](57) sys_close ( 5 )[sync] --> Success(0x0) \n" + \
            "SYSCALL[9,3](64) sys_write ( 5, 0x1f0, 8 )[sync] --> Success(0x8) \n"
        self.assertEqual(pg.wake_io(closed), 3, "a file opened on fd 5 later is work")

    def test_an_eventfd_that_completes_later_is_read(self):
        text = ("SYSCALL[9,1](19) sys_eventfd2 ( 0, 526336 ) --> [async] ... \n"
                "SYSCALL[9,1](19) ... [async] --> Success(0xa) \n"
                "SYSCALL[9,3](64) sys_write ( 10, 0x1f0, 8 )[sync] --> Success(0x8) \n")
        self.assertEqual(pg.wake_io(text), 1, "fd 10")

    def test_a_failed_eventfd_makes_no_fd(self):
        text = ("SYSCALL[9,1](19) sys_eventfd2 ( 0, 526336 )[sync] --> Failure(0x18) \n"
                "SYSCALL[9,3](64) sys_write ( 24, 0x1f0, 8 )[sync] --> Success(0x8) \n")
        self.assertEqual(pg.wake_io(text), 0, "no eventfd")

    def test_no_eventfd_no_wake_ups(self):
        self.assertEqual(pg.wake_io(SYSCALLS), 0, "none")


class Dhat(unittest.TestCase):
    def test_reads_the_total_blocks(self):
        self.assertEqual(pg.parse_dhat_blocks(DHAT), 12345, "the blocks of the Total line")

    def test_a_log_without_a_total_is_refused(self):
        with self.assertRaises(pg.GateError, msg="DHAT did not finish"):
            pg.parse_dhat_blocks("==17== DHAT\n==17== At t-end: 0 bytes in 0 blocks\n")

    def test_two_totals_are_refused(self):
        with self.assertRaises(pg.GateError, msg="two processes in one log"):
            pg.parse_dhat_blocks(DHAT + "==18== Total:     5 bytes in 1 blocks\n")

    def test_a_total_with_no_separators_is_read(self):
        self.assertEqual(pg.parse_dhat_blocks("==1== Total: 10 bytes in 7 blocks\n"), 7, "plain digits")

    def test_one_block_is_read(self):
        self.assertEqual(pg.parse_dhat_blocks("==1== Total: 10 bytes in 1 block\n"), 1, "singular")


class PerOperation(unittest.TestCase):
    def test_is_the_difference_over_the_operations(self):
        self.assertEqual(pg.per_operation(1000, 3000, 400), 5.0, "2000 over 400")

    def test_rounds_to_three_places(self):
        self.assertEqual(pg.per_operation(0, 1000, 3), 333.333, "three places")

    def test_no_operations_is_refused(self):
        with self.assertRaises(pg.GateError, msg="nothing to divide by"):
            pg.per_operation(1, 2, 0)

    def test_a_count_that_falls_when_work_is_added_is_refused(self):
        with self.assertRaises(pg.GateError, msg="the measurement is broken"):
            pg.per_operation(3000, 1000, 10)

    def test_no_difference_is_zero(self):
        self.assertEqual(pg.per_operation(7, 7, 10), 0.0, "an operation that costs nothing more")

    def test_a_signed_count_may_fall_when_work_is_added(self):
        # 674d2be's read workload: 225 mprotects in the base, 177 with 500 reads.
        self.assertEqual(pg.per_operation(225, 177, 500, signed=True), -0.096, "48 fewer over 500")

    def test_a_signed_count_that_rises_is_the_difference(self):
        self.assertEqual(pg.per_operation(44, 232, 500, signed=True), 0.376, "188 more over 500")

    def test_a_signed_count_still_needs_operations(self):
        with self.assertRaises(pg.GateError, msg="nothing to divide by"):
            pg.per_operation(5, 1, 0, signed=True)


class Derive(unittest.TestCase):
    def totals(self, ir, calls, syncs, blocks, threads=4, mprotects=20):
        return {"instructions": ir, "syscalls": calls, "fsyncs": syncs, "allocations": blocks, "threads": threads,
                "mprotects": mprotects}

    def test_mprotects_are_a_metric_of_each_operation(self):
        self.assertIn("read.mprotects", pg.metric_names(), "a metric of its own")
        self.assertTrue("read.mprotects".endswith(pg.EVENT_METRICS), "an event count, held by slack")

    def test_fewer_mprotects_when_work_is_added_is_a_measurement(self):
        runs = {
            "base": self.totals(1000, 100, 10, 50, mprotects=225),
            "create": self.totals(3000, 300, 210, 250, mprotects=229),
            "read": self.totals(1800, 180, 10, 130, mprotects=177),
            "list": self.totals(1100, 104, 10, 52, mprotects=232),
        }
        got = pg.derive(runs, {"create": 200, "read": 400, "list": 2})
        self.assertEqual(got["read.mprotects"], -0.12, "48 fewer over 400: which arena grew follows the scheduling")
        self.assertEqual(got["list.mprotects"], 3.5, "7 more over 2 pages")

    def test_fewer_syscalls_when_work_is_added_is_still_refused(self):
        runs = {
            "base": self.totals(1000, 100, 10, 50),
            "create": self.totals(3000, 300, 210, 250),
            "read": self.totals(1800, 90, 10, 130),
            "list": self.totals(1100, 104, 10, 52),
        }
        with self.assertRaises(pg.GateError, msg="only mprotects may fall"):
            pg.derive(runs, {"create": 200, "read": 400, "list": 2})

    def test_each_operation_is_its_workload_less_the_base(self):
        runs = {
            "base": self.totals(1000, 100, 10, 50),
            "create": self.totals(3000, 300, 210, 250),
            "read": self.totals(1800, 180, 10, 130),
            # The list pages follow the base workload's stores.
            "list": self.totals(1100, 104, 10, 52),
        }
        ops = {"create": 200, "read": 400, "list": 2}
        got = pg.derive(runs, ops)
        self.assertEqual(got["create.instructions"], 10.0, "2000 over 200")
        self.assertEqual(got["create.fsyncs"], 1.0, "one sync per create")
        self.assertEqual(got["read.fsyncs"], 0.0, "no sync per read")
        self.assertEqual(got["list.syscalls"], 2.0, "4 over 2 pages, less the base")
        self.assertEqual(got["list.instructions"], 50.0, "100 over 2 pages")
        self.assertEqual(sorted(got), sorted(pg.metric_names()), "every metric, none more")

    def test_a_missing_workload_is_refused(self):
        runs = {"base": self.totals(1, 1, 1, 1)}
        with self.assertRaises(pg.GateError, msg="create was never run"):
            pg.derive(runs, {"create": 1, "read": 1, "list": 1})

    def test_a_missing_count_is_refused(self):
        t = self.totals(1, 1, 1, 1)
        runs = {"base": t, "create": t, "read": t, "list": {"instructions": 1}}
        with self.assertRaises(pg.GateError, msg="list has no syscalls"):
            pg.derive(runs, {"create": 1, "read": 1, "list": 1})


class Compare(unittest.TestCase):
    def test_equal_numbers_pass(self):
        failures, _, _ = pg.compare(baseline(), measured())
        self.assertEqual(failures, [], "nothing changed")

    def test_a_rise_inside_the_tolerance_passes(self):
        failures, _, _ = pg.compare(baseline(), measured(**{"read.instructions": 101.9}))
        self.assertEqual(failures, [], "1.9 % under a 2 % band")

    def test_a_rise_past_the_tolerance_fails_naming_the_metric(self):
        failures, _, _ = pg.compare(baseline(), measured(**{"read.instructions": 102.1}))
        self.assertEqual(len(failures), 1, "one metric")
        self.assertIn("read.instructions", failures[0], "named")
        self.assertIn("worse", failures[0], "said to be worse")

    def test_a_fall_past_the_tolerance_is_no_failure_and_gives_the_new_value(self):
        failures, better, _ = pg.compare(baseline(), measured(**{"create.allocations": 90.0}))
        self.assertEqual(failures, [], "an improvement passes")
        self.assertEqual(len(better), 1, "and is said")
        self.assertIn("create.allocations: better", better[0], "named")
        self.assertIn("90.0", better[0], "the value to write")

    def test_a_fall_inside_the_tolerance_passes(self):
        failures, _, _ = pg.compare(baseline(), measured(**{"create.allocations": 98.5}))
        self.assertEqual(failures, [], "noise")

    def mprotect_band(self, value=0.045, slack=0.662):
        b = baseline()
        b["metrics"]["read.mprotects"] = {"value": value, "tolerance": 0.0, "slack": slack}
        return b

    def test_one_mprotect_more_per_read_fails(self):
        failures, _, _ = pg.compare(self.mprotect_band(), measured(**{"read.mprotects": 1.045}))
        self.assertEqual(len(failures), 1, "a heap that grows once more per read")
        self.assertIn("read.mprotects", failures[0], "named")
        self.assertIn("worse", failures[0], "said to be worse")

    def test_mprotects_that_moved_between_phases_pass_inside_the_slack(self):
        # 454daa5's and 674d2be's reads: 188 more and 48 fewer over 500.
        for value in (0.376, -0.096):
            failures, _, _ = pg.compare(self.mprotect_band(), measured(**{"read.mprotects": value}))
            self.assertEqual(failures, [], f"{value}: which arena grew, inside the slack")

    def test_an_mprotect_band_of_one_or_more_is_refused(self):
        with self.assertRaises(pg.GateError, msg="one more mprotect per operation must fail"):
            pg.compare(self.mprotect_band(slack=1.011), measured(**{"read.mprotects": 0.045}))

    def test_one_fsync_more_per_read_fails(self):
        failures, _, _ = pg.compare(baseline(**{"read.fsyncs": 0.0}), measured(**{"read.fsyncs": 1.0}))
        self.assertEqual(len(failures), 1, "the mutation the gate exists for")
        self.assertIn("read.fsyncs", failures[0], "named")

    def test_fsyncs_with_no_band_are_held_exactly(self):
        failures, _, _ = pg.compare(baseline(), measured(**{"create.fsyncs": 100.005}))
        self.assertEqual(len(failures), 1, "no band on an exact count")

    def test_one_more_sync_per_operation_fails_inside_any_allowed_band(self):
        b = baseline(**{"create.fsyncs": 4.036})
        b["metrics"]["create.fsyncs"]["tolerance"] = 0.2
        failures, _, _ = pg.compare(b, measured(**{"create.fsyncs": 5.036}))
        self.assertEqual(len(failures), 1, "4.036 with a 20% band holds 0.81 more, not 1")

    def with_slack(self, name, value, slack, tolerance=0.02):
        b = baseline(**{name: value})
        b["metrics"][name].update(tolerance=tolerance, slack=slack)
        return b

    def test_a_zero_baseline_with_slack_holds_one_stray_thread_a_run(self):
        # One thread more over a run of 500 reads is 0.002 a read.
        failures, _, _ = pg.compare(self.with_slack("read.threads", 0.0, 3 / 500), measured(**{"read.threads": 0.002}))
        self.assertEqual(failures, [], "a stray thread a run is not a regression")

    def test_a_zero_baseline_with_slack_holds_a_stray_below_too(self):
        failures, _, _ = pg.compare(self.with_slack("list.threads", 0.01, 3 / 100), measured(**{"list.threads": 0.0}))
        self.assertEqual(failures, [], "one thread fewer a run is no improvement to ratchet")

    def test_one_thread_more_per_operation_fails_at_every_workload_size(self):
        for ops in (10, 100, 500, 5000):
            for name in ("read.threads", "create.fsyncs"):
                b = self.with_slack(name, 1.0, 3 / ops)
                failures, _, _ = pg.compare(b, measured(**{name: 2.0}))
                self.assertEqual(len(failures), 1, f"{name} with slack 3/{ops}: one more each fails")

    def test_slack_widens_the_band_by_its_value(self):
        failures, _, _ = pg.compare(self.with_slack("read.syscalls", 100.0, 1.0), measured(**{"read.syscalls": 102.9}))
        self.assertEqual(failures, [], "2% and 1 more")
        failures, _, _ = pg.compare(self.with_slack("read.syscalls", 100.0, 1.0), measured(**{"read.syscalls": 103.1}))
        self.assertEqual(len(failures), 1, "past both")

    def test_a_thread_band_that_holds_one_more_thread_is_refused_naming_it(self):
        with self.assertRaises(pg.GateError) as refused:
            pg.compare(self.with_slack("read.threads", 0.0, 1.0), measured())
        self.assertIn("read.threads", str(refused.exception), "the metric named")

    def test_an_fsync_band_whose_slack_holds_one_more_sync_is_refused(self):
        with self.assertRaises(pg.GateError) as refused:
            pg.compare(self.with_slack("create.fsyncs", 4.0, 0.95, tolerance=0.02), measured())
        self.assertIn("create.fsyncs", str(refused.exception), "4 x 2% + 0.95 holds a fifth sync")

    def test_a_negative_slack_is_refused(self):
        with self.assertRaises(pg.GateError, msg="a band below its value"):
            pg.compare(self.with_slack("read.syscalls", 100.0, -1.0), measured())

    def test_a_slack_that_is_not_a_number_is_refused(self):
        with self.assertRaises(pg.GateError, msg="not a number"):
            pg.compare(self.with_slack("read.syscalls", 100.0, "some"), measured())

    def test_an_fsync_band_that_holds_one_more_sync_is_refused(self):
        b = baseline(**{"create.fsyncs": 4.0})
        b["metrics"]["create.fsyncs"]["tolerance"] = 0.25
        with self.assertRaises(pg.GateError, msg="4.0 with a 25% band would hold a fifth sync"):
            pg.compare(b, measured(**{"create.fsyncs": 4.0}))

    def test_a_rounding_difference_on_an_exact_count_passes(self):
        failures, _, _ = pg.compare(baseline(), measured(**{"create.fsyncs": 100.0004}))
        self.assertEqual(failures, [], "under half the last place")

    def test_a_count_from_zero_fails_whatever_the_band(self):
        failures, _, _ = pg.compare(
            baseline(tolerance=0.5, **{"list.allocations": 0.0}), measured(**{"list.allocations": 0.01})
        )
        self.assertEqual(len(failures), 1, "a share of zero is zero")

    def test_a_metric_missing_from_the_measurement_fails(self):
        m = measured()
        del m["metrics"]["read.syscalls"]
        failures, _, _ = pg.compare(baseline(), m)
        self.assertEqual(len(failures), 1, "missing")
        self.assertIn("read.syscalls", failures[0], "named")

    def test_a_metric_the_baseline_does_not_hold_fails(self):
        m = measured(**{"read.page_faults": 3.0})
        failures, _, _ = pg.compare(baseline(), m)
        self.assertEqual(len(failures), 1, "an unheld metric")
        self.assertIn("read.page_faults", failures[0], "named")

    def test_other_inputs_fail(self):
        m = measured()
        m["inputs"]["count"] = 100
        failures, _, _ = pg.compare(baseline(), m)
        self.assertEqual(len(failures), 1, "numbers of another workload")
        self.assertIn("count", failures[0], "the input named")

    def test_another_arch_fails_by_default(self):
        m = measured()
        m["arch"] = "aarch64"
        failures, _, _ = pg.compare(baseline(), m)
        self.assertEqual(len(failures), 1, "a baseline of another arch holds nothing")
        self.assertIn("aarch64", failures[0], "the arch named")

    def test_another_arch_is_reported_only_when_asked(self):
        m = measured(**{"read.instructions": 500.0})
        m["arch"] = "aarch64"
        failures, _, notes = pg.compare(baseline(), m, other_arch_report_only=True)
        self.assertEqual(failures, [], "report only")
        self.assertTrue(any("aarch64" in n for n in notes), "and said why")

    def test_another_valgrind_is_a_note_not_a_failure(self):
        m = measured()
        b = baseline()
        b["valgrind"] = "valgrind-3.21.0"
        failures, _, notes = pg.compare(b, m)
        self.assertEqual(failures, [], "the counts are the program's, not the tool's")
        self.assertTrue(any("valgrind-3.21.0" in n for n in notes), "noted")

    def test_every_failure_is_listed_not_only_the_first(self):
        failures, _, _ = pg.compare(
            baseline(), measured(**{"read.instructions": 200.0, "list.syscalls": 300.0})
        )
        self.assertEqual(len(failures), 2, "both")

    def test_a_tolerance_that_is_negative_is_refused(self):
        b = baseline()
        b["metrics"]["read.instructions"]["tolerance"] = -0.1
        with self.assertRaises(pg.GateError, msg="a band below zero"):
            pg.compare(b, measured())

    def test_a_tolerance_of_one_or_more_is_refused(self):
        b = baseline()
        b["metrics"]["read.instructions"]["tolerance"] = 1.0
        with self.assertRaises(pg.GateError, msg="a band that holds nothing"):
            pg.compare(b, measured())

    def test_a_value_that_is_not_a_number_is_refused(self):
        m = measured(**{"read.instructions": "fast"})
        with self.assertRaises(pg.GateError, msg="not a number"):
            pg.compare(baseline(), m)

    def test_a_boolean_is_not_a_number(self):
        m = measured(**{"read.instructions": True})
        with self.assertRaises(pg.GateError, msg="JSON true is no count"):
            pg.compare(baseline(), m)

    def test_a_rise_exactly_at_the_tolerance_passes(self):
        failures, _, _ = pg.compare(baseline(tolerance=0.25), measured(**{"read.instructions": 125.0}))
        self.assertEqual(failures, [], "the band is inclusive")

    def test_the_notes_give_each_metric_with_its_change(self):
        _, _, notes = pg.compare(baseline(), measured(**{"read.instructions": 101.0}))
        line = [n for n in notes if n.startswith("read.instructions")]
        self.assertEqual(len(line), 1, "one line for the metric")
        self.assertIn("+1.00%", line[0], "its change")


class Update(unittest.TestCase):
    def test_takes_the_measured_values_and_keeps_the_tolerances(self):
        b = baseline(tolerance=0.03)
        new = pg.updated_baseline(b, measured(**{"read.instructions": 120.0}))
        self.assertEqual(new["metrics"]["read.instructions"], {"value": 120.0, "tolerance": 0.03}, "kept")
        self.assertEqual(new["metrics"]["create.fsyncs"]["tolerance"], 0.0, "exact stays exact")

    def test_keeps_each_slack(self):
        b = baseline()
        b["metrics"]["read.threads"]["slack"] = 0.006
        new = pg.updated_baseline(b, measured(**{"read.threads": 0.002}))
        self.assertEqual(new["metrics"]["read.threads"]["slack"], 0.006, "the slack is the reviewer's, kept")
        self.assertNotIn("slack", new["metrics"]["read.syscalls"], "none where there was none")

    def test_takes_the_arch_inputs_and_valgrind(self):
        m = measured()
        m["valgrind"] = "valgrind-3.23.0"
        new = pg.updated_baseline(baseline(), m)
        self.assertEqual(new["valgrind"], "valgrind-3.23.0", "the tool recorded")
        self.assertEqual(new["inputs"], INPUTS, "the workload recorded")

    def test_a_new_metric_gets_the_default_tolerance(self):
        b = baseline()
        del b["metrics"]["read.instructions"]
        new = pg.updated_baseline(b, measured())
        self.assertEqual(
            new["metrics"]["read.instructions"]["tolerance"], pg.DEFAULT_TOLERANCE, "the default band"
        )

    def test_a_new_fsync_metric_gets_the_fsync_band(self):
        b = baseline()
        del b["metrics"]["read.fsyncs"]
        new = pg.updated_baseline(b, measured())
        self.assertEqual(new["metrics"]["read.fsyncs"]["tolerance"], pg.FSYNC_TOLERANCE, "the fsync band")
        self.assertLess(pg.FSYNC_TOLERANCE, pg.DEFAULT_TOLERANCE + 1e-9, "never wider than the default")

    def test_a_new_mprotect_metric_is_held_by_slack_alone(self):
        b = baseline()
        del b["metrics"]["read.mprotects"]
        new = pg.updated_baseline(b, measured())
        self.assertEqual(new["metrics"]["read.mprotects"]["tolerance"], 0.0, "an event count: no percentage")

    def test_the_updated_baseline_passes_its_own_measurement(self):
        m = measured(**{"read.instructions": 333.0, "list.fsyncs": 2.0})
        failures, _, _ = pg.compare(pg.updated_baseline(baseline(), m), m)
        self.assertEqual(failures, [], "an update ends the failure it was made for")

    def test_does_not_change_the_baseline_given(self):
        b = baseline()
        before = copy.deepcopy(b)
        pg.updated_baseline(b, measured(**{"read.instructions": 1.0}))
        self.assertEqual(b, before, "a new object")

    def test_a_metric_no_longer_measured_is_dropped(self):
        b = baseline()
        b["metrics"]["read.page_faults"] = {"value": 1.0, "tolerance": 0.1}
        new = pg.updated_baseline(b, measured())
        self.assertNotIn("read.page_faults", new["metrics"], "only what is measured")


class Commands(unittest.TestCase):
    def test_cachegrind_runs_without_the_cache_simulation_and_traces_syscalls(self):
        cmd = pg.valgrind_command("cachegrind", "/out", ["/srv/vcon-server", "serve"])
        self.assertEqual(cmd[0], "valgrind", "the tool")
        self.assertIn("--tool=cachegrind", cmd, "cachegrind")
        self.assertIn("--cache-sim=no", cmd, "Ir alone")
        self.assertIn("--trace-syscalls=yes", cmd, "the syscalls")
        self.assertIn("--cachegrind-out-file=/out/cachegrind.out", cmd, "its file")
        self.assertIn("--log-file=/out/valgrind.log", cmd, "its log")
        self.assertEqual(cmd[-2:], ["/srv/vcon-server", "serve"], "the server last, as given")

    def test_dhat_writes_its_own_files(self):
        cmd = pg.valgrind_command("dhat", "/out", ["/srv/vcon-server", "serve"])
        self.assertIn("--tool=dhat", cmd, "DHAT")
        self.assertIn("--dhat-out-file=/out/dhat.json", cmd, "its file")
        self.assertIn("--log-file=/out/valgrind.log", cmd, "its log")
        self.assertNotIn("--trace-syscalls=yes", cmd, "the syscalls come from cachegrind's run")

    def test_another_tool_is_refused(self):
        with self.assertRaises(pg.GateError, msg="memcheck counts nothing the gate holds"):
            pg.valgrind_command("memcheck", "/out", ["/srv/vcon-server"])

    def test_no_server_command_is_refused(self):
        with self.assertRaises(pg.GateError, msg="nothing to run"):
            pg.valgrind_command("dhat", "/out", [])

    def test_the_workloads_differ_only_in_their_operations(self):
        w = pg.workloads(200, 400, 2)
        self.assertEqual(
            w,
            {
                "base": (200, 0, 0),
                "create": (400, 0, 0),
                "read": (200, 400, 0),
                "list": (200, 0, 2),
            },
            "count, reads, pages",
        )

    def test_more_list_pages_than_the_vcons_fill_are_followed_again(self):
        # vcon-scale asks for the newest page again after the last
        # (vcon_scale::pages::follow), so the pages are not bounded by the
        # stores: the noise of the base is spread over many pages.
        self.assertEqual(pg.workloads(200, 400, 100)["list"], (200, 0, 100), "100 pages of a list of 2")

    def test_no_list_pages_is_refused(self):
        with self.assertRaises(pg.GateError, msg="nothing to measure"):
            pg.workloads(200, 400, 0)

    def test_the_scale_flags_fix_every_input(self):
        flags = pg.scale_flags(INPUTS, 400, 0)
        self.assertEqual(
            flags,
            [
                "--concurrency", "1", "--reads", "400", "--list-pages", "0",
                "--seed", "7", "--mix", "1:2048", "--max-load", "1000000",
            ],
            "nothing left to a default",
        )


class Operations(unittest.TestCase):
    def result(self, ingest, reads, lists, errors=0):
        phase = lambda n: {"requests": n, "errors": errors}  # noqa: E731
        # The shape of vcon-scale's result file (format vcon-scale/1).
        return {"format": "vcon-scale/1",
                "phases": {"ingest": phase(ingest), "reads": phase(reads), "lists": phase(lists)}}

    def test_reads_a_result_file_vcon_scale_wrote(self):
        # Part of the file one run wrote on 2026-11-27 (20 stores, 40 reads).
        real = json.loads(
            '{"count":20,"format":"vcon-scale/1","phases":{"ingest":{"errors":0,"latency_us":{"count":20,'
            '"max":1654598,"min":29489,"p50":37664,"p95":71965,"p99":1654598,"p999":1654598},"micros":2406478,'
            '"per_second":8.310900826851523,"requests":20},"lists":{"errors":0,"latency_us":null,"micros":0,'
            '"per_second":null,"requests":0},"reads":{"errors":0,"latency_us":{"count":40,"max":65650,'
            '"min":9333,"p50":11676,"p95":27867,"p99":65650,"p999":65650},"micros":613098,'
            '"per_second":65.24242453898071,"requests":40}},"seed":7}'
        )
        self.assertEqual(pg.operations(self.result(20, 0, 0), real, "read"), 40, "its reads")

    def test_a_result_without_its_phases_is_refused(self):
        with self.assertRaises(pg.GateError, msg="not vcon-scale's result"):
            pg.operations({"ingest": {}}, self.result(200, 400, 0), "read")

    def test_a_phase_without_its_counts_is_refused(self):
        broken = self.result(200, 400, 0)
        del broken["phases"]["reads"]["errors"]
        with self.assertRaises(pg.GateError, msg="no error count"):
            pg.operations(self.result(200, 0, 0), broken, "read")

    def test_reads_each_phases_requests(self):
        got = pg.operations(self.result(200, 0, 0), self.result(400, 0, 0), "create")
        self.assertEqual(got, 200, "the stores the create workload added")

    def test_reads_the_reads(self):
        got = pg.operations(self.result(200, 0, 0), self.result(200, 400, 0), "read")
        self.assertEqual(got, 400, "the reads")

    def test_reads_the_pages_followed(self):
        got = pg.operations(self.result(200, 0, 0), self.result(200, 0, 2), "list")
        self.assertEqual(got, 2, "the pages")

    def test_a_run_with_an_error_is_refused(self):
        with self.assertRaises(pg.GateError, msg="a refused request costs other work"):
            pg.operations(self.result(200, 0, 0), self.result(200, 400, 0, errors=1), "read")

    def test_a_workload_that_added_nothing_is_refused(self):
        with self.assertRaises(pg.GateError, msg="nothing to measure"):
            pg.operations(self.result(200, 0, 0), self.result(200, 0, 0), "list")


class Measure(unittest.TestCase):
    """The measure step, through a runner that answers what valgrind and
    vcon-scale would have written."""

    def fake_runner(self, per_op, differ=None):
        """`differ` = (workload, phase): that phase's answers differ
        between the workload's two runs."""
        calls = []

        def run(name, tool, count, reads, pages):
            calls.append((name, tool, count, reads, pages))
            ir = 1000 + per_op["ir"] * (count + reads + pages)
            fs = 3 + per_op["fs"] * count + per_op.get("rfs", 0) * reads
            if tool == "cachegrind":
                # The jitter source's share differs per run and is left out.
                jitter = 7 * len(calls)
                text = f"events: Ir\nfn=main\n1 {ir}\nfn=jent_x\n1 {jitter}\nsummary: {ir + jitter}\n"
                calls_text = "".join(
                    f"SYSCALL[1,1](82) sys_fsync ( 5 ) --> [async] ... \n" for _ in range(fs)
                ) + "SYSCALL[1,2](98) sys_futex ( 0x1 ) --> Success(0x0) \n" * len(calls)
                # The waker: its wake-ups follow the run, not the work.
                calls_text += "SYSCALL[1,1](19) sys_eventfd2 ( 0, 526336 )[sync] --> Success(0x9) \n"
                calls_text += "SYSCALL[1,3](64) sys_write ( 9, 0x1, 8 )[sync] --> Success(0x8) \n" * len(calls)
                spawned = 2 + per_op.get("rth", 0) * reads
                calls_text += "SYSCALL[1,1](435) sys_clone3 ( 0x1, 88 )[sync] --> Success(0x10) \n" * spawned
                calls_text += "SYSCALL[1,4](99) sys_set_robust_list ( 0x1, 24 )[sync] --> Success(0x0) \n" * len(calls)
                files = {"cachegrind": text, "log": calls_text}
            else:
                files = {"log": f"==1== Total: 9 bytes in {10 + count + reads + pages} blocks\n"}
            def phase(key, n):
                digest = f"{n * 7919 + len(name):016x}"
                if differ == (name, key) and tool == "dhat":
                    digest = "ffffffffffffffff"
                return {"requests": n, "errors": 0, "answers": digest}

            phases = {"ingest": phase("ingest", count), "reads": phase("reads", reads),
                      "lists": phase("lists", pages)}
            return files, {"phases": phases}

        return run, calls

    def test_runs_each_workload_under_each_tool(self):
        run, calls = self.fake_runner({"ir": 5, "fs": 1})
        pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0")
        self.assertEqual(len(calls), 8, "four workloads, two tools")
        self.assertEqual(sorted({c[1] for c in calls}), ["cachegrind", "dhat"], "both tools")

    def test_derives_each_metric_per_operation(self):
        run, _ = self.fake_runner({"ir": 5, "fs": 1})
        got = pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0")
        self.assertEqual(got["metrics"]["create.instructions"], 5.0, "5 per create")
        self.assertEqual(got["metrics"]["create.fsyncs"], 1.0, "one sync per create")
        self.assertEqual(got["metrics"]["read.fsyncs"], 0.0, "none per read")
        self.assertEqual(got["metrics"]["read.syscalls"], 0.0, "futex, waker and thread calls are left out")
        self.assertEqual(got["metrics"]["read.threads"], 0.0, "no thread a read")
        self.assertEqual(got["metrics"]["list.allocations"], 1.0, "one block per page")
        self.assertEqual(got["arch"], "x86_64", "the arch")
        self.assertEqual(got["inputs"], INPUTS, "the inputs")

    def test_an_fsync_added_per_read_shows_as_one(self):
        run, _ = self.fake_runner({"ir": 5, "fs": 1, "rfs": 1})
        got = pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0")
        self.assertEqual(got["metrics"]["read.fsyncs"], 1.0, "the mutation, measured")

    def test_a_thread_spawned_per_read_shows_as_one(self):
        run, _ = self.fake_runner({"ir": 5, "fs": 1, "rth": 1})
        got = pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0")
        self.assertEqual(got["metrics"]["read.threads"], 1.0, "one thread a read")
        self.assertEqual(got["metrics"]["read.syscalls"], 0.0, "and no syscall more: the threads are apart")

    def test_the_measured_file_keeps_each_workloads_calls(self):
        run, _ = self.fake_runner({"ir": 5, "fs": 1})
        got = pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0")
        self.assertEqual(sorted(got["calls"]), ["base", "create", "list", "read"], "each workload")
        self.assertEqual(got["calls"]["base"]["fsync"], 3 + INPUTS["count"], "by name, as traced")

    def test_the_calls_are_no_metric_the_comparison_holds(self):
        m = measured()
        m["calls"] = {"base": {"write": 5}}
        failures, _, _ = pg.compare(baseline(), m)
        self.assertEqual(failures, [], "report only")


class Cli(unittest.TestCase):
    def run_cli(self, *argv):
        out, err = io.StringIO(), io.StringIO()
        code = pg.main(list(argv), out, err)
        return code, out.getvalue(), err.getvalue()

    def files(self, b, m):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        bp, mp = pathlib.Path(d.name, "b.json"), pathlib.Path(d.name, "m.json")
        bp.write_text(json.dumps(b))
        mp.write_text(json.dumps(m))
        return str(bp), str(mp)

    def test_compare_passes_with_exit_0(self):
        code, out, _ = self.run_cli("compare", *self.files(baseline(), measured()))
        self.assertEqual(code, 0, out)

    def test_compare_fails_with_exit_1_and_prints_the_update(self):
        code, out, err = self.run_cli(
            "compare", *self.files(baseline(), measured(**{"read.fsyncs": 101.0}))
        )
        self.assertEqual(code, 1, "a failed gate")
        self.assertIn("read.fsyncs", err, "named")
        self.assertIn('"value": 101.0', out, "the baseline an intended change would commit")

    def test_compare_passes_an_improvement_with_a_notice_and_keeps_the_new_baseline(self):
        b, m = self.files(baseline(), measured(**{"read.fsyncs": 90.0}))
        new = pathlib.Path(b).parent / "new.json"
        code, out, err = self.run_cli("compare", b, m, "--new-baseline", str(new))
        self.assertEqual(code, 0, err)
        self.assertRegex(err, r"(?m)^::notice title=[^:]*::read\.fsyncs: better", "seen on the run's page")
        self.assertEqual(json.loads(new.read_text())["metrics"]["read.fsyncs"]["value"], 90.0, "to commit as it is")
        self.assertEqual(new.read_text(), out)

    def test_the_baseline_of_an_improvement_gives_no_other_count_more_room(self):
        held = baseline()["metrics"]["read.instructions"]
        risen = held["value"] * (1 + held["tolerance"] / 2)
        files = self.files(baseline(), measured(**{"read.fsyncs": 90.0, "read.instructions": risen}))
        code, out, err = self.run_cli("compare", *files)
        self.assertEqual(code, 0, err)
        self.assertEqual(json.loads(out)["metrics"]["read.instructions"], held)

    def test_compare_fails_on_one_worse_count_among_better_ones(self):
        b, m = self.files(baseline(), measured(**{"read.fsyncs": 90.0, "create.fsyncs": 101.0}))
        code, _, err = self.run_cli("compare", b, m)
        self.assertEqual(code, 1, err)
        self.assertIn("FAILED: create.fsyncs: worse", err)

    def test_compare_of_a_missing_file_exits_2(self):
        code, _, err = self.run_cli("compare", "/nonexistent/b.json", "/nonexistent/m.json")
        self.assertEqual(code, 2, "not a verdict")
        self.assertIn("b.json", err, "the file named")

    def test_compare_of_a_file_that_is_not_json_exits_2(self):
        b, m = self.files(baseline(), measured())
        pathlib.Path(m).write_text("{")
        code, _, err = self.run_cli("compare", b, m)
        self.assertEqual(code, 2, "not a verdict")
        self.assertIn("m.json", err, "the file named")

    def test_an_unknown_command_exits_2(self):
        code, _, _ = self.run_cli("bless")
        self.assertEqual(code, 2, "usage")

    def test_the_committed_baseline_holds_every_metric(self):
        committed = json.loads((HERE / "perf-baseline.json").read_text())
        self.assertEqual(sorted(committed["metrics"]), sorted(pg.metric_names()), "every metric")
        self.assertEqual(committed["arch"], "x86_64", "CI's arch")
        for name, held in committed["metrics"].items():
            if name.endswith(".fsyncs"):
                self.assertLess(held["value"] * held["tolerance"], 1, f"{name}: one more sync fails")

    def test_the_committed_baseline_is_its_own_update(self):
        path = HERE / "perf-baseline.json"
        committed = json.loads(path.read_text())
        m = {"arch": committed["arch"], "inputs": committed["inputs"], "valgrind": committed["valgrind"],
             "metrics": {k: v["value"] for k, v in committed["metrics"].items()}}
        self.assertEqual(
            pg.baseline_text(pg.updated_baseline(committed, m)), path.read_text(),
            "the file is in the form `update` writes",
        )

    def test_the_wrapper_execs_valgrind_with_the_command(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        env = dict(os.environ, PERF_GATE_TOOL="cachegrind", PERF_GATE_OUT=d.name, PERF_GATE_DRY="1")
        done = subprocess.run(
            ["bash", str(HERE / "perf-serve.sh"), "/srv/vcon-server", "serve", "--config", "a b.toml"],
            env=env, capture_output=True, text=True, timeout=60, check=False,
        )
        self.assertEqual(done.returncode, 0, done.stderr)
        argv = json.loads(done.stdout)
        self.assertEqual(argv[0], "valgrind", "valgrind first")
        self.assertEqual(argv[-4:], ["/srv/vcon-server", "serve", "--config", "a b.toml"], "kept whole")

    def test_the_wrapper_runs_the_server_with_the_pinned_cpu_paths_on_x86_64(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        env = dict(os.environ, PERF_GATE_TOOL="dhat", PERF_GATE_OUT=d.name, PERF_GATE_DRY="1",
                   PERF_GATE_MACHINE="x86_64")
        done = subprocess.run(
            ["bash", str(HERE / "perf-serve.sh"), "/srv/vcon-server", "serve"],
            env=env, capture_output=True, text=True, timeout=60, check=False,
        )
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(json.loads(done.stdout)[0], "valgrind", "stdout is still the command")
        self.assertIn(f"perf_gate: pinned OPENSSL_ia32cap={pg.PINNED_X86_64['OPENSSL_ia32cap']}", done.stderr,
                      "the log names each pin")
        self.assertIn(f"perf_gate: pinned GLIBC_TUNABLES={pg.PINNED_X86_64['GLIBC_TUNABLES']}", done.stderr,
                      "the log names each pin")

    def test_the_wrapper_execs_valgrind_with_the_pins_in_its_environment(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        fake = pathlib.Path(d.name) / "valgrind"
        fake.write_text('#!/bin/sh\nprintf "%s|%s\\n" "$OPENSSL_ia32cap" "$GLIBC_TUNABLES"\n', encoding="utf-8")
        fake.chmod(0o755)
        env = dict(os.environ, PERF_GATE_TOOL="dhat", PERF_GATE_OUT=d.name, PERF_GATE_MACHINE="x86_64",
                   PATH=f"{d.name}:{os.environ.get('PATH', '/usr/bin:/bin')}")
        env.pop("PERF_GATE_DRY", None)
        done = subprocess.run(
            ["bash", str(HERE / "perf-serve.sh"), "/srv/vcon-server", "serve"],
            env=env, capture_output=True, text=True, timeout=60, check=False,
        )
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(
            done.stdout.strip(),
            f"{pg.PINNED_X86_64['OPENSSL_ia32cap']}|{pg.PINNED_X86_64['GLIBC_TUNABLES']}",
            "valgrind, and the server under it, start with both pins",
        )

    def test_the_wrapper_without_its_settings_exits_2(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith("PERF_GATE_")}
        done = subprocess.run(
            ["bash", str(HERE / "perf-serve.sh"), "/srv/vcon-server", "serve"],
            env=env, capture_output=True, text=True, timeout=60, check=False,
        )
        self.assertEqual(done.returncode, 2, "no tool named")
        self.assertIn("PERF_GATE_TOOL", done.stderr, "says which setting")


X86_CPUINFO = """processor\t: 0
vendor_id\t: AuthenticAMD
model name\t: AMD EPYC 7763 64-Core Processor
flags\t\t: fpu sse2 avx2 sha_ni aes
processor\t: 1
vendor_id\t: AuthenticAMD
model name\t: AMD EPYC 7763 64-Core Processor
flags\t\t: fpu sse2 avx2 sha_ni aes
"""

ARM_CPUINFO = """processor\t: 0
BogoMIPS\t: 2000.00
Features\t: fp asimd sha2 aes
CPU implementer\t: 0x41
CPU part\t: 0xd4f
"""


def cap_word(text: str, index: int) -> int:
    """The mask of the index-th `~0x...` value of an OPENSSL_ia32cap text."""
    part = text.split(":")[index]
    if not part.startswith("~0x"):
        raise AssertionError(f"not an inverted hex value: {part}")
    return int(part[3:], 16)


class PinnedCpu(unittest.TestCase):
    """The measured server runs the same code paths on every x86_64 host:
    the counts of one change must not depend on which CPU CI's runner has."""

    def test_success_x86_64_gets_both_pins_and_keeps_the_rest(self):
        env = pg.pinned_env("x86_64", {"PATH": "/bin", "HOME": "/h"})
        self.assertEqual(env["OPENSSL_ia32cap"], pg.PINNED_X86_64["OPENSSL_ia32cap"], "OpenSSL and aws-lc pin")
        self.assertEqual(env["GLIBC_TUNABLES"], pg.PINNED_X86_64["GLIBC_TUNABLES"], "glibc pin")
        self.assertEqual((env["PATH"], env["HOME"]), ("/bin", "/h"), "the rest kept")

    def test_success_a_pin_already_set_is_replaced(self):
        env = pg.pinned_env("x86_64", {"OPENSSL_ia32cap": "0x0", "GLIBC_TUNABLES": "glibc.malloc.arena_max=1"})
        self.assertEqual(env["OPENSSL_ia32cap"], pg.PINNED_X86_64["OPENSSL_ia32cap"], "the pin wins")
        self.assertEqual(env["GLIBC_TUNABLES"], pg.PINNED_X86_64["GLIBC_TUNABLES"], "the pin wins")

    def test_success_the_input_is_not_changed(self):
        given = {"PATH": "/bin"}
        pg.pinned_env("x86_64", given)
        self.assertEqual(given, {"PATH": "/bin"}, "a copy is returned")

    def test_edge_other_arches_get_no_pin(self):
        for machine in ("aarch64", "arm64", "riscv64", ""):
            self.assertEqual(pg.pinned_env(machine, {"PATH": "/bin"}), {"PATH": "/bin"}, machine)

    def test_success_the_openssl_pin_turns_off_what_the_runners_do_not_share(self):
        text = pg.PINNED_X86_64["OPENSSL_ia32cap"]
        word0, word1 = cap_word(text, 0), cap_word(text, 1)
        # Word 0 is CPUID.1 EDX in bits 0-31 and ECX in bits 32-63; word 1
        # CPUID.7 EBX in bits 0-31 and ECX in bits 32-63.
        self.assertTrue(word0 >> (32 + 30) & 1, "RDRAND is turned off")
        for name, bit in (("HLE", 4), ("RTM", 11), ("AVX512F", 16), ("AVX512DQ", 17), ("RDSEED", 18),
                          ("AVX512_IFMA", 21), ("AVX512PF", 26), ("AVX512ER", 27), ("AVX512CD", 28),
                          ("SHA", 29), ("AVX512BW", 30), ("AVX512VL", 31), ("AVX512_VBMI", 33),
                          ("AVX512_VBMI2", 38), ("GFNI", 40), ("VAES", 41), ("VPCLMULQDQ", 42),
                          ("AVX512_VNNI", 43), ("AVX512_BITALG", 44), ("AVX512_VPOPCNTDQ", 46)):
            self.assertTrue(word1 >> bit & 1, f"{name} is turned off")
        for index in (2, 3):
            self.assertEqual(cap_word(text, index), 0xFFFFFFFFFFFFFFFF, f"OpenSSL's value {index} is off whole")

    def test_success_the_openssl_pin_keeps_what_every_runner_has(self):
        text = pg.PINNED_X86_64["OPENSSL_ia32cap"]
        word0, word1 = cap_word(text, 0), cap_word(text, 1)
        for name, ecx_bit in (("SSE3", 0), ("PCLMULQDQ", 1), ("SSSE3", 9), ("FMA", 12), ("CX16", 13),
                              ("SSE4.1", 19), ("SSE4.2", 20), ("MOVBE", 22), ("POPCNT", 23), ("AES", 25),
                              ("XSAVE", 26), ("OSXSAVE", 27), ("AVX", 28), ("F16C", 29)):
            self.assertFalse(word0 >> (32 + ecx_bit) & 1, f"{name} stays")
        self.assertEqual(word0 & 0xFFFFFFFF, 0, "no CPUID.1 EDX feature (SSE, SSE2) is turned off")
        for name, bit in (("BMI1", 3), ("AVX2", 5), ("BMI2", 8), ("ERMS", 9), ("ADX", 19)):
            self.assertFalse(word1 >> bit & 1, f"{name} stays")

    def test_success_the_glibc_pin_turns_off_what_the_runners_do_not_share(self):
        text = pg.PINNED_X86_64["GLIBC_TUNABLES"]
        tunables = dict(part.split("=", 1) for part in text.split(":"))
        names = tunables["glibc.cpu.hwcaps"].split(",")
        for name in ("-AVX512F", "-AVX512CD", "-AVX512BW", "-AVX512DQ", "-AVX512VL", "-FSRM", "-RTM"):
            self.assertIn(name, names, f"{name} in the tunable")
        for name in ("-AVX", "-AVX2", "-ERMS", "-BMI2"):
            self.assertNotIn(name, names, f"{name} stays: every runner has it")
        self.assertTrue(all(n.startswith("-") for n in names), "only turns features off")
        self.assertEqual(len(names), len(set(names)), "each name once")

    def test_success_the_glibc_pin_fixes_the_cache_sizes_its_thresholds_come_from(self):
        tunables = dict(part.split("=", 1) for part in pg.PINNED_X86_64["GLIBC_TUNABLES"].split(":"))
        for name in ("glibc.cpu.x86_data_cache_size", "glibc.cpu.x86_shared_cache_size",
                     "glibc.cpu.x86_non_temporal_threshold", "glibc.cpu.x86_rep_movsb_threshold",
                     "glibc.cpu.x86_rep_stosb_threshold"):
            self.assertTrue(tunables.get(name, "").isdigit(), f"{name} is a fixed number")

    def test_success_x86_cpu_record_names_the_model_and_flags(self):
        got = pg.cpu_record(X86_CPUINFO)
        self.assertEqual(got["model"], "AMD EPYC 7763 64-Core Processor", "the model")
        self.assertEqual(got["flags"], ["aes", "avx2", "fpu", "sha_ni", "sse2"], "sorted, once each")
        self.assertEqual(got["cpus"], 2, "processors counted")

    def test_success_arm_cpu_record_names_the_part_and_features(self):
        got = pg.cpu_record(ARM_CPUINFO)
        self.assertEqual(got["model"], "implementer 0x41 part 0xd4f", "no model name: implementer and part")
        self.assertEqual(got["flags"], ["aes", "asimd", "fp", "sha2"], "the Features line")
        self.assertEqual(got["cpus"], 1, "one processor")

    def test_edge_an_empty_cpuinfo_is_unknown_not_an_error(self):
        self.assertEqual(pg.cpu_record(""), {"model": "unknown", "flags": [], "cpus": 0}, "nothing read")

    def test_success_measure_keeps_the_cpu_and_the_pins(self):
        run, _ = Measure().fake_runner({"ir": 5, "fs": 1})
        cpu = pg.cpu_record(X86_CPUINFO)
        got = pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0", cpu)
        self.assertEqual(got["cpu"], cpu, "the host's CPU is in the measured file")
        self.assertEqual(got["pinned"], pg.PINNED_X86_64, "and the pins it ran with")

    def test_edge_measure_on_another_arch_records_no_pin(self):
        run, _ = Measure().fake_runner({"ir": 5, "fs": 1})
        got = pg.measure(run, INPUTS, "aarch64", "valgrind-3.22.0", pg.cpu_record(ARM_CPUINFO))
        self.assertEqual(got["pinned"], {}, "nothing pinned")

    def test_failure_compare_does_not_judge_the_cpu(self):
        m = measured()
        m["cpu"] = {"model": "other", "flags": [], "cpus": 1}
        m["pinned"] = dict(pg.PINNED_X86_64)
        failures, _, _ = pg.compare(baseline(), m)
        self.assertEqual(failures, [], "the CPU record is a report, not a metric")


REPO = HERE.parent
CFG = "vcon_perf_inputs"


class FixedInputs(unittest.TestCase):
    """The measured server's inputs are fixed (LIST-IR-RUN-SPREAD): the
    harness builds it with `--cfg vcon_perf_inputs`, and each workload's
    two runs must have received the same answers."""

    def runner(self, differ=None):
        return Measure.fake_runner(self, {"ir": 5, "fs": 1}, differ)

    # The build.

    def test_success_the_build_makes_the_server_and_the_harness_in_release(self):
        cmd = pg.build_command()
        self.assertEqual(cmd[:2], ["cargo", "build"], "cargo build")
        for flag in ("--locked", "--release"):
            self.assertIn(flag, cmd, flag)
        self.assertEqual(
            [cmd[i + 1] for i, a in enumerate(cmd) if a == "-p"], ["vcon-server", "vcon-scale"], "both packages"
        )

    def test_success_the_build_passes_the_cfg(self):
        env = pg.build_env({"PATH": "/usr/bin"})
        self.assertEqual(env["RUSTFLAGS"], f"--cfg {CFG}", "the measurement build's flag")
        self.assertEqual(env["PATH"], "/usr/bin", "the rest of the environment kept")

    def test_edge_the_build_keeps_rustflags_already_set(self):
        env = pg.build_env({"RUSTFLAGS": "-C debuginfo=1"})
        self.assertEqual(env["RUSTFLAGS"], f"-C debuginfo=1 --cfg {CFG}", "added after the caller's")

    def test_edge_the_build_does_not_change_the_environment_it_was_given(self):
        given = {"RUSTFLAGS": "-C x"}
        pg.build_env(given)
        self.assertEqual(given, {"RUSTFLAGS": "-C x"}, "a copy is changed")

    def test_success_the_build_command_line_runs_cargo_with_the_flag(self):
        out, err = io.StringIO(), io.StringIO()
        old = os.environ.get("PERF_GATE_DRY")
        os.environ["PERF_GATE_DRY"] = "1"
        try:
            code = pg.main(["build"], out, err)
        finally:
            if old is None:
                os.environ.pop("PERF_GATE_DRY")
            else:
                os.environ["PERF_GATE_DRY"] = old
        self.assertEqual(code, 0, err.getvalue())
        shown = json.loads(out.getvalue())
        self.assertEqual(shown["command"], pg.build_command(), "the command")
        self.assertIn(f"--cfg {CFG}", shown["RUSTFLAGS"], "the flag")

    def test_success_ci_builds_the_measured_server_with_the_harness(self):
        ci = (REPO / ".github/workflows/ci.yml").read_text()
        job = ci.split("\n  perf-gate:\n", 1)[1].split("\n  scan:\n", 1)[0]
        self.assertIn("python3 -I scripts/perf_gate.py build", job, "the perf job builds through the harness")
        self.assertNotIn("cargo build", job, "and in no other way")

    # The measurement runs in the pinned ci-perf image (PERF-GATE-VALGRIND-
    # FROM-LIVE-MIRROR): valgrind and the C library are fixed there, not
    # installed from a mirror on every run (main's run 47272398410 failed so).
    def _perf_job(self):
        ci = (REPO / ".github/workflows/ci.yml").read_text()
        return ci.split("\n  perf-gate:\n", 1)[1].split("\n  scan:\n", 1)[0]

    def test_success_ci_measures_in_the_pinned_perf_image(self):
        job = self._perf_job()
        self.assertRegex(job, r"ghcr\.io/normb/vcon-server/ci-perf@sha256:[0-9a-f]{64}", "the image, by digest")
        self.assertRegex(job, r"docker run [^\n]*\"\$IMAGE\"[^\n]*\\\n[^\n]*python3 -I scripts/perf_gate\.py measure",
                         "measure runs in that image")

    def test_success_ci_pulls_the_image_through_retry(self):
        self.assertIn('scripts/retry.sh docker pull --quiet "$IMAGE"', self._perf_job(), "a registry transfer retries")

    def test_success_the_container_may_lock_its_memory(self):
        self.assertIn("--ulimit memlock=-1:-1", self._perf_job(), "the server locks all of its memory")

    def test_failure_the_perf_job_installs_no_package(self):
        job = self._perf_job()
        for word in ("apt-get", "dnf ", "Install valgrind"):
            self.assertNotIn(word, job, f"no {word!r}: valgrind comes from the image")

    def test_failure_the_container_writes_as_the_runner_user(self):
        self.assertIn('--user "$(id -u):$(id -g)"', self._perf_job(), "no root-owned file in the workspace")

    def test_edge_the_compare_step_reads_the_file_the_container_wrote(self):
        job = self._perf_job()
        self.assertIn("--out perf-measured.json", job, "measure writes it in the workspace")
        self.assertIn("compare scripts/perf-baseline.json perf-measured.json", job, "compare reads it")

    def test_failure_no_other_file_names_the_measurement_builds_flag(self):
        allowed = {
            "Cargo.toml",
            "crates/vcon-server/src/perf_inputs.rs",
            "crates/vcon-server/src/perf_inputs/tests.rs",
            "scripts/perf_gate.py",
            "scripts/test_perf_gate.py",
        }
        named = set()
        for path in REPO.rglob("*"):
            rel = path.relative_to(REPO).as_posix()
            if rel.split("/")[0] in {".git", "target", "node_modules"} or not path.is_file():
                continue
            try:
                if CFG in path.read_text(encoding="utf-8"):
                    named.add(rel)
            except (UnicodeDecodeError, OSError):
                continue
        self.assertEqual(named - allowed, set(), "only the harness and the build's own files name it")
        self.assertIn("scripts/perf_gate.py", named, "the harness passes it")

    def test_failure_the_release_build_never_has_the_flag(self):
        for rel in (".github/workflows/release.yml", "scripts/reproducible-build.sh"):
            path = REPO / rel
            if path.exists():
                self.assertNotIn(CFG, path.read_text(), rel)

    # The answers.

    def test_success_equal_answers_pass_and_are_kept(self):
        run, _ = self.runner()
        got = pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0")
        self.assertEqual(sorted(got["answers"]), ["base", "create", "list", "read"], "each workload")
        self.assertEqual(sorted(got["answers"]["list"]), ["ingest", "lists", "reads"], "each phase")

    def test_failure_list_pages_answered_differently_fail(self):
        run, _ = self.runner(differ=("list", "lists"))
        with self.assertRaises(pg.GateError) as e:
            pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0")
        self.assertIn("list", str(e.exception), "the workload named")
        self.assertIn("lists", str(e.exception), "the phase named")
        self.assertIn("not fixed", str(e.exception), "what it means")

    def test_failure_stores_answered_differently_fail(self):
        run, _ = self.runner(differ=("base", "ingest"))
        with self.assertRaisesRegex(pg.GateError, "base"):
            pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0")

    def test_failure_reads_answered_differently_fail(self):
        run, _ = self.runner(differ=("read", "reads"))
        with self.assertRaisesRegex(pg.GateError, "read"):
            pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0")

    def test_failure_a_result_without_answers_fails(self):
        run, _ = self.runner()

        def old(name, tool, count, reads, pages):
            files, result = run(name, tool, count, reads, pages)
            for phase in result["phases"].values():
                phase.pop("answers")
            return files, result

        with self.assertRaisesRegex(pg.GateError, "answers"):
            pg.measure(old, INPUTS, "x86_64", "valgrind-3.22.0")

    def test_edge_answers_compare_per_workload_not_across(self):
        run, _ = self.runner()
        got = pg.measure(run, INPUTS, "x86_64", "valgrind-3.22.0")
        self.assertNotEqual(
            got["answers"]["create"]["ingest"], got["answers"]["base"]["ingest"],
            "create stores twice as many: its answers differ from the base's, and that passes",
        )

    def test_edge_the_answers_are_no_metric_the_comparison_holds(self):
        m = measured()
        m["answers"] = {"base": {"ingest": "0"}}
        failures, _, _ = pg.compare(baseline(), m)
        self.assertEqual(failures, [], "report only")


class OneThread(unittest.TestCase):
    """The measured server runs one worker and one blocking thread: with
    four, which thread ran a task, and so which malloc arena and tcache
    served it, followed the scheduling (read.instructions 0.62% apart on 8
    runs with the inputs fixed, 0.18% with one of each; scratch PR #335)."""

    def test_success_the_default_inputs_name_one_worker_and_one_blocking_thread(self):
        inputs = pg.default_inputs(500, 500, 1000)
        self.assertEqual((inputs["workers"], inputs["blocking_threads"]), (1, 1), "one of each")
        self.assertEqual(
            (inputs["count"], inputs["reads"], inputs["pages"], inputs["seed"], inputs["mix"], inputs["concurrency"]),
            (500, 500, 1000, 7, "1:2048", 1),
            "the rest as before",
        )

    def test_success_the_server_limits_are_the_inputs_thread_counts(self):
        self.assertEqual(
            pg.server_limits({"workers": 1, "blocking_threads": 1}),
            "[limits]\nworkers = 1\nblocking_threads = 1\n",
            "the configuration scale-run.sh appends",
        )

    def test_edge_other_thread_counts_are_written_as_given(self):
        self.assertEqual(
            pg.server_limits({"workers": 2, "blocking_threads": 3}),
            "[limits]\nworkers = 2\nblocking_threads = 3\n",
            "the values, not constants",
        )

    def test_failure_inputs_without_thread_counts_are_refused(self):
        with self.assertRaisesRegex(pg.GateError, "workers"):
            pg.server_limits({"blocking_threads": 1})
        with self.assertRaisesRegex(pg.GateError, "blocking_threads"):
            pg.server_limits({"workers": 1})

    def test_success_the_runners_environment_points_scale_run_at_the_limits(self):
        env = pg.run_env({"PATH": "/usr/bin"}, pathlib.Path("/r"), "list", "dhat", pathlib.Path("/w/o"),
                         pathlib.Path("/w/limits.toml"))
        self.assertEqual(env["SCALE_CATALOG"], "/w/limits.toml", "appended to the server's configuration")
        self.assertEqual(env["SCALE_SERVE_WRAP"], "/r/scripts/perf-serve.sh", "under valgrind")
        self.assertEqual((env["PERF_GATE_TOOL"], env["PERF_GATE_OUT"]), ("dhat", "/w/o"), "the tool")
        self.assertEqual(env["SCALE_LABEL"], "perf-list-dhat", "the label")
        self.assertEqual(env["SCALE_HOLDS"], "0", "the server as it runs unless configured otherwise")
        self.assertEqual(env["PATH"], "/usr/bin", "the rest kept")

    def test_edge_an_inherited_scale_catalog_is_replaced(self):
        env = pg.run_env({"SCALE_CATALOG": "/elsewhere.toml"}, pathlib.Path("/r"), "base", "cachegrind",
                         pathlib.Path("/w/o"), pathlib.Path("/w/limits.toml"))
        self.assertEqual(env["SCALE_CATALOG"], "/w/limits.toml", "the gate's, not the caller's")

    def test_failure_a_baseline_of_four_threads_does_not_hold_a_one_thread_measurement(self):
        b = baseline()
        b["inputs"] = dict(INPUTS)
        m = measured()
        m["inputs"] = dict(INPUTS, workers=1, blocking_threads=1)
        failures, _, _ = pg.compare(b, m)
        self.assertTrue(any("input workers" in f for f in failures), failures)
        self.assertTrue(any("input blocking_threads" in f for f in failures), failures)


if __name__ == "__main__":
    unittest.main()
