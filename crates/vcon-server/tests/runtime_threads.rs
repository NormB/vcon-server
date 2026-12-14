// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The thread bound of `vcon_server::runtime::build`, counted by the kernel.
//!
//! Each test runs this binary again as a child that runs only
//! [`CHILD_TEST`], so the child's thread count (`Threads:` in
//! /proc/self/status) holds nothing but the test harness's own two threads
//! and the runtime's: other tests, which run in parallel here, are not in
//! it. A thread is made before `spawn_blocking` returns, so the count read
//! right after a burst is exact, with no wait.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use vcon_server::runtime::{Threads, build};

/// The child test's name, and the variable that tells it what to run:
/// `workers,blocking,calls[,panics]`.
const CHILD_TEST: &str = "child_runs_one_burst";
const CHILD_DOES: &str = "VCON_TEST_RUNTIME_BURST";

/// Longer than any burst here takes, on a loaded host.
const WAIT: Duration = Duration::from_secs(60);

/// What the child measured.
#[derive(Debug, Default)]
struct Burst {
    /// Threads the runtime added before any blocking call.
    started: usize,
    /// Threads the runtime held right after every call was handed to it.
    after_burst: usize,
    /// The most calls running at once.
    most_at_once: usize,
    /// Calls that ran to their end.
    done: usize,
    /// Threads the runtime held after a second burst of the same size.
    after_second: usize,
}

/// Runs the child with `workers`, `blocking` and `calls`, the first
/// `panics` of which panic, and reads what it measured.
fn burst(workers: usize, blocking: usize, calls: usize, panics: usize) -> Burst {
    let out = Command::new(std::env::current_exe().expect("this test's own path"))
        .args([CHILD_TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_DOES, format!("{workers},{blocking},{calls},{panics}"))
        .output()
        .expect("the child runs");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "the child failed: {:?}; stdout {said:?}; stderr {:?}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    // libtest prints `test child_runs_one_burst ... ` before the line.
    let line = said
        .lines()
        .find_map(|l| l.find("burst started=").map(|at| &l[at + "burst ".len()..]))
        .unwrap_or_else(|| panic!("the child said no burst line: {said:?}"));
    let mut b = Burst::default();
    for field in line.split(' ') {
        let (key, value) = field.split_once('=').expect("key=value");
        let value: usize = value.parse().expect("a count");
        match key {
            "started" => b.started = value,
            "after_burst" => b.after_burst = value,
            "most_at_once" => b.most_at_once = value,
            "done" => b.done = value,
            "after_second" => b.after_second = value,
            other => panic!("the child said an unknown field {other:?}"),
        }
    }
    b
}

fn threads_now() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").expect("this process's status");
    status
        .lines()
        .find_map(|l| l.strip_prefix("Threads:"))
        .expect("a Threads line")
        .trim()
        .parse()
        .expect("a thread count")
}

fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !done() {
        assert!(
            Instant::now() < end,
            "{what} did not happen within {WAIT:?}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The child: one burst of held calls, then a second, printed as one line.
#[test]
fn child_runs_one_burst() {
    let Ok(spec) = std::env::var(CHILD_DOES) else {
        return;
    };
    let n: Vec<usize> = spec
        .split(',')
        .map(|v| v.parse().expect("a count"))
        .collect();
    let (workers, blocking, calls, panics) = (n[0], n[1], n[2], n[3]);
    let threads = Threads {
        workers: workers.try_into().expect("workers above 0"),
        blocking: blocking.try_into().expect("blocking above 0"),
    };
    let base = threads_now();
    let runtime = build(threads, "vcon-test").expect("the runtime starts");
    let started = threads_now() - base;

    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicUsize::new(0));
    let call = |i: usize| {
        let (gate, running, most, done) =
            (gate.clone(), running.clone(), most.clone(), done.clone());
        move || {
            let now = running.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(now, Ordering::SeqCst);
            let (open, opened) = &*gate;
            let mut is_open = open.lock().expect("gate");
            let end = Instant::now() + WAIT;
            while !*is_open && Instant::now() < end {
                is_open = opened.wait_timeout(is_open, WAIT).expect("gate").0;
            }
            drop(is_open);
            running.fetch_sub(1, Ordering::SeqCst);
            assert!(i >= panics, "call {i} panics, as the test asks");
            done.fetch_add(1, Ordering::SeqCst);
        }
    };
    let handles: Vec<_> = (0..calls)
        .map(|i| runtime.spawn_blocking(call(i)))
        .collect();
    let after_burst = threads_now() - base;
    let first = calls.min(blocking);
    until("the first calls' start", || {
        running.load(Ordering::SeqCst) >= first
    });
    {
        let (open, opened) = &*gate;
        *open.lock().expect("gate") = true;
        opened.notify_all();
    }
    runtime.block_on(async {
        for handle in handles {
            let _ = tokio::time::timeout(WAIT, handle)
                .await
                .expect("every call ends");
        }
    });
    let second: Vec<_> = (0..calls)
        .map(|i| runtime.spawn_blocking(call(i + panics)))
        .collect();
    let after_second = threads_now() - base;
    runtime.block_on(async {
        for handle in second {
            let _ = tokio::time::timeout(WAIT, handle)
                .await
                .expect("every call ends");
        }
    });
    println!(
        "burst started={started} after_burst={after_burst} most_at_once={} done={} after_second={after_second}",
        most.load(Ordering::SeqCst),
        done.load(Ordering::SeqCst) - calls,
    );
}

// Success.

#[test]
fn a_burst_of_four_times_the_bound_never_grows_past_workers_and_bound() {
    let b = burst(2, 3, 12, 0);
    assert_eq!(b.after_burst, 5, "2 workers and 3 blocking threads: {b:?}");
    assert_eq!(b.most_at_once, 3, "no more than 3 calls ran at once: {b:?}");
    assert_eq!(b.done, 12, "every queued call ran: {b:?}");
}

#[test]
fn the_runtime_starts_exactly_the_workers_asked_for() {
    let b = burst(3, 4, 0, 0);
    assert_eq!(b.started, 3, "3 workers and no blocking thread yet: {b:?}");
    assert_eq!(b.after_burst, 3, "no call, no blocking thread: {b:?}");
}

#[test]
fn a_long_queue_of_calls_all_run_on_the_bounded_threads() {
    let b = burst(1, 2, 40, 0);
    assert_eq!(b.after_burst, 3, "1 worker and 2 blocking threads: {b:?}");
    assert_eq!(b.most_at_once, 2, "two calls at once at most: {b:?}");
    assert_eq!(b.done, 40, "all 40 calls ran: {b:?}");
}

#[test]
fn a_second_burst_reuses_the_threads_and_adds_none_past_the_bound() {
    let b = burst(2, 3, 12, 0);
    assert!(
        b.after_second <= 5,
        "the second burst stays at 5 threads: {b:?}"
    );
}

// Failure.

#[test]
fn calls_that_panic_in_a_full_pool_leave_the_bound_and_the_others_running() {
    let b = burst(2, 2, 10, 3);
    assert_eq!(b.after_burst, 4, "2 workers and 2 blocking threads: {b:?}");
    assert!(b.most_at_once <= 2, "two calls at once at most: {b:?}");
    assert_eq!(b.done, 7, "the 7 calls that do not panic ran: {b:?}");
}

#[test]
fn a_panicking_call_does_not_let_the_second_burst_grow_past_the_bound() {
    let b = burst(1, 2, 6, 6);
    assert!(
        b.after_second <= 3,
        "1 worker and 2 blocking threads: {b:?}"
    );
}

#[test]
fn a_bound_of_one_whose_every_call_panics_keeps_its_one_thread() {
    let b = burst(1, 1, 5, 5);
    assert_eq!(b.after_burst, 2, "1 worker and 1 blocking thread: {b:?}");
    assert_eq!(b.done, 0, "every call panicked: {b:?}");
    assert!(b.after_second <= 2, "the next burst adds no thread: {b:?}");
}

// Edge.

#[test]
fn a_bound_of_one_runs_the_calls_one_at_a_time() {
    let b = burst(1, 1, 8, 0);
    assert_eq!(b.after_burst, 2, "1 worker and 1 blocking thread: {b:?}");
    assert_eq!(b.most_at_once, 1, "one call at a time: {b:?}");
    assert_eq!(b.done, 8, "all 8 calls ran: {b:?}");
}

#[test]
fn a_bound_above_the_burst_starts_only_the_threads_the_burst_needs() {
    let b = burst(2, 64, 5, 0);
    assert_eq!(
        b.after_burst, 7,
        "2 workers and one thread for each of 5 calls: {b:?}"
    );
    assert_eq!(b.most_at_once, 5, "all 5 ran at once: {b:?}");
}

#[test]
fn a_burst_exactly_the_bound_runs_all_at_once() {
    let b = burst(1, 4, 4, 0);
    assert_eq!(b.after_burst, 5, "1 worker and 4 blocking threads: {b:?}");
    assert_eq!(b.most_at_once, 4, "the 4 calls ran at once: {b:?}");
}
