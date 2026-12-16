// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Which of the three vCon forms a parsed body is in.

use serde_json::{Map, Value};

use crate::Form;
use crate::read::Rejection;

/// Members whose presence marks the unsigned form: the six arrays of
/// section 6.4 of draft-ietf-vcon-vcon-core-05, "Differentiation of vCon
/// forms". Section 5.4 of core-04 lists four of them; `sessions` and
/// `events` are new in 0.5.0, and whether a vCon of 0.4.0 has one of its
/// own four is a rule of that version (`5.4-unsigned-marker`).
const UNSIGNED_MARKERS: [&str; 6] = [
    "parties",
    "dialog",
    "analysis",
    "attachments",
    "sessions",
    "events",
];

/// Tells the form of a received body from the members present, as section
/// 6.4 of the vCon core draft has it: `payload` and `signatures` mean
/// signed, `ciphertext` and `recipients` mean encrypted, and any of the
/// six arrays of an unsigned vCon means unsigned.
///
/// **Stricter reading**: a body with the members of more than one form is
/// refused, where the draft does not say which wins; and `uuid` alone
/// marks no form, since the draft does not list it.
pub(crate) fn form_of(object: &Map<String, Value>) -> Result<Form, Rejection> {
    form_by(|name| object.contains_key(name))
}

/// The form of an object that holds the members `has` says it holds: the
/// whole decision, apart from the lookup, so that the proofs
/// (src/proofs.rs) run it for every combination of members.
pub(crate) fn form_by(has: impl Fn(&str) -> bool) -> Result<Form, Rejection> {
    let signed = has("payload") && has("signatures");
    let encrypted = has("ciphertext") && has("recipients");
    let unsigned = UNSIGNED_MARKERS.iter().any(|m| has(m));
    match (signed, encrypted, unsigned) {
        (true, false, false) => Ok(Form::Signed),
        (false, true, false) => Ok(Form::Encrypted),
        (false, false, true) => Ok(Form::Unsigned),
        (false, false, false) => Err(Rejection::NoForm),
        _ => Err(Rejection::AmbiguousForm),
    }
}

/// Tells the form of a stored body as it was told when the body was
/// received, by any release: a signed or an encrypted pair first, and for
/// the unsigned form any of the six arrays or `uuid`. A stored vCon is not
/// judged again, so this takes all that [`form_of`] takes and more.
pub(crate) fn stored_form_of(object: &Map<String, Value>) -> Result<Form, Rejection> {
    let has = |name: &str| object.contains_key(name);
    let signed = has("payload") && has("signatures");
    let encrypted = has("ciphertext") && has("recipients");
    match (signed, encrypted) {
        (true, true) => Err(Rejection::AmbiguousForm),
        (true, false) => Ok(Form::Signed),
        (false, true) => Ok(Form::Encrypted),
        (false, false) => {
            if has("uuid") || UNSIGNED_MARKERS.iter().any(|m| has(m)) {
                Ok(Form::Unsigned)
            } else {
                Err(Rejection::NoForm)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(body: &str) -> Map<String, Value> {
        let Value::Object(map) = serde_json::from_str(body).expect("test JSON") else {
            panic!("test body must be an object")
        };
        map
    }

    /// Each body with the form a received one has, and the form a stored
    /// one has.
    #[test]
    fn tells_each_form_apart() {
        const SIGNED: &str = r#"{"payload": "x", "signatures": []}"#;
        const ENCRYPTED: &str = r#"{"ciphertext": "x", "recipients": []}"#;
        let cases = [
            ("signed", SIGNED, Ok(Form::Signed), Ok(Form::Signed)),
            (
                "encrypted",
                ENCRYPTED,
                Ok(Form::Encrypted),
                Ok(Form::Encrypted),
            ),
            (
                "unsigned by parties",
                r#"{"parties": []}"#,
                Ok(Form::Unsigned),
                Ok(Form::Unsigned),
            ),
            (
                "unsigned by dialog",
                r#"{"dialog": []}"#,
                Ok(Form::Unsigned),
                Ok(Form::Unsigned),
            ),
            (
                "unsigned by analysis",
                r#"{"analysis": []}"#,
                Ok(Form::Unsigned),
                Ok(Form::Unsigned),
            ),
            (
                "unsigned by attachments",
                r#"{"attachments": []}"#,
                Ok(Form::Unsigned),
                Ok(Form::Unsigned),
            ),
            (
                "unsigned by sessions",
                r#"{"sessions": []}"#,
                Ok(Form::Unsigned),
                Ok(Form::Unsigned),
            ),
            (
                "unsigned by events",
                r#"{"events": []}"#,
                Ok(Form::Unsigned),
                Ok(Form::Unsigned),
            ),
            (
                "uuid alone marks no form, but did",
                r#"{"uuid": "x"}"#,
                Err(Rejection::NoForm),
                Ok(Form::Unsigned),
            ),
            (
                "a signed pair beside an unsigned member",
                r#"{"payload": "x", "signatures": [], "parties": []}"#,
                Err(Rejection::AmbiguousForm),
                Ok(Form::Signed),
            ),
            (
                "an encrypted pair beside an unsigned member",
                r#"{"ciphertext": "x", "recipients": [], "events": []}"#,
                Err(Rejection::AmbiguousForm),
                Ok(Form::Encrypted),
            ),
            (
                "a signed pair beside a uuid",
                r#"{"payload": "x", "signatures": [], "uuid": "y"}"#,
                Ok(Form::Signed),
                Ok(Form::Signed),
            ),
            (
                "both pairs",
                r#"{"payload": "x", "signatures": [], "ciphertext": "x", "recipients": []}"#,
                Err(Rejection::AmbiguousForm),
                Err(Rejection::AmbiguousForm),
            ),
            (
                "empty object",
                "{}",
                Err(Rejection::NoForm),
                Err(Rejection::NoForm),
            ),
            (
                "unrelated members",
                r#"{"subject": "x"}"#,
                Err(Rejection::NoForm),
                Err(Rejection::NoForm),
            ),
            (
                "half a signed pair",
                r#"{"payload": "x"}"#,
                Err(Rejection::NoForm),
                Err(Rejection::NoForm),
            ),
            (
                "other half of a signed pair",
                r#"{"signatures": []}"#,
                Err(Rejection::NoForm),
                Err(Rejection::NoForm),
            ),
            (
                "half an encrypted pair",
                r#"{"ciphertext": "x"}"#,
                Err(Rejection::NoForm),
                Err(Rejection::NoForm),
            ),
            (
                "other half of an encrypted pair",
                r#"{"recipients": []}"#,
                Err(Rejection::NoForm),
                Err(Rejection::NoForm),
            ),
            (
                "half a pair beside a uuid",
                r#"{"payload": "x", "uuid": "y"}"#,
                Err(Rejection::NoForm),
                Ok(Form::Unsigned),
            ),
            (
                "half a pair beside an unsigned member",
                r#"{"payload": "x", "dialog": []}"#,
                Ok(Form::Unsigned),
                Ok(Form::Unsigned),
            ),
        ];
        for (what, body, received, stored) in cases {
            let object = object(body);
            assert_eq!(form_of(&object), received, "received: {what}");
            assert_eq!(stored_form_of(&object), stored, "stored: {what}");
        }
    }
}
