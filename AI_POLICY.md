# AI policy

This file states once, for the whole project, how AI coding agents take part
in vcon-server's development. vcon-server follows
[No AI Slop: A Manifesto](https://www.slopmanifesto.com/).

## AI agents in this project

- The maintainer sets the project's direction, its rules and its quality
  standards, and decides what is built.
- AI coding agents write code, tests and documentation, and review each
  other's work. A change is merged only when it has passed every gate below.
- The maintainer does not read every change before it reaches `main`.
- Commits, pull requests and files do not name the agent that wrote them. This
  file is the statement that agents take part in the work, for every change.

## Who is responsible

The maintainer listed in [MAINTAINERS.md](MAINTAINERS.md) takes full
responsibility for everything merged into `main`, whoever wrote it.

## The gates every change passes

The project's gates enforce its quality. Every change passes the same gates,
whoever wrote it:

- **Test first, then faults injected.** Each behavior's test is written before
  the code and seen to fail for the right reason. After the change passes, its
  code is broken on purpose, one fault at a time, and the tests must fail for
  each ([How the code is tested](https://vcon-server.com/docs/development/#how-the-code-is-tested)).
- **The commit hooks.** `.githooks/pre-commit` runs the fast checks on the
  staged changes: it refuses personal data and AI-tool attribution, and runs
  the formatter check, the style check, clippy with warnings denied, the
  documentation build, the release build and the tests of the project's
  scripts. `.githooks/commit-msg` runs the same scan over the message and
  requires a DCO sign-off
  ([Gates](https://vcon-server.com/docs/development/#gates)).
- **The pre-push hook.** It refuses a commit without a good signature from an
  allowed signer, a commit whose author or committer is not the pusher's
  configured name and email, and a commit message the scan refuses.
- **The rules of `main`.** GitHub refuses a commit on `main` without a verified
  signature, keeps the history linear, and requires the checks `CI success`,
  `DCO`, CodeQL and the scan for AI attribution and personal data, among
  others, to pass first.
- **CI.** Every pull request runs `.github/workflows/ci.yml`: format, clippy,
  the test suites, how-to pages against a live server, the suites against
  live PostgreSQL and the scan of every tracked file. A push to `main` runs
  what its pull request did not pass on the same tree. Every night the whole
  of it runs, with fuzzing and every how-to page
  ([Proposing a change](CONTRIBUTING.md#proposing-a-change)).
