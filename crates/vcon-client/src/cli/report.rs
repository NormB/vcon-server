// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! What the program prints, and with which status it ends. Results go to
//! standard output, one JSON object a line; the report is the last line of
//! standard error, one JSON object.

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Map, Value};

use crate::{Error, JournalError};

/// The members of a JSON object.
pub(crate) type Members = Map<String, Value>;

/// How a run ends if it does not end well. The numbers are part of the
/// interface: `--help`, the README and the page list them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exit {
    File = 1,
    Settings = 2,
    Vcon = 3,
    Differs = 4,
    Refused = 5,
    Missing = 6,
    NoAnswer = 7,
    Protocol = 8,
    Broken = 9,
    LeftOut = 10,
}

/// Why a run ends before its end.
pub(crate) struct Failure {
    pub(crate) exit: Exit,
    /// A sentence for people.
    pub(crate) message: String,
    /// The refusal, as the server wrote it.
    pub(crate) problem: Option<Value>,
}

impl Failure {
    pub(crate) fn new(exit: Exit, message: impl Into<String>) -> Failure {
        Failure {
            exit,
            message: message.into(),
            problem: None,
        }
    }

    /// The failure of a write to standard output.
    fn output(error: &std::io::Error) -> Failure {
        Failure::new(Exit::File, format!("standard output: {error}"))
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Failure {
        let mut message = error.to_string();
        let (exit, problem) = match error {
            Error::Settings(_) => (Exit::Settings, None),
            Error::NotAVcon(problem) => (Exit::Vcon, Some(problem)),
            Error::Refused(problem) => {
                let exit = match (problem.status(), problem.name()) {
                    (404 | 410, _) => Exit::Missing,
                    (_, "bad-query") => Exit::Settings,
                    (_, "damaged") => Exit::Broken,
                    (500, _) => Exit::NoAnswer,
                    _ => Exit::Refused,
                };
                (exit, Some(problem))
            }
            Error::Busy { problem, .. } => (Exit::NoAnswer, problem),
            Error::NoAnswer(_) => (Exit::NoAnswer, None),
            Error::Untrusted(_) => (Exit::Broken, None),
            Error::TooLong { .. } => {
                message.push_str("; --max-size sets another limit");
                (Exit::Settings, None)
            }
            Error::Protocol(_) => (Exit::Protocol, None),
        };
        Failure {
            exit,
            message,
            problem: problem.map(|problem| problem.document().clone().into()),
        }
    }
}

impl From<JournalError> for Failure {
    fn from(error: JournalError) -> Failure {
        match error {
            JournalError::Io(path, why) => {
                Failure::new(Exit::File, format!("journal {}: {why}", path.display()))
            }
            error => Failure::new(Exit::Settings, error.to_string()),
        }
    }
}

/// Prints one result.
pub(crate) fn result(members: Value) -> Result<(), Failure> {
    let line = ascii(&members.to_string());
    writeln!(std::io::stdout(), "{line}").map_err(|error| Failure::output(&error))
}

/// Writes a vCon to standard output as it is.
pub(crate) fn bytes(bytes: &[u8]) -> Result<(), Failure> {
    let mut out = std::io::stdout();
    out.write_all(bytes)
        .and_then(|()| out.flush())
        .map_err(|error| Failure::output(&error))
}

/// Says on standard error that a request is being repeated, and why: what
/// would otherwise be up to `--retry-for` seconds of silence. A line for
/// people, before the report.
pub(crate) fn repeating(error: &Error, limit: Duration) {
    let line = ascii(&format!(
        "vcon-client: {error}; trying again for up to {} s (--retry-for)",
        limit.as_secs()
    ));
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Prints the report and gives the status to end with. `partly` is the
/// status of a run that went to its end when some vCons did not do well.
pub(crate) fn close(
    command: &str,
    mut members: Members,
    partly: Option<Exit>,
    stopped: Option<Failure>,
) -> ExitCode {
    let exit = stopped.as_ref().map(|failure| failure.exit).or(partly);
    members.insert("command".to_owned(), command.into());
    let word = if exit.is_some() { "error" } else { "ok" };
    members.insert("result".to_owned(), word.into());
    if let Some(Failure {
        message, problem, ..
    }) = stopped
    {
        members.insert("message".to_owned(), message.into());
        if let Some(problem) = problem {
            members.insert("problem".to_owned(), problem);
        }
    }
    let line = ascii(&Value::Object(members).to_string());
    // A report that nobody reads is no reason to end otherwise.
    let _ = writeln!(std::io::stderr(), "{line}");
    ExitCode::from(exit.map_or(0, |exit| exit as u8))
}

/// `text` with everything but printable ASCII written as `\uXXXX`. In JSON
/// that is the same text. A server or a file name can thus not control the
/// terminal.
pub(super) fn ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, ' '..='~') {
            out.push(character);
        } else {
            for unit in character.encode_utf16(&mut [0; 2]) {
                let _ = write!(out, "\\u{unit:04x}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_that_could_control_a_terminal_is_escaped_and_reads_the_same() {
        let text = Value::from("a\u{1b}[2J\u{9b}\u{202e}\u{1f600}").to_string();
        let shown = ascii(&text);
        assert!(
            shown.bytes().all(|byte| (b' '..=b'~').contains(&byte)),
            "only printable ASCII: {shown}"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&shown).expect("JSON"),
            serde_json::from_str::<Value>(&text).expect("JSON"),
            "the same text"
        );
    }
}
