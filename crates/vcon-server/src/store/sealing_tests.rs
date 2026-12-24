// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of sending a Store that changes while it is sent: what comes out
//! at the other end is a tenant's directory, whole, however its versions
//! were purged and made meanwhile.

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{BackupError, RecordOut, SendError, Store, TRIES, Writer};
use crate::clock::Clock;
use crate::retention::Retention;
use crate::seal::records;
use crate::seal::restore::NewDirectory;
use crate::store::Examination;
use crate::store::testing::vcon;
use crate::store::tests::{Fixture, fixture};

const TENANT: &str = "tenants/t1";

fn uuid(n: usize) -> String {
    format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
}

fn store_one(f: &Fixture, n: usize) {
    let (found, body) = vcon(&uuid(n), "held");
    f.store.create(&f.caller, &found, &body).expect("create");
}

/// Deletes and purges the vCons `which`, rows and files.
fn purge(f: &Fixture, which: std::ops::Range<usize>) {
    for n in which {
        let id = uuid(n).parse().expect("a uuid");
        f.store
            .delete(&f.caller, id, Retention::Days(0))
            .expect("deleted");
    }
    f.store.purge_due(Retention::Days(0)).expect("purged");
}

/// Takes the records in memory, and does `then` once the record number `at`
/// begins: something happens in the middle of a backup.
struct Meddled<'t> {
    bytes: Vec<u8>,
    records: usize,
    at: usize,
    then: Option<Box<dyn FnOnce() + 't>>,
}

impl Write for Meddled<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl RecordOut for Meddled<'_> {
    fn record_begins(&mut self) -> io::Result<()> {
        if self.records == self.at
            && let Some(then) = self.then.take()
        {
            then();
        }
        self.records += 1;
        Ok(())
    }
}

/// What was sent, restored to a directory and examined.
struct Restored {
    dir: PathBuf,
    versions: u64,
    totals: records::Totals,
}

/// Sends the Store while `then` happens as record `at` begins, and restores
/// what was sent.
fn sent(f: &Fixture, at: usize, then: impl FnOnce()) -> Result<Restored, SendError> {
    let scratch = f.dir.path().join("scratch");
    std::fs::create_dir(&scratch).expect("scratch");
    let mut out = Writer::new(Meddled {
        bytes: Vec::new(),
        records: 0,
        at,
        then: Some(Box::new(then)),
    });
    let versions = f.store.send_to(TENANT, &scratch, &mut out)?;
    let bytes = out.finish(|_| Vec::new()).expect("written").bytes;
    let to = f.dir.path().join("restored");
    let mut directory = NewDirectory::begin(&to).expect("begun");
    let read = records::read(&mut &bytes[..], &mut directory).expect("the records are right");
    directory.publish().expect("published");
    Ok(Restored {
        dir: to.join(TENANT),
        versions,
        totals: read.totals,
    })
}

/// Opens the restored directory as a Store, and checks that it is whole:
/// every row has its object, and every object its row.
fn whole(f: &Fixture, restored: &Restored) -> Examination {
    let store = Store::open_beside(
        &restored.dir,
        f.tenant(),
        f.tenant_key(),
        Arc::new(crate::fs::OsFs),
        f.clock.clone(),
    )
    .expect("opens under the tenant key");
    let now = f.clock.now();
    let found = store
        .examine(Retention::Years(7), now, now)
        .expect("examines");
    assert!(found.damaged.is_empty(), "damaged: {:?}", found.damaged);
    assert!(
        found.leftovers.is_empty(),
        "no file without a row: {:?}",
        found.leftovers
    );
    assert_eq!(
        found.versions, restored.versions,
        "the versions it says it sent"
    );
    found
}

#[test]
fn a_store_left_alone_is_sent_whole() {
    let f = fixture();
    // More than two pages of the test build.
    (0..7).for_each(|n| store_one(&f, n));
    let restored = sent(&f, usize::MAX, || ()).expect("sent");
    assert_eq!(whole(&f, &restored).versions, 7, "every version");
    assert_eq!(
        (restored.totals.files, restored.totals.dropped),
        (8, 0),
        "seven objects and the catalog, nothing taken back"
    );
}

/// Versions purged before they were sent, and after.
#[test]
fn versions_purged_meanwhile_are_not_in_the_backup() {
    for at in 0..8 {
        let f = fixture();
        (0..7).for_each(|n| store_one(&f, n));
        let restored = sent(&f, at, || purge(&f, 0..7)).expect("sent");
        let left = whole(&f, &restored).versions;
        // From the last object on nothing is found missing: the catalog
        // copied first is right for what was sent.
        let expected = if at < 6 { 0 } else { 7 };
        assert_eq!(left, expected, "all purged as record {at} began");
    }
}

#[test]
fn a_version_stored_meanwhile_comes_with_the_second_copy() {
    let f = fixture();
    (0..5).for_each(|n| store_one(&f, n));
    let restored = sent(&f, 1, || {
        purge(&f, 0..4);
        (10..13).for_each(|n| store_one(&f, n));
    })
    .expect("sent");
    assert_eq!(
        whole(&f, &restored).versions,
        4,
        "the one left and the three made meanwhile"
    );
    assert!(restored.totals.dropped > 0, "what was sent is taken back");
}

#[test]
fn a_store_that_keeps_changing_is_given_up() {
    let f = fixture();
    let copies = Arc::new(AtomicUsize::new(0));
    let seen = copies.clone();
    let caller = crate::store::Caller { key: f.caller.key };
    *f.store.hooks.copied.lock().expect("hook") = Some(Box::new(move |store: &Store| {
        // Each copy names a vCon that is purged before it is read.
        let n = seen.fetch_add(1, Ordering::SeqCst);
        let id = uuid(n).parse().expect("a uuid");
        store
            .delete(&caller, id, Retention::Days(0))
            .expect("deleted");
        store.purge_due(Retention::Days(0)).expect("purged");
        let (found, body) = vcon(&uuid(n + 1), "held");
        store.create(&caller, &found, &body).expect("create");
    }));
    store_one(&f, 0);
    assert!(
        matches!(
            sent(&f, usize::MAX, || ()),
            Err(SendError::Backup(BackupError::KeptChanging))
        ),
        "after its tries"
    );
    assert_eq!(copies.load(Ordering::SeqCst), TRIES, "and no more");
}

/// The packer moves objects that the first copy of the catalog still calls
/// files: they are missing there, and sent from their pack by the second.
#[test]
fn versions_packed_meanwhile_are_all_in_the_backup() {
    let mut f = fixture();
    (0..7).for_each(|n| store_one(&f, n));
    crate::store::packer::tests::with_packs(&mut f);
    let f = f;
    let restored = sent(&f, 2, || {
        f.store
            .pack(&crate::store::packer::PackPlan::with_limit(1 << 20))
            .expect("packs");
    })
    .expect("sent");
    assert_eq!(whole(&f, &restored).versions, 7, "every version");
    assert_eq!(
        (restored.totals.files, restored.totals.dropped),
        (8, 0),
        "each object once, and the catalog"
    );
}

/// A packed version is sent as an object, and the catalog says so.
#[test]
fn packed_versions_are_sent_as_objects() {
    let mut f = fixture();
    (0..5).for_each(|n| store_one(&f, n));
    crate::store::packer::tests::with_packs(&mut f);
    f.store
        .pack(&crate::store::packer::PackPlan::with_limit(1 << 20))
        .expect("packs");
    let restored = sent(&f, usize::MAX, || ()).expect("sent");
    assert_eq!(whole(&f, &restored).versions, 5, "every version");
    assert_eq!(restored.totals.files, 6, "an object each, and the catalog");
}

/// The last close of the copy empties its WAL, unless the checkpoint fails,
/// as on a full disk, or another connection holds the copy, as here. The
/// one file that would be sent is then not the whole catalog.
#[test]
fn a_catalog_whose_last_changes_are_beside_its_file_is_not_sent() {
    let f = fixture();
    store_one(&f, 0);
    let copy = f.dir.path().join("scratch/catalog.sqlite");
    let key = crate::envelope::catalog_key(&f.tenant_key()).expect("its key");
    let held = Arc::new(std::sync::Mutex::new(None));
    let holds = held.clone();
    *f.store.hooks.copied.lock().expect("hook") = Some(Box::new(move |_: &Store| {
        let open = crate::catalog::open(&copy, &key, "").expect("opens");
        *holds.lock().expect("held") = Some(open);
    }));
    assert!(
        matches!(
            sent(&f, usize::MAX, || ()),
            Err(SendError::Backup(BackupError::Io))
        ),
        "refused"
    );
    drop(held);
}
