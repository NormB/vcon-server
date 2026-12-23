// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The one place of the server that calls a cryptographic library, but for
//! SQLCipher, which has its own, and the AWS SDK, which signs its requests
//! itself. A test (`tests/crypto_seam.rs`) refuses a library's name in any
//! other file, tests aside. The `vcon` crate has a seam of its own, for the
//! hashes and the signed and encrypted forms of a vCon.
//!
//! A backend is a module with these items:
//!
//! ```text
//! struct Sha256;                 // Send
//! Sha256::new() -> Sha256;
//! Sha256::update(&mut self, part: &[u8]);
//! Sha256::finish(self) -> [u8; 32];
//! fn hmac_sha256(key: &[u8], value: &[u8]) -> [u8; 32];
//! fn hkdf_sha256(salt: &[u8], ikm: &[u8], info: &[u8], out: &mut [u8]);
//! fn random(out: &mut [u8]);
//! fn same(one: &[u8], other: &[u8]) -> bool;
//! fn seal(key: &[u8], ad: &[u8], in_out: &mut [u8]) -> ([u8; NONCE_LEN], [u8; TAG_LEN]);
//! fn open(key: &[u8], nonce: &[u8; NONCE_LEN], ad: &[u8], in_out: &mut [u8])
//!     -> Result<usize, Refused>;
//! struct Ed25519Key;             // Send, Sync, erased when dropped
//! Ed25519Key::from_seed(seed: &[u8; 32]) -> Ed25519Key;
//! Ed25519Key::public(&self) -> [u8; 32];
//! Ed25519Key::sign(&self, message: &[u8]) -> [u8; 64];
//! fn verify(key: PublicKey<'_>, message: &[u8], signature: &[u8]) -> bool;
//! mod tls;                       // cipher_suite, kx_group, default_provider
//! ```
//!
//! A key of `seal` and `open` is 32 bytes.
//!
//! `seal` answers the nonce it made. No call takes a nonce for encryption:
//! SP 800-38D asks that a nonce never comes twice under one key, and a
//! library that makes it itself is where that is held.
//!
//! A call without a `Result` cannot fail on input the server gives it. A
//! library that fails all the same is broken, or has no random numbers, and
//! to go on would be wrong: the call panics or ends the process.

#[path = "crypto/aws_lc.rs"]
mod backend;

pub(crate) use backend::{
    Ed25519Key, Sha256, hkdf_sha256, hmac_sha256, open, random, same, seal, tls, verify,
};

/// The bytes of an AES-GCM nonce: the 96 bits of SP 800-38D 8.2.2.
pub(crate) const NONCE_LEN: usize = 12;
/// The bytes of an AES-GCM tag.
pub(crate) const TAG_LEN: usize = 16;

/// AES-256-GCM did not open. It says no more, so a caller cannot tell which
/// part was wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refused;

/// A public key and the one algorithm it verifies with. Its numbers were
/// checked by `signature.rs`, by rules of ours, where libraries differ.
#[derive(Debug, Clone, Copy)]
pub(crate) enum PublicKey<'a> {
    /// RSASSA-PKCS1-v1_5 with SHA-256, a modulus of 2048 to 8192 bits: the
    /// modulus and the exponent, big-endian with no leading zero.
    Rs256 { n: &'a [u8], e: &'a [u8] },
    /// ECDSA on P-256 with SHA-256, the signature as r and s: the
    /// uncompressed point.
    Es256(&'a [u8]),
    /// ECDSA on P-384 with SHA-384, the signature as r and s: the
    /// uncompressed point.
    Es384(&'a [u8]),
    /// Ed25519: the 32 bytes of the key.
    Ed25519(&'a [u8]),
}

/// The SHA-256 of `bytes`.
pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(bytes);
    hash.finish()
}

/// `N` random bytes.
pub(crate) fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    random(&mut bytes);
    bytes
}

#[cfg(test)]
pub(crate) mod tests;
