// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The whole data directory sent into a sealed backup while a server may be
//! running: each tenant, then the registry as it is after them, so that the
//! registry in the backup lists exactly the tenants in it.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use super::backup::BackupError;
use super::{Backup, ROOT_FILE, TenantError, Tenants};
use crate::audit::{Action, Actor, Entry};
use crate::ids::TenantId;
use crate::seal::manifest::Last;
use crate::seal::records::{RecordOut, WriteError, Writer};
use crate::store::{self, SendError, TRIES};

/// Why the data directory could not be sent.
#[derive(Debug)]
pub enum SealError {
    /// The data could not be read, kept changing, or its copy does not
    /// open.
    Backup(BackupError),
    /// The stream could not be written.
    Stream(io::Error),
}

impl From<BackupError> for SealError {
    fn from(e: BackupError) -> SealError {
        SealError::Backup(e)
    }
}

impl From<WriteError> for SealError {
    fn from(e: WriteError) -> SealError {
        match e {
            WriteError::Stream(e) => SealError::Stream(e),
            WriteError::Path(_) | WriteError::Source(_) => SealError::Backup(BackupError::Io),
        }
    }
}

/// A tenant's directory in the backup.
fn directory(id: TenantId) -> String {
    format!("tenants/{id}")
}

impl Tenants {
    /// Sends the data directory to `out`. The catalogs are copied into
    /// `scratch`, an empty directory, as SQLite copies them, still
    /// encrypted; the objects go straight from where they are.
    ///
    /// Before it returns, the copied registry and catalogs are opened as a
    /// server started on them would open them, and the keys in them are
    /// asked of the key backend again.
    ///
    /// # Errors
    ///
    /// A [`SealError`]; what was sent is then not a backup.
    pub fn send_to<W: RecordOut>(
        &self,
        scratch: &Path,
        out: &mut Writer<W>,
    ) -> Result<Backup, SealError> {
        let fail = |_| BackupError::Io;
        self.fs
            .create_dir_all(&scratch.join("tenants"))
            .map_err(fail)?;
        // Each tenant sent and kept, with its versions.
        let mut sent: BTreeMap<[u8; 16], u64> = BTreeMap::new();
        // Refused at once for a registry in a database.
        let mut ids = self.copy_registry(scratch)?;
        for tries in 1..=TRIES {
            for id in ids {
                if let Some(versions) = self.send_tenant(id, scratch, out)? {
                    sent.insert(id.0, versions);
                }
            }
            let listed = self.copy_registry(scratch)?;
            #[cfg(test)]
            if let Some(hook) = self.hooks.registry_copied.lock().expect("hook").as_mut() {
                hook(self);
            }
            // Made meanwhile: they are sent, and the registry copied again.
            ids = listed
                .iter()
                .filter(|id| !sent.contains_key(&id.0))
                .copied()
                .collect();
            if !ids.is_empty() {
                continue;
            }
            // Removed meanwhile, after they were sent.
            let gone: Vec<[u8; 16]> = sent
                .keys()
                .filter(|id| !listed.contains(&TenantId(**id)))
                .copied()
                .collect();
            for id in gone {
                self.take_back(TenantId(id), scratch, out)?;
                sent.remove(&id);
            }
            let key = self.opens(scratch, &listed)?;
            // `opens` reads a WAL too, and only the one file is sent.
            crate::catalog::settled(&scratch.join("server.sqlite")).map_err(|_| BackupError::Io)?;
            for name in [ROOT_FILE, "server.sqlite"] {
                match std::fs::File::open(scratch.join(name)) {
                    Ok(mut file) => {
                        out.file(name, &mut file)?;
                    }
                    // The master key file holds the root key.
                    Err(e) if e.kind() == io::ErrorKind::NotFound && name == ROOT_FILE => {}
                    Err(e) => return Err(fail(e).into()),
                }
            }
            return Ok(Backup {
                tenants: listed.len() as u64,
                versions: sent.values().sum(),
                tries,
                key,
            });
        }
        Err(BackupError::KeptChanging.into())
    }

    /// The room [`Tenants::send_to`] needs in its scratch directory for the
    /// data directory `data`: every catalog, and the largest once more,
    /// which is there twice when its tenant changes meanwhile.
    ///
    /// # Errors
    ///
    /// [`BackupError::Io`] when the tenants cannot be listed.
    pub fn scratch_size(&self, data: &Path) -> Result<u64, BackupError> {
        // What cannot be read is reported by the copy itself.
        let size = |catalog: &Path| -> u64 {
            [catalog.to_owned(), crate::catalog::sibling(catalog, "-wal")]
                .iter()
                .filter_map(|file| std::fs::metadata(file).ok())
                .map(|file| file.len())
                .sum()
        };
        let (mut all, mut largest) = (size(&data.join("server.sqlite")), 0);
        for id in self.ids().map_err(|_| BackupError::Io)? {
            let one = size(&data.join(directory(id)).join("catalog.sqlite"));
            all += one;
            largest = largest.max(one);
        }
        Ok(all + largest)
    }

    /// Sends one tenant, and answers its versions; None when it was removed
    /// meanwhile, and what was sent of it is taken back.
    fn send_tenant<W: RecordOut>(
        &self,
        id: TenantId,
        scratch: &Path,
        out: &mut Writer<W>,
    ) -> Result<Option<u64>, SealError> {
        let store = match self.store(id) {
            Ok(store) => store,
            Err(TenantError::NotFound | TenantError::Closing) => return Ok(None),
            Err(_) => return Err(BackupError::Io.into()),
        };
        let into = scratch.join(directory(id));
        self.fs.create_dir_all(&into).map_err(|_| BackupError::Io)?;
        let files = out.files();
        match store.send_to(&directory(id), &into, out) {
            Ok(versions) => Ok(Some(versions)),
            Err(SendError::Stream(e)) => Err(SealError::Stream(e)),
            Err(SendError::Backup(why)) => {
                if self.listed(id)? {
                    return Err(match why {
                        store::BackupError::KeptChanging => BackupError::KeptChanging,
                        store::BackupError::Io => BackupError::Io,
                    }
                    .into());
                }
                // Its files went with it while they were read.
                self.stores().remove(&id);
                if out.files() == files {
                    self.fs.remove_dir_all(&into).map_err(|_| BackupError::Io)?;
                } else {
                    self.take_back(id, scratch, out)?;
                }
                Ok(None)
            }
        }
    }

    /// Says that the backup keeps nothing of the tenant `id`.
    fn take_back<W: RecordOut>(
        &self,
        id: TenantId,
        scratch: &Path,
        out: &mut Writer<W>,
    ) -> Result<(), SealError> {
        out.dropped_tenant(&directory(id))?;
        self.fs
            .remove_dir_all(&scratch.join(directory(id)))
            .map_err(|_| BackupError::Io)?;
        Ok(())
    }

    /// The backup the admin log names last: the target of its newest
    /// `backup` record that has one. A plain backup's has none.
    ///
    /// # Errors
    ///
    /// [`BackupError::Io`] when the log cannot be read.
    pub fn last_sealed(&self) -> Result<Option<Last>, BackupError> {
        let fail = |_| BackupError::Io;
        let mut tx = self.registry.snapshot().map_err(fail)?;
        let Some(seq) = tx.newest_with_target(Action::Backup, 200).map_err(fail)? else {
            return Ok(None);
        };
        let mut text = Vec::new();
        tx.audit_lines(seq - 1, Some(1), &mut text)
            .map_err(|_| BackupError::Io)?;
        let text = String::from_utf8(text).map_err(|_| BackupError::Io)?;
        let lines = crate::audit::lines::parse(&text).map_err(|_| BackupError::Io)?;
        Ok(lines
            .first()
            .and_then(|line| line.target.as_deref())
            .and_then(Last::parse))
    }

    /// Records a sealed backup: which one it is, or that it failed with
    /// `status`.
    ///
    /// # Errors
    ///
    /// [`BackupError::AuditFailed`].
    pub fn record_sealed(&self, who: Actor, done: Result<Last, u16>) -> Result<(), BackupError> {
        let (target, status) = match done {
            Ok(last) => (Some(last.to_string()), 200),
            Err(status) => (None, status),
        };
        self.record_alone(&Entry {
            actor: who,
            action: Action::Backup,
            target,
            version: None,
            status,
        })
        .map_err(|_| BackupError::AuditFailed)
    }
}

#[cfg(test)]
#[path = "sealing_tests.rs"]
mod tests;
