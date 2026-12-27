// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The offline check: the rules vcon-server holds a vCon to when it is
//! sent, from the same crate, and refusals in the same words.

use std::collections::BTreeSet;

use serde_json::Value;
use uuid::Uuid;
use vcon::Form;
use vcon::read::{Inspection, Limits, Rejection, inspect_allowing, inspect_stored};
use vcon::rules::{Allow, Version};

use crate::Problem;
use crate::error::violation;

/// The two bytes a gzip file starts with.
const GZIP: [u8; 2] = [0x1f, 0x8b];

/// The media type a body is sent with: by its first bytes, as the server
/// would tell it.
pub(crate) fn media_type(body: &[u8]) -> &'static str {
    if body.starts_with(&GZIP) {
        "application/vcon+gzip"
    } else {
        "application/vcon"
    }
}

/// What the server is set to take. The defaults are vcon-server's.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Rules {
    /// The longest body, in bytes (`limits.body`): 16 MiB.
    pub body: u64,
    /// The most bytes that inflating a gzipped body may give
    /// (`limits.inflated`): 64 MiB.
    pub inflated: u64,
    /// The extensions that a vCon may name in `critical`: none.
    pub supported: BTreeSet<String>,
    /// The rules that a tenant's settings relax: none.
    pub allow: Allow,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules {
            body: 16 << 20,
            inflated: 64 << 20,
            supported: BTreeSet::new(),
            allow: Allow::default(),
        }
    }
}

/// What a vCon is, by the rules it was read with.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Checked {
    /// Whether it is unsigned, signed or encrypted. No signature is
    /// verified and nothing is decrypted.
    pub form: Form,
    /// Whether it is gzipped.
    pub gzip: bool,
    /// Its uuid.
    pub uuid: Uuid,
    /// The version of the vCon syntax it is written in.
    pub syntax: Version,
    /// What its draft asks with SHOULD and the vCon leaves out.
    pub warnings: Vec<Warning>,
}

/// Advice of the draft that a vCon does not follow. It is no refusal.
#[derive(Debug, Clone, PartialEq)]
pub struct Warning(Value);

impl Warning {
    /// The object, as vcon-server writes it: `rule`, `draft`, `pointer` and
    /// `detail`.
    #[must_use]
    pub fn document(&self) -> &Value {
        &self.0
    }

    /// The id of the rule, such as `4.4.7-should-validation`.
    #[must_use]
    pub fn rule(&self) -> &str {
        self.0["rule"].as_str().unwrap_or_default()
    }

    pub(crate) fn of(value: Value) -> Warning {
        Warning(value)
    }
}

/// Checks `body` as a vcon-server does when it is sent there, with no
/// network. What only the server can judge is not checked: whether the uuid
/// is taken, trusted keys, and the settings of the tenant.
///
/// # Errors
///
/// The [`Problem`] the server would answer with.
pub fn check(body: &[u8], rules: &Rules) -> Result<Checked, Problem> {
    if body.len() as u64 > rules.body {
        return Err(Problem::too_large());
    }
    inspect(body, rules)
        .map(Checked::from)
        .map_err(|rejection| Problem::rejected(&rejection))
}

impl From<Inspection> for Checked {
    fn from(found: Inspection) -> Checked {
        Checked {
            form: found.form,
            gzip: found.gzip,
            uuid: found.uuid,
            syntax: found.version,
            warnings: found.warnings.iter().map(violation).map(Warning).collect(),
        }
    }
}

fn inspect(body: &[u8], rules: &Rules) -> Result<Inspection, Rejection> {
    let limits = Limits::new(rules.inflated);
    let media = Some(media_type(body));
    inspect_allowing(body, media, &limits, &rules.supported, rules.allow)
}

/// What `body` is, whatever a server is set to take: every rule that can be
/// relaxed is, and every extension it names is supported. A vCon with more
/// signatures or recipients than a server takes now is told too: one stored
/// before release 0.7.3 is still there.
pub(crate) fn identify(body: &[u8], inflated: u64) -> Result<Checked, Problem> {
    let mut rules = Rules {
        body: u64::MAX,
        inflated,
        allow: Allow::default()
            .with_unversioned(true)
            .with_unlisted_members(true),
        supported: BTreeSet::new(),
    };
    if let Err(Rejection::UnsupportedCritical(names)) = inspect(body, &rules) {
        rules.supported.extend(names);
    }
    let found = match inspect(body, &rules) {
        Err(Rejection::TooManySignatures(_) | Rejection::TooManyRecipients(_)) => {
            inspect_stored(body, &Limits::new(inflated))
        }
        read => read,
    };
    found
        .map(Checked::from)
        .map_err(|rejection| Problem::rejected(&rejection))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Rules, check, identify};

    const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

    #[test]
    fn a_vcon_past_a_limit_is_refused_with_the_number_and_still_identified() {
        // {"vcon":"0.4.0","uuid":"<UUID>","created_at":"2026-10-25T12:00:00Z"}
        let payload = "eyJ2Y29uIjoiMC40LjAiLCJ1dWlkIjoiMDFhMDdkYTgtYzJiYi04M2U1LWI5YTItMjc5Z\
                       TBkMTZiYzQ2IiwiY3JlYXRlZF9hdCI6IjIwMjYtMTAtMjVUMTI6MDA6MDBaIn0";
        let signed = json!({"payload": payload, "signatures": vec![json!({}); 17]});
        let encrypted = json!({
            "unprotected": {"uuid": UUID}, "iv": "AA", "ciphertext": "AA", "tag": "AA",
            "recipients": vec![json!({}); 65]
        });
        for (vcon, says) in [
            (
                signed,
                "A signed layer has 17 signatures, and at most 16 are taken.",
            ),
            (
                encrypted,
                "The encrypted vCon has 65 recipients, and at most 64 are taken.",
            ),
        ] {
            let body = vcon.to_string();
            let refused = check(body.as_bytes(), &Rules::default()).expect_err(says);
            assert_eq!(refused.detail(), says, "as the server says it");
            let found = identify(body.as_bytes(), 1 << 20).expect(says);
            assert_eq!(found.uuid.to_string(), UUID, "{says}");
        }
        let broken = json!({"payload": payload, "signatures": []}).to_string();
        identify(broken.as_bytes(), 1 << 20).expect_err("no server ever stored this");
    }

    /// Each crate is published at the workspace's version, and this one needs
    /// what the `vcon` beside it has: an older one on crates.io may lack it.
    #[test]
    fn the_vcon_crate_it_asks_for_is_the_one_of_the_same_release() {
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let manifest: toml::Table = std::fs::read_to_string(manifest)
            .expect("the manifest")
            .parse()
            .expect("TOML");
        assert_eq!(
            manifest["dependencies"]["vcon"]["version"].as_str(),
            Some(env!("CARGO_PKG_VERSION")),
            "raise it with the version of the workspace"
        );
    }
}
