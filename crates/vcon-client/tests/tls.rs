// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A server with each TLS profile is reached, and a certificate that is not
//! trusted ends a run before the key is sent.

mod common;

#[path = "../../vcon-server/tests/support/broken_pem.rs"]
mod broken_pem;

use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::stub_server::StubServer;
use common::{Server, private, program, run, vcon};
use vcon_client::{Client, ClientFile, Error, Key, Options, Profile};

/// The certificates of the server's own tests for the cnsa2 profile.
fn cnsa2(name: &str) -> String {
    let path = format!(
        "{}/../vcon-server/tests/data/cnsa2/openssl/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).expect("a fixture")
}

#[test]
fn a_cnsa2_server_is_reached_and_no_other_one_is_with_that_profile() {
    let server = Server::start_as(
        "",
        "cnsa2",
        &cnsa2("server.pem"),
        &cnsa2("server.key"),
        &cnsa2("ca.pem"),
    );
    let mut options = server.options();
    options.tls_profile = Profile::Cnsa2;
    let client = Client::new(&server.url(), &server.key(), &options).expect("a client");
    assert!(client.store(&vcon(1)).expect("stored").new, "over cnsa2");

    let classical = Server::start();
    let mut options = classical.options();
    options.tls_profile = Profile::Cnsa2;
    let client = Client::new(&classical.url(), &classical.key(), &options).expect("a client");
    let error = client.store(&vcon(1)).expect_err("no common algorithms");
    assert!(
        matches!(&error, Error::Untrusted(..)),
        "it does not fall back: {error}"
    );
}

/// With no classical key exchange the server, which has X25519MLKEM768, is
/// reached; one without it is not, by the program and by the library, and the
/// refusal names the setting. The last switch typed wins over the file.
#[test]
fn a_server_without_a_post_quantum_key_exchange_can_be_refused() {
    use rustls::crypto::aws_lc_rs::kx_group;
    use rustls::pki_types::pem::PemObject as _;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};

    let server = Server::start();
    let mut options = server.options();
    options.allow_classical_tls = false;
    let client = Client::new(&server.url(), &server.key(), &options).expect("a client");
    assert!(client.store(&vcon(1)).expect("stored").new, "over ML-KEM");

    let mut provider = Arc::unwrap_or_clone(vcon_server::tls::provider());
    provider.kx_groups = vec![kx_group::X25519, kx_group::SECP256R1];
    let chain = CertificateDer::pem_file_iter(server.path("cert.pem"))
        .expect("the file")
        .collect::<Result<_, _>>()
        .expect("PEM");
    let key = PrivateKeyDer::from_pem_file(server.path("key.pem")).expect("the key");
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .expect("a server");
    let config = Arc::new(config);
    let agreed = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&agreed);
    let classical = StubServer::start(move |mut stream| {
        let mut tls = rustls::ServerConnection::new(Arc::clone(&config)).expect("a connection");
        while tls.is_handshaking() && tls.complete_io(&mut stream).is_ok() {}
        if !tls.is_handshaking() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let port = classical.address().port();
    let url = format!("https://localhost:{port}");
    let client = Client::new(&url, &server.key(), &options).expect("a client");
    let error = client.store(&vcon(1)).expect_err("a classical server");
    assert!(
        matches!(&error, Error::Untrusted(why) if why.contains("allow_classical_tls = false")),
        "it names the setting: {error}"
    );
    assert_eq!(
        agreed.load(Ordering::SeqCst),
        0,
        "no handshake was completed"
    );

    let file = server.path("strict.toml");
    let whole = std::fs::read_to_string(server.path("client.toml")).expect("the client file");
    std::fs::write(&file, format!("{whole}allow_classical_tls = false\n")).expect("written");
    for (switches, code, met) in [
        (&["--retry-for", "0"][..], 9, 0),
        (&["--retry-for", "0", "--allow-classical-tls"], 7, 1),
        (
            &[
                "--retry-for",
                "0",
                "--allow-classical-tls",
                "--no-classical-tls",
            ],
            9,
            0,
        ),
    ] {
        let before = agreed.load(Ordering::SeqCst);
        let ran = run(program()
            .arg("--client")
            .arg(&file)
            .args(["--url", &url])
            .args(switches)
            .arg("list"));
        assert_eq!(ran.code, code, "{switches:?}: {}", ran.report);
        assert_eq!(
            agreed.load(Ordering::SeqCst) - before,
            met,
            "{switches:?}: the handshakes completed"
        );
    }
}

#[test]
fn a_certificate_of_another_authority_ends_the_run_at_once() {
    let server = Server::start();
    std::fs::write(server.path("1.vcon"), vcon(1)).expect("written");
    // An authority that has the name of the server's, as one made again has,
    // and one of another name.
    let renewed = rcgen::CertificateParams::new(vec!["localhost".to_owned()]).expect("params");
    let mut stranger = renewed.clone();
    stranger
        .distinguished_name
        .push(rcgen::DnType::CommonName, "another authority");
    for (params, says) in [(renewed, "BadSignature"), (stranger, "UnknownIssuer")] {
        let key = rcgen::KeyPair::generate().expect("a key");
        let other = params.self_signed(&key).expect("made");
        private(&server.path("other.pem"), other.pem().as_bytes());
        let started = std::time::Instant::now();
        let ran = run(server
            .program()
            .arg("--ca")
            .arg(server.path("other.pem"))
            .arg("store")
            .arg(server.path("1.vcon")));
        assert_eq!(ran.code, 9, "no trusted connection: {}", ran.report);
        let message = ran.report["message"].as_str().expect("a message");
        assert!(
            message.contains(&format!("TLS: invalid peer certificate: {says}"))
                && message.contains("--ca FILE"),
            "it says why, and what to give: {message}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "a certificate does not get better, so nothing is repeated"
        );
    }
    assert_eq!(
        server.client().list(Default::default()).count(),
        0,
        "nothing was stored"
    );
}

#[test]
fn a_name_that_the_certificate_does_not_have_is_refused() {
    let server = Server::start();
    let url = server.url().replace("localhost", "127.0.0.1");
    let client = Client::new(&url, &server.key(), &server.options()).expect("a client");
    assert!(
        matches!(
            client.tenant(),
            Err(Error::Untrusted(why)) if why.contains("certificate not valid for name")
                && why.contains("a name that the certificate holds")
        ),
        "the certificate is for localhost"
    );
}

/// Plain HTTP is refused wherever it leads: any program of this machine can
/// take the port of a server that is down, and a container or a tunnel makes
/// it uncertain what "this machine" is.
fn plain() -> Vec<String> {
    let v4 = |a, b, c, d| Ipv4Addr::new(a, b, c, d);
    let here = v4(127, 0, 0, 1);
    let mut hosts = vec!["localhost".to_owned(), "vcon.example.com".to_owned()];
    // This machine, one digit from it, and a private network.
    hosts.extend(
        [here, v4(127, 0, 0, 2), v4(120, 0, 0, 1), v4(10, 0, 0, 1)].map(|at| at.to_string()),
    );
    hosts.extend([Ipv6Addr::LOCALHOST, here.to_ipv6_mapped()].map(|at| format!("[{at}]")));
    hosts
        .iter()
        .map(|host| format!("http://{host}:8443"))
        .collect()
}

#[test]
fn plain_http_is_refused_before_the_key_is_read() {
    let dir = tempfile::tempdir().expect("a directory");
    let missing = dir.path().join("no.token");
    let client_file = dir.path().join("client.toml");
    for url in &plain() {
        std::fs::write(
            &client_file,
            format!("url = {url:?}\nkey_file = {missing:?}\n"),
        )
        .expect("written");
        let by_option = run(program()
            .args(["--url", url, "--key-file"])
            .arg(&missing)
            .arg("list"));
        let by_file = run(program().arg("--client").arg(&client_file).arg("list"));
        for ran in [by_option, by_file] {
            assert_eq!(ran.code, 2, "a wrong setting: {}", ran.report);
            let message = ran.report["message"].as_str().expect("a message");
            let instead = url.replace("http://", "https://");
            assert!(
                message.contains(&instead) && message.contains("--ca"),
                "it says what to give, and the missing key was not looked for: {message}"
            );
        }
        let file = ClientFile::read(&client_file).expect("it reads as a client file");
        let error = Client::from_file(&file).expect_err("refused");
        assert!(
            matches!(&error, Error::Settings(why) if why.contains("https://")),
            "the library refuses it too, before the key: {error}"
        );
    }
}

/// A person may write the key into the address, as for a git remote.
#[test]
fn a_refused_address_repeats_nothing_but_the_host() {
    for (url, shown) in [
        ("http://sekret@localhost:8443", None),
        ("https://sekret:word@localhost:8443", None),
        (
            "https://localhost:8443/?key=sekret",
            Some("https://localhost:8443"),
        ),
        (
            "http://localhost:8443/sekret",
            Some("https://localhost:8443"),
        ),
        ("sekret and more", None),
    ] {
        let ran = run(program().args(["--url", url, "--key-file", "no.token", "list"]));
        assert_eq!(ran.code, 2, "a wrong setting: {url}");
        let report = ran.report.to_string();
        assert!(!report.contains("sekret"), "it is not repeated: {report}");
        assert!(
            shown.is_none_or(|shown| report.contains(shown)),
            "the address to give is: {report}"
        );
    }
}

#[test]
fn plain_http_is_refused_by_the_library() {
    let key = Key::new("a-key").expect("one word");
    for url in &plain() {
        assert!(
            matches!(
                Client::new(url, &key, &Options::default()),
                Err(Error::Settings(_))
            ),
            "{url} is refused"
        );
    }
}

#[test]
fn a_redirect_to_plain_http_is_not_followed() {
    let server = Server::start();
    let reached = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&reached);
    let plain = StubServer::start(move |_stream| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let to = format!("location: http://{}/vcons\r\n", plain.address());
    for status in [
        "302 Found",
        "307 Temporary Redirect",
        "308 Permanent Redirect",
    ] {
        let front = server.behind(vec![common::answer(status, &to, "")]);
        let client = Client::new(&front.url(), &server.key(), &server.options()).expect("a client");
        assert!(
            matches!(client.store(&vcon(1)), Err(Error::Protocol(_))),
            "{status} is an answer that is not one of a vcon-server"
        );
        assert_eq!(front.connections(), 1, "{status}: it asked once");
    }
    assert_eq!(
        reached.load(Ordering::SeqCst),
        0,
        "nothing connected to the plain address"
    );
}

/// The program says that the file of authorities cannot be read, and shows
/// nothing of it.
#[test]
fn an_unreadable_file_of_authorities_is_refused_without_its_content() {
    let dir = tempfile::tempdir().expect("a directory");
    let (ca, key) = (dir.path().join("ca.pem"), dir.path().join("key"));
    private(&key, b"made-up-token\n");
    for label in ["CERTIFICATE", "PRIVATE KEY"] {
        for (fault, text) in broken_pem::unreadable(label) {
            std::fs::write(&ca, text).expect("written");
            let output = program()
                .args(["--url", "https://localhost:1", "--ca"])
                .arg(&ca)
                .arg("--key-file")
                .arg(&key)
                .args(["store", "call.vcon.json"])
                .output()
                .expect("it runs");
            assert!(!output.status.success(), "{label}, {fault}: refused");
            let message = String::from_utf8_lossy(&output.stderr);
            assert!(
                message.contains("not PEM") || message.contains("no certificate"),
                "{label}, {fault}: {message}"
            );
            broken_pem::assert_no_content(&message, fault);
            broken_pem::assert_no_content(&String::from_utf8_lossy(&output.stdout), fault);
        }
    }
}
