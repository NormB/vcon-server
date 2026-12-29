// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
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
use crate::tls::Profile;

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
    /// `server_version_num`, such as `180006`.
    pub(crate) version_num: u32,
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

/// The PostgreSQL release supported: the one CI tests on.
pub(crate) const SUPPORTED_MAJOR: u32 = 18;

impl Server {
    /// Why this server's release is not supported, for the start's log and
    /// `check`; None from [`SUPPORTED_MAJOR`] on. An older server is
    /// warned about, not refused.
    pub(crate) fn unsupported(&self) -> Option<String> {
        unsupported(self.version_num)
    }
}

/// [`Server::unsupported`] for a `server_version_num`.
fn unsupported(version_num: u32) -> Option<String> {
    let major = version_num / 10_000;
    (major < SUPPORTED_MAJOR)
        .then(|| format!("PostgreSQL {major} is not supported; {SUPPORTED_MAJOR} is"))
}

/// How long a connection is silent before the kernel asks the peer's whether
/// it is there, how often it asks again, and how many times in all. Where
/// there is no `tcp_user_timeout`, a peer that is gone is noticed after 14
/// seconds. Linux closes the connection once that limit has passed instead.
const KEEPALIVE_IDLE: Duration = Duration::from_secs(5);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(3);
const KEEPALIVE_RETRIES: u32 = 3;

/// How long bytes sent may stay unacknowledged.
const UNACKNOWLEDGED: Duration = Duration::from_secs(15);

/// Linux counts bytes that a full receive buffer keeps back as well. The
/// server reads nothing while it waits for a lock, with the next statement on
/// the way, so the limit is longer than that wait by this.
const LOCK_MARGIN: Duration = Duration::from_secs(5);

/// The longest `tcp_user_timeout` that Linux takes, as signed milliseconds.
const LONGEST: Duration = Duration::from_millis(i32::MAX as u64);

/// A connection made and checked.
pub(crate) struct Connected {
    pub(crate) client: Client,
    pub(crate) server: Server,
    /// The task that reads and writes the connection. To abort it closes the
    /// connection, and each call that waits on it then fails.
    pub(crate) driver: tokio::task::AbortHandle,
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
    connect_timeout: Duration,
    options: String,
    /// The connection's `tcp_user_timeout`, which Linux alone has.
    unacknowledged: Duration,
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

/// The TLS settings every connection uses: `profile`'s (X25519MLKEM768
/// first), `secrets.roots` as the only trust anchors, and the client
/// certificate when there is one.
pub(crate) fn tls_config(
    secrets: &Secrets,
    profile: Profile,
) -> Result<ClientConfig, StorageError> {
    let builder = profile
        .client_builder()
        .map_err(|e| StorageError(format!("catalog.postgres: TLS cannot be set up: {e}")))?
        .with_root_certificates(secrets.roots.clone());
    let mut config = match &secrets.client {
        None => builder.with_no_client_auth(),
        Some((chain, key)) => builder
            .with_client_auth_cert(chain.clone(), key.clone_key())
            .map_err(|e| {
                StorageError(format!(
                    "catalog.postgres.client_key_file: the key cannot be used with \
                     catalog.postgres.client_cert_file: {e}"
                ))
            })?,
    };
    crate::tls::unapproved::watch(&mut config);
    Ok(config)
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
        let tls = MakeRustlsConnect::new(tls_config(&secrets, settings.tls_profile)?);
        Ok(Connector {
            targets,
            dbname: settings.dbname.clone(),
            user: settings.user.clone(),
            password: secrets.password,
            tls,
            connect_timeout: settings.connect_timeout,
            options: session_options(settings.statement_timeout, settings.lock_timeout),
            unacknowledged: (settings.lock_timeout + LOCK_MARGIN).clamp(UNACKNOWLEDGED, LONGEST),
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
            // How long a peer may be gone without a word before its calls
            // fail: the kernel's defaults are 2 hours, or 15 minutes with
            // bytes sent. These count packets that nobody acknowledges. The
            // peer's kernel acknowledges them however long a statement runs,
            // so none is cut for being slow.
            .keepalives_idle(KEEPALIVE_IDLE)
            .keepalives_interval(KEEPALIVE_INTERVAL)
            .keepalives_retries(KEEPALIVE_RETRIES)
            .tcp_user_timeout(self.unacknowledged)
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
            .map_err(|e| why(&e))?;
        drop(config);
        let driver = tokio::spawn(async move {
            // An error here closes the client, which its next call reports.
            let _closed = connection.await;
        })
        .abort_handle();
        let server = check(&client, target, self.purpose).await?;
        Ok(Connected {
            client,
            server,
            driver,
        })
    }
}

/// Why `e` refused a connection, with what to change where that is known.
fn why(e: &tokio_postgres::Error) -> String {
    let text = with_causes(e);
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
                         pg_backend_pid(), current_user, \
                         current_setting('server_version_num') FROM pg_roles r \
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
        version_num: text(7).parse().map_err(|_| {
            "the server cannot be checked: server_version_num is not a number".to_owned()
        })?,
    })
}

#[cfg(test)]
mod version_tests {
    use super::unsupported;

    #[test]
    fn a_release_before_18_is_named_as_not_supported() {
        assert_eq!(
            unsupported(160_015).as_deref(),
            Some("PostgreSQL 16 is not supported; 18 is"),
            "16.15 is named by its major release"
        );
        assert_eq!(
            unsupported(170_009).as_deref(),
            Some("PostgreSQL 17 is not supported; 18 is"),
            "17 is not supported either"
        );
    }

    #[test]
    fn release_18_and_later_are_no_problem() {
        assert_eq!(unsupported(180_000), None, "18.0");
        assert_eq!(unsupported(180_006), None, "18.6");
        assert_eq!(unsupported(190_001), None, "a later release is not refused");
    }
}

/// The key exchange of [`tls_config`] against a stand-in PostgreSQL TLS
/// server, in memory: X25519MLKEM768 with a server that has it (PostgreSQL
/// built with OpenSSL 3.5 or later), a classical group otherwise.
#[cfg(test)]
mod key_exchange_tests {
    use std::sync::Arc;

    use rustls::crypto::aws_lc_rs::kx_group;
    use rustls::{HandshakeKind, NamedGroup, ProtocolVersion};

    use super::{Profile, Secrets, tls_config};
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
        let client = tls_config(&secrets, Profile::Hybrid).map_err(|e| e.0)?;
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

    /// The catalog client keeps to `tls.profile = "approved"`: a server with
    /// X25519 alone, as PostgreSQL 18 with `ssl_groups = 'X25519'`, is not
    /// spoken to, and PostgreSQL 18's default groups are met on secp256r1,
    /// with no retry: the first ClientHello carries a share for it.
    #[test]
    fn the_catalog_client_keeps_to_the_approved_profile() {
        let pki = Pki::new();
        let with = |groups: &[&'static dyn rustls::crypto::SupportedKxGroup]| {
            let secrets = Secrets {
                password: None,
                roots: pki.roots(),
                client: None,
            };
            let client = tls_config(&secrets, Profile::Approved).map_err(|e| e.0)?;
            handshake(peer_server(&pki, groups, BOTH), Arc::new(client))
        };
        let refused = with(&[kx_group::X25519]);
        assert!(refused.is_err(), "X25519 alone is refused: {refused:?}");
        assert_agreed(
            &with(&[kx_group::X25519, kx_group::SECP256R1]),
            NamedGroup::secp256r1,
            Some(HandshakeKind::Full),
        );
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

    /// A server before OpenSSL 3.5, with PostgreSQL 18's default groups
    /// (`X25519:prime256v1`): X25519, with no retry, because the first
    /// ClientHello also carries an X25519 share.
    #[test]
    fn the_catalog_client_meets_a_classical_server_on_x25519() {
        let pki = Pki::new();
        let agreed = with_server(&pki, &pki, &[kx_group::X25519, kx_group::SECP256R1], BOTH);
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
}
