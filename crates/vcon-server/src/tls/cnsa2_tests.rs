// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The `cnsa2` TLS profile (draft-becker-cnsa2-tls-profile-06): TLS 1.3,
//! TLS_AES_256_GCM_SHA384, ML-KEM-1024 and ML-DSA-87 only, with no
//! fallback, and a refusal that names the requirement a peer or an identity
//! failed; and the `hybrid` profile, which stays as it was.
//!
//! Each test's name says which of the three kinds it is: `ok_` a success,
//! `refuses_` a failure, `edge_` an edge.

use std::sync::Arc;

use rustls::crypto::aws_lc_rs::{self, cipher_suite, kx_group};
use rustls::crypto::{CryptoProvider, SupportedKxGroup, WebPkiSupportedAlgorithms};
use rustls::{
    CipherSuite, ClientConfig, HandshakeKind, NamedGroup, ProtocolVersion, ServerConfig,
    SignatureScheme, SupportedCipherSuite, SupportedProtocolVersion,
};

use super::testing::{
    Agreed, ECDSA_P256, ECDSA_P384, ED25519, ML_DSA_65, ML_DSA_87, Pki, RSA, Refused,
    SHORT_MLKEM1024, UNKNOWN, handshake_or_refused,
};
use super::{NEEDS_ALL, NEEDS_GROUP, NEEDS_SIGNATURE, NEEDS_SUITE, NEEDS_TLS13, Profile};

/// TLS 1.3 alone.
const TLS13: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13];
/// TLS 1.2 alone.
const TLS12: &[&SupportedProtocolVersion] = &[&rustls::version::TLS12];
/// Both.
const BOTH: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13, &rustls::version::TLS12];

/// The one cipher suite of the profile.
const AES256: SupportedCipherSuite = cipher_suite::TLS13_AES_256_GCM_SHA384;

/// A chain of ML-DSA-87 only: the identity the profile takes.
fn mldsa87() -> Pki {
    Pki::of(&[ML_DSA_87, ML_DSA_87])
}

/// Every signature algorithm AWS-LC verifies: a peer that accepts any
/// certificate the profile's end presents.
fn every_signature() -> WebPkiSupportedAlgorithms {
    aws_lc_rs::default_provider().signature_verification_algorithms
}

/// A provider of AWS-LC's with these groups, suites and signatures.
fn provider_of(
    groups: &[&'static dyn SupportedKxGroup],
    suites: &[SupportedCipherSuite],
    signatures: WebPkiSupportedAlgorithms,
) -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        kx_groups: groups.to_vec(),
        cipher_suites: suites.to_vec(),
        signature_verification_algorithms: signatures,
        ..aws_lc_rs::default_provider()
    })
}

/// A peer client trusting `pki`'s CA, of these algorithms.
fn peer_client(
    pki: &Pki,
    groups: &[&'static dyn SupportedKxGroup],
    suites: &[SupportedCipherSuite],
    signatures: WebPkiSupportedAlgorithms,
    versions: &[&'static SupportedProtocolVersion],
) -> Arc<ClientConfig> {
    Arc::new(
        ClientConfig::builder_with_provider(provider_of(groups, suites, signatures))
            .with_protocol_versions(versions)
            .expect("versions")
            .with_root_certificates(pki.roots())
            .with_no_client_auth(),
    )
}

/// A peer client with what the profile asks of a peer, but that verifies
/// any signature: sipnab's `cnsa2` profile, or OpenSSL's `s_client` told
/// to use ML-KEM-1024 and TLS_AES_256_GCM_SHA384.
fn willing_client(pki: &Pki) -> Arc<ClientConfig> {
    peer_client(
        pki,
        &[kx_group::MLKEM1024],
        &[AES256],
        every_signature(),
        TLS13,
    )
}

/// A peer server with `pki`'s identity, of these algorithms.
fn peer_server(
    pki: &Pki,
    groups: &[&'static dyn SupportedKxGroup],
    suites: &[SupportedCipherSuite],
    versions: &[&'static SupportedProtocolVersion],
) -> Arc<ServerConfig> {
    Arc::new(
        ServerConfig::builder_with_provider(provider_of(groups, suites, every_signature()))
            .with_protocol_versions(versions)
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(pki.chain(), pki.key())
            .expect("the peer's certificate"),
    )
}

/// The listeners' configuration of `profile` for `pki`.
fn listener_of(pki: &Pki, profile: Profile) -> Result<Arc<ServerConfig>, crate::api::TlsError> {
    crate::api::tls_config_named(&pki.cert_file, &pki.key_file, "tls.key", profile)
}

/// The `cnsa2` listener for `pki`, which must take it.
fn cnsa2_listener(pki: &Pki) -> Arc<ServerConfig> {
    listener_of(pki, Profile::Cnsa2).expect("the cnsa2 listener takes an ML-DSA-87 chain")
}

/// A `cnsa2` client trusting `pki`'s CA.
fn cnsa2_client(pki: &Pki) -> Arc<ClientConfig> {
    Arc::new(
        Profile::Cnsa2
            .client_builder()
            .expect("the cnsa2 client")
            .with_root_certificates(pki.roots())
            .with_no_client_auth(),
    )
}

/// The refusal by `who` of a handshake that must fail, and the requirement
/// the `cnsa2` profile names for it.
fn refusal(result: Result<Agreed, Refused>, who: &str) -> (String, Option<&'static str>) {
    let refused = match result {
        Ok(agreed) => panic!("the handshake must be refused, and agreed {agreed:?}"),
        Err(refused) => refused,
    };
    assert_eq!(refused.who, who, "the end that refused: {}", refused.text);
    let error = refused
        .error
        .unwrap_or_else(|| panic!("a TLS error: {}", refused.text));
    let needs = Profile::Cnsa2.requirement(&error);
    (Profile::Cnsa2.explain(&error), needs)
}

/// Assert `agreed` is the profile's handshake: ML-KEM-1024 at both ends,
/// TLS_AES_256_GCM_SHA384, TLS 1.3.
fn assert_cnsa2(agreed: &Result<Agreed, Refused>) {
    let agreed = match agreed {
        Ok(agreed) => agreed,
        Err(refused) => panic!("the handshake must succeed: {}", refused.text),
    };
    assert_eq!(
        agreed.server,
        Some(NamedGroup::MLKEM1024),
        "the server's group"
    );
    assert_eq!(
        agreed.client,
        Some(NamedGroup::MLKEM1024),
        "the client's group"
    );
    assert_eq!(
        agreed.suite,
        Some(CipherSuite::TLS13_AES_256_GCM_SHA384),
        "the cipher suite"
    );
    assert_eq!(
        agreed.version,
        Some(ProtocolVersion::TLSv1_3),
        "the version"
    );
}

/// The text of a refusal of `pki` as the `cnsa2` listener's identity.
fn identity_refusal(pki: &Pki) -> String {
    match listener_of(pki, Profile::Cnsa2) {
        Err(crate::api::TlsError::Profile(why)) => why,
        other => panic!("the cnsa2 listener must refuse the identity: {other:?}"),
    }
}

// ---- The profile's name ----

#[test]
fn ok_the_profiles_are_named_hybrid_and_cnsa2() {
    assert_eq!(
        Profile::parse("hybrid"),
        Ok(Profile::Hybrid),
        "\"hybrid\" parses to hybrid"
    );
    assert_eq!(
        Profile::parse("cnsa2"),
        Ok(Profile::Cnsa2),
        "\"cnsa2\" parses to cnsa2"
    );
    assert_eq!(
        Profile::Cnsa2.name(),
        "cnsa2",
        "cnsa2's name is the configuration's word"
    );
    assert_eq!(
        Profile::Hybrid.name(),
        "hybrid",
        "hybrid's name is the configuration's word"
    );
}

#[test]
fn ok_the_default_profile_is_hybrid() {
    assert_eq!(
        Profile::default(),
        Profile::Hybrid,
        "the default profile is hybrid"
    );
}

#[test]
fn refuses_a_profile_of_another_name_and_names_both() {
    let refused = Profile::parse("cnsa").expect_err("refused");
    assert!(
        refused.contains("\"cnsa\"")
            && refused.contains("\"hybrid\"")
            && refused.contains("\"cnsa2\""),
        "names what was given and what may be: {refused}"
    );
}

#[test]
fn edge_a_profile_name_is_matched_exactly() {
    for text in ["CNSA2", " cnsa2", "cnsa2 ", "", "cnsa-2", "Hybrid"] {
        assert!(
            Profile::parse(text).is_err(),
            "{text:?} is no profile's name"
        );
    }
}

// ---- The provider of each profile ----

#[test]
fn ok_cnsa2_offers_ml_kem_1024_alone() {
    let groups: Vec<u16> = Profile::Cnsa2
        .provider()
        .kx_groups
        .iter()
        .map(|g| u16::from(g.name()))
        .collect();
    assert_eq!(groups, vec![0x0202], "ML-KEM-1024 (0x0202) only");
}

#[test]
fn ok_cnsa2_offers_tls_aes_256_gcm_sha384_alone() {
    let suites: Vec<u16> = Profile::Cnsa2
        .provider()
        .cipher_suites
        .iter()
        .map(|s| u16::from(s.suite()))
        .collect();
    assert_eq!(suites, vec![0x1302], "TLS_AES_256_GCM_SHA384 (0x1302) only");
}

#[test]
fn ok_cnsa2_allows_tls13_alone() {
    let versions: Vec<_> = Profile::Cnsa2
        .versions()
        .iter()
        .map(|v| v.version)
        .collect();
    assert_eq!(
        versions,
        vec![ProtocolVersion::TLSv1_3],
        "cnsa2 allows TLS 1.3 alone"
    );
}

#[test]
fn ok_cnsa2_verifies_ml_dsa_87_alone() {
    let provider = Profile::Cnsa2.provider();
    let schemes: Vec<SignatureScheme> = provider
        .signature_verification_algorithms
        .mapping
        .iter()
        .map(|(s, _)| *s)
        .collect();
    assert_eq!(
        schemes,
        vec![SignatureScheme::ML_DSA_87],
        "ML-DSA-87 (0x0906) only"
    );
    assert_eq!(
        provider.signature_verification_algorithms.all.len(),
        1,
        "one algorithm for certificate signatures"
    );
}

#[test]
fn edge_the_verifier_of_a_scheme_aws_lc_lacks_verifies_nothing() {
    let none = super::verifying_only(SignatureScheme::Unknown(0xfefe));
    assert!(
        none.all.is_empty() && none.mapping.is_empty(),
        "fails closed"
    );
}

#[test]
fn ok_each_profile_is_known_by_its_provider() {
    for profile in Profile::ALL {
        assert_eq!(
            Profile::of(&profile.provider()),
            Some(profile),
            "{profile:?}"
        );
    }
}

/// A provider of the hybrid groups in another order, or of the cnsa2
/// group with another suite, is no profile's.
#[test]
fn edge_a_provider_that_differs_in_one_list_is_no_profile() {
    let reordered = provider_of(
        &[
            kx_group::X25519,
            kx_group::X25519MLKEM768,
            kx_group::SECP256R1,
            kx_group::SECP384R1,
        ],
        aws_lc_rs::DEFAULT_CIPHER_SUITES,
        every_signature(),
    );
    assert_eq!(
        Profile::of(&reordered),
        None,
        "a provider with its groups reordered is no profile"
    );
    let other_suite = provider_of(
        &[kx_group::MLKEM1024],
        &[cipher_suite::TLS13_AES_128_GCM_SHA256],
        super::verifying_only(SignatureScheme::ML_DSA_87),
    );
    assert_eq!(
        Profile::of(&other_suite),
        None,
        "a provider with another suite is no profile"
    );
    let other_signature = provider_of(
        &[kx_group::MLKEM1024],
        &[AES256],
        super::verifying_only(SignatureScheme::ML_DSA_65),
    );
    assert_eq!(
        Profile::of(&other_signature),
        None,
        "a provider with another signature is no profile"
    );
}

// ---- The hybrid profile, unchanged ----

#[test]
fn ok_hybrid_keeps_its_groups_in_order() {
    let groups: Vec<NamedGroup> = Profile::Hybrid
        .provider()
        .kx_groups
        .iter()
        .map(|g| g.name())
        .collect();
    assert_eq!(
        groups,
        vec![
            NamedGroup::X25519MLKEM768,
            NamedGroup::X25519,
            NamedGroup::secp256r1,
            NamedGroup::secp384r1
        ],
        "hybrid keeps its groups, in their order"
    );
    assert_eq!(
        super::provider().kx_groups.len(),
        4,
        "provider() is the hybrid profile's"
    );
}

#[test]
fn ok_hybrid_keeps_aws_lcs_suites_and_signatures() {
    let ours = Profile::Hybrid.provider();
    let aws = aws_lc_rs::default_provider();
    let suites = |p: &CryptoProvider| {
        p.cipher_suites
            .iter()
            .map(|s| s.suite())
            .collect::<Vec<_>>()
    };
    let schemes = |p: &CryptoProvider| {
        p.signature_verification_algorithms
            .mapping
            .iter()
            .map(|(s, _)| *s)
            .collect::<Vec<_>>()
    };
    assert_eq!(suites(&ours), suites(&aws), "the cipher suites");
    assert_eq!(schemes(&ours), schemes(&aws), "the signature schemes");
}

#[test]
fn ok_hybrid_keeps_tls13_and_tls12() {
    let versions: Vec<_> = Profile::Hybrid
        .versions()
        .iter()
        .map(|v| v.version)
        .collect();
    assert_eq!(
        versions,
        vec![ProtocolVersion::TLSv1_3, ProtocolVersion::TLSv1_2],
        "hybrid keeps TLS 1.3 and TLS 1.2"
    );
}

#[test]
fn ok_hybrid_still_takes_an_ecdsa_certificate_and_a_tls12_peer() {
    let pki = Pki::new();
    let listener = listener_of(&pki, Profile::Hybrid).expect("hybrid takes ECDSA");
    let agreed = handshake_or_refused(
        listener,
        peer_client(
            &pki,
            &[kx_group::X25519],
            aws_lc_rs::DEFAULT_CIPHER_SUITES,
            every_signature(),
            TLS12,
        ),
    )
    .expect("a TLS 1.2 handshake");
    assert_eq!(
        agreed.version,
        Some(ProtocolVersion::TLSv1_2),
        "a hybrid listener still takes a TLS 1.2 peer"
    );
}

#[test]
fn edge_hybrid_names_no_requirement() {
    let error = rustls::Error::PeerIncompatible(rustls::PeerIncompatible::NoKxGroupsInCommon);
    assert_eq!(
        Profile::Hybrid.requirement(&error),
        None,
        "hybrid names no requirement"
    );
    assert_eq!(
        Profile::Hybrid.explain(&error),
        error.to_string(),
        "hybrid explains a refusal by rustls's own text"
    );
}

// ---- This end's identity ----

#[test]
fn ok_cnsa2_takes_an_ml_dsa_87_chain_and_key() {
    let pki = mldsa87();
    assert_eq!(
        Profile::Cnsa2.check_identity(&pki.chain(), &pki.key()),
        Ok(()),
        "an ML-DSA-87 chain and key pass the identity check"
    );
}

#[test]
fn ok_cnsa2_takes_an_ml_dsa_87_chain_with_an_intermediate() {
    let pki = Pki::of(&[ML_DSA_87, ML_DSA_87, ML_DSA_87]);
    assert_eq!(pki.chain().len(), 2, "the leaf and the intermediate");
    assert!(
        listener_of(&pki, Profile::Cnsa2).is_ok(),
        "a cnsa2 listener starts on an ML-DSA-87 chain"
    );
}

#[test]
fn refuses_an_ecdsa_p256_identity_at_the_start() {
    let why = identity_refusal(&Pki::of(&[ECDSA_P256, ECDSA_P256]));
    assert!(
        why.contains(NEEDS_SIGNATURE),
        "names the requirement: {why}"
    );
    assert!(why.contains("ECDSA"), "names what it is: {why}");
}

#[test]
fn refuses_an_ecdsa_p384_identity_at_the_start() {
    let why = identity_refusal(&Pki::of(&[ECDSA_P384, ECDSA_P384]));
    assert!(
        why.contains(NEEDS_SIGNATURE) && why.contains("ECDSA"),
        "{why}"
    );
}

#[test]
fn refuses_an_rsa_identity_at_the_start() {
    let why = identity_refusal(&Pki::of(&[RSA, RSA]));
    assert!(
        why.contains(NEEDS_SIGNATURE) && why.contains("RSA"),
        "{why}"
    );
}

#[test]
fn refuses_an_ed25519_identity_at_the_start() {
    let why = identity_refusal(&Pki::of(&[ED25519, ED25519]));
    assert!(
        why.contains(NEEDS_SIGNATURE) && why.contains("Ed25519"),
        "{why}"
    );
}

#[test]
fn refuses_an_ml_dsa_65_identity_at_the_start() {
    let why = identity_refusal(&Pki::of(&[ML_DSA_65, ML_DSA_65]));
    assert!(
        why.contains(NEEDS_SIGNATURE) && why.contains("ML-DSA-65"),
        "{why}"
    );
}

/// An ECDSA CA that signed an ML-DSA-87 leaf: the key is right, the
/// certificate's signature is not.
#[test]
fn refuses_an_ml_dsa_87_leaf_signed_by_ecdsa() {
    let why = identity_refusal(&Pki::of(&[ECDSA_P384, ML_DSA_87]));
    assert!(why.contains(NEEDS_SIGNATURE), "{why}");
    assert!(
        why.contains("certificate 1") && why.contains("signed with ECDSA"),
        "{why}"
    );
}

/// An ML-DSA-87 leaf and intermediate, the intermediate signed by an ECDSA
/// root: the leaf passes, and the refusal names the intermediate.
#[test]
fn refuses_a_mixed_chain_and_names_the_certificate() {
    let pki = Pki::of(&[ECDSA_P256, ML_DSA_87, ML_DSA_87]);
    let why = identity_refusal(&pki);
    assert!(why.contains(NEEDS_SIGNATURE), "{why}");
    assert!(
        why.contains("certificate 2"),
        "names the intermediate: {why}"
    );
}

/// ML-DSA-87 at both ends and an ECDSA intermediate: the leaf is signed
/// by the intermediate's ECDSA key.
#[test]
fn refuses_a_chain_with_an_ecdsa_intermediate() {
    let why = identity_refusal(&Pki::of(&[ML_DSA_87, ECDSA_P256, ML_DSA_87]));
    assert!(why.contains(NEEDS_SIGNATURE), "{why}");
    assert!(
        why.contains("certificate 1 of the chain (the leaf) is signed with ECDSA"),
        "{why}"
    );
}

#[test]
fn refuses_an_ml_dsa_87_certificate_with_an_ecdsa_key() {
    let cert = mldsa87();
    let other = Pki::new();
    let why = Profile::Cnsa2
        .check_identity(&cert.chain(), &other.key())
        .expect_err("refused");
    assert!(
        why.contains(NEEDS_SIGNATURE) && why.contains("private key"),
        "{why}"
    );
}

#[test]
fn edge_an_empty_chain_is_refused() {
    let pki = mldsa87();
    let why = Profile::Cnsa2
        .check_identity(&[], &pki.key())
        .expect_err("refused");
    assert!(why.contains("no certificate"), "{why}");
}

#[test]
fn edge_a_certificate_that_is_not_der_is_refused_not_passed() {
    let pki = mldsa87();
    let junk = rustls::pki_types::CertificateDer::from(vec![0x30, 0x03, 0x02, 0x01, 0x01]);
    let why = Profile::Cnsa2
        .check_identity(&[junk], &pki.key())
        .expect_err("refused");
    assert!(why.contains("cannot be read"), "{why}");
}

#[test]
fn edge_hybrid_takes_an_ml_dsa_87_identity_too() {
    let pki = mldsa87();
    let listener = listener_of(&pki, Profile::Hybrid).expect("hybrid takes any AWS-LC key");
    let client = peer_client(
        &pki,
        &[kx_group::X25519MLKEM768],
        aws_lc_rs::DEFAULT_CIPHER_SUITES,
        every_signature(),
        BOTH,
    );
    let agreed = handshake_or_refused(listener, client).expect("a hybrid handshake");
    assert_eq!(
        agreed.server,
        Some(NamedGroup::X25519MLKEM768),
        "a hybrid listener still agrees X25519MLKEM768"
    );
}

#[test]
fn refuses_to_load_an_ecdsa_key_in_the_cnsa2_provider() {
    let pki = Pki::new();
    let refused = Profile::Cnsa2
        .provider()
        .key_provider
        .load_private_key(pki.key())
        .expect_err("refused");
    assert!(refused.to_string().contains(NEEDS_SIGNATURE), "{refused}");
}

#[test]
fn refuses_to_load_an_ml_dsa_65_key_in_the_cnsa2_provider() {
    let pki = Pki::of(&[ML_DSA_65, ML_DSA_65]);
    let refused = Profile::Cnsa2
        .provider()
        .key_provider
        .load_private_key(pki.key())
        .expect_err("refused");
    assert!(refused.to_string().contains("ML-DSA-65"), "{refused}");
}

#[test]
fn ok_the_cnsa2_provider_signs_with_ml_dsa_87() {
    let pki = mldsa87();
    let key = Profile::Cnsa2
        .provider()
        .key_provider
        .load_private_key(pki.key())
        .expect("an ML-DSA-87 key");
    let signer = key
        .choose_scheme(&[
            SignatureScheme::ECDSA_NISTP384_SHA384,
            SignatureScheme::ML_DSA_87,
        ])
        .expect("a signer");
    assert_eq!(
        signer.scheme(),
        SignatureScheme::ML_DSA_87,
        "the loaded key signs with ML-DSA-87"
    );
}

// ---- The listener, in memory ----

#[test]
fn ok_the_listener_agrees_ml_kem_1024_and_aes_256_with_a_cnsa2_client() {
    let pki = mldsa87();
    assert_cnsa2(&handshake_or_refused(
        cnsa2_listener(&pki),
        cnsa2_client(&pki),
    ));
}

#[test]
fn ok_the_listener_agrees_with_a_peer_that_verifies_any_signature() {
    let pki = mldsa87();
    assert_cnsa2(&handshake_or_refused(
        cnsa2_listener(&pki),
        willing_client(&pki),
    ));
}

#[test]
fn ok_the_listener_resumes_on_ml_kem_1024() {
    let pki = mldsa87();
    let (server, client) = (cnsa2_listener(&pki), cnsa2_client(&pki));
    let first = handshake_or_refused(Arc::clone(&server), Arc::clone(&client));
    assert_cnsa2(&first);
    let again = handshake_or_refused(server, client);
    assert_cnsa2(&again);
    assert_eq!(
        again.ok().and_then(|a| a.kind),
        Some(HandshakeKind::Resumed),
        "the second handshake resumed"
    );
}

/// The draft's section 12: no early_data. Neither end of the profile takes
/// or sends 0-RTT data.
#[test]
fn edge_the_listener_and_the_clients_take_no_early_data() {
    let pki = mldsa87();
    assert_eq!(cnsa2_listener(&pki).max_early_data_size, 0, "the listener");
    assert!(!cnsa2_client(&pki).enable_early_data, "the clients");
}

#[test]
fn edge_a_peer_that_lists_ml_kem_1024_second_is_moved_to_it_by_a_retry() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::X25519MLKEM768, kx_group::MLKEM1024],
        &[AES256],
        every_signature(),
        TLS13,
    );
    let agreed = handshake_or_refused(cnsa2_listener(&pki), client);
    assert_cnsa2(&agreed);
    assert_eq!(
        agreed.ok().and_then(|a| a.kind),
        Some(HandshakeKind::FullWithHelloRetryRequest),
        "the peer was moved to ML-KEM-1024 by a retry"
    );
}

#[test]
fn edge_a_peer_with_more_suites_gets_aes_256() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::MLKEM1024],
        &[
            cipher_suite::TLS13_AES_128_GCM_SHA256,
            cipher_suite::TLS13_CHACHA20_POLY1305_SHA256,
            AES256,
        ],
        every_signature(),
        TLS13,
    );
    assert_cnsa2(&handshake_or_refused(cnsa2_listener(&pki), client));
}

#[test]
fn edge_a_peer_that_offers_tls12_too_gets_tls13() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::MLKEM1024, kx_group::X25519],
        aws_lc_rs::DEFAULT_CIPHER_SUITES,
        every_signature(),
        BOTH,
    );
    assert_cnsa2(&handshake_or_refused(cnsa2_listener(&pki), client));
}

#[test]
fn refuses_a_classical_peer_by_its_key_exchange() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::X25519, kx_group::SECP256R1, kx_group::SECP384R1],
        &[AES256],
        every_signature(),
        TLS13,
    );
    let (text, needs) = refusal(handshake_or_refused(cnsa2_listener(&pki), client), "server");
    assert_eq!(needs, Some(NEEDS_GROUP), "{text}");
    assert!(text.contains("0x0202"), "{text}");
}

#[test]
fn refuses_an_x25519mlkem768_only_peer() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::X25519MLKEM768],
        &[AES256],
        every_signature(),
        TLS13,
    );
    let (text, needs) = refusal(handshake_or_refused(cnsa2_listener(&pki), client), "server");
    assert_eq!(needs, Some(NEEDS_GROUP), "{text}");
}

#[test]
fn refuses_an_ml_kem_768_only_peer() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::MLKEM768],
        &[AES256],
        every_signature(),
        TLS13,
    );
    let (text, needs) = refusal(handshake_or_refused(cnsa2_listener(&pki), client), "server");
    assert_eq!(needs, Some(NEEDS_GROUP), "{text}");
}

#[test]
fn refuses_an_aes_128_only_peer() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::MLKEM1024],
        &[cipher_suite::TLS13_AES_128_GCM_SHA256],
        every_signature(),
        TLS13,
    );
    let (text, needs) = refusal(handshake_or_refused(cnsa2_listener(&pki), client), "server");
    assert_eq!(needs, Some(NEEDS_SUITE), "{text}");
    assert!(text.contains("0x1302"), "{text}");
}

#[test]
fn refuses_a_chacha20_only_peer() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::MLKEM1024],
        &[cipher_suite::TLS13_CHACHA20_POLY1305_SHA256],
        every_signature(),
        TLS13,
    );
    let (text, needs) = refusal(handshake_or_refused(cnsa2_listener(&pki), client), "server");
    assert_eq!(needs, Some(NEEDS_SUITE), "{text}");
}

#[test]
fn refuses_a_tls12_only_peer() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::X25519, kx_group::SECP384R1],
        aws_lc_rs::DEFAULT_CIPHER_SUITES,
        every_signature(),
        TLS12,
    );
    let (text, needs) = refusal(handshake_or_refused(cnsa2_listener(&pki), client), "server");
    assert_eq!(needs, Some(NEEDS_TLS13), "{text}");
}

#[test]
fn refuses_a_peer_that_verifies_only_ecdsa() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::MLKEM1024],
        &[AES256],
        super::verifying_only(SignatureScheme::ECDSA_NISTP384_SHA384),
        TLS13,
    );
    let (text, needs) = refusal(handshake_or_refused(cnsa2_listener(&pki), client), "server");
    assert_eq!(needs, Some(NEEDS_SIGNATURE), "{text}");
}

#[test]
fn refuses_a_peer_that_verifies_only_ml_dsa_65() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[kx_group::MLKEM1024],
        &[AES256],
        super::verifying_only(SignatureScheme::ML_DSA_65),
        TLS13,
    );
    let (text, needs) = refusal(handshake_or_refused(cnsa2_listener(&pki), client), "server");
    assert_eq!(needs, Some(NEEDS_SIGNATURE), "{text}");
}

#[test]
fn refuses_a_short_ml_kem_1024_share() {
    let pki = mldsa87();
    let client = peer_client(
        &pki,
        &[&SHORT_MLKEM1024],
        &[AES256],
        every_signature(),
        TLS13,
    );
    let refused = handshake_or_refused(cnsa2_listener(&pki), client).expect_err("refused");
    assert_eq!(refused.who, "server", "{}", refused.text);
    // The group is the profile's: the refusal is of the share itself.
    let error = refused.error.expect("a TLS error");
    assert!(
        matches!(error, rustls::Error::PeerMisbehaved(_)),
        "a malformed share, not a group the listener lacks: {error:?}"
    );
}

#[test]
fn refuses_a_peer_with_an_unknown_group_only() {
    let pki = mldsa87();
    let client = peer_client(&pki, &[&UNKNOWN], &[AES256], every_signature(), TLS13);
    let (text, needs) = refusal(handshake_or_refused(cnsa2_listener(&pki), client), "server");
    assert_eq!(needs, Some(NEEDS_GROUP), "{text}");
}

// ---- A cnsa2 client against other servers ----

#[test]
fn ok_a_cnsa2_client_agrees_with_a_willing_server() {
    let pki = mldsa87();
    let server = peer_server(
        &pki,
        &[kx_group::X25519MLKEM768, kx_group::MLKEM1024],
        aws_lc_rs::DEFAULT_CIPHER_SUITES,
        BOTH,
    );
    assert_cnsa2(&handshake_or_refused(server, cnsa2_client(&pki)));
}

#[test]
fn refuses_a_hybrid_server_from_a_cnsa2_client() {
    let pki = Pki::new();
    let server = listener_of(&pki, Profile::Hybrid).expect("the hybrid listener");
    let refused = handshake_or_refused(server, cnsa2_client(&pki));
    let refused = refused.expect_err("no handshake");
    let error = refused.error.expect("a TLS error");
    assert!(
        Profile::Cnsa2.requirement(&error).is_some(),
        "{}",
        refused.text
    );
}

/// A server that has ML-KEM-1024 and AES-256 but an ECDSA certificate.
#[test]
fn refuses_a_server_with_an_ecdsa_certificate_from_a_cnsa2_client() {
    let pki = Pki::of(&[ECDSA_P384, ECDSA_P384]);
    let server = peer_server(&pki, &[kx_group::MLKEM1024], &[AES256], TLS13);
    let (text, needs) = refusal(handshake_or_refused(server, cnsa2_client(&pki)), "server");
    assert_eq!(
        needs,
        Some(NEEDS_SIGNATURE),
        "the server has no ML-DSA-87 key: {text}"
    );
}

#[test]
fn refuses_a_server_with_an_rsa_certificate_from_a_cnsa2_client() {
    let pki = Pki::of(&[RSA, RSA]);
    let server = peer_server(&pki, &[kx_group::MLKEM1024], &[AES256], TLS13);
    let (text, needs) = refusal(handshake_or_refused(server, cnsa2_client(&pki)), "server");
    assert_eq!(needs, Some(NEEDS_SIGNATURE), "{text}");
}

#[test]
fn refuses_a_server_with_an_ml_dsa_65_certificate_from_a_cnsa2_client() {
    let pki = Pki::of(&[ML_DSA_65, ML_DSA_65]);
    let server = peer_server(&pki, &[kx_group::MLKEM1024], &[AES256], TLS13);
    let (text, needs) = refusal(handshake_or_refused(server, cnsa2_client(&pki)), "server");
    assert_eq!(needs, Some(NEEDS_SIGNATURE), "{text}");
}

/// The server signs its handshake with ML-DSA-87, but its certificate was
/// signed by an ECDSA CA: the client's verifier refuses the chain.
#[test]
fn refuses_a_server_with_a_mixed_chain_from_a_cnsa2_client() {
    let pki = Pki::of(&[ECDSA_P384, ML_DSA_87]);
    let server = peer_server(&pki, &[kx_group::MLKEM1024], &[AES256], TLS13);
    let (text, needs) = refusal(handshake_or_refused(server, cnsa2_client(&pki)), "client");
    assert_eq!(needs, Some(NEEDS_SIGNATURE), "{text}");
}

#[test]
fn refuses_a_tls12_server_from_a_cnsa2_client() {
    let pki = mldsa87();
    let server = peer_server(
        &pki,
        &[kx_group::X25519],
        aws_lc_rs::DEFAULT_CIPHER_SUITES,
        TLS12,
    );
    let refused = handshake_or_refused(server, cnsa2_client(&pki)).expect_err("no handshake");
    let error = refused.error.expect("a TLS error");
    assert_eq!(
        Profile::Cnsa2.requirement(&error),
        Some(NEEDS_TLS13),
        "{}",
        refused.text
    );
}

#[test]
fn refuses_an_aes_128_server_from_a_cnsa2_client() {
    let pki = mldsa87();
    let server = peer_server(
        &pki,
        &[kx_group::MLKEM1024],
        &[cipher_suite::TLS13_AES_128_GCM_SHA256],
        TLS13,
    );
    let (text, needs) = refusal(handshake_or_refused(server, cnsa2_client(&pki)), "server");
    assert_eq!(needs, Some(NEEDS_SUITE), "{text}");
}

#[test]
fn ok_a_cnsa2_client_offers_ml_dsa_87_alone() {
    let pki = mldsa87();
    let client = cnsa2_client(&pki);
    let schemes = client
        .crypto_provider()
        .signature_verification_algorithms
        .supported_schemes();
    assert_eq!(
        schemes,
        vec![SignatureScheme::ML_DSA_87],
        "a cnsa2 client offers ML-DSA-87 alone"
    );
}

// ---- The requirement a refusal names ----

#[test]
fn ok_each_refusal_names_its_requirement() {
    use rustls::PeerIncompatible as P;
    let cases = [
        (
            rustls::Error::PeerIncompatible(P::NoKxGroupsInCommon),
            NEEDS_GROUP,
        ),
        (
            rustls::Error::PeerIncompatible(P::NoCipherSuitesInCommon),
            NEEDS_SUITE,
        ),
        (
            rustls::Error::PeerIncompatible(P::SupportedVersionsExtensionRequired),
            NEEDS_TLS13,
        ),
        (
            rustls::Error::PeerIncompatible(P::NoSignatureSchemesInCommon),
            NEEDS_SIGNATURE,
        ),
        (
            rustls::Error::AlertReceived(rustls::AlertDescription::HandshakeFailure),
            NEEDS_ALL,
        ),
        (
            rustls::Error::AlertReceived(rustls::AlertDescription::ProtocolVersion),
            NEEDS_TLS13,
        ),
    ];
    for (error, needs) in cases {
        assert_eq!(Profile::Cnsa2.requirement(&error), Some(needs), "{error:?}");
        assert!(Profile::Cnsa2.explain(&error).ends_with(needs), "{error:?}");
    }
}

#[test]
fn edge_a_refusal_unrelated_to_the_profile_names_no_requirement() {
    let error = rustls::Error::InvalidCertificate(rustls::CertificateError::NotValidForName);
    assert_eq!(
        Profile::Cnsa2.requirement(&error),
        None,
        "an error the profile does not cause names no requirement"
    );
    assert_eq!(
        Profile::Cnsa2.explain(&error),
        error.to_string(),
        "such an error is explained by rustls's own text"
    );
}

#[test]
fn ok_a_listener_refusal_is_found_inside_its_io_error() {
    let inner = rustls::Error::PeerIncompatible(rustls::PeerIncompatible::NoKxGroupsInCommon);
    let io = std::io::Error::new(std::io::ErrorKind::InvalidData, inner);
    assert_eq!(
        super::refused_requirement(Profile::Cnsa2, &io),
        Some(NEEDS_GROUP),
        "the refusal inside an io::Error names the group requirement"
    );
    assert_eq!(
        super::refused_requirement(Profile::Hybrid, &io),
        None,
        "under hybrid the same error names no requirement"
    );
}

// ---- S3 ----

#[test]
fn refuses_s3_under_cnsa2_and_says_why() {
    let why = Profile::Cnsa2.refuse_s3("storage.s3").expect_err("refused");
    assert!(
        why.contains("storage.s3") && why.contains("AWS SDK"),
        "{why}"
    );
}

#[test]
fn ok_hybrid_allows_s3() {
    assert_eq!(
        Profile::Hybrid.refuse_s3("storage.s3"),
        Ok(()),
        "hybrid allows S3"
    );
}

/// The AWS SDK's HTTPS credential requests (STS) run on the same TLS
/// settings as the S3 client, and are made only for it (`backend/s3.rs`,
/// `shared_config`): the refusal says so. This build has no SSO credential
/// provider (aws-config's `sso` feature is off), so the refusal does not
/// name SSO.
#[test]
fn refuses_s3_naming_the_aws_credential_requests() {
    let why = Profile::Cnsa2.refuse_s3("export.s3").expect_err("refused");
    assert!(
        why.contains("HTTPS credential requests (STS)"),
        "the refusal names the credential requests: {why}"
    );
    assert!(!why.contains("SSO"), "the build has no SSO provider: {why}");
}

/// An export to S3 has a way out of its own: a directory.
#[test]
fn refuses_an_s3_export_and_points_at_a_directory() {
    let why = Profile::Cnsa2.refuse_s3("export.s3").expect_err("refused");
    assert!(
        why.contains("export to a directory") && !why.contains("data directory"),
        "the export's way out: {why}"
    );
    let why = Profile::Cnsa2.refuse_s3("storage.s3").expect_err("refused");
    assert!(
        why.contains("keep the objects in the data directory"),
        "the storage's way out: {why}"
    );
}

/// What the S3 client and aws-config's default HTTPS client are built on
/// (aws-smithy-runtime's `default_https_client` and aws-smithy-http-client's
/// `CryptoMode::AwsLc` both take rustls's AWS-LC default) cannot meet the
/// profile: it has no ML-KEM-1024. That is why both are refused, not held.
#[test]
fn edge_the_aws_sdk_provider_cannot_meet_cnsa2() {
    let sdk = aws_lc_rs::default_provider();
    assert!(
        !sdk.kx_groups
            .iter()
            .any(|g| g.name() == NamedGroup::MLKEM1024),
        "the AWS SDK's provider offers no ML-KEM-1024"
    );
    assert_ne!(
        Profile::of(&sdk),
        Some(Profile::Cnsa2),
        "the AWS SDK's provider is not the cnsa2 provider"
    );
}

#[test]
fn refuses_a_postgres_catalog_under_cnsa2_and_says_why() {
    let why = Profile::Cnsa2
        .refuse_postgres_catalog()
        .expect_err("refused");
    assert!(
        why.contains("catalog.backend = \"postgres\"") && why.contains("storage.objects = \"s3\""),
        "names the catalog and the S3 objects it needs: {why}"
    );
}

#[test]
fn ok_hybrid_allows_a_postgres_catalog() {
    assert_eq!(
        Profile::Hybrid.refuse_postgres_catalog(),
        Ok(()),
        "hybrid allows a PostgreSQL catalog"
    );
}

// ---- The configuration ----

/// The least configuration, with `extra` added.
fn config(extra: &str) -> Result<crate::config::Config, crate::config::ConfigError> {
    crate::config::parse(&format!(
        "listen = \"127.0.0.1:8443\"\ndata_dir = \"/var/lib/vcon-server\"\n\
         master_key = \"/etc/vcon-server/master.key\"\n{extra}"
    ))
}

const TLS_TABLE: &str =
    "[tls]\ncert = \"/etc/vcon-server/cert.pem\"\nkey = \"/etc/vcon-server/key.pem\"\n";

#[test]
fn ok_the_configuration_takes_tls_profile_cnsa2() {
    let parsed = config(&format!("{TLS_TABLE}profile = \"cnsa2\"\n")).expect("parses");
    assert_eq!(
        parsed.tls_profile,
        Profile::Cnsa2,
        "tls.profile = \"cnsa2\" gives cnsa2"
    );
}

#[test]
fn ok_the_configuration_takes_tls_profile_hybrid() {
    let parsed = config(&format!("{TLS_TABLE}profile = \"hybrid\"\n")).expect("parses");
    assert_eq!(
        parsed.tls_profile,
        Profile::Hybrid,
        "tls.profile = \"hybrid\" gives hybrid"
    );
}

#[test]
fn edge_without_tls_profile_the_profile_is_hybrid() {
    assert_eq!(
        config(TLS_TABLE).expect("parses").tls_profile,
        Profile::Hybrid,
        "without tls.profile the profile is hybrid"
    );
}

#[test]
fn refuses_a_tls_profile_of_another_name_by_its_key() {
    let refused = config(&format!("{TLS_TABLE}profile = \"fips\"\n")).expect_err("refused");
    assert!(
        refused.0.contains("tls.profile") && refused.0.contains("\"fips\""),
        "{refused}"
    );
}

#[test]
fn refuses_a_tls_profile_that_is_not_text() {
    assert!(
        config(&format!("{TLS_TABLE}profile = 2\n")).is_err(),
        "a profile that is not a string is refused"
    );
}

#[test]
fn edge_operator_tls_takes_no_profile_of_its_own() {
    let refused = config(&format!(
        "{TLS_TABLE}\n[operator]\nlisten = \"127.0.0.1:8444\"\n[operator.tls]\n\
         cert = \"a.pem\"\nkey = \"a.key\"\nprofile = \"cnsa2\"\n"
    ));
    let refused = refused.expect_err("the one profile is tls.profile");
    assert!(refused.0.contains("profile"), "names the key: {refused}");
}

#[test]
fn refuses_cnsa2_with_s3_storage() {
    let refused = config(&format!(
        "{TLS_TABLE}profile = \"cnsa2\"\n\n[storage]\nobjects = \"s3\"\n\n[storage.s3]\n\
         bucket = \"b\"\nregion = \"us-east-1\"\n"
    ))
    .expect_err("refused");
    assert!(
        refused.0.contains("tls.profile") && refused.0.contains("storage.s3"),
        "{refused}"
    );
}

#[test]
fn refuses_cnsa2_with_an_s3_export() {
    let refused = config(&format!(
        "{TLS_TABLE}profile = \"cnsa2\"\n\n[export.s3]\nregion = \"us-east-1\"\n"
    ))
    .expect_err("refused");
    assert!(refused.0.contains("export.s3"), "{refused}");
}

#[test]
fn ok_hybrid_keeps_s3_storage() {
    let parsed = config(&format!(
        "{TLS_TABLE}\n[storage]\nobjects = \"s3\"\n\n[storage.s3]\nbucket = \"b\"\nregion = \"us-east-1\"\n"
    ));
    assert!(parsed.is_ok(), "{parsed:?}");
}

/// A PostgreSQL catalog needs its objects in S3, which `cnsa2` refuses:
/// the refusal names the catalog, so the operator is not sent from the S3
/// refusal to the catalog's need for S3 and back.
#[test]
fn refuses_cnsa2_with_a_postgres_catalog_by_the_catalog() {
    let refused = config(&format!(
        "{TLS_TABLE}profile = \"cnsa2\"\n\n[storage]\nobjects = \"s3\"\n\n[storage.s3]\n\
         bucket = \"b\"\nregion = \"us-east-1\"\n\n[catalog]\nbackend = \"postgres\"\n\n\
         [catalog.postgres]\nhosts = [\"db.example.com\"]\ndbname = \"vcon\"\nuser = \"vcon_app\"\n\
         password_file = \"/etc/vcon-server/pg.password\"\n"
    ))
    .expect_err("refused");
    assert!(
        refused.0.contains("catalog.backend = \"postgres\"") && refused.0.contains("cnsa2"),
        "the refusal names the catalog and the profile: {refused}"
    );
}

/// Without S3 a PostgreSQL catalog is refused for that too; under `cnsa2`
/// the profile's refusal comes first, since adding S3 would not help.
#[test]
fn edge_a_postgres_catalog_without_s3_under_cnsa2_is_refused_by_the_profile() {
    let refused = config(&format!(
        "{TLS_TABLE}profile = \"cnsa2\"\n\n[catalog]\nbackend = \"postgres\"\n\n\
         [catalog.postgres]\nhosts = [\"db.example.com\"]\ndbname = \"vcon\"\nuser = \"vcon_app\"\n"
    ))
    .expect_err("refused");
    assert!(
        refused.0.contains("tls.profile = \"cnsa2\""),
        "the refusal names the profile: {refused}"
    );
}

#[test]
fn ok_the_client_file_takes_tls_profile() {
    let parsed = crate::mcp::stdio::parse_client(
        "url = \"https://vcon.example.com/mcp\"\nkey_file = \"k\"\ntls_profile = \"cnsa2\"\n",
    )
    .expect("parses");
    assert_eq!(
        parsed.tls_profile,
        Profile::Cnsa2,
        "the client file's tls_profile = \"cnsa2\" gives cnsa2"
    );
}

#[test]
fn edge_a_client_file_without_tls_profile_is_hybrid() {
    let parsed = crate::mcp::stdio::parse_client(
        "url = \"https://vcon.example.com/mcp\"\nkey_file = \"k\"\n",
    )
    .expect("parses");
    assert_eq!(
        parsed.tls_profile,
        Profile::Hybrid,
        "without tls_profile the client file gives hybrid"
    );
}

#[test]
fn refuses_a_client_file_tls_profile_of_another_name() {
    let refused = crate::mcp::stdio::parse_client(
        "url = \"https://vcon.example.com/mcp\"\nkey_file = \"k\"\ntls_profile = \"suite-b\"\n",
    )
    .expect_err("refused");
    assert!(
        refused.0.contains("tls_profile") && refused.0.contains("\"suite-b\""),
        "{refused}"
    );
}

#[test]
fn ok_tls_profile_marks_a_client_file() {
    assert!(
        crate::mcp::stdio::CLIENT_KEYS.contains(&"tls_profile"),
        "tls_profile is one of the client file's keys"
    );
    assert_eq!(
        crate::cli_files::kind_of("tls_profile = \"cnsa2\"\n"),
        Some(crate::cli_files::Kind::Client),
        "a file with tls_profile is read as a client file"
    );
}

// ---- The log line ----

/// What a tracing subscriber writes.
#[derive(Clone, Default)]
struct Capture(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lock").extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// What `f` logs.
pub(super) fn logged(f: impl FnOnce()) -> String {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_ansi(false)
        .log_internal_errors(false)
        .finish();
    tracing::subscriber::with_default(subscriber, f);
    String::from_utf8(capture.0.lock().expect("lock").clone()).expect("UTF-8")
}

#[test]
fn ok_the_agreed_group_line_says_mlkem1024() {
    let log = logged(|| super::log_agreed(Some(NamedGroup::MLKEM1024)));
    assert!(log.contains("group=MLKEM1024"), "{log}");
}

#[test]
fn ok_ml_kem_1024_is_counted_in_its_own_place() {
    let before = super::agreed_counts();
    super::count_agreed(Some(NamedGroup::MLKEM1024));
    let after = super::agreed_counts();
    assert!(
        after.mlkem1024 > before.mlkem1024,
        "{before:?} -> {after:?}"
    );
}

#[test]
fn ok_a_refused_handshake_line_names_the_requirement() {
    let log = logged(|| super::log_refused(Profile::Cnsa2, NEEDS_GROUP));
    assert!(
        log.contains("ML-KEM-1024 (0x0202)") && log.contains("cnsa2"),
        "{log}"
    );
}

/// A listener's refusal as it reaches `count_refused`: rustls's error
/// inside an `io::Error`.
fn refused_io(error: rustls::Error) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, error)
}

/// Two refusals for one requirement log one line, with the requirement,
/// and count two; a refusal for another requirement logs its own line.
#[test]
fn ok_the_first_refusal_of_each_requirement_is_logged_once() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let slots: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
    let group = || {
        refused_io(rustls::Error::PeerIncompatible(
            rustls::PeerIncompatible::NoKxGroupsInCommon,
        ))
    };
    let log = logged(|| {
        super::count_refused_in(&slots, Profile::Cnsa2, &group());
        super::count_refused_in(&slots, Profile::Cnsa2, &group());
        super::count_refused_in(
            &slots,
            Profile::Cnsa2,
            &refused_io(rustls::Error::AlertReceived(
                rustls::AlertDescription::ProtocolVersion,
            )),
        );
    });
    assert_eq!(
        log.matches(NEEDS_GROUP).count(),
        1,
        "one line for the group: {log}"
    );
    assert_eq!(
        log.matches(NEEDS_TLS13).count(),
        1,
        "one for TLS 1.3: {log}"
    );
    let counted: Vec<u64> = slots.iter().map(|s| s.load(Ordering::Relaxed)).collect();
    assert_eq!(counted, [1, 0, 2, 0, 0], "TLS 1.3 once, the group twice");
}

/// Under `hybrid` a refusal names no requirement: nothing is logged or
/// counted.
#[test]
fn edge_a_hybrid_refusal_is_neither_logged_nor_counted() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let slots: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
    let log = logged(|| {
        super::count_refused_in(
            &slots,
            Profile::Hybrid,
            &refused_io(rustls::Error::PeerIncompatible(
                rustls::PeerIncompatible::NoKxGroupsInCommon,
            )),
        );
    });
    assert!(log.is_empty(), "{log}");
    assert!(
        slots.iter().all(|s| s.load(Ordering::Relaxed) == 0),
        "nothing is counted under hybrid"
    );
}

// ---- The running listener, over TCP ----

/// A `cnsa2` listener serving `/` on the loopback address: its port, and
/// the sender that stops it when dropped.
async fn running(pki: &Pki) -> (u16, tokio::sync::oneshot::Sender<()>) {
    running_of(pki, Profile::Cnsa2).await
}

/// A listener of `profile` serving `/` on the loopback address.
async fn running_of(pki: &Pki, profile: Profile) -> (u16, tokio::sync::oneshot::Sender<()>) {
    let tls = listener_of(pki, profile).expect("the listener");
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let port = tcp.local_addr().expect("the address").port();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let app = axum::Router::new().route("/", axum::routing::get(|| async { "cnsa2" }));
    tokio::spawn(crate::api::serve(tcp, tls, app, async {
        let _ = stopped.await;
    }));
    (port, stop)
}

/// A TLS connection to `port` with `config`, its handshake done.
async fn connect(
    port: u16,
    config: Arc<ClientConfig>,
) -> std::io::Result<tokio_rustls::client::TlsStream<tokio::net::TcpStream>> {
    let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
    let name = rustls::pki_types::ServerName::try_from("localhost").expect("a name");
    tokio_rustls::TlsConnector::from(config)
        .connect(name, tcp)
        .await
}

/// The real listener, over TCP: the wire values 0x0202 and 0x1302.
#[tokio::test]
async fn ok_the_running_listener_agrees_0x0202_and_0x1302() {
    let pki = mldsa87();
    let (port, _stop) = running(&pki).await;
    let before = super::agreed_counts().mlkem1024;
    let stream = connect(port, cnsa2_client(&pki))
        .await
        .expect("a handshake");
    let conn = stream.get_ref().1;
    assert_eq!(
        conn.negotiated_key_exchange_group()
            .map(|g| u16::from(g.name())),
        Some(0x0202),
        "ML-KEM-1024 on the wire"
    );
    assert_eq!(
        conn.negotiated_cipher_suite().map(|s| u16::from(s.suite())),
        Some(0x1302),
        "TLS_AES_256_GCM_SHA384 on the wire"
    );
    assert_eq!(
        conn.protocol_version(),
        Some(ProtocolVersion::TLSv1_3),
        "the connection is TLS 1.3"
    );
    // An answer means the listener finished its side of the handshake,
    // which is where it counts the group.
    let mut stream = stream;
    let answer = {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .expect("the request");
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer).await;
        String::from_utf8_lossy(&answer).into_owned()
    };
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.ends_with("cnsa2"), "{answer}");
    let counted = super::agreed_counts().mlkem1024;
    assert!(
        counted > before,
        "the listener counted ML-KEM-1024 from {before}"
    );
}

#[tokio::test]
async fn refuses_a_classical_client_on_the_running_listener() {
    let pki = mldsa87();
    let (port, _stop) = running(&pki).await;
    let classical = peer_client(
        &pki,
        &[kx_group::X25519, kx_group::SECP256R1],
        aws_lc_rs::DEFAULT_CIPHER_SUITES,
        every_signature(),
        BOTH,
    );
    let refused = connect(port, classical).await;
    assert!(refused.is_err(), "the listener refuses X25519");
}

#[tokio::test]
async fn refuses_a_hybrid_client_on_the_running_listener() {
    let pki = mldsa87();
    let (port, _stop) = running(&pki).await;
    let hybrid = peer_client(
        &pki,
        &[kx_group::X25519MLKEM768],
        aws_lc_rs::DEFAULT_CIPHER_SUITES,
        every_signature(),
        BOTH,
    );
    assert!(
        connect(port, hybrid).await.is_err(),
        "the listener refuses X25519MLKEM768"
    );
}

// ---- The reqwest clients (MCP stdio proxy, TUI), in a process of their own ----

/// The test [`reqwest_under_cnsa2`] runs in a child process: reqwest takes
/// the process default provider, which this test binary has already set to
/// the hybrid profile's.
const CNSA2_CHILD: &str = "tls::cnsa2_tests::child_reqwest_under_cnsa2";
/// The variable that tells that child to run; unset, it does nothing.
const CNSA2_CHILD_RUNS: &str = "VCON_TEST_CNSA2_CHILD";

/// What the child saw: the status from a `cnsa2` listener, the profile of
/// the process default, and the requirement named for a hybrid listener.
fn reqwest_under_cnsa2() -> String {
    let out = std::process::Command::new(std::env::current_exe().expect("this test's own path"))
        .args([CNSA2_CHILD, "--exact", "--nocapture", "--test-threads=1"])
        .env(CNSA2_CHILD_RUNS, "1")
        .output()
        .expect("the child runs");
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "the child failed: {:?}; stdout {said:?}; stderr {:?}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    said.lines()
        .find_map(|l| {
            l.find("cnsa2-run ")
                .map(|at| l[at + "cnsa2-run ".len()..].to_owned())
        })
        .unwrap_or_else(|| panic!("the child said no cnsa2-run line: {said:?}"))
}

#[test]
fn ok_the_reqwest_clients_under_cnsa2_meet_a_cnsa2_listener_and_refuse_a_hybrid_one() {
    let line = reqwest_under_cnsa2();
    assert!(
        line.contains("status=200"),
        "the cnsa2 listener answered: {line}"
    );
    assert!(
        line.contains("installed=Some(Cnsa2)"),
        "the process default: {line}"
    );
    assert!(line.contains("hybrid=refused"), "no fallback: {line}");
    assert!(
        line.contains("requirement=CNSA 2.0"),
        "the refusal names it: {line}"
    );
}

#[test]
fn refuses_a_hybrid_server_from_the_mcp_proxy_naming_the_requirement() {
    // `vcon-server mcp` reaches the server through rmcp, whose errors do
    // not carry reqwest's as their source: the refusal must still name
    // what the server lacked.
    let line = reqwest_under_cnsa2();
    assert!(
        line.contains(&format!("mcp_requirement={NEEDS_ALL}")),
        "the mcp refusal names the requirement: {line}"
    );
}

/// The child of [`reqwest_under_cnsa2`]: the client `vcon-server mcp` and
/// `vcon-server tui` build (`stdio::https_client`) under `cnsa2` asks a
/// `cnsa2` listener and a `hybrid` one, `vcon-server mcp` itself asks the
/// `hybrid` one, and it prints what each did. Without [`CNSA2_CHILD_RUNS`]
/// it does nothing.
#[test]
fn child_reqwest_under_cnsa2() {
    if std::env::var_os(CNSA2_CHILD_RUNS).is_none() {
        return;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        let pki = mldsa87();
        let (port, _stop) = running(&pki).await;
        let client = crate::mcp::stdio::https_client(Some(&pki.ca_file), Profile::Cnsa2)
            .expect("the cnsa2 client");
        let status = client
            .get(format!("https://localhost:{port}/"))
            .send()
            .await
            .map(|r| r.status().as_u16())
            .expect("an answer");
        let hybrid = Pki::new();
        let (hybrid_port, _stop_hybrid) = running_of(&hybrid, Profile::Hybrid).await;
        let client = crate::mcp::stdio::https_client(Some(&hybrid.ca_file), Profile::Cnsa2)
            .expect("the cnsa2 client");
        let refused = client
            .get(format!("https://localhost:{hybrid_port}/"))
            .send()
            .await
            .expect_err("no handshake with a hybrid listener");
        let requirement = super::rustls_cause(&refused)
            .and_then(|e| Profile::Cnsa2.requirement(e))
            .unwrap_or("none");
        let dir = tempfile::tempdir().expect("temp dir");
        let token_file = dir.path().join("agent.token");
        std::fs::write(&token_file, "vcon_test_token\n").expect("the key file");
        std::fs::set_permissions(
            &token_file,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
        )
        .expect("mode 0600");
        let mcp = crate::mcp::stdio::stdio(&crate::mcp::stdio::ClientConfig {
            url: format!("https://localhost:{hybrid_port}/mcp"),
            key_file: token_file,
            ca: Some(hybrid.ca_file.clone()),
            tls_profile: Profile::Cnsa2,
        })
        .await
        .expect_err("no handshake with a hybrid listener")
        .to_string();
        let mcp_requirement = [
            NEEDS_GROUP,
            NEEDS_SUITE,
            NEEDS_TLS13,
            NEEDS_SIGNATURE,
            NEEDS_ALL,
        ]
        .into_iter()
        .find(|needs| mcp.ends_with(needs))
        .unwrap_or("none");
        println!(
            "cnsa2-run status={status} installed={:?} hybrid=refused requirement={requirement} \
             mcp_requirement={mcp_requirement}",
            super::installed()
        );
    });
}

#[test]
fn refuses_a_second_profile_in_one_process() {
    // This binary's reqwest tests install the hybrid profile; once any
    // default is installed, another profile's cannot replace it.
    let _ = super::install_default(Profile::Hybrid);
    assert!(
        !super::install_default(Profile::Cnsa2),
        "the default stays hybrid"
    );
    let refused = crate::mcp::stdio::https_client(None, Profile::Cnsa2).expect_err("refused");
    assert!(refused.to_string().contains("cnsa2"), "{refused}");
}

// ---- Certificates made by OpenSSL 3.5 ----

/// The directory of the committed chains (scripts/make-cnsa2-fixtures.sh).
fn fixtures(tool: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/cnsa2")
        .join(tool)
}

/// A file of a committed chain.
fn fixture(tool: &str, name: &str) -> Vec<u8> {
    let path = fixtures(tool).join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The roots of a committed chain's CA.
fn fixture_roots(tool: &str) -> rustls::RootCertStore {
    use rustls::pki_types::pem::PemObject;
    let mut roots = rustls::RootCertStore::empty();
    for cert in rustls::pki_types::CertificateDer::pem_slice_iter(&fixture(tool, "ca.pem")) {
        roots.add(cert.expect("PEM")).expect("a root");
    }
    roots
}

/// The listener of a committed chain's server certificate and key.
fn fixture_listener(tool: &str) -> Result<Arc<ServerConfig>, crate::api::TlsError> {
    let dir = fixtures(tool);
    let key = tempfile::tempdir().expect("a directory");
    let key_file = key.path().join("server.key");
    std::fs::write(&key_file, fixture(tool, "server.key")).expect("the key");
    std::fs::set_permissions(
        &key_file,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
    )
    .expect("mode 0600");
    crate::api::tls_config_named(
        &dir.join("server.pem"),
        &key_file,
        "tls.key",
        Profile::Cnsa2,
    )
}

/// A `cnsa2` client of a committed chain, with its client certificate.
fn fixture_client(tool: &str) -> Arc<ClientConfig> {
    use rustls::pki_types::pem::PemObject;
    let chain: Vec<_> =
        rustls::pki_types::CertificateDer::pem_slice_iter(&fixture(tool, "client.pem"))
            .collect::<Result<_, _>>()
            .expect("the client chain");
    let key = rustls::pki_types::PrivateKeyDer::from_pem_slice(&fixture(tool, "client.key"))
        .expect("the client key");
    Profile::Cnsa2
        .check_identity(&chain, &key)
        .expect("an ML-DSA-87 client identity");
    Arc::new(
        Profile::Cnsa2
            .client_builder()
            .expect("the builder")
            .with_root_certificates(fixture_roots(tool))
            .with_client_auth_cert(chain, key)
            .expect("the client certificate"),
    )
}

/// The `cnsa2` listener's configuration of a committed chain, asking for
/// the client's certificate and verifying it with ML-DSA-87 only.
fn fixture_mutual(tool: &str) -> Arc<ServerConfig> {
    use rustls::pki_types::pem::PemObject;
    let chain: Vec<_> =
        rustls::pki_types::CertificateDer::pem_slice_iter(&fixture(tool, "server.pem"))
            .collect::<Result<_, _>>()
            .expect("the server chain");
    let key = rustls::pki_types::PrivateKeyDer::from_pem_slice(&fixture(tool, "server.key"))
        .expect("the server key");
    let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
        Arc::new(fixture_roots(tool)),
        Profile::Cnsa2.provider(),
    )
    .build()
    .expect("the client verifier");
    Arc::new(
        ServerConfig::builder_with_provider(Profile::Cnsa2.provider())
            .with_protocol_versions(Profile::Cnsa2.versions())
            .expect("versions")
            .with_client_cert_verifier(verifier)
            .with_single_cert(chain, key)
            .expect("the server certificate"),
    )
}

#[test]
fn ok_openssl_35_chains_serve_the_cnsa2_listener() {
    let listener = fixture_listener("openssl").expect("the listener takes OpenSSL's chain");
    let client = Arc::new(
        Profile::Cnsa2
            .client_builder()
            .expect("the builder")
            .with_root_certificates(fixture_roots("openssl"))
            .with_no_client_auth(),
    );
    assert_cnsa2(&handshake_or_refused(listener, client));
}

#[test]
fn ok_openssl_35_client_chain_is_verified_under_cnsa2() {
    assert_cnsa2(&handshake_or_refused(
        fixture_mutual("openssl"),
        fixture_client("openssl"),
    ));
}

// ---- Certificates made by wolfCLU 0.2.0 (keys by OpenSSL 3.5) ----

#[test]
fn ok_wolfclu_chains_serve_the_cnsa2_listener() {
    let listener = fixture_listener("wolfclu").expect("the listener takes wolfCLU's chain");
    let client = Arc::new(
        Profile::Cnsa2
            .client_builder()
            .expect("the builder")
            .with_root_certificates(fixture_roots("wolfclu"))
            .with_no_client_auth(),
    );
    assert_cnsa2(&handshake_or_refused(listener, client));
}

#[test]
fn ok_wolfclu_client_chain_is_verified_under_cnsa2() {
    assert_cnsa2(&handshake_or_refused(
        fixture_mutual("wolfclu"),
        fixture_client("wolfclu"),
    ));
}

/// Whether the X.509 certificate `cert` (DER) has basicConstraints with
/// cA TRUE (RFC 5280, the section on basic constraints). None when it cannot be read that far.
fn is_ca(cert: &[u8]) -> Option<bool> {
    const SEQUENCE: u8 = 0x30;
    const EXTENSIONS: u8 = 0xa3;
    const OID: u8 = 0x06;
    const BOOLEAN: u8 = 0x01;
    const OCTETS: u8 = 0x04;
    /// id-ce-basicConstraints, 2.5.29.19.
    const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
    let (SEQUENCE, cert, _) = super::der_tlv(cert)? else {
        return None;
    };
    let (SEQUENCE, mut tbs, _) = super::der_tlv(cert)? else {
        return None;
    };
    // The fields of tbsCertificate, to [3] extensions; no extensions is
    // not a CA.
    let extensions = loop {
        let Some((tag, contents, rest)) = super::der_tlv(tbs) else {
            return Some(false);
        };
        if tag == EXTENSIONS {
            break contents;
        }
        tbs = rest;
    };
    let (SEQUENCE, mut list, _) = super::der_tlv(extensions)? else {
        return None;
    };
    while let Some((SEQUENCE, extension, rest)) = super::der_tlv(list) {
        list = rest;
        let (OID, oid, mut fields) = super::der_tlv(extension)? else {
            return None;
        };
        if oid != BASIC_CONSTRAINTS {
            continue;
        }
        // critical BOOLEAN DEFAULT FALSE, then extnValue OCTET STRING.
        if let Some((BOOLEAN, _, rest)) = super::der_tlv(fields) {
            fields = rest;
        }
        let (OCTETS, value, _) = super::der_tlv(fields)? else {
            return None;
        };
        let (SEQUENCE, constraints, _) = super::der_tlv(value)? else {
            return None;
        };
        // cA BOOLEAN DEFAULT FALSE: absent, or a TRUE of 0xff.
        return Some(matches!(
            super::der_tlv(constraints),
            Some((BOOLEAN, [0xff], _))
        ));
    }
    Some(false)
}

#[test]
fn edge_the_ca_reader_tells_a_ca_from_a_leaf() {
    let pki = Pki::of(&[ML_DSA_87, ML_DSA_87, ML_DSA_87]);
    let chain = pki.chain();
    assert_eq!(chain.len(), 2, "the leaf and the intermediate");
    assert_eq!(is_ca(chain[0].as_ref()), Some(false), "the leaf");
    assert_eq!(is_ca(chain[1].as_ref()), Some(true), "the intermediate");
}

/// rustls-webpki does not read a trust anchor's basicConstraints, so a CA
/// certificate a tool wrote as CA:FALSE would still pass a handshake; this
/// reads it. wolfCLU 0.2.0 writes CA:FALSE for "CA:TRUE,pathlen:0".
#[test]
fn edge_each_tools_ca_certificate_says_ca_true() {
    use rustls::pki_types::pem::PemObject;
    for tool in ["openssl", "wolfclu"] {
        for cert in rustls::pki_types::CertificateDer::pem_slice_iter(&fixture(tool, "ca.pem")) {
            let cert = cert.expect("PEM");
            assert_eq!(is_ca(cert.as_ref()), Some(true), "{tool} ca.pem is a CA");
        }
        for leaf in ["server.pem", "client.pem"] {
            let cert = rustls::pki_types::CertificateDer::pem_slice_iter(&fixture(tool, leaf))
                .next()
                .expect("a certificate")
                .expect("PEM");
            assert_eq!(is_ca(cert.as_ref()), Some(false), "{tool} {leaf} is not");
        }
    }
}

/// Every certificate each tool made, its CA's too, is ML-DSA-87 by the
/// profile's own identity rule.
#[test]
fn edge_every_committed_certificate_is_ml_dsa_87_throughout() {
    use rustls::pki_types::pem::PemObject;
    for tool in ["openssl", "wolfclu"] {
        for (pem_name, key_name) in [("server.pem", "server.key"), ("client.pem", "client.key")] {
            let mut chain: Vec<_> =
                rustls::pki_types::CertificateDer::pem_slice_iter(&fixture(tool, pem_name))
                    .collect::<Result<_, _>>()
                    .expect("the chain");
            chain.extend(
                rustls::pki_types::CertificateDer::pem_slice_iter(&fixture(tool, "ca.pem"))
                    .collect::<Result<Vec<_>, _>>()
                    .expect("the CA"),
            );
            let key = rustls::pki_types::PrivateKeyDer::from_pem_slice(&fixture(tool, key_name))
                .expect("the key");
            let held = Profile::Cnsa2.check_identity(&chain, &key);
            assert!(held.is_ok(), "{tool} {pem_name} is ML-DSA-87 throughout");
        }
    }
}
