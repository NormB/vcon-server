// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `get`, `list` and `verify` against a real server.

mod common;

use common::{Server, answer, folder, program, run, uuid, vcon, vcon_with};
use serde_json::json;
use vcon_client::{Client, Error, Filter};

#[test]
fn a_vcon_is_read_back_byte_for_byte() {
    let server = Server::start();
    server.client().store(&vcon(1)).expect("stored");
    let ran = run(server.program().args(["get", &uuid(1)]));
    assert_eq!(ran.code, 0, "{}", ran.report);
    assert!(ran.stdout == vcon(1), "standard output is the vCon alone");
    let out = server.path("out.vcon");
    let to_file = || {
        run(server
            .program()
            .args(["get", &uuid(1).to_uppercase(), "--out"])
            .arg(&out))
    };
    assert_eq!(to_file().code, 0, "to a file");
    assert!(std::fs::read(&out).expect("reads") == vcon(1), "the same");
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &std::fs::metadata(&out).expect("a file").permissions(),
    );
    assert_eq!(mode & 0o777, 0o600, "for its owner only");
    std::fs::write(&out, "mine").expect("written");
    assert_eq!(
        to_file().code,
        1,
        "a file that is there is not written over"
    );
    assert_eq!(std::fs::read(&out).expect("reads"), b"mine", "it is kept");
}

#[test]
fn a_vcon_that_is_not_there_leaves_no_file() {
    let server = Server::start();
    let out = server.path("out.vcon");
    let ran = run(server.program().args(["get", &uuid(1), "--out"]).arg(&out));
    assert_eq!(
        (ran.code, &ran.report["problem"]["status"]),
        (6, &json!(404)),
        "not there"
    );
    assert!(!out.exists(), "no empty file stays");
    let wrong = server.program().args(["get", "not-a-uuid"]).output();
    let wrong = wrong.expect("it runs").status.code();
    assert_eq!(wrong, Some(2), "that is no uuid");
}

#[test]
fn a_file_that_cannot_be_written_whole_is_not_left_there() {
    let server = Server::start();
    let long = vcon_with(1, &"x".repeat(5000));
    server.client().store(&long).expect("stored");
    let out = server.path("out.vcon");
    let ran = run(common::with_a_full_disk(&server)
        .args(["get", &uuid(1), "--out"])
        .arg(&out));
    assert_eq!(ran.code, 1, "the file is full: {}", ran.report);
    assert!(!out.exists(), "no part of a vCon stays");
}

#[test]
fn a_file_that_cannot_be_made_costs_no_read() {
    let server = Server::start();
    server.client().store(&vcon(1)).expect("stored");
    let front = server.behind(Vec::new());
    let ran = run(server
        .program()
        .args(["--url", &front.url(), "get", &uuid(1), "--out"])
        .arg(server.path("no/such/folder/out.vcon")));
    assert_eq!(ran.code, 1, "the folder is not there: {}", ran.report);
    assert_eq!(
        front.connections(),
        0,
        "the server was not asked, so it records no read"
    );
}

/// The report's digest is of what was written, on standard output and in a
/// file, so that anyone can compare it.
#[test]
fn the_digest_of_a_masked_view_is_of_what_was_written() {
    let server = Server::start();
    let mut body: serde_json::Value = serde_json::from_slice(&vcon(1)).expect("JSON");
    body["parties"] = json!([{"mailto": "a@b\u{fc}cher.example"}]);
    server
        .client()
        .store(body.to_string().as_bytes())
        .expect("stored");
    let out = server.path("view.json");
    let get = |more: &[&str]| {
        run(server
            .program()
            .args(["get", &uuid(1), "--masked"])
            .args(more))
    };
    let shown = get(&[]);
    let kept = get(&["--out", out.to_str().expect("text")]);
    let file = std::fs::read(&out).expect("a file");
    assert!(shown.stdout == file && file.is_ascii(), "the same text");
    assert!(
        String::from_utf8_lossy(&file).contains("\\u00fc"),
        "the view has a letter that is escaped"
    );
    let output = std::process::Command::new("sha256sum")
        .arg(&out)
        .output()
        .expect("sha256sum");
    let digest = String::from_utf8(output.stdout).expect("text");
    for ran in [shown, kept] {
        let told = ran.report["sha256"].as_str().expect("a digest");
        assert!(digest.starts_with(told), "the digest of the file: {told}");
        assert_eq!(ran.report["bytes"], file.len(), "and its length");
    }
}

#[test]
fn a_masked_view_is_read_as_such() {
    let server = Server::start();
    server
        .client()
        .store(&vcon_with(1, "hidden words"))
        .expect("stored");
    let ran = run(server.program().args(["get", &uuid(1), "--masked"]));
    assert_eq!(ran.lines()[0]["form"], "unsigned", "{}", ran.report);
    let shown = String::from_utf8(ran.stdout).expect("text");
    assert!(!shown.contains("hidden words"), "no content");
}

#[test]
fn every_vcon_is_listed_once_over_many_pages() {
    let server = Server::start();
    let client = server.client();
    for n in 0..7 {
        client.store(&vcon(n)).expect("stored");
    }
    let (mut seen, mut cursor) = (Vec::new(), None);
    loop {
        let page = client
            .page(&Filter::default(), 3, cursor.as_deref())
            .expect("a page");
        seen.extend(page.vcons.iter().map(|entry| entry.uuid.to_string()));
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    let newest_first: Vec<String> = (0..7).rev().map(uuid).collect();
    assert_eq!(seen, newest_first, "each once, over three pages");
}

#[test]
fn a_list_can_be_bounded_and_gone_on_with() {
    let server = Server::start();
    let client = server.client();
    for n in 0..5 {
        client.store(&vcon(n)).expect("stored");
    }
    let first = run(server.program().args(["list", "--max", "2"]));
    let next = first.report["next"].as_str().expect("a cursor").to_owned();
    let rest = run(server.program().args(["list", "--cursor", &next]));
    assert_eq!(
        (
            first.lines().len(),
            rest.lines().len(),
            &rest.report["next"]
        ),
        (2, 3, &json!(null)),
        "two, then the other three"
    );
    let since = rest.lines()[0]["stored_at"]
        .as_str()
        .expect("a time")
        .to_owned();
    let count = |args: &[&str]| run(server.program().arg("list").args(args)).lines().len();
    assert_eq!(count(&["--since", &since]), 3, "that one and newer ones");
    assert_eq!(count(&["--until", &since]), 2, "only older ones");
    let bad = run(server.program().args(["list", "--since", "yesterday"]));
    assert_eq!(bad.code, 2, "a time that is none: {}", bad.report);
}

#[test]
fn a_list_whose_reader_ends_does_not_panic() {
    let server = Server::start();
    server.client().store(&vcon(1)).expect("stored");
    let (reader, writer) = std::io::pipe().expect("a pipe");
    drop(reader);
    let output = server
        .program()
        .arg("list")
        .stdout(writer)
        .output()
        .expect("it runs");
    assert_eq!(output.status.code(), Some(1), "it says so by its status");
}

/// What the program writes to a terminal, and its exit status.
fn on_a_terminal(server: &Server, args: &str) -> (String, Option<i32>) {
    let command = format!(
        "{} --client {} {args} 2>/dev/null",
        env!("CARGO_BIN_EXE_vcon-client"),
        server.path("client.toml").display()
    );
    let output = std::process::Command::new("script")
        .args(["-qec", &command, "/dev/null"])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("script, of util-linux");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    (text, output.status.code())
}

#[test]
fn bytes_that_could_control_a_terminal_are_not_written_to_one() {
    let server = Server::start();
    // What whoever stored it may choose: the comment in a gzip header.
    let mut gzip = flate2::GzBuilder::new()
        .comment("\u{1b}]0;owned\u{7}")
        .write(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut gzip, &vcon(1)).expect("compresses");
    let gzip = gzip.finish().expect("compresses");
    server.client().store(&gzip).expect("stored");
    server.client().store(&vcon(2)).expect("stored");

    let (text, code) = on_a_terminal(&server, &format!("get {}", uuid(1)));
    assert!(!text.contains('\u{1b}'), "no escape sequence: {text:?}");
    assert_eq!(code, Some(2), "it asks for --out");
    let ran = run(server.program().args(["get", &uuid(1)]));
    assert!(ran.stdout == gzip, "a program gets every byte");

    let (text, code) = on_a_terminal(&server, &format!("get {}", uuid(2)));
    assert!(
        code == Some(0) && text.contains("0.5.0"),
        "plain text is shown: {text:?}"
    );
}

#[test]
fn an_answer_past_the_limit_is_one_vcon_that_is_not_proven() {
    let server = Server::start();
    let client = server.client();
    folder(&server.path("calls"), 0..2);
    client.store(&vcon(1)).expect("stored");
    client
        .store(&vcon_with(0, &"x".repeat(5000)))
        .expect("stored");
    assert_eq!(
        verified(&server, &["--server", "--max-size", "1000"]),
        (4, ["not-proven", "same"].map(str::to_owned).to_vec()),
        "the other one is compared"
    );
    let ran = run(server
        .program()
        .args(["--max-size", "1000", "get", &uuid(0)]));
    let message = ran.report["message"].as_str().expect("a message");
    assert!(
        ran.code == 2 && message.contains("--max-size"),
        "it names the option: {message}"
    );
}

#[test]
fn bytes_that_the_journal_does_not_have_are_not_the_same_as_noted() {
    let server = Server::start();
    folder(&server.path("calls"), 0..1);
    let journal = server.path("journal");
    let journal = journal.to_str().expect("text");
    let stored = run(server
        .program()
        .args(["store", "--journal", journal])
        .arg(server.path("calls")));
    assert_eq!(stored.code, 0, "stored");
    // Another file, stored by another way.
    std::fs::write(server.path("calls/1.vcon"), vcon(1)).expect("written");
    server.client().store(&vcon(1)).expect("stored");
    assert_eq!(
        verified(&server, &["--server", "--journal", journal]),
        (4, ["not-in-journal", "same"].map(str::to_owned).to_vec()),
        "the server has them, and the journal does not say so"
    );
}

/// The results of `verify` with these arguments.
fn verified(server: &Server, args: &[&str]) -> (i32, Vec<String>) {
    let ran = run(server
        .program()
        .arg("verify")
        .arg(server.path("calls"))
        .args(args));
    (ran.code, ran.results())
}

#[test]
fn files_are_compared_with_the_server_and_with_the_journal() {
    let server = Server::start();
    folder(&server.path("calls"), 0..3);
    let journal = server.path("journal");
    let journal = journal.to_str().expect("text");
    let ran = run(server
        .program()
        .args(["store", "--journal", journal])
        .arg(server.path("calls")));
    assert_eq!(ran.code, 0, "stored");
    let both = ["--server", "--journal", journal];
    assert_eq!(
        verified(&server, &both),
        (0, vec!["same".to_owned(); 3]),
        "nothing changed"
    );

    // The file on this side changes.
    std::fs::write(server.path("calls/0.vcon"), vcon_with(0, "changed")).expect("written");
    assert_eq!(
        verified(&server, &["--journal", journal]),
        (
            4,
            ["not-in-journal", "same", "same"]
                .map(str::to_owned)
                .to_vec()
        ),
        "without a network"
    );
    assert_eq!(
        verified(&server, &["--server"]),
        (4, ["differs", "same", "same"].map(str::to_owned).to_vec()),
        "against the server"
    );
    std::fs::write(server.path("calls/0.vcon"), vcon(0)).expect("written");

    // The vCon on the server is replaced, then put back: the bytes are the
    // same, and the version is not the one that was stored.
    let client = server.client();
    for body in [vcon_with(1, "replaced"), vcon(1)] {
        let version = client
            .get(uuid(1).parse().expect("one"), None)
            .expect("there")
            .version;
        let path = format!("/vcons/{}", uuid(1));
        let tag = format!("\"{version}\"");
        let status = server.send_with("PUT", &path, "client.token", &[("if-match", &tag)], &body);
        assert_eq!(status, 200, "replaced");
        let expected = if body == vcon(1) {
            "replaced"
        } else {
            "differs"
        };
        assert_eq!(
            verified(&server, &both),
            (4, [expected, "same", "same"].map(str::to_owned).to_vec()),
            "the server's vCon changed"
        );
    }

    // And another is deleted.
    server.send(
        "DELETE",
        &format!("/vcons/{}", uuid(2)),
        "client.token",
        b"",
    );
    assert_eq!(
        verified(&server, &both),
        (
            4,
            ["missing", "replaced", "same"].map(str::to_owned).to_vec()
        ),
        "it is gone"
    );
}

#[test]
fn a_stored_object_that_was_changed_on_the_servers_disk_is_damaged() {
    let server = Server::start();
    folder(&server.path("calls"), 0..1);
    server.client().store(&vcon(0)).expect("stored");
    common::damage(&server.objects()[0]);
    assert_eq!(
        verified(&server, &["--server"]),
        (4, vec!["damaged".to_owned()]),
        "the server refuses to return it"
    );
}

#[test]
fn a_purpose_is_sent_and_a_consent_that_allows_less_is_not_proof() {
    let server = Server::start();
    folder(&server.path("calls"), 0..1);
    server.client().store(&vcon(0)).expect("stored");
    let status = server.send_with(
        "PUT",
        "/tenant/settings",
        "admin.token",
        &[("content-type", "application/json")],
        br#"{"consent_required": true}"#,
    );
    assert_eq!(status, 200, "the tenant requires consent");
    let ran = run(server
        .program()
        .args(["verify", "--server"])
        .arg(server.path("calls")));
    assert_eq!(ran.code, 5, "a purpose is needed: {}", ran.report);
    let listed = |args: &[&str]| run(server.program().arg("list").args(args));
    let ran = listed(&[]);
    assert_eq!(ran.code, 5, "a list needs one too: {}", ran.report);
    let ran = listed(&["--purpose", "support"]);
    assert_eq!((ran.code, ran.lines().len()), (0, 0), "no record yet");
    for (scope, code, result) in [("summary", 4, "not-proven"), ("full", 0, "same")] {
        let record = format!("{{\"purposes\":[\"support\"],\"scope\":\"{scope}\"}}");
        let status = server.send_with(
            "PUT",
            &format!("/vcons/{}/consent", uuid(0)),
            "client.token",
            &[("content-type", "application/json")],
            record.as_bytes(),
        );
        assert_eq!(status, 200, "a consent record");
        assert_eq!(
            verified(&server, &["--server", "--purpose", "support"]),
            (code, vec![result.to_owned()]),
            "scope {scope}"
        );
        for (purpose, count) in [("support", 1), ("billing", 0)] {
            let ran = listed(&["--purpose", purpose]);
            assert_eq!(ran.lines().len(), count, "{purpose}, scope {scope}");
        }
    }
}

#[test]
fn a_signed_and_an_encrypted_vcon_are_compared_and_what_is_not_checked_is_said() {
    let server = Server::start();
    let suite = concat!(env!("CARGO_MANIFEST_DIR"), "/../../conformance/core-05");
    let text = std::fs::read(format!("{suite}/manifest.json")).expect("the suite");
    let manifest: serde_json::Value = serde_json::from_slice(&text).expect("JSON");
    for (form, not_checked) in [
        ("signed", json!(["signature"])),
        ("encrypted", json!(["signature", "content"])),
    ] {
        let vector = manifest["vectors"]
            .as_array()
            .expect("vectors")
            .iter()
            .find(|vector| vector["expect"] == "accept" && vector["form"] == form)
            .expect("a vector of the form");
        let file = format!("{suite}/{}", vector["file"].as_str().expect("a file"));
        assert_eq!(
            run(server.program().args(["store", &file])).code,
            0,
            "{form}"
        );
        let ran = run(server.program().args(["verify", "--server", &file]));
        let line = &ran.lines()[0];
        assert_eq!(
            (&line["result"], &line["form"], &line["not_checked"]),
            (&json!("same"), &json!(form), &not_checked),
            "the bytes are the same, and no more is claimed"
        );
    }
}

#[test]
fn a_gzipped_vcon_can_be_verified_past_the_default_bound_when_asked() {
    let server = Server::start_with("[limits]\ninflated = 104857600\n");
    let long = vcon_with(1, &"x".repeat(65 << 20));
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut gzip, &long).expect("compresses");
    let file = server.path("1.vcon.gz");
    std::fs::write(&file, gzip.finish().expect("compresses")).expect("written");
    let verify = |more: &[&str]| {
        run(server
            .program()
            .args(["verify", "--server"])
            .arg(&file)
            .args(more))
    };
    assert_eq!(
        run(server.program().arg("store").arg(&file)).code,
        0,
        "the server takes it"
    );
    assert_eq!(verify(&[]).results(), ["not-a-vcon"], "64 MiB is the bound");
    let ran = verify(&["--max-inflated", "104857600"]);
    assert_eq!(
        (ran.code, ran.results()),
        (0, vec!["same".to_owned()]),
        "raised"
    );
}

/// A server that stored such a vCon before the limit still has it. The
/// stand-in answers as it does.
#[test]
fn a_vcon_past_a_limit_of_today_is_compared_with_the_one_stored_before_it() {
    let server = Server::start();
    let long = json!({
        "unprotected": {"uuid": uuid(1)}, "iv": "AA", "ciphertext": "AA", "tag": "AA",
        "recipients": vec![json!({}); 65]
    })
    .to_string();
    let file = server.path("1.vcon");
    std::fs::write(&file, &long).expect("written");
    let ran = run(server.program().args(["verify", "--server"]).arg(&file));
    assert_eq!(
        ran.results(),
        ["missing"],
        "this server is asked, and has none"
    );
    let stored = answer(
        "200 OK",
        "content-type: application/vcon\r\netag: \"000102030405060708090a0b0c0d0e0f\"\r\n",
        &long,
    );
    let front = server.behind(vec![stored]);
    let client = Client::new(&front.url(), &server.key(), &server.options()).expect("a client");
    let verified = client.verify(long.as_bytes(), None).expect("compared");
    assert!(verified.same, "the very bytes it stored: {verified:?}");
}

#[test]
fn verify_needs_something_to_compare_with() {
    let output = program().args(["verify", "x"]).output().expect("it runs");
    assert_eq!(output.status.code(), Some(2), "a wrong command line");
    let text = String::from_utf8(output.stderr).expect("text");
    assert!(text.contains("--server"), "it names the options: {text}");
}

#[test]
fn an_answer_longer_than_the_limit_is_not_read() {
    let server = Server::start();
    let long = answer(
        "200 OK",
        "content-type: application/vcon\r\n",
        &"x".repeat(200),
    );
    let front = server.behind(vec![long]);
    let mut options = server.options();
    options.max_answer = 100;
    let client = Client::new(&front.url(), &server.key(), &options).expect("a client");
    let error = client
        .get(uuid(1).parse().expect("one"), None)
        .expect_err("too long");
    assert!(
        matches!(&error, Error::TooLong { limit: 100, .. }),
        "it names the limit: {error}"
    );
}

#[test]
fn a_server_that_never_answers_is_given_up() {
    let silent = common::stub_server::StubServer::start(|mut stream| {
        let _ = std::io::copy(&mut stream, &mut std::io::sink());
    });
    let server = Server::start();
    let mut options = server.options();
    options.timeout = std::time::Duration::from_secs(1);
    options.retry_for = std::time::Duration::ZERO;
    let url = format!("https://localhost:{}", silent.address().port());
    let client = Client::new(&url, &server.key(), &options).expect("a client");
    let started = std::time::Instant::now();
    assert!(
        matches!(client.tenant(), Err(Error::NoAnswer(..))),
        "no answer"
    );
    assert!(started.elapsed().as_secs() < 30, "the time is bounded");
}
