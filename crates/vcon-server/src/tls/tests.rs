// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The key exchange every TLS connection agrees on: X25519MLKEM768 with a
//! peer that has it, a classical group with one that does not, and a
//! refusal for a peer with nothing in common or a malformed key share.

use std::sync::Arc;

use rustls::crypto::aws_lc_rs::kx_group;
use rustls::{HandshakeKind, NamedGroup, ProtocolVersion, ServerConfig};

use super::testing::{
    BOTH, HYBRID, Pki, SHORT_HYBRID, SHORT_X25519, TLS12_ONLY, UNKNOWN, handshake, peer_client,
    peer_client_with_one_share, peer_server,
};

/// The groups of [`super::provider`], in its order.
fn provider_groups() -> Vec<NamedGroup> {
    super::provider()
        .kx_groups
        .iter()
        .map(|g| g.name())
        .collect()
}

/// The API and operator listeners' configuration for `pki`.
fn listener(pki: &Pki) -> Arc<ServerConfig> {
    crate::api::tls_config(&pki.cert_file, &pki.key_file).expect("the listener's configuration")
}

// ---- The provider ----

#[test]
fn the_provider_lists_the_hybrid_group_first() {
    let groups = provider_groups();
    assert_eq!(
        groups.first(),
        Some(&HYBRID),
        "X25519MLKEM768 must lead the key-exchange list: {groups:?}"
    );
}

#[test]
fn the_provider_lists_the_classical_groups_after_it_in_order() {
    assert_eq!(
        provider_groups(),
        vec![
            HYBRID,
            NamedGroup::X25519,
            NamedGroup::secp256r1,
            NamedGroup::secp384r1
        ],
        "the key-exchange list, in order"
    );
}

#[test]
fn the_provider_offers_the_hybrid_group_for_tls13_only() {
    let provider = super::provider();
    let hybrid = provider.kx_groups.iter().find(|g| g.name() == HYBRID);
    assert!(
        hybrid.is_some_and(|g| g.usable_for_version(ProtocolVersion::TLSv1_3)
            && !g.usable_for_version(ProtocolVersion::TLSv1_2)),
        "X25519MLKEM768 is there, for TLS 1.3 only: {:?}",
        provider_groups()
    );
}

/// The provider is AWS-LC's in all but the group list: the same cipher
/// suites, so the change of list changes nothing else.
#[test]
fn the_provider_keeps_the_aws_lc_cipher_suites() {
    let ours: Vec<_> = super::provider()
        .cipher_suites
        .iter()
        .map(|s| s.suite())
        .collect();
    let aws: Vec<_> = rustls::crypto::aws_lc_rs::default_provider()
        .cipher_suites
        .iter()
        .map(|s| s.suite())
        .collect();
    assert_eq!(ours, aws, "the cipher suites");
}

/// The process default the reqwest clients take lists the hybrid group
/// first once installed.
#[test]
fn the_installed_default_prefers_the_hybrid_group() {
    assert!(
        super::install_default(super::Profile::Hybrid),
        "the process default must list X25519MLKEM768 first"
    );
    let first = rustls::crypto::CryptoProvider::get_default()
        .and_then(|p| p.kx_groups.first().map(|g| g.name()));
    assert_eq!(first, Some(HYBRID), "the process default's first group");
}

// ---- One provider, by gate ----

/// What builds a crypto provider, or a configuration on the process
/// default, other than through [`super::provider`].
const OTHER_PROVIDERS: &[&str] = &[
    "default_provider()",
    "CryptoProvider {",
    "ClientConfig::builder()",
    "ServerConfig::builder()",
];

/// Every `.rs` file under `dir`, skipping build output.
fn rust_files(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// The lines of `crates/` that name another provider, outside the `tls`
/// module (`src/tls.rs` and `src/tls/`), which is the one source, and the
/// cryptographic libraries' own files (`src/crypto/`), which it is made of,
/// and the profiles of `vcon-client`, which does not depend on this crate: a
/// test there holds them equal to these.
fn other_providers(crates: &std::path::Path) -> Vec<String> {
    let tls = crates.join("vcon-server/src/tls");
    let libraries = crates.join("vcon-server/src/crypto");
    let tls_rs = crates.join("vcon-server/src/tls.rs");
    let client = crates.join("vcon-client/src/tls.rs");
    let mut files = Vec::new();
    rust_files(crates, &mut files);
    let mut found = Vec::new();
    for file in files {
        if [&tls_rs, &client].contains(&&file)
            || file.starts_with(&tls)
            || file.starts_with(&libraries)
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for (n, line) in text.lines().enumerate() {
            if OTHER_PROVIDERS.iter().any(|p| line.contains(p)) {
                found.push(format!("{}:{}: {}", file.display(), n + 1, line.trim()));
            }
        }
    }
    found
}

/// Every TLS configuration in `crates/` takes [`super::provider`]: no other
/// file builds a provider or a configuration on the process default.
#[test]
fn no_file_outside_the_tls_module_builds_its_own_provider() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let found = other_providers(&crates);
    assert!(
        found.is_empty(),
        "use crate::tls::provider() instead:\n{}",
        found.join("\n")
    );
}

/// The gate sees a constructor it must refuse, and passes over the `tls`
/// module's own.
#[test]
fn the_provider_gate_finds_a_constructor_outside_the_tls_module() {
    let dir = tempfile::tempdir().expect("a directory");
    let crates = dir.path();
    let tls = crates.join("vcon-server/src/tls");
    std::fs::create_dir_all(&tls).expect("the tree");
    std::fs::write(
        crates.join("vcon-server/src/tls.rs"),
        "..aws_lc_rs::default_provider()\n",
    )
    .expect("tls.rs");
    std::fs::write(tls.join("testing.rs"), "CryptoProvider {\n").expect("testing.rs");
    std::fs::write(
        crates.join("vcon-server/src/api.rs"),
        "fn f() {}\nlet p = rustls::crypto::aws_lc_rs::default_provider();\n",
    )
    .expect("api.rs");
    let found = other_providers(crates);
    assert_eq!(found.len(), 1, "only api.rs is refused: {found:?}");
    assert!(
        found[0].contains("api.rs:2:"),
        "the refusal names the file and line: {found:?}"
    );
}

// ---- The API and operator listeners, in memory ----

/// One handshake of the listener with a peer client offering `groups`.
fn with_listener(
    groups: &[&'static dyn rustls::crypto::SupportedKxGroup],
    versions: &[&'static rustls::SupportedProtocolVersion],
) -> Result<super::testing::Agreed, String> {
    let pki = Pki::new();
    handshake(listener(&pki), peer_client(&pki, groups, versions))
}

/// Assert both ends of `agreed` chose `group`, by a handshake of `kind`
/// when one is named.
fn assert_agreed(
    agreed: &Result<super::testing::Agreed, String>,
    group: NamedGroup,
    kind: Option<HandshakeKind>,
) {
    let Ok(agreed) = agreed else {
        panic!("the handshake must succeed: {agreed:?}");
    };
    assert_eq!(agreed.server, Some(group), "the server's group: {agreed:?}");
    assert_eq!(agreed.client, Some(group), "the client's group: {agreed:?}");
    if let Some(kind) = kind {
        assert_eq!(agreed.kind, Some(kind), "the handshake's kind: {agreed:?}");
    }
}

#[test]
fn the_listener_agrees_on_the_hybrid_group_with_a_peer_that_prefers_it() {
    let agreed = with_listener(&[kx_group::X25519MLKEM768, kx_group::X25519], BOTH);
    assert_agreed(&agreed, HYBRID, Some(HandshakeKind::Full));
}

#[test]
fn the_listener_serves_a_client_that_offers_only_the_hybrid_group() {
    let agreed = with_listener(&[kx_group::X25519MLKEM768], BOTH);
    assert_agreed(&agreed, HYBRID, None);
}

#[test]
fn the_listeners_hybrid_handshake_is_tls13() {
    let agreed = with_listener(&[kx_group::X25519MLKEM768, kx_group::X25519], BOTH);
    assert_agreed(&agreed, HYBRID, None);
    assert_eq!(
        agreed.ok().and_then(|a| a.version),
        Some(ProtocolVersion::TLSv1_3),
        "the version"
    );
}

#[test]
fn the_listener_resumes_a_session_on_the_hybrid_group() {
    let pki = Pki::new();
    let server = listener(&pki);
    let client = peer_client(&pki, &[kx_group::X25519MLKEM768, kx_group::X25519], BOTH);
    let first = handshake(Arc::clone(&server), Arc::clone(&client));
    assert_agreed(&first, HYBRID, Some(HandshakeKind::Full));
    let again = handshake(server, client);
    assert_agreed(&again, HYBRID, Some(HandshakeKind::Resumed));
}

/// A client whose first ClientHello has no hybrid share: the listener asks
/// for one rather than take the share it was sent.
#[test]
fn a_retry_request_moves_the_client_to_the_hybrid_group() {
    let pki = Pki::new();
    let agreed = handshake(
        listener(&pki),
        peer_client_with_one_share(&pki, &[kx_group::X25519, kx_group::X25519MLKEM768], BOTH),
    );
    assert_agreed(
        &agreed,
        HYBRID,
        Some(HandshakeKind::FullWithHelloRetryRequest),
    );
}

#[test]
fn a_client_with_only_x25519_gets_x25519() {
    let agreed = with_listener(&[kx_group::X25519], BOTH);
    assert_agreed(&agreed, NamedGroup::X25519, Some(HandshakeKind::Full));
}

#[test]
fn a_client_with_only_secp256r1_gets_secp256r1() {
    let agreed = with_listener(&[kx_group::SECP256R1], BOTH);
    assert_agreed(&agreed, NamedGroup::secp256r1, None);
}

#[test]
fn a_client_with_only_secp384r1_gets_secp384r1() {
    let agreed = with_listener(&[kx_group::SECP384R1], BOTH);
    assert_agreed(&agreed, NamedGroup::secp384r1, None);
}

/// An OpenSSL before 3.5, or a ring-based rustls: no hybrid group. Since
/// rustls 0.23.49 the listener prefers secp384r1 to X25519 and secp256r1,
/// whatever the client's order, and asks for its share with a retry.
#[test]
fn a_client_with_the_classical_list_is_moved_to_secp384r1() {
    let agreed = with_listener(
        &[kx_group::X25519, kx_group::SECP256R1, kx_group::SECP384R1],
        BOTH,
    );
    assert_agreed(
        &agreed,
        NamedGroup::secp384r1,
        Some(HandshakeKind::FullWithHelloRetryRequest),
    );
}

/// A classical client without secp384r1: the listener ranks X25519 and
/// secp256r1 alike, so it takes the client's first, with no retry.
#[test]
fn a_classical_client_without_secp384r1_gets_its_first_group() {
    let agreed = with_listener(&[kx_group::X25519, kx_group::SECP256R1], BOTH);
    assert_agreed(&agreed, NamedGroup::X25519, Some(HandshakeKind::Full));
    let agreed = with_listener(&[kx_group::SECP256R1, kx_group::X25519], BOTH);
    assert_agreed(&agreed, NamedGroup::secp256r1, Some(HandshakeKind::Full));
}

/// The listener picks the hybrid group wherever the client lists it: a
/// client that lists it last (rustls without `prefer-post-quantum`) gets
/// it too.
#[test]
fn the_listener_picks_the_hybrid_group_a_client_lists_last() {
    let agreed = with_listener(
        &[
            kx_group::X25519,
            kx_group::SECP256R1,
            kx_group::SECP384R1,
            kx_group::X25519MLKEM768,
        ],
        BOTH,
    );
    assert_agreed(&agreed, HYBRID, None);
}

#[test]
fn a_client_that_ranks_secp384r1_first_gets_the_hybrid_group() {
    let agreed = with_listener(&[kx_group::SECP384R1, kx_group::X25519MLKEM768], BOTH);
    assert_agreed(&agreed, HYBRID, None);
}

#[test]
fn a_retry_request_moves_a_classical_client_to_x25519() {
    let agreed = with_listener(&[&UNKNOWN, kx_group::X25519], BOTH);
    assert_agreed(
        &agreed,
        NamedGroup::X25519,
        Some(HandshakeKind::FullWithHelloRetryRequest),
    );
}

#[test]
fn a_tls12_client_gets_a_classical_group() {
    let agreed = with_listener(&[kx_group::X25519MLKEM768, kx_group::X25519], TLS12_ONLY);
    assert_agreed(&agreed, NamedGroup::X25519, None);
    assert_eq!(
        agreed.ok().and_then(|a| a.version),
        Some(ProtocolVersion::TLSv1_2),
        "the version"
    );
}

#[test]
fn a_client_with_no_group_in_common_is_refused() {
    let refused = with_listener(&[&UNKNOWN], BOTH);
    assert!(
        refused.as_ref().is_err_and(|e| e.starts_with("server:")),
        "the listener must refuse: {refused:?}"
    );
}

#[test]
fn a_tls12_client_with_only_the_hybrid_group_is_refused() {
    let refused = with_listener(&[kx_group::X25519MLKEM768], TLS12_ONLY);
    assert!(refused.is_err(), "no handshake is possible: {refused:?}");
}

#[test]
fn a_short_hybrid_key_share_is_refused() {
    let refused = with_listener(&[&SHORT_HYBRID], BOTH);
    assert!(
        refused.as_ref().is_err_and(|e| e.starts_with("server:")),
        "the listener must refuse a 32-byte X25519MLKEM768 share: {refused:?}"
    );
}

#[test]
fn a_short_x25519_key_share_is_refused() {
    let refused = with_listener(&[&SHORT_X25519], BOTH);
    assert!(
        refused.as_ref().is_err_and(|e| e.starts_with("server:")),
        "the listener must refuse a 31-byte X25519 share: {refused:?}"
    );
}

// ---- The running server, over TCP ----

/// The API listener of a running server agrees on X25519MLKEM768, read
/// from the client's side of a real connection.
#[tokio::test]
async fn the_running_api_listener_agrees_on_the_hybrid_group() {
    let server = crate::api::tests::pipeline::server().await;
    let stream = server.tls_http1().await;
    let group = stream
        .get_ref()
        .1
        .negotiated_key_exchange_group()
        .map(|g| g.name());
    assert_eq!(group, Some(HYBRID), "the agreed key-exchange group");
}

/// The operator listener is the same configuration on another plane.
#[tokio::test]
async fn the_running_operator_listener_agrees_on_the_hybrid_group() {
    let server = crate::api::tests::pipeline::server_on(crate::access::Plane::Operator).await;
    let stream = server.tls_http1().await;
    let group = stream
        .get_ref()
        .1
        .negotiated_key_exchange_group()
        .map(|g| g.name());
    assert_eq!(group, Some(HYBRID), "the agreed key-exchange group");
}

/// A client with sipnab's provider settings (rustls on aws-lc-rs with
/// `prefer-post-quantum`: X25519MLKEM768, X25519, secp256r1, secp384r1, as
/// sipnab's `--vcon-forward` has them after 0.5.282) agrees on the hybrid
/// group with the running listener, and the listener counts it.
#[tokio::test]
async fn a_client_with_sipnabs_settings_agrees_on_the_hybrid_group_and_is_counted() {
    let server = crate::api::tests::pipeline::server().await;
    let before = super::agreed_counts().x25519mlkem768;
    let sipnab = super::testing::peer_provider(&[
        kx_group::X25519MLKEM768,
        kx_group::X25519,
        kx_group::SECP256R1,
        kx_group::SECP384R1,
    ]);
    let stream = server.tls_http1_on(sipnab).await;
    let group = stream
        .get_ref()
        .1
        .negotiated_key_exchange_group()
        .map(|g| g.name());
    assert_eq!(group, Some(HYBRID), "the agreed key-exchange group");
    // The listener counts after its side of the handshake; give it a turn.
    let mut counted = super::agreed_counts().x25519mlkem768;
    for _ in 0..100 {
        if counted > before {
            break;
        }
        tokio::task::yield_now().await;
        counted = super::agreed_counts().x25519mlkem768;
    }
    assert!(counted > before, "the hybrid count rose from {before}");
}

/// A client from before the hybrid group (an older sipnab built on ring)
/// agrees on secp384r1, the classical group the listener prefers, and the
/// listener counts it as secp384r1.
#[tokio::test]
async fn a_classical_client_is_counted_as_secp384r1() {
    let server = crate::api::tests::pipeline::server().await;
    let before = super::agreed_counts().secp384r1;
    let classical = super::testing::peer_provider(&[
        kx_group::X25519,
        kx_group::SECP256R1,
        kx_group::SECP384R1,
    ]);
    let stream = server.tls_http1_on(classical).await;
    let group = stream
        .get_ref()
        .1
        .negotiated_key_exchange_group()
        .map(|g| g.name());
    assert_eq!(
        group,
        Some(NamedGroup::secp384r1),
        "the agreed key-exchange group"
    );
    let mut counted = super::agreed_counts().secp384r1;
    for _ in 0..100 {
        if counted > before {
            break;
        }
        tokio::task::yield_now().await;
        counted = super::agreed_counts().secp384r1;
    }
    assert!(counted > before, "the secp384r1 count rose from {before}");
}

#[test]
fn each_group_is_counted_in_its_own_place() {
    let before = super::agreed_counts();
    super::count_agreed(Some(NamedGroup::secp384r1));
    super::count_agreed(None);
    let after = super::agreed_counts();
    assert!(
        after.secp384r1 > before.secp384r1,
        "secp384r1 counted: {before:?} -> {after:?}"
    );
    assert!(
        after.other > before.other,
        "no group counted as other: {before:?} -> {after:?}"
    );
}

// ---- The reqwest clients (MCP stdio proxy, TUI) ----

/// An HTTPS server on the loopback address with `pki`'s leaf and `groups`,
/// answering one request with 200: its address, and the group it agreed.
async fn recording_server(
    pki: &Pki,
    groups: &[&'static dyn rustls::crypto::SupportedKxGroup],
    versions: &[&'static rustls::SupportedProtocolVersion],
) -> (
    std::net::SocketAddr,
    tokio::task::JoinHandle<Option<NamedGroup>>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let config = peer_server(pki, groups, versions);
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let addr = tcp.local_addr().expect("the address");
    let task = tokio::spawn(async move {
        let (sock, _) = tcp.accept().await.ok()?;
        let mut tls = tokio_rustls::TlsAcceptor::from(config)
            .accept(sock)
            .await
            .ok()?;
        let group = tls
            .get_ref()
            .1
            .negotiated_key_exchange_group()
            .map(|g| g.name());
        let mut buf = vec![0; 4096];
        let _ = tls.read(&mut buf).await;
        let _ = tls
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .await;
        let _ = tls.shutdown().await;
        group
    });
    (addr, task)
}

/// The client of `mcp`, `tui` and `fleet inventory` follows no redirect to
/// plain HTTP: after 307 and 308 a client sends the request's body again.
#[tokio::test]
async fn the_reqwest_client_follows_no_redirect_to_plain_http() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for status in [
        "302 Found",
        "307 Temporary Redirect",
        "308 Permanent Redirect",
    ] {
        let pki = Pki::new();
        let config = peer_server(&pki, &[kx_group::X25519], BOTH);
        let plain = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let to = plain.local_addr().expect("the address");
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let addr = tcp.local_addr().expect("the address");
        let server = tokio::spawn(async move {
            let (sock, _) = tcp.accept().await.expect("a connection");
            let mut tls = tokio_rustls::TlsAcceptor::from(config)
                .accept(sock)
                .await
                .expect("a handshake");
            let _ = tls.read(&mut [0; 4096]).await;
            let head = format!(
                "HTTP/1.1 {status}\r\nlocation: http://{to}/\r\ncontent-length: 0\r\n\
                 connection: close\r\n\r\n"
            );
            let _ = tls.write_all(head.as_bytes()).await;
            let _ = tls.shutdown().await;
        });
        let refused = get(&pki, addr).await.expect_err("not followed");
        server.await.expect("the server task");
        assert!(
            refused.contains("BadScheme"),
            "{status}: refused for its scheme: {refused}"
        );
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(50), plain.accept())
                .await
                .is_err(),
            "{status}: nothing reached the plain address"
        );
    }
}

/// `GET /` from the MCP stdio proxy's client, trusting only `pki`'s CA.
async fn get(pki: &Pki, addr: std::net::SocketAddr) -> Result<u16, String> {
    let client = crate::mcp::stdio::https_client(Some(&pki.ca_file), super::Profile::Hybrid)
        .map_err(|e| e.to_string())?;
    client
        .get(format!("https://localhost:{}/", addr.port()))
        .send()
        .await
        .map(|r| r.status().as_u16())
        .map_err(|e| format!("{e:?}"))
}

#[tokio::test]
async fn the_reqwest_client_agrees_on_the_hybrid_group() {
    let pki = Pki::new();
    let (addr, task) = recording_server(
        &pki,
        &[
            kx_group::X25519,
            kx_group::SECP256R1,
            kx_group::X25519MLKEM768,
        ],
        BOTH,
    )
    .await;
    assert_eq!(get(&pki, addr).await, Ok(200), "the request is answered");
    assert_eq!(
        task.await.expect("the server task"),
        Some(HYBRID),
        "the server agreed the client's first choice"
    );
}

/// A classical server with X25519 and secp256r1, with no retry: the first
/// ClientHello also carries an X25519 share. The stand-in is rustls, which
/// would ask for secp384r1 if it had it.
#[tokio::test]
async fn the_reqwest_client_meets_a_classical_server_on_x25519() {
    let pki = Pki::new();
    let (addr, task) = recording_server(&pki, &[kx_group::X25519, kx_group::SECP256R1], BOTH).await;
    assert_eq!(get(&pki, addr).await, Ok(200), "the request is answered");
    assert_eq!(
        task.await.expect("the server task"),
        Some(NamedGroup::X25519),
        "the agreed group"
    );
}

#[tokio::test]
async fn the_reqwest_client_meets_a_tls12_server_on_a_classical_group() {
    let pki = Pki::new();
    let (addr, task) = recording_server(
        &pki,
        &[kx_group::X25519MLKEM768, kx_group::X25519],
        TLS12_ONLY,
    )
    .await;
    assert_eq!(get(&pki, addr).await, Ok(200), "the request is answered");
    assert_eq!(
        task.await.expect("the server task"),
        Some(NamedGroup::X25519),
        "the agreed group"
    );
}

#[tokio::test]
async fn the_reqwest_client_refuses_a_short_hybrid_share() {
    let pki = Pki::new();
    let (addr, _task) = recording_server(&pki, &[&SHORT_HYBRID], BOTH).await;
    let refused = get(&pki, addr).await;
    assert!(refused.is_err(), "the client must refuse: {refused:?}");
}

#[tokio::test]
async fn the_reqwest_client_refuses_an_untrusted_certificate() {
    let pki = Pki::new();
    let other = Pki::new();
    let (addr, _task) = recording_server(&other, &[kx_group::X25519MLKEM768], BOTH).await;
    let refused = get(&pki, addr).await;
    assert!(
        refused
            .as_ref()
            .is_err_and(|e| e.contains("InvalidCertificate")),
        "the client must refuse the certificate: {refused:?}"
    );
}
