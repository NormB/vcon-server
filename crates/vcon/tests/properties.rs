// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Properties of `inspect` over arbitrary input.

use std::collections::BTreeSet;
use std::io::Write;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::Compression;
use flate2::write::GzEncoder;
use proptest::arbitrary::any;
use proptest::strategy::{Just, Strategy};
use proptest::{collection, prop_assert, prop_assert_eq, prop_assume, prop_oneof, proptest};
use serde_json::{Map, Value, json};
use uuid::Uuid;
use vcon::Form;
use vcon::read::{Limits, Rejection};

/// `vcon::read::inspect` for the vCons here, generated with no `vcon`
/// member as a producer of 0.4.0 wrote them: the caller allows that.
fn inspect(
    body: &[u8],
    content_type: Option<&str>,
    limits: &Limits,
    supported: &BTreeSet<String>,
) -> Result<vcon::read::Inspection, Rejection> {
    let unversioned = vcon::rules::Allow::default().with_unversioned(true);
    vcon::read::inspect_allowing(body, content_type, limits, supported, unversioned)
}

const LIMIT: u64 = 4096;

fn gz(bytes: &[u8]) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::fast());
    e.write_all(bytes).expect("compress");
    e.finish().expect("finish")
}

fn media_type() -> impl Strategy<Value = Option<String>> {
    prop_oneof![
        Just(None),
        Just(Some("application/vcon".to_owned())),
        Just(Some("application/vcon+gzip".to_owned())),
        ".{0,40}".prop_map(Some),
    ]
}

/// JSON values whose objects use vCon member names often, so generated
/// bodies reach the form, identity and critical checks.
fn json_value() -> impl Strategy<Value = Value> {
    let name = prop_oneof![
        Just("uuid"),
        Just("created_at"),
        Just("parties"),
        Just("dialog"),
        Just("payload"),
        Just("signatures"),
        Just("ciphertext"),
        Just("recipients"),
        Just("unprotected"),
        Just("critical"),
        Just("must_support"),
        Just("header"),
        Just("x"),
    ]
    .prop_map(str::to_owned);
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        Just(Value::from("01a07da8-c2bb-83e5-b9a2-279e0d16bc46")),
        ".{0,12}".prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 48, 6, move |inner| {
        prop_oneof![
            collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            collection::btree_map(name.clone(), inner, 0..6)
                .prop_map(|m| Value::Object(m.into_iter().collect::<Map<_, _>>())),
        ]
    })
}

const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const OTHER_ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc47";

/// A generated vCon and the answer `inspect` must give for it, with no
/// supported extensions.
#[derive(Debug, Clone)]
struct Case {
    body: Value,
    expected: Result<(Form, Uuid), Rejection>,
}

fn id() -> Uuid {
    Uuid::parse_str(ID).expect("test uuid")
}

/// An unsigned vCon, valid or broken in one or more ways. When several
/// checks fail, the expected answer is the first in the order `inspect`
/// checks them: the form, which `parties` marks and `uuid` does not, then
/// the rules in the order of the draft: uuid, critical, created_at.
fn unsigned_case() -> impl Strategy<Value = Case> {
    let uuid = prop_oneof![
        3 => Just((Some(Value::from(ID)), None)),
        1 => Just((None, Some(Rejection::MissingUuid))),
        1 => Just((Some(Value::from("not-a-uuid")), Some(Rejection::BadUuid))),
        1 => Just((Some(Value::from(7)), Some(Rejection::BadUuid))),
    ];
    let created_at = prop_oneof![4 => Just(true), 1 => Just(false)];
    let critical = prop_oneof![
        3 => Just((None, None)),
        1 => Just((Some(json!(["x"])), Some(Rejection::UnsupportedCritical(vec!["x".to_owned()])))),
        1 => Just((Some(json!([])), None)),
        1 => Just((Some(json!("x")), Some(Rejection::BadCritical))),
    ];
    (uuid, created_at, critical, any::<bool>()).prop_map(
        |((uuid, uuid_err), created_at, (critical, critical_err), parties)| {
            let mut m = Map::new();
            if let Some(u) = uuid {
                m.insert("uuid".into(), u);
            }
            if created_at {
                m.insert("created_at".into(), Value::from("2026-10-23T00:00:00Z"));
            }
            if let Some(c) = critical {
                m.insert("critical".into(), c);
            }
            if parties {
                m.insert("parties".into(), json!([]));
            }
            let expected = if !parties {
                Err(Rejection::NoForm)
            } else if let Some(e) = uuid_err {
                Err(e)
            } else if let Some(e) = critical_err {
                Err(e)
            } else if !created_at {
                Err(Rejection::MissingCreatedAt)
            } else {
                Ok((Form::Unsigned, id()))
            };
            Case {
                body: Value::Object(m),
                expected,
            }
        },
    )
}

/// A signature that breaks one rule that holds in every version of the
/// syntax, and the refusal for it. The generated vCons do not say their
/// version, so a rule of one version alone refuses none of them: an `alg`
/// of `none` with no `protected` member breaks a rule of each.
fn signature_defect() -> impl Strategy<Value = Option<(u8, Rejection)>> {
    prop_oneof![
        8 => Just(None),
        1 => Just(Some((0, Rejection::MissingChain))),
        1 => Just(Some((1, Rejection::MissingAlgorithm))),
        1 => Just(Some((2, Rejection::AlgNone))),
        1 => Just(Some((3, Rejection::RepeatedHeaderParameter))),
        1 => Just(Some((4, Rejection::BadJws))),
        1 => Just(Some((5, Rejection::BadChain))),
    ]
}

/// Wraps a case in one signed layer: its payload, gzipped or not, under a
/// header with no uuid, the same uuid or another uuid, and a signature
/// that is as core-05 6.2 writes one or has `defect`.
fn sign(inner: Case, zip: bool, header: u8, defect: Option<(u8, Rejection)>) -> Case {
    let text = inner.body.to_string();
    let bytes = if zip {
        gz(text.as_bytes())
    } else {
        text.into_bytes()
    };
    let (mut header, matches) = match header {
        0 => (json!({}), true),
        1 => (json!({"uuid": ID}), true),
        _ => (json!({"uuid": OTHER_ID}), false),
    };
    let which = defect.as_ref().map(|(which, _)| *which);
    header["alg"] = json!(if which == Some(2) { "none" } else { "RS256" });
    header["x5c"] = json!(["Yw=="]);
    let mut signature = json!({"signature": "cw"});
    match which {
        Some(0) => drop(header.as_object_mut().expect("an object").remove("x5c")),
        Some(1) => drop(header.as_object_mut().expect("an object").remove("alg")),
        Some(3) => signature["protected"] = json!(URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256"}"#)),
        Some(4) => signature = json!({}),
        Some(5) => header["x5u"] = json!("http://example.com/chain.pem"),
        _ => {}
    }
    signature["header"] = header;
    let expected = match (defect, inner.expected) {
        // A layer's signatures are checked before its payload is read.
        (Some((_, refusal)), _) => Err(refusal),
        // A broken inner vCon is reported before any outer header uuid.
        (None, Err(Rejection::NoForm)) => Err(Rejection::BadPayload),
        (None, Err(e)) => Err(e),
        (None, Ok(_)) if !matches => Err(Rejection::UuidMismatch),
        (None, Ok((_, uuid))) => Ok((Form::Signed, uuid)),
    };
    Case {
        body: json!({"payload": URL_SAFE_NO_PAD.encode(bytes), "signatures": [signature]}),
        expected,
    }
}

/// An unsigned vCon in zero to two signed layers, or an encrypted vCon
/// with or without a readable uuid, whose members are as core-05 6.3
/// lists them or break one of its rules.
fn vcon_case() -> impl Strategy<Value = Case> {
    let layers = collection::vec((any::<bool>(), 0..3u8, signature_defect()), 0..3);
    let signed = (unsigned_case(), layers).prop_map(|(inner, layers)| {
        layers
            .into_iter()
            .fold(inner, |inner, (zip, header, defect)| {
                sign(inner, zip, header, defect)
            })
    });
    let uuid = prop_oneof![
        Just((json!({"uuid": ID}), Ok((Form::Encrypted, id())))),
        Just((json!({}), Err(Rejection::MissingUuid))),
        Just((json!({"uuid": 1}), Err(Rejection::BadUuid))),
    ];
    let defect = prop_oneof![
        4 => Just(None),
        1 => Just(Some(("iv", Value::Null, Rejection::BadJwe))),
        1 => Just(Some(("recipients", json!([]), Rejection::BadJwe))),
        1 => Just(Some(("recipients", json!([{}]), Rejection::MissingAlgorithm))),
        1 => Just(Some((
            "protected",
            json!(URL_SAFE_NO_PAD.encode(br#"{"enc":"A128GCM"}"#)),
            Rejection::RepeatedHeaderParameter,
        ))),
    ];
    let encrypted = (uuid, defect).prop_map(|((mut unprotected, expected), defect)| {
        unprotected["enc"] = json!("A256GCM");
        let mut body = json!({
            "unprotected": unprotected,
            "recipients": [{"header": {"alg": "RSA-OAEP"}, "encrypted_key": "aw"}],
            "iv": "aXY",
            "ciphertext": "Y3Q",
            "tag": "dGFn",
        });
        // The members and headers are checked before the uuid is read.
        let expected = match defect {
            Some((member, value, refusal)) => {
                body[member] = value;
                Err(refusal)
            }
            None => expected,
        };
        Case { body, expected }
    });
    prop_oneof![4 => signed, 1 => encrypted]
}

proptest! {
    #[test]
    fn never_panics_on_arbitrary_bytes(body in collection::vec(any::<u8>(), 0..2048), ct in media_type()) {
        let _ = inspect(&body, ct.as_deref(), &Limits::new(LIMIT), &BTreeSet::new());
    }

    #[test]
    fn never_panics_on_arbitrary_gzip(body in collection::vec(any::<u8>(), 0..2048)) {
        let _ = inspect(&gz(&body), None, &Limits::new(LIMIT), &BTreeSet::new());
    }

    #[test]
    fn never_panics_on_vcon_like_json(value in json_value(), ct in media_type()) {
        let body = value.to_string();
        let _ = inspect(body.as_bytes(), ct.as_deref(), &Limits::new(LIMIT), &BTreeSet::new());
    }

    #[test]
    fn anything_inflating_past_the_limit_is_too_large(body in collection::vec(any::<u8>(), (LIMIT as usize + 1)..(LIMIT as usize * 4))) {
        prop_assert_eq!(
            inspect(&gz(&body), None, &Limits::new(LIMIT), &BTreeSet::new()),
            Err(Rejection::TooLarge),
            "the body inflates to more than LIMIT bytes, whatever they are"
        );
    }

    #[test]
    fn gzip_changes_only_the_gzip_flag(value in json_value()) {
        let body = value.to_string();
        prop_assume!((body.len() as u64) <= LIMIT);
        let limits = Limits::new(LIMIT);
        let plain = inspect(body.as_bytes(), None, &limits, &BTreeSet::new());
        let zipped = inspect(&gz(body.as_bytes()), None, &limits, &BTreeSet::new());
        match (plain, zipped) {
            (Ok(p), Ok(z)) => {
                prop_assert!(!p.gzip && z.gzip, "only the gzipped body is marked as gzip");
                prop_assert_eq!(
                    (p.form, p.uuid),
                    (z.form, z.uuid),
                    "gzip does not change what the vCon is"
                );
            }
            (p, z) => prop_assert_eq!(p, z, "gzip does not change why a body is refused"),
        }
    }

    #[test]
    fn gives_the_answer_a_generated_vcon_was_built_to_get(case in vcon_case(), zip in any::<bool>()) {
        let text = case.body.to_string();
        let body = if zip { gz(text.as_bytes()) } else { text.into_bytes() };
        let got = inspect(&body, None, &Limits::new(LIMIT), &BTreeSet::new())
            .map(|i| (i.form, i.uuid, i.gzip));
        let expected = case.expected.map(|(form, uuid)| (form, uuid, zip));
        prop_assert_eq!(got, expected, "{}", case.body);
    }
}
