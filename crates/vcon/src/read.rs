// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Reading and checking a vCon: which form it is in, whether it is
//! gzipped, its uuid, and whether it keeps the rules of the version of the
//! vCon syntax it names ([`crate::rules`]), for a caller that supports a
//! given set of extensions. [`inspect`] does no I/O and returns no bytes.
//!
//! [`Inspection`], [`Limits`] and [`Rejection`] are `#[non_exhaustive]`, so
//! a later release can add a field or a refusal without breaking a caller.
//! A caller reads an [`Inspection`] but does not build one:
//!
//! ```compile_fail,E0639
//! let found = vcon::read::Inspection {
//!     form: vcon::Form::Unsigned,
//!     gzip: false,
//!     uuid: "01a07da8-c2bb-83e5-b9a2-279e0d16bc46".parse().unwrap(),
//!     version: vcon::rules::Version::V0_5_0,
//!     warnings: Vec::new(),
//! };
//! ```
//!
//! makes [`Limits`] with [`Limits::new`]:
//!
//! ```compile_fail,E0639
//! let limits = vcon::read::Limits { inflated: 1 << 20 };
//! ```
//!
//! and, matching a [`Rejection`], has an arm for refusals it does not name:
//!
//! ```compile_fail,E0004
//! fn named(r: &vcon::read::Rejection) -> &'static str {
//!     use vcon::read::Rejection::*;
//!     match r {
//!         TooLarge => "too-large", TooDeep => "too-deep", BadGzip => "bad-gzip",
//!         NotJson => "not-json", DuplicateKey => "duplicate", AmbiguousForm => "ambiguous",
//!         NoForm => "no-form", MissingUuid => "missing-uuid", BadUuid => "bad-uuid",
//!         MissingCreatedAt => "missing-created-at", BadPayload => "bad-payload",
//!         UuidMismatch => "uuid-mismatch", BadCritical => "bad-critical",
//!         UnsupportedCritical(_) => "unsupported", BadJws => "bad-jws",
//!         BadJwe => "bad-jwe", MissingAlgorithm => "missing-algorithm",
//!         AlgNone => "alg-none", MissingChain => "missing-chain",
//!         RepeatedHeaderParameter => "repeated", BadChain => "bad-chain",
//!         TooManySignatures(_) => "signatures", TooManyRecipients(_) => "recipients",
//!         TooManyValues => "values",
//!         Rule(_) => "rule",
//!     }
//! }
//! ```

use std::borrow::Cow;
use std::collections::BTreeSet;

use uuid::Uuid;

use crate::json::Budget;
use crate::rules::{Allow, Kind, Location, Version, Violation};
use crate::{Form, analysis, form, gzip, identity, jose, json, rules, signed, voice};

/// The most signed (JWS) layers a body may have, counting from the body to
/// the unsigned vCon: one for a vCon signed once. A layer is added each time
/// a signed vCon is signed again, as the vCon core draft describes for
/// archives kept longer than their signing certificates; 64 allows one a
/// year for 63 years. More is refused as [`Rejection::TooDeep`] before the
/// next layer is read.
pub const MAX_SIGNED_LAYERS: usize = 64;

/// The most arrays and objects open at once in any one JSON text read: the
/// body, a signed payload, the vCon itself counting as one. More is refused
/// as [`Rejection::TooDeep`]. It is below the JSON parser's own bound of 127,
/// so too deep is told apart from not JSON.
pub const MAX_JSON_DEPTH: usize = 64;

/// The most memory, in bytes, that the values of one body may take once it is
/// parsed, beside the text of its strings ([`json_memory`]): 64 MiB, for the
/// body and the payload of each signed layer together. A small value takes
/// many times its text, an object of one member about a hundred times, so a
/// bound on the text alone bounds no memory. It holds a transcript of some
/// 75,000 words, each an object with its times, which is eight hours of
/// speech. More is refused as [`Rejection::TooManyValues`] before the body is
/// parsed.
pub const MAX_JSON_MEMORY: usize = 64 << 20;

/// The memory, in bytes, that the JSON `text` takes once it is parsed into
/// [`serde_json::Value`]s, beside the text of its strings; None when that is
/// more than `most`. It allocates nothing, so a caller that parses JSON it did
/// not write can ask first. A text that is not JSON gives some number.
///
/// The number is for a 64-bit build and for `serde_json` without its feature
/// `preserve_order`. A program in which another crate turns that on can take
/// some 2.5 times as much for small objects.
///
/// ```
/// use vcon::read::{MAX_JSON_MEMORY, json_memory};
///
/// let many = format!("[{}0]", r#"{"":0},"#.repeat(100_000));
/// assert!(many.len() < 1 << 20, "less than a mebibyte of text");
/// assert_eq!(json_memory(many.as_bytes(), MAX_JSON_MEMORY), None, "more than 64 MiB");
/// ```
#[must_use]
pub fn json_memory(text: &[u8], most: usize) -> Option<usize> {
    json::memory(text, most)
}

/// The most signatures one signed (JWS) layer may have. Each one that a
/// reader checks costs a hash of the whole payload, so their number is
/// bounded before the first is checked. One signature is the rule, and a
/// second or third is there for a change of algorithm; 16 is far above that.
/// More is refused as [`Rejection::TooManySignatures`].
pub const MAX_SIGNATURES: usize = 16;

/// The most recipients an encrypted (JWE) vCon may have. A reader with a
/// private key may have to try each one, at some milliseconds a try, so
/// their number is bounded before the first is tried: 64 allows a vCon for
/// each member of a large call and keeps a read under a second. More is
/// refused as [`Rejection::TooManyRecipients`].
pub const MAX_RECIPIENTS: usize = 64;

/// The most names the `crit` of a signature or of an encrypted vCon may
/// list. Every well-formed list is refused, as this crate knows no
/// extension, so the bound only keeps the comparison of its names short.
/// [`inspect`] does not look at `crit`; `vcon::verify` and `vcon::decrypt` do.
pub const MAX_CRIT_NAMES: usize = 16;

/// Bounds on the work one inspection may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// The most bytes all gzip inflation in one body may produce, counting
    /// the body itself and every gzipped payload layer inside it.
    pub inflated: u64,
}

impl Limits {
    /// Limits that let gzip inflation in one body produce at most
    /// `inflated` bytes.
    #[must_use]
    pub const fn new(inflated: u64) -> Limits {
        Limits { inflated }
    }
}

/// What a received vCon is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Inspection {
    /// Its form.
    pub form: Form,
    /// Whether the body as received is gzipped.
    pub gzip: bool,
    /// Its uuid: from the vCon itself, from the innermost signed payload, or
    /// from the unprotected header of an encrypted vCon.
    pub uuid: Uuid,
    /// The version whose rules the vCon keeps: of the vCon inside a signed
    /// one, and 0.5.0 for an encrypted one, which cannot be read.
    pub version: Version,
    /// What the vCon leaves out of what its draft asks with SHOULD, and the
    /// rules it breaks that the caller relaxed ([`crate::rules::Checked`]),
    /// with the advice on the headers of a signed or encrypted 0.5.0 vCon
    /// and on the media type of a gzipped one. None is a refusal.
    pub warnings: Vec<Violation>,
}

/// Reads `body` without changing it. `content_type` is the media type it
/// arrived with, if any, and `supported` the extension names this server
/// accepts in `critical`.
///
/// An unsigned vCon, and the vCon inside a signed one, is held to every
/// rule of the version its `vcon` member names ([`rules::check`]):
/// `"0.5.0"` to draft-ietf-vcon-vcon-core-05, `"0.4.0"` to
/// draft-ietf-vcon-vcon-core-04, and one with no `vcon` member is taken
/// when it keeps the rules of either. An encrypted vCon cannot be read, so
/// only the uuid in its unprotected header is checked.
///
/// The members and headers of a signed or encrypted vCon are checked, in
/// every signed layer, by the rules of the version the vCon says it is in:
/// section 6.2 of draft-ietf-vcon-vcon-core-05 for `"vcon": "0.5.0"`,
/// section 5.2 of draft-ietf-vcon-vcon-core-04 for `"vcon": "0.4.0"`, and
/// either for a vCon that names neither. An encrypted vCon is held to
/// section 6.3 of core-05. No signature is verified and nothing is
/// decrypted.
///
/// # Errors
///
/// A [`Rejection`] naming the first reason found that `body` is not a vCon
/// this caller can store: too large or too deep, bad gzip, not one JSON
/// object, a repeated member name, no form or more than one, a missing or bad uuid, no
/// created_at, a signature or an encrypted vCon without its members, an
/// `alg` or `enc` that is missing, an `alg` of `none` in a 0.5.0 vCon, a
/// header parameter in two headers with two values (or, in a 0.5.0 vCon or
/// an encrypted one, at all), a signature without a well-formed `x5c` or
/// `x5u`, an
/// unreadable signed payload, a uuid that differs between layers, a
/// `critical` that is not an array of strings or names extensions
/// `supported` does not list, or any other rule of its version that it
/// breaks.
pub fn inspect(
    body: &[u8],
    content_type: Option<&str>,
    limits: &Limits,
    supported: &BTreeSet<String>,
) -> Result<Inspection, Rejection> {
    inspect_allowing(body, content_type, limits, supported, Allow::default())
}

/// [`inspect`], relaxing the rules of core-05 that `allow` names
/// ([`crate::rules::check_allowing`]): a vCon that breaks only those is
/// taken, with a warning for each.
///
/// # Errors
///
/// As [`inspect`], but for the rules `allow` relaxes.
pub fn inspect_allowing(
    body: &[u8],
    content_type: Option<&str>,
    limits: &Limits,
    supported: &BTreeSet<String>,
    allow: Allow,
) -> Result<Inspection, Rejection> {
    let (inflated, gzip) = gzip::inflate(body, content_type, limits.inflated)?;
    let (object, mut budget) = outermost(&inflated, gzip, limits)?;
    let form = form::form_of(&object)?;
    let (uuid, version, mut warnings) = match form {
        Form::Unsigned => {
            let (uuid, checked) = rules::accept(&object, supported, allow)?;
            (uuid, checked.version, checked.warnings)
        }
        Form::Signed => signed::signed_identity(&object, &mut budget, supported, allow)?,
        Form::Encrypted => {
            jose::check_encrypted(&object)?;
            let uuid = identity::encrypted_identity(&object)?;
            let mut warnings = Vec::new();
            jose::encrypted_advice(&object, &mut warnings);
            (uuid, Version::V0_5_0, warnings)
        }
    };
    let labelled = content_type.is_some_and(|given| {
        given
            .split(';')
            .next()
            .is_some_and(|essence| essence.trim().eq_ignore_ascii_case("application/vcon+gzip"))
    });
    if gzip && content_type.is_some() && !labelled && version == Version::V0_5_0 {
        jose::note(
            &mut warnings,
            "6.4-should-gzip-type",
            Kind::Content,
            Location::default(),
        );
    }
    Ok(Inspection {
        form,
        gzip,
        uuid,
        version,
        warnings,
    })
}

/// Reads a `body` that was stored once, by any release, as [`fields`] reads
/// one: what it is, without the rules a body is held to when it is received.
/// A vCon stored before a rule or a limit was added is still told, such as
/// one with more than [`MAX_SIGNATURES`] or [`MAX_RECIPIENTS`]. Neither the
/// signatures nor their headers are read, so a `uuid` in one is not compared.
///
/// The [`Inspection`] has no warnings, and its `version` is the one the vCon
/// names, `0.4.0` for one that names none, and `0.5.0` for an encrypted one.
///
/// # Errors
///
/// The [`Rejection`] for a body that is too large or too deep, is bad gzip,
/// is not a vCon of a known form, or has no `uuid` that can be read.
pub fn inspect_stored(body: &[u8], limits: &Limits) -> Result<Inspection, Rejection> {
    let (inflated, gzip) = gzip::inflate(body, None, limits.inflated)?;
    let (object, mut budget) = outermost(&inflated, gzip, limits)?;
    let form = form::stored_form_of(&object)?;
    let named = |vcon: &serde_json::Map<String, serde_json::Value>| {
        let version = match jose::Syntax::of(vcon) {
            jose::Syntax::V05 => Version::V0_5_0,
            jose::Syntax::V04 | jose::Syntax::Undeclared => Version::V0_4_0,
        };
        identity::unsigned_identity(vcon).map(|uuid| (uuid, version))
    };
    let (uuid, version) = match form {
        Form::Unsigned => named(&object)?,
        Form::Signed => named(&signed::stored_vcon(&object, &mut budget)?)?,
        Form::Encrypted => (identity::encrypted_identity(&object)?, Version::V0_5_0),
    };
    Ok(Inspection {
        form,
        gzip,
        uuid,
        version,
        warnings: Vec::new(),
    })
}

/// The JSON object `inflated` holds, a body that was gzip or not, and what is
/// left of `limits` for the signed layers inside it.
fn outermost(
    inflated: &[u8],
    gzip: bool,
    limits: &Limits,
) -> Result<(serde_json::Map<String, serde_json::Value>, Budget), Rejection> {
    let mut budget = Budget::of(limits);
    if gzip {
        budget.inflated -= inflated.len() as u64;
    }
    let object = json::parse_within(inflated, &mut budget.values)?;
    Ok((object, budget))
}

pub use crate::redacted::{Piece, RedactedStrings, Redaction};

/// The members of a vCon that an export may copy into clear columns, read
/// from an unsigned vCon or from the vCon inside a signed one. A member
/// that is missing, or not of the type the vCon core draft gives it, is
/// `None`.
///
/// In a vCon of 0.5.0 a reference to a redacted string
/// (`__REDACTED_REF_n` with an entry in `redacted_strings`) is not text of
/// the conversation: each text here holds `[redacted TYPE]` in its place
/// ([`RedactedStrings::shown`]), and never the entry's `orig`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Fields {
    /// `created_at`, as written.
    pub created_at: Option<String>,
    /// `updated_at`, as written.
    pub updated_at: Option<String>,
    /// `subject`.
    pub subject: Option<String>,
    /// Each entry of `parties`, in order; an entry that is not an object
    /// has no field.
    pub parties: Option<Vec<Party>>,
    /// How many entries `dialog` has.
    pub dialogs: Option<usize>,
}

/// The members of one party that [`Fields`] copies.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Party {
    /// `tel`, a telephone number.
    pub tel: Option<String>,
    /// `mailto`, an email address.
    pub mailto: Option<String>,
    /// `name`.
    pub name: Option<String>,
}

/// Reads the [`Fields`] of `body`, a vCon [`inspect`] has accepted, within
/// the same `limits`. An encrypted vCon gives `None`: nothing in it can be
/// read without its key.
///
/// # Errors
///
/// The [`Rejection`] `inspect` would give for a body that is too large or
/// too deep, is bad gzip, or is not a vCon of a known form.
pub fn fields(body: &[u8], limits: &Limits) -> Result<Option<Fields>, Rejection> {
    let (inflated, gzip) = gzip::inflate(body, None, limits.inflated)?;
    let (object, mut budget) = outermost(&inflated, gzip, limits)?;
    Ok(match form::stored_form_of(&object)? {
        Form::Unsigned => Some(crate::fields::fields_of(&object)),
        Form::Signed => Some(crate::fields::fields_of(&signed::stored_vcon(
            &object,
            &mut budget,
        )?)),
        Form::Encrypted => None,
    })
}

/// Whether the insights of a vCon say where they came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Sourcing {
    /// Every `analysis` entry is an object with a non-empty string `vendor`
    /// and a `dialog` that is an index, or a non-empty array of indices,
    /// each below the number of entries in the vCon's `dialog`. In a vCon
    /// of 0.5.0 the entry may name `sessions`, `attachment` or `analysis`
    /// in place of `dialog` or beside it (core-05, sections 4.7.2 to
    /// 4.7.5): one of the four is there, each that is there names entries
    /// of its array, and no entry names itself. A vCon with no `analysis`
    /// or an empty one is sourced.
    Sourced,
    /// An entry lacks that, or `analysis` is not an array.
    Unsourced,
    /// The vCon is encrypted: nothing in it can be read without its key.
    Unreadable,
}

/// Reads `body`, a vCon [`inspect`] has accepted, within the same `limits`,
/// and says whether its `analysis` entries are [`Sourcing::Sourced`]. A
/// signed vCon is judged by the vCon inside its innermost layer; the
/// signatures are not checked.
///
/// # Errors
///
/// The [`Rejection`] `inspect` would give for a body that is too large or
/// too deep, is bad gzip, or is not a vCon of a known form.
pub fn sourcing(body: &[u8], limits: &Limits) -> Result<Sourcing, Rejection> {
    judged(body, limits, Sourcing::Unreadable, analysis::sourcing_of)
}

/// Whether the audio recordings of a vCon say how they were captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Voice {
    /// Every `recording` dialog whose `mediatype` (or `mimetype`) is `audio/*` has a
    /// `voice_signal` object with a non-empty string `codec` and a positive
    /// whole `sampling_rate_hz`. A vCon with no such dialog is specified.
    /// A vCon of 0.5.0 in which a dialog has `voice_signal` also lists
    /// `voice_signal` in `extensions`, as core-05 4.1.3 requires of a
    /// parameter the draft does not define.
    Specified,
    /// An audio recording lacks that, or a vCon of 0.5.0 uses the
    /// convention and does not list it.
    Unspecified,
    /// The vCon is encrypted: nothing in it can be read without its key.
    Unreadable,
}

/// Reads `body`, a vCon [`inspect`] has accepted, within the same `limits`,
/// and says whether its audio recordings are [`Voice::Specified`]. A signed
/// vCon is judged by the vCon inside its innermost layer; the signatures
/// are not checked.
///
/// # Errors
///
/// The [`Rejection`] [`sourcing`] gives.
pub fn voice(body: &[u8], limits: &Limits) -> Result<Voice, Rejection> {
    judged(body, limits, Voice::Unreadable, voice::voice_of)
}

/// Reads `body`, a vCon [`inspect`] has accepted as `version`
/// ([`Inspection::version`]), within the same `limits`, and lists the
/// files it refers to by `url` ([`crate::external::references`]): of
/// the unsigned vCon, or of the vCon inside the innermost layer of a
/// signed one. `None` for an encrypted vCon, which cannot be read.
///
/// # Errors
///
/// The [`Rejection`] [`sourcing`] gives.
pub fn references(
    body: &[u8],
    limits: &Limits,
    version: Version,
) -> Result<Option<Vec<crate::external::Reference>>, Rejection> {
    judged(body, limits, None, |vcon| {
        Some(crate::external::references(vcon, version))
    })
}

/// Reads `body` as `inspect` does and gives what `judge` says of the
/// unsigned vCon, or of the innermost one of a signed vCon, or
/// `unreadable` for an encrypted one.
fn judged<T>(
    body: &[u8],
    limits: &Limits,
    unreadable: T,
    judge: impl Fn(&serde_json::Map<String, serde_json::Value>) -> T,
) -> Result<T, Rejection> {
    let (inflated, gzip) = gzip::inflate(body, None, limits.inflated)?;
    let (object, mut budget) = outermost(&inflated, gzip, limits)?;
    Ok(match form::stored_form_of(&object)? {
        Form::Unsigned => judge(&object),
        Form::Signed => judge(&signed::stored_vcon(&object, &mut budget)?),
        Form::Encrypted => unreadable,
    })
}

/// Why a received body cannot be stored as a vCon.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Rejection {
    /// Inflating a gzip body passed the configured limit.
    TooLarge,
    /// The values of the body would take more than [`MAX_JSON_MEMORY`] once
    /// parsed. None was.
    TooManyValues,
    /// The body nests deeper than [`MAX_SIGNED_LAYERS`] signed layers, or a
    /// JSON text in it deeper than [`MAX_JSON_DEPTH`].
    TooDeep,
    /// The body is marked as gzip but is not a valid gzip stream.
    BadGzip,
    /// The body is not exactly one JSON object.
    NotJson,
    /// An object in the body repeats a member name.
    DuplicateKey,
    /// The body has the members of more than one form.
    AmbiguousForm,
    /// The body has the members of no form.
    NoForm,
    /// The vCon has no uuid.
    MissingUuid,
    /// The uuid is not a string in RFC 9562 text form.
    BadUuid,
    /// The vCon has no created_at.
    MissingCreatedAt,
    /// A signed vCon's payload cannot be read as a vCon, signed or unsigned.
    BadPayload,
    /// A `uuid` in a JWS header differs from the uuid of the signed vCon.
    UuidMismatch,
    /// `critical` or `must_support` is not an array of strings.
    BadCritical,
    /// `critical` or `must_support` names extensions this server does not
    /// support; they are listed in order of first appearance.
    UnsupportedCritical(Vec<String>),
    /// `signatures` of a signed vCon is not an array of one Signature Object
    /// or more, or one of them lacks `header` or `signature`, or a member of
    /// one is not of its type: `header` an object, `signature` base64url,
    /// `protected` base64url of a JSON object, `alg` a string. Or the
    /// `protected` member is not as the vCon's version asks: absent from a
    /// signature of a 0.4.0 vCon, or there for an empty protected header in
    /// a 0.5.0 one.
    BadJws,
    /// A signed layer has this many signatures, more than
    /// [`MAX_SIGNATURES`]. None of them was read.
    TooManySignatures(usize),
    /// An encrypted vCon lacks `unprotected`, `recipients`, `iv`,
    /// `ciphertext` or `tag`, or a member of it is not of its type:
    /// `unprotected` and a recipient's `header` objects, `recipients` an
    /// array of one object or more, `protected` base64url of a JSON object
    /// with a member, `alg` and `enc` strings, the others base64url.
    BadJwe,
    /// An encrypted vCon has this many recipients, more than
    /// [`MAX_RECIPIENTS`]. None of them was read.
    TooManyRecipients(usize),
    /// `alg` is in neither header of a signature; or, in an encrypted vCon,
    /// `enc` is in neither the protected header nor `unprotected`, or `alg`
    /// in neither of those nor in the `header` of each recipient.
    MissingAlgorithm,
    /// The `alg` of a signature of a 0.5.0 vCon is `none`, in any case of
    /// its letters.
    AlgNone,
    /// A header parameter is in both the protected header and the `header`
    /// of a signature: with two values, or, for a 0.5.0 vCon, at all. Or, in
    /// an encrypted vCon, it is in more than one of the protected header,
    /// `unprotected` and a recipient's `header`, with one value or with two.
    RepeatedHeaderParameter,
    /// The `header` of a signature has neither `x5c` nor `x5u`.
    MissingChain,
    /// An `x5c` is not an array of one base64 string or more, or an `x5u` is
    /// not an https URL.
    BadChain,
    /// The vCon breaks a rule of the version of the syntax it names, other
    /// than the ones the refusals above name.
    Rule(Violation),
}

impl Rejection {
    /// The refusal's name in lower case with hyphens, such as `no-form`:
    /// the last part of the problem type vcon-server answers with.
    ///
    /// ```
    /// assert_eq!(vcon::read::Rejection::NoForm.slug(), "no-form", "the problem type's name");
    /// ```
    #[must_use]
    pub const fn slug(&self) -> &'static str {
        match self {
            Rejection::TooLarge | Rejection::TooManyValues => "too-large",
            Rejection::TooDeep => "too-deep",
            Rejection::BadGzip => "bad-gzip",
            Rejection::NotJson => "not-json",
            Rejection::DuplicateKey => "duplicate-member",
            Rejection::AmbiguousForm => "ambiguous-form",
            Rejection::NoForm => "no-form",
            Rejection::MissingUuid => Kind::MissingUuid.slug(),
            Rejection::BadUuid => Kind::BadUuid.slug(),
            Rejection::MissingCreatedAt => Kind::MissingCreatedAt.slug(),
            Rejection::BadPayload => "bad-payload",
            Rejection::UuidMismatch => "uuid-mismatch",
            Rejection::BadCritical => Kind::BadCritical.slug(),
            Rejection::UnsupportedCritical(_) => Kind::UnsupportedExtension.slug(),
            Rejection::BadJws | Rejection::TooManySignatures(_) => "bad-jws",
            Rejection::BadJwe | Rejection::TooManyRecipients(_) => "bad-jwe",
            Rejection::MissingAlgorithm => "missing-algorithm",
            Rejection::AlgNone => "alg-none",
            Rejection::RepeatedHeaderParameter => "repeated-header-parameter",
            Rejection::MissingChain => "missing-chain",
            Rejection::BadChain => "bad-chain",
            Rejection::Rule(broken) => broken.kind.slug(),
        }
    }

    /// One line that says what is wrong, for a person: the title of the
    /// problem vcon-server answers with. It repeats nothing of the body.
    #[must_use]
    pub const fn title(&self) -> &'static str {
        match self {
            Rejection::TooLarge | Rejection::TooManyValues => "The body is over the size limit",
            Rejection::TooDeep => "The body nests too deeply",
            Rejection::BadGzip => "The body is marked gzip but is not",
            Rejection::NotJson => "The body is not one JSON object",
            Rejection::DuplicateKey => "An object repeats a member",
            Rejection::AmbiguousForm => "The body is in more than one vCon form",
            Rejection::NoForm => "The body is in no vCon form",
            Rejection::MissingUuid => Kind::MissingUuid.title(),
            Rejection::BadUuid => Kind::BadUuid.title(),
            Rejection::MissingCreatedAt => Kind::MissingCreatedAt.title(),
            Rejection::BadPayload => "The signed payload cannot be read",
            Rejection::UuidMismatch => "A signature names another uuid",
            Rejection::BadCritical => Kind::BadCritical.title(),
            Rejection::UnsupportedCritical(_) => Kind::UnsupportedExtension.title(),
            Rejection::BadJws | Rejection::TooManySignatures(_) => {
                "A signature lacks a member or has a malformed one"
            }
            Rejection::BadJwe | Rejection::TooManyRecipients(_) => {
                "The encrypted vCon lacks a member or has a malformed one"
            }
            Rejection::MissingAlgorithm => "No header names alg or enc",
            Rejection::AlgNone => "A signature's alg is none",
            Rejection::RepeatedHeaderParameter => "A header parameter is in two headers",
            Rejection::MissingChain => "A signature has no x5c or x5u",
            Rejection::BadChain => "An x5c or x5u is malformed",
            Rejection::Rule(broken) => broken.kind.title(),
        }
    }

    /// What more there is to say than the [`title`](Rejection::title): the
    /// number found and the limit it passes, or what the broken rule asks.
    /// The `detail` of the problem vcon-server answers with. It repeats
    /// nothing of the body.
    ///
    /// ```
    /// let refused = vcon::read::Rejection::TooManySignatures(17);
    /// assert_eq!(
    ///     refused.detail().as_deref(),
    ///     Some("A signed layer has 17 signatures, and at most 16 are taken."),
    ///     "the number and the limit"
    /// );
    /// ```
    #[must_use]
    pub fn detail(&self) -> Option<Cow<'static, str>> {
        match self {
            Rejection::TooManyValues => Some(Cow::Borrowed(TOO_MANY_VALUES)),
            Rejection::TooManySignatures(count) => Some(Cow::Owned(format!(
                "A signed layer has {count} signatures, and at most {MAX_SIGNATURES} are taken."
            ))),
            Rejection::TooManyRecipients(count) => Some(Cow::Owned(format!(
                "The encrypted vCon has {count} recipients, and at most {MAX_RECIPIENTS} are \
                 taken."
            ))),
            Rejection::Rule(broken) => {
                rules::stated(broken.version, broken.rule).map(Cow::Borrowed)
            }
            _ => None,
        }
    }
}

/// The detail of [`Rejection::TooManyValues`].
const TOO_MANY_VALUES: &str = "The JSON of the body has so many small values that it would take \
                               more than 64 MiB of memory.";
const _: () = assert!(MAX_JSON_MEMORY == 64 << 20, "TOO_MANY_VALUES says it");

#[cfg(test)]
mod tests {
    use std::io::Write;

    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use serde_json::{Value, json};

    use super::*;

    // Here, not in tests/inspect.rs: Rejection is #[non_exhaustive], so
    // only a match inside the crate can leave out the catch-all arm.
    const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
    const LIMITS: Limits = Limits::new(1 << 20);
    /// An `x5u` that is not over https.
    const NOT_HTTPS: &str = "http://example.com/chain.pem";

    fn gz(bytes: &[u8]) -> Vec<u8> {
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(bytes).expect("compress");
        e.finish().expect("finish")
    }

    fn b64(bytes: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }

    fn unsigned() -> Value {
        json!({"vcon": "0.4.0", "uuid": ID, "created_at": "2026-10-23T00:00:00Z", "parties": []})
    }

    fn run(body: &[u8]) -> Result<(Form, bool, Uuid), Rejection> {
        inspect(body, None, &LIMITS, &BTreeSet::new()).map(|i| (i.form, i.gzip, i.uuid))
    }

    /// A body `inspect` refuses with `rejection`. The match has no catch-all
    /// arm, so a new Rejection fails to compile here until it has a body.
    fn refused_as(rejection: &Rejection) -> Vec<u8> {
        match rejection {
            Rejection::TooLarge => gz(&vec![b' '; (LIMITS.inflated + 1) as usize]),
            // 100,000 objects of one member, in 700,000 bytes.
            Rejection::TooManyValues => gz(&many_values(100_000)),
            Rejection::TooDeep => format!(
                "{}{}",
                "[".repeat(MAX_JSON_DEPTH + 1),
                "]".repeat(MAX_JSON_DEPTH + 1)
            )
            .into_bytes(),
            Rejection::BadGzip => vec![0x1f, 0x8b, 0],
            Rejection::NotJson => b"[]".to_vec(),
            Rejection::DuplicateKey => br#"{"uuid": "a", "uuid": "b"}"#.to_vec(),
            Rejection::AmbiguousForm => {
                br#"{"payload": "", "signatures": [], "ciphertext": "", "recipients": []}"#.to_vec()
            }
            Rejection::NoForm => b"{}".to_vec(),
            Rejection::MissingUuid => br#"{"vcon": "0.5.0", "parties": []}"#.to_vec(),
            Rejection::BadUuid => br#"{"vcon": "0.5.0", "uuid": "x", "parties": []}"#.to_vec(),
            Rejection::MissingCreatedAt => {
                format!(r#"{{"vcon": "0.5.0", "uuid": "{ID}", "parties": []}}"#).into_bytes()
            }
            Rejection::BadPayload => jws("%", &json!({"alg": "RS256", "x5c": ["Yw=="]})),
            Rejection::UuidMismatch => jws(
                &b64(json!({
                    "vcon": "0.5.0",
                    "uuid": ID,
                    "created_at": "2026-10-23T00:00:00Z",
                    "parties": []
                })
                .to_string()
                .as_bytes()),
                &json!({
                    "alg": "RS256",
                    "x5c": ["Yw=="],
                    "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc47"
                }),
            ),
            Rejection::BadCritical => {
                let mut vcon = unsigned();
                vcon["critical"] = json!(1);
                vcon.to_string().into_bytes()
            }
            Rejection::UnsupportedCritical(names) => {
                let mut vcon = unsigned();
                vcon["critical"] = json!(names);
                vcon.to_string().into_bytes()
            }
            Rejection::Rule(_) => {
                let mut vcon = unsigned();
                vcon["vcon"] = json!("0.5.0");
                vcon["created_at"] = json!("yesterday");
                vcon.to_string().into_bytes()
            }
            Rejection::BadJws => br#"{"payload": "", "signatures": []}"#.to_vec(),
            Rejection::BadJwe => br#"{"ciphertext": "", "recipients": []}"#.to_vec(),
            Rejection::TooManySignatures(count) => {
                json!({"payload": "", "signatures": vec![json!({}); *count]})
                    .to_string()
                    .into_bytes()
            }
            Rejection::TooManyRecipients(count) => json!({
                "unprotected": {}, "iv": "AA", "ciphertext": "AA", "tag": "AA",
                "recipients": vec![json!({}); *count]
            })
            .to_string()
            .into_bytes(),
            Rejection::MissingAlgorithm => jws(&signed_payload(), &json!({"x5c": ["Yw=="]})),
            Rejection::AlgNone => jws(&signed_payload(), &json!({"alg": "none", "x5c": ["Yw=="]})),
            Rejection::RepeatedHeaderParameter => json!({
                "payload": signed_payload(),
                "signatures": [{
                    "header": {"alg": "RS256", "x5c": ["Yw=="]},
                    "protected": b64(br#"{"alg":"ES256"}"#),
                    "signature": "cw"
                }]
            })
            .to_string()
            .into_bytes(),
            Rejection::MissingChain => jws(&signed_payload(), &json!({"alg": "RS256"})),
            Rejection::BadChain => jws(
                &signed_payload(),
                &json!({"alg": "RS256", "x5u": NOT_HTTPS}),
            ),
        }
    }

    /// An unsigned vCon with `count` objects of one member.
    fn many_values(count: usize) -> Vec<u8> {
        let mut vcon = unsigned();
        vcon["x_many"] = json!(vec![json!({"": 0}); count]);
        vcon.to_string().into_bytes()
    }

    /// The layers of a signed vCon share one bound, so that not each of them
    /// may take all of it.
    #[test]
    fn the_values_of_all_signed_layers_are_counted_together() {
        let half = many_values(50_000);
        assert_eq!(
            run(&half).map(|(form, ..)| form),
            Ok(Form::Unsigned),
            "one half"
        );
        let mut outer: Value =
            serde_json::from_slice(&jws(&b64(&half), &json!({"alg": "RS256", "x5c": ["Yw=="]})))
                .expect("JSON");
        outer["signatures"][0]["protected"] = json!("");
        assert_eq!(
            run(outer.to_string().as_bytes()).map(|(form, ..)| form),
            Ok(Form::Signed),
            "one half, signed"
        );
        outer["more"] = json!(vec![json!({"": 0}); 50_000]);
        assert_eq!(
            run(outer.to_string().as_bytes()),
            Err(Rejection::TooManyValues),
            "two halves"
        );
    }

    /// The payload of a JWS that holds `unsigned()`.
    fn signed_payload() -> String {
        b64(unsigned().to_string().as_bytes())
    }

    /// A JWS with this payload and one signature under `header`.
    fn jws(payload: &str, header: &Value) -> Vec<u8> {
        json!({"payload": payload, "signatures": [{"header": header, "signature": "cw"}]})
            .to_string()
            .into_bytes()
    }

    /// A body stored before a limit was set is told by `inspect_stored`,
    /// and what tells one form from another holds for it all the same.
    #[test]
    fn a_stored_body_is_read_past_the_limits_of_today() {
        let id: Uuid = ID.parse().expect("a uuid");
        let mut unversioned = unsigned();
        unversioned
            .as_object_mut()
            .expect("an object")
            .remove("vcon");
        let mut of_five = unsigned();
        of_five["vcon"] = json!("0.5.0");
        let signed = |vcon: &Value, signatures: usize| {
            json!({
                "payload": b64(vcon.to_string().as_bytes()),
                "signatures": vec![json!({}); signatures],
            })
        };
        let encrypted = |recipients: usize| {
            json!({
                "unprotected": {"uuid": ID},
                "iv": "AA", "ciphertext": "AA", "tag": "AA",
                "recipients": vec![json!({}); recipients],
            })
        };
        let cases = [
            (unsigned(), Form::Unsigned, Version::V0_4_0),
            (unversioned.clone(), Form::Unsigned, Version::V0_4_0),
            (of_five.clone(), Form::Unsigned, Version::V0_5_0),
            (
                signed(&unversioned, MAX_SIGNATURES + 1),
                Form::Signed,
                Version::V0_4_0,
            ),
            (
                signed(&of_five, MAX_SIGNATURES + 1),
                Form::Signed,
                Version::V0_5_0,
            ),
            (
                encrypted(MAX_RECIPIENTS + 1),
                Form::Encrypted,
                Version::V0_5_0,
            ),
        ];
        for (body, form, version) in cases {
            let body = body.to_string();
            for (gzip, bytes) in [
                (false, body.as_bytes().to_vec()),
                (true, gz(body.as_bytes())),
            ] {
                let told = inspect_stored(&bytes, &LIMITS).expect("a stored vCon is told");
                assert_eq!(
                    (told.form, told.gzip, told.uuid, told.version),
                    (form, gzip, id, version),
                    "{form:?}, gzip {gzip}"
                );
            }
        }
        for (body, rejection) in [
            (b"{}".to_vec(), Rejection::NoForm),
            (b"[]".to_vec(), Rejection::NotJson),
            (
                gz(&vec![b' '; (LIMITS.inflated + 1) as usize]),
                Rejection::TooLarge,
            ),
        ] {
            assert_eq!(
                inspect_stored(&body, &LIMITS).map(|told| told.form),
                Err(rejection),
                "what is no vCon, or too large to read, is still refused"
            );
        }
    }

    #[test]
    fn every_rejection_is_reachable() {
        // Every variant, each once; refused_as names each of them too.
        let every = [
            Rejection::TooLarge,
            Rejection::TooManyValues,
            Rejection::TooDeep,
            Rejection::BadGzip,
            Rejection::NotJson,
            Rejection::DuplicateKey,
            Rejection::AmbiguousForm,
            Rejection::NoForm,
            Rejection::MissingUuid,
            Rejection::BadUuid,
            Rejection::MissingCreatedAt,
            Rejection::BadPayload,
            Rejection::UuidMismatch,
            Rejection::BadCritical,
            Rejection::UnsupportedCritical(vec!["x".to_owned()]),
            Rejection::BadJws,
            Rejection::BadJwe,
            Rejection::TooManySignatures(MAX_SIGNATURES + 1),
            Rejection::TooManyRecipients(MAX_RECIPIENTS + 1),
            Rejection::MissingAlgorithm,
            Rejection::AlgNone,
            Rejection::RepeatedHeaderParameter,
            Rejection::MissingChain,
            Rejection::BadChain,
            Rejection::Rule(Violation {
                rule: "4.1.5-date",
                version: rules::Version::V0_5_0,
                kind: rules::Kind::Date,
                at: rules::Location::top("created_at"),
            }),
        ];
        for rejection in every {
            assert_eq!(
                run(&refused_as(&rejection)),
                Err(rejection.clone()),
                "refused_as gives a body that only this rejection fits"
            );
        }
    }

    /// What vcon-server answers with, and vcon-client prints.
    #[test]
    fn a_rejection_says_what_is_wrong_and_the_limit_or_the_rule() {
        let rule = &rules::rules(Version::V0_5_0)[0];
        let broken = Violation {
            rule: rule.id(),
            version: Version::V0_5_0,
            kind: Kind::Date,
            at: Location::top("created_at"),
        };
        for (rejection, title, detail) in [
            (Rejection::TooLarge, "size limit", None),
            (Rejection::NotJson, "JSON", None),
            (Rejection::TooManyValues, "size limit", Some("64 MiB")),
            (
                Rejection::TooManyRecipients(65),
                "encrypted",
                Some("65 recipients, and at most 64"),
            ),
            (Rejection::Rule(broken), "date", Some(rule.text())),
        ] {
            assert!(
                rejection.title().contains(title),
                "{rejection:?}: {}",
                rejection.title()
            );
            let said = rejection.detail();
            assert!(
                match detail {
                    None => said.is_none(),
                    Some(part) => said.as_deref().is_some_and(|said| said.contains(part)),
                },
                "{rejection:?}: {said:?}"
            );
        }
    }
}
