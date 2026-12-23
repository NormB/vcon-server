// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The signature of a signed (JWS) vCon, checked against keys the operator
//! trusts. The server stores a signed vCon exactly as received; this module
//! only says whether one of its signatures was made by a trusted key.
//!
//! The keys are a JWK Set (RFC 7517) of public keys: `RSA` of 2048 to 8192
//! bits, `EC` on `P-256` or `P-384`, and `OKP` on `Ed25519`, used with
//! `RS256`, `ES256`, `ES384` and `EdDSA` (RFC 7518, RFC 8037). A signature
//! whose header names any other algorithm, `none` included, never verifies.
//!
//! A signature is read as draft-ietf-vcon-vcon-core-05 writes it (6.2.1,
//! 6.2.2): it has a `header` and a `signature`; it has a `protected` member
//! exactly when its JWS Protected Header is not empty; `alg` is in either
//! header, and no name is in both. A trusted key is used with its own
//! algorithm only, so an `alg` read from `header`, which the signature does
//! not cover, selects among the trusted keys and can do no more.

use std::fmt;
use std::io::Read;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value};

use crate::audit::chain::{Check, Signer};
use crate::crypto::{self, PublicKey};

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
    Rs256,
    Es256,
    Es384,
    EdDsa,
}

impl Alg {
    fn named(name: &str) -> Option<Alg> {
        match name {
            "RS256" => Some(Alg::Rs256),
            "ES256" => Some(Alg::Es256),
            "ES384" => Some(Alg::Es384),
            "EdDSA" => Some(Alg::EdDsa),
            _ => None,
        }
    }
}

/// The fewest and the most bits of a trusted `RSA` key's modulus: what
/// `RS256` is verified with, and what the `vcon` crate signs with.
const RSA_BITS: std::ops::RangeInclusive<usize> = 2048..=8192;

/// A public key as its verifier takes it.
#[derive(Debug, Clone)]
enum Public {
    /// The modulus and the exponent of an `RSA` key, big-endian with no
    /// leading zero.
    Rsa { n: Vec<u8>, e: Vec<u8> },
    /// The uncompressed point of an `EC` key, or the 32 bytes of an
    /// `Ed25519` key.
    Curve(Vec<u8>),
}

/// One trusted public key.
#[derive(Debug, Clone)]
struct Trusted {
    kid: Option<String>,
    alg: Alg,
    public: Public,
}

impl Trusted {
    /// Whether `proof` is this key's signature of `input`, with the key's
    /// own algorithm.
    fn signed(&self, input: &[u8], proof: &[u8]) -> bool {
        let key = match (&self.public, self.alg) {
            (Public::Rsa { n, e }, Alg::Rs256) => PublicKey::Rs256 { n, e },
            (Public::Curve(key), Alg::Es256) => PublicKey::Es256(key),
            (Public::Curve(key), Alg::Es384) => PublicKey::Es384(key),
            (Public::Curve(key), Alg::EdDsa) => PublicKey::Ed25519(key),
            // `trusted` pairs each algorithm with its own kind of key.
            _ => return false,
        };
        crypto::verify(key, input, proof)
    }
}

/// The two headers of one Signature Object (core-05 6.2.1, 6.2.2).
struct Headers<'a> {
    /// The `protected` member as written, the first part of the signing
    /// input; empty when the object has none (RFC 7515, section 5.1).
    encoded: &'a str,
    /// The JWS Protected Header, which the signature covers.
    protected: Map<String, Value>,
    /// The Header Object, which it does not.
    header: &'a Map<String, Value>,
}

impl<'a> Headers<'a> {
    /// The headers of `signature`. None when it has no `header` object,
    /// when its `protected` is text other than base64url of a JSON object
    /// with a member, or when a name is in both headers ("MUST NOT be
    /// present in both"). A `protected` that is empty text is an empty
    /// protected header, as an absent one is: core-04 asked for the member
    /// in every signature, and the reader (`vcon::read`) holds each vCon
    /// to the rule of its own version.
    fn of(signature: &'a Map<String, Value>) -> Option<Headers<'a>> {
        let Some(Value::Object(header)) = signature.get("header") else {
            return None;
        };
        let (encoded, protected) = match signature.get("protected") {
            None => ("", Map::new()),
            Some(Value::String(encoded)) if encoded.is_empty() => ("", Map::new()),
            Some(Value::String(encoded)) => {
                let bytes = URL_SAFE_NO_PAD.decode(encoded).ok()?;
                match serde_json::from_slice::<Value>(&bytes).ok()? {
                    Value::Object(protected) if !protected.is_empty() => {
                        (encoded.as_str(), protected)
                    }
                    _ => return None,
                }
            }
            Some(_) => return None,
        };
        if protected.keys().any(|name| header.contains_key(name)) {
            return None;
        }
        Some(Headers {
            encoded,
            protected,
            header,
        })
    }

    /// The value of the parameter `name`, from whichever header holds it.
    fn get(&self, name: &str) -> Option<&Value> {
        self.protected.get(name).or_else(|| self.header.get(name))
    }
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
    /// `keys` array, or a key is not an `RSA` key of 2048 to 8192 bits, an
    /// `EC` key on `P-256` or `P-384` or an `OKP` key on `Ed25519`, has a
    /// modulus, exponent or coordinate that cannot be used, or names with
    /// `alg` an algorithm it is not for.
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
    /// The algorithm and `kid` are read from the protected header, which
    /// the signature covers, or else from `header` (core-05 6.2.2). With no
    /// `protected` member the signing input starts with an empty protected
    /// part (RFC 7515, section 5.1).
    fn check(&self, signature: &Value, payload: &str) -> Result<String, Failure> {
        let object = signature.as_object().ok_or(Failure::Malformed)?;
        let headers = Headers::of(object).ok_or(Failure::Malformed)?;
        let Some(Value::String(name)) = headers.get("alg") else {
            return Err(Failure::Malformed);
        };
        let proof = match object.get("signature") {
            Some(Value::String(text)) => URL_SAFE_NO_PAD
                .decode(text)
                .map_err(|_| Failure::Malformed)?,
            _ => return Err(Failure::Malformed),
        };
        let alg = Alg::named(name).ok_or(Failure::UnsupportedAlg)?;
        let kid = headers.get("kid").and_then(Value::as_str);
        let input = format!("{}.{payload}", headers.encoded);
        let mut tried = false;
        for key in self
            .keys
            .iter()
            .filter(|k| k.alg == alg && kid.is_none_or(|wanted| k.kid.as_deref() == Some(wanted)))
        {
            tried = true;
            if key.signed(input.as_bytes(), &proof) {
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
    /// The signer is the `kid` and `alg` of the headers of the first
    /// signature that verified, or of the first signature when none did or
    /// nothing was checked, each read from the protected header or else
    /// from `header`, and cut to what an audit record holds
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

/// The `kid` and `alg` the headers of signature `at` of `jws` claim, as
/// text (empty when neither header has one as text), each cut to its most.
/// None when there is no such signature or its headers cannot be read, so
/// a record never names a signer it could not read.
fn claimed(jws: &Map<String, Value>, at: usize) -> Option<(String, String)> {
    let signature = jws.get("signatures")?.as_array()?.get(at)?.as_object()?;
    let headers = Headers::of(signature)?;
    let field = |name: &str, most: usize| {
        headers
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
    let octets = |member: &str| -> Result<Vec<u8>, String> {
        text(member)
            .and_then(|t| URL_SAFE_NO_PAD.decode(t).ok())
            .ok_or_else(|| format!("has no base64url `{member}`"))
    };
    let (alg, public) = match (text("kty"), text("crv")) {
        (Some("RSA"), _) => (Alg::Rs256, rsa(octets("n")?, octets("e")?)?),
        (Some("EC"), Some("P-256")) => (Alg::Es256, point(&octets, 32)?),
        (Some("EC"), Some("P-384")) => (Alg::Es384, point(&octets, 48)?),
        (Some("OKP"), Some("Ed25519")) => {
            let key = coordinate(&octets, "x", 32)?;
            if !is_strong_ed25519(&key) {
                return Err(
                    "has an `x` of small order, or not in its one form, that no Ed25519 key has"
                        .to_owned(),
                );
            }
            (Alg::EdDsa, Public::Curve(key))
        }
        _ => {
            return Err(
                "is not an RSA key, an EC key on P-256 or P-384, or an OKP key on Ed25519"
                    .to_owned(),
            );
        }
    };
    if let Some(named) = jwk.get("alg")
        && named.as_str().and_then(Alg::named) != Some(alg)
    {
        return Err("names an `alg` that its key type or curve does not use".to_owned());
    }
    Ok(Trusted {
        kid: text("kid").map(str::to_owned),
        alg,
        public,
    })
}

/// The member `member` of a JWK, which is `size` bytes.
fn coordinate(
    octets: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    member: &str,
    size: usize,
) -> Result<Vec<u8>, String> {
    let bytes = octets(member)?;
    if bytes.len() == size {
        Ok(bytes)
    } else {
        Err(format!(
            "has an `{member}` of {} bytes, not {size}",
            bytes.len()
        ))
    }
}

/// The prime 2^255 - 19, the lowest byte first.
const P_25519: [u8; 32] = {
    let mut p = [0xff; 32];
    p[0] = 0xed;
    p[31] = 0x7f;
    p
};

/// The y coordinates, without the sign bit, of the Ed25519 points of small
/// order: 0, 1, p - 1 and the two of order 8. Under such a key anybody can
/// make a signature for every message.
const SMALL_ORDER: [[u8; 32]; 5] = [
    [0; 32],
    {
        let mut one = [0; 32];
        one[0] = 1;
        one
    },
    {
        let mut y = P_25519;
        y[0] -= 1;
        y
    },
    [
        0xc7, 0x17, 0x6a, 0x70, 0x3d, 0x4d, 0xd8, 0x4f, 0xba, 0x3c, 0x0b, 0x76, 0x0d, 0x10, 0x67,
        0x0f, 0x2a, 0x20, 0x53, 0xfa, 0x2c, 0x39, 0xcc, 0xc6, 0x4e, 0xc7, 0xfd, 0x77, 0x92, 0xac,
        0x03, 0x7a,
    ],
    [
        0x26, 0xe8, 0x95, 0x8f, 0xc2, 0xb2, 0x27, 0xb0, 0x45, 0xc3, 0xf4, 0x89, 0xf2, 0xef, 0x98,
        0xf0, 0xd5, 0xdf, 0xac, 0x05, 0xd3, 0xc6, 0x33, 0x39, 0xb1, 0x38, 0x02, 0x88, 0x6d, 0x53,
        0xfc, 0x05,
    ],
];

/// False for an Ed25519 key of small order, and for one whose y coordinate
/// is not below the prime. Cryptographic libraries differ on these, so it is
/// decided here.
fn is_strong_ed25519(key: &[u8]) -> bool {
    let Ok(mut y) = <[u8; 32]>::try_from(key) else {
        return false;
    };
    y[31] &= 0x7f;
    y.iter().rev().lt(P_25519.iter().rev()) && !SMALL_ORDER.contains(&y)
}

/// The uncompressed point of an `EC` JWK whose coordinates are `half`
/// bytes each.
fn point(octets: &dyn Fn(&str) -> Result<Vec<u8>, String>, half: usize) -> Result<Public, String> {
    let mut point = vec![0x04];
    point.extend(coordinate(octets, "x", half)?);
    point.extend(coordinate(octets, "y", half)?);
    Ok(Public::Curve(point))
}

/// An `RSA` JWK's modulus `n` and exponent `e` as a key `RS256` verifies
/// with. RFC 7518, section 6.3.1: each is written big-endian in the fewest
/// octets that hold it, so one that starts with a zero octet is refused.
fn rsa(n: Vec<u8>, e: Vec<u8>) -> Result<Public, String> {
    for (member, bytes) in [("n", &n), ("e", &e)] {
        if bytes.first().is_none_or(|first| *first == 0) {
            return Err(format!(
                "has an `{member}` that is empty or starts with a zero octet"
            ));
        }
    }
    let unused = n.first().map_or(0, |first| first.leading_zeros() as usize);
    let bits = n.len() * 8 - unused;
    if !RSA_BITS.contains(&bits) {
        return Err(format!(
            "has an `n` of {bits} bits, not {} to {}",
            RSA_BITS.start(),
            RSA_BITS.end()
        ));
    }
    let odd = |bytes: &[u8]| bytes.last().is_some_and(|last| last & 1 == 1);
    if !odd(&n) || !odd(&e) || e == [1] {
        return Err("has an `n` or an `e` that no RSA key has".to_owned());
    }
    // AWS-LC verifies with no longer exponent and OpenSSL does; the rule
    // makes them agree.
    if e.len() > 5 || (e.len() == 5 && e[0] > 1) {
        return Err("has an `e` of more than 33 bits".to_owned());
    }
    Ok(Public::Rsa { n, e })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::rsa::KeySize;
    use aws_lc_rs::signature::{
        ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED_SIGNING, EcdsaKeyPair,
        Ed25519KeyPair, KeyPair, RSA_PKCS1_SHA256, RsaKeyPair,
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
        let mut made =
            json!({"header": header, "signature": b64(&(signer.sign)(input.as_bytes()))});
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
        for signer in [
            rs256("k1"),
            ec("ES256", "k1"),
            ec("ES384", "k1"),
            eddsa("k1"),
        ] {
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
        for alg in ["none", "None", "HS256", "RS384", "PS256", ""] {
            let object = jws(
                VCON,
                vec![signature(&signer, &json!({"alg": alg, "kid": "k1"}), VCON)],
            );
            assert_eq!(
                keys_of(&[&signer]).verify(&object),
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
                keys_of(&[&signer]).verify(&object),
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
                assert_eq!(
                    trusted.verify(&object),
                    Ok("k1".to_owned()),
                    "{alg}: {case}"
                );
                let body = Value::Object(object).to_string();
                let kid = if header.get("kid").is_some() {
                    "k1"
                } else {
                    ""
                };
                assert_eq!(
                    policy(&signer).assess(body.as_bytes(), false, 1 << 20),
                    verified(kid, alg),
                    "{alg}: {case}: the record names what either header claims"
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
            let header =
                json!({"alg": signer.alg, "kid": "k1", "x5u": "https://example.com/c.pem"});
            let object = jws(VCON, vec![split(&signer, None, &header, VCON)]);
            assert!(
                object["signatures"][0].get("protected").is_none(),
                "the signature has no protected member"
            );
            assert_eq!(
                keys_of(&[&signer]).verify(&object),
                Ok("k1".to_owned()),
                "{}: every parameter in the header",
                signer.alg
            );
            let mut other = object.clone();
            other.insert("payload".to_owned(), json!(b64(br#"{"uuid":"x"}"#)));
            assert_eq!(
                keys_of(&[&signer]).verify(&other),
                Err(Failure::Mismatch),
                "{}: the signature still covers the payload",
                signer.alg
            );
            // core-04 5.2.1 asked for the member in every signature, so a
            // 0.4.0 vCon writes an empty protected header as empty text.
            let mut empty = object.clone();
            empty["signatures"][0]["protected"] = json!("");
            assert_eq!(
                keys_of(&[&signer]).verify(&empty),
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
            assert_eq!(trusted.verify(&object), Err(Failure::Malformed), "{case}");
            assert_eq!(
                Policy::default().assess(
                    Value::Object(object).to_string().as_bytes(),
                    false,
                    1 << 20
                ),
                Ok(None),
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
            trusted.verify(&jws(VCON, vec![good.clone()])),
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
                trusted.verify(&jws(VCON, vec![changed])),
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
                trusted.verify(&jws(VCON, vec![made.clone()])),
                Ok("k1".to_owned()),
                "{}: as signed",
                signer.alg
            );
            for claim in claims {
                let mut changed = made.clone();
                changed["header"] = header(claim);
                assert_eq!(
                    trusted.verify(&jws(VCON, vec![changed])),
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
            keys_of(&[&es]).verify(&object),
            Err(Failure::UnknownKey),
            "no RSA key is trusted"
        );
        assert_eq!(
            keys_of(&[&rs256("k1")]).verify(&object),
            Err(Failure::Mismatch),
            "another RSA key with the same kid"
        );
        let mut changed = object.clone();
        changed.insert("payload".to_owned(), json!(b64(br#"{"uuid":"x"}"#)));
        assert_eq!(
            keys_of(&[&rsa]).verify(&changed),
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
            json!([{"protected": "!!", "header": {}, "signature": "!!"}]),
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
