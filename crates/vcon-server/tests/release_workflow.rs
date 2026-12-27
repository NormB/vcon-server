// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The crates.io job in .github/workflows/release.yml: what it may publish,
//! when, and with which credential. crates.io versions can never be
//! replaced, so these hold the parts a careless edit could break.

use std::path::Path;

fn release_yml() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/release.yml");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The lines of the job `name` under `jobs:`, up to the next job.
fn job(yml: &str, name: &str) -> String {
    let header = format!("  {name}:");
    let mut lines = yml.lines().skip_while(|line| *line != header);
    assert!(lines.next().is_some(), "no job {name}");
    lines
        .take_while(|line| {
            let next_job = line.starts_with("  ")
                && !line.starts_with("   ")
                && !line.trim_start().starts_with('#');
            !next_job
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The non-comment lines of `text`, so a comment cannot satisfy a check.
fn code(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_crates_io_job_authenticates_by_trusted_publishing_only() {
    let job = code(&job(&release_yml(), "crates-io"));
    assert!(
        job.contains("id-token: write"),
        "OIDC is needed for the token exchange"
    );
    assert!(job.contains("contents: read"));
    assert!(
        job.contains(
            "uses: rust-lang/crates-io-auth-action@3268eb413133e2960fa4ae0e963ca76380c54cd9"
        ),
        "the auth action, pinned by the commit of v1.0.6"
    );
    assert!(
        job.contains("CARGO_REGISTRY_TOKEN: ${{ steps.auth.outputs.token }}"),
        "the only token is the one the exchange returns"
    );
    assert!(!job.contains("secrets."), "no stored crates.io secret");
}

#[test]
fn the_crates_io_job_matches_the_trusted_publisher_on_crates_io() {
    // crates.io's trusted publisher for each crate names release.yml and the
    // environment crates-io; a job without it would be refused.
    let job = job(&release_yml(), "crates-io");
    assert!(code(&job).contains("\n    environment: crates-io\n"));
}

#[test]
fn a_tag_publishes_only_after_the_signature_and_never_twice() {
    let job = code(&job(&release_yml(), "crates-io"));
    assert!(
        job.contains("needs: [version, sign]"),
        "after the files are verified and signed, beside the GitHub release"
    );
    assert!(
        job.contains("(github.ref_type == 'tag' && needs.sign.result == 'success')"),
        "a tag publishes only when the files of its commit are verified and signed"
    );
    assert!(
        job.contains("for crate in vcon vcon-server vcon-client; do"),
        "each published crate, vcon before the two that use it"
    );
    assert!(
        job.contains("https://crates.io/api/v1/crates/${crate}/${version}"),
        "each version is looked up on crates.io before an upload"
    );
    assert!(
        job.contains("already on crates.io"),
        "a version there is skipped"
    );
    assert!(job.contains("cargo publish --locked --no-verify -p \"$crate\""));
}

/// `--no-verify` leaves out cargo's build of the package, so the same
/// build must be a job without which no tag is released.
#[test]
fn what_a_tag_uploads_unbuilt_was_built_from_its_package_by_ci() {
    let ci = workflow("ci.yml");
    assert!(
        code(&job(&ci, "packages")).contains("check_package"),
        "the job builds each crate from its .crate"
    );
    assert!(
        needs(&ci, "ci-extended-success").contains(&"packages".to_owned()),
        "tier 2's verdict, which the release gate asks for, needs it"
    );
}

#[test]
fn a_run_by_hand_is_always_a_dry_run() {
    let yml = release_yml();
    let on = &yml[..yml.find("\njobs:").expect("jobs")];
    let input = &on[on
        .find("crates_io_dry_run:")
        .expect("a crates_io_dry_run input")..];
    assert!(
        input.contains("default: true"),
        "a run by hand includes the dry run"
    );
    let job = code(&job(&yml, "crates-io"));
    assert!(
        job.contains("github.event_name == 'workflow_dispatch' && inputs.crates_io_dry_run"),
        "by hand, the job runs only when asked"
    );
    assert!(
        job.contains("DRY_RUN: ${{ github.event_name != 'push' }}"),
        "only a tag push uploads"
    );
    assert!(
        job.contains("cargo publish --dry-run --locked -p vcon -p vcon-server -p vcon-client\n"),
        "every crate in one dry run, so the others verify against the packaged vcon"
    );
}

#[test]
fn the_token_exchange_is_checked_and_the_token_never_printed() {
    let job = code(&job(&release_yml(), "crates-io"));
    let check = &job[job
        .find("Check the token exchange")
        .expect("a step checks the exchange")..];
    assert!(
        check.contains("TOKEN: ${{ steps.auth.outputs.token }}"),
        "the step reads the token the exchange returned"
    );
    assert!(
        check.contains("[ -n \"$TOKEN\" ]"),
        "an empty token fails the job"
    );
    assert!(
        check.contains("${#TOKEN}"),
        "the log says only how long it is"
    );
    for leak in [
        "echo \"$TOKEN\"",
        "echo $TOKEN",
        "${TOKEN}",
        "echo \"$CARGO_REGISTRY_TOKEN\"",
    ] {
        assert!(!job.contains(leak), "the token is never printed: {leak}");
    }
    assert!(
        job.find("Check the token exchange") < job.find("Publish what crates.io does not have yet"),
        "the exchange is checked before anything is published"
    );
}

#[test]
fn a_dry_run_names_each_crate_and_never_publishes() {
    let job = code(&job(&release_yml(), "crates-io"));
    // What is done by the status of the version, after the owner's check.
    let (_, job) = job
        .split_once("case \"$status\" in")
        .expect("the version's status is judged");
    let published = &job[job
        .find("200)")
        .expect("a branch for a version crates.io has")..];
    let published = &published[..published.find(";;").expect("end of the branch")];
    assert!(published.contains("version already published: verified package only"));
    assert!(
        !published.contains("cargo publish"),
        "nothing is published again"
    );
    let new = &job[job.find("404)").expect("a branch for a new version")..];
    let new = &new[..new
        .find("*) echo \"crates.io answered ${status}")
        .expect("the end of the branch")];
    let (dry, real) = new.split_once("else").expect("a dry and a real branch");
    assert!(dry.contains("new version: dry run passed"), "{dry}");
    assert!(
        !dry.contains("cargo publish"),
        "a dry run uploads nothing: {dry}"
    );
    assert!(
        real.contains("cargo publish --locked --no-verify -p \"$crate\""),
        "{real}"
    );
}

/// Trusted publishing cannot make a crate, so a tag that has a new one must
/// say so and fail, after it has published the others: a run again then
/// skips those.
#[test]
fn a_crate_that_was_never_published_fails_the_job_after_the_others() {
    let job = code(&job(&release_yml(), "crates-io"));
    let (_, first) = job
        .split_once("elif [ \"$made\" = 404 ]; then")
        .expect("a branch for a crate that is not there");
    let first = &first[..first.find("else").expect("the end of the branch")];
    assert!(
        first.contains("by hand") && first.contains("by_hand=1"),
        "it says what to do: {first}"
    );
    assert!(
        !first.contains("exit") && !first.contains("cargo publish"),
        "it goes on with the other crates: {first}"
    );
    assert!(
        job.trim_end().ends_with("exit \"$by_hand\""),
        "and the job fails at its end"
    );
}

/// Until its first release the name of a new crate is free for anyone, at
/// the very version of the next tag. Such a crate must not be taken for one
/// that is published already.
#[test]
fn a_crate_of_someone_else_stops_the_job_before_it_is_skipped_or_published() {
    let job = code(&job(&release_yml(), "crates-io"));
    let made = job
        .find("https://crates.io/api/v1/crates/${crate}\")")
        .expect("the crate itself is looked up");
    let owner = job
        .find("https://crates.io/api/v1/crates/${crate}/owners")
        .expect("its owners are asked for");
    let version = job
        .find("https://crates.io/api/v1/crates/${crate}/${version}")
        .expect("the version is looked up");
    assert!(
        made < owner && owner < version,
        "the owner is known before the version is judged"
    );
    let check = &job[owner..version];
    assert!(
        check.contains("ascii_downcase) == \"normb\"") && check.contains("exit 1"),
        "another owner ends the job: {check}"
    );
}

/// The workflow publishes the crates that Cargo.toml lists as published.
#[test]
fn the_workflow_publishes_each_crate_the_workspace_lists() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let manifest: toml::Table = std::fs::read_to_string(manifest)
        .expect("Cargo.toml")
        .parse()
        .expect("TOML");
    let mut listed: Vec<&str> = manifest["workspace"]["metadata"]["published"]
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    listed.sort_unstable();
    let job = code(&job(&release_yml(), "crates-io"));
    let (_, rest) = job.split_once("for crate in ").expect("a loop");
    let mut published: Vec<&str> = rest
        .split(';')
        .next()
        .expect("its words")
        .split_whitespace()
        .collect();
    published.sort_unstable();
    assert_eq!(published, listed, "none is left out");
}

#[test]
fn each_crate_is_looked_up_at_its_own_version() {
    // The crates keep their own versions (vcon 0.2.0 beside vcon-server
    // 0.1), so the workspace's version names neither for certain.
    let job = code(&job(&release_yml(), "crates-io"));
    assert!(
        job.contains("version=\"$(cargo pkgid -p \"$crate\" | sed 's/.*[#@]//')\""),
        "each crate's version is read from its own manifest"
    );
    assert!(
        !job.contains("${VERSION}"),
        "no one version stands for every crate"
    );
}

#[test]
fn job_reads_one_job_only() {
    let yml = "jobs:\n  a:\n    x: 1\n    # c\n  b:\n    y: 2\n";
    assert_eq!(job(yml, "a"), "    x: 1\n    # c");
    assert_eq!(job(yml, "b"), "    y: 2");
}

// Each release proves its own binaries: release.yml builds each target a
// second time, in another checkout with another CARGO_HOME, and compares
// the binary of the archive with that build before anything is attested
// or published. Until then no run compared a released binary: the
// reproducible-build workflow built x86_64 only and never on a tag.

fn workflow(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.github/workflows")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The jobs the job `name` names under `needs:`, written as a list on
/// one line or as one name; none when the job has no such line.
fn needs(yml: &str, name: &str) -> Vec<String> {
    code(&job(yml, name))
        .lines()
        .find_map(|line| line.strip_prefix("    needs:"))
        .map(|list| {
            list.trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .split(',')
                .map(|job| job.trim().to_owned())
                .filter(|job| !job.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// The names of the jobs of a workflow.
fn jobs(yml: &str) -> Vec<String> {
    yml.lines()
        .skip_while(|line| *line != "jobs:")
        .skip(1)
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| line.trim().strip_suffix(':'))
        .map(str::to_owned)
        .collect()
}

/// Whether the job `later` cannot start before `earlier` has ended: it
/// needs it, or needs a job that does.
fn waits_for(yml: &str, later: &str, earlier: &str) -> bool {
    let known = jobs(yml);
    let mut seen: Vec<String> = Vec::new();
    let mut open = vec![later.to_owned()];
    while let Some(name) = open.pop() {
        if seen.contains(&name) || !known.contains(&name) {
            continue;
        }
        for needed in needs(yml, &name) {
            if needed == earlier {
                return true;
            }
            open.push(needed);
        }
        seen.push(name);
    }
    false
}

/// The `target` and `runner` pairs of a job's matrix.
fn targets(job: &str) -> Vec<(String, String)> {
    let code = code(job);
    let lines: Vec<&str> = code.lines().map(str::trim).collect();
    lines
        .windows(2)
        .filter_map(|pair| {
            let target = pair[0].strip_prefix("- target: ")?;
            let runner = pair[1].strip_prefix("runner: ")?;
            Some((target.to_owned(), runner.to_owned()))
        })
        .collect()
}

/// The container image a job runs in.
fn image(job: &str) -> Option<String> {
    code(job)
        .lines()
        .find_map(|line| line.trim().strip_prefix("image: "))
        .map(str::to_owned)
}

/// The events of a workflow's `on:` block.
fn events(yml: &str) -> Vec<String> {
    yml.lines()
        .skip_while(|line| *line != "on:")
        .skip(1)
        .take_while(|line| line.is_empty() || line.starts_with(' '))
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| line.trim().split(':').next())
        .map(str::to_owned)
        .collect()
}

/// A workflow of the release's shape, for the readers above.
const SHAPE: &str = "on:\n  push:\n    tags: ['v*']\n  # pull_request:\n  workflow_dispatch:\n\n\
jobs:\n  version:\n    runs-on: x\n  build:\n    needs: version\n    container:\n      image: a:1@sha256:00\n    strategy:\n      matrix:\n        include:\n          - target: t-one\n            runner: r-one\n          - target: t-two\n            runner: r-two\n  rebuild:\n    needs: version\n  reproduced:\n    needs: [version, build, rebuild]\n  attest:\n    # needs: [nothing]\n    needs: [version, build, reproduced]\n  publish:\n    needs: [version, attest]\n";

#[test]
fn the_jobs_a_job_needs_are_read_from_a_list_and_from_one_name() {
    assert_eq!(
        needs(SHAPE, "reproduced"),
        ["version", "build", "rebuild"],
        "a list"
    );
    assert_eq!(needs(SHAPE, "build"), ["version"], "one name");
}

#[test]
fn a_job_that_names_no_other_job_needs_none() {
    assert_eq!(
        needs(SHAPE, "version"),
        Vec::<String>::new(),
        "no needs line"
    );
}

#[test]
fn a_needs_line_in_a_comment_is_not_read() {
    assert_eq!(
        needs(SHAPE, "attest"),
        ["version", "build", "reproduced"],
        "the comment above the line names another list"
    );
}

#[test]
fn the_jobs_of_a_workflow_are_its_names_under_jobs() {
    assert_eq!(
        jobs(SHAPE),
        [
            "version",
            "build",
            "rebuild",
            "reproduced",
            "attest",
            "publish"
        ],
        "each job once, and no key of the on block or of a job"
    );
}

#[test]
fn a_job_waits_for_a_job_it_needs_through_another() {
    assert!(
        waits_for(SHAPE, "publish", "rebuild"),
        "publish needs attest, attest needs reproduced, reproduced needs rebuild"
    );
    assert!(waits_for(SHAPE, "attest", "reproduced"), "named directly");
}

#[test]
fn a_job_does_not_wait_for_one_that_no_needs_line_leads_to() {
    assert!(
        !waits_for(SHAPE, "build", "rebuild"),
        "the two builds run side by side"
    );
    assert!(
        !waits_for(SHAPE, "rebuild", "publish"),
        "needs lines are followed one way"
    );
}

#[test]
fn a_workflow_whose_attest_job_skips_the_comparison_is_seen() {
    let skipped = SHAPE.replace(
        "    needs: [version, build, reproduced]",
        "    needs: [version, build]",
    );
    assert!(
        !waits_for(&skipped, "publish", "reproduced"),
        "nothing leads from publish to the comparison"
    );
}

#[test]
fn a_job_that_needs_itself_or_an_unknown_job_ends_the_walk() {
    let looped = "jobs:\n  a:\n    needs: [a, ghost]\n  b:\n    needs: a\n";
    assert!(!waits_for(looped, "b", "c"), "a loop is walked once");
    assert!(
        !waits_for(looped, "ghost", "a"),
        "a job the workflow does not have"
    );
}

#[test]
fn the_targets_of_a_matrix_are_read_with_their_runners() {
    assert_eq!(
        targets(&job(SHAPE, "build")),
        [
            ("t-one".to_owned(), "r-one".to_owned()),
            ("t-two".to_owned(), "r-two".to_owned())
        ],
        "each target and the runner on the line after it"
    );
    assert_eq!(
        targets(&job(SHAPE, "rebuild")),
        Vec::new(),
        "a job without a matrix"
    );
}

#[test]
fn the_image_of_a_job_is_read_and_a_job_without_one_has_none() {
    assert_eq!(
        image(&job(SHAPE, "build")).as_deref(),
        Some("a:1@sha256:00"),
        "the container's image"
    );
    assert_eq!(image(&job(SHAPE, "rebuild")), None, "no container");
}

#[test]
fn the_events_of_a_workflow_leave_out_comments_and_their_own_keys() {
    assert_eq!(
        events(SHAPE),
        ["push", "workflow_dispatch"],
        "pull_request is in a comment, tags is a key of push"
    );
}

#[test]
fn the_release_builds_each_target_a_second_time_in_the_same_container() {
    let yml = release_yml();
    let build = job(&yml, "build");
    let rebuild = job(&yml, "rebuild");
    assert_eq!(
        targets(&build).len(),
        2,
        "the release builds x86_64 and aarch64"
    );
    assert_eq!(
        targets(&rebuild),
        targets(&build),
        "the second build covers each target of the first, on the same runner"
    );
    assert!(image(&build).is_some(), "the build names its container");
    assert_eq!(
        image(&rebuild),
        image(&build),
        "the same image, digest for digest"
    );
}

#[test]
fn the_second_build_is_the_scripts_rebuild_and_not_a_copy_of_the_first() {
    let yml = release_yml();
    let rebuild = code(&job(&yml, "rebuild"));
    assert!(
        rebuild.contains(
            "bash scripts/reproducible-build.sh rebuild \"$TARGET\" \"$RUNNER_TEMP/rebuild\""
        ),
        "another checkout and another CARGO_HOME, made by the script"
    );
    assert!(
        rebuild.contains("bash scripts/release-build-env.sh"),
        "the container is prepared as the build's is"
    );
    assert!(
        !rebuild.contains("download-artifact"),
        "the second build takes nothing from the first"
    );
    assert!(
        !waits_for(&yml, "rebuild", "build"),
        "the two builds run side by side"
    );
}

#[test]
fn the_archives_binary_is_compared_with_the_second_build_for_each_target() {
    let yml = release_yml();
    let reproduced = code(&job(&yml, "reproduced"));
    for needed in ["build", "rebuild"] {
        assert!(
            needs(&yml, "reproduced").contains(&needed.to_owned()),
            "the comparison waits for {needed}"
        );
    }
    assert!(
        reproduced.contains("bash scripts/reproducible-build.sh compare"),
        "the script's verdict: identical with the digest, or the evidence and code 1"
    );
    for (target, _) in targets(&job(&yml, "build")) {
        assert!(
            reproduced.contains(&target),
            "the comparison names {target}"
        );
    }
    assert!(
        reproduced.contains("tar xzf"),
        "the first binary is the one in the archive that is released"
    );
    assert!(
        !reproduced.contains("continue-on-error") && !reproduced.contains("|| true"),
        "a difference fails the job"
    );
}

#[test]
fn nothing_is_attested_or_published_before_the_comparison() {
    let yml = release_yml();
    for later in ["attest", "sign", "publish", "crates-io"] {
        assert!(
            waits_for(&yml, later, "reproduced"),
            "{later} waits for the comparison"
        );
    }
    assert!(
        !code(&job(&yml, "reproduced")).contains("if:"),
        "the comparison runs wherever the builds do"
    );
}

/// The files of a release are built and attested at its merge, and the tag
/// takes them from that run. The run that built must be the one that
/// attests, and what the tag takes must be attested for its own commit.
#[test]
fn a_tag_publishes_only_files_attested_for_its_commit_by_the_run_that_built_them() {
    let yml = release_yml();
    let version = code(&job(&yml, "version"));
    assert!(
        version.contains("scripts/release_run.py \"$GITHUB_REPOSITORY\" \"$GITHUB_SHA\""),
        "the run is the one of the tagged commit"
    );
    for built in ["build", "rebuild"] {
        assert!(
            code(&job(&yml, built)).contains("if: needs.version.outputs.build == 'true'"),
            "{built} runs unless such a run succeeded"
        );
    }
    let attest = code(&job(&yml, "attest"));
    assert!(
        attest.contains("actions/attest-build-provenance@") && !attest.contains("run-id:"),
        "a run attests only what it built itself"
    );
    for good in ["smoke", "reproduced"] {
        assert!(
            waits_for(&yml, "attest", good),
            "the files a tag may take exist only after {good}"
        );
    }
    let sign = code(&job(&yml, "sign"));
    assert!(
        !sign.contains("actions/attest"),
        "the tag's run says nothing of files it did not build"
    );
    let taken = sign
        .find("run-id: ${{ needs.version.outputs.built_run || github.run_id }}")
        .expect("the files of main's run, or of this one");
    let verified = sign
        .find("--source-digest \"$GITHUB_SHA\" --source-ref \"$BUILT_REF\"")
        .expect("each file is asked for its commit and branch");
    let signed = sign.find("cosign sign-blob").expect("the signature");
    assert!(
        taken < verified && verified < signed,
        "verified before anything is signed"
    );
    assert!(
        sign.contains(
            "(needs.version.outputs.built_run != '' || needs.attest.result == 'success')"
        ),
        "with no such run, this run's own files must have been attested"
    );
    for later in ["publish", "crates-io"] {
        assert!(waits_for(&yml, later, "sign"), "{later} waits for it");
    }
}

#[test]
fn the_reproducible_workflow_runs_weekly_and_by_hand_for_both_targets() {
    let yml = workflow("reproducible.yml");
    assert_eq!(
        events(&yml),
        ["schedule", "workflow_dispatch"],
        "release.yml compares both targets on a pull request that changes the build, so \
         this workflow does not build them again there"
    );
    let job = job(&yml, "reproducible");
    assert_eq!(
        targets(&job),
        targets(&super_build()),
        "the targets and runners of the release build"
    );
    assert_eq!(
        image(&job),
        image(&super_build()),
        "the release build's container"
    );
}

/// The release workflow's build job.
fn super_build() -> String {
    job(&release_yml(), "build")
}

#[test]
fn a_run_by_hand_can_name_the_build_time_and_builds_the_ref_it_runs_on() {
    let yml = workflow("reproducible.yml");
    let on = &yml[..yml.find("\njobs:").expect("jobs")];
    assert!(
        on.contains("source_date_epoch:"),
        "the input source_date_epoch"
    );
    let job = code(&job(&yml, "reproducible"));
    assert!(
        !job.contains("ref:"),
        "both checkouts take the ref the run is started on (a tag is `--ref v<version>`), \
         never a ref given as an input"
    );
    assert!(
        job.contains("SOURCE_DATE_EPOCH: ${{ inputs.source_date_epoch }}"),
        "the build time is given to the script in the environment"
    );
    assert!(
        !job.contains("run: bash scripts/reproducible-build.sh check ${{"),
        "no input is written into a command line"
    );
}

/// The files of .github/workflows, by name.
fn workflows() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    let mut found: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yml"))
        .map(|path| {
            let name = path
                .file_name()
                .expect("a name")
                .to_string_lossy()
                .into_owned();
            let text = std::fs::read_to_string(&path).expect("a workflow");
            (name, text)
        })
        .collect();
    found.sort();
    found
}

/// The lines of `yml`, outside comments, that check out a ref a person
/// typed: an input of a run by hand.
fn input_checkouts(yml: &str) -> Vec<String> {
    code(yml)
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("ref:"))
        .filter(|line| line.contains("inputs.") || line.contains("github.event.inputs"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_checkout_of_an_input_is_found() {
    let yml = "    steps:\n      - uses: actions/checkout@x\n        with:\n          ref: ${{ inputs.ref }}\n      - uses: actions/checkout@x\n        with:\n          ref: ${{ github.event.inputs.branch }}\n";
    assert_eq!(
        input_checkouts(yml),
        [
            "ref: ${{ inputs.ref }}",
            "ref: ${{ github.event.inputs.branch }}"
        ],
        "both ways of naming an input"
    );
}

#[test]
fn a_checkout_of_a_commit_a_workflow_found_is_not_an_inputs() {
    let yml = "          ref: ${{ steps.ci.outputs.sha }}\n          ref: main\n          # ref: ${{ inputs.ref }}\n";
    assert_eq!(
        input_checkouts(yml),
        Vec::<String>::new(),
        "a step's output, a branch name, and a comment"
    );
}

#[test]
fn no_workflow_checks_out_a_ref_given_as_an_input() {
    // CodeQL actions/cache-poisoning/poisonable-step (alerts 75 and 76 on
    // #211): a run by hand or on a schedule runs in the default branch's
    // cache scope, and code checked out from a ref a person typed could
    // write a cache entry that main's jobs restore. A run by hand builds
    // the ref it was started on instead, whose cache scope is its own.
    let found: Vec<String> = workflows()
        .iter()
        .flat_map(|(name, text)| {
            input_checkouts(text)
                .into_iter()
                .map(move |line| format!("{name}: {line}"))
        })
        .collect();
    assert_eq!(
        found,
        Vec::<String>::new(),
        "a workflow checks out a ref given as an input"
    );
    assert!(
        workflows().len() >= 10,
        "the workflows were read: {}",
        workflows().len()
    );
}

/// Runs scripts/reproducible-build.sh with `args` and `epoch` as
/// SOURCE_DATE_EPOCH (unset when `None`); its code, stdout and stderr.
fn script(args: &[&str], epoch: Option<&str>) -> (Option<i32>, String, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    script_at(&root.join("scripts/reproducible-build.sh"), args, epoch)
}

/// The commit time and the author time of the fixture's commits: they
/// differ, so the build time is seen to be the commit's, not the author's.
const COMMITTED: u64 = 1_794_686_400;
const AUTHORED: u64 = 1_794_600_000;

/// The fixture repository's settings: a reserved identity, no signing and
/// no hooks of the caller's.
const FIXTURE_CONFIG: &[&str] = &[
    "-c",
    "user.name=Fixture",
    "-c",
    "user.email=fixture@example.com",
    "-c",
    "commit.gpgsign=false",
    "-c",
    "core.hooksPath=/dev/null",
];

/// git, in `dir`, with nothing of the caller's: a test run by a commit hook
/// inherits GIT_DIR and GIT_INDEX_FILE, which would point every command at
/// the caller's repository (scripts/test-hooks.sh, 2026-10-28).
fn fixture_git(dir: &Path, args: &[&str], committed: u64) {
    let mut command = std::process::Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    let out = command
        .arg("-C")
        .arg(dir)
        .args(FIXTURE_CONFIG)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_DATE", format!("@{AUTHORED} +0000"))
        .env("GIT_COMMITTER_DATE", format!("@{committed} +0000"))
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A new directory holding scripts/reproducible-build.sh, and with `commits`
/// a repository of it with one commit at each of those commit times.
fn build_tree(commits: &[u64]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::create_dir(dir.path().join("scripts")).expect("scripts/");
    std::fs::copy(
        root.join("scripts/reproducible-build.sh"),
        dir.path().join("scripts/reproducible-build.sh"),
    )
    .expect("the script");
    if !commits.is_empty() {
        fixture_git(dir.path(), &["init", "-q"], COMMITTED);
    }
    for (n, &committed) in commits.iter().enumerate() {
        std::fs::write(dir.path().join("n"), n.to_string()).expect("a change");
        fixture_git(dir.path(), &["add", "-A"], committed);
        fixture_git(dir.path(), &["commit", "-q", "-m", "fixture"], committed);
    }
    dir
}

fn script_at(path: &Path, args: &[&str], epoch: Option<&str>) -> (Option<i32>, String, String) {
    let mut command = std::process::Command::new("bash");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command.arg(path).args(args).env_remove("SOURCE_DATE_EPOCH");
    if let Some(epoch) = epoch {
        command.env("SOURCE_DATE_EPOCH", epoch);
    }
    let output = command.output().expect("bash runs the script");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Two files in a new directory, with the bytes given.
fn pair(a: &[u8], b: &[u8]) -> (tempfile::TempDir, String, String) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let (one, two) = (dir.path().join("one"), dir.path().join("two"));
    std::fs::write(&one, a).expect("write one");
    std::fs::write(&two, b).expect("write two");
    let text = |path: &Path| path.to_str().expect("a UTF-8 path").to_owned();
    let (one, two) = (text(&one), text(&two));
    (dir, one, two)
}

#[test]
fn two_equal_files_compare_identical_with_their_digest() {
    let (_dir, one, two) = pair(b"abc", b"abc");
    let (status, out, _) = script(&["compare", &one, &two], None);
    assert_eq!(status, Some(0), "equal files: {out}");
    assert!(
        out.starts_with(
            "identical: ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  "
        ),
        "the SHA-256 of the bytes, for the reader to set beside a release's: {out}"
    );
}

#[test]
fn two_files_that_differ_by_one_byte_fail_with_the_evidence() {
    let (_dir, one, two) = pair(b"abcdefgh", b"abcdefgX");
    let (status, out, _) = script(&["compare", &one, &two], None);
    assert_eq!(status, Some(1), "a difference is code 1: {out}");
    assert!(out.starts_with("NOT reproducible: "), "the verdict: {out}");
    assert!(
        out.contains("differing bytes: 1 "),
        "how many bytes differ: {out}"
    );
    assert!(
        !out.contains("identical"),
        "no digest line of a pass: {out}"
    );
}

#[test]
fn a_file_that_is_a_prefix_of_the_other_is_not_identical() {
    let (_dir, one, two) = pair(b"abc", b"abcd");
    let (status, out, _) = script(&["compare", &one, &two], None);
    assert_eq!(status, Some(1), "another length: {out}");
    assert!(out.starts_with("NOT reproducible: "), "the verdict: {out}");
}

#[test]
fn two_empty_files_compare_identical() {
    let (_dir, one, two) = pair(b"", b"");
    let (status, out, _) = script(&["compare", &one, &two], None);
    assert_eq!(status, Some(0), "no bytes differ: {out}");
    assert!(
        out.starts_with(
            "identical: e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  "
        ),
        "the SHA-256 of no bytes: {out}"
    );
}

#[test]
fn a_comparison_with_a_missing_file_is_refused() {
    let (dir, one, _) = pair(b"abc", b"abc");
    let missing = dir.path().join("three");
    let missing = missing.to_str().expect("a UTF-8 path");
    let (status, out, err) = script(&["compare", &one, missing], None);
    assert_eq!(status, Some(1), "no second file: {err}");
    assert!(err.contains("no such file: "), "the reason: {err}");
    assert!(out.is_empty(), "no verdict: {out}");
}

#[test]
fn a_comparison_of_one_file_is_refused() {
    let (_dir, one, _) = pair(b"abc", b"abc");
    let (status, _, err) = script(&["compare", &one], None);
    assert_eq!(status, Some(1), "one argument: {err}");
    assert!(err.contains("usage: "), "the usage: {err}");
}

#[test]
fn the_build_time_is_the_one_given() {
    let (status, out, err) = script(&["epoch"], Some("1794686421"));
    assert_eq!(status, Some(0), "a time in seconds: {err}");
    assert_eq!(out, "1794686421\n", "the time given, unchanged");
}

// The build time tests run the script from a checkout of their own: the
// commit hook runs the tests in a copy of the staged files, which is no
// repository, so a test that read this tree's commit failed there when
// the hook was run by hand or from a main checkout (2026-11-17).

fn epoch_in(dir: &tempfile::TempDir, epoch: Option<&str>) -> (Option<i32>, String, String) {
    script_at(
        &dir.path().join("scripts/reproducible-build.sh"),
        &["epoch"],
        epoch,
    )
}

#[test]
fn the_build_time_is_the_commits_when_none_is_given() {
    let dir = build_tree(&[COMMITTED]);
    let (status, out, err) = epoch_in(&dir, None);
    assert_eq!(status, Some(0), "from the checkout: {err}");
    assert_eq!(
        out,
        format!("{COMMITTED}\n"),
        "the time of the commit that is built"
    );
}

#[test]
fn an_empty_build_time_is_no_build_time() {
    let dir = build_tree(&[COMMITTED]);
    let (status, out, err) = epoch_in(&dir, Some(""));
    assert_eq!(status, Some(0), "a run by hand that fills no input: {err}");
    assert_eq!(
        out,
        format!("{COMMITTED}\n"),
        "the commit's time, as with none given"
    );
}

#[test]
fn the_build_time_is_the_commit_time_not_the_author_time() {
    let dir = build_tree(&[COMMITTED]);
    let (_, out, err) = epoch_in(&dir, None);
    assert_ne!(
        out,
        format!("{AUTHORED}\n"),
        "a rebase keeps the author time: {err}"
    );
}

#[test]
fn the_build_time_is_the_newest_commits() {
    let dir = build_tree(&[COMMITTED - 100, COMMITTED]);
    let (status, out, err) = epoch_in(&dir, None);
    assert_eq!(status, Some(0), "two commits: {err}");
    assert_eq!(out, format!("{COMMITTED}\n"), "HEAD, the commit built");
}

#[test]
fn a_tree_that_is_no_checkout_needs_a_build_time() {
    let dir = build_tree(&[]);
    let (status, out, err) = epoch_in(&dir, None);
    assert_eq!(status, Some(1), "no commit, no time: {out}");
    assert!(
        err.contains("is not a git checkout, so there is no commit time for SOURCE_DATE_EPOCH"),
        "the reason: {err}"
    );
    assert!(out.is_empty(), "no time is printed: {out}");
}

#[test]
fn an_empty_build_time_in_a_tree_that_is_no_checkout_is_refused() {
    let dir = build_tree(&[]);
    let (status, _, err) = epoch_in(&dir, Some(""));
    assert_eq!(status, Some(1), "empty is none: {err}");
    assert!(err.contains("is not a git checkout"), "the reason: {err}");
}

#[test]
fn a_build_time_given_needs_no_checkout() {
    let dir = build_tree(&[]);
    let (status, out, err) = epoch_in(&dir, Some("1794686421"));
    assert_eq!(status, Some(0), "the hook's copy, with a time: {err}");
    assert_eq!(out, "1794686421\n", "the time given, unchanged");
}

#[test]
fn a_build_time_given_wins_over_the_commits() {
    let dir = build_tree(&[COMMITTED]);
    let (status, out, err) = epoch_in(&dir, Some("1794686421"));
    assert_eq!(status, Some(0), "both: {err}");
    assert_eq!(out, "1794686421\n", "the caller's time first");
}

#[test]
fn the_fixture_leaves_the_callers_repository_alone() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let before = std::fs::read(root.join("Cargo.toml")).expect("Cargo.toml");
    let dir = build_tree(&[COMMITTED]);
    assert!(
        dir.path().join(".git").is_dir(),
        "the fixture's own repository"
    );
    assert_eq!(
        std::fs::read(root.join("Cargo.toml")).expect("Cargo.toml"),
        before,
        "this tree is untouched"
    );
}

#[test]
fn a_build_time_that_is_not_a_number_of_seconds_is_refused() {
    for epoch in ["yesterday", "1794686421; id", "-5", "17 94", "1.5"] {
        let (status, out, err) = script(&["epoch"], Some(epoch));
        assert_eq!(status, Some(1), "{epoch:?} is refused: {out}");
        assert!(
            err.contains("SOURCE_DATE_EPOCH must be a whole number of seconds"),
            "{epoch:?}: the reason: {err}"
        );
        assert!(out.is_empty(), "{epoch:?}: no time is printed: {out}");
    }
}

#[test]
fn a_second_build_into_a_directory_that_exists_is_refused() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let there = dir.path().to_str().expect("a UTF-8 path");
    // A target no toolchain has: were the refusal ever lost, cargo would
    // end at once instead of building a release binary inside a test.
    let (status, out, err) = script(&["rebuild", "no-such-target", there], None);
    assert_eq!(status, Some(1), "the directory is there: {err}");
    assert!(
        err.contains("exists; give rebuild a new directory"),
        "the reason: {err}"
    );
    assert!(out.is_empty(), "nothing was built: {out}");
}

#[test]
fn a_second_build_without_a_directory_is_refused() {
    let (status, _, err) = script(&["rebuild", "no-such-target"], None);
    assert_eq!(status, Some(1), "one argument: {err}");
    assert!(
        err.contains("usage: ") && err.contains("rebuild <target-triple> <workdir>"),
        "the usage: {err}"
    );
}

#[test]
fn the_build_says_which_commit_and_build_time_it_used() {
    let script = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/reproducible-build.sh"),
    )
    .expect("the script");
    let build = &script[script.find("cmd_build() {").expect("cmd_build")..];
    let build = &build[..build.find("\n}\n").expect("the function's end")];
    assert!(
        build.contains("SOURCE_DATE_EPOCH=$(build_epoch)"),
        "the build and `epoch` take the time from one function"
    );
    assert!(
        build.contains("printf 'reproducible-build: commit %s, SOURCE_DATE_EPOCH=%s\\n'"),
        "a log shows the input that makes a pull request's digest differ from a release's"
    );
}

// The website names a release only once it exists. The pages name the
// version of the tree they are built from, and a release commit changes
// it before its tag exists: at 0.4.6 the site said "0.4.6 is released",
// with that release's download commands, for 22 minutes 9 seconds before
// the release was published. pages.yml now deploys a commit only when
// scripts/advertised_release.py finds a complete release of its version,
// and release.yml deploys the site, from main, after it has published.

/// The step of `job` named `name`, to the next step.
fn step(job: &str, name: &str) -> String {
    let start = job
        .find(&format!("- name: {name}\n"))
        .unwrap_or_else(|| panic!("no step {name}"));
    let rest = &job[start..];
    let end = rest[2..].find("\n      - ").map_or(rest.len(), |at| at + 3);
    rest[..end].to_owned()
}

#[test]
fn a_step_is_read_to_the_next_step() {
    let job = "    steps:\n      - name: A\n        run: one\n      - uses: x\n      - name: B\n        run: two\n";
    assert_eq!(
        step(job, "A"),
        "- name: A\n        run: one\n",
        "to the next step"
    );
    assert_eq!(
        step(job, "B"),
        "- name: B\n        run: two\n",
        "the last step"
    );
}

#[test]
fn pages_decides_before_it_builds_and_builds_only_a_released_version() {
    let yml = workflow("pages.yml");
    assert!(
        waits_for(&yml, "build", "decide") && waits_for(&yml, "deploy", "decide"),
        "the build and the deploy wait for the decision"
    );
    let build = code(&job(&yml, "build"));
    assert!(
        build.contains("if: needs.decide.outputs.verdict == 'deploy'"),
        "a held commit is not built, so it is not deployed"
    );
    let decide = code(&job(&yml, "decide"));
    assert!(
        decide.contains(
            "python3 -I scripts/advertised_release.py decide --repo \"$GITHUB_REPOSITORY\" \
             --expect \"$EXPECT\" --github-output \"$GITHUB_OUTPUT\""
        ),
        "the one rule decides, and its verdict is the job's output"
    );
    for output in ["verdict:", "tree:", "sha:", "id:"] {
        assert!(decide.contains(output), "the decision's output {output}");
    }
}

#[test]
fn the_decision_reads_the_tree_that_is_built() {
    let yml = workflow("pages.yml");
    let decide = code(&job(&yml, "decide"));
    let build = code(&job(&yml, "build"));
    assert!(
        decide.contains("ref: ${{ steps.ci.outputs.sha }}"),
        "the decision reads Cargo.toml of the commit CI ran"
    );
    assert!(
        build.contains("ref: ${{ needs.decide.outputs.sha }}"),
        "the build checks out that same commit"
    );
    assert!(
        build.contains("run-id: ${{ needs.decide.outputs.id }}"),
        "and takes its numbers from that commit's CI run"
    );
}

#[test]
fn a_run_by_hand_builds_mains_newest_green_commit_and_never_the_tag() {
    let yml = workflow("pages.yml");
    let decide = code(&job(&yml, "decide"));
    let find = step(&decide, "Find CI's run of the commit to deploy");
    assert!(
        find.contains("--workflow ci-full.yml --branch main"),
        "a run by hand takes CI full's newest passing run of main, so a docs fix that landed while a \
         deploy was held is deployed with the release"
    );
    assert!(find.contains("--event push --status success"), "{find}");
    assert!(
        !yml.contains("refs/tags") && !yml.contains("github.ref_name"),
        "nothing in pages.yml builds a tag"
    );
}

#[test]
fn a_run_by_hand_can_name_the_release_it_must_deploy() {
    let yml = workflow("pages.yml");
    assert_eq!(
        events(&yml),
        ["workflow_run", "workflow_dispatch"],
        "after CI on main, and by hand"
    );
    let on = &yml[..yml.find("\njobs:").expect("jobs")];
    assert!(on.contains("expect:"), "the input expect");
    let decide = code(&job(&yml, "decide"));
    assert!(
        decide.contains("EXPECT: ${{ inputs.expect }}"),
        "the input reaches the script through the environment"
    );
}

#[test]
fn the_site_holds_the_version_it_names_in_a_static_file() {
    let yml = workflow("pages.yml");
    let build = code(&job(&yml, "build"));
    let write = step(&build, "Record the release the site names");
    assert!(
        write.contains("website/public/advertised-release.txt"),
        "a file beside the pages, read by the release workflow and the daily check"
    );
    assert!(
        write.contains("TREE: ${{ needs.decide.outputs.tree }}"),
        "the version the decision deployed"
    );
    assert!(
        write
            .contains("grep -qF \"/releases/tag/v$TREE\\\">v$TREE</a>\" website/public/index.html"),
        "the page's footer names that same version, or nothing is uploaded"
    );
    let built = build.find("- name: Build site").expect("the build step");
    let written = build
        .find("- name: Record the release the site names")
        .expect("the step");
    let uploaded = build.find("upload-pages-artifact").expect("the upload");
    assert!(
        built < written && written < uploaded,
        "after zola build, which empties website/public, and before the upload"
    );
}

#[test]
fn the_release_deploys_the_site_only_after_it_is_published() {
    let yml = release_yml();
    for earlier in ["publish", "crates-io"] {
        assert!(
            needs(&yml, "site").contains(&earlier.to_owned()),
            "the site job needs {earlier}"
        );
    }
    let site = code(&job(&yml, "site"));
    for condition in [
        "github.ref_type == 'tag'",
        "needs.publish.result == 'success'",
        "needs.crates-io.result == 'success'",
    ] {
        assert!(site.contains(condition), "{condition}");
    }
    assert!(
        site.contains("actions: write"),
        "dispatching a workflow needs it"
    );
    assert!(
        !site.contains("contents: write"),
        "the job changes nothing in the repository"
    );
}

#[test]
fn the_release_deploys_main_and_waits_for_that_run() {
    let site = code(&job(&release_yml(), "site"));
    assert!(
        site.contains(
            "gh workflow run pages.yml --repo \"$GITHUB_REPOSITORY\" --ref main -f expect=\"$VERSION\""
        ),
        "the deploy builds main, not the tag, and must deploy this version"
    );
    assert!(
        site.contains("--event workflow_dispatch --created \">=$since\""),
        "the run it waits for is the one it started"
    );
    assert!(
        site.contains("gh run watch \"$run\" --repo \"$GITHUB_REPOSITORY\" --exit-status"),
        "a failed deploy fails the release run"
    );
}

#[test]
fn the_release_checks_the_live_static_file_and_a_challenge_is_no_pass() {
    let site = code(&job(&release_yml(), "site"));
    assert!(
        site.contains(
            "python3 -I scripts/advertised_release.py live --url \
             https://vcon-server.com/advertised-release.txt --expect \"$VERSION\""
        ),
        "the static file, read by the script whose verdict counts only a match as a pass"
    );
    assert!(
        !site.contains("|| true") && !site.contains("continue-on-error"),
        "a read that is not verified fails the job"
    );
}

#[test]
fn the_daily_check_reads_main_with_its_history_and_the_static_file() {
    let yml = workflow("site-release.yml");
    assert_eq!(
        events(&yml),
        ["schedule", "workflow_dispatch"],
        "daily, and by hand"
    );
    let check = code(&job(&yml, "site-release"));
    assert!(check.contains("ref: main"), "main's Cargo.toml");
    assert!(
        check.contains("fetch-depth: 0"),
        "git tells since when main's version has had no release"
    );
    assert!(
        check.contains("python3 -I scripts/advertised_release.py daily"),
        "the script"
    );
    assert!(
        check.contains("--url https://vcon-server.com/advertised-release.txt"),
        "a static file, which the network in front of the site answers to a runner"
    );
}

#[test]
fn the_site_url_is_the_sites_base_url() {
    let config = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../website/config.toml"),
    )
    .expect("the site's config");
    assert!(
        config
            .lines()
            .any(|line| line == "base_url = \"https://vcon-server.com\""),
        "the address the workflows read the file from"
    );
}
