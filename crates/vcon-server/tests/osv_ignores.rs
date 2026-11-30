//! osv-scanner.toml, the advisories the OSV job lets through: each one
//! named here, with its reason, ending within 90 days so it is reviewed;
//! a copy of the file, byte for byte, beside every lockfile the scanner
//! reads; the workflow reads those copies as Scorecard does; and the
//! reason's claim that no crate of this repository depends on chrono
//! itself still holds.
//!
//! Why a copy beside each lockfile: osv-scanner reads `osv-scanner.toml`
//! only from the directory of the lockfile it scans, never from a parent
//! (internal/config/manager.go, normalizeConfigLoadPath, v2.5.1). Scorecard's
//! Vulnerabilities check (v5.6.0, clients/osv.go) scans the repository with
//! that library and no `--config`, so a root-only file left fuzz/Cargo.lock's
//! chrono reported (code-scanning alert 61) while the OSV job, which passed
//! `--config`, was green.

use std::path::{Path, PathBuf};

/// The advisories the configuration may ignore, each with words its reason
/// must hold. Adding one is a decision: it is made here, in review.
const ALLOWED: &[(&str, &[&str])] = &[(CHRONO_ADVISORY, &["unmaintained", "no direct chrono use"])];

/// RUSTSEC-2026-0543: chrono is unmaintained. The owner's decision of
/// 2026-11-17 is to ignore this advisory only, and to take chrono out of
/// every path that can drop it.
const CHRONO_ADVISORY: &str = "RUSTSEC-2026-0543";

/// The crates of the lockfiles that may depend on chrono, and must: each
/// requires it non-optionally in its newest release. The ignore's reason
/// names each of them. rmcp left this list with 3.12.0, whose `chrono`
/// feature this build does not turn on.
const CHRONO_VIA: &[&str] = &["parquet"];

/// The words the reason of the ignore `id` must hold.
fn reason_words(id: &str) -> Vec<&'static str> {
    let mut words: Vec<&'static str> = ALLOWED
        .iter()
        .filter(|(a, _)| *a == id)
        .flat_map(|(_, w)| w.iter().copied())
        .collect();
    if id == CHRONO_ADVISORY {
        words.extend(CHRONO_VIA.iter().copied());
    }
    words
}

/// The packages of the Cargo.lock `text` that depend on chrono.
fn chrono_dependents(text: &str) -> Result<std::collections::BTreeSet<String>, String> {
    let doc: toml::Table = text.parse().map_err(|e| format!("not TOML: {e}"))?;
    let mut out = std::collections::BTreeSet::new();
    let Some(packages) = doc.get("package") else {
        return Ok(out);
    };
    let packages = packages
        .as_array()
        .ok_or_else(|| "package is not a list of tables".to_owned())?;
    for package in packages {
        let name = package
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or("");
        let Some(deps) = package.get("dependencies") else {
            continue;
        };
        let deps = deps
            .as_array()
            .ok_or_else(|| format!("{name}: dependencies is not a list"))?;
        // An entry is "name", "name version" or "name version (source)".
        let brings = deps
            .iter()
            .filter_map(toml::Value::as_str)
            .any(|d| d.split(' ').next() == Some("chrono"));
        if brings {
            out.insert(name.to_owned());
        }
    }
    Ok(out)
}

/// What is wrong with the chrono `dependents` of one lockfile, given the
/// crates `allowed` to bring it, and whether that lockfile `must` hold each
/// of them (the root Cargo.lock does; another lockfile may hold fewer).
fn via_problems(
    dependents: &std::collections::BTreeSet<String>,
    allowed: &[&str],
    must: bool,
) -> Vec<String> {
    let mut out: Vec<String> = dependents
        .iter()
        .filter(|d| !allowed.contains(&d.as_str()))
        .map(|d| format!("{d} depends on chrono and is not in CHRONO_VIA"))
        .collect();
    if must {
        for a in allowed.iter().filter(|a| !dependents.contains(**a)) {
            out.push(format!(
                "{a} no longer depends on chrono: take it out of CHRONO_VIA and the reason"
            ));
        }
    }
    out
}

/// The longest an ignore may run from today.
const MOST_DAYS: i64 = 90;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// What is wrong with the configuration `text` on `today`.
fn problems(text: &str, today: time::Date) -> Vec<String> {
    let doc: toml::Table = match text.parse() {
        Ok(doc) => doc,
        Err(e) => return vec![format!("not TOML: {e}")],
    };
    let mut out = Vec::new();
    for key in doc.keys().filter(|k| *k != "IgnoredVulns") {
        out.push(format!("{key}: only IgnoredVulns is allowed"));
    }
    let Some(entries) = doc.get("IgnoredVulns") else {
        return out;
    };
    let Some(entries) = entries.as_array() else {
        out.push("IgnoredVulns is not a list of tables".to_owned());
        return out;
    };
    let mut seen = Vec::new();
    for entry in entries {
        let id = entry.get("id").and_then(toml::Value::as_str).unwrap_or("");
        if seen.contains(&id) {
            out.push(format!("{id} is ignored twice"));
        }
        seen.push(id);
        if !ALLOWED.iter().any(|(a, _)| *a == id) {
            out.push(format!("{id:?} is not an allowed advisory"));
            continue;
        }
        let reason = entry
            .get("reason")
            .and_then(toml::Value::as_str)
            .unwrap_or("");
        for word in reason_words(id) {
            if !reason.contains(word) {
                out.push(format!("{id}: the reason does not say {word:?}"));
            }
        }
        match entry
            .get("ignoreUntil")
            .and_then(toml::Value::as_datetime)
            .and_then(|d| d.date)
        {
            None => out.push(format!("{id}: no ignoreUntil date")),
            Some(d) => {
                let until = time::Month::try_from(d.month)
                    .ok()
                    .and_then(|m| time::Date::from_calendar_date(i32::from(d.year), m, d.day).ok());
                match until {
                    None => out.push(format!("{id}: ignoreUntil is not a date")),
                    Some(until) if (until - today).whole_days() > MOST_DAYS => out.push(format!(
                        "{id}: ignoreUntil {until} is more than {MOST_DAYS} days from {today}"
                    )),
                    Some(_) => {}
                }
            }
        }
    }
    out
}

/// Whether the manifest `text` names chrono as a dependency of its own.
fn depends_on_chrono(text: &str) -> bool {
    let Ok(doc) = text.parse::<toml::Table>() else {
        return false;
    };
    let tables = ["dependencies", "dev-dependencies", "build-dependencies"];
    let names = |within: &toml::Table| {
        tables.iter().any(|t| {
            within
                .get(*t)
                .and_then(toml::Value::as_table)
                .is_some_and(|deps| deps.contains_key("chrono"))
        })
    };
    // `[target.'cfg(...)'.dependencies]` holds a dependency for one target.
    let for_a_target = doc
        .get("target")
        .and_then(toml::Value::as_table)
        .is_some_and(|targets| {
            targets
                .values()
                .filter_map(toml::Value::as_table)
                .any(names)
        });
    let direct = names(&doc) || for_a_target;
    let workspace = doc
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table)
        .is_some_and(|deps| deps.contains_key("chrono"));
    direct || workspace
}

/// The configuration's name, which osv-scanner looks for beside a lockfile.
const CONFIG: &str = "osv-scanner.toml";

/// Whether osv-scanner reads the file at `path` as a lockfile. The names
/// of its extractors for the ecosystems a repository like this one can
/// hold; the seven this repository has were read from a run of
/// osv-scanner 2.7.0's `Scanned ... file` lines.
fn is_lockfile(path: &str) -> bool {
    const NAMES: &[&str] = &[
        "Cargo.lock",
        "package-lock.json",
        "npm-shrinkwrap.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "go.mod",
        "poetry.lock",
        "uv.lock",
        "Pipfile.lock",
        "Gemfile.lock",
    ];
    let name = path.rsplit('/').next().unwrap_or(path);
    NAMES.contains(&name) || (name.ends_with(".txt") && name.contains("requirements"))
}

/// The directory of a tracked `path`, "" for the root.
fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// What is wrong with the copies of the root configuration `root_text`,
/// given the `tracked` files (as `git ls-files` lists them) and `read`,
/// which gives a tracked file's text.
fn copy_problems(
    tracked: &[&str],
    root_text: &str,
    read: &dyn Fn(&str) -> Option<String>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut lockfile_dirs = Vec::new();
    for path in tracked.iter().filter(|p| is_lockfile(p)) {
        let dir = directory(path);
        if dir.is_empty() || lockfile_dirs.contains(&dir) {
            continue;
        }
        lockfile_dirs.push(dir);
        let copy = format!("{dir}/{CONFIG}");
        if !tracked.contains(&copy.as_str()) {
            out.push(format!("{dir}: no {CONFIG} beside {path}"));
            continue;
        }
        match read(&copy) {
            None => out.push(format!("{copy} cannot be read")),
            Some(text) if text != root_text => {
                out.push(format!("{copy} differs from the root's {CONFIG}"));
            }
            Some(_) => {}
        }
    }
    for path in tracked {
        let dir = directory(path);
        let is_copy = path.rsplit('/').next() == Some(CONFIG) && !dir.is_empty();
        if is_copy && !lockfile_dirs.contains(&dir) {
            out.push(format!("{path}: no lockfile beside it"));
        }
    }
    out
}

/// What is wrong with the OSV workflow `text`: it must scan every lockfile
/// and read the configuration beside each, as Scorecard does.
fn workflow_problems(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with("--config") {
            out.push(format!(
                "`{line}`: Scorecard reads the copy beside each lockfile; so must the OSV job"
            ));
        }
    }
    if !text.lines().any(|l| l.trim() == "--recursive") {
        out.push(
            "no `--recursive`: the scan must read every lockfile, as Scorecard's does".to_owned(),
        );
    }
    out
}

/// Directories a walk does not enter, as scripts/tree_files.py's
/// WALK_SKIPS: git's own files, build output and installed packages.
const WALK_SKIPS: &[&str] = &[".git", "target", "node_modules"];

/// Every file under `root`, sorted, named as git names a tracked file.
fn walked(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, name: &str, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("a directory of the tree") {
            let entry = entry.expect("an entry");
            let file = entry.file_name().into_string().expect("UTF-8 names");
            let path = if name.is_empty() {
                file.clone()
            } else {
                format!("{name}/{file}")
            };
            // A symlink is one entry, as git tracks it: never entered.
            if entry.file_type().expect("its type").is_dir() {
                if !WALK_SKIPS.contains(&file.as_str()) {
                    walk(&entry.path(), &path, out);
                }
            } else {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, "", &mut out);
    out.sort();
    out
}

/// The files of the tree at `root`: in a checkout, the ones `git` lists;
/// in the commit hook's copy of the staged files, which is no repository,
/// every file under it, which are exactly the staged files. A checkout has
/// `.git` at its root: a directory, or in a worktree a file.
fn listed(root: &Path, git: &dyn Fn() -> Vec<String>) -> Vec<String> {
    if root.join(".git").exists() {
        git()
    } else {
        walked(root)
    }
}

fn tracked_files() -> Vec<String> {
    listed(&root(), &git_ls_files)
}

fn git_ls_files() -> Vec<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root())
        .args(["ls-files", "-z"])
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git ls-files: {:?}", out.status);
    String::from_utf8(out.stdout)
        .expect("tracked paths are UTF-8")
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

fn today() -> time::Date {
    time::OffsetDateTime::now_utc().date()
}

const GOOD: &str = "[[IgnoredVulns]]\nid = \"RUSTSEC-2026-0543\"\nignoreUntil = 2027-02-15\nreason = \
                    \"unmaintained; required by rmcp and parquet; no direct chrono use\"\n";

fn on(y: i32, m: time::Month, d: u8) -> time::Date {
    time::Date::from_calendar_date(y, m, d).expect("a date")
}

// Success.

#[test]
fn the_repositorys_configuration_passes() {
    let text = std::fs::read_to_string(root().join("osv-scanner.toml")).expect("osv-scanner.toml");
    assert_eq!(
        problems(&text, today()),
        Vec::<String>::new(),
        "osv-scanner.toml"
    );
}

#[test]
fn the_workflow_reads_the_configuration_beside_each_lockfile_as_scorecard_does() {
    let text = std::fs::read_to_string(root().join(".github/workflows/osv-scanner.yml"))
        .expect("the workflow");
    assert_eq!(
        workflow_problems(&text),
        Vec::<String>::new(),
        "osv-scanner.yml"
    );
}

#[test]
fn every_lockfile_has_the_root_configuration_beside_it() {
    let tracked = tracked_files();
    let tracked: Vec<&str> = tracked.iter().map(String::as_str).collect();
    let root_text = std::fs::read_to_string(root().join(CONFIG)).expect("osv-scanner.toml");
    let read = |path: &str| std::fs::read_to_string(root().join(path)).ok();
    assert_eq!(
        copy_problems(&tracked, &root_text, &read),
        Vec::<String>::new(),
        "Scorecard reads only the copy beside each lockfile"
    );
}

#[test]
fn the_repository_has_lockfiles_outside_the_root() {
    // Without them the copy rule above would hold nothing.
    let tracked = tracked_files();
    let outside = tracked
        .iter()
        .filter(|p| is_lockfile(p) && !directory(p).is_empty())
        .count();
    assert!(outside >= 6, "fuzz, three npm, go, scripts: {outside}");
}

#[test]
fn copies_beside_each_lockfile_pass() {
    let tracked = [
        "Cargo.lock",
        CONFIG,
        "fuzz/Cargo.lock",
        "fuzz/osv-scanner.toml",
        "clients/go/go.mod",
        "clients/go/osv-scanner.toml",
    ];
    let read = |_: &str| Some(GOOD.to_owned());
    assert_eq!(
        copy_problems(&tracked, GOOD, &read),
        Vec::<String>::new(),
        "every copy is the root's"
    );
}

#[test]
fn a_root_lockfile_alone_needs_no_copy() {
    let read = |_: &str| None;
    assert_eq!(
        copy_problems(&["Cargo.lock", CONFIG, "README.md"], GOOD, &read),
        Vec::<String>::new(),
        "the root file is the one beside it"
    );
}

#[test]
fn two_lockfiles_in_one_directory_share_one_copy() {
    let tracked = [
        "site/package-lock.json",
        "site/requirements.txt",
        "site/osv-scanner.toml",
    ];
    let read = |_: &str| Some(GOOD.to_owned());
    assert_eq!(
        copy_problems(&tracked, GOOD, &read),
        Vec::<String>::new(),
        "one copy per directory"
    );
}

#[test]
fn the_lockfiles_osv_scanner_read_here_are_lockfiles() {
    for path in [
        "Cargo.lock",
        "fuzz/Cargo.lock",
        "site-tests/package-lock.json",
        "clients/go/go.mod",
        "scripts/icons-requirements.txt",
        "requirements.txt",
    ] {
        assert!(is_lockfile(path), "{path}");
    }
}

#[test]
fn other_lockfile_names_of_the_scanner_are_lockfiles() {
    for path in [
        "a/yarn.lock",
        "a/pnpm-lock.yaml",
        "a/npm-shrinkwrap.json",
        "a/poetry.lock",
        "a/uv.lock",
        "a/Pipfile.lock",
        "a/Gemfile.lock",
    ] {
        assert!(is_lockfile(path), "{path}");
    }
}

#[test]
fn a_workflow_that_scans_every_lockfile_without_an_override_passes() {
    let text = "          scan-args: |-\n            --format=sarif\n            --recursive\n            ./\n";
    assert_eq!(workflow_problems(text), Vec::<String>::new(), "no --config");
}

#[test]
fn a_comment_that_names_the_option_is_not_the_option() {
    let text = "      # Not --config: Scorecard has none.\n            --recursive\n";
    assert_eq!(workflow_problems(text), Vec::<String>::new(), "a comment");
}

#[test]
fn no_crate_of_this_repository_depends_on_chrono_itself() {
    let mut manifests = vec![root().join("Cargo.toml"), root().join("fuzz/Cargo.toml")];
    for entry in std::fs::read_dir(root().join("crates")).expect("the crates") {
        manifests.push(entry.expect("an entry").path().join("Cargo.toml"));
    }
    for manifest in manifests {
        let text = std::fs::read_to_string(&manifest).expect("a manifest");
        assert!(
            !depends_on_chrono(&text),
            "{}: the ignore's reason says no direct chrono use",
            manifest.display()
        );
    }
}

#[test]
fn a_good_entry_has_no_problem() {
    assert!(
        problems(GOOD, on(2026, time::Month::November, 17)).is_empty(),
        "good"
    );
}

#[test]
fn a_configuration_with_no_ignore_has_no_problem() {
    assert!(problems("", today()).is_empty(), "nothing ignored");
}

// Failure.

#[test]
fn another_advisory_is_refused() {
    let text = GOOD.replace("RUSTSEC-2026-0543", "RUSTSEC-2026-0001");
    assert_eq!(
        problems(&text, on(2026, time::Month::November, 17)),
        ["\"RUSTSEC-2026-0001\" is not an allowed advisory"],
        "only an allowed id"
    );
}

#[test]
fn an_ignore_without_a_date_is_refused() {
    let text = GOOD.replace("ignoreUntil = 2027-02-15\n", "");
    assert_eq!(
        problems(&text, today()),
        ["RUSTSEC-2026-0543: no ignoreUntil date"],
        "it must end"
    );
}

#[test]
fn an_ignore_longer_than_90_days_is_refused() {
    let found = problems(GOOD, on(2026, time::Month::November, 16));
    assert_eq!(found.len(), 1, "91 days: {found:?}");
    assert!(found[0].contains("more than 90 days"), "{found:?}");
}

#[test]
fn a_reason_missing_a_word_is_refused() {
    let text = GOOD
        .replace("unmaintained", "old")
        .replace("rmcp and parquet", "dependencies");
    assert_eq!(
        problems(&text, on(2026, time::Month::November, 17)),
        [
            "RUSTSEC-2026-0543: the reason does not say \"unmaintained\"",
            "RUSTSEC-2026-0543: the reason does not say \"parquet\""
        ],
        "each missing word named"
    );
}

#[test]
fn another_table_is_refused() {
    let text = format!("{GOOD}\n[[PackageOverrides]]\nname = \"chrono\"\nignore = true\n");
    assert_eq!(
        problems(&text, on(2026, time::Month::November, 17)),
        ["PackageOverrides: only IgnoredVulns is allowed"],
        "a package ignore would hide every advisory of it"
    );
}

#[test]
fn an_advisory_ignored_twice_is_refused() {
    let text = format!("{GOOD}{GOOD}");
    assert_eq!(
        problems(&text, on(2026, time::Month::November, 17)),
        ["RUSTSEC-2026-0543 is ignored twice"],
        "once"
    );
}

#[test]
fn a_direct_chrono_dependency_is_found() {
    assert!(
        depends_on_chrono("[dependencies]\nchrono = \"0.4\"\n"),
        "dependencies"
    );
    assert!(
        depends_on_chrono("[dev-dependencies]\nchrono = \"0.4\"\n"),
        "dev-dependencies"
    );
    assert!(
        depends_on_chrono("[workspace.dependencies]\nchrono = \"0.4\"\n"),
        "the workspace's"
    );
}

#[test]
fn a_lockfile_without_a_copy_beside_it_is_refused() {
    let read = |_: &str| Some(GOOD.to_owned());
    assert_eq!(
        copy_problems(&["Cargo.lock", CONFIG, "fuzz/Cargo.lock"], GOOD, &read),
        ["fuzz: no osv-scanner.toml beside fuzz/Cargo.lock"],
        "the case of alert 61"
    );
}

#[test]
fn each_directory_without_a_copy_is_named_once() {
    let tracked = [
        "fuzz/Cargo.lock",
        "web/package-lock.json",
        "web/requirements.txt",
    ];
    let read = |_: &str| None;
    assert_eq!(
        copy_problems(&tracked, GOOD, &read),
        [
            "fuzz: no osv-scanner.toml beside fuzz/Cargo.lock",
            "web: no osv-scanner.toml beside web/package-lock.json"
        ],
        "by its first lockfile"
    );
}

#[test]
fn a_copy_that_differs_from_the_root_is_refused() {
    let tracked = ["fuzz/Cargo.lock", "fuzz/osv-scanner.toml"];
    let read = |_: &str| Some(GOOD.replace("2027-02-15", "2027-02-14"));
    assert_eq!(
        copy_problems(&tracked, GOOD, &read),
        ["fuzz/osv-scanner.toml differs from the root's osv-scanner.toml"],
        "byte for byte"
    );
}

#[test]
fn a_copy_on_disk_that_git_does_not_track_is_refused() {
    // A clone, as Scorecard's, has only what is tracked.
    let read = |_: &str| Some(GOOD.to_owned());
    assert_eq!(
        copy_problems(&["fuzz/Cargo.lock"], GOOD, &read),
        ["fuzz: no osv-scanner.toml beside fuzz/Cargo.lock"],
        "tracked, not on disk"
    );
}

#[test]
fn a_tracked_copy_that_cannot_be_read_is_refused() {
    let tracked = ["fuzz/Cargo.lock", "fuzz/osv-scanner.toml"];
    let read = |_: &str| None;
    assert_eq!(
        copy_problems(&tracked, GOOD, &read),
        ["fuzz/osv-scanner.toml cannot be read"],
        "named, not skipped"
    );
}

#[test]
fn a_copy_where_no_lockfile_is_is_refused() {
    let read = |_: &str| Some(GOOD.to_owned());
    assert_eq!(
        copy_problems(
            &["Cargo.lock", CONFIG, "docs/osv-scanner.toml"],
            GOOD,
            &read
        ),
        ["docs/osv-scanner.toml: no lockfile beside it"],
        "a left-over copy"
    );
}

#[test]
fn a_workflow_that_overrides_the_configuration_is_refused() {
    let text = "            --config=osv-scanner.toml\n            --recursive\n";
    assert_eq!(
        workflow_problems(text),
        [
            "`--config=osv-scanner.toml`: Scorecard reads the copy beside each lockfile; so must the OSV job"
        ],
        "the job would be green while Scorecard reports"
    );
}

#[test]
fn a_workflow_that_does_not_recurse_is_refused() {
    assert_eq!(
        workflow_problems("            --format=sarif\n            ./\n"),
        ["no `--recursive`: the scan must read every lockfile, as Scorecard's does"],
        "every lockfile"
    );
}

#[test]
fn a_file_that_is_not_toml_is_refused() {
    let found = problems("[[IgnoredVulns", today());
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("not TOML"), "{found:?}");
}

// Edge.

#[test]
fn an_ignore_of_exactly_90_days_passes() {
    assert!(
        problems(GOOD, on(2026, time::Month::November, 17)).is_empty(),
        "2026-11-17 to 2027-02-15 is 90 days"
    );
}

#[test]
fn an_ignore_already_past_its_date_passes_the_file_check() {
    // osv-scanner stops ignoring it on that date, so the job fails again.
    assert!(
        problems(GOOD, on(2027, time::Month::March, 1)).is_empty(),
        "past dates are the scanner's"
    );
}

#[test]
fn a_chrono_named_only_in_a_feature_is_not_a_dependency() {
    assert!(
        !depends_on_chrono("[features]\nchrono = []\n"),
        "a feature name"
    );
}

#[test]
fn a_copy_that_differs_only_in_its_last_newline_is_refused() {
    let tracked = ["fuzz/Cargo.lock", "fuzz/osv-scanner.toml"];
    let read = |_: &str| Some(GOOD.trim_end().to_owned());
    assert_eq!(
        copy_problems(&tracked, GOOD, &read),
        ["fuzz/osv-scanner.toml differs from the root's osv-scanner.toml"],
        "byte for byte, so the copies cannot drift"
    );
}

#[test]
fn a_deep_directory_needs_its_own_copy() {
    let read = |_: &str| Some(GOOD.to_owned());
    assert_eq!(
        copy_problems(&["a/b/c/Cargo.lock", "a/osv-scanner.toml"], GOOD, &read),
        [
            "a/b/c: no osv-scanner.toml beside a/b/c/Cargo.lock",
            "a/osv-scanner.toml: no lockfile beside it"
        ],
        "a parent's copy is not read"
    );
}

#[test]
fn names_that_only_look_like_lockfiles_are_not_lockfiles() {
    for path in [
        "Cargo.toml",
        "fuzz/Cargo.lock.orig",
        "package.json",
        "go.sum",
        "requirements.in",
        "docs/requirements.md",
        "notCargo.lock",
    ] {
        assert!(!is_lockfile(path), "{path}");
    }
}

#[test]
fn the_root_directory_is_the_empty_path() {
    assert_eq!(directory("Cargo.lock"), "", "the root");
    assert_eq!(directory("a/b/go.mod"), "a/b", "a nested one");
}

#[test]
fn an_empty_tree_has_no_problem() {
    let read = |_: &str| None;
    assert!(
        copy_problems(&[], GOOD, &read).is_empty(),
        "nothing tracked"
    );
}

#[test]
fn a_date_and_time_counts_by_its_date() {
    let text = GOOD.replace("2027-02-15", "2027-02-15T23:59:59Z");
    assert!(
        problems(&text, on(2026, time::Month::November, 17)).is_empty(),
        "the date part"
    );
}

// The commit hook runs these tests in a copy of the staged files
// (`git checkout-index`), which is no repository; run by hand, as the
// gates are, `git ls-files` there exits 128 and two tests above failed on
// 2026-11-17. Under `git commit` the hook inherits GIT_DIR, which hid it.

/// A tree under a new temporary directory, with `files` (paths with `/`)
/// written empty.
fn tree(files: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    for file in files {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("its directory");
        std::fs::write(&path, "").expect("the file");
    }
    dir
}

fn no_git() -> Vec<String> {
    panic!("a copy that is no repository must not ask git")
}

#[test]
fn a_copy_lists_every_file_under_it() {
    let dir = tree(&["Cargo.lock", "fuzz/Cargo.lock", "fuzz/osv-scanner.toml"]);
    assert_eq!(
        listed(dir.path(), &no_git),
        ["Cargo.lock", "fuzz/Cargo.lock", "fuzz/osv-scanner.toml"],
        "the staged files, as git names them"
    );
}

#[test]
fn a_walk_is_sorted() {
    let dir = tree(&["b", "a/z", "a/b", "c/a"]);
    assert_eq!(
        walked(dir.path()),
        ["a/b", "a/z", "b", "c/a"],
        "sorted by path"
    );
}

#[test]
fn a_walk_names_nested_paths_with_slashes_from_the_root() {
    let dir = tree(&["clients/go/go.mod"]);
    assert_eq!(
        walked(dir.path()),
        ["clients/go/go.mod"],
        "relative, with `/`, no leading ./"
    );
}

#[test]
fn a_walk_skips_git_target_and_node_modules() {
    let dir = tree(&[
        ".git/HEAD",
        "target/debug/x",
        "node_modules/a/package-lock.json",
        "site-tests/node_modules/b/package-lock.json",
        "site-tests/package-lock.json",
    ]);
    assert_eq!(
        walked(dir.path()),
        ["site-tests/package-lock.json"],
        "at any depth, as scripts/tree_files.py's WALK_SKIPS"
    );
}

#[test]
fn a_file_named_like_a_skipped_directory_is_listed() {
    let dir = tree(&["target", "docs/node_modules"]);
    assert_eq!(
        walked(dir.path()),
        ["docs/node_modules", "target"],
        "only directories are skipped"
    );
}

#[test]
fn an_empty_copy_lists_nothing() {
    let dir = tree(&[]);
    assert!(listed(dir.path(), &no_git).is_empty(), "no file staged");
}

#[test]
fn a_checkout_lists_what_git_tracks() {
    let dir = tree(&[".git/HEAD", "Cargo.lock", "untracked.txt"]);
    let git = || vec!["Cargo.lock".to_owned()];
    assert_eq!(
        listed(dir.path(), &git),
        ["Cargo.lock"],
        "git's list, not the files on disk"
    );
}

#[test]
fn a_worktree_checkout_lists_what_git_tracks() {
    let dir = tree(&[".git", "Cargo.lock"]);
    let git = || vec!["Cargo.lock".to_owned(), "fuzz/Cargo.lock".to_owned()];
    assert_eq!(
        listed(dir.path(), &git),
        ["Cargo.lock", "fuzz/Cargo.lock"],
        "a worktree's .git is a file"
    );
}

#[test]
fn a_symlinked_directory_is_listed_and_not_entered() {
    let dir = tree(&["real/Cargo.lock"]);
    std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("link")).expect("a link");
    assert_eq!(
        walked(dir.path()),
        ["link", "real/Cargo.lock"],
        "git tracks a symlink as one entry"
    );
}

#[test]
fn the_copy_rule_holds_in_a_copy() {
    let dir = tree(&["Cargo.lock", "fuzz/Cargo.lock", "fuzz/osv-scanner.toml"]);
    std::fs::write(dir.path().join("fuzz/osv-scanner.toml"), GOOD).expect("the copy");
    let files = listed(dir.path(), &no_git);
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let read = |path: &str| std::fs::read_to_string(dir.path().join(path)).ok();
    assert!(
        copy_problems(&files, GOOD, &read).is_empty(),
        "the copy beside fuzz/Cargo.lock is found"
    );
}

#[test]
fn a_missing_copy_is_found_in_a_copy() {
    let dir = tree(&["Cargo.lock", "fuzz/Cargo.lock"]);
    let files = listed(dir.path(), &no_git);
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let read = |path: &str| std::fs::read_to_string(dir.path().join(path)).ok();
    assert_eq!(
        copy_problems(&files, GOOD, &read),
        ["fuzz: no osv-scanner.toml beside fuzz/Cargo.lock"],
        "the rule still refuses in the hook's copy"
    );
}

#[test]
fn this_tree_is_listed_either_way() {
    let files = tracked_files();
    assert!(
        files.iter().any(|f| f == "fuzz/Cargo.lock"),
        "a checkout or the hook's copy holds fuzz/Cargo.lock: {} files",
        files.len()
    );
}

// Chrono's paths into the lockfiles: only the crates of CHRONO_VIA bring
// it, each of them still does, and the ignore's reason names each.

fn set(names: &[&str]) -> std::collections::BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

/// A Cargo.lock whose `packages` are (name, dependencies) pairs.
fn lock(packages: &[(&str, &[&str])]) -> String {
    let mut text = String::from("version = 4\n");
    for (name, deps) in packages {
        text.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\n"
        ));
        if !deps.is_empty() {
            let list: Vec<String> = deps.iter().map(|d| format!(" \"{d}\",")).collect();
            text.push_str(&format!("dependencies = [\n{}\n]\n", list.join("\n")));
        }
    }
    text
}

fn read_lock(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).expect("a lockfile")
}

#[test]
fn chrono_reaches_the_root_lockfile_only_through_the_allowed_crates() {
    let found = chrono_dependents(&read_lock("Cargo.lock")).expect("Cargo.lock parses");
    assert_eq!(
        via_problems(&found, CHRONO_VIA, true),
        Vec::<String>::new(),
        "Cargo.lock: chrono comes in through {found:?}"
    );
}

#[test]
fn chrono_reaches_the_fuzz_lockfile_only_through_the_allowed_crates() {
    let found = chrono_dependents(&read_lock("fuzz/Cargo.lock")).expect("fuzz/Cargo.lock parses");
    assert_eq!(
        via_problems(&found, CHRONO_VIA, false),
        Vec::<String>::new(),
        "fuzz/Cargo.lock: chrono comes in through {found:?}"
    );
}

#[test]
fn the_root_lockfile_still_holds_chrono() {
    let found = chrono_dependents(&read_lock("Cargo.lock")).expect("Cargo.lock parses");
    assert!(
        !found.is_empty(),
        "no package of Cargo.lock depends on chrono: the ignore of {CHRONO_ADVISORY} can go"
    );
}

#[test]
fn the_reason_names_every_crate_that_brings_chrono() {
    let text = std::fs::read_to_string(root().join("osv-scanner.toml")).expect("osv-scanner.toml");
    let doc: toml::Table = text.parse().expect("TOML");
    let reason = doc["IgnoredVulns"]
        .as_array()
        .and_then(|a| {
            a.iter()
                .find(|e| e.get("id").and_then(toml::Value::as_str) == Some(CHRONO_ADVISORY))
        })
        .and_then(|e| e.get("reason"))
        .and_then(toml::Value::as_str)
        .expect("the chrono ignore has a reason");
    for via in CHRONO_VIA {
        assert!(
            reason.contains(via),
            "the reason does not name {via}: {reason}"
        );
    }
}

#[test]
fn a_bare_chrono_entry_makes_a_dependent() {
    let text = lock(&[("parquet", &["chrono"]), ("chrono", &[])]);
    assert_eq!(
        chrono_dependents(&text),
        Ok(set(&["parquet"])),
        "bare entry"
    );
}

#[test]
fn a_versioned_chrono_entry_makes_a_dependent() {
    let text = lock(&[("parquet", &["chrono 0.4.45"])]);
    assert_eq!(
        chrono_dependents(&text),
        Ok(set(&["parquet"])),
        "versioned entry"
    );
}

#[test]
fn a_sourced_chrono_entry_makes_a_dependent() {
    let text = lock(&[(
        "parquet",
        &["chrono 0.4.45 (registry+https://github.com/rust-lang/crates.io-index)"],
    )]);
    assert_eq!(
        chrono_dependents(&text),
        Ok(set(&["parquet"])),
        "sourced entry"
    );
}

#[test]
fn every_dependent_is_found() {
    let text = lock(&[
        ("parquet", &["arrow", "chrono"]),
        ("rmcp", &["chrono", "serde"]),
        ("schemars", &["chrono"]),
        ("serde", &[]),
    ]);
    assert_eq!(
        chrono_dependents(&text),
        Ok(set(&["parquet", "rmcp", "schemars"])),
        "three dependents"
    );
}

#[test]
fn the_allowed_dependents_alone_have_no_problem() {
    assert_eq!(
        via_problems(&set(&["parquet"]), &["parquet"], true),
        Vec::<String>::new(),
        "parquet only"
    );
}

#[test]
fn a_lockfile_that_may_hold_fewer_has_no_problem_without_them() {
    assert_eq!(
        via_problems(&set(&[]), &["parquet"], false),
        Vec::<String>::new(),
        "fuzz may lack parquet's chrono"
    );
}

#[test]
fn a_crate_outside_the_list_that_brings_chrono_is_refused() {
    assert_eq!(
        via_problems(&set(&["parquet", "rmcp"]), &["parquet"], true),
        ["rmcp depends on chrono and is not in CHRONO_VIA"],
        "rmcp"
    );
}

#[test]
fn each_crate_outside_the_list_is_named() {
    assert_eq!(
        via_problems(&set(&["parquet", "rmcp", "schemars"]), &["parquet"], true),
        [
            "rmcp depends on chrono and is not in CHRONO_VIA",
            "schemars depends on chrono and is not in CHRONO_VIA",
        ],
        "rmcp and schemars"
    );
}

#[test]
fn an_allowed_crate_that_no_longer_brings_chrono_is_refused() {
    assert_eq!(
        via_problems(&set(&["rmcp"]), &["parquet", "rmcp"], true),
        ["parquet no longer depends on chrono: take it out of CHRONO_VIA and the reason"],
        "parquet gone"
    );
}

#[test]
fn a_lockfile_that_is_not_toml_is_refused() {
    assert!(chrono_dependents("[[package]\nname =").is_err(), "not TOML");
}

#[test]
fn a_package_list_that_is_not_a_list_is_refused() {
    assert!(
        chrono_dependents("package = \"x\"\n").is_err(),
        "package is a string"
    );
}

#[test]
fn a_dependency_list_that_is_not_a_list_is_refused() {
    let text = "[[package]]\nname = \"parquet\"\ndependencies = \"chrono\"\n";
    assert!(chrono_dependents(text).is_err(), "dependencies is a string");
}

#[test]
fn a_reason_without_an_allowed_crate_is_refused() {
    let text = "[[IgnoredVulns]]\nid = \"RUSTSEC-2026-0543\"\nignoreUntil = 2027-02-15\nreason = \
                \"unmaintained; required by rmcp; no direct chrono use\"\n";
    assert_eq!(
        problems(text, on(2026, time::Month::November, 26)),
        ["RUSTSEC-2026-0543: the reason does not say \"parquet\""],
        "parquet missing from the reason"
    );
}

#[test]
fn a_chrono_dependency_for_one_target_is_found() {
    assert!(
        depends_on_chrono("[target.'cfg(unix)'.dependencies]\nchrono = \"0.4\"\n"),
        "a target table"
    );
    assert!(
        depends_on_chrono("[target.'cfg(unix)'.dev-dependencies]\nchrono = \"0.4\"\n"),
        "a target dev table"
    );
}

#[test]
fn a_crate_whose_name_starts_with_chrono_is_not_chrono() {
    let text = lock(&[("tz", &["chrono-tz 0.10.0"]), ("x", &["chronoutil"])]);
    assert_eq!(
        chrono_dependents(&text),
        Ok(set(&[])),
        "chrono-tz and chronoutil"
    );
}

#[test]
fn chrono_does_not_depend_on_itself() {
    let text = lock(&[("chrono", &["num-traits"]), ("num-traits", &[])]);
    assert_eq!(chrono_dependents(&text), Ok(set(&[])), "chrono alone");
}

#[test]
fn a_package_with_no_dependencies_is_no_dependent() {
    let text = lock(&[("parquet", &[]), ("chrono", &[])]);
    assert_eq!(
        chrono_dependents(&text),
        Ok(set(&[])),
        "no dependencies key"
    );
}

#[test]
fn a_lockfile_with_no_package_has_no_dependent() {
    assert_eq!(
        chrono_dependents("version = 4\n"),
        Ok(set(&[])),
        "no package"
    );
}

#[test]
fn two_versions_of_one_dependent_name_it_once() {
    let text = "[[package]]\nname = \"parquet\"\nversion = \"59.0.0\"\ndependencies = [\"chrono\"]\n\n\
                [[package]]\nname = \"parquet\"\nversion = \"60.2.0\"\ndependencies = [\"chrono\"]\n";
    assert_eq!(chrono_dependents(text), Ok(set(&["parquet"])), "one name");
}

#[test]
fn the_reason_words_hold_the_allowed_crates() {
    let words = reason_words(CHRONO_ADVISORY);
    for via in CHRONO_VIA {
        assert!(
            words.contains(via),
            "{via} is not a word the reason must hold: {words:?}"
        );
    }
    assert!(
        words.contains(&"unmaintained"),
        "the advisory's own words stay: {words:?}"
    );
}

#[test]
fn another_advisory_gets_no_chrono_words() {
    assert_eq!(
        reason_words("RUSTSEC-2000-0001"),
        Vec::<&str>::new(),
        "unknown id"
    );
}
