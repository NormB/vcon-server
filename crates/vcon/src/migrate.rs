// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Migrates an unsigned 0.4.0 vCon to 0.5.0, as Appendix A.1 of
//! draft-ietf-vcon-vcon-core-05 describes.
//!
//! ```
//! use std::collections::BTreeSet;
//!
//! let old = br#"{
//!     "vcon": "0.4.0",
//!     "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
//!     "created_at": "2026-10-23T00:00:00Z",
//!     "parties": [{"tel": "+1-555-0100"}, {"tel": "+1-555-0101"}],
//!     "dialog": [{"type": "text", "start": "2026-10-23T00:00:00Z",
//!                 "parties": [0, 1], "mediatype": "text/plain",
//!                 "body": "hello", "encoding": "none"}]
//! }"#;
//! let limits = vcon::read::Limits::new(1 << 20);
//! let new = vcon::migrate::to_0_5_0(old, &limits, &BTreeSet::new())?;
//! let new: serde_json::Value = serde_json::from_slice(&new).expect("JSON");
//! assert_eq!(new["vcon"], "0.5.0", "the version of core-05");
//! assert_eq!(new["dialog"][0]["parties"], 0, "a text keeps its sender only");
//! assert_eq!(new["sessions"][1]["parties"][1], 1, "the receiver is in the session");
//! # Ok::<(), vcon::migrate::MigrateError>(())
//! ```
//!
//! Appendix A.1 "does not describe every detail of the migration". Where it
//! leaves a choice open, this module takes the one the Lean model of the
//! draft takes (`formal/lean/VconCore05/Migrate.lean`), which proves that
//! the result keeps the structural rules of 0.5.0, and a test holds this
//! module to write what the model writes on the vectors of
//! `formal/lean/vectors/migrate.jsonl`:
//!
//! - Session 0 references every Dialog Object. Session `i + 1` is the
//!   Session Object of Dialog Object `i`: it takes that dialog's
//!   `originator` and all of its 0.4.0 `parties`. Its `dialog` is the
//!   dialog itself, the `recordings` of a `recording-set`, or nothing for a
//!   `transfer`.
//! - A `transfer` Dialog Object becomes `consultation-start` and
//!   `consultative-transfer` when it has `transfer_target`, `target_dialog`
//!   and `consultation`; `blind-transfer` when it has the first two; and
//!   `transfer-abandoned` otherwise. Its `start` is the `time` of each.
//! - A `party_history` entry keeps `button` only for `keydown` and `keyup`.
//! - Every name in `critical` is added to `extensions`.
//!
//! A vCon the appendix gives no valid image is refused, never written
//! wrong: see [`MigrateError`].

use std::collections::BTreeSet;
use std::fmt;

use serde_json::{Map, Value, json};

use crate::read::{self, Limits, Rejection};
use crate::{Form, form, gzip, write};

type Object = Map<String, Value>;

/// The version this module migrates from.
const FROM: &str = "0.4.0";

/// The names 0.4.0 defines for each object (core-04, section 6.3), less
/// `group`, which 0.5.0 reserves.
const TOP: &[&str] = &[
    "vcon",
    "uuid",
    "extensions",
    "critical",
    "created_at",
    "updated_at",
    "subject",
    "redacted",
    "amended",
    "parties",
    "dialog",
    "analysis",
    "attachments",
];
const PARTY: &[&str] = &[
    "tel",
    "sip",
    "stir",
    "mailto",
    "name",
    "validation",
    "gmlpos",
    "civicaddress",
    "uuid",
    "type",
    "org",
    "dept",
    "did",
];
const DIALOG: &[&str] = &[
    "type",
    "start",
    "duration",
    "parties",
    "originator",
    "mediatype",
    "filename",
    "body",
    "encoding",
    "url",
    "content_hash",
    "disposition",
    "session_id",
    "party_history",
    "transferee",
    "transferor",
    "transfer_target",
    "original",
    "consultation",
    "target_dialog",
    "application",
    "message_id",
    "recordings",
    "recording_set",
];
const DIALOG_TYPES: &[&str] = &[
    "recording",
    "text",
    "transfer",
    "incomplete",
    "recording-set",
];
const HISTORY: &[&str] = &["party", "time", "event", "button"];
const ATTACHMENT: &[&str] = &[
    "purpose",
    "start",
    "party",
    "dialog",
    "mediatype",
    "filename",
    "body",
    "encoding",
    "url",
    "content_hash",
];
const ANALYSIS: &[&str] = &[
    "type",
    "dialog",
    "attachment",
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
const REDACTED: &[&str] = &["uuid", "type", "url", "content_hash"];
const AMENDED: &[&str] = &["uuid", "url", "content_hash"];

/// A.1: the Dialog Object parameters 0.5.0 removed.
const REMOVED: &[&str] = &[
    "originator",
    "party_history",
    "recordings",
    "recording_set",
    "transferee",
    "transferor",
    "transfer_target",
    "original",
    "consultation",
    "target_dialog",
];

/// core-04, section 4.3.11 and Table 1: what an `incomplete` Dialog Object
/// may not have.
const INCOMPLETE_WITHOUT: &[&str] = &[
    "mediatype",
    "filename",
    "body",
    "encoding",
    "url",
    "content_hash",
    "message_id",
];

const PARTY_EVENTS: &[&str] = &["join", "drop", "hold", "unhold", "mute", "unmute"];
const KEY_EVENTS: &[&str] = &["keydown", "keyup"];

/// Why a vCon was not migrated. Nothing is written for a vCon that is
/// refused. A later release may add a reason, so a `match` on it outside
/// this crate needs a wildcard arm.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MigrateError {
    /// The body is not a vCon the reader takes: [`read::inspect`]'s reason.
    Rejected(Rejection),
    /// The vCon is signed or encrypted. Its bytes cannot change: the
    /// signature covers them, and the ciphertext hides them.
    NotUnsigned(Form),
    /// The `vcon` member is present and is not `"0.4.0"`: its value, as
    /// JSON text.
    Version(String),
    /// A member breaks a rule of 0.4.0 that the migration rests on: where
    /// it is, and the rule.
    Invalid {
        /// The member, as a path from the vCon: `dialog[1].originator`.
        at: String,
        /// What 0.4.0 asks of it, as the rest of a sentence about it.
        rule: &'static str,
    },
    /// The vCon has a member only 0.5.0 defines, so it is not a 0.4.0 vCon,
    /// or means something else by the name than 0.5.0 does.
    LaterName {
        /// The member, as a path from the vCon.
        at: String,
    },
    /// A `transfer` Dialog Object lacks a member that 0.4.0 lets it leave
    /// out and that every transfer Event Object of 0.5.0 must have.
    TransferWithout {
        /// The index of the Dialog Object.
        dialog: usize,
        /// The member of the Dialog Object that is missing: `start`,
        /// `transferor`, `transferee` or `original`.
        member: &'static str,
    },
    /// The vCon has a member 0.4.0 does not define and lists no
    /// extension. 0.5.0 requires the name of every extension
    /// used, and the name cannot be told from the member.
    UnlistedExtension {
        /// The first such member, as a path from the vCon.
        at: String,
    },
    /// The reader refuses the migrated vCon, so it is not given.
    Result(Rejection),
}

impl fmt::Display for MigrateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MigrateError::Rejected(why) => {
                write!(f, "the body is not a vCon the reader takes: {why:?}")
            }
            MigrateError::NotUnsigned(form) => write!(
                f,
                "a vCon in the {form} form cannot be migrated, because its bytes cannot change: \
                 migrate the unsigned vCon it was made from"
            ),
            MigrateError::Version(found) => write!(
                f,
                "the vcon member is {found}: only a vCon of version \"{FROM}\" is migrated"
            ),
            MigrateError::Invalid { at, rule } => write!(f, "{at} {rule}"),
            MigrateError::LaterName { at } => write!(
                f,
                "{at} is a name only {} defines: this is not a {FROM} vCon",
                write::VERSION
            ),
            MigrateError::TransferWithout { dialog, member } => write!(
                f,
                "dialog[{dialog}] is a transfer without {member}: the transfer event that \
                 replaces it in {} must have it",
                write::VERSION
            ),
            MigrateError::UnlistedExtension { at } => write!(
                f,
                "{at} is not defined by {FROM} and the vCon lists no extension: add the \
                 extension's name to extensions"
            ),
            MigrateError::Result(why) => {
                write!(f, "the reader refuses the migrated vCon: {why:?}")
            }
        }
    }
}

impl std::error::Error for MigrateError {}

/// The 0.5.0 vCon that the unsigned 0.4.0 vCon `body` becomes, as JSON
/// text. `body` may be gzipped; the result is not. `limits` and `supported`
/// are those of [`read::inspect`], which reads `body` and then the result.
///
/// What the migration itself refuses is said before the reader's refusal
/// of `body`: the reader holds `body` to every rule of the version it
/// names, and a [`MigrateError`] of the migration says what to change.
///
/// A vCon with no `vcon` member is taken as 0.4.0 when it has no name only
/// 0.5.0 defines: the examples of core-04 have none.
///
/// The indices of parties, dialogs, attachments and analysis do not change:
/// a `transfer` and a `recording-set` Dialog Object each become `{}`.
///
/// # Errors
///
/// A [`MigrateError`] naming why nothing was written: the reader refuses
/// `body`, it is signed or encrypted, it is not of version 0.4.0, it breaks
/// a 0.4.0 rule the migration rests on, a `transfer` has no `start`,
/// `transferor`, `transferee` or `original`, or it uses an extension it
/// does not list.
pub fn to_0_5_0(
    body: &[u8],
    limits: &Limits,
    supported: &BTreeSet<String>,
) -> Result<Vec<u8>, MigrateError> {
    let (inflated, _) =
        gzip::inflate(body, None, limits.inflated).map_err(MigrateError::Rejected)?;
    let mut vcon = crate::json::parse_object(&inflated).map_err(MigrateError::Rejected)?;
    match form::form_of(&vcon).map_err(MigrateError::Rejected)? {
        Form::Unsigned => {}
        other => return Err(MigrateError::NotUnsigned(other)),
    }
    let plan = plan(&vcon)?;
    // A 0.4.0 vCon was written before the `vcon` member was required.
    let unversioned = crate::rules::Allow::default().with_unversioned(true);
    read::inspect_allowing(body, None, limits, supported, unversioned)
        .map_err(MigrateError::Rejected)?;

    vcon.insert("vcon".to_owned(), json!(write::VERSION));
    for (old, new) in [("redacted", "redacted_from"), ("amended", "amended_from")] {
        if let Some(value) = vcon.remove(old) {
            vcon.insert(new.to_owned(), value);
        }
    }
    if let Some(extensions) = plan.extensions {
        vcon.insert("extensions".to_owned(), json!(extensions));
    }
    vcon.insert("dialog".to_owned(), Value::Array(plan.dialogs));
    vcon.insert("sessions".to_owned(), Value::Array(plan.sessions));
    vcon.insert("events".to_owned(), Value::Array(plan.events));

    let written = Value::Object(vcon).to_string().into_bytes();
    read::inspect(&written, None, limits, supported).map_err(MigrateError::Result)?;
    Ok(written)
}

/// What the migration writes in place of the 0.4.0 members.
struct Plan {
    /// `extensions` with the names of `critical` added, when that adds one.
    extensions: Option<Vec<String>>,
    dialogs: Vec<Value>,
    sessions: Vec<Value>,
    events: Vec<Value>,
}

/// The first member found that 0.4.0 does not define.
#[derive(Default)]
struct Unknown(Option<String>);

impl Unknown {
    /// Notes each member of `object`, found at `at`, that `known` lacks.
    fn names(&mut self, object: &Object, known: &[&str], at: &str) {
        if self.0.is_none()
            && let Some(name) = object.keys().find(|k| !known.contains(&k.as_str()))
        {
            self.0 = Some(join(at, name));
        }
    }
}

/// The path of the member `name` of the object at `at`.
fn join(at: &str, name: &str) -> String {
    if at.is_empty() {
        name.to_owned()
    } else {
        format!("{at}.{name}")
    }
}

fn invalid(at: String, rule: &'static str) -> MigrateError {
    MigrateError::Invalid { at, rule }
}

/// Refuses each of `names` that `object`, found at `at`, has.
fn no_later_names(object: &Object, names: &[&str], at: &str) -> Result<(), MigrateError> {
    match names.iter().find(|name| object.contains_key(**name)) {
        Some(name) => Err(MigrateError::LaterName { at: join(at, name) }),
        None => Ok(()),
    }
}

/// The objects of the array member `name` of the vCon; none when absent.
fn objects<'a>(vcon: &'a Object, name: &str) -> Result<Vec<&'a Object>, MigrateError> {
    let not_objects = || invalid(name.to_owned(), "is not an array of objects");
    match vcon.get(name) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_object().ok_or_else(not_objects))
            .collect(),
        Some(_) => Err(not_objects()),
    }
}

/// Whether the member `name` of `object` is absent or a string.
fn string_or_absent(object: &Object, name: &str, at: &str) -> Result<(), MigrateError> {
    match object.get(name) {
        None | Some(Value::String(_)) => Ok(()),
        Some(_) => Err(invalid(join(at, name), "is not a string")),
    }
}

/// The strings of the `String[]` member `name` of the vCon; none when
/// absent.
fn strings(vcon: &Object, name: &str) -> Result<Vec<String>, MigrateError> {
    let not_strings = || invalid(name.to_owned(), "is not an array of strings");
    match vcon.get(name) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned).ok_or_else(not_strings))
            .collect(),
        Some(_) => Err(not_strings()),
    }
}

/// The shapes an index member takes in 0.4.0.
#[derive(Clone, Copy)]
enum Shape {
    /// `UnsignedInt`
    One,
    /// `UnsignedInt[]`
    Many,
    /// `UnsignedInt | UnsignedInt[]`
    Either,
    /// `UnsignedInt | UnsignedInt[] | (UnsignedInt | UnsignedInt[])[]`, the
    /// Dialog Object `parties`; a channel with no party is null.
    Channels,
}

fn list(items: &[Value]) -> Option<Vec<u64>> {
    items.iter().map(Value::as_u64).collect()
}

/// Every index `value` holds, or `None` when it does not have `shape`.
fn indices(shape: Shape, value: &Value) -> Option<Vec<u64>> {
    match (shape, value) {
        (Shape::One | Shape::Either | Shape::Channels, Value::Number(n)) => {
            n.as_u64().map(|n| vec![n])
        }
        (Shape::Many | Shape::Either, Value::Array(items)) => list(items),
        (Shape::Channels, Value::Array(channels)) => {
            let mut all = Vec::new();
            for channel in channels {
                match channel {
                    Value::Null => {}
                    Value::Number(n) => all.push(n.as_u64()?),
                    Value::Array(items) => all.extend(list(items)?),
                    _ => return None,
                }
            }
            Some(all)
        }
        _ => None,
    }
}

/// The indices of the member `name` of `object`, found at `at`: none when
/// absent, and each below `bound`, the length of the array `into`.
fn refs(
    shape: Shape,
    object: &Object,
    name: &str,
    at: &str,
    bound: usize,
    into: &'static str,
) -> Result<Vec<u64>, MigrateError> {
    let Some(value) = object.get(name) else {
        return Ok(Vec::new());
    };
    let rule = match into {
        "parties" => "is not an index, or indices, into parties",
        "attachments" => "is not an index, or indices, into attachments",
        _ => "is not an index, or indices, into dialog",
    };
    let found = indices(shape, value).ok_or_else(|| invalid(join(at, name), rule))?;
    if found.iter().all(|i| *i < bound as u64) {
        Ok(found)
    } else {
        Err(invalid(join(at, name), rule))
    }
}

/// The one index of the member `name`, if present.
fn one(
    object: &Object,
    name: &str,
    at: &str,
    bound: usize,
    into: &'static str,
) -> Result<Option<u64>, MigrateError> {
    Ok(refs(Shape::One, object, name, at, bound, into)?
        .first()
        .copied())
}

/// The index of the Session Object written for Dialog Object `i`.
fn session_of(i: u64) -> u64 {
    i + 1
}

/// Checks the vCon against the 0.4.0 rules the migration rests on and
/// gives what the migration writes.
fn plan(vcon: &Object) -> Result<Plan, MigrateError> {
    match vcon.get("vcon") {
        None => {}
        Some(Value::String(version)) if version == FROM => {}
        Some(other) => return Err(MigrateError::Version(other.to_string())),
    }
    no_later_names(
        vcon,
        &[
            "redacted_from",
            "amended_from",
            "group",
            "sessions",
            "events",
        ],
        "",
    )?;
    let mut unknown = Unknown::default();
    unknown.names(vcon, TOP, "");
    string_or_absent(vcon, "created_at", "")?;
    string_or_absent(vcon, "updated_at", "")?;
    let extensions = strings(vcon, "extensions")?;
    let critical = strings(vcon, "critical")?;
    links(vcon, &mut unknown)?;

    let parties = objects(vcon, "parties")?;
    let dialogs = objects(vcon, "dialog")?;
    let attachments = objects(vcon, "attachments")?;
    let analyses = objects(vcon, "analysis")?;

    for (i, party) in parties.iter().enumerate() {
        unknown.names(party, PARTY, &format!("parties[{i}]"));
    }
    let mut plan = Plan {
        extensions: None,
        dialogs: Vec::with_capacity(dialogs.len()),
        sessions: Vec::with_capacity(dialogs.len() + 1),
        events: Vec::new(),
    };
    // A.1: "A 0.4.0 vCon is migrated by adding a Session Object which
    // references all of its Dialog Objects."
    plan.sessions
        .push(json!({"dialog": (0..dialogs.len()).collect::<Vec<_>>()}));
    for (i, dialog) in dialogs.iter().enumerate() {
        let at = format!("dialog[{i}]");
        dialog_plan(
            dialog,
            i,
            &at,
            parties.len(),
            dialogs.len(),
            &mut unknown,
            &mut plan,
        )?;
    }
    for (i, attachment) in attachments.iter().enumerate() {
        let at = format!("attachments[{i}]");
        no_later_names(attachment, &["session"], &at)?;
        unknown.names(attachment, ATTACHMENT, &at);
        for (name, bound, into) in [
            ("party", parties.len(), "parties"),
            ("dialog", dialogs.len(), "dialog"),
        ] {
            if !attachment.contains_key(name) {
                return Err(invalid(join(&at, name), "is missing"));
            }
            one(attachment, name, &at, bound, into)?;
        }
    }
    for (i, analysis) in analyses.iter().enumerate() {
        let at = format!("analysis[{i}]");
        no_later_names(analysis, &["sessions", "analysis"], &at)?;
        unknown.names(analysis, ANALYSIS, &at);
        refs(
            Shape::Either,
            analysis,
            "dialog",
            &at,
            dialogs.len(),
            "dialog",
        )?;
        refs(
            Shape::Either,
            analysis,
            "attachment",
            &at,
            attachments.len(),
            "attachments",
        )?;
        if !analysis.get("vendor").is_some_and(Value::is_string) {
            return Err(invalid(
                join(&at, "vendor"),
                "is missing or is not a string",
            ));
        }
    }

    // A.1: "A 0.4.0 vCon which uses an extension that is not listed in its
    // extensions parameter is migrated by adding the extension name." The
    // names the vCon itself gives are those of critical.
    if let Some(at) = unknown.0
        && extensions.is_empty()
        && critical.is_empty()
    {
        return Err(MigrateError::UnlistedExtension { at });
    }
    let mut known: BTreeSet<&str> = extensions.iter().map(String::as_str).collect();
    let added: Vec<String> = critical
        .iter()
        .filter(|name| known.insert(name.as_str()))
        .cloned()
        .collect();
    if !added.is_empty() {
        let mut listed = extensions;
        listed.extend(added);
        plan.extensions = Some(listed);
    }
    Ok(plan)
}

/// core-04, sections 4.1.8 and 4.1.9: `redacted` and `amended`.
fn links(vcon: &Object, unknown: &mut Unknown) -> Result<(), MigrateError> {
    if vcon.contains_key("redacted") && vcon.contains_key("amended") {
        return Err(invalid(
            "redacted".to_owned(),
            "and amended are both present",
        ));
    }
    for (name, known) in [("redacted", REDACTED), ("amended", AMENDED)] {
        let Some(value) = vcon.get(name) else {
            continue;
        };
        let object = value
            .as_object()
            .ok_or_else(|| invalid(name.to_owned(), "is not an object"))?;
        unknown.names(object, known, name);
        if object.contains_key("url") && !object.contains_key("content_hash") {
            return Err(invalid(join(name, "content_hash"), "is missing beside url"));
        }
        if name == "redacted" && !object.get("type").is_some_and(Value::is_string) {
            return Err(invalid(join(name, "type"), "is missing or is not a string"));
        }
        if name == "amended" && !object.contains_key("uuid") && !object.contains_key("url") {
            return Err(invalid(join(name, "uuid"), "is missing, and so is url"));
        }
    }
    Ok(())
}

/// Checks Dialog Object `i` and adds to `plan` the Dialog Object, the
/// Session Object and the Event Objects it becomes.
fn dialog_plan(
    dialog: &Object,
    i: usize,
    at: &str,
    parties: usize,
    dialogs: usize,
    unknown: &mut Unknown,
    plan: &mut Plan,
) -> Result<(), MigrateError> {
    let Some(Value::String(kind)) = dialog.get("type") else {
        return Err(invalid(join(at, "type"), "is missing or is not a string"));
    };
    no_later_names(dialog, &["redacted_segments"], at)?;
    unknown.names(dialog, DIALOG, at);
    // core-04 section 4.3.1: the type "MUST have the value of either" of
    // the five, with no value left to an extension.
    if !DIALOG_TYPES.contains(&kind.as_str()) {
        return Err(invalid(
            join(at, "type"),
            "is not a dialog type 0.4.0 defines",
        ));
    }
    let in_dialog = refs(Shape::Channels, dialog, "parties", at, parties, "parties")?;
    let originator = one(dialog, "originator", at, parties, "parties")?;
    let recordings = refs(Shape::Many, dialog, "recordings", at, dialogs, "dialog")?;
    let transferee = one(dialog, "transferee", at, parties, "parties")?;
    let transferor = one(dialog, "transferor", at, parties, "parties")?;
    let target = one(dialog, "transfer_target", at, parties, "parties")?;
    let original = one(dialog, "original", at, dialogs, "dialog")?;
    let consultation = one(dialog, "consultation", at, dialogs, "dialog")?;
    let target_dialog = one(dialog, "target_dialog", at, dialogs, "dialog")?;
    if kind == "incomplete" {
        if let Some(name) = INCOMPLETE_WITHOUT.iter().find(|n| dialog.contains_key(**n)) {
            return Err(invalid(
                join(at, name),
                "is present in an incomplete dialog",
            ));
        }
        if !dialog.contains_key("disposition") {
            return Err(invalid(
                join(at, "disposition"),
                "is missing from an incomplete dialog",
            ));
        }
    }

    // A.1: "Each Party_History Object becomes an Event Object, with "event"
    // renamed to "type", whose sessions parameter references the Session
    // Object for the Dialog Object from which it came."
    let session = session_of(i as u64);
    let history_at = join(at, "party_history");
    let history = match dialog.get("party_history") {
        None => &[][..],
        Some(Value::Array(entries)) => entries.as_slice(),
        Some(_) => return Err(invalid(history_at, "is not an array of objects")),
    };
    for (n, entry) in history.iter().enumerate() {
        let at = format!("{history_at}[{n}]");
        let Some(entry) = entry.as_object() else {
            return Err(invalid(at, "is not an object"));
        };
        unknown.names(entry, HISTORY, &at);
        let Some(party) = one(entry, "party", &at, parties, "parties")? else {
            return Err(invalid(join(&at, "party"), "is missing"));
        };
        let Some(Value::String(time)) = entry.get("time") else {
            return Err(invalid(join(&at, "time"), "is missing or is not a string"));
        };
        let event = entry.get("event").and_then(Value::as_str).unwrap_or("");
        let key = KEY_EVENTS.contains(&event);
        if !key && !PARTY_EVENTS.contains(&event) {
            return Err(invalid(
                join(&at, "event"),
                "is not one of the party events of 0.4.0",
            ));
        }
        let mut written = Map::new();
        written.insert("type".to_owned(), json!(event));
        written.insert("time".to_owned(), json!(time));
        written.insert("sessions".to_owned(), json!(session));
        written.insert("party".to_owned(), json!(party));
        if key {
            let Some(button) = entry.get("button") else {
                return Err(invalid(
                    join(&at, "button"),
                    "is missing from a keydown or keyup",
                ));
            };
            written.insert("button".to_owned(), button.clone());
        }
        plan.events.push(Value::Object(written));
    }

    // A.1: "Each "transfer" type Dialog Object becomes one or two Event
    // Objects in which "transferor" becomes "party", and the Dialog Objects
    // referenced by "original", "consultation" and "target_dialog" are each
    // referenced through a Session Object."
    if kind == "transfer" {
        let without = |member| MigrateError::TransferWithout { dialog: i, member };
        let Some(Value::String(start)) = dialog.get("start") else {
            return Err(without("start"));
        };
        let transferor = transferor.ok_or_else(|| without("transferor"))?;
        let transferee = transferee.ok_or_else(|| without("transferee"))?;
        let original = original.ok_or_else(|| without("original"))?;
        let event = |kind: &str, consultation: Option<u64>, target_session: Option<u64>| {
            let mut written = Map::new();
            written.insert("type".to_owned(), json!(kind));
            written.insert("time".to_owned(), json!(start));
            written.insert("sessions".to_owned(), json!(session_of(original)));
            written.insert("party".to_owned(), json!(transferor));
            written.insert("transferee".to_owned(), json!(transferee));
            for (name, value) in [
                ("transfer_target", target),
                ("consultation", consultation.map(session_of)),
                ("target_session", target_session.map(session_of)),
            ] {
                if let Some(value) = value {
                    written.insert(name.to_owned(), json!(value));
                }
            }
            Value::Object(written)
        };
        match (target, target_dialog, consultation) {
            (Some(_), Some(to), Some(consulted)) => {
                plan.events
                    .push(event("consultation-start", Some(consulted), None));
                plan.events
                    .push(event("consultative-transfer", Some(consulted), Some(to)));
            }
            (Some(_), Some(to), None) => {
                plan.events.push(event("blind-transfer", None, Some(to)));
            }
            _ => plan
                .events
                .push(event("transfer-abandoned", consultation, None)),
        }
    }

    // The Session Object of this Dialog Object: its Dialog Objects, all of
    // the parties of the 0.4.0 Dialog Object, and its originator (A.1: "The
    // "originator" Dialog Object parameter was moved to the Session
    // Object").
    let of_session = match kind.as_str() {
        "recording-set" => recordings,
        "transfer" => Vec::new(),
        _ => vec![i as u64],
    };
    let mut session = Map::new();
    session.insert("dialog".to_owned(), json!(of_session));
    session.insert("parties".to_owned(), json!(in_dialog));
    if let Some(originator) = originator {
        session.insert("originator".to_owned(), json!(originator));
    }
    plan.sessions.push(Value::Object(session));

    // A.1: "Each removed "transfer" and "recording-set" type Dialog Object
    // is replaced by an empty Dialog Object".
    let mut written = Map::new();
    if kind != "transfer" && kind != "recording-set" {
        written = dialog.clone();
        for name in REMOVED {
            written.remove(*name);
        }
        // A.1: a "text" Dialog Object is migrated "by reducing its parties
        // to the sender", "the first party ... unless originator was set";
        // those of an "incomplete" one "are reduced to the originator, or
        // the first party if originator is not set".
        if (kind == "text" || kind == "incomplete")
            && let Some(sender) = originator.or(in_dialog.first().copied())
        {
            written.insert("parties".to_owned(), json!(sender));
        }
    }
    plan.dialogs.push(Value::Object(written));
    Ok(())
}
