// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The checkpoint payload and its signature. The pinned payload was
//! computed by a separate program written from the design's description
//! of the form; the key and signature are RFC 8032's test 1 (section
//! 7.1).

use aws_lc_rs::digest::{SHA256, digest};

use super::{Payload, PayloadError, SignatureScheme, Signer, key_id, verify_signature};
use crate::audit::chain::{Hash, Log};
use crate::ids::TenantId;

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex digits"))
        .collect()
}

fn sha256(bytes: &[u8]) -> Hash {
    digest(&SHA256, bytes)
        .as_ref()
        .try_into()
        .expect("32 bytes")
}

const RFC_SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
const RFC_PUBLIC: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
const RFC_SIGNATURE: &str = "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
                             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b";

fn seed() -> [u8; 32] {
    unhex(RFC_SEED).try_into().expect("32 bytes")
}

fn payload() -> Payload {
    Payload {
        log: Log::Tenant(TenantId([0x11; 16])),
        deployment: [0x22; 16],
        n: 1000,
        root: sha256(b"root"),
        at: "2026-10-23T12:35:00Z".to_owned(),
        prev: sha256(b"prev"),
        alg: SignatureScheme::Ed25519.byte(),
        key_id: [0x33; 16],
        legacy_max_seq: 41,
        legacy_count: 20,
        legacy_digest: sha256(b"legacy"),
    }
}

/// The pinned payload, one piece per field.
const PINNED: &str = concat!(
    "76636f6e2d7365727665722f61756469742d636865636b706f696e742f3100", // form
    "00",                                                             // kind: tenant
    "11111111111111111111111111111111",                               // tenant
    "22222222222222222222222222222222",                               // deployment
    "00000000000003e8",                                               // n = 1000
    "4813494d137e1631bba301d5acab6e7bb7aa74ce1185d456565ef51d737677b2", // root
    "00000014",                                                       // the time's length
    "323032362d31302d32335431323a33353a30305a",                       // the time
    "84fd9bac333ad79154348296204fa7f8c537a96e08983e5f73b3f5aca8e8edf7", // prev
    "01",                                                             // alg
    "33333333333333333333333333333333",                               // key id
    "0000000000000029",                                               // legacy_max_seq = 41
    "0000000000000014",                                               // legacy_count = 20
    "c49fea7425fa7f8699897a97c159c6690267d9003bb78c53fafa8fc15c325d84", // legacy digest
);

// Success.

#[test]
fn the_payload_bytes_are_the_pinned_bytes() {
    assert_eq!(
        payload().to_bytes(),
        unhex(PINNED),
        "the payload follows design section 3.1"
    );
}

#[test]
fn the_payload_hash_is_the_pinned_hash() {
    assert_eq!(
        payload().hash().to_vec(),
        unhex("48136aaaa8325affc5416ffdb8ce3744c19efc170a5b8ba0e56c8b73d54cb7bf"),
        "the hash is SHA-256 of the payload bytes"
    );
}

#[test]
fn a_payload_read_from_its_bytes_is_the_same_payload() {
    let admin = Payload {
        log: Log::Admin,
        ..payload()
    };
    for p in [payload(), admin] {
        assert_eq!(
            Payload::from_bytes(&p.to_bytes()),
            Ok(p.clone()),
            "bytes and back: {p:?}"
        );
    }
}

#[test]
fn the_rfc_8032_seed_gives_its_public_key() {
    assert_eq!(
        Signer::from_seed(SignatureScheme::Ed25519, &seed())
            .public_key()
            .to_vec(),
        unhex(RFC_PUBLIC),
        "RFC 8032 test 1 public key"
    );
}

#[test]
fn the_rfc_8032_signature_verifies() {
    let public = unhex(RFC_PUBLIC);
    assert!(
        verify_signature(1, &public, b"", &unhex(RFC_SIGNATURE)),
        "RFC 8032 test 1: the signature of the empty message"
    );
}

#[test]
fn a_signed_payload_verifies_with_the_public_key() {
    let signer = Signer::from_seed(SignatureScheme::Ed25519, &seed());
    let p = payload();
    let signature = signer.sign(&p);
    assert!(
        verify_signature(1, signer.public_key(), &p.to_bytes(), &signature),
        "a payload's signature verifies with its signer's public key"
    );
}

#[test]
fn a_key_id_is_the_start_of_a_sha_256_over_the_public_key() {
    let signer = Signer::from_seed(SignatureScheme::Ed25519, &seed());
    let mut bytes = b"vcon-server/audit-key/1\0".to_vec();
    bytes.extend_from_slice(signer.public_key());
    let expected: [u8; 16] = sha256(&bytes)[..16].try_into().expect("16 bytes");
    assert_eq!(
        key_id(signer.public_key()),
        expected,
        "key_id of a public key"
    );
    assert_eq!(
        signer.key_id(),
        expected,
        "a signer's key_id is its public key's"
    );
}

// Failure.

#[test]
fn bytes_of_another_form_are_refused() {
    let mut bytes = payload().to_bytes();
    let at = bytes
        .iter()
        .position(|b| *b == b'1')
        .expect("the version digit");
    bytes[at] = b'2';
    assert_eq!(
        Payload::from_bytes(&bytes),
        Err(PayloadError::Form),
        "form 2 is not read"
    );
    assert_eq!(
        Payload::from_bytes(b"junk"),
        Err(PayloadError::Form),
        "nor junk"
    );
}

#[test]
fn a_payload_cut_short_is_refused_at_every_length() {
    let bytes = payload().to_bytes();
    let form = b"vcon-server/audit-checkpoint/1\0".len();
    for len in form..bytes.len() {
        assert_eq!(
            Payload::from_bytes(&bytes[..len]),
            Err(PayloadError::Short),
            "a payload of {len} of {} bytes",
            bytes.len()
        );
    }
}

#[test]
fn a_byte_after_the_payload_is_refused() {
    let mut bytes = payload().to_bytes();
    bytes.push(0);
    assert_eq!(
        Payload::from_bytes(&bytes),
        Err(PayloadError::Long),
        "one byte after the end"
    );
}

#[test]
fn an_unknown_kind_of_log_is_refused() {
    let mut bytes = payload().to_bytes();
    let form = b"vcon-server/audit-checkpoint/1\0".len();
    bytes[form] = 2;
    assert_eq!(
        Payload::from_bytes(&bytes),
        Err(PayloadError::Log),
        "kind 2 is no log"
    );
}

#[test]
fn an_admin_payload_with_a_tenant_id_is_refused() {
    let mut bytes = payload().to_bytes();
    let form = b"vcon-server/audit-checkpoint/1\0".len();
    bytes[form] = 1;
    assert_eq!(
        Payload::from_bytes(&bytes),
        Err(PayloadError::Log),
        "the admin log's id is zeros, so a payload with another id is refused"
    );
}

#[test]
fn a_time_that_is_not_utf_8_is_refused() {
    let p = Payload {
        at: "x".repeat(20),
        ..payload()
    };
    let mut bytes = p.to_bytes();
    let at = bytes
        .windows(20)
        .position(|w| w == "x".repeat(20).as_bytes())
        .expect("the time");
    bytes[at] = 0xff;
    assert_eq!(
        Payload::from_bytes(&bytes),
        Err(PayloadError::Time),
        "0xff is not UTF-8"
    );
}

#[test]
fn a_signature_of_a_changed_payload_does_not_verify() {
    let signer = Signer::from_seed(SignatureScheme::Ed25519, &seed());
    let p = payload();
    let signature = signer.sign(&p);
    let mut bytes = p.to_bytes();
    for i in [0, bytes.len() / 2, bytes.len() - 1] {
        bytes[i] ^= 1;
        assert!(
            !verify_signature(1, signer.public_key(), &bytes, &signature),
            "one bit flipped at byte {i}"
        );
        bytes[i] ^= 1;
    }
}

#[test]
fn a_signature_by_another_key_does_not_verify() {
    let p = payload();
    let signature = Signer::from_seed(SignatureScheme::Ed25519, &[7; 32]).sign(&p);
    assert!(
        !verify_signature(
            1,
            Signer::from_seed(SignatureScheme::Ed25519, &seed()).public_key(),
            &p.to_bytes(),
            &signature
        ),
        "the signature of another key"
    );
}

#[test]
fn a_changed_signature_does_not_verify() {
    let signer = Signer::from_seed(SignatureScheme::Ed25519, &seed());
    let p = payload();
    let mut signature = signer.sign(&p);
    signature[10] ^= 0x80;
    assert!(
        !verify_signature(1, signer.public_key(), &p.to_bytes(), &signature),
        "one bit of the signature flipped"
    );
}

#[test]
fn a_change_of_any_field_changes_the_hash() {
    let base = payload().hash();
    let changed = [
        (
            "log",
            Payload {
                log: Log::Tenant(TenantId([0x12; 16])),
                ..payload()
            },
        ),
        (
            "deployment",
            Payload {
                deployment: [0; 16],
                ..payload()
            },
        ),
        (
            "n",
            Payload {
                n: 999,
                ..payload()
            },
        ),
        (
            "root",
            Payload {
                root: [0; 32],
                ..payload()
            },
        ),
        (
            "at",
            Payload {
                at: "2026-10-23T12:35:01Z".to_owned(),
                ..payload()
            },
        ),
        (
            "prev",
            Payload {
                prev: [0; 32],
                ..payload()
            },
        ),
        (
            "alg",
            Payload {
                alg: 2,
                ..payload()
            },
        ),
        (
            "key_id",
            Payload {
                key_id: [0; 16],
                ..payload()
            },
        ),
        (
            "legacy_max_seq",
            Payload {
                legacy_max_seq: 42,
                ..payload()
            },
        ),
        (
            "legacy_count",
            Payload {
                legacy_count: 21,
                ..payload()
            },
        ),
        (
            "legacy_digest",
            Payload {
                legacy_digest: [0; 32],
                ..payload()
            },
        ),
    ];
    for (field, p) in changed {
        assert_ne!(p.hash(), base, "a change of {field} changes the hash");
    }
}

// Edge.

#[test]
fn a_signature_of_the_wrong_length_does_not_verify() {
    let signer = Signer::from_seed(SignatureScheme::Ed25519, &seed());
    let p = payload();
    let signature = signer.sign(&p);
    for len in [0, 63, 65] {
        let mut wrong = signature.to_vec();
        wrong.resize(len, 0);
        assert!(
            !verify_signature(1, signer.public_key(), &p.to_bytes(), &wrong),
            "a signature of {len} bytes"
        );
    }
}

#[test]
fn the_same_payload_signs_to_the_same_signature() {
    let signer = Signer::from_seed(SignatureScheme::Ed25519, &seed());
    let p = payload();
    let first = signer.sign(&p);
    assert_eq!(
        signer.sign(&p),
        first,
        "Ed25519 signatures are deterministic"
    );
    assert_ne!(first, vec![0; 64], "and not empty");
}

#[test]
fn the_largest_values_and_an_empty_time_read_back() {
    let p = Payload {
        n: u64::MAX,
        at: String::new(),
        legacy_max_seq: u64::MAX,
        ..payload()
    };
    assert_eq!(
        Payload::from_bytes(&p.to_bytes()),
        Ok(p),
        "u64::MAX and an empty time"
    );
}

#[test]
fn a_signer_shows_its_key_id_and_not_its_seed() {
    let shown = format!("{:?}", Signer::from_seed(SignatureScheme::Ed25519, &seed()));
    assert!(
        !shown.contains(RFC_SEED),
        "the seed is not in the Debug text: {shown}"
    );
    assert!(shown.contains("key_id"), "the key id is: {shown}");
}

#[test]
fn a_time_of_another_byte_length_moves_the_fields_after_it() {
    let short = Payload {
        at: "Z".to_owned(),
        ..payload()
    };
    let read = Payload::from_bytes(&short.to_bytes()).expect("reads back");
    assert_eq!(
        read.prev, short.prev,
        "the field after the time is read at its new place"
    );
    assert_eq!(
        read.legacy_digest, short.legacy_digest,
        "and the last field too"
    );
}

/// ML-DSA signs the same payload form; a key verifies under its own `alg`
/// byte alone, and the bytes are what the log holds for good.
#[test]
fn each_scheme_has_its_own_byte_and_name_and_signs_a_payload() {
    let pinned = [
        (SignatureScheme::Ed25519, 1, "ed25519"),
        (SignatureScheme::MlDsa44, 2, "ML-DSA-44"),
        (SignatureScheme::MlDsa65, 3, "ML-DSA-65"),
        (SignatureScheme::MlDsa87, 4, "ML-DSA-87"),
    ];
    assert_eq!(pinned.map(|p| p.0), SignatureScheme::ALL, "every scheme");
    for (scheme, byte, name) in pinned {
        assert_eq!((scheme.byte(), scheme.name()), (byte, name), "{scheme:?}");
        assert_eq!(SignatureScheme::named(name), Some(scheme), "{name}");
        let signer = Signer::from_seed(scheme, &seed());
        let p = Payload {
            alg: byte,
            key_id: signer.key_id(),
            ..payload()
        };
        let signature = signer.sign(&p);
        for alg in 0..=5 {
            assert_eq!(
                verify_signature(alg, signer.public_key(), &p.to_bytes(), &signature),
                alg == byte,
                "{name} under alg {alg}"
            );
        }
        assert_eq!(
            SignatureScheme::of_public(signer.public_key()),
            Some(scheme),
            "the key's length says it"
        );
    }
    assert_eq!(SignatureScheme::of_public(&[0; 33]), None, "no key");
}
