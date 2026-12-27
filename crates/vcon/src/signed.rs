// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The signed (JWS) form: the vCon is the base64url payload, possibly
//! gzipped, possibly itself a JWS when a vCon has been signed again.

use std::collections::BTreeSet;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::Form;
use crate::form::{form_of, stored_form_of};
use crate::gzip::inflate;
use crate::identity::parse_uuid_text;
use crate::jose::{Profile, Syntax, check_signature, signed_advice};
use crate::json::{Budget, parse_within};
use crate::read::{MAX_SIGNATURES, MAX_SIGNED_LAYERS, Rejection};
use crate::rules::{Allow, Version, Violation};

/// Returns the uuid of the vCon inside a signed body, the version it is
/// taken as and its warnings, with the advice on the signatures of a
/// 0.5.0 vCon, once every layer's
/// Signature Objects are checked by the rules of the version the vCon is
/// written in ([`crate::jose`]), the vCon is held to the rules of that
/// version as an unsigned one is ([`crate::rules`]), for a reader that
/// supports the extensions `supported` and relaxing what `allow` names,
/// and the uuid is checked against the `uuid` in every layer's headers.
///
/// A vCon that names no version keeps the rules of one version in both its
/// signatures and its body: signatures that only core-05 allows around a
/// body that only core-04 allows are refused, for the rule of core-04 the
/// signatures break, and the other way round.
pub(crate) fn signed_identity(
    object: &Map<String, Value>,
    budget: &mut Budget,
    supported: &BTreeSet<String>,
    allow: Allow,
) -> Result<(Uuid, Version, Vec<Violation>), Rejection> {
    let mut header_uuids = Vec::new();
    let mut profile = Profile::default();
    let mut advice = Vec::new();
    let inner = innermost(object, budget, form_of, |layer| {
        check_signatures(layer, &mut profile, &mut header_uuids)?;
        signed_advice(layer, &mut advice);
        Ok(())
    })?;
    let syntax = Syntax::of(&inner);
    let one_version = profile.one_version();
    profile.judge(syntax)?;
    let (uuid, mut checked) = crate::rules::accept(&inner, supported, allow)?;
    if let (Syntax::Undeclared, Some((version, broken_in_the_other))) = (syntax, one_version)
        && !crate::rules::keeps(&inner, supported, version, allow)
    {
        return Err(broken_in_the_other);
    }
    if checked.version == Version::V0_5_0 {
        checked.warnings.extend(advice);
    }
    for header_uuid in &header_uuids {
        match header_uuid {
            Value::String(text) if parse_uuid_text(text) == Ok(uuid) => {}
            _ => return Err(Rejection::UuidMismatch),
        }
    }
    Ok((uuid, checked.version, checked.warnings))
}

/// Returns the unsigned vCon inside a signed body that was stored. Its
/// signatures and their headers are not read, and the form of each payload
/// is told as a stored vCon's is: they were checked as the release that
/// stored the body checked them, and a body is not refused after it is
/// stored.
pub(crate) fn stored_vcon(
    object: &Map<String, Value>,
    budget: &mut Budget,
) -> Result<Map<String, Value>, Rejection> {
    innermost(object, budget, stored_form_of, |_| Ok(()))
}

/// Returns the unsigned vCon inside a signed body, opening nested JWS
/// layers one after another, in a loop, so the stack does not grow with
/// the depth; past [`MAX_SIGNED_LAYERS`] the body is too deep. Each layer
/// is given to `check` before its payload is read, the outermost first.
/// `budget` is what is left of the limits and shrinks with every layer, so
/// all layers together stay within one limit. `form_of`
/// tells the form of each payload: as a received vCon's is told, or as a
/// stored one's.
fn innermost(
    object: &Map<String, Value>,
    budget: &mut Budget,
    form_of: fn(&Map<String, Value>) -> Result<Form, Rejection>,
    mut check: impl FnMut(&Map<String, Value>) -> Result<(), Rejection>,
) -> Result<Map<String, Value>, Rejection> {
    check(object)?;
    let mut inner = payload_of(object, budget)?;
    let mut layers = 1;
    loop {
        match form_of(&inner) {
            Ok(Form::Signed) if layers == MAX_SIGNED_LAYERS => return Err(Rejection::TooDeep),
            Ok(Form::Signed) => {
                check(&inner)?;
                inner = payload_of(&inner, budget)?;
                layers += 1;
            }
            Ok(Form::Unsigned) => return Ok(inner),
            _ => return Err(Rejection::BadPayload),
        }
    }
}

/// The payload of one JWS layer as a JSON object, inflated and parsed within
/// `budget`.
fn payload_of(
    object: &Map<String, Value>,
    budget: &mut Budget,
) -> Result<Map<String, Value>, Rejection> {
    let Some(Value::String(payload)) = object.get("payload") else {
        return Err(Rejection::BadPayload);
    };
    let bytes = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| Rejection::BadPayload)?;
    let (inner, gzip) = inflate(&bytes, None, budget.inflated)?;
    if gzip {
        budget.inflated -= inner.len() as u64;
    }
    parse_within(&inner, &mut budget.values).map_err(|r| match r {
        Rejection::NotJson => Rejection::BadPayload,
        other => other,
    })
}

/// Checks every Signature Object of one JWS layer, notes in `profile` the
/// rules of one version it breaks, and adds the `uuid` of its headers to
/// `uuids`. `signatures` must hold one object or more: a JWS with no
/// signature has no header to carry `x5c` or `x5u`. More than
/// [`MAX_SIGNATURES`] are refused before the first is read.
fn check_signatures(
    layer: &Map<String, Value>,
    profile: &mut Profile,
    uuids: &mut Vec<Value>,
) -> Result<(), Rejection> {
    match layer.get("signatures") {
        Some(Value::Array(signatures)) if signatures.len() > MAX_SIGNATURES => {
            Err(Rejection::TooManySignatures(signatures.len()))
        }
        Some(Value::Array(signatures)) if !signatures.is_empty() => signatures
            .iter()
            .try_for_each(|entry| check_signature(entry, profile, uuids)),
        _ => Err(Rejection::BadJws),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::Limits;
    use base64::Engine;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use serde_json::json;
    use std::io::Write;

    const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
    const OTHER: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc47";
    const LIMIT: u64 = 1 << 20;

    fn unsigned() -> Value {
        json!({"uuid": ID, "created_at": "2026-10-23T00:00:00Z", "parties": []})
    }

    /// A Signature Object whose header is `header` with the `alg`, unless
    /// `header` names one, and the `x5c` every signature must carry.
    fn signature(mut header: Value) -> Value {
        let members = header.as_object_mut().expect("a header object");
        members.entry("alg").or_insert(json!("RS256"));
        members.insert("x5c".to_owned(), json!(["Yw=="]));
        json!({"header": header, "signature": "cw"})
    }

    fn jws(payload: String, header: Value) -> Value {
        json!({"payload": payload, "signatures": [signature(header)]})
    }

    fn b64(bytes: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }

    fn gz(bytes: &[u8]) -> Vec<u8> {
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(bytes).expect("compress");
        e.finish().expect("finish")
    }

    fn sign(inner: &Value, header: Value) -> Value {
        jws(b64(inner.to_string().as_bytes()), header)
    }

    fn run(outer: &Value, limit: u64, supported: &[&str]) -> Result<Uuid, Rejection> {
        let Value::Object(map) = outer else {
            panic!("object")
        };
        let supported = supported.iter().map(|s| s.to_string()).collect();
        let mut budget = Budget::of(&Limits::new(limit));
        // The vCons here have no `vcon` member, as 0.4.0 producers wrote.
        let unversioned = Allow::default().with_unversioned(true);
        signed_identity(map, &mut budget, &supported, unversioned).map(|(uuid, ..)| uuid)
    }

    fn id() -> Uuid {
        ID.parse().expect("test uuid")
    }

    #[test]
    fn reads_the_uuid_of_the_signed_vcon() {
        let cases = [
            (
                "header uuid matches",
                sign(&unsigned(), json!({"alg": "RS256", "uuid": ID})),
            ),
            (
                "header uuid in upper case",
                sign(&unsigned(), json!({"uuid": ID.to_uppercase()})),
            ),
            ("no header uuid", sign(&unsigned(), json!({"alg": "RS256"}))),
            (
                "alg in the protected header, as core-05 B.6 has it",
                json!({"payload": b64(unsigned().to_string().as_bytes()), "signatures": [{
                    "header": {"x5c": ["Yw=="], "uuid": ID},
                    "protected": b64(br#"{"alg":"RS256"}"#),
                    "signature": "cw",
                }]}),
            ),
            (
                "two signatures",
                json!({"payload": b64(unsigned().to_string().as_bytes()),
                       "signatures": [signature(json!({"uuid": ID})), signature(json!({}))]}),
            ),
            (
                "gzipped payload",
                jws(
                    b64(&gz(unsigned().to_string().as_bytes())),
                    json!({"uuid": ID}),
                ),
            ),
            (
                "two layers, re-signed",
                sign(&sign(&unsigned(), json!({"uuid": ID})), json!({"uuid": ID})),
            ),
            (
                "three layers, middle one gzipped",
                sign(
                    &jws(
                        b64(&gz(sign(&unsigned(), json!({})).to_string().as_bytes())),
                        json!({"uuid": ID}),
                    ),
                    json!({}),
                ),
            ),
        ];
        for (what, outer) in cases {
            assert_eq!(run(&outer, LIMIT, &[]), Ok(id()), "{what}");
        }
    }

    #[test]
    fn refuses_a_header_uuid_that_differs() {
        let cases = [
            ("outer header", sign(&unsigned(), json!({"uuid": OTHER}))),
            ("not a uuid", sign(&unsigned(), json!({"uuid": "nope"}))),
            ("not a string", sign(&unsigned(), json!({"uuid": 5}))),
            (
                "second signature",
                json!({"payload": b64(unsigned().to_string().as_bytes()),
                       "signatures": [signature(json!({"uuid": ID})), signature(json!({"uuid": OTHER}))]}),
            ),
            (
                "inner layer",
                sign(
                    &sign(&unsigned(), json!({"uuid": OTHER})),
                    json!({"uuid": ID}),
                ),
            ),
            (
                "a protected header",
                json!({"payload": b64(unsigned().to_string().as_bytes()), "signatures": [{
                    "header": {"x5c": ["Yw=="]},
                    "protected": b64(format!(r#"{{"alg":"RS256","uuid":"{OTHER}"}}"#).as_bytes()),
                    "signature": "cw",
                }]}),
            ),
            (
                "outer layer",
                sign(
                    &sign(&unsigned(), json!({"uuid": ID})),
                    json!({"uuid": OTHER}),
                ),
            ),
        ];
        for (what, outer) in cases {
            assert_eq!(
                run(&outer, LIMIT, &[]),
                Err(Rejection::UuidMismatch),
                "{what}"
            );
        }
    }

    #[test]
    fn refuses_a_payload_that_is_not_a_vcon() {
        let text = unsigned().to_string();
        let cases = [
            (
                "payload not a string",
                json!({"payload": 1, "signatures": [signature(json!({}))]}),
            ),
            (
                "padding",
                jws(URL_SAFE.encode(text.as_bytes() as &[u8]) + "==", json!({})),
            ),
            (
                "standard alphabet",
                jws(STANDARD.encode([0xfb_u8, 0xff, 0xbf]), json!({})),
            ),
            (
                "whitespace",
                jws(format!(" {}", b64(text.as_bytes())), json!({})),
            ),
            ("not JSON", jws(b64(b"hello"), json!({}))),
            ("JSON array", jws(b64(b"[]"), json!({}))),
            ("no form inside", jws(b64(b"{}"), json!({}))),
            (
                "encrypted inside",
                jws(
                    b64(json!({"ciphertext": "x", "recipients": []})
                        .to_string()
                        .as_bytes()),
                    json!({}),
                ),
            ),
        ];
        for (what, outer) in cases {
            assert_eq!(
                run(&outer, LIMIT, &[]),
                Err(Rejection::BadPayload),
                "{what}"
            );
        }
    }

    #[test]
    fn refuses_signatures_that_are_not_signature_objects() {
        let payload = b64(unsigned().to_string().as_bytes());
        let cases = [
            ("no signature", json!([])),
            ("signatures not an array", json!({})),
            ("a signature not an object", json!([1])),
            ("a signature with no member", json!([{}])),
            (
                "a header not an object",
                json!([{"header": [], "signature": "cw"}]),
            ),
            (
                "the second signature without its header",
                json!([signature(json!({})), {"signature": "cw"}]),
            ),
        ];
        for (what, signatures) in cases {
            let outer = json!({"payload": payload, "signatures": signatures});
            assert_eq!(run(&outer, LIMIT, &[]), Err(Rejection::BadJws), "{what}");
        }
    }

    #[test]
    fn checks_the_signatures_of_every_layer() {
        let no_chain = json!({"header": {"alg": "RS256"}, "signature": "cw"});
        let inner_bad = sign(
            &json!({"payload": b64(unsigned().to_string().as_bytes()), "signatures": [no_chain]}),
            json!({"uuid": ID}),
        );
        assert_eq!(
            run(&inner_bad, LIMIT, &[]),
            Err(Rejection::MissingChain),
            "an inner layer's signature is held to the same rules as the outer one"
        );
        let outer_bad = json!({
            "payload": b64(sign(&unsigned(), json!({})).to_string().as_bytes()),
            "signatures": [no_chain],
        });
        assert_eq!(
            run(&outer_bad, LIMIT, &[]),
            Err(Rejection::MissingChain),
            "and the outer one whatever the inner one holds"
        );
        let before_payload = json!({"payload": "%", "signatures": [no_chain]});
        assert_eq!(
            run(&before_payload, LIMIT, &[]),
            Err(Rejection::MissingChain),
            "a layer's signatures are checked before its payload is read"
        );
    }

    /// `unsigned()` saying it is written in `version`, or not saying.
    fn versioned(version: Option<&str>) -> Value {
        let mut vcon = unsigned();
        if let Some(version) = version {
            vcon["vcon"] = json!(version);
        }
        vcon
    }

    #[test]
    fn judges_the_signatures_by_the_version_the_vcon_says() {
        let in_header = json!({"alg": "RS256", "x5c": ["Yw=="]});
        let cases = [
            (
                "no protected member",
                json!({"header": in_header, "signature": "cw"}),
                [Err(Rejection::BadJws), Ok(id()), Ok(id())],
            ),
            (
                "an empty protected member",
                json!({"header": in_header, "protected": "", "signature": "cw"}),
                [Ok(id()), Err(Rejection::BadJws), Ok(id())],
            ),
            (
                "alg none",
                json!({
                    "header": {"x5c": ["Yw=="]},
                    "protected": b64(br#"{"alg":"none"}"#),
                    "signature": "",
                }),
                [Ok(id()), Err(Rejection::AlgNone), Ok(id())],
            ),
            (
                "alg in both headers with one value",
                json!({
                    "header": in_header,
                    "protected": b64(br#"{"alg":"RS256"}"#),
                    "signature": "cw",
                }),
                [Ok(id()), Err(Rejection::RepeatedHeaderParameter), Ok(id())],
            ),
            (
                "alg protected, the chain in header, as sipnab and core-05 B.6 write it",
                json!({
                    "header": {"x5c": ["Yw=="], "uuid": ID},
                    "protected": b64(br#"{"alg":"RS256"}"#),
                    "signature": "cw",
                }),
                [Ok(id()), Ok(id()), Ok(id())],
            ),
        ];
        for (what, entry, expected) in cases {
            let got = [Some("0.4.0"), Some("0.5.0"), None].map(|version| {
                let payload = b64(versioned(version).to_string().as_bytes());
                run(
                    &json!({"payload": payload, "signatures": [entry]}),
                    LIMIT,
                    &[],
                )
            });
            assert_eq!(got, expected, "{what}: as 0.4.0, as 0.5.0, as neither");
        }
    }

    #[test]
    fn every_layer_is_judged_by_the_version_of_the_innermost_vcon() {
        let only_v04 = json!({
            "header": {"alg": "RS256", "x5c": ["Yw=="]},
            "protected": "",
            "signature": "cw",
        });
        let only_v05 = json!({"header": {"alg": "RS256", "x5c": ["Yw=="]}, "signature": "cw"});
        let layers = |outer: &Value, inner: &Value, version: Option<&str>| {
            let first = json!({
                "payload": b64(versioned(version).to_string().as_bytes()),
                "signatures": [inner],
            });
            json!({"payload": b64(first.to_string().as_bytes()), "signatures": [outer]})
        };
        assert_eq!(
            run(&layers(&only_v04, &only_v04, Some("0.4.0")), LIMIT, &[]),
            Ok(id()),
            "two layers as core-04 writes them, around a 0.4.0 vCon"
        );
        assert_eq!(
            run(&layers(&only_v05, &only_v04, Some("0.5.0")), LIMIT, &[]),
            Err(Rejection::BadJws),
            "an inner layer breaks core-05 around a 0.5.0 vCon"
        );
        for version in [Some("0.4.0"), Some("0.5.0"), None] {
            assert_eq!(
                run(&layers(&only_v04, &only_v05, version), LIMIT, &[]),
                Err(Rejection::BadJws),
                "{version:?}: one layer of each version is of neither"
            );
        }
    }

    #[test]
    fn the_signatures_are_judged_before_the_vcon_inside() {
        let no_uuid = json!({"vcon": "0.5.0", "created_at": "x", "parties": []});
        let unsecured = json!({
            "header": {"x5c": ["Yw=="]},
            "protected": b64(br#"{"alg":"none"}"#),
            "signature": "",
        });
        let outer = json!({
            "payload": b64(no_uuid.to_string().as_bytes()),
            "signatures": [unsecured],
        });
        assert_eq!(
            run(&outer, LIMIT, &[]),
            Err(Rejection::AlgNone),
            "the signature's own defect is named, not the missing uuid behind it"
        );
    }

    #[test]
    fn a_stored_body_is_read_whatever_its_signatures_hold() {
        let cases = [
            (
                "no chain",
                json!([{"header": {"alg": "RS256"}, "signature": "cw"}]),
            ),
            (
                "alg none",
                json!([{"header": {"alg": "none"}, "protected": "", "signature": ""}]),
            ),
            ("no member", json!([{}])),
            ("no signature", json!([])),
        ];
        for (what, signatures) in cases {
            let inner = json!({
                "payload": b64(unsigned().to_string().as_bytes()),
                "signatures": signatures,
            });
            let outer =
                json!({"payload": b64(inner.to_string().as_bytes()), "signatures": signatures});
            let Value::Object(outer) = outer else {
                panic!("an object")
            };
            let mut budget = Budget::of(&Limits::new(LIMIT));
            assert_eq!(
                stored_vcon(&outer, &mut budget).map(Value::Object),
                Ok(unsigned()),
                "{what}: a body stored by an earlier release is still read"
            );
        }
    }

    #[test]
    fn checks_the_inner_vcon_like_an_unsigned_one() {
        let no_uuid = json!({"created_at": "2026-10-23T00:00:00Z", "parties": []});
        assert_eq!(
            run(&sign(&no_uuid, json!({})), LIMIT, &[]),
            Err(Rejection::MissingUuid),
            "a signed vCon's payload needs a uuid as an unsigned vCon does"
        );
        let critical = json!({
            "uuid": ID, "created_at": "2026-10-23T00:00:00Z", "parties": [],
            "extensions": ["x"], "critical": ["x"]
        });
        assert_eq!(
            run(&sign(&critical, json!({})), LIMIT, &[]),
            Err(Rejection::UnsupportedCritical(vec!["x".to_owned()])),
            "the payload's critical list is checked against what the caller supports"
        );
        assert_eq!(
            run(&sign(&critical, json!({})), LIMIT, &["x"]),
            Ok(id()),
            "the same payload passes once the caller supports x"
        );
        let dangling = json!({
            "vcon": "0.5.0", "uuid": ID, "created_at": "2026-10-23T00:00:00Z",
            "parties": [], "sessions": [{"originator": 0}]
        });
        assert!(
            matches!(
                run(&sign(&dangling, json!({})), LIMIT, &[]),
                Err(Rejection::Rule(broken)) if broken.rule == "4.2.4-range"
            ),
            "the payload is held to the rules of its version: an originator that names no party"
        );
        let dup = jws(b64(br#"{"uuid": "a", "uuid": "b"}"#), json!({}));
        assert_eq!(
            run(&dup, LIMIT, &[]),
            Err(Rejection::DuplicateKey),
            "the payload is parsed with the same duplicate-name check"
        );
    }

    /// A vCon that names no version is of one version in both its
    /// signatures and its body.
    #[test]
    fn a_vcon_that_names_no_version_is_held_to_one_in_signatures_and_body() {
        const AT: &str = "2026-10-23T00:00:00Z";
        // A text dialog with no session: core-04 allows it, core-05 does not.
        let mut of_04 = unsigned();
        of_04["parties"] = json!([{"name": "Alice Example"}]);
        of_04["dialog"] = json!([{
            "type": "text", "start": AT, "parties": 0,
            "mediatype": "text/plain", "encoding": "none", "body": "hello"
        }]);
        // An empty Dialog Object in a session: core-05 allows it, and
        // core-04 asks every dialog for its type.
        let mut of_05 = unsigned();
        of_05["parties"] = json!([{"name": "Alice Example"}]);
        of_05["sessions"] = json!([{"start": AT, "parties": [0], "dialog": [0]}]);
        of_05["dialog"] = json!([{}]);
        // No `protected` member: core-05 asks for that of an empty
        // protected header, and core-04 asks for the member.
        let as_05 = json!({"header": {"alg": "RS256", "x5c": ["Yw=="]}, "signature": "cw"});
        let as_04 = json!({
            "header": {"alg": "RS256", "x5c": ["Yw=="]},
            "protected": b64(b"{}"),
            "signature": "cw"
        });
        let signed = |vcon: &Value, entry: &Value| json!({"payload": b64(vcon.to_string().as_bytes()), "signatures": [entry]});
        assert_eq!(
            run(&signed(&of_04, &as_04), LIMIT, &[]),
            Ok(id()),
            "core-04 in both"
        );
        assert_eq!(
            run(&signed(&of_05, &as_05), LIMIT, &[]),
            Ok(id()),
            "core-05 in both"
        );
        assert_eq!(
            run(&signed(&of_04, &as_05), LIMIT, &[]),
            Err(Rejection::BadJws),
            "a body of core-04 alone under signatures of core-05 alone"
        );
        assert_eq!(
            run(&signed(&of_05, &as_04), LIMIT, &[]),
            Err(Rejection::BadJws),
            "a body of core-05 alone under signatures of core-04 alone"
        );
        assert_eq!(
            run(&signed(&unsigned(), &as_05), LIMIT, &[]),
            Ok(id()),
            "a body both drafts allow under signatures of core-05 alone"
        );
        assert_eq!(
            run(&signed(&unsigned(), &as_04), LIMIT, &[]),
            Ok(id()),
            "a body both drafts allow under signatures of core-04 alone"
        );
    }

    #[test]
    fn all_layers_share_one_inflation_budget() {
        let mut padded = unsigned();
        padded["subject"] = json!(" ".repeat(3000));
        let inner = jws(b64(&gz(padded.to_string().as_bytes())), json!({}));
        let outer = jws(b64(&gz(inner.to_string().as_bytes())), json!({}));
        let inner_size = padded.to_string().len() as u64;
        let outer_size = inner.to_string().len() as u64;
        assert_eq!(
            run(&outer, inner_size + outer_size, &[]),
            Ok(id()),
            "a budget of both layers' inflated sizes is enough"
        );
        assert_eq!(
            run(&outer, inner_size + outer_size - 1, &[]),
            Err(Rejection::TooLarge),
            "one byte less is not: the two layers draw on one budget"
        );
        assert!(
            inner_size.max(outer_size) < inner_size + outer_size - 1,
            "each layer alone fits the smaller budget, so only a shared budget explains the refusal"
        );
    }
}
