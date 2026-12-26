// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The byte budget a result is held to: the call's `max_bytes`, clamped to
//! `mcp.response_bytes`, counted as the length of the result's JSON text.
//! A list drops whole rows from its end; a vCon's text is cut on a
//! character boundary. Something always remains, so a cursor always moves.

use serde_json::Value;

/// The budget for one call: `max_bytes` when it is given, more than 0 and
/// under `ceiling`, else `ceiling`.
#[must_use]
pub fn resolve(max_bytes: Option<u64>, ceiling: usize) -> usize {
    match max_bytes {
        None | Some(0) => ceiling,
        Some(n) => usize::try_from(n).map_or(ceiling, |n| n.min(ceiling)),
    }
}

/// The length of `value`'s JSON text, as the result's text block holds it.
#[must_use]
pub fn size(value: &Value) -> usize {
    serde_json::to_string(value).map_or(usize::MAX, |text| text.len())
}

/// How many of `rows` to keep: as many as `fits` takes, from the start, and
/// never fewer than one. Found by halving, since each question writes the
/// rows it asks about: `fits` must take every number under one it takes.
pub fn rows_that_fit(rows: usize, fits: impl Fn(usize) -> bool) -> usize {
    if rows <= 1 || fits(rows) {
        return rows;
    }
    let (mut low, mut high) = (1, rows - 1);
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        if fits(mid) {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}

/// The longest piece of `text` from `start` that `fits` takes, cut on a
/// character boundary and never empty unless nothing is left, and where the
/// next piece starts, None at the end.
pub fn piece(
    text: &str,
    start: usize,
    mut fits: impl FnMut(&str, bool) -> bool,
) -> (&str, Option<usize>) {
    let rest = &text[start..];
    let Some(first) = rest.chars().next() else {
        return ("", None);
    };
    if fits(rest, false) {
        return (rest, None);
    }
    // The largest end that fits, by halving; the first character always.
    let (mut low, mut high) = (first.len_utf8(), rest.len());
    while low < high {
        let mut mid = rest.floor_char_boundary(low + (high - low).div_ceil(2));
        if mid == low {
            mid = rest.ceil_char_boundary(low + 1);
        }
        if fits(&rest[..mid], true) {
            low = mid;
        } else {
            high = rest.floor_char_boundary(mid - 1);
        }
    }
    let next = (low < rest.len()).then_some(start + low);
    (&rest[..low], next)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_budget_is_the_callers_up_to_the_ceiling() {
        assert_eq!(
            resolve(None, 100),
            100,
            "no max_bytes leaves the ceiling, 100"
        );
        assert_eq!(
            resolve(Some(0), 100),
            100,
            "max_bytes 0 is treated as not given, so the ceiling, 100"
        );
        assert_eq!(
            resolve(Some(40), 100),
            40,
            "40 is under the ceiling of 100, so the caller's 40 stands"
        );
        assert_eq!(
            resolve(Some(400), 100),
            100,
            "400 is over the ceiling of 100, so the ceiling stands"
        );
        assert_eq!(
            resolve(Some(u64::MAX), 100),
            100,
            "u64::MAX is over the ceiling and does not overflow it"
        );
    }

    #[test]
    fn the_size_is_the_json_text() {
        assert_eq!(
            size(&json!({"a": "\u{e9}\""})),
            r#"{"a":"é\""}"#.len(),
            "the size is the serialized JSON's length in bytes: é is 2 bytes and the quote is escaped"
        );
    }

    #[test]
    fn rows_are_dropped_from_the_end_but_one_stays() {
        assert_eq!(
            rows_that_fit(5, |n| n <= 3),
            3,
            "rows fit while n <= 3, so 3 of the 5 are kept"
        );
        assert_eq!(
            rows_that_fit(5, |_| true),
            5,
            "every count fits, so all 5 rows are kept"
        );
        assert_eq!(
            rows_that_fit(5, |_| false),
            1,
            "nothing fits, yet one row stays so a page always moves forward"
        );
        assert_eq!(rows_that_fit(0, |_| false), 0, "no rows give 0 rows");
        for rows in 1..=9 {
            for most in 0..=rows {
                assert_eq!(
                    rows_that_fit(rows, |n| n <= most),
                    most.max(1),
                    "{most} of {rows} rows fit"
                );
            }
        }
    }

    #[test]
    fn trimming_ten_thousand_rows_asks_fits_at_most_fifteen_times() {
        for most in [0, 1, 2, 4_999, 9_998, 9_999, 10_000] {
            let asked = std::cell::Cell::new(0);
            let kept = rows_that_fit(10_000, |n| {
                asked.set(asked.get() + 1);
                n <= most
            });
            assert_eq!(kept, most.max(1), "{most} rows fit");
            assert!(asked.get() <= 15, "{most}: asked {} times", asked.get());
        }
    }

    #[test]
    fn pieces_join_back_and_each_fits() {
        let text = "a\u{e9}b\u{1f600}cdef";
        for limit in 1..=text.len() + 2 {
            let mut joined = String::new();
            let mut start = 0;
            loop {
                let (got, next) = piece(text, start, |p, _| p.len() <= limit);
                assert!(
                    !got.is_empty(),
                    "each piece holds at least one character, so paging always moves forward"
                );
                assert!(
                    got.len() <= limit || got.chars().count() == 1,
                    "{limit}: {got}"
                );
                joined.push_str(got);
                match next {
                    Some(at) => start = at,
                    None => break,
                }
            }
            assert_eq!(joined, text, "{limit}");
        }
        assert_eq!(
            piece(text, text.len(), |_, _| true),
            ("", None),
            "a piece from the text's end is empty and has no next cursor"
        );
    }

    #[test]
    fn a_piece_says_whether_more_follows() {
        let mut told = Vec::new();
        let (got, next) = piece("abcd", 0, |p, more| {
            told.push((p.to_owned(), more));
            p.len() <= 2
        });
        assert_eq!(
            (got, next),
            ("ab", Some(2)),
            "the longest prefix within 2 bytes is \"ab\", and the next piece starts at byte 2"
        );
        assert!(
            told.contains(&("abcd".to_owned(), false)),
            "the whole text was offered as the last piece, with more = false"
        );
        assert!(
            told.iter()
                .filter(|(p, _)| p != "abcd")
                .all(|(_, more)| *more),
            "every shorter prefix was offered with more = true"
        );
    }
}
