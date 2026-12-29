// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Every rule of both versions has a vCon that breaks it and no rule
//! before it, at a known place; and a vCon is held to the version it names.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use super::{
    Allow, Kind, Location, Rule, Version, accept, check, check_allowing, checks, rules, violations,
};
use crate::read::Rejection;

const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const T: &str = "2026-10-23T12:00:00Z";
const URL: &str = "https://example.com/a.wav";
const HASH: &str = "sha512-AA";

/// The value of a patch that takes a member away.
const ABSENT: &str = "<absent>";

/// A WAV file's header, of one and of two channels, in base64url.
const WAV_ONE: &str = "UklGRgAAAABXQVZFZm10IBAAAAABAAEAQB8AAAB9AAAEABAA";
const WAV_TWO: &str = "UklGRgAAAABXQVZFZm10IBAAAAABAAIAQB8AAAB9AAAEABAA";

fn supported() -> BTreeSet<String> {
    BTreeSet::from(["x-supported".to_owned()])
}

fn object(value: Value) -> Map<String, Value> {
    let Value::Object(map) = value else {
        panic!("a test vCon is an object")
    };
    map
}

/// A vCon that keeps every rule of 0.5.0.
fn base_0_5_0() -> Value {
    json!({
        "vcon": "0.5.0",
        "uuid": ID,
        "created_at": T,
        "parties": [{"name": "Alice"}, {"name": "Bob"}],
        "sessions": [{"parties": [0, 1]}],
        "dialog": [{
            "type": "recording", "start": T, "parties": [0, 1],
            "url": URL, "content_hash": HASH
        }],
        "events": [],
        "analysis": [],
        "attachments": []
    })
}

/// A vCon that keeps every rule of 0.4.0.
fn base_0_4_0() -> Value {
    json!({
        "vcon": "0.4.0",
        "uuid": ID,
        "created_at": T,
        "parties": [{"name": "Alice"}, {"name": "Bob"}],
        "dialog": [{
            "type": "recording", "start": T, "parties": [0, 1],
            "url": URL, "content_hash": HASH
        }],
        "analysis": [],
        "attachments": []
    })
}

/// `base` with each top-level member of `patch` put in place of its own,
/// or taken away where the patch says [`ABSENT`].
fn patched(base: Value, patch: Value) -> Map<String, Value> {
    let mut vcon = object(base);
    for (name, value) in object(patch) {
        if value == ABSENT {
            vcon.remove(&name);
        } else {
            vcon.insert(name, value);
        }
    }
    vcon
}

/// An event of `kind` in the one session, by the first party, with the
/// members of `more`.
fn event(kind: &str, more: Value) -> Value {
    let mut event = object(json!({"type": kind, "time": T, "sessions": 0, "party": 0}));
    for (name, value) in object(more) {
        if value == ABSENT {
            event.remove(&name);
        } else {
            event.insert(name, value);
        }
    }
    json!({"events": [event]})
}

/// A blind transfer that keeps every rule, with the members of `more`.
fn blind(more: Value) -> Value {
    let mut all = object(json!({"transferee": 0, "transfer_target": 1, "target_session": 0}));
    all.extend(object(more));
    event("blind-transfer", Value::Object(all))
}

/// A `channel-contributors` event on the one recording, with the members
/// of `more`.
fn contributors(more: Value) -> Value {
    let mut all = object(json!({"sessions": ABSENT, "party": ABSENT, "dialog": 0, "channel": 0}));
    all.extend(object(more));
    event("channel-contributors", Value::Object(all))
}

fn dialog(dialog: Value) -> Value {
    json!({"dialog": [dialog]})
}

fn analysis(more: Value) -> Value {
    let mut analysis = object(json!({"type": "summary", "vendor": "Example"}));
    analysis.extend(object(more));
    json!({"analysis": [analysis]})
}

/// One attachment with the members of `attachment`, sent at `T` unless
/// it says when.
fn attachment(attachment: Value) -> Value {
    let mut attachment = object(attachment);
    attachment.entry("start").or_insert(json!(T));
    json!({"attachments": [attachment]})
}

/// The rules both versions state alike, by the id each gives them: the
/// rule, where the vCon of the patch breaks it, and the patch.
fn shared(version: Version) -> Vec<(&'static str, &'static str, Value)> {
    let v5 = version == Version::V0_5_0;
    let id = |of_0_5_0: &'static str, of_0_4_0: &'static str| if v5 { of_0_5_0 } else { of_0_4_0 };
    let (redacted, amended) = if v5 {
        ("redacted_from", "amended_from")
    } else {
        ("redacted", "amended")
    };
    let link = |name: &str, value: Value| {
        let mut patch = Map::new();
        patch.insert(name.to_owned(), value);
        Value::Object(patch)
    };
    let both = {
        let mut patch = object(link(redacted, json!({"uuid": ID, "type": "pii"})));
        patch.insert(amended.to_owned(), json!({"uuid": ID}));
        Value::Object(patch)
    };
    vec![
        (
            id("4.6.2-start", "4.4.2-start"),
            "/attachments/0/start",
            json!({"attachments": [{"party": 0, "dialog": 0}]}),
        ),
        (
            id("4.7.1-type", "4.5.1-type"),
            "/analysis/0/type",
            json!({"analysis": [{"vendor": "Example", "dialog": 0}]}),
        ),
        ("4.1.1-present", "/vcon", json!({"vcon": ABSENT})),
        ("4.1.1-value", "/vcon", json!({"vcon": "0.6.0"})),
        ("4.1.2-present", "/uuid", json!({"uuid": ABSENT})),
        ("4.1.2-type", "/uuid", json!({"uuid": 7})),
        (
            "4.1.2-uuid-syntax",
            "/uuid",
            json!({"uuid": "01a07da8c2bb83e5b9a2279e0d16bc46"}),
        ),
        (
            "4.1.3-type",
            "/extensions",
            json!({"extensions": "example"}),
        ),
        ("4.1.4-type", "/critical", json!({"critical": [1]})),
        (
            "4.1.4-legacy-type",
            "/must_support",
            json!({"must_support": "example"}),
        ),
        (
            "4.1.4-legacy",
            "/must_support/0",
            json!({"must_support": ["example"]}),
        ),
        (
            id("2.5-critical-refuse", "4.1.4-refuse"),
            "/critical/1",
            json!({
                "extensions": ["x-supported", "example"],
                "critical": ["x-supported", "example"]
            }),
        ),
        (
            "4.1.5-present",
            "/created_at",
            json!({"created_at": ABSENT}),
        ),
        (
            "4.1.5-type",
            "/created_at",
            json!({"created_at": 1_792_756_800}),
        ),
        (
            "4.1.5-date",
            "/created_at",
            json!({"created_at": "2026-10-23"}),
        ),
        ("4.1.6-type", "/updated_at", json!({"updated_at": null})),
        (
            "4.1.6-date",
            "/updated_at",
            json!({"updated_at": "2026-10-23 12:00:00Z"}),
        ),
        ("4.1.7-type", "/subject", json!({"subject": 7})),
        ("4.1.8-exclusive", id("/amended_from", "/amended"), both),
        (
            id("4.1.8-from-type", "4.1.8-redacted-type"),
            id("/redacted_from/type", "/redacted/type"),
            link(redacted, json!({"uuid": ID})),
        ),
        (
            id("4.1.8-from-hash", "4.1.8-redacted-hash"),
            id("/redacted_from/content_hash", "/redacted/content_hash"),
            link(redacted, json!({"type": "pii", "url": URL})),
        ),
        (
            id("4.1.9-from-uuid", "4.1.9-amended-uuid"),
            id("/amended_from/uuid", "/amended/uuid"),
            link(amended, json!({})),
        ),
        (
            id("4.1.9-from-hash", "4.1.9-amended-hash"),
            id("/amended_from/content_hash", "/amended/content_hash"),
            link(amended, json!({"url": URL})),
        ),
        (
            id("4.1.11-type", "4.1.10-type"),
            "/parties",
            json!({"parties": {}}),
        ),
        (
            id("4.1.13-type", "4.1.11-type"),
            "/dialog",
            json!({"dialog": "none"}),
        ),
        (
            id("4.1.14-type", "4.1.12-type"),
            "/analysis",
            json!({"analysis": [[]]}),
        ),
        (
            id("4.1.15-type", "4.1.13-type"),
            "/attachments",
            json!({"attachments": 7}),
        ),
        (
            id("4.4-types", "4.2-types"),
            "/parties/1/name",
            json!({"parties": [{}, {"name": 7}]}),
        ),
        (
            id("4.4.6-did", "4.2.6-did"),
            "/parties/0/did",
            json!({"parties": [{"did": "example"}, {}]}),
        ),
        (
            id("4.4.9-civic", "4.2.9-civic"),
            "/parties/0/civicaddress",
            json!({"parties": [{"civicaddress": {"A1": "Example"}}, {}]}),
        ),
        (
            id("4.5.2-date", "4.3.2-date"),
            "/dialog/0/start",
            dialog(json!({"type": "recording", "start": "noon"})),
        ),
        (
            id("4.5.3-duration", "4.3.3-duration"),
            "/dialog/0/duration",
            dialog(json!({"type": "recording", "duration": -1})),
        ),
        (
            id("4.5.4-range", "4.3.4-range"),
            "/dialog/0/parties",
            dialog(json!({"type": "recording", "parties": [0, [1, 2]]})),
        ),
        (
            id("4.5.4-channels", "4.3.4-channels"),
            "/dialog/0/parties",
            dialog(json!({
                "type": "recording", "parties": [0], "mediatype": "audio/x-wav",
                "body": WAV_TWO, "encoding": "base64url"
            })),
        ),
        (
            id("4.5.5-inline", "4.3.8-inline"),
            "/dialog/0/mediatype",
            dialog(json!({"type": "text", "body": "hello", "encoding": "none"})),
        ),
        (
            id("4.5.8-must", "4.3.11-must"),
            "/dialog/0/disposition",
            dialog(json!({"type": "incomplete"})),
        ),
        (
            id("4.5.9-session-id", "4.3.12-session-id"),
            "/dialog/0/session_id",
            dialog(json!({"type": "recording", "parties": [0, 1], "session_id": [{}]})),
        ),
        (
            id("4.5-types", "4.3-types"),
            "/dialog/0/application",
            dialog(json!({"type": "recording", "application": 7})),
        ),
        (
            id("4.6.2-date", "4.4.2-date"),
            "/attachments/0/start",
            attachment(json!({"party": 0, "dialog": 0, "start": 7})),
        ),
        (
            id("4.6.3-party", "4.4.3-party"),
            "/attachments/0/party",
            attachment(json!({"dialog": 0})),
        ),
        (
            id("4.6.3-range", "4.4.3-range"),
            "/attachments/0/party",
            attachment(json!({"party": 2, "dialog": 0})),
        ),
        (
            id("4.6.4-either", "4.4.4-dialog"),
            "/attachments/0/dialog",
            attachment(json!({"party": 0})),
        ),
        (
            id("4.6.4-range", "4.4.4-range"),
            "/attachments/0/dialog",
            attachment(json!({"party": 0, "dialog": 1})),
        ),
        (
            id("4.6.6-inline", "4.4.5-inline"),
            "/attachments/0/mediatype",
            attachment(
                json!({"party": 0, "dialog": 0, "body": "aGVsbG8", "encoding": "base64url"}),
            ),
        ),
        (
            id("4.6-types", "4.4-types"),
            "/attachments/0/purpose",
            attachment(json!({"party": 0, "dialog": 0, "purpose": 7})),
        ),
        (
            id("4.7.2-range", "4.5.2-range"),
            "/analysis/0/dialog",
            analysis(json!({"dialog": [0, 1]})),
        ),
        (
            id("4.7.4-range", "4.5.3-range"),
            "/analysis/0/attachment",
            analysis(json!({"attachment": 0})),
        ),
        (
            id("4.7.8-vendor", "4.5.6-vendor"),
            "/analysis/0/vendor",
            json!({"analysis": [{"type": "summary"}]}),
        ),
        (
            id("4.7-types", "4.5-types"),
            "/analysis/0/schema",
            analysis(json!({"schema": 7})),
        ),
        (
            "2.2-mediatype",
            "/analysis/0/mediatype",
            analysis(json!({"mediatype": "text"})),
        ),
        (
            "2.2-content-hash",
            "/dialog/0/content_hash",
            dialog(json!({"type": "recording", "url": URL, "content_hash": "SHA512-AA"})),
        ),
        (
            "2.3.2-encoding",
            "/analysis/0/encoding",
            analysis(json!({"body": "hello"})),
        ),
        (
            "2.3.2-body",
            "/analysis/0/body",
            analysis(json!({"body": "aGVsbG8=", "encoding": "base64url"})),
        ),
        (
            "2.4-content-hash",
            "/analysis/0/content_hash",
            analysis(json!({"url": URL})),
        ),
        (
            "2.4.1-https",
            "/analysis/0/url",
            analysis(json!({"url": "http://example.com/a", "content_hash": HASH})),
        ),
        (
            "2.4.2-inline",
            "/analysis/0/content_hash",
            analysis(json!({"body": "hello", "encoding": "none", "content_hash": HASH})),
        ),
    ]
}

/// The rules only 0.5.0 states.
fn only_0_5_0() -> Vec<(&'static str, &'static str, Value)> {
    let reference = |reference: Value| json!({"sessions": [{"sessions": [reference]}]});
    let session = |session: Value| json!({"sessions": [session]});
    vec![
        (
            "4.1.3-critical-subset",
            "/critical/0",
            json!({"critical": ["x-supported"]}),
        ),
        (
            "4.1.3-names",
            "/extensions/1",
            json!({"extensions": ["x-one", "X-ONE"]}),
        ),
        (
            "4.1.3-names",
            "/critical/0",
            json!({"critical": ["no spaces"], "extensions": ["fine"]}),
        ),
        (
            "4.5-consultation",
            "/dialog/1/type",
            json!({
                "sessions": [{"parties": [0, 1]}, {"parties": [0, 1], "dialog": [1]}],
                "dialog": [
                    {"type": "recording", "start": T, "parties": [0, 1], "url": URL,
                     "content_hash": HASH},
                    {"type": "text"}
                ],
                "events": [{
                    "type": "consultation-start", "time": T, "sessions": 0, "party": 0,
                    "transferee": 1, "transfer_target": 1, "consultation": 1
                }]
            }),
        ),
        ("4.1.3-members", "", json!({"x_custom": 1})),
        (
            "4.1.3-members",
            "/sessions/0/session_id",
            json!({"sessions": [{"parties": [0, 1], "session_id": {"local": "a", "x": 1}}]}),
        ),
        (
            "2.5-member-name",
            "/parties/0",
            json!({"extensions": ["x"], "parties": [{"name": "Alice", "Name": "A"}, {}]}),
        ),
        (
            "2.5-member-name",
            "",
            json!({"extensions": ["x"], "xCustom": 1}),
        ),
        ("4.1.8-renamed", "/redacted", json!({"redacted": {}})),
        ("4.1.9-renamed", "/amended", json!({"amended": {}})),
        ("7.3.2-group-reserved", "/group", json!({"group": []})),
        ("4.1.10-type", "/sessions", json!({"sessions": [1]})),
        ("4.1.12-type", "/events", json!({"events": {}})),
        (
            "4.1.16-type",
            "/redacted_strings",
            json!({"redacted_strings": [7]}),
        ),
        ("4.1.10-session-must", "/sessions", json!({"sessions": []})),
        (
            "4.1.3-present",
            "/dialog/0/type",
            dialog(json!({"type": "example-whiteboard"})),
        ),
        (
            "4.2.1-date",
            "/sessions/0/start",
            session(json!({"start": "noon"})),
        ),
        (
            "4.2.2-duration",
            "/sessions/0/duration",
            session(json!({"duration": "1"})),
        ),
        (
            "4.2.3-range",
            "/sessions/0/parties",
            session(json!({"parties": [0, 2]})),
        ),
        (
            "4.2.4-range",
            "/sessions/0/originator",
            session(json!({"originator": 2})),
        ),
        (
            "4.2.5-session-id",
            "/sessions/0/session_id",
            session(json!({"session_id": {"local": 7}})),
        ),
        (
            "4.2.6-type",
            "/sessions/0/sessions",
            session(json!({"sessions": [1]})),
        ),
        (
            "4.2.7-range",
            "/sessions/0/dialog",
            session(json!({"dialog": [1]})),
        ),
        (
            "4.2.8-session",
            "/sessions/0/sessions/0/session",
            reference(json!({"type": "peer"})),
        ),
        (
            "4.2.8-type",
            "/sessions/0/sessions/0/type",
            reference(json!({"session": 0})),
        ),
        (
            "4.2.8-description",
            "/sessions/0/sessions/0/description",
            reference(json!({"session": 0, "type": "peer", "description": 7})),
        ),
        (
            "4.3.1-type",
            "/events/0/type",
            json!({"events": [{"time": T}]}),
        ),
        (
            "4.3.2-time",
            "/events/0/time",
            event("join", json!({"time": ABSENT})),
        ),
        (
            "4.3.2-date",
            "/events/0/time",
            event("join", json!({"time": "noon"})),
        ),
        (
            "4.3.3-present",
            "/events/0/sessions",
            event("join", json!({"sessions": ABSENT})),
        ),
        (
            "4.3.3-single",
            "/events/0/sessions",
            blind(json!({"sessions": [0]})),
        ),
        (
            "4.3.3-range",
            "/events/0/sessions",
            event("join", json!({"sessions": [0, 1]})),
        ),
        (
            "4.3.4-party",
            "/events/0/party",
            event("drop", json!({"party": ABSENT})),
        ),
        (
            "4.3.4-range",
            "/events/0/party",
            event("hold", json!({"party": 2})),
        ),
        (
            "4.3.5-dialog",
            "/events/0/dialog",
            contributors(json!({"dialog": ABSENT})),
        ),
        (
            "4.3.5-range",
            "/events/0/dialog",
            contributors(json!({"dialog": 1})),
        ),
        ("4.3.5-recording", "/events/0/dialog", {
            let mut patch = object(contributors(json!({})));
            patch.insert(
                "dialog".to_owned(),
                json!([{"type": "incomplete", "disposition": "busy"}]),
            );
            Value::Object(patch)
        }),
        (
            "4.3.6-present",
            "/events/0/channel",
            contributors(json!({"channel": ABSENT})),
        ),
        (
            "4.3.6-range",
            "/events/0/channel",
            contributors(json!({"channel": 2})),
        ),
        (
            "4.3.7-contributors",
            "/events/0/contributors",
            event("mute", json!({"contributors": [0]})),
        ),
        (
            "4.3.7-range",
            "/events/0/contributors",
            contributors(json!({"contributors": [0, 2]})),
        ),
        (
            "4.3.8-button",
            "/events/0/button",
            event("keydown", json!({})),
        ),
        (
            "4.3.8-type",
            "/events/0/button",
            event("keyup", json!({"button": 5})),
        ),
        (
            "4.3.9-transferee",
            "/events/0/transferee",
            event("unmute", json!({"transferee": 0})),
        ),
        (
            "4.3.9-range",
            "/events/0/transferee",
            blind(json!({"transferee": 2})),
        ),
        (
            "4.3.10-target",
            "/events/0/transfer_target",
            blind(json!({"transfer_target": ABSENT})),
        ),
        (
            "4.3.10-range",
            "/events/0/transfer_target",
            blind(json!({"transfer_target": 2})),
        ),
        (
            "4.3.11-consultation",
            "/events/0/consultation",
            blind(json!({"consultation": 0})),
        ),
        (
            "4.3.11-range",
            "/events/0/consultation",
            event(
                "transfer-abandoned",
                json!({"transferee": 0, "consultation": 1}),
            ),
        ),
        (
            "4.3.12-target-session",
            "/events/0/target_session",
            blind(json!({"target_session": ABSENT})),
        ),
        (
            "4.3.12-range",
            "/events/0/target_session",
            blind(json!({"target_session": 1})),
        ),
        ("4.5.1-empty", "/dialog/0/type", dialog(json!({"start": T}))),
        ("4.5.1-type", "/dialog/0/type", dialog(json!({"type": 7}))),
        (
            "4.5-removed-transfer",
            "/dialog/0/transferor",
            dialog(json!({"type": "recording", "transferor": 0})),
        ),
        (
            "4.5-removed-set",
            "/dialog/0/type",
            dialog(json!({"type": "recording-set", "recordings": []})),
        ),
        (
            "4.5-removed-history",
            "/dialog/0/party_history",
            dialog(json!({"type": "recording", "party_history": []})),
        ),
        (
            "4.5-removed-originator",
            "/dialog/0/originator",
            dialog(json!({"type": "recording", "originator": 0})),
        ),
        (
            "4.5.1-table5-x",
            "/dialog/0/filename",
            dialog(json!({"type": "incomplete", "disposition": "busy", "filename": "a.wav"})),
        ),
        (
            "4.5.12-type",
            "/dialog/0/redacted_segments",
            dialog(json!({"type": "recording", "redacted_segments": {"start": T, "end": T}})),
        ),
        (
            "4.5.12-members",
            "/dialog/0/redacted_segments/1/end",
            dialog(json!({
                "type": "recording",
                "redacted_segments": [{"start": T, "end": T}, {"start": T}]
            })),
        ),
        (
            "4.5.12-date",
            "/dialog/0/redacted_segments/1/end",
            dialog(json!({
                "type": "recording",
                "redacted_segments": [{"start": T, "end": T}, {"start": T, "end": "later"}]
            })),
        ),
        (
            "4.5.12-range",
            "/dialog/0/redacted_segments/0/parties",
            dialog(json!({
                "type": "recording",
                "redacted_segments": [{"start": T, "end": T, "parties": [0, 2]}]
            })),
        ),
        (
            "4.6.5-range",
            "/attachments/0/session",
            attachment(json!({"party": 0, "session": [0, 1]})),
        ),
        (
            "4.7.3-range",
            "/analysis/0/sessions",
            analysis(json!({"sessions": 1})),
        ),
        (
            "4.7.5-range",
            "/analysis/0/analysis",
            analysis(json!({"analysis": 1})),
        ),
        (
            "4.7.5-no-self",
            "/analysis/0/analysis",
            analysis(json!({"analysis": [0]})),
        ),
        (
            "4.8.1-ref",
            "/redacted_strings/1/ref",
            json!({"redacted_strings": [{"ref": 99999}, {"ref": 100_000}]}),
        ),
        (
            "4.8.1-unique",
            "/redacted_strings/2/ref",
            json!({"redacted_strings": [{"ref": 1}, {"ref": 2}, {"ref": 1}]}),
        ),
        (
            "4.8-types",
            "/redacted_strings/0/orig",
            json!({"redacted_strings": [{"ref": 1, "type": "FIN_ID_NUM", "orig": 7}]}),
        ),
    ]
}

/// The rules only 0.4.0 states.
fn only_0_4_0() -> Vec<(&'static str, &'static str, Value)> {
    let history = |entry: Value| dialog(json!({"type": "recording", "party_history": [entry]}));
    vec![
        (
            "5.4-unsigned-marker",
            "",
            json!({
                "parties": ABSENT, "dialog": ABSENT, "analysis": ABSENT,
                "attachments": ABSENT, "sessions": []
            }),
        ),
        ("4.3.1-type", "/dialog/0/type", dialog(json!({}))),
        (
            "4.3.1-values",
            "/dialog/0/type",
            dialog(json!({"type": "example-whiteboard"})),
        ),
        (
            "4.3.1-table1-x",
            "/dialog/0/recordings",
            dialog(json!({"type": "text", "recordings": []})),
        ),
        (
            "4.3.5-range",
            "/dialog/0/originator",
            dialog(json!({"type": "recording", "originator": 2})),
        ),
        (
            "4.3.6-must",
            "/dialog/0/recordings",
            dialog(json!({"type": "recording-set"})),
        ),
        (
            "4.3.6-range",
            "/dialog/0/recordings",
            dialog(json!({"type": "recording-set", "recordings": [1]})),
        ),
        (
            "4.3.7-range",
            "/dialog/0/recording_set",
            dialog(json!({"type": "recording", "recording_set": 1})),
        ),
        (
            "4.3.11-values",
            "/dialog/0/disposition",
            dialog(json!({"type": "incomplete", "disposition": "example-lost"})),
        ),
        (
            "4.3.13-type",
            "/dialog/0/party_history",
            dialog(json!({"type": "recording", "party_history": [1]})),
        ),
        (
            "4.3.13-party",
            "/dialog/0/party_history/0/party",
            history(json!({"time": T, "event": "join"})),
        ),
        (
            "4.3.13-time",
            "/dialog/0/party_history/0/time",
            history(json!({"party": 0, "time": "noon", "event": "join"})),
        ),
        (
            "4.3.13-event",
            "/dialog/0/party_history/0/button",
            history(json!({"party": 0, "time": T, "event": "keydown"})),
        ),
        (
            "4.3.13-event",
            "/dialog/0/party_history/0/event",
            history(json!({"party": 0, "time": T, "event": "wave", "button": "1"})),
        ),
        (
            "4.3.14-range",
            "/dialog/0/target_dialog",
            dialog(json!({"type": "transfer", "transferee": 0, "target_dialog": 1})),
        ),
        (
            "2.3.2-values",
            "/analysis/0/encoding",
            analysis(json!({"body": "hello", "encoding": "example-ascii85"})),
        ),
    ]
}

fn cases(version: Version) -> (Value, Vec<(&'static str, &'static str, Value)>) {
    let mut cases = shared(version);
    match version {
        Version::V0_4_0 => {
            cases.extend(only_0_4_0());
            (base_0_4_0(), cases)
        }
        Version::V0_5_0 => {
            cases.extend(only_0_5_0());
            (base_0_5_0(), cases)
        }
    }
}

#[test]
fn every_rule_has_a_vcon_that_breaks_it_first() {
    for version in [Version::V0_4_0, Version::V0_5_0] {
        let (base, cases) = cases(version);
        let broken = violations(&object(base.clone()), version, &supported());
        assert!(
            broken.is_empty(),
            "the base vCon of {version} keeps every rule: {broken:?}"
        );
        for (rule, pointer, patch) in &cases {
            let vcon = patched(base.clone(), patch.clone());
            let found = violations(&vcon, version, &supported());
            let first = found.first().map(|v| (v.rule, v.at.to_string()));
            assert_eq!(
                first,
                Some((*rule, (*pointer).to_owned())),
                "{version}: the first rule {vcon:?} breaks, and where"
            );
        }
        let tested: BTreeSet<&str> = cases.iter().map(|case| case.0).collect();
        let stated: BTreeSet<&str> = rules(version).iter().map(Rule::id).collect();
        assert_eq!(
            stated.difference(&tested).collect::<Vec<_>>(),
            Vec::<&&str>::new(),
            "every rule of {version} has a case"
        );
        assert_eq!(
            tested.difference(&stated).collect::<Vec<_>>(),
            Vec::<&&str>::new(),
            "every case of {version} is for a rule there is"
        );
    }
}

#[test]
fn the_tables_are_well_formed() {
    let mut kinds = BTreeSet::new();
    for version in [Version::V0_4_0, Version::V0_5_0] {
        let mut ids = BTreeSet::new();
        for rule in rules(version) {
            assert!(
                ids.insert(rule.id()),
                "{version}: {} is stated once",
                rule.id()
            );
            assert!(
                rule.text().ends_with('.') && rule.text().len() > 12,
                "{version}: {} says what it requires in a sentence",
                rule.id()
            );
            let section = rule.id().split('-').next().unwrap_or_default();
            assert!(
                section.split('.').count() <= 3
                    && section.split('.').all(|n| n.parse::<u8>().is_ok()),
                "{version}: {} starts with a section number of three parts at most",
                rule.id()
            );
            kinds.insert(rule.kind().slug());
        }
    }
    let every: BTreeSet<&str> = Kind::ALL.iter().map(|kind| kind.slug()).collect();
    assert_eq!(every.len(), Kind::ALL.len(), "no two kinds share a slug");
    assert_eq!(kinds, every, "every kind is the kind of some rule");
    for kind in Kind::ALL {
        assert!(
            !kind.title().is_empty() && !kind.title().ends_with('.'),
            "{kind:?} has a title with no full stop"
        );
    }
}

fn checked(vcon: Value) -> Result<Version, (&'static str, Version)> {
    check(&object(vcon), &supported()).map_err(|broken| (broken.rule, broken.version))
}

/// A 0.4.0 vCon with what 0.5.0 removed: a party history, a transfer, a
/// recording set and an originator.
fn legacy() -> Value {
    json!({
        "vcon": "0.4.0",
        "uuid": ID,
        "created_at": T,
        "parties": [{"tel": "+12025550100"}, {"tel": "+12025550101"}, {"tel": "+12025550102"}],
        "dialog": [
            {
                "type": "recording", "start": T, "parties": [0, 1], "originator": 1,
                "recording_set": 2, "url": URL, "content_hash": HASH,
                "party_history": [
                    {"party": 0, "time": T, "event": "join"},
                    {"party": 1, "time": T, "event": "keydown", "button": "5"}
                ]
            },
            {"type": "transfer", "transferee": 0, "transferor": 1, "transfer_target": 2, "original": 0},
            {"type": "recording-set", "recordings": [0]}
        ]
    })
}

#[test]
fn a_vcon_is_held_to_the_version_it_names() {
    assert_eq!(checked(base_0_5_0()), Ok(Version::V0_5_0), "a 0.5.0 vCon");
    assert_eq!(checked(base_0_4_0()), Ok(Version::V0_4_0), "a 0.4.0 vCon");
    assert_eq!(
        checked(legacy()),
        Ok(Version::V0_4_0),
        "0.4.0 has what 0.5.0 removed"
    );

    let mut as_0_5_0 = legacy();
    as_0_5_0["vcon"] = json!("0.5.0");
    assert_eq!(
        checked(as_0_5_0),
        Err(("4.1.10-session-must", Version::V0_5_0)),
        "the same vCon named 0.5.0 is held to 0.5.0: a dialog needs a session"
    );

    let mut as_0_4_0 = base_0_5_0();
    as_0_4_0["vcon"] = json!("0.4.0");
    as_0_4_0["dialog"] = json!([{"type": "example-whiteboard"}]);
    as_0_4_0["extensions"] = json!(["example"]);
    assert_eq!(
        checked(as_0_4_0.clone()),
        Err(("4.3.1-values", Version::V0_4_0)),
        "0.4.0 has five dialog types and no more"
    );
    as_0_4_0["vcon"] = json!("0.5.0");
    assert_eq!(
        checked(as_0_4_0),
        Ok(Version::V0_5_0),
        "0.5.0 lets an extension the vCon lists define a dialog type"
    );

    for other in [
        json!("0.3.0"),
        json!("0.6.0"),
        json!("0.5"),
        json!(""),
        json!(0.5),
        json!(null),
    ] {
        let mut vcon = base_0_5_0();
        vcon["vcon"] = other.clone();
        assert_eq!(
            checked(vcon),
            Err(("4.1.1-value", Version::V0_5_0)),
            "vcon {other} names no version that is read"
        );
    }
}

#[test]
fn redacted_strings_are_held_to_their_shape_and_references_to_nothing() {
    let with = |entries: Value, subject: &str| {
        let mut vcon = base_0_5_0();
        vcon["redacted_strings"] = entries;
        vcon["subject"] = json!(subject);
        checked(vcon)
    };
    for (entries, subject) in [
        (json!([]), "no entry, and __REDACTED_REF_1 is what was said"),
        (json!([{"ref": 1}]), "Account __REDACTED_REF_1"),
        (
            json!([{"ref": 99999, "type": "x-example", "orig": "293827344"}]),
            "__REDACTED_REF_99999 in the middle, __REDACTED_REF_3 with no entry",
        ),
        (
            json!([{"ref": 2}, {"ref": 1}]),
            "__REDACTED_REF_0 __REDACTED_REF_100000",
        ),
    ] {
        assert_eq!(
            with(entries.clone(), subject),
            Ok(Version::V0_5_0),
            "{entries} beside {subject:?} keeps every rule: a reference with no entry is text"
        );
    }
    for (entries, rule) in [
        (json!({"ref": 1}), "4.1.16-type"),
        (json!([[]]), "4.1.16-type"),
        (json!([{}]), "4.8.1-ref"),
        (json!([{"ref": 0}]), "4.8.1-ref"),
        (json!([{"ref": 100_000}]), "4.8.1-ref"),
        (json!([{"ref": -1}]), "4.8.1-ref"),
        (json!([{"ref": 1.0}]), "4.8.1-ref"),
        (json!([{"ref": "1"}]), "4.8.1-ref"),
        (json!([{"ref": null}]), "4.8.1-ref"),
        (json!([{"ref": 4}, {"ref": 4}]), "4.8.1-unique"),
        (json!([{"ref": 1, "type": 7}]), "4.8-types"),
        (json!([{"ref": 1, "orig": ["a"]}]), "4.8-types"),
    ] {
        assert_eq!(
            with(entries.clone(), "Account __REDACTED_REF_1"),
            Err((rule, Version::V0_5_0)),
            "{entries} breaks {rule}"
        );
    }
    let mut legacy = base_0_4_0();
    legacy["redacted_strings"] = json!([{"ref": 0}]);
    assert_eq!(
        checked(legacy),
        Ok(Version::V0_4_0),
        "core-04 does not define the member: in a vCon of 0.4.0 it is one it does not know"
    );
}

/// The hashes of the five bytes `hello`.
const HELLO_SHA512: &str =
    "sha512-m3HSJL1i83hdltRq0-o9czGb-8KJDKra4t_3JRlnPKcjI8PZm6XBHXx6zG4UuMXaDEZjR1wuXDre9G9zvN7AQw";
const HELLO_SHA256: &str = "sha256-LPJNul-wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ";

#[test]
fn a_content_hash_beside_a_body_is_the_hash_of_the_body() {
    let with = |version: Version, more: Value| {
        let (base, patch) = match version {
            Version::V0_5_0 => (base_0_5_0(), analysis(more)),
            Version::V0_4_0 => {
                let mut entry = object(more);
                entry.insert("dialog".to_owned(), json!(0));
                (base_0_4_0(), analysis(Value::Object(entry)))
            }
        };
        check(&patched(base, patch), &supported()).map_err(|broken| broken.rule)
    };
    for version in [Version::V0_5_0, Version::V0_4_0] {
        for (what, entry) in [
            (
                "the hash of the text",
                json!({"body": "hello", "encoding": "none", "content_hash": HELLO_SHA512}),
            ),
            (
                "the hash of the decoded bytes",
                json!({"body": "aGVsbG8", "encoding": "base64url", "content_hash": HELLO_SHA512}),
            ),
            (
                "two hashes, both right",
                json!({"body": "hello", "encoding": "none",
                       "content_hash": [HELLO_SHA256, HELLO_SHA512]}),
            ),
            (
                "an algorithm that is not computed is not judged",
                json!({"body": "hello", "encoding": "none", "content_hash": "blake3-AA"}),
            ),
            (
                "a JSON body has more than one text, and is not judged",
                json!({"body": {"a": 1}, "encoding": "json", "content_hash": HASH}),
            ),
            (
                "beside a url the hash is of the file there",
                json!({"body": "hello", "encoding": "none", "url": URL, "content_hash": HASH}),
            ),
            (
                "a hash alone, of content that was taken out",
                json!({"content_hash": HASH}),
            ),
            (
                "an empty body is no content",
                json!({"body": "", "content_hash": HASH}),
            ),
        ] {
            assert_eq!(with(version, entry), Ok(version), "{version}: {what}");
        }
        for (what, entry) in [
            (
                "the hash of other text",
                json!({"body": "hello!", "encoding": "none", "content_hash": HELLO_SHA512}),
            ),
            (
                "the hash of the encoded text, not of the bytes",
                json!({"body": "aGVsbG8", "encoding": "base64url",
                       "content_hash": "sha512-AA"}),
            ),
            (
                "one right hash and one wrong",
                json!({"body": "hello", "encoding": "none",
                       "content_hash": [HELLO_SHA512, "sha256-AA"]}),
            ),
        ] {
            assert_eq!(
                with(version, entry),
                Err("2.4.2-inline"),
                "{version}: {what}"
            );
        }
    }
}

#[test]
fn a_redacted_segment_has_its_two_times_and_names_parties_there_are() {
    let with = |segments: Value| {
        let mut vcon = base_0_5_0();
        vcon["dialog"][0]["redacted_segments"] = segments;
        checked(vcon)
    };
    for segments in [
        json!([]),
        json!([{"start": T, "end": T}]),
        json!([{"start": T, "end": T, "parties": []}, {"start": T, "end": T, "parties": [1, 0]}]),
    ] {
        assert_eq!(
            with(segments.clone()),
            Ok(Version::V0_5_0),
            "{segments} keeps every rule"
        );
    }
    for (segments, rule) in [
        (json!("all of it"), "4.5.12-type"),
        (json!([T]), "4.5.12-type"),
        (json!([{"end": T}]), "4.5.12-members"),
        (json!([{"start": T}]), "4.5.12-members"),
        (json!([{"start": T, "end": 7}]), "4.5.12-date"),
        (
            json!([{"start": T, "end": T, "parties": 0}]),
            "4.5.12-range",
        ),
        (
            json!([{"start": T, "end": T, "parties": [2]}]),
            "4.5.12-range",
        ),
    ] {
        assert_eq!(
            with(segments.clone()),
            Err((rule, Version::V0_5_0)),
            "{segments} breaks {rule}"
        );
    }
}

#[test]
fn a_vcon_that_names_no_version_is_refused_unless_allowed_and_then_taken_when_it_keeps_either() {
    let without = |mut vcon: Value| {
        object_mut(&mut vcon).remove("vcon");
        vcon
    };
    assert_eq!(
        check(&object(without(legacy())), &supported()).map_err(|broken| broken.rule),
        Err("4.1.1-present"),
        "with no rule relaxed, a vCon with no vcon member is refused"
    );
    let checked = |vcon: Value| {
        let allow = Allow::default().with_unversioned(true);
        let taken = check_allowing(&object(vcon), &supported(), allow)
            .map_err(|broken| (broken.rule, broken.version))?;
        assert!(
            taken
                .warnings
                .iter()
                .any(|warning| warning.rule == "4.1.1-present"),
            "a vCon taken without its vcon member has a warning for it: {:?}",
            taken.warnings
        );
        Ok(taken.version)
    };
    assert_eq!(
        checked(without(legacy())),
        Ok(Version::V0_4_0),
        "it keeps the rules of 0.4.0 and not those of 0.5.0"
    );
    assert_eq!(
        checked(without(base_0_5_0())),
        Ok(Version::V0_4_0),
        "it keeps both, and 0.4.0 is tried first"
    );
    let mut only_0_5_0 = without(base_0_5_0());
    only_0_5_0["dialog"] = json!([{"type": "example-whiteboard"}]);
    only_0_5_0["extensions"] = json!(["example"]);
    assert_eq!(
        checked(only_0_5_0.clone()),
        Ok(Version::V0_5_0),
        "it keeps the rules of 0.5.0 and not those of 0.4.0"
    );
    only_0_5_0["events"] = json!([{"type": "join", "time": T, "sessions": 0}]);
    assert_eq!(
        checked(only_0_5_0),
        Err(("4.3.4-party", Version::V0_5_0)),
        "it keeps neither and has sessions, so the rule of 0.5.0 is the answer"
    );
    let mut neither = without(legacy());
    neither["dialog"][0]["party_history"][0]["party"] = json!(3);
    assert_eq!(
        checked(neither),
        Err(("4.3.13-party", Version::V0_4_0)),
        "it keeps neither and has no member of 0.5.0, so the rule of 0.4.0 is the answer"
    );
    assert_eq!(
        checked(json!({"uuid": ID, "created_at": T, "sessions": []})),
        Ok(Version::V0_5_0),
        "sessions alone marks an unsigned vCon of 0.5.0"
    );
    assert_eq!(
        checked(json!({"vcon": "0.4.0", "uuid": ID, "created_at": T, "sessions": []})),
        Err(("5.4-unsigned-marker", Version::V0_4_0)),
        "0.4.0 has no sessions to mark the unsigned form with"
    );
}

fn object_mut(value: &mut Value) -> &mut Map<String, Value> {
    value.as_object_mut().expect("a test vCon is an object")
}

#[test]
fn a_date_is_an_rfc_3339_date_and_time() {
    let dates = [
        "2026-10-23T12:00:00Z",
        "2022-06-21T17:53:26.000+00:00",
        "2022-06-21T13:53:00-04:00",
        "2026-10-23T12:00:00.123456789Z",
        "2026-10-23t12:00:00z",
        "2024-02-29T23:59:59+14:00",
    ];
    for date in dates {
        assert!(checks::is_date(date), "{date} is a date");
    }
    let others = [
        "",
        "2026-10-23",
        "2026-10-23T12:00:00",
        "2026-10-23 12:00:00Z",
        "2026-10-23T12:00Z",
        "2026-13-01T00:00:00Z",
        "2026-02-29T00:00:00Z",
        "2026-10-23T24:00:00Z",
        "2026-10-23T12:00:00+0000",
        "Fri, 23 Oct 2026 12:00:00 GMT",
        "1792756800",
        " 2026-10-23T12:00:00Z",
    ];
    for other in others {
        assert!(!checks::is_date(other), "{other:?} is not a date");
    }
}

#[test]
fn what_writers_in_the_field_send_is_taken() {
    let mut half = base_0_4_0();
    half["dialog"][0]["session_id"] = json!({"local": "a0b1c2d3"});
    assert_eq!(
        checked(half),
        Ok(Version::V0_4_0),
        "a SessionId with one half"
    );

    let mut per_party = base_0_5_0();
    per_party["dialog"][0]["session_id"] = json!([{"local": "a", "remote": "b"}, {}]);
    assert_eq!(
        checked(per_party),
        Ok(Version::V0_5_0),
        "a SessionId for each party, an empty one for a party with none"
    );

    let mut text = base_0_4_0();
    text["dialog"] = json!([{
        "type": "text", "start": T, "parties": [0, 1], "body": "hello",
        "encoding": "none", "mediatype": "text/plain; charset=utf-8"
    }]);
    assert_eq!(
        checked(text),
        Ok(Version::V0_4_0),
        "a media type with a parameter"
    );

    let mut no_content = base_0_4_0();
    no_content["dialog"] = json!([{"type": "recording", "start": T, "parties": [0, 1]}]);
    assert_eq!(
        checked(no_content),
        Ok(Version::V0_4_0),
        "a recording with neither body nor url: SHOULD, not MUST"
    );

    let mut nanoseconds = base_0_4_0();
    nanoseconds["created_at"] = json!("2026-10-23T12:00:00.123456789Z");
    nanoseconds["x_example"] = json!({"any": ["thing"]});
    assert_eq!(
        checked(nanoseconds),
        Ok(Version::V0_4_0),
        "nanoseconds, and a member the draft does not define"
    );

    let mut json_body = base_0_5_0();
    json_body["analysis"] = json!([{
        "type": "summary", "vendor": "Example", "dialog": 0,
        "body": {"text": "hello"}, "encoding": "json"
    }]);
    assert_eq!(
        checked(json_body),
        Ok(Version::V0_5_0),
        "a body that is JSON, not a string"
    );

    let mut mono = base_0_5_0();
    mono["dialog"][0]["parties"] = json!(0);
    mono["events"] = json!([{
        "type": "channel-contributors", "time": T, "dialog": 0, "channel": 0, "contributors": null
    }]);
    assert_eq!(
        checked(mono),
        Ok(Version::V0_5_0),
        "channel 0 of a recording of one channel"
    );

    let mut ascii85 = base_0_5_0();
    ascii85["extensions"] = json!(["example"]);
    ascii85["attachments"] = json!([{
        "start": T, "party": 0, "session": 0, "mediatype": "application/pdf",
        "body": "87cURD]i,\"Ebo80", "encoding": "example-ascii85"
    }]);
    assert_eq!(
        checked(ascii85),
        Ok(Version::V0_5_0),
        "an encoding of an extension the vCon lists"
    );
}

#[test]
fn a_pointer_is_written_as_rfc_6901_has_it() {
    assert_eq!(Location::default().to_string(), "", "the vCon itself");
    let deep = Location::element("dialog", 0)
        .key("party_history")
        .index(12)
        .key("time");
    assert_eq!(
        deep.to_string(),
        "/dialog/0/party_history/12/time",
        "names and indices"
    );
    assert_eq!(
        format!("{deep:?}"),
        "Location(\"/dialog/0/party_history/12/time\")",
        "Debug"
    );
    let most = usize::try_from(u32::MAX).unwrap_or(usize::MAX);
    let longest = Location::element("dialog", most)
        .key("session_id")
        .index(most)
        .index(most)
        .key("local");
    assert_eq!(
        longest.to_string(),
        "/dialog/4294967295/session_id/4294967295/4294967295/local",
        "the longest pointer a rule writes fits with ten-digit indices"
    );
    let past = longest.key("past").key("more");
    assert_eq!(
        past.to_string(),
        "/dialog/4294967295/session_id/4294967295/4294967295/local/past/",
        "a pointer longer than any rule writes is cut, not wrapped"
    );
    assert!(
        std::mem::size_of::<Rejection>() <= 96,
        "a refusal is small enough to return by value: {} bytes",
        std::mem::size_of::<Rejection>()
    );
}

#[test]
fn the_refusals_inspect_had_keep_their_names() {
    let accepted = |vcon: Value, supported: &[&str]| {
        let supported = supported.iter().map(|name| (*name).to_owned()).collect();
        accept(&object(vcon), &supported, Allow::default()).map(|(uuid, _)| uuid)
    };
    assert_eq!(
        accepted(base_0_5_0(), &[]),
        Ok(ID.parse().expect("test uuid")),
        "a vCon that keeps its rules is known by its uuid"
    );
    for base in [base_0_4_0(), base_0_5_0()] {
        let with = |patch: Value| Value::Object(patched(base.clone(), patch));
        assert_eq!(
            accepted(with(json!({"uuid": ABSENT})), &[]),
            Err(Rejection::MissingUuid),
            "no uuid"
        );
        assert_eq!(
            accepted(with(json!({"uuid": [ID]})), &[]),
            Err(Rejection::BadUuid),
            "a uuid that is not a string"
        );
        assert_eq!(
            accepted(with(json!({"uuid": format!("urn:uuid:{ID}")})), &[]),
            Err(Rejection::BadUuid),
            "a uuid that is not in the text form"
        );
        assert_eq!(
            accepted(with(json!({"created_at": ABSENT})), &[]),
            Err(Rejection::MissingCreatedAt),
            "no created_at"
        );
        assert_eq!(
            accepted(with(json!({"critical": "example"})), &[]),
            Err(Rejection::BadCritical),
            "a critical that is not an array"
        );
        assert_eq!(
            accepted(with(json!({"must_support": {}})), &[]),
            Err(Rejection::BadCritical),
            "a must_support that is not an array"
        );
        assert_eq!(
            accepted(
                with(json!({"extensions": ["a", "b", "c"], "critical": ["a", "b", "c"]})),
                &["b"]
            ),
            Err(Rejection::UnsupportedCritical(vec![
                "a".to_owned(),
                "c".to_owned()
            ])),
            "every unsupported extension is named"
        );
        assert_eq!(
            accepted(with(json!({"must_support": ["a"]})), &[]),
            Err(Rejection::UnsupportedCritical(vec!["a".to_owned()])),
            "must_support is read as critical was"
        );
        assert!(
            matches!(
                accepted(with(json!({"created_at": "today"})), &[]),
                Err(Rejection::Rule(broken)) if broken.rule == "4.1.5-date"
            ),
            "any other rule is refused by its id"
        );
    }
}

/// A 0.5.0 vCon that follows every advice of the draft.
fn advised() -> Value {
    json!({
        "vcon": "0.5.0",
        "uuid": ID,
        "created_at": T,
        "parties": [
            {"name": "Alice", "validation": "badge", "tel": "+1-555-0100", "type": "person"},
            {"name": "Bob", "validation": "badge", "tel": "tel:5550101;phone-context=example.com"}
        ],
        "sessions": [{"start": T, "parties": [0, 1], "dialog": [0]}],
        "dialog": [{
            "type": "recording", "start": T, "duration": 60, "parties": [0, 1],
            "mediatype": "audio/x-wav", "url": URL, "content_hash": HASH
        }],
        "analysis": [{
            "type": "summary", "dialog": 0, "vendor": "Example", "mediatype": "text/vtt",
            "body": "WEBVTT", "encoding": "none"
        }]
    })
}

#[test]
fn every_advice_has_a_vcon_that_does_not_follow_it() {
    use super::{advice, advise};
    let none = supported();
    let base = advised();
    let found = advise(&object(base.clone()), Version::V0_5_0, &none);
    assert!(
        found.is_empty(),
        "the advised vCon follows every advice: {found:?}"
    );
    let recording = |more: Value| {
        let mut dialog = object(json!({
            "type": "recording", "start": T, "duration": 60, "parties": [0, 1],
            "mediatype": "audio/x-wav", "url": URL, "content_hash": HASH
        }));
        for (name, value) in object(more) {
            if value == ABSENT {
                dialog.remove(&name);
            } else {
                dialog.insert(name, value);
            }
        }
        json!({"dialog": [dialog]})
    };
    let cases: Vec<(&str, &str, Value)> = vec![
        (
            "4-should-content",
            "",
            json!({"parties": ABSENT, "dialog": ABSENT, "analysis": ABSENT, "sessions": ABSENT}),
        ),
        (
            "4.1.2-should-v8",
            "/uuid",
            json!({"uuid": "01a07da8-c2bb-73e5-b9a2-279e0d16bc46"}),
        ),
        (
            "4.1.8-should-uuid",
            "/redacted_from/uuid",
            json!({"redacted_from": {"type": "x"}}),
        ),
        (
            "4.1.9-should-uuid",
            "/amended_from/uuid",
            json!({"amended_from": {"url": URL, "content_hash": HASH}}),
        ),
        (
            "4.2.1-should-start",
            "/sessions/0/start",
            json!({"sessions": [{"parties": [0, 1], "dialog": [0]}]}),
        ),
        (
            "4.2.3-should-parties",
            "/sessions/0/parties",
            json!({"sessions": [{"start": T, "dialog": [0]}]}),
        ),
        (
            "4.2.7-should-dialog",
            "/dialog/0",
            json!({"sessions": [{"start": T, "parties": [0, 1]}]}),
        ),
        (
            "4.3.1-should-roles",
            "/events/0/target_session",
            json!({"events": [{
                "type": "blind-transfer", "time": T, "sessions": 0, "party": 0,
                "transferee": 1, "transfer_target": 1, "target_session": 0
            }]}),
        ),
        (
            "4.3.1-should-time",
            "/events/0/time",
            json!({"events": [{
                "type": "channel-contributors", "time": "2026-10-23T12:05:00Z", "dialog": 0,
                "channel": 0, "contributors": 0
            }]}),
        ),
        (
            "4.3.1-should-not-dialog",
            "/events/0/dialog",
            json!({"events": [{
                "type": "join", "time": T, "sessions": 0, "party": 0, "dialog": 0
            }]}),
        ),
        (
            "4.4.1-should-tel",
            "/parties/0/tel",
            json!({"parties": [{"name": "A", "validation": "v", "tel": "555 0100"}, {}]}),
        ),
        (
            "4.4.7-should-validation",
            "/parties/0/validation",
            json!({"parties": [{"name": "A"}, {}]}),
        ),
        (
            "4.4.11-should-type",
            "/parties/1/type",
            json!({"parties": [{}, {"type": "robot"}]}),
        ),
        (
            "4.5.2-should-start",
            "/dialog/0/start",
            recording(json!({"start": ABSENT})),
        ),
        (
            "4.5.4-should-parties",
            "/dialog/0/parties",
            recording(json!({"parties": ABSENT})),
        ),
        (
            "4.5.4-should-single-channel",
            "/dialog/0/parties",
            recording(json!({
                "parties": [[0, 1]], "url": ABSENT, "content_hash": ABSENT,
                "body": WAV_ONE, "encoding": "base64url"
            })),
        ),
        (
            "4.5.4-channels-unread",
            "/dialog/0/body",
            recording(json!({
                "url": ABSENT, "content_hash": ABSENT, "body": "aGVsbG8", "encoding": "base64url"
            })),
        ),
        (
            "4.5.5-should-mediatype",
            "/dialog/0/mediatype",
            recording(json!({"mediatype": "audio/flac"})),
        ),
        (
            "4.5.7-should-content",
            "/dialog/0/body",
            recording(json!({"url": ABSENT, "content_hash": ABSENT})),
        ),
        (
            "4.5.8-should-not-disposition",
            "/dialog/0/disposition",
            recording(json!({"disposition": "failed"})),
        ),
        (
            "4.5.9-should-session-id",
            "/dialog/0/session_id",
            recording(json!({"session_id": {"local": "not-a-session-id"}})),
        ),
        (
            "4.5.12-should-segments",
            "/dialog/0/redacted_segments",
            json!({"redacted_from": {"uuid": ID, "type": "x"}}),
        ),
        (
            "4.5.12-should-not-segments",
            "/dialog/0/redacted_segments",
            json!({"dialog": [{
                "type": "text", "start": T, "parties": [0], "mediatype": "text/plain",
                "body": "hi", "encoding": "none",
                "redacted_segments": [{"start": T, "end": T}]
            }]}),
        ),
        (
            "4.6.8-should-content",
            "/attachments/0/body",
            json!({"attachments": [{"start": T, "party": 0, "dialog": 0}]}),
        ),
        (
            "4.7.1-should-type",
            "/analysis/0/type",
            json!({"analysis": [{"type": "x", "dialog": 0, "vendor": "E", "mediatype": "text/vtt",
                                 "body": "WEBVTT", "encoding": "none"}]}),
        ),
        (
            "4.7.2-should-scope",
            "/analysis/0/dialog",
            json!({"analysis": [{"type": "tts", "vendor": "E", "mediatype": "text/vtt",
                                 "body": "WEBVTT", "encoding": "none"}]}),
        ),
        (
            "4.7.6-should-mediatype",
            "/analysis/0/mediatype",
            json!({"analysis": [{"type": "tts", "dialog": 0, "vendor": "E", "schema": "s",
                                 "product": "p", "body": "x", "encoding": "none"}]}),
        ),
        (
            "4.7.11-should-content",
            "/analysis/0/body",
            json!({"analysis": [{"type": "tts", "dialog": 0, "vendor": "E"}]}),
        ),
        (
            "4.7.11-should-format",
            "/analysis/0/schema",
            json!({"analysis": [{"type": "tts", "dialog": 0, "vendor": "E",
                                 "mediatype": "application/json", "body": {}, "encoding": "json"}]}),
        ),
    ];
    for (rule, pointer, patch) in &cases {
        let vcon = patched(base.clone(), patch.clone());
        let found = advise(&vcon, Version::V0_5_0, &none);
        assert!(
            found
                .iter()
                .any(|warning| warning.rule == *rule && warning.at.to_string() == *pointer),
            "{patch} does not follow {rule} at {pointer:?}: {found:?}"
        );
    }
    let tested: BTreeSet<&str> = cases.iter().map(|case| case.0).collect();
    let stated: BTreeSet<&str> = advice(Version::V0_5_0).iter().map(Rule::id).collect();
    assert_eq!(
        tested, stated,
        "every advice of 0.5.0 has a case, and no other"
    );
}

#[test]
fn a_relaxed_rule_is_a_warning_and_advice_never_refuses() {
    let mut vcon = advised();
    vcon["x_note"] = json!("kept");
    vcon["sessions"] = json!([{"parties": [0, 1], "dialog": [0]}]);
    let strict = check(&object(vcon.clone()), &supported());
    assert_eq!(
        strict.map_err(|broken| broken.rule),
        Err("4.1.3-members"),
        "a member no draft defines, with no extension listed, is refused"
    );
    let allow = Allow::default().with_unlisted_members(true);
    let taken = check_allowing(&object(vcon), &supported(), allow).expect("relaxed");
    let rules: Vec<&str> = taken.warnings.iter().map(|warning| warning.rule).collect();
    assert_eq!(
        rules,
        ["4.1.3-members", "4.2.1-should-start"],
        "the relaxed rule first, then the advice, each once"
    );
}

#[test]
fn a_tel_parameter_with_a_wide_character_is_advised_not_a_panic() {
    use super::advise;
    let mut v = advised();
    // The 14th byte of the parameter is inside a three-byte character.
    v["parties"][0]["tel"] = json!("5550101;abcdefghijkl\u{800}x");
    let found = advise(&object(v), Version::V0_5_0, &supported());
    assert!(
        found.iter().any(|w| w.rule == "4.4.1-should-tel"),
        "a local number with no phone-context is advised: {found:?}"
    );
}

#[test]
fn a_broken_rule_names_itself_its_draft_and_the_place() {
    for (mut vcon, version, draft) in [
        (base_0_4_0(), "0.4.0", "draft-ietf-vcon-vcon-core-04"),
        (base_0_5_0(), "0.5.0", "draft-ietf-vcon-vcon-core-05"),
    ] {
        vcon["created_at"] = json!("yesterday");
        let broken = check(&object(vcon), &supported()).expect_err("no date");
        let text = broken.to_string();
        for part in [broken.rule, draft, "\"/created_at\""] {
            assert!(text.contains(part), "{part} is named: {text}");
        }
        assert_eq!(broken.version.to_string(), version, "as the vCon says it");
    }
}

#[test]
fn a_vcon_that_names_no_version_breaks_the_rule_of_0_5_0() {
    for mut vcon in [base_0_4_0(), base_0_5_0()] {
        vcon.as_object_mut().expect("an object").remove("vcon");
        assert_eq!(
            checked(vcon),
            Err(("4.1.1-present", Version::V0_5_0)),
            "the draft of today, whatever else the vCon has"
        );
    }
}

#[test]
fn no_two_kinds_of_fault_have_one_title() {
    let titles: BTreeSet<&str> = Kind::ALL.iter().map(|kind| kind.title()).collect();
    assert_eq!(titles.len(), Kind::ALL.len(), "{titles:?}");
}

/// The text beside each warning and each broken rule that vcon-server
/// answers with.
#[test]
fn what_a_rule_asks_is_said_for_its_id_in_its_version_only() {
    use super::{advice, stated};
    for version in [Version::V0_4_0, Version::V0_5_0] {
        for rule in rules(version).iter().chain(advice(version)) {
            assert_eq!(
                stated(version, rule.id()),
                Some(rule.text()),
                "{} of {version}",
                rule.id()
            );
        }
        assert_eq!(stated(version, "9.9-none"), None, "no rule of {version}");
    }
    for (version, id, part) in [
        (Version::V0_4_0, "2.4-integrity", "content_hash"),
        (Version::V0_4_0, "4.3.8-url-type", "A dialog"),
        (Version::V0_4_0, "4.4.5-url-type", "An attachment"),
        (Version::V0_5_0, "2.4-integrity", "content_hash"),
        (Version::V0_5_0, "4.5.5-url-type", "A dialog"),
        (Version::V0_5_0, "4.6.6-url-type", "An attachment"),
        (Version::V0_5_0, "4.7.6-should-url-type", "An analysis"),
        (Version::V0_5_0, "6.2.2-should-rs256", "RS256"),
        (Version::V0_5_0, "6.3.3-should-rsa-oaep", "RSA-OAEP"),
        (Version::V0_5_0, "6.4-should-gzip-type", "gzipped"),
    ] {
        let text = stated(version, id).unwrap_or_default();
        assert!(text.contains(part), "{id} of {version}: {text:?}");
    }
    assert_eq!(
        stated(Version::V0_4_0, "4.5.5-url-type"),
        None,
        "a rule of the other version"
    );
}

/// The warnings of [`advise`] on the advised vCon with `patch`, of the
/// advice `rule`, by their places.
fn advised_of(rule: &str, patch: Value) -> Vec<String> {
    let vcon = patched(advised(), patch);
    super::advise(&vcon, Version::V0_5_0, &supported())
        .iter()
        .filter(|warning| warning.rule == rule)
        .map(|warning| warning.at.to_string())
        .collect()
}

/// The cases beside those of `every_advice_has_a_vcon_that_does_not_follow_it`:
/// what is near a fault and none, and the second way to have it.
#[test]
fn advice_is_given_where_it_is_due_and_nowhere_else() {
    let later = |seconds: u32| format!("2026-10-23T12:00:{seconds:02}Z");
    let wav = |more: Value| {
        let mut one = object(json!({
            "type": "recording", "parties": 0, "body": WAV_ONE, "encoding": "base64url"
        }));
        one.extend(object(more));
        dialog(Value::Object(one))
    };
    let transfer = |original: u8, consultation: u8, target: u8| {
        event(
            "consultative-transfer",
            json!({"sessions": original, "consultation": consultation, "target_session": target}),
        )
    };
    let redacted =
        |inner: Value| json!({"redacted_from": {"uuid": ID, "type": "x"}, "dialog": [inner]});
    let local = |id: &str| dialog(json!({"type": "recording", "session_id": {"local": id}}));
    let format = |more: Value| {
        let mut one = object(json!({"body": {}, "encoding": "json"}));
        one.extend(object(more));
        analysis(Value::Object(one))
    };
    let lasting = json!([{"type": "recording", "start": T, "duration": -5, "parties": 0}]);
    let mut backwards = contributors(json!({"time": T}));
    backwards["dialog"] = lasting;
    let cases: Vec<(&str, Value, &[&str])> = vec![
        // One channel in the form of one, and a text whose body is a WAV.
        ("4.5.4-should-single-channel", wav(json!({})), &[]),
        (
            "4.5.4-should-single-channel",
            wav(json!({"type": "text", "parties": [[0, 1]]})),
            &[],
        ),
        (
            "4.1.8-should-uuid",
            json!({"redacted_from": {"uuid": ID, "type": "x"}}),
            &[],
        ),
        ("4.3.1-should-roles", transfer(0, 1, 2), &[]),
        (
            "4.3.1-should-roles",
            transfer(0, 0, 1),
            &["/events/0/consultation"],
        ),
        (
            "4.3.1-should-roles",
            transfer(0, 1, 1),
            &["/events/0/target_session"],
        ),
        // The recording lasts from 12:00:00 for 60 seconds.
        ("4.3.1-should-time", contributors(json!({"time": T})), &[]),
        (
            "4.3.1-should-time",
            contributors(json!({"time": later(30)})),
            &[],
        ),
        (
            "4.3.1-should-time",
            contributors(json!({"time": "2026-10-23T12:01:00Z"})),
            &[],
        ),
        (
            "4.3.1-should-time",
            contributors(json!({"time": "2026-10-23T11:59:59Z"})),
            &["/events/0/time"],
        ),
        // A duration below zero breaks a rule of its own and ends nothing.
        ("4.3.1-should-time", backwards, &[]),
        ("4.3.1-should-not-dialog", event("join", json!({})), &[]),
        ("4.3.1-should-not-dialog", contributors(json!({})), &[]),
        // A call that was not answered has no content.
        (
            "4.5.7-should-content",
            dialog(json!({"type": "incomplete", "disposition": "busy"})),
            &[],
        ),
        (
            "4.6.8-should-content",
            attachment(json!({"body": "x"})),
            &["/attachments/0/body"],
        ),
        (
            "4.6.8-should-content",
            attachment(json!({"url": URL})),
            &["/attachments/0/body"],
        ),
        (
            "4.5.9-should-session-id",
            local("ab30317f1a784dc48ff824d0d3715d86"),
            &[],
        ),
        (
            "4.5.9-should-session-id",
            local("ab30317f1a784dc48ff824d0d3715d8"),
            &["/dialog/0/session_id"],
        ),
        (
            "4.5.9-should-session-id",
            local("ab30317f1a784dc48ff824d0d3715d8g"),
            &["/dialog/0/session_id"],
        ),
        (
            "4.5.12-should-segments",
            redacted(json!({"type": "recording", "url": URL, "redacted_segments": []})),
            &[],
        ),
        (
            "4.5.12-should-segments",
            redacted(json!({"type": "text", "body": "x", "encoding": "none"})),
            &[],
        ),
        (
            "4.5.12-should-segments",
            redacted(json!({"type": "recording"})),
            &[],
        ),
        (
            "4.7.11-should-format",
            format(json!({"schema": "s", "product": "p"})),
            &[],
        ),
        (
            "4.7.11-should-format",
            format(json!({"schema": "s"})),
            &["/analysis/0/product"],
        ),
    ];
    for (rule, patch, places) in cases {
        assert_eq!(advised_of(rule, patch.clone()), places, "{rule}: {patch}");
    }
}

#[test]
fn a_tel_is_held_to_the_grammar_of_rfc_3966() {
    let odd =
        |tel: &str| !advised_of("4.4.1-should-tel", json!({"parties": [{"tel": tel}]})).is_empty();
    for tel in [
        "+1-555-0100",
        "+1-(555)-01.00",
        "TEL:+1-555-0100",
        "+1-555-0100;ext=12;x-y",
        "+1-555-0100;a=b*'()[]/:&+$%",
        "*31#;phone-context=+1",
        "0a-F;Phone-Context=example.com",
        "12;ext=3;phone-context=example.com",
    ] {
        assert!(!odd(tel), "{tel:?} is a TEL URL");
    }
    for tel in [
        "",
        "+",
        "+-.()",
        "+1555x",
        "+155a",
        "+*1",
        "12G;phone-context=example.com",
        "--;phone-context=example.com",
        "5550100",
        "12;phone-context=",
        "12;some-longer-parameter=1",
        "+1;;a=1",
        "+1;=x",
        "+1;a_b=1",
        "+1;a=\"",
    ] {
        assert!(odd(tel), "{tel:?} is no TEL URL");
    }
}

/// core-05 4.5: a dialog with content is no placeholder, whatever its type.
#[test]
fn a_text_said_in_a_consultation_is_no_placeholder() {
    for content in [
        json!({"type": "text", "start": T, "parties": 0, "mediatype": "text/plain", "body": "hi", "encoding": "none"}),
        json!({"type": "text", "start": T, "parties": 0, "url": URL, "content_hash": HASH}),
    ] {
        let mut patch = event(
            "consultation-start",
            json!({"transferee": 1, "transfer_target": 1, "consultation": 1}),
        );
        patch["dialog"] = json!([content]);
        patch["sessions"] = json!([{"parties": [0, 1]}, {"parties": [0, 1], "dialog": [0]}]);
        assert_eq!(
            checked(Value::Object(patched(base_0_5_0(), patch))),
            Ok(Version::V0_5_0),
            "{content}"
        );
    }
}

/// Section 2.2: an UnsignedInt is at most 2^53-1. The recording has no
/// `parties`, so nothing else bounds the channel.
#[test]
fn a_whole_number_is_at_most_two_to_the_53_less_one() {
    let with_channel = |channel: u64| {
        let mut patch = contributors(json!({"channel": channel}));
        patch["dialog"] =
            json!([{"type": "recording", "start": T, "url": URL, "content_hash": HASH}]);
        checked(Value::Object(patched(base_0_5_0(), patch)))
    };
    assert_eq!(
        with_channel(9_007_199_254_740_991),
        Ok(Version::V0_5_0),
        "the largest"
    );
    assert_eq!(
        with_channel(9_007_199_254_740_992),
        Err(("4.3.6-range", Version::V0_5_0)),
        "one more"
    );
}
