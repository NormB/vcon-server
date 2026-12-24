// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The key files of sealed backups: one JSON object each. A private file
//! holds its key's id, and the key read from it must have that id, so a
//! file that was damaged, or put together from two, is refused.

use std::path::Path;
use std::{fmt, io};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

use super::crypto::{
    self, Cipher, Failed, KEM_LEN, NONCE_LEN, POINT_LEN, SEAL_PRIVATE_LEN, SIGNING_PRIVATE_LEN,
    SIGNING_PUBLIC_LEN, SealPublic, Secret, Signer, TAG_LEN, signer_id,
};
use super::digest::Hex;
use super::json::optional;

/// The rounds of PBKDF2 a new private file gets.
pub const ROUNDS: u32 = 1_000_000;
/// The rounds a file read may name: below, guessing is cheap; above, a file
/// could keep a restore busy for hours.
const ROUNDS_TAKEN: std::ops::RangeInclusive<u32> = 210_000..=10_000_000;
/// The most bytes a key file holds.
const FILE_MAX: u64 = 16 << 10;

const SEAL_PUBLIC: &str = "vcon-server.seal-public-key/1";
const SEAL_PRIVATE: &str = "vcon-server.seal-private-key/1";
const SIGNING_PUBLIC: &str = "vcon-server.signing-public-key/1";
const SIGNING_PRIVATE: &str = "vcon-server.signing-private-key/1";

/// Why a key file cannot be used.
#[derive(Debug)]
pub enum KeyFileError {
    /// It cannot be read; the text names the file and says why.
    Read(String),
    /// It is not a key file of the kind wanted; the text says what is
    /// wrong.
    NotAKey(String),
    /// Its key is not the one its id names, or not the one expected.
    Id,
    /// It has a passphrase, and none was given.
    NeedsPassphrase,
    /// The passphrase is not the file's, or the file was changed.
    Passphrase,
    /// The key's memory could not be locked, or the library failed.
    Failed,
}

impl fmt::Display for KeyFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            KeyFileError::Read(why) | KeyFileError::NotAKey(why) => why,
            KeyFileError::Id => "the key in the file is not the one its id names",
            KeyFileError::NeedsPassphrase => "the key file has a passphrase",
            KeyFileError::Passphrase => {
                "the passphrase is not the key file's, or the file was changed"
            }
            KeyFileError::Failed => "the key could not be used: its memory could not be locked",
        })
    }
}

impl From<Failed> for KeyFileError {
    fn from(_: Failed) -> KeyFileError {
        KeyFileError::Failed
    }
}

/// `N` public bytes, in base64 in JSON.
#[derive(Clone)]
struct Base64<const N: usize>(Box<[u8; N]>);

impl<const N: usize> Serialize for Base64<N> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&STANDARD.encode(&self.0[..]))
    }
}

impl<'de, const N: usize> Deserialize<'de> for Base64<N> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Base64<N>, D::Error> {
        let text = String::deserialize(from)?;
        let bytes = STANDARD
            .decode(text)
            .ok()
            .and_then(|bytes| Box::<[u8; N]>::try_from(bytes.into_boxed_slice()).ok());
        bytes
            .map(Base64)
            .ok_or_else(|| serde::de::Error::custom(format_args!("not {N} bytes in base64")))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SealPublicFile {
    format: String,
    id: Hex<48>,
    ml_kem_1024: Base64<KEM_LEN>,
    p384: Base64<POINT_LEN>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SigningPublicFile {
    format: String,
    id: Hex<48>,
    ml_dsa_87: Base64<SIGNING_PUBLIC_LEN>,
}

/// How a private key is encrypted under a passphrase.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Protection {
    /// PBKDF2's rounds, with HMAC-SHA-512.
    pbkdf2_sha512_rounds: u32,
    salt: Hex<32>,
}

/// A private key file. `key` is base64: the key, or with a passphrase the
/// nonce, the ciphertext and the tag.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PrivateFile {
    format: String,
    id: Hex<48>,
    #[serde(deserialize_with = "optional")]
    passphrase: Option<Protection>,
    #[serde(serialize_with = "secret_text", deserialize_with = "read_secret_text")]
    key: Zeroizing<String>,
}

fn secret_text<S: Serializer>(text: &Zeroizing<String>, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(text)
}

fn read_secret_text<'de, D: Deserializer<'de>>(from: D) -> Result<Zeroizing<String>, D::Error> {
    String::deserialize(from).map(Zeroizing::new)
}

#[derive(Deserialize)]
struct Tagged {
    format: String,
}

fn parse<T: serde::de::DeserializeOwned>(text: &[u8], format: &str) -> Result<T, KeyFileError> {
    let bad = |e: serde_json::Error| {
        // serde_json's text can quote a value of the file: say the place only.
        KeyFileError::NotAKey(format!(
            "not a key file of the format {format}: line {}, column {}",
            e.line(),
            e.column()
        ))
    };
    let tagged: Tagged = serde_json::from_slice(text).map_err(bad)?;
    if tagged.format != format {
        let known = [SEAL_PUBLIC, SEAL_PRIVATE, SIGNING_PUBLIC, SIGNING_PRIVATE];
        let found = known.into_iter().find(|known| *known == tagged.format);
        return Err(KeyFileError::NotAKey(format!(
            "a key file of the format {format} is needed, and this is {}",
            found.unwrap_or("of another")
        )));
    }
    serde_json::from_slice(text).map_err(bad)
}

/// JSON in lines, ended by one, in a buffer that is zeroed when dropped and
/// is made large enough for any key file, so that no copy is left behind.
fn written(file: &impl Serialize) -> Zeroizing<Vec<u8>> {
    let mut text = Zeroizing::new(Vec::with_capacity(FILE_MAX as usize));
    serde_json::to_writer_pretty(&mut *text, file).expect("text and numbers are always JSON");
    text.push(b'\n');
    text
}

/// The public seal key file for `public`.
#[must_use]
pub fn seal_public_file(public: &SealPublic) -> Zeroizing<Vec<u8>> {
    written(&SealPublicFile {
        format: SEAL_PUBLIC.to_owned(),
        id: public.id(),
        ml_kem_1024: Base64(public.kem.clone()),
        p384: Base64(Box::new(public.point)),
    })
}

/// The public signing key file for `public`.
#[must_use]
pub fn signing_public_file(public: &[u8; SIGNING_PUBLIC_LEN]) -> Zeroizing<Vec<u8>> {
    written(&SigningPublicFile {
        format: SIGNING_PUBLIC.to_owned(),
        id: signer_id(public),
        ml_dsa_87: Base64(Box::new(*public)),
    })
}

/// The public seal key in `text`.
///
/// # Errors
///
/// A [`KeyFileError`].
pub fn parse_seal_public(text: &[u8]) -> Result<SealPublic, KeyFileError> {
    let file: SealPublicFile = parse(text, SEAL_PUBLIC)?;
    let public = SealPublic {
        kem: file.ml_kem_1024.0,
        point: *file.p384.0,
    };
    if public.id() != file.id {
        return Err(KeyFileError::Id);
    }
    // A key no one can seal to is found here, not after the copy.
    crypto::encapsulate(&public)
        .map_err(|_| KeyFileError::NotAKey("not a public seal key".to_owned()))?;
    Ok(public)
}

/// A public signing key a verifier trusts.
#[derive(Clone)]
pub struct Verifier {
    /// Its id.
    pub id: Hex<48>,
    public: Box<[u8; SIGNING_PUBLIC_LEN]>,
}

impl fmt::Debug for Verifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Verifier({})", self.id)
    }
}

impl Verifier {
    /// The verifier of the key `public`.
    #[must_use]
    pub fn new(public: &[u8; SIGNING_PUBLIC_LEN]) -> Verifier {
        Verifier {
            id: signer_id(public),
            public: Box::new(*public),
        }
    }

    /// The public signing key in `text`.
    ///
    /// # Errors
    ///
    /// A [`KeyFileError`].
    pub fn parse(text: &[u8]) -> Result<Verifier, KeyFileError> {
        let file: SigningPublicFile = parse(text, SIGNING_PUBLIC)?;
        let verifier = Verifier::new(&file.ml_dsa_87.0);
        if verifier.id == file.id {
            Ok(verifier)
        } else {
            Err(KeyFileError::Id)
        }
    }

    /// Checks `signature` over `message`.
    ///
    /// # Errors
    ///
    /// [`Failed`] when it is not this key's.
    pub fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), Failed> {
        crypto::verify(&self.public, message, signature)
    }
}

/// What the encryption of a private key is bound to: every other member of
/// its file.
fn protected_with(format: &str, id: &Hex<48>, how: &Protection) -> Vec<u8> {
    let mut aad = format.as_bytes().to_vec();
    aad.push(0);
    aad.extend_from_slice(&id.0);
    aad.extend_from_slice(&how.pbkdf2_sha512_rounds.to_be_bytes());
    aad.extend_from_slice(&how.salt.0);
    aad
}

fn private_file(
    format: &str,
    id: Hex<48>,
    key: &Secret,
    passphrase: Option<(&[u8], u32)>,
) -> Result<Zeroizing<Vec<u8>>, Failed> {
    let mut protection = None;
    let mut bytes = Zeroizing::new(Vec::with_capacity(NONCE_LEN + key.bytes().len() + TAG_LEN));
    match passphrase {
        None => bytes.extend_from_slice(key.bytes()),
        Some((passphrase, rounds)) => {
            let how = Protection {
                pbkdf2_sha512_rounds: rounds,
                salt: Hex(crypto::random()),
            };
            let cipher = Cipher::new(&crypto::key_from_passphrase(
                passphrase,
                &how.salt.0,
                rounds,
            )?)?;
            bytes.extend_from_slice(&[0; NONCE_LEN]);
            bytes.extend_from_slice(key.bytes());
            let (nonce, tag) =
                cipher.seal(&protected_with(format, &id, &how), &mut bytes[NONCE_LEN..])?;
            bytes[..NONCE_LEN].copy_from_slice(&nonce);
            bytes.extend_from_slice(&tag);
            protection = Some(how);
        }
    }
    let mut text = Zeroizing::new(String::with_capacity(bytes.len().div_ceil(3) * 4));
    STANDARD.encode_string(&bytes[..], &mut text);
    Ok(written(&PrivateFile {
        format: format.to_owned(),
        id,
        passphrase: protection,
        key: text,
    }))
}

fn parse_private(
    text: &[u8],
    format: &str,
    len: usize,
    passphrase: &mut dyn FnMut() -> Option<Zeroizing<Vec<u8>>>,
) -> Result<(Hex<48>, Secret), KeyFileError> {
    let file: PrivateFile = parse(text, format)?;
    let not_a_key = || KeyFileError::NotAKey(format!("the key is not {len} bytes in base64"));
    let extra = if file.passphrase.is_some() {
        NONCE_LEN + TAG_LEN
    } else {
        0
    };
    // Decoded into a locked page, one byte longer so that a longer key is
    // seen.
    let mut decoded = 0;
    let bytes = Secret::new(len + extra + 3, |to| {
        STANDARD
            .decode_slice(file.key.as_bytes(), to)
            .map(|n| decoded = n)
            .is_ok()
    })
    .map_err(|_| not_a_key())?;
    if decoded != len + extra {
        return Err(not_a_key());
    }
    let bytes = &bytes.bytes()[..decoded];
    let Some(how) = file.passphrase else {
        let key = Secret::new(len, |to| {
            to.copy_from_slice(bytes);
            true
        })?;
        return Ok((file.id, key));
    };
    if !ROUNDS_TAKEN.contains(&how.pbkdf2_sha512_rounds) {
        return Err(KeyFileError::NotAKey(format!(
            "the key file names {} rounds of PBKDF2: {} to {} are taken",
            how.pbkdf2_sha512_rounds,
            ROUNDS_TAKEN.start(),
            ROUNDS_TAKEN.end()
        )));
    }
    let passphrase = passphrase().ok_or(KeyFileError::NeedsPassphrase)?;
    let cipher = Cipher::new(&crypto::key_from_passphrase(
        &passphrase,
        &how.salt.0,
        how.pbkdf2_sha512_rounds,
    )?)?;
    let (nonce, sealed) = bytes.split_at(NONCE_LEN);
    let nonce = nonce.try_into().map_err(|_| Failed)?;
    let aad = protected_with(format, &file.id, &how);
    // Opened in a locked page, and moved to one of the key's own length.
    let mut wrong = false;
    let opened = Secret::new(sealed.len(), |to| {
        to.copy_from_slice(sealed);
        wrong = cipher.open(nonce, &aad, to).is_err();
        true
    })?;
    if wrong {
        return Err(KeyFileError::Passphrase);
    }
    let key = Secret::new(len, |to| {
        to.copy_from_slice(&opened.bytes()[..len]);
        true
    })?;
    Ok((file.id, key))
}

/// A private seal key, whole and proven to work.
#[derive(Debug)]
pub struct SealKey {
    /// The private key.
    pub private: Secret,
    /// Its public half.
    pub public: SealPublic,
}

impl SealKey {
    /// A new one.
    ///
    /// # Errors
    ///
    /// [`Failed`].
    pub fn generate() -> Result<SealKey, Failed> {
        let private = crypto::seal_private()?;
        SealKey::proven(private)
    }

    /// Takes `private` once something sealed to it opens with it: the
    /// library checks the length of an ML-KEM key and nothing else.
    fn proven(private: Secret) -> Result<SealKey, Failed> {
        let public = SealPublic::of(&private)?;
        let (sent, shared) = crypto::encapsulate(&public)?;
        if crypto::decapsulate(&private, &sent)?.bytes() != shared.bytes() {
            return Err(Failed);
        }
        Ok(SealKey { private, public })
    }

    /// Its file, encrypted under `passphrase` if there is one.
    ///
    /// # Errors
    ///
    /// [`Failed`].
    pub fn file(&self, passphrase: Option<&[u8]>) -> Result<Zeroizing<Vec<u8>>, Failed> {
        private_file(
            SEAL_PRIVATE,
            self.public.id(),
            &self.private,
            passphrase.map(|p| (p, ROUNDS)),
        )
    }

    /// The private seal key in `text`; `passphrase` is asked only for a
    /// file that has one.
    ///
    /// # Errors
    ///
    /// A [`KeyFileError`].
    pub fn parse(
        text: &[u8],
        passphrase: &mut dyn FnMut() -> Option<Zeroizing<Vec<u8>>>,
    ) -> Result<SealKey, KeyFileError> {
        let (id, private) = parse_private(text, SEAL_PRIVATE, SEAL_PRIVATE_LEN, passphrase)?;
        let key = SealKey::proven(private).map_err(|_| KeyFileError::Id)?;
        if key.public.id() == id {
            Ok(key)
        } else {
            Err(KeyFileError::Id)
        }
    }
}

/// The file of the private signing key `seed`. It has no passphrase: the
/// server signs with no one there to type it.
///
/// # Errors
///
/// [`Failed`].
pub fn signing_private_file(seed: &Secret) -> Result<Zeroizing<Vec<u8>>, Failed> {
    let signer = Signer::new(seed)?;
    private_file(SIGNING_PRIVATE, signer_id(&signer.public), seed, None)
}

/// The private signing key in `text`.
///
/// # Errors
///
/// A [`KeyFileError`].
pub fn parse_signer(text: &[u8]) -> Result<Signer, KeyFileError> {
    let (id, seed) = parse_private(text, SIGNING_PRIVATE, SIGNING_PRIVATE_LEN, &mut || None)?;
    let signer = Signer::new(&seed)?;
    if signer_id(&signer.public) == id {
        Ok(signer)
    } else {
        Err(KeyFileError::Id)
    }
}

/// The text of the public key file at `path`.
///
/// # Errors
///
/// [`KeyFileError::Read`].
pub fn read_public(path: &Path) -> Result<Vec<u8>, KeyFileError> {
    let fail = |why: String| KeyFileError::Read(format!("{}: {why}", path.display()));
    let file = std::fs::File::open(path).map_err(|e| fail(e.to_string()))?;
    let mut text = Vec::new();
    io::Read::read_to_end(&mut io::Read::take(file, FILE_MAX + 1), &mut text)
        .map_err(|e| fail(e.to_string()))?;
    if text.len() as u64 > FILE_MAX {
        return Err(fail("too long for a key file".to_owned()));
    }
    Ok(text)
}

/// The text of the private key file at `path`, named `name` in an error,
/// once it passes the rule for secret files.
///
/// # Errors
///
/// [`KeyFileError::Read`].
pub fn read_private(path: &Path, name: &str) -> Result<Zeroizing<Vec<u8>>, KeyFileError> {
    crate::secret_file::read(path, name).map_err(KeyFileError::Read)
}

/// A new passphrase: 24 characters in groups of 4, 120 random bits, in an
/// alphabet without the letters that are read as digits.
///
/// # Errors
///
/// [`Failed`] when the memory cannot be locked.
pub fn passphrase() -> Result<Zeroizing<String>, Failed> {
    const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let random = crypto::random_key()?;
    let mut text = Zeroizing::new(String::with_capacity(29));
    for (n, byte) in random.bytes()[..24].iter().enumerate() {
        if n > 0 && n % 4 == 0 {
            text.push('-');
        }
        text.push(char::from(ALPHABET[usize::from(byte % 32)]));
    }
    Ok(text)
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
