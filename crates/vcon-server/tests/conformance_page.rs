// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The conformance vectors (`conformance/core-04/`) and their page
//! (`website/content/docs/conformance.md`): every file has its manifest
//! entry and every entry its file, each entry is complete, and the page's
//! tables are the manifest and the server's list of gaps
//! (`vcon-server.json`). The server's answer to each vector is tested in
//! `src/api/conformance_routes.rs`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

#[path = "support/page_table.rs"]
mod page_table;

use page_table::table;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn suite() -> PathBuf {
    root().join("conformance/core-04")
}

fn json_file(name: &str) -> Value {
    let path = suite().join(name);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} is JSON: {e}", path.display()))
}

fn vectors() -> Vec<Value> {
    json_file("manifest.json")["vectors"]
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

fn gaps() -> Vec<(String, String)> {
    json_file("vcon-server.json")["gaps"]
        .as_array()
        .expect("vcon-server.json lists its gaps")
        .iter()
        .map(|gap| (text(gap, "id"), text(gap, "why")))
        .collect()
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
fn every_file_has_one_entry_and_every_entry_its_file() {
    let listed: BTreeSet<String> = vectors().iter().map(|v| text(v, "file")).collect();
    assert_eq!(
        listed.len(),
        vectors().len(),
        "no two entries name the same file"
    );
    let mut on_disk = BTreeSet::new();
    for dir in ["valid", "invalid"] {
        let path = suite().join(dir);
        for entry in
            std::fs::read_dir(&path).unwrap_or_else(|e| panic!("list {}: {e}", path.display()))
        {
            let name = entry.expect("an entry").file_name();
            on_disk.insert(format!("{dir}/{}", name.to_string_lossy()));
        }
    }
    assert_eq!(listed, on_disk, "the manifest's files are the vector files");
}

#[test]
fn every_entry_is_complete() {
    let gaps: BTreeSet<String> = gaps().into_iter().map(|(id, _)| id).collect();
    let mut ids = BTreeSet::new();
    for v in vectors() {
        let id = text(&v, "id");
        assert!(ids.insert(id.clone()), "{id}: one entry per id");
        let expect = text(&v, "expect");
        let dir = match expect.as_str() {
            "accept" => "valid",
            "refuse" => "invalid",
            other => panic!("{id}: expect is accept or refuse, not {other}"),
        };
        assert_eq!(
            text(&v, "file"),
            format!("{dir}/{id}.vcon"),
            "{id}: its file is named for it, under {dir}/"
        );
        assert!(is_section(&text(&v, "section")), "{id}: a section number");
        assert!(
            ["MUST", "SHOULD", "MAY"].contains(&text(&v, "level").as_str()),
            "{id}: a requirement keyword"
        );
        assert!(!text(&v, "requirement").is_empty(), "{id}: its requirement");
        assert!(
            v.get("level_inferred")
                .is_none_or(|inferred| inferred == &Value::Bool(true)),
            "{id}: level_inferred is true or absent"
        );
        assert!(
            v.get("note")
                .is_none_or(|note| note.as_str().is_some_and(|n| !n.is_empty())),
            "{id}: a note is text"
        );
        // A vector sent with no media type tests the gzip magic numbers, so
        // it is gzipped; one sent as application/vcon+gzip is gzipped when
        // it is to be taken. No other vector is.
        let media_type = v["media_type"].as_str();
        assert_eq!(
            v["gzip"] == Value::Bool(true),
            media_type.is_none()
                || (media_type == Some("application/vcon+gzip") && expect == "accept"),
            "{id}: gzipped as its media type and expectation ask"
        );
        if expect == "accept" {
            assert!(
                ["unsigned", "signed", "encrypted"].contains(&text(&v, "form").as_str()),
                "{id}: the form it is read in"
            );
            assert!(
                v.get("problem").is_none(),
                "{id}: no problem for a vCon taken"
            );
        } else {
            assert!(v.get("form").is_none(), "{id}: no form for a vCon refused");
            assert_eq!(
                v.get("problem").is_none(),
                gaps.contains(&id),
                "{id}: a problem type unless the server does not refuse it yet"
            );
        }
    }
    for id in &gaps {
        assert!(ids.contains(id), "the gap {id} is a vector");
    }
}

#[test]
fn the_keys_the_page_names_are_there() {
    for key in ["keys/signer.pem", "keys/recipient.jwk"] {
        assert!(suite().join(key).is_file(), "{key} is in the suite");
        assert!(page().contains(&format!("`{key}`")), "the page names {key}");
    }
}

#[test]
fn the_page_lists_every_vector_as_the_manifest_does() {
    let rows = table(&page(), "## The vectors").expect("the page's table of vectors");
    let expected: Vec<Vec<String>> = std::iter::once(
        ["Vector", "Section", "Level", "Expected"]
            .map(str::to_owned)
            .to_vec(),
    )
    .chain(vectors().iter().map(|v| {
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
        "the page's vectors are the manifest's, in order"
    );
}

#[test]
fn the_page_lists_every_gap_of_the_server() {
    let rows =
        table(&page(), "## What vcon-server does not check yet").expect("the page's table of gaps");
    let sections: std::collections::BTreeMap<String, String> = vectors()
        .iter()
        .map(|v| (text(v, "id"), text(v, "section")))
        .collect();
    let expected: Vec<Vec<String>> = std::iter::once(
        ["Vector", "Section", "Why it is stored"]
            .map(str::to_owned)
            .to_vec(),
    )
    .chain(gaps().into_iter().map(|(id, why)| {
        let section = sections.get(&id).cloned().unwrap_or_default();
        vec![format!("`{id}`"), section, why]
    }))
    .collect();
    assert_eq!(rows, expected, "the page's gaps are vcon-server.json's");
}
