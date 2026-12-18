# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The rule of CI's verdict jobs: "CI success" and "CI extended success"
of .github/workflows/ci.yml, and "CI full success" of ci-full.yml.

ci.yml's jobs are in three tiers (website/content/docs/development.md,
"CI's three tiers"), told apart by their job-level condition alone:

  tier 1  no condition: every pull request runs it. "CI success", the one
          check of ci.yml the main branch's ruleset names, needs each of
          them, so a job whose check name changes with its matrix (the
          how-to scenarios) or that starts only after another job still
          gates the merge.
  tier 2  `if: TIER2`: a pull request from a branch of this repository,
          never a fork's (two of them run on self-hosted runners). "CI
          extended success" needs each of them; it is not required.
  tier 3  `if: TIER3` (inputs.full): only ci-full.yml's call of ci.yml.

  verdict  reads toJSON(needs) from NEEDS and exits 1 naming each job that
           did not succeed. Only "success" passes. A skipped job fails too:
           a job the verdict needs is skipped only when a job it needs did
           not succeed, or when the run was cancelled (a tier-2 job on a
           fork's pull request is skipped with its verdict job).
  check    reads ci.yml and ci-full.yml and exits 1 naming each way a
           verdict would not gate its tier: a job of the tier missing from
           its needs or one of another tier in them, no if: always()
           (without it a failed job skips the verdict, and a skipped check
           passes the ruleset), another name, no verdict step given the
           results, a job with a condition of no tier, a job that needs one
           of a later tier (a pull request would skip it), or a ci-full.yml
           that does not call ci.yml with `full` under "CI full success".

Found on 2026-11-03: "how-to foreground" failed on main after #100 merged,
because no ruleset named it.

Run with: python3 -I scripts/ci_success.py verdict|check
(check from the repository root; needs PyYAML).
"""

import json
import os
import pathlib
import re
import sys

JOB = "ci-success"
NAME = "CI success"
EXTENDED_JOB = "ci-extended-success"
EXTENDED_NAME = "CI extended success"
FULL_JOB = "ci-full-success"
FULL_NAME = "CI full success"
FULL_CALL = "./.github/workflows/ci.yml"
VERDICT = "scripts/ci_success.py verdict"
RESULTS = "${{ toJSON(needs) }}"
ALWAYS = re.compile(r"^(\$\{\{\s*always\(\)\s*\}\}|always\(\))$")
# The conditions of tiers 2 and 3, as the jobs write them.
TIER2 = "github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository"
TIER3 = "inputs.full"
EXTENDED_IF = f"always() && ({TIER2})"


def failures(needs):
    """One line per job in `needs` (toJSON(needs), parsed) whose result is
    not "success", in job order; a line also when there is no job."""
    if not needs:
        return ["no job results: the job needs nothing"]
    return [f"{job}: {(needs[job] or {}).get('result') or 'no result'}" for job in sorted(needs) if (needs[job] or {}).get("result") != "success"]


def as_list(value):
    if value is None:
        return []
    return [value] if isinstance(value, str) else list(value)


def tier(job):
    """1, 2 or 3 by a job's condition (module docstring), or None for a
    condition of no tier."""
    if "if" not in (job or {}):
        return 1
    return {TIER2: 2, TIER3: 3}.get(str(job["if"]).strip())


def verdict_job_problems(job_id, job, name, condition_ok, condition, members, every, where, untiered=frozenset()):
    """What is wrong with one verdict job: its name, its condition, its
    needs against `members` (the job ids of its tier) and `every` (all the
    job ids of the workflow; `untiered` of them have a condition of no
    tier, reported once by the caller), and its verdict step."""
    problems = []
    if job.get("name") != name:
        problems.append(f"{job_id} must be named '{name}', not '{job.get('name')}'")
    found = str(job.get("if", "")).strip()
    if not condition_ok(found):
        problems.append(f"{job_id} must run with if: {condition}, not {found or '(none)'}")
    needed = set(as_list(job.get("needs")))
    if members - needed:
        problems.append(f"{job_id} does not need: {', '.join(sorted(members - needed))}")
    if needed - every:
        problems.append(f"{job_id} needs jobs {where} lacks: {', '.join(sorted(needed - every))}")
    if needed & every - members - untiered:
        problems.append(f"{job_id} needs jobs of another tier: {', '.join(sorted(needed & every - members - untiered))}")
    if not any(VERDICT in str(step.get("run", "")) and (step.get("env") or {}).get("NEEDS") == RESULTS for step in job.get("steps") or []):
        problems.append(f"{job_id} has no step running '{VERDICT}' with NEEDS: {RESULTS}")
    return problems


def workflow_problems(workflow):
    """One line per way ci.yml's verdict jobs fail to gate their tiers
    (`workflow` is ci.yml, parsed)."""
    jobs = (workflow or {}).get("jobs") or {}
    if JOB not in jobs:
        return [f"ci.yml has no {JOB} job"]
    others = set(jobs) - {JOB, EXTENDED_JOB}
    tiers = {name: tier(jobs[name]) for name in others}
    untiered = {n for n, t in tiers.items() if t is None}
    problems = verdict_job_problems(
        JOB, jobs[JOB] or {}, NAME, ALWAYS.match, "always()", {n for n, t in tiers.items() if t == 1}, others, "ci.yml", untiered
    )
    second = {n for n, t in tiers.items() if t == 2}
    if EXTENDED_JOB in jobs:
        problems += verdict_job_problems(
            EXTENDED_JOB, jobs[EXTENDED_JOB] or {}, EXTENDED_NAME, lambda c: c == EXTENDED_IF, EXTENDED_IF, second, others, "ci.yml", untiered
        )
    elif second:
        problems.append(f"ci.yml has no {EXTENDED_JOB} job, which tier 2 needs")
    for name in sorted(others):
        if tiers[name] is None:
            problems.append(f"{name} has a condition of its own (if: {jobs[name]['if']}); the verdict fails a skipped job")
            continue
        later = sorted(n for n in as_list((jobs[name] or {}).get("needs")) if (tiers.get(n) or 0) > tiers[name])
        if later:
            problems.append(f"{name} (tier {tiers[name]}) needs {', '.join(later)} of a later tier, which a run of its tier skips")
    return problems


def full_problems(workflow):
    """One line per way ci-full.yml (`workflow`, parsed) fails to run all of
    ci.yml under "CI full success"."""
    jobs = (workflow or {}).get("jobs") or {}
    calls = [n for n, j in jobs.items() if str((j or {}).get("uses", "")) == FULL_CALL]
    problems = []
    if len(calls) != 1:
        return [f"ci-full.yml calls {FULL_CALL} {len(calls)} times, not once"]
    if ((jobs[calls[0]] or {}).get("with") or {}).get("full") is not True:
        problems.append(f"ci-full.yml job {calls[0]} does not call ci.yml with full: true")
    if FULL_JOB not in jobs:
        return problems + [f"ci-full.yml has no {FULL_JOB} job"]
    # What runs after the verdict (the nightly issue) is not judged by it.
    after = {n for n, j in jobs.items() if FULL_JOB in as_list((j or {}).get("needs"))}
    members = set(jobs) - {FULL_JOB} - after
    problems += verdict_job_problems(
        FULL_JOB, jobs[FULL_JOB] or {}, FULL_NAME, lambda c: c == "always()" or c.startswith("always() && "), "always() [&& ...]", members, members, "ci-full.yml"
    )
    return problems


def main(argv):
    if argv[1:] == ["verdict"]:
        problems = failures(json.loads(os.environ["NEEDS"]))
        ok = "every job succeeded"
    elif argv[1:] == ["check"]:
        import yaml  # Only this command needs it; the tests pass parsed data.

        read = lambda name: yaml.safe_load(pathlib.Path(".github/workflows", name).read_text(encoding="utf-8"))
        problems = workflow_problems(read("ci.yml")) + full_problems(read("ci-full.yml"))
        ok = f"each verdict needs every job of its tier, and {FULL_NAME} all of ci.yml"
    else:
        print("usage: ci_success.py verdict|check", file=sys.stderr)
        return 2
    for problem in problems:
        print(f"ci_success: {problem}", file=sys.stderr)
    if problems:
        return 1
    print(f"ci_success: ok ({ok})")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
