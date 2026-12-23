// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The registry over a key backend: tenants made, opened and rotated
//! through `BackendWrap` keep their key-encryption keys in their rows, and
//! a registry opened with the master key file refuses a data directory
//! whose root a key backend wraps, naming the backend.

use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use time::macros::datetime;

use super::{BackupError, OpenStep, OpensWith, ROOT_FILE, RegistryError, Tenants};
use crate::audit::Actor;
use crate::backend::{Catalogs, ObjectPlace};
use crate::catalog;
use crate::clock::ManualClock;
use crate::envelope::{self, Key};
use crate::fs::CrashFs;
use crate::ids::TenantId;
use crate::key_wrap::blob::{BackendKind, WrapRef};
use crate::key_wrap::testing::{Call, Fail, Scripted};
use crate::key_wrap::{BackendWrap, KeyWrap, WrapContext};
use crate::store::Caller;
use crate::store::testing::vcon;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

fn master_file(dir: &Path) -> PathBuf {
    let path = dir.join("master.key");
    let bytes: [u8; 32] = aws_lc_rs::rand::generate(&aws_lc_rs::rand::SystemRandom::new())
        .expect("random bytes")
        .expose();
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .expect("create the key file")
        .write_all(&bytes)
        .expect("write the key file");
    path
}

/// Writes `bytes` to `path`, mode 0600, as the server writes registry.key.
fn write_private(path: &Path, bytes: &[u8]) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, bytes).expect("written");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
}

struct World {
    data: tempfile::TempDir,
    _keys: tempfile::TempDir,
    master: PathBuf,
    fs: Arc<CrashFs>,
    clock: Arc<ManualClock>,
    backend: Scripted,
    /// The root's key-wrap blob, as registry.key holds it.
    root: Vec<u8>,
}

impl World {
    fn new() -> World {
        let data = tempfile::tempdir().expect("temp dir");
        let keys = tempfile::tempdir().expect("temp dir");
        let master = master_file(keys.path());
        let backend = Scripted::new(BackendKind::Pkcs11, "vcon-1");
        let (_, root) = BackendWrap::create(backend.clone()).expect("a root");
        write_private(&data.path().join(ROOT_FILE), &root);
        World {
            fs: Arc::new(CrashFs::new(data.path())),
            clock: Arc::new(ManualClock::at(datetime!(2026-11-25 12:00 UTC))),
            data,
            _keys: keys,
            master,
            backend,
            root,
        }
    }

    /// The registry over the backend, opened as a start opens it.
    fn open(&self) -> Tenants {
        let wrap = BackendWrap::open(self.backend.clone(), &self.root).expect("the root opens");
        let tenants = Tenants::opened(
            self.data.path(),
            Box::new(wrap),
            self.fs.clone(),
            self.clock.clone(),
            false,
            ObjectPlace::Local,
            &Catalogs::Local,
        )
        .expect("opens");
        tenants
            .recover(crate::store::pending::Writers::Maybe)
            .expect("recovers");
        tenants
    }

    /// The registry opened with the master key file, as every release so
    /// far opens one.
    fn open_with_file(&self) -> Result<Tenants, RegistryError> {
        Tenants::open(
            self.data.path(),
            Key::load_master(&self.master).expect("the master key"),
            self.fs.clone(),
            self.clock.clone(),
        )
    }

    fn open_beside_with_file(&self) -> Result<Tenants, RegistryError> {
        Tenants::open_beside(
            self.data.path(),
            Key::load_master(&self.master).expect("the master key"),
            self.fs.clone(),
            self.clock.clone(),
        )
    }

    /// server.sqlite under the root's catalog key.
    fn registry(&self, tenants: &Tenants) -> rusqlite::Connection {
        let key = envelope::catalog_key(tenants.wrap.root()).expect("catalog key");
        catalog::open(&self.data.path().join("server.sqlite"), &key, "").expect("server.sqlite")
    }

    fn row(&self, tenants: &Tenants, id: TenantId) -> crate::backend::TenantRow {
        tenants
            .registry
            .snapshot()
            .expect("a snapshot")
            .tenant(id)
            .expect("reads")
            .expect("the row")
    }

    fn write_root(&self, bytes: &[u8]) {
        write_private(&self.data.path().join(ROOT_FILE), bytes);
    }
}

fn caller() -> Caller {
    Caller {
        key: Key::generate().expect("key").id(),
    }
}

fn store_one(tenants: &Tenants, id: TenantId) {
    let store = tenants.store(id).expect("opens");
    let (found, body) = vcon(UUID, "kept");
    store.create(&caller(), &found, &body).expect("stores");
}

fn read_one(tenants: &Tenants, id: TenantId) -> Vec<u8> {
    tenants
        .store(id)
        .expect("opens")
        .get(&caller(), UUID.parse().expect("uuid"))
        .expect("reads back")
        .body
}

// Success.

#[test]
fn a_tenant_made_under_a_backend_keeps_its_kek_in_its_row() {
    let w = World::new();
    let tenants = w.open();
    let id = tenants.create(Actor::Cli, "acme", None).expect("made");
    let row = w.row(&tenants, id);
    let kek = row.kek.expect("the key-encryption key is recorded");
    assert_eq!(kek.wrap_ref, "pkcs11:vcon-1", "under the backend's key");
    assert_eq!(row.pending_kek, None, "nothing pending");
}

#[test]
fn a_tenants_data_reads_back_after_a_restart_of_the_backend() {
    let mut w = World::new();
    let id = {
        let tenants = w.open();
        let id = tenants.create(Actor::Cli, "acme", None).expect("made");
        store_one(&tenants, id);
        id
    };
    w.backend = w.backend.restarted();
    let tenants = w.open();
    assert_eq!(
        read_one(&tenants, id),
        vcon(UUID, "kept").1,
        "the same body"
    );
    assert!(
        w.backend
            .calls()
            .contains(&Call::Unwrap(WrapContext::Tenant(id))),
        "the tenant's key-encryption key was unwrapped by the backend"
    );
}

#[test]
fn a_tenant_rekey_under_a_backend_gives_a_new_kek() {
    let w = World::new();
    let tenants = w.open();
    let id = tenants.create(Actor::Cli, "acme", None).expect("made");
    store_one(&tenants, id);
    let before = w.row(&tenants, id).kek.expect("a kek");
    tenants.rekey_tenant(Actor::Cli, id).expect("rotates");
    let row = w.row(&tenants, id);
    let after = row.kek.expect("a kek");
    assert_ne!(after.blob, before.blob, "a new key-encryption key");
    assert_eq!(row.pending_kek, None, "promoted");
    assert_eq!(read_one(&tenants, id), vcon(UUID, "kept").1, "still reads");
}

#[test]
fn key_order_under_a_backend_finds_every_tenant_in_order() {
    let w = World::new();
    let tenants = w.open();
    for name in ["acme", "globex"] {
        tenants.create(Actor::Cli, name, None).expect("made");
    }
    let order = tenants.key_order().expect("reads");
    assert_eq!(order.wrapped_elsewhere, 0, "every key opens: {order:?}");
    assert!(order.is_sound(), "in order: {order:?}");
}

#[test]
fn the_registry_is_under_the_roots_catalog_key() {
    let w = World::new();
    let tenants = w.open();
    tenants.create(Actor::Cli, "acme", None).expect("made");
    let conn = w.registry(&tenants);
    let count: i64 = conn
        .query_row("SELECT count(*) FROM tenant", [], |r| r.get(0))
        .expect("counts");
    assert_eq!(count, 1, "server.sqlite opens under the root's catalog key");
    let master = Key::load_master(&w.master).expect("the master key");
    assert!(
        catalog::open(
            &w.data.path().join("server.sqlite"),
            &envelope::catalog_key(&master).expect("catalog key"),
            ""
        )
        .is_err(),
        "and not under the master key's"
    );
}

#[test]
fn a_pending_key_under_a_backend_is_recorded_with_its_kek() {
    let w = World::new();
    let tenants = w.open();
    let id = tenants.create(Actor::Cli, "acme", None).expect("made");
    *tenants.hooks.rekey_stop.lock().expect("hook") = Some(super::rekey::RekeyStep::Pending);
    assert!(tenants.rekey_tenant(Actor::Cli, id).is_err(), "stopped");
    let row = w.row(&tenants, id);
    assert!(row.pending.is_some(), "a pending key");
    assert_eq!(
        row.pending_kek.map(|k| k.wrap_ref),
        Some("pkcs11:vcon-1".to_owned()),
        "under its own key-encryption key"
    );
    tenants
        .rekey_tenant(Actor::Cli, id)
        .expect("the run again finishes");
    assert_eq!(w.row(&tenants, id).pending_kek, None, "promoted");
}

// Failure.

#[test]
fn the_master_key_file_refuses_a_root_a_backend_wraps_naming_it() {
    let w = World::new();
    let result = w.open_with_file();
    assert!(
        matches!(
            result,
            Err(RegistryError::RootWrapped(
                Some(BackendKind::Pkcs11),
                "registry.key"
            ))
        ),
        "the backend's kind: {:?}",
        result.err()
    );
}

#[test]
fn the_refusal_says_which_backend_wraps_the_root() {
    let w = World::new();
    let text = w.open_with_file().err().expect("refused").to_string();
    assert_eq!(
        text,
        "the registry's root key is wrapped by the key backend pkcs11 (registry.key), not by the \
         master key file",
        "the text"
    );
}

#[test]
fn a_command_beside_a_server_refuses_it_too() {
    let w = World::new();
    let result = w.open_beside_with_file();
    assert!(
        matches!(
            result,
            Err(RegistryError::RootWrapped(
                Some(BackendKind::Pkcs11),
                "registry.key"
            ))
        ),
        "{:?}",
        result.err()
    );
}

#[test]
fn the_refusal_makes_no_registry() {
    let w = World::new();
    assert!(w.open_with_file().is_err(), "refused");
    assert!(
        !w.data.path().join("server.sqlite").exists(),
        "nothing was made"
    );
}

#[test]
fn a_row_under_another_backend_key_is_counted_elsewhere_without_a_call() {
    let w = World::new();
    let tenants = w.open();
    let id = tenants.create(Actor::Cli, "acme", None).expect("made");
    // A second tenant stays under this backend's key: its row's
    // key-encryption key reaches the backend, and its key opens.
    let ours = tenants.create(Actor::Cli, "globex", None).expect("made");
    let other = Scripted::new(BackendKind::Pkcs11, "vcon-2");
    let (theirs, _) = BackendWrap::create(other).expect("a root");
    let wrapped = theirs
        .wrap(id, &Key::generate().expect("key"))
        .expect("wraps");
    let kek = wrapped.kek.expect("a kek");
    w.registry(&tenants)
        .execute(
            "UPDATE tenant SET wrapped_tenant_key = ?1, wrap_ref = ?2, wrapped_kek = ?3 \
             WHERE id = ?4",
            rusqlite::params![wrapped.key, kek.wrap_ref, kek.blob, id.0],
        )
        .expect("moves the row under the other key");
    w.backend.clear_calls();
    let order = tenants.key_order().expect("reads");
    assert_eq!(order.wrapped_elsewhere, 1, "only acme: {order:?}");
    let calls = w.backend.calls();
    assert!(
        calls.contains(&Call::Unwrap(WrapContext::Tenant(ours))),
        "the backend was asked for globex's key: {calls:?}"
    );
    assert!(
        !calls.contains(&Call::Unwrap(WrapContext::Tenant(id))),
        "and not for acme's: {calls:?}"
    );
}

#[test]
fn a_store_whose_key_the_backend_refuses_does_not_open() {
    let w = World::new();
    let tenants = w.open();
    let id = tenants.create(Actor::Cli, "acme", None).expect("made");
    w.backend.fail_unwraps(&[Some(Fail::Damaged)]);
    assert!(tenants.store(id).is_err(), "refused");
    assert!(tenants.store(id).is_ok(), "the next try opens");
}

#[test]
fn a_create_the_backend_refuses_leaves_no_tenant() {
    let w = World::new();
    let tenants = w.open();
    w.backend.fail_wraps(&[Some(Fail::Damaged)]);
    assert!(tenants.create(Actor::Cli, "acme", None).is_err(), "refused");
    let count: i64 = w
        .registry(&tenants)
        .query_row("SELECT count(*) FROM tenant", [], |r| r.get(0))
        .expect("counts");
    assert_eq!(count, 0, "no row");
    let dirs = std::fs::read_dir(w.data.path().join("tenants"))
        .map(Iterator::count)
        .unwrap_or(0);
    assert_eq!(dirs, 0, "no directory");
}

// Edge.

#[test]
fn a_root_blob_that_does_not_read_is_still_refused() {
    let w = World::new();
    w.write_root(&[9, 9, 9]);
    let result = w.open_with_file();
    assert!(
        matches!(
            result,
            Err(RegistryError::RootWrapped(None, "registry.key"))
        ),
        "{:?}",
        result.err()
    );
    assert_eq!(
        result.err().expect("refused").to_string(),
        "the registry's root key is wrapped by a key backend this build does not know \
         (registry.key), not by the master key file",
        "the text"
    );
}

#[test]
fn an_empty_registry_key_file_is_refused() {
    let w = World::new();
    w.write_root(&[]);
    assert!(
        matches!(
            w.open_with_file(),
            Err(RegistryError::RootWrapped(None, "registry.key"))
        ),
        "an empty file is not taken for no file"
    );
}

#[test]
fn a_registry_key_that_cannot_be_read_names_the_step_and_file() {
    let w = World::new();
    std::fs::remove_file(w.data.path().join(ROOT_FILE)).expect("remove");
    std::fs::create_dir(w.data.path().join(ROOT_FILE)).expect("a directory in its place");
    let result = w.open_with_file();
    match result {
        Err(RegistryError::Failed { step, path, .. }) => {
            assert_eq!(step, OpenStep::RootKey, "reading the root");
            assert_eq!(path, w.data.path().join(ROOT_FILE), "registry.key");
        }
        other => panic!("expected a failed read, got {:?}", other.err()),
    }
}

#[test]
fn without_registry_key_the_master_key_file_opens_as_before() {
    let w = World::new();
    std::fs::remove_file(w.data.path().join(ROOT_FILE)).expect("remove");
    let tenants = w.open_with_file().expect("opens under the master key file");
    let id = tenants.create(Actor::Cli, "acme", None).expect("made");
    assert_eq!(w.row(&tenants, id).kek, None, "under the master key file");
}

#[test]
fn a_backend_that_fails_once_at_open_leaves_the_tenant_closed_until_it_succeeds() {
    let w = World::new();
    let tenants = w.open();
    let id = tenants.create(Actor::Cli, "acme", None).expect("made");
    store_one(&tenants, id);
    drop(tenants);
    let tenants = w.open();
    w.backend.fail_unwraps(&[Some(Fail::Memory)]);
    assert!(tenants.store(id).is_err(), "the memory error refuses");
    assert_eq!(read_one(&tenants, id), vcon(UUID, "kept").1, "then reads");
}

// Backup.

/// The registry in `dir` opened over the backend as a process started
/// there opens it: the root is read from that directory's registry.key.
fn opened_at(w: &World, dir: &Path) -> Tenants {
    let root = std::fs::read(dir.join(ROOT_FILE)).expect("its registry.key");
    let wrap = BackendWrap::open(w.backend.restarted(), &root).expect("the root opens");
    Tenants::opened(
        dir,
        Box::new(wrap),
        w.fs.clone(),
        w.clock.clone(),
        true,
        ObjectPlace::Local,
        &Catalogs::Local,
    )
    .expect("the registry opens")
}

/// The one file that holds the wrapped root goes with server.sqlite: a
/// backup without it can never be opened, whoever has the service's key.
#[test]
fn a_backup_holds_the_root_and_opens_with_the_backend_alone() {
    let w = World::new();
    let tenants = w.open();
    let id = tenants.create(Actor::Cli, "acme", None).expect("made");
    store_one(&tenants, id);
    let to = w.data.path().join("backup");
    let done = tenants.backup(Actor::Cli, &to).expect("backs up");
    assert_eq!(
        done.key,
        OpensWith::Backend {
            key: WrapRef::new(BackendKind::Pkcs11, "vcon-1").expect("a reference"),
            versions: Vec::new(),
        },
        "the backup names the key it needs"
    );
    assert_eq!(
        std::fs::read(to.join(ROOT_FILE)).ok(),
        Some(w.root.clone()),
        "registry.key is in the backup, byte for byte"
    );
    let copy = opened_at(&w, &to);
    assert_eq!(
        read_one(&copy, id),
        vcon(UUID, "kept").1,
        "the vCon reads back from the backup"
    );
}

#[test]
fn a_backups_root_file_is_the_accounts_alone() {
    use std::os::unix::fs::PermissionsExt as _;
    let w = World::new();
    let to = w.data.path().join("backup");
    w.open().backup(Actor::Cli, &to).expect("backs up");
    let mode = std::fs::metadata(to.join(ROOT_FILE))
        .expect("registry.key")
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o600, "as the one in the data directory");
}

/// The root in the copy is the one server.sqlite was read under, whatever
/// the file in the data directory has become since.
#[test]
fn a_backup_holds_the_root_its_registry_was_opened_with() {
    let w = World::new();
    let tenants = w.open();
    tenants.create(Actor::Cli, "acme", None).expect("made");
    let (_, other) = BackendWrap::create(w.backend.clone()).expect("another root");
    w.write_root(&other);
    let to = w.data.path().join("backup");
    tenants.backup(Actor::Cli, &to).expect("backs up");
    assert_eq!(
        opened_at(&w, &to).ids().expect("lists").len(),
        1,
        "the copy opens"
    );
}

/// `backup` over a backend that fails its next unwraps as `fails` says is
/// refused with `says`, leaves nothing, and is recorded as failed.
fn refused_backup(fails: &[Option<Fail>], says: &str) {
    let w = World::new();
    let tenants = w.open();
    let id = tenants.create(Actor::Cli, "acme", None).expect("made");
    // Its Store is open, so the copy's check asks the backend first.
    store_one(&tenants, id);
    let to = w.data.path().join("backup");
    w.backend.fail_unwraps(fails);
    let refused = tenants.backup(Actor::Cli, &to);
    assert!(
        matches!(&refused, Err(BackupError::DoesNotOpen(why)) if why.starts_with(says)),
        "{says}: {refused:?}"
    );
    assert!(
        crate::fs::Fs::list(&*w.fs, &to).is_err(),
        "no backup is left"
    );
    let recorded = tenants.admin_records();
    let last = recorded.last().expect("a record");
    assert_eq!(
        (&last["action"], &last["status"]),
        (&serde_json::json!("backup"), &serde_json::json!(500)),
        "the failure is recorded"
    );
}

#[test]
fn a_backup_whose_root_does_not_open_is_refused() {
    refused_backup(&[Some(Fail::Damaged)], "registry.key: ");
}

#[test]
fn a_backup_with_a_tenant_that_does_not_open_is_refused() {
    refused_backup(&[None, Some(Fail::Damaged)], "the catalog of tenant ");
}

/// What a backup under a key backend shows to whoever holds it alone: no
/// root key, no tenant key and no catalog key, in no file.
#[test]
fn a_backup_holds_no_key_in_clear() {
    let w = World::new();
    let tenants = Tenants::opened(
        w.data.path(),
        Box::new(BackendWrap::open(w.backend.clone(), &w.root).expect("the root opens")),
        // Every file on disk, to be read as whoever holds the copy reads it.
        Arc::new(crate::fs::OsFs),
        w.clock.clone(),
        false,
        ObjectPlace::Local,
        &Catalogs::Local,
    )
    .expect("opens");
    let id = tenants.create(Actor::Cli, "acme", None).expect("made");
    store_one(&tenants, id);
    let to = w.data.path().join("backup");
    tenants.backup(Actor::Cli, &to).expect("backs up");
    let row = w.row(&tenants, id);
    let tenant = tenants
        .wrap
        .unwrap(id, &row.wrapped, row.kek.as_ref())
        .expect("the tenant key");
    let root = tenants.wrap.root();
    for (what, key) in [
        ("the root key", root),
        ("the tenant key", &tenant),
        (
            "the registry's catalog key",
            &envelope::catalog_key(root).expect("key"),
        ),
        (
            "the tenant's catalog key",
            &envelope::catalog_key(&tenant).expect("key"),
        ),
    ] {
        assert_eq!(
            super::backup::copies::holding(&to, key),
            Vec::<PathBuf>::new(),
            "{what} is in no file of the backup"
        );
    }
    std::fs::write(to.join("planted"), root.sqlcipher_raw().as_bytes()).expect("planted");
    assert_eq!(
        super::backup::copies::holding(&to, root),
        [PathBuf::from("planted")],
        "a key in clear would be found"
    );
}

#[test]
fn a_registry_key_other_users_may_read_is_refused() {
    use std::os::unix::fs::PermissionsExt as _;
    let w = World::new();
    let path = w.data.path().join(ROOT_FILE);
    for mode in [0o644, 0o660] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
        let refused = super::read_root(w.data.path(), ROOT_FILE).expect_err("refused");
        let said = super::with_causes(&refused);
        assert!(
            said.contains(&format!("(mode {mode:04o})")) && said.contains("chmod 600"),
            "the mode and the way out are named: {said}"
        );
    }
}
