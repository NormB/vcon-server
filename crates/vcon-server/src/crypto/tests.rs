// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The seam against published vectors and against AWS-LC called directly,
//! whatever library the build is on: the same bytes, and the same verdict on
//! keys and signatures that are changed, cut or of another kind.

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_ASN1, ECDSA_P256_SHA256_ASN1_SIGNING, ED25519, EcdsaKeyPair, Ed25519KeyPair,
    KeyPair, ML_DSA_44, ML_DSA_44_SIGNING, ML_DSA_65, ML_DSA_65_SIGNING, ML_DSA_87,
    ML_DSA_87_SIGNING, PqdsaKeyPair, UnparsedPublicKey,
};

use super::{NONCE_LEN, P256Key, Refused, Sha256, SignatureScheme, SigningKey, TAG_LEN};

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
    let key = SigningKey::from_seed(SignatureScheme::Ed25519, &seed);
    assert_eq!(
        key.public().to_vec(),
        hex("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c"),
        "the public key"
    );
    let signature = key.sign(&[0x72]);
    assert_eq!(
        signature,
        hex(concat!(
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da",
            "085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"
        )),
        "the signature"
    );
    assert!(
        super::verify(SignatureScheme::Ed25519, key.public(), &[0x72], &signature),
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

/// The public key AWS-LC makes from `seed`, and its signature of `message`.
fn by_aws_lc(scheme: SignatureScheme, seed: &[u8; 32], message: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let set = match scheme {
        SignatureScheme::Ed25519 => {
            let pair = Ed25519KeyPair::from_seed_unchecked(seed).expect("a key");
            let signature = pair.sign(message).as_ref().to_vec();
            return (pair.public_key().as_ref().to_vec(), signature);
        }
        SignatureScheme::MlDsa44 => &ML_DSA_44_SIGNING,
        SignatureScheme::MlDsa65 => &ML_DSA_65_SIGNING,
        SignatureScheme::MlDsa87 => &ML_DSA_87_SIGNING,
    };
    let pair = PqdsaKeyPair::from_seed(set, seed).expect("a key");
    let mut signature = vec![0; set.signature_len()];
    pair.sign(message, &mut signature).expect("signs");
    (pair.public_key().as_ref().to_vec(), signature)
}

/// The key of a seed is AWS-LC's, and each verifies what the other signed.
#[test]
fn a_seed_makes_the_key_aws_lc_makes_of_it() {
    for scheme in SignatureScheme::ALL {
        let key = SigningKey::from_seed(scheme, &[9; 32]);
        let (public, signature) = by_aws_lc(scheme, &[9; 32], b"m");
        assert_eq!(key.public(), public, "{scheme:?}: the public key");
        assert_eq!(public.len(), scheme.public_len(), "{scheme:?}: its length");
        assert!(
            super::verify(scheme, key.public(), b"m", &signature),
            "{scheme:?}: AWS-LC's signature"
        );
        let ours = key.sign(b"m");
        assert_eq!(ours.len(), scheme.signature_len(), "{scheme:?}: the length");
        let verified = match scheme {
            SignatureScheme::Ed25519 => {
                UnparsedPublicKey::new(&ED25519, &public).verify(b"m", &ours)
            }
            SignatureScheme::MlDsa44 => {
                UnparsedPublicKey::new(&ML_DSA_44, &public).verify(b"m", &ours)
            }
            SignatureScheme::MlDsa65 => {
                UnparsedPublicKey::new(&ML_DSA_65, &public).verify(b"m", &ours)
            }
            SignatureScheme::MlDsa87 => {
                UnparsedPublicKey::new(&ML_DSA_87, &public).verify(b"m", &ours)
            }
        };
        assert!(verified.is_ok(), "{scheme:?}: AWS-LC verifies ours");
    }
}

/// A changed message, signature or key, a cut one, one of another scheme
/// and none at all do not verify.
#[test]
fn each_scheme_takes_its_own_signature_alone() {
    let cases = SignatureScheme::ALL.map(|scheme| {
        let (public, signature) = by_aws_lc(scheme, &[7; 32], b"m");
        (scheme, public, signature)
    });
    for (scheme, public, signature) in &cases {
        let takes = |key: &[u8], message: &[u8], signature: &[u8]| {
            super::verify(*scheme, key, message, signature)
        };
        assert!(takes(public, b"m", signature), "{scheme:?}: its own");
        assert!(!takes(public, b"M", signature), "{scheme:?}: a message");
        for at in [0, signature.len() / 2, signature.len() - 1] {
            let mut bad = signature.clone();
            bad[at] ^= 1;
            assert!(!takes(public, b"m", &bad), "{scheme:?}: byte {at}");
        }
        for bad in [&signature[1..], &signature[..signature.len() - 1], &[]] {
            assert!(!takes(public, b"m", bad), "{scheme:?}: cut");
        }
        let zeros = vec![0; signature.len()];
        assert!(!takes(public, b"m", &zeros), "{scheme:?}: zeros");
        let longer = [&signature[..], &[0]].concat();
        assert!(!takes(public, b"m", &longer), "{scheme:?}: longer");
        let stranger = by_aws_lc(*scheme, &[8; 32], b"m").0;
        assert!(!takes(&stranger, b"m", signature), "{scheme:?}: a stranger");
        for key in [&public[1..], &[&public[..], &[0]].concat(), &[]] {
            assert!(
                !takes(key, b"m", signature),
                "{scheme:?}: a key of {} bytes",
                key.len()
            );
        }
        for (other, their_key, theirs) in cases.iter().filter(|case| case.0 != *scheme) {
            assert!(!takes(public, b"m", theirs), "{scheme:?}: {other:?}'s");
            assert!(!takes(their_key, b"m", theirs), "{scheme:?} as {other:?}");
        }
    }
}

#[test]
fn equal_is_equal_in_length_and_bytes() {
    assert!(super::same(b"abc", b"abc"), "the same");
    assert!(super::same(b"", b""), "nothing");
    assert!(!super::same(b"abc", b"abd"), "the last byte");
    assert!(!super::same(b"abc", b"ab"), "shorter");
}

/// What the seam gives for a key, against AWS-LC called directly.
mod sealed_backups {
    use std::num::NonZeroU32;

    use aws_lc_rs::agreement::{ECDH_P384, PrivateKey, UnparsedPublicKey, agree};
    use aws_lc_rs::encoding::{AsBigEndian, EcPrivateKeyBin};
    use aws_lc_rs::hmac;
    use aws_lc_rs::kem::{Ciphertext, DecapsulationKey, EncapsulationKey, ML_KEM_1024};

    use super::super::{
        KEM_LEN, KEM_PRIVATE_LEN, P384Key, Refused, Sha384, counter_kdf, kem_decapsulate,
        kem_encapsulate, kem_generate, one_step_kdf, pbkdf2_sha512,
    };
    use super::hex;

    #[test]
    fn sha384_in_parts_is_the_published_one() {
        let mut hash = Sha384::new();
        hash.update(b"ab");
        hash.update(b"");
        hash.update(b"c");
        assert_eq!(
            hash.finish().to_vec(),
            hex(concat!(
                "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed",
                "8086072ba1e7cc2358baeca134c825a7"
            )),
            "FIPS 180-4's abc"
        );
    }

    #[test]
    fn ml_kem_keys_and_ciphertexts_cross_to_aws_lc_and_back() {
        let mut ours = [0; KEM_PRIVATE_LEN];
        kem_generate(&mut ours);
        let theirs = DecapsulationKey::generate(&ML_KEM_1024).expect("a key");
        let theirs = theirs.key_bytes().expect("its bytes");
        let theirs: [u8; KEM_PRIVATE_LEN] = theirs.as_ref().try_into().expect("3168 bytes");
        for private in [ours, theirs] {
            let public: &[u8; KEM_LEN] = private[1536..].first_chunk().expect("the public key");
            // Sealed here, opened by both.
            let (mut made, mut found) = ([0; 32], [0; 32]);
            let sent = kem_encapsulate(public, &mut made).expect("encapsulates");
            kem_decapsulate(&private, &sent, &mut found).expect("decapsulates");
            assert_eq!(found, made, "opened here");
            let direct = DecapsulationKey::new(&ML_KEM_1024, &private).expect("a key");
            let by_aws_lc = direct.decapsulate(Ciphertext::from(&sent[..]));
            assert_eq!(by_aws_lc.expect("opens").as_ref(), made, "opened by AWS-LC");
            // Sealed by AWS-LC, opened here.
            let (sent, made) = EncapsulationKey::new(&ML_KEM_1024, public)
                .and_then(|key| key.encapsulate().map_err(|_| unreachable!("encapsulates")))
                .expect("a key");
            let sent: [u8; KEM_LEN] = sent.as_ref().try_into().expect("1568 bytes");
            kem_decapsulate(&private, &sent, &mut found).expect("decapsulates");
            assert_eq!(found, made.as_ref(), "AWS-LC's, opened here");
            // Changed: another secret, the same one by both, and no error.
            let mut changed = sent;
            changed[9] ^= 1;
            kem_decapsulate(&private, &changed, &mut found).expect("gives a secret");
            assert_ne!(found, made.as_ref(), "another secret");
            let direct = direct.decapsulate(Ciphertext::from(&changed[..]));
            assert_eq!(direct.expect("gives one").as_ref(), found, "FIPS 203's");
        }
    }

    #[test]
    fn p384_keys_and_secrets_are_those_of_aws_lc() {
        let ours = P384Key::generate();
        let mut scalar = [0; 48];
        ours.scalar(&mut scalar);
        let direct = PrivateKey::from_private_key(&ECDH_P384, &scalar).expect("the same key");
        let public = direct.compute_public_key().expect("its point");
        assert_eq!(&ours.public()[..], public.as_ref(), "one scalar, one point");
        let again = P384Key::from_scalar(&scalar).expect("a key");
        assert_eq!(again.public(), ours.public(), "read back");

        let theirs = PrivateKey::generate(&ECDH_P384).expect("a key");
        let point = theirs.compute_public_key().expect("its point");
        let point: [u8; 97] = point.as_ref().try_into().expect("97 bytes");
        let mut secret = [0; 48];
        ours.agree(&point, &mut secret).expect("agrees");
        let direct = agree(
            &theirs,
            UnparsedPublicKey::new(&ECDH_P384, &ours.public()[..]),
            (),
            |found| Ok(found.to_vec()),
        );
        assert_eq!(direct, Ok(secret.to_vec()), "the same secret on both sides");
        let theirs: EcPrivateKeyBin<'_> = theirs.as_be_bytes().expect("its scalar");
        let theirs = theirs.as_ref().try_into().expect("48 bytes");
        assert_eq!(
            P384Key::from_scalar(theirs).expect("a key").public(),
            &point,
            "AWS-LC's key, read here"
        );
    }

    /// A scalar is from 1 to one less than the group's order, and a point is
    /// uncompressed and on the curve, whatever the library would take.
    #[test]
    fn what_is_no_p384_key_is_refused() {
        let order = hex(concat!(
            "ffffffffffffffffffffffffffffffffffffffffffffffff",
            "c7634d81f4372ddf581a0db248b0a77aecec196accc52973"
        ));
        let order: [u8; 48] = order.try_into().expect("48 bytes");
        let mut last = order;
        last[47] -= 1;
        let mut one = [0; 48];
        one[47] = 1;
        for (scalar, good) in [
            (one, true),
            (last, true),
            ([0; 48], false),
            (order, false),
            ([0xff; 48], false),
        ] {
            assert_eq!(P384Key::from_scalar(&scalar).is_ok(), good, "{scalar:02x?}");
        }
        let (mine, other) = (P384Key::generate(), P384Key::generate());
        let mut secret = [0; 48];
        for first in [0, 2, 3, 6, 7] {
            let mut point = *other.public();
            point[0] = first;
            assert_eq!(mine.agree(&point, &mut secret), Err(Refused), "{first}");
        }
        let mut point = *other.public();
        point[96] ^= 1;
        assert_eq!(
            mine.agree(&point, &mut secret),
            Err(Refused),
            "off the curve"
        );
    }

    #[test]
    fn the_kdfs_are_one_hmac_as_their_standards_say() {
        let mac = |key: &[u8], parts: &[&[u8]]| {
            hmac::sign(&hmac::Key::new(hmac::HMAC_SHA384, key), &parts.concat())
                .as_ref()
                .to_vec()
        };
        for len in [1, 32, 48] {
            let mut out = vec![0; len];
            one_step_kdf(b"shared", b"info", &mut out);
            let want = mac(&[0; 128], &[&[0, 0, 0, 1], b"shared", b"info"]);
            assert_eq!(out, want[..len], "SP 800-56C, {len} bytes");
            counter_kdf(b"key", b"info", &mut out);
            let want = mac(b"key", &[&[0, 0, 0, 1], b"info"]);
            assert_eq!(out, want[..len], "SP 800-108, {len} bytes");
        }
    }

    #[test]
    fn pbkdf2_is_that_of_aws_lc() {
        use aws_lc_rs::pbkdf2::{PBKDF2_HMAC_SHA512, derive};
        use aws_lc_rs::rand::{SystemRandom, generate};
        let salt: [u8; 32] = generate(&SystemRandom::new()).expect("a salt").expose();
        for (passphrase, salt, rounds) in [
            (&b"correct horse"[..], &salt[..], 1000),
            (b"", &salt[..1], 1),
        ] {
            let rounds = NonZeroU32::new(rounds).expect("more than 0");
            let (mut ours, mut theirs) = ([0; 80], [0; 80]);
            pbkdf2_sha512(passphrase, salt, rounds, &mut ours);
            derive(PBKDF2_HMAC_SHA512, rounds, salt, passphrase, &mut theirs);
            assert_eq!(ours, theirs, "{rounds} rounds, over one block");
        }
    }
}
