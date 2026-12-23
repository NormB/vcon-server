// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The TLS profiles, and the crypto provider each builds: every connection
//! the server makes or accepts that can take a provider is built on
//! [`Profile::provider`].
//!
//! Three profiles, chosen with `[tls] profile` (the client file's
//! `tls_profile`, `vcon-scale --tls-profile`):
//!
//! - `hybrid`, the default: AWS-LC with the key-exchange groups named here,
//!   in this order: X25519MLKEM768 (the hybrid of X25519 and ML-KEM-768),
//!   then X25519, secp256r1 and secp384r1; AWS-LC's cipher suites and
//!   signature algorithms; TLS 1.3 and 1.2. The order is written out rather
//!   than taken from rustls's defaults, because those depend on the rustls
//!   cargo feature `prefer-post-quantum`: without it the hybrid group moves
//!   to last place, and every client would quietly stop preferring it.
//! - `approved`, the coming default: `hybrid` without the two algorithms no
//!   NIST standard approves, plain X25519 and ChaCha20-Poly1305. What is
//!   left is X25519MLKEM768, secp256r1 and secp384r1, with AES-GCM alone.
//!   Until it is the default, `tls::unapproved` names each peer that a
//!   connection used one of the two with.
//! - `cnsa2`, the profile of draft-becker-cnsa2-tls-profile-06: TLS 1.3
//!   only, the cipher suite TLS_AES_256_GCM_SHA384 only, the key-exchange
//!   group ML-KEM-1024 only, and ML-DSA-87 only, for the certificates a peer
//!   presents, for the handshake signatures it makes, and for this end's
//!   own certificate and key. There is no fallback: a peer without all four
//!   is refused, and the refusal names the requirement it failed.
//!
//! Who uses it:
//!
//! - the API and operator listeners ([`crate::api::tls_config_named`]);
//! - the PostgreSQL catalog client (`backend::postgres::connect`), the
//!   client of a transit engine (`key_wrap::transit`) and the one that
//!   fetches a vCon's files ([`crate::fetch`]), through
//!   [`Profile::client_builder`]; under `cnsa2` a catalog in PostgreSQL is
//!   refused ([`Profile::refuse_postgres_catalog`]);
//! - the reqwest clients (the MCP stdio proxy, the TUI, `vcon-scale`),
//!   through the process default that [`install_default`] sets: reqwest 0.13
//!   takes its provider from there.
//!
//! The S3 client cannot take one: the AWS SDK's `CryptoMode::Custom` needs
//! the `aws_sdk_unstable` cfg. It keeps `CryptoMode::AwsLc`, whose provider
//! is rustls's AWS-LC default; a test holds that it prefers the hybrid group.
//! Under `approved` it still offers plain X25519 and ChaCha20-Poly1305.
//! aws-config's HTTPS credential requests (STS; this build has no SSO
//! provider), made only for the S3
//! client, run on that provider too. So the `cnsa2` profile refuses a
//! configuration that reaches S3 ([`Profile::refuse_s3`]), and a catalog in
//! PostgreSQL, which needs S3 ([`Profile::refuse_postgres_catalog`]),
//! rather than let those clients agree on less.
//!
//! A new TLS client or listener (a KMS backend, an ACME client, a webhook)
//! takes [`Profile::provider`] and gets a negotiated-group test of its own.

use std::sync::Arc;

use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, SignatureVerificationAlgorithm};
use rustls::{ClientConfig, NamedGroup, ServerConfig, SignatureScheme, SupportedProtocolVersion};

use crate::crypto::tls::{cipher_suite, default_provider, kx_group};

pub(crate) mod unapproved;

/// Which algorithms every TLS connection of the process may use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Profile {
    /// X25519MLKEM768 first, then the classical groups; TLS 1.3 and 1.2.
    #[default]
    Hybrid,
    /// X25519MLKEM768 first, then secp256r1 and secp384r1, with AES-GCM
    /// alone; TLS 1.3 and 1.2. The coming default.
    Approved,
    /// CNSA 2.0: TLS 1.3, TLS_AES_256_GCM_SHA384, ML-KEM-1024 and ML-DSA-87
    /// only, with no fallback.
    Cnsa2,
}

/// What a refusal under the `approved` profile names: the cipher suite.
pub const NEEDS_APPROVED_SUITE: &str =
    "tls.profile = \"approved\" requires a cipher suite with AES-GCM";
/// What a refusal under the `approved` profile names: the key exchange.
pub const NEEDS_APPROVED_GROUP: &str = "tls.profile = \"approved\" requires the key-exchange \
     group X25519MLKEM768, secp256r1 or secp384r1";
/// What a refusal under the `approved` profile names when the peer ended
/// the handshake without saying which of the two it lacked.
pub const NEEDS_APPROVED: &str = "tls.profile = \"approved\" requires AES-GCM and one of \
     X25519MLKEM768, secp256r1 and secp384r1, and the peer refused the handshake";
/// What a refusal under the `cnsa2` profile names: TLS 1.3.
pub const NEEDS_TLS13: &str = "CNSA 2.0 requires TLS 1.3";
/// What a refusal under the `cnsa2` profile names: the cipher suite.
pub const NEEDS_SUITE: &str = "CNSA 2.0 requires the cipher suite TLS_AES_256_GCM_SHA384 (0x1302)";
/// What a refusal under the `cnsa2` profile names: the key exchange.
pub const NEEDS_GROUP: &str = "CNSA 2.0 requires the key-exchange group ML-KEM-1024 (0x0202)";
/// What a refusal under the `cnsa2` profile names: the signatures.
pub const NEEDS_SIGNATURE: &str =
    "CNSA 2.0 requires ML-DSA-87 (0x0906) for every certificate, key and handshake signature";
/// What a refusal under the `cnsa2` profile names when the peer ended the
/// handshake without saying which requirement it lacked.
pub const NEEDS_ALL: &str = "CNSA 2.0 requires TLS 1.3, TLS_AES_256_GCM_SHA384, ML-KEM-1024 \
     and ML-DSA-87, and the peer refused the handshake";

impl Profile {
    /// Every profile, the default first.
    pub const ALL: [Profile; 3] = [Profile::Hybrid, Profile::Approved, Profile::Cnsa2];

    /// The profile's name in the configuration.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Profile::Hybrid => "hybrid",
            Profile::Approved => "approved",
            Profile::Cnsa2 => "cnsa2",
        }
    }

    /// The profile named `text`.
    ///
    /// # Errors
    ///
    /// The text of the refusal, which names the profiles there are.
    pub fn parse(text: &str) -> Result<Self, String> {
        Profile::ALL
            .into_iter()
            .find(|p| p.name() == text)
            .ok_or_else(|| format!("{text:?} is not \"hybrid\", \"approved\" or \"cnsa2\""))
    }

    /// The provider every connection of this profile is built on.
    #[must_use]
    pub fn provider(self) -> Arc<CryptoProvider> {
        match self {
            Profile::Hybrid => Arc::new(CryptoProvider {
                kx_groups: vec![
                    kx_group::X25519MLKEM768,
                    kx_group::X25519,
                    kx_group::SECP256R1,
                    kx_group::SECP384R1,
                ],
                ..default_provider()
            }),
            // Written out, so that a suite or group a later AWS-LC adds is
            // not taken before someone has looked for its standard.
            Profile::Approved => Arc::new(CryptoProvider {
                cipher_suites: vec![
                    cipher_suite::TLS13_AES_256_GCM_SHA384,
                    cipher_suite::TLS13_AES_128_GCM_SHA256,
                    cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
                    cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
                    cipher_suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
                    cipher_suite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
                ],
                kx_groups: vec![
                    kx_group::X25519MLKEM768,
                    kx_group::SECP256R1,
                    kx_group::SECP384R1,
                ],
                ..default_provider()
            }),
            // Each list holds one item, so there is nothing to fall back
            // to: a peer without it has no handshake.
            Profile::Cnsa2 => Arc::new(CryptoProvider {
                cipher_suites: vec![cipher_suite::TLS13_AES_256_GCM_SHA384],
                kx_groups: vec![kx_group::MLKEM1024],
                signature_verification_algorithms: verifying_only(SignatureScheme::ML_DSA_87),
                key_provider: &MlDsa87Keys,
                ..default_provider()
            }),
        }
    }

    /// The protocol versions this profile allows.
    #[must_use]
    pub fn versions(self) -> &'static [&'static SupportedProtocolVersion] {
        /// TLS 1.3 alone.
        static TLS13: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13];
        match self {
            Profile::Hybrid | Profile::Approved => rustls::DEFAULT_VERSIONS,
            Profile::Cnsa2 => TLS13,
        }
    }

    /// The profile whose provider `provider` is, by its key-exchange
    /// groups, cipher suites and signature algorithms; None for any other.
    #[must_use]
    pub fn of(provider: &CryptoProvider) -> Option<Profile> {
        Profile::ALL
            .into_iter()
            .find(|p| same_algorithms(&p.provider(), provider))
    }

    /// Whether this profile lets a certificate chain and its key be used
    /// as this end's identity.
    ///
    /// # Errors
    ///
    /// Under `cnsa2`, the requirement the chain or key fails and what it is
    /// instead.
    pub fn check_identity(
        self,
        chain: &[CertificateDer<'_>],
        key: &PrivateKeyDer<'_>,
    ) -> Result<(), String> {
        if self != Profile::Cnsa2 {
            return Ok(());
        }
        if chain.is_empty() {
            return Err(format!(
                "{NEEDS_SIGNATURE}; the certificate chain holds no certificate"
            ));
        }
        for (at, cert) in chain.iter().enumerate() {
            let n = at + 1;
            let which = if at == 0 { " (the leaf)" } else { "" };
            let Some((signed, key)) = certificate_algorithms(cert) else {
                return Err(format!(
                    "{NEEDS_SIGNATURE}; certificate {n} of the chain{which} cannot be read as X.509"
                ));
            };
            if signed != ML_DSA_87_ID.as_ref() {
                return Err(format!(
                    "{NEEDS_SIGNATURE}; certificate {n} of the chain{which} is signed with {}",
                    algorithm_name(signed)
                ));
            }
            if key != ML_DSA_87_ID.as_ref() {
                return Err(format!(
                    "{NEEDS_SIGNATURE}; certificate {n} of the chain{which} has a key of {}",
                    algorithm_name(key)
                ));
            }
        }
        let loaded = default_provider()
            .key_provider
            .load_private_key(key.clone_key())
            .map_err(|e| format!("{NEEDS_SIGNATURE}; the private key cannot be read: {e}"))?;
        key_is_ml_dsa_87(loaded.as_ref())
    }

    /// Whether this profile allows a configuration that reaches S3 through
    /// the table `table` (`storage.s3` or `export.s3`).
    ///
    /// # Errors
    ///
    /// Under `cnsa2`, the refusal: the S3 client, and the AWS SDK's
    /// credential requests made for it, cannot be held to it.
    pub fn refuse_s3(self, table: &str) -> Result<(), String> {
        let instead = if table == "export.s3" {
            "export to a directory instead"
        } else {
            "keep the objects in the data directory"
        };
        match self {
            Profile::Hybrid | Profile::Approved => Ok(()),
            Profile::Cnsa2 => Err(format!(
                "tls.profile = \"cnsa2\" cannot be used with [{table}]: the S3 client, and the \
                 AWS SDK's HTTPS credential requests (STS) \
                 made for it, run on the AWS SDK's own TLS settings, which cannot be held to \
                 TLS 1.3, TLS_AES_256_GCM_SHA384, ML-KEM-1024 and ML-DSA-87; {instead}, or \
                 use tls.profile = \"hybrid\""
            )),
        }
    }

    /// Whether this profile allows a catalog in PostgreSQL. Such a catalog
    /// needs its objects in S3, which `cnsa2` refuses ([`Profile::refuse_s3`]);
    /// this refusal names the catalog, so that an operator who takes S3
    /// away is not then told that the catalog needs it.
    ///
    /// # Errors
    ///
    /// Under `cnsa2`, the refusal.
    pub fn refuse_postgres_catalog(self) -> Result<(), String> {
        match self {
            Profile::Hybrid | Profile::Approved => Ok(()),
            Profile::Cnsa2 => Err(
                "tls.profile = \"cnsa2\" cannot be used with catalog.backend = \"postgres\": a \
                 catalog in PostgreSQL needs its objects in S3 (storage.objects = \"s3\"), and \
                 the S3 client cannot be held to TLS 1.3, TLS_AES_256_GCM_SHA384, ML-KEM-1024 \
                 and ML-DSA-87; keep the catalog in the data directory (catalog.backend = \
                 \"local\"), or use tls.profile = \"hybrid\""
                    .to_owned(),
            ),
        }
    }

    /// A listener's configuration of this profile for the chain and key.
    ///
    /// # Errors
    ///
    /// [`Refusal::Profile`] for an identity the profile does not allow
    /// ([`Profile::check_identity`]), [`Refusal::Rustls`] for one rustls
    /// refuses, for instance a key that is not the certificate's.
    pub fn server_config(
        self,
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<ServerConfig, Refusal> {
        self.check_identity(&chain, &key)
            .map_err(Refusal::Profile)?;
        ServerConfig::builder_with_provider(self.provider())
            .with_protocol_versions(self.versions())
            .map_err(Refusal::Rustls)?
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .map_err(Refusal::Rustls)
    }

    /// A client configuration of this profile, before its trust anchors.
    ///
    /// # Errors
    ///
    /// rustls's, for a provider with no cipher suite for the versions.
    pub fn client_builder(
        self,
    ) -> Result<rustls::ConfigBuilder<ClientConfig, rustls::WantsVerifier>, rustls::Error> {
        ClientConfig::builder_with_provider(self.provider()).with_protocol_versions(self.versions())
    }

    /// The requirement of this profile that `error` shows the peer, or this
    /// end's own identity, failed; None under `hybrid`, and for an error
    /// that shows none.
    #[must_use]
    pub fn requirement(self, error: &rustls::Error) -> Option<&'static str> {
        use rustls::{
            AlertDescription as Alert, CertificateError as Cert, Error, PeerIncompatible as Peer,
            PeerMisbehaved as Misbehaved,
        };
        match self {
            Profile::Hybrid => return None,
            Profile::Approved => {
                return Some(match error {
                    Error::PeerIncompatible(Peer::NoKxGroupsInCommon)
                    | Error::PeerMisbehaved(Misbehaved::SelectedUnofferedKxGroup) => {
                        NEEDS_APPROVED_GROUP
                    }
                    Error::PeerIncompatible(Peer::NoCipherSuitesInCommon)
                    | Error::PeerMisbehaved(Misbehaved::SelectedUnofferedCipherSuite) => {
                        NEEDS_APPROVED_SUITE
                    }
                    Error::AlertReceived(Alert::HandshakeFailure) => NEEDS_APPROVED,
                    _ => return None,
                });
            }
            Profile::Cnsa2 => {}
        }
        Some(match error {
            Error::PeerIncompatible(
                Peer::NoKxGroupsInCommon
                | Peer::KeyShareExtensionRequired
                | Peer::NamedGroupsExtensionRequired,
            )
            | Error::PeerMisbehaved(Misbehaved::SelectedUnofferedKxGroup) => NEEDS_GROUP,
            Error::PeerIncompatible(Peer::NoCipherSuitesInCommon)
            | Error::PeerMisbehaved(Misbehaved::SelectedUnofferedCipherSuite) => NEEDS_SUITE,
            Error::PeerIncompatible(
                Peer::SupportedVersionsExtensionRequired
                | Peer::Tls12NotOffered
                | Peer::Tls12NotOfferedOrEnabled
                | Peer::ServerTlsVersionIsDisabledByOurConfig
                | Peer::ServerDoesNotSupportTls12Or13,
            )
            | Error::AlertReceived(Alert::ProtocolVersion) => NEEDS_TLS13,
            Error::PeerIncompatible(
                Peer::NoSignatureSchemesInCommon
                | Peer::SignatureAlgorithmsExtensionRequired
                | Peer::NoCertificateRequestSignatureSchemesInCommon,
            )
            | Error::InvalidCertificate(
                Cert::UnsupportedSignatureAlgorithmContext { .. }
                | Cert::UnsupportedSignatureAlgorithmForPublicKeyContext { .. },
            )
            | Error::PeerMisbehaved(Misbehaved::SignedHandshakeWithUnadvertisedSigScheme) => {
                NEEDS_SIGNATURE
            }
            Error::General(text) if text.starts_with(NEEDS_SIGNATURE) => NEEDS_SIGNATURE,
            Error::AlertReceived(Alert::HandshakeFailure | Alert::InsufficientSecurity) => {
                NEEDS_ALL
            }
            _ => return None,
        })
    }

    /// `error`, with the requirement of this profile it shows a peer
    /// failed, when it shows one.
    #[must_use]
    pub fn explain(self, error: &rustls::Error) -> String {
        match self.requirement(error) {
            Some(needs) => format!("{error}: {needs}"),
            None => error.to_string(),
        }
    }
}

/// The PEM file in `path`, once each certificate in it has been parsed
/// and taken as a trust anchor; at least one must be there. A client's TLS
/// layer may panic on a file that fails either step, so it is refused
/// here, naming `<table>.ca_file`. The S3 client, the PostgreSQL catalog
/// and a transit engine's client read their `ca_file` with it.
///
/// # Errors
///
/// The text of why the file was refused.
pub(crate) fn read_ca(path: &std::path::Path, table: &str) -> Result<Vec<u8>, String> {
    use rustls::pki_types::CertificateDer;
    use rustls::pki_types::pem::PemObject;

    let refused = |why: &str| format!("{table}.ca_file {}: {why}", path.display());
    let pem = std::fs::read(path).map_err(|e| refused(&e.to_string()))?;
    let mut roots = rustls::RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(&pem) {
        let cert = cert.map_err(|e| refused(&format!("not PEM: {e}")))?;
        roots
            .add(cert)
            .map_err(|e| refused(&format!("a certificate cannot be trusted: {e}")))?;
    }
    if roots.is_empty() {
        return Err(refused("the file holds no certificate"));
    }
    Ok(pem)
}

/// The rustls error among `e` and its causes; None when there is none. A
/// failed handshake arrives as an I/O error that holds an I/O error that
/// holds it, and `source` does not look inside one, so each cause's I/O
/// errors are opened too.
pub(crate) fn rustls_cause<'a>(
    e: &'a (dyn std::error::Error + 'static),
) -> Option<&'a rustls::Error> {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(outer) = cause {
        let mut at = outer;
        loop {
            if let Some(found) = at.downcast_ref::<rustls::Error>() {
                return Some(found);
            }
            match at
                .downcast_ref::<std::io::Error>()
                .and_then(|io| io.get_ref())
            {
                Some(inner) => at = inner,
                None => break,
            }
        }
        cause = outer.source();
    }
    None
}

/// The profile of the process default provider, which the reqwest clients
/// take; None when none is installed or it is no profile's.
#[must_use]
pub fn installed() -> Option<Profile> {
    CryptoProvider::get_default().and_then(|p| Profile::of(p))
}

/// Why a configuration of a profile could not be made.
#[derive(Debug)]
#[non_exhaustive]
pub enum Refusal {
    /// The profile does not allow the identity; the text names the
    /// requirement it fails.
    Profile(String),
    /// rustls refused it.
    Rustls(rustls::Error),
}

/// ML-DSA-87's AlgorithmIdentifier (RFC 9881), as certificates and keys
/// carry it: the contents of the SEQUENCE, the OID 2.16.840.1.101.3.4.3.19
/// and no parameters.
const ML_DSA_87_ID: rustls::pki_types::AlgorithmIdentifier = rustls::pki_types::alg_id::ML_DSA_87;

/// What a refusal calls an algorithm [`algorithm_name`] does not know.
const UNNAMED: &str = "an algorithm other than ML-DSA-87";

/// The name of the algorithm whose AlgorithmIdentifier holds `id`.
fn algorithm_name(id: &[u8]) -> &'static str {
    use rustls::pki_types::alg_id;
    let known = [
        (alg_id::ML_DSA_87, "ML-DSA-87"),
        (alg_id::ML_DSA_65, "ML-DSA-65"),
        (alg_id::ML_DSA_44, "ML-DSA-44"),
        (alg_id::ECDSA_P256, "ECDSA P-256"),
        (alg_id::ECDSA_P384, "ECDSA P-384"),
        (alg_id::ECDSA_P521, "ECDSA P-521"),
        (alg_id::ECDSA_SHA256, "ECDSA with SHA-256"),
        (alg_id::ECDSA_SHA384, "ECDSA with SHA-384"),
        (alg_id::ECDSA_SHA512, "ECDSA with SHA-512"),
        (alg_id::RSA_ENCRYPTION, "RSA"),
        (alg_id::RSA_PKCS1_SHA256, "RSA PKCS#1 with SHA-256"),
        (alg_id::RSA_PKCS1_SHA384, "RSA PKCS#1 with SHA-384"),
        (alg_id::RSA_PKCS1_SHA512, "RSA PKCS#1 with SHA-512"),
        (alg_id::RSA_PSS_SHA256, "RSA-PSS with SHA-256"),
        (alg_id::RSA_PSS_SHA384, "RSA-PSS with SHA-384"),
        (alg_id::RSA_PSS_SHA512, "RSA-PSS with SHA-512"),
        (alg_id::ED25519, "Ed25519"),
        (alg_id::ED448, "Ed448"),
    ];
    known
        .iter()
        .find(|(known, _)| known.as_ref() == id)
        .map_or(UNNAMED, |(_, name)| *name)
}

/// One DER TLV at the start of `input`: its tag, its contents, and what
/// follows it. None for input that is not DER (a definite length of at
/// most four bytes, inside `input`).
fn der_tlv(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let (bytes, rest) = rest.split_at(n);
        let len = bytes
            .iter()
            .fold(0_usize, |len, b| (len << 8) | usize::from(*b));
        (len, rest)
    };
    if rest.len() < len {
        return None;
    }
    let (contents, rest) = rest.split_at(len);
    Some((tag, contents, rest))
}

/// The contents of the AlgorithmIdentifier that a SubjectPublicKeyInfo in
/// DER starts with.
fn spki_algorithm(spki: &[u8]) -> Option<&[u8]> {
    const SEQUENCE: u8 = 0x30;
    let (SEQUENCE, spki, _) = der_tlv(spki)? else {
        return None;
    };
    match der_tlv(spki)? {
        (SEQUENCE, algorithm, _) => Some(algorithm),
        _ => None,
    }
}

/// The algorithms of an X.509 certificate in DER (RFC 5280): the one it is
/// signed with (`signatureAlgorithm`), and the one of its key
/// (`subjectPublicKeyInfo.algorithm`), each as its AlgorithmIdentifier's
/// contents. None for a certificate that cannot be read so far.
fn certificate_algorithms(cert: &[u8]) -> Option<(&[u8], &[u8])> {
    const SEQUENCE: u8 = 0x30;
    const VERSION: u8 = 0xa0;
    let (SEQUENCE, cert, _) = der_tlv(cert)? else {
        return None;
    };
    let (SEQUENCE, tbs, after) = der_tlv(cert)? else {
        return None;
    };
    let (SEQUENCE, signed, _) = der_tlv(after)? else {
        return None;
    };
    // tbsCertificate: [0] version (optional), serialNumber, signature,
    // issuer, validity, subject, subjectPublicKeyInfo.
    let (tag, _, mut rest) = der_tlv(tbs)?;
    if tag == VERSION {
        (_, _, rest) = der_tlv(rest)?;
    }
    for _ in 0..4 {
        (_, _, rest) = der_tlv(rest)?;
    }
    let (SEQUENCE, _, _) = der_tlv(rest)? else {
        return None;
    };
    let key = spki_algorithm(rest)?;
    Some((signed, key))
}

/// Whether a signing key is ML-DSA-87, by its public key's algorithm.
///
/// # Errors
///
/// The requirement, and what the key is instead.
fn key_is_ml_dsa_87(key: &dyn rustls::sign::SigningKey) -> Result<(), String> {
    let spki = key.public_key();
    match spki.as_ref().and_then(|s| spki_algorithm(s.as_ref())) {
        Some(id) if id == ML_DSA_87_ID.as_ref() => Ok(()),
        other => Err(format!(
            "{NEEDS_SIGNATURE}; the private key is {}",
            other.map_or(UNNAMED, algorithm_name)
        )),
    }
}

/// The `cnsa2` profile's keys: the library's, and of those ML-DSA-87 only, so
/// this end signs its handshakes with ML-DSA-87 alone. Any other key, the
/// listeners' or a client certificate's, is refused with the requirement.
#[derive(Debug)]
struct MlDsa87Keys;

impl rustls::crypto::KeyProvider for MlDsa87Keys {
    fn load_private_key(
        &self,
        key_der: PrivateKeyDer<'static>,
    ) -> Result<Arc<dyn rustls::sign::SigningKey>, rustls::Error> {
        let key = default_provider().key_provider.load_private_key(key_der)?;
        key_is_ml_dsa_87(key.as_ref()).map_err(rustls::Error::General)?;
        Ok(key)
    }
}

/// The library's verification of the one signature scheme `scheme`, for the
/// certificates a peer presents and the handshake signature it makes; none
/// at all, so that every signature is refused, if it has none for it.
pub(crate) fn verifying_only(scheme: SignatureScheme) -> WebPkiSupportedAlgorithms {
    let mapping: &'static [(
        SignatureScheme,
        &'static [&'static dyn SignatureVerificationAlgorithm],
    )] = default_provider().signature_verification_algorithms.mapping;
    match mapping.iter().find(|(s, _)| *s == scheme) {
        Some(entry) => WebPkiSupportedAlgorithms {
            all: entry.1,
            mapping: std::slice::from_ref(entry),
        },
        None => WebPkiSupportedAlgorithms {
            all: &[],
            mapping: &[],
        },
    }
}

/// Whether two providers have the same key-exchange groups, cipher suites
/// and signature-verification schemes, in the same order.
fn same_algorithms(a: &CryptoProvider, b: &CryptoProvider) -> bool {
    let groups = |p: &CryptoProvider| p.kx_groups.iter().map(|g| g.name()).collect::<Vec<_>>();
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
    groups(a) == groups(b) && suites(a) == suites(b) && schemes(a) == schemes(b)
}

/// The provider of the default profile, `hybrid`: AWS-LC, with
/// X25519MLKEM768 first and the classical groups after it.
#[must_use]
pub fn provider() -> Arc<CryptoProvider> {
    Profile::Hybrid.provider()
}

/// Make `profile`'s provider the process's default, for the clients that
/// take their provider from there (reqwest). Safe to call more than once.
///
/// # Returns
///
/// Whether the process default is now `profile`'s. It is false only when
/// another provider was installed first (another crate's, or another
/// profile's), which a caller reports rather than ignores.
#[must_use]
pub fn install_default(profile: Profile) -> bool {
    let wanted = Arc::unwrap_or_clone(profile.provider());
    // An error means a default is installed already; the check below says
    // whether it is this profile's.
    let _ = wanted.install_default();
    installed() == Some(profile)
}

/// TLS connections the listeners completed, by the key-exchange group they
/// agreed. A connection from a client on the same provider (sipnab's
/// `--vcon-forward` after 0.5.282, this server's own clients) counts as
/// X25519MLKEM768, or as ML-KEM-1024 under the `cnsa2` profile; a classical
/// count means a client without the hybrid group.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgreedCounts {
    /// X25519MLKEM768.
    pub x25519mlkem768: u64,
    /// X25519.
    pub x25519: u64,
    /// secp256r1.
    pub secp256r1: u64,
    /// secp384r1.
    pub secp384r1: u64,
    /// ML-KEM-1024, the only group of the `cnsa2` profile.
    pub mlkem1024: u64,
    /// Any other group, or none reported.
    pub other: u64,
}

/// The counts behind [`agreed_counts`], in [`AgreedCounts`]'s field order.
static AGREED: [std::sync::atomic::AtomicU64; 6] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 6];

/// Count one completed handshake by the group it agreed. One relaxed atomic
/// add per connection, nothing per request. The first connection of each
/// group since the server started is logged at info, so the log shows
/// whether any client agreed on a classical group: at most six lines a run.
pub(crate) fn count_agreed(group: Option<NamedGroup>) {
    let slot = match group {
        Some(NamedGroup::X25519MLKEM768) => 0,
        Some(NamedGroup::X25519) => 1,
        Some(NamedGroup::secp256r1) => 2,
        Some(NamedGroup::secp384r1) => 3,
        Some(NamedGroup::MLKEM1024) => 4,
        _ => 5,
    };
    if AGREED[slot].fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
        log_agreed(group);
    }
}

/// The line [`count_agreed`] logs for the first connection of `group`.
fn log_agreed(group: Option<NamedGroup>) {
    let group = group.map_or_else(|| "none".to_owned(), |g| format!("{g:?}"));
    tracing::info!(
        %group,
        "the first TLS connection since the start to agree on this key-exchange group"
    );
}

/// The handshakes counted so far in this process, by group.
#[must_use]
pub fn agreed_counts() -> AgreedCounts {
    let read = |i: usize| AGREED[i].load(std::sync::atomic::Ordering::Relaxed);
    AgreedCounts {
        x25519mlkem768: read(0),
        x25519: read(1),
        secp256r1: read(2),
        secp384r1: read(3),
        mlkem1024: read(4),
        other: read(5),
    }
}

/// Note one handshake the listener refused. Under the `approved` and
/// `cnsa2` profiles the first refusal of each requirement since the start
/// is logged at info, naming it: at most five lines a run, and nothing on a
/// handshake that succeeds. Under `hybrid` nothing is logged, as before the
/// profiles.
pub(crate) fn count_refused(profile: Profile, error: &std::io::Error) {
    count_refused_in(&REFUSED, profile, error);
}

/// [`count_refused`] on the counters `slots`, in the order of
/// [`REQUIREMENTS`]; the tests pass their own.
fn count_refused_in(
    slots: &[std::sync::atomic::AtomicU64],
    profile: Profile,
    error: &std::io::Error,
) {
    let Some(needs) = refused_requirement(profile, error) else {
        return;
    };
    let Some(slot) = REQUIREMENTS.iter().position(|r| *r == needs) else {
        return;
    };
    if slots[slot].fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
        log_refused(profile, needs);
    }
}

/// The requirements a refusal can name, in the order of [`REFUSED`].
const REQUIREMENTS: [&str; 8] = [
    NEEDS_TLS13,
    NEEDS_SUITE,
    NEEDS_GROUP,
    NEEDS_SIGNATURE,
    NEEDS_ALL,
    NEEDS_APPROVED_SUITE,
    NEEDS_APPROVED_GROUP,
    NEEDS_APPROVED,
];

/// The handshakes refused, by the requirement each failed.
static REFUSED: [std::sync::atomic::AtomicU64; REQUIREMENTS.len()] =
    [const { std::sync::atomic::AtomicU64::new(0) }; REQUIREMENTS.len()];

/// The line [`count_refused`] logs for the first refusal of `needs`.
fn log_refused(profile: Profile, needs: &'static str) {
    tracing::info!(
        requirement = needs,
        "the first TLS handshake since the start that tls.profile = \"{}\" refused for this \
         requirement",
        profile.name()
    );
}

/// The requirement of `profile` a refused handshake failed, from the
/// listener's error; None under `hybrid`.
pub(crate) fn refused_requirement(
    profile: Profile,
    error: &std::io::Error,
) -> Option<&'static str> {
    rustls_cause(error).and_then(|tls| profile.requirement(tls))
}

#[cfg(test)]
mod approved_tests;
#[cfg(test)]
mod cnsa2_tests;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
