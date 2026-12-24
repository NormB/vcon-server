// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `fleet inventory`: the hosts file, the address checks, the reader of a
//! server's answer, the findings, the report and the bounded fan-out.

use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use time::OffsetDateTime;
use time::macros::datetime;

use super::{
    Fanout, Finding, Hosts, Member, NAME_MAX, Outcome, Thresholds, address_refused, archives,
    findings, parse_hosts, pull, read_inventory, report_json, report_text,
};
use crate::stub_server::StubServer;

const ONE: &str = r#"
[[server]]
name = "eu-1"
url = "https://eu-1.example.net:8444"
key_file = "/etc/vcon-fleet/eu-1.key"
ca = "/etc/vcon-fleet/ca.pem"
"#;

// What must work: the hosts file.

#[test]
fn a_hosts_file_names_each_server_and_its_files() {
    let hosts = parse_hosts(&format!(
        "tls_profile = \"cnsa2\"\n{ONE}\n[[server]]\nname = \"us_2.b\"\nurl = \"https://198.51.100.7\"\nkey_file = \"k\"\n"
    ))
    .expect("parses");
    assert_eq!(hosts.tls_profile, crate::tls::Profile::Cnsa2, "the profile");
    assert_eq!(hosts.servers.len(), 2, "two servers, in order");
    assert_eq!(hosts.servers[0].name, "eu-1", "the first name");
    assert_eq!(
        hosts.servers[0].url.as_str(),
        "https://eu-1.example.net:8444/",
        "its URL"
    );
    assert_eq!(
        hosts.servers[0].ca.as_deref(),
        Some(Path::new("/etc/vcon-fleet/ca.pem")),
        "its CA"
    );
    assert_eq!(hosts.servers[1].ca, None, "no CA: the system's roots");
    assert_eq!(
        parse_hosts(ONE).expect("parses").tls_profile,
        crate::tls::Profile::default(),
        "hybrid unless named"
    );
}

#[test]
fn a_hosts_file_that_names_a_server_wrongly_is_refused_by_the_key() {
    let server = |name: &str, url: &str| {
        let quote = |text: &str| toml::Value::String(text.to_owned()).to_string();
        format!(
            "[[server]]\nname = {}\nurl = {}\nkey_file = \"k\"\n",
            quote(name),
            quote(url)
        )
    };
    let long = "n".repeat(NAME_MAX + 1);
    for (text, key) in [
        (String::new(), "no [[server]]"),
        (server("", "https://a"), "server.name"),
        (server("a b", "https://a"), "server.name"),
        (server("\u{1b}[2J", "https://a"), "server.name"),
        (server(&long, "https://a"), "server.name"),
        (
            format!("{}{}", server("a", "https://a"), server("a", "https://b")),
            "twice",
        ),
        (server("a", "http://a"), "https://"),
        (server("a", "http://localhost"), "https://"),
        (server("a", "http://127.0.0.1:8443"), "https://"),
        (server("a", "http://[::1]:8443"), "https://"),
        (server("a", "https://a/admin"), "nothing else"),
        (server("a", "https://u:p@a"), "nothing else"),
        (server("a", "https://a?x=1"), "nothing else"),
        (server("a", "not a url"), "not a URL"),
        (
            format!("{}other = 1\n", server("a", "https://a")),
            "unknown field",
        ),
    ] {
        let error = parse_hosts(&text).expect_err(&text);
        assert!(error.0.contains(key), "{text:?}: {error}");
        assert!(
            !error.0.contains('\u{1b}'),
            "{text:?}: a refusal prints no escape: {error}"
        );
    }
}

// What must work: the address checks.

#[test]
fn a_link_local_multicast_unspecified_or_broadcast_address_is_never_a_target() {
    for ip in [
        IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
        IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1)),
        IpAddr::V6(Ipv4Addr::new(169, 254, 1, 1).to_ipv6_mapped()),
        IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1)),
        IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        IpAddr::V4(Ipv4Addr::BROADCAST),
    ] {
        assert!(
            address_refused(ip, true).is_some(),
            "{ip}, even with loopback allowed"
        );
    }
}

#[test]
fn a_loopback_address_is_a_target_only_when_allowed() {
    for ip in [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        IpAddr::V6(Ipv4Addr::LOCALHOST.to_ipv6_mapped()),
    ] {
        assert!(
            address_refused(ip, false).is_some_and(|why| why.contains("--allow-loopback")),
            "{ip}: refused, naming the flag"
        );
        assert_eq!(address_refused(ip, true), None, "{ip}: allowed");
    }
    for ip in ["198.51.100.7", "192.0.2.1", "2001:db8::1"] {
        let ip: IpAddr = ip.parse().expect("an address");
        assert_eq!(address_refused(ip, false), None, "{ip}: a target");
    }
}

// What must work: reading an answer.

fn inventory_of(archive: &str, version: &str, group: Option<&str>) -> Value {
    json!({
        "product": "vcon-server",
        "schema_version": 1,
        "identity": {"source": "live", "instance_id": format!("i-{version}-{archive}"),
                     "archive_id": archive, "hostname": "h", "fleet_group": group},
        "build": {"version": version, "commit": null},
        "catalog": {"backend": "local",
                    "tenant_catalogs": {"older_schema": 0, "newer_schema": 0}},
        "keys": {"access": {"expiry_warning_days": {"days": 31, "configurable": true},
                            "expiring_count": 0, "expiring": []},
                 "purges_awaiting_rotation": {"purges": 0, "tenants": 0, "oldest": null}},
        "tls": {"certificates": [{"plane": "both", "source": "live",
                                  "not_after": "2028-01-01T00:00:00Z"}]},
    })
}

fn member(value: &Value) -> Member {
    read_inventory(value.to_string().as_bytes()).expect("an inventory")
}

#[test]
fn a_newer_inventory_with_fields_this_release_does_not_know_is_read() {
    let mut value = inventory_of("a1", "0.6.2", None);
    value["identity"]["future_field"] = json!({"nested": [1, 2, 3]});
    value["a_new_block"] = json!({"source": "live", "anything": true});
    value["keys"]["access"]["expiring"] = json!([{"id": "0101010101010101", "new": 1}]);
    let read = member(&value);
    assert_eq!(read.archive_id.as_deref(), Some("a1"), "the known fields");
    assert_eq!(
        read.expiring,
        ["0101010101010101"],
        "a list with new members"
    );
    let mut sparse = json!({"product": "vcon-server", "schema_version": 1});
    assert_eq!(
        member(&sparse),
        Member::default(),
        "an inventory with no block is read as empty"
    );
    sparse["build"] = json!("not an object");
    assert_eq!(member(&sparse).version, None, "a block of another type");
}

#[test]
fn another_product_or_schema_version_is_not_read() {
    let mut value = inventory_of("a1", "0.6.2", None);
    value["schema_version"] = json!(2);
    assert!(
        read_inventory(value.to_string().as_bytes())
            .expect_err("version 2")
            .contains("schema_version 2"),
        "a newer major version is named"
    );
    value["schema_version"] = json!("1");
    assert!(
        read_inventory(value.to_string().as_bytes()).is_err(),
        "text"
    );
    value["schema_version"] = json!(1);
    value["product"] = json!("sipnab");
    assert!(
        read_inventory(value.to_string().as_bytes()).is_err(),
        "sipnab"
    );
    assert!(read_inventory(b"\xff\x00").is_err(), "not JSON");
}

#[test]
fn every_text_a_server_supplies_is_cleaned_of_control_characters() {
    let mut value = inventory_of("a\u{1b}]0;x\u{7}", "0.6.2\u{9b}31m", Some("\u{1b}[2J"));
    value["identity"]["hostname"] = json!("h".repeat(1000));
    let read = member(&value);
    assert_eq!(
        read.fleet_group.as_deref(),
        Some("\u{fffd}[2J"),
        "fleet_group"
    );
    assert_eq!(
        read.archive_id.as_deref(),
        Some("a\u{fffd}]0;x\u{fffd}"),
        "archive_id"
    );
    assert_eq!(read.version.as_deref(), Some("0.6.2\u{fffd}31m"), "version");
    assert_eq!(
        read.hostname.map(|h| h.len()),
        Some(crate::inventory::TEXT_MAX),
        "a long text is cut"
    );
}

// What must work: findings and the report.

fn hosts(names: &[&str]) -> Hosts {
    let text: String = names
        .iter()
        .map(|n| {
            format!("[[server]]\nname = \"{n}\"\nurl = \"https://{n}.example\"\nkey_file = \"k\"\n")
        })
        .collect();
    parse_hosts(&text).expect("hosts")
}

const NOW: OffsetDateTime = datetime!(2027-01-15 00:00 UTC);

fn rules(found: &[Finding]) -> Vec<(&'static str, Vec<String>)> {
    found.iter().map(|f| (f.rule, f.servers.clone())).collect()
}

/// Two single servers and a PostgreSQL group of two, as the P0 slice's
/// done-when states it: the group is found by its archive, one key is
/// inside one server's own period, one certificate is 20 days from its
/// expiry, and a stopped server is unreachable.
#[test]
fn four_servers_two_on_one_archive_are_listed_grouped_and_judged() {
    let h = hosts(&["single-a", "single-b", "pg-1", "pg-2", "stopped"]);
    let mut a = inventory_of("arch-a", "0.6.2", Some("eu"));
    a["keys"]["access"] = json!({"expiry_warning_days": {"days": 45, "configurable": true},
                                 "expiring_count": 1, "expiring": [{"id": "0a0a0a0a0a0a0a0a"}]});
    let mut b = inventory_of("arch-b", "0.6.2", Some("eu"));
    b["tls"]["certificates"][0]["not_after"] = json!("2027-02-04T00:00:00Z");
    let pg = inventory_of("arch-pg", "0.6.2", Some("eu"));
    let outcomes = vec![
        Outcome::Answered(Box::new(member(&a))),
        Outcome::Answered(Box::new(member(&b))),
        Outcome::Answered(Box::new(member(&pg))),
        Outcome::Answered(Box::new(member(&pg))),
        Outcome::Unreachable("connection refused".to_owned()),
    ];
    let grouped = archives(&h, &outcomes);
    assert_eq!(
        grouped.get("arch-pg").cloned(),
        Some(vec!["pg-1".to_owned(), "pg-2".to_owned()]),
        "the PostgreSQL pair share one archive"
    );
    assert_eq!(grouped.len(), 3, "three archives among four servers");
    let found = findings(&h, &outcomes, NOW, Thresholds::DEFAULT);
    assert_eq!(
        rules(&found),
        [
            ("unreachable", vec!["stopped".to_owned()]),
            ("key_expiring", vec!["single-a".to_owned()]),
            ("tls_expiring", vec!["single-b".to_owned()]),
        ],
        "{found:?}"
    );
    assert!(
        found[1].detail.contains("45 days") && found[1].detail.contains("0a0a0a0a0a0a0a0a"),
        "the server's own period and the key's id: {}",
        found[1].detail
    );
    let text = report_text(&h, &outcomes, &found);
    assert!(text.contains("archive arch-pg: pg-1, pg-2"), "{text}");
    assert!(
        text.contains("stopped  unreachable  connection refused"),
        "{text}"
    );
}

#[test]
fn the_servers_of_one_archive_on_two_releases_are_critical() {
    let h = hosts(&["pg-1", "pg-2"]);
    let outcomes = vec![
        Outcome::Answered(Box::new(member(&inventory_of("arch", "0.6.2", None)))),
        Outcome::Answered(Box::new(member(&inventory_of("arch", "0.6.3", None)))),
    ];
    let found = findings(&h, &outcomes, NOW, Thresholds::DEFAULT);
    assert_eq!(
        found
            .iter()
            .map(|f| (f.rule, f.severity))
            .collect::<Vec<_>>(),
        [
            ("version_split_group", "critical"),
            ("version_split", "info")
        ],
        "one archive must run one release: {found:?}"
    );
}

#[test]
fn releases_split_by_group_and_catalogs_pending_and_old_purges_are_found() {
    let h = hosts(&["a", "b", "c"]);
    let mut c = inventory_of("c", "0.6.1", Some("us"));
    c["catalog"]["tenant_catalogs"] = json!({"older_schema": 2, "newer_schema": 1});
    c["keys"]["purges_awaiting_rotation"] =
        json!({"purges": 3, "tenants": 1, "oldest": "2026-12-01T00:00:00Z"});
    let outcomes = vec![
        Outcome::Answered(Box::new(member(&inventory_of("a", "0.6.2", Some("eu"))))),
        Outcome::Answered(Box::new(member(&inventory_of("b", "0.6.2", Some("eu"))))),
        Outcome::Answered(Box::new(member(&c))),
    ];
    let found = findings(&h, &outcomes, NOW, Thresholds::DEFAULT);
    assert_eq!(
        rules(&found),
        [
            ("schema_pending", vec!["c".to_owned()]),
            ("purges_awaiting_rotation", vec!["c".to_owned()]),
        ],
        "two groups of one release each: no split: {found:?}"
    );
    let later = findings(
        &h,
        &outcomes,
        NOW,
        Thresholds {
            purge_days: 60,
            ..Thresholds::DEFAULT
        },
    );
    assert!(
        later.iter().all(|f| f.rule != "purges_awaiting_rotation"),
        "45 days is within a 60-day threshold"
    );
}

#[test]
fn a_certificate_31_days_from_expiry_is_not_found_and_one_expired_is() {
    let h = hosts(&["a", "b"]);
    let mut a = inventory_of("a", "0.6.2", None);
    a["tls"]["certificates"][0]["not_after"] = json!("2027-02-15T00:00:01Z");
    let mut b = inventory_of("b", "0.6.2", None);
    b["tls"]["certificates"][0]["not_after"] = json!("2026-12-01T00:00:00Z");
    let outcomes = vec![
        Outcome::Answered(Box::new(member(&a))),
        Outcome::Answered(Box::new(member(&b))),
    ];
    let found = findings(&h, &outcomes, NOW, Thresholds::DEFAULT);
    assert_eq!(
        rules(&found),
        [("tls_expiring", vec!["b".to_owned()])],
        "{found:?}"
    );
}

/// The two certificates of a listener are renewed apart, so each is judged,
/// and the finding says which it is.
#[test]
fn each_certificate_of_a_listener_is_judged() {
    let h = hosts(&["a"]);
    let mut a = inventory_of("a", "0.7.1", None);
    a["tls"]["certificates"] = json!([
        {"plane": "both", "source": "live", "not_after": "2028-01-01T00:00:00Z",
         "key_algorithm": "ecdsa-p256"},
        {"plane": "both", "source": "live", "not_after": "2027-01-20T00:00:00Z",
         "key_algorithm": "ml-dsa-65"},
    ]);
    let outcomes = vec![Outcome::Answered(Box::new(member(&a)))];
    let found = findings(&h, &outcomes, NOW, Thresholds::DEFAULT);
    let details: Vec<&str> = found.iter().map(|f| f.detail.as_str()).collect();
    assert_eq!(
        details,
        ["the ml-dsa-65 certificate of the one listener expires 2027-01-20T00:00:00Z"],
        "the second alone runs out"
    );
}

#[test]
fn a_report_prints_a_servers_escape_as_the_replacement_character() {
    let h = hosts(&["a"]);
    let outcomes = vec![Outcome::Answered(Box::new(member(&inventory_of(
        "a",
        "0.6.2",
        Some("\u{1b}[2J"),
    ))))];
    let found = findings(&h, &outcomes, NOW, Thresholds::DEFAULT);
    for text in [
        report_text(&h, &outcomes, &found),
        report_json(&h, &outcomes, &found).to_string(),
    ] {
        assert!(!text.contains('\u{1b}'), "no escape: {text:?}");
        assert!(
            text.contains('\u{fffd}'),
            "the replacement character: {text:?}"
        );
    }
}

// What must work: the pull, against servers on the loopback address.

/// A TLS server for `fanout` tests: answers each request with `body`
/// after `pause`, and keeps the most connections it held at once.
struct Stub {
    server: StubServer,
    most: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
    ca: PathBuf,
    key: PathBuf,
}

fn stub(body: Vec<u8>, pause: Duration) -> Stub {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("dir");
    let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).expect("a cert");
    let (ca, key_pem) = (dir.path().join("ca.pem"), dir.path().join("key.pem"));
    std::fs::write(&ca, made.cert.pem()).expect("written");
    std::fs::write(&key_pem, made.signing_key.serialize_pem()).expect("written");
    std::fs::set_permissions(&key_pem, std::fs::Permissions::from_mode(0o600)).expect("mode");
    let key = dir.path().join("token");
    std::fs::write(&key, "vcs_0123456789abcdef_token\n").expect("written");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).expect("mode");
    let tls = crate::api::tls_config(&ca, &key_pem).expect("tls");
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (held, kept) = (now.clone(), most.clone());
    let body = Arc::new(body);
    let server = StubServer::start(move |tcp: TcpStream| {
        let at_once = held.fetch_add(1, Ordering::SeqCst) + 1;
        kept.fetch_max(at_once, Ordering::SeqCst);
        let connection = rustls::ServerConnection::new(tls.clone()).expect("a connection");
        let mut tls = rustls::StreamOwned::new(connection, tcp);
        let mut request = Vec::new();
        let mut buffer = [0; 1024];
        while !request.ends_with(b"\r\n\r\n") {
            match tls.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => request.extend_from_slice(&buffer[..n]),
            }
        }
        std::thread::sleep(pause);
        // Counted off before the answer: the client may open the next
        // connection as soon as it has read this one.
        held.fetch_sub(1, Ordering::SeqCst);
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        let _ = tls.write_all(head.as_bytes());
        let _ = tls.write_all(&body);
        let _ = tls.flush();
    });
    Stub {
        server,
        most,
        _dir: dir,
        ca,
        key,
    }
}

fn hosts_at(s: &Stub, count: usize) -> Hosts {
    let text: String = (0..count)
        .map(|i| {
            format!(
                "[[server]]\nname = \"s{i}\"\nurl = \"https://127.0.0.1:{}\"\nkey_file = {:?}\nca = {:?}\n",
                s.server.address().port(),
                s.key,
                s.ca
            )
        })
        .collect();
    parse_hosts(&text).expect("hosts")
}

const LOOPBACK: Fanout = Fanout {
    allow_loopback: true,
    ..Fanout::DEFAULT
};

/// The test's runtime: several workers, so 200 targets can be in flight
/// and the cap, not the runtime, is what bounds them.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("a runtime")
}

/// One lock for the pulls: the TLS profile is the process's.
static PULLS: Mutex<()> = Mutex::new(());

#[test]
fn a_hosts_file_of_200_never_holds_more_than_64_connections() {
    let _one = PULLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let body = inventory_of("a", "0.6.2", None).to_string().into_bytes();
    let s = stub(body, Duration::from_millis(100));
    let h = hosts_at(&s, 200);
    let outcomes = runtime().block_on(pull(&h, LOOPBACK));
    assert_eq!(outcomes.len(), 200, "an outcome for each");
    assert!(
        outcomes.iter().all(|o| matches!(o, Outcome::Answered(_))),
        "each answered: {:?}",
        outcomes.iter().find(|o| !matches!(o, Outcome::Answered(_)))
    );
    let most = s.most.load(Ordering::SeqCst);
    assert!(most <= 64, "at most 64 at once, {most} were");
    assert!(most > 1, "several at once, {most} were");
}

#[test]
fn a_loopback_target_is_refused_without_the_flag_and_nothing_connects() {
    let _one = PULLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let s = stub(Vec::new(), Duration::ZERO);
    let h = hosts_at(&s, 1);
    let outcomes = runtime().block_on(pull(&h, Fanout::DEFAULT));
    assert!(
        matches!(&outcomes[0], Outcome::Unreachable(why) if why.contains("loopback")),
        "{outcomes:?}"
    );
    assert_eq!(s.most.load(Ordering::SeqCst), 0, "no connection was made");
}

#[test]
fn a_link_local_target_is_refused_before_any_connection() {
    let _one = PULLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let metadata = Ipv4Addr::new(169, 254, 169, 254);
    let h = parse_hosts(&format!(
        "[[server]]\nname = \"meta\"\nurl = \"https://{metadata}\"\nkey_file = \"/nonexistent\"\n",
    ))
    .expect("hosts");
    let outcomes = runtime().block_on(pull(&h, LOOPBACK));
    assert!(
        matches!(&outcomes[0], Outcome::Unreachable(why) if why.contains("link-local")),
        "refused by its address, before the key file is read: {outcomes:?}"
    );
}

#[test]
fn a_stopped_server_is_unreachable_with_its_cause() {
    let _one = PULLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let s = stub(Vec::new(), Duration::ZERO);
    let port = {
        let free = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        free.local_addr().expect("address").port()
    };
    let text = format!(
        "[[server]]\nname = \"down\"\nurl = \"https://127.0.0.1:{port}\"\nkey_file = {:?}\nca = {:?}\n",
        s.key, s.ca
    );
    let outcomes = runtime().block_on(pull(&parse_hosts(&text).expect("hosts"), LOOPBACK));
    assert!(
        matches!(&outcomes[0], Outcome::Unreachable(why) if why.to_lowercase().contains("connect")),
        "{outcomes:?}"
    );
}

#[test]
fn an_answer_past_the_byte_cap_or_the_time_cap_is_unreachable() {
    let _one = PULLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let s = stub(vec![b' '; 4096], Duration::ZERO);
    let small = Fanout {
        body_bytes: 1024,
        ..LOOPBACK
    };
    let outcomes = runtime().block_on(pull(&hosts_at(&s, 1), small));
    assert!(
        matches!(&outcomes[0], Outcome::Unreachable(why) if why.contains("passes 1024 bytes")),
        "{outcomes:?}"
    );
    let slow = stub(Vec::new(), Duration::from_secs(3));
    let quick = Fanout {
        timeout: Duration::from_millis(500),
        ..LOOPBACK
    };
    let outcomes = runtime().block_on(pull(&hosts_at(&slow, 1), quick));
    assert!(
        matches!(&outcomes[0], Outcome::Unreachable(why) if why.contains("within")),
        "{outcomes:?}"
    );
}
