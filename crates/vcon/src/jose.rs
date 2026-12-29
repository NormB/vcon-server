// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The JOSE members and headers of a signed (JWS) or encrypted (JWE) vCon.
//! These are the rules a reader without keys can check: no signature is
//! verified here and nothing is decrypted.
//!
//! A signature is judged by the version of the vCon it signs. Syntax 0.5.0
//! follows section 6.2 of draft-ietf-vcon-vcon-core-05, and syntax 0.4.0
//! section 5.2 of draft-ietf-vcon-vcon-core-04:
//!
//! | Rule | 0.4.0 | 0.5.0 |
//! |---|---|---|
//! | `header` and `signature` | there | there |
//! | `protected` | there, even for an empty header | there only for a header with a parameter |
//! | `alg` | in either header | in either header, and not `none` |
//! | `x5c` or `x5u` | in `header` | in `header` |
//! | A parameter in both headers | taken with one value, refused with two | refused |
//!
//! Core-04 5.2.2 asks for `alg` in `header`. Writers of 0.4.0 that protect
//! `alg` instead, as RFC 7515 advises and core-05 allows, are taken: their
//! signatures cover the algorithm. Appendix A.1 of core-05 says that some
//! writers of 0.4.0 repeated a parameter, with one value, in more than one
//! header, and lets a reader take such a vCon; core-04's own signed
//! example does.
//!
//! A vCon that does not say its version is taken when its signatures meet
//! the rules of either. An encrypted vCon's version cannot be read, so it
//! is held to core-05 6.3 alone: its members, the header places, which
//! admit each place core-04 5.3 gives `alg` and `enc`, and no parameter in
//! more than one of them, whatever its values. Core-04's own encrypted
//! example, with `enc` in three headers, is refused.

use serde_json::{Map, Value};

use crate::json::parse_within;
use crate::read::{MAX_CRIT_NAMES, MAX_JSON_MEMORY, MAX_RECIPIENTS, MAX_SIGNATURES, Rejection};
use crate::rules::{Kind, Location, Version, Violation};
use crate::write::is_https;

/// The version of the vCon syntax, as the top-level `vcon` member says it
/// (core-05 4.1.1): the rules a vCon is checked by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Syntax {
    /// `"vcon": "0.4.0"`: draft-ietf-vcon-vcon-core-04.
    V04,
    /// `"vcon": "0.5.0"`: draft-ietf-vcon-vcon-core-05.
    V05,
    /// No `vcon` member that names one of the two: the vCon is taken when
    /// it meets the rules of either.
    Undeclared,
}

impl Syntax {
    /// The syntax an unsigned vCon says it is written in.
    pub(crate) fn of(vcon: &Map<String, Value>) -> Syntax {
        match vcon.get("vcon") {
            Some(Value::String(version)) if version == "0.4.0" => Syntax::V04,
            Some(Value::String(version)) if version == "0.5.0" => Syntax::V05,
            _ => Syntax::Undeclared,
        }
    }
}

/// What the signatures read so far break, under the rules of each version:
/// the first rule found, from the outermost layer in.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Profile {
    v04: Option<Rejection>,
    v05: Option<Rejection>,
}

impl Profile {
    /// Notes that a signature breaks a rule of core-04.
    fn breaks_v04(&mut self, rule: Rejection) {
        self.v04.get_or_insert(rule);
    }

    /// Notes that a signature breaks a rule of core-05.
    fn breaks_v05(&mut self, rule: Rejection) {
        self.v05.get_or_insert(rule);
    }

    /// The rule the signatures break whatever version the vCon is in, if
    /// they break one of each: the one of core-05.
    fn in_every_version(&self) -> Result<(), Rejection> {
        match (&self.v04, &self.v05) {
            (Some(_), Some(rule)) => Err(rule.clone()),
            _ => Ok(()),
        }
    }

    /// For signatures that meet the rules of one version only: that
    /// version, and the rule of the other that they break. A vCon that
    /// does not say its own version is then one of that version, and its
    /// body is held to it.
    pub(crate) fn one_version(&self) -> Option<(Version, Rejection)> {
        match (&self.v04, &self.v05) {
            (Some(rule), None) => Some((Version::V0_5_0, rule.clone())),
            (None, Some(rule)) => Some((Version::V0_4_0, rule.clone())),
            _ => None,
        }
    }

    /// Whether the signatures meet the rules of the version `syntax`, or
    /// of either version for a vCon that does not say its own.
    pub(crate) fn judge(self, syntax: Syntax) -> Result<(), Rejection> {
        let broken = match syntax {
            Syntax::V04 => self.v04,
            Syntax::V05 => self.v05,
            Syntax::Undeclared => self.v04.and(self.v05),
        };
        broken.map_or(Ok(()), Err)
    }
}

/// Checks one Signature Object and its two headers, notes in `profile`
/// each rule it breaks in one version only, and adds every `uuid` the
/// headers carry to `uuids`.
///
/// In both versions it has a `header` object and a `signature`; no name is
/// in both headers with two values; `alg` is in one of them; `header` has
/// `x5c` or `x5u`. Core-04 (5.2.1) asks for a `protected` member. Core-05
/// (6.2.1, 6.2.2) asks for no `protected` member when the protected header
/// is empty, for an `alg` that is not `none`, and for no name in both
/// headers at all.
///
/// # Errors
///
/// The rule the signature breaks in both versions, or one it breaks in
/// one version when `profile` already holds one for the other.
pub(crate) fn check_signature(
    entry: &Value,
    profile: &mut Profile,
    uuids: &mut Vec<Value>,
) -> Result<(), Rejection> {
    let Value::Object(entry) = entry else {
        return Err(Rejection::BadJws);
    };
    let Some(Value::Object(header)) = entry.get("header") else {
        return Err(Rejection::BadJws);
    };
    let protected = match entry.get("protected") {
        None => {
            profile.breaks_v04(Rejection::BadJws);
            Map::new()
        }
        // The spelling of an empty header, for a writer that must write
        // the member.
        Some(Value::String(text)) if text.is_empty() => Map::new(),
        Some(value) => protected_header(value, Rejection::BadJws)?,
    };
    if protected.is_empty() && entry.contains_key("protected") {
        profile.breaks_v05(Rejection::BadJws);
    }
    if repeated(&protected, header)? {
        profile.breaks_v05(Rejection::RepeatedHeaderParameter);
    }
    let unsecured = match protected.get("alg").or_else(|| header.get("alg")) {
        None => return Err(Rejection::MissingAlgorithm),
        Some(Value::String(alg)) if !alg.is_empty() => alg.eq_ignore_ascii_case("none"),
        Some(_) => return Err(Rejection::BadJws),
    };
    // RFC 7518 writes `none` in lower case; a verifier that compares
    // without case would take another spelling for it too.
    if unsecured {
        profile.breaks_v05(Rejection::AlgNone);
    }
    // Only `none` has a signature of no octets (RFC 7518, 3.6).
    match entry.get("signature") {
        Some(Value::String(signature)) if unsecured && signature.is_empty() => {}
        Some(signature) if is_base64url(signature) => {}
        _ => return Err(Rejection::BadJws),
    }
    for parameters in [header, &protected] {
        check_chain(parameters)?;
    }
    // The chain is found without verifying anything only in `header`.
    if !header.contains_key("x5c") && !header.contains_key("x5u") {
        return Err(Rejection::MissingChain);
    }
    // Only text can be a uuid; anything else is no uuid of any vCon, and is
    // not copied, since it may be as large as the body.
    for value in [header.get("uuid"), protected.get("uuid")]
        .into_iter()
        .flatten()
    {
        uuids.push(match value {
            Value::String(text) => Value::String(text.clone()),
            _ => Value::Null,
        });
    }
    profile.in_every_version()
}

/// Whether a name of `one` header is in the `other` too, with the same
/// value.
///
/// # Errors
///
/// [`Rejection::RepeatedHeaderParameter`] when a name is in both with two
/// values: no version of the draft takes that.
fn repeated(one: &Map<String, Value>, other: &Map<String, Value>) -> Result<bool, Rejection> {
    let mut found = false;
    for (name, value) in one {
        match other.get(name) {
            None => {}
            Some(again) if again == value => found = true,
            Some(_) => return Err(Rejection::RepeatedHeaderParameter),
        }
    }
    Ok(found)
}

/// Checks the `x5c` and the `x5u` of one header, where it has them: `x5c`
/// is an array of one or more base64 strings (RFC 7515, 4.1.6) and `x5u`
/// an https URL (core-05 6.2.2).
fn check_chain(parameters: &Map<String, Value>) -> Result<(), Rejection> {
    match parameters.get("x5c") {
        None => {}
        Some(Value::Array(certificates))
            if !certificates.is_empty() && certificates.iter().all(is_base64) => {}
        Some(_) => return Err(Rejection::BadChain),
    }
    match parameters.get("x5u") {
        None => {}
        Some(Value::String(url)) if is_https(url) => {}
        Some(_) => return Err(Rejection::BadChain),
    }
    Ok(())
}

/// Checks the members and the headers of an encrypted vCon (core-05 6.3).
///
/// `unprotected` is an object; `iv`, `ciphertext` and `tag` are base64url;
/// `recipients` holds one object or more; `protected`, when present,
/// decodes to an object with a member. `enc` is in the protected header or
/// in `unprotected`, and `alg` in one of those or in the `header` of each
/// recipient. No name is in more than one of the protected header,
/// `unprotected` and a recipient's `header`, with one value or with two
/// ("a header parameter MUST NOT be present in more than one of these
/// locations"): the version of the vCon inside cannot be read, so what
/// Appendix A.1 lets a reader take of a 0.4.0 vCon is not taken of it.
/// Two recipients may each name a parameter in their own headers.
pub(crate) fn check_encrypted(object: &Map<String, Value>) -> Result<(), Rejection> {
    let Some(Value::Object(unprotected)) = object.get("unprotected") else {
        return Err(Rejection::BadJwe);
    };
    // An empty protected header has no `protected` member (RFC 7516, 7.2.1).
    let protected = match object.get("protected") {
        None => Map::new(),
        Some(value) => match protected_header(value, Rejection::BadJwe)? {
            header if header.is_empty() => return Err(Rejection::BadJwe),
            header => header,
        },
    };
    if !["iv", "ciphertext", "tag"]
        .iter()
        .all(|member| object.get(*member).is_some_and(is_base64url))
    {
        return Err(Rejection::BadJwe);
    }
    if !object.get("aad").is_none_or(is_base64url) {
        return Err(Rejection::BadJwe);
    }
    let headers = recipient_headers(object)?;
    let mut again = repeated(&protected, unprotected)?;
    for header in headers.iter().flatten() {
        again |= repeated(header, &protected)?;
        again |= repeated(header, unprotected)?;
    }
    if again {
        return Err(Rejection::RepeatedHeaderParameter);
    }
    let shared = |name: &str| protected.get(name).or_else(|| unprotected.get(name));
    // enc is the same for every recipient, so it is in a shared header.
    algorithm(shared("enc"))?;
    match shared("alg") {
        Some(alg) => algorithm(Some(alg)),
        None => headers
            .iter()
            .try_for_each(|header| algorithm(header.and_then(|header| header.get("alg")))),
    }
}

/// The `header` of each Recipient Object (core-05 6.3.2), `None` for a
/// recipient without one. `recipients` must hold one object or more, each
/// with a `header` that is an object and an `encrypted_key` that is
/// base64url, where it has them. An `encrypted_key` of no characters is
/// taken as one that is absent: the draft has the member "present when
/// the JWE Encrypted Key is not empty", and RFC 7516 (7.2.1) asks no more
/// of a reader. JOSE libraries write the empty string for an algorithm
/// that wraps no key (direct key agreement, a direct key), so a reader
/// that refused it would refuse their vCons.
fn recipient_headers(
    object: &Map<String, Value>,
) -> Result<Vec<Option<&Map<String, Value>>>, Rejection> {
    let Some(Value::Array(recipients)) = object.get("recipients") else {
        return Err(Rejection::BadJwe);
    };
    if recipients.len() > MAX_RECIPIENTS {
        return Err(Rejection::TooManyRecipients(recipients.len()));
    }
    if recipients.is_empty() {
        return Err(Rejection::BadJwe);
    }
    recipients
        .iter()
        .map(|recipient| {
            let Value::Object(recipient) = recipient else {
                return Err(Rejection::BadJwe);
            };
            let wrapped = recipient.get("encrypted_key");
            if !wrapped.is_none_or(|key| key == "" || is_base64url(key)) {
                return Err(Rejection::BadJwe);
            }
            match recipient.get("header") {
                None => Ok(None),
                Some(Value::Object(header)) => Ok(Some(header)),
                Some(_) => Err(Rejection::BadJwe),
            }
        })
        .collect()
}

/// An `alg` or `enc` of a JWE: it must be there, as a string that is not
/// empty.
fn algorithm(value: Option<&Value>) -> Result<(), Rejection> {
    match value {
        None => Err(Rejection::MissingAlgorithm),
        Some(Value::String(name)) if !name.is_empty() => Ok(()),
        Some(_) => Err(Rejection::BadJwe),
    }
}

/// The most memory the values of one protected header may take: a part of
/// [`MAX_JSON_MEMORY`] for each of the signatures a layer may have.
pub(crate) const HEADER_MEMORY: usize = MAX_JSON_MEMORY / MAX_SIGNATURES;

/// The protected header a `protected` member carries: base64url of one
/// JSON object; anything else is `malformed`.
fn protected_header(value: &Value, malformed: Rejection) -> Result<Map<String, Value>, Rejection> {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    let Value::String(text) = value else {
        return Err(malformed);
    };
    let Ok(bytes) = URL_SAFE_NO_PAD.decode(text) else {
        return Err(malformed);
    };
    parse_within(&bytes, &mut { HEADER_MEMORY }).map_err(|refused| match refused {
        Rejection::NotJson => malformed,
        other => other,
    })
}

/// Whether `value` is a string of base64url without padding (RFC 7515,
/// section 2) that encodes one octet or more.
fn is_base64url(value: &Value) -> bool {
    matches!(value, Value::String(text) if encodes_octets(text.as_bytes(), b'-', b'_'))
}

/// Whether `value` is a string of base64 with its padding (RFC 4648,
/// section 4) that encodes one octet or more.
fn is_base64(value: &Value) -> bool {
    let Value::String(text) = value else {
        return false;
    };
    let text = text.as_bytes();
    let digits = match text {
        [digits @ .., b'=', b'='] if digits.len() % 4 == 2 => digits,
        [digits @ .., b'='] if digits.len() % 4 == 3 => digits,
        digits if digits.len() % 4 == 0 => digits,
        _ => return false,
    };
    encodes_octets(digits, b'+', b'/')
}

/// Whether every byte of `text` is a base64 digit, with `d62` and `d63` for
/// the values 62 and 63. A recording's body is megabytes of them: within a
/// block no byte ends the loop early, so the compiler tests many at once.
pub(crate) fn only_digits(text: &[u8], d62: u8, d63: u8) -> bool {
    text.chunks(64).all(|block| {
        block.iter().fold(true, |all, &byte| {
            all & (byte.is_ascii_alphanumeric() | (byte == d62) | (byte == d63))
        })
    })
}

/// Whether `digits` are base64 digits, with `d62` and `d63` for the values
/// 62 and 63, that encode one octet or more and leave no bit over: what
/// the base64 crate's decoders take, without the decoded copy.
fn encodes_octets(digits: &[u8], d62: u8, d63: u8) -> bool {
    let value = |digit: u8| match digit {
        b'A'..=b'Z' => Some(digit - b'A'),
        b'a'..=b'z' => Some(digit - b'a' + 26),
        b'0'..=b'9' => Some(digit - b'0' + 52),
        _ if digit == d62 => Some(62),
        _ if digit == d63 => Some(63),
        _ => None,
    };
    let Some((&last, rest)) = digits.split_last() else {
        return false;
    };
    // The last digit of a group of two carries four unused bits, and of a
    // group of three two: they must be zero.
    let unused = match digits.len() % 4 {
        0 => 0,
        2 => 0b1111,
        3 => 0b11,
        _ => return false,
    };
    only_digits(rest, d62, d63) && value(last).is_some_and(|last| last & unused == 0)
}

/// The parameters RFC 7515 (section 4.1) defines for a JWS: `crit` must
/// name none of them.
pub(crate) const JWS_PARAMETERS: &[&str] = &[
    "alg", "jku", "jwk", "kid", "x5u", "x5c", "x5t", "x5t#S256", "typ", "cty", "crit",
];

/// The parameters RFC 7516 (section 4.1) and RFC 7518 (section 4) define
/// for a JWE: `crit` must name none of them.
pub(crate) const JWE_PARAMETERS: &[&str] = &[
    "alg", "enc", "zip", "jku", "jwk", "kid", "x5u", "x5c", "x5t", "x5t#S256", "typ", "cty",
    "crit", "epk", "apu", "apv", "iv", "tag", "p2s", "p2c",
];

/// Why a `crit` parameter keeps a JWS or a JWE from being used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Crit {
    /// It is not as RFC 7515 (section 4.1.11) says.
    Malformed,
    /// It lists this many names, more than [`MAX_CRIT_NAMES`].
    TooMany(usize),
    /// It names an extension. This crate knows none.
    Unknown,
}

/// Checks the `crit` of a JWS or a JWE (RFC 7515, section 4.1.11; RFC 7516,
/// section 4.1.13): `protected` is its protected header, `others` are the
/// headers that nothing protects, and `defined` the parameters that the
/// standards define. A `crit` belongs in the protected header, and is a
/// list, not empty, of the names of extensions, each once and each a
/// parameter of these headers. The recipient must know every one. A list of
/// more than [`MAX_CRIT_NAMES`] is refused for its length, whatever it names.
pub(crate) fn crit(
    protected: &Map<String, Value>,
    others: &[&Map<String, Value>],
    defined: &[&str],
) -> Result<(), Crit> {
    if others.iter().any(|header| header.contains_key("crit")) {
        return Err(Crit::Malformed);
    }
    let Some(crit) = protected.get("crit") else {
        return Ok(());
    };
    let Value::Array(names) = crit else {
        return Err(Crit::Malformed);
    };
    if names.len() > MAX_CRIT_NAMES {
        return Err(Crit::TooMany(names.len()));
    }
    let well_formed = !names.is_empty()
        && names.iter().enumerate().all(|(at, value)| {
            value.as_str().is_some_and(|name| {
                !defined.contains(&name)
                    && !names[..at].contains(value)
                    && (protected.contains_key(name)
                        || others.iter().any(|header| header.contains_key(name)))
            })
        });
    Err(if well_formed {
        Crit::Unknown
    } else {
        Crit::Malformed
    })
}

/// What core-05 asks with SHOULD of the headers of a signed or encrypted
/// vCon and of a gzipped one, by id, with what each says. A vCon that
/// leaves one out is taken with a warning ([`crate::rules::stated`]).
pub(crate) const ADVICE: &[(&str, &str)] = &[
    (
        "6.2.2-should-protected-alg",
        "A signature's alg SHOULD be in its protected header.",
    ),
    ("6.2.2-should-rs256", "A signature's alg SHOULD be RS256."),
    (
        "6.2.2-should-uuid",
        "A signature's header SHOULD carry the vCon's uuid.",
    ),
    (
        "6.3.1-should-cty",
        "The cty of an encrypted vCon SHOULD be application/vcon or application/vcon+gzip.",
    ),
    (
        "6.3.1-should-enc",
        "The enc of an encrypted vCon SHOULD be A256CBC-HS512.",
    ),
    (
        "6.3.3-should-rsa-oaep",
        "A recipient's alg SHOULD be RSA-OAEP.",
    ),
    (
        "6.4-should-gzip-type",
        "A gzipped vCon SHOULD be identified by the media type application/vcon+gzip where \
         a media type is given.",
    ),
];

/// Adds the advice `id` at `at` to `out`, unless it is there already: a
/// warning names the first place only.
pub(crate) fn note(out: &mut Vec<Violation>, id: &'static str, kind: Kind, at: Location) {
    if !out.iter().any(|warning| warning.rule == id) {
        out.push(Violation {
            rule: id,
            version: Version::V0_5_0,
            kind,
            at,
        });
    }
}

/// The advice of section 6.2.2 that the signatures of one signed layer,
/// already checked, do not follow.
pub(crate) fn signed_advice(layer: &Map<String, Value>, out: &mut Vec<Violation>) {
    let Some(Value::Array(signatures)) = layer.get("signatures") else {
        return;
    };
    for (i, entry) in signatures.iter().enumerate() {
        let at = Location::element("signatures", i);
        let protected = entry
            .get("protected")
            .filter(|value| value.as_str() != Some(""))
            .and_then(|value| protected_header(value, Rejection::BadJws).ok())
            .unwrap_or_default();
        let header = entry.get("header").and_then(Value::as_object);
        let alg = protected
            .get("alg")
            .or_else(|| header.and_then(|header| header.get("alg")));
        if !protected.contains_key("alg") {
            note(
                out,
                "6.2.2-should-protected-alg",
                Kind::MemberType,
                at.key("protected"),
            );
        }
        if alg.and_then(Value::as_str) != Some("RS256") {
            note(
                out,
                "6.2.2-should-rs256",
                Kind::MemberType,
                at.key("header").key("alg"),
            );
        }
        if !header.is_some_and(|header| header.contains_key("uuid")) {
            note(
                out,
                "6.2.2-should-uuid",
                Kind::MemberType,
                at.key("header").key("uuid"),
            );
        }
    }
}

/// The advice of sections 6.3.1 and 6.3.3 that an encrypted vCon, already
/// checked, does not follow.
pub(crate) fn encrypted_advice(object: &Map<String, Value>, out: &mut Vec<Violation>) {
    let protected = object
        .get("protected")
        .and_then(|value| protected_header(value, Rejection::BadJwe).ok())
        .unwrap_or_default();
    let unprotected = object.get("unprotected").and_then(Value::as_object);
    let shared = |name: &str| {
        protected
            .get(name)
            .or_else(|| unprotected.and_then(|header| header.get(name)))
            .and_then(Value::as_str)
    };
    if !matches!(
        shared("cty"),
        Some("application/vcon" | "application/vcon+gzip")
    ) {
        note(
            out,
            "6.3.1-should-cty",
            Kind::MemberType,
            Location::top("unprotected").key("cty"),
        );
    }
    if shared("enc") != Some("A256CBC-HS512") {
        note(
            out,
            "6.3.1-should-enc",
            Kind::MemberType,
            Location::top("unprotected").key("enc"),
        );
    }
    let recipients = object
        .get("recipients")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for (i, recipient) in recipients.iter().enumerate() {
        let alg = shared("alg").or_else(|| {
            recipient
                .get("header")
                .and_then(|header| header.get("alg"))
                .and_then(Value::as_str)
        });
        if alg != Some("RSA-OAEP") {
            let at = Location::element("recipients", i).key("header").key("alg");
            note(out, "6.3.3-should-rsa-oaep", Kind::MemberType, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use proptest::prelude::{any, prop_assert, prop_assert_eq, proptest};
    use serde_json::json;

    use super::*;

    const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

    // The URLs of the x5u cases.
    const CHAIN_URL: &str = "https://example.com/chain.pem";
    const UPPER_URL: &str = "HTTPS://example.com/chain.pem";
    const PLAIN_URL: &str = "http://example.com/chain.pem";
    const HOST_URL: &str = "https://example.com/";
    const NO_HOST_URL: &str = "https://";

    fn b64(bytes: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }

    fn protected(header: &Value) -> String {
        b64(header.to_string().as_bytes())
    }

    fn chain() -> Value {
        json!([STANDARD.encode(b"a certificate")])
    }

    /// A Signature Object as core-05 Appendix B.6 writes one: `alg` in the
    /// protected header, `x5c` and `uuid` in `header`.
    fn signature() -> Value {
        json!({
            "header": {"x5c": chain(), "uuid": ID},
            "protected": protected(&json!({"alg": "RS256"})),
            "signature": b64(b"a signature"),
        })
    }

    /// `signature()` with `member` set to `value`, or removed for `None`.
    fn signature_with(member: &str, value: Option<Value>) -> Value {
        let mut entry = signature();
        let object = entry.as_object_mut().expect("an object");
        match value {
            Some(value) => object.insert(member.to_owned(), value),
            None => object.remove(member),
        };
        entry
    }

    const EVERY_SYNTAX: [Syntax; 3] = [Syntax::V04, Syntax::V05, Syntax::Undeclared];

    /// The uuids of `entry`'s headers, once it is judged as the signature
    /// of a vCon of `syntax`.
    fn checked(entry: &Value, syntax: Syntax) -> Result<Vec<Value>, Rejection> {
        let mut uuids = Vec::new();
        let mut profile = Profile::default();
        check_signature(entry, &mut profile, &mut uuids)?;
        profile.judge(syntax).map(|()| uuids)
    }

    /// The same refusal in each of the three.
    fn refused(rule: Rejection) -> [Result<(), Rejection>; 3] {
        EVERY_SYNTAX.map(|_| Err(rule.clone()))
    }

    /// What `entry` is answered with as the signature of a 0.4.0 vCon, of a
    /// 0.5.0 one, and of one that does not say its version.
    fn by_syntax(entry: &Value) -> [Result<(), Rejection>; 3] {
        EVERY_SYNTAX.map(|syntax| checked(entry, syntax).map(|_| ()))
    }

    #[test]
    fn the_syntax_is_read_from_the_vcon_member() {
        let cases = [
            (json!({"vcon": "0.4.0"}), Syntax::V04),
            (json!({"vcon": "0.5.0"}), Syntax::V05),
            (json!({}), Syntax::Undeclared),
            (json!({"vcon": "0.3.0"}), Syntax::Undeclared),
            (json!({"vcon": 0.5}), Syntax::Undeclared),
            (json!({"sessions": []}), Syntax::Undeclared),
        ];
        for (vcon, syntax) in cases {
            assert_eq!(
                Syntax::of(vcon.as_object().expect("an object")),
                syntax,
                "{vcon}"
            );
        }
    }

    #[test]
    fn a_signature_object_of_both_profiles_is_taken_in_every_version() {
        let cases = [
            (
                "alg protected, x5c in header (core-05 B.6)",
                signature(),
                vec![json!(ID)],
            ),
            (
                "alg in header, cty protected (core-04 5.2.2)",
                json!({
                    "header": {"alg": "RS256", "x5c": chain(), "uuid": ID},
                    "protected": protected(&json!({"cty": "application/vcon"})),
                    "signature": b64(b"s"),
                }),
                vec![json!(ID)],
            ),
            (
                "x5u instead of x5c",
                signature_with("header", Some(json!({"x5u": CHAIN_URL}))),
                vec![],
            ),
            (
                "x5c and x5u",
                signature_with("header", Some(json!({"x5c": chain(), "x5u": UPPER_URL}))),
                vec![],
            ),
            (
                "other JWS parameters",
                signature_with(
                    "header",
                    Some(json!({"x5c": chain(), "kid": "key-1", "x5t#S256": "abc"})),
                ),
                vec![],
            ),
            (
                "a uuid in the protected header is read too",
                json!({
                    "header": {"x5c": chain()},
                    "protected": protected(&json!({"alg": "RS256", "uuid": ID})),
                    "signature": b64(b"s"),
                }),
                vec![json!(ID)],
            ),
        ];
        for (what, entry, uuids) in cases {
            for syntax in EVERY_SYNTAX {
                assert_eq!(
                    checked(&entry, syntax),
                    Ok(uuids.clone()),
                    "{what}, {syntax:?}"
                );
            }
        }
    }

    #[test]
    fn each_version_has_its_own_rules() {
        let in_header = json!({"alg": "RS256", "x5c": chain()});
        let unsecured = json!({"alg": "none", "x5c": chain()});
        let cases = [
            (
                "no protected member, which core-04 5.2.1 asks for",
                json!({"header": in_header, "signature": b64(b"s")}),
                [Err(Rejection::BadJws), Ok(()), Ok(())],
            ),
            (
                "an empty protected member, which core-05 6.2.1 forbids",
                json!({"header": in_header, "protected": "", "signature": b64(b"s")}),
                [Ok(()), Err(Rejection::BadJws), Ok(())],
            ),
            (
                "a protected member of an object with no parameter",
                json!({
                    "header": in_header,
                    "protected": protected(&json!({})),
                    "signature": b64(b"s"),
                }),
                [Ok(()), Err(Rejection::BadJws), Ok(())],
            ),
            (
                "alg none, which core-05 6.2.2 forbids, with its signature of no octets",
                json!({
                    "header": {"x5c": chain()},
                    "protected": protected(&json!({"alg": "none"})),
                    "signature": "",
                }),
                [Ok(()), Err(Rejection::AlgNone), Ok(())],
            ),
            (
                "alg None in header",
                json!({
                    "header": {"alg": "None", "x5c": chain()},
                    "protected": protected(&json!({"typ": "JWT"})),
                    "signature": b64(b"s"),
                }),
                [Ok(()), Err(Rejection::AlgNone), Ok(())],
            ),
            (
                "alg in both headers with one value, as core-04 A.6 has it",
                json!({
                    "header": in_header,
                    "protected": protected(&json!({"alg": "RS256"})),
                    "signature": b64(b"s"),
                }),
                [Ok(()), Err(Rejection::RepeatedHeaderParameter), Ok(())],
            ),
            (
                "x5c and uuid in both headers with one value",
                json!({
                    "header": {"x5c": chain(), "uuid": ID},
                    "protected": protected(&json!({"alg": "RS256", "x5c": chain(), "uuid": ID})),
                    "signature": b64(b"s"),
                }),
                [Ok(()), Err(Rejection::RepeatedHeaderParameter), Ok(())],
            ),
            (
                "alg none and no protected member: a rule of each version",
                json!({"header": unsecured, "signature": ""}),
                refused(Rejection::AlgNone),
            ),
            (
                "an empty protected member and alg none: two rules of core-05",
                json!({"header": unsecured, "protected": "", "signature": ""}),
                [Ok(()), Err(Rejection::BadJws), Ok(())],
            ),
        ];
        for (what, entry, expected) in cases {
            assert_eq!(by_syntax(&entry), expected, "{what}");
        }
    }

    #[test]
    fn the_rules_of_one_version_hold_across_signatures() {
        // One signature only core-04 takes and one only core-05 takes: no
        // version takes both, whatever the vCon says.
        let only_v04 = json!({
            "header": {"alg": "RS256", "x5c": chain()},
            "protected": "",
            "signature": b64(b"s"),
        });
        let only_v05 = json!({
            "header": {"alg": "RS256", "x5c": chain()},
            "signature": b64(b"s"),
        });
        for (what, first, second, refusal) in [
            ("core-04 first", &only_v04, &only_v05, Rejection::BadJws),
            ("core-05 first", &only_v05, &only_v04, Rejection::BadJws),
        ] {
            let mut profile = Profile::default();
            let mut uuids = Vec::new();
            assert_eq!(
                check_signature(first, &mut profile, &mut uuids),
                Ok(()),
                "{what}: one version still takes the first signature"
            );
            assert_eq!(
                check_signature(second, &mut profile, &mut uuids),
                Err(refusal),
                "{what}: no version takes both"
            );
        }
    }

    #[test]
    fn a_signature_object_without_its_members_is_refused() {
        let cases = [
            ("not an object", json!("x")),
            ("no header", signature_with("header", None)),
            (
                "header not an object",
                signature_with("header", Some(json!([]))),
            ),
            ("no signature", signature_with("signature", None)),
            (
                "signature not a string",
                signature_with("signature", Some(json!(1))),
            ),
            (
                "signature of no octets under an algorithm that makes some",
                signature_with("signature", Some(json!(""))),
            ),
            (
                "signature padded",
                signature_with("signature", Some(json!("cw=="))),
            ),
            (
                "signature in the standard alphabet",
                signature_with("signature", Some(json!("+/+/"))),
            ),
            (
                "protected not a string",
                signature_with("protected", Some(json!({}))),
            ),
            (
                "protected not base64url",
                signature_with("protected", Some(json!("%"))),
            ),
            (
                "protected not JSON",
                signature_with("protected", Some(json!(b64(b"alg=RS256")))),
            ),
            (
                "protected an array",
                signature_with("protected", Some(json!(protected(&json!(["alg"]))))),
            ),
            (
                "alg not a string",
                signature_with("protected", Some(json!(protected(&json!({"alg": 1}))))),
            ),
            (
                "alg empty",
                signature_with("protected", Some(json!(protected(&json!({"alg": ""}))))),
            ),
        ];
        for (what, entry) in cases {
            assert_eq!(by_syntax(&entry), refused(Rejection::BadJws), "{what}");
        }
    }

    #[test]
    fn a_protected_header_is_parsed_as_a_body_is() {
        let repeated = signature_with(
            "protected",
            Some(json!(b64(br#"{"alg": "RS256", "alg": "none"}"#))),
        );
        assert_eq!(
            by_syntax(&repeated),
            refused(Rejection::DuplicateKey),
            "a protected header that repeats a name could mean two algorithms"
        );
    }

    /// Each of the signatures of a layer may have one, so that one takes no
    /// more than its part of what the values of a body may.
    #[test]
    fn a_protected_header_has_a_part_of_the_memory_of_a_body() {
        let of = |count: usize| {
            let header = json!({"alg": "RS256", "x_many": vec![json!({"": 0}); count]});
            by_syntax(&signature_with(
                "protected",
                Some(json!(protected(&header))),
            ))
        };
        assert_eq!(of(3_000), EVERY_SYNTAX.map(|_| Ok(())), "within its part");
        assert_eq!(of(7_000), refused(Rejection::TooManyValues), "past it");
    }

    #[test]
    fn alg_is_in_a_header_in_every_version() {
        let cases = [
            (
                "alg in neither header",
                json!({
                    "header": {"x5c": chain()},
                    "protected": protected(&json!({"cty": "application/vcon"})),
                    "signature": b64(b"s"),
                }),
            ),
            (
                "alg absent from header with no protected header",
                json!({"header": {"x5c": chain()}, "signature": b64(b"s")}),
            ),
        ];
        for (what, entry) in cases {
            assert_eq!(
                by_syntax(&entry),
                refused(Rejection::MissingAlgorithm),
                "{what}"
            );
        }
    }

    #[test]
    fn a_name_in_both_headers_with_two_values_is_refused_in_every_version() {
        let cases = [
            (
                "alg",
                json!({
                    "header": {"alg": "ES256", "x5c": chain()},
                    "protected": protected(&json!({"alg": "RS256"})),
                    "signature": b64(b"s"),
                }),
            ),
            (
                "alg, one of them none",
                json!({
                    "header": {"alg": "none", "x5c": chain()},
                    "protected": protected(&json!({"alg": "RS256"})),
                    "signature": b64(b"s"),
                }),
            ),
            (
                "x5c",
                json!({
                    "header": {"x5c": chain()},
                    "protected": protected(
                        &json!({"alg": "RS256", "x5c": [STANDARD.encode(b"another")]})
                    ),
                    "signature": b64(b"s"),
                }),
            ),
            (
                "uuid, in another case of its letters",
                json!({
                    "header": {"x5c": chain(), "uuid": ID},
                    "protected": protected(&json!({"alg": "RS256", "uuid": ID.to_uppercase()})),
                    "signature": b64(b"s"),
                }),
            ),
        ];
        for (what, entry) in cases {
            assert_eq!(
                by_syntax(&entry),
                refused(Rejection::RepeatedHeaderParameter),
                "{what}"
            );
        }
    }

    #[test]
    fn the_header_carries_a_well_formed_chain() {
        let with_header = |header: Value| signature_with("header", Some(header));
        let missing = [
            ("neither x5c nor x5u", with_header(json!({"uuid": ID}))),
            (
                "x5c in the protected header only",
                json!({
                    "header": {"uuid": ID},
                    "protected": protected(&json!({"alg": "RS256", "x5c": chain()})),
                    "signature": b64(b"s"),
                }),
            ),
            (
                "x5u in the protected header only",
                json!({
                    "header": {"kid": "key-1"},
                    "protected": protected(
                        &json!({"alg": "RS256", "x5u": CHAIN_URL})
                    ),
                    "signature": b64(b"s"),
                }),
            ),
        ];
        for (what, entry) in missing {
            assert_eq!(
                by_syntax(&entry),
                refused(Rejection::MissingChain),
                "{what}"
            );
        }
        let bad = [
            ("x5c empty", with_header(json!({"x5c": []}))),
            (
                "x5c not an array",
                with_header(json!({"x5c": STANDARD.encode(b"c")})),
            ),
            ("x5c of a number", with_header(json!({"x5c": [1]}))),
            ("x5c of an empty string", with_header(json!({"x5c": [""]}))),
            (
                "x5c not base64",
                with_header(json!({"x5c": ["a certificate"]})),
            ),
            (
                "x5c in base64url, which RFC 7515 4.1.6 excludes",
                with_header(json!({"x5c": ["-_-_"]})),
            ),
            (
                "x5c without its padding",
                with_header(json!({"x5c": ["Yw"]})),
            ),
            (
                "a later certificate malformed",
                with_header(json!({"x5c": [STANDARD.encode(b"c"), "?"]})),
            ),
            ("x5u over http", with_header(json!({"x5u": PLAIN_URL}))),
            ("x5u with no host", with_header(json!({"x5u": NO_HOST_URL}))),
            ("x5u not a string", with_header(json!({"x5u": [HOST_URL]}))),
            (
                "x5u over http beside a good x5c",
                with_header(json!({"x5c": chain(), "x5u": PLAIN_URL})),
            ),
            (
                "x5u over http in the protected header",
                json!({
                    "header": {"x5c": chain()},
                    "protected": protected(
                        &json!({"alg": "RS256", "x5u": PLAIN_URL})
                    ),
                    "signature": b64(b"s"),
                }),
            ),
        ];
        for (what, entry) in bad {
            assert_eq!(by_syntax(&entry), refused(Rejection::BadChain), "{what}");
        }
    }

    /// An encrypted vCon as core-05 Appendix B.7 writes one: `alg` and
    /// `enc` in the protected header, `uuid` and `cty` in `unprotected`, a
    /// recipient with its key only.
    fn jwe() -> Value {
        json!({
            "protected": protected(&json!({"alg": "RSA-OAEP", "enc": "A256CBC-HS512"})),
            "unprotected": {"uuid": ID, "cty": "application/vcon"},
            "recipients": [{"encrypted_key": b64(b"a key")}],
            "iv": b64(b"an iv"),
            "ciphertext": b64(b"a signed vCon"),
            "tag": b64(b"a tag"),
        })
    }

    fn jwe_with(member: &str, value: Option<Value>) -> Value {
        let mut body = jwe();
        let object = body.as_object_mut().expect("an object");
        match value {
            Some(value) => object.insert(member.to_owned(), value),
            None => object.remove(member),
        };
        body
    }

    /// A JWE with these headers and one recipient for each of `recipients`.
    fn jwe_headers(shared: Option<Value>, unprotected: Value, recipients: &[Value]) -> Value {
        let mut body = jwe_with("unprotected", Some(unprotected));
        let object = body.as_object_mut().expect("an object");
        match shared {
            Some(header) => object.insert("protected".to_owned(), json!(protected(&header))),
            None => object.remove("protected"),
        };
        object.insert("recipients".to_owned(), json!(recipients));
        body
    }

    fn encrypted(body: &Value) -> Result<(), Rejection> {
        check_encrypted(body.as_object().expect("an object"))
    }

    /// Core-05 6.3.2: `encrypted_key` is "present when the JWE Encrypted
    /// Key is not empty". A writer leaves an empty one out; a reader takes
    /// the empty string too, which JOSE libraries write for an algorithm
    /// that wraps no key.
    #[test]
    fn a_recipient_with_no_wrapped_key_is_taken_with_the_member_absent_or_empty() {
        let agreed = json!({"alg": "ECDH-ES", "epk": {"kty": "EC", "crv": "P-256"}});
        for (what, recipient) in [
            ("no encrypted_key", json!({"header": agreed})),
            (
                "an empty encrypted_key",
                json!({"header": agreed, "encrypted_key": ""}),
            ),
        ] {
            let mut body = jwe_with("recipients", Some(json!([recipient])));
            body.as_object_mut().expect("an object").remove("protected");
            body["unprotected"]["enc"] = json!("A256GCM");
            assert_eq!(encrypted(&body), Ok(()), "{what}");
        }
    }

    #[test]
    fn an_encrypted_vcon_of_the_profile_is_taken() {
        let key = json!(b64(b"k"));
        let cases = [
            ("alg and enc protected (B.7)", jwe()),
            (
                "enc in unprotected, alg in each recipient header (the core-04 layout)",
                jwe_headers(
                    None,
                    json!({"uuid": ID, "enc": "A256CBC-HS512"}),
                    &[
                        json!({"header": {"alg": "RSA-OAEP"}, "encrypted_key": key}),
                        json!({"header": {"alg": "RSA-OAEP-256", "kid": "b"}, "encrypted_key": key}),
                    ],
                ),
            ),
            (
                "alg and enc in unprotected, a recipient with no member",
                jwe_headers(
                    None,
                    json!({"uuid": ID, "alg": "dir", "enc": "A256GCM"}),
                    &[json!({})],
                ),
            ),
            (
                "enc protected, alg in unprotected",
                jwe_headers(
                    Some(json!({"enc": "A256GCM"})),
                    json!({"alg": "RSA-OAEP"}),
                    &[json!({"header": {"kid": "a"}, "encrypted_key": key})],
                ),
            ),
            ("aad", jwe_with("aad", Some(json!(b64(b"more"))))),
        ];
        for (what, body) in cases {
            assert_eq!(encrypted(&body), Ok(()), "{what}");
        }
    }

    #[test]
    fn an_encrypted_vcon_without_its_members_is_refused() {
        let mut cases = vec![
            ("no unprotected".to_owned(), jwe_with("unprotected", None)),
            (
                "unprotected not an object".to_owned(),
                jwe_with("unprotected", Some(json!("x"))),
            ),
            (
                "recipients empty".to_owned(),
                jwe_with("recipients", Some(json!([]))),
            ),
            (
                "recipients not an array".to_owned(),
                jwe_with("recipients", Some(json!({}))),
            ),
            (
                "a recipient not an object".to_owned(),
                jwe_with("recipients", Some(json!([{}, 1]))),
            ),
            (
                "a recipient header not an object".to_owned(),
                jwe_with("recipients", Some(json!([{"header": "x"}]))),
            ),
            (
                "an encrypted_key not a string".to_owned(),
                jwe_with("recipients", Some(json!([{"encrypted_key": null}]))),
            ),
            (
                "an encrypted_key not base64url".to_owned(),
                jwe_with("recipients", Some(json!([{"encrypted_key": "a key"}]))),
            ),
            (
                "protected empty".to_owned(),
                jwe_with("protected", Some(json!(""))),
            ),
            (
                "protected not JSON".to_owned(),
                jwe_with("protected", Some(json!(b64(b"x")))),
            ),
            (
                "aad not base64url".to_owned(),
                jwe_with("aad", Some(json!("="))),
            ),
            (
                "aad not a string".to_owned(),
                jwe_with("aad", Some(json!(1))),
            ),
            (
                "enc not a string".to_owned(),
                jwe_headers(
                    Some(json!({"alg": "RSA-OAEP", "enc": 1})),
                    json!({}),
                    &[json!({})],
                ),
            ),
            (
                "alg empty".to_owned(),
                jwe_headers(
                    Some(json!({"alg": "", "enc": "A256GCM"})),
                    json!({}),
                    &[json!({})],
                ),
            ),
            (
                "a recipient's alg not a string".to_owned(),
                jwe_headers(
                    Some(json!({"enc": "A256GCM"})),
                    json!({}),
                    &[json!({"header": {"alg": ["RSA-OAEP"]}})],
                ),
            ),
        ];
        for member in ["iv", "ciphertext", "tag"] {
            for (how, value) in [
                ("absent", None),
                ("not a string", Some(json!(1))),
                ("empty", Some(json!(""))),
                ("not base64url", Some(json!("x"))),
            ] {
                cases.push((format!("{member} {how}"), jwe_with(member, value)));
            }
        }
        for (what, body) in cases {
            assert_eq!(encrypted(&body), Err(Rejection::BadJwe), "{what}");
        }
    }

    #[test]
    fn alg_and_enc_are_each_in_a_permitted_header() {
        let key = json!(b64(b"k"));
        let cases = [
            (
                "no enc",
                jwe_headers(
                    Some(json!({"alg": "RSA-OAEP"})),
                    json!({"uuid": ID}),
                    &[json!({})],
                ),
            ),
            (
                "enc in a recipient header only, which is not the same for all",
                jwe_headers(
                    Some(json!({"alg": "RSA-OAEP"})),
                    json!({"uuid": ID}),
                    &[json!({"header": {"enc": "A256GCM"}, "encrypted_key": key})],
                ),
            ),
            (
                "no alg",
                jwe_headers(
                    Some(json!({"enc": "A256GCM"})),
                    json!({"uuid": ID}),
                    &[json!({})],
                ),
            ),
            (
                "alg in the header of one recipient of two",
                jwe_headers(
                    None,
                    json!({"enc": "A256GCM"}),
                    &[
                        json!({"header": {"alg": "RSA-OAEP"}, "encrypted_key": key}),
                        json!({"header": {"kid": "b"}, "encrypted_key": key}),
                    ],
                ),
            ),
            (
                "alg in one recipient header, the other with no header",
                jwe_headers(
                    None,
                    json!({"enc": "A256GCM"}),
                    &[
                        json!({"encrypted_key": key}),
                        json!({"header": {"alg": "RSA-OAEP"}, "encrypted_key": key}),
                    ],
                ),
            ),
        ];
        for (what, body) in cases {
            assert_eq!(encrypted(&body), Err(Rejection::MissingAlgorithm), "{what}");
        }
    }

    #[test]
    fn a_name_in_two_jwe_headers_with_two_values_is_refused() {
        let key = json!(b64(b"k"));
        let cases = [
            (
                "enc protected and unprotected",
                jwe_headers(
                    Some(json!({"alg": "RSA-OAEP", "enc": "A256GCM"})),
                    json!({"enc": "A256CBC-HS512"}),
                    &[json!({})],
                ),
            ),
            (
                "enc unprotected and in a recipient header",
                jwe_headers(
                    None,
                    json!({"alg": "RSA-OAEP", "enc": "A256GCM"}),
                    &[json!({"header": {"enc": "A256CBC-HS512"}})],
                ),
            ),
            (
                "alg protected and in the second recipient's header",
                jwe_headers(
                    Some(json!({"alg": "RSA-OAEP", "enc": "A256GCM"})),
                    json!({}),
                    &[
                        json!({"encrypted_key": key}),
                        json!({"header": {"alg": "RSA-OAEP-256"}, "encrypted_key": key}),
                    ],
                ),
            ),
            (
                "another parameter in two headers",
                jwe_headers(
                    Some(json!({"alg": "RSA-OAEP", "enc": "A256GCM", "cty": "application/vcon"})),
                    json!({"cty": "application/vcon+gzip"}),
                    &[json!({})],
                ),
            ),
        ];
        for (what, body) in cases {
            assert_eq!(
                encrypted(&body),
                Err(Rejection::RepeatedHeaderParameter),
                "{what}"
            );
        }
    }

    /// The version of the vCon inside cannot be read, so what core-05
    /// Appendix A.1 lets a reader take of a 0.4.0 vCon is not taken of an
    /// encrypted one: it is held to core-05 6.3.
    #[test]
    fn a_name_in_two_jwe_headers_with_one_value_is_refused() {
        let key = json!(b64(b"k"));
        let cases = [
            (
                "enc in all three, as the core-04 example A.7 has it",
                jwe_headers(
                    Some(json!({"alg": "RSA-OAEP", "enc": "A256CBC-HS512"})),
                    json!({"uuid": ID, "enc": "A256CBC-HS512"}),
                    &[json!({"header": {"enc": "A256CBC-HS512"}, "encrypted_key": key})],
                ),
            ),
            (
                "alg protected and in each recipient's header",
                jwe_headers(
                    Some(json!({"alg": "RSA-OAEP", "enc": "A256GCM"})),
                    json!({}),
                    &[json!({"header": {"alg": "RSA-OAEP"}, "encrypted_key": key})],
                ),
            ),
        ];
        for (what, body) in cases {
            assert_eq!(
                encrypted(&body),
                Err(Rejection::RepeatedHeaderParameter),
                "{what}"
            );
        }
    }

    #[test]
    fn two_recipients_may_carry_the_same_name() {
        let key = json!(b64(b"k"));
        let body = jwe_headers(
            None,
            json!({"enc": "A256GCM"}),
            &[
                json!({"header": {"alg": "RSA-OAEP", "kid": "a"}, "encrypted_key": key}),
                json!({"header": {"alg": "RSA-OAEP-256", "kid": "b"}, "encrypted_key": key}),
            ],
        );
        assert_eq!(
            encrypted(&body),
            Ok(()),
            "each recipient has its own header; only a shared header is compared with it"
        );
    }

    #[test]
    fn a_certificate_is_base64_with_exactly_its_padding() {
        for text in ["AA==", "AAA=", "AAAA", "+/A=", "AAAAAA=="] {
            assert!(is_base64(&json!(text)), "{text:?} encodes octets");
        }
        for text in [
            "", "=", "==", "A", "AA", "AAA", "AA=", "A==", "A===", "AAA==", "AAAA=", "AAAA==",
            "AB==", "AAB=", "A-A=", "AA=A",
        ] {
            assert!(!is_base64(&json!(text)), "{text:?} is not base64");
        }
    }

    proptest! {
        /// The digit checks take exactly what the base64 crate's decoders
        /// take, less the empty string.
        #[test]
        fn the_digit_checks_agree_with_the_decoders(text in "[A-Za-z0-9+/_=-]{0,9}") {
            let value = json!(text.as_str());
            prop_assert_eq!(
                is_base64url(&value),
                URL_SAFE_NO_PAD.decode(&text).is_ok_and(|octets| !octets.is_empty()),
                "base64url {}", text
            );
            prop_assert_eq!(
                is_base64(&value),
                STANDARD.decode(&text).is_ok_and(|octets| !octets.is_empty()),
                "base64 {}", text
            );
        }

        /// The digits are tested a block at a time: one byte that is none,
        /// wherever it stands in a text of any length, is found, as it is by
        /// looking at each byte in turn.
        #[test]
        fn one_byte_that_is_no_digit_is_found(
            mut text in proptest::collection::vec(proptest::sample::select(&b"AZaz09-_"[..]), 1..200),
            at in any::<proptest::sample::Index>(),
            byte in any::<u8>(),
        ) {
            let at = at.index(text.len());
            text[at] = byte;
            for (d62, d63) in [(b'-', b'_'), (b'+', b'/')] {
                let each = text.iter().all(|&b| {
                    b.is_ascii_alphanumeric() || b == d62 || b == d63
                });
                prop_assert_eq!(only_digits(&text, d62, d63), each, "{:?}", text);
            }
        }

        #[test]
        fn every_encoding_of_octets_is_taken(octets in proptest::collection::vec(any::<u8>(), 1..64)) {
            prop_assert!(
                is_base64url(&json!(URL_SAFE_NO_PAD.encode(&octets))),
                "base64url of {:?}", octets
            );
            prop_assert!(
                is_base64(&json!(STANDARD.encode(&octets))),
                "base64 of {:?}", octets
            );
        }
    }
}
