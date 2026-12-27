// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Writing a vCon: an object model of the vCon core draft
//! (draft-ietf-vcon-vcon-core-05, section 4) and its unsigned and gzip
//! forms. [`crate::read::inspect`] reads back whatever this module writes,
//! with the same form, gzip flag and uuid.
//!
//! The module does no I/O, reads no clock and draws no random numbers: the
//! caller passes every time and uuid. The exception is behind the `aws-lc`
//! feature: `Rs256`, `RsaOaep` and `A256CbcHs512`, the algorithms core-05
//! recommends for the signed and encrypted forms, and `MlDsa`, the
//! post-quantum signature of RFC 9964, draw random numbers from the
//! operating system. What core-05 requires of an object
//! is an argument of its constructor, and a closed set of values is an
//! enum; everything else is checked when the vCon is written, and a
//! refusal names the JSON path of the object at fault.
//!
//! The writer writes version 0.5.0 only, and never what core-05 says
//! SHOULD NOT be present: a `disposition` outside an incomplete dialog,
//! `redacted_segments` in a text dialog, or `dialog` in a party, key or
//! transfer event. [`Vcon::redact_string`] replaces a substring of the
//! vCon's strings with a reference and writes its entry in
//! `redacted_strings` (4.1.16). Every member an extension defines is set with the
//! extension's name, so `extensions` lists each extension the vCon uses
//! (core-05 4.1.3).
//!
//! Every public enum is `#[non_exhaustive]` and every struct has private
//! fields, so a later release can add a member without breaking a caller.
//!
//! # Examples
//!
//! A two-party call with an externally stored recording, and the session
//! that says who received it:
//!
//! ```
//! use vcon::write::{
//!     Channel, Content, ContentHash, Date, Dialog, Parties, Party, Session, Vcon,
//! };
//!
//! let uuid = vcon::write::uuid_v8(1_655_833_980_000, 0x3e5, "vcon.example.com");
//! let created: Date = "2022-06-21T13:53:00-04:00".parse().expect("an RFC 3339 date");
//! let mut v = Vcon::new(uuid, created);
//! let alice = v.add_party(Party::new().name("Alice"));
//! let bob = v.add_party(Party::new().name("Bob"));
//! let hash = ContentHash::try_new("sha512", &[1, 2, 3]).expect("a hash");
//! let call = v.add_dialog(
//!     Dialog::recording(Content::External {
//!         url: "https://example.com/call.mp3".to_owned(),
//!         hashes: vec![hash],
//!     })
//!     .mediatype("audio/x-mp3")
//!     .parties(Parties::Channels(vec![Channel::One(alice), Channel::One(bob)])),
//! );
//! v.add_session(Session::new().parties(vec![alice, bob]).dialog(vec![call]));
//! let json = v.to_json().expect("the vCon is valid");
//! assert!(
//!     json.starts_with(br#"{"vcon":"0.5.0","uuid":""#),
//!     "the version, then the uuid"
//! );
//!
//! // The same vCon gzipped, read back as vcon-server reads it.
//! let gzipped = v.to_gzip().expect("the vCon is valid");
//! let limits = vcon::read::Limits::new(1 << 20);
//! let found = vcon::read::inspect(&gzipped, None, &limits, &Default::default())
//!     .expect("what vcon::write writes, vcon::read reads");
//! assert!(found.gzip, "the body is gzipped");
//! assert_eq!(found.uuid, uuid, "with the uuid it was written with");
//! ```

use std::borrow::Cow;
use std::fmt;
use std::io::Write;
use std::str::FromStr;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::write::GzEncoder;
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

#[cfg(any(feature = "aws-lc", feature = "openssl"))]
pub(crate) mod algorithms;
mod emit;
mod jose;
// The reader resolves references with what this module reads them with.
pub(crate) mod redaction;

use crate::crypto::{Hash, hash};
#[cfg(any(feature = "aws-lc", feature = "openssl"))]
pub use algorithms::{A256CbcHs512, MlDsa, Rs256, RsaOaep};
use emit::{Node, Obj};
pub use jose::{
    Chain, Compression, ContentEncrypter, CryptoError, KeyEncrypter, Sealed, Signer, Zeroizing,
    encrypt, sign, sign_again,
};
use redaction::MAX_REDACTED_REF;
pub use redaction::{RedactedSegment, RedactedString};

/// A Date as core-05 section 2.2 defines it: an RFC 3339 date and time
/// with its offset.
///
/// It is parsed from text with [`str::parse`], which keeps the text exactly
/// as given, so a precision the caller chose (such as
/// `17:53:26.000+00:00`) is written unchanged; or made from an
/// [`OffsetDateTime`] with [`TryFrom`].
///
/// # Examples
///
/// ```
/// use vcon::write::Date;
///
/// let date: Date = "2022-06-21T17:53:26.000+00:00".parse().expect("RFC 3339");
/// assert_eq!(date.as_str(), "2022-06-21T17:53:26.000+00:00", "kept as given");
/// assert!("2022-06-21T17:53:26".parse::<Date>().is_err(), "no offset");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Date(String);

impl Date {
    /// The text written.
    ///
    /// # Examples
    ///
    /// ```
    /// let date: vcon::write::Date = "2026-10-27T00:00:00Z".parse().expect("RFC 3339");
    /// assert_eq!(date.as_str(), "2026-10-27T00:00:00Z", "the text as given");
    /// ```
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Date {
    type Err = WriteError;

    /// Takes `text` if it is an RFC 3339 date and time with an offset.
    ///
    /// # Errors
    ///
    /// [`WriteError::BadDate`] if it is not.
    fn from_str(text: &str) -> Result<Date, WriteError> {
        OffsetDateTime::parse(text, &Rfc3339).map_err(|_| WriteError::BadDate)?;
        Ok(Date(text.to_owned()))
    }
}

impl TryFrom<OffsetDateTime> for Date {
    type Error = WriteError;

    /// Writes `time` in RFC 3339 form with its offset.
    ///
    /// # Errors
    ///
    /// [`WriteError::BadDate`] if RFC 3339 cannot write it: an offset with
    /// seconds, or a year outside 0 to 9999.
    fn try_from(time: OffsetDateTime) -> Result<Date, WriteError> {
        time.format(&Rfc3339)
            .map(Date)
            .map_err(|_| WriteError::BadDate)
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The largest UnsignedInt (JMAP section 1.3): 2^53 - 1.
const MAX_UNSIGNED_INT: u64 = (1 << 53) - 1;

/// A dialog's duration in seconds: an UnsignedInt or an UnsignedFloat
/// (core-05 2.2, 4.5.3). The two are kept apart, so 2 and 2.0 are written
/// as given.
///
/// # Examples
///
/// ```
/// use vcon::write::Duration;
///
/// let whole = Duration::try_from_secs(60).expect("a whole number of seconds");
/// let fraction = Duration::try_from_secs_f64(33.12).expect("seconds with a fraction");
/// assert_ne!(whole, fraction, "different durations");
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Duration(Seconds);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Seconds {
    Whole(u64),
    Fraction(f64),
}

impl Duration {
    /// A whole number of seconds, written without a decimal point.
    ///
    /// # Errors
    ///
    /// [`WriteError::BadDuration`] if `seconds` is above 2^53 - 1, the
    /// largest UnsignedInt.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::Duration;
    ///
    /// assert!(Duration::try_from_secs(60).is_ok(), "60 seconds");
    /// assert!(Duration::try_from_secs(1 << 53).is_err(), "above 2^53 - 1");
    /// ```
    pub fn try_from_secs(seconds: u64) -> Result<Duration, WriteError> {
        if seconds > MAX_UNSIGNED_INT {
            return Err(WriteError::BadDuration);
        }
        Ok(Duration(Seconds::Whole(seconds)))
    }

    /// A number of seconds written with a decimal point.
    ///
    /// # Errors
    ///
    /// [`WriteError::BadDuration`] if `seconds` is not finite, is negative
    /// (-0.0 included, which is written with a minus sign), or is written in
    /// exponent form without a decimal point, such as 1e300 or 1e-7.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::Duration;
    ///
    /// assert!(Duration::try_from_secs_f64(33.12).is_ok(), "33.12 seconds");
    /// assert!(Duration::try_from_secs_f64(-0.5).is_err(), "negative");
    /// ```
    pub fn try_from_secs_f64(seconds: f64) -> Result<Duration, WriteError> {
        let written = serde_json::Number::from_f64(seconds).map(|n| n.to_string());
        match written {
            Some(text) if !seconds.is_sign_negative() && text.contains('.') => {
                Ok(Duration(Seconds::Fraction(seconds)))
            }
            _ => Err(WriteError::BadDuration),
        }
    }
}

macro_rules! index {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        ///
        /// # Examples
        ///
        /// ```
        #[doc = concat!("let i = vcon::write::", stringify!($name), "::new(2);")]
        #[doc = "assert_eq!(i.get(), 2, \"the index given\");"]
        /// ```
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(usize);

        impl $name {
            /// The index `i`, as other objects write it.
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!("let i = vcon::write::", stringify!($name), "::new(0);")]
            #[doc = "assert_eq!(i.get(), 0, \"the first entry\");"]
            /// ```
            #[must_use]
            pub const fn new(i: usize) -> $name {
                $name(i)
            }

            /// The number written.
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!("assert_eq!(vcon::write::", stringify!($name), "::new(7).get(), 7, \"the number given\");")]
            /// ```
            #[must_use]
            pub const fn get(self) -> usize {
                self.0
            }
        }
    };
}

index!(
    /// An index into `parties`.
    PartyIndex
);
index!(
    /// An index into `dialog`.
    DialogIndex
);
index!(
    /// An index into `attachments`.
    AttachmentIndex
);
index!(
    /// An index into `analysis`.
    AnalysisIndex
);
index!(
    /// An index into `sessions`.
    SessionIndex
);
index!(
    /// An index into `events`. Nothing in a vCon refers to an event, so it
    /// only names one to [`Vcon::replace_event`] and [`Vcon::remove_event`].
    EventIndex
);

/// A ContentHash (core-05 2.2): an algorithm name, a hyphen, and the
/// base64url digest. It is made from a digest with [`ContentHash::try_new`],
/// from the bytes of a file with [`ContentHash::sha512`], or parsed from a
/// token with [`str::parse`].
///
/// The draft defines the hash for the file at a `url`: it "contains the
/// Base64Url encoded hash of the body of the content at the given url"
/// (2.2), and the bytes that come back from the URL are held to it before
/// they are used (6.1). [`ContentHash::matches`] compares one hash with
/// bytes, and [`ContentHash::check`] a `content_hash` of several.
///
/// What the draft leaves open, and what this crate does:
///
/// - **A `content_hash` beside a `url` and a `body`.** The hash is of the
///   file at the URL. The reader does not compare it with the body: the two
///   may differ, and only the bytes from the URL can be held to the hash.
/// - **A `content_hash` beside a `body` and no `url`.** The draft defines
///   no hash of an inline file. It can be the hash of nothing else, so the
///   reader holds it to the body's bytes: the decoded bytes under
///   `base64url`, the UTF-8 bytes of the string under `none`.
/// - **A body under `json`.** The body is a JSON value, which has more than
///   one text, and the draft names no canonical one. Its hash is not
///   compared.
///
/// # Examples
///
/// ```
/// use vcon::write::ContentHash;
///
/// let made = ContentHash::try_new("sha512", &[1, 2, 3]).expect("a hash");
/// let read: ContentHash = "sha512-AQID".parse().expect("a token");
/// assert_eq!(made, read, "the same hash");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContentHash(String);

impl ContentHash {
    /// The hash of algorithm `alg` whose digest is `digest`.
    ///
    /// # Errors
    ///
    /// [`WriteError::BadHash`] if `alg` is empty or holds anything but
    /// lower-case letters and digits, or `digest` is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::ContentHash;
    ///
    /// let hash = ContentHash::try_new("sha512", &[0xfb, 0xff]).expect("a hash");
    /// assert_eq!(hash.as_str(), "sha512--_8", "the digest in base64url");
    /// assert!(ContentHash::try_new("SHA512", &[1]).is_err(), "upper case");
    /// ```
    pub fn try_new(alg: &str, digest: &[u8]) -> Result<ContentHash, WriteError> {
        if !is_hash_algorithm(alg) || digest.is_empty() {
            return Err(WriteError::BadHash);
        }
        Ok(ContentHash(format!(
            "{alg}-{}",
            URL_SAFE_NO_PAD.encode(digest)
        )))
    }

    /// The hash of `content` under SHA-512, the algorithm that core-05
    /// 2.4.2 says "MUST be supported": what to write beside the `url` of a
    /// file with these bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::ContentHash;
    ///
    /// let hash = ContentHash::sha512(b"hello");
    /// assert_eq!(hash.algorithm(), "sha512", "the algorithm");
    /// assert_eq!(hash.digest().len(), 64, "a digest of 512 bits");
    /// assert_eq!(hash.matches(b"hello"), Some(true), "it is the hash of the bytes");
    /// ```
    #[must_use]
    pub fn sha512(content: &[u8]) -> ContentHash {
        ContentHash(format!(
            "sha512-{}",
            URL_SAFE_NO_PAD.encode(hash(Hash::Sha512, content))
        ))
    }

    /// Whether `content` has this hash, for the bytes that came back from
    /// the `url` this hash stands beside (core-05 6.1). None when the
    /// algorithm is not one this crate computes: `sha512`, `sha384` and
    /// `sha256`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::ContentHash;
    ///
    /// let hash = ContentHash::sha512(b"the recording");
    /// assert_eq!(hash.matches(b"the recording"), Some(true), "the file as hashed");
    /// assert_eq!(hash.matches(b"another file"), Some(false), "a file that changed");
    /// let other: ContentHash = "blake3-AQID".parse().expect("a token");
    /// assert_eq!(other.matches(b"the recording"), None, "an algorithm not computed");
    /// ```
    #[must_use]
    pub fn matches(&self, content: &[u8]) -> Option<bool> {
        Some(digest(self.algorithm(), content)? == self.digest())
    }

    /// What the hashes of one `content_hash` say of `content`: the bytes
    /// that came back from the `url` beside it. Every hash of an algorithm
    /// this crate computes is compared, and one that differs is enough to
    /// refuse the bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{ContentHash, Integrity};
    ///
    /// let hashes = [ContentHash::sha512(b"the recording")];
    /// assert_eq!(
    ///     ContentHash::check(&hashes, b"the recording"),
    ///     Integrity::Verified,
    ///     "the file as hashed"
    /// );
    /// assert_eq!(
    ///     ContentHash::check(&hashes, b"another file"),
    ///     Integrity::Differs,
    ///     "a file that changed"
    /// );
    /// assert_eq!(
    ///     ContentHash::check(&[], b"the recording"),
    ///     Integrity::Unverified,
    ///     "no hash, so nothing is known"
    /// );
    /// ```
    #[must_use]
    pub fn check(hashes: &[ContentHash], content: &[u8]) -> Integrity {
        let mut found = Integrity::Unverified;
        let mut digests = Digests::of(content);
        for hash in hashes {
            match digests.matches(hash.as_str()) {
                Some(true) => found = Integrity::Verified,
                Some(false) => return Integrity::Differs,
                None => {}
            }
        }
        found
    }

    /// The token written.
    ///
    /// # Examples
    ///
    /// ```
    /// let hash: vcon::write::ContentHash = "sha512-AQID".parse().expect("a token");
    /// assert_eq!(hash.as_str(), "sha512-AQID", "the token as given");
    /// ```
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The algorithm name: the token up to its first hyphen, since an
    /// algorithm name has none.
    ///
    /// # Examples
    ///
    /// ```
    /// let hash: vcon::write::ContentHash = "sha512--Pj4".parse().expect("a token");
    /// assert_eq!(hash.algorithm(), "sha512", "up to the first hyphen");
    /// ```
    #[must_use]
    pub fn algorithm(&self) -> &str {
        self.0.split_once('-').map_or("", |(alg, _)| alg)
    }

    /// The digest, decoded from base64url.
    ///
    /// # Examples
    ///
    /// ```
    /// let hash: vcon::write::ContentHash = "sha512-AQID".parse().expect("a token");
    /// assert_eq!(hash.digest(), vec![1, 2, 3], "the digest bytes");
    /// ```
    #[must_use]
    pub fn digest(&self) -> Vec<u8> {
        // Every ContentHash was checked to decode when it was made.
        let digest = self.0.split_once('-').map_or("", |(_, d)| d);
        URL_SAFE_NO_PAD.decode(digest).unwrap_or_default()
    }
}

impl FromStr for ContentHash {
    type Err = WriteError;

    /// Takes a token such as `sha512-GLy6...`: the algorithm ends at the
    /// first hyphen, since an algorithm name has none.
    ///
    /// # Errors
    ///
    /// [`WriteError::BadHash`] if the token has no hyphen, its algorithm is
    /// not lower-case letters and digits, or its digest is empty or not
    /// base64url without padding.
    fn from_str(token: &str) -> Result<ContentHash, WriteError> {
        let (alg, digest) = token.split_once('-').ok_or(WriteError::BadHash)?;
        let decoded = URL_SAFE_NO_PAD
            .decode(digest)
            .map_err(|_| WriteError::BadHash)?;
        if !is_hash_algorithm(alg) || decoded.is_empty() {
            return Err(WriteError::BadHash);
        }
        Ok(ContentHash(token.to_owned()))
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the hashes of a `content_hash` say of bytes that claim to be the
/// file ([`ContentHash::check`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Integrity {
    /// At least one hash was computed, and every hash that was computed is
    /// the hash of the bytes.
    Verified,
    /// A hash that was computed is not the hash of the bytes: they are not
    /// the file the vCon refers to.
    Differs,
    /// No hash is of an algorithm this crate computes, so nothing is known
    /// of the bytes.
    Unverified,
}

/// The digest of `content` under the hash `algorithm`, for the algorithms
/// this crate computes: SHA-512, which core-05 2.4.2 says "MUST be
/// supported", SHA-384 and SHA-256.
pub(crate) fn digest(algorithm: &str, content: &[u8]) -> Option<Vec<u8>> {
    let algorithm = match algorithm {
        "sha512" => Hash::Sha512,
        "sha384" => Hash::Sha384,
        "sha256" => Hash::Sha256,
        _ => return None,
    };
    Some(hash(algorithm, content))
}

/// The hash algorithms [`digest`] computes.
const COMPUTED: [&str; 3] = ["sha512", "sha384", "sha256"];

/// The digests of one content, each computed once however many hashes name
/// its algorithm: a `content_hash` may repeat a hash without end, and each
/// repeat would cost a pass over the content.
pub(crate) struct Digests<'a> {
    content: Cow<'a, [u8]>,
    /// The digest under each of [`COMPUTED`], in base64url, once asked for.
    made: [Option<String>; COMPUTED.len()],
}

impl<'a> Digests<'a> {
    pub(crate) fn of(content: impl Into<Cow<'a, [u8]>>) -> Digests<'a> {
        Digests {
            content: content.into(),
            made: [const { None }; COMPUTED.len()],
        }
    }

    /// Whether the content has the hash `token`, such as `sha512-GLy6...`;
    /// `None` when it is no such token or its algorithm is not computed.
    pub(crate) fn matches(&mut self, token: &str) -> Option<bool> {
        let (algorithm, claimed) = token.split_once('-')?;
        let at = COMPUTED.iter().position(|known| *known == algorithm)?;
        if self.made[at].is_none() {
            let real = digest(algorithm, &self.content)?;
            self.made[at] = Some(URL_SAFE_NO_PAD.encode(real));
        }
        Some(self.made[at].as_deref() == Some(claimed))
    }
}

/// A hash algorithm name: lower-case letters and digits, no hyphen
/// (core-05 2.2 ContentHash).
pub(crate) fn is_hash_algorithm(alg: &str) -> bool {
    !alg.is_empty()
        && alg
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// An inline body and the encoding it is written with (core-05 2.3).
///
/// # Examples
///
/// ```
/// use vcon::write::{Body, Content};
///
/// let text = Content::Inline(Body::Text("Good day!".to_owned()));
/// let bytes = Content::Inline(Body::Bytes(vec![0, 1, 2]));
/// assert_ne!(text, bytes, "different bodies");
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Body {
    /// Bytes, written base64url without padding, encoding `base64url`.
    Bytes(Vec<u8>),
    /// Text, written as a JSON string, encoding `none`.
    Text(String),
    /// A JSON value, written as it is, encoding `json`.
    Json(Value),
}

/// The content of a dialog, attachment or analysis.
///
/// # Examples
///
/// ```
/// use vcon::write::{Content, ContentHash};
///
/// let hash = ContentHash::try_new("sha512", &[1, 2, 3]).expect("a hash");
/// let external = Content::External {
///     url: "https://example.com/call.mp3".to_owned(),
///     hashes: vec![hash],
/// };
/// assert_ne!(external, Content::Absent, "content is present");
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Content {
    /// In the vCon: `body` and `encoding` (2.3).
    Inline(Body),
    /// Elsewhere: an https `url` and at least one `content_hash` (2.4).
    External {
        /// Where the content is.
        url: String,
        /// Its hashes: one is written as a string, several as an array.
        hashes: Vec<ContentHash>,
    },
    /// The `url` redacted and its `content_hash` kept, as in core-05 B.8;
    /// only in a redacted vCon.
    HashOnly(Vec<ContentHash>),
    /// No content: only in a redacted vCon, a removed dialog, a recording
    /// placeholder, or a dialog type that has no content.
    Absent,
}

/// A reference to another vCon instance version, for `amended_from` or
/// `redacted_from` (core-05: the Redacted_from Object of 4.1.8 and the
/// Amended_from Object of 4.1.9).
///
/// # Examples
///
/// ```
/// use vcon::write::{ContentHash, Reference};
///
/// let prior = vcon::write::uuid_v8(0, 0, "vcon.example.com");
/// let hash = ContentHash::try_new("sha512", &[1, 2, 3]).expect("a hash");
/// let both = Reference::by_uuid(prior).with_url("https://example.com/prior.vcon", vec![hash]);
/// assert_ne!(both, Reference::by_uuid(prior), "the url is part of it");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reference {
    uuid: Option<Uuid>,
    url: Option<String>,
    hashes: Vec<ContentHash>,
}

impl Reference {
    /// The vCon with this uuid.
    ///
    /// # Examples
    ///
    /// ```
    /// let prior = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let reference = vcon::write::Reference::by_uuid(prior);
    /// assert_eq!(reference, vcon::write::Reference::by_uuid(prior), "the same uuid");
    /// ```
    #[must_use]
    pub fn by_uuid(uuid: Uuid) -> Reference {
        Reference {
            uuid: Some(uuid),
            url: None,
            hashes: Vec::new(),
        }
    }

    /// The vCon at an https `url`, with its hashes. Both are checked when
    /// the vCon that holds the reference is written.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{ContentHash, Reference};
    ///
    /// let hash = ContentHash::try_new("sha512", &[1, 2, 3]).expect("a hash");
    /// let at = Reference::by_url("https://example.com/prior.vcon", vec![hash]);
    /// let prior = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// assert_ne!(at, Reference::by_uuid(prior), "a url, not a uuid");
    /// ```
    #[must_use]
    pub fn by_url(url: impl Into<String>, hashes: Vec<ContentHash>) -> Reference {
        Reference {
            uuid: None,
            url: Some(url.into()),
            hashes,
        }
    }

    /// The same reference, with the vCon's https `url` and its hashes too.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{ContentHash, Reference};
    ///
    /// let prior = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let hash = ContentHash::try_new("sha512", &[1, 2, 3]).expect("a hash");
    /// let both = Reference::by_uuid(prior).with_url("https://example.com/prior.vcon", vec![hash]);
    /// assert_ne!(both, Reference::by_uuid(prior), "the url was added");
    /// ```
    #[must_use]
    pub fn with_url(mut self, url: impl Into<String>, hashes: Vec<ContentHash>) -> Reference {
        self.url = Some(url.into());
        self.hashes = hashes;
        self
    }
}

/// A Civicaddress Object (core-05 4.4.9): each member a string, written
/// with its lower-case name in the draft's order, whatever order it was set
/// in.
///
/// # Examples
///
/// ```
/// use vcon::write::{CivicAddress, Party};
///
/// let party = Party::new().civicaddress(CivicAddress::new().country("US").a1("CA"));
/// assert_ne!(party, Party::new(), "the party has an address");
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct CivicAddress {
    members: Vec<(&'static str, String)>,
}

macro_rules! civic {
    ($($name:ident),*) => {
        impl CivicAddress {
            /// An empty Civicaddress Object.
            ///
            /// # Examples
            ///
            /// ```
            /// let address = vcon::write::CivicAddress::new();
            /// assert_eq!(address, vcon::write::CivicAddress::default(), "no members");
            /// ```
            #[must_use]
            pub fn new() -> CivicAddress {
                CivicAddress::default()
            }
            $(
                #[doc = concat!("Sets `", stringify!($name), "`.")]
                ///
                /// # Examples
                ///
                /// ```
                #[doc = concat!("let address = vcon::write::CivicAddress::new().", stringify!($name), "(\"x\");")]
                #[doc = "assert_ne!(address, vcon::write::CivicAddress::new(), \"one member set\");"]
                /// ```
                #[must_use]
                pub fn $name(mut self, value: impl Into<String>) -> CivicAddress {
                    self.set(stringify!($name), value.into());
                    self
                }
            )*
        }
        /// The members in the draft's order.
        pub(crate) const CIVIC_ORDER: &[&str] = &[$(stringify!($name)),*];
    };
}

civic!(
    country, a1, a2, a3, a4, a5, a6, prd, pod, sts, hno, hns, lmk, loc, flr, nam, pc
);

impl CivicAddress {
    fn set(&mut self, name: &'static str, value: String) {
        match self.members.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value,
            None => self.members.push((name, value)),
        }
    }
}

/// Members an extension adds to an object, in the order they were set,
/// each with the extension that defines it.
#[derive(Debug, Clone, Default, PartialEq)]
struct Members(Vec<Member>);

/// One member an extension defines.
#[derive(Debug, Clone, PartialEq)]
struct Member {
    extension: String,
    name: String,
    value: Value,
}

/// Names inspect still reads at the top of a vCon, from older syntax:
/// an extension member of that name would change what it finds.
const RESERVED: [&str; 3] = ["vcon", "must_support", "appended"];

const TOP_MEMBERS: &[&str] = &[
    "uuid",
    "extensions",
    "critical",
    "created_at",
    "updated_at",
    "subject",
    "redacted_from",
    "amended_from",
    "sessions",
    "parties",
    "events",
    "dialog",
    "analysis",
    "attachments",
    "redacted_strings",
    // The names 0.4.0 gave the two links: a reader of that version would
    // take an extension member of either name for a link.
    "redacted",
    "amended",
    // The members that make inspect read a signed or encrypted vCon.
    "payload",
    "signatures",
    "ciphertext",
    "recipients",
];
const PARTY_MEMBERS: &[&str] = &[
    "tel",
    "sip",
    "stir",
    "mailto",
    "name",
    "did",
    "validation",
    "gmlpos",
    "civicaddress",
    "uuid",
    "type",
    "org",
    "dept",
];
const SESSION_MEMBERS: &[&str] = &[
    "start",
    "duration",
    "parties",
    "originator",
    "session_id",
    "sessions",
    "dialog",
];
const SESSION_REFERENCE_MEMBERS: &[&str] = &["session", "type", "description"];
const EVENT_MEMBERS: &[&str] = &[
    "type",
    "time",
    "sessions",
    "party",
    "dialog",
    "channel",
    "contributors",
    "button",
    "transferee",
    "transfer_target",
    "consultation",
    "target_session",
];
const DIALOG_MEMBERS: &[&str] = &[
    "type",
    "start",
    "duration",
    "parties",
    "mediatype",
    "filename",
    "body",
    "encoding",
    "url",
    "content_hash",
    "disposition",
    "session_id",
    "application",
    "message_id",
    "redacted_segments",
    // What 0.4.0 defined for a Dialog Object and core-05 removed
    // (Appendix A.1): no extension member takes one of these names.
    "originator",
    "recordings",
    "recording_set",
    "party_history",
    "transferee",
    "transferor",
    "transfer_target",
    "original",
    "consultation",
    "target_dialog",
];
const ATTACHMENT_MEMBERS: &[&str] = &[
    "purpose",
    "start",
    "party",
    "dialog",
    "session",
    "mediatype",
    "filename",
    "body",
    "encoding",
    "url",
    "content_hash",
];
const ANALYSIS_MEMBERS: &[&str] = &[
    "type",
    "dialog",
    "sessions",
    "attachment",
    "analysis",
    "mediatype",
    "filename",
    "vendor",
    "product",
    "schema",
    "body",
    "encoding",
    "url",
    "content_hash",
];

impl Members {
    /// Sets `name`, which `extension` defines, unless `core` or
    /// [`RESERVED`] holds it; a name set again keeps its first place and
    /// takes the new value and extension.
    fn set(
        &mut self,
        core: &[&str],
        extension: &str,
        name: &str,
        value: Value,
    ) -> Result<(), WriteError> {
        if extension.is_empty() {
            return Err(WriteError::NoExtensionName);
        }
        if core.contains(&name) || RESERVED.contains(&name) {
            return Err(WriteError::CoreMember(name.to_owned()));
        }
        match self.0.iter_mut().find(|m| m.name == name) {
            Some(slot) => {
                extension.clone_into(&mut slot.extension);
                slot.value = value;
            }
            None => self.0.push(Member {
                extension: extension.to_owned(),
                name: name.to_owned(),
                value,
            }),
        }
        Ok(())
    }

    fn put_into(&self, obj: &mut Obj) {
        for member in &self.0 {
            obj.put(&member.name, Node::Val(member.value.clone()));
        }
    }

    /// Adds the extensions these members come from to `used`.
    fn note(&self, used: &mut Vec<String>) {
        for member in &self.0 {
            note(used, &member.extension);
        }
    }
}

/// Adds `extension` to `used`, once.
fn note(used: &mut Vec<String>, extension: &str) {
    if !used.iter().any(|e| e == extension) {
        used.push(extension.to_owned());
    }
}

/// A Party Object (core-05 4.4). A `did` is checked when the vCon is
/// written: it has the form of a DID, `did:`, a method name and a
/// method-specific identifier.
///
/// # Examples
///
/// ```
/// use vcon::write::Party;
///
/// let alice = Party::new().tel("+15555550100").name("Alice").kind("person");
/// assert_ne!(alice, Party::new(), "the party has members");
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Party {
    tel: Option<String>,
    sip: Option<String>,
    stir: Option<String>,
    mailto: Option<String>,
    name: Option<String>,
    did: Option<String>,
    validation: Option<String>,
    gmlpos: Option<String>,
    civicaddress: Option<CivicAddress>,
    uuid: Option<String>,
    kind: Option<String>,
    org: Option<String>,
    dept: Option<String>,
    members: Members,
}

/// Setters of text members, by value. `$base` is the expression an
/// example starts from.
macro_rules! text_setters {
    ($ty:ident, $base:literal { $($(#[$doc:meta])* $method:ident => $field:ident),* $(,)? }) => {
        impl $ty {
            $(
                $(#[$doc])*
                ///
                /// # Examples
                ///
                /// ```
                #[doc = concat!("let set = ", $base, ".", stringify!($method), "(\"x\");")]
                #[doc = concat!("assert_ne!(set, ", $base, ", \"the member is set\");")]
                /// ```
                #[must_use]
                pub fn $method(mut self, value: impl Into<String>) -> $ty {
                    self.$field = Some(value.into());
                    self
                }
            )*
        }
    };
}

text_setters!(Party, "vcon::write::Party::new()" {
    /// Sets `tel`.
    tel => tel,
    /// Sets `sip`.
    sip => sip,
    /// Sets `stir`, a PASSporT in JWS Compact Serialization.
    stir => stir,
    /// Sets `mailto`.
    mailto => mailto,
    /// Sets `name`.
    name => name,
    /// Sets `did`.
    did => did,
    /// Sets `validation`.
    validation => validation,
    /// Sets `gmlpos`.
    gmlpos => gmlpos,
    /// Sets `uuid`, a free-form identifier of the participant (4.4.10).
    uuid => uuid,
    /// Sets `type`, such as `person`, `bot` or `organization`.
    kind => kind,
    /// Sets `org`.
    org => org,
    /// Sets `dept`.
    dept => dept,
});

impl Party {
    /// A Party Object with no members, written as `{}`.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(vcon::write::Party::new(), vcon::write::Party::default(), "no members");
    /// ```
    #[must_use]
    pub fn new() -> Party {
        Party::default()
    }

    /// Sets `civicaddress`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{CivicAddress, Party};
    ///
    /// let party = Party::new().civicaddress(CivicAddress::new().country("US"));
    /// assert_ne!(party, Party::new(), "the address is set");
    /// ```
    #[must_use]
    pub fn civicaddress(mut self, address: CivicAddress) -> Party {
        self.civicaddress = Some(address);
        self
    }

    /// Sets a member that the extension `extension` defines; setting a
    /// name again replaces its value and keeps its place. The vCon that
    /// holds the party lists `extension` in `extensions`.
    ///
    /// # Errors
    ///
    /// [`WriteError::CoreMember`] if `name` is a member core-05 defines for
    /// a Party Object, or `vcon`, `must_support` or `appended`;
    /// [`WriteError::NoExtensionName`] if `extension` is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    /// use vcon::write::Party;
    ///
    /// let party = Party::new().set_member("example", "example_role", json!("agent")).expect("free");
    /// assert_ne!(party, Party::new(), "the member is set");
    /// assert!(Party::new().set_member("example", "name", json!("x")).is_err(), "a core member");
    /// ```
    pub fn set_member(
        mut self,
        extension: &str,
        name: &str,
        value: Value,
    ) -> Result<Party, WriteError> {
        self.members.set(PARTY_MEMBERS, extension, name, value)?;
        Ok(self)
    }
}

/// A token of a parameter: one the draft defines, or one an extension
/// does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token<T> {
    Core(T),
    Extension { extension: String, token: String },
}

impl<T: Copy> Token<T> {
    /// The token `token` that `extension` defines. `core` reads the
    /// draft's own tokens, which an extension does not define again.
    fn extension(
        extension: &str,
        token: &str,
        core: fn(&str) -> Option<T>,
    ) -> Result<Token<T>, WriteError> {
        if extension.is_empty() {
            return Err(WriteError::NoExtensionName);
        }
        if token.is_empty() || core(token).is_some() {
            return Err(WriteError::CoreValue(token.to_owned()));
        }
        Ok(Token::Extension {
            extension: extension.to_owned(),
            token: token.to_owned(),
        })
    }

    /// The draft's token, if this is one.
    fn core(&self) -> Option<T> {
        match self {
            Token::Core(kind) => Some(*kind),
            Token::Extension { .. } => None,
        }
    }

    /// The text written, given how a core token is spelled.
    fn text(&self, spell: fn(T) -> &'static str) -> &str {
        match self {
            Token::Core(kind) => spell(*kind),
            Token::Extension { token, .. } => token,
        }
    }

    /// Adds the extension that defines the token, if one does, to `used`.
    fn note(&self, used: &mut Vec<String>) {
        if let Token::Extension { extension, .. } = self {
            note(used, extension);
        }
    }
}

/// A closed set of tokens the draft defines for one parameter: the enum,
/// its `as_str` and `from_token`, and `Display`. `$example` is the variant
/// the examples show and `$shown` its token.
macro_rules! tokens {
    (
        $(#[$doc:meta])*
        $name:ident, $example:ident = $shown:literal {
            $($variant:ident => $token:literal),* $(,)?
        }
    ) => {
        $(#[$doc])*
        ///
        /// # Examples
        ///
        /// ```
        #[doc = concat!("use vcon::write::", stringify!($name), ";")]
        ///
        #[doc = concat!("assert_eq!(", stringify!($name), "::", stringify!($example), ".as_str(), \"", $shown, "\", \"as the draft spells it\");")]
        #[doc = concat!("assert_eq!(", stringify!($name), "::", stringify!($example), ".to_string(), \"", $shown, "\", \"Display too\");")]
        /// ```
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $name {
            $(
                #[doc = concat!("`", $token, "`")]
                $variant,
            )*
        }

        impl $name {
            /// The value written.
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!("let token = vcon::write::", stringify!($name), "::", stringify!($example), ".as_str();")]
            #[doc = concat!("assert_eq!(token, \"", $shown, "\", \"the value written\");")]
            /// ```
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $token,)*
                }
            }

            /// The value the token `token` names; `None` for any other
            /// text, such as a value an extension defines.
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!("use vcon::write::", stringify!($name), ";")]
            ///
            #[doc = concat!("assert_eq!(", stringify!($name), "::from_token(\"", $shown, "\"), Some(", stringify!($name), "::", stringify!($example), "), \"the draft's token\");")]
            #[doc = concat!("assert_eq!(", stringify!($name), "::from_token(\"example-token\"), None, \"not the draft's\");")]
            /// ```
            #[must_use]
            pub fn from_token(token: &str) -> Option<$name> {
                match token {
                    $($token => Some($name::$variant),)*
                    _ => None,
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

tokens!(
    /// The type of a Dialog Object (core-05 4.5.1). An extension's own
    /// type is given to [`Dialog::extension`].
    DialogType, Incomplete = "incomplete" {
        Recording => "recording",
        Text => "text",
        Incomplete => "incomplete",
    }
);

tokens!(
    /// Why a call or conversation failed (core-05 4.5.8).
    Disposition, HungUp = "hung-up" {
        NoAnswer => "no-answer",
        Congestion => "congestion",
        Failed => "failed",
        Busy => "busy",
        HungUp => "hung-up",
        VoicemailNoMessage => "voicemail-no-message",
    }
);

tokens!(
    /// A party event type (core-05 4.3.1, Party Event Types): a change in
    /// how a party takes part in a session.
    PartyEvent, Unhold = "unhold" {
        Join => "join",
        Drop => "drop",
        Hold => "hold",
        Unhold => "unhold",
        Mute => "mute",
        Unmute => "unmute",
    }
);

tokens!(
    /// The type of an Event Object (core-05 4.3.1): every token the draft
    /// defines. An extension's own type is given to [`Event::extension`].
    EventType, ChannelContributors = "channel-contributors" {
        Join => "join",
        Drop => "drop",
        Hold => "hold",
        Unhold => "unhold",
        Mute => "mute",
        Unmute => "unmute",
        Keydown => "keydown",
        Keyup => "keyup",
        ConsultationStart => "consultation-start",
        BlindTransfer => "blind-transfer",
        ConsultativeTransfer => "consultative-transfer",
        TransferAbandoned => "transfer-abandoned",
        ChannelContributors => "channel-contributors",
    }
);

impl From<PartyEvent> for EventType {
    fn from(event: PartyEvent) -> EventType {
        match event {
            PartyEvent::Join => EventType::Join,
            PartyEvent::Drop => EventType::Drop,
            PartyEvent::Hold => EventType::Hold,
            PartyEvent::Unhold => EventType::Unhold,
            PartyEvent::Mute => EventType::Mute,
            PartyEvent::Unmute => EventType::Unmute,
        }
    }
}

tokens!(
    /// How a session relates to the session that refers to it (core-05
    /// 4.2.8, the Session_Reference Object's `type`). An extension's own
    /// relation is given to [`SessionReference::extension`].
    SessionRelation, Breakout = "breakout" {
        Child => "child",
        Peer => "peer",
        Precursor => "precursor",
        Breakout => "breakout",
    }
);

/// What every transfer event names (core-05 4.3.1, Transfer Event Types):
/// the session of the original call between the Transferee and the
/// Transferor, and those two parties.
///
/// # Examples
///
/// ```
/// use vcon::write::{PartyIndex, SessionIndex, Transfer};
///
/// let roles = Transfer::new(SessionIndex::new(0), PartyIndex::new(1), PartyIndex::new(0));
/// let other = Transfer::new(SessionIndex::new(0), PartyIndex::new(1), PartyIndex::new(2));
/// assert_ne!(roles, other, "another transferee");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Transfer {
    original: SessionIndex,
    transferor: PartyIndex,
    transferee: PartyIndex,
}

impl Transfer {
    /// The transfer of `transferee` by `transferor`, who were in the call
    /// that the session `original` is.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{PartyIndex, SessionIndex, Transfer};
    ///
    /// let roles = Transfer::new(SessionIndex::new(0), PartyIndex::new(1), PartyIndex::new(0));
    /// assert_eq!(roles, Transfer::new(SessionIndex::new(0), PartyIndex::new(1), PartyIndex::new(0)), "the same roles");
    /// ```
    #[must_use]
    pub const fn new(
        original: SessionIndex,
        transferor: PartyIndex,
        transferee: PartyIndex,
    ) -> Transfer {
        Transfer {
            original,
            transferor,
            transferee,
        }
    }
}

/// An Event Object (core-05 4.3). Each constructor takes what Tables 2 to
/// 4 mark M for its type and sets nothing they mark X or SN, so an event
/// of a type the draft defines always has the members its type allows.
///
/// # Examples
///
/// ```
/// use vcon::write::{Event, PartyEvent, PartyIndex, SessionIndex};
///
/// let time: vcon::write::Date = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
/// let call = vec![SessionIndex::new(0)];
/// let joined = Event::party(PartyEvent::Join, time.clone(), call.clone(), PartyIndex::new(0));
/// let pressed = Event::keydown(time, call, PartyIndex::new(0), "5");
/// assert_ne!(joined, pressed, "a join is not a key press");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    kind: Token<EventType>,
    time: Date,
    sessions: Vec<SessionIndex>,
    party: Option<PartyIndex>,
    dialog: Option<DialogIndex>,
    channel: Option<usize>,
    contributors: Vec<PartyIndex>,
    button: Option<String>,
    transferee: Option<PartyIndex>,
    transfer_target: Option<PartyIndex>,
    consultation: Option<SessionIndex>,
    target_session: Option<SessionIndex>,
    members: Members,
}

impl Event {
    /// An event of type `kind` at `time`, with no other member.
    fn of(kind: Token<EventType>, time: Date) -> Event {
        Event {
            kind,
            time,
            sessions: Vec::new(),
            party: None,
            dialog: None,
            channel: None,
            contributors: Vec::new(),
            button: None,
            transferee: None,
            transfer_target: None,
            consultation: None,
            target_session: None,
            members: Members::default(),
        }
    }

    /// A transfer event of type `kind`: `sessions` is the one index of the
    /// original call and `party` the Transferor (Table 3, notes 1 and 2).
    fn transfer(kind: EventType, time: Date, roles: Transfer) -> Event {
        let mut event = Event::of(Token::Core(kind), time);
        event.sessions = vec![roles.original];
        event.party = Some(roles.transferor);
        event.transferee = Some(roles.transferee);
        event
    }

    /// A party event: at `time`, `party` joined or dropped out of
    /// `sessions`, or was put on or taken off hold or mute in them. One
    /// session is written as an index, several as an array.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, PartyEvent, PartyIndex, SessionIndex};
    ///
    /// let time = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let held = Event::party(PartyEvent::Hold, time, vec![SessionIndex::new(0)], PartyIndex::new(1));
    /// assert_eq!(held.clone(), held, "an event");
    /// ```
    #[must_use]
    pub fn party(
        kind: PartyEvent,
        time: Date,
        sessions: Vec<SessionIndex>,
        party: PartyIndex,
    ) -> Event {
        let mut event = Event::of(Token::Core(kind.into()), time);
        event.sessions = sessions;
        event.party = Some(party);
        event
    }

    /// A key event: at `time`, `party` pressed the DTMF or application key
    /// or button `button` in `sessions`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, PartyIndex, SessionIndex};
    ///
    /// let time: vcon::write::Date = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let call = vec![SessionIndex::new(0)];
    /// let down = Event::keydown(time.clone(), call.clone(), PartyIndex::new(0), "#");
    /// assert_ne!(down, Event::keyup(time, call, PartyIndex::new(0), "#"), "down is not up");
    /// ```
    #[must_use]
    pub fn keydown(
        time: Date,
        sessions: Vec<SessionIndex>,
        party: PartyIndex,
        button: impl Into<String>,
    ) -> Event {
        let mut event = Event::party(PartyEvent::Join, time, sessions, party);
        event.kind = Token::Core(EventType::Keydown);
        event.button = Some(button.into());
        event
    }

    /// A key event: at `time`, `party` released the key or button `button`
    /// in `sessions`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, PartyIndex, SessionIndex};
    ///
    /// let time = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let up = Event::keyup(time, vec![SessionIndex::new(0)], PartyIndex::new(0), "5");
    /// assert_eq!(up.clone(), up, "an event");
    /// ```
    #[must_use]
    pub fn keyup(
        time: Date,
        sessions: Vec<SessionIndex>,
        party: PartyIndex,
        button: impl Into<String>,
    ) -> Event {
        let mut event = Event::keydown(time, sessions, party, button);
        event.kind = Token::Core(EventType::Keyup);
        event
    }

    /// A `consultation-start` event: at `time` the Transferor started the
    /// consultative call, the session `consultation`, with the party
    /// `transfer_target`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, PartyIndex, SessionIndex, Transfer};
    ///
    /// let time = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let roles = Transfer::new(SessionIndex::new(0), PartyIndex::new(1), PartyIndex::new(0));
    /// let started = Event::consultation_start(time, roles, PartyIndex::new(2), SessionIndex::new(1));
    /// assert_eq!(started.clone(), started, "an event");
    /// ```
    #[must_use]
    pub fn consultation_start(
        time: Date,
        roles: Transfer,
        transfer_target: PartyIndex,
        consultation: SessionIndex,
    ) -> Event {
        let mut event = Event::transfer(EventType::ConsultationStart, time, roles);
        event.transfer_target = Some(transfer_target);
        event.consultation = Some(consultation);
        event
    }

    /// A `blind-transfer` event: at `time` the Transferor transferred the
    /// Transferee to the party `transfer_target` with no consultative
    /// call; `target_session` is the session of the target call.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, PartyIndex, SessionIndex, Transfer};
    ///
    /// let time = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let roles = Transfer::new(SessionIndex::new(0), PartyIndex::new(1), PartyIndex::new(0));
    /// let blind = Event::blind_transfer(time, roles, PartyIndex::new(2), SessionIndex::new(1));
    /// assert_eq!(blind.clone(), blind, "an event");
    /// ```
    #[must_use]
    pub fn blind_transfer(
        time: Date,
        roles: Transfer,
        transfer_target: PartyIndex,
        target_session: SessionIndex,
    ) -> Event {
        let mut event = Event::transfer(EventType::BlindTransfer, time, roles);
        event.transfer_target = Some(transfer_target);
        event.target_session = Some(target_session);
        event
    }

    /// A `consultative-transfer` event: at `time` the Transferor, after
    /// the consultative call `consultation`, transferred the Transferee to
    /// the party `transfer_target`; `target_session` is the session of the
    /// target call.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, PartyIndex, SessionIndex, Transfer};
    ///
    /// let time = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let roles = Transfer::new(SessionIndex::new(0), PartyIndex::new(1), PartyIndex::new(0));
    /// let done = Event::consultative_transfer(
    ///     time,
    ///     roles,
    ///     PartyIndex::new(2),
    ///     SessionIndex::new(1),
    ///     SessionIndex::new(2),
    /// );
    /// assert_eq!(done.clone(), done, "an event");
    /// ```
    #[must_use]
    pub fn consultative_transfer(
        time: Date,
        roles: Transfer,
        transfer_target: PartyIndex,
        consultation: SessionIndex,
        target_session: SessionIndex,
    ) -> Event {
        let mut event = Event::consultation_start(time, roles, transfer_target, consultation);
        event.kind = Token::Core(EventType::ConsultativeTransfer);
        event.target_session = Some(target_session);
        event
    }

    /// A `transfer-abandoned` event: at `time` the Transferor gave up the
    /// transfer. `transfer_target` is `None` when the transfer was
    /// abandoned before a target was identified, and `consultation` when
    /// there was no consultative call.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, PartyIndex, SessionIndex, Transfer};
    ///
    /// let time: vcon::write::Date = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let roles = Transfer::new(SessionIndex::new(0), PartyIndex::new(1), PartyIndex::new(0));
    /// let early = Event::transfer_abandoned(time.clone(), roles, None, None);
    /// let late = Event::transfer_abandoned(time, roles, Some(PartyIndex::new(2)), Some(SessionIndex::new(1)));
    /// assert_ne!(early, late, "abandoned before and after the consultation");
    /// ```
    #[must_use]
    pub fn transfer_abandoned(
        time: Date,
        roles: Transfer,
        transfer_target: Option<PartyIndex>,
        consultation: Option<SessionIndex>,
    ) -> Event {
        let mut event = Event::transfer(EventType::TransferAbandoned, time, roles);
        event.transfer_target = transfer_target;
        event.consultation = consultation;
        event
    }

    /// A `channel-contributors` event: from `time`, `contributors` are the
    /// parties captured on channel `channel` of the recording `dialog`,
    /// where 0 is the first channel. No contributor means that no party
    /// contributes to the channel from then on, and `contributors` is not
    /// written; one is written as an index, several as an array.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{DialogIndex, Event, PartyIndex};
    ///
    /// let time: vcon::write::Date = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let talking = Event::channel_contributors(time.clone(), DialogIndex::new(0), 1, vec![PartyIndex::new(2)]);
    /// let silent = Event::channel_contributors(time, DialogIndex::new(0), 1, Vec::new());
    /// assert_ne!(talking, silent, "a party, then no party");
    /// ```
    #[must_use]
    pub fn channel_contributors(
        time: Date,
        dialog: DialogIndex,
        channel: usize,
        contributors: Vec<PartyIndex>,
    ) -> Event {
        let mut event = Event::of(Token::Core(EventType::ChannelContributors), time);
        event.dialog = Some(dialog);
        event.channel = Some(channel);
        event.contributors = contributors;
        event
    }

    /// An event of the type `kind` that the extension `extension` defines,
    /// at `time`, with the core members such an event may use: the
    /// sessions it occurred in, the party and the dialog it relates to.
    /// The extension's own members are set with [`Event::set_member`].
    ///
    /// # Errors
    ///
    /// [`WriteError::NoExtensionName`] if `extension` is empty;
    /// [`WriteError::CoreValue`] if `kind` is empty or a type the draft
    /// defines.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, SessionIndex};
    ///
    /// let time: vcon::write::Date = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let call = vec![SessionIndex::new(0)];
    /// assert!(Event::extension("example", "tool-call", time.clone(), call.clone(), None, None).is_ok(), "an extension's type");
    /// assert!(Event::extension("example", "join", time, call, None, None).is_err(), "the draft's own type");
    /// ```
    pub fn extension(
        extension: &str,
        kind: &str,
        time: Date,
        sessions: Vec<SessionIndex>,
        party: Option<PartyIndex>,
        dialog: Option<DialogIndex>,
    ) -> Result<Event, WriteError> {
        let kind = Token::extension(extension, kind, EventType::from_token)?;
        let mut event = Event::of(kind, time);
        event.sessions = sessions;
        event.party = party;
        event.dialog = dialog;
        Ok(event)
    }

    /// The event's type, if it is one the draft defines.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{DialogIndex, Event, EventType};
    ///
    /// let time = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let event = Event::channel_contributors(time, DialogIndex::new(0), 0, Vec::new());
    /// assert_eq!(event.kind(), Some(EventType::ChannelContributors), "its type");
    /// ```
    #[must_use]
    pub fn kind(&self) -> Option<EventType> {
        self.kind.core()
    }

    /// Sets a member that the extension `extension` defines; setting a
    /// name again replaces its value and keeps its place. The vCon that
    /// holds the event lists `extension` in `extensions`.
    ///
    /// # Errors
    ///
    /// [`WriteError::CoreMember`] if `name` is a member core-05 defines for
    /// an Event Object, or `vcon`, `must_support` or `appended`;
    /// [`WriteError::NoExtensionName`] if `extension` is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    /// use vcon::write::{DialogIndex, Event};
    ///
    /// let time = "2022-06-21T17:53:26Z".parse().expect("RFC 3339");
    /// let event = Event::channel_contributors(time, DialogIndex::new(0), 0, Vec::new());
    /// assert!(event.clone().set_member("example", "example_level", json!(3)).is_ok(), "free");
    /// assert!(event.set_member("example", "button", json!("5")).is_err(), "a core member");
    /// ```
    pub fn set_member(
        mut self,
        extension: &str,
        name: &str,
        value: Value,
    ) -> Result<Event, WriteError> {
        self.members.set(EVENT_MEMBERS, extension, name, value)?;
        Ok(self)
    }
}

/// One channel of a dialog's `parties` (core-05 4.5.4).
///
/// # Examples
///
/// ```
/// use vcon::write::{Channel, PartyIndex};
///
/// let mixed = Channel::Mix(vec![PartyIndex::new(0), PartyIndex::new(1)]);
/// assert_ne!(mixed, Channel::Unrecorded, "a channel with parties");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Channel {
    /// One party.
    One(PartyIndex),
    /// The parties mixed into the channel.
    Mix(Vec<PartyIndex>),
    /// A channel with no party recorded, written as `null`.
    Unrecorded,
}

/// A dialog's `parties` (core-05 4.5.4): the parties that contributed to
/// it. Those that received it are in the `parties` of its session.
///
/// # Examples
///
/// ```
/// use vcon::write::{Channel, Parties, PartyIndex};
///
/// let two = Parties::Channels(vec![Channel::One(PartyIndex::new(0)), Channel::Unrecorded]);
/// assert_ne!(two, Parties::One(PartyIndex::new(0)), "an array, not one index");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Parties {
    /// One index.
    One(PartyIndex),
    /// An array: the parties mixed into a single channel, or one entry per
    /// channel.
    Channels(Vec<Channel>),
}

/// A SessionId Object (core-05 2.2), or the empty object a party with no
/// session id has (4.5.9).
///
/// # Examples
///
/// ```
/// use vcon::write::SessionId;
///
/// let ids = SessionId::new("local-id", "remote-id");
/// assert_ne!(ids, SessionId::none(), "ids, not {{}}");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionId(Option<(String, String)>);

impl SessionId {
    /// The session ids `local` and `remote`.
    ///
    /// # Examples
    ///
    /// ```
    /// let ids = vcon::write::SessionId::new("local-id", "remote-id");
    /// assert_eq!(ids.clone(), ids, "a session id");
    /// ```
    #[must_use]
    pub fn new(local: impl Into<String>, remote: impl Into<String>) -> SessionId {
        SessionId(Some((local.into(), remote.into())))
    }

    /// `{}`: no session id for this party.
    ///
    /// # Examples
    ///
    /// ```
    /// let none = vcon::write::SessionId::none();
    /// assert_eq!(none, vcon::write::SessionId::none(), "always {{}}");
    /// ```
    #[must_use]
    pub fn none() -> SessionId {
        SessionId(None)
    }
}

/// One entry of an array of session ids, in the shape of `parties`.
///
/// # Examples
///
/// ```
/// use vcon::write::{SessionChannel, SessionId};
///
/// let one = SessionChannel::One(SessionId::none());
/// assert_ne!(one, SessionChannel::Mix(vec![]), "one, not a mix");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SessionChannel {
    /// One SessionId.
    One(SessionId),
    /// An array of them.
    Mix(Vec<SessionId>),
}

/// A dialog's `session_id` (core-05 4.5.9). An array of them follows the
/// shape of the dialog's `parties`, which is checked when the vCon is
/// written.
///
/// # Examples
///
/// ```
/// use vcon::write::{SessionId, SessionIds};
///
/// let all = SessionIds::One(SessionId::new("local-id", "remote-id"));
/// assert_ne!(all, SessionIds::Channels(vec![]), "one for every party");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SessionIds {
    /// One SessionId for every party.
    One(SessionId),
    /// An array that follows the shape of `parties`.
    Channels(Vec<SessionChannel>),
}

/// One index or an array of them, as analysis `dialog` and `attachment`
/// are written.
#[derive(Debug, Clone, PartialEq, Eq)]
enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<T: Copy> From<Vec<T>> for OneOrMany<T> {
    /// One index is written as a number, any other count as an array.
    fn from(list: Vec<T>) -> OneOrMany<T> {
        if let [one] = list[..] {
            OneOrMany::One(one)
        } else {
            OneOrMany::Many(list)
        }
    }
}

/// Setters of typed members, by value. `$base` is the expression an
/// example starts from and `$value` the value it sets.
macro_rules! setters {
    ($ty:ident { $($(#[$doc:meta])* $method:ident($arg:ty) => $field:ident, $base:literal, $value:literal);* $(;)? }) => {
        impl $ty {
            $(
                $(#[$doc])*
                ///
                /// # Examples
                ///
                /// ```
                #[doc = concat!("let set = ", $base, ".", stringify!($method), "(", $value, ");")]
                #[doc = concat!("assert_ne!(set, ", $base, ", \"the member is set\");")]
                /// ```
                #[must_use]
                pub fn $method(mut self, value: $arg) -> $ty {
                    self.$field = Some(value);
                    self
                }
            )*
        }
    };
}

/// A Session_Reference Object (core-05 4.2.8): another session, and how
/// it relates to the session that holds the reference.
///
/// # Examples
///
/// ```
/// use vcon::write::{SessionIndex, SessionReference, SessionRelation};
///
/// let side = SessionReference::new(SessionIndex::new(1), SessionRelation::Breakout)
///     .description("The two agents confer");
/// assert_ne!(side, SessionReference::new(SessionIndex::new(1), SessionRelation::Breakout), "described");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct SessionReference {
    session: SessionIndex,
    kind: Token<SessionRelation>,
    description: Option<String>,
    members: Members,
}

text_setters!(SessionReference, "vcon::write::SessionReference::new(vcon::write::SessionIndex::new(1), vcon::write::SessionRelation::Child)" {
    /// Sets `description`, free text about the relationship.
    description => description,
});

impl SessionReference {
    /// A reference to `session`, which relates to the session that holds
    /// the reference as `relation` says.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{SessionIndex, SessionReference, SessionRelation};
    ///
    /// let child = SessionReference::new(SessionIndex::new(1), SessionRelation::Child);
    /// assert_ne!(child, SessionReference::new(SessionIndex::new(1), SessionRelation::Peer), "another relation");
    /// ```
    #[must_use]
    pub fn new(session: SessionIndex, relation: SessionRelation) -> SessionReference {
        SessionReference {
            session,
            kind: Token::Core(relation),
            description: None,
            members: Members::default(),
        }
    }

    /// A reference to `session` with the relation `relation` that the
    /// extension `extension` defines.
    ///
    /// # Errors
    ///
    /// [`WriteError::NoExtensionName`] if `extension` is empty;
    /// [`WriteError::CoreValue`] if `relation` is empty or a relation the
    /// draft defines.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{SessionIndex, SessionReference};
    ///
    /// let first = SessionIndex::new(0);
    /// assert!(SessionReference::extension("example", "example-replay", first).is_ok(), "an extension's relation");
    /// assert!(SessionReference::extension("example", "child", first).is_err(), "the draft's own relation");
    /// ```
    pub fn extension(
        extension: &str,
        relation: &str,
        session: SessionIndex,
    ) -> Result<SessionReference, WriteError> {
        Ok(SessionReference {
            session,
            kind: Token::extension(extension, relation, SessionRelation::from_token)?,
            description: None,
            members: Members::default(),
        })
    }

    /// Sets a member that the extension `extension` defines; setting a
    /// name again replaces its value and keeps its place. The vCon that
    /// holds the reference lists `extension` in `extensions`.
    ///
    /// # Errors
    ///
    /// [`WriteError::CoreMember`] if `name` is a member core-05 defines for
    /// a Session_Reference Object, or `vcon`, `must_support` or
    /// `appended`; [`WriteError::NoExtensionName`] if `extension` is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    /// use vcon::write::{SessionIndex, SessionReference, SessionRelation};
    ///
    /// let child = SessionReference::new(SessionIndex::new(1), SessionRelation::Child);
    /// assert!(child.clone().set_member("example", "example_reason", json!("escalation")).is_ok(), "free");
    /// assert!(child.set_member("example", "session", json!(0)).is_err(), "a core member");
    /// ```
    pub fn set_member(
        mut self,
        extension: &str,
        name: &str,
        value: Value,
    ) -> Result<SessionReference, WriteError> {
        self.members
            .set(SESSION_REFERENCE_MEMBERS, extension, name, value)?;
        Ok(self)
    }
}

/// A Session Object (core-05 4.2): the dialog and the parties of one
/// conversation, call, sub-conversation or call segment. Its `parties`
/// are the receivers of its dialog; the contributors are in each
/// dialog's own `parties`. A vCon with a dialog or an event has at least
/// one session (4.1.10), which is checked when the vCon is written.
///
/// # Examples
///
/// ```
/// use vcon::write::{DialogIndex, PartyIndex, Session};
///
/// let call = Session::new()
///     .start("2022-06-21T17:53:26Z".parse().expect("RFC 3339"))
///     .parties(vec![PartyIndex::new(0), PartyIndex::new(1)])
///     .dialog(vec![DialogIndex::new(0)]);
/// assert_ne!(call, Session::new(), "a session with its parties and dialog");
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Session {
    start: Option<Date>,
    duration: Option<Duration>,
    parties: Option<Vec<PartyIndex>>,
    originator: Option<PartyIndex>,
    session_id: Option<SessionId>,
    sessions: Option<Vec<SessionReference>>,
    dialog: Option<Vec<DialogIndex>>,
    members: Members,
}

setters!(Session {
    /// Sets `start`, when the session started.
    start(Date) => start, "vcon::write::Session::new()",
        "\"2022-06-21T17:53:26Z\".parse().expect(\"RFC 3339\")";
    /// Sets `duration`, in seconds.
    duration(Duration) => duration, "vcon::write::Session::new()",
        "vcon::write::Duration::try_from_secs(60).expect(\"seconds\")";
    /// Sets `parties`: the parties that received, or may have received,
    /// any of the session's dialog. The first is taken for the originator
    /// unless `originator` is set.
    parties(Vec<PartyIndex>) => parties, "vcon::write::Session::new()",
        "vec![vcon::write::PartyIndex::new(0)]";
    /// Sets `originator`, for a session whose first party is not the one
    /// that originated it.
    originator(PartyIndex) => originator, "vcon::write::Session::new()",
        "vcon::write::PartyIndex::new(1)";
    /// Sets `session_id`, a session id that applies to all of the
    /// session's dialog.
    session_id(SessionId) => session_id, "vcon::write::Session::new()",
        "vcon::write::SessionId::new(\"local-id\", \"remote-id\")";
    /// Sets `sessions`, the other sessions this one relates to.
    sessions(Vec<SessionReference>) => sessions, "vcon::write::Session::new()",
        "vec![vcon::write::SessionReference::new(vcon::write::SessionIndex::new(1), vcon::write::SessionRelation::Child)]";
    /// Sets `dialog`, the dialog that is part of the session.
    dialog(Vec<DialogIndex>) => dialog, "vcon::write::Session::new()",
        "vec![vcon::write::DialogIndex::new(0)]";
});

impl Session {
    /// A Session Object with no members, written as `{}`.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(vcon::write::Session::new(), vcon::write::Session::default(), "no members");
    /// ```
    #[must_use]
    pub fn new() -> Session {
        Session::default()
    }

    /// Sets a member that the extension `extension` defines; setting a
    /// name again replaces its value and keeps its place. The vCon that
    /// holds the session lists `extension` in `extensions`.
    ///
    /// # Errors
    ///
    /// [`WriteError::CoreMember`] if `name` is a member core-05 defines for
    /// a Session Object, or `vcon`, `must_support` or `appended`;
    /// [`WriteError::NoExtensionName`] if `extension` is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    /// use vcon::write::Session;
    ///
    /// assert!(Session::new().set_member("example", "example_room", json!("blue")).is_ok(), "free");
    /// assert!(Session::new().set_member("example", "dialog", json!([0])).is_err(), "a core member");
    /// ```
    pub fn set_member(
        mut self,
        extension: &str,
        name: &str,
        value: Value,
    ) -> Result<Session, WriteError> {
        self.members.set(SESSION_MEMBERS, extension, name, value)?;
        Ok(self)
    }
}

/// A Dialog Object (core-05 4.5). What Table 5 marks M or X for its type
/// is checked when the vCon is written, and so is what it marks SN: the
/// writer does not write a `disposition` outside an incomplete dialog.
///
/// # Examples
///
/// ```
/// use vcon::write::{Body, Content, Dialog, Parties, PartyIndex};
///
/// let text = Dialog::text(Content::Inline(Body::Text("Hi".to_owned())))
///     .mediatype("text/plain")
///     .parties(Parties::One(PartyIndex::new(0)));
/// assert_ne!(text, Dialog::empty(), "a text dialog");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    /// `None` in the empty Dialog Object, which has no member at all.
    kind: Option<Token<DialogType>>,
    start: Option<Date>,
    duration: Option<Duration>,
    parties: Option<Parties>,
    mediatype: Option<String>,
    filename: Option<String>,
    content: Content,
    disposition: Option<Disposition>,
    session_id: Option<SessionIds>,
    application: Option<String>,
    message_id: Option<String>,
    redacted_segments: Vec<RedactedSegment>,
    members: Members,
}

text_setters!(Dialog, "vcon::write::Dialog::empty()" {
    /// Sets `mediatype`.
    mediatype => mediatype,
    /// Sets `filename`.
    filename => filename,
    /// Sets `application`.
    application => application,
    /// Sets `message_id`.
    message_id => message_id,
});

setters!(Dialog {
    /// Sets `start`.
    start(Date) => start, "vcon::write::Dialog::empty()",
        "\"2022-06-21T17:53:26Z\".parse().expect(\"RFC 3339\")";
    /// Sets `duration`.
    duration(Duration) => duration, "vcon::write::Dialog::empty()",
        "vcon::write::Duration::try_from_secs(60).expect(\"seconds\")";
    /// Sets `parties`, the parties that contributed to the dialog.
    parties(Parties) => parties, "vcon::write::Dialog::empty()",
        "vcon::write::Parties::One(vcon::write::PartyIndex::new(0))";
    /// Sets `disposition`.
    disposition(Disposition) => disposition, "vcon::write::Dialog::empty()",
        "vcon::write::Disposition::Busy";
    /// Sets `session_id`.
    session_id(SessionIds) => session_id, "vcon::write::Dialog::empty()",
        "vcon::write::SessionIds::One(vcon::write::SessionId::none())";
});

impl Dialog {
    /// A dialog whose `type` is `kind`, or absent, with no other member.
    fn bare(kind: Option<Token<DialogType>>) -> Dialog {
        Dialog {
            kind,
            start: None,
            duration: None,
            parties: None,
            mediatype: None,
            filename: None,
            content: Content::Absent,
            disposition: None,
            session_id: None,
            application: None,
            message_id: None,
            redacted_segments: Vec::new(),
            members: Members::default(),
        }
    }

    /// The empty Dialog Object, written as `{}` (core-05 4.5.1): it has no
    /// meaning and holds a position in `dialog`, so that no index moves.
    /// It stands for a dialog to be filled in later, or for one that was
    /// removed. A member set on it makes the vCon unwritable, since every
    /// other Dialog Object has a `type`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Dialog, DialogType};
    ///
    /// assert_ne!(Dialog::empty(), Dialog::new(DialogType::Recording), "no type at all");
    /// ```
    #[must_use]
    pub fn empty() -> Dialog {
        Dialog::bare(None)
    }

    /// A Dialog Object of type `kind` with no other member. Of type
    /// recording it is the placeholder of core-05 4.5 for a call that was
    /// set up and of which nothing else is known.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Dialog, DialogType};
    ///
    /// assert_ne!(Dialog::new(DialogType::Recording), Dialog::new(DialogType::Text), "another type");
    /// ```
    #[must_use]
    pub fn new(kind: DialogType) -> Dialog {
        Dialog::bare(Some(Token::Core(kind)))
    }

    /// A recording with its content.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Content, ContentHash, Dialog};
    ///
    /// let hash = ContentHash::try_new("sha512", &[1, 2, 3]).expect("a hash");
    /// let call = Dialog::recording(Content::External {
    ///     url: "https://example.com/call.mp3".to_owned(),
    ///     hashes: vec![hash],
    /// });
    /// assert_ne!(call, Dialog::empty(), "a recording");
    /// ```
    #[must_use]
    pub fn recording(content: Content) -> Dialog {
        Dialog::new(DialogType::Recording).content(content)
    }

    /// A text dialog with its content: a single message from one party.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Body, Content, Dialog};
    ///
    /// let text = Dialog::text(Content::Inline(Body::Text("Hi".to_owned())));
    /// assert_ne!(text, Dialog::empty(), "a text dialog");
    /// ```
    #[must_use]
    pub fn text(content: Content) -> Dialog {
        Dialog::new(DialogType::Text).content(content)
    }

    /// A call or conversation that failed, and why. With
    /// [`Disposition::Failed`] it is the placeholder of core-05 4.5 for a
    /// call that was not set up and of which nothing else is known.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Dialog, Disposition};
    ///
    /// let busy = Dialog::incomplete(Disposition::Busy);
    /// assert_ne!(busy, Dialog::incomplete(Disposition::NoAnswer), "a different reason");
    /// ```
    #[must_use]
    pub fn incomplete(disposition: Disposition) -> Dialog {
        Dialog::new(DialogType::Incomplete).disposition(disposition)
    }

    /// A dialog of the type `kind` that the extension `extension` defines.
    /// Table 5 says nothing of such a type, so only the rules of every
    /// dialog are checked when the vCon is written.
    ///
    /// # Errors
    ///
    /// [`WriteError::NoExtensionName`] if `extension` is empty;
    /// [`WriteError::CoreValue`] if `kind` is empty or a type the draft
    /// defines.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::Dialog;
    ///
    /// assert!(Dialog::extension("example", "example-whiteboard").is_ok(), "an extension's type");
    /// assert!(Dialog::extension("example", "text").is_err(), "the draft's own type");
    /// ```
    pub fn extension(extension: &str, kind: &str) -> Result<Dialog, WriteError> {
        let kind = Token::extension(extension, kind, DialogType::from_token)?;
        Ok(Dialog::bare(Some(kind)))
    }

    /// Sets the content: `body` and `encoding`, or `url` and
    /// `content_hash`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Body, Content, Dialog, DialogType};
    ///
    /// let text = Dialog::new(DialogType::Text).content(Content::Inline(Body::Text("Hi".to_owned())));
    /// assert_ne!(text, Dialog::new(DialogType::Text), "the content is set");
    /// ```
    #[must_use]
    pub fn content(mut self, content: Content) -> Dialog {
        self.content = content;
        self
    }

    /// Sets `redacted_segments` (core-05 4.5.12): the parts of a recording
    /// whose sound or picture was rewritten to hide what they held, as a
    /// beep or a blur does. With no segment the member is not written. The
    /// writer writes it in a recording only: Table 5 excludes it from an
    /// incomplete dialog and says a text dialog should not have it.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Dialog, DialogType, RedactedSegment};
    ///
    /// let start = "2022-06-21T17:53:40Z".parse().expect("RFC 3339");
    /// let end = "2022-06-21T17:53:44Z".parse().expect("RFC 3339");
    /// let call = Dialog::new(DialogType::Recording);
    /// let beeped = call.clone().redacted_segments(vec![RedactedSegment::new(start, end)]);
    /// assert_ne!(beeped, call, "the segment is set");
    /// ```
    #[must_use]
    pub fn redacted_segments(mut self, segments: Vec<RedactedSegment>) -> Dialog {
        self.redacted_segments = segments;
        self
    }

    /// Sets a member that the extension `extension` defines; setting a
    /// name again replaces its value and keeps its place. The vCon that
    /// holds the dialog lists `extension` in `extensions`.
    ///
    /// # Errors
    ///
    /// [`WriteError::CoreMember`] if `name` is a member core-05 defines for
    /// a Dialog Object, one that 0.4.0 defined and core-05 removed, or
    /// `vcon`, `must_support` or `appended`;
    /// [`WriteError::NoExtensionName`] if `extension` is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    /// use vcon::write::{Dialog, DialogType};
    ///
    /// let call = Dialog::new(DialogType::Recording);
    /// assert!(call.clone().set_member("example", "example_reason", json!("queue")).is_ok(), "free");
    /// assert!(call.clone().set_member("example", "parties", json!(0)).is_err(), "a core member");
    /// assert!(call.set_member("example", "party_history", json!([])).is_err(), "a member core-05 removed");
    /// ```
    pub fn set_member(
        mut self,
        extension: &str,
        name: &str,
        value: Value,
    ) -> Result<Dialog, WriteError> {
        self.members.set(DIALOG_MEMBERS, extension, name, value)?;
        Ok(self)
    }
}

/// An Attachment Object (core-05 4.6). It relates to a dialog, to one or
/// more sessions, or to both; the constructors take one of the two.
///
/// # Examples
///
/// ```
/// use vcon::write::{Attachment, Body, Content, DialogIndex, PartyIndex};
///
/// let start = "2022-06-21T17:55:00Z".parse().expect("RFC 3339");
/// let notes = Content::Inline(Body::Text("notes".to_owned()));
/// let a = Attachment::new(start, PartyIndex::new(0), DialogIndex::new(0), notes)
///     .mediatype("text/plain");
/// assert_eq!(a.clone(), a, "an attachment");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    purpose: Option<String>,
    start: Date,
    party: PartyIndex,
    dialog: Option<DialogIndex>,
    session: Option<OneOrMany<SessionIndex>>,
    mediatype: Option<String>,
    filename: Option<String>,
    content: Content,
    members: Members,
}

text_setters!(Attachment, "vcon::write::Attachment::new(\"2022-06-21T17:55:00Z\".parse().expect(\"RFC 3339\"), vcon::write::PartyIndex::new(0), vcon::write::DialogIndex::new(0), vcon::write::Content::Absent)" {
    /// Sets `purpose`.
    purpose => purpose,
    /// Sets `mediatype`.
    mediatype => mediatype,
    /// Sets `filename`.
    filename => filename,
});

impl Attachment {
    /// An attachment sent at `start` by `party`, with no dialog and no
    /// session yet.
    fn sent(start: Date, party: PartyIndex, content: Content) -> Attachment {
        Attachment {
            purpose: None,
            start,
            party,
            dialog: None,
            session: None,
            mediatype: None,
            filename: None,
            content,
            members: Members::default(),
        }
    }

    /// An attachment sent at `start` by `party`, part of `dialog`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Attachment, Content, ContentHash, DialogIndex, PartyIndex};
    ///
    /// let start = "2022-06-21T17:55:00Z".parse().expect("RFC 3339");
    /// let hash = ContentHash::try_new("sha512", &[1, 2, 3]).expect("a hash");
    /// let file = Content::External { url: "https://example.com/a.pdf".to_owned(), hashes: vec![hash] };
    /// let a = Attachment::new(start, PartyIndex::new(1), DialogIndex::new(0), file);
    /// assert_eq!(a.clone(), a, "an attachment");
    /// ```
    #[must_use]
    pub fn new(
        start: Date,
        party: PartyIndex,
        dialog: DialogIndex,
        content: Content,
    ) -> Attachment {
        Attachment::sent(start, party, content).dialog(dialog)
    }

    /// An attachment sent at `start` by `party`, which relates to
    /// `sessions` as a whole and to no one dialog. One session is written
    /// as an index, several as an array; with none the vCon is not
    /// written, since core-05 4.6.4 requires a dialog or a session.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Attachment, Content, DialogIndex, PartyIndex, SessionIndex};
    ///
    /// let start: vcon::write::Date = "2022-06-21T17:55:00Z".parse().expect("RFC 3339");
    /// let of_call = Attachment::of_sessions(start.clone(), PartyIndex::new(1), vec![SessionIndex::new(0)], Content::Absent);
    /// let of_dialog = Attachment::new(start, PartyIndex::new(1), DialogIndex::new(0), Content::Absent);
    /// assert_ne!(of_call, of_dialog, "of a session, not of a dialog");
    /// ```
    #[must_use]
    pub fn of_sessions(
        start: Date,
        party: PartyIndex,
        sessions: Vec<SessionIndex>,
        content: Content,
    ) -> Attachment {
        Attachment::sent(start, party, content).sessions(sessions)
    }

    /// Sets `dialog`, the dialog the attachment is part of.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Attachment, Content, DialogIndex, PartyIndex, SessionIndex};
    ///
    /// let start = "2022-06-21T17:55:00Z".parse().expect("RFC 3339");
    /// let a = Attachment::of_sessions(start, PartyIndex::new(0), vec![SessionIndex::new(0)], Content::Absent);
    /// assert_ne!(a.clone().dialog(DialogIndex::new(0)), a, "the dialog is set");
    /// ```
    #[must_use]
    pub fn dialog(mut self, dialog: DialogIndex) -> Attachment {
        self.dialog = Some(dialog);
        self
    }

    /// Sets `session` to the sessions the attachment relates to: one is
    /// written as an index, several as an array.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Attachment, Content, DialogIndex, PartyIndex, SessionIndex};
    ///
    /// let start = "2022-06-21T17:55:00Z".parse().expect("RFC 3339");
    /// let a = Attachment::new(start, PartyIndex::new(0), DialogIndex::new(0), Content::Absent);
    /// assert_ne!(a.clone().sessions(vec![SessionIndex::new(0)]), a, "the session is set");
    /// ```
    #[must_use]
    pub fn sessions(mut self, sessions: Vec<SessionIndex>) -> Attachment {
        self.session = Some(OneOrMany::from(sessions));
        self
    }

    /// Sets a member that the extension `extension` defines; setting a
    /// name again replaces its value and keeps its place. The vCon that
    /// holds the attachment lists `extension` in `extensions`.
    ///
    /// # Errors
    ///
    /// [`WriteError::CoreMember`] if `name` is a member core-05 defines for
    /// an Attachment Object, or `vcon`, `must_support` or `appended`;
    /// [`WriteError::NoExtensionName`] if `extension` is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    /// use vcon::write::{Attachment, Content, DialogIndex, PartyIndex};
    ///
    /// let start = "2022-06-21T17:55:00Z".parse().expect("RFC 3339");
    /// let a = Attachment::new(start, PartyIndex::new(0), DialogIndex::new(0), Content::Absent);
    /// assert!(a.clone().set_member("example", "example_pages", json!(3)).is_ok(), "free");
    /// assert!(a.set_member("example", "party", json!(0)).is_err(), "a core member");
    /// ```
    pub fn set_member(
        mut self,
        extension: &str,
        name: &str,
        value: Value,
    ) -> Result<Attachment, WriteError> {
        self.members
            .set(ATTACHMENT_MEMBERS, extension, name, value)?;
        Ok(self)
    }
}

/// An Analysis Object (core-05 4.7). What it was made from is named by
/// its `dialog`, `sessions`, `attachment` and `analysis`; an analysis
/// that names itself in `analysis` is refused when the vCon is written.
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use vcon::write::{Analysis, Body, Content, DialogIndex};
///
/// let summary = Analysis::new("summary", "Example", Content::Inline(Body::Json(json!({"text": "ok"}))))
///     .dialog(DialogIndex::new(0));
/// assert_eq!(summary.clone(), summary, "an analysis");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    kind: String,
    dialog: Option<OneOrMany<DialogIndex>>,
    sessions: Option<OneOrMany<SessionIndex>>,
    attachment: Option<OneOrMany<AttachmentIndex>>,
    analysis: Option<OneOrMany<AnalysisIndex>>,
    mediatype: Option<String>,
    filename: Option<String>,
    vendor: String,
    product: Option<String>,
    schema: Option<String>,
    content: Content,
    members: Members,
}

text_setters!(Analysis, "vcon::write::Analysis::new(\"summary\", \"Example\", vcon::write::Content::Absent)" {
    /// Sets `mediatype`.
    mediatype => mediatype,
    /// Sets `filename`.
    filename => filename,
    /// Sets `product`.
    product => product,
    /// Sets `schema`.
    schema => schema,
});

impl Analysis {
    /// An analysis of type `kind` (such as `transcript`) made by `vendor`;
    /// core-05 requires both.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    /// use vcon::write::{Analysis, Body, Content};
    ///
    /// let a = Analysis::new("sentiment", "Example", Content::Inline(Body::Json(json!(0.5))));
    /// assert_eq!(a.clone(), a, "an analysis");
    /// ```
    #[must_use]
    pub fn new(kind: impl Into<String>, vendor: impl Into<String>, content: Content) -> Analysis {
        Analysis {
            kind: kind.into(),
            dialog: None,
            sessions: None,
            attachment: None,
            analysis: None,
            mediatype: None,
            filename: None,
            vendor: vendor.into(),
            product: None,
            schema: None,
            content,
            members: Members::default(),
        }
    }

    /// Sets `dialog` to one index.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Analysis, Content, DialogIndex};
    ///
    /// let a = Analysis::new("summary", "Example", Content::Absent);
    /// assert_ne!(a.clone().dialog(DialogIndex::new(0)), a, "the dialog is set");
    /// ```
    #[must_use]
    pub fn dialog(mut self, dialog: DialogIndex) -> Analysis {
        self.dialog = Some(OneOrMany::One(dialog));
        self
    }

    /// Sets `dialog` to an array of indices.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Analysis, Content, DialogIndex};
    ///
    /// let a = Analysis::new("summary", "Example", Content::Absent);
    /// let two = a.clone().dialogs(vec![DialogIndex::new(0), DialogIndex::new(1)]);
    /// assert_ne!(two, a, "the dialogs are set");
    /// ```
    #[must_use]
    pub fn dialogs(mut self, dialogs: Vec<DialogIndex>) -> Analysis {
        self.dialog = Some(OneOrMany::Many(dialogs));
        self
    }

    /// Sets `attachment` to one index.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Analysis, AttachmentIndex, Content};
    ///
    /// let a = Analysis::new("summary", "Example", Content::Absent);
    /// assert_ne!(a.clone().attachment(AttachmentIndex::new(0)), a, "the attachment is set");
    /// ```
    #[must_use]
    pub fn attachment(mut self, attachment: AttachmentIndex) -> Analysis {
        self.attachment = Some(OneOrMany::One(attachment));
        self
    }

    /// Sets `attachment` to an array of indices.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Analysis, AttachmentIndex, Content};
    ///
    /// let a = Analysis::new("summary", "Example", Content::Absent);
    /// assert_ne!(a.clone().attachments(vec![AttachmentIndex::new(0)]), a, "the attachments are set");
    /// ```
    #[must_use]
    pub fn attachments(mut self, attachments: Vec<AttachmentIndex>) -> Analysis {
        self.attachment = Some(OneOrMany::Many(attachments));
        self
    }

    /// Sets `sessions` to the sessions the analysis was made from, as a
    /// whole: one is written as an index, several as an array.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Analysis, Content, SessionIndex};
    ///
    /// let a = Analysis::new("summary", "Example", Content::Absent);
    /// assert_ne!(a.clone().sessions(vec![SessionIndex::new(0)]), a, "the session is set");
    /// ```
    #[must_use]
    pub fn sessions(mut self, sessions: Vec<SessionIndex>) -> Analysis {
        self.sessions = Some(OneOrMany::from(sessions));
        self
    }

    /// Sets `analysis` to the other analyses this one was derived from:
    /// one is written as an index, several as an array.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Analysis, AnalysisIndex, Content};
    ///
    /// let a = Analysis::new("summary", "Example", Content::Absent);
    /// assert_ne!(a.clone().analyses(vec![AnalysisIndex::new(0)]), a, "the transcript it summarizes");
    /// ```
    #[must_use]
    pub fn analyses(mut self, analyses: Vec<AnalysisIndex>) -> Analysis {
        self.analysis = Some(OneOrMany::from(analyses));
        self
    }

    /// Sets a member that the extension `extension` defines; setting a
    /// name again replaces its value and keeps its place. The vCon that
    /// holds the analysis lists `extension` in `extensions`.
    ///
    /// # Errors
    ///
    /// [`WriteError::CoreMember`] if `name` is a member core-05 defines for
    /// an Analysis Object, or `vcon`, `must_support` or `appended`;
    /// [`WriteError::NoExtensionName`] if `extension` is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    /// use vcon::write::{Analysis, Content};
    ///
    /// let a = Analysis::new("summary", "Example", Content::Absent);
    /// assert!(a.clone().set_member("example", "example_model", json!("m1")).is_ok(), "free");
    /// assert!(a.set_member("example", "vendor", json!("x")).is_err(), "a core member");
    /// ```
    pub fn set_member(
        mut self,
        extension: &str,
        name: &str,
        value: Value,
    ) -> Result<Analysis, WriteError> {
        self.members.set(ANALYSIS_MEMBERS, extension, name, value)?;
        Ok(self)
    }
}

/// The type of information a redaction removed (core-05 4.8.2): the
/// `type` of the Redacted_from Object and of a Redacted_string Object.
///
/// # Examples
///
/// ```
/// use vcon::write::RedactionType;
///
/// assert_eq!(RedactionType::ContactInfo.as_str(), "CONTACT_INFO", "as the draft spells it");
/// assert_eq!(RedactionType::from_token("CONTACT_INFO"), Some(RedactionType::ContactInfo), "read back");
/// let other = RedactionType::Other("PII Redaction".to_owned());
/// assert_eq!(other.to_string(), "PII Redaction", "another value, as given");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RedactionType {
    /// `GOVT_ID_NUM`: a government issued identifier.
    GovtIdNum,
    /// `FIN_ID_NUM`: a financial institution identifier.
    FinIdNum,
    /// `MED_ID_NUM`: a medical identifier.
    MedIdNum,
    /// `BIOMETRIC`: biometric data.
    Biometric,
    /// `AUTH_DATA`: what a user authenticates with.
    AuthData,
    /// `CONTACT_INFO`: a name, an address, a phone number.
    ContactInfo,
    /// `LOC_INFO`: location data and network addresses.
    LocInfo,
    /// `EMPL_INFO`: work information.
    EmplInfo,
    /// `BELIEF_INFO`: religious, political or sexual orientation.
    BeliefInfo,
    /// `UNSPECIFIED`: not known or not specified.
    Unspecified,
    /// Another value, written as given. A reader that does not know it
    /// treats it as `UNSPECIFIED`.
    Other(String),
}

/// The values of [`RedactionType`] the draft defines, each with its token.
const REDACTION_TYPES: [(RedactionType, &str); 10] = [
    (RedactionType::GovtIdNum, "GOVT_ID_NUM"),
    (RedactionType::FinIdNum, "FIN_ID_NUM"),
    (RedactionType::MedIdNum, "MED_ID_NUM"),
    (RedactionType::Biometric, "BIOMETRIC"),
    (RedactionType::AuthData, "AUTH_DATA"),
    (RedactionType::ContactInfo, "CONTACT_INFO"),
    (RedactionType::LocInfo, "LOC_INFO"),
    (RedactionType::EmplInfo, "EMPL_INFO"),
    (RedactionType::BeliefInfo, "BELIEF_INFO"),
    (RedactionType::Unspecified, "UNSPECIFIED"),
];

impl RedactionType {
    /// The value written.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(vcon::write::RedactionType::FinIdNum.as_str(), "FIN_ID_NUM", "the value written");
    /// ```
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            RedactionType::Other(text) => text,
            known => REDACTION_TYPES
                .iter()
                .find(|(kind, _)| kind == known)
                .map_or("UNSPECIFIED", |(_, token)| token),
        }
    }

    /// The value the token `token` names; `None` for any other text,
    /// which a reader treats as `UNSPECIFIED`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::RedactionType;
    ///
    /// assert_eq!(RedactionType::from_token("LOC_INFO"), Some(RedactionType::LocInfo), "the draft's token");
    /// assert_eq!(RedactionType::from_token("PII Redaction"), None, "not the draft's");
    /// ```
    #[must_use]
    pub fn from_token(token: &str) -> Option<RedactionType> {
        REDACTION_TYPES
            .iter()
            .find(|(_, name)| *name == token)
            .map(|(kind, _)| kind.clone())
    }
}

impl fmt::Display for RedactionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The Redacted_from Object: the type of information redacted and, if
/// any, the less redacted version.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Redacted {
    kind: RedactionType,
    prior: Option<Reference>,
}

/// A vCon in the unsigned form (core-05 section 4), written with
/// `"vcon": "0.5.0"`.
///
/// # Examples
///
/// ```
/// use vcon::write::{Body, Content, Dialog, Parties, Party, Session, Vcon};
///
/// let uuid = vcon::write::uuid_v8(1_655_833_980_000, 0x3e5, "vcon.example.com");
/// let mut v = Vcon::new(uuid, "2022-06-21T13:53:00-04:00".parse().expect("RFC 3339"));
/// let alice = v.add_party(Party::new().name("Alice"));
/// let bob = v.add_party(Party::new().name("Bob"));
/// let hello = v.add_dialog(
///     Dialog::text(Content::Inline(Body::Text("Hi".to_owned())))
///         .mediatype("text/plain")
///         .parties(Parties::One(alice)),
/// );
/// v.add_session(Session::new().parties(vec![alice, bob]).dialog(vec![hello]));
/// let json = v.to_json().expect("a valid vCon");
/// assert!(json.ends_with(br#""analysis":[],"attachments":[]}"#), "the two arrays end it");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Vcon {
    uuid: Uuid,
    extensions: Vec<String>,
    critical: Vec<String>,
    created_at: Date,
    updated_at: Option<Date>,
    subject: Option<String>,
    redacted_from: Option<Redacted>,
    amended_from: Option<Reference>,
    sessions: Vec<Session>,
    parties: Vec<Option<Party>>,
    events: Vec<Event>,
    dialog: Vec<Dialog>,
    analysis: Vec<Option<Analysis>>,
    attachments: Vec<Option<Attachment>>,
    redactions: redaction::Redactions,
    members: Members,
}

impl Vcon {
    /// A vCon with its uuid and creation time and nothing else.
    ///
    /// # Examples
    ///
    /// ```
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// assert_eq!(v.uuid(), uuid, "its uuid");
    /// ```
    #[must_use]
    pub fn new(uuid: Uuid, created_at: Date) -> Vcon {
        Vcon {
            uuid,
            extensions: Vec::new(),
            critical: Vec::new(),
            created_at,
            updated_at: None,
            subject: None,
            redacted_from: None,
            amended_from: None,
            sessions: Vec::new(),
            parties: Vec::new(),
            events: Vec::new(),
            dialog: Vec::new(),
            analysis: Vec::new(),
            attachments: Vec::new(),
            redactions: redaction::Redactions::default(),
            members: Members::default(),
        }
    }

    /// Its uuid.
    ///
    /// # Examples
    ///
    /// ```
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// assert_eq!(v.uuid(), uuid, "the uuid it was made with");
    /// ```
    #[must_use]
    pub fn uuid(&self) -> Uuid {
        self.uuid
    }

    /// Sets `subject`.
    ///
    /// # Examples
    ///
    /// ```
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_subject("Billing question");
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""subject":"Billing question""#), "the subject is written");
    /// ```
    pub fn set_subject(&mut self, subject: impl Into<String>) {
        self.subject = Some(subject.into());
    }

    /// Sets `updated_at`.
    ///
    /// # Examples
    ///
    /// ```
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_updated_at("2026-10-27T01:00:00Z".parse().expect("RFC 3339"));
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""updated_at":"2026-10-27T01:00:00Z""#), "updated_at is written");
    /// ```
    pub fn set_updated_at(&mut self, updated_at: Date) {
        self.updated_at = Some(updated_at);
    }

    /// Lists `name` in `extensions`, once. An extension whose member or
    /// type an object of the vCon uses is listed without this call.
    ///
    /// # Examples
    ///
    /// ```
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.use_extension("example_ext");
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""extensions":["example_ext"]"#), "listed in extensions");
    /// ```
    pub fn use_extension(&mut self, name: &str) {
        if !self.extensions.iter().any(|e| e == name) {
            self.extensions.push(name.to_owned());
        }
    }

    /// Lists `name` in `extensions` and in `critical`, once each: a reader
    /// that does not support the extension must not process the vCon
    /// (core-05 4.1.4). Every name in `critical` is in `extensions` too,
    /// as 4.1.3 requires.
    ///
    /// # Examples
    ///
    /// ```
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.use_critical_extension("example_ext");
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""critical":["example_ext"]"#), "listed in critical");
    /// ```
    pub fn use_critical_extension(&mut self, name: &str) {
        self.use_extension(name);
        if !self.critical.iter().any(|e| e == name) {
            self.critical.push(name.to_owned());
        }
    }

    /// Sets a top-level member that the extension `extension` defines;
    /// setting a name again replaces its value and keeps its place. The
    /// vCon lists `extension` in `extensions`.
    ///
    /// # Errors
    ///
    /// [`WriteError::CoreMember`] if `name` is a top-level member core-05
    /// defines; `redacted` or `amended`, the links of 0.4.0; `vcon`,
    /// `must_support` or `appended`; or `payload`, `signatures`,
    /// `ciphertext` or `recipients`, which would make
    /// [`crate::read::inspect`] find another form.
    /// [`WriteError::NoExtensionName`] if `extension` is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// assert!(v.set_member("example", "example_queue", json!("billing")).is_ok(), "free");
    /// assert!(v.set_member("example", "payload", json!("x")).is_err(), "would change the form");
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""extensions":["example"]"#), "the extension is listed");
    /// ```
    pub fn set_member(
        &mut self,
        extension: &str,
        name: &str,
        value: Value,
    ) -> Result<(), WriteError> {
        self.members.set(TOP_MEMBERS, extension, name, value)
    }

    /// Sets `amended_from`: this vCon amends the one `prior` names.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Reference, Vcon};
    ///
    /// let prior = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let uuid = vcon::write::uuid_v8(1, 0, "vcon.example.com");
    /// let mut v = Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_amended_from(Reference::by_uuid(prior));
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""amended_from":{"uuid":"#), "the link is written");
    /// ```
    pub fn set_amended_from(&mut self, prior: Reference) {
        self.amended_from = Some(prior);
    }

    /// Sets `redacted_from`: this vCon is the one `prior` names with
    /// information of type `kind` redacted.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{RedactionType, Reference, Vcon};
    ///
    /// let prior = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let uuid = vcon::write::uuid_v8(1, 0, "vcon.example.com");
    /// let mut v = Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_redacted_from(RedactionType::ContactInfo, Reference::by_uuid(prior));
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""type":"CONTACT_INFO""#), "the redaction is written");
    /// ```
    pub fn set_redacted_from(&mut self, kind: RedactionType, prior: Reference) {
        self.redacted_from = Some(Redacted {
            kind,
            prior: Some(prior),
        });
    }

    /// Sets `redacted_from` with only its type: the less redacted version
    /// is not available or does not exist (core-05 4.1.8, the
    /// Redacted_from Object).
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::RedactionType;
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// v.set_redacted_from_without_prior(RedactionType::ContactInfo);
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""redacted_from":{"type":"CONTACT_INFO"}"#), "only its type");
    /// ```
    pub fn set_redacted_from_without_prior(&mut self, kind: RedactionType) {
        self.redacted_from = Some(Redacted { kind, prior: None });
    }

    /// Adds a session; other objects refer to it by the index returned. A
    /// vCon with a dialog or an event needs at least one (core-05 4.1.10).
    ///
    /// # Examples
    ///
    /// ```
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let first = v.add_session(vcon::write::Session::new());
    /// assert_eq!(first.get(), 0, "the first session");
    /// ```
    pub fn add_session(&mut self, session: Session) -> SessionIndex {
        self.sessions.push(session);
        SessionIndex(self.sessions.len() - 1)
    }

    /// Puts `session` in place of session `i`, as when a dialog is added
    /// to the session it is part of.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no session `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{DialogIndex, Session, SessionIndex};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let call = v.add_session(Session::new());
    /// v.replace_session(call, Session::new().dialog(vec![DialogIndex::new(0)])).expect("session 0 exists");
    /// assert!(v.replace_session(SessionIndex::new(5), Session::new()).is_err(), "no session 5");
    /// ```
    pub fn replace_session(&mut self, i: SessionIndex, session: Session) -> Result<(), WriteError> {
        *slot(&mut self.sessions, i.0, "sessions")? = session;
        Ok(())
    }

    /// Adds an event. Events may be added in any order: their `time` says
    /// in which they occurred (core-05 4.1.12).
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, PartyEvent, PartyIndex, SessionIndex};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let time = "2026-10-27T00:00:00Z".parse().expect("RFC 3339");
    /// let first = v.add_event(Event::party(PartyEvent::Join, time, vec![SessionIndex::new(0)], PartyIndex::new(0)));
    /// assert_eq!(first.get(), 0, "the first event");
    /// ```
    pub fn add_event(&mut self, event: Event) -> EventIndex {
        self.events.push(event);
        EventIndex(self.events.len() - 1)
    }

    /// Puts `event` in place of event `i`.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no event `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, EventIndex, PartyEvent, PartyIndex, SessionIndex};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let time: vcon::write::Date = "2026-10-27T00:00:00Z".parse().expect("RFC 3339");
    /// let make = |kind| Event::party(kind, time.clone(), vec![SessionIndex::new(0)], PartyIndex::new(0));
    /// let first = v.add_event(make(PartyEvent::Hold));
    /// v.replace_event(first, make(PartyEvent::Mute)).expect("event 0 exists");
    /// assert!(v.replace_event(EventIndex::new(5), make(PartyEvent::Mute)).is_err(), "no event 5");
    /// ```
    pub fn replace_event(&mut self, i: EventIndex, event: Event) -> Result<(), WriteError> {
        *slot(&mut self.events, i.0, "events")? = event;
        Ok(())
    }

    /// Removes event `i`, as a redaction does. Nothing in a vCon refers to
    /// an event, so nothing is left in its place: the events after it move
    /// down by one, and so do their indices.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no event `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Event, EventIndex, PartyEvent, PartyIndex, SessionIndex};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let time = "2026-10-27T00:00:00Z".parse().expect("RFC 3339");
    /// let first = v.add_event(Event::party(PartyEvent::Join, time, vec![SessionIndex::new(0)], PartyIndex::new(0)));
    /// v.remove_event(first).expect("event 0 exists");
    /// assert!(v.remove_event(EventIndex::new(0)).is_err(), "no event is left");
    /// ```
    pub fn remove_event(&mut self, i: EventIndex) -> Result<(), WriteError> {
        slot(&mut self.events, i.0, "events")?;
        self.events.remove(i.0);
        Ok(())
    }

    /// Adds a party; other objects refer to it by the index returned.
    ///
    /// # Examples
    ///
    /// ```
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let first = v.add_party(vcon::write::Party::new().name("Alice"));
    /// assert_eq!(first.get(), 0, "the first party");
    /// ```
    pub fn add_party(&mut self, party: Party) -> PartyIndex {
        self.parties.push(Some(party));
        PartyIndex(self.parties.len() - 1)
    }

    /// Adds a dialog; other objects refer to it by the index returned.
    ///
    /// # Examples
    ///
    /// ```
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let first = v.add_dialog(vcon::write::Dialog::empty());
    /// assert_eq!(first.get(), 0, "the first dialog");
    /// ```
    pub fn add_dialog(&mut self, dialog: Dialog) -> DialogIndex {
        self.dialog.push(dialog);
        DialogIndex(self.dialog.len() - 1)
    }

    /// Adds an attachment; other objects refer to it by the index returned.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Attachment, Content, DialogIndex, PartyIndex};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let start = "2026-10-27T00:00:00Z".parse().expect("RFC 3339");
    /// let first = v.add_attachment(Attachment::new(start, PartyIndex::new(0), DialogIndex::new(0), Content::Absent));
    /// assert_eq!(first.get(), 0, "the first attachment");
    /// ```
    pub fn add_attachment(&mut self, attachment: Attachment) -> AttachmentIndex {
        self.attachments.push(Some(attachment));
        AttachmentIndex(self.attachments.len() - 1)
    }

    /// Adds an analysis; [`Vcon::remove_analysis`] and
    /// [`Vcon::replace_analysis`] refer to it by the index returned.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Analysis, Content};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let first = v.add_analysis(Analysis::new("summary", "Example", Content::Absent));
    /// assert_eq!(first.get(), 0, "the first analysis");
    /// ```
    pub fn add_analysis(&mut self, analysis: Analysis) -> AnalysisIndex {
        self.analysis.push(Some(analysis));
        AnalysisIndex(self.analysis.len() - 1)
    }

    /// Puts `party` in place of party `i`, as a redaction does when it
    /// copies a party partly redacted.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no party `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Party, PartyIndex};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let alice = v.add_party(Party::new().tel("+15555550100").name("Alice"));
    /// v.replace_party(alice, Party::new().name("Alice")).expect("party 0 exists");
    /// assert!(v.replace_party(PartyIndex::new(5), Party::new()).is_err(), "no party 5");
    /// ```
    pub fn replace_party(&mut self, i: PartyIndex, party: Party) -> Result<(), WriteError> {
        *slot(&mut self.parties, i.0, "parties")? = Some(party);
        Ok(())
    }

    /// Puts `dialog` in place of dialog `i`.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no dialog `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Dialog, DialogIndex, Disposition};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let call = v.add_dialog(Dialog::incomplete(Disposition::Busy));
    /// v.replace_dialog(call, Dialog::incomplete(Disposition::NoAnswer)).expect("dialog 0 exists");
    /// assert!(v.replace_dialog(DialogIndex::new(5), Dialog::empty()).is_err(), "no dialog 5");
    /// ```
    pub fn replace_dialog(&mut self, i: DialogIndex, dialog: Dialog) -> Result<(), WriteError> {
        *slot(&mut self.dialog, i.0, "dialog")? = dialog;
        Ok(())
    }

    /// Puts `attachment` in place of attachment `i`.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no attachment `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Attachment, AttachmentIndex, Content, DialogIndex, PartyIndex};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let start: vcon::write::Date = "2026-10-27T00:00:00Z".parse().expect("RFC 3339");
    /// let make = || Attachment::new(start.clone(), PartyIndex::new(0), DialogIndex::new(0), Content::Absent);
    /// let first = v.add_attachment(make());
    /// v.replace_attachment(first, make().filename("a.pdf")).expect("attachment 0 exists");
    /// assert!(v.replace_attachment(AttachmentIndex::new(5), make()).is_err(), "no attachment 5");
    /// ```
    pub fn replace_attachment(
        &mut self,
        i: AttachmentIndex,
        attachment: Attachment,
    ) -> Result<(), WriteError> {
        *slot(&mut self.attachments, i.0, "attachments")? = Some(attachment);
        Ok(())
    }

    /// Puts `analysis` in place of analysis `i`.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no analysis `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Analysis, AnalysisIndex, Content};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let first = v.add_analysis(Analysis::new("summary", "Example", Content::Absent));
    /// v.replace_analysis(first, Analysis::new("summary", "Other", Content::Absent)).expect("analysis 0 exists");
    /// let missing = Analysis::new("summary", "Example", Content::Absent);
    /// assert!(v.replace_analysis(AnalysisIndex::new(5), missing).is_err(), "no analysis 5");
    /// ```
    pub fn replace_analysis(
        &mut self,
        i: AnalysisIndex,
        analysis: Analysis,
    ) -> Result<(), WriteError> {
        *slot(&mut self.analysis, i.0, "analysis")? = Some(analysis);
        Ok(())
    }

    /// Removes party `i`, leaving `{}` so no later index moves.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no party `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Party, PartyIndex};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let alice = v.add_party(Party::new().name("Alice"));
    /// v.remove_party(alice).expect("party 0 exists");
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""parties":[{}]"#), "an empty object in its place");
    /// assert!(v.remove_party(PartyIndex::new(5)).is_err(), "no party 5");
    /// ```
    pub fn remove_party(&mut self, i: PartyIndex) -> Result<(), WriteError> {
        *slot(&mut self.parties, i.0, "parties")? = None;
        Ok(())
    }

    /// Removes dialog `i`, leaving the empty Dialog Object `{}` (core-05
    /// 4.5.1 and section 5) so no later index moves.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no dialog `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Dialog, DialogIndex, Disposition, Session};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let call = v.add_dialog(Dialog::incomplete(Disposition::Busy).application("Example"));
    /// v.add_session(Session::new().dialog(vec![call]));
    /// v.remove_dialog(call).expect("dialog 0 exists");
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""dialog":[{}]"#), "an empty Dialog Object in its place");
    /// assert!(v.remove_dialog(DialogIndex::new(5)).is_err(), "no dialog 5");
    /// ```
    pub fn remove_dialog(&mut self, i: DialogIndex) -> Result<(), WriteError> {
        *slot(&mut self.dialog, i.0, "dialog")? = Dialog::empty();
        Ok(())
    }

    /// Removes attachment `i`, leaving `{}`.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no attachment `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Attachment, AttachmentIndex, Content, DialogIndex, PartyIndex};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let start = "2026-10-27T00:00:00Z".parse().expect("RFC 3339");
    /// let first = v.add_attachment(Attachment::new(start, PartyIndex::new(0), DialogIndex::new(0), Content::Absent));
    /// v.remove_attachment(first).expect("attachment 0 exists");
    /// assert!(v.remove_attachment(AttachmentIndex::new(5)).is_err(), "no attachment 5");
    /// ```
    pub fn remove_attachment(&mut self, i: AttachmentIndex) -> Result<(), WriteError> {
        *slot(&mut self.attachments, i.0, "attachments")? = None;
        Ok(())
    }

    /// Removes analysis `i`, leaving `{}`.
    ///
    /// # Errors
    ///
    /// [`WriteError::UnknownIndex`] if there is no analysis `i`.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Analysis, AnalysisIndex, Content};
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let first = v.add_analysis(Analysis::new("summary", "Example", Content::Absent));
    /// v.remove_analysis(first).expect("analysis 0 exists");
    /// let json = String::from_utf8(v.to_json().expect("valid")).expect("UTF-8");
    /// assert!(json.contains(r#""analysis":[{}]"#), "an empty object in its place");
    /// assert!(v.remove_analysis(AnalysisIndex::new(5)).is_err(), "no analysis 5");
    /// ```
    pub fn remove_analysis(&mut self, i: AnalysisIndex) -> Result<(), WriteError> {
        *slot(&mut self.analysis, i.0, "analysis")? = None;
        Ok(())
    }

    /// A new vCon instance version that amends `prior` (core-05 4.1.9): a
    /// deep copy of it under `uuid`, with `amended_from` naming it and no
    /// `redacted_from` link.
    ///
    /// # Errors
    ///
    /// [`WriteError::SameUuid`] if `uuid` is the prior vCon's own.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Reference, Vcon};
    ///
    /// let first = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let prior = Vcon::new(first, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let next = vcon::write::uuid_v8(1, 0, "vcon.example.com");
    /// let amended = Vcon::amend(&prior, next, Reference::by_uuid(first)).expect("a new uuid");
    /// assert_eq!(amended.uuid(), next, "the new uuid");
    /// assert!(Vcon::amend(&prior, first, Reference::by_uuid(first)).is_err(), "the same uuid");
    /// ```
    pub fn amend(prior: &Vcon, uuid: Uuid, prior_ref: Reference) -> Result<Vcon, WriteError> {
        let mut new = prior.copy_as(uuid)?;
        new.amended_from = Some(prior_ref);
        Ok(new)
    }

    /// A new vCon instance version that redacts `prior` (core-05 4.1.8): a
    /// deep copy of it under `uuid`, with `redacted_from` of type `kind`
    /// naming it and no `amended_from` link. The caller then removes or
    /// replaces what is redacted.
    ///
    /// # Errors
    ///
    /// [`WriteError::SameUuid`] if `uuid` is the prior vCon's own.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcon::write::{Party, PartyIndex, RedactionType, Reference, Vcon};
    ///
    /// let first = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let mut prior = Vcon::new(first, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// prior.add_party(Party::new().tel("+15555550100").name("Alice"));
    /// let next = vcon::write::uuid_v8(1, 0, "vcon.example.com");
    /// let mut redacted = Vcon::redact(&prior, next, RedactionType::ContactInfo, Reference::by_uuid(first))
    ///     .expect("a new uuid");
    /// redacted.replace_party(PartyIndex::new(0), Party::new().name("Alice")).expect("party 0");
    /// assert_eq!(redacted.uuid(), next, "the new uuid");
    /// ```
    pub fn redact(
        prior: &Vcon,
        uuid: Uuid,
        kind: RedactionType,
        prior_ref: Reference,
    ) -> Result<Vcon, WriteError> {
        let mut new = prior.copy_as(uuid)?;
        new.redacted_from = Some(Redacted {
            kind,
            prior: Some(prior_ref),
        });
        Ok(new)
    }

    /// The unsigned form: compact JSON, `vcon` with the value `0.5.0`,
    /// then the core members in the draft's order, then extension members
    /// in the order they were set. `parties`, `dialog`, `analysis` and
    /// `attachments` are always written; `sessions` and `events` when they
    /// have an entry. The same model is always written as the same bytes.
    ///
    /// # Errors
    ///
    /// The [`WriteError`] that names the first rule the vCon breaks, with
    /// the JSON path of the object at fault: no session while there is a
    /// dialog or an event, an index to nothing, a member Table 5 forbids
    /// or one it requires, content that cannot be written there, a media
    /// type or a DID that is not one, session ids that do not follow the
    /// shape of the parties, a channel the recording does not have, an
    /// analysis that names itself, a bad reference, both links, a link to
    /// the vCon's own uuid, or output deeper than
    /// [`crate::read::MAX_JSON_DEPTH`].
    ///
    /// # Examples
    ///
    /// ```
    /// let uuid: uuid::Uuid = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46".parse().expect("a uuid");
    /// let v = vcon::write::Vcon::new(uuid, "2022-06-21T13:53:00-04:00".parse().expect("RFC 3339"));
    /// assert_eq!(
    ///     v.to_json().expect("valid"),
    ///     br#"{"vcon":"0.5.0","uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2022-06-21T13:53:00-04:00","parties":[],"dialog":[],"analysis":[],"attachments":[]}"#,
    ///     "the smallest vCon"
    /// );
    /// ```
    pub fn to_json(&self) -> Result<Vec<u8>, WriteError> {
        emit::render(&self.node()?)
    }

    /// The unsigned form, gzipped. The gzip header records no time and no
    /// name, so the same model is always written as the same bytes.
    ///
    /// # Errors
    ///
    /// The errors of [`Vcon::to_json`].
    ///
    /// # Examples
    ///
    /// ```
    /// use std::collections::BTreeSet;
    ///
    /// let uuid = vcon::write::uuid_v8(0, 0, "vcon.example.com");
    /// let v = vcon::write::Vcon::new(uuid, "2026-10-27T00:00:00Z".parse().expect("RFC 3339"));
    /// let gz = v.to_gzip().expect("valid");
    /// let limits = vcon::read::Limits::new(1 << 20);
    /// let found = vcon::read::inspect(&gz, None, &limits, &BTreeSet::new()).expect("a vCon");
    /// assert!(found.gzip, "read back as gzip");
    /// ```
    pub fn to_gzip(&self) -> Result<Vec<u8>, WriteError> {
        Ok(gzip(&self.to_json()?))
    }

    /// A deep copy under a new uuid, with neither link, for amend and
    /// redact.
    fn copy_as(&self, uuid: Uuid) -> Result<Vcon, WriteError> {
        if uuid == self.uuid {
            return Err(WriteError::SameUuid);
        }
        let mut new = self.clone();
        new.uuid = uuid;
        new.amended_from = None;
        new.redacted_from = None;
        Ok(new)
    }

    /// The vCon as JSON, every rule checked.
    fn node(&self) -> Result<Node, WriteError> {
        let counts = Counts {
            sessions: self.sessions.len(),
            parties: self.parties.len(),
            dialog: self.dialog.len(),
            analysis: self.analysis.len(),
            attachments: self.attachments.len(),
        };
        // core-05 4.1.10: a Session Object exists if `events` or `dialog`
        // holds an object, and the empty Dialog Object is one.
        if self.sessions.is_empty() && !(self.dialog.is_empty() && self.events.is_empty()) {
            return Err(WriteError::NoSession);
        }
        if self.redacted_from.is_some() && self.amended_from.is_some() {
            return Err(WriteError::BothLinks);
        }
        let redacted = self.redacted_from.is_some();
        let mut top = Obj::default();
        top.put("vcon", Node::str(VERSION));
        top.put("uuid", Node::str(&self.uuid.hyphenated().to_string()));
        let extensions = self.extensions_used();
        if !extensions.is_empty() {
            top.put("extensions", strings(&extensions));
        }
        if !self.critical.is_empty() {
            top.put("critical", strings(&self.critical));
        }
        top.put("created_at", Node::str(self.created_at.as_str()));
        if let Some(date) = &self.updated_at {
            top.put("updated_at", Node::str(date.as_str()));
        }
        top.put_str("subject", &self.subject);
        if let Some(r) = &self.redacted_from {
            let mut obj = Obj::default();
            if let Some(prior) = &r.prior {
                self.check_reference(prior)?;
                if let Some(uuid) = prior.uuid {
                    obj.put("uuid", Node::str(&uuid.hyphenated().to_string()));
                }
            }
            obj.put("type", Node::str(r.kind.as_str()));
            if let Some(prior) = &r.prior {
                reference_url(prior, &mut obj);
            }
            top.put("redacted_from", obj.done());
        }
        if let Some(prior) = &self.amended_from {
            self.check_reference(prior)?;
            let mut obj = Obj::default();
            if let Some(uuid) = prior.uuid {
                obj.put("uuid", Node::str(&uuid.hyphenated().to_string()));
            }
            reference_url(prior, &mut obj);
            top.put("amended_from", obj.done());
        }
        if !self.sessions.is_empty() {
            let mut sessions = Vec::new();
            for (i, s) in self.sessions.iter().enumerate() {
                sessions.push(s.node(&format!("/sessions/{i}"), &counts)?);
            }
            top.put("sessions", Node::Arr(sessions));
        }
        let mut parties = Vec::new();
        for (i, p) in self.parties.iter().enumerate() {
            parties.push(match p {
                Some(p) => p.node(&format!("/parties/{i}"))?,
                None => Node::Obj(Vec::new()),
            });
        }
        top.put("parties", Node::Arr(parties));
        if !self.events.is_empty() {
            let mut events = Vec::new();
            for (i, e) in self.events.iter().enumerate() {
                events.push(e.node(&format!("/events/{i}"), &counts, &self.dialog)?);
            }
            top.put("events", Node::Arr(events));
        }
        let mut dialog = Vec::new();
        for (i, d) in self.dialog.iter().enumerate() {
            dialog.push(d.node(&format!("/dialog/{i}"), redacted, &counts)?);
        }
        top.put("dialog", Node::Arr(dialog));
        let mut analysis = Vec::new();
        for (i, a) in self.analysis.iter().enumerate() {
            analysis.push(match a {
                Some(a) => a.node(&format!("/analysis/{i}"), i, redacted, &counts)?,
                None => Node::Obj(Vec::new()),
            });
        }
        top.put("analysis", Node::Arr(analysis));
        let mut attachments = Vec::new();
        for (i, a) in self.attachments.iter().enumerate() {
            attachments.push(match a {
                Some(a) => a.node(&format!("/attachments/{i}"), redacted, &counts)?,
                None => Node::Obj(Vec::new()),
            });
        }
        top.put("attachments", Node::Arr(attachments));
        let core = top.count();
        self.members.put_into(&mut top);
        // core-05 4.1.16: after the other members the draft defines, the
        // entry of each reference that a string written above holds.
        if let Some(entries) = self.redactions.node(&top) {
            top.insert(core, "redacted_strings", entries);
        }
        Ok(top.done())
    }

    /// What `extensions` lists (core-05 4.1.3): the names given to
    /// [`Vcon::use_extension`], then the extension of every member and
    /// every type that an object of the vCon takes from one, in the order
    /// the objects are written.
    fn extensions_used(&self) -> Vec<String> {
        let mut used = self.extensions.clone();
        self.members.note(&mut used);
        for session in &self.sessions {
            session.members.note(&mut used);
            for reference in session.sessions.iter().flatten() {
                reference.kind.note(&mut used);
                reference.members.note(&mut used);
            }
        }
        for party in self.parties.iter().flatten() {
            party.members.note(&mut used);
        }
        for event in &self.events {
            event.kind.note(&mut used);
            event.members.note(&mut used);
        }
        for dialog in &self.dialog {
            if let Some(kind) = &dialog.kind {
                kind.note(&mut used);
            }
            dialog.members.note(&mut used);
        }
        for analysis in self.analysis.iter().flatten() {
            analysis.members.note(&mut used);
        }
        for attachment in self.attachments.iter().flatten() {
            attachment.members.note(&mut used);
        }
        used
    }

    /// A reference's url is https and has a hash, and its uuid is not this
    /// vCon's own.
    fn check_reference(&self, r: &Reference) -> Result<(), WriteError> {
        if let Some(url) = &r.url
            && (!is_https(url) || r.hashes.is_empty())
        {
            return Err(WriteError::BadReference);
        }
        if r.uuid == Some(self.uuid) {
            return Err(WriteError::SameUuid);
        }
        Ok(())
    }
}

/// The value of `vcon` that this module writes (core-05 4.1.1).
///
/// # Examples
///
/// ```
/// assert_eq!(vcon::write::VERSION, "0.5.0", "the version of core-05");
/// ```
pub const VERSION: &str = "0.5.0";

/// `bytes` gzipped. flate2's default header records no time and no name.
/// flate2 reports an I/O error from its writer, and a `Vec` never returns
/// one, so neither `expect` can fail.
fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder
        .write_all(bytes)
        .expect("writing to a Vec does not fail");
    encoder.finish().expect("writing to a Vec does not fail")
}

/// The entry at `i` of `list`, or the refusal naming it.
fn slot<'a, T>(list: &'a mut [T], i: usize, name: &str) -> Result<&'a mut T, WriteError> {
    list.get_mut(i).ok_or_else(|| WriteError::UnknownIndex {
        path: format!("/{name}/{i}"),
    })
}

/// How many entries each array has, for checking indices.
struct Counts {
    sessions: usize,
    parties: usize,
    dialog: usize,
    analysis: usize,
    attachments: usize,
}

fn index(i: usize, count: usize, path: String) -> Result<Node, WriteError> {
    if i >= count {
        return Err(WriteError::UnknownIndex { path });
    }
    Ok(Node::Raw(i.to_string()))
}

/// An array of indices, each checked against `count`.
fn indices<T: Copy>(
    list: &[T],
    get: fn(T) -> usize,
    count: usize,
    at: &str,
) -> Result<Node, WriteError> {
    let mut out = Vec::new();
    for (j, i) in list.iter().enumerate() {
        out.push(index(get(*i), count, format!("{at}/{j}"))?);
    }
    Ok(Node::Arr(out))
}

/// One index as a number, any other count of them as an array, each
/// checked against `count`.
fn index_or_indices<T: Copy>(
    list: &[T],
    get: fn(T) -> usize,
    count: usize,
    at: &str,
) -> Result<Node, WriteError> {
    match list {
        [one] => index(get(*one), count, at.to_owned()),
        many => indices(many, get, count, at),
    }
}

fn strings(list: &[String]) -> Node {
    Node::Arr(list.iter().map(|s| Node::str(s)).collect())
}

/// One hash is written as a string, several as an array (core-05 2.4.2).
fn hashes(list: &[ContentHash]) -> Node {
    match list {
        [one] => Node::str(one.as_str()),
        many => Node::Arr(many.iter().map(|h| Node::str(h.as_str())).collect()),
    }
}

fn reference_url(r: &Reference, obj: &mut Obj) {
    if let Some(url) = &r.url {
        obj.put("url", Node::str(url));
        obj.put("content_hash", hashes(&r.hashes));
    }
}

/// An https URL with a host (core-05 2.4.1); the scheme in any case.
pub(crate) fn is_https(url: &str) -> bool {
    let Some(scheme) = url.get(..8) else {
        return false;
    };
    let host = url[8..].split(['/', '?', '#']).next().unwrap_or("");
    scheme.eq_ignore_ascii_case("https://") && !host.is_empty()
}

/// A Mediatype (core-05 2.2): `type "/" subtype` as RFC 2045 section 5.1
/// writes it, each a token, with any parameters after a `;`.
pub(crate) fn is_mediatype(text: &str) -> bool {
    let essence = text
        .split(';')
        .next()
        .unwrap_or("")
        .trim_end_matches([' ', '\t']);
    essence
        .split_once('/')
        .is_some_and(|(kind, subtype)| is_mime_token(kind) && is_mime_token(subtype))
}

/// A token of RFC 2045 section 5.1: US-ASCII characters other than the
/// space, the controls and the tspecials.
fn is_mime_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"()<>@,;:\\\"/[]?=".contains(&b))
}

/// The `mediatype` of the object at `path` is a Mediatype, if it has one.
fn check_mediatype(mediatype: Option<&str>, path: &str) -> Result<(), WriteError> {
    match mediatype {
        Some(text) if !is_mediatype(text) => Err(WriteError::BadMediatype {
            path: path.to_owned(),
        }),
        _ => Ok(()),
    }
}

/// A DID (W3C Decentralized Identifiers 1.0, section 3.1): `did:`, a
/// method name of lower-case letters and digits, `:`, and a
/// method-specific identifier of letters, digits, `.`, `-`, `_`, `:` and
/// percent-encoded octets that does not end with `:`. A DID URL, which
/// adds a path, a query or a fragment, is not one.
pub(crate) fn is_did(text: &str) -> bool {
    let Some((method, id)) = text
        .strip_prefix("did:")
        .and_then(|rest| rest.split_once(':'))
    else {
        return false;
    };
    let method_ok = !method.is_empty()
        && method
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let mut bytes = id.bytes();
    let mut id_ok = !id.is_empty() && !id.ends_with(':');
    while let Some(b) = bytes.next() {
        id_ok &= match b {
            b'%' => (0..2).all(|_| bytes.next().is_some_and(|h| h.is_ascii_hexdigit())),
            other => other.is_ascii_alphanumeric() || b".-_:".contains(&other),
        };
    }
    method_ok && id_ok
}

impl Content {
    /// The member Table 5 names for this content, for a refusal.
    fn member(&self) -> Option<&'static str> {
        match self {
            Content::Inline(_) => Some("body"),
            Content::External { .. } => Some("url"),
            Content::HashOnly(_) => Some("content_hash"),
            Content::Absent => None,
        }
    }

    /// Checks the content of the object at `path` and writes it into `obj`.
    /// `absent_ok` says whether no content is allowed there.
    fn put_into(
        &self,
        path: &str,
        redacted: bool,
        absent_ok: bool,
        obj: &mut Obj,
    ) -> Result<(), WriteError> {
        let bad = || WriteError::BadContent {
            path: path.to_owned(),
        };
        match self {
            Content::Inline(body) => {
                let (node, encoding) = match body {
                    Body::Bytes(bytes) => (Node::Str(URL_SAFE_NO_PAD.encode(bytes)), "base64url"),
                    Body::Text(text) => (Node::str(text), "none"),
                    Body::Json(value) => (Node::Val(value.clone()), "json"),
                };
                obj.put("body", node);
                obj.put("encoding", Node::str(encoding));
            }
            Content::External { url, hashes: list } => {
                if !is_https(url) || list.is_empty() {
                    return Err(bad());
                }
                obj.put("url", Node::str(url));
                obj.put("content_hash", hashes(list));
            }
            Content::HashOnly(list) => {
                if !redacted || list.is_empty() {
                    return Err(bad());
                }
                obj.put("content_hash", hashes(list));
            }
            Content::Absent => {
                if !(redacted || absent_ok) {
                    return Err(bad());
                }
            }
        }
        Ok(())
    }
}

impl Party {
    fn node(&self, path: &str) -> Result<Node, WriteError> {
        // core-05 4.4.6: the value of did is a valid DID.
        if self.did.as_deref().is_some_and(|did| !is_did(did)) {
            return Err(WriteError::BadDid {
                path: path.to_owned(),
            });
        }
        let mut obj = Obj::default();
        obj.put_str("tel", &self.tel);
        obj.put_str("sip", &self.sip);
        obj.put_str("stir", &self.stir);
        obj.put_str("mailto", &self.mailto);
        obj.put_str("name", &self.name);
        obj.put_str("did", &self.did);
        obj.put_str("validation", &self.validation);
        obj.put_str("gmlpos", &self.gmlpos);
        if let Some(address) = &self.civicaddress {
            let mut civic = Obj::default();
            for name in CIVIC_ORDER {
                if let Some((_, value)) = address.members.iter().find(|(n, _)| n == name) {
                    civic.put(name, Node::str(value));
                }
            }
            obj.put("civicaddress", civic.done());
        }
        obj.put_str("uuid", &self.uuid);
        obj.put_str("type", &self.kind);
        obj.put_str("org", &self.org);
        obj.put_str("dept", &self.dept);
        self.members.put_into(&mut obj);
        Ok(obj.done())
    }
}

impl Duration {
    fn node(&self) -> Node {
        match self.0 {
            Seconds::Whole(n) => Node::Raw(n.to_string()),
            Seconds::Fraction(f) => Node::Raw(
                serde_json::Number::from_f64(f).map_or_else(String::new, |n| n.to_string()),
            ),
        }
    }
}

impl SessionId {
    fn node(&self) -> Node {
        let mut obj = Obj::default();
        if let Some((local, remote)) = &self.0 {
            obj.put("local", Node::str(local));
            obj.put("remote", Node::str(remote));
        }
        obj.done()
    }
}

impl Session {
    fn node(&self, path: &str, counts: &Counts) -> Result<Node, WriteError> {
        let mut obj = Obj::default();
        if let Some(date) = &self.start {
            obj.put("start", Node::str(date.as_str()));
        }
        if let Some(d) = &self.duration {
            obj.put("duration", d.node());
        }
        if let Some(list) = &self.parties {
            let at = format!("{path}/parties");
            obj.put(
                "parties",
                indices(list, PartyIndex::get, counts.parties, &at)?,
            );
        }
        if let Some(i) = self.originator {
            obj.put(
                "originator",
                index(i.0, counts.parties, format!("{path}/originator"))?,
            );
        }
        if let Some(id) = &self.session_id {
            obj.put("session_id", id.node());
        }
        if let Some(list) = &self.sessions {
            let mut out = Vec::new();
            for (j, reference) in list.iter().enumerate() {
                let at = format!("{path}/sessions/{j}/session");
                let mut entry = Obj::default();
                entry.put("session", index(reference.session.0, counts.sessions, at)?);
                entry.put(
                    "type",
                    Node::str(reference.kind.text(SessionRelation::as_str)),
                );
                entry.put_str("description", &reference.description);
                reference.members.put_into(&mut entry);
                out.push(entry.done());
            }
            obj.put("sessions", Node::Arr(out));
        }
        if let Some(list) = &self.dialog {
            let at = format!("{path}/dialog");
            obj.put(
                "dialog",
                indices(list, DialogIndex::get, counts.dialog, &at)?,
            );
        }
        self.members.put_into(&mut obj);
        Ok(obj.done())
    }
}

impl Event {
    /// The event as JSON. `dialog` is the vCon's dialog, for the recording
    /// a `channel-contributors` event names.
    fn node(&self, path: &str, counts: &Counts, dialog: &[Dialog]) -> Result<Node, WriteError> {
        let core = self.kind.core();
        let mut obj = Obj::default();
        obj.put("type", Node::str(self.kind.text(EventType::as_str)));
        obj.put("time", Node::str(self.time.as_str()));
        if !self.sessions.is_empty() {
            let at = format!("{path}/sessions");
            obj.put(
                "sessions",
                index_or_indices(&self.sessions, SessionIndex::get, counts.sessions, &at)?,
            );
        } else if core.is_some_and(|kind| kind != EventType::ChannelContributors) {
            // Tables 2 and 3: sessions is M in every other type the draft
            // defines.
            return Err(WriteError::MissingParameter {
                path: path.to_owned(),
                name: "sessions",
            });
        }
        if let Some(i) = self.party {
            obj.put(
                "party",
                index(i.0, counts.parties, format!("{path}/party"))?,
            );
        }
        if let Some(i) = self.dialog {
            let at = format!("{path}/dialog");
            obj.put("dialog", index(i.0, counts.dialog, at.clone())?);
            if core == Some(EventType::ChannelContributors)
                && let Some(recording) = dialog.get(i.0)
            {
                // core-05 4.3.5: the dialog is of type recording; 4.3.6:
                // the channel is one the recording has.
                let kind = recording.kind.as_ref().and_then(Token::core);
                if kind != Some(DialogType::Recording) {
                    return Err(WriteError::NotARecording { path: at });
                }
                if let (Some(channel), Some(channels)) = (self.channel, recording.channels())
                    && channel >= channels
                {
                    return Err(WriteError::BadChannel {
                        path: format!("{path}/channel"),
                    });
                }
            }
        }
        if let Some(channel) = self.channel {
            obj.put("channel", Node::Raw(channel.to_string()));
        }
        if !self.contributors.is_empty() {
            let at = format!("{path}/contributors");
            obj.put(
                "contributors",
                index_or_indices(&self.contributors, PartyIndex::get, counts.parties, &at)?,
            );
        }
        obj.put_str("button", &self.button);
        for (name, value) in [
            ("transferee", self.transferee),
            ("transfer_target", self.transfer_target),
        ] {
            if let Some(i) = value {
                obj.put(name, index(i.0, counts.parties, format!("{path}/{name}"))?);
            }
        }
        for (name, value) in [
            ("consultation", self.consultation),
            ("target_session", self.target_session),
        ] {
            if let Some(i) = value {
                obj.put(name, index(i.0, counts.sessions, format!("{path}/{name}"))?);
            }
        }
        self.members.put_into(&mut obj);
        Ok(obj.done())
    }
}

/// Table 5 of core-05 (in 4.5.1): whether a dialog of type `kind` does not
/// have the member `name`. That is what the table marks X, and what it
/// marks SN, which this writer does not write either: `disposition`
/// outside an incomplete dialog and `redacted_segments` in a text dialog.
fn forbidden(kind: DialogType, name: &str) -> bool {
    match name {
        "mediatype" | "filename" | "body" | "url" | "content_hash" | "message_id" => {
            kind == DialogType::Incomplete
        }
        "disposition" => kind != DialogType::Incomplete,
        "redacted_segments" => kind != DialogType::Recording,
        _ => false,
    }
}

/// Whether an array of session ids follows the shape of `parties`
/// (core-05 4.5.9): an entry for each entry of `parties`, an array of as
/// many where `parties` has an array, and one SessionId elsewhere.
fn correlates(ids: &[SessionChannel], parties: Option<&Parties>) -> bool {
    let Some(Parties::Channels(channels)) = parties else {
        return false;
    };
    ids.len() == channels.len()
        && ids.iter().zip(channels).all(|pair| match pair {
            (SessionChannel::One(_), Channel::One(_) | Channel::Unrecorded) => true,
            (SessionChannel::Mix(ids), Channel::Mix(mix)) => ids.len() == mix.len(),
            _ => false,
        })
}

impl Dialog {
    /// Nothing but `type`: a placeholder by its shape.
    fn is_bare(&self) -> bool {
        *self == Dialog::bare(self.kind.clone())
    }

    /// How many channels the recording has, as far as its `parties` says:
    /// one for a single index, and for an array no more than its entries.
    /// Not known when it has no `parties`.
    fn channels(&self) -> Option<usize> {
        match &self.parties {
            None => None,
            Some(Parties::One(_)) => Some(1),
            Some(Parties::Channels(list)) => Some(list.len()),
        }
    }

    /// The members this dialog sets that Table 5 does not allow in every
    /// type, in the draft's order.
    fn members_set(&self) -> Vec<&'static str> {
        let mut set = Vec::new();
        let mut add = |name, present: bool| {
            if present {
                set.push(name);
            }
        };
        add("mediatype", self.mediatype.is_some());
        add("filename", self.filename.is_some());
        if let Some(name) = self.content.member() {
            add(name, true);
        }
        add("disposition", self.disposition.is_some());
        add("message_id", self.message_id.is_some());
        add("redacted_segments", !self.redacted_segments.is_empty());
        set
    }

    fn node(&self, path: &str, redacted: bool, counts: &Counts) -> Result<Node, WriteError> {
        let missing = |name| WriteError::MissingParameter {
            path: path.to_owned(),
            name,
        };
        let Some(kind) = &self.kind else {
            // core-05 4.5.1: only a Dialog Object with no member at all
            // has no type.
            return if *self == Dialog::empty() {
                Ok(Node::Obj(Vec::new()))
            } else {
                Err(missing("type"))
            };
        };
        let core = kind.core();
        if let Some(core) = core {
            for name in self.members_set() {
                if forbidden(core, name) {
                    return Err(WriteError::ForbiddenParameter {
                        path: path.to_owned(),
                        name,
                    });
                }
            }
            if core == DialogType::Incomplete && self.disposition.is_none() {
                return Err(missing("disposition"));
            }
        }
        // core-05 4.5.5: inline dialog files have a mediatype.
        if matches!(self.content, Content::Inline(_)) && self.mediatype.is_none() {
            return Err(missing("mediatype"));
        }
        check_mediatype(self.mediatype.as_deref(), path)?;
        let parties = |i: PartyIndex, at: String| index(i.0, counts.parties, at);

        let mut obj = Obj::default();
        obj.put("type", Node::str(kind.text(DialogType::as_str)));
        if let Some(date) = &self.start {
            obj.put("start", Node::str(date.as_str()));
        }
        if let Some(d) = &self.duration {
            obj.put("duration", d.node());
        }
        if let Some(p) = &self.parties {
            let at = format!("{path}/parties");
            let node = match p {
                Parties::One(i) => parties(*i, at)?,
                Parties::Channels(channels) => {
                    let mut list = Vec::new();
                    for (j, c) in channels.iter().enumerate() {
                        list.push(match c {
                            Channel::One(i) => parties(*i, format!("{at}/{j}"))?,
                            Channel::Mix(mix) => {
                                let mut inner = Vec::new();
                                for (k, i) in mix.iter().enumerate() {
                                    inner.push(parties(*i, format!("{at}/{j}/{k}"))?);
                                }
                                Node::Arr(inner)
                            }
                            Channel::Unrecorded => Node::Raw("null".into()),
                        });
                    }
                    Node::Arr(list)
                }
            };
            obj.put("parties", node);
        }
        obj.put_str("mediatype", &self.mediatype);
        obj.put_str("filename", &self.filename);
        // No content: in a redacted vCon, a recording placeholder, an
        // incomplete dialog, which has none, and a type an extension
        // defines, of which Table 5 says nothing.
        let absent_ok = match core {
            Some(DialogType::Recording) => self.is_bare(),
            Some(DialogType::Text) => false,
            Some(DialogType::Incomplete) | None => true,
        };
        self.content.put_into(path, redacted, absent_ok, &mut obj)?;
        if let Some(d) = self.disposition {
            obj.put("disposition", Node::str(d.as_str()));
        }
        if let Some(s) = &self.session_id {
            let node = match s {
                SessionIds::One(id) => id.node(),
                SessionIds::Channels(list) => {
                    if !correlates(list, self.parties.as_ref()) {
                        return Err(WriteError::BadSessionIds {
                            path: format!("{path}/session_id"),
                        });
                    }
                    Node::Arr(
                        list.iter()
                            .map(|c| match c {
                                SessionChannel::One(id) => id.node(),
                                SessionChannel::Mix(ids) => {
                                    Node::Arr(ids.iter().map(SessionId::node).collect())
                                }
                            })
                            .collect(),
                    )
                }
            };
            obj.put("session_id", node);
        }
        obj.put_str("application", &self.application);
        obj.put_str("message_id", &self.message_id);
        if !self.redacted_segments.is_empty() {
            let mut segments = Vec::new();
            for (j, segment) in self.redacted_segments.iter().enumerate() {
                segments.push(segment.node(&format!("{path}/redacted_segments/{j}"), counts)?);
            }
            obj.put("redacted_segments", Node::Arr(segments));
        }
        self.members.put_into(&mut obj);
        Ok(obj.done())
    }
}

impl Attachment {
    fn node(&self, path: &str, redacted: bool, counts: &Counts) -> Result<Node, WriteError> {
        let missing = |name| WriteError::MissingParameter {
            path: path.to_owned(),
            name,
        };
        // core-05 4.6.6: inline attachment files have a mediatype.
        if matches!(self.content, Content::Inline(_)) && self.mediatype.is_none() {
            return Err(missing("mediatype"));
        }
        check_mediatype(self.mediatype.as_deref(), path)?;
        // core-05 4.6.4: a dialog or a session is present, and a session
        // parameter that names no session does not count as one.
        let session = self
            .session
            .as_ref()
            .filter(|session| !matches!(session, OneOrMany::Many(list) if list.is_empty()));
        if self.dialog.is_none() && session.is_none() {
            return Err(missing("session"));
        }
        let mut obj = Obj::default();
        obj.put_str("purpose", &self.purpose);
        obj.put("start", Node::str(self.start.as_str()));
        obj.put(
            "party",
            index(self.party.0, counts.parties, format!("{path}/party"))?,
        );
        if let Some(i) = self.dialog {
            obj.put(
                "dialog",
                index(i.0, counts.dialog, format!("{path}/dialog"))?,
            );
        }
        if let Some(session) = session {
            obj.put(
                "session",
                one_or_many(
                    session,
                    SessionIndex::get,
                    counts.sessions,
                    &format!("{path}/session"),
                )?,
            );
        }
        obj.put_str("mediatype", &self.mediatype);
        obj.put_str("filename", &self.filename);
        self.content.put_into(path, redacted, false, &mut obj)?;
        self.members.put_into(&mut obj);
        Ok(obj.done())
    }
}

/// One index or an array of them, each checked against `count`.
fn one_or_many<T: Copy>(
    value: &OneOrMany<T>,
    get: fn(T) -> usize,
    count: usize,
    at: &str,
) -> Result<Node, WriteError> {
    match value {
        OneOrMany::One(i) => index(get(*i), count, at.to_owned()),
        OneOrMany::Many(list) => indices(list, get, count, at),
    }
}

impl Analysis {
    /// The analysis at index `own` of `analysis`, as JSON.
    fn node(
        &self,
        path: &str,
        own: usize,
        redacted: bool,
        counts: &Counts,
    ) -> Result<Node, WriteError> {
        check_mediatype(self.mediatype.as_deref(), path)?;
        let mut obj = Obj::default();
        obj.put("type", Node::str(&self.kind));
        if let Some(d) = &self.dialog {
            obj.put(
                "dialog",
                one_or_many(
                    d,
                    DialogIndex::get,
                    counts.dialog,
                    &format!("{path}/dialog"),
                )?,
            );
        }
        if let Some(s) = &self.sessions {
            obj.put(
                "sessions",
                one_or_many(
                    s,
                    SessionIndex::get,
                    counts.sessions,
                    &format!("{path}/sessions"),
                )?,
            );
        }
        if let Some(a) = &self.attachment {
            obj.put(
                "attachment",
                one_or_many(
                    a,
                    AttachmentIndex::get,
                    counts.attachments,
                    &format!("{path}/attachment"),
                )?,
            );
        }
        if let Some(a) = &self.analysis {
            let at = format!("{path}/analysis");
            // core-05 4.7.5: an analysis does not reference itself.
            let own = AnalysisIndex(own);
            let names_itself = match a {
                OneOrMany::One(i) => *i == own,
                OneOrMany::Many(list) => list.contains(&own),
            };
            if names_itself {
                return Err(WriteError::SelfReference { path: at });
            }
            obj.put(
                "analysis",
                one_or_many(a, AnalysisIndex::get, counts.analysis, &at)?,
            );
        }
        obj.put_str("mediatype", &self.mediatype);
        obj.put_str("filename", &self.filename);
        obj.put("vendor", Node::str(&self.vendor));
        obj.put_str("product", &self.product);
        obj.put_str("schema", &self.schema);
        self.content.put_into(path, redacted, false, &mut obj)?;
        self.members.put_into(&mut obj);
        Ok(obj.done())
    }
}

/// The version 8 uuid core-05 4.1.2 recommends: the version 7 layout, 48
/// bits of Unix milliseconds then 12 bits of `rand_a`, with `rand_b` the
/// high 62 bits of the SHA-1 hash of `fqhn`. Only the low 48 bits of
/// `unix_ms` and the low 12 bits of `rand_a` are used; the caller chooses
/// the time and the random bits.
///
/// # Examples
///
/// ```
/// let u = vcon::write::uuid_v8(0x01a0_7da8_c2bb, 0x3e5, "vcon.example.com");
/// assert_eq!(u.to_string(), "01a07da8-c2bb-83e5-b7dd-b0a177be8d34", "a pinned vector");
/// assert_eq!(u.get_version_num(), 8, "version 8");
/// ```
#[must_use]
pub fn uuid_v8(unix_ms: u64, rand_a: u16, fqhn: &str) -> Uuid {
    let digest = sha1_smol::Sha1::from(fqhn).digest().bytes();
    let mut high = [0u8; 8];
    high.copy_from_slice(&digest[..8]);
    let rand_b = u64::from_be_bytes(high) >> 2;
    let value = (u128::from(unix_ms & 0xffff_ffff_ffff) << 80)
        | (0x8 << 76)
        | (u128::from(rand_a & 0xfff) << 64)
        | (0b10 << 62)
        | u128::from(rand_b);
    Uuid::from_u128(value)
}

/// Why a vCon cannot be written.
///
/// # Examples
///
/// ```
/// use vcon::write::{Dialog, WriteError};
///
/// let refused = Dialog::extension("", "example-whiteboard");
/// assert_eq!(refused, Err(WriteError::NoExtensionName), "the extension has no name");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[must_use]
pub enum WriteError {
    /// An index refers to no entry; `path` is the JSON path of the index.
    UnknownIndex {
        /// The JSON path, such as `/dialog/0/parties/1`.
        path: String,
    },
    /// The object at `path` lacks a member its type requires.
    MissingParameter {
        /// The object's JSON path.
        path: String,
        /// The member's name.
        name: &'static str,
    },
    /// The object at `path` has a member its type does not allow.
    ForbiddenParameter {
        /// The object's JSON path.
        path: String,
        /// The member's name.
        name: &'static str,
    },
    /// The content of the object at `path` cannot be written there: a URL
    /// that is not https, no hash, or no content outside a redaction.
    BadContent {
        /// The object's JSON path.
        path: String,
    },
    /// A content hash's algorithm or digest is malformed.
    BadHash,
    /// A date is not RFC 3339 with an offset.
    BadDate,
    /// A duration is negative, not finite or too large.
    BadDuration,
    /// An `amended_from` or `redacted_from` reference is incomplete or its
    /// URL is not https.
    BadReference,
    /// Both `amended_from` and `redacted_from` are set (core-05 4.1.8).
    BothLinks,
    /// The vCon has a dialog or an event and no session (core-05 4.1.10).
    NoSession,
    /// The dialog a `channel-contributors` event names is not of type
    /// recording (core-05 4.3.5); `path` is the JSON path of the event's
    /// `dialog`.
    NotARecording {
        /// The JSON path, such as `/events/0/dialog`.
        path: String,
    },
    /// The channel a `channel-contributors` event names is not one of the
    /// recording's channels (core-05 4.3.6); `path` is the JSON path of the
    /// event's `channel`.
    BadChannel {
        /// The JSON path, such as `/events/0/channel`.
        path: String,
    },
    /// The array of session ids at `path` does not follow the shape of the
    /// dialog's `parties` (core-05 4.5.9).
    BadSessionIds {
        /// The JSON path, such as `/dialog/0/session_id`.
        path: String,
    },
    /// The analysis names itself at `path` (core-05 4.7.5).
    SelfReference {
        /// The JSON path, such as `/analysis/0/analysis`.
        path: String,
    },
    /// The `mediatype` of the object at `path` is not a type, a `/` and a
    /// subtype (core-05 2.2).
    BadMediatype {
        /// The object's JSON path.
        path: String,
    },
    /// The `did` of the party at `path` is not a DID (core-05 4.4.6).
    BadDid {
        /// The party's JSON path.
        path: String,
    },
    /// A new instance version has the uuid of the one it refers to.
    SameUuid,
    /// The redacted segment at `path` ends before it starts (core-05
    /// 4.5.12).
    BadRedactedSegment {
        /// The JSON path, such as `/dialog/0/redacted_segments/0`.
        path: String,
    },
    /// The substring to redact is empty or stands in no string of the vCon,
    /// so `redacted_strings` would hold an entry for nothing (core-05
    /// 4.1.16).
    NothingRedacted,
    /// Replacing the substring to redact would change what a reader takes
    /// some text to name: it stands directly before a digit, which would
    /// join the `ref` written in its place, or it starts in the digits
    /// after `__REDACTED_REF_` and leaves the `ref` of an entry.
    AmbiguousRedaction,
    /// The vCon has no `ref` left: it holds at most 99999 redacted
    /// substrings (core-05 4.1.16).
    TooManyRedactions,
    /// An extension member would use a name the draft reserves.
    CoreMember(String),
    /// An extension's value is empty or one the draft defines itself.
    CoreValue(String),
    /// A member or a value of an extension was given with no extension
    /// name, so `extensions` could not list it (core-05 4.1.3).
    NoExtensionName,
    /// The output would have more than [`crate::read::MAX_JSON_DEPTH`]
    /// arrays and objects open at once.
    TooDeep,
    /// The input to sign again or encrypt is not a signed vCon.
    NotSigned,
    /// Signing again would pass [`crate::read::MAX_SIGNED_LAYERS`] signed
    /// layers.
    TooManyLayers,
    /// No signer was given.
    NoSigner,
    /// This many signers were given, more than
    /// [`crate::read::MAX_SIGNATURES`]: a reader refuses what they would sign.
    TooManySigners(usize),
    /// No recipient was given.
    NoRecipient,
    /// This many recipients were given, more than
    /// [`crate::read::MAX_RECIPIENTS`]: a reader refuses what would be
    /// encrypted to them.
    TooManyRecipients(usize),
    /// A signer's chain is an empty `x5c` or an `x5u` that is not https.
    BadChain,
    /// A signer's `alg` is `none`, which a signed vCon never uses
    /// (core-05 6.2.2).
    AlgNone,
    /// A signer or encrypter failed.
    Crypto(CryptoError),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::UnknownIndex { path } => {
                write!(f, "the index at {path} refers to no entry")
            }
            WriteError::MissingParameter { path, name } => {
                write!(f, "{path} lacks {name}, which its type requires")
            }
            WriteError::ForbiddenParameter { path, name } => {
                write!(f, "{path} has {name}, which its type does not allow")
            }
            WriteError::BadContent { path } => {
                write!(f, "the content of {path} cannot be written there")
            }
            WriteError::BadHash => f.write_str("a content hash is malformed"),
            WriteError::BadDate => f.write_str("a date is not RFC 3339 with an offset"),
            WriteError::BadDuration => {
                f.write_str("a duration is not an unsigned number of seconds")
            }
            WriteError::BadReference => {
                f.write_str("a reference to a prior vCon is incomplete or its url is not https")
            }
            WriteError::BothLinks => f.write_str("both amended_from and redacted_from are set"),
            WriteError::NoSession => {
                f.write_str("the vCon has a dialog or an event and no session")
            }
            WriteError::NotARecording { path } => {
                write!(f, "the dialog at {path} is not a recording")
            }
            WriteError::BadChannel { path } => {
                write!(f, "the channel at {path} is not one the recording has")
            }
            WriteError::BadSessionIds { path } => write!(
                f,
                "the session ids at {path} do not follow the shape of the dialog's parties"
            ),
            WriteError::SelfReference { path } => {
                write!(f, "the analysis at {path} names itself")
            }
            WriteError::BadMediatype { path } => {
                write!(
                    f,
                    "the mediatype of {path} is not a type, a slash and a subtype"
                )
            }
            WriteError::BadDid { path } => write!(f, "the did of {path} is not a DID"),
            WriteError::BadRedactedSegment { path } => {
                write!(f, "the redacted segment at {path} ends before it starts")
            }
            WriteError::NothingRedacted => {
                f.write_str("the substring to redact is empty or in no string of the vCon")
            }
            WriteError::AmbiguousRedaction => f.write_str(
                "the substring to redact stands before a digit or in the digits of a reference",
            ),
            WriteError::TooManyRedactions => write!(
                f,
                "the vCon has no ref left: at most {MAX_REDACTED_REF} substrings are redacted"
            ),
            WriteError::SameUuid => f.write_str("a vCon refers to a vCon with its own uuid"),
            WriteError::CoreMember(name) => write!(f, "the member name {name} is reserved"),
            WriteError::CoreValue(value) => write!(
                f,
                "the value {value:?} is empty or one the draft defines, not an extension's"
            ),
            WriteError::NoExtensionName => {
                f.write_str("a member or a value of an extension has no extension name")
            }
            WriteError::TooDeep => write!(
                f,
                "the output would nest more than {} arrays and objects",
                crate::read::MAX_JSON_DEPTH
            ),
            WriteError::NotSigned => f.write_str("the input is not a signed vCon"),
            WriteError::TooManyLayers => write!(
                f,
                "signing again would pass {} signed layers",
                crate::read::MAX_SIGNED_LAYERS
            ),
            WriteError::NoSigner => f.write_str("no signer was given"),
            WriteError::TooManySigners(count) => write!(
                f,
                "{count} signers were given, and a reader takes at most {}",
                crate::read::MAX_SIGNATURES
            ),
            WriteError::NoRecipient => f.write_str("no recipient was given"),
            WriteError::TooManyRecipients(count) => write!(
                f,
                "{count} recipients were given, and a reader takes at most {}",
                crate::read::MAX_RECIPIENTS
            ),
            WriteError::BadChain => {
                f.write_str("a signer's chain is an empty x5c or an x5u that is not https")
            }
            WriteError::AlgNone => {
                f.write_str("a signer's alg is none, which a signed vCon never uses")
            }
            WriteError::Crypto(e) => write!(f, "a signer or encrypter failed: {e}"),
        }
    }
}

impl std::error::Error for WriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            WriteError::Crypto(e) => Some(e),
            _ => None,
        }
    }
}
