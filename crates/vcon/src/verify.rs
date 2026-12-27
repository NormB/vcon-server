// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Verifying the signatures of a signed (JWS) vCon with keys the caller
//! trusts. [`crate::read`] says whether a signed vCon keeps the rules of
//! its version; this module says whether one of its signatures was made by
//! a trusted key.
//!
//! The keys are a JWK Set (RFC 7517) of public keys, each used with one
//! algorithm:
//!
//! | `kty` | the key | `alg` | the standard |
//! |---|---|---|---|
//! | `RSA` | 2048 to 8192 bits | `RS256` | RFC 7518 |
//! | `EC` | `crv` `P-256` or `P-384` | `ES256`, `ES384` | RFC 7518 |
//! | `OKP` | `crv` `Ed25519` | `EdDSA` | RFC 8037 |
//! | `AKP` | `alg` `ML-DSA-44`, `ML-DSA-65` or `ML-DSA-87` | the same | RFC 9964, FIPS 204 |
//!
//! ML-DSA is post-quantum; the others are not. A signature whose header
//! names any other algorithm, `none` included, never verifies.
//!
//! A signature is read as draft-ietf-vcon-vcon-core-05 writes it (6.2.1,
//! 6.2.2): it has a `header` and a `signature`; it has a `protected` member
//! exactly when its JWS Protected Header is not empty; `alg` is in either
//! header, and no name is in both. A trusted key is used with its own
//! algorithm only, so an `alg` read from `header`, which the signature does
//! not cover, selects among the trusted keys and can do no more.
//!
//! A signature whose `crit` names an extension never verifies, since this
//! module knows none (RFC 7515, section 4.1.11); nor does one whose `crit`
//! is not as that section says.
//!
//! Each signature is judged alone: one with an algorithm or an extension
//! that is not known here takes nothing from another that verifies.
//!
//! The certificates a signature names (`x5c`, `x5u`) are not judged: the
//! keys are the caller's. A signature should name its key with `kid`. For one
//! that does not, the trusted key found in its first `x5c` certificate is
//! tried first, and then the others of its algorithm. Each try is a hash of
//! the whole payload, so a vCon gets at most [`MAX_KEYS_TRIED`] beyond the
//! first of each signature.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Map, Value};

use crate::crypto::{self, MlDsaSet, PublicKey};
use crate::jose::{self, Crit};
use crate::read::{MAX_CRIT_NAMES, MAX_SIGNATURES, json_memory};

/// The most trusted keys tried on the signatures of one vCon, the first of
/// each signature not counted. A signature that names its key with `kid`, or
/// whose certificate is of a trusted key, needs no other, so only a vCon
/// whose signatures do neither can reach it: 64 is one such signature for 65
/// keys of its algorithm.
pub const MAX_KEYS_TRIED: usize = 64;

/// The longest `x5c` certificate, in base64, that is searched for a trusted
/// key. One for ML-DSA-87, the longest there is, takes about 10,000.
const CERTIFICATE_MOST: usize = 16 * 1024;

/// Why no signature of a signed vCon verified, from the least to the most
/// telling: the first reason found for each signature is kept, and the
/// last in this order is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Failure {
    /// The signed body is not a well-formed JWS with a signature to check.
    Malformed,
    /// It has this many signatures, more than [`MAX_SIGNATURES`]. None was
    /// checked.
    TooManySignatures(usize),
    /// A signature's `crit` is not as RFC 7515 (section 4.1.11) says: it is
    /// outside the protected header, not a list of names, empty, names one
    /// twice, or names a parameter that RFC 7515 defines or that is in
    /// neither header.
    MalformedCrit,
    /// A signature's `crit` lists this many names, more than
    /// [`MAX_CRIT_NAMES`].
    TooManyCritNames(usize),
    /// Every signature names an algorithm this module does not check.
    UnsupportedAlg,
    /// A signature's `crit` names an extension, and none is known here.
    UnknownCrit,
    /// A signature names an algorithm the keys were told not to allow
    /// ([`TrustedKeys::allowing`]).
    AlgNotAllowed,
    /// No trusted key has the signature's `kid` and algorithm.
    UnknownKey,
    /// A trusted key was tried and the signature is not its own.
    Mismatch,
    /// Trusted keys of the signature's algorithm were left untried, after
    /// [`MAX_KEYS_TRIED`]: it does not say which key made it.
    KeysUntried,
}

impl fmt::Display for Failure {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str(match self {
            Failure::TooManySignatures(count) => {
                return write!(
                    to,
                    "it has {count} signatures, and at most {MAX_SIGNATURES} are checked"
                );
            }
            Failure::TooManyCritNames(count) => {
                return write!(
                    to,
                    "the signature's crit lists {count} names, and at most {MAX_CRIT_NAMES} are \
                     read"
                );
            }
            Failure::KeysUntried => {
                return write!(
                    to,
                    "the signature names no key with kid, and more than {MAX_KEYS_TRIED} other \
                     trusted keys would have to be tried"
                );
            }
            Failure::Malformed => "not a JWS with a signature that can be read",
            Failure::MalformedCrit => "the signature's crit is not as RFC 7515 says",
            Failure::UnknownCrit => {
                "the signature's crit names an extension that is not known here"
            }
            Failure::UnsupportedAlg => "no signature names an algorithm that is checked",
            Failure::AlgNotAllowed => "the signature's algorithm is not allowed",
            Failure::UnknownKey => "no trusted key has the signature's kid and algorithm",
            Failure::Mismatch => "the signature is not by the trusted key it names",
        })
    }
}

impl std::error::Error for Failure {}

/// Why a JWK Set cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyError(String);

impl fmt::Display for KeyError {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str(&self.0)
    }
}

impl std::error::Error for KeyError {}

/// A signature algorithm of a JWS, by its JOSE name.
///
/// # Examples
///
/// ```
/// use vcon::verify::Algorithm;
///
/// let chosen = Algorithm::named("ML-DSA-65").expect("an algorithm of RFC 9964");
/// assert!(chosen.is_post_quantum(), "ML-DSA is");
/// assert_eq!(Algorithm::named("none"), None, "never an algorithm");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Algorithm {
    /// RSASSA-PKCS1-v1_5 with SHA-256 (RFC 7518, section 3.3).
    Rs256,
    /// ECDSA on P-256 with SHA-256 (RFC 7518, section 3.4).
    Es256,
    /// ECDSA on P-384 with SHA-384 (RFC 7518, section 3.4).
    Es384,
    /// Ed25519 (RFC 8037, section 3.1).
    EdDsa,
    /// ML-DSA-44 (FIPS 204, RFC 9964): security category 2.
    MlDsa44,
    /// ML-DSA-65 (FIPS 204, RFC 9964): security category 3.
    MlDsa65,
    /// ML-DSA-87 (FIPS 204, RFC 9964): security category 5.
    MlDsa87,
}

impl Algorithm {
    /// Every algorithm this module verifies.
    pub const ALL: &'static [Algorithm] = &[
        Algorithm::Rs256,
        Algorithm::Es256,
        Algorithm::Es384,
        Algorithm::EdDsa,
        Algorithm::MlDsa44,
        Algorithm::MlDsa65,
        Algorithm::MlDsa87,
    ];

    /// Its JWS `alg`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Algorithm::Rs256 => "RS256",
            Algorithm::Es256 => "ES256",
            Algorithm::Es384 => "ES384",
            Algorithm::EdDsa => "EdDSA",
            Algorithm::MlDsa44 => MlDsaSet::MlDsa44.name(),
            Algorithm::MlDsa65 => MlDsaSet::MlDsa65.name(),
            Algorithm::MlDsa87 => MlDsaSet::MlDsa87.name(),
        }
    }

    /// The algorithm whose JWS `alg` is `name`, which is compared exactly.
    #[must_use]
    pub fn named(name: &str) -> Option<Algorithm> {
        Self::ALL.iter().copied().find(|alg| alg.name() == name)
    }

    /// Whether it is made to resist a quantum computer (FIPS 204).
    #[must_use]
    pub const fn is_post_quantum(self) -> bool {
        self.ml_dsa().is_some()
    }

    const fn ml_dsa(self) -> Option<MlDsaSet> {
        match self {
            Algorithm::MlDsa44 => Some(MlDsaSet::MlDsa44),
            Algorithm::MlDsa65 => Some(MlDsaSet::MlDsa65),
            Algorithm::MlDsa87 => Some(MlDsaSet::MlDsa87),
            _ => None,
        }
    }
}

/// Writes [`Algorithm::name`].
impl fmt::Display for Algorithm {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str(self.name())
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
    /// The uncompressed point of an `EC` key, the 32 bytes of an `Ed25519`
    /// key, or the bytes of an ML-DSA key as FIPS 204 encodes them.
    Raw(Vec<u8>),
}

/// One trusted public key.
#[derive(Debug, Clone)]
struct Trusted {
    kid: Option<String>,
    alg: Algorithm,
    public: Public,
}

impl Trusted {
    /// Whether `proof` is this key's signature of `input`, with the key's
    /// own algorithm.
    fn signed(&self, input: &[u8], proof: &[u8]) -> bool {
        let key = match (&self.public, self.alg) {
            (Public::Rsa { n, e }, Algorithm::Rs256) => PublicKey::Rs256 { n, e },
            (Public::Raw(key), Algorithm::Es256) => PublicKey::Es256(key),
            (Public::Raw(key), Algorithm::Es384) => PublicKey::Es384(key),
            (Public::Raw(key), Algorithm::EdDsa) => PublicKey::Ed25519(key),
            (Public::Raw(key), alg) => match alg.ml_dsa() {
                Some(set) => PublicKey::MlDsa(set, key),
                // `trusted` pairs each algorithm with its own kind of key.
                None => return false,
            },
            (Public::Rsa { .. }, _) => return false,
        };
        crypto::verify(key, input, proof)
    }

    /// Whether `certificate`, in DER, holds this key: a certificate has the
    /// bytes of its public key in one piece. It proves nothing, and says
    /// which key to try first.
    fn is_in(&self, certificate: &[u8]) -> bool {
        let (Public::Rsa { n: key, .. } | Public::Raw(key)) = &self.public;
        certificate.windows(key.len()).any(|part| part == key)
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
                json_memory(&bytes, crate::jose::HEADER_MEMORY)?;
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

    /// The certificate of the signer, the first of `x5c` (RFC 7515, section
    /// 4.1.6), in DER. None when there is none of up to
    /// [`CERTIFICATE_MOST`].
    fn certificate(&self) -> Option<Vec<u8>> {
        let text = self.get("x5c")?.get(0)?.as_str()?;
        (text.len() <= CERTIFICATE_MOST)
            .then(|| STANDARD.decode(text).ok())
            .flatten()
    }
}

/// The signature that verified, as [`TrustedKeys::verify`] found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    index: usize,
    kid: String,
    algorithm: Algorithm,
}

impl Verified {
    /// Its place in `signatures`, from 0.
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// The `kid` of the trusted key that made it, empty when the key has
    /// none.
    #[must_use]
    pub fn kid(&self) -> &str {
        &self.kid
    }

    /// The algorithm it was made with.
    #[must_use]
    pub const fn algorithm(&self) -> Algorithm {
        self.algorithm
    }
}

/// The public keys whose signatures count.
///
/// # Examples
///
/// ```
/// use vcon::verify::{Algorithm, TrustedKeys};
///
/// let keys = TrustedKeys::from_jwks(
///     r#"{"keys": [{"kty": "OKP", "crv": "Ed25519", "kid": "k1",
///         "x": "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"}]}"#,
/// )
/// .expect("the key of RFC 8037, appendix A.2");
/// assert_eq!(keys.len(), 1, "one key");
///
/// // With ML-DSA alone allowed, an Ed25519 key is of no use.
/// let refused = keys.allowing(&[Algorithm::MlDsa65]).expect_err("EdDSA");
/// assert!(refused.to_string().contains("EdDSA"), "it names the algorithm");
/// ```
#[derive(Debug, Clone, Default)]
pub struct TrustedKeys {
    keys: Vec<Trusted>,
    /// The algorithms allowed; None allows all.
    allowed: Option<Vec<Algorithm>>,
}

impl TrustedKeys {
    /// Reads a JWK Set.
    ///
    /// # Errors
    ///
    /// A [`KeyError`] when the text is not a JSON object with a non-empty
    /// `keys` array, or a key is not an `RSA` key of 2048 to 8192 bits, an
    /// `EC` key on `P-256` or `P-384`, an `OKP` key on `Ed25519` or an
    /// `AKP` key of ML-DSA, has a modulus, exponent, coordinate or `pub`
    /// that cannot be used, or names with `alg` an algorithm it is not for.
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
        Ok(TrustedKeys {
            keys,
            allowed: None,
        })
    }

    /// The same keys, with only the algorithms of `allowed`: a signature by
    /// any other is refused as [`Failure::AlgNotAllowed`], whoever made it.
    ///
    /// # Errors
    ///
    /// A [`KeyError`] when `allowed` is empty, or a key is for an algorithm
    /// it does not have: that key could never verify anything.
    pub fn allowing(mut self, allowed: &[Algorithm]) -> Result<TrustedKeys, KeyError> {
        if allowed.is_empty() {
            return Err(KeyError("no algorithm is allowed".to_owned()));
        }
        if let Some((at, key)) = self
            .keys
            .iter()
            .enumerate()
            .find(|(_, key)| !allowed.contains(&key.alg))
        {
            return Err(KeyError(format!(
                "key {}: is for {}, which is not allowed",
                at + 1,
                key.alg
            )));
        }
        self.allowed = Some(allowed.to_vec());
        Ok(self)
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
    /// serialization, and answers the first one a trusted key made. Only
    /// the outermost layer is checked. Of a JWS with more than
    /// [`MAX_SIGNATURES`] none is checked, and no more than
    /// [`MAX_KEYS_TRIED`] keys beyond the first of each are tried.
    ///
    /// # Errors
    ///
    /// The [`Failure`] that tells most why no signature verified.
    pub fn verify(&self, jws: &Map<String, Value>) -> Result<Verified, Failure> {
        let (Some(Value::String(payload)), Some(Value::Array(signatures))) =
            (jws.get("payload"), jws.get("signatures"))
        else {
            return Err(Failure::Malformed);
        };
        if signatures.len() > MAX_SIGNATURES {
            return Err(Failure::TooManySignatures(signatures.len()));
        }
        let mut worst = Failure::Malformed;
        let mut tries = MAX_KEYS_TRIED;
        for (index, signature) in signatures.iter().enumerate() {
            match self.check(signature, payload, &mut tries) {
                Ok(key) => {
                    return Ok(Verified {
                        index,
                        kid: key.kid.clone().unwrap_or_default(),
                        algorithm: key.alg,
                    });
                }
                Err(failure) => worst = worst.max(failure),
            }
        }
        Err(worst)
    }

    /// One signature of the JWS whose payload is `payload`, as written.
    /// The algorithm and `kid` are read from the protected header, which
    /// the signature covers, or else from `header` (core-05 6.2.2). With no
    /// `protected` member the signing input starts with an empty protected
    /// part (RFC 7515, section 5.1). `tries` is how many keys may be tried
    /// beyond the first, and what is left of them after.
    fn check(
        &self,
        signature: &Value,
        payload: &str,
        tries: &mut usize,
    ) -> Result<&Trusted, Failure> {
        let object = signature.as_object().ok_or(Failure::Malformed)?;
        let headers = Headers::of(object).ok_or(Failure::Malformed)?;
        jose::crit(&headers.protected, &[headers.header], jose::JWS_PARAMETERS).map_err(|why| {
            match why {
                Crit::Malformed => Failure::MalformedCrit,
                Crit::TooMany(count) => Failure::TooManyCritNames(count),
                Crit::Unknown => Failure::UnknownCrit,
            }
        })?;
        let Some(Value::String(name)) = headers.get("alg") else {
            return Err(Failure::Malformed);
        };
        let proof = match object.get("signature") {
            Some(Value::String(text)) => URL_SAFE_NO_PAD
                .decode(text)
                .map_err(|_| Failure::Malformed)?,
            _ => return Err(Failure::Malformed),
        };
        let alg = Algorithm::named(name).ok_or(Failure::UnsupportedAlg)?;
        if let Some(allowed) = &self.allowed
            && !allowed.contains(&alg)
        {
            return Err(Failure::AlgNotAllowed);
        }
        let kid = headers.get("kid").and_then(Value::as_str);
        let candidates = || {
            self.keys.iter().filter(move |k| {
                k.alg == alg && kid.is_none_or(|wanted| k.kid.as_deref() == Some(wanted))
            })
        };
        // The key of the signer's certificate, when more than one is left.
        let certified = candidates()
            .nth(1)
            .and_then(|_| headers.certificate())
            .and_then(|certificate| candidates().find(|k| k.is_in(&certificate)));
        let others =
            candidates().filter(|k| !certified.is_some_and(|first| std::ptr::eq(first, *k)));
        // As long as the payload, so made only once a key is there to use it.
        let mut input = None;
        for key in certified.into_iter().chain(others) {
            if input.is_some() {
                *tries = tries.checked_sub(1).ok_or(Failure::KeysUntried)?;
            }
            let input = input.get_or_insert_with(|| format!("{}.{payload}", headers.encoded));
            if key.signed(input.as_bytes(), &proof) {
                return Ok(key);
            }
        }
        Err(if input.is_some() {
            Failure::Mismatch
        } else {
            Failure::UnknownKey
        })
    }
}

/// What the headers of one signature say of its signer. Nothing is
/// verified: it is a claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claimed {
    kid: String,
    alg: String,
}

impl Claimed {
    /// The `kid`, empty when neither header has one as text.
    #[must_use]
    pub fn kid(&self) -> &str {
        &self.kid
    }

    /// The `alg` as written, empty when neither header has one as text.
    #[must_use]
    pub fn alg(&self) -> &str {
        &self.alg
    }
}

/// What signature `index` (from 0) of `jws` claims, read from its protected
/// header or else from `header`. None when there is no such signature or
/// its headers cannot be read.
#[must_use]
pub fn claimed(jws: &Map<String, Value>, index: usize) -> Option<Claimed> {
    let signature = jws.get("signatures")?.as_array()?.get(index)?.as_object()?;
    let headers = Headers::of(signature)?;
    let field = |name: &str| {
        let value = headers.get(name).and_then(Value::as_str);
        value.unwrap_or_default().to_owned()
    };
    Some(Claimed {
        kid: field("kid"),
        alg: field("alg"),
    })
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
        (Some("RSA"), _) => (Algorithm::Rs256, rsa(octets("n")?, octets("e")?)?),
        (Some("EC"), Some("P-256")) => (Algorithm::Es256, point(&octets, 32)?),
        (Some("EC"), Some("P-384")) => (Algorithm::Es384, point(&octets, 48)?),
        (Some("OKP"), Some("Ed25519")) => {
            let key = coordinate(&octets, "x", 32)?;
            if !is_strong_ed25519(&key) {
                return Err(
                    "has an `x` of small order, or not in its one form, that no Ed25519 key has"
                        .to_owned(),
                );
            }
            (Algorithm::EdDsa, Public::Raw(key))
        }
        // RFC 9964, section 3: `alg` is required and says which key it is.
        (Some("AKP"), _) => {
            let (alg, set) = text("alg")
                .and_then(Algorithm::named)
                .and_then(|alg| Some((alg, alg.ml_dsa()?)))
                .ok_or("is an AKP key whose `alg` is not ML-DSA-44, ML-DSA-65 or ML-DSA-87")?;
            let key = coordinate(&octets, "pub", set.public_len())?;
            (alg, Public::Raw(key))
        }
        _ => {
            return Err(
                "is not an RSA key, an EC key on P-256 or P-384, an OKP key on Ed25519 or an \
                 AKP key of ML-DSA"
                    .to_owned(),
            );
        }
    };
    if let Some(named) = jwk.get("alg")
        && named.as_str().and_then(Algorithm::named) != Some(alg)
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
            "has a `{member}` of {} bytes, not {size}",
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
    Ok(Public::Raw(point))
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
mod tests;
