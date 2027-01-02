// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Who counts as the person, and how sure that is.

use std::time::Instant;

use base64::Engine as _;
use serde_json::{Value, json};

use super::{Person, Seen, Sure, Turns};
use crate::ids::{KeyId, TenantId};

fn person(asked: &Value) -> Person {
    Person::from_json(asked).expect("a person")
}

fn look(person: &Person, vcon: &Value) -> Seen {
    person.look(vcon.as_object().expect("an object"))
}

/// How sure a party of one member is the person asked for.
fn party(asked: &Value, name: &str, value: &str) -> Option<Sure> {
    look(&person(asked), &json!({"parties": [{name: value}]})).sure()
}

const CERTAIN: Option<Sure> = Some(Sure::Certain);
const POSSIBLE: Option<Sure> = Some(Sure::Possible);

#[test]
fn a_number_is_found_in_each_way_it_is_written() {
    let plain = json!({"tel": ["+15555550101"]});
    let in_one = json!({"tel": ["+15555550101"], "country": "1"});
    // The member, its value, without a country, with country 1.
    for (name, value, without, with) in [
        ("tel", "+1 555 555 0101", CERTAIN, CERTAIN),
        ("tel", "tel:+1-555-555-0101;ext=3", CERTAIN, CERTAIN),
        ("tel", "TEL:+1.555.555.0101", CERTAIN, CERTAIN),
        ("tel", "+1 (555) 555\u{2011}0101 ext. 12", CERTAIN, CERTAIN),
        ("tel", "001 555 555 0101", CERTAIN, CERTAIN),
        ("tel", "15555550101", CERTAIN, CERTAIN),
        (
            "sip",
            "sip:+15555550101@pbx.example.com:5060;user=phone",
            CERTAIN,
            CERTAIN,
        ),
        (
            "sip",
            concat!("sips:%2B15555550101", "@192.0.2.1"),
            CERTAIN,
            CERTAIN,
        ),
        ("name", "15555550101", CERTAIN, CERTAIN),
        ("tel", "(555) 555-0101", POSSIBLE, CERTAIN),
        ("sip", "sip:5555550101@pbx.example.com", POSSIBLE, CERTAIN),
        ("tel", "011 1 555 555 0101", POSSIBLE, CERTAIN),
        ("tel", "555-0101", POSSIBLE, POSSIBLE),
        ("tel", "9 1 555 555 0101", POSSIBLE, POSSIBLE),
        // Full-width and Arabic digits.
        ("tel", "\u{ff0b}\u{ff11}\u{ff15}555550101", CERTAIN, CERTAIN),
        (
            "tel",
            "+1555555\u{660}\u{661}\u{660}\u{661}",
            CERTAIN,
            CERTAIN,
        ),
    ] {
        assert_eq!(party(&plain, name, value), without, "{value}, no country");
        assert_eq!(party(&in_one, name, value), with, "{value}, country 1");
        // And the other way round: asked as it is stored, stored in full.
        if name == "tel" {
            let asked = json!({"tel": [value]});
            assert_eq!(
                party(&asked, "tel", "+15555550101"),
                without,
                "asked {value}"
            );
        }
    }
}

#[test]
fn a_number_of_a_country_with_a_trunk_digit_is_found() {
    for (asked, country, stored, sure) in [
        ("+49 30 123456", "49", "030 123456", CERTAIN),
        ("+49 (0) 30 123456", "49", "0049 30 123456", CERTAIN),
        ("030/123456", "49", concat!("+49", "30123456"), CERTAIN),
        // Italy keeps the 0.
        ("+39 06 1234567", "39", "06 1234567", CERTAIN),
        // A mobile number of Mexico was written with a 1 until 2019.
        ("+52 55 1234 5678", "52", "+52 1 55 1234 5678", POSSIBLE),
    ] {
        let asked = json!({"tel": [asked], "country": country});
        assert_eq!(party(&asked, "tel", stored), sure, "{stored}");
    }
}

/// The same local number in two areas is of two people, and so is the same
/// account at two providers.
#[test]
fn equal_digits_are_certain_only_with_a_country_code_on_one_side() {
    for (asked, name, value, sure) in [
        (json!({"tel": ["555-0101"]}), "tel", "5550101", POSSIBLE),
        (
            json!({"tel": ["555 555 0101"]}),
            "tel",
            "5555550101",
            POSSIBLE,
        ),
        (
            json!({"sip": ["sip:10000001@a.example.com"]}),
            "sip",
            "sip:10000001@b.example.com",
            POSSIBLE,
        ),
        (
            json!({"sip": ["sip:10000001@a.example.com"]}),
            "sip",
            "sip:10000001@a.example.com",
            CERTAIN,
        ),
        (
            json!({"sip": ["sip:+15555550101@a.example.com"]}),
            "sip",
            "sip:15555550101@b.example.com",
            CERTAIN,
        ),
    ] {
        assert_eq!(party(&asked, name, value), sure, "{asked}: {value}");
    }
}

#[test]
fn a_short_number_is_possible_without_its_country_code() {
    // In countries with six digits, and an old number of a small town.
    for (full, country, short) in [
        ("+298 123456", "298", "123456"),
        (concat!("+49", " 89 12345"), "49", "089 12345"),
        ("+683 4001", "683", "4001"),
    ] {
        let asked = json!({"tel": [full], "country": country});
        let sure = party(&asked, "tel", short);
        assert!(sure >= POSSIBLE, "asked {full}, stored {short}: {sure:?}");
        let asked = json!({"tel": [short], "country": country});
        let sure = party(&asked, "tel", full);
        assert!(sure >= POSSIBLE, "asked {short}, stored {full}: {sure:?}");
    }
    let text = json!({"subject": "call 089 12345 today", "parties": []});
    let asked = person(&json!({"tel": [concat!("+49", " 89 12345")]}));
    assert_eq!(look(&asked, &text).sure(), Some(Sure::Mentioned), "in text");
}

#[test]
fn another_number_is_not_the_person() {
    let asked = json!({"tel": ["+15555550101"], "country": "1"});
    for other in [
        "+15555550102",
        "+12125550101",
        concat!("+44", "5555550102"),
        "555-0102",
        "0101",
        "101",
        "anonymous",
        "",
        "+",
    ] {
        assert_eq!(party(&asked, "tel", other), None, "{other:?}");
    }
}

#[test]
fn an_extension_is_only_possibly_the_person() {
    let asked = json!({"tel": ["204"]});
    assert_eq!(
        party(&asked, "sip", "sip:204@pbx.example.com"),
        POSSIBLE,
        "the extension"
    );
    assert_eq!(
        party(&asked, "sip", "sip:2041@pbx.example.com"),
        None,
        "another"
    );
    let said = json!({"subject": "room 204", "parties": []});
    assert_eq!(
        look(&person(&asked), &said).sure(),
        None,
        "not looked for in text"
    );
}

#[test]
fn an_address_is_found_whatever_its_letters_and_scheme() {
    let asked = json!({"mailto": ["Caller@Example.com"], "sip": ["sip:bob@example.com"]});
    for (name, value, sure) in [
        ("mailto", "mailto:caller@example.com", CERTAIN),
        ("mailto", "CALLER@EXAMPLE.COM?subject=x", CERTAIN),
        ("mailto", "caller+shop@example.com", POSSIBLE),
        ("name", "Caller <caller@example.com>", POSSIBLE),
        ("sip", "sip:Bob@example.com:5061;transport=tls", CERTAIN),
        ("sip", "sip:bob@other.example.net", POSSIBLE),
        ("mailto", "other@example.com", None),
        ("mailto", "caller@example.org", None),
        ("sip", "sip:bobby@example.com", None),
        ("sip", "sip:bob:secret@example.com", CERTAIN),
    ] {
        assert_eq!(party(&asked, name, value), sure, "{value}");
    }
}

#[test]
fn a_name_alone_is_never_certain() {
    let asked = json!({"name": ["Caller Example"]});
    for (value, sure) in [
        ("caller  EXAMPLE", POSSIBLE),
        ("Example, Caller", POSSIBLE),
        ("Dr. Caller Q. Example", POSSIBLE),
        ("Caller Examples", None),
        ("Caller", None),
    ] {
        assert_eq!(party(&asked, "name", value), sure, "{value}");
    }
}

#[test]
fn a_name_is_one_however_its_letters_are_written() {
    let asked = json!({"name": ["Ren\u{e9} O'Brien"]});
    let stored = "O\u{2019}Brien, Rene\u{301}";
    assert_eq!(party(&asked, "name", stored), POSSIBLE, "as a party");
    let text = json!({"subject": "for Rene\u{301} O\u{2019}Brien", "parties": []});
    assert_eq!(
        look(&person(&asked), &text).sure(),
        Some(Sure::Mentioned),
        "in text"
    );
}

#[test]
fn a_did_is_compared_letter_by_letter() {
    let asked = json!({"did": ["did:example:AbC"]});
    assert_eq!(
        party(&asked, "did", "did:example:AbC#key-1"),
        CERTAIN,
        "the DID"
    );
    assert_eq!(party(&asked, "did", "did:example:abc"), None, "another");
}

#[test]
fn a_party_says_its_place_and_what_it_was_found_by() {
    let asked = json!({"tel": ["+15555550101"], "name": ["Caller Example"]});
    let vcon = json!({"parties": [
        {"name": "Agent"},
        {"name": "Caller Example", "tel": "+15555550101"},
        {"meta": {"note": "call 555-555-0101 back"}},
    ]});
    let seen = look(&person(&asked), &vcon);
    let found: Vec<_> = seen
        .parties
        .iter()
        .map(|p| (p.party, p.sure, p.by.clone()))
        .collect();
    assert_eq!(
        found,
        [
            (1, Sure::Certain, vec!["name", "tel"]),
            (2, Sure::Possible, vec!["other"])
        ],
        "the surest match counts, and a member of an extension is looked into"
    );
}

#[test]
fn a_mention_outside_the_parties_says_where() {
    // "INVITE sip:+15555550101@example.com", as base64url.
    let trace = "SU5WSVRFIHNpcDorMTU1NTU1NTAxMDFAZXhhbXBsZS5jb20";
    let vcon = json!({
        "subject": "Call back 555 555 0101 on Monday",
        "parties": [{"name": "Agent"}],
        "dialog": [
            {"type": "text", "encoding": "none", "body": "nothing"},
            {"type": "text", "encoding": "none", "body": "my number is (555) 555-0101."},
        ],
        "analysis": [
            {"type": "transcript", "encoding": "json", "body": "{\"text\": \"mail caller\\u0040example.com\"}"},
            {"type": "transcript", "encoding": "json", "body": {"text": "CALLER EXAMPLE speaking"}},
        ],
        "attachments": [{"purpose": "sip", "encoding": "base64url", "mediatype": "message/sip", "body": trace}],
        "redacted_strings": {"1": {"ref": 1, "orig": "+1 555 555 0101"}},
        "created_at": "2026-10-23T12:00:00Z",
    });
    let asked = json!({
        "tel": ["+15555550101"], "mailto": ["caller@example.com"], "name": ["Caller Example"],
    });
    let seen = look(&person(&asked), &vcon);
    assert!(seen.parties.is_empty(), "no party: {seen:?}");
    assert_eq!(
        Value::Object(seen.mentioned.clone()),
        json!({
            "subject": true, "dialog": [1], "analysis": [0, 1], "attachments": [0],
            "redacted_strings": true,
        }),
        "each place"
    );
    assert_eq!(seen.sure(), Some(Sure::Mentioned), "no more than a mention");
}

#[test]
fn a_mention_that_belongs_to_nobody_is_named_apart() {
    let said = "call +15555550101";
    let parts = |version: Value| {
        json!({
            "vcon": version,
            "sessions": [{"parties": [0]}],
            "parties": [{"name": "Agent"}],
            "analysis": [
                {"type": "summary", "dialog": [0], "encoding": "none", "body": said},
                {"type": "summary", "dialog": [], "encoding": "none", "body": said},
                {"type": "summary", "sessions": [0], "encoding": "none", "body": said},
                {"type": "summary", "encoding": "none", "body": "nobody is named"},
            ],
            "attachments": [
                {"purpose": "tags", "encoding": "json", "body": [said]},
                {"purpose": "tags", "party": 0, "encoding": "json", "body": [said]},
                {"purpose": "tags", "session": 0, "encoding": "json", "body": [said]},
                {"purpose": "tags", "party": [0], "encoding": "json", "body": [said]},
            ],
        })
    };
    // A 0.4.0 vCon has no sessions, so a member of that name ties nothing. One
    // that names no version and has sessions is read as 0.5.0. A list of
    // parties ties nothing either: the erasure reads one index.
    for (version, nobodys) in [
        (
            json!("0.4.0"),
            json!({"analysis": [1, 2], "attachments": [0, 2, 3]}),
        ),
        (
            json!("0.5.0"),
            json!({"analysis": [1], "attachments": [0, 3]}),
        ),
        (Value::Null, json!({"analysis": [1], "attachments": [0, 3]})),
    ] {
        let seen = look(
            &person(&json!({"tel": ["+15555550101"]})),
            &parts(version.clone()),
        );
        assert_eq!(
            Value::Object(seen.mentioned),
            json!({"analysis": [0, 1, 2], "attachments": [0, 1, 2, 3]}),
            "{version}: each mention"
        );
        assert_eq!(Value::Object(seen.not_attributed), nobodys, "{version}");
    }
}

/// Every form in which a vCon can carry a text is read, or counted.
#[test]
fn the_person_is_found_in_what_is_written_in_another_way() {
    let coded = |text: &str| crate::masked::FORGIVING.encode(text);
    let inner = json!({"parties": [{"tel": "+15555550101"}]}).to_string();
    let long = format!("the caller is +15555550101 {}", "and so on ".repeat(9));
    for (why, vcon) in [
        (
            "a party that is a text",
            json!({"parties": ["+15555550101"]}),
        ),
        (
            "parties that are no array",
            json!({"parties": {"a": {"tel": "+15555550101"}}}),
        ),
        (
            "a signed token of a party",
            json!({"parties": [{"stir": format!("e30.{}.c2ln", coded(r#"{"orig":{"tn":"15555550101"}}"#))}]}),
        ),
        (
            "the name of a member",
            json!({"parties": [], "tags": {"15555550101": "caller"}}),
        ),
        (
            "a dialog that is no array",
            json!({"parties": [], "dialog": {"body": "+15555550101"}}),
        ),
        (
            "an encoding in capitals",
            json!({"parties": [], "attachments": [{"encoding": "Base64URL", "body": coded("+15555550101")}]}),
        ),
        (
            "base64 in its first alphabet",
            json!({"parties": [], "attachments": [{"encoding": "base64",
                "body": super::PLAIN.encode("\u{fb}\u{ff}\u{3e}??>> +15555550101")}]}),
        ),
        (
            "no encoding",
            json!({"parties": [], "attachments": [{"body": coded(&long)}]}),
        ),
        (
            "a signed vCon in an attachment",
            json!({"parties": [], "attachments": [{"encoding": "json",
                "body": {"payload": coded(&inner), "signatures": [{}]}}]}),
        ),
        (
            "JSON in base64url",
            json!({"parties": [], "attachments": [{"encoding": "base64url",
                "body": coded(r#"{"t": "\u002b15555550101"}"#)}]}),
        ),
    ] {
        let seen = look(&person(&json!({"tel": ["+15555550101"]})), &vcon);
        assert!(seen.sure().is_some(), "{why}");
    }
}

#[test]
fn what_cannot_be_read_as_text_is_counted_wherever_it_is() {
    let mail = "Content-Type: text/plain\r\nContent-Transfer-Encoding: base64\r\n\r\nKzE1NQ==";
    for (why, vcon, sound, files) in [
        (
            "a voicemail in an attachment",
            json!({"attachments": [{"mediatype": "audio/wav", "encoding": "base64url", "body": "UklG"}]}),
            1,
            0,
        ),
        (
            "a mail with a coded part",
            json!({"dialog": [{"encoding": "none", "body": mail}]}),
            0,
            1,
        ),
        (
            "an encrypted vCon in an attachment",
            json!({"attachments": [{"encoding": "json", "body": {"ciphertext": "x"}}]}),
            0,
            1,
        ),
        (
            "a picture with no encoding",
            json!({"attachments": [{"body": "_9j_".repeat(20)}]}),
            0,
            1,
        ),
        ("a broken token", json!({"parties": [{"stir": "x"}]}), 0, 1),
        // What is behind a mention is counted too.
        (
            "a picture beside the number",
            json!({"attachments": [{"note": "+15555550101", "mediatype": "image/png",
                "encoding": "base64url", "body": "iVBORw"}]}),
            0,
            1,
        ),
    ] {
        let seen = look(&person(&json!({"tel": ["+15555550101"]})), &vcon);
        assert_eq!(
            (seen.recordings_without_text, seen.files),
            (sound, files),
            "{why}"
        );
    }
}

#[test]
fn of_very_many_parties_a_hundred_are_named_and_the_rest_counted() {
    let mut parties = vec![json!({"tel": "555-0101"}); 150];
    parties[149] = json!({"tel": "+15555550101"});
    let seen = look(
        &person(&json!({"tel": ["+15555550101"]})),
        &json!({"parties": parties}),
    );
    assert_eq!(
        (seen.parties.len(), seen.more_parties),
        (100, 50),
        "named, more"
    );
    assert_eq!(seen.sure(), CERTAIN, "the surest of all");
}

#[test]
fn a_run_keeps_its_turn_until_it_ends_or_its_client_is_gone() {
    let (turns, now) = (Turns::default(), Instant::now());
    let tenants: Vec<TenantId> = (0..3).map(|n| TenantId([n; 16])).collect();
    let (key, other) = (KeyId([1; 8]), KeyId([2; 8]));
    let mut first = turns.take(key, tenants[0], now).expect("the first");
    let second = turns.take(key, tenants[1], now).expect("the second");
    assert!(turns.take(key, tenants[2], now).is_none(), "both are taken");
    assert!(
        turns.take(key, tenants[0], now).is_none(),
        "one call at a time"
    );
    first.goes_on();
    drop(first);
    assert!(
        turns.take(key, tenants[2], now).is_none(),
        "between two calls too"
    );
    assert!(
        turns.take(other, tenants[0], now).is_none(),
        "another run of the tenant"
    );
    drop(
        turns
            .take(key, tenants[0], now)
            .expect("its next call, the last"),
    );
    let third = turns.take(key, tenants[2], now).expect("the turn is free");
    drop((second, third));
    let mut gone = turns.take(key, tenants[0], now).expect("again");
    gone.goes_on();
    drop(gone);
    let later = Instant::now() + std::time::Duration::from_secs(11);
    assert!(
        turns.take(other, tenants[0], later).is_some(),
        "it did not come back"
    );
}

#[test]
fn what_holds_no_text_is_counted() {
    let vcon = json!({
        "parties": [],
        "dialog": [
            {"type": "recording", "mediatype": "audio/ogg", "encoding": "base64url", "body": "T2dn"},
            {"type": "recording", "mediatype": "audio/ogg", "encoding": "base64url", "body": "T2dn"},
            {"type": "recording", "mediatype": "audio/x-wav", "url": "https://media.example.com/a"},
            {"type": "recording"},
        ],
        "analysis": [{"type": "wtf_transcription", "dialog": 1, "encoding": "json", "body": {}}],
        "attachments": [{"mediatype": "image/png", "encoding": "base64url", "body": "iVBORw"}],
    });
    let seen = look(&person(&json!({"tel": ["+15555550101"]})), &vcon);
    assert_eq!(
        seen.recordings_without_text, 2,
        "the first and the one at a url"
    );
    assert_eq!(seen.elsewhere, 1, "held at a url");
    assert_eq!(seen.files, 1, "the picture");
    assert_eq!(seen.sure(), None, "nobody");
}

#[test]
fn a_person_that_cannot_be_read_is_refused() {
    let many: Vec<String> = (0..101).map(|n| format!("+1555555{n:04}")).collect();
    for asked in [
        json!({}),
        json!({"tel": []}),
        json!({"tel": "+15555550101"}),
        json!({"tel": ["+15555550101", "call me"]}),
        json!({"mailto": ["nobody"]}),
        json!({"name": [" , "]}),
        json!({"did": ["example"]}),
        json!({"tel": ["+15555550101"], "country": "US"}),
        json!({"tel": ["+15555550101"], "email": ["a@example.com"]}),
        json!({"tel": many}),
        json!([]),
    ] {
        assert!(Person::from_json(&asked).is_err(), "{asked}");
    }
}

#[test]
fn the_same_person_asked_again_is_the_same_text_and_never_shown() {
    let one = person(&json!({"tel": ["+15555550101", "+15555550102"], "country": "+1"}));
    let two = person(&json!({"country": "1", "tel": ["+15555550102", "+15555550101"]}));
    assert_eq!(one.asked(), two.asked(), "the order does not matter");
    let three = person(&json!({"tel": ["(555) 555-0101", "001 555 555 0102"], "country": "1"}));
    assert_eq!(one.asked(), three.asked(), "nor does the writing");
    assert_eq!(format!("{one:?}"), "Person", "a log shows nobody");
}
