// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `jwk` on keys made here, in each form a PEM file holds one: the JWK is
//! that of the key, and the server verifies with it what the key signed.

use std::path::PathBuf;

use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED_SIGNING,
    ECDSA_P521_SHA512_FIXED_SIGNING, EcdsaKeyPair, EcdsaSigningAlgorithm, Ed25519KeyPair, KeyPair,
};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rustls::pki_types::alg_id;
use serde_json::{Map, Value, json};

use super::{Members, Request, print, public_key, thumbprint};
use crate::commands::cert::{self, Algorithm};
use crate::signature::TrustedKeys;
use crate::tls::der_tlv;

fn pem(label: &str, der: &[u8]) -> String {
    let text = base64::engine::general_purpose::STANDARD.encode(der);
    format!("-----BEGIN {label}-----\n{text}\n-----END {label}-----\n")
}

/// What the command prints for one file that holds `text`.
fn printed(text: &str, kid: Option<&str>) -> Result<Value, String> {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("key.pem");
    std::fs::write(&file, text).expect("written");
    let mut out = Vec::new();
    print(
        &Request {
            files: vec![file],
            kid: kid.map(str::to_owned),
        },
        &mut out,
    )?;
    let set: Value = serde_json::from_slice(&out).expect("one JSON line");
    let keys = set["keys"].as_array().expect("a JWK Set");
    assert_eq!(keys.len(), 1, "one key for one file");
    Ok(keys[0].clone())
}

fn refusal(text: &str) -> String {
    printed(text, None).expect_err("refused")
}

fn ec(algorithm: &'static EcdsaSigningAlgorithm) -> (Vec<u8>, Vec<u8>) {
    let private = EcdsaKeyPair::generate_pkcs8(algorithm, &aws_lc_rs::rand::SystemRandom::new())
        .expect("a key");
    let pair = EcdsaKeyPair::from_pkcs8(algorithm, private.as_ref()).expect("reads");
    (
        private.as_ref().to_vec(),
        pair.public_key().as_ref().to_vec(),
    )
}

/// RFC 7638, section 3.1, and RFC 8037, appendix A.3.
#[test]
fn the_thumbprints_are_those_of_the_rfcs() {
    let rsa: Members = [
        ("kty", "RSA".to_owned()),
        ("e", "AQAB".to_owned()),
        (
            "n",
            "0vx7agoebGcQSuuPiLJXZptN9nndrQmbXEps2aiAFbWhM78LhWx4cbbfAAtVT86zwu1RK7aPFFxuhDR1L6tSoc_\
             BJECPebWKRXjBZCiFV4n3oknjhMstn64tZ_2W-5JsGY4Hc5n9yBXArwl93lqt7_RN5w6Cf0h4QyQ5v-65YGjQR0_\
             FDW2QvzqY368QQMicAtaSqzs8KJZgnYb9c7d0zgdAZHzu6qMQvRL5hajrn1n91CbOpbISD08qNLyrdkt-bFTWhAI\
             4vMQFh6WeZu0fM4lFd2NcRwr3XPksINHaQ-G_xBniIqbw0Ls1jF44-csFCur-kEgU8awapJzKnqDKgw"
                .to_owned(),
        ),
    ]
    .into();
    assert_eq!(
        thumbprint(&rsa),
        "NzbLsXh8uDCcd-6MNwXF4W_7noWXFZAfHkxZsRGC9Xs",
        "RFC 7638"
    );
    let ed25519: Members = [
        ("kty", "OKP".to_owned()),
        ("crv", "Ed25519".to_owned()),
        (
            "x",
            "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo".to_owned(),
        ),
    ]
    .into();
    assert_eq!(
        thumbprint(&ed25519),
        "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k",
        "RFC 8037"
    );
}

#[test]
fn an_ec_private_key_gives_the_public_key_on_its_curve() {
    for (algorithm, crv, alg) in [
        (&ECDSA_P256_SHA256_FIXED_SIGNING, "P-256", "ES256"),
        (&ECDSA_P384_SHA384_FIXED_SIGNING, "P-384", "ES384"),
    ] {
        let (private, public) = ec(algorithm);
        let key = printed(&pem("PRIVATE KEY", &private), None).expect("a JWK");
        let (x, y) = public[1..].split_at(public.len() / 2);
        assert_eq!(
            (&key["kty"], &key["crv"], &key["alg"]),
            (&json!("EC"), &json!(crv), &json!(alg)),
            "{crv}: {key}"
        );
        assert_eq!(key["x"], URL_SAFE_NO_PAD.encode(x), "{crv}: x");
        assert_eq!(key["y"], URL_SAFE_NO_PAD.encode(y), "{crv}: y");
        assert_eq!(
            key.as_object().expect("a JWK").len(),
            6,
            "nothing private: {key}"
        );
    }
}

#[test]
fn an_ed25519_key_gives_its_x() {
    let private =
        Ed25519KeyPair::generate_pkcs8(&aws_lc_rs::rand::SystemRandom::new()).expect("a key");
    let pair = Ed25519KeyPair::from_pkcs8(private.as_ref()).expect("reads");
    let key = printed(&pem("PRIVATE KEY", private.as_ref()), None).expect("a JWK");
    assert_eq!(key["alg"], "EdDSA", "{key}");
    assert_eq!(
        key["x"],
        URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()),
        "its x"
    );
}

#[test]
fn an_rsa_key_gives_its_numbers_without_a_leading_zero() {
    use aws_lc_rs::encoding::AsDer as _;
    use aws_lc_rs::rsa::KeySize;
    use aws_lc_rs::signature::RsaKeyPair;
    let pair = RsaKeyPair::generate(KeySize::Rsa2048).expect("a key");
    let private: aws_lc_rs::encoding::Pkcs8V1Der<'_> = pair.as_der().expect("PKCS #8");
    let public = pair.public_key();
    let key = printed(&pem("PRIVATE KEY", private.as_ref()), None).expect("a JWK");
    assert_eq!(
        (&key["kty"], &key["alg"]),
        (&json!("RSA"), &json!("RS256")),
        "{key}"
    );
    let n = URL_SAFE_NO_PAD.encode(public.modulus().big_endian_without_leading_zero());
    assert_eq!(key["n"], n, "the modulus");
    assert_eq!(key["e"], "AQAB", "the exponent");
}

/// The three files an ML-DSA signer has give one JWK, and the server
/// verifies with it.
#[test]
fn an_ml_dsa_certificate_and_its_keys_give_one_jwk_that_verifies() {
    let dir = tempfile::tempdir().expect("temp dir");
    cert::create(
        &cert::Request {
            names: vec!["signer.example.com".to_owned()],
            dir: dir.path().to_owned(),
            days: 1,
            algorithm: Algorithm::MlDsa65,
        },
        time::OffsetDateTime::now_utc(),
        &mut Vec::new(),
    )
    .expect("made");
    let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).expect("reads");
    let from_certificate = printed(&read(cert::CERTIFICATE), None).expect("a JWK");
    let from_private = printed(&read(cert::KEY), None).expect("a JWK");
    assert_eq!(from_certificate, from_private, "one key");
    let spki = public_key(read(cert::CERTIFICATE).as_bytes()).expect("its key");
    let whole = {
        // A certificate's key is followed by the rest of the certificate.
        let (_, contents, after) = der_tlv(&spki).expect("DER");
        assert!(!contents.is_empty(), "a key");
        &spki[..spki.len() - after.len()]
    };
    let from_public = printed(&pem("PUBLIC KEY", whole), None).expect("a JWK");
    assert_eq!(from_public, from_certificate, "as PUBLIC KEY too");
    assert_eq!(
        (&from_public["kty"], &from_public["alg"]),
        (&json!("AKP"), &json!("ML-DSA-65")),
        "RFC 9964"
    );
}

/// The JWK of a key that signs a vCon verifies that vCon.
#[test]
fn the_server_verifies_with_the_jwk_what_the_key_signed() {
    let chain = vcon::write::Chain::X5u("https://example.com/chain.pem".to_owned());
    let signer = vcon::write::MlDsa::from_seed("ML-DSA-44", &[7; 32], chain).expect("a key");
    // SubjectPublicKeyInfo: the algorithm, then the key in a BIT STRING.
    let tlv = |tag: u8, contents: &[u8]| {
        let len = u16::try_from(contents.len()).expect("short").to_be_bytes();
        [&[tag, 0x82], &len[..], contents].concat()
    };
    let algorithm = tlv(0x30, alg_id::ML_DSA_44.as_ref());
    let bits = tlv(0x03, &[&[0], signer.public_key()].concat());
    let spki = tlv(0x30, &[algorithm, bits].concat());
    let key = printed(&pem("PUBLIC KEY", &spki), Some("signer-1")).expect("a JWK");
    assert_eq!(key["kid"], "signer-1", "the kid that was named");
    let v = vcon::write::Vcon::new(
        "01a07da8-c2bb-83e5-b9a2-279e0d16bc46"
            .parse()
            .expect("a uuid"),
        "2026-01-01T00:00:00Z".parse().expect("a date"),
    );
    let signed = vcon::write::sign(
        &v,
        "2026-01-02T00:00:00Z".parse().expect("a date"),
        vcon::write::Compression::None,
        &[&signer],
    )
    .expect("signed");
    let jws: Map<String, Value> = serde_json::from_slice(&signed).expect("a JWS");
    let keys = TrustedKeys::from_jwks(&json!({ "keys": [key] }).to_string()).expect("a key set");
    assert!(keys.verify(&jws).is_ok(), "the signature verifies");
}

/// Two keys, such as a chain or both pairs of `cert create`: the file does
/// not say which one signs, and trusting an authority's would be wrong.
#[test]
fn a_file_with_two_is_refused() {
    let (first, _) = ec(&ECDSA_P256_SHA256_FIXED_SIGNING);
    let (second, _) = ec(&ECDSA_P256_SHA256_FIXED_SIGNING);
    let both = pem("PRIVATE KEY", &first) + &pem("PRIVATE KEY", &second);
    let why = refusal(&both);
    assert!(why.contains("holds 2 keys and certificates"), "{why}");
}

#[test]
fn what_is_no_key_the_server_can_use_is_refused_with_the_reason() {
    let (p521, _) = ec(&ECDSA_P521_SHA512_FIXED_SIGNING);
    for (text, words) in [
        (String::new(), "holds no public key"),
        (
            pem("ENCRYPTED PRIVATE KEY", b"x"),
            "holds an encrypted private key",
        ),
        (pem("CERTIFICATE", b"x"), "cannot be read as X.509"),
        (pem("PUBLIC KEY", b"x"), "not a SubjectPublicKeyInfo"),
        (pem("PRIVATE KEY", b"x"), "private key that cannot be read"),
        (pem("PRIVATE KEY", &p521), "checks no signature with"),
    ] {
        let why = refusal(&text);
        assert!(why.contains(words), "{words:?}: {why}");
        assert!(why.contains("key.pem: "), "it names the file: {why}");
    }
}

/// Two files make one set; a `kid` names one key only.
#[test]
fn each_file_is_a_key_of_the_set() {
    let dir = tempfile::tempdir().expect("temp dir");
    let files: Vec<PathBuf> = ["a.pem", "b.pem"]
        .into_iter()
        .map(|name| {
            let file = dir.path().join(name);
            let (private, _) = ec(&ECDSA_P256_SHA256_FIXED_SIGNING);
            std::fs::write(&file, pem("PRIVATE KEY", &private)).expect("written");
            file
        })
        .collect();
    let request = Request { files, kid: None };
    let mut out = Vec::new();
    print(&request, &mut out).expect("printed");
    let text = String::from_utf8(out).expect("UTF-8");
    assert_eq!(
        TrustedKeys::from_jwks(&text).expect("a key set").len(),
        2,
        "{text}"
    );
    let named = Request {
        kid: Some("k".to_owned()),
        ..request
    };
    let mut out = Vec::new();
    let why = print(&named, &mut out).expect_err("one name for two keys");
    assert_eq!(why, "--kid names one key: give one file", "says why");
    assert!(out.is_empty(), "and prints nothing");
}
