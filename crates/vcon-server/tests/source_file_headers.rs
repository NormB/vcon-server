// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Every Rust source file names its licence and its copyright holder.
//!
//! OpenSSF Gold asks for both, per file: `license_per_file` ("a license
//! statement in each source file ... SPDX-License-Identifier") and
//! `copyright_per_file` ("a copyright statement in each source file,
//! identifying the copyright holder"). A file copied out of this repository
//! on its own still says whose it is and on what terms.
//!
//! The rule: every tracked `.rs` file opens with exactly these two lines,
//! the form sipnab uses:
//!
//! ```text
//! // SPDX-License-Identifier: MIT OR Apache-2.0
//! // SPDX-FileCopyrightText: The vcon-server contributors
//! ```
//!
//! The expression is the workspace's `license` in Cargo.toml, and the holder
//! is the one LICENSE-MIT names, so a relicence cannot leave the files
//! claiming the old terms.

use std::path::{Path, PathBuf};

#[path = "support/tracked.rs"]
mod tracked;

/// The repository root, two levels above this crate.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The licence expression every file states.
const LICENSE: &str = "MIT OR Apache-2.0";
/// The copyright holder every file names.
const HOLDER: &str = "The vcon-server contributors";

/// The two lines a Rust source file opens with.
fn header() -> [String; 2] {
    [
        format!("// SPDX-License-Identifier: {LICENSE}"),
        format!("// SPDX-FileCopyrightText: {HOLDER}"),
    ]
}

/// What is wrong with the opening of `text`, or `None` if it opens with the
/// header. Each line must be the statement whole, so an expression that only
/// starts the same way (`MIT OR Apache-2.0 WITH x`) does not pass.
fn header_problem(text: &str) -> Option<String> {
    let [license, copyright] = header();
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default();
    let second = lines.next().unwrap_or_default();
    if first != license {
        return Some(format!("line 1 is `{first}`, not `{license}`"));
    }
    if second != copyright {
        return Some(format!("line 2 is `{second}`, not `{copyright}`"));
    }
    None
}

#[test]
fn every_rust_source_file_names_its_licence_and_copyright_holder() {
    let root = root();
    let files: Vec<String> = tracked::tracked_files(&root)
        .into_iter()
        .filter(|p| p.ends_with(".rs"))
        .collect();
    assert!(
        files.len() >= 400,
        "only {} Rust files found; the tree holds over 400. Is the listing broken?",
        files.len()
    );
    let failures: Vec<String> = files
        .iter()
        .filter_map(|path| {
            let text =
                std::fs::read(root.join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"));
            header_problem(&String::from_utf8_lossy(&text)).map(|p| format!("  {path}: {p}"))
        })
        .collect();
    let [license, copyright] = header();
    assert!(
        failures.is_empty(),
        "{} of {} Rust files do not open with the licence and copyright lines \
         (OpenSSF Gold license_per_file / copyright_per_file):\n{}\n\n\
         Fix: make these the file's first two lines:\n{license}\n{copyright}",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
}

/// The per-file statement and the workspace's declared licence are one fact.
#[test]
fn the_header_licence_is_the_workspace_licence() {
    let manifest =
        std::fs::read_to_string(root().join("Cargo.toml")).expect("read the root Cargo.toml");
    let declared = manifest
        .lines()
        .find_map(|l| l.strip_prefix("license = "))
        .map(|v| v.trim_matches('"'));
    assert_eq!(
        declared,
        Some(LICENSE),
        "Cargo.toml's workspace licence and the per-file SPDX expression differ"
    );
}

/// The holder each file names is the one the MIT licence text names.
#[test]
fn the_header_holder_is_the_licence_holder() {
    let mit = std::fs::read_to_string(root().join("LICENSE-MIT")).expect("read LICENSE-MIT");
    let holder = mit
        .lines()
        .find_map(|l| l.strip_prefix("Copyright (c) "))
        .and_then(|l| l.split_once(' '))
        .map(|(_years, holder)| holder);
    assert_eq!(
        holder,
        Some(HOLDER),
        "LICENSE-MIT's copyright holder and the per-file holder differ"
    );
}

#[test]
fn the_check_refuses_each_wrong_opening_and_accepts_the_header() {
    let [license, copyright] = header();
    let good = format!("{license}\n{copyright}\n//! Docs.\n");
    assert_eq!(header_problem(&good), None, "the header itself passes");
    let cases = [
        ("no header at all", "//! Docs.\nfn main() {}\n".to_owned()),
        ("an empty file", String::new()),
        ("the licence line alone", format!("{license}\n//! Docs.\n")),
        ("the lines swapped", format!("{copyright}\n{license}\n")),
        (
            "a longer expression",
            format!("{license} WITH LLVM-exception\n{copyright}\n"),
        ),
        (
            "another holder",
            format!("{license}\n// SPDX-FileCopyrightText: Someone\n"),
        ),
        ("a blank line first", format!("\n{license}\n{copyright}\n")),
        (
            "a doc comment, not a comment",
            format!("/{license}\n{copyright}\n"),
        ),
    ];
    for (what, text) in cases {
        assert!(header_problem(&text).is_some(), "{what} must be refused");
    }
}
