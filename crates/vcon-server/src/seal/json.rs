// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The one form of each JSON value in a statement and a manifest. A member
//! read with one of these must be there: serde takes a missing `Option` for
//! `null`, and the format does not.

use serde::de::Error;
use serde::{Deserialize, Deserializer};

/// The largest integer: every JSON reader holds it exactly.
const INTEGER_MAX: u64 = (1 << 53) - 1;
/// The most bytes a text holds.
const TEXT_MAX: usize = 1024;

/// An integer of the format.
pub(super) fn count<'de, D: Deserializer<'de>>(from: D) -> Result<u64, D::Error> {
    let n = u64::deserialize(from)?;
    if n > INTEGER_MAX {
        return Err(D::Error::custom("an integer above 2^53 - 1"));
    }
    Ok(n)
}

/// An integer that is not 0.
pub(super) fn count_from_1<'de, D: Deserializer<'de>>(from: D) -> Result<u64, D::Error> {
    match count(from)? {
        0 => Err(D::Error::custom("a 0 where the format counts from 1")),
        n => Ok(n),
    }
}

/// A list of integers.
pub(super) fn counts<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u64>, D::Error> {
    let all = Vec::<u64>::deserialize(from)?;
    if all.iter().any(|&n| n > INTEGER_MAX) {
        return Err(D::Error::custom("an integer above 2^53 - 1"));
    }
    Ok(all)
}

/// A member that may be `null` and may not be missing.
pub(super) fn optional<'de, D, T>(from: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(from)
}

fn is_text(text: &str) -> bool {
    (1..=TEXT_MAX).contains(&text.len()) && text.bytes().all(|b| (b' '..=b'~').contains(&b))
}

/// Printable ASCII, 1 to 1,024 bytes: it reaches a terminal as it is.
pub(super) fn text<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    let text = String::deserialize(from)?;
    if is_text(&text) {
        Ok(text)
    } else {
        Err(D::Error::custom("not 1 to 1024 printable ASCII characters"))
    }
}

/// As [`text`], or `null`.
pub(super) fn optional_text<'de, D: Deserializer<'de>>(
    from: D,
) -> Result<Option<String>, D::Error> {
    let text = Option::<String>::deserialize(from)?;
    if text.as_deref().is_none_or(is_text) {
        Ok(text)
    } else {
        Err(D::Error::custom("not 1 to 1024 printable ASCII characters"))
    }
}

/// A time in UTC and whole seconds, `YYYY-MM-DDTHH:MM:SSZ`.
pub(super) mod seconds {
    use serde::de::Error as _;
    use serde::ser::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};
    use time::format_description::well_known::Rfc3339;
    use time::{OffsetDateTime, UtcOffset};

    fn written(at: OffsetDateTime) -> Option<String> {
        at.to_offset(UtcOffset::UTC)
            .replace_nanosecond(0)
            .ok()?
            .format(&Rfc3339)
            .ok()
    }

    pub(in crate::seal) fn serialize<S: Serializer>(
        at: &OffsetDateTime,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        let text = written(*at).ok_or_else(|| S::Error::custom("a year of more than 4 digits"))?;
        to.serialize_str(&text)
    }

    pub(in crate::seal) fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<OffsetDateTime, D::Error> {
        let text = String::deserialize(from)?;
        OffsetDateTime::parse(&text, &Rfc3339)
            .ok()
            // One spelling: no offset, no fraction, no lower case.
            .filter(|at| written(*at).as_deref() == Some(&text))
            .ok_or_else(|| D::Error::custom("not a time as YYYY-MM-DDTHH:MM:SSZ"))
    }
}
