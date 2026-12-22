// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A tenant's object file is read and removed in `objects/` itself or in
//! the directory below it named by its id's first two digits, whatever asks
//! for it, and written in `objects/`. And a directory that takes no more
//! names refuses a store by that reason, and leaves nothing of it.

use std::path::PathBuf;

use serde_json::json;
use time::Duration;
use time::macros::datetime;

use super::pending::Writers;
use super::testing::vcon;
use super::tests::{Fixture, count, fixture, logged};
use super::{Created, Store, StoreError};
use crate::clock::Clock as _;
use crate::fs::Fs as _;
use crate::ids::VersionId;
use crate::limits::Quota;
use crate::retention::Retention;

const A: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const B: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc47";
const C: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc48";

/// The two places of a file named `name`.
fn places(f: &Fixture, name: &str) -> [PathBuf; 2] {
    let objects = &f.store.objects_dir;
    [objects.join(name), objects.join(&name[..2]).join(name)]
}

/// Moves `name` below its two digits, as a later release writes it.
fn below(f: &Fixture, name: &str) {
    let [flat, below] = places(f, name);
    let dir = below.parent().expect("a directory");
    f.fs.create_dir_all(dir).expect("made");
    f.fs.rename(&flat, &below).expect("moved");
    f.fs.sync_dir(dir).expect("synced");
    f.fs.sync_dir(&f.store.objects_dir).expect("synced");
}

/// In which of its two places `version`'s file is.
fn is_in(f: &Fixture, version: VersionId) -> [bool; 2] {
    places(f, &version.to_string()).map(|path| f.fs.read(&path).is_ok())
}

fn store(f: &Fixture, uuid: &str, subject: &str) -> VersionId {
    let (found, body) = vcon(uuid, subject);
    match f.store.create(&f.caller, &found, &body) {
        Ok(Created::New(version)) => version,
        other => panic!("a new vCon: {other:?}"),
    }
}

/// A and B stored, B's object moved below its two digits.
fn mixed() -> (Fixture, VersionId, VersionId) {
    let f = fixture();
    let (a, b) = (store(&f, A, "flat"), store(&f, B, "below"));
    below(&f, &b.to_string());
    assert_eq!(is_in(&f, a), [true, false], "written in objects/ itself");
    assert_eq!(is_in(&f, b), [false, true], "moved below it");
    (f, a, b)
}

fn body(store: &Store, f: &Fixture, uuid: &str) -> Result<Vec<u8>, StoreError> {
    store
        .get(&f.caller, uuid.parse().expect("a uuid"))
        .map(|stored| stored.body)
}

/// Both vCons read back from `store`.
fn both_read(store: &Store, f: &Fixture) {
    assert_eq!(body(store, f, A), Ok(vcon(A, "flat").1), "A reads back");
    assert_eq!(body(store, f, B), Ok(vcon(B, "below").1), "B reads back");
}

#[test]
fn a_read_a_conflict_and_the_same_bytes_find_an_object_in_either_place() {
    let (f, _, b) = mixed();
    both_read(&f.store, &f);
    let (found, same) = vcon(B, "below");
    assert_eq!(
        f.store.create(&f.caller, &found, &same),
        Ok(Created::Same(b)),
        "the stored bytes are compared"
    );
}

#[test]
fn check_and_examine_find_nothing_wrong_with_a_mixed_directory() {
    let (f, _, _) = mixed();
    assert_eq!(f.store.check(), Ok(vec![]), "no object is missing");
    let start = datetime!(2026-10-23 12:00 UTC);
    let found = f
        .store
        .examine(Retention::Years(7), start, start)
        .expect("examined");
    assert_eq!(found.damaged, vec![], "each object opens");
    assert_eq!(found.leftovers, Vec::<String>::new(), "each has its row");
}

#[test]
fn a_backup_of_a_mixed_directory_opens_whole() {
    let (f, _, _) = mixed();
    let dir = f.dir.path().join("backup");
    let copied = f.store.backup_to(&dir).expect("backs up");
    assert_eq!(copied.versions, 2, "both versions");
    let restored = Store::open_beside(
        &dir,
        f.tenant(),
        f.tenant_key(),
        f.fs.clone(),
        f.clock.clone(),
    )
    .expect("the backup opens");
    both_read(&restored, &f);
}

#[test]
fn an_export_reads_an_object_in_either_place() {
    let (f, _, _) = mixed();
    for kept in f.store.kept_versions(None, None).expect("listed") {
        let sealed = f.store.sealed_of(&kept).expect("reads").expect("kept");
        f.store.open_sealed(&kept, &sealed).expect("opens");
    }
}

#[cfg(feature = "postgres")]
#[test]
fn a_catalog_move_compares_an_object_in_either_place() {
    let (f, _, b) = mixed();
    assert_eq!(
        f.store.moved_body(B.parse().expect("a uuid"), b),
        Ok(vcon(B, "below").1),
        "the body it opens to compare"
    );
}

#[test]
fn a_rotated_tenant_key_opens_an_object_in_either_place() {
    use crate::envelope::Key;
    let (f, _, _) = mixed();
    let new = Key::generate().expect("a key");
    // The catalog's own key follows the tenant key, and is not turned here:
    // the wrapped data keys are what an object needs.
    assert_eq!(f.store.rewrap(&new, 10), Ok(2), "both rows");
    assert_eq!(
        f.store.check(),
        Ok(vec![]),
        "the objects stay where they are"
    );
    assert_eq!(f.store.rows_under_other_keys(), Ok(2), "under the new key");
}

#[test]
fn a_replace_and_a_purge_remove_an_object_in_either_place() {
    let (f, a, b) = mixed();
    let (found, newer) = vcon(B, "newer");
    let current = f
        .store
        .replace(&f.caller, b, &found, &newer)
        .expect("replaced");
    assert_eq!(is_in(&f, current), [true, false], "a new object is flat");
    for uuid in [A, B] {
        f.store
            .delete(&f.caller, uuid.parse().expect("uuid"), Retention::Days(0))
            .expect("deleted and erased");
    }
    for version in [a, b, current] {
        assert_eq!(is_in(&f, version), [false, false], "{version} is gone");
    }
}

#[test]
fn a_pack_run_reads_and_removes_an_object_in_either_place() {
    let (mut f, a, b) = mixed();
    let _packs = super::packer::tests::with_packs(&mut f);
    f.store
        .pack(&super::packer::PackPlan::with_limit(1 << 20))
        .expect("packed");
    for version in [a, b] {
        assert_eq!(is_in(&f, version), [false, false], "{version} is packed");
    }
    both_read(&f.store, &f);
}

#[test]
fn an_erasure_reads_and_removes_an_object_below() {
    let f = fixture();
    let bytes = serde_json::to_vec(&json!({
        "vcon": "0.4.0", "uuid": A, "created_at": "2026-10-23T12:00:00Z",
        "parties": [{"tel": "+15555550100", "name": "Alice"}, {"tel": "+15555550101"}],
        "dialog": [], "analysis": [], "attachments": []
    }))
    .expect("json");
    let limits = vcon::read::Limits::new(1 << 20);
    let found = vcon::read::inspect(&bytes, None, &limits, &std::collections::BTreeSet::new())
        .expect("a vCon");
    let Ok(Created::New(old)) = f.store.create(&f.caller, &found, &bytes) else {
        panic!("a new vCon")
    };
    below(&f, &old.to_string());
    f.store
        .erase_party(
            &f.caller,
            found.uuid,
            old,
            0,
            false,
            Quota::default(),
            1 << 20,
        )
        .expect("erased");
    assert_eq!(is_in(&f, old), [false, false], "the old version is gone");
    let left = String::from_utf8(body(&f.store, &f, A).expect("reads")).expect("UTF-8");
    assert!(!left.contains("Alice"), "and the party with it: {left}");
}

#[test]
fn recovery_keeps_a_named_object_and_removes_a_leftover_in_either_place() {
    let (f, a, b) = mixed();
    let left = VersionId::generate();
    let half = VersionId::generate();
    f.store.objects.put(left, b"left").expect("put");
    below(&f, &left.to_string());
    let tmp = format!("{half}.tmp");
    f.fs.write_new(&f.store.objects_dir.join(&tmp), b"half")
        .expect("written");
    below(&f, &tmp);
    let [_, wrong] = places(&f, &left.to_string());
    let wrong = wrong.with_file_name("0".repeat(32));
    let ours = left.to_string().starts_with("00");
    f.fs.write_new(&wrong, b"not ours").expect("written");
    f.store.recover(Writers::None).expect("recovers");
    assert_eq!(is_in(&f, a), [true, false], "a named object stays");
    assert_eq!(is_in(&f, b), [false, true], "and one below");
    assert_eq!(is_in(&f, left), [false, false], "a leftover goes");
    assert!(
        places(&f, &tmp).iter().all(|p| f.fs.read(p).is_err()),
        "and a half-written one"
    );
    assert_eq!(
        f.fs.read(&wrong).is_ok(),
        !ours,
        "a name in the wrong directory is not ours"
    );
}

/// A removal of a leftover below is durable once recovery returns.
#[test]
fn a_leftover_removed_below_stays_removed_after_a_crash() {
    let f = fixture();
    let left = VersionId::generate();
    f.store.objects.put(left, b"left").expect("put");
    below(&f, &left.to_string());
    f.store.recover(Writers::None).expect("recovers");
    f.fs.crash();
    assert_eq!(is_in(&f, left), [false, false], "the directory was synced");
}

// A directory that takes no more names.

/// What a refused store may leave: files, rows, the counted usage.
fn state(f: &Fixture) -> (Vec<String>, i64, i64, Option<crate::limits::Usage>) {
    (
        f.store.objects.list().expect("listed"),
        count(&f.store, "SELECT count(*) FROM version"),
        count(&f.store, "SELECT count(*) FROM vcon"),
        f.store.read(|tx| tx.usage()).expect("read"),
    )
}

#[test]
fn a_store_a_full_directory_refuses_leaves_no_row_no_file_and_no_usage() {
    let f = fixture();
    store(&f, A, "kept");
    f.store.usage().expect("counted");
    let before = state(&f);
    let (found, bytes) = vcon(C, "refused");
    // No name for the temporary file, then one for it and none for the
    // object's own.
    for left in [0, 1] {
        f.fs.take_names(Some(left), true);
        let (refused, log) = logged(|| f.store.create(&f.caller, &found, &bytes));
        assert_eq!(
            refused,
            Err(StoreError::DirectoryFull),
            "after {left} more names: the directory, not the disk"
        );
        assert!(
            log.contains("ERROR") && log.contains("directory takes no more files"),
            "the log names it: {log}"
        );
        assert!(!log.contains(C), "and no uuid: {log}");
        assert_eq!(state(&f), before, "nothing is left after {left} names");
    }
    // In memory, until recovery or the next start: the mark of a write
    // under way. It names no file, and keeps nothing.
    assert_eq!(
        f.store.pending_writes().expect("read").len(),
        2,
        "one mark for each refused store"
    );
    f.fs.take_names(None, true);
    f.store.recover(Writers::None).expect("recovers");
    assert_eq!(
        f.store.pending_writes().expect("read"),
        vec![],
        "recovery drops them"
    );
    store(&f, C, "refused");
    assert_eq!(
        body(&f.store, &f, C),
        Ok(bytes),
        "stored once names are taken again"
    );
}

#[test]
fn a_full_disk_is_not_called_a_full_directory() {
    let f = fixture();
    f.fs.take_names(Some(0), false);
    let (found, bytes) = vcon(C, "refused");
    let (refused, log) = logged(|| f.store.create(&f.caller, &found, &bytes));
    assert_eq!(refused, Err(StoreError::Io), "a failure of the server");
    assert!(
        log.contains(&format!("os_error={}", libc::ENOSPC)) && !log.contains("directory"),
        "logged by the system's error: {log}"
    );
}

#[test]
fn a_replace_a_full_directory_refuses_keeps_the_current_version() {
    let f = fixture();
    let old = store(&f, A, "kept");
    let before = state(&f);
    f.fs.take_names(Some(1), true);
    let (found, newer) = vcon(A, "newer");
    assert_eq!(
        f.store.replace(&f.caller, old, &found, &newer),
        Err(StoreError::DirectoryFull),
        "refused"
    );
    assert_eq!(state(&f), before, "nothing changed");
    f.clock.set(f.clock.now() + Duration::days(1));
    f.fs.take_names(None, true);
    assert_eq!(body(&f.store, &f, A), Ok(vcon(A, "kept").1), "still read");
}
