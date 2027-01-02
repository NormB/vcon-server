// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `store`: a folder, a repeat, a journal, a server that is busy, a
//! connection that is cut, and what the server refuses.

mod common;

use std::io::Write;
use std::process::Stdio;

use common::{Server, answer, folder, program, run, uuid, vcon, vcon_with};
use serde_json::{Value, json};
use vcon_client::{Client, Error, Filter};

const BUSY: &str = r#"{"type":"https://vcon-server.com/problems/unavailable","title":"The service cannot answer now","status":503}"#;

/// How many vCons the server holds, and how many versions of them, read
/// from its own data directory.
fn held(server: &Server) -> (usize, usize) {
    let live = server
        .client()
        .list(Filter::default())
        .collect::<Result<Vec<_>, _>>()
        .expect("a list")
        .len();
    (live, server.objects().len())
}

#[test]
fn a_folder_is_stored_and_a_repeat_stores_nothing_twice() {
    let server = Server::start();
    folder(&server.path("calls"), 0..5);
    let store = || run(server.program().arg("store").arg(server.path("calls")));
    let first = store();
    assert_eq!(first.code, 0, "all stored: {}", first.report);
    assert_eq!(first.report["stored"], 5, "each is new");
    let again = store();
    assert_eq!(
        (
            again.code,
            &again.report["already_stored"],
            &again.report["stored"]
        ),
        (0, &json!(5), &json!(0)),
        "the server has them"
    );
    assert_eq!(held(&server), (5, 5), "one version of each");
}

#[test]
fn a_line_names_the_file_the_uuid_the_version_and_the_warnings() {
    let server = Server::start();
    let file = server.path("a.vcon");
    let named = String::from_utf8(vcon(1))
        .expect("text")
        .replace("\"parties\":[]", "\"parties\":[{\"name\":\"Alice\"}]");
    std::fs::write(&file, named).expect("written");
    let ran = run(server.program().arg("store").arg(&file));
    let line = &ran.lines()[0];
    let stored = server.client().get(uuid(1).parse().expect("one"), None);
    assert_eq!(line["file"], json!(file), "the file");
    assert_eq!(line["uuid"], json!(uuid(1)), "the uuid in it");
    assert_eq!(
        line["version"],
        json!(stored.expect("it is there").version),
        "the version the server has"
    );
    assert_eq!(
        line["warnings"][0]["rule"], "4.4.7-should-validation",
        "what the draft advises"
    );
}

#[test]
fn standard_input_is_stored() {
    let server = Server::start();
    let mut child = server
        .program()
        .args(["store", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("it runs");
    child
        .stdin
        .take()
        .expect("piped")
        .write_all(&vcon(1))
        .expect("written");
    assert!(child.wait().expect("it ends").success(), "stored");
    assert_eq!(held(&server), (1, 1), "the vCon is there");
}

#[test]
fn a_gzipped_vcon_is_stored_as_it_is() {
    let server = Server::start();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(&vcon(1)).expect("compresses");
    let gzip = gzip.finish().expect("compresses");
    let client = server.client();
    let stored = client.store(&gzip).expect("stored");
    let fetched = client
        .get(stored.uuid.expect("a uuid"), None)
        .expect("it is there");
    assert!(
        fetched.gzip && fetched.bytes == gzip,
        "the same gzipped bytes"
    );
    let again = client.store(&gzip).expect("answered");
    assert_eq!(
        (again.new, again.uuid, again.version),
        (false, stored.uuid, stored.version),
        "a repeat names the same vCon"
    );
}

#[test]
fn a_refused_vcon_does_not_stop_the_folder() {
    let server = Server::start();
    folder(&server.path("calls"), 0..3);
    std::fs::write(server.path("calls/bad.vcon"), "{}").expect("written");
    let ran = run(server.program().arg("store").arg(server.path("calls")));
    assert_eq!(ran.code, 3, "one is refused: {}", ran.report);
    assert_eq!(
        (&ran.report["stored"], &ran.report["refused"]),
        (&json!(3), &json!(1)),
        "the others are stored"
    );
    let bad = ran
        .lines()
        .into_iter()
        .find(|line| line["result"] == "refused")
        .expect("a line for it");
    assert_eq!(
        bad["problem"]["title"], "The body is in no vCon form",
        "in the server's words"
    );
}

#[test]
fn other_bytes_for_a_uuid_and_a_deleted_uuid_are_refused_and_not_stored() {
    let server = Server::start();
    let client = server.client();
    client.store(&vcon(1)).expect("stored");
    client.store(&vcon(2)).expect("stored");
    let gone = server.send(
        "DELETE",
        &format!("/vcons/{}", uuid(2)),
        "client.token",
        b"",
    );
    assert_eq!(gone, 204, "deleted");
    for (body, status, name) in [
        (vcon_with(1, "changed"), 409, "conflict"),
        (vcon(2), 410, "gone"),
    ] {
        match client.store(&body) {
            Err(Error::Refused(problem)) => assert_eq!(
                (
                    problem.status(),
                    problem.name(),
                    problem.is_about_the_vcon()
                ),
                (status, name, true),
                "the server's refusal"
            ),
            other => panic!("refused: {:?}", other.map(|stored| stored.new)),
        }
    }
}

#[test]
fn a_server_that_is_busy_for_a_while_is_waited_for() {
    let server = Server::start();
    let busy = |seconds| {
        answer(
            "503 Service Unavailable",
            &format!("content-type: application/problem+json\r\nretry-after: {seconds}\r\n"),
            BUSY,
        )
    };
    let front = server.behind(vec![busy(1), busy(2), busy(1)]);
    folder(&server.path("calls"), 0..3);
    let started = std::time::Instant::now();
    let ran = run(server
        .program()
        .args(["--url", &front.url(), "store"])
        .arg(server.path("calls")));
    assert_eq!(ran.code, 0, "all stored in the end: {}", ran.report);
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(4),
        "it waited as long as each Retry-After said"
    );
    assert!(front.connections() >= 4, "three refusals, then the server");
    assert_eq!(held(&server), (3, 3), "each once");
}

#[test]
fn a_wait_longer_than_the_bound_ends_the_run_at_once_and_is_told() {
    let server = Server::start();
    let front = server.behind(vec![answer(
        "429 Too Many Requests",
        "retry-after: 3000\r\n",
        "",
    )]);
    std::fs::write(server.path("1.vcon"), vcon(1)).expect("written");
    let ran = run(server
        .program()
        .args(["--url", &front.url(), "store"])
        .arg(server.path("1.vcon")));
    assert_eq!(ran.code, 7, "not in time: {}", ran.report);
    let message = ran.report["message"].as_str().expect("a message");
    assert!(
        message.contains("wait 3000 s"),
        "the time is told: {message}"
    );
    assert_eq!(front.connections(), 1, "it was not asked again");
}

/// The lines of standard error before the report, and the report.
fn told(command: &mut std::process::Command) -> (Vec<String>, Value) {
    let output = command.output().expect("it runs");
    let mut lines: Vec<String> = String::from_utf8(output.stderr)
        .expect("text")
        .lines()
        .map(str::to_owned)
        .collect();
    let report = lines.pop().expect("a report");
    (lines, serde_json::from_str(&report).expect("JSON"))
}

#[test]
fn a_run_says_once_that_it_repeats_a_request_and_ends_with_the_report() {
    let server = Server::start();
    std::fs::write(server.path("1.vcon"), vcon(1)).expect("written");
    let bad = answer("502 Bad Gateway", "", "<html>");
    let front = server.behind(vec![bad.clone(), bad]);
    let (lines, report) = told(
        server
            .program()
            .args(["--url", &front.url(), "store"])
            .arg(server.path("1.vcon")),
    );
    assert_eq!(report["result"], "ok", "stored by the third try: {report}");
    assert_eq!(
        lines,
        ["vcon-client: the server is too busy (502); trying again for up to 60 s (--retry-for)"],
        "one line for two repeats"
    );

    // Nothing listens on the client's end of a connection, and nothing else
    // can take its port.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let held = std::net::TcpStream::connect(listener.local_addr().expect("its address"))
        .expect("a connection");
    let closed = format!(
        "https://localhost:{}",
        held.local_addr().expect("its end").port()
    );
    for (seconds, count) in [("1", 1), ("0", 0)] {
        let (lines, report) =
            told(
                server
                    .program()
                    .args(["--url", &closed, "--retry-for", seconds, "list"]),
            );
        assert_eq!(report["result"], "error", "nobody answers: {report}");
        assert_eq!(lines.len(), count, "--retry-for {seconds}: {lines:?}");
        assert!(
            lines.iter().all(|line| line.contains("Connection refused")),
            "with the reason: {lines:?}"
        );
    }
}

#[test]
fn the_bound_on_repeats_is_kept() {
    let server = Server::start();
    let bad = answer("502 Bad Gateway", "", "<html>");
    let front = server.behind(vec![bad; 50]);
    let mut options = server.options();
    options.retry_for = std::time::Duration::from_secs(3);
    let client = Client::new(&front.url(), &server.key(), &options).expect("a client");
    let started = std::time::Instant::now();
    let error = client.store(&vcon(1)).expect_err("too busy");
    assert!(matches!(error, Error::Busy { status: 502, .. }), "{error}");
    let took = started.elapsed().as_secs();
    assert!((2..30).contains(&took), "about three seconds, not {took}");
    // At 0, 1 and 3 seconds.
    assert_eq!(front.connections(), 3, "each pause is longer than the last");
}

#[test]
fn the_rate_limit_of_a_real_server_is_kept_to() {
    let server = Server::start_with("[limits.rate]\nkey = 2\nkey_burst = 2\n");
    folder(&server.path("calls"), 0..8);
    let ran = run(server.program().arg("store").arg(server.path("calls")));
    assert_eq!(
        (ran.code, &ran.report["stored"]),
        (0, &json!(8)),
        "429 is waited out: {}",
        ran.report
    );
}

#[test]
fn a_connection_cut_in_the_middle_of_a_folder_is_made_again() {
    let server = Server::start();
    folder(&server.path("calls"), 0..40);
    // Past the handshake and some requests; each vCon takes over 300 bytes.
    let front = server.cut(2, 6_000);
    let ran = run(server
        .program()
        .args(["--url", &front.url(), "store"])
        .arg(server.path("calls")));
    assert_eq!(ran.code, 0, "all stored: {}", ran.report);
    assert_eq!(front.connections(), 3, "it connected again after each cut");
    assert_eq!(held(&server), (40, 40), "each once, and no second version");
}

#[test]
fn an_answer_that_was_lost_makes_no_second_version() {
    let server = Server::start();
    let front = server.losing(2);
    folder(&server.path("calls"), 0..5);
    let ran = run(server
        .program()
        .args(["--url", &front.url(), "store"])
        .arg(server.path("calls")));
    // The first file: stored, not told, sent again, not told, sent again.
    assert_eq!(
        (
            ran.code,
            &ran.report["already_stored"],
            &ran.report["stored"]
        ),
        (0, &json!(1), &json!(4)),
        "the repeat finds the vCon there: {}",
        ran.report
    );
    assert_eq!(front.connections(), 3, "two lost answers, then the server");
    assert_eq!(held(&server), (5, 5), "each once, and no second version");
}

#[test]
fn a_run_that_was_stopped_goes_on_from_its_journal() {
    let mut server = Server::start();
    folder(&server.path("calls"), 0..10);
    let store = |server: &Server| {
        run(server
            .program()
            .args(["--retry-for", "0", "store", "--journal"])
            .arg(server.path("j o"))
            .arg(server.path("calls")))
    };
    let first = store(&server);
    assert_eq!(first.report["stored"], 10, "{}", first.report);
    folder(&server.path("calls"), 10..14);
    server.stop();
    let stopped = store(&server);
    assert_eq!(stopped.code, 7, "the server is gone: {}", stopped.report);
    let again = stopped.report["run_again"].as_str().expect("a command");
    assert!(
        again.contains("--retry-for 0 store --journal '") && again.contains("j o'"),
        "the same options, quoted for a shell: {again}"
    );
    server.run();
    // The very command that the report gives.
    let ran = run(std::process::Command::new("sh").args(["-c", again]));
    assert_eq!(
        (ran.code, &ran.report["in_journal"], &ran.report["stored"]),
        (0, &json!(10), &json!(4)),
        "only the new ones are sent: {}",
        ran.report
    );
    assert_eq!(ran.report["already_stored"], 0, "none was sent again");
    assert_eq!(held(&server), (14, 14), "each once");
}

#[test]
fn a_journal_goes_by_the_bytes_and_not_by_the_name() {
    let server = Server::start();
    folder(&server.path("calls"), 0..2);
    let store = || {
        run(server
            .program()
            .args(["store", "--journal"])
            .arg(server.path("journal"))
            .arg(server.path("calls")))
    };
    assert_eq!(store().code, 0, "stored");
    std::fs::rename(server.path("calls/0.vcon"), server.path("calls/x.vcon")).expect("renamed");
    std::fs::write(server.path("calls/1.vcon"), vcon_with(1, "changed")).expect("written");
    let ran = store();
    assert_eq!(
        ran.results(),
        ["in-journal", "refused"],
        "a renamed file is known, a changed one is sent"
    );
}

#[test]
fn a_journal_of_another_tenant_or_of_no_tenant_is_refused() {
    let (one, two) = (Server::start(), Server::start());
    folder(&one.path("calls"), 0..1);
    let store = |server: &Server| {
        run(server
            .program()
            .args(["store", "--journal"])
            .arg(one.path("journal"))
            .arg(one.path("calls")))
    };
    assert_eq!(store(&one).code, 0, "stored");
    let ran = store(&two);
    assert_eq!(ran.code, 2, "it is of the first server: {}", ran.report);
    assert_eq!(held(&two).0, 0, "nothing was sent");
}

const CONFLICT: &str = r#"{"type":"https://vcon-server.com/problems/conflict","title":"Another vCon holds the uuid","status":409}"#;

/// Of two sendings of the same bytes that race, a server up to 0.6.5 refuses
/// the one that loses as a conflict, without comparing them: a repeat that overtakes
/// its own first try is such a one.
#[test]
fn a_conflict_with_its_own_first_try_is_settled_by_asking_again() {
    let server = Server::start();
    server.client().store(&vcon(1)).expect("the first try");
    let front = server.behind(vec![answer("409 Conflict", "", CONFLICT)]);
    std::fs::write(server.path("1.vcon"), vcon(1)).expect("written");
    let ran = run(server
        .program()
        .args(["--url", &front.url(), "store"])
        .arg(server.path("1.vcon")));
    assert_eq!(ran.code, 0, "the server holds these bytes: {}", ran.report);
    assert_eq!(ran.results(), ["already-stored"], "and it is said");
}

#[test]
fn a_vcon_that_is_damaged_on_the_server_does_not_stop_the_folder() {
    let server = Server::start();
    server.client().store(&vcon(1)).expect("stored");
    common::damage(&server.objects()[0]);
    folder(&server.path("calls"), 0..4);
    let ran = run(server.program().arg("store").arg(server.path("calls")));
    assert_eq!(
        ran.results(),
        ["damaged", "stored", "stored", "stored"],
        "the others are stored: {}",
        ran.report
    );
    assert_eq!(ran.code, 9, "running again does not repair it");
}

#[test]
fn what_was_stored_is_told_when_the_journal_cannot_be_written() {
    let server = Server::start();
    folder(&server.path("calls"), 0..20);
    let ran = run(common::with_a_full_disk(&server)
        .args(["store", "--journal"])
        .arg(server.path("journal"))
        .arg(server.path("calls")));
    assert_eq!(ran.code, 1, "the journal is full: {}", ran.report);
    let on_server = server.objects().len();
    assert!(on_server > 0, "some were stored before");
    assert_eq!(
        (ran.lines().len(), &ran.report["stored"]),
        (on_server, &json!(on_server)),
        "each vCon that was stored has its line and is counted"
    );
}

#[test]
fn the_journal_in_the_folder_is_not_taken_for_a_vcon() {
    let server = Server::start();
    folder(&server.path("calls"), 0..2);
    for expected in ["stored", "in-journal"] {
        let ran = run(server
            .program()
            .args(["store", "--journal"])
            .arg(server.path("calls/journal.json"))
            .arg(server.path("calls")));
        assert_eq!(
            (ran.code, ran.results(), &ran.report["ignored"]),
            (0, vec![expected.to_owned(); 2], &json!(1)),
            "the journal is passed over"
        );
    }
}

#[test]
fn a_long_refusal_of_a_proxy_is_waited_out_as_a_short_one() {
    let server = Server::start();
    let long = answer("502 Bad Gateway", "", &"x".repeat(100_000));
    let front = server.behind(vec![long]);
    let client = Client::new(&front.url(), &server.key(), &server.options()).expect("a client");
    assert!(client.store(&vcon(1)).expect("stored").new, "the next try");
}

#[test]
fn the_longest_time_to_repeat_is_no_overflow() {
    let server = Server::start();
    let front = server.behind(vec![answer("502 Bad Gateway", "", "")]);
    let mut options = server.options();
    options.retry_for = std::time::Duration::MAX;
    let client = Client::new(&front.url(), &server.key(), &options).expect("a client");
    assert!(client.store(&vcon(1)).expect("stored").new, "the next try");
}

#[test]
fn no_core_dump_can_hold_the_key() {
    use std::os::unix::fs::MetadataExt as _;

    let mut child = program()
        .args(["check", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("it runs");
    let proc = format!("/proc/{}", child.id());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    // It waits for its input; the limits are set before it reads.
    let none = loop {
        let limits = std::fs::read_to_string(format!("{proc}/limits")).expect("its limits");
        let core = limits
            .lines()
            .find(|line| line.starts_with("Max core file size"))
            .expect("the limit on core files")
            .to_owned();
        if core.split_whitespace().filter(|word| *word == "0").count() == 2 {
            break true;
        }
        if std::time::Instant::now() > until {
            break false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let me = std::fs::metadata(env!("CARGO_BIN_EXE_vcon-client")).expect("the program");
    let owner = std::fs::metadata(format!("{proc}/limits"))
        .expect("it runs")
        .uid();
    drop(child.stdin.take());
    child.wait().expect("it ends");
    assert!(none, "no core file of any size, and no way to raise that");
    // The files of a process that no debugger may attach to belong to root.
    assert!(owner == 0 || me.uid() == 0, "it is not dumpable");
}

#[test]
fn a_key_that_may_not_store_ends_the_run_at_the_first_file() {
    let server = Server::start();
    folder(&server.path("calls"), 0..5);
    let ran = run(server
        .program()
        .arg("--key-file")
        .arg(server.path("read.token"))
        .arg("store")
        .arg(server.path("calls")));
    assert_eq!(ran.code, 5, "refused: {}", ran.report);
    assert_eq!(ran.report["problem"]["status"], 403, "the server's words");
    assert!(ran.lines().is_empty(), "no file was judged");
}

#[test]
fn a_full_quota_ends_the_run() {
    let server = Server::start_with("[limits.quota]\nvcons = 2\n");
    folder(&server.path("calls"), 0..5);
    let ran = run(server.program().arg("store").arg(server.path("calls")));
    assert_eq!(
        (
            ran.code,
            &ran.report["stored"],
            &ran.report["problem"]["status"]
        ),
        (5, &json!(2), &json!(507)),
        "it stops when the quota is full: {}",
        ran.report
    );
}

#[test]
fn a_server_that_is_no_vcon_server_is_named_as_such() {
    let server = Server::start();
    for (text, about) in [
        (answer("404 Not Found", "", "<html>"), "404"),
        (
            answer(
                "307 Temporary Redirect",
                "location: https://example.com/\r\n",
                "",
            ),
            "another address",
        ),
        (answer("201 Created", "", ""), "no uuid"),
        (answer("200 OK", "etag: \"abc\"\r\n", ""), "no version"),
        (answer("204 No Content", "", ""), "204"),
    ] {
        let front = server.behind(vec![text]);
        std::fs::write(server.path("1.vcon"), vcon(1)).expect("written");
        let ran = run(server
            .program()
            .args(["--url", &front.url(), "store"])
            .arg(server.path("1.vcon")));
        assert_eq!(ran.code, 8, "{about}: {}", ran.report);
        let message = ran.report["message"].as_str().expect("a message");
        assert!(message.contains(about), "it says why: {message}");
        assert_eq!(front.connections(), 1, "{about}: nothing was sent again");
    }
}

#[test]
fn a_key_file_that_others_can_read_is_refused_and_never_shown() {
    let server = Server::start();
    common::mode(&server.path("client.token"), 0o644);
    let ran = run(server.program().arg("list"));
    assert_eq!(ran.code, 2, "a wrong setting");
    let message = ran.report["message"].as_str().expect("a message");
    assert!(
        message.contains("mode 0644") && message.contains("chmod 600"),
        "it says what to run: {message}"
    );
    let word = std::fs::read_to_string(server.path("client.token")).expect("reads");
    assert!(!ran.report.to_string().contains(word.trim()), "not shown");
}

#[test]
fn the_key_can_come_from_an_open_descriptor() {
    let server = Server::start();
    let script = "exec 7< \"$2\" && chmod 000 \"$2\" && cat <&7 | \"$1\" --url \"$3\" --ca \"$4\" \
                  --key-fd 9 list 9<&0 0</dev/null";
    let ran = run(std::process::Command::new("bash")
        .args(["-c", script, "bash", env!("CARGO_BIN_EXE_vcon-client")])
        .arg(server.path("client.token"))
        .arg(server.url())
        .arg(server.path("ca.pem")));
    assert_eq!(ran.code, 0, "a pipe holds the key: {}", ran.report);
}

#[test]
fn the_command_line_takes_no_key_and_has_no_command_that_administers() {
    let help = program().arg("--help").output().expect("it runs");
    let help = String::from_utf8(help.stdout).expect("text");
    for word in ["NormB/vcon-server", "Conserver", "Exit status"] {
        assert!(help.contains(word), "--help says {word}");
    }
    let commands: Vec<&str> = help
        .split("Commands:\n")
        .nth(1)
        .expect("a list")
        .lines()
        .take_while(|line| !line.is_empty())
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(
        commands,
        ["store", "get", "list", "check", "verify", "person", "help"],
        "these and no other"
    );
    assert!(!help.contains("--key "), "the key is never an option");
}
