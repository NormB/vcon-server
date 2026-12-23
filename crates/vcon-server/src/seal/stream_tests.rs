// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of the stream: what is sealed opens for its recipients and no one
//! else, and nothing but the whole of it, as it was made, is taken.

use std::sync::LazyLock;

use time::macros::datetime;

use super::{
    CHUNK_LEN, Chunks, FRAME_LEN, Header, Hex, NONE_BEGINS, OFFSET_LEN, OpenError, Opener,
    SIGNATURE_LEN, Sealer, Sent, Sha384, Signer, Statement, TAG_LEN, Verifier, Write, header_len,
    io, label, sign, verify_receipt,
};
use crate::seal::crypto::{self, SealPublic};
use crate::seal::header::Named;
use crate::seal::keys::SealKey;
use crate::seal::manifest::{History, Place, Root, STATEMENT_FORMAT};
use crate::seal::records::{self, ReadError, Sink, Writer};

/// The keys of these tests: two custodians, a thief, two servers.
struct Keys {
    a: SealKey,
    b: SealKey,
    thief: SealKey,
    server: Signer,
    other: Signer,
}

static KEYS: LazyLock<Keys> = LazyLock::new(|| {
    let seal = || SealKey::generate().expect("a seal key");
    let sign = || Signer::new(&crypto::signing_private().expect("a seed")).expect("a signing key");
    Keys {
        a: seal(),
        b: seal(),
        thief: seal(),
        server: sign(),
        other: sign(),
    }
});

fn server() -> Verifier {
    Verifier::new(&KEYS.server.public)
}

fn statement(named: &Named, recipients: &[Hex<48>], sent: &Sent) -> Statement {
    Statement {
        format: STATEMENT_FORMAT.to_owned(),
        place: Place {
            backup: named.backup,
            series: named.series,
            number: named.number,
            signer: named.signer,
            previous: None,
            claimed_at: datetime!(2027-01-01 00:00 UTC),
        },
        history: History::First,
        root: Some(Root {
            backend: "file".to_owned(),
            key: "0123456789abcdef".to_owned(),
            mount: None,
            versions: Vec::new(),
        }),
        recipients: recipients.to_vec(),
        chunks: sent.chunks,
        sealed_bytes: sent.bytes,
        sealed_sha384: sent.sha384,
    }
}

/// Seals `files` to `to`, signed by `signer`.
fn sealed_by(signer: &Signer, to: &[&SealKey], files: &[(&str, &[u8])]) -> Vec<u8> {
    let to: Vec<SealPublic> = to.iter().map(|key| key.public.clone()).collect();
    let place = (Hex(crypto::random()), Hex([7; 16]), 3);
    let (header, cipher) = Header::make(place, &to, signer).expect("a header");
    let (named, recipients) = (header.named, header.recipients.clone());
    let sealer = Sealer::new(Vec::new(), (header, cipher)).expect("begun");
    let mut writer = Writer::new(sealer);
    for (path, content) in files {
        writer.file(path, &mut &content[..]).expect("written");
    }
    let sealer = writer.finish(|_| b"{}".to_vec()).expect("the manifest");
    let (sent, unsigned) = sealer.finish().expect("the chunks");
    let receipt = sign(&statement(&named, &recipients, &sent), signer).expect("signed");
    unsigned.finish(&receipt).expect("the end")
}

fn sealed(to: &[&SealKey], files: &[(&str, &[u8])]) -> Vec<u8> {
    sealed_by(&KEYS.server, to, files)
}

/// Keeps the files in memory.
#[derive(Default)]
struct Kept(Vec<(String, Vec<u8>)>);

impl Sink for Kept {
    fn begin(&mut self, path: &str) -> io::Result<()> {
        self.0.push((path.to_owned(), Vec::new()));
        Ok(())
    }
    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.last_mut().expect("begun").1.extend_from_slice(bytes);
        Ok(())
    }
    fn end(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn dropped_file(&mut self, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn dropped_tenant(&mut self, _: &str) -> io::Result<()> {
        Ok(())
    }
}

type Files = Vec<(String, Vec<u8>)>;

/// Opens `bytes` as a restore does: every check, in its order.
fn open(bytes: &[u8], key: &SealKey, signers: &[Verifier]) -> Result<Files, OpenError> {
    let mut from = bytes;
    let header = Header::read(&mut from)?;
    let signer = header.verify(signers)?;
    let cipher = header.open(key)?;
    let mut opener = Opener::new(Chunks::new(from, header), cipher);
    let mut kept = Kept::default();
    records::read(&mut opener, &mut kept).map_err(|e| match e {
        ReadError::Stream(e) => match e.downcast::<OpenError>() {
            Ok(e) => e,
            Err(e) => panic!("a stream error without its reason: {e}"),
        },
        e => panic!("chunks that open hold records: {e}"),
    })?;
    opener.into_chunks().finish(Some(signer))?;
    Ok(kept.0)
}

/// Checks `bytes` as `backup verify` does, without a private key.
fn verify(bytes: &[u8], signers: &[Verifier]) -> Result<Statement, OpenError> {
    let mut from = bytes;
    let header = Header::read(&mut from)?;
    let signer = header.verify(signers)?;
    let mut chunks = Chunks::new(from, header);
    chunks.skip()?;
    chunks.finish(Some(signer)).map(|(statement, _)| statement)
}

/// Both ways refuse `bytes`; the reason of each.
fn refused(bytes: &[u8]) -> (OpenError, OpenError) {
    (
        open(bytes, &KEYS.a, &[server()]).expect_err("a restore refuses it"),
        verify(bytes, &[server()]).expect_err("verify refuses it"),
    )
}

const SMALL: &[(&str, &[u8])] = &[("registry.key", b"root"), ("server.sqlite", b"registry")];

/// Three chunks: one file longer than two.
fn three_chunks() -> Vec<u8> {
    let content = vec![0x5a; 2 * CHUNK_LEN + 1000];
    sealed(&[&KEYS.a], &[("server.sqlite", &content)])
}

/// Where the chunks of a backup to `n` recipients begin, and each one's
/// length in the stream when it is full.
fn chunks_at(n: usize) -> usize {
    header_len(n)
}
const FULL: usize = FRAME_LEN + CHUNK_LEN + TAG_LEN;

#[test]
fn a_backup_opens_for_each_of_its_recipients() {
    let bytes = sealed(&[&KEYS.a, &KEYS.b], SMALL);
    for key in [&KEYS.a, &KEYS.b] {
        let files = open(&bytes, key, &[server()]).expect("opens");
        assert_eq!(
            files,
            [
                ("registry.key".to_owned(), b"root".to_vec()),
                ("server.sqlite".to_owned(), b"registry".to_vec()),
            ],
            "the files that were sealed"
        );
    }
    let statement = verify(&bytes, &[server()]).expect("verifies without a private key");
    assert_eq!(
        statement.recipients,
        [KEYS.a.public.id(), KEYS.b.public.id()],
        "it names both"
    );
}

/// The lengths at which a chunk is just full, and records that begin at the
/// first and the last byte of one.
#[test]
fn files_that_end_at_any_place_of_a_chunk_are_read_back() {
    // Before the content: the offset, the record's kind, its name's length
    // and name, a block's length. After it: the end mark, size and hash.
    let before = OFFSET_LEN + 1 + 2 + 1 + 4;
    let after = 4 + 8 + 48;
    let edges = [CHUNK_LEN - before - after, CHUNK_LEN - before, CHUNK_LEN];
    for size in edges.iter().flat_map(|&n| n - 2..=n + 2) {
        let content = vec![0x5a; size];
        let files: &[(&str, &[u8])] = &[("a", &content), ("b", b"after")];
        let read = open(&sealed(&[&KEYS.a], files), &KEYS.a, &[server()])
            .unwrap_or_else(|e| panic!("{size} bytes: {e}"));
        assert!(
            read.len() == 2 && read[0].1 == content && read[1].1 == b"after",
            "{size} bytes, and the file after them"
        );
    }
}

/// T1: of what is inside nothing shows, names included.
#[test]
fn nothing_inside_is_readable_in_the_stream() {
    let bytes = sealed(&[&KEYS.a], SMALL);
    for text in [&b"registry"[..], b"sqlite", b"root"] {
        // The statement names the root key in clear, under this name.
        let sealed = &bytes[..bytes.len() - SIGNATURE_LEN - 1500];
        assert!(
            !sealed.windows(text.len()).any(|w| w == text),
            "{} is not in the sealed part",
            String::from_utf8_lossy(text)
        );
    }
}

/// T2, T3: without a recipient's private key the stream does not open, and
/// the server keeps nothing that would open it.
#[test]
fn a_key_that_is_not_a_recipients_opens_nothing() {
    let bytes = sealed(&[&KEYS.a], SMALL);
    let error = open(&bytes, &KEYS.thief, &[server()]).expect_err("refused");
    assert!(
        matches!(error, OpenError::NotARecipient(id) if id == KEYS.thief.public.id()),
        "{error}"
    );
}

/// A thief who writes their own id over a recipient's, and is believed by a
/// reader that checks no signature, still has no key.
#[test]
fn a_header_with_the_thiefs_id_does_not_open_for_the_thief() {
    let mut bytes = sealed(&[&KEYS.a], SMALL);
    let at = 8 + 2 + 2 + 16 + 16 + 8 + 48 + 1;
    bytes[at..at + 48].copy_from_slice(&KEYS.thief.public.id().0);
    let header = Header::read(&mut &bytes[..]).expect("it is well formed");
    assert!(
        matches!(header.open(&KEYS.thief), Err(OpenError::Key)),
        "the wrap is not for this key"
    );
    assert!(
        matches!(
            header.verify(&[server()]),
            Err(OpenError::Signature("header"))
        ),
        "and the signature shows the change"
    );
}

/// T4: any byte of a small backup changed, found with a private key and
/// without one.
#[test]
fn a_change_of_any_byte_is_refused() {
    let whole = sealed(&[&KEYS.a], SMALL);
    // Every byte but, of the long keys and signatures, each 97th.
    let long = chunks_at(1);
    let end = whole.len() - 2 * SIGNATURE_LEN;
    let step = |at: usize| if at < long || at > end { 97 } else { 1 };
    let mut at = 0;
    while at < whole.len() {
        let mut changed = whole.clone();
        changed[at] ^= 0x40;
        refused(&changed);
        at += step(at);
    }
}

/// T4: the backup cut at every chunk border, and at places inside each part.
#[test]
fn a_backup_cut_short_is_refused() {
    let whole = three_chunks();
    let first = chunks_at(1);
    let last = first + 2 * FULL;
    let borders = [first, first + FULL, last];
    let end = whole.len() - (header_len(1) + 4 + SIGNATURE_LEN + 16);
    let near = borders
        .into_iter()
        .chain([end])
        .flat_map(|at| [at - 1, at, at + 1, at + FRAME_LEN]);
    for cut in near.chain([0, 1, 7, 8, 100, whole.len() - 1]) {
        let (by_restore, by_verify) = refused(&whole[..cut]);
        for error in [by_restore, by_verify] {
            assert!(
                matches!(error, OpenError::Cut(_) | OpenError::NotABackup),
                "cut at {cut} of {}: {error}",
                whole.len()
            );
        }
    }
    // A small one, at every byte of its end.
    let small = sealed(&[&KEYS.a], SMALL);
    for cut in small.len() - header_len(1) - SIGNATURE_LEN - 1500..small.len() {
        verify(&small[..cut], &[server()]).expect_err("cut inside its end");
    }
}

/// T4: chunks swapped, repeated, left out, and the last flag moved.
#[test]
fn chunks_out_of_their_places_are_refused() {
    let whole = three_chunks();
    let first = chunks_at(1);
    let (head, rest) = whole.split_at(first);
    let (one, rest) = rest.split_at(FULL);
    let (two, rest) = rest.split_at(FULL);
    for (case, parts) in [
        ("swapped", [head, two, one, rest].concat()),
        ("repeated", [head, one, one, two, rest].concat()),
        ("left out", [head, one, rest].concat()),
    ] {
        let (by_restore, by_verify) = refused(&parts);
        assert!(
            matches!(by_restore, OpenError::Chunk(_)),
            "{case}: {by_restore}"
        );
        assert!(
            matches!(by_verify, OpenError::AnotherStatement),
            "{case}: {by_verify}"
        );
    }
    let mut early = whole.clone();
    early[first] = 1;
    assert!(
        matches!(refused(&early).0, OpenError::Chunk(0)),
        "a chunk said to be the last"
    );
}

/// T5: any part of one backup in another of the same server, to the same
/// recipient.
#[test]
fn parts_of_two_backups_are_refused() {
    let one = sealed(&[&KEYS.a], SMALL);
    let two = sealed(&[&KEYS.a], SMALL);
    assert_eq!(one.len(), two.len(), "two backups of the same files");
    let first = chunks_at(1);
    let end = first
        + FRAME_LEN
        + u32::from_be_bytes(one[first + 1..first + 5].try_into().expect("4 bytes")) as usize
        + TAG_LEN;
    let statement = end + header_len(1);
    for (case, joined, by_restore) in [
        ("header", [&one[..first], &two[first..]].concat(), "chunk 0"),
        ("end", [&one[..end], &two[end..]].concat(), "two copies"),
        (
            "statement",
            [&one[..statement], &two[statement..]].concat(),
            "other bytes",
        ),
    ] {
        let (error, _) = refused(&joined);
        assert!(
            error.to_string().contains(by_restore),
            "the {case} of one before the rest of the other: {error}"
        );
    }
}

/// M1: another server the custodian trusts signs what this one made.
#[test]
fn another_trusted_server_cannot_pass_the_backup_off_as_its_own() {
    let both = [server(), Verifier::new(&KEYS.other.public)];
    let bytes = sealed(&[&KEYS.a], SMALL);
    let header = Header::read(&mut &bytes[..]).expect("reads");
    let at = 8 + 2 + 2 + 16 + 16 + 8;
    let id = crypto::signer_id(&KEYS.other.public);
    let mut stolen = bytes.clone();
    stolen[at..at + 48].copy_from_slice(&id.0);
    // The thief also has the other server's signing key, and signs the
    // header anew.
    let core = header_len(1) - 48 - SIGNATURE_LEN;
    let hash = Sha384::of(&stolen[..core]);
    let message = [label!("header"), &hash.0, &stolen[core..core + 48]].concat();
    let signature = KEYS.other.sign(&message).expect("signs");
    stolen[core + 48..core + 48 + SIGNATURE_LEN].copy_from_slice(&signature);
    assert_eq!(header.named.signer, server().id, "made by this server");
    assert!(
        matches!(open(&stolen, &KEYS.a, &both), Err(OpenError::Key)),
        "the signer's id is in every key"
    );
}

/// T7, M3: whoever has the public seal key can seal, and is refused at the
/// header, before a chunk is read.
#[test]
fn a_backup_of_an_unknown_signer_is_refused_at_its_header() {
    let forged = sealed_by(&KEYS.other, &[&KEYS.a], SMALL);
    let header_only = &forged[..header_len(1)];
    let (error, _) = refused(header_only);
    assert!(
        matches!(error, OpenError::UnknownSigner(id) if id == crypto::signer_id(&KEYS.other.public)),
        "{error}"
    );
}

/// A recipient knows the keys of the chunks, not the server's signature.
#[test]
fn a_recipient_cannot_change_a_backup_for_another() {
    let bytes = sealed(&[&KEYS.a, &KEYS.b], SMALL);
    let mut from = &bytes[..];
    let header = Header::read(&mut from).expect("reads");
    let named = header.named;
    let recipients = header.recipients.clone();
    let cipher = header.open(&KEYS.a).expect("a recipient opens it");
    let mut writer = Writer::new(Sealer::new(Vec::new(), (header, cipher)).expect("begun"));
    writer
        .file("server.sqlite", &mut &b"forged"[..])
        .expect("written");
    let sealer = writer.finish(|_| b"{}".to_vec()).expect("written");
    let (sent, unsigned) = sealer.finish().expect("written");
    let receipt = sign(&statement(&named, &recipients, &sent), &KEYS.other).expect("signed");
    let forged = unsigned.finish(&receipt).expect("written");
    assert!(
        matches!(
            open(&forged, &KEYS.b, &[server()]),
            Err(OpenError::Signature("statement"))
        ),
        "the chunks open, and the statement gives it away"
    );
}

/// What the key check is for: a backup key that is not the one the header
/// was made with is found before any chunk.
#[test]
fn a_changed_key_check_is_found_by_the_recipient() {
    let mut bytes = sealed(&[&KEYS.a], SMALL);
    let at = header_len(1) - SIGNATURE_LEN - 1;
    bytes[at] ^= 1;
    let header = Header::read(&mut &bytes[..]).expect("reads");
    assert!(
        matches!(header.open(&KEYS.a), Err(OpenError::Key)),
        "the same error as a wrap that does not open"
    );
}

#[test]
fn what_is_not_this_format_is_named() {
    let whole = sealed(&[&KEYS.a], SMALL);
    let with = |at: usize, value: u8| {
        let mut bytes = whole.clone();
        bytes[at] = value;
        refused(&bytes).0
    };
    assert!(matches!(with(0, b'X'), OpenError::NotABackup), "the magic");
    assert!(matches!(with(9, 2), OpenError::Version(2)), "the version");
    assert!(matches!(with(11, 2), OpenError::Suite(2)), "the suite");
    for n in [0, 17, 255] {
        assert!(
            matches!(with(100, n), OpenError::Malformed("header")),
            "{n} recipients"
        );
    }
    assert!(
        matches!(refused(&whole[..0]).0, OpenError::NotABackup),
        "an empty file"
    );
}

/// A length outside its bounds is refused before memory is taken for it.
#[test]
fn a_chunk_of_another_length_is_refused() {
    let whole = sealed(&[&KEYS.a], SMALL);
    let at = chunks_at(1);
    for (last, len) in [
        (1, 0),
        (1, 4),
        (1, CHUNK_LEN as u32 + 1),
        (1, u32::MAX),
        (0, 100),
        (2, 100),
    ] {
        let mut bytes = whole.clone();
        bytes[at] = last;
        bytes[at + 1..at + 5].copy_from_slice(&len.to_be_bytes());
        assert!(
            matches!(refused(&bytes).0, OpenError::Malformed("chunks")),
            "last {last}, length {len}"
        );
    }
}

#[test]
fn bytes_after_the_end_are_refused() {
    let mut bytes = sealed(&[&KEYS.a], SMALL);
    bytes.push(0);
    let (by_restore, by_verify) = refused(&bytes);
    assert!(
        matches!(by_restore, OpenError::AfterEnd) && matches!(by_verify, OpenError::AfterEnd),
        "padding is named"
    );
}

/// The offsets lead a salvage to the records, so a wrong one is refused
/// while the backup is whole.
#[test]
fn an_offset_that_leads_nowhere_is_refused() {
    let place = (Hex([1; 16]), Hex([7; 16]), 1);
    let to = [KEYS.a.public.clone()];
    let send = |offset: u32| {
        let made = Header::make(place, &to, &KEYS.server).expect("a header");
        let mut sealer = Sealer::new(Vec::new(), made).expect("begun");
        sealer.offset = offset;
        // The manifest alone, without saying where it begins.
        sealer.write_all(b"\x03\0\0\0\x02{}").expect("written");
        let (_, unsigned) = sealer.finish().expect("written");
        unsigned.to
    };
    let read = |bytes: &[u8]| {
        let mut from = bytes;
        let header = Header::read(&mut from).expect("reads");
        let cipher = header.open(&KEYS.a).expect("opens");
        let mut opener = Opener::new(Chunks::new(from, header), cipher);
        records::read(&mut opener, &mut Kept::default()).map(|_| ())
    };
    assert!(read(&send(4)).is_ok(), "the right one");
    for offset in [0, 3, 5, 11, NONE_BEGINS] {
        let error = read(&send(offset)).expect_err("refused");
        assert!(
            error.to_string().contains("does not begin where"),
            "{offset}: {error}"
        );
    }
}

#[test]
fn a_receipt_is_taken_from_its_signer_only() {
    let bytes = sealed(&[&KEYS.a], SMALL);
    let mut from = &bytes[..];
    let header = Header::read(&mut from).expect("reads");
    let mut chunks = Chunks::new(from, header);
    chunks.skip().expect("whole");
    let (statement, receipt) = chunks.finish(Some(&server())).expect("whole");
    assert_eq!(
        verify_receipt(&receipt, &[server()]).expect("its own"),
        statement,
        "the statement it was signed with"
    );
    let mut changed = receipt.clone();
    changed.statement = changed.statement.replace("\"number\":3", "\"number\":2");
    assert_ne!(changed, receipt, "the case changes the number");
    assert!(
        matches!(
            verify_receipt(&changed, &[server()]),
            Err(OpenError::Signature("receipt"))
        ),
        "a changed one"
    );
    assert!(
        matches!(
            verify_receipt(&receipt, &[Verifier::new(&KEYS.other.public)]),
            Err(OpenError::UnknownSigner(_))
        ),
        "of a signer not given"
    );
}

#[test]
fn a_header_takes_one_to_sixteen_different_recipients() {
    let place = (Hex([1; 16]), Hex([7; 16]), 1);
    let make = |to: &[SealPublic]| Header::make(place, to, &KEYS.server);
    let a = KEYS.a.public.clone();
    assert!(make(&[]).is_err(), "none");
    assert!(make(&[a.clone(), a]).is_err(), "the same twice");
    let many: Vec<SealPublic> = (0..17)
        .map(|_| SealKey::generate().expect("a key").public)
        .collect();
    assert!(make(&many).is_err(), "seventeen");
    let (header, _) = make(&many[..16]).expect("sixteen");
    assert_eq!(header.bytes().len(), 33_144, "the longest header");
    assert_eq!(
        Header::read(&mut header.bytes()).expect("reads"),
        header,
        "read back"
    );
}
