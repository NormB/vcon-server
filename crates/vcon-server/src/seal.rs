// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Sealed backups: one encrypted, signed stream that the server can make
//! and cannot open (website/content/docs/sealed-backup-format.md).
//!
//! [`stream`] is the stream: [`header`], encrypted chunks, and the end.
//! [`records`] is what the chunks hold: the files, then the manifest;
//! [`paths`] is what the files may be called. [`manifest`] holds the
//! manifest, the signed statement that ends the stream, and the rules
//! between statements; [`journal`] is the server's own record of the
//! statements it made. [`restore`] opens a backup, and [`salvage`] what
//! is left of a damaged one. [`keys`] reads and writes the key files, and
//! [`crypto`] alone names the cryptographic library.

pub mod crypto;
pub mod header;
pub mod journal;
pub mod keys;
pub mod manifest;
pub mod paths;
pub mod records;
pub mod restore;
pub mod salvage;
pub mod stream;

mod digest;
mod json;
#[cfg(test)]
mod sample_tests;

pub use digest::{Hex, Sha384};
