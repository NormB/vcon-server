// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The signature of a signed (JWS) vCon, checked against keys the operator
//! trusts. The server stores a signed vCon exactly as received; this module
//! only says whether one of its signatures was made by a trusted key. The
//! keys, the algorithms and the reading of a signature are the `vcon`
//! crate's ([`vcon::verify`]).

use std::io::Read;

use serde_json::{Map, Value};
use vcon::verify;
pub use vcon::verify::{Algorithm, Failure, KeyError, TrustedKeys};

use crate::audit::chain::{Check, Signer};

/// What the server requires of the signature of a vCon it is asked to
/// store.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    /// Whether a signed vCon is refused unless a trusted key signed it
    /// (`signatures.require`).
    pub require: bool,
    /// Whether an unsigned vCon is refused (`signatures.refuse_unsigned`),
    /// which the configuration takes with [`Policy::require`] only.
    pub refuse_unsigned: bool,
    /// The keys that count (`signatures.trusted_keys`), and the algorithms
    /// they may use (`signatures.algorithms`).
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
        let checked = self.checking().then(|| self.keys.verify(&jws));
        let at = match &checked {
            Some(Ok(verified)) => verified.index(),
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
        let cut = |text: &str, most| text.chars().take(most).collect();
        Ok(verify::claimed(&jws, at).map(|claimed| Signer {
            kid: cut(claimed.kid(), KID_MOST),
            alg: cut(claimed.alg(), ALG_MOST),
            check,
        }))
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

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use serde_json::json;

    fn b64(bytes: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }

    const VCON: &str = r#"{"vcon": "0.4.0", "uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2026-01-01T00:00:00Z"}"#;

    /// An ES256 key, whose `kid` is `kid`.
    struct Key {
        pair: EcdsaKeyPair,
        kid: &'static str,
    }

    impl Key {
        fn new(kid: &'static str) -> Key {
            let pair = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).expect("generate");
            Key { pair, kid }
        }

        fn trusted(&self) -> TrustedKeys {
            let point = self.pair.public_key().as_ref();
            let jwk = json!({"kty": "EC", "crv": "P-256", "kid": self.kid,
                "x": b64(&point[1..33]), "y": b64(&point[33..])});
            TrustedKeys::from_jwks(&json!({"keys": [jwk]}).to_string()).expect("a key set")
        }

        /// One signature of [`VCON`] with the protected header `header`.
        fn signature(&self, header: &Value) -> Value {
            let protected = b64(header.to_string().as_bytes());
            let input = format!("{protected}.{}", b64(VCON.as_bytes()));
            let proof = self.pair.sign(&SystemRandom::new(), input.as_bytes());
            json!({"protected": protected, "signature": b64(proof.expect("sign").as_ref()),
                "header": {"x5u": "https://example.com/chain.pem"}})
        }

        /// The headers of its own signature.
        fn header(&self) -> Value {
            json!({"alg": "ES256", "kid": self.kid})
        }
    }

    /// The signed vCon with `signatures`, as sent.
    fn body(signatures: &[Value]) -> String {
        json!({"payload": b64(VCON.as_bytes()), "signatures": signatures}).to_string()
    }

    fn policy(key: &Key, require: bool) -> Policy {
        Policy {
            require,
            keys: key.trusted(),
            ..Policy::default()
        }
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(bytes).expect("write");
        z.finish().expect("finish")
    }

    fn signer(kid: &str, check: Option<Check>) -> Option<Signer> {
        Some(Signer {
            kid: kid.to_owned(),
            alg: "ES256".to_owned(),
            check,
        })
    }

    #[test]
    fn a_body_is_checked_as_received_or_inflated() {
        let key = Key::new("k1");
        let body = body(&[key.signature(&key.header())]);
        let policy = policy(&key, true);
        let verified = Ok(signer("k1", Some(Check::Verified)));
        assert_eq!(
            policy.assess(body.as_bytes(), false, 1 << 20),
            verified,
            "plain"
        );
        let with_bom = [b"\xEF\xBB\xBF".as_slice(), body.as_bytes()].concat();
        assert_eq!(
            policy.assess(&with_bom, false, 1 << 20),
            verified,
            "a byte order mark"
        );
        assert_eq!(
            policy.assess(&gzip(body.as_bytes()), true, 1 << 20),
            verified,
            "gzip"
        );
    }

    #[test]
    fn a_body_that_cannot_be_read_does_not_verify() {
        let key = Key::new("k1");
        let body = body(&[key.signature(&key.header())]);
        let policy = policy(&key, true);
        for (what, sent, limit) in [
            ("inflates past the limit", gzip(body.as_bytes()), 10),
            ("bad gzip", b"not gzip".to_vec(), 1 << 20),
        ] {
            assert_eq!(
                policy.assess(&sent, true, limit),
                Err(Failure::Malformed),
                "{what}"
            );
        }
        assert_eq!(
            policy.assess(b"[1]", false, 1 << 20),
            Err(Failure::Malformed),
            "not an object"
        );
    }

    #[test]
    fn a_body_may_inflate_to_the_limit_and_no_further() {
        let key = Key::new("k1");
        let policy = policy(&key, true);
        let body = body(&[key.signature(&key.header())]);
        let limit = body.len() as u64;
        assert_eq!(
            policy.assess(&gzip(body.as_bytes()), true, limit),
            Ok(signer("k1", Some(Check::Verified))),
            "a body of exactly the limit is read"
        );
        // White space after it: what is cut off would still be JSON.
        let longer = format!("{body}  ");
        assert_eq!(
            policy.assess(&gzip(longer.as_bytes()), true, limit),
            Err(Failure::Malformed),
            "a longer one is refused, not cut"
        );
    }

    #[test]
    fn a_policy_that_checks_nothing_claims_the_first_signature_unchecked() {
        let key = Key::new("k1");
        let policy = Policy::default();
        assert!(!policy.checking(), "no keys and no requirement");
        assert_eq!(
            policy.assess(
                body(&[key.signature(&key.header())]).as_bytes(),
                false,
                1 << 20
            ),
            Ok(signer("k1", None)),
            "the claim, with no check"
        );
    }

    #[test]
    fn trusted_keys_without_a_requirement_say_unverified_and_refuse_nothing() {
        let (trusted, stranger) = (Key::new("k1"), Key::new("k9"));
        let policy = policy(&trusted, false);
        assert!(policy.checking(), "a trusted key is enough to check");
        let sent = body(&[stranger.signature(&stranger.header())]);
        assert_eq!(
            policy.assess(sent.as_bytes(), false, 1 << 20),
            Ok(signer("k9", Some(Check::Unverified))),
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
        let (trusted, stranger) = (Key::new("k1"), Key::new("k9"));
        let sent = body(&[
            stranger.signature(&stranger.header()),
            trusted.signature(&trusted.header()),
        ]);
        assert_eq!(
            policy(&trusted, false).assess(sent.as_bytes(), false, 1 << 20),
            Ok(signer("k1", Some(Check::Verified))),
            "the second signature verified, so it is the one named"
        );
    }

    /// The signer claimed by a signature with the protected header `header`.
    fn claimed(header: &Value) -> Signer {
        let sent = body(&[Key::new("k1").signature(header)]);
        Policy::default()
            .assess(sent.as_bytes(), false, 1 << 20)
            .expect("no requirement")
            .expect("a signer")
    }

    #[test]
    fn a_claimed_kid_and_alg_are_cut_to_what_a_record_holds() {
        let long = json!({"alg": "A".repeat(ALG_MOST + 5), "kid": "k".repeat(KID_MOST + 50)});
        let claimed = claimed(&long);
        assert_eq!(claimed.kid.chars().count(), KID_MOST, "kid cut");
        assert_eq!(claimed.alg.chars().count(), ALG_MOST, "alg cut");
    }

    #[test]
    fn a_header_without_kid_or_alg_text_claims_empty_text() {
        let claimed = claimed(&json!({"alg": 5, "kid": ["x"]}));
        assert_eq!(
            (claimed.kid.as_str(), claimed.alg.as_str()),
            ("", ""),
            "header values that are not text are not claimed"
        );
    }
}
