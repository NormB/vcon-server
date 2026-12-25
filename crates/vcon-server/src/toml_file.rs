// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Reading the files an operator writes in TOML: the configuration, a client
//! file and a hosts file. A refusal says where the file is wrong, and why.

use serde::de::DeserializeOwned;

use crate::config::ConfigError;

/// `text` as a `T`.
pub(crate) fn read<T: DeserializeOwned>(text: &str) -> Result<T, ConfigError> {
    toml::from_str(text).map_err(|error| ConfigError(refusal(text, &error)))
}

/// Where and why `text` is not the TOML that was asked for: the line, the
/// column, the reason in the words of the format, and the key of that line
/// when the reason does not name it.
fn refusal(text: &str, error: &toml::de::Error) -> String {
    let reason = reason(error.message());
    let before = error.span().and_then(|span| text.get(..span.start));
    match before {
        Some(before) => {
            let line = before.matches('\n').count() + 1;
            let column = before.chars().rev().take_while(|c| *c != '\n').count() + 1;
            let start = before.rfind('\n').map_or(0, |at| at + 1);
            let key = text[start..]
                .lines()
                .next()
                .and_then(|line| line.split_once('='))
                .map(|(key, _)| key.trim())
                .filter(|key| reads_as_key(key) && !reason.contains(*key))
                .map_or_else(String::new, |key| format!(", for `{key}`"));
            format!("TOML parse error at line {line}, column {column}: {reason}{key}")
        }
        None => reason,
    }
}

/// Whether `text` is written as the keys of these files are.
fn reads_as_key(text: &str) -> bool {
    (1..=32).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// `message`, of a TOML or a JSON reader, in the words of the format alone: a value is called by what was
/// expected in its place, and a key is named when it reads as one.
pub(crate) fn reason(message: &str) -> String {
    let expected = message.rsplit_once(", expected ").map(|(_, what)| what);
    for (start, said) in [
        ("invalid type: ", "a value of another type"),
        ("invalid value: ", "a value that is not taken"),
        ("unknown variant ", "a value that is not known"),
    ] {
        if message.starts_with(start) {
            return expected.map_or_else(
                || said.to_owned(),
                |what| format!("{said}, expected {what}"),
            );
        }
    }
    let Some(rest) = message.strip_prefix("unknown field `") else {
        return message.to_owned();
    };
    let key = rest.split('`').next().unwrap_or_default();
    let name = if reads_as_key(key) {
        format!("unknown field `{key}`")
    } else {
        "unknown field".to_owned()
    };
    expected.map_or_else(|| name.clone(), |what| format!("{name}, expected {what}"))
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code, reason = "the tests read only refusals")]
    struct File {
        name: String,
        count: Option<u32>,
    }

    fn refused(text: &str) -> String {
        read::<File>(text).expect_err("refused").0
    }

    #[test]
    fn a_refusal_names_the_line_the_column_and_the_reason() {
        for (text, said) in [
            (
                "name = \"a\"\ncount = \"b\"\n",
                "line 2, column 9: a value of another type, expected u32, for `count`",
            ),
            (
                "name = \"a\"\nport = 1\n",
                "line 2, column 1: unknown field `port`, expected `name` or `count`",
            ),
            ("name = \"a\"\n\nname\n", "line 3, column "),
            ("count = 1\n", "missing field `name`"),
        ] {
            let refusal = refused(text);
            assert!(refusal.contains(said), "{text:?}: {refusal}");
        }
    }
}
