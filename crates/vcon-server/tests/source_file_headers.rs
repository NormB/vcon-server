// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Every source file names its licence and its copyright holder.
//!
//! OpenSSF Gold asks for both, per file: `license_per_file` ("a license
//! statement in each source file ... SPDX-License-Identifier") and
//! `copyright_per_file` ("a copyright statement in each source file,
//! identifying the copyright holder"). A file copied out of this repository
//! on its own still says whose it is and on what terms.
//!
//! The rule: every tracked source file opens with exactly these two
//! statements, each a whole comment line in the file's own syntax, the form
//! sipnab uses. In Rust:
//!
//! ```text
//! // SPDX-License-Identifier: MIT OR Apache-2.0
//! // SPDX-FileCopyrightText: The vcon-server contributors
//! ```
//!
//! Only a line the file's reader needs first may precede them: a `#!` line,
//! a Python encoding line, an HTML doctype, a template's `{% extends %}`.
//! A Lean file states them as Lean's own files do, as the two lines of a
//! block comment that `/-` opens on line 1.
//!
//! A source file is one a person writes as a program: Rust, Python, shell,
//! C, JavaScript, TypeScript, Go, SQL, CodeQL, TLA+, Lean, CSS and SCSS, HTML
//! pages and templates, Dockerfiles, and any other file that starts with
//! `#!`.
//! Documentation, configuration (`.toml`, `.yml`, `.conf`), data and test
//! fixtures are not; `EXCLUDED` names the source files that are left out
//! and says why.
//!
//! The expression is the workspace's `license` in Cargo.toml, and the holder
//! is the one LICENSE-MIT names, so a relicence cannot leave the files
//! claiming the old terms.

use std::io::Read;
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

/// How a comment line of a file type opens and closes.
type Comment = (&'static str, &'static str);

const SLASHES: Comment = ("// ", "");
const HASH: Comment = ("# ", "");

/// Each source file type by the end of its name, and its comment.
const BY_SUFFIX: &[(&str, Comment)] = &[
    (".rs", SLASHES),
    (".js", SLASHES),
    (".ts", SLASHES),
    (".go", SLASHES),
    (".scss", SLASHES),
    (".ql", SLASHES),
    (".qll", SLASHES),
    (".py", HASH),
    (".sh", HASH),
    (".Dockerfile", HASH),
    ("/Dockerfile", HASH),
    (".sql", ("-- ", "")),
    (".css", ("/* ", " */")),
    (".c", ("/* ", " */")),
    (".h", ("/* ", " */")),
    (".tla", ("\\* ", "")),
    (".lean", LEAN),
];

/// A Lean file's statements are whole lines inside the block comment that
/// `LEAN_OPEN` opens on line 1.
const LEAN: Comment = ("", "");
const LEAN_OPEN: &str = "/-";

/// The site's templates are Tera, whose comment leaves nothing in a page;
/// any other `.html` is a page served as written.
const TEMPLATES: &str = "website/templates/";
const TERA: Comment = ("{# ", " #}");
const HTML: Comment = ("<!-- ", " -->");

/// Source files that do not carry the header: a path, or with a final `/`
/// every path under it, and why.
const EXCLUDED: &[(&str, &str)] = &[
    (
        "crates/vcon-server/tests/data/",
        "test fixtures: `pg_dump` output and stored bytes of past releases, \
         which the tests read as they were written",
    ),
    (
        ".github/images/",
        "each published CI image is labelled with the sha256 of its \
         Dockerfile (scripts/ci_images.py): a header is a rebuild and a new \
         digest for every image",
    ),
    (
        ".github/codeql/rust/CleartextLogging.ql",
        "CodeQL's own query, copied from its bundle (upstream.sha256): \
         GitHub's copyright, under its MIT licence",
    ),
    (
        ".github/codeql/rust/CleartextLoggingQuery.qll",
        "the flow configuration of CodeQL's own query, copied from its \
         bundle: GitHub's copyright, under its MIT licence",
    ),
];

/// Whether `path` is one of the `EXCLUDED`.
fn excluded(path: &str) -> bool {
    EXCLUDED.iter().any(|(rule, _)| {
        if rule.ends_with('/') {
            path.starts_with(rule)
        } else {
            path == *rule
        }
    })
}

/// The comment the header of the file at `path` is written in, or `None`
/// for a file that is not a source file. `shebang` says whether the file
/// starts with `#!`, and is asked only for a name no type claims.
fn comment_of(path: &str, shebang: impl FnOnce() -> bool) -> Option<Comment> {
    if path.ends_with(".html") {
        return Some(if path.starts_with(TEMPLATES) {
            TERA
        } else {
            HTML
        });
    }
    let named = format!("/{path}");
    BY_SUFFIX
        .iter()
        .find(|(suffix, _)| named.ends_with(suffix))
        .map(|(_, comment)| *comment)
        .or_else(|| shebang().then_some(HASH))
}

/// The two lines a source file with this comment carries.
fn header((open, close): Comment) -> [String; 2] {
    [
        format!("{open}SPDX-License-Identifier: {LICENSE}{close}"),
        format!("{open}SPDX-FileCopyrightText: {HOLDER}{close}"),
    ]
}

/// How many lines of the file at `path` come before its header: the ones
/// whose reader takes them only from the top.
fn lines_before(path: &str, text: &str) -> usize {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default();
    if path.ends_with(".lean") {
        return 1;
    }
    if path.ends_with(".html") {
        let doctype = first
            .get(..9)
            .is_some_and(|s| s.eq_ignore_ascii_case("<!doctype"));
        return usize::from(doctype || first.starts_with("{% extends "));
    }
    // `#![` opens a Rust inner attribute, not an interpreter line.
    let shebang = usize::from(first.starts_with("#!") && !first.starts_with("#!["));
    let next = if shebang == 1 {
        lines.next().unwrap_or_default()
    } else {
        first
    };
    // PEP 263: `# -*- coding: utf-8 -*-`, on line 1 or 2.
    let encoding = path.ends_with(".py")
        && next.starts_with('#')
        && (next.contains("coding:") || next.contains("coding="));
    shebang + usize::from(encoding)
}

/// What is wrong with the opening of `text`, the file at `path`, or `None`
/// if it opens with the header. Each line must be the statement whole, so an
/// expression that only starts the same way (`MIT OR Apache-2.0 WITH x`)
/// does not pass.
fn header_problem(path: &str, comment: Comment, text: &str) -> Option<String> {
    let [license, copyright] = header(comment);
    let before = lines_before(path, text);
    if path.ends_with(".lean") {
        let opening = text.lines().next().unwrap_or_default();
        if opening != LEAN_OPEN {
            return Some(format!("line 1 is `{opening}`, not `{LEAN_OPEN}`"));
        }
    }
    let mut lines = text.lines().skip(before);
    let first = lines.next().unwrap_or_default();
    let second = lines.next().unwrap_or_default();
    if first != license {
        return Some(format!("line {} is `{first}`, not `{license}`", before + 1));
    }
    if second != copyright {
        return Some(format!(
            "line {} is `{second}`, not `{copyright}`",
            before + 2
        ));
    }
    None
}

/// Whether the file starts with `#!`.
fn starts_with_shebang(file: &Path) -> bool {
    let mut two = [0u8; 2];
    std::fs::File::open(file)
        .and_then(|mut f| f.read_exact(&mut two))
        .is_ok_and(|()| &two == b"#!")
}

/// Every tracked source file that is not excluded, with its comment.
fn source_files(root: &Path) -> Vec<(String, Comment)> {
    tracked::tracked_files(root)
        .into_iter()
        .filter(|path| !excluded(path))
        .filter_map(|path| {
            let comment = comment_of(&path, || starts_with_shebang(&root.join(&path)))?;
            Some((path, comment))
        })
        .collect()
}

#[test]
fn every_source_file_names_its_licence_and_copyright_holder() {
    let root = root();
    let files = source_files(&root);
    // The listing found each kind: a rule over no files passes anything.
    for (kind, least) in [
        (".rs", 400),
        (".py", 100),
        (".sh", 30),
        (".js", 25),
        (".sql", 20),
        (".html", 10),
        ("", 620),
    ] {
        let found = files.iter().filter(|(p, _)| p.ends_with(kind)).count();
        assert!(
            found >= least,
            "only {found} `*{kind}` source files found; the tree holds at least {least}. \
             Is the listing broken?"
        );
    }
    let failures: Vec<String> = files
        .iter()
        .filter_map(|(path, comment)| {
            let text =
                std::fs::read(root.join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"));
            header_problem(path, *comment, &String::from_utf8_lossy(&text)).map(|p| {
                let [license, copyright] = header(*comment);
                format!("  {path}: {p}\n    wants:\n    {license}\n    {copyright}")
            })
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} source files do not open with the licence and copyright lines \
         (OpenSSF Gold license_per_file / copyright_per_file):\n{}\n\n\
         Fix: put the two lines each file wants at its top, after only a `#!` \
         line, an encoding line, a doctype or `{{% extends %}}`.",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
}

/// An exclusion that matches nothing has outlived its file, and one that
/// matches a file of no source type never applied.
#[test]
fn every_exclusion_still_names_a_tracked_source_file() {
    let root = root();
    let files = tracked::tracked_files(&root);
    for (rule, why) in EXCLUDED {
        assert!(!why.is_empty(), "{rule} is excluded without a reason");
        let matched = files.iter().any(|path| {
            (path == rule || (rule.ends_with('/') && path.starts_with(rule)))
                && comment_of(path, || false).is_some()
        });
        assert!(
            matched,
            "EXCLUDED's `{rule}` matches no tracked source file"
        );
    }
}

#[test]
fn each_file_type_gets_its_own_comment_and_other_files_none() {
    let cases: [(&str, bool, Option<Comment>); 19] = [
        ("crates/vcon/src/lib.rs", false, Some(SLASHES)),
        ("scripts/check_style.py", true, Some(HASH)),
        ("scripts/cnsa2-pins.sh", false, Some(HASH)),
        (".githooks/pre-commit", true, Some(HASH)),
        (".clusterfuzzlite/Dockerfile", false, Some(HASH)),
        ("a/perf.Dockerfile", false, Some(HASH)),
        ("Dockerfile", false, Some(HASH)),
        ("console-tests/tests/a11y.spec.js", false, Some(SLASHES)),
        ("a/schema_v1.sql", false, Some(("-- ", ""))),
        ("a/console.css", false, Some(("/* ", " */"))),
        ("a/hangup.c", false, Some(("/* ", " */"))),
        ("a/vcon.h", false, Some(("/* ", " */"))),
        ("docs/formal/AuditChain.tla", false, Some(("\\* ", ""))),
        ("formal/lean/Oracle.lean", false, Some(LEAN)),
        ("website/templates/base.html", false, Some(TERA)),
        ("crates/vcon-server/console/index.html", false, Some(HTML)),
        ("README.md", false, None),
        ("Cargo.toml", false, None),
        ("a/NotADockerfile", false, None),
    ];
    for (path, shebang, want) in cases {
        assert_eq!(comment_of(path, || shebang), want, "{path}");
    }
    assert!(
        excluded("crates/vcon-server/tests/data/formats-postgres/0.4.6/dump.sql"),
        "every path under an excluded directory is excluded"
    );
    assert!(
        excluded(".github/codeql/rust/CleartextLogging.ql"),
        "a path named whole is excluded"
    );
    assert!(
        !excluded(".github/codeql/rust/VconUuid.qll"),
        "its neighbour, written here, is not"
    );
    assert!(
        !excluded("crates/vcon-server/tests/data.rs"),
        "nor a file beside an excluded directory"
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
    let problem = |text: &str| header_problem("a.rs", SLASHES, text);
    let [license, copyright] = header(SLASHES);
    let good = format!("{license}\n{copyright}\n//! Docs.\n");
    assert_eq!(problem(&good), None, "the header itself passes");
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
        (
            "a doc line before the header",
            format!("//! Docs.\n{license}\n{copyright}\n"),
        ),
        (
            "an inner attribute before the header",
            format!("#![allow(dead_code)]\n{license}\n{copyright}\n"),
        ),
    ];
    for (what, text) in cases {
        assert!(problem(&text).is_some(), "{what} must be refused");
    }
}

/// The lines that may come first, each only where its reader needs it.
#[test]
fn the_header_follows_only_the_lines_that_must_come_first() {
    let [hash_l, hash_c] = header(HASH);
    let hash = format!("{hash_l}\n{hash_c}\n");
    let [html_l, html_c] = header(HTML);
    let [tera_l, tera_c] = header(TERA);
    let accepted = [
        (
            "a.sh",
            HASH,
            format!("#!/usr/bin/env bash\n{hash}set -eu\n"),
        ),
        ("a.sh", HASH, format!("{hash}set -eu\n")),
        ("a.py", HASH, format!("#!/usr/bin/env python3\n{hash}")),
        (
            "a.py",
            HASH,
            format!("#!/usr/bin/env python3\n# -*- coding: utf-8 -*-\n{hash}"),
        ),
        (
            "a.py",
            HASH,
            format!("# vim: set fileencoding=utf-8 :\n{hash}"),
        ),
        ("hook", HASH, format!("#!/bin/sh\n{hash}")),
        (
            "a.html",
            HTML,
            format!("<!DOCTYPE html>\n{html_l}\n{html_c}\n"),
        ),
        ("a.html", HTML, format!("{html_l}\n{html_c}\n<p>\n")),
        (
            "website/templates/a.html",
            TERA,
            format!("{{% extends \"base.html\" %}}\n{tera_l}\n{tera_c}\n"),
        ),
        ("a.css", ("/* ", " */"), {
            let [l, c] = header(("/* ", " */"));
            format!("{l}\n{c}\n:root {{}}\n")
        }),
        ("a.lean", LEAN, {
            let [l, c] = header(LEAN);
            format!("/-\n{l}\n{c}\n-/\nimport A\n")
        }),
    ];
    for (path, comment, text) in accepted {
        assert_eq!(header_problem(path, comment, &text), None, "{path}: {text}");
    }
    let [lean_l, lean_c] = header(LEAN);
    let refused = [
        (
            "Lean statements outside a comment",
            "a.lean",
            LEAN,
            format!("{lean_l}\n{lean_c}\nimport A\n"),
        ),
        (
            "Lean statements under a line that opens no comment",
            "a.lean",
            LEAN,
            format!("import A\n{lean_l}\n{lean_c}\n-/\n"),
        ),
        (
            "a comment before the header",
            "a.sh",
            HASH,
            format!("# About.\n{hash}"),
        ),
        (
            "two lines before the header",
            "a.sh",
            HASH,
            format!("#!/bin/sh\nset -eu\n{hash}"),
        ),
        (
            "an encoding line in a shell script",
            "a.sh",
            HASH,
            format!("# coding: utf-8\n{hash}"),
        ),
        (
            "markup before the header",
            "a.html",
            HTML,
            format!("<html>\n{html_l}\n{html_c}\n"),
        ),
        (
            "another type's comment",
            "a.html",
            HTML,
            format!("<!doctype html>\n{tera_l}\n{tera_c}\n"),
        ),
        (
            "an unclosed comment",
            "a.css",
            ("/* ", " */"),
            "/* SPDX-License-Identifier: MIT OR Apache-2.0\n\
             /* SPDX-FileCopyrightText: The vcon-server contributors */\n"
                .to_owned(),
        ),
    ];
    for (what, path, comment, text) in refused {
        assert!(
            header_problem(path, comment, &text).is_some(),
            "{what} must be refused"
        );
    }
}
