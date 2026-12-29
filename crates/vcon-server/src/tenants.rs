// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The registry of tenants: each one's id, name, retention period and
//! wrapped tenant key, kept in `server.sqlite` under a catalog key derived
//! from the master key, with the admin audit log beside them. Each tenant's
//! vCons live in `tenants/<id>/`, in a Store of their own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use time::OffsetDateTime;

use crate::audit::{self, Action, Actor, Entry};
#[cfg(test)]
use crate::backend::local::LocalConn;
use crate::backend::local::{LocalRegistry, LocalTenantSpace};
use crate::backend::{
    Catalogs, CommitError, Job, ObjectPlace, Registry, RegistryTx, TenantRow, TenantSpace, Upgrade,
};
use crate::clock::{Clock, from_nanos, nanos};
use crate::envelope::{self, Key, WrapLimit};
use crate::export::Metadata;
use crate::fs::Fs;
use crate::ids::TenantId;
use crate::key_wrap::blob::{BackendKind, Blob};
use crate::key_wrap::{BackendWrap, FileWrap, KeyWrap, Root, WrapError};
use crate::retention::Retention;
use crate::store::pending::{self, Writers};
use crate::store::{OpenError, Store};

#[cfg(test)]
mod backend_wrap_tests;
pub(crate) mod backup;
mod cache;
#[cfg(test)]
mod cache_tests;
pub mod checkpoint;
#[cfg(test)]
mod checkpoint_tests;
mod examine;
#[cfg(feature = "fleet")]
pub mod fleet;
pub(crate) mod key_life;
#[cfg(test)]
mod key_order_tests;
#[cfg(test)]
mod key_wrap_tests;
mod keys;
mod limits;
#[cfg(test)]
mod nesting_tests;
mod rekey;
#[cfg(test)]
mod rekey_root_tests;
mod role_cap;
#[cfg(test)]
mod schema_refusal_tests;
mod sealing;
mod sessions;
mod start;
#[cfg(test)]
mod statement_tests;
mod tenant_admin;
#[cfg(test)]
pub(crate) mod trace;
#[cfg(test)]
mod trace_tests;
mod users;

pub use backup::{Backup, BackupError, LEFT_OUT, NO_FILE_BACKUP, OpensWith, not_copied};
pub use cache::CacheBounds;
pub use examine::{KeyOrder, RegistryExamination, RotationBacklog, TenantExamination, Unexamined};
pub use key_life::{DEFAULT_EXPIRY_WARNING_DAYS, KeyLife, MAX_EXPIRY_WARNING_DAYS};
pub use keys::{KeyInfo, NewKey};
pub use rekey::rekey_master;
#[cfg(all(test, feature = "backend-tests"))]
pub(crate) use rekey::rekey_root_stopping;
pub(crate) use rekey::{MasterStep, Moved, rekey_root};
pub use sealing::SealError;
pub use sessions::{Proof, SessionError, SessionInfo, Started};
pub use tenant_admin::MemberInfo;
#[cfg(test)]
pub(crate) use tests::{Fixture, fixture};
pub use users::{Identity, MembershipInfo, UserError, UserInfo};

/// A tenant's metadata column as read: NULL is `none`, and a level this
/// build does not know is damage.
fn stored_metadata(text: Option<String>) -> Result<Metadata, TenantError> {
    match text {
        None => Ok(Metadata::None),
        Some(text) => Metadata::parse(&text).ok_or(TenantError::Io),
    }
}

/// A tenant's retention column as read: None is the server default. A
/// period that does not read back is damage, not the server default.
fn stored_retention(text: Option<String>) -> Result<Option<Retention>, TenantError> {
    text.map(|text| Retention::parse(&text).ok_or(TenantError::Io))
        .transpose()
}

/// Why a Tenants call was refused or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenantError {
    /// No tenant has the id.
    NotFound,
    /// Another tenant has the name.
    NameTaken,
    /// The name breaks the naming rule (`good_name`).
    BadName,
    /// A new key's label breaks the same rule.
    BadLabel,
    /// `Removal::Empty` was asked of a tenant that keeps versions.
    HoldsVcons,
    /// `Removal::Force` was asked of a tenant with a uuid under a legal
    /// hold.
    UnderHold,
    /// The master key is at its wrap limit and must be rotated.
    LimitReached,
    /// The audit record could not be written, so nothing was done.
    AuditFailed,
    /// The tenant's audit log is behind, or differs from, the newest
    /// server checkpoint: its catalog was put back from an older copy.
    /// The start refused it; the rest of the server serves.
    RolledBack,
    /// The tenant is being removed.
    Closing,
    /// Another transaction in the catalog database kept the tenant's lock
    /// row, so the tenant was not removed.
    Busy,
    /// Only the command line may do this: make an operator key.
    CliOnly,
    /// Scopes a key of its kind, or made by this caller, cannot hold.
    BadScopes,
    /// An expiry a new key cannot have: a number of days outside 1 to
    /// 365, days and no expiry asked together, or no expiry where the
    /// configuration refuses it (`keys.no_expiry`).
    BadExpiry,
    /// A change to a tenant's settings that the list of settings refuses.
    BadSetting(crate::settings::SettingError),
    /// A change to a tenant's own limits that their bounds refuse. A stored
    /// row the server cannot read is `Io`.
    BadLimit(crate::limits::BadLimit),
    /// server.sqlite was made under another master key.
    WrongKey,
    /// A copy of the registry into a local file was asked of a registry
    /// kept in PostgreSQL, which is backed up with the database's own
    /// tools (`pg_dump`).
    NoFileBackup,
    /// The tenant's catalog is at this schema version, which this build
    /// does not know: a newer build upgraded it.
    UnknownSchema(i64),
    Io,
}

/// Why the registry did not open: the key it was made under, or the step
/// that failed, on which file, with the error underneath as its source, so
/// a failure says its cause.
#[derive(Debug)]
#[non_exhaustive]
pub enum RegistryError {
    /// server.sqlite was made under another master key.
    WrongKey,
    /// `step` failed on `path`.
    Failed {
        /// What was being done.
        step: OpenStep,
        /// The file or directory it was done to.
        path: PathBuf,
        /// The error underneath.
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// Start-up recovery failed.
    Recovery(TenantError),
    /// The registry in the catalog database was made under another master
    /// key.
    WrongDatabaseKey,
    /// The registry in the catalog database could not be opened, and why.
    Database(String),
    /// The registry's root key is wrapped by a key backend, of the kind
    /// its `key-wrap` blob names (None when the blob does not name one this
    /// build knows), where the second names it is kept, and the master key
    /// file was given to open it.
    RootWrapped(Option<BackendKind>, &'static str),
    /// The registry's root key, kept where the second names, could not be
    /// unwrapped by the key backend, or a new one wrapped.
    KeyBackend(&'static str, WrapError),
    /// A key backend is to hold the root, but server.sqlite is there with
    /// no registry.key: this is a copy made without that file, or the
    /// registry is still under the master key file. Without the root
    /// nothing can tell which.
    NoRoot,
}

/// What a start says when the catalog database names another master key.
/// The file of a data directory that holds the registry root's `key-wrap`
/// blob when a key backend wraps the root. With the master key file as the
/// root there is none.
pub(crate) const ROOT_FILE: &str = "registry.key";

/// How long a removal leaves the registry to others before it tries again
/// for a tenant that is busy.
const REMOVAL_PAUSE: std::time::Duration = std::time::Duration::from_millis(100);

pub(crate) const WRONG_DATABASE_KEY: &str = "the master key is not the one the registry in the \
                                             catalog database was made under";

/// A step of opening the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenStep {
    /// Deriving server.sqlite's key from the master key.
    CatalogKey,
    /// Opening, or making, server.sqlite.
    OpenCatalog,
    /// Making the tenants/ directory.
    MakeTenantsDir,
    /// Syncing the data directory.
    SyncDataDir,
    /// Reading the registry root's `key-wrap` blob, registry.key.
    RootKey,
}

impl RegistryError {
    pub(crate) fn failed(
        step: OpenStep,
        path: PathBuf,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> RegistryError {
        RegistryError::Failed {
            step,
            path,
            source: Box::new(source),
        }
    }
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegistryError::WrongKey => {
                f.write_str("the master key is not the one server.sqlite was made under")
            }
            RegistryError::Failed { step, path, .. } => {
                let doing = match step {
                    OpenStep::CatalogKey => "the catalog key for",
                    OpenStep::OpenCatalog => "opening",
                    OpenStep::MakeTenantsDir => "making",
                    OpenStep::SyncDataDir => "syncing",
                    OpenStep::RootKey => "reading",
                };
                write!(f, "{doing} {} failed", path.display())
            }
            RegistryError::Recovery(e) => write!(f, "start-up recovery failed: {e:?}"),
            RegistryError::WrongDatabaseKey => f.write_str(WRONG_DATABASE_KEY),
            RegistryError::Database(why) => write!(
                f,
                "the registry in the PostgreSQL database cannot be opened: {why}"
            ),
            RegistryError::RootWrapped(Some(kind), place) => write!(
                f,
                "the registry's root key is wrapped by the key backend {kind} ({place}), not \
                 by the master key file"
            ),
            RegistryError::RootWrapped(None, place) => write!(
                f,
                "the registry's root key is wrapped by a key backend this build does not know \
                 ({place}), not by the master key file"
            ),
            RegistryError::KeyBackend(place, e) => {
                write!(f, "the registry's root key ({place}): {e}")
            }
            RegistryError::NoRoot => write!(
                f,
                "{ROOT_FILE} is missing: it holds the root key as the key backend wrapped it, \
                 and server.sqlite does not open without it. If this directory is a copy (the \
                 backup command of releases 0.6.2 to 0.6.4 left the file out), copy {ROOT_FILE} \
                 into it from the data directory it was made of. If its root key was never \
                 moved to the key backend, move it: run vcon-server rekey master --to-backend \
                 with key_wrap.backend = \"file\" and master_key, then set key_wrap.backend"
            ),
        }
    }
}

impl std::error::Error for RegistryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            RegistryError::Failed { source, .. } => Some(source.as_ref()),
            RegistryError::KeyBackend(_, e) => e.source(),
            RegistryError::WrongKey
            | RegistryError::Recovery(_)
            | RegistryError::WrongDatabaseKey
            | RegistryError::Database(_)
            | RegistryError::RootWrapped(..)
            | RegistryError::NoRoot => None,
        }
    }
}

/// `error` and each error under it, as their Displays joined by ": ", for
/// a report that gives the whole cause.
pub(crate) fn with_causes(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut under = error.source();
    while let Some(cause) = under {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        under = cause.source();
    }
    text
}

/// The backend of `root` for the registry in `dir` or `catalogs`. With
/// the master key file, a registry whose root a key backend wraps is
/// refused, naming the backend, before anything is opened or made. With a
/// key backend, the root is unwrapped from where the registry keeps it; a
/// new data directory, with no server.sqlite yet, gets a new root, kept in
/// registry.key, synced, before server.sqlite is made.
fn root_wrap(
    dir: &Path,
    root: Root,
    catalogs: &Catalogs,
) -> Result<Box<dyn KeyWrap>, RegistryError> {
    let backend = match root {
        Root::File(master) => {
            refuse_wrapped_root(dir, catalogs)?;
            return Ok(Box::new(FileWrap::new(master)));
        }
        Root::Transit(transit) => *transit,
    };
    if let Some((blob, place)) = stored_root(dir, catalogs)? {
        let wrap =
            BackendWrap::open(backend, &blob).map_err(|e| RegistryError::KeyBackend(place, e))?;
        return Ok(Box::new(wrap));
    }
    if !matches!(catalogs, Catalogs::Local) || dir.join("server.sqlite").exists() {
        return Err(RegistryError::NoRoot);
    }
    let (wrap, blob) =
        BackendWrap::create(backend).map_err(|e| RegistryError::KeyBackend(ROOT_FILE, e))?;
    crate::backend::local::write_root(dir, &blob)
        .map_err(|e| RegistryError::failed(OpenStep::RootKey, dir.join(ROOT_FILE), e))?;
    Ok(Box::new(wrap))
}

/// Refuses a registry whose root a key backend wraps, naming the backend
/// and where the root is kept: the master key file does not open it.
pub(crate) fn refuse_wrapped_root(dir: &Path, catalogs: &Catalogs) -> Result<(), RegistryError> {
    match stored_root(dir, catalogs)? {
        Some((blob, place)) => {
            let kind = Blob::decode(&blob).ok().map(|b| b.reference().kind());
            Err(RegistryError::RootWrapped(kind, place))
        }
        None => Ok(()),
    }
}

/// The bytes of the root file `name` in the data directory `dir`
/// (registry.key, or the one a move writes before it), None when there is
/// none. A file that other users may read or change is refused, as every
/// file the server's keys depend on is (secret_file.rs): what it holds is
/// wrapped, but it is one of the two things that open the data.
pub(crate) fn read_root(dir: &Path, name: &str) -> Result<Option<Vec<u8>>, RegistryError> {
    use crate::secret_file::{self, Problem};
    let path = dir.join(name);
    let read = secret_file::check_open(&path)
        .map_err(|problem| match problem {
            Problem::Io(e) => e,
            Problem::Refused(refusal) => {
                std::io::Error::other(secret_file::describe(name, &path, refusal))
            }
        })
        .and_then(|mut file| {
            let mut blob = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut blob).map(|_| blob)
        });
    match read {
        Ok(blob) => Ok(Some(blob)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(RegistryError::failed(OpenStep::RootKey, path, e)),
    }
}

/// The registry root's `key-wrap` blob and where it is kept, when a key
/// backend wraps the root: registry.key in `dir` for a local registry,
/// the row of `vcon.registry_key` in the database. A file that is there is
/// a blob, even an empty one.
fn stored_root(
    dir: &Path,
    catalogs: &Catalogs,
) -> Result<Option<(Vec<u8>, &'static str)>, RegistryError> {
    match catalogs {
        Catalogs::Local => Ok(read_root(dir, ROOT_FILE)?.map(|blob| (blob, ROOT_FILE))),
        #[cfg(feature = "postgres")]
        Catalogs::Postgres(database) => Ok(crate::backend::postgres::wrapped_root(database)?
            .map(|blob| (blob, "vcon.registry_key"))),
    }
}

/// Every caller but the two that report it sees what TenantError can say.
impl From<RegistryError> for TenantError {
    fn from(e: RegistryError) -> TenantError {
        match e {
            RegistryError::WrongKey
            | RegistryError::WrongDatabaseKey
            | RegistryError::RootWrapped(..)
            | RegistryError::NoRoot => TenantError::WrongKey,
            RegistryError::Failed { .. }
            | RegistryError::Database(_)
            | RegistryError::KeyBackend(..) => TenantError::Io,
            RegistryError::Recovery(e) => e,
        }
    }
}

/// Why a tenant's Store could not be had: the registry refused, its
/// catalog does not open under its key, or this process may not use one of
/// its files. Only `check` and `serve`'s start-up check tell these apart;
/// every other caller sees `TenantError` (`From` below).
#[derive(Debug)]
pub enum OpenFailure {
    Refused(TenantError),
    WrongKey,
    Access {
        path: PathBuf,
        error: std::io::Error,
    },
    /// The catalog did not open, and the error that says why.
    Catalog(Box<dyn std::error::Error + Send + Sync>),
}

/// The most characters of a cause `check`, `serve` and a command show,
/// after its first line is taken: SQLite's error for a catalog can quote
/// the whole schema, about 2 KB on many lines.
pub const CAUSE_LIMIT: usize = 200;

/// What a cut cause ends with.
pub const CUT_MARKER: &str = " (cut; the whole error is in the server's debug log)";

impl OpenFailure {
    /// What `check` and `serve` print as the cause of a catalog that did
    /// not open: the system's error, the schema version, or the catalog's
    /// error with each error under it. None for a key that does not open
    /// it (a key problem, reported as that) and for a refusal with no
    /// cause known.
    pub fn cause(&self) -> Option<String> {
        match self {
            OpenFailure::Access { error, .. } => Some(error.to_string()),
            OpenFailure::Refused(TenantError::UnknownSchema(version)) => {
                Some(crate::store::schema_refusal(*version))
            }
            OpenFailure::Catalog(cause) => {
                let whole = with_causes(cause.as_ref());
                tracing::debug!(error = %whole, "a tenant's catalog did not open");
                Some(bounded(&whole))
            }
            OpenFailure::WrongKey | OpenFailure::Refused(_) => None,
        }
    }
}

/// `text`'s first line, at most CAUSE_LIMIT characters; CUT_MARKER after
/// it when anything was left out.
fn bounded(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let shown: String = line.chars().take(CAUSE_LIMIT).collect();
    if shown.len() == text.len() {
        shown
    } else {
        shown + CUT_MARKER
    }
}

impl From<OpenFailure> for TenantError {
    fn from(f: OpenFailure) -> TenantError {
        match f {
            OpenFailure::Refused(e) => e,
            OpenFailure::WrongKey | OpenFailure::Access { .. } | OpenFailure::Catalog(_) => {
                TenantError::Io
            }
        }
    }
}

impl From<TenantError> for OpenFailure {
    fn from(e: TenantError) -> OpenFailure {
        OpenFailure::Refused(e)
    }
}

impl From<OpenError> for OpenFailure {
    fn from(e: OpenError) -> OpenFailure {
        match e {
            OpenError::WrongKey => OpenFailure::WrongKey,
            OpenError::Access { path, error } => OpenFailure::Access { path, error },
            OpenError::UnknownSchema(version) => {
                OpenFailure::Refused(TenantError::UnknownSchema(version))
            }
            OpenError::Catalog(cause) => OpenFailure::Catalog(cause),
            OpenError::Store(_) => OpenFailure::Refused(TenantError::Io),
        }
    }
}

/// A tenant as `list` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantInfo {
    pub id: TenantId,
    pub name: String,
    /// The tenant's own retention period, if it set one.
    pub retention: Option<Retention>,
    /// Which clear columns its Parquet files carry.
    pub metadata: Metadata,
    pub created_at: OffsetDateTime,
}

impl TenantInfo {
    /// The tenant as the admin API and the command line show it: id, name,
    /// its own retention period, null for the server default, and its
    /// metadata level.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id.to_string(),
            "name": self.name,
            "retention": self.retention.map(|r| r.to_string()),
            "metadata": self.metadata.as_str(),
        })
    }

    /// How long the tenant's vCons are kept: its own period, else the
    /// server's `default`.
    pub fn kept_for(&self, default: Retention) -> Retention {
        kept_for(self.retention, default)
    }
}

/// How long a tenant's vCons are kept: its own period `own`, else the
/// server's `default`. The one rule the sweep, `check` and TenantInfo use.
pub(crate) fn kept_for(own: Option<Retention>, default: Retention) -> Retention {
    own.unwrap_or(default)
}

/// How far `remove` may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Only a tenant that keeps no version.
    Empty,
    /// Its vCons too, unless a uuid is under a legal hold.
    Force,
    /// Even held vCons; only from the command line, with the server stopped.
    ForceOverridingHolds,
}

/// A tenant's Store as the registry holds it.
enum Slot {
    Open {
        store: Arc<Store>,
        /// When the Store was opened, so its tenant key unwrapped.
        unwrapped_at: OffsetDateTime,
        /// When a request last took the Store; None while only background
        /// jobs have, which is no use ([`Tenants::for_job`]).
        last_used: Option<OffsetDateTime>,
        /// Whether the Store's start-up recovery has yet to run
        /// ([`Tenants::recover_store`]).
        recovery_due: bool,
    },
    /// Being removed: no new handle is handed out.
    Closing,
}

/// Who takes a tenant's Store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taker {
    /// A request, or a command: a use of the tenant.
    Request,
    /// A background job: none.
    Job,
}

/// A tenant marked closing ([`Tenants::begin_removal`]) and its Store, if a
/// request had opened it, while the handles given out before are dropped.
/// Handles are plain `Arc`s, so the wait watches the count; requests are
/// short and removal is rare.
pub struct Draining {
    id: TenantId,
    store: Option<Arc<Store>>,
}

impl Draining {
    /// Whether every handle given out before has been dropped. No new one
    /// is handed out, so once true it stays true.
    #[must_use]
    pub fn drained(&self) -> bool {
        self.store
            .as_ref()
            .is_none_or(|store| Arc::strong_count(store) == 1)
    }

    /// The tenant's Store, now held only here, once every handle is
    /// dropped; `None` if no request had opened it.
    fn wait(self) -> Option<Store> {
        let mut store = self.store?;
        loop {
            match Arc::try_unwrap(store) {
                Ok(store) => return Some(store),
                Err(shared) => {
                    store = shared;
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        }
    }
}

/// Logs a catalog at a schema version this build does not know, for the
/// callers of `store` and `for_job`, who see only the TenantError. The
/// version only, as the other open failures log no tenant: `check` names
/// the tenant.
fn note_unknown_schema(error: Option<&TenantError>) {
    if let Some(TenantError::UnknownSchema(version)) = error {
        tracing::warn!(
            schema_version = version,
            "a tenant's catalog is at a schema version this build does not know; vcon-server check names the tenant"
        );
    }
}

/// The admin record of a removal of `id` by `who`, with its status.
fn removal_entry(who: Actor, id: TenantId) -> impl Fn(u16) -> Entry {
    move |status| Entry {
        actor: who,
        action: Action::TenantRemove,
        target: Some(id.to_string()),
        version: None,
        status,
    }
}

/// What a pass of [`Tenants::close_idle`] closed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Closed {
    /// Stores closed, their keys dropped.
    pub closed: usize,
    /// Of those, the ones whose last commits did not all become durable
    /// (a sync failed); each is logged as a catalog error.
    pub failed: usize,
}

/// The registry of tenants.
pub struct Tenants {
    /// Where each tenant's catalog and objects are kept.
    space: Box<dyn TenantSpace>,
    /// What holds the root server.sqlite's key is derived from, and wraps
    /// and unwraps each tenant key.
    wrap: Arc<dyn KeyWrap>,
    registry: Box<dyn Registry>,
    /// Each tenant's Store, once a request has opened it.
    stores: Mutex<HashMap<TenantId, Slot>>,
    /// The tenants the start found behind, or different from, the newest
    /// server checkpoint, or could not read, and how each stands: their
    /// requests are refused until a start finds them whole, or, for one
    /// the start could not read, until an open reads it and finds it whole.
    refused: Mutex<HashMap<TenantId, crate::audit::server::Standing>>,
    /// The recovery its Stores are opened with, and who else that
    /// recovery assumes may be writing; none for a process opened beside
    /// a server, whose recovery would take the server's work under way
    /// for a crash's leftovers.
    recovery: Option<Writers>,
    /// When that recovery runs.
    recover_stores: Mutex<start::RecoverStores>,
    fs: Arc<dyn Fs>,
    clock: Arc<dyn Clock>,
    /// Whether a key may be made with no expiry (`keys.no_expiry`).
    no_expiry: std::sync::atomic::AtomicBool,
    /// How many days before its expiry a key is warned of and counted
    /// (`keys.expiry_warning_days`).
    expiry_warning_days: std::sync::atomic::AtomicU32,
    /// How many tenant keys `key_order` unwraps at once
    /// (`key_wrap.start_parallel`).
    start_parallel: std::sync::atomic::AtomicUsize,
    /// The closed tenants whose log needs no checkpoint until their
    /// catalog changes ([`Tenants::checkpoint_tick`]).
    settled: Mutex<HashMap<TenantId, checkpoint::Settled>>,
    /// How long a Store may stay open unused and how many may be open
    /// (`key_wrap.idle_close_after`, `key_wrap.max_open_tenants`).
    bounds: Mutex<CacheBounds>,
    /// Each tenant's own limits, read from the registry on first use and
    /// shared by every listener's requests.
    limits: std::sync::OnceLock<Arc<crate::limits::Table>>,
    /// The process's metrics, shared by every listener's requests.
    metrics: crate::metrics::Metrics,
    #[cfg(test)]
    hooks: tests::Hooks,
}

impl Tenants {
    /// Opens `<dir>/server.sqlite` under the master key's catalog key,
    /// making it if new, and removes any tenant directory a crash left
    /// without its row.
    pub fn open(
        dir: &Path,
        root: impl Into<Root>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
    ) -> Result<Tenants, RegistryError> {
        Tenants::open_in(dir, root, fs, clock, ObjectPlace::Local, &Catalogs::Local)
    }

    /// Opens the registry as `open` does, with each tenant's objects kept
    /// in `objects` and the registry and the tenants' catalogs kept in
    /// `catalogs`: in `dir`, or in a database, where start-up recovery
    /// removes the catalog rows and the bucket's objects of a tenant with
    /// no row. It recovers without a look at how the registry and the
    /// catalogs stand, so it is for data made by the caller: a server and a
    /// command open with [`Tenants::open_unrecovered_in`].
    pub(crate) fn open_in(
        dir: &Path,
        root: impl Into<Root>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
        objects: ObjectPlace,
        catalogs: &Catalogs,
    ) -> Result<Tenants, RegistryError> {
        let registry = Tenants::opened(
            dir,
            root_wrap(dir, root.into(), catalogs)?,
            fs,
            clock,
            false,
            objects,
            catalogs,
        )?;
        // A process that opens the registry this way holds the data
        // directory alone, or the database alone as a command alone does;
        // a server on a database shares it with the other servers, whose
        // work under way its recovery keeps.
        registry
            .recover(catalogs.writers())
            .map_err(RegistryError::Recovery)?;
        Ok(registry)
    }

    /// Opens the registry as a command running beside a server does:
    /// without start-up recovery, here or in any Store it opens, which
    /// would take the server's creates and writes in progress for a
    /// crash's leftovers.
    pub fn open_beside(
        dir: &Path,
        root: impl Into<Root>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
    ) -> Result<Tenants, RegistryError> {
        Tenants::opened(
            dir,
            root_wrap(dir, root.into(), &Catalogs::Local)?,
            fs,
            clock,
            true,
            ObjectPlace::Local,
            &Catalogs::Local,
        )
    }

    /// Opens the registry as `open_beside` does, with each tenant's objects
    /// kept in `objects` and the catalogs in `catalogs`.
    pub(crate) fn open_beside_in(
        dir: &Path,
        root: impl Into<Root>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
        objects: ObjectPlace,
        catalogs: &Catalogs,
    ) -> Result<Tenants, RegistryError> {
        Tenants::opened(
            dir,
            root_wrap(dir, root.into(), catalogs)?,
            fs,
            clock,
            true,
            objects,
            catalogs,
        )
    }

    /// Opens the registry as `open_beside_in` does, for `check`: a catalog
    /// in `dir` of an older schema, server.sqlite or a tenant's, is
    /// refused as it is opened ([`Upgrade::Refuse`]) and left as
    /// it was, so an older build still opens it. A database's schema is
    /// never migrated by opening it.
    pub(crate) fn open_to_check_in(
        dir: &Path,
        root: impl Into<Root>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
        objects: ObjectPlace,
        catalogs: &Catalogs,
    ) -> Result<Tenants, RegistryError> {
        Tenants::opened_as(
            dir,
            root_wrap(dir, root.into(), catalogs)?.into(),
            fs,
            clock,
            true,
            objects,
            catalogs,
            Upgrade::Refuse,
        )
    }

    /// The one opener: the registry and the tenants' space of `catalogs`,
    /// the files of `dir` or the rows of a database, behind the same
    /// `Tenants`.
    fn opened(
        dir: &Path,
        wrap: Box<dyn KeyWrap>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
        beside: bool,
        objects: ObjectPlace,
        catalogs: &Catalogs,
    ) -> Result<Tenants, RegistryError> {
        Tenants::opened_as(
            dir,
            wrap.into(),
            fs,
            clock,
            beside,
            objects,
            catalogs,
            Upgrade::Migrate,
        )
    }

    /// `opened`, with each local catalog of an older schema migrated or
    /// refused as `upgrade` says.
    #[expect(
        clippy::too_many_arguments,
        reason = "each is a separate choice of the opener"
    )]
    fn opened_as(
        dir: &Path,
        wrap: Arc<dyn KeyWrap>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
        beside: bool,
        objects: ObjectPlace,
        catalogs: &Catalogs,
        upgrade: Upgrade,
    ) -> Result<Tenants, RegistryError> {
        let catalog_key = envelope::catalog_key(wrap.root()).map_err(|e| {
            RegistryError::failed(OpenStep::CatalogKey, dir.join("server.sqlite"), e)
        })?;
        let (registry, space): crate::backend::Backends = match catalogs {
            Catalogs::Local => (
                Box::new(LocalRegistry::open_as(dir, catalog_key, upgrade)?),
                Box::new(LocalTenantSpace::open_as(
                    dir,
                    fs.clone(),
                    objects,
                    upgrade,
                )?),
            ),
            #[cfg(feature = "postgres")]
            Catalogs::Postgres(database) => {
                crate::backend::postgres::open(database, &catalog_key, objects, fs.clone())?
            }
        };
        let recovery = (!beside).then(|| catalogs.writers());
        Ok(Tenants::with_backends(
            registry, space, wrap, fs, clock, recovery,
        ))
    }

    /// The registry over the given backends, opened as `open_beside` opens
    /// one when `recovery` is none, else without its start-up recovery
    /// yet, which assumes the writers `recovery` names.
    pub(crate) fn with_backends(
        registry: Box<dyn Registry>,
        space: Box<dyn TenantSpace>,
        wrap: Arc<dyn KeyWrap>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
        recovery: Option<Writers>,
    ) -> Tenants {
        Tenants {
            space,
            wrap,
            registry,
            stores: Mutex::new(HashMap::new()),
            refused: Mutex::new(HashMap::new()),
            settled: Mutex::new(HashMap::new()),
            recovery,
            recover_stores: Mutex::new(start::RecoverStores::Served),
            fs,
            clock,
            no_expiry: std::sync::atomic::AtomicBool::new(true),
            expiry_warning_days: std::sync::atomic::AtomicU32::new(
                key_life::DEFAULT_EXPIRY_WARNING_DAYS,
            ),
            start_parallel: std::sync::atomic::AtomicUsize::new(8),
            bounds: Mutex::new(CacheBounds::default()),
            limits: std::sync::OnceLock::new(),
            metrics: crate::metrics::Metrics::default(),
            #[cfg(test)]
            hooks: tests::Hooks::default(),
        }
    }

    /// Runs `hook` once in the next create, between its space and the
    /// transaction that adds its row: where another server's recovery
    /// would find the create under way.
    #[cfg(all(test, feature = "postgres", feature = "backend-tests"))]
    pub(crate) fn between_create(&self, hook: tests::CreateHook) {
        *self.hooks.between.lock().expect("hook") = Some(hook);
    }

    /// Runs `hook` once in the next removal, after the tenant is drained
    /// here and what it keeps is counted: where a write on another server
    /// would land.
    #[cfg(all(test, feature = "postgres", feature = "backend-tests"))]
    pub(crate) fn between_removal(&self, hook: tests::CreateHook) {
        *self.hooks.counted.lock().expect("hook") = Some(hook);
    }

    /// Every later removal tries for `patience` when the tenant is busy.
    #[cfg(all(test, feature = "postgres", feature = "backend-tests"))]
    pub(crate) fn remove_within(&self, patience: std::time::Duration) {
        *self.hooks.removal_patience.lock().expect("hook") = Some(patience);
    }

    /// Takes or renews the lease of `job` for `ttl` ([`Registry::lead`]):
    /// true when this process holds it now. The catalogs' clock decides,
    /// never this process's.
    pub(crate) fn lead(&self, job: Job, ttl: std::time::Duration) -> Result<bool, TenantError> {
        self.registry.lead(job, ttl)
    }

    /// Whether this process may work on the catalogs
    /// ([`Registry::keep_lock`]).
    pub(crate) fn keep_lock(&self) -> bool {
        self.registry.keep_lock()
    }

    /// Finds out whether it still may ([`Registry::probe_lock`]).
    pub(crate) fn probe_lock(&self) {
        self.registry.probe_lock();
    }

    /// How many times it lost that right ([`Registry::lock_losses`]).
    pub(crate) fn lock_losses(&self) -> Option<u64> {
        self.registry.lock_losses()
    }

    /// Gives up the lease of `job` when this process holds it
    /// ([`Registry::step_down`]).
    pub(crate) fn step_down(&self, job: Job) -> Result<(), TenantError> {
        self.registry.step_down(job)
    }

    /// The recovery a running server repeats at each of its sweeps
    /// (design 7.4): the registry's, then each tenant's Store's, all with
    /// other writers possibly at work, since this process writes while it
    /// runs and other servers may too. A tenant whose Store cannot be
    /// opened or recovered, such as one being removed, is counted and left
    /// for the next sweep; the answer is how many were.
    pub(crate) fn recover_all(&self) -> Result<u64, TenantError> {
        self.recover(Writers::Maybe)?;
        let mut failed = 0;
        for id in self.ids()? {
            let recovered = self.for_job(id, |store| store.recover(Writers::Maybe));
            if !matches!(recovered, Ok(Ok(_))) {
                failed += 1;
            }
        }
        Ok(failed)
    }

    /// The registry's clock in `tx` ([`RegistryTx::clock_now`]), `host`
    /// being this process's.
    fn registry_now(&self, tx: &mut dyn RegistryTx, host: i64) -> Result<i64, TenantError> {
        let now = tx.clock_now(host)?;
        #[cfg(test)]
        let now = {
            let mut steps = self.hooks.clock_steps.lock().expect("hook");
            if steps.is_empty() {
                now
            } else {
                now + steps.remove(0)
            }
        };
        Ok(now)
    }

    /// The time in `tx` by the registry's clock: what the transaction
    /// writes as a time another server judges, and judges such a time by.
    /// On a database it is the database's clock, so the host clocks of
    /// the servers on it do not matter; on a data directory, this
    /// process's.
    pub(crate) fn now_in(&self, tx: &mut dyn RegistryTx) -> Result<i64, TenantError> {
        self.registry_now(tx, nanos(self.clock.now()))
    }

    /// Removes each tenant space with no row: a create cut off before its
    /// commit. A name that is not a tenant id is not ours and is left
    /// alone. A removal a crash undoes is made again at the next start, so
    /// none is synced.
    ///
    /// With other writers possibly at work (`writers`), a space whose
    /// create is under way (store/pending.rs) is kept, by the order that
    /// keeps a write's object: a creating row no create can still be under
    /// way for is deleted first, so that create's last transaction refuses
    /// to add its row; the spaces are listed next, and the rows read after:
    /// a create adds its creating row before it makes its space, so every
    /// space listed has its creating row or its tenant's row in that read.
    pub(crate) fn recover(&self, writers: Writers) -> Result<(), TenantError> {
        let host = nanos(self.clock.now());
        let now = {
            let mut tx = self.registry.immediate()?;
            let now = self.registry_now(tx.as_mut(), host)?;
            for (id, started_at) in tx.creating()? {
                if !pending::under_way(writers, started_at, now) {
                    tx.drop_creating(id)?;
                }
            }
            commit(tx)?;
            now
        };
        let present = self.space.present()?;
        let (tenants, creating) = {
            let mut tx = self.registry.snapshot()?;
            let tenants: std::collections::HashSet<TenantId> =
                tx.tenants()?.into_iter().map(|row| row.id).collect();
            let creating: std::collections::HashSet<TenantId> = tx
                .creating()?
                .into_iter()
                .filter(|(_, started_at)| pending::under_way(writers, *started_at, now))
                .map(|(id, _)| id)
                .collect();
            (tenants, creating)
        };
        for id in present {
            if pending::leftover(tenants.contains(&id), false, creating.contains(&id)) {
                self.space.remove(id)?;
            }
        }
        Ok(())
    }

    /// Makes a tenant: a new tenant key wrapped by the key-wrapping backend, the
    /// tenant's directory and catalog, and then its row. A create that
    /// fails after making its directory removes it if it can; any directory
    /// left without a row, by a crash or a failed removal, goes at the next
    /// start.
    pub fn create(
        &self,
        who: Actor,
        name: &str,
        retention: Option<Retention>,
    ) -> Result<TenantId, TenantError> {
        let id = TenantId::generate();
        let entry = |status, target: Option<TenantId>| Entry {
            actor: who,
            action: Action::TenantCreate,
            target: target.map(|t| t.to_string()),
            version: None,
            status,
        };
        let master_id = self.wrap.key_id();
        {
            let mut tx = self.registry.immediate()?;
            let mut wraps = 0;
            let refused = if !good_name(name) {
                Some((422, TenantError::BadName))
            } else if tx.name_taken(name)? {
                Some((409, TenantError::NameTaken))
            } else {
                wraps = tx.master_wraps(master_id)?;
                (envelope::wrap_limit(wraps) == WrapLimit::Refuse)
                    .then_some((503, TenantError::LimitReached))
            };
            if let Some((status, error)) = refused {
                self.record(&mut tx, &entry(status, None))?;
                commit(tx)?;
                return Err(error);
            }
            // The wrap is counted before it is made, so every wrap is
            // counted once whether this create wins or loses.
            let now = self.now_in(tx.as_mut())?;
            tx.add_master_wrap(master_id, now)?;
            // Before the space is made: until the row, recovery on another
            // server keeps the space of a create under way.
            tx.add_creating(id, now)?;
            commit(tx)?;
            envelope::warn_on_crossing(envelope::WrapKey::Master, master_id, wraps, wraps + 1);
        }

        let tenant_key = Key::generate().map_err(|_| TenantError::Io)?;
        let key_id = tenant_key.id();
        let wrapped = self.wrap.wrap(id, &tenant_key).map_err(io)?;
        // The directory and its catalog are made before the row, and made
        // durable: the directory's entry in `tenants/` by syncing it. Any
        // step that fails once the directory may exist removes it.
        let unknown = std::cell::Cell::new(false);
        let made = (|| {
            self.space
                .make(id, tenant_key, self.clock.clone())
                .map_err(|_| TenantError::Io)?;
            #[cfg(test)]
            {
                let hook = self.hooks.between.lock().expect("hook").take();
                if let Some(hook) = hook {
                    hook(self);
                }
            }

            let mut tx = self.registry.immediate()?;
            if !tx.drop_creating(id)? {
                // Recovery took this create for a leftover, and its space
                // is removed or going: no row may name it.
                return Err(TenantError::Io);
            }
            if tx.name_taken(name)? {
                // A refusal's record commits.
                self.record(&mut tx, &entry(409, None))?;
                commit(tx)?;
                return Err(TenantError::NameTaken);
            }
            let now = self.now_in(tx.as_mut())?;
            tx.insert_tenant(&TenantRow {
                id,
                name: name.to_owned(),
                retention: retention.map(|r| r.to_string()),
                metadata: None,
                role_cap: None,
                created_at: now,
                tenant_key_id: key_id,
                wrapped: wrapped.key.clone(),
                pending: None,
                key_since: now,
                kek: wrapped.kek.clone(),
                pending_kek: None,
            })?;
            self.record(&mut tx, &entry(201, Some(id)))?;
            tx.commit().map_err(|e| {
                unknown.set(e == CommitError::Unknown);
                TenantError::Io
            })?;
            Ok(id)
        })();
        // After a commit whose outcome is unknown the directory stays: the
        // row may be kept, and a row without its directory is a tenant
        // that cannot open, while a directory without a row is removed at
        // the next start.
        if made.is_err() && !unknown.get() {
            let _ = self.space.remove(id);
            // The creating row goes after the space, so recovery never
            // finds the space without it; a row left here is a leftover
            // that recovery drops once its lease passes.
            let begun = self.registry.immediate();
            if let Ok(mut tx) = begun
                && tx.drop_creating(id).is_ok()
            {
                let _ = tx.commit();
            }
        }
        made
    }

    /// Every tenant, by name.
    pub fn list(&self, who: Actor) -> Result<Vec<TenantInfo>, TenantError> {
        let mut tx = self.registry.immediate()?;
        let tenants = tx
            .tenants()?
            .into_iter()
            .map(|row| {
                Ok(TenantInfo {
                    id: row.id,
                    name: row.name,
                    retention: stored_retention(row.retention)?,
                    metadata: stored_metadata(row.metadata)?,
                    created_at: from_nanos(row.created_at).ok_or(TenantError::Io)?,
                })
            })
            .collect::<Result<Vec<_>, TenantError>>()?;
        let entry = Entry {
            actor: who,
            action: Action::TenantList,
            target: None,
            version: None,
            status: 200,
        };
        self.record(&mut tx, &entry)?;
        commit(tx)?;
        Ok(tenants)
    }

    /// Sets the tenant's retention period, or with None returns it to the
    /// server default.
    pub fn set_retention(
        &self,
        who: Actor,
        id: TenantId,
        retention: Option<Retention>,
    ) -> Result<(), TenantError> {
        let entry = |action, status| Entry {
            actor: who,
            action,
            target: Some(id.to_string()),
            version: None,
            status,
        };
        let closing = matches!(self.stores().get(&id), Some(Slot::Closing));
        {
            let mut tx = self.registry.immediate()?;
            let text = retention.map(|r| r.to_string());
            let refused = if closing {
                Some((503, TenantError::Closing))
            } else if !tx.set_retention(id, text.as_deref())? {
                Some((404, TenantError::NotFound))
            } else {
                None
            };
            let status = refused.map_or(200, |(status, _)| status);
            self.record(&mut tx, &entry(Action::TenantRetention, status))?;
            commit(tx)?;
            if let Some((_, error)) = refused {
                return Err(error);
            }
        }
        self.copy_to_tenant(id, &entry(Action::Retention, 200))
    }

    /// Sets which clear columns the tenant's Parquet files carry.
    pub fn set_metadata(
        &self,
        who: Actor,
        id: TenantId,
        level: Metadata,
    ) -> Result<(), TenantError> {
        let entry = |action, status| Entry {
            actor: who,
            action,
            target: Some(id.to_string()),
            version: None,
            status,
        };
        let closing = matches!(self.stores().get(&id), Some(Slot::Closing));
        {
            let mut tx = self.registry.immediate()?;
            let text = (level != Metadata::None).then(|| level.as_str());
            let refused = if closing {
                Some((503, TenantError::Closing))
            } else if !tx.set_metadata(id, text)? {
                Some((404, TenantError::NotFound))
            } else {
                None
            };
            let status = refused.map_or(200, |(status, _)| status);
            self.record(&mut tx, &entry(Action::TenantMetadata, status))?;
            commit(tx)?;
            if let Some((_, error)) = refused {
                return Err(error);
            }
        }
        self.copy_to_tenant(id, &entry(Action::Metadata, 200))
    }

    /// The tenant's metadata level.
    pub fn metadata(&self, id: TenantId) -> Result<Metadata, TenantError> {
        let row = self.registry.snapshot()?.tenant(id)?;
        stored_metadata(row.ok_or(TenantError::NotFound)?.metadata)
    }

    /// Writes the copy of an admin record that a tenant's own log keeps
    /// too. The change it records has already committed with its admin
    /// record, so a crash or failure here can lose only the copy; the
    /// caller then answers that the audit failed, though the change
    /// stands.
    fn copy_to_tenant(&self, tenant: TenantId, entry: &Entry) -> Result<(), TenantError> {
        let store = self.store(tenant).map_err(|_| TenantError::AuditFailed)?;
        store.log(entry).map_err(|_| TenantError::AuditFailed)
    }

    /// Removes the tenant: its row and wrapped key, then its directory.
    ///
    /// The tenant is drained before it is looked at, so a write that lands
    /// meanwhile counts: an `Empty` removal is then refused rather than
    /// losing it. A refused or failed removal leaves the tenant served
    /// again.
    pub fn remove(&self, who: Actor, id: TenantId, removal: Removal) -> Result<(), TenantError> {
        let draining = self.begin_removal(who, id)?;
        self.finish_removal(who, draining, removal)
    }

    /// The first half of [`Tenants::remove`]: marks the tenant closing, so
    /// no new handle is handed out, and returns at once. A caller that may
    /// not wait on its thread, such as `serve`'s, waits for
    /// [`Draining::drained`] elsewhere and then calls
    /// [`Tenants::finish_removal`]. A tenant already closing is refused and
    /// the refusal recorded.
    pub fn begin_removal(&self, who: Actor, id: TenantId) -> Result<Draining, TenantError> {
        self.begin_drain(id).or_else(|error| {
            self.record_alone(&removal_entry(who, id)(503))?;
            Err(error)
        })
    }

    /// The second half of [`Tenants::remove`]: waits until the tenant is
    /// drained, at once when [`Draining::drained`] has said so, then
    /// removes it, or refuses and serves it again.
    pub fn finish_removal(
        &self,
        who: Actor,
        draining: Draining,
        removal: Removal,
    ) -> Result<(), TenantError> {
        let id = draining.id;
        let drained = draining.wait();
        let result = self.remove_drained(id, removal, drained, removal_entry(who, id));
        if result.is_err() {
            self.stores().remove(&id);
        }
        result
    }

    fn remove_drained(
        &self,
        id: TenantId,
        removal: Removal,
        drained: Option<Store>,
        entry: impl Fn(u16) -> Entry,
    ) -> Result<(), TenantError> {
        let store = match drained {
            Some(store) => Some(store),
            None => match self.open_store(id) {
                Ok(store) => Some(store),
                // With its catalog lost, nobody can say what the tenant
                // kept or whether a hold was on it. Only a removal that
                // asks for neither goes on, and without it no server could
                // start on this data directory again.
                Err(OpenFailure::Catalog(cause))
                    if removal == Removal::ForceOverridingHolds
                        && crate::backend::catalog_missing(&*cause) =>
                {
                    None
                }
                Err(failure) => match TenantError::from(failure) {
                    TenantError::NotFound => {
                        self.record_alone(&entry(404))?;
                        return Err(TenantError::NotFound);
                    }
                    other => return Err(other),
                },
            },
        };
        if let Some(store) = &store {
            let counts = store.counts().map_err(io)?;
            let refused = match removal {
                Removal::Empty if counts.versions > 0 => Some(TenantError::HoldsVcons),
                Removal::Force if counts.held > 0 => Some(TenantError::UnderHold),
                _ => None,
            };
            if let Some(error) = refused {
                self.record_alone(&entry(409))?;
                return Err(error);
            }
        }
        #[cfg(test)]
        {
            let hook = self.hooks.counted.lock().expect("hook").take();
            if let Some(hook) = hook {
                hook(self);
            }
        }
        {
            let until = std::time::Instant::now() + self.removal_patience();
            loop {
                match self.remove_row(id, removal, &entry) {
                    // The registry's lock is free meanwhile, for the
                    // changes of every other tenant.
                    Err(TenantError::Busy) if std::time::Instant::now() < until => {
                        std::thread::sleep(REMOVAL_PAUSE);
                    }
                    Err(TenantError::Busy) => {
                        self.record_alone(&entry(503))?;
                        return Err(TenantError::Busy);
                    }
                    done => {
                        done?;
                        break;
                    }
                }
            }
        }
        self.forget_limits(id);
        // The removal stands with its commit. The Store is closed before
        // its directory goes; a directory left here, by a crash or a
        // failed removal, goes at the next start.
        drop(store);
        let _ = self.space.remove(id);
        self.stores().remove(&id);
        Ok(())
    }

    /// The transaction that removes the tenant's row, and all of the
    /// registry that is in the tenant. [`TenantError::Busy`], with nothing
    /// done, when another transaction is at the tenant's catalog.
    fn remove_row(
        &self,
        id: TenantId,
        removal: Removal,
        entry: &impl Fn(u16) -> Entry,
    ) -> Result<(), TenantError> {
        let mut tx = self.registry.immediate()?;
        // Another server on the database may have stored a vCon or placed a
        // hold since the drain, which is this process's alone.
        if let Some(error) = tx.close_tenant(id, removal)? {
            self.record(&mut tx, &entry(409))?;
            commit(tx)?;
            return Err(error);
        }
        tx.delete_tenant(id, nanos(self.clock.now()))?;
        // A membership, a setting, a limit and a session are in a tenant:
        // none outlives its tenant.
        tx.delete_memberships_in(id)?;
        tx.delete_settings_in(id)?;
        tx.delete_limits_in(id)?;
        tx.delete_sessions_in(id)?;
        self.record(&mut tx, &entry(204))?;
        commit(tx)
    }

    /// How long a removal tries for a tenant that is busy.
    fn removal_patience(&self) -> std::time::Duration {
        #[cfg(test)]
        if let Some(patience) = *self.hooks.removal_patience.lock().expect("hook") {
            return patience;
        }
        crate::holds::PATIENCE
    }

    /// The tenant's Store, shared by every request to it.
    /// A catalog at a schema version this build does not know is logged
    /// here, for the callers that see only the TenantError (a request, a
    /// command): `check` and `serve`'s start-up check, which call
    /// `store_or_why`, print it themselves.
    /// Every row of the registry a move keeps, for `catalog move`.
    #[cfg(feature = "postgres")]
    pub(crate) fn moved_registry(
        &self,
        master: crate::ids::KeyId,
    ) -> Result<crate::backend::moving::RegistryRows, TenantError> {
        self.registry.moved_rows(master)
    }

    pub fn store(&self, id: TenantId) -> Result<Arc<Store>, TenantError> {
        let store = self
            .audit_refusal(id)
            .and_then(|()| self.store_or_why(id).map_err(TenantError::from));
        note_unknown_schema(store.as_ref().err());
        store
    }

    /// `store`, saying why a Store that did not open did not.
    pub fn store_or_why(&self, id: TenantId) -> Result<Arc<Store>, OpenFailure> {
        self.taken(id, Taker::Request)
    }

    /// The tenant's Store for `taker`, opened if it is not open.
    fn taken(&self, id: TenantId, taker: Taker) -> Result<Arc<Store>, OpenFailure> {
        // Even a Store open already: a thread that opens one inside a
        // registry transaction waits on itself when the Store is not.
        crate::lock_rank::forbid(crate::lock_rank::Rank::Registry, "opening a Store");
        // The Store is opened under this lock, so it is opened once: a
        // second open's recovery could remove a write's temporary file.
        let mut stores = self.stores();
        match stores.get_mut(&id) {
            Some(Slot::Open {
                store,
                last_used,
                recovery_due,
                ..
            }) => {
                if *recovery_due {
                    *recovery_due = !self.recover_store(id, store)?;
                }
                if taker == Taker::Request {
                    *last_used = Some(self.clock.now());
                }
                return Ok(store.clone());
            }
            Some(Slot::Closing) => return Err(TenantError::Closing.into()),
            None => {}
        }
        let store = Arc::new(self.open_store(id)?);
        let recovery_due = !self.recover_store(id, &store)?;
        let now = self.clock.now();
        stores.insert(
            id,
            Slot::Open {
                store: store.clone(),
                unwrapped_at: now,
                last_used: (taker == Taker::Request).then_some(now),
                recovery_due,
            },
        );
        // `store` is held here, so the trim never closes the Store it
        // opened. A job's Store closes as the job leaves it, and takes no
        // other Store's place meanwhile.
        if taker == Taker::Request && self.cache_bounds().max_open_tenants.is_some() {
            self.close_in(&mut stores);
        }
        Ok(store)
    }

    /// Closes the Stores [`cache::to_close`] names, under the stores lock:
    /// no handle can be taken from a Store whose only holder is the map
    /// while the lock is held, and a request for a tenant being closed
    /// waits for the lock and then opens its Store afresh, so two Stores
    /// of one tenant are never open at once. Each close waits for the
    /// Store's commits to become durable (`Store::close`); a failure is
    /// logged as a catalog error and the Store is dropped all the same,
    /// its keys zeroed.
    fn close_in(&self, stores: &mut HashMap<TenantId, Slot>) -> Closed {
        let open: Vec<cache::Open> = stores
            .iter()
            .filter_map(|(id, slot)| match slot {
                Slot::Open {
                    store, last_used, ..
                } => Some(cache::Open {
                    id: *id,
                    // Used by jobs alone: the first to close.
                    last_used: last_used.unwrap_or(OffsetDateTime::UNIX_EPOCH),
                    in_use: Arc::strong_count(store) > 1,
                }),
                Slot::Closing => None,
            })
            .collect();
        let now = self.clock.now();
        let mut done = Closed::default();
        for id in cache::to_close(&open, now, self.cache_bounds()) {
            self.close_one(stores, id, now, &mut done);
        }
        done
    }

    /// Closes the Store of `id`, which only the map holds, and counts it in
    /// `done`, as [`Tenants::close_in`] says.
    fn close_one(
        &self,
        stores: &mut HashMap<TenantId, Slot>,
        id: TenantId,
        now: OffsetDateTime,
        done: &mut Closed,
    ) {
        let Some(Slot::Open {
            store,
            unwrapped_at,
            ..
        }) = stores.remove(&id)
        else {
            return;
        };
        done.closed += 1;
        let closed = store.close();
        #[cfg(test)]
        let closed = {
            let mut results = self.hooks.close_results.lock().expect("hook");
            if results.is_empty() {
                closed
            } else {
                results.remove(0)
            }
        };
        if let Err(error) = closed {
            done.failed += 1;
            tracing::error!(
                tenant = %id,
                error = ?error,
                "a tenant's catalog did not sync all its commits as its Store closed"
            );
        }
        drop(store);
        tracing::debug!(
            tenant = %id,
            open_for_s = (now - unwrapped_at).whole_seconds(),
            "a tenant's Store closed, its keys dropped"
        );
    }

    /// Runs `work` on the tenant's Store for a background job, or for a
    /// report over every tenant. It is no use of the tenant: the Store
    /// closes as long after its last request as if the job had not been
    /// there, and with a bound set, one the job opened closes as the job
    /// leaves it, unless a request took it meanwhile.
    ///
    /// # Errors
    ///
    /// As [`Tenants::store`].
    pub(crate) fn for_job<T>(
        &self,
        id: TenantId,
        work: impl FnOnce(&Store) -> T,
    ) -> Result<T, TenantError> {
        self.audit_refusal(id)?;
        let done = self.for_job_or_why(id, work).map_err(TenantError::from);
        note_unknown_schema(done.as_ref().err());
        done
    }

    /// [`Tenants::for_job`], saying why a Store that did not open did not,
    /// for a tenant the start refused too.
    pub(crate) fn for_job_or_why<T>(
        &self,
        id: TenantId,
        work: impl FnOnce(&Store) -> T,
    ) -> Result<T, OpenFailure> {
        let store = self.taken(id, Taker::Job)?;
        let done = work(&store);
        drop(store);
        if self.cache_bounds() != CacheBounds::default() {
            let mut stores = self.stores();
            let unused = matches!(
                stores.get(&id),
                Some(Slot::Open { store, last_used: None, .. }) if Arc::strong_count(store) == 1
            );
            if unused {
                let now = self.clock.now();
                self.close_one(&mut stores, id, now, &mut Closed::default());
            }
        }
        Ok(done)
    }

    /// Whether the tenant's Store is open now.
    fn is_open(&self, id: TenantId) -> bool {
        matches!(self.stores().get(&id), Some(Slot::Open { .. }))
    }

    /// Bounds how long a Store may stay open unused and how many may be
    /// open at once; the next open, and each [`Tenants::close_idle`],
    /// keeps to them.
    pub fn set_cache_bounds(&self, bounds: CacheBounds) {
        // A plain value, whole after any panic: a poisoned lock is used.
        *self
            .bounds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = bounds;
    }

    /// The bounds [`Tenants::set_cache_bounds`] set: none unless set.
    #[must_use]
    pub fn cache_bounds(&self) -> CacheBounds {
        *self
            .bounds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Closes each Store idle past the bounds, and the least recently used
    /// past `max_open_tenants`. A Store some handle still holds is left
    /// open, for a later pass.
    pub fn close_idle(&self) -> Closed {
        let mut stores = self.stores();
        self.close_in(&mut stores)
    }

    /// Opens the tenant's Store under the key its row holds, without its
    /// start-up recovery ([`Tenants::recover_store`]). Its callers
    /// make sure no other Store of the tenant is open: `store` holds the
    /// lock, and `remove` has drained the tenant.
    fn open_store(&self, id: TenantId) -> Result<Store, OpenFailure> {
        crate::lock_rank::forbid(crate::lock_rank::Rank::Registry, "opening a Store");
        let row = self
            .registry
            .snapshot()?
            .tenant(id)?
            .ok_or(TenantError::NotFound)?;
        let tenant_key = self
            .wrap
            .unwrap(id, &row.wrapped, row.kek.as_ref())
            .map_err(io)?;
        #[cfg(test)]
        {
            self.hooks
                .opens
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let hook = self.hooks.opening.lock().expect("hook").take();
            if let Some(hook) = hook {
                hook();
            }
        }
        self.space
            .open_unrecovered(id, tenant_key, self.recovery, self.clock.clone())
            .map_err(OpenFailure::from)
    }

    /// Marks the tenant closing, so no new handle is handed out, and waits
    /// until every handle given out before is dropped. Handles are plain
    /// `Arc`s, so the wait watches the count; requests are short and
    /// removal is rare. A tenant already closing is refused, so two
    /// removals never both hold its Store.
    ///
    /// Returns the tenant's Store if a request had opened it, now held
    /// only here.
    fn drain(&self, id: TenantId) -> Result<Option<Store>, TenantError> {
        Ok(self.begin_drain(id)?.wait())
    }

    /// Marks the tenant closing and returns what holds its Store meanwhile.
    fn begin_drain(&self, id: TenantId) -> Result<Draining, TenantError> {
        let mut stores = self.stores();
        if matches!(stores.get(&id), Some(Slot::Closing)) {
            return Err(TenantError::Closing);
        }
        let store = match stores.insert(id, Slot::Closing) {
            Some(Slot::Open { store, .. }) => Some(store),
            _ => None,
        };
        Ok(Draining { id, store })
    }

    fn stores(&self) -> MutexGuard<'_, HashMap<TenantId, Slot>> {
        self.stores
            .lock()
            .expect("no thread panicked holding the stores")
    }

    /// Makes every audit insert on server.sqlite fail, for tests.
    #[cfg(test)]
    pub(crate) fn break_audit(&self) {
        self.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
    }

    /// Runs `hook`, with the job's name, as each of the server's background
    /// jobs (the purge sweep, the pack run) begins its step for a tenant,
    /// for tests that hold a job inside that step.
    #[cfg(test)]
    pub(crate) fn when_a_job_steps_for_test(&self, hook: tests::JobHook) {
        *self.hooks.job_step.lock().expect("hook") = Some(hook);
    }

    /// Where a background job begins its step for a tenant: runs the hook
    /// a test set with `when_a_job_steps_for_test`.
    #[cfg(test)]
    pub(crate) fn job_steps_for_test(&self, job: &'static str) {
        let hook = self.hooks.job_step.lock().expect("hook").clone();
        if let Some(hook) = hook {
            hook(job);
        }
    }

    /// server.sqlite's connection, for tests that damage it.
    #[cfg(test)]
    pub(crate) fn conn_for_test(&self) -> MutexGuard<'_, LocalConn> {
        self.conn()
    }

    /// The id of the tenant's current key, for tests.
    #[cfg(test)]
    pub(crate) fn tenant_key_id_for_test(&self, id: TenantId) -> Vec<u8> {
        let row = self.registry.snapshot().expect("reads").tenant(id);
        let row = row.expect("reads").expect("the tenant's row");
        row.tenant_key_id.bytes().to_vec()
    }

    /// The admin log as `export` writes it, for tests.
    #[cfg(test)]
    pub(crate) fn admin_records(&self) -> Vec<serde_json::Value> {
        crate::audit::testing::exported(&self.conn(), None)
    }

    /// Marks the tenant closing, as a removal does, for tests that need a
    /// closing tenant without removing it.
    #[cfg(test)]
    pub(crate) fn close(&self, id: TenantId) {
        self.drain(id).expect("not closing yet");
    }

    /// A tenant's own retention period, None when it uses the server
    /// default, read afresh so a change counts from the next call. It is
    /// read for the server's own use, such as a delete's purge, so nothing
    /// is recorded.
    pub fn retention(&self, id: TenantId) -> Result<Option<Retention>, TenantError> {
        let row = self.registry.snapshot()?.tenant(id)?;
        stored_retention(row.ok_or(TenantError::NotFound)?.retention)
    }

    /// Each tenant whose catalog is at an older schema version than this
    /// build's, with that version, by id: what `migrate` brings up to
    /// date. Only a registry opened to check ([`Tenants::open_to_check_in`])
    /// finds one; each catalog is opened and closed, and left as it was.
    pub(crate) fn catalogs_behind(&self) -> Result<Vec<(TenantId, i64)>, TenantError> {
        let mut behind = Vec::new();
        for id in self.ids()? {
            if let Err(OpenFailure::Catalog(cause)) = self.open_store(id)
                && let Some(from) = crate::backend::older_schema(&*cause)
            {
                behind.push((id, from));
            }
        }
        Ok(behind)
    }

    /// Every tenant's id, read for the server's own use, such as the purge
    /// sweep, so nothing is recorded.
    pub fn ids(&self) -> Result<Vec<TenantId>, TenantError> {
        Ok(self
            .registry
            .snapshot()?
            .tenants()?
            .into_iter()
            .map(|row| row.id)
            .collect())
    }

    /// Writes the admin log after `since` as JSON lines, oldest first.
    /// Not recorded: reading the log changes nothing.
    pub fn export_admin(
        &self,
        since: Option<i64>,
        out: &mut dyn std::io::Write,
    ) -> Result<(), audit::AuditError> {
        self.registry.export(since.unwrap_or(0), out)
    }

    /// A page of the admin log as JSON lines, the lines `export_admin`
    /// writes for the same records. The read is recorded as audit_read in
    /// the admin log, in the same transaction, after the page is read.
    pub fn audit_page(
        &self,
        who: Actor,
        query: &audit::AuditQuery,
    ) -> Result<Vec<u8>, TenantError> {
        let mut tx = self.registry.immediate()?;
        let mut out = Vec::new();
        let read = tx.audit_lines(query.after, Some(query.limit), &mut out);
        self.record(
            &mut tx,
            &Entry {
                actor: who,
                action: Action::AuditRead,
                target: None,
                version: None,
                status: if read.is_ok() { 200 } else { 500 },
            },
        )?;
        commit(tx)?;
        read.map(|()| out).map_err(io)
    }

    /// Whether server.sqlite answers a query, for the health route.
    pub fn check(&self) -> Result<(), TenantError> {
        self.registry.snapshot()?.tenants().map(|_| ())
    }

    /// Records an event in the admin log, in a transaction of its own.
    pub(crate) fn record_alone(&self, entry: &Entry) -> Result<(), TenantError> {
        let mut tx = self.registry.immediate()?;
        self.record(&mut tx, entry)?;
        commit(tx)
    }

    /// Counts an event in the admin log, in a transaction of its own.
    pub(crate) fn count_admin(&self, entry: &Entry) -> Result<(), TenantError> {
        let mut tx = self.registry.immediate()?;
        tx.count(entry, self.clock.now())
            .map_err(|_| TenantError::AuditFailed)?;
        commit(tx)
    }

    /// Counts `times` events of the minute of `at` in the admin log, in
    /// one transaction: what was added up in memory, written once.
    pub(crate) fn count_admin_many(
        &self,
        entry: &Entry,
        at: OffsetDateTime,
        times: u64,
    ) -> Result<(), TenantError> {
        let mut tx = self.registry.immediate()?;
        tx.count_many(entry, at, times)
            .map_err(|_| TenantError::AuditFailed)?;
        commit(tx)
    }

    /// The time on the clock the registry and the stores read.
    pub(crate) fn now(&self) -> OffsetDateTime {
        self.clock.now()
    }

    /// The time given is this process's clock, as for a Store's record:
    /// a database's log writes the transaction's reading of its own clock
    /// instead. A removal's record is judged against the time the master
    /// key's use began, which another server may have written.
    fn record(&self, tx: &mut RTx, entry: &Entry) -> Result<(), TenantError> {
        tx.record(entry, self.clock.now())
            .map_err(|_| TenantError::AuditFailed)
    }

    /// The local registry's connection, for tests.
    #[cfg(test)]
    fn conn(&self) -> MutexGuard<'_, LocalConn> {
        self.registry
            .as_any()
            .downcast_ref::<LocalRegistry>()
            .expect("the test's registry is the local one")
            .local_conn()
    }
}

/// The most characters of a tenant's name and of a key's label.
pub(crate) const NAME_MAX: usize = 128;

/// A tenant's name and a key's label are for people: 1 to 128 characters,
/// none of them a control character, and no white space at either end, so two
/// that look alike are alike.
fn good_name(name: &str) -> bool {
    (1..=NAME_MAX).contains(&name.chars().count())
        && !name.chars().any(char::is_control)
        && name.trim() == name
}

/// A registry transaction.
pub(crate) type RTx<'a> = Box<dyn RegistryTx + 'a>;

pub(crate) fn commit(tx: RTx) -> Result<(), TenantError> {
    tx.commit().map_err(io)
}

pub(crate) fn io<E>(_: E) -> TenantError {
    TenantError::Io
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use rusqlite::{Connection, OptionalExtension, params};

    use serde_json::Value;
    use time::macros::datetime;

    use super::*;
    use crate::audit::testing::exported;
    use crate::catalog;
    use crate::catalog::testing::columns_taking_null;
    use crate::clock::ManualClock;
    use crate::envelope::Context;
    use crate::fs::{CrashFs, Op};
    use crate::ids::VersionId;
    use crate::store::testing::vcon;
    use crate::store::{Caller, Created, StoreError};

    const MARKER: &str = "plain-record-marker-8d21e4";
    const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

    fn caller() -> Caller {
        Caller {
            key: Key::generate().expect("key").id(),
        }
    }

    /// What a create runs between its space and its row, given the
    /// `Tenants` creating.
    pub(crate) type CreateHook = Box<dyn FnOnce(&Tenants) + Send>;

    /// What a backup runs at each try, after it copies server.sqlite.
    pub(super) type RegistryHook = Box<dyn FnMut(&Tenants) + Send>;

    #[derive(Default)]
    pub(super) struct Hooks {
        /// Runs once, between a create's directory and catalog and the
        /// transaction that commits its row, given the `Tenants` creating.
        pub(super) between: Mutex<Option<CreateHook>>,
        /// Runs once, in a removal, between the count of what the tenant
        /// keeps and the transaction that removes its row.
        pub(super) counted: Mutex<Option<CreateHook>>,
        /// How long a removal tries for a busy tenant, in place of
        /// `holds::PATIENCE`.
        pub(super) removal_patience: Mutex<Option<std::time::Duration>>,
        /// Runs once, as `store` opens a tenant's Store.
        pub(super) opening: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// Stops a key rotation, as a failure, after this step.
        pub(crate) rekey_stop: Mutex<Option<super::rekey::RekeyStep>>,
        /// Runs at each try of a backup, after server.sqlite is copied and
        /// before the tenants it lists are.
        pub(super) registry_copied: Mutex<Option<RegistryHook>>,
        /// Runs as a background job begins its step for a tenant.
        pub(super) job_step: Mutex<Option<JobHook>>,
        /// Nanoseconds added to the next readings of the registry's clock
        /// ([`Tenants::now_in`], recovery's too), one per reading, in
        /// order, as for a Store.
        pub(super) clock_steps: Mutex<Vec<i64>>,
        /// The answer the next closes of an idle Store get in place of
        /// `Store::close`'s own, one per close: a local Store's catalog
        /// syncs inside SQLite's COMMIT, which CrashFs cannot fail, and
        /// the catalog's own failed close is tested in backend/local.rs.
        pub(super) close_results: Mutex<Vec<Result<(), crate::store::StoreError>>>,
        /// How many times a tenant's Store has been opened.
        pub(super) opens: std::sync::atomic::AtomicUsize,
    }

    /// What a background job runs as it begins its step for a tenant, with
    /// the job's name.
    pub(crate) type JobHook = std::sync::Arc<dyn Fn(&'static str) + Send + Sync>;

    impl Tenants {
        /// Adds `steps` to the next readings of the registry's clock, one
        /// per reading, in order ([`Hooks::clock_steps`]).
        pub(crate) fn step_clock(&self, steps: Vec<i64>) {
            *self.hooks.clock_steps.lock().expect("hook") = steps;
        }

        /// How many times a tenant's Store has been opened so far.
        pub(crate) fn opens_for_test(&self) -> usize {
            self.hooks.opens.load(std::sync::atomic::Ordering::Relaxed)
        }

        /// Closes the tenant's Store and forgets it, so the next request
        /// opens its catalog again, as after a restart.
        pub(crate) fn forget_store(&self, id: TenantId) {
            drop(self.drain(id).expect("not closing"));
            self.stores().remove(&id);
        }

        /// Refuses tenant `id`'s requests from now on, as a start that
        /// found its catalog put back from an older copy does.
        pub(crate) fn refuse_as_rolled_back(&self, id: TenantId) {
            self.refused
                .lock()
                .expect("not poisoned")
                .insert(id, crate::audit::server::Standing::Behind);
        }

        /// Makes the registry's `nth` commit from now (1: the next) fail as
        /// `how`.
        pub(crate) fn fail_registry_commit(&self, nth: usize, how: CommitError) {
            self.registry.fail_commit(nth, how);
        }
    }

    /// A master key kept wrapped, so a test can have it more than once.
    struct Master {
        holder: Key,
        wrapped: Vec<u8>,
    }

    const CTX: Context = Context::Tenant {
        tenant: TenantId([0; 16]),
    };

    impl Master {
        fn new() -> Master {
            let holder = Key::generate().expect("key");
            let wrapped = envelope::wrap(&holder, &CTX, &Key::generate().expect("key"));
            Master { holder, wrapped }
        }

        fn key(&self) -> Key {
            envelope::unwrap(&self.holder, &CTX, &self.wrapped).expect("unwraps")
        }
    }

    pub(crate) struct Fixture {
        pub(crate) dir: tempfile::TempDir,
        pub(crate) fs: Arc<CrashFs>,
        pub(crate) clock: Arc<ManualClock>,
        master: Master,
        pub(crate) tenants: Tenants,
    }

    impl Fixture {
        fn open(&self) -> Result<Tenants, RegistryError> {
            Tenants::open(
                self.dir.path(),
                self.master.key(),
                self.fs.clone(),
                self.clock.clone(),
            )
        }

        /// A crash, then a start: what was not synced is lost, and the
        /// registry is opened again.
        pub(crate) fn restart(&mut self) {
            self.fs.crash();
            let tenants = self.open().expect("opens again");
            drop(std::mem::replace(&mut self.tenants, tenants));
        }

        pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
            self.tenants.conn()
        }

        /// The master key the registry was made under.
        pub(crate) fn master_key(&self) -> Key {
            self.master.key()
        }

        pub(crate) fn tenants_dir(&self) -> PathBuf {
            self.dir.path().join("tenants")
        }

        /// The tenant directories, as the filesystem shows them now.
        fn dirs(&self) -> Vec<OsString> {
            self.fs.list(&self.tenants_dir()).expect("list tenants")
        }

        /// The one number a statement on server.sqlite answers.
        pub(crate) fn count(&self, sql: &str) -> i64 {
            self.conn().query_row(sql, [], |r| r.get(0)).expect(sql)
        }

        pub(crate) fn master_wraps(&self) -> i64 {
            self.count("SELECT coalesce(sum(wraps), 0) FROM master_key_use")
        }

        fn admin_log(&self) -> Vec<Value> {
            exported(&self.conn(), None)
        }

        /// The tenant's key, unwrapped from its row.
        pub(crate) fn tenant_key(&self, id: TenantId) -> Key {
            let wrapped: Vec<u8> = self
                .conn()
                .query_row(
                    "SELECT wrapped_tenant_key FROM tenant WHERE id = ?1",
                    [id.0],
                    |r| r.get(0),
                )
                .expect("a row");
            envelope::unwrap(
                &self.master.key(),
                &Context::Tenant { tenant: id },
                &wrapped,
            )
            .expect("unwraps under the master key")
        }

        /// The tenant's Store, opened as the registry would open it.
        pub(crate) fn store(&self, id: TenantId) -> Store {
            Store::open(
                &self.tenants_dir().join(id.to_string()),
                id,
                self.tenant_key(id),
                self.fs.clone(),
                self.clock.clone(),
            )
            .expect("the store opens")
        }

        fn has_row(&self, id: TenantId) -> bool {
            self.conn()
                .query_row("SELECT 1 FROM tenant WHERE id = ?1", [id.0], |_| Ok(()))
                .optional()
                .expect("query")
                .is_some()
        }

        /// A second connection to server.sqlite, as another writer.
        fn other(&self) -> Connection {
            let catalog_key = envelope::catalog_key(&self.master.key()).expect("catalog key");
            catalog::open(&self.dir.path().join("server.sqlite"), &catalog_key, "")
                .expect("second connection")
        }
    }

    pub(crate) fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("temp dir");
        let fs = Arc::new(CrashFs::new(dir.path()));
        let clock = Arc::new(ManualClock::at(datetime!(2026-10-23 12:00 UTC)));
        let master = Master::new();
        let tenants =
            Tenants::open(dir.path(), master.key(), fs.clone(), clock.clone()).expect("opens");
        Fixture {
            dir,
            fs,
            clock,
            master,
            tenants,
        }
    }

    /// `off` that somebody set is a decision; a tenant without the setting
    /// is one nobody decided for.
    #[test]
    fn the_tenants_without_live_retention_are_those_that_never_set_it() {
        let f = fixture();
        assert_eq!(f.tenants.without_live_retention(), Ok((0, 0)), "no tenant");
        let made = ["one", "two", "three"].map(|name| {
            f.tenants
                .create(Actor::Cli, name, None)
                .expect("creates a tenant")
        });
        assert_eq!(f.tenants.without_live_retention(), Ok((3, 3)), "none set");
        for (tenant, value) in made.into_iter().zip(["90d", "off"]) {
            f.tenants
                .set_settings(
                    Actor::Cli,
                    tenant,
                    &serde_json::json!({ "live_retention": value }),
                )
                .expect("the setting");
        }
        assert_eq!(f.tenants.without_live_retention(), Ok((1, 3)), "the third");
    }

    #[test]
    fn server_sqlite_is_a_catalog_under_the_master_keys_catalog_key() {
        let f = fixture();
        let conn = f.other();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .expect("prepare")
            .query_map([], |r| r.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("names");
        assert_eq!(
            tables,
            [
                "api_key",
                "audit",
                "audit_chain",
                "audit_checkpoint",
                "audit_deployment",
                "audit_signing_key",
                "master_key_use",
                "membership",
                "server_checkpoint",
                "session",
                "sqlite_sequence",
                "tenant",
                "tenant_limit",
                "tenant_setting",
                "user_account"
            ]
        );
    }

    #[test]
    fn an_admin_audit_page_is_export_s_lines_and_records_its_read_after_them() {
        let f = fixture();
        for name in ["acme", "beta"] {
            f.tenants.create(Actor::Cli, name, None).expect("made");
        }
        let mut before = Vec::new();
        f.tenants.export_admin(None, &mut before).expect("export");
        let who = Actor::Key(Key::generate().expect("key").id());
        let query = |after, limit| audit::AuditQuery { after, limit };
        assert_eq!(
            f.tenants.audit_page(who, &query(0, 1000)),
            Ok(before.clone())
        );
        let read = exported(&f.conn(), None);
        let last = read.last().expect("records");
        assert_eq!(last["action"], "audit_read");
        assert_eq!(last["status"], 200);
        let lines: Vec<&[u8]> = before.split_inclusive(|b| *b == b'\n').collect();
        assert_eq!(
            f.tenants.audit_page(who, &query(1, 1)),
            Ok(lines[1].to_vec())
        );
        f.conn()
            .execute(
                "INSERT INTO audit (at, actor, action, status, count)
                 VALUES ('2026-10-23T12:00:00Z', 'cli', 'read', 70000, 1)",
                [],
            )
            .expect("damaged");
        assert_eq!(
            f.tenants.audit_page(who, &query(0, 1000)),
            Err(TenantError::Io)
        );
        let last = exported_last(&f);
        assert_eq!(last["action"], "audit_read");
        assert_eq!(last["status"], 500);
        f.tenants.break_audit();
        assert_eq!(
            f.tenants.audit_page(who, &query(0, 1000)),
            Err(TenantError::AuditFailed)
        );
    }

    /// The admin log's last record, read past a damaged one.
    fn exported_last(f: &Fixture) -> Value {
        let conn = f.conn();
        let (action, status): (String, i64) = conn
            .query_row(
                "SELECT action, status FROM audit ORDER BY seq DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("a record");
        serde_json::json!({"action": action, "status": status})
    }

    /// What a registry that does not open says: everything a failure
    /// report shows of the error.
    fn said(dir: &Path) -> String {
        let error = Tenants::open(
            dir,
            Key::generate().expect("key"),
            Arc::new(crate::fs::OsFs),
            Arc::new(ManualClock::at(datetime!(2026-10-23 12:00 UTC))),
        )
        .err()
        .expect("it does not open");
        format!("{error:?}")
    }

    /// A server.sqlite that cannot be opened names the file, the step and
    /// SQLite's error, not only "Io".
    #[test]
    fn a_server_sqlite_that_cannot_be_opened_names_the_file_and_the_cause() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("server.sqlite")).expect("a directory in its place");
        let said = said(dir.path());
        assert!(said.contains("server.sqlite"), "the file is named: {said}");
        assert!(said.contains("OpenCatalog"), "the step is named: {said}");
        assert!(
            said.contains("unable to open database file"),
            "SQLite's own error is kept: {said}"
        );
    }

    /// A tenants/ that cannot be made names the directory and the system's
    /// error.
    #[test]
    fn a_tenants_directory_that_cannot_be_made_names_it_and_the_cause() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("tenants"), b"").expect("a file in its place");
        let said = said(dir.path());
        assert!(said.contains("tenants"), "the directory is named: {said}");
        assert!(said.contains("MakeTenantsDir"), "the step is named: {said}");
        assert!(
            said.contains("File exists"),
            "the system's error is kept: {said}"
        );
    }

    #[test]
    fn a_wrong_master_key_does_not_open_server_sqlite() {
        let f = fixture();
        let wrong = Tenants::open(
            f.dir.path(),
            Master::new().key(),
            f.fs.clone(),
            f.clock.clone(),
        );
        assert!(
            matches!(wrong, Err(RegistryError::WrongKey)),
            "a wrong key is told apart from every other failure: {:?}",
            wrong.err()
        );
        assert!(f.open().is_ok(), "the right key still opens it");
    }

    #[test]
    fn only_the_optional_columns_may_be_empty() {
        let f = fixture();
        let conn = f.conn();
        let tenant = [
            ("id", "x'11'"),
            ("name", "'a'"),
            ("retention", "'7y'"),
            ("created_at", "1"),
            ("tenant_key_id", "x'22'"),
            ("wrapped_tenant_key", "x'33'"),
            ("pending_wrapped_tenant_key", "x'44'"),
            ("key_since", "1"),
        ];
        let key_use = [("master_key_id", "x'55'"), ("wraps", "1"), ("since", "1")];
        let api_key = [
            ("id", "x'66'"),
            ("tenant", "x'11'"),
            ("token_hash", "x'77'"),
            ("scopes", "'read'"),
            ("label", "'a'"),
            ("created_at", "1"),
            ("revoked_at", "2"),
        ];
        let mut may_be_empty = columns_taking_null(&conn, "tenant", &tenant);
        may_be_empty.extend(columns_taking_null(&conn, "master_key_use", &key_use));
        may_be_empty.extend(columns_taking_null(&conn, "api_key", &api_key));
        assert_eq!(
            may_be_empty,
            [
                "tenant.retention",
                "tenant.pending_wrapped_tenant_key",
                "api_key.tenant",
                "api_key.revoked_at"
            ]
        );
    }

    #[test]
    fn a_name_belongs_to_one_tenant() {
        let f = fixture();
        let conn = f.conn();
        let add = |id: u8, name: &str| {
            conn.execute(
                "INSERT INTO tenant (id, name, created_at, tenant_key_id,
                     wrapped_tenant_key, key_since)
                 VALUES (?1, ?2, 1, x'22', x'33', 1)",
                params![[id; 16], name],
            )
        };
        add(1, "a").expect("the first tenant");
        add(2, "b").expect("another name");
        assert!(add(3, "a").is_err(), "a second tenant named a");
    }

    /// Run while the connection is open, so the commits are still in the
    /// WAL.
    #[test]
    fn no_plain_record_reaches_server_sqlite_or_its_wal() {
        let f = fixture();
        f.tenants
            .create(Actor::Cli, MARKER, Some(Retention::Years(7)))
            .expect("a tenant");
        let wal = std::fs::metadata(f.dir.path().join("server.sqlite-wal")).expect("a WAL");
        assert!(wal.len() > 0, "the commits are in the WAL");
        for entry in std::fs::read_dir(f.dir.path()).expect("list") {
            let file = entry.expect("entry").path();
            if !file.is_file() {
                continue;
            }
            let bytes = std::fs::read(&file).expect("read");
            assert!(
                !bytes.windows(MARKER.len()).any(|w| w == MARKER.as_bytes()),
                "plain record in {}",
                file.display()
            );
        }
    }

    #[test]
    fn a_new_registrys_tenants_directory_survives_a_crash() {
        let f = fixture();
        f.fs.crash();
        assert_eq!(
            f.fs.list(f.dir.path()).expect("list"),
            [OsString::from("tenants")]
        );
    }

    /// A tenant row's columns, besides its id and wrapped key.
    struct Row {
        name: String,
        retention: Option<String>,
        created_at: i64,
        key_id: Vec<u8>,
        pending: Option<Vec<u8>>,
        key_since: i64,
    }

    #[test]
    fn a_tenant_is_made_with_its_key_directory_catalog_and_row() {
        let f = fixture();
        let id = f
            .tenants
            .create(Actor::Cli, "acme", Some(Retention::Years(7)))
            .expect("made");
        f.clock.set(datetime!(2026-10-23 13:00 UTC));
        let other = f.tenants.create(Actor::Cli, "lab", None).expect("another");
        assert_ne!(id, other, "a new id each time");

        let Row {
            name,
            retention,
            created_at,
            key_id,
            pending,
            key_since,
        } = f
            .conn()
            .query_row(
                "SELECT name, retention, created_at, tenant_key_id,
                     pending_wrapped_tenant_key, key_since
                 FROM tenant WHERE id = ?1",
                [id.0],
                |r| {
                    Ok(Row {
                        name: r.get(0)?,
                        retention: r.get(1)?,
                        created_at: r.get(2)?,
                        key_id: r.get(3)?,
                        pending: r.get(4)?,
                        key_since: r.get(5)?,
                    })
                },
            )
            .expect("a row");
        let now = nanos(datetime!(2026-10-23 12:00 UTC));
        assert_eq!(name, "acme");
        assert_eq!(retention.as_deref(), Some("7y"));
        assert_eq!((created_at, key_since), (now, now));
        assert_eq!(pending, None);
        let key = f.tenant_key(id);
        assert_eq!(key_id, key.id().bytes());
        let lab_retention: Option<String> = f
            .conn()
            .query_row(
                "SELECT retention FROM tenant WHERE id = ?1",
                [other.0],
                |r| r.get(0),
            )
            .expect("a row");
        assert_eq!(lab_retention, None, "no period means the server default");

        let mut dirs = vec![
            OsString::from(id.to_string()),
            OsString::from(other.to_string()),
        ];
        dirs.sort();
        assert_eq!(f.dirs(), dirs);
        drop(f.store(id));
        let catalog_key = envelope::catalog_key(&key).expect("catalog key");
        let tenant_dir = f.tenants_dir().join(id.to_string());
        assert!(
            catalog::open(&tenant_dir.join("catalog.sqlite"), &catalog_key, "").is_ok(),
            "the catalog is under the tenant key's catalog key"
        );

        let (wraps, since): (i64, i64) = f
            .conn()
            .query_row(
                "SELECT wraps, since FROM master_key_use WHERE master_key_id = ?1",
                [f.master.key().id().bytes()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("the master key's use");
        assert_eq!((wraps, since), (2, now));

        let log = f.admin_log();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0]["actor"], "cli");
        assert_eq!(log[0]["action"], "tenant_create");
        assert_eq!(log[0]["target"], id.to_string());
        assert_eq!(log[0]["status"], 201);
        assert_eq!(log[0]["at"], "2026-10-23T12:00:00Z");
    }

    #[test]
    fn a_taken_name_is_refused_before_anything_is_made() {
        let f = fixture();
        f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let ops = f.fs.log().len();
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::NameTaken)
        );
        assert_eq!(f.fs.log().len(), ops, "nothing made");
        assert_eq!(f.master_wraps(), 1, "nothing wrapped");
        assert_eq!(f.count("SELECT count(*) FROM tenant"), 1);
        let log = f.admin_log();
        assert_eq!(log[1]["action"], "tenant_create");
        assert_eq!(log[1]["status"], 409);
        assert_eq!(log[1]["target"], Value::Null, "no tenant was made");
    }

    #[test]
    fn a_name_is_1_to_128_characters_without_controls_or_outer_spaces() {
        let long = "é".repeat(128);
        for name in ["acme", "a", "Acme Corp", "Acme — Europe", long.as_str()] {
            assert!(good_name(name), "{name:?}");
        }
        let longer = "é".repeat(129);
        for name in [
            "",
            " acme",
            "acme ",
            "ac\nme",
            "ac\tme",
            "acme\u{7f}",
            "\u{85}acme",
            "acme\u{3000}",
            longer.as_str(),
        ] {
            assert!(!good_name(name), "{name:?}");
        }
    }

    #[test]
    fn a_bad_name_is_refused_and_recorded_before_anything_is_made() {
        let f = fixture();
        let ops = f.fs.log().len();
        assert_eq!(
            f.tenants.create(Actor::Cli, " acme", None),
            Err(TenantError::BadName)
        );
        assert_eq!(f.fs.log().len(), ops, "nothing made");
        assert_eq!(f.master_wraps(), 0, "nothing wrapped");
        assert_eq!(f.count("SELECT count(*) FROM tenant"), 0);
        let log = f.admin_records("tenant_create");
        assert_eq!(log.len(), 1);
        assert_eq!(log[0]["status"], 422);
        assert_eq!(log[0]["target"], Value::Null, "no tenant was made");
    }

    #[test]
    fn a_master_key_at_its_wrap_limit_makes_no_tenant() {
        let f = fixture();
        f.conn()
            .execute(
                "INSERT INTO master_key_use (master_key_id, wraps, since) VALUES (?1, ?2, 1)",
                params![f.master.key().id().bytes(), 1_i64 << 32],
            )
            .expect("at the limit");
        let ops = f.fs.log().len();
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::LimitReached)
        );
        assert_eq!(f.fs.log().len(), ops, "nothing made");
        assert_eq!(f.master_wraps(), 1_i64 << 32, "nothing counted");
        assert_eq!(f.count("SELECT count(*) FROM tenant"), 0);
        assert_eq!(f.admin_log()[0]["status"], 503);
    }

    /// The words of the warning a master key's crossing logs.
    const MASTER_WARNING: &str = "a master key has made half the wraps it may make";

    fn master_wraps_at(f: &Fixture, wraps: i64) {
        f.conn()
            .execute(
                "INSERT INTO master_key_use (master_key_id, wraps, since) VALUES (?1, ?2, 1)",
                params![f.master.key().id().bytes(), wraps],
            )
            .expect("a count");
    }

    /// The create whose wrap is the master key's 2^31st logs the warning,
    /// once; the next logs nothing, and both are made.
    #[test]
    fn the_create_that_crosses_half_the_master_keys_limit_warns_once() {
        let f = fixture();
        master_wraps_at(&f, (1_i64 << 31) - 1);
        let (made, log) =
            crate::store::tests::logged(|| f.tenants.create(Actor::Cli, "acme", None));
        made.expect("made: the warning refuses nothing");
        assert_eq!(
            log.matches(MASTER_WARNING).count(),
            1,
            "the crossing: {log}"
        );
        assert!(
            log.contains(&format!("key={}", f.master.key().id())),
            "names the master key: {log}"
        );
        assert!(log.contains("rekey master"), "names the rotation: {log}");
        let (made, log) =
            crate::store::tests::logged(|| f.tenants.create(Actor::Cli, "beta", None));
        made.expect("made");
        assert_eq!(
            log.matches(MASTER_WARNING).count(),
            0,
            "already past: {log}"
        );
        assert_eq!(f.master_wraps(), (1_i64 << 31) + 1, "both counted");
    }

    #[test]
    fn a_create_below_half_the_master_keys_limit_logs_nothing() {
        let f = fixture();
        master_wraps_at(&f, (1_i64 << 31) - 2);
        let (made, log) =
            crate::store::tests::logged(|| f.tenants.create(Actor::Cli, "acme", None));
        made.expect("made");
        assert_eq!(log.matches(MASTER_WARNING).count(), 0, "one short: {log}");
    }

    /// A refused create counts no wrap, so it crosses nothing.
    #[test]
    fn a_refused_create_logs_no_warning() {
        let f = fixture();
        master_wraps_at(&f, (1_i64 << 31) - 1);
        let (made, log) = crate::store::tests::logged(|| f.tenants.create(Actor::Cli, "", None));
        assert_eq!(made, Err(TenantError::BadName), "refused");
        assert_eq!(
            log.matches(MASTER_WARNING).count(),
            0,
            "nothing counted: {log}"
        );
    }

    #[test]
    fn a_negative_wrap_count_is_damage_and_makes_no_tenant() {
        let f = fixture();
        f.conn()
            .execute(
                "INSERT INTO master_key_use (master_key_id, wraps, since) VALUES (?1, -1, 1)",
                [f.master.key().id().bytes()],
            )
            .expect("a damaged count");
        let ops = f.fs.log().len();
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::Io)
        );
        assert_eq!(f.fs.log().len(), ops, "nothing made");
    }

    #[test]
    fn a_name_taken_while_the_directory_is_made_loses_and_leaves_nothing() {
        let f = fixture();
        let other = f.other();
        *f.tenants.hooks.between.lock().expect("hook") = Some(Box::new(move |_| {
            other
                .execute(
                    "INSERT INTO tenant (id, name, created_at, tenant_key_id,
                         wrapped_tenant_key, key_since)
                     VALUES (x'01', 'acme', 1, x'02', x'03', 1)",
                    [],
                )
                .expect("another create wins the name");
        }));
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::NameTaken)
        );
        assert_eq!(f.dirs(), Vec::<OsString>::new(), "its directory is removed");
        assert_eq!(f.master_wraps(), 1, "its wrap is still counted");
        let log = f.admin_log();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0]["status"], 409);
    }

    #[test]
    fn a_create_whose_audit_record_fails_leaves_nothing() {
        let f = fixture();
        f.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::AuditFailed)
        );
        assert_eq!(f.count("SELECT count(*) FROM tenant"), 0);
        assert_eq!(f.dirs(), Vec::<OsString>::new(), "its directory is removed");
    }

    #[test]
    fn a_create_whose_row_cannot_be_written_leaves_nothing() {
        let f = fixture();
        f.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_row BEFORE INSERT ON tenant
                 BEGIN SELECT RAISE(ABORT, 'the disk has failed'); END;",
            )
            .expect("trigger");
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::Io)
        );
        assert_eq!(f.count("SELECT count(*) FROM tenant"), 0);
        assert_eq!(f.dirs(), Vec::<OsString>::new(), "its directory is removed");
    }

    #[test]
    fn a_create_whose_commit_outcome_is_unknown_keeps_its_directory() {
        let f = fixture();
        // The wrap count commits first; the second commit, which adds the
        // row, is kept and then reported as failed, as a lost connection
        // reports a commit the database made.
        f.tenants.fail_registry_commit(2, CommitError::Unknown);
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::Io),
            "a_create_whose_commit_outcome_is_unknown_keeps_its_directory: f.tenants.create(Actor::Cli, \"acme\", None)"
        );
        assert_eq!(
            f.count("SELECT count(*) FROM tenant"),
            1,
            "a_create_whose_commit_outcome_is_unknown_keeps_its_directory: f.count(\"SELECT count(*) FROM tenant\")"
        );
        assert_eq!(
            f.dirs().len(),
            1,
            "the directory made for the kept row stays"
        );
        let id = f.tenants.ids().expect("ids")[0];
        let store = f.tenants.store(id).expect("the kept tenant opens");
        let (found, body) = vcon(UUID, "kept");
        store.create(&caller(), &found, &body).expect("stores");
    }

    #[test]
    fn a_create_whose_commit_rolls_back_leaves_nothing() {
        let f = fixture();
        f.tenants.fail_registry_commit(2, CommitError::RolledBack);
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::Io),
            "a_create_whose_commit_rolls_back_leaves_nothing: f.tenants.create(Actor::Cli, \"acme\", None)"
        );
        assert_eq!(
            f.count("SELECT count(*) FROM tenant"),
            0,
            "a_create_whose_commit_rolls_back_leaves_nothing: f.count(\"SELECT count(*) FROM tenant\")"
        );
        assert_eq!(f.dirs(), Vec::<OsString>::new(), "its directory is removed");
    }

    #[test]
    fn a_refusal_whose_audit_record_fails_is_an_audit_failure() {
        let f = fixture();
        f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::AuditFailed)
        );
    }

    /// The steps of a create that the filesystem sees: the tenant's
    /// directory; the new catalog's WAL and then the tenant's directory
    /// synced when the catalog opens; its objects directory and the sync of
    /// the tenant's directory; start-up recovery's commit synced; the sync
    /// of `tenants/`. The row's commit follows them.
    const CREATE_STEPS: usize = 7;

    #[test]
    fn a_create_writes_its_directories_in_order() {
        let f = fixture();
        let ops = f.fs.log().len();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let dir = f.tenants_dir().join(id.to_string());
        let wal = dir.join("catalog.sqlite-wal");
        assert_eq!(
            f.fs.log()[ops..],
            [
                Op::CreateDir(dir.clone()),
                Op::SyncData(wal.clone()),
                Op::SyncDir(dir.clone()),
                Op::CreateDir(dir.join("objects")),
                Op::SyncDir(dir),
                Op::SyncData(wal),
                Op::SyncDir(f.tenants_dir()),
            ],
            "the WAL is synced, then its directory, before anything else is made"
        );
        assert_eq!(
            f.fs.log().len() - ops,
            CREATE_STEPS,
            "the steps a cut can hit"
        );
    }

    #[test]
    fn a_create_cut_off_at_any_step_leaves_a_whole_tenant_or_none() {
        let uncut = {
            let f = fixture();
            let ops = f.fs.log().len();
            f.tenants.create(Actor::Cli, "acme", None).expect("made");
            f.fs.log()[ops..].to_vec()
        };
        assert_eq!(
            uncut.len(),
            CREATE_STEPS,
            "every step of a create: {uncut:?}"
        );
        for step in 0..=CREATE_STEPS {
            let mut f = fixture();
            f.fs.fail_from(f.fs.log().len() + step);
            let result = f.tenants.create(Actor::Cli, "acme", None);
            assert_eq!(
                result.is_ok(),
                step == CREATE_STEPS,
                "step {step}: {result:?}"
            );
            f.restart();
            match result {
                Ok(id) => {
                    assert!(f.has_row(id), "step {step}");
                    assert_eq!(f.dirs(), [OsString::from(id.to_string())]);
                    let store = f.store(id);
                    drop(store);
                }
                Err(_) => {
                    assert_eq!(f.count("SELECT count(*) FROM tenant"), 0, "step {step}");
                    assert_eq!(f.dirs(), Vec::<OsString>::new(), "step {step}");
                }
            }
        }
    }

    #[test]
    fn a_create_cut_off_before_its_commit_leaves_no_tenant() {
        let mut f = fixture();
        let other = f.other();
        let fs = f.fs.clone();
        *f.tenants.hooks.between.lock().expect("hook") = Some(Box::new(move |_| {
            fs.fail_from(0);
            other
                .execute_batch(
                    "CREATE TRIGGER dead BEFORE INSERT ON audit
                     BEGIN SELECT RAISE(ABORT, 'the process has died'); END;",
                )
                .expect("trigger");
        }));
        assert!(f.tenants.create(Actor::Cli, "acme", None).is_err());
        assert_eq!(f.dirs().len(), 1, "the dead process removed nothing");
        f.conn()
            .execute_batch("DROP TRIGGER dead")
            .expect("drop trigger");
        f.restart();
        assert_eq!(f.count("SELECT count(*) FROM tenant"), 0);
        assert_eq!(f.dirs(), Vec::<OsString>::new(), "removed at start");
    }

    /// The fixture clock's start, as the creates below begin.
    const START: OffsetDateTime = datetime!(2026-10-23 12:00 UTC);

    /// `START` moved by `nanos` nanoseconds.
    fn start_plus(nanos: i64) -> OffsetDateTime {
        START + time::Duration::nanoseconds(nanos)
    }

    impl Fixture {
        /// The creating rows of the registry: the creates under way.
        fn creating(&self) -> Vec<(TenantId, i64)> {
            self.tenants
                .registry
                .snapshot()
                .expect("a read begins")
                .creating()
                .expect("lists")
        }

        /// Sets the hook between a create's space and its row to move the
        /// clock to `to` and run recovery with `writers`, as another
        /// process recovering at that time would.
        fn recover_between(&self, to: OffsetDateTime, writers: Writers) {
            let clock = self.clock.clone();
            *self.tenants.hooks.between.lock().expect("hook") =
                Some(Box::new(move |tenants: &Tenants| {
                    clock.set(to);
                    tenants.recover(writers).expect("recovery runs");
                }));
        }
    }

    #[test]
    fn a_create_under_way_keeps_its_space_through_recovery_beside_other_writers() {
        let f = fixture();
        f.recover_between(START, Writers::Maybe);
        let id = f
            .tenants
            .create(Actor::Cli, "acme", None)
            .expect("the create commits");
        assert_eq!(f.dirs(), [OsString::from(id.to_string())], "its space kept");
        drop(f.store(id));
    }

    /// Recovery reads the registry's clock once: a create a minute inside
    /// its lease at that reading is kept, though the clock passes the
    /// lease before recovery lists the spaces. Else its space would go
    /// while its creating row stays, and the create would add a tenant
    /// with no space.
    #[test]
    fn recovery_judges_every_creating_row_by_one_reading_of_the_clock() {
        let f = fixture();
        let minute = 60 * 1_000_000_000;
        let clock = f.clock.clone();
        let to = start_plus(pending::WRITE_LEASE - minute);
        // The steps are set in the create's pause, so that recovery's are
        // the next readings: the create reads the clock before it too.
        *f.tenants.hooks.between.lock().expect("hook") =
            Some(Box::new(move |tenants: &Tenants| {
                clock.set(to);
                tenants.step_clock(vec![0, 2 * minute]);
                tenants.recover(Writers::Maybe).expect("recovery runs");
            }));
        let id = f
            .tenants
            .create(Actor::Cli, "acme", None)
            .expect("the create commits");
        assert_eq!(
            f.dirs(),
            [OsString::from(id.to_string())],
            "its space was kept with its row"
        );
        drop(f.store(id));
    }

    #[test]
    fn a_create_just_inside_its_lease_keeps_its_space() {
        let f = fixture();
        f.recover_between(start_plus(pending::WRITE_LEASE - 1), Writers::Maybe);
        let id = f
            .tenants
            .create(Actor::Cli, "acme", None)
            .expect("the create commits");
        assert_eq!(f.dirs(), [OsString::from(id.to_string())], "its space kept");
        drop(f.store(id));
    }

    #[test]
    fn a_create_seen_from_a_clock_behind_is_still_under_way() {
        let f = fixture();
        f.recover_between(start_plus(1 - pending::WRITE_LEASE), Writers::Maybe);
        let id = f
            .tenants
            .create(Actor::Cli, "acme", None)
            .expect("a clock behind within the lease keeps it");
        assert_eq!(f.dirs(), [OsString::from(id.to_string())], "its space kept");
        drop(f.store(id));
    }

    #[test]
    fn a_create_past_its_lease_is_a_leftover_and_adds_no_row() {
        let f = fixture();
        f.recover_between(start_plus(pending::WRITE_LEASE), Writers::Maybe);
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::Io),
            "recovery took its space, so the create is refused"
        );
        assert_eq!(f.count("SELECT count(*) FROM tenant"), 0, "no row");
        assert_eq!(f.dirs(), Vec::<OsString>::new(), "and no space");
        assert_eq!(f.creating(), Vec::new(), "nor a creating row");
    }

    #[test]
    fn a_create_under_way_is_a_leftover_to_a_process_that_holds_the_registry_alone() {
        let f = fixture();
        f.recover_between(START, Writers::None);
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::Io),
            "with no other writer, the space is a leftover's"
        );
        assert_eq!(f.count("SELECT count(*) FROM tenant"), 0, "no row");
        assert_eq!(f.dirs(), Vec::<OsString>::new(), "and no space");
    }

    #[test]
    fn a_create_records_itself_under_way_until_its_row() {
        let f = fixture();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let into = seen.clone();
        *f.tenants.hooks.between.lock().expect("hook") =
            Some(Box::new(move |tenants: &Tenants| {
                *into.lock().expect("seen") = tenants
                    .registry
                    .snapshot()
                    .expect("a read begins")
                    .creating()
                    .expect("lists");
            }));
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        assert_eq!(
            *seen.lock().expect("seen"),
            vec![(id, nanos(START))],
            "between its space and its row, the create is under way"
        );
        assert_eq!(f.creating(), Vec::new(), "the row's commit drops it");
    }

    #[test]
    fn a_create_refused_for_its_name_leaves_no_creating_row() {
        let f = fixture();
        f.tenants.create(Actor::Cli, "acme", None).expect("made");
        assert_eq!(
            f.tenants.create(Actor::Cli, "acme", None),
            Err(TenantError::NameTaken),
            "the name is taken at the first step"
        );
        assert_eq!(f.creating(), Vec::new(), "a first-step refusal adds none");
        let other = f.other();
        *f.tenants.hooks.between.lock().expect("hook") = Some(Box::new(move |_| {
            other
                .execute(
                    "INSERT INTO tenant (id, name, created_at, tenant_key_id,
                         wrapped_tenant_key, key_since)
                     VALUES (x'01', 'beta', 1, x'02', x'03', 1)",
                    [],
                )
                .expect("another create wins the name");
        }));
        assert_eq!(
            f.tenants.create(Actor::Cli, "beta", None),
            Err(TenantError::NameTaken),
            "another create took the name before the row"
        );
        assert_eq!(f.creating(), Vec::new(), "nor a refusal at the row");
    }

    #[test]
    fn a_create_whose_row_fails_leaves_no_creating_row() {
        let f = fixture();
        f.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_tenant BEFORE INSERT ON tenant
                 BEGIN SELECT RAISE(ABORT, 'no row'); END;",
            )
            .expect("trigger");
        assert!(
            f.tenants.create(Actor::Cli, "acme", None).is_err(),
            "the row cannot be written"
        );
        assert_eq!(f.creating(), Vec::new(), "the failed create drops it");
        assert_eq!(f.dirs(), Vec::<OsString>::new(), "and its space");
    }

    #[test]
    fn recovery_beside_other_writers_removes_a_space_with_no_row_and_no_create() {
        let f = fixture();
        let kept = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let orphan = TenantId::generate();
        f.fs.create_dir_all(&f.tenants_dir().join(orphan.to_string()))
            .expect("a directory");
        f.tenants.recover(Writers::Maybe).expect("recovery runs");
        assert_eq!(
            f.dirs(),
            [OsString::from(kept.to_string())],
            "no create is under way for the orphan"
        );
    }

    #[test]
    fn recovery_drops_only_the_creating_rows_past_their_lease() {
        let f = fixture();
        {
            let mut tx = f.tenants.registry.immediate().expect("a write begins");
            tx.add_creating(TenantId([1; 16]), nanos(START) - pending::WRITE_LEASE)
                .expect("adds");
            tx.add_creating(TenantId([2; 16]), nanos(START) - pending::WRITE_LEASE + 1)
                .expect("adds");
            tx.commit().expect("commits");
        }
        f.tenants.recover(Writers::Maybe).expect("recovery runs");
        assert_eq!(
            f.creating(),
            vec![(TenantId([2; 16]), nanos(START) - pending::WRITE_LEASE + 1)],
            "the row inside the lease is a create under way"
        );
        f.tenants.recover(Writers::None).expect("recovery runs");
        assert_eq!(f.creating(), Vec::new(), "alone, every row is a leftover's");
    }

    /// The recovery a running server repeats at each sweep: the leftover
    /// space goes without a restart, and the tenant's Store is recovered
    /// as one other writers may be using.
    #[test]
    fn a_running_server_s_recovery_removes_a_space_with_no_row_and_keeps_the_rest() {
        let f = fixture();
        let kept = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let orphan = TenantId::generate();
        let tenants = f.tenants_dir();
        for name in [orphan.to_string(), "notes".to_owned()] {
            f.fs.create_dir_all(&tenants.join(name))
                .expect("a directory");
        }
        f.tenants.recover_all().expect("recovery runs");
        assert_eq!(
            f.dirs(),
            [OsString::from(kept.to_string()), OsString::from("notes")],
            "the space with no row goes; the tenant and a name not ours stay"
        );
        drop(f.store(kept));
    }

    #[test]
    fn a_running_server_s_recovery_keeps_a_write_under_way_in_this_process() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let store = f.tenants.store(id).expect("its store");
        let (arrive, arrived) = std::sync::mpsc::channel();
        let (go, went) = std::sync::mpsc::channel::<()>();
        let wait = std::time::Duration::from_secs(60);
        store.on_between(Box::new(move || {
            arrive.send(()).expect("the test waits");
            went.recv_timeout(wait).expect("the test says go on");
        }));
        let (found, body) =
            crate::store::testing::vcon("0199e5c6-0d7a-7c11-8000-0000000000a1", "under way");
        let who = crate::store::Caller {
            key: crate::ids::KeyId([3; 8]),
        };
        std::thread::scope(|s| {
            let writing = s.spawn(|| store.create(&who, &found, &body));
            arrived.recv_timeout(wait).expect("the write is under way");
            f.tenants.recover_all().expect("recovery runs mid-write");
            go.send(()).expect("the write waits");
            writing.join().expect("joins").expect("the write commits");
        });
        store.get(&who, found.uuid).expect("its object was kept");
    }

    #[test]
    fn opening_removes_only_tenant_directories_with_no_row() {
        let mut f = fixture();
        let kept = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let orphan = TenantId::generate();
        let tenants = f.tenants_dir();
        for name in [orphan.to_string(), "notes".to_owned()] {
            f.fs.create_dir_all(&tenants.join(name))
                .expect("a directory");
        }
        f.fs.sync_dir(&tenants).expect("sync");
        f.restart();
        assert_eq!(
            f.dirs(),
            [OsString::from(kept.to_string()), OsString::from("notes")]
        );
        drop(f.store(kept));
    }

    /// The server's registry opens each tenant's Store with recovery, so a
    /// crash's leftovers in it go once the tenant is next used.
    #[test]
    fn a_servers_registry_opens_each_store_with_recovery() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let objects = f.tenants_dir().join(id.to_string()).join("objects");
        let leftover = format!("{}.tmp", VersionId([0x0e; 16]));
        f.fs.write_new(&objects.join(&leftover), b"x")
            .expect("write");
        let tenants = f.open().expect("opens again");
        drop(tenants.store(id).expect("its store"));
        assert!(
            !f.fs
                .list(&objects)
                .expect("list")
                .contains(&OsString::from(leftover)),
            "the leftover is removed"
        );
    }

    /// A command beside a running server must not take a create or a
    /// write the server has in progress for a crash's leftovers, in the
    /// registry or in a tenant's store.
    #[test]
    fn opening_beside_a_server_removes_nothing() {
        let f = fixture();
        let kept = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let orphan = TenantId::generate();
        let tenants = f.tenants_dir();
        f.fs.create_dir_all(&tenants.join(orphan.to_string()))
            .expect("a directory");
        f.fs.sync_dir(&tenants).expect("sync");
        let in_progress = tenants
            .join(kept.to_string())
            .join("objects")
            .join(format!("{}.tmp", VersionId([0x0e; 16])));
        f.fs.write_new(&in_progress, b"x").expect("write");
        let beside =
            Tenants::open_beside(f.dir.path(), f.master.key(), f.fs.clone(), f.clock.clone())
                .expect("opens beside");
        let mut expected = [
            OsString::from(kept.to_string()),
            OsString::from(orphan.to_string()),
        ];
        expected.sort();
        assert_eq!(f.dirs(), expected);
        drop(beside.store(kept).expect("its store"));
        assert!(
            f.fs.list(in_progress.parent().expect("objects"))
                .expect("list")
                .contains(&OsString::from(in_progress.file_name().expect("name"))),
            "the write in progress stays"
        );
    }

    /// The `synchronous` setting of a tenant catalog's connection: 1 is
    /// NORMAL (a group sync after COMMIT), 2 is FULL (COMMIT syncs).
    fn synchronous(store: &crate::store::Store) -> i64 {
        store
            .conn_for_test()
            .pragma_query_value(None, "synchronous", |r| r.get(0))
            .expect("reads synchronous")
    }

    /// A tenant served from a data directory with local objects, the
    /// default, syncs its commits in groups: the serving open holds the
    /// directory and runs recovery. (Release 0.4.18 opened it as a command
    /// beside a server does, and every commit synced inside COMMIT.)
    #[test]
    fn a_served_tenant_with_local_objects_syncs_its_commits_in_groups() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let store = f.tenants.store(id).expect("its store");
        assert_eq!(
            synchronous(&store),
            1,
            "NORMAL: the served tenant's commits share a group sync"
        );
    }

    /// A tenant opened beside a server keeps synchronous FULL: its commits
    /// are durable before the server can read them.
    #[test]
    fn a_tenant_opened_beside_a_server_syncs_inside_commit() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        drop(f.tenants);
        let beside =
            Tenants::open_beside(f.dir.path(), f.master.key(), f.fs.clone(), f.clock.clone())
                .expect("opens beside");
        let store = beside.store(id).expect("its store");
        assert_eq!(
            synchronous(&store),
            2,
            "FULL: a command beside a server syncs inside COMMIT"
        );
    }

    /// A served tenant's create waits for the group sync of its WAL, which
    /// the crash filesystem holds; under synchronous FULL no such sync is
    /// made and nothing would be held.
    #[test]
    fn a_served_tenant_s_create_waits_for_the_group_sync() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let store = f.tenants.store(id).expect("its store");
        let caller = Caller {
            key: Key::generate().expect("caller key").id(),
        };
        let (found, body) = vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc07", "first");
        f.fs.hold_syncs();
        std::thread::scope(|t| {
            let creating = t.spawn(|| store.create(&caller, &found, &body));
            f.fs.await_held(1);
            assert!(!creating.is_finished(), "no answer while the sync is held");
            f.fs.release_syncs();
            assert!(
                matches!(creating.join().expect("ends"), Ok(Created::New(_))),
                "answered after the group sync"
            );
        });
    }

    /// A caller with a key of its own, for a Store's writes.
    fn a_caller() -> Caller {
        Caller {
            key: Key::generate().expect("caller key").id(),
        }
    }

    /// A vCon numbered `n`, with its body.
    fn numbered(n: usize, subject: &str) -> (vcon::read::Inspection, Vec<u8>) {
        vcon(&format!("01a07da8-c2bb-83e5-b9a2-27900000{n:04}"), subject)
    }

    /// The WAL of tenant `id`, whose syncs the crash filesystem counts.
    fn wal_of(f: &Fixture, id: TenantId) -> PathBuf {
        f.tenants_dir()
            .join(id.to_string())
            .join("catalog.sqlite-wal")
    }

    /// A served tenant, made, and its Store.
    fn served(f: &Fixture, name: &str) -> (TenantId, Arc<crate::store::Store>) {
        let id = f.tenants.create(Actor::Cli, name, None).expect("made");
        (id, f.tenants.store(id).expect("its store"))
    }

    /// `writers` creates at once on one served tenant whose syncs are
    /// held: every one of them waits for a sync of the WAL, none is
    /// answered until the syncs go on, then each is. Returns the WAL syncs
    /// made, from the hold on.
    fn writers_at_once(writers: usize) -> usize {
        let f = fixture();
        let (id, store) = served(&f, "acme");
        let caller = a_caller();
        // One create first, so the store holds a reserve of wraps (store.rs
        // WRAP_RESERVE): each create below takes its wrap from it, commits
        // its first transaction without a wait, and waits only for its
        // version's commit, which is what these tests count. A fresh
        // store's first creates would wait in turn behind its reservation.
        let (found, body) = numbered(9999, "primer");
        store.create(&caller, &found, &body).expect("stored");
        let vcons: Vec<_> = (0..writers).map(|n| numbered(n, "first")).collect();
        let before = f.fs.syncs(&wal_of(&f, id));
        f.fs.hold_syncs();
        std::thread::scope(|t| {
            let creating: Vec<_> = vcons
                .iter()
                .map(|(found, body)| t.spawn(|| store.create(&caller, found, body)))
                .collect();
            store.await_sync_waiters(writers);
            for c in &creating {
                assert!(!c.is_finished(), "no answer while the group sync is held");
            }
            f.fs.release_syncs();
            for c in creating {
                assert!(
                    matches!(c.join().expect("ends"), Ok(Created::New(_))),
                    "each answered after a sync that covers it"
                );
            }
        });
        f.fs.syncs(&wal_of(&f, id)) - before
    }

    // Success: every serving open syncs its tenants' commits in groups.

    #[test]
    fn a_registry_opened_in_a_data_directory_serves_for_group_sync() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        drop(f.tenants);
        let tenants = Tenants::open_in(
            f.dir.path(),
            f.master.key(),
            f.fs.clone(),
            f.clock.clone(),
            ObjectPlace::Local,
            &Catalogs::Local,
        )
        .expect("opens as a server does");
        assert_eq!(
            synchronous(&tenants.store(id).expect("its store")),
            1,
            "the server's opener: NORMAL, a group sync"
        );
    }

    #[test]
    fn a_tenant_made_before_a_restart_is_served_for_group_sync() {
        let mut f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.restart();
        assert_eq!(
            synchronous(&f.tenants.store(id).expect("its store")),
            1,
            "after the start: NORMAL"
        );
    }

    #[test]
    fn the_sweep_s_recovery_keeps_a_served_tenant_on_group_sync() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        assert_eq!(f.tenants.recover_all(), Ok(0), "every tenant recovered");
        assert_eq!(
            synchronous(&f.tenants.store(id).expect("its store")),
            1,
            "the sweep opens the tenant as the server does"
        );
    }

    #[test]
    fn one_writer_s_create_makes_two_group_syncs_of_its_tenant() {
        let f = fixture();
        let (id, store) = served(&f, "acme");
        let (found, body) = numbered(1, "first");
        let before = f.fs.syncs(&wal_of(&f, id));
        store.create(&a_caller(), &found, &body).expect("stored");
        assert_eq!(
            f.fs.syncs(&wal_of(&f, id)) - before,
            2,
            "its pending row's commit and its version's, each synced after COMMIT"
        );
    }

    #[test]
    fn one_writer_waits_for_the_group_sync() {
        let made = writers_at_once(1);
        assert_eq!(
            made, 1,
            "one create from the reserve: one waited-for commit, one sync"
        );
    }

    #[test]
    fn two_writers_wait_for_the_group_sync_and_share_it() {
        let made = writers_at_once(2);
        assert!(
            (1..=2).contains(&made),
            "two creates: their syncs shared where they met, {made} made"
        );
    }

    #[test]
    fn eight_writers_wait_for_the_group_sync_and_share_it() {
        let made = writers_at_once(8);
        // The held sync covers the commits written before it began; every
        // other create's commit is written while it is held, since all
        // eight wait before it is let go, so one more sync covers them all.
        assert!(
            (1..=2).contains(&made),
            "eight creates: fewer syncs than their eight waited-for commits, {made} made"
        );
    }

    #[test]
    fn a_served_tenant_s_replace_waits_for_the_group_sync() {
        let f = fixture();
        let (_, store) = served(&f, "acme");
        let caller = a_caller();
        let (found, body) = numbered(1, "first");
        let Ok(Created::New(first)) = store.create(&caller, &found, &body) else {
            panic!("a new vCon")
        };
        let (_, newer) = numbered(1, "second");
        f.fs.hold_syncs();
        std::thread::scope(|t| {
            let replacing = t.spawn(|| store.replace(&caller, first, &found, &newer));
            f.fs.await_held(1);
            assert!(!replacing.is_finished(), "no answer while the sync is held");
            f.fs.release_syncs();
            assert!(replacing.join().expect("ends").is_ok(), "replaced");
        });
    }

    #[test]
    fn a_served_tenant_s_delete_waits_for_the_group_sync() {
        let f = fixture();
        let (_, store) = served(&f, "acme");
        let caller = a_caller();
        let (found, body) = numbered(1, "first");
        store.create(&caller, &found, &body).expect("stored");
        f.fs.hold_syncs();
        std::thread::scope(|t| {
            let deleting = t
                .spawn(|| store.delete(&caller, found.uuid, crate::retention::Retention::Years(7)));
            f.fs.await_held(1);
            assert!(!deleting.is_finished(), "no answer while the sync is held");
            f.fs.release_syncs();
            assert_eq!(deleting.join().expect("ends"), Ok(()), "deleted");
        });
    }

    #[test]
    fn a_served_tenant_s_read_waits_for_the_group_sync_of_its_record() {
        let f = fixture();
        let (_, store) = served(&f, "acme");
        let caller = a_caller();
        let (found, body) = numbered(1, "first");
        store.create(&caller, &found, &body).expect("stored");
        f.fs.hold_syncs();
        std::thread::scope(|t| {
            let reading = t.spawn(|| store.get(&caller, found.uuid));
            f.fs.await_held(1);
            assert!(!reading.is_finished(), "no answer while the sync is held");
            f.fs.release_syncs();
            assert!(reading.join().expect("ends").is_ok(), "read");
        });
    }

    // Failure: a served tenant's failed group sync is a commit whose
    // outcome is unknown, answered Io, and the tenant is refused until the
    // server starts again.

    #[test]
    fn a_served_tenant_whose_group_sync_fails_answers_io() {
        let f = fixture();
        let (_, store) = served(&f, "acme");
        let (found, body) = numbered(1, "first");
        f.fs.fail_syncs();
        assert_eq!(
            store.create(&a_caller(), &found, &body).map(|_| ()),
            Err(StoreError::Io),
            "CommitError::Unknown: the commit may or may not be kept"
        );
    }

    #[test]
    fn a_served_tenant_is_refused_after_a_failed_group_sync() {
        let f = fixture();
        let (_, store) = served(&f, "acme");
        let caller = a_caller();
        let (found, body) = numbered(1, "first");
        f.fs.fail_syncs();
        assert!(
            store.create(&caller, &found, &body).is_err(),
            "the sync failed"
        );
        f.fs.heal_syncs();
        let (other, other_body) = numbered(2, "second");
        assert_eq!(
            store.create(&caller, &other, &other_body).map(|_| ()),
            Err(StoreError::Io),
            "poisoned until the catalog is opened again"
        );
    }

    /// A served open syncs the tenant's WAL before it serves anything: a
    /// WAL that cannot be synced leaves the tenant unserved.
    #[test]
    fn a_served_tenant_whose_wal_cannot_be_synced_at_open_is_not_served() {
        let mut f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.restart();
        f.fs.fail_syncs();
        assert!(
            f.tenants.store(id).is_err(),
            "the open's sync of the WAL failed"
        );
    }

    /// A create whose object cannot be written fails, and its tenant keeps
    /// serving with its group sync.
    #[test]
    fn a_served_tenant_s_create_whose_object_fails_leaves_it_served() {
        let f = fixture();
        let (_, store) = served(&f, "acme");
        let caller = a_caller();
        let (found, body) = numbered(1, "first");
        // The first change is the pending row's group sync; the second is
        // the object's write, which fails.
        f.fs.fail_from(f.fs.log().len() + 1);
        assert!(
            store.create(&caller, &found, &body).is_err(),
            "the write failed"
        );
        f.fs.revive();
        let (other, other_body) = numbered(2, "second");
        assert!(
            matches!(
                store.create(&caller, &other, &other_body),
                Ok(Created::New(_))
            ),
            "served again"
        );
        assert_eq!(synchronous(&store), 1, "still NORMAL");
    }

    #[test]
    fn a_failed_group_sync_refuses_only_its_own_tenant() {
        let f = fixture();
        let (_, first) = served(&f, "acme");
        let (_, second) = served(&f, "globex");
        let caller = a_caller();
        let (found, body) = numbered(1, "first");
        f.fs.fail_syncs();
        assert!(
            first.create(&caller, &found, &body).is_err(),
            "the sync failed"
        );
        f.fs.heal_syncs();
        assert!(
            matches!(second.create(&caller, &found, &body), Ok(Created::New(_))),
            "another tenant has a WAL and a sync of its own"
        );
    }

    #[test]
    fn a_served_tenant_s_read_whose_record_sync_fails_is_refused() {
        let f = fixture();
        let (_, store) = served(&f, "acme");
        let caller = a_caller();
        let (found, body) = numbered(1, "first");
        store.create(&caller, &found, &body).expect("stored");
        f.fs.fail_syncs();
        assert_eq!(
            store.get(&caller, found.uuid).map(|_| ()),
            Err(StoreError::Io),
            "a read whose record may be lost is not answered"
        );
    }

    #[test]
    fn a_served_tenant_s_replace_whose_sync_fails_answers_io() {
        let f = fixture();
        let (_, store) = served(&f, "acme");
        let caller = a_caller();
        let (found, body) = numbered(1, "first");
        let Ok(Created::New(first)) = store.create(&caller, &found, &body) else {
            panic!("a new vCon")
        };
        let (_, newer) = numbered(1, "second");
        f.fs.fail_syncs();
        assert_eq!(
            store.replace(&caller, first, &found, &newer).map(|_| ()),
            Err(StoreError::Io),
            "the replace's outcome is unknown"
        );
    }

    #[test]
    fn a_served_tenant_s_delete_whose_sync_fails_answers_io() {
        let f = fixture();
        let (_, store) = served(&f, "acme");
        let caller = a_caller();
        let (found, body) = numbered(1, "first");
        store.create(&caller, &found, &body).expect("stored");
        f.fs.fail_syncs();
        assert_eq!(
            store.delete(&caller, found.uuid, crate::retention::Retention::Years(7)),
            Err(StoreError::Io),
            "the delete's outcome is unknown"
        );
    }

    #[test]
    fn a_served_tenant_s_close_after_a_failed_group_sync_says_so() {
        let f = fixture();
        let (_, store) = served(&f, "acme");
        let (found, body) = numbered(1, "first");
        f.fs.fail_syncs();
        assert!(
            store.create(&a_caller(), &found, &body).is_err(),
            "the sync failed"
        );
        assert_eq!(store.close(), Err(StoreError::Io), "a commit may be lost");
    }

    #[test]
    fn a_restart_serves_a_tenant_again_after_its_failed_group_sync() {
        let mut f = fixture();
        let (id, store) = served(&f, "acme");
        let caller = a_caller();
        let (found, body) = numbered(1, "first");
        f.fs.fail_syncs();
        assert!(
            store.create(&caller, &found, &body).is_err(),
            "the sync failed"
        );
        drop(store);
        f.fs.heal_syncs();
        f.restart();
        let store = f.tenants.store(id).expect("its store");
        match store.get(&caller, found.uuid) {
            Ok(stored) => assert_eq!(stored.body, body, "whole"),
            Err(StoreError::NotFound) => {}
            other => panic!("half a vCon after the restart: {other:?}"),
        }
        let (other, other_body) = numbered(2, "second");
        assert!(
            matches!(
                store.create(&caller, &other, &other_body),
                Ok(Created::New(_))
            ),
            "served again"
        );
    }

    #[test]
    fn the_sweep_counts_a_tenant_whose_recovery_sync_fails() {
        let f = fixture();
        f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.fs.fail_syncs();
        assert_eq!(
            f.tenants.recover_all(),
            Ok(1),
            "a tenant whose catalog cannot be synced is counted as not recovered"
        );
    }

    // Edge: the openers beside a server, and more than one Store at once.

    #[test]
    fn a_registry_opened_beside_in_a_data_directory_syncs_inside_commit() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        drop(f.tenants);
        let beside = Tenants::open_beside_in(
            f.dir.path(),
            f.master.key(),
            f.fs.clone(),
            f.clock.clone(),
            ObjectPlace::Local,
            &Catalogs::Local,
        )
        .expect("opens beside");
        assert_eq!(
            synchronous(&beside.store(id).expect("its store")),
            2,
            "FULL"
        );
    }

    #[test]
    fn a_tenant_s_store_asked_for_twice_is_one_store_on_group_sync() {
        let f = fixture();
        let (id, first) = served(&f, "acme");
        let second = f.tenants.store(id).expect("its store again");
        assert!(Arc::ptr_eq(&first, &second), "one Store per tenant");
        assert_eq!(synchronous(&second), 1, "NORMAL");
    }

    #[test]
    fn a_beside_tenant_s_create_waits_for_no_group_sync() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let wal = wal_of(&f, id);
        drop(f.tenants);
        let beside =
            Tenants::open_beside(f.dir.path(), f.master.key(), f.fs.clone(), f.clock.clone())
                .expect("opens beside");
        let store = beside.store(id).expect("its store");
        let (found, body) = numbered(1, "first");
        let before = f.fs.syncs(&wal);
        store.create(&a_caller(), &found, &body).expect("stored");
        assert_eq!(
            f.fs.syncs(&wal) - before,
            0,
            "FULL: SQLite syncs inside COMMIT, never through the group sync"
        );
    }

    #[test]
    fn two_served_tenants_each_have_a_group_sync_of_their_own() {
        let f = fixture();
        let (_, first) = served(&f, "acme");
        let (_, second) = served(&f, "globex");
        let caller = a_caller();
        let (a, a_body) = numbered(1, "first");
        let (b, b_body) = numbered(2, "second");
        f.fs.hold_syncs();
        std::thread::scope(|t| {
            let one = t.spawn(|| first.create(&caller, &a, &a_body));
            let two = t.spawn(|| second.create(&caller, &b, &b_body));
            f.fs.await_held(2);
            f.fs.release_syncs();
            assert!(one.join().expect("ends").is_ok(), "the first tenant's");
            assert!(two.join().expect("ends").is_ok(), "the second tenant's");
        });
    }

    #[test]
    fn a_served_and_a_beside_store_of_one_tenant_keep_their_own_settings() {
        let f = fixture();
        let (id, served_store) = served(&f, "acme");
        let beside =
            Tenants::open_beside(f.dir.path(), f.master.key(), f.fs.clone(), f.clock.clone())
                .expect("opens beside");
        let beside_store = beside.store(id).expect("its store");
        assert_eq!(synchronous(&served_store), 1, "the server's: NORMAL");
        assert_eq!(synchronous(&beside_store), 2, "the command's: FULL");
    }

    #[test]
    fn an_unknown_tenant_has_no_store() {
        let f = fixture();
        assert_eq!(
            f.tenants.store(TenantId::generate()).err(),
            Some(TenantError::NotFound)
        );
    }

    #[test]
    fn every_request_to_a_tenant_shares_one_store() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let a = f.tenants.store(id).expect("a store");
        let b = f.tenants.store(id).expect("the same store");
        assert!(Arc::ptr_eq(&a, &b));
        let (found, body) = vcon(UUID, "first");
        a.create(&caller(), &found, &body).expect("stored");
        assert_eq!(b.get(&caller(), found.uuid).expect("read").body, body);
    }

    /// The first request opens the Store; one arriving meanwhile waits for
    /// it rather than opening a second.
    #[test]
    fn a_store_is_opened_once_even_by_requests_at_the_same_time() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let (opening, is_opening) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        *f.tenants.hooks.opening.lock().expect("hook") = Some(Box::new(move || {
            opening.send(()).expect("send");
            wait.recv_timeout(std::time::Duration::from_secs(30))
                .expect("go");
        }));
        // Everything the threads wait on is moved into the scope, so a
        // failed assertion drops it and the threads end instead of hanging.
        let tenants = &f.tenants;
        std::thread::scope(move |s| {
            let first = s.spawn(move || tenants.store(id).expect("the first"));
            is_opening
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the first is opening");
            let (second_done, second) = std::sync::mpsc::channel();
            s.spawn(move || {
                second_done
                    .send(tenants.store(id).expect("the second"))
                    .expect("send");
            });
            assert!(
                second
                    .recv_timeout(std::time::Duration::from_millis(100))
                    .is_err(),
                "the second waits while the first opens"
            );
            go.send(()).expect("go");
            let first = first.join().expect("the first returns");
            let second = second
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("the second returns");
            assert!(Arc::ptr_eq(&first, &second));
        });
    }

    #[test]
    fn a_tenant_key_that_does_not_unwrap_opens_no_store() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.conn()
            .execute(
                "UPDATE tenant SET wrapped_tenant_key = x'00' WHERE id = ?1",
                [id.0],
            )
            .expect("damage the wrapped key");
        assert_eq!(f.tenants.store(id).err(), Some(TenantError::Io));
    }

    #[test]
    fn draining_refuses_new_requests_and_waits_for_those_in_flight() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let (found, body) = vcon(UUID, "first");
        let held = f.tenants.store(id).expect("a request in flight");
        std::thread::scope(|s| {
            let (done, drained) = std::sync::mpsc::channel();
            let tenants = &f.tenants;
            s.spawn(move || {
                tenants.drain(id).expect("drains");
                done.send(()).expect("send");
            });
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while f.tenants.store(id).is_ok() {
                assert!(std::time::Instant::now() < deadline, "never closing");
                std::thread::yield_now();
            }
            assert_eq!(f.tenants.store(id).err(), Some(TenantError::Closing));
            assert!(
                drained
                    .recv_timeout(std::time::Duration::from_millis(100))
                    .is_err(),
                "the drain waits for the request in flight"
            );
            held.create(&caller(), &found, &body)
                .expect("the request in flight finishes");
            drop(held);
            drained
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("the drain ends once the last handle is dropped");
        });
        assert_eq!(f.tenants.store(id).err(), Some(TenantError::Closing));
    }

    #[test]
    fn a_tenant_no_request_opened_drains_at_once() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.tenants.drain(id).expect("drains");
        assert_eq!(f.tenants.store(id).err(), Some(TenantError::Closing));
    }

    impl Fixture {
        /// The tenant's own retention period, as its row holds it.
        fn own_retention(&self, id: TenantId) -> Option<String> {
            self.conn()
                .query_row("SELECT retention FROM tenant WHERE id = ?1", [id.0], |r| {
                    r.get(0)
                })
                .expect("a row")
        }

        /// A second connection to the tenant's catalog.
        pub(crate) fn tenant_catalog(&self, id: TenantId) -> Connection {
            let catalog_key = envelope::catalog_key(&self.tenant_key(id)).expect("catalog key");
            catalog::open(
                &self
                    .tenants_dir()
                    .join(id.to_string())
                    .join("catalog.sqlite"),
                &catalog_key,
                "",
            )
            .expect("the tenant's catalog")
        }

        /// The records with this action in the admin log.
        pub(crate) fn admin_records(&self, action: &str) -> Vec<Value> {
            self.admin_log()
                .into_iter()
                .filter(|r| r["action"] == action)
                .collect()
        }
    }

    /// The rule the sweep and `check` both apply.
    #[test]
    fn retention_falls_back_to_the_server_default_when_unset() {
        let info = |retention| TenantInfo {
            id: TenantId([1; 16]),
            name: "acme".to_owned(),
            retention,
            metadata: Metadata::None,
            created_at: datetime!(2026-10-23 12:00 UTC),
        };
        assert_eq!(
            info(None).kept_for(Retention::Years(7)),
            Retention::Years(7)
        );
        assert_eq!(
            info(Some(Retention::Days(90))).kept_for(Retention::Years(7)),
            Retention::Days(90)
        );
    }

    #[test]
    fn a_tenant_retention_is_read_afresh_and_not_recorded() {
        let f = fixture();
        let lab = f
            .tenants
            .create(Actor::Cli, "lab", Some(Retention::Months(18)))
            .expect("made");
        let acme = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let records = f.tenants.admin_records().len();

        assert_eq!(f.tenants.retention(lab), Ok(Some(Retention::Months(18))));
        assert_eq!(f.tenants.retention(acme), Ok(None));
        f.tenants
            .set_retention(Actor::Cli, acme, Some(Retention::Days(0)))
            .expect("changed");
        assert_eq!(f.tenants.retention(acme), Ok(Some(Retention::Days(0))));
        assert_eq!(
            f.tenants.retention(TenantId([0xee; 16])),
            Err(TenantError::NotFound)
        );
        assert_eq!(
            f.tenants.admin_records().len(),
            records + 1,
            "only the retention change is recorded"
        );
        f.tenants
            .conn_for_test()
            .execute("UPDATE tenant SET retention = '7w' WHERE id = ?1", [lab.0])
            .expect("damaged");
        assert_eq!(
            f.tenants.retention(lab),
            Err(TenantError::Io),
            "a period that does not read back is damage"
        );
    }

    #[test]
    fn ids_names_every_tenant_and_records_nothing() {
        let f = fixture();
        let a = f.tenants.create(Actor::Cli, "a", None).expect("made");
        let b = f.tenants.create(Actor::Cli, "b", None).expect("made");
        let records = f.tenants.admin_records().len();

        let mut ids = f.tenants.ids().expect("ids");
        ids.sort_by_key(|id| id.0);
        let mut made = vec![a, b];
        made.sort_by_key(|id| id.0);

        assert_eq!(ids, made);
        assert_eq!(f.tenants.admin_records().len(), records, "nothing recorded");
    }

    #[test]
    fn list_shows_every_tenant_by_name_and_is_recorded() {
        let f = fixture();
        assert_eq!(f.tenants.list(Actor::Cli), Ok(Vec::new()));
        let lab = f
            .tenants
            .create(Actor::Cli, "lab", Some(Retention::Days(90)))
            .expect("made");
        f.clock.set(datetime!(2026-10-23 13:00 UTC));
        let acme = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        assert_eq!(
            f.tenants.list(Actor::Cli),
            Ok(vec![
                TenantInfo {
                    id: acme,
                    name: "acme".to_owned(),
                    retention: None,
                    metadata: Metadata::None,
                    created_at: datetime!(2026-10-23 13:00 UTC),
                },
                TenantInfo {
                    id: lab,
                    name: "lab".to_owned(),
                    retention: Some(Retention::Days(90)),
                    metadata: Metadata::None,
                    created_at: datetime!(2026-10-23 12:00 UTC),
                },
            ])
        );
        let lists = f.admin_records("tenant_list");
        assert_eq!(lists.len(), 2, "one record per list");
        for record in lists {
            assert_eq!(record["actor"], "cli");
            assert_eq!(record["status"], 200);
            assert_eq!(record["target"], Value::Null);
        }
    }

    #[test]
    fn a_stored_period_that_does_not_read_back_is_damage() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.conn()
            .execute("UPDATE tenant SET retention = '7w' WHERE id = ?1", [id.0])
            .expect("damage the period");
        assert_eq!(f.tenants.list(Actor::Cli), Err(TenantError::Io));
    }

    #[test]
    fn a_list_whose_record_fails_shows_nothing() {
        let f = fixture();
        f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
        assert_eq!(f.tenants.list(Actor::Cli), Err(TenantError::AuditFailed));
    }

    #[test]
    fn a_retention_change_is_kept_and_recorded_in_both_logs() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.clock.set(datetime!(2026-10-23 13:00 UTC));
        f.tenants
            .set_retention(Actor::Cli, id, Some(Retention::Months(18)))
            .expect("set");
        assert_eq!(f.own_retention(id).as_deref(), Some("18m"));
        f.tenants
            .set_retention(Actor::Cli, id, None)
            .expect("back to the default");
        assert_eq!(f.own_retention(id), None);

        let admin = f.admin_records("tenant_retention");
        assert_eq!(admin.len(), 2);
        for record in &admin {
            assert_eq!(record["actor"], "cli");
            assert_eq!(record["target"], id.to_string());
            assert_eq!(record["status"], 200);
            assert_eq!(record["at"], "2026-10-23T13:00:00Z");
        }
        let copies: Vec<Value> = exported(&f.tenant_catalog(id), None)
            .into_iter()
            .filter(|r| r["action"] == "retention")
            .collect();
        assert_eq!(copies.len(), 2, "a copy in the tenant's log for each");
        for record in &copies {
            assert_eq!(record["actor"], "cli");
            assert_eq!(record["target"], id.to_string());
            assert_eq!(record["status"], 200);
        }
    }

    impl Fixture {
        /// The tenant's metadata level, as its row holds it.
        fn own_metadata(&self, id: TenantId) -> Option<String> {
            self.conn()
                .query_row("SELECT metadata FROM tenant WHERE id = ?1", [id.0], |r| {
                    r.get(0)
                })
                .expect("a row")
        }
    }

    /// A tenant's level is `none` until set; a change is kept, shown in
    /// the list, and recorded in the admin log and the tenant's own.
    #[test]
    fn a_metadata_level_is_none_until_set_and_each_change_is_recorded() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        assert_eq!(
            f.tenants.metadata(id),
            Ok(Metadata::None),
            "a new tenant is at none"
        );
        assert_eq!(f.own_metadata(id), None, "NULL is none");
        f.clock.set(datetime!(2026-10-23 13:00 UTC));
        f.tenants
            .set_metadata(Actor::Cli, id, Metadata::Full)
            .expect("set");
        assert_eq!(f.tenants.metadata(id), Ok(Metadata::Full), "the level set");
        assert_eq!(
            f.own_metadata(id).as_deref(),
            Some("full"),
            "the row holds the level's name"
        );
        let listed = f.tenants.list(Actor::Cli).expect("lists");
        assert_eq!(listed[0].to_json()["metadata"], "full", "shown in the list");
        f.tenants
            .set_metadata(Actor::Cli, id, Metadata::None)
            .expect("back to none");
        assert_eq!(f.own_metadata(id), None, "none is NULL again");
        assert_eq!(f.tenants.metadata(id), Ok(Metadata::None), "back to none");

        let admin = f.admin_records("tenant_metadata");
        assert_eq!(admin.len(), 2, "one admin record per change");
        for record in &admin {
            assert_eq!(record["actor"], "cli", "the command line made the change");
            assert_eq!(
                record["target"],
                id.to_string(),
                "the record names the tenant"
            );
            assert_eq!(record["status"], 200, "the change succeeded");
            assert_eq!(record["at"], "2026-10-23T13:00:00Z", "at the clock's time");
        }
        let copies: Vec<Value> = exported(&f.tenant_catalog(id), None)
            .into_iter()
            .filter(|r| r["action"] == "metadata")
            .collect();
        assert_eq!(copies.len(), 2, "a copy in the tenant's log for each");
    }

    #[test]
    fn a_metadata_change_for_an_unknown_or_closing_tenant_is_refused() {
        let f = fixture();
        let unknown = TenantId::generate();
        assert_eq!(
            f.tenants
                .set_metadata(Actor::Cli, unknown, Metadata::Counts),
            Err(TenantError::NotFound),
            "no tenant has the id"
        );
        assert_eq!(
            f.tenants.metadata(unknown),
            Err(TenantError::NotFound),
            "nor a level"
        );
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.tenants.drain(id).expect("drains");
        assert_eq!(
            f.tenants.set_metadata(Actor::Cli, id, Metadata::Counts),
            Err(TenantError::Closing),
            "a closing tenant's level does not change"
        );
        assert_eq!(f.own_metadata(id), None, "unchanged");
        let statuses: Vec<Value> = f
            .admin_records("tenant_metadata")
            .iter()
            .map(|r| r["status"].clone())
            .collect();
        assert_eq!(
            statuses,
            [404, 503],
            "both refusals are recorded, each with its status"
        );
    }

    /// A level this build does not know is damage, never taken as `none`.
    #[test]
    fn a_stored_metadata_level_this_build_does_not_know_is_an_error() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.conn()
            .execute("UPDATE tenant SET metadata = 'most' WHERE id = ?1", [id.0])
            .expect("update");
        assert_eq!(
            f.tenants.metadata(id),
            Err(TenantError::Io),
            "an unknown level is an error"
        );
    }

    /// A registry made at schema version 2 gains the column at version 3,
    /// every tenant at `none`; one made at version 1 does too.
    #[test]
    fn an_older_registry_gains_the_metadata_column() {
        for from in [1, 2] {
            let mut f = fixture();
            let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
            f.conn()
                .execute_batch(&format!(
                    "ALTER TABLE tenant DROP COLUMN pending_wrapped_kek;
                     ALTER TABLE tenant DROP COLUMN pending_wrap_ref;
                     ALTER TABLE tenant DROP COLUMN wrapped_kek;
                     ALTER TABLE tenant DROP COLUMN wrap_ref;
                     ALTER TABLE tenant DROP COLUMN role_cap;
                     ALTER TABLE tenant DROP COLUMN metadata; DROP TABLE membership;
                     DROP TABLE user_account; DROP TABLE tenant_setting;
                     DROP TABLE session; DROP TABLE tenant_limit;
                     ALTER TABLE api_key DROP COLUMN last_used_at;
                     ALTER TABLE api_key DROP COLUMN expires_at;
                     DROP INDEX audit_n; DROP INDEX audit_closes; DROP TABLE audit_chain;
                     DROP TABLE audit_checkpoint; DROP TABLE audit_signing_key;
                     DROP TABLE server_checkpoint; DROP TABLE audit_deployment;
                     PRAGMA user_version = {from};"
                ))
                .expect("back to the old schema");
            f.restart();
            let version: i64 = f
                .conn()
                .pragma_query_value(None, "user_version", |r| r.get(0))
                .expect("version");
            assert_eq!(version, catalog::SCHEMA_VERSION, "from {from}");
            assert_eq!(f.tenants.metadata(id), Ok(Metadata::None), "from {from}");
            f.tenants
                .set_metadata(Actor::Cli, id, Metadata::Counts)
                .expect("the column is there");
        }
    }

    #[test]
    fn a_retention_change_for_an_unknown_tenant_is_not_found() {
        let f = fixture();
        let id = TenantId::generate();
        assert_eq!(
            f.tenants
                .set_retention(Actor::Cli, id, Some(Retention::Years(1))),
            Err(TenantError::NotFound)
        );
        let admin = f.admin_records("tenant_retention");
        assert_eq!(admin.len(), 1);
        assert_eq!(admin[0]["status"], 404);
        assert_eq!(admin[0]["target"], id.to_string());
    }

    #[test]
    fn a_retention_change_for_a_closing_tenant_is_refused() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.tenants.drain(id).expect("drains");
        assert_eq!(
            f.tenants
                .set_retention(Actor::Cli, id, Some(Retention::Years(1))),
            Err(TenantError::Closing)
        );
        assert_eq!(f.own_retention(id), None, "unchanged");
        assert_eq!(f.admin_records("tenant_retention")[0]["status"], 503);
    }

    #[test]
    fn a_retention_change_whose_admin_record_fails_changes_nothing() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
        assert_eq!(
            f.tenants
                .set_retention(Actor::Cli, id, Some(Retention::Years(1))),
            Err(TenantError::AuditFailed)
        );
        assert_eq!(f.own_retention(id), None, "unchanged");
        let copies = exported(&f.tenant_catalog(id), None)
            .into_iter()
            .filter(|r| r["action"] == "retention")
            .count();
        assert_eq!(copies, 0, "no copy of a change that was not made");
    }

    /// The change commits with its admin record; a failed copy in the
    /// tenant's log leaves the change standing and answers AuditFailed.
    #[test]
    fn a_retention_change_whose_tenant_copy_fails_stands() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.tenant_catalog(id)
            .execute_batch(
                "CREATE TRIGGER dead BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
        assert_eq!(
            f.tenants
                .set_retention(Actor::Cli, id, Some(Retention::Years(10))),
            Err(TenantError::AuditFailed)
        );
        assert_eq!(
            f.own_retention(id).as_deref(),
            Some("10y"),
            "the change stands"
        );
        assert_eq!(f.admin_records("tenant_retention")[0]["status"], 200);
    }

    /// A tenant with one vCon stored.
    fn with_vcon(f: &Fixture) -> TenantId {
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let (found, body) = vcon(UUID, "first");
        f.tenants
            .store(id)
            .expect("its store")
            .create(&caller(), &found, &body)
            .expect("stored");
        id
    }

    fn hold(f: &Fixture, id: TenantId) {
        f.tenant_catalog(id)
            .execute("UPDATE vcon SET hold = 1", [])
            .expect("a hold");
    }

    /// Waits until the tenant refuses new requests.
    fn until_closing(f: &Fixture, id: TenantId) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while f.tenants.store(id).is_ok() {
            assert!(std::time::Instant::now() < deadline, "never closing");
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_tenant_already_closing_cannot_be_drained_again() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.tenants.drain(id).expect("drains");
        assert_eq!(f.tenants.drain(id).err(), Some(TenantError::Closing));
    }

    #[test]
    fn removing_an_unknown_tenant_is_not_found() {
        let f = fixture();
        let id = TenantId::generate();
        assert_eq!(
            f.tenants.remove(Actor::Cli, id, Removal::Empty),
            Err(TenantError::NotFound)
        );
        assert_eq!(f.tenants.store(id).err(), Some(TenantError::NotFound));
        let records = f.admin_records("tenant_remove");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["status"], 404);
        assert_eq!(records[0]["target"], id.to_string());
    }

    #[test]
    fn an_empty_tenant_is_removed_with_its_key_directory_and_row() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        drop(f.tenants.store(id).expect("opened by a request"));
        f.clock.set(datetime!(2026-10-23 13:00 UTC));
        f.tenants
            .remove(Actor::Cli, id, Removal::Empty)
            .expect("removed");
        assert!(!f.has_row(id), "its row and wrapped key are gone");
        assert_eq!(f.tenants.store(id).err(), Some(TenantError::NotFound));
        assert_eq!(f.dirs(), Vec::<OsString>::new(), "its directory is gone");
        assert_eq!(f.tenants.list(Actor::Cli), Ok(Vec::new()));
        let records = f.admin_records("tenant_remove");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["actor"], "cli");
        assert_eq!(records[0]["target"], id.to_string());
        assert_eq!(records[0]["status"], 204);
        assert_eq!(records[0]["at"], "2026-10-23T13:00:00Z");
    }

    #[test]
    fn an_empty_removal_is_refused_while_any_version_is_kept() {
        let f = fixture();
        let id = with_vcon(&f);
        let uuid = vcon(UUID, "first").0.uuid;
        f.tenants
            .store(id)
            .expect("its store")
            .delete(&caller(), uuid, Retention::Years(7))
            .expect("deleted, so only a hidden version is kept");
        assert_eq!(
            f.tenants.remove(Actor::Cli, id, Removal::Empty),
            Err(TenantError::HoldsVcons)
        );
        assert!(f.has_row(id));
        let store = f.tenants.store(id).expect("still served");
        assert_eq!(store.counts().map(|c| c.versions), Ok(1));
        assert_eq!(f.admin_records("tenant_remove")[0]["status"], 409);
    }

    #[test]
    fn a_forced_removal_takes_the_vcons_too() {
        let f = fixture();
        let id = with_vcon(&f);
        f.tenants
            .remove(Actor::Cli, id, Removal::Force)
            .expect("removed");
        assert!(!f.has_row(id));
        assert_eq!(f.dirs(), Vec::<OsString>::new());
    }

    #[test]
    fn a_forced_removal_is_refused_while_a_uuid_is_held() {
        let f = fixture();
        let id = with_vcon(&f);
        hold(&f, id);
        assert_eq!(
            f.tenants.remove(Actor::Cli, id, Removal::Force),
            Err(TenantError::UnderHold)
        );
        assert!(f.has_row(id));
        assert!(f.tenants.store(id).is_ok(), "still served");
        assert_eq!(f.admin_records("tenant_remove")[0]["status"], 409);
    }

    #[test]
    fn overriding_holds_removes_a_held_tenant() {
        let f = fixture();
        let id = with_vcon(&f);
        hold(&f, id);
        f.tenants
            .remove(Actor::Cli, id, Removal::ForceOverridingHolds)
            .expect("removed");
        assert!(!f.has_row(id));
        assert_eq!(f.dirs(), Vec::<OsString>::new());
    }

    /// The removal drains before it looks, so a write that lands meanwhile
    /// makes the tenant non-empty and the removal is refused: the write
    /// is never acknowledged and then lost.
    #[test]
    fn a_write_in_flight_during_an_empty_removal_is_kept() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let (found, body) = vcon(UUID, "first");
        let held = f.tenants.store(id).expect("a request in flight");
        let tenants = &f.tenants;
        let fx = &f;
        let (found_ref, body_ref) = (&found, &body);
        let result = std::thread::scope(move |s| {
            let (done, removed) = std::sync::mpsc::channel();
            s.spawn(move || {
                done.send(tenants.remove(Actor::Cli, id, Removal::Empty))
                    .expect("send");
            });
            until_closing(fx, id);
            assert!(
                removed
                    .recv_timeout(std::time::Duration::from_millis(100))
                    .is_err(),
                "the removal waits for the write"
            );
            held.create(&caller(), found_ref, body_ref)
                .expect("the write is acknowledged");
            drop(held);
            removed
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("the removal ends")
        });
        assert_eq!(result, Err(TenantError::HoldsVcons));
        assert_eq!(
            f.tenants
                .store(id)
                .expect("still served")
                .get(&caller(), found.uuid)
                .expect("the write is kept")
                .body,
            body
        );
    }

    #[test]
    fn a_second_removal_while_one_drains_is_refused() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let held = f.tenants.store(id).expect("a request in flight");
        let tenants = &f.tenants;
        let fx = &f;
        std::thread::scope(move |s| {
            let first = s.spawn(move || tenants.remove(Actor::Cli, id, Removal::Force));
            until_closing(fx, id);
            assert_eq!(
                fx.tenants.remove(Actor::Cli, id, Removal::Empty),
                Err(TenantError::Closing)
            );
            drop(held);
            assert_eq!(first.join().expect("the first returns"), Ok(()));
        });
        let statuses: Vec<Value> = f
            .admin_records("tenant_remove")
            .into_iter()
            .map(|r| r["status"].clone())
            .collect();
        assert_eq!(statuses, [503, 204]);
    }

    #[test]
    fn a_removal_whose_record_fails_removes_nothing() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        f.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
        assert_eq!(
            f.tenants.remove(Actor::Cli, id, Removal::Empty),
            Err(TenantError::AuditFailed)
        );
        assert!(f.has_row(id));
        assert_eq!(f.dirs().len(), 1);
        assert!(f.tenants.store(id).is_ok(), "served again");
    }

    /// The row's commit is the removal; a directory a crash leaves after
    /// it goes at the next start.
    #[test]
    fn a_removal_cut_off_after_its_commit_finishes_at_the_next_start() {
        let mut f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        drop(f.tenants.store(id).expect("opened by a request"));
        f.fs.fail_from(f.fs.log().len());
        assert_eq!(f.tenants.remove(Actor::Cli, id, Removal::Empty), Ok(()));
        assert_eq!(f.dirs().len(), 1, "the dead process removed nothing");
        f.restart();
        assert!(!f.has_row(id));
        assert_eq!(f.dirs(), Vec::<OsString>::new());
    }

    #[test]
    fn removal_deletes_the_directory_on_disk() {
        let dir = tempfile::tempdir().expect("temp dir");
        let tenants = Tenants::open(
            dir.path(),
            Master::new().key(),
            Arc::new(crate::fs::OsFs),
            Arc::new(ManualClock::at(datetime!(2026-10-23 12:00 UTC))),
        )
        .expect("opens");
        let id = tenants.create(Actor::Cli, "acme", None).expect("made");
        let tenant_dir = dir.path().join("tenants").join(id.to_string());
        assert!(tenant_dir.join("catalog.sqlite").is_file());
        tenants
            .remove(Actor::Cli, id, Removal::Empty)
            .expect("removed");
        assert!(!tenant_dir.exists());
    }

    #[test]
    fn two_tenants_keep_the_same_uuid_apart() {
        let f = fixture();
        let a = f.tenants.create(Actor::Cli, "a", None).expect("made");
        let b = f.tenants.create(Actor::Cli, "b", None).expect("made");
        let (found, kept_by_a) = vcon(UUID, "kept by a");
        let (_, kept_by_b) = vcon(UUID, "kept by b");
        let (store_a, store_b) = (
            f.tenants.store(a).expect("a's store"),
            f.tenants.store(b).expect("b's store"),
        );
        assert!(matches!(
            store_a.create(&caller(), &found, &kept_by_a),
            Ok(Created::New(_))
        ));
        assert!(matches!(
            store_b.create(&caller(), &found, &kept_by_b),
            Ok(Created::New(_))
        ));
        let read = |store: &Store| store.get(&caller(), found.uuid).map(|s| s.body);
        assert_eq!(read(&store_a), Ok(kept_by_a));
        assert_eq!(read(&store_b), Ok(kept_by_b.clone()));
        store_a
            .delete(&caller(), found.uuid, Retention::Years(7))
            .expect("a deletes its own");
        assert_eq!(read(&store_a), Err(StoreError::Gone));
        assert_eq!(read(&store_b), Ok(kept_by_b), "b's is untouched");
    }

    /// A version's data key is wrapped for its tenant by id, so the
    /// tenant's Store must be opened under that id.
    #[test]
    fn a_tenants_data_keys_are_bound_to_its_own_id() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let (found, body) = vcon(UUID, "first");
        let Ok(Created::New(version)) =
            f.tenants
                .store(id)
                .expect("its store")
                .create(&caller(), &found, &body)
        else {
            panic!("a new vCon")
        };
        let wrapped: Vec<u8> = f
            .tenant_catalog(id)
            .query_row(
                "SELECT wrapped_key FROM version WHERE version = ?1",
                [version.0],
                |r| r.get(0),
            )
            .expect("its row");
        let ctx = Context::Version {
            tenant: id,
            uuid: found.uuid,
            version,
        };
        assert!(envelope::unwrap(&f.tenant_key(id), &ctx, &wrapped).is_ok());
    }

    /// The answers one tenant gets for a uuid, whatever another holds.
    fn answers(store: &Store) -> Vec<String> {
        let (found, body) = vcon(UUID, "b's own");
        let (_, newer) = vcon(UUID, "b's newer");
        let kind = |r: Result<Created, StoreError>| match r {
            Ok(Created::New(_)) => "new".to_owned(),
            Ok(Created::Same(_)) => "same".to_owned(),
            Err(e) => format!("{e:?}"),
        };
        let who = caller();
        let mut answers = vec![
            format!("{:?}", store.get(&who, found.uuid).map(|_| ())),
            format!("{:?}", store.delete(&who, found.uuid, Retention::Years(7))),
            kind(store.create(&who, &found, &body)),
            kind(store.create(&who, &found, &body)),
        ];
        let current = store.get(&who, found.uuid).expect("stored").version;
        answers.push(format!(
            "{:?}",
            store.replace(&who, current, &found, &newer).map(|_| ())
        ));
        answers.push(format!(
            "{:?}",
            store.delete(&who, found.uuid, Retention::Years(7))
        ));
        answers.push(format!("{:?}", store.get(&who, found.uuid).map(|_| ())));
        answers
    }

    #[test]
    fn nothing_one_tenant_does_shows_whether_another_holds_a_uuid() {
        let alone = fixture();
        let b = alone.tenants.create(Actor::Cli, "b", None).expect("made");
        let expected = answers(&alone.tenants.store(b).expect("b's store"));

        let f = fixture();
        let a = f.tenants.create(Actor::Cli, "a", None).expect("made");
        let b = f.tenants.create(Actor::Cli, "b", None).expect("made");
        let store_a = f.tenants.store(a).expect("a's store");
        let (found, body) = vcon(UUID, "a's");
        store_a
            .create(&caller(), &found, &body)
            .expect("a holds it");
        let (other, body) = vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc47", "a's other");
        store_a.create(&caller(), &other, &body).expect("stored");
        store_a
            .delete(&caller(), other.uuid, Retention::Years(7))
            .expect("and has deleted another");
        assert_eq!(answers(&f.tenants.store(b).expect("b's store")), expected);
        assert_eq!(
            expected,
            [
                "Err(NotFound)",
                "Err(NotFound)",
                "new",
                "same",
                "Ok(())",
                "Ok(())",
                "Err(Gone)"
            ]
        );
    }
}
