// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server jwk`: the public key in a PEM file as a JSON Web Key, in the
//! JWK Set (RFC 7517) that `signatures.trusted_keys` names. OpenSSL and the
//! programs that sign vCons give keys and certificates as PEM.
//!
//! A certificate is only the envelope of its key here: its names, dates and
//! issuer are not looked at, as the server looks at none of them when it
//! checks a vCon.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rustls::pki_types::pem::{PemObject as _, SectionKind};
use rustls::pki_types::{
    PrivateKeyDer, PrivatePkcs1KeyDer, PrivatePkcs8KeyDer, PrivateSec1KeyDer, alg_id,
};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::signature::TrustedKeys;
use crate::tls::{certificate_spki, der_tlv};

/// What `jwk` is asked to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The PEM files, each with one key.
    pub files: Vec<PathBuf>,
    /// The `kid` of the one key, in place of its thumbprint.
    pub kid: Option<String>,
}

/// The members of a JWK that RFC 7638 takes for the thumbprint of its kind
/// of key, in the order it takes them.
type Members = BTreeMap<&'static str, String>;

/// Prints the public keys of the files as one JWK Set on one line, each with
/// its `alg` and a `kid`: the thumbprint of the key (RFC 7638) unless the
/// request names one.
///
/// # Errors
///
/// The text of why nothing was printed: a file that cannot be read or does
/// not hold one key, a key the server checks no signature with, a `kid` for
/// more than one, or an output that cannot be written.
pub fn print(request: &Request, out: &mut dyn Write) -> Result<(), String> {
    if request.kid.is_some() && request.files.len() > 1 {
        return Err("--kid names one key: give one file".to_owned());
    }
    let keys = request
        .files
        .iter()
        .map(|file| {
            jwk(file, request.kid.as_deref()).map_err(|why| format!("{}: {why}", file.display()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    writeln!(out, "{}", json!({ "keys": keys }))
        .map_err(|e| format!("the output cannot be written: {e}"))
}

/// The key of `file` as a JWK that the server takes.
fn jwk(file: &Path, kid: Option<&str>) -> Result<Value, String> {
    let pem = Zeroizing::new(std::fs::read(file).map_err(|e| format!("cannot be read: {e}"))?);
    let (members, alg) = members(&public_key(&pem)?)?;
    let kid = kid.map_or_else(|| thumbprint(&members), str::to_owned);
    let mut jwk = json!(members);
    jwk["alg"] = alg.into();
    jwk["kid"] = kid.into();
    // The server's own reader has the last word: the size of an RSA key, an
    // Ed25519 key of small order.
    TrustedKeys::from_jwks(&json!({ "keys": [jwk] }).to_string())
        .map_err(|e| format!("the server would refuse this key: {e}"))?;
    Ok(jwk)
}

/// The SubjectPublicKeyInfo of the one key in `pem`: a public key, a
/// certificate's, or that of a private key.
fn public_key(pem: &[u8]) -> Result<Vec<u8>, String> {
    let mut found = Vec::new();
    for section in <(SectionKind, Vec<u8>)>::pem_slice_iter(pem) {
        let (kind, der) = section.map_err(|_| format!("is {}", crate::tls::NOT_PEM))?;
        if matches!(
            kind,
            SectionKind::PublicKey
                | SectionKind::Certificate
                | SectionKind::PrivateKey
                | SectionKind::RsaPrivateKey
                | SectionKind::EcPrivateKey
        ) {
            found.push((kind, der));
        }
    }
    if found.len() > 1 {
        return Err(format!(
            "holds {} keys and certificates, and which one signs cannot be told: give a file \
             with that one alone (of a certificate chain, the first)",
            found.len()
        ));
    }
    let Some((kind, der)) = found.pop() else {
        let encrypted = String::from_utf8_lossy(pem).contains("ENCRYPTED PRIVATE KEY");
        return Err(if encrypted {
            "holds an encrypted private key: give its public key or its certificate".to_owned()
        } else {
            "holds no public key, certificate or private key in PEM".to_owned()
        });
    };
    let private: PrivateKeyDer<'static> = match kind {
        SectionKind::PublicKey => return Ok(der),
        SectionKind::Certificate => {
            return certificate_spki(&der)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| "holds a certificate that cannot be read as X.509".to_owned());
        }
        SectionKind::RsaPrivateKey => PrivatePkcs1KeyDer::from(der).into(),
        SectionKind::EcPrivateKey => PrivateSec1KeyDer::from(der).into(),
        _ => PrivatePkcs8KeyDer::from(der).into(),
    };
    let key = crate::tls::provider()
        .key_provider
        .load_private_key(private)
        .map_err(|e| format!("holds a private key that cannot be read: {e}"))?;
    key.public_key()
        .map(|spki| spki.as_ref().to_vec())
        .ok_or_else(|| "holds a private key whose public key is not known".to_owned())
}

/// The members of the JWK of the key in `spki`, a SubjectPublicKeyInfo in
/// DER (RFC 5280), and the `alg` it is used with.
fn members(spki: &[u8]) -> Result<(Members, &'static str), String> {
    let (algorithm, key) =
        parts(spki).ok_or("holds a public key that is not a SubjectPublicKeyInfo in DER")?;
    let is = |id: rustls::pki_types::AlgorithmIdentifier| id.as_ref() == algorithm;
    let b64 = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes);
    let ml_dsa = [
        (alg_id::ML_DSA_44, "ML-DSA-44"),
        (alg_id::ML_DSA_65, "ML-DSA-65"),
        (alg_id::ML_DSA_87, "ML-DSA-87"),
    ];
    if let Some((_, alg)) = ml_dsa.into_iter().find(|(id, _)| is(*id)) {
        // RFC 9964, section 3.
        let members = [
            ("kty", "AKP".to_owned()),
            ("alg", alg.to_owned()),
            ("pub", b64(key)),
        ];
        return Ok((members.into(), alg));
    }
    if is(alg_id::ED25519) {
        let members = [
            ("kty", "OKP".to_owned()),
            ("crv", "Ed25519".to_owned()),
            ("x", b64(key)),
        ];
        return Ok((members.into(), "EdDSA"));
    }
    for (id, crv, alg) in [
        (alg_id::ECDSA_P256, "P-256", "ES256"),
        (alg_id::ECDSA_P384, "P-384", "ES384"),
    ] {
        if is(id) {
            let Some((0x04, point)) = key.split_first().map(|(form, point)| (*form, point)) else {
                return Err(
                    "holds an EC key whose point is compressed: write it again with openssl ec \
                     -pubin -conv_form uncompressed"
                        .to_owned(),
                );
            };
            let (x, y) = point.split_at(point.len() / 2);
            let members = [
                ("kty", "EC".to_owned()),
                ("crv", crv.to_owned()),
                ("x", b64(x)),
                ("y", b64(y)),
            ];
            return Ok((members.into(), alg));
        }
    }
    if is(alg_id::RSA_ENCRYPTION) {
        let (n, e) = rsa(key).ok_or("holds an RSA key that cannot be read")?;
        let members = [("kty", "RSA".to_owned()), ("n", b64(n)), ("e", b64(e))];
        return Ok((members.into(), "RS256"));
    }
    Err(
        "holds a key that the server checks no signature with: it takes RSA, EC on P-256 or \
         P-384, Ed25519 and ML-DSA"
            .to_owned(),
    )
}

/// The AlgorithmIdentifier's contents and the key's octets.
fn parts(spki: &[u8]) -> Option<(&[u8], &[u8])> {
    const SEQUENCE: u8 = 0x30;
    const BIT_STRING: u8 = 0x03;
    let (SEQUENCE, spki, _) = der_tlv(spki)? else {
        return None;
    };
    let (SEQUENCE, algorithm, rest) = der_tlv(spki)? else {
        return None;
    };
    let (BIT_STRING, bits, _) = der_tlv(rest)? else {
        return None;
    };
    // The first octet counts the unused bits: none in a key.
    match bits.split_first()? {
        (0, key) => Some((algorithm, key)),
        _ => None,
    }
}

/// The modulus and the exponent of an RSAPublicKey (RFC 8017), each without
/// the zero that DER puts before a high bit.
fn rsa(key: &[u8]) -> Option<(&[u8], &[u8])> {
    const SEQUENCE: u8 = 0x30;
    const INTEGER: u8 = 0x02;
    let (SEQUENCE, numbers, _) = der_tlv(key)? else {
        return None;
    };
    let (INTEGER, n, rest) = der_tlv(numbers)? else {
        return None;
    };
    let (INTEGER, e, _) = der_tlv(rest)? else {
        return None;
    };
    let bare = |number: &'_ [u8]| usize::from(number.first() == Some(&0));
    Some((&n[bare(n)..], &e[bare(e)..]))
}

/// The JWK thumbprint with SHA-256 (RFC 7638): over the members alone, in
/// their order, with no white space.
fn thumbprint(members: &Members) -> String {
    URL_SAFE_NO_PAD.encode(crate::crypto::sha256(json!(members).to_string().as_bytes()))
}

#[cfg(test)]
#[path = "jwk_tests.rs"]
mod tests;
