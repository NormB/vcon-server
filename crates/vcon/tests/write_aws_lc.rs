// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The algorithms core-05 recommends, behind the `aws-lc` feature: RS256,
//! RSA-OAEP and A256CBC-HS512 (RFC 7518), checked against RFC 7515's
//! example and by opening what they make. scripts/jose_interop.py checks
//! the same output with jwcrypto, a JOSE library this crate does not use.
#![cfg(any(feature = "aws-lc", feature = "openssl"))]

use std::collections::BTreeSet;

use aws_lc_rs::cipher::{AES_256, DecryptionContext, PaddedBlockDecryptingKey, UnboundCipherKey};
use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::hmac;
use aws_lc_rs::iv::FixedLength;
use aws_lc_rs::rsa::{
    KeySize, OAEP_SHA1_MGF1SHA1, OAEP_SHA256_MGF1SHA256, OaepPrivateDecryptingKey,
    PrivateDecryptingKey,
};
use aws_lc_rs::signature::{KeyPair, RSA_PKCS1_2048_8192_SHA256, RsaKeyPair, UnparsedPublicKey};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use vcon::Form;
use vcon::read::{Limits, inspect};
use vcon::write::{
    A256CbcHs512, Chain, Compression, ContentEncrypter, Date, KeyEncrypter, Party, Rs256, RsaOaep,
    Signer, Vcon, encrypt, sign,
};

const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const LIMITS: Limits = Limits::new(1 << 24);
/// A five-byte DER value standing in for a certificate.
const CERT: [u8; 5] = [0x30, 0x03, 0x02, 0x01, 0x05];

/// RFC 7515 A.2's RSA key, its JWK written as PKCS #8 DER.
const RFC_7515_A2_KEY: &str = concat!(
    "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCh+BYK4uPJtGXOjS1lYmM2K5J9vinh8CR3/BYl",
    "zJChNuOL2TSXxbbqY913EeZ8dCn5VrD7io8ImtxLaYk8wTM/U+3QGbh3hCUv7JFP5IV3aVlL6kKA0ywPVb9ilE8T",
    "A5a8bpvfbr3SvaNnjuygxmj3AbONv/s4yDQs4v5tJ/reSlpIdJed1LnPmt7Ex1sFhSwsD174pcF1A5L5ROjtZMEQ",
    "xrZHYJqkeDrrnGya11UxMFBji4NmXG9veoKjlnAqH2QbgtPr8jkiGUkftoaHLFcW9Qr4NY2ai50Xw0Byj3+H2JoY",
    "2PyrZ62EWQwuz3WTOTY8BwNNb2BvniHgVFbK5emhAgMBAAECggEAEq5xpGnNCivDflJsRQBXHx1hdR1k6Ulwe2JZ",
    "D50LpXyWPEAeP88vLNO97IjlA7/GQ5sLKMgvfTeXZx9SE+7YwVol2NXOoAJe46sui395IW/GO+pWJ1O0BkTGoVEn",
    "2bKVRUCgu+GjBVaYLU6f3l9kJfFNS3E0QbVdxzubSu3Mkqzjkn439X0M/V51gfpRLI9JYanrC4D4qAdGcopV/0ZH",
    "HzQlBjudU2QvXt4ehNYTCBr6XCLQUShb1juUO1ZdiYoFaFQT5Tw8bGUl/x/jTj3ccPDVZFD9pIuhLhBOneufuBiB",
    "4cS98l2SR/RQyGWSeWjnczT0QU91p1DhOVRuOopznQKBgQDgHMQQ60imZV1URk0KpLttoLhyt3SmqdEf/kgHePDd",
    "tzEafpAu+cS191R2JiuoF2yzWXnwFDcqGigp5BNr0AHQfD8/Lk8l1Mk09jxxCfui5nYooNyac8YFjm3vItzVCVDn",
    "Ed3BbVWG8qf6deqElMGAg+C2V0L4oNXnP7LZcPAZRwKBgQC5A8R+CZW2MvRTLLHzwZkUXV866cff7tx6kqa0finG",
    "G0KgeqlaZPxgCZnFp7AeAcCMtiynVlJ7vMVgePsLq6XtON4tB5kP9jAPrq3rbAOal78eUH5OcED6eNuCV8ixEu1e",
    "WcPNCS/l1OW1EnXUEoEHKl54Xrrz2uNwkgMTP1FZ1wKBgAcCn1dwJKufzBWQxWQp1vsM5fggqPN1qGb5y0MAk3g7",
    "/Ls5bkUp5u9SN0Ai3Ya6hNnvWJMb7sXQX6U/zyO2M/hTip7tUeh7CXgwo59dkpN75gJLVds29+DAncu3KXU4f2Fa",
    "+7bLNrur53k8KwPOq2bbuTG69QtV7Jr5MR0AHWKNAoGBAIf/evpitUf+4JYbLpvNXWcY052Mpz22aR84mY3nh3F2",
    "LF2mjMJDpTg7FmuyPcVw6EcGyoAe9fa65iNqCq+jdw6PVNGo2hxfjSiZ8IIzHdsPXI89//pMjZcQK9r+CCoRjaZj",
    "OYiIDktVWZzmevJuv6WywUqd57LE3Zar3dLSIkx1AoGAIYd7DHOhrWvxkwPQsRM2tOgrjbcrfvtQJipd+DlcxyVu",
    "uM9sQLdgjVk2oy26F0EmpScGLq2MowX7fhd/QJQ3ydy5cY7YIBi87w93IKLEdfnbJtoOPLUW0ITrJReOgo1cq9Sb",
    "sxYawBgfp/gh6A5603k2+ZQwVK0JKSHuLFkuQ3U=",
);
/// RFC 7515 A.2's JWS Signing Input.
const RFC_7515_A2_INPUT: &str = concat!(
    "eyJhbGciOiJSUzI1NiJ9",
    ".",
    "eyJpc3MiOiJqb2UiLA0KICJleHAiOjEzMDA4MTkzODAsDQogImh0dHA6Ly9leGFt",
    "cGxlLmNvbS9pc19yb290Ijp0cnVlfQ",
);
/// RFC 7515 A.2's signature of that input.
const RFC_7515_A2_SIGNATURE: &str = concat!(
    "cC4hiUPoj9Eetdgtv3hF80EGrhuB__dzERat0XF9g2VtQgr9PJbu3XOiZj5RZmh7",
    "AAuHIm4Bh-0Qc_lF5YKt_O8W2Fp5jujGbds9uJdbF9CUAr7t1dnZcAcQjbKBYNX4",
    "BAynRFdiuB--f_nZLgrnbyTyWzO75vRK5h6xBArLIARNPvkSjtQBMHlb1L07Qe7K",
    "0GarZRmB_eSN9383LcOLn6_dO--xi12jzDwusC-eOkHWEsqtFZESc6BfI7noOPqv",
    "hJ1phCnvWh6IeYI2w9QOYEUipUTI8np6LbgGY9Fs98rqVt5AXLIhWkWywlVmtVrB",
    "p0igcN_IoypGlUPQGe77Rw",
);
/// A 1024-bit RSA private key, PKCS #8 DER: too small for RS256.
const SMALL_PKCS8: &str = concat!(
    "MIICdgIBADANBgkqhkiG9w0BAQEFAASCAmAwggJcAgEAAoGBALriZL148ueK9MFN24edycFXpWJ0eIjfr6d8n/Gj",
    "dS/Z47+snpShW5ixJxXOzVzFC46xaBULK5d+jvJiU2bWkcmyy8oW2PpdUN71Vr6sMP8O/IJ6pvUjZfMsipBkWIpt",
    "QPKi98sS8rJqHG1VSFvmhNCtkM2RmDTcnXlMTjU/9SsHAgMBAAECgYBdMJdbg/xcSYZS/igCMERzDOmDduDEIAbP",
    "Ve3L6N5+xgAzjDhnlS6/rVb4IO922yswNHbaR3+tQ4a0hyNfnI+FUNm/ptENItZOcn2YFyzeid1KrFxbLPuXNnOQ",
    "OGH93r7bWNt+P4aqq5jJixqTbpjLb0OBhG08+p4LMcfDemWKAQJBAPZqZEzfaMibMZlU2HZ2dvGgbuG44+w6QdDc",
    "8fyQmQMV+Q6IEMKikmjrlgvrS1Yyzw+SfuD8zxwwLI4iHCd4RWECQQDCJzzMqgL65QtbCSYIEThJAmzjAvB9/toj",
    "oYjBANwJ/2dwiV26n2IaGw4HN1mQKXGq6U6wvfq3INyRZ2dZ9+FnAkBMyR50LfHzARlVlHDXiVbLOJkU0Y6EoCq+",
    "MPtfHpfvtDsl4hSG8i35b+AT2sBhHfgT/Cx5Y44OVJyttcdcLUhBAkAO+nf2Uidos8LsgwgsFygAee9slA15qu+p",
    "UAz81tQi8VFJnU9d1m37FZs/c0W1mXzrcpRfjkiJWD+r+A5BIp6BAkEApeo3zX2QRYDZJ1/Qi7PMcmdFhUE9np8d",
    "N02ZT/gcXvzYU2oZhnblFIMvRhyf9lYk7C8b7etI95WoSVPMRQGbWg==",
);
/// The public half of that key, SubjectPublicKeyInfo DER.
const SMALL_SPKI: &str = concat!(
    "MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQC64mS9ePLnivTBTduHncnBV6VidHiI36+nfJ/xo3Uv2eO/rJ6U",
    "oVuYsScVzs1cxQuOsWgVCyuXfo7yYlNm1pHJssvKFtj6XVDe9Va+rDD/DvyCeqb1I2XzLIqQZFiKbUDyovfLEvKy",
    "ahxtVUhb5oTQrZDNkZg03J15TE41P/UrBwIDAQAB",
);

fn std64(text: &str) -> Vec<u8> {
    STANDARD.decode(text).expect("standard base64")
}

fn unb64(text: &Value) -> Vec<u8> {
    URL_SAFE_NO_PAD
        .decode(text.as_str().expect("a base64url string"))
        .expect("base64url without padding")
}

fn date(text: &str) -> Date {
    text.parse().expect("a test date is RFC 3339")
}

fn json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).expect("the output is JSON")
}

/// A vCon with one party, at reserved values.
fn vcon() -> Vcon {
    let mut v = Vcon::new(ID.parse().expect("test uuid"), date("2026-10-27T00:00:00Z"));
    v.add_party(Party::new().tel("+15555550100").mailto("alice@example.com"));
    v
}

/// A new 2048-bit signing key, and the signer for it.
fn new_signer() -> (RsaKeyPair, Rs256) {
    let key = RsaKeyPair::generate(KeySize::Rsa2048).expect("a new key");
    let pkcs8 = key.as_der().expect("PKCS #8 DER");
    let signer =
        Rs256::from_pkcs8(pkcs8.as_ref(), Chain::X5c(vec![CERT.to_vec()])).expect("a 2048-bit key");
    (key, signer)
}

/// A new 2048-bit recipient key, and the key encrypter for it.
fn new_recipient() -> (OaepPrivateDecryptingKey, RsaOaep) {
    let private = PrivateDecryptingKey::generate(KeySize::Rsa2048).expect("a new key");
    let spki = private.public_key().as_der().expect("SPKI DER");
    let recipient = RsaOaep::from_spki(spki.as_ref()).expect("a 2048-bit key");
    (
        OaepPrivateDecryptingKey::new(private).expect("an OAEP key"),
        recipient,
    )
}

/// The content key `wrapped` holds, opened with `private`.
fn unwrap(private: &OaepPrivateDecryptingKey, wrapped: &[u8]) -> Vec<u8> {
    let mut out = vec![0; private.min_output_size()];
    private
        .decrypt(&OAEP_SHA1_MGF1SHA1, wrapped, &mut out, None)
        .expect("RSA-OAEP with SHA-1 opens it")
        .to_vec()
}

/// The decryption of RFC 7518, section 5.2.2: checks the tag over `aad`,
/// then decrypts.
fn open(cek: &[u8], aad: &[u8], iv: &[u8], ciphertext: &[u8], tag: &[u8]) -> Vec<u8> {
    assert_eq!(cek.len(), 64, "a 64-byte content key");
    let (mac_key, enc_key) = cek.split_at(32);
    let al = (u64::try_from(aad.len()).expect("a length") * 8).to_be_bytes();
    let input = [aad, iv, ciphertext, &al[..]].concat();
    let mac = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA512, mac_key), &input);
    assert_eq!(
        &mac.as_ref()[..32],
        tag,
        "the tag is HMAC-SHA-512's first half"
    );
    let key = UnboundCipherKey::new(&AES_256, enc_key).expect("an AES-256 key");
    let iv: [u8; 16] = iv.try_into().expect("a 16-byte IV");
    let mut in_out = ciphertext.to_vec();
    PaddedBlockDecryptingKey::cbc_pkcs7(key)
        .expect("CBC")
        .decrypt(&mut in_out, DecryptionContext::Iv128(FixedLength::from(iv)))
        .expect("the PKCS #7 padding is right")
        .to_vec()
}

#[test]
fn rs256_signs_rfc_7515_a2_as_the_rfc_does() {
    let signer = Rs256::from_pkcs8(
        &std64(RFC_7515_A2_KEY),
        Chain::X5u("https://example.com/chain.pem".to_owned()),
    )
    .expect("RFC 7515's 2048-bit key");
    assert_eq!(signer.alg(), "RS256", "the JWS alg");
    let signature = signer.sign(RFC_7515_A2_INPUT.as_bytes()).expect("signed");
    assert_eq!(
        URL_SAFE_NO_PAD.encode(signature),
        RFC_7515_A2_SIGNATURE,
        "RFC 7515 A.2's signature, byte for byte"
    );
}

#[test]
fn a_vcon_signed_with_rs256_verifies_under_the_signers_public_key() {
    let (key, signer) = new_signer();
    let at = date("2026-10-27T01:00:00Z");
    let signed = sign(&vcon(), at, Compression::None, &[&signer]).expect("signed");
    let jws = json(&signed);
    let entry = &jws["signatures"][0];
    assert_eq!(
        json(&unb64(&entry["protected"])),
        json!({"alg": "RS256", "cty": "application/vcon"}),
        "the protected header names RS256, so the signature covers it"
    );
    assert!(
        entry["header"].get("alg").is_none(),
        "alg is not also in the unprotected header"
    );
    let input = format!(
        "{}.{}",
        entry["protected"].as_str().expect("protected"),
        jws["payload"].as_str().expect("payload")
    );
    let public = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key.public_key().as_ref());
    assert_eq!(
        public.verify(input.as_bytes(), &unb64(&entry["signature"])),
        Ok(()),
        "the signature is the key's over protected.payload"
    );
    let found = inspect(&signed, None, &LIMITS, &BTreeSet::new()).expect("a vCon");
    assert_eq!(
        (found.form, found.uuid.to_string()),
        (Form::Signed, ID.to_owned()),
        "read back as a signed vCon with its uuid"
    );
}

#[test]
fn a_signed_vcon_encrypted_with_rsa_oaep_and_a256cbc_hs512_opens_to_it() {
    let (_, signer) = new_signer();
    let signed = sign(
        &vcon(),
        date("2026-10-27T01:00:00Z"),
        Compression::None,
        &[&signer],
    )
    .expect("signed");
    let (alice, to_alice) = new_recipient();
    let (bob, to_bob) = new_recipient();
    let content = A256CbcHs512::new();
    let bytes = encrypt(
        &signed,
        Compression::None,
        &content,
        &[&to_alice, &to_bob],
        LIMITS,
    )
    .expect("encrypted");
    let jwe = json(&bytes);
    assert_eq!(
        jwe["unprotected"]["enc"],
        json!("A256CBC-HS512"),
        "the JWE enc"
    );
    let (iv, ciphertext, tag) = (
        unb64(&jwe["iv"]),
        unb64(&jwe["ciphertext"]),
        unb64(&jwe["tag"]),
    );
    assert_eq!(
        (iv.len(), tag.len()),
        (16, 32),
        "a 128-bit IV and a 256-bit tag"
    );
    for (i, private) in [alice, bob].iter().enumerate() {
        let recipient = &jwe["recipients"][i];
        assert_eq!(
            recipient["header"]["alg"],
            json!("RSA-OAEP"),
            "recipient {i}'s alg"
        );
        let wrapped = unb64(&recipient["encrypted_key"]);
        assert_eq!(wrapped.len(), 256, "recipient {i}: one 2048-bit RSA block");
        let cek = unwrap(private, &wrapped);
        assert_eq!(
            open(&cek, b"", &iv, &ciphertext, &tag),
            signed,
            "recipient {i} opens the signed vCon"
        );
    }
    let found = inspect(&bytes, None, &LIMITS, &BTreeSet::new()).expect("a vCon");
    assert_eq!(
        (found.form, found.uuid.to_string()),
        (Form::Encrypted, ID.to_owned()),
        "read back as an encrypted vCon with its uuid"
    );
}

#[test]
fn rsa_oaep_wraps_with_sha_1_as_rfc_7518_says() {
    let (private, recipient) = new_recipient();
    assert_eq!(recipient.alg(), "RSA-OAEP", "the JWE alg");
    let cek = [0x42; 64];
    let wrapped = recipient.encrypt_key(&cek).expect("wrapped");
    assert_eq!(
        unwrap(&private, &wrapped),
        cek,
        "SHA-1 and MGF1 with SHA-1 open it"
    );
    let mut out = vec![0; private.min_output_size()];
    assert!(
        private
            .decrypt(&OAEP_SHA256_MGF1SHA256, &wrapped, &mut out, None)
            .is_err(),
        "RSA-OAEP-256's parameters do not"
    );
    assert_ne!(
        recipient.encrypt_key(&cek).expect("wrapped"),
        wrapped,
        "each wrap draws a new seed"
    );
}

#[test]
fn each_vcon_gets_a_new_content_key_and_iv() {
    let content = A256CbcHs512::new();
    let (first, second) = (
        content.new_key().expect("a key"),
        content.new_key().expect("a key"),
    );
    assert_eq!((first.len(), second.len()), (64, 64), "64-byte keys");
    assert_ne!(first, second, "a new key each time");
    let a = content.seal(&first, b"same", b"").expect("sealed");
    let b = content.seal(&first, b"same", b"").expect("sealed");
    assert_ne!(a, b, "a new IV, so a new ciphertext, under the same key");
}

#[test]
fn rsa_keys_under_2048_bits_are_refused() {
    let chain = Chain::X5u("https://example.com/chain.pem".to_owned());
    let signer = Rs256::from_pkcs8(&std64(SMALL_PKCS8), chain).map(|_| ());
    assert!(
        signer.is_err_and(|e| e
            .to_string()
            .starts_with("RS256: the private key is refused")),
        "RFC 7518 3.3: a 1024-bit signing key"
    );
    let recipient = RsaOaep::from_spki(&std64(SMALL_SPKI)).map(|_| ());
    assert!(
        recipient.is_err_and(|e| e
            .to_string()
            .starts_with("RSA-OAEP: the public key is refused")),
        "RFC 7518 4.3: a 1024-bit recipient key"
    );
}

/// RSA keys at the largest size taken, 8192 bits, and one bit outside the
/// sizes taken, 2048 to 8192 bits: PKCS #8 and SubjectPublicKeyInfo DER,
/// made with OpenSSL (the 8193-bit modulus from a 4097-bit and a 4096-bit
/// prime, since `openssl genpkey` rounds that size down). Read from files,
/// since making an 8192-bit key took 85 s in a test.
const RSA_2047_PKCS8: &[u8] = include_bytes!("fixtures/rsa/rsa-2047.pk8");
const RSA_2047_SPKI: &[u8] = include_bytes!("fixtures/rsa/rsa-2047.spki");
const RSA_8192_PKCS8: &[u8] = include_bytes!("fixtures/rsa/rsa-8192.pk8");
const RSA_8192_SPKI: &[u8] = include_bytes!("fixtures/rsa/rsa-8192.spki");
const RSA_8193_PKCS8: &[u8] = include_bytes!("fixtures/rsa/rsa-8193.pk8");
const RSA_8193_SPKI: &[u8] = include_bytes!("fixtures/rsa/rsa-8193.spki");

#[test]
fn rsa_keys_one_bit_outside_2048_to_8192_are_refused() {
    for (bits, pkcs8, spki) in [
        (2047, RSA_2047_PKCS8, RSA_2047_SPKI),
        (8193, RSA_8193_PKCS8, RSA_8193_SPKI),
    ] {
        let chain = Chain::X5u("https://example.com/chain.pem".to_owned());
        let signer = Rs256::from_pkcs8(pkcs8, chain).map(|_| ());
        assert!(
            signer.is_err_and(|e| e
                .to_string()
                .starts_with("RS256: the private key is refused")),
            "a {bits}-bit signing key"
        );
        let recipient = RsaOaep::from_spki(spki).map(|_| ());
        assert!(
            recipient.is_err_and(|e| e
                .to_string()
                .starts_with("RSA-OAEP: the public key is refused")),
            "a {bits}-bit recipient key"
        );
    }
}

#[test]
fn rsa_keys_of_8192_bits_sign_and_wrap() {
    let signer = Rs256::from_pkcs8(RSA_8192_PKCS8, Chain::X5c(vec![CERT.to_vec()]))
        .expect("an 8192-bit signing key is taken");
    let signature = signer.sign(b"input").expect("a signature");
    let signing = RsaKeyPair::from_pkcs8(RSA_8192_PKCS8).expect("the fixture");
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, signing.public_key().as_ref())
        .verify(b"input", &signature)
        .expect("it verifies");
    let recipient = RsaOaep::from_spki(RSA_8192_SPKI).expect("an 8192-bit recipient key is taken");
    let wrapped = recipient.encrypt_key(&[7; 64]).expect("a wrapped key");
    let private = PrivateDecryptingKey::from_pkcs8(RSA_8192_PKCS8).expect("the fixture");
    let private = OaepPrivateDecryptingKey::new(private).expect("an OAEP key");
    assert_eq!(unwrap(&private, &wrapped), vec![7; 64], "it unwraps");
}

#[test]
fn a_content_key_of_another_length_is_refused() {
    let refused = A256CbcHs512::new()
        .seal(&[0; 32], b"plaintext", b"")
        .expect_err("a 32-byte key");
    assert_eq!(
        refused.to_string(),
        "A256CBC-HS512: the content key is not 64 bytes",
        "names the algorithm and the fault"
    );
}
