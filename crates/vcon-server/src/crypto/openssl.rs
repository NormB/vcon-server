// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The backend on the system's OpenSSL 3.5 or later, through the crate
//! `openssl`, and `rustls-openssl` for TLS.
//!
//! It uses the calls that go through a provider (`EVP_`); `openssl::sha`
//! does not. What OpenSSL has to give and cannot is a broken installation,
//! and the call panics: to go on without it would be wrong.

use std::borrow::Cow;
use std::ffi::c_int;
use std::sync::LazyLock;

use foreign_types::ForeignTypeRef;
use openssl::bn::BigNum;
use openssl::cipher::Cipher;
use openssl::cipher_ctx::{CipherCtx, CipherCtxRef};
use openssl::ecdsa::EcdsaSig;
use openssl::error::ErrorStack;
use openssl::kdf::HkdfMode;
use openssl::md::{Md, MdRef};
use openssl::md_ctx::MdCtx;
use openssl::pkey::{Id, PKey, Private, Public};
use openssl::rsa::{Padding, Rsa};
use zeroize::{Zeroize, Zeroizing};

use super::{NONCE_LEN, PublicKey, Refused, TAG_LEN};

#[path = "openssl_tls.rs"]
pub(crate) mod tls;

/// The first version with ML-DSA and ML-KEM.
const OLDEST: i64 = 0x3050_0000;

/// The most bytes given to OpenSSL at once, which counts them in an `int`.
const AT_ONCE: usize = 1 << 30;

unsafe extern "C" {
    /// libcrypto 3.0 and later; the crate `openssl` does not bind it.
    fn EVP_CIPHER_CTX_get_original_iv(
        ctx: *mut std::ffi::c_void,
        buf: *mut std::ffi::c_void,
        len: usize,
    ) -> c_int;
}

/// The library as it names itself: `OpenSSL <version> <date>`.
pub(crate) fn library() -> String {
    set_up();
    openssl::version::version().to_owned()
}

/// Whether the library that runs is one this build can use. A program built
/// with a newer one can still meet an older one.
///
/// # Errors
///
/// What is needed and what is there.
pub(crate) fn check() -> Result<(), String> {
    set_up();
    check_version(openssl::version::number(), openssl::version::version())
}

/// [`check`] of the library with this number, which calls itself `name`.
fn check_version(number: i64, name: &str) -> Result<(), String> {
    if number < OLDEST {
        return Err(format!(
            "this build needs OpenSSL 3.5 or later, and the system's is {name}"
        ));
    }
    Ok(())
}

/// Decides, before the first use of OpenSSL, that it reads no
/// configuration of the host. Every way into the library here goes through
/// it.
fn set_up() {
    static DONE: LazyLock<bool> = LazyLock::new(super::ignore_openssl_config);
    assert!(*DONE, "OpenSSL could not be set up");
}

/// A result of a call that cannot fail on what it is given.
fn sound<T>(what: &str, result: Result<T, ErrorStack>) -> T {
    result.unwrap_or_else(|e| panic!("OpenSSL has no working {what}: {e}"))
}

fn sha256_md() -> &'static MdRef {
    // Fetched once: an audit log makes very many hashes of a few bytes.
    static SHA256: LazyLock<Md> = LazyLock::new(|| {
        set_up();
        sound("SHA-256", Md::fetch(None, "SHA2-256", None))
    });
    &SHA256
}

fn sha384() -> &'static MdRef {
    static SHA384: LazyLock<Md> = LazyLock::new(|| {
        set_up();
        sound("SHA-384", Md::fetch(None, "SHA2-384", None))
    });
    &SHA384
}

pub(crate) struct Sha256(MdCtx);

impl Sha256 {
    pub(crate) fn new() -> Self {
        Self(sound(
            "SHA-256",
            MdCtx::new().and_then(|mut context| {
                context.digest_init(sha256_md())?;
                Ok(context)
            }),
        ))
    }

    pub(crate) fn update(&mut self, part: &[u8]) {
        sound("SHA-256", self.0.digest_update(part));
    }

    pub(crate) fn finish(mut self) -> [u8; 32] {
        let mut out = [0; 32];
        sound("SHA-256", self.0.digest_final(&mut out));
        out
    }
}

/// OpenSSL has no hash without a context of its own to allocate.
pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(bytes);
    hash.finish()
}

pub(crate) fn hmac_sha256(key: &[u8], value: &[u8]) -> [u8; 32] {
    let mac = || {
        let key = PKey::hmac(key)?;
        let mut context = MdCtx::new()?;
        context.digest_sign_init(Some(sha256_md()), &key)?;
        let mut out = [0; 32];
        context.digest_sign(value, Some(&mut out))?;
        Ok(out)
    };
    sound("HMAC-SHA-256", mac())
}

/// HKDF (RFC 5869) with SHA-256, filling `out`.
pub(crate) fn hkdf_sha256(salt: &[u8], ikm: &[u8], info: &[u8], out: &mut [u8]) {
    sound(
        "HKDF",
        openssl::kdf::hkdf(
            sha256_md(),
            ikm,
            // No salt is a hash's length of zeros (RFC 5869, section 2.2).
            Some(if salt.is_empty() { &[0; 32] } else { salt }),
            Some(info),
            HkdfMode::ExtractAndExpand,
            None,
            out,
        ),
    );
}

/// Fills `out` from the library's generator, the one for secrets.
pub(crate) fn random(out: &mut [u8]) {
    set_up();
    sound("random numbers", openssl::rand::rand_priv_bytes(out));
}

/// Whether two byte strings are equal, in time that does not depend on
/// where they differ.
pub(crate) fn same(one: &[u8], other: &[u8]) -> bool {
    one.len() == other.len() && openssl::memcmp::eq(one, other)
}

fn aes_256_gcm() -> &'static Cipher {
    static AES: LazyLock<Cipher> = LazyLock::new(|| {
        set_up();
        sound("AES-256-GCM", Cipher::fetch(None, "AES-256-GCM", None))
    });
    &AES
}

/// The nonce of `context`, which OpenSSL made when it was given none.
fn made_nonce(context: &CipherCtxRef) -> Result<[u8; NONCE_LEN], ErrorStack> {
    let mut nonce = [0; NONCE_LEN];
    // SAFETY: the context is live, and OpenSSL writes at most the length it
    // is given, which is the buffer's.
    let done = unsafe {
        EVP_CIPHER_CTX_get_original_iv(
            context.as_ptr().cast(),
            nonce.as_mut_ptr().cast(),
            nonce.len(),
        )
    };
    if done == 1 {
        Ok(nonce)
    } else {
        Err(ErrorStack::get())
    }
}

/// Encrypts `in_out` in place with AES-256-GCM under a nonce OpenSSL draws
/// at random inside the call, and answers that nonce and the tag.
pub(crate) fn seal(key: &[u8], ad: &[u8], in_out: &mut [u8]) -> ([u8; NONCE_LEN], [u8; TAG_LEN]) {
    let mut seal = || {
        let mut context = CipherCtx::new()?;
        // With a key and no nonce, OpenSSL makes the nonce itself, 96 random
        // bits, at the first byte it is given.
        context.encrypt_init(Some(aes_256_gcm()), Some(key), None)?;
        context.cipher_update(ad, None)?;
        for part in in_out.chunks_mut(AT_ONCE) {
            let len = part.len();
            context.cipher_update_inplace(part, len)?;
        }
        context.cipher_final(&mut [])?;
        let mut tag = [0; TAG_LEN];
        context.tag(&mut tag)?;
        Ok((made_nonce(&context)?, tag))
    };
    sound("AES-256-GCM", seal())
}

/// Decrypts ciphertext followed by its tag in place and answers the length
/// of the plaintext now at the start of `in_out`. When it is refused,
/// `in_out` is erased, so nobody reads what was not authentic.
pub(crate) fn open(
    key: &[u8],
    nonce: &[u8; NONCE_LEN],
    ad: &[u8],
    in_out: &mut [u8],
) -> Result<usize, Refused> {
    let len = in_out.len().checked_sub(TAG_LEN).ok_or(Refused)?;
    let (text, tag) = in_out.split_at_mut(len);
    let mut open = || {
        let mut context = CipherCtx::new()?;
        context.decrypt_init(Some(aes_256_gcm()), Some(key), Some(nonce))?;
        context.set_tag(tag)?;
        context.cipher_update(ad, None)?;
        for part in text.chunks_mut(AT_ONCE) {
            let len = part.len();
            context.cipher_update_inplace(part, len)?;
        }
        context.cipher_final(&mut [])?;
        Ok::<_, ErrorStack>(())
    };
    if open().is_err() {
        in_out.zeroize();
        return Err(Refused);
    }
    Ok(len)
}

/// A new ECDSA key on P-256 and its public point.
pub(crate) struct P256Key {
    key: PKey<Private>,
    public: Vec<u8>,
}

impl P256Key {
    pub(crate) fn generate() -> Self {
        set_up();
        let key = sound("P-256", PKey::ec_gen("P-256"));
        let public = sound("P-256", key.public_key_to_der())
            .strip_prefix(P256_SPKI)
            .expect("a P-256 key has one encoding")
            .to_vec();
        Self { key, public }
    }

    pub(crate) fn public(&self) -> &[u8] {
        &self.public
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Vec<u8> {
        let sign = || {
            let mut context = MdCtx::new()?;
            context.digest_sign_init(Some(Md::sha256()), &self.key)?;
            context.digest_sign_update(message)?;
            let mut out = Vec::new();
            context.digest_sign_final_to_vec(&mut out)?;
            Ok(out)
        };
        sound("P-256", sign())
    }

    pub(crate) fn pkcs8(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(sound("P-256", self.key.private_key_to_pkcs8()))
    }
}

pub(crate) struct Ed25519Key {
    key: PKey<Private>,
    public: [u8; 32],
}

impl Ed25519Key {
    pub(crate) fn from_seed(seed: &[u8; 32]) -> Self {
        set_up();
        let key = sound(
            "Ed25519",
            PKey::private_key_from_raw_bytes(seed, Id::ED25519),
        );
        let public = sound("Ed25519", key.raw_public_key())
            .try_into()
            .expect("an Ed25519 key is 32 bytes");
        Self { key, public }
    }

    pub(crate) fn public(&self) -> [u8; 32] {
        self.public
    }

    pub(crate) fn sign(&self, message: &[u8]) -> [u8; 64] {
        let sign = || {
            let mut context = MdCtx::new()?;
            context.digest_sign_init(None, &self.key)?;
            let mut out = [0; 64];
            context.digest_sign(message, Some(&mut out))?;
            Ok(out)
        };
        sound("Ed25519", sign())
    }
}

/// The DER encoding of a `SubjectPublicKeyInfo` up to the raw key. Every
/// length in it is fixed, so it has one form.
const P256_SPKI: &[u8] = b"\x30\x59\x30\x13\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\
    \x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07\x03\x42\x00";
const P384_SPKI: &[u8] = b"\x30\x76\x30\x10\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\
    \x06\x05\x2b\x81\x04\x00\x22\x03\x62\x00";
const ED25519_SPKI: &[u8] = b"\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00";

/// The key whose raw form of `len` bytes is `raw`. OpenSSL reads one that is
/// longer than its header says, so the length is checked here.
fn from_raw(spki: &[u8], raw: &[u8], len: usize) -> Option<PKey<Public>> {
    (raw.len() == len)
        .then(|| PKey::public_key_from_der(&[spki, raw].concat()).ok())
        .flatten()
}

/// The uncompressed point `raw` as a key.
fn point(spki: &[u8], raw: &[u8], len: usize) -> Option<PKey<Public>> {
    (raw.first() == Some(&4))
        .then(|| from_raw(spki, raw, len))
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
    set_up();
    // The key, the hash of the scheme, and the signature as OpenSSL reads it.
    let found = match key {
        PublicKey::Rs256 { n, e } => {
            let key = || {
                let (n, e) = (BigNum::from_slice(n)?, BigNum::from_slice(e)?);
                PKey::from_rsa(Rsa::from_public_components(n, e)?)
            };
            let key = key().map_err(|_: ErrorStack| ()).ok();
            key.map(|key| (key, Some(sha256_md()), Cow::Borrowed(signature)))
        }
        PublicKey::Es256(raw) => point(P256_SPKI, raw, 65)
            .zip(ecdsa_der(signature, 32))
            .map(|(key, der)| (key, Some(sha256_md()), Cow::Owned(der))),
        PublicKey::Es384(raw) => point(P384_SPKI, raw, 97)
            .zip(ecdsa_der(signature, 48))
            .map(|(key, der)| (key, Some(sha384()), Cow::Owned(der))),
        PublicKey::Ed25519(raw) => {
            from_raw(ED25519_SPKI, raw, 32).map(|key| (key, None, Cow::Borrowed(signature)))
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

#[cfg(test)]
mod version_tests {
    use super::check_version;

    #[test]
    fn an_older_library_is_refused_by_name() {
        assert_eq!(
            check_version(0x3000_0100, "OpenSSL 3.0.16 11 Feb 2025"),
            Err(
                "this build needs OpenSSL 3.5 or later, and the system's is OpenSSL 3.0.16 11 Feb \
                 2025"
                    .to_owned()
            ),
            "3.0"
        );
        assert!(check_version(0x3040_00f0, "3.4").is_err(), "all of 3.4");
        for number in [0x3050_0000, 0x3050_00a0, 0x4000_0040] {
            assert_eq!(check_version(number, "later"), Ok(()), "{number:x}");
        }
    }
}
