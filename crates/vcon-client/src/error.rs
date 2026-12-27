// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! What can go wrong, and the problem documents a vcon-server answers with.

use std::fmt;
use std::time::Duration;

use serde_json::{Map, Value, json};
use vcon::read::Rejection;
use vcon::rules::{Violation, stated};

/// Where the pages of the problem types are.
const PROBLEMS: &str = "https://vcon-server.com/problems/";

/// Why there is no result. A later version can add a reason, and a field to
/// a reason with named fields.
///
/// Text in it can come from the server or the network, so escape it before
/// it reaches a terminal. None holds the key.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// A setting is wrong: the URL, the client file, the key or its file, or
    /// the certificate authorities. Nothing was sent.
    Settings(String),
    /// The bytes to compare are no vCon, so there is no uuid to ask for.
    /// Nothing was sent.
    NotAVcon(Problem),
    /// The server refused the request.
    Refused(Problem),
    /// The server was too busy (408, 429, 502, 503 or 504) until
    /// [`Options::retry_for`](crate::Options::retry_for) was over, or asks
    /// to wait longer than that. A later try can go well.
    #[non_exhaustive]
    Busy {
        /// The status of the last answer.
        status: u16,
        /// What the last answer said, when a vcon-server sent it.
        problem: Option<Problem>,
        /// How long the last answer asks to wait.
        retry_after: Option<Duration>,
    },
    /// No whole answer came. A later try can go well. After
    /// [`Client::store`](crate::Client::store) the vCon may be stored:
    /// sending the same bytes again is safe and finds out.
    NoAnswer(String),
    /// TLS failed, for example because the certificate is of an authority
    /// that is not trusted. When it failed in the handshake, as it does then,
    /// nothing was sent. A later try goes no better until a setting or the server is changed.
    Untrusted(String),
    /// The answer is longer than
    /// [`Options::max_answer`](crate::Options::max_answer).
    #[non_exhaustive]
    TooLong {
        /// The limit, in bytes.
        limit: u64,
    },
    /// The answer is not one a vcon-server gives.
    Protocol(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Settings(why) => f.write_str(why),
            Error::NotAVcon(problem) => write!(f, "this is no vCon: {problem}"),
            Error::Refused(problem) => write!(f, "the server refused: {problem}"),
            Error::Busy {
                status,
                problem,
                retry_after,
            } => {
                write!(f, "the server is too busy ({status}")?;
                if let Some(problem) = problem {
                    write!(f, ", {}", problem.name())?;
                }
                f.write_str(")")?;
                match retry_after {
                    Some(wait) => write!(f, " and asks to wait {} s", wait.as_secs()),
                    None => Ok(()),
                }
            }
            Error::NoAnswer(why) => write!(f, "no answer from the server: {why}"),
            Error::Untrusted(why) => write!(f, "TLS: {why}"),
            Error::TooLong { limit } => write!(f, "the answer is longer than {limit} bytes"),
            Error::Protocol(why) => write!(f, "this is not the answer of a vcon-server: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A refusal as vcon-server writes it: an RFC 9457 problem document. The
/// offline check makes the same ones.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    status: u16,
    members: Map<String, Value>,
}

impl Problem {
    /// The problem in the body of a refusal; `None` when it is not one of
    /// a vcon-server.
    pub(crate) fn read(status: u16, body: &[u8]) -> Option<Problem> {
        let members: Map<String, Value> = serde_json::from_slice(body).ok()?;
        let problem = Problem { status, members };
        (!problem.name().is_empty()).then_some(problem)
    }

    /// The refusal a vcon-server gives a body that Format rejects.
    pub(crate) fn rejected(rejection: &Rejection) -> Problem {
        let status = match rejection {
            Rejection::TooLarge | Rejection::TooManyValues => 413,
            _ => 422,
        };
        let mut members = Map::new();
        members.insert(
            "type".to_owned(),
            format!("{PROBLEMS}{}", rejection.slug()).into(),
        );
        members.insert("title".to_owned(), rejection.title().into());
        members.insert("status".to_owned(), status.into());
        if let Rejection::Rule(broken) = rejection
            && let Value::Object(mut rule) = violation(broken)
        {
            members.append(&mut rule);
        } else if let Some(detail) = rejection.detail() {
            members.insert("detail".to_owned(), detail.into());
        }
        Problem { status, members }
    }

    /// The refusal of a vCon that is longer than a limit.
    pub(crate) fn too_large() -> Problem {
        Problem::rejected(&Rejection::TooLarge)
    }

    /// The HTTP status.
    #[must_use]
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The last part of its type, such as `conflict`: the name of its page
    /// under <https://vcon-server.com/problems/>.
    #[must_use]
    pub fn name(&self) -> &str {
        self.text("type").strip_prefix(PROBLEMS).unwrap_or_default()
    }

    /// One line that says what is wrong.
    #[must_use]
    pub fn title(&self) -> &str {
        self.text("title")
    }

    /// What more there is to say, such as what the broken rule asks; empty
    /// when there is nothing.
    #[must_use]
    pub fn detail(&self) -> &str {
        self.text("detail")
    }

    /// The whole document.
    #[must_use]
    pub fn document(&self) -> &Map<String, Value> {
        &self.members
    }

    /// Whether it is about the vCon that was sent, so that another vCon may
    /// well be taken: a conflict, a deleted uuid, or a body that is too
    /// large or breaks a rule.
    #[must_use]
    pub fn is_about_the_vcon(&self) -> bool {
        matches!(self.status, 409 | 410 | 413 | 415 | 422)
    }

    fn text(&self, name: &str) -> &str {
        self.members
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}, {})", self.title(), self.status, self.name())?;
        for (before, name) in [(" at ", "pointer"), (": ", "detail")] {
            let text = self.text(name);
            if !text.is_empty() {
                write!(f, "{before}{text}")?;
            }
        }
        Ok(())
    }
}

/// A rule broken or advice not followed, as vcon-server writes it.
pub(crate) fn violation(found: &Violation) -> Value {
    json!({
        "rule": found.rule,
        "draft": found.version.draft(),
        "pointer": found.at.to_string(),
        "detail": stated(found.version, found.rule).unwrap_or_default(),
    })
}
