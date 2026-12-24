// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! What can be saved of a damaged backup. A chunk that does not open costs
//! the files that lie in it; the next chunk that opens says where its first
//! record begins, and the reading goes on there.
//!
//! What is saved is not proven to be the signer's: the statement's hash
//! does not hold for a damaged stream, and any recipient knows the key of
//! the chunks and could have made them.

use std::io::{self, Read, Seek, SeekFrom};

use super::header::Header;
use super::keys::SealKey;
use super::paths::Broken;
use super::records::{ReadError, Reader, Sink};
use super::restore::{NewDirectory, Signers};
use super::stream::{Damaged, END_FIXED, OpenError, footer};

/// What was saved, and what was not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Salvaged {
    /// Files written whole.
    pub files: u64,
    /// Files known by name that could not be read whole, and are not
    /// written.
    pub damaged: Vec<String>,
    /// The numbers of the chunks that did not open. A file that began in
    /// one is not known by name.
    pub lost_chunks: Vec<u64>,
    /// How many files the backup's manifest counts, those it took back
    /// included; None when the manifest is lost.
    pub held: Option<u64>,
    /// The header was read from its second copy, at the end.
    pub second_header: bool,
}

/// Writes what can be read of `from` to `to`.
///
/// # Errors
///
/// An [`OpenError`] when no header is left whose signature holds, or when
/// the two are of different backups; [`ReadError::Sink`] when `to` cannot be
/// written.
pub fn salvage(
    from: &mut (impl Read + Seek),
    key: &SealKey,
    signers: Signers<'_>,
    to: &mut NewDirectory,
) -> Result<Salvaged, SalvageError> {
    let ((header, second_header), end) = header(from, signers)?;
    let mut found = Salvaged {
        second_header,
        ..Salvaged::default()
    };
    let mut chunks = Damaged::new(from, &header, header.open(key)?, end);
    let mut sink = Tracked {
        to,
        open: None,
        files: 0,
    };
    let mut reader = Reader::default();
    loop {
        match reader.record(&mut chunks, &mut sink) {
            Ok(None) => {}
            Ok(Some(manifest)) => {
                found.held = held(&manifest);
                break;
            }
            Err(ReadError::Sink(e)) => return Err(SalvageError::Write(e)),
            // It takes back a file that is lost.
            Err(ReadError::Path(Broken::NotSent(_))) => {}
            Err(e) => {
                if let Some(path) = sink.abandon().map_err(SalvageError::Write)? {
                    found.damaged.push(path);
                }
                // A file whose hash differs was read to its end: the next
                // record is where it should be.
                if !matches!(e, ReadError::Changed(_)) && !chunks.go_on() {
                    break;
                }
            }
        }
    }
    found.files = sink.files;
    found.lost_chunks = chunks.into_lost();
    Ok(found)
}

/// Why nothing could be saved.
#[derive(Debug)]
pub enum SalvageError {
    /// No key can be found for the chunks.
    Open(OpenError),
    /// The two headers are both whole, and of two backups.
    TwoBackups,
    /// The directory cannot be written.
    Write(io::Error),
}

impl std::fmt::Display for SalvageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SalvageError::Open(e) => write!(f, "nothing can be saved: {e}"),
            SalvageError::TwoBackups => f.write_str(
                "the file begins as one backup and ends as another: two backups were joined",
            ),
            SalvageError::Write(e) => write!(f, "what was saved cannot be written: {e}"),
        }
    }
}

impl From<OpenError> for SalvageError {
    fn from(e: OpenError) -> SalvageError {
        SalvageError::Open(e)
    }
}

/// The number of files a manifest counts.
fn held(manifest: &[u8]) -> Option<u64> {
    let manifest: serde_json::Value = serde_json::from_slice(manifest).ok()?;
    manifest["files"].as_u64()
}

/// The header at `at`, if its signature holds.
fn header_at(
    from: &mut (impl Read + Seek),
    at: u64,
    signers: Signers<'_>,
) -> Result<Header, OpenError> {
    from.seek(SeekFrom::Start(at)).map_err(OpenError::Read)?;
    let header = Header::read(from)?;
    if let Signers::Known(signers) = signers {
        header.verify(signers)?;
    }
    Ok(header)
}

/// The header, from the copy whose signature holds, with whether it is the
/// second; and where the chunks end, when the footer tells.
fn header(
    from: &mut (impl Read + Seek),
    signers: Signers<'_>,
) -> Result<((Header, bool), u64), SalvageError> {
    let fail = |e| SalvageError::Open(OpenError::Read(e));
    let len = from.seek(SeekFrom::End(0)).map_err(fail)?;
    let first = header_at(from, 0, signers);
    let mut tail = [0; 16];
    let second_at = len
        .checked_sub(16)
        .and_then(|at| from.seek(SeekFrom::Start(at)).ok())
        .and_then(|_| from.read_exact(&mut tail).ok())
        .and_then(|()| footer(&tail))
        .and_then(|(header, statement)| {
            len.checked_sub(END_FIXED + u64::from(header) + u64::from(statement))
        });
    let second = second_at.map(|at| header_at(from, at, signers));
    let end = second_at.unwrap_or(len);
    match (first, second) {
        (Ok(one), Some(Ok(two))) if one != two => Err(SalvageError::TwoBackups),
        (Ok(one), _) => Ok(((one, false), end)),
        (Err(_), Some(Ok(two))) => Ok(((two, true), end)),
        (Err(e), _) => Err(e.into()),
    }
}

/// How many files are below `directory`, where only this process wrote.
fn files_below(directory: &std::path::Path) -> io::Result<u64> {
    let mut found = 0;
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        found += if entry.file_type()?.is_dir() {
            files_below(&entry.path())?
        } else {
            1
        };
    }
    Ok(found)
}

/// Knows which file is being written, to take it away when its rest is
/// lost.
struct Tracked<'d> {
    to: &'d mut NewDirectory,
    open: Option<String>,
    files: u64,
}

impl Tracked<'_> {
    /// Takes away the file that is not whole, and answers its path.
    fn abandon(&mut self) -> io::Result<Option<String>> {
        let Some(path) = self.open.take() else {
            return Ok(None);
        };
        self.to.end()?;
        self.to.dropped_file(&path)?;
        Ok(Some(path))
    }
}

impl Sink for Tracked<'_> {
    fn begin(&mut self, path: &str) -> io::Result<()> {
        self.to.begin(path)?;
        self.open = Some(path.to_owned());
        Ok(())
    }
    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.to.data(bytes)
    }
    fn end(&mut self) -> io::Result<()> {
        self.open = None;
        self.files += 1;
        self.to.end()
    }
    fn dropped_file(&mut self, path: &str) -> io::Result<()> {
        // It may be one that is lost.
        match self.to.dropped_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            done => {
                self.files -= 1;
                done
            }
        }
    }
    fn dropped_tenant(&mut self, path: &str) -> io::Result<()> {
        self.files -= files_below(&self.to.partial().join(path))?;
        self.to.dropped_tenant(path)
    }
}

#[cfg(test)]
#[path = "salvage_tests.rs"]
mod tests;
