// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The cryptography of sealed backups. Besides `digest.rs`, no other file
//! of `seal` names a cryptographic library, and no type or error of the
//! library leaves this one.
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

use aws_lc_rs::aead::{AES_256_GCM, Aad, Nonce, RandomizedNonceKey};
use aws_lc_rs::agreement::{self, ECDH_P384, PrivateKey};
use aws_lc_rs::encoding::{AsBigEndian, EcPrivateKeyBin};
use aws_lc_rs::kdf::{
    KbkdfCtrHmacAlgorithmId, SskdfHmacAlgorithmId, get_kbkdf_ctr_hmac_algorithm,
    get_sskdf_hmac_algorithm, kbkdf_ctr_hmac, sskdf_hmac,
};
use aws_lc_rs::kem::{Ciphertext, DecapsulationKey, EncapsulationKey, ML_KEM_1024};
use aws_lc_rs::signature::{KeyPair as _, ML_DSA_87, ML_DSA_87_SIGNING, PqdsaKeyPair};

use super::digest::{Hex, Sha384};
use crate::envelope::LockedPage;

/// The bytes of an ML-KEM-1024 public key, and of what it encapsulates to.
pub const KEM_LEN: usize = 1568;
/// The bytes of an uncompressed P-384 point.
pub const POINT_LEN: usize = 97;
/// The bytes of an ML-DSA-87 public key.
pub const SIGNING_PUBLIC_LEN: usize = 2592;
/// The bytes of an ML-DSA-87 signature.
pub const SIGNATURE_LEN: usize = 4627;
/// The bytes of an AES-GCM nonce.
pub const NONCE_LEN: usize = 12;
/// The bytes of an AES-GCM tag.
pub const TAG_LEN: usize = 16;
/// The bytes of every symmetric key.
pub const KEY_LEN: usize = 32;

/// An ML-KEM-1024 private key in FIPS 203's expanded form, which holds the
/// public key from [`KEM_PUBLIC_AT`] on.
const KEM_PRIVATE_LEN: usize = 3168;
const KEM_PUBLIC_AT: usize = 1536;
const SCALAR_LEN: usize = 48;
/// The bytes of a private seal key: the ML-KEM key, then the P-384 scalar.
pub const SEAL_PRIVATE_LEN: usize = KEM_PRIVATE_LEN + SCALAR_LEN;
/// The bytes of a private signing key: ML-DSA's seed.
pub const SIGNING_PRIVATE_LEN: usize = 32;
/// The shared secrets of ML-KEM-1024 and of ECDH P-384, joined.
const SHARED_LEN: usize = 32 + 48;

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
/// Never: AWS-LC aborts the process rather than fail to give random bytes.
#[must_use]
pub fn random<const N: usize>() -> [u8; N] {
    aws_lc_rs::rand::generate(&aws_lc_rs::rand::SystemRandom::new())
        .expect("AWS-LC aborts instead of failing")
        .expose()
}

/// A random symmetric key.
///
/// # Errors
///
/// [`Failed`] when its memory cannot be locked.
pub fn random_key() -> Result<Secret, Failed> {
    Secret::new(KEY_LEN, |bytes| aws_lc_rs::rand::fill(bytes).is_ok())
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
        let kem = kem[KEM_PUBLIC_AT..][..KEM_LEN]
            .try_into()
            .map_err(|_| Failed)?;
        let public = scalar.compute_public_key().map_err(|_| Failed)?;
        Ok(SealPublic {
            kem: Box::new(kem),
            point: public.as_ref().try_into().map_err(|_| Failed)?,
        })
    }
}

/// The two halves of a private seal key.
fn halves(private: &Secret) -> Result<(&[u8], PrivateKey), Failed> {
    let (kem, scalar) = private
        .bytes()
        .split_at_checked(KEM_PRIVATE_LEN)
        .ok_or(Failed)?;
    let scalar = PrivateKey::from_private_key(&ECDH_P384, scalar).map_err(|_| Failed)?;
    Ok((kem, scalar))
}

/// A new private seal key.
///
/// # Errors
///
/// [`Failed`] when the library or the locked memory fails.
pub fn seal_private() -> Result<Secret, Failed> {
    let kem = DecapsulationKey::generate(&ML_KEM_1024).map_err(|_| Failed)?;
    let kem = kem.key_bytes().map_err(|_| Failed)?;
    let scalar = PrivateKey::generate(&ECDH_P384).map_err(|_| Failed)?;
    let scalar: EcPrivateKeyBin<'_> = scalar.as_be_bytes().map_err(|_| Failed)?;
    let (kem, scalar) = (kem.as_ref(), scalar.as_ref());
    Secret::new(SEAL_PRIVATE_LEN, |bytes| {
        let right = kem.len() == KEM_PRIVATE_LEN && scalar.len() == SCALAR_LEN;
        if right {
            bytes[..KEM_PRIVATE_LEN].copy_from_slice(kem);
            bytes[KEM_PRIVATE_LEN..].copy_from_slice(scalar);
        }
        right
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
    let kem = EncapsulationKey::new(&ML_KEM_1024, &to.kem[..]).map_err(|_| Failed)?;
    let (c1, k1) = kem.encapsulate().map_err(|_| Failed)?;
    let ephemeral = PrivateKey::generate(&ECDH_P384).map_err(|_| Failed)?;
    let c2 = ephemeral.compute_public_key().map_err(|_| Failed)?;
    let shared = join(k1.as_ref(), &ephemeral, &to.point)?;
    Ok((
        Encapsulated {
            kem: Box::new(c1.as_ref().try_into().map_err(|_| Failed)?),
            point: c2.as_ref().try_into().map_err(|_| Failed)?,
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
    let kem = DecapsulationKey::new(&ML_KEM_1024, kem).map_err(|_| Failed)?;
    let k1 = kem
        .decapsulate(Ciphertext::from(&sent.kem[..]))
        .map_err(|_| Failed)?;
    join(k1.as_ref(), &scalar, &sent.point)
}

/// `k1` followed by the ECDH secret of `mine` and `theirs`.
fn join(k1: &[u8], mine: &PrivateKey, theirs: &[u8; POINT_LEN]) -> Result<Secret, Failed> {
    // The library also reads compressed and hybrid points; the format has
    // one encoding.
    if theirs[0] != 4 {
        return Err(Failed);
    }
    let theirs = agreement::UnparsedPublicKey::new(&ECDH_P384, &theirs[..]);
    agreement::agree(mine, theirs, Failed, |k2| {
        Secret::new(SHARED_LEN, |bytes| {
            let right = k1.len() + k2.len() == SHARED_LEN;
            if right {
                bytes[..k1.len()].copy_from_slice(k1);
                bytes[k1.len()..].copy_from_slice(k2);
            }
            right
        })
    })
}

/// SP 800-56C r2's one-step KDF with HMAC-SHA-384 and its default salt:
/// a symmetric key from the shared secrets.
///
/// # Errors
///
/// [`Failed`] when the library fails.
pub fn key_from_shared(shared: &Secret, fixed_info: &[u8]) -> Result<Secret, Failed> {
    let hmac = get_sskdf_hmac_algorithm(SskdfHmacAlgorithmId::Sha384).ok_or(Failed)?;
    Secret::new(KEY_LEN, |out| {
        sskdf_hmac(hmac, shared.bytes(), fixed_info, &[], out).is_ok()
    })
}

/// SP 800-108 r1's KDF in counter mode with HMAC-SHA-384, written to `out`.
fn counter_mode(key: &Secret, fixed_info: &[u8], out: &mut [u8]) -> bool {
    get_kbkdf_ctr_hmac_algorithm(KbkdfCtrHmacAlgorithmId::Sha384)
        .is_some_and(|hmac| kbkdf_ctr_hmac(hmac, key.bytes(), fixed_info, out).is_ok())
}

/// A symmetric key derived from `key`.
///
/// # Errors
///
/// [`Failed`] when the library fails.
pub fn derived_key(key: &Secret, fixed_info: &[u8]) -> Result<Secret, Failed> {
    Secret::new(KEY_LEN, |out| counter_mode(key, fixed_info, out))
}

/// 48 bytes derived from `key` that may be shown: no one finds another key
/// that gives the same.
///
/// # Errors
///
/// [`Failed`] when the library fails.
pub fn derived_check(key: &Secret, fixed_info: &[u8]) -> Result<[u8; 48], Failed> {
    let mut out = [0; 48];
    if counter_mode(key, fixed_info, &mut out) {
        Ok(out)
    } else {
        Err(Failed)
    }
}

/// Whether two checks are equal, in a time that does not tell where they
/// differ.
#[must_use]
pub fn same(a: &[u8; 48], b: &[u8; 48]) -> bool {
    aws_lc_rs::constant_time::verify_slices_are_equal(a, b).is_ok()
}

/// A key that encrypts, each time under a nonce the library makes.
pub struct Cipher(RandomizedNonceKey);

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
    /// [`Failed`] when `key` is not 32 bytes.
    pub fn new(key: &Secret) -> Result<Cipher, Failed> {
        RandomizedNonceKey::new(&AES_256_GCM, key.bytes())
            .map(Cipher)
            .map_err(|_| Failed)
    }

    /// Encrypts `data` where it is, and answers the nonce and the tag.
    ///
    /// # Errors
    ///
    /// [`Failed`] when the library fails.
    pub fn seal(
        &self,
        aad: &[u8],
        data: &mut [u8],
    ) -> Result<([u8; NONCE_LEN], [u8; TAG_LEN]), Failed> {
        let (nonce, tag) = self
            .0
            .seal_in_place_separate_tag(Aad::from(aad), data)
            .map_err(|_| Failed)?;
        Ok((
            *nonce.as_ref(),
            tag.as_ref().try_into().map_err(|_| Failed)?,
        ))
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
        self.0
            .open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(aad), data)
            .map_err(|_| Failed)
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
#[derive(Debug)]
pub struct Signer {
    pair: PqdsaKeyPair,
    /// The public key.
    pub public: Box<[u8; SIGNING_PUBLIC_LEN]>,
}

impl Signer {
    /// The key whose seed is `seed`.
    ///
    /// # Errors
    ///
    /// [`Failed`] when `seed` is not one.
    pub fn new(seed: &Secret) -> Result<Signer, Failed> {
        let pair = PqdsaKeyPair::from_seed(&ML_DSA_87_SIGNING, seed.bytes()).map_err(|_| Failed)?;
        let public = pair.public_key().as_ref().try_into().map_err(|_| Failed)?;
        Ok(Signer {
            pair,
            public: Box::new(public),
        })
    }

    /// Signs `message`.
    ///
    /// # Errors
    ///
    /// [`Failed`] when the library fails.
    pub fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Failed> {
        let mut signature = vec![0; SIGNATURE_LEN];
        let n = self
            .pair
            .sign(message, &mut signature)
            .map_err(|_| Failed)?;
        (n == SIGNATURE_LEN).then_some(signature).ok_or(Failed)
    }
}

/// A new private signing key's seed.
///
/// # Errors
///
/// [`Failed`] when its memory cannot be locked.
pub fn signing_private() -> Result<Secret, Failed> {
    Secret::new(SIGNING_PRIVATE_LEN, |bytes| {
        aws_lc_rs::rand::fill(bytes).is_ok()
    })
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
    aws_lc_rs::signature::UnparsedPublicKey::new(&ML_DSA_87, &public[..])
        .verify(message, signature)
        .map_err(|_| Failed)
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
    let hmac = aws_lc_rs::pbkdf2::PBKDF2_HMAC_SHA512;
    Secret::new(KEY_LEN, |out| {
        aws_lc_rs::pbkdf2::derive(hmac, rounds, salt, passphrase, out);
        true
    })
}

#[cfg(test)]
#[path = "crypto_tests.rs"]
mod tests;
