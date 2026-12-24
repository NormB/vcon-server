// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The journal: every number given to a sealed backup and every statement
//! made, one JSON line each, in [`FILE`] beside the signing key. It is
//! outside the data directory, so a restore does not take it back, and the
//! numbers of a series never run backwards. It is not named for the key, so
//! that a new signing key beside the old one goes on with it.
//!
//! A number is written, and synced, before its backup begins; the statement
//! before it is given out. The open journal holds a lock, so one sealed
//! backup runs at a time.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::digest::Hex;
use super::manifest::{History, Last, Previous, Refused, Root, Statement};

/// The journal's name, in the signing key's directory.
pub const FILE: &str = "backup-journal.jsonl";
/// The `format` of the receipt this build writes and reads.
pub const RECEIPT_FORMAT: &str = "vcon-server.backup-receipt/1";

/// A signed statement kept apart from its backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    /// [`RECEIPT_FORMAT`].
    pub format: String,
    /// The statement's text, byte for byte as it is signed.
    pub statement: String,
    /// The signature, in base64.
    #[serde(with = "in_base64")]
    pub signature: Vec<u8>,
}

mod in_base64 {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde::{Deserialize as _, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&STANDARD.encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(from)?;
        STANDARD
            .decode(text)
            .map_err(|_| serde::de::Error::custom("not base64"))
    }
}

/// A line of the journal.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Line {
    /// The number was given to a backup that is about to begin.
    Reserved {
        /// The series.
        series: Hex<16>,
        /// The number.
        number: u64,
    },
    /// The backup was finished.
    Made(Receipt),
}

/// Why the journal cannot be used.
#[derive(Debug)]
pub enum JournalError {
    /// It could not be read, written or synced.
    Io(PathBuf, io::Error),
    /// Another sealed backup holds it.
    Busy(PathBuf),
    /// A line is not one this build writes.
    Line(PathBuf, usize, String),
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalError::Io(path, e) => write!(f, "the journal {}: {e}", path.display()),
            JournalError::Busy(path) => write!(
                f,
                "another sealed backup is running: it holds the journal {}",
                path.display()
            ),
            JournalError::Line(path, n, why) => write!(
                f,
                "line {n} of the journal {} cannot be read: {why}; put back a copy, or move the \
                 file away to begin a new series",
                path.display()
            ),
        }
    }
}

/// The number for the next backup, and how it follows the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Next {
    /// The series.
    pub series: Hex<16>,
    /// The number, not used before.
    pub number: u64,
    /// The finished backup before it.
    pub previous: Option<Previous>,
    /// How the journal and the admin log agreed.
    pub history: History,
}

/// The journal, open and locked.
#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
    file: File,
    /// The series, and the highest number given in it.
    reserved: Option<(Hex<16>, u64)>,
    made: Vec<(Statement, Receipt)>,
}

impl Journal {
    /// The journal's place for the signing key at `key`.
    #[must_use]
    pub fn beside(key: &Path) -> PathBuf {
        key.with_file_name(FILE)
    }

    /// Opens the journal at `path`, made if missing, and locks it. A last
    /// line without its end is what a crash left of a write that nothing
    /// was given out for: it is taken off.
    ///
    /// # Errors
    ///
    /// A [`JournalError`].
    pub fn open(path: &Path) -> Result<Journal, JournalError> {
        let io = |e| JournalError::Io(path.to_owned(), e);
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(crate::fs::FILE_MODE)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
            .map_err(io)?;
        // SAFETY: the descriptor is this open file's, and flock takes only
        // it and flags.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let e = io::Error::last_os_error();
            return Err(match e.kind() {
                io::ErrorKind::WouldBlock => JournalError::Busy(path.to_owned()),
                _ => io(e),
            });
        }
        let mut text = Vec::new();
        file.read_to_end(&mut text).map_err(io)?;
        let whole = text.iter().rposition(|&b| b == b'\n').map_or(0, |n| n + 1);
        if whole < text.len() {
            file.set_len(whole as u64).map_err(io)?;
            file.sync_all().map_err(io)?;
        }
        if whole == 0 {
            // A new file survives a crash once its directory is synced.
            let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
            File::open(parent.unwrap_or(Path::new(".")))
                .and_then(|dir| dir.sync_all())
                .map_err(io)?;
        }
        let mut journal = Journal {
            path: path.to_owned(),
            file,
            reserved: None,
            made: Vec::new(),
        };
        for (n, line) in text[..whole].split_inclusive(|&b| b == b'\n').enumerate() {
            journal
                .take(line)
                .map_err(|why| JournalError::Line(path.to_owned(), n + 1, why))?;
        }
        Ok(journal)
    }

    fn take(&mut self, line: &[u8]) -> Result<(), String> {
        match serde_json::from_slice(line).map_err(|e| e.to_string())? {
            Line::Reserved { series, number } => self.reserved = Some((series, number)),
            Line::Made(receipt) => {
                let statement = receipt.read().map_err(|e| e.to_string())?;
                self.made.push((statement, receipt));
            }
        }
        Ok(())
    }

    /// The statement made last in the series.
    fn last(&self) -> Option<Last> {
        let series = self.reserved?.0;
        let (statement, receipt) = self.made.last()?;
        (statement.place.series == series)
            .then(|| Last::of(&statement.place, receipt.statement.as_bytes()))
    }

    /// Gives the next backup its number, synced before this returns. `log`
    /// is the backup the admin log names last, and `fresh` the id of a new
    /// series, taken when the journal holds none or is behind the log.
    ///
    /// # Errors
    ///
    /// A [`JournalError`]; the number is then not given.
    pub fn reserve(&mut self, log: Option<Last>, fresh: Hex<16>) -> Result<Next, JournalError> {
        let new_series = Next {
            series: fresh,
            number: 1,
            previous: None,
            history: History::First,
        };
        let next = match self.reserved {
            None => new_series,
            Some((series, reserved)) => {
                let mine = self.last().map(|last| last.backup);
                let logged = log.filter(|l| l.series == series).map(|l| l.backup);
                let last_known = mine.map_or(0, |m| m.number);
                if logged.is_some_and(|l| l.number > last_known) {
                    // The journal is an older copy put back: which numbers
                    // it lost is not known, and one given twice would look
                    // like a fork.
                    new_series
                } else {
                    Next {
                        series,
                        number: reserved + 1,
                        previous: mine,
                        history: match mine {
                            None => History::First,
                            Some(_) if mine == logged => History::Continues,
                            Some(_) => History::LogBehind,
                        },
                    }
                }
            }
        };
        let Next { series, number, .. } = next;
        self.write(&Line::Reserved { series, number })?;
        self.reserved = Some((series, number));
        Ok(next)
    }

    /// Keeps the statement of a finished backup, synced before this
    /// returns.
    ///
    /// # Errors
    ///
    /// A [`JournalError`]; the statement must then not be given out.
    ///
    /// # Panics
    ///
    /// If `receipt` holds no statement: the caller made it.
    pub fn made(&mut self, receipt: Receipt) -> Result<(), JournalError> {
        let statement = receipt.read().expect("a statement this server made");
        let line = Line::Made(receipt);
        self.write(&line)?;
        if let Line::Made(receipt) = line {
            self.made.push((statement, receipt));
        }
        Ok(())
    }

    fn write(&mut self, line: &Line) -> Result<(), JournalError> {
        let mut text = serde_json::to_vec(line).expect("text and numbers are always JSON");
        text.push(b'\n');
        self.file
            .write_all(&text)
            .and_then(|()| self.file.sync_data())
            .map_err(|e| JournalError::Io(self.path.clone(), e))
    }

    /// The statements of every backup that needs `root`, oldest first: what
    /// destroying that key makes unreadable, as far as this journal goes
    /// back ([`Journal::begins`]). A backup needs a transit key whatever its
    /// versions. One made of files names no root key, and may hold what
    /// needs this one, such as an old plain backup: it is among them.
    pub fn needing<'a>(&'a self, root: &'a Root) -> impl Iterator<Item = &'a Statement> {
        self.made.iter().map(|(s, _)| s).filter(move |s| {
            s.root.as_ref().is_none_or(|r| {
                (&r.backend, &r.key, &r.mount) == (&root.backend, &root.key, &root.mount)
            })
        })
    }
}

impl Journal {
    /// The statement of the oldest backup the journal knows. One before it,
    /// under a journal that was lost, is on no list this journal gives.
    #[must_use]
    pub fn begins(&self) -> Option<&Statement> {
        self.made.first().map(|(statement, _)| statement)
    }
}

impl Drop for Journal {
    /// A child process that is being started has every descriptor of this one
    /// until it runs its program: closing the file here would leave it locked
    /// until then.
    fn drop(&mut self) {
        // SAFETY: the descriptor is this open file's, and flock takes only
        // it and flags.
        unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_UN) };
    }
}

impl Receipt {
    /// The receipt of the statement `bytes` signed with `signature`.
    ///
    /// # Panics
    ///
    /// If `bytes` is not text: a statement is JSON.
    #[must_use]
    pub fn new(bytes: Vec<u8>, signature: Vec<u8>) -> Receipt {
        Receipt {
            format: RECEIPT_FORMAT.to_owned(),
            statement: String::from_utf8(bytes).expect("JSON is text"),
            signature,
        }
    }

    /// The statement, whose signature is not checked here.
    ///
    /// # Errors
    ///
    /// [`Refused`].
    pub fn read(&self) -> Result<Statement, Refused> {
        if self.format != RECEIPT_FORMAT {
            return Err(Refused::Format("receipt", self.format.clone()));
        }
        Statement::parse(self.statement.as_bytes())
    }
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
