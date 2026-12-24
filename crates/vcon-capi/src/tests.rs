// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The functions called as C calls them, by pointer. Miri runs these too
//! (.github/workflows/sanitizers.yml), so each is small.

use std::ffi::{CStr, c_char, c_int};
use std::ptr;

use crate::border::{self, Failure};
use crate::{
    VCON_ALLOW_UNLISTED_MEMBERS, VCON_ALLOW_UNVERSIONED, VCON_BAD_CALL, VCON_INTERNAL,
    VCON_INVALID, VCON_OK, VCON_USAGE, vcon_buf, vcon_build, vcon_call, vcon_check,
    vcon_check_opts, vcon_error, vcon_free, vcon_make_uuid, vcon_party, vcon_str, vcon_version,
};

const NONE: vcon_str = vcon_str {
    s: ptr::null(),
    len: 0,
};
const NOTHING: vcon_buf = vcon_buf {
    data: ptr::null_mut(),
    len: 0,
};
const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const SHA512: [u8; 64] = [7; 64];

fn text(given: &str) -> vcon_str {
    raw(given.as_bytes())
}

fn raw(given: &[u8]) -> vcon_str {
    vcon_str {
        s: given.as_ptr().cast(),
        len: given.len(),
    }
}

fn error() -> vcon_error {
    vcon_error {
        size: size_of::<vcon_error>(),
        cut: 9,
        kind: [1; 32],
        rule: [1; 48],
        at: [1; 128],
        text: [1; 256],
    }
}

fn read(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars.iter().map(|c| c.to_ne_bytes()[0]).collect();
    CStr::from_bytes_until_nul(&bytes)
        .expect("a NUL in the member")
        .to_str()
        .expect("UTF-8")
        .to_owned()
}

/// The bytes of `buf`, which is freed.
fn taken(mut buf: vcon_buf) -> Vec<u8> {
    assert!(!buf.data.is_null(), "a buffer was given");
    // SAFETY: the library gave this pointer and this length.
    let bytes = unsafe { std::slice::from_raw_parts(buf.data.cast::<u8>(), buf.len) }.to_vec();
    // SAFETY: the library's own buffer.
    unsafe { vcon_free(&raw mut buf) };
    assert!(buf.data.is_null() && buf.len == 0, "vcon_free empties it");
    // SAFETY: an empty buffer.
    unsafe { vcon_free(&raw mut buf) };
    bytes
}

fn parties() -> [vcon_party; 2] {
    [
        vcon_party {
            sip: text("sip:alice@example.com"),
            tel: NONE,
            name: text("Alice"),
        },
        vcon_party {
            sip: NONE,
            tel: text("tel:+12025550142"),
            name: NONE,
        },
    ]
}

fn call(parties: &[vcon_party]) -> vcon_call {
    vcon_call {
        size: size_of::<vcon_call>(),
        uuid: text(UUID),
        created_ms: 1_792_843_260_000,
        start_ms: 1_792_843_200_250,
        duration_ms: 42_500,
        parties: parties.as_ptr(),
        n_parties: parties.len(),
        subject: NONE,
        disposition: NONE,
        recording_url: NONE,
        recording_type: NONE,
        recording_sha512: NONE,
        gzip: 0,
    }
}

fn built(call: &vcon_call) -> Vec<u8> {
    let (mut out, mut why) = (NOTHING, error());
    // SAFETY: each pointer is to a value of this function.
    let result = unsafe { vcon_build(call, &raw mut out, &raw mut why) };
    assert_eq!(result, VCON_OK, "built: {}", read(&why.text));
    assert_eq!(why.cut, 9, "VCON_OK leaves the error as it was");
    taken(out)
}

/// The result, the kind, the place and the text of a call that is refused.
fn refused(call: &vcon_call) -> (c_int, String, String, String) {
    let mut out = vcon_buf {
        data: ptr::dangling_mut(),
        len: 3,
    };
    let mut why = error();
    // SAFETY: each pointer is to a value of this function; what `out` holds
    // is overwritten and never read.
    let result = unsafe { vcon_build(call, &raw mut out, &raw mut why) };
    assert!(
        out.data.is_null() && out.len == 0,
        "a failure leaves no buffer"
    );
    assert_eq!(why.size, size_of::<vcon_error>(), "the size stays");
    assert_eq!(why.cut, 0, "nothing was cut");
    assert_eq!(read(&why.rule), "", "a build names no rule");
    (result, read(&why.kind), read(&why.at), read(&why.text))
}

fn check(body: &[u8], opts: *const vcon_check_opts) -> (c_int, vcon_error, vcon_buf) {
    let (mut warnings, mut why) = (NOTHING, error());
    // SAFETY: each pointer is to a value of this function or of the caller.
    let result = unsafe {
        vcon_check(
            opts,
            body.as_ptr().cast(),
            body.len(),
            &raw mut warnings,
            &raw mut why,
        )
    };
    (result, why, warnings)
}

fn opts() -> vcon_check_opts {
    vcon_check_opts {
        size: size_of::<vcon_check_opts>(),
        allow: 0,
        max_inflated: 0,
        content_type: NONE,
        supported: ptr::null(),
        n_supported: 0,
    }
}

#[test]
fn an_answered_call_has_a_session_and_no_dialog() {
    let parties = parties();
    let mut call = call(&parties);
    call.subject = text("A \"test\" call");
    assert_eq!(
        String::from_utf8(built(&call)).expect("UTF-8"),
        r#"{"vcon":"0.5.0","uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46","created_at":"2026-10-24T12:01:00Z","subject":"A \"test\" call","sessions":[{"start":"2026-10-24T12:00:00.25Z","duration":42.5,"parties":[0,1]}],"parties":[{"sip":"sip:alice@example.com","name":"Alice"},{"tel":"tel:+12025550142"}],"dialog":[],"analysis":[],"attachments":[]}"#,
        "the whole vCon"
    );
}

#[test]
fn a_recording_is_a_dialog_by_url_and_hash() {
    let parties = parties();
    let mut call = call(&parties);
    call.recording_url = text("https://example.com/a.wav");
    call.recording_type = text("audio/x-wav");
    call.recording_sha512 = raw(&SHA512);
    let json: serde_json::Value = serde_json::from_slice(&built(&call)).expect("JSON");
    let hash =
        "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBw";
    assert_eq!(
        json["dialog"],
        serde_json::json!([{
            "type": "recording",
            "start": "2026-10-24T12:00:00.25Z",
            "parties": [0, 1],
            "mediatype": "audio/x-wav",
            "url": "https://example.com/a.wav",
            "content_hash": format!("sha512-{hash}"),
        }]),
        "one recording"
    );
    assert_eq!(
        json["sessions"][0]["dialog"],
        serde_json::json!([0]),
        "the session names it"
    );
}

#[test]
fn a_call_not_answered_is_an_incomplete_dialog() {
    let parties = parties();
    let mut call = call(&parties);
    call.duration_ms = -1;
    for word in [
        "no-answer",
        "congestion",
        "failed",
        "busy",
        "hung-up",
        "voicemail-no-message",
    ] {
        call.disposition = text(word);
        let json: serde_json::Value = serde_json::from_slice(&built(&call)).expect("JSON");
        assert_eq!(json["dialog"][0]["type"], "incomplete", "{word}");
        assert_eq!(json["dialog"][0]["disposition"], word, "as given");
        assert!(
            json["sessions"][0].get("duration").is_none(),
            "it had no length"
        );
    }
}

#[test]
fn a_whole_number_of_seconds_has_no_fraction() {
    let parties = parties();
    let mut call = call(&parties);
    for (ms, seconds) in [(0, "0"), (3000, "3"), (1, "0.001"), (61_001, "61.001")] {
        call.duration_ms = ms;
        let json = String::from_utf8(built(&call)).expect("UTF-8");
        assert!(
            json.contains(&format!("\"duration\":{seconds},")),
            "{ms} ms is {seconds} s: {json}"
        );
    }
}

#[test]
fn gzip_is_asked_for() {
    let parties = parties();
    let mut call = call(&parties);
    call.gzip = 1;
    let bytes = built(&call);
    assert_eq!(bytes[..2], [0x1f, 0x8b], "a gzip file");
    let mut opts = opts();
    opts.content_type = text("application/vcon+gzip");
    let (result, _, warnings) = check(&bytes, &raw const opts);
    assert_eq!(result, VCON_OK, "it reads back");
    taken(warnings);
    opts.max_inflated = 20;
    let (result, why, _) = check(&bytes, &raw const opts);
    assert_eq!(
        (result, read(&why.kind).as_str()),
        (VCON_INVALID, "too-large"),
        "and not within 20 bytes"
    );
}

#[test]
fn each_wrong_value_of_a_call_is_named() {
    type Spoil = fn(&mut vcon_call);
    let cases: [(Spoil, &str, &str, &str); 21] = [
        (|c| c.uuid = NONE, "missing-uuid", "/uuid", "not given"),
        (|c| c.uuid = text("x"), "bad-uuid", "/uuid", "RFC 9562"),
        (
            |c| c.created_ms = 0,
            "bad-date",
            "/created_at",
            "created_ms",
        ),
        (
            |c| c.created_ms = i64::MAX,
            "bad-date",
            "/created_at",
            "9999",
        ),
        (
            |c| c.start_ms = 0,
            "bad-date",
            "/sessions/0/start",
            "start_ms",
        ),
        (
            |c| c.start_ms = -5,
            "bad-date",
            "/sessions/0/start",
            "start_ms",
        ),
        (
            |c| c.duration_ms = -2,
            "bad-session",
            "/sessions/0/duration",
            "duration_ms",
        ),
        (
            |c| c.duration_ms = i64::MAX / 1000 * 1000,
            "bad-session",
            "/sessions/0/duration",
            "duration_ms",
        ),
        (|c| c.n_parties = 0, "bad-party", "/parties", "no party"),
        (
            |c| c.disposition = text("busy"),
            "bad-dialog",
            "/dialog/0/disposition",
            "answered",
        ),
        (
            |c| c.duration_ms = -1,
            "bad-dialog",
            "/dialog/0/disposition",
            "needs",
        ),
        (
            |c| {
                c.duration_ms = -1;
                c.disposition = text("asleep");
            },
            "bad-dialog",
            "/dialog/0/disposition",
            "voicemail-no-message",
        ),
        (
            |c| {
                c.duration_ms = -1;
                c.disposition = text("busy");
                c.recording_url = text("https://example.com/a");
            },
            "bad-dialog",
            "/dialog/0/url",
            "no recording",
        ),
        (
            |c| {
                c.duration_ms = -1;
                c.disposition = text("busy");
                c.recording_type = text("audio/ogg");
            },
            "bad-content",
            "/dialog/0/url",
            "need a recording_url",
        ),
        (
            |c| c.recording_sha512 = raw(&SHA512),
            "bad-content",
            "/dialog/0/url",
            "need a recording_url",
        ),
        (
            |c| c.recording_type = text("audio/ogg"),
            "bad-content",
            "/dialog/0/url",
            "need a recording_url",
        ),
        (
            |c| c.recording_url = text("https://example.com/a"),
            "bad-content",
            "/dialog/0/content_hash",
            "64 bytes",
        ),
        (
            |c| {
                c.recording_url = text("https://example.com/a");
                c.recording_sha512 = raw(&SHA512[1..]);
            },
            "bad-content",
            "/dialog/0/content_hash",
            "64 bytes",
        ),
        (
            |c| {
                c.recording_url = text("http://example.com/a");
                c.recording_sha512 = raw(&SHA512);
            },
            "bad-content",
            "/dialog/0/url",
            "https",
        ),
        (
            |c| {
                c.recording_url = text("https://");
                c.recording_sha512 = raw(&SHA512);
            },
            "bad-content",
            "/dialog/0/url",
            "https",
        ),
        (
            |c| {
                c.recording_url = text("https://example.com/a");
                c.recording_sha512 = raw(&SHA512);
                c.recording_type = text("wav");
            },
            "bad-mediatype",
            "/dialog/0/mediatype",
            "subtype",
        ),
    ];
    let parties = parties();
    for (i, (spoil, kind, at, says)) in cases.into_iter().enumerate() {
        let mut call = call(&parties);
        spoil(&mut call);
        let found = refused(&call);
        assert_eq!(
            (found.0, found.1.as_str(), found.2.as_str()),
            (VCON_BAD_CALL, kind, at),
            "case {i}: {}",
            found.3
        );
        assert!(found.3.contains(says), "case {i}: {}", found.3);
    }
}

#[test]
fn a_party_of_nothing_is_named_by_its_place() {
    let mut parties = parties();
    parties[1] = vcon_party {
        sip: NONE,
        tel: text(""),
        name: NONE,
    };
    let (result, kind, at, _) = refused(&call(&parties));
    assert_eq!(
        (result, kind.as_str(), at.as_str()),
        (VCON_BAD_CALL, "bad-party", "/parties/1"),
        "a length of 0 is not given"
    );
}

#[test]
fn a_name_alone_makes_a_party() {
    let mut parties = parties();
    parties[1] = vcon_party {
        sip: NONE,
        tel: NONE,
        name: text("Bob"),
    };
    let json = String::from_utf8(built(&call(&parties))).expect("UTF-8");
    assert!(json.contains(r#"{"name":"Bob"}"#), "{json}");
}

#[test]
fn a_wrong_use_of_build_is_named() {
    type Spoil = fn(&mut vcon_call);
    let cases: [(Spoil, &str); 10] = [
        (|c| c.size -= 1, "size of call"),
        (|c| c.size += 8, "size of call"),
        (|c| c.size = 0, "size of call"),
        (|c| c.parties = ptr::null(), "parties is NULL"),
        (|c| c.n_parties = usize::MAX / 2, "length of parties"),
        (|c| c.subject = raw(b"\xff"), "subject is not UTF-8"),
        (|c| c.disposition = raw(b"\xc3"), "disposition is not UTF-8"),
        (
            |c| c.recording_url = raw(b"\xff"),
            "recording_url is not UTF-8",
        ),
        (
            |c| c.recording_type = raw(b"\xff"),
            "recording_type is not UTF-8",
        ),
        (
            |c| {
                c.recording_sha512 = vcon_str {
                    s: ptr::null(),
                    len: 64,
                }
            },
            "recording_sha512 is NULL",
        ),
    ];
    let given = parties();
    for (i, (spoil, says)) in cases.into_iter().enumerate() {
        let mut call = call(&given);
        spoil(&mut call);
        let (result, kind, _, text) = refused(&call);
        assert_eq!(
            (result, kind.as_str()),
            (VCON_USAGE, "usage"),
            "case {i}: {text}"
        );
        assert!(text.contains(says), "case {i}: {text}");
    }
    for member in 0..3 {
        let mut given = given;
        let party = &mut given[1];
        *[&mut party.sip, &mut party.tel, &mut party.name][member] = raw(b"a\xffb");
        let (result, _, _, text) = refused(&call(&given));
        assert_eq!(result, VCON_USAGE, "{text}");
        let name = ["the sip", "the tel", "the name"][member];
        assert!(text.starts_with(name), "{name}: {text}");
    }
}

#[test]
fn build_without_a_call_or_an_out_is_refused() {
    let (mut out, mut why) = (NOTHING, error());
    // SAFETY: NULL is what is tested; the others are of this function.
    let result = unsafe { vcon_build(ptr::null(), &raw mut out, &raw mut why) };
    assert_eq!(
        (result, read(&why.text).as_str()),
        (VCON_USAGE, "call is NULL"),
        "no call"
    );
    let parties = parties();
    let call = call(&parties);
    // SAFETY: as above.
    let result = unsafe { vcon_build(&raw const call, ptr::null_mut(), &raw mut why) };
    assert_eq!(
        (result, read(&why.text).as_str()),
        (VCON_USAGE, "out is NULL"),
        "no out"
    );
}

#[test]
fn the_error_may_be_null_and_must_have_its_size() {
    // SAFETY: a body of 2 bytes, and NULL for the rest.
    let result = unsafe {
        vcon_check(
            ptr::null(),
            b"{}".as_ptr().cast(),
            2,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    assert_eq!(result, VCON_INVALID, "the result says it alone");
    for size in [0, size_of::<vcon_error>() - 1, size_of::<vcon_error>() + 8] {
        let mut why = error();
        why.size = size;
        // SAFETY: as above, and an error of this function.
        let result = unsafe {
            vcon_check(
                ptr::null(),
                b"{}".as_ptr().cast(),
                2,
                ptr::null_mut(),
                &raw mut why,
            )
        };
        assert_eq!(result, VCON_USAGE, "size {size}");
        assert_eq!((why.cut, why.kind[0]), (9, 1), "nothing is written to it");
    }
}

#[test]
fn only_the_size_of_an_error_is_read() {
    let mut why = std::mem::MaybeUninit::<vcon_error>::uninit();
    // SAFETY: the memory is of this function.
    unsafe {
        why.as_mut_ptr()
            .cast::<usize>()
            .write(size_of::<vcon_error>())
    };
    // SAFETY: a body of 2 bytes, and an error with its size set.
    let result = unsafe {
        vcon_check(
            ptr::null(),
            b"[]".as_ptr().cast(),
            2,
            ptr::null_mut(),
            why.as_mut_ptr(),
        )
    };
    assert_eq!(result, VCON_INVALID, "an array is no vCon");
    // SAFETY: a failure writes every member.
    let why = unsafe { why.assume_init() };
    assert_eq!(read(&why.kind), "not-json", "written");
}

#[test]
fn a_broken_rule_is_named_with_its_place_and_words() {
    let body = format!(
        r#"{{"vcon":"0.5.0","uuid":"{UUID}","created_at":"2026-10-23T12:00:00Z","parties":[{{"tel":"tel:+12025550142"}}],"sessions":[{{"parties":[0]}}],"events":[{{"type":"join","time":"2026-10-23T12:00:00Z","sessions":0}}]}}"#
    );
    let (result, why, warnings) = check(body.as_bytes(), ptr::null());
    assert_eq!(result, VCON_INVALID, "a join event names its party");
    assert!(warnings.data.is_null(), "a refusal has no warnings");
    assert_eq!(
        [read(&why.kind), read(&why.rule), read(&why.at)],
        ["bad-event", "4.3.4-party", "/events/0/party"],
        "the server's words"
    );
    assert!(
        read(&why.text).starts_with("party is present"),
        "the rule's sentence"
    );
    assert_eq!(why.cut, 0, "whole");
}

#[test]
fn a_refusal_without_a_rule_has_its_title() {
    let (result, why, _) = check(b"[]", ptr::null());
    assert_eq!(result, VCON_INVALID, "not an object");
    assert_eq!(
        [
            read(&why.kind),
            read(&why.rule),
            read(&why.at),
            read(&why.text)
        ],
        ["not-json", "", "", "The body is not one JSON object"],
        "the server's words"
    );
}

fn unversioned() -> String {
    format!(
        r#"{{"uuid":"{UUID}","created_at":"2026-10-23T12:00:00Z","parties":[{{"tel":"tel:+12025550142"}}]}}"#
    )
}

#[test]
fn a_rule_is_relaxed_by_its_own_flag_only() {
    let unlisted = unversioned().replace(r#"{"uuid"#, r#"{"vcon":"0.5.0","colour":"blue","uuid"#);
    let cases = [
        (unversioned(), VCON_ALLOW_UNVERSIONED, "4.1.1-present"),
        (unlisted, VCON_ALLOW_UNLISTED_MEMBERS, "4.1.3-members"),
    ];
    for (body, flag, rule) in cases {
        for allow in 0..4 {
            let mut opts = opts();
            opts.allow = allow;
            let (result, why, warnings) = check(body.as_bytes(), &raw const opts);
            if allow & flag == 0 {
                assert_eq!(
                    (result, read(&why.rule).as_str()),
                    (VCON_INVALID, rule),
                    "{allow}"
                );
            } else {
                assert_eq!(result, VCON_OK, "{rule} is relaxed by {allow}");
                taken(warnings);
            }
        }
    }
    let mut opts = opts();
    opts.allow = 4;
    let (result, why, _) = check(unversioned().as_bytes(), &raw const opts);
    assert_eq!(
        (result, read(&why.kind).as_str()),
        (VCON_USAGE, "usage"),
        "an unknown flag"
    );
}

#[test]
fn a_critical_extension_is_taken_when_supported() {
    let body = unversioned().replace(
        r#"{"uuid"#,
        r#"{"vcon":"0.5.0","extensions":["one","two"],"critical":["one","two"],"uuid"#,
    );
    let names = [text("two"), text("one")];
    let mut opts = opts();
    opts.supported = names.as_ptr();
    opts.n_supported = 1;
    let (result, why, _) = check(body.as_bytes(), &raw const opts);
    assert_eq!(
        (result, read(&why.kind).as_str()),
        (VCON_INVALID, "unsupported-extension"),
        "one of two"
    );
    opts.n_supported = 2;
    let (result, _, warnings) = check(body.as_bytes(), &raw const opts);
    assert_eq!(result, VCON_OK, "both");
    taken(warnings);
}

#[test]
fn the_media_type_is_heard() {
    let mut opts = opts();
    opts.content_type = text("application/vcon+gzip");
    let (result, why, _) = check(b"{}", &raw const opts);
    assert_eq!(
        (result, read(&why.kind).as_str()),
        (VCON_INVALID, "bad-gzip"),
        "a body that is said to be gzip and is not"
    );
}

#[test]
fn a_wrong_use_of_check_is_named() {
    type Spoil = fn(&mut vcon_check_opts);
    static EMPTY: usize = 0;
    let cases: [(Spoil, &str); 6] = [
        (|o| o.size -= 8, "size of opts"),
        (|o| o.size += 8, "size of opts"),
        (
            |o| o.content_type = raw(b"\xff"),
            "content_type is not UTF-8",
        ),
        (|o| o.n_supported = 1, "supported is NULL"),
        (
            |o| {
                o.supported = ptr::dangling();
                o.n_supported = usize::MAX;
            },
            "length of supported",
        ),
        (
            |o| {
                o.content_type = vcon_str {
                    s: (&raw const EMPTY).cast(),
                    len: usize::MAX,
                }
            },
            "length of content_type",
        ),
    ];
    for (i, (spoil, says)) in cases.into_iter().enumerate() {
        let mut opts = opts();
        spoil(&mut opts);
        let (result, why, _) = check(b"{}", &raw const opts);
        let text = read(&why.text);
        assert_eq!(result, VCON_USAGE, "case {i}: {text}");
        assert!(text.contains(says), "case {i}: {text}");
    }
    for (name, says) in [(text(""), "is empty"), (raw(b"\xff"), "not UTF-8")] {
        let mut opts = opts();
        opts.supported = &raw const name;
        opts.n_supported = 1;
        let (result, why, _) = check(b"{}", &raw const opts);
        assert_eq!(result, VCON_USAGE, "a name that {says}");
        assert!(read(&why.text).contains(says), "{says}");
    }
    let mut why = error();
    // SAFETY: NULL is what is tested.
    let result = unsafe { vcon_check(ptr::null(), ptr::null(), 0, ptr::null_mut(), &raw mut why) };
    assert_eq!(
        (result, read(&why.text).as_str()),
        (VCON_USAGE, "body is NULL"),
        "no body"
    );
    let (result, why, _) = check(b"", ptr::null());
    assert_eq!(
        (result, read(&why.kind).as_str()),
        (VCON_INVALID, "not-json"),
        "an empty body"
    );
}

#[test]
fn warnings_are_an_array_that_can_be_empty() {
    let body = unversioned().replace(r#"{"uuid"#, r#"{"vcon":"0.5.0","uuid"#);
    let (_, _, warnings) = check(body.as_bytes(), ptr::null());
    assert_eq!(taken(warnings), b"[]", "nothing to say");
    let body = body.replace(r#"{"tel""#, r#"{"name":"Alice","tel""#);
    let (result, _, warnings) = check(body.as_bytes(), ptr::null());
    assert_eq!(result, VCON_OK, "a warning is no refusal");
    let found: serde_json::Value = serde_json::from_slice(&taken(warnings)).expect("JSON");
    assert_eq!(
        found,
        serde_json::json!([{
            "rule": "4.4.7-should-validation",
            "kind": "bad-party",
            "at": "/parties/0/validation",
            "text": "validation SHOULD be provided when name is.",
        }]),
        "each with its four members"
    );
}

#[test]
fn a_uuid_is_made_of_time_sequence_and_host() {
    let mut out = [1; 37];
    // SAFETY: each pointer is to a value of this function.
    let made = |ms, seq, host, out: &mut [c_char; 37]| unsafe {
        vcon_make_uuid(ms, seq, host, out.as_mut_ptr())
    };
    let host = text("vcon.example.com");
    assert_eq!(
        made(0x01a0_7da8_c2bb, 0x3e5, host, &mut out),
        VCON_OK,
        "made"
    );
    assert_eq!(
        read(&out),
        "01a07da8-c2bb-83e5-b7dd-b0a177be8d34",
        "the vector of vcon::write"
    );
    assert_eq!(
        made(0x01a0_7da8_c2bb, 0xf3e5, host, &mut out),
        VCON_OK,
        "made"
    );
    assert_eq!(
        read(&out),
        "01a07da8-c2bb-83e5-b7dd-b0a177be8d34",
        "12 bits of seq count"
    );
    for (ms, host) in [
        (1 << 48, host),
        (1, NONE),
        (1, text("")),
        (1, raw(b"\xff")),
        (
            1,
            vcon_str {
                s: ptr::null(),
                len: 4,
            },
        ),
    ] {
        out = [1; 37];
        assert_eq!(made(ms, 0, host, &mut out), VCON_USAGE, "{ms} {host:?}");
        assert!(out.iter().all(|c| *c == 0), "no text is left");
    }
    // SAFETY: NULL is what is tested.
    let result = unsafe { vcon_make_uuid(1, 0, host, ptr::null_mut()) };
    assert_eq!(result, VCON_USAGE, "no out");
}

#[test]
fn free_takes_null() {
    // SAFETY: NULL is allowed.
    unsafe { vcon_free(ptr::null_mut()) };
}

#[test]
fn the_version_is_the_crates() {
    // SAFETY: a static text with a NUL.
    let version = unsafe { CStr::from_ptr(vcon_version()) };
    assert_eq!(
        version.to_str(),
        Ok(env!("CARGO_PKG_VERSION")),
        "as in Cargo.toml"
    );
}

/// Runs `work` as an exported function does, and gives the error.
fn answered(work: impl FnOnce() -> Result<Option<Vec<u8>>, Failure>) -> (c_int, vcon_error) {
    let mut why = error();
    // SAFETY: an error of this function.
    let result = unsafe { border::answer(ptr::null_mut(), &raw mut why, work) };
    (result, why)
}

#[test]
fn a_panic_is_an_internal_failure() {
    let (result, why) = answered(|| panic!("expected by a test"));
    assert_eq!(
        (result, read(&why.kind).as_str()),
        (VCON_INTERNAL, "internal"),
        "caught"
    );
}

#[test]
fn a_long_text_is_cut_at_a_whole_character() {
    let (_, why) = answered(|| Err(border::usage("a".repeat(255))));
    assert_eq!(
        (why.cut, read(&why.text).len()),
        (0, 255),
        "255 bytes and a NUL fit"
    );
    let (_, why) = answered(|| Err(border::usage("é".repeat(128))));
    assert_eq!(why.cut, 1, "256 bytes do not");
    assert_eq!(read(&why.text), "é".repeat(127), "no half of a character");
}

#[test]
fn every_word_of_the_rules_fits_its_member() {
    use vcon::rules::{Kind, Version, advice, rules};
    for version in [Version::V0_4_0, Version::V0_5_0] {
        for rule in rules(version).iter().chain(advice(version)) {
            assert!(rule.id().len() < 48, "{} fits rule[48]", rule.id());
        }
    }
    for kind in Kind::ALL {
        assert!(kind.slug().len() < 32, "{} fits kind[32]", kind.slug());
    }
}
