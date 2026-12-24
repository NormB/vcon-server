// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The backend on AWS-LC, through `aws-lc-rs`.

use aws_lc_rs::cipher::{
    AES_256, DecryptionContext, EncryptionContext, PaddedBlockDecryptingKey,
    PaddedBlockEncryptingKey, UnboundCipherKey,
};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, SHA384, SHA512, digest};
use aws_lc_rs::error::Unspecified;
use aws_lc_rs::hmac;
use aws_lc_rs::iv::FixedLength;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::{
    OAEP_SHA1_MGF1SHA1, OAEP_SHA256_MGF1SHA256, OaepPrivateDecryptingKey, OaepPublicEncryptingKey,
    PrivateDecryptingKey, PublicEncryptingKey,
};
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED, ECDSA_P384_SHA384_FIXED, ED25519, KeyPair, ML_DSA_44,
    ML_DSA_44_SIGNING, ML_DSA_65, ML_DSA_65_SIGNING, ML_DSA_87, ML_DSA_87_SIGNING, PqdsaKeyPair,
    PqdsaSigningAlgorithm, RSA_PKCS1_2048_8192_SHA256, RSA_PKCS1_SHA256, RsaKeyPair,
    RsaPublicKeyComponents, UnparsedPublicKey,
};
use zeroize::Zeroizing;

use super::{Failed, Hash, MlDsaSet, Oaep, PublicKey, is_one_item};

fn failed(_: Unspecified) -> Failed {
    Failed
}

pub(crate) fn hash(algorithm: Hash, content: &[u8]) -> Vec<u8> {
    let algorithm = match algorithm {
        Hash::Sha256 => &SHA256,
        Hash::Sha384 => &SHA384,
        Hash::Sha512 => &SHA512,
    };
    digest(algorithm, content).as_ref().to_vec()
}

pub(crate) fn hmac_sha512(key: &[u8], parts: &[&[u8]]) -> [u8; 64] {
    let mut mac = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA512, key));
    for part in parts {
        mac.update(part);
    }
    mac.sign()
        .as_ref()
        .try_into()
        .expect("HMAC-SHA-512 is 64 bytes")
}

pub(crate) fn random(out: &mut [u8]) -> Result<(), Failed> {
    aws_lc_rs::rand::fill(out).map_err(failed)
}

pub(crate) fn same(one: &[u8], other: &[u8]) -> bool {
    verify_slices_are_equal(one, other).is_ok()
}

pub(crate) fn cbc_encrypt(key: &[u8], iv: &[u8; 16], plaintext: &[u8]) -> Result<Vec<u8>, Failed> {
    let cipher = UnboundCipherKey::new(&AES_256, key)
        .and_then(PaddedBlockEncryptingKey::cbc_pkcs7)
        .map_err(failed)?;
    let mut ciphertext = plaintext.to_vec();
    cipher
        .less_safe_encrypt(
            &mut ciphertext,
            EncryptionContext::Iv128(FixedLength::from(*iv)),
        )
        .map_err(failed)?;
    Ok(ciphertext)
}

pub(crate) fn cbc_decrypt(key: &[u8], iv: &[u8; 16], in_out: &mut Vec<u8>) -> Result<(), Failed> {
    let cipher = UnboundCipherKey::new(&AES_256, key)
        .and_then(PaddedBlockDecryptingKey::cbc_pkcs7)
        .map_err(failed)?;
    let written = cipher
        .decrypt(in_out, DecryptionContext::Iv128(FixedLength::from(*iv)))
        .map_err(failed)?
        .len();
    in_out.truncate(written);
    Ok(())
}

/// Refuses a key with bytes after it, or cut short.
fn one_item(der: &[u8]) -> Result<(), String> {
    if is_one_item(der) {
        Ok(())
    } else {
        Err("it is not one DER item".to_owned())
    }
}

pub(crate) struct RsaSigner(RsaKeyPair);

impl RsaSigner {
    pub(crate) fn from_pkcs8(der: &[u8]) -> Result<Self, String> {
        one_item(der)?;
        RsaKeyPair::from_pkcs8(der)
            .map(Self)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn modulus_len(&self) -> usize {
        self.0.public_modulus_len()
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Failed> {
        let mut signature = vec![0; self.modulus_len()];
        self.0
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                message,
                &mut signature,
            )
            .map_err(failed)?;
        Ok(signature)
    }
}

pub(crate) struct MlDsaSigner(PqdsaKeyPair);

const fn signing(set: MlDsaSet) -> &'static PqdsaSigningAlgorithm {
    match set {
        MlDsaSet::MlDsa44 => &ML_DSA_44_SIGNING,
        MlDsaSet::MlDsa65 => &ML_DSA_65_SIGNING,
        MlDsaSet::MlDsa87 => &ML_DSA_87_SIGNING,
    }
}

impl MlDsaSigner {
    pub(crate) fn from_pkcs8(set: MlDsaSet, der: &[u8]) -> Result<Self, Failed> {
        PqdsaKeyPair::from_pkcs8(signing(set), der)
            .map(Self)
            .map_err(|_| Failed)
    }

    pub(crate) fn from_seed(set: MlDsaSet, seed: &[u8; 32]) -> Result<Self, Failed> {
        PqdsaKeyPair::from_seed(signing(set), seed)
            .map(Self)
            .map_err(|_| Failed)
    }

    pub(crate) fn public(&self) -> &[u8] {
        self.0.public_key().as_ref()
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Failed> {
        let mut signature = vec![0; self.0.algorithm().signature_len()];
        let written = self.0.sign(message, &mut signature).map_err(failed)?;
        signature.truncate(written);
        Ok(signature)
    }
}

pub(crate) fn verify(key: PublicKey<'_>, message: &[u8], signature: &[u8]) -> bool {
    match key {
        PublicKey::Rs256 { n, e } => {
            RsaPublicKeyComponents { n, e }.verify(&RSA_PKCS1_2048_8192_SHA256, message, signature)
        }
        PublicKey::Es256(point) => {
            UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point).verify(message, signature)
        }
        PublicKey::Es384(point) => {
            UnparsedPublicKey::new(&ECDSA_P384_SHA384_FIXED, point).verify(message, signature)
        }
        PublicKey::Ed25519(key) => UnparsedPublicKey::new(&ED25519, key).verify(message, signature),
        PublicKey::MlDsa(set, key) => {
            let algorithm = match set {
                MlDsaSet::MlDsa44 => &ML_DSA_44,
                MlDsaSet::MlDsa65 => &ML_DSA_65,
                MlDsaSet::MlDsa87 => &ML_DSA_87,
            };
            UnparsedPublicKey::new(algorithm, key).verify(message, signature)
        }
    }
    .is_ok()
}

pub(crate) struct RsaPublic(OaepPublicEncryptingKey);

impl RsaPublic {
    pub(crate) fn from_spki(der: &[u8]) -> Result<Self, String> {
        one_item(der)?;
        let key = PublicEncryptingKey::from_der(der).map_err(|e| e.to_string())?;
        OaepPublicEncryptingKey::new(key)
            .map(Self)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn bits(&self) -> usize {
        self.0.key_size_bits()
    }

    pub(crate) fn wrap(&self, key: &[u8]) -> Result<Vec<u8>, Failed> {
        let mut wrapped = vec![0; self.0.ciphertext_size()];
        let written = self
            .0
            .encrypt(&OAEP_SHA1_MGF1SHA1, key, &mut wrapped, None)
            .map_err(failed)?
            .len();
        wrapped.truncate(written);
        Ok(wrapped)
    }
}

pub(crate) struct RsaPrivate(OaepPrivateDecryptingKey);

impl RsaPrivate {
    pub(crate) fn from_pkcs8(der: &[u8]) -> Result<Self, String> {
        one_item(der)?;
        let key = PrivateDecryptingKey::from_pkcs8(der).map_err(|e| e.to_string())?;
        OaepPrivateDecryptingKey::new(key)
            .map(Self)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn bits(&self) -> usize {
        self.0.key_size_bits()
    }

    pub(crate) fn unwrap(&self, oaep: Oaep, wrapped: &[u8]) -> Result<Zeroizing<Vec<u8>>, Failed> {
        let algorithm = match oaep {
            Oaep::Sha1 => &OAEP_SHA1_MGF1SHA1,
            Oaep::Sha256 => &OAEP_SHA256_MGF1SHA256,
        };
        let mut key = Zeroizing::new(vec![0; self.0.min_output_size()]);
        let written = self
            .0
            .decrypt(algorithm, wrapped, &mut key, None)
            .map_err(failed)?
            .len();
        key.truncate(written);
        Ok(key)
    }
}
