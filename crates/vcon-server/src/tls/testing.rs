// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! Test helpers for the key-exchange tests: a private CA and a leaf for
//! `localhost` and `127.0.0.1`, and one handshake in memory between two
//! configurations, reporting what each end agreed.
//!
//! The peer is a rustls endpoint on AWS-LC whose groups a test chooses. The
//! host's OpenSSL (3.0) has no X25519MLKEM768, so it cannot be the peer.

use std::path::PathBuf;
use std::sync::Arc;

use rustls::client::{KeyShareSelection, KeyShareSelector};
use rustls::crypto::{
    ActiveKeyExchange, CompletedKeyExchange, CryptoProvider, SharedSecret, SupportedKxGroup,
};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{
    ClientConfig, ClientConnection, Connection, HandshakeKind, NamedGroup, ProtocolVersion,
    RootCertStore, ServerConfig, ServerConnection, SupportedProtocolVersion,
};

/// The hybrid group the server prefers.
pub(crate) const HYBRID: NamedGroup = NamedGroup::X25519MLKEM768;
/// TLS 1.3 and TLS 1.2.
pub(crate) const BOTH: &[&SupportedProtocolVersion] =
    &[&rustls::version::TLS13, &rustls::version::TLS12];
/// TLS 1.2 alone: a peer that cannot use the hybrid group.
pub(crate) const TLS12_ONLY: &[&SupportedProtocolVersion] = &[&rustls::version::TLS12];

/// A private CA and a leaf it issued for `localhost` and `127.0.0.1`, as
/// PEM files in a temporary directory (the key with mode 0600). The
/// certificate file holds the leaf and any intermediate CAs, leaf first.
pub(crate) struct Pki {
    /// Holds the files.
    _dir: tempfile::TempDir,
    /// The CA certificate's file.
    pub(crate) ca_file: PathBuf,
    /// The leaf's file: the leaf, then the intermediates.
    pub(crate) cert_file: PathBuf,
    /// The leaf key's file.
    pub(crate) key_file: PathBuf,
    /// The CA certificate.
    ca_pem: String,
    /// The leaf, then the intermediates.
    cert_pem: String,
    /// The leaf's key.
    key_pem: String,
}

/// ECDSA P-256 with SHA-256: rcgen's default, and the classical PKI the
/// hybrid profile's tests use.
pub(crate) const ECDSA_P256: &rcgen::SignatureAlgorithm = &rcgen::PKCS_ECDSA_P256_SHA256;
/// ECDSA P-384 with SHA-384.
pub(crate) const ECDSA_P384: &rcgen::SignatureAlgorithm = &rcgen::PKCS_ECDSA_P384_SHA384;
/// RSA (2048-bit) with PKCS#1 v1.5 and SHA-256.
pub(crate) const RSA: &rcgen::SignatureAlgorithm = &rcgen::PKCS_RSA_SHA256;
/// Ed25519.
pub(crate) const ED25519: &rcgen::SignatureAlgorithm = &rcgen::PKCS_ED25519;
/// ML-DSA-65.
pub(crate) const ML_DSA_65: &rcgen::SignatureAlgorithm = &rcgen::PKCS_ML_DSA_65;
/// ML-DSA-87: the only algorithm the cnsa2 profile takes.
pub(crate) const ML_DSA_87: &rcgen::SignatureAlgorithm = &rcgen::PKCS_ML_DSA_87;

/// A new CA's certificate parameters.
fn ca_params() -> rcgen::CertificateParams {
    let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    params.key_usages = vec![
        rcgen::KeyUsagePurpose::KeyCertSign,
        rcgen::KeyUsagePurpose::DigitalSignature,
    ];
    params
}

impl Pki {
    /// A new CA and leaf, both ECDSA P-256.
    pub(crate) fn new() -> Self {
        Self::of(&[ECDSA_P256, ECDSA_P256])
    }

    /// A new chain whose keys are of `algs`: the root CA's first, then each
    /// intermediate CA's, the leaf's last. Each certificate is signed by the
    /// one before it, so its signature is of the issuer's algorithm.
    pub(crate) fn of(algs: &[&'static rcgen::SignatureAlgorithm]) -> Self {
        Self::of_leaf(algs, false)
    }

    /// [`Pki::of`], with a leaf for client authentication when `client`.
    pub(crate) fn of_leaf(algs: &[&'static rcgen::SignatureAlgorithm], client: bool) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let (root_alg, rest) = algs.split_first().expect("a root algorithm");
        let (leaf_alg, intermediates) = rest.split_last().expect("a leaf algorithm");
        let root_key = rcgen::KeyPair::generate_for(root_alg).expect("a CA key");
        let root_params = ca_params();
        let root = root_params.self_signed(&root_key).expect("the CA");
        let mut issuer = rcgen::Issuer::new(root_params, root_key);
        let mut middle = Vec::new();
        for alg in intermediates {
            let key = rcgen::KeyPair::generate_for(alg).expect("an intermediate key");
            let params = ca_params();
            middle.push(
                params
                    .signed_by(&key, &issuer)
                    .expect("an intermediate")
                    .pem(),
            );
            issuer = rcgen::Issuer::new(params, key);
        }
        let key = rcgen::KeyPair::generate_for(leaf_alg).expect("a key");
        let mut params =
            rcgen::CertificateParams::new(vec!["localhost".to_owned(), "127.0.0.1".to_owned()])
                .expect("params");
        if client {
            params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
        }
        let cert = params.signed_by(&key, &issuer).expect("the certificate");
        let dir = tempfile::tempdir().expect("a directory");
        let ca_file = dir.path().join("ca.pem");
        let cert_file = dir.path().join("cert.pem");
        let key_file = dir.path().join("key.pem");
        let mut cert_pem = cert.pem();
        for pem in middle.iter().rev() {
            cert_pem.push_str(pem);
        }
        let (ca_pem, key_pem) = (root.pem(), key.serialize_pem());
        std::fs::write(&ca_file, &ca_pem).expect("the CA file");
        std::fs::write(&cert_file, &cert_pem).expect("the certificate file");
        std::fs::write(&key_file, &key_pem).expect("the key file");
        std::fs::set_permissions(&key_file, std::fs::Permissions::from_mode(0o600))
            .expect("the key's mode");
        Self {
            _dir: dir,
            ca_file,
            cert_file,
            key_file,
            ca_pem,
            cert_pem,
            key_pem,
        }
    }

    /// A trust store holding only the CA.
    pub(crate) fn roots(&self) -> RootCertStore {
        let mut roots = RootCertStore::empty();
        roots
            .add(CertificateDer::from_pem_slice(self.ca_pem.as_bytes()).expect("the CA"))
            .expect("a root");
        roots
    }

    /// The leaf, then the intermediates.
    pub(crate) fn chain(&self) -> Vec<CertificateDer<'static>> {
        CertificateDer::pem_slice_iter(self.cert_pem.as_bytes())
            .collect::<Result<_, _>>()
            .expect("the chain")
    }

    /// The leaf's key.
    pub(crate) fn key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::from_pem_slice(self.key_pem.as_bytes()).expect("the key")
    }
}

/// What one handshake agreed, as each end saw it.
#[derive(Debug)]
pub(crate) struct Agreed {
    /// The key-exchange group the server agreed.
    pub(crate) server: Option<NamedGroup>,
    /// The key-exchange group the client agreed.
    pub(crate) client: Option<NamedGroup>,
    /// The protocol version.
    pub(crate) version: Option<ProtocolVersion>,
    /// Full, full after a HelloRetryRequest, or resumed.
    pub(crate) kind: Option<HandshakeKind>,
    /// The cipher suite, as the client saw it.
    pub(crate) suite: Option<rustls::CipherSuite>,
}

/// Move every record `from` wants to write into `to`, and let `to` process
/// them. `who` names `to` in an error. Whether anything moved.
fn deliver(from: &mut Connection, to: &mut Connection, who: &'static str) -> Result<bool, Refused> {
    let mut wire = Vec::new();
    while from.wants_write() {
        from.write_tls(&mut wire)
            .map_err(|e| Refused::text(format!("{who}'s peer, writing: {e}")))?;
    }
    let mut rest = &wire[..];
    while !rest.is_empty() {
        to.read_tls(&mut rest)
            .map_err(|e| Refused::text(format!("{who}, reading: {e}")))?;
        to.process_new_packets().map_err(|e| Refused {
            who,
            text: format!("{who}: {e}"),
            error: Some(e),
        })?;
    }
    Ok(!wire.is_empty())
}

/// Why a handshake in memory failed.
#[derive(Debug)]
pub(crate) struct Refused {
    /// The end that refused: `server` or `client`, or `` for neither.
    pub(crate) who: &'static str,
    /// The refusal, as [`handshake`] gives it.
    pub(crate) text: String,
    /// The TLS error of the end that refused, when one did.
    pub(crate) error: Option<rustls::Error>,
}

impl Refused {
    /// A failure that is no end's TLS error.
    fn text(text: String) -> Self {
        Self {
            who: "",
            text,
            error: None,
        }
    }
}

/// One handshake between `server` and `client` (for `localhost`), in
/// memory. The error names the end that refused: `server: ...` or
/// `client: ...`.
pub(crate) fn handshake(
    server: Arc<ServerConfig>,
    client: Arc<ClientConfig>,
) -> Result<Agreed, String> {
    handshake_or_refused(server, client).map_err(|r| r.text)
}

/// [`handshake`], keeping the refusing end's TLS error.
pub(crate) fn handshake_or_refused(
    server: Arc<ServerConfig>,
    client: Arc<ClientConfig>,
) -> Result<Agreed, Refused> {
    let name = rustls::pki_types::ServerName::try_from("localhost")
        .map_err(|e| Refused::text(format!("server name: {e}")))?;
    let mut client =
        Connection::Client(ClientConnection::new(client, name).map_err(|e| Refused {
            who: "client",
            text: format!("client: {e}"),
            error: Some(e),
        })?);
    let mut server = Connection::Server(ServerConnection::new(server).map_err(|e| Refused {
        who: "server",
        text: format!("server: {e}"),
        error: Some(e),
    })?);
    for _ in 0..16 {
        let sent = deliver(&mut client, &mut server, "server")?;
        let answered = deliver(&mut server, &mut client, "client")?;
        if !client.is_handshaking() && !server.is_handshaking() {
            return Ok(Agreed {
                server: server.negotiated_key_exchange_group().map(|g| g.name()),
                client: client.negotiated_key_exchange_group().map(|g| g.name()),
                version: client.protocol_version(),
                kind: client.handshake_kind(),
                suite: client.negotiated_cipher_suite().map(|s| s.suite()),
            });
        }
        if !sent && !answered {
            return Err(Refused::text(
                "the handshake stalled with nothing to send".to_owned(),
            ));
        }
    }
    Err(Refused::text(
        "the handshake did not finish in 16 rounds".to_owned(),
    ))
}

/// The AWS-LC provider, limited to `groups` in that order.
pub(crate) fn peer_provider(groups: &[&'static dyn SupportedKxGroup]) -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        kx_groups: groups.to_vec(),
        ..Arc::unwrap_or_clone(crate::tls::provider())
    })
}

/// A peer client trusting `pki`'s CA, offering `groups` in that order.
pub(crate) fn peer_client(
    pki: &Pki,
    groups: &[&'static dyn SupportedKxGroup],
    versions: &[&'static SupportedProtocolVersion],
) -> Arc<ClientConfig> {
    Arc::new(
        ClientConfig::builder_with_provider(peer_provider(groups))
            .with_protocol_versions(versions)
            .expect("versions")
            .with_root_certificates(pki.roots())
            .with_no_client_auth(),
    )
}

/// Sends a key share for the first group of the client's list and for no
/// other. rustls 0.23.49 and later send one for the first post-quantum
/// group as well, wherever the list has it; this is a client that does not.
#[derive(Debug)]
pub(crate) struct FirstShareOnly;

impl KeyShareSelector for FirstShareOnly {
    fn select_key_shares(
        &self,
        _hint: Option<usize>,
        _supported: &[&'static dyn SupportedKxGroup],
    ) -> KeyShareSelection {
        KeyShareSelection::new().with(0)
    }
}

/// [`peer_client`], sending a key share for the first of `groups` only.
pub(crate) fn peer_client_with_one_share(
    pki: &Pki,
    groups: &[&'static dyn SupportedKxGroup],
    versions: &[&'static SupportedProtocolVersion],
) -> Arc<ClientConfig> {
    let mut client = Arc::unwrap_or_clone(peer_client(pki, groups, versions));
    client.kx_selector = &FirstShareOnly;
    Arc::new(client)
}

/// A peer server with `pki`'s leaf, accepting `groups`.
pub(crate) fn peer_server(
    pki: &Pki,
    groups: &[&'static dyn SupportedKxGroup],
    versions: &[&'static SupportedProtocolVersion],
) -> Arc<ServerConfig> {
    Arc::new(
        ServerConfig::builder_with_provider(peer_provider(groups))
            .with_protocol_versions(versions)
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(pki.chain(), pki.key())
            .expect("the server's certificate"),
    )
}

/// A key-exchange group that only pretends: its key share is `share`
/// whatever the peer sent, and its secret is all zeros. It stands for a
/// group the server does not know ([`UNKNOWN`]) and for a peer that sends a
/// malformed share under a real group's name.
#[derive(Debug)]
pub(crate) struct FakeGroup {
    /// The group's name on the wire.
    name: NamedGroup,
    /// The key share it sends.
    share: &'static [u8],
}

/// One exchange of a [`FakeGroup`].
#[derive(Debug)]
struct FakeShare {
    /// The group's name on the wire.
    name: NamedGroup,
    /// The key share it sends.
    share: &'static [u8],
}

impl SupportedKxGroup for FakeGroup {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, rustls::Error> {
        Ok(Box::new(FakeShare {
            name: self.name,
            share: self.share,
        }))
    }

    fn start_and_complete(&self, _peer: &[u8]) -> Result<CompletedKeyExchange, rustls::Error> {
        Ok(CompletedKeyExchange {
            group: self.name,
            pub_key: self.share.to_vec(),
            secret: SharedSecret::from(&[0_u8; 32][..]),
        })
    }

    fn name(&self) -> NamedGroup {
        self.name
    }
}

impl ActiveKeyExchange for FakeShare {
    fn complete(self: Box<Self>, _peer: &[u8]) -> Result<SharedSecret, rustls::Error> {
        Ok(SharedSecret::from(&[0_u8; 32][..]))
    }

    fn pub_key(&self) -> &[u8] {
        self.share
    }

    fn group(&self) -> NamedGroup {
        self.name
    }
}

/// A group no endpoint of the server knows.
pub(crate) static UNKNOWN: FakeGroup = FakeGroup {
    name: NamedGroup::Unknown(0x7777),
    share: &[0x42; 32],
};
/// X25519MLKEM768 by name, with a 32-byte share (a real one is 1216 bytes
/// from a client, 1120 from a server).
pub(crate) static SHORT_HYBRID: FakeGroup = FakeGroup {
    name: HYBRID,
    share: &[0x42; 32],
};
/// X25519 by name, one byte short of a real 32-byte share.
pub(crate) static SHORT_X25519: FakeGroup = FakeGroup {
    name: NamedGroup::X25519,
    share: &[0x42; 31],
};
/// ML-KEM-1024 by name, with a 32-byte share (a real encapsulation key is
/// 1568 bytes).
pub(crate) static SHORT_MLKEM1024: FakeGroup = FakeGroup {
    name: NamedGroup::MLKEM1024,
    share: &[0x42; 32],
};
