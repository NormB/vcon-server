// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! `[tls] allow_classical_tls = false`: what is offered, that real handshakes
//! refuse every peer without a post-quantum key exchange on both sides, and
//! what the refusal says; and a listener with a certificate of each kind.
//! The peers are rustls endpoints on AWS-LC, whichever library the build is
//! on, so its own SecP256r1MLKEM768 is held to theirs.

use std::sync::Arc;

use rustls::crypto::SupportedKxGroup;
use rustls::crypto::aws_lc_rs::{self, kx_group};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{
    ClientConfig, NamedGroup, ProtocolVersion, RootCertStore, ServerConfig, SignatureScheme,
    SupportedProtocolVersion,
};

use super::testing::{
    BOTH, ECDSA_P256, HYBRID, ML_DSA_65, Pki, TLS12_ONLY, handshake_or_refused, peer_client,
    peer_server,
};
use super::{NEEDS_ML_KEM, NEEDS_ML_KEM_THERE, Profile, Refusal, verifying_only};

const P256_HYBRID: NamedGroup = NamedGroup::secp256r1MLKEM768;
const STRICT: [Profile; 2] = [Profile::HybridMlKem, Profile::ApprovedMlKem];
const CLASSICAL: &[&dyn SupportedKxGroup] =
    &[kx_group::X25519, kx_group::SECP256R1, kx_group::SECP384R1];

fn listener(pki: &Pki, profile: Profile) -> Arc<ServerConfig> {
    Arc::new(
        profile
            .server_config(pki.chain(), vec![pki.key()])
            .expect("the listener's configuration")
            .config,
    )
}

fn client(pki: &Pki, profile: Profile) -> Arc<ClientConfig> {
    Arc::new(
        profile
            .client_builder()
            .expect("the profile")
            .with_root_certificates(pki.roots())
            .with_no_client_auth(),
    )
}

#[test]
fn the_setting_leaves_the_profile_its_name_and_two_groups_that_need_ml_kem() {
    for (name, wide, strict) in [
        ("hybrid", Profile::Hybrid, Profile::HybridMlKem),
        ("approved", Profile::Approved, Profile::ApprovedMlKem),
        ("cnsa2", Profile::Cnsa2, Profile::Cnsa2),
    ] {
        for allow in [None, Some(true)] {
            assert_eq!(Profile::chosen(Some(name), allow), Ok(wide), "{name}");
        }
        assert_eq!(
            Profile::chosen(Some(name), Some(false)),
            Ok(strict),
            "{name}, classical refused"
        );
        assert_eq!(strict.name(), name, "the profile keeps its name");
        assert_eq!(wide.allows_classical(), name != "cnsa2", "{name}");
        assert!(!strict.allows_classical(), "{name}, classical refused");
    }
    assert_eq!(
        Profile::chosen(None, Some(false)),
        Ok(Profile::HybridMlKem),
        "without a profile it is hybrid's"
    );
    for profile in STRICT {
        let provider = profile.provider();
        let groups: Vec<_> = provider.kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups, [HYBRID, P256_HYBRID], "{profile:?}: the groups");
        assert!(
            provider.cipher_suites.iter().all(|s| s.tls13().is_some()),
            "{profile:?}: suites of TLS 1.3 alone"
        );
        assert_eq!(Profile::of(&provider), Some(profile), "it is told apart");
        assert_eq!(
            profile.versions(),
            [&rustls::version::TLS13],
            "{profile:?}: TLS 1.3 alone"
        );
    }
    let chacha = |profile: Profile| {
        let suites = profile.provider().cipher_suites.clone();
        suites
            .iter()
            .any(|s| s.suite() == rustls::CipherSuite::TLS13_CHACHA20_POLY1305_SHA256)
    };
    assert!(
        chacha(Profile::HybridMlKem) && !chacha(Profile::ApprovedMlKem),
        "the cipher suites stay the profile's"
    );
}

/// Each of the two groups agrees with AWS-LC's on the other end, both ways.
#[test]
fn both_groups_agree_with_a_peer_on_aws_lc() {
    let pki = Pki::new();
    for profile in STRICT {
        for (group, name) in [
            (kx_group::X25519MLKEM768, HYBRID),
            (kx_group::SECP256R1MLKEM768, P256_HYBRID),
        ] {
            let inbound =
                handshake_or_refused(listener(&pki, profile), peer_client(&pki, &[group], BOTH))
                    .expect("a client with the group");
            let outbound =
                handshake_or_refused(peer_server(&pki, &[group], BOTH), client(&pki, profile))
                    .expect("a server with the group");
            for (agreed, side) in [(inbound, "inbound"), (outbound, "outbound")] {
                assert_eq!(
                    (agreed.server, agreed.client, agreed.version),
                    (Some(name), Some(name), Some(ProtocolVersion::TLSv1_3)),
                    "{profile:?} {side}"
                );
            }
        }
        let own = handshake_or_refused(listener(&pki, profile), client(&pki, profile))
            .expect("both ends of this build");
        assert_eq!(own.client, Some(HYBRID), "{profile:?}: its first choice");
    }
}

#[test]
fn a_classical_peer_is_refused_on_both_sides_and_the_refusal_names_the_setting() {
    let pki = Pki::new();
    let versions: [&[&SupportedProtocolVersion]; 2] = [BOTH, TLS12_ONLY];
    for (profile, versions) in STRICT.into_iter().flat_map(|p| versions.map(|v| (p, v))) {
        let refused = handshake_or_refused(
            listener(&pki, profile),
            peer_client(&pki, CLASSICAL, versions),
        )
        .expect_err("a classical client");
        assert_eq!(refused.who, "server", "{profile:?}: the listener refuses");
        let error = refused.error.expect("a TLS error");
        assert_eq!(profile.requirement(&error), Some(NEEDS_ML_KEM), "{error}");
        assert!(
            profile
                .explain(&error)
                .contains("allow_classical_tls = false"),
            "{error}"
        );

        let refused = handshake_or_refused(
            peer_server(&pki, CLASSICAL, versions),
            client(&pki, profile),
        )
        .expect_err("a classical server");
        let error = refused.error.expect("a TLS error");
        assert!(
            profile
                .requirement(&error)
                .is_some_and(|needs| { needs == NEEDS_ML_KEM || needs == NEEDS_ML_KEM_THERE })
                || refused.who == "server",
            "{profile:?}: {error}"
        );
    }
    // With the setting left out the same peers get in.
    for profile in [Profile::Hybrid, Profile::Approved] {
        assert!(
            handshake_or_refused(
                listener(&pki, profile),
                peer_client(&pki, CLASSICAL, TLS12_ONLY)
            )
            .is_ok(),
            "{profile:?} takes a classical client"
        );
    }
}

/// The alert a server without the groups answers is explained too, and an
/// alert with another cause is not.
#[test]
fn a_peers_alert_is_explained() {
    use rustls::{AlertDescription as Alert, Error};
    for profile in STRICT {
        for alert in [Alert::HandshakeFailure, Alert::ProtocolVersion] {
            assert_eq!(
                profile.requirement(&Error::AlertReceived(alert)),
                Some(NEEDS_ML_KEM_THERE),
                "{profile:?}: {alert:?}"
            );
        }
        assert_eq!(
            profile.requirement(&Error::AlertReceived(Alert::UnknownCA)),
            None,
            "{profile:?}: a certificate's"
        );
    }
}

/// A share of SecP256r1MLKEM768 that is cut or no key of either half ends in
/// a refusal, and gives no secret.
#[test]
fn a_damaged_share_is_refused() {
    let ours = super::kx_group::SECP256R1MLKEM768;
    let started = kx_group::SECP256R1MLKEM768.start().expect("a share");
    let good = started.pub_key().to_vec();
    assert_eq!(good.len(), 65 + 1184, "RFC 10024's length");
    let answer = ours.start_and_complete(&good).expect("a server's part");
    assert_eq!(answer.pub_key.len(), 65 + 1088, "RFC 10024's length");
    assert_eq!(
        started
            .complete(&answer.pub_key)
            .expect("done")
            .secret_bytes(),
        answer.secret.secret_bytes(),
        "one secret on both ends"
    );
    let mut off_curve = good.clone();
    off_curve[64] ^= 1;
    let mut no_kem = good.clone();
    no_kem[65..68].fill(0xff);
    for (what, bad) in [
        ("cut", &good[..good.len() - 1]),
        ("empty", &[]),
        ("a point off the curve", &off_curve),
        ("an ML-KEM key out of range", &no_kem),
    ] {
        assert!(ours.start_and_complete(bad).is_err(), "a client's, {what}");
    }
    let mut off_curve = answer.pub_key.clone();
    off_curve[64] ^= 1;
    for (what, bad) in [
        ("cut", &answer.pub_key[1..]),
        ("empty", &[]),
        ("a point off the curve", &off_curve),
    ] {
        let started = ours.start().expect("a share");
        assert!(started.complete(bad).is_err(), "a server's, {what}");
    }
}

/// The one setting in each file that names a profile: the server's, the
/// client's and the hosts file.
#[test]
fn every_file_takes_the_setting_and_refuses_another_value() {
    let server = |more: &str| {
        crate::config::parse(&format!(
            "listen = \"127.0.0.1:1\"\ndata_dir = \"/d\"\nmaster_key = \"/k\"\n\
             [tls]\ncert = \"/c\"\nkey = \"/k\"\n{more}"
        ))
        .map(|config| config.tls_profile)
        .map_err(|e| e.0)
    };
    let client = |more: &str| {
        let file = format!("url = \"https://a/mcp\"\nkey_file = \"k\"\n{more}");
        crate::mcp::stdio::parse_client(&file)
            .map(|config| config.tls_profile)
            .map_err(|e| e.0)
    };
    assert_eq!(server(""), Ok(Profile::Hybrid), "allowed unless set");
    assert_eq!(client(""), Ok(Profile::Hybrid), "allowed unless set");
    for (value, profile) in [("true", Profile::Hybrid), ("false", Profile::HybridMlKem)] {
        let line = format!("allow_classical_tls = {value}\n");
        assert_eq!(server(&line), Ok(profile), "the server's {line}");
        assert_eq!(client(&line), Ok(profile), "the client's {line}");
    }
    let both = "profile = \"approved\"\nallow_classical_tls = false\n";
    assert_eq!(server(both), Ok(Profile::ApprovedMlKem), "both settings");
    assert!(
        server("allow_classical_tls = \"no\"\n").is_err(),
        "a text is not a boolean"
    );
    #[cfg(feature = "fleet")]
    {
        let hosts = |more: &str| {
            crate::fleet::parse_hosts(&format!(
                "{more}[[server]]\nname = \"a\"\nurl = \"https://a\"\nkey_file = \"k\"\n"
            ))
            .expect("parses")
            .tls_profile
        };
        assert_eq!(hosts(""), Profile::Hybrid, "allowed unless set");
        assert_eq!(
            hosts("allow_classical_tls = false\n"),
            Profile::HybridMlKem,
            "every server of the file"
        );
    }
}

// ---- A certificate of each kind ----

/// The certificates and keys of `pkis`, one after the other.
fn together(pkis: &[&Pki]) -> (Vec<CertificateDer<'static>>, Vec<PrivateKeyDer<'static>>) {
    (
        pkis.iter().flat_map(|pki| pki.chain()).collect(),
        pkis.iter().map(|pki| pki.key()).collect(),
    )
}

/// A client that trusts both authorities and checks `scheme` alone, or all.
fn checking(
    pkis: &[&Pki],
    scheme: Option<SignatureScheme>,
    versions: &[&'static SupportedProtocolVersion],
) -> Arc<ClientConfig> {
    let mut roots = RootCertStore::empty();
    for pki in pkis {
        roots.extend(pki.roots().roots);
    }
    let mut provider = aws_lc_rs::default_provider();
    if let Some(scheme) = scheme {
        provider.signature_verification_algorithms = verifying_only(scheme);
    }
    if !versions.contains(&&rustls::version::TLS13) {
        // As a library without TLS 1.3 does.
        provider.cipher_suites.retain(|s| s.tls13().is_none());
    }
    Arc::new(
        ClientConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(versions)
            .expect("versions")
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

#[test]
fn each_client_gets_the_certificate_it_checks() {
    // The classical chain has an intermediate, which has to stay with it.
    let classical = Pki::of(&[ECDSA_P256, ECDSA_P256, ECDSA_P256]);
    let ml_dsa = Pki::of(&[ML_DSA_65, ML_DSA_65]);
    for order in [[&classical, &ml_dsa], [&ml_dsa, &classical]] {
        for profile in [Profile::Hybrid, Profile::ApprovedMlKem] {
            let (chain, keys) = together(&order);
            let served = profile.server_config(chain, keys).expect("two pairs");
            assert_eq!(
                served.certificates,
                [&classical, &ml_dsa].map(|pki| pki.chain().swap_remove(0)),
                "each key's own certificate and no intermediate"
            );
            let server = Arc::new(served.config);
            for (trusted, scheme, what) in [
                (&ml_dsa, Some(SignatureScheme::ML_DSA_65), "ML-DSA alone"),
                (&ml_dsa, None, "every scheme: the post-quantum one"),
                (
                    &classical,
                    Some(SignatureScheme::ECDSA_NISTP256_SHA256),
                    "ECDSA alone",
                ),
            ] {
                let client = checking(&[trusted], scheme, BOTH);
                let agreed = handshake_or_refused(Arc::clone(&server), client);
                assert!(agreed.is_ok(), "{profile:?}, {what}: {agreed:?}");
            }
        }
        let (chain, keys) = together(&order);
        let server = Profile::Hybrid.server_config(chain, keys);
        let old = checking(&[&classical], None, TLS12_ONLY);
        assert!(
            handshake_or_refused(Arc::new(server.expect("two pairs").config), old).is_ok(),
            "TLS 1.2 has no ML-DSA: the classical one"
        );
    }
}

#[test]
fn keys_that_are_not_a_pair_of_each_kind_are_refused() {
    let (one, two) = (Pki::new(), Pki::new());
    let ml_dsa = Pki::of(&[ML_DSA_65, ML_DSA_65]);
    let refused = |chain: Vec<_>, keys: Vec<_>| match Profile::Hybrid.server_config(chain, keys) {
        Err(Refusal::Pairs(why)) => why,
        other => panic!("not refused as pairs: {other:?}"),
    };
    let (chain, keys) = together(&[&one, &two]);
    assert!(
        refused(chain, keys).contains("both private keys are classical"),
        "two classical"
    );
    let (chain, keys) = together(&[&one, &ml_dsa, &two]);
    assert!(
        refused(chain, keys).contains("there are 3 private keys"),
        "three"
    );
    let (_, keys) = together(&[&one, &ml_dsa]);
    assert!(
        refused(one.chain(), keys).contains("is no certificate's"),
        "a key alone"
    );
    let (_, keys) = together(&[&one, &ml_dsa]);
    let (chain, _) = together(&[&two, &one, &ml_dsa]);
    assert!(
        refused(chain, keys).contains("do not begin with"),
        "no leaf first"
    );
    assert!(
        refused(one.chain(), Vec::new()).contains("no private key"),
        "no key"
    );
    // Under cnsa2 a classical certificate beside another is refused for what
    // it is.
    let (chain, keys) = together(&[&ml_dsa, &one]);
    assert!(
        matches!(
            Profile::Cnsa2.server_config(chain, keys),
            Err(Refusal::Profile(_))
        ),
        "the profile's own refusal"
    );
}
