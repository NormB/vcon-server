// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The signature of a signed (JWS) vCon, checked against keys the operator
//! trusts. The server stores a signed vCon exactly as received; this module
//! only says whether one of its signatures was made by a trusted key.
//!
//! The keys are a JWK Set (RFC 7517) of public keys: `EC` on `P-256` or
//! `P-384`, and `OKP` on `Ed25519`, used with `ES256`, `ES384` and `EdDSA`
//! (RFC 7518, RFC 8037). A signature whose header names any other
//! algorithm, `none` included, never verifies.

use std::fmt;
use std::io::Read;

use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED, ECDSA_P384_SHA384_FIXED, ED25519, UnparsedPublicKey,
    VerificationAlgorithm,
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value};

use crate::audit::chain::{Check, Signer};

/// Why no signature of a signed vCon verified, from the least to the most
/// telling: the first reason found for each signature is kept, and the
/// last in this order is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Failure {
    /// The signed body is not a well-formed JWS with a signature to check.
    Malformed,
    /// Every signature names an algorithm this module does not check.
    UnsupportedAlg,
    /// No trusted key has the signature's `kid` and algorithm.
    UnknownKey,
    /// A trusted key was tried and the signature is not its own.
    Mismatch,
}

/// Why a JWK Set cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyError(pub String);

impl fmt::Display for KeyError {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str(&self.0)
    }
}

/// An algorithm of a JWS header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Alg {
    Es256,
    Es384,
    EdDsa,
}

impl Alg {
    fn named(name: &str) -> Option<Alg> {
        match name {
            "ES256" => Some(Alg::Es256),
            "ES384" => Some(Alg::Es384),
            "EdDSA" => Some(Alg::EdDsa),
            _ => None,
        }
    }

    fn verifier(self) -> &'static dyn VerificationAlgorithm {
        match self {
            Alg::Es256 => &ECDSA_P256_SHA256_FIXED,
            Alg::Es384 => &ECDSA_P384_SHA384_FIXED,
            Alg::EdDsa => &ED25519,
        }
    }
}

/// One trusted public key.
#[derive(Debug, Clone)]
struct Trusted {
    kid: Option<String>,
    alg: Alg,
    /// The key as the verifier takes it: the uncompressed point for `EC`,
    /// the 32 bytes for `Ed25519`.
    public: Vec<u8>,
}

/// The public keys whose signatures the server accepts.
#[derive(Debug, Clone, Default)]
pub struct TrustedKeys {
    keys: Vec<Trusted>,
}

impl TrustedKeys {
    /// Reads a JWK Set.
    ///
    /// # Errors
    ///
    /// A [`KeyError`] when the text is not a JSON object with a non-empty
    /// `keys` array, or a key is not an `EC` key on `P-256` or `P-384` or an
    /// `OKP` key on `Ed25519`, has a coordinate of the wrong length, or
    /// names with `alg` an algorithm it is not for.
    pub fn from_jwks(text: &str) -> Result<TrustedKeys, KeyError> {
        let Ok(Value::Object(set)) = serde_json::from_str::<Value>(text) else {
            return Err(KeyError("the key set is not a JSON object".to_owned()));
        };
        let Some(Value::Array(list)) = set.get("keys") else {
            return Err(KeyError("the key set has no `keys` array".to_owned()));
        };
        if list.is_empty() {
            return Err(KeyError("the key set holds no key".to_owned()));
        }
        let keys = list
            .iter()
            .enumerate()
            .map(|(at, jwk)| trusted(jwk).map_err(|why| KeyError(format!("key {}: {why}", at + 1))))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(TrustedKeys { keys })
    }

    /// How many keys there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether there are no keys.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Checks the signatures of a signed vCon, a JWS in general JSON
    /// serialization, and returns the `kid` of the first trusted key that
    /// made one (empty when the key has none). Only the outermost layer is
    /// checked.
    ///
    /// # Errors
    ///
    /// The [`Failure`] that tells most why no signature verified.
    pub fn verify(&self, jws: &Map<String, Value>) -> Result<String, Failure> {
        self.verified(jws).map(|(_, kid)| kid)
    }

    /// [`TrustedKeys::verify`], and the place in `signatures` of the first
    /// signature that verified, before the `kid` of its key.
    fn verified(&self, jws: &Map<String, Value>) -> Result<(usize, String), Failure> {
        let (Some(Value::String(payload)), Some(Value::Array(signatures))) =
            (jws.get("payload"), jws.get("signatures"))
        else {
            return Err(Failure::Malformed);
        };
        let mut worst = Failure::Malformed;
        for (at, signature) in signatures.iter().enumerate() {
            match self.check(signature, payload) {
                Ok(kid) => return Ok((at, kid)),
                Err(failure) => worst = worst.max(failure),
            }
        }
        Err(worst)
    }

    /// One signature of the JWS whose payload is `payload`, as written.
    /// The algorithm and `kid` are read from the protected header only: the
    /// unprotected header is not covered by the signature.
    fn check(&self, signature: &Value, payload: &str) -> Result<String, Failure> {
        let object = signature.as_object().ok_or(Failure::Malformed)?;
        let Some(Value::String(protected)) = object.get("protected") else {
            return Err(Failure::Malformed);
        };
        let header = URL_SAFE_NO_PAD
            .decode(protected)
            .map_err(|_| Failure::Malformed)?;
        let Ok(Value::Object(header)) = serde_json::from_slice::<Value>(&header) else {
            return Err(Failure::Malformed);
        };
        let Some(Value::String(name)) = header.get("alg") else {
            return Err(Failure::Malformed);
        };
        let proof = match object.get("signature") {
            Some(Value::String(text)) => URL_SAFE_NO_PAD
                .decode(text)
                .map_err(|_| Failure::Malformed)?,
            _ => return Err(Failure::Malformed),
        };
        let alg = Alg::named(name).ok_or(Failure::UnsupportedAlg)?;
        let kid = header.get("kid").and_then(Value::as_str);
        let input = format!("{protected}.{payload}");
        let mut tried = false;
        for key in self
            .keys
            .iter()
            .filter(|k| k.alg == alg && kid.is_none_or(|wanted| k.kid.as_deref() == Some(wanted)))
        {
            tried = true;
            if UnparsedPublicKey::new(alg.verifier(), &key.public)
                .verify(input.as_bytes(), &proof)
                .is_ok()
            {
                return Ok(key.kid.clone().unwrap_or_default());
            }
        }
        Err(if tried {
            Failure::Mismatch
        } else {
            Failure::UnknownKey
        })
    }
}

/// What the server requires of the signature of a signed vCon it is asked
/// to store.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    /// Whether a signed vCon is refused unless a trusted key signed it
    /// (`signatures.require`).
    pub require: bool,
    /// The keys that count (`signatures.trusted_keys`).
    pub keys: TrustedKeys,
}

impl Policy {
    /// Whether the signatures of a signed vCon are checked when it is
    /// stored: they are when the server requires one or trusts any key.
    #[must_use]
    pub fn checking(&self) -> bool {
        self.require || !self.keys.is_empty()
    }

    /// Reads a signed body as it was received (`gzip` says whether it is
    /// gzipped, and inflating stops at `limit` bytes), checks its
    /// signatures when the policy [checks](Policy::checking), and returns
    /// the signer it claims for the audit record of its store.
    ///
    /// The signer is the `kid` and `alg` of the protected header of the
    /// first signature that verified, or of the first signature when none
    /// did or nothing was checked, each cut to what an audit record holds
    /// (`KID_MOST` and `ALG_MOST` characters). Its check is `verified` or
    /// `unverified` when checking is on, and none when it is off. A body
    /// that cannot be read as a JWS with a signature has no signer.
    ///
    /// # Errors
    ///
    /// When the policy requires a signature: the [`Failure`] that tells
    /// most why no signature verified, [`Failure::Malformed`] for a body
    /// that cannot be read as a JWS. Never otherwise.
    pub fn assess(&self, body: &[u8], gzip: bool, limit: u64) -> Result<Option<Signer>, Failure> {
        let jws = match read_jws(body, gzip, limit) {
            Some(jws) => jws,
            None if self.require => return Err(Failure::Malformed),
            None => return Ok(None),
        };
        let checked = self.checking().then(|| self.keys.verified(&jws));
        let at = match &checked {
            Some(Ok((at, _))) => *at,
            Some(Err(failure)) if self.require => return Err(*failure),
            _ => 0,
        };
        let check = checked.map(|outcome| {
            if outcome.is_ok() {
                Check::Verified
            } else {
                Check::Unverified
            }
        });
        Ok(claimed(&jws, at).map(|(kid, alg)| Signer { kid, alg, check }))
    }
}

/// The most characters of a claimed `kid` an audit record holds: a longer
/// one is cut, so a signed vCon cannot grow a record.
pub const KID_MOST: usize = 128;

/// The most characters of a claimed `alg` an audit record holds.
pub const ALG_MOST: usize = 32;

/// The JWS a signed body holds, inflated first when it is gzipped, with
/// any byte order mark dropped. None when it is not a JSON object.
fn read_jws(body: &[u8], gzip: bool, limit: u64) -> Option<Map<String, Value>> {
    let inflated;
    let text = if gzip {
        let mut out = Vec::new();
        flate2::read::MultiGzDecoder::new(body)
            .take(limit.saturating_add(1))
            .read_to_end(&mut out)
            .ok()?;
        if out.len() as u64 > limit {
            return None;
        }
        inflated = out;
        inflated.as_slice()
    } else {
        body
    };
    let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
    match serde_json::from_slice::<Value>(text) {
        Ok(Value::Object(jws)) => Some(jws),
        _ => None,
    }
}

/// The `kid` and `alg` the protected header of signature `at` of `jws`
/// claims, as text (empty when the header has none as text), each cut to
/// its most. None when there is no such signature or its header cannot be
/// read, so a record never names a signer it could not read.
fn claimed(jws: &Map<String, Value>, at: usize) -> Option<(String, String)> {
    let signature = jws.get("signatures")?.as_array()?.get(at)?.as_object()?;
    let protected = signature.get("protected")?.as_str()?;
    let header = URL_SAFE_NO_PAD.decode(protected).ok()?;
    let Value::Object(header) = serde_json::from_slice::<Value>(&header).ok()? else {
        return None;
    };
    let field = |name: &str, most: usize| {
        header
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .take(most)
            .collect::<String>()
    };
    Some((field("kid", KID_MOST), field("alg", ALG_MOST)))
}

/// One JWK as a trusted key.
fn trusted(jwk: &Value) -> Result<Trusted, String> {
    let Value::Object(jwk) = jwk else {
        return Err("is not a JSON object".to_owned());
    };
    let text = |member: &str| jwk.get(member).and_then(Value::as_str);
    let (alg, half) = match (text("kty"), text("crv")) {
        (Some("EC"), Some("P-256")) => (Alg::Es256, 32),
        (Some("EC"), Some("P-384")) => (Alg::Es384, 48),
        (Some("OKP"), Some("Ed25519")) => (Alg::EdDsa, 32),
        _ => return Err("is not an EC key on P-256 or P-384, or an OKP key on Ed25519".to_owned()),
    };
    if let Some(named) = jwk.get("alg")
        && named.as_str().and_then(Alg::named) != Some(alg)
    {
        return Err("names an `alg` that its curve does not use".to_owned());
    }
    let coordinate = |member: &str| -> Result<Vec<u8>, String> {
        let bytes = text(member)
            .and_then(|t| URL_SAFE_NO_PAD.decode(t).ok())
            .ok_or_else(|| format!("has no base64url `{member}`"))?;
        if bytes.len() == half {
            Ok(bytes)
        } else {
            Err(format!(
                "has an `{member}` of {} bytes, not {half}",
                bytes.len()
            ))
        }
    };
    let public = if alg == Alg::EdDsa {
        coordinate("x")?
    } else {
        let mut point = vec![0x04];
        point.extend(coordinate("x")?);
        point.extend(coordinate("y")?);
        point
    };
    Ok(Trusted {
        kid: text("kid").map(str::to_owned),
        alg,
        public,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::signature::{
        ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED_SIGNING, EcdsaKeyPair,
        Ed25519KeyPair, KeyPair,
    };
    use serde_json::json;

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

    fn keys_of(signers: &[&Signer]) -> TrustedKeys {
        let set = json!({"keys": signers.iter().map(|s| s.jwk.clone()).collect::<Vec<_>>()});
        TrustedKeys::from_jwks(&set.to_string()).expect("a key set")
    }

    /// One signature of `payload` (JSON text) by `signer`, with the
    /// protected header `header`.
    fn signature(signer: &Signer, header: &Value, payload: &str) -> Value {
        let protected = b64(header.to_string().as_bytes());
        let input = format!("{protected}.{}", b64(payload.as_bytes()));
        json!({"protected": protected, "signature": b64(&(signer.sign)(input.as_bytes()))})
    }

    fn jws(payload: &str, signatures: Vec<Value>) -> Map<String, Value> {
        let Value::Object(object) =
            json!({"payload": b64(payload.as_bytes()), "signatures": signatures})
        else {
            unreachable!("an object")
        };
        object
    }

    const VCON: &str =
        r#"{"uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2026-01-01T00:00:00Z"}"#;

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
        for signer in [ec("ES256", "k1"), ec("ES384", "k1"), eddsa("k1")] {
            let trusted = keys_of(&[&signer]);
            assert_eq!(
                trusted.verify(&signed_by(&signer, "k1")),
                Ok("k1".to_owned()),
                "{}",
                signer.alg
            );
        }
    }

    #[test]
    fn a_changed_payload_does_not_verify() {
        let signer = ec("ES256", "k1");
        let mut object = signed_by(&signer, "k1");
        object.insert("payload".to_owned(), json!(b64(br#"{"uuid":"x"}"#)));
        assert_eq!(
            keys_of(&[&signer]).verify(&object),
            Err(Failure::Mismatch),
            "the signature covers the payload it was made over"
        );
    }

    #[test]
    fn a_signature_by_another_key_with_the_same_kid_does_not_verify() {
        let (trusted, other) = (ec("ES256", "k1"), ec("ES256", "k1"));
        assert_eq!(
            keys_of(&[&trusted]).verify(&signed_by(&other, "k1")),
            Err(Failure::Mismatch),
            "the kid matches, the key does not"
        );
    }

    #[test]
    fn an_unknown_kid_is_an_unknown_key() {
        let signer = ec("ES256", "k1");
        assert_eq!(
            keys_of(&[&signer]).verify(&signed_by(&signer, "k2")),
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
            keys_of(&[&ed]).verify(&object),
            Err(Failure::Mismatch),
            "EdDSA named, EC signed"
        );
        let object = jws(
            VCON,
            vec![signature(&ed, &json!({"alg": "ES256", "kid": "k1"}), VCON)],
        );
        assert_eq!(
            keys_of(&[&ed]).verify(&object),
            Err(Failure::UnknownKey),
            "no ES256 key"
        );
    }

    #[test]
    fn none_and_other_algorithms_never_verify() {
        let signer = ec("ES256", "k1");
        for alg in ["none", "HS256", "RS256", ""] {
            let object = jws(
                VCON,
                vec![signature(&signer, &json!({"alg": alg, "kid": "k1"}), VCON)],
            );
            assert_eq!(
                keys_of(&[&signer]).verify(&object),
                Err(Failure::UnsupportedAlg),
                "{alg:?}"
            );
        }
    }

    #[test]
    fn a_header_without_kid_is_tried_against_every_key_of_its_algorithm() {
        let (first, second) = (ec("ES256", "a"), ec("ES256", "b"));
        let object = jws(
            VCON,
            vec![signature(&second, &json!({"alg": "ES256"}), VCON)],
        );
        assert_eq!(
            keys_of(&[&first, &second]).verify(&object),
            Ok("b".to_owned()),
            "the key that signed"
        );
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
            keys_of(&[&trusted]).verify(&object),
            Ok("k1".to_owned()),
            "the second signature is the trusted one"
        );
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
            assert_eq!(trusted.verify(&object), Err(Failure::Malformed), "{what}");
        }
        let mut object = good.clone();
        object.insert("signatures".to_owned(), json!([]));
        assert_eq!(
            trusted.verify(&object),
            Err(Failure::Malformed),
            "an empty signatures array"
        );
        let mut object = good;
        object.insert(
            "signatures".to_owned(),
            json!([{"protected": "!!", "signature": "!!"}]),
        );
        assert_eq!(
            trusted.verify(&object),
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
            TrustedKeys::from_jwks(&json!({"keys": [good.clone(), ed]}).to_string())
                .map(|k| k.len()),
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
        for (what, jwk) in [
            ("short x", short),
            ("alg of another curve", wrong_alg),
            ("curve", wrong_curve),
            ("kty", rsa),
        ] {
            assert!(with(jwk).is_err(), "{what}");
        }
        assert!(with(good).is_ok(), "a good key alone");
        for text in ["", "[]", "{}", r#"{"keys":[]}"#, r#"{"keys":{}}"#] {
            assert!(TrustedKeys::from_jwks(text).is_err(), "{text:?}");
        }
    }

    fn policy(signer: &Signer) -> Policy {
        Policy {
            require: true,
            keys: keys_of(&[signer]),
        }
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(bytes).expect("write");
        z.finish().expect("finish")
    }

    /// The signer a policy claims for a body that verified: its `kid` and
    /// `alg` and `verified`.
    fn verified(kid: &str, alg: &str) -> Result<Option<crate::audit::chain::Signer>, Failure> {
        Ok(Some(crate::audit::chain::Signer {
            kid: kid.to_owned(),
            alg: alg.to_owned(),
            check: Some(Check::Verified),
        }))
    }

    #[test]
    fn a_body_is_checked_as_received_or_inflated() {
        let signer = ec("ES256", "k1");
        let body = Value::Object(signed_by(&signer, "k1")).to_string();
        let policy = policy(&signer);
        assert_eq!(
            policy.assess(body.as_bytes(), false, 1 << 20),
            verified("k1", "ES256"),
            "plain"
        );
        let with_bom = [b"\xEF\xBB\xBF".as_slice(), body.as_bytes()].concat();
        assert_eq!(
            policy.assess(&with_bom, false, 1 << 20),
            verified("k1", "ES256"),
            "a byte order mark"
        );
        assert_eq!(
            policy.assess(&gzip(body.as_bytes()), true, 1 << 20),
            verified("k1", "ES256"),
            "gzip"
        );
    }

    #[test]
    fn a_body_that_cannot_be_read_does_not_verify() {
        let signer = ec("ES256", "k1");
        let body = Value::Object(signed_by(&signer, "k1")).to_string();
        let policy = policy(&signer);
        assert_eq!(
            policy.assess(&gzip(body.as_bytes()), true, 10),
            Err(Failure::Malformed),
            "inflates past the limit"
        );
        assert_eq!(
            policy.assess(b"not gzip", true, 1 << 20),
            Err(Failure::Malformed),
            "bad gzip"
        );
        assert_eq!(
            policy.assess(b"[1]", false, 1 << 20),
            Err(Failure::Malformed),
            "not an object"
        );
    }

    /// A policy that trusts `signer` and does not require a signature.
    fn lenient(signer: &Signer) -> Policy {
        Policy {
            require: false,
            keys: keys_of(&[signer]),
        }
    }

    #[test]
    fn a_policy_that_checks_nothing_claims_the_first_signature_unchecked() {
        let signer = ec("ES256", "k1");
        let body = Value::Object(signed_by(&signer, "k1")).to_string();
        let policy = Policy::default();
        assert!(!policy.checking(), "no keys and no requirement");
        assert_eq!(
            policy.assess(body.as_bytes(), false, 1 << 20),
            Ok(Some(crate::audit::chain::Signer {
                kid: "k1".to_owned(),
                alg: "ES256".to_owned(),
                check: None,
            })),
            "the claim, with no check"
        );
    }

    #[test]
    fn trusted_keys_without_a_requirement_say_unverified_and_refuse_nothing() {
        let (trusted, stranger) = (ec("ES256", "k1"), ec("ES256", "k9"));
        let policy = lenient(&trusted);
        assert!(policy.checking(), "a trusted key is enough to check");
        let body = Value::Object(signed_by(&stranger, "k9")).to_string();
        assert_eq!(
            policy.assess(body.as_bytes(), false, 1 << 20),
            Ok(Some(crate::audit::chain::Signer {
                kid: "k9".to_owned(),
                alg: "ES256".to_owned(),
                check: Some(Check::Unverified),
            })),
            "a stranger's signature is stored, and said to be unverified"
        );
        assert_eq!(
            policy.assess(b"[1]", false, 1 << 20),
            Ok(None),
            "a body that is not a JWS has no signer and is not refused here"
        );
    }

    #[test]
    fn the_signer_is_the_signature_that_verified() {
        let (trusted, stranger) = (ec("ES256", "k1"), ec("ES256", "k9"));
        let object = jws(
            VCON,
            vec![
                signature(&stranger, &json!({"alg": "ES256", "kid": "k9"}), VCON),
                signature(&trusted, &json!({"alg": "ES256", "kid": "k1"}), VCON),
            ],
        );
        assert_eq!(
            lenient(&trusted).assess(Value::Object(object).to_string().as_bytes(), false, 1 << 20),
            verified("k1", "ES256"),
            "the second signature verified, so it is the one named"
        );
    }

    #[test]
    fn a_claimed_kid_and_alg_are_cut_to_what_a_record_holds() {
        let signer = ec("ES256", "k1");
        let long = "k".repeat(KID_MOST + 50);
        let object = jws(
            VCON,
            vec![signature(
                &signer,
                &json!({"alg": "A".repeat(ALG_MOST + 5), "kid": long}),
                VCON,
            )],
        );
        let claimed = Policy::default()
            .assess(Value::Object(object).to_string().as_bytes(), false, 1 << 20)
            .expect("no requirement")
            .expect("a signer");
        assert_eq!(claimed.kid.chars().count(), KID_MOST, "kid cut");
        assert_eq!(claimed.alg.chars().count(), ALG_MOST, "alg cut");
    }

    #[test]
    fn a_header_without_kid_or_alg_text_claims_empty_text() {
        let signer = ec("ES256", "k1");
        let object = jws(
            VCON,
            vec![signature(&signer, &json!({"alg": 5, "kid": ["x"]}), VCON)],
        );
        let claimed = Policy::default()
            .assess(Value::Object(object).to_string().as_bytes(), false, 1 << 20)
            .expect("no requirement")
            .expect("a signer");
        assert_eq!(
            (claimed.kid.as_str(), claimed.alg.as_str()),
            ("", ""),
            "header values that are not text are not claimed"
        );
    }
}
