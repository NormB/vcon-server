// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The journal: which bytes a server has confirmed, so that a run that was
//! stopped does not send them again.
//!
//! A text file. Its first line names the server and the tenant; each
//! further line is one confirmed vCon. Lines are only added.

use std::collections::HashMap;
use std::fmt;
#[cfg(feature = "cli")]
use std::fs::Metadata;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use crate::Stored;
use crate::http::is_version;
use crate::key::private;

/// The SHA-256 of the bytes of a vCon.
pub(crate) type Digest = [u8; 32];

/// The SHA-256 of `bytes`.
pub(crate) fn digest(bytes: &[u8]) -> Digest {
    Sha256::digest(bytes).into()
}

/// `bytes` as lower-case hexadecimal digits.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// The digest that 64 hexadecimal digits write.
fn unhex(text: &str) -> Option<Digest> {
    let mut out = [0; 32];
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).ok()?;
    }
    Some(out)
}

/// The first line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Head {
    #[serde(rename = "vcon-client-journal")]
    format: u32,
    url: String,
    tenant: String,
}

/// Each further line.
#[derive(Serialize, Deserialize)]
struct Line {
    sha256: String,
    uuid: Option<Uuid>,
    version: String,
    file: String,
}

/// What a journal says about some bytes. It is kept small, since a journal
/// can have a million lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Confirmed {
    uuid: Option<Uuid>,
    version: u128,
}

impl Confirmed {
    /// The uuid the server filed them under, when it is known.
    #[must_use]
    pub fn uuid(&self) -> Option<Uuid> {
        self.uuid
    }

    /// The version the server gave them.
    #[must_use]
    pub fn version(&self) -> String {
        format!("{:032x}", self.version)
    }
}

/// Why a journal cannot be used.
#[derive(Debug)]
#[non_exhaustive]
pub enum JournalError {
    /// It could not be read or written.
    Io(PathBuf, std::io::Error),
    /// It is no journal, is of another server or tenant, or is in use.
    Unusable(PathBuf, String),
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalError::Io(path, _) => write!(f, "journal {}", path.display()),
            JournalError::Unusable(path, why) => write!(f, "journal {}: {why}", path.display()),
        }
    }
}

impl std::error::Error for JournalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            JournalError::Io(_, error) => Some(error),
            JournalError::Unusable(..) => None,
        }
    }
}

/// What a journal file holds.
#[derive(Debug)]
pub struct Records {
    head: Option<Head>,
    confirmed: HashMap<Digest, Confirmed>,
    /// Where the last whole line ends.
    whole: u64,
}

impl Records {
    /// Reads the journal at `path`, and leaves it as it is.
    ///
    /// # Errors
    ///
    /// [`JournalError`] when it cannot be read or is no journal.
    pub fn read(path: &Path) -> Result<Records, JournalError> {
        let file = File::open(path).map_err(|error| JournalError::Io(path.to_owned(), error))?;
        check_private(&file, path)?;
        let records = Records::from_file(&file, path)?;
        if records.head.is_none() {
            return Err(unusable(path, "it is empty"));
        }
        Ok(records)
    }

    fn from_file(file: &File, path: &Path) -> Result<Records, JournalError> {
        let mut reader = BufReader::new(file);
        let mut records = Records {
            head: None,
            confirmed: HashMap::new(),
            whole: 0,
        };
        let mut line = Vec::new();
        let mut number = 0_u64;
        loop {
            line.clear();
            let read = reader
                .read_until(b'\n', &mut line)
                .map_err(|error| JournalError::Io(path.to_owned(), error))?;
            // A last line without its end was cut by a crash. Its vCon is
            // sent again, which is safe.
            if line.last() != Some(&b'\n') {
                return Ok(records);
            }
            number += 1;
            records
                .take(&line)
                .ok_or_else(|| unusable(path, &format!("line {number} is not one of a journal")))?;
            records.whole += read as u64;
        }
    }

    fn take(&mut self, line: &[u8]) -> Option<()> {
        if self.head.is_none() {
            let head: Head = serde_json::from_slice(line).ok()?;
            self.head = (head.format == 1).then_some(head);
            return self.head.as_ref().map(|_| ());
        }
        let line: Line = serde_json::from_slice(line).ok()?;
        let version = u128::from_str_radix(Some(&line.version).filter(|v| is_version(v))?, 16);
        self.confirmed.insert(
            unhex(&line.sha256)?,
            Confirmed {
                uuid: line.uuid,
                version: version.ok()?,
            },
        );
        Some(())
    }

    /// What the server confirmed for these bytes.
    #[must_use]
    pub fn get(&self, vcon: &[u8]) -> Option<Confirmed> {
        self.of(&digest(vcon))
    }

    pub(crate) fn of(&self, digest: &Digest) -> Option<Confirmed> {
        self.confirmed.get(digest).copied()
    }

    /// Whether it is a journal of this server and this tenant.
    #[must_use]
    pub fn is_of(&self, url: &str, tenant: &str) -> bool {
        self.head
            .as_ref()
            .is_some_and(|head| head.url == url && head.tenant == tenant)
    }
}

/// A journal open for adding. One program at a time can have it open.
#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
    file: File,
    records: Records,
}

impl Journal {
    /// Opens the journal at `path` for a server and a tenant, or makes it,
    /// for its owner only. A last line that a crash cut is removed.
    ///
    /// # Errors
    ///
    /// [`JournalError`] when it cannot be opened, is no journal, is of
    /// another server or tenant, or is open in another program.
    pub fn open(path: &Path, url: &str, tenant: &str) -> Result<Journal, JournalError> {
        let io = |error| JournalError::Io(path.to_owned(), error);
        let mut file = OpenOptions::new()
            .read(true)
            // Each line goes to the end, whatever else was added.
            .append(true)
            .create(true)
            .mode(0o600)
            .open(path)
            .map_err(io)?;
        check_private(&file, path)?;
        file.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => unusable(path, "another program is using it"),
            TryLockError::Error(error) => io(error),
        })?;
        let records = Records::from_file(&file, path)?;
        if records.head.is_some() && !records.is_of(url, tenant) {
            return Err(unusable(
                path,
                "it is of another server or tenant; give this one a journal of its own",
            ));
        }
        let mut cut = Vec::new();
        file.seek(SeekFrom::Start(records.whole)).map_err(io)?;
        std::io::Read::read_to_end(&mut std::io::Read::take(&file, 1 << 16), &mut cut)
            .map_err(io)?;
        // A file without one whole line is only ours when it starts as a
        // journal does.
        if records.head.is_none()
            && !cut.is_empty()
            && !cut.starts_with(b"{\"vcon-client-journal\"")
        {
            return Err(unusable(path, "it is no journal"));
        }
        if !cut.is_empty() {
            file.set_len(records.whole).map_err(io)?;
        }
        let mut journal = Journal {
            path: path.to_owned(),
            file,
            records,
        };
        if journal.records.head.is_none() {
            let head = Head {
                format: 1,
                url: url.to_owned(),
                tenant: tenant.to_owned(),
            };
            journal.add(&head)?;
            journal.records.head = Some(head);
        }
        Ok(journal)
    }

    /// What the server confirmed for these bytes.
    #[must_use]
    pub fn get(&self, vcon: &[u8]) -> Option<Confirmed> {
        self.of(&digest(vcon))
    }

    pub(crate) fn of(&self, digest: &Digest) -> Option<Confirmed> {
        self.records.of(digest)
    }

    /// The metadata of the file, to tell it from the vCons beside it.
    #[cfg(feature = "cli")]
    pub(crate) fn metadata(&self) -> std::io::Result<Metadata> {
        self.file.metadata()
    }

    /// Adds what the server confirmed for `vcon`. `file` is a name for
    /// people to read.
    ///
    /// # Errors
    ///
    /// [`JournalError::Io`] when it cannot be written.
    pub fn record(&mut self, vcon: &[u8], stored: &Stored, file: &str) -> Result<(), JournalError> {
        self.record_digest(digest(vcon), stored, file)
    }

    pub(crate) fn record_digest(
        &mut self,
        digest: Digest,
        stored: &Stored,
        file: &str,
    ) -> Result<(), JournalError> {
        self.add(&Line {
            sha256: hex(&digest),
            uuid: stored.uuid,
            version: stored.version.clone(),
            file: file.to_owned(),
        })?;
        if let Ok(version) = u128::from_str_radix(&stored.version, 16) {
            let confirmed = Confirmed {
                uuid: stored.uuid,
                version,
            };
            self.records.confirmed.insert(digest, confirmed);
        }
        Ok(())
    }

    /// Writes a line at once, so that a stopped program loses none. It is
    /// not synced: a line that a power failure takes is sent again.
    fn add(&mut self, line: &impl Serialize) -> Result<(), JournalError> {
        let io = |error| JournalError::Io(self.path.clone(), error);
        let mut text = serde_json::to_vec(line).map_err(|error| io(error.into()))?;
        text.push(b'\n');
        self.file.write_all(&text).map_err(io)
    }
}

/// A journal names files and uuids, and says what is not to be sent again,
/// so it is held to the rule for the file of a key.
fn check_private(file: &File, path: &Path) -> Result<(), JournalError> {
    let meta = file
        .metadata()
        .map_err(|error| JournalError::Io(path.to_owned(), error))?;
    private(&meta, path).map_err(|why| unusable(path, &why))
}

fn unusable(path: &Path, why: &str) -> JournalError {
    JournalError::Unusable(path.to_owned(), why.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://vcon.example.com:8443";

    /// Makes a file for its owner only.
    fn written(path: &Path, text: impl AsRef<[u8]>) {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::write(path, text).expect("written");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    }

    fn stored() -> Stored {
        Stored {
            uuid: Some(Uuid::from_u128(7)),
            version: "0f".repeat(16),
            new: true,
            warnings: Vec::new(),
        }
    }

    fn with_one_line(path: &Path) {
        let mut journal = Journal::open(path, URL, "t1").expect("made");
        journal
            .record(b"one", &stored(), "one.vcon")
            .expect("written");
    }

    #[test]
    fn what_was_confirmed_is_there_when_it_is_opened_again() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("j");
        with_one_line(&path);
        let journal = Journal::open(&path, URL, "t1").expect("opened again");
        let found = journal.get(b"one").expect("confirmed");
        assert_eq!(
            (found.uuid(), found.version()),
            (stored().uuid, stored().version),
            "as it was recorded"
        );
        assert_eq!(journal.get(b"two"), None, "other bytes are not");
    }

    #[test]
    fn a_line_that_a_crash_cut_is_dropped_and_the_next_one_is_whole() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("j");
        with_one_line(&path);
        let whole = std::fs::read(&path).expect("reads");
        let mut cut = whole.clone();
        cut.extend_from_slice(&whole[whole.len() - 90..whole.len() - 40]);
        written(&path, &cut);
        let mut journal = Journal::open(&path, URL, "t1").expect("opened");
        assert!(journal.get(b"one").is_some(), "the whole line holds");
        journal
            .record(b"two", &stored(), "two.vcon")
            .expect("written");
        drop(journal);
        let records = Records::read(&path).expect("every line is whole");
        assert!(records.get(b"two").is_some(), "the new line, too");
    }

    #[test]
    fn a_first_line_that_a_crash_cut_is_written_again() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("j");
        written(&path, "{\"vcon-client-journal\":1,\"ur");
        with_one_line(&path);
        assert!(
            Records::read(&path).expect("reads").is_of(URL, "t1"),
            "it names the server and the tenant"
        );
    }

    #[test]
    fn a_journal_of_another_server_or_tenant_is_refused() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("j");
        with_one_line(&path);
        for (url, tenant) in [(URL, "t2"), ("https://other.example.com", "t1")] {
            let why = Journal::open(&path, url, tenant)
                .expect_err("refused")
                .to_string();
            assert!(
                why.contains("another server or tenant"),
                "it says so: {why}"
            );
        }
    }

    #[test]
    fn a_file_that_is_no_journal_is_refused_and_left_as_it_is() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("j");
        for text in [
            "notes",
            "notes\n",
            "{\"vcon-client-journal\":2,\"url\":\"\",\"tenant\":\"\"}\n",
        ] {
            written(&path, text);
            assert!(Journal::open(&path, URL, "t1").is_err(), "{text:?}");
            assert_eq!(
                std::fs::read_to_string(&path).expect("reads"),
                text,
                "nothing was written over"
            );
        }
    }

    #[test]
    fn a_damaged_line_in_the_middle_is_named() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("j");
        with_one_line(&path);
        let mut file = OpenOptions::new().append(true).open(&path).expect("opens");
        file.write_all(b"\0\0\0\n").expect("written");
        let why = Records::read(&path).expect_err("refused").to_string();
        assert!(why.contains("line 3"), "the line is named: {why}");
    }

    #[test]
    fn a_line_that_another_program_added_is_not_written_over() {
        // Where the lock is not kept, as on some network file systems.
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("j");
        let mut journal = Journal::open(&path, URL, "t1").expect("made");
        let mut other = OpenOptions::new().append(true).open(&path).expect("opens");
        let line = Line {
            sha256: hex(&digest(b"other")),
            uuid: None,
            version: stored().version,
            file: String::new(),
        };
        let line = serde_json::to_string(&line).expect("JSON") + "\n";
        other.write_all(line.as_bytes()).expect("written");
        journal
            .record(b"one", &stored(), "one.vcon")
            .expect("written");
        let records = Records::read(&path).expect("every line is whole");
        for bytes in [&b"other"[..], b"one"] {
            assert!(records.get(bytes).is_some(), "both are there");
        }
    }

    #[test]
    fn a_journal_that_others_can_change_or_read_is_refused() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("j");
        with_one_line(&path);
        for mode in [0o666, 0o660, 0o644] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
            let why = Journal::open(&path, URL, "t1")
                .expect_err("refused")
                .to_string();
            assert!(why.contains("chmod 600"), "it names the fix: {why}");
            assert!(Records::read(&path).is_err(), "nor is it compared with");
        }
    }

    #[test]
    fn a_device_is_no_journal() {
        assert!(
            Journal::open(Path::new("/dev/null"), URL, "t1").is_err(),
            "refused"
        );
    }

    #[test]
    fn two_programs_cannot_have_it_open() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("j");
        let first = Journal::open(&path, URL, "t1").expect("opened");
        let why = Journal::open(&path, URL, "t1")
            .expect_err("refused")
            .to_string();
        assert!(why.contains("another program"), "it says why: {why}");
        drop(first);
        assert!(Journal::open(&path, URL, "t1").is_ok(), "then it is free");
    }
}
