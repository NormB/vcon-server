// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The backend on AWS-LC, through `aws-lc-rs`.

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, RandomizedNonceKey, UnboundKey};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{Context, SHA256, digest};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use aws_lc_rs::hmac;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_ASN1_SIGNING, ED25519, EcdsaKeyPair, Ed25519KeyPair, KeyPair, ML_DSA_44,
    ML_DSA_44_SIGNING, ML_DSA_65, ML_DSA_65_SIGNING, ML_DSA_87, ML_DSA_87_SIGNING, PqdsaKeyPair,
    UnparsedPublicKey,
};

use zeroize::Zeroizing;

use super::{NONCE_LEN, Refused, SignatureScheme, TAG_LEN};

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
