// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! JSON from outside that is not a vCon: a request that changes a setting, a
//! consent record or a party, and a line of an exported log. Each has a few
//! values, and `limits.body` bounds only its text, of which a small value
//! takes a hundredth of its memory.

use serde::de::DeserializeOwned;

/// The most memory, in bytes, that the values may take beside the text of
/// their strings: about 1,500 objects, where the largest of these bodies has
/// one.
pub(crate) const MOST: usize = 1 << 20;

/// `text` as a `T`; None when it is not one, or takes more than [`MOST`].
pub(crate) fn read<T: DeserializeOwned>(text: &[u8]) -> Option<T> {
    vcon::read::json_memory(text, MOST)?;
    serde_json::from_slice(text).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn a_small_body_is_read_and_one_of_very_many_values_is_not() {
        assert_eq!(
            read::<Value>(br#"{"party":1,"times":"coarse"}"#),
            Some(serde_json::json!({"party": 1, "times": "coarse"})),
            "a body as clients send it"
        );
        assert_eq!(read::<Value>(b"{"), None, "not JSON");
        let long = format!("\"{}\"", "a".repeat(2 * MOST));
        assert!(
            read::<String>(long.as_bytes()).is_some(),
            "the text of a string is bounded by the body's own limit"
        );
        let many = format!("[{}0]", r#"{"":0},"#.repeat(10_000));
        assert!(many.len() < 100_000, "little text");
        assert_eq!(read::<Value>(many.as_bytes()), None, "many values");
    }
}
