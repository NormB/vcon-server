// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rewrite behind per-party erasure: a function of bytes that takes the
//! plaintext body of one vCon and the index of a party, and returns the body
//! with that party's data removed, or a refusal. It touches no store, no
//! catalog and no file.
//!
//! The rule is the table in `website/content/docs/per-party-erasure.md`
//! ("What the first version will erase", and "A vCon of 0.5.0" for the
//! syntax of core-05): `parties[i]` becomes `{}` in place, so no index
//! moves; a dialog, a session, an analysis or an attachment that belongs to
//! the party keeps only the members its allow-list names and loses every
//! other member, extensions included; an event of the party that holds
//! more than its allow-list is taken out of `events`, which nothing points
//! into; whatever the vCon does not attribute to the party is not touched.
//!
//! Two more things go when the request asks: the vCon's `subject`, which
//! belongs to no party and often names one, and the exact times of the
//! party's parts, which are cut to the day, with durations in whole
//! minutes.
//!
//! The vCon is rewritten in the syntax it is stored in
//! ([`vcon::rules::Version::of_stored`]): one of 0.5.0 is read by the
//! members of core-05 and is marked `redacted_from`, one of 0.4.0 by
//! those of core-04 and is marked `redacted`. A vCon that kept the rules
//! of its version keeps them after the rewrite. One of 0.5.0 that the
//! rewrite changed also has its `updated_at` set to the time of the
//! rewrite (core-05 4.1.6: "the updated_at of the vcon object SHOULD be
//! updated as it is modified"); one of 0.4.0 is left as it was written.
//!
//! The body is edited as text, not parsed and written again: a small scanner
//! records the byte span of every member and element, and the erasure is a
//! list of span edits. Each byte outside an erased span is the input's byte,
//! so member order, spacing and the text of numbers are kept.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;

use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use vcon::read::{Piece, RedactedStrings};
use vcon::rules::Version;

use crate::envelope::{self, Key};

#[cfg(test)]
mod tests;

/// Containers may nest this deep. A body that nests deeper is refused, so
/// the scanner's recursion has a bound.
const MAX_DEPTH: usize = 64;

/// A dialog of a 0.4.0 vCon keeps these members and no others.
const DIALOG_KEEP: &[&str] = &[
    "type",
    "start",
    "duration",
    "parties",
    "originator",
    "mediatype",
    "disposition",
    "recordings",
    "recording_set",
    "original",
    "consultation",
    "target_dialog",
    "transferee",
    "transferor",
    "transfer_target",
    "voice_signal",
];

/// An analysis of a 0.4.0 vCon keeps these members and no others.
const ANALYSIS_KEEP: &[&str] = &[
    "type",
    "dialog",
    "attachment",
    "vendor",
    "product",
    "schema",
    "mediatype",
];

/// An attachment of a 0.4.0 vCon keeps these members and no others.
const ATTACHMENT_KEEP: &[&str] = &["purpose", "start", "party", "dialog", "mediatype"];

/// A dialog of a 0.5.0 vCon keeps these members and no others: the ones
/// Table 5 of core-05 has that hold no content, and `voice_signal`.
const DIALOG_KEEP_0_5_0: &[&str] = &[
    "type",
    "start",
    "duration",
    "parties",
    "mediatype",
    "disposition",
    "voice_signal",
];

/// A session keeps these members and no others (core-05 4.2). Its
/// `session_id` goes: it is the party's call.
const SESSION_KEEP: &[&str] = &[
    "start",
    "duration",
    "parties",
    "originator",
    "dialog",
    "sessions",
];

/// A reference from a kept session to another keeps these members and no
/// others (core-05 4.2.8). Its `description` is free text.
const SESSION_REFERENCE_KEEP: &[&str] = &["session", "type"];

/// An event whose members are all among these holds nothing of a party but
/// indices and a time, and stays (core-05 4.3). An event of the party with
/// any other member, such as the `button` it pressed or the members of an
/// extension, is taken out of `events`.
const EVENT_KEEP: &[&str] = &[
    "type",
    "time",
    "sessions",
    "party",
    "dialog",
    "channel",
    "contributors",
    "transferee",
    "transfer_target",
    "consultation",
    "target_session",
];

/// The members of an event that point at a party by index.
const EVENT_PARTY_MEMBERS: &[&str] = &["party", "transferee", "transfer_target"];

/// An analysis of a 0.5.0 vCon keeps these members and no others.
const ANALYSIS_KEEP_0_5_0: &[&str] = &[
    "type",
    "dialog",
    "sessions",
    "attachment",
    "analysis",
    "vendor",
    "product",
    "schema",
    "mediatype",
];

/// An attachment of a 0.5.0 vCon keeps these members and no others.
const ATTACHMENT_KEEP_0_5_0: &[&str] = &[
    "purpose",
    "start",
    "party",
    "dialog",
    "session",
    "mediatype",
];

/// A redacted string whose every reference was erased keeps these members
/// and no others: not the `orig` that held the substring (core-05 4.8.3).
const REDACTED_STRING_KEEP: &[&str] = &["ref", "type"];

/// The members of a dialog that point at a party by index.
const DIALOG_PARTY_MEMBERS: &[&str] =
    &["originator", "transferee", "transferor", "transfer_target"];

/// The members that hold a time. A request for coarse times cuts each to
/// its day.
const TIME_MEMBERS: &[&str] = &["start", "time", "created_at", "updated_at"];

/// The largest whole number up to which every one is a double (2^53): a
/// longer duration is none.
const EXACT: f64 = 9_007_199_254_740_992.0;

/// The seconds a coarse duration is a multiple of.
const COARSE_SECONDS: f64 = 60.0;

/// What the caller asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Request {
    /// The index in `parties` of the party to erase.
    pub party: usize,
    /// Whether the request said `"shared": "erase"`: the content of parts
    /// the party shares with another party may be erased too.
    pub shared: bool,
    /// Whether the request said `"subject": "erase"`: the vCon's `subject`
    /// goes too.
    pub subject: bool,
    /// Whether the request said `"times": "coarse"`: each time of the
    /// party's parts, and the vCon's own, is cut to its day, and each
    /// duration rounded up to whole minutes. A part another party shares
    /// needs `shared` for it, as for its content.
    pub coarse_times: bool,
}

/// What a successful rewrite did. Indices only, never content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Erased {
    /// The new plaintext JSON body.
    pub body: Vec<u8>,
    /// Where the party was in the input, the bytes of the object erased;
    /// None when it was already `{}`.
    pub party: Option<Range<usize>>,
    /// The dialogs whose content was erased, ascending.
    pub dialog: Vec<usize>,
    /// The sessions that lost members, ascending. None in a 0.4.0 vCon,
    /// which has no sessions.
    pub sessions: Vec<usize>,
    /// The events taken out of `events`, by their index in the input,
    /// ascending. None in a 0.4.0 vCon.
    pub events: Vec<usize>,
    /// The analyses erased, ascending.
    pub analysis: Vec<usize>,
    /// The attachments erased, ascending.
    pub attachments: Vec<usize>,
    /// The analyses that name no dialog, which the rewrite leaves alone.
    pub not_attributed_analysis: Vec<usize>,
    /// The attachments that name no party and no dialog, which the rewrite
    /// leaves alone.
    pub not_attributed_attachments: Vec<usize>,
    /// The erased dialogs that had a `url`: the files stay where they are.
    pub external: Vec<usize>,
    /// Whether the vCon's `subject` was erased.
    pub subject: bool,
    /// Whether the vCon still has a `subject`: it belongs to no party, and
    /// the request did not ask to erase it.
    pub subject_kept: bool,
    /// Whether the body changed. It is false when everything to erase was
    /// already erased, and then `body` equals the input.
    pub changed: bool,
}

/// Why the rewrite was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The body is not one JSON object, nests too deep, or repeats a member
    /// name in an object the rewrite reads.
    NotAnObject,
    /// The vCon has an `amended` member, or one of 0.5.0 an `amended_from`:
    /// its draft forbids a vCon that has both that and the member an
    /// erasure marks it with.
    Amended,
    /// `parties` is missing, is not an array, or has no such index.
    PartyNotFound,
    /// Parts shared with another party would be erased, and the request did
    /// not say `"shared": "erase"`. The indices are those parts'.
    Shared {
        /// The shared dialogs.
        dialog: Vec<usize>,
        /// The shared sessions.
        sessions: Vec<usize>,
        /// The shared events.
        events: Vec<usize>,
        /// The shared analyses.
        analysis: Vec<usize>,
        /// The shared attachments.
        attachments: Vec<usize>,
    },
}

/// Erases party `request.party` from the vCon in `body`, the plaintext JSON
/// of an unsigned, unencrypted vCon, in the syntax the vCon is stored in.
/// `now` is the time of the rewrite: a vCon of 0.5.0 that the rewrite
/// changes gets it as its `updated_at`, in UTC and to the second.
///
/// # Errors
///
/// A [`Refusal`] says why: the body is not one JSON object, the vCon has an
/// `amended` member (`amended_from` in 0.5.0), the party does not exist, or
/// a part shared with another party would be erased without
/// `request.shared`.
pub fn erase_party(body: &[u8], request: Request, now: OffsetDateTime) -> Result<Erased, Refusal> {
    let src = std::str::from_utf8(body).map_err(|_| Refusal::NotAnObject)?;
    let root = Parser::parse(src).ok_or(Refusal::NotAnObject)?;
    erase_from(body, src, &root, request, now)
}

/// Whether [`erase_party`] would take each of `parties` out of the vCon in
/// `body`, with no word about shared parts: `Ok`, or why not. The body is
/// read once for all of them. The answer ends early, after one party at
/// least, when `stop` says so.
pub fn erasable(
    body: &str,
    parties: &[usize],
    stop: &dyn Fn() -> bool,
) -> Vec<Result<(), Refusal>> {
    let Some(root) = Parser::parse(body) else {
        return parties.iter().map(|_| Err(Refusal::NotAnObject)).collect();
    };
    let mut answers = Vec::with_capacity(parties.len());
    for &party in parties {
        if !answers.is_empty() && stop() {
            break;
        }
        let request = Request {
            party,
            ..Request::default()
        };
        let now = OffsetDateTime::UNIX_EPOCH;
        answers.push(erase_from(body.as_bytes(), body, &root, request, now).map(drop));
    }
    answers
}

/// [`erase_party`] of `body`, which is `src`, read as `root`.
fn erase_from(
    body: &[u8],
    src: &str,
    root: &Node,
    request: Request,
    now: OffsetDateTime,
) -> Result<Erased, Refusal> {
    let Kind::Object(top) = &root.kind else {
        return Err(Refusal::NotAnObject);
    };
    if !unique(src, top) {
        return Err(Refusal::NotAnObject);
    }
    let version = version_of(src, top);
    let (amended, marker) = match version {
        Version::V0_5_0 => ("amended_from", "redacted_from"),
        _ => ("amended", "redacted"),
    };
    if find(src, top, amended).is_some() {
        return Err(Refusal::Amended);
    }
    let party = match find(src, top, "parties").map(|m| &m.value.kind) {
        Some(Kind::Array(items)) => items.get(request.party),
        _ => None,
    }
    .ok_or(Refusal::PartyNotFound)?;

    let mut edits = Vec::new();
    // The party is replaced in place, whatever it holds.
    let span = (!matches!(&party.kind, Kind::Object(members) if members.is_empty()))
        .then_some(party.start..party.end);
    if span.is_some() {
        edits.push(Edit::replace(party, "{}"));
    }

    let parts = match version {
        Version::V0_5_0 => parts_0_5_0(src, top, request, &mut edits)?,
        _ => parts_0_4_0(src, top, request, &mut edits)?,
    };

    if !request.shared && !parts.nothing_shared() {
        return Err(Refusal::Shared {
            dialog: parts.dialog.shared,
            sessions: parts.sessions.shared,
            events: parts.events.shared,
            analysis: parts.analysis.shared,
            attachments: parts.attachments.shared,
        });
    }

    // The vCon's own members: the subject, and the times it says of itself.
    // A 0.5.0 vCon's `updated_at` is set below to the time of the rewrite.
    let has_subject = find(src, top, "subject").is_some();
    let subject = has_subject && request.subject;
    let gone: Vec<bool> = top
        .iter()
        .map(|member| match key(src, member).as_ref() {
            "subject" => subject,
            "created_at" if request.coarse_times => coarsen(src, member, &mut edits).is_none(),
            "updated_at" if request.coarse_times && version != Version::V0_5_0 => {
                coarsen(src, member, &mut edits).is_none()
            }
            _ => false,
        })
        .collect();
    if gone.iter().any(|&d| d) {
        remove_members(&mut edits, root, top, &gone);
    }

    let changed = !edits.is_empty();
    // A redacted string that was only in what is now erased keeps no copy
    // of what it stood for.
    if version == Version::V0_5_0 && changed {
        orphaned_origs(src, top, body, &mut edits)?;
    }
    if changed {
        let mut added = Vec::with_capacity(2);
        // A vCon of 0.5.0 that was modified says when (core-05 4.1.6).
        if version == Version::V0_5_0 {
            let text = format!("\"{}\"", stamp(now));
            match find(src, top, "updated_at") {
                Some(member) => edits.push(Edit {
                    start: member.value.start,
                    end: member.value.end,
                    text: Cow::Owned(text),
                }),
                None => added.push(("updated_at", Added::Text(text))),
            }
        }
        // A vCon that lost content says so, unless it already says
        // something.
        if find(src, top, marker).is_none() {
            added.push((marker, Added::Marker));
        }
        edits.extend(last_members(src, root, top, &added));
    }

    let body = apply(body, &mut edits)?;
    Ok(Erased {
        body,
        party: span,
        dialog: parts.dialog.erased,
        sessions: parts.sessions.erased,
        events: parts.events.erased,
        analysis: parts.analysis.erased,
        attachments: parts.attachments.erased,
        not_attributed_analysis: parts.not_attributed_analysis,
        not_attributed_attachments: parts.not_attributed_attachments,
        external: parts.external,
        subject,
        subject_kept: has_subject && !subject,
        changed,
    })
}

/// Makes `member` coarse when it holds a time or a duration: an edit is
/// added when that changes it. `Some` says whether one was; None says that
/// the value is no time or duration, so that nothing can be said of how
/// much it tells and the member has to go.
fn coarsen(src: &str, member: &Member, edits: &mut Vec<Edit>) -> Option<bool> {
    let name = key(src, member);
    let text = if name == "duration" {
        coarse_duration(&src[member.value.start..member.value.end])?
    } else if TIME_MEMBERS.contains(&name.as_ref()) {
        format!("\"{}\"", day_of(&string_of(src, &member.value)?)?)
    } else {
        return Some(false);
    };
    if src[member.value.start..member.value.end] == text {
        return Some(false);
    }
    edits.push(Edit {
        start: member.value.start,
        end: member.value.end,
        text: Cow::Owned(text),
    });
    Some(true)
}

/// The start of the day of `text`, an RFC 3339 time, in the offset it is
/// written in: the day its writer means. None for any other text.
fn day_of(text: &str) -> Option<String> {
    OffsetDateTime::parse(text, &Rfc3339).ok()?;
    let date = text.get(..10)?;
    let offset = if text.ends_with(['Z', 'z']) {
        "Z"
    } else {
        text.get(text.len().checked_sub(6)?..)?
    };
    Some(format!("{date}T00:00:00{offset}"))
}

/// `text`, a JSON number of seconds, rounded up to whole minutes. None for
/// anything else. Nothing stays nothing: a call of no length had none.
fn coarse_duration(text: &str) -> Option<String> {
    let seconds: f64 = text.parse().ok()?;
    if !(0.0..=EXACT).contains(&seconds) {
        return None;
    }
    let whole = (seconds / COARSE_SECONDS).ceil() * COARSE_SECONDS;
    Some(format!("{whole:.0}"))
}

/// Which members of a part of the party go: those the allow-list `keep`
/// does not name and, when times are made coarse, a kept time that cannot
/// be read. The rest of the times get their edits. With it, whether the
/// part loses anything.
fn reduced(
    src: &str,
    members: &[Member],
    keep: &[&str],
    coarse: bool,
    edits: &mut Vec<Edit>,
) -> (Vec<bool>, bool) {
    let mut gone = removable(src, members, keep);
    let mut coarser = false;
    if coarse {
        for (member, gone) in members.iter().zip(&mut gone) {
            if !*gone {
                match coarsen(src, member, edits) {
                    Some(changed) => coarser |= changed,
                    None => *gone = true,
                }
            }
        }
    }
    let loses = coarser || gone.iter().any(|&d| d);
    (gone, loses)
}

/// The version whose syntax the vCon is stored in.
fn version_of(src: &str, top: &[Member]) -> Version {
    let named = find(src, top, "vcon").and_then(|m| string_of(src, &m.value));
    Version::of_stored(named.as_deref(), |name| find(src, top, name).is_some())
}

/// The text of a string node, with its escapes resolved; none for any
/// other value.
fn string_of<'a>(src: &'a str, node: &Node) -> Option<Cow<'a, str>> {
    let raw = src.get(node.start..node.end)?;
    let inside = raw.strip_prefix('"')?.strip_suffix('"')?;
    Some(if inside.contains('\\') {
        Cow::Owned(unescape(inside))
    } else {
        Cow::Borrowed(inside)
    })
}

/// What the rewrite found of the party in the parts of a vCon.
#[derive(Default)]
struct Parts {
    dialog: Found,
    sessions: Found,
    events: Found,
    analysis: Found,
    attachments: Found,
    not_attributed_analysis: Vec<usize>,
    not_attributed_attachments: Vec<usize>,
    external: Vec<usize>,
}

impl Parts {
    fn nothing_shared(&self) -> bool {
        self.dialog.shared.is_empty()
            && self.sessions.shared.is_empty()
            && self.events.shared.is_empty()
            && self.analysis.shared.is_empty()
            && self.attachments.shared.is_empty()
    }
}

/// The members of `node`, an element of a top-level array, when it is an
/// object the rewrite can read.
///
/// # Errors
///
/// [`Refusal::NotAnObject`] when it repeats a member name.
fn object_of<'a>(src: &str, node: &'a Node) -> Result<Option<&'a [Member]>, Refusal> {
    let Kind::Object(members) = &node.kind else {
        return Ok(None);
    };
    if unique(src, members) {
        Ok(Some(members))
    } else {
        Err(Refusal::NotAnObject)
    }
}

/// Erases the dialogs, analyses and attachments of the request's party from a
/// vCon in the syntax of core-04, as edits.
fn parts_0_4_0(
    src: &str,
    top: &[Member],
    request: Request,
    edits: &mut Vec<Edit>,
) -> Result<Parts, Refusal> {
    let (party, coarse) = (request.party, request.coarse_times);
    let mut parts = Parts::default();
    // Dialogs: those that name the party. For the analyses and attachments
    // below, every one of them counts as erased, shared or not; a shared one
    // with content to lose is refused by the caller unless the request
    // allows.
    let dialogs = items(src, top, "dialog");
    let mut named = vec![false; dialogs.len()];
    for (n, node) in dialogs.iter().enumerate() {
        let Some(members) = object_of(src, node)? else {
            continue;
        };
        let names = dialog_names(src, members);
        if !names.contains(&party) {
            continue;
        }
        named[n] = true;
        let (gone, loses) = reduced(src, members, DIALOG_KEEP, coarse, edits);
        if loses {
            remove_members(edits, node, members, &gone);
            parts.dialog.erased.push(n);
            if find(src, members, "url").is_some() {
                parts.external.push(n);
            }
            if names.iter().any(|&p| p != party) {
                parts.dialog.shared.push(n);
            }
        }
    }

    for (n, node) in items(src, top, "analysis").iter().enumerate() {
        let Some(members) = object_of(src, node)? else {
            continue;
        };
        let refs = indices(src, members, "dialog");
        if refs.is_empty() {
            parts.not_attributed_analysis.push(n);
            continue;
        }
        let inside = within(&refs, &named);
        if inside == 0 {
            continue;
        }
        let gone = removable(src, members, ANALYSIS_KEEP);
        if gone.iter().any(|&d| d) {
            remove_members(edits, node, members, &gone);
            parts.analysis.erased.push(n);
            if inside < refs.len() {
                parts.analysis.shared.push(n);
            }
        }
    }

    for (n, node) in items(src, top, "attachments").iter().enumerate() {
        let Some(members) = object_of(src, node)? else {
            continue;
        };
        let owner = find(src, members, "party").and_then(|m| as_index(src, &m.value));
        let refs = indices(src, members, "dialog");
        if owner.is_none() && refs.is_empty() {
            parts.not_attributed_attachments.push(n);
            continue;
        }
        let inside = within(&refs, &named);
        if owner != Some(party) && inside == 0 {
            continue;
        }
        let (gone, loses) = reduced(src, members, ATTACHMENT_KEEP, coarse, edits);
        if loses {
            remove_members(edits, node, members, &gone);
            parts.attachments.erased.push(n);
            if owner != Some(party) && (owner.is_some() || inside < refs.len()) {
                parts.attachments.shared.push(n);
            }
        }
    }
    Ok(parts)
}

/// Whose a part is, by the indices that name its parties: the party of the
/// request, another one, or both. The indices themselves are not kept: a
/// session's parties belong to each dialog it lists, and lists copied to
/// each would take memory by the product of their lengths.
#[derive(Debug, Clone, Copy, Default)]
struct Named {
    party: bool,
    other: bool,
}

impl Named {
    fn by(names: &[usize], party: usize) -> Named {
        Named {
            party: names.contains(&party),
            other: names.iter().any(|&name| name != party),
        }
    }

    fn or(self, more: Named) -> Named {
        Named {
            party: self.party || more.party,
            other: self.other || more.other,
        }
    }
}

/// Erases the sessions, events, dialogs, attachments and analyses of the
/// request's party from a vCon in the syntax of core-05, as edits.
///
/// A session **names** the party through its `parties` and `originator`;
/// an event through `party`, `transferee`, `transfer_target` and
/// `contributors`. A dialog names the parties in its own `parties`, those
/// of every session that lists it in `dialog`, and those of every event
/// that points at it: core-05 keeps the receivers of a message in the
/// session and the speakers of a channel in an event. A dialog of a vCon
/// that was stored before the rules were checked may still have the
/// members of core-04 (`originator`, the transfer members,
/// `party_history`); they name the party too.
#[expect(
    clippy::too_many_lines,
    reason = "one pass per array of the vCon, each short; split, the passes would share \
              eight tables through their signatures"
)]
fn parts_0_5_0(
    src: &str,
    top: &[Member],
    request: Request,
    edits: &mut Vec<Edit>,
) -> Result<Parts, Refusal> {
    let (party, coarse) = (request.party, request.coarse_times);
    let mut parts = Parts::default();
    let dialogs = items(src, top, "dialog");
    // Whose each dialog is by the sessions and events that point at it.
    let mut given = vec![Named::default(); dialogs.len()];

    let sessions = items(src, top, "sessions");
    let mut session_named = vec![false; sessions.len()];
    for (n, node) in sessions.iter().enumerate() {
        let Some(members) = object_of(src, node)? else {
            continue;
        };
        let mut names = indices(src, members, "parties");
        names.extend(find(src, members, "originator").and_then(|m| as_index(src, &m.value)));
        let of = Named::by(&names, party);
        for d in indices(src, members, "dialog") {
            if let Some(dialog) = given.get_mut(d) {
                *dialog = dialog.or(of);
            }
        }
        if !of.party {
            continue;
        }
        session_named[n] = true;
        let (gone, mut lost) = reduced(src, members, SESSION_KEEP, coarse, edits);
        if lost {
            remove_members(edits, node, members, &gone);
        }
        // The references of a kept `sessions` member lose their free text.
        if let Some(Kind::Array(references)) = find(src, members, "sessions").map(|m| &m.value.kind)
        {
            for reference in references {
                let Some(fields) = object_of(src, reference)? else {
                    continue;
                };
                let gone = removable(src, fields, SESSION_REFERENCE_KEEP);
                if gone.iter().any(|&d| d) {
                    remove_members(edits, reference, fields, &gone);
                    lost = true;
                }
            }
        }
        if lost {
            parts.sessions.erased.push(n);
            if of.other {
                parts.sessions.shared.push(n);
            }
        }
    }

    if let Some(member) = find(src, top, "events")
        && let Kind::Array(events) = &member.value.kind
    {
        let mut gone = vec![false; events.len()];
        for (n, node) in events.iter().enumerate() {
            let Some(members) = object_of(src, node)? else {
                continue;
            };
            let mut names = indices(src, members, "contributors");
            for name in EVENT_PARTY_MEMBERS {
                names.extend(find(src, members, name).and_then(|m| as_index(src, &m.value)));
            }
            let of = Named::by(&names, party);
            if let Some(d) = find(src, members, "dialog").and_then(|m| as_index(src, &m.value))
                && let Some(dialog) = given.get_mut(d)
            {
                *dialog = dialog.or(of);
            }
            if !of.party {
                continue;
            }
            // An event that has to lose a member is taken out whole, so the
            // edits of its times are kept only when it stays.
            let mut coarser = Vec::new();
            let (takes, loses) = reduced(src, members, EVENT_KEEP, coarse, &mut coarser);
            if takes.iter().any(|&d| d) {
                gone[n] = true;
                parts.events.erased.push(n);
            } else {
                edits.append(&mut coarser);
            }
            if loses && of.other {
                parts.events.shared.push(n);
            }
        }
        if gone.iter().any(|&d| d) {
            let spans: Vec<Range<usize>> = events.iter().map(|e| e.start..e.end).collect();
            remove_spans(edits, &member.value, &spans, &gone, "[]");
        }
    }

    let mut named = vec![false; dialogs.len()];
    for (n, node) in dialogs.iter().enumerate() {
        let Some(members) = object_of(src, node)? else {
            continue;
        };
        let of = Named::by(&dialog_names(src, members), party).or(given[n]);
        if !of.party {
            continue;
        }
        named[n] = true;
        let (gone, loses) = reduced(src, members, DIALOG_KEEP_0_5_0, coarse, edits);
        if loses {
            remove_members(edits, node, members, &gone);
            parts.dialog.erased.push(n);
            if find(src, members, "url").is_some() {
                parts.external.push(n);
            }
            if of.other {
                parts.dialog.shared.push(n);
            }
        }
    }

    // Attachments: by `party`, by `dialog` and by `session`.
    let attachments = items(src, top, "attachments");
    let mut attachment_named = vec![false; attachments.len()];
    for (n, node) in attachments.iter().enumerate() {
        let Some(members) = object_of(src, node)? else {
            continue;
        };
        let owner = find(src, members, "party").and_then(|m| as_index(src, &m.value));
        let of_dialogs = indices(src, members, "dialog");
        let of_sessions = indices(src, members, "session");
        let total = of_dialogs.len() + of_sessions.len();
        if owner.is_none() && total == 0 {
            parts.not_attributed_attachments.push(n);
            continue;
        }
        let inside = within(&of_dialogs, &named) + within(&of_sessions, &session_named);
        if owner != Some(party) && inside == 0 {
            continue;
        }
        attachment_named[n] = true;
        let (gone, loses) = reduced(src, members, ATTACHMENT_KEEP_0_5_0, coarse, edits);
        if loses {
            remove_members(edits, node, members, &gone);
            parts.attachments.erased.push(n);
            if owner != Some(party) && (owner.is_some() || inside < total) {
                parts.attachments.shared.push(n);
            }
        }
    }

    // Analyses: by `dialog`, `sessions`, `attachment` and `analysis`
    // (core-05 4.7.2 to 4.7.5). An analysis of an analysis of the party is
    // of the party, so the last is followed, each analysis once, from those
    // that are of the party to those that refer to them.
    let analyses = items(src, top, "analysis");
    let mut sources = Vec::with_capacity(analyses.len());
    for node in analyses {
        sources.push(object_of(src, node)?.map(|members| {
            let of_dialogs = indices(src, members, "dialog");
            let of_sessions = indices(src, members, "sessions");
            let of_attachments = indices(src, members, "attachment");
            (
                members,
                within(&of_dialogs, &named)
                    + within(&of_sessions, &session_named)
                    + within(&of_attachments, &attachment_named),
                of_dialogs.len() + of_sessions.len() + of_attachments.len(),
                indices(src, members, "analysis"),
            )
        }));
    }
    let mut analysis_named: Vec<bool> = sources
        .iter()
        .map(|source| source.as_ref().is_some_and(|(_, inside, ..)| *inside > 0))
        .collect();
    let mut referring: Vec<Vec<usize>> = vec![Vec::new(); analyses.len()];
    for (n, source) in sources.iter().enumerate() {
        for &of in source.iter().flat_map(|(.., of_analyses)| of_analyses) {
            if let Some(those) = referring.get_mut(of) {
                those.push(n);
            }
        }
    }
    let mut follow: Vec<usize> = (0..analyses.len()).filter(|&n| analysis_named[n]).collect();
    while let Some(of) = follow.pop() {
        for &n in &referring[of] {
            if !analysis_named[n] {
                analysis_named[n] = true;
                follow.push(n);
            }
        }
    }
    for (n, (node, source)) in analyses.iter().zip(&sources).enumerate() {
        let Some((members, inside, others, of_analyses)) = source else {
            continue;
        };
        let total = others + of_analyses.len();
        if total == 0 {
            parts.not_attributed_analysis.push(n);
            continue;
        }
        if !analysis_named[n] {
            continue;
        }
        let gone = removable(src, members, ANALYSIS_KEEP_0_5_0);
        if gone.iter().any(|&d| d) {
            remove_members(edits, node, members, &gone);
            parts.analysis.erased.push(n);
            if inside + within(of_analyses, &analysis_named) < total {
                parts.analysis.shared.push(n);
            }
        }
    }
    Ok(parts)
}

/// How many of `refs` are indices that `named` marks.
fn within(refs: &[usize], named: &[bool]) -> usize {
    refs.iter()
        .filter(|&&index| named.get(index).copied().unwrap_or(false))
        .count()
}

/// Adds to `edits` the removal of every member but `ref` and `type` from
/// each entry of `redacted_strings` whose references were all in text the
/// edits erase: its `orig` is the substring itself (core-05 4.8.3), and no
/// text is left that it stands for. `body` is the input and `edits` what
/// the rewrite does to it so far.
fn orphaned_origs(
    src: &str,
    top: &[Member],
    body: &[u8],
    edits: &mut Vec<Edit>,
) -> Result<(), Refusal> {
    let entries = items(src, top, "redacted_strings");
    if entries.is_empty() {
        return Ok(());
    }
    let Ok(Value::Object(before)) = serde_json::from_slice::<Value>(body) else {
        return Err(Refusal::NotAnObject);
    };
    let after = apply(body, edits)?;
    let Ok(Value::Object(after)) = serde_json::from_slice::<Value>(&after) else {
        return Err(Refusal::NotAnObject);
    };
    let redacted = RedactedStrings::of(&before);
    let mut was = BTreeSet::new();
    let mut is = BTreeSet::new();
    references(&before, &redacted, &mut was);
    references(&after, &redacted, &mut is);
    was.retain(|reference| !is.contains(reference));
    if was.is_empty() {
        return Ok(());
    }
    for entry in entries {
        let Some(fields) = object_of(src, entry)? else {
            continue;
        };
        let reference = find(src, fields, "ref")
            .and_then(|m| as_index(src, &m.value))
            .and_then(|reference| u32::try_from(reference).ok());
        if reference.is_some_and(|reference| was.contains(&reference)) {
            let gone = removable(src, fields, REDACTED_STRING_KEEP);
            if gone.iter().any(|&d| d) {
                remove_members(edits, entry, fields, &gone);
            }
        }
    }
    Ok(())
}

/// Adds the `ref` of every reference to a redacted string in the string
/// values of `vcon`, but for those of `redacted_strings` itself.
fn references(
    vcon: &serde_json::Map<String, Value>,
    redacted: &RedactedStrings<'_>,
    out: &mut BTreeSet<u32>,
) {
    fn walk(value: &Value, redacted: &RedactedStrings<'_>, out: &mut BTreeSet<u32>) {
        match value {
            Value::String(text) => {
                out.extend(redacted.pieces(text).filter_map(|piece| match piece {
                    Piece::Redacted(entry) => Some(entry.reference),
                    _ => None,
                }))
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, redacted, out)),
            Value::Object(members) => members.values().for_each(|item| walk(item, redacted, out)),
            _ => {}
        }
    }
    for (name, value) in vcon {
        if name != "redacted_strings" {
            walk(value, redacted, out);
        }
    }
}

/// The text of party `index` of the vCon in `body`, as the body holds it.
///
/// # Errors
///
/// [`Refusal::NotAnObject`] when the body is not one JSON object, and
/// [`Refusal::PartyNotFound`] when it has no such party.
pub fn party_text(body: &[u8], index: usize) -> Result<&str, Refusal> {
    let src = std::str::from_utf8(body).map_err(|_| Refusal::NotAnObject)?;
    let root = Parser::parse(src).ok_or(Refusal::NotAnObject)?;
    let Kind::Object(top) = &root.kind else {
        return Err(Refusal::NotAnObject);
    };
    let party = match find(src, top, "parties").map(|m| &m.value.kind) {
        Some(Kind::Array(items)) => items.get(index),
        _ => None,
    }
    .ok_or(Refusal::PartyNotFound)?;
    Ok(&src[party.start..party.end])
}

/// Whether `party`, a party's JSON text, is the placeholder an erasure
/// leaves: an object with no member.
#[must_use]
pub fn is_placeholder(party: &str) -> bool {
    matches!(serde_json::from_str::<Value>(party), Ok(Value::Object(members)) if members.is_empty())
}

/// The keyed fingerprint of an erased party, as an `erase_party` record
/// states it: the id of `key` (16 hex digits), a colon, and the
/// HMAC-SHA256 under `key` of the party's canonical JSON (64 hex digits).
/// `key` is the tenant's fingerprint key (`envelope::fingerprint_key`), so
/// the fingerprint names no one to a reader without the tenant key, and
/// the same party gives the same fingerprint however its text is spaced
/// or its members ordered. None when `party` is not JSON.
#[must_use]
pub fn fingerprint(key: &Key, party: &str) -> Option<String> {
    let value: Value = serde_json::from_str(party).ok()?;
    let mut text = String::with_capacity(party.len());
    canonical(&value, &mut text);
    let mac = envelope::hmac_sha256(key, text.as_bytes());
    Some(format!("{}:{}", key.id(), crate::audit::chain::hex(&mac)))
}

/// `value` as canonical JSON, appended to `out`: no white space, the
/// members of each object sorted by their names' UTF-8 bytes, a string as
/// serde_json escapes it (`"`, `\` and control characters only), and a
/// number as serde_json writes it (an integer in decimal, any other number
/// in the shortest form that reads back as the same double).
fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(members) => {
            let mut sorted: Vec<_> = members.iter().collect();
            sorted.sort_unstable_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            out.push('{');
            for (i, (name, item)) in sorted.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                string(name, out);
                out.push(':');
                canonical(item, out);
            }
            out.push('}');
        }
    }
}

/// `s` as a JSON string, as serde_json writes one.
fn string(s: &str, out: &mut String) {
    out.push_str(&serde_json::to_string(s).expect("a string always serializes"));
}

/// The parts of one kind that the rewrite erased, and which of them are
/// shared with another party.
#[derive(Default)]
struct Found {
    erased: Vec<usize>,
    shared: Vec<usize>,
}

/// One change to the body: the bytes `start..end` become `text`.
struct Edit {
    start: usize,
    end: usize,
    text: Cow<'static, str>,
}

impl Edit {
    fn replace(node: &Node, text: &'static str) -> Edit {
        Edit {
            start: node.start,
            end: node.end,
            text: Cow::Borrowed(text),
        }
    }

    fn delete(start: usize, end: usize) -> Edit {
        Edit {
            start,
            end,
            text: Cow::Borrowed(""),
        }
    }
}

/// Applies `edits` to `body`. The edits never overlap by construction; if
/// two did, the body is refused rather than written with data left in it.
fn apply(body: &[u8], edits: &mut [Edit]) -> Result<Vec<u8>, Refusal> {
    edits.sort_by_key(|e| (e.start, e.end));
    let mut out = Vec::with_capacity(body.len());
    let mut cursor = 0;
    for edit in edits.iter() {
        if edit.start < cursor || edit.end < edit.start {
            return Err(Refusal::NotAnObject);
        }
        out.extend_from_slice(&body[cursor..edit.start]);
        out.extend_from_slice(edit.text.as_bytes());
        cursor = edit.end;
    }
    out.extend_from_slice(&body[cursor..]);
    Ok(out)
}

/// The time of a rewrite as a vCon's `updated_at` holds it: RFC 3339, in
/// UTC, to the second.
fn stamp(now: OffsetDateTime) -> String {
    crate::audit::rfc3339(now.replace_nanosecond(0).unwrap_or(now))
}

/// The value of a member the rewrite adds to the top-level object.
enum Added {
    /// `{"type": "party-erasure"}`: the value of `redacted` in a vCon of
    /// 0.4.0 and of `redacted_from` in one of 0.5.0, with no `uuid`, since
    /// no less redacted version exists once the erasure is done (core-05
    /// 4.1.8).
    Marker,
    /// JSON text, written as it is.
    Text(String),
}

/// The edit that adds `members`, in their order, as the new last members
/// of the top-level object, which has at least one member. The separator
/// and spacing are those of the member before them, so a formatted body
/// stays formatted. None when there is nothing to add.
fn last_members(src: &str, root: &Node, top: &[Member], members: &[(&str, Added)]) -> Option<Edit> {
    if members.is_empty() {
        return None;
    }
    let (separator, at) = match top {
        [.., prev, last] => (src[prev.value.end..last.start].to_owned(), last.value.end),
        [only] => (
            format!(",{}", &src[root.start + 1..only.start]),
            only.value.end,
        ),
        [] => return None,
    };
    let space = if separator.bytes().any(is_space) {
        " "
    } else {
        ""
    };
    let mut text = String::new();
    for (name, value) in members {
        text.push_str(&separator);
        text.push_str(&format!("\"{name}\":{space}"));
        match value {
            Added::Marker => text.push_str(&format!("{{\"type\":{space}\"party-erasure\"}}")),
            Added::Text(value) => text.push_str(value),
        }
    }
    Some(Edit {
        start: at,
        end: at,
        text: Cow::Owned(text),
    })
}

/// Which members of an object the allow-list `keep` does not name.
fn removable(src: &str, members: &[Member], keep: &[&str]) -> Vec<bool> {
    members
        .iter()
        .map(|m| !keep.contains(&key(src, m).as_ref()))
        .collect()
}

/// Edits that remove the members flagged in `gone` from the object `node`,
/// together with the comma and white space that join them to their
/// neighbours, and leave the separators between kept members as they were.
/// An object that loses every member becomes `{}`.
fn remove_members(edits: &mut Vec<Edit>, node: &Node, members: &[Member], gone: &[bool]) {
    let spans: Vec<Range<usize>> = members.iter().map(|m| m.start..m.value.end).collect();
    remove_spans(edits, node, &spans, gone, "{}");
}

/// Edits that remove from the container `node` the members or elements
/// whose `spans` are flagged in `gone`, with the comma and white space
/// that join each to its neighbours. A container that loses everything
/// becomes `empty`.
fn remove_spans(
    edits: &mut Vec<Edit>,
    node: &Node,
    spans: &[Range<usize>],
    gone: &[bool],
    empty: &'static str,
) {
    if gone.iter().all(|&d| d) {
        edits.push(Edit::replace(node, empty));
        return;
    }
    let mut k = 0;
    while k < spans.len() {
        if !gone[k] {
            k += 1;
            continue;
        }
        let first = k;
        while k < spans.len() && gone[k] {
            k += 1;
        }
        let end = spans[k - 1].end;
        match (
            spans.get(k),
            first.checked_sub(1).and_then(|p| spans.get(p)),
        ) {
            // A run with a kept one after it goes with the white space up
            // to that one's start.
            (Some(next), _) => edits.push(Edit::delete(spans[first].start, next.start)),
            // The last run goes with the comma and white space before it.
            (None, Some(prev)) => edits.push(Edit::delete(prev.end, end)),
            // Not reached: a container that loses everything is replaced
            // above.
            (None, None) => edits.push(Edit::replace(node, empty)),
        }
    }
}

/// The parties a dialog names itself: through `parties`, and through the
/// members of core-04 `originator`, `transferee`, `transferor`,
/// `transfer_target` and `party_history[].party`.
fn dialog_names(src: &str, members: &[Member]) -> Vec<usize> {
    let mut found = Vec::new();
    for m in members {
        let name = key(src, m);
        match name.as_ref() {
            // An index, or one entry per channel: an index, an array of
            // indices, or null.
            "parties" => index_leaves(src, &m.value, 2, &mut found),
            n if DIALOG_PARTY_MEMBERS.contains(&n) => index_leaves(src, &m.value, 0, &mut found),
            "party_history" => {
                if let Kind::Array(entries) = &m.value.kind {
                    for entry in entries {
                        if let Kind::Object(fields) = &entry.kind {
                            for f in fields.iter().filter(|f| key(src, f) == "party") {
                                index_leaves(src, &f.value, 0, &mut found);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    found
}

/// The indices the member `name` of an object holds: one index, or an
/// array of them. None if it has no such member, or the member holds no
/// index.
fn indices(src: &str, members: &[Member], name: &str) -> Vec<usize> {
    let mut found = Vec::new();
    if let Some(member) = find(src, members, name) {
        index_leaves(src, &member.value, 1, &mut found);
    }
    found
}

/// Pushes the indices `node` holds: itself if it is an index, and, for
/// `levels` levels of arrays, the indices of its elements. Anything else,
/// such as a null, a string or a number that is not a non-negative whole
/// one, names no party and no dialog.
fn index_leaves(src: &str, node: &Node, levels: usize, out: &mut Vec<usize>) {
    match &node.kind {
        Kind::Number => out.extend(as_index(src, node)),
        Kind::Array(elements) if levels > 0 => {
            for element in elements {
                index_leaves(src, element, levels - 1, out);
            }
        }
        _ => {}
    }
}

/// The value of a number node written as a non-negative whole number. Text
/// with a sign, a fraction or an exponent does not parse as one.
fn as_index(src: &str, node: &Node) -> Option<usize> {
    match node.kind {
        Kind::Number => src[node.start..node.end].parse().ok(),
        _ => None,
    }
}

/// The elements of the top-level array `name`, none if it is missing or not
/// an array.
fn items<'a>(src: &str, top: &'a [Member], name: &str) -> &'a [Node] {
    match find(src, top, name).map(|m| &m.value.kind) {
        Some(Kind::Array(elements)) => elements,
        _ => &[],
    }
}

/// The first member called `name`.
fn find<'a>(src: &str, members: &'a [Member], name: &str) -> Option<&'a Member> {
    members.iter().find(|m| key(src, m) == name)
}

/// Whether no two members have the same name.
fn unique(src: &str, members: &[Member]) -> bool {
    let mut names: Vec<Cow<'_, str>> = members.iter().map(|m| key(src, m)).collect();
    names.sort_unstable();
    names.windows(2).all(|pair| pair[0] != pair[1])
}

/// A member's name, with its escapes resolved.
fn key<'a>(src: &'a str, member: &Member) -> Cow<'a, str> {
    let raw = &src[member.start + 1..member.key_end - 1];
    if raw.contains('\\') {
        Cow::Owned(unescape(raw))
    } else {
        Cow::Borrowed(raw)
    }
}

/// The text of a JSON string's inside, which the scanner has checked. A
/// surrogate that has no partner becomes U+FFFD.
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let high = hex4(&mut chars);
                let unit = match high {
                    Some(0xd800..=0xdbff) => {
                        let mut ahead = chars.clone();
                        let low = (ahead.next() == Some('\\') && ahead.next() == Some('u'))
                            .then(|| hex4(&mut ahead))
                            .flatten()
                            .filter(|l| (0xdc00..=0xdfff).contains(l));
                        match (high, low) {
                            (Some(h), Some(l)) => {
                                chars = ahead;
                                Some(0x10000 + ((h - 0xd800) << 10) + (l - 0xdc00))
                            }
                            _ => None,
                        }
                    }
                    other => other,
                };
                out.push(unit.and_then(char::from_u32).unwrap_or('\u{FFFD}'));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Four hexadecimal digits as a number.
fn hex4(chars: &mut std::str::Chars<'_>) -> Option<u32> {
    let mut value = 0;
    for _ in 0..4 {
        value = value * 16 + chars.next()?.to_digit(16)?;
    }
    Some(value)
}

const fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

/// A scanned JSON value and the bytes it spans.
struct Node {
    start: usize,
    end: usize,
    kind: Kind,
}

enum Kind {
    Object(Vec<Member>),
    Array(Vec<Node>),
    Number,
    /// A string, `true`, `false` or `null`: nothing the rewrite reads.
    Other,
}

/// An object member: `start` is its key's opening quote, `key_end` is just
/// after the key's closing quote.
struct Member {
    start: usize,
    key_end: usize,
    value: Node,
}

/// A strict JSON scanner that records spans.
struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    /// Scans `src`, which must be one JSON value and nothing else. None too
    /// for one whose values would take more memory than a vCon's may. A node is
    /// larger than a value, so the nodes can take up to some 1.6 times what was
    /// counted.
    fn parse(src: &str) -> Option<Node> {
        vcon::read::json_memory(src.as_bytes(), vcon::read::MAX_JSON_MEMORY)?;
        let mut p = Parser {
            bytes: src.as_bytes(),
            pos: 0,
        };
        p.space();
        let node = p.value(1)?;
        p.space();
        (p.pos == p.bytes.len()).then_some(node)
    }

    fn space(&mut self) {
        while self.bytes.get(self.pos).copied().is_some_and(is_space) {
            self.pos += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.bytes.get(self.pos) == Some(&byte);
        if found {
            self.pos += 1;
        }
        found
    }

    fn value(&mut self, depth: usize) -> Option<Node> {
        if depth > MAX_DEPTH {
            return None;
        }
        let start = self.pos;
        let kind = match *self.bytes.get(self.pos)? {
            b'{' => self.object(depth)?,
            b'[' => self.array(depth)?,
            b'"' => {
                self.string()?;
                Kind::Other
            }
            b't' => self.word(b"true")?,
            b'f' => self.word(b"false")?,
            b'n' => self.word(b"null")?,
            b'-' | b'0'..=b'9' => {
                self.number()?;
                Kind::Number
            }
            _ => return None,
        };
        Some(Node {
            start,
            end: self.pos,
            kind,
        })
    }

    fn word(&mut self, word: &[u8]) -> Option<Kind> {
        let end = self.pos + word.len();
        if self.bytes.get(self.pos..end)? == word {
            self.pos = end;
            Some(Kind::Other)
        } else {
            None
        }
    }

    fn object(&mut self, depth: usize) -> Option<Kind> {
        self.pos += 1;
        let mut members = Vec::new();
        self.space();
        if self.eat(b'}') {
            return Some(Kind::Object(members));
        }
        loop {
            self.space();
            let start = self.pos;
            if self.bytes.get(start) != Some(&b'"') {
                return None;
            }
            self.string()?;
            let key_end = self.pos;
            self.space();
            if !self.eat(b':') {
                return None;
            }
            self.space();
            let value = self.value(depth + 1)?;
            members.push(Member {
                start,
                key_end,
                value,
            });
            self.space();
            if self.eat(b'}') {
                return Some(Kind::Object(members));
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<Kind> {
        self.pos += 1;
        let mut elements = Vec::new();
        self.space();
        if self.eat(b']') {
            return Some(Kind::Array(elements));
        }
        loop {
            self.space();
            elements.push(self.value(depth + 1)?);
            self.space();
            if self.eat(b']') {
                return Some(Kind::Array(elements));
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }

    fn string(&mut self) -> Option<()> {
        self.pos += 1;
        loop {
            match *self.bytes.get(self.pos)? {
                b'"' => {
                    self.pos += 1;
                    return Some(());
                }
                b'\\' => match *self.bytes.get(self.pos + 1)? {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => self.pos += 2,
                    b'u' => {
                        let digits = self.bytes.get(self.pos + 2..self.pos + 6)?;
                        if !digits.iter().all(u8::is_ascii_hexdigit) {
                            return None;
                        }
                        self.pos += 6;
                    }
                    _ => return None,
                },
                0..=0x1f => return None,
                _ => self.pos += 1,
            }
        }
    }

    fn digits(&mut self) -> Option<()> {
        let from = self.pos;
        while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
            self.pos += 1;
        }
        (self.pos > from).then_some(())
    }

    fn number(&mut self) -> Option<()> {
        self.eat(b'-');
        if !self.eat(b'0') {
            if !matches!(self.bytes.get(self.pos), Some(b'1'..=b'9')) {
                return None;
            }
            self.digits()?;
        }
        if self.eat(b'.') {
            self.digits()?;
        }
        if self.eat(b'e') || self.eat(b'E') {
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            self.digits()?;
        }
        Some(())
    }
}
