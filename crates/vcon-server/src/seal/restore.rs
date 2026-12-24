// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Opening a sealed backup: every check in its order, and the files into a
//! new directory that gets its name only when all of them passed.

use std::ffi::{CString, OsString};
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write as _};
use std::os::fd::{AsRawFd as _, FromRawFd as _};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use super::digest::Hex;
use super::header::Header;
use super::journal::Receipt;
use super::keys::{SealKey, Verifier};
use super::manifest::{Kind, Manifest, Refused, Statement};
use super::paths::Broken;
use super::records::{self, ReadError, Sink};
use super::stream::{Chunks, OpenError, Opener};

/// Why a backup was not restored.
#[derive(Debug)]
pub enum RestoreError {
    /// The stream is refused.
    Open(OpenError),
    /// What its chunks hold is refused.
    Records(ReadError),
    /// The manifest is refused.
    Manifest(Refused),
    /// The files do not stand as a data directory's do.
    Order(Broken),
    /// Something is at the new directory's path already.
    Exists(PathBuf),
    /// The partial directory is there, and another user's.
    NotOurs(PathBuf),
    /// Another restore is writing this directory.
    Busy(PathBuf),
    /// The new directory cannot be written.
    Write(PathBuf, io::Error),
}

impl fmt::Display for RestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RestoreError::Open(e) => e.fmt(f),
            RestoreError::Records(e) => e.fmt(f),
            RestoreError::Manifest(e) => e.fmt(f),
            RestoreError::Order(e) => e.fmt(f),
            RestoreError::Exists(path) => write!(
                f,
                "{} already exists; a backup is restored to a new directory",
                path.display()
            ),
            RestoreError::NotOurs(path) => write!(
                f,
                "{} is another user's directory: a restore into it would be theirs to change. \
                 Remove it, or restore to another name",
                path.display()
            ),
            RestoreError::Busy(path) => {
                write!(f, "another restore is writing {}", path.display())
            }
            RestoreError::Write(path, e) => write!(f, "{}: {e}", path.display()),
        }
    }
}

impl From<OpenError> for RestoreError {
    fn from(e: OpenError) -> RestoreError {
        RestoreError::Open(e)
    }
}

/// A backup that passed every check.
#[derive(Debug)]
pub struct Opened {
    /// The key whose signatures it carries; None when they were not
    /// checked.
    pub signer: Option<Hex<48>>,
    /// Its signed statement.
    pub statement: Statement,
    /// The statement as a receipt.
    pub receipt: Receipt,
    /// Its manifest.
    pub manifest: Manifest,
}

/// Whose signature a backup must carry.
#[derive(Debug, Clone, Copy)]
pub enum Signers<'s> {
    /// One of these keys'.
    Known(&'s [Verifier]),
    /// Anyone's: neither signature is checked, and the origin of the backup
    /// is not proven. Whoever has the public seal key can have made it.
    Unknown,
}

/// Reads the header of `from` and checks it.
fn header<'s>(
    from: &mut dyn Read,
    signers: Signers<'s>,
) -> Result<(Header, Option<&'s Verifier>), OpenError> {
    let header = Header::read(from)?;
    let signer = match signers {
        Signers::Known(signers) => Some(header.verify(signers)?),
        Signers::Unknown => None,
    };
    Ok((header, signer))
}

/// Checks `from` with public keys alone: signed, whole, and as it was
/// signed.
///
/// # Errors
///
/// An [`OpenError`].
pub fn verify(
    mut from: impl Read,
    signers: &[Verifier],
) -> Result<(Statement, Receipt), OpenError> {
    let (header, signer) = header(&mut from, Signers::Known(signers))?;
    let mut chunks = Chunks::new(from, header);
    chunks.skip()?;
    chunks.finish(signer)
}

/// Opens `from` with `key`, checks all of it, and gives its files to
/// `sink`, which must not take them for a backup before this returns.
///
/// # Errors
///
/// A [`RestoreError`].
pub fn open(
    mut from: impl Read,
    key: &SealKey,
    signers: Signers<'_>,
    sink: &mut dyn Sink,
) -> Result<Opened, RestoreError> {
    let (header, signer) = header(&mut from, signers)?;
    let cipher = header.open(key)?;
    let mut opener = Opener::new(Chunks::new(from, header), cipher);
    let contents = records::read(&mut opener, sink).map_err(|e| match e {
        // The stream's own reason, which travelled through io::Error.
        ReadError::Stream(e) => match e.downcast::<OpenError>() {
            Ok(e) => RestoreError::Open(e),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                RestoreError::Open(OpenError::Malformed("contents"))
            }
            Err(e) => RestoreError::Open(OpenError::Read(e)),
        },
        e => RestoreError::Records(e),
    })?;
    let (statement, receipt) = opener.into_chunks().finish(signer)?;
    let manifest =
        Manifest::parse(&contents.manifest, &contents.totals).map_err(RestoreError::Manifest)?;
    manifest
        .belongs_to(&statement)
        .map_err(RestoreError::Manifest)?;
    if manifest.kind == Kind::DataDirectory {
        contents
            .paths
            .is_data_directory()
            .map_err(RestoreError::Order)?;
    }
    Ok(Opened {
        signer: signer.map(|signer| signer.id),
        statement,
        receipt,
        manifest,
    })
}

/// Takes the files of a rehearsal: they are read and checked, and written
/// nowhere.
#[derive(Debug)]
pub struct Nowhere;

impl Sink for Nowhere {
    fn begin(&mut self, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn data(&mut self, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
    fn end(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn dropped_file(&mut self, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn dropped_tenant(&mut self, _: &str) -> io::Result<()> {
        Ok(())
    }
}

/// A directory being written under a name of its own, `<name>.partial`,
/// until [`NewDirectory::publish`] gives it `<name>`. Dropped before that,
/// it is removed.
#[derive(Debug)]
pub struct NewDirectory {
    to: PathBuf,
    partial: PathBuf,
    /// The partial directory, open and locked.
    root: File,
    /// The directory the last file went to, which the next often shares.
    last: Option<(String, File)>,
    file: Option<File>,
    files: u64,
    published: bool,
}

/// A NUL never comes: a backup's paths have none, and the system's cannot.
fn c_string(bytes: &[u8]) -> io::Result<CString> {
    CString::new(bytes).map_err(|_| io::ErrorKind::InvalidInput.into())
}

/// Opens `name` in the open directory `at`, following no link.
fn open_at(at: &File, name: &str, flags: libc::c_int) -> io::Result<File> {
    let name = c_string(name.as_bytes())?;
    let flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `at` is open for the call, and `name` ends in a NUL.
    let fd = unsafe { libc::openat(at.as_raw_fd(), name.as_ptr(), flags, crate::fs::FILE_MODE) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat gave this descriptor, and nothing else owns it.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// The directory `name` in the open directory `at`, made if missing.
fn directory_at(at: &File, name: &str) -> io::Result<File> {
    let text = c_string(name.as_bytes())?;
    // SAFETY: `at` is open for the call, and `text` ends in a NUL.
    let made = unsafe { libc::mkdirat(at.as_raw_fd(), text.as_ptr(), crate::fs::DIR_MODE) };
    if made != 0 {
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(e);
        }
    }
    open_at(at, name, libc::O_RDONLY | libc::O_DIRECTORY)
}

impl NewDirectory {
    /// Begins the directory that is to be `to`. What an earlier restore to
    /// the same name left when it was killed is removed.
    ///
    /// # Errors
    ///
    /// [`RestoreError::Exists`], [`RestoreError::NotOurs`],
    /// [`RestoreError::Busy`] or [`RestoreError::Write`].
    pub fn begin(to: &Path) -> Result<NewDirectory, RestoreError> {
        // SAFETY: geteuid takes nothing and cannot fail.
        NewDirectory::begin_as(to, unsafe { libc::geteuid() })
    }

    /// [`NewDirectory::begin`] for the user `user`.
    fn begin_as(to: &Path, user: libc::uid_t) -> Result<NewDirectory, RestoreError> {
        if to.symlink_metadata().is_ok() {
            return Err(RestoreError::Exists(to.to_owned()));
        }
        let mut name = OsString::from(to.file_name().ok_or_else(|| {
            RestoreError::Write(to.to_owned(), io::ErrorKind::InvalidInput.into())
        })?);
        name.push(".partial");
        let partial = to.with_file_name(name);
        let fail = |e| RestoreError::Write(partial.clone(), e);
        let made = std::fs::DirBuilder::new()
            .mode(crate::fs::DIR_MODE)
            .create(&partial);
        let left = match made {
            Ok(()) => false,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => true,
            Err(e) => return Err(fail(e)),
        };
        let root = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(&partial)
            .map_err(fail)?;
        if left {
            // Anyone who can write beside `to` can have made it: its owner
            // could change what is restored, and a wide mode lets others.
            use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
            if root.metadata().map_err(fail)?.uid() != user {
                return Err(RestoreError::NotOurs(partial));
            }
            root.set_permissions(std::fs::Permissions::from_mode(crate::fs::DIR_MODE))
                .map_err(fail)?;
        }
        // SAFETY: the descriptor is this open file's, and flock takes only
        // it and flags.
        if unsafe { libc::flock(root.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let e = io::Error::last_os_error();
            return Err(match e.kind() {
                io::ErrorKind::WouldBlock => RestoreError::Busy(partial),
                _ => fail(e),
            });
        }
        if left {
            empty(&partial).map_err(fail)?;
        }
        Ok(NewDirectory {
            to: to.to_owned(),
            partial,
            root,
            last: None,
            file: None,
            files: 0,
            published: false,
        })
    }

    /// The directory while it is being written.
    #[must_use]
    pub fn partial(&self) -> &Path {
        &self.partial
    }

    /// What the filesystem says of itself, where it does.
    fn room(&self) -> Option<libc::statvfs> {
        // SAFETY: statvfs is plain numbers, for which zero is a value.
        let mut of: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: the descriptor is open, and `of` is a statvfs to fill.
        if unsafe { libc::fstatvfs(self.root.as_raw_fd(), &raw mut of) } != 0 {
            return None;
        }
        Some(of)
    }

    /// Refuses, before anything is read, a backup of `bytes` bytes that the
    /// disk has no room for. The files are never larger than the backup.
    ///
    /// # Errors
    ///
    /// [`RestoreError::Write`].
    pub fn make_sure_of_room(&self, bytes: u64) -> Result<(), RestoreError> {
        let free = |of: libc::statvfs| of.f_bavail.saturating_mul(of.f_frsize);
        if self.room().is_some_and(|of| free(of) < bytes) {
            return Err(RestoreError::Write(
                self.partial.clone(),
                io::ErrorKind::StorageFull.into(),
            ));
        }
        Ok(())
    }

    /// Gives the directory its name, once every byte in it is on disk. It
    /// takes the place of nothing.
    ///
    /// # Errors
    ///
    /// [`RestoreError::Exists`] or [`RestoreError::Write`]; the directory is
    /// then removed.
    pub fn publish(mut self) -> Result<(), RestoreError> {
        let fail = |e| RestoreError::Write(self.partial.clone(), e);
        self.file = None;
        self.last = None;
        // One call for the whole filesystem, which also reports a write
        // that failed after it was taken: a call for each of a million
        // files would take hours on a disk.
        // SAFETY: syncfs takes only an open descriptor.
        if unsafe { libc::syncfs(self.root.as_raw_fd()) } != 0 {
            return Err(fail(io::Error::last_os_error()));
        }
        rename_new(&self.partial, &self.to).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => RestoreError::Exists(self.to.clone()),
            _ => fail(e),
        })?;
        self.published = true;
        let parent = self.to.parent().filter(|p| !p.as_os_str().is_empty());
        File::open(parent.unwrap_or(Path::new(".")))
            .and_then(|dir| dir.sync_all())
            .map_err(|e| RestoreError::Write(self.to.clone(), e))
    }
}

/// Removes everything in `directory`.
fn empty(directory: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Renames `from` to `to`, and fails when `to` is there: a plain rename
/// would take the place of an empty directory.
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let (old, new) = (
        c_string(from.as_os_str().as_bytes())?,
        c_string(to.as_os_str().as_bytes())?,
    );
    // SAFETY: both paths end in a NUL, and AT_FDCWD is the directory they
    // are relative to.
    let done = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            old.as_ptr(),
            libc::AT_FDCWD,
            new.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if done == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        // A filesystem without this rename, such as NFS: the new name is
        // taken in a way that fails when it is there, then filled.
        Some(libc::EINVAL | libc::ENOSYS) if from.is_dir() => {
            std::fs::create_dir(to)?;
            std::fs::rename(from, to)
        }
        Some(libc::EINVAL | libc::ENOSYS) => {
            std::fs::hard_link(from, to)?;
            std::fs::remove_file(from)
        }
        _ => Err(e),
    }
}

impl Drop for NewDirectory {
    fn drop(&mut self) {
        if !self.published {
            // Best effort: the reason the restore failed is the one
            // reported, and the next restore to the name removes the rest.
            let _ = std::fs::remove_dir_all(&self.partial);
        }
    }
}

impl Sink for NewDirectory {
    fn begin(&mut self, path: &str) -> io::Result<()> {
        let (directory, name) = path.rsplit_once('/').unwrap_or(("", path));
        if self.last.as_ref().is_none_or(|(last, _)| last != directory) {
            let mut at = self.root.try_clone()?;
            for part in directory.split('/').filter(|part| !part.is_empty()) {
                at = directory_at(&at, part)?;
            }
            self.last = Some((directory.to_owned(), at));
        }
        let at = self.last.as_ref().map_or(&self.root, |(_, at)| at);
        // A recipient can make a backup of millions of empty files: it stops
        // before the filesystem has no room for anyone else's.
        self.files += 1;
        let scarce = |of: libc::statvfs| of.f_files > 0 && of.f_favail < of.f_files / 20;
        if self.files.is_multiple_of(4096) && self.room().is_some_and(scarce) {
            return Err(io::Error::other(
                "fewer than 5% of the disk's inodes are free",
            ));
        }
        let new = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL;
        self.file = Some(open_at(at, name, new)?);
        Ok(())
    }

    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file
            .as_mut()
            .ok_or(io::ErrorKind::NotFound)?
            .write_all(bytes)
    }

    fn end(&mut self) -> io::Result<()> {
        self.file = None;
        Ok(())
    }

    // The rules of the names came first: each part is a plain name, and no
    // directory here is a link, since only this wrote them.
    fn dropped_file(&mut self, path: &str) -> io::Result<()> {
        std::fs::remove_file(self.partial.join(path))
    }

    fn dropped_tenant(&mut self, path: &str) -> io::Result<()> {
        self.last = None;
        std::fs::remove_dir_all(self.partial.join(path))
    }
}

#[cfg(test)]
#[path = "restore_tests.rs"]
pub(crate) mod tests;
