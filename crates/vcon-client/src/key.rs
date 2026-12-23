// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The API key: where it may come from. It is never shown.

use std::fmt;
use std::fs::{File, Metadata};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use zeroize::Zeroizing;

use crate::Error;

/// The most bytes read for a key, far more than one has.
const MAX_LEN: usize = 8192;

/// The mode bits a key file may not have: write for its group, and any
/// access for other users. vcon-server's rule for every secret file.
const REFUSED_BITS: u32 = 0o027;

/// An API key of a vcon-server. Its `Debug` shows nothing of it, and its
/// memory is zeroed when it is dropped.
#[derive(Clone)]
pub struct Key(Zeroizing<String>);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

impl Key {
    /// The key that `text` holds, with white space at either end removed.
    ///
    /// # Errors
    ///
    /// [`Error::Settings`] when it is empty, or holds white space or
    /// anything but printable ASCII.
    pub fn new(text: &str) -> Result<Key, Error> {
        let key = text.trim();
        if key.is_empty() || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(Error::Settings("holds no single token".to_owned()));
        }
        Ok(Key(Zeroizing::new(key.to_owned())))
    }

    /// The key in a file, which must pass the rule vcon-server has for a
    /// secret file: a regular file, owned by this user or by root, that
    /// other users cannot read and its group cannot write.
    ///
    /// # Errors
    ///
    /// [`Error::Settings`], which names the file and what to run.
    pub fn from_file(path: &Path) -> Result<Key, Error> {
        let named = format!("key_file {}", path.display());
        let io = |error: std::io::Error| Error::Settings(format!("{named}: {error}"));
        let refused = |why: String| Error::Settings(format!("{named}: {why}"));
        // Before the open: opening a FIFO would wait for a writer.
        if !std::fs::metadata(path).map_err(io)?.is_file() {
            return Err(refused("not a regular file".to_owned()));
        }
        let file = File::open(path).map_err(io)?;
        // Of the opened file, so the file read is the file checked.
        let meta = file.metadata().map_err(io)?;
        private(&meta, path).map_err(refused)?;
        read(file, &named)
    }

    /// The key that can be read from the open file descriptor `number`, for
    /// a caller that has it from a secret store and writes no file. It must
    /// be 3 or more: the first three are standard input, output and error.
    ///
    /// # Errors
    ///
    /// [`Error::Settings`] when the descriptor is not open or holds no key.
    pub fn from_descriptor(number: u32) -> Result<Key, Error> {
        let named = format!("key descriptor {number}");
        if number < 3 {
            return Err(Error::Settings(format!("{named}: give 3 or more")));
        }
        let file = File::open(format!("/dev/fd/{number}"))
            .map_err(|error| Error::Settings(format!("{named}: {error}")))?;
        read(file, &named)
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

/// Whether a file, by the metadata of the opened one, is a regular file that
/// no other user can read or change.
///
/// # Errors
///
/// Why not, and what to run.
pub(crate) fn private(meta: &Metadata, path: &Path) -> Result<(), String> {
    if !meta.is_file() {
        return Err("not a regular file".to_owned());
    }
    let me = rustix::process::geteuid().as_raw();
    judge(meta.mode(), meta.uid(), me, path)
}

/// Why a file of this mode and owner may not hold a key for the user `me`.
fn judge(mode: u32, owner: u32, me: u32, path: &Path) -> Result<(), String> {
    let file = path.display();
    if owner != me && owner != 0 && me != 0 {
        return Err(format!(
            "the file is owned by another user, not by the user this runs as (uid {me}) or \
             root; run `chown {me} {file}` (or `chown root`)"
        ));
    }
    if mode & REFUSED_BITS != 0 {
        return Err(format!(
            "other users may read or change the file (mode {:04o}); run `chmod 600 {file}`, or \
             `chmod 640 {file}` for a group that only reads it",
            mode & 0o7777
        ));
    }
    Ok(())
}

fn read(mut file: File, named: &str) -> Result<Key, Error> {
    let refused = |why: &str| Error::Settings(format!("{named}: {why}"));
    // Its full size from the start, so that no copy is left behind.
    let mut bytes = Zeroizing::new(vec![0; MAX_LEN]);
    let mut len = 0;
    while len < MAX_LEN {
        match file.read(&mut bytes[len..]) {
            Ok(0) => break,
            Ok(read) => len += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(refused(&error.to_string())),
        }
    }
    let text = std::str::from_utf8(&bytes[..len]).unwrap_or_default();
    Key::new(text).map_err(|error| refused(&error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 1000;

    fn judged(mode: u32, owner: u32, me: u32) -> Result<(), String> {
        judge(mode, owner, me, Path::new("k"))
    }

    #[test]
    fn a_private_file_of_this_user_or_of_root_passes() {
        for (mode, owner, me) in [
            (0o100_600, ME, ME),
            (0o100_400, ME, ME),
            (0o100_640, 0, ME),
            (0o100_600, ME, 0),
        ] {
            assert_eq!(judged(mode, owner, me), Ok(()), "mode {mode:o} of {owner}");
        }
    }

    #[test]
    fn a_file_that_others_can_read_or_a_group_can_write_is_refused() {
        for mode in [0o644, 0o604, 0o660, 0o620, 0o602, 0o601] {
            let why = judged(mode, ME, ME).expect_err("refused");
            assert!(
                why.contains(&format!("(mode {mode:04o})")) && why.contains("chmod 600 k"),
                "it names the mode and the fix: {why}"
            );
        }
    }

    #[test]
    fn a_file_of_another_user_is_refused_before_its_mode() {
        let why = judged(0o644, 1234, ME).expect_err("refused");
        assert!(why.contains("chown 1000 k"), "it names the fix: {why}");
    }

    #[test]
    fn a_key_is_trimmed_and_is_one_word() {
        let key = Key::new(" vcs_ab \n").expect("one word");
        assert!(key.expose() == "vcs_ab", "white space around it is removed");
        for text in ["", " \n", "a b", "a\nb", "a\u{e9}"] {
            assert!(Key::new(text).is_err(), "case {text:?} is no key");
        }
    }

    #[test]
    fn debug_shows_nothing_of_the_key() {
        let key = Key::new("vcs_ab").expect("one word");
        assert!(format!("{key:?} {key:#?}") == "Key(..) Key(..)", "redacted");
    }

    #[test]
    fn the_standard_descriptors_are_refused() {
        for number in 0..3 {
            assert!(
                Key::from_descriptor(number).is_err(),
                "descriptor {number} is refused"
            );
        }
    }
}
