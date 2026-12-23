// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The check: `vcon::read` decides, and its answer is put in words.

use std::borrow::Cow;
use std::collections::BTreeSet;

use serde_json::json;
use vcon::read::{Limits, Rejection, inspect_allowing};
use vcon::rules::{Allow, Violation, stated};

use crate::VCON_INVALID;
use crate::border::Failure;

/// How to judge a body.
#[derive(Debug)]
pub(crate) struct Rules<'a> {
    pub(crate) content_type: Option<&'a str>,
    pub(crate) inflated: u64,
    pub(crate) supported: BTreeSet<String>,
    pub(crate) allow: Allow,
}

/// Checks `body`, and gives its warnings as a JSON array when they are
/// `wanted`.
pub(crate) fn check(
    body: &[u8],
    rules: &Rules<'_>,
    wanted: bool,
) -> Result<Option<Vec<u8>>, Failure> {
    let limits = Limits::new(rules.inflated);
    let found = inspect_allowing(
        body,
        rules.content_type,
        &limits,
        &rules.supported,
        rules.allow,
    )
    .map_err(|rejection| refused(&rejection))?;
    Ok(wanted.then(|| warnings(&found.warnings)))
}

/// The refusal as vcon-server answers it: the last part of the problem type,
/// and of a broken rule its id, its place and what it asks.
fn refused(rejection: &Rejection) -> Failure {
    let (rule, at, text) = match rejection {
        Rejection::Rule(broken) => (
            broken.rule,
            broken.at.to_string(),
            stated(broken.version, broken.rule).unwrap_or(rejection.title()),
        ),
        _ => ("", String::new(), rejection.title()),
    };
    Failure {
        result: VCON_INVALID,
        kind: rejection.slug(),
        rule,
        at,
        text: Cow::Borrowed(text),
    }
}

fn warnings(found: &[Violation]) -> Vec<u8> {
    let list: serde_json::Value = found
        .iter()
        .map(|warning| {
            json!({
                "rule": warning.rule,
                "kind": warning.kind.slug(),
                "at": warning.at.to_string(),
                "text": stated(warning.version, warning.rule).unwrap_or(warning.kind.title()),
            })
        })
        .collect();
    list.to_string().into_bytes()
}
