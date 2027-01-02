// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Each request is logged by its route template, with no id in the log.
//! tracing decides per call site whether anyone listens, process-wide, so
//! this test is alone in its binary and installs a global subscriber
//! before anything logs.

use std::collections::BTreeSet;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vcon_server::access::{Scope, Scopes};
use vcon_server::api::{App, Limits, router, serve, tls_config};
use vcon_server::audit::Actor;
use vcon_server::clock::SystemClock;
use vcon_server::envelope::Key;
use vcon_server::fs::OsFs;
use vcon_server::retention::Retention;
use vcon_server::tenants::Tenants;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
/// A party's name in A.4, so its search hits.
const HIT_TERM: &str = "Alice";
const MISS_TERM: &str = "zebra-term-7c1d";
const REFUSED_TERM: &str = "quokka-term-91e4";
/// Who is looked for, and who in a request that is refused.
const PERSON: &str = "5550187";
const REFUSED_PERSON: &str = "5550188";

/// Collects what the log writes.
#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("lock").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Capture;

    fn make_writer(&'a self) -> Capture {
        self.clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_request_is_logged_by_its_route_template_and_no_id() {
    let capture = Capture::default();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .finish(),
    )
    .expect("the only subscriber");

    let dir = tempfile::tempdir().expect("temp dir");
    let tenants = Arc::new(
        Tenants::open(
            dir.path(),
            Key::generate().expect("master key"),
            Arc::new(OsFs),
            Arc::new(SystemClock),
        )
        .expect("opens"),
    );
    let tenant = tenants.create(Actor::Cli, "acme", None).expect("a tenant");
    let key = tenants
        .create_key(
            Actor::Cli,
            Some(tenant),
            Scopes::of(&[Scope::Write, Scope::Read, Scope::Delete, Scope::Legal]),
            "test",
        )
        .expect("a key");
    let app = Arc::new(App {
        tenants: tenants.clone(),
        limits: Limits {
            body: 1 << 20,
            inflated: 1 << 20,
            body_timeout: Duration::from_secs(5),
        },
        bodies: Arc::new(vcon_server::api::Bodies::new(4 << 20, 1 << 20)),
        supported: BTreeSet::new(),
        signatures: Default::default(),
        retention_default: Retention::Years(7),
        mcp: vcon_server::mcp::Limits::DEFAULT,
        plane: vcon_server::access::Plane::Both,
        reports: vcon_server::api::ReportGate::new(vcon_server::api::ReportLimits::DEFAULT),
        rates: vcon_server::limits::Gate::new(vcon_server::config::RateLimits::default()),
        quotas: vcon_server::limits::Quotas::default(),
        origin: None,
        search: vcon_server::search::Search {
            settings: vcon_server::search::Settings {
                enabled: true,
                ..vcon_server::search::Settings::DEFAULT
            },
            gate: vcon_server::search::Gate::default(),
        },
        persons: vcon_server::person::Turns::default(),
        decryption: Default::default(),
        fetcher: vcon_server::fetch::Fetcher::new(
            vcon_server::fetch::Settings::default(),
            vcon_server::tls::Profile::Hybrid,
        )
        .expect("a client"),
        #[cfg(feature = "fleet")]
        inventory: None,
    });

    let made =
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("a certificate");
    let (cert, pem) = (dir.path().join("cert.pem"), made.cert.pem());
    let key_file = dir.path().join("key.pem");
    std::fs::write(&cert, &pem).expect("write");
    std::fs::write(&key_file, made.signing_key.serialize_pem()).expect("write");
    std::fs::set_permissions(
        &key_file,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
    )
    .expect("chmod 0600");
    let tls = tls_config(&cert, &key_file).expect("tls");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(serve(listener, tls, router(app), async {
        stopped.await.ok();
    }));

    let client = reqwest::Client::builder()
        .tls_certs_only([reqwest::Certificate::from_pem(pem.as_bytes()).expect("pem")])
        .resolve("localhost", addr)
        .no_proxy()
        .build()
        .expect("a client");
    let url = |path: &str| format!("https://localhost:{}{path}", addr.port());
    let token = key.token.clone();
    let body = std::fs::read_to_string(format!(
        "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("A.4")
    // A.4 has no `vcon` member, which the server asks for.
    .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
    .into_bytes();
    // A search's text is in its body only: a hit, a miss and a refused
    // request each carry a term the log must not hold.
    let since = (time::OffsetDateTime::now_utc() - time::Duration::days(1))
        .format(&time::format_description::well_known::Rfc3339)
        .expect("RFC 3339");
    let search = |asked: serde_json::Value| {
        client
            .post(url("/vcons/search"))
            .bearer_auth(&token)
            .header("content-type", "application/json")
            .body(asked.to_string())
    };
    let look = |number: String| {
        client
            .post(url("/legal/person-find"))
            .bearer_auth(&token)
            .header("content-type", "application/json")
            .body(serde_json::json!({"person": {"tel": [number]}}).to_string())
    };
    let requests = [
        client
            .post(url("/vcons"))
            .bearer_auth(&token)
            .body(body.clone()),
        client
            .get(url(&format!("/vcons/{UUID}")))
            .bearer_auth(&token),
        search(serde_json::json!({"text": HIT_TERM, "since": since})),
        search(serde_json::json!({"text": MISS_TERM, "since": since})),
        search(serde_json::json!({"text": REFUSED_TERM, "since": since, "limit": 1})),
        look(format!("+1555{PERSON}")),
        look(format!("call {REFUSED_PERSON}")),
        client
            .put(url(&format!("/vcons/{UUID}")))
            .bearer_auth(&token)
            .header("if-match", "garbage")
            .body(body),
        client
            .delete(url(&format!("/vcons/{UUID}")))
            .bearer_auth(&token),
        client.get(url("/health")).bearer_auth(&token),
        client
            .get(url(&format!("/nowhere/{UUID}")))
            .bearer_auth(&token),
    ];
    let mut statuses = Vec::new();
    let mut answers = Vec::new();
    for request in requests {
        let answer = request.send().await.expect("an answer");
        statuses.push(answer.status().as_u16());
        answers.push(answer.text().await.expect("a body"));
    }
    assert_eq!(
        statuses,
        [201, 200, 200, 200, 400, 200, 400, 412, 204, 200, 404],
        "store, read, a search that hits, one that misses, a refused search, a look \
         for a person, a refused one, a put whose \
         if-match is not the version, delete, health, an unknown path"
    );
    assert!(
        answers[2].contains(UUID),
        "the search hit the stored vCon: {}",
        answers[2]
    );
    assert!(
        !answers[3].contains(UUID),
        "the other search missed: {}",
        answers[3]
    );
    stop.send(()).expect("stop");
    server.await.expect("joins").expect("serves");

    let logged = String::from_utf8(capture.0.lock().expect("lock").clone()).expect("UTF-8");
    let lines: Vec<&str> = logged
        .lines()
        .filter(|l| l.contains("request_id="))
        .collect();
    let expected = [
        ("POST", "/vcons", 201),
        ("GET", "/vcons/{uuid}", 200),
        ("POST", "/vcons/search", 200),
        ("POST", "/vcons/search", 200),
        ("POST", "/vcons/search", 400),
        ("POST", "/legal/person-find", 200),
        ("POST", "/legal/person-find", 400),
        ("PUT", "/vcons/{uuid}", 412),
        ("DELETE", "/vcons/{uuid}", 204),
        ("GET", "/health", 200),
        ("GET", "unmatched", 404),
    ];
    assert_eq!(lines.len(), expected.len(), "{logged}");
    for (line, (method, route, status)) in lines.iter().zip(expected) {
        assert!(line.contains(&format!("method={method}")), "{line}");
        assert!(line.contains(&format!("route={route} ")), "{line}");
        assert!(line.contains(&format!("status={status}")), "{line}");
        assert!(line.contains("duration_ms="), "{line}");
    }
    for (what, secret) in [
        ("the token", token.as_str()),
        ("the token's secret part", &token[21..]),
        ("the vCon's uuid", UUID),
        ("the tenant's id", &tenant.to_string()),
        ("the key's id", &key.id.to_string()),
        ("the text of a search that hit", HIT_TERM),
        ("the text of a search that missed", MISS_TERM),
        ("the text of a refused search", REFUSED_TERM),
        ("the number of a person", PERSON),
        ("the number in a refused request", REFUSED_PERSON),
    ] {
        assert!(!logged.contains(secret), "{what} is in the log");
    }
}
