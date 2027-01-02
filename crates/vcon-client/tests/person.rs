// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `person find` against a real server: the list, what it says of what was
//! left out, and that it repeats nothing of who was asked for.

mod common;

use std::path::Path;
use std::process::Command;

use common::{Ran, Server, answer, damage, run, uuid};
use serde_json::{Value, json};

/// Stores vCon `n`, whose one party has this number.
fn store(server: &Server, n: u64, tel: &str) {
    let vcon = format!(
        "{{\"vcon\":\"0.5.0\",\"uuid\":\"{}\",\"created_at\":\"2026-10-23T00:00:00Z\",\
         \"parties\":[{{\"tel\":\"{tel}\"}}]}}",
        uuid(n)
    );
    server.client().store(vcon.as_bytes()).expect("stored");
}

/// The command for the caller, with a key that has `legal`.
fn find(server: &Server) -> Command {
    let person = server.path("person.json");
    std::fs::write(&person, r#"{"tel": ["+1 555 555 0101"]}"#).expect("written");
    let mut command = server.program();
    command
        .arg("--key-file")
        .arg(server.path("legal.token"))
        .args(["person", "find", "--person"])
        .arg(&person);
    command
}

fn lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .expect("the list")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a line is JSON"))
        .collect()
}

fn names_nobody(text: &str) {
    for part in ["5550101", "555 0101", "555-0101"] {
        assert!(!text.contains(part), "no number: {text}");
    }
}

#[test]
fn the_list_is_for_its_owner_and_ends_with_its_counts() {
    let server = Server::start();
    store(&server, 1, "+15555550101");
    store(&server, 2, "555-0101");
    store(&server, 3, "+12025550142");
    let out = server.path("list.jsonl");
    let ran = run(find(&server).arg("--out").arg(&out));
    assert_eq!(ran.code, 0, "{}", ran.report);
    assert!(ran.stdout.is_empty(), "the list is in the file alone");
    let list = lines(&out);
    let found: Vec<_> = list[..2]
        .iter()
        .map(|line| (line["uuid"].clone(), line["match"].clone()))
        .collect();
    assert_eq!(
        found,
        [
            (json!(uuid(1)), json!("certain")),
            (json!(uuid(2)), json!("possible"))
        ],
        "the two"
    );
    assert_eq!(
        (
            &list[2]["result"],
            &list[2]["complete"],
            &list[2]["looked_at"]
        ),
        (&json!("end"), &json!(true), &json!(3)),
        "the last line"
    );
    let file = std::fs::metadata(&out).expect("a file").permissions();
    let bits = std::os::unix::fs::PermissionsExt::mode(&file) & 0o777;
    assert_eq!(bits, 0o600, "for its owner only");
    names_nobody(&std::fs::read_to_string(&out).expect("the list"));
    names_nobody(&ran.report.to_string());
    let again = run(find(&server).arg("--out").arg(&out));
    assert_eq!(again.code, 1, "a list that is there is not written over");
    assert_eq!(lines(&out).len(), 3, "it is kept");
}

#[test]
fn a_version_that_was_not_looked_into_is_named_and_changes_the_exit_code() {
    let server = Server::start();
    store(&server, 1, "+15555550101");
    damage(&server.objects()[0]);
    let ran = run(&mut find(&server));
    assert_eq!(ran.code, 10, "{}", ran.report);
    let list = ran.lines();
    assert_eq!(
        (&list[0]["result"], &list[0]["why"], &list[0]["uuid"]),
        (
            &json!("not-looked-into"),
            &json!("damaged"),
            &json!(uuid(1))
        ),
        "its line"
    );
    assert_eq!(list[1]["complete"], false, "the last line says so");
}

fn notes(ran: &Ran) -> String {
    ran.report["notes"].to_string()
}

#[test]
fn a_part_that_an_erasure_would_leave_is_told() {
    let server = Server::start();
    let vcon = json!({
        "vcon": "0.4.0", "uuid": uuid(1), "created_at": "2026-10-23T00:00:00Z",
        "parties": [{"name": "Agent"}],
        "analysis": [{"type": "summary", "vendor": "example", "mediatype": "text/plain",
            "encoding": "none", "body": "call +15555550101"}],
    });
    server
        .client()
        .store(vcon.to_string().as_bytes())
        .expect("stored");
    let ran = run(&mut find(&server));
    assert_eq!(ran.code, 0, "{}", ran.report);
    assert_eq!(
        ran.lines()[0]["not_attributed"],
        json!({"analysis": [0]}),
        "its line"
    );
    assert!(
        notes(&ran).contains("1 version names the person in a part that belongs to nobody"),
        "{}",
        ran.report
    );
}

#[test]
fn a_run_that_ends_early_never_looks_complete() {
    let server = Server::start();
    let part = json!({
        "found": [], "looked_at": 7, "recordings_without_text": 2, "files": 0, "elsewhere": 1,
        "not_looked_into": {"encrypted": []}, "next": "AAAA",
    });
    let refused = json!({
        "type": "https://vcon-server.com/problems/forbidden", "title": "Forbidden", "status": 403,
    });
    let front = server.behind(vec![
        answer(
            "200 OK",
            "content-type: application/json\r\n",
            &part.to_string(),
        ),
        answer(
            "403 Forbidden",
            "content-type: application/problem+json\r\n",
            &refused.to_string(),
        ),
    ]);
    let ran = run(find(&server).args(["--url", &front.url()]));
    assert_eq!(ran.code, 5, "why it stopped: {}", ran.report);
    let last = ran.lines().pop().expect("a last line");
    assert_eq!(
        (&last["complete"], &last["looked_at"]),
        (&json!(false), &json!(7)),
        "not complete"
    );
    assert_eq!(
        (&last["next"], &ran.report["next"]),
        (&json!("AAAA"), &json!("AAAA")),
        "where another run goes on"
    );
    let notes = notes(&ran);
    for said in [
        "This list is not complete",
        "2 recordings have no transcript: what was said in them was not searched.",
        "1 body is held at a url",
        "No country was given",
        "Backups, exports and other systems were not searched.",
    ] {
        assert!(notes.contains(said), "{said:?} in {notes}");
    }
}

#[test]
fn a_run_goes_on_where_another_ended_and_says_so() {
    let server = Server::start();
    let rest = json!({
        "found": [], "looked_at": 2, "recordings_without_text": 0, "files": 0, "elsewhere": 0,
        "not_looked_into": {}, "next": null,
    });
    let front = server.behind(vec![answer(
        "200 OK",
        "content-type: application/json\r\n",
        &rest.to_string(),
    )]);
    let mut asked = find(&server);
    std::fs::write(
        server.path("person.json"),
        r#"{"tel": ["555 555 0101"], "country": "+1"}"#,
    )
    .expect("written");
    let ran = run(asked.args(["--after", "AAAA", "--url", &front.url()]));
    assert_eq!(ran.code, 0, "{}", ran.report);
    assert!(ran.report.get("next").is_none(), "it came to the end");
    let notes = notes(&ran);
    for said in ["begins where another run ended", "of country 1."] {
        assert!(notes.contains(said), "{said:?} in {notes}");
    }
}

/// The server refuses a place that is none of this person's run.
#[test]
fn a_place_of_another_run_is_refused() {
    let server = Server::start();
    let mut asked = find(&server);
    let ran = run(asked.args(["--after", "AAAA"]));
    assert_eq!(ran.code, 2, "{}", ran.report);
    assert_eq!(ran.report["next"], "AAAA", "where it was to go on");
    // A number put where the country belongs is not repeated either.
    std::fs::write(
        server.path("person.json"),
        r#"{"tel": ["+15555550101"], "country": "5555550101"}"#,
    )
    .expect("written");
    let ran = run(&mut asked);
    assert_eq!(ran.code, 2, "{}", ran.report);
    names_nobody(&ran.report.to_string());
}

#[test]
fn a_list_or_a_person_that_others_can_read_is_told() {
    let server = Server::start();
    let mode = |path: &Path, mode| {
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        std::fs::set_permissions(path, mode).expect("chmod");
    };
    for (bits, told) in [(0o644, true), (0o600, false)] {
        let mut asked = find(&server);
        let out = server.path("shell.jsonl");
        let file = std::fs::File::create(&out).expect("a file");
        mode(&out, bits);
        mode(&server.path("person.json"), bits);
        let ended = asked.stdout(file).output().expect("it runs");
        assert!(ended.status.success(), "it runs all the same");
        let list = std::fs::read_to_string(&out).expect("the list");
        for what in ["the file of the list", "the file of the person"] {
            assert_eq!(list.contains(what), told, "{what}, mode {bits:o}: {list}");
        }
    }
}

#[test]
fn a_person_that_cannot_be_read_is_refused_and_not_repeated() {
    let server = Server::start();
    let person = server.path("wrong.json");
    for text in [
        "{\"tel\": [\"+1 555 555 0101\"",
        "{\"tel\": \"+1 555 555 0101\"}",
        "[]",
    ] {
        std::fs::write(&person, text).expect("written");
        let ran = run(server
            .program()
            .arg("--key-file")
            .arg(server.path("legal.token"))
            .args(["person", "find", "--person"])
            .arg(&person));
        assert_eq!(ran.code, 2, "{text}: {}", ran.report);
        names_nobody(&ran.report.to_string());
    }
}

#[test]
fn a_key_without_the_scope_legal_is_refused() {
    let server = Server::start();
    let person = server.path("person.json");
    std::fs::write(&person, r#"{"name": ["Caller Example"]}"#).expect("written");
    let ran = run(server
        .program()
        .args(["person", "find", "--person"])
        .arg(&person));
    assert_eq!(ran.code, 5, "{}", ran.report);
    assert_eq!(
        ran.report["complete"], false,
        "and the list is not complete"
    );
}
