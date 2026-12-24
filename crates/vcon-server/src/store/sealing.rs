// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! One tenant's Store sent into a sealed backup while a server may be
//! writing to it. What was sent cannot be taken out of the stream again, so
//! what was purged meanwhile is named after it (seal::records).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::packed::Unread;
use super::{BackupError, Store, TRIES};
use crate::backend::{ObjectError, Packed};
use crate::ids::VersionId;
use crate::seal::records::{RecordOut, WriteError, Writer};

/// Why a Store could not be sent.
#[derive(Debug)]
pub(crate) enum SendError {
    /// The Store could not be read, or kept changing.
    Backup(BackupError),
    /// The stream could not be written.
    Stream(std::io::Error),
}

impl From<BackupError> for SendError {
    fn from(e: BackupError) -> SendError {
        SendError::Backup(e)
    }
}

impl From<WriteError> for SendError {
    fn from(e: WriteError) -> SendError {
        match e {
            WriteError::Stream(e) => SendError::Stream(e),
            // Every path here is made of ids.
            WriteError::Path(_) | WriteError::Source(_) => SendError::Backup(BackupError::Io),
        }
    }
}

/// How many rows of a copied catalog are read at a time.
const PAGE: usize = if cfg!(test) { 3 } else { 4096 };

/// The versions of a copied catalog in the order of their ids, read a page
/// at a time, so that a tenant's size does not show in memory.
struct Rows<'s> {
    store: &'s Store,
    copy: &'s Path,
    page: std::vec::IntoIter<(VersionId, Option<Packed>)>,
    after: Option<VersionId>,
    ended: bool,
}

impl<'s> Rows<'s> {
    fn new(store: &'s Store, copy: &'s Path) -> Rows<'s> {
        Rows {
            store,
            copy,
            page: Vec::new().into_iter(),
            after: None,
            ended: false,
        }
    }

    fn next(&mut self) -> Result<Option<(VersionId, Option<Packed>)>, BackupError> {
        if self.page.as_slice().is_empty() && !self.ended {
            let page = self
                .store
                .catalog
                .copied_versions(self.copy, self.after, PAGE)
                .map_err(|_| BackupError::Io)?;
            self.ended = page.len() < PAGE;
            self.after = page.last().map(|(version, _)| *version);
            self.page = page.into_iter();
        }
        Ok(self.page.next())
    }
}

/// The place of `version`'s object below its tenant's directory, as
/// `LocalObjects` lays it.
fn object(tenant: &str, version: VersionId) -> String {
    let name = version.to_string();
    format!("{tenant}/objects/{}/{name}", &name[..2])
}

/// Only the catalog's one file is sent, or renamed: every change must be in
/// it.
fn settled(catalog: &Path) -> Result<(), BackupError> {
    crate::catalog::settled(catalog).map_err(|_| BackupError::Io)
}

fn fresh(catalog: &Path) -> Result<(), BackupError> {
    for end in ["", "-wal", "-shm"] {
        let mut file = catalog.as_os_str().to_owned();
        file.push(end);
        super::backup::remove_if_there(Path::new(&file)).map_err(|_| BackupError::Io)?;
    }
    Ok(())
}

impl Store {
    /// Sends this tenant's objects and then its catalog to `out`, under the
    /// directory `tenant`, and answers how many versions the catalog holds.
    /// The catalog is copied into `scratch`, which exists, and stays there.
    ///
    /// The catalog is copied first, and each object it names is sent. An
    /// object that is gone was purged meanwhile: the catalog is copied
    /// again, what only the new copy names is sent, and what only the old
    /// one named is taken back.
    pub(crate) fn send_to<W: RecordOut>(
        &self,
        tenant: &str,
        scratch: &Path,
        out: &mut Writer<W>,
    ) -> Result<u64, SendError> {
        let catalog = scratch.join("catalog.sqlite");
        let earlier: PathBuf = scratch.join("earlier.sqlite");
        fresh(&catalog)?;
        self.copy_catalog(&catalog)?;
        let mut missing = BTreeSet::new();
        let mut versions = 0;
        let mut rows = Rows::new(self, &catalog);
        while let Some((version, place)) = rows.next()? {
            versions += 1;
            if !self.send_object(tenant, version, place.as_ref(), out)? {
                missing.insert(version.0);
            }
        }
        let mut tries = 1;
        while !missing.is_empty() {
            if tries == TRIES {
                return Err(BackupError::KeptChanging.into());
            }
            tries += 1;
            fresh(&earlier)?;
            std::fs::rename(&catalog, &earlier).map_err(|_| BackupError::Io)?;
            fresh(&catalog)?;
            self.copy_catalog(&catalog)?;
            (versions, missing) = self.send_changes(tenant, (&earlier, &catalog), &missing, out)?;
        }
        fresh(&earlier)?;
        // The backup is a data directory of objects, whatever held them.
        self.catalog
            .unpack_copy(&catalog)
            .map_err(|_| BackupError::Io)?;
        settled(&catalog)?;
        let mut file = std::fs::File::open(&catalog).map_err(|_| BackupError::Io)?;
        out.file(&format!("{tenant}/catalog.sqlite"), &mut file)?;
        Ok(versions)
    }

    fn copy_catalog(&self, to: &Path) -> Result<(), BackupError> {
        self.catalog.backup_into(to).map_err(|_| BackupError::Io)?;
        settled(to)?;
        #[cfg(test)]
        if let Some(hook) = self.hooks.copied.lock().expect("hook").as_mut() {
            hook(self);
        }
        Ok(())
    }

    /// Sends the object of `version`; false when it is gone.
    fn send_object<W: RecordOut>(
        &self,
        tenant: &str,
        version: VersionId,
        place: Option<&Packed>,
        out: &mut Writer<W>,
    ) -> Result<bool, SendError> {
        match self.sealed_blob(version, place) {
            Ok(bytes) => {
                out.file(&object(tenant, version), &mut &bytes[..])?;
                Ok(true)
            }
            Err(Unread::Object(ObjectError::Missing)) => Ok(false),
            Err(Unread::Object(_) | Unread::Damaged) => Err(BackupError::Io.into()),
        }
    }

    /// Brings what was sent for the catalog copy `old`, all but `missing`,
    /// to the copy `new`. Answers the versions `new` holds, and which of
    /// them are missing now.
    fn send_changes<W: RecordOut>(
        &self,
        tenant: &str,
        (old, new): (&Path, &Path),
        missing: &BTreeSet<[u8; 16]>,
        out: &mut Writer<W>,
    ) -> Result<(u64, BTreeSet<[u8; 16]>), SendError> {
        let mut still = BTreeSet::new();
        let mut versions = 0;
        let (mut old, mut new) = (Rows::new(self, old), Rows::new(self, new));
        let (mut was, mut is) = (old.next()?, new.next()?);
        loop {
            // Both are in the order of the ids: the lower one is only in
            // the copy it was read from.
            let gone = match (&was, &is) {
                (None, None) => return Ok((versions, still)),
                (Some((was, _)), Some((is, _))) => was.0 < is.0,
                (was, _) => was.is_some(),
            };
            if gone {
                if let Some((version, _)) = was.take()
                    && !missing.contains(&version.0)
                {
                    out.dropped_file(&object(tenant, version))?;
                }
                was = old.next()?;
                continue;
            }
            let Some((version, place)) = is.take() else {
                continue;
            };
            versions += 1;
            let kept = was.as_ref().is_some_and(|(was, _)| was.0 == version.0);
            let sent = kept && !missing.contains(&version.0);
            if !sent && !self.send_object(tenant, version, place.as_ref(), out)? {
                still.insert(version.0);
            }
            if kept {
                was = old.next()?;
            }
            is = new.next()?;
        }
    }
}

#[cfg(test)]
#[path = "sealing_tests.rs"]
mod tests;
