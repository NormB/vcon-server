// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rules an unsigned vCon keeps, by the version it is written in.
//!
//! A vCon says its version in its `vcon` member: `"0.5.0"` is the syntax of
//! draft-ietf-vcon-vcon-core-05 and `"0.4.0"` that of
//! draft-ietf-vcon-vcon-core-04. [`rules`] lists what each draft requires of
//! an unsigned vCon, one [`Rule`] for each statement, and [`check`] holds a
//! vCon to the rules of the version it names:
//!
//! - `"vcon": "0.5.0"`: the rules of core-05;
//! - `"vcon": "0.4.0"`: the rules of core-04;
//! - no `vcon` member: refused for rule `4.1.1-present` of core-05, unless
//!   the caller allows it ([`Allow::unversioned`]); then it is taken when
//!   it keeps the rules of either version;
//! - any other `vcon`: refused.
//!
//! Beside the rules, what the draft asks with SHOULD of a 0.5.0 vCon is
//! checked too ([`advice`]): a vCon that leaves one out is not refused,
//! and [`check_allowing`] answers each as a warning.
//!
//! A rule's id is the section of its draft and a word, such as
//! `4.3.8-button`. The ids of core-05 are those of the Lean model in
//! `formal/lean` of the vcon-server repository, which states the same rules
//! apart from this code; `tests/lean_oracle.rs` compares the two on a few
//! thousand vCons. Rules the model does not have are those on the syntax of
//! a string (a date, a uuid, a media type, a content hash, a URL), on
//! inline and external content, on the members of a party, and on
//! `redacted_strings` and the members of a redacted segment.
//!
//! Where a draft can be read two ways the stricter reading is taken. The
//! text of each such rule says so.
//!
//! ```
//! use std::collections::BTreeSet;
//!
//! use serde_json::{Value, json};
//! use vcon::rules::{Version, check};
//!
//! let vcon = json!({
//!     "vcon": "0.5.0",
//!     "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
//!     "created_at": "2026-10-23T12:00:00Z",
//!     "parties": [{"name": "Alice"}],
//!     "sessions": [{"parties": [0]}],
//!     "events": [{"type": "join", "time": "2026-10-23T12:00:00Z", "sessions": 0}]
//! });
//! let Value::Object(vcon) = vcon else { unreachable!() };
//! let broken = check(&vcon, &BTreeSet::new()).expect_err("a join event names its party");
//! // `check` relaxes no rule; `check_allowing` may.
//! assert_eq!(broken.rule, "4.3.4-party", "the rule is named by section 4.3.4");
//! assert_eq!(broken.version, Version::V0_5_0, "the vCon says it is 0.5.0");
//! assert_eq!(broken.at.to_string(), "/events/0/party", "a JSON pointer to the member");
//! ```
//!
//! A vCon with no `vcon` member is refused unless the caller allows it:
//!
//! ```
//! use std::collections::BTreeSet;
//!
//! use serde_json::{Value, json};
//! use vcon::rules::{Allow, Version, check, check_allowing};
//!
//! let vcon = json!({
//!     "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
//!     "created_at": "2026-10-23T12:00:00Z",
//!     "parties": [{"name": "Alice", "validation": "none"}]
//! });
//! let Value::Object(vcon) = vcon else { unreachable!() };
//! let none = BTreeSet::new();
//! assert_eq!(check(&vcon, &none).expect_err("no vcon").rule, "4.1.1-present", "refused");
//! let allow = Allow::default().with_unversioned(true);
//! let taken = check_allowing(&vcon, &none, allow).expect("allowed");
//! assert_eq!(taken.version, Version::V0_4_0, "it keeps the rules of 0.4.0");
//! ```

use std::collections::BTreeSet;
use std::fmt;

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::critical::check_critical;
use crate::identity::parse_uuid_text;
use crate::read::Rejection;

mod checks;
mod core04;
mod core05;
#[cfg(test)]
mod tests;

/// A version of the vCon syntax, as the `vcon` member names it. A later
/// release may add one, so a `match` on it outside this crate needs a
/// wildcard arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Version {
    /// `"0.4.0"`: draft-ietf-vcon-vcon-core-04.
    V0_4_0,
    /// `"0.5.0"`: draft-ietf-vcon-vcon-core-05.
    V0_5_0,
}

impl Version {
    /// The value of the `vcon` member: `0.4.0` or `0.5.0`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Version::V0_4_0 => "0.4.0",
            Version::V0_5_0 => "0.5.0",
        }
    }

    /// The name of the Internet-Draft that defines the version.
    #[must_use]
    pub const fn draft(self) -> &'static str {
        match self {
            Version::V0_4_0 => "draft-ietf-vcon-vcon-core-04",
            Version::V0_5_0 => "draft-ietf-vcon-vcon-core-05",
        }
    }
}

impl Version {
    /// The version whose syntax a vCon that is already stored is read in:
    /// the one its `vcon` member names, and for a vCon that names neither
    /// 0.5.0 when it has a top-level member only 0.5.0 defines (`sessions`,
    /// `events`, `redacted_from`, `amended_from`, `redacted_strings`) and
    /// 0.4.0 otherwise. `named` is the text of the `vcon` member, and `has`
    /// says whether the vCon has a top-level member of a name.
    ///
    /// A stored vCon is not checked again, so this refuses nothing: it
    /// tells a caller which draft's member names to read and to write.
    ///
    /// ```
    /// use vcon::rules::Version;
    ///
    /// let none = |_: &str| false;
    /// assert_eq!(Version::of_stored(Some("0.5.0"), none), Version::V0_5_0, "as it says");
    /// assert_eq!(Version::of_stored(Some("0.4.0"), |_| true), Version::V0_4_0, "as it says");
    /// let sessions = |name: &str| name == "sessions";
    /// assert_eq!(Version::of_stored(None, sessions), Version::V0_5_0, "a member of 0.5.0");
    /// assert_eq!(Version::of_stored(None, none), Version::V0_4_0, "nothing of 0.5.0");
    /// ```
    #[must_use]
    pub fn of_stored(named: Option<&str>, has: impl Fn(&str) -> bool) -> Version {
        match named {
            Some("0.5.0") => Version::V0_5_0,
            Some("0.4.0") => Version::V0_4_0,
            _ if ONLY_IN_0_5_0.iter().any(|name| has(name)) => Version::V0_5_0,
            _ => Version::V0_4_0,
        }
    }
}

/// [`Version::of_stored`] of a vCon held as a JSON object.
#[must_use]
pub fn stored_version(vcon: &Map<String, Value>) -> Version {
    Version::of_stored(vcon.get("vcon").and_then(Value::as_str), |name| {
        vcon.contains_key(name)
    })
}

/// Writes [`Version::as_str`].
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What kind of fault a rule finds: the rules of one kind are answered with
/// one problem type by a server. A later release may add a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// `vcon` is missing where it is required, or names no version this
    /// crate reads.
    Version,
    /// The vCon has no `uuid`.
    MissingUuid,
    /// `uuid` is not a string in RFC 9562 text form.
    BadUuid,
    /// `critical` or `must_support` is not an array of strings.
    BadCritical,
    /// `critical` or `must_support` names an extension the reader does not
    /// support.
    UnsupportedExtension,
    /// The vCon has no `created_at`.
    MissingCreatedAt,
    /// `extensions` is not an array of strings, or does not list a name
    /// that `critical` or a value of the vCon needs it to list.
    Extensions,
    /// A date is not a string in the form of RFC 3339.
    Date,
    /// A member is not of the JSON type its draft gives it.
    MemberType,
    /// The link to the prior vCon (`redacted_from`, `amended_from`, and in
    /// 0.4.0 `redacted`, `amended`) is not well formed.
    PriorVersion,
    /// A member or a type is one the vCon's version does not have.
    NotInVersion,
    /// A dialog or an event is there and no session is.
    MissingSession,
    /// An index is not a whole number, or names no element of its array.
    Index,
    /// A Session Object or a Session_Reference Object is not well formed.
    Session,
    /// An Event Object is not well formed.
    Event,
    /// A Party Object is not well formed.
    Party,
    /// A Dialog Object is not well formed.
    Dialog,
    /// An Attachment Object is not well formed.
    Attachment,
    /// An Analysis Object is not well formed.
    Analysis,
    /// Inline content (`body`, `encoding`) or external content (`url`,
    /// `content_hash`) is not well formed.
    Content,
    /// A `mediatype` is not a type, a slash and a subtype.
    Mediatype,
    /// `redacted_strings` is not an array of well-formed Redacted_string
    /// Objects, each with a `ref` of its own from 1 to 99999.
    RedactedString,
}

impl Kind {
    /// Every kind there is.
    pub const ALL: [Kind; 22] = [
        Kind::Version,
        Kind::MissingUuid,
        Kind::BadUuid,
        Kind::BadCritical,
        Kind::UnsupportedExtension,
        Kind::MissingCreatedAt,
        Kind::Extensions,
        Kind::Date,
        Kind::MemberType,
        Kind::PriorVersion,
        Kind::NotInVersion,
        Kind::MissingSession,
        Kind::Index,
        Kind::Session,
        Kind::Event,
        Kind::Party,
        Kind::Dialog,
        Kind::Attachment,
        Kind::Analysis,
        Kind::Content,
        Kind::Mediatype,
        Kind::RedactedString,
    ];

    /// The kind's name in lower case with hyphens, such as `bad-event`:
    /// the last part of the problem type vcon-server answers with.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Kind::Version => "bad-version",
            Kind::MissingUuid => "missing-uuid",
            Kind::BadUuid => "bad-uuid",
            Kind::BadCritical => "bad-critical",
            Kind::UnsupportedExtension => "unsupported-extension",
            Kind::MissingCreatedAt => "missing-created-at",
            Kind::Extensions => "bad-extensions",
            Kind::Date => "bad-date",
            Kind::MemberType => "bad-member-type",
            Kind::PriorVersion => "bad-prior-version",
            Kind::NotInVersion => "not-in-version",
            Kind::MissingSession => "missing-session",
            Kind::Index => "bad-index",
            Kind::Session => "bad-session",
            Kind::Event => "bad-event",
            Kind::Party => "bad-party",
            Kind::Dialog => "bad-dialog",
            Kind::Attachment => "bad-attachment",
            Kind::Analysis => "bad-analysis",
            Kind::Content => "bad-content",
            Kind::Mediatype => "bad-mediatype",
            Kind::RedactedString => "bad-redacted-string",
        }
    }

    /// One line that says what is wrong, for a person.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Kind::Version => "The vcon member is missing, or is neither 0.4.0 nor 0.5.0",
            Kind::MissingUuid => "The vCon has no uuid",
            Kind::BadUuid => "The uuid is not in RFC 9562 text form",
            Kind::BadCritical => "critical or must_support is not a list of names",
            Kind::UnsupportedExtension => "An extension the vCon needs is not supported",
            Kind::MissingCreatedAt => "The vCon has no created_at",
            Kind::Extensions => "extensions does not list what the vCon uses",
            Kind::Date => "A date is not an RFC 3339 date and time",
            Kind::MemberType => "A member is not of the type its draft gives it",
            Kind::PriorVersion => "The link to the prior vCon is not well formed",
            Kind::NotInVersion => "A member or a type is not of the vCon's version",
            Kind::MissingSession => "A dialog or an event has no session",
            Kind::Index => "An index names no element of its array",
            Kind::Session => "A session is not well formed",
            Kind::Event => "An event is not well formed",
            Kind::Party => "A party is not well formed",
            Kind::Dialog => "A dialog is not well formed",
            Kind::Attachment => "An attachment is not well formed",
            Kind::Analysis => "An analysis is not well formed",
            Kind::Content => "Inline or external content is not well formed",
            Kind::Mediatype => "A mediatype is not a type and a subtype",
            Kind::RedactedString => "A redacted string is not well formed",
        }
    }
}

/// Where in a vCon a rule is broken: a JSON Pointer (RFC 6901) such as
/// `/events/0/party`, written by `Display`. It names the member that is
/// wrong, or the member that is missing. The pointer of a rule on the vCon
/// as a whole is the empty string. Every member name in it is one a draft
/// defines, so it repeats nothing of the vCon's content.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Location {
    /// The pointer's text, held in place so that a refusal allocates
    /// nothing and stays small enough to return by value.
    text: [u8; Location::ROOM],
    len: u8,
}

impl Default for Location {
    fn default() -> Location {
        Location::root()
    }
}

impl Location {
    /// The bytes a pointer may take. The longest a rule writes has the
    /// shape of `/dialog/0/session_id/1/0/local`, under 60 bytes when each
    /// index has ten digits; a pointer past the room is cut, which takes
    /// an array of more elements than a vCon of a terabyte holds.
    const ROOM: usize = 63;

    /// The vCon itself.
    const fn root() -> Location {
        Location {
            text: [0; Location::ROOM],
            len: 0,
        }
    }

    /// The top-level member `name`.
    pub(crate) const fn top(name: &'static str) -> Location {
        Location::root().key(name)
    }

    /// Element `index` of the top-level array `name`.
    pub(crate) const fn element(name: &'static str, index: usize) -> Location {
        Location::top(name).index(index)
    }

    /// This place's member `name`.
    pub(crate) const fn key(self, name: &'static str) -> Location {
        self.push(b"/").push(name.as_bytes())
    }

    /// This place's element `index`.
    pub(crate) const fn index(self, index: usize) -> Location {
        // The decimal digits of a usize: at most twenty.
        let mut digits = [b'0'; 20];
        let mut first = digits.len();
        let mut left = index;
        loop {
            first -= 1;
            digits[first] = b"0123456789"[left % 10];
            left /= 10;
            if left == 0 {
                break;
            }
        }
        self.push(b"/").push(digits.split_at(first).1)
    }

    const fn push(mut self, bytes: &[u8]) -> Location {
        let mut next = 0;
        while next < bytes.len() && (self.len as usize) < Location::ROOM {
            self.text[self.len as usize] = bytes[next];
            self.len += 1;
            next += 1;
        }
        self
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Member names of the drafts and digits: ASCII.
        let text = &self.text[..usize::from(self.len)];
        f.write_str(std::str::from_utf8(text).unwrap_or_default())
    }
}

impl fmt::Debug for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Location(\"{self}\")")
    }
}

/// A rule a vCon breaks, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Violation {
    /// The id of the rule, such as `4.3.8-button`: the section of the
    /// draft that states it, and a word.
    pub rule: &'static str,
    /// The version whose rule it is. A vCon with no `vcon` member that
    /// breaks rules of both versions is given the rule of 0.5.0 when it has
    /// a member only 0.5.0 defines, and the rule of 0.4.0 otherwise.
    pub version: Version,
    /// The kind of fault.
    pub kind: Kind,
    /// Where the vCon breaks it.
    pub at: Location,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Violation {
            rule, version, at, ..
        } = self;
        write!(f, "rule {rule} of {} at \"{at}\"", version.draft())
    }
}

impl std::error::Error for Violation {}

/// What a rule reads: the unsigned vCon and the extension names the reader
/// supports.
pub(crate) struct Vcon<'a> {
    top: &'a Map<String, Value>,
    supported: &'a BTreeSet<String>,
}

/// An array with no element, for a member that is absent or not an array.
const NO_ITEMS: &[Value] = &[];

impl<'a> Vcon<'a> {
    /// The top-level member `name`.
    fn get(&self, name: &str) -> Option<&'a Value> {
        self.top.get(name)
    }

    /// Whether the vCon has a top-level member `name`.
    fn has(&self, name: &str) -> bool {
        self.top.contains_key(name)
    }

    /// The elements of the top-level array `name`; none when it is absent
    /// or is not an array.
    fn items(&self, name: &str) -> &'a [Value] {
        match self.top.get(name) {
            Some(Value::Array(items)) => items,
            _ => NO_ITEMS,
        }
    }

    /// The names in the top-level array of strings `name`; none when it is
    /// absent or is not an array of strings.
    fn names(&self, name: &str) -> &'a [Value] {
        match self.top.get(name) {
            Some(Value::Array(names)) if names.iter().all(Value::is_string) => names,
            _ => NO_ITEMS,
        }
    }
}

/// What a rule answers: where the vCon breaks it, or `None`.
type Found = Option<Location>;

/// One statement of a draft that an unsigned vCon must keep.
#[non_exhaustive]
pub struct Rule {
    id: &'static str,
    kind: Kind,
    text: &'static str,
    check: fn(&Vcon<'_>) -> Found,
}

impl Rule {
    const fn new(
        id: &'static str,
        kind: Kind,
        text: &'static str,
        check: fn(&Vcon<'_>) -> Found,
    ) -> Rule {
        Rule {
            id,
            kind,
            text,
            check,
        }
    }

    /// The rule's id: the section of its draft that states it, and a word.
    #[must_use]
    pub const fn id(&self) -> &'static str {
        self.id
    }

    /// The kind of fault the rule finds.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// What the rule requires, in one sentence. A stricter reading of an
    /// unclear text is marked as one.
    #[must_use]
    pub const fn text(&self) -> &'static str {
        self.text
    }

    fn broken(&self, vcon: &Vcon<'_>, version: Version) -> Option<Violation> {
        (self.check)(vcon).map(|at| Violation {
            rule: self.id,
            version,
            kind: self.kind,
            at,
        })
    }
}

impl fmt::Debug for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rule")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// The id of the rule that requires the `vcon` member. A vCon without the
/// member, where the caller allows one, is held to every other rule of
/// both versions.
const VERSION_PRESENT: &str = "4.1.1-present";

/// The ids of the rules on a member no draft defines, which
/// [`Allow::unlisted_members`] relaxes.
const UNLISTED: [&str; 2] = ["4.1.3-members", "2.5-member-name"];

/// The rules of core-05 a caller may relax, each for producers written
/// before the rule was checked. A relaxed rule is not refused; a vCon that
/// breaks it is given a warning for it instead. [`Allow::default`] relaxes
/// none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Allow {
    /// A vCon with no `vcon` member (rule `4.1.1-present`) is taken when it
    /// keeps the rules of 0.5.0 or of 0.4.0.
    pub unversioned: bool,
    /// A member no draft defines is taken while `extensions` lists no
    /// extension (rule `4.1.3-members`), and whatever its name (rule
    /// `2.5-member-name`).
    pub unlisted_members: bool,
}

impl Allow {
    /// These, with [`Allow::unversioned`] set to `on`.
    #[must_use]
    pub const fn with_unversioned(mut self, on: bool) -> Allow {
        self.unversioned = on;
        self
    }

    /// These, with [`Allow::unlisted_members`] set to `on`.
    #[must_use]
    pub const fn with_unlisted_members(mut self, on: bool) -> Allow {
        self.unlisted_members = on;
        self
    }

    /// Whether the rule `id` is relaxed.
    fn relaxes(self, id: &str) -> bool {
        (self.unversioned && id == VERSION_PRESENT)
            || (self.unlisted_members && UNLISTED.contains(&id))
    }
}

/// What [`check_allowing`] answers for a vCon it takes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Checked {
    /// The version whose rules the vCon keeps.
    pub version: Version,
    /// What the vCon leaves out of what its draft asks with SHOULD
    /// ([`advice`]), and each rule it breaks that the caller relaxed, in
    /// the order of [`rules`] and then of [`advice`]. Each names the first
    /// place the vCon breaks it.
    pub warnings: Vec<Violation>,
}

/// The rules of `version`, in the order of its draft. The first one a vCon
/// breaks is the one [`check`] answers with.
#[must_use]
pub fn rules(version: Version) -> &'static [Rule] {
    match version {
        Version::V0_4_0 => core04::RULES,
        Version::V0_5_0 => core05::RULES,
    }
}

/// What the draft of `version` asks of an unsigned vCon with SHOULD or
/// SHOULD NOT, one [`Rule`] for each statement that can be judged from the
/// vCon alone. A vCon that leaves one out is taken; [`check_allowing`]
/// gives it a warning. Core-04 is superseded, so none of its own is
/// listed.
///
/// One note of this crate is listed with them for both versions, though
/// no draft states it: `4.5.4-channels-unread` (`4.3.4-channels-unread`
/// of core-04), a recording with an inline body in a format whose
/// channels [`crate::media`] cannot count, so that rule `4.5.4-channels`
/// was not checked.
#[must_use]
pub fn advice(version: Version) -> &'static [Rule] {
    match version {
        Version::V0_4_0 => core04::ADVICE,
        Version::V0_5_0 => core05::ADVICE,
    }
}

/// What the rule or the advice `id` of `version` says, in one sentence:
/// from [`rules`], from [`advice`], from the rules on a fetched file
/// ([`crate::external`]), or from what the draft asks of the headers of a
/// signed or encrypted vCon and of a gzipped one with SHOULD.
#[must_use]
pub fn stated(version: Version, id: &str) -> Option<&'static str> {
    rules(version)
        .iter()
        .chain(advice(version))
        .find(|rule| rule.id == id)
        .map(Rule::text)
        .or_else(|| crate::external::stated(version, id))
        .or_else(|| {
            crate::jose::ADVICE
                .iter()
                .find(|(advice, _)| *advice == id)
                .map(|(_, text)| *text)
        })
}

/// Every advice of `version` ([`advice`]) that `vcon` does not follow,
/// each at the first place it is not followed, for a reader that supports
/// the extensions `supported`.
#[must_use]
pub fn advise(
    vcon: &Map<String, Value>,
    version: Version,
    supported: &BTreeSet<String>,
) -> Vec<Violation> {
    let vcon = Vcon {
        top: vcon,
        supported,
    };
    advice(version)
        .iter()
        .filter_map(|rule| rule.broken(&vcon, version))
        .collect()
}

/// Every rule of `version` that `vcon` breaks, in the order of [`rules`],
/// for a reader that supports the extensions `supported`. A vCon that does
/// not say its version breaks the rule that requires `vcon`.
#[must_use]
pub fn violations(
    vcon: &Map<String, Value>,
    version: Version,
    supported: &BTreeSet<String>,
) -> Vec<Violation> {
    let vcon = Vcon {
        top: vcon,
        supported,
    };
    rules(version)
        .iter()
        .filter_map(|rule| rule.broken(&vcon, version))
        .collect()
}

/// The first rule of `version` that `vcon` breaks, leaving out the rules
/// `allow` relaxes.
fn first(vcon: &Vcon<'_>, version: Version, allow: Allow) -> Option<Violation> {
    rules(version)
        .iter()
        .filter(|rule| !allow.relaxes(rule.id))
        .find_map(|rule| rule.broken(vcon, version))
}

/// The warnings of a vCon taken as `version`: the relaxed rules it breaks,
/// then the advice it does not follow.
fn warnings_of(vcon: &Vcon<'_>, version: Version, allow: Allow) -> Vec<Violation> {
    rules(version)
        .iter()
        .filter(|rule| allow.relaxes(rule.id))
        .chain(advice(version))
        .filter_map(|rule| rule.broken(vcon, version))
        .collect()
}

/// The top-level members only 0.5.0 defines. One of them in a vCon that
/// does not say its version shows which draft its writer followed.
const ONLY_IN_0_5_0: [&str; 5] = [
    "sessions",
    "events",
    "redacted_from",
    "amended_from",
    "redacted_strings",
];

/// Holds an unsigned vCon to the rules of the version its `vcon` member
/// names, for a reader that supports the extensions `supported`, relaxing
/// none ([`Allow::default`]), and answers which version's rules it keeps.
///
/// # Errors
///
/// The first rule, in the order of [`rules`], that the vCon breaks. A
/// vCon with no `vcon` member breaks rule `4.1.1-present` of 0.5.0, and
/// one whose `vcon` is neither `"0.4.0"` nor `"0.5.0"` rule `4.1.1-value`.
pub fn check(
    vcon: &Map<String, Value>,
    supported: &BTreeSet<String>,
) -> Result<Version, Violation> {
    check_allowing(vcon, supported, Allow::default()).map(|checked| checked.version)
}

/// [`check`], relaxing the rules `allow` names, and answering with the
/// version the vCon keeps and its warnings ([`Checked`]).
///
/// A vCon with no `vcon` member, where `allow` takes one, is taken when it
/// keeps the rules of either version; it is held to 0.4.0 first, so
/// version 0.4.0 is the answer for one that keeps both.
///
/// # Errors
///
/// The first rule that `allow` does not relax, in the order of [`rules`],
/// that the vCon breaks.
pub fn check_allowing(
    vcon: &Map<String, Value>,
    supported: &BTreeSet<String>,
    allow: Allow,
) -> Result<Checked, Violation> {
    let declared = match vcon.get("vcon") {
        None => None,
        Some(Value::String(version)) if version == Version::V0_4_0.as_str() => {
            Some(Version::V0_4_0)
        }
        // Any other value is judged, and refused, by the rule of 0.5.0.
        Some(_) => Some(Version::V0_5_0),
    };
    let vcon = Vcon {
        top: vcon,
        supported,
    };
    let version = match declared {
        Some(version) => match first(&vcon, version, allow) {
            Some(broken) => return Err(broken),
            None => version,
        },
        None if !allow.unversioned => {
            return Err(Violation {
                rule: VERSION_PRESENT,
                version: Version::V0_5_0,
                kind: Kind::Version,
                at: Location::top("vcon"),
            });
        }
        None => match (
            first(&vcon, Version::V0_4_0, allow),
            first(&vcon, Version::V0_5_0, allow),
        ) {
            (None, _) => Version::V0_4_0,
            (Some(_), None) => Version::V0_5_0,
            (Some(as_0_4_0), Some(as_0_5_0)) => {
                return Err(if ONLY_IN_0_5_0.iter().any(|name| vcon.has(name)) {
                    as_0_5_0
                } else {
                    as_0_4_0
                });
            }
        },
    };
    Ok(Checked {
        version,
        warnings: warnings_of(&vcon, version, allow),
    })
}

/// Whether a vCon that names no version keeps every rule of `version` that
/// `allow` does not relax, for a reader that supports the extensions
/// `supported`.
pub(crate) fn keeps(
    vcon: &Map<String, Value>,
    supported: &BTreeSet<String>,
    version: Version,
    allow: Allow,
) -> bool {
    let vcon = Vcon {
        top: vcon,
        supported,
    };
    first(&vcon, version, allow).is_none()
}

/// The uuid of an unsigned vCon that keeps the rules of its version that
/// `allow` does not relax ([`check_allowing`]), and what that answers, for
/// `inspect`.
///
/// # Errors
///
/// The refusal for the first rule it breaks. The refusals `inspect` had
/// before it checked every rule keep their own names: a missing or
/// malformed `uuid`, a missing `created_at`, and a `critical` or
/// `must_support` that is not a list of names or names an extension
/// `supported` lacks.
pub(crate) fn accept(
    vcon: &Map<String, Value>,
    supported: &BTreeSet<String>,
    allow: Allow,
) -> Result<(Uuid, Checked), Rejection> {
    let checked = match check_allowing(vcon, supported, allow) {
        Ok(checked) => checked,
        Err(broken) => return Err(accept_refusal(vcon, supported, broken)),
    };
    let uuid = match vcon.get("uuid") {
        Some(Value::String(text)) => parse_uuid_text(text)?,
        Some(_) => return Err(Rejection::BadUuid),
        None => return Err(Rejection::MissingUuid),
    };
    Ok((uuid, checked))
}

/// The refusal `accept` gives for the rule `broken`.
fn accept_refusal(
    vcon: &Map<String, Value>,
    supported: &BTreeSet<String>,
    broken: Violation,
) -> Rejection {
    match broken.kind {
        Kind::MissingUuid => Rejection::MissingUuid,
        Kind::BadUuid => Rejection::BadUuid,
        Kind::MissingCreatedAt => Rejection::MissingCreatedAt,
        // The names of the unsupported extensions are part of the
        // refusal; `check_critical` lists them.
        Kind::BadCritical | Kind::UnsupportedExtension => check_critical(vcon, supported)
            .err()
            .unwrap_or(Rejection::BadCritical),
        _ => Rejection::Rule(broken),
    }
}
