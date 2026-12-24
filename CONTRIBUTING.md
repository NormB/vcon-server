# Contributing to vcon-server

## Orientation

Start with the [development page](https://vcon-server.com/docs/development/):
the layout of the workspace, how to build and test, how the code is tested,
the commit hooks and CI. The [security page](https://vcon-server.com/docs/security/)
says what the server guarantees; a change must keep every guarantee there.

Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).
[GOVERNANCE.md](GOVERNANCE.md) says who decides and what a contributor and the
maintainer each do; [MAINTAINERS.md](MAINTAINERS.md) lists the maintainers.
[AI_POLICY.md](AI_POLICY.md) says how AI coding agents take part, and that
every change passes the same gates, whoever wrote it.
For a first pull request, see [Your first change](#your-first-change).

Each change comes with the test that encodes it, written first and seen
failing for the right reason. Test data uses reserved values only:
`example.com` addresses, 555-01xx numbers, RFC 5737 and RFC 3849 addresses.

Before your first commit, turn on the hooks; they run the same checks as CI:

```sh
git config core.hooksPath .githooks
```

## Reporting a bug or asking for a feature

Open an issue at <https://github.com/NormB/vcon-server/issues>. For a bug,
give:

- the output of `vcon-server --version` and the commit you built,
- what you did, as a command or a request,
- what you expected and what happened instead,
- the server's log lines for that request, with every token removed.

Issues and comments are in English. A security problem is never an issue:
see [Reporting a security problem](#reporting-a-security-problem).

## Proposing a change

Send it as a pull request against `main`. CI runs the same checks as the
hooks on every pull request. The check `CI success` passes only when every
job of `.github/workflows/ci.yml` succeeded, and a pull request merges only
after it passes.

## Code review

The maintainer does not read every change before it merges; AI coding agents
review each other's work ([AI_POLICY.md](AI_POLICY.md)). The rules of `main`
require checks, not an approval: a change merges when it has passed every
gate. A review reads what no tool checks. For each point below, the last
column names the tool that enforces it, or says that only a review checks
it, by reading.

| What a change must keep to | Enforced by |
|---|---|
| Each change of behavior has a test that fails without the change, for the right reason. | A review: the test is seen to fail first, and faults injected into the change's code are caught ([how the code is tested](https://vcon-server.com/docs/development/#how-the-code-is-tested)). |
| Every assertion says in its message what it checks. | `scripts/check_style.py` (`assert-message`), in the commit hook and CI; a file listed in `style/assert-message-baseline.txt` may not gain one without a message. |
| Test data is reserved: `example.com` addresses, 555-01xx numbers, RFC 5737 and RFC 3849 addresses. | `scripts/scan_forbidden.py`, in the commit hook and CI's scan of every tracked file. |
| A change a user can see has an entry under `[Unreleased]` in CHANGELOG.md. | A review for the entry being there; `scripts/check_changelog.py` (commit hook and CI) for its shape, and `scripts/check_changelog_released.py` for released sections left as released. |
| The pages say what the code does. | Partly: CI runs the how-to pages' commands (`scripts/docs_test.py`), and the tests fail on a command, flag, configuration key, MCP tool, environment variable, on-disk format or audit record that differs from its snapshot in `contract/` or from its page. A review reads the rest. |
| A change to keys, cryptography, access, the audit logs or a parser of outside input keeps the [assurance case](https://vcon-server.com/docs/assurance-case/) true: its threat model, trust boundaries and the weaknesses it counters. | A review. Beside it: no assertion message, panic or debug print shows a credential (`scripts/check_style.py`, `credential-in-message`); code scanning's `CodeQL` check and OSV-Scanner are required on `main`, and `CI success` needs cargo-deny's job. |
| Every commit is signed by an allowed signer, and a contributor's carries a DCO sign-off. | The pre-push hook and the rules of `main` for signatures; the required `DCO` check for the sign-off ([Signing off commits](#signing-off-commits)). |
| CI is green on the branch as it would merge. | The rules of `main`: `CI success` and the other required checks pass on a branch that is up to date with `main`. |

Reviews made of security-relevant changes, with what each tested and found,
are recorded on [security reviews](https://vcon-server.com/docs/security-review/).

## Your first change

**Purpose:** a first pull request, from a starter task to a merge.

**Prerequisites:**

- A GitHub account and git.
- Rust: rustup installs the toolchain that `rust-toolchain.toml` names on
  the first build. Python 3 runs the script checks of the commit hook.
- An SSH key registered on GitHub as a signing key. The `main` branch
  refuses a commit without a signature that GitHub verifies, and the
  pre-push hook refuses one that git cannot verify.
- Nothing changes on any other system.

**Steps:**

1. Pick an issue opened from the
   [starter-task form](.github/ISSUE_TEMPLATE/starter_task.yml), or open
   one with it at <https://github.com/NormB/vcon-server/issues/new?template=starter_task.yml>.
   Say on the issue that you are taking it.
2. Fork the repository, clone your fork, and turn on the hooks:

   ```sh
   git config core.hooksPath .githooks
   ```

3. Sign your commits with your SSH key, and let git verify them:

   ```sh
   git config gpg.format ssh
   git config user.signingkey ~/.ssh/id_ed25519.pub
   git config commit.gpgsign true
   git config gpg.ssh.allowedSignersFile ~/.config/git/allowed_signers
   ```

   The file `~/.config/git/allowed_signers` holds one line: your
   `user.email`, a space, and the contents of `~/.ssh/id_ed25519.pub`.
4. Make a branch from `main`. Write the test the issue's "How to test it
   first" describes, run it, and read the failure: it must fail because the
   behavior is missing, not because the test is wrong.
5. Make the change, run the test until it passes, and commit. The commit
   hook runs CI's format, lint, documentation and script checks; the test
   suites run in CI, so run the tests your change touches before the
   commit (`scripts/nextest.sh run -p <crate> --test <name>`).
6. Push the branch to your fork and open a pull request against `main` that
   names the issue. Each commit carries a DCO sign-off
   ([Signing off commits](#signing-off-commits)).

**Verify:** `git log -1 --show-signature` reports a good signature; on the
pull request, `CI success` and `DCO` are green.

**Troubleshoot:**

- `pre-push: refused: <sha> has no good signature from an allowed signer`:
  step 3 is not complete. Check the allowed signers line, then sign the
  branch's commits again with
  `git rebase --exec 'git commit --amend --no-edit -S' origin/main`.
- The pre-push hook refuses a commit whose author or committer is not your
  configured `user.name` and `user.email`: set them, and sign again as
  above. A push to a remote other than `origin` skips the commits
  `origin/main` already holds; fetch `origin` before mirroring `main`.
- The commit hook refuses personal data: test data uses reserved values only
  (`example.com` addresses, 555-01xx numbers, RFC 5737 and RFC 3849
  addresses).
- A CI job fails: its log names the gate. The
  [development page](https://vcon-server.com/docs/development/#gates)
  describes each one and how to run it before a push.

## Dependency versions

A new version of a dependency is taken as soon as it is released, with no
waiting period. Dependabot proposes it at once: no entry in
`.github/dependabot.yml` holds a `cooldown`, and
`scripts/check_dependabot.py` fails on an entry that does. Each new version
is checked instead for these three things:

- **Its license.** `cargo-deny check licenses` (CI job `deny`) refuses a
  crate under a license that `deny.toml` does not allow. No GPL, LGPL or
  AGPL license is on that list, and `scripts/test_deny_config.py` keeps it
  so.
- **A yank.** `cargo-deny check advisories` refuses a crate version that
  crates.io lists as yanked (`yanked = "deny"` in `deny.toml`), in both
  `Cargo.lock` files. In the same job, `scripts/deny_yanked_probe.py`
  checks that a crate depending on a yanked version fails the check.
- **Breakage.** The commit hook builds and lints the tree with the new
  version, and CI builds and tests it.

Known vulnerabilities are the OSV-Scanner job's (`osv-scanner.toml`).
cargo-deny's advisories check reports them as well. An advisory that
`osv-scanner.toml` ignores is ignored in `deny.toml` too, and
`scripts/test_deny_config.py` fails on an ignore that is in `deny.toml`
alone.

## Signing off commits

**Purpose:** each commit carries a Developer Certificate of Origin
sign-off, a `Signed-off-by:` line that states you have the right to submit
it under the project's licenses (<https://developercertificate.org/>). The
`DCO` check reads every commit of a pull request, and `DCO` is required:
the `main` branch takes no pull request until it is green. The commit hook
refuses a commit without the line, so a missing sign-off shows before the
push. The sign-off replaced the
[retired Contributor License Agreement](#the-retired-contributor-license-agreement)
on 2026-11-18.

**Prerequisites:**

- GitHub's "Keep my email addresses private" turned on, under Settings,
  Emails. GitHub then shows your noreply address, of the form
  `<ID>+<login>@users.noreply.github.com`. A sign-off can name only that
  address: any other address in a commit message is personal data, which
  the commit hook and CI refuse.
- The signing setup of [Your first change](#your-first-change), step 3, with
  the same address in the allowed signers line.
- Nothing changes on any other system.

**Steps:**

1. Use the noreply address for your commits in this clone:

   ```sh
   git config user.email '<ID>+<login>@users.noreply.github.com'
   ```

2. Commit with `-s`, which adds `Signed-off-by: <user.name> <user.email>`:

   ```sh
   git commit -s
   ```

3. Commits made before, on your branch, get the line and the address
   again, each signed again:

   ```sh
   git rebase --exec 'git commit --amend --no-edit --reset-author -s' origin/main
   ```

4. Push the branch to your fork.

**Verify:** `git log -1 --format=%B` ends with the `Signed-off-by:` line;
the commit hook printed no `commit-msg: refused:` line; on the pull
request, `DCO` is green.

**Troubleshoot:** `DCO` prints one line per commit, and the commit hook
applies the same rule before each commit and refuses it with
`commit-msg: refused: <reason>`.

| Message | Fix |
|---|---|
| `no Signed-off-by line` | Step 3, or `git commit --amend --no-edit -s` for the last commit only. |
| `no Signed-off-by line names the author email ... with a name` | The line names another address than the commit's author, or no name: set `user.name` and `user.email`, then step 3. |
| `the author email is not a GitHub noreply address` | Step 1, then step 3: `--reset-author` puts the new address on each commit. |
| `<commit message>: email address:` from the commit hook | The sign-off names a real address; use the noreply address (step 1). |
| `<commit message>: email address in a trailer:` from the commit hook | A trailer names an address other than your noreply sign-off; see [Personal data in commit messages](#personal-data-in-commit-messages). |
| `DCO: cannot read ...; nothing was checked` | GitHub's API did not answer; run the job again. |

## Personal data in commit messages

A commit message is published with the commit and stays in the history of
`main`. A commit carries an email address only in its author and committer
fields. The commit hook, the pre-push hook and CI refuse:

- an email address in a trailer, even a reserved one such as
  `person@example.com`. A trailer is a line that
  `git interpret-trailers --parse` reads as one: a `Key: value` line in the
  last paragraph of the message, a folded line included. `Signed-off-by:`,
  `Co-authored-by:`, `Reported-by:` and `Cc:` are trailers.
- an email address at a domain that is not reserved, anywhere in the
  message.
- a co-author trailer or a footer line that credits an AI tool.

These pass:

- your DCO sign-off, a `Signed-off-by:` line naming your GitHub noreply
  address ([Signing off commits](#signing-off-commits)).
- the sign-off that Dependabot writes, with GitHub's service address.
- a reserved address in the body of the message, such as
  `alice@example.com` or a `.invalid` name.
- a trailer that names a person and no address: `Reviewed-by: A Reviewer`.

The maintainer's own commits need no sign-off, so they carry no trailer that
names an address. To check a message before you commit it, run
`python3 -I scripts/scan_forbidden.py --commit-message <file>`: it prints
each finding and exits 1, or prints nothing and exits 0.

The rule is the same for every commit, the maintainer's and a contributor's,
in the commit hook, the pre-push hook and CI. It accepts in a trailer exactly
the two addresses above, and the noreply address it accepts is the one the
required `DCO` check accepts: both read one matcher, `GITHUB_NOREPLY` in
`scripts/scan_forbidden.py`. A contributor signs off with their GitHub
noreply address, never another one.

## The retired Contributor License Agreement

Until 2026-11-18 each contributor signed the vcon-server
[Contributor License Agreement](CLA.md) once, before a first pull request
merged. The project retired it on 2026-11-18, and no one signs it now: the
DCO sign-off of [Signing off commits](#signing-off-commits) is the
requirement. Contributions made before 2026-11-18 were made under it.

`CLA.md` and <https://vcon-server.com/cla/> keep its text, unchanged, under
a notice that it is retired; a test of the repository holds the two copies
equal, byte for byte.

## Reporting a security problem

Do not open a public issue. Use GitHub's private vulnerability reporting on
this repository: the Security tab, then "Report a vulnerability".
