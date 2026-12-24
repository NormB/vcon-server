// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of sending the whole data directory while tenants come and go: the
//! registry in the backup lists the tenants in it, no more and no fewer
//! (review finding H1).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{Actor, Backup, Last, Path, SealError, TenantId, Tenants, Writer};
use crate::clock::Clock;
use crate::fs::OsFs;
use crate::seal::records;
use crate::seal::restore::NewDirectory;
use crate::store::Caller;
use crate::store::testing::vcon;
use crate::tenants::Removal;
use crate::tenants::tests::{Fixture, fixture};

fn tenant(tenants: &Tenants, name: &str) -> TenantId {
    let id = tenants.create(Actor::Cli, name, None).expect("creates");
    let caller = Caller {
        key: crate::envelope::Key::generate().expect("key").id(),
    };
    let (found, body) = vcon("01a07da8-c2bb-83e5-b9a2-279000000000", name);
    tenants
        .store(id)
        .expect("store")
        .create(&caller, &found, &body)
        .expect("create");
    id
}

/// Sends the data directory, and restores what was sent.
fn sent(f: &Fixture) -> Result<(Backup, PathBuf, records::Totals), SealError> {
    let scratch = f.dir.path().join("scratch");
    crate::fs::Fs::create_dir_all(&*f.fs, &scratch).expect("scratch");
    let mut out = Writer::new(Vec::new());
    let done = f.tenants.send_to(&scratch, &mut out)?;
    let bytes = out.finish(|_| Vec::new()).expect("written");
    let to = f.dir.path().join("restored");
    let mut directory = NewDirectory::begin(&to).expect("begun");
    let read = records::read(&mut &bytes[..], &mut directory).expect("the records are right");
    read.paths
        .is_data_directory()
        .expect("the registry comes last");
    directory.publish().expect("published");
    Ok((done, to, read.totals))
}

/// The names of the tenants in the backup at `to`, each opened and whole.
fn whole(f: &Fixture, to: &Path) -> Vec<String> {
    let backup = Tenants::open_beside(to, f.master_key(), Arc::new(OsFs), f.clock.clone())
        .expect("opens under the master key");
    let found = backup
        .examine(crate::retention::Retention::Years(7), f.clock.now())
        .expect("examines");
    for tenant in &found.tenants {
        let store = tenant.store.as_ref().expect("its catalog opens");
        assert!(
            store.damaged.is_empty() && store.leftovers.is_empty(),
            "{}: whole",
            tenant.name
        );
        assert_eq!(store.versions, 1, "{}: its version", tenant.name);
    }
    let mut directories: Vec<_> = std::fs::read_dir(to.join("tenants"))
        .expect("tenants")
        .map(|e| e.expect("an entry").file_name())
        .collect();
    directories.sort();
    assert_eq!(
        directories.len(),
        found.tenants.len(),
        "no directory without a tenant: {directories:?}"
    );
    let mut names: Vec<String> = found.tenants.into_iter().map(|t| t.name).collect();
    names.sort();
    names
}

#[test]
fn a_data_directory_is_sent_whole() {
    let f = fixture();
    tenant(&f.tenants, "acme");
    tenant(&f.tenants, "globex");
    let (done, to, totals) = sent(&f).expect("sent");
    assert_eq!(
        (done.tenants, done.versions, done.tries),
        (2, 2, 1),
        "what it says"
    );
    assert_eq!(totals.dropped, 0, "nothing is taken back");
    assert_eq!(whole(&f, &to), ["acme", "globex"], "both");
}

/// H1: a tenant removed after it was sent. The registry sent after it does
/// not list it, and the backup takes its files back.
#[test]
fn a_tenant_removed_meanwhile_is_not_in_the_backup() {
    let f = fixture();
    let ids = [tenant(&f.tenants, "acme"), tenant(&f.tenants, "globex")];
    // Whichever is sent second, the first is removed then.
    let sent_first = Arc::new(std::sync::Mutex::new(None));
    for id in ids {
        let (server, first) = (another(&f), sent_first.clone());
        let store = f.tenants.store(id).expect("store");
        store.on_backup_copied(Box::new(move |_: &crate::store::Store| {
            let mut first = first.lock().expect("first");
            match *first {
                None => *first = Some(id),
                Some(gone) if gone != id => {
                    server
                        .remove(Actor::Cli, gone, Removal::Force)
                        .expect("removes");
                }
                Some(_) => {}
            }
        }));
    }
    let (done, to, totals) = sent(&f).expect("sent");
    assert_eq!((done.tenants, done.versions), (1, 1), "the one left");
    assert_eq!(totals.dropped, 1, "the other is taken back");
    assert_eq!(whole(&f, &to).len(), 1, "and only one is in the backup");
}

/// The registry open a second time, as the server has it.
fn another(f: &Fixture) -> Tenants {
    Tenants::open_beside(f.dir.path(), f.master_key(), f.fs.clone(), f.clock.clone())
        .expect("a second registry")
}

/// One made after the tenants were listed is in the registry's copy: it is
/// sent too, and the registry copied again.
#[test]
fn a_tenant_made_meanwhile_is_in_the_backup_with_its_data() {
    let f = fixture();
    tenant(&f.tenants, "acme");
    let once = Arc::new(AtomicUsize::new(0));
    let store = f
        .tenants
        .store(f.tenants.ids().expect("ids")[0])
        .expect("store");
    let server = another(&f);
    store.on_backup_copied(Box::new(move |_: &crate::store::Store| {
        if once.fetch_add(1, Ordering::SeqCst) == 0 {
            tenant(&server, "late");
        }
    }));
    let (done, to, _) = sent(&f).expect("sent");
    assert_eq!((done.tenants, done.tries), (2, 2), "a second try");
    assert_eq!(whole(&f, &to), ["acme", "late"], "both");
}

#[test]
fn the_log_names_the_last_sealed_backup_past_plain_ones() {
    use crate::seal::Hex;
    use crate::seal::manifest::Previous;
    let f = fixture();
    let last = |number| Last {
        series: Hex([7; 16]),
        backup: Previous {
            number,
            statement: Hex([9; 48]),
        },
    };
    assert_eq!(f.tenants.last_sealed(), Ok(None), "none yet");
    for number in [1, 2] {
        f.tenants
            .record_sealed(Actor::Cli, Ok(last(number)))
            .expect("recorded");
    }
    f.tenants
        .record_sealed(Actor::Cli, Err(500))
        .expect("recorded");
    f.tenants
        .backup(Actor::Cli, &f.dir.path().join("plain"))
        .expect("backs up");
    assert_eq!(
        f.tenants.last_sealed(),
        Ok(Some(last(2))),
        "the newest that was sealed"
    );
}

/// The registry's copy is opened with its WAL, and sent without it.
#[test]
fn a_registry_whose_last_changes_are_beside_its_file_is_not_sent() {
    let f = fixture();
    tenant(&f.tenants, "acme");
    let copy = f.dir.path().join("scratch/server.sqlite");
    let key = crate::envelope::catalog_key(&f.master_key()).expect("its key");
    let held = Arc::new(std::sync::Mutex::new(None));
    let holds = held.clone();
    *f.tenants.hooks.registry_copied.lock().expect("hook") = Some(Box::new(move |_: &Tenants| {
        let open = crate::catalog::open(&copy, &key, "").expect("opens");
        open.execute_batch("UPDATE tenant SET id = id")
            .expect("written");
        *holds.lock().expect("held") = Some(open);
    }));
    let refused = sent(&f).map(|(done, ..)| done);
    assert!(
        matches!(
            refused,
            Err(SealError::Backup(crate::tenants::BackupError::Io))
        ),
        "{refused:?}"
    );
    drop(held);
}
