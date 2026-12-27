// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The server's configuration: one TOML file. A configuration error stops
//! the start and names its key, and an unknown key is an error.

use std::collections::BTreeSet;
use std::fmt;
use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use vcon::verify::Algorithm;

use crate::api::ConnectionLimits;
use crate::audit::checkpoint::SignatureScheme;
use crate::plain_http::shown;
use crate::retention::Retention;
use crate::session::Origin;

/// The configuration `serve` runs with. Durations are written in whole
/// seconds and sizes in bytes; each must be more than zero, and each has a
/// default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The address and port `serve` listens on (`listen`).
    pub listen: SocketAddr,
    /// The file holding the server's PEM certificate chain (`tls.cert`).
    pub tls_cert: PathBuf,
    /// The file holding the server's PEM private key (`tls.key`).
    pub tls_key: PathBuf,
    /// The algorithms every TLS connection may use (`tls.profile` and
    /// `tls.allow_classical_tls`):
    /// `hybrid` unless configured.
    pub tls_profile: crate::tls::Profile,
    /// The data directory (`data_dir`).
    pub data_dir: PathBuf,
    /// The file holding the 32-byte master key (`master_key`): set with
    /// the master key file as the root (`key_wrap.backend = "file"`, the
    /// default), and None with a key backend, which refuses it.
    pub master_key: Option<PathBuf>,
    /// For tenants that set none; 7 years unless configured.
    pub retention_default: Retention,
    /// Time between purge sweeps; [`PURGE_INTERVAL`] unless configured.
    pub purge_interval: Duration,
    /// Age of the oldest work waiting for key rotation before `serve`
    /// warns; [`ROTATION_WARN`] unless configured.
    pub rotation_warn: Duration,
    /// The largest request body.
    pub body_limit: usize,
    /// The most bytes of bodies the server holds at once, of all requests
    /// and of the answers that are a vCon (`limits.body_memory`).
    pub body_memory: usize,
    /// The largest size gzip inflation may reach while a body is inspected.
    pub inflated_limit: u64,
    /// How long a request body may take to arrive.
    pub read_timeout: Duration,
    /// How long a connection may take over its handshake and its request
    /// heads and how long it may wait between requests
    /// (`limits.timeouts.handshake`, `first_head`, `head` and `idle`), and
    /// how many a listener holds at once (`limits.connections`).
    pub connection: ConnectionLimits,
    /// The async workers and the most blocking threads `serve` runs
    /// (`limits.workers`, `limits.blocking_threads`).
    pub threads: crate::runtime::Threads,
    /// Extension names accepted in `critical` and `must_support`.
    pub supported_critical: BTreeSet<String>,
    /// The MCP server's limits.
    pub mcp: crate::mcp::Limits,
    /// Whether search is on, and its bounds: the `[search]` table.
    pub search: crate::search::Settings,
    /// How many reports of a content-security-policy violation a listener
    /// takes in a minute, from every address and from one
    /// (`limits.csp_reports` and `limits.csp_reports_per_address`).
    pub reports: crate::api::ReportLimits,
    /// The request rates of one key and of one tenant (`[limits.rate]`),
    /// none unless configured.
    pub rates: RateLimits,
    /// The storage every tenant may keep unless its own quota says
    /// otherwise (`[limits.quota]`), none unless configured.
    pub quota: crate::limits::Quota,
    /// Where the data is kept.
    pub storage: Storage,
    /// How `export parquet` reaches a bucket: the `[export]` table.
    pub export: Export,
    /// Where the catalogs and the registry are kept: the `[catalog]` table.
    pub catalog: CatalogStore,
    /// The operator listener: the `[operator]` table. Without it, the one
    /// listener serves operator keys too.
    pub operator: Option<Operator>,
    /// The origin a browser reaches `listen` at (`public_origin`), which a
    /// request by session must come from. Without it, `listen` serves no
    /// session.
    pub public_origin: Option<Origin>,
    /// Whether a key may be made with no expiry (`keys.no_expiry`); true
    /// unless configured. Keys made earlier are not changed.
    pub keys_no_expiry: bool,
    /// How many days before its expiry a key is warned of in the log and
    /// counted in `vcon_keys_expiring_soon` (`keys.expiry_warning_days`),
    /// from 1 to 365; 31 unless configured.
    pub keys_expiry_warning_days: u32,
    /// The `[key_wrap]` table: the backend that holds the root key.
    pub key_wrap: KeyWrapSettings,
    /// The `[audit]` table: the audit checkpoint job and the anchor file.
    pub audit: AuditSettings,
    /// The `[backup]` table: whom backups are sealed to and what signs them.
    pub backup: BackupSettings,
    /// The `[signatures]` table: the keys and the algorithms whose
    /// signatures count, and whether a signed vCon needs one.
    pub signatures: SignatureSettings,
    /// The `[url_fetch]` table: where and how much the server fetches of
    /// the files a vCon refers to by `url`, for a tenant whose `url_fetch`
    /// is `require`; nothing unless `url_fetch.hosts` lists a host.
    pub url_fetch: crate::fetch::Settings,
    /// The `[decryption]` table's `key_dir`: the directory of the private
    /// keys the server opens each tenant's encrypted vCons with
    /// ([`crate::decryption`]); none unless configured.
    pub decryption_key_dir: Option<PathBuf>,
    /// Whether the operator has read the notice on recording law
    /// (`recording_law.acknowledged`); false unless configured, and a start
    /// then logs [`crate::recording_law::notice`]. It changes nothing else.
    pub recording_law_acknowledged: bool,
    /// Whether the server logs, once a minute, how long the tenant catalogs'
    /// connections were held, by job and class (`log.catalog_holds`); false
    /// unless configured.
    pub log_catalog_holds: bool,
    /// The `[fleet]` table: what this server tells the operator of several
    /// servers about itself. Off unless configured.
    pub fleet: FleetSettings,
    /// The SHA-256 of the file's bytes, in hex, for a configuration
    /// [`load`] read from a file; None for one [`parse`] read from text.
    pub source_sha256: Option<String>,
}

/// The `[fleet]` table: whether the operator listener serves the
/// inventory (`fleet.inventory`, false unless configured, and true only in
/// a build with the cargo feature `fleet`), and the name of the group of
/// servers the inventory reports this one in (`fleet.group`, none unless
/// configured).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FleetSettings {
    /// Whether `GET /admin/inventory` is served.
    pub inventory: bool,
    /// The operator's name for the group this server is in.
    pub group: Option<String>,
}

/// The longest `fleet.group`, in bytes.
pub const FLEET_GROUP_MAX: usize = 64;

/// The `[fleet]` table, checked: `inventory = true` needs a build with the
/// cargo feature `fleet`, and a group is 1 to [`FLEET_GROUP_MAX`] bytes of
/// ASCII letters, digits, `.`, `_` and `-`, so it names a group and
/// nothing else.
fn fleet(raw: RawFleet) -> Result<FleetSettings, ConfigError> {
    let inventory = raw.inventory.unwrap_or(false);
    if inventory && !cfg!(feature = "fleet") {
        return Err(ConfigError(
            "fleet.inventory: this build has no fleet support: build vcon-server with the \
             cargo feature fleet, as the release binaries are"
                .to_owned(),
        ));
    }
    if let Some(group) = &raw.group {
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        if group.is_empty() || group.len() > FLEET_GROUP_MAX || !group.chars().all(allowed) {
            return Err(ConfigError(format!(
                "fleet.group: {group:?} must be 1 to {FLEET_GROUP_MAX} ASCII letters, digits, \
                 '.', '_' or '-'"
            )));
        }
    }
    Ok(FleetSettings {
        inventory,
        group: raw.group,
    })
}

/// The `[signatures]` table: a JWK Set of public keys
/// (`signatures.trusted_keys`), the algorithms they may use
/// (`signatures.algorithms`), whether a signed vCon is refused unless one of
/// them signed it (`signatures.require`), and whether an unsigned one is
/// refused too (`signatures.refuse_unsigned`), both false unless configured.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct SignatureSettings {
    /// The file of public keys; none unless configured.
    pub trusted_keys: Option<PathBuf>,
    /// The algorithms allowed; None, as unless configured, allows every one
    /// the server checks.
    pub algorithms: Option<Vec<Algorithm>>,
    /// Whether a signed vCon must verify with one of those keys.
    pub require: bool,
    /// Whether every vCon must be signed; only with `require`.
    pub refuse_unsigned: bool,
}

/// The `[signatures]` table, checked. The key file is an absolute path,
/// `require` and `algorithms` need keys to check against, and each
/// algorithm is one the server checks.
fn signatures(raw: RawSignatures) -> Result<SignatureSettings, ConfigError> {
    if let Some(file) = &raw.trusted_keys
        && !file.is_absolute()
    {
        return Err(ConfigError(
            "signatures.trusted_keys must be an absolute path".to_owned(),
        ));
    }
    let require = raw.require.unwrap_or(false);
    if require && raw.trusted_keys.is_none() {
        return Err(ConfigError(
            "signatures.require needs signatures.trusted_keys: with no key, every signed vCon \
             would be refused"
                .to_owned(),
        ));
    }
    let refuse_unsigned = raw.refuse_unsigned.unwrap_or(false);
    if refuse_unsigned && !require {
        return Err(ConfigError(
            "signatures.refuse_unsigned needs signatures.require = true: alone, it would take a \
             vCon signed by anyone"
                .to_owned(),
        ));
    }
    let algorithms = raw.algorithms.map(signature_algorithms).transpose()?;
    if algorithms.is_some() && raw.trusted_keys.is_none() {
        return Err(ConfigError(
            "signatures.algorithms needs signatures.trusted_keys: with no key, no signature is \
             checked"
                .to_owned(),
        ));
    }
    Ok(SignatureSettings {
        trusted_keys: raw.trusted_keys,
        algorithms,
        require,
        refuse_unsigned,
    })
}

impl Config {
    /// This configuration for the restored data directory `dir`: only what
    /// opens it is kept, the root key. Its objects are read from its own
    /// files and its catalogs are its own, whatever storage the file names:
    /// a live bucket must never stand in for a backup.
    #[must_use]
    pub fn for_restored(self, dir: PathBuf) -> Config {
        Config {
            data_dir: dir,
            storage: Storage::default(),
            catalog: CatalogStore::default(),
            audit: AuditSettings::default(),
            ..self
        }
    }
}

/// The most recipients one backup is sealed to.
pub const SEAL_TO_MOST: usize = 16;

/// A public key backups are sealed to (`backup.recipients`): its file, and
/// the id that file must have, so that another key put in its place is
/// refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    /// The public key's file.
    pub file: PathBuf,
    /// The key's id, as `backup keygen` prints it.
    pub id: crate::seal::Hex<48>,
}

/// The `[backup]` table: the public keys a backup is sealed to
/// (`backup.recipients`), whether one is enough
/// (`backup.single_recipient`), the key that signs it
/// (`backup.signing_key`), and whether a backup that is not sealed is
/// refused (`backup.require_sealed`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BackupSettings {
    /// The public seal keys; none unless configured.
    pub recipients: Vec<Recipient>,
    /// Whether one recipient is enough, whose lost key loses every backup;
    /// false unless configured.
    pub single_recipient: bool,
    /// The file of the private signing key, outside the data directory;
    /// none unless configured.
    pub signing_key: Option<PathBuf>,
    /// Whether `backup` refuses to write a plain copy; false unless
    /// configured.
    pub require_sealed: bool,
}

/// The `[backup]` table, checked. The signing key is outside `data_dir`,
/// whose copies would otherwise carry the key that proves them.
fn backup(raw: RawBackup, data_dir: &Path) -> Result<BackupSettings, ConfigError> {
    let single_recipient = raw.single_recipient.unwrap_or(false);
    let mut recipients: Vec<Recipient> = Vec::new();
    for RawRecipient { file, id } in raw.recipients.unwrap_or_default() {
        if !file.is_absolute() {
            return Err(ConfigError(
                "backup.recipients: each file must be an absolute path".to_owned(),
            ));
        }
        let id = crate::seal::Hex::parse(&id).ok_or_else(|| {
            ConfigError(format!(
                "backup.recipients: the id of {} is not 96 lower-case hex digits, as `backup \
                 keygen` prints it",
                file.display()
            ))
        })?;
        if recipients.iter().any(|r| r.id == id) {
            return Err(ConfigError(format!(
                "backup.recipients names the key {id} twice"
            )));
        }
        recipients.push(Recipient { file, id });
    }
    if recipients.len() > SEAL_TO_MOST {
        return Err(ConfigError(format!(
            "backup.recipients names {} keys: a backup is sealed to {SEAL_TO_MOST} at most",
            recipients.len()
        )));
    }
    if recipients.len() == 1 && !single_recipient {
        return Err(ConfigError(
            "backup.recipients names one key: if it is lost, every backup is lost. Add a second \
             custodian's key, or set backup.single_recipient = true"
                .to_owned(),
        ));
    }
    match &raw.signing_key {
        None if !recipients.is_empty() => {
            return Err(ConfigError(
                "backup.recipients needs backup.signing_key: a sealed backup is signed; make the \
                 key with `vcon-server backup keygen --signing`"
                    .to_owned(),
            ));
        }
        Some(file) if !file.is_absolute() => {
            return Err(ConfigError(
                "backup.signing_key must be an absolute path".to_owned(),
            ));
        }
        Some(file) if lexical(file).starts_with(lexical(data_dir)) => {
            return Err(ConfigError(
                "backup.signing_key is inside data_dir: every copy of the data directory would \
                 hold the key that signs backups; keep it outside"
                    .to_owned(),
            ));
        }
        _ => {}
    }
    Ok(BackupSettings {
        recipients,
        single_recipient,
        signing_key: raw.signing_key,
        require_sealed: raw.require_sealed.unwrap_or(false),
    })
}

/// The algorithms `signatures.algorithms` names, at least one.
fn signature_algorithms(names: Vec<String>) -> Result<Vec<Algorithm>, ConfigError> {
    if names.is_empty() {
        return Err(ConfigError(
            "signatures.algorithms is empty: with none allowed, no signature verifies".to_owned(),
        ));
    }
    names
        .iter()
        .map(|name| {
            Algorithm::named(name).ok_or_else(|| {
                let known: Vec<_> = Algorithm::ALL.iter().map(|alg| alg.name()).collect();
                ConfigError(format!(
                    "signatures.algorithms: {name:?} is not one of {}",
                    known.join(", ")
                ))
            })
        })
        .collect()
}

/// The `[url_fetch]` table, checked: each host is a lower-case DNS name or
/// `*.` and one, and each number is more than zero.
fn url_fetch(raw: RawUrlFetch) -> Result<crate::fetch::Settings, ConfigError> {
    let hosts = raw.hosts.unwrap_or_default();
    if let Some(bad) = hosts
        .iter()
        .find(|host| !crate::fetch::is_host_pattern(host))
    {
        return Err(ConfigError(format!(
            "url_fetch.hosts: {bad:?} is not a host name in lower case, or *. and one"
        )));
    }
    let max_files = match raw.max_files {
        None => crate::fetch::MAX_FILES,
        Some(files) => usize::try_from(positive("url_fetch.max_files", files)?)
            .map_err(|_| ConfigError("url_fetch.max_files is too large".to_owned()))?,
    };
    Ok(crate::fetch::Settings {
        hosts,
        max_bytes: match raw.max_bytes {
            None => crate::fetch::MAX_BYTES,
            Some(bytes) => positive("url_fetch.max_bytes", bytes)?,
        },
        timeout: seconds(
            "url_fetch.timeout_seconds",
            raw.timeout_seconds,
            crate::fetch::TIMEOUT,
        )?,
        max_files,
    })
}

/// The `[audit]` table: how often the checkpoint job signs each audit log,
/// how long a counted record stays open before a count may close it, and
/// the anchor file (`[audit.anchor]`) each server checkpoint is appended to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AuditSettings {
    /// Time between checkpoint runs (`audit.checkpoint_interval`, 60
    /// seconds unless configured).
    pub checkpoint_interval: Duration,
    /// How long a counted record stays open (`audit.close_after`, 120
    /// seconds unless configured).
    pub close_after: Duration,
    /// What the checkpoints are signed with (`audit.signature_algorithm`,
    /// `ed25519` unless configured).
    pub signature_algorithm: SignatureScheme,
    /// The file outside the data directory that each server checkpoint is
    /// appended to (`audit.anchor.file`); none unless configured.
    pub anchor: Option<PathBuf>,
}

impl Default for AuditSettings {
    fn default() -> AuditSettings {
        AuditSettings {
            checkpoint_interval: Duration::from_secs(60),
            close_after: Duration::from_secs(120),
            signature_algorithm: SignatureScheme::Ed25519,
            anchor: None,
        }
    }
}

/// The `[limits.rate]` table: the rate of one key (`key`, `key_burst`)
/// and of every key and session of one tenant (`tenant`,
/// `tenant_burst`); None does not limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RateLimits {
    /// Each key's rate.
    pub key: Option<crate::limits::Rate>,
    /// Each tenant's rate.
    pub tenant: Option<crate::limits::Rate>,
}

/// The `[key_wrap]` table. The root key is held by the master key file
/// `master_key` (`backend = "file"`), or by the transit engine of
/// HashiCorp Vault or OpenBao (`vault-transit`, `openbao-transit`, each
/// with its table); the other backends are refused by name.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct KeyWrapSettings {
    /// The key backend that holds the root (`key_wrap.backend`); None for
    /// the master key file.
    pub backend: Option<crate::key_wrap::blob::BackendKind>,
    /// The `[key_wrap.vault-transit]` table.
    pub vault_transit: Option<TransitSettings>,
    /// The `[key_wrap.openbao-transit]` table.
    pub openbao_transit: Option<TransitSettings>,
    /// How many tenant keys a start unwraps at once
    /// (`key_wrap.start_parallel`, 1 to 64, 8 unless configured).
    pub start_parallel: usize,
    /// How long a tenant's Store, and so its keys, stays open unused
    /// (`key_wrap.idle_close_after`, 1 to 31536000 seconds); none unless
    /// configured.
    pub idle_close_after: Option<std::time::Duration>,
    /// How many tenants' Stores may be open at once
    /// (`key_wrap.max_open_tenants`, 1 to 1000000); none unless configured.
    pub max_open_tenants: Option<std::num::NonZeroUsize>,
}

impl Default for KeyWrapSettings {
    fn default() -> KeyWrapSettings {
        KeyWrapSettings {
            backend: None,
            vault_transit: None,
            openbao_transit: None,
            start_parallel: 8,
            idle_close_after: None,
            max_open_tenants: None,
        }
    }
}

impl KeyWrapSettings {
    /// The table of the transit backend `kind`, when the file has it; None
    /// for a kind that is not a transit engine.
    #[must_use]
    pub fn transit(&self, kind: crate::key_wrap::blob::BackendKind) -> Option<&TransitSettings> {
        use crate::key_wrap::blob::BackendKind;
        match kind {
            BackendKind::VaultTransit => self.vault_transit.as_ref(),
            BackendKind::OpenbaoTransit => self.openbao_transit.as_ref(),
            _ => None,
        }
    }

    /// The bounds on open Stores these settings give the registry.
    #[must_use]
    pub fn cache_bounds(&self) -> crate::tenants::CacheBounds {
        crate::tenants::CacheBounds {
            idle_close_after: self.idle_close_after,
            max_open_tenants: self.max_open_tenants,
        }
    }
}

/// A transit engine's key: the `[key_wrap.vault-transit]` or
/// `[key_wrap.openbao-transit]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TransitSettings {
    /// Which service: `vault-transit` or `openbao-transit`.
    pub kind: crate::key_wrap::blob::BackendKind,
    /// The service's URL, such as `https://bao.example.com:8200`, with no
    /// path.
    pub address: String,
    /// Where the transit engine is mounted (`mount`, `transit` unless
    /// configured).
    pub mount: String,
    /// The name of the engine's key (`key`).
    pub key: String,
    /// The file holding the token each request sends (`token_file`),
    /// read at each request.
    pub token_file: PathBuf,
    /// PEM certificates of the authorities trusted for the service's TLS
    /// certificate, in place of the system's (`ca_file`).
    pub ca_file: Option<PathBuf>,
    /// Accept an `http://` address on this machine (`allow_http`).
    pub allow_http: bool,
    /// How long one request may take (`timeout`).
    pub timeout: Duration,
}

impl TransitSettings {
    /// The table's name, as errors give it: `key_wrap.<kind>`.
    #[must_use]
    pub fn table(&self) -> &'static str {
        match self.kind {
            crate::key_wrap::blob::BackendKind::VaultTransit => "key_wrap.vault-transit",
            _ => "key_wrap.openbao-transit",
        }
    }
}

/// The operator listener: the `[operator]` table. With it, `serve` listens
/// on a second address that serves operator keys only, and `listen` serves
/// tenant keys only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operator {
    /// The address and port of the operator listener (`operator.listen`).
    pub listen: SocketAddr,
    /// Its certificate chain (`operator.tls.cert`), or `tls.cert` when the
    /// table has no `[operator.tls]`.
    pub tls_cert: PathBuf,
    /// Its private key (`operator.tls.key`), or `tls.key` when the table
    /// has no `[operator.tls]`.
    pub tls_key: PathBuf,
    /// The origin a browser reaches the operator listener at
    /// (`operator.public_origin`). Without it, that listener serves no
    /// session.
    pub public_origin: Option<Origin>,
}

/// Whether two listening addresses would take the same socket: the same
/// port, other than the port 0 that asks the system for a free one, on
/// the same address, or on addresses of one family of which one is the
/// unspecified address, which takes every address of the family.
#[must_use]
pub fn same_socket(a: SocketAddr, b: SocketAddr) -> bool {
    a.port() == b.port()
        && a.port() != 0
        && (a.ip() == b.ip()
            || (a.is_ipv4() == b.is_ipv4() && (a.ip().is_unspecified() || b.ip().is_unspecified())))
}

/// Where the catalogs and the registry are kept: `catalog.backend`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CatalogStore {
    /// SQLCipher files in `data_dir`.
    #[default]
    Local,
    /// A PostgreSQL database, reached over TLS: `[catalog.postgres]`.
    Postgres(Box<PostgresSettings>),
}

/// How to reach the PostgreSQL database: the `[catalog.postgres]` table.
/// TLS, with the server's certificate chain and host name verified, is the
/// only way it is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostgresSettings {
    /// The servers' host names or IP addresses, tried in order.
    pub hosts: Vec<String>,
    /// The TCP port of every host.
    pub port: u16,
    /// The database.
    pub dbname: String,
    /// The role the server logs in as.
    pub user: String,
    /// PEM certificates of the authorities trusted for the servers' TLS
    /// certificates, in place of the system's; None trusts the system's.
    pub ca_file: Option<PathBuf>,
    /// The file holding the role's password, for SCRAM with channel binding.
    pub password_file: Option<PathBuf>,
    /// The file holding the PEM client certificate chain.
    pub client_cert_file: Option<PathBuf>,
    /// The file holding the client certificate's PEM private key.
    pub client_key_file: Option<PathBuf>,
    /// The most connections open at once.
    pub pool: u32,
    /// How long a connection, or a wait for a free one, may take.
    pub connect_timeout: Duration,
    /// The longest a statement may run (PostgreSQL's `statement_timeout`).
    pub statement_timeout: Duration,
    /// The longest a statement may wait for a lock (`lock_timeout`).
    pub lock_timeout: Duration,
    /// The algorithms its TLS connections may use: the server's
    /// `tls.profile`.
    pub tls_profile: crate::tls::Profile,
}

/// The `[export]` table.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Export {
    /// How an `s3://` target is reached (`[export.s3]`); None takes
    /// `[storage.s3]`'s service and keys.
    pub s3: Option<ExportS3>,
}

/// How to reach the S3-compatible service an export writes to: every key
/// of `[storage.s3]` but the bucket and prefix, which `--to` names, and
/// `allow_versioning`, which only the server's own storage reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportS3 {
    /// The service's URL; None is AWS S3 for the region.
    pub endpoint: Option<String>,
    /// The region, used in request signing.
    pub region: String,
    /// The bucket in the path, not in the host name.
    pub path_style: bool,
    /// The access key id; None uses the AWS default credential chain.
    pub access_key_id: Option<String>,
    /// The file holding the secret access key.
    pub secret_access_key_file: Option<PathBuf>,
    /// Accept an `http://` endpoint on this machine.
    pub allow_http: bool,
    /// PEM certificates of the authorities trusted for the endpoint's TLS
    /// certificate, in place of the system's.
    pub ca_file: Option<PathBuf>,
    /// How long one request may take.
    pub timeout: Duration,
    /// The algorithms its TLS connections may use: the server's
    /// `tls.profile`.
    pub tls_profile: crate::tls::Profile,
}

impl ExportS3 {
    /// The settings for `bucket` under `prefix` on this service.
    #[must_use]
    pub fn for_bucket(&self, bucket: &str, prefix: &str) -> S3Settings {
        S3Settings {
            endpoint: self.endpoint.clone(),
            region: self.region.clone(),
            bucket: bucket.to_owned(),
            prefix: prefix.to_owned(),
            path_style: self.path_style,
            access_key_id: self.access_key_id.clone(),
            secret_access_key_file: self.secret_access_key_file.clone(),
            allow_http: self.allow_http,
            ca_file: self.ca_file.clone(),
            allow_versioning: false,
            timeout: self.timeout,
            tls_profile: self.tls_profile,
        }
    }
}

impl From<&S3Settings> for ExportS3 {
    /// The service and keys of `[storage.s3]`.
    fn from(s: &S3Settings) -> ExportS3 {
        ExportS3 {
            endpoint: s.endpoint.clone(),
            region: s.region.clone(),
            path_style: s.path_style,
            access_key_id: s.access_key_id.clone(),
            secret_access_key_file: s.secret_access_key_file.clone(),
            allow_http: s.allow_http,
            ca_file: s.ca_file.clone(),
            timeout: s.timeout,
            tls_profile: s.tls_profile,
        }
    }
}

/// Why the storage the configuration names cannot be used: the message says
/// which setting or step.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub struct StorageError(pub String);

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StorageError {}

/// Where the server keeps its data: the `[storage]` table. A file without
/// it keeps everything in `data_dir`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Storage {
    /// Where the sealed vCon objects are kept.
    pub objects: ObjectStore,
    /// Parquet storage, `[storage.parquet]`: the objects in the bucket are
    /// packed into Parquet files. None: they stay objects.
    pub parquet: Option<ParquetSettings>,
}

/// The `[storage.parquet]` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParquetSettings {
    /// Time from the end of one pack run to the start of the next.
    pub pack_interval: Duration,
    /// The largest sealed object packed, in bytes; a larger one stays an
    /// object.
    pub pack_limit: u64,
    /// How long an older manifest, and a file a compaction stopped naming,
    /// stays for readers outside the server.
    pub reader_grace: Duration,
}

/// How long an older manifest, and a file a compaction stopped naming,
/// stays for readers outside the server unless configured: 15 minutes.
pub const READER_GRACE: Duration = Duration::from_secs(900);

/// Time between pack runs unless configured.
pub const PACK_INTERVAL: Duration = Duration::from_secs(300);

/// The largest sealed object packed unless configured: 16 MiB, the default
/// largest request body.
pub const PACK_LIMIT: u64 = 16 << 20;

/// Where the sealed vCon objects are kept: `storage.objects`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ObjectStore {
    /// Files under `data_dir`, beside each tenant's catalog.
    #[default]
    Local,
    /// An S3-compatible bucket.
    S3(S3Settings),
}

/// How to reach the bucket: the `[storage.s3]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Settings {
    /// The service's URL; None is AWS S3 for the region.
    pub endpoint: Option<String>,
    /// The region, used in request signing.
    pub region: String,
    /// The bucket, which must exist.
    pub bucket: String,
    /// Written before `tenants/` in every object's name.
    pub prefix: String,
    /// The bucket in the path, not in the host name.
    pub path_style: bool,
    /// The access key id; None uses the AWS default credential chain.
    pub access_key_id: Option<String>,
    /// The file holding the secret access key.
    pub secret_access_key_file: Option<PathBuf>,
    /// Accept an `http://` endpoint on this machine.
    pub allow_http: bool,
    /// PEM certificates of the authorities trusted for the endpoint's
    /// TLS certificate, in place of the system's; None trusts the system's.
    pub ca_file: Option<PathBuf>,
    /// Start even though the bucket has versioning on.
    pub allow_versioning: bool,
    /// How long one request may take.
    pub timeout: Duration,
    /// The algorithms its TLS connections may use: the server's
    /// `tls.profile`.
    pub tls_profile: crate::tls::Profile,
}

/// Time between purge sweeps unless configured: a version is purged
/// within an hour of falling due.
pub const PURGE_INTERVAL: Duration = Duration::from_secs(3600);

/// Age of the oldest work waiting for key rotation before `serve` warns,
/// unless configured: 30 days.
pub const ROTATION_WARN: Duration = Duration::from_secs(30 * 86_400);

/// The largest request body unless configured: 16 MiB. The largest of
/// 34,885 vCon files measured (public datasets and recorded test calls) was
/// 5,141,813 bytes, a two-minute recording held inline; nearly all of their
/// recordings are referenced by URL instead.
pub const BODY_LIMIT: usize = 16 << 20;

/// The bodies held at once unless configured: 256 MiB, or four of the
/// largest request when that is more, so that a tenant, which may have half
/// of it, can store two at a time.
pub const BODY_MEMORY: usize = 256 << 20;

/// The most bytes one request holds: its body twice, since a body that is
/// stored has its sealed copy beside it, and with it one file it is checked
/// with, when files are fetched.
fn largest_held(body_limit: usize, url_fetch: &crate::fetch::Settings) -> usize {
    let file = if url_fetch.hosts.is_empty() {
        0
    } else {
        usize::try_from(url_fetch.max_bytes).unwrap_or(usize::MAX)
    };
    body_limit.saturating_mul(2).saturating_add(file)
}

impl Config {
    /// The most bytes one request holds of [`Config::body_memory`].
    #[must_use]
    pub fn largest_held(&self) -> usize {
        largest_held(self.body_limit, &self.url_fetch)
    }
}

/// `limits.body_memory`: room for at least one of the largest requests.
fn body_memory(value: Option<u64>, largest: usize) -> Result<usize, ConfigError> {
    let Some(value) = value else {
        return Ok(BODY_MEMORY.max(largest.saturating_mul(4)));
    };
    let bytes = usize::try_from(positive("limits.body_memory", value)?)
        .map_err(|_| ConfigError("limits.body_memory is too large".to_owned()))?;
    if bytes < largest {
        return Err(ConfigError(format!(
            "limits.body_memory must be at least {largest}, and is {bytes}: it must hold a body \
             of limits.body twice, and with url_fetch.hosts a file of url_fetch.max_bytes \
             beside it"
        )));
    }
    Ok(bytes)
}

/// The largest inflation unless configured: four times [`BODY_LIMIT`], so
/// any vCon accepted plain is also accepted gzipped, with room left for
/// gzipped payloads inside its signed layers.
pub const INFLATED_LIMIT: u64 = 4 * BODY_LIMIT as u64;

/// How long a request body may take to arrive unless configured: a body at
/// [`BODY_LIMIT`] needs about 2.2 Mbit/s.
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// A configuration that could not be read, naming the key at fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// Every top-level key of the configuration file, in the order of the
/// fields of the private `Raw` it is read into.
/// [`crate::cli_files`] tells this file from a client file by them.
pub const SERVER_KEYS: &[&str] = &[
    "listen",
    "tls",
    "data_dir",
    "master_key",
    "retention_default",
    "purge_interval",
    "rotation_warn",
    "limits",
    "supported_critical",
    "mcp",
    "search",
    "storage",
    "export",
    "catalog",
    "operator",
    "public_origin",
    "keys",
    "key_wrap",
    "audit",
    "backup",
    "signatures",
    "url_fetch",
    "decryption",
    "recording_law",
    "fleet",
    "log",
];

/// The top-level keys every configuration file has.
pub const REQUIRED_SERVER_KEYS: &[&str] = &["listen", "tls", "data_dir", "master_key"];

/// Reads the configuration file at `path`.
///
/// # Errors
///
/// A [`ConfigError`] naming the file if it cannot be read, or any error
/// [`parse`] gives for its text; for a client file, one that says so
/// ([`crate::cli_files::wrong_kind`]).
pub fn load(path: &Path) -> Result<Config, ConfigError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| ConfigError(format!("{}: {e}", path.display())))?;
    let mut config = parse(&text).map_err(|e| {
        crate::cli_files::wrong_kind(path, &text, crate::cli_files::Kind::Server)
            .map_or(e, ConfigError)
    })?;
    config.source_sha256 = Some(crate::audit::chain::hex(&crate::crypto::sha256(
        text.as_bytes(),
    )));
    Ok(config)
}

/// What a refusal says to a server with no certificate: there is no plain
/// HTTP listener, and the two ways to a certificate, one a command to run.
pub(crate) const NEEDS_CERTIFICATE: &str = "the server speaks HTTPS only and has no plain HTTP \
    mode: set tls.cert and tls.key to a certificate you have, or make one for a first try or a \
    private network with `vcon-server cert create --name vcon.example.com --dir /etc/vcon-server`, \
    the name being the one clients use";

/// Reads a configuration from its TOML text.
///
/// # Errors
///
/// A [`ConfigError`] naming the key at fault: text that is not TOML, an
/// unknown key, a required key missing, or a value of the wrong type or
/// not more than zero.
pub fn parse(text: &str) -> Result<Config, ConfigError> {
    let raw: Raw = crate::toml_file::read(text)?;
    let raw_tls = raw
        .tls
        .ok_or_else(|| ConfigError(format!("missing field `tls`: {NEEDS_CERTIFICATE}")))?;
    let tls_profile =
        crate::tls::Profile::chosen(raw_tls.profile.as_deref(), raw_tls.allow_classical_tls)
            .map_err(|why| ConfigError(format!("tls.profile: {why}")))?;
    // A catalog in PostgreSQL needs S3, which not every profile allows: its
    // refusal comes first, naming the catalog (crate::tls).
    if raw.catalog.backend.as_deref() == Some("postgres") {
        tls_profile.refuse_postgres_catalog().map_err(ConfigError)?;
    }
    let storage = storage(raw.storage, tls_profile)?;
    // Not every profile allows S3 (crate::tls).
    if matches!(storage.objects, ObjectStore::S3(_)) {
        tls_profile.refuse_s3("storage.s3").map_err(ConfigError)?;
    }
    if raw.export.s3.is_some() {
        tls_profile.refuse_s3("export.s3").map_err(ConfigError)?;
    }
    let catalog = catalog(raw.catalog, &storage, tls_profile)?;
    let retention_default = match raw.retention_default {
        None => Retention::Years(7),
        Some(text) => Retention::parse(&text).ok_or_else(|| {
            ConfigError(format!(
                "retention_default: {text:?} is not a period such as 7y, 18m or 90d"
            ))
        })?,
    };
    let tls = (raw_tls.cert, raw_tls.key);
    let public_origin = origin("public_origin", raw.public_origin)?;
    let body_limit = match raw.limits.body {
        None => BODY_LIMIT,
        Some(body) => usize::try_from(positive("limits.body", body)?)
            .map_err(|_| ConfigError("limits.body is too large".to_owned()))?,
    };
    let inflated_limit = match raw.limits.inflated {
        None => INFLATED_LIMIT,
        Some(inflated) => positive("limits.inflated", inflated)?,
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
    let search = search_settings(&raw.search, inflated_limit, cores)?;
    let mcp = mcp_limits(&raw.mcp)?;
    answers_fit(&search, &mcp)?;
    let key_wrap = key_wrap(raw.key_wrap)?;
    let master_key = master_key(raw.master_key, &key_wrap, &catalog)?;
    let audit = audit(raw.audit, &raw.data_dir)?;
    let backup = backup(raw.backup, &raw.data_dir)?;
    let signatures = signatures(raw.signatures)?;
    let url_fetch = url_fetch(raw.url_fetch)?;
    let body_memory = body_memory(raw.limits.body_memory, largest_held(body_limit, &url_fetch))?;
    if let Some(dir) = &raw.decryption.key_dir
        && !dir.is_absolute()
    {
        return Err(ConfigError(
            "decryption.key_dir must be an absolute path".to_owned(),
        ));
    }
    Ok(Config {
        listen: raw.listen,
        tls_cert: tls.0.clone(),
        tls_key: tls.1.clone(),
        tls_profile,
        data_dir: raw.data_dir,
        master_key,
        retention_default,
        purge_interval: seconds("purge_interval", raw.purge_interval, PURGE_INTERVAL)?,
        rotation_warn: seconds("rotation_warn", raw.rotation_warn, ROTATION_WARN)?,
        body_limit,
        body_memory,
        inflated_limit,
        read_timeout: seconds(
            "limits.timeouts.read",
            raw.limits.timeouts.read,
            READ_TIMEOUT,
        )?,
        // A body left unread by an early answer is read to its end up to
        // the largest body the server takes, so the close is clean.
        connection: ConnectionLimits {
            drain_bytes: body_limit as u64,
            ..connection_limits(&raw.limits)?
        },
        threads: threads(&raw.limits)?,
        rates: rate_limits(&raw.limits.rate)?,
        quota: quota(&raw.limits.quota)?,
        supported_critical: raw.supported_critical.into_iter().collect(),
        mcp,
        search,
        reports: report_limits(&raw.limits)?,
        storage,
        export: Export {
            s3: raw
                .export
                .s3
                .map(|raw| export_s3(raw, tls_profile))
                .transpose()?,
        },
        catalog,
        operator: operator(raw.operator, raw.listen, &tls, public_origin.as_ref())?,
        public_origin,
        keys_no_expiry: raw.keys.no_expiry.unwrap_or(true),
        keys_expiry_warning_days: expiry_warning_days(raw.keys.expiry_warning_days)?,
        key_wrap,
        audit,
        backup,
        signatures,
        url_fetch,
        decryption_key_dir: raw.decryption.key_dir,
        recording_law_acknowledged: raw.recording_law.acknowledged.unwrap_or(false),
        log_catalog_holds: raw.log.catalog_holds.unwrap_or(false),
        fleet: fleet(raw.fleet)?,
        source_sha256: None,
    })
}

/// `keys.expiry_warning_days`, from 1 to
/// [`MAX_EXPIRY_WARNING_DAYS`](crate::tenants::MAX_EXPIRY_WARNING_DAYS);
/// [`DEFAULT_EXPIRY_WARNING_DAYS`](crate::tenants::DEFAULT_EXPIRY_WARNING_DAYS)
/// when absent.
fn expiry_warning_days(value: Option<i64>) -> Result<u32, ConfigError> {
    use crate::tenants::{DEFAULT_EXPIRY_WARNING_DAYS, MAX_EXPIRY_WARNING_DAYS};
    match value {
        None => Ok(DEFAULT_EXPIRY_WARNING_DAYS),
        Some(days) => u32::try_from(days)
            .ok()
            .filter(|days| (1..=MAX_EXPIRY_WARNING_DAYS).contains(days))
            .ok_or_else(|| {
                ConfigError(format!(
                    "keys.expiry_warning_days is {days}: it must be from 1 to {MAX_EXPIRY_WARNING_DAYS} days"
                ))
            }),
    }
}

/// The `[audit]` table, checked. The anchor file is an absolute path
/// outside `data_dir`, so that a copy of the data directory put back does
/// not put back the anchor with it.
fn audit(raw: RawAudit, data_dir: &Path) -> Result<AuditSettings, ConfigError> {
    let defaults = AuditSettings::default();
    let anchor = match raw.anchor {
        None => None,
        Some(RawAnchor { file }) => {
            if !file.is_absolute() {
                return Err(ConfigError(
                    "audit.anchor.file must be an absolute path".to_owned(),
                ));
            }
            if lexical(&file).starts_with(lexical(data_dir)) {
                return Err(ConfigError(
                    "audit.anchor.file is inside data_dir: a copy of the data directory put \
                     back would put back the anchor file with it; keep it outside"
                        .to_owned(),
                ));
            }
            Some(file)
        }
    };
    let signature_algorithm = match raw.signature_algorithm {
        None => defaults.signature_algorithm,
        Some(name) => SignatureScheme::named(&name).ok_or_else(|| {
            let known = SignatureScheme::ALL.map(SignatureScheme::name);
            ConfigError(format!(
                "audit.signature_algorithm: {name:?} is not one of {}",
                known.join(", ")
            ))
        })?,
    };
    Ok(AuditSettings {
        checkpoint_interval: seconds(
            "audit.checkpoint_interval",
            raw.checkpoint_interval,
            defaults.checkpoint_interval,
        )?,
        close_after: seconds("audit.close_after", raw.close_after, defaults.close_after)?,
        signature_algorithm,
        anchor,
    })
}

/// `path` with its `.` components dropped and each `..` taking off the
/// component before it, without reading the file system.
fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The `[key_wrap]` table, checked.
fn key_wrap(raw: RawKeyWrap) -> Result<KeyWrapSettings, ConfigError> {
    use crate::key_wrap::blob::BackendKind;
    let backend = match raw.backend.filter(|name| name != "file") {
        None => None,
        Some(name) => match BackendKind::from_name(&name) {
            Some(kind @ (BackendKind::VaultTransit | BackendKind::OpenbaoTransit)) => Some(kind),
            Some(_) => {
                return Err(ConfigError(format!(
                    "key_wrap.backend = \"{name}\": this release keeps the root key in the \
                     master key file (backend = \"file\", with master_key) or in the transit \
                     engine of HashiCorp Vault or OpenBao (vault-transit, openbao-transit)"
                )));
            }
            None => {
                return Err(ConfigError(format!(
                    "key_wrap.backend = \"{name}\" is not a key backend: file, aws-kms, \
                     gcp-kms, azure-key-vault, vault-transit, openbao-transit or pkcs11"
                )));
            }
        },
    };
    let vault_transit = raw
        .vault_transit
        .map(|t| transit(BackendKind::VaultTransit, t))
        .transpose()?;
    let openbao_transit = raw
        .openbao_transit
        .map(|t| transit(BackendKind::OpenbaoTransit, t))
        .transpose()?;
    if let Some(kind) = backend {
        let has = match kind {
            BackendKind::VaultTransit => vault_transit.is_some(),
            _ => openbao_transit.is_some(),
        };
        if !has {
            return Err(ConfigError(format!(
                "key_wrap.backend = \"{kind}\" needs the [key_wrap.{kind}] table: the \
                 service's address, its key and the file of its token"
            )));
        }
    }
    let start_parallel = match raw.start_parallel {
        None => KeyWrapSettings::default().start_parallel,
        Some(n @ 1..=64) => usize::try_from(n).unwrap_or(1),
        Some(n) => {
            return Err(ConfigError(format!(
                "key_wrap.start_parallel = {n}: a start unwraps 1 to 64 tenant keys at once"
            )));
        }
    };
    let idle_close_after = match raw.idle_close_after {
        None => None,
        Some(n @ 1..=31_536_000) => Some(std::time::Duration::from_secs(n.unsigned_abs())),
        Some(n) => {
            return Err(ConfigError(format!(
                "key_wrap.idle_close_after = {n}: a tenant's Store closes after 1 to 31536000 \
                 seconds unused"
            )));
        }
    };
    let max_open_tenants = match raw.max_open_tenants {
        None => None,
        Some(n @ 1..=1_000_000) => {
            std::num::NonZeroUsize::new(usize::try_from(n).unwrap_or(1_000_000))
        }
        Some(n) => {
            return Err(ConfigError(format!(
                "key_wrap.max_open_tenants = {n}: 1 to 1000000 tenants' Stores may be open at once"
            )));
        }
    };
    Ok(KeyWrapSettings {
        backend,
        vault_transit,
        openbao_transit,
        start_parallel,
        idle_close_after,
        max_open_tenants,
    })
}

/// `master_key`, checked against the backend that holds the root: the
/// master key file needs it, and a key backend refuses it, as the file
/// would be a second root. A key backend also needs the catalogs in the
/// data directory: this release moves no registry in PostgreSQL to one.
fn master_key(
    raw: Option<PathBuf>,
    key_wrap: &KeyWrapSettings,
    catalog: &CatalogStore,
) -> Result<Option<PathBuf>, ConfigError> {
    let Some(kind) = key_wrap.backend else {
        return raw.map(Some).ok_or_else(|| {
            ConfigError(
                "missing field `master_key`: the file of the master key, which holds the root \
                 with key_wrap.backend = \"file\", the default"
                    .to_owned(),
            )
        });
    };
    if raw.is_some() {
        return Err(ConfigError(format!(
            "master_key is set, but key_wrap.backend = \"{kind}\" holds the root key: remove \
             master_key (rekey master --to-backend moves the data from the master key file)"
        )));
    }
    if !matches!(catalog, CatalogStore::Local) {
        return Err(ConfigError(format!(
            "key_wrap.backend = \"{kind}\" needs the catalogs in the data directory: this \
             release keeps the root of a registry in PostgreSQL in the master key file only"
        )));
    }
    Ok(None)
}

/// The most seconds one request to a transit engine may take.
const TRANSIT_TIMEOUT_MAX: i64 = 300;

/// A `[key_wrap.<kind>]` table of a transit engine, checked.
fn transit(
    kind: crate::key_wrap::blob::BackendKind,
    raw: RawTransit,
) -> Result<TransitSettings, ConfigError> {
    let table = format!("key_wrap.{kind}");
    let refused = |key: &str, why: &str| ConfigError(format!("{table}.{key}: {why}"));
    let allow_http = raw.allow_http.unwrap_or(false);
    let url = reqwest::Url::parse(&raw.address).map_err(|e| {
        refused(
            "address",
            &format!("{} is not a URL: {e}", shown(&raw.address)),
        )
    })?;
    match url.scheme() {
        "https" => {}
        "http" if raw.ca_file.is_some() => {
            return Err(refused(
                "address",
                &format!(
                    "{} is plain HTTP, which uses no certificate, but {table}.ca_file is set",
                    shown(&raw.address)
                ),
            ));
        }
        // The token and the key material travel in the request: plain HTTP
        // only to this host, for a test service.
        "http" if allow_http && crate::plain_http::may_reach(&url) => {}
        "http" if allow_http => {
            return Err(refused(
                "address",
                &format!(
                    "{} is plain HTTP to another machine; {}",
                    shown(&raw.address),
                    crate::plain_http::THIS_MACHINE
                ),
            ));
        }
        "http" => {
            return Err(refused(
                "address",
                &format!(
                    "{} is plain HTTP; set {table}.allow_http = true only for a test \
                     service on this host",
                    shown(&raw.address)
                ),
            ));
        }
        _ => {
            return Err(refused(
                "address",
                &format!("{} is not an https:// URL", shown(&raw.address)),
            ));
        }
    }
    if url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(refused(
            "address",
            &format!(
                "{} must be the service's scheme, host and port only, such as \
                 https://bao.example.com:8200",
                shown(&raw.address)
            ),
        ));
    }
    let name_part = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    let mount = raw.mount.unwrap_or_else(|| "transit".to_owned());
    if !mount.split('/').all(name_part) {
        return Err(refused(
            "mount",
            &format!(
                "{mount:?} is not a mount path: names of letters, digits, '-', '_' and '.', \
                 joined by '/'"
            ),
        ));
    }
    if !name_part(&raw.key) {
        return Err(refused(
            "key",
            &format!(
                "{:?} is not a key name: letters, digits, '-', '_' and '.'",
                raw.key
            ),
        ));
    }
    let timeout = match raw.timeout {
        None => crate::key_wrap::transit::TIMEOUT_DEFAULT,
        Some(n @ 1..=TRANSIT_TIMEOUT_MAX) => Duration::from_secs(n.unsigned_abs()),
        Some(n) => {
            return Err(refused(
                "timeout",
                &format!("{n}: a request may take 1 to {TRANSIT_TIMEOUT_MAX} seconds"),
            ));
        }
    };
    Ok(TransitSettings {
        kind,
        address: url.as_str().trim_end_matches('/').to_owned(),
        mount,
        key: raw.key,
        token_file: raw.token_file,
        ca_file: raw.ca_file,
        allow_http,
        timeout,
    })
}

/// A listener's public origin, if `key` is written.
fn origin(key: &str, raw: Option<String>) -> Result<Option<Origin>, ConfigError> {
    raw.map(|text| {
        Origin::parse(&text).ok_or_else(|| {
            ConfigError(format!(
                "{key}: {} is not an origin: write https://, a host in lower case and, \
                 unless it is 443, a port, with nothing after, such as https://vcon.example.com",
                shown(&text)
            ))
        })
    })
    .transpose()
}

/// The `[operator]` table, checked against the tenant listener.
fn operator(
    raw: Option<RawOperator>,
    listen: SocketAddr,
    tls: &(PathBuf, PathBuf),
    tenant_origin: Option<&Origin>,
) -> Result<Option<Operator>, ConfigError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if same_socket(raw.listen, listen) {
        return Err(ConfigError(format!(
            "operator.listen: {} is the socket `listen` takes ({listen}); the operator listener \
             needs an address or port of its own",
            raw.listen
        )));
    }
    let (tls_cert, tls_key) = match raw.tls {
        Some(own) => (own.cert, own.key),
        None => tls.clone(),
    };
    let public_origin = origin("operator.public_origin", raw.public_origin)?;
    // A browser keeps a cookie by host and not by port, so two listeners
    // on one host would each be sent the other's session cookie.
    if let (Some(own), Some(tenant)) = (&public_origin, tenant_origin)
        && own.host() == tenant.host()
    {
        return Err(ConfigError(format!(
            "operator.public_origin: {own} has the host of `public_origin` ({tenant}); a browser \
             keeps a session cookie by host and not by port, so the operator listener needs a \
             host name of its own"
        )));
    }
    Ok(Some(Operator {
        listen: raw.listen,
        tls_cert,
        tls_key,
        public_origin,
    }))
}

/// The `[mcp]` table's limits, each key that is not written at its default.
fn mcp_limits(raw: &RawMcp) -> Result<crate::mcp::Limits, ConfigError> {
    let default = crate::mcp::Limits::DEFAULT;
    let narrow = |key: &str, value: u64| {
        u32::try_from(positive(key, value)?).map_err(|_| ConfigError(format!("{key} is too large")))
    };
    Ok(crate::mcp::Limits {
        calls_per_second: match raw.calls_per_second {
            None => default.calls_per_second,
            Some(value) => narrow("mcp.calls_per_second", value)?,
        },
        concurrent: match raw.concurrent {
            None => default.concurrent,
            Some(value) => narrow("mcp.concurrent", value)?,
        },
        response_bytes: match raw.response_bytes {
            None => default.response_bytes,
            Some(value) => usize::try_from(positive("mcp.response_bytes", value)?)
                .map_err(|_| ConfigError("mcp.response_bytes is too large".to_owned()))?,
        },
        write_tools: crate::mcp::WriteTools::named(raw.write_tools.as_deref().unwrap_or_default())
            .map_err(|name| {
                ConfigError(format!(
                    "mcp.write_tools: {name:?} is not a tool that writes: one of {}; a tool \
                     that only reads needs no entry",
                    crate::mcp::WRITE_TOOLS.join(", ")
                ))
            })?,
    })
}

/// With search on, `mcp.response_bytes` holds a `vcon_search` answer with
/// one hit at its longest, so every call's cursor moves.
fn answers_fit(
    search: &crate::search::Settings,
    mcp: &crate::mcp::Limits,
) -> Result<(), ConfigError> {
    if !search.enabled || crate::store::hits_within(mcp.response_bytes).is_some() {
        return Ok(());
    }
    let least = crate::store::frame_most() + crate::store::hit_most();
    Err(ConfigError(format!(
        "mcp.response_bytes is {}: with search on it must be at least {least}, a search answer with one hit",
        mcp.response_bytes
    )))
}

/// The `[search]` table: each key that is not written at its default, each
/// from 1 to its ceiling (`Settings::CEILING`); `max_vcon_bytes` also to
/// `inflated` (`limits.inflated`) and `concurrent` to `cores`, the host's.
fn search_settings(
    raw: &RawSearch,
    inflated: u64,
    cores: u64,
) -> Result<crate::search::Settings, ConfigError> {
    use crate::search::Settings;
    let (default, ceiling) = (Settings::DEFAULT, Settings::CEILING);
    let within = |key: &str, value: Option<u64>, unset: u64, most: u64| match value {
        None => Ok(unset),
        Some(n) if (1..=most).contains(&n) => Ok(n),
        Some(n) => Err(ConfigError(format!(
            "search.{key} is {n}: it must be from 1 to {most}"
        ))),
    };
    let narrow = |n: u64| u32::try_from(n).expect("every search ceiling fits 32 bits");
    let day = 86_400;
    let max_window = within(
        "max_window_days",
        raw.max_window_days,
        default.max_window.as_secs() / day,
        ceiling.max_window.as_secs() / day,
    )?;
    let max_time = within(
        "max_seconds",
        raw.max_seconds,
        default.max_time.as_secs(),
        ceiling.max_time.as_secs(),
    )?;
    let vcon_most = ceiling.max_vcon_bytes.min(inflated);
    Ok(Settings {
        enabled: raw.enabled.unwrap_or(default.enabled),
        max_window: Duration::from_secs(max_window * day),
        max_scan: narrow(within(
            "max_scan",
            raw.max_scan,
            default.max_scan.into(),
            ceiling.max_scan.into(),
        )?),
        max_hits: narrow(within(
            "max_hits",
            raw.max_hits,
            default.max_hits.into(),
            ceiling.max_hits.into(),
        )?),
        max_bytes: within(
            "max_bytes",
            raw.max_bytes,
            default.max_bytes,
            ceiling.max_bytes,
        )?,
        max_vcon_bytes: within(
            "max_vcon_bytes",
            raw.max_vcon_bytes,
            default.max_vcon_bytes.min(vcon_most),
            vcon_most,
        )?,
        max_time: Duration::from_secs(max_time),
        per_key: narrow(within(
            "per_key_per_minute",
            raw.per_key_per_minute,
            default.per_key.into(),
            ceiling.per_key.into(),
        )?),
        per_tenant: narrow(within(
            "per_tenant_per_minute",
            raw.per_tenant_per_minute,
            default.per_tenant.into(),
            ceiling.per_tenant.into(),
        )?),
        concurrent: narrow(within(
            "concurrent",
            raw.concurrent,
            u64::from(default.concurrent).min(cores),
            u64::from(ceiling.concurrent).min(cores),
        )?),
    })
}

/// How long one S3 request may take unless configured.
pub const S3_TIMEOUT: Duration = Duration::from_secs(30);

/// The `[storage]` table checked: an S3 table only with `objects = "s3"`,
/// an `http://` endpoint only when allowed, and an access key id only with
/// the file of its secret.
fn storage(raw: RawStorage, tls_profile: crate::tls::Profile) -> Result<Storage, ConfigError> {
    let objects = match (raw.objects.as_deref(), raw.s3) {
        (None | Some("local"), None) => ObjectStore::Local,
        (None | Some("local"), Some(_)) => {
            return Err(ConfigError(
                "storage.s3 is set but storage.objects is not \"s3\"".to_owned(),
            ));
        }
        (Some("s3"), None) => {
            return Err(ConfigError(
                "storage.objects is \"s3\" but there is no storage.s3 table".to_owned(),
            ));
        }
        (Some("s3"), Some(s3)) => ObjectStore::S3(s3_settings(s3, tls_profile)?),
        (Some(other), _) => {
            return Err(ConfigError(format!(
                "storage.objects: {other:?} is not \"local\" or \"s3\""
            )));
        }
    };
    let parquet = match (&objects, raw.parquet) {
        (_, None) => None,
        (ObjectStore::S3(_), Some(p)) => Some(ParquetSettings {
            pack_interval: seconds(
                "storage.parquet.pack_interval",
                p.pack_interval,
                PACK_INTERVAL,
            )?,
            pack_limit: match p.pack_limit {
                None => PACK_LIMIT,
                Some(limit) => positive("storage.parquet.pack_limit", limit)?,
            },
            reader_grace: seconds("storage.parquet.reader_grace", p.reader_grace, READER_GRACE)?,
        }),
        (ObjectStore::Local, Some(_)) => {
            return Err(ConfigError(
                "storage.parquet packs the objects of a bucket, so it needs \
                 storage.objects = \"s3\""
                    .to_owned(),
            ));
        }
    };
    Ok(Storage { objects, parquet })
}

/// The PostgreSQL port unless configured.
pub const POSTGRES_PORT: u16 = 5432;

/// The most connections open at once unless configured.
pub const POSTGRES_POOL: u32 = 16;

/// How long a connection, or a wait for a free one, may take unless
/// configured.
pub const POSTGRES_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// The longest a statement may run unless configured.
pub const POSTGRES_STATEMENT_TIMEOUT: Duration = Duration::from_secs(30);

/// The longest a statement may wait for a lock unless configured.
pub const POSTGRES_LOCK_TIMEOUT: Duration = Duration::from_secs(10);

/// The longest `statement_timeout` and `lock_timeout`, in whole seconds:
/// PostgreSQL holds each as milliseconds in a 32-bit integer.
pub const POSTGRES_TIMEOUT_LIMIT: u64 = i32::MAX as u64 / 1000;

/// The longest database or role name: PostgreSQL cuts a longer one to this
/// many bytes (NAMEDATALEN - 1), which would name another database or role.
pub const POSTGRES_NAME_LIMIT: usize = 63;

/// The `[catalog]` table checked: a `[catalog.postgres]` table only with
/// `backend = "postgres"`, and that only with the objects in a bucket.
fn catalog(
    raw: RawCatalog,
    storage: &Storage,
    tls_profile: crate::tls::Profile,
) -> Result<CatalogStore, ConfigError> {
    match (raw.backend.as_deref(), raw.postgres) {
        (None | Some("local"), None) => Ok(CatalogStore::Local),
        (None | Some("local"), Some(_)) => Err(ConfigError(
            "catalog.postgres is set but catalog.backend is not \"postgres\"".to_owned(),
        )),
        (Some("postgres"), None) => Err(ConfigError(
            "catalog.backend is \"postgres\" but there is no catalog.postgres table".to_owned(),
        )),
        (Some("postgres"), Some(pg)) => {
            // A shared catalog with objects in one host's data directory
            // would name objects the other hosts cannot read, and recovery
            // on one host would take the others' rows as naming missing
            // objects.
            if !matches!(storage.objects, ObjectStore::S3(_)) {
                return Err(ConfigError(
                    "catalog.backend = \"postgres\" needs storage.objects = \"s3\": a catalog \
                     in PostgreSQL names objects that every server must be able to read"
                        .to_owned(),
                ));
            }
            postgres_settings(pg, tls_profile).map(|pg| CatalogStore::Postgres(Box::new(pg)))
        }
        (Some(other), _) => Err(ConfigError(format!(
            "catalog.backend: {other:?} is not \"local\" or \"postgres\""
        ))),
    }
}

fn postgres_settings(
    raw: RawPostgres,
    tls_profile: crate::tls::Profile,
) -> Result<PostgresSettings, ConfigError> {
    const KEY: &str = "catalog.postgres";
    if raw.hosts.is_empty() {
        return Err(ConfigError(format!(
            "{KEY}.hosts is empty; name at least one server"
        )));
    }
    let mut seen = BTreeSet::new();
    for host in &raw.hosts {
        check_host(host).map_err(|why| ConfigError(format!("{KEY}.hosts: {host:?} {why}")))?;
        if !seen.insert(host.to_ascii_lowercase()) {
            return Err(ConfigError(format!("{KEY}.hosts names {host:?} twice")));
        }
    }
    let port = match raw.port {
        None => POSTGRES_PORT,
        Some(port) => u16::try_from(positive(&format!("{KEY}.port"), port)?).map_err(|_| {
            ConfigError(format!("{KEY}.port {port} is not a TCP port (1 to 65535)"))
        })?,
    };
    check_name("dbname", &raw.dbname)?;
    check_name("user", &raw.user)?;
    for (name, path) in [
        ("ca_file", &raw.ca_file),
        ("password_file", &raw.password_file),
        ("client_cert_file", &raw.client_cert_file),
        ("client_key_file", &raw.client_key_file),
    ] {
        if path.as_ref().is_some_and(|p| p.as_os_str().is_empty()) {
            return Err(ConfigError(format!("{KEY}.{name} is empty")));
        }
    }
    match (&raw.client_cert_file, &raw.client_key_file) {
        (Some(_), None) => {
            return Err(ConfigError(format!(
                "{KEY}.client_cert_file is set without {KEY}.client_key_file"
            )));
        }
        (None, Some(_)) => {
            return Err(ConfigError(format!(
                "{KEY}.client_key_file is set without {KEY}.client_cert_file"
            )));
        }
        _ => {}
    }
    if raw.password_file.is_none() && raw.client_cert_file.is_none() {
        return Err(ConfigError(format!(
            "set {KEY}.password_file, {KEY}.client_cert_file, or both: a server that asks for \
             neither is not accepted"
        )));
    }
    let pool = match raw.pool {
        None => POSTGRES_POOL,
        Some(pool) => u32::try_from(positive(&format!("{KEY}.pool"), pool)?)
            .map_err(|_| ConfigError(format!("{KEY}.pool is too large")))?,
    };
    let limited = |name: &str, value: Option<u64>, default: Duration| {
        let key = format!("{KEY}.{name}");
        let value = seconds(&key, value, default)?;
        if value.as_secs() > POSTGRES_TIMEOUT_LIMIT {
            return Err(ConfigError(format!(
                "{key} is more than {POSTGRES_TIMEOUT_LIMIT} seconds, the longest PostgreSQL holds"
            )));
        }
        Ok(value)
    };
    Ok(PostgresSettings {
        hosts: raw.hosts,
        port,
        dbname: raw.dbname,
        user: raw.user,
        ca_file: raw.ca_file,
        password_file: raw.password_file,
        client_cert_file: raw.client_cert_file,
        client_key_file: raw.client_key_file,
        pool,
        connect_timeout: seconds(
            &format!("{KEY}.connect_timeout"),
            raw.connect_timeout,
            POSTGRES_CONNECT_TIMEOUT,
        )?,
        statement_timeout: limited(
            "statement_timeout",
            raw.statement_timeout,
            POSTGRES_STATEMENT_TIMEOUT,
        )?,
        lock_timeout: limited("lock_timeout", raw.lock_timeout, POSTGRES_LOCK_TIMEOUT)?,
        tls_profile,
    })
}

/// A database or role name PostgreSQL takes as written: not empty, no NUL,
/// and no longer than [`POSTGRES_NAME_LIMIT`] bytes.
fn check_name(key: &str, name: &str) -> Result<(), ConfigError> {
    let refused = |why: &str| Err(ConfigError(format!("catalog.postgres.{key} {why}")));
    if name.is_empty() {
        return refused("is empty");
    }
    if name.contains('\0') {
        return refused("holds a NUL character, which PostgreSQL names cannot");
    }
    if name.len() > POSTGRES_NAME_LIMIT {
        return refused(&format!(
            "is {} bytes; PostgreSQL would cut it to {POSTGRES_NAME_LIMIT} bytes and name \
             another database or role",
            name.len()
        ));
    }
    Ok(())
}

/// A host the catalog may connect to: an IP address, or a DNS name in
/// ASCII (RFC 1123 labels). The reason a host is refused, after its name.
fn check_host(host: &str) -> Result<(), String> {
    if host.parse::<std::net::IpAddr>().is_ok() {
        return Ok(());
    }
    if host.starts_with('/') {
        return Err(
            "is a Unix socket, which carries no TLS; the catalog is reached over TCP \
                    with TLS only"
                .to_owned(),
        );
    }
    if let Some(bare) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'))
        && bare.parse::<std::net::Ipv6Addr>().is_ok()
    {
        return Err(format!(
            "is written in brackets; write the address as {bare:?}"
        ));
    }
    if host.is_empty() {
        return Err("is empty".to_owned());
    }
    if !host.is_ascii() {
        return Err("is not ASCII; write an internationalized name in its xn-- form".to_owned());
    }
    if host.contains(':') {
        return Err(
            "holds a colon; give the port in catalog.postgres.port, which every host uses"
                .to_owned(),
        );
    }
    if host.len() > 253 {
        return Err("is longer than 253 characters, the longest DNS name".to_owned());
    }
    let good_label = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    if !host.split('.').all(good_label) {
        return Err(
            "is not a DNS name: labels of 1 to 63 letters, digits and hyphens, joined by dots"
                .to_owned(),
        );
    }
    Ok(())
}

/// `[export.s3]` checked as `[storage.s3]` is, but for its bucket.
fn export_s3(raw: RawExportS3, tls_profile: crate::tls::Profile) -> Result<ExportS3, ConfigError> {
    check_service(
        "export.s3",
        raw.endpoint.as_deref(),
        raw.allow_http,
        raw.ca_file.is_some(),
        raw.access_key_id.is_some(),
        raw.secret_access_key_file.is_some(),
    )?;
    Ok(ExportS3 {
        endpoint: raw.endpoint,
        region: raw.region,
        path_style: raw.path_style,
        access_key_id: raw.access_key_id,
        secret_access_key_file: raw.secret_access_key_file,
        allow_http: raw.allow_http,
        ca_file: raw.ca_file,
        timeout: seconds("export.s3.timeout", raw.timeout, S3_TIMEOUT)?,
        tls_profile,
    })
}

/// The rules for how a service is reached, the same for every table that
/// names one: an `http://` endpoint only when allowed, on this machine, and
/// never with a CA file, any other endpoint `https://`, and an access key id
/// only with the file of its secret.
fn check_service(
    table: &str,
    endpoint: Option<&str>,
    allow_http: bool,
    ca_file: bool,
    access_key_id: bool,
    secret_access_key_file: bool,
) -> Result<(), ConfigError> {
    if let Some(endpoint) = endpoint {
        let said = shown(endpoint);
        if endpoint.starts_with("http://") {
            if ca_file {
                return Err(ConfigError(format!(
                    "{table}.ca_file is set, but {table}.endpoint {said} is plain \
                     HTTP, which uses no certificate"
                )));
            }
            if !allow_http {
                return Err(ConfigError(format!(
                    "{table}.endpoint {said} is plain HTTP; set {table}.allow_http = \
                     true only for a test service on this host"
                )));
            }
            let url = reqwest::Url::parse(endpoint)
                .map_err(|e| ConfigError(format!("{table}.endpoint {said} is not a URL: {e}")))?;
            if !crate::plain_http::may_reach(&url) {
                return Err(ConfigError(format!(
                    "{table}.endpoint {said} is plain HTTP to another machine; {}",
                    crate::plain_http::THIS_MACHINE
                )));
            }
        } else if !endpoint.starts_with("https://") {
            return Err(ConfigError(format!(
                "{table}.endpoint {said} is not an https:// URL"
            )));
        }
    }
    match (access_key_id, secret_access_key_file) {
        (true, false) => Err(ConfigError(format!(
            "{table}.access_key_id is set without {table}.secret_access_key_file"
        ))),
        (false, true) => Err(ConfigError(format!(
            "{table}.secret_access_key_file is set without {table}.access_key_id"
        ))),
        _ => Ok(()),
    }
}

fn s3_settings(raw: RawS3, tls_profile: crate::tls::Profile) -> Result<S3Settings, ConfigError> {
    if raw.bucket.is_empty() {
        return Err(ConfigError("storage.s3.bucket is empty".to_owned()));
    }
    if !raw.prefix.is_empty() && (raw.prefix.starts_with('/') || !raw.prefix.ends_with('/')) {
        return Err(ConfigError(format!(
            "storage.s3.prefix {:?} must not start with / and must end with /, \
             such as \"server-a/\"",
            raw.prefix
        )));
    }
    check_service(
        "storage.s3",
        raw.endpoint.as_deref(),
        raw.allow_http,
        raw.ca_file.is_some(),
        raw.access_key_id.is_some(),
        raw.secret_access_key_file.is_some(),
    )?;
    Ok(S3Settings {
        endpoint: raw.endpoint,
        region: raw.region,
        bucket: raw.bucket,
        prefix: raw.prefix,
        path_style: raw.path_style,
        access_key_id: raw.access_key_id,
        secret_access_key_file: raw.secret_access_key_file,
        allow_http: raw.allow_http,
        ca_file: raw.ca_file,
        allow_versioning: raw.allow_versioning,
        timeout: seconds("storage.s3.timeout", raw.timeout, S3_TIMEOUT)?,
        tls_profile,
    })
}

fn positive(key: &str, value: u64) -> Result<u64, ConfigError> {
    if value == 0 {
        return Err(ConfigError(format!("{key} must be more than 0")));
    }
    Ok(value)
}

/// The most seconds a connection limit may be set to: an hour. A limit
/// meant to close a stalled connection that waits longer than this closes
/// none in practice.
pub const CONNECTION_LIMIT_MAX: u64 = 3600;

/// The most reports a minute `limits.csp_reports` and
/// `limits.csp_reports_per_address` may be set to. Each report taken costs
/// one write to the registry, so a larger number would bound nothing.
pub const CSP_REPORTS_MAX: u64 = 6000;

/// How many reports of a content-security-policy violation a listener
/// takes in a minute (`limits.csp_reports`) and from one address
/// (`limits.csp_reports_per_address`), or the defaults for those not
/// written. More from one address than from all is refused: the second
/// number could never be reached.
fn report_limits(limits: &RawLimits) -> Result<crate::api::ReportLimits, ConfigError> {
    let default = crate::api::ReportLimits::DEFAULT;
    let read = |key: &str, value: Option<u64>, default: u32| -> Result<u32, ConfigError> {
        let Some(value) = value else {
            return Ok(default);
        };
        let value = positive(key, value)?;
        u32::try_from(value)
            .ok()
            .filter(|_| value <= CSP_REPORTS_MAX)
            .ok_or_else(|| {
                ConfigError(format!(
                    "{key} must be at most {CSP_REPORTS_MAX}, and is {value}"
                ))
            })
    };
    let per_minute = read("limits.csp_reports", limits.csp_reports, default.per_minute)?;
    // A minute's number set under the default for one address lowers that
    // default with it, so that setting one key alone is never refused.
    let per_address = read(
        "limits.csp_reports_per_address",
        limits.csp_reports_per_address,
        default.per_address.min(per_minute),
    )?;
    if per_address > per_minute {
        return Err(ConfigError(format!(
            "limits.csp_reports_per_address ({per_address}) must be at most limits.csp_reports ({per_minute})"
        )));
    }
    Ok(crate::api::ReportLimits {
        per_minute,
        per_address,
    })
}

/// The most connections `limits.connections` may be set to: a bound that
/// keeps a mistyped number from asking for millions of file descriptors.
pub const CONNECTIONS_MAX: u64 = 65_536;

/// The most connections a listener holds at once (`limits.connections`),
/// or `default` when it is not written.
fn connections(value: Option<u64>, default: usize) -> Result<usize, ConfigError> {
    let Some(value) = value else {
        return Ok(default);
    };
    let value = positive("limits.connections", value)?;
    usize::try_from(value)
        .ok()
        .filter(|_| value <= CONNECTIONS_MAX)
        .ok_or_else(|| {
            ConfigError(format!(
                "limits.connections must be at most {CONNECTIONS_MAX}, and is {value}"
            ))
        })
}

/// `serve`'s threads: `limits.workers` and `limits.blocking_threads`, each
/// from 1 to [`crate::runtime::THREADS_MAX`], or its default.
fn threads(limits: &RawLimits) -> Result<crate::runtime::Threads, ConfigError> {
    let read = |key: &str, value: Option<u64>, default: NonZeroUsize| {
        let Some(value) = value else {
            return Ok(default);
        };
        let value = positive(key, value)?;
        usize::try_from(value)
            .ok()
            .filter(|n| *n <= crate::runtime::THREADS_MAX)
            .and_then(NonZeroUsize::new)
            .ok_or_else(|| {
                ConfigError(format!(
                    "{key} must be at most {}, and is {value}",
                    crate::runtime::THREADS_MAX
                ))
            })
    };
    let default = crate::runtime::serve_default();
    Ok(crate::runtime::Threads {
        workers: read("limits.workers", limits.workers, default.workers)?,
        blocking: read(
            "limits.blocking_threads",
            limits.blocking_threads,
            default.blocking,
        )?,
    })
}

/// The `[limits]` keys that bound a connection and the number of them,
/// each that is not written at its default.
fn connection_limits(limits: &RawLimits) -> Result<ConnectionLimits, ConfigError> {
    let raw = &limits.timeouts;
    let default = ConnectionLimits::default();
    let limit = |key: &str, value: Option<u64>, default: Duration| {
        let limit = seconds(key, value, default)?;
        if limit.as_secs() > CONNECTION_LIMIT_MAX {
            return Err(ConfigError(format!(
                "{key} must be at most {CONNECTION_LIMIT_MAX} seconds, and is {}",
                limit.as_secs()
            )));
        }
        Ok(limit)
    };
    Ok(ConnectionLimits {
        handshake: limit(
            "limits.timeouts.handshake",
            raw.handshake,
            default.handshake,
        )?,
        first_head: limit(
            "limits.timeouts.first_head",
            raw.first_head,
            default.first_head,
        )?,
        head: limit("limits.timeouts.head", raw.head, default.head)?,
        idle: limit("limits.timeouts.idle", raw.idle, default.idle)?,
        goodbye: default.goodbye,
        accept_pause: default.accept_pause,
        max: connections(limits.connections, default.max)?,
        // `parse` sets drain_bytes to limits.body.
        drain_bytes: default.drain_bytes,
        drain_time: default.drain_time,
    })
}

/// `value` in whole seconds, or `default` when it is not written.
fn seconds(key: &str, value: Option<u64>, default: Duration) -> Result<Duration, ConfigError> {
    match value {
        None => Ok(default),
        Some(value) => positive(key, value).map(Duration::from_secs),
    }
}

/// The file as written, before its values are checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    listen: SocketAddr,
    tls: Option<RawTls>,
    data_dir: PathBuf,
    master_key: Option<PathBuf>,
    retention_default: Option<String>,
    purge_interval: Option<u64>,
    rotation_warn: Option<u64>,
    #[serde(default)]
    limits: RawLimits,
    #[serde(default)]
    supported_critical: Vec<String>,
    #[serde(default)]
    mcp: RawMcp,
    #[serde(default)]
    search: RawSearch,
    #[serde(default)]
    storage: RawStorage,
    #[serde(default)]
    export: RawExport,
    #[serde(default)]
    catalog: RawCatalog,
    operator: Option<RawOperator>,
    public_origin: Option<String>,
    #[serde(default)]
    keys: RawKeys,
    #[serde(default)]
    key_wrap: RawKeyWrap,
    #[serde(default)]
    audit: RawAudit,
    #[serde(default)]
    backup: RawBackup,
    #[serde(default)]
    signatures: RawSignatures,
    #[serde(default)]
    url_fetch: RawUrlFetch,
    #[serde(default)]
    decryption: RawDecryption,
    #[serde(default)]
    recording_law: RawRecordingLaw,
    #[serde(default)]
    fleet: RawFleet,
    #[serde(default)]
    log: RawLog,
}

/// The `[log]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawLog {
    catalog_holds: Option<bool>,
}

/// The `[fleet]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawFleet {
    inventory: Option<bool>,
    group: Option<String>,
}

/// The `[decryption]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawDecryption {
    key_dir: Option<PathBuf>,
}

/// The `[url_fetch]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawUrlFetch {
    hosts: Option<Vec<String>>,
    max_bytes: Option<u64>,
    timeout_seconds: Option<u64>,
    max_files: Option<u64>,
}

/// The `[recording_law]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawRecordingLaw {
    acknowledged: Option<bool>,
}

/// The `[signatures]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawSignatures {
    trusted_keys: Option<PathBuf>,
    algorithms: Option<Vec<String>>,
    require: Option<bool>,
    refuse_unsigned: Option<bool>,
}

/// The `[backup]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawBackup {
    recipients: Option<Vec<RawRecipient>>,
    single_recipient: Option<bool>,
    signing_key: Option<PathBuf>,
    require_sealed: Option<bool>,
}

/// One key of `backup.recipients` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecipient {
    file: PathBuf,
    id: String,
}

/// The `[audit]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawAudit {
    checkpoint_interval: Option<u64>,
    close_after: Option<u64>,
    signature_algorithm: Option<String>,
    anchor: Option<RawAnchor>,
}

/// The `[audit.anchor]` table as written: its file is required.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAnchor {
    file: PathBuf,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawKeyWrap {
    backend: Option<String>,
    start_parallel: Option<i64>,
    idle_close_after: Option<i64>,
    max_open_tenants: Option<i64>,
    #[serde(rename = "vault-transit")]
    vault_transit: Option<RawTransit>,
    #[serde(rename = "openbao-transit")]
    openbao_transit: Option<RawTransit>,
}

/// A `[key_wrap.<kind>]` table of a transit engine as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTransit {
    address: String,
    mount: Option<String>,
    key: String,
    token_file: PathBuf,
    ca_file: Option<PathBuf>,
    allow_http: Option<bool>,
    timeout: Option<i64>,
}

/// The `[keys]` table: the rules for new access keys.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawKeys {
    no_expiry: Option<bool>,
    expiry_warning_days: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOperator {
    listen: SocketAddr,
    tls: Option<RawOperatorTls>,
    public_origin: Option<String>,
}

/// `[operator.tls]`: a certificate and key of the operator listener's own.
/// The TLS profile is the server's, `tls.profile`, for every connection.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOperatorTls {
    cert: PathBuf,
    key: PathBuf,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCatalog {
    backend: Option<String>,
    postgres: Option<RawPostgres>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPostgres {
    hosts: Vec<String>,
    port: Option<u64>,
    dbname: String,
    user: String,
    ca_file: Option<PathBuf>,
    password_file: Option<PathBuf>,
    client_cert_file: Option<PathBuf>,
    client_key_file: Option<PathBuf>,
    pool: Option<u64>,
    connect_timeout: Option<u64>,
    statement_timeout: Option<u64>,
    lock_timeout: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExport {
    s3: Option<RawExportS3>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExportS3 {
    endpoint: Option<String>,
    region: String,
    #[serde(default)]
    path_style: bool,
    access_key_id: Option<String>,
    secret_access_key_file: Option<PathBuf>,
    #[serde(default)]
    allow_http: bool,
    ca_file: Option<PathBuf>,
    timeout: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStorage {
    objects: Option<String>,
    s3: Option<RawS3>,
    parquet: Option<RawParquet>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawParquet {
    pack_interval: Option<u64>,
    pack_limit: Option<u64>,
    reader_grace: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawS3 {
    endpoint: Option<String>,
    region: String,
    bucket: String,
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    path_style: bool,
    access_key_id: Option<String>,
    secret_access_key_file: Option<PathBuf>,
    #[serde(default)]
    allow_http: bool,
    ca_file: Option<PathBuf>,
    #[serde(default)]
    allow_versioning: bool,
    timeout: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMcp {
    calls_per_second: Option<u64>,
    concurrent: Option<u64>,
    response_bytes: Option<u64>,
    write_tools: Option<Vec<String>>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSearch {
    enabled: Option<bool>,
    max_window_days: Option<u64>,
    max_scan: Option<u64>,
    max_hits: Option<u64>,
    max_bytes: Option<u64>,
    max_vcon_bytes: Option<u64>,
    max_seconds: Option<u64>,
    per_key_per_minute: Option<u64>,
    per_tenant_per_minute: Option<u64>,
    concurrent: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTls {
    cert: PathBuf,
    key: PathBuf,
    profile: Option<String>,
    allow_classical_tls: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLimits {
    body: Option<u64>,
    body_memory: Option<u64>,
    inflated: Option<u64>,
    connections: Option<u64>,
    workers: Option<u64>,
    blocking_threads: Option<u64>,
    csp_reports: Option<u64>,
    csp_reports_per_address: Option<u64>,
    #[serde(default)]
    timeouts: RawTimeouts,
    #[serde(default)]
    rate: RawRate,
    #[serde(default)]
    quota: RawQuota,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRate {
    key: Option<u64>,
    key_burst: Option<u64>,
    tenant: Option<u64>,
    tenant_burst: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawQuota {
    bytes: Option<u64>,
    vcons: Option<u64>,
}

/// A value of `[limits.rate]` or `[limits.quota]` from 1 to `most`; 0 is
/// refused, since leaving the key out is how a limit is turned off.
fn limit_value(key: &str, value: u64, most: u64) -> Result<u64, ConfigError> {
    if value == 0 {
        return Err(ConfigError(format!(
            "{key} must be more than 0: leave it out for no limit"
        )));
    }
    if value > most {
        return Err(ConfigError(format!(
            "{key} must be at most {most}, and is {value}"
        )));
    }
    Ok(value)
}

/// The `[limits.rate]` table: each rate with its burst, which is one
/// second of the rate unless written. A burst is refused without its rate.
fn rate_limits(raw: &RawRate) -> Result<RateLimits, ConfigError> {
    let most = u64::from(crate::limits::MOST);
    let rate = |name: &str, rate: Option<u64>, burst: Option<u64>| {
        let (key, burst_key) = (
            format!("limits.rate.{name}"),
            format!("limits.rate.{name}_burst"),
        );
        let Some(rate) = rate else {
            return match burst {
                None => Ok(None),
                Some(_) => Err(ConfigError(format!(
                    "{burst_key} is set without {key}: set {key} too, or leave both out"
                ))),
            };
        };
        let per_second = limit_value(&key, rate, most)?;
        let burst = match burst {
            None => per_second,
            Some(burst) => limit_value(&burst_key, burst, most)?,
        };
        // Both are at most MOST, which is a u32.
        let narrow = |n: u64| u32::try_from(n).unwrap_or(crate::limits::MOST);
        Ok(Some(crate::limits::Rate {
            per_second: narrow(per_second),
            burst: narrow(burst),
        }))
    };
    Ok(RateLimits {
        key: rate("key", raw.key, raw.key_burst)?,
        tenant: rate("tenant", raw.tenant, raw.tenant_burst)?,
    })
}

/// The most a quota may be: the largest count both catalogs keep
/// (SQLite's INTEGER and PostgreSQL's bigint).
pub const QUOTA_MAX: u64 = i64::MAX as u64;

/// The `[limits.quota]` table.
fn quota(raw: &RawQuota) -> Result<crate::limits::Quota, ConfigError> {
    let read = |key: &str, value: Option<u64>| {
        value
            .map(|value| limit_value(key, value, QUOTA_MAX))
            .transpose()
    };
    Ok(crate::limits::Quota {
        bytes: read("limits.quota.bytes", raw.bytes)?,
        vcons: read("limits.quota.vcons", raw.vcons)?,
    })
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTimeouts {
    read: Option<u64>,
    handshake: Option<u64>,
    first_head: Option<u64>,
    head: Option<u64>,
    idle: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"
listen = "127.0.0.1:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"
retention_default = "18m"
purge_interval = 1800
rotation_warn = 604800
supported_critical = ["known", "other"]
public_origin = "https://vcon.example.com"

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"
profile = "hybrid"
allow_classical_tls = true

[operator]
listen = "127.0.0.1:8444"
public_origin = "https://ops.example.com:8444"

[operator.tls]
cert = "/etc/vcon-server/operator-cert.pem"
key = "/etc/vcon-server/operator-key.pem"

[keys]
no_expiry = false
expiry_warning_days = 45

[key_wrap]
backend = "file"
start_parallel = 4
idle_close_after = 900
max_open_tenants = 4096

[key_wrap.vault-transit]
address = "https://vault.example.com:8200"
mount = "transit"
key = "vcon-server"
token_file = "/etc/vcon-server/vault.token"
ca_file = "/etc/vcon-server/vault-ca.pem"
allow_http = false
timeout = 10

[key_wrap.openbao-transit]
address = "https://bao.example.com:8200"
mount = "transit"
key = "vcon-server"
token_file = "/etc/vcon-server/bao.token"
ca_file = "/etc/vcon-server/bao-ca.pem"
allow_http = false
timeout = 10

[audit]
checkpoint_interval = 300
close_after = 900
signature_algorithm = "ML-DSA-65"

[audit.anchor]
file = "/var/log/vcon-server/anchor.log"

[backup]
recipients = [{ file = "/etc/vcon-server/custodian-a.pub", id = "0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a" }]
single_recipient = true
signing_key = "/etc/vcon-server/backup-signing.key"
require_sealed = true

[signatures]
trusted_keys = "/etc/vcon-server/trusted-keys.jwks"
algorithms = ["RS256", "ML-DSA-65"]
require = true
refuse_unsigned = true

[url_fetch]
hosts = ["media.example.com", "*.recordings.example.net"]
max_bytes = 1048576
timeout_seconds = 5
max_files = 4

[decryption]
key_dir = "/etc/vcon-server/decryption"

[recording_law]
acknowledged = true

[fleet]
inventory = false
group = "eu-west"

[log]
catalog_holds = true

[limits]
body = 10485760
body_memory = 134217728
inflated = 104857600
connections = 64
workers = 6
blocking_threads = 40
csp_reports = 300
csp_reports_per_address = 30

[limits.timeouts]
read = 30
handshake = 5
first_head = 15
head = 20
idle = 90

[limits.rate]
key = 50
key_burst = 100
tenant = 200
tenant_burst = 400

[limits.quota]
bytes = 1099511627776
vcons = 10000000

[mcp]
calls_per_second = 20
concurrent = 8
response_bytes = 262144
write_tools = ["vcon_store", "legal_hold"]

[search]
enabled = true
max_window_days = 7
max_scan = 500
max_hits = 50
max_bytes = 67108864
max_vcon_bytes = 8388608
max_seconds = 10
per_key_per_minute = 12
per_tenant_per_minute = 60
concurrent = 1

[storage]
objects = "s3"

[storage.s3]
endpoint = "https://objects.example.com:9000"
region = "eu-west-1"
bucket = "vcon"
prefix = "server-a/"
path_style = true
access_key_id = "vcon-server"
secret_access_key_file = "/etc/vcon-server/s3.secret"
allow_http = true
ca_file = "/etc/vcon-server/s3-ca.pem"
allow_versioning = true
timeout = 60

[storage.parquet]
pack_interval = 600
pack_limit = 8388608
reader_grace = 1800

[export.s3]
endpoint = "https://analytics.example.com"
region = "eu-west-2"
path_style = true
access_key_id = "vcon-export"
secret_access_key_file = "/etc/vcon-server/export.secret"
allow_http = true
ca_file = "/etc/vcon-server/export-ca.pem"
timeout = 120

[catalog]
backend = "postgres"

[catalog.postgres]
hosts = ["db1.example.com", "192.0.2.10", "2001:db8::10"]
port = 6432
dbname = "vcon"
user = "vcon_app"
ca_file = "/etc/vcon-server/pg-ca.pem"
password_file = "/etc/vcon-server/postgres.password"
client_cert_file = "/etc/vcon-server/pg-client.pem"
client_key_file = "/etc/vcon-server/pg-client.key"
pool = 8
connect_timeout = 10
statement_timeout = 60
lock_timeout = 20
"#;

    #[test]
    fn a_full_configuration_is_read() {
        assert_eq!(
            parse(FULL),
            Ok(Config {
                listen: "127.0.0.1:8443".parse().expect("address"),
                tls_cert: "/etc/vcon-server/cert.pem".into(),
                tls_key: "/etc/vcon-server/key.pem".into(),
                tls_profile: crate::tls::Profile::Hybrid,
                data_dir: "/var/lib/vcon-server".into(),
                master_key: Some("/etc/vcon-server/master.key".into()),
                retention_default: Retention::Months(18),
                purge_interval: Duration::from_secs(1800),
                rotation_warn: Duration::from_secs(604_800),
                body_limit: 10_485_760,
                body_memory: 134_217_728,
                inflated_limit: 104_857_600,
                read_timeout: Duration::from_secs(30),
                connection: ConnectionLimits {
                    handshake: Duration::from_secs(5),
                    first_head: Duration::from_secs(15),
                    head: Duration::from_secs(20),
                    idle: Duration::from_secs(90),
                    goodbye: Duration::from_secs(5),
                    accept_pause: Duration::from_secs(1),
                    max: 64,
                    // limits.body, the largest body the server takes.
                    drain_bytes: 10_485_760,
                    drain_time: Duration::from_secs(5),
                },
                threads: crate::runtime::Threads {
                    workers: 6.try_into().expect("above 0"),
                    blocking: 40.try_into().expect("above 0"),
                },
                supported_critical: ["known", "other"].map(String::from).into(),
                mcp: crate::mcp::Limits {
                    calls_per_second: 20,
                    concurrent: 8,
                    response_bytes: 262_144,
                    write_tools: crate::mcp::WriteTools::named(&[
                        "vcon_store".to_owned(),
                        "legal_hold".to_owned(),
                    ])
                    .expect("two tools that write"),
                },
                search: crate::search::Settings {
                    enabled: true,
                    max_window: Duration::from_secs(7 * 86_400),
                    max_scan: 500,
                    max_hits: 50,
                    max_bytes: 64 << 20,
                    max_vcon_bytes: 8 << 20,
                    max_time: Duration::from_secs(10),
                    per_key: 12,
                    per_tenant: 60,
                    concurrent: 1,
                },
                reports: crate::api::ReportLimits {
                    per_minute: 300,
                    per_address: 30,
                },
                rates: RateLimits {
                    key: Some(crate::limits::Rate {
                        per_second: 50,
                        burst: 100,
                    }),
                    tenant: Some(crate::limits::Rate {
                        per_second: 200,
                        burst: 400,
                    }),
                },
                quota: crate::limits::Quota {
                    bytes: Some(1_099_511_627_776),
                    vcons: Some(10_000_000),
                },
                storage: Storage {
                    objects: ObjectStore::S3(S3Settings {
                        endpoint: Some("https://objects.example.com:9000".to_owned()),
                        region: "eu-west-1".to_owned(),
                        bucket: "vcon".to_owned(),
                        prefix: "server-a/".to_owned(),
                        path_style: true,
                        access_key_id: Some("vcon-server".to_owned()),
                        secret_access_key_file: Some("/etc/vcon-server/s3.secret".into()),
                        allow_http: true,
                        ca_file: Some("/etc/vcon-server/s3-ca.pem".into()),
                        allow_versioning: true,
                        timeout: Duration::from_secs(60),
                        tls_profile: crate::tls::Profile::Hybrid,
                    }),
                    parquet: Some(ParquetSettings {
                        pack_interval: Duration::from_secs(600),
                        pack_limit: 8_388_608,
                        reader_grace: Duration::from_secs(1800),
                    }),
                },
                export: Export {
                    s3: Some(ExportS3 {
                        endpoint: Some("https://analytics.example.com".to_owned()),
                        region: "eu-west-2".to_owned(),
                        path_style: true,
                        access_key_id: Some("vcon-export".to_owned()),
                        secret_access_key_file: Some("/etc/vcon-server/export.secret".into()),
                        allow_http: true,
                        ca_file: Some("/etc/vcon-server/export-ca.pem".into()),
                        timeout: Duration::from_secs(120),
                        tls_profile: crate::tls::Profile::Hybrid,
                    }),
                },
                catalog: CatalogStore::Postgres(Box::new(PostgresSettings {
                    hosts: ["db1.example.com", "192.0.2.10", "2001:db8::10"]
                        .map(String::from)
                        .into(),
                    port: 6432,
                    dbname: "vcon".to_owned(),
                    user: "vcon_app".to_owned(),
                    ca_file: Some("/etc/vcon-server/pg-ca.pem".into()),
                    password_file: Some("/etc/vcon-server/postgres.password".into()),
                    client_cert_file: Some("/etc/vcon-server/pg-client.pem".into()),
                    client_key_file: Some("/etc/vcon-server/pg-client.key".into()),
                    pool: 8,
                    connect_timeout: Duration::from_secs(10),
                    statement_timeout: Duration::from_secs(60),
                    lock_timeout: Duration::from_secs(20),
                    tls_profile: crate::tls::Profile::Hybrid,
                })),
                operator: Some(Operator {
                    listen: "127.0.0.1:8444".parse().expect("address"),
                    tls_cert: "/etc/vcon-server/operator-cert.pem".into(),
                    tls_key: "/etc/vcon-server/operator-key.pem".into(),
                    public_origin: Origin::parse("https://ops.example.com:8444"),
                }),
                public_origin: Origin::parse("https://vcon.example.com"),
                keys_no_expiry: false,
                keys_expiry_warning_days: 45,
                key_wrap: KeyWrapSettings {
                    backend: None,
                    vault_transit: Some(TransitSettings {
                        kind: crate::key_wrap::blob::BackendKind::VaultTransit,
                        address: "https://vault.example.com:8200".to_owned(),
                        mount: "transit".to_owned(),
                        key: "vcon-server".to_owned(),
                        token_file: "/etc/vcon-server/vault.token".into(),
                        ca_file: Some("/etc/vcon-server/vault-ca.pem".into()),
                        allow_http: false,
                        timeout: Duration::from_secs(10),
                    }),
                    openbao_transit: Some(TransitSettings {
                        kind: crate::key_wrap::blob::BackendKind::OpenbaoTransit,
                        address: "https://bao.example.com:8200".to_owned(),
                        mount: "transit".to_owned(),
                        key: "vcon-server".to_owned(),
                        token_file: "/etc/vcon-server/bao.token".into(),
                        ca_file: Some("/etc/vcon-server/bao-ca.pem".into()),
                        allow_http: false,
                        timeout: Duration::from_secs(10),
                    }),
                    start_parallel: 4,
                    idle_close_after: Some(Duration::from_secs(900)),
                    max_open_tenants: std::num::NonZeroUsize::new(4096),
                },
                audit: AuditSettings {
                    checkpoint_interval: Duration::from_secs(300),
                    close_after: Duration::from_secs(900),
                    signature_algorithm: SignatureScheme::MlDsa65,
                    anchor: Some("/var/log/vcon-server/anchor.log".into()),
                },
                backup: BackupSettings {
                    recipients: vec![Recipient {
                        file: "/etc/vcon-server/custodian-a.pub".into(),
                        id: crate::seal::Hex([10; 48]),
                    }],
                    single_recipient: true,
                    signing_key: Some("/etc/vcon-server/backup-signing.key".into()),
                    require_sealed: true,
                },
                signatures: SignatureSettings {
                    trusted_keys: Some("/etc/vcon-server/trusted-keys.jwks".into()),
                    algorithms: Some(vec![Algorithm::Rs256, Algorithm::MlDsa65]),
                    require: true,
                    refuse_unsigned: true,
                },
                url_fetch: crate::fetch::Settings {
                    hosts: vec![
                        "media.example.com".to_owned(),
                        "*.recordings.example.net".to_owned(),
                    ],
                    max_bytes: 1 << 20,
                    timeout: Duration::from_secs(5),
                    max_files: 4,
                },
                decryption_key_dir: Some("/etc/vcon-server/decryption".into()),
                recording_law_acknowledged: true,
                log_catalog_holds: true,
                fleet: FleetSettings {
                    inventory: false,
                    group: Some("eu-west".to_owned()),
                },
                source_sha256: None,
            }),
            "every key the file writes is read into its field"
        );
    }

    /// `[signatures]`: the trusted keys and whether a signed vCon needs one.
    mod signatures {
        use super::*;

        fn with(table: &str) -> Result<Config, ConfigError> {
            parse(&format!("{LEAST}\n{table}"))
        }

        #[test]
        fn a_server_that_sets_nothing_trusts_no_key_and_requires_nothing() {
            let config = with("").expect("parses");
            assert_eq!(
                config.signatures,
                SignatureSettings::default(),
                "the defaults"
            );
            assert_eq!(
                config.signatures.trusted_keys, None,
                "no key file unless named"
            );
            assert!(!config.signatures.require, "off unless configured");
        }

        #[test]
        fn keys_without_require_only_name_the_keys() {
            let config = with("[signatures]\ntrusted_keys = \"/etc/vcon-server/keys.jwks\"\n")
                .expect("parses");
            assert_eq!(
                config.signatures.trusted_keys.as_deref(),
                Some(Path::new("/etc/vcon-server/keys.jwks")),
                "the file is named"
            );
            assert!(!config.signatures.require, "naming keys requires nothing");
        }

        /// Refusing the unsigned ones alone would take a signature by anyone:
        /// a start that says so is refused rather than read as less.
        #[test]
        fn refuse_unsigned_needs_require() {
            let table = |rest: &str| with(&format!("[signatures]\ntrusted_keys = \"/x\"\n{rest}"));
            let both = table("require = true\nrefuse_unsigned = true\n").expect("both");
            assert!(both.signatures.refuse_unsigned, "read into its field");
            let require = table("require = true\n").expect("require alone");
            assert!(
                !require.signatures.refuse_unsigned,
                "true means what it did"
            );
            for alone in [
                "refuse_unsigned = true\n",
                "require = false\nrefuse_unsigned = true\n",
            ] {
                let error = table(alone).expect_err("without require");
                assert_eq!(
                    error.0,
                    "signatures.refuse_unsigned needs signatures.require = true: alone, it would \
                     take a vCon signed by anyone",
                    "the refusal says why"
                );
            }
        }

        #[test]
        fn require_needs_keys_to_check_against() {
            let error = with("[signatures]\nrequire = true\n").expect_err("no keys");
            assert_eq!(
                error.0,
                "signatures.require needs signatures.trusted_keys: with no key, every signed vCon would be refused",
                "the refusal says why"
            );
            assert!(
                with("[signatures]\nrequire = false\n").is_ok(),
                "false needs none"
            );
        }

        #[test]
        fn the_algorithms_allowed_are_named_as_a_jws_names_them() {
            let named = |list: &str| {
                with(&format!(
                    "[signatures]\ntrusted_keys = \"/x\"\nalgorithms = {list}\n"
                ))
                .map(|config| config.signatures.algorithms)
                .map_err(|e| e.0)
            };
            assert_eq!(
                named("[\"ML-DSA-65\", \"ML-DSA-87\"]"),
                Ok(Some(vec![Algorithm::MlDsa65, Algorithm::MlDsa87])),
                "post-quantum signatures alone"
            );
            for (list, bad) in [
                ("[\"RS256\", \"none\"]", "none"),
                ("[\"ml-dsa-65\"]", "ml-dsa-65"),
                ("[\"HS256\"]", "HS256"),
            ] {
                assert_eq!(
                    named(list),
                    Err(format!(
                        "signatures.algorithms: {bad:?} is not one of RS256, ES256, ES384, EdDSA, \
                         ML-DSA-44, ML-DSA-65, ML-DSA-87"
                    )),
                    "{list}"
                );
            }
            assert_eq!(
                named("[]"),
                Err(
                    "signatures.algorithms is empty: with none allowed, no signature verifies"
                        .to_owned()
                ),
                "an empty list"
            );
            assert_eq!(
                with("[signatures]\nalgorithms = [\"ML-DSA-65\"]\n")
                    .expect_err("no keys")
                    .0,
                "signatures.algorithms needs signatures.trusted_keys: with no key, no signature \
                 is checked",
                "a setting that would do nothing"
            );
        }

        #[test]
        fn the_key_file_is_an_absolute_path() {
            let error = with("[signatures]\ntrusted_keys = \"keys.jwks\"\n").expect_err("relative");
            assert_eq!(
                error.0, "signatures.trusted_keys must be an absolute path",
                "the refusal names the key"
            );
        }

        #[test]
        fn an_unknown_key_of_the_table_is_refused() {
            assert!(
                with("[signatures]\nkeys = \"/x\"\n").is_err(),
                "a member the table does not have"
            );
            assert!(
                with("[signatures]\nrequire = \"yes\"\ntrusted_keys = \"/x\"\n").is_err(),
                "a text is not a bool"
            );
        }
    }

    mod operator_listener {
        use super::*;

        /// The least configuration, with an `[operator]` table made of `table`.
        fn with(table: &str) -> String {
            format!("{LEAST}\n{table}")
        }

        fn address(text: &str) -> SocketAddr {
            text.parse().expect("an address")
        }

        #[test]
        fn without_the_table_there_is_no_operator_listener() {
            assert_eq!(
                parse(LEAST).expect("parses").operator,
                None,
                "one listener, as before the table existed"
            );
        }

        #[test]
        fn the_table_with_its_address_alone_takes_the_servers_certificate_and_key() {
            let config = parse(&with("[operator]\nlisten = \"127.0.0.1:8444\"\n")).expect("parses");
            assert_eq!(
                config.operator,
                Some(Operator {
                    listen: address("127.0.0.1:8444"),
                    tls_cert: "/etc/vcon-server/cert.pem".into(),
                    tls_key: "/etc/vcon-server/key.pem".into(),
                    public_origin: None,
                }),
                "tls.cert and tls.key serve both listeners"
            );
        }

        #[test]
        fn the_table_may_name_a_certificate_and_key_of_its_own() {
            let config = parse(&with(
                "[operator]\nlisten = \"127.0.0.1:8444\"\n\n[operator.tls]\n\
                 cert = \"/etc/vcon-server/ops.pem\"\nkey = \"/etc/vcon-server/ops.key\"\n",
            ))
            .expect("parses");
            assert_eq!(
                config.operator,
                Some(Operator {
                    listen: address("127.0.0.1:8444"),
                    tls_cert: "/etc/vcon-server/ops.pem".into(),
                    tls_key: "/etc/vcon-server/ops.key".into(),
                    public_origin: None,
                }),
                "the operator listener's own pair"
            );
            assert_eq!(
                config.tls_cert,
                PathBuf::from("/etc/vcon-server/cert.pem"),
                "the tenant listener keeps its own"
            );
        }

        #[test]
        fn the_table_leaves_every_other_key_as_it_was() {
            let without = parse(LEAST).expect("parses");
            let with = parse(&with("[operator]\nlisten = \"127.0.0.1:8444\"\n")).expect("parses");
            assert_eq!(
                Config {
                    operator: None,
                    ..with
                },
                without,
                "only the operator member differs"
            );
        }

        #[test]
        fn the_operator_listener_may_be_on_any_address_the_operator_chooses() {
            for listen in [
                "127.0.0.1:8444",
                "[::1]:8444",
                "192.0.2.10:8444",
                "[2001:db8::10]:8444",
                "0.0.0.0:8444",
                "127.0.0.1:0",
            ] {
                let config =
                    parse(&with(&format!("[operator]\nlisten = \"{listen}\"\n"))).expect(listen);
                assert_eq!(
                    config.operator.expect("an operator listener").listen,
                    address(listen),
                    "{listen}"
                );
            }
        }

        #[test]
        fn the_same_port_on_another_address_is_another_socket() {
            for (tenant, operator) in [
                ("192.0.2.10:8443", "127.0.0.1:8443"),
                ("127.0.0.1:8443", "[::1]:8443"),
                ("0.0.0.0:8443", "[::1]:8443"),
            ] {
                let text = with(&format!("[operator]\nlisten = \"{operator}\"\n")).replace(
                    "127.0.0.1:8443\"\ndata_dir",
                    &format!("{tenant}\"\ndata_dir"),
                );
                assert!(
                    parse(&text).is_ok(),
                    "{tenant} and {operator}: {:?}",
                    parse(&text)
                );
            }
        }

        #[test]
        fn port_zero_twice_is_two_sockets() {
            let text = with("[operator]\nlisten = \"127.0.0.1:0\"\n")
                .replace("127.0.0.1:8443", "127.0.0.1:0");
            let config = parse(&text).expect("parses");
            assert_eq!(config.listen, address("127.0.0.1:0"), "the tenant listener");
            assert_eq!(
                config.operator.expect("an operator listener").listen,
                address("127.0.0.1:0"),
                "the operator listener"
            );
        }

        #[test]
        fn the_table_without_its_address_is_refused_by_name() {
            for table in [
                "[operator]\n",
                "[operator.tls]\ncert = \"a.pem\"\nkey = \"a.key\"\n",
            ] {
                let error = parse(&with(table)).expect_err("no address");
                assert!(error.0.contains("`listen`"), "{table}: {error}");
            }
        }

        #[test]
        fn the_tenant_listeners_own_socket_is_refused() {
            let error =
                parse(&with("[operator]\nlisten = \"127.0.0.1:8443\"\n")).expect_err("one socket");
            assert_eq!(
                error.0,
                "operator.listen: 127.0.0.1:8443 is the socket `listen` takes (127.0.0.1:8443); \
                 the operator listener needs an address or port of its own",
                "the refusal names both keys and both addresses"
            );
        }

        #[test]
        fn a_socket_the_tenant_listener_covers_is_refused() {
            for (tenant, operator) in [
                ("0.0.0.0:8443", "127.0.0.1:8443"),
                ("127.0.0.1:8443", "0.0.0.0:8443"),
                ("[::]:8443", "[::1]:8443"),
                ("[2001:db8::10]:8443", "[::]:8443"),
            ] {
                let text = with(&format!("[operator]\nlisten = \"{operator}\"\n")).replace(
                    "127.0.0.1:8443\"\ndata_dir",
                    &format!("{tenant}\"\ndata_dir"),
                );
                let error = parse(&text).expect_err("one socket");
                assert!(
                    error.0.starts_with("operator.listen: "),
                    "{tenant} and {operator}: {error}"
                );
            }
        }

        #[test]
        fn an_address_that_is_not_one_is_refused_by_name() {
            for listen in ["localhost:8444", "127.0.0.1", "8444", "", "127.0.0.1:99999"] {
                let error = parse(&with(&format!("[operator]\nlisten = \"{listen}\"\n")))
                    .expect_err(listen);
                assert!(error.0.contains("listen"), "{listen}: {error}");
            }
        }

        #[test]
        fn an_address_of_the_wrong_type_is_refused() {
            for value in ["8444", "true", "[\"127.0.0.1:8444\"]"] {
                let error =
                    parse(&with(&format!("[operator]\nlisten = {value}\n"))).expect_err(value);
                assert!(error.0.contains("listen"), "{value}: {error}");
            }
        }

        #[test]
        fn an_unknown_key_in_the_table_is_refused_by_name() {
            for (table, key) in [
                (
                    "[operator]\nlisten = \"127.0.0.1:8444\"\nport = 8444\n",
                    "port",
                ),
                (
                    "[operator]\nlisten = \"127.0.0.1:8444\"\n[operator.tls]\ncert = \"a\"\nkey = \"b\"\nca = \"c\"\n",
                    "ca",
                ),
                (
                    "[operator]\nlisten = \"127.0.0.1:8444\"\n[operator.limits]\nbody = 1\n",
                    "limits",
                ),
            ] {
                let error = parse(&with(table)).expect_err(key);
                assert!(error.0.contains(&format!("`{key}`")), "{key}: {error}");
            }
        }

        #[test]
        fn half_a_certificate_and_key_pair_is_refused_by_the_missing_half() {
            for (given, missing) in [("cert", "key"), ("key", "cert")] {
                let table = format!(
                    "[operator]\nlisten = \"127.0.0.1:8444\"\n[operator.tls]\n{given} = \"a.pem\"\n"
                );
                let error = parse(&with(&table)).expect_err(missing);
                assert!(
                    error.0.contains(&format!("`{missing}`")),
                    "{given} alone: {error}"
                );
            }
        }

        #[test]
        fn the_table_written_twice_is_refused() {
            let table = "[operator]\nlisten = \"127.0.0.1:8444\"\n[operator]\nlisten = \"127.0.0.1:8445\"\n";
            assert!(parse(&with(table)).is_err(), "TOML takes a table once");
        }

        #[test]
        fn operator_as_a_value_and_not_a_table_is_refused() {
            let text = format!("operator = \"127.0.0.1:8444\"\n{LEAST}");
            let error = parse(&text).expect_err("not a table");
            assert!(error.0.contains("operator"), "{error}");
        }

        #[test]
        fn two_addresses_are_one_socket_only_on_one_port_and_one_address() {
            let same = [
                ("127.0.0.1:8443", "127.0.0.1:8443"),
                ("0.0.0.0:8443", "127.0.0.1:8443"),
                ("192.0.2.10:8443", "0.0.0.0:8443"),
                ("[::]:8443", "[2001:db8::10]:8443"),
                ("[::1]:8443", "[::1]:8443"),
                ("0.0.0.0:8443", "0.0.0.0:8443"),
            ];
            for (a, b) in same {
                assert!(same_socket(address(a), address(b)), "{a} and {b}");
                assert!(same_socket(address(b), address(a)), "{b} and {a}");
            }
            let different = [
                ("127.0.0.1:8443", "127.0.0.1:8444"),
                ("127.0.0.1:8443", "192.0.2.10:8443"),
                ("0.0.0.0:8443", "0.0.0.0:8444"),
                ("127.0.0.1:8443", "[::1]:8443"),
                ("0.0.0.0:8443", "[::1]:8443"),
                ("127.0.0.1:0", "127.0.0.1:0"),
                ("0.0.0.0:0", "127.0.0.1:0"),
            ];
            for (a, b) in different {
                assert!(!same_socket(address(a), address(b)), "{a} and {b}");
                assert!(!same_socket(address(b), address(a)), "{b} and {a}");
            }
        }
    }

    /// `[key_wrap]`: the backend that holds the root key, which in this
    /// release is the master key file only, and how many tenant keys a
    /// start unwraps at once.
    mod key_wrap {
        use super::*;

        fn with(table: &str) -> Result<Config, ConfigError> {
            parse(&format!("{LEAST}\n{table}"))
        }

        #[test]
        fn without_the_table_the_backend_is_the_file_and_eight_unwrap_at_once() {
            let config = parse(LEAST).expect("parses");
            assert_eq!(config.key_wrap.start_parallel, 8, "the default");
        }

        #[test]
        fn the_file_backend_is_taken() {
            let config = with("[key_wrap]\nbackend = \"file\"\n").expect("parses");
            assert_eq!(config.key_wrap.start_parallel, 8, "the default");
        }

        #[test]
        fn start_parallel_is_read_as_written() {
            for n in [1, 8, 64] {
                let config = with(&format!("[key_wrap]\nstart_parallel = {n}\n")).expect("parses");
                assert_eq!(config.key_wrap.start_parallel, n, "start_parallel = {n}");
            }
        }

        #[test]
        fn a_backend_this_release_lacks_is_refused_naming_those_it_has() {
            for name in ["aws-kms", "gcp-kms", "azure-key-vault", "pkcs11"] {
                let error = with(&format!("[key_wrap]\nbackend = \"{name}\"\n")).expect_err(name);
                assert_eq!(
                    error.0,
                    format!(
                        "key_wrap.backend = \"{name}\": this release keeps the root key in the \
                         master key file (backend = \"file\", with master_key) or in the transit \
                         engine of HashiCorp Vault or OpenBao (vault-transit, openbao-transit)"
                    ),
                    "{name}"
                );
            }
        }

        const MASTER_LINE: &str = "master_key = \"/etc/vcon-server/master.key\"\n";

        /// LEAST without master_key, with `table` after it.
        fn without_master(table: &str) -> Result<Config, ConfigError> {
            assert!(LEAST.contains(MASTER_LINE), "LEAST sets master_key");
            parse(&format!("{}\n{table}", LEAST.replace(MASTER_LINE, "")))
        }

        /// A `[key_wrap.<kind>]` table with `lines` after its three
        /// required keys.
        fn transit_table(kind: &str, lines: &str) -> String {
            format!(
                "[key_wrap.{kind}]\naddress = \"https://bao.example.com:8200\"\n\
                 key = \"vcon-server\"\ntoken_file = \"/etc/vcon-server/bao.token\"\n{lines}"
            )
        }

        #[test]
        fn a_transit_engine_holds_the_root_with_its_table_and_no_master_key() {
            for (kind, name) in [
                (
                    crate::key_wrap::blob::BackendKind::VaultTransit,
                    "vault-transit",
                ),
                (
                    crate::key_wrap::blob::BackendKind::OpenbaoTransit,
                    "openbao-transit",
                ),
            ] {
                let config = without_master(&format!(
                    "[key_wrap]\nbackend = \"{name}\"\n{}",
                    transit_table(name, "")
                ))
                .expect(name);
                assert_eq!(config.key_wrap.backend, Some(kind), "{name}");
                assert_eq!(config.master_key, None, "{name}: no master key file");
                let table = config.key_wrap.transit(kind).expect("its table");
                assert_eq!(
                    table,
                    &TransitSettings {
                        kind,
                        address: "https://bao.example.com:8200".to_owned(),
                        mount: "transit".to_owned(),
                        key: "vcon-server".to_owned(),
                        token_file: "/etc/vcon-server/bao.token".into(),
                        ca_file: None,
                        allow_http: false,
                        timeout: Duration::from_secs(10),
                    },
                    "{name}: the defaults"
                );
            }
        }

        #[test]
        fn every_key_of_a_transit_table_is_read_as_written() {
            let config = with(&transit_table(
                "openbao-transit",
                "mount = \"kms/transit\"\nca_file = \"/etc/vcon-server/bao-ca.pem\"\n\
                 timeout = 300\n",
            ))
            .expect("parses");
            let table = config.key_wrap.openbao_transit.expect("the table");
            assert_eq!(table.mount, "kms/transit", "a nested mount");
            assert_eq!(
                table.ca_file,
                Some("/etc/vcon-server/bao-ca.pem".into()),
                "ca_file"
            );
            assert_eq!(
                table.timeout,
                Duration::from_secs(300),
                "the longest timeout"
            );
            assert_eq!(
                config.key_wrap.backend, None,
                "a table alone, for rekey master --to-backend, leaves the file the root"
            );
        }

        #[test]
        fn a_transit_backend_without_its_table_is_refused() {
            let error = without_master("[key_wrap]\nbackend = \"openbao-transit\"\n")
                .expect_err("no table");
            assert_eq!(
                error.0,
                "key_wrap.backend = \"openbao-transit\" needs the [key_wrap.openbao-transit] \
                 table: the service's address, its key and the file of its token",
                "the text"
            );
            let error = without_master(&format!(
                "[key_wrap]\nbackend = \"vault-transit\"\n{}",
                transit_table("openbao-transit", "")
            ))
            .expect_err("the other kind's table");
            assert!(error.0.contains("[key_wrap.vault-transit]"), "{error}");
        }

        #[test]
        fn master_key_with_a_key_backend_is_refused_as_a_second_root() {
            let error = with(&format!(
                "[key_wrap]\nbackend = \"openbao-transit\"\n{}",
                transit_table("openbao-transit", "")
            ))
            .expect_err("both");
            assert_eq!(
                error.0,
                "master_key is set, but key_wrap.backend = \"openbao-transit\" holds the root \
                 key: remove master_key (rekey master --to-backend moves the data from the master \
                 key file)",
                "the text"
            );
        }

        #[test]
        fn the_master_key_file_backend_needs_master_key() {
            for table in ["", "[key_wrap]\nbackend = \"file\"\n"] {
                let error = without_master(table).expect_err("no master key");
                assert!(
                    error.0.starts_with("missing field `master_key`"),
                    "{table:?}: {error}"
                );
            }
        }

        #[test]
        fn a_key_backend_with_the_catalogs_in_postgresql_is_refused() {
            let text = format!(
                "{}\n[key_wrap]\nbackend = \"openbao-transit\"\n{}",
                super::catalog::postgres_text().replace(MASTER_LINE, ""),
                transit_table("openbao-transit", "")
            );
            let error = parse(&text).expect_err("postgres");
            assert_eq!(
                error.0,
                "key_wrap.backend = \"openbao-transit\" needs the catalogs in the data \
                 directory: this release keeps the root of a registry in PostgreSQL in the \
                 master key file only",
                "the text"
            );
        }

        #[test]
        fn a_transit_address_that_is_not_an_https_origin_is_refused() {
            for (address, extra, why) in [
                (
                    "http://127.0.0.1:8200",
                    "",
                    "is plain HTTP; set key_wrap.openbao-transit.allow_http",
                ),
                (
                    "http://127.0.0.1:8200",
                    "allow_http = true\nca_file = \"/ca.pem\"\n",
                    "uses no certificate",
                ),
                ("ftp://bao.example.com", "", "is not an https:// URL"),
                ("bao.example.com:8200", "", "is not an https:// URL"),
                ("not a url", "", "is not a URL"),
                (
                    "https://bao.example.com:8200/v1",
                    "",
                    "scheme, host and port only",
                ),
                (
                    "https://u:p@bao.example.com",
                    "",
                    "scheme, host and port only",
                ),
                (
                    "https://bao.example.com/?a=1",
                    "",
                    "scheme, host and port only",
                ),
            ] {
                let text = transit_table("openbao-transit", extra)
                    .replace("https://bao.example.com:8200", address);
                let error = with(&text).expect_err(address);
                assert!(
                    error.0.starts_with("key_wrap.openbao-transit.address: ")
                        && error.0.contains(why),
                    "{address}: {error}"
                );
            }
            for host in crate::plain_http::hosts::others() {
                let text = transit_table("openbao-transit", "allow_http = true\n").replace(
                    "https://bao.example.com:8200",
                    &format!("http://{host}:8200"),
                );
                let error = with(&text).expect_err(&host);
                assert!(
                    error.0.contains(
                        "is plain HTTP to another machine; allow_http accepts only this machine"
                    ),
                    "{host}: {error}"
                );
            }
            let config = with(
                &transit_table("openbao-transit", "allow_http = true\n")
                    .replace("https://bao.example.com:8200", "http://127.0.0.1:8200/"),
            )
            .expect("a test service");
            assert_eq!(
                config.key_wrap.openbao_transit.expect("table").address,
                "http://127.0.0.1:8200",
                "plain HTTP when allowed, the trailing slash left out"
            );
        }

        #[test]
        fn a_mount_or_key_that_is_not_a_name_is_refused() {
            for mount in ["/transit", "transit/", "a//b", "..", "a b", "a?b", ""] {
                let error = with(&transit_table(
                    "openbao-transit",
                    &format!("mount = {mount:?}\n"),
                ))
                .expect_err(mount);
                assert!(
                    error.0.starts_with("key_wrap.openbao-transit.mount: "),
                    "{mount:?}: {error}"
                );
            }
            for key in ["a/b", ".", "", "k%y"] {
                let error = with(
                    &transit_table("openbao-transit", "")
                        .replace("key = \"vcon-server\"", &format!("key = {key:?}")),
                )
                .expect_err(key);
                assert!(
                    error.0.starts_with("key_wrap.openbao-transit.key: "),
                    "{key:?}: {error}"
                );
            }
        }

        #[test]
        fn a_transit_timeout_out_of_range_is_refused() {
            for n in ["0", "301", "-5"] {
                let error = with(&transit_table(
                    "openbao-transit",
                    &format!("timeout = {n}\n"),
                ))
                .expect_err(n);
                assert_eq!(
                    error.0,
                    format!(
                        "key_wrap.openbao-transit.timeout: {n}: a request may take 1 to 300 seconds"
                    ),
                    "{n}"
                );
            }
        }

        #[test]
        fn a_transit_table_missing_a_required_key_or_with_an_unknown_one_is_refused() {
            for key in ["address", "key", "token_file"] {
                let text = transit_table("openbao-transit", "")
                    .lines()
                    .filter(|l| !l.starts_with(&format!("{key} =")))
                    .collect::<Vec<_>>()
                    .join("\n");
                let error = with(&text).expect_err(key);
                assert!(
                    error.0.contains(&format!("missing field `{key}`")),
                    "{key}: {error}"
                );
            }
            assert!(
                with(&transit_table("openbao-transit", "role_id_file = \"/r\"\n")).is_err(),
                "an unknown key"
            );
        }

        #[test]
        fn an_unknown_backend_is_refused_with_the_names() {
            let error = with("[key_wrap]\nbackend = \"hsm\"\n").expect_err("unknown");
            assert_eq!(
                error.0,
                "key_wrap.backend = \"hsm\" is not a key backend: file, aws-kms, gcp-kms, \
                 azure-key-vault, vault-transit, openbao-transit or pkcs11",
                "the text"
            );
        }

        #[test]
        fn start_parallel_out_of_range_is_refused() {
            for n in ["0", "65", "-1", "1000000"] {
                let error = with(&format!("[key_wrap]\nstart_parallel = {n}\n")).expect_err(n);
                assert!(error.0.contains("key_wrap.start_parallel"), "{n}: {error}");
            }
        }

        #[test]
        fn a_value_of_another_type_is_refused() {
            for table in [
                "[key_wrap]\nbackend = 1\n",
                "[key_wrap]\nbackend = [\"file\"]\n",
                "[key_wrap]\nstart_parallel = \"8\"\n",
                "[key_wrap]\nstart_parallel = 2.5\n",
            ] {
                assert!(with(table).is_err(), "{table}");
            }
        }

        #[test]
        fn another_key_in_the_table_is_refused() {
            let error = with("[key_wrap]\ncall_timeout = 5\n").expect_err("an unknown key");
            assert!(error.0.contains("call_timeout"), "{error}");
        }

        #[test]
        fn without_the_bounds_no_store_is_closed() {
            let config = parse(LEAST).expect("parses");
            assert_eq!(
                config.key_wrap.cache_bounds(),
                crate::tenants::CacheBounds::default(),
                "no bound unless configured"
            );
        }

        #[test]
        fn idle_close_after_is_read_as_seconds() {
            let config = with("[key_wrap]\nidle_close_after = 900\n").expect("parses");
            assert_eq!(
                config.key_wrap.cache_bounds().idle_close_after,
                Some(std::time::Duration::from_secs(900)),
                "900 s"
            );
        }

        #[test]
        fn max_open_tenants_is_read_as_written() {
            let config = with("[key_wrap]\nmax_open_tenants = 4096\n").expect("parses");
            assert_eq!(
                config.key_wrap.cache_bounds().max_open_tenants,
                std::num::NonZeroUsize::new(4096),
                "4096 open at most"
            );
        }

        #[test]
        fn both_bounds_are_taken_together_with_the_file_backend() {
            let config = with(
                "[key_wrap]\nbackend = \"file\"\nidle_close_after = 60\nmax_open_tenants = 2\n",
            )
            .expect("parses");
            assert_eq!(
                config.key_wrap.cache_bounds(),
                crate::tenants::CacheBounds {
                    idle_close_after: Some(std::time::Duration::from_secs(60)),
                    max_open_tenants: std::num::NonZeroUsize::new(2),
                },
                "both, under the master key file"
            );
        }

        #[test]
        fn the_bounds_at_their_ends_are_taken() {
            for (key, n) in [
                ("idle_close_after", "1"),
                ("idle_close_after", "31536000"),
                ("max_open_tenants", "1"),
                ("max_open_tenants", "1000000"),
            ] {
                assert!(
                    with(&format!("[key_wrap]\n{key} = {n}\n")).is_ok(),
                    "{key} = {n}"
                );
            }
        }

        #[test]
        fn an_idle_close_after_out_of_range_is_refused_by_name() {
            for n in ["0", "-1", "31536001"] {
                let error = with(&format!("[key_wrap]\nidle_close_after = {n}\n")).expect_err(n);
                assert_eq!(
                    error.0,
                    format!(
                        "key_wrap.idle_close_after = {n}: a tenant's Store closes after 1 to \
                         31536000 seconds unused"
                    ),
                    "{n}"
                );
            }
        }

        #[test]
        fn a_max_open_tenants_out_of_range_is_refused_by_name() {
            for n in ["0", "-1", "1000001"] {
                let error = with(&format!("[key_wrap]\nmax_open_tenants = {n}\n")).expect_err(n);
                assert_eq!(
                    error.0,
                    format!(
                        "key_wrap.max_open_tenants = {n}: 1 to 1000000 tenants' Stores may be \
                         open at once"
                    ),
                    "{n}"
                );
            }
        }

        #[test]
        fn a_bound_of_another_type_is_refused() {
            for table in [
                "[key_wrap]\nidle_close_after = \"900\"\n",
                "[key_wrap]\nidle_close_after = 1.5\n",
                "[key_wrap]\nmax_open_tenants = \"64\"\n",
                "[key_wrap]\nmax_open_tenants = true\n",
            ] {
                assert!(with(table).is_err(), "{table}");
            }
        }

        #[test]
        fn an_empty_table_leaves_the_defaults() {
            assert_eq!(
                with("[key_wrap]\n")
                    .expect("parses")
                    .key_wrap
                    .start_parallel,
                8,
                "a table with no key"
            );
        }

        #[test]
        fn the_backend_name_is_case_sensitive() {
            assert!(
                with("[key_wrap]\nbackend = \"File\"\n").is_err(),
                "File is not file"
            );
        }

        #[test]
        fn the_smallest_and_largest_start_parallel_are_taken() {
            assert_eq!(
                with("[key_wrap]\nstart_parallel = 1\nbackend = \"file\"\n")
                    .expect("parses")
                    .key_wrap
                    .start_parallel,
                1,
                "one at a time"
            );
        }
    }

    /// `[backup]`: whom backups are sealed to, what signs them, and whether
    /// a plain one is refused.
    mod backup {
        use super::*;

        fn with(table: &str) -> Result<Config, ConfigError> {
            parse(&format!("{LEAST}\n[backup]\n{table}"))
        }

        #[test]
        fn without_the_table_nothing_is_sealed_and_a_plain_backup_is_allowed() {
            let config = parse(LEAST).expect("parses");
            assert_eq!(config.backup, BackupSettings::default(), "the defaults");
            assert!(!config.backup.require_sealed, "a plain backup is allowed");
        }

        #[test]
        fn sealing_may_be_required_with_the_keys_named_on_the_command_line() {
            let config = with("require_sealed = true\n").expect("parses");
            assert!(config.backup.require_sealed, "as written");
        }

        /// `backup.recipients` with a key for each of `ids`, each byte of
        /// its id the number.
        fn recipients(ids: impl Iterator<Item = u8>) -> String {
            let keys: Vec<String> = ids
                .map(|n| {
                    let id = format!("{n:02x}").repeat(48);
                    format!("{{ file = \"/k/{n}.pub\", id = \"{id}\" }}")
                })
                .collect();
            format!("recipients = [{}]\n", keys.join(", "))
        }

        const SIGNED: &str = "signing_key = \"/s.key\"\n";

        #[test]
        fn recipients_without_a_signing_key_are_refused() {
            let error = with(&recipients(1..3)).expect_err("no signing key");
            assert!(
                error
                    .0
                    .starts_with("backup.recipients needs backup.signing_key"),
                "{error}"
            );
        }

        /// One lost key must not lose every backup unless that was chosen.
        #[test]
        fn one_recipient_is_refused_unless_it_is_said_to_be_enough() {
            let one = recipients(1..2) + SIGNED;
            let error = with(&one).expect_err("one key");
            assert!(error.0.contains("every backup is lost"), "{error}");
            let config = with(&(one + "single_recipient = true\n")).expect("parses");
            assert_eq!(config.backup.recipients.len(), 1, "as chosen");
        }

        #[test]
        fn the_same_recipient_twice_is_not_two() {
            let twice = recipients([5, 5].into_iter()) + SIGNED;
            let error = with(&twice).expect_err("one key, named twice");
            assert!(error.0.contains("twice"), "{error}");
        }

        #[test]
        fn a_recipient_without_a_whole_id_is_refused() {
            for id in ["", "0a", &"0A".repeat(48), &"0a".repeat(49)] {
                let error = with(&format!(
                    "recipients = [{{ file = \"/a.pub\", id = \"{id}\" }}]\n{SIGNED}"
                ))
                .expect_err("not an id");
                assert!(error.0.contains("the id of /a.pub"), "{id}: {error}");
            }
            assert!(
                with(&format!("recipients = [{{ file = \"/a.pub\" }}]\n{SIGNED}")).is_err(),
                "no id at all"
            );
        }

        #[test]
        fn a_signing_key_inside_the_data_directory_is_refused() {
            for file in [
                "/var/lib/vcon-server/s.key",
                "/var/lib/other/../vcon-server/s.key",
            ] {
                let error = with(&format!("signing_key = \"{file}\"\n")).expect_err("inside");
                assert!(
                    error.0.starts_with("backup.signing_key is inside data_dir"),
                    "{file}: {error}"
                );
            }
        }

        #[test]
        fn relative_paths_are_refused() {
            let error = with("signing_key = \"s.key\"\n").expect_err("relative");
            assert_eq!(
                error.0, "backup.signing_key must be an absolute path",
                "the key is named"
            );
            let relative = recipients(1..3).replace("/k/2.pub", "2.pub") + SIGNED;
            let error = with(&relative).expect_err("relative");
            assert_eq!(
                error.0, "backup.recipients: each file must be an absolute path",
                "the key is named"
            );
        }

        #[test]
        fn sixteen_recipients_are_the_most() {
            assert_eq!(SEAL_TO_MOST, 16, "the format's bound");
            assert!(with(&(recipients(0..16) + SIGNED)).is_ok(), "sixteen");
            let error = with(&(recipients(0..17) + SIGNED)).expect_err("seventeen");
            assert!(error.0.contains("names 17 keys"), "{error}");
        }

        #[test]
        fn an_unknown_key_is_refused() {
            assert!(with("sealed = true\n").is_err(), "[backup]");
        }
    }

    /// `[audit]`: how often the checkpoint job runs, how long a counted
    /// record stays open, and the anchor file.
    mod audit {
        use super::*;

        fn with(table: &str) -> Result<Config, ConfigError> {
            parse(&format!("{LEAST}\n{table}"))
        }

        #[test]
        fn without_the_table_the_job_runs_each_minute_and_closes_after_two() {
            let config = parse(LEAST).expect("parses");
            assert_eq!(config.audit, AuditSettings::default(), "the defaults");
            assert_eq!(
                (
                    config.audit.checkpoint_interval,
                    config.audit.close_after,
                    config.audit.anchor
                ),
                (Duration::from_secs(60), Duration::from_secs(120), None),
                "60 s, 120 s, no anchor file"
            );
        }

        #[test]
        fn each_key_is_read_as_written() {
            let config = with(
                "[audit]\ncheckpoint_interval = 30\nclose_after = 300\n\n\
                 [audit.anchor]\nfile = \"/var/log/vcon-server/anchor.log\"\n",
            )
            .expect("parses");
            assert_eq!(
                config.audit.checkpoint_interval,
                Duration::from_secs(30),
                "interval"
            );
            assert_eq!(
                config.audit.close_after,
                Duration::from_secs(300),
                "close_after"
            );
            assert_eq!(
                config.audit.anchor.as_deref(),
                Some(Path::new("/var/log/vcon-server/anchor.log")),
                "the anchor file"
            );
        }

        #[test]
        fn a_key_left_out_keeps_its_default() {
            let config = with("[audit]\nclose_after = 600\n").expect("parses");
            assert_eq!(
                config.audit.checkpoint_interval,
                Duration::from_secs(60),
                "default"
            );
            assert_eq!(
                config.audit.close_after,
                Duration::from_secs(600),
                "written"
            );
        }

        #[test]
        fn a_zero_is_refused_naming_its_key() {
            for key in ["checkpoint_interval", "close_after"] {
                let error = with(&format!("[audit]\n{key} = 0\n")).expect_err(key);
                assert_eq!(error.0, format!("audit.{key} must be more than 0"), "{key}");
            }
        }

        #[test]
        fn an_unknown_key_is_refused() {
            assert!(with("[audit]\ninterval = 60\n").is_err(), "[audit]");
            assert!(
                with("[audit.anchor]\npath = \"/x\"\n").is_err(),
                "[audit.anchor]"
            );
        }

        #[test]
        fn the_signature_algorithm_is_one_of_four_names() {
            assert_eq!(
                with("").expect("parses").audit.signature_algorithm,
                SignatureScheme::Ed25519,
                "unless configured"
            );
            for scheme in SignatureScheme::ALL {
                let text = format!("[audit]\nsignature_algorithm = \"{}\"\n", scheme.name());
                let config = with(&text).expect("one of the four names");
                assert_eq!(config.audit.signature_algorithm, scheme, "{text}");
            }
            for name in ["Ed25519", "ml-dsa-65", "RS256", ""] {
                let error = with(&format!("[audit]\nsignature_algorithm = \"{name}\"\n"));
                assert_eq!(
                    error.expect_err(name).0,
                    format!(
                        "audit.signature_algorithm: {name:?} is not one of ed25519, ML-DSA-44, \
                         ML-DSA-65, ML-DSA-87"
                    ),
                    "{name:?}"
                );
            }
        }

        #[test]
        fn an_anchor_table_without_its_file_is_refused() {
            assert!(
                with("[audit.anchor]\n").is_err(),
                "file is required in the table"
            );
        }

        #[test]
        fn an_anchor_file_inside_the_data_directory_is_refused() {
            // The anchor is outside so that a restored data directory does
            // not take it back with it.
            for file in [
                "/var/lib/vcon-server/anchor.log",
                "/var/lib/vcon-server/sub/anchor.log",
                "/var/lib/other/../vcon-server/anchor.log",
                "/var/lib/./vcon-server/anchor.log",
            ] {
                let error = with(&format!("[audit.anchor]\nfile = \"{file}\"\n"))
                    .expect_err("inside data_dir");
                assert_eq!(
                    error.0,
                    "audit.anchor.file is inside data_dir: a copy of the data directory put \
                     back would put back the anchor file with it; keep it outside",
                    "the refusal of {file}"
                );
            }
        }

        #[test]
        fn an_anchor_file_beside_the_data_directory_is_taken() {
            // A sibling whose name starts with the data directory's name is
            // not inside it.
            let config = with("[audit.anchor]\nfile = \"/var/lib/vcon-server-anchor.log\"\n")
                .expect("a sibling path");
            assert_eq!(
                config.audit.anchor.as_deref(),
                Some(Path::new("/var/lib/vcon-server-anchor.log")),
                "the sibling file"
            );
        }

        #[test]
        fn a_relative_anchor_file_is_refused() {
            let error = with("[audit.anchor]\nfile = \"anchor.log\"\n").expect_err("relative path");
            assert_eq!(
                error.0, "audit.anchor.file must be an absolute path",
                "the refusal"
            );
        }
    }

    /// `[fleet]`: whether the inventory is served, and the group named in
    /// it.
    mod fleet {
        use super::*;

        fn with(table: &str) -> Result<Config, ConfigError> {
            parse(&format!("{LEAST}\n{table}"))
        }

        #[test]
        fn without_the_table_nothing_is_served() {
            assert_eq!(
                parse(LEAST).expect("parses").fleet,
                FleetSettings::default(),
                "off, and no group"
            );
            assert!(
                !with("[fleet]\n").expect("parses").fleet.inventory,
                "a table with no key serves no inventory"
            );
        }

        #[cfg(feature = "fleet")]
        #[test]
        fn inventory_true_serves_it_in_a_fleet_build() {
            let config =
                with("[fleet]\ninventory = true\ngroup = \"eu-west.prod_1\"\n").expect("parses");
            assert!(config.fleet.inventory, "inventory = true is read");
            assert_eq!(
                config.fleet.group.as_deref(),
                Some("eu-west.prod_1"),
                "the group is read as written"
            );
        }

        #[cfg(not(feature = "fleet"))]
        #[test]
        fn inventory_true_is_refused_by_a_build_without_fleet() {
            let error = with("[fleet]\ninventory = true\n").expect_err("no fleet support");
            assert!(
                error.0.contains("fleet.inventory") && error.0.contains("cargo feature fleet"),
                "the refusal names the key and the feature: {error}"
            );
            assert!(
                !with("[fleet]\ninventory = false\n")
                    .expect("false parses in any build")
                    .fleet
                    .inventory,
                "false is off"
            );
        }

        #[test]
        fn a_group_that_is_empty_long_or_not_a_name_is_refused() {
            let long = "g".repeat(FLEET_GROUP_MAX + 1);
            for group in ["", "eu west", "eu/west", "\u{e9}u", long.as_str()] {
                let error = with(&format!("[fleet]\ngroup = {group:?}\n")).expect_err(group);
                assert!(
                    error.0.contains("fleet.group"),
                    "{group:?}: the refusal names the key: {error}"
                );
            }
            let longest = "g".repeat(FLEET_GROUP_MAX);
            assert_eq!(
                with(&format!("[fleet]\ngroup = {longest:?}\n"))
                    .expect("the longest group parses")
                    .fleet
                    .group,
                Some(longest),
                "{FLEET_GROUP_MAX} bytes is allowed"
            );
        }

        #[test]
        fn another_key_or_a_wrong_type_is_refused() {
            for table in [
                "[fleet]\nreport_url = \"https://center.example.net\"\n",
                "[fleet]\ninventory = \"yes\"\n",
                "[fleet]\ngroup = 1\n",
            ] {
                assert!(with(table).is_err(), "{table}: refused");
            }
        }
    }

    /// `recording_law.acknowledged`: whether the operator has read the
    /// notice on recording law, which a start otherwise logs.
    mod recording_law {
        use super::*;

        fn with(table: &str) -> Result<Config, ConfigError> {
            parse(&format!("{LEAST}\n{table}"))
        }

        #[test]
        fn without_the_key_the_notice_is_not_acknowledged() {
            assert!(
                !parse(LEAST).expect("parses").recording_law_acknowledged,
                "the default: a start logs the notice"
            );
            assert!(
                !with("[recording_law]\n")
                    .expect("parses")
                    .recording_law_acknowledged,
                "a table with no key"
            );
        }

        #[test]
        fn the_key_is_read_as_written() {
            for (text, want) in [("true", true), ("false", false)] {
                let config =
                    with(&format!("[recording_law]\nacknowledged = {text}\n")).expect("parses");
                assert_eq!(
                    config.recording_law_acknowledged, want,
                    "acknowledged = {text}"
                );
            }
        }

        #[test]
        fn a_value_that_is_not_a_boolean_is_refused() {
            for text in ["\"true\"", "1", "\"yes\"", "[]"] {
                let error =
                    with(&format!("[recording_law]\nacknowledged = {text}\n")).expect_err(text);
                assert!(error.0.contains("acknowledged"), "{text}: {error}");
            }
        }

        #[test]
        fn another_key_in_the_table_or_the_key_outside_it_is_refused() {
            let error = with("[recording_law]\nlawful = true\n").expect_err("an unknown key");
            assert!(error.0.contains("lawful"), "{error}");
            let error =
                parse(&format!("acknowledged = true\n{LEAST}")).expect_err("the wrong place");
            assert!(error.0.contains("acknowledged"), "{error}");
        }
    }

    /// `log.catalog_holds`: whether the holds of the catalogs' connections
    /// are logged each minute.
    mod log {
        use super::*;

        #[test]
        fn the_totals_are_off_unless_the_key_is_true() {
            for (table, want) in [
                ("", false),
                ("[log]\n", false),
                ("[log]\ncatalog_holds = false\n", false),
                ("[log]\ncatalog_holds = true\n", true),
            ] {
                assert_eq!(
                    parse(&format!("{LEAST}\n{table}"))
                        .expect("parses")
                        .log_catalog_holds,
                    want,
                    "with {table:?}"
                );
            }
        }

        #[test]
        fn a_value_that_is_not_a_boolean_or_another_key_is_refused() {
            for line in [
                "catalog_holds = 1",
                "catalog_holds = \"true\"",
                "level = \"debug\"",
            ] {
                let error = parse(&format!("{LEAST}\n[log]\n{line}\n")).expect_err(line);
                let key = line.split(' ').next().expect("a key");
                assert!(error.0.contains(key), "{line}: {error}");
            }
        }
    }

    /// `keys.no_expiry`: whether a key may be made with no expiry.
    mod key_expiry {
        use super::*;

        fn with(table: &str) -> Result<Config, ConfigError> {
            parse(&format!("{LEAST}\n{table}"))
        }

        #[test]
        fn without_the_key_a_key_may_be_made_with_no_expiry() {
            assert!(
                parse(LEAST).expect("parses").keys_no_expiry,
                "the default allows it"
            );
        }

        #[test]
        fn the_key_is_read_as_written() {
            for (text, want) in [("true", true), ("false", false)] {
                let config = with(&format!("[keys]\nno_expiry = {text}\n")).expect("parses");
                assert_eq!(config.keys_no_expiry, want, "no_expiry = {text}");
            }
        }

        #[test]
        fn an_empty_table_leaves_the_default() {
            assert!(
                with("[keys]\n").expect("parses").keys_no_expiry,
                "a table with no key"
            );
        }

        #[test]
        fn a_value_that_is_not_a_boolean_is_refused() {
            for text in ["\"false\"", "0", "1", "[]", "90"] {
                let error = with(&format!("[keys]\nno_expiry = {text}\n")).expect_err(text);
                assert!(error.0.contains("no_expiry"), "{text}: {error}");
            }
        }

        #[test]
        fn without_the_key_the_warning_period_is_31_days() {
            assert_eq!(
                parse(LEAST).expect("parses").keys_expiry_warning_days,
                31,
                "keys.expiry_warning_days is 31 by default"
            );
            assert_eq!(
                with("[keys]\n").expect("parses").keys_expiry_warning_days,
                31,
                "a table with no key"
            );
        }

        #[test]
        fn the_warning_period_is_read_as_written_from_1_to_365() {
            for days in [1, 14, 31, 90, 365] {
                let config =
                    with(&format!("[keys]\nexpiry_warning_days = {days}\n")).expect("parses");
                assert_eq!(
                    config.keys_expiry_warning_days, days,
                    "expiry_warning_days = {days}"
                );
            }
        }

        #[test]
        fn a_warning_period_of_0_or_past_365_days_is_refused_by_name() {
            for days in ["0", "366", "100000", "-1", "9223372036854775807"] {
                let error =
                    with(&format!("[keys]\nexpiry_warning_days = {days}\n")).expect_err(days);
                assert!(
                    error.0.contains("keys.expiry_warning_days")
                        && error.0.contains("from 1 to 365"),
                    "{days}: {error}"
                );
            }
        }

        #[test]
        fn a_warning_period_that_is_not_an_integer_is_refused() {
            for text in ["\"31\"", "31.5", "true", "[]"] {
                let error =
                    with(&format!("[keys]\nexpiry_warning_days = {text}\n")).expect_err(text);
                assert!(error.0.contains("expiry_warning_days"), "{text}: {error}");
            }
        }

        #[test]
        fn another_key_in_the_table_is_refused() {
            let error = with("[keys]\ndefault_days = 30\n").expect_err("an unknown key");
            assert!(error.0.contains("default_days"), "{error}");
        }

        #[test]
        fn the_key_outside_its_table_is_refused() {
            let error = parse(&format!("no_expiry = false\n{LEAST}")).expect_err("the wrong place");
            assert!(error.0.contains("no_expiry"), "{error}");
        }
    }

    mod public_origins {
        use super::*;
        use crate::session::Origin;

        const OPERATOR: &str = "[operator]\nlisten = \"127.0.0.1:8444\"\n";

        /// The least configuration with `public_origin` set to `tenant`,
        /// and an `[operator]` table that ends with the lines `operator`.
        fn with(tenant: Option<&str>, operator: &str) -> Result<Config, ConfigError> {
            let first = tenant.map_or_else(String::new, |o| format!("public_origin = {o}\n"));
            parse(&format!("{first}{LEAST}\n{OPERATOR}{operator}"))
        }

        fn origin(text: &str) -> Option<Origin> {
            Some(Origin::parse(text).expect("an origin"))
        }

        fn operators(config: &Config) -> Option<Origin> {
            config
                .operator
                .as_ref()
                .expect("an operator listener")
                .public_origin
                .clone()
        }

        // What must work.

        #[test]
        fn without_the_keys_no_listener_has_a_public_origin() {
            let config = with(None, "").expect("parses");
            assert_eq!(config.public_origin, None, "sessions are off on `listen`");
            assert_eq!(operators(&config), None, "and on `operator.listen`");
            assert_eq!(
                parse(LEAST).expect("parses").public_origin,
                None,
                "the least"
            );
        }

        #[test]
        fn public_origin_is_the_tenant_listener_s() {
            let config = with(Some("\"https://vcon.example.com\""), "").expect("parses");
            assert_eq!(
                config.public_origin,
                origin("https://vcon.example.com"),
                "the tenant listener's"
            );
            assert_eq!(operators(&config), None, "the operator listener has none");
        }

        #[test]
        fn operator_public_origin_is_the_operator_listener_s() {
            let config = with(
                Some("\"https://vcon.example.com\""),
                "public_origin = \"https://ops.example.com:8444\"\n",
            )
            .expect("parses");
            assert_eq!(
                config.public_origin,
                origin("https://vcon.example.com"),
                "the tenant listener's"
            );
            assert_eq!(
                operators(&config),
                origin("https://ops.example.com:8444"),
                "the operator listener's"
            );
        }

        #[test]
        fn a_server_with_one_listener_takes_public_origin_alone() {
            let text = format!("public_origin = \"https://vcon.example.com:8443\"\n{LEAST}");
            let config = parse(&text).expect("parses");
            assert_eq!(
                config.public_origin,
                origin("https://vcon.example.com:8443"),
                "the one listener's"
            );
            assert_eq!(config.operator, None, "no operator listener");
        }

        // What must be refused.

        #[test]
        fn a_public_origin_that_is_not_https_and_a_host_is_refused_by_its_key() {
            for bad in [
                "http://vcon.example.com",
                "https://vcon.example.com/",
                "https://vcon.example.com/console",
                "vcon.example.com",
                "https://Vcon.example.com",
                "",
            ] {
                let error = with(Some(&format!("{bad:?}")), "").expect_err(bad);
                assert!(
                    error.0.starts_with("public_origin: ") && error.0.contains(bad),
                    "{error}"
                );
            }
        }

        #[test]
        fn an_operator_public_origin_that_is_not_an_origin_is_refused_by_its_key() {
            let error = with(None, "public_origin = \"https://ops.example.com/admin\"\n")
                .expect_err("a path");
            assert!(
                error.0.starts_with("operator.public_origin: "),
                "the key is named: {error}"
            );
        }

        #[test]
        fn two_public_origins_on_one_host_are_refused_whatever_their_ports() {
            for (tenant, operator) in [
                ("https://vcon.example.com", "https://vcon.example.com"),
                ("https://vcon.example.com", "https://vcon.example.com:8444"),
                (
                    "https://vcon.example.com:8443",
                    "https://vcon.example.com:8444",
                ),
                ("https://[2001:db8::7]:8443", "https://[2001:db8::7]:8444"),
            ] {
                let error = with(
                    Some(&format!("{tenant:?}")),
                    &format!("public_origin = {operator:?}\n"),
                )
                .expect_err("one host");
                assert!(
                    error.0.starts_with("operator.public_origin: ") && error.0.contains("host"),
                    "{tenant} and {operator}: {error}"
                );
            }
        }

        #[test]
        fn a_public_origin_that_is_not_a_string_is_refused() {
            assert!(with(Some("8443"), "").is_err(), "a number");
            assert!(
                with(Some("[\"https://a.example.com\"]"), "").is_err(),
                "a list"
            );
            assert!(with(None, "public_origin = true\n").is_err(), "a flag");
        }

        // Limits and odd inputs.

        #[test]
        fn the_operator_listener_may_have_a_public_origin_when_the_tenant_s_has_none() {
            let config =
                with(None, "public_origin = \"https://ops.example.com\"\n").expect("parses");
            assert_eq!(config.public_origin, None, "sessions off for tenants");
            assert_eq!(
                operators(&config),
                origin("https://ops.example.com"),
                "the operator listener's"
            );
        }

        #[test]
        fn two_public_origins_on_two_hosts_may_share_a_port() {
            let config = with(
                Some("\"https://vcon.example.com:8443\""),
                "public_origin = \"https://ops.example.com:8443\"\n",
            )
            .expect("two hosts");
            assert_eq!(
                operators(&config),
                origin("https://ops.example.com:8443"),
                "the operator listener's"
            );
        }

        #[test]
        fn a_public_origin_may_be_an_address_or_localhost() {
            for text in [
                "https://localhost:8443",
                "https://192.0.2.7:8443",
                "https://[2001:db8::7]:8443",
            ] {
                let config = with(Some(&format!("{text:?}")), "").expect(text);
                assert_eq!(config.public_origin, origin(text), "{text}");
            }
        }

        #[test]
        fn a_host_that_is_another_s_prefix_is_another_host() {
            let config = with(
                Some("\"https://vcon.example.com\""),
                "public_origin = \"https://vcon.example.com.example.net\"\n",
            )
            .expect("two hosts");
            assert_eq!(
                operators(&config),
                origin("https://vcon.example.com.example.net"),
                "the operator listener's"
            );
        }
    }

    mod connection_limits {
        use super::*;

        fn with(timeouts: &str) -> Result<Config, ConfigError> {
            parse(&format!("{LEAST}\n[limits.timeouts]\n{timeouts}"))
        }

        #[test]
        fn the_defaults_are_ten_seconds_thirty_thirty_and_two_minutes_idle() {
            let config = parse(LEAST).expect("parses");
            assert_eq!(
                config.connection,
                ConnectionLimits {
                    handshake: Duration::from_secs(10),
                    first_head: Duration::from_secs(30),
                    head: Duration::from_secs(30),
                    idle: Duration::from_secs(120),
                    goodbye: Duration::from_secs(5),
                    accept_pause: Duration::from_secs(1),
                    max: 512,
                    drain_bytes: 16 << 20,
                    drain_time: Duration::from_secs(5),
                },
                "with no [limits.timeouts] table"
            );
            assert_eq!(
                config.connection,
                ConnectionLimits::default(),
                "the defaults serve applies without a configuration"
            );
        }

        #[test]
        fn each_key_sets_its_own_limit_and_no_other() {
            let default = ConnectionLimits::default();
            for (line, expected) in [
                (
                    "handshake = 3",
                    ConnectionLimits {
                        handshake: Duration::from_secs(3),
                        ..default
                    },
                ),
                (
                    "first_head = 7",
                    ConnectionLimits {
                        first_head: Duration::from_secs(7),
                        ..default
                    },
                ),
                (
                    "head = 75",
                    ConnectionLimits {
                        head: Duration::from_secs(75),
                        ..default
                    },
                ),
                (
                    "idle = 300",
                    ConnectionLimits {
                        idle: Duration::from_secs(300),
                        ..default
                    },
                ),
            ] {
                let config = with(line).expect(line);
                assert_eq!(config.connection, expected, "{line}");
                assert_eq!(
                    config.read_timeout, READ_TIMEOUT,
                    "{line}: the body limit is its own key"
                );
            }
        }

        #[test]
        fn the_four_keys_together_are_all_read() {
            let config = with("handshake = 2\nfirst_head = 4\nhead = 6\nread = 8\nidle = 10")
                .expect("parses");
            assert_eq!(
                (
                    config.connection.handshake,
                    config.connection.first_head,
                    config.connection.head,
                    config.read_timeout,
                    config.connection.idle,
                ),
                (
                    Duration::from_secs(2),
                    Duration::from_secs(4),
                    Duration::from_secs(6),
                    Duration::from_secs(8),
                    Duration::from_secs(10),
                ),
                "each key in its own member"
            );
        }

        #[test]
        fn an_idle_connection_is_kept_two_minutes_unless_told() {
            assert_eq!(
                parse(LEAST).expect("parses").connection.idle,
                Duration::from_secs(120),
                "with no [limits.timeouts] table"
            );
            assert_eq!(
                with("head = 5").expect("parses").connection.idle,
                Duration::from_secs(120),
                "with a table that does not say"
            );
        }

        #[test]
        fn the_idle_limit_may_be_shorter_than_the_head_limit_and_longer() {
            // Neither bounds the other: one is a wait between requests,
            // the other the time a request head takes once begun.
            for (idle, head) in [(1, 3600), (3600, 1), (30, 30)] {
                let config = with(&format!("idle = {idle}\nhead = {head}")).expect("parses");
                assert_eq!(
                    (config.connection.idle, config.connection.head),
                    (Duration::from_secs(idle), Duration::from_secs(head)),
                    "idle {idle}, head {head}"
                );
            }
        }

        #[test]
        fn the_wait_after_a_connection_is_told_to_close_has_no_key() {
            let error = with("goodbye = 2").expect_err("no such key");
            assert!(error.0.contains("`goodbye`"), "{error}");
            assert_eq!(
                with("idle = 9").expect("parses").connection.goodbye,
                Duration::from_secs(5),
                "five seconds whatever the keys say"
            );
        }

        #[test]
        fn one_second_and_one_hour_are_the_bounds_and_both_are_taken() {
            for key in ["handshake", "first_head", "head", "idle"] {
                for seconds in [1, CONNECTION_LIMIT_MAX] {
                    assert!(
                        with(&format!("{key} = {seconds}")).is_ok(),
                        "{key} = {seconds}"
                    );
                }
            }
        }

        #[test]
        fn zero_is_refused_by_name() {
            for key in ["handshake", "first_head", "head", "idle"] {
                let error = with(&format!("{key} = 0")).expect_err(key);
                assert_eq!(
                    error.0,
                    format!("limits.timeouts.{key} must be more than 0"),
                    "{key}"
                );
            }
        }

        #[test]
        fn more_than_an_hour_is_refused_by_name_with_the_bound() {
            for key in ["handshake", "first_head", "head", "idle"] {
                for seconds in [3601_u64, 86_400, u64::from(u32::MAX)] {
                    let error = with(&format!("{key} = {seconds}")).expect_err(key);
                    assert_eq!(
                        error.0,
                        format!(
                            "limits.timeouts.{key} must be at most 3600 seconds, and is {seconds}"
                        ),
                        "{key} = {seconds}"
                    );
                }
            }
        }

        #[test]
        fn a_value_that_is_not_whole_seconds_is_refused() {
            for key in ["handshake", "first_head", "head", "idle"] {
                for value in ["-1", "1.5", "\"10\"", "true", "[10]"] {
                    let error = with(&format!("{key} = {value}")).expect_err(key);
                    assert!(error.0.contains(key), "{key} = {value}: {error}");
                }
            }
        }

        #[test]
        fn the_wait_after_a_failed_accept_has_no_key() {
            let error = with("accept_pause = 2").expect_err("no such key");
            assert!(error.0.contains("`accept_pause`"), "{error}");
        }

        /// The least configuration with `line` in a `[limits]` table.
        fn with_limit(line: &str) -> Result<Config, ConfigError> {
            parse(&format!("{LEAST}\n[limits]\n{line}\n"))
        }

        #[test]
        fn a_listener_takes_120_reports_a_minute_and_20_from_one_address_unless_told() {
            let reports = parse(LEAST).expect("parses").reports;
            assert_eq!(
                (reports.per_minute, reports.per_address),
                (120, 20),
                "the defaults"
            );
            assert_eq!(reports, crate::api::ReportLimits::DEFAULT, "the gate's own");
        }

        #[test]
        fn both_report_limits_are_read() {
            let reports = with_limit("csp_reports = 300\ncsp_reports_per_address = 30")
                .expect("parses")
                .reports;
            assert_eq!(
                (reports.per_minute, reports.per_address),
                (300, 30),
                "as written"
            );
        }

        #[test]
        fn the_minutes_number_alone_is_read_and_one_addresss_stays() {
            let reports = with_limit("csp_reports = 500").expect("parses").reports;
            assert_eq!(
                (reports.per_minute, reports.per_address),
                (500, 20),
                "one key"
            );
        }

        #[test]
        fn one_addresss_number_alone_is_read_and_the_minutes_stays() {
            let reports = with_limit("csp_reports_per_address = 7")
                .expect("parses")
                .reports;
            assert_eq!(
                (reports.per_minute, reports.per_address),
                (120, 7),
                "one key"
            );
        }

        #[test]
        fn a_minutes_number_under_20_lowers_one_addresss_default_with_it() {
            let reports = with_limit("csp_reports = 5").expect("parses").reports;
            assert_eq!(
                (reports.per_minute, reports.per_address),
                (5, 5),
                "never more than all"
            );
        }

        #[test]
        fn the_bounds_of_the_report_limits_are_taken() {
            let least = with_limit("csp_reports = 1\ncsp_reports_per_address = 1")
                .expect("the least")
                .reports;
            assert_eq!((least.per_minute, least.per_address), (1, 1), "the least");
            let most = with_limit("csp_reports = 6000\ncsp_reports_per_address = 6000")
                .expect("the most")
                .reports;
            assert_eq!(
                (most.per_minute, most.per_address),
                (6000, 6000),
                "the most"
            );
        }

        #[test]
        fn the_report_limits_change_no_other_limit() {
            let config = with_limit("csp_reports = 300").expect("parses");
            let base = parse(LEAST).expect("parses");
            assert_eq!(config.connection, base.connection, "the connection limits");
            assert_eq!(config.body_limit, base.body_limit, "the body limit");
        }

        #[test]
        fn no_reports_at_all_is_refused_by_name() {
            for key in ["csp_reports", "csp_reports_per_address"] {
                let error = with_limit(&format!("{key} = 0")).expect_err("zero");
                assert_eq!(
                    error.0,
                    format!("limits.{key} must be more than 0"),
                    "{key}"
                );
            }
        }

        #[test]
        fn more_reports_than_6000_is_refused_by_name_with_the_bound() {
            for key in ["csp_reports", "csp_reports_per_address"] {
                for value in [6001_u64, 1_000_000, u64::from(u32::MAX) + 1] {
                    let error = with_limit(&format!("{key} = {value}")).expect_err("too many");
                    assert_eq!(
                        error.0,
                        format!("limits.{key} must be at most 6000, and is {value}"),
                        "{key} = {value}"
                    );
                }
            }
        }

        #[test]
        fn more_from_one_address_than_from_all_is_refused_with_both_numbers() {
            let error =
                with_limit("csp_reports = 10\ncsp_reports_per_address = 11").expect_err("more");
            assert_eq!(
                error.0,
                "limits.csp_reports_per_address (11) must be at most limits.csp_reports (10)",
                "the two numbers"
            );
            let error =
                with_limit("csp_reports_per_address = 121").expect_err("more than the default");
            assert!(
                error
                    .0
                    .contains("(121) must be at most limits.csp_reports (120)"),
                "{error}"
            );
        }

        #[test]
        fn a_report_limit_that_is_not_a_whole_number_is_refused() {
            for key in ["csp_reports", "csp_reports_per_address"] {
                for value in ["-1", "1.5", "\"ten\"", "true"] {
                    let error = with_limit(&format!("{key} = {value}")).expect_err(value);
                    assert!(error.0.contains(key), "{key} = {value}: {error}");
                }
            }
        }

        #[test]
        fn a_report_limit_written_outside_the_limits_table_is_refused() {
            let error = parse(&format!("{LEAST}\ncsp_reports = 5\n")).expect_err("the wrong table");
            assert!(error.0.contains("csp_reports"), "{error}");
        }

        #[test]
        fn the_room_for_bodies_grows_with_the_largest_body() {
            assert_eq!(
                with_limit("body = 104857600").expect("parses").body_memory,
                4 * 2 * 104_857_600,
                "four of the largest, each with its sealed copy"
            );
            assert_eq!(
                with_limit("body = 1024").expect("parses").body_memory,
                BODY_MEMORY,
                "and no less than the default"
            );
            assert_eq!(
                with_limit("body = 1024\nbody_memory = 2048")
                    .expect("parses")
                    .body_memory,
                2048,
                "one body and its sealed copy is the least"
            );
            with_limit("body = 1024\nbody_memory = 2047").expect_err("less than one");
        }

        #[test]
        fn a_listener_holds_512_connections_at_once_unless_told() {
            assert_eq!(
                parse(LEAST).expect("parses").connection.max,
                512,
                "with no [limits] table"
            );
            assert_eq!(
                with_limit("body = 1024").expect("parses").connection.max,
                512,
                "with a [limits] table that does not say"
            );
        }

        #[test]
        fn the_most_connections_at_once_is_read_and_changes_no_other_limit() {
            let config = with_limit("connections = 2000").expect("parses");
            assert_eq!(
                config.connection,
                ConnectionLimits {
                    max: 2000,
                    ..ConnectionLimits::default()
                },
                "only the most at once differs"
            );
        }

        #[test]
        fn one_connection_and_65536_are_the_bounds_and_both_are_taken() {
            for connections in [1_usize, 65_536] {
                assert_eq!(
                    with_limit(&format!("connections = {connections}"))
                        .expect("parses")
                        .connection
                        .max,
                    connections,
                    "{connections}"
                );
            }
        }

        #[test]
        fn no_connections_at_all_is_refused_by_name() {
            let error = with_limit("connections = 0").expect_err("zero");
            assert_eq!(
                error.0, "limits.connections must be more than 0",
                "a listener that takes no connection serves nothing"
            );
        }

        #[test]
        fn more_connections_than_65536_is_refused_by_name_with_the_bound() {
            for connections in [65_537_u64, 1_000_000, u64::from(u32::MAX)] {
                let error =
                    with_limit(&format!("connections = {connections}")).expect_err("too many");
                assert_eq!(
                    error.0,
                    format!("limits.connections must be at most 65536, and is {connections}"),
                    "{connections}"
                );
            }
        }

        #[test]
        fn a_number_of_connections_that_is_not_a_whole_number_is_refused() {
            for value in ["-1", "1.5", "\"512\"", "true", "[512]"] {
                let error = with_limit(&format!("connections = {value}")).expect_err(value);
                assert!(error.0.contains("connections"), "{value}: {error}");
            }
        }

        /// `serve`'s thread keys, in the order the page lists them.
        const THREAD_KEYS: [&str; 2] = ["workers", "blocking_threads"];

        fn threads_of(line: &str) -> crate::runtime::Threads {
            with_limit(line).expect("parses").threads
        }

        #[test]
        fn serve_runs_the_default_threads_unless_told() {
            let default = crate::runtime::serve_default();
            assert_eq!(
                parse(LEAST).expect("parses").threads,
                default,
                "no [limits]"
            );
            assert_eq!(
                threads_of("body = 1024"),
                default,
                "a [limits] that does not say"
            );
            assert_eq!(default.blocking.get(), 128, "the measured blocking bound");
        }

        #[test]
        fn the_workers_are_read_and_change_no_other_limit() {
            let threads = threads_of("workers = 3");
            assert_eq!(threads.workers.get(), 3, "the workers written");
            assert_eq!(
                threads.blocking,
                crate::runtime::BLOCKING_DEFAULT,
                "the blocking bound stays at its default"
            );
        }

        #[test]
        fn the_blocking_threads_are_read_and_change_no_other_limit() {
            let threads = threads_of("blocking_threads = 32");
            assert_eq!(threads.blocking.get(), 32, "the bound written");
            assert_eq!(
                threads.workers,
                crate::runtime::serve_default().workers,
                "the workers stay at their default"
            );
        }

        #[test]
        fn no_thread_at_all_is_refused_by_name() {
            for key in THREAD_KEYS {
                let error = with_limit(&format!("{key} = 0")).expect_err("zero");
                assert_eq!(
                    error.0,
                    format!("limits.{key} must be more than 0"),
                    "a runtime with no {key} serves nothing"
                );
            }
        }

        #[test]
        fn more_threads_than_1024_are_refused_by_name_with_the_bound() {
            for key in THREAD_KEYS {
                for value in [1025_u64, 1_000_000, u64::MAX] {
                    let error = with_limit(&format!("{key} = {value}")).expect_err("too many");
                    assert_eq!(
                        error.0,
                        format!("limits.{key} must be at most 1024, and is {value}"),
                        "{key} = {value}"
                    );
                }
            }
        }

        #[test]
        fn a_thread_count_that_is_not_a_whole_number_is_refused() {
            for key in THREAD_KEYS {
                for value in ["-1", "1.5", "\"8\"", "true", "[8]"] {
                    let error = with_limit(&format!("{key} = {value}")).expect_err(value);
                    assert!(error.0.contains(key), "{key} = {value}: {error}");
                }
            }
        }

        #[test]
        fn one_thread_and_1024_are_the_bounds_and_both_are_taken() {
            for value in [1_usize, 1024] {
                let threads = threads_of(&format!("workers = {value}\nblocking_threads = {value}"));
                assert_eq!(
                    (threads.workers.get(), threads.blocking.get()),
                    (value, value),
                    "{value}"
                );
            }
        }

        #[test]
        fn a_thread_key_written_outside_the_limits_table_is_refused() {
            for key in THREAD_KEYS {
                let error = parse(&format!("{LEAST}\n{key} = 4\n")).expect_err("the wrong table");
                assert!(error.0.contains(key), "{key}: {error}");
            }
        }

        #[test]
        fn more_workers_than_this_host_has_cpus_are_taken_as_written() {
            let cpus = std::thread::available_parallelism().expect("this host's CPUs");
            let more = cpus.get() + 1;
            assert_eq!(
                threads_of(&format!("workers = {more}")).workers.get(),
                more,
                "the operator's number, not the host's"
            );
        }
    }

    #[test]
    fn retention_and_supported_extensions_have_defaults() {
        let text = FULL
            .replace("retention_default = \"18m\"\n", "")
            .replace("supported_critical = [\"known\", \"other\"]\n", "");
        let config = parse(&text).expect("parses");
        assert_eq!(
            config.retention_default,
            Retention::Years(7),
            "with no retention_default, vCons are kept seven years"
        );
        assert_eq!(
            config.supported_critical,
            BTreeSet::new(),
            "with no supported_critical, no extension is supported"
        );
    }

    /// The configuration with only the keys that have no default.
    const LEAST: &str = r#"
listen = "127.0.0.1:8443"
data_dir = "/var/lib/vcon-server"
master_key = "/etc/vcon-server/master.key"

[tls]
cert = "/etc/vcon-server/cert.pem"
key = "/etc/vcon-server/key.pem"
"#;

    #[test]
    fn periods_and_limits_have_defaults() {
        let config = parse(LEAST).expect("parses");
        assert_eq!(
            config.purge_interval,
            Duration::from_secs(3600),
            "the purge sweep runs hourly by default"
        );
        assert_eq!(
            config.rotation_warn,
            Duration::from_secs(30 * 86_400),
            "an overdue rotation is warned of after 30 days by default"
        );
        assert_eq!(
            config.body_limit,
            16 << 20,
            "a body may be 16 MiB by default"
        );
        assert_eq!(
            config.body_memory,
            256 << 20,
            "the bodies held at once may be 256 MiB by default"
        );
        assert_eq!(
            config.inflated_limit,
            64 << 20,
            "a body may inflate to 64 MiB by default"
        );
        assert_eq!(
            config.read_timeout,
            Duration::from_secs(60),
            "a request has 60 seconds to arrive by default"
        );
        assert_eq!(
            config.mcp,
            crate::mcp::Limits::DEFAULT,
            "with no [mcp] table, the MCP endpoint takes its default limits"
        );
    }

    /// A name that is no tool that writes stops the start: a tool a typing
    /// error leaves off, or one that needs no entry.
    #[test]
    fn a_write_tool_that_is_none_is_refused_by_name() {
        for name in ["vcon_stroe", "vcon_get", "", "VCON_STORE"] {
            let text = format!("{LEAST}\n[mcp]\nwrite_tools = [\"vcon_store\", \"{name}\"]\n");
            let ConfigError(refused) = parse(&text).expect_err(name);
            assert!(
                refused.starts_with(&format!(
                    "mcp.write_tools: \"{name}\" is not a tool that writes: one of "
                )) && refused.contains("vcon_store"),
                "{name}: {refused}"
            );
        }
    }

    /// A key left out of a table that is present takes its default; the
    /// others keep their written values.
    #[test]
    fn each_limit_defaults_alone() {
        let base = parse(FULL).expect("parses");
        for (line, default) in [
            (
                "body = 10485760\n",
                Config {
                    body_limit: 16 << 20,
                    // The drain follows the largest body the server takes.
                    connection: ConnectionLimits {
                        drain_bytes: 16 << 20,
                        ..base.connection
                    },
                    ..base.clone()
                },
            ),
            (
                "body_memory = 134217728\n",
                Config {
                    body_memory: 256 << 20,
                    ..base.clone()
                },
            ),
            (
                "inflated = 104857600\n",
                Config {
                    inflated_limit: 64 << 20,
                    ..base.clone()
                },
            ),
            (
                "read = 30\n",
                Config {
                    read_timeout: Duration::from_secs(60),
                    ..base.clone()
                },
            ),
            (
                "purge_interval = 1800\n",
                Config {
                    purge_interval: Duration::from_secs(3600),
                    ..base.clone()
                },
            ),
            (
                "rotation_warn = 604800\n",
                Config {
                    rotation_warn: Duration::from_secs(30 * 86_400),
                    ..base.clone()
                },
            ),
            (
                "[limits.timeouts]\nread = 30\nhandshake = 5\nfirst_head = 15\nhead = 20\nidle = 90\n",
                Config {
                    read_timeout: Duration::from_secs(60),
                    connection: ConnectionLimits {
                        max: base.connection.max,
                        // limits.body, which this line does not set.
                        drain_bytes: base.connection.drain_bytes,
                        ..ConnectionLimits::default()
                    },
                    ..base.clone()
                },
            ),
            (
                "connections = 64\n",
                Config {
                    connection: ConnectionLimits {
                        max: 512,
                        ..base.connection
                    },
                    ..base.clone()
                },
            ),
            (
                "workers = 6\n",
                Config {
                    threads: crate::runtime::Threads {
                        workers: crate::runtime::serve_default().workers,
                        ..base.threads
                    },
                    ..base.clone()
                },
            ),
            (
                "blocking_threads = 40\n",
                Config {
                    threads: crate::runtime::Threads {
                        blocking: crate::runtime::BLOCKING_DEFAULT,
                        ..base.threads
                    },
                    ..base.clone()
                },
            ),
            (
                "handshake = 5\n",
                Config {
                    connection: ConnectionLimits {
                        handshake: Duration::from_secs(10),
                        ..base.connection
                    },
                    ..base.clone()
                },
            ),
            (
                "first_head = 15\n",
                Config {
                    connection: ConnectionLimits {
                        first_head: Duration::from_secs(30),
                        ..base.connection
                    },
                    ..base.clone()
                },
            ),
            (
                "head = 20\n",
                Config {
                    connection: ConnectionLimits {
                        head: Duration::from_secs(30),
                        ..base.connection
                    },
                    ..base.clone()
                },
            ),
            (
                "idle = 90\n",
                Config {
                    connection: ConnectionLimits {
                        idle: Duration::from_secs(120),
                        ..base.connection
                    },
                    ..base.clone()
                },
            ),
            (
                "calls_per_second = 20\n",
                Config {
                    mcp: crate::mcp::Limits {
                        calls_per_second: 100,
                        ..base.mcp
                    },
                    ..base.clone()
                },
            ),
            (
                "concurrent = 8\n",
                Config {
                    mcp: crate::mcp::Limits {
                        concurrent: 100,
                        ..base.mcp
                    },
                    ..base.clone()
                },
            ),
            (
                "response_bytes = 262144\n",
                Config {
                    mcp: crate::mcp::Limits {
                        response_bytes: 1 << 20,
                        ..base.mcp
                    },
                    ..base.clone()
                },
            ),
        ] {
            assert!(FULL.contains(line), "{line}");
            assert_eq!(parse(&FULL.replace(line, "")), Ok(default), "{line}");
        }
    }

    /// The defaults differ from the full file's values, so each test above
    /// tells a default from a written value.
    #[test]
    fn the_full_file_sets_no_value_equal_to_its_default() {
        let (full, least) = (parse(FULL).expect("full"), parse(LEAST).expect("least"));
        assert_ne!(
            full.purge_interval, least.purge_interval,
            "FULL writes purge_interval as a value other than its default"
        );
        assert_ne!(
            full.rotation_warn, least.rotation_warn,
            "FULL writes rotation_warn as a value other than its default"
        );
        assert_ne!(
            full.body_limit, least.body_limit,
            "FULL writes limits.body as a value other than its default"
        );
        assert_ne!(
            full.body_memory, least.body_memory,
            "FULL writes limits.body_memory as a value other than its default"
        );
        assert_ne!(
            full.inflated_limit, least.inflated_limit,
            "FULL writes limits.inflated as a value other than its default"
        );
        assert_ne!(
            full.read_timeout, least.read_timeout,
            "FULL writes limits.timeouts.read as a value other than its default"
        );
        assert_ne!(
            full.mcp.calls_per_second, least.mcp.calls_per_second,
            "FULL writes mcp.calls_per_second as a value other than its default"
        );
        assert_ne!(
            full.mcp.concurrent, least.mcp.concurrent,
            "FULL writes mcp.concurrent as a value other than its default"
        );
        assert_ne!(
            full.mcp.response_bytes, least.mcp.response_bytes,
            "FULL writes mcp.response_bytes as a value other than its default"
        );
        assert_ne!(
            full.mcp.write_tools, least.mcp.write_tools,
            "FULL writes mcp.write_tools as a value other than its default"
        );
        assert_ne!(
            full.rates, least.rates,
            "FULL writes limits.rate as values other than their defaults"
        );
        assert_ne!(
            full.quota, least.quota,
            "FULL writes limits.quota as values other than their defaults"
        );
        assert_ne!(
            full.storage, least.storage,
            "FULL writes storage.objects as a value other than its default"
        );
        let parquet = full.storage.parquet.expect("FULL has storage.parquet");
        let least_parquet = parquet_least();
        for (key, differs) in [
            (
                "storage.parquet.pack_interval",
                parquet.pack_interval != least_parquet.pack_interval,
            ),
            (
                "storage.parquet.pack_limit",
                parquet.pack_limit != least_parquet.pack_limit,
            ),
            (
                "storage.parquet.reader_grace",
                parquet.reader_grace != least_parquet.reader_grace,
            ),
        ] {
            assert!(
                differs,
                "FULL writes {key} as a value other than its default"
            );
        }
        let ObjectStore::S3(s3) = full.storage.objects else {
            panic!("FULL keeps its objects in S3")
        };
        let least_s3 = s3_least();
        for (key, differs) in [
            ("storage.s3.endpoint", s3.endpoint != least_s3.endpoint),
            ("storage.s3.prefix", s3.prefix != least_s3.prefix),
            (
                "storage.s3.path_style",
                s3.path_style != least_s3.path_style,
            ),
            (
                "storage.s3.access_key_id",
                s3.access_key_id != least_s3.access_key_id,
            ),
            (
                "storage.s3.secret_access_key_file",
                s3.secret_access_key_file != least_s3.secret_access_key_file,
            ),
            (
                "storage.s3.allow_http",
                s3.allow_http != least_s3.allow_http,
            ),
            ("storage.s3.ca_file", s3.ca_file != least_s3.ca_file),
            (
                "storage.s3.allow_versioning",
                s3.allow_versioning != least_s3.allow_versioning,
            ),
            ("storage.s3.timeout", s3.timeout != least_s3.timeout),
        ] {
            assert!(
                differs,
                "FULL writes {key} as a value other than its default"
            );
        }
        let export = full.export.s3.expect("FULL has export.s3");
        let least_export = parse(&format!("{LEAST}\n[export.s3]\nregion = \"us-east-1\"\n"))
            .expect("least export")
            .export
            .s3
            .expect("export.s3");
        for (key, differs) in [
            (
                "export.s3.endpoint",
                export.endpoint != least_export.endpoint,
            ),
            ("export.s3.region", export.region != least_export.region),
            (
                "export.s3.path_style",
                export.path_style != least_export.path_style,
            ),
            (
                "export.s3.access_key_id",
                export.access_key_id != least_export.access_key_id,
            ),
            (
                "export.s3.secret_access_key_file",
                export.secret_access_key_file != least_export.secret_access_key_file,
            ),
            (
                "export.s3.allow_http",
                export.allow_http != least_export.allow_http,
            ),
            ("export.s3.ca_file", export.ca_file != least_export.ca_file),
            ("export.s3.timeout", export.timeout != least_export.timeout),
        ] {
            assert!(
                differs,
                "FULL writes {key} as a value other than its default"
            );
        }
        assert_ne!(
            full.catalog, least.catalog,
            "FULL writes catalog.backend as a value other than its default"
        );
        let CatalogStore::Postgres(pg) = full.catalog else {
            panic!("FULL keeps its catalogs in PostgreSQL")
        };
        let least_pg = catalog::postgres_least();
        for (key, differs) in [
            ("catalog.postgres.port", pg.port != least_pg.port),
            ("catalog.postgres.ca_file", pg.ca_file != least_pg.ca_file),
            (
                "catalog.postgres.password_file",
                pg.password_file != least_pg.password_file,
            ),
            (
                "catalog.postgres.client_cert_file",
                pg.client_cert_file != least_pg.client_cert_file,
            ),
            (
                "catalog.postgres.client_key_file",
                pg.client_key_file != least_pg.client_key_file,
            ),
            ("catalog.postgres.pool", pg.pool != least_pg.pool),
            (
                "catalog.postgres.connect_timeout",
                pg.connect_timeout != least_pg.connect_timeout,
            ),
            (
                "catalog.postgres.statement_timeout",
                pg.statement_timeout != least_pg.statement_timeout,
            ),
            (
                "catalog.postgres.lock_timeout",
                pg.lock_timeout != least_pg.lock_timeout,
            ),
            (
                "audit.checkpoint_interval",
                full.audit.checkpoint_interval != least.audit.checkpoint_interval,
            ),
            (
                "audit.close_after",
                full.audit.close_after != least.audit.close_after,
            ),
            (
                "audit.signature_algorithm",
                full.audit.signature_algorithm != least.audit.signature_algorithm,
            ),
            ("audit.anchor.file", full.audit.anchor != least.audit.anchor),
            (
                "backup.recipients",
                full.backup.recipients != least.backup.recipients,
            ),
            (
                "backup.single_recipient",
                full.backup.single_recipient != least.backup.single_recipient,
            ),
            (
                "backup.signing_key",
                full.backup.signing_key != least.backup.signing_key,
            ),
            (
                "backup.require_sealed",
                full.backup.require_sealed != least.backup.require_sealed,
            ),
            (
                "signatures.trusted_keys",
                full.signatures.trusted_keys != least.signatures.trusted_keys,
            ),
            (
                "signatures.algorithms",
                full.signatures.algorithms != least.signatures.algorithms,
            ),
            (
                "signatures.require",
                full.signatures.require != least.signatures.require,
            ),
            (
                "signatures.refuse_unsigned",
                full.signatures.refuse_unsigned != least.signatures.refuse_unsigned,
            ),
            (
                "url_fetch.hosts",
                full.url_fetch.hosts != least.url_fetch.hosts,
            ),
            (
                "url_fetch.max_bytes",
                full.url_fetch.max_bytes != least.url_fetch.max_bytes,
            ),
            (
                "url_fetch.timeout_seconds",
                full.url_fetch.timeout != least.url_fetch.timeout,
            ),
            (
                "url_fetch.max_files",
                full.url_fetch.max_files != least.url_fetch.max_files,
            ),
            (
                "decryption.key_dir",
                full.decryption_key_dir != least.decryption_key_dir,
            ),
        ] {
            assert!(
                differs,
                "FULL writes {key} as a value other than its default"
            );
        }
    }

    /// The S3 settings with only the keys that have no default.
    fn s3_least() -> S3Settings {
        let text = format!(
            "{LEAST}\n[storage]\nobjects = \"s3\"\n[storage.s3]\nregion = \"us-east-1\"\nbucket = \"vcon\"\n"
        );
        match parse(&text)
            .expect("the least S3 configuration reads")
            .storage
            .objects
        {
            ObjectStore::S3(s3) => s3,
            ObjectStore::Local => panic!("objects = \"s3\" keeps the objects in S3"),
        }
    }

    #[test]
    fn without_a_storage_table_everything_is_local() {
        assert_eq!(
            parse(LEAST).expect("parses").storage,
            Storage {
                objects: ObjectStore::Local,
                parquet: None,
            },
            "a file written before storage backends keeps its meaning"
        );
    }

    /// The Parquet settings of an empty `[storage.parquet]` table.
    fn parquet_least() -> ParquetSettings {
        let text = format!(
            "{LEAST}\n[storage]\nobjects = \"s3\"\n[storage.s3]\nregion = \"us-east-1\"\n\
             bucket = \"vcon\"\n[storage.parquet]\n"
        );
        parse(&text)
            .expect("the least Parquet configuration reads")
            .storage
            .parquet
            .expect("an empty [storage.parquet] turns Parquet storage on")
    }

    #[test]
    fn parquet_settings_have_defaults() {
        assert_eq!(
            parquet_least(),
            ParquetSettings {
                pack_interval: PACK_INTERVAL,
                pack_limit: PACK_LIMIT,
                reader_grace: READER_GRACE,
            },
            "an empty table takes every default"
        );
        assert_eq!(READER_GRACE, Duration::from_secs(900), "15 minutes");
        assert_eq!(PACK_INTERVAL, Duration::from_secs(300), "five minutes");
        assert_eq!(PACK_LIMIT, 16 << 20, "16 MiB");
    }

    #[test]
    fn s3_settings_have_defaults() {
        assert_eq!(
            s3_least(),
            S3Settings {
                endpoint: None,
                region: "us-east-1".to_owned(),
                bucket: "vcon".to_owned(),
                prefix: String::new(),
                path_style: false,
                access_key_id: None,
                secret_access_key_file: None,
                allow_http: false,
                ca_file: None,
                allow_versioning: false,
                timeout: Duration::from_secs(30),
                tls_profile: crate::tls::Profile::Hybrid,
            },
            "only region and bucket are required"
        );
    }

    /// `[export.s3]` takes `[storage.s3]`'s keys but the bucket, the
    /// prefix and `allow_versioning`, with the same defaults and rules,
    /// each refusal naming its own table.
    #[test]
    fn export_s3_settings_are_read_and_checked_as_storage_s3_is() {
        let export = |extra: &str| format!("{LEAST}\n[export.s3]\nregion = \"us-east-1\"\n{extra}");
        assert_eq!(
            parse(LEAST).expect("least").export,
            Export::default(),
            "no table"
        );
        assert_eq!(
            parse(&export("")).expect("least export").export.s3,
            Some(ExportS3 {
                endpoint: None,
                region: "us-east-1".to_owned(),
                path_style: false,
                access_key_id: None,
                secret_access_key_file: None,
                allow_http: false,
                ca_file: None,
                timeout: S3_TIMEOUT,
                tls_profile: crate::tls::Profile::Hybrid,
            }),
            "only region is required"
        );
        for (extra, key) in [
            (
                "endpoint = \"http://127.0.0.1:9000\"\n",
                "export.s3.allow_http",
            ),
            ("endpoint = \"objects.example.com\"\n", "export.s3.endpoint"),
            (
                "access_key_id = \"vcon\"\n",
                "export.s3.secret_access_key_file",
            ),
            (
                "secret_access_key_file = \"/s\"\n",
                "export.s3.access_key_id",
            ),
            ("timeout = 0\n", "export.s3.timeout"),
            (
                "endpoint = \"http://127.0.0.1:9000\"\nallow_http = true\nca_file = \"/c.pem\"\n",
                "export.s3.ca_file",
            ),
            ("bucket = \"vcon\"\n", "bucket"),
            ("prefix = \"a/\"\n", "prefix"),
            ("allow_versioning = true\n", "allow_versioning"),
        ] {
            let ConfigError(message) = parse(&export(extra)).expect_err(extra);
            assert!(message.contains(key), "{extra}: {message}");
        }
        assert!(
            parse(&format!("{LEAST}\n[export.s3]\n"))
                .expect_err("no region")
                .0
                .contains("region"),
            "region is required"
        );
    }

    /// The settings an `s3://` target uses: this service, with `--to`'s
    /// bucket and prefix; from `[storage.s3]`, its service and keys.
    #[test]
    fn an_export_service_names_its_bucket_and_prefix() {
        let full = parse(FULL).expect("full");
        let export = full.export.s3.expect("export.s3");
        let s = export.for_bucket("reports", "vcon/");
        assert_eq!(
            (s.bucket.as_str(), s.prefix.as_str()),
            ("reports", "vcon/"),
            "the target's bucket and prefix"
        );
        assert_eq!(s.endpoint, export.endpoint, "the export's endpoint");
        assert_eq!(s.region, export.region, "the export's region");
        assert_eq!(
            s.access_key_id, export.access_key_id,
            "the export's access key id"
        );
        assert_eq!(
            s.secret_access_key_file, export.secret_access_key_file,
            "the export's secret file"
        );
        assert_eq!(s.ca_file, export.ca_file, "the export's CA file");
        assert_eq!(
            (s.path_style, s.allow_http),
            (true, true),
            "FULL sets path_style and allow_http"
        );
        assert_eq!(s.timeout, Duration::from_secs(120), "the export's timeout");
        assert!(!s.allow_versioning, "never read for an export");
        let ObjectStore::S3(storage) = full.storage.objects else {
            panic!("FULL keeps its objects in S3")
        };
        let from = ExportS3::from(&storage).for_bucket(&storage.bucket, &storage.prefix);
        assert_eq!(
            from,
            S3Settings {
                allow_versioning: false,
                ..storage
            },
            "storage.s3's service and keys, whole"
        );
    }

    #[test]
    fn s3_settings_that_do_not_hold_together_are_named() {
        let s3 = |extra: &str| {
            format!(
                "{LEAST}\n[storage]\nobjects = \"s3\"\n[storage.s3]\nregion = \"us-east-1\"\nbucket = \"vcon\"\n{extra}"
            )
        };
        for (text, key) in [
            (
                format!("{LEAST}\n[storage]\nobjects = \"s3\"\n"),
                "storage.s3",
            ),
            (
                format!("{LEAST}\n[storage]\nobjects = \"s3\"\n[storage.s3]\nbucket = \"vcon\"\n"),
                "region",
            ),
            (
                format!(
                    "{LEAST}\n[storage]\nobjects = \"s3\"\n[storage.s3]\nregion = \"us-east-1\"\n"
                ),
                "bucket",
            ),
            (
                s3("endpoint = \"http://127.0.0.1:9000\"\n"),
                "storage.s3.allow_http",
            ),
            (
                s3("endpoint = \"objects.example.com\"\n"),
                "storage.s3.endpoint",
            ),
            (
                s3("access_key_id = \"vcon-server\"\n"),
                "storage.s3.secret_access_key_file",
            ),
            (
                s3("secret_access_key_file = \"/etc/vcon-server/s3.secret\"\n"),
                "storage.s3.access_key_id",
            ),
            (s3("timeout = 0\n"), "storage.s3.timeout"),
            (
                s3(
                    "endpoint = \"http://127.0.0.1:9000\"\nallow_http = true\nca_file = \"/etc/vcon-server/s3-ca.pem\"\n",
                ),
                "storage.s3.ca_file",
            ),
            (s3("prefix = \"/server-a/\"\n"), "storage.s3.prefix"),
            (s3("prefix = \"server-a\"\n"), "storage.s3.prefix"),
            (
                s3("bucket = \"\"\n").replace("bucket = \"vcon\"\n", ""),
                "storage.s3.bucket",
            ),
            (
                format!("{LEAST}\n[storage]\nobjects = \"tape\"\n"),
                "objects",
            ),
            (format!("{LEAST}\n[storage.parquet]\n"), "storage.parquet"),
            (
                format!("{LEAST}\n[storage]\nobjects = \"local\"\n[storage.parquet]\n"),
                "storage.parquet",
            ),
            (
                s3("[storage.parquet]\npack_interval = 0\n"),
                "storage.parquet.pack_interval",
            ),
            (
                s3("[storage.parquet]\npack_limit = 0\n"),
                "storage.parquet.pack_limit",
            ),
            (
                s3("[storage.parquet]\nreader_grace = 0\n"),
                "storage.parquet.reader_grace",
            ),
            (
                format!(
                    "{LEAST}\n[storage]\nobjects = \"local\"\n[storage.s3]\nregion = \"us-east-1\"\nbucket = \"vcon\"\n"
                ),
                "storage.s3",
            ),
        ] {
            let error = parse(&text).expect_err(key);
            assert!(error.0.contains(key), "the error names {key}: {error}");
        }
    }

    /// `allow_http` takes this machine only, in both S3 tables alike. A
    /// name is judged when it is resolved (`crate::plain_http`).
    #[test]
    fn an_http_endpoint_reads_when_allowed_and_on_this_machine() {
        let tables = |host: &str| {
            let service = format!(
                "region = \"us-east-1\"\nendpoint = \"http://{host}:9000\"\nallow_http = true\n"
            );
            [
                (
                    "storage.s3",
                    format!(
                        "{LEAST}\n[storage]\nobjects = \"s3\"\n[storage.s3]\nbucket = \"vcon\"\n{service}"
                    ),
                ),
                ("export.s3", format!("{LEAST}\n[export.s3]\n{service}")),
            ]
        };
        for host in crate::plain_http::hosts::own() {
            for (table, text) in tables(&host) {
                assert!(parse(&text).is_ok(), "{table}: {host} is this machine");
            }
        }
        for host in crate::plain_http::hosts::others() {
            for (table, text) in tables(&host) {
                let refused = parse(&text).expect_err(&host).0;
                assert!(
                    refused.starts_with(&format!(
                        "{table}.endpoint \"http://{host}:9000\" is plain HTTP to another \
                         machine; allow_http accepts only this machine"
                    )),
                    "{table}: {host}: {refused}"
                );
            }
        }
    }

    /// Each error names its key.
    #[test]
    fn every_missing_key_without_a_default_is_named() {
        for (line, key) in [
            ("listen = \"127.0.0.1:8443\"\n", "listen"),
            ("data_dir = \"/var/lib/vcon-server\"\n", "data_dir"),
            (
                "master_key = \"/etc/vcon-server/master.key\"\n",
                "master_key",
            ),
            ("cert = \"/etc/vcon-server/cert.pem\"\n", "cert"),
            ("key = \"/etc/vcon-server/key.pem\"\n", "key"),
        ] {
            assert!(FULL.contains(line), "{line}");
            let error = parse(&FULL.replace(line, "")).expect_err(key);
            assert!(error.0.contains(&format!("`{key}`")), "{key}: {error}");
        }
    }

    #[test]
    fn an_unknown_key_is_named() {
        for (text, key) in [
            (format!("colour = \"blue\"\n{FULL}"), "colour"),
            (FULL.replace("read = 30", "read = 30\nwrite = 30"), "write"),
            (FULL.replace("[tls]", "[tls]\nca = \"x\""), "ca"),
            (
                FULL.replace("[mcp]", "[mcp]\nresources = true"),
                "resources",
            ),
        ] {
            let error = parse(&text).expect_err(key);
            assert!(error.0.contains(&format!("`{key}`")), "{key}: {error}");
        }
    }

    /// The `[search]` keys, each with FULL's line for it.
    const SEARCH_LINES: [&str; 10] = [
        "enabled = true\n",
        "max_window_days = 7\n",
        "max_scan = 500\n",
        "max_hits = 50\n",
        "max_bytes = 67108864\n",
        "max_vcon_bytes = 8388608\n",
        "max_seconds = 10\n",
        "per_key_per_minute = 12\n",
        "per_tenant_per_minute = 60\n",
        "concurrent = 1\n",
    ];

    #[test]
    fn search_is_off_with_its_defaults_unless_configured() {
        assert_eq!(
            parse(LEAST).expect("least").search,
            crate::search::Settings::DEFAULT,
            "no [search] table leaves search off with its defaults"
        );
        let only_on = FULL.replace("[search]\n", "[unused]\n");
        assert!(
            parse(&only_on).is_err(),
            "FULL's search keys are refused outside [search]"
        );
    }

    #[test]
    fn each_search_key_left_out_takes_its_default() {
        let full = parse(FULL).expect("full").search;
        let default = crate::search::Settings::DEFAULT;
        for (line, wanted) in SEARCH_LINES.iter().zip([
            crate::search::Settings {
                enabled: false,
                ..full
            },
            crate::search::Settings {
                max_window: default.max_window,
                ..full
            },
            crate::search::Settings {
                max_scan: default.max_scan,
                ..full
            },
            crate::search::Settings {
                max_hits: default.max_hits,
                ..full
            },
            crate::search::Settings {
                max_bytes: default.max_bytes,
                ..full
            },
            crate::search::Settings {
                max_vcon_bytes: default.max_vcon_bytes,
                ..full
            },
            crate::search::Settings {
                max_time: default.max_time,
                ..full
            },
            crate::search::Settings {
                per_key: default.per_key,
                ..full
            },
            crate::search::Settings {
                per_tenant: default.per_tenant,
                ..full
            },
            crate::search::Settings {
                concurrent: default.concurrent,
                ..full
            },
        ]) {
            assert_eq!(FULL.matches(line).count(), 1, "{line} once in FULL");
            let got = parse(&FULL.replace(line, "")).expect(line).search;
            assert_eq!(got, wanted, "{line}");
        }
    }

    #[test]
    fn each_search_value_full_sets_differs_from_its_default() {
        let full = parse(FULL).expect("full").search;
        let default = crate::search::Settings::DEFAULT;
        assert_ne!(full.enabled, default.enabled, "search.enabled");
        assert_ne!(
            full.max_window, default.max_window,
            "search.max_window_days"
        );
        assert_ne!(full.max_scan, default.max_scan, "search.max_scan");
        assert_ne!(full.max_hits, default.max_hits, "search.max_hits");
        assert_ne!(full.max_bytes, default.max_bytes, "search.max_bytes");
        assert_ne!(
            full.max_vcon_bytes, default.max_vcon_bytes,
            "search.max_vcon_bytes"
        );
        assert_ne!(full.max_time, default.max_time, "search.max_seconds");
        assert_ne!(full.per_key, default.per_key, "search.per_key_per_minute");
        assert_ne!(
            full.per_tenant, default.per_tenant,
            "search.per_tenant_per_minute"
        );
        assert_ne!(full.concurrent, default.concurrent, "search.concurrent");
    }

    #[test]
    fn a_search_value_past_its_ceiling_or_zero_is_named() {
        for (from, to, key) in [
            (
                "max_window_days = 7",
                "max_window_days = 0",
                "search.max_window_days",
            ),
            (
                "max_window_days = 7",
                "max_window_days = 367",
                "search.max_window_days",
            ),
            ("max_scan = 500", "max_scan = 0", "search.max_scan"),
            ("max_scan = 500", "max_scan = 10001", "search.max_scan"),
            ("max_hits = 50", "max_hits = 0", "search.max_hits"),
            ("max_hits = 50", "max_hits = 1001", "search.max_hits"),
            ("max_bytes = 67108864", "max_bytes = 0", "search.max_bytes"),
            (
                "max_bytes = 67108864",
                "max_bytes = 1073741825",
                "search.max_bytes",
            ),
            (
                "max_vcon_bytes = 8388608",
                "max_vcon_bytes = 0",
                "search.max_vcon_bytes",
            ),
            (
                "max_vcon_bytes = 8388608",
                "max_vcon_bytes = 104857601",
                "search.max_vcon_bytes",
            ),
            ("max_seconds = 10", "max_seconds = 0", "search.max_seconds"),
            ("max_seconds = 10", "max_seconds = 31", "search.max_seconds"),
            (
                "per_key_per_minute = 12",
                "per_key_per_minute = 0",
                "search.per_key_per_minute",
            ),
            (
                "per_key_per_minute = 12",
                "per_key_per_minute = 601",
                "search.per_key_per_minute",
            ),
            (
                "per_tenant_per_minute = 60",
                "per_tenant_per_minute = 0",
                "search.per_tenant_per_minute",
            ),
            (
                "per_tenant_per_minute = 60",
                "per_tenant_per_minute = 6001",
                "search.per_tenant_per_minute",
            ),
            ("concurrent = 1\n", "concurrent = 0\n", "search.concurrent"),
            ("enabled = true", "enabled = 1", "enabled"),
        ] {
            assert_eq!(FULL.matches(from).count(), 1, "{from} once in FULL");
            let error = parse(&FULL.replace(from, to)).expect_err(to);
            assert!(error.0.contains(key), "{to}: {error}");
        }
    }

    #[test]
    fn a_search_value_at_its_ceiling_is_read() {
        let text = FULL
            .replace("max_window_days = 7", "max_window_days = 366")
            .replace("max_scan = 500", "max_scan = 10000")
            .replace("max_hits = 50", "max_hits = 1000")
            .replace("max_bytes = 67108864", "max_bytes = 1073741824")
            .replace("max_vcon_bytes = 8388608", "max_vcon_bytes = 104857600")
            .replace("max_seconds = 10", "max_seconds = 30")
            .replace("per_key_per_minute = 12", "per_key_per_minute = 600")
            .replace("per_tenant_per_minute = 60", "per_tenant_per_minute = 6000");
        let got = parse(&text).expect("every ceiling is allowed").search;
        assert_eq!(
            (
                got.max_scan,
                got.max_hits,
                got.max_bytes,
                got.max_vcon_bytes
            ),
            (10_000, 1000, 1 << 30, 104_857_600),
            "at the ceilings"
        );
        assert_eq!(
            got.max_window,
            Duration::from_secs(366 * 86_400),
            "366 days"
        );
    }

    #[test]
    fn search_concurrent_is_held_to_the_hosts_cores() {
        let raw: Raw = toml::from_str(FULL).expect("raw");
        let mut search = raw.search;
        search.concurrent = Some(4);
        assert_eq!(
            search_settings(&search, 1 << 26, 4).map(|s| s.concurrent),
            Ok(4),
            "all cores"
        );
        let error = search_settings(&search, 1 << 26, 3).expect_err("past the cores");
        assert!(
            error.0.contains("search.concurrent") && error.0.contains('3'),
            "{error}"
        );
    }

    #[test]
    fn an_unset_search_concurrent_is_held_to_the_hosts_cores() {
        let raw: Raw = toml::from_str(FULL).expect("raw");
        let mut search = raw.search;
        search.concurrent = None;
        let default = crate::search::Settings::DEFAULT.concurrent;
        assert_eq!(default, 2, "the default this test lowers");
        let one = search_settings(&search, 1 << 26, 1).map(|s| s.concurrent);
        assert_eq!(one, Ok(1), "one core runs one search");
        let many = search_settings(&search, 1 << 26, 8).map(|s| s.concurrent);
        assert_eq!(many, Ok(default), "the default under the cores");
    }

    #[test]
    fn an_unset_max_vcon_bytes_is_held_to_limits_inflated() {
        let text = FULL
            .replace("max_vcon_bytes = 8388608\n", "")
            .replace("inflated = 104857600", "inflated = 1048576");
        assert_eq!(
            parse(&text).expect("read").search.max_vcon_bytes,
            1 << 20,
            "limits.inflated"
        );
        assert_eq!(
            parse(&FULL.replace("max_vcon_bytes = 8388608\n", ""))
                .expect("read")
                .search
                .max_vcon_bytes,
            16 << 20,
            "16 MiB below limits.inflated"
        );
    }

    /// The smallest mcp.response_bytes that holds a search answer with one hit.
    fn one_search_answer() -> usize {
        crate::store::frame_most() + crate::store::hit_most()
    }

    #[test]
    fn with_search_on_a_response_budget_under_one_search_answer_is_named() {
        let under = one_search_answer() - 1;
        assert_eq!(
            FULL.matches("response_bytes = 262144").count(),
            1,
            "once in FULL"
        );
        let text = FULL.replace(
            "response_bytes = 262144",
            &format!("response_bytes = {under}"),
        );
        let error = parse(&text).expect_err("one byte under one answer");
        assert!(
            error.0.contains("mcp.response_bytes") && error.0.contains(&under.to_string()),
            "{error}"
        );
        assert!(
            error.0.contains(&one_search_answer().to_string()),
            "names the least: {error}"
        );
    }

    #[test]
    fn with_search_on_a_response_budget_of_exactly_one_search_answer_is_read() {
        let least = one_search_answer();
        let text = FULL.replace(
            "response_bytes = 262144",
            &format!("response_bytes = {least}"),
        );
        assert_eq!(
            parse(&text).expect("exactly one answer").mcp.response_bytes,
            least,
            "read"
        );
    }

    #[test]
    fn with_search_off_a_small_response_budget_is_read() {
        assert_eq!(FULL.matches("enabled = true").count(), 1, "once in FULL");
        let text = FULL
            .replace("enabled = true", "enabled = false")
            .replace("response_bytes = 262144", "response_bytes = 10");
        assert_eq!(
            parse(&text).expect("search off").mcp.response_bytes,
            10,
            "read"
        );
    }

    #[test]
    fn an_unknown_search_key_is_named() {
        let error =
            parse(&FULL.replace("[search]", "[search]\nindex = true")).expect_err("refused");
        assert!(error.0.contains("`index`"), "{error}");
    }

    #[test]
    fn a_bad_value_is_named() {
        for (from, to, key) in [
            ("\"127.0.0.1:8443\"", "\"localhost\"", "listen"),
            ("\"18m\"", "\"7w\"", "retention_default"),
            (
                "purge_interval = 1800",
                "purge_interval = 0",
                "purge_interval",
            ),
            (
                "rotation_warn = 604800",
                "rotation_warn = 0",
                "rotation_warn",
            ),
            ("body = 10485760", "body = 0", "limits.body"),
            (
                "body_memory = 134217728",
                "body_memory = 0",
                "limits.body_memory",
            ),
            (
                "body_memory = 134217728",
                "body_memory = 10485760",
                "limits.body_memory must be at least 22020096",
            ),
            ("inflated = 104857600", "inflated = 0", "limits.inflated"),
            ("connections = 64", "connections = 0", "limits.connections"),
            (
                "connections = 64",
                "connections = 65537",
                "limits.connections",
            ),
            ("workers = 6", "workers = 0", "limits.workers"),
            ("workers = 6", "workers = 1025", "limits.workers"),
            (
                "blocking_threads = 40",
                "blocking_threads = 0",
                "limits.blocking_threads",
            ),
            (
                "blocking_threads = 40",
                "blocking_threads = 1025",
                "limits.blocking_threads",
            ),
            (
                "calls_per_second = 20",
                "calls_per_second = 0",
                "mcp.calls_per_second",
            ),
            ("concurrent = 8", "concurrent = 0", "mcp.concurrent"),
            (
                "response_bytes = 262144",
                "response_bytes = 0",
                "mcp.response_bytes",
            ),
            (
                "concurrent = 8",
                "concurrent = 4294967296",
                "mcp.concurrent",
            ),
            ("read = 30", "read = 0", "limits.timeouts.read"),
            ("read = 30", "read = -1", "read"),
            (
                "handshake = 5",
                "handshake = 0",
                "limits.timeouts.handshake",
            ),
            (
                "handshake = 5",
                "handshake = 3601",
                "limits.timeouts.handshake",
            ),
            ("handshake = 5", "handshake = \"5s\"", "handshake"),
            (
                "first_head = 15",
                "first_head = 0",
                "limits.timeouts.first_head",
            ),
            (
                "first_head = 15",
                "first_head = 3601",
                "limits.timeouts.first_head",
            ),
            ("first_head = 15", "first_head = 1.5", "first_head"),
            ("\nhead = 20", "\nhead = 0", "limits.timeouts.head"),
            ("\nhead = 20", "\nhead = 3601", "limits.timeouts.head"),
            ("\nhead = 20", "\nhead = 18446744073709551615", "head"),
            ("idle = 90", "idle = 0", "limits.timeouts.idle"),
            ("idle = 90", "idle = 3601", "limits.timeouts.idle"),
            ("idle = 90", "idle = \"2m\"", "idle"),
        ] {
            let error = parse(&FULL.replace(from, to)).expect_err(key);
            assert!(error.0.contains(key), "{key}: {error}");
        }
    }

    /// The website's configuration page lists every key the full file
    /// sets, each with the default the code gives it, and every example
    /// file on the site reads.
    /// `[limits.rate]` and `[limits.quota]`: every key off unless written,
    /// and each refused by name outside its bounds.
    mod rate_and_quota {
        use super::*;
        use crate::limits::{Quota, Rate};

        fn with(table: &str, lines: &str) -> Result<Config, ConfigError> {
            parse(&format!("{LEAST}\n[limits.{table}]\n{lines}\n"))
        }

        #[test]
        fn every_rate_and_quota_is_off_unless_written() {
            let config = parse(LEAST).expect("parses");
            assert_eq!(
                config.rates,
                RateLimits::default(),
                "no rate limits by default"
            );
            assert_eq!(config.rates.key, None, "no key rate by default");
            assert_eq!(config.rates.tenant, None, "no tenant rate by default");
            assert_eq!(config.quota, Quota::default(), "no quota by default");
        }

        #[test]
        fn a_rate_alone_has_a_burst_of_one_second() {
            let rates = with("rate", "key = 50\ntenant = 400")
                .expect("parses")
                .rates;
            assert_eq!(
                rates.key,
                Some(Rate {
                    per_second: 50,
                    burst: 50
                }),
                "key 50 a second, burst 50"
            );
            assert_eq!(
                rates.tenant,
                Some(Rate {
                    per_second: 400,
                    burst: 400
                }),
                "tenant 400 a second, burst 400"
            );
        }

        #[test]
        fn a_burst_is_taken_as_written() {
            let rates = with(
                "rate",
                "key = 50\nkey_burst = 5\ntenant = 400\ntenant_burst = 1000",
            )
            .expect("parses")
            .rates;
            assert_eq!(rates.key.map(|r| r.burst), Some(5), "the key's burst");
            assert_eq!(
                rates.tenant.map(|r| r.burst),
                Some(1000),
                "the tenant's burst"
            );
        }

        #[test]
        fn a_quota_is_taken_as_written() {
            let quota = with("quota", "bytes = 1073741824\nvcons = 100000")
                .expect("parses")
                .quota;
            assert_eq!(
                quota,
                Quota {
                    bytes: Some(1_073_741_824),
                    vcons: Some(100_000)
                },
                "1 GiB and 100,000 vCons"
            );
        }

        #[test]
        fn the_bounds_are_taken() {
            for (table, lines) in [
                (
                    "rate",
                    "key = 1\nkey_burst = 1\ntenant = 1\ntenant_burst = 1",
                ),
                (
                    "rate",
                    "key = 1000000\nkey_burst = 1000000\ntenant = 1000000\ntenant_burst = 1000000",
                ),
                ("quota", "bytes = 1\nvcons = 1"),
                (
                    "quota",
                    "bytes = 9223372036854775807\nvcons = 9223372036854775807",
                ),
            ] {
                assert!(
                    with(table, lines).is_ok(),
                    "[limits.{table}] {lines} is taken"
                );
            }
        }

        #[test]
        fn zero_is_refused_by_name() {
            for (table, key, lines) in [
                ("rate", "limits.rate.key", "key = 0"),
                ("rate", "limits.rate.key_burst", "key = 1\nkey_burst = 0"),
                ("rate", "limits.rate.tenant", "tenant = 0"),
                (
                    "rate",
                    "limits.rate.tenant_burst",
                    "tenant = 1\ntenant_burst = 0",
                ),
                ("quota", "limits.quota.bytes", "bytes = 0"),
                ("quota", "limits.quota.vcons", "vcons = 0"),
            ] {
                let error = with(table, lines).expect_err("0 is refused");
                assert!(
                    error.0.contains(key) && error.0.contains("leave it out for no limit"),
                    "{key}: {error}"
                );
            }
        }

        #[test]
        fn a_rate_over_the_most_is_refused_by_name() {
            for (key, lines) in [
                ("limits.rate.key", "key = 1000001"),
                ("limits.rate.key_burst", "key = 1\nkey_burst = 1000001"),
                ("limits.rate.tenant", "tenant = 1000001"),
                (
                    "limits.rate.tenant_burst",
                    "tenant = 1\ntenant_burst = 1000001",
                ),
            ] {
                let error = with("rate", lines).expect_err("over the most");
                assert!(
                    error.0.contains(key) && error.0.contains("at most 1000000"),
                    "{key}: {error}"
                );
            }
        }

        #[test]
        fn a_quota_over_the_largest_count_is_refused_by_name() {
            for key in ["bytes", "vcons"] {
                let error = with("quota", &format!("{key} = 9223372036854775808"))
                    .expect_err("past i64::MAX");
                assert!(
                    error.0.contains(&format!("limits.quota.{key}")),
                    "{key}: {error}"
                );
            }
        }

        #[test]
        fn a_burst_without_its_rate_is_refused() {
            for (key, rate, lines) in [
                ("limits.rate.key_burst", "limits.rate.key", "key_burst = 10"),
                (
                    "limits.rate.tenant_burst",
                    "limits.rate.tenant",
                    "tenant_burst = 10",
                ),
            ] {
                let error = with("rate", lines).expect_err("a burst alone");
                assert!(
                    error.0.contains(key) && error.0.contains(rate),
                    "{key}: {error}"
                );
            }
        }

        #[test]
        fn an_unknown_key_in_either_table_is_refused() {
            assert!(
                with("rate", "address = 5").is_err(),
                "no limits.rate.address"
            );
            assert!(
                with("quota", "versions = 5").is_err(),
                "no limits.quota.versions"
            );
        }
    }

    mod site_page {
        use super::*;

        fn page(name: &str) -> String {
            let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../website/content/docs")
                .join(name);
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        }

        /// Every key in a TOML table, dotted.
        pub(super) fn keys(table: &toml::Table, prefix: &str, out: &mut Vec<String>) {
            for (key, value) in table {
                let name = format!("{prefix}{key}");
                match value {
                    toml::Value::Table(inner) => keys(inner, &format!("{name}."), out),
                    _ => out.push(name),
                }
            }
        }

        /// The table row for `key`, by its first cell.
        fn row<'a>(text: &'a str, key: &str) -> &'a str {
            let start = format!("| `{key}` |");
            let mut rows = text.lines().filter(|l| l.starts_with(&start));
            let row = rows.next().unwrap_or_else(|| panic!("no row for {key}"));
            assert!(rows.next().is_none(), "two rows for {key}");
            row
        }

        #[test]
        fn every_key_is_listed_with_its_default() {
            let text = page("configuration.md");
            let mut all = Vec::new();
            keys(&FULL.parse::<toml::Table>().expect("toml"), "", &mut all);
            assert_eq!(all.len(), 126, "{all:?}");
            for key in all {
                let default = default_text(&key)
                    .unwrap_or_else(|| panic!("a key this test does not know: {key}"));
                let row = row(&text, &key);
                let last = row
                    .trim_end_matches('|')
                    .rsplit('|')
                    .next()
                    .expect("a last cell")
                    .trim();
                assert!(
                    last.starts_with(&default),
                    "{key}: `{last}` is not {default}"
                );
            }
        }

        /// The default of `key` as configuration.md states it, from the code
        /// (LEAST and each table's least settings), or `None` for a key this
        /// rule does not know. The page test and contract/config.json both
        /// read it.
        pub(super) fn default_text(key: &str) -> Option<String> {
            let defaults = parse(LEAST).expect("least");
            let pg = catalog::postgres_least();
            Some(match key {
                "listen" | "data_dir" | "tls.cert" | "tls.key" => "required".to_owned(),
                "master_key" => "required with `file`".to_owned(),
                "operator.listen" => "none: `listen` serves both".to_owned(),
                "operator.tls.cert" => "`tls.cert`".to_owned(),
                "operator.tls.key" => "`tls.key`".to_owned(),
                "tls.profile" => format!("`{}`", defaults.tls_profile.name()),
                "tls.allow_classical_tls" => {
                    format!("`{}`", defaults.tls_profile.allows_classical())
                }
                "public_origin" | "operator.public_origin" => {
                    assert_eq!(defaults.public_origin, None, "the page says none");
                    "none: the listener serves no session".to_owned()
                }
                "retention_default" => format!("`{}`", defaults.retention_default),
                "purge_interval" => format!("`{}`", defaults.purge_interval.as_secs()),
                "rotation_warn" => format!("`{}`", defaults.rotation_warn.as_secs()),
                "limits.body" => format!("`{}`", defaults.body_limit),
                "limits.body_memory" => format!("`{}`", defaults.body_memory),
                "limits.inflated" => format!("`{}`", defaults.inflated_limit),
                "limits.connections" => format!("`{}`", defaults.connection.max),
                "limits.workers" => format!(
                    "one for each CPU, at most `{}`",
                    crate::runtime::WORKERS_DEFAULT_MOST
                ),
                "limits.blocking_threads" => format!("`{}`", defaults.threads.blocking),
                "limits.csp_reports" => format!("`{}`", defaults.reports.per_minute),
                "limits.csp_reports_per_address" => {
                    format!("`{}`", defaults.reports.per_address)
                }
                "limits.timeouts.read" => format!("`{}`", defaults.read_timeout.as_secs()),
                "limits.timeouts.handshake" => {
                    format!("`{}`", defaults.connection.handshake.as_secs())
                }
                "limits.timeouts.first_head" => {
                    format!("`{}`", defaults.connection.first_head.as_secs())
                }
                "limits.timeouts.head" => format!("`{}`", defaults.connection.head.as_secs()),
                "limits.timeouts.idle" => format!("`{}`", defaults.connection.idle.as_secs()),
                "limits.rate.key" | "limits.rate.tenant" | "limits.quota.bytes"
                | "limits.quota.vcons" => {
                    assert_eq!(defaults.rates, RateLimits::default(), "the page says none");
                    assert_eq!(defaults.quota, crate::limits::Quota::default(), "none");
                    "none: no limit".to_owned()
                }
                "limits.rate.key_burst" => "`limits.rate.key`".to_owned(),
                "limits.rate.tenant_burst" => "`limits.rate.tenant`".to_owned(),
                "keys.no_expiry" => format!("`{}`", defaults.keys_no_expiry),
                "keys.expiry_warning_days" => {
                    format!("`{}`", defaults.keys_expiry_warning_days)
                }
                "fleet.inventory" => format!("`{}`", defaults.fleet.inventory),
                "fleet.group" => {
                    assert_eq!(defaults.fleet.group, None, "the page says none");
                    "none".to_owned()
                }
                "signatures.trusted_keys" => {
                    assert_eq!(defaults.signatures.trusted_keys, None, "the page says none");
                    "none".to_owned()
                }
                "signatures.algorithms" => {
                    assert_eq!(defaults.signatures.algorithms, None, "the page says all");
                    "all of them".to_owned()
                }
                "signatures.require" => format!("`{}`", defaults.signatures.require),
                "signatures.refuse_unsigned" => {
                    format!("`{}`", defaults.signatures.refuse_unsigned)
                }
                "url_fetch.hosts" => {
                    assert!(defaults.url_fetch.hosts.is_empty(), "the page says none");
                    "none".to_owned()
                }
                "url_fetch.max_bytes" => format!("`{}`", defaults.url_fetch.max_bytes),
                "url_fetch.timeout_seconds" => {
                    format!("`{}`", defaults.url_fetch.timeout.as_secs())
                }
                "url_fetch.max_files" => format!("`{}`", defaults.url_fetch.max_files),
                "decryption.key_dir" => {
                    assert_eq!(defaults.decryption_key_dir, None, "the page says none");
                    "none".to_owned()
                }
                "recording_law.acknowledged" => {
                    format!("`{}`", defaults.recording_law_acknowledged)
                }
                "log.catalog_holds" => format!("`{}`", defaults.log_catalog_holds),
                "key_wrap.backend" => "`file`".to_owned(),
                "key_wrap.vault-transit.address"
                | "key_wrap.vault-transit.key"
                | "key_wrap.vault-transit.token_file"
                | "key_wrap.openbao-transit.address"
                | "key_wrap.openbao-transit.key"
                | "key_wrap.openbao-transit.token_file" => "required with the table".to_owned(),
                "key_wrap.vault-transit.mount" | "key_wrap.openbao-transit.mount" => {
                    "`transit`".to_owned()
                }
                "key_wrap.vault-transit.ca_file" | "key_wrap.openbao-transit.ca_file" => {
                    "none".to_owned()
                }
                "key_wrap.vault-transit.allow_http" | "key_wrap.openbao-transit.allow_http" => {
                    "`false`".to_owned()
                }
                "key_wrap.vault-transit.timeout" | "key_wrap.openbao-transit.timeout" => {
                    format!("`{}`", crate::key_wrap::transit::TIMEOUT_DEFAULT.as_secs())
                }
                "key_wrap.start_parallel" => format!("`{}`", defaults.key_wrap.start_parallel),
                "key_wrap.idle_close_after" | "key_wrap.max_open_tenants" => "none".to_owned(),
                "audit.checkpoint_interval" => {
                    format!("`{}`", defaults.audit.checkpoint_interval.as_secs())
                }
                "audit.close_after" => format!("`{}`", defaults.audit.close_after.as_secs()),
                "audit.signature_algorithm" => {
                    format!("`{}`", defaults.audit.signature_algorithm.name())
                }
                "audit.anchor.file" => {
                    assert_eq!(defaults.audit.anchor, None, "the page says none");
                    "none".to_owned()
                }
                "backup.recipients" => {
                    assert!(defaults.backup.recipients.is_empty(), "the page says none");
                    "none".to_owned()
                }
                "backup.single_recipient" => {
                    format!("`{}`", defaults.backup.single_recipient)
                }
                "backup.signing_key" => {
                    assert_eq!(defaults.backup.signing_key, None, "the page says none");
                    "none".to_owned()
                }
                "backup.require_sealed" => format!("`{}`", defaults.backup.require_sealed),
                "mcp.calls_per_second" => format!("`{}`", defaults.mcp.calls_per_second),
                "mcp.concurrent" => format!("`{}`", defaults.mcp.concurrent),
                "mcp.response_bytes" => format!("`{}`", defaults.mcp.response_bytes),
                "mcp.write_tools" => {
                    assert_eq!(
                        defaults.mcp.write_tools,
                        crate::mcp::WriteTools::NONE,
                        "the page says none"
                    );
                    "none".to_owned()
                }
                "search.enabled" => format!("`{}`", defaults.search.enabled),
                "search.max_window_days" => {
                    format!("`{}`", defaults.search.max_window.as_secs() / 86_400)
                }
                "search.max_scan" => format!("`{}`", defaults.search.max_scan),
                "search.max_hits" => format!("`{}`", defaults.search.max_hits),
                "search.max_bytes" => format!("`{}`", defaults.search.max_bytes),
                "search.max_vcon_bytes" => format!("`{}`", defaults.search.max_vcon_bytes),
                "search.max_seconds" => format!("`{}`", defaults.search.max_time.as_secs()),
                "search.per_key_per_minute" => format!("`{}`", defaults.search.per_key),
                "search.per_tenant_per_minute" => format!("`{}`", defaults.search.per_tenant),
                "search.concurrent" => format!("`{}`", defaults.search.concurrent),
                "storage.objects" => "`local`".to_owned(),
                "storage.s3.region" | "storage.s3.bucket" => "required with `s3`".to_owned(),
                "storage.s3.endpoint"
                | "storage.s3.access_key_id"
                | "storage.s3.secret_access_key_file"
                | "storage.s3.ca_file" => "none".to_owned(),
                "storage.s3.prefix" => "empty".to_owned(),
                "storage.s3.path_style" => format!("`{}`", s3_least().path_style),
                "storage.s3.allow_http" => format!("`{}`", s3_least().allow_http),
                "storage.s3.allow_versioning" => {
                    format!("`{}`", s3_least().allow_versioning)
                }
                "storage.s3.timeout" => format!("`{}`", s3_least().timeout.as_secs()),
                "storage.parquet.pack_interval" => {
                    format!("`{}`", parquet_least().pack_interval.as_secs())
                }
                "storage.parquet.pack_limit" => format!("`{}`", parquet_least().pack_limit),
                "storage.parquet.reader_grace" => {
                    format!("`{}`", parquet_least().reader_grace.as_secs())
                }
                "export.s3.region" => "required with `export.s3`".to_owned(),
                "export.s3.endpoint"
                | "export.s3.access_key_id"
                | "export.s3.secret_access_key_file"
                | "export.s3.ca_file" => "none".to_owned(),
                "export.s3.path_style" => format!("`{}`", s3_least().path_style),
                "export.s3.allow_http" => format!("`{}`", s3_least().allow_http),
                "export.s3.timeout" => format!("`{}`", S3_TIMEOUT.as_secs()),
                "catalog.backend" => "`local`".to_owned(),
                "catalog.postgres.hosts" | "catalog.postgres.dbname" | "catalog.postgres.user" => {
                    "required with `postgres`".to_owned()
                }
                "catalog.postgres.ca_file"
                | "catalog.postgres.password_file"
                | "catalog.postgres.client_cert_file"
                | "catalog.postgres.client_key_file" => "none".to_owned(),
                "catalog.postgres.port" => format!("`{}`", pg.port),
                "catalog.postgres.pool" => format!("`{}`", pg.pool),
                "catalog.postgres.connect_timeout" => {
                    format!("`{}`", pg.connect_timeout.as_secs())
                }
                "catalog.postgres.statement_timeout" => {
                    format!("`{}`", pg.statement_timeout.as_secs())
                }
                "catalog.postgres.lock_timeout" => {
                    format!("`{}`", pg.lock_timeout.as_secs())
                }
                "supported_critical" => {
                    assert!(
                        defaults.supported_critical.is_empty(),
                        "the page says none, which holds only while the default is empty"
                    );
                    "none".to_owned()
                }
                _ => return None,
            })
        }

        /// The limits no key sets are stated as the code fixes them.
        #[test]
        fn every_fixed_limit_is_listed_with_its_value() {
            let text = page("configuration.md");
            for (limit, value) in [
                ("Signed layers in one body", vcon::read::MAX_SIGNED_LAYERS),
                (
                    "Arrays and objects open at once",
                    vcon::read::MAX_JSON_DEPTH,
                ),
                ("Signatures in one signed layer", vcon::read::MAX_SIGNATURES),
                (
                    "Recipients of an encrypted vCon",
                    vcon::read::MAX_RECIPIENTS,
                ),
                (
                    "Memory of the JSON values of one body",
                    vcon::read::MAX_JSON_MEMORY,
                ),
            ] {
                let start = format!("| {limit} |");
                let rows: Vec<&str> = text.lines().filter(|l| l.starts_with(&start)).collect();
                assert_eq!(rows.len(), 1, "one row for {limit}");
                let cell = rows[0].split('|').nth(2).expect("a value cell").trim();
                assert_eq!(cell, format!("`{value}`"), "{limit}");
            }
        }

        #[test]
        fn every_example_file_on_the_site_reads() {
            let mut examples = 0;
            for name in [
                "configuration.md",
                "getting-started.md",
                "container.md",
                "postgres-catalog.md",
            ] {
                let text = page(name);
                for block in text.split("```toml\n").skip(1) {
                    let toml = block.split("```").next().expect("a block");
                    parse(toml).unwrap_or_else(|e| panic!("{name}: {e}\n{toml}"));
                    examples += 1;
                }
            }
            assert_eq!(
                examples, 7,
                "four on the configuration page, one each on getting started, the \
                 container page and the PostgreSQL catalog page, so a block the split misses \
                 is caught"
            );
        }
    }

    /// The `[catalog]` table: where the catalogs and the registry are kept,
    /// and how the PostgreSQL database is reached.
    mod catalog {
        use super::*;

        /// LEAST with its objects in a bucket and its catalogs in PostgreSQL,
        /// with only the `[catalog.postgres]` keys that have no default and
        /// a password file.
        pub(super) fn postgres_text() -> String {
            format!(
                "{LEAST}\n[storage]\nobjects = \"s3\"\n\n[storage.s3]\nregion = \"us-east-1\"\n\
                 bucket = \"vcon\"\n\n[catalog]\nbackend = \"postgres\"\n\n[catalog.postgres]\n\
                 hosts = [\"db1.example.com\"]\ndbname = \"vcon\"\nuser = \"vcon_app\"\n\
                 password_file = \"/etc/vcon-server/pg.password\"\n"
            )
        }

        /// `postgres_text` with `from` replaced by `to`; `from` must be there.
        fn edited(from: &str, to: &str) -> String {
            let text = postgres_text();
            assert!(text.contains(from), "the least text holds {from:?}");
            text.replace(from, to)
        }

        /// `postgres_text` with `line` added to `[catalog.postgres]`.
        fn with(line: &str) -> String {
            format!("{}{line}\n", postgres_text())
        }

        /// The PostgreSQL settings `text` reads to.
        fn postgres(text: &str) -> PostgresSettings {
            match parse(text)
                .unwrap_or_else(|e| panic!("{e}\n{text}"))
                .catalog
            {
                CatalogStore::Postgres(pg) => *pg,
                CatalogStore::Local => panic!("backend = \"postgres\" keeps the catalogs there"),
            }
        }

        /// The PostgreSQL settings with only the keys that have no default.
        pub(super) fn postgres_least() -> PostgresSettings {
            postgres(&postgres_text())
        }

        /// The message `text` is refused with.
        fn refused(text: &str) -> String {
            parse(text).expect_err(text).0
        }

        mod success {
            use super::*;

            #[test]
            fn a_postgres_catalog_is_read_with_its_defaults() {
                assert_eq!(
                    postgres_least(),
                    PostgresSettings {
                        hosts: vec!["db1.example.com".to_owned()],
                        port: 5432,
                        dbname: "vcon".to_owned(),
                        user: "vcon_app".to_owned(),
                        ca_file: None,
                        password_file: Some("/etc/vcon-server/pg.password".into()),
                        client_cert_file: None,
                        client_key_file: None,
                        pool: 16,
                        connect_timeout: Duration::from_secs(5),
                        statement_timeout: Duration::from_secs(30),
                        lock_timeout: Duration::from_secs(10),
                        tls_profile: crate::tls::Profile::Hybrid,
                    },
                    "only hosts, dbname, user and a way to log in are required"
                );
            }

            #[test]
            fn without_a_catalog_table_the_catalogs_are_local() {
                assert_eq!(
                    parse(LEAST).expect("parses").catalog,
                    CatalogStore::Local,
                    "a file written before the PostgreSQL catalog keeps its meaning"
                );
            }

            #[test]
            fn backend_local_is_the_local_catalog() {
                let text = format!("{LEAST}\n[catalog]\nbackend = \"local\"\n");
                assert_eq!(
                    parse(&text).expect("parses").catalog,
                    CatalogStore::Local,
                    "\"local\" names the default"
                );
            }

            #[test]
            fn a_client_certificate_alone_is_enough_to_log_in() {
                let text = edited(
                    "password_file = \"/etc/vcon-server/pg.password\"\n",
                    "client_cert_file = \"/c.pem\"\nclient_key_file = \"/c.key\"\n",
                );
                let pg = postgres(&text);
                assert_eq!(
                    (pg.password_file, pg.client_cert_file, pg.client_key_file),
                    (None, Some("/c.pem".into()), Some("/c.key".into())),
                    "a certificate and its key, with no password"
                );
            }

            #[test]
            fn a_password_and_a_client_certificate_are_read_together() {
                let pg = postgres(&with(
                    "client_cert_file = \"/c.pem\"\nclient_key_file = \"/c.key\"",
                ));
                assert!(
                    pg.password_file.is_some() && pg.client_cert_file.is_some(),
                    "both ways of logging in, as pg_hba.conf's clientcert=verify-full asks"
                );
            }

            #[test]
            fn several_hosts_are_kept_in_their_order() {
                let text = edited(
                    "hosts = [\"db1.example.com\"]",
                    "hosts = [\"db2.example.com\", \"db1.example.com\", \"192.0.2.10\"]",
                );
                assert_eq!(
                    postgres(&text).hosts,
                    ["db2.example.com", "db1.example.com", "192.0.2.10"],
                    "tried in the order written"
                );
            }

            #[test]
            fn parquet_storage_with_a_postgres_catalog_is_read() {
                let text = edited(
                    "bucket = \"vcon\"\n",
                    "bucket = \"vcon\"\n\n[storage.parquet]\n",
                );
                let config = parse(&text).expect("parses");
                assert!(
                    config.storage.parquet.is_some()
                        && matches!(config.catalog, CatalogStore::Postgres(_)),
                    "Parquet files in the bucket and the catalogs in PostgreSQL"
                );
            }
        }

        mod failure {
            use super::*;

            /// `text` is refused with a message holding every one of `names`.
            fn refused_naming(text: &str, names: &[&str]) {
                let message = refused(text);
                for name in names {
                    assert!(message.contains(name), "names {name}: {message}");
                }
            }

            #[test]
            fn an_unknown_backend_is_named() {
                refused_naming(
                    &edited("backend = \"postgres\"", "backend = \"mysql\""),
                    &["catalog.backend", "\"mysql\""],
                );
            }

            #[test]
            fn a_postgres_table_without_the_postgres_backend_is_refused() {
                refused_naming(
                    &edited("backend = \"postgres\"", "backend = \"local\""),
                    &["catalog.postgres", "catalog.backend"],
                );
            }

            #[test]
            fn the_postgres_backend_without_its_table_is_refused() {
                let text = format!(
                    "{LEAST}\n[storage]\nobjects = \"s3\"\n[storage.s3]\nregion = \"us-east-1\"\n\
                     bucket = \"vcon\"\n[catalog]\nbackend = \"postgres\"\n"
                );
                refused_naming(&text, &["catalog.postgres"]);
            }

            #[test]
            fn a_postgres_catalog_with_local_objects_is_refused() {
                let text = format!(
                    "{LEAST}\n[catalog]\nbackend = \"postgres\"\n[catalog.postgres]\n\
                     hosts = [\"db1.example.com\"]\ndbname = \"vcon\"\nuser = \"vcon_app\"\n\
                     password_file = \"/p\"\n"
                );
                refused_naming(&text, &["catalog.backend", "storage.objects", "\"s3\""]);
            }

            #[test]
            fn an_empty_host_list_is_refused() {
                refused_naming(
                    &edited("hosts = [\"db1.example.com\"]", "hosts = []"),
                    &["catalog.postgres.hosts"],
                );
            }

            #[test]
            fn an_empty_host_name_is_refused() {
                refused_naming(
                    &edited("hosts = [\"db1.example.com\"]", "hosts = [\"\"]"),
                    &["catalog.postgres.hosts"],
                );
            }

            #[test]
            fn a_host_that_is_not_a_dns_name_is_refused() {
                for host in [
                    "db_1.example.com",
                    "db..example.com",
                    "-db.example.com",
                    "db .example.com",
                ] {
                    refused_naming(
                        &edited("\"db1.example.com\"", &format!("{host:?}")),
                        &["catalog.postgres.hosts", host],
                    );
                }
            }

            #[test]
            fn a_missing_host_list_is_named() {
                refused_naming(&edited("hosts = [\"db1.example.com\"]\n", ""), &["hosts"]);
            }

            #[test]
            fn a_port_of_zero_is_refused() {
                refused_naming(&with("port = 0"), &["catalog.postgres.port"]);
            }

            #[test]
            fn a_port_above_65535_is_refused() {
                refused_naming(&with("port = 65536"), &["catalog.postgres.port"]);
            }

            #[test]
            fn an_empty_database_name_is_refused() {
                refused_naming(
                    &edited("dbname = \"vcon\"", "dbname = \"\""),
                    &["catalog.postgres.dbname"],
                );
            }

            #[test]
            fn a_missing_database_name_is_named() {
                refused_naming(&edited("dbname = \"vcon\"\n", ""), &["dbname"]);
            }

            #[test]
            fn an_empty_user_is_refused() {
                refused_naming(
                    &edited("user = \"vcon_app\"", "user = \"\""),
                    &["catalog.postgres.user"],
                );
            }

            #[test]
            fn a_missing_user_is_named() {
                refused_naming(&edited("user = \"vcon_app\"\n", ""), &["user"]);
            }

            #[test]
            fn no_password_and_no_client_certificate_is_refused() {
                refused_naming(
                    &edited("password_file = \"/etc/vcon-server/pg.password\"\n", ""),
                    &[
                        "catalog.postgres.password_file",
                        "catalog.postgres.client_cert_file",
                    ],
                );
            }

            #[test]
            fn a_client_certificate_without_its_key_is_refused() {
                refused_naming(
                    &with("client_cert_file = \"/c.pem\""),
                    &["catalog.postgres.client_key_file"],
                );
            }

            #[test]
            fn a_client_key_without_its_certificate_is_refused() {
                refused_naming(
                    &with("client_key_file = \"/c.key\""),
                    &["catalog.postgres.client_cert_file"],
                );
            }

            #[test]
            fn an_empty_file_name_is_refused() {
                for (key, text) in [
                    ("ca_file", with("ca_file = \"\"")),
                    (
                        "password_file",
                        edited("\"/etc/vcon-server/pg.password\"", "\"\""),
                    ),
                    (
                        "client_cert_file",
                        with("client_cert_file = \"\"\nclient_key_file = \"/c.key\""),
                    ),
                    (
                        "client_key_file",
                        with("client_cert_file = \"/c.pem\"\nclient_key_file = \"\""),
                    ),
                ] {
                    refused_naming(&text, &[&format!("catalog.postgres.{key}")]);
                }
            }

            #[test]
            fn a_pool_of_zero_is_refused() {
                refused_naming(&with("pool = 0"), &["catalog.postgres.pool"]);
            }

            #[test]
            fn a_pool_too_large_to_count_is_refused() {
                refused_naming(&with("pool = 4294967296"), &["catalog.postgres.pool"]);
            }

            #[test]
            fn a_connect_timeout_of_zero_is_refused() {
                refused_naming(
                    &with("connect_timeout = 0"),
                    &["catalog.postgres.connect_timeout"],
                );
            }

            #[test]
            fn a_statement_timeout_of_zero_is_refused() {
                refused_naming(
                    &with("statement_timeout = 0"),
                    &["catalog.postgres.statement_timeout"],
                );
            }

            #[test]
            fn a_lock_timeout_of_zero_is_refused() {
                refused_naming(
                    &with("lock_timeout = 0"),
                    &["catalog.postgres.lock_timeout"],
                );
            }

            /// There is no sslmode: TLS with verification is the only mode.
            #[test]
            fn an_sslmode_key_is_an_unknown_key() {
                refused_naming(&with("sslmode = \"disable\""), &["`sslmode`"]);
            }

            #[test]
            fn an_unknown_key_in_the_catalog_table_is_named() {
                refused_naming(
                    &edited(
                        "backend = \"postgres\"",
                        "backend = \"postgres\"\nreplicas = 2",
                    ),
                    &["`replicas`"],
                );
            }
        }

        mod edge {
            use super::*;

            fn host_text(host: &str) -> String {
                edited("\"db1.example.com\"", &format!("{host:?}"))
            }

            #[test]
            fn ipv6_hosts_are_read() {
                for host in ["2001:db8::10", "::1", "2001:db8:0:0:0:0:0:10"] {
                    assert_eq!(
                        postgres(&host_text(host)).hosts,
                        [host],
                        "an IPv6 address is a host as written"
                    );
                }
            }

            #[test]
            fn a_bracketed_ipv6_host_is_refused_with_its_bare_form() {
                let message = refused(&host_text("[2001:db8::10]"));
                assert!(
                    message.contains("catalog.postgres.hosts")
                        && message.contains("\"2001:db8::10\""),
                    "names the key and the form to write: {message}"
                );
            }

            /// A Unix socket carries no TLS, and TLS is the only way the
            /// catalog is reached.
            #[test]
            fn a_unix_socket_host_is_refused_because_tls_is_required() {
                let message = refused(&host_text("/var/run/postgresql"));
                assert!(
                    message.contains("catalog.postgres.hosts")
                        && message.contains("Unix socket")
                        && message.contains("TLS"),
                    "says why: {message}"
                );
            }

            #[test]
            fn a_unicode_host_name_is_refused_with_a_pointer_to_its_ascii_form() {
                let message = refused(&host_text("bücher.example.com"));
                assert!(
                    message.contains("catalog.postgres.hosts") && message.contains("xn--"),
                    "an internationalized name is written in its xn-- form: {message}"
                );
            }

            #[test]
            fn an_ascii_form_of_a_unicode_host_name_is_read() {
                assert_eq!(
                    postgres(&host_text("xn--bcher-kva.example.com")).hosts,
                    ["xn--bcher-kva.example.com"],
                    "the xn-- form is a DNS name"
                );
            }

            #[test]
            fn unicode_database_and_role_names_are_read() {
                let text = edited("dbname = \"vcon\"", "dbname = \"vcon_数据\"")
                    .replace("user = \"vcon_app\"", "user = \"vcon_ünï\"");
                let pg = postgres(&text);
                assert_eq!(
                    (pg.dbname.as_str(), pg.user.as_str()),
                    ("vcon_数据", "vcon_ünï"),
                    "PostgreSQL names may hold any character but NUL"
                );
            }

            /// PostgreSQL cuts a longer name to 63 bytes, which would log in
            /// to another database or as another role than written.
            #[test]
            fn a_name_of_63_bytes_is_read_and_one_of_64_refused() {
                let at_limit = "数".repeat(21);
                assert_eq!(at_limit.len(), 63, "21 three-byte characters");
                for key in ["dbname", "user"] {
                    let line = |name: &str| format!("{key} = \"{name}\"");
                    let from = if key == "dbname" {
                        "dbname = \"vcon\""
                    } else {
                        "user = \"vcon_app\""
                    };
                    let pg = postgres(&edited(from, &line(&at_limit)));
                    let read = if key == "dbname" { pg.dbname } else { pg.user };
                    assert_eq!(read, at_limit, "{key}: 63 bytes is PostgreSQL's limit");
                    let message = refused(&edited(from, &line(&format!("{at_limit}a"))));
                    assert!(
                        message.contains(&format!("catalog.postgres.{key}"))
                            && message.contains("63 bytes"),
                        "{key}: {message}"
                    );
                }
            }

            #[test]
            fn a_nul_in_a_name_is_refused() {
                for (from, to, key) in [
                    ("dbname = \"vcon\"", "dbname = \"vc\\u0000on\"", "dbname"),
                    ("user = \"vcon_app\"", "user = \"vcon\\u0000\"", "user"),
                ] {
                    let message = refused(&edited(from, to));
                    assert!(
                        message.contains(&format!("catalog.postgres.{key}"))
                            && message.contains("NUL"),
                        "{key}: {message}"
                    );
                }
            }

            #[test]
            fn the_first_and_last_ports_are_read() {
                for port in [1, 65535] {
                    assert_eq!(
                        u64::from(postgres(&with(&format!("port = {port}"))).port),
                        port,
                        "every TCP port but 0"
                    );
                }
            }

            /// PostgreSQL holds both timeouts as milliseconds in a 32-bit
            /// integer: 2147483647 ms, so 2147483 whole seconds.
            #[test]
            fn timeouts_at_the_postgresql_limit_are_read_and_one_past_refused() {
                for key in ["statement_timeout", "lock_timeout"] {
                    let pg = postgres(&with(&format!("{key} = 2147483")));
                    let read = if key == "statement_timeout" {
                        pg.statement_timeout
                    } else {
                        pg.lock_timeout
                    };
                    assert_eq!(read, Duration::from_secs(2_147_483), "{key} at the limit");
                    let message = refused(&with(&format!("{key} = 2147484")));
                    assert!(
                        message.contains(&format!("catalog.postgres.{key}"))
                            && message.contains("2147483"),
                        "{key}: {message}"
                    );
                }
            }

            #[test]
            fn a_one_second_connect_timeout_is_read() {
                assert_eq!(
                    postgres(&with("connect_timeout = 1")).connect_timeout,
                    Duration::from_secs(1),
                    "the shortest timeout"
                );
            }

            #[test]
            fn the_same_host_twice_is_refused() {
                let message = refused(&edited(
                    "hosts = [\"db1.example.com\"]",
                    "hosts = [\"db1.example.com\", \"DB1.example.com\"]",
                ));
                assert!(
                    message.contains("catalog.postgres.hosts") && message.contains("twice"),
                    "a DNS name in any case is one host: {message}"
                );
            }

            #[test]
            fn a_dns_label_of_63_characters_is_read_and_one_of_64_refused() {
                let label = "a".repeat(63);
                let host = format!("{label}.example.com");
                assert_eq!(
                    postgres(&host_text(&host)).hosts,
                    [host],
                    "63 is the DNS limit"
                );
                let message = refused(&host_text(&format!("a{label}.example.com")));
                assert!(message.contains("catalog.postgres.hosts"), "{message}");
            }

            #[test]
            fn a_host_name_of_more_than_253_characters_is_refused() {
                let label = "a".repeat(63);
                let at_limit = format!("{label}.{label}.{label}.{}", "a".repeat(61));
                assert_eq!(at_limit.len(), 253, "four labels");
                assert_eq!(
                    postgres(&host_text(&at_limit)).hosts,
                    std::slice::from_ref(&at_limit),
                    "253 characters is the DNS limit"
                );
                let message = refused(&host_text(&format!("a{at_limit}")));
                assert!(message.contains("catalog.postgres.hosts"), "{message}");
            }

            #[test]
            fn a_port_written_in_a_host_is_refused_with_the_port_key_named() {
                let message = refused(&host_text("db1.example.com:5432"));
                assert!(
                    message.contains("catalog.postgres.hosts")
                        && message.contains("catalog.postgres.port"),
                    "the port has its own key: {message}"
                );
            }
        }
    }

    #[test]
    fn a_missing_file_is_named() {
        let error = load(Path::new("/nonexistent/vcon-server.toml")).expect_err("missing");
        assert!(error.0.contains("/nonexistent/vcon-server.toml"), "{error}");
    }

    /// The configuration file's part of the contract
    /// (website/content/docs/stability.md): contract/config.json holds every
    /// key FULL sets, its type, whether a file must set it and its default
    /// as configuration.md states it. `scripts/contract_diff.py --kind
    /// config` compares two of these files.
    ///
    /// The snapshot is written, never edited by hand: when a key changes,
    /// [`REGENERATE`] writes it again, and the change is reviewed in the
    /// diff.
    mod contract {
        use super::*;
        use std::collections::BTreeMap;

        /// The variable that makes [`the_snapshot_is_what_the_code_reads`]
        /// write the snapshot, the one tests/cli_contract.rs reads.
        const WRITE: &str = "VCON_SERVER_WRITE_CONTRACT";

        /// The one command that writes contract/config.json again.
        const REGENERATE: &str =
            "VCON_SERVER_WRITE_CONTRACT=1 cargo test -p vcon-server --lib config::tests::contract";

        /// The snapshot, from the repository root.
        const SNAPSHOT: &str = "contract/config.json";

        /// A key every file sets.
        const ALWAYS: &str = "always";
        /// A key a file sets when it has the key's table.
        const WITH_TABLE: &str = "with its table";
        /// A key a file may leave out.
        const NO: &str = "no";

        fn root() -> std::path::PathBuf {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
        }

        /// The type of a TOML value as the snapshot names it: `string`,
        /// `integer`, `float`, `boolean`, `datetime`, `table`, and `array of
        /// <type>` for an array whose items share one type (else `array`).
        fn type_name(value: &toml::Value) -> String {
            match value {
                toml::Value::String(_) => "string".to_owned(),
                toml::Value::Integer(_) => "integer".to_owned(),
                toml::Value::Float(_) => "float".to_owned(),
                toml::Value::Boolean(_) => "boolean".to_owned(),
                toml::Value::Datetime(_) => "datetime".to_owned(),
                toml::Value::Table(_) => "table".to_owned(),
                toml::Value::Array(items) => {
                    let mut kinds = items.iter().map(type_name);
                    match kinds.next() {
                        Some(first) if kinds.all(|k| k == first) => format!("array of {first}"),
                        _ => "array".to_owned(),
                    }
                }
            }
        }

        /// `table` without the dotted `key`; a table left empty stays.
        fn without(table: &toml::Table, key: &str) -> toml::Table {
            let mut out = table.clone();
            let (head, rest) = key
                .split_once('.')
                .map_or((key, None), |(h, r)| (h, Some(r)));
            match rest {
                None => {
                    out.remove(head);
                }
                Some(rest) => {
                    if let Some(toml::Value::Table(inner)) = out.get_mut(head) {
                        *inner = without(inner, rest);
                    }
                }
            }
            out
        }

        /// Whether `table` sets the dotted `key`.
        fn has(table: &toml::Table, key: &str) -> bool {
            lookup(table, key).is_some()
        }

        /// [`ALWAYS`] when `least` sets `key`; [`WITH_TABLE`] when `full`
        /// without it does not `load` because that field is missing; else
        /// [`NO`]. A key whose removal breaks a rule between keys (a
        /// backend and its table, the two halves of a credential) is not
        /// required: a file that sets neither loads.
        fn required(
            key: &str,
            full: &toml::Table,
            least: &toml::Table,
            load: impl Fn(&str) -> Result<(), String>,
        ) -> &'static str {
            // The master key file holds the root with the file backend
            // only, and a key backend refuses it: a file may leave it out.
            if key == "master_key" {
                return NO;
            }
            if has(least, key) {
                return ALWAYS;
            }
            let text = toml::to_string(&without(full, key)).expect("a table writes as TOML");
            let leaf = key.rsplit('.').next().unwrap_or(key);
            match load(&text) {
                Err(e) if e.contains(&format!("missing field `{leaf}`")) => WITH_TABLE,
                _ => NO,
            }
        }

        /// One key as the snapshot holds it.
        struct Entry {
            key: String,
            kind: String,
            required: &'static str,
            default: Option<String>,
        }

        /// contract/config.json's text for `entries`: every object's
        /// members in name order, so one build has one text. A required key
        /// has no default.
        fn render(entries: &[Entry]) -> String {
            let keys: BTreeMap<&str, serde_json::Value> = entries
                .iter()
                .map(|e| {
                    let default = if e.required == NO {
                        e.default.clone()
                    } else {
                        None
                    };
                    let entry: BTreeMap<&str, serde_json::Value> = [
                        ("default", serde_json::json!(default)),
                        ("required", serde_json::json!(e.required)),
                        ("type", serde_json::json!(e.kind)),
                    ]
                    .into_iter()
                    .collect();
                    (e.key.as_str(), serde_json::json!(entry))
                })
                .collect();
            let mut text =
                serde_json::to_string_pretty(&serde_json::json!({ "keys": keys })).expect("JSON");
            text.push('\n');
            text
        }

        /// The message of a snapshot that is not what the code reads: the
        /// first line that differs, and the command that writes it again.
        fn stale(file: &str, now: &str) -> String {
            snapshot::stale(
                SNAPSHOT,
                "the configuration code reads",
                REGENERATE,
                file,
                now,
            )
        }

        /// The stale-snapshot message tests/cli_contract.rs gives too.
        mod snapshot {
            include!("../tests/support/contract_snapshot.rs");
        }

        /// Every key of `table`, dotted, in name order.
        fn dotted(table: &toml::Table) -> Vec<String> {
            let mut all = Vec::new();
            super::site_page::keys(table, "", &mut all);
            all.sort();
            all
        }

        fn loads(text: &str) -> Result<(), String> {
            parse(text).map(|_| ()).map_err(|e| e.0)
        }

        /// The entries of this build, from FULL, LEAST and the page's
        /// default rule.
        fn entries_now() -> Vec<Entry> {
            let full: toml::Table = FULL.parse().expect("FULL is TOML");
            let least: toml::Table = LEAST.parse().expect("LEAST is TOML");
            dotted(&full)
                .into_iter()
                .map(|key| {
                    let value = lookup(&full, &key).expect("a key of FULL");
                    let required = required(&key, &full, &least, loads);
                    let default = super::site_page::default_text(&key)
                        .unwrap_or_else(|| panic!("no default rule for {key}"));
                    Entry {
                        kind: type_name(value),
                        required,
                        default: Some(default),
                        key,
                    }
                })
                .collect()
        }

        /// The value of the dotted `key` in `table`.
        fn lookup<'a>(table: &'a toml::Table, key: &str) -> Option<&'a toml::Value> {
            let (head, rest) = key
                .split_once('.')
                .map_or((key, None), |(h, r)| (h, Some(r)));
            match (table.get(head)?, rest) {
                (value, None) => Some(value),
                (toml::Value::Table(inner), Some(rest)) => lookup(inner, rest),
                _ => None,
            }
        }

        fn snapshot_now() -> String {
            render(&entries_now())
        }

        fn snapshot_json() -> serde_json::Value {
            serde_json::from_str(&snapshot_now()).expect("the rendered snapshot is JSON")
        }

        fn table(text: &str) -> toml::Table {
            text.parse().expect("TOML")
        }

        // Success.

        #[test]
        fn the_snapshot_is_what_the_code_reads() {
            let now = snapshot_now();
            let path = root().join(SNAPSHOT);
            if std::env::var_os(WRITE).is_some() {
                std::fs::create_dir_all(path.parent().expect("a parent")).expect("contract/");
                std::fs::write(&path, &now).expect("the snapshot is written");
                return;
            }
            let file = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(file == now, "{}", stale(&file, &now));
        }

        #[test]
        fn every_key_of_the_full_file_is_in_the_snapshot() {
            let d = snapshot_json();
            let keys = d["keys"].as_object().expect("a keys object");
            assert_eq!(keys.len(), 126, "FULL sets 126 keys: {keys:?}");
            assert!(
                keys.contains_key("catalog.postgres.lock_timeout"),
                "a nested key is dotted"
            );
        }

        #[test]
        fn the_keys_of_the_least_file_are_always_required() {
            let d = snapshot_json();
            for key in ["listen", "data_dir", "tls.cert", "tls.key"] {
                assert_eq!(d["keys"][key]["required"], ALWAYS, "{key} is in LEAST");
            }
        }

        #[test]
        fn exactly_these_keys_are_required() {
            let d = snapshot_json();
            let found: BTreeMap<String, String> = d["keys"]
                .as_object()
                .expect("a keys object")
                .iter()
                .filter(|(_, v)| v["required"] != NO)
                .map(|(k, v)| (k.clone(), v["required"].as_str().expect("text").to_owned()))
                .collect();
            let expected: BTreeMap<String, String> = [
                ("audit.anchor.file", WITH_TABLE),
                ("catalog.postgres.dbname", WITH_TABLE),
                ("catalog.postgres.hosts", WITH_TABLE),
                ("catalog.postgres.user", WITH_TABLE),
                ("data_dir", ALWAYS),
                ("export.s3.region", WITH_TABLE),
                ("listen", ALWAYS),
                ("key_wrap.openbao-transit.address", WITH_TABLE),
                ("key_wrap.openbao-transit.key", WITH_TABLE),
                ("key_wrap.openbao-transit.token_file", WITH_TABLE),
                ("key_wrap.vault-transit.address", WITH_TABLE),
                ("key_wrap.vault-transit.key", WITH_TABLE),
                ("key_wrap.vault-transit.token_file", WITH_TABLE),
                ("operator.listen", WITH_TABLE),
                ("operator.tls.cert", WITH_TABLE),
                ("operator.tls.key", WITH_TABLE),
                ("storage.s3.bucket", WITH_TABLE),
                ("storage.s3.region", WITH_TABLE),
                ("tls.cert", ALWAYS),
                ("tls.key", ALWAYS),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
            assert_eq!(
                found, expected,
                "the keys a file must set, read by loading FULL without each"
            );
        }

        #[test]
        fn a_default_is_the_one_the_page_states() {
            let d = snapshot_json();
            assert_eq!(
                d["keys"]["purge_interval"]["default"], "`3600`",
                "hourly by default"
            );
            assert_eq!(
                d["keys"]["storage.objects"]["default"], "`local`",
                "local objects by default"
            );
            assert_eq!(
                d["keys"]["storage.s3.prefix"]["default"], "empty",
                "no prefix by default"
            );
        }

        #[test]
        fn types_are_read_from_the_full_file() {
            let d = snapshot_json();
            for (key, kind) in [
                ("listen", "string"),
                ("purge_interval", "integer"),
                ("keys.no_expiry", "boolean"),
                ("supported_critical", "array of string"),
                ("catalog.postgres.hosts", "array of string"),
            ] {
                assert_eq!(d["keys"][key]["type"], kind, "{key}");
            }
        }

        #[test]
        fn rendering_twice_gives_the_same_text() {
            assert_eq!(snapshot_now(), snapshot_now(), "one build has one snapshot");
        }

        #[test]
        fn the_rendered_snapshot_is_the_shape_contract_diff_reads() {
            let d = snapshot_json();
            let keys = d["keys"].as_object().expect("a keys object");
            for (key, entry) in keys {
                let members: Vec<&String> = entry.as_object().expect("an object").keys().collect();
                assert_eq!(
                    members,
                    ["default", "required", "type"],
                    "{key}: members in name order"
                );
                assert!(entry["type"].is_string(), "{key}: a type");
                assert!(
                    [ALWAYS, WITH_TABLE, NO].contains(&entry["required"].as_str().unwrap_or("")),
                    "{key}: one of the three required states"
                );
                assert!(
                    entry["default"].is_string() || entry["default"].is_null(),
                    "{key}: a default is text or null"
                );
            }
            assert!(
                snapshot_now().ends_with("}\n"),
                "the file ends with a newline"
            );
        }

        #[test]
        fn a_value_type_names_each_toml_kind() {
            let t =
                table("s = \"x\"\ni = 1\nf = 1.5\nb = true\nd = 1979-05-27\nt = {}\na = [1, 2]\n");
            for (key, kind) in [
                ("s", "string"),
                ("i", "integer"),
                ("f", "float"),
                ("b", "boolean"),
                ("d", "datetime"),
                ("t", "table"),
                ("a", "array of integer"),
            ] {
                assert_eq!(type_name(&t[key]), kind, "{key}");
            }
        }

        #[test]
        fn a_key_is_removed_from_its_nested_table() {
            let t = table("[a.b]\nc = 1\nd = 2\n");
            let left = without(&t, "a.b.c");
            assert!(!has(&left, "a.b.c"), "the key is gone");
            assert!(has(&left, "a.b.d"), "its neighbor stays");
        }

        // Failure.

        #[test]
        fn a_stale_snapshot_names_the_command_that_writes_it() {
            let message = stale("{\n  \"keys\": {}\n}\n", "{\n  \"keys\": {\"a\": 1}\n}\n");
            assert!(message.contains(REGENERATE), "names the command: {message}");
            assert!(message.contains("line 2"), "names the line: {message}");
            assert!(message.contains(SNAPSHOT), "names the file: {message}");
        }

        #[test]
        fn a_missing_snapshot_names_the_command_that_writes_it() {
            let message = stale("", "{\n}\n");
            assert!(
                message.contains("line 1"),
                "the first line differs: {message}"
            );
            assert!(
                message.contains("(none)"),
                "the file has no line: {message}"
            );
            assert!(message.contains(REGENERATE), "names the command: {message}");
        }

        #[test]
        fn a_snapshot_with_a_line_too_many_is_stale_at_that_line() {
            let message = stale("{\n}\nx\n", "{\n}\n");
            assert!(
                message.contains("line 3"),
                "the third line is extra: {message}"
            );
            assert!(
                message.contains("`x` in the file"),
                "quotes the extra line: {message}"
            );
        }

        #[test]
        fn the_stability_page_names_the_command_and_the_message() {
            let page = std::fs::read_to_string(root().join("website/content/docs/stability.md"))
                .expect("stability.md");
            assert!(page.contains(REGENERATE), "the page shows `{REGENERATE}`");
            let message = stale("", "x");
            let head = message.split(';').next().expect("a first part");
            assert!(page.contains(head), "the page names the message `{head}`");
        }

        #[test]
        fn a_key_no_default_rule_knows_has_none() {
            assert_eq!(
                super::site_page::default_text("no_such_key"),
                None,
                "a new key needs its row in the rule, and the snapshot test says so"
            );
        }

        #[test]
        fn a_key_whose_removal_is_a_missing_field_is_required_with_its_table() {
            let full = table("[t]\nneeded = 1\nfree = 2\n");
            let least = table("");
            let load = |text: &str| {
                if text.contains("needed") {
                    Ok(())
                } else {
                    Err("missing field `needed`".to_owned())
                }
            };
            assert_eq!(
                required("t.needed", &full, &least, load),
                WITH_TABLE,
                "removing it fails"
            );
            assert_eq!(
                required("t.free", &full, &least, load),
                NO,
                "removing it loads"
            );
        }

        #[test]
        fn a_key_whose_removal_breaks_another_rule_is_not_required() {
            let full = table("[t]\npair_a = 1\npair_b = 2\n");
            let refused = |_: &str| Err("`t.pair_a` needs `t.pair_b`".to_owned());
            assert_eq!(
                required("t.pair_b", &full, &table(""), refused),
                NO,
                "a rule between keys"
            );
            let other = |_: &str| Err("missing field `pair_c`".to_owned());
            assert_eq!(
                required("t.pair_b", &full, &table(""), other),
                NO,
                "another key is missing"
            );
        }

        #[test]
        fn removing_a_credential_or_the_backend_from_the_full_file_is_not_required() {
            let d = snapshot_json();
            for key in [
                "catalog.backend",
                "storage.objects",
                "storage.s3.access_key_id",
                "catalog.postgres.client_key_file",
            ] {
                assert_eq!(
                    d["keys"][key]["required"], NO,
                    "{key}: a rule between keys, not a missing field"
                );
            }
        }

        #[test]
        fn a_key_of_the_least_file_is_required_always_even_if_it_loads_without() {
            let full = table("a = 1\nb = 2\n");
            let least = table("a = 1\n");
            assert_eq!(
                required("a", &full, &least, |_| Ok(())),
                ALWAYS,
                "LEAST decides"
            );
            let missing = |_: &str| Err("missing field `b`".to_owned());
            assert_eq!(
                required("b", &full, &least, missing),
                WITH_TABLE,
                "FULL decides"
            );
        }

        #[test]
        fn a_required_key_has_no_default_in_the_snapshot() {
            let text = render(&[Entry {
                key: "listen".to_owned(),
                kind: "string".to_owned(),
                required: ALWAYS,
                default: Some("required".to_owned()),
            }]);
            let d: serde_json::Value = serde_json::from_str(&text).expect("JSON");
            assert!(d["keys"]["listen"]["default"].is_null(), "required: {text}");
        }

        #[test]
        fn a_missing_key_is_not_had() {
            let t = table("[a]\nb = 1\n");
            assert!(!has(&t, "a.c"), "no such key");
            assert!(!has(&t, "b"), "no such top-level key");
            assert!(!has(&t, "a.b.c"), "a value is not a table");
        }

        // Edge.

        #[test]
        fn operator_listen_is_required_with_its_table_though_the_page_says_none() {
            let d = snapshot_json();
            assert_eq!(
                d["keys"]["operator.listen"]["required"], WITH_TABLE,
                "RawOperator needs it"
            );
            assert!(
                d["keys"]["operator.listen"]["default"].is_null(),
                "so it has no default"
            );
        }

        #[test]
        fn keys_are_in_name_order() {
            let text = snapshot_now();
            let d: serde_json::Value = serde_json::from_str(&text).expect("JSON");
            let keys: Vec<&String> = d["keys"].as_object().expect("keys").keys().collect();
            let mut sorted = keys.clone();
            sorted.sort();
            assert_eq!(keys, sorted, "name order");
            let at = |k: &str| text.find(&format!("\"{k}\"")).expect("in the text");
            assert!(
                at("catalog.backend") < at("listen"),
                "the text is in name order too"
            );
        }

        #[test]
        fn removing_the_only_key_of_a_table_leaves_the_table() {
            let t = table("[a]\nb = 1\n");
            let left = without(&t, "a.b");
            assert!(
                matches!(left.get("a"), Some(toml::Value::Table(inner)) if inner.is_empty()),
                "{left:?}"
            );
        }

        #[test]
        fn removing_a_key_that_is_not_there_changes_nothing() {
            let t = table("a = 1\n");
            assert_eq!(without(&t, "b.c"), t, "nothing to remove");
            assert_eq!(without(&t, "a.b"), t, "a value has no keys");
        }

        #[test]
        fn an_array_of_mixed_or_no_items_is_an_array() {
            let t = table("m = [1, \"x\"]\ne = []\nn = [[1], [2]]\n");
            assert_eq!(type_name(&t["m"]), "array", "mixed items");
            assert_eq!(type_name(&t["e"]), "array", "no items");
            assert_eq!(
                type_name(&t["n"]),
                "array of array of integer",
                "nested arrays"
            );
        }

        #[test]
        fn a_key_with_a_default_of_none_keeps_that_text() {
            let d = snapshot_json();
            assert_eq!(
                d["keys"]["storage.s3.endpoint"]["default"], "none",
                "no endpoint: the AWS one"
            );
            assert_eq!(
                d["keys"]["operator.tls.cert"]["required"], WITH_TABLE,
                "with [operator.tls]"
            );
        }

        #[test]
        fn a_default_from_a_constant_is_in_backticks() {
            let d = snapshot_json();
            assert_eq!(d["keys"]["export.s3.timeout"]["required"], NO, "optional");
            assert!(
                d["keys"]["export.s3.timeout"]["default"]
                    .as_str()
                    .is_some_and(|s| s.starts_with('`')),
                "a value in backticks: {}",
                d["keys"]["export.s3.timeout"]["default"]
            );
        }

        #[test]
        fn the_full_file_without_an_optional_key_still_loads() {
            let full = table(FULL);
            let text = toml::to_string(&without(&full, "limits.timeouts.idle")).expect("TOML");
            assert_eq!(loads(&text), Ok(()), "an optional key may be left out");
            assert!(!text.contains("\nidle = "), "the key is gone: {text}");
        }
    }
}
