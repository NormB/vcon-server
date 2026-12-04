//! One connection to PostgreSQL: TLS verified by rustls, the login, and the
//! checks made on the server before the connection is used.

use std::error::Error as _;
use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

use rustls::ClientConfig;
use tokio_postgres::config::{ChannelBinding, SslMode, TargetSessionAttrs};
use tokio_postgres::{Client, SimpleQueryMessage};
use tokio_postgres_rustls::MakeRustlsConnect;
use zeroize::Zeroizing;

use super::schema;
use super::secrets::Secrets;
use crate::config::{PostgresSettings, StorageError};

/// The `application_name` every connection gives, so the server's
/// `pg_stat_activity` names the program. It holds no address or name.
pub(crate) const APPLICATION_NAME: &str = "vcon-server";

/// What a connection is for, which decides the checks made on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Serving the catalog: the schema must be this binary's, and the role
    /// must not own it.
    Serve,
    /// `vcon-server migrate`: the role must be able to act as `vcon_owner`.
    Migrate,
    /// A connection with neither of those checks, for the connector's own
    /// tests.
    #[cfg(test)]
    Connect,
}

/// Where one connection is made: the host name TLS checks the certificate
/// against, the address connected to when it is not looked up by that name,
/// and the port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    /// The name, or address, the server's certificate must hold.
    pub(crate) host: String,
    /// The address connected to; None looks up `host`.
    pub(crate) addr: Option<IpAddr>,
    /// The TCP port.
    pub(crate) port: u16,
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

/// The server a connection reached, as it described itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Server {
    /// The host and port connected to.
    pub(crate) target: String,
    /// `server_version`, such as `18.6`.
    pub(crate) version: String,
    /// The role logged in as.
    pub(crate) user: String,
    /// The server process serving this connection (`pg_backend_pid()`).
    pub(crate) pid: i32,
}

impl fmt::Display for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "PostgreSQL {} at {} as {} over TLS",
            self.version, self.target, self.user
        )
    }
}

/// A connection made and checked.
pub(crate) struct Connected {
    pub(crate) client: Client,
    pub(crate) server: Server,
}

impl fmt::Debug for Connected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connected")
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

/// Why no connection could be made: for each host tried, in order, why it
/// was refused. It never holds a password or a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConnectError(pub(crate) Vec<(String, String)>);

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tries: Vec<String> = self
            .0
            .iter()
            .map(|(target, why)| format!("{target}: {why}"))
            .collect();
        write!(f, "no server could be used: {}", tries.join("; "))
    }
}

impl std::error::Error for ConnectError {}

/// Makes connections to the servers `[catalog.postgres]` names, from the
/// secrets read at start.
pub(crate) struct Connector {
    targets: Vec<Target>,
    dbname: String,
    user: String,
    password: Option<Zeroizing<String>>,
    tls: MakeRustlsConnect,
    /// The profile `tls` was made for, so a refusal names its requirement.
    profile: crate::tls::Profile,
    connect_timeout: Duration,
    options: String,
    purpose: Purpose,
}

impl fmt::Debug for Connector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connector")
            .field("targets", &self.targets)
            .field("dbname", &self.dbname)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// The startup options that set the statement and lock timeouts on every
/// connection, in milliseconds, PostgreSQL's unit for both.
pub(crate) fn session_options(statement_timeout: Duration, lock_timeout: Duration) -> String {
    format!(
        "-c statement_timeout={} -c lock_timeout={}",
        statement_timeout.as_millis(),
        lock_timeout.as_millis()
    )
}

/// The TLS settings every connection uses: the provider and protocol
/// versions of the TLS profile `profile` ([`crate::tls::Profile`];
/// `hybrid`: X25519MLKEM768 first, TLS 1.3 and 1.2), `secrets.roots` as the
/// only trust anchors, and the client certificate when there is one, which
/// the profile must allow.
pub(crate) fn tls_config(
    secrets: &Secrets,
    profile: crate::tls::Profile,
) -> Result<ClientConfig, StorageError> {
    let builder = profile
        .client_builder()
        .map_err(|e| StorageError(format!("catalog.postgres: TLS cannot be set up: {e}")))?
        .with_root_certificates(secrets.roots.clone());
    match &secrets.client {
        None => Ok(builder.with_no_client_auth()),
        Some((chain, key)) => builder
            .with_client_auth_cert(
                {
                    profile.check_identity(chain, key).map_err(|why| {
                        StorageError(format!(
                            "catalog.postgres.client_cert_file and client_key_file cannot be \
                             used with tls.profile = \"{}\": {why}",
                            profile.name()
                        ))
                    })?;
                    chain.clone()
                },
                key.clone_key(),
            )
            .map_err(|e| {
                StorageError(format!(
                    "catalog.postgres.client_key_file: the key cannot be used with \
                     catalog.postgres.client_cert_file: {e}"
                ))
            }),
    }
}

impl Connector {
    /// A connector for `settings`, logging in with `secrets`, for `purpose`.
    pub(crate) fn new(
        settings: &PostgresSettings,
        secrets: Secrets,
        purpose: Purpose,
    ) -> Result<Connector, StorageError> {
        let targets = settings
            .hosts
            .iter()
            .map(|host| Target {
                host: host.clone(),
                addr: None,
                port: settings.port,
            })
            .collect();
        Connector::to(targets, settings, secrets, purpose)
    }

    /// A connector for `targets` in place of the hosts `settings` names.
    pub(crate) fn to(
        targets: Vec<Target>,
        settings: &PostgresSettings,
        secrets: Secrets,
        purpose: Purpose,
    ) -> Result<Connector, StorageError> {
        let profile = settings.tls_profile;
        let tls = MakeRustlsConnect::new(tls_config(&secrets, profile)?);
        Ok(Connector {
            targets,
            dbname: settings.dbname.clone(),
            user: settings.user.clone(),
            password: secrets.password,
            tls,
            profile,
            connect_timeout: settings.connect_timeout,
            options: session_options(settings.statement_timeout, settings.lock_timeout),
            purpose,
        })
    }

    /// A new connection to the first host that takes it and passes the
    /// checks, each host given at most `connect_timeout`. The connection's
    /// task runs on the runtime this is called on.
    pub(crate) async fn connect(&self) -> Result<Connected, ConnectError> {
        let mut refused = Vec::new();
        for target in &self.targets {
            let tried = tokio::time::timeout(self.connect_timeout, self.connect_to(target)).await;
            match tried {
                Ok(Ok(connected)) => return Ok(connected),
                Ok(Err(why)) => refused.push((target.to_string(), why)),
                Err(_) => refused.push((
                    target.to_string(),
                    format!(
                        "no answer within catalog.postgres.connect_timeout ({} s)",
                        self.connect_timeout.as_secs()
                    ),
                )),
            }
        }
        Err(ConnectError(refused))
    }

    /// One connection to `target`, or why it was refused.
    async fn connect_to(&self, target: &Target) -> Result<Connected, String> {
        let mut config = tokio_postgres::Config::new();
        config
            .host(&target.host)
            .port(target.port)
            .dbname(&self.dbname)
            .user(&self.user)
            .application_name(APPLICATION_NAME)
            .options(&self.options)
            .connect_timeout(self.connect_timeout)
            .ssl_mode(SslMode::Require)
            .target_session_attrs(TargetSessionAttrs::Any);
        if let Some(addr) = target.addr {
            config.hostaddr(addr);
        }
        match &self.password {
            Some(password) => {
                config
                    .password(password.as_bytes())
                    .channel_binding(ChannelBinding::Require);
            }
            None => {
                config.channel_binding(ChannelBinding::Disable);
            }
        }
        let (client, connection) = config
            .connect(self.tls.clone())
            .await
            .map_err(|e| why(&e, self.profile))?;
        drop(config);
        tokio::spawn(async move {
            // An error here closes the client, which its next call reports.
            let _closed = connection.await;
        });
        let server = check(&client, target, self.purpose).await?;
        Ok(Connected { client, server })
    }
}

/// Why `e` refused a connection, with what to change where that is known:
/// first the requirement of the TLS profile `profile` the server failed.
fn why(e: &tokio_postgres::Error, profile: crate::tls::Profile) -> String {
    let text = with_causes(e);
    if let Some(needs) = crate::tls::rustls_cause(e).and_then(|tls| profile.requirement(tls)) {
        return format!("{text}: {needs}");
    }
    if let Some(db) = e.as_db_error() {
        return format!(
            "the server refused: {} (SQLSTATE {})",
            db.message(),
            db.code().code()
        );
    }
    if text.contains("server did not use channel binding") {
        return format!(
            "{text}: with a password, the only login accepted is SCRAM-SHA-256 with channel \
                 binding; give the role a scram-sha-256 line under hostssl in pg_hba.conf (md5, \
                 password and trust are refused)"
        );
    }
    if text.contains("password missing") {
        return format!(
            "{text}: the server asked for a password, and catalog.postgres has no \
                 password_file"
        );
    }
    if text.contains("server does not support TLS") {
        return format!("{text}: turn ssl on in the server's postgresql.conf");
    }
    if let Some(why) = certificate_problem(e) {
        return format!("{text}: {why}");
    }
    text
}

/// What to change for a certificate refused by rustls, or by the server's
/// TLS layer in an alert, when `e` holds one.
fn certificate_problem(e: &tokio_postgres::Error) -> Option<&'static str> {
    use rustls::{AlertDescription, CertificateError};
    let mut source = e.source();
    while let Some(cause) = source {
        let tls = cause
            .downcast_ref::<std::io::Error>()
            .and_then(|io| io.get_ref())
            .and_then(|inner| inner.downcast_ref::<rustls::Error>());
        if let Some(rustls::Error::InvalidCertificate(why)) = tls {
            return Some(match why {
                CertificateError::UnknownIssuer | CertificateError::BadSignature => {
                    "the server's certificate is not signed by an authority in \
                     catalog.postgres.ca_file (or the system's, without it)"
                }
                CertificateError::NotValidForName
                | CertificateError::NotValidForNameContext { .. } => {
                    "the server's certificate does not hold the host name it was reached by"
                }
                CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
                    "the server's certificate has expired"
                }
                _ => "the server's certificate is refused",
            });
        }
        if let Some(rustls::Error::AlertReceived(
            AlertDescription::UnknownCA
            | AlertDescription::BadCertificate
            | AlertDescription::CertificateRequired
            | AlertDescription::CertificateExpired
            | AlertDescription::CertificateRevoked
            | AlertDescription::CertificateUnknown
            | AlertDescription::UnsupportedCertificate,
        )) = tls
        {
            return Some(
                "the server refused the client certificate (catalog.postgres.client_cert_file): \
                 the server's ssl_ca_file must hold the authority that signed it",
            );
        }
        source = cause.source();
    }
    None
}

/// `e` and each of its causes, joined by `: `.
pub(crate) fn with_causes(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut source = e.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// The checks every new connection passes before it is used, in one round
/// trip: not a standby, not read-only, and a role that is neither a
/// superuser nor has BYPASSRLS, which would pass row-level security.
async fn check(client: &Client, target: &Target, purpose: Purpose) -> Result<Server, String> {
    const CHECK: &str = "SELECT pg_is_in_recovery(), current_setting('transaction_read_only'), \
                         r.rolsuper, r.rolbypassrls, current_setting('server_version'), \
                         pg_backend_pid(), current_user FROM pg_roles r \
                         WHERE r.rolname = current_user";
    let messages = client
        .simple_query(CHECK)
        .await
        .map_err(|e| format!("the server cannot be checked: {}", with_causes(&e)))?;
    let row = messages
        .iter()
        .find_map(|m| match m {
            SimpleQueryMessage::Row(row) => Some(row),
            _ => None,
        })
        .ok_or_else(|| {
            "the server cannot be checked: pg_roles has no row for this role".to_owned()
        })?;
    let text = |i: usize| row.get(i).unwrap_or_default();
    let user = text(6).to_owned();
    if text(0) == "t" {
        return Err(
            "the server is a standby (pg_is_in_recovery() is true); name the primary".to_owned(),
        );
    }
    if text(1) == "on" {
        return Err(
            "the server takes only read-only transactions (transaction_read_only is on); name \
             a primary that takes writes"
                .to_owned(),
        );
    }
    if text(2) == "t" {
        return Err(format!(
            "the role {user:?} is a superuser, which passes row-level security; log in as a \
             role that is not"
        ));
    }
    if text(3) == "t" {
        return Err(format!(
            "the role {user:?} has BYPASSRLS, which passes row-level security; log in as a role \
             without it"
        ));
    }
    match purpose {
        Purpose::Serve => schema::serving_checks(client, &user).await?,
        Purpose::Migrate => schema::migrating_checks(client, &user).await?,
        #[cfg(test)]
        Purpose::Connect => {}
    }
    Ok(Server {
        target: target.to_string(),
        version: text(4).to_owned(),
        user,
        pid: text(5).parse().map_err(|_| {
            "the server cannot be checked: pg_backend_pid() is not a number".to_owned()
        })?,
    })
}

/// The key exchange of [`tls_config`] against a stand-in PostgreSQL TLS
/// server, in memory: X25519MLKEM768 with a server that has it (PostgreSQL
/// built with OpenSSL 3.5 or later), a classical group otherwise.
#[cfg(test)]
mod key_exchange_tests {
    use std::sync::Arc;

    use rustls::crypto::aws_lc_rs::kx_group;
    use rustls::{HandshakeKind, NamedGroup, ProtocolVersion};

    use super::{Secrets, tls_config};
    use crate::tls::testing::{
        BOTH, HYBRID, Pki, SHORT_HYBRID, TLS12_ONLY, UNKNOWN, handshake, peer_server,
    };

    /// One handshake of [`tls_config`], trusting `pki`'s CA, with a server
    /// accepting `groups`.
    fn with_server(
        pki: &Pki,
        server: &Pki,
        groups: &[&'static dyn rustls::crypto::SupportedKxGroup],
        versions: &[&'static rustls::SupportedProtocolVersion],
    ) -> Result<crate::tls::testing::Agreed, String> {
        let secrets = Secrets {
            password: None,
            roots: pki.roots(),
            client: None,
        };
        let client = tls_config(&secrets, crate::tls::Profile::default()).map_err(|e| e.0)?;
        handshake(peer_server(server, groups, versions), Arc::new(client))
    }

    /// Assert both ends chose `group`, by a handshake of `kind` when named.
    fn assert_agreed(
        agreed: &Result<crate::tls::testing::Agreed, String>,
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
    fn the_catalog_client_agrees_on_the_hybrid_group() {
        let pki = Pki::new();
        let agreed = with_server(
            &pki,
            &pki,
            &[kx_group::X25519, kx_group::X25519MLKEM768],
            BOTH,
        );
        assert_agreed(&agreed, HYBRID, Some(HandshakeKind::Full));
    }

    /// The first ClientHello carries the hybrid share: a server with only
    /// the hybrid group needs no retry.
    #[test]
    fn the_catalog_client_sends_a_hybrid_share_first() {
        let pki = Pki::new();
        let agreed = with_server(&pki, &pki, &[kx_group::X25519MLKEM768], BOTH);
        assert_agreed(&agreed, HYBRID, Some(HandshakeKind::Full));
    }

    /// A server before OpenSSL 3.5: X25519, with no retry, because the
    /// first ClientHello also carries an X25519 share.
    #[test]
    fn the_catalog_client_meets_a_classical_server_on_x25519() {
        let pki = Pki::new();
        let agreed = with_server(
            &pki,
            &pki,
            &[kx_group::X25519, kx_group::SECP256R1, kx_group::SECP384R1],
            BOTH,
        );
        assert_agreed(&agreed, NamedGroup::X25519, Some(HandshakeKind::Full));
    }

    #[test]
    fn the_catalog_client_retries_for_a_secp256r1_only_server() {
        let pki = Pki::new();
        let agreed = with_server(&pki, &pki, &[kx_group::SECP256R1], BOTH);
        assert_agreed(
            &agreed,
            NamedGroup::secp256r1,
            Some(HandshakeKind::FullWithHelloRetryRequest),
        );
    }

    #[test]
    fn the_catalog_client_meets_a_secp384r1_only_server() {
        let pki = Pki::new();
        let agreed = with_server(&pki, &pki, &[kx_group::SECP384R1], BOTH);
        assert_agreed(&agreed, NamedGroup::secp384r1, None);
    }

    #[test]
    fn the_catalog_client_meets_a_tls12_server_on_x25519() {
        let pki = Pki::new();
        let agreed = with_server(
            &pki,
            &pki,
            &[kx_group::X25519MLKEM768, kx_group::X25519],
            TLS12_ONLY,
        );
        assert_agreed(&agreed, NamedGroup::X25519, None);
        assert_eq!(
            agreed.ok().and_then(|a| a.version),
            Some(ProtocolVersion::TLSv1_2),
            "the version"
        );
    }

    #[test]
    fn the_catalog_client_refuses_a_short_hybrid_share() {
        let pki = Pki::new();
        let refused = with_server(&pki, &pki, &[&SHORT_HYBRID], BOTH);
        assert!(
            refused.as_ref().is_err_and(|e| e.starts_with("client:")),
            "the client must refuse a 32-byte X25519MLKEM768 share: {refused:?}"
        );
    }

    #[test]
    fn the_catalog_client_has_no_handshake_without_a_common_group() {
        let pki = Pki::new();
        let refused = with_server(&pki, &pki, &[&UNKNOWN], BOTH);
        assert!(refused.is_err(), "no handshake is possible: {refused:?}");
    }

    #[test]
    fn the_catalog_client_has_no_handshake_with_a_hybrid_only_tls12_server() {
        let pki = Pki::new();
        let refused = with_server(&pki, &pki, &[kx_group::X25519MLKEM768], TLS12_ONLY);
        assert!(refused.is_err(), "no handshake is possible: {refused:?}");
    }

    /// The hybrid key exchange does not stand in for the server's
    /// certificate: one from another CA is still refused.
    #[test]
    fn the_catalog_client_still_refuses_an_untrusted_certificate() {
        let pki = Pki::new();
        let other = Pki::new();
        let refused = with_server(&pki, &other, &[kx_group::X25519MLKEM768], BOTH);
        assert!(
            refused
                .as_ref()
                .is_err_and(|e| e.starts_with("client: invalid peer certificate")),
            "the client must refuse the certificate: {refused:?}"
        );
    }

    // ---- The cnsa2 profile ----

    use crate::tls::Profile;
    use crate::tls::testing::{ECDSA_P384, ML_DSA_87};

    /// The catalog client's settings under `profile`, trusting `pki`'s CA,
    /// with `client`'s certificate when given.
    fn cnsa2_settings(pki: &Pki, client: Option<&Pki>) -> Result<rustls::ClientConfig, String> {
        let secrets = Secrets {
            password: None,
            roots: pki.roots(),
            client: client.map(|c| (c.chain(), c.key())),
        };
        tls_config(&secrets, Profile::Cnsa2).map_err(|e| e.0)
    }

    /// A stand-in server with ML-KEM-1024 and AES-256 and `pki`'s identity,
    /// asking for a client certificate from `clients`' CA when given.
    fn cnsa2_server(pki: &Pki, clients: Option<&Pki>) -> Arc<rustls::ServerConfig> {
        let provider = Profile::Cnsa2.provider();
        let builder = rustls::ServerConfig::builder_with_provider(Arc::clone(&provider))
            .with_protocol_versions(Profile::Cnsa2.versions())
            .expect("versions");
        let builder = match clients {
            None => builder.with_no_client_auth(),
            Some(clients) => builder.with_client_cert_verifier(
                rustls::server::WebPkiClientVerifier::builder_with_provider(
                    Arc::new(clients.roots()),
                    provider,
                )
                .build()
                .expect("the client verifier"),
            ),
        };
        Arc::new(
            builder
                .with_single_cert(pki.chain(), pki.key())
                .expect("the server's identity"),
        )
    }

    #[test]
    fn success_the_catalog_client_under_cnsa2_agrees_ml_kem_1024() {
        let pki = Pki::of(&[ML_DSA_87, ML_DSA_87]);
        let client = cnsa2_settings(&pki, None).expect("the settings");
        let agreed = handshake(cnsa2_server(&pki, None), Arc::new(client)).expect("a handshake");
        assert_eq!(
            agreed.client,
            Some(NamedGroup::MLKEM1024),
            "the catalog client agreed ML-KEM-1024"
        );
        assert_eq!(
            agreed.suite,
            Some(rustls::CipherSuite::TLS13_AES_256_GCM_SHA384),
            "the catalog client agreed TLS_AES_256_GCM_SHA384"
        );
    }

    #[test]
    fn success_the_catalog_client_presents_an_ml_dsa_87_certificate() {
        let server = Pki::of(&[ML_DSA_87, ML_DSA_87]);
        let client_pki = Pki::of_leaf(&[ML_DSA_87, ML_DSA_87], true);
        let client = cnsa2_settings(&server, Some(&client_pki)).expect("the settings");
        let agreed = handshake(cnsa2_server(&server, Some(&client_pki)), Arc::new(client));
        assert!(agreed.is_ok(), "mutual ML-DSA-87: {agreed:?}");
    }

    #[test]
    fn failure_an_ecdsa_client_certificate_is_refused_under_cnsa2() {
        let server = Pki::of(&[ML_DSA_87, ML_DSA_87]);
        let client_pki = Pki::of_leaf(&[ECDSA_P384, ECDSA_P384], true);
        let refused = cnsa2_settings(&server, Some(&client_pki)).expect_err("refused");
        assert!(
            refused.contains("catalog.postgres.client_cert_file")
                && refused.contains(crate::tls::NEEDS_SIGNATURE),
            "names the keys and the requirement: {refused}"
        );
    }

    #[test]
    fn failure_the_catalog_client_under_cnsa2_refuses_a_hybrid_server() {
        let pki = Pki::new();
        let client = cnsa2_settings(&pki, None).expect("the settings");
        let refused = handshake(
            peer_server(&pki, &[kx_group::X25519MLKEM768, kx_group::X25519], BOTH),
            Arc::new(client),
        );
        assert!(
            refused.is_err(),
            "no fallback to the hybrid group: {refused:?}"
        );
    }

    #[test]
    fn failure_the_catalog_client_under_cnsa2_refuses_a_mixed_chain() {
        let pki = Pki::of(&[ECDSA_P384, ML_DSA_87]);
        let client = cnsa2_settings(&pki, None).expect("the settings");
        let refused = handshake(cnsa2_peer(&pki), Arc::new(client));
        assert!(
            refused.as_ref().is_err_and(|e| e.starts_with("client:")),
            "the client's verifier refuses the ECDSA signature: {refused:?}"
        );
    }

    /// A stand-in server with ML-KEM-1024, AES-256 and `pki`'s identity on
    /// AWS-LC's own key provider, so any key serves.
    fn cnsa2_peer(pki: &Pki) -> Arc<rustls::ServerConfig> {
        crate::tls::testing::peer_server(pki, &[kx_group::MLKEM1024], &[&rustls::version::TLS13])
    }

    #[test]
    fn edge_a_hybrid_catalog_client_ignores_the_profiles_identity_rule() {
        let server = Pki::new();
        let client_pki = Pki::of_leaf(&[ECDSA_P384, ECDSA_P384], true);
        let secrets = Secrets {
            password: None,
            roots: server.roots(),
            client: Some((client_pki.chain(), client_pki.key())),
        };
        assert!(
            tls_config(&secrets, Profile::Hybrid).is_ok(),
            "hybrid takes ECDSA"
        );
    }
}
