// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The seam against published vectors and against AWS-LC called directly,
//! whatever library the build is on: the same bytes, and the same verdict on
//! keys and signatures that are changed, cut or of another kind.

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_ASN1, ECDSA_P256_SHA256_ASN1_SIGNING, ECDSA_P256_SHA256_FIXED_SIGNING,
    ECDSA_P384_SHA384_FIXED_SIGNING, EcdsaKeyPair, KeyPair, RSA_PKCS1_SHA256, RsaKeyPair,
    UnparsedPublicKey,
};

use super::{Ed25519Key, NONCE_LEN, P256Key, PublicKey, Refused, Sha256, TAG_LEN};

/// Sealing as the releases up to 0.6.5 did it: AWS-LC, with a nonce the
/// server drew. The ciphertext, then the tag.
pub(crate) fn sealed_as_0_6_5(
    key: &[u8],
    nonce: [u8; NONCE_LEN],
    ad: &[u8],
    text: &[u8],
) -> Vec<u8> {
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).expect("32 bytes"));
    let mut out = text.to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(ad), &mut out)
        .expect("seals");
    out
}

/// Opening as the releases up to 0.6.5 do it; None for a refusal.
pub(crate) fn opened_as_0_6_5(
    key: &[u8],
    nonce: [u8; NONCE_LEN],
    ad: &[u8],
    sealed: &[u8],
) -> Option<Vec<u8>> {
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).expect("32 bytes"));
    let mut text = sealed.to_vec();
    let len = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(ad),
            &mut text,
        )
        .ok()?
        .len();
    text.truncate(len);
    Some(text)
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

/// FIPS 180-4's example "abc" and the hash of nothing, whole and in parts.
#[test]
fn sha256_matches_the_published_values() {
    assert_eq!(
        super::sha256(b"abc").to_vec(),
        hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
        "abc"
    );
    let mut parts = Sha256::new();
    parts.update(b"a");
    parts.update(b"");
    parts.update(b"bc");
    assert_eq!(parts.finish(), super::sha256(b"abc"), "in parts");
    assert_eq!(
        Sha256::new().finish().to_vec(),
        hex("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
        "of nothing"
    );
}

/// Every nonce is new, though the buffer it comes back in is the caller's,
/// and what is sealed opens with it alone.
#[test]
fn sealing_makes_a_new_nonce_and_opening_needs_it() {
    let key = [7; 32];
    let mut seen = std::collections::HashSet::new();
    for _ in 0..1000 {
        let mut text = *b"text";
        let (nonce, _) = super::seal(&key, b"ad", &mut text);
        assert!(seen.insert(nonce), "a nonce came twice");
    }
    let mut text = b"text".to_vec();
    let (nonce, tag) = super::seal(&key, b"ad", &mut text);
    assert_ne!(text, b"text", "the text is encrypted");
    text.extend(tag);
    let open = |key: &[u8], nonce: &[u8; NONCE_LEN], ad: &[u8], sealed: &[u8]| {
        let mut out = sealed.to_vec();
        super::open(key, nonce, ad, &mut out).map(|len| out[..len].to_vec())
    };
    assert_eq!(
        open(&key, &nonce, b"ad", &text).as_deref(),
        Ok(&b"text"[..]),
        "it opens"
    );
    let mut other = nonce;
    other[11] ^= 1;
    for (why, refused) in [
        ("nonce", open(&key, &other, b"ad", &text)),
        ("key", open(&[8; 32], &nonce, b"ad", &text)),
        ("associated data", open(&key, &nonce, b"aD", &text)),
        ("tag", open(&key, &nonce, b"ad", &text[..text.len() - 1])),
        ("no tag", open(&key, &nonce, b"ad", &text[..TAG_LEN - 1])),
        ("nothing", open(&key, &nonce, b"ad", b"")),
    ] {
        assert_eq!(refused, Err(Refused), "another {why}");
    }
}

/// What does not open leaves no plaintext in the caller's buffer.
#[test]
fn a_refused_text_is_not_left_in_the_buffer() {
    let key = [7; 32];
    let plain = [0x5a; 4096];
    let mut sealed = plain.to_vec();
    let (nonce, mut tag) = super::seal(&key, b"ad", &mut sealed);
    tag[0] ^= 1;
    sealed.extend(tag);
    assert_eq!(
        super::open(&key, &nonce, b"ad", &mut sealed),
        Err(Refused),
        "the tag is changed"
    );
    assert!(
        !sealed.windows(16).any(|w| w == &plain[..16]),
        "a run of the plaintext is in the buffer"
    );
}

/// RFC 8032, section 7.1, test 2.
#[test]
fn ed25519_matches_rfc_8032() {
    let seed: [u8; 32] = hex("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb")
        .try_into()
        .expect("32 bytes");
    let key = Ed25519Key::from_seed(&seed);
    assert_eq!(
        key.public().to_vec(),
        hex("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c"),
        "the public key"
    );
    let signature = key.sign(&[0x72]);
    assert_eq!(
        signature.to_vec(),
        hex(concat!(
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da",
            "085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"
        )),
        "the signature"
    );
    assert!(
        super::verify(PublicKey::Ed25519(&key.public()), &[0x72], &signature),
        "it verifies"
    );
}

/// AWS-LC takes a new P-256 key, its point and what it signs, and each key is
/// new.
#[test]
fn a_new_p256_key_is_one_that_aws_lc_reads() {
    let key = P256Key::generate();
    assert_eq!(
        (key.public().len(), key.public()[0]),
        (65, 4),
        "an uncompressed point"
    );
    let read = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &key.pkcs8())
        .expect("the PKCS #8 form");
    assert_eq!(read.public_key().as_ref(), key.public(), "of the same key");
    let point = UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key.public());
    let signature = key.sign(b"m");
    assert!(point.verify(b"m", &signature).is_ok(), "it verifies");
    assert!(point.verify(b"M", &signature).is_err(), "for its message");
    assert_ne!(key.public(), P256Key::generate().public(), "another key");
}

/// A signature by AWS-LC verifies; a changed message, signature or key, a cut
/// one, one as long as another scheme's and none at all do not.
#[test]
fn each_scheme_takes_its_own_signature_alone() {
    let rng = aws_lc_rs::rand::SystemRandom::new();
    let rsa = RsaKeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).expect("a key");
    let mut rs256 = vec![0; rsa.public_modulus_len()];
    rsa.sign(&RSA_PKCS1_SHA256, &rng, b"m", &mut rs256)
        .expect("signs");
    let n = rsa.public_key().modulus();
    let n = n.big_endian_without_leading_zero().to_vec();
    let e = rsa.public_key().exponent();
    let e = e.big_endian_without_leading_zero().to_vec();
    let p256 = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).expect("a key");
    let p384 = EcdsaKeyPair::generate(&ECDSA_P384_SHA384_FIXED_SIGNING).expect("a key");
    let ed = Ed25519Key::from_seed(&[9; 32]);
    let signed = |pair: &EcdsaKeyPair| pair.sign(&rng, b"m").expect("signs").as_ref().to_vec();
    let public = ed.public();
    let cases = [
        (PublicKey::Rs256 { n: &n, e: &e }, rs256),
        (PublicKey::Es256(p256.public_key().as_ref()), signed(&p256)),
        (PublicKey::Es384(p384.public_key().as_ref()), signed(&p384)),
        (PublicKey::Ed25519(&public), ed.sign(b"m").to_vec()),
    ];
    for (key, signature) in &cases {
        assert!(super::verify(*key, b"m", signature), "{key:?}: its own");
        assert!(!super::verify(*key, b"M", signature), "{key:?}: a message");
        for at in [0, signature.len() / 2, signature.len() - 1] {
            let mut bad = signature.clone();
            bad[at] ^= 1;
            assert!(!super::verify(*key, b"m", &bad), "{key:?}: byte {at}");
        }
        for bad in [&signature[1..], &signature[..signature.len() - 1], &[]] {
            assert!(!super::verify(*key, b"m", bad), "{key:?}: cut");
        }
        let zeros = vec![0; signature.len()];
        assert!(!super::verify(*key, b"m", &zeros), "{key:?}: zeros");
        let longer = [&signature[..], &[0]].concat();
        assert!(!super::verify(*key, b"m", &longer), "{key:?}: longer");
        for (_, other) in cases.iter().filter(|(_, other)| other != signature) {
            assert!(!super::verify(*key, b"m", other), "{key:?}: another's");
        }
    }
    // A point that is not on the curve, one of another size, and none.
    let mut off = p256.public_key().as_ref().to_vec();
    off[64] ^= 1;
    for bad in [&off[..], p384.public_key().as_ref(), &off[..64], &[]] {
        assert!(
            !super::verify(PublicKey::Es256(bad), b"m", &cases[1].1),
            "a point of {} bytes",
            bad.len()
        );
    }
}

#[test]
fn equal_is_equal_in_length_and_bytes() {
    assert!(super::same(b"abc", b"abc"), "the same");
    assert!(super::same(b"", b""), "nothing");
    assert!(!super::same(b"abc", b"abd"), "the last byte");
    assert!(!super::same(b"abc", b"ab"), "shorter");
}
