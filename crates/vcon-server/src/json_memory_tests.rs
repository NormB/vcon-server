// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon::read::json_memory` says what JSON takes once it is parsed, from its
//! text alone. Here the parser runs, and the allocator counts: the number must
//! be no less than what was held at any moment, or the bound on a body bounds
//! nothing, and not so much more that a real vCon is refused for it.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::Write as _;

use serde_json::{Value, json};
use time::macros::datetime;
use vcon::Form;
use vcon::read::{Limits, MAX_JSON_MEMORY, Rejection, inspect, json_memory};

use crate::erasure::{Refusal, Request, erase_party};
use crate::masked::summary;
use crate::search::{Examined, Query, Settings, examine};
use crate::store::peak_of;

/// What the parser may hold beside the values: a buffer for a text with
/// escapes, and an error.
const BESIDE: usize = 1024;

/// `[one,one,...]`, `count` of them.
fn array(one: &str, count: usize) -> String {
    let mut text = String::with_capacity((one.len() + 1) * count + 2);
    text.push('[');
    for n in 0..count {
        if n > 0 {
            text.push(',');
        }
        text.push_str(one);
    }
    text.push(']');
    text
}

/// An object of `count` members, whose names rise when `step` is 1 and are
/// mixed when it is a larger number with no common divisor with `count`.
fn object(count: usize, step: usize) -> String {
    let mut text = "{".to_owned();
    for n in 0..count {
        let comma = if n > 0 { "," } else { "" };
        write!(text, "{comma}\"{:06}\":0", n * step % count).expect("a String takes it");
    }
    text.push('}');
    text
}

/// `depth` objects of one member, one in the other.
fn nested(depth: usize) -> String {
    format!("{}0{}", r#"{"":"#.repeat(depth), "}".repeat(depth))
}

/// Texts of each kind of value, alone and many times.
fn texts() -> Vec<(String, String)> {
    let word = r#"{"word":"hello","start":12.34,"end":12.56,"confidence":0.98}"#;
    let mut texts = Vec::new();
    for count in [1, 4, 5, 33, 1_000, 65_537, 131_072] {
        for one in ["0", "-1.5e3", "null", "\"\"", "\"a\"", "[]", "{}"] {
            texts.push((format!("{count} of {one}"), array(one, count)));
        }
    }
    for count in [1, 5, 1_000, 20_000] {
        for one in ["[0]", "[0,0,0,0,0]", r#"{"":0}"#, r#"{"a":"b"}"#, word] {
            texts.push((format!("{count} of {one}"), array(one, count)));
        }
        texts.push((
            format!("{count} of 60 nested objects"),
            array(&nested(60), count.div_ceil(60)),
        ));
    }
    for count in [1, 11, 12, 17, 23, 100, 997, 10_007] {
        for (order, step) in [("rising", 1), ("falling", count - 1), ("mixed", 503)] {
            let step = step.max(1);
            texts.push((
                format!("an object of {count} members, {order}"),
                object(count, step),
            ));
        }
    }
    let escaped = "\"\\u00e9\\n\"";
    texts.push(("strings with escapes".to_owned(), array(escaped, 5_000)));
    texts.push((
        "one long string".to_owned(),
        format!("\"{}\"", "a".repeat(1 << 20)),
    ));
    texts
}

#[test]
fn the_memory_said_is_no_less_than_the_parser_takes_and_not_much_more() {
    for (kind, text) in texts() {
        let said = json_memory(text.as_bytes(), usize::MAX).expect("no bound was given");
        let (read, took) = peak_of(|| serde_json::from_str::<Value>(&text));
        let read = read.unwrap_or_else(|e| panic!("{kind}: {e}"));
        assert!(
            took <= said + text.len() + BESIDE,
            "{kind}: the parser took {took} bytes, and {said} were said"
        );
        assert!(
            said <= 4 * took + BESIDE,
            "{kind}: {said} bytes were said, and the parser took {took}"
        );
        drop(read);
    }
}

/// Bytes with structure and no meaning: the number is never less than what a
/// parser took before it gave up.
#[test]
fn a_text_that_is_not_json_is_not_said_to_take_less_than_it_did() {
    for text in [
        array(r#"{"":0}"#, 5_000).replace("]", "}"),
        format!("{}]", array("[0]", 5_000)),
        array("\"a\"", 5_000).trim_end_matches(']').to_owned(),
        format!("[{}", nested(100)),
        format!("[{}", "[".repeat(500)),
        format!("{} x", array("0", 5_000)),
        "[0,,0]".to_owned(),
        "{\"a\":{\"b\":[1,2".to_owned(),
        "[\"abc".to_owned(),
        "[\"abc\\".to_owned(),
        String::new(),
    ] {
        let said = json_memory(text.as_bytes(), usize::MAX).expect("no bound was given");
        let (read, took) = peak_of(|| serde_json::from_str::<Value>(&text).is_ok());
        let start: String = text.chars().take(20).collect();
        assert!(!read, "{start} is not JSON");
        assert!(
            took <= said + text.len() + BESIDE,
            "{start}: the parser took {took} bytes, and {said} were said"
        );
    }
}

/// The reader of a vCon asks before it parses: a gzipped body of 14 MiB of
/// text would else take some 1.4 GiB.
#[test]
fn a_body_of_very_many_values_is_refused_before_it_takes_memory() {
    let one = br#"{"":0},"#;
    let mut gzipped = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzipped
        .write_all(br#"{"vcon":"0.5.0","many":["#)
        .expect("a Vec takes it");
    let block = one.repeat(1_000);
    let mut inflated = 0;
    for _ in 0..2_000 {
        gzipped.write_all(&block).expect("a Vec takes it");
        inflated += block.len();
    }
    gzipped.write_all(b"0]}").expect("a Vec takes it");
    let body = gzipped.finish().expect("a Vec takes it");
    let (found, took) = peak_of(|| inspect(&body, None, &Limits::new(64 << 20), &BTreeSet::new()));
    assert_eq!(found, Err(Rejection::TooManyValues), "it is refused");
    assert!(
        took < 4 * inflated && took < MAX_JSON_MEMORY,
        "it took {took} bytes for {inflated} of text, which is held once or twice"
    );
}

/// A vCon stored before the bound was there can be past it. What reads it
/// refuses it, and takes no memory for it: a search, the masked view, and an
/// erasure.
#[test]
fn a_stored_vcon_past_the_bound_is_met_without_its_values() {
    let body = format!(
        r#"{{"vcon":"0.4.0","subject":"a","parties":[{{"name":"A"}}],"x_many":{}}}"#,
        array(r#"{"":0}"#, 100_000)
    );
    let settings = Settings {
        enabled: true,
        ..Settings::DEFAULT
    };
    let asked = json!({"text": "a", "since": "2026-11-23T12:00:00Z"});
    let now = datetime!(2026-11-24 12:00 UTC);
    let query = Query::from_json(&asked, &settings, now).expect("a query");
    let ((searched, shown, erased), took) = peak_of(|| {
        (
            examine(body.as_bytes(), false, Form::Unsigned, 64 << 20, &query),
            summary(&body),
            erase_party(body.as_bytes(), Request::default(), now).err(),
        )
    });
    assert_eq!(searched, Examined::TooLarge, "counted by a search");
    assert_eq!(shown.subject, "not readable", "masked");
    assert_eq!(erased, Some(Refusal::NotAnObject), "not erased from");
    assert!(took < 1 << 20, "it took {took} bytes");
}

/// The largest body that is taken stays within what the reader is said to
/// take: its text, the text of its strings and the bound on its values.
#[test]
fn a_body_within_the_bound_takes_no_more_than_it() {
    let word = r#"{"word":"hello","start":12.34,"end":12.56,"confidence":0.98}"#;
    let body = format!(
        r#"{{"vcon":"0.4.0","uuid":"01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
        "created_at":"2026-10-25T12:00:00Z","parties":[],"x_words":{}}}"#,
        array(word, 60_000)
    );
    let (found, took) = peak_of(|| {
        inspect(
            body.as_bytes(),
            None,
            &Limits::new(64 << 20),
            &BTreeSet::new(),
        )
    });
    assert!(found.is_ok(), "six hours of speech are taken: {found:?}");
    assert!(
        took <= MAX_JSON_MEMORY + 2 * body.len(),
        "it took {took} bytes"
    );
}
