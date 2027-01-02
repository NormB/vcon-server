// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The store conformance suite: every outcome of every Store call that a
//! caller can see, written once against Store's public interface, and run
//! on every backend combination. A backend passes when this suite does;
//! the races and crash points that need the local backend's hooks stay in
//! Store's own tests.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use base64::Engine;
use time::OffsetDateTime;
use uuid::Uuid;
use vcon::read::{Inspection, Limits, inspect};

use crate::audit::Actor;
use crate::backend::Objects;
use crate::clock::Clock;
use crate::consent::{Asked, Consent, Scope as ConsentScope};
use crate::envelope::Key;
use crate::ids::VersionId;
use crate::limits::{Over, OverQuota, Quota, Usage};
use crate::retention::Retention;
use crate::store::pending::{WRITE_LEASE, Writers};
use crate::store::{
    Caller, Created, Cursor, EraseError, ExamineError, ListQuery, Live, Store, StoreError,
};

/// A clock a test moves by hand.
pub(crate) struct TestClock(Mutex<OffsetDateTime>);

impl TestClock {
    pub(crate) fn at(now: OffsetDateTime) -> Arc<TestClock> {
        Arc::new(TestClock(Mutex::new(now)))
    }

    pub(crate) fn set(&self, now: OffsetDateTime) {
        *self.0.lock().expect("clock") = now;
    }
}

impl Clock for TestClock {
    fn now(&self) -> OffsetDateTime {
        *self.0.lock().expect("clock")
    }
}

/// What the suite needs of a backend combination: a new, empty Store for
/// each check, all on `clock`, and the same Store opened again.
pub(crate) trait Harness {
    /// A new tenant's Store, empty, opened with start-up recovery.
    fn fresh(&self, clock: Arc<TestClock>) -> Fresh;
}

/// Writes an object under any name, as a crash or another program would
/// leave it.
pub(crate) type Plant = Box<dyn Fn(&str, &[u8])>;

/// `Plant`, shared by the closures that need it.
pub(crate) type SharedPlant = Arc<dyn Fn(&str, &[u8])>;

/// What the storage holds, by name, sorted.
pub(crate) type Held = Box<dyn Fn() -> Vec<String>>;

/// Something done to one version's sealed bytes around the Store.
pub(crate) type Touch = Box<dyn Fn(VersionId)>;

/// A Store from `Harness::fresh`, a way to open it again, and its storage
/// reached around it, so a check can see what is really kept.
pub(crate) struct Fresh {
    pub(crate) store: Store,
    pub(crate) reopen: Box<dyn Fn() -> Store>,
    /// What the storage holds, by name, sorted: each object's name, and
    /// with pack storage the version id of each row of each pack file.
    pub(crate) held: Held,
    /// Removes a version's sealed bytes around the Store: its object, or
    /// the pack file that holds its row.
    pub(crate) lose: Touch,
    /// Replaces a version's sealed bytes around the Store with bytes that
    /// are not them: its object, or the pack file that holds its row.
    pub(crate) alter: Touch,
    /// Plants an object around the Store.
    pub(crate) plant: Plant,
    /// Makes the times the catalog keeps (its pending rows, store times,
    /// unnamed pack files and written manifests) this many nanoseconds
    /// older: what that much time passing does on a catalog that keeps
    /// its own clock (a database). A catalog on the process's clock (a
    /// data directory) needs nothing: the test clock's move is that time
    /// passing.
    pub(crate) age: Box<dyn Fn(i64)>,
    /// The same Store opened again, without start-up recovery, on objects
    /// it cannot read: every read fails, and not as an absent object
    /// (local: files the process may not read; S3: a service that does not
    /// answer).
    pub(crate) unreadable: Box<dyn Fn() -> Store>,
}

/// The moment every check starts at: 2026-10-23 12:00 UTC.
pub(crate) const START: OffsetDateTime = match OffsetDateTime::from_unix_timestamp(1_792_756_800) {
    Ok(at) => at,
    Err(_) => panic!("a valid time"),
};

/// A check of the suite, by name.
type Check = (&'static str, fn(&dyn Harness));

/// Every check, in order; each panics with its name on failure.
pub(crate) fn run(harness: &dyn Harness) {
    let checks: [Check; 46] = [
        ("create_then_get", create_then_get),
        (
            "reads_at_once_are_each_answered_and_recorded",
            reads_at_once_are_each_answered_and_recorded,
        ),
        ("create_same_conflict_gone", create_same_conflict_gone),
        ("forms_read_back", forms_read_back),
        (
            "a_second_write_of_an_encrypted_vcon_moves_no_time_and_leaves_no_object",
            a_second_write_of_an_encrypted_vcon_moves_no_time_and_leaves_no_object,
        ),
        ("replace_rules", replace_rules),
        ("delete_and_get", delete_and_get),
        (
            "an_erasure_keeps_one_version_and_destroys_the_rest",
            an_erasure_keeps_one_version_and_destroys_the_rest,
        ),
        (
            "an_erasure_overtaken_between_its_steps_changes_nothing",
            an_erasure_overtaken_between_its_steps_changes_nothing,
        ),
        (
            "an_erasure_that_cannot_read_the_vcon_is_recorded",
            an_erasure_that_cannot_read_the_vcon_is_recorded,
        ),
        ("purge_timing_and_hold", purge_timing_and_hold),
        ("legal_reads_and_restore", legal_reads_and_restore),
        (
            "consent_lives_with_the_vcon_row",
            consent_lives_with_the_vcon_row,
        ),
        (
            "a_page_under_consent_holds_the_vcons_with_a_record",
            a_page_under_consent_holds_the_vcons_with_a_record,
        ),
        (
            "a_page_under_consent_that_ends_early_repeats_and_loses_none",
            a_page_under_consent_that_ends_early_repeats_and_loses_none,
        ),
        (
            "expiry_and_renewal_live_with_the_vcon_row",
            expiry_and_renewal_live_with_the_vcon_row,
        ),
        ("list_pages", list_pages),
        (
            "the_kept_versions_in_steps_are_the_kept_versions",
            the_kept_versions_in_steps_are_the_kept_versions,
        ),
        ("audit_records_and_pages", audit_records_and_pages),
        (
            "audit_records_state_purpose_and_signer",
            audit_records_state_purpose_and_signer,
        ),
        ("rewrap_moves_every_key", rewrap_moves_every_key),
        ("check_and_counts", check_and_counts),
        ("reopen_keeps_everything", reopen_keeps_everything),
        ("purge_removes_the_object", purge_removes_the_object),
        (
            "recovery_removes_only_garbage",
            recovery_removes_only_garbage,
        ),
        (
            "purge_of_a_lost_object_finishes",
            purge_of_a_lost_object_finishes,
        ),
        (
            "a_lost_or_altered_object_is_damage",
            a_lost_or_altered_object_is_damage,
        ),
        (
            "an_object_the_storage_cannot_read_is_a_failure",
            an_object_the_storage_cannot_read_is_a_failure,
        ),
        (
            "a_create_under_way_keeps_its_object_through_recovery",
            a_create_under_way_keeps_its_object_through_recovery,
        ),
        (
            "a_replace_under_way_keeps_its_object_through_recovery",
            a_replace_under_way_keeps_its_object_through_recovery,
        ),
        (
            "a_create_past_its_lease_is_refused_and_leaves_nothing",
            a_create_past_its_lease_is_refused_and_leaves_nothing,
        ),
        (
            "a_replace_past_its_lease_is_refused_and_keeps_the_old_version",
            a_replace_past_its_lease_is_refused_and_keeps_the_old_version,
        ),
        (
            "recovery_with_no_other_writer_takes_a_stopped_write_for_a_leftover",
            recovery_with_no_other_writer_takes_a_stopped_write_for_a_leftover,
        ),
        (
            "a_write_that_ended_leaves_no_pending_row",
            a_write_that_ended_leaves_no_pending_row,
        ),
        (
            "a_create_cut_off_with_its_pending_row_lost_leaves_nothing",
            a_create_cut_off_with_its_pending_row_lost_leaves_nothing,
        ),
        (
            "a_replace_cut_off_with_its_pending_row_lost_keeps_the_old_version",
            a_replace_cut_off_with_its_pending_row_lost_keeps_the_old_version,
        ),
        (
            "every_wrap_is_counted_before_it_is_made",
            every_wrap_is_counted_before_it_is_made,
        ),
        (
            "a_create_cut_off_before_its_object_leaves_nothing",
            a_create_cut_off_before_its_object_leaves_nothing,
        ),
        (
            "a_replace_cut_off_before_its_object_keeps_the_old_version",
            a_replace_cut_off_before_its_object_keeps_the_old_version,
        ),
        ("usage_follows_every_write", usage_follows_every_write),
        (
            "a_create_past_the_quota_is_refused_and_leaves_nothing",
            a_create_past_the_quota_is_refused_and_leaves_nothing,
        ),
        (
            "a_replace_past_the_quota_keeps_the_current_version",
            a_replace_past_the_quota_keeps_the_current_version,
        ),
        (
            "a_create_overtaken_by_another_answers_by_its_bytes",
            a_create_overtaken_by_another_answers_by_its_bytes,
        ),
        (
            "at_the_quota_everything_but_a_new_write_works",
            at_the_quota_everything_but_a_new_write_works,
        ),
        (
            "an_uncounted_tenant_is_counted_on_first_need",
            an_uncounted_tenant_is_counted_on_first_need,
        ),
        (
            "racing_creates_stop_exactly_at_the_quota",
            racing_creates_stop_exactly_at_the_quota,
        ),
    ];
    for (name, check) in checks {
        crate::stderr::line(&format!("conformance: {name}"));
        check(harness);
    }
}

pub(crate) fn caller() -> Caller {
    Caller {
        key: Key::generate().expect("key").id(),
    }
}

/// An unsigned vCon of `uuid`.
pub(crate) fn vcon(uuid: &str, subject: &str) -> (Inspection, Vec<u8>) {
    let body = format!(
        r#"{{"vcon": "0.4.0", "uuid": "{uuid}", "created_at": "2026-10-23T12:00:00Z", "subject": "{subject}", "parties": []}}"#
    )
    .into_bytes();
    (found(&body), body)
}

fn found(body: &[u8]) -> Inspection {
    inspect(body, None, &Limits::new(1 << 20), &BTreeSet::new()).expect("a valid vCon")
}

pub(crate) fn uuid(n: u8) -> String {
    format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc{n:02x}")
}

fn new_version(store: &Store, who: &Caller, uuid: &str, subject: &str) -> (VersionId, Vec<u8>) {
    let (found, body) = vcon(uuid, subject);
    match store.create(who, &found, &body) {
        Ok(Created::New(version)) => (version, body),
        other => panic!("a new vCon, got {other:?}"),
    }
}

/// Runs `write` on a thread of its own, stops it between its object and
/// its last transaction, runs `during` while it is stopped, and returns
/// what the write returned.
pub(crate) fn stopped<T: Send>(
    store: &Store,
    write: impl FnOnce(&Store) -> T + Send,
    during: impl FnOnce(),
) -> T {
    let (stopped, at_stop) = std::sync::mpsc::channel();
    let (go, on_go) = std::sync::mpsc::channel::<()>();
    store.on_between(Box::new(move || {
        stopped.send(()).expect("the test waits");
        on_go.recv().expect("the test lets the write go on");
    }));
    std::thread::scope(|scope| {
        // Owned here, so a failed check in `during` drops it while the
        // scope unwinds: the write's wait then ends, and the scope's join
        // does not wait for ever.
        let go = go;
        let writer = scope.spawn(|| write(store));
        at_stop
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("the write stops between its object and its row");
        during();
        go.send(()).expect("the write waits");
        writer.join().expect("the write ends")
    })
}

/// The objects held besides `kept`, as `held` gives them.
fn others(held: &Held, kept: &[VersionId]) -> Vec<String> {
    let kept: Vec<String> = kept.iter().map(ToString::to_string).collect();
    held().into_iter().filter(|n| !kept.contains(n)).collect()
}

/// Lets `nanos` pass for the Store and its catalog: the test clock moves
/// on, and the catalog's times age by as much.
fn later(f: &Fresh, clock: &TestClock, nanos: i64) {
    clock.set(plus(clock.now(), nanos));
    (f.age)(nanos);
}

/// Lets time pass for the Store and its catalog until the test clock
/// reads `at` ([`later`]).
fn to(f: &Fresh, clock: &TestClock, at: OffsetDateTime) {
    let by = i64::try_from((at - clock.now()).whole_nanoseconds()).expect("a span that fits");
    later(f, clock, by);
}

/// A minute, in nanoseconds.
const MINUTE: i64 = 60 * 1_000_000_000;

/// A nanosecond count as the time it is.
fn plus(at: OffsetDateTime, nanos: i64) -> OffsetDateTime {
    at + time::Duration::nanoseconds(nanos)
}

fn a_create_under_way_keeps_its_object_through_recovery(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let (found, body) = vcon(&uuid(1), "first");
    let created = stopped(
        &f.store,
        |store| store.create(&who, &found, &body),
        || {
            // A minute inside the lease: on a database, the time the test
            // takes passes on its clock too.
            later(&f, &clock, WRITE_LEASE - MINUTE);
            f.store.recover(Writers::Maybe).expect("recovers");
            assert_eq!(
                others(&f.held, &[]).len(),
                1,
                "a_create_under_way_keeps_its_object_through_recovery: the write's object"
            );
        },
    );
    let Ok(Created::New(version)) = created else {
        panic!("a_create_under_way_keeps_its_object_through_recovery: created, got {created:?}");
    };
    assert_eq!(
        f.store
            .get(&who, Uuid::parse_str(&uuid(1)).expect("uuid"))
            .expect("reads")
            .body,
        body,
        "a_create_under_way_keeps_its_object_through_recovery: the vCon reads back"
    );
    assert_eq!(
        (f.held)(),
        vec![version.to_string()],
        "a_create_under_way_keeps_its_object_through_recovery: its object alone"
    );
}

fn a_replace_under_way_keeps_its_object_through_recovery(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let (first, _) = new_version(&f.store, &who, &uuid(1), "first");
    let (found, body) = vcon(&uuid(1), "second");
    let replaced = stopped(
        &f.store,
        |store| store.replace(&who, first, &found, &body),
        || {
            f.store.recover(Writers::Maybe).expect("recovers");
            assert_eq!(
                others(&f.held, &[first]).len(),
                1,
                "a_replace_under_way_keeps_its_object_through_recovery: the write's object"
            );
        },
    );
    let second = replaced.unwrap_or_else(|e| {
        panic!("a_replace_under_way_keeps_its_object_through_recovery: replaced, got {e:?}")
    });
    assert_eq!(
        f.store
            .get(&who, Uuid::parse_str(&uuid(1)).expect("uuid"))
            .expect("reads")
            .body,
        body,
        "a_replace_under_way_keeps_its_object_through_recovery: the new version reads back"
    );
    let mut both = vec![first.to_string(), second.to_string()];
    both.sort();
    assert_eq!(
        (f.held)(),
        both,
        "a_replace_under_way_keeps_its_object_through_recovery: the two versions' objects"
    );
}

fn a_create_past_its_lease_is_refused_and_leaves_nothing(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let (found, body) = vcon(&uuid(1), "first");
    let created = stopped(
        &f.store,
        |store| store.create(&who, &found, &body),
        || {
            later(&f, &clock, WRITE_LEASE);
            f.store.recover(Writers::Maybe).expect("recovers");
            assert_eq!(
                (f.held)(),
                Vec::<String>::new(),
                "a_create_past_its_lease_is_refused_and_leaves_nothing: recovery removed it"
            );
        },
    );
    assert!(
        matches!(created, Err(StoreError::Io)),
        "a_create_past_its_lease_is_refused_and_leaves_nothing: refused, got {created:?}"
    );
    assert!(
        matches!(
            f.store.get(&who, Uuid::parse_str(&uuid(1)).expect("uuid")),
            Err(StoreError::NotFound)
        ),
        "a_create_past_its_lease_is_refused_and_leaves_nothing: no row names it"
    );
    assert_eq!(
        (f.held)(),
        Vec::<String>::new(),
        "a_create_past_its_lease_is_refused_and_leaves_nothing: no object"
    );
}

fn a_replace_past_its_lease_is_refused_and_keeps_the_old_version(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let (first, old) = new_version(&f.store, &who, &uuid(1), "first");
    let (found, body) = vcon(&uuid(1), "second");
    let replaced = stopped(
        &f.store,
        |store| store.replace(&who, first, &found, &body),
        || {
            later(&f, &clock, 2 * WRITE_LEASE);
            f.store.recover(Writers::Maybe).expect("recovers");
        },
    );
    assert!(
        matches!(replaced, Err(StoreError::Io)),
        "a_replace_past_its_lease_is_refused_and_keeps_the_old_version: refused, got {replaced:?}"
    );
    assert_eq!(
        f.store
            .get(&who, Uuid::parse_str(&uuid(1)).expect("uuid"))
            .expect("reads")
            .body,
        old,
        "a_replace_past_its_lease_is_refused_and_keeps_the_old_version: the old version is current"
    );
    assert_eq!(
        (f.held)(),
        vec![first.to_string()],
        "a_replace_past_its_lease_is_refused_and_keeps_the_old_version: the old object alone"
    );
}

fn recovery_with_no_other_writer_takes_a_stopped_write_for_a_leftover(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (found, body) = vcon(&uuid(1), "first");
    let created = stopped(
        &f.store,
        |store| store.create(&who, &found, &body),
        || {
            f.store.recover(Writers::None).expect("recovers");
            assert_eq!(
                (f.held)(),
                Vec::<String>::new(),
                "recovery_with_no_other_writer_takes_a_stopped_write_for_a_leftover: removed"
            );
        },
    );
    assert!(
        matches!(created, Err(StoreError::Io)),
        "recovery_with_no_other_writer_takes_a_stopped_write_for_a_leftover: refused, got \
         {created:?}"
    );
    assert!(
        matches!(
            f.store.get(&who, Uuid::parse_str(&uuid(1)).expect("uuid")),
            Err(StoreError::NotFound)
        ),
        "recovery_with_no_other_writer_takes_a_stopped_write_for_a_leftover: no row"
    );
}

/// A create cut off after its object is put and before its version's
/// commit, in a catalog that has also lost its pending row: the restart's
/// recovery finds the object by listing the storage, not by the row, and
/// removes it. Nothing of the unanswered write is left. This holds the
/// pending row to its one purpose, keeping a write under way from a
/// recovery that runs meanwhile.
fn a_create_cut_off_with_its_pending_row_lost_leaves_nothing(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (found, body) = vcon(&uuid(1), "first");
    let name = "a_create_cut_off_with_its_pending_row_lost_leaves_nothing";
    let created = stopped(
        &f.store,
        |store| store.create(&who, &found, &body),
        || {
            assert_eq!((f.held)().len(), 1, "{name}: the write's object is put");
            f.store.forget_pending_writes().expect("forgets");
            // The restart: a Store opened again runs start-up recovery.
            let restarted = (f.reopen)();
            assert_eq!(
                (f.held)(),
                Vec::<String>::new(),
                "{name}: no object of the unanswered write"
            );
            assert!(
                matches!(restarted.get(&who, found.uuid), Err(StoreError::NotFound)),
                "{name}: no vCon"
            );
            assert_eq!(restarted.check(), Ok(vec![]), "{name}: check is clean");
        },
    );
    // The process that the cut stopped never goes on; this one does, and
    // its last transaction refuses a row for an object recovery removed.
    assert!(
        matches!(created, Err(StoreError::Io)),
        "{name}: refused, got {created:?}"
    );
    assert_eq!(
        (f.held)(),
        Vec::<String>::new(),
        "{name}: nothing left after the write ends"
    );
}

/// The same for a replace: the old version reads back whole, and only its
/// object is left.
fn a_replace_cut_off_with_its_pending_row_lost_keeps_the_old_version(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (first, old) = new_version(&f.store, &who, &uuid(1), "first");
    let (found, body) = vcon(&uuid(1), "second");
    let name = "a_replace_cut_off_with_its_pending_row_lost_keeps_the_old_version";
    let replaced = stopped(
        &f.store,
        |store| store.replace(&who, first, &found, &body),
        || {
            assert_eq!(
                others(&f.held, &[first]).len(),
                1,
                "{name}: the write's object is put"
            );
            f.store.forget_pending_writes().expect("forgets");
            let restarted = (f.reopen)();
            assert_eq!(
                (f.held)(),
                vec![first.to_string()],
                "{name}: the old version's object alone"
            );
            let stored = restarted.get(&who, found.uuid).expect("reads");
            assert_eq!(
                (stored.version, stored.body),
                (first, old.clone()),
                "{name}: the old version, whole"
            );
            assert_eq!(restarted.check(), Ok(vec![]), "{name}: check is clean");
        },
    );
    assert!(
        matches!(replaced, Err(StoreError::Io)),
        "{name}: refused, got {replaced:?}"
    );
    assert_eq!(
        (f.held)(),
        vec![first.to_string()],
        "{name}: nothing left of the new version after the write ends"
    );
}

/// Runs `write` on a thread of its own, stops it after its first
/// transaction and before its object is written, runs `during` while it is
/// stopped, and returns what the write returned.
fn stopped_before_object<T: Send>(
    store: &Store,
    write: impl FnOnce(&Store) -> T + Send,
    during: impl FnOnce(),
) -> T {
    let (stopped, at_stop) = std::sync::mpsc::channel();
    let (go, on_go) = std::sync::mpsc::channel::<()>();
    store.on_before_object(Box::new(move || {
        stopped.send(()).expect("the test waits");
        on_go.recv().expect("the test lets the write go on");
    }));
    std::thread::scope(|scope| {
        // Owned here, as in `stopped`, so a failed check in `during` ends
        // the write's wait while the scope unwinds.
        let go = go;
        let writer = scope.spawn(|| write(store));
        at_stop
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("the write stops before its object");
        during();
        go.send(()).expect("the write waits");
        writer.join().expect("the write ends")
    })
}

/// Every wrap a write makes is counted before it is made: while a create,
/// and then a replace, is stopped between its object and its row, the
/// tenant key's count covers every object the storage holds, and so does
/// the count a restart reads.
fn every_wrap_is_counted_before_it_is_made(h: &dyn Harness) {
    let name = "every_wrap_is_counted_before_it_is_made";
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (found, body) = vcon(&uuid(1), "first");
    let covered = |what: &str, made: u64| {
        let counted = f.store.wraps_counted().expect("reads the count");
        assert!(
            made <= counted,
            "{name}: {what}: {made} made, {counted} counted"
        );
    };
    let created = stopped(
        &f.store,
        |store| store.create(&who, &found, &body),
        || covered("the create stopped", (f.held)().len() as u64),
    );
    let Ok(Created::New(first)) = created else {
        panic!("{name}: stored, got {created:?}")
    };
    let (_, newer) = vcon(&uuid(1), "second");
    let replaced = stopped(
        &f.store,
        |store| store.replace(&who, first, &found, &newer),
        || covered("the replace stopped", 2),
    );
    assert!(replaced.is_ok(), "{name}: replaced, got {replaced:?}");
    let restarted = (f.reopen)();
    let counted = restarted.wraps_counted().expect("reads the count");
    assert!(
        2 <= counted,
        "{name}: after a restart: 2 made, {counted} counted"
    );
}

/// A create cut off after its first commit and before its object: the
/// restart's recovery leaves no vCon and no object, and the count covers
/// the wrap the write was about to make. The process the cut stopped never
/// goes on; this one does, and its last transaction refuses the row.
fn a_create_cut_off_before_its_object_leaves_nothing(h: &dyn Harness) {
    let name = "a_create_cut_off_before_its_object_leaves_nothing";
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (found, body) = vcon(&uuid(1), "first");
    let created = stopped_before_object(
        &f.store,
        |store| store.create(&who, &found, &body),
        || {
            assert_eq!((f.held)(), Vec::<String>::new(), "{name}: no object yet");
            let restarted = (f.reopen)();
            assert!(
                matches!(restarted.get(&who, found.uuid), Err(StoreError::NotFound)),
                "{name}: no vCon"
            );
            assert_eq!(restarted.check(), Ok(vec![]), "{name}: check is clean");
            let counted = restarted.wraps_counted().expect("reads the count");
            assert!(
                1 <= counted,
                "{name}: the wrap to come is counted: {counted}"
            );
        },
    );
    // Whether the write that goes on is answered depends on the catalog:
    // a local pending row is the writer's connection's own, so the
    // restart's recovery cannot take it, and the write then ends as any
    // other; a shared catalog's recovery removes it, and the write's last
    // transaction refuses. Either way the outcome is whole.
    match created {
        Ok(Created::New(version)) => {
            let stored = f.store.get(&who, found.uuid).expect("reads");
            assert_eq!(
                (stored.version, stored.body),
                (version, body.clone()),
                "{name}: answered, and whole"
            );
            assert_eq!(
                (f.held)(),
                vec![version.to_string()],
                "{name}: its object alone"
            );
        }
        Err(StoreError::Io) => assert_eq!(
            (f.held)(),
            Vec::<String>::new(),
            "{name}: refused, and nothing left after the write ends"
        ),
        other => panic!("{name}: answered or refused, got {other:?}"),
    }
    let counted = f.store.wraps_counted().expect("reads the count");
    assert!(1 <= counted, "{name}: the wrap is counted: {counted}");
}

/// The same for a replace: the old version reads back whole, and only its
/// object is left.
fn a_replace_cut_off_before_its_object_keeps_the_old_version(h: &dyn Harness) {
    let name = "a_replace_cut_off_before_its_object_keeps_the_old_version";
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (first, old) = new_version(&f.store, &who, &uuid(1), "first");
    let (found, body) = vcon(&uuid(1), "second");
    let replaced = stopped_before_object(
        &f.store,
        |store| store.replace(&who, first, &found, &body),
        || {
            let restarted = (f.reopen)();
            let stored = restarted.get(&who, found.uuid).expect("reads");
            assert_eq!(
                (stored.version, stored.body),
                (first, old.clone()),
                "{name}: the old version, whole"
            );
            assert_eq!(restarted.check(), Ok(vec![]), "{name}: check is clean");
            let counted = restarted.wraps_counted().expect("reads the count");
            assert!(2 <= counted, "{name}: both wraps counted: {counted}");
        },
    );
    // As for a create: answered on a catalog whose pending row the
    // restart could not take, refused on one whose recovery removed it.
    match replaced {
        Ok(version) => {
            let stored = f.store.get(&who, found.uuid).expect("reads");
            assert_eq!(
                (stored.version, stored.body),
                (version, body.clone()),
                "{name}: answered, and whole"
            );
            assert!(
                (f.held)().contains(&version.to_string()),
                "{name}: its object is kept"
            );
        }
        Err(StoreError::Io) => assert_eq!(
            (f.held)(),
            vec![first.to_string()],
            "{name}: refused, and only the old version's object is left"
        ),
        other => panic!("{name}: answered or refused, got {other:?}"),
    }
}

fn a_write_that_ended_leaves_no_pending_row(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let (first, _) = new_version(&f.store, &who, &uuid(1), "first");
    let (found, body) = vcon(&uuid(1), "other");
    assert!(
        matches!(
            f.store.create(&who, &found, &body),
            Err(StoreError::Conflict)
        ),
        "a_write_that_ended_leaves_no_pending_row: a refused create"
    );
    let (found, body) = vcon(&uuid(2), "second");
    let racing = stopped(
        &f.store,
        |store| store.create(&who, &found, &body),
        || {
            let (found, body) = vcon(&uuid(2), "winner");
            f.store
                .create(&who, &found, &body)
                .expect("the other create wins");
        },
    );
    assert!(
        matches!(racing, Err(StoreError::Conflict)),
        "a_write_that_ended_leaves_no_pending_row: the create that lost, got {racing:?}"
    );
    assert_eq!(
        f.store.pending_writes().expect("reads"),
        vec![],
        "a_write_that_ended_leaves_no_pending_row: no row is left by a created, a refused or a \
         lost write"
    );
    later(&f, &clock, 3 * WRITE_LEASE);
    f.store.recover(Writers::Maybe).expect("recovers");
    assert_eq!(
        others(&f.held, &[first]).len(),
        1,
        "a_write_that_ended_leaves_no_pending_row: the winner's object is kept"
    );
}

/// The quota of `bytes` alone.
fn bytes_quota(bytes: u64) -> Quota {
    Quota {
        bytes: Some(bytes),
        vcons: None,
    }
}

/// The body length of `vcon(uuid(n), subject)`, the same for every `n`.
fn length(subject: &str) -> u64 {
    vcon(&uuid(0), subject).1.len() as u64
}

fn usage_follows_every_write(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let name = "usage_follows_every_write";
    assert_eq!(
        f.store.usage(),
        Ok(Usage::default()),
        "{name}: a new tenant keeps nothing"
    );
    let (first, _) = new_version(&f.store, &who, &uuid(1), "first");
    let one = length("first");
    assert_eq!(
        f.store.usage(),
        Ok(Usage {
            bytes: one,
            versions: 1,
            vcons: 1
        }),
        "{name}: a create adds its body, a version and a vCon"
    );
    let (found, body) = vcon(&uuid(1), "replaced");
    f.store
        .replace(&who, first, &found, &body)
        .expect("replaces");
    let two = one + body.len() as u64;
    assert_eq!(
        f.store.usage(),
        Ok(Usage {
            bytes: two,
            versions: 2,
            vcons: 1
        }),
        "{name}: a replace adds its body and a version, and no vCon"
    );
    let (found, same) = vcon(&uuid(1), "replaced");
    assert!(
        matches!(f.store.create(&who, &found, &same), Ok(Created::Same(_))),
        "{name}: the same bytes again"
    );
    assert_eq!(
        f.store.usage().map(|u| u.bytes),
        Ok(two),
        "{name}: the same bytes add nothing"
    );
    let id = Uuid::parse_str(&uuid(1)).expect("uuid");
    f.store
        .delete(&who, id, Retention::Years(7))
        .expect("deletes");
    assert_eq!(
        f.store.usage().map(|u| u.bytes),
        Ok(two),
        "{name}: a delete frees nothing until the purge"
    );
    to(&f, &clock, START + time::Duration::days(2));
    assert_eq!(
        f.store
            .purge_due(Retention::Days(1))
            .expect("sweeps")
            .purged,
        2,
        "{name}"
    );
    assert_eq!(
        f.store.usage(),
        Ok(Usage::default()),
        "{name}: the purge frees both versions and the vCon"
    );
    new_version(&f.store, &who, &uuid(2), "second");
    let counted = f.store.usage().expect("usage");
    assert_eq!(
        f.store.recount(),
        Ok(counted),
        "{name}: the counter equals a recount"
    );
    let now = START + time::Duration::days(2);
    let examined = f
        .store
        .examine(Retention::Years(7), START, now)
        .expect("examines");
    assert_eq!(
        examined.usage,
        Some(counted),
        "{name}: check reads the counter"
    );
    assert_eq!(
        examined.counted, counted,
        "{name}: and counts the rows beside it"
    );
    f.store.forget_usage();
    let examined = f
        .store
        .examine(Retention::Years(7), START, now)
        .expect("examines");
    assert_eq!(
        examined.usage, None,
        "{name}: a tenant not counted shows no counter"
    );
    assert_eq!(
        examined.counted, counted,
        "{name}: its rows are still counted"
    );
}

fn a_create_past_the_quota_is_refused_and_leaves_nothing(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let name = "a_create_past_the_quota_is_refused_and_leaves_nothing";
    let one = length("s");
    let quota = bytes_quota(one);
    let (found, body) = vcon(&uuid(1), "s");
    assert!(
        matches!(
            f.store.create_within(&who, &found, &body, quota),
            Ok(Created::New(_))
        ),
        "{name}: a body that exactly fills the quota is stored"
    );
    let held = (f.held)();
    let (found, body) = vcon(&uuid(2), "s");
    assert_eq!(
        f.store.create_within(&who, &found, &body, quota),
        Err(StoreError::OverQuota(OverQuota {
            over: Over::Bytes,
            used: one,
            quota: one
        })),
        "{name}: one more body passes the quota"
    );
    assert_eq!((f.held)(), held, "{name}: the refused write left no object");
    assert_eq!(
        f.store.usage().map(|u| u.vcons),
        Ok(1),
        "{name}: usage is unchanged"
    );
    let vcons = Quota {
        bytes: None,
        vcons: Some(1),
    };
    assert!(
        matches!(
            f.store.create_within(&who, &found, &body, vcons),
            Err(StoreError::OverQuota(OverQuota {
                over: Over::Vcons,
                used: 1,
                quota: 1
            }))
        ),
        "{name}: a second vCon passes a quota of one"
    );
    let mut out = Vec::new();
    f.store.export(None, &mut out).expect("exports");
    let refused: Vec<serde_json::Value> = String::from_utf8(out)
        .expect("UTF-8")
        .lines()
        .map(|l| serde_json::from_str(l).expect("JSON"))
        .filter(|r: &serde_json::Value| r["action"] == "create" && r["status"] == 507)
        .collect();
    assert_eq!(
        refused.len(),
        2,
        "{name}: each refusal is recorded: {refused:?}"
    );
}

fn a_replace_past_the_quota_keeps_the_current_version(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let name = "a_replace_past_the_quota_keeps_the_current_version";
    let (first, body) = new_version(&f.store, &who, &uuid(1), "a longer first subject");
    let quota = bytes_quota(body.len() as u64);
    let (found, smaller) = vcon(&uuid(1), "short");
    assert!(
        matches!(
            f.store.replace_within(&who, first, &found, &smaller, quota),
            Err(StoreError::OverQuota(OverQuota {
                over: Over::Bytes,
                ..
            }))
        ),
        "{name}: a smaller body is refused too, since the old version is kept"
    );
    let id = Uuid::parse_str(&uuid(1)).expect("uuid");
    let current = f.store.get(&who, id).expect("reads");
    assert_eq!(
        (current.version, current.body.clone()),
        (first, body.clone()),
        "{name}: the current version is the first"
    );
    // A replace that fits at its first check, stopped before its last
    // while another write takes the room: the last check refuses it.
    let room = bytes_quota(body.len() as u64 + smaller.len() as u64);
    let racing = stopped(
        &f.store,
        |store| store.replace_within(&who, first, &found, &smaller, room),
        || {
            let (other, other_body) = vcon(&uuid(2), "s");
            f.store
                .create(&who, &other, &other_body)
                .expect("another write takes the room");
        },
    );
    assert!(
        matches!(racing, Err(StoreError::OverQuota(_))),
        "{name}: the stopped replace is refused at its commit, got {racing:?}"
    );
    assert_eq!(
        f.store.get(&who, id).map(|s| s.version),
        Ok(first),
        "{name}: the current version is still the first"
    );
}

/// A create stopped between its object and its row, while another create
/// of the uuid commits, answers as if it had come after it: the version
/// that is there for the same bytes, a conflict for others. Its own object
/// goes either way.
fn a_create_overtaken_by_another_answers_by_its_bytes(h: &dyn Harness) {
    let name = "a_create_overtaken_by_another_answers_by_its_bytes";
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let mut kept = Vec::new();
    for (n, other, same) in [(1, "first", true), (2, "second", false)] {
        let (found, body) = vcon(&uuid(n), "first");
        let answer = stopped(
            &f.store,
            |store| store.create(&who, &found, &body),
            || kept.push(new_version(&f.store, &who, &uuid(n), other).0),
        );
        let won = kept[kept.len() - 1];
        let wanted = if same {
            Ok(Created::Same(won))
        } else {
            Err(StoreError::Conflict)
        };
        assert_eq!(answer, wanted, "{name}: overtaken by {other:?}");
        assert_eq!(
            f.store.get(&who, found.uuid).map(|s| s.version),
            Ok(won),
            "{name}: {other:?} stays the current version"
        );
        assert!(
            others(&f.held, &kept).is_empty(),
            "{name}: the object of the create that lost to {other:?} is gone"
        );
    }
}

fn at_the_quota_everything_but_a_new_write_works(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let name = "at_the_quota_everything_but_a_new_write_works";
    let (_, body) = new_version(&f.store, &who, &uuid(1), "first");
    let full = bytes_quota(body.len() as u64);
    let lowered = bytes_quota(1);
    let id = Uuid::parse_str(&uuid(1)).expect("uuid");
    let (found, same) = vcon(&uuid(1), "first");
    for quota in [full, lowered] {
        assert!(
            matches!(
                f.store.create_within(&who, &found, &same, quota),
                Ok(Created::Same(_))
            ),
            "{name}: the bytes already current answer Same at the quota"
        );
    }
    assert!(f.store.get(&who, id).is_ok(), "{name}: a read works");
    f.store.set_hold(&who, id, true).expect("a hold works");
    f.store.set_hold(&who, id, false).expect("a release works");
    f.store
        .delete(&who, id, Retention::Years(7))
        .expect("a delete works");
    f.store.restore(&who, id).expect("a restore works");
    assert_eq!(
        f.store.usage().map(|u| (u.bytes, u.vcons)),
        Ok((body.len() as u64, 1)),
        "{name}: a quota lowered below usage deletes nothing, and a restore adds nothing"
    );
}

fn an_uncounted_tenant_is_counted_on_first_need(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let name = "an_uncounted_tenant_is_counted_on_first_need";
    new_version(&f.store, &who, &uuid(1), "first");
    new_version(&f.store, &who, &uuid(2), "second");
    let counted = f.store.usage().expect("usage");
    f.store.forget_usage();
    let (found, body) = vcon(&uuid(3), "third");
    f.store
        .create(&who, &found, &body)
        .expect("a write with no quota");
    f.store.forget_usage();
    assert_eq!(
        f.store
            .create_within(&who, &found, &body, bytes_quota(1))
            .map(|_| ()),
        Ok(()),
        "{name}: the bytes already current are Same even uncounted"
    );
    let (found, body) = vcon(&uuid(4), "fourth");
    assert!(
        matches!(
            f.store
                .create_within(&who, &found, &body, bytes_quota(counted.bytes)),
            Err(StoreError::OverQuota(_))
        ),
        "{name}: a write under a quota counts the tenant first, and is refused"
    );
    let third = length("third");
    assert_eq!(
        f.store.usage(),
        Ok(Usage {
            bytes: counted.bytes + third,
            versions: 3,
            vcons: 3
        }),
        "{name}: the count found every version"
    );
}

fn racing_creates_stop_exactly_at_the_quota(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let name = "racing_creates_stop_exactly_at_the_quota";
    let one = length("s");
    let quota = bytes_quota(one * 5);
    // A write stopped between its object and its last transaction while
    // the quota fills: the last transaction's check is the one that holds.
    let (found, body) = vcon(&uuid(99), "s");
    let stopped_write = stopped(
        &f.store,
        |store| store.create_within(&who, &found, &body, quota),
        || {
            for n in 1..=5 {
                let (found, body) = vcon(&uuid(n), "s");
                f.store
                    .create_within(&who, &found, &body, quota)
                    .expect("fills the quota");
            }
        },
    );
    assert!(
        matches!(stopped_write, Err(StoreError::OverQuota(_))),
        "{name}: the write that passed the first check is refused at its commit, got \
         {stopped_write:?}"
    );
    let store = &f.store;
    let outcomes: Vec<bool> = std::thread::scope(|scope| {
        let racers: Vec<_> = (10..26)
            .map(|n| {
                let who = &who;
                scope.spawn(move || {
                    let (found, body) = vcon(&uuid(n), "s");
                    store.create_within(who, &found, &body, quota).is_ok()
                })
            })
            .collect();
        racers
            .into_iter()
            .map(|r| r.join().expect("a racer"))
            .collect()
    });
    assert!(
        outcomes.iter().all(|ok| !ok),
        "{name}: a full tenant takes none of 16 racers"
    );
    let usage = f.store.usage().expect("usage");
    assert_eq!(usage.bytes, one * 5, "{name}: usage is exactly the quota");
    assert_eq!(f.store.recount(), Ok(usage), "{name}: and equals a recount");
    assert_eq!(
        f.store.pending_writes().expect("reads"),
        vec![],
        "{name}: no refused write leaves a pending row"
    );
    let racing_quota = bytes_quota(one * 10);
    let taken = std::thread::scope(|scope| {
        let racers: Vec<_> = (30..46)
            .map(|n| {
                let who = &who;
                scope.spawn(move || {
                    let (found, body) = vcon(&uuid(n), "s");
                    store
                        .create_within(who, &found, &body, racing_quota)
                        .is_ok()
                })
            })
            .collect();
        racers
            .into_iter()
            .filter_map(|r| r.join().expect("a racer").then_some(()))
            .count()
    });
    assert_eq!(
        taken, 5,
        "{name}: of 16 racers for 5 bodies of room, exactly 5 are stored"
    );
    assert_eq!(
        f.store.recount().map(|u| u.bytes),
        Ok(one * 10),
        "{name}: the tenant holds exactly its quota"
    );
}

fn create_then_get(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (version, body) = new_version(&f.store, &who, &uuid(1), "first");
    let stored = f
        .store
        .get(&who, Uuid::parse_str(&uuid(1)).expect("uuid"))
        .expect("reads");
    assert_eq!(
        (stored.version, stored.body),
        (version, body),
        "create_then_get: (stored.version, stored.body)"
    );
    let absent = Uuid::parse_str(&uuid(2)).expect("uuid");
    assert_eq!(
        f.store.get(&who, absent),
        Err(StoreError::NotFound),
        "create_then_get: f.store.get(&who, absent)"
    );
}

fn create_same_conflict_gone(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (version, body) = new_version(&f.store, &who, &uuid(1), "first");
    let (found, _) = vcon(&uuid(1), "first");
    assert_eq!(
        f.store.create(&who, &found, &body),
        Ok(Created::Same(version)),
        "create_same_conflict_gone: f.store.create(&who, &found, &body)"
    );
    let (other, other_body) = vcon(&uuid(1), "other");
    assert_eq!(
        f.store.create(&who, &other, &other_body),
        Err(StoreError::Conflict),
        "create_same_conflict_gone: f.store.create(&who, &other, &other_body)"
    );
    f.store
        .delete(&who, found.uuid, Retention::Years(7))
        .expect("deletes");
    assert_eq!(
        f.store.create(&who, &found, &body),
        Err(StoreError::Gone),
        "create_same_conflict_gone: f.store.create(&who, &found, &body)"
    );
}

fn forms_read_back(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (_, inner) = vcon(&uuid(2), "signed");
    let signed = format!(
        r#"{{"payload": "{}", "signatures": [{{"header": {{"x5c": ["Yw=="]}}, "protected": "eyJhbGciOiJSUzI1NiJ9", "signature": "cw"}}]}}"#,
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(inner)
    )
    .into_bytes();
    let encrypted = format!(
        r#"{{"unprotected": {{"uuid": "{}", "enc": "A256CBC-HS512"}}, "recipients": [{{"header": {{"alg": "RSA-OAEP"}}, "encrypted_key": "aw"}}], "iv": "aXY", "ciphertext": "Y3Q", "tag": "dGFn"}}"#,
        uuid(3)
    )
    .into_bytes();
    for (body, form) in [
        (signed, vcon::Form::Signed),
        (encrypted, vcon::Form::Encrypted),
    ] {
        let found = found(&body);
        f.store.create(&who, &found, &body).expect("stored");
        let stored = f.store.get(&who, found.uuid).expect("reads");
        assert_eq!(
            (stored.form, stored.body),
            (form, body.clone()),
            "forms_read_back: (stored.form, stored.body)"
        );
        assert_eq!(
            f.store.replace(&who, stored.version, &found, &body),
            Err(StoreError::Immutable),
            "forms_read_back: f.store.replace(&who, stored.version, &found, &body)"
        );
    }
}

/// An encrypted vCon written a second time. The server cannot read one, so
/// it cannot tell that two different bodies hold the same vCon: the bytes
/// first received stay, whatever is sent for the uuid after them. No later
/// write moves the time the uuid was first stored or the time of its
/// version, and none leaves a second object, or one that no row names, in
/// the storage. The second body writes the uuid without its hyphens, which
/// names the same vCon.
fn a_second_write_of_an_encrypted_vcon_moves_no_time_and_leaves_no_object(h: &dyn Harness) {
    let name = "a_second_write_of_an_encrypted_vcon_moves_no_time_and_leaves_no_object";
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let jwe = |uuid: &str, ciphertext: &str| {
        format!(
            r#"{{"unprotected": {{"uuid": "{uuid}", "enc": "A256CBC-HS512"}}, "recipients": [{{"header": {{"alg": "RSA-OAEP"}}, "encrypted_key": "aw"}}], "iv": "aXY", "ciphertext": "{ciphertext}", "tag": "dGFn"}}"#
        )
        .into_bytes()
    };
    let body = jwe(&uuid(1), "Y3Q");
    let first = found(&body);
    let version = match f.store.create(&who, &first, &body) {
        Ok(Created::New(version)) => version,
        other => panic!("{name}: a new vCon, got {other:?}"),
    };
    let listed = |store: &Store| {
        let all = ListQuery::new(None, None, None, None).expect("a query");
        store.list(&who, &all).expect("lists").vcons
    };
    let at_first = listed(&f.store);
    assert_eq!(
        at_first.iter().map(|v| v.version).collect::<Vec<_>>(),
        [version],
        "{name}: listed once, at its version"
    );
    let held = (f.held)();
    let unchanged = |store: &Store, after: &str| {
        assert_eq!(
            listed(store),
            at_first,
            "{name}: {after}: the time the uuid was first stored, its version and that version's time"
        );
        assert_eq!(
            (f.held)(),
            held,
            "{name}: {after}: no second object, and none that no row names"
        );
        assert_eq!(
            store.get(&who, first.uuid).expect("reads").body,
            body,
            "{name}: {after}: the bytes first received"
        );
    };

    clock.set(START + time::Duration::days(1));
    assert_eq!(
        f.store.create(&who, &first, &body),
        Ok(Created::Same(version)),
        "{name}: the same bytes again"
    );
    unchanged(&f.store, "the same bytes again");

    let again = jwe(&uuid(1).replace('-', "").to_uppercase(), "b3RoZXI");
    let second = found(&again);
    assert_eq!(
        second.uuid, first.uuid,
        "{name}: the uuid without hyphens names the same vCon"
    );
    assert_eq!(
        f.store.create(&who, &second, &again),
        Err(StoreError::Conflict),
        "{name}: other bytes for its uuid"
    );
    unchanged(&f.store, "a create with other bytes");
    for (what, found, bytes) in [
        ("the same bytes", &first, &body),
        ("other bytes", &second, &again),
    ] {
        assert_eq!(
            f.store.replace(&who, version, found, bytes),
            Err(StoreError::Immutable),
            "{name}: a replace with {what}"
        );
        unchanged(&f.store, "a replace");
    }

    clock.set(START + time::Duration::days(2));
    f.store
        .delete(&who, first.uuid, Retention::Years(7))
        .expect("deletes");
    assert_eq!(
        f.store.restore(&who, first.uuid),
        Ok(version),
        "{name}: restored at the version first stored"
    );
    unchanged(&f.store, "a delete and a restore");

    clock.set(START + time::Duration::days(3));
    let opened = (f.reopen)();
    assert_eq!(
        opened.create(&who, &first, &body),
        Ok(Created::Same(version)),
        "{name}: the same bytes to the Store opened again"
    );
    unchanged(&opened, "the Store opened again");
}

fn replace_rules(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let (absent, absent_body) = vcon(&uuid(9), "absent");
    assert_eq!(
        f.store
            .replace(&who, VersionId::generate(), &absent, &absent_body),
        Err(StoreError::NotFound),
        "replace_rules: f.store .replace(&who, VersionId::generate(), &absent, &a..."
    );
    let (first, _) = new_version(&f.store, &who, &uuid(1), "first");
    let (found, second) = vcon(&uuid(1), "second");
    assert_eq!(
        f.store
            .replace(&who, VersionId::generate(), &found, &second),
        Err(StoreError::PreconditionFailed),
        "replace_rules: f.store .replace(&who, VersionId::generate(), &found, &se..."
    );
    clock.set(START + time::Duration::seconds(1));
    let next = f
        .store
        .replace(&who, first, &found, &second)
        .expect("replaces");
    assert_eq!(
        f.store.get(&who, found.uuid).expect("reads").version,
        next,
        "replace_rules: f.store.get(&who, found.uuid).expect(\"reads\").version"
    );
    let kept = f.store.legal_versions(&who, found.uuid).expect("lists");
    assert_eq!(
        kept.iter()
            .map(|v| (v.version, v.current))
            .collect::<Vec<_>>(),
        [(first, false), (next, true)],
        "replace_rules: kept.iter().map(|v| (v.version, v.current)).collect::<Vec..."
    );
    f.store
        .delete(&who, found.uuid, Retention::Years(7))
        .expect("deletes");
    assert_eq!(
        f.store.replace(&who, next, &found, &second),
        Err(StoreError::Gone),
        "replace_rules: f.store.replace(&who, next, &found, &second)"
    );
}

fn delete_and_get(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    new_version(&f.store, &who, &uuid(1), "first");
    let id = Uuid::parse_str(&uuid(1)).expect("uuid");
    f.store
        .delete(&who, id, Retention::Years(7))
        .expect("deletes");
    assert_eq!(
        f.store.get(&who, id),
        Err(StoreError::Gone),
        "delete_and_get: f.store.get(&who, id)"
    );
    assert_eq!(
        f.store.delete(&who, id, Retention::Years(7)),
        Ok(()),
        "deleting again succeeds"
    );
    let never = Uuid::parse_str(&uuid(2)).expect("uuid");
    assert_eq!(
        f.store.delete(&who, never, Retention::Years(7)),
        Err(StoreError::NotFound),
        "delete_and_get: f.store.delete(&who, never, Retention::Years(7))"
    );
}

/// A vCon of two parties, Alice (0) and Bob (1), with a text of each.
pub(crate) fn parties_vcon(uuid: &str, subject: &str) -> (Inspection, Vec<u8>) {
    let body = format!(
        r#"{{"vcon": "0.4.0", "uuid": "{uuid}", "created_at": "2026-10-23T12:00:00Z", "subject": "{subject}",
        "parties": [{{"tel": "+15555550100", "name": "Alice"}}, {{"tel": "+15555550101", "name": "Bob"}}],
        "dialog": [{{"type": "text", "start": "2026-10-23T12:00:01Z", "parties": 0, "mediatype": "text/plain", "body": "from alice", "encoding": "none"}},
                   {{"type": "text", "start": "2026-10-23T12:00:02Z", "parties": 1, "mediatype": "text/plain", "body": "from bob", "encoding": "none"}}],
        "analysis": [], "attachments": []}}"#
    )
    .into_bytes();
    (found(&body), body)
}

/// An erasure writes one new version, destroys every other version of the
/// uuid with its sealed bytes, keeps the counter right, is refused under a
/// hold and for a stale tag, and leaves the rest of the tenant alone.
fn an_erasure_keeps_one_version_and_destroys_the_rest(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let (found, body) = parties_vcon(&uuid(1), "first");
    let Ok(Created::New(first)) = f.store.create(&who, &found, &body) else {
        panic!("a new vCon")
    };
    let (_, other) = new_version(&f.store, &who, &uuid(2), "untouched");
    let _ = other;
    let (again, second_body) = parties_vcon(&uuid(1), "second");
    let second = f
        .store
        .replace(&who, first, &again, &second_body)
        .expect("replaces");
    let id = found.uuid;
    let erase = |tag: VersionId, party: usize| {
        let request = crate::erasure::Request {
            party,
            ..Default::default()
        };
        f.store.erase_party(&who, id, tag, request, 1 << 20)
    };

    assert_eq!(
        erase(first, 0),
        Err(EraseError::Store(StoreError::PreconditionFailed)),
        "a tag that is not current"
    );
    f.store.set_hold(&who, id, true).expect("held");
    assert_eq!(erase(second, 0), Err(EraseError::UnderHold), "a hold");
    f.store.set_hold(&who, id, false).expect("released");
    assert_eq!(
        erase(second, 7),
        Err(EraseError::PartyNotFound),
        "a party that is not there"
    );

    let done = erase(second, 0).expect("erases");
    assert_ne!(done.version, second, "a new version");
    assert_eq!(
        (done.dialog, done.versions_purged),
        (vec![0], 2),
        "what the erasure says it did"
    );
    let read = f.store.get(&who, id).expect("reads");
    assert_eq!(read.version, done.version, "the new version is current");
    let text = String::from_utf8(read.body).expect("text");
    assert!(
        !text.contains("Alice") && !text.contains("from alice"),
        "{text}"
    );
    assert!(text.contains("Bob") && text.contains("from bob"), "{text}");
    assert_eq!(
        f.store
            .legal_versions(&who, id)
            .expect("lists")
            .iter()
            .map(|v| v.version)
            .collect::<Vec<_>>(),
        [done.version],
        "no older version is kept"
    );
    let mut kept = vec![done.version.to_string()];
    kept.push(
        f.store
            .get(&who, Uuid::parse_str(&uuid(2)).expect("uuid"))
            .expect("reads")
            .version
            .to_string(),
    );
    kept.sort();
    assert_eq!((f.held)(), kept, "only the live versions' bytes are kept");
    assert_eq!(f.store.check(), Ok(vec![]), "no damage");
    assert_eq!(
        f.store.usage().expect("usage"),
        f.store.recount().expect("recount"),
        "the counter follows the erasure"
    );
    let mut out = Vec::new();
    f.store.export(None, &mut out).expect("exports");
    let log: Vec<(String, String)> = String::from_utf8(out)
        .expect("UTF-8")
        .lines()
        .map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).expect("JSON");
            (
                v["action"].as_str().expect("action").to_owned(),
                v["status"].to_string(),
            )
        })
        .filter(|(action, _)| action == "erase_party" || action == "purge")
        .collect();
    let want = [
        ("erase_party", "412"),
        ("erase_party", "409"),
        ("erase_party", "404"),
        ("purge", "200"),
        ("purge", "200"),
        ("erase_party", "200"),
    ]
    .map(|(a, c)| (a.to_owned(), c.to_owned()));
    assert_eq!(log, want, "each call is recorded, refusals too");
    assert_eq!(
        erase(second, 0),
        Err(EraseError::Store(StoreError::PreconditionFailed)),
        "the version erased from is gone"
    );
    let reopened = (f.reopen)();
    assert_eq!(
        reopened.get(&who, id).expect("reads").version,
        done.version,
        "the erasure survives a reopen"
    );
}

/// An erasure reads the vCon, works, and writes, and holds nothing between:
/// whatever changes the vCon meanwhile wins. The erasure is refused by the
/// state it finds, recorded once, and leaves what is there as it is.
fn an_erasure_overtaken_between_its_steps_changes_nothing(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let asked = |party: usize| crate::erasure::Request {
        party,
        ..Default::default()
    };
    let replace = |id: Uuid, version: VersionId| {
        let (newer, body) = parties_vcon(&id.to_string(), "newer");
        f.store
            .replace(&who, version, &newer, &body)
            .expect("replaces");
    };
    let hold = |id: Uuid, _: VersionId| f.store.set_hold(&who, id, true).expect("held");
    let delete = |id: Uuid, _: VersionId| {
        f.store
            .delete(&who, id, Retention::Years(7))
            .expect("deletes");
    };
    let erase = |id: Uuid, version: VersionId| {
        f.store
            .erase_party(&who, id, version, asked(1), 1 << 20)
            .expect("erases the other party");
    };
    type Event<'a> = &'a dyn Fn(Uuid, VersionId);
    let events: [(&str, Event<'_>, EraseError, u64); 4] = [
        (
            "a replace",
            &replace,
            StoreError::PreconditionFailed.into(),
            412,
        ),
        ("a hold", &hold, EraseError::UnderHold, 409),
        ("a delete", &delete, StoreError::Gone.into(), 410),
        (
            "another erasure",
            &erase,
            StoreError::PreconditionFailed.into(),
            412,
        ),
    ];
    for (n, (what, event, refusal, status)) in (1..).zip(events) {
        let (found, body) = parties_vcon(&uuid(n), "first");
        let Ok(Created::New(first)) = f.store.create(&who, &found, &body) else {
            panic!("{what}: a new vCon")
        };
        let id = found.uuid;
        let read = f
            .store
            .to_erase(Actor::Key(who.key), id, first, asked(0), &|_| true)
            .unwrap_or_else(|e| panic!("{what}: reads: {e:?}"));
        let rewritten = f.store.rewrite(read, None, 1 << 20);
        event(id, first);
        // What a reader gets, which versions are kept, and their bytes.
        let state = || {
            (
                f.store.get(&who, id).map(|read| (read.version, read.body)),
                f.store
                    .legal_versions(&who, id)
                    .expect("lists")
                    .iter()
                    .map(|v| v.version)
                    .collect::<Vec<_>>(),
                (f.held)(),
            )
        };
        let before = state();

        assert_eq!(
            f.store.write_erasure(rewritten),
            Err(refusal),
            "{what} between the steps refuses the erasure"
        );

        assert_eq!(state(), before, "{what}: what it left stays as it is");
        let mut log = Vec::new();
        f.store.export(None, &mut log).expect("exports");
        let target = format!("{id}/0");
        let recorded: Vec<serde_json::Value> = String::from_utf8(log)
            .expect("UTF-8")
            .lines()
            .map(|line| serde_json::from_str(line).expect("JSON"))
            .filter(|r: &serde_json::Value| r["action"] == "erase_party" && r["target"] == target)
            .collect();
        assert_eq!(recorded.len(), 1, "{what}: one record: {recorded:?}");
        assert_eq!(recorded[0]["status"], status, "{what}: {recorded:?}");
    }
    assert_eq!(f.store.check(), Ok(vec![]), "no damage");
}

/// An erasure of a vCon whose bytes are lost or changed, or that the storage
/// does not give, is answered as a read is, and recorded once with its
/// status. It adds no version and destroys none.
fn an_erasure_that_cannot_read_the_vcon_is_recorded(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let [lost, altered, unread] = [1, 2, 3].map(|n| {
        let (found, body) = parties_vcon(&uuid(n), "first");
        let Ok(Created::New(version)) = f.store.create(&who, &found, &body) else {
            panic!("vCon {n} is new")
        };
        (found.uuid, version)
    });
    let erase = |store: &Store, (id, version): (Uuid, VersionId)| {
        let request = crate::erasure::Request::default();
        store.erase_party(&who, id, version, request, 1 << 20)
    };
    (f.lose)(lost.1);
    (f.alter)(altered.1);
    for (what, vcon) in [("lost", lost), ("altered", altered)] {
        assert_eq!(
            erase(&f.store, vcon),
            Err(EraseError::Store(StoreError::Damaged)),
            "its bytes are {what}"
        );
    }
    drop(f.store);
    let store = (f.unreadable)();
    assert_eq!(
        erase(&store, unread),
        Err(EraseError::Store(StoreError::Io)),
        "the storage does not give its bytes"
    );
    drop(store);

    let store = (f.reopen)();
    let mut log = Vec::new();
    store.export(None, &mut log).expect("exports");
    let log = String::from_utf8(log).expect("UTF-8");
    for (what, (id, version)) in [("lost", lost), ("altered", altered), ("unread", unread)] {
        let recorded: Vec<serde_json::Value> = log
            .lines()
            .map(|line| serde_json::from_str(line).expect("JSON"))
            .filter(|r: &serde_json::Value| {
                r["action"] == "erase_party" && r["target"] == format!("{id}/0")
            })
            .collect();
        assert_eq!(recorded.len(), 1, "{what}: one record: {recorded:?}");
        assert_eq!(recorded[0]["status"], 500, "{what}: {recorded:?}");
        assert_eq!(
            store
                .legal_versions(&who, id)
                .expect("lists")
                .iter()
                .map(|v| v.version)
                .collect::<Vec<_>>(),
            [version],
            "{what}: the version is as it was"
        );
    }
}

fn purge_timing_and_hold(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let days = Retention::Days(1);
    let (version, _) = new_version(&f.store, &who, &uuid(1), "first");
    let id = Uuid::parse_str(&uuid(1)).expect("uuid");
    f.store.delete(&who, id, days).expect("deletes");
    // A minute short: on a database the clock the purge reads runs on
    // while the check runs, and the second is purge.rs's own test.
    to(
        &f,
        &clock,
        START + time::Duration::days(1) - time::Duration::minutes(1),
    );
    assert_eq!(
        f.store.purge_due(days).expect("sweeps").purged,
        0,
        "purge_timing_and_hold: f.store.purge_due(days).expect(\"sweeps\").purged"
    );
    f.store.set_hold(&who, id, true).expect("holds");
    to(&f, &clock, START + time::Duration::days(2));
    assert_eq!(f.store.purge_due(days).expect("sweeps").purged, 0, "held");
    f.store.set_hold(&who, id, false).expect("releases");
    assert_eq!(
        f.store.purge_due(days).expect("sweeps").purged,
        1,
        "purge_timing_and_hold: f.store.purge_due(days).expect(\"sweeps\").purged"
    );
    assert_eq!(
        f.store.legal_get(&who, id, Some(version)),
        Err(StoreError::Gone),
        "purge_timing_and_hold: f.store.legal_get(&who, id, Some(version))"
    );
    assert_eq!(
        f.store.check(),
        Ok(Vec::new()),
        "purge_timing_and_hold: f.store.check()"
    );
    assert_eq!(
        f.store.counts().expect("counts").versions,
        0,
        "purge_timing_and_hold: f.store.counts().expect(\"counts\").versions"
    );
    // Retention zero erases inside the delete.
    new_version(&f.store, &who, &uuid(2), "second");
    let second = Uuid::parse_str(&uuid(2)).expect("uuid");
    f.store
        .delete(&who, second, Retention::Days(0))
        .expect("deletes");
    assert_eq!(
        f.store.counts().expect("counts").versions,
        0,
        "purge_timing_and_hold: f.store.counts().expect(\"counts\").versions"
    );
}

fn consent_lives_with_the_vcon_row(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let name = "consent_lives_with_the_vcon_row";
    let (first, _) = new_version(&f.store, &who, &uuid(1), "first");
    new_version(&f.store, &who, &uuid(2), "second");
    let (one, two) = (
        Uuid::parse_str(&uuid(1)).expect("uuid"),
        Uuid::parse_str(&uuid(2)).expect("uuid"),
    );
    let granted = Consent {
        purposes: vec!["support".to_owned(), "qa.review".to_owned()],
        scope: ConsentScope::Summary,
        expires_at: Some(START + time::Duration::days(30)),
        granted_by: Some("caller \u{e9} 1".to_owned()),
        revoked_at: None,
    };
    assert_eq!(
        f.store.consent(&who, one),
        Err(StoreError::NotFound),
        "{name}: a vCon with no record"
    );
    assert_eq!(
        f.store.set_consent(&who, one, &granted),
        Ok(granted.clone()),
        "{name}: set"
    );
    assert_eq!(
        f.store.consent(&who, two),
        Err(StoreError::NotFound),
        "{name}: another uuid's record is its own"
    );
    // The record is the catalog's: a new Store on it reads it back.
    let store = (f.reopen)();
    assert_eq!(
        store.consent(&who, one),
        Ok(granted.clone()),
        "{name}: after reopening"
    );
    // A replace makes a new version and keeps the record; the record
    // makes no version.
    let (found, body) = vcon(&uuid(1), "first, replaced");
    let second = store.replace(&who, first, &found, &body).expect("replaces");
    assert_ne!(second, first, "{name}: a replace makes a version");
    assert_eq!(
        store.consent(&who, one),
        Ok(granted.clone()),
        "{name}: after a replace"
    );
    clock.set(START + time::Duration::hours(1));
    store.revoke_consent(&who, one).expect("revokes");
    let revoked = store.consent(&who, one).expect("reads");
    assert!(
        revoked.revoked_at.is_some(),
        "{name}: revoked_at is set by the revoke"
    );
    assert_eq!(
        Consent {
            revoked_at: None,
            ..revoked.clone()
        },
        granted,
        "{name}: the rest of the record is kept"
    );
    let again = Consent {
        scope: ConsentScope::Full,
        ..granted.clone()
    };
    assert_eq!(
        store.set_consent(&who, one, &again),
        Ok(again.clone()),
        "{name}: a set after a revoke clears it"
    );
    // A delete and a purge take the vCon's row, and the record with it.
    let days = Retention::Days(1);
    store.delete(&who, one, days).expect("deletes");
    assert_eq!(
        store.consent(&who, one),
        Err(StoreError::Gone),
        "{name}: a deleted uuid"
    );
    to(&f, &clock, START + time::Duration::days(3));
    assert_eq!(
        store.purge_due(days).expect("sweeps").purged,
        2,
        "{name}: both versions of the uuid"
    );
    assert_eq!(
        store.revoke_consent(&who, one),
        Err(StoreError::Gone),
        "{name}: a purged uuid"
    );
    assert_eq!(
        store.consent(&who, two),
        Err(StoreError::NotFound),
        "{name}: the other uuid is untouched"
    );
    assert_eq!(store.check(), Ok(Vec::new()), "{name}: check");
}

/// The page of a list that asks for consent: the vCons a record allows,
/// newest first, over steps that find nothing, and no cursor after the last.
fn a_page_under_consent_holds_the_vcons_with_a_record(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let id = |n| Uuid::parse_str(&uuid(n)).expect("uuid");
    let record = |purpose: &str, expires_at| Consent {
        purposes: vec![purpose.to_owned()],
        scope: ConsentScope::Summary,
        expires_at,
        granted_by: None,
        revoked_at: None,
    };
    for n in 1..=9 {
        new_version(&f.store, &who, &uuid(n), "first");
        let record = match n {
            1 | 4 | 5 | 8 => record("support", None),
            2 => record("billing", None),
            3 => record("support", Some(START - time::Duration::days(1))),
            _ => continue,
        };
        f.store
            .set_consent(&who, id(n), &record)
            .expect("the record is kept");
    }
    f.store.revoke_consent(&who, id(8)).expect("revokes");
    let asked = |purpose: Option<&str>, required| Asked {
        purpose: purpose.map(str::to_owned),
        required,
    };
    let pages = |asked: &Asked, limit| {
        let (mut seen, mut cursor) = (Vec::new(), None);
        loop {
            let query = ListQuery {
                limit,
                cursor,
                since: None,
                until: None,
            };
            let page = f.store.list_for(&who, &query, asked).expect("lists");
            assert!(
                page.next.is_none() || page.vcons.len() == limit as usize,
                "a page that is not the last is full"
            );
            seen.extend(page.vcons.iter().map(|v| v.uuid));
            cursor = page.next;
            if cursor.is_none() {
                return seen;
            }
        }
    };
    for limit in [1, 2, 3, 50] {
        assert_eq!(
            pages(&asked(Some("support"), true), limit),
            [id(5), id(4), id(1)],
            "{limit} a page"
        );
        assert!(pages(&asked(None, true), limit).is_empty(), "no purpose");
        assert_eq!(
            pages(&asked(Some("support"), false), limit).len(),
            9,
            "consent is not required"
        );
    }
}

/// Each vCon is allowed and a page ends at each time, two vCons to a time
/// where the catalog keeps the store's clock: a catalog that orders the vCons
/// of one time by something other than the uuid must still go on with the time
/// before. Where that order is by chance a fault shows in all but about one
/// run in forty.
fn a_page_under_consent_that_ends_early_repeats_and_loses_none(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let record = Consent {
        purposes: vec!["support".to_owned()],
        scope: ConsentScope::Summary,
        expires_at: None,
        granted_by: None,
        revoked_at: None,
    };
    let mut all = Vec::new();
    for n in 0..40 {
        clock.set(START + time::Duration::minutes(i64::from(n / 2)));
        new_version(&f.store, &who, &uuid(n), "first");
        let id = Uuid::parse_str(&uuid(n)).expect("uuid");
        f.store
            .set_consent(&who, id, &record)
            .expect("the record is kept");
        all.push(id);
    }
    let asked = Asked {
        purpose: Some("support".to_owned()),
        required: true,
    };
    let (mut seen, mut cursor, mut pages) = (Vec::new(), None, 0);
    loop {
        let query = ListQuery {
            limit: 50,
            cursor,
            since: None,
            until: None,
        };
        let page = f.store.page_ending_after(&query, &asked, 1).expect("lists");
        seen.extend(page.vcons.iter().map(|v| v.uuid));
        pages += 1;
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
        assert!(pages < 100, "the cursors end");
    }
    seen.sort_unstable();
    all.sort_unstable();
    assert!(seen == all, "each vCon is given once");
    assert!(pages >= 20, "a page for each time: {pages}");
}

fn expiry_and_renewal_live_with_the_vcon_row(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let name = "expiry_and_renewal_live_with_the_vcon_row";
    for n in 1..=3 {
        new_version(&f.store, &who, &uuid(n), "first");
    }
    let (one, two, three) = (
        Uuid::parse_str(&uuid(1)).expect("uuid"),
        Uuid::parse_str(&uuid(2)).expect("uuid"),
        Uuid::parse_str(&uuid(3)).expect("uuid"),
    );
    // A setting made long ago: the floor is below every time the catalog
    // keeps, whichever clock it keeps them by.
    let live = Live {
        period: Retention::Days(30),
        since: START - time::Duration::days(1000),
    };
    let expire = |store: &Store| {
        store
            .expire_due_until(live, &|| false)
            .expect("an expiry step")
            .expired
    };
    let is_live = |store: &Store, uuid: Uuid| match store.get(&who, uuid) {
        Ok(_) => true,
        Err(StoreError::Gone) => false,
        Err(other) => panic!("{name}: neither live nor gone: {other:?}"),
    };
    f.store.set_hold(&who, three, true).expect("held");
    to(&f, &clock, START + time::Duration::days(10));
    assert_eq!(f.store.renew(&who, two), Ok(()), "{name}: renewed");
    assert_eq!(
        f.store.renew(&who, Uuid::from_u128(9)),
        Err(StoreError::NotFound),
        "{name}: a uuid never stored"
    );

    to(
        &f,
        &clock,
        START + time::Duration::days(30) - time::Duration::minutes(1),
    );
    assert_eq!(expire(&f.store), 0, "{name}: a minute short of the period");
    to(
        &f,
        &clock,
        START + time::Duration::days(30) + time::Duration::minutes(1),
    );
    assert_eq!(
        expire(&f.store),
        1,
        "{name}: only the vCon neither renewed nor held"
    );
    assert!(!is_live(&f.store, one), "{name}: the first is gone");
    assert!(is_live(&f.store, two), "{name}: the renewed one is live");
    assert!(is_live(&f.store, three), "{name}: the held one is live");
    assert_eq!(
        f.store.renew(&who, one),
        Err(StoreError::Gone),
        "{name}: an expired vCon is not renewed"
    );

    // The renewal is the catalog's: a new Store on it judges by it.
    let store = (f.reopen)();
    to(
        &f,
        &clock,
        START + time::Duration::days(40) - time::Duration::minutes(1),
    );
    assert_eq!(
        expire(&store),
        0,
        "{name}: a minute short of the renewal's period"
    );
    to(
        &f,
        &clock,
        START + time::Duration::days(40) + time::Duration::minutes(1),
    );
    assert_eq!(expire(&store), 1, "{name}: a period after the renewal");
    assert!(is_live(&store, three), "{name}: the held vCon stays");
    store.set_hold(&who, three, false).expect("released");
    assert_eq!(expire(&store), 1, "{name}: due once released");

    // The vCons expired are deleted: purged when their retention passes,
    // with the rows and the renewal with them.
    let days = Retention::Days(1);
    assert_eq!(
        store.purge_due(days).expect("sweeps").purged,
        3,
        "{name}: a version for each vCon"
    );
    for uuid in [one, two, three] {
        assert_eq!(
            store.renew(&who, uuid),
            Err(StoreError::Gone),
            "{name}: a purged uuid"
        );
    }
    assert_eq!(store.check(), Ok(Vec::new()), "{name}: check");
}

fn legal_reads_and_restore(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (version, body) = new_version(&f.store, &who, &uuid(1), "first");
    let id = Uuid::parse_str(&uuid(1)).expect("uuid");
    f.store
        .delete(&who, id, Retention::Years(7))
        .expect("deletes");
    let read = f.store.legal_get(&who, id, None).expect("legal read");
    assert!(read.deleted, "legal_reads_and_restore: read.deleted");
    assert_eq!(
        read.stored.body, body,
        "legal_reads_and_restore: read.stored.body"
    );
    assert_eq!(
        f.store.restore(&who, id),
        Ok(version),
        "legal_reads_and_restore: f.store.restore(&who, id)"
    );
    assert_eq!(
        f.store.restore(&who, id),
        Err(StoreError::NotDeleted),
        "legal_reads_and_restore: f.store.restore(&who, id)"
    );
    assert_eq!(
        f.store.get(&who, id).expect("live again").body,
        body,
        "legal_reads_and_restore: f.store.get(&who, id).expect(\"live again\").body"
    );
    let never = Uuid::parse_str(&uuid(2)).expect("uuid");
    assert_eq!(
        f.store.legal_get(&who, never, None).map(|_| ()),
        Err(StoreError::NotFound),
        "legal_reads_and_restore: f.store.legal_get(&who, never, None).map(|_| ())"
    );
    assert_eq!(
        f.store.set_hold(&who, never, true),
        Err(StoreError::NotFound),
        "legal_reads_and_restore: f.store.set_hold(&who, never, true)"
    );
}

fn list_pages(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    for n in 1..=5 {
        clock.set(START + time::Duration::seconds(i64::from(n)));
        new_version(&f.store, &who, &uuid(n), "listed");
    }
    let mut seen = Vec::new();
    let mut cursor: Option<Cursor> = None;
    loop {
        let text = cursor.map(|c| c.to_string());
        let query = ListQuery::new(Some(2), text.as_deref(), None, None).expect("a query");
        let page = f.store.list(&who, &query).expect("lists");
        seen.extend(page.vcons.iter().map(|v| v.uuid.to_string()));
        match page.next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    let newest_first: Vec<String> = (1..=5).rev().map(uuid).collect();
    assert_eq!(seen, newest_first, "list_pages: seen");
}

/// Steps of any size pass over no version and repeat none, also where many
/// versions have one store time, and a replaced, a deleted and a later one
/// are among them.
fn the_kept_versions_in_steps_are_the_kept_versions(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let (first, _) = new_version(&f.store, &who, &uuid(1), "first");
    for n in 2..=5 {
        new_version(&f.store, &who, &uuid(n), "at the same time");
    }
    let id = Uuid::parse_str(&uuid(2)).expect("uuid");
    f.store
        .delete(&who, id, Retention::Years(7))
        .expect("deletes");
    clock.set(START + time::Duration::seconds(1));
    let (found, body) = vcon(&uuid(1), "second");
    f.store
        .replace(&who, first, &found, &body)
        .expect("replaces");
    let all: Vec<VersionId> = f
        .store
        .kept_versions(None, None)
        .expect("lists")
        .iter()
        .map(|kept| kept.version)
        .collect();
    assert_eq!(all.len(), 6, "every version is kept");
    for rows in [1, 2, 4, 6, 7] {
        let mut seen = Vec::new();
        let mut after = None;
        loop {
            let step = f.store.kept_after(after, rows).expect("lists");
            let Some(last) = step.last() else { break };
            assert!(step.len() <= rows as usize, "no more than {rows}");
            after = Some((last.stored_at, last.version));
            seen.extend(step.iter().map(|kept| kept.version));
        }
        assert_eq!(seen, all, "in steps of {rows}");
    }
}

fn audit_records_and_pages(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    new_version(&f.store, &who, &uuid(1), "first");
    let id = Uuid::parse_str(&uuid(1)).expect("uuid");
    f.store.get(&who, id).expect("reads");
    let mut out = Vec::new();
    f.store.export(None, &mut out).expect("exports");
    let actions: Vec<String> = String::from_utf8(out)
        .expect("UTF-8")
        .lines()
        .map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).expect("JSON");
            format!("{} {}", v["action"].as_str().expect("action"), v["status"])
        })
        .collect();
    assert_eq!(
        actions,
        ["create 201", "read 200"],
        "audit_records_and_pages: actions"
    );
    let query = crate::audit::AuditQuery::new(Some(1), Some(1)).expect("a query");
    let page = f.store.audit_page(&who, &query).expect("a page");
    assert_eq!(
        String::from_utf8(page).expect("UTF-8").lines().count(),
        1,
        "audit_records_and_pages: String::from_utf8(page).expect(\"UTF-8\").lines().count()"
    );
}

/// A read states the purpose it named, whether it was answered or refused;
/// a store states the signer its vCon claims when it accepts it, and a
/// store it refuses states none; every other record states neither. The
/// export shows the members only where there is a value, and each leaf
/// is a leaf of the log: the one rule on every backend.
fn audit_records_state_purpose_and_signer(h: &dyn Harness) {
    use crate::audit::Action;
    use crate::audit::chain::{Check, Signer, leaf_hash};
    use crate::reveal::Part;
    use serde_json::json;

    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let id = Uuid::parse_str(&uuid(1)).expect("uuid");
    let signed = |check| Signer {
        kid: "key-1".to_owned(),
        alg: "ES256".to_owned(),
        check,
    };
    let verified = signed(Some(Check::Verified));
    let (found, body) = vcon(&uuid(1), "first");
    let quota = Quota::default();
    let first = match f
        .store
        .create_signed(&who, &found, Some(&verified), &body, quota)
    {
        Ok(Created::New(version)) => version,
        other => panic!("a new vCon, got {other:?}"),
    };
    assert!(
        matches!(
            f.store
                .create_signed(&who, &found, Some(&verified), &body, quota),
            Ok(Created::Same(_))
        ),
        "the same bytes are accepted as they are current"
    );
    let read_for = |id, action, purpose| {
        f.store
            .read_as(&who, id, action, Some(purpose), &|_| true)
            .map(drop)
    };
    read_for(id, Action::Read, "support").expect("a read");
    f.store.get(&who, id).expect("a read with no purpose");
    read_for(id, Action::Reveal(Part::Subject), "qa.review").expect("a reveal");
    read_for(id, Action::ReadMasked, "support").expect("a masked read");
    let other = Uuid::parse_str(&uuid(2)).expect("uuid");
    assert_eq!(
        read_for(other, Action::Read, "support"),
        Err(StoreError::NotFound),
        "a read of a vCon that is not there"
    );
    let (changed_found, changed) = vcon(&uuid(1), "second");
    assert_eq!(
        f.store
            .create_signed(&who, &changed_found, Some(&verified), &changed, quota)
            .map(drop),
        Err(StoreError::Conflict),
        "another body for a uuid that is there is refused"
    );
    let unverified = signed(Some(Check::Unverified));
    f.store
        .replace_signed(
            &who,
            first,
            &changed_found,
            Some(&unverified),
            &changed,
            quota,
        )
        .expect("a replace");

    let mut out = Vec::new();
    f.store.export(None, &mut out).expect("exports");
    let text = String::from_utf8(out).expect("UTF-8");
    let members: Vec<serde_json::Value> = text
        .lines()
        .map(|line| {
            let record: serde_json::Value = serde_json::from_str(line).expect("JSON");
            json!([
                record["action"],
                record["status"],
                record.get("purpose"),
                record.get("signer"),
            ])
        })
        .collect();
    let key = |check: &str| json!({"alg": "ES256", "kid": "key-1", "check": check});
    assert_eq!(
        members,
        [
            json!(["create", 201, null, key("verified")]),
            json!(["create", 200, null, key("verified")]),
            json!(["read", 200, "support", null]),
            json!(["read", 200, null, null]),
            json!(["reveal_subject", 200, "qa.review", null]),
            json!(["read_masked", 200, "support", null]),
            json!(["read", 404, "support", null]),
            json!(["create", 409, null, null]),
            json!(["replace", 200, null, key("unverified")]),
        ],
        "each record's action, status, purpose and signer"
    );
    for line in crate::audit::lines::parse(&text).expect("export lines") {
        let (n, leaf) = (line.n.expect("a place"), line.leaf.expect("a leaf"));
        assert_eq!(
            leaf,
            leaf_hash(f.store.log_id(), n, &line.record()),
            "the leaf at {n} is the leaf of the record as exported"
        );
    }
}

/// Reads at once from eight threads, of three vCons, one of them deleted
/// first: each read is answered as it would be alone and recorded once.
/// Reads that reach their record together share one commit, each in a
/// part of its own (store/group.rs), so this runs that path on every
/// backend.
fn reads_at_once_are_each_answered_and_recorded(h: &dyn Harness) {
    const THREADS: usize = 8;
    const EACH: usize = 12;
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (_, a) = new_version(&f.store, &who, &uuid(1), "a");
    let (_, b) = new_version(&f.store, &who, &uuid(2), "b");
    new_version(&f.store, &who, &uuid(3), "c");
    let ids: Vec<Uuid> = (1..=3)
        .map(|n| Uuid::parse_str(&uuid(n)).expect("uuid"))
        .collect();
    f.store
        .delete(&who, ids[2], Retention::Years(7))
        .expect("deletes");
    std::thread::scope(|scope| {
        for t in 0..THREADS {
            let (store, who, ids, a, b) = (&f.store, &who, &ids, &a, &b);
            scope.spawn(move || {
                for i in 0..EACH {
                    let id = ids[(t + i) % 3];
                    let got = store.get(who, id).map(|s| s.body);
                    let want = match (t + i) % 3 {
                        0 => Ok(a.clone()),
                        1 => Ok(b.clone()),
                        _ => Err(StoreError::Gone),
                    };
                    assert_eq!(got, want, "reads_at_once: thread {t} read {i}");
                }
            });
        }
    });
    let mut out = Vec::new();
    f.store.export(None, &mut out).expect("exports");
    let mut reads = [0_usize; 2];
    for line in String::from_utf8(out).expect("UTF-8").lines() {
        let v: serde_json::Value = serde_json::from_str(line).expect("JSON");
        if v["action"] == "read" {
            match v["status"].as_u64() {
                Some(200) => reads[0] += 1,
                Some(410) => reads[1] += 1,
                other => panic!("reads_at_once: a read recorded as {other:?}"),
            }
        }
    }
    let gone = (0..THREADS)
        .flat_map(|t| (0..EACH).map(move |i| (t + i) % 3))
        .filter(|&n| n == 2)
        .count();
    assert_eq!(
        reads,
        [THREADS * EACH - gone, gone],
        "reads_at_once: one record for each read, by its outcome"
    );
}

fn rewrap_moves_every_key(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    for n in 1..=3 {
        new_version(&f.store, &who, &uuid(n), "kept");
    }
    let new = Key::generate().expect("key");
    assert_eq!(
        f.store.rewrap(&new, 2),
        Ok(2),
        "rewrap_moves_every_key: f.store.rewrap(&new, 2)"
    );
    assert_eq!(
        f.store.rows_under_other_keys(),
        Ok(2),
        "rewrap_moves_every_key: f.store.rows_under_other_keys()"
    );
    assert_eq!(
        f.store.rewrap(&new, 2),
        Ok(1),
        "rewrap_moves_every_key: f.store.rewrap(&new, 2)"
    );
    assert_eq!(
        f.store.rewrap(&new, 2),
        Ok(0),
        "rewrap_moves_every_key: f.store.rewrap(&new, 2)"
    );
    assert_eq!(
        f.store.rows_under_other_keys(),
        Ok(3),
        "rewrap_moves_every_key: f.store.rows_under_other_keys()"
    );
}

fn check_and_counts(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    new_version(&f.store, &who, &uuid(1), "first");
    let id = Uuid::parse_str(&uuid(1)).expect("uuid");
    f.store.set_hold(&who, id, true).expect("holds");
    let counts = f.store.counts().expect("counts");
    assert_eq!(
        (counts.versions, counts.held),
        (1, 1),
        "check_and_counts: (counts.versions, counts.held)"
    );
    assert_eq!(
        f.store.check(),
        Ok(Vec::new()),
        "check_and_counts: f.store.check()"
    );
}

fn reopen_keeps_everything(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (version, body) = new_version(&f.store, &who, &uuid(1), "first");
    drop(f.store);
    let store = (f.reopen)();
    let stored = store
        .get(&who, Uuid::parse_str(&uuid(1)).expect("uuid"))
        .expect("reads after reopening");
    assert_eq!(
        (stored.version, stored.body),
        (version, body),
        "reopen_keeps_everything: (stored.version, stored.body)"
    );
}

/// `Fresh::held`, `lose` and `alter` for `objects` and, if the Store has
/// them, `packs`. A pack file is read whole for the version ids of its
/// rows; with every version packed alone (the packer runs after every
/// write), losing or altering a version's file touches no other version.
pub(crate) fn blobs(
    objects: Arc<dyn Objects>,
    packs: Option<Arc<dyn crate::backend::Packs>>,
    plant: SharedPlant,
) -> (Held, Touch, Touch) {
    let files = {
        let packs = packs.clone();
        move || -> Vec<(String, Vec<VersionId>)> {
            let Some(packs) = &packs else {
                return Vec::new();
            };
            packs
                .list()
                .expect("lists the pack files")
                .into_iter()
                .filter(|name| crate::backend::pack::parse_name(name).is_some())
                .map(|name| {
                    let size = packs.size(&name).expect("a length").expect("there");
                    let bytes = packs.read(&name, 0, size).expect("reads the file");
                    let versions = crate::backend::pack::tests::versions_in(&bytes);
                    (name, versions)
                })
                .collect()
        }
    };
    let files = Arc::new(files);
    let held = {
        let (objects, files) = (objects.clone(), files.clone());
        Box::new(move || {
            let mut names = objects.list().expect("lists the objects");
            for (_, versions) in files() {
                names.extend(versions.iter().map(VersionId::to_string));
            }
            names.sort();
            names
        })
    };
    let file_of = {
        let files = files.clone();
        move |version: VersionId| {
            files()
                .into_iter()
                .find(|(_, versions)| versions.contains(&version))
                .map(|(name, versions)| {
                    assert_eq!(versions.len(), 1, "{name} holds this version alone");
                    name
                })
        }
    };
    let lose = {
        let (objects, packs, file_of) = (objects.clone(), packs.clone(), file_of.clone());
        Box::new(move |version: VersionId| match (file_of(version), &packs) {
            (Some(name), Some(packs)) => packs.remove(&name).expect("removes the file"),
            _ => objects
                .remove_name(&version.to_string())
                .expect("removes the object"),
        })
    };
    let alter = Box::new(move |version: VersionId| match (file_of(version), &packs) {
        (Some(name), Some(packs)) => {
            packs.remove(&name).expect("removes the file");
            assert!(
                packs.put_new(&name, b"not a pack file").expect("writes"),
                "the name is free again"
            );
        }
        _ => plant(&version.to_string(), b"not a sealed body"),
    });
    (held, lose, alter)
}

/// A purged version's object is gone from the storage, not only from the
/// catalog: after a sweep, and when retention zero erases in the delete.
fn purge_removes_the_object(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let days = Retention::Days(1);
    let (swept, _) = new_version(&f.store, &who, &uuid(1), "first");
    let (erased, _) = new_version(&f.store, &who, &uuid(2), "second");
    let (live, _) = new_version(&f.store, &who, &uuid(3), "third");
    let mut all = vec![swept.to_string(), erased.to_string(), live.to_string()];
    all.sort();
    assert_eq!((f.held)(), all, "purge_removes_the_object: one object each");
    let first = Uuid::parse_str(&uuid(1)).expect("uuid");
    f.store.delete(&who, first, days).expect("deletes");
    to(&f, &clock, START + time::Duration::days(2));
    assert_eq!(
        f.store.purge_due(days).expect("sweeps").purged,
        1,
        "purge_removes_the_object: the sweep purges the deleted version"
    );
    let second = Uuid::parse_str(&uuid(2)).expect("uuid");
    f.store
        .delete(&who, second, Retention::Days(0))
        .expect("deletes");
    assert_eq!(
        (f.held)(),
        [live.to_string()],
        "purge_removes_the_object: only the live version's object is kept"
    );
}

/// Start-up recovery applies the catalog rule: an object with no row, and
/// a temporary one, is garbage and removed; a version with a row keeps its
/// object; a name that is not a version id is not the server's and stays.
fn recovery_removes_only_garbage(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (version, body) = new_version(&f.store, &who, &uuid(1), "first");
    let garbage = VersionId::generate().to_string();
    let temporary = format!("{}.tmp", VersionId::generate());
    let foreign = "not-a-version";
    for name in [garbage.as_str(), temporary.as_str(), foreign] {
        (f.plant)(name, b"no row names this");
    }
    drop(f.store);
    let store = (f.reopen)();
    let mut expected = vec![version.to_string(), foreign.to_owned()];
    expected.sort();
    assert_eq!(
        (f.held)(),
        expected,
        "recovery_removes_only_garbage: the objects left after recovery"
    );
    assert_eq!(
        store
            .get(&who, Uuid::parse_str(&uuid(1)).expect("uuid"))
            .expect("reads")
            .body,
        body,
        "recovery_removes_only_garbage: the stored vCon reads back"
    );
}

/// A purge whose object was already lost (removed by hand, or by a purge
/// cut off after its commit) still purges: the row goes, the sweep goes
/// on, and nothing is left for `check` to report.
fn purge_of_a_lost_object_finishes(h: &dyn Harness) {
    let clock = TestClock::at(START);
    let f = h.fresh(clock.clone());
    let who = caller();
    let days = Retention::Days(1);
    let (lost, _) = new_version(&f.store, &who, &uuid(1), "first");
    new_version(&f.store, &who, &uuid(2), "second");
    for n in [1, 2] {
        let id = Uuid::parse_str(&uuid(n)).expect("uuid");
        f.store.delete(&who, id, days).expect("deletes");
    }
    (f.lose)(lost);
    to(&f, &clock, START + time::Duration::days(2));
    assert_eq!(
        f.store.purge_due(days).map(|r| r.purged),
        Ok(2),
        "purge_of_a_lost_object_finishes: both versions are purged"
    );
    assert_eq!(
        f.store.check(),
        Ok(Vec::new()),
        "purge_of_a_lost_object_finishes: f.store.check()"
    );
    assert!(
        (f.held)().is_empty(),
        "purge_of_a_lost_object_finishes: no object is left"
    );
}

/// Every read that opens a version answers `expected` for `uuid(n)`,
/// whose current version is `version`: get, a create of the same body,
/// and the legal reads of its current version and of `version` by id.
fn reads_answer(
    store: &Store,
    who: &Caller,
    n: u8,
    version: VersionId,
    expected: StoreError,
    check: &str,
) {
    let (found, body) = vcon(&uuid(n), "first");
    let id = found.uuid;
    assert_eq!(store.get(who, id).err(), Some(expected), "{check}: get");
    assert_eq!(
        store.create(who, &found, &body).err(),
        Some(expected),
        "{check}: create of the same body"
    );
    for asked in [None, Some(version)] {
        assert_eq!(
            store.legal_get(who, id, asked).err(),
            Some(expected),
            "{check}: legal_get {asked:?}"
        );
    }
}

/// Damage is the stored data itself gone bad: an object a row names that
/// the storage no longer holds, or one that does not open. Each read
/// answers Damaged, and `examine` lists exactly those versions.
fn a_lost_or_altered_object_is_damage(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (lost, _) = new_version(&f.store, &who, &uuid(1), "first");
    let (altered, _) = new_version(&f.store, &who, &uuid(2), "first");
    new_version(&f.store, &who, &uuid(3), "first");
    (f.lose)(lost);
    (f.alter)(altered);
    let check = "a_lost_or_altered_object_is_damage";
    reads_answer(&f.store, &who, 1, lost, StoreError::Damaged, check);
    reads_answer(&f.store, &who, 2, altered, StoreError::Damaged, check);
    let mut expected = vec![lost, altered];
    expected.sort_by_key(|v| v.0);
    assert_eq!(
        f.store
            .examine(Retention::Years(7), START, START)
            .map(|e| e.damaged),
        Ok(expected),
        "{check}: examine lists the lost and the altered version"
    );
}

/// A read the storage fails (it cannot be reached, refuses, or does not
/// answer) says nothing about the stored data: each read answers Io, not
/// Damaged, and `examine` fails rather than list a sound version as
/// damaged.
fn an_object_the_storage_cannot_read_is_a_failure(h: &dyn Harness) {
    let f = h.fresh(TestClock::at(START));
    let who = caller();
    let (version, _) = new_version(&f.store, &who, &uuid(1), "first");
    drop(f.store);
    let store = (f.unreadable)();
    let check = "an_object_the_storage_cannot_read_is_a_failure";
    reads_answer(&store, &who, 1, version, StoreError::Io, check);
    let examined = store.examine(Retention::Years(7), START, START).err();
    assert!(
        matches!(examined, Some(ExamineError::Objects { .. })),
        "{check}: examine fails as the storage's, not the catalog's: {examined:?}"
    );
    drop(store);
    let (found, body) = vcon(&uuid(1), "first");
    assert_eq!(
        (f.reopen)().create(&who, &found, &body),
        Ok(Created::Same(version)),
        "{check}: the version reads again once the storage does"
    );
}

/// The local backend on a temporary directory.
#[cfg(test)]
mod local {
    /// Writes the object file `name` over the one there, or into `dir`
    /// itself, where recovery and reads look too.
    pub(super) fn plant_file(dir: &std::path::Path, name: &str, bytes: &[u8]) {
        let below = dir.join(name.get(..2).unwrap_or(name)).join(name);
        let file = if below.is_file() {
            below
        } else {
            dir.join(name)
        };
        std::fs::write(file, bytes).expect("plants an object file");
    }

    /// Gives each file in `dir` and the directories in it the mode `mode`.
    fn chmod_files(dir: &std::path::Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        for entry in std::fs::read_dir(dir).expect("objects") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                chmod_files(&path, mode);
            } else {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))
                    .expect("chmod");
            }
        }
    }

    use super::*;
    use crate::backend::local::LocalObjects;
    use crate::envelope;
    use crate::fs::OsFs;
    use crate::ids::TenantId;

    struct Local(tempfile::TempDir);

    impl Harness for Local {
        fn fresh(&self, clock: Arc<TestClock>) -> Fresh {
            let dir = self.0.path().join(TenantId::generate().to_string());
            std::fs::create_dir(&dir).expect("tenant directory");
            let key = Key::generate().expect("key");
            let master = Key::generate().expect("master");
            let ctx = envelope::Context::Tenant {
                tenant: TenantId([0x11; 16]),
            };
            let wrapped = envelope::wrap(&master, &ctx, &key);
            let objects_dir = dir.join("objects");
            let open = std::rc::Rc::new(move || {
                let key = envelope::unwrap(&master, &ctx, &wrapped).expect("unwraps");
                Store::open(
                    &dir,
                    TenantId([0x11; 16]),
                    key,
                    Arc::new(OsFs),
                    clock.clone(),
                )
                .expect("opens")
            });
            let store = open();
            let plant_dir = objects_dir.clone();
            let plant: SharedPlant = Arc::new(move |name, bytes| {
                plant_file(&plant_dir, name, bytes);
            });
            let (held, lose, alter) = blobs(
                Arc::new(LocalObjects::new(objects_dir.clone(), Arc::new(OsFs))),
                None,
                plant.clone(),
            );
            let unreadable_dir = objects_dir.clone();
            let reopen = open.clone();
            let readable_dir = objects_dir.clone();
            Fresh {
                store,
                reopen: Box::new(move || {
                    // Readable again, if `unreadable` made them not.
                    chmod_files(&readable_dir, 0o600);
                    reopen()
                }),
                unreadable: Box::new(move || {
                    // Each object file mode 000 until the next open.
                    let store = open();
                    chmod_files(&unreadable_dir, 0o000);
                    store
                }),
                held,
                lose,
                alter,
                // The catalog is on the test clock.
                age: Box::new(|_| ()),
                plant: Box::new(move |name, bytes| plant(name, bytes)),
            }
        }
    }

    #[test]
    fn the_local_backend_conforms() {
        run(&Local(tempfile::tempdir().expect("temp dir")));
    }
}

/// The local catalog and objects with Parquet storage in a directory, a
/// pack run after every write that adds a version.
#[cfg(all(test, feature = "s3"))]
mod packed_local {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::backend::local::{LocalCatalog, LocalObjects};
    use crate::envelope;
    use crate::fs::OsFs;
    use crate::ids::TenantId;
    use crate::store::packed::tests::DirPacks;
    use crate::store::packer::PackPlan;

    struct PackedLocal(tempfile::TempDir);

    /// A pack run that leaves each version alone in its file, so losing or
    /// altering one version's file touches no other: no merging, which
    /// compaction's own tests cover.
    pub(crate) fn alone() -> PackPlan {
        PackPlan {
            merge_below: 0,
            ..PackPlan::with_limit(1 << 20)
        }
    }

    impl Harness for PackedLocal {
        fn fresh(&self, clock: Arc<TestClock>) -> Fresh {
            let tenant = TenantId::generate();
            let dir = self.0.path().join(tenant.to_string());
            let objects_dir = dir.join("objects");
            std::fs::create_dir_all(&objects_dir).expect("tenant directory");
            let key = Key::generate().expect("key");
            let master = Key::generate().expect("master");
            let ctx = envelope::Context::Tenant { tenant };
            let wrapped = envelope::wrap(&master, &ctx, &key);
            let packs = DirPacks::new();
            let objects: Arc<dyn Objects> =
                Arc::new(LocalObjects::new(objects_dir.clone(), Arc::new(OsFs)));
            let open = {
                let (packs, objects) = (packs.clone(), objects.clone());
                std::rc::Rc::new(move |recover: bool| {
                    let key = envelope::unwrap(&master, &ctx, &wrapped).expect("unwraps");
                    let catalog_key = envelope::catalog_key(&key).expect("catalog key");
                    let durability = if recover {
                        crate::backend::local::Durability::Group
                    } else {
                        crate::backend::local::Durability::Beside
                    };
                    let catalog = LocalCatalog::open(
                        &dir.join("catalog.sqlite"),
                        catalog_key,
                        &crate::fs::OsFs,
                        durability,
                        crate::audit::Log::Tenant(tenant),
                    )
                    .expect("catalog");
                    let mut store = Store::open_on(
                        tenant,
                        key,
                        Box::new(catalog),
                        objects.clone(),
                        Some(packs.clone()),
                        Arc::new(OsFs),
                        clock.clone(),
                        recover.then_some(Writers::None),
                    )
                    .expect("opens");
                    store.pack_after_every_write(alone());
                    store
                })
            };
            let plant_dir = objects_dir.clone();
            let plant: SharedPlant = Arc::new(move |name, bytes| {
                super::local::plant_file(&plant_dir, name, bytes);
            });
            let (held, lose, alter) = blobs(objects, Some(packs.clone()), plant.clone());
            let (reopen, unreadable) = (open.clone(), open.clone());
            let (readable, unreachable) = (packs.clone(), packs);
            Fresh {
                store: open(true),
                reopen: Box::new(move || {
                    readable.fail_reads.store(false, Ordering::SeqCst);
                    reopen(true)
                }),
                unreadable: Box::new(move || {
                    let store = unreadable(false);
                    unreachable.fail_reads.store(true, Ordering::SeqCst);
                    store
                }),
                held,
                lose,
                alter,
                // The catalog is on the test clock.
                age: Box::new(|_| ()),
                plant: Box::new(move |name, bytes| plant(name, bytes)),
            }
        }
    }

    /// 4.1, without a service: the suite on Parquet storage in a
    /// directory.
    #[test]
    fn the_local_catalog_with_parquet_storage_conforms() {
        run(&PackedLocal(tempfile::tempdir().expect("temp dir")));
    }
}
