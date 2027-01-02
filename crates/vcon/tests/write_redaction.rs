// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! String redaction and redacted segments in `vcon::write` (core-05
//! 4.1.16, 4.5.12, 4.8, 5.3 and 5.4), through the crate's public API.

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::{Strategy, prop, prop_assert, prop_assert_eq, proptest};
use serde_json::{Value, json};
use uuid::Uuid;
use vcon::Form;
use vcon::read::{Limits, RedactedStrings, inspect};
use vcon::write::{
    Analysis, Attachment, Body, Channel, CivicAddress, Content, ContentHash, Date, Dialog,
    DialogIndex, DialogType, Disposition, Event, Parties, Party, PartyIndex, RedactedSegment,
    RedactionType, Reference, Session, SessionChannel, SessionId, SessionIds, SessionIndex,
    SessionReference, SessionRelation, Vcon, WriteError,
};

const ID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const PRIOR: &str = "01a07da8-c5c1-8db4-a20f-d188127fad29";
const CREATED: &str = "2022-06-21T13:53:00-04:00";

const P0: PartyIndex = PartyIndex::new(0);
const P1: PartyIndex = PartyIndex::new(1);
const D0: DialogIndex = DialogIndex::new(0);
const S0: SessionIndex = SessionIndex::new(0);

fn id() -> Uuid {
    ID.parse().expect("test uuid")
}

fn date(text: &str) -> Date {
    text.parse().expect("a test date is RFC 3339")
}

fn base() -> Vcon {
    Vcon::new(id(), date(CREATED))
}

fn with_subject(subject: &str) -> Vcon {
    let mut v = base();
    v.set_subject(subject);
    v
}

fn hash() -> ContentHash {
    ContentHash::try_new("sha512", &[1, 2, 3]).expect("test hash")
}

fn json_of(v: &Vcon) -> Value {
    serde_json::from_slice(&v.to_json().expect("the vCon is written")).expect("JSON")
}

fn text_of(v: &Vcon) -> String {
    String::from_utf8(v.to_json().expect("the vCon is written")).expect("UTF-8")
}

// --- WRT-26: redacted_strings (core-05 4.1.16, 4.8) ---

/// The example of core-05 4.1.16: a tool call that holds an account ID,
/// and the entry of the reference that replaces it.
#[test]
fn the_drafts_example_of_a_redacted_tool_call_is_written() {
    let mut v = base();
    v.add_session(Session::new());
    v.add_event(
        Event::extension("example", "tool-call", date(CREATED), vec![S0], None, None)
            .expect("an extension's type")
            .set_member("example", "tool_name", json!("close_account_by_id"))
            .expect("member")
            .set_member(
                "example",
                "input-params",
                json!([{"input-name": "account_id", "input-value": "293827344"}]),
            )
            .expect("member"),
    );
    let entry = v
        .redact_string("293827344", RedactionType::FinIdNum)
        .expect("redacted");
    assert_eq!(
        (entry.reference(), entry.kind(), entry.orig()),
        (1, Some(&RedactionType::FinIdNum), None),
        "the first ref, its type, and no original"
    );
    let out = json_of(&v);
    assert_eq!(
        out["events"][0],
        json!({
            "type": "tool-call", "time": CREATED, "sessions": 0,
            "tool_name": "close_account_by_id",
            "input-params": [{"input-name": "account_id", "input-value": "__REDACTED_REF_1"}]
        }),
        "the event as the draft shows it redacted"
    );
    assert_eq!(
        out["redacted_strings"],
        json!([{"ref": 1, "type": "FIN_ID_NUM"}]),
        "the entry as the draft shows it"
    );
    let found = inspect(
        &v.to_json().expect("written"),
        None,
        &Limits::new(1 << 20),
        &BTreeSet::new(),
    )
    .expect("inspect accepts it");
    assert_eq!(
        (found.form, found.uuid),
        (Form::Unsigned, id()),
        "inspect reads the redacted vCon"
    );
}

const SECRET: &str = "Zebra-7Q";

/// A vCon that holds `SECRET` in every text value the writer has a setter
/// for, and in the places redaction does not search.
fn secret_everywhere() -> Vcon {
    let s = |text: &str| format!("{text} {SECRET}.");
    let mut v = with_subject(&s("subject"));
    v.set_amended_from(Reference::by_url(
        format!("https://example.com/{SECRET}/prior.vcon"),
        vec![hash()],
    ));
    v.add_party(
        Party::new()
            .tel(s("tel"))
            .sip(s("sip"))
            .stir(s("stir"))
            .mailto(s("mailto"))
            .name(s("name"))
            .validation(s("validation"))
            .gmlpos(s("gmlpos"))
            .civicaddress(CivicAddress::new().country("US").sts(s("sts")))
            .uuid(s("uuid"))
            .kind(s("type"))
            .org(s("org"))
            .dept(s("dept"))
            .set_member("example", "example_role", json!(s("role")))
            .expect("member"),
    );
    v.add_party(Party::new().did(format!("did:example:{SECRET}")));
    v.add_dialog(
        Dialog::recording(Content::External {
            url: format!("https://example.com/{SECRET}.mp3"),
            hashes: vec![hash()],
        })
        .parties(Parties::Channels(vec![
            Channel::Mix(vec![P0, P1]),
            Channel::One(P0),
        ]))
        .filename(s("filename"))
        .session_id(SessionIds::Channels(vec![
            SessionChannel::Mix(vec![
                SessionId::new(s("local"), s("remote")),
                SessionId::none(),
            ]),
            SessionChannel::One(SessionId::new(s("a"), s("b"))),
        ]))
        .application(s("application"))
        .set_member("example", "example_note", json!({"deep": [s("note")]}))
        .expect("member"),
    );
    v.add_dialog(
        Dialog::text(Content::Inline(Body::Text(s("body"))))
            .mediatype("text/plain")
            .session_id(SessionIds::One(SessionId::new(s("c"), s("d"))))
            .message_id(s("message_id")),
    );
    v.add_dialog(
        Dialog::text(Content::Inline(Body::Json(
            json!({"lines": [s("line"), 7, null]}),
        )))
        .mediatype("application/json"),
    );
    v.add_session(
        Session::new()
            .session_id(SessionId::new(s("e"), s("f")))
            .sessions(vec![
                SessionReference::new(S0, SessionRelation::Peer)
                    .description(s("description"))
                    .set_member("example", "example_why", json!(s("why")))
                    .expect("member"),
            ])
            .set_member("example", "example_room", json!(s("room")))
            .expect("member"),
    );
    v.add_event(
        Event::keydown(date(CREATED), vec![S0], P0, s("button"))
            .set_member("example", "example_level", json!(s("level")))
            .expect("member"),
    );
    v.add_attachment(
        Attachment::new(
            date(CREATED),
            P0,
            D0,
            Content::Inline(Body::Text(s("attached"))),
        )
        .purpose(s("purpose"))
        .mediatype("text/plain")
        .filename(s("file"))
        .set_member("example", "example_pages", json!(s("pages")))
        .expect("member"),
    );
    v.add_analysis(
        Analysis::new(
            s("kind"),
            s("vendor"),
            Content::Inline(Body::Json(json!(s("summary")))),
        )
        .filename(s("file"))
        .product(s("product"))
        .schema(s("schema"))
        .set_member("example", "example_model", json!(s("model")))
        .expect("member"),
    );
    v.set_member("example", "example_queue", json!([s("queue")]))
        .expect("member");
    v
}

/// core-05 4.1.16: an entry for every unique substring redacted, so the
/// substring is replaced wherever a string of the vCon holds it.
#[test]
fn a_substring_is_replaced_in_every_string_of_the_vcon() {
    let mut v = secret_everywhere();
    let before = text_of(&v);
    let times = before.matches(SECRET).count();
    assert_eq!(
        times, 48,
        "the test vCon holds the secret in each text value"
    );
    let entry = v
        .redact_string(SECRET, RedactionType::AuthData)
        .expect("redacted");
    let after = text_of(&v);
    assert!(
        !after.contains(SECRET),
        "no string holds the substring any more"
    );
    assert_eq!(
        after.matches("__REDACTED_REF_1").count(),
        times,
        "each occurrence became the reference"
    );
    let out = json_of(&v);
    assert_eq!(
        out["redacted_strings"],
        json!([{"ref": 1, "type": "AUTH_DATA"}]),
        "one entry for the one substring"
    );
    assert_eq!(
        (&out["subject"], &out["parties"][1]["did"]),
        (
            &json!("subject __REDACTED_REF_1."),
            &json!("did:example:__REDACTED_REF_1")
        ),
        "the rest of each string is kept"
    );
    assert_eq!(entry.placeholder(), "__REDACTED_REF_1", "what replaced it");
}

/// Member names, extension names, type tokens, dates and base64url bodies
/// are not strings a substring is redacted from.
#[test]
fn names_tokens_and_encoded_bodies_are_not_searched() {
    let mut v = with_subject("the body reads AQID and the type is recording");
    v.add_session(Session::new());
    v.add_dialog(
        Dialog::recording(Content::Inline(Body::Bytes(vec![1, 2, 3]))).mediatype("audio/x-wav"),
    );
    v.add_dialog(Dialog::extension("example", "example-recording").expect("a type"));
    v.set_member("example", "example_recording", json!({"recording": true}))
        .expect("member");
    v.redact_string("AQID", RedactionType::Unspecified)
        .expect("redacted in the subject");
    v.redact_string("recording", RedactionType::Unspecified)
        .expect("redacted in the subject");
    let out = json_of(&v);
    assert_eq!(
        out["subject"],
        json!("the body reads __REDACTED_REF_1 and the type is __REDACTED_REF_2"),
        "the subject holds both references"
    );
    assert_eq!(
        (&out["dialog"][0]["body"], &out["dialog"][0]["type"]),
        (&json!("AQID"), &json!("recording")),
        "a base64url body and a type of the draft are as they were"
    );
    assert_eq!(
        (&out["dialog"][1]["type"], &out["extensions"]),
        (&json!("example-recording"), &json!(["example"])),
        "an extension's type and name are as they were"
    );
    assert_eq!(
        out["example_recording"],
        json!({"recording": true}),
        "member names are not values"
    );
}

#[test]
fn each_unique_substring_has_one_entry_and_keeps_its_ref() {
    let mut v = with_subject("Alice called Bob");
    let alice = v
        .redact_string("Alice", RedactionType::ContactInfo)
        .expect("redacted");
    let bob = v
        .redact_string("Bob", RedactionType::EmplInfo)
        .expect("redacted");
    assert_eq!(
        (alice.reference(), bob.reference()),
        (1, 2),
        "refs in the order the substrings were redacted"
    );
    // Alice is named again, in a party added after the redaction.
    v.add_party(Party::new().name("Alice Example"));
    let again = v
        .redact_string("Alice", RedactionType::BeliefInfo)
        .expect("redacted again");
    assert_eq!(again, alice, "the same ref and the type first given");
    let same = v
        .redact_string("Alice", RedactionType::ContactInfo)
        .expect("nothing left to replace");
    assert_eq!(same, alice, "a substring redacted before is not refused");
    let out = json_of(&v);
    assert_eq!(
        (&out["subject"], &out["parties"][0]["name"]),
        (
            &json!("__REDACTED_REF_1 called __REDACTED_REF_2"),
            &json!("__REDACTED_REF_1 Example")
        ),
        "one reference for each unique substring"
    );
    assert_eq!(
        out["redacted_strings"],
        json!([{"ref": 1, "type": "CONTACT_INFO"}, {"ref": 2, "type": "EMPL_INFO"}]),
        "an entry for each, in the order of their refs"
    );
}

/// core-05 4.8.3: `orig` keeps the substring, for a vCon that identifies
/// information and leaves its removal to a later processor.
#[test]
fn an_identified_string_keeps_its_original_in_the_entry() {
    let mut v = with_subject("Alice called");
    let entry = v
        .identify_string("Alice", RedactionType::ContactInfo)
        .expect("identified");
    assert_eq!(entry.orig(), Some("Alice"), "the entry keeps the substring");
    let out = json_of(&v);
    assert_eq!(
        (&out["subject"], &out["redacted_strings"]),
        (
            &json!("__REDACTED_REF_1 called"),
            &json!([{"ref": 1, "type": "CONTACT_INFO", "orig": "Alice"}])
        ),
        "the reference in the string and orig in the entry"
    );
    let mut redacted = with_subject("Alice called");
    redacted
        .redact_string("Alice", RedactionType::ContactInfo)
        .expect("redacted");
    assert!(
        !text_of(&redacted).contains("Alice"),
        "a redacted substring is written nowhere"
    );
    assert!(
        !format!("{redacted:?}").contains("Alice"),
        "nor shown by Debug"
    );
}

#[test]
fn a_substring_that_is_empty_or_in_no_string_is_refused() {
    let mut v = with_subject("Alice called");
    let before = v.clone();
    for substring in ["", "Bob", "alice", "2022-06-21", ID, "subject", "0.5.0"] {
        assert_eq!(
            v.redact_string(substring, RedactionType::ContactInfo),
            Err(WriteError::NothingRedacted),
            "{substring:?}"
        );
    }
    assert_eq!(v, before, "the vCon is unchanged after a refusal");
    assert!(
        json_of(&v).get("redacted_strings").is_none(),
        "and has no entry"
    );
}

/// A reference is the prefix and the longest run of digits after it, so a
/// reference written before a digit would be read as another one.
#[test]
fn a_substring_before_a_digit_is_refused() {
    let mut v = with_subject("card 4111 1111, pin 99");
    v.add_party(Party::new().name("no digit after 4111"));
    let before = v.clone();
    assert_eq!(
        v.redact_string("411", RedactionType::FinIdNum),
        Err(WriteError::AmbiguousRedaction),
        "411 stands before a 1"
    );
    assert_eq!(v, before, "nothing was replaced, in any string");
    v.redact_string("4111", RedactionType::FinIdNum)
        .expect("before a space and at the end of a string");
    assert_eq!(
        v.redact_string("pin 9", RedactionType::AuthData),
        Err(WriteError::AmbiguousRedaction),
        "before the second 9"
    );
    assert_eq!(
        json_of(&v)["subject"],
        json!("card __REDACTED_REF_1 1111, pin 99"),
        "only what could be redacted is"
    );
}

#[test]
fn a_reference_to_another_entry_is_left_whole() {
    let mut v = with_subject("Alice has 1 bill, REF 7");
    v.redact_string("Alice", RedactionType::ContactInfo)
        .expect("redacted");
    v.redact_string("1", RedactionType::FinIdNum)
        .expect("the 1 outside the reference");
    v.redact_string("REF", RedactionType::Unspecified)
        .expect("the REF outside the references");
    assert_eq!(
        json_of(&v)["subject"],
        json!("__REDACTED_REF_1 has __REDACTED_REF_2 bill, __REDACTED_REF_3 7"),
        "the digits and letters of a reference are not text to redact"
    );
    assert_eq!(
        v.redact_string("REDACTED", RedactionType::Unspecified),
        Err(WriteError::NothingRedacted),
        "what stands only inside references is in no string"
    );
}

/// core-05 4.1.16: a string may hold the text of a reference that names no
/// entry, and that is literal text. No entry is given its number, which
/// would turn the text into a reference.
#[test]
fn a_ref_that_a_string_holds_as_literal_text_is_not_given_to_an_entry() {
    let mut v =
        with_subject("typing __REDACTED_REF_1 and __REDACTED_REF_3 for fun, said Alice to Bob");
    let alice = v
        .redact_string("Alice", RedactionType::ContactInfo)
        .expect("redacted");
    let bob = v
        .redact_string("Bob", RedactionType::ContactInfo)
        .expect("redacted");
    assert_eq!(
        (alice.reference(), bob.reference()),
        (2, 4),
        "1 and 3 are skipped"
    );
    let out = json_of(&v);
    assert_eq!(
        out["subject"],
        json!(
            "typing __REDACTED_REF_1 and __REDACTED_REF_3 for fun, said __REDACTED_REF_2 to __REDACTED_REF_4"
        ),
        "the literal text is as it was"
    );
    assert_eq!(
        out["redacted_strings"],
        json!([{"ref": 2, "type": "CONTACT_INFO"}, {"ref": 4, "type": "CONTACT_INFO"}]),
        "no entry has the ref 1 or 3"
    );
}

/// Taking a substring out of the digits after a prefix leaves other
/// digits there: text that named no entry must not come to name one.
#[test]
fn a_substring_cut_from_the_digits_of_literal_text_makes_no_reference() {
    let mut v = with_subject("she typed __REDACTED_REF_11b and left");
    let entry = v
        .redact_string("1b", RedactionType::Unspecified)
        .expect("redacted");
    assert_eq!(
        entry.reference(),
        2,
        "__REDACTED_REF_1 is left as literal text, so no entry takes the ref 1"
    );
    assert_eq!(
        json_of(&v)["subject"],
        json!("she typed __REDACTED_REF_1__REDACTED_REF_2 and left"),
        "the literal text, then the reference"
    );
    let mut known = with_subject("Alice typed __REDACTED_REF_12c");
    known
        .redact_string("Alice", RedactionType::ContactInfo)
        .expect("ref 1");
    let before = known.clone();
    assert_eq!(
        known.redact_string("2c", RedactionType::Unspecified),
        Err(WriteError::AmbiguousRedaction),
        "what is left would read as the reference of Alice's entry"
    );
    assert_eq!(known, before, "and nothing is replaced");
}

#[test]
fn text_that_cannot_be_a_reference_takes_no_ref_away() {
    let mut v = with_subject(
        "__REDACTED_REF_01 __REDACTED_REF_0 __REDACTED_REF_100000 __redacted_ref_1 Alice",
    );
    let entry = v
        .redact_string("Alice", RedactionType::ContactInfo)
        .expect("redacted");
    assert_eq!(
        entry.reference(),
        1,
        "a leading zero, zero, six digits and lower case name no ref"
    );
}

#[test]
fn a_literal_reference_may_itself_be_redacted() {
    let mut v = with_subject("she typed __REDACTED_REF_3 hah");
    let entry = v
        .redact_string("__REDACTED_REF_3", RedactionType::Unspecified)
        .expect("literal text is text");
    assert_eq!(entry.reference(), 1, "the first ref the vCon does not hold");
    assert_eq!(
        json_of(&v)["subject"],
        json!("she typed __REDACTED_REF_1 hah"),
        "the literal text became a reference"
    );
}

/// An entry is written while a string holds its reference: removing or
/// replacing what held it leaves no entry for nothing.
#[test]
fn an_entry_no_string_refers_to_is_not_written() {
    let mut v = with_subject("Alice called");
    let bob = v.add_party(Party::new().name("Bob"));
    v.redact_string("Alice", RedactionType::ContactInfo)
        .expect("redacted");
    v.redact_string("Bob", RedactionType::ContactInfo)
        .expect("redacted");
    v.set_subject("A caller called");
    assert_eq!(
        json_of(&v)["redacted_strings"],
        json!([{"ref": 2, "type": "CONTACT_INFO"}]),
        "only the entry the party's name still refers to"
    );
    v.remove_party(bob).expect("party 0 exists");
    assert!(
        json_of(&v).get("redacted_strings").is_none(),
        "no reference is left, so the member is not written"
    );
    v.set_subject("Carol called");
    let carol = v
        .redact_string("Carol", RedactionType::ContactInfo)
        .expect("redacted");
    assert_eq!(carol.reference(), 3, "a ref is not given twice");
}

/// core-05 4.1.16: "A single vCon MUST NOT have more than 99999 such
/// substrings redacted".
#[test]
fn the_ref_after_99999_is_refused() {
    let mut v = base();
    for n in 1..=99_999_u32 {
        let secret = format!("secret-{n}.");
        v.set_subject(secret.clone());
        let entry = v
            .redact_string(&secret, RedactionType::Unspecified)
            .unwrap_or_else(|e| panic!("substring {n} is refused: {e}"));
        assert_eq!(entry.reference(), n, "refs are given in order");
    }
    assert_eq!(
        json_of(&v),
        json!({
            "vcon": "0.5.0", "uuid": ID, "created_at": CREATED, "subject": "__REDACTED_REF_99999",
            "parties": [], "dialog": [], "analysis": [], "attachments": [],
            "redacted_strings": [{"ref": 99_999, "type": "UNSPECIFIED"}]
        }),
        "the largest ref is written"
    );
    v.set_subject("one more, and secret-5. again");
    let before = v.clone();
    assert_eq!(
        v.redact_string("one more", RedactionType::Unspecified),
        Err(WriteError::TooManyRedactions),
        "substring 100000 is refused"
    );
    assert_eq!(v, before, "and the vCon is unchanged");
    let known = v
        .redact_string("secret-5.", RedactionType::Unspecified)
        .expect("a substring redacted before needs no new ref");
    assert_eq!(known.reference(), 5, "it keeps its ref");
}

#[test]
fn redacted_strings_is_written_after_attachments_and_before_extension_members() {
    let mut v = base();
    v.set_member("example", "example_note", json!("Alice called"))
        .expect("member");
    v.redact_string("Alice", RedactionType::Unspecified)
        .expect("redacted");
    assert!(
        text_of(&v).ends_with(
            r#""attachments":[],"redacted_strings":[{"ref":1,"type":"UNSPECIFIED"}],"example_note":"__REDACTED_REF_1 called"}"#
        ),
        "the draft's members in its order, then the extension's"
    );
}

/// core-05 section 5.4: string redaction in a redacted version of a vCon.
#[test]
fn a_redacted_version_keeps_the_entries_of_the_vcon_it_was_made_from() {
    let mut original = with_subject("Alice called about account 293827344.");
    original
        .redact_string("293827344", RedactionType::FinIdNum)
        .expect("redacted");
    let mut redacted = Vcon::redact(
        &original,
        PRIOR.parse().expect("test uuid"),
        RedactionType::ContactInfo,
        Reference::by_uuid(id()),
    )
    .expect("a new uuid");
    redacted
        .redact_string("Alice", RedactionType::ContactInfo)
        .expect("redacted");
    let out = json_of(&redacted);
    assert_eq!(
        (&out["subject"], &out["redacted_strings"]),
        (
            &json!("__REDACTED_REF_2 called about account __REDACTED_REF_1."),
            &json!([{"ref": 1, "type": "FIN_ID_NUM"}, {"ref": 2, "type": "CONTACT_INFO"}])
        ),
        "the copy has the prior's entry and its own"
    );
    assert_eq!(
        json_of(&original)["redacted_strings"],
        json!([{"ref": 1, "type": "FIN_ID_NUM"}]),
        "the prior vCon is unchanged"
    );
}

#[test]
fn a_type_the_draft_does_not_define_is_written_as_given() {
    let mut v = with_subject("Alice called");
    v.redact_string("Alice", RedactionType::Other("EXAMPLE_NAME".into()))
        .expect("redacted");
    assert_eq!(
        json_of(&v)["redacted_strings"],
        json!([{"ref": 1, "type": "EXAMPLE_NAME"}]),
        "a reader that does not know the type takes it for UNSPECIFIED"
    );
}

/// What a reader makes of `text`: each `__REDACTED_REF_` with the longest
/// run of digits after it that writes the `ref` of an entry, replaced by
/// that entry's substring. Written apart from the library's own reading.
fn resolved(text: &str, entries: &BTreeMap<u32, String>) -> String {
    const PREFIX: &str = "__REDACTED_REF_";
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(PREFIX) {
        let digits: String = rest[at + PREFIX.len()..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        let entry = digits
            .parse::<u32>()
            .ok()
            .filter(|n| n.to_string() == digits)
            .and_then(|n| entries.get(&n));
        match entry {
            Some(substring) => {
                out.push_str(&rest[..at]);
                out.push_str(substring);
                rest = &rest[at + PREFIX.len() + digits.len()..];
            }
            None => {
                out.push_str(&rest[..=at]);
                rest = &rest[at + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Text made of the pieces a reference is made of, and others.
fn pieces(most: usize) -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec![
        "__REDACTED_REF_",
        "_",
        "__",
        "REF_",
        "1",
        "2",
        "0",
        "31",
        "a",
        "b ",
        "é",
    ]);
    prop::collection::vec(piece, 1..=most).prop_map(|parts| parts.concat())
}

proptest! {
    /// Redaction loses nothing and adds nothing: a reader that replaces
    /// each reference with its entry's substring has the text there was,
    /// whatever digits, underscores and literal references it held.
    #[test]
    fn resolving_every_reference_gives_back_the_text_there_was(
        text in pieces(12),
        substrings in prop::collection::vec(pieces(3), 1..4),
    ) {
        let mut v = with_subject(&text);
        v.set_member("example", "example_note", json!([text.clone()])).expect("member");
        let mut entries = BTreeMap::new();
        for substring in &substrings {
            let before = v.clone();
            // The subject with each reference cut out: what is left to redact.
            let cut = entries.keys().map(|n| (*n, "\u{0}".to_owned())).collect();
            let subject = json_of(&v)["subject"].as_str().expect("a string").to_owned();
            let held = resolved(&subject, &cut).contains(substring.as_str());
            match v.redact_string(substring, RedactionType::Unspecified) {
                Ok(entry) => {
                    entries.insert(entry.reference(), substring.clone());
                }
                Err(e) => {
                    prop_assert!(
                        e == WriteError::AmbiguousRedaction || !held,
                        "{substring:?} is in {subject:?}, and is refused: {e}"
                    );
                    prop_assert!(
                        e == WriteError::NothingRedacted || held,
                        "{substring:?} is not in {subject:?}, and is refused: {e}"
                    );
                    prop_assert_eq!(&v, &before, "a refusal changes nothing");
                }
            }
            let out = json_of(&v);
            for value in [&out["subject"], &out["example_note"][0]] {
                let written = value.as_str().expect("a string");
                prop_assert_eq!(
                    resolved(written, &entries),
                    text.as_str(),
                    "{} resolves to the text, after {:?}", written, substring
                );
            }
            let refs: BTreeSet<u64> = out["redacted_strings"]
                .as_array()
                .map(|list| list.iter().filter_map(|entry| entry["ref"].as_u64()).collect())
                .unwrap_or_default();
            prop_assert!(
                refs.iter().all(|n| u32::try_from(*n).is_ok_and(|n| entries.contains_key(&n))),
                "every entry written is one that was made: {refs:?}"
            );
        }
    }
}

// --- WRT-27: redacted_segments (core-05 4.5.12, 5.3) ---

const BEEP_START: &str = "2022-06-21T17:53:40Z";
const BEEP_END: &str = "2022-06-21T17:53:44Z";

fn beep() -> RedactedSegment {
    RedactedSegment::new(date(BEEP_START), date(BEEP_END))
}

/// Two parties, a session, and `dialog` as dialog 0.
fn with_dialog(dialog: Dialog) -> Vcon {
    let mut v = base();
    v.add_party(Party::new().name("Alice"));
    v.add_party(Party::new().name("Bob"));
    v.add_dialog(dialog);
    v.add_session(Session::new().parties(vec![P0, P1]).dialog(vec![D0]));
    v
}

fn recording() -> Dialog {
    Dialog::recording(Content::External {
        url: "https://example.com/a.mp3".into(),
        hashes: vec![hash()],
    })
}

#[test]
fn a_recordings_redacted_segments_are_written_with_their_members() {
    let v = with_dialog(
        recording()
            .message_id("<m@example.com>")
            .redacted_segments(vec![
                beep().parties(vec![P1]),
                RedactedSegment::new(date(BEEP_END), date(BEEP_END)).parties(vec![P0, P1]),
                beep(),
            ])
            .set_member("example", "example_flag", json!(true))
            .expect("member"),
    );
    assert_eq!(
        json_of(&v)["dialog"][0]["redacted_segments"],
        json!([
            {"start": BEEP_START, "end": BEEP_END, "parties": [1]},
            {"start": BEEP_END, "end": BEEP_END, "parties": [0, 1]},
            {"start": BEEP_START, "end": BEEP_END}
        ]),
        "start and end, and parties when a segment names them"
    );
    assert!(
        text_of(&v).contains(
            r#""message_id":"<m@example.com>","redacted_segments":[{"start":"2022-06-21T17:53:40Z","end":"2022-06-21T17:53:44Z","parties":[1]},"#
        ),
        "after message_id, its members in the draft's order"
    );
    assert!(
        text_of(&v).contains(
            r#"{"start":"2022-06-21T17:53:40Z","end":"2022-06-21T17:53:44Z"}],"example_flag":true}"#
        ),
        "and before an extension's member"
    );
}

#[test]
fn no_segment_writes_no_member() {
    let v = with_dialog(recording().redacted_segments(Vec::new()));
    assert!(
        json_of(&v)["dialog"][0].get("redacted_segments").is_none(),
        "the array holds one or more segments, or is absent"
    );
    let failed = with_dialog(Dialog::incomplete(Disposition::Busy).redacted_segments(Vec::new()));
    assert!(
        failed.to_json().is_ok(),
        "an incomplete dialog with no segment has no redacted_segments"
    );
}

/// Table 5: redacted_segments is X in an incomplete dialog and SN in a
/// text dialog, which this writer does not write either.
#[test]
fn redacted_segments_are_written_in_a_recording_only() {
    let text = || Dialog::text(Content::Inline(Body::Text("Hi".into()))).mediatype("text/plain");
    for (case, dialog) in [
        ("text", text()),
        ("incomplete", Dialog::incomplete(Disposition::Busy)),
    ] {
        let v = with_dialog(dialog.redacted_segments(vec![beep()]));
        assert_eq!(
            v.to_json(),
            Err(WriteError::ForbiddenParameter {
                path: "/dialog/0".into(),
                name: "redacted_segments"
            }),
            "{case}"
        );
    }
    let placeholder =
        with_dialog(Dialog::new(DialogType::Recording).redacted_segments(vec![beep()]));
    assert_eq!(
        placeholder.to_json(),
        Err(WriteError::BadContent {
            path: "/dialog/0".into()
        }),
        "a recording with segments is no placeholder: it has content"
    );
    let other = with_dialog(
        Dialog::extension("example", "example-video")
            .expect("an extension's type")
            .redacted_segments(vec![beep()]),
    );
    assert_eq!(
        json_of(&other)["dialog"][0]["redacted_segments"],
        json!([{"start": BEEP_START, "end": BEEP_END}]),
        "Table 5 says nothing of an extension's type"
    );
}

#[test]
fn a_segment_does_not_end_before_it_starts() {
    let bad = |j: usize| {
        Err(WriteError::BadRedactedSegment {
            path: format!("/dialog/0/redacted_segments/{j}"),
        })
    };
    let backwards = with_dialog(recording().redacted_segments(vec![
        beep(),
        RedactedSegment::new(date(BEEP_END), date(BEEP_START)),
    ]));
    assert_eq!(backwards.to_json(), bad(1), "the end is before the start");
    // 13:53:39-04:00 is 17:53:39Z, one second before the start.
    let by_offset = with_dialog(recording().redacted_segments(vec![RedactedSegment::new(
        date(BEEP_START),
        date("2022-06-21T13:53:39-04:00"),
    )]));
    assert_eq!(
        by_offset.to_json(),
        bad(0),
        "compared as instants, not as text"
    );
    let later = with_dialog(recording().redacted_segments(vec![RedactedSegment::new(
        date(BEEP_START),
        date("2022-06-21T13:53:41-04:00"),
    )]));
    assert_eq!(
        json_of(&later)["dialog"][0]["redacted_segments"][0]["end"],
        json!("2022-06-21T13:53:41-04:00"),
        "an end in another offset that is later is written as given"
    );
}

#[test]
fn a_segments_party_that_does_not_exist_is_refused_with_its_path() {
    let v = with_dialog(
        recording().redacted_segments(vec![beep(), beep().parties(vec![P0, PartyIndex::new(2)])]),
    );
    assert_eq!(
        v.to_json(),
        Err(WriteError::UnknownIndex {
            path: "/dialog/0/redacted_segments/1/parties/1".into()
        }),
        "party 2 of two does not exist"
    );
}

/// The prefix ends with the character it starts with, so the `_` that ends
/// one without a number can start the next.
#[test]
fn a_reference_that_shares_an_underscore_with_a_prefix_is_read() {
    let vcon = json!({"vcon": "0.5.0", "redacted_strings": [{"ref": 7, "type": "LOC_INFO"}]});
    let entries = RedactedStrings::of(vcon.as_object().expect("an object"));
    assert_eq!(
        entries.shown("__REDACTED_REF__REDACTED_REF_7"),
        "__REDACTED_REF[redacted LOC_INFO]",
        "the reference is found, and only the text before it is left"
    );
}

#[test]
fn the_refusals_of_redaction_say_what_is_wrong() {
    for (e, text) in [
        (
            WriteError::BadRedactedSegment {
                path: "/dialog/0/redacted_segments/0".into(),
            },
            "the redacted segment at /dialog/0/redacted_segments/0 ends before it starts",
        ),
        (
            WriteError::NothingRedacted,
            "the substring to redact is empty or in no string of the vCon",
        ),
        (
            WriteError::AmbiguousRedaction,
            "the substring to redact stands before a digit or in the digits of a reference",
        ),
        (
            WriteError::TooManyRedactions,
            "the vCon has no ref left: at most 99999 substrings are redacted",
        ),
    ] {
        assert_eq!(e.to_string(), text, "the message of {e:?}");
    }
}
