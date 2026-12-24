// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A checkpoint of an audit log: its root at n records, in a fixed
//! binary form (the payload) that one key signs with Ed25519 (RFC 8032) or
//! ML-DSA (FIPS 204),
//! and that a time stamp or a transparency receipt can carry later.

use std::fmt;

use super::chain::{Hash, Log, sha256};
pub use crate::crypto::SignatureScheme;
use crate::crypto::{self, SigningKey};
use crate::ids::TenantId;

/// The start of every payload: the form's name and version.
const PAYLOAD_FORM: &[u8] = b"vcon-server/audit-checkpoint/1\0";

/// The start of the bytes a key id hashes.
const KEY_FORM: &[u8] = b"vcon-server/audit-key/1\0";

/// How a payload and the API name a scheme.
impl SignatureScheme {
    /// The payload's `alg` byte.
    pub const fn byte(self) -> u8 {
        match self {
            SignatureScheme::Ed25519 => 1,
            SignatureScheme::MlDsa44 => 2,
            SignatureScheme::MlDsa65 => 3,
            SignatureScheme::MlDsa87 => 4,
        }
    }

    /// The `alg` of a key line, and the value of
    /// `audit.signature_algorithm`.
    pub const fn name(self) -> &'static str {
        match self {
            SignatureScheme::Ed25519 => "ed25519",
            SignatureScheme::MlDsa44 => "ML-DSA-44",
            SignatureScheme::MlDsa65 => "ML-DSA-65",
            SignatureScheme::MlDsa87 => "ML-DSA-87",
        }
    }

    /// The scheme named `name`.
    pub fn named(name: &str) -> Option<SignatureScheme> {
        Self::ALL.into_iter().find(|scheme| scheme.name() == name)
    }

    /// The scheme of a public key, which its length tells.
    pub fn of_public(public: &[u8]) -> Option<SignatureScheme> {
        Self::ALL
            .into_iter()
            .find(|scheme| scheme.public_len() == public.len())
    }
}

/// What a checkpoint says about its log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    pub log: Log,
    /// Names the installation: random, made once.
    pub deployment: [u8; 16],
    /// The records it covers.
    pub n: u64,
    /// The tree hash of those records.
    pub root: Hash,
    /// When it was made, RFC 3339 in UTC.
    pub at: String,
    /// The hash of the log's checkpoint before it, zeros for its first.
    pub prev: Hash,
    pub alg: u8,
    pub key_id: [u8; 16],
    /// The largest seq of the records before the chain, 0 for none.
    pub legacy_max_seq: u64,
    pub legacy_count: u64,
    /// Zeros when there was no record before the chain.
    pub legacy_digest: Hash,
}

/// Why bytes are not a payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadError {
    /// It does not start with this form's name and version.
    Form,
    /// It ends before its last field.
    Short,
    /// Bytes follow its last field.
    Long,
    /// Its kind of log is neither 0 nor 1, or the admin log has an id.
    Log,
    /// Its time is not UTF-8.
    Time,
}

impl fmt::Display for PayloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PayloadError::Form => "not a checkpoint of form 1",
            PayloadError::Short => "a checkpoint cut short",
            PayloadError::Long => "bytes after a checkpoint",
            PayloadError::Log => "a checkpoint of no known log",
            PayloadError::Time => "a checkpoint time that is not UTF-8",
        })
    }
}

impl std::error::Error for PayloadError {}

impl Payload {
    /// The payload's bytes: what is signed, and what its hash covers.
    ///
    /// The form: its name, the kind of log (1 byte), the tenant's id and
    /// the deployment (16 bytes each), `n` (8 bytes, big-endian), the root
    /// (32), the time's length (4, big-endian) and UTF-8 bytes, `prev`
    /// (32), `alg` (1), the key id (16), `legacy_max_seq` and
    /// `legacy_count` (8 each, big-endian) and the legacy digest (32).
    ///
    /// # Panics
    ///
    /// When the time is 4 GiB or longer.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(PAYLOAD_FORM.len() + 200 + self.at.len());
        out.extend_from_slice(PAYLOAD_FORM);
        out.push(self.log.kind());
        out.extend_from_slice(&self.log.id());
        out.extend_from_slice(&self.deployment);
        out.extend_from_slice(&self.n.to_be_bytes());
        out.extend_from_slice(&self.root);
        let len = u32::try_from(self.at.len()).expect("a time is under 4 GiB");
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(self.at.as_bytes());
        out.extend_from_slice(&self.prev);
        out.push(self.alg);
        out.extend_from_slice(&self.key_id);
        out.extend_from_slice(&self.legacy_max_seq.to_be_bytes());
        out.extend_from_slice(&self.legacy_count.to_be_bytes());
        out.extend_from_slice(&self.legacy_digest);
        out
    }

    /// The payload in `bytes`.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, PayloadError> {
        let rest = bytes.strip_prefix(PAYLOAD_FORM).ok_or(PayloadError::Form)?;
        let mut r = Reader(rest);
        let kind = r.array::<1>()?[0];
        let id = r.array::<16>()?;
        let log = match kind {
            0 => Log::Tenant(TenantId(id)),
            1 if id == [0; 16] => Log::Admin,
            _ => return Err(PayloadError::Log),
        };
        let deployment = r.array()?;
        let n = u64::from_be_bytes(r.array()?);
        let root = r.array()?;
        let len = u32::from_be_bytes(r.array()?) as usize;
        let at = String::from_utf8(r.take(len)?.to_vec()).map_err(|_| PayloadError::Time)?;
        let payload = Payload {
            log,
            deployment,
            n,
            root,
            at,
            prev: r.array()?,
            alg: r.array::<1>()?[0],
            key_id: r.array()?,
            legacy_max_seq: u64::from_be_bytes(r.array()?),
            legacy_count: u64::from_be_bytes(r.array()?),
            legacy_digest: r.array()?,
        };
        if !r.0.is_empty() {
            return Err(PayloadError::Long);
        }
        Ok(payload)
    }

    /// SHA-256 of its bytes: what the next checkpoint's `prev` holds.
    pub fn hash(&self) -> Hash {
        sha256(&self.to_bytes())
    }
}

/// Reads a payload's fields in order: a log's and the server's.
pub(super) struct Reader<'a>(pub(super) &'a [u8]);

impl<'a> Reader<'a> {
    pub(super) fn take(&mut self, len: usize) -> Result<&'a [u8], PayloadError> {
        if self.0.len() < len {
            return Err(PayloadError::Short);
        }
        let (head, tail) = self.0.split_at(len);
        self.0 = tail;
        Ok(head)
    }

    pub(super) fn array<const N: usize>(&mut self) -> Result<[u8; N], PayloadError> {
        Ok(self.take(N)?.try_into().expect("take gave N bytes"))
    }
}

/// The id of a public key: the first 16 bytes of a SHA-256 over it.
pub fn key_id(public: &[u8]) -> [u8; 16] {
    let mut bytes = Vec::with_capacity(KEY_FORM.len() + public.len());
    bytes.extend_from_slice(KEY_FORM);
    bytes.extend_from_slice(public);
    let mut id = [0; 16];
    id.copy_from_slice(&sha256(&bytes)[..16]);
    id
}

/// A log's signing key.
pub struct Signer {
    scheme: SignatureScheme,
    key: SigningKey,
}

impl fmt::Debug for Signer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signer")
            .field("key_id", &self.key_id())
            .finish_non_exhaustive()
    }
}

impl Signer {
    /// The key of `scheme` whose seed is `seed`.
    pub fn from_seed(scheme: SignatureScheme, seed: &[u8; 32]) -> Self {
        Signer {
            scheme,
            key: SigningKey::from_seed(scheme, seed),
        }
    }

    /// The scheme it signs with.
    pub fn scheme(&self) -> SignatureScheme {
        self.scheme
    }

    /// The public key.
    pub fn public_key(&self) -> &[u8] {
        self.key.public()
    }

    /// The id of the public key.
    pub fn key_id(&self) -> [u8; 16] {
        key_id(self.public_key())
    }

    /// The signature of `payload`'s bytes.
    pub fn sign(&self, payload: &Payload) -> Vec<u8> {
        self.sign_bytes(&payload.to_bytes())
    }

    /// The signature of `bytes`: a payload's, a log's or the server's.
    pub fn sign_bytes(&self, bytes: &[u8]) -> Vec<u8> {
        self.key.sign(bytes)
    }
}

/// Whether `signature` is `public`'s signature of `payload` with the scheme
/// whose byte in the payload is `alg`; false when `public` is another
/// scheme's key.
pub fn verify_signature(alg: u8, public: &[u8], payload: &[u8], signature: &[u8]) -> bool {
    SignatureScheme::of_public(public).is_some_and(|scheme| {
        scheme.byte() == alg && crypto::verify(scheme, public, payload, signature)
    })
}

#[cfg(test)]
mod tests;
