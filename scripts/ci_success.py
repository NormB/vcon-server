# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""The rule of CI's verdict jobs: "CI success", "CI extended success" and
"CI full success" of .github/workflows/ci.yml, and the verdict of
ci-full.yml.

ci.yml's jobs are in three tiers (website/content/docs/development.md,
"CI's three tiers"), told apart by their job-level condition alone:

  tier 1  no condition: every pull request runs it. "CI success", which
          the main branch's ruleset requires, needs each of
          them, so a job whose check name changes with its matrix (the
          how-to scenarios) or that starts only after another job still
          gates the merge.
  tier 2  `if: TIER2`: a pull request from a branch of this repository,
          never a fork's (two of them run on self-hosted runners). "CI
          extended success" needs each of them; the ruleset requires it
          too, and GitHub counts it as passed where it is skipped.
  tier 3  `if: TIER3`: THE RULE for what takes long and has found nothing
          that another check did not find. It runs every night and by hand
          (ci-full.yml's call of ci.yml with `full`), and on the pull
          request of a release X.Y.0: a branch of this repository that
          begins with `release/` or `release-` and ends in TIER3_ENDING,
          where "CI full success" needs each of them and the two other
          verdicts. The how-to scenarios of the night (the how-to runner's
          NIGHT_SCENARIOS) follow the same rule, and run on another pull
          request too when it changes their own commands. A tag of a patch
          release needs tiers 1 and 2 on its tree and a green night of
          tier 3 (scripts/ci_full_gate.py).

  verdict  reads toJSON(needs) from NEEDS and exits 1 naming each job that
           did not succeed. Only "success" passes. A skipped job fails too:
           a job the verdict needs is skipped only when a job it needs did
           not succeed, or when the run was cancelled (a tier-2 job on a
           fork's pull request is skipped with its verdict job).
  round    the verdict of ci-full.yml, from NEEDS, the EVENT and the job's
           own NAME. Its job `proof` must have passed. Its call
           `ci` must have succeeded, or must have been skipped when the
           pull request proved tiers 1 and 2 or all three. The name must
           say which.
  check    reads ci.yml and ci-full.yml and exits 1 naming each way a
           verdict would not gate its tier: a job of the tier missing from
           its needs or one of another tier in them, no if: always()
           (without it a failed job skips the verdict, and a skipped check
           passes the ruleset), another name, no verdict step given the
           results, a job with a condition of no tier, a job that needs one
           of a later tier (a pull request would skip it), or a ci-full.yml
           that does not call ci.yml with `full` when nothing is proven, or
           does not say what was.

Found on 2026-11-03: "how-to foreground" failed on main after #100 merged,
because no ruleset named it.

Run with: python3 -I scripts/ci_success.py verdict|round|check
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
PROOF_JOB = "proof"
CALL_JOB = "ci"
VERDICT = "scripts/ci_success.py verdict"
ROUND = "scripts/ci_success.py round"
RESULTS = "${{ toJSON(needs) }}"
# The end of a version, and so of a release branch, whose release needs
# tier 3 on its own tree: a new minor or major version.
TIER3_ENDING = ".0"
# The conditions of the tiers, as the jobs write them.
SAME_REPOSITORY = "github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository"
RELEASE_PR = (
    "(startsWith(github.head_ref, 'release/') || startsWith(github.head_ref, 'release-'))"
    f" && endsWith(github.head_ref, '{TIER3_ENDING}') && github.event.pull_request.head.repo.full_name == github.repository"
)
TIER2 = SAME_REPOSITORY
TIER3 = f"inputs.full || ({RELEASE_PR})"
NAME_IF = "always()"
EXTENDED_IF = f"always() && ({SAME_REPOSITORY})"
RELEASE_IF = f"always() && {RELEASE_PR}"
# ci-full.yml's verdict names what ran and what a pull request proved.
CALL_IF = "${{ !cancelled() && needs.proof.outputs.proven == '' }}"
CALL_WITH = {"full": True}
FULL_DISPLAY = (
    "${{ needs.proof.outputs.proven == 'full' && format('CI full proven by {0}', needs.proof.outputs.by)"
    " || needs.proof.outputs.proven == 'tiers' && format('CI tiers 1 and 2 proven by {0}, tier 3 left to the night', needs.proof.outputs.by)"
    " || 'CI full success' }}"
)


def full_name(proven, by):
    """What FULL_DISPLAY gives for the outputs of the job `proof`."""
    return {"full": f"CI full proven by {by}", "tiers": f"CI tiers 1 and 2 proven by {by}, tier 3 left to the night"}.get(proven, FULL_NAME)


def failures(needs):
    """One line per job in `needs` (toJSON(needs), parsed) whose result is
    not "success", in job order; a line also when there is no job."""
    if not needs:
        return ["no job results: the job needs nothing"]
    return [f"{job}: {(needs[job] or {}).get('result') or 'no result'}" for job in sorted(needs) if (needs[job] or {}).get("result") != "success"]


def round_failures(needs, event, name):
    """One line per reason ci-full.yml's round did not pass."""
    proof, call = needs.get(PROOF_JOB) or {}, needs.get(CALL_JOB) or {}
    outputs = proof.get("outputs") or {}
    proven, by = outputs.get("proven") or "", outputs.get("by") or ""
    problems = []
    if proof.get("result") != "success":
        problems.append(f"{PROOF_JOB}: {proof.get('result') or 'no result'}")
    if proven not in ("", "tiers", "full") or bool(proven) != bool(by) or (proven and event != "push"):
        problems.append(f"{PROOF_JOB} gives proven={proven!r} by={by!r} on {event}")
    expected = "skipped" if proven else "success"
    if call.get("result") != expected:
        problems.append(f"{CALL_JOB}: {call.get('result') or 'no result'}, not {expected}")
    if name != full_name(proven, by):
        problems.append(f"the check is named '{name}', not '{full_name(proven, by)}'")
    return problems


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


def verdict_job_problems(job_id, job, name, condition_ok, condition, members, every, where, untiered=frozenset(), command=VERDICT):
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
    if not any(command in str(step.get("run", "")) and (step.get("env") or {}).get("NEEDS") == RESULTS for step in job.get("steps") or []):
        problems.append(f"{job_id} has no step running '{command}' with NEEDS: {RESULTS}")
    return problems


def workflow_problems(workflow):
    """One line per way ci.yml's verdict jobs fail to gate their tiers
    (`workflow` is ci.yml, parsed)."""
    jobs = (workflow or {}).get("jobs") or {}
    if JOB not in jobs:
        return [f"ci.yml has no {JOB} job"]
    others = set(jobs) - {JOB, EXTENDED_JOB, FULL_JOB}
    tiers = {name: tier(jobs[name]) for name in others}
    untiered = {n for n, t in tiers.items() if t is None}
    problems = verdict_job_problems(
        JOB, jobs[JOB] or {}, NAME, lambda c: c == NAME_IF, NAME_IF, {n for n, t in tiers.items() if t == 1}, others, "ci.yml", untiered
    )
    second = {n for n, t in tiers.items() if t == 2}
    if EXTENDED_JOB in jobs:
        problems += verdict_job_problems(
            EXTENDED_JOB, jobs[EXTENDED_JOB] or {}, EXTENDED_NAME, lambda c: c == EXTENDED_IF, EXTENDED_IF, second, others, "ci.yml", untiered
        )
    elif second:
        problems.append(f"ci.yml has no {EXTENDED_JOB} job, which tier 2 needs")
    third = {n for n, t in tiers.items() if t == 3}
    if FULL_JOB in jobs:
        verdicts = {JOB, EXTENDED_JOB} & set(jobs)
        problems += verdict_job_problems(
            FULL_JOB, jobs[FULL_JOB] or {}, FULL_NAME, lambda c: c == RELEASE_IF, RELEASE_IF, third | verdicts, others | verdicts, "ci.yml", untiered
        )
    elif third:
        problems.append(f"ci.yml has no {FULL_JOB} job, which tier 3 needs")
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
    ci.yml, but for what a pull request proved, or to say so."""
    jobs = (workflow or {}).get("jobs") or {}
    calls = [n for n, j in jobs.items() if str((j or {}).get("uses", "")) == FULL_CALL]
    if calls != [CALL_JOB]:
        return [f"ci-full.yml calls {FULL_CALL} in the jobs {calls}, not once in '{CALL_JOB}'"]
    problems = []
    call = jobs[CALL_JOB]
    if (call.get("with") or {}) != CALL_WITH:
        problems.append(f"ci-full.yml job {CALL_JOB} does not call ci.yml with {CALL_WITH}")
    if str(call.get("if", "")).strip() != CALL_IF or as_list(call.get("needs")) != [PROOF_JOB]:
        problems.append(f"ci-full.yml job {CALL_JOB} must need {PROOF_JOB} and run with if: {CALL_IF}")
    if "if" in (jobs.get(PROOF_JOB) or {"if": ""}):
        problems.append(f"ci-full.yml needs a job {PROOF_JOB} with no condition: GitHub can skip what follows a skipped job")
    if FULL_JOB not in jobs:
        return problems + [f"ci-full.yml has no {FULL_JOB} job"]
    # What runs after the verdict (the nightly issue) is not judged by it.
    after = {n for n, j in jobs.items() if FULL_JOB in as_list((j or {}).get("needs"))}
    members = set(jobs) - {FULL_JOB} - after
    problems += verdict_job_problems(
        FULL_JOB, jobs[FULL_JOB] or {}, FULL_DISPLAY, lambda c: c == "always()", "always()", members, members, "ci-full.yml", command=ROUND
    )
    given = [step.get("env") or {} for step in jobs[FULL_JOB].get("steps") or [] if ROUND in str(step.get("run", ""))]
    if given and (given[0].get("EVENT"), given[0].get("NAME")) != ("${{ github.event_name }}", FULL_DISPLAY):
        problems.append(f"{FULL_JOB}'s step must get EVENT and, as NAME, the job's own name")
    return problems


def main(argv):
    if argv[1:] == ["verdict"]:
        problems = failures(json.loads(os.environ["NEEDS"]))
        ok = "every job succeeded"
    elif argv[1:] == ["round"]:
        problems = round_failures(json.loads(os.environ["NEEDS"]), os.environ["EVENT"], os.environ["NAME"])
        ok = os.environ["NAME"]
    elif argv[1:] == ["check"]:
        import yaml  # Only this command needs it; the tests pass parsed data.

        read = lambda name: yaml.safe_load(pathlib.Path(".github/workflows", name).read_text(encoding="utf-8"))
        problems = workflow_problems(read("ci.yml")) + full_problems(read("ci-full.yml"))
        ok = "each verdict needs every job of its tier, and ci-full.yml's all of ci.yml"
    else:
        print("usage: ci_success.py verdict|round|check", file=sys.stderr)
        return 2
    for problem in problems:
        print(f"ci_success: {problem}", file=sys.stderr)
    if problems:
        return 1
    print(f"ci_success: ok ({ok})")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
