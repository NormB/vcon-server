// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `check` says what the server says, in the server's words: every vector of
//! the conformance suites is checked offline and sent to a real server.

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};

use common::{Server, program, run, vcon, vcon_with};
use serde_json::{Value, json};
use vcon_client::{Error, Rules, check};

fn vectors() -> Vec<PathBuf> {
    let suites = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    let mut found = Vec::new();
    for suite in ["core-04", "core-05"] {
        for kind in ["valid", "invalid"] {
            let folder = suites.join(suite).join(kind);
            for entry in std::fs::read_dir(folder).expect("a suite") {
                found.push(entry.expect("an entry").path());
            }
        }
    }
    found.sort();
    found
}

/// Bodies that are no vCon at all, which the suites do not have.
fn more() -> Vec<(&'static str, Vec<u8>)> {
    let zeros = {
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gzip.write_all(&vec![b' '; (64 << 20) + 1])
            .expect("compresses");
        gzip.finish().expect("compresses")
    };
    let deep = "[".repeat(65) + &"]".repeat(65);
    let two = br#"{"payload":"","signatures":[],"ciphertext":"","recipients":[]}"#;
    let mut critical: Value = serde_json::from_slice(&vcon(1)).expect("JSON");
    critical["extensions"] = json!(["example-extension"]);
    critical["critical"] = json!(["example-extension"]);
    vec![
        ("empty", Vec::new()),
        ("an array", b"[]".to_vec()),
        ("a cut gzip", vec![0x1f, 0x8b, 0]),
        ("a gzip bomb", zeros),
        ("too deep", deep.into_bytes()),
        ("two forms", two.to_vec()),
        ("no form", b"{}".to_vec()),
        ("a member twice", br#"{"uuid":"a","uuid":"b"}"#.to_vec()),
        ("an extension", critical.to_string().into_bytes()),
    ]
}

#[test]
fn each_vector_is_judged_offline_as_the_server_judges_it() {
    let server = Server::start();
    let client = server.client();
    let mut bodies: Vec<(String, Vec<u8>)> = vectors()
        .into_iter()
        .map(|path| {
            (
                path.display().to_string(),
                std::fs::read(&path).expect("reads"),
            )
        })
        .collect();
    bodies.extend(
        more()
            .into_iter()
            .map(|(name, body)| (name.to_owned(), body)),
    );
    let (mut taken, mut refused) = (0, 0);
    for (name, body) in &bodies {
        let here = check(body, &Rules::default());
        match client.store(body) {
            Ok(stored) => {
                let found = here.unwrap_or_else(|problem| panic!("{name}: only here: {problem}"));
                assert_eq!(stored.uuid, Some(found.uuid), "{name}: the same uuid");
                if stored.new {
                    assert_eq!(stored.warnings, found.warnings, "{name}: the same warnings");
                }
                taken += 1;
            }
            Err(Error::Refused(problem)) if problem.name() == "conflict" => {
                assert!(here.is_ok(), "{name}: the server took its form");
            }
            Err(Error::Refused(problem)) => {
                assert_eq!(
                    here.as_ref().map_err(|here| here.document()),
                    Err(problem.document()),
                    "{name}: the same words"
                );
                refused += 1;
            }
            Err(error) => panic!("{name}: {error}"),
        }
    }
    assert!(
        taken > 20 && refused > 100,
        "the suites were read: {taken} taken, {refused} refused"
    );
}

#[test]
fn a_body_past_the_servers_limit_is_refused_by_both() {
    let server = Server::start();
    let long = vcon_with(1, &"x".repeat(17 << 20));
    let here = check(&long, &Rules::default()).expect_err("past 16 MiB");
    match server.client().store(&long) {
        Err(Error::Refused(problem)) => {
            assert_eq!(here.document(), problem.document(), "the same words");
        }
        other => panic!(
            "the server refuses it: {:?}",
            other.map(|stored| stored.new)
        ),
    }
}

#[test]
fn the_program_needs_no_network_and_no_client_file() {
    let dir = tempfile::tempdir().expect("a directory");
    let at = |name: &str| dir.path().join(name);
    std::fs::write(at("a.vcon"), vcon(1)).expect("written");
    let ran = run(program().arg("check").arg(at("a.vcon")));
    assert_eq!(
        (ran.code, &ran.lines()[0]["result"], &ran.report["ok"]),
        (0, &json!("ok"), &json!(1)),
        "a good vCon"
    );
    std::fs::write(at("b.json"), "{}").expect("written");
    std::fs::write(at("notes.txt"), "").expect("written");
    std::fs::write(at(".hidden.json"), "").expect("written");
    let ran = run(program().arg("check").arg(dir.path()));
    assert_eq!(ran.code, 3, "one is refused: {}", ran.report);
    assert_eq!(
        ran.results(),
        ["ok", "refused"],
        "a line for each vCon file"
    );
    assert_eq!(ran.report["ignored"], 2, "the others are counted");
    let line = ran
        .lines()
        .into_iter()
        .find(|line| line["result"] == "refused")
        .expect("the refused one");
    assert_eq!(
        line["problem"],
        json!({
            "type": "https://vcon-server.com/problems/no-form",
            "title": "The body is in no vCon form",
            "status": 422
        }),
        "the server's document"
    );
}

#[test]
fn what_a_server_or_a_tenant_is_set_to_take_can_be_said() {
    let dir = tempfile::tempdir().expect("a directory");
    let file = dir.path().join("a.json");
    let mut body: Value = serde_json::from_slice(&vcon(1)).expect("JSON");
    body.as_object_mut().expect("an object").remove("vcon");
    std::fs::write(&file, body.to_string()).expect("written");
    let code = |args: &[&str]| run(program().arg("check").arg(&file).args(args)).code;
    assert_eq!(code(&[]), 3, "vcon is missing");
    assert_eq!(code(&["--allow", "unversioned"]), 0, "the tenant takes it");

    body["vcon"] = json!("0.5.0");
    body["extensions"] = json!(["example-extension"]);
    body["critical"] = json!(["example-extension"]);
    std::fs::write(&file, body.to_string()).expect("written");
    let code = |args: &[&str]| run(program().arg("check").arg(&file).args(args)).code;
    assert_eq!(code(&[]), 3, "the extension is not supported");
    assert_eq!(
        code(&["--supports", "example-extension"]),
        0,
        "the server supports it"
    );
}

#[test]
fn a_file_that_cannot_be_read_does_not_stop_the_others() {
    let dir = tempfile::tempdir().expect("a directory");
    let good = dir.path().join("a.vcon");
    std::fs::write(&good, vcon(1)).expect("written");
    let ran = run(program()
        .arg("check")
        .arg(dir.path().join("missing.vcon"))
        .arg(&good));
    assert_eq!(ran.code, 1, "a file could not be read: {}", ran.report);
    assert_eq!(ran.results(), ["ok", "unreadable"], "both have a line");
}

#[test]
fn a_file_longer_than_the_limit_is_refused_unread() {
    let dir = tempfile::tempdir().expect("a directory");
    let file = dir.path().join("a.vcon");
    std::fs::write(&file, vcon(1)).expect("written");
    let ran = run(program().args(["check", "--max-size", "10"]).arg(&file));
    assert_eq!(
        (ran.code, &ran.lines()[0]["problem"]["status"]),
        (3, &json!(413)),
        "the server's words for it"
    );
}
