// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The server's own work goes over every row of a tenant: recovery and the
//! purge at each sweep, the audit checkpoint each minute. On a data
//! directory a tenant has one connection, so each such scan reads the
//! catalog a part at a time and lets the tenant's requests in between; in
//! one transaction it stopped a tenant of ten million vCons for minutes.
//! And a request does not wait for ever for a catalog other work holds.

use std::time::{Duration, Instant};

use time::OffsetDateTime;

use super::pending::Writers;
use super::testing::vcon;
use super::tests::{Fixture, fixture, stored};
use super::{Created, StoreError};
use crate::audit::tree::{CLOSE_LIMIT, Job, Outcome};
use crate::audit::{Action, Actor, Entry};
use crate::backend::PART_ROWS;
use crate::holds::{self, By, Class, Holds};
use crate::ids::VersionId;
use crate::retention::Retention;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

/// A fixture whose catalog's holds are counted, and the count.
fn counted() -> (Fixture, &'static Holds) {
    let mut f = fixture();
    let counted = holds::tests::holds(Duration::from_secs(3600), Duration::from_secs(3600));
    counted.log_totals(true);
    f.store.catalog.time_in(counted);
    (f, counted)
}

/// Adds `n` version rows with no object, hidden ones when `hidden`.
fn rows(f: &Fixture, n: i64, hidden: bool) {
    f.store
        .conn()
        .execute(
            "WITH RECURSIVE i (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM i WHERE i < ?1)
             INSERT INTO version (version, uuid, form, gzip, size, stored_at, hidden_at,
                                  tenant_key_id, wrapped_key)
             SELECT randomblob(16), randomblob(16), 'unsigned', 0, 1, 1, ?2, x'00', x'00' FROM i",
            rusqlite::params![n, hidden.then_some(1)],
        )
        .expect("rows added");
}

/// Adds `n` records of one request each to the audit log's tree.
fn records(f: &Fixture, n: i64) {
    f.store
        .conn()
        .execute(
            "WITH RECURSIVE i (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM i WHERE i < ?1),
                  top (n) AS (SELECT coalesce(max(n), -1) FROM audit)
             INSERT INTO audit (at, actor, action, status, count, n, leaf)
             SELECT '2026-01-01T00:00:01Z', 'key:00', 'read', 200, 1, top.n + i, zeroblob(32)
             FROM i, top",
            [n],
        )
        .expect("records added");
}

fn object_exists(f: &Fixture, version: VersionId) -> bool {
    f.store.objects.get(version).is_ok()
}

// Recovery.

#[test]
fn recovery_reads_the_version_rows_a_part_at_a_time() {
    let (f, holds) = counted();
    let (_, kept) = stored(&f, "kept");
    rows(&f, 2 * PART_ROWS, false);
    // A leftover, so recovery reads to the end of the rows.
    let leftover = VersionId::generate();
    f.store
        .objects
        .put(leftover, b"left".to_vec())
        .expect("put");
    f.store.recover(Writers::Maybe).expect("recovers");
    assert_eq!(
        holds.times(By::Recovery, Class::Read),
        // The pending rows, then three parts, then the purges and the
        // manifests recovery finishes, if they read at all.
        1 + 3 + others(),
        "the connection is let go after each part"
    );
    assert!(object_exists(&f, kept), "an object its row names is kept");
    assert!(!object_exists(&f, leftover), "one no row names is removed");
}

/// The reads recovery makes besides the pending rows and the version rows.
fn others() -> u64 {
    let (f, holds) = counted();
    f.store.recover(Writers::Maybe).expect("recovers");
    // With no object listed no version row is read.
    holds.times(By::Recovery, Class::Read) - 1
}

#[test]
fn recovery_keeps_an_object_whose_row_is_in_the_last_part() {
    let f = fixture();
    rows(&f, PART_ROWS + 1, false);
    let (_, last) = stored(&f, "last");
    f.store.recover(Writers::Maybe).expect("recovers");
    assert!(object_exists(&f, last), "the row after a full part is read");
}

// The purge.

#[test]
fn a_sweep_reads_the_hidden_versions_a_part_at_a_time_and_purges_each() {
    let (f, holds) = counted();
    rows(&f, PART_ROWS, false);
    let (found, _) = stored(&f, "deleted");
    f.store
        .delete(&f.caller, found.uuid, Retention::Years(7))
        .expect("deleted");
    let before = holds.times(By::Request, Class::Read);
    let report = f.store.purge_due(Retention::Days(0)).expect("purged");
    assert_eq!(report.purged, 1, "the hidden version of the second part");
    assert!(
        holds.times(By::Request, Class::Read) >= before + 2,
        "the connection is let go after each part"
    );
}

#[test]
fn a_part_that_ends_with_the_rows_is_followed_by_an_empty_one() {
    let f = fixture();
    rows(&f, PART_ROWS, true);
    let first = f.store.read(|tx| tx.hidden_part(None)).expect("reads");
    assert_eq!(
        first.rows.len(),
        usize::try_from(PART_ROWS).expect("small"),
        "a full part"
    );
    assert!(first.next.is_some(), "a full part may not be the last");
    let last = f
        .store
        .read(|tx| tx.hidden_part(first.next))
        .expect("reads");
    assert_eq!(
        (last.rows, last.next),
        (vec![], None),
        "nothing is after it"
    );
}

// The audit checkpoint.

fn job() -> Job {
    Job {
        deployment: [0x5e; 16],
        close_after: Duration::from_secs(120),
        close_limit: CLOSE_LIMIT,
        open_from: 0,
        scheme: crate::audit::checkpoint::SignatureScheme::Ed25519,
    }
}

fn count_refused(f: &Fixture) {
    f.store
        .count(&Entry {
            actor: Actor::Unparsed,
            action: Action::AuthFailed,
            target: None,
            version: None,
            status: 401,
        })
        .expect("counted");
}

fn closes(f: &Fixture) -> i64 {
    super::tests::count(
        &f.store,
        "SELECT count(*) FROM audit WHERE action = 'count_closed'",
    )
}

/// The clock `minutes` on.
fn later(f: &Fixture, minutes: i64) {
    use crate::clock::Clock as _;
    f.clock
        .set(f.clock.now() + time::Duration::minutes(minutes));
}

#[test]
fn a_checkpoint_looks_through_the_log_once_a_part_at_a_time() {
    let (f, holds) = counted();
    records(&f, 2 * PART_ROWS + 1);
    let reads = || holds.times(By::Request, Class::Read);
    let made = f.store.checkpoint(&job()).expect("checkpoint");
    assert!(matches!(made, Outcome::Made(_)), "new records: {made:?}");
    assert_eq!(reads(), 3, "the whole log, in three parts");
    f.store.checkpoint(&job()).expect("checkpoint");
    assert_eq!(reads(), 4, "then only what is new, in one");
}

#[test]
fn a_count_made_after_the_log_was_looked_through_is_closed_when_due() {
    let f = fixture();
    records(&f, 5);
    f.store.checkpoint(&job()).expect("checkpoint");
    count_refused(&f);
    f.store.checkpoint(&job()).expect("checkpoint");
    assert_eq!(closes(&f), 0, "its minute is not over");
    records(&f, 5);
    later(&f, 10);
    f.store.checkpoint(&job()).expect("checkpoint");
    assert_eq!(closes(&f), 1, "closed once due, records after it or not");
    count_refused(&f);
    later(&f, 10);
    f.store.checkpoint(&job()).expect("checkpoint");
    assert_eq!(closes(&f), 2, "and the next one too");
}

#[test]
fn counts_past_the_limit_of_one_checkpoint_are_closed_by_the_next() {
    let f = fixture();
    for _ in 0..3 {
        count_refused(&f);
        later(&f, 1);
    }
    later(&f, 10);
    let small = Job {
        close_limit: 2,
        ..job()
    };
    for closed in [2, 3] {
        f.store.checkpoint(&small).expect("checkpoint");
        assert_eq!(closes(&f), closed, "none is passed over");
    }
}

// The purges the metrics and the rotation warning count.

#[test]
fn the_purges_of_every_actor_are_counted_without_reading_the_whole_log() {
    let f = fixture();
    for actor in ["cli", "key:0a", "key:0b", "sweep"] {
        f.store
            .conn()
            .execute(
                "INSERT INTO audit (at, actor, action, status, count)
                 VALUES ('2026-12-01T00:00:00Z', ?1, 'purge', 200, 1),
                        ('2026-12-01T00:00:00Z', ?1, 'purge', 500, 1),
                        ('2026-12-01T00:00:00Z', ?1, 'read', 200, 1)",
                [actor],
            )
            .expect("records added");
    }
    assert_eq!(
        f.store
            .purge_counts(OffsetDateTime::UNIX_EPOCH)
            .expect("counted"),
        (4, 4),
        "one successful purge of each actor"
    );
    assert_eq!(
        fixture()
            .store
            .purge_counts(OffsetDateTime::UNIX_EPOCH)
            .expect("counted"),
        (0, 0),
        "a log with no record has none"
    );
}

// A request's wait.

/// Runs `request` with the wait it may make cut to `patience` while other
/// work holds the catalog.
fn while_held<T: Send>(f: &Fixture, patience: Duration, request: impl FnOnce() -> T + Send) -> T {
    let held = f.store.catalog.snapshot().expect("held");
    let answer = std::thread::scope(|t| {
        t.spawn(|| holds::waiting_until(Instant::now() + patience, request))
            .join()
            .expect("ends")
    });
    drop(held);
    answer
}

#[test]
fn a_store_and_a_read_refused_for_a_held_catalog_did_nothing() {
    let f = fixture();
    let (found, body) = vcon(UUID, "first");
    let short = Duration::from_millis(20);
    assert_eq!(
        while_held(&f, short, || f.store.create(&f.caller, &found, &body)),
        Err(StoreError::Busy),
        "the store is refused in a bounded time"
    );
    assert_eq!(
        f.store.objects.list().expect("listed"),
        Vec::<String>::new(),
        "no object is left"
    );
    let Ok(Created::New(_)) = f.store.create(&f.caller, &found, &body) else {
        panic!("sent again, it is stored as new")
    };
    assert_eq!(
        while_held(&f, short, || f.store.get(&f.caller, found.uuid).err()),
        Some(StoreError::Busy),
        "a read is refused the same way"
    );
    assert!(
        f.store.get(&f.caller, found.uuid).is_ok(),
        "and read once the catalog is free"
    );
}

/// A delete is refused with nothing done, or done whole: once it is
/// committed, its purge waits for the catalog however long that takes.
#[test]
fn a_delete_that_is_committed_finishes_past_the_limit() {
    let f = fixture();
    let (found, version) = stored(&f, "deleted");
    // The purge's first read finds the catalog held, past its limit.
    let held = f.store.catalog.snapshot().expect("held");
    std::thread::scope(|t| {
        let purging = t.spawn(|| {
            holds::waiting_until(Instant::now(), || {
                f.store
                    .purge_hidden(Actor::Cli, Retention::Days(0), Some(found.uuid))
            })
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(!purging.is_finished(), "it waits, past its limit");
        drop(held);
        purging.join().expect("ends").expect("purges");
    });
    f.store
        .delete(&f.caller, found.uuid, Retention::Days(0))
        .expect("deleted");
    assert!(!object_exists(&f, version), "and erased");
}

/// The second wait of a store: its object is written, its row is not.
#[test]
fn a_store_refused_after_its_object_was_written_leaves_no_object() {
    let f = fixture();
    let (found, body) = vcon(UUID, "first");
    let (at_gap, gap) = std::sync::mpsc::channel();
    let (go, held) = std::sync::mpsc::channel::<()>();
    f.store.on_between(Box::new(move || {
        at_gap.send(()).expect("the test waits");
        held.recv().expect("the test holds the catalog");
    }));
    let until = Instant::now() + Duration::from_millis(500);
    let refused = std::thread::scope(|t| {
        let storing =
            t.spawn(|| holds::waiting_until(until, || f.store.create(&f.caller, &found, &body)));
        gap.recv().expect("the object is written");
        let holding = f.store.catalog.snapshot().expect("held");
        go.send(()).expect("the store waits");
        let refused = storing.join().expect("ends");
        drop(holding);
        refused
    });
    assert_eq!(refused, Err(StoreError::Busy), "refused in a bounded time");
    assert_eq!(
        f.store.objects.list().expect("listed"),
        Vec::<String>::new(),
        "the object it wrote is removed"
    );
    assert_eq!(
        f.store.get(&f.caller, found.uuid).err(),
        Some(StoreError::NotFound),
        "nothing is stored"
    );
}
