// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The cryptography of sealed backups, out of the pieces the one place that
//! calls a cryptographic library gives (`crate::crypto`): what is joined
//! and derived, and the page each secret is in. A backup one library sealed
//! opens with the other.
//!
//! | Use | Algorithm | Standard |
//! |---|---|---|
//! | A key for each recipient | ML-KEM-1024 and ECDH P-384, both | FIPS 203, SP 800-56A |
//! | Joining the two | one-step KDF with HMAC-SHA-384 | SP 800-56C r2, SP 800-227 4.6.2 |
//! | Keys from the backup key | counter-mode KDF with HMAC-SHA-384 | SP 800-108 r1 |
//! | Encryption | AES-256-GCM, the nonce made by the library | SP 800-38D |
//! | Signature | ML-DSA-87, empty context | FIPS 204 |
//! | Passphrase | PBKDF2-HMAC-SHA-512 | SP 800-132 |

use std::fmt;
use std::num::NonZeroU32;

use super::digest::{Hex, Sha384};
use crate::crypto::{
    self, KEM_PRIVATE_LEN, KEM_SECRET_LEN, P384_LEN, P384Key, SignatureScheme, SigningKey,
};
use crate::envelope::LockedPage;

/// The bytes of an ML-KEM-1024 public key, and of what it encapsulates to.
pub const KEM_LEN: usize = crypto::KEM_LEN;
/// The bytes of an uncompressed P-384 point.
pub const POINT_LEN: usize = crypto::P384_POINT_LEN;
/// The bytes of an ML-DSA-87 public key.
pub const SIGNING_PUBLIC_LEN: usize = SignatureScheme::MlDsa87.public_len();
/// The bytes of an ML-DSA-87 signature.
pub const SIGNATURE_LEN: usize = SignatureScheme::MlDsa87.signature_len();
/// The bytes of an AES-GCM nonce.
pub const NONCE_LEN: usize = crypto::NONCE_LEN;
/// The bytes of an AES-GCM tag.
pub const TAG_LEN: usize = crypto::TAG_LEN;
/// The bytes of every symmetric key.
pub const KEY_LEN: usize = 32;

/// Where an ML-KEM-1024 private key in FIPS 203's expanded form holds the
/// public one.
const KEM_PUBLIC_AT: usize = 1536;
/// The bytes of a private seal key: the ML-KEM key, then the P-384 scalar.
pub const SEAL_PRIVATE_LEN: usize = KEM_PRIVATE_LEN + P384_LEN;
/// The bytes of a private signing key: ML-DSA's seed.
pub const SIGNING_PRIVATE_LEN: usize = 32;
/// The shared secrets of ML-KEM-1024 and of ECDH P-384, joined.
const SHARED_LEN: usize = KEM_SECRET_LEN + P384_LEN;

/// A step failed. What was wrong is not said: for a private key that is not
/// the right one, a changed ciphertext and a changed tag it is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failed;

/// Secret bytes in a page of their own: locked in memory, left out of core
/// dumps, zeroed when dropped. Debug shows none of them.
pub struct Secret {
    page: LockedPage,
    len: usize,
}

impl Secret {
    /// A secret of `len` bytes, all zero until `fill` writes them. `fill`
    /// answers whether it did.
    ///
    /// # Errors
    ///
    /// [`Failed`] when the memory cannot be locked, `len` is more than a
    /// page, or `fill` failed.
    pub fn new(len: usize, fill: impl FnOnce(&mut [u8]) -> bool) -> Result<Secret, Failed> {
        let mut page = LockedPage::new().map_err(|_| Failed)?;
        let bytes = page.bytes_mut().get_mut(..len).ok_or(Failed)?;
        if !fill(bytes) {
            return Err(Failed);
        }
        Ok(Secret { page, len })
    }

    /// The bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.page.bytes()[..self.len]
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret({} bytes)", self.len)
    }
}

/// Random public bytes: an id or a salt.
///
/// # Panics
///
/// When the library has no random numbers: to go on would be wrong.
#[must_use]
pub fn random<const N: usize>() -> [u8; N] {
    crypto::random_bytes()
}

/// A random symmetric key.
///
/// # Errors
///
/// [`Failed`] when its memory cannot be locked.
pub fn random_key() -> Result<Secret, Failed> {
    random_secret(KEY_LEN)
}

fn random_secret(len: usize) -> Result<Secret, Failed> {
    Secret::new(len, |bytes| {
        crypto::random(bytes);
        true
    })
}

/// The public half of a seal key.
#[derive(Clone, PartialEq, Eq)]
pub struct SealPublic {
    /// The ML-KEM-1024 key.
    pub kem: Box<[u8; KEM_LEN]>,
    /// The P-384 key, uncompressed.
    pub point: [u8; POINT_LEN],
}

impl fmt::Debug for SealPublic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SealPublic({})", self.id())
    }
}

impl SealPublic {
    /// The key's id: what a custodian compares over another channel.
    #[must_use]
    pub fn id(&self) -> Hex<48> {
        let mut hash = Sha384::new();
        hash.update(b"vcon-server seal-public-key/1\0");
        hash.update(&self.kem[..]);
        hash.update(&self.point);
        hash.finish()
    }

    /// The public half of `private`, both parts derived from it.
    ///
    /// # Errors
    ///
    /// [`Failed`] when `private` is not a private seal key.
    pub fn of(private: &Secret) -> Result<SealPublic, Failed> {
        let (kem, scalar) = halves(private)?;
        let kem = kem[KEM_PUBLIC_AT..].first_chunk().ok_or(Failed)?;
        Ok(SealPublic {
            kem: Box::new(*kem),
            point: *scalar.public(),
        })
    }
}

/// The two halves of a private seal key.
fn halves(private: &Secret) -> Result<(&[u8; KEM_PRIVATE_LEN], P384Key), Failed> {
    let (kem, scalar) = private.bytes().split_first_chunk().ok_or(Failed)?;
    let scalar = scalar.try_into().map_err(|_| Failed)?;
    let scalar = P384Key::from_scalar(scalar).map_err(|_| Failed)?;
    Ok((kem, scalar))
}

/// A new private seal key.
///
/// # Errors
///
/// [`Failed`] when its memory cannot be locked.
pub fn seal_private() -> Result<Secret, Failed> {
    Secret::new(SEAL_PRIVATE_LEN, |bytes| {
        let Some((kem, scalar)) = bytes.split_first_chunk_mut() else {
            return false;
        };
        crypto::kem_generate(kem);
        scalar.first_chunk_mut().is_some_and(|scalar| {
            P384Key::generate().scalar(scalar);
            true
        })
    })
}

/// What a recipient needs, with its private key, to find the shared
/// secrets again.
#[derive(Clone, PartialEq, Eq)]
pub struct Encapsulated {
    /// ML-KEM's ciphertext, `c1`.
    pub kem: Box<[u8; KEM_LEN]>,
    /// The public key of the ECDH key made for this one use, `c2`.
    pub point: [u8; POINT_LEN],
}

impl fmt::Debug for Encapsulated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Encapsulated")
    }
}

/// Makes the two shared secrets, `K1 ‖ K2`, for the holder of `to`'s
/// private key.
///
/// # Errors
///
/// [`Failed`] when `to` is not a public seal key, or the library fails.
pub fn encapsulate(to: &SealPublic) -> Result<(Encapsulated, Secret), Failed> {
    let ephemeral = P384Key::generate();
    let mut sent = None;
    let shared = join(&ephemeral, &to.point, |k1| {
        sent = crypto::kem_encapsulate(&to.kem, k1).ok();
        sent.is_some()
    })?;
    Ok((
        Encapsulated {
            kem: Box::new(sent.ok_or(Failed)?),
            point: *ephemeral.public(),
        },
        shared,
    ))
}

/// The shared secrets, `K1 ‖ K2`, that `sent` was made with. ML-KEM does
/// not fail for the wrong private key: it gives another secret, which the
/// next step finds out.
///
/// # Errors
///
/// [`Failed`] when a part of either is not a key at all.
pub fn decapsulate(private: &Secret, sent: &Encapsulated) -> Result<Secret, Failed> {
    let (kem, scalar) = halves(private)?;
    join(&scalar, &sent.point, |k1| {
        crypto::kem_decapsulate(kem, &sent.kem, k1).is_ok()
    })
}

/// The secret `k1` writes, followed by the ECDH secret of `mine` and
/// `theirs`, each straight into the page.
fn join(
    mine: &P384Key,
    theirs: &[u8; POINT_LEN],
    k1: impl FnOnce(&mut [u8; KEM_SECRET_LEN]) -> bool,
) -> Result<Secret, Failed> {
    Secret::new(SHARED_LEN, |bytes| {
        let Some((first, second)) = bytes.split_first_chunk_mut() else {
            return false;
        };
        k1(first)
            && second
                .first_chunk_mut()
                .is_some_and(|k2| mine.agree(theirs, k2).is_ok())
    })
}

/// SP 800-56C r2's one-step KDF with HMAC-SHA-384 and its default salt:
/// a symmetric key from the shared secrets.
///
/// # Errors
///
/// [`Failed`] when its memory cannot be locked.
pub fn key_from_shared(shared: &Secret, fixed_info: &[u8]) -> Result<Secret, Failed> {
    Secret::new(KEY_LEN, |out| {
        crypto::one_step_kdf(shared.bytes(), fixed_info, out);
        true
    })
}

/// A symmetric key derived from `key`, by SP 800-108 r1's KDF in counter
/// mode with HMAC-SHA-384.
///
/// # Errors
///
/// [`Failed`] when its memory cannot be locked.
pub fn derived_key(key: &Secret, fixed_info: &[u8]) -> Result<Secret, Failed> {
    Secret::new(KEY_LEN, |out| {
        crypto::counter_kdf(key.bytes(), fixed_info, out);
        true
    })
}

/// 48 bytes derived from `key` that may be shown: no one finds another key
/// that gives the same.
///
/// # Errors
///
/// None today: the signature is that of [`derived_key`].
pub fn derived_check(key: &Secret, fixed_info: &[u8]) -> Result<[u8; 48], Failed> {
    let mut out = [0; 48];
    crypto::counter_kdf(key.bytes(), fixed_info, &mut out);
    Ok(out)
}

/// Whether two checks are equal, in a time that does not tell where they
/// differ.
#[must_use]
pub fn same(a: &[u8; 48], b: &[u8; 48]) -> bool {
    crypto::same(a, b)
}

/// A key that encrypts, each time under a nonce the library makes. The key
/// is in a page of its own, and the library has it only while it works.
pub struct Cipher(Secret);

impl fmt::Debug for Cipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Cipher")
    }
}

impl Cipher {
    /// AES-256-GCM under `key`.
    ///
    /// # Errors
    ///
    /// [`Failed`] when `key` is not 32 bytes or its memory cannot be locked.
    pub fn new(key: &Secret) -> Result<Cipher, Failed> {
        Secret::new(KEY_LEN, |bytes| {
            let right = key.bytes().len() == KEY_LEN;
            if right {
                bytes.copy_from_slice(key.bytes());
            }
            right
        })
        .map(Cipher)
    }

    /// Encrypts `data` where it is, and answers the nonce and the tag.
    ///
    /// # Errors
    ///
    /// None today: a library that cannot encrypt ends the process.
    pub fn seal(
        &self,
        aad: &[u8],
        data: &mut [u8],
    ) -> Result<([u8; NONCE_LEN], [u8; TAG_LEN]), Failed> {
        Ok(crypto::seal(self.0.bytes(), aad, data))
    }

    /// Decrypts `data`, ciphertext and tag, where it is, and answers the
    /// plaintext.
    ///
    /// # Errors
    ///
    /// [`Failed`] when anything was changed; `data` is then of no use.
    pub fn open<'d>(
        &self,
        nonce: [u8; NONCE_LEN],
        aad: &[u8],
        data: &'d mut [u8],
    ) -> Result<&'d mut [u8], Failed> {
        let len = crypto::open(self.0.bytes(), &nonce, aad, data).map_err(|_| Failed)?;
        Ok(&mut data[..len])
    }
}

/// The id of an ML-DSA-87 public key.
#[must_use]
pub fn signer_id(public: &[u8; SIGNING_PUBLIC_LEN]) -> Hex<48> {
    let mut hash = Sha384::new();
    hash.update(b"vcon-server signing-public-key/1\0");
    hash.update(public);
    hash.finish()
}

/// A private signing key, ready for use.
pub struct Signer {
    key: SigningKey,
    /// The public key.
    pub public: Box<[u8; SIGNING_PUBLIC_LEN]>,
}

impl fmt::Debug for Signer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Signer({})", signer_id(&self.public))
    }
}

impl Signer {
    /// The key whose seed is `seed`.
    ///
    /// # Errors
    ///
    /// [`Failed`] when `seed` is not one.
    pub fn new(seed: &Secret) -> Result<Signer, Failed> {
        let seed = seed.bytes().try_into().map_err(|_| Failed)?;
        let key = SigningKey::from_seed(SignatureScheme::MlDsa87, seed);
        let public = key.public().try_into().map_err(|_| Failed)?;
        Ok(Signer {
            key,
            public: Box::new(public),
        })
    }

    /// Signs `message`.
    ///
    /// # Errors
    ///
    /// None today: a library that cannot sign ends the process.
    pub fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Failed> {
        Ok(self.key.sign(message))
    }
}

/// A new private signing key's seed.
///
/// # Errors
///
/// [`Failed`] when its memory cannot be locked.
pub fn signing_private() -> Result<Secret, Failed> {
    random_secret(SIGNING_PRIVATE_LEN)
}

/// Checks `signature` over `message`.
///
/// # Errors
///
/// [`Failed`] when it is not `public`'s.
pub fn verify(
    public: &[u8; SIGNING_PUBLIC_LEN],
    message: &[u8],
    signature: &[u8],
) -> Result<(), Failed> {
    if crypto::verify(SignatureScheme::MlDsa87, public, message, signature) {
        Ok(())
    } else {
        Err(Failed)
    }
}

/// A symmetric key from a passphrase.
///
/// # Errors
///
/// [`Failed`] when `rounds` is 0 or the memory cannot be locked.
pub fn key_from_passphrase(
    passphrase: &[u8],
    salt: &[u8; 32],
    rounds: u32,
) -> Result<Secret, Failed> {
    let rounds = NonZeroU32::new(rounds).ok_or(Failed)?;
    Secret::new(KEY_LEN, |out| {
        crypto::pbkdf2_sha512(passphrase, salt, rounds, out);
        true
    })
}

#[cfg(test)]
#[path = "crypto_tests.rs"]
mod tests;
