// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Opens the encrypted form of a vCon (a JWE, core-05 6.3) with a
//! recipient's private key, so that the vCon inside can be checked. The
//! cryptography is the caller's, through [`KeyDecrypter`] and
//! [`ContentDecrypter`], as [`crate::write::encrypt`] takes it; the
//! `aws-lc` feature brings [`RsaOaepKey`] (`RSA-OAEP` and `RSA-OAEP-256`,
//! core-05 6.3.3) and [`A256CbcHs512`](crate::write::A256CbcHs512)
//! (`A256CBC-HS512`, core-05 6.3.1).
//!
//! The JWE is read in the General or the Flattened JSON Serialization
//! (RFC 7516, section 7.2). The additional authenticated data is the
//! protected header as received, and `aad` when there is one (section 5.2,
//! step 15). Each recipient whose `alg` the key takes is tried in turn;
//! the first whose content key the key unwraps opens the ciphertext, and
//! the plaintext must be authentic. A plaintext of `cty`
//! `application/vcon+gzip`, or one that starts as gzip does, is inflated
//! within the caller's limit. Nothing here checks the vCon inside: that is
//! [`crate::read::inspect`]'s, on the bytes this returns.

use std::collections::BTreeSet;
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value};

use crate::Form;
use crate::jose::{self, Crit};
use crate::read::{Inspection, Limits, MAX_CRIT_NAMES, MAX_RECIPIENTS, Rejection};
use crate::rules::Allow;
use crate::write::{CryptoError, Zeroizing};

/// Unwraps the content key of a JWE recipient with the caller's private
/// key (core-05 6.3.3).
pub trait KeyDecrypter {
    /// Whether this key unwraps a content key wrapped with JWE `alg`.
    fn takes(&self, alg: &str) -> bool;

    /// The content key that `wrapped`, a recipient's `encrypted_key`
    /// wrapped with `alg`, holds.
    ///
    /// # Errors
    ///
    /// A [`CryptoError`] in the decrypter's words when the key does not
    /// unwrap it.
    fn decrypt_key(&self, alg: &str, wrapped: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError>;
}

/// Decrypts and authenticates a JWE's ciphertext under its content key
/// (core-05 6.3.1).
pub trait ContentDecrypter {
    /// The JWE `enc` this decrypts, such as `A256CBC-HS512`.
    fn enc(&self) -> &str;

    /// The plaintext of `ciphertext`, encrypted under `cek` with `iv`,
    /// once `tag` shows it and `aad` authentic.
    ///
    /// # Errors
    ///
    /// A [`CryptoError`] when the tag does not match or the ciphertext
    /// does not decrypt.
    fn open(
        &self,
        cek: &[u8],
        iv: &[u8],
        ciphertext: &[u8],
        tag: &[u8],
        aad: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, CryptoError>;
}

/// Why an encrypted vCon was not opened. None of them holds or names
/// anything of the key or the plaintext.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DecryptError {
    /// The body is not a JWE in the JSON serialization: not a JSON object,
    /// or without `ciphertext`, `iv`, `tag` and a recipient, or with one of
    /// them not base64url text.
    NotEncrypted,
    /// It has this many recipients, more than [`MAX_RECIPIENTS`]. The key
    /// was tried on none.
    TooManyRecipients(usize),
    /// Its `crit` is not as RFC 7516 (section 4.1.13) says: it is outside
    /// the protected header, not a list of names, empty, names one twice,
    /// or names a parameter that the standards define or that is in no
    /// header.
    MalformedCrit,
    /// Its `crit` lists this many names, more than [`MAX_CRIT_NAMES`].
    TooManyCritNames(usize),
    /// Its `crit` names an extension, and none is known here.
    UnknownCrit,
    /// No recipient has an `alg` the key takes and a content key it
    /// unwraps: the vCon was not encrypted for this key.
    NoRecipient,
    /// The JWE's `enc` is none the caller decrypts.
    UnsupportedEnc,
    /// The tag does not authenticate the ciphertext, or the ciphertext does
    /// not decrypt.
    NotAuthentic,
    /// The plaintext is gzip that does not inflate.
    BadGzip,
    /// The plaintext inflates past the caller's limit.
    TooLarge,
}

impl fmt::Display for DecryptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DecryptError::TooManyRecipients(count) => {
                return write!(
                    f,
                    "it has {count} recipients, and at most {MAX_RECIPIENTS} are taken"
                );
            }
            DecryptError::TooManyCritNames(count) => {
                return write!(
                    f,
                    "its crit lists {count} names, and at most {MAX_CRIT_NAMES} are read"
                );
            }
            DecryptError::NotEncrypted => "the body is not a JWE in the JSON serialization",
            DecryptError::MalformedCrit => "its crit is not as RFC 7516 says",
            DecryptError::UnknownCrit => "its crit names an extension that is not known here",
            DecryptError::NoRecipient => "no recipient is one this key opens",
            DecryptError::UnsupportedEnc => "its enc is not one this reader decrypts",
            DecryptError::NotAuthentic => "the ciphertext is not authentic under its content key",
            DecryptError::BadGzip => "the plaintext is gzip that does not inflate",
            DecryptError::TooLarge => "the plaintext inflates past the limit",
        })
    }
}

impl std::error::Error for DecryptError {}

/// The plaintext of `jwe`, an encrypted vCon, opened with `key` and the
/// one of `contents` whose `enc` the JWE names: the signed vCon inside as
/// its writer encrypted it, inflated if it is gzip, within `limits`. It
/// is zeroed when dropped.
///
/// # Errors
///
/// A [`DecryptError`] saying why it was not opened.
///
/// # Examples
///
/// ```
/// use vcon::decrypt::{DecryptError, decrypt};
/// use vcon::read::Limits;
/// # use vcon::decrypt::KeyDecrypter;
/// # use vcon::write::{CryptoError, Zeroizing};
/// # struct NoKey;
/// # impl KeyDecrypter for NoKey {
/// #     fn takes(&self, _: &str) -> bool { false }
/// #     fn decrypt_key(&self, _: &str, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
/// #         Err(CryptoError::new("no key"))
/// #     }
/// # }
///
/// let not_a_jwe = br#"{"uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"}"#;
/// let opened = decrypt(not_a_jwe, &NoKey, &[], &Limits::new(1 << 20));
/// assert_eq!(opened.err(), Some(DecryptError::NotEncrypted), "no ciphertext");
/// ```
pub fn decrypt(
    jwe: &[u8],
    key: &dyn KeyDecrypter,
    contents: &[&dyn ContentDecrypter],
    limits: &Limits,
) -> Result<Zeroizing<Vec<u8>>, DecryptError> {
    let (body, _) = crate::gzip::inflate(jwe, None, limits.inflated).map_err(from_rejection)?;
    let object = crate::json::parse_object(&body).map_err(|_| DecryptError::NotEncrypted)?;
    let part = |name| bytes_of(&object, name);
    let (iv, ciphertext, tag) = (part("iv")?, part("ciphertext")?, part("tag")?);
    let protected = match object.get("protected") {
        None => None,
        Some(Value::String(text)) => Some(text.as_str()),
        Some(_) => return Err(DecryptError::NotEncrypted),
    };
    let protected_header = match protected {
        None => Map::new(),
        Some(text) => header_of(text)?,
    };
    let unprotected = match object.get("unprotected") {
        None => Map::new(),
        Some(Value::Object(header)) => header.clone(),
        Some(_) => return Err(DecryptError::NotEncrypted),
    };
    // RFC 7516 5.1 step 14: ASCII(BASE64URL(protected)), then "." and the
    // JWE AAD when there is one.
    let mut aad = protected.unwrap_or_default().as_bytes().to_vec();
    match object.get("aad") {
        None => {}
        Some(Value::String(text)) => {
            aad.push(b'.');
            aad.extend_from_slice(text.as_bytes());
        }
        Some(_) => return Err(DecryptError::NotEncrypted),
    }
    let recipients = recipients(&object)?;
    let mut others = vec![&unprotected];
    others.extend(recipients.iter().map(|(header, _)| header));
    jose::crit(&protected_header, &others, jose::JWE_PARAMETERS).map_err(|why| match why {
        Crit::Malformed => DecryptError::MalformedCrit,
        Crit::TooMany(count) => DecryptError::TooManyCritNames(count),
        Crit::Unknown => DecryptError::UnknownCrit,
    })?;
    let named = |name: &str, header: &Map<String, Value>| {
        [&protected_header, &unprotected, header]
            .into_iter()
            .find_map(|h| h.get(name).and_then(Value::as_str).map(str::to_owned))
    };
    for (header, wrapped) in recipients {
        let Some(alg) = named("alg", &header) else {
            continue;
        };
        if !key.takes(&alg) {
            continue;
        }
        let wrapped = match wrapped {
            Some(text) => URL_SAFE_NO_PAD
                .decode(text)
                .map_err(|_| DecryptError::NotEncrypted)?,
            None => Vec::new(),
        };
        let Ok(cek) = key.decrypt_key(&alg, &wrapped) else {
            continue;
        };
        let enc = named("enc", &header).ok_or(DecryptError::UnsupportedEnc)?;
        let content = contents
            .iter()
            .find(|c| c.enc() == enc)
            .ok_or(DecryptError::UnsupportedEnc)?;
        let plaintext = content
            .open(&cek, &iv, &ciphertext, &tag, &aad)
            .map_err(|_| DecryptError::NotAuthentic)?;
        let cty = named("cty", &header);
        let (inner, _) = crate::gzip::inflate(&plaintext, cty.as_deref(), limits.inflated)
            .map_err(from_rejection)?;
        return Ok(Zeroizing::new(inner.into_owned()));
    }
    Err(DecryptError::NoRecipient)
}

/// An encrypted vCon opened and the vCon inside read: the signed vCon its
/// writer encrypted, zeroed when dropped, and what
/// [`inspect_allowing`](crate::read::inspect_allowing) found in it.
#[derive(Debug)]
#[non_exhaustive]
pub struct Opened {
    /// The plaintext: a signed vCon, inflated if it was gzip.
    pub signed: Zeroizing<Vec<u8>>,
    /// The signed vCon, read as any received vCon is.
    pub inspection: Inspection,
}

/// Why an encrypted vCon was refused once its key was at hand.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenError {
    /// It was not opened.
    Decrypt(DecryptError),
    /// The vCon inside is refused: by a rule of its version, as
    /// [`inspect_allowing`](crate::read::inspect_allowing) refuses one;
    /// [`Rejection::BadJwe`] when it is not in the signed form (core-05
    /// 6.3: a vCon is signed, then encrypted); [`Rejection::UuidMismatch`]
    /// when its `uuid` differs from the one in the unprotected header
    /// (6.3.1).
    Rejected(Rejection),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::Decrypt(e) => e.fmt(f),
            OpenError::Rejected(r) => write!(f, "the vCon inside is refused: {r:?}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// Opens `jwe`, an encrypted vCon whose unprotected header names `uuid`
/// ([`Inspection::uuid`] of it), with `key` and `contents`
/// ([`decrypt`]), and reads the vCon inside as
/// [`inspect_allowing`](crate::read::inspect_allowing) reads a received
/// one, with `supported` and `allow`. The vCon inside must be in the
/// signed form and carry the same `uuid`.
///
/// # Errors
///
/// An [`OpenError`] saying why the vCon is refused.
pub fn open(
    jwe: &[u8],
    uuid: uuid::Uuid,
    key: &dyn KeyDecrypter,
    contents: &[&dyn ContentDecrypter],
    limits: &Limits,
    supported: &BTreeSet<String>,
    allow: Allow,
) -> Result<Opened, OpenError> {
    let signed = decrypt(jwe, key, contents, limits).map_err(OpenError::Decrypt)?;
    let inspection = crate::read::inspect_allowing(&signed, None, limits, supported, allow)
        .map_err(OpenError::Rejected)?;
    if inspection.form != Form::Signed {
        return Err(OpenError::Rejected(Rejection::BadJwe));
    }
    if inspection.uuid != uuid {
        return Err(OpenError::Rejected(Rejection::UuidMismatch));
    }
    Ok(Opened { signed, inspection })
}

fn from_rejection(rejection: Rejection) -> DecryptError {
    match rejection {
        Rejection::TooLarge => DecryptError::TooLarge,
        _ => DecryptError::BadGzip,
    }
}

/// The bytes of the base64url member `name`.
fn bytes_of(object: &Map<String, Value>, name: &str) -> Result<Vec<u8>, DecryptError> {
    object
        .get(name)
        .and_then(Value::as_str)
        .and_then(|text| URL_SAFE_NO_PAD.decode(text).ok())
        .ok_or(DecryptError::NotEncrypted)
}

/// The JSON object a protected header encodes.
fn header_of(encoded: &str) -> Result<Map<String, Value>, DecryptError> {
    let json = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| DecryptError::NotEncrypted)?;
    crate::json::parse_object(&json).map_err(|_| DecryptError::NotEncrypted)
}

/// Each recipient's header and `encrypted_key`: those of `recipients`, at
/// most [`MAX_RECIPIENTS`], or the one of the Flattened serialization.
type Recipient<'a> = (Map<String, Value>, Option<&'a str>);

fn recipients(object: &Map<String, Value>) -> Result<Vec<Recipient<'_>>, DecryptError> {
    match object.get("recipients") {
        Some(Value::Array(entries)) if entries.len() > MAX_RECIPIENTS => {
            Err(DecryptError::TooManyRecipients(entries.len()))
        }
        Some(Value::Array(entries)) if !entries.is_empty() => entries
            .iter()
            .map(|entry| {
                entry
                    .as_object()
                    .ok_or(DecryptError::NotEncrypted)
                    .and_then(recipient)
            })
            .collect(),
        Some(_) => Err(DecryptError::NotEncrypted),
        None => Ok(vec![recipient(object)?]),
    }
}

fn recipient(entry: &Map<String, Value>) -> Result<Recipient<'_>, DecryptError> {
    let header = match entry.get("header") {
        None => Map::new(),
        Some(Value::Object(header)) => header.clone(),
        Some(_) => return Err(DecryptError::NotEncrypted),
    };
    let wrapped = match entry.get("encrypted_key") {
        None => None,
        Some(Value::String(text)) => Some(text.as_str()),
        Some(_) => return Err(DecryptError::NotEncrypted),
    };
    Ok((header, wrapped))
}

#[cfg(any(feature = "aws-lc", feature = "openssl"))]
pub use crate::write::algorithms::RsaOaepKey;
