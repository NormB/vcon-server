// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The first step of reading a vCon: the body must be one JSON object.

use std::cell::Cell;
use std::fmt;

use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

use crate::read::{Limits, MAX_JSON_DEPTH, MAX_JSON_MEMORY, Rejection};

/// What is left of the limits on one body, for all the JSON texts in it: the
/// body, and the payload of each signed layer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Budget {
    /// The bytes gzip may still inflate to.
    pub(crate) inflated: u64,
    /// The memory the values may still take ([`memory`]).
    pub(crate) values: usize,
}

impl Budget {
    pub(crate) const fn of(limits: &Limits) -> Budget {
        Budget {
            inflated: limits.inflated,
            values: MAX_JSON_MEMORY,
        }
    }
}

/// The most arrays and objects that `serde_json` has open at once: it refuses
/// a text that nests deeper.
const PARSER_DEPTH: usize = 128;

/// An element of an array: a [`Value`] of 32 bytes in a vector that grows by
/// doubling, and beside it the half as large one it is copied from.
const ELEMENT: usize = 96;
/// What the first element takes beyond [`ELEMENT`]: a vector starts with
/// room for four.
const FIRST_ELEMENT: usize = 48;
/// The first member of an object: a node of its map, with room for eleven.
const NODE: usize = 640;
/// A second node, and the one above both, for more members than that.
const SPLIT: usize = 1384;
/// A string or a member's name, beside its text: its block, rounded up.
const STRING: usize = 32;

/// No text takes more for each of its bytes, whatever it holds, so one that
/// is short enough is known to fit and is not counted: every vCon with no
/// media in it. An entry follows the byte that opened its array or object,
/// or is a comma, so no byte is more than one entry. A second node comes
/// once in five commas; the name or string beside an entry has two bytes, or
/// it is the last one, and then the first byte of the text took nothing.
const MOST_PER_BYTE: usize = NODE;
const _: () = assert!(
    ELEMENT + FIRST_ELEMENT <= NODE && SPLIT <= 5 * NODE && 2 * STRING <= NODE,
    "MOST_PER_BYTE is the most a byte takes"
);

/// The memory, in bytes, that `text` takes as a tree of [`Value`]s beside the
/// text of its strings: at least what a 64-bit build allocates for it. None
/// when it is more than `most`. Nothing is allocated here, and a text that is
/// not JSON is counted up to where a parser gives up on it, or further.
///
/// The sizes are those of the allocations, which vcon-server's
/// `json_memory_tests.rs` measures for each kind of value: this crate has no
/// unsafe code, and an allocator that counts needs some. They are those of a
/// [`Map`] that is a B-tree: with the feature `preserve_order` of `serde_json`,
/// which another crate of the same program can turn on, small objects can take
/// some 2.5 times as much.
pub(crate) fn memory(text: &[u8], most: usize) -> Option<usize> {
    let mut taken: usize = 0;
    // The arrays and objects open now: whether each is an object, and how
    // many entries it has so far.
    let mut open = [(false, 0_usize); PARSER_DEPTH];
    let mut depth = 0;
    // The last byte opened an array or an object, which may be empty.
    let mut opened = false;
    let mut at = 0;
    while let Some(&byte) = text.get(at) {
        at += 1;
        if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
            continue;
        }
        let entry = byte == b',' || (opened && !matches!(byte, b']' | b'}'));
        opened = false;
        if entry && let Some((object, entries)) = open[..depth].last_mut() {
            taken += match (*object, *entries) {
                (true, 0) => NODE,
                (true, n) if n > 10 && n % 5 == 1 => SPLIT,
                (true, _) => 0,
                (false, 0) => ELEMENT + FIRST_ELEMENT,
                (false, _) => ELEMENT,
            };
            *entries += 1;
        }
        match byte {
            b'"' => {
                taken += STRING;
                at = after_string(text, at);
            }
            b'[' | b'{' => {
                // The parser gives up here, and so nothing after it counts.
                let Some(next) = open.get_mut(depth) else {
                    break;
                };
                *next = (byte == b'{', 0);
                depth += 1;
                opened = true;
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if taken > most {
            return None;
        }
    }
    // Again, for the byte that ended the loop.
    (taken <= most).then_some(taken)
}

/// The place after the string whose inside starts at `at`.
fn after_string(text: &[u8], mut at: usize) -> usize {
    while let Some(rest) = text.get(at..)
        && let Some(found) = memchr::memchr2(b'"', b'\\', rest)
    {
        at += found + 1;
        if rest[found] == b'"' {
            return at;
        }
        // The byte after a backslash ends no string.
        at += 1;
    }
    text.len()
}

/// [`parse_within`] for a text that is read on its own.
pub(crate) fn parse_object(body: &[u8]) -> Result<Map<String, Value>, Rejection> {
    parse_within(body, &mut { MAX_JSON_MEMORY })
}

/// Parses `body` as exactly one JSON object in which no object, at any
/// depth, repeats a member name, and no more than [`MAX_JSON_DEPTH`] arrays
/// and objects are open at once. A body whose values take more memory than
/// is `left` is refused before the first is made. What they take is taken off
/// `left` when they may be a signed layer, whose payload is the next text: in
/// a short body with no `payload` they are not counted ([`MOST_PER_BYTE`]).
pub(crate) fn parse_within(body: &[u8], left: &mut usize) -> Result<Map<String, Value>, Rejection> {
    let fits = body.len() <= *left / MOST_PER_BYTE;
    if !fits {
        *left -= memory(body, *left).ok_or(Rejection::TooManyValues)?;
    }
    let object = parse(body)?;
    if fits && object.contains_key("payload") {
        *left -= memory(body, *left).ok_or(Rejection::TooManyValues)?;
    }
    Ok(object)
}

/// [`parse_within`], whatever memory the values take.
fn parse(body: &[u8]) -> Result<Map<String, Value>, Rejection> {
    let too_deep = Cell::new(false);
    let mut deserializer = serde_json::Deserializer::from_slice(body);
    let parsed = Strict {
        open: 0,
        too_deep: &too_deep,
    }
    .deserialize(&mut deserializer)
    .and_then(|value| deserializer.end().map(|()| value));
    match parsed {
        _ if too_deep.get() => Err(Rejection::TooDeep),
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(Rejection::NotJson),
        // Syntax and end-of-input errors come from the parser; the only data
        // error left is the duplicate name raised below.
        Err(e) if e.is_data() => Err(Rejection::DuplicateKey),
        Err(_) => Err(Rejection::NotJson),
    }
}

/// Reads one JSON value like `serde_json::Value`, except that a repeated
/// member name is an error instead of the last value silently winning, and
/// an array or object past [`MAX_JSON_DEPTH`] is an error that sets
/// `too_deep`. `open` is how many arrays and objects enclose the value.
#[derive(Clone, Copy)]
struct Strict<'a> {
    open: usize,
    too_deep: &'a Cell<bool>,
}

impl Strict<'_> {
    /// The reader for a value inside the array or object being entered, or
    /// an error if entering it would pass the limit.
    fn enter<E: de::Error>(self) -> Result<Self, E> {
        if self.open >= MAX_JSON_DEPTH {
            self.too_deep.set(true);
            return Err(E::custom("nested too deep"));
        }
        Ok(Strict {
            open: self.open + 1,
            ..self
        })
    }
}

impl<'de> DeserializeSeed<'de> for Strict<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(Number::from_f64(v).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_owned()))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let inside = self.enter()?;
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(inside)? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Value, A::Error> {
        let inside = self.enter()?;
        let mut map = Map::new();
        while let Some(key) = access.next_key::<String>()? {
            if map.contains_key(&key) {
                return Err(de::Error::custom("duplicate member name"));
            }
            let value = access.next_value_seed(inside)?;
            map.insert(key, value);
        }
        Ok(Value::Object(map))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_whitespace_around_the_object() {
        assert_eq!(
            parse_object(b" \n\t{}\r\n "),
            Ok(Map::new()),
            "JSON whitespace around the object is not part of it"
        );
    }

    #[test]
    fn refuses_everything_that_is_not_one_object() {
        let cases: &[(&str, &[u8])] = &[
            ("empty", b""),
            ("only whitespace", b"  \n"),
            ("array", b"[{}]"),
            ("number", b"42"),
            ("string", br#""text""#),
            ("null", b"null"),
            ("invalid UTF-8", b"{\"a\": \"\xff\"}"),
            ("truncated", b"{\"a\": 1"),
            ("two objects", b"{} {}"),
            ("trailing text", b"{}x"),
            ("number out of range", b"{\"a\": 1e400}"),
        ];
        for (what, body) in cases {
            assert_eq!(parse_object(body), Err(Rejection::NotJson), "{what}");
        }
    }

    proptest::proptest! {
        /// The search for a string's end stops where looking at each byte in
        /// turn does, for any bytes and from any place, also past the end.
        #[test]
        fn a_string_ends_where_each_byte_in_turn_says(
            text in "[a\\\\\"\u{e9}]{0,40}a{0,40}[a\\\\\"]{0,3}",
            at in 0_usize..90,
        ) {
            let text = text.as_bytes();
            let mut place = at;
            let end = loop {
                match text.get(place) {
                    None => break text.len(),
                    Some(b'"') => break place + 1,
                    Some(b'\\') => place += 2,
                    Some(_) => place += 1,
                }
            };
            proptest::prop_assert_eq!(after_string(text, at), end, "{:?} from {}", text, at);
        }
    }

    /// The number is taken off what is left, so it may never be more than
    /// that, also for a text so deep that the count ends in its middle.
    #[test]
    fn the_memory_said_is_never_more_than_was_allowed() {
        for text in [
            "[".repeat(PARSER_DEPTH + 1),
            "{\"a\":".repeat(PARSER_DEPTH + 1),
            "[0,[\"a\",{\"b\":1,\"c\":[]}],2]".to_owned(),
        ] {
            let all = memory(text.as_bytes(), usize::MAX).expect("no bound was given");
            for most in 0..all {
                assert_eq!(
                    memory(text.as_bytes(), most),
                    None,
                    "{all} bytes are more than {most}"
                );
            }
            let mut left = all - 1;
            assert_eq!(
                parse_within(text.as_bytes(), &mut left),
                Err(Rejection::TooManyValues),
                "it is refused, and nothing is taken off"
            );
            assert_eq!(left, all - 1, "what is left stays");
            assert_eq!(
                memory(text.as_bytes(), all),
                Some(all),
                "just enough is enough"
            );
        }
    }

    /// `{"a": [[...]]}` with `open` arrays and objects open at the deepest
    /// point, counting the outer object.
    fn nested(open: usize) -> String {
        let inner = open - 1;
        format!("{{\"a\": {}0{}}}", "[".repeat(inner), "]".repeat(inner))
    }

    #[test]
    fn reads_json_nested_up_to_the_limit() {
        let map = parse_object(nested(MAX_JSON_DEPTH).as_bytes()).expect("at the limit");
        assert!(
            map.contains_key("a"),
            "nesting of exactly MAX_JSON_DEPTH is within the limit, so the object is read"
        );
        let objects = format!(
            "{}0{}",
            "{\"a\": ".repeat(MAX_JSON_DEPTH),
            "}".repeat(MAX_JSON_DEPTH)
        );
        assert!(parse_object(objects.as_bytes()).is_ok(), "objects only");
    }

    #[test]
    fn refuses_json_nested_past_the_limit() {
        let cases = [
            ("one array past", nested(MAX_JSON_DEPTH + 1)),
            (
                "one object past",
                format!(
                    "{}0{}",
                    "{\"a\": ".repeat(MAX_JSON_DEPTH + 1),
                    "}".repeat(MAX_JSON_DEPTH + 1)
                ),
            ),
            ("past the parser's own bound", nested(200)),
            (
                "past the limit, then broken",
                format!("{{\"a\": {}", "[".repeat(MAX_JSON_DEPTH)),
            ),
            (
                "past the limit in a later member",
                format!("{{\"a\": 1, \"b\": {}0{}}}", "[".repeat(80), "]".repeat(80)),
            ),
        ];
        for (what, body) in cases {
            assert_eq!(
                parse_object(body.as_bytes()),
                Err(Rejection::TooDeep),
                "{what}"
            );
        }
        let shallow_then_broken = format!("{{\"a\": {}", "[".repeat(MAX_JSON_DEPTH - 1));
        assert_eq!(
            parse_object(shallow_then_broken.as_bytes()),
            Err(Rejection::NotJson),
            "broken within the limit"
        );
    }

    #[test]
    fn refuses_a_repeated_member_name_at_any_depth() {
        let cases: &[(&str, &[u8])] = &[
            ("top level", br#"{"uuid": "a", "uuid": "b"}"#),
            ("same value twice", br#"{"uuid": "a", "uuid": "a"}"#),
            ("nested object", br#"{"parties": {"tel": "1", "tel": "2"}}"#),
            (
                "object inside an array",
                br#"{"dialog": [{}, {"type": 1, "type": 2}]}"#,
            ),
            (
                "spelled with an escape",
                br#"{"uuid": "a", "\u0075uid": "b"}"#,
            ),
        ];
        for (what, body) in cases {
            assert_eq!(parse_object(body), Err(Rejection::DuplicateKey), "{what}");
        }
    }

    #[test]
    fn keeps_every_value_as_serde_json_reads_it() {
        let body = br#"{
            "plain": "text",
            "escaped": "tab\there \u00e9 \"quoted\"",
            "int": 7, "negative": -42, "big": 18446744073709551615, "float": 1.5e3,
            "yes": true, "no": false, "nothing": null,
            "list": [1, "two", [3], {"four": 4}],
            "nested": {"deeper": {"deepest": []}}
        }"#;
        let expected: Value = serde_json::from_slice(body).expect("valid JSON");
        assert_eq!(
            Value::Object(parse_object(body).expect("an object")),
            expected,
            "the duplicate check reads values without changing any of them"
        );
    }

    /// Nothing in a string counts, wherever the string ends, nor do spaces;
    /// what counts is each entry, and the first one of its array or object
    /// more.
    #[test]
    fn the_memory_of_a_text_is_counted_by_its_entries() {
        let array = |n: usize| FIRST_ELEMENT + n * ELEMENT;
        let cases: [(&str, usize); 11] = [
            ("7", 0),
            ("[]", 0),
            ("{ }", 0),
            ("[0]", array(1)),
            (" [ 0 , 1 ,\n2 ] ", array(3)),
            ("[[],{}]", array(2)),
            (r#"["a,[{","\"],[","\\"]"#, array(3) + 3 * STRING),
            (r#"{"a":0}"#, NODE + STRING),
            (r#"{"a":0,"b":"c"}"#, NODE + 3 * STRING),
            (r#"[{"":0},{"":0}]"#, array(2) + 2 * (NODE + STRING)),
            (r#"{"a":[1,2],"b":3}"#, NODE + 2 * STRING + array(2)),
        ];
        for (text, taken) in cases {
            assert_eq!(memory(text.as_bytes(), usize::MAX), Some(taken), "{text}");
            assert_eq!(
                memory(text.as_bytes(), taken),
                Some(taken),
                "at most: {text}"
            );
            if taken > 0 {
                assert_eq!(memory(text.as_bytes(), taken - 1), None, "less: {text}");
            }
        }
        let broken = ["[", "{\"", "[\"\\", "]]]]", "\"", "[0,", "{,,,"];
        for text in broken {
            assert!(memory(text.as_bytes(), usize::MAX).is_some(), "{text}");
        }
        let deep = "[".repeat(PARSER_DEPTH + 1);
        assert!(memory(deep.as_bytes(), usize::MAX).is_some(), "too deep");
    }

    #[test]
    fn a_body_of_very_many_small_values_is_refused_before_its_tree_is_built() {
        // `{"":0},` is seven bytes, and takes about a hundred times as much.
        let body = |objects: usize| {
            let all = vec![r#"{"":0}"#; objects].join(",");
            format!(r#"{{"payload":[{all}]}}"#)
        };
        let most = MAX_JSON_MEMORY / (ELEMENT + NODE + STRING);
        assert_eq!(
            parse_object(body(most + 1).as_bytes()),
            Err(Rejection::TooManyValues),
            "less than a megabyte of text"
        );
        // The text ends in the middle: a parser that had begun would say so.
        let cut = &body(most + 1)[..7 * (most + 1)];
        assert_eq!(
            parse_object(cut.as_bytes()),
            Err(Rejection::TooManyValues),
            "nothing is parsed"
        );
        let mut left = MAX_JSON_MEMORY;
        assert!(
            parse_within(body(1000).as_bytes(), &mut left).is_ok(),
            "a few"
        );
        assert_eq!(
            MAX_JSON_MEMORY - left,
            memory(body(1000).as_bytes(), usize::MAX).expect("counted"),
            "what is left for the next text of the body"
        );
        let last = body(1000).replace("payload", "a");
        let mut left = MAX_JSON_MEMORY;
        assert!(parse_within(last.as_bytes(), &mut left).is_ok(), "a few");
        assert_eq!(
            left, MAX_JSON_MEMORY,
            "no text follows, and none is counted"
        );
    }

    /// What is not counted has to fit: every text of a few of the bytes that
    /// mean something, and long runs of each.
    #[test]
    fn no_text_takes_more_than_the_most_for_each_byte() {
        let bytes = b"{}[],\"\\0: ";
        let held = |text: &[u8]| {
            let said = memory(text, usize::MAX).expect("no bound was given");
            assert!(
                said <= text.len() * MOST_PER_BYTE,
                "{} takes {said}",
                String::from_utf8_lossy(text)
            );
        };
        for length in 0..=5_u32 {
            for n in 0..bytes.len().pow(length) {
                let text: Vec<u8> = (0..length)
                    .map(|at| bytes[n / bytes.len().pow(at) % bytes.len()])
                    .collect();
                held(&text);
                // As the inside of an object, again and again.
                held(&[b"{", text.repeat(12).as_slice()].concat());
            }
        }
    }

    #[test]
    fn allows_the_same_name_in_different_objects() {
        let body = br#"{"a": {"uuid": 1}, "b": [{"uuid": 2}, {"uuid": 3}], "uuid": 4}"#;
        assert!(
            parse_object(body).is_ok(),
            "member names must differ only within one object"
        );
    }

    /// A map of the standard library keeps eleven members in a node, and
    /// splits it for the twelfth and then for every fifth. vcon-server's
    /// `json_memory_tests.rs` measures that; it does not run on this crate's
    /// own tests.
    #[test]
    fn the_nodes_of_a_large_object_are_counted() {
        for (members, splits) in [(1, 0), (10, 0), (11, 0), (12, 1), (16, 1), (17, 2), (52, 9)] {
            let names: Vec<String> = (0..members).map(|n| format!("\"{n}\":0")).collect();
            let text = format!("{{{}}}", names.join(","));
            assert_eq!(
                memory(text.as_bytes(), usize::MAX),
                Some(NODE + splits * SPLIT + members * STRING),
                "an object of {members} members splits its nodes {splits} times"
            );
        }
    }
}
