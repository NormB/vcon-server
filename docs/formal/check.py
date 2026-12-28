#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Checks the audit chain model with TLC: the translation is current, the
model of the code as written passes, it fails without each rule that a Fix*
constant stands for, every witness of reachability fails, and every planted
bug in a copy of the model fails the property it breaks.

Usage: python3 -I docs/formal/check.py --tools <dir> [--only NAME ...] [--list]

<dir> holds tla2tools.jar and a JRE at jre/bin/java (or java on PATH).
Each run gets a fresh temporary directory, removed when the run ends.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
MODEL = "AuditChain"

PROPERTIES = [
    "TypeOK",
    "RolledBackNeverServed",
    "NoFalseRefusal",
    "CrashNeverLooksRolledBack",
    "AnchorCheckExact",
    "ServerRollbackNeverServed",
    "CoveredAfterCleanTick",
]

ALL_FAULTS = '{"torn", "lost", "cpFail", "srvFail", "unreadable"}'

BASE = {
    "Tenants": '{"t1", "t2"}',
    "AnchorOn": "TRUE",
    "MaxAppends": "2",
    "MaxAdmin": "1",
    "MaxCrashes": "2",
    "MaxRestores": "1",
    "MaxFaults": "1",
    "Faults": ALL_FAULTS,
    # The code as written keeps every rule (README.md names them).
    "FixTornTail": "TRUE",
    "FixUnreadable": "TRUE",
    "FixIdleCover": "TRUE",
    "FixAnchorChain": "TRUE",
    "FixTenantChain": "TRUE",
}

# The bounds of FixAnchorChain and FixTenantChain: two restores, one tenant.
TWO_RESTORES = dict(Faults='{"lost", "torn"}', MaxFaults="2", MaxRestores="2",
                    MaxCrashes="2", MaxAdmin="0", Tenants='{"t1"}')

# The model without the rules, so a change that drops one is seen.
NO_RULES = {
    "FixTornTail": "FALSE",
    "FixUnreadable": "FALSE",
    "FixIdleCover": "FALSE",
    "FixAnchorChain": "FALSE",
    "FixTenantChain": "FALSE",
}


def run(name, invariants, expect, consts=None, mutation=None, note=""):
    """expect: "pass", or the name of the invariant TLC must report."""
    merged = dict(BASE)
    merged.update(consts or {})
    return {
        "name": name,
        "consts": merged,
        "invariants": invariants,
        "expect": expect,
        "mutation": mutation,
        "note": note,
    }


ONE_TENANT = {"Tenants": '{"t1"}'}

RUNS = [
    # The code as written: every property holds under every fault.
    run("code-as-written", PROPERTIES, "pass"),
    # The same with two restores.
    run("code-as-written-two-restores", PROPERTIES, "pass", dict(TWO_RESTORES)),
    # Two tenants, two restores, every fault kind.
    run("code-as-written-two-restores-two-tenants", PROPERTIES, "pass",
        dict(MaxRestores="2")),
    # One rule left out.
    run(
        "without-tenant-chain",
        ["RolledBackNeverServed"],
        "RolledBackNeverServed",
        dict(TWO_RESTORES, FixTenantChain="FALSE"),
        note="without FixTenantChain",
    ),
    # Without the rules, what holds under every fault but a torn line.
    run(
        "without-rules-kept",
        ["TypeOK", "NoFalseRefusal", "CrashNeverLooksRolledBack", "ServerRollbackNeverServed"],
        "pass",
        dict(NO_RULES, Faults='{"lost", "cpFail", "srvFail", "unreadable"}'),
    ),
    run(
        "without-torn-tail-server",
        ["ServerRollbackNeverServed"],
        "ServerRollbackNeverServed",
        dict(NO_RULES, Faults='{"torn"}'),
        note="without FixTornTail",
    ),
    run(
        "without-torn-tail",
        ["CrashNeverLooksRolledBack"],
        "CrashNeverLooksRolledBack",
        dict(NO_RULES, Faults='{"torn"}'),
        note="without FixTornTail",
    ),
    run(
        "without-torn-tail-exact",
        ["AnchorCheckExact"],
        "AnchorCheckExact",
        dict(NO_RULES, Faults='{"torn"}'),
        note="without FixTornTail",
    ),
    run(
        "without-unreadable",
        ["RolledBackNeverServed"],
        "RolledBackNeverServed",
        dict(NO_RULES, Faults='{"unreadable"}'),
        note="without FixUnreadable",
    ),
    run(
        "without-idle-cover",
        ["CoveredAfterCleanTick"],
        "CoveredAfterCleanTick",
        dict(NO_RULES, Faults="{}"),
        note="without FixIdleCover",
    ),
    run(
        "without-anchor-chain",
        ["AnchorCheckExact"],
        "AnchorCheckExact",
        dict(
            NO_RULES,
            Faults='{"lost"}',
            MaxFaults="2",
            MaxRestores="2",
            MaxCrashes="2",
            MaxAppends="2",
            MaxAdmin="0",
            **ONE_TENANT,
        ),
        note="without FixAnchorChain",
    ),
    # Each rule alone holds what it is for.
    run("rule-torn-tail", ["CrashNeverLooksRolledBack", "AnchorCheckExact"], "pass",
        dict(NO_RULES, Faults='{"torn"}', FixTornTail="TRUE")),
    run("rule-unreadable", ["RolledBackNeverServed", "NoFalseRefusal"], "pass",
        dict(NO_RULES, Faults='{"unreadable"}', FixUnreadable="TRUE")),
    run("rule-idle-cover", ["CoveredAfterCleanTick"], "pass",
        dict(NO_RULES, Faults="{}", FixIdleCover="TRUE")),
    run("rule-anchor-chain", ["AnchorCheckExact", "ServerRollbackNeverServed"], "pass",
        dict(NO_RULES, Faults='{"lost"}', MaxFaults="2", MaxRestores="2", MaxCrashes="2",
             MaxAdmin="0", FixAnchorChain="TRUE", **ONE_TENANT)),
]

# Witnesses: in the model of the code each must be violated, so the passing run
# is not passing because nothing happens.
WITNESSES = [
    "NeverRefusesATenant",
    "NeverRefusesTheStart",
    "NeverTwoServerCheckpoints",
    "NeverServesAfterARestore",
    "NeverAnAnchorLine",
]
for w in WITNESSES:
    RUNS.append(run("witness-" + w, [w], w))

# Planted bugs, each in a copy of the model with every rule on. (old, new):
# old must occur exactly once in the model.
PLANTED = [
    (
        "bug-anchor-before-commit",
        "CrashNeverLooksRolledBack",
        (
            "TickServer:\n",
            "EarlyAnchor:\n"
            "        if (AnchorOn) {\n"
            "            afile := Append(afile, [kind |-> \"ok\", n |-> prev.n + 1, id |-> nextId]);\n"
            "            lastLine := [n |-> prev.n + 1, id |-> nextId];\n"
            "        };\n"
            "TickServer:\n",
        ),
    ),
    (
        "bug-behind-tenant-missed",
        "RolledBackNeverServed",
        ("ELSE IF mine.n < cov.n THEN \"behind\"", "ELSE IF mine.n + 1 < cov.n THEN \"behind\""),
    ),
    (
        "bug-ahead-tenant-refused",
        "NoFalseRefusal",
        (
            "        ELSE \"whole\"\n    InSrv",
            "        ELSE IF mine.n > cov.n THEN \"differs\"\n        ELSE \"whole\"\n    InSrv",
        ),
    ),
    (
        "bug-ahead-tenant-refused-crash",
        "CrashNeverLooksRolledBack",
        (
            "        ELSE \"whole\"\n    InSrv",
            "        ELSE IF mine.n > cov.n THEN \"differs\"\n        ELSE \"whole\"\n    InSrv",
        ),
    ),
    (
        "bug-anchor-behind-off-by-one",
        "AnchorCheckExact",
        ("ELSE IF SNewest(s).n < L.n THEN \"behind\"", "ELSE IF SNewest(s).n + 1 < L.n THEN \"behind\""),
    ),
    (
        "bug-anchor-behind-read-as-whole",
        "ServerRollbackNeverServed",
        ("ELSE IF SNewest(s).n < L.n THEN \"behind\"", "ELSE IF SNewest(s).n < L.n THEN \"whole\""),
    ),
    (
        "bug-refused-tenant-covered-anew",
        "RolledBackNeverServed",
        (
            "                    failed := failed + 1;\n                    cov[t] := prev.cover[t];\n                } else {",
            "                    failed := failed + 1;\n                    cov[t] := Newest(cat[t]);\n                } else {",
        ),
    ),
    (
        "bug-idle-never-covered",
        "CoveredAfterCleanTick",
        (
            "THEN prev.id # 0 /\\ prev.cover = cov /\\ prev.adminN = srv.adminCp",
            "THEN prev.id # 0",
        ),
    ),
]
for name, prop, mutation in PLANTED:
    RUNS.append(run(name, [prop], prop, mutation=mutation))

# Trace checks: each traces/<name>.jsonl, against the code as written. The
# tests of tenants/checkpoint_tests.rs that run under trace::traced write
# them (AUDIT_TLA_TRACES=1); a trace named wrong-* is written by hand and
# must be refused. A trace the spec allows ends with TraceNotDone violated;
# one it does not, with a pass.


def read_trace(name):
    events = []
    with open(os.path.join(HERE, "traces", name + ".jsonl"), encoding="utf-8") as f:
        for number, raw in enumerate(f, 1):
            raw = raw.strip()
            if not raw:
                continue
            event = json.loads(raw)
            if not isinstance(event, dict) or "e" not in event:
                raise SystemExit(f"traces/{name}.jsonl:{number}: not an event")
            events.append(event)
    return events


def trace_tenants(events):
    """The trace's tenant names, in their order: t1, t2, ..."""
    names = set()
    for event in events:
        if "t" in event:
            names.add(event["t"])
        for key in ("refused", "unchecked"):
            names.update(event.get(key, []))
    return sorted(names, key=lambda n: int(n[1:]))


def trace_consts(events):
    """The model's bounds for one trace: just what the trace does."""
    count = {}
    for event in events:
        count[event["e"]] = count.get(event["e"], 0) + 1
    unchecked = sum(len(event.get("unchecked", [])) for event in events)
    tenants = trace_tenants(events) or ["t1"]
    anchored = count.get("anchor", 0) + count.get("start_refused", 0) > 0
    return dict(
        Tenants="{" + ", ".join(f'"{t}"' for t in tenants) + "}",
        AnchorOn="TRUE" if anchored else "FALSE",
        MaxAppends=str(count.get("append", 0)),
        MaxAdmin=str(count.get("admin", 0)),
        MaxCrashes=str(count.get("stop", 0)),
        MaxRestores=str(count.get("restore_tenant", 0) + count.get("restore_server", 0)),
        Faults='{"unreadable"}' if unchecked else "{}",
        MaxFaults=str(unchecked),
    )


TRACE_NAMES = sorted(
    f[: -len(".jsonl")]
    for f in os.listdir(os.path.join(HERE, "traces"))
    if f.endswith(".jsonl")
)
for name in TRACE_NAMES:
    expect = "pass" if name.startswith("wrong-") else "TraceNotDone"
    r = run("trace-" + name, ["TraceNotDone"], expect, trace_consts(read_trace(name)))
    r["trace"] = name
    RUNS.append(r)


def tla_value(value):
    if isinstance(value, bool):
        return "TRUE" if value else "FALSE"
    if isinstance(value, int):
        return str(value)
    if isinstance(value, str):
        return '"' + value + '"'
    if isinstance(value, list):
        return "{" + ", ".join(tla_value(v) for v in value) + "}"
    raise SystemExit(f"a trace value TLC cannot take: {value!r}")


def trace_module(name):
    events = read_trace(name)
    rows = []
    for event in events:
        fields = ", ".join(f"{k} |-> {tla_value(v)}" for k, v in event.items())
        rows.append("[" + fields + "]")
    body = ",\n    ".join(rows)
    order = ", ".join(f'"{t}"' for t in (trace_tenants(events) or ["t1"]))
    return (
        "---- MODULE TraceData ----\n"
        f"\\* Written by check.py from traces/{name}.jsonl.\n"
        "EXTENDS Sequences\n"
        f"Trace == <<\n    {body}\n>>\n"
        "\\* The order the code's ticks go through the tenants (by name).\n"
        f"TraceOrder == <<{order}>>\n"
        "====\n"
    )


def java_cmd(tools):
    java = os.path.join(tools, "jre", "bin", "java")
    if not os.path.exists(java):
        java = shutil.which("java") or "java"
    return [java, "-XX:+UseParallelGC", "-cp", os.path.join(tools, "tla2tools.jar")]


def translate(tools, directory):
    out = subprocess.run(
        java_cmd(tools) + ["pcal.trans", "-nocfg", MODEL + ".tla"],
        cwd=directory, capture_output=True, text=True, timeout=300,
    )
    if out.returncode != 0 or "Translation completed." not in out.stdout:
        raise SystemExit("pcal.trans failed:\n" + out.stdout + out.stderr)
    old = os.path.join(directory, MODEL + ".old")
    if os.path.exists(old):
        os.remove(old)


def check_translation(tools):
    """The committed translation is what pcal.trans makes of the algorithm."""
    with tempfile.TemporaryDirectory() as d:
        shutil.copy(os.path.join(HERE, MODEL + ".tla"), d)
        translate(tools, d)
        with open(os.path.join(HERE, MODEL + ".tla"), encoding="utf-8") as f:
            committed = f.read()
        with open(os.path.join(d, MODEL + ".tla"), encoding="utf-8") as f:
            fresh = f.read()
    if committed != fresh:
        print("FAIL translation: AuditChain.tla's TLA+ is not the translation of its PlusCal;"
              " run pcal.trans -nocfg AuditChain.tla")
        return False
    print("ok   translation is current")
    return True


def write_cfg(path, r):
    spec = "TraceSpec" if r.get("trace") else "FullSpec"
    lines = [f"SPECIFICATION {spec}", "CONSTANTS"]
    for key, value in r["consts"].items():
        lines.append(f"    {key} = {value}")
    lines.append("INVARIANTS")
    for inv in r["invariants"]:
        lines.append(f"    {inv}")
    with open(path, "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")


def one(tools, r, workers):
    with tempfile.TemporaryDirectory() as d:
        with open(os.path.join(HERE, MODEL + ".tla"), encoding="utf-8") as f:
            text = f.read()
        if r["mutation"]:
            # The bug goes into the PlusCal and the define block above the
            # translation, which pcal.trans then writes again.
            old, new = r["mutation"]
            marker = "\\* BEGIN TRANSLATION"
            source, translation = text.split(marker, 1)
            count = source.count(old)
            if count != 1:
                raise SystemExit(f"{r['name']}: the planted bug's text occurs {count} times, not once")
            text = source.replace(old, new) + marker + translation
        with open(os.path.join(d, MODEL + ".tla"), "w", encoding="utf-8") as f:
            f.write(text)
        if r["mutation"]:
            translate(tools, d)
        module = MODEL
        if r.get("trace"):
            module = MODEL + "Trace"
            shutil.copy(os.path.join(HERE, module + ".tla"), d)
            with open(os.path.join(d, "TraceData.tla"), "w", encoding="utf-8") as f:
                f.write(trace_module(r["trace"]))
        write_cfg(os.path.join(d, module + ".cfg"), r)
        started = time.monotonic()
        out = subprocess.run(
            java_cmd(tools)
            + ["tlc2.TLC", "-workers", str(workers), "-nowarning", "-cleanup", "-difftrace",
               "-metadir", os.path.join(d, "states"), "-config", module + ".cfg", module]
            # A trace check's search ends wherever the model cannot take
            # the trace's next event; that end is not an error.
            + (["-deadlock"] if r.get("trace") else []),
            cwd=d, capture_output=True, text=True, timeout=3000,
        )
        seconds = time.monotonic() - started
    text = out.stdout + out.stderr
    states = re.search(r"([\d,]+) states generated, ([\d,]+) distinct states found", text)
    depth = re.search(r"depth of the complete state graph search is (\d+)", text)
    violated = re.search(r"Invariant (\w+) is violated", text)
    passed = "Model checking completed. No error has been found." in text
    got = "pass" if passed else (violated.group(1) if violated else "error")
    detail = (
        f"{states.group(2) if states else '?'} distinct, "
        f"{states.group(1) if states else '?'} generated, depth {depth.group(1) if depth else '?'}, "
        f"{seconds:.0f} s"
    )
    ok = got == r["expect"]
    print(f"{'ok  ' if ok else 'FAIL'} {r['name']}: expected {r['expect']}, got {got} ({detail})")
    # The counterexample of a run without a rule is printed every time;
    # another run's only when it is not what was expected.
    if got == "error" or (not ok) or r["note"].startswith("without"):
        body = text[text.find("Error:"):] if "Error:" in text else text[-4000:]
        print(body[:30000])
    return ok


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--tools", required=True)
    parser.add_argument("--workers", type=int, default=2)
    parser.add_argument("--only", action="append", default=[])
    parser.add_argument("--list", action="store_true")
    args = parser.parse_args()
    args.tools = os.path.abspath(args.tools)
    sys.stdout.reconfigure(line_buffering=True)
    if args.list:
        for r in RUNS:
            print(r["name"], "->", r["expect"], ("(" + r["note"] + ")") if r["note"] else "")
        return 0
    good = check_translation(args.tools)
    names = {r["name"] for r in RUNS}
    unknown = [n for n in args.only if n not in names]
    if unknown:
        raise SystemExit(f"no run named {unknown}")
    for r in RUNS:
        if args.only and r["name"] not in args.only:
            continue
        good = one(args.tools, r, args.workers) and good
    print("all expectations met" if good else "SOME EXPECTATIONS FAILED")
    return 0 if good else 1


if __name__ == "__main__":
    sys.exit(main())
