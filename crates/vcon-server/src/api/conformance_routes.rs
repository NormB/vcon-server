// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The conformance vectors of the vCon core draft (`conformance/core-04/`
//! and `conformance/core-05/`, website/content/docs/conformance.md), each
//! sent to `POST /vcons` of a server as a client sends it: a valid vector
//! is stored (201), an invalid one refused 422 with the problem type its
//! entry names. The draft requirements this server does not check yet are
//! listed, each with the reason, in the suite's `vcon-server.json`: their
//! vectors must still be stored, so that list cannot claim a gap that is
//! closed, nor hide a refusal that is new.
//!
//! The tenant of suite core-04 takes a vCon with no `vcon` member
//! (`unversioned_vcons` is `accept`): its signed vectors were written
//! before the server refused such a vCon, and their payloads cannot be
//! signed again with that member, for the suite ships no private key.
//!
//! The tenant of suite core-05 opens encrypted vCons with the suite's test
//! key, `keys/recipient.pem`, so that the vCon inside each is checked.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::tests::pipeline::{Server, server_decrypting, server_with};
use crate::access::Scope;

/// The suites, each a directory of `conformance/` named for its draft.
const SUITES: [&str; 2] = ["core-04", "core-05"];

/// What the tenant of `suite` relaxes: suite core-04 has vCons with no
/// `vcon` member (the module's comment says why), suite core-05 none.
fn allow(suite: &str) -> vcon::rules::Allow {
    vcon::rules::Allow::default().with_unversioned(suite == "core-04")
}

/// The directory of `suite`.
fn dir(suite: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance")
        .join(suite)
}

fn json_file(suite: &str, name: &str) -> Value {
    let path = dir(suite).join(name);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} is JSON: {e}", path.display()))
}

/// The ids of the vectors this server does not answer as the draft asks.
fn gaps(suite: &str) -> BTreeSet<String> {
    json_file(suite, "vcon-server.json")["gaps"]
        .as_array()
        .expect("vcon-server.json lists its gaps")
        .iter()
        .map(|gap| gap["id"].as_str().expect("a gap's id").to_owned())
        .collect()
}

/// The extensions the manifest of `suite` asks the implementation under
/// test to support, for the vectors that list one in `critical`; none when
/// the manifest names none.
fn supported(manifest: &Value) -> Vec<&str> {
    manifest["supported_critical"]
        .as_array()
        .map(|names| {
            names
                .iter()
                .map(|name| name.as_str().expect("an extension's name"))
                .collect()
        })
        .unwrap_or_default()
}

/// The suite's test key that opens its encrypted vectors, where it has
/// one in PKCS #8 PEM.
fn recipient(suite: &str) -> Option<vcon::decrypt::RsaOaepKey> {
    use rustls::pki_types::pem::PemObject;
    let pem = std::fs::read(dir(suite).join("keys/recipient.pem")).ok()?;
    let der = rustls::pki_types::PrivatePkcs8KeyDer::from_pem_slice(&pem).expect("PKCS #8 PEM");
    Some(vcon::decrypt::RsaOaepKey::from_pkcs8(der.secret_pkcs8_der()).expect("an RSA key"))
}

/// The bytes a client sends for `vector` of `suite`: its file, gzipped
/// when it says so.
fn body(suite: &str, vector: &Value) -> Vec<u8> {
    let file = vector["file"].as_str().expect("a vector's file");
    let path = dir(suite).join(file);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    if vector["gzip"] == Value::Bool(true) {
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(&bytes).expect("gzip");
        z.finish().expect("gzip")
    } else {
        bytes
    }
}

async fn post(s: &Server, token: &str, suite: &str, vector: &Value) -> reqwest::Response {
    let mut request = s.client().post(s.url("/vcons")).bearer_auth(token);
    if let Some(media_type) = vector["media_type"].as_str() {
        request = request.header("content-type", media_type);
    }
    request
        .body(body(suite, vector))
        .send()
        .await
        .expect("an answer")
}

/// What the server answered: `accept` for a store, or the refusal's status
/// and problem type, with the rule the problem names when it names one.
async fn outcome(answer: reqwest::Response) -> String {
    let status = answer.status().as_u16();
    if status == 201 {
        return "accept".to_owned();
    }
    let document: Value = serde_json::from_str(&answer.text().await.expect("a body"))
        .expect("a refusal is a problem document");
    let name = document["type"]
        .as_str()
        .and_then(|url| url.strip_prefix("https://vcon-server.com/problems/"))
        .expect("a problem type");
    refusal(status, name, document["rule"].as_str())
}

/// A refusal as this test compares it.
fn refusal(status: u16, problem: &str, rule: Option<&str>) -> String {
    match rule {
        Some(rule) => format!("{status} {problem}, rule {rule}"),
        None => format!("{status} {problem}"),
    }
}

/// What the manifest asks of the answer to `vector`.
fn expected(vector: &Value, gaps: &BTreeSet<String>) -> String {
    let id = vector["id"].as_str().expect("a vector's id");
    match vector["expect"].as_str() {
        Some("accept") => "accept".to_owned(),
        Some("refuse") if gaps.contains(id) => "accept".to_owned(),
        Some("refuse") => refusal(
            422,
            vector["problem"]
                .as_str()
                .expect("a refused vector names its problem"),
            vector["rule"].as_str(),
        ),
        other => panic!("{id}: expect is accept or refuse, not {other:?}"),
    }
}

#[tokio::test]
async fn every_vector_is_answered_as_the_draft_asks_but_the_listed_gaps() {
    for suite in SUITES {
        let manifest = json_file(suite, "manifest.json");
        let vectors = manifest["vectors"].as_array().expect("a list of vectors");
        let gaps = gaps(suite);
        let s = match recipient(suite) {
            Some(key) => server_decrypting(&supported(&manifest), key).await,
            None => server_with(&supported(&manifest)).await,
        };
        if suite == "core-04" {
            s.tenants
                .set_settings(
                    crate::audit::Actor::Cli,
                    s.tenant,
                    &serde_json::json!({"unversioned_vcons": "accept"}),
                )
                .expect("a setting");
        }
        let writer = s.key(&[Scope::Write]);
        let mut wrong = BTreeMap::new();
        for vector in vectors {
            let id = vector["id"].as_str().expect("a vector's id");
            let want = expected(vector, &gaps);
            let got = outcome(post(&s, &writer, suite, vector).await).await;
            if got != want {
                wrong.insert(id.to_owned(), format!("expected {want}, got {got}"));
            }
        }
        assert!(
            wrong.is_empty(),
            "vectors answered otherwise than conformance/{suite} says: {wrong:#?}"
        );
    }
}

#[test]
fn an_accepted_vector_is_read_in_the_form_its_entry_names() {
    let limits = vcon::read::Limits::new(1 << 24);
    for suite in SUITES {
        let manifest = json_file(suite, "manifest.json");
        let supported: BTreeSet<String> = supported(&manifest)
            .into_iter()
            .map(str::to_owned)
            .collect();
        for vector in manifest["vectors"].as_array().expect("a list of vectors") {
            if vector["expect"] != "accept" {
                continue;
            }
            let id = vector["id"].as_str().expect("a vector's id");
            let found = vcon::read::inspect_allowing(
                &body(suite, vector),
                vector["media_type"].as_str(),
                &limits,
                &supported,
                allow(suite),
            )
            .unwrap_or_else(|e| panic!("{suite}/{id}: read: {e:?}"));
            assert_eq!(
                Some(found.form.as_str()),
                vector["form"].as_str(),
                "{suite}/{id}: its form"
            );
            assert_eq!(
                found.gzip,
                vector["gzip"] == Value::Bool(true),
                "{suite}/{id}: gzipped as its entry says"
            );
        }
    }
}
