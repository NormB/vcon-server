// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A copy of the whole data directory, made while a server may be running:
//! server.sqlite with SQLite's online backup API, then each tenant it lists,
//! as `Store::backup_to` copies one, and registry.key when a key backend
//! wraps the root. The copy is opened before the backup is reported.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use super::{ROOT_FILE, RegistryError, TenantError, Tenants, read_root, with_causes};
use crate::audit::{Action, Actor, Entry};
use crate::backend::{Catalogs, ObjectPlace, Upgrade};
use crate::ids::{KeyId, TenantId};
use crate::key_wrap::blob::{Blob, WrapRef};
use crate::key_wrap::transit;
use crate::store::{self, TRIES};

/// What `backup` copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub tenants: u64,
    pub versions: u64,
    /// How many times server.sqlite was copied.
    pub tries: usize,
    /// The key without which the copy does not open.
    pub key: OpensWith,
}

/// The key a backup needs, which is never in it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpensWith {
    /// The master key file with this id.
    MasterKey(KeyId),
    /// The key backend's key that wrapped the root in the copy's
    /// registry.key and each tenant's key-encryption key.
    Backend {
        /// The backend and its key.
        key: WrapRef,
        /// The versions of that key the copy's wraps are under, where the
        /// backend numbers them: the copy opens while each still decrypts.
        versions: Vec<u64>,
    },
}

/// The files of a data directory that a backup leaves out on purpose. A
/// file the server makes there is copied or named here.
pub const LEFT_OUT: &[&str] = &[
    // The locks: a process holds them, not the data.
    "lock",
    "lock.commands",
    // What they hold is in the copy of server.sqlite.
    "server.sqlite-wal",
    "server.sqlite-shm",
    // A move of the root key stopped part way: the copy opens under the
    // root the registry is under now.
    "registry.key.next",
    "server.sqlite.rekey",
    "server.sqlite.rekey-wal",
    "server.sqlite.rekey-shm",
    // The claim on the bucket: the copy's objects are files, and a second
    // server with the claim would remove objects it does not know.
    "storage.claim",
    "storage.claim.tmp",
    "storage.claim.moving",
    "storage.claim.moving.tmp",
    "storage.claim.moved",
    // The catalogs a sealed backup is being made of, removed at its end.
    "backup-scratch",
    // The id of the running server, which its next start makes again.
    "instance.id",
];

/// The names in the data directory `data` that are neither in its backup
/// `to` nor in [`LEFT_OUT`], sorted: files the server did not make, such
/// as a token kept there, which the backup does not hold.
///
/// # Errors
///
/// Either directory cannot be read.
pub fn not_copied(data: &Path, to: &Path) -> io::Result<Vec<String>> {
    let copied = std::fs::read_dir(to)?
        .map(|entry| entry.map(|e| e.file_name()))
        .collect::<io::Result<BTreeSet<_>>>()?;
    let itself = to.canonicalize()?;
    let mut left = Vec::new();
    for entry in std::fs::read_dir(data)? {
        let entry = entry?;
        let name = entry.file_name();
        let known = copied.contains(&name)
            || LEFT_OUT.iter().any(|n| name == *n)
            // A backup written inside the data directory is not data.
            || entry.path().canonicalize().is_ok_and(|path| path == itself);
        if !known {
            left.push(name.to_string_lossy().into_owned());
        }
    }
    left.sort();
    Ok(left)
}

/// Why a backup was refused or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupError {
    /// Something is already at the backup's path.
    Exists,
    /// Tenants were removed, or versions purged, after each try's copy.
    KeptChanging,
    /// A file could not be read, written or synced, or a catalog could not
    /// be copied or read.
    Io,
    /// The admin log could not record the backup.
    AuditFailed,
    /// The catalogs are in PostgreSQL, which this command does not copy
    /// into a directory: the database's own backup tools do.
    NoFileBackup,
    /// The copy was made and does not open, and why; it was removed.
    DoesNotOpen(String),
}

/// What a refused backup of a PostgreSQL catalog says to do.
pub const NO_FILE_BACKUP: &str = "the catalogs are in PostgreSQL, which backup does not copy into \
                                  a directory: back up the catalog database with pg_dump or a \
                                  base backup with WAL archiving, and keep the bucket and the \
                                  master key file with it";

impl Tenants {
    /// Copies the data directory into `to`, which must not exist, and
    /// records the run in the admin log with its outcome.
    ///
    /// Each try copies server.sqlite in one step inside one read
    /// transaction, then each tenant that copy lists, as `Store::backup_to`
    /// copies one. A tenant the copy lists that is gone, or whose versions
    /// kept being purged, was removed meanwhile, and the next try copies
    /// server.sqlite again. Tenant directories the final copy does not
    /// list are removed. Tenants are copied one after another, each as it
    /// was at its own copy.
    ///
    /// Before it returns, the copy is opened as a server started on it
    /// would open it: its root, its registry and every tenant's catalog.
    pub fn backup(&self, who: Actor, to: &Path) -> Result<Backup, BackupError> {
        let done = self.copy_all(to);
        let status = match &done {
            Ok(_) => 200,
            Err(BackupError::Exists) => 409,
            Err(BackupError::KeptChanging) => 503,
            Err(BackupError::Io | BackupError::AuditFailed | BackupError::DoesNotOpen(_)) => 500,
            Err(BackupError::NoFileBackup) => 501,
        };
        self.record_alone(&Entry {
            actor: who,
            action: Action::Backup,
            target: None,
            version: None,
            status,
        })
        .map_err(|_| BackupError::AuditFailed)?;
        done
    }

    fn copy_all(&self, to: &Path) -> Result<Backup, BackupError> {
        match self.fs.list(to) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Ok(_) => return Err(BackupError::Exists),
            Err(e) if e.kind() == io::ErrorKind::NotADirectory => return Err(BackupError::Exists),
            Err(_) => return Err(BackupError::Io),
        }
        let copied = self.copy_into(to);
        if copied.is_err() {
            // Best effort: what was written goes, so no half-written backup
            // is left and the path is free for a later one. The failure
            // that stopped the copy is the one reported.
            let _ = self.fs.remove_dir_all(to);
        }
        copied
    }

    /// Copies the data directory into `to`, which does not exist yet.
    fn copy_into(&self, to: &Path) -> Result<Backup, BackupError> {
        let fail = |_| BackupError::Io;
        let tenants = to.join("tenants");
        self.fs.create_dir_all(&tenants).map_err(fail)?;
        // Only the service account may enter the copy, as with the data
        // directory, which is restored by copying this one with its modes.
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(to, std::fs::Permissions::from_mode(crate::fs::DIR_MODE))
                .map_err(fail)?;
        }
        'tries: for tries in 1..=TRIES {
            let listed = self.copy_registry(to)?;
            #[cfg(test)]
            if let Some(hook) = self.hooks.registry_copied.lock().expect("hook").as_mut() {
                hook(self);
            }
            let mut versions = 0;
            for id in &listed {
                let copied = match self.store(*id) {
                    Ok(store) => store.backup_to(&tenants.join(id.to_string())),
                    Err(TenantError::NotFound | TenantError::Closing) => continue 'tries,
                    Err(_) => return Err(BackupError::Io),
                };
                match copied {
                    Ok(copied) => versions += copied.versions,
                    // A tenant removed while it was copied: its files went
                    // with it, so no try of its own could finish.
                    Err(store::BackupError::KeptChanging) if !self.listed(*id)? => {
                        self.stores().remove(id);
                        continue 'tries;
                    }
                    Err(store::BackupError::KeptChanging) => return Err(BackupError::KeptChanging),
                    Err(store::BackupError::Io) => return Err(BackupError::Io),
                }
            }
            let names: BTreeSet<String> = listed.iter().map(ToString::to_string).collect();
            for name in self.fs.list(&tenants).map_err(fail)? {
                let name = name.into_string().unwrap_or_default();
                if !names.contains(&name) {
                    self.fs.remove_dir_all(&tenants.join(&name)).map_err(fail)?;
                }
            }
            let key = self.opens(to, &listed)?;
            self.fs.sync_dir(&tenants).map_err(fail)?;
            self.fs.sync_dir(to).map_err(fail)?;
            if let Some(parent) = to.parent() {
                self.fs.sync_dir(parent).map_err(fail)?;
            }
            return Ok(Backup {
                tenants: listed.len() as u64,
                versions,
                tries,
                key,
            });
        }
        Err(BackupError::KeptChanging)
    }

    /// Copies the registry into `to`, over what an earlier try left there,
    /// and answers the tenants the copy lists: server.sqlite and, when a
    /// key backend wraps the root, registry.key, synced. The two go
    /// together. The root is the blob this registry was opened with, not
    /// the file as it is now: the root server.sqlite was read under is the
    /// one the copy is under, whatever has become of the file.
    pub(super) fn copy_registry(&self, to: &Path) -> Result<Vec<TenantId>, BackupError> {
        for file in ["server.sqlite", "server.sqlite-wal", "server.sqlite-shm"] {
            remove_if_there(&to.join(file)).map_err(|_| BackupError::Io)?;
        }
        let listed = self
            .registry
            .backup_into(&to.join("server.sqlite"))
            .map_err(|e| match e {
                TenantError::NoFileBackup => BackupError::NoFileBackup,
                _ => BackupError::Io,
            })?;
        if let Some(blob) = self.wrap.root_blob() {
            crate::backend::local::write_root(to, blob).map_err(|_| BackupError::Io)?;
        }
        Ok(listed)
    }

    /// Opens the copy `to` as a server started on it would: the root from
    /// the copy's own registry.key, asked of the key backend again, then
    /// the registry under it, which must list `listed`, and each tenant's
    /// catalog under the key its row in the copy holds. One tenant is open
    /// at a time, so the keys in memory stay few. Answers the key that
    /// opened it.
    pub(super) fn opens(&self, to: &Path, listed: &[TenantId]) -> Result<OpensWith, BackupError> {
        let fails = |what: &str, why: &dyn std::error::Error| {
            BackupError::DoesNotOpen(format!("{what}: {}", with_causes(why)))
        };
        // Read as a start reads it, its mode and owner included.
        let blob = read_root(to, ROOT_FILE).map_err(|e| fails(ROOT_FILE, &e))?;
        match (self.wrap.root_blob(), blob) {
            (Some(_), Some(blob)) => self
                .wrap
                .check_root_blob(&blob)
                .map_err(|e| fails(ROOT_FILE, &e))?,
            (Some(_), None) => {
                return Err(BackupError::DoesNotOpen(format!("{ROOT_FILE}: not there")));
            }
            (None, None) => {}
            (None, Some(_)) => {
                return Err(BackupError::DoesNotOpen(format!(
                    "{ROOT_FILE}: there, though the master key file holds the root key"
                )));
            }
        }
        let copy = Tenants::opened_as(
            to,
            self.wrap.clone(),
            self.fs.clone(),
            self.clock.clone(),
            true,
            ObjectPlace::Local,
            &Catalogs::Local,
            Upgrade::Refuse,
        )
        .map_err(|e: RegistryError| fails("server.sqlite", &e))?;
        let ids = copy.ids().map_err(|_| BackupError::Io)?;
        if ids.len() != listed.len() || !listed.iter().all(|id| ids.contains(id)) {
            return Err(BackupError::DoesNotOpen(
                "server.sqlite does not list the tenants that were copied".to_owned(),
            ));
        }
        for id in ids {
            copy.open_store(id).map_err(|e| {
                let why = e.cause().unwrap_or_else(|| format!("{e:?}"));
                BackupError::DoesNotOpen(format!("the catalog of tenant {id}: {why}"))
            })?;
        }
        copy.opens_with()
    }

    /// The key the registry and its tenants' keys are under.
    fn opens_with(&self) -> Result<OpensWith, BackupError> {
        let Some(root) = self.wrap.root_blob() else {
            return Ok(OpensWith::MasterKey(self.wrap.key_id()));
        };
        let decoded = |blob: &[u8]| Blob::decode(blob).map_err(|_| BackupError::Io);
        let root = decoded(root)?;
        let mut versions = BTreeSet::new();
        versions.extend(transit::key_version(root.ciphertext()));
        let rows = self
            .registry
            .snapshot()
            .and_then(|mut tx| tx.tenants())
            .map_err(|_| BackupError::Io)?;
        for row in rows {
            for kek in [row.kek, row.pending_kek].into_iter().flatten() {
                versions.extend(transit::key_version(decoded(&kek.blob)?.ciphertext()));
            }
        }
        Ok(OpensWith::Backend {
            key: root.reference().clone(),
            versions: versions.into_iter().collect(),
        })
    }

    /// Whether server.sqlite, as it is now, lists the tenant.
    pub(super) fn listed(&self, id: TenantId) -> Result<bool, BackupError> {
        let mut tx = self.registry.snapshot().map_err(|_| BackupError::Io)?;
        Ok(tx.tenant(id).map_err(|_| BackupError::Io)?.is_some())
    }
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// What the tests of `backup` ask of a copy, with any backend.
#[cfg(test)]
pub(crate) mod copies {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use super::LEFT_OUT;
    use crate::envelope::Key;

    /// Every file under `dir`, by its path there.
    fn files(dir: &Path) -> Vec<PathBuf> {
        fn walk(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("reads the directory") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    walk(base, &path, out);
                } else {
                    out.push(path.strip_prefix(base).expect("under it").to_owned());
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out
    }

    /// The files of the data directory `data` that its backup `to` does
    /// not hold and [`LEFT_OUT`] does not name, by their paths. A
    /// catalog's `-wal` and `-shm` are in the copied catalog.
    pub(crate) fn forgotten(data: &Path, to: &Path) -> Vec<PathBuf> {
        let copied: BTreeSet<PathBuf> = files(to).into_iter().collect();
        files(data)
            .into_iter()
            .filter(|path| {
                let name = path.to_string_lossy();
                !copied.contains(path)
                    && !LEFT_OUT.contains(&&*name)
                    && !name.ends_with("/catalog.sqlite-wal")
                    && !name.ends_with("/catalog.sqlite-shm")
            })
            .collect()
    }

    /// The files under `dir` that hold `key` in clear: its bytes, or its
    /// hexadecimal or base64 text.
    pub(crate) fn holding(dir: &Path, key: &Key) -> Vec<PathBuf> {
        let literal = key.sqlcipher_raw();
        let hex = literal.trim_start_matches("x'").trim_end_matches('\'');
        let raw: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex"))
            .collect();
        assert_eq!(raw.len(), 32, "a whole key is looked for");
        let shapes = [
            raw,
            hex.as_bytes().to_vec(),
            hex.to_uppercase().into_bytes(),
            key.to_base64().trim_end_matches('=').as_bytes().to_vec(),
        ];
        files(dir)
            .into_iter()
            .filter(|path| {
                let bytes = std::fs::read(dir.join(path)).expect("reads the file");
                shapes
                    .iter()
                    .any(|shape| bytes.windows(shape.len()).any(|w| w == shape.as_slice()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::clock::Clock;
    use crate::fs::Fs;
    use crate::ids::TenantId;
    use crate::store::Caller;
    use crate::store::testing::vcon;
    use crate::tenants::Removal;
    use crate::tenants::tests::{Fixture, fixture};

    /// Two tenants, each holding a vCon.
    fn two(f: &Fixture) -> [TenantId; 2] {
        let caller = Caller {
            key: crate::envelope::Key::generate().expect("key").id(),
        };
        let ids = ["acme", "globex"]
            .map(|name| f.tenants.create(Actor::Cli, name, None).expect("creates"));
        for (n, id) in ids.iter().enumerate() {
            let (found, body) = vcon(&format!("01a07da8-c2bb-83e5-b9a2-27900000000{n}"), "held");
            f.tenants
                .store(*id)
                .expect("store")
                .create(&caller, &found, &body)
                .expect("create");
        }
        ids
    }

    /// The backup at `to` opened as a registry under the same master key.
    fn opened(f: &Fixture, to: &Path) -> Tenants {
        Tenants::open_beside(to, f.master_key(), f.fs.clone(), f.clock.clone())
            .expect("the backup opens under the master key")
    }

    /// Checks the backup `backup` holds `tenants` tenants, each whole with
    /// its one version, examined at the fixture's time.
    fn assert_whole(backup: &Tenants, tenants: usize, now: time::OffsetDateTime) {
        let found = backup
            .examine(crate::retention::Retention::Years(7), now)
            .expect("examines");
        assert_eq!(
            found.tenants.len(),
            tenants,
            "the backup holds every tenant the registry did"
        );
        for tenant in &found.tenants {
            let store = tenant
                .store
                .as_ref()
                .expect("each catalog opens under its key");
            assert!(
                store.damaged.is_empty(),
                "every copied version opens: {:?}",
                store.damaged
            );
            assert!(
                store.leftovers.is_empty(),
                "the copy holds no file its catalog does not name: {:?}",
                store.leftovers
            );
            assert_eq!(store.versions, 1, "each tenant stored one version");
        }
    }

    fn records(f: &Fixture, action: &str) -> Vec<serde_json::Value> {
        f.tenants
            .admin_records()
            .into_iter()
            .filter(|r| r["action"] == action)
            .collect()
    }

    /// The server never reads an encrypted vCon, and a backup copies the
    /// sealed object: the restored copy is the bytes that were sent.
    #[test]
    fn a_backup_holds_an_encrypted_vcon_byte_for_byte() {
        let f = fixture();
        let caller = Caller {
            key: crate::envelope::Key::generate().expect("key").id(),
        };
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("creates");
        let body = br#"{"unprotected": {"uuid": "01A07DA8C2BB83E5B9A2279000000000", "enc": "A256CBC-HS512"},
  "recipients": [{"header": {"alg": "RSA-OAEP"}, "encrypted_key": "aw"}],
  "iv": "aXY", "ciphertext": "Y3Q", "tag": "dGFn"}"#
            .to_vec();
        let found = vcon::read::inspect(
            &body,
            None,
            &vcon::read::Limits::new(1 << 20),
            &std::collections::BTreeSet::new(),
        )
        .expect("an encrypted vCon");
        assert_eq!(found.form, vcon::Form::Encrypted, "the encrypted form");
        f.tenants
            .store(id)
            .expect("store")
            .create(&caller, &found, &body)
            .expect("create");
        let to = f.dir.path().join("backup");
        let done = f.tenants.backup(Actor::Cli, &to).expect("backs up");
        assert_eq!(done.versions, 1, "the one version is copied");
        let backup = opened(&f, &to);
        let kept = backup
            .store(id)
            .expect("the tenant's store in the backup")
            .get(&caller, found.uuid)
            .expect("the vCon reads back from the backup");
        assert_eq!(kept.form, vcon::Form::Encrypted, "its form is kept");
        assert_eq!(
            kept.body, body,
            "the backup holds the bytes that were stored, uuid spelling included"
        );
    }

    #[test]
    fn a_backup_opens_whole_under_the_master_key_and_is_recorded() {
        let f = fixture();
        two(&f);
        let to = f.dir.path().join("backup");
        let done = f.tenants.backup(Actor::Cli, &to).expect("backs up");
        assert_eq!(
            done,
            Backup {
                tenants: 2,
                versions: 2,
                tries: 1,
                key: OpensWith::MasterKey(f.tenants.wrap.key_id()),
            }
        );
        let backup = opened(&f, &to);
        assert_whole(&backup, 2, f.clock.now());
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&to)
            .expect("the backup")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, 0o700,
            "only the service account may enter the backup: {mode:o}"
        );
        let names: Vec<String> = backup
            .list(Actor::Cli)
            .expect("lists")
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["acme", "globex"]);
        let recorded = records(&f, "backup");
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0]["status"], 200);
    }

    #[test]
    fn a_backup_survives_a_crash_once_it_returns() {
        let f = fixture();
        two(&f);
        let to = f.dir.path().join("backup");
        f.tenants.backup(Actor::Cli, &to).expect("backs up");
        f.fs.crash();
        assert_eq!(
            f.fs.list(&to.join("tenants"))
                .expect("the backup is there")
                .len(),
            2
        );
        assert_whole(&opened(&f, &to), 2, f.clock.now());
    }

    #[test]
    fn a_path_already_there_is_refused_and_recorded() {
        let f = fixture();
        two(&f);
        let to = f.dir.path().join("backup");
        f.fs.create_dir_all(&to).expect("dir");
        assert_eq!(f.tenants.backup(Actor::Cli, &to), Err(BackupError::Exists));
        assert!(
            f.fs.list(&to).expect("list").is_empty(),
            "nothing is written"
        );
        assert_eq!(records(&f, "backup")[0]["status"], 409);
    }

    #[test]
    fn a_tenant_removed_after_the_registry_is_copied_starts_the_backup_again() {
        let f = fixture();
        let [acme, _] = two(&f);
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        *f.tenants.hooks.registry_copied.lock().expect("hook") =
            Some(Box::new(move |tenants: &Tenants| {
                if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                    tenants
                        .remove(Actor::Cli, acme, Removal::Force)
                        .expect("removes");
                }
            }));
        let to = f.dir.path().join("backup");
        let done = f.tenants.backup(Actor::Cli, &to).expect("backs up");
        assert_eq!(
            done,
            Backup {
                tenants: 1,
                versions: 1,
                tries: 2,
                key: OpensWith::MasterKey(f.tenants.wrap.key_id()),
            }
        );
        assert_whole(&opened(&f, &to), 1, f.clock.now());
        let dirs = f.fs.list(&to.join("tenants")).expect("list");
        assert_eq!(
            dirs.len(),
            1,
            "no directory is left for the removed tenant: {dirs:?}"
        );
    }

    #[test]
    fn a_tenant_removed_while_its_data_is_copied_starts_the_backup_again() {
        let f = fixture();
        let [acme, _] = two(&f);
        // Another registry on the same directory, as the server would be,
        // removes the tenant while this one copies its files: after the
        // tenant's catalog is copied, before its object files are.
        let server =
            Tenants::open_beside(f.dir.path(), f.master_key(), f.fs.clone(), f.clock.clone())
                .expect("a second registry");
        let once = std::sync::Mutex::new(Some(server));
        f.tenants
            .store(acme)
            .expect("store")
            .on_backup_copied(Box::new(move |_: &crate::store::Store| {
                if let Some(server) = once.lock().expect("once").take() {
                    server
                        .remove(Actor::Cli, acme, Removal::Force)
                        .expect("removes");
                }
            }));
        let to = f.dir.path().join("backup");
        let done = f.tenants.backup(Actor::Cli, &to).expect("backs up");
        assert_eq!(
            done,
            Backup {
                tenants: 1,
                versions: 1,
                tries: 2,
                key: OpensWith::MasterKey(f.tenants.wrap.key_id()),
            },
            "the second try copies the one tenant left and its one version"
        );
        assert_whole(&opened(&f, &to), 1, f.clock.now());
        let dirs = f.fs.list(&to.join("tenants")).expect("list");
        assert_eq!(
            dirs.len(),
            1,
            "the removed tenant's partial copy is gone: {dirs:?}"
        );
    }

    #[test]
    fn a_registry_that_keeps_changing_fails_after_its_tries_and_is_recorded() {
        let f = fixture();
        let [acme, _] = two(&f);
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let listed = std::sync::Mutex::new(acme);
        *f.tenants.hooks.registry_copied.lock().expect("hook") =
            Some(Box::new(move |tenants: &Tenants| {
                // Each try: a tenant the copy lists is removed before its
                // data is copied, and a new one is made, which the next
                // copy lists.
                let n = seen.fetch_add(1, Ordering::SeqCst);
                let mut listed = listed.lock().expect("listed");
                tenants
                    .remove(Actor::Cli, *listed, Removal::Force)
                    .expect("removes");
                *listed = tenants
                    .create(Actor::Cli, &format!("brief {n}"), None)
                    .expect("creates");
            }));
        let to = f.dir.path().join("backup");
        assert_eq!(
            f.tenants.backup(Actor::Cli, &to),
            Err(BackupError::KeptChanging)
        );
        assert_eq!(calls.load(Ordering::SeqCst), crate::store::TRIES);
        assert_eq!(records(&f, "backup")[0]["status"], 503);
    }

    /// A file nobody told `backup` about is named, not passed over.
    #[test]
    fn a_file_the_backup_does_not_know_is_named() {
        let data = tempfile::tempdir().expect("dir");
        let to = data.path().join("backup");
        std::fs::create_dir(&to).expect("the copy");
        for name in ["server.sqlite", "lock", "instance.id", "new.file"] {
            std::fs::write(data.path().join(name), b"x").expect("a file");
        }
        std::fs::write(to.join("server.sqlite"), b"x").expect("copied");
        assert_eq!(
            not_copied(data.path(), &to).expect("reads"),
            ["new.file"],
            "the copied file, the ones left out on purpose and the backup itself are not named"
        );
        let elsewhere = tempfile::tempdir().expect("dir");
        let moved = elsewhere.path().join("backup");
        std::fs::rename(&to, &moved).expect("the copy, moved out");
        assert_eq!(
            copies::forgotten(data.path(), &moved),
            [std::path::PathBuf::from("new.file")],
            "and the walk the other tests use sees it"
        );
    }
}
