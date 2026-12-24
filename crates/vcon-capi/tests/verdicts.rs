// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon_check` gives the verdict of `vcon::read`, and takes whatever
//! `vcon_build` writes.

use std::collections::BTreeSet;
use std::ffi::{CStr, c_char, c_int};
use std::path::{Path, PathBuf};
use std::ptr;

use proptest::arbitrary::any;
use proptest::strategy::{Just, Strategy};
use proptest::{collection, option, prop_assert, prop_assert_eq, prop_oneof, proptest};
use vcon::read::{Limits, Rejection, inspect};
use vcon_capi::{
    VCON_INVALID, VCON_OK, vcon_buf, vcon_build, vcon_call, vcon_check, vcon_error, vcon_free,
    vcon_party, vcon_str,
};

fn raw(given: &[u8]) -> vcon_str {
    vcon_str {
        s: given.as_ptr().cast(),
        len: given.len(),
    }
}

fn text(chars: &[c_char]) -> String {
    // SAFETY: a member of a filled vcon_error ends with a NUL.
    let text = unsafe { CStr::from_ptr(chars.as_ptr()) };
    text.to_str().expect("UTF-8").to_owned()
}

fn empty_error() -> vcon_error {
    vcon_error {
        size: size_of::<vcon_error>(),
        cut: 0,
        kind: [0; 32],
        rule: [0; 48],
        at: [0; 128],
        text: [0; 256],
    }
}

fn taken(mut buf: vcon_buf) -> Vec<u8> {
    // SAFETY: the library gave this pointer and length.
    let bytes = unsafe { std::slice::from_raw_parts(buf.data.cast::<u8>(), buf.len) }.to_vec();
    // SAFETY: the library's own buffer.
    unsafe { vcon_free(&raw mut buf) };
    bytes
}

/// What a check says: the warnings as (rule, place), or the refusal as
/// (kind, rule, place).
type Verdict = Result<Vec<(String, String)>, (String, String, String)>;

fn by_c(body: &[u8]) -> Verdict {
    let mut why = empty_error();
    let mut warnings = vcon_buf {
        data: ptr::null_mut(),
        len: 0,
    };
    // SAFETY: each pointer is to a value of this function or of the caller.
    let result: c_int = unsafe {
        vcon_check(
            ptr::null(),
            body.as_ptr().cast(),
            body.len(),
            &raw mut warnings,
            &raw mut why,
        )
    };
    if result != VCON_OK {
        assert_eq!(result, VCON_INVALID, "{}", text(&why.text));
        return Err((text(&why.kind), text(&why.rule), text(&why.at)));
    }
    let found: Vec<serde_json::Value> = serde_json::from_slice(&taken(warnings)).expect("an array");
    let word = |of: &serde_json::Value, name: &str| of[name].as_str().expect(name).to_owned();
    Ok(found
        .iter()
        .map(|warning| (word(warning, "rule"), word(warning, "at")))
        .collect())
}

fn by_rust(body: &[u8]) -> Verdict {
    match inspect(body, None, &Limits::new(16 << 20), &BTreeSet::new()) {
        Ok(found) => Ok(found
            .warnings
            .iter()
            .map(|warning| (warning.rule.to_owned(), warning.at.to_string()))
            .collect()),
        Err(rejection) => {
            let (rule, at) = match &rejection {
                Rejection::Rule(broken) => (broken.rule.to_owned(), broken.at.to_string()),
                _ => Default::default(),
            };
            Err((rejection.slug().to_owned(), rule, at))
        }
    }
}

fn files_under(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files_under(&path, found);
        } else {
            found.push(path);
        }
    }
}

#[test]
fn each_fixture_has_the_same_verdict_through_c() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for dir in ["crates/vcon/tests/fixtures", "conformance", "fuzz/seeds"] {
        files_under(&root.join(dir), &mut files);
    }
    let (mut taken, mut advised, mut refused, mut by_rule) = (0, 0, 0, 0);
    for file in &files {
        let body = std::fs::read(file).expect("a fixture");
        let verdict = by_rust(&body);
        match &verdict {
            Ok(warnings) => {
                taken += 1;
                advised += usize::from(!warnings.is_empty());
            }
            Err((_, rule, _)) => {
                refused += 1;
                by_rule += usize::from(!rule.is_empty());
            }
        }
        assert_eq!(by_c(&body), verdict, "{}", file.display());
    }
    assert!(
        taken > 50 && advised > 10 && refused > 100 && by_rule > 50,
        "the fixtures reach each kind of verdict: {taken} taken, {advised} of them with \
         advice, {refused} refused, {by_rule} of them by a rule"
    );
}

/// A call's texts and numbers, owned.
#[derive(Debug, Clone)]
struct Given {
    created_ms: i64,
    start_ms: i64,
    duration_ms: i64,
    parties: Vec<[String; 3]>,
    subject: String,
    disposition: usize,
    recording: Option<(String, String, Vec<u8>)>,
    gzip: bool,
}

const DISPOSITIONS: [&str; 6] = [
    "no-answer",
    "congestion",
    "failed",
    "busy",
    "hung-up",
    "voicemail-no-message",
];

/// Any time a vCon can hold, up to the end of the year 9999.
fn time() -> impl Strategy<Value = i64> {
    1..=253_402_300_799_999_i64
}

fn given() -> impl Strategy<Value = Given> {
    let party = ("\\PC{1,40}", any::<String>(), any::<String>());
    let party = party.prop_map(|(sip, tel, name)| [sip, tel, name]);
    let recording = (
        any::<String>(),
        "[a-z]{0,8}",
        collection::vec(any::<u8>(), 64),
    );
    let recording = recording.prop_map(|(path, kind, hash)| {
        let kind = if kind.is_empty() {
            kind
        } else {
            format!("audio/{kind}")
        };
        (format!("https://example.com/{path}"), kind, hash)
    });
    (
        (
            time(),
            time(),
            prop_oneof![Just(-1_i64), 0..=9_007_199_254_740_991_000_i64],
        ),
        collection::vec(party, 1..6),
        any::<String>(),
        0..DISPOSITIONS.len(),
        option::of(recording),
        any::<bool>(),
    )
        .prop_map(
            |(times, parties, subject, disposition, recording, gzip)| Given {
                created_ms: times.0,
                start_ms: times.1,
                duration_ms: times.2,
                parties,
                subject,
                disposition,
                recording,
                gzip,
            },
        )
}

fn build(given: &Given) -> (c_int, vcon_buf, vcon_error) {
    let parties: Vec<vcon_party> = given
        .parties
        .iter()
        .map(|[sip, tel, name]| vcon_party {
            sip: raw(sip.as_bytes()),
            tel: raw(tel.as_bytes()),
            name: raw(name.as_bytes()),
        })
        .collect();
    let answered = given.duration_ms != -1;
    let none = raw(b"");
    let (url, kind, hash) = match &given.recording {
        Some((url, kind, hash)) if answered => {
            (raw(url.as_bytes()), raw(kind.as_bytes()), raw(hash))
        }
        _ => (none, none, none),
    };
    let call = vcon_call {
        size: size_of::<vcon_call>(),
        uuid: raw(b"01a07da8-c2bb-83e5-b9a2-279e0d16bc46"),
        created_ms: given.created_ms,
        start_ms: given.start_ms,
        duration_ms: given.duration_ms,
        parties: parties.as_ptr(),
        n_parties: parties.len(),
        subject: raw(given.subject.as_bytes()),
        disposition: if answered {
            none
        } else {
            raw(DISPOSITIONS[given.disposition].as_bytes())
        },
        recording_url: url,
        recording_type: kind,
        recording_sha512: hash,
        gzip: given.gzip.into(),
    };
    let mut why = empty_error();
    let mut out = vcon_buf {
        data: ptr::null_mut(),
        len: 0,
    };
    // SAFETY: each pointer is to a value of this function or of the caller.
    let result = unsafe { vcon_build(&raw const call, &raw mut out, &raw mut why) };
    (result, out, why)
}

proptest! {
    #[test]
    fn what_build_writes_check_takes(given in given()) {
        let (result, out, why) = build(&given);
        prop_assert_eq!(result, VCON_OK, "{}", text(&why.text));
        let vcon = taken(out);
        let verdict = by_c(&vcon);
        prop_assert!(verdict.is_ok(), "{:?} of {}", verdict, String::from_utf8_lossy(&vcon));
    }
}
