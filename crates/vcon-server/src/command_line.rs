// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! How a command line that does not parse is answered.

use clap::error::{ContextKind, ContextValue, ErrorKind};

/// Why `args`, a command line without the program's name, is not taken: a key
/// or a token is given by the file it is in, and no argument has a line break.
#[must_use]
pub fn refused_word(args: &[String]) -> Option<String> {
    let at = args.iter().position(|arg| {
        arg.contains(['\n', '\r']) || arg.contains("-----BEGIN ") || has_token(arg)
    })?;
    Some(format!(
        "argument {}: a line break, or a key or a token itself, is not taken here; name the \
         file that holds it",
        at + 1
    ))
}

/// Whether `arg` holds a key of a tenant, `vcs_`, 16 hexadecimal digits and
/// what follows.
fn has_token(arg: &str) -> bool {
    arg.match_indices("vcs_").any(|(at, start)| {
        let rest = &arg.as_bytes()[at + start.len()..];
        rest.len() > 16 && rest[..16].iter().all(u8::is_ascii_hexdigit) && rest[16] == b'_'
    })
}

/// `error` as it is shown: `…` stands for a value and for a word that belongs
/// to nothing. The option, the reason, the usage and clap's hint stay.
#[must_use]
pub fn refusal(mut error: clap::Error) -> clap::Error {
    let short = || ContextValue::String("…".to_owned());
    if let Some(ContextValue::String(value)) = error.get(ContextKind::InvalidValue)
        && !value.is_empty()
    {
        error.insert(ContextKind::InvalidValue, short());
    }
    match error.kind() {
        ErrorKind::InvalidSubcommand => {
            error.insert(ContextKind::InvalidSubcommand, short());
        }
        ErrorKind::UnknownArgument => {
            let option = matches!(
                error.get(ContextKind::InvalidArg),
                Some(ContextValue::String(arg)) if reads_as_option(arg)
            );
            if !option {
                error.remove(ContextKind::Suggested);
                error.insert(ContextKind::InvalidArg, short());
            }
        }
        _ => {}
    }
    error
}

/// Whether `arg` is written as an option is: `--` and 1 to 32 letters in lower
/// case and dashes, the first a letter, or `-` and one letter.
fn reads_as_option(arg: &str) -> bool {
    match arg.strip_prefix("--") {
        Some(name) => {
            (1..=32).contains(&name.len())
                && name.starts_with(|c: char| c.is_ascii_lowercase())
                && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
        }
        None => arg.len() == 2 && arg.starts_with('-') && arg.as_bytes()[1].is_ascii_alphabetic(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(args: &[&str]) -> String {
        let command = clap::Command::new("tool")
            .arg(clap::arg!(--count <N>).value_parser(clap::value_parser!(u16)))
            .arg(clap::arg!(--mode <MODE>).value_parser(["fast", "slow"]))
            .subcommand(clap::Command::new("run"));
        let error = command
            .try_get_matches_from([&["tool"], args].concat())
            .expect_err("does not parse");
        refusal(error).to_string()
    }

    #[test]
    fn a_refusal_names_the_option_and_the_reason() {
        for (args, words) in [
            (&["--count", "x"][..], "for '--count <N>'"),
            (&["--mode", "x"], "[possible values: fast, slow]"),
            (&["--cuont", "1"], "unexpected argument '--cuont' found"),
            (&["--cuont", "1"], "'--count'"),
            (&["runn"], "'run'"),
        ] {
            let said = said(args);
            assert!(said.contains(words), "{args:?}: {said}");
            assert!(said.contains("try '--help'"), "{args:?}: {said}");
        }
    }

    #[test]
    fn a_word_that_belongs_in_a_file_is_not_taken() {
        let id = "0123456789abcdef";
        for word in [
            "two\nlines".to_owned(),
            "-----BEGIN PUBLIC KEY-----".to_owned(),
            format!("--key-file=vcs_{id}_x"),
        ] {
            let args = ["check".to_owned(), word];
            let why = refused_word(&args).expect("refused");
            assert!(why.starts_with("argument 2: "), "its place: {why}");
        }
        for word in ["vcs_token.txt", "/etc/keys/vcs_0123.key", "a b", "é"] {
            assert_eq!(refused_word(&[word.to_owned()]), None, "{word} is taken");
        }
    }
}
