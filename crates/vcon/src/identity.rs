// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The identity every unsigned vCon must carry: `uuid` and `created_at`.

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::read::Rejection;

/// Returns the vCon's uuid. `uuid` must be a string in RFC 9562 text form,
/// of any version, and `created_at` must be present.
pub(crate) fn unsigned_identity(object: &Map<String, Value>) -> Result<Uuid, Rejection> {
    let uuid = match object.get("uuid") {
        None => return Err(Rejection::MissingUuid),
        Some(Value::String(text)) => parse_uuid_text(text)?,
        Some(_) => return Err(Rejection::BadUuid),
    };
    if !object.contains_key("created_at") {
        return Err(Rejection::MissingCreatedAt);
    }
    Ok(uuid)
}

/// Returns the uuid of an encrypted vCon, the only member a server without
/// the key can read: `unprotected.uuid`, in RFC 9562 text form or as its 32
/// hexadecimal digits without the hyphens.
///
/// Section 6.3.1 of draft-ietf-vcon-vcon-core-05 says the member SHOULD be
/// provided. It is required here: a reader that cannot decrypt the vCon has
/// nothing else to tell it from another.
pub(crate) fn encrypted_identity(object: &Map<String, Value>) -> Result<Uuid, Rejection> {
    match object.get("unprotected").and_then(|u| u.get("uuid")) {
        None => Err(Rejection::MissingUuid),
        Some(Value::String(text)) => parse_header_uuid(text),
        Some(_) => Err(Rejection::BadUuid),
    }
}

/// Parses the `uuid` header parameter of an encrypted vCon: the RFC 9562
/// text form, or the same 32 hexadecimal digits with no hyphen, in either
/// case. Both name one uuid, which a caller writes in the text form.
fn parse_header_uuid(text: &str) -> Result<Uuid, Rejection> {
    // `Uuid::parse_str` takes 32 characters only as the digits alone; the
    // braced (38) and URN (45) forms have other lengths.
    match text.len() {
        36 => parse_uuid_text(text),
        32 => Uuid::parse_str(text).map_err(|_| Rejection::BadUuid),
        _ => Err(Rejection::BadUuid),
    }
}

/// Parses the RFC 9562 text form only: 8-4-4-4-12 hex digits, either case.
pub(crate) fn parse_uuid_text(text: &str) -> Result<Uuid, Rejection> {
    // `Uuid::parse_str` also accepts the simple (32 characters), braced (38)
    // and URN (45) forms; the RFC 9562 text form is the only one of 36.
    if text.len() != 36 {
        return Err(Rejection::BadUuid);
    }
    Uuid::parse_str(text).map_err(|_| Rejection::BadUuid)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

    fn identity(body: &str) -> Result<Uuid, Rejection> {
        let Value::Object(map) = serde_json::from_str(body).expect("test JSON") else {
            panic!("test body must be an object")
        };
        unsigned_identity(&map)
    }

    #[test]
    fn returns_the_uuid() {
        let body = format!(r#"{{"uuid": "{ID}", "created_at": "2026-10-23T00:00:00Z"}}"#);
        assert_eq!(
            identity(&body),
            Ok(ID.parse().expect("test uuid")),
            "a vCon with a text-form uuid and a created_at is identified by that uuid"
        );
    }

    #[test]
    fn refuses_a_missing_or_malformed_identity() {
        let cases = [
            (
                "no uuid",
                r#"{"created_at": "x"}"#.to_owned(),
                Rejection::MissingUuid,
            ),
            (
                "uuid not a string",
                r#"{"uuid": 7, "created_at": "x"}"#.to_owned(),
                Rejection::BadUuid,
            ),
            (
                "uuid null",
                r#"{"uuid": null, "created_at": "x"}"#.to_owned(),
                Rejection::BadUuid,
            ),
            (
                "no created_at",
                format!(r#"{{"uuid": "{ID}"}}"#),
                Rejection::MissingCreatedAt,
            ),
            (
                "bad uuid beats missing created_at",
                r#"{"uuid": "x"}"#.to_owned(),
                Rejection::BadUuid,
            ),
        ];
        for (what, body, expected) in cases {
            assert_eq!(identity(&body), Err(expected), "{what}");
        }
    }

    fn encrypted(body: &str) -> Result<Uuid, Rejection> {
        let Value::Object(map) = serde_json::from_str(body).expect("test JSON") else {
            panic!("test body must be an object")
        };
        encrypted_identity(&map)
    }

    #[test]
    fn reads_the_unprotected_uuid_of_an_encrypted_vcon() {
        let body = format!(
            r#"{{"unprotected": {{"uuid": "{ID}", "cty": "application/vcon"}}, "ciphertext": "x", "recipients": []}}"#
        );
        assert_eq!(
            encrypted(&body),
            Ok(ID.parse().expect("test uuid")),
            "an encrypted vCon is identified by the uuid in its unprotected header"
        );
        let no_created_at = format!(r#"{{"unprotected": {{"uuid": "{ID}"}}}}"#);
        assert_eq!(
            encrypted(&no_created_at),
            Ok(ID.parse().expect("test uuid")),
            "nothing else is required"
        );
    }

    #[test]
    fn reads_an_unprotected_uuid_with_or_without_hyphens_as_one_uuid() {
        let id = Uuid::from_u128(0x01a07da8_c2bb_83e5_b9a2_279e0d16bc46);
        for text in [
            ID,
            "01A07DA8-C2BB-83E5-B9A2-279E0D16BC46",
            "01a07da8c2bb83e5b9a2279e0d16bc46",
            "01A07DA8C2BB83E5B9A2279E0D16BC46",
            "01a07DA8c2BB83e5B9a2279e0d16BC46",
        ] {
            let body = format!(r#"{{"unprotected": {{"uuid": "{text}"}}}}"#);
            let found = encrypted(&body);
            assert_eq!(found, Ok(id), "{text} names the uuid");
            assert_eq!(
                found.map(|uuid| uuid.to_string()).as_deref(),
                Ok(ID),
                "{text} is written in the lower-case hyphenated form"
            );
        }
    }

    #[test]
    fn refuses_an_unprotected_uuid_in_any_other_spelling() {
        for text in [
            "",
            "01a07da8c2bb83e5b9a2279e0d16bc4",
            "01a07da8c2bb83e5b9a2279e0d16bc466",
            "01a07da8c2bb83e5b9a2279e0d16bc4g",
            "01a07da8-c2bb83e5-b9a2279e0d16bc46",
            "01a07da8c2bb-83e5-b9a2-279e0d16bc46",
            "{01a07da8c2bb83e5b9a2279e0d16bc46}",
            "{01a07da8-c2bb-83e5-b9a2-279e0d16bc46}",
            "urn:uuid:01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
            " 01a07da8c2bb83e5b9a2279e0d16bc46",
            "01a07da8c2bb83e5b9a2279e0d16bc4\u{e9}",
        ] {
            let body = serde_json::json!({"unprotected": {"uuid": text}}).to_string();
            assert_eq!(encrypted(&body), Err(Rejection::BadUuid), "{text:?}");
        }
    }

    #[test]
    fn an_unsigned_vcon_takes_its_uuid_in_the_text_form_only() {
        let body = r#"{"uuid": "01a07da8c2bb83e5b9a2279e0d16bc46", "created_at": "x"}"#;
        assert_eq!(
            identity(body),
            Err(Rejection::BadUuid),
            "the digits alone are taken in the header of an encrypted vCon only"
        );
    }

    #[test]
    fn refuses_an_encrypted_vcon_without_a_readable_uuid() {
        let cases = [
            (
                "no unprotected",
                r#"{"ciphertext": "x"}"#.to_owned(),
                Rejection::MissingUuid,
            ),
            (
                "unprotected not an object",
                r#"{"unprotected": "x"}"#.to_owned(),
                Rejection::MissingUuid,
            ),
            (
                "no uuid",
                r#"{"unprotected": {"cty": "x"}}"#.to_owned(),
                Rejection::MissingUuid,
            ),
            (
                "uuid not a string",
                r#"{"unprotected": {"uuid": 1}}"#.to_owned(),
                Rejection::BadUuid,
            ),
            (
                "uuid malformed",
                r#"{"unprotected": {"uuid": "x"}}"#.to_owned(),
                Rejection::BadUuid,
            ),
            (
                "uuid not in the text form",
                format!(r#"{{"unprotected": {{"uuid": "{{{ID}}}"}}}}"#),
                Rejection::BadUuid,
            ),
            (
                "top-level uuid does not count",
                format!(r#"{{"uuid": "{ID}", "unprotected": {{}}}}"#),
                Rejection::MissingUuid,
            ),
        ];
        for (what, body, expected) in cases {
            assert_eq!(encrypted(&body), Err(expected), "{what}");
        }
    }

    #[test]
    fn accepts_only_the_rfc_9562_text_form() {
        // Each expected value is written out as its 128 bits, not read by
        // the parser under test.
        let id = Uuid::from_u128(0x01a07da8_c2bb_83e5_b9a2_279e0d16bc46);
        let good = [
            (ID, id),
            ("01A07DA8-C2BB-83E5-B9A2-279E0D16BC46", id),
            ("01a07DA8-c2BB-83e5-B9a2-279e0d16BC46", id),
            ("00000000-0000-0000-0000-000000000000", Uuid::nil()),
            (
                "f81d4fae-7dec-11d0-a765-00a0c91e6bf6",
                Uuid::from_u128(0xf81d4fae_7dec_11d0_a765_00a0c91e6bf6),
            ),
        ];
        for (text, expected) in good {
            assert_eq!(parse_uuid_text(text), Ok(expected), "{text}");
        }
        let bad = [
            "",
            "01a07da8c2bb83e5b9a2279e0d16bc46",
            "{01a07da8-c2bb-83e5-b9a2-279e0d16bc46}",
            "urn:uuid:01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
            " 01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
            "01a07da8-c2bb-83e5-b9a2-279e0d16bc46 ",
            "01a07da8-c2bb-83e5-b9a2-279e0d16bc4",
            "01a07da8-c2bb-83e5-b9a2-279e0d16bc466",
            "01a07da8-c2bb-83e5-b9a2_279e0d16bc46",
            "01a07da8c-2bb-83e5-b9a2-279e0d16bc46",
            "g1a07da8-c2bb-83e5-b9a2-279e0d16bc46",
            "01a07da8-c2bb-83e5-b9a2-279e0d16bc4\u{e9}",
        ];
        for text in bad {
            assert_eq!(parse_uuid_text(text), Err(Rejection::BadUuid), "{text:?}");
        }
    }
}
