// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The WAL checkpoint that follows a purge, while a reader holds the WAL:
//! a stop ends its wait, and so does its bound, and a checkpoint not made
//! is owed to the next purge.
//!
//! A reader on a second connection holds its snapshot until the test lets
//! it go, so the checkpoint finds the WAL busy for as long as the test
//! decides; no timing decides what a check sees. Each wait for a purge is
//! bounded, and the reader is let go when the test ends, also when a check
//! fails, so a purge that never returns fails the test instead of hanging
//! it.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration as Wait;

use time::Duration;

use super::Created;
use super::between::Between;
use super::purge::{CHECKPOINT_PATIENCE, Owed, PurgeReport};
use super::testing::vcon;
use super::tests::{Capture, Fixture, fixture};
use crate::backend::Checkpointed;
use crate::backend::local::after_try;
use crate::clock::Clock;
use crate::retention::Retention;
use crate::{catalog, envelope};

const DAY: Retention = Retention::Days(1);
const FIRST: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const SECOND: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc47";

/// How long a test waits for something that happens at once when the code
/// is right; reached only when it is not.
const BOUND: Wait = Wait::from_secs(20);

/// A stop test that is never asked: it fails the test if it is.
fn not_asked() -> bool {
    panic!("the stop test was asked")
}

// --- The rule after one try (backend::local::after_try) ---

/// `after_try` with a stop test answering `stop`, and how many times it
/// was asked.
fn tried(busy: bool, stop: bool, waited: Wait, patience: Wait) -> (Option<Checkpointed>, u32) {
    let asked = Cell::new(0);
    let stopping = || {
        asked.set(asked.get() + 1);
        stop
    };
    (after_try(busy, &stopping, waited, patience), asked.get())
}

#[test]
fn a_try_the_wal_lets_through_is_done() {
    assert_eq!(
        tried(false, false, Wait::ZERO, CHECKPOINT_PATIENCE),
        (Some(Checkpointed::Done), 0),
        "a try with no reader is done, and the stop is not asked"
    );
}

#[test]
fn a_try_the_wal_lets_through_is_done_while_stopping() {
    assert_eq!(
        tried(false, true, Wait::ZERO, CHECKPOINT_PATIENCE),
        (Some(Checkpointed::Done), 0),
        "a checkpoint made is made; the stop is not asked"
    );
}

#[test]
fn a_try_the_wal_lets_through_is_done_after_the_patience() {
    assert_eq!(
        tried(false, false, Wait::from_secs(60), Wait::from_secs(5)),
        (Some(Checkpointed::Done), 0),
        "a try that gets through after the patience is still done"
    );
}

#[test]
fn a_try_the_wal_lets_through_is_done_with_no_patience() {
    assert_eq!(
        tried(false, false, Wait::ZERO, Wait::ZERO),
        (Some(Checkpointed::Done), 0),
        "no patience still makes the first try"
    );
}

#[test]
fn a_busy_try_while_stopping_is_stopped() {
    assert_eq!(
        tried(true, true, Wait::ZERO, CHECKPOINT_PATIENCE),
        (Some(Checkpointed::Stopped), 1),
        "a busy try asks the stop once and ends on it"
    );
}

#[test]
fn a_busy_try_past_the_patience_is_busy() {
    assert_eq!(
        tried(true, false, Wait::from_secs(6), Wait::from_secs(5)),
        (Some(Checkpointed::Busy), 1),
        "a wait past the patience ends as busy"
    );
}

#[test]
fn a_busy_try_with_no_patience_is_busy_at_once() {
    assert_eq!(
        tried(true, false, Wait::ZERO, Wait::ZERO),
        (Some(Checkpointed::Busy), 1),
        "no patience ends at the first busy try"
    );
}

#[test]
fn a_busy_try_just_inside_the_patience_tries_again() {
    let patience = Wait::from_secs(5);
    assert_eq!(
        tried(true, false, patience - Wait::from_nanos(1), patience),
        (None, 1),
        "one nanosecond inside the patience tries again"
    );
}

#[test]
fn a_busy_try_at_the_patience_exactly_is_busy() {
    let patience = Wait::from_secs(5);
    assert_eq!(
        tried(true, false, patience, patience),
        (Some(Checkpointed::Busy), 1),
        "a wait of exactly the patience has lasted it"
    );
}

#[test]
fn a_stop_is_named_before_the_patience() {
    assert_eq!(
        tried(true, true, Wait::from_secs(60), Wait::from_secs(5)),
        (Some(Checkpointed::Stopped), 1),
        "a stop past the patience is reported as the stop"
    );
}

#[test]
fn a_busy_try_with_no_stop_asks_once_and_tries_again() {
    assert_eq!(
        tried(true, false, Wait::ZERO, CHECKPOINT_PATIENCE),
        (None, 1),
        "a busy try inside the patience asks the stop once and tries again"
    );
}

#[test]
fn a_busy_try_with_endless_patience_tries_again() {
    assert_eq!(
        tried(true, false, Wait::from_secs(3600), Wait::MAX),
        (None, 1),
        "the longest patience is never reached"
    );
}

#[test]
fn the_patience_is_the_catalogs_busy_timeout() {
    assert_eq!(
        CHECKPOINT_PATIENCE,
        catalog::BUSY_TIMEOUT,
        "one wait for every catalog call"
    );
    assert_eq!(
        CHECKPOINT_PATIENCE,
        Wait::from_secs(5),
        "the 5 seconds the docs and the changelog name"
    );
}

// --- Owed ---

#[test]
fn nothing_is_owed_at_first() {
    assert!(!Owed::default().owed(), "a new Store owes no checkpoint");
}

#[test]
fn a_checkpoint_made_owes_nothing() {
    let owed = Owed::default();
    let n = owed.want();
    owed.paid(n);
    assert!(!owed.owed(), "the checkpoint taken was made");
}

#[test]
fn a_later_checkpoint_made_pays_an_earlier_one() {
    let owed = Owed::default();
    let _first = owed.want();
    let second = owed.want();
    owed.paid(second);
    assert!(!owed.owed(), "the later checkpoint covers the earlier");
}

#[test]
fn a_checkpoint_not_made_is_owed() {
    let owed = Owed::default();
    let _ = owed.want();
    assert!(owed.owed(), "a checkpoint taken and not made is owed");
}

#[test]
fn an_earlier_checkpoint_made_does_not_pay_a_later_one() {
    // A purge committed after the earlier checkpoint's tries began, and its
    // own checkpoint was not made: the earlier one does not cover it.
    let owed = Owed::default();
    let first = owed.want();
    let _second = owed.want();
    owed.paid(first);
    assert!(owed.owed(), "the later checkpoint is still owed");
}

#[test]
fn a_stale_payment_does_not_undo_a_later_one() {
    let owed = Owed::default();
    let first = owed.want();
    let second = owed.want();
    owed.paid(second);
    owed.paid(first);
    assert!(
        !owed.owed(),
        "the earlier payment, late, owes nothing again"
    );
    let _third = owed.want();
    assert!(owed.owed(), "a new checkpoint is owed again");
}

#[test]
fn each_checkpoint_takes_a_higher_number() {
    let owed = Owed::default();
    let numbers: Vec<u64> = (0..4).map(|_| owed.want()).collect();
    assert!(
        numbers.windows(2).all(|w| w[0] < w[1]),
        "each number is higher than the last: {numbers:?}"
    );
    assert!(numbers[0] > 0, "zero is no checkpoint's number");
}

#[test]
fn paying_nothing_owes_nothing() {
    let owed = Owed::default();
    owed.paid(0);
    assert!(!owed.owed(), "paying number zero changes nothing");
}

// --- Between::now ---

#[test]
fn now_asks_before_any_item() {
    let asked = Cell::new(0);
    let test = || {
        asked.set(asked.get() + 1);
        true
    };
    let between = Between::new(&test);
    assert!(between.now(), "a stop before any item is seen");
    assert_eq!(asked.get(), 1, "the stop test is asked");
}

#[test]
fn now_answers_false_while_the_test_does() {
    let asked = Cell::new(0);
    let test = || {
        asked.set(asked.get() + 1);
        false
    };
    let between = Between::new(&test);
    assert!(!between.now(), "no stop at the first ask");
    assert!(!between.now(), "no stop at the second ask");
    assert_eq!(asked.get(), 2, "asked each time");
    assert!(!between.stopped(), "not stopped");
}

#[test]
fn once_stopped_now_asks_no_more() {
    let asked = Cell::new(0);
    let test = || {
        asked.set(asked.get() + 1);
        true
    };
    let between = Between::new(&test);
    between.stop();
    assert!(between.stop(), "the second item stops");
    assert!(between.now(), "now answers the stop already seen");
    assert_eq!(asked.get(), 1, "asked once");
}

#[test]
fn a_stop_now_stops_the_items_after() {
    let between = Between::new(&|| true);
    assert!(between.now(), "the stop is seen now");
    assert!(between.stopped(), "and recorded");
    assert!(between.stop(), "even the first item stops");
}

// --- The purge, with a reader holding the WAL ---

/// Stores a vCon under `uuid` and deletes it, so it is hidden and due for
/// purge two days later.
fn deleted(f: &Fixture, uuid: &str) {
    let (found, body) = vcon(uuid, "purged");
    let Ok(Created::New(_)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };
    f.store
        .delete(&f.caller, found.uuid, Retention::Years(7))
        .expect("deletes");
}

fn later(f: &Fixture, by: Duration) {
    f.clock.set(f.clock.now() + by);
}

/// A vCon due for purge: stored, deleted and two days old.
fn one_due(f: &Fixture, uuid: &str) {
    deleted(f, uuid);
    later(f, Duration::days(2));
}

fn wal_len(f: &Fixture) -> u64 {
    std::fs::metadata(f.dir.path().join("catalog.sqlite-wal"))
        .expect("WAL")
        .len()
}

fn busy_timeout(f: &Fixture) -> i64 {
    f.store
        .conn()
        .pragma_query_value(None, "busy_timeout", |r| r.get(0))
        .expect("busy timeout")
}

/// Lets the test's reader go when dropped.
struct LetGo(Option<mpsc::Sender<()>>);

impl LetGo {
    fn now(&mut self) {
        if let Some(go) = self.0.take() {
            let _ = go.send(());
        }
    }
}

impl Drop for LetGo {
    fn drop(&mut self) {
        self.now();
    }
}

/// A reader on a second connection that holds its snapshot, and so the
/// WAL, until it is let go; returned once it has read.
fn reader(f: &Fixture) -> (JoinHandle<()>, LetGo) {
    let path = f.dir.path().join("catalog.sqlite");
    let key = envelope::catalog_key(&f.store.tenant_key).expect("catalog key");
    let mut conn = catalog::open(&path, &key, "").expect("a second connection");
    let (reading, started) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let held = std::thread::spawn(move || {
        let tx = conn.transaction().expect("begin");
        let _: i64 = tx
            .query_row("SELECT count(*) FROM version", [], |r| r.get(0))
            .expect("reads");
        reading.send(()).expect("signal");
        let _ = released.recv_timeout(Wait::from_secs(120));
        drop(tx);
    });
    started.recv_timeout(BOUND).expect("the reader started");
    (held, LetGo(Some(release)))
}

/// Runs `purge` on a thread of its own while `go` holds the reader, and
/// answers whether it returned within `BOUND`, and what it returned. The
/// reader is let go after the wait either way, so a purge that waits for
/// it still ends and its answer is still read. `meanwhile` runs on this
/// thread while the purge does.
fn purged_while_held<T: Send>(
    go: &mut LetGo,
    purge: impl FnOnce() -> T + Send,
    meanwhile: impl FnOnce(),
) -> (bool, T) {
    std::thread::scope(|s| {
        let (done, finished) = mpsc::channel();
        let purging = s.spawn(move || {
            let answer = purge();
            let _ = done.send(());
            answer
        });
        meanwhile();
        let ended = finished.recv_timeout(BOUND).is_ok();
        go.now();
        (ended, purging.join().expect("the purge finished"))
    })
}

/// A patience longer than `BOUND`, so only a stop ends the wait in time.
const LONG: Wait = Wait::from_secs(120);

/// What every purge of one due version answers.
const ONE: Result<PurgeReport, super::StoreError> = Ok(PurgeReport { purged: 1 });
/// What a purge with nothing due answers.
const NONE: Result<PurgeReport, super::StoreError> = Ok(PurgeReport { purged: 0 });

#[test]
fn a_stop_ends_the_checkpoint_wait_while_a_reader_holds_the_wal() {
    let mut f = fixture();
    f.store.checkpoint_patience = LONG;
    one_due(&f, FIRST);
    let (held, mut go) = reader(&f);
    let stopping = AtomicBool::new(true);
    let (ended, purged) = purged_while_held(
        &mut go,
        || {
            f.store
                .purge_due_until(DAY, &|| stopping.load(Ordering::SeqCst))
        },
        || {},
    );
    held.join().expect("the reader finished");
    assert!(
        ended,
        "the purge returned within {BOUND:?} of a stop while a reader held the WAL"
    );
    assert_eq!(purged, ONE, "the version is purged");
    assert!(f.store.checkpoint.owed(), "the checkpoint is owed");
}

#[test]
fn a_stop_during_the_wait_ends_it() {
    let mut f = fixture();
    f.store.checkpoint_patience = LONG;
    one_due(&f, FIRST);
    let (held, mut go) = reader(&f);
    let (busy, waiting) = mpsc::channel();
    f.store.catalog.on_checkpoint_wait(busy);
    let stopping = AtomicBool::new(false);
    let (ended, purged) = purged_while_held(
        &mut go,
        || {
            f.store
                .purge_due_until(DAY, &|| stopping.load(Ordering::SeqCst))
        },
        || {
            waiting
                .recv_timeout(BOUND)
                .expect("the checkpoint waits for the reader");
            stopping.store(true, Ordering::SeqCst);
        },
    );
    held.join().expect("the reader finished");
    assert!(
        ended,
        "the purge returned once the stop came, the reader held"
    );
    assert_eq!(purged, ONE, "the version is purged");
    assert!(f.store.checkpoint.owed(), "the checkpoint is owed");
}

#[test]
fn the_wait_ends_at_its_bound_with_no_stop() {
    let mut f = fixture();
    f.store.checkpoint_patience = Wait::from_millis(50);
    one_due(&f, FIRST);
    let (held, mut go) = reader(&f);
    let (busy, waiting) = mpsc::channel();
    f.store.catalog.on_checkpoint_wait(busy);
    let (ended, purged) = purged_while_held(&mut go, || f.store.purge_due(DAY), || {});
    held.join().expect("the reader finished");
    assert!(ended, "the purge returned at its bound, the reader held");
    assert_eq!(purged, ONE, "the version is purged");
    assert!(
        waiting.try_recv().is_ok(),
        "the checkpoint waited and tried again within its bound"
    );
    assert!(f.store.checkpoint.owed(), "the checkpoint is owed");
}

#[test]
fn a_checkpoint_given_up_leaves_the_wal_and_is_owed() {
    let mut f = fixture();
    f.store.checkpoint_patience = Wait::ZERO;
    one_due(&f, FIRST);
    let (held, mut go) = reader(&f);
    let (ended, purged) = purged_while_held(&mut go, || f.store.purge_due(DAY), || {});
    held.join().expect("the reader finished");
    assert!(ended, "the purge returned, the reader held");
    assert_eq!(purged, ONE, "the version is purged");
    assert!(wal_len(&f) > 0, "the WAL is not truncated");
    assert!(f.store.checkpoint.owed(), "the checkpoint is owed");
}

#[test]
fn a_checkpoint_given_up_restores_the_busy_timeout() {
    let mut f = fixture();
    f.store.checkpoint_patience = Wait::ZERO;
    one_due(&f, FIRST);
    let (held, mut go) = reader(&f);
    let (ended, _) = purged_while_held(&mut go, || f.store.purge_due(DAY), || {});
    held.join().expect("the reader finished");
    assert!(ended, "the purge returned, the reader held");
    assert_eq!(
        busy_timeout(&f),
        5000,
        "the catalog's busy timeout is restored"
    );
}

#[test]
fn a_checkpoint_given_up_is_logged_without_the_tenant() {
    let mut f = fixture();
    f.store.checkpoint_patience = Wait::ZERO;
    one_due(&f, FIRST);
    let (held, mut go) = reader(&f);
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_ansi(false)
        .log_internal_errors(false)
        .finish();
    // The purge runs on this thread, where the subscriber is set; the
    // reader is let go after it, whatever it answered.
    let purged = tracing::subscriber::with_default(subscriber, || f.store.purge_due(DAY));
    go.now();
    held.join().expect("the reader finished");
    assert_eq!(purged, ONE, "the version is purged");
    let log = String::from_utf8(capture.0.lock().expect("lock").clone()).expect("UTF-8");
    assert!(log.contains("WARN"), "a warning: {log}");
    assert!(
        log.contains("left for the next purge") && log.contains("a reader held the WAL"),
        "the log says what was left and why: {log}"
    );
    assert!(log.contains("patience_ms=0"), "and the wait: {log}");
    assert!(!log.contains(FIRST), "no uuid: {log}");
}

#[test]
fn a_stop_after_the_items_still_tries_the_checkpoint_once() {
    // The stop answers true from the first ask; with no reader the one try
    // the checkpoint makes is enough.
    let f = fixture();
    one_due(&f, FIRST);
    deleted(&f, SECOND);
    later(&f, Duration::days(2));
    let purged = f.store.purge_due_until(DAY, &|| true);
    assert_eq!(purged, ONE, "the step stopped after one version");
    assert_eq!(wal_len(&f), 0, "the WAL is truncated");
    assert!(!f.store.checkpoint.owed(), "nothing is owed");
}

#[test]
fn with_no_reader_the_checkpoint_is_made() {
    let f = fixture();
    one_due(&f, FIRST);
    assert_eq!(f.store.purge_due(DAY), ONE, "the version is purged");
    assert_eq!(wal_len(&f), 0, "the WAL is truncated");
    assert!(!f.store.checkpoint.owed(), "nothing is owed");
}

#[test]
fn an_owed_checkpoint_is_made_by_the_next_purge_with_nothing_to_purge() {
    let mut f = fixture();
    f.store.checkpoint_patience = Wait::ZERO;
    one_due(&f, FIRST);
    let (held, mut go) = reader(&f);
    let (ended, _) = purged_while_held(&mut go, || f.store.purge_due(DAY), || {});
    held.join().expect("the reader finished");
    assert!(ended, "the purge returned, the reader held");
    assert!(f.store.checkpoint.owed(), "the checkpoint is owed");
    assert_eq!(f.store.purge_due(DAY), NONE, "nothing more is due");
    assert_eq!(wal_len(&f), 0, "the owed checkpoint truncated the WAL");
    assert!(!f.store.checkpoint.owed(), "nothing is owed any more");
}

#[test]
fn an_owed_checkpoint_is_made_by_a_requests_purge() {
    let mut f = fixture();
    f.store.checkpoint_patience = Wait::ZERO;
    one_due(&f, FIRST);
    let (held, mut go) = reader(&f);
    let (ended, _) = purged_while_held(&mut go, || f.store.purge_due(DAY), || {});
    held.join().expect("the reader finished");
    assert!(ended, "the purge returned, the reader held");
    // A delete with a retention already passed purges at once, on the
    // request's own path.
    let (found, body) = vcon(SECOND, "second");
    let Ok(Created::New(_)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };
    f.store
        .delete(&f.caller, found.uuid, Retention::Days(0))
        .expect("deletes and purges");
    assert_eq!(wal_len(&f), 0, "the WAL is truncated");
    assert!(!f.store.checkpoint.owed(), "nothing is owed any more");
}

#[test]
fn with_nothing_purged_and_nothing_owed_no_checkpoint_is_made() {
    let f = fixture();
    deleted(&f, FIRST);
    // Stored now: not yet due under a day's retention.
    assert!(wal_len(&f) > 0, "the writes are in the WAL");
    assert_eq!(f.store.purge_due(DAY), NONE, "nothing is due");
    assert!(wal_len(&f) > 0, "no checkpoint truncated it");
    assert!(!f.store.checkpoint.owed(), "nothing is owed");
}

#[test]
fn an_owed_checkpoint_stays_owed_while_the_reader_stays() {
    let mut f = fixture();
    f.store.checkpoint_patience = Wait::ZERO;
    one_due(&f, FIRST);
    let (held, mut go) = reader(&f);
    let (ended, answers) = purged_while_held(
        &mut go,
        || {
            (
                f.store.purge_due_until(DAY, &|| true),
                f.store.purge_due(DAY),
            )
        },
        || {},
    );
    held.join().expect("the reader finished");
    assert!(ended, "both purges returned, the reader held");
    assert_eq!(
        answers,
        (ONE, NONE),
        "both purges answer, the second with nothing to purge"
    );
    assert!(f.store.checkpoint.owed(), "still owed");
    assert_eq!(f.store.purge_due(DAY), NONE, "nothing more is due");
    assert!(!f.store.checkpoint.owed(), "made once the reader is gone");
    assert_eq!(wal_len(&f), 0, "the WAL is truncated");
}

#[test]
fn a_stop_before_any_item_ends_an_owed_checkpoints_wait_at_once() {
    let mut f = fixture();
    f.store.checkpoint_patience = Wait::ZERO;
    one_due(&f, FIRST);
    let (held, mut go) = reader(&f);
    let (busy, waiting) = mpsc::channel();
    f.store.catalog.on_checkpoint_wait(busy);
    let asked = std::sync::atomic::AtomicU32::new(0);
    let (ended, answers) = purged_while_held(
        &mut go,
        || {
            let first = f.store.purge_due(DAY);
            // Nothing is left to purge, so the step begins no item: the
            // checkpoint it owes is its only work, and the stop is seen
            // on its first busy try, before the patience is looked at.
            let stopping = || {
                asked.fetch_add(1, Ordering::SeqCst);
                true
            };
            let second = f.store.purge_due_until(DAY, &stopping);
            (first, second)
        },
        || {},
    );
    held.join().expect("the reader finished");
    assert!(ended, "both purges returned, the reader held");
    assert_eq!(
        answers,
        (ONE, NONE),
        "the first purges the version, the second only owes its checkpoint"
    );
    assert_eq!(asked.load(Ordering::SeqCst), 1, "the stop is asked once");
    assert!(
        waiting.try_recv().is_err(),
        "neither checkpoint waited between tries"
    );
    assert!(f.store.checkpoint.owed(), "the checkpoint is still owed");
}

#[test]
fn the_stop_is_asked_only_while_the_wal_is_busy() {
    let f = fixture();
    one_due(&f, FIRST);
    // One item and no reader: the step asks nothing before its first item,
    // and the checkpoint's one try is made, so the stop test is not asked.
    assert_eq!(
        f.store.purge_due_until(DAY, &not_asked),
        ONE,
        "the version is purged without asking the stop"
    );
    assert!(!f.store.checkpoint.owed(), "nothing is owed");
}
