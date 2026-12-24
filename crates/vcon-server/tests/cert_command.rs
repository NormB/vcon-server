// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server cert create`, run as its own process: the three files it
//! writes, what the server and a client make of them, and what it refuses.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::Arc;

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

fn cert_create(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vcon-server"))
        .args(["cert", "create", "--dir"])
        .arg(dir)
        .args(args)
        .output()
        .expect("runs")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// The JSON line a run that succeeded printed.
fn printed(out: &Output) -> Value {
    assert!(out.status.success(), "it makes one: {}", stderr(out));
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.lines().count(), 1, "one line: {text}");
    serde_json::from_str(&text).expect("JSON")
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path)
        .expect("the file")
        .permissions()
        .mode()
        & 0o7777
}

/// A handshake in memory between the server's own TLS configuration of the
/// files in `dir` and a client that trusts only the certificate in `trusted`
/// and asks for `name`.
fn handshake(dir: &Path, trusted: &Path, name: &str) -> Result<(), rustls::Error> {
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    let server = vcon_server::api::tls_config(&cert, &key).expect("the server takes the pair");
    let mut roots = rustls::RootCertStore::empty();
    for authority in CertificateDer::pem_file_iter(trusted).expect("the file") {
        roots.add(authority.expect("a certificate"))?;
    }
    let client = vcon_server::tls::Profile::default()
        .client_builder()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(name.to_owned()).expect("a name");
    let mut client = rustls::ClientConnection::new(Arc::new(client), name)?;
    let mut server = rustls::ServerConnection::new(server)?;
    while client.is_handshaking() || server.is_handshaking() {
        let mut wire = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut wire).expect("into memory");
        }
        let mut read = wire.as_slice();
        while !read.is_empty() {
            server.read_tls(&mut read).expect("from memory");
            server.process_new_packets()?;
        }
        let mut wire = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut wire).expect("into memory");
        }
        let mut read = wire.as_slice();
        while !read.is_empty() {
            client.read_tls(&mut read).expect("from memory");
            client.process_new_packets()?;
        }
    }
    Ok(())
}

#[test]
fn the_key_is_its_owners_alone_and_the_line_says_what_was_made() {
    let dir = tempfile::tempdir().expect("temp dir");
    let before = OffsetDateTime::now_utc();
    let line = printed(&cert_create(
        dir.path(),
        &["--name", "VCON.example.com", "--name", "192.0.2.10"],
    ));
    let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
    assert_eq!(mode(&key), 0o600, "no one else reads the key");
    assert_eq!(line["cert"], cert.display().to_string(), "the certificate");
    assert_eq!(line["key"], key.display().to_string(), "the key");
    let ca = dir.path().join("ca.pem");
    assert_eq!(line["ca"], ca.display().to_string(), "the authority");
    let files = std::fs::read_dir(dir.path())
        .expect("the directory")
        .count();
    assert_eq!(files, 3, "and no other file: the authority's key is gone");
    for public in [&cert, &ca] {
        let text = std::fs::read_to_string(public).expect("the file");
        assert!(
            !text.contains("PRIVATE KEY"),
            "{} holds no key",
            public.display()
        );
    }
    assert_eq!(
        line["names"],
        serde_json::json!(["vcon.example.com", "192.0.2.10"]),
        "the names, as the certificate holds them"
    );
    let expires = OffsetDateTime::parse(line["expires_at"].as_str().expect("a time"), &Rfc3339)
        .expect("RFC 3339");
    let days = (expires - before).whole_days();
    assert_eq!(days, 90, "good for 90 days unless told otherwise");
}

#[test]
fn a_client_that_trusts_the_file_reaches_the_server_by_each_name_and_no_other() {
    let dir = tempfile::tempdir().expect("temp dir");
    let names = ["vcon.example.com", "192.0.2.10", "2001:db8::10"];
    let args: Vec<&str> = names.iter().flat_map(|name| ["--name", name]).collect();
    printed(&cert_create(dir.path(), &args));
    let ca = dir.path().join("ca.pem");
    for name in names {
        assert_eq!(handshake(dir.path(), &ca, name), Ok(()), "by {name}");
    }
    for name in ["other.example.com", "192.0.2.11", "2001:db8::11"] {
        let refused = handshake(dir.path(), &ca, name).expect_err("a name it does not hold");
        assert!(
            matches!(
                refused,
                rustls::Error::InvalidCertificate(
                    rustls::CertificateError::NotValidForNameContext { .. }
                )
            ),
            "{name}: refused for the name: {refused:?}"
        );
    }
}

/// Each run makes an authority of its own: a client of one server trusts no
/// other server's certificate.
#[test]
fn an_authority_vouches_for_its_own_certificate_alone() {
    let (one, two) = (
        tempfile::tempdir().expect("temp dir"),
        tempfile::tempdir().expect("temp dir"),
    );
    for dir in [&one, &two] {
        printed(&cert_create(dir.path(), &["--name", "vcon.example.com"]));
    }
    let other = two.path().join("ca.pem");
    let refused =
        handshake(one.path(), &other, "vcon.example.com").expect_err("another run's authority");
    assert!(
        matches!(refused, rustls::Error::InvalidCertificate(_)),
        "the certificate is refused: {refused:?}"
    );
}

/// The certificates of `file` in `dir`, by the algorithm of their key, whose
/// identifier each holds.
fn algorithms(dir: &Path, file: &str) -> Vec<&'static str> {
    use rustls::pki_types::alg_id;
    let known = [
        (alg_id::ECDSA_P256, "ecdsa-p256"),
        (alg_id::ML_DSA_65, "ml-dsa-65"),
        (alg_id::ML_DSA_87, "ml-dsa-87"),
    ];
    CertificateDer::pem_file_iter(dir.join(file))
        .expect("the file")
        .map(|der| {
            let der = der.expect("PEM");
            let holds = |id: &[u8]| der.windows(id.len()).any(|at| at == id);
            let found = known.iter().find(|(id, _)| holds(id.as_ref()));
            found.expect("a known algorithm").1
        })
        .collect()
}

/// Each algorithm makes what it says, a server takes the files, and each
/// client that trusts `ca.pem` gets in, without a classical key exchange too.
#[test]
fn each_algorithm_makes_certificates_that_a_server_and_its_clients_take() {
    for (algorithm, kinds, named) in [
        (
            None,
            &["ecdsa-p256", "ml-dsa-65"][..],
            &["ECDSA P-256", "ML-DSA-65"][..],
        ),
        (Some("ml-dsa-65"), &["ml-dsa-65"], &["ML-DSA-65"]),
        (Some("ml-dsa-87"), &["ml-dsa-87"], &["ML-DSA-87"]),
        (Some("es256"), &["ecdsa-p256"], &["ECDSA P-256"]),
    ] {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut args = vec!["--name", "vcon.example.com"];
        args.extend(algorithm.iter().flat_map(|a| ["--algorithm", a]));
        let line = printed(&cert_create(dir.path(), &args));
        assert_eq!(
            line["algorithms"],
            serde_json::json!(named),
            "{algorithm:?}"
        );
        for file in ["cert.pem", "ca.pem"] {
            assert_eq!(algorithms(dir.path(), file), kinds, "{algorithm:?}: {file}");
        }
        let ca = dir.path().join("ca.pem");
        assert_eq!(
            handshake(dir.path(), &ca, "vcon.example.com"),
            Ok(()),
            "{algorithm:?}"
        );
    }
    // The one for tls.profile = "cnsa2".
    let dir = tempfile::tempdir().expect("temp dir");
    printed(&cert_create(
        dir.path(),
        &["--name", "vcon.example.com", "--algorithm", "ml-dsa-87"],
    ));
    let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
    let cnsa2 = vcon_server::tls::Profile::Cnsa2;
    assert!(
        vcon_server::api::tls_config_named(&cert, &key, "tls.key", cnsa2).is_ok(),
        "the profile takes it"
    );
}

/// OpenSSL, which reads the certificates its own way, finds each good by its
/// strictest rules. The host's may be older than ML-DSA, so the classical one
/// is what every host checks.
#[test]
fn openssl_finds_the_certificate_good_by_its_strictest_rules() {
    let dir = tempfile::tempdir().expect("temp dir");
    let names = ["--name", "*.example.com", "--name", "192.0.2.10"];
    let args = [&names[..], &["--algorithm", "es256"]].concat();
    printed(&cert_create(dir.path(), &args));
    let openssl = |args: &[&str]| {
        let out = Command::new("openssl")
            .args(args)
            .current_dir(dir.path())
            .output()
            .expect("openssl runs");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{args:?}: {text}{}", stderr(&out));
        text
    };
    for host in [
        ["-verify_hostname", "a.example.com"],
        ["-verify_ip", "192.0.2.10"],
    ] {
        let verify = ["verify", "-x509_strict", "-purpose", "sslserver"];
        openssl(&[&verify[..], &host, &["-CAfile", "ca.pem", "cert.pem"]].concat());
    }
    let shown = openssl(&["x509", "-in", "cert.pem", "-noout", "-text"]);
    for says in [
        "Version: 3",
        "Issuer: CN = vcon-server cert create",
        "Subject: CN = *.example.com",
        "DNS:*.example.com, IP Address:192.0.2.10",
        "TLS Web Server Authentication",
        "CA:FALSE",
        "Digital Signature",
    ] {
        let flat = shown.replace("CN=", "CN = ");
        assert!(flat.contains(says), "{says}: {shown}");
    }
    openssl(&["pkey", "-in", "key.pem", "-check", "-noout"]);
}

#[test]
fn a_file_that_is_there_is_never_overwritten() {
    for there in ["cert.pem", "key.pem", "ca.pem"] {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join(there), "mine").expect("write");
        let out = cert_create(dir.path(), &["--name", "vcon.example.com"]);
        assert_eq!(out.status.code(), Some(1), "{there}: refused");
        assert!(
            stderr(&out).contains(&format!("{there} is there already and is not overwritten")),
            "the refusal names {there}: {}",
            stderr(&out)
        );
        let files: Vec<_> = std::fs::read_dir(dir.path())
            .expect("the directory")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        assert_eq!(files, [there], "nothing was added beside {there}");
        assert_eq!(
            std::fs::read(dir.path().join(there)).expect("read"),
            b"mine",
            "{there} is as it was"
        );
    }
}

#[test]
fn a_second_run_leaves_the_first_ones_files() {
    let dir = tempfile::tempdir().expect("temp dir");
    printed(&cert_create(dir.path(), &["--name", "vcon.example.com"]));
    let read = || {
        ["cert.pem", "key.pem", "ca.pem"]
            .map(|f| std::fs::read(dir.path().join(f)).expect("the file"))
    };
    let first = read();
    let out = cert_create(dir.path(), &["--name", "vcon.example.com"]);
    assert_eq!(out.status.code(), Some(1), "refused: {}", stderr(&out));
    assert!(first == read(), "the files are the first run's");
}

#[test]
fn a_link_that_leads_elsewhere_is_not_written_through() {
    let dir = tempfile::tempdir().expect("temp dir");
    let elsewhere = dir.path().join("elsewhere");
    std::os::unix::fs::symlink(&elsewhere, dir.path().join("key.pem")).expect("a link");
    let out = cert_create(dir.path(), &["--name", "vcon.example.com"]);
    assert_eq!(out.status.code(), Some(1), "refused: {}", stderr(&out));
    assert!(
        !elsewhere.exists(),
        "no key was written where the link leads"
    );
}

#[test]
fn days_name_a_missing_name_and_a_configuration_file_are_checked() {
    let dir = tempfile::tempdir().expect("temp dir");
    for (args, says) in [
        (&["--name", "a.example.com", "--days", "0"][..], "1..=825"),
        (&["--name", "a.example.com", "--days", "826"][..], "1..=825"),
        (&[][..], "--name <NAME>"),
        (
            &["--name", "a.example.com", "--config", "c.toml"][..],
            "`vcon-server cert create` reads no configuration: drop --config",
        ),
    ] {
        let out = cert_create(dir.path(), args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: a usage error");
        assert!(
            stderr(&out).contains(says),
            "{args:?}: it says {says:?}: {}",
            stderr(&out)
        );
    }
    let left = std::fs::read_dir(dir.path())
        .expect("the directory")
        .count();
    assert_eq!(left, 0, "nothing was made");
}
