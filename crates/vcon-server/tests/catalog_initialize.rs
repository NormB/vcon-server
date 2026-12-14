// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon_server::catalog::initialize`: SQLite's (and so SQLCipher's)
//! one-time set-up, which the binary runs on its main thread before any
//! other thread starts.
//!
//! SQLCipher's set-up initializes its OpenSSL provider: about 280 KiB of
//! tables (error strings, the method store, names). Done at the first
//! tenant open, on a runtime thread, it landed in a secondary malloc arena
//! in some runs and in the main one in others, and the perf gate's
//! heap-growth count (mprotects) moved by about 70 between runs of one
//! binary (gdb trace of the gate's base and list workloads, main a910bc9).
//!
//! Whether SQLite is initialized is seen through its own rule:
//! `sqlite3_config` answers SQLITE_OK before `sqlite3_initialize` and
//! SQLITE_MISUSE after it. Each check runs this binary again as a child
//! running only [`CHILD_TEST`], so no other test of this process has
//! touched SQLite first: libtest runs tests in parallel in one process.

use std::process::Command;

const CHILD_TEST: &str = "child_initializes_the_catalog_library";
const CHILD_DOES: &str = "VCON_TEST_CATALOG_INITIALIZE";

/// `sqlite3_config(SQLITE_CONFIG_MEMSTATUS, 1)`, which SQLite takes only
/// before it is initialized. (SQLITE_CONFIG_LOG would not do: SQLite takes
/// it at any time, so it answered SQLITE_OK after initialize too.) Only the
/// child process asks it.
fn config_answer() -> i32 {
    // SAFETY: SQLITE_CONFIG_MEMSTATUS takes one int.
    unsafe {
        rusqlite::ffi::sqlite3_config(
            rusqlite::ffi::SQLITE_CONFIG_MEMSTATUS,
            std::ffi::c_int::from(1_i8),
        )
    }
}

/// The page cache's slots in use now (SQLITE_STATUS_PAGECACHE_USED): pages
/// SQLite took from the buffer `initialize` gave it, not from malloc.
fn page_cache_slots_used() -> i32 {
    let (mut now, mut most) = (0, 0);
    // SAFETY: both pointers are to live ints; the last argument only asks
    // that the high-water mark be kept.
    let rc = unsafe {
        rusqlite::ffi::sqlite3_status(
            rusqlite::ffi::SQLITE_STATUS_PAGECACHE_USED,
            &raw mut now,
            &raw mut most,
            0,
        )
    };
    assert_eq!(rc, rusqlite::ffi::SQLITE_OK, "sqlite3_status");
    now
}

/// Writes 200 rows of 1 KiB through a fresh connection and answers the
/// page cache's slots in use while it is open.
fn slots_used_by_a_write() -> i32 {
    let dir = tempfile::tempdir().expect("a directory");
    let conn = rusqlite::Connection::open(dir.path().join("pages.db")).expect("opens");
    conn.execute_batch("CREATE TABLE t (x BLOB)")
        .expect("a table");
    for _ in 0..200 {
        conn.execute("INSERT INTO t VALUES (zeroblob(1024))", [])
            .expect("a row");
    }
    page_cache_slots_used()
}

/// Runs in the child only: reports SQLite's answers before and after
/// `initialize`, and the page cache's slots a write used, on stdout as
/// `before=<rc> after=<rc> initialized=<ok> slots=<used>`.
#[test]
fn child_initializes_the_catalog_library() {
    if std::env::var_os(CHILD_DOES).is_none() {
        return;
    }
    let before = config_answer();
    let initialized = vcon_server::catalog::initialize().is_ok();
    let after = config_answer();
    let slots = slots_used_by_a_write();
    println!("before={before} after={after} initialized={initialized} slots={slots}");
}

fn child() -> String {
    let exe = std::env::current_exe().expect("this test binary");
    let out = Command::new(exe)
        .args([CHILD_TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_DOES, "1")
        .output()
        .expect("the child runs");
    assert!(out.status.success(), "the child: {out:?}");
    let stdout = String::from_utf8(out.stdout).expect("UTF-8");
    // libtest prints the test's name on the line the report starts on.
    stdout
        .lines()
        .find_map(|line| line.find("before=").map(|at| line[at..].to_owned()))
        .unwrap_or_else(|| panic!("the child's report: {stdout}"))
}

/// The child's report, split into its `name=value` fields.
fn fields(report: &str) -> std::collections::BTreeMap<String, String> {
    report
        .split_whitespace()
        .filter_map(|field| field.split_once('='))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

#[test]
fn initialize_sets_up_sqlite_in_a_process_that_has_not() {
    let report = fields(&child());
    assert_eq!(
        (
            report["before"].as_str(),
            report["after"].as_str(),
            report["initialized"].as_str()
        ),
        (
            rusqlite::ffi::SQLITE_OK.to_string().as_str(),
            rusqlite::ffi::SQLITE_MISUSE.to_string().as_str(),
            "true"
        ),
        "SQLite took the setting before and refused it after: it was set up"
    );
}

/// SQLite serves pages from the buffer `initialize` gives it: a write's
/// pages are page-cache slots, not malloc blocks. So page-cache growth
/// never grows a malloc arena (it moved between the main arena and a
/// secondary one between runs of one binary, perf gate, main a910bc9).
#[test]
fn initialize_gives_sqlite_its_page_cache() {
    let report = fields(&child());
    let slots: i64 = report["slots"].parse().expect("a number");
    assert!(
        slots > 0,
        "a write's pages came from the buffer: {report:?}"
    );
    assert!(
        slots <= i64::try_from(vcon_server::catalog::PAGE_CACHE_SLOTS).expect("fits"),
        "no more slots than the buffer has: {report:?}"
    );
}

#[test]
fn initialize_twice_is_fine() {
    assert!(vcon_server::catalog::initialize().is_ok(), "first");
    assert!(vcon_server::catalog::initialize().is_ok(), "again");
}
