// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Tests of the cryptography: that each piece is the published algorithm,
//! computed here a second way, by AWS-LC whichever library the build is on,
//! and refuses what it must.

use aws_lc_rs::hmac;
use aws_lc_rs::kem::{DecapsulationKey, ML_KEM_1024};

use super::{
    Cipher, Failed, KEM_LEN, KEM_PRIVATE_LEN, KEM_PUBLIC_AT, SEAL_PRIVATE_LEN, SHARED_LEN,
    SealPublic, Secret, Signer, decapsulate, derived_check, derived_key, encapsulate,
    key_from_passphrase, key_from_shared, random, random_key, seal_private, signing_private,
    verify,
};

fn secret(bytes: &[u8]) -> Secret {
    Secret::new(bytes.len(), |to| {
        to.copy_from_slice(bytes);
        true
    })
    .expect("a locked page")
}

fn hmac_sha384(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut context = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA384, key));
    parts.iter().for_each(|part| context.update(part));
    context.sign().as_ref().to_vec()
}

/// The definitions of the format page, from HMAC alone.
#[test]
fn both_key_derivations_are_one_hmac_as_the_format_page_says() {
    let shared = secret(&[3; SHARED_LEN]);
    assert!(
        key_from_shared(&shared, b"info").expect("derives").bytes()
            == &hmac_sha384(&[0; 128], &[&[0, 0, 0, 1], &[3; SHARED_LEN], b"info"])[..32],
        "the one-step KDF, its salt 128 zero bytes"
    );
    let key = secret(&[5; 32]);
    let whole = hmac_sha384(&[5; 32], &[&[0, 0, 0, 1], b"info"]);
    assert!(
        derived_key(&key, b"info").expect("derives").bytes() == &whole[..32],
        "the counter-mode KDF, 32 bytes"
    );
    assert!(
        derived_check(&key, b"info").expect("derives")[..] == whole[..],
        "the counter-mode KDF, 48 bytes"
    );
}

#[test]
fn a_recipient_finds_the_secrets_made_for_it_and_no_other_does() {
    let (mine, other) = (
        seal_private().expect("a key"),
        seal_private().expect("a key"),
    );
    let public = SealPublic::of(&mine).expect("its public half");
    let (sent, shared) = encapsulate(&public).expect("encapsulates");
    assert!(
        decapsulate(&mine, &sent).expect("decapsulates").bytes() == shared.bytes(),
        "the same secrets"
    );
    // Neither half alone is enough: each is replaced by another key's.
    let mut mixed = [0; SEAL_PRIVATE_LEN];
    for (kem, scalar) in [(&mine, &other), (&other, &mine)] {
        mixed[..KEM_PRIVATE_LEN].copy_from_slice(&kem.bytes()[..KEM_PRIVATE_LEN]);
        mixed[KEM_PRIVATE_LEN..].copy_from_slice(&scalar.bytes()[KEM_PRIVATE_LEN..]);
        assert!(
            decapsulate(&secret(&mixed), &sent)
                .expect("gives something")
                .bytes()
                != shared.bytes(),
            "one half of the key gives other secrets"
        );
    }
}

#[test]
fn a_changed_encapsulation_gives_other_secrets_or_none() {
    let mine = seal_private().expect("a key");
    let public = SealPublic::of(&mine).expect("its public half");
    let (sent, shared) = encapsulate(&public).expect("encapsulates");
    let mut changed = sent.clone();
    changed.kem[7] ^= 1;
    assert!(
        decapsulate(&mine, &changed)
            .expect("gives something")
            .bytes()
            != shared.bytes(),
        "ML-KEM does not fail, it gives another secret"
    );
    let mut changed = sent.clone();
    changed.point[40] ^= 1;
    assert!(
        decapsulate(&mine, &changed).is_err(),
        "a point off the curve"
    );
    for first in [0, 2, 3, 6, 7] {
        let mut changed = sent.clone();
        changed.point[0] = first;
        assert!(
            decapsulate(&mine, &changed).is_err(),
            "a point that begins with {first}"
        );
    }
}

/// FIPS 203, 7.2: a key whose numbers are not below the modulus is refused.
#[test]
fn a_public_key_that_is_none_is_refused() {
    let mine = seal_private().expect("a key");
    let mut public = SealPublic::of(&mine).expect("its public half");
    public.kem[..3].fill(0xff);
    assert!(encapsulate(&public).is_err(), "an ML-KEM key out of range");
    let mut public = SealPublic::of(&mine).expect("its public half");
    public.point[40] ^= 1;
    assert!(encapsulate(&public).is_err(), "a point off the curve");
}

#[test]
fn the_public_half_is_the_one_the_library_gives() {
    let kem = DecapsulationKey::generate(&ML_KEM_1024).expect("a key");
    let public = kem.encapsulation_key().expect("its public half");
    let private = kem.key_bytes().expect("its bytes");
    assert!(
        private.as_ref()[KEM_PUBLIC_AT..][..KEM_LEN]
            == *public.key_bytes().expect("its bytes").as_ref(),
        "FIPS 203 keeps the public key inside the private one"
    );
    for bad in [0, SEAL_PRIVATE_LEN - 1, SEAL_PRIVATE_LEN] {
        assert!(
            SealPublic::of(&secret(&vec![0; bad])).is_err(),
            "{bad} zero bytes are no key"
        );
    }
}

#[test]
fn what_is_encrypted_opens_only_unchanged() {
    let cipher = Cipher::new(&random_key().expect("a key")).expect("a cipher");
    let mut data = *b"the plaintext";
    let (nonce, tag) = cipher.seal(b"where", &mut data).expect("encrypts");
    assert_ne!(&data, b"the plaintext", "it is encrypted");
    let sent: Vec<u8> = data.iter().chain(&tag).copied().collect();
    let open = |nonce, aad: &[u8], mut sent: Vec<u8>| {
        cipher.open(nonce, aad, &mut sent).map(|text| text.to_vec())
    };
    assert_eq!(
        open(nonce, b"where", sent.clone()),
        Ok(b"the plaintext".to_vec()),
        "unchanged"
    );
    assert_eq!(open(nonce, b"there", sent.clone()), Err(Failed), "moved");
    assert_eq!(open(random(), b"where", sent.clone()), Err(Failed), "nonce");
    for at in 0..sent.len() {
        let mut changed = sent.clone();
        changed[at] ^= 1;
        assert_eq!(open(nonce, b"where", changed), Err(Failed), "byte {at}");
    }
    assert_eq!(open(nonce, b"where", Vec::new()), Err(Failed), "no tag");
}

#[test]
fn a_signature_is_one_keys_over_one_message() {
    let seed = signing_private().expect("a key");
    let signer = Signer::new(&seed).expect("a signer");
    let again = Signer::new(&seed).expect("a signer");
    assert!(signer.public == again.public, "the seed is the whole key");
    let signature = signer.sign(b"message").expect("signs");
    assert_eq!(
        verify(&signer.public, b"message", &signature),
        Ok(()),
        "its own"
    );
    assert_eq!(
        verify(&signer.public, b"another", &signature),
        Err(Failed),
        "another message"
    );
    let other = Signer::new(&signing_private().expect("a key")).expect("a signer");
    assert_eq!(
        verify(&other.public, b"message", &signature),
        Err(Failed),
        "another key"
    );
    assert_eq!(
        verify(&signer.public, b"message", &signature[1..]),
        Err(Failed),
        "cut"
    );
}

/// PBKDF2-HMAC-SHA-512 by its definition: the first block is the exclusive
/// or of `rounds` HMACs, each over the one before.
#[test]
fn a_passphrase_gives_the_key_pbkdf2_defines() {
    let key = hmac::Key::new(hmac::HMAC_SHA512, b"correct horse");
    let salt: [u8; 32] = random();
    let mut salted = salt.to_vec();
    salted.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac::sign(&key, &salted);
    let mut block = u.as_ref().to_vec();
    for _ in 1..5 {
        u = hmac::sign(&key, u.as_ref());
        block.iter_mut().zip(u.as_ref()).for_each(|(b, u)| *b ^= u);
    }
    assert!(
        key_from_passphrase(b"correct horse", &salt, 5)
            .expect("derives")
            .bytes()
            == &block[..32],
        "five rounds"
    );
    assert!(
        key_from_passphrase(b"correct horse", &salt, 0).is_err(),
        "no rounds"
    );
}

#[test]
fn debug_shows_no_byte_of_a_secret() {
    assert_eq!(
        format!("{:?}", secret(&[0xab; 32])),
        "Secret(32 bytes)",
        "its length only"
    );
}
