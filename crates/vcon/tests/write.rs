// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon::write` through the crate's public API: each rule of the writer,
//! and every output read back with `read::inspect`.

use std::collections::BTreeSet;
use std::io::Read;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::read::GzDecoder;
use serde_json::{Value, json};
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};
use uuid::Uuid;
use vcon::Form;
use vcon::read::{Limits, MAX_JSON_DEPTH, Rejection, inspect};
use vcon::write::{
    Analysis, AnalysisIndex, Attachment, AttachmentIndex, Body, Channel, CivicAddress, Content,
    ContentHash, Date, Dialog, DialogIndex, DialogType, Disposition, Duration, Event, EventIndex,
    EventType, Parties, Party, PartyEvent, PartyIndex, RedactionType, Reference, Session,
    SessionChannel, SessionId, SessionIds, SessionIndex, SessionReference, SessionRelation,
    Transfer, VERSION, Vcon, WriteError, uuid_v8,
};

const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const PRIOR: &str = "01a07da8-c5c1-8db4-a20f-d188127fad29";
const CREATED: &str = "2022-06-21T13:53:00-04:00";
const LIMITS: Limits = Limits::new(1 << 20);

fn id() -> Uuid {
    ID.parse().expect("test uuid")
}

fn prior() -> Uuid {
    PRIOR.parse().expect("test uuid")
}

fn date(text: &str) -> Date {
    text.parse().expect("a test date is RFC 3339")
}

fn base() -> Vcon {
    Vcon::new(id(), date(CREATED))
}

/// A vCon with one empty session, so that a dialog or an event may be
/// added to it (core-05 4.1.10).
fn in_a_session() -> Vcon {
    let mut v = base();
    v.add_session(Session::new());
    v
}

fn sha512(bytes: &[u8]) -> ContentHash {
    ContentHash::try_new("sha512", bytes).expect("test hash")
}

fn sha256(bytes: &[u8]) -> ContentHash {
    ContentHash::try_new("sha256", bytes).expect("test hash")
}

fn external(url: &str) -> Content {
    Content::External {
        url: url.to_owned(),
        hashes: vec![sha512(&[1, 2, 3])],
    }
}

/// The type a redaction that removes personal data in general names.
fn pii() -> RedactionType {
    RedactionType::Other("PII Redaction".to_owned())
}

fn written(v: &Vcon) -> Result<Value, WriteError> {
    v.to_json()
        .map(|bytes| serde_json::from_slice(&bytes).expect("the output is JSON"))
}

fn json_of(v: &Vcon) -> Value {
    written(v).expect("the vCon is written")
}

fn text_of(v: &Vcon) -> String {
    String::from_utf8(v.to_json().expect("the vCon is written")).expect("UTF-8")
}

/// What `inspect` finds in `body`, with no extension supported.
fn found(body: &[u8]) -> Result<(Form, bool, Uuid), Rejection> {
    inspect(body, None, &LIMITS, &BTreeSet::new()).map(|i| (i.form, i.gzip, i.uuid))
}

fn gunzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    GzDecoder::new(bytes)
        .read_to_end(&mut out)
        .expect("the output is gzip");
    out
}

const P0: PartyIndex = PartyIndex::new(0);
const P1: PartyIndex = PartyIndex::new(1);
const D0: DialogIndex = DialogIndex::new(0);
const S0: SessionIndex = SessionIndex::new(0);

/// A vCon with two parties, one recording and the session of the call,
/// which index tests refer to.
fn with_two_parties_and_a_recording() -> Vcon {
    let mut v = base();
    v.add_party(Party::new().name("Alice"));
    v.add_party(Party::new().name("Bob"));
    v.add_dialog(Dialog::recording(external("https://example.com/a.mp3")));
    v.add_session(Session::new().parties(vec![P0, P1]).dialog(vec![D0]));
    v
}

// --- WRT-1: version, uuid, created_at and dates ---

#[test]
fn a_new_vcon_holds_its_version_uuid_creation_time_and_the_four_arrays() {
    assert_eq!(
        text_of(&base()),
        format!(
            r#"{{"vcon":"0.5.0","uuid":"{ID}","created_at":"{CREATED}","parties":[],"dialog":[],"analysis":[],"attachments":[]}}"#
        ),
        "only vcon, uuid, created_at and the four empty arrays"
    );
}

#[test]
fn the_version_written_is_that_of_core_05() {
    assert_eq!(VERSION, "0.5.0", "the syntax version of core-05 4.1.1");
    for v in [base(), golden_a(), golden_b()] {
        assert_eq!(
            json_of(&v)["vcon"],
            json!("0.5.0"),
            "every output says its version"
        );
        assert!(
            text_of(&v).starts_with(r#"{"vcon":"0.5.0","uuid":""#),
            "the version is the first member"
        );
    }
}

#[test]
fn the_uuid_is_written_in_lower_case_and_read_back_unchanged() {
    let upper: Uuid = ID.to_uppercase().parse().expect("upper-case uuid");
    let v = Vcon::new(upper, date(CREATED));
    let bytes = v.to_json().expect("written");
    assert_eq!(
        json_of(&v)["uuid"],
        json!(ID),
        "the uuid is written in lower case"
    );
    assert_eq!(
        found(&bytes),
        Ok((Form::Unsigned, false, id())),
        "inspect reads the same uuid back"
    );
}

#[test]
fn a_date_is_kept_exactly_as_given() {
    for text in [
        "2022-06-21T17:53:26.000+00:00",
        "2022-06-21T13:53:00-04:00",
        "2022-06-21T17:53:27.200000+00:00",
        "2026-10-27T00:00:00Z",
    ] {
        assert_eq!(
            text.parse::<Date>().expect(text).as_str(),
            text,
            "the date text is kept as given"
        );
    }
}

#[test]
fn a_date_without_an_offset_or_not_rfc3339_is_refused() {
    for text in [
        "2022-06-21T13:53:00",
        "2022-06-21",
        "13:53:00Z",
        "2022-13-01T00:00:00Z",
        "2022-06-21T13:53:00+0400",
        "yesterday",
        "",
    ] {
        assert_eq!(text.parse::<Date>(), Err(WriteError::BadDate), "{text:?}");
    }
}

#[test]
fn a_date_from_a_time_is_rfc3339_with_its_offset() {
    let utc = OffsetDateTime::from_unix_timestamp(1_655_833_980).expect("time");
    let eastern = utc.to_offset(UtcOffset::from_hms(-4, 0, 0).expect("offset"));
    assert_eq!(
        Date::try_from(eastern).expect("written").as_str(),
        "2022-06-21T13:53:00-04:00",
        "an OffsetDateTime is written with its offset"
    );
    let with_fraction =
        OffsetDateTime::from_unix_timestamp_nanos(1_655_833_980_250_000_000).expect("time");
    let text = Date::try_from(with_fraction).expect("written");
    let back = OffsetDateTime::parse(text.as_str(), &Rfc3339).expect("RFC 3339");
    assert_eq!(back, with_fraction, "the written date is the same instant");
    assert_eq!(
        text.as_str().parse::<Date>().as_ref(),
        Ok(&text),
        "the written date parses back to itself"
    );
}

#[test]
fn a_time_whose_offset_rfc3339_cannot_write_is_refused() {
    let odd = OffsetDateTime::from_unix_timestamp(0)
        .expect("time")
        .to_offset(UtcOffset::from_hms(1, 0, 30).expect("offset"));
    assert_eq!(
        Date::try_from(odd),
        Err(WriteError::BadDate),
        "an offset with seconds cannot be written in RFC 3339"
    );
}

// --- WRT-2: uuid_v8 ---

/// The expected values were computed with Python's hashlib, not with this
/// crate: rand_b = int.from_bytes(sha1(fqhn).digest()[:8], "big") >> 2.
#[test]
fn uuid_v8_matches_a_vector_computed_independently() {
    let u = uuid_v8(0x01a0_7da8_c2bb, 0x3e5, "vcon.example.com");
    assert_eq!(
        u.to_string(),
        "01a07da8-c2bb-83e5-b7dd-b0a177be8d34",
        "the vector computed with Python's hashlib"
    );
    assert_eq!(u.get_version_num(), 8, "version 8");
    assert_eq!(
        u.get_variant(),
        uuid::Variant::RFC4122,
        "the RFC 9562 variant"
    );
}

#[test]
fn two_hosts_differ_only_in_rand_b() {
    let a = uuid_v8(0x01a0_7da8_c2bb, 0x3e5, "vcon.example.com");
    let b = uuid_v8(0x01a0_7da8_c2bb, 0x3e5, "calls.example.org");
    assert_eq!(
        b.to_string(),
        "01a07da8-c2bb-83e5-aee2-8091e87f6e9a",
        "the second host's vector, computed with Python's hashlib"
    );
    assert_eq!(
        a.as_bytes()[..8],
        b.as_bytes()[..8],
        "time, version and rand_a are the same for both hosts"
    );
    assert_ne!(
        a.as_bytes()[8..],
        b.as_bytes()[8..],
        "rand_b differs between the hosts"
    );
}

#[test]
fn uuid_v8_uses_only_the_low_48_bits_of_time_and_12_of_rand_a() {
    assert_eq!(
        uuid_v8(0, 0, "vcon.example.com").to_string(),
        "00000000-0000-8000-b7dd-b0a177be8d34",
        "the lowest time and rand_a"
    );
    assert_eq!(
        uuid_v8(u64::MAX, u16::MAX, "vcon.example.com").to_string(),
        "ffffffff-ffff-8fff-b7dd-b0a177be8d34",
        "only the low 48 bits of time and 12 of rand_a are used"
    );
}

// --- WRT-3, WRT-4: compact output in the draft's order ---

/// Every member the first golden model sets, in the order core-05 defines
/// them, then the extension members in the order they were set.
const GOLDEN_A: &str = concat!(
    r#"{"vcon":"0.5.0","uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","extensions":["example_ext"],"#,
    r#""created_at":"2022-06-21T13:53:00-04:00","updated_at":"2022-06-21T14:00:00-04:00","#,
    r#""subject":"Golden","amended_from":{"uuid":"01a07da8-c5c1-8db4-a20f-d188127fad29"},"#,
    r#""sessions":[{"start":"2022-06-21T17:53:26.000+00:00","duration":60,"parties":[0,1],"dialog":[0,1]}],"#,
    r#""parties":[{"tel":"+15555550100","name":"Alice","validation":"none","type":"person"},"#,
    r#"{"mailto":"bob@example.com","civicaddress":{"country":"US","a1":"CA"},"org":"Example","dept":"Sales"}],"#,
    r#""events":[{"type":"join","time":"2022-06-21T17:53:26.000+00:00","sessions":0,"party":0},"#,
    r#"{"type":"keydown","time":"2022-06-21T17:53:40Z","sessions":0,"party":1,"button":"5"}],"#,
    r#""dialog":[{"type":"recording","start":"2022-06-21T17:53:26.000+00:00","duration":33.12,"#,
    r#""parties":[0,1],"mediatype":"audio/x-mp3","filename":"a.mp3","url":"https://example.com/a.mp3","#,
    r#""content_hash":"sha512-AQID"},"#,
    r#"{"type":"text","start":"2022-06-21T17:54:00Z","parties":1,"mediatype":"text/plain","#,
    r#""body":"Hi","encoding":"none","message_id":"<m1@example.com>"}],"#,
    r#""analysis":[{"type":"summary","dialog":[0,1],"attachment":0,"vendor":"Example","#,
    r#""product":"p","schema":"s","body":{"text":"ok"},"encoding":"json"}],"#,
    r#""attachments":[{"purpose":"notes","start":"2022-06-21T17:55:00Z","party":0,"dialog":0,"#,
    r#""mediatype":"application/octet-stream","body":"AQID","encoding":"base64url"}],"#,
    r#""example_ext_b":1,"example_ext_a":{"k":[true,null]}}"#
);

fn golden_a() -> Vcon {
    let mut v = base();
    v.use_extension("example_ext");
    v.set_updated_at(date("2022-06-21T14:00:00-04:00"));
    v.set_subject("Golden");
    v.set_amended_from(Reference::by_uuid(prior()));
    let alice = v.add_party(
        Party::new()
            .tel("+15555550100")
            .name("Alice")
            .validation("none")
            .kind("person"),
    );
    let bob = v.add_party(
        Party::new()
            .mailto("bob@example.com")
            .civicaddress(CivicAddress::new().country("US").a1("CA"))
            .org("Example")
            .dept("Sales"),
    );
    let call = v.add_dialog(
        Dialog::recording(external("https://example.com/a.mp3"))
            .start(date("2022-06-21T17:53:26.000+00:00"))
            .duration(Duration::try_from_secs_f64(33.12).expect("duration"))
            .parties(Parties::Channels(vec![
                Channel::One(alice),
                Channel::One(bob),
            ]))
            .mediatype("audio/x-mp3")
            .filename("a.mp3"),
    );
    let text = v.add_dialog(
        Dialog::text(Content::Inline(Body::Text("Hi".into())))
            .start(date("2022-06-21T17:54:00Z"))
            .parties(Parties::One(bob))
            .mediatype("text/plain")
            .message_id("<m1@example.com>"),
    );
    let session = v.add_session(
        Session::new()
            .start(date("2022-06-21T17:53:26.000+00:00"))
            .duration(Duration::try_from_secs(60).expect("duration"))
            .parties(vec![alice, bob])
            .dialog(vec![call, text]),
    );
    v.add_event(Event::party(
        PartyEvent::Join,
        date("2022-06-21T17:53:26.000+00:00"),
        vec![session],
        alice,
    ));
    v.add_event(Event::keydown(
        date("2022-06-21T17:53:40Z"),
        vec![session],
        bob,
        "5",
    ));
    let notes = v.add_attachment(
        Attachment::new(
            date("2022-06-21T17:55:00Z"),
            alice,
            call,
            Content::Inline(Body::Bytes(vec![1, 2, 3])),
        )
        .purpose("notes")
        .mediatype("application/octet-stream"),
    );
    v.add_analysis(
        Analysis::new(
            "summary",
            "Example",
            Content::Inline(Body::Json(json!({"text": "ok"}))),
        )
        .dialogs(vec![call, text])
        .attachment(notes)
        .product("p")
        .schema("s"),
    );
    v.set_member("example_ext", "example_ext_b", json!(1))
        .expect("member");
    v.set_member("example_ext", "example_ext_a", json!({"k": [true, null]}))
        .expect("member");
    v
}

/// The members the first golden model leaves out: critical, redacted_from
/// with a url, session references, the transfer and channel events, nested
/// parties, session ids, the empty Dialog Object, a placeholder, types
/// and members of an extension, several hashes, and an attachment and an
/// analysis of sessions.
const GOLDEN_B: &str = concat!(
    r#"{"vcon":"0.5.0","uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","extensions":["ext_c","ext_d"],"critical":["ext_c"],"#,
    r#""created_at":"2022-06-21T13:53:00-04:00","#,
    r#""redacted_from":{"uuid":"01a07da8-c5c1-8db4-a20f-d188127fad29","type":"CONTACT_INFO","#,
    r#""url":"https://example.com/prior.vcon","content_hash":["sha512-AQID","sha256-BAUG"]},"#,
    r#""sessions":[{"start":"2022-06-21T17:53:00Z","duration":60,"parties":[0,1,2],"originator":1,"#,
    r#""session_id":{"local":"L","remote":"R"},"#,
    r#""sessions":[{"session":1,"type":"child","description":"The target is consulted"},"#,
    r#"{"session":2,"type":"ext-d-replay","ext_d_reason":"audit"}],"dialog":[0,1]},"#,
    r#"{"parties":[1,2]},{}],"#,
    r#""parties":[{},{"name":"anonymous"},"#,
    r#"{"sip":"sip:carol@example.com","stir":"a.b.c","did":"did:example:123","gmlpos":"37.0 -122.0","uuid":"agent-7"}],"#,
    r#""events":[{"type":"consultation-start","time":"2022-06-21T17:53:27Z","sessions":0,"party":1,"#,
    r#""transferee":0,"transfer_target":2,"consultation":1},"#,
    r#"{"type":"consultative-transfer","time":"2022-06-21T17:53:27Z","sessions":0,"party":1,"#,
    r#""transferee":0,"transfer_target":2,"consultation":1,"target_session":2},"#,
    r#"{"type":"channel-contributors","time":"2022-06-21T17:53:27Z","dialog":0,"channel":1,"contributors":[1,2]},"#,
    r#"{"type":"ext-d-tool-call","time":"2022-06-21T17:53:27Z","sessions":[0,1],"party":2,"dialog":0,"ext_d_tool":"lookup"}],"#,
    r#""dialog":[{"type":"recording","parties":[[0,1],null],"#,
    r#""content_hash":"sha512-AQID","session_id":[[{"local":"L","remote":"R"},{}],{}],"#,
    r#""application":"Example Meet","ext_c_flag":true},"#,
    r#"{"type":"incomplete","duration":2.0,"parties":[2,0],"disposition":"no-answer"},"#,
    r#"{},"#,
    r#"{"type":"recording"},"#,
    r#"{"type":"ext-d-whiteboard","start":"2022-06-21T17:53:00Z"}],"#,
    r#""analysis":[{"type":"transcript","dialog":0,"mediatype":"application/json","filename":"t.json","#,
    r#""vendor":"Example","url":"https://example.com/t.json","content_hash":["sha512-AQID","sha256-BAUG"]},"#,
    r#"{"type":"summary","sessions":0,"analysis":0,"vendor":"Example"}],"#,
    r#""attachments":[{"start":"2022-06-21T17:53:00Z","party":2,"dialog":0,"filename":"x.pdf"},"#,
    r#"{"start":"2022-06-21T17:53:00Z","party":2,"session":[0,1]}]}"#
);

fn golden_b() -> Vcon {
    let two = || vec![sha512(&[1, 2, 3]), sha256(&[4, 5, 6])];
    let t = || date("2022-06-21T17:53:27Z");
    let s = || date("2022-06-21T17:53:00Z");
    let (s0, s1, s2) = (S0, SessionIndex::new(1), SessionIndex::new(2));
    let mut v = base();
    v.use_critical_extension("ext_c");
    v.set_redacted_from(
        RedactionType::ContactInfo,
        Reference::by_uuid(prior()).with_url("https://example.com/prior.vcon", two()),
    );
    let p0 = v.add_party(Party::new());
    let p1 = v.add_party(Party::new().name("anonymous"));
    let p2 = v.add_party(
        Party::new()
            .sip("sip:carol@example.com")
            .stir("a.b.c")
            .did("did:example:123")
            .gmlpos("37.0 -122.0")
            .uuid("agent-7"),
    );
    let d0 = v.add_dialog(
        Dialog::recording(Content::HashOnly(vec![sha512(&[1, 2, 3])]))
            .parties(Parties::Channels(vec![
                Channel::Mix(vec![p0, p1]),
                Channel::Unrecorded,
            ]))
            .session_id(SessionIds::Channels(vec![
                SessionChannel::Mix(vec![SessionId::new("L", "R"), SessionId::none()]),
                SessionChannel::One(SessionId::none()),
            ]))
            .application("Example Meet")
            .set_member("ext_c", "ext_c_flag", json!(true))
            .expect("member"),
    );
    let d1 = v.add_dialog(
        Dialog::incomplete(Disposition::NoAnswer)
            .parties(Parties::Channels(vec![Channel::One(p2), Channel::One(p0)]))
            .duration(Duration::try_from_secs_f64(2.0).expect("duration")),
    );
    v.add_dialog(Dialog::empty());
    v.add_dialog(Dialog::new(DialogType::Recording));
    v.add_dialog(
        Dialog::extension("ext_d", "ext-d-whiteboard")
            .expect("an extension's type")
            .start(s()),
    );
    v.add_session(
        Session::new()
            .start(s())
            .duration(Duration::try_from_secs(60).expect("duration"))
            .parties(vec![p0, p1, p2])
            .originator(p1)
            .session_id(SessionId::new("L", "R"))
            .sessions(vec![
                SessionReference::new(s1, SessionRelation::Child)
                    .description("The target is consulted"),
                SessionReference::extension("ext_d", "ext-d-replay", s2)
                    .expect("an extension's relation")
                    .set_member("ext_d", "ext_d_reason", json!("audit"))
                    .expect("member"),
            ])
            .dialog(vec![d0, d1]),
    );
    v.add_session(Session::new().parties(vec![p1, p2]));
    v.add_session(Session::new());
    let roles = Transfer::new(s0, p1, p0);
    v.add_event(Event::consultation_start(t(), roles, p2, s1));
    v.add_event(Event::consultative_transfer(t(), roles, p2, s1, s2));
    v.add_event(Event::channel_contributors(t(), d0, 1, vec![p1, p2]));
    v.add_event(
        Event::extension(
            "ext_d",
            "ext-d-tool-call",
            t(),
            vec![s0, s1],
            Some(p2),
            Some(d0),
        )
        .expect("an extension's type")
        .set_member("ext_d", "ext_d_tool", json!("lookup"))
        .expect("member"),
    );
    let a0 = v.add_analysis(
        Analysis::new(
            "transcript",
            "Example",
            Content::External {
                url: "https://example.com/t.json".into(),
                hashes: two(),
            },
        )
        .dialog(d0)
        .mediatype("application/json")
        .filename("t.json"),
    );
    v.add_analysis(
        Analysis::new("summary", "Example", Content::Absent)
            .sessions(vec![s0])
            .analyses(vec![a0]),
    );
    v.add_attachment(Attachment::new(s(), p2, d0, Content::Absent).filename("x.pdf"));
    v.add_attachment(Attachment::of_sessions(
        s(),
        p2,
        vec![s0, s1],
        Content::Absent,
    ));
    v
}

#[test]
fn a_model_is_written_byte_for_byte_in_the_drafts_order() {
    for (name, v, golden) in [("A", golden_a(), GOLDEN_A), ("B", golden_b(), GOLDEN_B)] {
        assert_eq!(text_of(&v), golden, "golden {name}");
    }
}

#[test]
fn every_golden_output_reads_back_as_an_unsigned_vcon() {
    let supported: BTreeSet<String> = ["ext_c".to_owned()].into();
    for v in [golden_a(), golden_b()] {
        let bytes = v.to_json().expect("written");
        let i = inspect(&bytes, None, &LIMITS, &supported).expect("inspect accepts it");
        assert_eq!(
            (i.form, i.gzip, i.uuid),
            (Form::Unsigned, false, id()),
            "inspect reads the golden output as an unsigned vCon"
        );
    }
}

/// What 0.4.0 defined and core-05 removed or renamed (Appendix A.1), and
/// the two names from before 0.4.0 that inspect still reads.
const REMOVED_AT_THE_TOP: [&str; 5] = ["redacted", "amended", "group", "must_support", "appended"];
const REMOVED_FROM_A_DIALOG: [&str; 9] = [
    "originator",
    "recordings",
    "recording_set",
    "party_history",
    "transferor",
    "transferee",
    "transfer_target",
    "original",
    "target_dialog",
];

#[test]
fn no_output_holds_a_member_core_05_removed() {
    for v in [base(), golden_a(), golden_b()] {
        let out = json_of(&v);
        for name in REMOVED_AT_THE_TOP {
            assert!(out.get(name).is_none(), "{name} is not a member of 0.5.0");
        }
        for (i, dialog) in out["dialog"].as_array().expect("dialog").iter().enumerate() {
            for name in REMOVED_FROM_A_DIALOG.iter().chain(&["consultation"]) {
                assert!(
                    dialog.get(*name).is_none(),
                    "dialog {i} holds {name}, which core-05 removed from the Dialog Object"
                );
            }
            let kind = dialog.get("type").and_then(Value::as_str);
            assert!(
                !matches!(kind, Some("recording-set" | "transfer")),
                "dialog {i} has a type core-05 removed"
            );
        }
    }
}

/// `depth` arrays, one inside the other.
fn nested(depth: usize) -> Value {
    (0..depth).fold(json!(0), |inner, _| Value::Array(vec![inner]))
}

#[test]
fn an_extension_member_may_bring_the_output_to_the_depth_limit_and_no_further() {
    // The vCon object itself is one level, so a top-level member's value
    // may have MAX_JSON_DEPTH - 1.
    let mut fits = base();
    fits.set_member("example", "deep", nested(MAX_JSON_DEPTH - 1))
        .expect("member");
    let bytes = fits.to_json().expect("at the limit");
    assert_eq!(
        found(&bytes),
        Ok((Form::Unsigned, false, id())),
        "inspect accepts output at the depth limit"
    );

    let mut over = base();
    over.set_member("example", "deep", nested(MAX_JSON_DEPTH))
        .expect("member");
    assert_eq!(
        over.to_json(),
        Err(WriteError::TooDeep),
        "one level more is refused"
    );
}

#[test]
fn a_json_body_counts_toward_the_depth_limit() {
    // vCon, the dialog array and the dialog object are three levels.
    let at = |depth| {
        let mut v = in_a_session();
        v.add_dialog(
            Dialog::text(Content::Inline(Body::Json(nested(depth)))).mediatype("application/json"),
        );
        v
    };
    let bytes = at(MAX_JSON_DEPTH - 3).to_json().expect("at the limit");
    assert_eq!(
        found(&bytes),
        Ok((Form::Unsigned, false, id())),
        "inspect accepts a body at the depth limit"
    );
    assert_eq!(
        at(MAX_JSON_DEPTH - 2).to_json(),
        Err(WriteError::TooDeep),
        "one level more in a body is refused"
    );
}

#[test]
fn the_same_model_is_written_as_the_same_bytes() {
    for v in [golden_a(), golden_b()] {
        assert_eq!(
            v.to_json(),
            v.clone().to_json(),
            "the same model gives the same JSON"
        );
        assert_eq!(
            v.to_gzip(),
            v.clone().to_gzip(),
            "the same model gives the same gzip"
        );
    }
}

// --- gzip ---

#[test]
fn the_gzip_form_inflates_to_the_unsigned_form_and_reads_back_as_gzip() {
    let v = golden_a();
    let gz = v.to_gzip().expect("gzip");
    assert_eq!(
        gunzip(&gz),
        v.to_json().expect("json"),
        "the gzip form inflates to the unsigned form"
    );
    assert_eq!(
        found(&gz),
        Ok((Form::Unsigned, true, id())),
        "inspect reads the gzip form as gzip with the same uuid"
    );
}

#[test]
fn the_gzip_header_records_no_time() {
    let gz = base().to_gzip().expect("gzip");
    assert_eq!(&gz[..4], &[0x1f, 0x8b, 8, 0], "magic, deflate, no flags");
    assert_eq!(&gz[4..8], &[0, 0, 0, 0], "MTIME is zero");
}

// --- WRT-21: sessions (core-05 4.1.10, 4.2) ---

#[test]
fn a_vcon_with_a_dialog_or_an_event_and_no_session_is_refused() {
    let mut dialog = base();
    dialog.add_dialog(Dialog::recording(external("https://example.com/a.mp3")));
    let mut empty_dialog = base();
    empty_dialog.add_dialog(Dialog::empty());
    let mut event = base();
    event.add_party(Party::new());
    event.add_event(Event::party(PartyEvent::Join, date(CREATED), vec![S0], P0));
    for (case, mut v) in [
        ("a dialog", dialog),
        ("the empty Dialog Object", empty_dialog),
        ("an event", event),
    ] {
        assert_eq!(
            v.to_json(),
            Err(WriteError::NoSession),
            "{case} and no session"
        );
        v.add_session(Session::new());
        assert!(
            written(&v).is_ok(),
            "{case} is written once the vCon has a session"
        );
    }
}

#[test]
fn sessions_and_events_are_written_only_when_they_hold_an_entry() {
    let out = json_of(&base());
    assert!(
        out.get("sessions").is_none() && out.get("events").is_none(),
        "a vCon with no session and no event has neither array"
    );
    let with = json_of(&in_a_session());
    assert_eq!(with["sessions"], json!([{}]), "an empty Session Object");
    assert!(with.get("events").is_none(), "still no events");
}

#[test]
fn a_session_is_written_with_each_member_it_was_given() {
    let mut v = with_two_parties_and_a_recording();
    let whole = v.add_session(
        Session::new()
            .start(date("2022-06-21T17:53:26Z"))
            .duration(Duration::try_from_secs_f64(4.72).expect("duration"))
            .parties(vec![P1, P0])
            .originator(P0)
            .session_id(SessionId::none())
            .sessions(vec![
                SessionReference::new(S0, SessionRelation::Peer),
                SessionReference::new(S0, SessionRelation::Precursor),
                SessionReference::new(S0, SessionRelation::Breakout),
            ])
            .dialog(vec![D0])
            .set_member("example", "example_room", json!("blue"))
            .expect("member"),
    );
    assert_eq!(whole, SessionIndex::new(1), "the second session");
    let out = json_of(&v);
    assert_eq!(
        out["sessions"][1],
        json!({
            "start": "2022-06-21T17:53:26Z", "duration": 4.72, "parties": [1, 0],
            "originator": 0, "session_id": {},
            "sessions": [{"session": 0, "type": "peer"}, {"session": 0, "type": "precursor"},
                         {"session": 0, "type": "breakout"}],
            "dialog": [0], "example_room": "blue"
        }),
        "each member of the Session Object"
    );
    assert_eq!(
        out["extensions"],
        json!(["example"]),
        "the member's extension"
    );
}

#[test]
fn a_session_is_replaced_in_its_place() {
    let mut v = with_two_parties_and_a_recording();
    v.replace_session(S0, Session::new().parties(vec![P1]))
        .expect("session 0 exists");
    assert_eq!(
        json_of(&v)["sessions"],
        json!([{"parties": [1]}]),
        "the replaced session is written in its place"
    );
    assert_eq!(
        v.replace_session(SessionIndex::new(1), Session::new()),
        Err(WriteError::UnknownIndex {
            path: "/sessions/1".into()
        }),
        "there is no session 1"
    );
}

#[test]
fn every_session_relation_is_spelled_as_the_draft_spells_it() {
    for (relation, text) in [
        (SessionRelation::Child, "child"),
        (SessionRelation::Peer, "peer"),
        (SessionRelation::Precursor, "precursor"),
        (SessionRelation::Breakout, "breakout"),
    ] {
        assert_eq!(relation.as_str(), text, "the relation as written");
        assert_eq!(
            SessionRelation::from_token(text),
            Some(relation),
            "{text} read back"
        );
        assert_eq!(
            SessionReference::extension("example", text, S0),
            Err(WriteError::CoreValue(text.to_owned())),
            "{text} is the draft's own relation, not an extension's"
        );
    }
    assert_eq!(
        SessionRelation::from_token("sibling"),
        None,
        "not a relation of the draft"
    );
}

// --- WRT-5: indices ---

type Build = fn(&mut Vcon);

fn summary() -> Analysis {
    Analysis::new("summary", "Example", external("https://example.com/s.json"))
}

const NINE: usize = 9;

/// One case per member that holds an index: each sets index 9, which
/// refers to nothing, and names the path the refusal must give. Each is
/// added to a vCon with two parties, one dialog and one session.
const OUT_OF_RANGE: &[(&str, Build)] = &[
    ("/dialog/1/parties", |v| {
        v.add_dialog(
            Dialog::recording(external("https://example.com/b.mp3"))
                .parties(Parties::One(PartyIndex::new(NINE))),
        );
    }),
    ("/dialog/1/parties/1", |v| {
        v.add_dialog(
            Dialog::recording(external("https://example.com/b.mp3")).parties(Parties::Channels(
                vec![Channel::One(P0), Channel::One(PartyIndex::new(NINE))],
            )),
        );
    }),
    ("/dialog/1/parties/0/1", |v| {
        v.add_dialog(
            Dialog::recording(external("https://example.com/b.mp3")).parties(Parties::Channels(
                vec![Channel::Mix(vec![P1, PartyIndex::new(NINE)])],
            )),
        );
    }),
    ("/sessions/1/parties/1", |v| {
        v.add_session(Session::new().parties(vec![P0, PartyIndex::new(NINE)]));
    }),
    ("/sessions/1/originator", |v| {
        v.add_session(Session::new().originator(PartyIndex::new(NINE)));
    }),
    ("/sessions/1/dialog/1", |v| {
        v.add_session(Session::new().dialog(vec![D0, DialogIndex::new(NINE)]));
    }),
    ("/sessions/1/sessions/1/session", |v| {
        v.add_session(Session::new().sessions(vec![
            SessionReference::new(S0, SessionRelation::Peer),
            SessionReference::new(SessionIndex::new(NINE), SessionRelation::Child),
        ]));
    }),
    ("/events/0/sessions", |v| {
        v.add_event(Event::party(
            PartyEvent::Join,
            date(CREATED),
            vec![SessionIndex::new(NINE)],
            P0,
        ));
    }),
    ("/events/0/sessions/1", |v| {
        v.add_event(Event::keyup(
            date(CREATED),
            vec![S0, SessionIndex::new(NINE)],
            P0,
            "5",
        ));
    }),
    ("/events/0/party", |v| {
        v.add_event(Event::party(
            PartyEvent::Drop,
            date(CREATED),
            vec![S0],
            PartyIndex::new(NINE),
        ));
    }),
    ("/events/0/dialog", |v| {
        v.add_event(Event::channel_contributors(
            date(CREATED),
            DialogIndex::new(NINE),
            0,
            vec![P0],
        ));
    }),
    ("/events/0/contributors", |v| {
        v.add_event(Event::channel_contributors(
            date(CREATED),
            D0,
            0,
            vec![PartyIndex::new(NINE)],
        ));
    }),
    ("/events/0/contributors/1", |v| {
        v.add_event(Event::channel_contributors(
            date(CREATED),
            D0,
            0,
            vec![P0, PartyIndex::new(NINE)],
        ));
    }),
    ("/events/0/sessions", |v| {
        let roles = Transfer::new(SessionIndex::new(NINE), P1, P0);
        v.add_event(Event::transfer_abandoned(date(CREATED), roles, None, None));
    }),
    ("/events/0/party", |v| {
        let roles = Transfer::new(S0, PartyIndex::new(NINE), P0);
        v.add_event(Event::transfer_abandoned(date(CREATED), roles, None, None));
    }),
    ("/events/0/transferee", |v| {
        let roles = Transfer::new(S0, P1, PartyIndex::new(NINE));
        v.add_event(Event::transfer_abandoned(date(CREATED), roles, None, None));
    }),
    ("/events/0/transfer_target", |v| {
        let roles = Transfer::new(S0, P1, P0);
        v.add_event(Event::blind_transfer(
            date(CREATED),
            roles,
            PartyIndex::new(NINE),
            S0,
        ));
    }),
    ("/events/0/consultation", |v| {
        let roles = Transfer::new(S0, P1, P0);
        v.add_event(Event::consultation_start(
            date(CREATED),
            roles,
            P0,
            SessionIndex::new(NINE),
        ));
    }),
    ("/events/0/target_session", |v| {
        let roles = Transfer::new(S0, P1, P0);
        v.add_event(Event::blind_transfer(
            date(CREATED),
            roles,
            P0,
            SessionIndex::new(NINE),
        ));
    }),
    ("/attachments/0/party", |v| {
        v.add_attachment(Attachment::new(
            date(CREATED),
            PartyIndex::new(NINE),
            D0,
            external("https://example.com/x.pdf"),
        ));
    }),
    ("/attachments/0/dialog", |v| {
        v.add_attachment(Attachment::new(
            date(CREATED),
            P0,
            DialogIndex::new(NINE),
            external("https://example.com/x.pdf"),
        ));
    }),
    ("/attachments/0/session", |v| {
        v.add_attachment(Attachment::of_sessions(
            date(CREATED),
            P0,
            vec![SessionIndex::new(NINE)],
            external("https://example.com/x.pdf"),
        ));
    }),
    ("/attachments/0/session/1", |v| {
        v.add_attachment(Attachment::of_sessions(
            date(CREATED),
            P0,
            vec![S0, SessionIndex::new(NINE)],
            external("https://example.com/x.pdf"),
        ));
    }),
    ("/analysis/0/dialog", |v| {
        v.add_analysis(summary().dialog(DialogIndex::new(NINE)));
    }),
    ("/analysis/0/dialog/1", |v| {
        v.add_analysis(summary().dialogs(vec![D0, DialogIndex::new(NINE)]));
    }),
    ("/analysis/0/sessions", |v| {
        v.add_analysis(summary().sessions(vec![SessionIndex::new(NINE)]));
    }),
    ("/analysis/0/sessions/1", |v| {
        v.add_analysis(summary().sessions(vec![S0, SessionIndex::new(NINE)]));
    }),
    ("/analysis/0/attachment", |v| {
        v.add_analysis(summary().attachment(AttachmentIndex::new(NINE)));
    }),
    ("/analysis/0/attachment/0", |v| {
        v.add_analysis(summary().attachments(vec![AttachmentIndex::new(NINE)]));
    }),
    ("/analysis/0/analysis", |v| {
        v.add_analysis(summary().analyses(vec![AnalysisIndex::new(NINE)]));
    }),
    ("/analysis/1/analysis/1", |v| {
        let first = v.add_analysis(summary());
        v.add_analysis(summary().analyses(vec![first, AnalysisIndex::new(NINE)]));
    }),
];

#[test]
fn an_index_that_refers_to_nothing_is_refused_with_its_path() {
    for (path, build) in OUT_OF_RANGE {
        let mut v = with_two_parties_and_a_recording();
        build(&mut v);
        assert_eq!(
            v.to_json(),
            Err(WriteError::UnknownIndex {
                path: (*path).to_owned()
            }),
            "{path}"
        );
    }
}

/// The first index past the end is refused too, not only one far past it.
#[test]
fn an_index_equal_to_the_number_of_entries_is_refused() {
    let unknown = |path: &str| {
        Err(WriteError::UnknownIndex {
            path: path.to_owned(),
        })
    };
    // Two parties: index 2 is one past the last.
    let mut party = with_two_parties_and_a_recording();
    party.add_dialog(
        Dialog::recording(external("https://example.com/b.mp3"))
            .parties(Parties::One(PartyIndex::new(2))),
    );
    assert_eq!(
        party.to_json(),
        unknown("/dialog/1/parties"),
        "party 2 of two does not exist"
    );
    // One dialog: index 1 is one past the last.
    let mut dialog = with_two_parties_and_a_recording();
    dialog.add_session(Session::new().dialog(vec![DialogIndex::new(1)]));
    assert_eq!(
        dialog.to_json(),
        unknown("/sessions/1/dialog/0"),
        "dialog 1 of one does not exist"
    );
    // One session: index 1 is one past the last.
    let mut session = with_two_parties_and_a_recording();
    session.add_analysis(summary().sessions(vec![SessionIndex::new(1)]));
    assert_eq!(
        session.to_json(),
        unknown("/analysis/0/sessions"),
        "session 1 of one does not exist"
    );
    // No attachments: index 0 is one past the last.
    let mut attachment = with_two_parties_and_a_recording();
    attachment.add_analysis(summary().attachment(AttachmentIndex::new(0)));
    assert_eq!(
        attachment.to_json(),
        unknown("/analysis/0/attachment"),
        "attachment 0 of none does not exist"
    );
}

#[test]
fn a_null_channel_stands_for_a_channel_with_no_party_recorded() {
    let mut v = with_two_parties_and_a_recording();
    v.add_dialog(
        Dialog::recording(external("https://example.com/b.mp3")).parties(Parties::Channels(vec![
            Channel::One(P0),
            Channel::Unrecorded,
            Channel::Mix(vec![P0, P1]),
        ])),
    );
    assert_eq!(
        json_of(&v)["dialog"][1]["parties"],
        json!([0, null, [0, 1]]),
        "a null stands for the unrecorded channel"
    );
}

#[test]
fn one_index_is_written_as_a_number_and_several_as_an_array() {
    let mut v = with_two_parties_and_a_recording();
    let s1 = v.add_session(Session::new());
    let a0 = v.add_attachment(
        Attachment::new(date(CREATED), P1, D0, external("https://example.com/x.pdf"))
            .sessions(vec![S0]),
    );
    v.add_attachment(Attachment::of_sessions(
        date(CREATED),
        P0,
        vec![S0, s1],
        external("https://example.com/y.pdf"),
    ));
    let first = v.add_analysis(
        summary()
            .dialog(D0)
            .sessions(vec![s1])
            .attachment(a0)
            .analyses(vec![AnalysisIndex::new(1)]),
    );
    v.add_analysis(
        summary()
            .dialogs(vec![D0])
            .sessions(vec![S0, s1])
            .attachments(vec![a0])
            .analyses(vec![first, AnalysisIndex::new(2)]),
    );
    v.add_analysis(summary());
    let out = json_of(&v);
    assert_eq!(
        out["attachments"][0],
        json!({"start": CREATED, "party": 1, "dialog": 0, "session": 0,
               "url": "https://example.com/x.pdf", "content_hash": "sha512-AQID"}),
        "an attachment of a dialog and of one session"
    );
    assert_eq!(
        out["attachments"][1]["session"],
        json!([0, 1]),
        "several sessions are written as an array"
    );
    let one = &out["analysis"][0];
    assert_eq!(
        (
            &one["dialog"],
            &one["sessions"],
            &one["attachment"],
            &one["analysis"]
        ),
        (&json!(0), &json!(1), &json!(0), &json!(1)),
        "one index each, written as numbers"
    );
    let many = &out["analysis"][1];
    assert_eq!(
        (
            &many["dialog"],
            &many["sessions"],
            &many["attachment"],
            &many["analysis"]
        ),
        (&json!([0]), &json!([0, 1]), &json!([0]), &json!([0, 2])),
        "arrays written as arrays"
    );
}

// --- WRT-22: events (core-05 4.3, Tables 2 to 4) ---

const S1: SessionIndex = SessionIndex::new(1);
const P2: PartyIndex = PartyIndex::new(2);
const T: &str = "2022-06-21T17:53:27Z";

/// Three parties, a two-channel recording and three sessions: the call,
/// the consultation and the target call of a transfer.
fn a_transfer() -> Vcon {
    let mut v = base();
    for name in ["Alice", "Bob", "Carol"] {
        v.add_party(Party::new().name(name));
    }
    v.add_dialog(
        Dialog::recording(external("https://example.com/a.mp3")).parties(Parties::Channels(vec![
            Channel::One(P0),
            Channel::Mix(vec![P1, P2]),
        ])),
    );
    v.add_session(Session::new().parties(vec![P0, P1]).dialog(vec![D0]));
    v.add_session(Session::new().parties(vec![P1, P2]));
    v.add_session(Session::new().parties(vec![P0, P2]));
    v
}

fn event_written(event: Event) -> Result<Value, WriteError> {
    let mut v = a_transfer();
    v.add_event(event);
    written(&v).map(|out| out["events"][0].clone())
}

const PARTY_EVENTS: [(PartyEvent, EventType, &str); 6] = [
    (PartyEvent::Join, EventType::Join, "join"),
    (PartyEvent::Drop, EventType::Drop, "drop"),
    (PartyEvent::Hold, EventType::Hold, "hold"),
    (PartyEvent::Unhold, EventType::Unhold, "unhold"),
    (PartyEvent::Mute, EventType::Mute, "mute"),
    (PartyEvent::Unmute, EventType::Unmute, "unmute"),
];

/// Table 2, the party event types: type, time, sessions and party, and
/// nothing else.
#[test]
fn a_party_event_holds_what_table_2_requires_and_nothing_else() {
    for (kind, event_type, text) in PARTY_EVENTS {
        let event = Event::party(kind, date(T), vec![S0], P1);
        assert_eq!(event.kind(), Some(event_type), "{text}");
        assert_eq!(
            (kind.as_str(), event_type.as_str(), EventType::from(kind)),
            (text, text, event_type),
            "{text} is spelled the same as a party event and as an event type"
        );
        assert_eq!(
            event_written(event),
            Ok(json!({"type": text, "time": T, "sessions": 0, "party": 1})),
            "{text}"
        );
    }
    assert_eq!(
        event_written(Event::party(PartyEvent::Hold, date(T), vec![S0, S1], P1)),
        Ok(json!({"type": "hold", "time": T, "sessions": [0, 1], "party": 1})),
        "an event in several sessions names them in an array"
    );
}

/// Table 2, the key event types: the members of a party event and button.
#[test]
fn a_key_event_holds_what_table_2_requires_and_nothing_else() {
    assert_eq!(
        event_written(Event::keydown(date(T), vec![S0], P0, "5")),
        Ok(json!({"type": "keydown", "time": T, "sessions": 0, "party": 0, "button": "5"})),
        "keydown"
    );
    assert_eq!(
        event_written(Event::keyup(date(T), vec![S0], P0, "#")),
        Ok(json!({"type": "keyup", "time": T, "sessions": 0, "party": 0, "button": "#"})),
        "keyup"
    );
}

/// Table 3: each transfer event type with the members it requires, the
/// optional ones of transfer-abandoned, and nothing the table marks X.
#[test]
fn a_transfer_event_holds_what_table_3_requires_and_nothing_else() {
    let roles = Transfer::new(S0, P1, P0);
    let s2 = SessionIndex::new(2);
    let common = json!({"time": T, "sessions": 0, "party": 1, "transferee": 0});
    let with = |members: Value| {
        let mut all = common.clone();
        for (name, value) in members.as_object().expect("an object") {
            all[name] = value.clone();
        }
        Ok(all)
    };
    assert_eq!(
        event_written(Event::consultation_start(date(T), roles, P2, S1)),
        with(json!({"type": "consultation-start", "transfer_target": 2, "consultation": 1})),
        "consultation-start: no target_session"
    );
    assert_eq!(
        event_written(Event::blind_transfer(date(T), roles, P2, s2)),
        with(json!({"type": "blind-transfer", "transfer_target": 2, "target_session": 2})),
        "blind-transfer: no consultation"
    );
    assert_eq!(
        event_written(Event::consultative_transfer(date(T), roles, P2, S1, s2)),
        with(
            json!({"type": "consultative-transfer", "transfer_target": 2,
                    "consultation": 1, "target_session": 2})
        ),
        "consultative-transfer: both sessions"
    );
    assert_eq!(
        event_written(Event::transfer_abandoned(date(T), roles, None, None)),
        with(json!({"type": "transfer-abandoned"})),
        "transfer-abandoned before a target was identified"
    );
    assert_eq!(
        event_written(Event::transfer_abandoned(
            date(T),
            roles,
            Some(P2),
            Some(S1)
        )),
        with(json!({"type": "transfer-abandoned", "transfer_target": 2, "consultation": 1})),
        "transfer-abandoned after the consultation: no target_session"
    );
}

/// Table 4: dialog and channel, the optional contributors, and neither
/// sessions nor party.
#[test]
fn a_channel_contributors_event_holds_what_table_4_requires_and_nothing_else() {
    assert_eq!(
        event_written(Event::channel_contributors(date(T), D0, 1, vec![P1])),
        Ok(
            json!({"type": "channel-contributors", "time": T, "dialog": 0,
                  "channel": 1, "contributors": 1})
        ),
        "one contributor is written as a number"
    );
    assert_eq!(
        event_written(Event::channel_contributors(date(T), D0, 1, vec![P1, P2])),
        Ok(
            json!({"type": "channel-contributors", "time": T, "dialog": 0,
                  "channel": 1, "contributors": [1, 2]})
        ),
        "several contributors are written as an array"
    );
    assert_eq!(
        event_written(Event::channel_contributors(date(T), D0, 0, Vec::new())),
        Ok(json!({"type": "channel-contributors", "time": T, "dialog": 0, "channel": 0})),
        "no contributor: the member is absent"
    );
}

/// Tables 2 and 3 mark sessions M: an event of those types that names no
/// session is refused.
#[test]
fn a_party_or_key_event_in_no_session_is_refused() {
    for (case, event) in [
        (
            "join",
            Event::party(PartyEvent::Join, date(T), Vec::new(), P0),
        ),
        ("keydown", Event::keydown(date(T), Vec::new(), P0, "5")),
        ("keyup", Event::keyup(date(T), Vec::new(), P0, "5")),
    ] {
        assert_eq!(
            event_written(event),
            Err(WriteError::MissingParameter {
                path: "/events/0".into(),
                name: "sessions"
            }),
            "{case}"
        );
    }
}

const EVENT: &[&str] = &[
    "type",
    "time",
    "sessions",
    "party",
    "dialog",
    "channel",
    "contributors",
    "button",
    "transferee",
    "transfer_target",
    "consultation",
    "target_session",
];

/// What Tables 2 to 4 mark X or SN for a type cannot be added as an
/// extension's member either: every core member name is refused.
#[test]
fn no_core_member_of_an_event_is_set_as_an_extensions_member() {
    let roles = Transfer::new(S0, P1, P0);
    let events = [
        Event::party(PartyEvent::Join, date(T), vec![S0], P0),
        Event::keydown(date(T), vec![S0], P0, "5"),
        Event::blind_transfer(date(T), roles, P2, S1),
        Event::channel_contributors(date(T), D0, 0, Vec::new()),
    ];
    for event in events {
        for name in EVENT.iter().chain(&RESERVED) {
            assert_eq!(
                event.clone().set_member("example", name, json!(0)).err(),
                Some(refused(name)),
                "{name} on {:?}",
                event.kind()
            );
        }
    }
}

#[test]
fn a_channel_contributors_event_names_a_recording_and_one_of_its_channels() {
    let mut v = a_transfer();
    let text = v.add_dialog(
        Dialog::text(Content::Inline(Body::Text("Hi".into())))
            .mediatype("text/plain")
            .parties(Parties::One(P0)),
    );
    let failed = v.add_dialog(Dialog::incomplete(Disposition::Busy));
    let empty = v.add_dialog(Dialog::empty());
    let other = v.add_dialog(Dialog::extension("example", "example-whiteboard").expect("a type"));
    let unknown = v.add_dialog(Dialog::recording(external("https://example.com/b.mp3")));
    let mono = v.add_dialog(
        Dialog::recording(external("https://example.com/c.mp3")).parties(Parties::One(P0)),
    );
    for (case, dialog) in [
        ("text", text),
        ("incomplete", failed),
        ("the empty Dialog Object", empty),
        ("an extension's type", other),
    ] {
        let mut v = v.clone();
        v.add_event(Event::channel_contributors(date(T), dialog, 0, vec![P0]));
        assert_eq!(
            v.to_json(),
            Err(WriteError::NotARecording {
                path: "/events/0/dialog".into()
            }),
            "{case} is not a recording"
        );
    }
    let bad_channel = Err(WriteError::BadChannel {
        path: "/events/0/channel".into(),
    });
    for (case, dialog, channel, expected) in [
        ("the last of two channels", D0, 1, Ok(())),
        ("one past two channels", D0, 2, bad_channel.clone()),
        ("the one channel of a single index", mono, 0, Ok(())),
        ("one past a single index", mono, 1, bad_channel),
        ("any channel when parties is absent", unknown, 7, Ok(())),
    ] {
        let mut v = v.clone();
        v.add_event(Event::channel_contributors(
            date(T),
            dialog,
            channel,
            vec![P0],
        ));
        assert_eq!(v.to_json().map(|_| ()), expected, "{case}");
    }
}

#[test]
fn an_extensions_event_is_written_with_its_type_and_lists_the_extension() {
    let mut v = a_transfer();
    v.add_event(
        Event::extension("example", "tool-call", date(T), Vec::new(), None, None)
            .expect("an extension's type")
            .set_member("example", "tool_name", json!("close_account_by_id"))
            .expect("member"),
    );
    v.add_event(
        Event::extension("other", "page", date(T), vec![S0], Some(P1), Some(D0))
            .expect("an extension's type"),
    );
    let out = json_of(&v);
    assert_eq!(
        out["events"],
        json!([
            {"type": "tool-call", "time": T, "tool_name": "close_account_by_id"},
            {"type": "page", "time": T, "sessions": 0, "party": 1, "dialog": 0}
        ]),
        "Tables 2 to 4 say nothing of an extension's type"
    );
    assert_eq!(
        out["extensions"],
        json!(["example", "other"]),
        "each extension whose event type is used"
    );
}

#[test]
fn an_extension_does_not_define_an_event_type_of_the_draft_again() {
    for text in [
        "join",
        "drop",
        "hold",
        "unhold",
        "mute",
        "unmute",
        "keydown",
        "keyup",
        "consultation-start",
        "blind-transfer",
        "consultative-transfer",
        "transfer-abandoned",
        "channel-contributors",
        "",
    ] {
        assert_eq!(
            Event::extension("example", text, date(T), vec![S0], None, None),
            Err(WriteError::CoreValue(text.to_owned())),
            "{text:?}"
        );
        if !text.is_empty() {
            let kind = EventType::from_token(text).expect("the draft's token");
            assert_eq!(
                kind.as_str(),
                text,
                "{text} is spelled as the draft spells it"
            );
        }
    }
    assert_eq!(
        Event::extension("", "tool-call", date(T), vec![S0], None, None),
        Err(WriteError::NoExtensionName),
        "a type with no extension to list"
    );
}

/// core-05 4.1.12: events may be in any order; time gives their sequence.
#[test]
fn events_are_written_in_the_order_they_were_added_and_removal_closes_the_gap() {
    let mut v = a_transfer();
    let later = v.add_event(Event::party(
        PartyEvent::Drop,
        date("2022-06-21T17:54:00Z"),
        vec![S0],
        P0,
    ));
    let earlier = v.add_event(Event::party(PartyEvent::Join, date(T), vec![S0], P0));
    assert_eq!(
        (later, earlier),
        (EventIndex::new(0), EventIndex::new(1)),
        "indices in the order added"
    );
    let types = |v: &Vcon| -> Vec<String> {
        json_of(v)["events"]
            .as_array()
            .map(|events| {
                events
                    .iter()
                    .map(|e| e["type"].as_str().unwrap_or("").to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    assert_eq!(
        types(&v),
        ["drop", "join"],
        "not sorted by time: the order given"
    );
    v.replace_event(later, Event::party(PartyEvent::Mute, date(T), vec![S0], P0))
        .expect("event 0 exists");
    assert_eq!(types(&v), ["mute", "join"], "replaced in its place");
    v.remove_event(later).expect("event 0 exists");
    assert_eq!(types(&v), ["join"], "the later event moved down");
    v.remove_event(EventIndex::new(0)).expect("event 0 exists");
    assert!(
        json_of(&v).get("events").is_none(),
        "no event left, so no events member"
    );
    assert_eq!(
        v.remove_event(EventIndex::new(0)),
        Err(WriteError::UnknownIndex {
            path: "/events/0".into()
        }),
        "there is no event left to remove"
    );
    assert_eq!(
        v.replace_event(
            EventIndex::new(0),
            Event::party(PartyEvent::Join, date(T), vec![S0], P0)
        ),
        Err(WriteError::UnknownIndex {
            path: "/events/0".into()
        }),
        "or to replace"
    );
}

// --- WRT-6: Table 5 ---

const ALL_TYPES: [DialogType; 3] = [
    DialogType::Recording,
    DialogType::Text,
    DialogType::Incomplete,
];

/// A dialog of `kind` that holds what Table 5 marks M for it and its
/// content, and nothing else.
fn minimal(kind: DialogType) -> Dialog {
    match kind {
        DialogType::Recording => Dialog::recording(external("https://example.com/b.mp3")),
        DialogType::Text => {
            Dialog::text(Content::Inline(Body::Text("Hi".into()))).mediatype("text/plain")
        }
        DialogType::Incomplete => Dialog::incomplete(Disposition::Failed),
        _ => unreachable!("every type is listed"),
    }
}

type Set = fn(Dialog) -> Dialog;

/// Each member Table 5 marks X for some type, or SN, which this writer
/// does not write either; the setter that adds it; and the types it is
/// refused for. `encoding` is written with `body` and has no setter.
const FORBIDDEN: &[(&str, Set, &[DialogType])] = &[
    (
        "mediatype",
        |d| d.mediatype("text/plain"),
        &[DialogType::Incomplete],
    ),
    (
        "filename",
        |d| d.filename("a.txt"),
        &[DialogType::Incomplete],
    ),
    (
        "body",
        |d| d.content(Content::Inline(Body::Text("Hi".into()))),
        &[DialogType::Incomplete],
    ),
    (
        "url",
        |d| d.content(external("https://example.com/b.mp3")),
        &[DialogType::Incomplete],
    ),
    (
        "content_hash",
        |d| d.content(Content::HashOnly(vec![sha512(&[1])])),
        &[DialogType::Incomplete],
    ),
    (
        "disposition",
        |d| d.disposition(Disposition::Busy),
        &[DialogType::Recording, DialogType::Text],
    ),
    (
        "message_id",
        |d| d.message_id("<m@example.com>"),
        &[DialogType::Incomplete],
    ),
];

/// The members Table 5 allows in every type, each with its setter.
const ALLOWED_EVERYWHERE: &[(&str, Set)] = &[
    ("start", |d| d.start(date(CREATED))),
    ("duration", |d| {
        d.duration(Duration::try_from_secs(60).expect("duration"))
    }),
    ("parties", |d| d.parties(Parties::One(P0))),
    ("session_id", |d| {
        d.session_id(SessionIds::One(SessionId::none()))
    }),
    ("application", |d| d.application("Example Meet")),
];

/// In a redacted vCon, so that content the setters replace (a text body by
/// a hash only) is allowed wherever Table 5 allows content at all.
fn redacted_with_a_recording() -> Vcon {
    let mut v = with_two_parties_and_a_recording();
    v.set_redacted_from_without_prior(pii());
    v
}

#[test]
fn every_member_table_5_marks_x_or_sn_is_refused_for_that_type() {
    for (name, set, types) in FORBIDDEN {
        for kind in types.iter() {
            let mut v = redacted_with_a_recording();
            v.add_dialog(set(minimal(*kind)));
            assert_eq!(
                v.to_json(),
                Err(WriteError::ForbiddenParameter {
                    path: "/dialog/1".into(),
                    name
                }),
                "{name} on {kind:?}"
            );
        }
    }
}

#[test]
fn every_member_table_5_allows_is_written_for_that_type() {
    let written_with = |name: &str, kind: DialogType, set: Set| {
        let mut v = redacted_with_a_recording();
        // An inline body on a recording needs its mediatype (4.5.5).
        let dialog = match kind {
            DialogType::Recording => minimal(kind).mediatype("audio/x-wav"),
            _ => minimal(kind),
        };
        v.add_dialog(set(dialog));
        let out = written(&v).unwrap_or_else(|e| panic!("{name} on {kind:?} is refused: {e}"));
        assert!(out["dialog"][1].get(name).is_some(), "{name} on {kind:?}");
    };
    for (name, set, types) in FORBIDDEN {
        for kind in ALL_TYPES.iter().filter(|k| !types.contains(k)) {
            written_with(name, *kind, *set);
        }
    }
    for (name, set) in ALLOWED_EVERYWHERE {
        for kind in ALL_TYPES {
            written_with(name, kind, *set);
        }
    }
}

#[test]
fn every_type_is_written_with_only_what_table_5_requires() {
    for kind in ALL_TYPES {
        let mut v = with_two_parties_and_a_recording();
        v.add_dialog(minimal(kind));
        let out = written(&v).unwrap_or_else(|e| panic!("{kind:?} is refused: {e}"));
        assert_eq!(
            out["dialog"][1]["type"],
            json!(kind.as_str()),
            "the dialog type written as the draft spells it"
        );
    }
}

#[test]
fn an_incomplete_dialog_without_a_disposition_is_refused() {
    let mut v = with_two_parties_and_a_recording();
    v.add_dialog(Dialog::new(DialogType::Incomplete));
    assert_eq!(
        v.to_json(),
        Err(WriteError::MissingParameter {
            path: "/dialog/1".into(),
            name: "disposition"
        }),
        "an incomplete dialog needs a disposition"
    );
}

#[test]
fn inline_recording_or_text_content_without_a_mediatype_is_refused() {
    for kind in [DialogType::Recording, DialogType::Text] {
        let mut v = with_two_parties_and_a_recording();
        v.add_dialog(Dialog::new(kind).content(Content::Inline(Body::Bytes(vec![1]))));
        assert_eq!(
            v.to_json(),
            Err(WriteError::MissingParameter {
                path: "/dialog/1".into(),
                name: "mediatype"
            }),
            "{kind:?}"
        );
    }
}

#[test]
fn external_content_needs_no_mediatype() {
    let mut v = with_two_parties_and_a_recording();
    v.add_dialog(Dialog::text(external("https://example.com/t.txt")));
    assert!(
        json_of(&v)["dialog"][1].get("mediatype").is_none(),
        "external content needs no mediatype"
    );
}

/// core-05 4.5: a recording placeholder for a call that was set up, and
/// an incomplete one with `failed` for a call that was not.
#[test]
fn a_recording_or_incomplete_placeholder_holds_only_its_type() {
    let mut v = in_a_session();
    v.add_dialog(Dialog::new(DialogType::Recording));
    v.add_dialog(Dialog::incomplete(Disposition::Failed));
    assert_eq!(
        json_of(&v)["dialog"],
        json!([{"type": "recording"}, {"type": "incomplete", "disposition": "failed"}]),
        "a placeholder holds only its type, and failed for incomplete"
    );
}

/// core-05 4.5.1: the empty Dialog Object holds a position and nothing
/// else; any other Dialog Object has a type.
#[test]
fn the_empty_dialog_object_is_written_as_an_empty_object_and_takes_no_member() {
    let mut v = in_a_session();
    let held = v.add_dialog(Dialog::empty());
    let after = v.add_dialog(Dialog::incomplete(Disposition::Busy));
    assert_eq!(
        (held, after),
        (D0, DialogIndex::new(1)),
        "it takes an index like any dialog"
    );
    assert_eq!(
        json_of(&v)["dialog"],
        json!([{}, {"type": "incomplete", "disposition": "busy"}]),
        "an empty object in its position"
    );
    let with_a_member: [(&str, Set); 3] = [
        ("start", |d| d.start(date(CREATED))),
        ("parties", |d| d.parties(Parties::One(P0))),
        ("application", |d| d.application("Example Meet")),
    ];
    for (name, set) in with_a_member {
        let mut v = with_two_parties_and_a_recording();
        v.add_dialog(set(Dialog::empty()));
        assert_eq!(
            v.to_json(),
            Err(WriteError::MissingParameter {
                path: "/dialog/1".into(),
                name: "type"
            }),
            "a Dialog Object with {name} and no type"
        );
    }
    let mut extended = with_two_parties_and_a_recording();
    extended.add_dialog(
        Dialog::empty()
            .set_member("example", "example_flag", json!(true))
            .expect("member"),
    );
    assert_eq!(
        extended.to_json(),
        Err(WriteError::MissingParameter {
            path: "/dialog/1".into(),
            name: "type"
        }),
        "an extension's member makes it a Dialog Object too"
    );
}

#[test]
fn a_dialog_of_an_extensions_type_is_not_held_to_table_5() {
    let mut v = with_two_parties_and_a_recording();
    v.add_dialog(
        Dialog::extension("example", "example-whiteboard")
            .expect("an extension's type")
            .disposition(Disposition::Busy)
            .mediatype("image/svg+xml")
            .message_id("<m@example.com>"),
    );
    let out = json_of(&v);
    assert_eq!(
        out["dialog"][1],
        json!({"type": "example-whiteboard", "mediatype": "image/svg+xml",
               "disposition": "busy", "message_id": "<m@example.com>"}),
        "the type as given, with no content and with members Table 5 keeps apart"
    );
    assert_eq!(
        out["extensions"],
        json!(["example"]),
        "the extension that defines the type is listed"
    );
    for text in ["recording", "text", "incomplete", ""] {
        assert_eq!(
            Dialog::extension("example", text),
            Err(WriteError::CoreValue(text.to_owned())),
            "{text:?} is not an extension's type"
        );
    }
    for text in ["recording-set", "transfer"] {
        assert!(
            DialogType::from_token(text).is_none(),
            "{text} is not a dialog type of core-05"
        );
    }
}

// --- WRT-23: session ids follow the shape of parties (core-05 4.5.9) ---

#[test]
fn an_array_of_session_ids_follows_the_shape_of_parties() {
    let id = || SessionId::new("L", "R");
    let one = || SessionChannel::One(id());
    let mix = |n: usize| SessionChannel::Mix(vec![id(); n]);
    let two_channels = || Parties::Channels(vec![Channel::Mix(vec![P0, P1]), Channel::Unrecorded]);
    let cases: [(&str, Option<Parties>, Vec<SessionChannel>, bool); 8] = [
        (
            "an id per entry",
            Some(two_channels()),
            vec![mix(2), one()],
            true,
        ),
        ("too few entries", Some(two_channels()), vec![mix(2)], false),
        (
            "too many entries",
            Some(two_channels()),
            vec![mix(2), one(), one()],
            false,
        ),
        (
            "one id where parties has an array",
            Some(two_channels()),
            vec![one(), one()],
            false,
        ),
        (
            "an array where parties has one index",
            Some(two_channels()),
            vec![mix(2), mix(1)],
            false,
        ),
        (
            "an array of another length",
            Some(two_channels()),
            vec![mix(3), one()],
            false,
        ),
        (
            "parties is one index",
            Some(Parties::One(P0)),
            vec![one()],
            false,
        ),
        ("parties is absent", None, vec![one()], false),
    ];
    for (case, parties, ids, accepted) in cases {
        let mut v = with_two_parties_and_a_recording();
        let mut dialog = minimal(DialogType::Recording).session_id(SessionIds::Channels(ids));
        if let Some(parties) = parties {
            dialog = dialog.parties(parties);
        }
        v.add_dialog(dialog);
        let expected = if accepted {
            Ok(())
        } else {
            Err(WriteError::BadSessionIds {
                path: "/dialog/1/session_id".into(),
            })
        };
        assert_eq!(v.to_json().map(|_| ()), expected, "{case}");
    }
    // One SessionId for all the parties goes with any parties.
    let mut v = with_two_parties_and_a_recording();
    v.add_dialog(
        minimal(DialogType::Recording)
            .parties(two_channels())
            .session_id(SessionIds::One(id())),
    );
    assert_eq!(
        json_of(&v)["dialog"][1]["session_id"],
        json!({"local": "L", "remote": "R"}),
        "one SessionId Object"
    );
}

// --- WRT-24: Mediatype and DID (core-05 2.2, 4.4.6) ---

const MEDIATYPES: [&str; 6] = [
    "audio/x-wav",
    "text/plain; charset=utf-8",
    "text/plain ;charset=utf-8",
    "multipart/mixed; boundary=\"a b\"",
    "application/vnd.example+json",
    "Audio/OGG",
];
const NOT_MEDIATYPES: [&str; 11] = [
    "",
    "audio",
    "audio/",
    "/wav",
    "audio/x wav",
    " audio/wav",
    "audio /wav",
    "audio/x/y",
    "text/plain(comment)",
    "t\u{e9}xt/plain",
    "audio/wav\n",
];

#[test]
fn a_mediatype_is_a_type_a_slash_and_a_subtype() {
    let attachment = |mediatype: &str| {
        Attachment::new(date(CREATED), P0, D0, external("https://example.com/x"))
            .mediatype(mediatype)
    };
    for text in MEDIATYPES {
        let mut v = with_two_parties_and_a_recording();
        v.add_dialog(minimal(DialogType::Recording).mediatype(text));
        v.add_attachment(attachment(text));
        v.add_analysis(summary().mediatype(text));
        let out = written(&v).unwrap_or_else(|e| panic!("{text:?} is refused: {e}"));
        assert_eq!(
            (
                &out["dialog"][1]["mediatype"],
                &out["attachments"][0]["mediatype"],
                &out["analysis"][0]["mediatype"]
            ),
            (&json!(text), &json!(text), &json!(text)),
            "{text:?} is written as given"
        );
    }
    for text in NOT_MEDIATYPES {
        let bad = |path: &str| {
            Err(WriteError::BadMediatype {
                path: path.to_owned(),
            })
        };
        let mut dialog = with_two_parties_and_a_recording();
        dialog.add_dialog(minimal(DialogType::Recording).mediatype(text));
        assert_eq!(dialog.to_json(), bad("/dialog/1"), "dialog: {text:?}");
        let mut attached = with_two_parties_and_a_recording();
        attached.add_attachment(attachment(text));
        assert_eq!(
            attached.to_json(),
            bad("/attachments/0"),
            "attachment: {text:?}"
        );
        let mut analysis = with_two_parties_and_a_recording();
        analysis.add_analysis(summary().mediatype(text));
        assert_eq!(analysis.to_json(), bad("/analysis/0"), "analysis: {text:?}");
    }
}

#[test]
fn a_did_is_a_did_and_not_a_did_url() {
    for text in [
        "did:example:123",
        "did:web:example.com",
        "did:example:a:b",
        "did:example:%41bc",
        "did:e2:A-b_c.d",
    ] {
        let mut v = base();
        v.add_party(Party::new().did(text));
        assert_eq!(
            json_of(&v)["parties"][0]["did"],
            json!(text),
            "{text} is written as given"
        );
    }
    for text in [
        "",
        "did",
        "did:example",
        "did:example:",
        "did::123",
        "did:Example:123",
        "DID:example:123",
        "example:123",
        "did:example:abc:",
        "did:example:%4",
        "did:example:%zz",
        "did:example:a b",
        "did:example:123#key-1",
        "did:example:123/path",
        "did:example:123?service=files",
    ] {
        let mut v = base();
        v.add_party(Party::new().name("Alice"));
        v.add_party(Party::new().did(text));
        assert_eq!(
            v.to_json(),
            Err(WriteError::BadDid {
                path: "/parties/1".into()
            }),
            "{text:?}"
        );
    }
}

// --- WRT-7: content ---

#[test]
fn each_body_kind_is_written_with_its_encoding_and_round_trips() {
    let bytes = vec![0, 1, 2, 250, 251, 255];
    let mut v = in_a_session();
    for body in [
        Body::Bytes(bytes.clone()),
        Body::Text("Good day!".into()),
        Body::Json(json!({"a": [1, 2.5, "x"]})),
    ] {
        v.add_dialog(Dialog::text(Content::Inline(body)).mediatype("text/plain"));
    }
    let out = json_of(&v);
    let d = &out["dialog"];
    assert_eq!(
        d[0]["encoding"],
        json!("base64url"),
        "bytes are written with encoding base64url"
    );
    let text = d[0]["body"].as_str().expect("a string");
    assert!(!text.contains('='), "no padding");
    assert_eq!(
        URL_SAFE_NO_PAD.decode(text).expect("base64url"),
        bytes,
        "the body decodes back to the bytes"
    );
    assert_eq!(
        (&d[1]["body"], &d[1]["encoding"]),
        (&json!("Good day!"), &json!("none")),
        "text is written with encoding none"
    );
    assert_eq!(
        (&d[2]["body"], &d[2]["encoding"]),
        (&json!({"a": [1, 2.5, "x"]}), &json!("json")),
        "a JSON value is written with encoding json"
    );
}

#[test]
fn one_hash_is_written_as_a_string_and_several_as_an_array() {
    let mut v = in_a_session();
    v.add_dialog(Dialog::recording(external("https://example.com/a.mp3")));
    v.add_dialog(Dialog::recording(Content::External {
        url: "https://example.com/b.mp3".into(),
        hashes: vec![sha512(&[1, 2, 3]), sha256(&[4, 5, 6])],
    }));
    let out = json_of(&v);
    assert_eq!(
        out["dialog"][0]["content_hash"],
        json!("sha512-AQID"),
        "one hash is written as a string"
    );
    assert_eq!(
        out["dialog"][1]["content_hash"],
        json!(["sha512-AQID", "sha256-BAUG"]),
        "several hashes are written as an array"
    );
}

#[test]
fn external_content_needs_an_https_url_with_a_host_and_a_hash() {
    for (case, content) in [
        ("http", external("http://example.com/a.mp3")),
        ("no scheme", external("example.com/a.mp3")),
        ("no host", external("https://")),
        ("ftp", external("ftp://example.com/a.mp3")),
        (
            "no hash",
            Content::External {
                url: "https://example.com/a.mp3".into(),
                hashes: vec![],
            },
        ),
    ] {
        let mut v = in_a_session();
        v.add_dialog(Dialog::recording(content));
        assert_eq!(
            v.to_json(),
            Err(WriteError::BadContent {
                path: "/dialog/0".into()
            }),
            "{case}"
        );
    }
}

#[test]
fn an_https_scheme_in_capitals_is_accepted_and_written_as_given() {
    let mut v = in_a_session();
    v.add_dialog(Dialog::recording(external("HTTPS://example.com/a.mp3")));
    assert_eq!(
        json_of(&v)["dialog"][0]["url"],
        json!("HTTPS://example.com/a.mp3"),
        "the url is written as given"
    );
}

#[test]
fn content_hash_new_writes_the_digest_in_base64url() {
    assert_eq!(
        ContentHash::try_new("sha512", &[0xfb, 0xff])
            .expect("hash")
            .as_str(),
        "sha512--_8",
        "the digest is written in base64url without padding"
    );
}

#[test]
fn a_malformed_hash_algorithm_or_digest_is_refused() {
    for alg in ["SHA512", "sha-512", "", "sha 512", "shä512"] {
        assert_eq!(
            ContentHash::try_new(alg, &[1]),
            Err(WriteError::BadHash),
            "{alg:?}"
        );
    }
    assert_eq!(
        ContentHash::try_new("sha512", &[]),
        Err(WriteError::BadHash),
        "an empty digest is refused"
    );
    for token in [
        "SHA512-AQID",
        "sha512",
        "sha512-",
        "-AQID",
        "sha512-AQ+D",
        "sha512-AQ/D",
        "sha512-AQI=",
        "sha512-A",
        "sha512-AQ ID",
    ] {
        // A content hash, which the type calls a token; it is no credential.
        let text = token;
        assert_eq!(
            text.parse::<ContentHash>(),
            Err(WriteError::BadHash),
            "{text:?}"
        );
    }
    assert_eq!(
        "sha512-AQID".parse::<ContentHash>().expect("hash").as_str(),
        "sha512-AQID",
        "a well-formed token parses"
    );
}

/// The digests of `abc` in FIPS 180-4's examples.
#[test]
fn a_file_is_held_to_a_hash_of_each_algorithm_the_draft_names() {
    for token in [
        "sha256-ungWv48Bz-pBQUDeXa4iI7ADYaOWF3qctBD_YfIAFa0",
        "sha384-ywB1P0WjXou1oD1pmsZQBycsMqsO3tFjGotgWkP_W-2AhgcroefMI1i67KE0yCWn",
        "sha512-3a81oZNherrMQXNJriBBMRLm-k6JqX6iCp7u5ktV05ohkpkqJ0_BqDa6PCOj_uu9RU1EI2Q86A4qmslPpUyknw",
    ] {
        // A content hash, which the type calls a token; it is no credential.
        let text = token;
        let hash: ContentHash = text.parse().expect("a hash");
        assert_eq!(hash.matches(b"abc"), Some(true), "{text}");
        assert_eq!(hash.matches(b"abd"), Some(false), "{text}, another file");
    }
}

/// core-05 2.2: an algorithm name has no hyphen and a hyphen follows it,
/// so the first hyphen ends it, and a digest may hold hyphens of its own.
#[test]
fn a_hash_reads_back_as_the_algorithm_and_digest_it_was_made_with() {
    for (alg, digest) in [
        ("sha512", vec![1, 2, 3]),
        ("sha256", vec![0xfb, 0xff]),
        ("sha3x512", vec![0xf8; 9]),
    ] {
        let made = ContentHash::try_new(alg, &digest).expect("hash");
        let read = made.as_str().parse::<ContentHash>().expect("its own token");
        assert_eq!(
            read, made,
            "a token the writer makes reads back as the same hash"
        );
        assert_eq!(
            (read.algorithm(), read.digest()),
            (alg, digest.clone()),
            "{alg}"
        );
    }
    let hyphens = "sha-512-AQID"
        .parse::<ContentHash>()
        .expect("algorithm sha");
    assert_eq!(
        hyphens.algorithm(),
        "sha",
        "the algorithm ends at the first hyphen"
    );
    assert_eq!(
        hyphens.digest(),
        URL_SAFE_NO_PAD.decode("512-AQID").expect("base64url"),
        "the digest keeps its own hyphens"
    );
}

#[test]
fn absent_content_is_refused_outside_a_redaction_or_placeholder() {
    let mut text = in_a_session();
    text.add_dialog(Dialog::new(DialogType::Text));
    let mut recording = in_a_session();
    recording.add_dialog(Dialog::recording(Content::Absent).start(date(CREATED)));
    let mut attachment = with_two_parties_and_a_recording();
    attachment.add_attachment(Attachment::new(date(CREATED), P0, D0, Content::Absent));
    let mut analysis = base();
    analysis.add_analysis(Analysis::new("summary", "Example", Content::Absent));
    let mut hash_only = in_a_session();
    hash_only.add_dialog(Dialog::recording(Content::HashOnly(vec![sha512(&[1])])));
    for (case, mut v, path) in [
        ("text", text, "/dialog/0"),
        ("recording", recording, "/dialog/0"),
        ("attachment", attachment, "/attachments/0"),
        ("analysis", analysis, "/analysis/0"),
        ("hash only", hash_only, "/dialog/0"),
    ] {
        assert_eq!(
            v.to_json(),
            Err(WriteError::BadContent { path: path.into() }),
            "{case}"
        );
        v.set_redacted_from_without_prior(pii());
        written(&v).unwrap_or_else(|e| panic!("{case} in a redacted vCon is refused: {e}"));
    }
}

#[test]
fn a_hash_only_list_must_hold_a_hash() {
    let mut v = in_a_session();
    v.set_redacted_from_without_prior(pii());
    v.add_dialog(Dialog::recording(Content::HashOnly(vec![])));
    assert_eq!(
        v.to_json(),
        Err(WriteError::BadContent {
            path: "/dialog/0".into()
        }),
        "a hash-only list must hold a hash"
    );
}

// --- WRT-8: links ---

#[test]
fn amended_from_and_redacted_from_are_never_both_written() {
    let mut v = base();
    v.set_amended_from(Reference::by_uuid(prior()));
    v.set_redacted_from_without_prior(pii());
    assert_eq!(
        v.to_json(),
        Err(WriteError::BothLinks),
        "amended_from and redacted_from together are refused"
    );
}

#[test]
fn a_reference_url_needs_https_and_a_hash() {
    for (case, reference) in [
        (
            "a url without a hash",
            Reference::by_url("https://example.com/prior.vcon", vec![]),
        ),
        (
            "an http url",
            Reference::by_url("http://example.com/prior.vcon", vec![sha512(&[1])]),
        ),
        (
            "a uuid and a url without a hash",
            Reference::by_uuid(prior()).with_url("https://example.com/prior.vcon", vec![]),
        ),
    ] {
        let mut amended = base();
        amended.set_amended_from(reference.clone());
        assert_eq!(
            amended.to_json(),
            Err(WriteError::BadReference),
            "amended_from: {case} is refused"
        );
        let mut redacted = base();
        redacted.set_redacted_from(pii(), reference.clone());
        assert_eq!(
            redacted.to_json(),
            Err(WriteError::BadReference),
            "redacted_from: {case} is refused"
        );
    }
}

#[test]
fn each_reference_shape_is_written() {
    let mut by_url = base();
    by_url.set_amended_from(Reference::by_url(
        "https://example.com/prior.vcon",
        vec![sha512(&[1, 2, 3])],
    ));
    assert_eq!(
        json_of(&by_url)["amended_from"],
        json!({"url": "https://example.com/prior.vcon", "content_hash": "sha512-AQID"}),
        "a url reference is written with its hash"
    );
    let mut unavailable = base();
    unavailable.set_redacted_from_without_prior(RedactionType::FinIdNum);
    assert_eq!(
        json_of(&unavailable)["redacted_from"],
        json!({"type": "FIN_ID_NUM"}),
        "a redaction without a prior holds only its type"
    );
    let mut both = base();
    both.set_redacted_from(
        RedactionType::LocInfo,
        Reference::by_url("https://example.com/prior.vcon", vec![sha512(&[1, 2, 3])]),
    );
    assert_eq!(
        json_of(&both)["redacted_from"],
        json!({"type": "LOC_INFO", "url": "https://example.com/prior.vcon",
               "content_hash": "sha512-AQID"}),
        "a redaction that names the prior by url"
    );
}

/// core-05 4.8.2: the redaction types, each spelled as the draft spells it.
#[test]
fn every_redaction_type_is_spelled_as_the_draft_spells_it() {
    for (kind, text) in [
        (RedactionType::GovtIdNum, "GOVT_ID_NUM"),
        (RedactionType::FinIdNum, "FIN_ID_NUM"),
        (RedactionType::MedIdNum, "MED_ID_NUM"),
        (RedactionType::Biometric, "BIOMETRIC"),
        (RedactionType::AuthData, "AUTH_DATA"),
        (RedactionType::ContactInfo, "CONTACT_INFO"),
        (RedactionType::LocInfo, "LOC_INFO"),
        (RedactionType::EmplInfo, "EMPL_INFO"),
        (RedactionType::BeliefInfo, "BELIEF_INFO"),
        (RedactionType::Unspecified, "UNSPECIFIED"),
    ] {
        assert_eq!(kind.as_str(), text, "the type as written");
        assert_eq!(kind.to_string(), text, "and as displayed");
        assert_eq!(
            RedactionType::from_token(text),
            Some(kind.clone()),
            "{text} read back"
        );
        let mut v = base();
        v.set_redacted_from_without_prior(kind);
        assert_eq!(
            json_of(&v)["redacted_from"]["type"],
            json!(text),
            "{text} in the Redacted_from Object"
        );
    }
    assert_eq!(
        RedactionType::from_token("contact_info"),
        None,
        "the tokens are in upper case"
    );
    assert_eq!(pii().as_str(), "PII Redaction", "another value, as given");
}

#[test]
fn a_link_to_the_vcons_own_uuid_is_refused() {
    let mut amended = base();
    amended.set_amended_from(Reference::by_uuid(id()));
    assert_eq!(
        amended.to_json(),
        Err(WriteError::SameUuid),
        "an amended_from link to the vCon's own uuid is refused"
    );
    let mut redacted = base();
    redacted.set_redacted_from(pii(), Reference::by_uuid(id()));
    assert_eq!(
        redacted.to_json(),
        Err(WriteError::SameUuid),
        "a redacted_from link to the vCon's own uuid is refused"
    );
}

// --- WRT-9: amend, redact and removal ---

fn without(mut value: Value, names: &[&str]) -> Value {
    for name in names {
        value.as_object_mut().expect("an object").remove(*name);
    }
    value
}

#[test]
fn amend_copies_the_prior_vcon_under_a_new_uuid_and_links_it() {
    let original = golden_a();
    let before = json_of(&original);
    let mut new = Vcon::amend(&original, prior(), Reference::by_uuid(id())).expect("amended");
    let next = new.add_dialog(minimal(DialogType::Text));
    assert_eq!(next, DialogIndex::new(2), "after the prior's two dialogs");
    let out = json_of(&new);
    assert_eq!(
        out["uuid"],
        json!(PRIOR),
        "the amended copy has the new uuid"
    );
    assert_eq!(
        out["amended_from"],
        json!({"uuid": ID}),
        "the amended_from link names the prior vCon"
    );
    let mut expected = without(before.clone(), &["uuid", "amended_from"]);
    expected["dialog"]
        .as_array_mut()
        .expect("dialog")
        .push(json!({"type": "text", "mediatype": "text/plain", "body": "Hi", "encoding": "none"}));
    assert_eq!(
        without(out, &["uuid", "amended_from"]),
        expected,
        "the copy holds the prior content and the new dialog"
    );
    assert_eq!(json_of(&original), before, "the prior vCon is unchanged");
}

#[test]
fn redact_copies_the_prior_vcon_and_links_it_with_its_type() {
    let original = golden_a();
    let new = Vcon::redact(&original, prior(), pii(), Reference::by_uuid(id())).expect("redacted");
    let out = json_of(&new);
    assert_eq!(
        out["redacted_from"],
        json!({"uuid": ID, "type": "PII Redaction"}),
        "the redacted_from link names the prior vCon and the type"
    );
    assert!(
        out.get("amended_from").is_none(),
        "the prior's amended_from link is not copied"
    );
    assert_eq!(
        without(out, &["uuid", "redacted_from"]),
        without(json_of(&original), &["uuid", "amended_from"]),
        "the redacted copy holds the prior content"
    );
}

#[test]
fn amend_drops_a_redacted_from_link_the_prior_had() {
    let mut prior_redaction = base();
    prior_redaction.set_redacted_from_without_prior(pii());
    let new = Vcon::amend(&prior_redaction, prior(), Reference::by_uuid(id())).expect("amended");
    let out = json_of(&new);
    assert!(
        out.get("redacted_from").is_none(),
        "the prior redacted_from link is not copied"
    );
    assert_eq!(
        out["amended_from"],
        json!({"uuid": ID}),
        "the amended_from link names the prior vCon"
    );
}

#[test]
fn a_new_version_under_the_prior_uuid_is_refused() {
    let original = golden_a();
    assert_eq!(
        Vcon::amend(&original, id(), Reference::by_uuid(id())).err(),
        Some(WriteError::SameUuid),
        "amend under the prior uuid is refused"
    );
    assert_eq!(
        Vcon::redact(&original, id(), pii(), Reference::by_uuid(prior())).err(),
        Some(WriteError::SameUuid),
        "redact under the prior uuid is refused"
    );
}

#[test]
fn a_removed_party_attachment_or_analysis_leaves_an_empty_object() {
    let mut v = golden_a();
    v.remove_party(P0).expect("party");
    v.remove_attachment(AttachmentIndex::new(0))
        .expect("attachment");
    v.remove_analysis(AnalysisIndex::new(0)).expect("analysis");
    let out = json_of(&v);
    let before = json_of(&golden_a());
    assert_eq!(
        out["parties"][0],
        json!({}),
        "a removed party leaves an empty object"
    );
    assert_eq!(
        out["parties"][1], before["parties"][1],
        "later indices unchanged"
    );
    assert_eq!(
        out["attachments"],
        json!([{}]),
        "a removed attachment leaves an empty object"
    );
    assert_eq!(
        out["analysis"],
        json!([{}]),
        "a removed analysis leaves an empty object"
    );
    assert_eq!(
        (&out["dialog"], &out["sessions"], &out["events"]),
        (&before["dialog"], &before["sessions"], &before["events"]),
        "indices to party 0 still written"
    );
}

/// core-05 4.5.1 and section 5: a removed dialog leaves the empty Dialog
/// Object, whatever its type was, so that no index moves.
#[test]
fn a_removed_dialog_leaves_the_empty_dialog_object() {
    let mut v = golden_b();
    for i in 0..5 {
        v.remove_dialog(DialogIndex::new(i)).expect("dialog");
    }
    assert_eq!(
        v.to_json(),
        Err(WriteError::NotARecording {
            path: "/events/2/dialog".into()
        }),
        "a channel-contributors event still names the recording that was removed"
    );
    v.remove_event(EventIndex::new(2)).expect("event");
    let out = json_of(&v);
    assert_eq!(
        out["dialog"],
        json!([{}, {}, {}, {}, {}]),
        "each removed dialog leaves an empty object"
    );
    assert_eq!(
        out["sessions"][0]["dialog"],
        json!([0, 1]),
        "the session still names the positions"
    );
    assert_eq!(
        out["extensions"],
        json!(["ext_c", "ext_d"]),
        "ext_d is still used by a session reference and an event"
    );
}

#[test]
fn a_removed_dialog_is_written_in_a_vcon_that_is_not_redacted() {
    let mut v = in_a_session();
    v.add_dialog(minimal(DialogType::Text));
    v.remove_dialog(D0).expect("dialog");
    assert_eq!(
        json_of(&v)["dialog"],
        json!([{}]),
        "a removed dialog needs no redacted_from"
    );
}

#[test]
fn removing_or_replacing_an_entry_that_does_not_exist_is_refused() {
    let unknown = |path: &str| {
        Err(WriteError::UnknownIndex {
            path: path.to_owned(),
        })
    };
    let mut v = golden_a();
    assert_eq!(
        v.remove_party(PartyIndex::new(2)),
        unknown("/parties/2"),
        "remove_party out of range is refused"
    );
    assert_eq!(
        v.remove_dialog(DialogIndex::new(2)),
        unknown("/dialog/2"),
        "remove_dialog out of range is refused"
    );
    assert_eq!(
        v.remove_attachment(AttachmentIndex::new(1)),
        unknown("/attachments/1"),
        "remove_attachment out of range is refused"
    );
    assert_eq!(
        v.remove_analysis(AnalysisIndex::new(1)),
        unknown("/analysis/1"),
        "remove_analysis out of range is refused"
    );
    assert_eq!(
        v.remove_event(EventIndex::new(2)),
        unknown("/events/2"),
        "remove_event out of range is refused"
    );
    assert_eq!(
        v.replace_party(PartyIndex::new(2), Party::new()),
        unknown("/parties/2"),
        "replace_party out of range is refused"
    );
    assert_eq!(
        v.replace_dialog(DialogIndex::new(2), Dialog::empty()),
        unknown("/dialog/2"),
        "replace_dialog out of range is refused"
    );
    assert_eq!(
        v.replace_session(SessionIndex::new(1), Session::new()),
        unknown("/sessions/1"),
        "replace_session out of range is refused"
    );
    let attachment = Attachment::new(date(CREATED), P0, D0, external("https://example.com/x.pdf"));
    assert_eq!(
        v.replace_attachment(AttachmentIndex::new(1), attachment),
        unknown("/attachments/1"),
        "replace_attachment out of range is refused"
    );
    assert_eq!(
        v.replace_analysis(AnalysisIndex::new(1), summary()),
        unknown("/analysis/1"),
        "replace_analysis out of range is refused"
    );
    assert_eq!(json_of(&v), json_of(&golden_a()), "nothing changed");
}

#[test]
fn a_replaced_entry_is_written_in_its_place() {
    let mut v = golden_a();
    v.replace_party(P1, Party::new().name("Robert"))
        .expect("party");
    v.replace_dialog(DialogIndex::new(1), minimal(DialogType::Incomplete))
        .expect("dialog");
    v.replace_attachment(
        AttachmentIndex::new(0),
        Attachment::new(
            date(CREATED),
            P1,
            DialogIndex::new(1),
            external("https://example.com/x.pdf"),
        ),
    )
    .expect("attachment");
    v.replace_analysis(
        AnalysisIndex::new(0),
        Analysis::new("summary", "Other", external("https://example.com/s.json")),
    )
    .expect("analysis");
    let out = json_of(&v);
    assert_eq!(
        out["parties"][1],
        json!({"name": "Robert"}),
        "the replaced party is written in its place"
    );
    assert_eq!(
        out["dialog"][1],
        json!({"type": "incomplete", "disposition": "failed"}),
        "the replaced dialog is written in its place"
    );
    assert_eq!(
        out["attachments"][0]["party"],
        json!(1),
        "the replaced attachment is written in its place"
    );
    assert_eq!(
        out["analysis"][0]["vendor"],
        json!("Other"),
        "the replaced analysis is written in its place"
    );
}

// --- WRT-10: extensions and critical ---

#[test]
fn a_critical_extension_is_listed_once_in_both_lists() {
    let mut v = base();
    v.use_critical_extension("b_ext");
    v.use_extension("a_ext");
    v.use_critical_extension("b_ext");
    v.use_critical_extension("a_ext");
    let out = json_of(&v);
    assert_eq!(
        out["extensions"],
        json!(["b_ext", "a_ext"]),
        "each extension listed once, in order"
    );
    assert_eq!(
        out["critical"],
        json!(["b_ext", "a_ext"]),
        "each critical extension listed once, in order"
    );
}

#[test]
fn an_extension_that_is_not_critical_is_only_in_extensions() {
    let mut v = base();
    v.use_extension("a_ext");
    let out = json_of(&v);
    assert_eq!(
        out["extensions"],
        json!(["a_ext"]),
        "the extension is listed in extensions"
    );
    assert!(
        out.get("critical").is_none(),
        "an extension that is not critical is not in critical"
    );
}

#[test]
fn inspect_refuses_a_critical_extension_the_reader_does_not_support() {
    let mut v = base();
    v.use_critical_extension("b_ext");
    let bytes = v.to_json().expect("written");
    assert_eq!(
        found(&bytes),
        Err(Rejection::UnsupportedCritical(vec!["b_ext".into()])),
        "a reader without the extension refuses the vCon"
    );
    let supported: BTreeSet<String> = ["b_ext".to_owned()].into();
    assert!(
        inspect(&bytes, None, &LIMITS, &supported).is_ok(),
        "a reader with the extension accepts the vCon"
    );
}

/// core-05 4.1.3: every extension a vCon uses is listed. A member or a
/// type is set with its extension's name, so the list cannot miss one.
#[test]
fn the_extension_of_every_member_and_type_used_is_listed_once() {
    let mut v = base();
    v.use_extension("listed_first");
    let p = v.add_party(
        Party::new()
            .set_member("on_party", "example_role", json!("agent"))
            .expect("member"),
    );
    let d = v.add_dialog(
        Dialog::extension("dialog_type", "example-whiteboard")
            .expect("a type")
            .set_member("on_dialog", "example_flag", json!(true))
            .expect("member"),
    );
    let s = v.add_session(
        Session::new()
            .sessions(vec![
                SessionReference::extension("relation", "example-replay", S0)
                    .expect("a relation")
                    .set_member("on_reference", "example_why", json!("audit"))
                    .expect("member"),
            ])
            .set_member("on_session", "example_room", json!("blue"))
            .expect("member"),
    );
    v.add_event(
        Event::extension(
            "event_type",
            "tool-call",
            date(CREATED),
            vec![s],
            None,
            None,
        )
        .expect("a type")
        .set_member("on_event", "tool_name", json!("lookup"))
        .expect("member"),
    );
    v.add_analysis(
        summary()
            .set_member("on_analysis", "example_model", json!("m1"))
            .expect("member"),
    );
    v.add_attachment(
        Attachment::new(date(CREATED), p, d, external("https://example.com/x.pdf"))
            .set_member("on_attachment", "example_pages", json!(3))
            .expect("member"),
    );
    v.set_member("at_the_top", "example_queue", json!("billing"))
        .expect("member");
    // A second member and a second type of extensions already used.
    v.set_member("on_party", "example_other", json!(1))
        .expect("member");
    v.add_dialog(Dialog::extension("dialog_type", "example-poll").expect("a type"));
    assert_eq!(
        json_of(&v)["extensions"],
        json!([
            "listed_first",
            "at_the_top",
            "on_party",
            "on_session",
            "relation",
            "on_reference",
            "event_type",
            "on_event",
            "dialog_type",
            "on_dialog",
            "on_analysis",
            "on_attachment"
        ]),
        "use_extension's names, then each extension once in the order its objects are written"
    );
}

#[test]
fn a_member_set_again_takes_the_extension_it_was_last_given() {
    let mut v = base();
    v.set_member("first_ext", "example_queue", json!(1))
        .expect("member");
    v.set_member("second_ext", "example_queue", json!(2))
        .expect("member");
    let out = json_of(&v);
    assert_eq!(
        (&out["extensions"], &out["example_queue"]),
        (&json!(["second_ext"]), &json!(2)),
        "the member belongs to the extension named last"
    );
}

#[test]
fn a_removed_object_no_longer_lists_its_extension() {
    let mut v = in_a_session();
    let p = v.add_party(
        Party::new()
            .set_member("on_party", "example_role", json!("agent"))
            .expect("member"),
    );
    let d = v.add_dialog(Dialog::extension("dialog_type", "example-whiteboard").expect("a type"));
    assert_eq!(
        json_of(&v)["extensions"],
        json!(["on_party", "dialog_type"]),
        "both are used"
    );
    v.remove_party(p).expect("party");
    v.remove_dialog(d).expect("dialog");
    assert!(
        json_of(&v).get("extensions").is_none(),
        "nothing of either extension is left"
    );
}

#[test]
fn a_member_or_a_type_with_no_extension_name_is_refused() {
    let none = Some(WriteError::NoExtensionName);
    assert_eq!(
        base().set_member("", "example_queue", json!(1)).err(),
        none,
        "top"
    );
    assert_eq!(
        Party::new().set_member("", "example_role", json!(1)).err(),
        none,
        "party"
    );
    assert_eq!(
        Session::new()
            .set_member("", "example_room", json!(1))
            .err(),
        none,
        "session"
    );
    assert_eq!(
        SessionReference::new(S0, SessionRelation::Child)
            .set_member("", "example_why", json!(1))
            .err(),
        none,
        "session reference"
    );
    assert_eq!(
        Event::party(PartyEvent::Join, date(CREATED), vec![S0], P0)
            .set_member("", "example_level", json!(1))
            .err(),
        none,
        "event"
    );
    assert_eq!(
        Dialog::empty()
            .set_member("", "example_flag", json!(1))
            .err(),
        none,
        "dialog"
    );
    assert_eq!(
        Attachment::new(date(CREATED), P0, D0, Content::Absent)
            .set_member("", "example_pages", json!(1))
            .err(),
        none,
        "attachment"
    );
    assert_eq!(
        summary().set_member("", "example_model", json!(1)).err(),
        none,
        "analysis"
    );
    assert_eq!(
        Dialog::extension("", "example-whiteboard").err(),
        none,
        "dialog type"
    );
    assert_eq!(
        SessionReference::extension("", "example-replay", S0).err(),
        none,
        "session relation"
    );
}

// --- Party: civicaddress ---

/// core-05 4.4.9 lists the Civicaddress members in an order; they are
/// written in that order, not in the order they were set.
#[test]
fn a_civic_address_is_written_in_the_drafts_order_whatever_order_it_was_set_in() {
    let mut v = base();
    v.add_party(Party::new().civicaddress(CivicAddress::new().pc("94000").a1("CA").country("US")));
    assert!(
        text_of(&v).contains(r#""civicaddress":{"country":"US","a1":"CA","pc":"94000"}"#),
        "the civicaddress members in the draft's order"
    );
}

// --- WRT-20: attachments (core-05 4.6) ---

#[test]
fn an_inline_attachment_needs_a_mediatype_and_an_external_one_does_not() {
    let attachment = |content| Attachment::new(date(CREATED), P0, D0, content);
    let mut without = with_two_parties_and_a_recording();
    without.add_attachment(attachment(Content::Inline(Body::Text("notes".into()))));
    assert_eq!(
        without.to_json(),
        Err(WriteError::MissingParameter {
            path: "/attachments/0".into(),
            name: "mediatype"
        }),
        "an inline attachment needs a mediatype"
    );
    let mut with = with_two_parties_and_a_recording();
    with.add_attachment(
        attachment(Content::Inline(Body::Text("notes".into()))).mediatype("text/plain"),
    );
    assert_eq!(
        json_of(&with)["attachments"][0]["mediatype"],
        json!("text/plain"),
        "the mediatype is written"
    );
    let mut external = with_two_parties_and_a_recording();
    external.add_attachment(attachment(external_content()));
    assert!(
        json_of(&external)["attachments"][0]
            .get("mediatype")
            .is_none(),
        "an external attachment needs no mediatype"
    );
}

/// External content for an attachment.
fn external_content() -> Content {
    external("https://example.com/x.pdf")
}

/// core-05 4.6.4: an attachment has a dialog, a session, or both.
#[test]
fn an_attachment_relates_to_a_dialog_a_session_or_both() {
    let of_sessions =
        |sessions| Attachment::of_sessions(date(CREATED), P0, sessions, external_content());
    let mut neither = with_two_parties_and_a_recording();
    neither.add_attachment(of_sessions(Vec::new()));
    assert_eq!(
        neither.to_json(),
        Err(WriteError::MissingParameter {
            path: "/attachments/0".into(),
            name: "session"
        }),
        "an attachment of no session and no dialog is refused"
    );
    let mut v = with_two_parties_and_a_recording();
    v.add_attachment(of_sessions(vec![S0]));
    v.add_attachment(of_sessions(Vec::new()).dialog(D0));
    v.add_attachment(of_sessions(vec![S0]).dialog(D0));
    let out = json_of(&v);
    let members = |i: usize| {
        let a = &out["attachments"][i];
        (a.get("dialog").cloned(), a.get("session").cloned())
    };
    assert_eq!(members(0), (None, Some(json!(0))), "of a session only");
    assert_eq!(
        members(1),
        (Some(json!(0)), None),
        "of a dialog only: an empty list of sessions is not written"
    );
    assert_eq!(members(2), (Some(json!(0)), Some(json!(0))), "of both");
}

// --- WRT-25: analysis (core-05 4.7) ---

/// core-05 4.7.5: an Analysis Object does not reference itself.
#[test]
fn an_analysis_that_names_itself_is_refused() {
    let own = |path: &str| {
        Err(WriteError::SelfReference {
            path: path.to_owned(),
        })
    };
    let mut alone = base();
    alone.add_analysis(summary().analyses(vec![AnalysisIndex::new(0)]));
    assert_eq!(
        alone.to_json(),
        own("/analysis/0/analysis"),
        "its own index"
    );
    let mut among = base();
    let transcript = among.add_analysis(summary());
    among.add_analysis(summary().analyses(vec![transcript, AnalysisIndex::new(1)]));
    assert_eq!(
        among.to_json(),
        own("/analysis/1/analysis"),
        "its own index among others"
    );
    let mut other = base();
    let transcript = other.add_analysis(summary());
    other.add_analysis(summary().analyses(vec![transcript]));
    assert_eq!(
        json_of(&other)["analysis"][1]["analysis"],
        json!(0),
        "an analysis of another analysis is written"
    );
}

// --- Common traits (Rust API Guidelines C-COMMON-TRAITS, C-GOOD-ERR) ---

/// A WriteError goes into a `Box<dyn Error + Send + Sync>`, so a caller can
/// return it with `?` from any thread.
#[test]
fn a_write_error_is_an_error_that_crosses_threads() {
    fn boxed(e: WriteError) -> Box<dyn std::error::Error + Send + Sync> {
        Box::new(e)
    }
    let e = boxed(WriteError::BadHash);
    assert_eq!(
        e.to_string(),
        "a content hash is malformed",
        "its Display, read through the box"
    );
}

#[test]
fn every_refusal_says_what_is_wrong_in_lower_case_without_a_full_stop() {
    let at = |path: &str| path.to_owned();
    let cases = [
        (
            WriteError::UnknownIndex {
                path: at("/dialog/0/parties/1"),
            },
            "the index at /dialog/0/parties/1 refers to no entry",
        ),
        (
            WriteError::MissingParameter {
                path: at("/dialog/1"),
                name: "disposition",
            },
            "/dialog/1 lacks disposition, which its type requires",
        ),
        (
            WriteError::ForbiddenParameter {
                path: at("/dialog/1"),
                name: "mediatype",
            },
            "/dialog/1 has mediatype, which its type does not allow",
        ),
        (
            WriteError::BadContent {
                path: at("/attachments/0"),
            },
            "the content of /attachments/0 cannot be written there",
        ),
        (WriteError::BadHash, "a content hash is malformed"),
        (WriteError::BadDate, "a date is not RFC 3339 with an offset"),
        (
            WriteError::BadDuration,
            "a duration is not an unsigned number of seconds",
        ),
        (
            WriteError::BadReference,
            "a reference to a prior vCon is incomplete or its url is not https",
        ),
        (
            WriteError::BothLinks,
            "both amended_from and redacted_from are set",
        ),
        (
            WriteError::NoSession,
            "the vCon has a dialog or an event and no session",
        ),
        (
            WriteError::NotARecording {
                path: at("/events/0/dialog"),
            },
            "the dialog at /events/0/dialog is not a recording",
        ),
        (
            WriteError::BadChannel {
                path: at("/events/0/channel"),
            },
            "the channel at /events/0/channel is not one the recording has",
        ),
        (
            WriteError::BadSessionIds {
                path: at("/dialog/0/session_id"),
            },
            "the session ids at /dialog/0/session_id do not follow the shape of the dialog's parties",
        ),
        (
            WriteError::SelfReference {
                path: at("/analysis/0/analysis"),
            },
            "the analysis at /analysis/0/analysis names itself",
        ),
        (
            WriteError::BadMediatype {
                path: at("/dialog/0"),
            },
            "the mediatype of /dialog/0 is not a type, a slash and a subtype",
        ),
        (
            WriteError::BadDid {
                path: at("/parties/0"),
            },
            "the did of /parties/0 is not a DID",
        ),
        (
            WriteError::SameUuid,
            "a vCon refers to a vCon with its own uuid",
        ),
        (
            WriteError::CoreMember("uuid".into()),
            "the member name uuid is reserved",
        ),
        (
            WriteError::CoreValue("text".into()),
            "the value \"text\" is empty or one the draft defines, not an extension's",
        ),
        (
            WriteError::NoExtensionName,
            "a member or a value of an extension has no extension name",
        ),
        (
            WriteError::TooDeep,
            "the output would nest more than 64 arrays and objects",
        ),
    ];
    for (e, text) in cases {
        assert_eq!(e.to_string(), text, "the message of {e:?}");
    }
}

#[test]
fn the_text_types_display_as_they_are_written() {
    let created = date(CREATED);
    assert_eq!(created.to_string(), CREATED, "a Date displays its text");
    let hash = sha512(&[1, 2, 3]);
    assert_eq!(
        hash.to_string(),
        "sha512-AQID",
        "a ContentHash displays its token"
    );
    for kind in ALL_TYPES {
        assert_eq!(
            kind.to_string(),
            kind.as_str(),
            "{kind:?} displays as written"
        );
    }
    for d in [
        Disposition::NoAnswer,
        Disposition::Congestion,
        Disposition::Failed,
        Disposition::Busy,
        Disposition::HungUp,
        Disposition::VoicemailNoMessage,
    ] {
        assert_eq!(d.to_string(), d.as_str(), "{d:?} displays as written");
    }
    for (_, kind, _) in PARTY_EVENTS {
        assert_eq!(
            kind.to_string(),
            kind.as_str(),
            "{kind:?} displays as written"
        );
    }
}

// --- WRT-17: durations ---

#[test]
fn a_whole_duration_has_no_decimal_point_and_a_fractional_one_has_one() {
    let mut v = in_a_session();
    for duration in [
        Duration::try_from_secs(2).expect("2"),
        Duration::try_from_secs_f64(2.0).expect("2.0"),
        Duration::try_from_secs_f64(33.12).expect("33.12"),
        Duration::try_from_secs((1 << 53) - 1).expect("2^53 - 1"),
        Duration::try_from_secs_f64(0.0).expect("0.0"),
    ] {
        v.add_dialog(minimal(DialogType::Incomplete).duration(duration));
        v.add_session(Session::new().duration(duration));
    }
    let text = text_of(&v);
    for number in ["2", "2.0", "33.12", "9007199254740991", "0.0"] {
        let dialog =
            format!(r#"{{"type":"incomplete","duration":{number},"disposition":"failed"}}"#);
        assert!(text.contains(&dialog), "{dialog} is written");
        let session = format!(r#"{{"duration":{number}}}"#);
        assert!(text.contains(&session), "{session} is written");
    }
}

#[test]
fn a_duration_that_is_not_an_unsigned_number_is_refused() {
    assert_eq!(
        Duration::try_from_secs(1 << 53),
        Err(WriteError::BadDuration),
        "2^53 is above the largest UnsignedInt"
    );
    for seconds in [f64::NAN, f64::INFINITY, -0.5, -0.0, 1e300, 1e-7] {
        assert_eq!(
            Duration::try_from_secs_f64(seconds),
            Err(WriteError::BadDuration),
            "{seconds}"
        );
    }
}

// --- WRT-18: extension member names ---

const RESERVED: [&str; 3] = ["vcon", "must_support", "appended"];

const TOP: &[&str] = &[
    "uuid",
    "extensions",
    "critical",
    "created_at",
    "updated_at",
    "subject",
    "redacted_from",
    "amended_from",
    "sessions",
    "parties",
    "events",
    "dialog",
    "analysis",
    "attachments",
    "redacted_strings",
    "redacted",
    "amended",
    "payload",
    "signatures",
    "ciphertext",
    "recipients",
];
const PARTY: &[&str] = &[
    "tel",
    "sip",
    "stir",
    "mailto",
    "name",
    "did",
    "validation",
    "gmlpos",
    "civicaddress",
    "uuid",
    "type",
    "org",
    "dept",
];
const SESSION: &[&str] = &[
    "start",
    "duration",
    "parties",
    "originator",
    "session_id",
    "sessions",
    "dialog",
];
const SESSION_REFERENCE: &[&str] = &["session", "type", "description"];
/// The members of a Dialog Object in core-05, then those 0.4.0 had and
/// core-05 removed (Appendix A.1), which no extension takes either.
const DIALOG: &[&str] = &[
    "type",
    "start",
    "duration",
    "parties",
    "mediatype",
    "filename",
    "body",
    "encoding",
    "url",
    "content_hash",
    "disposition",
    "session_id",
    "application",
    "message_id",
    "redacted_segments",
    "originator",
    "recordings",
    "recording_set",
    "party_history",
    "transferee",
    "transferor",
    "transfer_target",
    "original",
    "consultation",
    "target_dialog",
];
const ATTACHMENT: &[&str] = &[
    "purpose",
    "start",
    "party",
    "dialog",
    "session",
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
    "sessions",
    "attachment",
    "analysis",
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

fn refused(name: &str) -> WriteError {
    WriteError::CoreMember(name.to_owned())
}

#[test]
fn an_extension_member_may_not_take_a_name_the_draft_reserves() {
    for name in TOP.iter().chain(&RESERVED) {
        assert_eq!(
            base().set_member("example", name, json!(1)),
            Err(refused(name)),
            "top {name}"
        );
    }
    for name in PARTY.iter().chain(&RESERVED) {
        assert_eq!(
            Party::new().set_member("example", name, json!(1)).err(),
            Some(refused(name)),
            "party {name}"
        );
    }
    for name in SESSION.iter().chain(&RESERVED) {
        assert_eq!(
            Session::new().set_member("example", name, json!(1)).err(),
            Some(refused(name)),
            "session {name}"
        );
    }
    for name in SESSION_REFERENCE.iter().chain(&RESERVED) {
        assert_eq!(
            SessionReference::new(S0, SessionRelation::Child)
                .set_member("example", name, json!(1))
                .err(),
            Some(refused(name)),
            "session reference {name}"
        );
    }
    for name in DIALOG.iter().chain(&RESERVED) {
        assert_eq!(
            Dialog::new(DialogType::Recording)
                .set_member("example", name, json!(1))
                .err(),
            Some(refused(name)),
            "dialog {name}"
        );
    }
    let attachment = || Attachment::new(date(CREATED), P0, D0, Content::Absent);
    for name in ATTACHMENT.iter().chain(&RESERVED) {
        assert_eq!(
            attachment().set_member("example", name, json!(1)).err(),
            Some(refused(name)),
            "attachment {name}"
        );
    }
    for name in ANALYSIS.iter().chain(&RESERVED) {
        assert_eq!(
            Analysis::new("summary", "Example", Content::Absent)
                .set_member("example", name, json!(1))
                .err(),
            Some(refused(name)),
            "analysis {name}"
        );
    }
}

#[test]
fn a_name_another_object_reserves_is_allowed_where_it_is_not_reserved() {
    let party = Party::new()
        .set_member("example", "vendor", json!("x"))
        .expect("vendor on a party");
    let mut v = base();
    v.add_party(party);
    v.set_member("example", "tel", json!("x"))
        .expect("tel at the top");
    let out = json_of(&v);
    assert_eq!(
        (&out["parties"][0]["vendor"], &out["tel"]),
        (&json!("x"), &json!("x")),
        "a name reserved elsewhere is allowed here"
    );
}

#[test]
fn a_member_set_again_is_written_once_in_its_first_place() {
    let mut v = base();
    v.set_member("example", "first", json!(1)).expect("member");
    v.set_member("example", "second", json!(2)).expect("member");
    v.set_member("example", "first", json!(3)).expect("member");
    assert!(
        text_of(&v).ends_with(r#""attachments":[],"first":3,"second":2}"#),
        "a member set again keeps its first place"
    );
}

// --- WRT-19: required members and closed value sets ---

#[test]
fn every_closed_value_is_spelled_as_the_draft_spells_it() {
    let types: Vec<&str> = ALL_TYPES.iter().map(|t| t.as_str()).collect();
    assert_eq!(
        types,
        ["recording", "text", "incomplete"],
        "every dialog type spelled as the draft spells it"
    );
    for kind in ALL_TYPES {
        assert_eq!(
            DialogType::from_token(kind.as_str()),
            Some(kind),
            "{kind} read back"
        );
    }
    let dispositions = [
        (Disposition::NoAnswer, "no-answer"),
        (Disposition::Congestion, "congestion"),
        (Disposition::Failed, "failed"),
        (Disposition::Busy, "busy"),
        (Disposition::HungUp, "hung-up"),
        (Disposition::VoicemailNoMessage, "voicemail-no-message"),
    ];
    for (d, text) in dispositions {
        assert_eq!(
            d.as_str(),
            text,
            "the disposition spelled as the draft spells it"
        );
        assert_eq!(Disposition::from_token(text), Some(d), "{text} read back");
        let mut v = in_a_session();
        v.add_dialog(Dialog::incomplete(d));
        assert_eq!(
            json_of(&v)["dialog"][0]["disposition"],
            json!(text),
            "the disposition written as the draft spells it"
        );
    }
}

#[test]
fn an_attachment_and_an_analysis_are_written_with_their_required_members() {
    let mut v = with_two_parties_and_a_recording();
    v.add_attachment(
        Attachment::new(
            date("2022-06-21T17:55:00Z"),
            P1,
            D0,
            Content::Inline(Body::Text("notes".into())),
        )
        .mediatype("text/plain"),
    );
    v.add_analysis(Analysis::new(
        "sentiment",
        "Example",
        Content::Inline(Body::Json(json!(0.5))),
    ));
    let out = json_of(&v);
    assert_eq!(
        out["attachments"][0],
        json!({"start": "2022-06-21T17:55:00Z", "party": 1, "dialog": 0,
               "mediatype": "text/plain", "body": "notes", "encoding": "none"}),
        "an attachment written with its required members"
    );
    assert_eq!(
        out["analysis"][0],
        json!({"type": "sentiment", "vendor": "Example", "body": 0.5, "encoding": "json"}),
        "an analysis written with its required members"
    );
}
