// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The window a write's first commit opens. A create or replace commits its
//! wrap count and pending row first, and that commit is written and seen by
//! every later transaction but not waited for. The version's commit after
//! it, in the same WAL, is synced before any answer, and makes both
//! durable. A cut anywhere in that window loses at most the unanswered
//! write, never an answered one. It leaves no half vCon, and no object
//! outlives the restart's recovery.
//!
//! The crash filesystem keeps SQLite's WAL on disk, so a crash alone keeps
//! every commit written. A commit lost with its unsynced frames is shown
//! as the tests in store.rs show it: the pending rows deleted after the
//! crash (`cut_with_its_pending_row_lost`). A cut at the version commit's
//! sync with both commits lost leaves the disk as a cut before the
//! version's commit does: the object synced and no row naming it. store.rs
//! a_create_cut_off_with_its_pending_row_lost_leaves_no_object holds that
//! state.

use vcon::read::Inspection;

use super::testing::vcon;
use super::tests::{
    Fixture, REPLACE_STEPS, UUID, assert_whole, count, cut_with_its_pending_row_lost,
    every_directory, object_names, restart, stored, wal,
};
use super::{Created, StoreError, WRAP_RESERVE};
use crate::backend::CommitError;
use crate::fs::Op;
use crate::ids::VersionId;

const OTHER: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc47";
const PRIMER: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc48";

/// The steps of a create whose wrap comes from the reserve: write, sync,
/// rename, sync the directory, the final commit's sync.
const WINDOW_STEPS: usize = 5;

/// A store that has stored one vCon (PRIMER), so its reserve holds wraps:
/// every write after it takes its wrap from there, and its first commit
/// is the unsynced one. A fresh store's first write reserves, and syncs
/// that commit, as store.rs's step tests pin.
fn fixture() -> Fixture {
    let f = super::tests::fixture();
    let (found, body) = vcon(PRIMER, "primer");
    f.store
        .create(&f.caller, &found, &body)
        .expect("the primer");
    f
}

/// The objects but the primer's.
fn without_primer(f: &Fixture) -> Vec<String> {
    let primer = uuid::Uuid::parse_str(PRIMER).expect("uuid");
    let kept = f
        .store
        .get(&f.caller, primer)
        .expect("the primer reads")
        .version
        .to_string();
    object_names(f).into_iter().filter(|n| *n != kept).collect()
}

/// The filesystem steps of one uncut write from a fresh fixture.
fn steps(write: impl Fn(&Fixture)) -> Vec<Op> {
    let f = fixture();
    every_directory(&f);
    let before = f.fs.log().len();
    write(&f);
    f.fs.log()[before..].to_vec()
}

fn create_steps() -> Vec<Op> {
    steps(|f| {
        let (found, body) = vcon(UUID, "first");
        f.store.create(&f.caller, &found, &body).expect("created");
    })
}

fn replace_steps() -> Vec<Op> {
    let f = fixture();
    let (found, old) = stored(&f, "first");
    let (_, body) = vcon(UUID, "second");
    every_directory(&f);
    let before = f.fs.log().len();
    f.store
        .replace(&f.caller, old, &found, &body)
        .expect("replaced");
    f.fs.log()[before..].to_vec()
}

/// The index of the first step that `is` picks.
fn step_of(ops: &[Op], is: impl Fn(&Op) -> bool, what: &str) -> usize {
    ops.iter()
        .position(is)
        .unwrap_or_else(|| panic!("no {what} step in {ops:?}"))
}

fn pending(f: &Fixture) -> i64 {
    count(&f.store, "SELECT count(*) FROM pending_write")
}

fn wraps(f: &Fixture) -> i64 {
    count(&f.store, "SELECT coalesce(sum(wraps), 0) FROM key_use")
}

/// A create cut at `step` (a failed filesystem call there), then a restart
/// that lost every pending row.
fn create_cut_at(step: usize) -> (Fixture, Result<Created, StoreError>, Inspection, Vec<u8>) {
    let mut f = fixture();
    let (found, body) = vcon(UUID, "first");
    every_directory(&f);
    f.fs.fail_from(f.fs.log().len() + step);
    let result = f.store.create(&f.caller, &found, &body);
    cut_with_its_pending_row_lost(&mut f);
    (f, result, found, body)
}

/// What `replace_cut_at` gives: the store after the restart, what the
/// replace returned, the vCon, its old version, and the old and new bodies.
type ReplaceCut = (
    Fixture,
    Result<VersionId, StoreError>,
    Inspection,
    VersionId,
    Vec<u8>,
    Vec<u8>,
);

/// A replace of a stored version cut at `step`, then a restart that lost
/// every pending row: the old version, the old and new bodies.
fn replace_cut_at(step: usize) -> ReplaceCut {
    let mut f = fixture();
    let (found, old_body) = vcon(UUID, "first");
    let Ok(Created::New(old)) = f.store.create(&f.caller, &found, &old_body) else {
        panic!("stored")
    };
    let (_, new_body) = vcon(UUID, "second");
    every_directory(&f);
    f.fs.fail_from(f.fs.log().len() + step);
    let result = f.store.replace(&f.caller, old, &found, &new_body);
    cut_with_its_pending_row_lost(&mut f);
    (f, result, found, old, old_body, new_body)
}

/// After a restart that lost every pending row, a create is whole or
/// absent, absent only if it was refused, and nothing is left over.
fn assert_create_whole_or_absent(
    f: &Fixture,
    step: usize,
    result: &Result<Created, StoreError>,
    found: &Inspection,
    body: &[u8],
) {
    match f.store.get(&f.caller, found.uuid) {
        Ok(read) => assert_eq!(read.body, body, "step {step}: the whole vCon"),
        Err(StoreError::NotFound) => {
            assert!(result.is_err(), "step {step}: answered, then lost")
        }
        other => panic!("step {step}: half a vCon: {other:?}"),
    }
    assert_eq!(pending(f), 0, "step {step}: no pending row left");
    assert_whole(f, step);
}

/// The same for a replace: the old version or the new one, whole.
fn assert_replace_old_or_new(
    f: &Fixture,
    step: usize,
    result: &Result<VersionId, StoreError>,
    found: &Inspection,
    (old, old_body, new_body): (VersionId, &[u8], &[u8]),
) {
    let read = f
        .store
        .get(&f.caller, found.uuid)
        .unwrap_or_else(|e| panic!("step {step}: the vCon is gone: {e:?}"));
    if read.version == old {
        assert_eq!(read.body, old_body, "step {step}: the old version, whole");
        assert!(result.is_err(), "step {step}: answered, then lost");
    } else {
        assert_eq!(read.body, new_body, "step {step}: the new version, whole");
    }
    assert_eq!(pending(f), 0, "step {step}: no pending row left");
    assert_whole(f, step);
}

// Edge: a cut at every step of the window.

#[test]
fn a_create_cut_at_any_step_with_its_pending_row_lost_is_whole_or_absent() {
    assert_eq!(create_steps().len(), WINDOW_STEPS, "every step of a create");
    for step in 0..=WINDOW_STEPS {
        let (f, result, found, body) = create_cut_at(step);
        assert_eq!(
            result.is_ok(),
            step == WINDOW_STEPS,
            "step {step}: refused unless uncut: {result:?}"
        );
        assert_create_whole_or_absent(&f, step, &result, &found, &body);
    }
}

#[test]
fn a_replace_cut_at_any_step_with_its_pending_row_lost_is_old_or_new() {
    assert_eq!(
        replace_steps().len(),
        REPLACE_STEPS,
        "every step of a replace"
    );
    for step in 0..=REPLACE_STEPS {
        let (f, result, found, old, old_body, new_body) = replace_cut_at(step);
        assert_eq!(
            result.is_ok(),
            step == REPLACE_STEPS,
            "step {step}: refused unless uncut: {result:?}"
        );
        assert_replace_old_or_new(&f, step, &result, &found, (old, &old_body, &new_body));
    }
}

#[test]
fn a_create_cut_before_its_object_with_its_first_commit_lost_leaves_nothing() {
    let step = step_of(&create_steps(), |op| matches!(op, Op::Write(_)), "write");
    let (f, result, found, _) = create_cut_at(step);
    assert_eq!(result, Err(StoreError::Io), "refused: the object failed");
    assert_eq!(
        f.store.get(&f.caller, found.uuid).map(|r| r.body),
        Err(StoreError::NotFound),
        "no vCon"
    );
    assert_eq!(without_primer(&f), Vec::<String>::new(), "no object");
    assert_eq!(pending(&f), 0, "no pending row");
}

#[test]
fn a_replace_cut_before_its_object_with_its_first_commit_lost_keeps_the_old_version() {
    let step = step_of(&replace_steps(), |op| matches!(op, Op::Write(_)), "write");
    let (f, result, found, old, old_body, _) = replace_cut_at(step);
    assert_eq!(result, Err(StoreError::Io), "refused: the object failed");
    let read = f.store.get(&f.caller, found.uuid).expect("reads");
    assert_eq!(
        (read.version, read.body),
        (old, old_body),
        "the old version"
    );
    assert_eq!(
        without_primer(&f),
        vec![old.to_string()],
        "its object alone"
    );
}

#[test]
fn a_cut_at_any_step_of_a_create_leaves_no_temporary_file() {
    for step in 0..=WINDOW_STEPS {
        let (f, ..) = create_cut_at(step);
        let names = object_names(&f);
        assert!(
            names.iter().all(|n| !n.ends_with(".tmp")),
            "step {step}: a temporary file is left: {names:?}"
        );
    }
}

#[test]
fn a_cut_with_the_first_commit_lost_leaves_every_answered_wrap_counted() {
    let mut f = fixture();
    let _ = stored(&f, "first");
    let answered = wraps(&f);
    assert!(answered >= 1, "the answered create counted its wrap");
    let (found, body) = vcon(OTHER, "second");
    f.fs.fail_from(f.fs.log().len());
    assert!(f.store.create(&f.caller, &found, &body).is_err(), "cut");
    cut_with_its_pending_row_lost(&mut f);
    assert!(
        wraps(&f) >= answered,
        "a cut never takes back an answered write's wrap: {} < {answered}",
        wraps(&f)
    );
}

#[test]
fn the_pending_row_is_seen_by_the_next_transaction_while_the_object_is_put() {
    let f = fixture();
    let (at_put, put) = std::sync::mpsc::channel();
    let (go, on_go) = std::sync::mpsc::channel::<()>();
    f.store.on_between(Box::new(move || {
        at_put.send(()).expect("the test waits");
        on_go.recv().expect("the test lets the write go on");
    }));
    let (found, body) = vcon(UUID, "first");
    std::thread::scope(|scope| {
        let go = go;
        let writer = scope.spawn(|| f.store.create(&f.caller, &found, &body));
        put.recv_timeout(std::time::Duration::from_secs(60))
            .expect("the write stops between its object and its row");
        let rows = pending(&f);
        go.send(()).expect("the write waits");
        assert_eq!(
            rows, 1,
            "the unsynced first commit is seen before the version's commit"
        );
        assert!(
            matches!(writer.join().expect("ends"), Ok(Created::New(_))),
            "the create is answered"
        );
    });
    assert_eq!(pending(&f), 0, "the version's commit drops the row");
}

#[test]
fn the_same_bytes_again_write_no_pending_row_and_no_object() {
    let f = fixture();
    let (found, version) = stored(&f, "first");
    let (_, body) = vcon(UUID, "first");
    assert_eq!(
        f.store.create(&f.caller, &found, &body),
        Ok(Created::Same(version)),
        "the same bytes"
    );
    assert_eq!(without_primer(&f), vec![version.to_string()], "one object");
    assert_eq!(pending(&f), 0, "no pending row");
}

// Failure: a sync, a commit or a directory sync fails in the window.

#[test]
fn a_create_cut_at_its_version_commits_sync_with_its_first_commit_lost_is_whole_or_absent() {
    let ops = create_steps();
    let step = step_of(&ops, |op| matches!(op, Op::SyncData(_)), "WAL sync");
    assert_eq!(step, ops.len() - 1, "the one WAL sync is the last step");
    let (f, result, found, body) = create_cut_at(step);
    assert_eq!(result, Err(StoreError::Io), "refused: its sync failed");
    assert_create_whole_or_absent(&f, step, &result, &found, &body);
}

#[test]
fn a_replace_cut_at_its_version_commits_sync_with_its_first_commit_lost_is_old_or_new() {
    let ops = replace_steps();
    let step = step_of(&ops, |op| matches!(op, Op::SyncData(_)), "WAL sync");
    assert_eq!(step, ops.len() - 1, "the one WAL sync is the last step");
    let (f, result, found, old, old_body, new_body) = replace_cut_at(step);
    assert_eq!(result, Err(StoreError::Io), "refused: its sync failed");
    assert_replace_old_or_new(&f, step, &result, &found, (old, &old_body, &new_body));
}

#[test]
fn a_create_whose_first_commit_rolls_back_is_refused_with_nothing_written() {
    let f = fixture();
    let (found, body) = vcon(UUID, "first");
    f.store.catalog.fail_commit(1, CommitError::RolledBack);
    assert_eq!(
        f.store.create(&f.caller, &found, &body),
        Err(StoreError::Io),
        "refused"
    );
    assert_eq!(without_primer(&f), Vec::<String>::new(), "no object");
    assert_eq!(pending(&f), 0, "no pending row");
    assert_eq!(
        count(&f.store, "SELECT count(*) FROM version"),
        1,
        "no version row but the primer's"
    );
}

#[test]
fn a_replace_whose_first_commit_rolls_back_keeps_the_old_version() {
    let f = fixture();
    let (found, old) = stored(&f, "first");
    let (_, body) = vcon(UUID, "second");
    f.store.catalog.fail_commit(1, CommitError::RolledBack);
    assert_eq!(
        f.store.replace(&f.caller, old, &found, &body),
        Err(StoreError::Io),
        "refused"
    );
    assert_eq!(
        without_primer(&f),
        vec![old.to_string()],
        "the old object alone"
    );
    assert_eq!(
        f.store.get(&f.caller, found.uuid).map(|r| r.version),
        Ok(old),
        "the old version"
    );
}

#[test]
fn a_create_whose_first_commit_outcome_is_unknown_writes_no_object() {
    let mut f = fixture();
    let (found, body) = vcon(UUID, "first");
    f.store.catalog.fail_commit(1, CommitError::Unknown);
    assert_eq!(
        f.store.create(&f.caller, &found, &body),
        Err(StoreError::Io),
        "refused"
    );
    assert_eq!(without_primer(&f), Vec::<String>::new(), "no object");
    restart(&mut f);
    assert_eq!(pending(&f), 0, "the restart's recovery drops the kept row");
    assert_eq!(f.store.check(), Ok(vec![]), "check is clean");
}

#[test]
fn a_replace_whose_first_commit_outcome_is_unknown_keeps_the_old_version() {
    let mut f = fixture();
    let (found, old) = stored(&f, "first");
    let (_, body) = vcon(UUID, "second");
    f.store.catalog.fail_commit(1, CommitError::Unknown);
    assert_eq!(
        f.store.replace(&f.caller, old, &found, &body),
        Err(StoreError::Io),
        "refused"
    );
    restart(&mut f);
    assert_eq!(
        without_primer(&f),
        vec![old.to_string()],
        "the old object alone"
    );
    assert_eq!(pending(&f), 0, "no pending row after recovery");
}

#[test]
fn a_create_whose_directory_sync_fails_after_its_first_commit_leaves_nothing() {
    let mut f = fixture();
    let step = step_of(
        &create_steps(),
        |op| matches!(op, Op::SyncDir(_)),
        "dir sync",
    );
    let (found, body) = vcon(UUID, "first");
    f.fs.fail_from(f.fs.log().len() + step);
    assert_eq!(
        f.store.create(&f.caller, &found, &body),
        Err(StoreError::Io),
        "refused"
    );
    restart(&mut f);
    assert_eq!(
        f.store.get(&f.caller, found.uuid).map(|r| r.body),
        Err(StoreError::NotFound),
        "no vCon"
    );
    assert_eq!(pending(&f), 0, "no pending row");
    assert_whole(&f, step);
}

#[test]
fn a_replace_whose_directory_sync_fails_after_its_first_commit_keeps_the_old_version() {
    let mut f = fixture();
    let step = step_of(
        &replace_steps(),
        |op| matches!(op, Op::SyncDir(_)),
        "dir sync",
    );
    let (found, old) = stored(&f, "first");
    let (_, body) = vcon(UUID, "second");
    f.fs.fail_from(f.fs.log().len() + step);
    assert_eq!(
        f.store.replace(&f.caller, old, &found, &body),
        Err(StoreError::Io),
        "refused"
    );
    restart(&mut f);
    assert_eq!(
        f.store.get(&f.caller, found.uuid).map(|r| r.version),
        Ok(old),
        "the old version"
    );
    assert_whole(&f, step);
}

#[test]
fn a_failed_first_commit_leaves_the_catalog_working() {
    let f = fixture();
    let (found, body) = vcon(UUID, "first");
    f.store.catalog.fail_commit(1, CommitError::RolledBack);
    assert!(f.store.create(&f.caller, &found, &body).is_err(), "refused");
    assert!(
        matches!(
            f.store.create(&f.caller, &found, &body),
            Ok(Created::New(_))
        ),
        "the next create is stored"
    );
    assert_eq!(
        f.store.get(&f.caller, found.uuid).map(|r| r.body),
        Ok(body),
        "and reads back"
    );
}

#[test]
fn a_failed_object_after_a_replaces_first_commit_leaves_the_next_replace_working() {
    let mut f = fixture();
    let step = step_of(&replace_steps(), |op| matches!(op, Op::Write(_)), "write");
    let (found, old) = stored(&f, "first");
    let (_, second) = vcon(UUID, "second");
    f.fs.fail_from(f.fs.log().len() + step);
    assert!(
        f.store.replace(&f.caller, old, &found, &second).is_err(),
        "refused"
    );
    restart(&mut f);
    let newer = f
        .store
        .replace(&f.caller, old, &found, &second)
        .expect("the next replace is stored");
    assert_eq!(
        f.store
            .get(&f.caller, found.uuid)
            .map(|r| (r.version, r.body)),
        Ok((newer, second)),
        "and reads back"
    );
}

// Success: answered writes, and the one WAL sync each waits for.

#[test]
fn an_answered_create_survives_a_cut_with_every_pending_row_lost() {
    let (f, result, found, body) = create_cut_at(WINDOW_STEPS);
    assert!(
        matches!(result, Ok(Created::New(_))),
        "answered: {result:?}"
    );
    assert_eq!(
        f.store.get(&f.caller, found.uuid).map(|r| r.body),
        Ok(body),
        "an answered create is never lost"
    );
}

#[test]
fn an_answered_replace_survives_a_cut_with_every_pending_row_lost() {
    let (f, result, found, _, _, new_body) = replace_cut_at(REPLACE_STEPS);
    let newer = result.expect("answered");
    assert_eq!(
        f.store
            .get(&f.caller, found.uuid)
            .map(|r| (r.version, r.body)),
        Ok((newer, new_body)),
        "an answered replace is never lost"
    );
}

#[test]
fn a_create_after_a_cut_with_its_first_commit_lost_is_stored() {
    let (f, ..) = create_cut_at(0);
    let (found, body) = vcon(OTHER, "next");
    assert!(
        matches!(
            f.store.create(&f.caller, &found, &body),
            Ok(Created::New(_))
        ),
        "stored"
    );
    assert_eq!(
        f.store.get(&f.caller, found.uuid).map(|r| r.body),
        Ok(body),
        "reads back"
    );
}

#[test]
fn a_replace_after_a_cut_with_its_first_commit_lost_is_stored() {
    let (f, _, found, old, ..) = replace_cut_at(0);
    let (_, body) = vcon(UUID, "third");
    let newer = f
        .store
        .replace(&f.caller, old, &found, &body)
        .expect("stored");
    assert_eq!(
        f.store
            .get(&f.caller, found.uuid)
            .map(|r| (r.version, r.body)),
        Ok((newer, body)),
        "reads back"
    );
}

#[test]
fn replaces_one_after_another_sync_the_wal_once_each() {
    let f = fixture();
    let (found, mut version) = stored(&f, "first");
    let before = f.fs.syncs(&wal(&f));
    for n in 0..3 {
        let (_, body) = vcon(UUID, &format!("version {n}"));
        version = f
            .store
            .replace(&f.caller, version, &found, &body)
            .expect("replaced");
    }
    assert_eq!(f.fs.syncs(&wal(&f)) - before, 3, "one WAL sync per replace");
}

#[test]
fn every_answered_write_of_a_series_survives_a_cut_with_every_pending_row_lost() {
    let mut f = fixture();
    let (found, first) = stored(&f, "first");
    let (_, second) = vcon(UUID, "second");
    let newer = f
        .store
        .replace(&f.caller, first, &found, &second)
        .expect("replaced");
    let (other, other_body) = vcon(OTHER, "other");
    assert!(
        matches!(
            f.store.create(&f.caller, &other, &other_body),
            Ok(Created::New(_))
        ),
        "stored"
    );
    cut_with_its_pending_row_lost(&mut f);
    assert_eq!(
        f.store
            .get(&f.caller, found.uuid)
            .map(|r| (r.version, r.body)),
        Ok((newer, second)),
        "the answered replace"
    );
    assert_eq!(
        f.store.get(&f.caller, other.uuid).map(|r| r.body),
        Ok(other_body),
        "the answered create"
    );
    assert_whole(&f, 0);
}

#[test]
fn creates_from_the_reserve_take_counted_wraps_and_count_no_more() {
    let f = fixture();
    let before = wraps(&f);
    assert_eq!(before, WRAP_RESERVE as i64, "the primer reserved one block");
    for (n, uuid) in [UUID, OTHER].into_iter().enumerate() {
        let (found, body) = vcon(uuid, &format!("vcon {n}"));
        f.store.create(&f.caller, &found, &body).expect("created");
    }
    assert_eq!(wraps(&f), before, "both wraps were counted by the block");
}
