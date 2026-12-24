// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! `tls.profile = "approved"`: what it offers, that a real handshake
//! refuses plain X25519 and ChaCha20-Poly1305, and how the peers that still
//! use one of the two under `hybrid` are named before the default changes.

use std::sync::Arc;

use rustls::crypto::aws_lc_rs::{self, cipher_suite, kx_group};
use rustls::crypto::{CryptoProvider, SupportedKxGroup};
use rustls::{
    CipherSuite, ClientConfig, NamedGroup, ServerConfig, SupportedCipherSuite,
    SupportedProtocolVersion,
};

use super::cnsa2_tests::logged;
use super::testing::{
    Agreed, BOTH, HYBRID, Pki, Refused, TLS12_ONLY, handshake_or_refused, peer_server,
};
use super::unapproved::{Direction, Seen, watch_in};
use super::{NEEDS_APPROVED, NEEDS_APPROVED_GROUP, NEEDS_APPROVED_SUITE, Profile};

/// Every group and suite AWS-LC has for TLS in rustls.
const EVERY_GROUP: &[&dyn SupportedKxGroup] = &[
    kx_group::X25519,
    kx_group::X25519MLKEM768,
    kx_group::SECP256R1,
    kx_group::SECP384R1,
];
const CHACHA: &[SupportedCipherSuite] = &[
    cipher_suite::TLS13_CHACHA20_POLY1305_SHA256,
    cipher_suite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
];

/// A client trusting `pki`, offering `groups` and `suites`.
fn client(
    pki: &Pki,
    groups: &[&'static dyn SupportedKxGroup],
    suites: &[SupportedCipherSuite],
    versions: &[&'static SupportedProtocolVersion],
) -> Arc<ClientConfig> {
    let provider = CryptoProvider {
        cipher_suites: suites.to_vec(),
        kx_groups: groups.to_vec(),
        ..aws_lc_rs::default_provider()
    };
    Arc::new(
        ClientConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(versions)
            .expect("versions")
            .with_root_certificates(pki.roots())
            .with_no_client_auth(),
    )
}

/// The listeners' configuration under `profile`.
fn listener(pki: &Pki, profile: Profile) -> Arc<ServerConfig> {
    Arc::new(
        profile
            .server_config(pki.chain(), vec![pki.key()])
            .expect("the listener's configuration")
            .config,
    )
}

fn requirement(refused: Result<Agreed, Refused>) -> Option<&'static str> {
    let refused = refused.expect_err("the handshake must be refused");
    Profile::Approved.requirement(refused.error.as_ref().expect("a TLS error"))
}

// ---- What the profile offers ----

/// Every algorithm of the profile, so that a new one is a decision: each
/// is in a NIST standard (SP 800-38D, FIPS 203, SP 800-56A).
#[test]
fn the_profile_offers_approved_algorithms_alone() {
    let provider = Profile::Approved.provider();
    let groups: Vec<NamedGroup> = provider.kx_groups.iter().map(|g| g.name()).collect();
    assert_eq!(
        groups,
        [HYBRID, NamedGroup::secp256r1, NamedGroup::secp384r1],
        "the key-exchange groups, in order"
    );
    let suites: Vec<CipherSuite> = provider.cipher_suites.iter().map(|s| s.suite()).collect();
    assert_eq!(
        suites,
        [
            CipherSuite::TLS13_AES_256_GCM_SHA384,
            CipherSuite::TLS13_AES_128_GCM_SHA256,
            CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
            CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
            CipherSuite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
            CipherSuite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
        ],
        "the cipher suites, in order"
    );
}

/// `approved` is `hybrid` without the two, and nothing else: a peer that
/// has any other algorithm of `hybrid` keeps its connection.
#[test]
fn the_profile_is_hybrid_without_the_two_algorithms() {
    let (hybrid, approved) = (Profile::Hybrid.provider(), Profile::Approved.provider());
    let gone: Vec<NamedGroup> = hybrid
        .kx_groups
        .iter()
        .map(|g| g.name())
        .filter(|g| !approved.kx_groups.iter().any(|a| a.name() == *g))
        .collect();
    assert_eq!(gone, [NamedGroup::X25519], "the groups that go");
    let gone: Vec<CipherSuite> = hybrid
        .cipher_suites
        .iter()
        .map(|s| s.suite())
        .filter(|s| !approved.cipher_suites.iter().any(|a| a.suite() == *s))
        .collect();
    assert_eq!(
        gone,
        [
            CipherSuite::TLS13_CHACHA20_POLY1305_SHA256,
            CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
            CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
        ],
        "the cipher suites that go"
    );
    assert_eq!(
        Profile::parse("approved"),
        Ok(Profile::Approved),
        "its name in the configuration"
    );
}

// ---- Real handshakes ----

#[test]
fn the_listener_refuses_a_client_with_x25519_alone() {
    let pki = Pki::new();
    for versions in [BOTH, TLS12_ONLY] {
        let refused = handshake_or_refused(
            listener(&pki, Profile::Approved),
            client(
                &pki,
                &[kx_group::X25519],
                aws_lc_rs::DEFAULT_CIPHER_SUITES,
                versions,
            ),
        );
        assert_eq!(
            requirement(refused),
            Some(NEEDS_APPROVED_GROUP),
            "the group is what it lacks"
        );
    }
}

#[test]
fn the_listener_refuses_a_client_with_chacha20_alone() {
    let pki = Pki::new();
    for versions in [BOTH, TLS12_ONLY] {
        let refused = handshake_or_refused(
            listener(&pki, Profile::Approved),
            client(&pki, EVERY_GROUP, CHACHA, versions),
        );
        assert_eq!(
            requirement(refused),
            Some(NEEDS_APPROVED_SUITE),
            "the suite is what it lacks"
        );
    }
}

/// A client that prefers the two but has others changes over by itself.
#[test]
fn a_client_that_has_more_changes_over_by_itself() {
    let pki = Pki::new();
    let mut suites = CHACHA.to_vec();
    suites.push(cipher_suite::TLS13_AES_128_GCM_SHA256);
    let peer = client(
        &pki,
        &[kx_group::X25519, kx_group::SECP256R1],
        &suites,
        BOTH,
    );
    let agreed = |profile| {
        let agreed =
            handshake_or_refused(listener(&pki, profile), Arc::clone(&peer)).expect("a handshake");
        (agreed.server, agreed.suite)
    };
    assert_eq!(
        agreed(Profile::Hybrid),
        (
            Some(NamedGroup::X25519),
            Some(CipherSuite::TLS13_CHACHA20_POLY1305_SHA256)
        ),
        "the client's own choice under hybrid"
    );
    assert_eq!(
        agreed(Profile::Approved),
        (
            Some(NamedGroup::secp256r1),
            Some(CipherSuite::TLS13_AES_128_GCM_SHA256)
        ),
        "an approved one under approved"
    );
}

/// The X25519 half of the hybrid group is not offered alone: the client
/// sends no X25519 share beside it.
#[test]
fn a_client_of_the_profile_meets_no_server_with_x25519_alone() {
    let pki = Pki::new();
    let client = Profile::Approved
        .client_builder()
        .expect("the profile")
        .with_root_certificates(pki.roots())
        .with_no_client_auth();
    let refused = handshake_or_refused(
        peer_server(&pki, &[kx_group::X25519], BOTH),
        Arc::new(client),
    );
    assert!(refused.is_err(), "nothing in common: {refused:?}");
}

/// What a peer's `handshake_failure` alert is explained with.
#[test]
fn a_refusal_by_the_peer_names_both_requirements() {
    let alert = rustls::Error::AlertReceived(rustls::AlertDescription::HandshakeFailure);
    assert_eq!(
        Profile::Approved.requirement(&alert),
        Some(NEEDS_APPROVED),
        "both requirements"
    );
    let other = rustls::Error::AlertReceived(rustls::AlertDescription::UnknownCA);
    assert_eq!(
        Profile::Approved.requirement(&other),
        None,
        "another alert has another cause"
    );
}

// ---- The peers named before the default changes ----

fn note(seen: &Seen, peer: &str, at: u64) {
    seen.note(Direction::Inbound, peer, "X25519", at);
}

fn samples(seen: &Seen) -> Vec<String> {
    seen.text()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.replace("vcon_tls_unapproved_last_use_timestamp_seconds", ""))
        .collect()
}

/// One line for a peer and algorithm, however often it comes back; the
/// gauge has the last time, and no peer.
#[test]
fn a_peer_is_logged_once_and_its_last_use_is_kept() {
    let seen = Seen::default();
    let log = logged(|| {
        note(&seen, "192.0.2.7", 10);
        note(&seen, "192.0.2.7", 20);
        note(&seen, "192.0.2.8", 25);
        seen.note(
            Direction::Outbound,
            "db.example.com",
            "ChaCha20-Poly1305",
            30,
        );
    });
    assert_eq!(log.matches("WARN").count(), 3, "one line each: {log}");
    assert!(
        log.contains("192.0.2.7") && log.contains("X25519") && log.contains("approved"),
        "the line names the peer, the algorithm and the setting: {log}"
    );
    assert_eq!(
        samples(&seen),
        [
            "{direction=\"inbound\",algorithm=\"X25519\"} 25",
            "{direction=\"outbound\",algorithm=\"ChaCha20-Poly1305\"} 30",
        ],
        "the gauge"
    );
}

/// Strangers cannot fill the log or the memory: past 100, one line stands
/// for all, and a peer named before gets no second one.
#[test]
fn peers_past_the_bound_are_one() {
    let seen = Seen::default();
    let log = logged(|| {
        for n in 0..300 {
            note(&seen, &format!("2001:db8::{n:x}"), n);
        }
        note(&seen, "2001:db8::0", 999);
    });
    assert_eq!(
        log.matches("WARN").count(),
        101,
        "100 named and the others: {log}"
    );
    assert_eq!(log.matches("peer=other").count(), 1, "the others: {log}");
    assert_eq!(
        samples(&seen),
        ["{direction=\"inbound\",algorithm=\"X25519\"} 999"],
        "one gauge"
    );
}

/// A server this one connects to is named when it takes either of the two,
/// and not when it takes neither.
#[test]
fn a_server_that_picks_either_is_named() {
    let pki = Pki::new();
    let with = |groups: &[&'static dyn SupportedKxGroup], suites: &[SupportedCipherSuite]| {
        let seen = Arc::new(Seen::default());
        let mut client = Profile::Hybrid
            .client_builder()
            .expect("the profile")
            .with_root_certificates(pki.roots())
            .with_no_client_auth();
        watch_in(Arc::clone(&seen), &mut client);
        let provider = CryptoProvider {
            cipher_suites: suites.to_vec(),
            kx_groups: groups.to_vec(),
            ..aws_lc_rs::default_provider()
        };
        let server = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(BOTH)
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(pki.chain(), pki.key())
            .expect("the server's certificate");
        let log = logged(|| {
            let agreed = handshake_or_refused(Arc::new(server), Arc::new(client));
            assert!(agreed.is_ok(), "a handshake: {agreed:?}");
        });
        assert_eq!(
            log.matches("WARN").count(),
            samples(&seen).len(),
            "a line for each gauge: {log}"
        );
        log
    };
    let aes = &[cipher_suite::TLS13_AES_256_GCM_SHA384];
    let named = with(&[kx_group::X25519], aes);
    assert!(
        named.contains("peer=localhost direction=\"outbound\" algorithm=\"X25519\""),
        "the group: {named}"
    );
    let named = with(&[kx_group::X25519MLKEM768], CHACHA);
    assert!(
        named.contains("peer=localhost direction=\"outbound\" algorithm=\"ChaCha20-Poly1305\"")
            && !named.contains("algorithm=\"X25519\""),
        "the cipher, and not the hybrid group's half: {named}"
    );
    let named = with(&[kx_group::X25519MLKEM768], aes);
    assert!(named.is_empty(), "neither: {named}");
}

/// The running listener notes a client, and the metrics that `GET /metrics`
/// serves say so without its address.
#[tokio::test]
async fn the_running_listener_notes_a_client() {
    let server = crate::api::tests::pipeline::server().await;
    let provider = CryptoProvider {
        cipher_suites: CHACHA.to_vec(),
        kx_groups: vec![kx_group::X25519],
        ..aws_lc_rs::default_provider()
    };
    let _stream = server.tls_http1_on(Arc::new(provider)).await;
    let wanted = ["X25519", "ChaCha20-Poly1305"]
        .map(|algorithm| format!("{{direction=\"inbound\",algorithm=\"{algorithm}\"}}"));
    let mut text = String::new();
    // The listener notes it after its side of the handshake.
    for _ in 0..100 {
        text = server.tenants.metrics_text().expect("the metrics");
        if wanted.iter().all(|w| text.contains(w)) {
            assert!(!text.contains("127.0.0.1"), "no address: {text}");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the client is not noted: {text}");
}
