// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The one place of the crate that calls a cryptographic library. With the
//! feature `aws-lc` everything here is AWS-LC's, and with `openssl` the
//! system's OpenSSL's; without either there are the hashes alone, from the
//! crate `sha2`. SHA-1, which names a vCon's uuid and protects nothing, is
//! not here (`write/mod.rs`).
//!
//! The backend of a library is a module with these items:
//!
//! ```text
//! fn hash(algorithm: Hash, content: &[u8]) -> Vec<u8>;
//! fn hmac_sha512(key: &[u8], parts: &[&[u8]]) -> [u8; 64];
//! fn random(out: &mut [u8]) -> Result<(), Failed>;
//! fn same(one: &[u8], other: &[u8]) -> bool;   // In constant time
//! fn cbc_encrypt(key: &[u8], iv: &[u8; 16], plaintext: &[u8]) -> Result<Vec<u8>, Failed>;
//! fn cbc_decrypt(key: &[u8], iv: &[u8; 16], in_out: &mut Vec<u8>) -> Result<(), Failed>;
//! struct RsaSigner;                            // Send, Sync
//! RsaSigner::from_pkcs8(der: &[u8]) -> Result<RsaSigner, String>;
//! RsaSigner::modulus_len(&self) -> usize;      // In bytes
//! RsaSigner::sign(&self, message: &[u8]) -> Result<Vec<u8>, Failed>;
//! struct RsaPublic;                            // Send, Sync
//! RsaPublic::from_spki(der: &[u8]) -> Result<RsaPublic, String>;
//! RsaPublic::bits(&self) -> usize;
//! RsaPublic::wrap(&self, key: &[u8]) -> Result<Vec<u8>, Failed>;
//! struct RsaPrivate;                           // Send, Sync
//! RsaPrivate::from_pkcs8(der: &[u8]) -> Result<RsaPrivate, String>;
//! RsaPrivate::bits(&self) -> usize;
//! RsaPrivate::unwrap(&self, oaep: Oaep, wrapped: &[u8])
//!     -> Result<Zeroizing<Vec<u8>>, Failed>;
//! ```
//!
//! An RSA key has 2048 to 8192 bits, and the text of a refusal says why.
//! CBC is with PKCS #7 padding and a key of 32 bytes. `wrap` is RSAES-OAEP
//! with SHA-1, the JWE `alg` `RSA-OAEP`.

// Not `compile_error!`: a tool that reads the source with every feature on, as
// CodeQL does, would take that for a file it cannot read.
const _: () = assert!(
    !cfg!(all(feature = "aws-lc", feature = "openssl")),
    "vcon uses one cryptographic library: the cargo features aws-lc and openssl are both on"
);

#[cfg(feature = "aws-lc")]
#[path = "crypto/aws_lc.rs"]
mod backend;

#[cfg(all(feature = "openssl", not(feature = "aws-lc")))]
#[path = "crypto/openssl.rs"]
mod backend;

#[cfg(not(any(feature = "aws-lc", feature = "openssl")))]
#[path = "crypto/hashes.rs"]
mod backend;

pub(crate) use backend::hash;
#[cfg(any(feature = "aws-lc", feature = "openssl"))]
pub(crate) use backend::{
    RsaPrivate, RsaPublic, RsaSigner, cbc_decrypt, cbc_encrypt, hmac_sha512, random, same,
};

/// A hash of the SHA-2 family (FIPS 180-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

/// The hash of RSAES-OAEP, also in its MGF1.
#[cfg(any(feature = "aws-lc", feature = "openssl"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Oaep {
    Sha1,
    Sha256,
}

/// The library failed or refused, and does not say why.
#[cfg(any(feature = "aws-lc", feature = "openssl"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Failed;

/// `N` random bytes.
#[cfg(any(feature = "aws-lc", feature = "openssl"))]
pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], Failed> {
    // Not `[0; N]`, which CodeQL would take for the value the caller gets.
    let mut bytes = std::array::from_fn(|_| u8::default());
    random(&mut bytes)?;
    Ok(bytes)
}

/// Whether `der` is one item and nothing after it. The libraries, and the
/// versions of one, differ on whether to read a key with more.
#[cfg(any(feature = "aws-lc", feature = "openssl"))]
pub(crate) fn is_one_item(der: &[u8]) -> bool {
    let (len, head) = match der {
        [_, len @ 0..=0x7f, ..] => (usize::from(*len), 2),
        [_, 0x81, len, ..] => (usize::from(*len), 3),
        [_, 0x82, high, low, ..] => (usize::from(u16::from_be_bytes([*high, *low])), 4),
        _ => return false,
    };
    der.len() == head + len
}
