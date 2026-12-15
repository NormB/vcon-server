// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Properties of `vcon::write` over generated object models: every output
//! reads back with `read::inspect` as the form, gzip flag and uuid it was
//! written with, and the unsigned JSON parsed back equals the model.
//!
//! Each generated model is built twice: once with the writer, and once as
//! the JSON value core-05 says it stands for, built here member by member.

use std::collections::BTreeSet;
use std::io::Read;

use flate2::read::GzDecoder;
use proptest::prelude::{Just, Strategy, any, prop, prop_assert_eq, prop_oneof, proptest};
use serde_json::{Map, Value, json};
use uuid::Uuid;
use vcon::Form;
use vcon::read::{Limits, inspect};
use vcon::write::{
    Analysis, Attachment, Body, Content, ContentHash, Date, Dialog, DialogIndex, DialogType,
    Disposition, Event, Parties, Party, PartyEvent, PartyIndex, Session, SessionIndex, Vcon,
};

const DATES: [&str; 3] = [
    "2022-06-21T13:53:00-04:00",
    "2026-10-27T00:00:00Z",
    "2022-06-21T17:53:26.000+00:00",
];
const MEMBER_NAMES: [&str; 3] = ["x_one", "x_two", "x_three"];
const EXTENSIONS: [&str; 3] = ["ext_one", "ext_two", "ext_three"];

#[derive(Debug, Clone)]
struct PartyDesc {
    name: Option<String>,
    tel: Option<String>,
    mailto: Option<String>,
}

#[derive(Debug, Clone)]
enum DialogDesc {
    Text {
        body: String,
        party: u8,
    },
    Recording {
        path: String,
    },
    Incomplete {
        disposition: u8,
    },
    /// A type an extension defines.
    Extension {
        extension: usize,
    },
    Placeholder,
    Empty,
}

/// A session: the parties and the dialog it names, each reduced to an
/// index that exists, and whether it has an originator.
#[derive(Debug, Clone)]
struct SessionDesc {
    parties: Vec<u8>,
    dialog: Vec<u8>,
    originator: Option<u8>,
}

/// An event: its kind (a party event, or a key event with its button),
/// its party and its sessions.
#[derive(Debug, Clone)]
struct EventDesc {
    kind: u8,
    button: String,
    party: u8,
    sessions: Vec<u8>,
}

#[derive(Debug, Clone)]
struct Model {
    uuid: u128,
    created_at: usize,
    parties: Vec<PartyDesc>,
    dialog: Vec<DialogDesc>,
    sessions: Vec<SessionDesc>,
    events: Vec<EventDesc>,
    attachments: Vec<(String, u8, u8, bool)>,
    analysis: Vec<(String, String, Value)>,
    extensions: Vec<(usize, bool)>,
    members: Vec<(usize, usize, Value)>,
}

fn text() -> impl Strategy<Value = String> {
    // Any characters, so escaping is exercised: quotes, controls, and
    // characters outside the Basic Multilingual Plane.
    ".{0,12}"
}

fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        text().prop_map(Value::from),
    ];
    leaf.prop_recursive(3, 16, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..3).prop_map(Value::Array),
            prop::collection::btree_map("[a-z]{1,4}", inner, 0..3)
                .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

fn model() -> impl Strategy<Value = Model> {
    let party = (
        prop::option::of(text()),
        prop::option::of(text()),
        prop::option::of(text()),
    )
        .prop_map(|(name, tel, mailto)| PartyDesc { name, tel, mailto });
    let dialog = prop_oneof![
        (text(), any::<u8>()).prop_map(|(body, party)| DialogDesc::Text { body, party }),
        "[a-z]{1,8}".prop_map(|path| DialogDesc::Recording { path }),
        any::<u8>().prop_map(|disposition| DialogDesc::Incomplete { disposition }),
        (0..EXTENSIONS.len()).prop_map(|extension| DialogDesc::Extension { extension }),
        Just(DialogDesc::Placeholder),
        Just(DialogDesc::Empty),
    ];
    // At least one session: a vCon with a dialog or an event has one
    // (core-05 4.1.10).
    let session = (
        prop::collection::vec(any::<u8>(), 0..4),
        prop::collection::vec(any::<u8>(), 0..4),
        prop::option::of(any::<u8>()),
    )
        .prop_map(|(parties, dialog, originator)| SessionDesc {
            parties,
            dialog,
            originator,
        });
    let event = (
        any::<u8>(),
        text(),
        any::<u8>(),
        prop::collection::vec(any::<u8>(), 1..3),
    )
        .prop_map(|(kind, button, party, sessions)| EventDesc {
            kind,
            button,
            party,
            sessions,
        });
    (
        (any::<u128>(), 0..DATES.len()),
        prop::collection::vec(party, 0..4),
        prop::collection::vec(dialog, 0..5),
        prop::collection::vec(session, 1..3),
        prop::collection::vec(event, 0..4),
        prop::collection::vec((text(), any::<u8>(), any::<u8>(), any::<bool>()), 0..3),
        prop::collection::vec((text(), text(), value()), 0..3),
        prop::collection::vec((0..EXTENSIONS.len(), any::<bool>()), 0..3),
        prop::collection::vec((0..MEMBER_NAMES.len(), 0..EXTENSIONS.len(), value()), 0..4),
    )
        .prop_map(
            |(
                (uuid, created_at),
                parties,
                dialog,
                sessions,
                events,
                attachments,
                analysis,
                extensions,
                members,
            )| {
                Model {
                    uuid,
                    created_at,
                    parties,
                    dialog,
                    sessions,
                    events,
                    attachments,
                    analysis,
                    extensions,
                    members,
                }
            },
        )
}

const DISPOSITIONS: [(Disposition, &str); 6] = [
    (Disposition::NoAnswer, "no-answer"),
    (Disposition::Congestion, "congestion"),
    (Disposition::Failed, "failed"),
    (Disposition::Busy, "busy"),
    (Disposition::HungUp, "hung-up"),
    (Disposition::VoicemailNoMessage, "voicemail-no-message"),
];

const PARTY_EVENTS: [(PartyEvent, &str); 6] = [
    (PartyEvent::Join, "join"),
    (PartyEvent::Drop, "drop"),
    (PartyEvent::Hold, "hold"),
    (PartyEvent::Unhold, "unhold"),
    (PartyEvent::Mute, "mute"),
    (PartyEvent::Unmute, "unmute"),
];

fn hash() -> ContentHash {
    ContentHash::try_new("sha512", &[1, 2, 3]).expect("hash")
}

/// `name` at the end of `list`, unless the list has it.
fn listed(list: &mut Vec<String>, name: &str) {
    if !list.iter().any(|e| e == name) {
        list.push(name.to_owned());
    }
}

/// One index as a number, any other count as an array (core-05 4.3.3,
/// 4.6.4).
fn one_or_array(indices: &[usize]) -> Value {
    match indices {
        [one] => json!(one),
        many => json!(many),
    }
}

/// The model built with the writer, and the JSON value it stands for.
fn build(m: &Model) -> (Vcon, Value, BTreeSet<String>) {
    let uuid = Uuid::from_u128(m.uuid);
    let created = DATES[m.created_at];
    let a_date = || {
        created
            .parse::<Date>()
            .expect("a generated date is RFC 3339")
    };
    let mut v = Vcon::new(uuid, a_date());
    let mut top = Map::new();
    top.insert("vcon".into(), json!("0.5.0"));
    top.insert("uuid".into(), json!(uuid.to_string()));

    // What extensions lists: the names given to use_extension, then the
    // extension of each top-level member, then that of each dialog type.
    let mut extensions: Vec<String> = Vec::new();
    let mut critical: Vec<String> = Vec::new();
    for (i, is_critical) in &m.extensions {
        let name = EXTENSIONS[*i];
        if *is_critical {
            v.use_critical_extension(name);
            listed(&mut critical, name);
        } else {
            v.use_extension(name);
        }
        listed(&mut extensions, name);
    }
    // A member set again keeps its place and takes the value and the
    // extension it was last given.
    let mut members: Vec<(&str, &str, &Value)> = Vec::new();
    for (name, extension, value) in &m.members {
        let (name, extension) = (MEMBER_NAMES[*name], EXTENSIONS[*extension]);
        v.set_member(extension, name, value.clone())
            .expect("member");
        match members.iter_mut().find(|(n, _, _)| *n == name) {
            Some(slot) => *slot = (name, extension, value),
            None => members.push((name, extension, value)),
        }
    }
    for (name, extension, value) in &members {
        listed(&mut extensions, extension);
        top.insert((*name).into(), (*value).clone());
    }
    top.insert("created_at".into(), json!(created));

    let mut parties = Vec::new();
    for p in &m.parties {
        let mut party = Party::new();
        let mut want = Map::new();
        if let Some(t) = &p.tel {
            party = party.tel(t.clone());
            want.insert("tel".into(), json!(t));
        }
        if let Some(t) = &p.mailto {
            party = party.mailto(t.clone());
            want.insert("mailto".into(), json!(t));
        }
        if let Some(t) = &p.name {
            party = party.name(t.clone());
            want.insert("name".into(), json!(t));
        }
        v.add_party(party);
        parties.push(Value::Object(want));
    }
    let n_parties = m.parties.len();

    let mut dialog = Vec::new();
    for d in &m.dialog {
        let (made, want) = match d {
            DialogDesc::Text { body, party } => {
                let mut made =
                    Dialog::text(Content::Inline(Body::Text(body.clone()))).mediatype("text/plain");
                let mut want = json!({"type": "text", "mediatype": "text/plain",
                                      "body": body, "encoding": "none"});
                if n_parties > 0 {
                    let i = usize::from(*party) % n_parties;
                    made = made.parties(Parties::One(PartyIndex::new(i)));
                    want["parties"] = json!(i);
                }
                (made, want)
            }
            DialogDesc::Recording { path } => {
                let url = format!("https://example.com/{path}.wav");
                let made = Dialog::recording(Content::External {
                    url: url.clone(),
                    hashes: vec![hash()],
                });
                let want = json!({"type": "recording", "url": url,
                                  "content_hash": hash().as_str()});
                (made, want)
            }
            DialogDesc::Incomplete { disposition } => {
                let (d, text) = DISPOSITIONS[usize::from(*disposition) % DISPOSITIONS.len()];
                (
                    Dialog::incomplete(d),
                    json!({"type": "incomplete", "disposition": text}),
                )
            }
            DialogDesc::Extension { extension } => {
                let extension = EXTENSIONS[*extension];
                listed(&mut extensions, extension);
                (
                    Dialog::extension(extension, "x-whiteboard").expect("an extension's type"),
                    json!({"type": "x-whiteboard"}),
                )
            }
            DialogDesc::Placeholder => (
                Dialog::new(DialogType::Recording),
                json!({"type": "recording"}),
            ),
            DialogDesc::Empty => (Dialog::empty(), json!({})),
        };
        v.add_dialog(made);
        dialog.push(want);
    }
    let n_dialog = m.dialog.len();

    let mut sessions = Vec::new();
    for s in &m.sessions {
        let mut made = Session::new();
        let mut want = Map::new();
        if n_parties > 0 {
            let list: Vec<usize> = s
                .parties
                .iter()
                .map(|p| usize::from(*p) % n_parties)
                .collect();
            made = made.parties(list.iter().map(|i| PartyIndex::new(*i)).collect());
            want.insert("parties".into(), json!(list));
            if let Some(o) = s.originator {
                let o = usize::from(o) % n_parties;
                made = made.originator(PartyIndex::new(o));
                want.insert("originator".into(), json!(o));
            }
        }
        if n_dialog > 0 {
            let list: Vec<usize> = s
                .dialog
                .iter()
                .map(|d| usize::from(*d) % n_dialog)
                .collect();
            made = made.dialog(list.iter().map(|i| DialogIndex::new(*i)).collect());
            want.insert("dialog".into(), json!(list));
        }
        v.add_session(made);
        sessions.push(Value::Object(want));
    }
    let n_sessions = m.sessions.len();

    let mut events = Vec::new();
    if n_parties > 0 {
        for e in &m.events {
            let party = usize::from(e.party) % n_parties;
            let list: Vec<usize> = e
                .sessions
                .iter()
                .map(|s| usize::from(*s) % n_sessions)
                .collect();
            let in_sessions: Vec<SessionIndex> =
                list.iter().map(|i| SessionIndex::new(*i)).collect();
            let kind = usize::from(e.kind) % (PARTY_EVENTS.len() + 2);
            let mut want =
                json!({"time": created, "sessions": one_or_array(&list), "party": party});
            let made = match PARTY_EVENTS.get(kind) {
                Some((kind, text)) => {
                    want["type"] = json!(text);
                    Event::party(*kind, a_date(), in_sessions, PartyIndex::new(party))
                }
                None => {
                    want["button"] = json!(e.button);
                    let (party, button) = (PartyIndex::new(party), e.button.clone());
                    if kind == PARTY_EVENTS.len() {
                        want["type"] = json!("keydown");
                        Event::keydown(a_date(), in_sessions, party, button)
                    } else {
                        want["type"] = json!("keyup");
                        Event::keyup(a_date(), in_sessions, party, button)
                    }
                }
            };
            v.add_event(made);
            events.push(want);
        }
    }

    let mut attachments = Vec::new();
    if n_parties > 0 {
        for (purpose, party, of, of_session) in &m.attachments {
            let p = usize::from(*party) % n_parties;
            let content = Content::Inline(Body::Bytes(purpose.as_bytes().to_vec()));
            use base64::Engine;
            let body = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(purpose);
            let mut want = json!({"purpose": purpose, "start": created, "party": p,
                                  "mediatype": "application/octet-stream",
                                  "body": body, "encoding": "base64url"});
            // Of a dialog, or of a session where there is no dialog or
            // the model says so (core-05 4.6.4).
            let made = if *of_session || n_dialog == 0 {
                let s = usize::from(*of) % n_sessions;
                want["session"] = json!(s);
                Attachment::of_sessions(
                    a_date(),
                    PartyIndex::new(p),
                    vec![SessionIndex::new(s)],
                    content,
                )
            } else {
                let d = usize::from(*of) % n_dialog;
                want["dialog"] = json!(d);
                Attachment::new(a_date(), PartyIndex::new(p), DialogIndex::new(d), content)
            };
            v.add_attachment(
                made.purpose(purpose.clone())
                    .mediatype("application/octet-stream"),
            );
            attachments.push(want);
        }
    }

    let mut analysis = Vec::new();
    for (kind, vendor, body) in &m.analysis {
        v.add_analysis(Analysis::new(
            kind.clone(),
            vendor.clone(),
            Content::Inline(Body::Json(body.clone())),
        ));
        analysis.push(json!({"type": kind, "vendor": vendor, "body": body, "encoding": "json"}));
    }

    if !extensions.is_empty() {
        top.insert("extensions".into(), json!(extensions));
    }
    if !critical.is_empty() {
        top.insert("critical".into(), json!(critical));
    }
    top.insert("sessions".into(), Value::Array(sessions));
    top.insert("parties".into(), Value::Array(parties));
    if !events.is_empty() {
        top.insert("events".into(), Value::Array(events));
    }
    top.insert("dialog".into(), Value::Array(dialog));
    top.insert("analysis".into(), Value::Array(analysis));
    top.insert("attachments".into(), Value::Array(attachments));
    (v, Value::Object(top), critical.into_iter().collect())
}

fn gunzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    GzDecoder::new(bytes).read_to_end(&mut out).expect("gzip");
    out
}

proptest! {
    #[test]
    fn every_model_is_written_as_the_json_it_stands_for_and_reads_back(m in model()) {
        let (v, expected, supported) = build(&m);
        let limits = Limits::new(1 << 20);
        let json = v.to_json().expect("every generated model is valid");
        let back: Value = serde_json::from_slice(&json).expect("JSON");
        prop_assert_eq!(&back, &expected, "the JSON parsed back equals the model");

        let unsigned = inspect(&json, None, &limits, &supported).expect("inspect accepts it");
        prop_assert_eq!(
            (unsigned.form, unsigned.gzip, unsigned.uuid),
            (Form::Unsigned, false, v.uuid()), "inspect reads the unsigned form with its uuid");

        let gz = v.to_gzip().expect("gzip");
        prop_assert_eq!(gunzip(&gz), json, "the gzip form inflates to the unsigned form");
        let gzipped = inspect(&gz, None, &limits, &supported).expect("inspect accepts it");
        prop_assert_eq!(
            (gzipped.form, gzipped.gzip, gzipped.uuid),
            (Form::Unsigned, true, v.uuid()), "inspect reads the gzip form with its uuid");
    }
}
