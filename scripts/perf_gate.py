#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The performance regression gate: counts that do not depend on the CPU's
speed or the host's load, per operation, held to scripts/perf-baseline.json.

CI's "perf-gate" job (ci.yml) builds the server in release mode and runs
it under valgrind through scripts/scale-run.sh (SCALE_SERVE_WRAP names
scripts/perf-serve.sh, which runs `perf_gate.py serve`). Each workload is
a fresh server, one vcon-scale client (--concurrency 1) with fixed inputs:

  base    COUNT stores
  create  2 x COUNT stores
  read    COUNT stores, then READS reads
  list    COUNT stores, then PAGES list pages of 100 (from the newest
          page again after the last, so PAGES may pass what COUNT fills)

Each runs twice: under cachegrind (instructions, as Ir, and with
--trace-syscalls the syscalls) and under DHAT (heap blocks allocated). A
metric per operation is the workload's total less that of the workload
it adds to (REFERENCE: the base for each), over
the operations it added, so start-up, the tenant's open and the shutdown
cancel out. The metrics, for each of create, read and list:

  instructions  every thread of the server, user space (cachegrind Ir),
                aws-lc's jitter entropy source left out (is_jitter)
  syscalls      every call valgrind traced but the waits and the clock
                (TIMING_CALLS), the waker's wake-ups (wake_io) and the
                thread lifecycle (THREAD_CALLS)
  fsyncs        fsync, fdatasync, syncfs and sync_file_range, in a band
                that never holds one more per operation
  threads       threads started (clone and clone3)
  allocations   heap blocks allocated (DHAT's Total)

The measured file also keeps each workload's calls by name (`calls`), to
show which call moved; no comparison reads them.

The measured server is the measurement build (`build`, MEASUREMENT_CFG):
its clock reads one fixed time and its ids are fixed sequences, so a
workload costs the same on every run and at every time of day. Each
workload's two runs (cachegrind, DHAT) must then receive the same answers
(vcon-scale's digest of each phase, kept as `answers`); measure stops when
they do not.

Wall time is not held here: it depends on the runner's CPU and on the
other tenants of its host. CI's "scale" job reports it.

  build     builds the measured server and vcon-scale in release mode with
            the measurement build's cfg (PERF_GATE_DRY prints it instead).
  measure --server S --scale B --out FILE [--count N --reads R --pages P]
            runs the eight servers and writes the measured file.
  compare BASELINE MEASURED [--other-arch-report-only] [--new-baseline F]
            exit 1 naming each metric that is worse past its tolerance,
            missing or not held, or measured with other inputs or on
            another arch. Exit 0 when there is none; a metric that is
            better past its tolerance is then a notice of the run: until a
            reviewed commit takes the baseline down, a later rise as far
            as the old one passes. After a failure stdout and F have the
            baseline that would hold the measured numbers; after a notice
            only the better ones are new in it. Exit 2 when a file cannot
            be read.
  update BASELINE MEASURED
            writes the baseline that holds MEASURED, keeping each
            tolerance, to BASELINE. Only a reviewed commit changes the
            baseline: CI never writes it.
  serve -- SERVER ARGS...
            the wrapper: execs valgrind with the tool PERF_GATE_TOOL
            (cachegrind or dhat) writing into PERF_GATE_OUT.

The tolerances were set from measured noise; scripts/perf-baseline.json's
commit says how. Run with: python3 -I scripts/perf_gate.py <command>
(from the repository root).
"""

from __future__ import annotations

import argparse
import copy
import json
import os
import pathlib
import platform
import re
import subprocess
import sys
import tempfile

OPERATIONS = ("create", "read", "list")
METRICS = ("instructions", "syscalls", "fsyncs", "threads", "allocations", "mprotects")
TOOLS = ("cachegrind", "dhat")
# The band of a metric the baseline does not hold yet.
DEFAULT_TOLERANCE = 0.02
# The band of an fsync count the baseline does not hold yet. A count is
# not a whole number (on 2026-11-27, 4.036 a create, and 1.014 and 1.012 a
# read in two runs). compare refuses a band that would hold one more sync
# per operation.
FSYNC_TOLERANCE = 0.01
# Counts of whole events a run can have one or two more of: their bands
# may carry `slack`, an absolute part (k events a run over the
# operations), and compare refuses a band that holds one more per
# operation.
EVENT_METRICS = (".fsyncs", ".threads", ".mprotects")
# Per-operation numbers are rounded to three places; two equal counts
# differ by less than half the last place.
EPSILON = 0.0005
# Every call that waits for the disk.
SYNC_CALLS = ("fsync", "fdatasync", "syncfs", "sync_file_range")
# aws-lc's jitter entropy source (crypto/fipsmodule/rand/jitter): its
# static helpers carry plain names.
JITTER_HELPERS = frozenset(
    {"rol64", "xoshiro128starstar", "uint32rotl", "ptr_to_le32", "ptr_to_le64", "le32_to_ptr", "le64_to_ptr"}
)
# Calls whose count follows the run's time: waits, wake-ups and the clock
# (a syscall under valgrind on aarch64, where the vDSO is not used).
TIMING_CALLS = frozenset(
    {"clock_gettime", "clock_nanosleep", "nanosleep", "gettimeofday", "futex", "epoll_wait",
     "epoll_pwait", "epoll_pwait2", "sched_yield"}
)
# A thread's start and end: how many threads tokio's blocking pool starts
# follows the scheduling (on 2026-11-27, 10 and 5 in two runs of one
# workload). They are the `threads` metric, not syscalls.
THREAD_CALLS = frozenset({"clone", "clone3", "set_robust_list", "rseq", "sigaltstack"})
# glibc grows a malloc arena's heap with one mprotect per new high-water
# mark, a page at a time for an arena past the main one. Since #316 the
# server keeps two arenas, and which phase a heap grows in follows which
# arena each thread lands on: the scheduling. mprotect calls, base / read
# workload, in four runs (perf-measured artifacts): main 4630c70 197 / 216;
# #316 on cd98c98 38 / 46; #316 on 4630c70 44 / 232 and 225 / 177 (one
# server binary). read.syscalls with them was 26.70, 26.69, 27.006 and
# 26.532; without them 26.662, 26.674, 26.630 and 26.628. They are the
# `mprotects` metric, not syscalls: an event count held by slack alone,
# K = 2 x the largest deviation in calls a run from the ten-run median of
# 5b53f7f's runs, over those runs and these four (3 x, the other event
# counts' rule, would hold one more per create; one more must fail).
HEAP_CALLS = frozenset({"mprotect"})
# Counts that may fall when work is added: the phase a heap grows in moves.
SIGNED_METRICS = ("mprotects",)

_SYSCALL = re.compile(r"^SYSCALL\[\d+,\d+\]\(\d+\) sys_([a-z0-9_]+) ")
_DHAT_TOTAL = re.compile(r"^==\d+== Total:\s+[\d,]+ bytes in ([\d,]+) blocks?\s*$")


class GateError(Exception):
    """The gate cannot judge: the message says why."""


def metric_names() -> list[str]:
    """Every metric the gate holds, as `<operation>.<metric>`."""
    return [f"{op}.{m}" for op in OPERATIONS for m in METRICS]


def parse_cachegrind(text: str) -> int:
    """The Ir total of a cachegrind out file run with --cache-sim=no."""
    events = [line for line in text.splitlines() if line.startswith("events:")]
    if events and events[0].split()[1:] != ["Ir"]:
        raise GateError(f"cachegrind counted {events[0]!r}, not Ir alone: run it with --cache-sim=no")
    summaries = [line for line in text.splitlines() if line.startswith("summary:")]
    if len(summaries) != 1:
        raise GateError(f"a cachegrind file has one summary line, this one {len(summaries)}")
    value = summaries[0].split(":", 1)[1].strip()
    if not value.isdigit():
        raise GateError(f"the cachegrind summary {value!r} is not a count")
    return int(value)


def is_jitter(name: str) -> bool:
    """Whether a function is aws-lc's CPU jitter entropy source, whose
    rounds follow the clock: its instructions differ from run to run."""
    return name.startswith("jent_") or "_jent_" in name or name in JITTER_HELPERS


def function_instructions(text: str) -> dict[str, int]:
    """The Ir of each function of a cachegrind out file (one event), by
    name; a name in several files is summed. The costs must add up to
    the summary."""
    out: dict[str, int] = {}
    current = None
    for line in text.splitlines():
        if line.startswith("fn="):
            current = line[3:]
            out.setdefault(current, 0)
        elif line[:1].isdigit():
            parts = line.split()
            if len(parts) != 2 or not all(p.isdigit() for p in parts):
                raise GateError(f"{line!r} is not a cost line of one event")
            if current is None:
                raise GateError(f"the cost line {line!r} comes before any function")
            out[current] += int(parts[1])
    if sum(out.values()) != parse_cachegrind(text):
        raise GateError("the functions' costs do not add up to the summary")
    return out


def steady_instructions(text: str) -> int:
    """The instructions of every function but the jitter source's."""
    return sum(n for name, n in function_instructions(text).items() if not is_jitter(name))


def steady_syscalls(counts: dict[str, int], wake: int = 0) -> int:
    """The calls but those that wait, wake or read the clock, the thread
    lifecycle and the heap's growth (metrics of their own): how many of
    them there are follows the scheduling, not the work. `wake` is
    wake_io's count."""
    left_out = TIMING_CALLS | THREAD_CALLS | HEAP_CALLS
    return sum(n for name, n in counts.items() if name not in left_out) - wake


def mprotects(counts: dict[str, int]) -> int:
    """The heap's growth steps: one mprotect each (HEAP_CALLS)."""
    return sum(counts.get(name, 0) for name in HEAP_CALLS)


def threads(counts: dict[str, int]) -> int:
    """The threads started: one clone or clone3 each."""
    return counts.get("clone", 0) + counts.get("clone3", 0)


_FD_CALL = re.compile(r"^SYSCALL\[(\d+),(\d+)\]\((\d+)\) sys_([a-z0-9_]+) \( (\d+)")
_EVENTFD = re.compile(r"^SYSCALL\[(\d+),(\d+)\]\((\d+)\) sys_eventfd2? \(")
_DONE = re.compile(r"^SYSCALL\[(\d+),(\d+)\]\((\d+)\) .*--> Success\(0x([0-9a-f]+)\)")


def wake_io(text: str) -> int:
    """The reads and writes on an eventfd, tokio's waker: each is a wake-up
    whose count follows the scheduling. An eventfd's fd is the one its
    call answered, also when the answer comes on a later line ([async]);
    a close ends it."""
    fds: set[int] = set()
    pending: set[tuple[str, str, str]] = set()
    n = 0
    for line in text.splitlines():
        made = _EVENTFD.match(line)
        if made:
            done = _DONE.match(line)
            if done:
                fds.add(int(done.group(4), 16))
            elif "[async]" in line:
                pending.add(made.groups())
            continue
        if " ... [async] --> " in line:
            done = _DONE.match(line)
            if done and done.groups()[:3] in pending:
                pending.discard(done.groups()[:3])
                fds.add(int(done.group(4), 16))
            continue
        call = _FD_CALL.match(line)
        if not call:
            continue
        name, fd = call.group(4), int(call.group(5))
        if name in ("write", "read") and fd in fds:
            n += 1
        elif name == "close":
            fds.discard(fd)
    return n


def parse_syscalls(text: str) -> dict[str, int]:
    """The calls of a valgrind --trace-syscalls log, by name. A call that
    completes later ([async]) has a second line without its name, so each
    call is counted once."""
    counts: dict[str, int] = {}
    for line in text.splitlines():
        match = _SYSCALL.match(line)
        if match:
            counts[match.group(1)] = counts.get(match.group(1), 0) + 1
    if not counts:
        raise GateError("the valgrind log names no syscall: was it run with --trace-syscalls=yes?")
    return counts


def fsyncs(counts: dict[str, int]) -> int:
    """The calls that wait for the disk."""
    return sum(counts.get(name, 0) for name in SYNC_CALLS)


def parse_dhat_blocks(text: str) -> int:
    """The heap blocks DHAT counted: its Total line."""
    found = [m.group(1) for m in map(_DHAT_TOTAL.match, text.splitlines()) if m]
    if len(found) != 1:
        raise GateError(f"a DHAT log has one Total line, this one {len(found)}")
    return int(found[0].replace(",", ""))


def per_operation(base: int, more: int, operations: int, signed: bool = False) -> float:
    """What each operation added: the difference over the operations. A
    `signed` count may fall when work is added (SIGNED_METRICS)."""
    if operations <= 0:
        raise GateError(f"{operations} operations: nothing to divide by")
    if more < base and not signed:
        raise GateError(f"a count fell from {base} to {more} when work was added: the measurement is broken")
    return round((more - base) / operations, 3)


def derive(totals: dict[str, dict[str, int]], operations: dict[str, int]) -> dict[str, float]:
    """Each metric per operation, from each workload's totals less those
    of the workload it adds to (REFERENCE)."""
    out = {}
    for op in OPERATIONS:
        ref = REFERENCE[op]
        for name in (ref, op):
            if name not in totals:
                raise GateError(f"the {name} workload was not run")
        for metric in METRICS:
            for name in (ref, op):
                if metric not in totals[name]:
                    raise GateError(f"the {name} workload has no {metric}")
            out[f"{op}.{metric}"] = per_operation(
                totals[ref][metric], totals[op][metric], operations[op], signed=metric in SIGNED_METRICS
            )
    return out


def _number(value, what: str) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise GateError(f"{what} is {value!r}, not a number")
    return float(value)


def compare(baseline: dict, measured: dict, other_arch_report_only: bool = False):
    """(failures, better, notes): each failure fails the gate, each count
    in `better` is past its tolerance on the good side, and the notes are
    the report."""
    failures: list[str] = []
    better: list[str] = []
    notes: list[str] = []
    if measured.get("arch") != baseline.get("arch"):
        why = (
            f"measured on {measured.get('arch')}, the baseline is of {baseline.get('arch')}: "
            "instruction counts of one arch hold nothing on another"
        )
        if other_arch_report_only:
            notes.append(f"report only: {why}")
        else:
            failures.append(why)
    if baseline.get("valgrind") and baseline.get("valgrind") != measured.get("valgrind"):
        notes.append(
            f"the baseline was measured with {baseline.get('valgrind')}, this run with {measured.get('valgrind')}"
        )
    for key in sorted(set(baseline.get("inputs", {})) | set(measured.get("inputs", {}))):
        if baseline.get("inputs", {}).get(key) != measured.get("inputs", {}).get(key):
            failures.append(
                f"input {key} is {measured.get('inputs', {}).get(key)!r}, the baseline's "
                f"{baseline.get('inputs', {}).get(key)!r}: the numbers are of another workload"
            )
    held = baseline.get("metrics", {})
    got = measured.get("metrics", {})
    for name in sorted(set(held) | set(got)):
        if name not in got:
            failures.append(f"{name}: held by the baseline, not measured")
            continue
        if name not in held:
            failures.append(f"{name}: measured, not held by the baseline")
            continue
        base = _number(held[name].get("value"), f"the baseline's {name}")
        tolerance = _number(held[name].get("tolerance"), f"the tolerance of {name}")
        if not 0 <= tolerance < 1:
            raise GateError(f"the tolerance of {name} is {tolerance}: it must be at least 0 and under 1")
        slack = _number(held[name].get("slack", 0), f"the slack of {name}")
        if slack < 0:
            raise GateError(f"the slack of {name} is {slack}: it must be at least 0")
        if name.endswith(EVENT_METRICS) and base * tolerance + slack >= 1:
            raise GateError(
                f"the band of {name} holds {base * tolerance + slack} more per operation: one more must fail"
            )
        value = _number(got[name], f"the measured {name}")
        change = f"{(value - base) / base * 100:+.2f}%" if base else "from 0"
        band = f"tolerance {tolerance * 100:.2f}%" + (f", slack {slack}" if slack else "")
        notes.append(f"{name}: {base} -> {value} ({change}, {band})")
        if value > base * (1 + tolerance) + slack + EPSILON:
            failures.append(f"{name}: worse, {value} against {base} ({change}; {band})")
        elif value < base * (1 - tolerance) - slack - EPSILON:
            better.append(f"{name}: better, {value} against {base} ({change}): commit the baseline with {value}")
    if other_arch_report_only and measured.get("arch") != baseline.get("arch"):
        # Nothing of another arch fails; each would-be failure is reported.
        notes.extend(f"report only: {f}" for f in failures + better)
        failures, better = [], []
    return failures, better, notes


def updated_baseline(baseline: dict, measured: dict, only=None) -> dict:
    """The baseline that holds `measured`, each tolerance kept; with `only`,
    those metrics alone, and each other one as it was held."""
    held = baseline.get("metrics", {})
    metrics = {}
    for name, value in measured["metrics"].items():
        if name in held:
            tolerance = held[name]["tolerance"]
        elif name.endswith(".fsyncs"):
            tolerance = FSYNC_TOLERANCE
        elif name.endswith(".mprotects"):
            # Held by slack alone: per operation it is near 0 and may fall.
            tolerance = 0.0
        else:
            tolerance = DEFAULT_TOLERANCE
        if only is not None and name not in only:
            value = held[name]["value"]
        metrics[name] = {"value": value, "tolerance": tolerance}
        if name in held and "slack" in held[name]:
            metrics[name]["slack"] = held[name]["slack"]
    return {
        "arch": measured["arch"],
        "inputs": copy.deepcopy(measured["inputs"]),
        "valgrind": measured.get("valgrind"),
        "metrics": metrics,
    }


def baseline_text(baseline: dict) -> str:
    """The baseline file's text."""
    return json.dumps(baseline, indent=2, sort_keys=True) + "\n"


# The code paths the measured server runs on x86_64, pinned to the
# features every GitHub x86_64 runner the gate has met shares: the
# libraries pick an implementation by CPUID, valgrind passes CPUID through
# filtered, and GitHub's runners differ in CPU model from job to job, so
# without a pin one change measured different instruction counts on
# different runs (LIST-IR-RUN-SPREAD: list.instructions 1.36% apart on
# unchanged server code). This is a measurement setting, not a criterion.
# Kept: AVX, AVX2, AES-NI, PCLMULQDQ, FMA, F16C, MOVBE, BMI1/2, ADX, ERMS
# (what production runs). Turned off: what some runners lack. Each
# measured file records the host's flags (`cpu`); a runner without a kept
# feature means that feature is turned off here too.
#
# OPENSSL_ia32cap is read by OpenSSL 3 (openssl-src, inside SQLCipher;
# crypto/cpuid.c) and by aws-lc (aws-lc-sys; crypto/fipsmodule/cpucap/
# cpu_intel.c) in the same form: `~` before a value turns its bits off;
# the first value is CPUID.1 EDX (bits 0-31) and ECX (bits 32-63), the
# second CPUID.7 EBX (bits 0-31) and ECX (bits 32-63). Off in the first:
# ECX bit 30 RDRAND. Off in the second: EBX bits 4 HLE, 11 RTM,
# 16 AVX512F, 17 AVX512DQ, 18 RDSEED, 21 AVX512_IFMA, 26 AVX512PF,
# 27 AVX512ER, 28 AVX512CD, 29 SHA, 30 AVX512BW, 31 AVX512VL; ECX bits
# 1 AVX512_VBMI, 6 AVX512_VBMI2, 8 GFNI, 9 VAES, 10 VPCLMULQDQ,
# 11 AVX512_VNNI, 12 AVX512_BITALG, 14 AVX512_VPOPCNTDQ. OpenSSL also
# reads two more values (later leaves: AVX-VNNI, AVX10, SHA512); they are
# turned off whole, and aws-lc does not read them.
# GLIBC_TUNABLES: glibc.cpu.hwcaps turns off, in glibc's own choice of
# memcpy, strlen and the rest, the AVX-512 forms, FSRM and RTM
# (sysdeps/x86/cpu-tunables.c; a name glibc does not know is ignored),
# and the cache sizes and copy thresholds glibc otherwise reads from the
# CPU are fixed, so the same copy takes the same path on every model.
# Rust code that detects features itself (std's is_x86_feature_detected)
# reads valgrind's CPUID and is not pinned.
PINNED_X86_64 = {
    "OPENSSL_ia32cap": "~0x4000000000000000:~0x5f42fc270810:~0xffffffffffffffff:~0xffffffffffffffff",
    "GLIBC_TUNABLES": ":".join((
        "glibc.cpu.hwcaps=" + ",".join(
            f"-{name}" for name in (
                "AVX512F", "AVX512CD", "AVX512BW", "AVX512DQ", "AVX512ER", "AVX512PF", "AVX512VL",
                "AVX_VNNI", "FSRM", "RTM",
            )
        ),
        "glibc.cpu.x86_data_cache_size=32768",
        "glibc.cpu.x86_shared_cache_size=1048576",
        "glibc.cpu.x86_non_temporal_threshold=786432",
        "glibc.cpu.x86_rep_movsb_threshold=2048",
        "glibc.cpu.x86_rep_stosb_threshold=2048",
    )),
}


def pinned(machine: str) -> dict[str, str]:
    """The pins the server runs with on `machine` (none but on x86_64)."""
    return dict(PINNED_X86_64) if machine == "x86_64" else {}


def pinned_env(machine: str, environ) -> dict[str, str]:
    """A copy of `environ` with the pins of `machine` set over it."""
    env = dict(environ)
    env.update(pinned(machine))
    return env


def cpu_record(cpuinfo: str) -> dict:
    """The host's CPU, from /proc/cpuinfo's text: its model, its feature
    flags (sorted, once each) and how many processors it lists."""
    fields: dict[str, str] = {}
    cpus = 0
    for line in cpuinfo.splitlines():
        key, sep, value = line.partition(":")
        if not sep:
            continue
        key, value = key.strip(), value.strip()
        if key == "processor":
            cpus += 1
        fields.setdefault(key, value)
    if "model name" in fields:
        model = fields["model name"]
    elif "CPU part" in fields:
        model = f"implementer {fields.get('CPU implementer', '?')} part {fields['CPU part']}"
    else:
        model = "unknown"
    flags = fields.get("flags", fields.get("Features", ""))
    return {"model": model, "flags": sorted(set(flags.split())), "cpus": cpus}


def valgrind_command(tool: str, out_dir: str, argv: list[str]) -> list[str]:
    """The valgrind command that runs `argv` under `tool`."""
    if not argv:
        raise GateError("no server command to run under valgrind")
    log = f"--log-file={out_dir}/valgrind.log"
    if tool == "cachegrind":
        return [
            "valgrind", "--tool=cachegrind", "--cache-sim=no",
            f"--cachegrind-out-file={out_dir}/cachegrind.out", "--trace-syscalls=yes", log, *argv,
        ]
    if tool == "dhat":
        return ["valgrind", "--tool=dhat", f"--dhat-out-file={out_dir}/dhat.json", log, *argv]
    raise GateError(f"the tool {tool!r} is not one of {', '.join(TOOLS)}")


# The measured server's inputs are fixed (LIST-IR-RUN-SPREAD; measured on
# CI, scratch pull request #334). Its clock and its random ids changed the
# counts from run to run: a list page writes 200 times, and a field of a
# time under 10 is padded one character at a time through serde_json's
# escaping (list.instructions about 0.9% higher before 10:00 UTC than
# after), and a random version id moves its row in SQLite's b-trees (the
# pages written differed on every runner). Built with this cfg, the server
# reads one fixed time and draws each kind of id from a fixed sequence
# (crates/vcon-server/src/perf_inputs.rs); no other build can. Keys,
# secrets, nonces and IVs stay random: they change no count.
MEASUREMENT_CFG = "vcon_perf_inputs"


def build_command() -> list[str]:
    """The build of the measured server and of the harness's client."""
    return ["cargo", "build", "--locked", "--release", "-p", "vcon-server", "-p", "vcon-scale"]


def build_env(environ) -> dict[str, str]:
    """A copy of `environ` whose RUSTFLAGS add the measurement build's cfg
    after any the caller set."""
    env = dict(environ)
    flags = f"--cfg {MEASUREMENT_CFG}"
    env["RUSTFLAGS"] = f"{env['RUSTFLAGS']} {flags}" if env.get("RUSTFLAGS") else flags
    return env


def answers(result: dict, what: str) -> dict[str, str]:
    """The digest of each phase's answers in vcon-scale's result."""
    try:
        return {phase: result["phases"][phase]["answers"] for phase in _PHASE.values()}
    except (KeyError, TypeError) as e:
        raise GateError(f"{what}: vcon-scale's result has no answers digest ({e}): rebuild it") from e


def same_answers(name: str, first: dict, second: dict) -> dict[str, str]:
    """The answers of the workload `name`'s two runs, which must be equal:
    with the server's inputs fixed, a workload's answers are the same
    bytes every time it runs."""
    one, two = answers(first, f"{name} under cachegrind"), answers(second, f"{name} under dhat")
    moved = [phase for phase in one if one[phase] != two[phase]]
    if moved:
        raise GateError(
            f"the {name} workload's {', '.join(moved)} answers differ between its two runs: the server's "
            f"inputs are not fixed (was it built with `perf_gate.py build`?), so its counts would follow "
            "the run"
        )
    return one


def default_inputs(count: int, reads: int, pages: int) -> dict:
    """The inputs of a measure: the workloads' sizes, vcon-scale's seed, mix
    and clients, and the measured server's threads. One worker and one
    blocking thread: with four, which thread ran a task, and so which
    malloc arena and tcache served it, followed the scheduling;
    read.instructions spread 0.62% over 8 runs on 2 CPU models with the
    inputs fixed, and 0.18% with one of each (scratch pull request #335)."""
    return {"count": count, "reads": reads, "pages": pages, "seed": 7, "mix": "1:2048", "concurrency": 1,
            "workers": 1, "blocking_threads": 1}


def server_limits(inputs: dict) -> str:
    """The configuration scale-run.sh appends to the measured server's
    (SCALE_CATALOG): its thread counts from `inputs`."""
    for key in ("workers", "blocking_threads"):
        if key not in inputs:
            raise GateError(f"the inputs name no {key}: the measured server's threads must be fixed")
    return f"[limits]\nworkers = {inputs['workers']}\nblocking_threads = {inputs['blocking_threads']}\n"


def run_env(environ, root: pathlib.Path, name: str, tool: str, out: pathlib.Path,
            limits: pathlib.Path) -> dict[str, str]:
    """The environment of one scale-run.sh: the server under valgrind
    (`tool`, writing into `out`) with the configuration in `limits`."""
    return dict(
        environ,
        SCALE_SERVE_WRAP=str(root / "scripts/perf-serve.sh"),
        SCALE_START_SECONDS="300",
        SCALE_LABEL=f"perf-{name}-{tool}",
        SCALE_CATALOG=str(limits),
        SCALE_HOLDS="0",
        PERF_GATE_TOOL=tool,
        PERF_GATE_OUT=str(out),
    )


def workloads(count: int, reads: int, pages: int) -> dict[str, tuple[int, int, int]]:
    """(stores, reads, list pages) of each workload."""
    if pages < 1:
        raise GateError("no list pages: the list's counts would measure nothing")
    # vcon-scale asks for the newest page again after the last
    # (vcon_scale::pages::follow), so PAGES may pass the pages COUNT fills.
    return {
        "base": (count, 0, 0),
        "create": (2 * count, 0, 0),
        "read": (count, reads, 0),
        "list": (count, 0, pages),
    }


def scale_flags(inputs: dict, reads: int, pages: int) -> list[str]:
    """vcon-scale's flags after scale-run.sh's `--`: every input fixed."""
    return [
        "--concurrency", str(inputs["concurrency"]), "--reads", str(reads), "--list-pages", str(pages),
        "--seed", str(inputs["seed"]), "--mix", inputs["mix"],
        # The counts do not depend on the load; the start guard is for timings.
        "--max-load", "1000000",
    ]


_PHASE = {"create": "ingest", "read": "reads", "list": "lists"}
# The workload each operation's workload adds to.
REFERENCE = {"create": "base", "read": "base", "list": "base"}


def operations(base_result: dict, result: dict, workload: str) -> int:
    """The operations `workload` added to the base, from the two result
    files vcon-scale wrote (their `phases`); a run with an answered error
    is refused."""
    counts = {}
    for key, which in (("base", base_result), ("run", result)):
        for phase in _PHASE.values():
            try:
                errors = which["phases"][phase]["errors"]
                counts[key, phase] = which["phases"][phase]["requests"]
            except (KeyError, TypeError) as e:
                raise GateError(f"vcon-scale's result has no {phase} phase with its counts ({e})") from e
            if errors:
                raise GateError(f"{errors} {phase} requests failed: the counts include other work")
    phase = _PHASE[workload]
    added = counts["run", phase] - counts["base", phase]
    if added <= 0:
        raise GateError(f"the {workload} workload added no {phase} request")
    return added


def measure(run, inputs: dict, arch: str, valgrind: str, cpu: dict | None = None) -> dict:
    """Runs every workload under each tool with `run(name, tool, count,
    reads, pages)`, which answers (files, vcon-scale's result), and derives
    the metrics. The measured file also keeps the host's CPU (`cpu`) and
    the pins the server ran with; no comparison reads them."""
    plan = workloads(inputs["count"], inputs["reads"], inputs["pages"])
    totals: dict[str, dict[str, int]] = {}
    traced: dict[str, dict[str, int]] = {}
    results = {}
    answered = {}
    for name, (count, reads, pages) in plan.items():
        files, result = run(name, "cachegrind", count, reads, pages)
        calls = parse_syscalls(files["log"])
        totals[name] = {
            "instructions": steady_instructions(files["cachegrind"]),
            "syscalls": steady_syscalls(calls, wake_io(files["log"])),
            "fsyncs": fsyncs(calls),
            "threads": threads(calls),
            "mprotects": mprotects(calls),
        }
        traced[name] = dict(sorted(calls.items()))
        results[name] = result
        files, again = run(name, "dhat", count, reads, pages)
        totals[name]["allocations"] = parse_dhat_blocks(files["log"])
        answered[name] = same_answers(name, result, again)
    ops = {op: operations(results[REFERENCE[op]], results[op], op) for op in OPERATIONS}
    # The calls by name are kept for the report (which call moved); no
    # comparison reads them.
    return {"arch": arch, "inputs": dict(inputs), "valgrind": valgrind, "metrics": derive(totals, ops),
            "calls": traced, "cpu": cpu, "pinned": pinned(arch), "answers": answered}


def _real_runner(server: str, scale: str, inputs: dict, root: pathlib.Path, work: pathlib.Path):
    """A runner that starts scale-run.sh. It runs valgrind and a server,
    so no unit test drives it: CI's perf-gate job does, every run."""

    limits = work / "limits.toml"
    limits.write_text(server_limits(inputs))

    def run(name, tool, count, reads, pages):
        out = work / f"{name}-{tool}"
        out.mkdir()
        env = run_env(os.environ, root, name, tool, out, limits)
        result_file = out / "scale.json"
        cmd = [str(root / "scripts/scale-run.sh"), server, scale, str(count), str(result_file), str(work),
               "--", *scale_flags(inputs, reads, pages)]
        done = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=1800, check=False)
        if done.returncode != 0:
            raise GateError(f"{name} under {tool}: scale-run.sh exited {done.returncode}: {done.stderr[-2000:]}")
        files = {"log": (out / "valgrind.log").read_text()}
        if tool == "cachegrind":
            files["cachegrind"] = (out / "cachegrind.out").read_text()
        return files, json.loads(result_file.read_text())

    return run


def _read_json(path: str):
    try:
        return json.loads(pathlib.Path(path).read_text())
    except (OSError, ValueError) as e:
        raise GateError(f"{path}: {e}") from e


def _serve(argv: list[str], err) -> int:
    tool = os.environ.get("PERF_GATE_TOOL")
    out = os.environ.get("PERF_GATE_OUT")
    if not tool or not out:
        print("perf_gate serve: PERF_GATE_TOOL and PERF_GATE_OUT must name the tool and its directory", file=err)
        return 2
    cmd = valgrind_command(tool, out, argv)
    # PERF_GATE_MACHINE stands for the host's arch in the wrapper's tests.
    machine = os.environ.get("PERF_GATE_MACHINE") or platform.machine()
    env = pinned_env(machine, os.environ)
    for name, value in pinned(machine).items():
        print(f"perf_gate: pinned {name}={value}", file=err)
    if os.environ.get("PERF_GATE_DRY"):
        print(json.dumps(cmd))
        return 0
    os.execvpe(cmd[0], cmd, env)
    return 2  # not reached


def main(argv: list[str], out=sys.stdout, err=sys.stderr) -> int:
    if argv[:1] == ["serve"]:
        rest = argv[1:]
        if rest[:1] == ["--"]:
            rest = rest[1:]
        return _serve(rest, err)
    if argv == ["build"]:
        cmd, env = build_command(), build_env(os.environ)
        if os.environ.get("PERF_GATE_DRY"):
            print(json.dumps({"command": cmd, "RUSTFLAGS": env["RUSTFLAGS"]}), file=out)
            return 0
        print(f"perf_gate: RUSTFLAGS={env['RUSTFLAGS']} {' '.join(cmd)}", file=err)
        return subprocess.run(cmd, env=env, check=False).returncode
    parser = argparse.ArgumentParser(prog="perf_gate.py")
    sub = parser.add_subparsers(dest="command", required=True)
    m = sub.add_parser("measure")
    m.add_argument("--server", required=True)
    m.add_argument("--scale", required=True)
    m.add_argument("--out", required=True)
    m.add_argument("--count", type=int, default=500)
    m.add_argument("--reads", type=int, default=500)
    # 1,000: the syscall noise of a run is a number of calls (on ten CI
    # runs, up to 50 from the base's median), spread over the pages.
    m.add_argument("--pages", type=int, default=1000)
    for name in ("compare", "update"):
        c = sub.add_parser(name)
        c.add_argument("baseline")
        c.add_argument("measured")
        if name == "compare":
            c.add_argument("--other-arch-report-only", action="store_true")
            c.add_argument("--new-baseline", type=pathlib.Path)
    try:
        args = parser.parse_args(argv)
    except SystemExit:
        return 2
    try:
        if args.command == "measure":
            root = pathlib.Path(__file__).resolve().parent.parent
            inputs = default_inputs(args.count, args.reads, args.pages)
            version = subprocess.run(["valgrind", "--version"], capture_output=True, text=True,
                                     timeout=60, check=True).stdout.strip()
            with tempfile.TemporaryDirectory(prefix="perf-gate.") as work:
                run = _real_runner(os.path.realpath(args.server), os.path.realpath(args.scale), inputs, root,
                                   pathlib.Path(work))
                try:
                    cpu = cpu_record(pathlib.Path("/proc/cpuinfo").read_text(encoding="utf-8"))
                except OSError:
                    cpu = cpu_record("")
                print(f"perf_gate: cpu {cpu['model']} ({cpu['cpus']} processors); flags {' '.join(cpu['flags'])}",
                      file=err)
                result = measure(run, inputs, platform.machine(), version, cpu)
            pathlib.Path(args.out).write_text(json.dumps(result, indent=2, sort_keys=True) + "\n")
            print(json.dumps(result, indent=2, sort_keys=True), file=out)
            return 0
        baseline = _read_json(args.baseline)
        measured = _read_json(args.measured)
        if args.command == "update":
            pathlib.Path(args.baseline).write_text(baseline_text(updated_baseline(baseline, measured)))
            return 0
        failures, better, notes = compare(baseline, measured, args.other_arch_report_only)
    except GateError as e:
        print(f"perf_gate: {e}", file=err)
        return 2
    for note in notes:
        print(note, file=err)
    for failure in failures:
        print(f"perf_gate: FAILED: {failure}", file=err)
    for name in better:
        print(f"::notice title=Performance::{name}", file=err)
    if failures or better:
        # An improvement moves no other count, or the ones that rose inside
        # their tolerance would get room to rise again.
        only = None if failures else {line.partition(": ")[0] for line in better}
        text = baseline_text(updated_baseline(baseline, measured, only))
        print(text, end="", file=out)
        if args.new_baseline:
            args.new_baseline.write_text(text, encoding="utf-8")
    if failures:
        return 1
    print(f"perf_gate: {'no metric is worse' if better else 'every metric is inside its tolerance'}", file=err)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
