// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The stream of a sealed backup: the header, the chunks, and the end with
//! the header again, the signed statement and a footer. One chunk is in
//! memory at a time.

use std::fmt;
use std::io::{self, Read, Write};

use super::crypto::{Cipher, Failed, NONCE_LEN, SIGNATURE_LEN, Signer, TAG_LEN};
use super::digest::{Hex, Sha384};
use super::header::{Header, header_len, label};
use super::journal::Receipt;
use super::keys::Verifier;
use super::manifest::{Refused, Statement};
use super::records::{RecordIn, RecordOut};

/// The bytes of a full chunk's plaintext, its offset included.
pub const CHUNK_LEN: usize = 1 << 20;
/// The most chunks: AES-GCM allows 2^32 random nonces under one key.
const CHUNKS_MOST: u64 = (1 << 32) - 1;
const OFFSET_LEN: usize = 4;
/// The offset of a chunk no record begins in.
const NONE_BEGINS: u32 = u32::MAX;
/// The last flag, the length and the nonce.
const FRAME_LEN: usize = 1 + 4 + NONCE_LEN;
const STATEMENT_MAX: usize = 64 << 10;
const END_MAGIC: &[u8; 8] = b"VCONSEND";

/// Why a sealed backup is refused.
#[derive(Debug)]
pub enum OpenError {
    /// It cannot be read.
    Read(io::Error),
    /// It does not begin as one.
    NotABackup,
    /// It ends inside this part.
    Cut(&'static str),
    /// It is of a version this release does not read.
    Version(u16),
    /// It uses algorithms this release does not have.
    Suite(u16),
    /// A length or a number in this part is not one the format allows.
    Malformed(&'static str),
    /// No key given is its signer's.
    UnknownSigner(Hex<48>),
    /// The signature of this part is not its signer's.
    Signature(&'static str),
    /// It is not sealed to the private key given.
    NotARecipient(Hex<48>),
    /// The private key does not open it: the header was changed.
    Key,
    /// This chunk was changed, or is not at its place.
    Chunk(u64),
    /// A record does not begin where its chunk says.
    Offset(u64),
    /// The header's second copy differs from the first.
    TwoHeaders,
    /// The statement cannot be taken.
    Statement(Refused),
    /// The statement is of another stream than this.
    AnotherStatement,
    /// Something follows the end.
    AfterEnd,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::Read(e) => write!(f, "the backup cannot be read: {e}"),
            OpenError::NotABackup => f.write_str("this is not a sealed backup"),
            OpenError::Cut(part) => write!(f, "the backup is cut short: it ends in its {part}"),
            OpenError::Version(n) => write!(
                f,
                "the backup is of version {n} of the format, which this release does not read"
            ),
            OpenError::Suite(n) => write!(
                f,
                "the backup uses the algorithms of suite {n}, which this release does not have"
            ),
            OpenError::Malformed(part) => write!(f, "the backup's {part} is malformed"),
            OpenError::UnknownSigner(id) => write!(
                f,
                "the backup is signed by the key {id}, which is not one of the signers given"
            ),
            OpenError::Signature(part) => write!(
                f,
                "the signature of the backup's {part} is wrong: it was changed, or was not made \
                 by the signer it names"
            ),
            OpenError::NotARecipient(id) => {
                write!(f, "the backup is not sealed to this private key ({id})")
            }
            OpenError::Key => f.write_str(
                "the private key does not open the backup, though it is named: the header was \
                 changed, or was not made properly",
            ),
            OpenError::Chunk(n) => write!(
                f,
                "chunk {n} of the backup was changed, or is not where it was made"
            ),
            OpenError::Offset(n) => write!(
                f,
                "a record in chunk {n} of the backup does not begin where the chunk says"
            ),
            OpenError::TwoHeaders => f.write_str("the two copies of the backup's header differ"),
            OpenError::Statement(refused) => refused.fmt(f),
            OpenError::AnotherStatement => {
                f.write_str("the backup's statement is about other bytes than these")
            }
            OpenError::AfterEnd => f.write_str(
                "something follows the end of the backup; some tape tools pad with zeros: cut \
                 it off, and check again",
            ),
        }
    }
}

impl std::error::Error for OpenError {}

impl OpenError {
    /// Fills `to` from `from`; `part` names what is being read.
    pub(super) fn fill<R: Read + ?Sized>(
        from: &mut R,
        to: &mut [u8],
        part: &'static str,
    ) -> Result<(), OpenError> {
        from.read_exact(to).map_err(|e| match e.kind() {
            io::ErrorKind::UnexpectedEof => OpenError::Cut(part),
            _ => OpenError::Read(e),
        })
    }
}

const CHUNK_LABEL: &[u8] = label!("chunk");

/// The associated data of chunk `number`.
fn chunk_aad(number: u64, last: u8, len: u32) -> [u8; CHUNK_LABEL.len() + 13] {
    let mut aad = [0; CHUNK_LABEL.len() + 13];
    let (label, rest) = aad.split_at_mut(CHUNK_LABEL.len());
    label.copy_from_slice(CHUNK_LABEL);
    rest[..8].copy_from_slice(&number.to_be_bytes());
    rest[8] = last;
    rest[9..].copy_from_slice(&len.to_be_bytes());
    aad
}

fn signed(statement: &[u8]) -> Vec<u8> {
    [label!("statement"), statement].concat()
}

/// What the statement says of the bytes before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    /// Chunks.
    pub chunks: u64,
    /// The bytes of the header, the chunks and the header's second copy.
    pub bytes: u64,
    /// Their SHA-384.
    pub sha384: Hex<48>,
}

/// Counts and hashes what goes through.
#[derive(Debug)]
struct Counted<T> {
    inner: T,
    bytes: u64,
    hash: Sha384,
}

impl<T> Counted<T> {
    fn new(inner: T) -> Counted<T> {
        Counted {
            inner,
            bytes: 0,
            hash: Sha384::new(),
        }
    }

    fn pass(&mut self, bytes: &[u8]) {
        self.bytes += bytes.len() as u64;
        self.hash.update(bytes);
    }
}

impl<T: Write> Counted<T> {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.inner.write_all(bytes)?;
        self.pass(bytes);
        Ok(())
    }
}

impl<T: Read> Counted<T> {
    /// Reads the next `n` bytes into `to`, in place of what it held.
    fn take_next(
        &mut self,
        n: usize,
        to: &mut Vec<u8>,
        part: &'static str,
    ) -> Result<(), OpenError> {
        to.clear();
        let read = (&mut self.inner).take(n as u64).read_to_end(to);
        if read.map_err(OpenError::Read)? < n {
            return Err(OpenError::Cut(part));
        }
        self.pass(to);
        Ok(())
    }

    fn take(&mut self, to: &mut [u8], part: &'static str) -> Result<(), OpenError> {
        OpenError::fill(&mut self.inner, to, part)?;
        self.pass(to);
        Ok(())
    }
}

/// Writes a sealed backup: records in, chunks out.
#[derive(Debug)]
pub struct Sealer<W> {
    to: Counted<W>,
    header: Header,
    cipher: Cipher,
    /// The chunk being filled as it will be written: room for the frame,
    /// then the plaintext, its offset first.
    chunk: Vec<u8>,
    offset: u32,
    number: u64,
}

impl<W: Write> Sealer<W> {
    /// Begins a backup on `to` by writing its header.
    ///
    /// # Errors
    ///
    /// `to` cannot be written.
    pub fn new(to: W, (header, cipher): (Header, Cipher)) -> io::Result<Sealer<W>> {
        let mut to = Counted::new(to);
        to.put(header.bytes())?;
        let mut chunk = Vec::with_capacity(FRAME_LEN + CHUNK_LEN + TAG_LEN);
        chunk.resize(FRAME_LEN + OFFSET_LEN, 0);
        Ok(Sealer {
            to,
            header,
            cipher,
            chunk,
            offset: NONE_BEGINS,
            number: 0,
        })
    }

    /// The plaintext bytes in the chunk being filled.
    fn len(&self) -> usize {
        self.chunk.len() - FRAME_LEN
    }

    /// Encrypts and writes the chunk being filled, and begins the next.
    fn send(&mut self, last: bool) -> io::Result<()> {
        if self.number == CHUNKS_MOST {
            return Err(io::Error::other("a sealed backup holds 4 PiB at most"));
        }
        let (last, len) = (u8::from(last), self.len() as u32);
        let (frame, plain) = self.chunk.split_at_mut(FRAME_LEN);
        plain[..OFFSET_LEN].copy_from_slice(&self.offset.to_be_bytes());
        let (nonce, tag) = self
            .cipher
            .seal(&chunk_aad(self.number, last, len), plain)
            .map_err(|_| io::Error::other("a chunk of the backup could not be encrypted"))?;
        frame[0] = last;
        frame[1..5].copy_from_slice(&len.to_be_bytes());
        frame[5..].copy_from_slice(&nonce);
        self.chunk.extend_from_slice(&tag);
        self.to.put(&self.chunk)?;
        self.chunk.truncate(FRAME_LEN + OFFSET_LEN);
        self.offset = NONE_BEGINS;
        self.number += 1;
        Ok(())
    }

    /// Writes the last chunk and the header's second copy. What is left is
    /// the statement about [`Sent`], which the caller makes, records, and
    /// only then gives to [`Unsigned::finish`].
    ///
    /// # Errors
    ///
    /// The stream cannot be written.
    pub fn finish(mut self) -> io::Result<(Sent, Unsigned<W>)> {
        self.send(true)?;
        self.to.put(self.header.bytes())?;
        let Counted { inner, bytes, hash } = self.to;
        let sent = Sent {
            chunks: self.number,
            bytes,
            sha384: hash.finish(),
        };
        let header_len = self.header.bytes().len() as u32;
        Ok((
            sent,
            Unsigned {
                to: inner,
                header_len,
            },
        ))
    }
}

impl<W: Write> Write for Sealer<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // A full chunk is sent once more follows: the last one is never
        // empty, and says that it is the last.
        if self.len() == CHUNK_LEN && !bytes.is_empty() {
            self.send(false)?;
        }
        let n = bytes.len().min(CHUNK_LEN - self.len());
        self.chunk.extend_from_slice(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<W: Write> RecordOut for Sealer<W> {
    fn record_begins(&mut self) -> io::Result<()> {
        if self.len() == CHUNK_LEN {
            self.send(false)?;
        }
        if self.offset == NONE_BEGINS {
            self.offset = self.len() as u32;
        }
        Ok(())
    }
}

/// A backup written but for its statement.
#[derive(Debug)]
pub struct Unsigned<W> {
    to: W,
    header_len: u32,
}

/// Signs `statement`.
///
/// # Errors
///
/// [`Failed`].
pub fn sign(statement: &Statement, signer: &Signer) -> Result<Receipt, Failed> {
    let bytes = statement.to_bytes();
    let signature = signer.sign(&signed(&bytes))?;
    Ok(Receipt::new(bytes, signature))
}

impl<W: Write> Unsigned<W> {
    /// Writes the signed statement and the footer, and answers the stream.
    ///
    /// # Errors
    ///
    /// The stream cannot be written.
    pub fn finish(mut self, receipt: &Receipt) -> io::Result<W> {
        let statement = receipt.statement.as_bytes();
        let len = (statement.len() as u32).to_be_bytes();
        self.to.write_all(&len)?;
        self.to.write_all(statement)?;
        self.to.write_all(&receipt.signature)?;
        self.to.write_all(END_MAGIC)?;
        self.to.write_all(&self.header_len.to_be_bytes())?;
        self.to.write_all(&len)?;
        self.to.flush()?;
        Ok(self.to)
    }
}

/// Reads the chunks of a backup as they stand, and its end. Without a key
/// that is all there is to do.
#[derive(Debug)]
pub struct Chunks<R> {
    from: Counted<R>,
    header: Header,
    number: u64,
    ended: bool,
}

/// A chunk's frame.
#[derive(Debug, Clone, Copy)]
struct Frame {
    number: u64,
    last: u8,
    len: u32,
    nonce: [u8; NONCE_LEN],
}

impl<R: Read> Chunks<R> {
    /// Goes on with `from` after `header`, whose signature the caller has
    /// checked.
    pub fn new(from: R, header: Header) -> Chunks<R> {
        let mut from = Counted::new(from);
        from.pass(header.bytes());
        Chunks {
            from,
            header,
            number: 0,
            ended: false,
        }
    }

    /// Reads the next chunk's ciphertext and tag into `to`; None after the
    /// last.
    fn next(&mut self, to: &mut Vec<u8>) -> Result<Option<Frame>, OpenError> {
        if self.ended {
            return Ok(None);
        }
        self.from.take_next(FRAME_LEN, to, "chunks")?;
        let Some(&[last, a, b, c, d, ref nonce @ ..]) = to.first_chunk::<FRAME_LEN>() else {
            return Err(OpenError::Cut("chunks"));
        };
        let nonce = *nonce;
        let len = u32::from_be_bytes([a, b, c, d]);
        let fits = match last {
            0 => len as usize == CHUNK_LEN,
            1 => (OFFSET_LEN + 1..=CHUNK_LEN).contains(&(len as usize)),
            _ => false,
        };
        if !fits || self.number == CHUNKS_MOST {
            return Err(OpenError::Malformed("chunks"));
        }
        self.from.take_next(len as usize + TAG_LEN, to, "chunks")?;
        let frame = Frame {
            number: self.number,
            last,
            len,
            nonce,
        };
        self.number += 1;
        self.ended = last == 1;
        Ok(Some(frame))
    }

    /// Reads past every chunk that is left, to the end of the stream.
    ///
    /// # Errors
    ///
    /// An [`OpenError`].
    pub fn skip(&mut self) -> Result<(), OpenError> {
        let mut chunk = Vec::new();
        while self.next(&mut chunk)?.is_some() {}
        Ok(())
    }

    /// Reads the end: the header again, the statement, which must be about
    /// this stream, the footer, and nothing after it. The statement's
    /// signature is checked with `signer`; without one it is not, as the
    /// caller must then report.
    ///
    /// # Errors
    ///
    /// An [`OpenError`].
    pub fn finish(mut self, signer: Option<&Verifier>) -> Result<(Statement, Receipt), OpenError> {
        debug_assert!(self.ended, "every chunk was read");
        const PART: &str = "closing part";
        let mut again = vec![0; self.header.bytes().len()];
        self.from.take(&mut again, PART)?;
        if again != self.header.bytes() {
            return Err(OpenError::TwoHeaders);
        }
        let Counted {
            inner: mut from,
            bytes,
            hash,
        } = self.from;
        let sent = Sent {
            chunks: self.number,
            bytes,
            sha384: hash.finish(),
        };
        let mut len = [0; 4];
        OpenError::fill(&mut from, &mut len, PART)?;
        let n = u32::from_be_bytes(len) as usize;
        if n > STATEMENT_MAX {
            return Err(OpenError::Malformed(PART));
        }
        let mut text = vec![0; n];
        OpenError::fill(&mut from, &mut text, PART)?;
        let mut signature = vec![0; SIGNATURE_LEN];
        OpenError::fill(&mut from, &mut signature, PART)?;
        if let Some(signer) = signer {
            signer
                .verify(&signed(&text), &signature)
                .map_err(|_| OpenError::Signature("statement"))?;
        }
        let mut footer = [0; 16];
        OpenError::fill(&mut from, &mut footer, PART)?;
        let header_bytes = (header_len(self.header.recipients.len()) as u32).to_be_bytes();
        if footer[..8] != *END_MAGIC || footer[8..12] != header_bytes || footer[12..] != len {
            return Err(OpenError::Malformed(PART));
        }
        let statement = Statement::parse(&text).map_err(OpenError::Statement)?;
        if !is_about(&statement, &self.header, &sent) {
            return Err(OpenError::AnotherStatement);
        }
        match OpenError::fill(&mut from, &mut [0], PART) {
            Err(OpenError::Cut(_)) => Ok((statement, Receipt::new(text, signature))),
            Err(e) => Err(e),
            Ok(()) => Err(OpenError::AfterEnd),
        }
    }
}

/// Whether the statement names the header's backup and these bytes.
fn is_about(statement: &Statement, header: &Header, sent: &Sent) -> bool {
    let (place, named) = (&statement.place, &header.named);
    (place.backup, place.series, place.number, place.signer)
        == (named.backup, named.series, named.number, named.signer)
        && statement.recipients == header.recipients
        && Sent {
            chunks: statement.chunks,
            bytes: statement.sealed_bytes,
            sha384: statement.sealed_sha384,
        } == *sent
}

/// Checks the signature of a receipt kept apart from its backup with the
/// one of `signers` that its statement names, and answers the statement.
///
/// # Errors
///
/// An [`OpenError`].
pub fn verify_receipt(receipt: &Receipt, signers: &[Verifier]) -> Result<Statement, OpenError> {
    let statement = receipt.read().map_err(OpenError::Statement)?;
    let signer = signers
        .iter()
        .find(|signer| signer.id == statement.place.signer)
        .ok_or(OpenError::UnknownSigner(statement.place.signer))?;
    signer
        .verify(&signed(receipt.statement.as_bytes()), &receipt.signature)
        .map_err(|_| OpenError::Signature("receipt"))?;
    Ok(statement)
}

/// Opens the chunks of a backup: records out.
#[derive(Debug)]
pub struct Opener<R> {
    chunks: Chunks<R>,
    cipher: Cipher,
    /// The open chunk, its offset first, and the tag.
    chunk: Vec<u8>,
    /// The plaintext's length, and how much of it was given out.
    len: usize,
    at: usize,
    /// Where the first record of the open chunk must begin, until it does.
    offset: Option<usize>,
    /// Whether the open chunk's first record began.
    begun: bool,
}

impl<R: Read> Opener<R> {
    /// Opens `chunks` with the cipher their header gave.
    pub fn new(chunks: Chunks<R>, cipher: Cipher) -> Opener<R> {
        Opener {
            chunks,
            cipher,
            chunk: Vec::with_capacity(CHUNK_LEN + TAG_LEN),
            len: 0,
            at: 0,
            offset: None,
            begun: false,
        }
    }

    /// Opens the next chunk; false after the last.
    fn next(&mut self) -> Result<bool, OpenError> {
        // The open chunk said a record begins in it, and none did.
        if self.offset.is_some() {
            return Err(OpenError::Offset(self.chunks.number - 1));
        }
        let Some(frame) = self.chunks.next(&mut self.chunk)? else {
            return Ok(false);
        };
        let aad = chunk_aad(frame.number, frame.last, frame.len);
        let plain = self
            .cipher
            .open(frame.nonce, &aad, &mut self.chunk)
            .map_err(|_| OpenError::Chunk(frame.number))?;
        self.len = plain.len();
        self.at = OFFSET_LEN;
        self.begun = false;
        let offset = plain
            .first_chunk()
            .map_or(0, |bytes| u32::from_be_bytes(*bytes));
        self.offset = match offset {
            NONE_BEGINS => None,
            n if (OFFSET_LEN..self.len).contains(&(n as usize)) => Some(n as usize),
            _ => return Err(OpenError::Offset(frame.number)),
        };
        Ok(true)
    }

    /// The chunks, all read, for their end.
    #[must_use]
    pub fn into_chunks(self) -> Chunks<R> {
        self.chunks
    }
}

impl<R: Read> Read for Opener<R> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        if to.is_empty() {
            return Ok(0);
        }
        if self.at == self.len && !self.next().map_err(io::Error::other)? {
            return Ok(0);
        }
        let n = to.len().min(self.len - self.at);
        to[..n].copy_from_slice(&self.chunk[self.at..][..n]);
        self.at += n;
        Ok(n)
    }
}

impl<R: Read> RecordIn for Opener<R> {
    fn record_begins(&mut self) -> io::Result<()> {
        if self.at == self.len && !self.next().map_err(io::Error::other)? {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        // Only the first record that begins in a chunk is marked.
        if !self.begun {
            if self.offset.take() != Some(self.at) {
                return Err(io::Error::other(OpenError::Offset(self.chunks.number - 1)));
            }
            self.begun = true;
        }
        Ok(())
    }
}

/// The bytes of the end besides the header and the statement.
pub(super) const END_FIXED: u64 = (4 + SIGNATURE_LEN + 16) as u64;

/// The lengths of the header and the statement that the footer `bytes`
/// states, if it is one.
pub(super) fn footer(bytes: &[u8; 16]) -> Option<(u32, u32)> {
    let (magic, lengths) = bytes.split_first_chunk::<8>()?;
    let (header, statement) = lengths.split_first_chunk::<4>()?;
    let statement = statement.first_chunk::<4>()?;
    (magic == END_MAGIC).then(|| (u32::from_be_bytes(*header), u32::from_be_bytes(*statement)))
}

/// Opens the chunks of a damaged backup, each at its computed place.
#[derive(Debug)]
pub(super) struct Damaged<'r, R> {
    from: &'r mut R,
    cipher: Cipher,
    /// Where the first chunk begins, and where the last one ends at most.
    start: u64,
    end: u64,
    /// The number of the next chunk.
    next: u64,
    /// A chunk as it is in the stream, and opened.
    sealed: Vec<u8>,
    chunk: Vec<u8>,
    len: usize,
    at: usize,
    /// The open chunk is the last.
    last: bool,
    offset: Option<usize>,
    lost: Vec<u64>,
}

impl<'r, R: Read + io::Seek> Damaged<'r, R> {
    /// The chunks after `header`, up to `end` in `from`.
    pub(super) fn new(from: &'r mut R, header: &Header, cipher: Cipher, end: u64) -> Self {
        Damaged {
            from,
            cipher,
            start: header.bytes().len() as u64,
            end,
            next: 0,
            sealed: Vec::new(),
            chunk: Vec::new(),
            len: 0,
            at: 0,
            last: false,
            offset: None,
            lost: Vec::new(),
        }
    }

    /// Opens the next chunk; None after the last, and false for one that is
    /// lost.
    fn open_next(&mut self) -> Option<bool> {
        const FULL: u64 = (FRAME_LEN + CHUNK_LEN + TAG_LEN) as u64;
        let place = self.next.checked_mul(FULL)?.checked_add(self.start)?;
        let left = self.end.checked_sub(place)?.min(FULL) as usize;
        if self.last || left <= FRAME_LEN + OFFSET_LEN + TAG_LEN {
            return None;
        }
        let number = self.next;
        self.next += 1;
        self.sealed.resize(left, 0);
        let read = self
            .from
            .seek(io::SeekFrom::Start(place))
            .and_then(|_| self.from.read_exact(&mut self.sealed));
        // What the frame says, or, when that is what was damaged, what a
        // chunk of this place and length must have said.
        let stated = self.sealed[1..5]
            .first_chunk()
            .map(|n| u32::from_be_bytes(*n));
        let fitting = (left - FRAME_LEN - TAG_LEN) as u32;
        let opened = read.is_ok()
            && [
                (0, CHUNK_LEN as u32),
                (1, stated.unwrap_or(0)),
                (1, fitting),
            ]
            .into_iter()
            .any(|(last, len)| self.try_open(number, last, len));
        if !opened {
            self.lost.push(number);
            (self.len, self.at) = (0, 0);
        }
        Some(opened)
    }

    fn try_open(&mut self, number: u64, last: u8, len: u32) -> bool {
        let sealed = &self.sealed[FRAME_LEN..];
        let Some(sealed) = sealed.get(..len as usize + TAG_LEN) else {
            return false;
        };
        let Some(nonce) = self.sealed[5..].first_chunk() else {
            return false;
        };
        self.chunk.clear();
        self.chunk.extend_from_slice(sealed);
        let aad = chunk_aad(number, last, len);
        let Ok(plain) = self.cipher.open(*nonce, &aad, &mut self.chunk) else {
            return false;
        };
        let Some(offset) = plain.first_chunk().map(|n| u32::from_be_bytes(*n)) else {
            return false;
        };
        self.len = plain.len();
        self.at = OFFSET_LEN;
        self.last = last == 1;
        self.offset = (OFFSET_LEN..self.len)
            .contains(&(offset as usize))
            .then_some(offset as usize);
        true
    }

    /// Goes on at the first record that begins in a later chunk that opens;
    /// false when there is none.
    pub(super) fn go_on(&mut self) -> bool {
        while let Some(opened) = self.open_next() {
            if let Some(offset) = self.offset.take_if(|_| opened) {
                self.at = offset;
                return true;
            }
        }
        false
    }

    /// The numbers of the chunks that did not open, those after the end of
    /// a cut backup not among them.
    pub(super) fn into_lost(self) -> Vec<u64> {
        self.lost
    }
}

impl<R: Read + io::Seek> Read for Damaged<'_, R> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        if to.is_empty() {
            return Ok(0);
        }
        if self.at == self.len {
            match self.open_next() {
                None => return Ok(0),
                Some(false) => {
                    return Err(io::Error::other(OpenError::Chunk(self.next - 1)));
                }
                Some(true) => {}
            }
        }
        let n = to.len().min(self.len - self.at);
        to[..n].copy_from_slice(&self.chunk[self.at..][..n]);
        self.at += n;
        Ok(n)
    }
}

impl<R: Read + io::Seek> RecordIn for Damaged<'_, R> {
    /// The marks are only used to find a record again ([`Damaged::go_on`]).
    fn record_begins(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
