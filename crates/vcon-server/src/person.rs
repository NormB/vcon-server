// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Finding a person in vCons (`POST /legal/person-find`): THE ONE RULE for
//! what is asked, what counts as the person, and how sure that is. The walk
//! over the versions kept is `Store::person_find` (store/person.rs).
//!
//! A match is never left out because it is in doubt: it is `possible`, and
//! a reader decides. What is compared is never logged or answered, only
//! where it was found.

use std::borrow::Cow;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::{Engine, alphabet};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use unicode_normalization::UnicodeNormalization;

use crate::ids::{KeyId, TenantId};
use crate::query::BadQuery;

#[cfg(test)]
mod tests;

/// The most bytes a request's body may hold.
pub const BODY_LIMIT: usize = 16 << 10;

/// The most numbers, addresses and names one request may hold together.
const MOST_ASKED: usize = 100;

/// The fewest digits two numbers must share at their end to be one number
/// written in two ways: a local number has as many.
const LOCAL_DIGITS: usize = 7;

/// Two numbers that share this many digits at their end are possibly one,
/// whatever stands before them: a trunk digit or a mobile prefix is
/// written there in some countries.
const SHARED_DIGITS: usize = 8;

/// The fewest digits of an extension.
const EXTENSION_DIGITS: usize = 2;

/// The fewest digits of a short number that is looked for at the end of a
/// longer one, and in text: with fewer, any number would hold it.
const SHORT_DIGITS: usize = 5;

/// The most digits of a country code: what may stand before a short number.
const COUNTRY_DIGITS: usize = 3;

/// The most places named of each part of one vCon.
const MOST_PLACES: usize = 1000;

/// The most parties named of one vCon; of more only the count is said.
const MOST_PARTIES: usize = 100;

/// Base64 in its first alphabet, with or without padding.
const PLAIN: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// How sure a match is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sure {
    /// Only text beside the parties holds it.
    Mentioned,
    /// It may be the person: a reader has to look.
    Possible,
    /// The same number or address.
    Certain,
}

/// A telephone number as it was written, read into digits.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Number {
    digits: String,
    /// The digits with the country code, when the writing says it.
    full: Option<String>,
    /// The digits behind the country code the request names, when the
    /// writing does not say that they are of that country.
    guess: Option<String>,
}

/// The ASCII digit `c` is in one of the ways digits are written.
fn digit(c: char) -> Option<char> {
    let zero = match c {
        '0'..='9' => return Some(c),
        '\u{ff10}'..='\u{ff19}' => 0xff10,
        '\u{660}'..='\u{669}' => 0x660,
        '\u{6f0}'..='\u{6f9}' => 0x6f0,
        '\u{966}'..='\u{96f}' => 0x966,
        _ => return None,
    };
    char::from_digit(u32::from(c) - zero, 10)
}

/// Whether one of two numbers ends with the other, a short one, and has no
/// more than a country code before it. Zeros in front do not count.
fn ends_short(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    let (long, short) = if a.len() < b.len() { (b, a) } else { (a, b) };
    short.len() >= SHORT_DIGITS
        && long.len() - short.len() <= COUNTRY_DIGITS
        && long.ends_with(short)
}

fn is_separator(c: char) -> bool {
    matches!(c, ' ' | '-' | '.' | '(' | ')' | '/' | '\u{a0}' | '\u{202f}')
        || ('\u{2010}'..='\u{2015}').contains(&c)
}

impl Number {
    /// The number `text` is, or None when it holds anything else. `country`
    /// is the country code that a number without one is read under.
    fn read(text: &str, country: Option<&str>) -> Option<Number> {
        let text = text.trim();
        let text = after_scheme(text, &["tel:", "sip:", "sips:"]).unwrap_or(text);
        // The user part of a SIP address, without parameters or password.
        let text = text.split('@').next().unwrap_or(text);
        let text = unescaped(text);
        let text = text.split([';', ',', ':']).next().unwrap_or(&text).trim();
        let (plus, rest) = match text.strip_prefix(['+', '\u{ff0b}']) {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        // An extension behind the number is not a part of it.
        let rest = rest
            .find(['x', 'X', 'e', 'E', '#'])
            .filter(|&at| at > 0)
            .map_or(rest, |at| &rest[..at]);
        // "+49 (0) 30": the trunk digit is not dialed after the country code.
        let owned;
        let rest = if plus && rest.contains("(0)") {
            owned = rest.replacen("(0)", "", 1);
            &owned
        } else {
            rest
        };
        let mut digits = String::with_capacity(rest.len());
        for c in rest.chars() {
            if let Some(digit) = digit(c) {
                digits.push(digit);
            } else if !is_separator(c) {
                return None;
            }
        }
        if digits.len() < EXTENSION_DIGITS {
            return None;
        }
        let full = if plus {
            Some(digits.clone())
        } else {
            full(&digits, country)
        };
        let guess = match (&full, country) {
            (None, Some(country)) => Some(format!("{country}{}", digits.trim_start_matches('0'))),
            _ => None,
        };
        Some(Number {
            digits,
            full,
            guess,
        })
    }

    /// The digits with the country code if it is known.
    fn longest(&self) -> &str {
        self.full.as_deref().unwrap_or(&self.digits)
    }

    /// Whether `other` is this number, and how sure that is. Two numbers
    /// are surely one only when one of them has its country code: the same
    /// local number, and the same account at two providers, is of two people.
    fn is(&self, other: &Number) -> Option<Sure> {
        if self.full.is_some() && self.full == other.full {
            return Some(Sure::Certain);
        }
        let (a, b) = (&self.digits, &other.digits);
        if a == b {
            let known = self.full.is_some() != other.full.is_some();
            return Some(if known && a.len() >= LOCAL_DIGITS {
                Sure::Certain
            } else {
                Sure::Possible
            });
        }
        let shared = a
            .bytes()
            .rev()
            .zip(b.bytes().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let local = |n: &str| n.trim_start_matches('0').len() == LOCAL_DIGITS;
        let guessed = |a: &Number, b: &Number| a.full.is_some() && a.full == b.guess;
        (shared >= SHARED_DIGITS
            || shared >= LOCAL_DIGITS && (local(a) || local(b))
            || ends_short(self.longest(), other.longest())
            || guessed(self, other)
            || guessed(other, self))
        .then_some(Sure::Possible)
    }
}

/// `digits`, written without a `+`, with the country code in front, when
/// the writing or `country` says it.
fn full(digits: &str, country: Option<&str>) -> Option<String> {
    let least = LOCAL_DIGITS + 1;
    if country == Some("1") {
        if let Some(rest) = digits.strip_prefix("011").filter(|r| r.len() >= least) {
            return Some(rest.to_owned());
        }
        match digits.len() {
            10 if !digits.starts_with(['0', '1']) => return Some(format!("1{digits}")),
            11 if digits.starts_with('1') => return Some(digits.to_owned()),
            _ => {}
        }
    }
    if let Some(rest) = digits.strip_prefix("00").filter(|r| r.len() >= least) {
        return Some(rest.to_owned());
    }
    let country = country.filter(|&c| c != "1")?;
    // Italy keeps the 0 behind its country code; elsewhere it is dropped.
    let rest = digits.strip_prefix('0')?;
    Some(format!(
        "{country}{}",
        if country == "39" { digits } else { rest }
    ))
}

/// `text` behind one of `schemes`, in any case of letters.
fn after_scheme<'a>(text: &'a str, schemes: &[&str]) -> Option<&'a str> {
    schemes.iter().find_map(|scheme| {
        text.get(..scheme.len())
            .filter(|head| head.eq_ignore_ascii_case(scheme))
            .map(|_| &text[scheme.len()..])
    })
}

/// `text` with each `%XX` of a URI read, or as it is when one is broken.
fn unescaped(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            out.push(byte);
            continue;
        }
        let pair = [bytes.next(), bytes.next()];
        let digit = |b: Option<u8>| b.and_then(|b| char::from(b).to_digit(16));
        let (Some(high), Some(low)) = (digit(pair[0]), digit(pair[1])) else {
            return text.to_owned();
        };
        out.push(u8::try_from(high * 16 + low).unwrap_or(b'?'));
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// `text` with each letter and its accents written in one way, and one sign
/// for the apostrophe.
fn plain(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    text.nfc()
        .map(|c| if c == '\u{2019}' { '\'' } else { c })
        .collect::<String>()
        .into()
}

/// A mail or SIP address, in lower case, without scheme, password, port or
/// parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Address {
    user: String,
    host: String,
    sip: bool,
}

impl Address {
    fn read(text: &str, sip: bool) -> Option<Address> {
        // "Caller <caller@example.com>"
        let text = match (text.rfind('<'), text.rfind('>')) {
            (Some(from), Some(to)) if from < to => &text[from + 1..to],
            _ => text,
        };
        let text = text.trim();
        let (sip, text) = if let Some(rest) = after_scheme(text, &["sip:", "sips:"]) {
            (true, rest)
        } else if let Some(rest) = after_scheme(text, &["mailto:"]) {
            (false, rest)
        } else {
            (sip, text)
        };
        let text = text.split(['?', ';']).next().unwrap_or(text);
        let (user, host) = text.rsplit_once('@')?;
        // A port is behind the last colon, and digits alone; an address in
        // brackets has colons of its own.
        let host = match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => host,
        };
        // `sip:user:password@host`
        let user = match user.split_once(':') {
            Some((name, _)) if sip => name,
            _ => user,
        };
        let user = plain(&unescaped(user)).to_lowercase();
        let host = host.trim_end_matches('.').to_lowercase();
        (!user.is_empty() && !host.is_empty()).then_some(Address { user, host, sip })
    }

    fn is(&self, other: &Address) -> Option<Sure> {
        // What is behind a plus sign sorts one person's mail.
        let unsorted = |a: &Address| a.user.split('+').next().unwrap_or_default().to_owned();
        if self.host == other.host {
            if self.user == other.user {
                return Some(if self.sip == other.sip {
                    Sure::Certain
                } else {
                    Sure::Possible
                });
            }
            let (a, b) = (unsorted(self), unsorted(other));
            return (!self.sip && !other.sip && !a.is_empty() && a == b).then_some(Sure::Possible);
        }
        // One person's SIP address names another host behind each proxy.
        (self.sip && other.sip && self.user == other.user).then_some(Sure::Possible)
    }

    fn text(&self) -> String {
        format!("{}@{}", self.user, self.host)
    }
}

/// The words of a name, in lower case and in order of the alphabet.
fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = plain(name)
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.sort_unstable();
    words.dedup();
    words
}

/// The words of `text` in their order, in lower case, a space before and
/// after each: so a name is found in it as whole words.
fn spaced(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    for word in plain(text)
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
    {
        out.extend(word.chars().flat_map(char::to_lowercase));
        out.push(' ');
    }
    out
}

/// Who is looked for.
pub struct Person {
    numbers: Vec<Number>,
    addresses: Vec<Address>,
    names: Vec<(Vec<String>, String)>,
    dids: Vec<String>,
    country: Option<String>,
}

impl std::fmt::Debug for Person {
    /// Says nothing of who it is: this may come into a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Person")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    #[serde(default)]
    tel: Vec<String>,
    #[serde(default)]
    mailto: Vec<String>,
    #[serde(default)]
    sip: Vec<String>,
    #[serde(default)]
    name: Vec<String>,
    #[serde(default)]
    did: Vec<String>,
    country: Option<String>,
}

impl Person {
    /// The person a request's `person` names.
    ///
    /// # Errors
    ///
    /// [`BadQuery`] when it names nobody or too many, has another member,
    /// or has a number, an address or a name that is none. An entry that
    /// cannot be read is refused and not passed over: nobody would know
    /// that it was not looked for.
    pub fn from_json(value: &Value) -> Result<Person, BadQuery> {
        let asked = Asked::deserialize(value).map_err(|_| BadQuery)?;
        let all = [
            &asked.tel,
            &asked.mailto,
            &asked.sip,
            &asked.name,
            &asked.did,
        ];
        let count: usize = all.iter().map(|list| list.len()).sum();
        if count == 0 || count > MOST_ASKED {
            return Err(BadQuery);
        }
        let country = match asked.country.as_deref().map(|c| c.trim_start_matches('+')) {
            None => None,
            Some(c)
                if (1..=3).contains(&c.len())
                    && c.bytes().all(|b| b.is_ascii_digit())
                    && !c.starts_with('0') =>
            {
                Some(c.to_owned())
            }
            Some(_) => return Err(BadQuery),
        };
        let country_code = country.as_deref();
        let mut numbers = asked
            .tel
            .iter()
            .map(|text| Number::read(text, country_code).ok_or(BadQuery))
            .collect::<Result<Vec<_>, _>>()?;
        // A SIP address whose user is a number is that number too.
        numbers.extend(
            asked
                .sip
                .iter()
                .filter_map(|text| Number::read(text, country_code)),
        );
        let address = |sip| move |text: &String| Address::read(text, sip).ok_or(BadQuery);
        let addresses = asked
            .mailto
            .iter()
            .map(address(false))
            .chain(asked.sip.iter().map(address(true)))
            .collect::<Result<Vec<_>, _>>()?;
        let names = asked
            .name
            .iter()
            .map(|text| {
                let words = words(text);
                if words.is_empty() {
                    Err(BadQuery)
                } else {
                    Ok((words, spaced(text)))
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let dids = asked
            .did
            .iter()
            .map(|text| {
                let did = text.trim();
                if did.starts_with("did:") && did.len() > 4 {
                    Ok(did.to_owned())
                } else {
                    Err(BadQuery)
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Person {
            numbers,
            addresses,
            names,
            dids,
            country,
        })
    }

    /// Who was asked for, as JSON that is the same for the same person
    /// asked again in another writing or order. Only its keyed fingerprint may be kept.
    pub(crate) fn asked(&self) -> String {
        let sorted = |mut list: Vec<String>| {
            list.sort_unstable();
            list.dedup();
            list
        };
        let numbers = self.numbers.iter().map(|n| match &n.full {
            Some(full) => format!("+{full}"),
            None => n.digits.clone(),
        });
        let addresses = self.addresses.iter().map(|a| {
            let scheme = if a.sip { "sip" } else { "mailto" };
            format!("{scheme}:{}", a.text())
        });
        json!({"person_find": {
            "numbers": sorted(numbers.collect()),
            "addresses": sorted(addresses.collect()),
            "names": sorted(self.names.iter().map(|(words, _)| words.join(" ")).collect()),
            "dids": sorted(self.dids.clone()),
        }})
        .to_string()
    }

    fn number(&self, text: &str) -> Option<Sure> {
        let other = Number::read(text, self.country.as_deref())?;
        self.numbers.iter().filter_map(|n| n.is(&other)).max()
    }

    fn address(&self, text: &str, sip: bool) -> Option<Sure> {
        if self.addresses.is_empty() {
            return None;
        }
        let other = Address::read(text, sip)?;
        self.addresses.iter().filter_map(|a| a.is(&other)).max()
    }

    /// A name never makes a match certain: two people can have one.
    fn name(&self, text: &str) -> Option<Sure> {
        if self.names.is_empty() {
            return None;
        }
        let there = words(text);
        self.names
            .iter()
            .any(|(wanted, _)| wanted.iter().all(|w| there.binary_search(w).is_ok()))
            .then_some(Sure::Possible)
    }

    fn did(&self, text: &str) -> Option<Sure> {
        // A DID URL names a part of what the DID names.
        let did = text.trim().split(['#', '?', '/']).next()?;
        self.dids
            .iter()
            .any(|d| d.split(['#', '?', '/']).next() == Some(did))
            .then_some(Sure::Certain)
    }

    /// How sure the value of a party's member `name` is the person.
    fn member(&self, name: &str, value: &Value, seen: &mut Seen) -> Option<Sure> {
        let Some(text) = value.as_str() else {
            return self.within(value, seen).then_some(Sure::Possible);
        };
        let known = match name {
            "tel" => self.number(text),
            "sip" => self.number(text).max(self.address(text, true)),
            "mailto" => self.address(text, false),
            "did" => self.did(text),
            // A telephone system often puts the number or the address here.
            "name" => self
                .name(text)
                .max(self.number(text))
                .max(self.address(text, false).map(|_| Sure::Possible)),
            // A signed token, whose middle part names both numbers.
            "stir" => return self.in_token(text, seen).then_some(Sure::Possible),
            _ => None,
        };
        known.or_else(|| self.mentioned(text).then_some(Sure::Possible))
    }

    fn in_token(&self, token: &str, seen: &mut Seen) -> bool {
        let claims = token
            .split('.')
            .nth(1)
            .and_then(|part| crate::masked::FORGIVING.decode(part).ok())
            .and_then(|bytes| String::from_utf8(bytes).ok());
        if let Some(claims) = claims {
            self.in_text(&claims, seen)
        } else {
            seen.files += 1;
            false
        }
    }

    /// Whether `value` mentions the person: in a string, a number or the
    /// name of a member, anywhere in it. What of it holds no text is counted
    /// in `seen`, so all of it is looked at, also behind a mention.
    fn within(&self, value: &Value, seen: &mut Seen) -> bool {
        match value {
            Value::String(text) => self.mentioned(text),
            Value::Array(items) => items
                .iter()
                .fold(false, |found, item| self.within(item, seen) | found),
            Value::Object(members) => self.in_object(members, Part::Other, seen),
            Value::Number(number) => number.is_u64() && self.mentioned(&number.to_string()),
            _ => false,
        }
    }

    /// [`Person::within`] of an object. The body of a part is read as its
    /// `encoding` says, and a signed vCon by its payload.
    fn in_object(&self, members: &Map<String, Value>, part: Part, seen: &mut Seen) -> bool {
        if members.contains_key("ciphertext") {
            seen.files += 1;
        }
        if members.contains_key("signatures")
            && let Some(vcon) = crate::masked::decoded(members.get("payload"))
        {
            return self.in_object(&vcon, Part::Other, seen);
        }
        if part != Part::Other && members.contains_key("url") && !members.contains_key("body") {
            seen.elsewhere += 1;
        }
        let mut found = false;
        for (name, value) in members {
            found |= self.mentioned(name);
            found |= match value {
                Value::String(body) if name == "body" => self.in_body(body, members, part, seen),
                value => self.within(value, seen),
            };
        }
        found
    }

    /// Whether the string `body` of a part with these members mentions the
    /// person. One that is no text is counted in `seen`; the recordings of
    /// the dialog are counted apart ([`without_text`]).
    fn in_body(
        &self,
        body: &str,
        members: &Map<String, Value>,
        part: Part,
        seen: &mut Seen,
    ) -> bool {
        if is_sound(members) {
            if part != Part::Dialog {
                seen.recordings_without_text += 1;
            }
            return false;
        }
        let encoding = members
            .get("encoding")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let coded = match encoding.as_str() {
            "base64url" | "base64" => true,
            "json" | "none" => false,
            // Nothing says how it is written. A long text has a space.
            _ => {
                if self.in_text(body, seen) {
                    return true;
                }
                body.len() >= 64 && !body.contains([' ', '{', '['])
            }
        };
        if !coded {
            return matches!(encoding.as_str(), "json" | "none") && self.in_text(body, seen);
        }
        // Of the two alphabets, whatever the encoding is called.
        let bytes = crate::masked::FORGIVING
            .decode(body)
            .or_else(|_| PLAIN.decode(body))
            .ok();
        if let Some(Ok(text)) = bytes.as_deref().map(std::str::from_utf8) {
            self.in_text(text, seen)
        } else {
            seen.files += 1;
            false
        }
    }

    /// Whether a text that stands for itself mentions the person. JSON is
    /// read by its values, since it may write a sign as `\u0040`. A mail
    /// with a part that is written in code is counted in `seen`.
    fn in_text(&self, text: &str, seen: &mut Seen) -> bool {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        if text.trim_start().starts_with(['{', '['])
            && let Some(inner) = crate::masked::json(text)
        {
            return self.within(&inner, seen);
        }
        let in_code = text.lines().any(|line| {
            line.split_once(':').is_some_and(|(name, value)| {
                name.trim()
                    .eq_ignore_ascii_case("content-transfer-encoding")
                    && ["base64", "quoted-printable"]
                        .iter()
                        .any(|code| value.trim().eq_ignore_ascii_case(code))
            })
        });
        if in_code {
            seen.files += 1;
        }
        self.mentioned(text)
    }

    /// Whether `text` holds the number, an address, a name or a DID.
    fn mentioned(&self, text: &str) -> bool {
        if self.dids.iter().any(|did| text.contains(did.as_str())) {
            return true;
        }
        if !self.addresses.is_empty() && text.contains('@') {
            let lower = plain(text).to_lowercase();
            if self.addresses.iter().any(|a| lower.contains(&a.text())) {
                return true;
            }
        }
        if !self.numbers.is_empty() && self.in_digits(text) {
            return true;
        }
        if self.names.is_empty() {
            return false;
        }
        let there = spaced(text);
        self.names.iter().any(|(_, name)| there.contains(name))
    }

    /// Whether the digits of `text`, read over the signs that separate the
    /// groups of a number, hold one of the numbers. An extension is not
    /// looked for in text: any number would hold it.
    fn in_digits(&self, text: &str) -> bool {
        let mut run = String::new();
        let mut gap = 0;
        for c in text.chars().chain(std::iter::once('\n')) {
            if let Some(digit) = digit(c) {
                run.push(digit);
                gap = 0;
            } else if !run.is_empty() {
                gap += 1;
                // ") " and " (" are two signs, and " - " is three.
                if gap > 3 || !(is_separator(c) || c == '+') {
                    if self.in_run(&run) {
                        return true;
                    }
                    run.clear();
                    gap = 0;
                }
            }
        }
        false
    }

    fn in_run(&self, run: &str) -> bool {
        self.numbers.iter().any(|n| {
            let digits = n.digits.as_str();
            if ends_short(n.longest(), run) {
                return true;
            }
            if digits.len() >= SHARED_DIGITS {
                let end = &digits[digits.len() - SHARED_DIGITS..];
                run.contains(end) || run.len() == LOCAL_DIGITS && digits.ends_with(run)
            } else {
                digits.len() == LOCAL_DIGITS && run.contains(digits)
            }
        })
    }

    /// Where the person is in `vcon`, and what of it holds no text.
    #[must_use]
    pub fn look(&self, vcon: &Map<String, Value>) -> Seen {
        let mut seen = Seen::default();
        for (index, party) in items(vcon.get("parties")).iter().enumerate() {
            let mut by = Vec::new();
            let mut sure = None;
            if let Some(members) = party.as_object() {
                for (name, value) in members {
                    let found = self
                        .member(name, value, &mut seen)
                        .or_else(|| self.mentioned(name).then_some(Sure::Possible));
                    if let Some(found) = found {
                        sure = sure.max(Some(found));
                        by.push(BY.into_iter().find(|n| n == name).unwrap_or("other"));
                    }
                }
            } else if self.within(party, &mut seen) {
                sure = Some(Sure::Possible);
                by.push("other");
            }
            let Some(sure) = sure else { continue };
            if seen.parties.len() == MOST_PARTIES {
                seen.more_parties += 1;
                seen.surest_more = seen.surest_more.max(Some(sure));
                continue;
            }
            by.sort_unstable();
            by.dedup();
            seen.parties.push(PartySeen {
                party: index,
                sure,
                by,
                erase: None,
            });
        }
        for (name, value) in vcon {
            let part = match (name.as_str(), value) {
                ("parties", Value::Array(_)) => continue,
                ("dialog", _) => Part::Dialog,
                ("analysis" | "attachments" | "sessions" | "events" | "group", _) => Part::Element,
                _ => Part::Other,
            };
            if let (Part::Dialog | Part::Element, Value::Array(items)) = (part, value) {
                let mut places = Vec::new();
                let mut nobodys = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    let found = match item {
                        Value::Object(members) => self.in_object(members, part, &mut seen),
                        item => self.within(item, &mut seen),
                    };
                    if found && places.len() < MOST_PLACES {
                        places.push(index);
                        if of_nobody(vcon, name, item) {
                            nobodys.push(index);
                        }
                    }
                }
                if !nobodys.is_empty() {
                    seen.not_attributed.insert(name.clone(), nobodys.into());
                }
                if !places.is_empty() {
                    seen.mentioned.insert(name.clone(), places.into());
                }
            } else if self.within(value, &mut seen) | self.mentioned(name) {
                seen.mentioned.insert(name.clone(), Value::Bool(true));
            }
        }
        seen.recordings_without_text += without_text(vcon);
        seen
    }
}

/// What an object is of a vCon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// An element of `dialog`.
    Dialog,
    /// An element of another array whose elements may have a body.
    Element,
    /// Anything else.
    Other,
}

/// Whether the part with these members is sound or video.
fn is_sound(members: &Map<String, Value>) -> bool {
    let media = members.get("mediatype").and_then(Value::as_str);
    media.is_some_and(|media| {
        let media = media.trim_start().to_ascii_lowercase();
        media.starts_with("audio/") || media.starts_with("video/")
    })
}

/// The party members a match is named by.
const BY: [&str; 5] = ["did", "mailto", "name", "sip", "tel"];

fn items(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// Whether `part`, an element of the array `name`, points at no party and at
/// nothing that has one: then `erase-party` leaves it as it is.
fn of_nobody(vcon: &Map<String, Value>, name: &str, part: &Value) -> bool {
    let sessions = vcon::rules::stored_version(vcon) == vcon::rules::Version::V0_5_0;
    let links: &[&str] = match (name, sessions) {
        ("analysis", false) => &["dialog"],
        ("analysis", true) => &["dialog", "sessions", "attachment", "analysis"],
        ("attachments", false) => &["party", "dialog"],
        ("attachments", true) => &["party", "dialog", "session"],
        _ => return false,
    };
    !links.iter().any(|link| match part.get(link) {
        // A `party` is one index; the erasure reads no list there.
        Some(Value::Array(of)) => *link != "party" && of.iter().any(Value::is_u64),
        Some(of) => of.is_u64(),
        None => false,
    })
}

/// The recordings of `vcon` that no transcript in it names.
fn without_text(vcon: &Map<String, Value>) -> u64 {
    let mut read = Vec::new();
    for analysis in items(vcon.get("analysis")) {
        let transcript = analysis
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.to_ascii_lowercase().contains("transcri"));
        if transcript && analysis.get("body").is_some() {
            match analysis.get("dialog") {
                Some(Value::Array(of)) => read.extend(of.iter().filter_map(Value::as_u64)),
                Some(of) => read.extend(of.as_u64()),
                None => {}
            }
        }
    }
    let recordings = items(vcon.get("dialog"))
        .iter()
        .zip(0u64..)
        .filter(|(dialog, index)| {
            let sound = dialog.as_object().is_some_and(is_sound);
            let held = dialog.get("body").is_some() || dialog.get("url").is_some();
            sound && held && !read.contains(index)
        })
        .count();
    u64::try_from(recordings).unwrap_or(u64::MAX)
}

/// A party that is, or may be, the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartySeen {
    /// Its place in `parties`, from 0.
    pub party: usize,
    /// The surest of its matches.
    #[serde(rename = "match")]
    pub sure: Sure,
    /// The members it was found by; `other` for one the drafts do not use
    /// to address a party.
    pub by: Vec<&'static str>,
    /// Whether `erase-party` would take it out, `unknown` when there was no
    /// time to find out; None when the version is not its uuid's live one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub erase: Option<&'static str>,
}

/// What a look at one vCon saw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    /// The parties that are, or may be, the person.
    pub parties: Vec<PartySeen>,
    /// How many more parties are, or may be, the person.
    pub more_parties: u64,
    /// The surest match of those.
    surest_more: Option<Sure>,
    /// The other parts that mention the person: the places in an array of
    /// parts, `true` for another member.
    pub mentioned: Map<String, Value>,
    /// Those of them in `analysis` and `attachments` that belong to nobody.
    pub not_attributed: Map<String, Value>,
    /// The recordings that have no transcript.
    pub recordings_without_text: u64,
    /// The bodies that are neither sound nor text, such as pictures, and
    /// those that are encrypted or in a code that is not read.
    pub files: u64,
    /// The bodies held at a `url`.
    pub elsewhere: u64,
}

impl Seen {
    /// How sure it is that the person is in the vCon; None when nothing was
    /// found.
    #[must_use]
    pub fn sure(&self) -> Option<Sure> {
        self.parties
            .iter()
            .map(|party| party.sure)
            .max()
            .max(self.surest_more)
            .or_else(|| (!self.mentioned.is_empty()).then_some(Sure::Mentioned))
    }
}

/// The most runs at once on a server, of one tenant each.
const RUNS: usize = 2;

/// How long a run keeps its turn between two of its calls. A client that is
/// gone loses it then.
const LEASE: Duration = Duration::from_secs(10);

/// Whose turn it is to look for a person. A run is many calls, one after the
/// other, and keeps its turn from its first to its last: so each run that
/// began comes to its end, whoever else asks meanwhile.
#[derive(Debug, Clone, Default)]
pub struct Turns(Arc<Mutex<Vec<Turn>>>);

#[derive(Debug)]
struct Turn {
    tenant: TenantId,
    key: KeyId,
    /// None while a call runs, else when the turn ends.
    until: Option<Instant>,
}

/// One call of a run. Its end gives the turn back, or keeps it for the next
/// call ([`Running::goes_on`]).
#[derive(Debug)]
pub struct Running {
    turns: Turns,
    tenant: TenantId,
    goes_on: bool,
}

impl Turns {
    /// Starts a call by `key` of `tenant` at `now`; None when another run
    /// has the tenant's turn, or other tenants have all of them.
    #[must_use]
    pub fn take(&self, key: KeyId, tenant: TenantId, now: Instant) -> Option<Running> {
        // A panic leaves whole turns behind.
        let mut turns = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        turns.retain(|turn| turn.until.is_none_or(|until| until > now));
        if let Some(turn) = turns.iter_mut().find(|turn| turn.tenant == tenant) {
            if turn.key != key || turn.until.is_none() {
                return None;
            }
            turn.until = None;
        } else if turns.len() >= RUNS {
            return None;
        } else {
            turns.push(Turn {
                tenant,
                key,
                until: None,
            });
        }
        Some(Running {
            turns: self.clone(),
            tenant,
            goes_on: false,
        })
    }
}

impl Running {
    /// The run has another call to make.
    pub fn goes_on(&mut self) {
        self.goes_on = true;
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut turns = self.turns.0.lock().unwrap_or_else(PoisonError::into_inner);
        if self.goes_on {
            if let Some(turn) = turns.iter_mut().find(|turn| turn.tenant == self.tenant) {
                turn.until = Some(Instant::now() + LEASE);
            }
        } else {
            turns.retain(|turn| turn.tenant != self.tenant);
        }
    }
}
