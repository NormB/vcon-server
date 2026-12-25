// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The one place of the server that calls a cryptographic library, but for
//! SQLCipher, which calls OpenSSL itself, and the AWS SDK, which signs its
//! requests itself. The cargo feature `aws-lc` (the default) or `openssl`
//! names the library, and a build has exactly one. A test
//! (`tests/crypto_seam.rs`) refuses a library's name in any other file,
//! tests aside. The `vcon` crate has a seam of its own, for the hashes and
//! the signed and encrypted forms of a vCon.
//!
//! A backend is a module with these items:
//!
//! ```text
//! fn library() -> String;        // As the library names itself
//! fn check() -> Result<(), String>;  // Whether this library can be used
//! struct Sha256;                 // Send
//! Sha256::new() -> Sha256;
//! Sha256::update(&mut self, part: &[u8]);
//! Sha256::finish(self) -> [u8; 32];
//! fn sha256(bytes: &[u8]) -> [u8; 32];
//! struct Sha384;                 // Send; as Sha256, and a hash of 48 bytes
//! fn hmac_sha256(key: &[u8], value: &[u8]) -> [u8; 32];
//! fn hkdf_sha256(salt: &[u8], ikm: &[u8], info: &[u8], out: &mut [u8]);
//! fn random(out: &mut [u8]);
//! fn same(one: &[u8], other: &[u8]) -> bool;
//! fn seal(key: &[u8], ad: &[u8], in_out: &mut [u8]) -> ([u8; NONCE_LEN], [u8; TAG_LEN]);
//! fn open(key: &[u8], nonce: &[u8; NONCE_LEN], ad: &[u8], in_out: &mut [u8])
//!     -> Result<usize, Refused>;
//! struct SigningKey;             // Send, Sync, erased when dropped
//! SigningKey::from_seed(scheme: SignatureScheme, seed: &[u8; 32]) -> SigningKey;
//! SigningKey::public(&self) -> &[u8];
//! SigningKey::sign(&self, message: &[u8]) -> Vec<u8>;
//! struct P256Key;                // Of `cert create`
//! P256Key::generate() -> P256Key;
//! P256Key::public(&self) -> &[u8];              // The uncompressed point
//! P256Key::sign(&self, message: &[u8]) -> Vec<u8>;  // ECDSA with SHA-256, DER
//! P256Key::pkcs8(&self) -> Zeroizing<Vec<u8>>;
//! fn verify(scheme: SignatureScheme, public: &[u8], message: &[u8], signature: &[u8]) -> bool;
//! fn one_step_kdf(shared: &[u8], info: &[u8], out: &mut [u8]);
//! fn counter_kdf(key: &[u8], info: &[u8], out: &mut [u8]);
//! fn pbkdf2_sha512(passphrase: &[u8], salt: &[u8], rounds: NonZeroU32, out: &mut [u8]);
//! fn kem_generate(out: &mut [u8; KEM_PRIVATE_LEN]);
//! fn kem_encapsulate(public: &[u8; KEM_LEN], secret: &mut [u8; KEM_SECRET_LEN])
//!     -> Result<[u8; KEM_LEN], Refused>;
//! fn kem_decapsulate(private: &[u8; KEM_PRIVATE_LEN], sent: &[u8; KEM_LEN],
//!     secret: &mut [u8; KEM_SECRET_LEN]) -> Result<(), Refused>;
//! struct P384Key;                // For ECDH, erased when dropped
//! P384Key::generate() -> P384Key;
//! P384Key::from_scalar(scalar: &[u8; P384_LEN]) -> Result<P384Key, Refused>;
//! P384Key::scalar(&self, out: &mut [u8; P384_LEN]);
//! P384Key::public(&self) -> &[u8; P384_POINT_LEN];
//! P384Key::agree(&self, theirs: &[u8; P384_POINT_LEN], secret: &mut [u8; P384_LEN])
//!     -> Result<(), Refused>;
//! mod tls;                       // cipher_suite, kx_group, default_provider
//! ```
//!
//! A key of `seal` and `open` is 32 bytes.
//!
//! The calls after `verify` are those of sealed backups (`seal/crypto.rs`).
//! `one_step_kdf` is the one-step KDF of SP 800-56C r2 with HMAC-SHA-384 and
//! its default salt, 128 zero bytes; `counter_kdf` is the KDF in counter
//! mode of SP 800-108 r1 with HMAC-SHA-384, the counter of 32 bits before
//! the fixed information. Both fill at most 48 bytes, so each is one HMAC.
//! `kem_` is ML-KEM-1024, its private key in the expanded form of FIPS 203;
//! the wrong private key gives another secret and is not refused. A secret
//! is written where the caller says, and a copy the library makes on the
//! heap is erased.
//!
//! `seal` answers the nonce it made. No call takes a nonce for encryption:
//! SP 800-38D asks that a nonce never comes twice under one key, and a
//! library that makes it itself is where that is held.
//!
//! A call without a `Result` cannot fail on input the server gives it. A
//! library that fails all the same is broken, or has no random numbers, and
//! to go on would be wrong: the call panics or ends the process.

#[cfg(not(any(feature = "aws-lc", feature = "openssl")))]
compile_error!(
    "vcon-server needs a cryptographic library: turn on the cargo feature aws-lc (a default \
     feature) or openssl"
);

// Not `compile_error!`: a tool that reads the source with every feature on, as
// CodeQL does, would take that for a file it cannot read.
const _: () = assert!(
    !cfg!(all(feature = "aws-lc", feature = "openssl")),
    "vcon-server uses one cryptographic library, and the cargo features aws-lc and openssl are \
     both on: for openssl, turn the default features off, as in `--no-default-features \
     --features openssl,s3,tui`"
);

#[cfg(feature = "aws-lc")]
#[path = "crypto/aws_lc.rs"]
mod backend;

#[allow(
    unsafe_code,
    reason = "calls of OpenSSL that the crate openssl does not have"
)]
#[cfg(all(feature = "openssl", not(feature = "aws-lc")))]
#[path = "crypto/openssl.rs"]
mod backend;

pub(crate) use backend::{
    P256Key, P384Key, Sha256, Sha384, SigningKey, counter_kdf, hkdf_sha256, hmac_sha256,
    kem_decapsulate, kem_encapsulate, kem_generate, one_step_kdf, open, pbkdf2_sha512, random,
    same, seal, sha256, tls, verify,
};

// libcrypto, which SQLCipher links in every build; openssl-sys binds neither
// of these.
#[allow(unsafe_code, reason = "two functions of a C library")]
unsafe extern "C" {
    fn OPENSSL_init_crypto(opts: u64, settings: *const std::ffi::c_void) -> std::ffi::c_int;
    fn OpenSSL_version(which: std::ffi::c_int) -> *const std::ffi::c_char;
}
const OPENSSL_INIT_NO_LOAD_CONFIG: u64 = 0x80;
const OPENSSL_VERSION: std::ffi::c_int = 0;

/// Keeps the host's OpenSSL configuration out of this process: OpenSSL
/// otherwise reads `openssl.cnf`, or the file `OPENSSL_CONF` names, at its
/// first use, and loads the providers it lists. Before every use of
/// OpenSSL, since it decides this once; after the first it only reads a
/// flag. Whether it worked.
#[allow(unsafe_code, reason = "a call of a C library")]
pub(crate) fn ignore_openssl_config() -> bool {
    // SAFETY: OpenSSL takes a null `settings`, and the call from any thread.
    unsafe { OPENSSL_init_crypto(OPENSSL_INIT_NO_LOAD_CONFIG, std::ptr::null()) == 1 }
}

/// Makes the cryptographic library ready. The binary calls it before
/// anything else, on its first thread.
///
/// # Errors
///
/// Why the library cannot be used: what is needed, and what is there.
pub fn initialize() -> Result<(), String> {
    if !ignore_openssl_config() {
        return Err("OpenSSL could not be set up".to_owned());
    }
    backend::check()
}

/// The cryptographic library of this build, as it names itself: `AWS-LC`,
/// or `OpenSSL <version> <date>`.
#[must_use]
pub fn library() -> String {
    backend::library()
}

/// What `vcon-server --version` prints after the program's name: its
/// version, and on a line of its own the library of this build and the
/// OpenSSL that encrypts the catalogs.
#[must_use]
#[allow(unsafe_code, reason = "a call of a C library")]
pub fn version_text() -> &'static str {
    static TEXT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        // SAFETY: the call takes a number, from any thread.
        let name = unsafe { OpenSSL_version(OPENSSL_VERSION) };
        // SAFETY: OpenSSL answers a pointer to a text that ends in a zero
        // byte and lives as long as the process.
        let catalogs = unsafe { std::ffi::CStr::from_ptr(name) };
        format!(
            "{}\ncryptography: {}; catalogs: {}",
            env!("CARGO_PKG_VERSION"),
            library(),
            catalogs.to_string_lossy()
        )
    });
    &TEXT
}

/// The bytes of an AES-GCM nonce: the 96 bits of SP 800-38D 8.2.2.
pub(crate) const NONCE_LEN: usize = 12;
/// The bytes of an AES-GCM tag.
pub(crate) const TAG_LEN: usize = 16;

/// The bytes of an ML-KEM-1024 public key, and of what it encapsulates to.
pub(crate) const KEM_LEN: usize = 1568;
/// The bytes of an ML-KEM-1024 private key in FIPS 203's expanded form.
pub(crate) const KEM_PRIVATE_LEN: usize = 3168;
/// The bytes of the secret ML-KEM gives.
pub(crate) const KEM_SECRET_LEN: usize = 32;
/// The bytes of a P-384 scalar, and of the secret ECDH gives.
pub(crate) const P384_LEN: usize = 48;
/// The bytes of an uncompressed P-384 point.
pub(crate) const P384_POINT_LEN: usize = 97;
/// The bytes of a SHA-384, and the most either KDF fills.
pub(crate) const SHA384_LEN: usize = 48;

/// AES-256-GCM did not open, or a key is none. It says no more, so a caller
/// cannot tell which part was wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refused;

/// A signature scheme of the audit log's checkpoints. Every private key is
/// a seed of 32 bytes, and no two schemes have public keys of one length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureScheme {
    /// Ed25519 (RFC 8032).
    Ed25519,
    /// ML-DSA-44 (FIPS 204), as the next two with an empty context.
    MlDsa44,
    /// ML-DSA-65 (FIPS 204).
    MlDsa65,
    /// ML-DSA-87 (FIPS 204).
    MlDsa87,
}

impl SignatureScheme {
    /// Every scheme.
    pub const ALL: [SignatureScheme; 4] = [
        SignatureScheme::Ed25519,
        SignatureScheme::MlDsa44,
        SignatureScheme::MlDsa65,
        SignatureScheme::MlDsa87,
    ];

    /// The bytes of a public key.
    #[must_use]
    pub const fn public_len(self) -> usize {
        match self {
            SignatureScheme::Ed25519 => 32,
            SignatureScheme::MlDsa44 => 1312,
            SignatureScheme::MlDsa65 => 1952,
            SignatureScheme::MlDsa87 => 2592,
        }
    }

    /// The bytes of a signature.
    #[must_use]
    pub const fn signature_len(self) -> usize {
        match self {
            SignatureScheme::Ed25519 => 64,
            SignatureScheme::MlDsa44 => 2420,
            SignatureScheme::MlDsa65 => 3309,
            SignatureScheme::MlDsa87 => 4627,
        }
    }
}

/// `N` random bytes.
pub(crate) fn random_bytes<const N: usize>() -> [u8; N] {
    // Not `[0; N]`, which CodeQL would take for the value the caller gets.
    let mut bytes = std::array::from_fn(|_| u8::default());
    random(&mut bytes);
    bytes
}

#[cfg(test)]
pub(crate) mod tests;
