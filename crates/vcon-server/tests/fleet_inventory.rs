// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server fleet inventory` against real servers (cargo feature
//! `fleet`): two servers with the inventory on, each with its own warning
//! period and certificate, and a third that is stopped. The servers on one
//! PostgreSQL database are in tests/serve.rs's `postgres` module.
#![cfg(feature = "fleet")]

use std::io::BufRead as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use serde_json::Value;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vcon-server"))
}

fn private(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).expect("written");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).expect("mode");
}

/// A server with the inventory on, its certificate valid for `cert_days`
/// and `extra` added to its configuration.
struct Server {
    dir: tempfile::TempDir,
    config: PathBuf,
    ca: PathBuf,
    child: Option<Child>,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Server {
    fn new(cert_days: i64, extra: &str) -> Server {
        let dir = tempfile::tempdir().expect("dir");
        let data = dir.path().join("data");
        std::fs::create_dir(&data).expect("data dir");
        let master = dir.path().join("master.key");
        let mut bytes = [0u8; 32];
        aws_lc_rs::rand::fill(&mut bytes).expect("random");
        private(&master, &bytes);
        let key = rcgen::KeyPair::generate().expect("a key");
        let mut params =
            rcgen::CertificateParams::new(vec!["localhost".to_owned()]).expect("params");
        params.not_after = time::OffsetDateTime::now_utc() + time::Duration::days(cert_days);
        let cert = params.self_signed(&key).expect("signed");
        let (ca, tls_key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
        std::fs::write(&ca, cert.pem()).expect("written");
        private(&tls_key, key.serialize_pem().as_bytes());
        let config = dir.path().join("vcon-server.toml");
        std::fs::write(
            &config,
            format!(
                "listen = \"127.0.0.1:0\"\ndata_dir = {data:?}\nmaster_key = {master:?}\n\n\
                 [tls]\ncert = {ca:?}\nkey = {tls_key:?}\n\n[fleet]\ninventory = true\n\n{extra}"
            ),
        )
        .expect("written");
        Server {
            dir,
            config,
            ca,
            child: None,
            port: 0,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        binary()
            .args(args)
            .arg("--config")
            .arg(&self.config)
            .output()
            .expect("runs")
    }

    fn json(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).expect("JSON")
    }

    /// Starts it and waits for its serving line.
    fn start(&mut self) {
        let mut child = binary()
            .arg("serve")
            .arg("--config")
            .arg(&self.config)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starts");
        let stderr = child.stderr.take().expect("piped");
        self.child = Some(child);
        let (tx, rx) = std::sync::mpsc::channel();
        // thread-detached: it drains stderr until the server ends at the drop
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                let _ = tx.send(line);
            }
        });
        let port = loop {
            let line = rx
                .recv_timeout(Duration::from_secs(30))
                .expect("serve says where it listens");
            if let Some(at) = line
                .split_whitespace()
                .find_map(|f| f.strip_prefix("listen="))
                && line.contains("serving")
            {
                break at
                    .rsplit(':')
                    .next()
                    .and_then(|p| p.parse().ok())
                    .expect("a port");
            }
        };
        self.port = port;
    }

    /// A key file holding a new `inventory` key.
    fn inventory_key(&self) -> PathBuf {
        let made = self.json(&[
            "key",
            "create",
            "--operator",
            "--scope",
            "inventory",
            "--label",
            "fleet",
        ]);
        let file = self.dir.path().join("inventory.key");
        private(&file, made["token"].as_str().expect("a token").as_bytes());
        file
    }
}

fn host(name: &str, port: u16, key: &Path, ca: &Path) -> String {
    format!(
        "[[server]]\nname = {name:?}\nurl = \"https://localhost:{port}\"\nkey_file = {key:?}\nca = {ca:?}\n"
    )
}

/// The P0 slice's listing, on servers in data directories: each is listed
/// with its own archive, a key inside one server's own warning period and
/// not the other's is found, a certificate 20 days from its expiry is
/// found, and a stopped server is unreachable and makes the exit 1.
#[test]
fn two_servers_and_a_stopped_one_are_listed_and_judged() {
    let mut a = Server::new(365, "[keys]\nexpiry_warning_days = 45\n");
    let mut b = Server::new(20, "");
    for s in [&a, &b] {
        let tenant = s.json(&["tenant", "create", "acme"]);
        let id = tenant["id"].as_str().expect("an id").to_owned();
        s.json(&[
            "key",
            "create",
            "--tenant",
            &id,
            "--scope",
            "read",
            "--label",
            "forty",
            "--expires-days",
            "40",
        ]);
    }
    let (key_a, key_b) = (a.inventory_key(), b.inventory_key());
    a.start();
    b.start();
    let stopped = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("a port")
        .local_addr()
        .expect("address")
        .port();
    let hosts = a.dir.path().join("hosts.toml");
    std::fs::write(
        &hosts,
        [
            host("a", a.port, &key_a, &a.ca),
            host("b", b.port, &key_b, &b.ca),
            host("stopped", stopped, &key_a, &a.ca),
        ]
        .concat(),
    )
    .expect("written");
    let out = binary()
        .args([
            "fleet",
            "inventory",
            "--json",
            "--allow-loopback",
            "--hosts",
        ])
        .arg(&hosts)
        .output()
        .expect("runs");
    assert_eq!(
        out.status.code(),
        Some(1),
        "a finding and a stopped server: {out:?}"
    );
    let report: Value = serde_json::from_slice(&out.stdout).expect("one JSON document");
    let statuses: Vec<(&str, &str)> = report["servers"]
        .as_array()
        .expect("servers")
        .iter()
        .map(|s| {
            (
                s["name"].as_str().expect("a name"),
                s["status"].as_str().expect("a status"),
            )
        })
        .collect();
    assert_eq!(
        statuses,
        [
            ("a", "answered"),
            ("b", "answered"),
            ("stopped", "unreachable")
        ],
        "{report}"
    );
    assert_ne!(
        report["servers"][0]["archive_id"], report["servers"][1]["archive_id"],
        "two data directories, two archives"
    );
    let found: Vec<(&str, &str)> = report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| {
            (
                f["rule"].as_str().expect("a rule"),
                f["servers"][0].as_str().expect("a server"),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("unreachable", "stopped"),
            ("key_expiring", "a"),
            ("tls_expiring", "b"),
        ],
        "the 40-day key is inside a's 45 days and not b's 31: {report}"
    );
    for s in [&a, &b] {
        let mode = std::fs::metadata(s.dir.path().join("data/instance.id"))
            .expect("the instance id")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "the instance id is private");
    }
}

/// A server with a certificate of each kind lists both, and the finding is
/// for the second of the file, which alone is about to expire.
#[test]
fn the_second_certificate_of_a_listener_is_listed_and_judged() {
    let mut server = Server::new(365, "");
    let mut together = [String::new(), String::new(), String::new()];
    for (algorithm, days) in [("es256", "300"), ("ml-dsa-65", "20")] {
        let dir = server.dir.path().join(algorithm);
        std::fs::create_dir(&dir).expect("a directory");
        let made = binary()
            .args(["cert", "create", "--name", "localhost", "--days", days])
            .args(["--algorithm", algorithm, "--dir"])
            .arg(&dir)
            .output()
            .expect("runs");
        assert!(made.status.success(), "{algorithm}: {made:?}");
        for (all, file) in together.iter_mut().zip(["cert.pem", "key.pem", "ca.pem"]) {
            all.push_str(&std::fs::read_to_string(dir.join(file)).expect("made"));
        }
    }
    let [chain, keys, authorities] = together;
    std::fs::write(server.dir.path().join("cert.pem"), chain).expect("written");
    private(&server.dir.path().join("key.pem"), keys.as_bytes());
    let ca = server.dir.path().join("ca.pem");
    std::fs::write(&ca, authorities).expect("written");
    let key = server.inventory_key();
    server.start();
    let hosts = server.dir.path().join("hosts.toml");
    std::fs::write(&hosts, host("a", server.port, &key, &ca)).expect("written");
    let read = |days: &str| -> Value {
        let out = binary()
            .args(["fleet", "inventory", "--json", "--allow-loopback"])
            .args(["--tls-days", days, "--hosts"])
            .arg(&hosts)
            .output()
            .expect("runs");
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {out:?}"))
    };
    for (days, expected) in [
        ("10", vec![]),
        ("30", vec!["ml-dsa-65"]),
        ("310", vec!["ecdsa-p256", "ml-dsa-65"]),
    ] {
        let report = read(days);
        let found: Vec<&str> = report["findings"]
            .as_array()
            .expect("findings")
            .iter()
            .filter(|f| f["rule"] == "tls_expiring")
            .map(|f| f["detail"].as_str().expect("a detail"))
            .collect();
        assert_eq!(found.len(), expected.len(), "{days} days: {report}");
        for (detail, algorithm) in found.iter().zip(expected) {
            assert!(
                detail.starts_with(&format!("the {algorithm} certificate of the one listener")),
                "{days} days: {detail}"
            );
        }
    }
}

#[test]
fn a_server_without_the_table_serves_no_inventory_and_makes_no_instance_id() {
    let mut s = Server::new(365, "");
    let text = std::fs::read_to_string(&s.config).expect("read");
    std::fs::write(&s.config, text.replace("[fleet]\ninventory = true\n", "")).expect("written");
    let key = s.inventory_key();
    s.start();
    let hosts = s.dir.path().join("hosts.toml");
    std::fs::write(&hosts, host("off", s.port, &key, &s.ca)).expect("written");
    let out = binary()
        .args(["fleet", "inventory", "--allow-loopback", "--hosts"])
        .arg(&hosts)
        .output()
        .expect("runs");
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        text.contains("off  unreachable  the server answered 404 no-route"),
        "the route is not served: {text}"
    );
    assert!(
        !s.dir.path().join("data/instance.id").exists(),
        "nothing is written while the inventory is off"
    );
}

#[test]
fn fleet_inventory_reads_no_server_configuration() {
    let out = binary()
        .args([
            "fleet",
            "inventory",
            "--hosts",
            "/nonexistent",
            "--config",
            "/etc/x",
        ])
        .output()
        .expect("runs");
    assert_eq!(out.status.code(), Some(2), "a usage error: {out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("drop --config"),
        "{out:?}"
    );
    let out = binary()
        .args(["fleet", "inventory", "--hosts", "/nonexistent"])
        .output()
        .expect("runs");
    assert_eq!(
        out.status.code(),
        Some(1),
        "a hosts file that cannot be read: {out:?}"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("hosts file: /nonexistent"),
        "{out:?}"
    );
}
