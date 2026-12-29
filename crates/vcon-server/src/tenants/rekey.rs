// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A tenant key's rotation: a new tenant key replaces the old one, every
//! data key is rewrapped under it, and the tenant's catalog is re-encrypted
//! under its catalog key, so the old key opens nothing that is kept. A run
//! stopped at any step is finished by running it again.

use std::path::Path;

use time::OffsetDateTime;

use super::{TenantError, Tenants, commit, io};
use crate::audit::{Action, Actor, Entry};
use crate::backend::Under;
use crate::clock::nanos;
use crate::envelope::{self, Key, WrapLimit};
use crate::ids::TenantId;
use crate::key_wrap::{FileWrap, KeyWrap};
use crate::store::StoreError;
use crate::store::pending::Writers;

/// How many data keys one catalog transaction rewraps.
pub(super) const REKEY_BATCH: usize = 1000;

/// The steps a rotation may be stopped after, for tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RekeyStep {
    /// The new key is committed as pending.
    Pending,
    /// One batch of data keys is rewrapped.
    Batch,
    /// Every data key is rewrapped.
    Rewrapped,
    /// The catalog is re-encrypted.
    Reencrypted,
}

/// The steps a master rotation may be stopped after, for tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MasterStep {
    /// server.sqlite is copied under the new master key's catalog key.
    Copied,
    /// Every tenant key in the copy is rewrapped.
    Rewrapped,
    /// The copy has replaced server.sqlite.
    Renamed,
}

/// Rotates the master key of the data directory `dir`: server.sqlite is
/// copied under `new`'s catalog key, every tenant key in the copy, pending
/// ones too, is rewrapped from `old` to `new`, and the copy is synced and
/// renamed over server.sqlite, so until the rename the old file is
/// untouched. A run stopped before the rename starts again; one stopped
/// after it finds server.sqlite under `new` and has nothing left to do.
/// Only the command line does this, with the server stopped.
pub fn rekey_master(
    dir: &Path,
    old: &Key,
    new: &Key,
    now: OffsetDateTime,
) -> Result<(), TenantError> {
    rekey_master_stopping(dir, old, new, now, None)
}

pub(crate) fn rekey_master_stopping(
    dir: &Path,
    old: &Key,
    new: &Key,
    now: OffsetDateTime,
    stop: Option<MasterStep>,
) -> Result<(), TenantError> {
    rekey_root_stopping(
        dir,
        &FileWrap::borrowing(old),
        &FileWrap::borrowing(new),
        None,
        now,
        stop,
    )
    .map(|_| ())
}

/// What a move of the registry root did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Moved {
    /// server.sqlite moved, with this many tenants.
    Tenants(u64),
    /// A run before had moved server.sqlite already; at most the root
    /// file was left to put in place.
    Already,
}

/// Moves the registry root of the data directory `dir` from the backend
/// `from` to the backend `to`, as [`rekey_master`] rotates a master key:
/// server.sqlite is copied under `to`'s catalog key, every tenant key in
/// the copy, pending ones too, is unwrapped by `from` and wrapped by `to`,
/// and the copy replaces server.sqlite. `to_root` is the `key-wrap` blob
/// of `to`'s root when a key backend wraps it: it is written as
/// registry.key.next before the copy and renamed over registry.key after
/// it. With None, `to` is the master key file and registry.key is removed
/// after the copy. A run stopped at any step is finished by running it
/// again with the same `to` (a run stopped after the copy replaced
/// server.sqlite opens `to` from registry.key.next). Only the command
/// line does this, with the server stopped.
pub(crate) fn rekey_root(
    dir: &Path,
    from: &dyn KeyWrap,
    to: &dyn KeyWrap,
    to_root: Option<&[u8]>,
    now: OffsetDateTime,
) -> Result<Moved, TenantError> {
    rekey_root_stopping(dir, from, to, to_root, now, None)
}

pub(crate) fn rekey_root_stopping(
    dir: &Path,
    from: &dyn KeyWrap,
    to: &dyn KeyWrap,
    to_root: Option<&[u8]>,
    now: OffsetDateTime,
    stop: Option<MasterStep>,
) -> Result<Moved, TenantError> {
    crate::backend::local::rekey_root(dir, from, to, to_root, now, stop)
}

impl Tenants {
    /// Rotates the tenant's key. Only the command line does this, with the
    /// server stopped.
    pub fn rekey_tenant(&self, who: Actor, id: TenantId) -> Result<(), TenantError> {
        self.rekey_in_batches(who, id, REKEY_BATCH)
    }

    pub(super) fn rekey_in_batches(
        &self,
        who: Actor,
        id: TenantId,
        batch: usize,
    ) -> Result<(), TenantError> {
        let entry = |status| Entry {
            actor: who,
            action: Action::RekeyTenant,
            target: Some(id.to_string()),
            version: None,
            status,
        };

        // An older copy of the catalog names older data keys: its rotation
        // would leave the newest copy, put back later, under a key that is
        // gone. Refused before a key is pending, which would stop a start.
        if self.is_rolled_back(id)? {
            self.record_alone(&entry(503))?;
            return Err(TenantError::RolledBack);
        }

        // 1. The new key, committed as pending before anything uses it, so a
        // stopped run's data keys are never wrapped under a key that is lost.
        let (old, new) = {
            let mut tx = self.registry.immediate()?;
            let Some(row) = tx.tenant(id)? else {
                self.record(&mut tx, &entry(404))?;
                commit(tx)?;
                return Err(TenantError::NotFound);
            };
            let old = self
                .wrap
                .unwrap(id, &row.wrapped, row.kek.as_ref())
                .map_err(io)?;
            let new = match row.pending {
                Some(pending) => self
                    .wrap
                    .unwrap(id, &pending, row.pending_kek.as_ref())
                    .map_err(io)?,
                None => {
                    let master_id = self.wrap.key_id();
                    let wraps = tx.master_wraps(master_id)?;
                    if envelope::wrap_limit(wraps) == WrapLimit::Refuse {
                        self.record(&mut tx, &entry(503))?;
                        commit(tx)?;
                        return Err(TenantError::LimitReached);
                    }
                    tx.add_master_wrap(master_id, nanos(self.clock.now()))?;
                    envelope::warn_on_crossing(
                        envelope::WrapKey::Master,
                        master_id,
                        wraps,
                        wraps + 1,
                    );
                    let new = Key::generate().map_err(io)?;
                    // A wrap that fails drops the transaction, and with it
                    // the count above: nothing is pending, nothing counted.
                    let pending = self.wrap.wrap(id, &new).map_err(io)?;
                    tx.set_pending(id, &pending.key, pending.kek.as_ref())?;
                    new
                }
            };
            commit(tx)?;
            (old, new)
        };
        self.stop_after(RekeyStep::Pending)?;

        // No Store handle may outlive the old key; the next use of the
        // tenant opens it afresh under whichever key is current.
        drop(self.drain(id)?);
        let new_id = new.id();
        let moved = self.move_catalog(id, old, new, batch);
        self.stores().remove(&id);
        moved?;

        // 4. The new key becomes current and the old one goes, in one
        // transaction with its record.
        {
            let mut tx = self.registry.immediate()?;
            // A database writes its own reading as the new key's start.
            tx.promote_pending(id, new_id, nanos(self.clock.now()))?;
            self.record(&mut tx, &entry(200))?;
            commit(tx)?;
        }
        self.copy_to_tenant(id, &entry(200))
    }

    /// 2 and 3: every data key rewrapped from `old` to `new`, then the
    /// catalog re-encrypted under `new`'s catalog key. A catalog already under it
    /// was moved by a run that stopped after. A version still under `old` is
    /// rewrapped now, before `old` goes.
    fn move_catalog(
        &self,
        id: TenantId,
        old: Key,
        new: Key,
        batch: usize,
    ) -> Result<(), TenantError> {
        let old_catalog = envelope::catalog_key(&old).map_err(io)?;
        let new_catalog = envelope::catalog_key(&new).map_err(io)?;
        // Without recovery: a rotation needs none, and the catalog may be
        // one put back from an older copy.
        let open = |key| {
            self.space
                .open_unrecovered(id, key, Some(Writers::None), self.clock.clone())
                .map_err(io)
        };
        if self.space.catalog_under(id, &old_catalog, &new_catalog)? == Under::New {
            let (old_id, new_id) = (old.id(), new.id());
            let store = open(new)?;
            let finished = self.rewrap_all(|| store.rewrap_from(&old, batch));
            let left = store.rows_under_other_keys().map_err(io)?;
            if left > 0 && finished != Err(TenantError::LimitReached) {
                // One under a key that is neither, or one whose row does not
                // open under the new key.
                tracing::error!(
                    "tenant {id}: {left} versions are not under the new key {new_id}, and cannot \
                     be put under it: the rotation that an earlier release began does not end, \
                     and the old key {old_id} is kept"
                );
                return finished.and(Err(TenantError::Io));
            }
            return finished;
        }
        let store = open(old)?;
        self.rewrap_all(|| store.rewrap(&new, batch))?;
        drop(store);
        self.stop_after(RekeyStep::Rewrapped)?;
        self.space
            .reseal(id, &old_catalog, &new_catalog, new.id())?;
        self.stop_after(RekeyStep::Reencrypted)
    }

    /// Calls `rewrap` for one batch after the other, until none is left.
    fn rewrap_all(
        &self,
        rewrap: impl Fn() -> Result<usize, StoreError>,
    ) -> Result<(), TenantError> {
        loop {
            let done = rewrap().map_err(|e| match e {
                StoreError::LimitReached => TenantError::LimitReached,
                other => io(other),
            })?;
            if done == 0 {
                return Ok(());
            }
            self.stop_after(RekeyStep::Batch)?;
        }
    }

    /// In tests, fails the rotation after `step` when a test asked for it.
    fn stop_after(&self, step: RekeyStep) -> Result<(), TenantError> {
        #[cfg(test)]
        {
            let mut stop = self.hooks.rekey_stop.lock().expect("hook");
            if *stop == Some(step) {
                *stop = None;
                return Err(TenantError::Io);
            }
        }
        let _ = step;
        Ok(())
    }
}

#[cfg(test)]
mod rekey_tests {
    use uuid::Uuid;

    use super::super::tests::{Fixture, fixture};
    use super::*;
    use crate::backend::conformance::parties_vcon;
    use crate::catalog::{self, CatalogError};
    use crate::envelope::{self, Context, Key};
    use crate::ids::VersionId;
    use crate::store::testing::vcon;
    use crate::store::{Caller, Created};

    /// A version row as stored: version, uuid, wrapping key id, wrapped key.
    type RawVersion = (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>);

    const CALLER: Caller = Caller {
        key: crate::ids::KeyId([7; 8]),
    };

    /// A tenant with five vCons, one of them deleted, so a hidden version
    /// is kept too.
    fn tenant_with_vcons(f: &Fixture) -> (TenantId, Vec<Uuid>) {
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let store = f.tenants.store(id).expect("store");
        let mut uuids = Vec::new();
        for n in 0..5 {
            let (found, body) = vcon(&format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc4{n}"), "kept");
            assert!(matches!(
                store.create(&CALLER, &found, &body),
                Ok(Created::New(_))
            ));
            uuids.push(found.uuid);
        }
        store
            .delete(&CALLER, uuids[4], crate::retention::Retention::Years(7))
            .expect("deleted");
        (id, uuids)
    }

    /// Every row of the tenant's catalog opens under the current key, and
    /// nothing kept opens under `old`.
    fn all_under_the_new_key_only(f: &Fixture, id: TenantId, uuids: &[Uuid], old: &Key) {
        let store = f.tenants.store(id).expect("store");
        // The message names a vCon by its place: a uuid is not written out
        // (scripts/check_style.py, uuid-in-message).
        for (at, uuid) in uuids[..4].iter().enumerate() {
            assert!(store.get(&CALLER, *uuid).is_ok(), "vCon {at} reads");
        }
        assert!(
            store.legal_get(&CALLER, uuids[4], None).is_ok(),
            "the deleted vCon's kept version reads"
        );
        let path = f.tenants_dir().join(id.to_string()).join("catalog.sqlite");
        let old_catalog = envelope::catalog_key(old).expect("catalog key");
        assert!(matches!(
            catalog::open(&path, &old_catalog, ""),
            Err(CatalogError::WrongKey)
        ));
        let new = f.tenant_key(id);
        assert_ne!(new.id(), old.id());
        let conn = catalog::open(&path, &envelope::catalog_key(&new).expect("key"), "")
            .expect("opens under the new key");
        let rows: Vec<RawVersion> = conn
            .prepare("SELECT version, uuid, tenant_key_id, wrapped_key FROM version")
            .expect("prepare")
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows");
        assert_eq!(rows.len(), 5);
        for (version, uuid, key_id, wrapped) in rows {
            let ctx = Context::Version {
                tenant: id,
                uuid: Uuid::from_slice(&uuid).expect("uuid"),
                version: VersionId(version.try_into().expect("16 bytes")),
            };
            assert_eq!(key_id, new.id().bytes().to_vec());
            assert!(envelope::unwrap(&new, &ctx, &wrapped).is_ok());
            assert!(envelope::unwrap(old, &ctx, &wrapped).is_err());
        }
        let pending: Option<Vec<u8>> = f
            .conn()
            .query_row(
                "SELECT pending_wrapped_tenant_key FROM tenant WHERE id = ?1",
                [id.0],
                |r| r.get(0),
            )
            .expect("row");
        assert_eq!(pending, None, "no key is left pending");
    }

    #[test]
    fn a_rekey_moves_everything_kept_to_a_new_key_and_records_it() {
        let f = fixture();
        let (id, uuids) = tenant_with_vcons(&f);
        let old = f.tenant_key(id);
        let since_before: i64 = f
            .conn()
            .query_row("SELECT key_since FROM tenant WHERE id = ?1", [id.0], |r| {
                r.get(0)
            })
            .expect("row");
        f.clock.set(time::macros::datetime!(2026-10-23 13:00 UTC));
        f.tenants.rekey_tenant(Actor::Cli, id).expect("rekeyed");
        all_under_the_new_key_only(&f, id, &uuids, &old);
        let since_after: i64 = f
            .conn()
            .query_row("SELECT key_since FROM tenant WHERE id = ?1", [id.0], |r| {
                r.get(0)
            })
            .expect("row");
        assert!(
            since_after > since_before,
            "key_since moves to the rotation"
        );
        assert_eq!(
            since_after,
            crate::clock::nanos(time::macros::datetime!(2026-10-23 13:00 UTC)),
            "key_since is the rotation's own time"
        );
        let records = f.admin_records("rekey_tenant");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["status"], 200);
        assert_eq!(records[0]["target"], id.to_string().as_str());
        let own = crate::audit::testing::exported(&f.store(id).conn_for_test(), None);
        let copies: Vec<_> = own
            .iter()
            .filter(|r| r["action"] == "rekey_tenant")
            .collect();
        assert_eq!(copies.len(), 1, "the tenant's log keeps one copy");
        assert_eq!(copies[0]["status"], 200, "the copy records the success");
        assert_eq!(
            copies[0]["target"],
            id.to_string().as_str(),
            "the copy names the tenant"
        );
        assert_eq!(f.master_wraps(), 2, "the new tenant key's wrap is counted");
    }

    /// An erasure holds its tenant's Store from its first step to its last,
    /// and a rotation waits for whoever holds it: the new version is never
    /// stored under a key that is gone.
    #[test]
    fn a_rekey_waits_for_an_erasure_between_its_steps() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let old = f.tenant_key(id).id();
        let store = f.tenants.store(id).expect("store");
        let (found, body) = parties_vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc46", "kept");
        let Ok(Created::New(first)) = store.create(&CALLER, &found, &body) else {
            panic!("a new vCon")
        };
        let (by, request) = (Actor::Key(CALLER.key), crate::erasure::Request::default());
        let read = store
            .to_erase(by, found.uuid, first, request, &|_| true)
            .expect("reads");
        let rewritten = store.rewrite(read, None, 1 << 20);

        std::thread::scope(|s| {
            let (done, ended) = std::sync::mpsc::channel();
            let tenants = &f.tenants;
            s.spawn(move || {
                done.send(tenants.rekey_tenant(Actor::Cli, id))
                    .expect("the test listens");
            });
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while tenants.store(id).is_ok() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the rotation closes the tenant"
                );
                std::thread::yield_now();
            }
            assert!(
                ended
                    .recv_timeout(std::time::Duration::from_millis(100))
                    .is_err(),
                "it waits for the erasure"
            );
            store.write_erasure(rewritten).expect("the erasure ends");
            drop(store);
            ended
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("the rotation ends once the erasure has")
                .expect("rotated");
        });

        assert_ne!(f.tenant_key(id).id(), old, "the tenant has a new key");
        let store = f.tenants.store(id).expect("store");
        let read = store.get(&CALLER, found.uuid).expect("reads");
        let now: serde_json::Value = serde_json::from_slice(&read.body).expect("JSON");
        assert_eq!(
            now["parties"][0],
            serde_json::json!({}),
            "the party is erased"
        );
        assert_eq!(now["parties"][1]["name"], "Bob", "and the other is not");
        assert_eq!(
            store.rows_under_other_keys(),
            Ok(0),
            "nothing is left under the old key"
        );
    }

    #[test]
    fn a_rekey_stopped_at_any_step_is_finished_by_running_it_again() {
        for step in [
            RekeyStep::Pending,
            RekeyStep::Batch,
            RekeyStep::Rewrapped,
            RekeyStep::Reencrypted,
        ] {
            let f = fixture();
            let (id, uuids) = tenant_with_vcons(&f);
            let old = f.tenant_key(id);
            *f.tenants.hooks.rekey_stop.lock().expect("hook") = Some(step);
            assert_eq!(
                f.tenants.rekey_in_batches(Actor::Cli, id, 2),
                Err(TenantError::Io),
                "{step:?}"
            );
            f.tenants
                .rekey_in_batches(Actor::Cli, id, 2)
                .unwrap_or_else(|e| panic!("{step:?}: {e:?}"));
            all_under_the_new_key_only(&f, id, &uuids, &old);
            assert_eq!(f.master_wraps(), 2, "{step:?}: one new key, made once");
        }
    }

    /// The catalog is under the new key, with a version that only the old one
    /// opens.
    #[test]
    fn a_rekey_begun_by_an_older_release_takes_what_is_left_under_the_old_key() {
        let f = fixture();
        let (id, uuids) = tenant_with_vcons(&f);
        let old = f.tenant_key(id);
        *f.tenants.hooks.rekey_stop.lock().expect("hook") = Some(RekeyStep::Reencrypted);
        f.tenants
            .rekey_tenant(Actor::Cli, id)
            .expect_err("stopped once the catalog is under the new key");
        let pending: Vec<u8> = f
            .conn()
            .query_row(
                "SELECT pending_wrapped_tenant_key FROM tenant WHERE id = ?1",
                [id.0],
                |r| r.get(0),
            )
            .expect("a pending key");
        let new = f.tenants.wrap.unwrap(id, &pending, None).expect("unwraps");
        let path = f.tenants_dir().join(id.to_string()).join("catalog.sqlite");
        let conn = catalog::open(&path, &envelope::catalog_key(&new).expect("key"), "")
            .expect("under the new key");
        for uuid in &uuids[..2] {
            let (version, wrapped): ([u8; 16], Vec<u8>) = conn
                .query_row(
                    "SELECT version, wrapped_key FROM version WHERE uuid = ?1",
                    [uuid.as_bytes()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .expect("its version");
            let ctx = Context::Version {
                tenant: id,
                uuid: *uuid,
                version: VersionId(version),
            };
            let back = envelope::rewrap(&new, &old, &ctx, &wrapped).expect("rewrapped");
            conn.execute(
                "UPDATE version SET tenant_key_id = ?1, wrapped_key = ?2 WHERE version = ?3",
                (old.id().bytes(), back, version),
            )
            .expect("under the old key");
        }
        drop(conn);

        f.tenants
            .rekey_in_batches(Actor::Cli, id, 1)
            .expect("finished");

        all_under_the_new_key_only(&f, id, &uuids, &old);
    }

    mod master {
        use std::path::{Path, PathBuf};
        use std::sync::Arc;

        use super::*;
        use crate::clock::ManualClock;
        use crate::fs::OsFs;

        const NOW: OffsetDateTime = time::macros::datetime!(2026-10-25 12:00 UTC);

        struct Dir {
            dir: tempfile::TempDir,
        }

        impl Dir {
            fn data(&self) -> &Path {
                self.dir.path()
            }
            fn key_file(&self, name: &str) -> PathBuf {
                self.dir.path().join(name)
            }
            /// A master key, loaded afresh from its file each time.
            fn key(&self, name: &str) -> Key {
                Key::load_master(&self.key_file(name)).expect("a key file")
            }
            fn open(&self, name: &str) -> Result<Tenants, crate::tenants::RegistryError> {
                Tenants::open(
                    self.data(),
                    self.key(name),
                    Arc::new(OsFs),
                    Arc::new(ManualClock::at(NOW)),
                )
            }
            fn server_file(&self) -> Vec<u8> {
                std::fs::read(self.data().join("server.sqlite")).expect("server.sqlite")
            }
        }

        /// Two tenants with a vCon each, one of them with a tenant rotation
        /// stopped after its catalog was re-encrypted under the pending
        /// key, under master key "old". That tenant is readable only through
        /// its pending key, so a master rotation must carry it.
        fn setup() -> (Dir, Vec<(TenantId, Uuid)>, TenantId) {
            let d = Dir {
                dir: tempfile::tempdir().expect("temp dir"),
            };
            std::fs::write(d.key_file("old"), [0x31; 32]).expect("old key");
            std::fs::set_permissions(
                d.key_file("old"),
                <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
            )
            .expect("chmod 0600");
            std::fs::write(d.key_file("new"), [0x32; 32]).expect("new key");
            std::fs::set_permissions(
                d.key_file("new"),
                <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
            )
            .expect("chmod 0600");
            let tenants = d.open("old").expect("opens");
            let mut made = Vec::new();
            for (n, name) in ["acme", "beta"].into_iter().enumerate() {
                let id = tenants.create(Actor::Cli, name, None).expect("made");
                let (found, body) = vcon(&format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc4{n}"), name);
                tenants
                    .store(id)
                    .expect("store")
                    .create(&CALLER, &found, &body)
                    .expect("stored");
                made.push((id, found.uuid));
            }
            let pending = made[1].0;
            *tenants.hooks.rekey_stop.lock().expect("hook") = Some(RekeyStep::Reencrypted);
            assert_eq!(
                tenants.rekey_tenant(Actor::Cli, pending),
                Err(TenantError::Io)
            );
            drop(tenants);
            (d, made, pending)
        }

        /// Everything opens under "new", and "old" opens nothing.
        fn rotated(d: &Dir, made: &[(TenantId, Uuid)], pending: TenantId) {
            assert!(
                matches!(d.open("old"), Err(crate::tenants::RegistryError::WrongKey)),
                "after the rotation, server.sqlite is under the new master key only"
            );
            let tenants = d.open("new").expect("opens under the new master key");
            // The stopped tenant rotation finishes under the new master key.
            tenants
                .rekey_tenant(Actor::Cli, pending)
                .expect("the pending tenant key unwraps under the new master");
            for (id, uuid) in made {
                let store = tenants.store(*id).expect("store");
                assert!(store.get(&CALLER, *uuid).is_ok(), "{id} reads");
            }
            let records = tenants.admin_records();
            let rotations: Vec<_> = records
                .iter()
                .filter(|r| r["action"] == "rekey_master")
                .collect();
            assert_eq!(rotations.len(), 1);
            assert_eq!(rotations[0]["status"], 200);
            assert_eq!(rotations[0]["actor"], "cli");
            let uses: Vec<(Vec<u8>, i64)> = tenants
                .conn_for_test()
                .prepare("SELECT master_key_id, wraps FROM master_key_use")
                .expect("prepare")
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .expect("query")
                .collect::<Result<_, _>>()
                .expect("rows");
            assert_eq!(
                uses,
                [(d.key("new").id().bytes().to_vec(), 3)],
                "two tenant keys and one pending one, wrapped under the new key only"
            );
        }

        #[test]
        fn a_master_rotation_moves_every_tenant_key_to_the_new_master() {
            let (d, made, pending) = setup();
            rekey_master(d.data(), &d.key("old"), &d.key("new"), NOW).expect("rotated");
            rotated(&d, &made, pending);
        }

        #[test]
        fn stopped_before_the_rename_the_old_file_is_untouched_and_a_rerun_finishes() {
            for step in [MasterStep::Copied, MasterStep::Rewrapped] {
                let (d, made, pending) = setup();
                let before = d.server_file();
                assert_eq!(
                    rekey_master_stopping(d.data(), &d.key("old"), &d.key("new"), NOW, Some(step)),
                    Err(TenantError::Io),
                    "{step:?}"
                );
                assert_eq!(
                    d.server_file(),
                    before,
                    "{step:?}: the old file is untouched"
                );
                assert!(d.open("old").is_ok(), "{step:?}: still under the old key");
                rekey_master(d.data(), &d.key("old"), &d.key("new"), NOW).expect("rotated");
                rotated(&d, &made, pending);
            }
        }

        #[test]
        fn stopped_after_the_rename_a_rerun_has_nothing_left_to_do() {
            let (d, made, pending) = setup();
            assert_eq!(
                rekey_master_stopping(
                    d.data(),
                    &d.key("old"),
                    &d.key("new"),
                    NOW,
                    Some(MasterStep::Renamed)
                ),
                Err(TenantError::Io)
            );
            let after = d.server_file();
            rekey_master(d.data(), &d.key("old"), &d.key("new"), NOW).expect("done already");
            assert_eq!(d.server_file(), after, "nothing is rewritten");
            rotated(&d, &made, pending);
        }

        #[test]
        fn a_key_that_opens_neither_way_is_refused() {
            let (d, _, _) = setup();
            std::fs::write(d.key_file("other"), [0x33; 32]).expect("other key");
            std::fs::set_permissions(
                d.key_file("other"),
                <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
            )
            .expect("chmod 0600");
            let before = d.server_file();
            assert_eq!(
                rekey_master(d.data(), &d.key("other"), &d.key("new"), NOW),
                Err(TenantError::WrongKey)
            );
            assert_eq!(d.server_file(), before);
        }
    }

    #[test]
    fn an_unknown_tenant_is_refused_and_recorded() {
        let f = fixture();
        let unknown = TenantId::generate();
        assert_eq!(
            f.tenants.rekey_tenant(Actor::Cli, unknown),
            Err(TenantError::NotFound)
        );
        assert_eq!(f.admin_records("rekey_tenant")[0]["status"], 404);
    }

    /// The rotation whose new tenant key is the master key's 2^31st wrap
    /// logs the master key's warning, and the rotation is made.
    #[test]
    fn a_rekey_that_crosses_half_the_master_keys_limit_warns() {
        let f = fixture();
        let (id, _) = tenant_with_vcons(&f);
        f.conn()
            .execute("UPDATE master_key_use SET wraps = ?1", [(1_i64 << 31) - 1])
            .expect("one short of half");
        let (rotated, log) = crate::store::tests::logged(|| f.tenants.rekey_tenant(Actor::Cli, id));
        rotated.expect("rotated: the warning refuses nothing");
        assert_eq!(
            log.matches("a master key has made half the wraps it may make")
                .count(),
            1,
            "the crossing: {log}"
        );
        assert!(log.contains("rekey master"), "names the rotation: {log}");
    }

    #[test]
    fn a_master_key_at_its_wrap_limit_makes_no_new_tenant_key() {
        let f = fixture();
        let (id, _) = tenant_with_vcons(&f);
        f.conn()
            .execute("UPDATE master_key_use SET wraps = ?1", [1_i64 << 32])
            .expect("at the limit");
        assert_eq!(
            f.tenants.rekey_tenant(Actor::Cli, id),
            Err(TenantError::LimitReached)
        );
        assert_eq!(f.admin_records("rekey_tenant")[0]["status"], 503);
        let pending: Option<Vec<u8>> = f
            .conn()
            .query_row(
                "SELECT pending_wrapped_tenant_key FROM tenant WHERE id = ?1",
                [id.0],
                |r| r.get(0),
            )
            .expect("row");
        assert_eq!(pending, None);
        assert!(
            f.tenants.store(id).is_ok(),
            "the tenant is served as before"
        );
    }
}
