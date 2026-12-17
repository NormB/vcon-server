// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `url_fetch` over HTTPS: while a tenant's setting is `require`, each file
//! a vCon refers to by `url` is fetched and held to its `content_hash`, to
//! the media type rule and to the channels of a recording; a file that
//! cannot be fetched refuses the vCon with `url-unfetched`, which never
//! repeats the URL.

use axum::Router;
use axum::http::header::CONTENT_TYPE;
use axum::routing::get;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use super::tests::pipeline::{Server, server_fetching};
use crate::access::Scope;
use crate::audit::Actor;
use crate::fetch::{Fetcher, Settings};

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16c013";
/// Text only the URLs hold.
const MARKER: &str = "token-5c1e88";

/// A WAV file of `channels` channels.
fn wav(channels: u8) -> Vec<u8> {
    let mut file = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
    file.extend_from_slice(&[channels, 0, 0x40, 0x1f, 0, 0, 0, 0x7d, 0, 0, 4, 0, 16, 0]);
    file
}

/// A file server for `localhost` on a loopback port, and its certificate.
async fn files() -> (u16, String) {
    let dir = tempfile::tempdir().expect("temp dir");
    let made =
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("a certificate");
    let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
    std::fs::write(&cert, made.cert.pem()).expect("write");
    std::fs::write(&key, made.signing_key.serialize_pem()).expect("write");
    std::fs::set_permissions(
        &key,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
    )
    .expect("chmod 0600");
    let tls = crate::api::tls_config(&cert, &key).expect("loads");
    let app = Router::new()
        .route(
            "/two.wav",
            get(|| async { ([(CONTENT_TYPE, "audio/x-wav")], wav(2)) }),
        )
        .route(
            "/untyped",
            get(|| async { axum::response::Response::new(axum::body::Body::from("notes")) }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    // The server runs until the test's runtime ends.
    tokio::spawn(crate::api::serve(
        listener,
        tls,
        app,
        std::future::pending(),
    ));
    (port, made.cert.pem())
}

/// A vCon server whose fetcher reaches the file server, and that file
/// server's port.
async fn servers() -> (Server, u16) {
    let (port, ca) = files().await;
    let fetcher = Fetcher::for_tests(Settings::with_hosts(vec!["localhost".to_owned()]), &ca);
    (server_fetching(fetcher).await, port)
}

fn hash(bytes: &[u8]) -> String {
    vcon::write::ContentHash::sha512(bytes).as_str().to_owned()
}

/// A 0.5.0 vCon with one recording dialog of `parties` at `url`, whose
/// hash is `content_hash`.
fn recording(url: &str, content_hash: &str, parties: &Value) -> Value {
    json!({
        "vcon": "0.5.0",
        "uuid": UUID,
        "created_at": "2026-10-23T12:00:00Z",
        "parties": [
            {"tel": "+15555550100", "name": "Alice", "validation": "none"},
            {"mailto": "bob@example.com", "name": "Bob", "validation": "none"}
        ],
        "sessions": [{"start": "2026-10-23T12:00:00Z", "parties": [0, 1], "dialog": [0]}],
        "dialog": [{
            "type": "recording", "start": "2026-10-23T12:00:00Z", "duration": 300,
            "parties": parties, "mediatype": "audio/x-wav",
            "url": url, "content_hash": content_hash
        }]
    })
}

fn set(s: &Server, value: &str) {
    s.tenants
        .set_settings(Actor::Cli, s.tenant, &json!({ "url_fetch": value }))
        .expect("a setting");
}

async fn post(s: &Server, body: &Value) -> (u16, Value, String) {
    let answer = s
        .client()
        .post(s.url("/vcons"))
        .bearer_auth(s.key(&[Scope::Write]))
        .header("content-type", "application/vcon")
        .body(body.to_string())
        .send()
        .await
        .expect("an answer");
    let status = answer.status().as_u16();
    let text = answer.text().await.expect("text");
    // A stored vCon with no warnings has no body.
    let body = if text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text).expect("JSON")
    };
    (status, body, text)
}

#[tokio::test]
async fn a_required_fetch_stores_a_file_that_keeps_its_rules() {
    let (s, port) = servers().await;
    set(&s, "require");
    let url = format!("https://localhost:{port}/two.wav?{MARKER}");
    let (status, body, _) = post(&s, &recording(&url, &hash(&wav(2)), &json!([0, 1]))).await;
    assert_eq!(
        status, 201,
        "two entries for two channels, the right hash: {body}"
    );
}

#[tokio::test]
async fn a_required_fetch_refuses_a_file_that_breaks_a_rule_only_it_can_judge() {
    let (s, port) = servers().await;
    set(&s, "require");
    let wav_url = format!("https://localhost:{port}/two.wav");
    let untyped_url = format!("https://localhost:{port}/untyped");
    let mut untyped = recording(&wav_url, &hash(&wav(2)), &json!([0, 1]));
    untyped["attachments"] = json!([{
        "start": "2026-10-23T12:00:00Z", "party": 0, "dialog": 0,
        "url": untyped_url, "content_hash": hash(b"notes")
    }]);
    let cases = [
        (
            recording(&wav_url, &hash(&wav(2)), &json!([0])),
            "bad-dialog",
            "4.5.4-channels",
            "/dialog/0/parties",
        ),
        (
            recording(&wav_url, &hash(b"another file"), &json!([0, 1])),
            "bad-content",
            "2.4-integrity",
            "/dialog/0/content_hash",
        ),
        (
            untyped,
            "bad-mediatype",
            "4.6.6-url-type",
            "/attachments/0/mediatype",
        ),
    ];
    for (vcon, problem, rule, pointer) in cases {
        let (status, body, _) = post(&s, &vcon).await;
        assert_eq!(status, 422, "{rule}: {body}");
        assert_eq!(
            body["type"],
            format!("https://vcon-server.com/problems/{problem}"),
            "{rule}: the type"
        );
        assert_eq!(body["rule"], rule, "{rule}: the rule");
        assert_eq!(body["pointer"], pointer, "{rule}: where");
        assert!(body["detail"].is_string(), "{rule}: what the rule says");
    }
}

#[tokio::test]
async fn a_file_that_cannot_be_fetched_refuses_the_vcon_without_its_url() {
    let (s, _) = servers().await;
    let url = format!("https://elsewhere.test/{MARKER}.wav");
    let vcon = recording(&url, &hash(&wav(2)), &json!([0, 1]));
    let (status, _, _) = post(&s, &vcon).await;
    assert_eq!(status, 201, "a tenant that set nothing fetches nothing");
    set(&s, "require");
    let mut again = vcon;
    again["uuid"] = "01a07da8-c2bb-83e5-b9a2-279e0d16c014".into();
    let (status, body, text) = post(&s, &again).await;
    assert_eq!(status, 422, "a host not in url_fetch.hosts: {body}");
    assert_eq!(
        body["type"], "https://vcon-server.com/problems/url-unfetched",
        "the type"
    );
    assert_eq!(body["pointer"], "/dialog/0/url", "where");
    assert!(
        body["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("url_fetch.hosts")),
        "why: {body}"
    );
    assert!(!text.contains(MARKER), "the URL is not repeated: {text}");
}
