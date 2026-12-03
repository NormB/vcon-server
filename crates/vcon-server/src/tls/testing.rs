// SPDX-License-Identifier: MIT OR Apache-2.0

//! Test helpers for the key-exchange tests: a private CA and a leaf for
//! `localhost` and `127.0.0.1`, and one handshake in memory between two
//! configurations, reporting what each end agreed.
//!
//! The peer is a rustls endpoint on AWS-LC whose groups a test chooses. The
//! host's OpenSSL (3.0) has no X25519MLKEM768, so it cannot be the peer.

use std::path::PathBuf;
use std::sync::Arc;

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
/// PEM files in a temporary directory (the key with mode 0600).
pub(crate) struct Pki {
    /// Holds the files.
    _dir: tempfile::TempDir,
    /// The CA certificate's file.
    pub(crate) ca_file: PathBuf,
    /// The leaf's file.
    pub(crate) cert_file: PathBuf,
    /// The leaf key's file.
    pub(crate) key_file: PathBuf,
    /// The CA certificate.
    ca_pem: String,
    /// The leaf.
    cert_pem: String,
    /// The leaf's key.
    key_pem: String,
}

impl Pki {
    /// A new CA and leaf.
    pub(crate) fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let ca_key = rcgen::KeyPair::generate().expect("a CA key");
        let mut ca_params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca_params.key_usages = vec![
            rcgen::KeyUsagePurpose::KeyCertSign,
            rcgen::KeyUsagePurpose::DigitalSignature,
        ];
        let ca = ca_params.self_signed(&ca_key).expect("the CA");
        let issuer = rcgen::Issuer::new(ca_params, ca_key);
        let key = rcgen::KeyPair::generate().expect("a key");
        let cert =
            rcgen::CertificateParams::new(vec!["localhost".to_owned(), "127.0.0.1".to_owned()])
                .expect("params")
                .signed_by(&key, &issuer)
                .expect("the certificate");
        let dir = tempfile::tempdir().expect("a directory");
        let ca_file = dir.path().join("ca.pem");
        let cert_file = dir.path().join("cert.pem");
        let key_file = dir.path().join("key.pem");
        let (ca_pem, cert_pem, key_pem) = (ca.pem(), cert.pem(), key.serialize_pem());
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

    /// The leaf, as a one-certificate chain.
    pub(crate) fn chain(&self) -> Vec<CertificateDer<'static>> {
        vec![CertificateDer::from_pem_slice(self.cert_pem.as_bytes()).expect("the leaf")]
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
}

/// Move every record `from` wants to write into `to`, and let `to` process
/// them. `who` names `to` in an error. Whether anything moved.
fn deliver(from: &mut Connection, to: &mut Connection, who: &str) -> Result<bool, String> {
    let mut wire = Vec::new();
    while from.wants_write() {
        from.write_tls(&mut wire)
            .map_err(|e| format!("{who}'s peer, writing: {e}"))?;
    }
    let mut rest = &wire[..];
    while !rest.is_empty() {
        to.read_tls(&mut rest)
            .map_err(|e| format!("{who}, reading: {e}"))?;
        to.process_new_packets()
            .map_err(|e| format!("{who}: {e}"))?;
    }
    Ok(!wire.is_empty())
}

/// One handshake between `server` and `client` (for `localhost`), in
/// memory. The error names the end that refused: `server: ...` or
/// `client: ...`.
pub(crate) fn handshake(
    server: Arc<ServerConfig>,
    client: Arc<ClientConfig>,
) -> Result<Agreed, String> {
    let name = rustls::pki_types::ServerName::try_from("localhost")
        .map_err(|e| format!("server name: {e}"))?;
    let mut client = Connection::Client(
        ClientConnection::new(client, name).map_err(|e| format!("client: {e}"))?,
    );
    let mut server =
        Connection::Server(ServerConnection::new(server).map_err(|e| format!("server: {e}"))?);
    for _ in 0..16 {
        let sent = deliver(&mut client, &mut server, "server")?;
        let answered = deliver(&mut server, &mut client, "client")?;
        if !client.is_handshaking() && !server.is_handshaking() {
            return Ok(Agreed {
                server: server.negotiated_key_exchange_group().map(|g| g.name()),
                client: client.negotiated_key_exchange_group().map(|g| g.name()),
                version: client.protocol_version(),
                kind: client.handshake_kind(),
            });
        }
        if !sent && !answered {
            return Err("the handshake stalled with nothing to send".to_owned());
        }
    }
    Err("the handshake did not finish in 16 rounds".to_owned())
}

/// The AWS-LC provider, limited to `groups` in that order.
pub(crate) fn peer_provider(groups: &[&'static dyn SupportedKxGroup]) -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        kx_groups: groups.to_vec(),
        ..rustls::crypto::aws_lc_rs::default_provider()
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
