// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! How much unsafe code each file has, so that a new piece is a decision.
//!
//! What is counted is each place where a person, not the compiler, answers
//! for memory: a block, an `impl` of an unsafe trait, and a list of foreign
//! functions. An unsafe `fn` states what it needs and is not counted; each
//! call of it is a block.
//!
//! For what is shipped, the list is the table of the security page, with the
//! reason of each file. For tests and fuzz targets it is [`TESTS`]. A count
//! that differs fails, in both directions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[path = "support/page_table.rs"]
mod page_table;
#[path = "support/tracked.rs"]
mod tracked;

const PAGE: &str = "website/content/docs/security.md";
const HEADING: &str = "## Unsafe code";

/// The unsafe code of tests, by file: how many places, and what for.
const TESTS: &[(&str, usize, &str)] = &[
    (
        "crates/vcon-capi/src/tests.rs",
        19,
        "calls the C interface as C does",
    ),
    (
        "crates/vcon-capi/tests/verdicts.rs",
        5,
        "calls the C interface as C does",
    ),
    (
        "crates/vcon-server/src/catalog.rs",
        5,
        "walks the statements of an SQLite connection",
    ),
    (
        "crates/vcon-server/src/envelope/locked.rs",
        5,
        "a page on the heap, and one read as it is released",
    ),
    (
        "crates/vcon-server/src/envelope/proofs.rs",
        2,
        "the state of a model, for Kani",
    ),
    (
        "crates/vcon-server/src/store/group_tests.rs",
        5,
        "an allocator that counts",
    ),
    (
        "crates/vcon-server/tests/catalog_initialize.rs",
        2,
        "asks SQLite whether it is set up, and for its page cache",
    ),
    (
        "crates/vcon-server/tests/catalog_temp.rs",
        1,
        "sets a variable of this process",
    ),
    (
        "crates/vcon-server/tests/key_memory.rs",
        2,
        "maps a page that core dumps leave out",
    ),
    (
        "crates/vcon-server/tests/sealed_backups.rs",
        2,
        "wait4, for the memory a child took",
    ),
    (
        "crates/vcon-server/tests/serve.rs",
        1,
        "sets a limit between fork and exec",
    ),
    (
        "crates/vcon-server/tests/tui_terminal.rs",
        2,
        "takes and leaves a terminal between fork and exec",
    ),
    (
        "fuzz/fuzz_targets/capi_check.rs",
        4,
        "calls the C interface as C does",
    ),
    (
        "fuzz/fuzz_targets/http_request.rs",
        1,
        "atexit, to remove a directory",
    ),
];

type Census = BTreeMap<String, usize>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

/// How many of the counted places `line` opens.
fn places(line: &str) -> usize {
    const WORD: &str = "unsafe";
    if line.trim_start().starts_with("//") {
        return 0;
    }
    line.match_indices(WORD)
        .filter(|(at, _)| {
            let rest = &line[at + WORD.len()..];
            rest.starts_with(" {")
                || rest.starts_with(" impl")
                || (rest.starts_with(" extern") && !rest.contains(" fn "))
        })
        .count()
}

/// The counted places of a source file: outside its tests, and in them. The
/// tree is formatted, so an item of a file starts and ends at the first
/// column, and one under `#[cfg(test)]` ends at the first unindented line
/// that ends in `;` or `}`.
fn count(text: &str) -> (usize, usize) {
    let (mut shipped, mut tests) = (0, 0);
    let mut in_test = false;
    for line in text.lines() {
        in_test |= line.starts_with("#[cfg(test)]") || line.starts_with("#[cfg(all(test,");
        *(if in_test { &mut tests } else { &mut shipped }) += places(line);
        let unindented = !line.starts_with([' ', '/']);
        if unindented && line.ends_with([';', '}']) {
            in_test = false;
        }
    }
    (shipped, tests)
}

/// Whether nothing of the file at `path` is in what is shipped: a test, a
/// fuzz target or a proof.
fn test_only(path: &str) -> bool {
    path.starts_with("fuzz/")
        || path.contains("/tests/")
        || path.contains("/examples/")
        || ["/tests.rs", "_tests.rs", "/proofs.rs"]
            .iter()
            .any(|end| path.ends_with(end))
}

/// The files of the repository that have unsafe code: what is shipped, and
/// the tests.
fn census() -> (Census, Census) {
    let (mut shipped, mut tests) = (Census::new(), Census::new());
    for path in tracked::tracked_files(&root()) {
        if !path.ends_with(".rs") {
            continue;
        }
        let (mut outside, mut inside) = count(&read(&path));
        if test_only(&path) {
            (outside, inside) = (0, outside + inside);
        }
        if outside > 0 {
            shipped.insert(path.clone(), outside);
        }
        if inside > 0 {
            tests.insert(path, inside);
        }
    }
    (shipped, tests)
}

#[test]
fn the_security_page_lists_the_unsafe_code_that_is_shipped() {
    let page = read(PAGE);
    let rows = page_table::table(&page, HEADING).expect("the page has the table");
    let mut listed = Census::new();
    for row in &rows[1..] {
        let [file, places, why] = row.as_slice() else {
            panic!("a row has a file, a number and a reason: {row:?}");
        };
        assert!(!why.is_empty(), "{file}: the row says why it stays");
        let file = format!("crates/{}", file.trim_matches('`'));
        listed.insert(file, places.parse().expect("a number of places"));
    }
    let (shipped, _) = census();
    assert_eq!(
        shipped, listed,
        "the tree (left) and the table of {PAGE} (right): write no new unsafe code where a safe \
         call does; where none does, say why there"
    );
    let sum = format!(
        "{} places in {} files",
        shipped.values().sum::<usize>(),
        shipped.len()
    );
    assert!(page.contains(&sum), "{PAGE} says {sum:?}");
}

#[test]
fn the_unsafe_code_of_tests_is_listed() {
    let listed: Census = TESTS
        .iter()
        .map(|&(file, places, _)| (file.to_owned(), places))
        .collect();
    let (_, tests) = census();
    assert_eq!(tests, listed, "the tree (left) and TESTS (right)");
}

/// AddressSanitizer replaces the C library's mlock, munlock, mlockall and
/// munlockall with calls that do nothing. rustix makes the system calls
/// itself, so a program under the sanitizer would lock its terabytes of
/// shadow memory and starve the host it runs on.
#[test]
fn memory_is_locked_through_the_c_library_alone() {
    // Written apart, or this file would be found.
    let module = concat!("rustix::", "mm");
    let raw: Vec<String> = tracked::tracked_files(&root())
        .into_iter()
        .filter(|path| path.ends_with(".rs") && read(path).contains(module))
        .collect();
    assert!(
        raw.is_empty(),
        "{raw:?} use {module}: call libc's functions"
    );
    let envelope = read("crates/vcon-server/src/envelope.rs");
    assert!(
        envelope.contains("libc::mlockall("),
        "all memory is locked at start"
    );
}

#[test]
fn each_kind_of_place_is_counted_and_nothing_else() {
    // Written apart, or this file would count itself.
    let word = "unsafe";
    for (line, expected) in [
        (format!("    let n = {word} {{ read(p) }};"), 1),
        (format!("    f({word} {{ a() }}, {word} {{ b() }});"), 2),
        (format!("{word} impl Send for Page {{}}"), 1),
        (format!("{word} extern \"C\" {{"), 1),
        (format!("pub {word} extern \"C\" fn vcon_free() {{"), 0),
        (format!("{word} fn unmap() {{"), 0),
        (format!("#[{word}(no_mangle)]"), 0),
        (format!("#![deny({word}_code)]"), 0),
        (format!("    // not {word} {{ here }}"), 0),
    ] {
        assert_eq!(places(&line), expected, "{line}");
    }
}

#[test]
fn an_item_under_cfg_test_is_a_test_and_the_one_after_it_is_not() {
    let block = concat!("unsafe", " { f() };");
    let text = format!(
        "fn a() {{\n    {block}\n}}\n\n#[cfg(test)]\n#[expect(\n    dead_code\n)]\nmod tests {{\n    \
         fn b() {{\n        {block}\n    }}\n}}\n\nfn c() {{\n    {block}\n}}\n\n#[cfg(test)]\n\
         mod more;\n\nfn d() {{\n    {block}\n}}\n"
    );
    assert_eq!(count(&text), (3, 1), "a, c and d are shipped, b is a test");
}
