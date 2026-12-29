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
//! struct MlDsaSigner;                          // Send, Sync
//! MlDsaSigner::from_pkcs8(set: MlDsaSet, der: &[u8]) -> Result<MlDsaSigner, Failed>;
//! MlDsaSigner::from_seed(set: MlDsaSet, seed: &[u8; 32]) -> Result<MlDsaSigner, Failed>;
//! MlDsaSigner::public(&self) -> &[u8];
//! MlDsaSigner::sign(&self, message: &[u8]) -> Result<Vec<u8>, Failed>;
//! fn verify(key: PublicKey<'_>, message: &[u8], signature: &[u8]) -> bool;
//! ```
//!
//! An RSA key has 2048 to 8192 bits, and the text of a refusal says why.
//! CBC is with PKCS #7 padding and a key of 32 bytes. `wrap` is RSAES-OAEP
//! with SHA-1, the JWE `alg` `RSA-OAEP`. ML-DSA is the pure one of FIPS 204
//! with an empty context, as RFC 9964 has it.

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
    MlDsaSigner, RsaPrivate, RsaPublic, RsaSigner, cbc_decrypt, cbc_encrypt, hmac_sha512, random,
    same, verify,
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

/// A parameter set of ML-DSA (FIPS 204).
#[cfg(any(feature = "aws-lc", feature = "openssl"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MlDsaSet {
    MlDsa44,
    MlDsa65,
    MlDsa87,
}

#[cfg(any(feature = "aws-lc", feature = "openssl"))]
impl MlDsaSet {
    pub(crate) const ALL: [MlDsaSet; 3] = [MlDsaSet::MlDsa44, MlDsaSet::MlDsa65, MlDsaSet::MlDsa87];

    /// Its name in FIPS 204, which is its JOSE `alg` too (RFC 9964).
    pub(crate) const fn name(self) -> &'static str {
        match self {
            MlDsaSet::MlDsa44 => "ML-DSA-44",
            MlDsaSet::MlDsa65 => "ML-DSA-65",
            MlDsaSet::MlDsa87 => "ML-DSA-87",
        }
    }

    /// The bytes of a public key (FIPS 204, table 2).
    pub(crate) const fn public_len(self) -> usize {
        match self {
            MlDsaSet::MlDsa44 => 1312,
            MlDsaSet::MlDsa65 => 1952,
            MlDsaSet::MlDsa87 => 2592,
        }
    }
}

/// A public key and the one algorithm it verifies with. Its numbers were
/// checked by `verify.rs`, by rules of ours, where libraries differ.
#[cfg(any(feature = "aws-lc", feature = "openssl"))]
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
    /// ML-DSA: the key as FIPS 204 encodes it.
    MlDsa(MlDsaSet, &'a [u8]),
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

#[cfg(all(test, any(feature = "aws-lc", feature = "openssl")))]
mod tests {
    use super::is_one_item;

    /// DER writes a length below 128 in one byte, one below 256 in two and
    /// one below 65,536 in three.
    #[test]
    fn a_key_is_one_der_item_whatever_its_length() {
        for (head, length) in [
            (vec![0x30, 0], 0),
            (vec![0x30, 0x7f], 127),
            (vec![0x30, 0x81, 0x80], 128),
            (vec![0x30, 0x81, 0xff], 255),
            (vec![0x30, 0x82, 0x01, 0x00], 256),
            (vec![0x30, 0x82, 0x04, 0xbe], 1214),
        ] {
            let mut der = head;
            der.resize(der.len() + length, 0);
            assert!(is_one_item(&der), "an item of {length} bytes");
            der.push(0);
            assert!(!is_one_item(&der), "a byte after {length}");
            der.truncate(der.len() - 2);
            assert!(!is_one_item(&der), "a byte less than {length}");
        }
    }
}
