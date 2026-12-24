// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! vcon::decrypt with the `aws-lc` feature's RSA-OAEP key and
//! A256CBC-HS512: it opens what vcon::write::encrypt made, for each
//! recipient, gzipped or not, in the General and the Flattened JSON
//! Serialization, and refuses a JWE for another key, a changed tag or
//! ciphertext, and an enc it does not decrypt.
#![cfg(any(feature = "aws-lc", feature = "openssl"))]

use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rsa::{KeySize, PrivateDecryptingKey};
use aws_lc_rs::signature::RsaKeyPair;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use std::collections::BTreeSet;

use vcon::decrypt::{
    ContentDecrypter, DecryptError, OpenError, RsaOaepKey, decrypt, open as open_vcon,
};
use vcon::read::{Limits, Rejection};
use vcon::rules::Allow;
use vcon::write::{
    A256CbcHs512, Chain, Compression, ContentEncrypter, Party, Rs256, RsaOaep, Vcon, encrypt, sign,
};

const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const LIMITS: Limits = Limits::new(1 << 24);

/// A signed vCon with one party, at reserved values.
fn signed() -> Vec<u8> {
    signed_as(ID)
}

/// A signed vCon with one party and the uuid `id`.
fn signed_as(id: &str) -> Vec<u8> {
    let key = RsaKeyPair::generate(KeySize::Rsa2048).expect("a new key");
    let pkcs8 = key.as_der().expect("PKCS #8 DER");
    let signer = Rs256::from_pkcs8(
        pkcs8.as_ref(),
        Chain::X5c(vec![vec![0x30, 0x03, 0x02, 0x01, 0x05]]),
    )
    .expect("a 2048-bit key");
    let mut v = Vcon::new(
        id.parse().expect("test uuid"),
        "2026-10-27T00:00:00Z".parse().expect("RFC 3339"),
    );
    v.add_party(Party::new().tel("+15555550100"));
    sign(
        &v,
        "2026-10-27T01:00:00Z".parse().expect("RFC 3339"),
        Compression::None,
        &[&signer],
    )
    .expect("signed")
}

/// A new recipient: its private key to decrypt with, and its public key to
/// encrypt for.
fn recipient() -> (RsaOaepKey, RsaOaep) {
    let private = PrivateDecryptingKey::generate(KeySize::Rsa2048).expect("a new key");
    let spki = private.public_key().as_der().expect("SPKI DER");
    let pkcs8 = private.as_der().expect("PKCS #8 DER");
    (
        RsaOaepKey::from_pkcs8(pkcs8.as_ref()).expect("a 2048-bit key"),
        RsaOaep::from_spki(spki.as_ref()).expect("a 2048-bit key"),
    )
}

/// Each `alg` a key takes unwraps what AWS-LC wrapped for it, and not what
/// was wrapped for the other, whichever library this build is on.
#[test]
fn each_oaep_hash_unwraps_its_own_alone() {
    use aws_lc_rs::rsa::{OAEP_SHA1_MGF1SHA1, OAEP_SHA256_MGF1SHA256, OaepPublicEncryptingKey};
    use vcon::decrypt::KeyDecrypter;
    let private = PrivateDecryptingKey::generate(KeySize::Rsa2048).expect("a new key");
    let public = OaepPublicEncryptingKey::new(private.public_key()).expect("a key for OAEP");
    let pkcs8 = private.as_der().expect("PKCS #8 DER");
    let key = RsaOaepKey::from_pkcs8(pkcs8.as_ref()).expect("a 2048-bit key");
    for (hash, own, other) in [
        (&OAEP_SHA1_MGF1SHA1, "RSA-OAEP", "RSA-OAEP-256"),
        (&OAEP_SHA256_MGF1SHA256, "RSA-OAEP-256", "RSA-OAEP"),
    ] {
        let mut wrapped = vec![0; public.ciphertext_size()];
        public
            .encrypt(hash, &[7; 64], &mut wrapped, None)
            .expect("wrapped");
        let cek = key.decrypt_key(own, &wrapped).expect("its own alg");
        assert_eq!(cek[..], [7; 64], "{own}");
        assert!(key.decrypt_key(other, &wrapped).is_err(), "{own}: {other}");
        let short = &wrapped[1..];
        assert!(key.decrypt_key(own, short).is_err(), "{own}: cut");
    }
}

/// A key is one DER item. Libraries differ on bytes after it, so a build
/// that took them would take a key that another refuses.
#[test]
fn a_key_with_bytes_after_it_is_refused() {
    let private = PrivateDecryptingKey::generate(KeySize::Rsa2048).expect("a new key");
    let pkcs8 = private.as_der().expect("PKCS #8 DER");
    let spki = private.public_key().as_der().expect("SPKI DER");
    let longer = |der: &[u8]| [der, &[0]].concat();
    assert!(
        RsaOaepKey::from_pkcs8(&longer(pkcs8.as_ref())).is_err(),
        "a private key"
    );
    assert!(
        RsaOaep::from_spki(&longer(spki.as_ref())).is_err(),
        "a public key"
    );
    let short = &spki.as_ref()[..spki.as_ref().len() - 1];
    assert!(RsaOaep::from_spki(short).is_err(), "a cut one");
}

fn open(jwe: &[u8], key: &RsaOaepKey) -> Result<Vec<u8>, DecryptError> {
    let content = A256CbcHs512::new();
    decrypt(jwe, key, &[&content as &dyn ContentDecrypter], &LIMITS).map(|p| p.to_vec())
}

fn json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).expect("JSON")
}

#[test]
fn each_recipient_opens_the_signed_vcon_gzipped_or_not() {
    let inner = signed();
    let (alice, to_alice) = recipient();
    let (bob, to_bob) = recipient();
    for compression in [Compression::None, Compression::Gzip] {
        let jwe = encrypt(
            &inner,
            compression,
            &A256CbcHs512::new(),
            &[&to_alice, &to_bob],
            LIMITS,
        )
        .expect("encrypted");
        for (name, key) in [("alice", &alice), ("bob", &bob)] {
            assert_eq!(
                open(&jwe, key).as_deref(),
                Ok(inner.as_slice()),
                "{name} opens the signed vCon, {compression:?}"
            );
        }
    }
}

#[test]
fn the_flattened_serialization_opens_too() {
    let inner = signed();
    let (alice, to_alice) = recipient();
    let jwe = encrypt(
        &inner,
        Compression::None,
        &A256CbcHs512::new(),
        &[&to_alice],
        LIMITS,
    )
    .expect("encrypted");
    let mut general = json(&jwe);
    let one = general["recipients"][0].clone();
    let object = general.as_object_mut().expect("an object");
    object.remove("recipients");
    object.insert("header".to_owned(), one["header"].clone());
    object.insert("encrypted_key".to_owned(), one["encrypted_key"].clone());
    let flattened = general.to_string().into_bytes();
    assert_eq!(
        open(&flattened, &alice).as_deref(),
        Ok(inner.as_slice()),
        "one recipient at the top level"
    );
}

#[test]
fn a_jwe_for_another_key_has_no_recipient_for_this_one() {
    let (_, to_alice) = recipient();
    let (eve, _) = recipient();
    let jwe = encrypt(
        &signed(),
        Compression::None,
        &A256CbcHs512::new(),
        &[&to_alice],
        LIMITS,
    )
    .expect("encrypted");
    assert_eq!(
        open(&jwe, &eve),
        Err(DecryptError::NoRecipient),
        "eve's key unwraps no content key"
    );
}

#[test]
fn a_changed_tag_ciphertext_or_aad_is_not_authentic() {
    let (alice, to_alice) = recipient();
    let jwe = json(
        &encrypt(
            &signed(),
            Compression::None,
            &A256CbcHs512::new(),
            &[&to_alice],
            LIMITS,
        )
        .expect("encrypted"),
    );
    let flip = |text: &Value| {
        let mut bytes = URL_SAFE_NO_PAD
            .decode(text.as_str().expect("text"))
            .expect("base64url");
        bytes[0] ^= 1;
        Value::from(URL_SAFE_NO_PAD.encode(bytes))
    };
    for member in ["tag", "ciphertext", "iv"] {
        let mut changed = jwe.clone();
        changed[member] = flip(&jwe[member]);
        assert_eq!(
            open(changed.to_string().as_bytes(), &alice),
            Err(DecryptError::NotAuthentic),
            "a changed {member}"
        );
    }
    let mut with_aad = jwe.clone();
    with_aad["aad"] = json!("eA");
    assert_eq!(
        open(with_aad.to_string().as_bytes(), &alice),
        Err(DecryptError::NotAuthentic),
        "an aad the tag did not cover"
    );
}

#[test]
fn an_enc_it_does_not_decrypt_is_refused() {
    let (alice, to_alice) = recipient();
    let mut jwe = json(
        &encrypt(
            &signed(),
            Compression::None,
            &A256CbcHs512::new(),
            &[&to_alice],
            LIMITS,
        )
        .expect("encrypted"),
    );
    jwe["unprotected"]["enc"] = json!("A256GCM");
    assert_eq!(
        open(jwe.to_string().as_bytes(), &alice),
        Err(DecryptError::UnsupportedEnc),
        "A256GCM is not among the decrypters given"
    );
}

#[test]
fn a_body_that_is_no_jwe_is_not_encrypted() {
    let (alice, _) = recipient();
    for body in [
        &b"not JSON"[..],
        br#"{"uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"}"#,
        br#"{"ciphertext": "AA", "iv": "AA", "tag": "AA", "recipients": []}"#,
        br#"{"ciphertext": "!", "iv": "AA", "tag": "AA", "recipients": [{}]}"#,
    ] {
        assert_eq!(
            open(body, &alice),
            Err(DecryptError::NotEncrypted),
            "{}",
            String::from_utf8_lossy(body)
        );
    }
}

#[test]
fn the_key_s_debug_shows_its_size_only() {
    let (alice, _) = recipient();
    assert_eq!(
        format!("{alice:?}"),
        "RsaOaepKey { modulus_bits: 2048 }",
        "nothing of the key"
    );
}

/// Seals `plaintext` in place of what encrypt gives it, as a writer that
/// encrypts something else than the signed vCon would.
struct Swap(Vec<u8>);

impl ContentEncrypter for Swap {
    fn enc(&self) -> &str {
        "A256CBC-HS512"
    }
    fn new_key(&self) -> Result<vcon::write::Zeroizing<Vec<u8>>, vcon::write::CryptoError> {
        A256CbcHs512::new().new_key()
    }
    fn seal(
        &self,
        cek: &[u8],
        _: &[u8],
        aad: &[u8],
    ) -> Result<vcon::write::Sealed, vcon::write::CryptoError> {
        A256CbcHs512::new().seal(cek, &self.0, aad)
    }
}

/// A JWE for `to` whose unprotected header names ID and whose plaintext
/// is `plaintext`.
fn sealed(plaintext: &[u8], to: &RsaOaep) -> Vec<u8> {
    encrypt(
        &signed(),
        Compression::None,
        &Swap(plaintext.to_vec()),
        &[to],
        LIMITS,
    )
    .expect("encrypted")
}

fn opened(jwe: &[u8], uuid: &str, key: &RsaOaepKey) -> Result<vcon::decrypt::Opened, OpenError> {
    let content = A256CbcHs512::new();
    open_vcon(
        jwe,
        uuid.parse().expect("a uuid"),
        key,
        &[&content as &dyn ContentDecrypter],
        &LIMITS,
        &BTreeSet::new(),
        Allow::default(),
    )
}

#[test]
fn open_reads_the_signed_vcon_inside() {
    let (alice, to_alice) = recipient();
    let inner = signed();
    let jwe = encrypt(
        &inner,
        Compression::Gzip,
        &A256CbcHs512::new(),
        &[&to_alice],
        LIMITS,
    )
    .expect("encrypted");
    let found = opened(&jwe, ID, &alice).expect("opened");
    assert_eq!(found.signed.as_slice(), inner.as_slice(), "the signed vCon");
    assert_eq!(
        (found.inspection.form, found.inspection.uuid.to_string()),
        (vcon::Form::Signed, ID.to_owned()),
        "read as a signed vCon with its uuid"
    );
}

#[test]
fn open_refuses_an_unsigned_vcon_inside_and_another_uuid() {
    let (alice, to_alice) = recipient();
    let unsigned = format!(
        r#"{{"vcon": "0.5.0", "uuid": "{ID}", "created_at": "2026-10-27T00:00:00Z", "parties": []}}"#
    );
    assert_eq!(
        opened(&sealed(unsigned.as_bytes(), &to_alice), ID, &alice).err(),
        Some(OpenError::Rejected(Rejection::BadJwe)),
        "core-05 6.3: signed, then encrypted"
    );
    let jwe = sealed(
        &signed_as("01a07da8-c2bb-83e5-b9a2-279e0d16bc47"),
        &to_alice,
    );
    assert_eq!(
        opened(&jwe, ID, &alice).err(),
        Some(OpenError::Rejected(Rejection::UuidMismatch)),
        "core-05 6.3.1: the header's uuid is the vCon's"
    );
    assert!(
        matches!(
            opened(&sealed(b"{}", &to_alice), ID, &alice).err(),
            Some(OpenError::Rejected(_))
        ),
        "a plaintext that is no vCon is refused as the reader refuses it"
    );
}
