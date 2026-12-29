// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The transit client against a stub HTTP service on loopback that gives
//! the answers each test scripts, and records each request it got.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{ANSWER_LIMIT, ERROR_TEXT_LIMIT, Transit, service_text};
use crate::config::TransitSettings;
use crate::envelope::Key;
use crate::envelope::tests::{allow_no_locked_memory, in_a_process_of_its_own, is_child};
use crate::ids::TenantId;
use crate::key_wrap::blob::{BackendKind, Blob, WrapRef};
use crate::key_wrap::{Backend as _, WrapContext, WrapError};

const TOKEN: &str = "s.test-token-0123456789";

/// A scripted answer: the status and the body, or no answer at all.
#[derive(Clone)]
enum Reply {
    Answer(u16, String),
    Silent,
}

/// The stub service: its address, and the requests it got, each its
/// head and body as text.
struct Stub {
    address: String,
    requests: Arc<Mutex<Vec<String>>>,
}

/// Starts a stub that answers each connection with the next reply, then
/// closes it.
fn stub(replies: Vec<Reply>) -> Stub {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let address = format!("http://{}", listener.local_addr().expect("its address"));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    // The stub serves its scripted replies and ends with the test process;
    // a test that does not use every reply leaves it blocked in accept,
    // which joining would wait on forever.
    // thread-detached: a stub listener held until the process ends.
    std::thread::spawn(move || {
        for reply in replies {
            let Ok((mut conn, _)) = listener.accept() else {
                return;
            };
            let request = read_request(&mut conn);
            seen.lock().expect("requests").push(request);
            match reply {
                Reply::Answer(status, body) => {
                    let _ = write!(
                        conn,
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                         content-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
                Reply::Silent => std::thread::sleep(Duration::from_secs(30)),
            }
        }
    });
    Stub { address, requests }
}

/// One request's head and body, read by its content-length.
fn read_request(conn: &mut std::net::TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut buf = [0_u8; 4096];
    loop {
        let n = conn.read(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&bytes);
        if let Some(end) = text.find("\r\n\r\n") {
            let length = text[..end]
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            if bytes.len() >= end + 4 + length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A client of `address`, with its token file in `dir`, mode 0600.
fn client(dir: &std::path::Path, address: &str, timeout: Duration) -> Transit {
    let settings = settings(dir, address, timeout);
    Transit::new(&settings, crate::tls::Profile::default()).expect("a client")
}

fn settings(dir: &std::path::Path, address: &str, timeout: Duration) -> TransitSettings {
    let token_file = dir.join("token");
    std::fs::write(&token_file, format!("{TOKEN}\n")).expect("token file");
    set_mode(&token_file, 0o600);
    TransitSettings {
        kind: BackendKind::OpenbaoTransit,
        address: address.to_owned(),
        mount: "transit".to_owned(),
        key: "vcon-server".to_owned(),
        token_file,
        ca_file: None,
        allow_http: true,
        timeout,
    }
}

fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

const TENANT: TenantId = TenantId([7; 16]);

fn ok(data: &str) -> Reply {
    Reply::Answer(200, format!("{{\"data\":{data}}}"))
}

/// A blob of the engine's ciphertext `text`, under the client's key.
fn blob(text: &str) -> Blob {
    let reference = WrapRef::new(BackendKind::OpenbaoTransit, "transit/vcon-server").expect("ref");
    Blob::new(reference, text.as_bytes().to_vec()).expect("a blob")
}

/// The body of the one request `stub` got.
fn only_body(stub: &Stub) -> String {
    let requests = stub.requests.lock().expect("requests");
    assert_eq!(requests.len(), 1, "one request: {requests:?}");
    let request = &requests[0];
    request[request.find("\r\n\r\n").expect("a head") + 4..].to_owned()
}

#[test]
fn a_wrap_posts_the_key_and_the_tenant_binding_and_keeps_the_ciphertext() {
    let dir = tempfile::tempdir().expect("dir");
    let s = stub(vec![ok(r#"{"ciphertext":"vault:v1:abc","key_version":1}"#)]);
    let transit = client(dir.path(), &s.address, Duration::from_secs(5));
    let key = Key::generate().expect("a key");
    let ciphertext = transit
        .wrap(WrapContext::Tenant(TENANT), &key)
        .expect("wrapped");
    assert_eq!(
        ciphertext, b"vault:v1:abc",
        "the engine's ciphertext, as given"
    );
    let requests = s.requests.lock().expect("requests").clone();
    let request = &requests[0];
    assert!(
        request.starts_with("POST /v1/transit/encrypt/vcon-server "),
        "the encrypt path: {request}"
    );
    assert!(
        request
            .to_ascii_lowercase()
            .contains(&format!("x-vault-token: {TOKEN}").to_ascii_lowercase()),
        "the token from its file: {request}"
    );
    let body: serde_json::Value =
        serde_json::from_str(&request[request.find("\r\n\r\n").expect("head") + 4..])
            .expect("a JSON body");
    assert_eq!(
        body["plaintext"].as_str(),
        Some(key.to_base64().as_str()),
        "the key in base64"
    );
    use base64::Engine as _;
    let aad = base64::engine::general_purpose::STANDARD
        .decode(body["associated_data"].as_str().expect("associated_data"))
        .expect("base64");
    assert_eq!(
        String::from_utf8(aad).expect("text"),
        format!("vcon-server/v1 tenant {TENANT}"),
        "bound to the tenant"
    );
}

#[test]
fn the_registry_root_is_bound_apart_from_every_tenant() {
    let dir = tempfile::tempdir().expect("dir");
    let s = stub(vec![ok(r#"{"ciphertext":"vault:v1:abc"}"#)]);
    let transit = client(dir.path(), &s.address, Duration::from_secs(5));
    transit
        .wrap(WrapContext::Registry, &Key::generate().expect("a key"))
        .expect("wrapped");
    let body: serde_json::Value = serde_json::from_str(&only_body(&s)).expect("JSON");
    use base64::Engine as _;
    let aad = base64::engine::general_purpose::STANDARD
        .decode(body["associated_data"].as_str().expect("associated_data"))
        .expect("base64");
    assert_eq!(aad, b"vcon-server/v1 registry", "the registry's binding");
}

#[test]
fn an_unwrap_sends_the_ciphertext_and_gives_the_key_it_answers() {
    let dir = tempfile::tempdir().expect("dir");
    let key = Key::generate().expect("a key");
    let s = stub(vec![ok(&format!(
        r#"{{"plaintext":"{}"}}"#,
        key.to_base64().as_str()
    ))]);
    let transit = client(dir.path(), &s.address, Duration::from_secs(5));
    let got = transit
        .unwrap(WrapContext::Tenant(TENANT), &blob("vault:v3:xyz"))
        .expect("unwrapped");
    assert_eq!(got.id(), key.id(), "the same key");
    let body: serde_json::Value = serde_json::from_str(&only_body(&s)).expect("JSON");
    assert_eq!(body["ciphertext"], "vault:v3:xyz", "the stored ciphertext");
    let request = s.requests.lock().expect("requests")[0].clone();
    assert!(
        request.starts_with("POST /v1/transit/decrypt/vcon-server "),
        "the decrypt path: {request}"
    );
}

#[test]
fn an_escaped_plaintext_still_gives_the_key() {
    let dir = tempfile::tempdir().expect("dir");
    let key = Key::generate().expect("a key");
    // JSON may escape '/' as "\/"; base64 has '/' in its alphabet.
    let escaped = key.to_base64().replace('/', "\\/");
    let s = stub(vec![ok(&format!(r#"{{"plaintext":"{escaped}"}}"#))]);
    let transit = client(dir.path(), &s.address, Duration::from_secs(5));
    let got = transit
        .unwrap(WrapContext::Registry, &blob("vault:v1:xyz"))
        .expect("unwrapped");
    assert_eq!(got.id(), key.id(), "the same key");
}

#[test]
fn a_service_error_sealed_or_throttled_is_unavailable() {
    for (status, said) in [
        (503, "Vault is sealed"),
        (500, "internal error"),
        (429, "rate limit quota exceeded"),
    ] {
        let dir = tempfile::tempdir().expect("dir");
        let s = stub(vec![Reply::Answer(
            status,
            format!(r#"{{"errors":["{said}"]}}"#),
        )]);
        let transit = client(dir.path(), &s.address, Duration::from_secs(5));
        let error = transit
            .unwrap(WrapContext::Registry, &blob("vault:v1:xyz"))
            .expect_err("refused");
        let WrapError::Unavailable(detail) = &error else {
            panic!("{status}: unavailable: {error:?}");
        };
        assert!(
            detail.contains(&format!("HTTP {status}: {said}"))
                && detail.contains(&format!("openbao-transit at {}", s.address)),
            "{status}: names the backend, the status and what it said: {detail}"
        );
    }
}

#[test]
fn a_denied_request_or_a_missing_key_is_refused_without_the_token() {
    for (status, said) in [
        (403, "permission denied"),
        (400, "encryption key not found"),
        (404, "no handler for route"),
    ] {
        let dir = tempfile::tempdir().expect("dir");
        let s = stub(vec![Reply::Answer(
            status,
            format!(r#"{{"errors":["{said}"]}}"#),
        )]);
        let transit = client(dir.path(), &s.address, Duration::from_secs(5));
        let error = transit
            .wrap(WrapContext::Registry, &Key::generate().expect("a key"))
            .expect_err("refused");
        let WrapError::Refused(detail) = &error else {
            panic!("{status}: refused: {error:?}");
        };
        assert!(
            detail.contains(&format!("HTTP {status}: {said}")),
            "{status}: what it said: {detail}"
        );
        assert!(
            !error.to_string().contains(TOKEN),
            "{status}: no token in {error}"
        );
    }
}

#[test]
fn a_ciphertext_that_does_not_decrypt_is_damaged() {
    for said in [
        "cipher: message authentication failed",
        "invalid ciphertext: version is too new",
    ] {
        let dir = tempfile::tempdir().expect("dir");
        let s = stub(vec![Reply::Answer(
            400,
            format!(r#"{{"errors":["{said}"]}}"#),
        )]);
        let transit = client(dir.path(), &s.address, Duration::from_secs(5));
        assert!(
            matches!(
                transit.unwrap(WrapContext::Tenant(TENANT), &blob("vault:v1:xyz")),
                Err(WrapError::Damaged)
            ),
            "{said}"
        );
    }
}

#[test]
fn a_decrypt_the_engine_refuses_for_another_reason_is_not_damaged() {
    for (status, said) in [
        (403, "permission denied"),
        (400, "encryption key not found"),
        (404, "no handler for route"),
    ] {
        let dir = tempfile::tempdir().expect("dir");
        let s = stub(vec![Reply::Answer(
            status,
            format!(r#"{{"errors":["{said}"]}}"#),
        )]);
        let transit = client(dir.path(), &s.address, Duration::from_secs(5));
        let error = transit
            .unwrap(WrapContext::Tenant(TENANT), &blob("vault:v1:xyz"))
            .expect_err("refused");
        assert!(
            matches!(&error, WrapError::Refused(d) if d.contains(&format!("HTTP {status}: {said}"))),
            "{status}: the operator has to change something, and the key is whole: {error:?}"
        );
    }
}

#[test]
fn a_blob_that_is_not_an_engine_ciphertext_is_damaged_without_a_request() {
    let dir = tempfile::tempdir().expect("dir");
    let s = stub(Vec::new());
    let transit = client(dir.path(), &s.address, Duration::from_secs(5));
    for text in ["abc", "vault:v1:a\"b", "vault:v1:a\\b", "\u{e9}"] {
        assert!(
            matches!(
                transit.unwrap(WrapContext::Registry, &blob(text)),
                Err(WrapError::Damaged)
            ),
            "{text:?}"
        );
    }
    assert!(
        s.requests.lock().expect("requests").is_empty(),
        "nothing was sent"
    );
}

#[test]
fn an_answer_with_no_key_or_a_key_of_another_size_is_refused() {
    let short = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode([1_u8; 31])
    };
    for (data, damaged) in [
        ("{}".to_owned(), false),
        (r#"{"plaintext":"%%%"}"#.to_owned(), true),
        (format!(r#"{{"plaintext":"{short}"}}"#), true),
    ] {
        let dir = tempfile::tempdir().expect("dir");
        let s = stub(vec![ok(&data)]);
        let transit = client(dir.path(), &s.address, Duration::from_secs(5));
        let error = transit
            .unwrap(WrapContext::Registry, &blob("vault:v1:x"))
            .expect_err("refused");
        if damaged {
            assert!(matches!(error, WrapError::Damaged), "{data}: {error:?}");
        } else {
            assert!(
                matches!(&error, WrapError::Unavailable(d) if d.contains("no plaintext")),
                "{data}: {error:?}"
            );
        }
    }
}

/// The operator raises the lock limit then. A key called damaged would send
/// them to a backup.
#[test]
fn mlock_an_unwrapped_key_that_cannot_be_locked_is_not_called_damaged() {
    in_a_process_of_its_own("key_wrap::transit::tests::child_unwraps_with_no_right_to_lock");
}

#[test]
fn child_unwraps_with_no_right_to_lock() {
    if !is_child() {
        return;
    }
    let dir = tempfile::tempdir().expect("dir");
    // 32 zero bytes in base64: a good answer.
    let s = stub(vec![ok(&format!(
        r#"{{"plaintext":"{}="}}"#,
        "A".repeat(43)
    ))]);
    let transit = client(dir.path(), &s.address, Duration::from_secs(5));
    allow_no_locked_memory();
    let result = transit.unwrap(WrapContext::Tenant(TENANT), &blob("vault:v1:abc"));
    assert!(
        only_body(&s).contains("vault:v1:abc"),
        "the engine was asked, and gave the key"
    );
    assert!(
        matches!(&result, Err(WrapError::Memory(e)) if e.raw_os_error() == Some(libc::EPERM)),
        "the page of the key could not be locked: {result:?}"
    );
}

#[test]
fn an_encrypt_answer_with_no_engine_ciphertext_is_refused() {
    for data in ["{}", r#"{"ciphertext":"plain"}"#] {
        let dir = tempfile::tempdir().expect("dir");
        let s = stub(vec![ok(data)]);
        let transit = client(dir.path(), &s.address, Duration::from_secs(5));
        let error = transit
            .wrap(WrapContext::Registry, &Key::generate().expect("a key"))
            .expect_err("refused");
        assert!(
            matches!(&error, WrapError::Unavailable(d) if d.contains("no ciphertext")),
            "{data}: {error:?}"
        );
    }
}

#[test]
fn an_answer_of_64_kib_is_read_and_one_byte_more_is_not() {
    let answer = |len: usize| {
        let head = r#"{"data":{"ciphertext":"vault:v1:abc","x":""#;
        let tail = r#""}}"#;
        format!("{head}{}{tail}", "a".repeat(len - head.len() - tail.len()))
    };
    let wrapped = |len| {
        let dir = tempfile::tempdir().expect("dir");
        let s = stub(vec![Reply::Answer(200, answer(len))]);
        client(dir.path(), &s.address, Duration::from_secs(5))
            .wrap(WrapContext::Registry, &Key::generate().expect("a key"))
    };
    assert_eq!(
        wrapped(65_536).expect("an answer of the limit"),
        b"vault:v1:abc",
        "read whole, in however many pieces it came"
    );
    let error = wrapped(65_537).expect_err("one byte past it");
    assert!(
        matches!(&error, WrapError::Unavailable(d) if d.contains("longer than")),
        "{error:?}"
    );
}

#[test]
fn an_answer_past_the_limit_is_not_read_to_its_end() {
    let dir = tempfile::tempdir().expect("dir");
    let long = format!(r#"{{"data":{{"x":"{}"}}}}"#, "a".repeat(ANSWER_LIMIT));
    let s = stub(vec![Reply::Answer(200, long)]);
    let transit = client(dir.path(), &s.address, Duration::from_secs(5));
    let error = transit
        .unwrap(WrapContext::Registry, &blob("vault:v1:x"))
        .expect_err("refused");
    assert!(
        matches!(&error, WrapError::Unavailable(d) if d.contains("longer than")),
        "{error:?}"
    );
}

#[test]
fn a_service_that_is_not_there_is_unavailable_naming_it() {
    let dir = tempfile::tempdir().expect("dir");
    let address = {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        format!("http://{}", listener.local_addr().expect("address"))
    };
    let transit = client(dir.path(), &address, Duration::from_secs(5));
    let error = transit
        .wrap(WrapContext::Registry, &Key::generate().expect("a key"))
        .expect_err("refused");
    assert!(
        matches!(&error, WrapError::Unavailable(d) if d.starts_with(&format!("openbao-transit at {address}: "))),
        "{error:?}"
    );
}

#[test]
fn a_service_that_does_not_answer_is_unavailable_at_the_timeout() {
    let dir = tempfile::tempdir().expect("dir");
    let s = stub(vec![Reply::Silent]);
    let transit = client(dir.path(), &s.address, Duration::from_secs(1));
    let started = Instant::now();
    let error = transit
        .unwrap(WrapContext::Registry, &blob("vault:v1:x"))
        .expect_err("refused");
    assert!(matches!(error, WrapError::Unavailable(_)), "{error:?}");
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "it gave up at its timeout, not the stub's 30 s: {:?}",
        started.elapsed()
    );
}

#[test]
fn a_token_file_others_may_read_or_that_is_empty_is_refused_before_any_request() {
    for (text, mode, why) in [
        (format!("{TOKEN}\n"), 0o644, "other users may read"),
        (String::new(), 0o600, "the file is empty"),
        (format!("{TOKEN}\nsecond\n"), 0o600, "more than one line"),
    ] {
        let dir = tempfile::tempdir().expect("dir");
        let s = stub(Vec::new());
        let transit = client(dir.path(), &s.address, Duration::from_secs(5));
        let token = dir.path().join("token");
        std::fs::write(&token, &text).expect("token");
        set_mode(&token, mode);
        let error = transit
            .wrap(WrapContext::Registry, &Key::generate().expect("a key"))
            .expect_err("refused");
        let WrapError::Refused(detail) = &error else {
            panic!("{why}: refused: {error:?}");
        };
        assert!(
            detail.contains("key_wrap.openbao-transit.token_file") && detail.contains(why),
            "{why}: names the key and why: {detail}"
        );
        assert!(!detail.contains(TOKEN), "{why}: no token in {detail}");
        assert!(
            s.requests.lock().expect("requests").is_empty(),
            "{why}: nothing was sent"
        );
    }
}

#[test]
fn the_token_is_read_again_at_each_request() {
    let dir = tempfile::tempdir().expect("dir");
    let s = stub(vec![
        ok(r#"{"ciphertext":"vault:v1:a"}"#),
        ok(r#"{"ciphertext":"vault:v1:b"}"#),
    ]);
    let transit = client(dir.path(), &s.address, Duration::from_secs(5));
    let key = Key::generate().expect("a key");
    transit.wrap(WrapContext::Registry, &key).expect("first");
    std::fs::write(dir.path().join("token"), "s.renewed\n").expect("renewed");
    transit.wrap(WrapContext::Registry, &key).expect("second");
    let requests = s.requests.lock().expect("requests").clone();
    assert!(
        requests[1]
            .to_ascii_lowercase()
            .contains("x-vault-token: s.renewed"),
        "the renewed token: {}",
        requests[1]
    );
}

#[test]
fn the_service_text_is_cut_and_keeps_printable_characters_only() {
    let long = "e".repeat(500);
    assert_eq!(
        service_text(format!(r#"{{"errors":["{long}"]}}"#).as_bytes()).len(),
        ERROR_TEXT_LIMIT,
        "cut"
    );
    assert_eq!(
        service_text(
            br#"{"errors":["a\u001b[31mb","1 error occurred:\n\t* permission denied\n\n"]}"#
        ),
        "a [31mb; 1 error occurred: * permission denied",
        "control characters made one space, errors joined"
    );
    assert_eq!(
        service_text(b"<html>"),
        "no error text",
        "not the engine's JSON"
    );
    assert_eq!(
        service_text(br#"{"errors":[]}"#),
        "no error text",
        "none given"
    );
}

/// The client has a runtime of its own, and one dropped inside a task of
/// another panics.
#[test]
fn a_client_can_be_dropped_inside_a_runtime() {
    let dir = tempfile::tempdir().expect("dir");
    let transit = client(dir.path(), "http://127.0.0.1:1", Duration::from_secs(5));
    let outer = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    let dropped = outer.block_on(async move {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(transit))).is_ok()
    });
    assert!(dropped, "the drop does not wait for the client's threads");
}

#[test]
fn debug_shows_the_key_and_address_only() {
    let dir = tempfile::tempdir().expect("dir");
    let transit = client(dir.path(), "http://127.0.0.1:1", Duration::from_secs(5));
    let shown = format!("{transit:?}");
    assert!(
        shown.contains("openbao-transit:transit/vcon-server")
            && shown.contains("http://127.0.0.1:1")
            && !shown.contains("token"),
        "{shown}"
    );
}

#[test]
fn a_ciphertext_names_the_version_of_the_key_that_made_it() {
    for (ciphertext, version) in [
        (&b"vault:v1:abc"[..], Some(1)),
        (b"vault:v12:abc", Some(12)),
        (b"vault:v:abc", None),
        (b"vault:v1", None),
        (&[0xff, 1, 2], None),
    ] {
        assert_eq!(
            super::key_version(ciphertext),
            version,
            "{}",
            String::from_utf8_lossy(ciphertext)
        );
    }
}

/// The token goes to the address configured and nowhere else: an engine
/// that answers with a redirect is refused, and the address it names is
/// sent nothing.
#[test]
fn a_redirect_is_not_followed() {
    let elsewhere = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    elsewhere.set_nonblocking(true).expect("nonblocking");
    let to = elsewhere.local_addr().expect("its address");
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let address = format!("http://{}", listener.local_addr().expect("its address"));
    let service = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().expect("a connection");
        read_request(&mut conn);
        let _ = write!(
            conn,
            "HTTP/1.1 307 X\r\nlocation: http://{to}/\r\ncontent-length: 0\r\n\
             connection: close\r\n\r\n"
        );
    });
    let dir = tempfile::tempdir().expect("temp dir");
    let transit = client(dir.path(), &address, Duration::from_secs(5));
    let refused = transit
        .wrap(WrapContext::Registry, &Key::generate().expect("a key"))
        .expect_err("a redirect is no answer")
        .to_string();
    service.join().expect("the service");
    assert!(
        refused.contains("HTTP 307"),
        "it names the status: {refused}"
    );
    assert!(
        elsewhere.accept().is_err(),
        "nothing reached the address the redirect named"
    );
}

/// An address in the URL is never resolved: the client refuses it before
/// anything is sent, whoever made its settings.
#[test]
fn plain_http_to_an_address_of_another_machine_makes_no_client() {
    use crate::plain_http::{THIS_MACHINE, hosts};
    let dir = tempfile::tempdir().expect("temp dir");
    let made = |host: &str, allow_http: bool| {
        let settings = TransitSettings {
            allow_http,
            ..settings(
                dir.path(),
                &format!("http://{host}:8200"),
                Duration::from_secs(5),
            )
        };
        Transit::new(&settings, crate::tls::Profile::default())
            .map(|_| ())
            .err()
    };
    for host in hosts::others() {
        let refused = made(&host, true).expect("refused");
        assert!(refused.contains(THIS_MACHINE), "{host}: {refused}");
    }
    assert!(made("127.0.0.1", false).is_some(), "not without allow_http");
    assert_eq!(made("127.0.0.1", true), None, "this machine");
}

/// The name of the engine is judged by the addresses it has when the token
/// would be sent.
#[test]
fn plain_http_to_a_name_of_another_machine_is_refused() {
    use crate::plain_http::hosts::{ELSEWHERE, PRIVATE};
    let dir = tempfile::tempdir().expect("temp dir");
    let address = format!("http://{ELSEWHERE}:8200");
    let refused = client(dir.path(), &address, Duration::from_secs(5))
        .wrap(WrapContext::Registry, &Key::generate().expect("a key"))
        .expect_err("another machine")
        .to_string();
    assert!(
        refused.contains(&format!(
            "{ELSEWHERE} resolves to {PRIVATE}, another machine"
        )),
        "the error says why: {refused}"
    );
}
