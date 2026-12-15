// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The examples of draft-ietf-vcon-vcon-core-05, built with `vcon::write`:
//! B.4 and B.1 with the builder, B.8 by redacting B.4 and B.9 by amending
//! it. Each output equals the draft's file as a JSON value; member order
//! and whitespace are the draft authors' and are not compared.

use std::collections::BTreeSet;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;
use uuid::Uuid;
use vcon::Form;
use vcon::read::{Limits, inspect};
use vcon::write::{
    Analysis, Body, Channel, Content, ContentHash, Date, Dialog, DialogIndex, Duration, Event,
    Parties, Party, PartyEvent, PartyIndex, RedactionType, Reference, Session, SessionIndex, Vcon,
};

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ietf/core-05")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_slice(&bytes).expect("the fixture is JSON")
}

fn uuid(text: &str) -> Uuid {
    text.parse().expect("example uuid")
}

fn date(text: &str) -> Date {
    text.parse().expect("an example date is RFC 3339")
}

const B4_UUID: &str = "01a16b86-96e7-80a8-b9a2-279e0d16bc46";
const B8_UUID: &str = "01928e10-193e-8231-b9a2-279e0d16bc46";
const B9_UUID: &str = "01a16b86-9ea3-8a32-a20f-d188127fad29";
const B1_UUID: &str = "01a16b86-9a63-8346-b9a2-279e0d16bc46";
const CREATED: &str = "2022-06-21T13:53:00-04:00";
const START: &str = "2022-06-21T17:53:26.000+00:00";
const RECORDING_HASH: &str =
    "sha512-Y-Q9eclT6b5hFyIfLtnFAAXgqFzN5_Cjr3JQ3DMmcnpXHkGMgtvaxrLW2R2OhFTzR-DinyrngBG2w9lTZXr1EQ";
const RECORDING_URL: &str = "https://github.com/ietf-wg-vcon/draft-ietf-vcon-vcon-core/raw/refs/heads/main/examples/ab_call_2ch.ogg";

const ALICE: PartyIndex = PartyIndex::new(0);
const BOB: PartyIndex = PartyIndex::new(1);
const CALL: DialogIndex = DialogIndex::new(0);

fn hash() -> ContentHash {
    RECORDING_HASH
        .parse::<ContentHash>()
        .expect("the draft's hash")
}

fn seconds(duration: f64) -> Duration {
    Duration::try_from_secs_f64(duration).expect("duration")
}

/// One channel for each of the two parties.
fn both() -> Parties {
    Parties::Channels(vec![Channel::One(ALICE), Channel::One(BOB)])
}

/// The recording of B.4 with its content left to the caller.
fn call(content: Content) -> Dialog {
    Dialog::recording(content)
        .start(date(START))
        .duration(seconds(32.932396))
        .parties(both())
        .mediatype("audio/ogg")
        .filename("ab_call_2ch.ogg")
}

/// The session of the call: both parties received it, and `dialog` is
/// part of it.
fn session(duration: f64, dialog: Vec<DialogIndex>) -> Session {
    Session::new()
        .start(date(START))
        .duration(seconds(duration))
        .parties(vec![ALICE, BOB])
        .dialog(dialog)
}

/// Party `i`'s telephone number in B.4. The draft's illustrative numbers
/// are allowed only in the fixture directory, so they are read from there.
fn tel(i: usize) -> String {
    fixture("ab_call_ext_rec.vcon")["parties"][i]["tel"]
        .as_str()
        .expect("a tel")
        .to_owned()
}

/// A vCon with the two parties every example has.
fn alice_and_bob(id: &str) -> Vcon {
    let mut v = Vcon::new(uuid(id), date(CREATED));
    v.add_party(Party::new().tel(tel(0)).name("Alice"));
    v.add_party(Party::new().tel(tel(1)).name("Bob"));
    v
}

/// B.4, Two Party Call vCon With Externally Referenced Recording.
fn b4() -> Vcon {
    let mut v = alice_and_bob(B4_UUID);
    v.add_dialog(call(Content::External {
        url: RECORDING_URL.into(),
        hashes: vec![hash()],
    }));
    v.add_session(session(32.932396, vec![CALL]));
    v
}

fn written(v: &Vcon) -> Value {
    serde_json::from_slice(&v.to_json().expect("written")).expect("JSON")
}

fn read_uuid(v: &Vcon) -> Uuid {
    let bytes = v.to_json().expect("written");
    let found = inspect(&bytes, None, &Limits::new(1 << 20), &BTreeSet::new()).expect("a vCon");
    assert_eq!(
        (found.form, found.gzip),
        (Form::Unsigned, false),
        "an unsigned vCon, not gzipped"
    );
    found.uuid
}

#[test]
fn b4_built_with_the_builder_equals_the_drafts_file() {
    let v = b4();
    assert_eq!(
        written(&v),
        fixture("ab_call_ext_rec.vcon"),
        "B.4 built with the builder equals the draft's file"
    );
    assert_eq!(read_uuid(&v), uuid(B4_UUID), "inspect reads B.4's uuid");
}

/// B.1, Two Party Call vCon With Inline Recording: the recording in the
/// vCon, and the events that say when each party joined and dropped. The
/// recording's bytes are taken from the draft's file.
#[test]
fn b1_built_with_the_builder_equals_the_drafts_file() {
    let expected = fixture("ab_call_int_rec.vcon");
    let body = expected["dialog"][0]["body"].as_str().expect("a body");
    let audio = URL_SAFE_NO_PAD.decode(body).expect("base64url");
    let mut v = alice_and_bob(B1_UUID);
    v.add_dialog(
        Dialog::recording(Content::Inline(Body::Bytes(audio)))
            .start(date(START))
            .duration(seconds(4.72))
            .parties(both())
            .mediatype("audio/x-wav")
            .filename("ab_call.wav"),
    );
    let whole = v.add_session(session(4.72, vec![CALL]));
    assert_eq!(whole, SessionIndex::new(0), "the one session");
    for (kind, time) in [
        (PartyEvent::Join, START),
        (PartyEvent::Drop, "2022-06-21T17:53:30.720+00:00"),
    ] {
        for party in [ALICE, BOB] {
            v.add_event(Event::party(kind, date(time), vec![whole], party));
        }
    }
    assert_eq!(
        written(&v),
        expected,
        "B.1 built with the builder equals the draft's file"
    );
    assert_eq!(read_uuid(&v), uuid(B1_UUID), "inspect reads B.1's uuid");
}

/// B.8, Redacted vCon: B.4 with the telephone numbers and the recording's
/// url redacted and a redacted transcript added. The transcript's body is
/// taken from the draft's file, since it is the analysis vendor's data, not
/// something this crate builds. The draft gives the redaction the type
/// `PII Redaction`, which is none of the types of its section 4.8.2.
#[test]
fn b8_made_by_redacting_b4_equals_the_drafts_file() {
    let expected = fixture("ab_call_ext_rec_redacted.vcon");
    let mut v = Vcon::redact(
        &b4(),
        uuid(B8_UUID),
        RedactionType::Other("PII Redaction".into()),
        Reference::by_uuid(uuid(B4_UUID)),
    )
    .expect("redacted");
    v.replace_party(ALICE, Party::new().name("Alice"))
        .expect("party");
    v.replace_party(BOB, Party::new().name("Bob"))
        .expect("party");
    v.replace_dialog(CALL, call(Content::HashOnly(vec![hash()])))
        .expect("dialog");
    let transcript = expected["analysis"][0]["body"].clone();
    v.add_analysis(
        Analysis::new(
            "transcript-redacted",
            "CapitalOne",
            Content::Inline(Body::Json(transcript)),
        )
        .dialog(CALL)
        .schema("data_labeler_schema")
        .product("dataprofiler"),
    );
    assert_eq!(
        written(&v),
        expected,
        "B.8 made by redacting B.4 equals the draft's file"
    );
    assert_eq!(read_uuid(&v), uuid(B8_UUID), "inspect reads B.8's uuid");
}

/// B.9, Amended Signed vCon: B.4 with a text dialog from Bob added to the
/// session of the call.
#[test]
fn b9_made_by_amending_b4_equals_the_drafts_file() {
    let mut v =
        Vcon::amend(&b4(), uuid(B9_UUID), Reference::by_uuid(uuid(B4_UUID))).expect("amended");
    let greeting = v.add_dialog(
        Dialog::text(Content::Inline(Body::Text("Good day!".into())))
            .start(date(START))
            .parties(Parties::Channels(vec![Channel::One(BOB)]))
            .mediatype("text/plain"),
    );
    v.replace_session(
        SessionIndex::new(0),
        session(32.932396, vec![CALL, greeting]),
    )
    .expect("session");
    assert_eq!(
        written(&v),
        fixture("ab_call_ext_rec_amended.vcon"),
        "B.9 made by amending B.4 equals the draft's file"
    );
    assert_eq!(read_uuid(&v), uuid(B9_UUID), "inspect reads B.9's uuid");
}

#[test]
fn the_link_objects_are_written_as_the_draft_shows_them() {
    let b8 = Vcon::redact(
        &b4(),
        uuid(B8_UUID),
        RedactionType::Other("PII Redaction".into()),
        Reference::by_uuid(uuid(B4_UUID)),
    )
    .expect("redacted");
    assert_eq!(
        written(&b8)["redacted_from"],
        fixture("ab_call_ext_rec_redacted.vcon")["redacted_from"],
        "the Redacted_from Object as B.8 shows it"
    );
    let b9 = Vcon::amend(&b4(), uuid(B9_UUID), Reference::by_uuid(uuid(B4_UUID))).expect("amended");
    assert_eq!(
        written(&b9)["amended_from"],
        fixture("ab_call_ext_rec_amended.vcon")["amended_from"],
        "the Amended_from Object as B.9 shows it"
    );
}
