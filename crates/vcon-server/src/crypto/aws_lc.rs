// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The backend on AWS-LC, through `aws-lc-rs`.

use std::num::NonZeroU32;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, RandomizedNonceKey, UnboundKey};
use aws_lc_rs::agreement::{self, ECDH_P384, PrivateKey};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{Context, SHA256, SHA384, digest};
use aws_lc_rs::encoding::{AsBigEndian, EcPrivateKeyBin};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use aws_lc_rs::hmac;
use aws_lc_rs::kdf::{
    KbkdfCtrHmacAlgorithmId, SskdfHmacAlgorithmId, get_kbkdf_ctr_hmac_algorithm,
    get_sskdf_hmac_algorithm, kbkdf_ctr_hmac, sskdf_hmac,
};
use aws_lc_rs::kem::{Ciphertext, DecapsulationKey, EncapsulationKey, ML_KEM_1024};
use aws_lc_rs::pbkdf2::{self, PBKDF2_HMAC_SHA512};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_ASN1_SIGNING, ED25519, EcdsaKeyPair, Ed25519KeyPair, KeyPair, ML_DSA_44,
    ML_DSA_44_SIGNING, ML_DSA_65, ML_DSA_65_SIGNING, ML_DSA_87, ML_DSA_87_SIGNING, PqdsaKeyPair,
    UnparsedPublicKey,
};

use zeroize::Zeroizing;

use super::{
    KEM_LEN, KEM_PRIVATE_LEN, KEM_SECRET_LEN, NONCE_LEN, P384_LEN, P384_POINT_LEN, Refused,
    SHA384_LEN, SignatureScheme, TAG_LEN,
};

pub(crate) mod tls {
    //! rustls's own provider on AWS-LC.
    pub(crate) use rustls::crypto::aws_lc_rs::{cipher_suite, default_provider, kx_group};
}

/// The library's name. It is compiled in, at the version `Cargo.lock` and
/// the release's list of components give.
pub(crate) fn library() -> String {
    "AWS-LC".to_owned()
}

/// It is compiled in, so it is the one the build was made for.
pub(crate) fn check() -> Result<(), String> {
    Ok(())
}

pub(crate) struct Sha256(Context);

impl Sha256 {
    pub(crate) fn new() -> Self {
        Self(Context::new(&SHA256))
    }

    pub(crate) fn update(&mut self, part: &[u8]) {
        self.0.update(part);
    }

    pub(crate) fn finish(self) -> [u8; 32] {
        self.0
            .finish()
            .as_ref()
            .try_into()
            .expect("SHA-256 is 32 bytes")
    }
}

pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    digest(&SHA256, bytes)
        .as_ref()
        .try_into()
        .expect("SHA-256 is 32 bytes")
}

pub(crate) struct Sha384(Context);

impl Sha384 {
    pub(crate) fn new() -> Self {
        Self(Context::new(&SHA384))
    }

    pub(crate) fn update(&mut self, part: &[u8]) {
        self.0.update(part);
    }

    pub(crate) fn finish(self) -> [u8; SHA384_LEN] {
        self.0
            .finish()
            .as_ref()
            .try_into()
            .expect("SHA-384 is 48 bytes")
    }
}

pub(crate) fn hmac_sha256(key: &[u8], value: &[u8]) -> [u8; 32] {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), value)
        .as_ref()
        .try_into()
        .expect("HMAC-SHA256 is 32 bytes")
}

/// HKDF (RFC 5869) with SHA-256, filling `out`.
pub(crate) fn hkdf_sha256(salt: &[u8], ikm: &[u8], info: &[u8], out: &mut [u8]) {
    struct Len(usize);
    impl KeyType for Len {
        fn len(&self) -> usize {
            self.0
        }
    }
    // HKDF refuses only outputs over 255 hashes (8160 bytes); every caller
    // asks for far less.
    Salt::new(HKDF_SHA256, salt)
        .extract(ikm)
        .expand(&[info], Len(out.len()))
        .and_then(|okm| okm.fill(out))
        .expect("within HKDF's output limit");
}

/// Fills `out` from the library's generator. AWS-LC's `RAND_bytes` ends the
/// process when it cannot get enough randomness, so no error comes back.
pub(crate) fn random(out: &mut [u8]) {
    aws_lc_rs::rand::fill(out).expect("AWS-LC aborts instead of failing");
}

/// Whether two byte strings are equal, in time that does not depend on
/// where they differ.
pub(crate) fn same(one: &[u8], other: &[u8]) -> bool {
    verify_slices_are_equal(one, other).is_ok()
}

/// Encrypts `in_out` in place with AES-256-GCM under a nonce AWS-LC draws at
/// random inside the call, and answers that nonce and the tag.
pub(crate) fn seal(key: &[u8], ad: &[u8], in_out: &mut [u8]) -> ([u8; NONCE_LEN], [u8; TAG_LEN]) {
    // AWS-LC refuses only inputs over 2^36 - 32 bytes and keys of another
    // size, and the request size limit keeps bodies far below 64 GiB.
    let (nonce, tag) = RandomizedNonceKey::new(&AES_256_GCM, key)
        .and_then(|key| key.seal_in_place_separate_tag(Aad::from(ad), in_out))
        .expect("within GCM's limits");
    (
        *nonce.as_ref(),
        tag.as_ref().try_into().expect("a 16-byte tag"),
    )
}

/// Decrypts ciphertext followed by its tag in place and answers the length
/// of the plaintext now at the start of `in_out`.
pub(crate) fn open(
    key: &[u8],
    nonce: &[u8; NONCE_LEN],
    ad: &[u8],
    in_out: &mut [u8],
) -> Result<usize, Refused> {
    let key = UnboundKey::new(&AES_256_GCM, key).expect("every key is 32 bytes");
    LessSafeKey::new(key)
        .open_in_place(Nonce::assume_unique_for_key(*nonce), Aad::from(ad), in_out)
        .map(|plaintext| plaintext.len())
        .map_err(|_| Refused)
}

/// A new ECDSA key on P-256 and its public point.
pub(crate) struct P256Key {
    pair: EcdsaKeyPair,
    public: Vec<u8>,
}

impl P256Key {
    pub(crate) fn generate() -> Self {
        let pair = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING)
            .expect("AWS-LC makes a P-256 key");
        let public = pair.public_key().as_ref().to_vec();
        Self { pair, public }
    }

    pub(crate) fn public(&self) -> &[u8] {
        &self.public
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.pair
            .sign(&SystemRandom::new(), message)
            .expect("a P-256 key signs any message")
            .as_ref()
            .to_vec()
    }

    pub(crate) fn pkcs8(&self) -> Zeroizing<Vec<u8>> {
        let document = self
            .pair
            .to_pkcs8v1()
            .expect("a P-256 key has a PKCS #8 form");
        Zeroizing::new(document.as_ref().to_vec())
    }
}

pub(crate) enum SigningKey {
    Ed25519(Ed25519KeyPair),
    MlDsa(PqdsaKeyPair),
}

impl SigningKey {
    pub(crate) fn from_seed(scheme: SignatureScheme, seed: &[u8; 32]) -> Self {
        let set = match scheme {
            SignatureScheme::Ed25519 => {
                let pair = Ed25519KeyPair::from_seed_unchecked(seed);
                return Self::Ed25519(pair.expect("any 32 bytes are a seed"));
            }
            SignatureScheme::MlDsa44 => &ML_DSA_44_SIGNING,
            SignatureScheme::MlDsa65 => &ML_DSA_65_SIGNING,
            SignatureScheme::MlDsa87 => &ML_DSA_87_SIGNING,
        };
        Self::MlDsa(PqdsaKeyPair::from_seed(set, seed).expect("any 32 bytes are a seed"))
    }

    pub(crate) fn public(&self) -> &[u8] {
        match self {
            Self::Ed25519(pair) => pair.public_key().as_ref(),
            Self::MlDsa(pair) => pair.public_key().as_ref(),
        }
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Vec<u8> {
        match self {
            Self::Ed25519(pair) => pair.sign(message).as_ref().to_vec(),
            Self::MlDsa(pair) => {
                let mut signature = vec![0; pair.algorithm().signature_len()];
                let len = pair.sign(message, &mut signature);
                signature.truncate(len.expect("ML-DSA signs any message"));
                signature
            }
        }
    }
}

pub(crate) fn verify(
    scheme: SignatureScheme,
    public: &[u8],
    message: &[u8],
    signature: &[u8],
) -> bool {
    match scheme {
        SignatureScheme::Ed25519 => {
            UnparsedPublicKey::new(&ED25519, public).verify(message, signature)
        }
        SignatureScheme::MlDsa44 => {
            UnparsedPublicKey::new(&ML_DSA_44, public).verify(message, signature)
        }
        SignatureScheme::MlDsa65 => {
            UnparsedPublicKey::new(&ML_DSA_65, public).verify(message, signature)
        }
        SignatureScheme::MlDsa87 => {
            UnparsedPublicKey::new(&ML_DSA_87, public).verify(message, signature)
        }
    }
    .is_ok()
}

pub(crate) fn one_step_kdf(shared: &[u8], info: &[u8], out: &mut [u8]) {
    get_sskdf_hmac_algorithm(SskdfHmacAlgorithmId::Sha384)
        .and_then(|hmac| sskdf_hmac(hmac, shared, info, &[], out).ok())
        .expect("AWS-LC has the one-step KDF");
}

pub(crate) fn counter_kdf(key: &[u8], info: &[u8], out: &mut [u8]) {
    get_kbkdf_ctr_hmac_algorithm(KbkdfCtrHmacAlgorithmId::Sha384)
        .and_then(|hmac| kbkdf_ctr_hmac(hmac, key, info, out).ok())
        .expect("AWS-LC has the KDF in counter mode");
}

pub(crate) fn pbkdf2_sha512(passphrase: &[u8], salt: &[u8], rounds: NonZeroU32, out: &mut [u8]) {
    pbkdf2::derive(PBKDF2_HMAC_SHA512, rounds, salt, passphrase, out);
}

/// Writes a new private key.
pub(crate) fn kem_generate(out: &mut [u8; KEM_PRIVATE_LEN]) {
    let key = DecapsulationKey::generate(&ML_KEM_1024)
        .and_then(|key| key.key_bytes())
        .expect("AWS-LC makes an ML-KEM key");
    out.copy_from_slice(key.as_ref());
}

pub(crate) fn kem_encapsulate(
    public: &[u8; KEM_LEN],
    secret: &mut [u8; KEM_SECRET_LEN],
) -> Result<[u8; KEM_LEN], Refused> {
    let key = EncapsulationKey::new(&ML_KEM_1024, public).map_err(|_| Refused)?;
    let (sent, made) = key.encapsulate().map_err(|_| Refused)?;
    secret.copy_from_slice(made.as_ref());
    sent.as_ref().try_into().map_err(|_| Refused)
}

pub(crate) fn kem_decapsulate(
    private: &[u8; KEM_PRIVATE_LEN],
    sent: &[u8; KEM_LEN],
    secret: &mut [u8; KEM_SECRET_LEN],
) -> Result<(), Refused> {
    let key = DecapsulationKey::new(&ML_KEM_1024, private).map_err(|_| Refused)?;
    let found = key
        .decapsulate(Ciphertext::from(&sent[..]))
        .map_err(|_| Refused)?;
    secret.copy_from_slice(found.as_ref());
    Ok(())
}

pub(crate) struct P384Key {
    key: PrivateKey,
    public: [u8; P384_POINT_LEN],
}

impl P384Key {
    fn new(key: PrivateKey) -> Option<Self> {
        let public = key.compute_public_key().ok()?.as_ref().try_into().ok()?;
        Some(Self { key, public })
    }

    pub(crate) fn generate() -> Self {
        PrivateKey::generate(&ECDH_P384)
            .ok()
            .and_then(Self::new)
            .expect("AWS-LC makes a P-384 key")
    }

    pub(crate) fn from_scalar(scalar: &[u8; P384_LEN]) -> Result<Self, Refused> {
        PrivateKey::from_private_key(&ECDH_P384, scalar)
            .ok()
            .and_then(Self::new)
            .ok_or(Refused)
    }

    pub(crate) fn scalar(&self, out: &mut [u8; P384_LEN]) {
        let scalar: EcPrivateKeyBin<'_> =
            self.key.as_be_bytes().expect("a P-384 key has its scalar");
        out.copy_from_slice(scalar.as_ref());
    }

    pub(crate) fn public(&self) -> &[u8; P384_POINT_LEN] {
        &self.public
    }

    pub(crate) fn agree(
        &self,
        theirs: &[u8; P384_POINT_LEN],
        secret: &mut [u8; P384_LEN],
    ) -> Result<(), Refused> {
        // AWS-LC also reads hybrid points; a caller has one encoding.
        if theirs[0] != 4 {
            return Err(Refused);
        }
        let theirs = agreement::UnparsedPublicKey::new(&ECDH_P384, &theirs[..]);
        agreement::agree(&self.key, theirs, Refused, |found| {
            secret.copy_from_slice(found);
            Ok(())
        })
    }
}
