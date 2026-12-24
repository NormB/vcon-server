// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The sample backup of the format page, tests/data/sealed-backup: made
//! once and never again, so that every later build opens what this one
//! wrote, and the values on the way are the ones the page's readers find.
//!
//! `VCON_SERVER_WRITE_SEALED_SAMPLE=1` writes it where there is none.
//! `scripts/read_sealed_backup.py --vectors` writes `vectors.json` from it:
//! the second reader's values, not this code's.

use std::path::PathBuf;

use super::crypto::{self, Cipher, Encapsulated, NONCE_LEN};
use super::header::Header;
use super::keys::{self, SealKey, Verifier};
use super::restore::{self, Nowhere, Signers, tests as sealed};

fn sample(name: &str) -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "tests/data/sealed-backup", name]
        .iter()
        .collect()
}

fn read(name: &str) -> Vec<u8> {
    std::fs::read(sample(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn vector(name: &str) -> Vec<u8> {
    let all: serde_json::Value = serde_json::from_slice(&read("vectors.json")).expect("JSON");
    let text = all[name].as_str().unwrap_or_else(|| panic!("no {name}"));
    (0..text.len() / 2)
        .map(|n| u8::from_str_radix(&text[2 * n..2 * n + 2], 16).expect("hex"))
        .collect()
}

#[test]
fn write_the_sample_where_there_is_none() {
    if std::env::var_os("VCON_SERVER_WRITE_SEALED_SAMPLE").is_none() {
        return;
    }
    let write = |name: &str, bytes: &[u8]| {
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(sample(name))
            .and_then(|mut file| file.write_all(bytes))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    };
    write("backup.sealed", &sealed::whole());
    write("custodian.key", &sealed::key().file(None).expect("written"));
    write(
        "custodian.key.pub",
        &keys::seal_public_file(&sealed::key().public),
    );
    write(
        "server.key.pub",
        &keys::signing_public_file(&sealed::server().public),
    );
}

fn custodian() -> SealKey {
    SealKey::parse(&read("custodian.key"), &mut || None).expect("the sample's key")
}

#[test]
fn the_sample_opens_with_every_check() {
    let signers = [Verifier::parse(&read("server.key.pub")).expect("the sample's signer")];
    let opened = restore::open(
        &read("backup.sealed")[..],
        &custodian(),
        Signers::Known(&signers),
        &mut Nowhere,
    )
    .expect("this build opens what an earlier one sealed");
    assert_eq!(opened.manifest.files, 6, "its files");
    let public = keys::parse_seal_public(&read("custodian.key.pub")).expect("the public key");
    assert_eq!(public.id(), custodian().public.id(), "its public file");
}

/// Every step between the keys and the first chunk gives the value the
/// second reader found.
#[test]
fn the_values_on_the_way_are_the_second_readers() {
    let backup = read("backup.sealed");
    let header = Header::read(&mut &backup[..]).expect("reads");
    let key = custodian();
    let entry = &backup[101 + 48..];
    let sent = Encapsulated {
        kem: Box::new(*entry.first_chunk().expect("c1")),
        point: *entry[1568..].first_chunk().expect("c2"),
    };
    let shared = crypto::decapsulate(&key.private, &sent).expect("decapsulates");
    assert!(
        shared.bytes() == [vector("k1"), vector("k2")].concat(),
        "K1 and K2"
    );
    let info = super::header::wrap_info(&header.named.backup, &sent, &key.public);
    assert!(info == vector("fixed_info"), "FixedInfo, every byte");
    let wrap = crypto::key_from_shared(&shared, &info).expect("derives");
    assert!(wrap.bytes() == vector("kek"), "the wrapping key");
    let at = 101 + 1773 + 48 + 4627;
    let nonce: [u8; NONCE_LEN] = *backup[at + 5..].first_chunk().expect("a nonce");
    assert!(
        nonce[..] == vector("chunk_0_nonce"),
        "the first chunk's nonce"
    );
    let len = u32::from_be_bytes(*backup[at + 1..].first_chunk().expect("a length")) as usize;
    let key = crypto::Secret::new(32, |to| {
        to.copy_from_slice(&vector("chunk_key"));
        true
    })
    .expect("a page");
    let mut chunk = backup[at + 17..][..len + 16].to_vec();
    let plain = Cipher::new(&key)
        .expect("a cipher")
        .open(nonce, &vector("chunk_0_aad"), &mut chunk)
        .expect("the chunk opens with the second reader's key and associated data");
    assert!(
        super::Sha384::of(plain).0[..] == vector("chunk_0_plaintext_sha384"),
        "and gives the same plaintext"
    );
}
