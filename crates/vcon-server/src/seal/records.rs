// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! What a sealed backup holds once its chunks are open: a sequence of
//! records. Numbers are big-endian.
//!
//! | Record | Bytes |
//! |---|---|
//! | file | 1, path length (u16), path, blocks, 0 (u32), size (u64), SHA-384 |
//! | dropped file | 2, path length (u16), path |
//! | manifest | 3, length (u32), JSON |
//! | dropped tenant | 4, path length (u16), path of the tenant's directory |
//!
//! A block is its length (u32, 1 to [`BLOCK_MAX`]) and that many bytes. The
//! manifest is the last record, and nothing follows it. A `dropped` record
//! names what was sent earlier and the backup does not keep: an object
//! purged, or a tenant removed, while the backup ran.

use std::fmt;
use std::io::{self, Read, Write};

use super::digest::{Hex, Sha384};
use super::paths::{Broken, PATH_MAX, Paths, is_path};

/// The most bytes one block of a file holds.
pub const BLOCK_MAX: usize = 1 << 20;
/// The most bytes the manifest holds.
pub const MANIFEST_MAX: usize = 64 << 10;

const FILE: u8 = 1;
const DROPPED: u8 = 2;
const MANIFEST: u8 = 3;
const DROPPED_TENANT: u8 = 4;

/// What the records before the manifest add up to, the files dropped later
/// included. The manifest states the
/// same, so a record lost or added shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    /// `file` records.
    pub files: u64,
    /// `dropped` records, of both kinds.
    pub dropped: u64,
    /// The bytes of every file.
    pub bytes: u64,
    /// The SHA-384 over the list: each `file` record without its blocks,
    /// and each `dropped` record, in order.
    pub list_sha384: Hex<48>,
}

/// The running [`Totals`].
#[derive(Debug, Default)]
struct Tally {
    files: u64,
    dropped: u64,
    bytes: u64,
    list: Sha384,
}

impl Tally {
    fn file(&mut self, path: &str, size: u64, hash: &Hex<48>) {
        self.files += 1;
        self.bytes += size;
        self.name(FILE, path);
        self.list.update(&size.to_be_bytes());
        self.list.update(&hash.0);
    }

    fn dropped(&mut self, kind: u8, path: &str) {
        self.dropped += 1;
        self.name(kind, path);
    }

    fn name(&mut self, kind: u8, path: &str) {
        self.list.update(&[kind]);
        self.list.update(&(path.len() as u16).to_be_bytes());
        self.list.update(path.as_bytes());
    }

    fn totals(self) -> Totals {
        Totals {
            files: self.files,
            dropped: self.dropped,
            bytes: self.bytes,
            list_sha384: self.list.finish(),
        }
    }
}

/// The stream records are written to. It learns where each begins, so that
/// a reader can go on at the next one after a part that is lost.
pub trait RecordOut: Write {
    /// The next byte written begins a record.
    ///
    /// # Errors
    ///
    /// The stream cannot be written.
    fn record_begins(&mut self) -> io::Result<()>;
}

/// The stream records are read from.
pub trait RecordIn: Read {
    /// The next byte read begins a record.
    ///
    /// # Errors
    ///
    /// The stream marks another place, or none.
    fn record_begins(&mut self) -> io::Result<()>;
}

/// Why records could not be written.
#[derive(Debug)]
pub enum WriteError {
    /// The path is not one a backup may hold ([`is_path`]).
    Path(String),
    /// The file being copied could not be read.
    Source(io::Error),
    /// The stream could not be written.
    Stream(io::Error),
}

/// Writes records to a stream.
#[derive(Debug)]
pub struct Writer<W> {
    to: W,
    tally: Tally,
    buffer: Vec<u8>,
}

impl<W: RecordOut> Writer<W> {
    /// A writer of records to `to`.
    pub fn new(to: W) -> Writer<W> {
        Writer {
            to,
            tally: Tally::default(),
            buffer: vec![0; BLOCK_MAX],
        }
    }

    /// Writes the file `path`, read from `from` to its end, and answers its
    /// size.
    ///
    /// # Errors
    ///
    /// A [`WriteError`].
    pub fn file(&mut self, path: &str, from: &mut dyn Read) -> Result<u64, WriteError> {
        self.name(FILE, path)?;
        let (mut size, mut hash) = (0u64, Sha384::new());
        loop {
            let n = fill(from, &mut self.buffer).map_err(WriteError::Source)?;
            if n == 0 {
                break;
            }
            let block = &self.buffer[..n];
            hash.update(block);
            size += n as u64;
            put(&mut self.to, &(n as u32).to_be_bytes())?;
            put(&mut self.to, block)?;
            if n < BLOCK_MAX {
                break;
            }
        }
        let hash = hash.finish();
        put(&mut self.to, &0u32.to_be_bytes())?;
        put(&mut self.to, &size.to_be_bytes())?;
        put(&mut self.to, &hash.0)?;
        self.tally.file(path, size, &hash);
        Ok(size)
    }

    /// How many files were written.
    #[must_use]
    pub fn files(&self) -> u64 {
        self.tally.files
    }

    /// Writes that the backup does not keep the file `path`, sent earlier.
    ///
    /// # Errors
    ///
    /// A [`WriteError`].
    pub fn dropped_file(&mut self, path: &str) -> Result<(), WriteError> {
        self.name(DROPPED, path)?;
        self.tally.dropped(DROPPED, path);
        Ok(())
    }

    /// Writes that the backup keeps no file of the tenant whose directory is
    /// `path`.
    ///
    /// # Errors
    ///
    /// A [`WriteError`].
    pub fn dropped_tenant(&mut self, path: &str) -> Result<(), WriteError> {
        self.name(DROPPED_TENANT, path)?;
        self.tally.dropped(DROPPED_TENANT, path);
        Ok(())
    }

    /// Writes the manifest that `make` gives for the totals of the records
    /// before it, and answers the stream.
    ///
    /// # Errors
    ///
    /// A [`WriteError`].
    pub fn finish(mut self, make: impl FnOnce(Totals) -> Vec<u8>) -> Result<W, WriteError> {
        let manifest = make(self.tally.totals());
        debug_assert!(manifest.len() <= MANIFEST_MAX, "the manifest is bounded");
        self.to.record_begins().map_err(WriteError::Stream)?;
        put(&mut self.to, &[MANIFEST])?;
        put(&mut self.to, &(manifest.len() as u32).to_be_bytes())?;
        put(&mut self.to, &manifest)?;
        Ok(self.to)
    }

    fn name(&mut self, kind: u8, path: &str) -> Result<(), WriteError> {
        if !is_path(path) {
            return Err(WriteError::Path(path.to_owned()));
        }
        self.to.record_begins().map_err(WriteError::Stream)?;
        put(&mut self.to, &[kind])?;
        put(&mut self.to, &(path.len() as u16).to_be_bytes())?;
        put(&mut self.to, path.as_bytes())
    }
}

fn put(to: &mut impl Write, bytes: &[u8]) -> Result<(), WriteError> {
    to.write_all(bytes).map_err(WriteError::Stream)
}

/// Reads until `buffer` is full or `from` ends, and answers how much.
fn fill<R: Read + ?Sized>(from: &mut R, buffer: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buffer.len() {
        match from.read(&mut buffer[n..]) {
            Ok(0) => break,
            Ok(more) => n += more,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// What takes the files a backup holds, as they are read.
pub trait Sink {
    /// A file at `path` begins.
    ///
    /// # Errors
    ///
    /// The file cannot be made; the reading stops.
    fn begin(&mut self, path: &str) -> io::Result<()>;
    /// The next bytes of the file begun last.
    ///
    /// # Errors
    ///
    /// They cannot be written; the reading stops.
    fn data(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// The file begun last is whole: its size and hash are the stated ones.
    ///
    /// # Errors
    ///
    /// It cannot be finished; the reading stops.
    fn end(&mut self) -> io::Result<()>;
    /// The backup does not keep the file at `path`, given earlier.
    ///
    /// # Errors
    ///
    /// It cannot be removed; the reading stops.
    fn dropped_file(&mut self, path: &str) -> io::Result<()>;
    /// The backup keeps no file under the directory `path`.
    ///
    /// # Errors
    ///
    /// It cannot be removed; the reading stops.
    fn dropped_tenant(&mut self, path: &str) -> io::Result<()>;
}

/// Why records could not be read.
#[derive(Debug)]
pub enum ReadError {
    /// The stream could not be read, or ended inside a record.
    Stream(io::Error),
    /// The sink refused.
    Sink(io::Error),
    /// A record of a kind this build does not know.
    Kind(u8),
    /// A name that breaks a rule of the format.
    Path(Broken),
    /// A block or a manifest longer than it may be.
    TooLong,
    /// The file's bytes are not the ones its record states.
    Changed(String),
    /// Something follows the manifest.
    AfterManifest,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Stream(e) => write!(f, "the backup cannot be read: {e}"),
            ReadError::Sink(e) => write!(f, "a file of the backup cannot be written: {e}"),
            ReadError::Kind(kind) => write!(f, "the backup holds a record of unknown kind {kind}"),
            ReadError::Path(broken) => broken.fmt(f),
            ReadError::TooLong => f.write_str("a record of the backup is longer than it may be"),
            ReadError::Changed(path) => {
                write!(f, "{path} in the backup is not the file its record states")
            }
            ReadError::AfterManifest => f.write_str("something follows the backup's manifest"),
        }
    }
}

/// What was read, besides the files.
#[derive(Debug)]
pub struct Contents {
    /// The manifest's bytes.
    pub manifest: Vec<u8>,
    /// The totals of the records before it.
    pub totals: Totals,
    /// The names, for the rules that depend on the manifest's kind.
    pub paths: Paths,
}

/// Reads every record of `from` into `sink`. Its memory grows only with the
/// number of files in the largest tenant ([`Paths`]).
///
/// # Errors
///
/// A [`ReadError`]; what the sink took until then is not a backup.
pub fn read(from: &mut dyn RecordIn, sink: &mut dyn Sink) -> Result<Contents, ReadError> {
    let mut reader = Reader::default();
    let manifest = loop {
        if let Some(manifest) = reader.record(from, sink)? {
            break manifest;
        }
    };
    if fill(from, &mut [0]).map_err(ReadError::Stream)? != 0 {
        return Err(ReadError::AfterManifest);
    }
    Ok(Contents {
        manifest,
        totals: reader.tally.totals(),
        paths: reader.paths,
    })
}

/// Reads records one at a time.
#[derive(Debug)]
pub(super) struct Reader {
    tally: Tally,
    paths: Paths,
    buffer: Vec<u8>,
}

impl Default for Reader {
    fn default() -> Reader {
        Reader {
            tally: Tally::default(),
            paths: Paths::default(),
            buffer: vec![0; BLOCK_MAX],
        }
    }
}

impl Reader {
    /// Reads one record into `sink`, and answers the bytes of the manifest
    /// when it is that.
    pub(super) fn record(
        &mut self,
        from: &mut dyn RecordIn,
        sink: &mut dyn Sink,
    ) -> Result<Option<Vec<u8>>, ReadError> {
        from.record_begins().map_err(ReadError::Stream)?;
        match take::<1>(from)?[0] {
            FILE => {
                let path = path(from)?;
                self.paths.file(&path).map_err(ReadError::Path)?;
                sink.begin(&path).map_err(ReadError::Sink)?;
                let (mut size, mut hash) = (0u64, Sha384::new());
                loop {
                    let n = u32::from_be_bytes(take(from)?) as usize;
                    if n == 0 {
                        break;
                    }
                    let block = self.buffer.get_mut(..n).ok_or(ReadError::TooLong)?;
                    from.read_exact(block).map_err(ReadError::Stream)?;
                    hash.update(block);
                    size += n as u64;
                    sink.data(block).map_err(ReadError::Sink)?;
                }
                let stated = (u64::from_be_bytes(take(from)?), Hex(take(from)?));
                if stated != (size, hash.finish()) {
                    return Err(ReadError::Changed(path));
                }
                sink.end().map_err(ReadError::Sink)?;
                self.tally.file(&path, size, &stated.1);
            }
            DROPPED => {
                let path = path(from)?;
                self.paths.dropped_file(&path).map_err(ReadError::Path)?;
                sink.dropped_file(&path).map_err(ReadError::Sink)?;
                self.tally.dropped(DROPPED, &path);
            }
            DROPPED_TENANT => {
                let path = path(from)?;
                self.paths.dropped_tenant(&path).map_err(ReadError::Path)?;
                sink.dropped_tenant(&path).map_err(ReadError::Sink)?;
                self.tally.dropped(DROPPED_TENANT, &path);
            }
            MANIFEST => {
                let n = u32::from_be_bytes(take(from)?) as usize;
                if n > MANIFEST_MAX {
                    return Err(ReadError::TooLong);
                }
                let mut manifest = vec![0; n];
                from.read_exact(&mut manifest).map_err(ReadError::Stream)?;
                return Ok(Some(manifest));
            }
            kind => return Err(ReadError::Kind(kind)),
        }
        Ok(None)
    }
}

fn take<const N: usize>(from: &mut dyn RecordIn) -> Result<[u8; N], ReadError> {
    let mut bytes = [0; N];
    from.read_exact(&mut bytes).map_err(ReadError::Stream)?;
    Ok(bytes)
}

/// A path as a record holds it; [`Paths`] holds it to the rules.
fn path(from: &mut dyn RecordIn) -> Result<String, ReadError> {
    let n = usize::from(u16::from_be_bytes(take(from)?));
    if n > PATH_MAX {
        return Err(ReadError::Path(Broken::NotAPath));
    }
    let mut bytes = vec![0; n];
    from.read_exact(&mut bytes).map_err(ReadError::Stream)?;
    String::from_utf8(bytes).map_err(|_| ReadError::Path(Broken::NotAPath))
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;
