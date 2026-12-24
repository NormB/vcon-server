// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The vCons a command is given: files, the vCon files of a folder, or
//! standard input. One is in memory at a time, and a folder's names are
//! read as they are needed.

use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use super::report::{Exit, Failure};

/// The endings of the files that are taken from a folder.
const ENDINGS: [&str; 4] = [".vcon", ".json", ".vcon.gz", ".json.gz"];

/// The path that names standard input.
const STDIN: &str = "-";

/// The vCons at the paths of a command line.
pub(crate) struct Inputs<'a> {
    paths: &'a [PathBuf],
    max_size: u64,
    /// The journal, which may be in a folder of vCons and is none.
    journal: Option<Metadata>,
}

/// What was passed over or could not be read.
#[derive(Default)]
pub(crate) struct Skipped {
    /// The entries of folders that are no vCon files.
    pub(crate) ignored: u64,
    /// The files that could not be read.
    pub(crate) unreadable: u64,
}

/// One vCon file.
pub(crate) enum Input<'a> {
    /// Its bytes.
    Read(&'a [u8]),
    /// It is longer than the limit.
    TooLong,
    /// It could not be read.
    Unreadable(io::Error),
}

impl<'a> Inputs<'a> {
    /// The vCons at `paths`, of at most `max_size` bytes each.
    pub(crate) fn new(paths: &'a [PathBuf], max_size: u64) -> Result<Inputs<'a>, Failure> {
        if paths.iter().filter(|path| is_stdin(path)).count() > 1 {
            return Err(Failure::new(Exit::Settings, "give - only once"));
        }
        Ok(Inputs {
            paths,
            max_size,
            journal: None,
        })
    }

    /// Passes over the file with this metadata in a folder.
    pub(crate) fn without(&mut self, journal: Metadata) {
        self.journal = Some(journal);
    }

    fn is_journal(&self, path: &Path) -> bool {
        self.journal.as_ref().is_some_and(|journal| {
            std::fs::metadata(path)
                .is_ok_and(|file| (file.dev(), file.ino()) == (journal.dev(), journal.ino()))
        })
    }

    /// Gives each vCon and its name to `each`, until that fails.
    pub(crate) fn each(
        &self,
        skipped: &mut Skipped,
        mut each: impl FnMut(&str, Input<'_>) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let mut buffer = Vec::new();
        for path in self.paths {
            if is_stdin(path) {
                let read = self.read(&mut io::stdin(), &mut buffer);
                give(STDIN, read, &buffer, skipped, &mut each)?;
            } else if path.is_dir() {
                let folder = |error: io::Error| {
                    Failure::new(Exit::File, format!("{}: {error}", path.display()))
                };
                for entry in std::fs::read_dir(path).map_err(folder)? {
                    let entry = entry.map_err(folder)?.path();
                    if is_vcon_file(&entry) && !self.is_journal(&entry) {
                        self.file(&entry, &mut buffer, skipped, &mut each)?;
                    } else {
                        skipped.ignored += 1;
                    }
                }
            } else {
                self.file(path, &mut buffer, skipped, &mut each)?;
            }
        }
        Ok(())
    }

    fn file(
        &self,
        path: &Path,
        buffer: &mut Vec<u8>,
        skipped: &mut Skipped,
        each: &mut impl FnMut(&str, Input<'_>) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let read = File::open(path).and_then(|mut file| self.read(&mut file, buffer));
        give(&path.display().to_string(), read, buffer, skipped, each)
    }

    /// Reads `source` into `buffer`; false when it is longer than the limit.
    fn read(&self, source: &mut impl Read, buffer: &mut Vec<u8>) -> io::Result<bool> {
        buffer.clear();
        source
            .take(self.max_size.saturating_add(1))
            .read_to_end(buffer)?;
        Ok(buffer.len() as u64 <= self.max_size)
    }
}

fn give(
    name: &str,
    read: io::Result<bool>,
    buffer: &[u8],
    skipped: &mut Skipped,
    each: &mut impl FnMut(&str, Input<'_>) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let input = match read {
        Ok(true) => Input::Read(buffer),
        Ok(false) => Input::TooLong,
        Err(error) => {
            skipped.unreadable += 1;
            Input::Unreadable(error)
        }
    };
    each(name, input)
}

/// Whether one of `paths` is standard input, which cannot be read again.
pub(crate) fn have_stdin(paths: &[PathBuf]) -> bool {
    paths.iter().any(|path| is_stdin(path))
}

fn is_stdin(path: &Path) -> bool {
    path.as_os_str() == STDIN
}

/// Whether an entry of a folder is taken: a file, by its name, that is not
/// hidden. A program that is still writing one hides it.
fn is_vcon_file(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    !name.starts_with('.') && ENDINGS.iter().any(|end| name.ends_with(end)) && path.is_file()
}
