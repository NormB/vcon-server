# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Samples the memory of a CI test step: every period, the host's available
memory and load, and the resident (VmRSS) and locked (VmLck) memory and
threads of the server and test-runner processes, with the peak so far.

Why (backlog CI-PG16-JOB-LOST): on 2026-11-20 a "catalog backends
(PostgreSQL 16)" job stopped reporting in its test step and ran out its
45 minutes; no post step ran and its log was lost, so nothing showed what
the runner was doing. The servers under test lock all their memory
(mlockall), and VmLck per server was measured at 1-2.3 GB, far above its
RSS. So the step runs this sampler around its tests. Each line goes to the
job log and to a file the job uploads as an artifact, and each line holds
the peak so far, so a step that is ended keeps what it saw.

Run with: python3 -I scripts/ci_sampler.py <file> [--every SECONDS]
until SIGTERM or SIGINT, which writes the peak line and exits 0.
CI_SAMPLER_PROC names another directory to read as /proc (for the tests).
"""

import copy
import datetime
import os
import pathlib
import signal
import sys
import time

# The processes whose memory is summed by name: the server the tests start
# and the test runner. /proc/<pid>/status's Name is at most 15 characters.
NAMES = ("vcon-server", "cargo-nextest")
EVERY = 30.0


def _kib(value):
    return int(value.split()[0])


def parse_status(text):
    """Name, VmRSS, VmLck (kB) and Threads of a /proc/<pid>/status text, or
    None without a Name line. A kernel thread has no Vm lines: 0."""
    fields = {}
    for raw in text.splitlines():
        key, sep, value = raw.partition(":")
        if sep:
            fields[key.strip()] = value.strip()
    if "Name" not in fields:
        return None
    try:
        return {
            "name": fields["Name"],
            "rss_kib": _kib(fields["VmRSS"]) if "VmRSS" in fields else 0,
            "lck_kib": _kib(fields["VmLck"]) if "VmLck" in fields else 0,
            "threads": int(fields.get("Threads", "0")),
        }
    except (ValueError, IndexError):
        return None


def parse_meminfo(text):
    """MemAvailable and MemTotal (kB) of a /proc/meminfo text, or None."""
    fields = {}
    for raw in text.splitlines():
        key, sep, value = raw.partition(":")
        if sep:
            fields[key.strip()] = value.strip()
    try:
        return {"available_kib": _kib(fields["MemAvailable"]), "total_kib": _kib(fields["MemTotal"])}
    except (KeyError, ValueError, IndexError):
        return None


def parse_loadavg(text):
    """The one-minute load of a /proc/loadavg text, or None."""
    try:
        return float(text.split()[0])
    except (ValueError, IndexError):
        return None


def _read(path):
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None


def snapshot(proc_root, names=NAMES):
    """One sample of the directory `proc_root`, laid out as /proc."""
    root = pathlib.Path(proc_root)
    mem = parse_meminfo(_read(root / "meminfo") or "") or {"available_kib": None, "total_kib": None}
    load_text = _read(root / "loadavg")
    by_name = {n: {"count": 0, "rss_kib": 0, "lck_kib": 0, "threads": 0} for n in names}
    try:
        entries = list(root.iterdir())
    except OSError:
        entries = []
    for entry in entries:
        if not entry.name.isdigit():
            continue
        # A process can end between the listing and the read.
        text = _read(entry / "status")
        if text is None:
            continue
        found = parse_status(text)
        if found is None or found["name"] not in by_name:
            continue
        total = by_name[found["name"]]
        total["count"] += 1
        for key in ("rss_kib", "lck_kib", "threads"):
            total[key] += found[key]
    return {
        "available_kib": mem["available_kib"],
        "total_kib": mem["total_kib"],
        "load": parse_loadavg(load_text) if load_text is not None else None,
        "by_name": by_name,
    }


def update_peak(peak, snap):
    """The peak after `snap`: the least available memory, the most load,
    and for each name the most of each figure, each on its own. Neither
    argument is changed."""
    if peak is None:
        return copy.deepcopy(snap)
    out = copy.deepcopy(peak)
    if snap["available_kib"] is not None and (out["available_kib"] is None or snap["available_kib"] < out["available_kib"]):
        out["available_kib"] = snap["available_kib"]
    if out["total_kib"] is None:
        out["total_kib"] = snap["total_kib"]
    if snap["load"] is not None and (out["load"] is None or snap["load"] > out["load"]):
        out["load"] = snap["load"]
    for name, figures in snap["by_name"].items():
        kept = out["by_name"].setdefault(name, dict(figures))
        for key, value in figures.items():
            kept[key] = max(kept[key], value)
    return out


def _mib(kib):
    return "unknown" if kib is None else f"{kib // 1024}"


def _load(value):
    return "unknown" if value is None else f"{value:.2f}"


def _memory(snap, joiner):
    if snap["available_kib"] is None:
        return "available unknown"
    return f"available{joiner}{_mib(snap['available_kib'])} of {_mib(snap['total_kib'])} MiB"


def line(clock, snap, peak):
    """The line written for one sample, with the peak so far."""
    parts = [f"ci_sampler: {clock} load {_load(snap['load'])} {_memory(snap, ' ')}"]
    for name, f in snap["by_name"].items():
        parts.append(f"{name} {f['count']} rss {_mib(f['rss_kib'])} MiB lck {_mib(f['lck_kib'])} MiB threads {f['threads']}")
    server = peak["by_name"].get(NAMES[0], {"rss_kib": 0, "lck_kib": 0})
    available = "unknown" if peak["available_kib"] is None else f"{_mib(peak['available_kib'])} MiB"
    parts.append(f"peak so far: available {available}, {NAMES[0]} rss {_mib(server['rss_kib'])} MiB lck {_mib(server['lck_kib'])} MiB")
    return " | ".join(parts)


def peak_line(peak):
    """The line written when the sampler is ended."""
    if peak is None:
        return "ci_sampler: peak: no sample was taken"
    parts = [f"ci_sampler: peak: load {_load(peak['load'])}, {_memory(peak, ' at least ')}"]
    for name, f in peak["by_name"].items():
        parts.append(f"{name} at most {f['count']}, rss {_mib(f['rss_kib'])} MiB, lck {_mib(f['lck_kib'])} MiB, threads {f['threads']}")
    return " | ".join(parts)


class _Stop(Exception):
    pass


# How a line reaches stdout; a test replaces it to send a signal mid-line.
_echo = print

STOP_SIGNALS = {signal.SIGTERM, signal.SIGINT}


def write_line(out, text):
    """Write TEXT to OUT and to stdout as one step (CI-SAMPLER-STOP-SPLITS-A-LINE).

    The stop handler raises at once, so a signal that arrived between the
    file's flush and the print lost the stdout copy: on 2026-12-02 the file
    held one sample line more than the job log. The stop signals are held
    while the line is written and delivered after it, so a line reaches both
    outputs or neither.
    """
    held = signal.pthread_sigmask(signal.SIG_BLOCK, STOP_SIGNALS)
    try:
        out.write(text + "\n")
        out.flush()
        _echo(text, flush=True)
    finally:
        signal.pthread_sigmask(signal.SIG_SETMASK, held)


def _stop(signum, frame):
    raise _Stop()


def main(argv):
    args = argv[1:]
    every = EVERY
    if len(args) == 3 and args[1] == "--every":
        try:
            every = float(args[2])
        except ValueError:
            args = []
        args = args[:1]
    if len(args) != 1 or every <= 0:
        print("usage: ci_sampler.py <file> [--every SECONDS]", file=sys.stderr)
        return 2
    root = os.environ.get("CI_SAMPLER_PROC", "/proc")
    peak = None
    signal.signal(signal.SIGTERM, _stop)
    signal.signal(signal.SIGINT, _stop)
    with open(args[0], "a", encoding="utf-8") as out:

        def write(text):
            write_line(out, text)

        try:
            while True:
                snap = snapshot(root)
                peak = update_peak(peak, snap)
                clock = datetime.datetime.now(datetime.timezone.utc).strftime("%H:%M:%SZ")
                write(line(clock, snap, peak))
                time.sleep(every)
        except _Stop:
            pass
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        write(peak_line(peak))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
