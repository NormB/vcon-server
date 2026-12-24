// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The site's status statements name this build's version, so a version
//! bump cannot leave them describing an older release.

use std::path::PathBuf;

fn page(path: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../website/content")
        .join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn the_status_page_names_this_release() {
    let version = env!("CARGO_PKG_VERSION");
    let text = page("docs/status.md");
    let says = format!("vcon-server {version} is released");
    assert!(text.contains(&says), "docs/status.md does not say: {says}");
}

#[test]
fn the_home_page_status_note_names_this_release() {
    let version = env!("CARGO_PKG_VERSION");
    let text = page("_index.md");
    let note = text
        .lines()
        .find(|l| l.starts_with("> **Status:"))
        .expect("a status note");
    let says = format!("> **Status: {version} released");
    assert!(note.starts_with(&says), "the note is: {note}");
}

/// Words that say a feature is built but not released yet, one phrase a
/// line; `#` starts a comment line. They are true only while the
/// changelog's `[Unreleased]` section has entries; the release that ships
/// those entries must turn each into released wording.
/// scripts/test_contract_job.py reads the same file.
const UNRELEASED_PHRASES: &str = include_str!("../../../.config/unreleased-phrases.txt");

/// The phrases of `UNRELEASED_PHRASES`, in the file's order.
fn phrase_list() -> Vec<&'static str> {
    UNRELEASED_PHRASES
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

#[test]
fn the_phrase_file_holds_the_seven_phrases() {
    assert_eq!(
        phrase_list(),
        [
            "in no release",
            "on `main` only",
            "on `main`,",
            "from `main`",
            "for the next release",
            "until the next release",
            "before the next release",
        ],
        "the phrases of .config/unreleased-phrases.txt, comments left out"
    );
}

/// The phrases of `UNRELEASED_PHRASES` that `text` holds, in any case and
/// with lines joined, since a phrase may break across lines of a paragraph.
fn unreleased_phrases(text: &str) -> Vec<&'static str> {
    let joined = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    phrase_list()
        .into_iter()
        .filter(|phrase| joined.contains(phrase))
        .collect()
}

/// Whether the changelog's `[Unreleased]` section lists any change.
fn has_unreleased_entries(changelog: &str) -> bool {
    changelog
        .split("\n## [")
        .find(|section| section.starts_with("Unreleased]"))
        .expect("the changelog has an [Unreleased] section")
        .lines()
        .any(|line| line.starts_with("- "))
}

/// The changelog's released sections: every `## [<version>]` section after
/// `[Unreleased]`, each with its heading.
fn released_sections(changelog: &str) -> Vec<&str> {
    changelog
        .split("\n## [")
        .skip(1)
        .filter(|section| !section.starts_with("Unreleased]"))
        .collect()
}

/// Every Markdown file under `dir`.
fn markdown_under(dir: &std::path::Path, found: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .path();
        if path.is_dir() {
            markdown_under(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "md") {
            found.push(path);
        }
    }
}

#[test]
fn the_unreleased_reader_finds_a_phrase_across_lines() {
    assert_eq!(
        unreleased_phrases("This is on `main` and in no\n  release yet."),
        ["in no release"],
        "a phrase broken across lines is found"
    );
    assert_eq!(
        unreleased_phrases("Parquet storage is on `main` only."),
        ["on `main` only"],
        "the main-only phrase is found"
    );
    assert_eq!(
        unreleased_phrases("On\n  `main`, the objects can go to a bucket. Build it from `main`."),
        ["on `main`,", "from `main`"],
        "a sentence that starts with the phrase, and a build from main, are found"
    );
    assert!(
        unreleased_phrases(
            "Released in 0.4.0. Fixes ship in the next release. Every commit on `main` is signed."
        )
        .is_empty(),
        "released wording, the security policy's promise and the signing rule are not reported"
    );
}

#[test]
fn the_changelog_reader_sees_only_the_unreleased_section() {
    let empty = "# Changelog\n\n## [Unreleased]\n\n## [0.4.0] - 2026-11-06\n\n### Added\n\n- A.\n";
    assert!(
        !has_unreleased_entries(empty),
        "an entry under a released version is not an unreleased one"
    );
    let open = "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- B.\n\n## [0.4.0] - 2026-11-06\n";
    assert!(
        has_unreleased_entries(open),
        "an entry under [Unreleased] counts"
    );
}

#[test]
fn the_released_sections_reader_skips_the_preamble_and_unreleased() {
    let changelog = "# Changelog\n\nOn `main` only.\n\n## [Unreleased]\n\n- On `main` only.\n\n\
                     ## [0.4.0] - 2026-11-06\n\n- A.\n\n## [0.3.0] - 2026-11-04\n\n- B.\n";
    let sections = released_sections(changelog);
    assert_eq!(sections.len(), 2, "two released sections: {sections:#?}");
    assert!(
        sections[0].starts_with("0.4.0] - 2026-11-06"),
        "{sections:#?}"
    );
    assert!(
        sections[1].starts_with("0.3.0] - 2026-11-04"),
        "{sections:#?}"
    );
    assert!(
        sections.iter().all(|s| unreleased_phrases(s).is_empty()),
        "the preamble and [Unreleased] are not part of a released section"
    );
}

/// A released section describes what a published release holds, so it can
/// never call one of its own entries unreleased, whatever `[Unreleased]`
/// holds. Found after 0.4.0: its Parquet-storage entry still ended "On
/// `main` only.", and the page test above reads pages, not the changelog.
#[test]
fn no_released_changelog_section_calls_an_entry_unreleased() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let changelog = std::fs::read_to_string(root.join("CHANGELOG.md")).expect("read CHANGELOG.md");
    let sections = released_sections(&changelog);
    assert!(
        sections
            .iter()
            .any(|s| s.starts_with(&format!("{}]", env!("CARGO_PKG_VERSION")))),
        "the changelog has a section for this build's version"
    );
    let found: Vec<String> = sections
        .iter()
        .flat_map(|section| {
            let heading = section.lines().next().unwrap_or_default();
            unreleased_phrases(section)
                .into_iter()
                .map(move |phrase| format!("[{heading}: {phrase:?}"))
        })
        .collect();
    assert!(
        found.is_empty(),
        "released changelog sections call an entry unreleased: {found:#?}"
    );
}

/// A release moves every `[Unreleased]` entry under its version, and with
/// them every page that said "in no release yet" must say what the release
/// holds. Found on 0.4.0: two READMEs and 18 site pages still said that S3
/// and Parquet storage were on `main` only, and no test read them.
#[test]
fn no_page_calls_a_feature_unreleased_once_the_changelog_has_none() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let changelog = std::fs::read_to_string(root.join("CHANGELOG.md")).expect("read CHANGELOG.md");
    if has_unreleased_entries(&changelog) {
        return;
    }
    let mut pages = vec![
        root.join("README.md"),
        root.join("crates/vcon-server/README.md"),
        root.join("crates/vcon-client/README.md"),
        root.join("crates/vcon-capi/README.md"),
        root.join("crates/vcon/README.md"),
        root.join("website/static/llms.txt"),
    ];
    markdown_under(&root.join("website/content"), &mut pages);
    assert!(
        pages.iter().any(|p| p.ends_with("docs/s3-storage.md")),
        "the walk reached the docs pages"
    );
    let mut found = Vec::new();
    for path in &pages {
        let text =
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for phrase in unreleased_phrases(&text) {
            found.push(format!("{}: {phrase:?}", path.display()));
        }
    }
    assert!(
        found.is_empty(),
        "the changelog lists nothing unreleased, yet these pages say a feature is: {found:#?}"
    );
}

/// The heading of the status page's list of what is on `main` and in no
/// release. Its words are one of `UNRELEASED_PHRASES`, so the release that
/// ships the entries must take the section out
/// (`no_page_calls_a_feature_unreleased_once_the_changelog_has_none`).
const UNRELEASED_HEADING: &str = "## On `main` only";

/// The text of the changelog's `[Unreleased]` section.
fn unreleased_section(changelog: &str) -> &str {
    changelog
        .split("\n## [")
        .find(|section| section.starts_with("Unreleased]"))
        .expect("the changelog has an [Unreleased] section")
}

/// The words in backquotes in `text`, each once, in order: the routes,
/// parameters, commands and keys it names.
fn code_spans(text: &str) -> Vec<&str> {
    let mut spans = Vec::new();
    for (i, part) in text.split('`').enumerate() {
        if i % 2 == 1 && !part.is_empty() && !spans.contains(&part) {
            spans.push(part);
        }
    }
    spans
}

/// The text under the status page's unreleased heading, up to the next
/// `## ` heading, or `None` when the page has no such section.
fn unreleased_on_status(status: &str) -> Option<&str> {
    let start = status.find(&format!("{UNRELEASED_HEADING}\n"))? + UNRELEASED_HEADING.len();
    let rest = &status[start..];
    Some(rest.find("\n## ").map_or(rest, |end| &rest[..end]))
}

#[test]
fn the_code_span_reader_takes_each_span_once() {
    assert_eq!(
        code_spans("Use `GET /a` or `b`; `GET /a` again, and `` nothing."),
        ["GET /a", "b"],
        "each backquoted span once, in order, and no empty one"
    );
    assert!(
        code_spans("No spans here.").is_empty(),
        "plain text has none"
    );
}

#[test]
fn the_status_section_reader_stops_at_the_next_heading() {
    let page = "## Built\n\n- A.\n\n## On `main` only\n\n- `x` is new.\n\n## Being built\n\n- B.\n";
    assert_eq!(
        unreleased_on_status(page),
        Some("\n\n- `x` is new.\n"),
        "the section's own text"
    );
    assert_eq!(
        unreleased_on_status("## Built\n\n- A.\n"),
        None,
        "a page without the heading has no such section"
    );
    assert_eq!(
        unreleased_on_status("## On `main` only\n\n- Last.\n"),
        Some("\n\n- Last.\n"),
        "a section at the end of the page runs to the end"
    );
}

/// The site is built from `main`, so a page can describe what no release
/// holds; a reader who installed the release then finds the page wrong.
/// While the changelog lists additions under `[Unreleased]`, the status
/// page says so, in one section, and names what the changelog's first words
/// name. Found on 2026-11-10: the HTTP API and audit-log pages described
/// the `reveal` parameter, added after 0.4.2, with no word that 0.4.2 does
/// not have it.
#[test]
fn the_status_page_lists_what_is_on_main_and_in_no_release() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let changelog = std::fs::read_to_string(root.join("CHANGELOG.md")).expect("read CHANGELOG.md");
    let unreleased = unreleased_section(&changelog);
    let Some(added) = unreleased
        .split("\n### ")
        .find(|part| part.starts_with("Added\n"))
    else {
        return;
    };
    let status = page("docs/status.md");
    let section = unreleased_on_status(&status).unwrap_or_else(|| {
        panic!(
            "the changelog lists unreleased additions, and docs/status.md has no section \
             {UNRELEASED_HEADING:?}"
        )
    });
    let entries: Vec<&str> = added.split("\n- ").skip(1).collect();
    assert!(!entries.is_empty(), "the Added part has entries");
    for entry in entries {
        let named = code_spans(entry);
        assert!(
            named.is_empty()
                || named
                    .iter()
                    .any(|span| section.contains(&format!("`{span}`"))),
            "docs/status.md's unreleased section names none of {named:?}, from the changelog \
             entry: {entry}"
        );
    }
}

// Feature status: each cargo feature and each client directory has one row
// in the status page's table, and each row says `supported` or `frozen`.
// The slop review of 2026-12-03 (H1) found features that no user had asked
// for, each maintained, tested and documented; the owner froze them, and this
// gate keeps a new feature flag or client from arriving without a status.

/// The heading of the status page's table of feature statuses.
const FEATURE_STATUS_HEADING: &str = "## Feature status";

/// The statuses a row may give.
const STATUSES: [&str; 2] = ["supported", "frozen"];

/// The table's header cells.
const STATUS_HEADER: [&str; 3] = ["Feature", "Status", "Code"];

/// One row of the feature status table: the feature's name, its status, and
/// the cargo features and paths (spans with a `/`) its code cell names.
#[derive(Debug, PartialEq)]
struct StatusRow {
    feature: String,
    status: String,
    code: Vec<String>,
}

/// The text under the line `heading`, up to the next `## ` heading, or
/// `None` when no line of `page` is exactly `heading`.
fn section_after<'a>(page: &'a str, heading: &str) -> Option<&'a str> {
    let (at, _) = page.match_indices(heading).find(|&(i, _)| {
        (i == 0 || page[..i].ends_with('\n')) && page[i + heading.len()..].starts_with('\n')
    })?;
    let rest = &page[at + heading.len()..];
    Some(rest.find("\n## ").map_or(rest, |end| &rest[..end]))
}

/// The rows of the first table in `section`, below its header and
/// separator lines. Every table line must have three cells, and the header
/// must be `STATUS_HEADER`.
fn status_rows(section: &str) -> Result<Vec<StatusRow>, String> {
    let mut rows = Vec::new();
    let mut header = false;
    for line in section.lines().filter(|line| line.starts_with('|')) {
        let cells: Vec<&str> = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if cells.len() != STATUS_HEADER.len() {
            return Err(format!("a table line without three cells: {line}"));
        }
        let separator = cells
            .iter()
            .all(|cell| !cell.is_empty() && cell.chars().all(|c| c == '-' || c == ':'));
        if separator {
            continue;
        }
        if !header {
            if cells != STATUS_HEADER {
                return Err(format!("the header is {cells:?}, not {STATUS_HEADER:?}"));
            }
            header = true;
            continue;
        }
        rows.push(StatusRow {
            feature: cells[0].to_string(),
            status: cells[1].to_string(),
            code: code_spans(cells[2]).into_iter().map(String::from).collect(),
        });
    }
    if rows.is_empty() {
        return Err("the section has no table rows".to_string());
    }
    Ok(rows)
}

/// What is wrong with `rows`, given every cargo feature of the workspace
/// (`features`), every client directory (`clients`, as `clients/<name>`)
/// and whether a path exists: a status other than `STATUSES`, a row with no
/// code, a span named twice, a path that does not exist, a cargo feature no
/// crate has, and a feature or client directory with no row.
fn status_findings(
    rows: &[StatusRow],
    features: &[String],
    clients: &[String],
    exists: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut found = Vec::new();
    let mut named: Vec<&str> = Vec::new();
    for row in rows {
        let feature = &row.feature;
        if !STATUSES.contains(&row.status.as_str()) {
            found.push(format!(
                "{feature}: the status {:?} is not one of {STATUSES:?}",
                row.status
            ));
        }
        if row.code.is_empty() {
            found.push(format!("{feature}: names no cargo feature or path"));
        }
        for span in &row.code {
            if named.contains(&span.as_str()) {
                found.push(format!("{feature}: `{span}` is named in another row too"));
            }
            named.push(span);
            if span.contains('/') {
                if !exists(span) {
                    found.push(format!("{feature}: the path `{span}` does not exist"));
                }
            } else if !features.contains(span) {
                found.push(format!(
                    "{feature}: no crate has the cargo feature `{span}`"
                ));
            }
        }
    }
    for feature in features {
        if !named.contains(&feature.as_str()) {
            found.push(format!("the cargo feature `{feature}` has no row"));
        }
    }
    for client in clients {
        if !named.contains(&client.as_str()) {
            found.push(format!("the client directory `{client}` has no row"));
        }
    }
    found
}

/// The cargo features a manifest declares, without `default`.
fn features_of(manifest: &str) -> Result<Vec<String>, String> {
    let doc: toml::Table = manifest.parse().map_err(|e| format!("not TOML: {e}"))?;
    let Some(table) = doc.get("features") else {
        return Ok(Vec::new());
    };
    let table = table.as_table().ok_or("[features] is not a table")?;
    Ok(table
        .keys()
        .filter(|key| *key != "default")
        .cloned()
        .collect())
}

/// The paths of the workspace's members, from its manifest.
fn members_of(manifest: &str) -> Result<Vec<String>, String> {
    let doc: toml::Table = manifest.parse().map_err(|e| format!("not TOML: {e}"))?;
    doc.get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(toml::Value::as_array)
        .ok_or("no workspace.members")?
        .iter()
        .map(|m| {
            m.as_str()
                .map(String::from)
                .ok_or("a member that is not a string".into())
        })
        .collect()
}

/// The repository's root.
fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every cargo feature of every workspace member, each once, sorted.
fn workspace_features() -> Vec<String> {
    let root = repository();
    let read = |path: PathBuf| {
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    let members = members_of(&read(root.join("Cargo.toml"))).expect("the workspace manifest");
    let mut features: Vec<String> = members
        .iter()
        .flat_map(|member| {
            features_of(&read(root.join(member).join("Cargo.toml")))
                .unwrap_or_else(|e| panic!("{member}/Cargo.toml: {e}"))
        })
        .collect();
    features.sort();
    features.dedup();
    features
}

/// Every directory under `clients/`, as `clients/<name>`, sorted.
fn client_directories() -> Vec<String> {
    let dir = repository().join("clients");
    let mut clients: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap_or_else(|e| panic!("{}: {e}", dir.display())))
        .filter(|entry| entry.path().is_dir())
        .map(|entry| format!("clients/{}", entry.file_name().to_string_lossy()))
        .collect();
    clients.sort();
    clients
}

/// The definition of `frozen` on the status page: the text after
/// `- **frozen**: `, up to the end of its list item, with lines joined.
fn frozen_rule(page: &str) -> Option<String> {
    let start = page.find("\n- **frozen**: ")? + "\n- **frozen**: ".len();
    let rest = &page[start..];
    let end = ["\n- ", "\n\n"]
        .iter()
        .filter_map(|stop| rest.find(stop))
        .min()
        .unwrap_or(rest.len());
    Some(rest[..end].split_whitespace().collect::<Vec<_>>().join(" "))
}

/// What is wrong with a README (`readme`) against the status page
/// (`page`): the page must define `frozen`, and the README must state that
/// definition word for word and link the page's feature status table.
fn readme_status_findings(page: &str, readme: &str) -> Vec<String> {
    let mut found = Vec::new();
    match frozen_rule(page) {
        None => found.push("the status page does not define `frozen`".to_string()),
        Some(rule) => {
            let readme = readme.split_whitespace().collect::<Vec<_>>().join(" ");
            if !readme.contains(&rule) {
                found.push(format!("the README does not state: {rule}"));
            }
        }
    }
    if !readme.contains("https://vcon-server.com/docs/status/#feature-status") {
        found.push("the README does not link the feature status table".to_string());
    }
    found
}

/// Two rows and a page section that hold every rule, for the tests below.
const GOOD_SECTION: &str = "\n\nIntro.\n\n| Feature | Status | Code |\n|---|---|---|\n\
                            | The terminal UI | frozen | `tui`, `crates/x/tui` |\n\
                            | Objects in a bucket | supported | `s3` |\n";

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn good_rows() -> Vec<StatusRow> {
    status_rows(GOOD_SECTION).expect("the good section")
}

fn row(feature: &str, status: &str, code: &[&str]) -> StatusRow {
    StatusRow {
        feature: feature.to_string(),
        status: status.to_string(),
        code: strings(code),
    }
}

/// Findings of `rows` against the features `tui` and `s3`, no client, and
/// a tree where only paths under `crates/` exist.
fn findings_of(rows: &[StatusRow]) -> Vec<String> {
    status_findings(rows, &strings(&["s3", "tui"]), &[], &|p| {
        p.starts_with("crates/")
    })
}

#[test]
fn every_cargo_feature_and_client_directory_has_a_status() {
    let status = page("docs/status.md");
    let section = section_after(&status, FEATURE_STATUS_HEADING)
        .unwrap_or_else(|| panic!("docs/status.md has no {FEATURE_STATUS_HEADING:?} section"));
    let rows = status_rows(section).unwrap_or_else(|e| panic!("docs/status.md: {e}"));
    let root = repository();
    let found = status_findings(
        &rows,
        &workspace_features(),
        &client_directories(),
        &|path| root.join(path).exists(),
    );
    assert!(
        found.is_empty(),
        "docs/status.md's feature status table: {found:#?}"
    );
}

#[test]
fn the_readme_states_the_frozen_rule_and_links_the_table() {
    let readme = std::fs::read_to_string(repository().join("README.md")).expect("read README.md");
    let found = readme_status_findings(&page("docs/status.md"), &readme);
    assert!(found.is_empty(), "README.md: {found:#?}");
}

// Success.

#[test]
fn the_workspace_features_are_read_from_every_member() {
    let features = workspace_features();
    for name in ["backend-tests", "postgres", "s3", "tui"] {
        assert!(
            features.contains(&name.to_string()),
            "{name} is a feature: {features:?}"
        );
    }
}

#[test]
fn the_workspace_features_leave_out_default() {
    assert!(
        !workspace_features().contains(&"default".to_string()),
        "default is a list of features, not one"
    );
}

#[test]
fn the_client_directories_are_the_five_languages() {
    assert_eq!(
        client_directories(),
        strings(&[
            "clients/curl",
            "clients/go",
            "clients/python",
            "clients/rust",
            "clients/typescript"
        ]),
        "the directories under clients/"
    );
}

#[test]
fn the_section_reader_takes_the_text_up_to_the_next_heading() {
    let page = "# T\n\n## Feature status\n\nA.\n\n## Next\n\nB.\n";
    assert_eq!(
        section_after(page, FEATURE_STATUS_HEADING),
        Some("\n\nA.\n"),
        "the section's own text"
    );
}

#[test]
fn the_section_reader_runs_to_the_end_of_the_last_section() {
    assert_eq!(
        section_after(
            "## A\n\n## Feature status\n\nLast.\n",
            FEATURE_STATUS_HEADING
        ),
        Some("\n\nLast.\n"),
        "the last section runs to the end"
    );
}

#[test]
fn the_row_reader_takes_each_row_below_the_header() {
    assert_eq!(
        good_rows(),
        vec![
            row("The terminal UI", "frozen", &["tui", "crates/x/tui"]),
            row("Objects in a bucket", "supported", &["s3"]),
        ],
        "two rows, header and separator skipped"
    );
}

#[test]
fn the_row_reader_skips_an_aligned_separator() {
    let section = "| Feature | Status | Code |\n|:---|:---:|---:|\n| A | frozen | `s3` |\n";
    assert_eq!(
        status_rows(section),
        Ok(vec![row("A", "frozen", &["s3"])]),
        "colons in the separator"
    );
}

#[test]
fn a_good_table_has_no_finding() {
    assert!(
        findings_of(&good_rows()).is_empty(),
        "{:?}",
        findings_of(&good_rows())
    );
}

#[test]
fn a_frozen_row_passes() {
    let rows = [row("A", "frozen", &["s3"]), row("B", "supported", &["tui"])];
    assert!(findings_of(&rows).is_empty(), "frozen is a status");
}

#[test]
fn a_supported_row_passes() {
    let rows = [row("A", "supported", &["s3", "tui"])];
    assert!(findings_of(&rows).is_empty(), "supported is a status");
}

#[test]
fn a_client_directory_with_a_row_passes() {
    let rows = [row("Go client", "frozen", &["clients/go"])];
    let found = status_findings(&rows, &[], &strings(&["clients/go"]), &|_| true);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_feature_of_one_crate_is_read() {
    assert_eq!(
        features_of(
            "[package]\nname = \"a\"\n[features]\ndefault = [\"x\"]\nx = []\ny = [\"x\"]\n"
        ),
        Ok(strings(&["x", "y"])),
        "every feature but default"
    );
}

#[test]
fn the_members_of_a_workspace_are_read() {
    assert_eq!(
        members_of("[workspace]\nmembers = [\"crates/a\", \"clients/b\"]\n"),
        Ok(strings(&["crates/a", "clients/b"])),
        "the members in order"
    );
}

#[test]
fn the_real_page_defines_frozen_as_the_brief_says() {
    assert_eq!(
        frozen_rule(&page("docs/status.md")).as_deref(),
        Some("maintained for security and correctness, no new features until a user asks."),
        "the definition the owner approved"
    );
}

#[test]
fn a_readme_with_the_rule_and_the_link_passes() {
    let page = "\n- **frozen**: kept safe, nothing new.\n- **supported**: x.\n";
    let readme = "Some are frozen: kept safe,\nnothing new. See \
                  https://vcon-server.com/docs/status/#feature-status here.";
    assert!(
        readme_status_findings(page, readme).is_empty(),
        "{:?}",
        readme_status_findings(page, readme)
    );
}

// Failure.

#[test]
fn an_unknown_status_is_refused() {
    let found = findings_of(&[
        row("A", "deprecated", &["s3"]),
        row("B", "frozen", &["tui"]),
    ]);
    assert_eq!(
        found,
        ["A: the status \"deprecated\" is not one of [\"supported\", \"frozen\"]"],
        "only the two statuses"
    );
}

#[test]
fn a_capitalized_status_is_refused() {
    let found = findings_of(&[row("A", "Frozen", &["s3", "tui"])]);
    assert_eq!(found.len(), 1, "the status is matched exactly: {found:?}");
}

#[test]
fn an_empty_status_is_refused() {
    let found = findings_of(&[row("A", "", &["s3", "tui"])]);
    assert_eq!(found.len(), 1, "a status is required: {found:?}");
}

#[test]
fn a_feature_without_a_row_is_refused() {
    let found = findings_of(&[row("A", "frozen", &["tui"])]);
    assert_eq!(
        found,
        ["the cargo feature `s3` has no row"],
        "a new feature flag needs a status"
    );
}

#[test]
fn a_client_directory_without_a_row_is_refused() {
    let found = status_findings(
        &[row("A", "frozen", &["clients/go"])],
        &[],
        &strings(&["clients/go", "clients/zig"]),
        &|_| true,
    );
    assert_eq!(
        found,
        ["the client directory `clients/zig` has no row"],
        "a new client needs a status"
    );
}

#[test]
fn a_feature_no_crate_has_is_refused() {
    let found = findings_of(&[row("A", "frozen", &["s3", "tui", "gone"])]);
    assert_eq!(
        found,
        ["A: no crate has the cargo feature `gone`"],
        "a row cannot outlive its feature"
    );
}

#[test]
fn a_path_that_does_not_exist_is_refused() {
    let found = findings_of(&[row("A", "frozen", &["s3", "tui", "clients/gone"])]);
    assert_eq!(
        found,
        ["A: the path `clients/gone` does not exist"],
        "a row cannot outlive its directory"
    );
}

#[test]
fn a_span_in_two_rows_is_refused() {
    let found = findings_of(&[
        row("A", "frozen", &["s3", "tui"]),
        row("B", "supported", &["tui"]),
    ]);
    assert_eq!(
        found,
        ["B: `tui` is named in another row too"],
        "one status for each feature"
    );
}

#[test]
fn a_row_without_code_is_refused() {
    let found = findings_of(&[row("A", "frozen", &["s3", "tui"]), row("B", "frozen", &[])]);
    assert_eq!(
        found,
        ["B: names no cargo feature or path"],
        "a row names its code"
    );
}

#[test]
fn a_line_with_two_cells_is_refused() {
    assert!(
        status_rows("| Feature | Status | Code |\n|---|---|---|\n| A | frozen |\n").is_err(),
        "three cells a line"
    );
}

#[test]
fn a_line_with_four_cells_is_refused() {
    assert!(
        status_rows("| Feature | Status | Code |\n|---|---|---|\n| A | frozen | `s3` | x |\n")
            .is_err(),
        "three cells a line"
    );
}

#[test]
fn another_header_is_refused() {
    assert_eq!(
        status_rows("| Name | Status | Code |\n|---|---|---|\n| A | frozen | `s3` |\n"),
        Err("the header is [\"Name\", \"Status\", \"Code\"], not [\"Feature\", \"Status\", \"Code\"]"
            .to_string()),
        "the header names the columns"
    );
}

#[test]
fn a_table_without_rows_is_refused() {
    assert_eq!(
        status_rows("| Feature | Status | Code |\n|---|---|---|\n"),
        Err("the section has no table rows".to_string()),
        "a header alone is no table"
    );
}

#[test]
fn a_page_without_the_heading_has_no_section() {
    assert_eq!(
        section_after("## Built and tested\n\n- A.\n", FEATURE_STATUS_HEADING),
        None,
        "no heading, no section"
    );
}

#[test]
fn a_readme_without_the_rule_is_refused() {
    let page = "\n- **frozen**: kept safe, nothing new.\n";
    let readme = "See https://vcon-server.com/docs/status/#feature-status here.";
    assert_eq!(
        readme_status_findings(page, readme),
        ["the README does not state: kept safe, nothing new."],
        "the README states the rule"
    );
}

#[test]
fn a_readme_without_the_link_is_refused() {
    let page = "\n- **frozen**: kept safe, nothing new.\n";
    assert_eq!(
        readme_status_findings(page, "Frozen: kept safe, nothing new. See the status page."),
        ["the README does not link the feature status table"],
        "the README links the table"
    );
}

#[test]
fn a_page_without_the_rule_is_refused() {
    assert_eq!(
        readme_status_findings(
            "\n- **supported**: x.\n",
            "https://vcon-server.com/docs/status/#feature-status"
        ),
        ["the status page does not define `frozen`"],
        "the page defines frozen"
    );
}

#[test]
fn a_manifest_that_is_not_toml_is_refused() {
    assert!(features_of("[features\n").is_err(), "not TOML");
    assert!(members_of("members = [").is_err(), "not TOML");
}

#[test]
fn a_manifest_without_members_is_refused() {
    assert_eq!(
        members_of("[package]\nname = \"a\"\n"),
        Err("no workspace.members".to_string()),
        "a workspace lists its members"
    );
}

// Edge cases.

#[test]
fn a_deeper_heading_of_the_same_words_is_not_the_section() {
    assert_eq!(
        section_after("### Feature status\n\nA.\n", FEATURE_STATUS_HEADING),
        None,
        "a level-3 heading is not the section"
    );
}

#[test]
fn a_heading_with_more_words_is_not_the_section() {
    assert_eq!(
        section_after("## Feature status today\n\nA.\n", FEATURE_STATUS_HEADING),
        None,
        "the heading must be the whole line"
    );
}

#[test]
fn a_heading_on_the_first_line_is_found() {
    assert_eq!(
        section_after("## Feature status\nA.\n", FEATURE_STATUS_HEADING),
        Some("\nA.\n"),
        "the page may start with it"
    );
}

#[test]
fn a_level_three_heading_inside_the_section_does_not_end_it() {
    assert_eq!(
        section_after(
            "## Feature status\n\nA.\n\n### More\n\nB.\n",
            FEATURE_STATUS_HEADING
        ),
        Some("\n\nA.\n\n### More\n\nB.\n"),
        "only a level-2 heading ends it"
    );
}

#[test]
fn prose_around_the_table_is_not_a_row() {
    let section = "Some words | with a bar.\n\n| Feature | Status | Code |\n|---|---|---|\n\
                   | A | frozen | `s3` |\n\nMore words.\n";
    assert_eq!(
        status_rows(section),
        Ok(vec![row("A", "frozen", &["s3"])]),
        "only lines that start with a bar are table lines"
    );
}

#[test]
fn a_row_without_its_outer_bars_is_read() {
    let section = "| Feature | Status | Code |\n|---|---|---|\n| A | frozen | `s3`\n";
    assert_eq!(
        status_rows(section),
        Ok(vec![row("A", "frozen", &["s3"])]),
        "the closing bar is optional"
    );
}

#[test]
fn cells_padded_with_spaces_are_trimmed() {
    let section =
        "|  Feature  |  Status  |  Code  |\n|---|---|---|\n|   A   |   frozen   |   `s3`   |\n";
    assert_eq!(
        status_rows(section),
        Ok(vec![row("A", "frozen", &["s3"])]),
        "padding is not part of a cell"
    );
}

#[test]
fn a_crate_without_features_has_none() {
    assert_eq!(
        features_of("[package]\nname = \"a\"\n"),
        Ok(Vec::new()),
        "no [features] table"
    );
}

#[test]
fn a_crate_with_only_default_has_none() {
    assert_eq!(
        features_of("[features]\ndefault = []\n"),
        Ok(Vec::new()),
        "default alone is no feature"
    );
}

#[test]
fn every_missing_feature_is_named_in_order() {
    let found = status_findings(
        &[row("A", "frozen", &["a"])],
        &strings(&["a", "b", "c"]),
        &[],
        &|_| true,
    );
    assert_eq!(
        found,
        [
            "the cargo feature `b` has no row",
            "the cargo feature `c` has no row"
        ],
        "each one, in order"
    );
}

#[test]
fn every_problem_of_one_row_is_reported() {
    let found = findings_of(&[row(
        "A",
        "retired",
        &["s3", "tui", "crates/../gone", "nope"],
    )]);
    assert_eq!(
        found,
        [
            "A: the status \"retired\" is not one of [\"supported\", \"frozen\"]",
            "A: no crate has the cargo feature `nope`"
        ],
        "a path under crates/ exists in this fake tree; the status and the feature fail"
    );
}

#[test]
fn a_span_with_a_slash_is_checked_as_a_path() {
    let found = status_findings(
        &[row("A", "frozen", &["s3/x"])],
        &strings(&["s3/x"]),
        &[],
        &|_| false,
    );
    assert!(
        found.contains(&"A: the path `s3/x` does not exist".to_string()),
        "a span with a slash is a path: {found:?}"
    );
}

#[test]
fn a_rule_wrapped_over_lines_is_read_as_one() {
    assert_eq!(
        frozen_rule("\n- **frozen**: kept\n  safe, nothing\n  new.\n\nNext.\n").as_deref(),
        Some("kept safe, nothing new."),
        "lines of the item joined"
    );
}

#[test]
fn the_rule_ends_at_the_next_item() {
    assert_eq!(
        frozen_rule("\n- **frozen**: kept safe.\n- **supported**: other.\n").as_deref(),
        Some("kept safe."),
        "the next item is not part of the rule"
    );
}

#[test]
fn the_rule_ends_at_a_blank_line_before_any_later_item() {
    assert_eq!(
        frozen_rule("\n- **frozen**: kept safe.\n\nProse.\n\n- **Other** list.\n").as_deref(),
        Some("kept safe."),
        "the paragraph after the list and a later list are not part of the rule"
    );
}

#[test]
fn a_rule_at_the_end_of_the_page_is_read() {
    assert_eq!(
        frozen_rule("\n- **frozen**: kept safe.").as_deref(),
        Some("kept safe."),
        "the item runs to the end"
    );
}

#[test]
fn an_empty_table_of_features_and_clients_needs_no_row() {
    let found = status_findings(&[row("A", "frozen", &["crates/a"])], &[], &[], &|_| true);
    assert!(found.is_empty(), "nothing to cover: {found:?}");
}
