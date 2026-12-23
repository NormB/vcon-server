// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The hashes of a build without a cryptographic library, from `sha2`.

use sha2::{Digest, Sha256, Sha384, Sha512};

use super::Hash;

pub(crate) fn hash(algorithm: Hash, content: &[u8]) -> Vec<u8> {
    match algorithm {
        Hash::Sha256 => Sha256::digest(content).to_vec(),
        Hash::Sha384 => Sha384::digest(content).to_vec(),
        Hash::Sha512 => Sha512::digest(content).to_vec(),
    }
}
