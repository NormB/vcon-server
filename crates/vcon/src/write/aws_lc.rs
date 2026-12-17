// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The algorithms core-05 recommends for the signed and encrypted forms,
//! made with AWS-LC (the `aws-lc-rs` crate) behind the `aws-lc` feature:
//! [`Rs256`] signs (6.2.2: `alg` SHOULD be `RS256`), [`RsaOaep`] wraps the
//! content key (6.3.3: `alg` SHOULD be `RSA-OAEP`) and [`A256CbcHs512`]
//! encrypts the plaintext (6.3.1: `enc` SHOULD be `A256CBC-HS512`). Each
//! is one of the traits [`sign`](super::sign) and
//! [`encrypt`](super::encrypt) take, so a caller with its own keys or
//! algorithms can still bring them instead.
//!
//! Unlike the rest of `vcon::write`, these draw random numbers, from the
//! operating system through AWS-LC: the content key, the initialization
//! vector and RSA-OAEP's seed.

use std::fmt;

use aws_lc_rs::cipher::{
    AES_256, DecryptionContext, EncryptionContext, PaddedBlockDecryptingKey,
    PaddedBlockEncryptingKey, UnboundCipherKey,
};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::hmac;
use aws_lc_rs::iv::FixedLength;
use aws_lc_rs::rand::{SystemRandom, fill};
use aws_lc_rs::rsa::{
    OAEP_SHA1_MGF1SHA1, OAEP_SHA256_MGF1SHA256, OaepPrivateDecryptingKey, OaepPublicEncryptingKey,
    PrivateDecryptingKey, PublicEncryptingKey,
};
use aws_lc_rs::signature::{RSA_PKCS1_SHA256, RsaKeyPair};

use super::jose::{Chain, ContentEncrypter, CryptoError, KeyEncrypter, Sealed, Signer, Zeroizing};
use crate::decrypt::{ContentDecrypter, KeyDecrypter};

/// The bytes of an A256CBC-HS512 content key: a 32-byte HMAC key, then a
/// 32-byte AES key (RFC 7518, section 5.2.2).
const CEK_LEN: usize = 64;
/// The bytes of each half of the content key.
const HALF: usize = CEK_LEN / 2;
/// The bytes of an AES-CBC initialization vector.
const IV_LEN: usize = 16;

/// Signs with RSASSA-PKCS1-v1_5 and SHA-256, JWS `alg` `RS256`
/// (RFC 7518, section 3.3), under an RSA key of 2048 to 8192 bits.
///
/// # Examples
///
/// ```
/// use vcon::write::{Chain, Rs256};
///
/// // Not an RSA private key: refused before anything is signed.
/// let chain = Chain::X5u("https://example.com/chain.pem".to_owned());
/// assert!(Rs256::from_pkcs8(&[0x30, 0x00], chain).is_err(), "no key");
/// ```
pub struct Rs256 {
    key: RsaKeyPair,
    chain: Chain,
}

impl Rs256 {
    /// A signer for `pkcs8`, an RSA private key in PKCS #8 DER
    /// (RFC 5208), identified by `chain`, whose first certificate is the
    /// key's own.
    ///
    /// # Errors
    ///
    /// A [`CryptoError`] if `pkcs8` is not an RSA private key, or its
    /// modulus is under 2048 bits (RFC 7518, section 3.3) or over 8192.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Chain, Rs256};
    ///
    /// let chain = Chain::X5u("https://example.com/chain.pem".to_owned());
    /// let refused = Rs256::from_pkcs8(b"not DER", chain).expect_err("no key");
    /// assert!(refused.to_string().starts_with("RS256"), "names the algorithm");
    /// ```
    pub fn from_pkcs8(pkcs8: &[u8], chain: Chain) -> Result<Rs256, CryptoError> {
        let key = RsaKeyPair::from_pkcs8(pkcs8)
            .map_err(|e| CryptoError::new(format!("RS256: the private key is refused: {e}")))?;
        Ok(Rs256 { key, chain })
    }
}

impl fmt::Debug for Rs256 {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.debug_struct("Rs256")
            .field("modulus_bytes", &self.key.public_modulus_len())
            .field("chain", &self.chain)
            .finish_non_exhaustive()
    }
}

impl Signer for Rs256 {
    fn alg(&self) -> &str {
        "RS256"
    }

    fn chain(&self) -> &Chain {
        &self.chain
    }

    fn sign(&self, input: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut signature = vec![0; self.key.public_modulus_len()];
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                input,
                &mut signature,
            )
            .map_err(|_| CryptoError::new("RS256: the signature could not be made"))?;
        Ok(signature)
    }
}

/// Wraps a content key with RSAES-OAEP, SHA-1 and MGF1 with SHA-1, JWE
/// `alg` `RSA-OAEP` (RFC 7518, section 4.3), for a recipient's RSA public
/// key of 2048 to 8192 bits.
///
/// # Examples
///
/// ```
/// use vcon::write::RsaOaep;
///
/// // Not a public key: refused before anything is encrypted.
/// assert!(RsaOaep::from_spki(&[0x30, 0x00]).is_err(), "no key");
/// ```
pub struct RsaOaep {
    key: OaepPublicEncryptingKey,
}

impl RsaOaep {
    /// The recipient whose RSA public key is `spki`, an X.509
    /// SubjectPublicKeyInfo in DER (RFC 5280, section 4.1).
    ///
    /// # Errors
    ///
    /// A [`CryptoError`] if `spki` is not an RSA public key, or its modulus
    /// is under 2048 bits (RFC 7518, section 4.3) or over 8192.
    ///
    /// # Examples
    ///
    /// ```
    /// let refused = vcon::write::RsaOaep::from_spki(b"not DER").expect_err("no key");
    /// assert!(refused.to_string().starts_with("RSA-OAEP"), "names the algorithm");
    /// ```
    pub fn from_spki(spki: &[u8]) -> Result<RsaOaep, CryptoError> {
        let refused = |e: &dyn fmt::Display| {
            CryptoError::new(format!("RSA-OAEP: the public key is refused: {e}"))
        };
        let public = PublicEncryptingKey::from_der(spki).map_err(|e| refused(&e))?;
        let key = OaepPublicEncryptingKey::new(public).map_err(|e| refused(&e))?;
        Ok(RsaOaep { key })
    }
}

impl fmt::Debug for RsaOaep {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.debug_struct("RsaOaep")
            .field("modulus_bits", &self.key.key_size_bits())
            .finish()
    }
}

impl KeyEncrypter for RsaOaep {
    fn alg(&self) -> &str {
        "RSA-OAEP"
    }

    fn encrypt_key(&self, cek: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut wrapped = vec![0; self.key.ciphertext_size()];
        let written = self
            .key
            .encrypt(&OAEP_SHA1_MGF1SHA1, cek, &mut wrapped, None)
            .map_err(|_| CryptoError::new("RSA-OAEP: the content key could not be wrapped"))?
            .len();
        wrapped.truncate(written);
        Ok(wrapped)
    }
}

/// Unwraps a content key with a recipient's RSA private key of 2048 to
/// 8192 bits, wrapped with RSAES-OAEP: JWE `alg` `RSA-OAEP` (SHA-1, RFC
/// 7518, section 4.3) or `RSA-OAEP-256` (SHA-256, section 4.3). Its Debug
/// shows the modulus size only.
///
/// # Examples
///
/// ```
/// use vcon::decrypt::RsaOaepKey;
///
/// // Not a private key: refused before anything is decrypted.
/// assert!(RsaOaepKey::from_pkcs8(&[0x30, 0x00]).is_err(), "no key");
/// ```
pub struct RsaOaepKey {
    key: OaepPrivateDecryptingKey,
}

impl RsaOaepKey {
    /// The key whose RSA private key is `pkcs8`, a PKCS #8 PrivateKeyInfo
    /// in DER (RFC 5208).
    ///
    /// # Errors
    ///
    /// A [`CryptoError`] if `pkcs8` is not an RSA private key, or its
    /// modulus is under 2048 bits or over 8192. It names nothing of the
    /// key.
    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<RsaOaepKey, CryptoError> {
        let refused = |e: &dyn fmt::Display| {
            CryptoError::new(format!("RSA-OAEP: the private key is refused: {e}"))
        };
        let private = PrivateDecryptingKey::from_pkcs8(pkcs8).map_err(|e| refused(&e))?;
        let key = OaepPrivateDecryptingKey::new(private).map_err(|e| refused(&e))?;
        Ok(RsaOaepKey { key })
    }
}

impl fmt::Debug for RsaOaepKey {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.debug_struct("RsaOaepKey")
            .field("modulus_bits", &self.key.key_size_bits())
            .finish()
    }
}

impl KeyDecrypter for RsaOaepKey {
    fn takes(&self, alg: &str) -> bool {
        matches!(alg, "RSA-OAEP" | "RSA-OAEP-256")
    }

    fn decrypt_key(&self, alg: &str, wrapped: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        let algorithm = match alg {
            "RSA-OAEP" => &OAEP_SHA1_MGF1SHA1,
            "RSA-OAEP-256" => &OAEP_SHA256_MGF1SHA256,
            _ => return Err(CryptoError::new("RSA-OAEP: not an alg this key takes")),
        };
        let mut cek = Zeroizing::new(vec![0; self.key.min_output_size()]);
        let written = self
            .key
            .decrypt(algorithm, wrapped, &mut cek, None)
            .map_err(|_| CryptoError::new("RSA-OAEP: the content key could not be unwrapped"))?
            .len();
        cek.truncate(written);
        Ok(cek)
    }
}

/// Encrypts with AES-256 in CBC mode and authenticates with HMAC-SHA-512
/// truncated to 256 bits, JWE `enc` `A256CBC-HS512` (RFC 7518, section
/// 5.2.5), under a new 64-byte content key and a new initialization
/// vector for each vCon.
///
/// # Examples
///
/// ```
/// use vcon::write::{A256CbcHs512, ContentEncrypter};
///
/// let content = A256CbcHs512::new();
/// let cek = content.new_key().expect("a random key");
/// assert_eq!(cek.len(), 64, "an HMAC key and an AES key, 32 bytes each");
/// ```
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct A256CbcHs512 {
    /// Private, so a later release may add a member.
    _private: (),
}

impl A256CbcHs512 {
    /// The content encrypter.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{A256CbcHs512, ContentEncrypter};
    ///
    /// assert_eq!(A256CbcHs512::new().enc(), "A256CBC-HS512", "the JWE enc");
    /// ```
    #[must_use]
    pub fn new() -> A256CbcHs512 {
        A256CbcHs512 { _private: () }
    }
}

impl ContentEncrypter for A256CbcHs512 {
    fn enc(&self) -> &str {
        "A256CBC-HS512"
    }

    fn new_key(&self) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        let mut cek = Zeroizing::new(vec![0; CEK_LEN]);
        fill(&mut cek).map_err(|_| no_random())?;
        Ok(cek)
    }

    fn seal(&self, cek: &[u8], plaintext: &[u8], aad: &[u8]) -> Result<Sealed, CryptoError> {
        // AWS-LC draws the vector itself, so no buffer of zeros stands in
        // for it first.
        let iv = FixedLength::<IV_LEN>::new().map_err(|_| no_random())?;
        seal_with_iv(cek, *iv.as_ref(), plaintext, aad)
    }
}

impl ContentDecrypter for A256CbcHs512 {
    fn enc(&self) -> &str {
        "A256CBC-HS512"
    }

    fn open(
        &self,
        cek: &[u8],
        iv: &[u8],
        ciphertext: &[u8],
        tag: &[u8],
        aad: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        if cek.len() != CEK_LEN {
            return Err(wrong_key_len());
        }
        let not_authentic = || CryptoError::new("A256CBC-HS512: the ciphertext is not authentic");
        let iv: [u8; IV_LEN] = iv.try_into().map_err(|_| not_authentic())?;
        let (mac_key, enc_key) = cek.split_at(HALF);
        // The tag is checked first, in constant time, so nothing
        // unauthenticated is decrypted (RFC 7518, section 5.2.2, the
        // decryption steps).
        let expected = mac_of(mac_key, &iv, ciphertext, aad)?;
        verify_slices_are_equal(&expected, tag).map_err(|_| not_authentic())?;
        let cipher = UnboundCipherKey::new(&AES_256, enc_key)
            .and_then(PaddedBlockDecryptingKey::cbc_pkcs7)
            .map_err(|_| not_authentic())?;
        let mut plaintext = Zeroizing::new(ciphertext.to_vec());
        let written = cipher
            .decrypt(
                &mut plaintext,
                DecryptionContext::Iv128(FixedLength::from(iv)),
            )
            .map_err(|_| not_authentic())?
            .len();
        plaintext.truncate(written);
        Ok(plaintext)
    }
}

fn no_random() -> CryptoError {
    CryptoError::new("A256CBC-HS512: the system's random source failed")
}

/// The encryption of RFC 7518, section 5.2.2, with the initialization
/// vector given.
fn seal_with_iv(
    cek: &[u8],
    iv: [u8; IV_LEN],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Sealed, CryptoError> {
    if cek.len() != CEK_LEN {
        return Err(wrong_key_len());
    }
    let (mac_key, enc_key) = cek.split_at(HALF);
    let failed = |_| CryptoError::new("A256CBC-HS512: AES-256-CBC failed");
    let cipher = UnboundCipherKey::new(&AES_256, enc_key)
        .and_then(PaddedBlockEncryptingKey::cbc_pkcs7)
        .map_err(failed)?;
    let mut ciphertext = plaintext.to_vec();
    cipher
        .less_safe_encrypt(
            &mut ciphertext,
            EncryptionContext::Iv128(FixedLength::from(iv)),
        )
        .map_err(failed)?;
    let tag = mac_of(mac_key, &iv, &ciphertext, aad)?;
    Ok(Sealed::new(iv.to_vec(), ciphertext, tag))
}

/// T of RFC 7518, section 5.2.2 (the encryption steps): the first half of
/// the HMAC-SHA-512 of the AAD, the IV, the ciphertext and AL.
fn mac_of(
    mac_key: &[u8],
    iv: &[u8; IV_LEN],
    ciphertext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    // AL: the number of bits of the additional authenticated data, as a
    // 64-bit big-endian integer.
    let al = u64::try_from(aad.len())
        .ok()
        .and_then(|bytes| bytes.checked_mul(8))
        .ok_or_else(|| CryptoError::new("A256CBC-HS512: the AAD is too long"))?
        .to_be_bytes();
    let mut mac = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA512, mac_key));
    for part in [aad, &iv[..], ciphertext, &al[..]] {
        mac.update(part);
    }
    Ok(mac.sign().as_ref()[..HALF].to_vec())
}

fn wrong_key_len() -> CryptoError {
    CryptoError::new("A256CBC-HS512: the content key is not 64 bytes")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hex text as bytes, spaces and newlines aside.
    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
        digits
            .chunks(2)
            .map(|pair| {
                let pair = std::str::from_utf8(pair).expect("ASCII digits");
                u8::from_str_radix(pair, 16).expect("two hex digits")
            })
            .collect()
    }

    #[test]
    fn a256cbc_hs512_seals_rfc_7518_b3_as_the_rfc_does() {
        let k = hex(
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f
             202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f",
        );
        let p = hex(
            "41206369706865722073797374656d206d757374206e6f742062652072657175
             6972656420746f206265207365637265742c20616e64206974206d7573742062
             652061626c6520746f2066616c6c20696e746f207468652068616e6473206f66
             2074686520656e656d7920776974686f757420696e636f6e76656e69656e6365",
        );
        let iv: [u8; IV_LEN] = hex("1af38c2dc2b96ffdd86694092341bc04")
            .try_into()
            .expect("16 bytes");
        let a = hex(
            "546865207365636f6e64207072696e6369706c65206f66204175677573746520
             4b6572636b686f666673",
        );
        let e = hex(
            "4affaaadb78c31c5da4b1b590d10ffbd3dd8d5d302423526912da037ecbcc7bd
             822c301dd67c373bccb584ad3e9279c2e6d12a1374b77f077553df829410446b
             36ebd97066296ae6427ea75c2e0846a11a09ccf5370dc80bfecbad28c73f09b3
             a3b75e662a2594410ae496b2e2e6609e31e6e02cc837f053d21f37ff4f51950b
             be2638d09dd7a4930930806d0703b1f6",
        );
        let t = hex("4dd3b4c088a7f45c216839645b2012bf2e6269a8c56a816dbc1b267761955bc5");
        let sealed = seal_with_iv(&k, iv, &p, &a).expect("sealed");
        assert_eq!(
            sealed,
            Sealed::new(iv.to_vec(), e, t),
            "RFC 7518 B.3: the IV, E and T"
        );
    }
}
