# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
"""Tests scripts/check_workflow_downloads.py: every step in the workflows,
the composite actions and the shell scripts that downloads a toolchain or a
tool does so with a bounded retry.

Run with: python3 -I scripts/test_workflow_downloads.py
"""

import importlib.util
import pathlib
import sys
import tempfile
import unittest

# Loading a script by path would otherwise leave a __pycache__ beside it.
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("check_workflow_downloads", HERE / "check_workflow_downloads.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def found(text, path=".github/workflows/x.yml"):
    return check.unretried(path, text)


class Rustup(unittest.TestCase):
    def test_a_bare_toolchain_install_is_found(self):
        self.assertEqual(found("        run: rustup toolchain install\n"), [".github/workflows/x.yml:1: rustup without scripts/retry.sh"])

    def test_component_and_target_adds_are_found(self):
        text = "          rustup component add llvm-tools\n          rustup target add x86_64-unknown-linux-musl\n"
        self.assertEqual(len(found(text)), 2)

    def test_one_through_the_retry_script_passes(self):
        self.assertEqual(found("        run: scripts/retry.sh rustup toolchain install\n"), [])
        self.assertEqual(found("        (cd fuzz && ../scripts/retry.sh rustup toolchain install)\n"), [])
        self.assertEqual(found('  exec "$root/scripts/retry.sh" rustup toolchain install "$t"\n', "scripts/x.sh"), [])

    def test_rustup_run_downloads_nothing(self):
        self.assertEqual(found('if ! rustup run "$toolchain" rustfmt --version; then\n', "scripts/x.sh"), [])


class Npm(unittest.TestCase):
    def test_npm_ci_without_retry_is_found(self):
        self.assertEqual(found("          npm ci\n"), [".github/workflows/x.yml:1: npm without scripts/retry.sh"])

    def test_npm_ci_through_the_retry_script_passes(self):
        self.assertEqual(found("          (cd a && ../scripts/retry.sh npm ci --ignore-scripts)\n"), [])


class Registry(unittest.TestCase):
    """A transfer to or from a container registry retries: on 2026-12-04
    02:49Z ci-images.yml's `docker push` of ci-release-build arm64 ended
    with GHCR's `unknown blob`, and the same push passed on a re-run."""

    # Success.
    def test_a_push_through_the_retry_script_passes(self):
        self.assertEqual(found('          scripts/retry.sh docker push "ghcr.io/o/r/x:tag"\n'), [])

    def test_a_pull_through_the_retry_script_passes(self):
        self.assertEqual(found('          scripts/retry.sh docker pull --quiet "$IMAGE"\n'), [])

    def test_a_manifest_list_through_the_retry_script_passes(self):
        self.assertEqual(found('          scripts/retry.sh docker buildx imagetools create -t "$i:t" "$i:a" "$i:b"\n'), [])

    def test_a_local_docker_command_is_not_a_transfer(self):
        self.assertEqual(found("          docker run --rm x true\n          docker image inspect x\n"), [])

    # Failure.
    def test_a_push_without_retry_is_found(self):
        self.assertEqual(found('          docker push -q "ghcr.io/o/r/x:tag"\n'), [".github/workflows/x.yml:1: docker push without scripts/retry.sh"])

    def test_a_pull_without_retry_is_found(self):
        self.assertEqual(found('          docker pull "$IMAGE"\n'), [".github/workflows/x.yml:1: docker pull without scripts/retry.sh"])

    def test_only_the_pull_script_may_pull_by_itself(self):
        line = '    if timeout "$limit" docker pull --quiet "$source@$digest"; then\n'
        self.assertEqual(found(line, "scripts/pull-image.sh"), [], "its rounds are the retry")
        self.assertEqual(found(line, "scripts/x.sh"), ["scripts/x.sh:1: docker pull without scripts/retry.sh"], "another script")
        self.assertEqual(len(found("docker push x\n", "scripts/pull-image.sh")), 1, "a push there is no exception")

    def test_a_manifest_list_without_retry_is_found(self):
        self.assertEqual(
            found('          docker buildx imagetools create -t "$i:t" \\\n            "$i:a" "$i:b"\n'),
            [".github/workflows/x.yml:1: docker buildx imagetools create without scripts/retry.sh"],
        )

    def test_retry_named_after_the_command_does_not_count(self):
        self.assertEqual(found('          docker push x # scripts/retry.sh\n'), [".github/workflows/x.yml:1: docker push without scripts/retry.sh"])

    # Edge.
    def test_a_step_name_that_says_docker_push_is_prose(self):
        self.assertEqual(found("      - name: docker push the image\n"), [])

    def test_a_comment_is_prose(self):
        self.assertEqual(found("          # docker push x\n"), [])


class Playwright(unittest.TestCase):
    def test_a_browser_install_without_retry_is_found(self):
        self.assertEqual(found("          npx playwright install --with-deps --only-shell chromium\n"), [".github/workflows/x.yml:1: playwright install without scripts/retry.sh"])

    def test_a_browser_install_through_the_retry_script_passes(self):
        self.assertEqual(found("          ../scripts/retry.sh npx playwright install --with-deps chromium\n"), [])


class Dnf(unittest.TestCase):
    """No job installs a package with dnf: the CI images hold them
    (.github/images/), so no run reads a distribution's mirror."""

    SAID = "dnf install in a job: its packages belong in a CI image (.github/images/)"

    def test_a_bare_dnf_install_is_found(self):
        self.assertEqual(found("        run: dnf install -y git-core\n"), [f".github/workflows/x.yml:1: {self.SAID}"])

    def test_yum_and_microdnf_are_found_too(self):
        self.assertEqual(len(found("            yum install -y jq\n            microdnf install -y jq\n")), 2)

    def test_dnf_through_the_retry_script_is_found(self):
        self.assertEqual(len(found("          scripts/retry.sh dnf install -y jq\n")), 1)

    def test_an_install_with_options_before_the_word_is_found(self):
        self.assertEqual(len(found("          dnf -y --setopt=install_weak_deps=False install jq\n")), 1)

    def test_a_shell_script_s_dnf_install_is_found(self):
        self.assertEqual(found("dnf install -y gcc\n", "scripts/x.sh"), [f"scripts/x.sh:1: {self.SAID}"])

    def test_dnf_commands_that_install_nothing_pass(self):
        self.assertEqual(found("          dnf clean metadata\n          dnf --version\n          rpm -q dnf\n"), [])

    def test_a_comment_naming_a_dnf_install_passes(self):
        self.assertEqual(found("          # dnf install -y jq\n"), [])

    def test_the_real_tree_installs_nothing_with_dnf(self):
        root = HERE.parent
        found_any = [p for path in check.files(root) for p in check.unretried(path.relative_to(root).as_posix(), path.read_text(encoding="utf-8")) if "dnf install" in p]
        self.assertEqual(found_any, [])


class Apt(unittest.TestCase):
    def test_apt_get_without_retries_is_found(self):
        self.assertEqual(len(found("            apt-get update -qq\n            apt-get install -y curl\n")), 2)

    def test_apt_get_with_acquire_retries_passes(self):
        self.assertEqual(found("            apt-get -o Acquire::Retries=5 update -qq\n"), [])


class ContainerApt(unittest.TestCase):
    """A job that runs in a container runs a CI image that holds its
    packages (.github/images/): an apt-get update or install there would
    read a distribution's mirror on every run. A job on a runner's own
    system keeps the runner image's packages and sources."""

    SAID = "apt-get in a job that runs in a container: its packages belong in its CI image (.github/images/)"
    IN_CONTAINER = "    container:\n      image: x@sha256:00\n"
    UPDATE = "          timeout 60 apt-get -o Acquire::Retries=3 update\n"
    INSTALL = "          timeout 60 apt-get -o Acquire::Retries=3 install -y curl\n"

    def job(self, *lines, container=True, name="build"):
        return f"  {name}:\n" + (self.IN_CONTAINER if container else "    runs-on: ubuntu-24.04\n") + "    steps:\n      - run: |\n" + "".join(lines)

    def problems(self, text, path=".github/workflows/x.yml"):
        return check.apt_in_container(path, text)

    def test_an_update_in_a_container_job_is_found(self):
        self.assertEqual(self.problems("jobs:\n" + self.job(self.UPDATE)), [f".github/workflows/x.yml:7: {self.SAID}"])

    def test_update_and_install_are_each_found(self):
        self.assertEqual(len(self.problems("jobs:\n" + self.job(self.UPDATE, self.INSTALL))), 2)

    def test_a_job_on_the_runner_s_own_system_passes(self):
        self.assertEqual(self.problems("jobs:\n" + self.job(self.UPDATE, self.INSTALL, container=False)), [])

    def test_another_job_s_container_does_not_count(self):
        text = "jobs:\n" + self.job("          echo a\n", name="a") + self.job(self.UPDATE, container=False, name="b")
        self.assertEqual(self.problems(text), [])

    def test_of_two_jobs_only_the_container_one_is_found(self):
        text = "jobs:\n" + self.job(self.UPDATE, container=False, name="a") + self.job(self.UPDATE, name="b")
        self.assertEqual([p.split(":")[1] for p in self.problems(text)], ["12"])

    def test_a_container_under_services_is_not_the_job_s_container(self):
        text = "jobs:\n  b:\n    services:\n      db:\n        container: x\n    steps:\n      - run: |\n" + self.UPDATE
        self.assertEqual(self.problems(text), [])

    def test_a_container_named_on_one_line_counts(self):
        text = "jobs:\n  b:\n    container: x@sha256:00\n    steps:\n      - run: |\n" + self.UPDATE
        self.assertEqual(len(self.problems(text)), 1)

    def test_a_comment_naming_apt_get_passes(self):
        self.assertEqual(self.problems("jobs:\n" + self.job("          # apt-get update\n")), [])

    def test_an_apt_command_that_fetches_nothing_passes(self):
        self.assertEqual(self.problems("jobs:\n" + self.job("          apt-get clean\n          apt-cache policy curl\n")), [])

    def test_a_shell_script_and_an_action_are_not_read(self):
        # Where they run is not theirs to say; the workflow that runs them is read.
        self.assertEqual(self.problems(self.UPDATE, "scripts/x.sh"), [])
        self.assertEqual(self.problems("runs:\n  using: composite\n  steps:\n    - run: |\n" + self.UPDATE, ".github/actions/a/action.yml"), [])

    def test_a_continued_apt_get_is_reported_at_its_first_line(self):
        text = "jobs:\n" + self.job("          timeout 60 apt-get -o Acquire::Retries=3 \\\n            update\n")
        self.assertEqual([p.split(":")[1] for p in self.problems(text)], ["7"])

    def test_the_whole_check_reports_it(self):
        with tempfile.TemporaryDirectory() as d:
            root = pathlib.Path(d)
            (root / ".github/workflows").mkdir(parents=True)
            (root / ".github/workflows/release.yml").write_text("jobs:\n" + self.job(self.UPDATE), encoding="utf-8")
            problems = check.check(root)
        self.assertIn(f".github/workflows/release.yml:7: {self.SAID}", problems)

    def test_the_real_tree_has_no_apt_get_in_a_container_job(self):
        root = HERE.parent
        found_any = [p for path in check.files(root) for p in self.problems(path.read_text(encoding="utf-8"), path.relative_to(root).as_posix())]
        self.assertEqual(found_any, [])

    def test_the_release_smoke_job_on_main_before_the_images_would_be_found(self):
        # Its install step, as it was before the CI images, cut short.
        text = (
            "jobs:\n  smoke:\n    container:\n      image: ${{ matrix.image }}\n    steps:\n"
            "      - name: Install what the curl client needs\n        timeout-minutes: 14\n        run: |\n"
            "          if command -v apt-get >/dev/null; then\n"
            "            timeout 480 apt-get -o Acquire::Retries=3 update\n"
        )
        self.assertEqual(len(self.problems(text)), 1)


class Curl(unittest.TestCase):
    def test_curl_without_retry_is_found(self):
        self.assertEqual(found("          curl -fsSL -o x.tgz https://example.com/x.tgz\n"), [".github/workflows/x.yml:1: curl without --retry"])

    def test_curl_with_retry_passes(self):
        self.assertEqual(found("          curl -fsSL --retry 5 --retry-delay 5 -o x.tgz https://example.com/x\n"), [])

    def test_a_continued_curl_command_is_read_whole(self):
        text = "          status=\"$(curl -sS -o /dev/null \\\n            --retry 5 https://example.com)\"\n"
        self.assertEqual(found(text), [])
        text = "          status=\"$(curl -sS -o /dev/null \\\n            https://example.com)\"\n"
        self.assertEqual(found(text), [".github/workflows/x.yml:1: curl without --retry"])

    def test_a_probe_of_a_local_server_is_not_a_download(self):
        self.assertEqual(found('curl -ksf -o /dev/null "$url/console/" || exit 1\n', "scripts/x.sh"), [])
        self.assertEqual(found("          curl -sf http://127.0.0.1:8080/ || true\n"), [])
        self.assertEqual(found("          curl -sf https://localhost:8443/ || true\n"), [])

    def test_curl_named_in_prose_is_not_a_command(self):
        self.assertEqual(found("      - name: Install what the curl client needs\n"), [])
        self.assertEqual(found("          RUN_CLIENTS=curl bash scripts/run-clients.sh x\n"), [])


class Comments(unittest.TestCase):
    def test_a_comment_line_is_not_a_step(self):
        self.assertEqual(found("      # rustup toolchain install, then npm ci and curl -o x\n"), [])


URL = "https://github.com/o/r/releases/download/v1/t.tar.gz"


def release(text, path=".github/workflows/x.yml"):
    """The release-asset problems in a workflow or action text."""
    return check.release_problems(path, text)[0]


def step(*lines, indent=6):
    """One step of a job's `steps:` list, its lines indented as in ci.yml."""
    pad = " " * indent
    return "    steps:\n" + "".join(f"{pad}{l}\n" for l in lines)


class ReleaseAssets(unittest.TestCase):
    """Every release asset goes through .github/actions/pinned-download or
    scripts/fetch-pinned.sh: cached, retried for up to five minutes, and
    checked against its sha256 on every run."""

    def test_curl_of_a_release_asset_is_found(self):
        text = step("- name: Install", "  run: |", f"    curl -fsSL --retry 5 -o t.tar.gz {URL}")
        self.assertEqual(release(text), [".github/workflows/x.yml:2: a release asset fetched with curl or wget, not through .github/actions/pinned-download or scripts/fetch-pinned.sh"])

    def test_wget_of_a_release_asset_is_found(self):
        self.assertEqual(len(release(step("- name: Install", f"  run: wget -q {URL}"))), 1)

    def test_a_url_in_a_variable_fetched_by_curl_is_found(self):
        text = step("- name: Install", "  env:", f"    U: {URL}", '  run: curl -fsSL --retry 5 -O "$U"')
        self.assertEqual(len(release(text)), 1)

    def test_a_release_asset_named_by_another_command_is_found(self):
        text = step("- name: Install", f"  run: python3 fetch.py {URL}")
        self.assertEqual(release(text), [".github/workflows/x.yml:2: a release asset named outside .github/actions/pinned-download and scripts/fetch-pinned.sh"])

    def test_a_pinned_download_step_passes(self):
        text = step("- name: Get it", "  uses: ./.github/actions/pinned-download", "  with:", "    name: t", f"    url: {URL}")
        self.assertEqual(check.release_problems(".github/workflows/x.yml", text), ([], 1))

    def test_a_run_step_through_fetch_pinned_passes(self):
        text = step("- name: Get it", "  run: |", f'    scripts/fetch-pinned.sh --url "{URL}" --sha256 "$S" --dest t.tar.gz')
        self.assertEqual(check.release_problems(".github/workflows/x.yml", text), ([], 1))

    def test_fetch_pinned_named_by_its_workspace_path_passes(self):
        text = step("- name: Get it", f'  run: bash "$GITHUB_WORKSPACE/scripts/fetch-pinned.sh" --url {URL} --sha256 "$S" --dest t')
        self.assertEqual(release(text), [])

    def test_a_pinned_download_step_that_also_curls_the_asset_is_found(self):
        text = step("- name: Get it", "  uses: ./.github/actions/pinned-download", "  with:", f"    url: {URL}",
                    "- name: Again", f"  run: curl -fsSL --retry 5 -O {URL}")
        self.assertEqual(release(text), [".github/workflows/x.yml:6: a release asset fetched with curl or wget, not through .github/actions/pinned-download or scripts/fetch-pinned.sh"])

    def test_a_commented_release_url_is_not_a_download(self):
        self.assertEqual(release(step("- name: Build", f"  # was: curl {URL}", "  run: cargo build")), [])

    def test_a_step_with_no_release_url_is_out_of_scope(self):
        self.assertEqual(check.release_problems(".github/workflows/x.yml", step("- name: Build", "  run: curl -s http://127.0.0.1:9000/")), ([], 0))

    def test_a_link_to_the_releases_page_is_not_a_download(self):
        self.assertEqual(release(step("- name: Note", "  run: echo https://github.com/o/r/releases/latest")), [])

    def test_steps_of_a_composite_action_are_read_too(self):
        text = "runs:\n  using: composite\n  steps:\n    - name: Install\n      shell: bash\n" + f"      run: curl -fsSL --retry 5 -O {URL}\n"
        self.assertEqual(release(text, ".github/actions/a/action.yml"), [".github/actions/a/action.yml:4: a release asset fetched with curl or wget, not through .github/actions/pinned-download or scripts/fetch-pinned.sh"])

    def test_a_list_nested_in_a_step_does_not_start_a_new_step(self):
        text = step("- name: Get it", "  uses: ./.github/actions/pinned-download", "  with:", "    extra:", "      - one", f"    url: {URL}")
        self.assertEqual(check.release_problems(".github/workflows/x.yml", text), ([], 1))

    def test_each_step_is_judged_on_its_own(self):
        text = step("- name: One", f"  run: scripts/fetch-pinned.sh --url {URL} --sha256 x --dest t",
                    "- name: Two", f"  run: curl -fsSL --retry 5 -O {URL}")
        self.assertEqual(len(release(text)), 1)


def script_release(text, path="scripts/x.sh"):
    return check.script_release_problems(path, text)


class ScriptReleaseAssets(unittest.TestCase):
    def test_a_script_that_curls_a_release_asset_is_found(self):
        text = f'base="{URL}"\ncurl -fsSL --retry 5 -o t "$base"\nscripts/fetch-pinned.sh --url "$base"\n'
        self.assertEqual(script_release(text), ["scripts/x.sh:2: curl or wget in a script that names a release asset; fetch it with scripts/fetch-pinned.sh"])

    def test_a_script_that_names_a_release_asset_and_never_calls_fetch_pinned_is_found(self):
        self.assertEqual(script_release(f'base="{URL}"\necho "$base"\n'), ["scripts/x.sh: names a release asset and never calls scripts/fetch-pinned.sh"])

    def test_a_script_that_hands_the_asset_to_fetch_pinned_passes(self):
        text = f'download="${{NEXTEST_DOWNLOAD:-{URL}}}"\nbash "$root/scripts/fetch-pinned.sh" --url "$download/x" --sha256 "$sha" --dest "$d"\n'
        self.assertEqual(script_release(text), [])

    def test_a_release_base_with_no_trailing_slash_counts(self):
        text = 'download="${NEXTEST_DOWNLOAD:-https://github.com/o/r/releases/download}"\ncurl -fsSL --retry 5 -o t "$download/x"\n'
        self.assertEqual(len(script_release(text)), 2)

    def test_curl_named_in_a_grep_pattern_is_not_a_fetch(self):
        text = f'want="url={URL}"\nif grep -qE "\\b(curl|wget)\\b" x.sh; then echo; fi\nbash scripts/fetch-pinned.sh --url "$u"\n'
        self.assertEqual(script_release(text), [])

    def test_curl_after_a_shell_keyword_is_a_fetch(self):
        text = f'u="{URL}"\nif true; then curl -fsSL -o t "$u"; fi\nbash scripts/fetch-pinned.sh --url "$u"\n'
        self.assertEqual(len(script_release(text)), 1)

    def test_a_script_with_no_release_url_may_run_curl(self):
        self.assertEqual(script_release('curl -fsS --retry 3 "$url"\n'), [])


def cache(text, path=".github/workflows/x.yml"):
    return check.cache_problems(path, text)


SAVE = "actions/cache/save@0057852bfaa89a56745cba8c7296529d2fc39830 # v4.3.0"
RESTORE = "actions/cache/restore@0057852bfaa89a56745cba8c7296529d2fc39830 # v4.3.0"


class CachePolicy(unittest.TestCase):
    """A cache entry is saved only on main: one a pull request saves is
    readable only by that pull request, yet counts against the repository's
    10 GB."""

    def test_the_combined_cache_action_is_found(self):
        text = step("- uses: actions/cache@0057852bfaa89a56745cba8c7296529d2fc39830 # v4.3.0", "  with:", "    path: x")
        self.assertEqual(cache(text), [".github/workflows/x.yml:2: actions/cache saves on every branch; restore with actions/cache/restore, and save with actions/cache/save only on main"])

    def test_a_save_with_no_condition_is_found(self):
        self.assertEqual(cache(step(f"- uses: {SAVE}", "  with:", "    path: x")), [".github/workflows/x.yml:2: actions/cache/save without `if: ... github.ref == 'refs/heads/main'`"])

    def test_a_save_on_a_miss_on_every_branch_is_found(self):
        self.assertEqual(len(cache(step("- name: Save", "  if: steps.c.outputs.cache-hit != 'true'", f"  uses: {SAVE}"))), 1)

    def test_a_save_only_on_main_passes(self):
        text = step("- name: Save", "  if: steps.c.outputs.cache-hit != 'true' && github.ref == 'refs/heads/main'", f"  uses: {SAVE}")
        self.assertEqual(cache(text), [])

    def test_a_restore_on_any_branch_passes(self):
        self.assertEqual(cache(step(f"- uses: {RESTORE}", "  with:", "    path: x")), [])


WORKFLOW_RUN = "on:\n  workflow_run:\n    workflows: [CI]\n    types: [completed]\njobs:\n  build:\n"


class PrivilegedCache(unittest.TestCase):
    """A workflow_run workflow runs in main's context with main's cache
    scope; code it checks out must not write an entry main's jobs restore
    (CodeQL actions/cache-poisoning, pages.yml, 2026-11-09)."""

    def test_pinned_download_in_a_workflow_run_workflow_is_found(self):
        text = WORKFLOW_RUN + step("- uses: ./.github/actions/pinned-download", "  with:", f"    url: {URL}")
        self.assertEqual(cache(text, ".github/workflows/pages.yml"), [".github/workflows/pages.yml:8: a workflow run by workflow_run shares main's cache; fetch with scripts/fetch-pinned.sh, without the cache"])

    def test_a_cache_restore_in_a_workflow_run_workflow_is_found(self):
        self.assertEqual(len(cache(WORKFLOW_RUN + step(f"- uses: {RESTORE}", "  with:", "    path: x"))), 1)

    def test_fetch_pinned_in_a_workflow_run_workflow_passes(self):
        text = WORKFLOW_RUN + step("- name: Zola", f"  run: scripts/fetch-pinned.sh --url {URL} --sha256 x --dest z")
        self.assertEqual(cache(text), [])

    def test_workflow_run_named_in_a_comment_does_not_count(self):
        text = "on:\n  # workflow_run:\n  push:\njobs:\n  b:\n" + step("- uses: ./.github/actions/pinned-download")
        self.assertEqual(cache(text), [])


ACTION = """runs:
  using: composite
  steps:
    - name: Restore
      id: cache
      uses: {restore}
      with:
        path: ${{{{ runner.temp }}}}/vcon-pinned/${{{{ inputs.name }}}}
        key: {key}
    - name: Fetch
      id: fetch
{fetch_if}      shell: bash
      env:
        SHA256: ${{{{ inputs.sha256 }}}}
      run: bash "$GITHUB_WORKSPACE/scripts/fetch-pinned.sh" --url "$URL" --sha256 "$SHA256" --dest "$DEST"
    - name: Save
      if: {save_if}
      uses: {save}
      with:
        path: ${{{{ runner.temp }}}}/vcon-pinned/${{{{ inputs.name }}}}
        key: {save_key}
"""
KEY = "pinned-${{ inputs.name }}-${{ inputs.version }}-${{ inputs.sha256 }}"
SAVE_IF = "steps.cache.outputs.cache-hit != 'true' && github.ref == 'refs/heads/main'"


def action(**kw):
    values = dict(restore=RESTORE, save=SAVE, key=KEY, save_key=KEY, fetch_if="", save_if=SAVE_IF)
    values.update(kw)
    return check.pinned_action_problems(ACTION.format(**values))


class PinnedDownloadAction(unittest.TestCase):
    def test_the_one_rule_shape_passes(self):
        self.assertEqual(action(), [])

    def test_a_key_without_the_sha256_is_found(self):
        k = "pinned-${{ inputs.name }}-${{ inputs.version }}"
        self.assertEqual(action(key=k, save_key=k), ["the cache key does not name inputs.name, inputs.version and inputs.sha256"])

    def test_restore_and_save_keys_that_differ_are_found(self):
        self.assertEqual(action(save_key=KEY + "-x"), ["the restore and save steps use different keys"])

    def test_a_fetch_step_that_can_be_skipped_is_found(self):
        self.assertEqual(action(fetch_if="      if: steps.cache.outputs.cache-hit != 'true'\n"), ["the fetch-pinned.sh step has an if:, so a restored file could go unchecked"])

    def test_a_save_after_a_hit_is_found(self):
        self.assertEqual(action(save_if="github.ref == 'refs/heads/main'"), ["the save runs after a cache hit too; an entry is never overwritten"])

    def test_an_action_with_no_fetch_step_is_found(self):
        text = ACTION.format(restore=RESTORE, save=SAVE, key=KEY, save_key=KEY, fetch_if="", save_if=SAVE_IF).replace("fetch-pinned.sh", "fetch.sh")
        self.assertIn("no step runs scripts/fetch-pinned.sh", check.pinned_action_problems(text))


class ReleaseDownloadFloor(unittest.TestCase):
    def test_a_test_script_that_names_a_release_url_is_out_of_scope(self):
        # The tests drive the scripts against file:// fixtures; they assert
        # on a release URL and never fetch one.
        with tempfile.TemporaryDirectory() as d:
            (pathlib.Path(d) / "scripts").mkdir()
            (pathlib.Path(d) / "scripts/test-x.sh").write_text(f'grep -qx "url={URL}" out\n')
            (pathlib.Path(d) / "scripts/x.sh").write_text(f'echo "{URL}"\n')
            problems = check.check(d)
        self.assertNotIn("scripts/test-x.sh: names a release asset and never calls scripts/fetch-pinned.sh", problems)
        self.assertIn("scripts/x.sh: names a release asset and never calls scripts/fetch-pinned.sh", problems)

    def test_a_tree_with_fewer_release_downloads_than_the_floor_fails(self):
        with tempfile.TemporaryDirectory() as d:
            (pathlib.Path(d) / ".github/workflows").mkdir(parents=True)
            (pathlib.Path(d) / ".github/workflows/ci.yml").write_text(step("- name: Build", "  run: cargo build"))
            problems = check.check(d)
        self.assertIn(f"found 0 release downloads through the one rule; expected at least {check.MIN_RELEASE_DOWNLOADS}. A reading that lost the steps cannot pass", problems)


class AptTimeBound(unittest.TestCase):
    """Every apt-get update or install runs under timeout(1). apt's own
    Acquire::http::Timeout bounds a
    read from one host, not a name lookup, the mirror method's walk through
    its hosts or dpkg; on 2026-11-23 the release smoke job's apt step in
    ubuntu:22.04 printed nothing for 20 minutes, twice, until the job's
    limit ended it with no error text."""

    SAID = "apt-get without timeout(1) before it: a stall ends only at the job's limit, with no error text"

    def problems(self, text, path=".github/workflows/x.yml"):
        return check.apt_without_time_bound(path, text)

    # Success.

    def test_an_update_under_timeout_passes(self):
        self.assertEqual(self.problems("          timeout 240 apt-get -o Acquire::Retries=3 update\n"), [], "update")

    def test_an_install_under_timeout_with_an_environment_assignment_passes(self):
        text = "          DEBIAN_FRONTEND=noninteractive timeout 300 apt-get -o Acquire::Retries=3 install -y curl\n"
        self.assertEqual(self.problems(text), [], "the assignment before timeout")

    def test_env_between_timeout_and_apt_get_passes(self):
        text = "          timeout 300 env DEBIAN_FRONTEND=noninteractive apt-get install -y curl\n"
        self.assertEqual(self.problems(text), [], "env(1) runs apt-get under the bound")

    def test_timeout_options_and_units_pass(self):
        for bound in ("timeout 5m", "timeout -k 10 300", "timeout --kill-after=10s 4m", "timeout 90s"):
            with self.subTest(bound=bound):
                self.assertEqual(self.problems(f"          {bound} apt-get update\n"), [], bound)

    def test_an_apt_command_that_fetches_nothing_passes(self):
        self.assertEqual(self.problems("          apt-get clean\n          apt-cache policy\n"), [], "no update, no install")

    def test_a_comment_naming_apt_get_passes(self):
        self.assertEqual(self.problems("          # apt-get update can stall\n"), [], "a comment")

    def test_a_shell_script_under_timeout_passes(self):
        self.assertEqual(self.problems('timeout 240 apt-get update\n', "scripts/x.sh"), [], "a script")

    def test_each_of_two_bounded_calls_on_one_line_passes(self):
        self.assertEqual(self.problems("          timeout 240 apt-get update && timeout 300 apt-get install -y jq\n"), [], "both bounded")

    # Failure.

    def test_a_bare_update_is_found(self):
        self.assertEqual(self.problems("          apt-get -o Acquire::Retries=3 update -qq\n"), [f".github/workflows/x.yml:1: {self.SAID}"], "update")

    def test_a_bare_install_after_an_assignment_is_found(self):
        text = "          DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=3 install -y curl\n"
        self.assertEqual(self.problems(text), [f".github/workflows/x.yml:1: {self.SAID}"], "install")

    def test_a_sudo_apt_get_is_found(self):
        self.assertEqual(self.problems("          sudo apt-get install -y jq\n"), [f".github/workflows/x.yml:1: {self.SAID}"], "sudo")

    def test_a_bare_assignment_after_timeout_is_found(self):
        # timeout(1) runs a command, not a shell assignment: this line
        # would try to run a program named DEBIAN_FRONTEND=noninteractive.
        text = "          timeout 300 DEBIAN_FRONTEND=noninteractive apt-get install -y curl\n"
        self.assertEqual(self.problems(text), [f".github/workflows/x.yml:1: {self.SAID}"], "assignment as the command")

    def test_timeout_with_no_duration_is_found(self):
        self.assertEqual(self.problems("          timeout apt-get update\n"), [f".github/workflows/x.yml:1: {self.SAID}"], "no duration")

    def test_a_timeout_on_an_earlier_command_does_not_count(self):
        text = "          timeout 10 true && apt-get update\n"
        self.assertEqual(self.problems(text), [f".github/workflows/x.yml:1: {self.SAID}"], "the bound belongs to true")

    def test_the_second_of_two_calls_on_one_line_is_found(self):
        text = "          timeout 240 apt-get update && apt-get install -y jq\n"
        self.assertEqual(self.problems(text), [f".github/workflows/x.yml:1: {self.SAID}"], "the install")

    def test_a_continued_apt_get_is_reported_at_its_first_line(self):
        text = "          true\n          apt-get install -y \\\n            curl jq\n"
        self.assertEqual(self.problems(text), [f".github/workflows/x.yml:2: {self.SAID}"], "continued")

    def test_a_shell_script_and_an_action_are_found(self):
        self.assertEqual(self.problems("apt-get update\n", "scripts/x.sh"), [f"scripts/x.sh:1: {self.SAID}"], "script")
        path = ".github/actions/a/action.yml"
        self.assertEqual(self.problems("      run: apt-get update\n", path), [f"{path}:1: {self.SAID}"], "action")

    # Edge.

    def test_the_main_tree_before_this_rule_had_two_unbounded_calls(self):
        text = (
            "            apt-get -o Acquire::Retries=3 update -qq\n"
            "            DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=3 install -y -qq --no-install-recommends curl jq openssl python3 ca-certificates >/dev/null\n"
        )
        self.assertEqual(len(self.problems(text, ".github/workflows/release.yml")), 2, "release.yml:265 and :266 on 4fcddae")

    def test_the_real_tree_bounds_every_apt_get(self):
        root = HERE.parent
        for p in check.files(root):
            rel = p.relative_to(root).as_posix()
            with self.subTest(rel=rel):
                self.assertEqual(check.apt_without_time_bound(rel, p.read_text(encoding="utf-8")), [], rel)

    def test_the_whole_check_reports_an_unbounded_apt_get(self):
        with tempfile.TemporaryDirectory() as d:
            root = pathlib.Path(d)
            (root / "scripts").mkdir()
            (root / "scripts/x.sh").write_text("apt-get update\n", encoding="utf-8")
            problems = check.check(root)
        self.assertIn(f"scripts/x.sh:1: {self.SAID}", problems)


class InstallStepTimeout(unittest.TestCase):
    """A workflow step that installs packages over the network has a
    timeout-minutes of its own, so a stalled mirror ends that step with a
    named failure and leaves the job's own limit for the job's work."""

    SAID = "a step that installs packages over the network has no timeout-minutes of its own"
    JOB = "jobs:\n  smoke:\n    runs-on: ubuntu-24.04\n    timeout-minutes: 20\n    steps:\n"

    def problems(self, text, path=".github/workflows/x.yml"):
        return check.install_steps_without_timeout(path, text)

    def step(self, *lines, minutes=None):
        head = "      - name: install\n"
        if minutes is not None:
            head += f"        timeout-minutes: {minutes}\n"
        return head + "        run: |\n" + "".join(f"          {line}\n" for line in lines)

    # Success.

    def test_an_apt_step_with_its_own_limit_passes(self):
        self.assertEqual(self.problems(self.JOB + self.step("timeout 240 apt-get update", minutes=8)), [], "apt")

    def test_each_installer_with_its_own_limit_passes(self):
        for line in (
            "dnf install -y jq",
            "python3 -m pip install -r requirements.txt",
            "pip install ruff",
            "npm ci",
            "npm install",
            "npx playwright install --with-deps chromium",
        ):
            with self.subTest(line=line):
                self.assertEqual(self.problems(self.JOB + self.step(line, minutes=5)), [], line)

    def test_a_limit_below_the_run_key_passes(self):
        text = self.JOB + "      - name: install\n        run: timeout 240 apt-get update\n        timeout-minutes: 8\n"
        self.assertEqual(self.problems(text), [], "key order does not matter")

    def test_a_step_that_installs_nothing_needs_no_limit(self):
        self.assertEqual(self.problems(self.JOB + self.step("cargo build --release", "pip --version")), [], "no install")

    def test_a_uses_step_needs_no_limit(self):
        self.assertEqual(self.problems(self.JOB + "      - uses: actions/setup-node@v6\n        with:\n          node-version: 24\n"), [], "an action")

    def test_a_comment_naming_an_install_needs_no_limit(self):
        self.assertEqual(self.problems(self.JOB + self.step("# npm ci runs in the next step", "true")), [], "a comment")

    def test_a_composite_action_is_not_read(self):
        # Composite action steps take no timeout-minutes; the job that uses
        # the action carries its limit.
        text = "runs:\n  using: composite\n  steps:\n    - run: npm ci\n      shell: bash\n"
        self.assertEqual(self.problems(text, ".github/actions/a/action.yml"), [], "composite")

    def test_a_shell_script_is_not_read(self):
        self.assertEqual(self.problems("npm ci\n", "scripts/x.sh"), [], "a script")

    # Failure.

    def test_an_apt_step_without_a_limit_is_found(self):
        self.assertEqual(self.problems(self.JOB + self.step("timeout 240 apt-get update")), [f".github/workflows/x.yml:6: {self.SAID}"], "apt")

    def test_each_installer_without_a_limit_is_found(self):
        for line in (
            "dnf -y install jq",
            "microdnf install -y jq",
            "python3 -m pip install -r requirements.txt",
            "pip3 install ruff",
            "npm ci",
            "npx playwright install chromium",
        ):
            with self.subTest(line=line):
                self.assertEqual(self.problems(self.JOB + self.step(line)), [f".github/workflows/x.yml:6: {self.SAID}"], line)

    def test_the_job_s_limit_does_not_count_for_the_step(self):
        self.assertIn("timeout-minutes: 20", self.JOB, "the job has one")
        self.assertEqual(len(self.problems(self.JOB + self.step("npm ci"))), 1, "the step still needs its own")

    def test_a_limit_of_a_later_step_does_not_count(self):
        text = self.JOB + self.step("npm ci") + self.step("true", minutes=5)
        self.assertEqual(self.problems(text), [f".github/workflows/x.yml:6: {self.SAID}"], "the first step")

    def test_a_limit_inside_with_does_not_count(self):
        text = self.JOB + "      - name: install\n        run: npm ci\n        with:\n          timeout-minutes: 5\n"
        self.assertEqual(self.problems(text), [f".github/workflows/x.yml:6: {self.SAID}"], "nested under with")

    # Edge.

    def test_the_release_smoke_step_on_main_had_no_limit(self):
        text = self.JOB + self.step(
            "set -eu",
            "if command -v apt-get >/dev/null; then",
            "  apt-get -o Acquire::Retries=3 update -qq",
            "else",
            "  dnf install -y jq openssl python3 >/dev/null",
            "fi",
        )
        self.assertEqual(len(self.problems(text, ".github/workflows/release.yml")), 1, "one step, reported once")

    def test_the_real_tree_gives_every_install_step_a_limit(self):
        root = HERE.parent
        for p in check.files(root):
            rel = p.relative_to(root).as_posix()
            with self.subTest(rel=rel):
                self.assertEqual(check.install_steps_without_timeout(rel, p.read_text(encoding="utf-8")), [], rel)

    def test_the_whole_check_reports_a_step_without_a_limit(self):
        with tempfile.TemporaryDirectory() as d:
            root = pathlib.Path(d)
            (root / ".github/workflows").mkdir(parents=True)
            (root / ".github/workflows/x.yml").write_text(self.JOB + self.step("../scripts/retry.sh npm ci"), encoding="utf-8")
            problems = check.check(root)
        self.assertIn(f".github/workflows/x.yml:6: {self.SAID}", problems)

    def test_the_whole_check_fails_under_the_floor(self):
        with tempfile.TemporaryDirectory() as d:
            problems = check.check(d)
        self.assertIn(f"found 0 workflow steps that install packages; expected at least {check.MIN_INSTALL_STEPS}. A reading that lost the steps cannot pass", problems)

    def test_the_real_tree_has_install_steps_to_read(self):
        root = HERE.parent
        count = sum(check.install_steps(p.relative_to(root).as_posix(), p.read_text(encoding="utf-8")) for p in check.files(root))
        self.assertGreaterEqual(count, check.MIN_INSTALL_STEPS, "a reading that lost the steps cannot pass")


class TheRealTree(unittest.TestCase):
    def test_every_download_in_the_tree_retries(self):
        root = HERE.parent
        self.assertEqual(check.check(root), [])

    def test_every_known_release_download_goes_through_the_one_rule(self):
        root = HERE.parent
        self.assertGreaterEqual(check.release_downloads(root), check.MIN_RELEASE_DOWNLOADS)

    def test_the_real_pinned_download_action_has_the_one_rule_shape(self):
        text = (HERE.parent / ".github/actions/pinned-download/action.yml").read_text(encoding="utf-8")
        self.assertEqual(check.pinned_action_problems(text), [])


if __name__ == "__main__":
    unittest.main()
