// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of the key files.

use base64::Engine as _;

use super::{
    KeyFileError, ROUNDS, ROUNDS_TAKEN, SEAL_PRIVATE, SEAL_PRIVATE_LEN, STANDARD, SealKey,
    Verifier, Zeroizing, crypto, parse_seal_public, parse_signer, passphrase, private_file,
    seal_public_file, signer_id, signing_private_file, signing_public_file,
};

const PHRASE: &[u8] = b"0123-4567-89ab-cdef-ghjk-mnpq";
/// The fewest rounds taken, so that the tests are quick.
const FEW: u32 = *ROUNDS_TAKEN.start();

fn ask(answer: &'static [u8]) -> impl FnMut() -> Option<Zeroizing<Vec<u8>>> {
    move || Some(Zeroizing::new(answer.to_vec()))
}

fn never() -> Option<Zeroizing<Vec<u8>>> {
    panic!("no passphrase is asked for")
}

fn protected(key: &SealKey, rounds: u32) -> Zeroizing<Vec<u8>> {
    private_file(
        SEAL_PRIVATE,
        key.public.id(),
        &key.private,
        Some((PHRASE, rounds)),
    )
    .expect("written")
}

/// `text` with the member `name` set to `value`.
fn with(text: &[u8], name: &str, value: serde_json::Value) -> Vec<u8> {
    let mut file: serde_json::Value = serde_json::from_slice(text).expect("JSON");
    let place = file.pointer_mut(name).expect("the member");
    assert_ne!(*place, value, "the case changes {name}");
    *place = value;
    serde_json::to_vec(&file).expect("JSON")
}

#[test]
fn a_seal_key_is_read_back_from_its_files() {
    let key = SealKey::generate().expect("a key");
    let public = parse_seal_public(&seal_public_file(&key.public)).expect("reads");
    assert!(public == key.public, "the public file");
    let plain = key.file(None).expect("written");
    let read = SealKey::parse(&plain, &mut never).expect("reads");
    assert!(
        read.private.bytes() == key.private.bytes(),
        "the private file, without a passphrase"
    );
    let read = SealKey::parse(&protected(&key, FEW), &mut ask(PHRASE)).expect("reads");
    assert!(
        read.private.bytes() == key.private.bytes(),
        "the private file, with one"
    );
}

#[test]
fn a_signing_key_is_read_back_from_its_files() {
    let seed = crypto::signing_private().expect("a key");
    let signer = parse_signer(&signing_private_file(&seed).expect("written")).expect("reads");
    let verifier = Verifier::parse(&signing_public_file(&signer.public)).expect("reads");
    let signature = signer.sign(b"m").expect("signs");
    assert_eq!(verifier.verify(b"m", &signature), Ok(()), "one key");
    assert_eq!(verifier.id, signer_id(&signer.public), "one id");
}

#[test]
fn a_protected_file_opens_with_its_own_passphrase_only() {
    let key = SealKey::generate().expect("a key");
    let text = protected(&key, FEW);
    assert!(
        matches!(
            SealKey::parse(&text, &mut ask(b"another")),
            Err(KeyFileError::Passphrase)
        ),
        "another passphrase"
    );
    assert!(
        matches!(
            SealKey::parse(&text, &mut || None),
            Err(KeyFileError::NeedsPassphrase)
        ),
        "none"
    );
    let shown = String::from_utf8_lossy(&text);
    assert!(
        !shown.contains(&STANDARD.encode(&key.private.bytes()[..30])),
        "the key is not in the file"
    );
}

/// L2: whoever can write the file cannot make guessing cheaper, or a
/// restore endless.
#[test]
fn every_member_of_a_protected_file_is_authenticated_and_the_rounds_bounded() {
    let key = SealKey::generate().expect("a key");
    let text = protected(&key, FEW);
    for (name, value) in [
        ("/passphrase/pbkdf2_sha512_rounds", (FEW + 1).into()),
        ("/passphrase/salt", "00".repeat(32).into()),
        ("/id", "00".repeat(48).into()),
    ] {
        assert!(
            matches!(
                SealKey::parse(&with(&text, name, value), &mut ask(PHRASE)),
                Err(KeyFileError::Passphrase)
            ),
            "{name} changed"
        );
    }
    for rounds in [0, 1000, FEW - 1, ROUNDS_TAKEN.end() + 1, u32::MAX] {
        let text = with(&text, "/passphrase/pbkdf2_sha512_rounds", rounds.into());
        assert!(
            matches!(
                SealKey::parse(&text, &mut never),
                Err(KeyFileError::NotAKey(_))
            ),
            "{rounds} rounds are refused before the passphrase is asked"
        );
    }
    assert!(ROUNDS_TAKEN.contains(&ROUNDS), "what is written is taken");
}

/// L3: a private file put together from two keys, or damaged in either
/// half, is refused when it is read and not in the disaster.
#[test]
fn a_damaged_private_key_is_refused() {
    let key = SealKey::generate().expect("a key");
    let text = key.file(None).expect("written");
    // The secret vector, the public key, its hash, the value for refusals
    // is not provable; the P-384 number.
    for at in [0, 1000, 1536, 3000, 3104, SEAL_PRIVATE_LEN - 1] {
        let mut bytes = key.private.bytes().to_vec();
        bytes[at] ^= 1;
        let text = with(&text, "/key", STANDARD.encode(bytes).into());
        assert!(
            matches!(SealKey::parse(&text, &mut never), Err(KeyFileError::Id)),
            "byte {at} changed"
        );
    }
    let other = SealKey::generate().expect("a key");
    let mut mixed = key.private.bytes().to_vec();
    let half = SEAL_PRIVATE_LEN - 48;
    mixed[half..].copy_from_slice(&other.private.bytes()[half..]);
    assert!(
        matches!(
            SealKey::parse(
                &with(&text, "/key", STANDARD.encode(mixed).into()),
                &mut never
            ),
            Err(KeyFileError::Id)
        ),
        "the halves of two keys"
    );
    for len in [0, SEAL_PRIVATE_LEN - 1, SEAL_PRIVATE_LEN + 1, 4096] {
        let text = with(&text, "/key", STANDARD.encode(vec![1; len]).into());
        assert!(
            matches!(
                SealKey::parse(&text, &mut never),
                Err(KeyFileError::NotAKey(_))
            ),
            "{len} bytes"
        );
    }
}

/// M6: a public file whose key was swapped does not have its id.
#[test]
fn a_public_file_with_another_key_under_its_id_is_refused() {
    let (key, other) = (
        SealKey::generate().expect("a key"),
        SealKey::generate().expect("a key"),
    );
    let text = seal_public_file(&other.public);
    let swapped = with(&text, "/id", key.public.id().to_string().into());
    assert!(
        matches!(parse_seal_public(&swapped), Err(KeyFileError::Id)),
        "the id is the key's"
    );
}

#[test]
fn a_file_of_another_kind_is_named_and_never_quoted() {
    let key = SealKey::generate().expect("a key");
    let private = key.file(None).expect("written");
    let error = parse_seal_public(&private).expect_err("a private file");
    assert!(
        error
            .to_string()
            .contains("this is vcon-server.seal-private-key/1"),
        "{error}"
    );
    let text = with(&private, "/passphrase", "sesame".into());
    let error = SealKey::parse(&text, &mut never).expect_err("malformed");
    assert!(
        !error.to_string().contains("sesame"),
        "what a private file holds is not shown"
    );
    for bad in [&b""[..], b"{}", b"master key bytes", b"[1]"] {
        assert!(
            matches!(
                SealKey::parse(bad, &mut never),
                Err(KeyFileError::NotAKey(_))
            ),
            "not a key file"
        );
    }
}

#[test]
fn a_passphrase_is_24_characters_that_differ_each_time() {
    let (one, two) = (passphrase().expect("made"), passphrase().expect("made"));
    assert_eq!(one.len(), 29, "24 characters and 5 hyphens");
    assert!(
        one.split('-').all(|group| group.len() == 4
            && group
                .bytes()
                .all(|b| b.is_ascii_digit() || (b.is_ascii_lowercase() && !b"ilou".contains(&b)))),
        "six groups of four, without i, l, o and u"
    );
    assert!(*one != *two, "random");
}
