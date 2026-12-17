// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rules of an unsigned 0.4.0 vCon: draft-ietf-vcon-vcon-core-04,
//! sections 2, 4 and 5.4, in the order of the draft. A section number in
//! an id is that draft's, so `4.3.4-range` here is the `parties` of a
//! dialog, which core-05 has in its section 4.5.4.
//!
//! 0.4.0 has no sessions and no events: its members of those names, like
//! any other name the draft does not define, are not read.

use super::checks::{self as c, Shape};
use super::{Kind, Rule};

/// The links to a prior vCon in 0.4.0.
const LINKS: [&str; 2] = ["redacted", "amended"];

/// The one warning of a 0.4.0 vCon: a note of this crate, not a statement
/// of core-04 (`crate::rules::advice`).
pub(super) static ADVICE: &[Rule] = &[Rule::new(
    "4.3.4-channels-unread",
    Kind::Dialog,
    "Not a statement of the draft: the inline body of a recording is in no format \
     whose channels vcon-server counts (WAV, FLAC, Ogg Opus, Ogg Vorbis, MP3), so rule \
     4.3.4-channels was not checked.",
    c::channels_unread,
)];

pub(super) static RULES: &[Rule] = &[
    Rule::new(
        "5.4-unsigned-marker",
        Kind::NotInVersion,
        "An unsigned vCon has parties, dialog, analysis or attachments: 0.4.0 has no \
         sessions and no events to tell the form by.",
        c::marker_of_0_4_0,
    ),
    Rule::new(
        "4.1.1-present",
        Kind::Version,
        "vcon is present. Stricter reading: the member has no \"(optional)\" mark.",
        |v| c::present(v, "vcon"),
    ),
    Rule::new(
        "4.1.1-value",
        Kind::Version,
        "vcon is the string \"0.4.0\".",
        |v| c::vcon_value(v, "0.4.0"),
    ),
    Rule::new(
        "4.1.2-present",
        Kind::MissingUuid,
        "uuid is present.",
        |v| c::present(v, "uuid"),
    ),
    Rule::new("4.1.2-type", Kind::BadUuid, "uuid is a string.", |v| {
        c::string(v, "uuid")
    }),
    Rule::new(
        "4.1.2-uuid-syntax",
        Kind::BadUuid,
        "uuid is in the text form of RFC 9562: 8-4-4-4-12 hexadecimal digits.",
        c::uuid_syntax,
    ),
    Rule::new(
        "4.1.3-type",
        Kind::Extensions,
        "extensions is an array of strings.",
        |v| c::names(v, "extensions"),
    ),
    Rule::new(
        "4.1.4-type",
        Kind::BadCritical,
        "critical is an array of strings.",
        |v| c::names(v, "critical"),
    ),
    Rule::new(
        "4.1.4-legacy-type",
        Kind::BadCritical,
        "must_support, the name critical had before 0.4.0, is an array of strings. \
         Stricter than the draft, which has no such member.",
        |v| c::names(v, "must_support"),
    ),
    Rule::new(
        "4.1.4-legacy",
        Kind::UnsupportedExtension,
        "The reader supports every extension that must_support names. Stricter than the \
         draft, which has no such member.",
        c::must_support,
    ),
    Rule::new(
        "4.1.4-refuse",
        Kind::UnsupportedExtension,
        "The reader supports every extension that critical names.",
        c::critical_supported,
    ),
    Rule::new(
        "4.1.5-present",
        Kind::MissingCreatedAt,
        "created_at is present.",
        |v| c::present(v, "created_at"),
    ),
    Rule::new("4.1.5-type", Kind::Date, "created_at is a string.", |v| {
        c::string(v, "created_at")
    }),
    Rule::new(
        "4.1.5-date",
        Kind::Date,
        "created_at is an RFC 3339 date and time with an offset.",
        |v| c::date(v, "created_at"),
    ),
    Rule::new("4.1.6-type", Kind::Date, "updated_at is a string.", |v| {
        c::string(v, "updated_at")
    }),
    Rule::new(
        "4.1.6-date",
        Kind::Date,
        "updated_at is an RFC 3339 date and time with an offset.",
        |v| c::date(v, "updated_at"),
    ),
    Rule::new(
        "4.1.7-type",
        Kind::MemberType,
        "subject is a string.",
        |v| c::string(v, "subject"),
    ),
    Rule::new(
        "4.1.8-exclusive",
        Kind::PriorVersion,
        "redacted and amended are not both present.",
        |v| c::exclusive(v, "redacted", "amended"),
    ),
    Rule::new(
        "4.1.8-redacted-type",
        Kind::PriorVersion,
        "redacted is an object with a string type. Stricter reading: type has no \
         \"(optional)\" mark.",
        |v| c::link_type(v, "redacted"),
    ),
    Rule::new(
        "4.1.8-redacted-hash",
        Kind::PriorVersion,
        "redacted has content_hash when it has url.",
        |v| c::link_hash(v, "redacted"),
    ),
    Rule::new(
        "4.1.9-amended-uuid",
        Kind::PriorVersion,
        "amended is an object with uuid or url. Stricter reading of \"optional if \
         external reference provided\".",
        |v| c::link_uuid(v, "amended"),
    ),
    Rule::new(
        "4.1.9-amended-hash",
        Kind::PriorVersion,
        "amended has content_hash when it has url.",
        |v| c::link_hash(v, "amended"),
    ),
    Rule::new(
        "4.1.10-type",
        Kind::MemberType,
        "parties is an array of objects.",
        |v| c::objects(v, "parties"),
    ),
    Rule::new(
        "4.1.11-type",
        Kind::MemberType,
        "dialog is an array of objects.",
        |v| c::objects(v, "dialog"),
    ),
    Rule::new(
        "4.1.12-type",
        Kind::MemberType,
        "analysis is an array of objects.",
        |v| c::objects(v, "analysis"),
    ),
    Rule::new(
        "4.1.13-type",
        Kind::MemberType,
        "attachments is an array of objects.",
        |v| c::objects(v, "attachments"),
    ),
    Rule::new(
        "4.2-types",
        Kind::Party,
        "A party's tel, sip, stir, mailto, name, did, validation, gmlpos, uuid, type, org \
         and dept are strings.",
        |v| c::strings(v, "parties", &c::PARTY_STRINGS),
    ),
    Rule::new(
        "4.2.6-did",
        Kind::Party,
        "A party's did is a DID. Stricter reading: not a DID URL with a path, a query or \
         a fragment.",
        c::party_did,
    ),
    Rule::new(
        "4.2.9-civic",
        Kind::Party,
        "A party's civicaddress is an object of strings whose names are in lower case.",
        c::party_civic_address,
    ),
    Rule::new(
        "4.3.1-type",
        Kind::Dialog,
        "A dialog has a string type.",
        |v| c::each_has_str(v, "dialog", "type"),
    ),
    Rule::new(
        "4.3.1-values",
        Kind::Dialog,
        "A dialog's type is recording, recording-set, text, transfer or incomplete.",
        c::dialog_types_of_0_4_0,
    ),
    Rule::new(
        "4.3.1-table1-x",
        Kind::Dialog,
        "A dialog has no member that Table 1 marks X for its type.",
        c::table_1,
    ),
    Rule::new(
        "4.3.2-date",
        Kind::Date,
        "A dialog's start is an RFC 3339 date and time with an offset.",
        |v| c::dates(v, "dialog", "start"),
    ),
    Rule::new(
        "4.3.3-duration",
        Kind::Dialog,
        "A dialog's duration is a number of seconds that is not negative.",
        |v| c::durations(v, "dialog"),
    ),
    Rule::new(
        "4.3.4-range",
        Kind::Index,
        "A dialog's parties is an index of parties, an array of them, or an array with an \
         index, an array of indices or null for each channel.",
        |v| c::refs(v, "dialog", "parties", Shape::Channels, "parties"),
    ),
    Rule::new(
        "4.3.4-channels",
        Kind::Dialog,
        "A recording of two or more channels has parties: an array of one entry per \
         channel. The channels are counted from the header of an inline base64url body \
         in WAV, FLAC, Ogg Opus, Ogg Vorbis or MP3. Stricter reading: such a recording \
         with no parties breaks the rule.",
        c::recording_channels,
    ),
    Rule::new(
        "4.3.5-range",
        Kind::Index,
        "A dialog's originator is an index of parties.",
        |v| c::refs(v, "dialog", "originator", Shape::One, "parties"),
    ),
    Rule::new(
        "4.3.6-must",
        Kind::Dialog,
        "A recording-set dialog has recordings.",
        |v| c::type_has(v, "recording-set", "recordings"),
    ),
    Rule::new(
        "4.3.6-range",
        Kind::Index,
        "A dialog's recordings is an array of indices of dialog.",
        |v| c::refs(v, "dialog", "recordings", Shape::Many, "dialog"),
    ),
    Rule::new(
        "4.3.7-range",
        Kind::Index,
        "A dialog's recording_set is an index of dialog.",
        |v| c::refs(v, "dialog", "recording_set", Shape::One, "dialog"),
    ),
    Rule::new(
        "4.3.8-inline",
        Kind::Dialog,
        "A recording or text dialog with a body has mediatype.",
        c::dialog_inline_mediatype,
    ),
    Rule::new(
        "4.3.11-must",
        Kind::Dialog,
        "An incomplete dialog has disposition.",
        |v| c::type_has(v, "incomplete", "disposition"),
    ),
    Rule::new(
        "4.3.11-values",
        Kind::Dialog,
        "A dialog's disposition is no-answer, congestion, failed, busy, hung-up or \
         voicemail-no-message.",
        c::dispositions_of_0_4_0,
    ),
    Rule::new(
        "4.3.12-session-id",
        Kind::Dialog,
        "A dialog's session_id is a SessionId, or an array that follows the dialog's \
         parties entry for entry. Stricter reading of \"MUST correlate\".",
        c::dialog_session_id,
    ),
    Rule::new(
        "4.3.13-type",
        Kind::MemberType,
        "A dialog's party_history is an array of objects.",
        c::history_type,
    ),
    Rule::new(
        "4.3.13-party",
        Kind::Index,
        "A party history entry has party, an index of parties.",
        c::history_party,
    ),
    Rule::new(
        "4.3.13-time",
        Kind::Date,
        "A party history entry has time, an RFC 3339 date and time with an offset.",
        c::history_time,
    ),
    Rule::new(
        "4.3.13-event",
        Kind::Dialog,
        "A party history entry has event, one of join, drop, hold, unhold, mute, unmute, \
         keydown and keyup, and a string button for keydown and keyup.",
        c::history_event,
    ),
    Rule::new(
        "4.3.14-range",
        Kind::Index,
        "A dialog's transferee, transferor and transfer_target are indices of parties, \
         and its original, consultation and target_dialog indices of dialog.",
        c::transfer_refs,
    ),
    Rule::new(
        "4.3-types",
        Kind::Dialog,
        "A dialog's filename, application, message_id and disposition are strings.",
        |v| {
            c::strings(
                v,
                "dialog",
                &["filename", "application", "message_id", "disposition"],
            )
        },
    ),
    Rule::new(
        "4.4.2-start",
        Kind::Attachment,
        "An attachment has start: the member has no \"(optional)\" mark, and the schema \
         of the draft requires it.",
        |v| c::each_has(v, "attachments", "start"),
    ),
    Rule::new(
        "4.4.2-date",
        Kind::Date,
        "An attachment's start is an RFC 3339 date and time with an offset.",
        |v| c::dates(v, "attachments", "start"),
    ),
    Rule::new(
        "4.4.3-party",
        Kind::Attachment,
        "An attachment has party.",
        |v| c::each_has(v, "attachments", "party"),
    ),
    Rule::new(
        "4.4.3-range",
        Kind::Index,
        "An attachment's party is an index of parties.",
        |v| c::refs(v, "attachments", "party", Shape::One, "parties"),
    ),
    Rule::new(
        "4.4.4-dialog",
        Kind::Attachment,
        "An attachment has dialog. Stricter reading: the member has no \"(optional)\" \
         mark.",
        |v| c::each_has(v, "attachments", "dialog"),
    ),
    Rule::new(
        "4.4.4-range",
        Kind::Index,
        "An attachment's dialog is an index of dialog.",
        |v| c::refs(v, "attachments", "dialog", Shape::One, "dialog"),
    ),
    Rule::new(
        "4.4.5-inline",
        Kind::Attachment,
        "An attachment with a body has mediatype.",
        c::attachment_inline_mediatype,
    ),
    Rule::new(
        "4.4-types",
        Kind::Attachment,
        "An attachment's purpose and filename are strings.",
        |v| c::strings(v, "attachments", &["purpose", "filename"]),
    ),
    Rule::new(
        "4.5.2-range",
        Kind::Index,
        "An analysis's dialog is an index of dialog, or an array of them.",
        |v| c::refs(v, "analysis", "dialog", Shape::Either, "dialog"),
    ),
    Rule::new(
        "4.5.3-range",
        Kind::Index,
        "An analysis's attachment is an index of attachments, or an array of them.",
        |v| c::refs(v, "analysis", "attachment", Shape::Either, "attachments"),
    ),
    Rule::new(
        "4.5.1-type",
        Kind::Analysis,
        "An analysis has a string type: the member has no \"(optional)\" mark, and the \
         schema of the draft requires it.",
        |v| c::each_has_str(v, "analysis", "type"),
    ),
    Rule::new(
        "4.5.6-vendor",
        Kind::Analysis,
        "An analysis has a string vendor.",
        |v| c::each_has_str(v, "analysis", "vendor"),
    ),
    Rule::new(
        "4.5-types",
        Kind::Analysis,
        "An analysis's type, filename, product and schema are strings.",
        |v| c::strings(v, "analysis", &["type", "filename", "product", "schema"]),
    ),
    Rule::new(
        "2.2-mediatype",
        Kind::Mediatype,
        "A mediatype is a string of a type, a slash and a subtype.",
        c::mediatype,
    ),
    Rule::new(
        "2.2-content-hash",
        Kind::Content,
        "A content_hash is a hash, or an array of them: an algorithm in lower-case \
         letters and digits, a hyphen, and the digest in base64url.",
        |v| c::content_hash(v, &LINKS),
    ),
    Rule::new(
        "2.3.2-encoding",
        Kind::Content,
        "An object with a body that is not empty has encoding, a string.",
        c::encoding,
    ),
    Rule::new(
        "2.3.2-values",
        Kind::Content,
        "An encoding is base64url, json or none.",
        c::encodings,
    ),
    Rule::new(
        "2.3.2-body",
        Kind::Content,
        "A body under the encoding base64url is a string in base64url without padding, \
         and one under none is a string.",
        c::body,
    ),
    Rule::new(
        "2.4-content-hash",
        Kind::Content,
        "An object with url has content_hash.",
        c::url_hash,
    ),
    Rule::new(
        "2.4.1-https",
        Kind::Content,
        "A url is a string that holds an https URL.",
        |v| c::https(v, &LINKS),
    ),
    Rule::new(
        "2.4.2-inline",
        Kind::Content,
        "A content_hash beside a body, with no url, is the hash of the body: of its decoded \
         bytes under base64url, of its text under none. Stricter reading: the draft defines \
         the hash for the file at a url.",
        c::content_hash_inline,
    ),
];
