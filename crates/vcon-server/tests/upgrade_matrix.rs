// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The upgrade and downgrade matrix (`tests/data/upgrade-matrix.json`),
//! which CI's `upgrade-matrix` job measures with
//! `scripts/upgrade_matrix.py`, held to the tree:
//!
//! - its window is exactly the releases with a fixture under
//!   `tests/data/formats` (a release dropped from the window, or one in it
//!   with no fixture, is refused);
//! - each release of the window has a cell that names the release after
//!   it (`head`, this build, for the newest) and an outcome, `possible` or
//!   `refused`, for each catalog that covers it: the data directory always,
//!   PostgreSQL 16 and 18 for each release with a fixture under
//!   `tests/data/formats-postgres`;
//! - each section `## From R to N` of the upgrade page, for a cell of R to
//!   N, states the downgrade as the matrix measured it: "A downgrade is
//!   possible" alone when R opened N's data on every catalog, "no
//!   downgrade" alone when it refused it on every catalog, and both (each
//!   scoped to its catalogs in the text) when it opened it on some and
//!   refused it on others.
//!
//! The checks are pure functions over the texts, so their own tests below
//! drive them with matrices and pages made here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The matrix, from this crate's directory.
const MATRIX: &str = "tests/data/upgrade-matrix.json";

/// The upgrade page, from the repository root.
const PAGE: &str = "website/content/docs/upgrading.md";

/// The catalogs a cell may have an outcome for.
const CATALOGS: [&str; 3] = ["sqlite", "postgres-16", "postgres-18"];

/// The two outcomes of a downgrade.
const OUTCOMES: [&str; 2] = ["possible", "refused"];

/// What the next release of the newest release is: this build.
const HEAD: &str = "head";

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The release directories under `dir`, oldest first.
fn releases_in(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{} is there: {e}", dir.display()))
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .into_string()
                .expect("UTF-8")
        })
        .collect();
    out.sort_by_key(|r| order(r));
    out
}

/// A release's numbers, for ordering; a part that is not a number sorts
/// first.
fn order(release: &str) -> Vec<u32> {
    release.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// The window and cells of a matrix file's text: (window, {release:
/// {key: value}}).
type Cells = BTreeMap<String, BTreeMap<String, String>>;

fn parse(text: &str) -> Result<(Vec<String>, Cells), String> {
    let doc: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("the matrix is not JSON: {e}"))?;
    let window = doc["window"]
        .as_array()
        .ok_or("the matrix has no window list")?
        .iter()
        .map(|r| {
            r.as_str()
                .map(str::to_owned)
                .ok_or("a window entry is not text")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut cells = Cells::new();
    for (release, cell) in doc["cells"].as_object().ok_or("the matrix has no cells")? {
        let cell = cell
            .as_object()
            .ok_or_else(|| format!("the cell of {release} is not an object"))?;
        let mut row = BTreeMap::new();
        for (key, value) in cell {
            let value = value
                .as_str()
                .ok_or_else(|| format!("{release}.{key} is not text"))?;
            row.insert(key.clone(), value.to_owned());
        }
        cells.insert(release.clone(), row);
    }
    Ok((window, cells))
}

/// What is wrong with the matrix against the fixtures: `releases`, every
/// release with a data-directory fixture, and `postgres`, those with a
/// PostgreSQL one.
fn matrix_problems(
    window: &[String],
    cells: &Cells,
    releases: &[String],
    postgres: &[String],
) -> Vec<String> {
    let mut problems = Vec::new();
    for release in releases {
        if !window.contains(release) {
            problems.push(format!("{release} has a fixture but is not in the window"));
        }
    }
    for release in window {
        if !releases.contains(release) {
            problems.push(format!("{release} is in the window but has no fixture"));
        }
    }
    let mut sorted = window.to_vec();
    sorted.sort_by_key(|r| order(r));
    if sorted != window {
        problems.push("the window is not oldest first".to_owned());
    }
    for (i, release) in window.iter().enumerate() {
        let Some(cell) = cells.get(release) else {
            problems.push(format!("{release} has no cell"));
            continue;
        };
        let next = window.get(i + 1).map_or(HEAD, String::as_str);
        if cell.get("to").map(String::as_str) != Some(next) {
            problems.push(format!(
                "the cell of {release} goes to {:?}, not {next}",
                cell.get("to")
            ));
        }
        for catalog in CATALOGS {
            let covered = catalog == "sqlite" || postgres.contains(release);
            match (covered, cell.get(catalog)) {
                (true, None) => problems.push(format!("{release} has no outcome on {catalog}")),
                (false, Some(_)) => problems.push(format!(
                    "{release} has an outcome on {catalog}, which has no fixture of it"
                )),
                (_, Some(outcome)) if !OUTCOMES.contains(&outcome.as_str()) => problems.push(
                    format!("{release} on {catalog}: {outcome:?} is not possible or refused"),
                ),
                _ => {}
            }
        }
        for key in cell.keys() {
            if key != "to" && !CATALOGS.contains(&key.as_str()) {
                problems.push(format!("{release} has a cell for {key}, no catalog"));
            }
        }
    }
    for release in cells.keys() {
        if !window.contains(release) {
            problems.push(format!("{release} has a cell but is not in the window"));
        }
    }
    problems
}

/// The sections `## From R to N` of the page: (R, N, the section's text).
fn sections(page: &str) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    for line in page.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            let pair = heading.strip_prefix("From ").and_then(|rest| {
                let mut words = rest.split([' ', ':']);
                let from = words.next()?;
                (words.next()? == "to").then_some(())?;
                let to = words.next()?;
                Some((from.to_owned(), to.to_owned()))
            });
            out.push(pair.map_or_else(
                || (String::new(), String::new(), String::new()),
                |(from, to)| (from, to, String::new()),
            ));
        } else if let Some(last) = out.last_mut() {
            last.2.push_str(line);
            last.2.push('\n');
        }
    }
    out.retain(|(from, _, _)| !from.is_empty());
    out
}

/// What a section states of the downgrade, as (a downgrade is possible,
/// there is no downgrade): "A downgrade is possible" and "no downgrade",
/// each across line breaks; Err when it states neither.
fn stated(section: &str) -> Result<(bool, bool), String> {
    let text = section.split_whitespace().collect::<Vec<_>>().join(" ");
    let possible = text.contains("A downgrade is possible");
    let none = text.to_lowercase().contains("no downgrade");
    if possible || none {
        Ok((possible, none))
    } else {
        Err(
            "states no downgrade sentence (\"A downgrade is possible\" or \"no downgrade\")"
                .to_owned(),
        )
    }
}

/// What is wrong with the page against the matrix's cells.
fn page_problems(page: &str, cells: &Cells) -> Vec<String> {
    let mut problems = Vec::new();
    for (from, to, text) in sections(page) {
        let Some(cell) = cells.get(&from) else {
            continue;
        };
        if cell.get("to") != Some(&to) {
            continue;
        }
        let measured: Vec<(&str, bool)> = CATALOGS
            .iter()
            .filter_map(|c| cell.get(*c).map(|o| (*c, o == "possible")))
            .collect();
        let named = |want: bool| {
            measured
                .iter()
                .filter(|(_, p)| *p == want)
                .map(|(c, _)| *c)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (opened, refused) = (named(true), named(false));
        match stated(&text) {
            Err(why) => problems.push(format!("From {from} to {to}: {why}")),
            Ok((true, false)) if !refused.is_empty() => problems.push(format!(
                "From {from} to {to}: says a downgrade is possible, but {from} refused {to}'s data on {refused}"
            )),
            Ok((false, true)) if !opened.is_empty() => problems.push(format!(
                "From {from} to {to}: says there is no downgrade, but {from} opened {to}'s data on {opened}"
            )),
            Ok((true, true)) if opened.is_empty() || refused.is_empty() => {
                problems.push(format!(
                    "From {from} to {to}: says both that a downgrade is possible and that there is \
                     none, but {from} {} {to}'s data on every catalog",
                    if refused.is_empty() { "opened" } else { "refused" }
                ));
            }
            Ok(_) => {}
        }
    }
    problems
}

fn recorded() -> (Vec<String>, Cells) {
    let text = std::fs::read_to_string(crate_dir().join(MATRIX)).expect("the matrix is there");
    parse(&text).expect("the matrix parses")
}

#[test]
fn the_matrix_covers_every_release_with_a_fixture_and_no_other() {
    let (window, cells) = recorded();
    let releases = releases_in(&crate_dir().join("tests/data/formats"));
    let postgres = releases_in(&crate_dir().join("tests/data/formats-postgres"));
    assert_eq!(
        matrix_problems(&window, &cells, &releases, &postgres),
        Vec::<String>::new(),
        "the matrix against the fixtures"
    );
}

#[test]
fn the_upgrade_page_states_each_downgrade_as_measured() {
    let (_, cells) = recorded();
    let page = std::fs::read_to_string(crate_dir().join("../..").join(PAGE)).expect("the page");
    assert_eq!(
        page_problems(&page, &cells),
        Vec::<String>::new(),
        "upgrading.md against the matrix"
    );
}

#[test]
fn every_cell_of_the_window_has_a_section_on_the_page_but_the_newest() {
    let (window, cells) = recorded();
    let page = std::fs::read_to_string(crate_dir().join("../..").join(PAGE)).expect("the page");
    let found: Vec<(String, String)> = sections(&page)
        .into_iter()
        .map(|(from, to, _)| (from, to))
        .collect();
    for release in &window {
        let to = &cells[release]["to"];
        if to == HEAD {
            continue;
        }
        assert!(
            found.contains(&(release.clone(), to.clone())),
            "upgrading.md has a section From {release} to {to}"
        );
    }
}

// The checks' own tests.

/// A cell as the tests write it: (release, next, [(catalog, outcome)]).
type Row<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

fn cells_of(rows: &[Row<'_>]) -> Cells {
    rows.iter()
        .map(|(release, to, outcomes)| {
            let mut row: BTreeMap<String, String> = outcomes
                .iter()
                .map(|(c, o)| ((*c).to_owned(), (*o).to_owned()))
                .collect();
            row.insert("to".to_owned(), (*to).to_owned());
            ((*release).to_owned(), row)
        })
        .collect()
}

fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

const TWO: &[Row<'static>] = &[
    ("0.4.1", "0.4.2", &[("sqlite", "refused")]),
    ("0.4.2", "head", &[("sqlite", "possible")]),
];

#[test]
fn a_matrix_that_matches_its_fixtures_has_no_problem() {
    assert_eq!(
        matrix_problems(
            &owned(&["0.4.1", "0.4.2"]),
            &cells_of(TWO),
            &owned(&["0.4.1", "0.4.2"]),
            &[]
        ),
        Vec::<String>::new(),
        "a whole matrix"
    );
}

#[test]
fn a_release_dropped_from_the_window_is_refused() {
    let problems = matrix_problems(
        &owned(&["0.4.2"]),
        &cells_of(&TWO[1..]),
        &owned(&["0.4.1", "0.4.2"]),
        &[],
    );
    assert_eq!(
        problems,
        ["0.4.1 has a fixture but is not in the window"],
        "the fixture of 0.4.1 is not measured"
    );
}

#[test]
fn a_release_in_the_window_without_a_fixture_is_refused() {
    let problems = matrix_problems(
        &owned(&["0.4.1", "0.4.2"]),
        &cells_of(TWO),
        &owned(&["0.4.2"]),
        &[],
    );
    assert_eq!(
        problems,
        ["0.4.1 is in the window but has no fixture"],
        "the window names a release no fixture has"
    );
}

#[test]
fn a_cell_that_skips_a_release_or_lacks_a_postgres_outcome_is_refused() {
    let cells = cells_of(&[
        ("0.4.1", "head", &[("sqlite", "refused")]),
        ("0.4.2", "head", &[("sqlite", "possible")]),
    ]);
    let problems = matrix_problems(
        &owned(&["0.4.1", "0.4.2"]),
        &cells,
        &owned(&["0.4.1", "0.4.2"]),
        &owned(&["0.4.2"]),
    );
    assert_eq!(
        problems,
        [
            "the cell of 0.4.1 goes to Some(\"head\"), not 0.4.2",
            "0.4.2 has no outcome on postgres-16",
            "0.4.2 has no outcome on postgres-18",
        ],
        "the next release and both PostgreSQL majors"
    );
}

#[test]
fn an_outcome_that_is_neither_possible_nor_refused_is_refused() {
    let cells = cells_of(&[("0.4.2", "head", &[("sqlite", "maybe")])]);
    assert_eq!(
        matrix_problems(&owned(&["0.4.2"]), &cells, &owned(&["0.4.2"]), &[]),
        ["0.4.2 on sqlite: \"maybe\" is not possible or refused"],
        "two outcomes only"
    );
}

const PAGE_TWO: &str = "intro\n\n## From 0.4.1 to 0.4.2\n\nThe catalogs move, so there is no downgrade except by the backup.\n\n## From 0.4.0 to 0.4.1: a rule\n\nA downgrade is\npossible: 0.4.0 opens it.\n\n## Before you upgrade\n\nA downgrade is possible.\n";

#[test]
fn a_page_that_states_each_downgrade_as_measured_has_no_problem() {
    let cells = cells_of(&[
        ("0.4.0", "0.4.1", &[("sqlite", "possible")]),
        ("0.4.1", "0.4.2", &[("sqlite", "refused")]),
    ]);
    assert_eq!(
        page_problems(PAGE_TWO, &cells),
        Vec::<String>::new(),
        "a sentence across a line break counts, and a section of no pair is not read"
    );
}

#[test]
fn a_wrong_downgrade_sentence_is_refused() {
    let cells = cells_of(&[
        (
            "0.4.0",
            "0.4.1",
            &[("sqlite", "possible"), ("postgres-16", "refused")],
        ),
        ("0.4.1", "0.4.2", &[("sqlite", "possible")]),
    ]);
    assert_eq!(
        page_problems(PAGE_TWO, &cells),
        [
            "From 0.4.1 to 0.4.2: says there is no downgrade, but 0.4.1 opened 0.4.2's data on sqlite",
            "From 0.4.0 to 0.4.1: says a downgrade is possible, but 0.4.0 refused 0.4.1's data on postgres-16",
        ],
        "both directions of a wrong sentence"
    );
}

#[test]
fn a_section_with_no_downgrade_sentence_or_both_on_one_outcome_is_refused() {
    let page = "## From 0.4.1 to 0.4.2\n\nNothing.\n\n## From 0.4.2 to 0.4.3\n\nA downgrade is possible. There is no downgrade.\n";
    let cells = cells_of(&[
        ("0.4.1", "0.4.2", &[("sqlite", "possible")]),
        ("0.4.2", "0.4.3", &[("sqlite", "possible")]),
    ]);
    assert_eq!(
        page_problems(page, &cells),
        [
            "From 0.4.1 to 0.4.2: states no downgrade sentence (\"A downgrade is possible\" or \"no downgrade\")",
            "From 0.4.2 to 0.4.3: says both that a downgrade is possible and that there is none, but 0.4.2 opened 0.4.3's data on every catalog",
        ],
        "a sentence a section, and both only for a mixed outcome"
    );
}

#[test]
fn both_sentences_pass_when_one_catalog_opens_and_another_refuses() {
    let page = "## From 0.4.14 to 0.4.15\n\nA downgrade is possible for a data directory.\n\nFor PostgreSQL there is no downgrade.\n";
    let cells = cells_of(&[(
        "0.4.14",
        "0.4.15",
        &[
            ("sqlite", "possible"),
            ("postgres-16", "refused"),
            ("postgres-18", "refused"),
        ],
    )]);
    assert_eq!(
        page_problems(page, &cells),
        Vec::<String>::new(),
        "each catalog's outcome is stated"
    );
}

#[test]
fn the_section_reader_takes_the_pair_of_each_from_heading() {
    let found: Vec<(String, String)> = sections(PAGE_TWO)
        .into_iter()
        .map(|(from, to, _)| (from, to))
        .collect();
    assert_eq!(
        found,
        [
            ("0.4.1".to_owned(), "0.4.2".to_owned()),
            ("0.4.0".to_owned(), "0.4.1".to_owned())
        ],
        "the pairs, the one with a colon included, and not the other heading"
    );
}
