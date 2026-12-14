// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon_server::runtime::limit_malloc_arenas` and the rule for when the
//! binary sets it.
//!
//! The server locks all of its memory, and each glibc malloc arena past the
//! main one reserves 64 MiB that the lock counts. Each test that counts arenas
//! runs this binary again as a child running only [`CHILD_TEST`], so the
//! arenas it counts are its own threads' and no other test's: tests run in
//! parallel here; the child still runs on libtest's thread, so it reports the
//! arenas made before it asked for the limit. The tests that count arenas
//! are named `glibc_malloc_`: AddressSanitizer replaces glibc's malloc with
//! its own allocator, whose `mallopt` refuses the limit and whose shadow
//! memory is mapped the same way, so .github/workflows/sanitizers.yml leaves
//! `glibc_malloc_` tests out; the plain test job runs them. An arena's reservation is an anonymous mapping with no
//! access (`---p` in /proc/self/maps) of tens of MiB; no other mapping of the
//! child has that shape.

use std::ffi::OsStr;
use std::process::Command;
use std::sync::{Arc, Barrier};

use vcon_server::runtime::{MALLOC_ARENAS, limit_malloc_arenas, operator_set_arenas};

const CHILD_TEST: &str = "child_counts_its_arenas";
const CHILD_DOES: &str = "VCON_TEST_MALLOC_ARENAS";

/// The threads each child starts, all allocating at once.
const THREADS: usize = 16;

/// Bytes past which a no-access anonymous mapping is an arena's reserve:
/// half of glibc's 64 MiB heap, far above any guard page.
const RESERVE_FLOOR: u64 = 32 << 20;

/// Arena reservations (past the main arena) in this process now.
fn arena_reserves() -> usize {
    let maps = std::fs::read_to_string("/proc/self/maps").expect("this process's maps");
    maps.lines()
        .filter(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() != 5 || fields[1] != "---p" {
                return false;
            }
            let (start, end) = fields[0].split_once('-').expect("a range");
            let size = u64::from_str_radix(end, 16).expect("hex")
                - u64::from_str_radix(start, 16).expect("hex");
            size >= RESERVE_FLOOR
        })
        .count()
}

/// What a child saw.
#[derive(Debug)]
struct Seen {
    /// Arena reservations before the limit was asked for. libtest runs the
    /// child test on a thread of its own, which made its arena at its first
    /// allocation; `serve` asks for the limit in `main`, before any thread.
    before: usize,
    /// Arena reservations while all [`THREADS`] threads held an allocation.
    after: usize,
    /// What `limit_malloc_arenas` answered.
    took: bool,
}

/// Whether the threads made no arena past what a limit of `limit` (the
/// main arena counted) allows, beside those made before it was asked for.
fn within(seen: &Seen, limit: usize) -> bool {
    seen.after <= seen.before.max(limit - 1)
}

/// Runs the child with `limit` ("none" or a number) and reads what it saw.
fn child(limit: &str) -> Seen {
    let out = Command::new(std::env::current_exe().expect("this test's own path"))
        .args([CHILD_TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_DOES, limit)
        .env_remove("MALLOC_ARENA_MAX")
        .env_remove("GLIBC_TUNABLES")
        .output()
        .expect("the child runs");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "the child failed: {:?}; stdout {said:?}; stderr {:?}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let line = said
        .lines()
        .find_map(|l| {
            l.find("arenas before=")
                .map(|at| &l[at + "arenas ".len()..])
        })
        .unwrap_or_else(|| panic!("the child said no arenas line: {said:?}"));
    let fields: Vec<&str> = line.split(' ').collect();
    assert_eq!(fields.len(), 3, "before, after, took: {line:?}");
    let count = |field: &str, key: &str| -> usize {
        field
            .strip_prefix(key)
            .unwrap_or_else(|| panic!("{key} in {line:?}"))
            .parse()
            .expect("a count")
    };
    Seen {
        before: count(fields[0], "before="),
        after: count(fields[1], "after="),
        took: fields[2] == "took=true",
    }
}

/// The child: sets the limit if asked, then has every thread allocate and
/// hold, and counts the reservations while they hold.
#[test]
fn child_counts_its_arenas() {
    let Ok(limit) = std::env::var(CHILD_DOES) else {
        return;
    };
    let before = arena_reserves();
    let took = match limit.as_str() {
        "none" => false,
        n => limit_malloc_arenas(n.parse().expect("a number")),
    };
    let all = Arc::new(Barrier::new(THREADS + 1));
    let counted = Arc::new(Barrier::new(THREADS + 1));
    let threads: Vec<_> = (0..THREADS)
        .map(|i| {
            let (all, counted) = (all.clone(), counted.clone());
            std::thread::spawn(move || {
                let held = std::hint::black_box(vec![u8::try_from(i).expect("small"); 4096]);
                all.wait();
                counted.wait();
                drop(held);
            })
        })
        .collect();
    all.wait();
    let after = arena_reserves();
    counted.wait();
    for thread in threads {
        thread.join().expect("the thread ends");
    }
    println!("arenas before={before} after={after} took={took}");
}

// Success.

#[test]
fn glibc_malloc_with_the_binarys_limit_sixteen_threads_share_at_most_one_arena_past_the_main_one() {
    let seen = child(&MALLOC_ARENAS.to_string());
    assert!(seen.took, "glibc took the limit: {seen:?}");
    assert!(
        within(&seen, usize::try_from(MALLOC_ARENAS).expect("small")),
        "{THREADS} threads made more arenas than {MALLOC_ARENAS} allow: {seen:?}"
    );
}

#[test]
fn glibc_malloc_a_limit_of_four_allows_at_most_three_arenas_past_the_main_one() {
    let seen = child("4");
    assert!(seen.took, "glibc took the limit: {seen:?}");
    assert!(within(&seen, 4), "more than 4 arenas: {seen:?}");
}

#[test]
fn the_binarys_limit_is_two_arenas() {
    assert_eq!(MALLOC_ARENAS, 2, "the limit the 2026-11-27 A/B chose");
}

// Failure.

#[test]
fn glibc_malloc_without_a_limit_the_threads_make_more_arenas_than_the_limit_allows() {
    // The control: the count sees arenas, so a low count above is the limit's.
    let seen = child("none");
    assert!(!seen.took, "no limit was asked for: {seen:?}");
    assert!(
        seen.after >= seen.before + 2,
        "{THREADS} threads made fewer than 2 arenas with glibc's own limit: {seen:?}"
    );
}

#[test]
fn an_operator_malloc_arena_max_is_left_as_set() {
    assert!(
        operator_set_arenas(Some(OsStr::new("8")), None),
        "MALLOC_ARENA_MAX names the operator's limit"
    );
}

#[test]
fn an_operator_arena_max_tunable_is_left_as_set() {
    for tunables in [
        "glibc.malloc.arena_max=8",
        "glibc.malloc.tcache_count=0:glibc.malloc.arena_max=4",
    ] {
        assert!(
            operator_set_arenas(None, Some(OsStr::new(tunables))),
            "GLIBC_TUNABLES={tunables}"
        );
    }
}

// Edge.

#[test]
fn glibc_malloc_a_limit_of_one_keeps_every_thread_on_the_main_arena() {
    let seen = child("1");
    assert!(seen.took, "glibc took the limit: {seen:?}");
    assert_eq!(
        seen.after, seen.before,
        "the threads made no arena: {seen:?}"
    );
}

#[test]
fn other_tunables_alone_leave_the_limit_to_the_binary() {
    for tunables in [
        "glibc.malloc.tcache_count=0",
        "glibc.malloc.arena_test=2",
        "",
    ] {
        assert!(
            !operator_set_arenas(None, Some(OsStr::new(tunables))),
            "GLIBC_TUNABLES={tunables:?}"
        );
    }
}

#[test]
fn neither_variable_leaves_the_limit_to_the_binary() {
    assert!(!operator_set_arenas(None, None), "nothing set");
}
