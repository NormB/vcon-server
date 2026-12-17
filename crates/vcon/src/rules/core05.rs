// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rules of an unsigned 0.5.0 vCon: draft-ietf-vcon-vcon-core-05,
//! sections 2 and 4, in the order of the draft. A section number in an id
//! is that draft's.
//!
//! The rules the Lean model states (`formal/lean/VconCore05/Rules.lean`)
//! have its ids and its order. The others, on what the model does not
//! read, are placed by their section between them; `tests/lean_oracle.rs`
//! lists each.

use super::checks::{self as c, Shape};
use super::{Kind, Rule};

/// The links to a prior vCon in 0.5.0.
const LINKS: [&str; 2] = ["redacted_from", "amended_from"];

pub(super) static RULES: &[Rule] = &[
    Rule::new(
        "4.1.1-present",
        Kind::Version,
        "vcon is present. Stricter reading: the member has no \"(optional)\" mark.",
        |v| c::present(v, "vcon"),
    ),
    Rule::new(
        "4.1.1-value",
        Kind::Version,
        "vcon is the string \"0.5.0\".",
        |v| c::vcon_value(v, "0.5.0"),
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
        "4.1.3-names",
        Kind::Extensions,
        "Each name in extensions and in critical is a token of RFC 9110, and no two names \
         in extensions are the same but for case. Stricter reading of section 7.4.1, by \
         which no two registered names are the same but for case.",
        c::extension_names,
    ),
    Rule::new(
        "4.1.3-critical-subset",
        Kind::Extensions,
        "Every name in critical is also in extensions.",
        c::critical_subset,
    ),
    Rule::new(
        "2.5-critical-refuse",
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
        "redacted_from and amended_from are not both present.",
        |v| c::exclusive(v, "redacted_from", "amended_from"),
    ),
    Rule::new(
        "4.1.8-from-type",
        Kind::PriorVersion,
        "redacted_from is an object with a string type. Stricter reading: type has no \
         \"(optional)\" mark.",
        |v| c::link_type(v, "redacted_from"),
    ),
    Rule::new(
        "4.1.8-from-hash",
        Kind::PriorVersion,
        "redacted_from has content_hash when it has url.",
        |v| c::link_hash(v, "redacted_from"),
    ),
    Rule::new(
        "4.1.9-from-uuid",
        Kind::PriorVersion,
        "amended_from is an object with uuid or url. Stricter reading of \"optional if \
         external reference provided\".",
        |v| c::link_uuid(v, "amended_from"),
    ),
    Rule::new(
        "4.1.9-from-hash",
        Kind::PriorVersion,
        "amended_from has content_hash when it has url.",
        |v| c::link_hash(v, "amended_from"),
    ),
    Rule::new(
        "4.1.8-renamed",
        Kind::NotInVersion,
        "No redacted member: 0.5.0 renamed it redacted_from. Stricter reading: a removed \
         name marks 0.4.0 syntax.",
        |v| c::absent(v, "redacted"),
    ),
    Rule::new(
        "4.1.9-renamed",
        Kind::NotInVersion,
        "No amended member: 0.5.0 renamed it amended_from. Stricter reading: a removed \
         name marks 0.4.0 syntax.",
        |v| c::absent(v, "amended"),
    ),
    Rule::new(
        "7.3.2-group-reserved",
        Kind::NotInVersion,
        "No group member: the name is reserved and has no defined use. Stricter reading.",
        |v| c::absent(v, "group"),
    ),
    Rule::new(
        "4.1.10-type",
        Kind::MemberType,
        "sessions is an array of objects.",
        |v| c::objects(v, "sessions"),
    ),
    Rule::new(
        "4.1.11-type",
        Kind::MemberType,
        "parties is an array of objects.",
        |v| c::objects(v, "parties"),
    ),
    Rule::new(
        "4.1.12-type",
        Kind::MemberType,
        "events is an array of objects.",
        |v| c::objects(v, "events"),
    ),
    Rule::new(
        "4.1.13-type",
        Kind::MemberType,
        "dialog is an array of objects.",
        |v| c::objects(v, "dialog"),
    ),
    Rule::new(
        "4.1.14-type",
        Kind::MemberType,
        "analysis is an array of objects.",
        |v| c::objects(v, "analysis"),
    ),
    Rule::new(
        "4.1.15-type",
        Kind::MemberType,
        "attachments is an array of objects.",
        |v| c::objects(v, "attachments"),
    ),
    Rule::new(
        "4.1.16-type",
        Kind::RedactedString,
        "redacted_strings is an array of objects.",
        |v| c::objects(v, "redacted_strings"),
    ),
    Rule::new(
        "4.1.10-session-must",
        Kind::MissingSession,
        "sessions holds a Session Object when dialog or events holds an object. Stricter \
         reading: an empty Dialog Object counts.",
        c::session_must,
    ),
    Rule::new(
        "4.1.3-present",
        Kind::Extensions,
        "extensions names an extension when a dialog's type or disposition, an event's \
         type, a session reference's type or an encoding has a value the draft does not \
         define.",
        c::values_need_extensions,
    ),
    Rule::new(
        "4.2.1-date",
        Kind::Date,
        "A session's start is an RFC 3339 date and time with an offset.",
        |v| c::dates(v, "sessions", "start"),
    ),
    Rule::new(
        "4.2.2-duration",
        Kind::Session,
        "A session's duration is a number of seconds that is not negative.",
        |v| c::durations(v, "sessions"),
    ),
    Rule::new(
        "4.2.3-range",
        Kind::Index,
        "A session's parties is an array of indices of parties.",
        |v| c::refs(v, "sessions", "parties", Shape::Many, "parties"),
    ),
    Rule::new(
        "4.2.4-range",
        Kind::Index,
        "A session's originator is an index of parties.",
        |v| c::refs(v, "sessions", "originator", Shape::One, "parties"),
    ),
    Rule::new(
        "4.2.5-session-id",
        Kind::Session,
        "A session's session_id is an object whose local and remote are strings.",
        c::session_session_id,
    ),
    Rule::new(
        "4.2.6-type",
        Kind::MemberType,
        "A session's sessions is an array of objects.",
        c::session_refs_type,
    ),
    Rule::new(
        "4.2.7-range",
        Kind::Index,
        "A session's dialog is an array of indices of dialog.",
        |v| c::refs(v, "sessions", "dialog", Shape::Many, "dialog"),
    ),
    Rule::new(
        "4.2.8-session",
        Kind::Session,
        "A session reference has session, an index of sessions.",
        c::session_ref_session,
    ),
    Rule::new(
        "4.2.8-type",
        Kind::Session,
        "A session reference has a string type. Stricter reading: type has no \
         \"(optional)\" mark.",
        c::session_ref_type,
    ),
    Rule::new(
        "4.2.8-description",
        Kind::Session,
        "A session reference's description is a string.",
        c::session_ref_description,
    ),
    Rule::new(
        "4.3.1-type",
        Kind::Event,
        "An event has a string type.",
        |v| c::each_has_str(v, "events", "type"),
    ),
    Rule::new(
        "4.3.2-time",
        Kind::Event,
        "An event has a string time.",
        |v| c::each_has_str(v, "events", "time"),
    ),
    Rule::new(
        "4.3.2-date",
        Kind::Date,
        "An event's time is an RFC 3339 date and time with an offset.",
        |v| c::string_dates(v, "events", "time"),
    ),
    Rule::new(
        "4.3.3-present",
        Kind::Event,
        "sessions is present in an event of a type the draft defines, and absent from a \
         channel-contributors event.",
        |v| c::event_cells(v, "sessions"),
    ),
    Rule::new(
        "4.3.3-single",
        Kind::Event,
        "A transfer event's sessions is a single index.",
        c::event_sessions_single,
    ),
    Rule::new(
        "4.3.3-range",
        Kind::Index,
        "An event's sessions is an index of sessions, or an array of them.",
        |v| c::event_refs(v, "sessions", Shape::Either, "sessions"),
    ),
    Rule::new(
        "4.3.4-party",
        Kind::Event,
        "party is present in an event of a type the draft defines, and absent from a \
         channel-contributors event.",
        |v| c::event_cells(v, "party"),
    ),
    Rule::new(
        "4.3.4-range",
        Kind::Index,
        "An event's party is an index of parties.",
        |v| c::event_refs(v, "party", Shape::One, "parties"),
    ),
    Rule::new(
        "4.3.5-dialog",
        Kind::Event,
        "dialog is present in a channel-contributors event.",
        |v| c::event_cells(v, "dialog"),
    ),
    Rule::new(
        "4.3.5-range",
        Kind::Index,
        "An event's dialog is an index of dialog.",
        |v| c::event_refs(v, "dialog", Shape::One, "dialog"),
    ),
    Rule::new(
        "4.3.5-recording",
        Kind::Event,
        "The dialog of a channel-contributors event is of type recording.",
        c::event_recording,
    ),
    Rule::new(
        "4.3.6-present",
        Kind::Event,
        "channel is present in a channel-contributors event, and absent from every other \
         event of a type the draft defines.",
        |v| c::event_cells(v, "channel"),
    ),
    Rule::new(
        "4.3.6-range",
        Kind::Event,
        "The channel of a channel-contributors event is a whole number below the number \
         of channels of its recording: 0 for a recording of one channel.",
        c::event_channel,
    ),
    Rule::new(
        "4.3.7-contributors",
        Kind::Event,
        "contributors is absent from every event of a type the draft defines but \
         channel-contributors.",
        |v| c::event_cells(v, "contributors"),
    ),
    Rule::new(
        "4.3.7-range",
        Kind::Index,
        "An event's contributors is null, an index of parties, or an array of them.",
        |v| c::event_refs(v, "contributors", Shape::Nullable, "parties"),
    ),
    Rule::new(
        "4.3.8-button",
        Kind::Event,
        "button is present in a keydown or keyup event, and absent from every other \
         event. Stricter reading: an event of an extension's type included.",
        |v| c::event_cells(v, "button"),
    ),
    Rule::new(
        "4.3.8-type",
        Kind::Event,
        "An event's button is a string.",
        |v| c::each_str(v, "events", "button"),
    ),
    Rule::new(
        "4.3.9-transferee",
        Kind::Event,
        "transferee is present in a transfer event, and absent from every other event. \
         Stricter reading: an event of an extension's type included.",
        |v| c::event_cells(v, "transferee"),
    ),
    Rule::new(
        "4.3.9-range",
        Kind::Index,
        "An event's transferee is an index of parties.",
        |v| c::event_refs(v, "transferee", Shape::One, "parties"),
    ),
    Rule::new(
        "4.3.10-target",
        Kind::Event,
        "transfer_target is present in a consultation-start, blind-transfer or \
         consultative-transfer event, and absent from every event that is not a transfer. \
         Stricter reading: an event of an extension's type included.",
        |v| c::event_cells(v, "transfer_target"),
    ),
    Rule::new(
        "4.3.10-range",
        Kind::Index,
        "An event's transfer_target is an index of parties.",
        |v| c::event_refs(v, "transfer_target", Shape::One, "parties"),
    ),
    Rule::new(
        "4.3.11-consultation",
        Kind::Event,
        "consultation is present in a consultation-start or consultative-transfer event, \
         and absent from a blind-transfer event and from every event that is not a \
         transfer. Stricter reading: an event of an extension's type included.",
        |v| c::event_cells(v, "consultation"),
    ),
    Rule::new(
        "4.3.11-range",
        Kind::Index,
        "An event's consultation is an index of sessions.",
        |v| c::event_refs(v, "consultation", Shape::One, "sessions"),
    ),
    Rule::new(
        "4.3.12-target-session",
        Kind::Event,
        "target_session is present in a blind-transfer or consultative-transfer event, \
         and absent from every other event of a type the draft defines. Stricter reading: \
         Table 3 is followed, since the section's text is cut short.",
        |v| c::event_cells(v, "target_session"),
    ),
    Rule::new(
        "4.3.12-range",
        Kind::Index,
        "An event's target_session is an index of sessions.",
        |v| c::event_refs(v, "target_session", Shape::One, "sessions"),
    ),
    Rule::new(
        "4.4-types",
        Kind::Party,
        "A party's tel, sip, stir, mailto, name, did, validation, gmlpos, uuid, type, org \
         and dept are strings.",
        |v| c::strings(v, "parties", &c::PARTY_STRINGS),
    ),
    Rule::new(
        "4.4.6-did",
        Kind::Party,
        "A party's did is a DID. Stricter reading: not a DID URL with a path, a query or \
         a fragment.",
        c::party_did,
    ),
    Rule::new(
        "4.4.9-civic",
        Kind::Party,
        "A party's civicaddress is an object of strings whose names are in lower case.",
        c::party_civic_address,
    ),
    Rule::new(
        "4.5.1-empty",
        Kind::Dialog,
        "A dialog that is not the empty object has type.",
        c::dialog_type_present,
    ),
    Rule::new(
        "4.5.1-type",
        Kind::Dialog,
        "A dialog's type is a string.",
        |v| c::each_str(v, "dialog", "type"),
    ),
    Rule::new(
        "4.5-removed-transfer",
        Kind::NotInVersion,
        "No dialog of type transfer and none of transferee, transferor, transfer_target, \
         original, consultation and target_dialog in a dialog: 0.5.0 removed them. \
         Stricter reading: a removed name marks 0.4.0 syntax.",
        c::no_transfer_dialog,
    ),
    Rule::new(
        "4.5-removed-set",
        Kind::NotInVersion,
        "No dialog of type recording-set and no recordings or recording_set in a dialog: \
         0.5.0 removed them. Stricter reading: a removed name marks 0.4.0 syntax.",
        c::no_recording_set,
    ),
    Rule::new(
        "4.5-removed-history",
        Kind::NotInVersion,
        "No party_history in a dialog: 0.5.0 replaced it with events. Stricter reading: a \
         removed name marks 0.4.0 syntax.",
        |v| c::none_has(v, "dialog", "party_history"),
    ),
    Rule::new(
        "4.5-removed-originator",
        Kind::NotInVersion,
        "No originator in a dialog: 0.5.0 moved it to the session. Stricter reading: a \
         removed name marks 0.4.0 syntax.",
        |v| c::none_has(v, "dialog", "originator"),
    ),
    Rule::new(
        "4.5.2-date",
        Kind::Date,
        "A dialog's start is an RFC 3339 date and time with an offset.",
        |v| c::dates(v, "dialog", "start"),
    ),
    Rule::new(
        "4.5.3-duration",
        Kind::Dialog,
        "A dialog's duration is a number of seconds that is not negative.",
        |v| c::durations(v, "dialog"),
    ),
    Rule::new(
        "4.5.4-range",
        Kind::Index,
        "A dialog's parties is an index of parties, an array of them, or an array with an \
         index, an array of indices or null for each channel.",
        |v| c::refs(v, "dialog", "parties", Shape::Channels, "parties"),
    ),
    Rule::new(
        "4.5.4-channels",
        Kind::Dialog,
        "A recording of two or more channels has parties: an array of one entry per \
         channel. The channels are counted from the header of an inline base64url body \
         in WAV, FLAC, Ogg Opus, Ogg Vorbis or MP3. Stricter reading: such a recording \
         with no parties breaks the rule.",
        c::recording_channels,
    ),
    Rule::new(
        "4.5.1-table5-x",
        Kind::Dialog,
        "An incomplete dialog has none of mediatype, filename, body, encoding, url, \
         content_hash, message_id and redacted_segments.",
        c::table_5,
    ),
    Rule::new(
        "4.5.5-inline",
        Kind::Dialog,
        "A recording or text dialog with a body has mediatype.",
        c::dialog_inline_mediatype,
    ),
    Rule::new(
        "4.5.8-must",
        Kind::Dialog,
        "An incomplete dialog has disposition.",
        |v| c::type_has(v, "incomplete", "disposition"),
    ),
    Rule::new(
        "4.5-consultation",
        Kind::Dialog,
        "A placeholder dialog of a consultative call is a recording or an incomplete \
         dialog: one with no content in the session a consultation-start or \
         consultative-transfer event names in consultation. Stricter reading: a dialog \
         with no body and no url is a placeholder; the empty Dialog Object holds a place \
         and is taken.",
        c::consultation_placeholders,
    ),
    Rule::new(
        "4.5.9-session-id",
        Kind::Dialog,
        "A dialog's session_id is a SessionId, or an array that follows the dialog's \
         parties entry for entry. Stricter reading of \"MUST correlate\".",
        c::dialog_session_id,
    ),
    Rule::new(
        "4.5.12-type",
        Kind::Dialog,
        "A dialog's redacted_segments is an array of objects.",
        c::segments_type,
    ),
    Rule::new(
        "4.5.12-members",
        Kind::Dialog,
        "A redacted segment has start and end.",
        c::segment_members,
    ),
    Rule::new(
        "4.5.12-date",
        Kind::Date,
        "The start and end of a redacted segment are RFC 3339 dates and times with an \
         offset.",
        c::segment_dates,
    ),
    Rule::new(
        "4.5.12-range",
        Kind::Index,
        "A redacted segment's parties is an array of indices of parties.",
        c::segment_parties,
    ),
    Rule::new(
        "4.5-types",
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
        "4.6.2-start",
        Kind::Attachment,
        "An attachment has start: the member has no \"(optional)\" mark, and the schema \
         of section 8.2 requires it.",
        |v| c::each_has(v, "attachments", "start"),
    ),
    Rule::new(
        "4.6.2-date",
        Kind::Date,
        "An attachment's start is an RFC 3339 date and time with an offset.",
        |v| c::dates(v, "attachments", "start"),
    ),
    Rule::new(
        "4.6.3-party",
        Kind::Attachment,
        "An attachment has party.",
        |v| c::each_has(v, "attachments", "party"),
    ),
    Rule::new(
        "4.6.3-range",
        Kind::Index,
        "An attachment's party is an index of parties.",
        |v| c::refs(v, "attachments", "party", Shape::One, "parties"),
    ),
    Rule::new(
        "4.6.4-either",
        Kind::Attachment,
        "An attachment has dialog or session.",
        c::attachment_either,
    ),
    Rule::new(
        "4.6.4-range",
        Kind::Index,
        "An attachment's dialog is an index of dialog.",
        |v| c::refs(v, "attachments", "dialog", Shape::One, "dialog"),
    ),
    Rule::new(
        "4.6.5-range",
        Kind::Index,
        "An attachment's session is an index of sessions, or an array of them.",
        |v| c::refs(v, "attachments", "session", Shape::Either, "sessions"),
    ),
    Rule::new(
        "4.6.6-inline",
        Kind::Attachment,
        "An attachment with a body has mediatype.",
        c::attachment_inline_mediatype,
    ),
    Rule::new(
        "4.6-types",
        Kind::Attachment,
        "An attachment's purpose and filename are strings.",
        |v| c::strings(v, "attachments", &["purpose", "filename"]),
    ),
    Rule::new(
        "4.7.2-range",
        Kind::Index,
        "An analysis's dialog is an index of dialog, or an array of them.",
        |v| c::refs(v, "analysis", "dialog", Shape::Either, "dialog"),
    ),
    Rule::new(
        "4.7.3-range",
        Kind::Index,
        "An analysis's sessions is an index of sessions, or an array of them.",
        |v| c::refs(v, "analysis", "sessions", Shape::Either, "sessions"),
    ),
    Rule::new(
        "4.7.4-range",
        Kind::Index,
        "An analysis's attachment is an index of attachments, or an array of them.",
        |v| c::refs(v, "analysis", "attachment", Shape::Either, "attachments"),
    ),
    Rule::new(
        "4.7.5-range",
        Kind::Index,
        "An analysis's analysis is an index of analysis, or an array of them.",
        |v| c::refs(v, "analysis", "analysis", Shape::Either, "analysis"),
    ),
    Rule::new(
        "4.7.5-no-self",
        Kind::Analysis,
        "No analysis lists its own index in analysis.",
        c::analysis_no_self,
    ),
    Rule::new(
        "4.7.1-type",
        Kind::Analysis,
        "An analysis has a string type: the member has no \"(optional)\" mark, and the \
         schema of section 8.2 requires it.",
        |v| c::each_has_str(v, "analysis", "type"),
    ),
    Rule::new(
        "4.7.8-vendor",
        Kind::Analysis,
        "An analysis has a string vendor.",
        |v| c::each_has_str(v, "analysis", "vendor"),
    ),
    Rule::new(
        "4.7-types",
        Kind::Analysis,
        "An analysis's type, filename, product and schema are strings.",
        |v| c::strings(v, "analysis", &["type", "filename", "product", "schema"]),
    ),
    Rule::new(
        "4.8.1-ref",
        Kind::RedactedString,
        "A redacted string has ref, a whole number from 1 to 99999.",
        c::redacted_refs,
    ),
    Rule::new(
        "4.8.1-unique",
        Kind::RedactedString,
        "No two redacted strings have the same ref, so a vCon has 99999 of them at most. \
         Stricter reading: a ref \"uniquely identifies\" its substring.",
        c::redacted_refs_unique,
    ),
    Rule::new(
        "4.8-types",
        Kind::RedactedString,
        "A redacted string's type and orig are strings.",
        |v| c::strings(v, "redacted_strings", &["type", "orig"]),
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
    Rule::new(
        "4.1.3-members",
        Kind::Extensions,
        "extensions names an extension when an object of the vCon has a member no draft \
         defines, at any level. Stricter reading: the member could be of any extension, so \
         extensions must list one; which it is cannot be told.",
        c::members_listed,
    ),
    Rule::new(
        "2.5-member-name",
        Kind::Extensions,
        "A member no draft defines has a name with no upper-case letter: snake case, as \
         opposed to camel case, so never the name of a member of its object but for \
         case. Sections 2.5 and 7.3.1; a hyphen is taken, as the draft's example in \
         4.1.16 has one.",
        c::member_names,
    ),
];

/// What core-05 asks of an unsigned vCon with SHOULD and SHOULD NOT, as
/// far as the vCon alone shows it. A vCon that leaves one out is taken
/// with a warning.
pub(super) static ADVICE: &[Rule] = &[
    Rule::new(
        "4-should-content",
        Kind::MemberType,
        "An unsigned vCon SHOULD contain at least one of parties, dialog, analysis or \
         attachments.",
        c::should_content,
    ),
    Rule::new(
        "4.1.2-should-v8",
        Kind::BadUuid,
        "The uuid SHOULD be a version 8 UUID.",
        c::should_uuid_v8,
    ),
    Rule::new(
        "4.1.8-should-uuid",
        Kind::PriorVersion,
        "redacted_from SHOULD contain uuid.",
        |v| c::should_link_uuid(v, "redacted_from"),
    ),
    Rule::new(
        "4.1.9-should-uuid",
        Kind::PriorVersion,
        "amended_from SHOULD reference the prior version by its uuid.",
        |v| c::should_link_uuid(v, "amended_from"),
    ),
    Rule::new(
        "4.2.1-should-start",
        Kind::Session,
        "A session's start SHOULD be present.",
        |v| c::each_has(v, "sessions", "start"),
    ),
    Rule::new(
        "4.2.3-should-parties",
        Kind::Session,
        "A session's parties SHOULD be present.",
        |v| c::each_has(v, "sessions", "parties"),
    ),
    Rule::new(
        "4.2.7-should-dialog",
        Kind::Dialog,
        "Every Dialog Object SHOULD be referenced by at least one Session Object; the \
         empty Dialog Object is not read.",
        c::should_dialog_in_session,
    ),
    Rule::new(
        "4.3.1-should-roles",
        Kind::Event,
        "A transfer event SHOULD reference a Session Object of its own for each role: \
         sessions, consultation and target_session name three sessions.",
        c::should_transfer_roles,
    ),
    Rule::new(
        "4.3.1-should-time",
        Kind::Event,
        "The time of a channel-contributors event SHOULD be within the start and duration \
         of its dialog.",
        c::should_contributors_time,
    ),
    Rule::new(
        "4.3.1-should-not-dialog",
        Kind::Event,
        "dialog SHOULD NOT be present in a party, key or transfer event (Tables 2 and 3).",
        c::should_not_event_dialog,
    ),
    Rule::new(
        "4.4.1-should-tel",
        Kind::Party,
        "A party's tel SHOULD be a TEL URL of RFC 3966, with or without tel:.",
        c::should_tel,
    ),
    Rule::new(
        "4.4.7-should-validation",
        Kind::Party,
        "validation SHOULD be provided when name is.",
        c::should_validation,
    ),
    Rule::new(
        "4.4.11-should-type",
        Kind::Party,
        "A party's type SHOULD be person, bot or organization.",
        |v| c::should_one_of(v, "parties", "type", &["person", "bot", "organization"]),
    ),
    Rule::new(
        "4.5.2-should-start",
        Kind::Dialog,
        "A dialog's start SHOULD be present (Table 5).",
        |v| c::should_dialog_have(v, &["recording", "text", "incomplete"], "start"),
    ),
    Rule::new(
        "4.5.4-should-parties",
        Kind::Dialog,
        "A recording or text dialog's parties SHOULD be present.",
        |v| c::should_dialog_have(v, &["recording", "text"], "parties"),
    ),
    Rule::new(
        "4.5.4-should-single-channel",
        Kind::Dialog,
        "A single-channel recording's parties SHOULD be an index of parties or an array \
         of indices, not the form of a recording of several channels.",
        c::should_single_channel,
    ),
    Rule::new(
        "4.5.4-channels-unread",
        Kind::Dialog,
        "Not a statement of the draft: the inline body of a recording is in no format \
         whose channels vcon-server counts (WAV, FLAC, Ogg Opus, Ogg Vorbis, MP3), so \
         rule 4.5.4-channels was not checked.",
        c::channels_unread,
    ),
    Rule::new(
        "4.5.5-should-mediatype",
        Kind::Mediatype,
        "A dialog's mediatype SHOULD be text/plain, audio/x-wav, audio/x-mp3, \
         audio/x-mp4, audio/ogg, video/x-mp4, video/ogg or multipart/mixed.",
        c::should_dialog_mediatype,
    ),
    Rule::new(
        "4.5.7-should-content",
        Kind::Dialog,
        "A recording or text dialog SHOULD contain body and encoding, or url and \
         content_hash; in a redacted vCon they may be absent.",
        c::should_dialog_content,
    ),
    Rule::new(
        "4.5.8-should-not-disposition",
        Kind::Dialog,
        "disposition SHOULD NOT be present in a recording or text dialog (Table 5).",
        |v| c::should_not_dialog_have(v, &["recording", "text"], "disposition"),
    ),
    Rule::new(
        "4.5.9-should-session-id",
        Kind::Session,
        "The local and remote of a SessionId SHOULD be session identifiers of RFC 7989, \
         32 hexadecimal digits, the nil UUID where an end has none.",
        c::should_session_ids,
    ),
    Rule::new(
        "4.5.12-should-segments",
        Kind::Dialog,
        "A recording dialog with content SHOULD have redacted_segments in a redacted vCon.",
        c::should_segments,
    ),
    Rule::new(
        "4.5.12-should-not-segments",
        Kind::Dialog,
        "redacted_segments SHOULD NOT be present in a text dialog (Table 5).",
        |v| c::should_not_dialog_have(v, &["text"], "redacted_segments"),
    ),
    Rule::new(
        "4.6.8-should-content",
        Kind::Attachment,
        "An attachment SHOULD contain body and encoding, or url and content_hash; in a \
         redacted vCon they may be absent.",
        |v| c::should_content_of(v, "attachments"),
    ),
    Rule::new(
        "4.7.1-should-type",
        Kind::Analysis,
        "An analysis's type SHOULD be report, sentiment, summary, transcript, translation \
         or tts.",
        |v| {
            c::should_one_of(
                v,
                "analysis",
                "type",
                &[
                    "report",
                    "sentiment",
                    "summary",
                    "transcript",
                    "translation",
                    "tts",
                ],
            )
        },
    ),
    Rule::new(
        "4.7.2-should-scope",
        Kind::Analysis,
        "At least one of dialog, sessions, attachment or analysis SHOULD be present in an \
         analysis.",
        c::should_analysis_scope,
    ),
    Rule::new(
        "4.7.6-should-mediatype",
        Kind::Analysis,
        "mediatype SHOULD be provided for an inline analysis.",
        c::should_analysis_mediatype,
    ),
    Rule::new(
        "4.7.11-should-content",
        Kind::Analysis,
        "An analysis SHOULD contain body and encoding, or url and content_hash; in a \
         redacted vCon they may be absent.",
        |v| c::should_content_of(v, "analysis"),
    ),
    Rule::new(
        "4.7.11-should-format",
        Kind::Analysis,
        "When mediatype is absent or does not identify the data format (application/json, \
         text/csv, text/plain, application/octet-stream), schema and product SHOULD, with \
         vendor, identify it.",
        c::should_analysis_format,
    ),
];
