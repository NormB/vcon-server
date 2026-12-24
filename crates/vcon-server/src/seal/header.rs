// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The header of a sealed backup: whom it is sealed to, and the signature
//! that is checked before anything after it is read.

use std::io::Read;

use super::crypto::{
    self, Cipher, Encapsulated, Failed, KEM_LEN, KEY_LEN, NONCE_LEN, POINT_LEN, SIGNATURE_LEN,
    SealPublic, Secret, Signer, TAG_LEN, signer_id,
};
use super::digest::{Hex, Sha384};
use super::keys::{SealKey, Verifier};
use super::stream::OpenError;

const MAGIC: &[u8; 8] = b"VCONSEAL";
/// The version of the format this build writes and reads.
pub const VERSION: u16 = 1;
const SUITE: u16 = 1;
/// The most recipients.
pub const RECIPIENTS_MOST: usize = 16;

/// The core up to and with the number of recipients.
const FIXED_LEN: usize = 8 + 2 + 2 + 16 + 16 + 8 + 48 + 1;
const RECIPIENT_LEN: usize = 48 + KEM_LEN + POINT_LEN + NONCE_LEN + KEY_LEN + TAG_LEN;
/// The key check and the signature.
const END_LEN: usize = 48 + SIGNATURE_LEN;

/// The length of the header for `n` recipients.
pub(super) const fn header_len(n: usize) -> usize {
    FIXED_LEN + n * RECIPIENT_LEN + END_LEN
}

/// `vcon-server sealed-backup/1 <purpose>` and one zero byte.
macro_rules! label {
    ($purpose:literal) => {
        concat!("vcon-server sealed-backup/1 ", $purpose, "\0").as_bytes()
    };
}
pub(super) use label;

/// Which backup a header is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Named {
    /// The backup's id.
    pub backup: Hex<16>,
    /// Its series.
    pub series: Hex<16>,
    /// Its number in the series.
    pub number: u64,
    /// The id of the key that signs it.
    pub signer: Hex<48>,
}

/// A header, whole: its bytes, and what they say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Which backup it is.
    pub named: Named,
    /// Whom it is sealed to, in order.
    pub recipients: Vec<Hex<48>>,
    bytes: Vec<u8>,
}

/// The bytes the key of one recipient's wrap is bound to.
pub(super) fn wrap_info(backup: &Hex<16>, sent: &Encapsulated, to: &SealPublic) -> Vec<u8> {
    [
        label!("key wrap, AES-256-GCM"),
        &VERSION.to_be_bytes(),
        &SUITE.to_be_bytes(),
        &backup.0,
        &sent.kem[..],
        &sent.point,
        &to.kem[..],
        &to.point,
        &256u32.to_be_bytes(),
    ]
    .concat()
}

fn wrap_aad(backup: &Hex<16>, recipient: &Hex<48>) -> Vec<u8> {
    [label!("wrap"), &backup.0, &recipient.0].concat()
}

/// The fixed info of a key derived from the backup key.
fn stream_info(label: &[u8], core: &Hex<48>, bits: u32) -> Vec<u8> {
    [label, &core.0, &bits.to_be_bytes()].concat()
}

/// The key every chunk is encrypted under.
fn chunk_key(backup_key: &Secret, core: &Hex<48>) -> Result<Secret, Failed> {
    crypto::derived_key(backup_key, &stream_info(label!("chunks"), core, 256))
}

/// What shows that a backup key is the one the header was made with.
fn key_check(backup_key: &Secret, core: &Hex<48>) -> Result<[u8; 48], Failed> {
    crypto::derived_check(backup_key, &stream_info(label!("key check"), core, 384))
}

fn signed(core: &Hex<48>, check: &[u8]) -> Vec<u8> {
    [label!("header"), &core.0, check].concat()
}

impl Header {
    /// A new header for the backup `backup`, number `number` of `series`,
    /// sealed to `to` and signed by `signer`, with the cipher for its
    /// chunks. The backup key it makes is wiped before this returns, and no
    /// copy is left but the ones wrapped for the recipients.
    ///
    /// # Errors
    ///
    /// [`Failed`] when the library fails, a recipient is named twice, or
    /// there are none or more than [`RECIPIENTS_MOST`].
    pub fn make(
        (backup, series, number): (Hex<16>, Hex<16>, u64),
        to: &[SealPublic],
        signer: &Signer,
    ) -> Result<(Header, Cipher), Failed> {
        if to.is_empty() || to.len() > RECIPIENTS_MOST {
            return Err(Failed);
        }
        let named = Named {
            backup,
            series,
            number,
            signer: signer_id(&signer.public),
        };
        let backup_key = crypto::random_key()?;
        let mut bytes = Vec::with_capacity(header_len(to.len()));
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&VERSION.to_be_bytes());
        bytes.extend_from_slice(&SUITE.to_be_bytes());
        bytes.extend_from_slice(&backup.0);
        bytes.extend_from_slice(&series.0);
        bytes.extend_from_slice(&number.to_be_bytes());
        bytes.extend_from_slice(&named.signer.0);
        bytes.push(to.len() as u8);
        let mut recipients = Vec::with_capacity(to.len());
        for public in to {
            let id = public.id();
            if recipients.contains(&id) {
                return Err(Failed);
            }
            let (sent, shared) = crypto::encapsulate(public)?;
            let wrap = crypto::key_from_shared(&shared, &wrap_info(&backup, &sent, public))?;
            // The one copy of the key outside its page, and it is encrypted
            // before anything else reads it.
            let mut wrapped = zeroize::Zeroizing::new([0; KEY_LEN]);
            wrapped.copy_from_slice(backup_key.bytes());
            let (nonce, tag) =
                Cipher::new(&wrap)?.seal(&wrap_aad(&backup, &id), &mut wrapped[..])?;
            bytes.extend_from_slice(&id.0);
            bytes.extend_from_slice(&sent.kem[..]);
            bytes.extend_from_slice(&sent.point);
            bytes.extend_from_slice(&nonce);
            bytes.extend_from_slice(&wrapped[..]);
            bytes.extend_from_slice(&tag);
            recipients.push(id);
        }
        let core = Sha384::of(&bytes);
        let check = key_check(&backup_key, &core)?;
        bytes.extend_from_slice(&check);
        bytes.extend_from_slice(&signer.sign(&signed(&core, &check))?);
        let cipher = Cipher::new(&chunk_key(&backup_key, &core)?)?;
        let header = Header {
            named,
            recipients,
            bytes,
        };
        Ok((header, cipher))
    }

    /// Reads a header. Its signature is not checked here
    /// ([`Header::verify`]).
    ///
    /// # Errors
    ///
    /// An [`OpenError`].
    pub fn read(from: &mut dyn Read) -> Result<Header, OpenError> {
        let mut fixed = [0; FIXED_LEN];
        // Another kind of file is told from a cut one by its first bytes.
        let (magic, rest) = fixed.split_at_mut(MAGIC.len());
        OpenError::fill(from, magic, "header").map_err(|e| match e {
            OpenError::Cut(_) => OpenError::NotABackup,
            e => e,
        })?;
        if magic != MAGIC {
            return Err(OpenError::NotABackup);
        }
        OpenError::fill(from, rest, "header")?;
        let mut at = Fields(rest);
        let version = u16::from_be_bytes(at.take());
        if version != VERSION {
            return Err(OpenError::Version(version));
        }
        let suite = u16::from_be_bytes(at.take());
        if suite != SUITE {
            return Err(OpenError::Suite(suite));
        }
        let named = Named {
            backup: Hex(at.take()),
            series: Hex(at.take()),
            number: u64::from_be_bytes(at.take()),
            signer: Hex(at.take()),
        };
        let [n] = at.take();
        let n = usize::from(n);
        if n == 0 || n > RECIPIENTS_MOST {
            return Err(OpenError::Malformed("header"));
        }
        let mut bytes = vec![0; header_len(n)];
        bytes[..FIXED_LEN].copy_from_slice(&fixed);
        OpenError::fill(from, &mut bytes[FIXED_LEN..], "header")?;
        let recipients: Vec<Hex<48>> = bytes[FIXED_LEN..]
            .as_chunks::<RECIPIENT_LEN>()
            .0
            .iter()
            .take(n)
            .map(|recipient| Hex(Fields(recipient).take()))
            .collect();
        if (1..n).any(|i| recipients[..i].contains(&recipients[i])) {
            return Err(OpenError::Malformed("header"));
        }
        Ok(Header {
            named,
            recipients,
            bytes,
        })
    }

    /// The header's bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn core(&self) -> &[u8] {
        &self.bytes[..self.bytes.len() - END_LEN]
    }

    fn check(&self) -> [u8; 48] {
        Fields(&self.bytes[self.core().len()..]).take()
    }

    /// Checks the signature with the one of `signers` that the header
    /// names, and answers it.
    ///
    /// # Errors
    ///
    /// [`OpenError::UnknownSigner`] when it names none of them, and
    /// [`OpenError::Signature`].
    pub fn verify<'s>(&self, signers: &'s [Verifier]) -> Result<&'s Verifier, OpenError> {
        let signer = signers
            .iter()
            .find(|signer| signer.id == self.named.signer)
            .ok_or(OpenError::UnknownSigner(self.named.signer))?;
        let signature = &self.bytes[self.bytes.len() - SIGNATURE_LEN..];
        signer
            .verify(&signed(&Sha384::of(self.core()), &self.check()), signature)
            .map_err(|_| OpenError::Signature("header"))?;
        Ok(signer)
    }

    /// The cipher for the chunks, found with the private key `key`.
    ///
    /// # Errors
    ///
    /// [`OpenError::NotARecipient`] when the backup is not sealed to the
    /// key, and [`OpenError::Key`] when it says it is and the key does not
    /// open it.
    pub fn open(&self, key: &SealKey) -> Result<Cipher, OpenError> {
        let id = key.public.id();
        let n = self
            .recipients
            .iter()
            .position(|recipient| *recipient == id)
            .ok_or(OpenError::NotARecipient(id))?;
        self.unwrap(&id, n, key).map_err(|_| OpenError::Key)
    }

    fn unwrap(&self, id: &Hex<48>, n: usize, key: &SealKey) -> Result<Cipher, Failed> {
        let backup = &self.named.backup;
        let mut at = Fields(&self.bytes[FIXED_LEN + n * RECIPIENT_LEN + 48..]);
        let sent = Encapsulated {
            kem: Box::new(at.take()),
            point: at.take(),
        };
        let nonce = at.take();
        let shared = crypto::decapsulate(&key.private, &sent)?;
        let wrap = crypto::key_from_shared(&shared, &wrap_info(backup, &sent, &key.public))?;
        let wrap = Cipher::new(&wrap)?;
        let wrapped: [u8; KEY_LEN + TAG_LEN] = at.take();
        // Opened in a locked page; the key is the plaintext's 32 bytes.
        let mut opened = false;
        let page = Secret::new(wrapped.len(), |to| {
            to.copy_from_slice(&wrapped);
            opened = wrap.open(nonce, &wrap_aad(backup, id), to).is_ok();
            opened
        })?;
        let backup_key = Secret::new(KEY_LEN, |to| {
            to.copy_from_slice(&page.bytes()[..KEY_LEN]);
            true
        })?;
        let core = Sha384::of(self.core());
        if !crypto::same(&key_check(&backup_key, &core)?, &self.check()) {
            return Err(Failed);
        }
        Cipher::new(&chunk_key(&backup_key, &core)?)
    }
}

/// Fields of fixed lengths, taken one after another from bytes known to be
/// long enough.
struct Fields<'b>(&'b [u8]);

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (field, rest) = self.0.split_first_chunk().expect("the length was checked");
        self.0 = rest;
        *field
    }
}
