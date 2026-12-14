// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! No answer, and nothing done after a read, before every commit it
//! depends on is synced (backend/local/durable.rs): the Store's side of the
//! tenant catalog's group sync, driven through the crash filesystem's
//! held and failing syncs.

use std::time::{Duration, Instant};

use vcon::read::Inspection;

use super::testing::vcon;
use super::tests::{Fixture, fixture, wal};
use super::{Created, StoreError};
use crate::fs::{Fs, Op};
use crate::ids::VersionId;
use crate::retention::Retention;

const A: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bca1";
const B: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bcb2";

const PRIMER: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bcc3";

/// A store that has stored one vCon, so its reserve holds wraps and the
/// next writes take theirs from it (store.rs WRAP_RESERVE): a fresh
/// store's first write syncs its reservation as well.
fn primed() -> Fixture {
    let f = fixture();
    stored(&f, PRIMER);
    f
}

fn stored(f: &Fixture, uuid: &str) -> uuid::Uuid {
    let (found, body) = vcon(uuid, "first");
    f.store.create(&f.caller, &found, &body).expect("stored");
    found.uuid
}

/// Asserts for 300 ms that `thread` has not returned.
pub(crate) fn still_waiting<T>(thread: &std::thread::ScopedJoinHandle<'_, T>, what: &str) {
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline {
        assert!(!thread.is_finished(), "{what}");
        std::thread::yield_now();
    }
}

#[test]
fn a_create_is_not_answered_while_a_sync_it_needs_is_held() {
    let f = fixture();
    let (found, body) = vcon(A, "first");
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let creating = t.spawn(|| f.store.create(&f.caller, &found, &body));
        f.fs.await_held(1);
        still_waiting(&creating, "no answer before the sync");
        f.fs.release_syncs();
        creating
            .join()
            .expect("the create ends")
            .expect("answered after the sync");
    });
}

#[test]
fn a_read_is_not_answered_while_the_sync_of_its_record_is_held() {
    let f = fixture();
    let uuid = stored(&f, A);
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let reading = t.spawn(|| f.store.get(&f.caller, uuid));
        f.fs.await_held(1);
        still_waiting(&reading, "the read's record is not durable yet");
        f.fs.release_syncs();
        assert!(
            reading.join().expect("the read ends").is_ok(),
            "answered once its record is durable"
        );
    });
}

#[test]
fn a_read_whose_record_cannot_be_synced_is_refused_and_so_is_the_next() {
    let f = fixture();
    let uuid = stored(&f, A);
    f.fs.fail_syncs();
    assert_eq!(
        f.store.get(&f.caller, uuid).map(|s| s.version),
        Err(StoreError::Io),
        "a read whose record may be lost is not answered"
    );
    f.fs.heal_syncs();
    assert_eq!(
        f.store.get(&f.caller, uuid).map(|s| s.version),
        Err(StoreError::Io),
        "the catalog is poisoned until it is reopened"
    );
}

#[test]
fn counts_that_saw_a_commit_whose_sync_failed_are_refused() {
    let f = fixture();
    stored(&f, A);
    let (found, body) = vcon(B, "second");
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let creating = t.spawn(|| f.store.create(&f.caller, &found, &body));
        f.fs.await_held(1);
        // The create's pending row is committed and not yet durable: the
        // counts read after it.
        let counting = t.spawn(|| f.store.counts());
        f.store.catalog.await_sync_waiters(2);
        f.fs.fail_syncs();
        assert!(creating.join().expect("ends").is_err(), "the create");
        assert_eq!(
            counting.join().expect("ends"),
            Err(StoreError::Io),
            "what the counts read may be lost: they are not answered"
        );
    });
}

/// A vCon deleted for good (kept 0 days), and the path of its object.
fn deleted(f: &Fixture) -> std::path::PathBuf {
    let (found, body) = vcon(A, "first");
    let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };
    f.store
        .delete(&f.caller, found.uuid, Retention::Years(7))
        .expect("deleted");
    f.store.objects_dir.join(version.to_string())
}

/// The object a purge removes stays until the purge's commit is durable:
/// while that commit's sync is held the object is there; after it the
/// object goes, its Remove logged after the commit's SyncData.
#[test]
fn a_purged_object_stays_until_the_purge_commit_is_synced() {
    let f = fixture();
    let object = deleted(&f);
    let from = f.fs.log().len();
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let purging = t.spawn(|| f.store.purge_due(Retention::Days(0)));
        f.fs.await_held(1);
        still_waiting(&purging, "the purge waits for its commit's sync");
        assert!(
            f.fs.read(&object).is_ok(),
            "the object is there while the purge's commit may be lost"
        );
        f.fs.release_syncs();
        let report = purging.join().expect("ends").expect("purged");
        assert_eq!(report.purged, 1, "one version purged");
    });
    let log = f.fs.log()[from..].to_vec();
    let synced = log
        .iter()
        .position(|op| *op == Op::SyncData(wal(&f)))
        .expect("the purge's commit synced");
    let removed = log
        .iter()
        .position(|op| *op == Op::Remove(object.clone()))
        .expect("the object removed");
    assert!(
        synced < removed,
        "the commit's sync before the removal: {log:?}"
    );
}

/// A purge whose commit cannot be synced removes nothing: the commit may
/// be lost, and with it the purge, so the object must stay.
#[test]
fn a_purge_whose_commit_cannot_be_synced_keeps_the_object() {
    let f = fixture();
    let object = deleted(&f);
    let from = f.fs.log().len();
    f.fs.fail_syncs();
    assert_eq!(
        f.store.purge_due(Retention::Days(0)).map(|r| r.purged),
        Err(StoreError::Io),
        "the purge's outcome is unknown"
    );
    assert!(
        !f.fs.log()[from..].contains(&Op::Remove(object.clone())),
        "no removal after a failed sync"
    );
    assert!(f.fs.read(&object).is_ok(), "the object is kept");
}

/// A store opened beside a server, as `audit export` and `backup` open
/// it, does not answer a read before a sync of the WAL that began after
/// the read: it may have read a server commit that is not durable yet.
#[test]
fn a_store_beside_a_server_answers_only_after_a_sync_of_the_wal() {
    let f = fixture();
    let uuid = stored(&f, A);
    let beside = f.open_beside_store();
    let (found, body) = vcon(B, "second");
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        // The server's commit is written and its sync held.
        let creating = t.spawn(|| f.store.create(&f.caller, &found, &body));
        f.fs.await_held(1);
        let reading = t.spawn(|| beside.get(&f.caller, uuid));
        f.fs.await_held(2);
        still_waiting(&reading, "the beside read waits for its WAL sync");
        f.fs.release_syncs();
        assert!(creating.join().expect("ends").is_ok(), "the create");
        assert!(
            reading.join().expect("ends").is_ok(),
            "answered after the sync"
        );
    });
}

/// A new version of `uuid` stored in `f`, and the vCon it replaces with:
/// the inspection, the stored version and the new body.
fn to_replace(f: &Fixture, uuid: &str) -> (Inspection, VersionId, Vec<u8>) {
    let (found, body) = vcon(uuid, "first");
    let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };
    let (_, newer) = vcon(uuid, "second");
    (found, version, newer)
}

/// The object files in the store's objects directory.
fn objects(f: &Fixture) -> Vec<std::ffi::OsString> {
    f.fs.list(&f.store.objects_dir).expect("list the objects")
}

/// A create waits for one sync of the WAL: the sync of its version's
/// commit covers its pending row's commit, written before it in the same
/// WAL.
#[test]
fn a_create_waits_for_one_sync_of_the_wal() {
    let f = primed();
    let before = f.fs.syncs(&wal(&f));
    stored(&f, A);
    assert_eq!(
        f.fs.syncs(&wal(&f)) - before,
        1,
        "one sync covers the pending row's commit and the version's"
    );
}

/// A replace waits for one sync of the WAL, as a create does.
#[test]
fn a_replace_waits_for_one_sync_of_the_wal() {
    let f = fixture();
    let (found, old, newer) = to_replace(&f, A);
    let before = f.fs.syncs(&wal(&f));
    f.store
        .replace(&f.caller, old, &found, &newer)
        .expect("replaced");
    assert_eq!(
        f.fs.syncs(&wal(&f)) - before,
        1,
        "one sync covers the pending row's commit and the version's"
    );
}

/// Ten creates one after another sync the WAL ten times, not twenty.
#[test]
fn creates_one_after_another_sync_the_wal_once_each() {
    let f = primed();
    let before = f.fs.syncs(&wal(&f));
    for n in 0..10 {
        stored(&f, &format!("01a07da8-c2bb-83e5-b9a2-27900000000{n}"));
    }
    assert_eq!(f.fs.syncs(&wal(&f)) - before, 10, "one sync a create");
}

/// The first sync a create waits for is its version's: its object is
/// written by then, and the create is answered only after that sync.
#[test]
fn a_create_writes_its_object_before_the_one_sync_it_waits_for() {
    let f = primed();
    let (found, body) = vcon(A, "first");
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let creating = t.spawn(|| f.store.create(&f.caller, &found, &body));
        f.fs.await_held(1);
        assert_eq!(
            objects(&f).len(),
            2,
            "the object is written (beside the primer's) while the first sync is held"
        );
        still_waiting(&creating, "no answer before the sync");
        f.fs.release_syncs();
        assert!(
            matches!(
                creating.join().expect("the create ends"),
                Ok(Created::New(_))
            ),
            "answered after the sync"
        );
    });
}

/// The same for a replace.
#[test]
fn a_replace_writes_its_object_before_the_one_sync_it_waits_for() {
    let f = fixture();
    let (found, old, newer) = to_replace(&f, A);
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let replacing = t.spawn(|| f.store.replace(&f.caller, old, &found, &newer));
        f.fs.await_held(1);
        assert_eq!(
            objects(&f).len(),
            2,
            "the new object is written while the first sync is held"
        );
        still_waiting(&replacing, "no answer before the sync");
        f.fs.release_syncs();
        assert!(
            replacing.join().expect("the replace ends").is_ok(),
            "answered after the sync"
        );
    });
}

/// A create whose one sync fails is refused, and after a restart it is
/// whole or absent: the commit's outcome is unknown, never half.
#[test]
fn a_create_whose_one_sync_fails_is_refused_and_then_whole_or_absent() {
    let mut f = fixture();
    let (found, body) = vcon(A, "first");
    f.fs.fail_syncs();
    assert_eq!(
        f.store.create(&f.caller, &found, &body).map(|_| ()),
        Err(StoreError::Io),
        "the outcome is unknown"
    );
    f.fs.heal_syncs();
    f.fs.crash();
    f.reopen();
    match f.store.get(&f.caller, found.uuid) {
        Ok(stored) => assert_eq!(stored.body, body, "whole"),
        Err(StoreError::NotFound) => {}
        other => panic!("half a vCon: {other:?}"),
    }
    assert_eq!(f.store.check(), Ok(vec![]), "no row without its object");
}

/// The same for a replace: the old version or the new, whole.
#[test]
fn a_replace_whose_one_sync_fails_is_refused_and_then_old_or_new() {
    let mut f = fixture();
    let (found, old, newer) = to_replace(&f, A);
    f.fs.fail_syncs();
    assert_eq!(
        f.store.replace(&f.caller, old, &found, &newer).map(|_| ()),
        Err(StoreError::Io),
        "the outcome is unknown"
    );
    f.fs.heal_syncs();
    f.fs.crash();
    f.reopen();
    let stored = f.store.get(&f.caller, found.uuid).expect("a version reads");
    assert!(
        stored.version == old || stored.body == newer,
        "the old version or the new body, whole"
    );
    assert_eq!(f.store.check(), Ok(vec![]), "no row without its object");
}

/// A sync that fails after a create's first commit poisons the catalog:
/// the next request is refused until it is opened again.
#[test]
fn a_create_after_a_failed_sync_is_refused_until_the_catalog_is_reopened() {
    let mut f = fixture();
    let (found, body) = vcon(A, "first");
    f.fs.fail_syncs();
    assert!(f.store.create(&f.caller, &found, &body).is_err(), "refused");
    f.fs.heal_syncs();
    let (other, other_body) = vcon(B, "second");
    assert_eq!(
        f.store.create(&f.caller, &other, &other_body).map(|_| ()),
        Err(StoreError::Io),
        "poisoned"
    );
    f.reopen();
    assert!(
        matches!(
            f.store.create(&f.caller, &other, &other_body),
            Ok(Created::New(_))
        ),
        "served again once reopened"
    );
}

/// A replace refused for a stale If-Match is not answered before its
/// record's commit is synced: a refusal is an answer.
#[test]
fn a_refused_replace_is_not_answered_before_its_record_is_synced() {
    let f = fixture();
    let (found, _, newer) = to_replace(&f, A);
    let stale = VersionId::generate();
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let replacing = t.spawn(|| f.store.replace(&f.caller, stale, &found, &newer));
        f.fs.await_held(1);
        still_waiting(&replacing, "the refusal waits for its record");
        f.fs.release_syncs();
        assert_eq!(
            replacing.join().expect("ends").map(|_| ()),
            Err(StoreError::PreconditionFailed),
            "refused after the sync"
        );
    });
    assert_eq!(objects(&f).len(), 1, "no object written for a refusal");
}

/// A create refused as a conflict waits for its record's sync too.
#[test]
fn a_conflicting_create_is_not_answered_before_its_record_is_synced() {
    let f = fixture();
    stored(&f, A);
    let (found, other) = vcon(A, "other");
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let creating = t.spawn(|| f.store.create(&f.caller, &found, &other));
        f.fs.await_held(1);
        still_waiting(&creating, "the refusal waits for its record");
        f.fs.release_syncs();
        assert_eq!(
            creating.join().expect("ends").map(|_| ()),
            Err(StoreError::Conflict),
            "refused after the sync"
        );
    });
}

/// The same body again is answered `Same` only after its record is synced.
#[test]
fn the_same_body_again_is_not_answered_before_its_record_is_synced() {
    let f = fixture();
    let (found, body) = vcon(A, "first");
    let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let creating = t.spawn(|| f.store.create(&f.caller, &found, &body));
        f.fs.await_held(1);
        still_waiting(&creating, "Same waits for its record");
        f.fs.release_syncs();
        assert_eq!(
            creating.join().expect("ends"),
            Ok(Created::Same(version)),
            "answered after the sync"
        );
    });
}

/// A create whose object cannot be written fails without a wait for its
/// first commit, leaves the catalog working, and leaves nothing for the
/// next start but a pending row that recovery drops.
#[test]
fn a_create_whose_object_cannot_be_written_leaves_the_catalog_working() {
    let mut f = primed();
    let (found, body) = vcon(A, "first");
    f.fs.fail_from(f.fs.log().len());
    assert_eq!(
        f.store.create(&f.caller, &found, &body).map(|_| ()),
        Err(StoreError::Io),
        "the object's write failed"
    );
    f.fs.revive();
    stored(&f, B);
    f.reopen();
    assert_eq!(
        objects(&f).len(),
        2,
        "only the primer's and the second create's objects"
    );
    assert_eq!(
        f.store.pending_writes().map(|p| p.len()),
        Ok(0),
        "recovery dropped the failed write's pending row"
    );
    assert!(
        matches!(
            f.store.get(&f.caller, found.uuid),
            Err(StoreError::NotFound)
        ),
        "the failed create left no vCon"
    );
}

/// A close after a create whose object failed waits until that create's
/// first commit is durable: a close leaves no commit unsynced.
#[test]
fn a_close_after_a_create_whose_object_failed_syncs_its_first_commit() {
    let f = primed();
    let (found, body) = vcon(A, "first");
    f.fs.fail_from(f.fs.log().len());
    assert!(f.store.create(&f.caller, &found, &body).is_err(), "failed");
    f.fs.revive();
    let before = f.fs.syncs(&wal(&f));
    assert_eq!(f.store.close(), Ok(()), "every commit made is durable");
    assert_eq!(
        f.fs.syncs(&wal(&f)) - before,
        1,
        "the first commit's sync, made by the close"
    );
}

/// Two creates at once still answer each only after a sync that covers
/// it, and need no more syncs than two.
#[test]
fn two_creates_at_once_are_each_answered_after_a_sync_that_covers_them() {
    let f = primed();
    let (a, a_body) = vcon(A, "first");
    let (b, b_body) = vcon(B, "second");
    let before = f.fs.syncs(&wal(&f));
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let first = t.spawn(|| f.store.create(&f.caller, &a, &a_body));
        let second = t.spawn(|| f.store.create(&f.caller, &b, &b_body));
        f.fs.await_held(1);
        still_waiting(&first, "no answer before a sync");
        still_waiting(&second, "no answer before a sync");
        f.fs.release_syncs();
        assert!(first.join().expect("ends").is_ok(), "the first");
        assert!(second.join().expect("ends").is_ok(), "the second");
    });
    let made = f.fs.syncs(&wal(&f)) - before;
    assert!((1..=2).contains(&made), "one or two syncs for both: {made}");
}

/// A read made while a create's sync is held may have seen the create's
/// commits, which are not durable yet: it is answered only after a sync.
#[test]
fn a_read_beside_a_create_whose_sync_is_held_waits_for_that_sync() {
    let f = fixture();
    let uuid = stored(&f, A);
    let (found, body) = vcon(B, "second");
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let creating = t.spawn(|| f.store.create(&f.caller, &found, &body));
        f.fs.await_held(1);
        let reading = t.spawn(|| f.store.get(&f.caller, uuid));
        still_waiting(&reading, "the read saw commits whose sync is held");
        f.fs.release_syncs();
        assert!(creating.join().expect("ends").is_ok(), "the create");
        assert!(reading.join().expect("ends").is_ok(), "the read");
    });
}

/// A store beside a server whose WAL sync fails refuses the read, and
/// every later one: what it read may be lost.
#[test]
fn a_store_beside_a_server_refuses_a_read_whose_wal_sync_failed() {
    let f = fixture();
    let uuid = stored(&f, A);
    let beside = f.open_beside_store();
    f.fs.fail_syncs();
    assert_eq!(
        beside.get(&f.caller, uuid).map(|s| s.version),
        Err(StoreError::Io),
        "not answered"
    );
    f.fs.heal_syncs();
    assert_eq!(
        beside.get(&f.caller, uuid).map(|s| s.version),
        Err(StoreError::Io),
        "poisoned until it is opened again"
    );
}

/// A store beside a server syncs the WAL again only when the server
/// committed since its last sync (SQLite's data_version): a read with no
/// server commit between costs no fdatasync.
#[test]
fn a_store_beside_a_server_syncs_again_only_after_a_server_commit() {
    let f = fixture();
    let uuid = stored(&f, A);
    let beside = f.open_beside_store();
    beside.get(&f.caller, uuid).expect("read");
    let after_first = f.fs.syncs(&wal(&f));
    beside.get(&f.caller, uuid).expect("read again");
    assert_eq!(
        f.fs.syncs(&wal(&f)),
        after_first,
        "no server commit between: no sync"
    );
    stored(&f, B);
    let after_server = f.fs.syncs(&wal(&f));
    beside
        .get(&f.caller, uuid)
        .expect("read after a server commit");
    assert_eq!(
        f.fs.syncs(&wal(&f)),
        after_server + 1,
        "the server committed: one sync"
    );
}

/// A Store closed while a create's commit waits for its sync answers only
/// after that sync, and answers its failure.
#[test]
fn a_store_closed_while_a_commit_waits_answers_that_commits_sync() {
    let f = fixture();
    stored(&f, A);
    let (found, body) = vcon(B, "second");
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let creating = t.spawn(|| f.store.create(&f.caller, &found, &body));
        f.fs.await_held(1);
        let closing = t.spawn(|| f.store.close());
        f.store.catalog.await_sync_waiters(2);
        still_waiting(&closing, "the close waits for the commit's sync");
        f.fs.fail_syncs();
        assert!(creating.join().expect("ends").is_err(), "the create");
        assert_eq!(
            closing.join().expect("ends"),
            Err(StoreError::Io),
            "a commit may be lost: the close says so"
        );
    });
}

/// A Store whose commits are all durable closes with Ok.
#[test]
fn a_store_whose_commits_are_durable_closes_ok() {
    let f = fixture();
    stored(&f, A);
    assert_eq!(f.store.close(), Ok(()), "every commit is durable");
}
