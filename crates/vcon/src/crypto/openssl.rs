// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The backend on the system's OpenSSL, through the crate `openssl`.
//!
//! It uses the calls that go through a provider (`EVP_`), and refuses what
//! AWS-LC refuses where OpenSSL alone would not: a DER text with bytes after
//! it, and an RSA key of another size or with an exponent of more than 33
//! bits.

use std::borrow::Cow;

use openssl::bn::BigNum;
use openssl::ecdsa::EcdsaSig;
use openssl::encrypt::{Decrypter, Encrypter};
use openssl::error::ErrorStack;
use openssl::hash::MessageDigest;
use openssl::md::Md;
use openssl::md_ctx::MdCtx;
use openssl::pkey::{HasPublic, KeyType, PKey, PKeyRef, Private, Public};
use openssl::rsa::{Padding, Rsa};
use openssl::sign::Signer;
use openssl::symm::{Cipher, Crypter, Mode};
use zeroize::{Zeroize, Zeroizing};

use super::{Failed, Hash, MlDsaSet, Oaep, PublicKey, is_one_item};

/// The bits an RSA key may have, as with AWS-LC.
const RSA_BITS: std::ops::RangeInclusive<u32> = 2048..=8192;
/// The most bits its public exponent may have.
const EXPONENT_BITS: i32 = 33;

fn failed(_: ErrorStack) -> Failed {
    Failed
}

pub(crate) fn hash(algorithm: Hash, content: &[u8]) -> Vec<u8> {
    let algorithm = match algorithm {
        Hash::Sha256 => MessageDigest::sha256(),
        Hash::Sha384 => MessageDigest::sha384(),
        Hash::Sha512 => MessageDigest::sha512(),
    };
    // OpenSSL without SHA-2 is broken, and no caller can do anything about
    // it.
    openssl::hash::hash(algorithm, content)
        .expect("OpenSSL has no working SHA-2")
        .to_vec()
}

pub(crate) fn hmac_sha512(key: &[u8], parts: &[&[u8]]) -> [u8; 64] {
    let mac = || {
        let key = PKey::hmac(key)?;
        let mut signer = Signer::new(MessageDigest::sha512(), &key)?;
        for part in parts {
            signer.update(part)?;
        }
        let mut out = [0; 64];
        signer.sign(&mut out)?;
        Ok::<_, ErrorStack>(out)
    };
    mac().expect("OpenSSL has no working HMAC-SHA-512")
}

pub(crate) fn random(out: &mut [u8]) -> Result<(), Failed> {
    openssl::rand::rand_priv_bytes(out).map_err(failed)
}

pub(crate) fn same(one: &[u8], other: &[u8]) -> bool {
    one.len() == other.len() && openssl::memcmp::eq(one, other)
}

/// `input` through AES-256-CBC with PKCS #7 padding, one way or the other.
/// The buffer is erased when the call fails or its owner drops it.
fn cbc(mode: Mode, key: &[u8], iv: &[u8; 16], input: &[u8]) -> Result<Zeroizing<Vec<u8>>, Failed> {
    let cipher = Cipher::aes_256_cbc();
    if key.len() != cipher.key_len() {
        return Err(Failed);
    }
    let mut out = Zeroizing::new(vec![0; input.len() + cipher.block_size()]);
    let mut crypter = Crypter::new(cipher, mode, key, Some(iv)).map_err(failed)?;
    let written = crypter.update(input, &mut out).map_err(failed)?;
    let rest = crypter.finalize(&mut out[written..]).map_err(failed)?;
    out.truncate(written + rest);
    Ok(out)
}

pub(crate) fn cbc_encrypt(key: &[u8], iv: &[u8; 16], plaintext: &[u8]) -> Result<Vec<u8>, Failed> {
    cbc(Mode::Encrypt, key, iv, plaintext).map(|mut out| std::mem::take(&mut *out))
}

pub(crate) fn cbc_decrypt(key: &[u8], iv: &[u8; 16], in_out: &mut Vec<u8>) -> Result<(), Failed> {
    let mut out = cbc(Mode::Decrypt, key, iv, in_out)?;
    in_out.zeroize();
    std::mem::swap(in_out, &mut *out);
    Ok(())
}

/// The rule for every RSA key here.
fn check_rsa<T: HasPublic>(key: &PKeyRef<T>) -> Result<(), String> {
    let rsa = key.rsa().map_err(|_| "it is not an RSA key".to_owned())?;
    if !RSA_BITS.contains(&key.bits()) {
        return Err(format!(
            "it has {} bits, not {} to {}",
            key.bits(),
            RSA_BITS.start(),
            RSA_BITS.end()
        ));
    }
    if rsa.e().num_bits() > EXPONENT_BITS {
        return Err(format!("its exponent has more than {EXPONENT_BITS} bits"));
    }
    Ok(())
}

fn private_key(der: &[u8]) -> Result<PKey<Private>, String> {
    if !is_one_item(der) {
        return Err("it is not one PKCS #8 key".to_owned());
    }
    let key = PKey::private_key_from_pkcs8(der)
        .map_err(|_| "it is not an unencrypted PKCS #8 key".to_owned())?;
    check_rsa(&key)?;
    match key.rsa().and_then(|rsa| rsa.check_key()) {
        Ok(true) => Ok(key),
        _ => Err("its numbers do not fit together".to_owned()),
    }
}

pub(crate) struct RsaSigner(PKey<Private>);

impl RsaSigner {
    pub(crate) fn from_pkcs8(der: &[u8]) -> Result<Self, String> {
        private_key(der).map(Self)
    }

    pub(crate) fn modulus_len(&self) -> usize {
        self.0.size()
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Failed> {
        let mut signer = Signer::new(MessageDigest::sha256(), &self.0).map_err(failed)?;
        signer.set_rsa_padding(Padding::PKCS1).map_err(failed)?;
        signer.sign_oneshot_to_vec(message).map_err(failed)
    }
}

pub(crate) struct MlDsaSigner {
    key: PKey<Private>,
    public: Vec<u8>,
}

const fn key_type(set: MlDsaSet) -> KeyType {
    match set {
        MlDsaSet::MlDsa44 => KeyType::ML_DSA_44,
        MlDsaSet::MlDsa65 => KeyType::ML_DSA_65,
        MlDsaSet::MlDsa87 => KeyType::ML_DSA_87,
    }
}

impl MlDsaSigner {
    fn new(key: PKey<Private>) -> Result<Self, Failed> {
        let public = key.raw_public_key().map_err(failed)?;
        Ok(Self { key, public })
    }

    pub(crate) fn from_pkcs8(set: MlDsaSet, der: &[u8]) -> Result<Self, Failed> {
        let key = PKey::private_key_from_pkcs8(der).map_err(failed)?;
        if key.is_a(key_type(set)) {
            Self::new(key)
        } else {
            Err(Failed)
        }
    }

    pub(crate) fn from_seed(set: MlDsaSet, seed: &[u8; 32]) -> Result<Self, Failed> {
        PKey::private_key_from_seed(None, key_type(set), None, seed)
            .map_err(failed)
            .and_then(Self::new)
    }

    pub(crate) fn public(&self) -> &[u8] {
        &self.public
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Failed> {
        let sign = || {
            let mut context = MdCtx::new()?;
            context.digest_sign_init(None, &self.key)?;
            let mut signature = Vec::new();
            context.digest_sign_to_vec(message, &mut signature)?;
            Ok(signature)
        };
        sign().map_err(failed)
    }
}

/// The DER encoding of a `SubjectPublicKeyInfo` up to the raw key. Every
/// length in it is fixed, so it has one form.
const P256_SPKI: &[u8] = b"\x30\x59\x30\x13\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\
    \x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07\x03\x42\x00";
const P384_SPKI: &[u8] = b"\x30\x76\x30\x10\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\
    \x06\x05\x2b\x81\x04\x00\x22\x03\x62\x00";

/// The uncompressed point `raw` of `len` bytes as a key. OpenSSL reads one
/// that is longer than its header says, so the length is checked here.
fn point(spki: &[u8], raw: &[u8], len: usize) -> Option<PKey<Public>> {
    (raw.len() == len && raw[0] == 4)
        .then(|| PKey::public_key_from_der(&[spki, raw].concat()).ok())
        .flatten()
}

/// r and s, each of `half` bytes, in the form OpenSSL reads.
fn ecdsa_der(signature: &[u8], half: usize) -> Option<Vec<u8>> {
    if signature.len() != 2 * half {
        return None;
    }
    let (r, s) = signature.split_at(half);
    let number = |half: &[u8]| BigNum::from_slice(half).ok();
    EcdsaSig::from_private_components(number(r)?, number(s)?)
        .and_then(|signature| signature.to_der())
        .ok()
}

pub(crate) fn verify(key: PublicKey<'_>, message: &[u8], signature: &[u8]) -> bool {
    let named = |name, raw| PKey::public_key_from_raw_bytes_ex(None, name, None, raw).ok();
    // The key, the hash of the scheme, and the signature as OpenSSL reads it.
    let found = match key {
        PublicKey::Rs256 { n, e } => {
            let key = || {
                let (n, e) = (BigNum::from_slice(n)?, BigNum::from_slice(e)?);
                PKey::from_rsa(Rsa::from_public_components(n, e)?)
            };
            key()
                .ok()
                .map(|key| (key, Some(Md::sha256()), Cow::Borrowed(signature)))
        }
        PublicKey::Es256(raw) => point(P256_SPKI, raw, 65)
            .zip(ecdsa_der(signature, 32))
            .map(|(key, der)| (key, Some(Md::sha256()), Cow::Owned(der))),
        PublicKey::Es384(raw) => point(P384_SPKI, raw, 97)
            .zip(ecdsa_der(signature, 48))
            .map(|(key, der)| (key, Some(Md::sha384()), Cow::Owned(der))),
        PublicKey::Ed25519(raw) => {
            named(KeyType::ED25519, raw).map(|key| (key, None, Cow::Borrowed(signature)))
        }
        PublicKey::MlDsa(set, raw) => {
            named(key_type(set), raw).map(|key| (key, None, Cow::Borrowed(signature)))
        }
    };
    let Some((public, digest, signature)) = found else {
        return false;
    };
    let check = || -> Result<bool, ErrorStack> {
        let mut context = MdCtx::new()?;
        let options = context.digest_verify_init(digest, &public)?;
        if matches!(key, PublicKey::Rs256 { .. }) {
            options.set_rsa_padding(Padding::PKCS1)?;
        }
        context.digest_verify(message, &signature)
    };
    // An error is a signature that OpenSSL cannot even read.
    check().unwrap_or(false)
}

/// The hash of OAEP and of its MGF1.
fn oaep_digest(oaep: Oaep) -> MessageDigest {
    match oaep {
        Oaep::Sha1 => MessageDigest::sha1(),
        Oaep::Sha256 => MessageDigest::sha256(),
    }
}

pub(crate) struct RsaPublic(PKey<Public>);

impl RsaPublic {
    pub(crate) fn from_spki(der: &[u8]) -> Result<Self, String> {
        let refused = || "it is not a SubjectPublicKeyInfo".to_owned();
        if !is_one_item(der) {
            return Err(refused());
        }
        let key = PKey::public_key_from_der(der).map_err(|_| refused())?;
        check_rsa(&key)?;
        Ok(Self(key))
    }

    pub(crate) fn bits(&self) -> usize {
        self.0.size() * 8
    }

    pub(crate) fn wrap(&self, key: &[u8]) -> Result<Vec<u8>, Failed> {
        let wrap = || {
            let digest = oaep_digest(Oaep::Sha1);
            let mut encrypter = Encrypter::new(&self.0)?;
            encrypter.set_rsa_padding(Padding::PKCS1_OAEP)?;
            encrypter.set_rsa_oaep_md(digest)?;
            encrypter.set_rsa_mgf1_md(digest)?;
            let mut out = vec![0; encrypter.encrypt_len(key)?];
            let written = encrypter.encrypt(key, &mut out)?;
            out.truncate(written);
            Ok(out)
        };
        wrap().map_err(failed)
    }
}

pub(crate) struct RsaPrivate(PKey<Private>);

impl RsaPrivate {
    pub(crate) fn from_pkcs8(der: &[u8]) -> Result<Self, String> {
        private_key(der).map(Self)
    }

    pub(crate) fn bits(&self) -> usize {
        self.0.size() * 8
    }

    pub(crate) fn unwrap(&self, oaep: Oaep, wrapped: &[u8]) -> Result<Zeroizing<Vec<u8>>, Failed> {
        let unwrap = || {
            let digest = oaep_digest(oaep);
            let mut decrypter = Decrypter::new(&self.0)?;
            decrypter.set_rsa_padding(Padding::PKCS1_OAEP)?;
            decrypter.set_rsa_oaep_md(digest)?;
            decrypter.set_rsa_mgf1_md(digest)?;
            let mut out = Zeroizing::new(vec![0; decrypter.decrypt_len(wrapped)?]);
            let written = decrypter.decrypt(wrapped, &mut out)?;
            out.truncate(written);
            Ok(out)
        };
        unwrap().map_err(failed)
    }
}
