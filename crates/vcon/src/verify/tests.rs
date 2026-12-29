// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The keys and the signatures are made by AWS-LC here whichever library the
//! crate verifies with, so a build on OpenSSL reads what AWS-LC wrote.

use super::{
    Algorithm, Failure, KeyError, MAX_KEYS_TRIED, P_25519, SMALL_ORDER, TrustedKeys, claimed,
};
use crate::crypto;
use crate::read::MAX_SIGNATURES;
use crate::write::{Chain, MlDsa};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::KeySize;
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED_SIGNING, EcdsaKeyPair, Ed25519KeyPair,
    KeyPair, ML_DSA_44, ML_DSA_44_SIGNING, ML_DSA_65, ML_DSA_65_SIGNING, ML_DSA_87,
    ML_DSA_87_SIGNING, PqdsaKeyPair, RSA_PKCS1_SHA256, RsaKeyPair, UnparsedPublicKey,
};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Map, Value, json};

mod rfc9964;

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

type SignFn = Box<dyn Fn(&[u8]) -> Vec<u8>>;

/// A signer of one algorithm: its JWK, and a function that signs.
struct Signer {
    alg: &'static str,
    jwk: Value,
    sign: SignFn,
}

fn ec(alg: &'static str, kid: &str) -> Signer {
    let (signing, curve, half) = match alg {
        "ES256" => (&ECDSA_P256_SHA256_FIXED_SIGNING, "P-256", 32),
        _ => (&ECDSA_P384_SHA384_FIXED_SIGNING, "P-384", 48),
    };
    let pair = EcdsaKeyPair::generate(signing).expect("generate");
    let point = pair.public_key().as_ref().to_vec();
    assert_eq!(point.len(), 1 + 2 * half, "an uncompressed point");
    let jwk = json!({"kty": "EC", "crv": curve, "kid": kid,
        "x": b64(&point[1..=half]), "y": b64(&point[1 + half..])});
    let rng = SystemRandom::new();
    Signer {
        alg,
        jwk,
        sign: Box::new(move |m| pair.sign(&rng, m).expect("sign").as_ref().to_vec()),
    }
}

fn eddsa(kid: &str) -> Signer {
    let pair = Ed25519KeyPair::generate().expect("generate");
    let jwk = json!({"kty": "OKP", "crv": "Ed25519", "kid": kid,
        "x": b64(pair.public_key().as_ref())});
    Signer {
        alg: "EdDSA",
        jwk,
        sign: Box::new(move |m| pair.sign(m).as_ref().to_vec()),
    }
}

fn rs256(kid: &str) -> Signer {
    let pair = RsaKeyPair::generate(KeySize::Rsa2048).expect("generate");
    let public = pair.public_key();
    let jwk = json!({"kty": "RSA", "kid": kid,
        "n": b64(public.modulus().big_endian_without_leading_zero()),
        "e": b64(public.exponent().big_endian_without_leading_zero())});
    let rng = SystemRandom::new();
    Signer {
        alg: "RS256",
        jwk,
        sign: Box::new(move |m| {
            let mut proof = vec![0; pair.public_modulus_len()];
            pair.sign(&RSA_PKCS1_SHA256, &rng, m, &mut proof)
                .expect("sign");
            proof
        }),
    }
}

/// A key of ML-DSA, `alg` one of its three names.
fn ml_dsa(alg: &'static str, kid: &str) -> Signer {
    let set = match alg {
        "ML-DSA-44" => &ML_DSA_44_SIGNING,
        "ML-DSA-65" => &ML_DSA_65_SIGNING,
        _ => &ML_DSA_87_SIGNING,
    };
    let pair = PqdsaKeyPair::generate(set).expect("generate");
    let jwk = json!({"kty": "AKP", "alg": alg, "kid": kid, "pub": b64(pair.public_key().as_ref())});
    Signer {
        alg,
        jwk,
        sign: Box::new(move |m| {
            let mut proof = vec![0; set.signature_len()];
            pair.sign(m, &mut proof).expect("sign");
            proof
        }),
    }
}

/// One signer of each algorithm, all of `kid`.
fn one_of_each(kid: &str) -> Vec<Signer> {
    let mut all = vec![rs256(kid), ec("ES256", kid), ec("ES384", kid), eddsa(kid)];
    all.extend(["ML-DSA-44", "ML-DSA-65", "ML-DSA-87"].map(|alg| ml_dsa(alg, kid)));
    let names: Vec<_> = all.iter().map(|signer| signer.alg).collect();
    let known: Vec<_> = Algorithm::ALL.iter().map(|alg| alg.name()).collect();
    assert_eq!(names, known, "every algorithm has a signer here");
    all
}

/// Which key made a signature that verified, where a test asks no more.
trait By {
    fn by(&self, jws: &Map<String, Value>) -> Result<String, Failure>;
}

impl By for TrustedKeys {
    fn by(&self, jws: &Map<String, Value>) -> Result<String, Failure> {
        self.verify(jws).map(|verified| verified.kid().to_owned())
    }
}

fn keys_of(signers: &[&Signer]) -> TrustedKeys {
    let set = json!({"keys": signers.iter().map(|s| s.jwk.clone()).collect::<Vec<_>>()});
    TrustedKeys::from_jwks(&set.to_string()).expect("a key set")
}

/// The Header Object of a test signature: where its certificates are.
fn chain() -> Value {
    json!({"x5u": "https://example.com/chain.pem"})
}

/// One signature of `payload` (JSON text) by `signer`, with the
/// protected header `header` and the Header Object [`chain`].
fn signature(signer: &Signer, header: &Value, payload: &str) -> Value {
    split(signer, Some(header), &chain(), payload)
}

/// One signature of `payload` by `signer` with the protected header
/// `protected`, or no `protected` member for none, and the Header
/// Object `header`.
fn split(signer: &Signer, protected: Option<&Value>, header: &Value, payload: &str) -> Value {
    let encoded = protected.map(|p| b64(p.to_string().as_bytes()));
    let input = format!(
        "{}.{}",
        encoded.as_deref().unwrap_or_default(),
        b64(payload.as_bytes())
    );
    let mut made = json!({"header": header, "signature": b64(&(signer.sign)(input.as_bytes()))});
    if let Some(encoded) = encoded {
        made["protected"] = json!(encoded);
    }
    made
}

fn jws(payload: &str, signatures: Vec<Value>) -> Map<String, Value> {
    let Value::Object(object) =
        json!({"payload": b64(payload.as_bytes()), "signatures": signatures})
    else {
        unreachable!("an object")
    };
    object
}

const VCON: &str = r#"{"vcon": "0.4.0", "uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2026-01-01T00:00:00Z"}"#;

fn signed_by(signer: &Signer, kid: &str) -> Map<String, Value> {
    jws(
        VCON,
        vec![signature(
            signer,
            &json!({"alg": signer.alg, "kid": kid}),
            VCON,
        )],
    )
}

#[test]
fn each_algorithm_verifies_its_own_signature_and_returns_the_kid() {
    for signer in one_of_each("k1") {
        let verified = keys_of(&[&signer])
            .verify(&signed_by(&signer, "k1"))
            .expect(signer.alg);
        assert_eq!(
            (
                verified.index(),
                verified.kid(),
                verified.algorithm().name()
            ),
            (0, "k1", signer.alg),
            "the first signature, its key and its algorithm"
        );
    }
}

#[test]
fn a_changed_payload_does_not_verify() {
    let signer = ec("ES256", "k1");
    let mut object = signed_by(&signer, "k1");
    object.insert("payload".to_owned(), json!(b64(br#"{"uuid":"x"}"#)));
    assert_eq!(
        keys_of(&[&signer]).by(&object),
        Err(Failure::Mismatch),
        "the signature covers the payload it was made over"
    );
}

#[test]
fn a_signature_by_another_key_with_the_same_kid_does_not_verify() {
    let (trusted, other) = (ec("ES256", "k1"), ec("ES256", "k1"));
    assert_eq!(
        keys_of(&[&trusted]).by(&signed_by(&other, "k1")),
        Err(Failure::Mismatch),
        "the kid matches, the key does not"
    );
}

#[test]
fn an_unknown_kid_is_an_unknown_key() {
    let signer = ec("ES256", "k1");
    assert_eq!(
        keys_of(&[&signer]).by(&signed_by(&signer, "k2")),
        Err(Failure::UnknownKey),
        "k2 is no key's kid"
    );
}

#[test]
fn a_key_is_used_only_with_its_own_algorithm() {
    let (ed, es) = (eddsa("k1"), ec("ES256", "k1"));
    let object = jws(
        VCON,
        vec![signature(&es, &json!({"alg": "EdDSA", "kid": "k1"}), VCON)],
    );
    assert_eq!(
        keys_of(&[&ed]).by(&object),
        Err(Failure::Mismatch),
        "EdDSA named, EC signed"
    );
    let object = jws(
        VCON,
        vec![signature(&ed, &json!({"alg": "ES256", "kid": "k1"}), VCON)],
    );
    assert_eq!(
        keys_of(&[&ed]).by(&object),
        Err(Failure::UnknownKey),
        "no ES256 key"
    );
}

#[test]
fn none_and_other_algorithms_never_verify() {
    let signer = ec("ES256", "k1");
    for alg in ["none", "None", "HS256", "RS384", "PS256", ""] {
        let object = jws(
            VCON,
            vec![signature(&signer, &json!({"alg": alg, "kid": "k1"}), VCON)],
        );
        assert_eq!(
            keys_of(&[&signer]).by(&object),
            Err(Failure::UnsupportedAlg),
            "{alg:?} in the protected header"
        );
        let object = jws(
            VCON,
            vec![split(
                &signer,
                None,
                &json!({"alg": alg, "kid": "k1", "x5u": "https://example.com/c.pem"}),
                VCON,
            )],
        );
        assert_eq!(
            keys_of(&[&signer]).by(&object),
            Err(Failure::UnsupportedAlg),
            "{alg:?} in the header"
        );
    }
}

/// core-05 6.2.2: "The alg parameter MUST be present in either the JWS
/// Protected Header or the Header Object."
#[test]
fn alg_and_kid_are_read_from_either_header() {
    for signer in [rs256("k1"), ec("ES256", "k1"), eddsa("k1")] {
        let trusted = keys_of(&[&signer]);
        let alg = signer.alg;
        for (case, protected, header) in [
            (
                "alg protected, kid in the header",
                json!({"alg": alg, "cty": "application/vcon"}),
                json!({"kid": "k1", "x5u": "https://example.com/c.pem"}),
            ),
            (
                "alg in the header, as core-04 wrote it",
                json!({"cty": "application/vcon"}),
                json!({"alg": alg, "kid": "k1", "x5u": "https://example.com/c.pem"}),
            ),
            (
                "alg in the header and no kid",
                json!({"cty": "application/vcon"}),
                json!({"alg": alg, "x5u": "https://example.com/c.pem"}),
            ),
        ] {
            let object = jws(VCON, vec![split(&signer, Some(&protected), &header, VCON)]);
            assert_eq!(trusted.by(&object), Ok("k1".to_owned()), "{alg}: {case}");
            let kid = if header.get("kid").is_some() {
                "k1"
            } else {
                ""
            };
            let claimed = claimed(&object, 0).expect("headers that can be read");
            assert_eq!(
                (claimed.kid(), claimed.alg()),
                (kid, alg),
                "{alg}: {case}: what either header claims"
            );
        }
    }
}

/// core-05 6.2.1: "The protected parameter MUST be present when the JWS
/// Protected Header is not empty and MUST be absent otherwise". RFC
/// 7515, section 5.1: the signing input then starts with ".".
#[test]
fn a_signature_without_protected_is_verified_over_dot_payload() {
    for signer in [rs256("k1"), ec("ES256", "k1")] {
        let header = json!({"alg": signer.alg, "kid": "k1", "x5u": "https://example.com/c.pem"});
        let object = jws(VCON, vec![split(&signer, None, &header, VCON)]);
        assert!(
            object["signatures"][0].get("protected").is_none(),
            "the signature has no protected member"
        );
        assert_eq!(
            keys_of(&[&signer]).by(&object),
            Ok("k1".to_owned()),
            "{}: every parameter in the header",
            signer.alg
        );
        let mut other = object.clone();
        other.insert("payload".to_owned(), json!(b64(br#"{"uuid":"x"}"#)));
        assert_eq!(
            keys_of(&[&signer]).by(&other),
            Err(Failure::Mismatch),
            "{}: the signature still covers the payload",
            signer.alg
        );
        // core-04 5.2.1 asked for the member in every signature, so a
        // 0.4.0 vCon writes an empty protected header as empty text.
        let mut empty = object.clone();
        empty["signatures"][0]["protected"] = json!("");
        assert_eq!(
            keys_of(&[&signer]).by(&empty),
            Ok("k1".to_owned()),
            "{}: an empty protected member is an empty protected header",
            signer.alg
        );
    }
}

/// core-05 6.2.2: "a header parameter MUST NOT be present in both the
/// JWS Protected Header and the Header Object."
#[test]
fn a_name_in_both_headers_is_malformed() {
    let signer = ec("ES256", "k1");
    let trusted = keys_of(&[&signer]);
    for (case, protected, header) in [
        (
            "alg, the same value",
            json!({"alg": "ES256"}),
            json!({"alg": "ES256"}),
        ),
        (
            "alg, another value",
            json!({"alg": "ES256"}),
            json!({"alg": "none"}),
        ),
        (
            "kid",
            json!({"alg": "ES256", "kid": "k1"}),
            json!({"kid": "k1"}),
        ),
        (
            "a name this module does not read",
            json!({"alg": "ES256", "uuid": "u"}),
            json!({"uuid": "u"}),
        ),
    ] {
        let object = jws(VCON, vec![split(&signer, Some(&protected), &header, VCON)]);
        assert_eq!(trusted.by(&object), Err(Failure::Malformed), "{case}");
        assert_eq!(
            claimed(&object, 0),
            None,
            "{case}: no signer is claimed from headers that cannot be read"
        );
    }
}

/// core-05 6.2.1: "The Signature Object MUST contain a header and
/// signature parameter", and an empty protected header "MUST be absent".
#[test]
fn a_signature_object_that_core_05_does_not_allow_is_malformed() {
    let signer = ec("ES256", "k1");
    let trusted = keys_of(&[&signer]);
    let good = signature(&signer, &json!({"alg": "ES256", "kid": "k1"}), VCON);
    assert_eq!(
        trusted.by(&jws(VCON, vec![good.clone()])),
        Ok("k1".to_owned()),
        "the signature verifies before it is changed"
    );
    let without = |member: &str| {
        let mut made = good.clone();
        made.as_object_mut().expect("an object").remove(member);
        made
    };
    let with = |member: &str, value: Value| {
        let mut made = good.clone();
        made[member] = value;
        made
    };
    // A signature of ".payload" under an empty protected header, which
    // would verify if `protected` were taken as written.
    let empty = |protected: &str| {
        let input = format!("{protected}.{}", b64(VCON.as_bytes()));
        json!({"protected": protected, "header": {"alg": "ES256", "kid": "k1"},
            "signature": b64(&(signer.sign)(input.as_bytes()))})
    };
    for (case, changed) in [
        ("no header", without("header")),
        ("a header that is not an object", with("header", json!("x"))),
        ("no signature", without("signature")),
        ("a signature that is not text", with("signature", json!(7))),
        ("a protected that is not text", with("protected", json!({}))),
        (
            "a protected that is not base64url",
            with("protected", json!("!!")),
        ),
        (
            "a protected that is not JSON",
            with("protected", json!(b64(b"alg"))),
        ),
        (
            "a protected that is an array",
            with("protected", json!(b64(b"[]"))),
        ),
        ("a protected that is an empty object", empty(&b64(b"{}"))),
        ("not an object", json!("signature")),
    ] {
        assert_eq!(
            trusted.by(&jws(VCON, vec![changed])),
            Err(Failure::Malformed),
            "{case}"
        );
    }
}

/// An `alg` in the header is not covered by the signature. Changing it
/// selects other keys and nothing more: each key verifies with its own
/// algorithm only.
#[test]
fn an_unprotected_alg_cannot_move_a_key_to_another_algorithm() {
    let (rsa, es, ed) = (rs256("k1"), ec("ES256", "k1"), eddsa("k1"));
    let trusted = keys_of(&[&rsa, &es, &ed]);
    for (signer, claims) in [
        (&es, ["RS256", "EdDSA"]),
        (&rsa, ["ES256", "EdDSA"]),
        (&ed, ["RS256", "ES256"]),
    ] {
        let header =
            |alg: &str| json!({"alg": alg, "kid": "k1", "x5u": "https://example.com/c.pem"});
        let made = split(signer, None, &header(signer.alg), VCON);
        assert_eq!(
            trusted.by(&jws(VCON, vec![made.clone()])),
            Ok("k1".to_owned()),
            "{}: as signed",
            signer.alg
        );
        for claim in claims {
            let mut changed = made.clone();
            changed["header"] = header(claim);
            assert_eq!(
                trusted.by(&jws(VCON, vec![changed])),
                Err(Failure::Mismatch),
                "{} signed, {claim} claimed",
                signer.alg
            );
        }
    }
}

#[test]
fn rs256_needs_a_trusted_rsa_key() {
    let (rsa, es) = (rs256("k1"), ec("ES256", "k1"));
    let object = signed_by(&rsa, "k1");
    assert_eq!(
        keys_of(&[&es]).by(&object),
        Err(Failure::UnknownKey),
        "no RSA key is trusted"
    );
    assert_eq!(
        keys_of(&[&rs256("k1")]).by(&object),
        Err(Failure::Mismatch),
        "another RSA key with the same kid"
    );
    let mut changed = object.clone();
    changed.insert("payload".to_owned(), json!(b64(br#"{"uuid":"x"}"#)));
    assert_eq!(
        keys_of(&[&rsa]).by(&changed),
        Err(Failure::Mismatch),
        "a changed payload"
    );
}

#[test]
fn an_rsa_key_must_be_of_2048_to_8192_bits_and_well_formed() {
    let good = rs256("k1").jwk;
    let with = |jwk: Value| TrustedKeys::from_jwks(&json!({"keys": [jwk]}).to_string());
    assert_eq!(with(good.clone()).map(|k| k.len()), Ok(1), "a 2048-bit key");
    let mut named = good.clone();
    named["alg"] = json!("RS256");
    assert!(with(named).is_ok(), "a key that names RS256");
    // An odd number of exactly `bits` bits.
    let odd = |bits: usize| {
        let mut n = vec![0xff; bits.div_ceil(8)];
        n[0] = 0xff >> ((8 - bits % 8) % 8);
        b64(&n)
    };
    let n = |text: String| {
        let mut jwk = good.clone();
        jwk["n"] = json!(text);
        jwk
    };
    let e = |bytes: &[u8]| {
        let mut jwk = good.clone();
        jwk["e"] = json!(b64(bytes));
        jwk
    };
    let mut other_alg = good.clone();
    other_alg["alg"] = json!("ES256");
    let mut no_e = good.clone();
    no_e.as_object_mut().expect("an object").remove("e");
    let padded = [
        vec![0],
        URL_SAFE_NO_PAD
            .decode(good["n"].as_str().expect("n"))
            .expect("base64url"),
    ]
    .concat();
    for (case, jwk, why) in [
        (
            "1024 bits",
            n(odd(1024)),
            "has an `n` of 1024 bits, not 2048 to 8192",
        ),
        (
            "2047 bits",
            n(odd(2047)),
            "has an `n` of 2047 bits, not 2048 to 8192",
        ),
        (
            "8193 bits",
            n(odd(8193)),
            "has an `n` of 8193 bits, not 2048 to 8192",
        ),
        (
            "a leading zero octet",
            n(b64(&padded)),
            "has an `n` that is empty or starts with a zero octet",
        ),
        (
            "an empty n",
            n(String::new()),
            "has an `n` that is empty or starts with a zero octet",
        ),
        (
            "an n that is not base64url",
            n("!!".to_owned()),
            "has no base64url `n`",
        ),
        (
            "an even n",
            n(b64(&[0xfe; 256])),
            "has an `n` or an `e` that no RSA key has",
        ),
        (
            "an even e",
            e(&[4]),
            "has an `n` or an `e` that no RSA key has",
        ),
        (
            "e of 1",
            e(&[1]),
            "has an `n` or an `e` that no RSA key has",
        ),
        (
            "e of 34 bits",
            e(&[2, 0, 0, 0, 1]),
            "has an `e` of more than 33 bits",
        ),
        (
            "e of six octets",
            e(&[1, 0, 0, 0, 0, 1]),
            "has an `e` of more than 33 bits",
        ),
        (
            "e with a zero octet",
            e(&[0, 1, 0, 1]),
            "has an `e` that is empty or starts with a zero octet",
        ),
        ("no e", no_e, "has no base64url `e`"),
        (
            "alg of another key type",
            other_alg,
            "names an `alg` that its key type or curve does not use",
        ),
    ] {
        assert_eq!(
            with(jwk).map(|k| k.len()),
            Err(KeyError(format!("key 1: {why}"))),
            "{case}"
        );
    }
    for bits in [2048, 8192] {
        assert!(with(n(odd(bits))).is_ok(), "{bits} bits is allowed");
    }
    assert!(
        with(e(&[1, 0xff, 0xff, 0xff, 0xff])).is_ok(),
        "e of 33 bits is allowed"
    );
}

/// Under a key of small order a signature of zeros is good for some
/// message or for every one, and libraries differ on whether to take the
/// key. Every such key is refused, with either sign bit, and so is one
/// whose coordinate is not below the prime.
#[test]
fn an_ed25519_key_of_small_order_is_no_trusted_key() {
    let with = |x: &[u8]| {
        let jwk = json!({"kty": "OKP", "crv": "Ed25519", "x": b64(x)});
        TrustedKeys::from_jwks(&json!({"keys": [jwk]}).to_string()).map(|k| k.len())
    };
    let refused = Err(KeyError(
        "key 1: has an `x` of small order, or not in its one form, that no Ed25519 key has"
            .to_owned(),
    ));
    for mut y in SMALL_ORDER {
        assert_eq!(with(&y), refused, "{y:02x?}");
        y[31] |= 0x80;
        assert_eq!(with(&y), refused, "{y:02x?}, the other sign");
    }
    let mut below = [0xff; 32];
    below[0] = 0xec;
    below[31] = 0x7f;
    assert_eq!(with(&below), refused, "one less than the prime, of order 2");
    assert_eq!(with(&P_25519), refused, "the prime itself: 0 again");
    let mut above = P_25519;
    above[0] = 0xff;
    assert_eq!(with(&above), refused, "the prime and 18");
    assert_eq!(with(&[0xff; 32]), refused, "all ones");
    let real = Ed25519KeyPair::generate().expect("generate");
    assert_eq!(with(real.public_key().as_ref()), Ok(1), "a real key");
}

#[test]
fn a_header_without_kid_is_tried_against_every_key_of_its_algorithm() {
    let (first, second) = (ec("ES256", "a"), ec("ES256", "b"));
    let object = jws(
        VCON,
        vec![signature(&second, &json!({"alg": "ES256"}), VCON)],
    );
    assert_eq!(
        keys_of(&[&first, &second]).by(&object),
        Ok("b".to_owned()),
        "the key that signed"
    );
}

/// Each `crit` with why it stops the JWS or the JWE that carries it
/// (RFC 7515, 4.1.11). `ext` is a parameter of the protected header, `far`
/// one of the header that nothing protects.
#[test]
fn a_signature_with_a_crit_does_not_verify() {
    let signer = ec("ES256", "k1");
    let keys = keys_of(&[&signer]);
    let with = |crit: Option<Value>, header: Value| {
        let mut protected = json!({"alg": "ES256", "kid": "k1", "ext": 1, "b64": true});
        if let Some(crit) = crit {
            protected["crit"] = crit;
        }
        jws(VCON, vec![split(&signer, Some(&protected), &header, VCON)])
    };
    assert_eq!(
        keys.by(&with(None, json!({"far": 1}))),
        Ok("k1".to_owned()),
        "an extension that is not critical is passed over"
    );
    for crit in [json!(["ext"]), json!(["b64"]), json!(["ext", "far"])] {
        assert_eq!(
            keys.by(&with(Some(crit.clone()), json!({"far": 1}))),
            Err(Failure::UnknownCrit),
            "{crit}"
        );
    }
    for crit in [
        json!([]),
        json!(null),
        json!("ext"),
        json!({"ext": 1}),
        json!([1]),
        json!(["ext", 1]),
        json!(["alg"]),
        json!(["ext", "kid"]),
        json!(["crit"]),
        json!(["ext", "ext"]),
        json!(["absent"]),
    ] {
        assert_eq!(
            keys.by(&with(Some(crit.clone()), json!({"far": 1}))),
            Err(Failure::MalformedCrit),
            "{crit}"
        );
    }
    assert_eq!(
        keys.by(&with(None, json!({"far": 1, "crit": ["far"]}))),
        Err(Failure::MalformedCrit),
        "in the header, which the signature does not cover"
    );
}

/// One signature that cannot be used takes nothing from a good one, before
/// it or after it.
#[test]
fn an_unknown_algorithm_or_extension_beside_a_good_signature_refuses_nothing() {
    let (trusted, other) = (ec("ES256", "k1"), ec("ES256", "k9"));
    let good = signature(&trusted, &json!({"alg": "ES256", "kid": "k1"}), VCON);
    for protected in [
        json!({"alg": "XYZ512", "kid": "k9"}),
        json!({"alg": "ES256", "kid": "k9", "ext": 1, "crit": ["ext"]}),
        json!({"alg": "ES256", "kid": "k9", "crit": []}),
    ] {
        let unusable = signature(&other, &protected, VCON);
        for signatures in [
            vec![unusable.clone(), good.clone()],
            vec![good.clone(), unusable.clone()],
        ] {
            assert_eq!(
                keys_of(&[&trusted]).by(&jws(VCON, signatures)),
                Ok("k1".to_owned()),
                "beside {protected}"
            );
        }
    }
}

#[test]
fn one_good_signature_among_bad_ones_is_enough() {
    let (trusted, stranger) = (ec("ES256", "k1"), ec("ES256", "k9"));
    let object = jws(
        VCON,
        vec![
            signature(&stranger, &json!({"alg": "ES256", "kid": "k9"}), VCON),
            signature(&trusted, &json!({"alg": "ES256", "kid": "k1"}), VCON),
        ],
    );
    assert_eq!(
        keys_of(&[&trusted]).by(&object),
        Ok("k1".to_owned()),
        "the second signature is the trusted one"
    );
}

#[test]
fn a_jws_with_too_many_signatures_is_refused_before_any_is_verified() {
    let (trusted, stranger) = (ec("ES256", "k1"), ec("ES256", "k9"));
    let good = signature(&trusted, &json!({"alg": "ES256", "kid": "k1"}), VCON);
    let bad = signature(&stranger, &json!({"alg": "ES256", "kid": "k9"}), VCON);
    let keys = keys_of(&[&trusted]);
    let mut all = vec![bad; MAX_SIGNATURES - 1];
    all.push(good.clone());
    assert_eq!(
        keys.by(&jws(VCON, all.clone())),
        Ok("k1".to_owned()),
        "the last of as many as allowed is checked"
    );
    all.insert(0, good);
    assert_eq!(
        keys.by(&jws(VCON, all)),
        Err(Failure::TooManySignatures(MAX_SIGNATURES + 1)),
        "one more is refused, though the first is good"
    );
}

/// `count` trusted ES256 keys, each of its own `kid`.
fn many(count: usize) -> Vec<Signer> {
    (0..count).map(|n| ec("ES256", &format!("k{n}"))).collect()
}

/// A signature by `signer` that names no `kid`, with `header` as its Header
/// Object.
fn nameless(signer: &Signer, header: &Value) -> Value {
    split(signer, Some(&json!({"alg": signer.alg})), header, VCON)
}

/// The public key of `signer` as a certificate holds it, among other bytes.
fn certificate(signer: &Signer) -> Value {
    longer_certificate(signer, 0)
}

/// [`certificate`], with `more` bytes after the key.
fn longer_certificate(signer: &Signer, more: usize) -> Value {
    let mut der = vec![0x30, 0x82, 1, 1];
    der.push(4);
    for half in ["x", "y"] {
        let text = signer.jwk[half].as_str().expect("a coordinate");
        der.extend(URL_SAFE_NO_PAD.decode(text).expect("base64url"));
    }
    der.extend([0xa3, 2, 5, 0]);
    der.resize(der.len() + more, 0);
    json!({"x5c": [STANDARD.encode(der)]})
}

#[test]
fn a_signature_without_a_kid_is_tried_on_a_bounded_number_of_keys() {
    let signers = many(MAX_KEYS_TRIED + 2);
    let keys = keys_of(&signers.iter().collect::<Vec<_>>());
    let by = |n: usize, header: &Value| keys.by(&jws(VCON, vec![nameless(&signers[n], header)]));
    assert_eq!(
        by(MAX_KEYS_TRIED, &chain()),
        Ok(format!("k{MAX_KEYS_TRIED}")),
        "the last key that is tried"
    );
    let last = MAX_KEYS_TRIED + 1;
    assert_eq!(
        by(last, &chain()),
        Err(Failure::KeysUntried),
        "the one after it is not"
    );
    assert_eq!(
        by(last, &certificate(&signers[last])),
        Ok(format!("k{last}")),
        "its certificate says which to try first"
    );
    assert_eq!(
        by(last, &longer_certificate(&signers[last], 7_000)),
        Ok(format!("k{last}")),
        "also one as long as those of ML-DSA"
    );
    assert_eq!(
        by(last, &longer_certificate(&signers[last], 13_000)),
        Err(Failure::KeysUntried),
        "one longer than any real one is not searched"
    );
    assert_eq!(
        by(last, &certificate(&signers[0])),
        Err(Failure::KeysUntried),
        "a certificate of another key proves nothing"
    );
    let named = signature(
        &signers[last],
        &json!({"alg": "ES256", "kid": format!("k{last}")}),
        VCON,
    );
    assert_eq!(
        keys.by(&jws(VCON, vec![named])),
        Ok(format!("k{last}")),
        "a kid names it"
    );
}

#[test]
fn the_keys_tried_are_counted_over_all_signatures_of_a_vcon() {
    let signers = many(MAX_KEYS_TRIED / 2 + 1);
    let keys = keys_of(&signers.iter().collect::<Vec<_>>());
    let stranger = nameless(&ec("ES256", "k9"), &chain());
    let with = |strangers: usize, by: usize| {
        let mut all = vec![stranger.clone(); strangers];
        all.push(nameless(&signers[by], &chain()));
        keys.by(&jws(VCON, all))
    };
    assert_eq!(
        with(1, MAX_KEYS_TRIED / 2),
        Ok(format!("k{}", MAX_KEYS_TRIED / 2)),
        "two signatures may try every key"
    );
    assert_eq!(
        with(2, 1),
        Err(Failure::KeysUntried),
        "a third has the first key alone"
    );
    assert_eq!(with(2, 0), Ok("k0".to_owned()), "which is still tried");
}

/// Every name of the list is a parameter of the protected header, so only
/// its length is wrong.
#[test]
fn a_long_crit_list_is_refused_without_comparing_every_pair() {
    let signer = ec("ES256", "k1");
    let keys = keys_of(&[&signer]);
    for (count, why) in [
        (16, Failure::UnknownCrit),
        (17, Failure::TooManyCritNames(17)),
        (5_000, Failure::TooManyCritNames(5_000)),
        // A header this large is not read at all.
        (50_000, Failure::Malformed),
    ] {
        let mut protected = json!({"alg": "ES256", "kid": "k1"});
        let names: Vec<String> = (0..count).map(|n| format!("x{n}")).collect();
        for name in &names {
            protected[name] = json!(1);
        }
        protected["crit"] = json!(names);
        let signed = jws(VCON, vec![signature(&signer, &protected, VCON)]);
        assert_eq!(keys.by(&signed), Err(why), "{count} names");
    }
}

#[test]
fn a_body_that_is_not_a_jws_is_malformed() {
    let signer = ec("ES256", "k1");
    let trusted = keys_of(&[&signer]);
    let good = signed_by(&signer, "k1");
    for (what, change) in [
        ("no signatures member", "signatures"),
        ("no payload", "payload"),
    ] {
        let mut object = good.clone();
        object.remove(change);
        assert_eq!(trusted.by(&object), Err(Failure::Malformed), "{what}");
    }
    let mut object = good.clone();
    object.insert("signatures".to_owned(), json!([]));
    assert_eq!(
        trusted.by(&object),
        Err(Failure::Malformed),
        "an empty signatures array"
    );
    let mut object = good;
    object.insert(
        "signatures".to_owned(),
        json!([{"protected": "!!", "header": {}, "signature": "!!"}]),
    );
    assert_eq!(
        trusted.by(&object),
        Err(Failure::Malformed),
        "a protected header that is not base64url"
    );
}

#[test]
fn a_key_set_must_hold_usable_keys() {
    let good = ec("ES256", "k1").jwk;
    let ed = eddsa("k2").jwk;
    let with = |jwk: Value| TrustedKeys::from_jwks(&json!({"keys": [jwk]}).to_string());
    assert_eq!(
        TrustedKeys::from_jwks(&json!({"keys": [good.clone(), ed]}).to_string()).map(|k| k.len()),
        Ok(2),
        "two keys of two kinds"
    );
    let mut short = good.clone();
    short["x"] = json!(b64(&[1; 31]));
    let mut wrong_alg = good.clone();
    wrong_alg["alg"] = json!("ES384");
    let mut wrong_curve = good.clone();
    wrong_curve["crv"] = json!("P-521");
    let mut rsa = good.clone();
    rsa["kty"] = json!("RSA");
    let mut oct = good.clone();
    oct["kty"] = json!("oct");
    for (what, jwk) in [
        ("short x", short),
        ("alg of another curve", wrong_alg),
        ("curve", wrong_curve),
        ("an EC key named RSA, which has no n", rsa),
        ("kty", oct),
    ] {
        assert!(with(jwk).is_err(), "{what}");
    }
    assert!(with(good).is_ok(), "a good key alone");
    for text in ["", "[]", "{}", r#"{"keys":[]}"#, r#"{"keys":{}}"#] {
        assert!(TrustedKeys::from_jwks(text).is_err(), "{text:?}");
    }
}

/// RFC 9964, appendix A.1: the key made from the seed has the thumbprint
/// the RFC gives, and the RFC's own signature verifies with it.
#[test]
fn the_examples_of_rfc_9964_verify() {
    for (alg, kid, signature) in rfc9964::EXAMPLES {
        let chain = Chain::X5u("https://example.com/chain.pem".to_owned());
        let key = MlDsa::from_seed(alg, &[0; 32], chain).expect(alg);
        let public = b64(key.public_key());
        let thumbprint = format!(r#"{{"alg":"{alg}","kty":"AKP","pub":"{public}"}}"#);
        let thumbprint = crypto::hash(crypto::Hash::Sha256, thumbprint.as_bytes());
        assert_eq!(b64(&thumbprint), kid, "{alg}: the public key");
        let jwk = json!({"kty": "AKP", "alg": alg, "kid": kid, "pub": public});
        let keys = TrustedKeys::from_jwks(&json!({"keys": [jwk]}).to_string()).expect("a key");
        let headers = b64(format!(r#"{{"alg":"{alg}","kid":"{kid}"}}"#).as_bytes());
        let object = json!({"payload": rfc9964::PAYLOAD,
            "signatures": [{"protected": headers, "header": {}, "signature": signature}]});
        let object = object.as_object().expect("an object");
        assert_eq!(keys.by(object), Ok(kid.to_owned()), "{alg}: the signature");
        let mut changed = object.clone();
        changed.insert("payload".to_owned(), json!(b64(b"another")));
        assert_eq!(
            keys.by(&changed),
            Err(Failure::Mismatch),
            "{alg}: another payload"
        );
    }
}

/// A signature cut, one longer and one of another parameter set never
/// verify; nor does one bit changed anywhere.
#[test]
fn a_damaged_ml_dsa_signature_does_not_verify() {
    let signer = ml_dsa("ML-DSA-65", "k1");
    let good = signed_by(&signer, "k1");
    let keys = keys_of(&[&signer]);
    let with = |proof: &[u8]| {
        let mut object = good.clone();
        object["signatures"][0]["signature"] = json!(b64(proof));
        keys.by(&object)
    };
    let proof = good["signatures"][0]["signature"].as_str().expect("text");
    let proof = URL_SAFE_NO_PAD.decode(proof).expect("base64url");
    assert_eq!(proof.len(), 3309, "FIPS 204, table 2");
    assert_eq!(with(&proof), Ok("k1".to_owned()), "as made");
    for at in [0, 47, 48, 1600, proof.len() - 1] {
        let mut bad = proof.clone();
        bad[at] ^= 1;
        assert_eq!(with(&bad), Err(Failure::Mismatch), "byte {at}");
    }
    let other = (ml_dsa("ML-DSA-87", "k1").sign)(b"m");
    for bad in [
        &proof[1..],
        &proof[..3308],
        &[&proof[..], &[0]].concat(),
        &other,
        &[],
    ] {
        assert_eq!(with(bad), Err(Failure::Mismatch), "{} bytes", bad.len());
    }
}

#[test]
fn an_ml_dsa_key_names_its_set_and_has_its_length() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut jwk = ml_dsa("ML-DSA-65", "k1").jwk;
        change(&mut jwk);
        TrustedKeys::from_jwks(&json!({"keys": [jwk]}).to_string())
            .map(|keys| keys.len())
            .map_err(|e| e.to_string())
    };
    assert_eq!(with(&|_| ()), Ok(1), "as made");
    let no_alg = "key 1: is an AKP key whose `alg` is not ML-DSA-44, ML-DSA-65 or ML-DSA-87";
    for alg in [
        Value::Null,
        json!("ES256"),
        json!("ml-dsa-65"),
        json!("HashML-DSA-65"),
    ] {
        assert_eq!(
            with(&|jwk| jwk["alg"] = alg.clone()),
            Err(no_alg.to_owned()),
            "{alg}"
        );
    }
    assert_eq!(
        with(&|jwk| jwk["alg"] = json!("ML-DSA-44")),
        Err("key 1: has a `pub` of 1952 bytes, not 1312".to_owned()),
        "a key of another set"
    );
    assert_eq!(
        with(&|jwk| jwk["pub"] = json!("+/")),
        Err("key 1: has no base64url `pub`".to_owned()),
        "not base64url"
    );
}

#[test]
fn an_algorithm_that_is_not_allowed_never_verifies() {
    let all = one_of_each("k1");
    let only = [Algorithm::MlDsa65, Algorithm::MlDsa87];
    for signer in &all {
        let allowed = only.iter().any(|alg| alg.name() == signer.alg);
        let keys = keys_of(&[signer]).allowing(&only);
        assert_eq!(keys.is_ok(), allowed, "a trusted key of {}", signer.alg);
        if let Err(e) = keys {
            assert_eq!(
                e.to_string(),
                format!("key 1: is for {}, which is not allowed", signer.alg),
                "it says which"
            );
        }
        // Signed by a stranger: the refusal is about the algorithm.
        let trusted = keys_of(&[&all[5]]).allowing(&only).expect("ML-DSA-65");
        let refused = trusted.by(&signed_by(signer, "k9"));
        let want = if allowed {
            Failure::UnknownKey
        } else {
            Failure::AlgNotAllowed
        };
        assert_eq!(refused, Err(want), "{}", signer.alg);
    }
    let none = TrustedKeys::default().allowing(&[]).map(|_| ());
    assert_eq!(
        none.map_err(|e| e.to_string()),
        Err("no algorithm is allowed".to_owned()),
        "an empty list"
    );
}

/// A vCon with a classical and a post-quantum signature is good for a
/// reader of either, and one that allows ML-DSA alone uses that one.
#[test]
fn a_vcon_can_carry_a_signature_of_each_kind() {
    let (classical, post_quantum) = (rs256("old"), ml_dsa("ML-DSA-65", "new"));
    let object = jws(
        VCON,
        [(&classical, "old"), (&post_quantum, "new")]
            .map(|(by, kid)| signature(by, &json!({"alg": by.alg, "kid": kid}), VCON))
            .into(),
    );
    assert_eq!(
        keys_of(&[&classical]).by(&object),
        Ok("old".to_owned()),
        "a reader that knows RS256"
    );
    let strict = keys_of(&[&post_quantum]).allowing(&[Algorithm::MlDsa65]);
    let verified = strict
        .expect("ML-DSA-65")
        .verify(&object)
        .expect("verified");
    assert_eq!(
        (verified.index(), verified.kid()),
        (1, "new"),
        "a reader that allows ML-DSA alone"
    );
}

/// What the crate signs, AWS-LC verifies, from each form of a private key.
#[test]
fn a_vcon_the_crate_signs_with_ml_dsa_verifies() {
    use crate::write::{Compression, Party, Signer as _, Vcon, sign, uuid_v8};
    for (alg, set, verifying) in [
        ("ML-DSA-44", &ML_DSA_44_SIGNING, &ML_DSA_44),
        ("ML-DSA-65", &ML_DSA_65_SIGNING, &ML_DSA_65),
        ("ML-DSA-87", &ML_DSA_87_SIGNING, &ML_DSA_87),
    ] {
        let chain = || Chain::X5u("https://example.com/chain.pem".to_owned());
        let pair = PqdsaKeyPair::generate(set).expect("generate");
        let der = pair.to_pkcs8v1().expect("PKCS #8");
        let signer = MlDsa::from_pkcs8(der.as_ref(), chain()).expect(alg);
        assert_eq!(signer.alg(), alg, "the key says its set");
        assert_eq!(signer.public_key(), pair.public_key().as_ref(), "{alg}");
        let created = "2026-10-27T00:00:00Z".parse().expect("a date");
        let mut v = Vcon::new(
            uuid_v8(1_793_059_200_000, 0x0a1, "vcon.example.com"),
            created,
        );
        v.add_party(Party::new().name("Alice"));
        let at = "2026-10-27T01:00:00Z".parse().expect("a date");
        let signed = sign(&v, at, Compression::None, &[&signer]).expect("signed");
        let Ok(Value::Object(object)) = serde_json::from_slice(&signed) else {
            unreachable!("a JWS")
        };
        let jwk = json!({"kty": "AKP", "alg": alg, "pub": b64(signer.public_key())});
        let keys = TrustedKeys::from_jwks(&json!({"keys": [jwk]}).to_string()).expect("a key");
        let verified = keys.verify(&object).expect(alg);
        assert_eq!(verified.algorithm().name(), alg, "the algorithm it names");
        let input = format!(
            "{}.{}",
            object["signatures"][0]["protected"].as_str().expect("text"),
            object["payload"].as_str().expect("text")
        );
        let proof = object["signatures"][0]["signature"].as_str().expect("text");
        let proof = URL_SAFE_NO_PAD.decode(proof).expect("base64url");
        let public = UnparsedPublicKey::new(verifying, signer.public_key());
        assert!(
            public.verify(input.as_bytes(), &proof).is_ok(),
            "{alg}: AWS-LC verifies it"
        );
        for bad in [
            &der.as_ref()[1..],
            &[der.as_ref(), &[0]].concat(),
            b"not DER",
        ] {
            assert!(MlDsa::from_pkcs8(bad, chain()).is_err(), "{alg}: a bad key");
        }
    }
    let rsa = RsaKeyPair::generate(KeySize::Rsa2048).expect("generate");
    let rsa = aws_lc_rs::encoding::AsDer::<aws_lc_rs::encoding::Pkcs8V1Der<'_>>::as_der(&rsa);
    let chain = Chain::X5u("https://example.com/chain.pem".to_owned());
    assert_eq!(
        MlDsa::from_pkcs8(rsa.expect("DER").as_ref(), chain.clone())
            .map(|_| ())
            .map_err(|e| e.to_string()),
        Err("ML-DSA: the private key is not an unencrypted PKCS #8 key".to_owned()),
        "an RSA key"
    );
    assert!(
        MlDsa::from_seed("ML-DSA-66", &[7; 32], chain).is_err(),
        "no such set"
    );
}

#[test]
fn a_failure_says_what_kept_the_signature_from_verifying() {
    for (failure, says) in [
        (Failure::Malformed, "not a JWS"),
        (
            Failure::TooManySignatures(17),
            "17 signatures, and at most 16",
        ),
        (Failure::MalformedCrit, "crit is not as RFC 7515"),
        (Failure::TooManyCritNames(18), "18 names, and at most 16"),
        (
            Failure::UnsupportedAlg,
            "names an algorithm that is checked",
        ),
        (Failure::UnknownCrit, "extension"),
        (Failure::AlgNotAllowed, "not allowed"),
        (Failure::UnknownKey, "no trusted key"),
        (Failure::Mismatch, "not by the trusted key"),
        (Failure::KeysUntried, "more than 64 other"),
    ] {
        let text = failure.to_string();
        assert!(text.contains(says), "{failure:?} says {says:?}: {text:?}");
    }
}

#[test]
fn only_ml_dsa_is_told_as_post_quantum() {
    for algorithm in Algorithm::ALL {
        assert_eq!(
            algorithm.is_post_quantum(),
            algorithm.name().starts_with("ML-DSA-"),
            "{algorithm}"
        );
    }
}

#[test]
fn a_set_of_keys_is_empty_until_one_is_read() {
    assert!(TrustedKeys::default().is_empty(), "no key was read");
    let one = keys_of(&[&eddsa("k1")]);
    assert_eq!((one.is_empty(), one.len()), (false, 1), "one key");
}
