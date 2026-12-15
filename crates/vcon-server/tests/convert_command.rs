// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server convert` as a process: it prints the 0.5.0 syntax of the
//! unsigned 0.4.0 vCon in a file (draft-ietf-vcon-vcon-core-05, Appendix
//! A.1), refuses every other vCon with the reason on standard error, and
//! opens no data directory. What each item of the appendix becomes is
//! tested in the `vcon` library's `tests/migrate.rs`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

/// What every refusal of a vCon starts with.
const NOT_CONVERTED: &str = "vcon-server: the vCon is not converted: ";

/// The examples of core-04 the `vcon` library keeps.
const EXAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../vcon/tests/fixtures/ietf");

/// The configuration in `dir`, with the lines of `more` first. Nothing
/// reads the data directory, the master key or the certificate: `convert`
/// needs none.
fn config(dir: &Path, more: &str) -> PathBuf {
    let text = format!(
        "{more}listen = \"127.0.0.1:1\"\ndata_dir = {:?}\nmaster_key = {:?}\n\
         [tls]\ncert = \"unused.pem\"\nkey = \"unused.pem\"\n",
        dir.join("data"),
        dir.join("master.key")
    );
    let path = dir.join("vcon-server.toml");
    std::fs::write(&path, text).expect("the configuration is written");
    path
}

/// Writes `vcon` to a file in `dir` and gives its path.
fn file(dir: &Path, vcon: &Value) -> PathBuf {
    let path = dir.join("old.vcon");
    std::fs::write(&path, vcon.to_string()).expect("the vCon is written");
    path
}

/// Runs `vcon-server convert --config <config> <file>`.
fn convert(config: &Path, file: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vcon-server"))
        .args(["convert", "--config"])
        .arg(config)
        .arg(file)
        .output()
        .expect("the binary runs")
}

/// What a run that must be refused said: exit code 1, nothing printed.
fn refused(out: &Output) -> String {
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(1), "exit code 1: {said}");
    assert!(out.stdout.is_empty(), "a refusal prints nothing: {said}");
    said
}

/// A 0.4.0 vCon: a text from party 1 to party 0, and `more` besides.
fn old(more: Value) -> Value {
    let mut vcon = json!({
        "vcon": "0.4.0",
        "uuid": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
        "created_at": "2026-10-23T00:00:00Z",
        "parties": [{"tel": "+1-555-0100"}, {"tel": "+1-555-0101"}],
        "dialog": [{"type": "text", "start": "2026-10-23T00:00:00Z", "parties": [1, 0],
                    "mediatype": "text/plain", "body": "hello", "encoding": "none"}],
    });
    for (name, value) in more.as_object().expect("an object of members") {
        vcon[name] = value.clone();
    }
    vcon
}

#[test]
fn a_0_4_0_vcon_is_printed_in_0_5_0_syntax_and_nothing_is_stored() {
    let dir = tempfile::tempdir().expect("a directory");
    let from = file(dir.path(), &old(json!({})));
    let before = std::fs::read(&from).expect("the file");
    let out = convert(&config(dir.path(), ""), &from);
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "exit code 0: {said}");
    assert!(said.is_empty(), "nothing on standard error: {said}");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert_eq!(text.lines().count(), 1, "one line: {text}");
    let new: Value = serde_json::from_str(&text).expect("the line is JSON");
    assert_eq!(new["vcon"], "0.5.0", "the version of core-05");
    assert_eq!(
        new["dialog"][0]["parties"], 1,
        "A.1: a text keeps its sender only"
    );
    assert_eq!(
        new["sessions"],
        json!([{"dialog": [0]}, {"dialog": [0], "parties": [1, 0]}]),
        "A.1: a Session Object for all dialogs, and the text's with every party"
    );
    assert_eq!(
        std::fs::read(&from).expect("the file"),
        before,
        "the file read is not written"
    );
    assert!(
        !dir.path().join("data").exists(),
        "no data directory is made or opened"
    );
}

#[test]
fn a_signed_and_an_encrypted_vcon_are_refused_by_their_form() {
    let dir = tempfile::tempdir().expect("a directory");
    let config = config(dir.path(), "");
    for (name, form) in [
        ("ab_call_ext_rec_signed.vcon", "signed"),
        ("ab_call_ext_rec_encrypted.vcon", "encrypted"),
    ] {
        let said = refused(&convert(&config, &Path::new(EXAMPLES).join(name)));
        assert_eq!(
            said.trim_end(),
            format!(
                "{NOT_CONVERTED}a vCon in the {form} form cannot be migrated, because its \
                 bytes cannot change: migrate the unsigned vCon it was made from"
            ),
            "{name}: the whole line"
        );
    }
}

#[test]
fn a_transfer_without_start_is_refused_by_the_member_it_lacks() {
    let dir = tempfile::tempdir().expect("a directory");
    let vcon = old(json!({"dialog": [
        {"type": "recording", "start": "2026-10-23T00:00:00Z", "parties": [0, 1],
         "mediatype": "audio/x-wav", "url": "https://example.com/a.wav",
         "content_hash": "sha512-AA"},
        {"type": "transfer", "transferor": 0, "transferee": 1, "original": 0},
    ]}));
    let said = refused(&convert(&config(dir.path(), ""), &file(dir.path(), &vcon)));
    assert!(
        said.starts_with(NOT_CONVERTED) && said.contains("dialog[1] is a transfer without start"),
        "names the dialog and the member: {said}"
    );
}

#[test]
fn a_critical_extension_is_read_by_the_configuration() {
    let dir = tempfile::tempdir().expect("a directory");
    let from = file(dir.path(), &old(json!({"critical": ["x"]})));
    let said = refused(&convert(&config(dir.path(), ""), &from));
    assert!(
        said.starts_with(NOT_CONVERTED) && said.contains("UnsupportedCritical"),
        "an extension the configuration does not list is refused: {said}"
    );
    let out = convert(&config(dir.path(), "supported_critical = [\"x\"]\n"), &from);
    assert_eq!(
        out.status.code(),
        Some(0),
        "supported_critical lists it: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let new: Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(
        new["extensions"],
        json!(["x"]),
        "A.1: the critical extension is listed in extensions"
    );
}

#[test]
fn a_file_that_is_not_there_is_named() {
    let dir = tempfile::tempdir().expect("a directory");
    let missing = dir.path().join("none.vcon");
    let said = refused(&convert(&config(dir.path(), ""), &missing));
    assert!(
        said.starts_with(&format!(
            "vcon-server: the vCon file {} cannot be read: ",
            missing.display()
        )),
        "names the file: {said}"
    );
}

#[test]
fn a_vcon_already_in_0_5_0_is_refused() {
    let dir = tempfile::tempdir().expect("a directory");
    let from = file(dir.path(), &old(json!({"vcon": "0.5.0"})));
    let said = refused(&convert(&config(dir.path(), ""), &from));
    assert_eq!(
        said.trim_end(),
        format!(
            "{NOT_CONVERTED}the vcon member is \"0.5.0\": only a vCon of version \"0.4.0\" is \
             migrated"
        ),
        "the whole line"
    );
}
