// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A vCon's consent record: what the vCon may be read for, kept in the
//! tenant catalog beside the vCon and keyed by its uuid. It is metadata
//! of the server, not a member of the vCon: setting, replacing or
//! revoking it makes no version and changes no ETag. A tenant whose
//! setting `consent_required` is on lets a read of the vCon through only
//! as [`decide`] says; the routes store and show the record.
//!
//! The one JSON form below is the form a caller sends (without
//! `revoked_at`, which only the server sets), the form the routes answer
//! with, and the form the catalogs keep (a local catalog as text, a
//! PostgreSQL catalog sealed).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// The most purposes one record lists.
pub const MOST_PURPOSES: usize = 16;

/// The most characters one purpose has.
pub const MOST_PURPOSE_LENGTH: usize = 64;

/// The most characters `granted_by` has.
pub const MOST_GRANTED_BY: usize = 256;

/// How much of the vCon the record lets a reader see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// The masked view only (`?view=masked`).
    Summary,
    /// Every view.
    Full,
}

/// A consent record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consent {
    /// What the vCon may be read for: 1 to [`MOST_PURPOSES`] distinct
    /// tokens of `[a-z0-9_.-]`, each 1 to [`MOST_PURPOSE_LENGTH`]
    /// characters.
    pub purposes: Vec<String>,
    /// How much of the vCon those reads may see.
    pub scope: Scope,
    /// When the grant ends, if it does.
    pub expires_at: Option<OffsetDateTime>,
    /// Who or what granted it, as its setter wrote it: at most
    /// [`MOST_GRANTED_BY`] characters, never interpreted.
    pub granted_by: Option<String>,
    /// When the record was revoked: set by the server, never by a caller.
    pub revoked_at: Option<OffsetDateTime>,
}

/// Why a body is not a consent record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    /// Not a JSON object of the record's members, or one of them has the
    /// wrong type or is unknown, or `revoked_at` is in it.
    Shape,
    /// `purposes` is empty, has more than [`MOST_PURPOSES`], or repeats
    /// one.
    Purposes,
    /// A purpose is empty, longer than [`MOST_PURPOSE_LENGTH`] or has a
    /// character outside `[a-z0-9_.-]`.
    Purpose,
    /// `expires_at` is not an RFC 3339 time in UTC.
    ExpiresAt,
    /// `granted_by` is longer than [`MOST_GRANTED_BY`] characters.
    GrantedBy,
}

/// The record's JSON members, as a caller sends them and as it is kept.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    purposes: Vec<String>,
    scope: Scope,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    expires_at: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    granted_by: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    revoked_at: Option<String>,
}

/// A member that is there is a string: `null` is not one, so it is no
/// way to leave a member out.
fn present<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    String::deserialize(from).map(Some)
}

fn time_of(text: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(text, &Rfc3339)
        .ok()
        .filter(|at| at.offset().is_utc())
}

fn text_of(at: OffsetDateTime) -> String {
    // A UTC time within the years Rfc3339 writes always formats.
    at.format(&Rfc3339).unwrap_or_default()
}

/// Whether `purpose` is a token: 1 to [`MOST_PURPOSE_LENGTH`] characters
/// of `[a-z0-9_.-]`, as a record lists them and a `Purpose` header names
/// one.
#[must_use]
pub fn is_token(purpose: &str) -> bool {
    !purpose.is_empty()
        && purpose.len() <= MOST_PURPOSE_LENGTH
        && purpose
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-'))
}

impl Consent {
    /// The record a caller's request body sets, checked: `revoked_at` is
    /// not a member a caller may send.
    ///
    /// # Errors
    ///
    /// The [`Invalid`] reason the body is not a record a caller may set.
    pub fn from_request(body: &[u8]) -> Result<Consent, Invalid> {
        let wire: Wire = serde_json::from_slice(body).map_err(|_| Invalid::Shape)?;
        if wire.revoked_at.is_some() {
            return Err(Invalid::Shape);
        }
        if wire.purposes.is_empty() || wire.purposes.len() > MOST_PURPOSES {
            return Err(Invalid::Purposes);
        }
        if !wire.purposes.iter().all(|p| is_token(p)) {
            return Err(Invalid::Purpose);
        }
        let distinct: BTreeSet<&String> = wire.purposes.iter().collect();
        if distinct.len() != wire.purposes.len() {
            return Err(Invalid::Purposes);
        }
        let expires_at = wire
            .expires_at
            .as_deref()
            .map(|text| time_of(text).ok_or(Invalid::ExpiresAt))
            .transpose()?;
        if wire
            .granted_by
            .as_ref()
            .is_some_and(|by| by.chars().count() > MOST_GRANTED_BY)
        {
            return Err(Invalid::GrantedBy);
        }
        Ok(Consent {
            purposes: wire.purposes,
            scope: wire.scope,
            expires_at,
            granted_by: wire.granted_by,
            revoked_at: None,
        })
    }

    /// The record as the routes answer with it and the catalogs keep it.
    #[must_use]
    pub fn to_json(&self) -> Vec<u8> {
        let wire = Wire {
            purposes: self.purposes.clone(),
            scope: self.scope,
            expires_at: self.expires_at.map(text_of),
            granted_by: self.granted_by.clone(),
            revoked_at: self.revoked_at.map(text_of),
        };
        // A struct of strings and a list of strings always serializes.
        serde_json::to_vec(&wire).unwrap_or_default()
    }

    /// The record a catalog kept; None when the bytes are not one this
    /// build wrote.
    #[must_use]
    pub fn from_stored(bytes: &[u8]) -> Option<Consent> {
        let wire: Wire = serde_json::from_slice(bytes).ok()?;
        let time = |text: Option<String>| match text {
            None => Some(None),
            Some(text) => time_of(&text).map(Some),
        };
        Some(Consent {
            purposes: wire.purposes,
            scope: wire.scope,
            expires_at: time(wire.expires_at)?,
            granted_by: wire.granted_by,
            revoked_at: time(wire.revoked_at)?,
        })
    }
}

impl Consent {
    /// Whether the record allows anything at `now`: it is neither revoked
    /// nor past its end.
    #[must_use]
    pub fn in_force(&self, now: OffsetDateTime) -> bool {
        self.revoked_at.is_none() && self.expires_at.is_none_or(|end| now < end)
    }
}

/// What a list or a search is asked for: the purpose it names, and whether
/// its tenant requires consent. One that requires it shows only vCons that
/// a read for the purpose would be let through to; the default asks
/// nothing and shows them all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    /// The purpose named, one token ([`is_token`]).
    pub purpose: Option<String>,
    /// Whether the tenant's setting `consent_required` is on.
    pub required: bool,
}

impl Asked {
    /// Whether a vCon with the consent record `record` is shown.
    #[must_use]
    pub fn allows(&self, record: Option<&Consent>, view: View, now: OffsetDateTime) -> bool {
        // With no purpose named nothing is shown: no record lists "".
        !self.required
            || decide(
                record,
                self.purpose.as_deref().unwrap_or_default(),
                view,
                now,
            )
            .is_ok()
    }
}

/// What a read asks to see of the vCon, for [`decide`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The masked view (`?view=masked`): what a `summary` record allows.
    Masked,
    /// The vCon as stored, or a reveal of a part of it.
    Full,
}

/// Why a record does not let a read through. The first three are one
/// refusal to a caller: there is no consent in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The vCon has no record.
    NoRecord,
    /// The record was revoked.
    Revoked,
    /// The record's `expires_at` has come.
    Expired,
    /// The purpose is not one the record lists.
    PurposeNotAllowed,
    /// The record's scope is `summary` and the read asks for more than
    /// the masked view.
    ScopeTooNarrow,
}

/// Whether the record lets a read for `purpose` of `view` through at
/// `now`. The first of these that holds refuses: no record, revoked,
/// expired (at `expires_at` itself and after), a purpose the record does
/// not list, a `summary` scope with a view other than the masked one.
///
/// # Errors
///
/// The [`Refusal`] that holds first.
pub fn decide(
    record: Option<&Consent>,
    purpose: &str,
    view: View,
    now: OffsetDateTime,
) -> Result<(), Refusal> {
    let record = record.ok_or(Refusal::NoRecord)?;
    if record.revoked_at.is_some() {
        return Err(Refusal::Revoked);
    }
    if record.expires_at.is_some_and(|end| now >= end) {
        return Err(Refusal::Expired);
    }
    if !record.purposes.iter().any(|listed| listed == purpose) {
        return Err(Refusal::PurposeNotAllowed);
    }
    if record.scope == Scope::Summary && view != View::Masked {
        return Err(Refusal::ScopeTooNarrow);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::Value;
    use time::macros::datetime;

    use super::*;

    fn request(json: &str) -> Result<Consent, Invalid> {
        Consent::from_request(json.as_bytes())
    }

    #[test]
    fn a_record_with_every_member_is_read_as_sent() {
        let consent = request(
            r#"{"purposes": ["support", "qa.review"], "scope": "summary",
                "expires_at": "2027-01-02T03:04:05Z", "granted_by": "ticket 42"}"#,
        )
        .expect("a record");
        assert_eq!(consent.purposes, ["support", "qa.review"], "purposes");
        assert_eq!(consent.scope, Scope::Summary, "scope");
        assert_eq!(
            consent.expires_at,
            Some(datetime!(2027-01-02 03:04:05 UTC)),
            "expires_at"
        );
        assert_eq!(consent.granted_by.as_deref(), Some("ticket 42"), "by");
        assert_eq!(consent.revoked_at, None, "not revoked");
    }

    #[test]
    fn only_the_purposes_and_the_scope_are_required() {
        let consent = request(r#"{"purposes": ["a"], "scope": "full"}"#).expect("a record");
        assert_eq!(consent.expires_at, None, "no expiry");
        assert_eq!(consent.granted_by, None, "no granter");
    }

    #[test]
    fn a_stored_record_reads_back_as_written() {
        let mut consent = request(
            r#"{"purposes": ["x_1", "y-2"], "scope": "full",
                "expires_at": "2027-01-02T03:04:05.5Z", "granted_by": "é"}"#,
        )
        .expect("a record");
        consent.revoked_at = Some(datetime!(2026-12-09 10:00:00 UTC));
        assert_eq!(
            Consent::from_stored(&consent.to_json()),
            Some(consent),
            "the same record"
        );
    }

    #[test]
    fn a_caller_cannot_send_revoked_at_or_another_member() {
        for body in [
            r#"{"purposes": ["a"], "scope": "full", "revoked_at": "2027-01-02T03:04:05Z"}"#,
            r#"{"purposes": ["a"], "scope": "full", "extra": 1}"#,
        ] {
            assert_eq!(request(body).err(), Some(Invalid::Shape), "{body}");
        }
    }

    #[test]
    fn a_body_that_is_not_the_record_is_refused() {
        for body in [
            "",
            "[]",
            "null",
            r#"{"scope": "full"}"#,
            r#"{"purposes": ["a"]}"#,
            r#"{"purposes": ["a"], "scope": "everything"}"#,
            r#"{"purposes": "a", "scope": "full"}"#,
            r#"{"purposes": ["a"], "scope": "full", "granted_by": 7}"#,
        ] {
            assert_eq!(request(body).err(), Some(Invalid::Shape), "{body}");
        }
    }

    #[test]
    fn the_purposes_are_one_to_sixteen_and_distinct() {
        let many = |n: usize| {
            let list: Vec<String> = (0..n).map(|i| format!("\"p{i}\"")).collect();
            format!(r#"{{"purposes": [{}], "scope": "full"}}"#, list.join(","))
        };
        assert!(request(&many(16)).is_ok(), "sixteen");
        assert_eq!(request(&many(17)).err(), Some(Invalid::Purposes), "17");
        assert_eq!(request(&many(0)).err(), Some(Invalid::Purposes), "none");
        assert_eq!(
            request(r#"{"purposes": ["a", "b", "a"], "scope": "full"}"#).err(),
            Some(Invalid::Purposes),
            "a repeat"
        );
    }

    #[test]
    fn a_purpose_is_a_token_of_one_to_sixty_four_characters() {
        let with = |purpose: &str| format!(r#"{{"purposes": ["{purpose}"], "scope": "full"}}"#);
        assert!(request(&with(&"a".repeat(64))).is_ok(), "64");
        assert!(
            request(&with("a-b_c.d9")).is_ok(),
            "every kind of character"
        );
        for bad in ["", &"a".repeat(65), "A", "a b", "é", "a/b", "a:b"] {
            assert_eq!(request(&with(bad)).err(), Some(Invalid::Purpose), "{bad:?}");
        }
    }

    #[test]
    fn the_expiry_is_an_rfc_3339_time_in_utc() {
        let with =
            |at: &str| format!(r#"{{"purposes": ["a"], "scope": "full", "expires_at": "{at}"}}"#);
        assert!(
            request(&with("2027-01-02T03:04:05+00:00")).is_ok(),
            "+00:00"
        );
        for bad in [
            "tomorrow",
            "2027-01-02",
            "2027-01-02T03:04:05",
            "2027-01-02T03:04:05+01:00",
            "",
        ] {
            assert_eq!(request(&with(bad)).err(), Some(Invalid::ExpiresAt), "{bad}");
        }
    }

    #[test]
    fn a_member_that_is_null_is_refused_not_read_as_absent() {
        for member in ["granted_by", "expires_at"] {
            let body = format!(r#"{{"purposes": ["a"], "scope": "full", "{member}": null}}"#);
            assert_eq!(
                request(&body).err(),
                Some(Invalid::Shape),
                "{member}: null is not a string, as the schema says"
            );
        }
    }

    #[test]
    fn the_schema_s_expiry_pattern_takes_nothing_the_route_refuses() {
        let doc: Value = serde_json::from_str(crate::api::OPENAPI).expect("the document");
        let pattern =
            doc["components"]["schemas"]["ConsentRequest"]["properties"]["expires_at"]["pattern"]
                .as_str()
                .expect("expires_at has a pattern, for UTC alone");
        let pattern = regex_lite::Regex::new(pattern).expect("a pattern");
        let with =
            |at: &str| format!(r#"{{"purposes": ["a"], "scope": "full", "expires_at": "{at}"}}"#);
        for at in [
            "2000-01-01T00:00:00Z",
            "2000-01-01T00:00:00z",
            "2000-01-01t00:00:00Z",
            "2000-01-01T00:00:00+00:00",
            "2000-01-01T00:00:00-00:00",
            "2000-01-01T00:00:00.5Z",
            "2000-01-01T00:00:00.123456789012Z",
            "2000-01-01T23:59:60Z",
            "2000-01-01T24:00:00Z",
            "0000-01-01T00:00:00Z",
            "9999-12-31T23:59:59Z",
            "2000-01-01T00:00:00+00:01",
            "2000-01-01T00:00:00-01:00",
            "2000-01-01T00:00:00+23:59",
        ] {
            if pattern.is_match(at) {
                assert!(
                    request(&with(at)).is_ok(),
                    "{at}: the schema allows it, so the route takes it"
                );
            }
        }
        for at in [
            "2000-01-01T00:00:00Z",
            "2000-01-01T00:00:00+00:00",
            "2000-01-01T00:00:00-00:00",
            "2000-01-01T00:00:00.5Z",
        ] {
            assert!(pattern.is_match(at), "{at}: a time in UTC is allowed");
        }
        for at in ["2000-01-01T00:00:00+00:01", "2000-01-01T00:00:00-01:00"] {
            assert!(!pattern.is_match(at), "{at}: another offset is not UTC");
        }
    }

    #[test]
    fn granted_by_is_at_most_256_characters() {
        let with =
            |by: &str| format!(r#"{{"purposes": ["a"], "scope": "full", "granted_by": "{by}"}}"#);
        assert!(request(&with(&"é".repeat(256))).is_ok(), "256 characters");
        assert_eq!(
            request(&with(&"é".repeat(257))).err(),
            Some(Invalid::GrantedBy),
            "257"
        );
    }

    #[test]
    fn bytes_that_are_not_a_record_are_not_read_back() {
        for bytes in [
            &b"not json"[..],
            br#"{"purposes": ["a"]}"#,
            br#"{"purposes": ["a"], "scope": "full", "revoked_at": "soon"}"#,
        ] {
            assert_eq!(Consent::from_stored(bytes), None, "{bytes:?}");
        }
    }

    fn held(scope: &str, extra: &str) -> Consent {
        request(&format!(
            r#"{{"purposes": ["support", "qa"], "scope": "{scope}"{extra}}}"#
        ))
        .expect("a record")
    }

    const NOW: OffsetDateTime = datetime!(2027-06-01 12:00:00 UTC);

    #[test]
    fn a_listed_purpose_and_a_view_the_scope_allows_are_let_through() {
        for (scope, view) in [
            ("full", View::Full),
            ("full", View::Masked),
            ("summary", View::Masked),
        ] {
            for purpose in ["support", "qa"] {
                assert_eq!(
                    decide(Some(&held(scope, "")), purpose, view, NOW),
                    Ok(()),
                    "{scope} record, {purpose}, {view:?}"
                );
            }
        }
    }

    #[test]
    fn no_record_is_refused() {
        assert_eq!(
            decide(None, "support", View::Masked, NOW),
            Err(Refusal::NoRecord),
            "nothing to rely on"
        );
    }

    #[test]
    fn a_revoked_record_grants_nothing_whatever_else_holds() {
        let mut record = held("full", "");
        record.revoked_at = Some(datetime!(2027-01-01 00:00:00 UTC));
        assert_eq!(
            decide(Some(&record), "support", View::Full, NOW),
            Err(Refusal::Revoked),
            "revoked"
        );
        assert_eq!(
            decide(Some(&record), "other", View::Full, NOW),
            Err(Refusal::Revoked),
            "revoked comes before the purpose"
        );
    }

    #[test]
    fn a_record_grants_nothing_at_its_expiry_or_after_and_something_before() {
        let record = held("full", r#", "expires_at": "2027-06-01T12:00:00Z""#);
        assert_eq!(
            decide(Some(&record), "support", View::Full, NOW),
            Err(Refusal::Expired),
            "at the instant"
        );
        assert_eq!(
            decide(
                Some(&record),
                "support",
                View::Full,
                NOW + time::Duration::days(1)
            ),
            Err(Refusal::Expired),
            "after"
        );
        assert_eq!(
            decide(
                Some(&record),
                "support",
                View::Full,
                NOW - time::Duration::nanoseconds(1)
            ),
            Ok(()),
            "a moment before"
        );
    }

    #[test]
    fn a_purpose_the_record_does_not_list_is_refused() {
        for purpose in ["marketing", "suppor", "support2", "SUPPORT", ""] {
            assert_eq!(
                decide(Some(&held("full", "")), purpose, View::Full, NOW),
                Err(Refusal::PurposeNotAllowed),
                "{purpose:?} is not listed"
            );
        }
    }

    #[test]
    fn a_summary_record_allows_the_masked_view_alone() {
        assert_eq!(
            decide(Some(&held("summary", "")), "support", View::Full, NOW),
            Err(Refusal::ScopeTooNarrow),
            "the stored body, and a reveal, are more than the masked view"
        );
        assert_eq!(
            decide(Some(&held("summary", "")), "marketing", View::Full, NOW),
            Err(Refusal::PurposeNotAllowed),
            "the purpose is judged before the scope"
        );
    }
}
