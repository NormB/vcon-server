// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The conformance vectors (`conformance/core-04/`, `conformance/core-05/`)
//! and their page (`website/content/docs/conformance.md`): in each suite
//! every file has its manifest entry and every entry its file, each entry
//! is complete, and the page's tables are the manifest and the server's
//! list of gaps (`vcon-server.json`). The server's answer to each vector is
//! tested in `src/api/conformance_routes.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

#[path = "support/page_table.rs"]
mod page_table;

use page_table::table;

/// The suites, each a directory of `conformance/` named for its draft.
const SUITES: [&str; 2] = ["core-04", "core-05"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn dir(suite: &str) -> PathBuf {
    root().join("conformance").join(suite)
}

fn json_file(suite: &str, name: &str) -> Value {
    let path = dir(suite).join(name);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} is JSON: {e}", path.display()))
}

fn vectors(suite: &str) -> Vec<Value> {
    json_file(suite, "manifest.json")["vectors"]
        .as_array()
        .expect("the manifest lists its vectors")
        .clone()
}

fn text(value: &Value, member: &str) -> String {
    value[member]
        .as_str()
        .unwrap_or_else(|| panic!("{value}: no string {member}"))
        .to_owned()
}

/// A gap of the server: the vector, the work that closes it, and why the
/// vector is stored today.
struct Gap {
    id: String,
    slice: String,
    why: String,
}

fn gaps(suite: &str) -> Vec<Gap> {
    json_file(suite, "vcon-server.json")["gaps"]
        .as_array()
        .expect("vcon-server.json lists its gaps")
        .iter()
        .map(|gap| Gap {
            id: text(gap, "id"),
            slice: text(gap, "slice"),
            why: text(gap, "why"),
        })
        .collect()
}

/// The pieces of work `suite`'s gaps name, each with what it adds.
fn slices(suite: &str) -> BTreeMap<String, String> {
    json_file(suite, "vcon-server.json")["slices"]
        .as_object()
        .expect("vcon-server.json describes its slices")
        .iter()
        .map(|(id, what)| {
            let what = what.as_str().expect("a slice's description");
            (id.clone(), what.to_owned())
        })
        .collect()
}

/// The number of the slice `id`, as `8` of `S8`.
fn slice_number(id: &str) -> u32 {
    id.strip_prefix('S')
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{id}: a slice is S and a number"))
}

fn page() -> String {
    let path = root().join("website/content/docs/conformance.md");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// A section number of the draft: numbers joined by dots.
fn is_section(text: &str) -> bool {
    !text.is_empty()
        && text
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

#[test]
fn the_section_reader_takes_numbers_joined_by_dots() {
    for good in ["3", "4.1.2", "5.2.3"] {
        assert!(is_section(good), "{good} is a section");
    }
    for bad in ["", "4.", ".4", "4.1a", "A.6"] {
        assert!(!is_section(bad), "{bad:?} is not a section of the body");
    }
}

#[test]
fn each_suite_names_the_draft_its_directory_is_named_for() {
    for suite in SUITES {
        let manifest = json_file(suite, "manifest.json");
        assert_eq!(
            text(&manifest, "draft"),
            format!("draft-ietf-vcon-vcon-{suite}"),
            "{suite}: the draft its manifest names"
        );
        let number = suite.rsplit('-').next().expect("a draft number");
        assert!(
            text(&manifest, "draft_url").ends_with(&format!("/{number}/")),
            "{suite}: draft_url is of draft {number}"
        );
    }
}

#[test]
fn every_file_has_one_entry_and_every_entry_its_file() {
    for suite in SUITES {
        let vectors = vectors(suite);
        let listed: BTreeSet<String> = vectors.iter().map(|v| text(v, "file")).collect();
        assert_eq!(
            listed.len(),
            vectors.len(),
            "{suite}: no two entries name the same file"
        );
        let mut on_disk = BTreeSet::new();
        for sub in ["valid", "invalid"] {
            let path = dir(suite).join(sub);
            for entry in
                std::fs::read_dir(&path).unwrap_or_else(|e| panic!("list {}: {e}", path.display()))
            {
                let name = entry.expect("an entry").file_name();
                on_disk.insert(format!("{sub}/{}", name.to_string_lossy()));
            }
        }
        assert_eq!(
            listed, on_disk,
            "{suite}: the manifest's files are the vector files"
        );
    }
}

#[test]
fn every_entry_is_complete() {
    for suite in SUITES {
        let gaps: BTreeSet<String> = gaps(suite).into_iter().map(|gap| gap.id).collect();
        let mut ids = BTreeSet::new();
        for v in vectors(suite) {
            let id = text(&v, "id");
            assert!(ids.insert(id.clone()), "{suite}/{id}: one entry per id");
            let expect = text(&v, "expect");
            let sub = match expect.as_str() {
                "accept" => "valid",
                "refuse" => "invalid",
                other => panic!("{suite}/{id}: expect is accept or refuse, not {other}"),
            };
            assert_eq!(
                text(&v, "file"),
                format!("{sub}/{id}.vcon"),
                "{suite}/{id}: its file is named for it, under {sub}/"
            );
            assert!(
                is_section(&text(&v, "section")),
                "{suite}/{id}: a section number"
            );
            assert!(
                ["MUST", "MUST NOT", "SHOULD", "SHOULD NOT", "MAY"]
                    .contains(&text(&v, "level").as_str()),
                "{suite}/{id}: a requirement keyword"
            );
            assert!(
                !text(&v, "requirement").is_empty(),
                "{suite}/{id}: its requirement"
            );
            for flag in ["level_inferred", "jose_defect"] {
                assert!(
                    v.get(flag).is_none_or(|set| set == &Value::Bool(true)),
                    "{suite}/{id}: {flag} is true or absent"
                );
            }
            assert!(
                v.get("note")
                    .is_none_or(|note| note.as_str().is_some_and(|n| !n.is_empty())),
                "{suite}/{id}: a note is text"
            );
            // A vector sent with no media type tests the gzip magic numbers,
            // so it is gzipped; one sent as application/vcon+gzip is gzipped
            // when it is to be taken. No other vector is.
            let media_type = v["media_type"].as_str();
            assert_eq!(
                v["gzip"] == Value::Bool(true),
                media_type.is_none()
                    || (media_type == Some("application/vcon+gzip") && expect == "accept"),
                "{suite}/{id}: gzipped as its media type and expectation ask"
            );
            if expect == "accept" {
                assert!(
                    ["unsigned", "signed", "encrypted"].contains(&text(&v, "form").as_str()),
                    "{suite}/{id}: the form it is read in"
                );
                assert!(
                    v.get("problem").is_none(),
                    "{suite}/{id}: no problem for a vCon taken"
                );
                assert!(
                    v.get("jose_defect").is_none(),
                    "{suite}/{id}: a vCon taken has no JOSE defect"
                );
            } else {
                assert!(
                    v.get("form").is_none(),
                    "{suite}/{id}: no form for a vCon refused"
                );
                assert_eq!(
                    v.get("problem").is_none(),
                    gaps.contains(&id),
                    "{suite}/{id}: a problem type unless the server does not refuse it yet"
                );
            }
        }
        for id in &gaps {
            assert!(ids.contains(id), "{suite}: the gap {id} is a vector");
        }
    }
}

#[test]
fn every_gap_names_a_slice_the_suite_describes() {
    for suite in SUITES {
        let described = slices(suite);
        let named: BTreeSet<String> = gaps(suite).into_iter().map(|gap| gap.slice).collect();
        assert_eq!(
            named,
            described.keys().cloned().collect(),
            "{suite}: the slices its gaps name are the ones vcon-server.json describes"
        );
        for (id, what) in &described {
            assert!(slice_number(id) > 0, "{suite}: {id} is numbered from 1");
            assert!(!what.is_empty(), "{suite}: {id} says what it adds");
        }
    }
}

#[test]
fn the_keys_the_page_names_are_there() {
    let page = page();
    for (suite, keys) in [
        ("core-04", &["keys/signer.pem", "keys/recipient.jwk"][..]),
        (
            "core-05",
            &[
                "keys/signer.pem",
                "keys/signer.jwk",
                "keys/recipient.jwk",
                "keys/recipient.pem",
            ][..],
        ),
    ] {
        for key in keys {
            assert!(dir(suite).join(key).is_file(), "{key} is in {suite}");
            assert!(page.contains(&format!("`{key}`")), "the page names {key}");
        }
    }
}

#[test]
fn the_page_lists_every_vector_as_the_manifest_does() {
    let page = page();
    for suite in SUITES {
        let heading = format!("## The {suite} vectors");
        let rows = table(&page, &heading)
            .unwrap_or_else(|| panic!("the page's table of vectors under {heading:?}"));
        let expected: Vec<Vec<String>> = std::iter::once(
            ["Vector", "Section", "Level", "Expected"]
                .map(str::to_owned)
                .to_vec(),
        )
        .chain(vectors(suite).iter().map(|v| {
            let outcome = match (text(v, "expect").as_str(), v["problem"].as_str()) {
                ("accept", _) => "stored".to_owned(),
                (_, Some(problem)) => format!("refused, `{problem}`"),
                (_, None) => "refused".to_owned(),
            };
            let level = if v["level_inferred"] == Value::Bool(true) {
                format!("{} (inferred)", text(v, "level"))
            } else {
                text(v, "level")
            };
            vec![
                format!("`{}`", text(v, "id")),
                text(v, "section"),
                level,
                outcome,
            ]
        }))
        .collect();
        assert_eq!(
            rows, expected,
            "the page's {suite} vectors are the manifest's, in order"
        );
    }
}

#[test]
fn the_page_lists_every_gap_of_the_server() {
    let page = page();
    for suite in SUITES {
        let heading = format!("## What vcon-server does not check yet of {suite}");
        let rows = table(&page, &heading)
            .unwrap_or_else(|| panic!("the page's table of gaps under {heading:?}"));
        let sections: BTreeMap<String, String> = vectors(suite)
            .iter()
            .map(|v| (text(v, "id"), text(v, "section")))
            .collect();
        let expected: Vec<Vec<String>> = std::iter::once(
            ["Vector", "Section", "Closed by", "Why it is stored"]
                .map(str::to_owned)
                .to_vec(),
        )
        .chain(gaps(suite).into_iter().map(|gap| {
            let section = sections.get(&gap.id).cloned().unwrap_or_default();
            vec![format!("`{}`", gap.id), section, gap.slice, gap.why]
        }))
        .collect();
        assert_eq!(
            rows, expected,
            "the page's {suite} gaps are vcon-server.json's"
        );
    }
}

#[test]
fn the_page_says_what_each_slice_adds() {
    let mut all = BTreeMap::new();
    for suite in SUITES {
        for (id, what) in slices(suite) {
            if let Some(other) = all.insert(id.clone(), what.clone()) {
                assert_eq!(other, what, "{id}: described alike in every suite");
            }
        }
    }
    let mut ordered: Vec<(String, String)> = all.into_iter().collect();
    ordered.sort_by_key(|(id, _)| slice_number(id));
    let rows =
        table(&page(), "## The work that closes the gaps").expect("the page's table of slices");
    let expected: Vec<Vec<String>> =
        std::iter::once(["Work", "What it adds"].map(str::to_owned).to_vec())
            .chain(ordered.into_iter().map(|(id, what)| vec![id, what]))
            .collect();
    assert_eq!(
        rows, expected,
        "the page's slices are the ones the suites' vcon-server.json describe"
    );
}
