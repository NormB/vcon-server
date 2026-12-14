// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The API keys a run sends with: one key file for one tenant, or a
//! directory of key files, one tenant each, read in file-name order. vCon
//! `i` goes to tenant `i` mod the number of keys, and a read of it is sent
//! with the same key, so it reads its own tenant's vCon.

use std::fmt;
use std::path::PathBuf;

/// Where the run's API keys are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keys {
    /// One key file (`--key-file`): one tenant.
    File(PathBuf),
    /// A directory of key files (`--key-dir`): one tenant each.
    Dir(PathBuf),
}

/// Why the keys could not be read.
#[derive(Debug)]
pub enum KeyError {
    /// A file or the directory could not be read.
    Io(PathBuf, std::io::Error),
    /// The directory holds no key file.
    Empty(PathBuf),
    /// A key file holds only white space.
    Blank(PathBuf),
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyError::Io(path, error) => write!(f, "{}: {error}", path.display()),
            KeyError::Empty(path) => write!(f, "{}: no key file in it", path.display()),
            KeyError::Blank(path) => write!(f, "{}: the key file is blank", path.display()),
        }
    }
}

impl std::error::Error for KeyError {}

/// The keys, each trimmed, in file-name order for a directory; its
/// entries that are not files are skipped.
///
/// # Errors
///
/// A [`KeyError`] for the first file or directory that cannot be read, an
/// empty directory, or a blank key file.
pub fn read_keys(keys: &Keys) -> Result<Vec<String>, KeyError> {
    let files = match keys {
        Keys::File(path) => vec![path.clone()],
        Keys::Dir(dir) => {
            let io = |e| KeyError::Io(dir.clone(), e);
            let mut files = Vec::new();
            for entry in std::fs::read_dir(dir).map_err(io)? {
                let entry = entry.map_err(io)?;
                if entry.file_type().map_err(io)?.is_file() {
                    files.push(entry.path());
                }
            }
            if files.is_empty() {
                return Err(KeyError::Empty(dir.clone()));
            }
            files.sort();
            files
        }
    };
    files
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).map_err(|e| KeyError::Io(path.clone(), e))?;
            let key = text.trim();
            if key.is_empty() {
                Err(KeyError::Blank(path))
            } else {
                Ok(key.to_owned())
            }
        })
        .collect()
}

/// The tenant, by its key's place, that vCon `index` goes to among
/// `tenants`; 0 when there are none.
#[must_use]
pub fn tenant_of(index: u64, tenants: usize) -> usize {
    u64::try_from(tenants)
        .ok()
        .and_then(|n| index.checked_rem(n))
        .and_then(|t| usize::try_from(t).ok())
        .unwrap_or(0)
}
