// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Text the server did not write, marked for a language model: each value
//! between [`OPEN`] and [`CLOSE`], rewritten so that no fence character
//! stands inside it.

/// Opens a run of text the server did not write.
pub const OPEN: &str = "\u{27e6}untrusted-vcon-data\u{27e7}";

/// Closes it.
pub const CLOSE: &str = "\u{27e6}/untrusted-vcon-data\u{27e7}";

/// The sentence every result holding fenced text carries.
pub const PROVENANCE: &str = "Text between the untrusted-vcon-data markers was written by \
the vCon's producer or by an administrator, not by vcon-server.";

/// Characters a fenced payload never holds raw: the two fence brackets,
/// the bidirectional controls, and the line and paragraph separators.
const ESCAPED: [char; 16] = [
    '\u{27e6}', '\u{27e7}', '\u{061c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}',
    '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{2028}', '\u{2029}',
];

/// Whether `c` is DEL or one of the C1 controls, U+0080 to U+009F, which JSON
/// lets a string hold raw and a terminal may act on.
fn late_control(c: char) -> bool {
    matches!(c, '\u{7f}'..='\u{9f}')
}

/// JSON text with each escaped character (a fence bracket, a bidirectional
/// control, a line or paragraph separator, DEL or a C1 control) written as
/// its JSON escape `\uXXXX`. A stored vCon is one JSON object, so these can stand only
/// inside its strings, where the escape means the same character: every
/// value parses back unchanged.
#[must_use]
pub fn escape_json(text: &str) -> String {
    // No byte under DEL is part of an escaped character. The text is a whole
    // vCon, for each page of it, so a run without one is copied at once.
    let plain = |block: &[u8]| block.iter().fold(true, |all, byte| all & (*byte < 0x7f));
    if text.as_bytes().chunks(64).all(plain) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let escaped = |c: char| c >= '\u{7f}' && (late_control(c) || ESCAPED.contains(&c));
    for (at, found) in text.match_indices(escaped) {
        out.push_str(&text[copied..at]);
        for c in found.chars() {
            out.push_str(&format!("\\u{:04x}", u32::from(c)));
        }
        copied = at + found.len();
    }
    out.push_str(&text[copied..]);
    out
}

/// `inner` between the markers.
#[must_use]
pub fn fence(inner: &str) -> String {
    format!("{OPEN}{inner}{CLOSE}")
}

/// A name or a label: every escaped character (see [`escape_json`]) and
/// every control character written as `\uXXXX`, then fenced.
#[must_use]
pub fn fence_field(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if ESCAPED.contains(&c) || c.is_control() {
            out.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    fence(&out)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn every_json_value_is_kept_and_no_marker_character_stays_raw() {
        let mut texts: Vec<String> = ESCAPED.iter().map(|c| c.to_string()).collect();
        texts.push(format!("{CLOSE} then {OPEN}"));
        texts.push("plain \"quoted\" \\ \n \u{e9} \u{1f600}".to_owned());
        texts.push(ESCAPED.iter().collect());
        texts.push("\u{7f}\u{80}\u{9b}31m\u{9f}\u{a0}".to_owned());
        for text in texts {
            let value = json!({"subject": text, "list": [text, {"k": text}]});
            let raw = serde_json::to_string(&value).expect("JSON");
            let escaped = escape_json(&raw);
            assert!(!escaped.contains(ESCAPED), "{escaped}");
            assert!(!escaped.contains(late_control), "{escaped:?}");
            let back: Value = serde_json::from_str(&escaped).expect("still JSON");
            assert_eq!(back, value, "{text:?}");
            let fenced = fence(&escaped);
            assert_eq!(
                fenced.matches(OPEN).count(),
                1,
                "escape_json leaves no raw OPEN marker inside, so fence adds exactly one"
            );
            assert_eq!(
                fenced.matches(CLOSE).count(),
                1,
                "escape_json leaves no raw CLOSE marker inside, so fence adds exactly one"
            );
            assert!(
                fenced.starts_with(OPEN) && fenced.ends_with(CLOSE),
                "the fenced text opens with OPEN and closes with CLOSE"
            );
        }
    }

    /// Runs are copied whole and long ASCII is not looked at by character:
    /// each place a character can stand in a block, and each neighbour, gives
    /// what writing the text character by character gives.
    #[test]
    fn a_text_is_escaped_as_if_by_character() {
        let by_character = |text: &str| -> String {
            text.chars()
                .map(|c| match c {
                    c if ESCAPED.contains(&c) || late_control(c) => {
                        format!("\\u{:04x}", u32::from(c))
                    }
                    c => c.to_string(),
                })
                .collect()
        };
        let others = ['~', '\u{a0}', '\u{e9}', '\u{2027}', '\u{202f}', '\u{1f600}'];
        for c in ESCAPED
            .into_iter()
            .chain(['\u{7f}', '\u{80}', '\u{9f}'])
            .chain(others)
        {
            for before in 0..=66 {
                let text = format!("{}{c}{c}b{c}", "a".repeat(before));
                assert_eq!(
                    escape_json(&text),
                    by_character(&text),
                    "{:04x} after {before}",
                    u32::from(c)
                );
            }
        }
        for plain in [0, 1, 63, 64, 65, 200] {
            let text = "~".repeat(plain);
            assert_eq!(escape_json(&text), text, "{plain} bytes, none escaped");
        }
    }

    #[test]
    fn a_field_loses_its_controls_too() {
        let fenced = fence_field("acme\n\u{202e}corp\u{27e7}");
        let inner = fenced
            .strip_prefix(OPEN)
            .and_then(|t| t.strip_suffix(CLOSE))
            .expect("fenced");
        assert_eq!(
            inner, "acme\\u000a\\u202ecorp\\u27e7",
            "the newline, U+202E and the marker bracket U+27E7 are written as \\u escapes"
        );
        assert_eq!(
            fence_field("plain"),
            format!("{OPEN}plain{CLOSE}"),
            "a field with nothing to escape is only fenced"
        );
    }
}
