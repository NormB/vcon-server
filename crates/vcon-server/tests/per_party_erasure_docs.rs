// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The page `website/content/docs/per-party-erasure.md` is the design of the
//! erasure of one party's data and what was built from it. Two facts of it
//! are held to the repository:
//!
//! - each name in its table "Names it adds" (the route, the audit action, the
//!   problem types and the type of the placeholder) is in a `src` directory,
//!   a `contract/` file, a problem page or `openapi.json`, so a rename
//!   fails here until the page says so;
//! - the page keeps the section "What this page does not claim", the one
//!   place that lists what a reader must not take from it.

use std::path::{Path, PathBuf};

const PAGE: &str = "website/content/docs/per-party-erasure.md";
const NAMES_HEADING: &str = "Names it adds";
const LIMITS_HEADING: &str = "What this page does not claim";
/// The kinds of name the table lists, and how many of each the design adds.
const KINDS: [(&str, usize); 4] = [("route", 1), ("action", 1), ("problem", 3), ("type", 1)];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The lines of the section that starts at heading `title`, up to the next
/// heading of any level.
fn section(text: &str, title: &str) -> Vec<String> {
    let mut lines = text.lines();
    let found = lines
        .by_ref()
        .any(|l| l.starts_with('#') && l.trim_start_matches('#').trim() == title);
    assert!(found, "{PAGE} has no heading {title:?}");
    lines
        .take_while(|l| !l.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// The cells of one row of a Markdown table, without the outer bars.
fn cells(row: &str) -> Vec<&str> {
    row.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

/// Every `text` between backticks in `cell`.
fn code_spans(cell: &str) -> Vec<&str> {
    cell.split('`').skip(1).step_by(2).collect()
}

/// The proposed names of the page's table, each with its kind. The word
/// that a source would have to hold for a route is the last segment of its
/// path.
fn proposed(page: &str) -> Vec<(String, String)> {
    let body = section(page, NAMES_HEADING);
    let mut table = body.iter().filter(|l| l.trim_start().starts_with('|'));
    let header = cells(
        table
            .next()
            .unwrap_or_else(|| panic!("{NAMES_HEADING:?} holds no table")),
    );
    assert_eq!(
        header,
        ["Kind", "Name", "What it is"],
        "the table's columns"
    );
    table.next(); // the |---| line
    let mut names = Vec::new();
    for row in table {
        let row = cells(row);
        assert_eq!(row.len(), 3, "a row has three cells: {row:?}");
        let spans = code_spans(row[1]);
        assert_eq!(spans.len(), 1, "a row names one thing: {row:?}");
        let name = spans[0].trim_start_matches("POST ");
        let word = name.rsplit('/').next().expect("a split has a last part");
        names.push((row[0].to_owned(), word.to_owned()));
    }
    names
}

/// The Rust sources of every `src` directory under `dir`.
fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read a directory").flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() {
            if name != "target" && name != "tests" {
                collect(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs")
            && path.components().any(|c| c.as_os_str() == "src")
        {
            out.push(path);
        }
    }
}

/// Every file whose text could say the server has one of the names: the
/// Rust sources, the contract files, the problem pages and the OpenAPI
/// document.
fn built_things() -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect(&root().join("crates"), &mut files);
    for dir in ["contract", "website/content/problems"] {
        for entry in std::fs::read_dir(root().join(dir))
            .unwrap_or_else(|e| panic!("read {dir}: {e}"))
            .flatten()
        {
            files.push(entry.path());
        }
    }
    files.push(root().join("crates/vcon-server/openapi.json"));
    files
}

#[test]
fn the_page_lists_what_the_design_adds() {
    let names = proposed(&read(&root().join(PAGE)));
    for (kind, count) in KINDS {
        let found = names.iter().filter(|(k, _)| k == kind).count();
        assert_eq!(
            found, count,
            "the table lists {count} name(s) of kind {kind:?}, not {found}"
        );
    }
    assert_eq!(
        names.len(),
        KINDS.iter().map(|(_, n)| n).sum::<usize>(),
        "the table lists only the kinds the test knows"
    );
}

#[test]
fn every_name_the_page_lists_is_built() {
    let names = proposed(&read(&root().join(PAGE)));
    let files = built_things();
    assert!(
        files.len() > 100,
        "the walk reached the sources, the contract and the problems: {} files",
        files.len()
    );
    let texts: Vec<(String, String)> = files
        .iter()
        .map(|file| (file.to_string_lossy().into_owned(), read(file)))
        .collect();
    for (kind, word) in &names {
        assert!(
            texts
                .iter()
                .any(|(name, text)| text.contains(word.as_str()) || name.contains(word.as_str())),
            "no source, contract file, problem page or openapi.json has the {kind} {word:?} \
             that {PAGE} lists in {NAMES_HEADING:?}"
        );
    }
}

#[test]
fn the_page_says_what_it_does_not_claim() {
    let page = read(&root().join(PAGE));
    let limits = section(&page, LIMITS_HEADING).join("\n").to_lowercase();
    let limits = limits.split_whitespace().collect::<Vec<_>>().join(" ");
    for claim in [
        "not in a release before 0.4.24",
        "backups",
        "exports",
        "compliance",
    ] {
        assert!(
            limits.contains(claim),
            "{LIMITS_HEADING:?} no longer says {claim:?}"
        );
    }
}
