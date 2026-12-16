// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The checks the rules of both versions are made of. Each answers where
//! a vCon breaks it, or `None`.
//!
//! The checks that have a counterpart in the Lean model
//! (`formal/lean/VconCore05/Rules.lean`) read a value as the model does: a
//! member of a value that is not an object is absent, the elements of a
//! member that is not an array are none, and `null` is a value like any
//! other, not an absent member.

use std::borrow::Cow;
use std::collections::BTreeSet;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;
use sha2::{Digest, Sha256, Sha384, Sha512};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::{Found, Location, Vcon};
use crate::identity::parse_uuid_text;
use crate::write::{is_did, is_hash_algorithm, is_https, is_mediatype};

// The JSON values.

/// The member `name` of an object; a value that is not an object has none.
fn member<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.as_object().and_then(|object| object.get(name))
}

fn has(value: &Value, name: &str) -> bool {
    member(value, name).is_some()
}

fn has_str(value: &Value, name: &str) -> bool {
    member(value, name).is_some_and(Value::is_string)
}

fn str_of<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    member(value, name).and_then(Value::as_str)
}

fn str_is(value: &Value, name: &str, text: &str) -> bool {
    str_of(value, name) == Some(text)
}

/// The elements of the array member `name`; none when it is absent or is
/// not an array.
fn items<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    match member(value, name) {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

fn is_objects(value: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|items| items.iter().all(Value::is_object))
}

fn is_names(value: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|items| items.iter().all(Value::is_string))
}

/// The largest UnsignedInt (section 2.2, by section 1.3 of RFC 8620).
const MAX_UNSIGNED_INT: u64 = (1 << 53) - 1;

/// An UnsignedInt: a JSON number written with no fraction and no
/// exponent, from 0 to 2^53-1. **Stricter reading**: `7.0` is not one.
fn uint(value: &Value) -> Option<u64> {
    value.as_u64().filter(|n| *n <= MAX_UNSIGNED_INT)
}

/// The first element of the top-level array `array` that `bad` finds a
/// fault in: `bad` answers the member at fault.
fn first_in(
    vcon: &Vcon<'_>,
    array: &'static str,
    bad: impl Fn(&Value) -> Option<&'static str>,
) -> Found {
    vcon.items(array)
        .iter()
        .enumerate()
        .find_map(|(i, element)| bad(element).map(|name| Location::element(array, i).key(name)))
}

/// The first element of the top-level array `array` for which `bad` holds,
/// reported at its member `name`.
fn first_where(
    vcon: &Vcon<'_>,
    array: &'static str,
    name: &'static str,
    bad: impl Fn(&Value) -> bool,
) -> Found {
    vcon.items(array)
        .iter()
        .position(bad)
        .map(|i| Location::element(array, i).key(name))
}

/// The first element of the array `inner` of an element of the top-level
/// array `outer` that `bad` finds a fault in.
fn first_nested(
    vcon: &Vcon<'_>,
    outer: &'static str,
    inner: &'static str,
    bad: impl Fn(&Value) -> Option<&'static str>,
) -> Found {
    vcon.items(outer)
        .iter()
        .enumerate()
        .find_map(|(i, object)| {
            items(object, inner)
                .iter()
                .enumerate()
                .find_map(|(j, element)| {
                    bad(element)
                        .map(|name| Location::element(outer, i).key(inner).index(j).key(name))
                })
        })
}

// The top-level members.

/// The top-level member `name` is present.
pub(super) fn present(vcon: &Vcon<'_>, name: &'static str) -> Found {
    (!vcon.has(name)).then(|| Location::top(name))
}

/// The top-level member `name` is absent.
pub(super) fn absent(vcon: &Vcon<'_>, name: &'static str) -> Found {
    vcon.has(name).then(|| Location::top(name))
}

/// The top-level member `name` is a string, or absent.
pub(super) fn string(vcon: &Vcon<'_>, name: &'static str) -> Found {
    vcon.get(name)
        .is_some_and(|value| !value.is_string())
        .then(|| Location::top(name))
}

/// `vcon` is the string `version`, or absent.
pub(super) fn vcon_value(vcon: &Vcon<'_>, version: &str) -> Found {
    match vcon.get("vcon") {
        None => None,
        Some(Value::String(text)) if text == version => None,
        Some(_) => Some(Location::top("vcon")),
    }
}

/// A `uuid` that is a string is in the text form of RFC 9562.
pub(super) fn uuid_syntax(vcon: &Vcon<'_>) -> Found {
    vcon.get("uuid")
        .and_then(Value::as_str)
        .is_some_and(|text| parse_uuid_text(text).is_err())
        .then(|| Location::top("uuid"))
}

/// The top-level member `name` is an array of strings, or absent.
pub(super) fn names(vcon: &Vcon<'_>, name: &'static str) -> Found {
    vcon.get(name)
        .is_some_and(|value| !is_names(value))
        .then(|| Location::top(name))
}

/// Every name in `critical` is in `extensions`.
pub(super) fn critical_subset(vcon: &Vcon<'_>) -> Found {
    let listed = vcon.names("extensions");
    vcon.names("critical")
        .iter()
        .position(|name| !listed.contains(name))
        .map(|i| Location::element("critical", i))
}

/// Whether the reader supports the extension `name`.
fn supports(vcon: &Vcon<'_>, name: &Value) -> bool {
    name.as_str()
        .is_some_and(|name| vcon.supported.contains(name))
}

/// The reader supports every name in `critical`.
pub(super) fn critical_supported(vcon: &Vcon<'_>) -> Found {
    vcon.names("critical")
        .iter()
        .position(|name| !supports(vcon, name))
        .map(|i| Location::element("critical", i))
}

/// The reader supports every name in `must_support`, the name `critical`
/// had before 0.4.0.
pub(super) fn must_support(vcon: &Vcon<'_>) -> Found {
    vcon.names("must_support")
        .iter()
        .position(|name| !supports(vcon, name))
        .map(|i| Location::element("must_support", i))
}

/// A date (section 2.2): an RFC 3339 date and time with an offset, with
/// or without a fraction of a second. **Stricter reading**: the date and
/// the time are joined by `T`, as the grammar of section 5.6 of RFC 3339
/// has it, and not by the space its note lets an application choose.
pub(super) fn is_date(text: &str) -> bool {
    text.as_bytes()
        .get(10)
        .is_some_and(|joint| joint.eq_ignore_ascii_case(&b'T'))
        && OffsetDateTime::parse(text, &Rfc3339).is_ok()
}

/// Whether the member `name` of `object` is there and is no date. A value
/// that is not a string is a fault only when `typed`: where another rule
/// holds the member to a string, this one reads strings alone.
fn no_date(object: &Value, name: &str, typed: bool) -> bool {
    match member(object, name) {
        None => false,
        Some(Value::String(text)) => !is_date(text),
        Some(_) => typed,
    }
}

/// A top-level member `name` that is a string is a date.
pub(super) fn date(vcon: &Vcon<'_>, name: &'static str) -> Found {
    vcon.get(name)
        .and_then(Value::as_str)
        .is_some_and(|text| !is_date(text))
        .then(|| Location::top(name))
}

/// The member `name` of each element of `array` is a date, or absent.
pub(super) fn dates(vcon: &Vcon<'_>, array: &'static str, name: &'static str) -> Found {
    first_where(vcon, array, name, |element| no_date(element, name, true))
}

/// The member `name` of each element of `array`, where it is a string, is
/// a date.
pub(super) fn string_dates(vcon: &Vcon<'_>, array: &'static str, name: &'static str) -> Found {
    first_where(vcon, array, name, |element| no_date(element, name, false))
}

/// `start` and `end` of each Redacted_segments Object of a dialog are
/// dates, where they are there.
pub(super) fn segment_dates(vcon: &Vcon<'_>) -> Found {
    first_nested(vcon, "dialog", "redacted_segments", |segment| {
        ["start", "end"]
            .into_iter()
            .find(|name| no_date(segment, name, true))
    })
}

// The links to a prior vCon.

/// Not both of the top-level members `a` and `b`.
pub(super) fn exclusive(vcon: &Vcon<'_>, a: &'static str, b: &'static str) -> Found {
    (vcon.has(a) && vcon.has(b)).then(|| Location::top(b))
}

/// The link `name` is an object with a string `type`.
pub(super) fn link_type(vcon: &Vcon<'_>, name: &'static str) -> Found {
    let link = vcon.get(name)?;
    (!(link.is_object() && has_str(link, "type"))).then(|| Location::top(name).key("type"))
}

/// The link `name` has `content_hash` when it has `url`.
pub(super) fn link_hash(vcon: &Vcon<'_>, name: &'static str) -> Found {
    let link = vcon.get(name)?;
    (has(link, "url") && !has(link, "content_hash"))
        .then(|| Location::top(name).key("content_hash"))
}

/// The link `name` is an object with `uuid` or `url`.
pub(super) fn link_uuid(vcon: &Vcon<'_>, name: &'static str) -> Found {
    let link = vcon.get(name)?;
    (!(link.is_object() && (has(link, "uuid") || has(link, "url"))))
        .then(|| Location::top(name).key("uuid"))
}

// The arrays of a vCon.

/// The top-level member `name` is an array of objects, or absent.
pub(super) fn objects(vcon: &Vcon<'_>, name: &'static str) -> Found {
    vcon.get(name)
        .is_some_and(|value| !is_objects(value))
        .then(|| Location::top(name))
}

/// A session exists when `dialog` or `events` holds an element.
pub(super) fn session_must(vcon: &Vcon<'_>) -> Found {
    let needed = !vcon.items("dialog").is_empty() || !vcon.items("events").is_empty();
    (needed && vcon.items("sessions").is_empty()).then(|| Location::top("sessions"))
}

/// One of the four members that mark the unsigned form in 0.4.0.
pub(super) fn marker_of_0_4_0(vcon: &Vcon<'_>) -> Found {
    (!["parties", "dialog", "analysis", "attachments"]
        .iter()
        .any(|name| vcon.has(name)))
    .then(Location::root)
}

// Indices.

/// The shapes an index member may take.
#[derive(Clone, Copy)]
pub(super) enum Shape {
    /// `UnsignedInt`.
    One,
    /// `UnsignedInt[]`.
    Many,
    /// `UnsignedInt | UnsignedInt[]`.
    Either,
    /// `UnsignedInt | UnsignedInt[] | (UnsignedInt | UnsignedInt[] | null)[]`,
    /// the `parties` of a dialog.
    Channels,
    /// `UnsignedInt | UnsignedInt[] | null`, the `contributors` of an event.
    Nullable,
}

/// Whether `value` has the shape `shape` and `ok` holds for every index in
/// it. `ok` is asked for each index until it answers false.
fn every_index(shape: Shape, value: &Value, ok: &mut dyn FnMut(u64) -> bool) -> bool {
    fn one(value: &Value, ok: &mut dyn FnMut(u64) -> bool) -> bool {
        uint(value).is_some_and(ok)
    }
    fn list(values: &[Value], ok: &mut dyn FnMut(u64) -> bool) -> bool {
        values.iter().all(|value| one(value, ok))
    }
    match (shape, value) {
        (Shape::Many | Shape::Either | Shape::Nullable, Value::Array(values)) => list(values, ok),
        (Shape::Channels, Value::Array(channels)) => channels.iter().all(|channel| match channel {
            Value::Null => true,
            Value::Array(values) => list(values, ok),
            index => one(index, ok),
        }),
        (Shape::Nullable, Value::Null) => true,
        (Shape::Many, _) => false,
        (_, index) => one(index, ok),
    }
}

/// Whether the member `name` of `object` is absent, or has the shape
/// `shape` with every index below `count`.
fn ref_ok(shape: Shape, count: usize, object: &Value, name: &str) -> bool {
    member(object, name)
        .is_none_or(|value| every_index(shape, value, &mut |index| index < count as u64))
}

/// Whether `value` has the shape `shape` and holds the index `target`.
fn refers_to(shape: Shape, value: &Value, target: usize) -> bool {
    let mut found = false;
    let shaped = every_index(shape, value, &mut |index| {
        found |= index == target as u64;
        true
    });
    shaped && found
}

/// The member `name` of each element of `array` is absent, or has the
/// shape `shape` with every index one of the top-level array `target`.
pub(super) fn refs(
    vcon: &Vcon<'_>,
    array: &'static str,
    name: &'static str,
    shape: Shape,
    target: &str,
) -> Found {
    let count = vcon.items(target).len();
    first_where(vcon, array, name, |element| {
        !ref_ok(shape, count, element, name)
    })
}

/// Each element of `array` has a member `name`.
pub(super) fn each_has(vcon: &Vcon<'_>, array: &'static str, name: &'static str) -> Found {
    first_where(vcon, array, name, |element| !has(element, name))
}

/// Each element of `array` has a string member `name`.
pub(super) fn each_has_str(vcon: &Vcon<'_>, array: &'static str, name: &'static str) -> Found {
    first_where(vcon, array, name, |element| !has_str(element, name))
}

/// The member `name` of each element of `array` is a string, or absent.
pub(super) fn each_str(vcon: &Vcon<'_>, array: &'static str, name: &'static str) -> Found {
    first_where(vcon, array, name, |element| {
        member(element, name).is_some_and(|value| !value.is_string())
    })
}

/// Each of the members `names` of each element of `array` is a string, or
/// absent.
pub(super) fn strings(vcon: &Vcon<'_>, array: &'static str, names: &[&'static str]) -> Found {
    first_in(vcon, array, |element| {
        names
            .iter()
            .copied()
            .find(|name| member(element, name).is_some_and(|value| !value.is_string()))
    })
}

/// The member `duration` of each element of `array` is a number that is
/// not negative, or absent.
pub(super) fn durations(vcon: &Vcon<'_>, array: &'static str) -> Found {
    first_where(vcon, array, "duration", |element| {
        member(element, "duration")
            .is_some_and(|value| !value.as_f64().is_some_and(|seconds| seconds >= 0.0))
    })
}

// Sessions (core-05 4.2).

/// A session's `sessions` is an array of objects, or absent.
pub(super) fn session_refs_type(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "sessions", "sessions", |session| {
        member(session, "sessions").is_some_and(|value| !is_objects(value))
    })
}

/// A Session_Reference Object has `session`, an index of `sessions`.
pub(super) fn session_ref_session(vcon: &Vcon<'_>) -> Found {
    let count = vcon.items("sessions").len();
    first_nested(vcon, "sessions", "sessions", |reference| {
        (!(has(reference, "session") && ref_ok(Shape::One, count, reference, "session")))
            .then_some("session")
    })
}

/// A Session_Reference Object has a string `type`.
pub(super) fn session_ref_type(vcon: &Vcon<'_>) -> Found {
    first_nested(vcon, "sessions", "sessions", |reference| {
        (!has_str(reference, "type")).then_some("type")
    })
}

/// A Session_Reference Object's `description` is a string, or absent.
pub(super) fn session_ref_description(vcon: &Vcon<'_>) -> Found {
    first_nested(vcon, "sessions", "sessions", |reference| {
        member(reference, "description")
            .is_some_and(|value| !value.is_string())
            .then_some("description")
    })
}

/// A SessionId (section 2.2): an object whose `local` and `remote`, where
/// there, are strings. One with a single half, or with neither, is taken:
/// the drafts let an end be without its id.
fn is_session_id(value: &Value) -> bool {
    value.as_object().is_some_and(|id| {
        ["local", "remote"]
            .iter()
            .all(|half| id.get(*half).is_none_or(Value::is_string))
    })
}

/// A session's `session_id` is a SessionId, or absent.
pub(super) fn session_session_id(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "sessions", "session_id", |session| {
        member(session, "session_id").is_some_and(|value| !is_session_id(value))
    })
}

/// Whether a dialog's `session_id` is a SessionId, or an array that
/// follows its `parties` entry for entry: one SessionId where `parties`
/// has an index or null, and an array of as many where it has an array.
/// **Stricter reading** of "MUST correlate to the array structure".
fn session_ids_follow(ids: &Value, parties: Option<&Value>) -> bool {
    let Value::Array(ids) = ids else {
        return is_session_id(ids);
    };
    let Some(Value::Array(channels)) = parties else {
        return false;
    };
    ids.len() == channels.len()
        && ids.iter().zip(channels).all(|pair| match pair {
            (Value::Array(mixed), Value::Array(mix)) => {
                mixed.len() == mix.len() && mixed.iter().all(is_session_id)
            }
            (Value::Array(_), _) | (_, Value::Array(_)) => false,
            (one, _) => is_session_id(one),
        })
}

/// A dialog's `session_id` is a SessionId or follows its `parties`.
pub(super) fn dialog_session_id(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "dialog", "session_id", |dialog| {
        member(dialog, "session_id")
            .is_some_and(|ids| !session_ids_follow(ids, member(dialog, "parties")))
    })
}

// Events (core-05 4.3).

/// The Event Object types of core-05 4.3.1, grouped as Tables 2 to 4 group
/// them. `Other` is a type the draft does not define, or an event whose
/// `type` is missing or is not a string.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EventKind {
    Party,
    Key,
    ConsultationStart,
    BlindTransfer,
    ConsultativeTransfer,
    TransferAbandoned,
    ChannelContributors,
    Other,
}

const PARTY_EVENTS: [&str; 6] = ["join", "drop", "hold", "unhold", "mute", "unmute"];
const KEY_EVENTS: [&str; 2] = ["keydown", "keyup"];

fn event_kind(event: &Value) -> EventKind {
    match str_of(event, "type") {
        Some(name) if PARTY_EVENTS.contains(&name) => EventKind::Party,
        Some(name) if KEY_EVENTS.contains(&name) => EventKind::Key,
        Some("consultation-start") => EventKind::ConsultationStart,
        Some("blind-transfer") => EventKind::BlindTransfer,
        Some("consultative-transfer") => EventKind::ConsultativeTransfer,
        Some("transfer-abandoned") => EventKind::TransferAbandoned,
        Some("channel-contributors") => EventKind::ChannelContributors,
        _ => EventKind::Other,
    }
}

fn is_transfer(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::ConsultationStart
            | EventKind::BlindTransfer
            | EventKind::ConsultativeTransfer
            | EventKind::TransferAbandoned
    )
}

/// A cell of Tables 2 to 4: the parameter must be there, may be, or must
/// not be. SN (SHOULD NOT) is read as optional.
#[derive(Clone, Copy)]
enum Cell {
    M,
    O,
    X,
}

/// Tables 2, 3 and 4 of core-05 4.3.1, with the text of 4.3.3 to 4.3.12
/// for a type the tables do not list. **Stricter reading**: `button`,
/// `transferee`, `transfer_target` and `consultation` are refused in an
/// event of any other type, a type of an extension included, since their
/// sections do not say "defined in this document"; `target_session`
/// follows Table 3, as the text of 4.3.12 is cut short.
fn cell(kind: EventKind, parameter: &str) -> Cell {
    use EventKind::{
        BlindTransfer, ChannelContributors, ConsultationStart, ConsultativeTransfer, Key, Other,
        TransferAbandoned,
    };
    match parameter {
        "sessions" | "party" => match kind {
            ChannelContributors => Cell::X,
            Other => Cell::O,
            _ => Cell::M,
        },
        "dialog" => match kind {
            ChannelContributors => Cell::M,
            _ => Cell::O,
        },
        "channel" => match kind {
            ChannelContributors => Cell::M,
            Other => Cell::O,
            _ => Cell::X,
        },
        "contributors" => match kind {
            ChannelContributors | Other => Cell::O,
            _ => Cell::X,
        },
        "button" => match kind {
            Key => Cell::M,
            _ => Cell::X,
        },
        "transferee" if is_transfer(kind) => Cell::M,
        "transferee" => Cell::X,
        "transfer_target" => match kind {
            ConsultationStart | BlindTransfer | ConsultativeTransfer => Cell::M,
            TransferAbandoned => Cell::O,
            _ => Cell::X,
        },
        "consultation" => match kind {
            ConsultationStart | ConsultativeTransfer => Cell::M,
            TransferAbandoned => Cell::O,
            _ => Cell::X,
        },
        "target_session" => match kind {
            BlindTransfer | ConsultativeTransfer => Cell::M,
            Other => Cell::O,
            _ => Cell::X,
        },
        _ => Cell::O,
    }
}

/// The M and X cells of the row `parameter` of Tables 2 to 4.
pub(super) fn event_cells(vcon: &Vcon<'_>, parameter: &'static str) -> Found {
    first_where(vcon, "events", parameter, |event| {
        let there = has(event, parameter);
        match cell(event_kind(event), parameter) {
            Cell::M => !there,
            Cell::O => false,
            Cell::X => there,
        }
    })
}

/// A transfer event's `sessions` is a single index.
pub(super) fn event_sessions_single(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "events", "sessions", |event| {
        is_transfer(event_kind(event))
            && member(event, "sessions").is_some_and(|value| uint(value).is_none())
    })
}

/// The index member `name` of each event of a type the draft defines is
/// absent, or has the shape `shape` with every index one of `target`. An
/// event of another type is not read: an extension may give the member
/// another shape (core-05 4.3.5).
pub(super) fn event_refs(vcon: &Vcon<'_>, name: &'static str, shape: Shape, target: &str) -> Found {
    let count = vcon.items(target).len();
    first_where(vcon, "events", name, |event| {
        event_kind(event) != EventKind::Other && !ref_ok(shape, count, event, name)
    })
}

/// The dialog a `channel-contributors` event names, when its `dialog` is
/// an index of `dialog`.
fn contributed<'a>(vcon: &Vcon<'a>, event: &Value) -> Option<&'a Value> {
    let index = member(event, "dialog").and_then(uint)?;
    vcon.items("dialog").get(usize::try_from(index).ok()?)
}

/// The dialog a `channel-contributors` event names is a `recording`.
pub(super) fn event_recording(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "events", "dialog", |event| {
        event_kind(event) == EventKind::ChannelContributors
            && contributed(vcon, event).is_some_and(|dialog| !str_is(dialog, "type", "recording"))
    })
}

/// How many channels a recording has, as far as its `parties` says: one
/// for a single index, and for an array no more than its entries. Not
/// known when it has no `parties`.
fn channels(recording: &Value) -> Option<u64> {
    match member(recording, "parties")? {
        Value::Array(entries) => Some(entries.len() as u64),
        one => uint(one).map(|_| 1),
    }
}

/// The `channel` of a `channel-contributors` event is an UnsignedInt below
/// the number of channels of its recording, where `parties` gives it.
pub(super) fn event_channel(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "events", "channel", |event| {
        if event_kind(event) != EventKind::ChannelContributors {
            return false;
        }
        match member(event, "channel").map(uint) {
            None => false,
            Some(None) => true,
            Some(Some(channel)) => contributed(vcon, event)
                .and_then(channels)
                .is_some_and(|count| channel >= count),
        }
    })
}

// Dialogs.

/// A dialog that is not the empty object has `type`.
pub(super) fn dialog_type_present(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "dialog", "type", |dialog| {
        dialog
            .as_object()
            .is_some_and(|members| !members.is_empty() && !members.contains_key("type"))
    })
}

/// The Dialog Object members 0.5.0 removed with the `transfer` type.
const TRANSFER_MEMBERS: [&str; 6] = [
    "transferee",
    "transferor",
    "transfer_target",
    "original",
    "consultation",
    "target_dialog",
];

/// No dialog is of the type `kind` or has one of `members`.
fn no_type_or_members(vcon: &Vcon<'_>, kind: &str, members: &[&'static str]) -> Found {
    first_in(vcon, "dialog", |dialog| {
        if str_is(dialog, "type", kind) {
            return Some("type");
        }
        members.iter().copied().find(|name| has(dialog, name))
    })
}

/// No `transfer` dialog and none of its members (removed by 0.5.0).
pub(super) fn no_transfer_dialog(vcon: &Vcon<'_>) -> Found {
    no_type_or_members(vcon, "transfer", &TRANSFER_MEMBERS)
}

/// No `recording-set` dialog, `recordings` or `recording_set` (removed by
/// 0.5.0).
pub(super) fn no_recording_set(vcon: &Vcon<'_>) -> Found {
    no_type_or_members(vcon, "recording-set", &["recordings", "recording_set"])
}

/// No element of `array` has the member `name`.
pub(super) fn none_has(vcon: &Vcon<'_>, array: &'static str, name: &'static str) -> Found {
    first_where(vcon, array, name, |element| has(element, name))
}

/// The members a dialog of the type `kind` must not have.
fn forbidden(vcon: &Vcon<'_>, kind: &str, members: &[&'static str]) -> Found {
    first_in(vcon, "dialog", |dialog| {
        if !str_is(dialog, "type", kind) {
            return None;
        }
        members.iter().copied().find(|name| has(dialog, name))
    })
}

/// Table 5 of core-05 4.5.1, the X cells of the `incomplete` column.
pub(super) fn table_5(vcon: &Vcon<'_>) -> Found {
    forbidden(
        vcon,
        "incomplete",
        &[
            "mediatype",
            "filename",
            "body",
            "encoding",
            "url",
            "content_hash",
            "message_id",
            "redacted_segments",
        ],
    )
}

/// Table 1 of core-04 4.3.1, every X cell.
pub(super) fn table_1(vcon: &Vcon<'_>) -> Found {
    const RECORDING: [&str; 7] = [
        "recordings",
        "transferee",
        "transferor",
        "transfer_target",
        "original",
        "consultation",
        "target_dialog",
    ];
    const RECORDING_SET: [&str; 14] = [
        "recording_set",
        "mediatype",
        "filename",
        "body",
        "encoding",
        "url",
        "content_hash",
        "transferee",
        "transferor",
        "transfer_target",
        "original",
        "consultation",
        "target_dialog",
        "message_id",
    ];
    const TEXT: [&str; 8] = [
        "recordings",
        "recording_set",
        "transferee",
        "transferor",
        "transfer_target",
        "original",
        "consultation",
        "target_dialog",
    ];
    const TRANSFER: [&str; 13] = [
        "parties",
        "originator",
        "recordings",
        "recording_set",
        "mediatype",
        "filename",
        "body",
        "encoding",
        "url",
        "content_hash",
        "session_id",
        "party_history",
        "message_id",
    ];
    const INCOMPLETE: [&str; 15] = [
        "recordings",
        "recording_set",
        "mediatype",
        "filename",
        "body",
        "encoding",
        "url",
        "content_hash",
        "transferee",
        "transferor",
        "transfer_target",
        "original",
        "consultation",
        "target_dialog",
        "message_id",
    ];
    forbidden(vcon, "recording", &RECORDING)
        .or_else(|| forbidden(vcon, "recording-set", &RECORDING_SET))
        .or_else(|| forbidden(vcon, "text", &TEXT))
        .or_else(|| forbidden(vcon, "transfer", &TRANSFER))
        .or_else(|| forbidden(vcon, "incomplete", &INCOMPLETE))
}

/// A dialog of the type `kind` has the member `name`.
pub(super) fn type_has(vcon: &Vcon<'_>, kind: &str, name: &'static str) -> Found {
    first_where(vcon, "dialog", name, |dialog| {
        str_is(dialog, "type", kind) && !has(dialog, name)
    })
}

/// The member `name` of each element of `array`, where it is a string, is
/// one of `values`.
fn one_of(vcon: &Vcon<'_>, array: &'static str, name: &'static str, values: &[&str]) -> Found {
    first_where(vcon, array, name, |element| {
        str_of(element, name).is_some_and(|value| !values.contains(&value))
    })
}

/// The dialog types of core-04 4.3.1.
const DIALOG_TYPES_0_4_0: [&str; 5] = [
    "recording",
    "recording-set",
    "text",
    "transfer",
    "incomplete",
];

/// The dialog types of core-05 4.5.1.
const DIALOG_TYPES: [&str; 3] = ["recording", "text", "incomplete"];

/// The values of `disposition` (core-04 4.3.11, core-05 4.5.8).
const DISPOSITIONS: [&str; 6] = [
    "no-answer",
    "congestion",
    "failed",
    "busy",
    "hung-up",
    "voicemail-no-message",
];

/// The values of `encoding` (section 2.3.2).
const ENCODINGS: [&str; 3] = ["base64url", "json", "none"];

/// The values of a Session_Reference Object's `type` (core-05 4.2.8).
const RELATIONS: [&str; 4] = ["child", "peer", "precursor", "breakout"];

/// A dialog's `type` is one of the five of core-04.
pub(super) fn dialog_types_of_0_4_0(vcon: &Vcon<'_>) -> Found {
    one_of(vcon, "dialog", "type", &DIALOG_TYPES_0_4_0)
}

/// A dialog's `disposition` is one of the six of core-04.
pub(super) fn dispositions_of_0_4_0(vcon: &Vcon<'_>) -> Found {
    one_of(vcon, "dialog", "disposition", &DISPOSITIONS)
}

/// A value that core-05 leaves open to extensions ("or a value defined in
/// a vCon extension") is one the draft defines, unless `extensions` names
/// an extension: a value of an extension is used only by a vCon that lists
/// the extension (core-05 4.1.3). Read are a dialog's `type` and
/// `disposition`, an event's `type`, a Session_Reference Object's `type`
/// and every `encoding`.
pub(super) fn values_need_extensions(vcon: &Vcon<'_>) -> Found {
    if !vcon.names("extensions").is_empty() {
        return None;
    }
    first_where(vcon, "dialog", "type", |dialog| {
        str_of(dialog, "type").is_some_and(|kind| {
            // The two types 0.5.0 removed have a rule of their own.
            !DIALOG_TYPES.contains(&kind) && kind != "transfer" && kind != "recording-set"
        })
    })
    .or_else(|| one_of(vcon, "dialog", "disposition", &DISPOSITIONS))
    .or_else(|| {
        first_where(vcon, "events", "type", |event| {
            has_str(event, "type") && event_kind(event) == EventKind::Other
        })
    })
    .or_else(|| {
        first_nested(vcon, "sessions", "sessions", |reference| {
            str_of(reference, "type")
                .is_some_and(|relation| !RELATIONS.contains(&relation))
                .then_some("type")
        })
    })
    .or_else(|| encodings(vcon))
}

// Parties.

/// The members of a Party Object that are strings.
pub(super) const PARTY_STRINGS: [&str; 12] = [
    "tel",
    "sip",
    "stir",
    "mailto",
    "name",
    "did",
    "validation",
    "gmlpos",
    "uuid",
    "type",
    "org",
    "dept",
];

/// A party's `did` that is a string is a DID. **Stricter reading**: a DID
/// of W3C DID 1.0 section 3.1, not a DID URL with a path, a query or a
/// fragment.
pub(super) fn party_did(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "parties", "did", |party| {
        str_of(party, "did").is_some_and(|did| !is_did(did))
    })
}

/// A party's `civicaddress` is an object whose member names have no
/// upper-case letter and whose values are strings.
pub(super) fn party_civic_address(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "parties", "civicaddress", |party| {
        member(party, "civicaddress").is_some_and(|address| {
            !address.as_object().is_some_and(|members| {
                members.iter().all(|(name, value)| {
                    value.is_string() && !name.bytes().any(|b| b.is_ascii_uppercase())
                })
            })
        })
    })
}

// The party history and the transfer of core-04 4.3.13 and 4.3.14.

/// A dialog's `party_history` is an array of objects, or absent.
pub(super) fn history_type(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "dialog", "party_history", |dialog| {
        member(dialog, "party_history").is_some_and(|value| !is_objects(value))
    })
}

/// A Party_History Object has `party`, an index of `parties`.
pub(super) fn history_party(vcon: &Vcon<'_>) -> Found {
    let count = vcon.items("parties").len();
    first_nested(vcon, "dialog", "party_history", |entry| {
        (!(has(entry, "party") && ref_ok(Shape::One, count, entry, "party"))).then_some("party")
    })
}

/// A Party_History Object has `time`, a date.
pub(super) fn history_time(vcon: &Vcon<'_>) -> Found {
    first_nested(vcon, "dialog", "party_history", |entry| {
        (!str_of(entry, "time").is_some_and(is_date)).then_some("time")
    })
}

/// A Party_History Object has `event`, one of the eight tokens, and a
/// string `button` for `keydown` and `keyup`.
pub(super) fn history_event(vcon: &Vcon<'_>) -> Found {
    first_nested(vcon, "dialog", "party_history", |entry| {
        match str_of(entry, "event") {
            Some(event) if PARTY_EVENTS.contains(&event) => None,
            Some(event) if KEY_EVENTS.contains(&event) => {
                (!has_str(entry, "button")).then_some("button")
            }
            _ => Some("event"),
        }
    })
}

/// The six index members of a `transfer` dialog of core-04 are in range:
/// three of `parties` and three of `dialog`.
pub(super) fn transfer_refs(vcon: &Vcon<'_>) -> Found {
    let parties = vcon.items("parties").len();
    let dialogs = vcon.items("dialog").len();
    first_in(vcon, "dialog", |dialog| {
        ["transferee", "transferor", "transfer_target"]
            .into_iter()
            .find(|name| !ref_ok(Shape::One, parties, dialog, name))
            .or_else(|| {
                ["original", "consultation", "target_dialog"]
                    .into_iter()
                    .find(|name| !ref_ok(Shape::One, dialogs, dialog, name))
            })
    })
}

// Attachments and analyses.

/// An attachment has `dialog` or `session`.
pub(super) fn attachment_either(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "attachments", "dialog", |attachment| {
        !has(attachment, "dialog") && !has(attachment, "session")
    })
}

/// No analysis lists its own index in `analysis`.
pub(super) fn analysis_no_self(vcon: &Vcon<'_>) -> Found {
    vcon.items("analysis")
        .iter()
        .enumerate()
        .position(|(i, analysis)| {
            member(analysis, "analysis").is_some_and(|value| refers_to(Shape::Either, value, i))
        })
        .map(|i| Location::element("analysis", i).key("analysis"))
}

// String redaction (core-05 4.1.16 and 4.8) and redacted segments (4.5.12).

/// The largest `ref` of a Redacted_string Object (core-05 4.8.1).
const MAX_REDACTED_REF: u64 = 99_999;

/// The `ref` of a Redacted_string Object, when it is an UnsignedInt from 1
/// to 99999.
fn redacted_ref(entry: &Value) -> Option<u64> {
    member(entry, "ref")
        .and_then(uint)
        .filter(|reference| (1..=MAX_REDACTED_REF).contains(reference))
}

/// Each entry of `redacted_strings` has a `ref` from 1 to 99999.
pub(super) fn redacted_refs(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "redacted_strings", "ref", |entry| {
        redacted_ref(entry).is_none()
    })
}

/// No two entries of `redacted_strings` have one `ref`. The second of two
/// is the one reported.
pub(super) fn redacted_refs_unique(vcon: &Vcon<'_>) -> Found {
    let entries = vcon.items("redacted_strings");
    if entries.len() < 2 {
        return None;
    }
    let mut seen = BTreeSet::new();
    entries
        .iter()
        .position(|entry| redacted_ref(entry).is_some_and(|reference| !seen.insert(reference)))
        .map(|i| Location::element("redacted_strings", i).key("ref"))
}

/// A dialog's `redacted_segments` is an array of objects, or absent.
pub(super) fn segments_type(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "dialog", "redacted_segments", |dialog| {
        member(dialog, "redacted_segments").is_some_and(|segments| !is_objects(segments))
    })
}

/// Each Redacted_segments Object of a dialog has `start` and `end`.
pub(super) fn segment_members(vcon: &Vcon<'_>) -> Found {
    first_nested(vcon, "dialog", "redacted_segments", |segment| {
        ["start", "end"]
            .into_iter()
            .find(|name| !has(segment, name))
    })
}

/// The `parties` of each Redacted_segments Object of a dialog is an array
/// of indices of `parties`, or absent.
pub(super) fn segment_parties(vcon: &Vcon<'_>) -> Found {
    let count = vcon.items("parties").len();
    first_nested(vcon, "dialog", "redacted_segments", |segment| {
        (!ref_ok(Shape::Many, count, segment, "parties")).then_some("parties")
    })
}

// Inline and external content (sections 2.3 and 2.4).

/// The arrays whose elements hold content.
const CONTENT: [&str; 3] = ["dialog", "attachments", "analysis"];

/// The first object that holds content, or the first of the links `links`,
/// that `bad` finds a fault in.
fn first_content(
    vcon: &Vcon<'_>,
    links: &[&'static str],
    bad: impl Fn(&Value) -> Option<&'static str>,
) -> Found {
    CONTENT
        .into_iter()
        .find_map(|array| first_in(vcon, array, &bad))
        .or_else(|| {
            links.iter().copied().find_map(|link| {
                vcon.get(link)
                    .and_then(&bad)
                    .map(|name| Location::top(link).key(name))
            })
        })
}

/// Whether `object` holds content inline: a `body` that is neither null
/// nor the empty string.
fn is_inline(object: &Value) -> bool {
    member(object, "body").is_some_and(|body| !body.is_null() && body.as_str() != Some(""))
}

/// An object with a `body` that is not empty has `encoding`, and every
/// `encoding` is a string.
pub(super) fn encoding(vcon: &Vcon<'_>) -> Found {
    first_content(vcon, &[], |object| {
        let missing = match member(object, "encoding") {
            None => is_inline(object),
            Some(value) => !value.is_string(),
        };
        missing.then_some("encoding")
    })
}

/// Every `encoding` that is a string is one of the three of section
/// 2.3.2.
pub(super) fn encodings(vcon: &Vcon<'_>) -> Found {
    first_content(vcon, &[], |object| {
        str_of(object, "encoding")
            .is_some_and(|encoding| !ENCODINGS.contains(&encoding))
            .then_some("encoding")
    })
}

/// Base64url as section 2 of RFC 7515 defines it: the URL-safe alphabet
/// and no padding.
fn is_base64url(text: &str) -> bool {
    text.len() % 4 != 1
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A `body` under the encoding `base64url` is a base64url string, and
/// one under `none` is a string.
pub(super) fn body(vcon: &Vcon<'_>) -> Found {
    first_content(vcon, &[], |object| {
        let body = member(object, "body")?;
        let fits = match str_of(object, "encoding") {
            Some("base64url") => body.as_str().is_some_and(is_base64url),
            Some("none") => body.is_string(),
            _ => true,
        };
        (!fits).then_some("body")
    })
}

/// An object that holds content has `content_hash` when it has `url`.
pub(super) fn url_hash(vcon: &Vcon<'_>) -> Found {
    first_content(vcon, &[], |object| {
        (has(object, "url") && !has(object, "content_hash")).then_some("content_hash")
    })
}

/// Every `url`, of content and of the links `links`, is an https URL.
pub(super) fn https(vcon: &Vcon<'_>, links: &[&'static str]) -> Found {
    first_content(vcon, links, |object| {
        member(object, "url")
            .is_some_and(|url| !url.as_str().is_some_and(is_https))
            .then_some("url")
    })
}

/// One ContentHash (section 2.2): an algorithm of lower-case letters and
/// digits, a hyphen, and a digest in base64url.
fn is_hash(token: &str) -> bool {
    token.split_once('-').is_some_and(|(algorithm, digest)| {
        is_hash_algorithm(algorithm) && !digest.is_empty() && is_base64url(digest)
    })
}

/// Every `content_hash`, of content and of the links `links`, is a
/// ContentHash or an array of one or more.
pub(super) fn content_hash(vcon: &Vcon<'_>, links: &[&'static str]) -> Found {
    first_content(vcon, links, |object| {
        let fits = match member(object, "content_hash")? {
            Value::String(token) => is_hash(token),
            Value::Array(tokens) => {
                !tokens.is_empty() && tokens.iter().all(|t| t.as_str().is_some_and(is_hash))
            }
            _ => false,
        };
        (!fits).then_some("content_hash")
    })
}

/// The bytes that the `body` of `object` stands for, where its `encoding`
/// says which they are: the decoded bytes under `base64url`, and the UTF-8
/// text of the string under `none`. Under `json` the body is a JSON value,
/// which has more than one text, so its bytes are not told.
fn inline_bytes(object: &Value) -> Option<Cow<'_, [u8]>> {
    let body = member(object, "body")?.as_str()?;
    match str_of(object, "encoding") {
        Some("base64url") => URL_SAFE_NO_PAD.decode(body).ok().map(Cow::Owned),
        Some("none") => Some(Cow::Borrowed(body.as_bytes())),
        _ => None,
    }
}

/// The digest of `bytes` under the hash `algorithm`, in base64url, for
/// the algorithms this crate computes: SHA-512, which section 2.4.2 says
/// "MUST be supported", SHA-384 and SHA-256.
fn digest(algorithm: &str, bytes: &[u8]) -> Option<String> {
    let digest = match algorithm {
        "sha512" => Sha512::digest(bytes).to_vec(),
        "sha384" => Sha384::digest(bytes).to_vec(),
        "sha256" => Sha256::digest(bytes).to_vec(),
        _ => return None,
    };
    Some(URL_SAFE_NO_PAD.encode(digest))
}

/// A `content_hash` of an object that holds its content inline, and has
/// no `url`, is the hash of that content. A hash of an algorithm this
/// crate does not compute, and one beside a body whose bytes its encoding
/// does not tell, is not judged. A hash beside a `url` is of the file at
/// the URL, which is not fetched.
pub(super) fn content_hash_inline(vcon: &Vcon<'_>) -> Found {
    first_content(vcon, &[], |object| {
        let hashes = member(object, "content_hash")?;
        if has(object, "url") || !is_inline(object) {
            return None;
        }
        let tokens = match hashes {
            Value::Array(tokens) => tokens.as_slice(),
            token => std::slice::from_ref(token),
        };
        let mut bytes = None;
        tokens
            .iter()
            .filter_map(|token| token.as_str()?.split_once('-'))
            .any(|(algorithm, claimed)| {
                if !matches!(algorithm, "sha512" | "sha384" | "sha256") {
                    return false;
                }
                let bytes = bytes.get_or_insert_with(|| inline_bytes(object));
                bytes
                    .as_deref()
                    .and_then(|bytes| digest(algorithm, bytes))
                    .is_some_and(|real| real != claimed)
            })
            .then_some("content_hash")
    })
}

/// Every `mediatype` is a string of a type, a slash and a subtype; the
/// parameters of section 5.1 of RFC 2045 may follow.
pub(super) fn mediatype(vcon: &Vcon<'_>) -> Found {
    first_content(vcon, &[], |object| {
        member(object, "mediatype")
            .is_some_and(|value| !value.as_str().is_some_and(is_mediatype))
            .then_some("mediatype")
    })
}

/// A `recording` or `text` dialog with inline content has `mediatype`.
pub(super) fn dialog_inline_mediatype(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "dialog", "mediatype", |dialog| {
        is_inline(dialog)
            && !has(dialog, "mediatype")
            && (str_is(dialog, "type", "recording") || str_is(dialog, "type", "text"))
    })
}

/// An attachment with inline content has `mediatype`.
pub(super) fn attachment_inline_mediatype(vcon: &Vcon<'_>) -> Found {
    first_where(vcon, "attachments", "mediatype", |attachment| {
        is_inline(attachment) && !has(attachment, "mediatype")
    })
}
