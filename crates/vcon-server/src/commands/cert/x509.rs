// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The two certificates `cert create` makes, in DER (X.509 v3, RFC 5280): an
//! authority and the certificate it signs. Written here since the encoder the
//! tests use knows ML-DSA only together with AWS-LC, and a build on OpenSSL
//! has no AWS-LC. Everything encoded is this program's own or was checked
//! before; nothing is parsed.

use std::net::IpAddr;

use rustls::pki_types::{AlgorithmIdentifier, alg_id};
use time::OffsetDateTime;
use zeroize::Zeroizing;

use crate::crypto::{self, P256Key, SignatureScheme, SigningKey};

const BOOLEAN: u8 = 0x01;
const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const OID: u8 = 0x06;
const UTF8_STRING: u8 = 0x0c;
const UTC_TIME: u8 = 0x17;
const GENERALIZED_TIME: u8 = 0x18;
const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;

/// One DER item: `tag`, and the contents `parts` one after the other.
fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let len: usize = parts.iter().map(|part| part.len()).sum();
    let mut out = Vec::with_capacity(len + 6);
    out.push(tag);
    if let Ok(short @ 0..0x80) = u8::try_from(len) {
        out.push(short);
    } else {
        let bytes = len.to_be_bytes();
        let start = bytes.iter().position(|b| *b != 0).unwrap_or_default();
        let bytes = &bytes[start..];
        out.push(0x80 | u8::try_from(bytes.len()).expect("a usize has 8 bytes"));
        out.extend_from_slice(bytes);
    }
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

/// A BIT STRING of whole bytes.
fn bits(bytes: &[u8]) -> Vec<u8> {
    der(BIT_STRING, &[&[0], bytes])
}

/// The private key of a certificate.
pub(super) enum Key {
    /// ECDSA on P-256, which signs with SHA-256.
    P256(P256Key),
    /// ML-DSA (FIPS 204), and the seed that is its private key.
    MlDsa {
        scheme: SignatureScheme,
        key: SigningKey,
        seed: Zeroizing<[u8; 32]>,
    },
}

impl Key {
    /// A new key.
    pub(super) fn p256() -> Key {
        Key::P256(P256Key::generate())
    }

    /// A new key of the ML-DSA set `scheme`.
    pub(super) fn ml_dsa(scheme: SignatureScheme) -> Key {
        let mut seed = Zeroizing::new([0; 32]);
        crypto::random(&mut *seed);
        Key::MlDsa {
            scheme,
            key: SigningKey::from_seed(scheme, &seed),
            seed,
        }
    }

    fn public(&self) -> &[u8] {
        match self {
            Key::P256(key) => key.public(),
            Key::MlDsa { key, .. } => key.public(),
        }
    }

    fn sign(&self, message: &[u8]) -> Vec<u8> {
        match self {
            Key::P256(key) => key.sign(message),
            Key::MlDsa { key, .. } => key.sign(message),
        }
    }

    /// The algorithm of the key, and the one of its signatures: for ML-DSA
    /// they are one (RFC 9881).
    fn algorithms(&self) -> [AlgorithmIdentifier; 2] {
        match self {
            Key::P256(_) => [alg_id::ECDSA_P256, alg_id::ECDSA_SHA256],
            Key::MlDsa { scheme, .. } => match scheme {
                SignatureScheme::MlDsa44 => [alg_id::ML_DSA_44; 2],
                SignatureScheme::MlDsa65 => [alg_id::ML_DSA_65; 2],
                SignatureScheme::MlDsa87 => [alg_id::ML_DSA_87; 2],
                SignatureScheme::Ed25519 => [alg_id::ED25519; 2],
            },
        }
    }

    /// The private key as PKCS #8; that of ML-DSA is its seed (RFC 9881,
    /// section 6).
    pub(super) fn pkcs8(&self) -> Zeroizing<Vec<u8>> {
        match self {
            Key::P256(key) => key.pkcs8(),
            Key::MlDsa { seed, .. } => {
                let [algorithm, _] = self.algorithms();
                let algorithm = der(SEQUENCE, &[algorithm.as_ref()]);
                let seed = Zeroizing::new(der(0x80, &[&seed[..]]));
                let private = Zeroizing::new(der(OCTET_STRING, &[&seed]));
                Zeroizing::new(der(SEQUENCE, &[&[INTEGER, 1, 0], &algorithm, &private]))
            }
        }
    }

    /// The first 20 bytes of the SHA-256 of the public key: its id in the
    /// certificates.
    fn id(&self) -> [u8; 20] {
        *crypto::sha256(self.public())
            .first_chunk()
            .expect("a SHA-256 has 32 bytes")
    }
}

/// A Name of one common name.
fn name(common: &str) -> Vec<u8> {
    let common = der(UTF8_STRING, &[common.as_bytes()]);
    let one = der(SEQUENCE, &[&[OID, 3, 0x55, 0x04, 0x03], &common]);
    der(SEQUENCE, &[&der(SET, &[&one])])
}

/// A Time: of two digits for the year until 2049 (RFC 5280, Validity).
fn time(at: OffsetDateTime) -> Vec<u8> {
    let at = at.to_offset(time::UtcOffset::UTC);
    let rest = format!(
        "{:02}{:02}{:02}{:02}{:02}Z",
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second()
    );
    if (1950..2050).contains(&at.year()) {
        let year = format!("{:02}", at.year() % 100);
        der(UTC_TIME, &[year.as_bytes(), rest.as_bytes()])
    } else {
        let year = format!("{:04}", at.year());
        der(GENERALIZED_TIME, &[year.as_bytes(), rest.as_bytes()])
    }
}

/// An extension of the arc 2.5.29.
fn extension(id: u8, critical: bool, value: &[u8]) -> Vec<u8> {
    let critical: &[u8] = if critical { &[BOOLEAN, 1, 0xff] } else { &[] };
    let value = der(OCTET_STRING, &[value]);
    der(SEQUENCE, &[&[OID, 3, 0x55, 0x1d, id], critical, &value])
}

/// When a certificate is good.
#[derive(Clone, Copy)]
pub(super) struct Validity {
    pub(super) from: OffsetDateTime,
    pub(super) until: OffsetDateTime,
}

/// The certificate of `key` for the subject `subject`, with `extensions`,
/// issued by `issuer` and signed with `by`.
fn signed(
    (subject, key): (&str, &Key),
    extensions: &[Vec<u8>],
    validity: Validity,
    (issuer, by): (&str, &Key),
) -> Vec<u8> {
    let [_, signature] = by.algorithms();
    let signature = der(SEQUENCE, &[signature.as_ref()]);
    // Positive, and 16 of the 20 bytes RFC 5280 allows.
    let mut serial = crypto::random_bytes::<16>();
    serial[0] = serial[0] & 0x7f | 0x40;
    let [algorithm, _] = key.algorithms();
    let spki = der(
        SEQUENCE,
        &[&der(SEQUENCE, &[algorithm.as_ref()]), &bits(key.public())],
    );
    let key_id = extension(0x0e, false, &der(OCTET_STRING, &[&key.id()]));
    let extensions = der(SEQUENCE, &[&extensions.concat(), &key_id]);
    let tbs = der(
        SEQUENCE,
        &[
            // Version 3.
            &[0xa0, 3, INTEGER, 1, 2],
            &der(INTEGER, &[&serial]),
            &signature,
            &name(issuer),
            &der(SEQUENCE, &[&time(validity.from), &time(validity.until)]),
            &name(subject),
            &spki,
            &der(0xa3, &[&extensions]),
        ],
    );
    let proof = bits(&by.sign(&tbs));
    der(SEQUENCE, &[&tbs, &signature, &proof])
}

const BASIC_CONSTRAINTS: u8 = 0x13;
const KEY_USAGE: u8 = 0x0f;
const EXTENDED_KEY_USAGE: u8 = 0x25;
const SUBJECT_ALT_NAME: u8 = 0x11;
const AUTHORITY_KEY_ID: u8 = 0x23;

/// The certificate of an authority named `common`, signed with its own `key`:
/// it signs certificates of servers and no other authority.
pub(super) fn authority(common: &str, key: &Key, validity: Validity) -> Vec<u8> {
    let extensions = [
        // cA true, pathLenConstraint 0.
        extension(
            BASIC_CONSTRAINTS,
            true,
            &der(SEQUENCE, &[&[BOOLEAN, 1, 0xff, INTEGER, 1, 0]]),
        ),
        // keyCertSign.
        extension(KEY_USAGE, true, &[BIT_STRING, 2, 2, 0x04]),
    ];
    signed((common, key), &extensions, validity, (common, key))
}

/// The certificate of the server `names` with `key`, signed by the authority
/// `by`. Each name is an IP address or a DNS name in lower case.
pub(super) fn server(
    (common, names): (&str, &[String]),
    key: &Key,
    validity: Validity,
    by: (&str, &Key),
) -> Vec<u8> {
    let names: Vec<u8> = names
        .iter()
        .flat_map(|name| match name.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => der(0x87, &[&ip.octets()]),
            Ok(IpAddr::V6(ip)) => der(0x87, &[&ip.octets()]),
            Err(_) => der(0x82, &[name.as_bytes()]),
        })
        .collect();
    // serverAuth, 1.3.6.1.5.5.7.3.1.
    let server_auth = [OID, 8, 0x2b, 6, 1, 5, 5, 7, 3, 1];
    // OpenSSL prints them in this order: getting started shows the first two.
    let extensions = [
        extension(SUBJECT_ALT_NAME, false, &der(SEQUENCE, &[&names])),
        extension(BASIC_CONSTRAINTS, true, &der(SEQUENCE, &[])),
        // digitalSignature.
        extension(KEY_USAGE, true, &[BIT_STRING, 2, 7, 0x80]),
        extension(EXTENDED_KEY_USAGE, false, &der(SEQUENCE, &[&server_auth])),
        extension(
            AUTHORITY_KEY_ID,
            false,
            &der(SEQUENCE, &[&der(0x80, &[&by.1.id()])]),
        ),
    ];
    signed((common, key), &extensions, validity, by)
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::{der, time};

    #[test]
    fn a_length_is_in_the_fewest_bytes() {
        for (len, head) in [
            (0, &[4, 0][..]),
            (127, &[4, 0x7f]),
            (128, &[4, 0x81, 0x80]),
            (255, &[4, 0x81, 0xff]),
            (256, &[4, 0x82, 1, 0]),
            (70_000, &[4, 0x83, 1, 0x11, 0x70]),
        ] {
            let item = der(4, &[&vec![7; len]]);
            assert_eq!(&item[..head.len()], head, "{len} bytes");
            assert_eq!(item.len(), head.len() + len, "{len} bytes and no more");
        }
    }

    #[test]
    fn a_time_has_four_digits_for_the_year_from_2050_on() {
        assert_eq!(
            time(datetime!(2049-12-31 23:59:59 UTC)),
            b"\x17\x0d491231235959Z",
            "UTCTime"
        );
        assert_eq!(
            time(datetime!(2050-01-01 01:00:00 +1)),
            b"\x18\x0f20500101000000Z",
            "GeneralizedTime, in UTC"
        );
    }
}
