// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server serve`: the server, run from its configuration.

use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{fmt, io};

use tokio::net::TcpListener;

use crate::access::Plane;
use crate::api::{self, App, Limits, TlsError};
use crate::audit::server::Standing;
use crate::backend::{self, Job};
use crate::clock::SystemClock;
use crate::config::{AuditSettings, Config, Operator, ParquetSettings, StorageError};
use crate::datadir::{self, LockError, Work};
use crate::envelope::KeyError;
use crate::fs::OsFs;
use crate::holds::{self, By};
use crate::key_wrap::{Root, RootError};
use crate::retention::Retention;
use crate::store::ExpireReport;
use crate::tenants::checkpoint::{StartCheck, TickReport};
use crate::tenants::{KeyOrder, RegistryError, RotationBacklog, TenantError, Tenants, with_causes};
use time::OffsetDateTime;

/// Why the server did not start, or stopped.
#[derive(Debug)]
pub enum ServeError {
    /// The data directory could not be taken.
    DataDir(LockError),
    /// The master key file could not be read.
    MasterKey(KeyError),
    /// The client of the key backend that holds the root key could not be
    /// made; the text says why.
    KeyBackend(String),
    /// server.sqlite was made under another master key.
    WrongMasterKey,
    /// The registry in the catalog database was made under another master
    /// key.
    WrongDatabaseKey,
    /// The registry could not be opened.
    Open(RegistryError),
    /// server.sqlite could not be read.
    Registry(TenantError),
    /// The storage the configuration names cannot be used.
    Storage(StorageError),
    /// Some tenant's data is not under its current key.
    KeysOutOfOrder(KeyOrder),
    /// `tenants` tenants have packed versions, and the configuration has no
    /// `[storage.parquet]`.
    ParquetRemoved {
        /// How many tenants have packed versions.
        tenants: u64,
    },
    /// The certificate or key could not be used.
    Tls(TlsError),
    /// The listening address could not be bound.
    Listen(io::Error),
    /// The operator listener's certificate or key could not be used.
    OperatorTls(TlsError),
    /// The operator listener's address could not be bound.
    OperatorListen(io::Error),
    /// Serving failed.
    Serve(io::Error),
    /// The audit anchor file's newest line is past the registry's newest
    /// server checkpoint.
    AuditAnchorBehind {
        /// The anchor file (`audit.anchor.file`).
        file: PathBuf,
    },
    /// The audit anchor file's newest line is not the registry's server
    /// checkpoint of that number.
    AuditAnchorDiffers {
        /// The anchor file (`audit.anchor.file`).
        file: PathBuf,
    },
    /// The file `signatures.trusted_keys` names cannot be read or is not a
    /// usable JWK Set.
    SignatureKeys {
        /// The file.
        file: PathBuf,
        /// Why not.
        why: String,
    },
    /// The client that fetches the files of `[url_fetch]` cannot be made.
    UrlFetch(String),
    /// A key of `[decryption]` cannot be used.
    Decryption(String),
    /// The inventory (`fleet.inventory = true`) could not be set up: its
    /// instance id or the installation's id could not be read or made.
    Inventory(String),
}

impl fmt::Display for ServeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ServeError::DataDir(e) => write!(f, "{e}"),
            ServeError::MasterKey(KeyError::Refused(why)) => {
                write!(f, "the master key cannot be read: {why}")
            }
            ServeError::MasterKey(e) => write!(f, "the master key cannot be read: {e:?}"),
            ServeError::KeyBackend(why) => write!(f, "the key backend cannot be used: {why}"),
            ServeError::WrongMasterKey => {
                f.write_str("the master key is not the one server.sqlite was made under")
            }
            ServeError::WrongDatabaseKey => f.write_str(crate::tenants::WRONG_DATABASE_KEY),
            ServeError::Open(e) => {
                write!(f, "the registry cannot be opened: {}", with_causes(e))
            }
            ServeError::Registry(e) => write!(f, "server.sqlite cannot be opened: {e:?}"),
            ServeError::KeysOutOfOrder(order) => {
                let mut parts = Vec::new();
                if order.wrapped_elsewhere > 0 {
                    parts.push(format!(
                        "{} tenant key(s) do not unwrap under the master key",
                        order.wrapped_elsewhere
                    ));
                }
                if order.rotations_stopped > 0 {
                    parts.push(format!(
                        "{} key rotation(s) stopped part way; run rekey tenant again",
                        order.rotations_stopped
                    ));
                }
                if order.data_under_other_keys > 0 {
                    parts.push(format!(
                        "{} tenant(s) with data under another key",
                        order.data_under_other_keys
                    ));
                }
                if order.catalogs_unopened > 0 {
                    let why = order
                        .unopened_error
                        .as_ref()
                        .map(|e| format!(": {e}"))
                        .unwrap_or_default();
                    parts.push(format!(
                        "{} tenant catalog(s) cannot be opened{why}",
                        order.catalogs_unopened
                    ));
                }
                write!(
                    f,
                    "{}; vcon-server check names the tenants",
                    parts.join("; ")
                )
            }
            ServeError::ParquetRemoved { tenants } => write!(
                f,
                "{tenants} tenant(s) have versions packed into Parquet files, and the \
                 configuration has no [storage.parquet]: without it the server packs no more, \
                 and the start no longer refuses a bucket with Object Lock or versioning, either \
                 of which keeps the bytes of a pack file that a purge rewrote; put the \
                 [storage.parquet] table back, since packed versions cannot be turned back into \
                 objects; vcon-server check names the tenants"
            ),
            ServeError::Tls(
                crate::api::TlsError::KeyFile(why)
                | crate::api::TlsError::Key(why)
                | crate::api::TlsError::Pairs(why),
            ) => {
                write!(f, "the TLS certificate or key cannot be used: {why}")
            }
            ServeError::Tls(crate::api::TlsError::Profile(why)) => write!(
                f,
                "the TLS certificate or key (tls.cert, tls.key) cannot be used with \
                 tls.profile: {why}"
            ),
            ServeError::Tls(crate::api::TlsError::Certificate(why)) => write!(
                f,
                "the TLS certificate cannot be used: {why}; {}",
                crate::config::NEEDS_CERTIFICATE
            ),
            ServeError::Tls(e) => write!(f, "the TLS certificate or key cannot be used: {e:?}"),
            ServeError::Listen(e) => write!(f, "the listening address cannot be bound: {e}"),
            ServeError::OperatorTls(
                crate::api::TlsError::Certificate(why)
                | crate::api::TlsError::KeyFile(why)
                | crate::api::TlsError::Key(why)
                | crate::api::TlsError::Pairs(why),
            ) => write!(
                f,
                "the operator listener's TLS certificate or key cannot be used: {why}"
            ),
            ServeError::OperatorTls(crate::api::TlsError::Profile(why)) => write!(
                f,
                "the operator listener's TLS certificate or key cannot be used with \
                 tls.profile: {why}"
            ),
            ServeError::OperatorTls(e) => write!(
                f,
                "the operator listener's TLS certificate or key cannot be used: {e:?}"
            ),
            ServeError::OperatorListen(e) => {
                write!(f, "the operator listening address cannot be bound: {e}")
            }
            ServeError::Serve(e) => write!(f, "serving failed: {e}"),
            ServeError::Storage(e) => write!(f, "the storage cannot be used: {e}"),
            ServeError::AuditAnchorBehind { file } => write!(
                f,
                "the audit anchor file {} holds a server checkpoint newer than any the \
                 registry holds: the registry was put back from an older copy; put back its \
                 newest copy, then start again",
                file.display()
            ),
            ServeError::AuditAnchorDiffers { file } => write!(
                f,
                "the audit anchor file {} ends with a line that is not the registry's server \
                 checkpoint of that number: the registry or the file was changed; put back the \
                 newest copy of each, then start again",
                file.display()
            ),
            ServeError::SignatureKeys { file, why } => write!(
                f,
                "signatures.trusted_keys {} cannot be used: {why}",
                file.display()
            ),
            ServeError::UrlFetch(why) | ServeError::Decryption(why) => f.write_str(why),
            ServeError::Inventory(why) => write!(f, "the inventory cannot be set up: {why}"),
        }
    }
}

/// The start's warning for `count` tenants refused by the audit check: a
/// count, no tenant named, since the log line may leave the host.
fn refused_warning(count: usize) -> String {
    format!(
        "{count} tenant(s) refused: their audit log is behind, differs from, or could not be \
         read to compare with, the newest server checkpoint; vcon-server check names them"
    )
}

/// Runs the server until `shutdown` completes: locks the data directory,
/// opens the registry under the master key, and serves the API over TLS.
///
/// The opening runs on a blocking task: the registry and the catalogs are
/// read there, and a PostgreSQL catalog waits on a runtime of its own,
/// which no async worker may do. A server that stops, or whose start is
/// refused after the catalogs were reached, gives its locks on the
/// database up before it ends.
pub async fn run(config: &Config, shutdown: impl Future<Output = ()>) -> Result<(), ServeError> {
    // Before any secret is sent: opening reaches the key backend and the
    // object storage.
    crate::plain_http::warn_at_start(config);
    let opening = config.clone();
    let opened = blocking(move || open(&opening)).await?;
    run_opened(config, opened, shutdown).await
}

/// [`run`], with the data directory locked and the registry opened: serves
/// until `shutdown` completes or a listener fails, and then gives up the
/// locks on the catalog database, while its connections still answer, so
/// the next server finds the database free at once.
pub(crate) async fn run_opened(
    config: &Config,
    (_lock, catalogs, tenants): Opened,
    shutdown: impl Future<Output = ()>,
) -> Result<(), ServeError> {
    if let Some(server) = catalogs.server() {
        tracing::info!(catalog = %server, "the catalogs are in PostgreSQL");
        if let Some(problem) = catalogs.server_problem() {
            tracing::warn!(catalog = %server, "{problem}");
        }
    }
    let served = serve_opened(config, tenants, shutdown).await;
    blocking(move || catalogs.give_up_locks()).await;
    served?;
    tracing::info!("stopped");
    Ok(())
}

/// `error`, met when `address`, the value of `setting`, was bound, with the
/// address and, for a port that is taken, what to do.
fn unbound(setting: &str, address: SocketAddr, error: &io::Error) -> io::Error {
    let port = address.port();
    let why = match error.kind() {
        io::ErrorKind::AddrInUse => format!(
            "{error}: another program has port {port} ({setting} = \"{address}\"). \
             `sudo ss -ltnp 'sport = :{port}'` names it. Stop it, or give {setting} another port"
        ),
        _ => format!("{error} ({setting} = \"{address}\")"),
    };
    io::Error::new(error.kind(), why)
}

/// Runs `work`, which reads files or waits on the catalog database, off
/// the async workers.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(done) => done,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}

/// What a start opens before it listens: the data directory's lock, where
/// the catalogs are, and the registry, checked.
pub(crate) type Opened = (datadir::DataDirLock, backend::Catalogs, Tenants);

/// Locks the data directory, reads the master key, reaches the catalogs
/// and then the objects, and opens the registry. A start refused after the
/// catalogs were reached gives its locks on the database up.
fn open(config: &Config) -> Result<Opened, ServeError> {
    let lock =
        datadir::lock(&config.data_dir, Work::Serve.sharing()).map_err(ServeError::DataDir)?;
    let root = Root::load(config).map_err(|e| match e {
        RootError::MasterKey(e) => ServeError::MasterKey(e),
        RootError::Backend(why) => ServeError::KeyBackend(why),
    })?;
    let catalogs = backend::catalog_for(&config.catalog, Work::Serve.sharing())
        .map_err(ServeError::Storage)?;
    let tenants = open_or_give_up(config, root, &catalogs)?;
    Ok((lock, catalogs, tenants))
}

/// [`open_on`], and for a start it refuses, the locks on the catalog
/// database given up while the connections still answer.
pub(crate) fn open_or_give_up(
    config: &Config,
    root: impl Into<Root>,
    catalogs: &backend::Catalogs,
) -> Result<Tenants, ServeError> {
    open_on(config, root.into(), catalogs).inspect_err(|_| catalogs.give_up_locks())
}

/// The registry on `catalogs`, with the objects bound to them, and the
/// checks a start makes of it before it listens. Start-up recovery, which
/// removes what no row names, runs after them: a start they refuse has
/// removed nothing.
fn open_on(
    config: &Config,
    root: Root,
    catalogs: &backend::Catalogs,
) -> Result<Tenants, ServeError> {
    let objects = backend::objects_for(&config.storage, &config.data_dir, catalogs)
        .map_err(ServeError::Storage)?;
    let tenants = Tenants::open_unrecovered_in(
        &config.data_dir,
        root,
        Arc::new(OsFs),
        Arc::new(SystemClock),
        objects,
        catalogs,
    )
    .map_err(|e| match e {
        RegistryError::WrongKey => ServeError::WrongMasterKey,
        RegistryError::WrongDatabaseKey => ServeError::WrongDatabaseKey,
        other => ServeError::Open(other),
    })?;
    examine_at_start(&tenants, config)?;
    tenants.recover_start().map_err(ServeError::Open)?;
    Ok(tenants)
}

/// The checks a start makes of the opened registry before it listens:
/// every tenant's data under its current key, no packed version without
/// Parquet storage, and the audit check of the anchor file and of each
/// tenant's log.
fn examine_at_start(tenants: &Tenants, config: &Config) -> Result<(), ServeError> {
    tenants.set_start_parallel(config.key_wrap.start_parallel);
    // Set before the key expiry warning job's first run and the first
    // reading of `GET /metrics`.
    tenants.set_expiry_warning_days(config.keys_expiry_warning_days);
    // Set before the key check, which opens every tenant's Store: with
    // max_open_tenants each open past it closes the least recently used.
    tenants.set_cache_bounds(config.key_wrap.cache_bounds());
    // Packed versions need Parquet storage kept on: nothing turns them
    // back into objects, and only with it is the bucket checked for what
    // would keep a purged row's bytes. They are counted in the key
    // check's own pass, so each Store opens once even under the cap.
    let parquet_off = config.storage.parquet.is_none();
    let (order, packed) = tenants
        .key_order_and_packed(parquet_off)
        .map_err(ServeError::Registry)?;
    if !order.is_sound() {
        return Err(ServeError::KeysOutOfOrder(order));
    }
    if packed > 0 {
        return Err(ServeError::ParquetRemoved { tenants: packed });
    }
    // The audit check: the anchor file against the registry, then each
    // tenant's log against the newest server checkpoint. A tenant not
    // whole is refused; the others serve.
    let anchor = config.audit.anchor.as_deref();
    match tenants.audit_start(anchor).map_err(ServeError::Registry)? {
        StartCheck::Anchor(Standing::Behind) => {
            return Err(ServeError::AuditAnchorBehind {
                file: anchor.map(Path::to_path_buf).unwrap_or_default(),
            });
        }
        StartCheck::Anchor(_) => {
            return Err(ServeError::AuditAnchorDiffers {
                file: anchor.map(Path::to_path_buf).unwrap_or_default(),
            });
        }
        StartCheck::Refused(0) => {}
        StartCheck::Refused(count) => tracing::warn!("{}", refused_warning(count)),
    }
    Ok(())
}

/// Serves the opened registry until `shutdown` completes or a listener
/// fails.
async fn serve_opened(
    config: &Config,
    tenants: Tenants,
    shutdown: impl Future<Output = ()>,
) -> Result<(), ServeError> {
    let signatures = signature_policy(&config.signatures)?;
    let fetcher = crate::fetch::Fetcher::new(config.url_fetch.clone(), config.tls_profile)
        .map_err(ServeError::UrlFetch)?;
    let decryption = crate::decryption::Keys::load(config.decryption_key_dir.as_deref())
        .map_err(ServeError::Decryption)?;
    let tls = api::listener_tls(
        &config.tls_cert,
        &config.tls_key,
        "tls.key",
        config.tls_profile,
    )
    .map_err(ServeError::Tls)?;
    let listener = TcpListener::bind(config.listen)
        .await
        .map_err(|e| ServeError::Listen(unbound("listen", config.listen, &e)))?;
    // The address bound, which names the port the system chose when the
    // configuration gives port 0.
    let bound = listener.local_addr().map_err(ServeError::Listen)?;
    // The operator listener, when the configuration has one: bound before
    // anything is served, so a start that cannot have both serves neither.
    let operator = match &config.operator {
        Some(operator) => {
            let tls = api::listener_tls(
                &operator.tls_cert,
                &operator.tls_key,
                operator_key_name(config, operator),
                config.tls_profile,
            )
            .map_err(ServeError::OperatorTls)?;
            let listener = TcpListener::bind(operator.listen).await.map_err(|e| {
                ServeError::OperatorListen(unbound("operator.listen", operator.listen, &e))
            })?;
            let bound = listener.local_addr().map_err(ServeError::OperatorListen)?;
            Some((listener, tls, bound))
        }
        None => None,
    };
    let tenants = Arc::new(tenants);
    #[cfg(feature = "fleet")]
    let inventory = match config.fleet.inventory {
        false => None,
        true => {
            let (config, tenants) = (config.clone(), tenants.clone());
            let serving = |plane, address, tls: &crate::tls::Listening| {
                crate::inventory::Listener::new(plane, address, &tls.certificates)
            };
            let listeners = match &operator {
                None => vec![serving(Plane::Both, bound, &tls)],
                Some((_, operator_tls, operator_bound)) => vec![
                    serving(Plane::Tenant, bound, &tls),
                    serving(Plane::Operator, *operator_bound, operator_tls),
                ],
            };
            Some(Arc::new(
                blocking(move || inventory_at_start(&config, &tenants, listeners)).await?,
            ))
        }
    };
    // Kept to give up this server's leases when it stops.
    let leaving = tenants.clone();
    // The start's lines, logged before any background job is spawned: whoever
    // waits for the serving line finds every listener bound, and no line of
    // the sweep, the pack run or the rotation warning before it.
    if let Some((_, _, operator_bound)) = &operator {
        tracing::info!(operator_listen = %operator_bound, "the operator listener is bound");
    }
    tracing::info!(listen = %bound, "serving");
    crate::ready::tell();
    if let Some(warning) = crate::perf_inputs::notice(crate::perf_inputs::BUILT) {
        tracing::warn!("{warning}");
    }
    // The notice on recording law, until the configuration acknowledges it:
    // one line, from a module of its own, so the lines of this one are as
    // they were.
    crate::recording_law::warn_at_start(config.recording_law_acknowledged);
    // Which tenants keep live vCons for ever because nobody set a period.
    // A registry that cannot be read is reported by the jobs that need it.
    let asked = tenants.clone();
    if let Ok((without, all)) = blocking(move || asked.without_live_retention()).await {
        crate::retention::warn_at_start(without, all);
    }
    crate::audit::server::warn_at_start(config.audit.anchor.as_deref());
    holds::HOLDS.log_totals(config.log_catalog_holds);
    // The background jobs, each at start (the audit checkpoint run one
    // interval after it, CHECKPOINT_FIRST_RUN) and then its interval after
    // each run ends, until the server stops: the purge sweep, the pack run
    // with Parquet storage, the audit checkpoint run and the rotation
    // warning. On
    // a database that several servers serve, the sweep, the pack run and the
    // checkpoint run are done by the one that holds the job's lease.
    let (swept, default) = (tenants.clone(), config.retention_default);
    let ttl = lease_for(config.purge_interval);
    // The inventory reports this server's last sweep.
    #[cfg(feature = "fleet")]
    let sweeps = inventory.clone();
    let mut jobs = vec![Background::start(
        "purge sweep",
        config.purge_interval,
        move |stopping| {
            let report = lead_sweep(&swept, default, ttl, stopping);
            #[cfg(feature = "fleet")]
            if let (Some(inventory), Some(report)) = (&sweeps, report) {
                inventory.swept(report);
            }
            #[cfg(not(feature = "fleet"))]
            let _ = report;
        },
    )];
    if let Some(parquet) = config.storage.parquet {
        let packed = tenants.clone();
        let ttl = lease_for(parquet.pack_interval);
        jobs.push(Background::start(
            "pack run",
            parquet.pack_interval,
            move |stopping| {
                lead_pack(&packed, &parquet, ttl, stopping);
            },
        ));
    }
    let (signed, audit) = (tenants.clone(), config.audit.clone());
    let ttl = lease_for(audit.checkpoint_interval);
    jobs.push(Background::start_from(
        "audit checkpoint",
        CHECKPOINT_FIRST_RUN,
        audit.checkpoint_interval,
        move |stopping| {
            lead_checkpoint(&signed, &audit, ttl, stopping);
        },
    ));
    let (watched, rotation_warn) = (tenants.clone(), config.rotation_warn);
    jobs.push(Background::start(
        "rotation warning",
        ROTATION_CHECK,
        move |_| warn_if_rotation_overdue(&watched, rotation_warn),
    ));
    let expiring = tenants.clone();
    jobs.push(Background::start(
        "key expiry warning",
        KEY_EXPIRY_CHECK,
        move |_| warn_of_expiring_keys(&expiring),
    ));
    jobs.extend(key_cache_job(&tenants));
    if tenants.lock_losses().is_some() {
        let watched = tenants.clone();
        jobs.push(Background::start(
            "catalog lock watch",
            LOCK_WATCH,
            move |_| watched.probe_lock(),
        ));
    }
    // With an operator listener each listener serves one kind of key;
    // without one, the one listener serves both.
    let (halt, halted) = tokio::sync::watch::channel(());
    let until_halted = |mut halted: tokio::sync::watch::Receiver<()>| async move {
        // An error is the sender dropped: halted as well.
        let _ = halted.changed().await;
    };
    // Each time a listener finds every place held, that is counted in the
    // admin log under the listener's configuration key. The count is
    // written off the listener's task, which goes on to wait for a place.
    let counted = tenants.clone();
    let counts_full = move |key: &'static str| {
        let tenants = counted.clone();
        move || {
            let tenants = tenants.clone();
            tokio::task::spawn_blocking(move || tenants.count_listener_full(key));
        }
    };
    let bodies = Arc::new(crate::api::Bodies::new(
        config.body_memory,
        config.largest_held(),
    ));
    let both = async {
        let Some((operator_listener, operator_tls, _)) = operator else {
            let full = counts_full("listen");
            #[cfg_attr(not(feature = "fleet"), expect(unused_mut, reason = "set with fleet"))]
            let mut app = app_from(
                config,
                tenants,
                Plane::Both,
                &signatures,
                &fetcher,
                &decryption,
                &bodies,
            );
            #[cfg(feature = "fleet")]
            {
                app.inventory = inventory;
            }
            return api::serve_observed(
                listener,
                Arc::new(tls.config),
                api::router(Arc::new(app)),
                until_halted(halted),
                config.connection,
                full,
            )
            .await;
        };
        let (tenant_full, operator_full) = (counts_full("listen"), counts_full("operator.listen"));
        let tenant_app = app_from(
            config,
            tenants.clone(),
            Plane::Tenant,
            &signatures,
            &fetcher,
            &decryption,
            &bodies,
        );
        #[cfg_attr(not(feature = "fleet"), expect(unused_mut, reason = "set with fleet"))]
        let mut operator_app = app_from(
            config,
            tenants,
            Plane::Operator,
            &signatures,
            &fetcher,
            &decryption,
            &bodies,
        );
        #[cfg(feature = "fleet")]
        {
            operator_app.inventory = inventory;
        }
        let (tenant, operator) = tokio::join!(
            api::serve_observed(
                listener,
                Arc::new(tls.config),
                api::router(Arc::new(tenant_app)),
                until_halted(halted.clone()),
                config.connection,
                tenant_full,
            ),
            api::serve_observed(
                operator_listener,
                Arc::new(operator_tls.config),
                api::router(Arc::new(operator_app)),
                until_halted(halted),
                config.connection,
                operator_full,
            ),
        );
        tenant.and(operator)
    };
    let mut both = std::pin::pin!(both);
    let served = tokio::select! {
        served = &mut both => served,
        () = shutdown => {
            let _ = halt.send(());
            both.await
        }
    };
    Background::stop_all(jobs).await;
    // After every run has ended: a run going could renew a lease given up
    // before it.
    blocking(move || give_up_leases(&leaving)).await;
    served.map_err(ServeError::Serve)
}

/// How often a server looks whether the connection that holds its lock on the
/// catalog database still answers.
const LOCK_WATCH: Duration = Duration::from_secs(10);

/// How long a stop waits for a background job's run before it logs that it
/// still waits; it logs again each time this passes, and goes on waiting.
const STOP_WARN: Duration = Duration::from_secs(30);

/// One of the server's background jobs: runs of its work on the blocking
/// pool, its interval apart, until it is stopped.
struct Background {
    /// The job's name in the stop's lines.
    name: &'static str,
    /// Set as the stop is asked: the work reads it before each step.
    stopping: Arc<AtomicBool>,
    /// Whether a run is on the blocking pool now.
    running: Arc<AtomicBool>,
    /// Tells [`every`] to start no further run.
    tell: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
}

impl Background {
    /// Runs `work` at once, then `interval` after each run ends. `work` is
    /// given a test of whether the server is stopping, which it makes
    /// before each step (a tenant) and between the step's items (a
    /// version, an object, a pack file), and ends its run on.
    fn start(
        name: &'static str,
        interval: Duration,
        work: impl Fn(&dyn Fn() -> bool) + Send + Sync + 'static,
    ) -> Background {
        Background::start_from(name, FirstRun::AtStart, interval, work)
    }

    /// [`Background::start`], with the first run at start or one interval
    /// after it.
    fn start_from(
        name: &'static str,
        first: FirstRun,
        interval: Duration,
        work: impl Fn(&dyn Fn() -> bool) + Send + Sync + 'static,
    ) -> Background {
        let stopping = Arc::new(AtomicBool::new(false));
        let running = Arc::new(AtomicBool::new(false));
        let (tell, told) = tokio::sync::oneshot::channel::<()>();
        let work = Arc::new(work);
        let (asked, busy) = (stopping.clone(), running.clone());
        let task = tokio::spawn(every_from(
            first,
            interval,
            async {
                let _ = told.await;
            },
            move || {
                let (work, asked, busy) = (work.clone(), asked.clone(), busy.clone());
                async move {
                    busy.store(true, Ordering::SeqCst);
                    let ran = tokio::task::spawn_blocking(move || {
                        work(&|| asked.load(Ordering::SeqCst));
                    })
                    .await;
                    busy.store(false, Ordering::SeqCst);
                    if let Err(error) = ran {
                        tracing::error!(job = name, error = %error, "a background job's run failed");
                    }
                }
            },
        ));
        Background {
            name,
            stopping,
            running,
            tell: Some(tell),
            task,
        }
    }

    /// Asks the job to stop: a run going ends after its item under way, and no
    /// run begins after it. The flag is set before [`every`] is told, so a
    /// run that begins in between ends before its first step.
    fn ask(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        if let Some(tell) = self.tell.take() {
            let _ = tell.send(());
        }
    }

    /// Waits for the job to end, after [`Background::ask`], however long
    /// the run going takes: the data directory stays locked until then.
    /// Logs that it waits, and again each [`STOP_WARN`].
    async fn join(self) {
        let Background {
            name,
            running,
            mut task,
            ..
        } = self;
        if running.load(Ordering::SeqCst) {
            tracing::info!(
                job = name,
                "stopping: waiting for a background job's run to end"
            );
        }
        let mut waited = Duration::ZERO;
        loop {
            match tokio::time::timeout(STOP_WARN, &mut task).await {
                Ok(Ok(())) => return,
                Ok(Err(error)) => {
                    tracing::error!(job = name, error = %error, "a background job's run failed");
                    return;
                }
                Err(_) => {
                    waited += STOP_WARN;
                    tracing::warn!(
                        job = name,
                        waited_secs = waited.as_secs(),
                        "stopping: a background job's run has not ended; the stop goes on waiting"
                    );
                }
            }
        }
    }

    /// Asks every job to stop, then waits for each to end.
    async fn stop_all(mut jobs: Vec<Background>) {
        for job in &mut jobs {
            job.ask();
        }
        for job in jobs {
            job.join().await;
        }
    }
}

/// What one pack run over every tenant did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PackRunReport {
    /// Pack files written and recorded, over every tenant.
    pub files: u64,
    /// Versions moved into them.
    pub versions: u64,
    /// Tenants whose run failed; they wait for the next run.
    pub failed: u64,
}

/// One pack run over every tenant, as `Store::pack` does for one, with the
/// configured limit and reader grace. A tenant whose run fails is
/// counted and left for the next run. `stopping` is asked before each
/// tenant's step and between its items (`Store::pack_until`): once it
/// answers true, the run ends after the item under way, and the rest wait
/// for the next run. Logged with counts only, never a tenant.
pub fn pack_all(
    tenants: &Tenants,
    settings: &ParquetSettings,
    stopping: &dyn Fn() -> bool,
) -> PackRunReport {
    pack_while(tenants, settings, &mut || !stopping(), stopping)
}

/// [`pack_all`], asking `held` before each tenant, and stopping when it
/// answers false, as [`sweep_while`] does; `stopping` is asked inside a
/// tenant's step, between its items.
fn pack_while(
    tenants: &Tenants,
    settings: &ParquetSettings,
    held: &mut dyn FnMut() -> bool,
    stopping: &dyn Fn() -> bool,
) -> PackRunReport {
    let mut report = PackRunReport::default();
    let plan = crate::store::packer::PackPlan {
        grace: settings.reader_grace,
        ..crate::store::packer::PackPlan::with_limit(settings.pack_limit)
    };
    match tenants.ids() {
        Ok(ids) => {
            for id in ids {
                if !held() {
                    break;
                }
                #[cfg(test)]
                tenants.job_steps_for_test("pack run");
                match tenants.for_job(id, |store| store.pack_until(&plan, stopping)) {
                    Ok(Ok(done)) => {
                        report.files += done.files;
                        report.versions += done.versions;
                    }
                    _ => report.failed += 1,
                }
            }
        }
        Err(_) => report.failed += 1,
    }
    tracing::info!(
        files = report.files,
        versions = report.versions,
        failed = report.failed,
        "pack run"
    );
    report
}

/// The shortest lease of a job: long enough for a renewal to arrive.
const SHORTEST_LEASE: Duration = Duration::from_secs(60);

/// The lease of a job that runs `interval` after each run ends: two
/// intervals, and at least a minute. Its holder renews it at the start of
/// each run and before each tenant, so it keeps the job while it runs;
/// when it stops without a word, another server takes the job once the
/// lease ends.
#[must_use]
pub fn lease_for(interval: Duration) -> Duration {
    interval.saturating_mul(2).max(SHORTEST_LEASE)
}

/// One purge sweep: each tenant that sets `live_retention` first expires
/// the live vCons that are due under it (`Store::expire_due_until`), then
/// purges what is due under its own retention period, else `default`. A
/// tenant that cannot be swept, such as one whose
/// period does not read back or that is being removed, is counted and left
/// for the next sweep. `stopping` is asked before each tenant's step and
/// between its items (`Store::purge_due_until`): once it answers true, the
/// sweep ends after the item under way, and the rest wait for the next
/// sweep. The sweep is logged with counts only, never a tenant.
pub fn sweep(tenants: &Tenants, default: Retention, stopping: &dyn Fn() -> bool) -> SweepReport {
    sweep_while(tenants, default, &mut || !stopping(), stopping)
}

/// Whether this server holds the lease of `job` for `ttl` now, taking or
/// renewing it. A lease that cannot be read is not held.
pub(crate) fn holds(tenants: &Tenants, job: Job, ttl: Duration) -> bool {
    tenants.lead(job, ttl) == Ok(true)
}

/// The purge sweep, when this server holds its lease (several servers
/// share one database; a data directory's server always holds it): the
/// recovery of a running server first (`Tenants::recover_all`), then
/// the sweep, which stops at a tenant where the lease is no longer held.
/// `None` when another server holds the lease and does the sweep, or the
/// server is stopping. `stopping` is asked before the lease each time,
/// so a run of a stopping server takes and renews no lease: one given
/// up at the stop stays given up.
pub fn lead_sweep(
    tenants: &Tenants,
    default: Retention,
    ttl: Duration,
    stopping: &dyn Fn() -> bool,
) -> Option<SweepReport> {
    let _job = holds::working(By::Sweep);
    if stopping() {
        return None;
    }
    if !holds(tenants, Job::Sweep, ttl) {
        tracing::info!("purge sweep: another server holds it");
        return None;
    }
    let recovery_failed = tenants.recover_all().unwrap_or(1);
    let mut report = sweep_while(
        tenants,
        default,
        &mut || !stopping() && holds(tenants, Job::Sweep, ttl),
        stopping,
    );
    report.failed += recovery_failed;
    Some(report)
}

/// The pack run, when this server holds its lease, as [`lead_sweep`]
/// holds the sweep's; `None` when another server holds it, or the server
/// is stopping.
pub fn lead_pack(
    tenants: &Tenants,
    settings: &ParquetSettings,
    ttl: Duration,
    stopping: &dyn Fn() -> bool,
) -> Option<PackRunReport> {
    let _job = holds::working(By::Pack);
    if stopping() {
        return None;
    }
    if !holds(tenants, Job::Pack, ttl) {
        tracing::info!("pack run: another server holds it");
        return None;
    }
    Some(pack_while(
        tenants,
        settings,
        &mut || !stopping() && holds(tenants, Job::Pack, ttl),
        stopping,
    ))
}

/// The audit checkpoint run, when this server holds its lease, as
/// [`lead_pack`] holds the pack run's: a checkpoint of each log with new
/// records, then the server checkpoint over them (`Tenants::checkpoint_tick`).
/// `None` when another server holds it, or the server is stopping.
pub fn lead_checkpoint(
    tenants: &Tenants,
    settings: &AuditSettings,
    ttl: Duration,
    stopping: &dyn Fn() -> bool,
) -> Option<TickReport> {
    let _job = holds::working(By::Checkpoint);
    if stopping() {
        return None;
    }
    if !holds(tenants, Job::Checkpoint, ttl) {
        tracing::info!("audit checkpoint: another server holds it");
        return None;
    }
    Some(tenants.checkpoint_tick(
        settings.close_after,
        settings.signature_algorithm,
        settings.anchor.as_deref(),
        &|| stopping() || !holds(tenants, Job::Checkpoint, ttl),
    ))
}

/// Gives up this server's leases, as a server that stops does, so the
/// next server takes the jobs at once. A lease not given up ends by
/// itself.
///
/// A give-up that fails (the database refused it, or its commit did not
/// go through) is made again, up to [`GIVE_UP_TRIES`] times; one still
/// not made is logged as a warning naming the job, since the next server
/// then waits for the lease to end by the database's clock. Answers how
/// many leases were not given up.
pub(crate) fn give_up_leases(tenants: &Tenants) -> usize {
    let mut kept = 0;
    for job in [Job::Sweep, Job::Pack, Job::Checkpoint] {
        let given_up = (0..GIVE_UP_TRIES).any(|_| tenants.step_down(job).is_ok());
        if !given_up {
            kept += 1;
            tracing::warn!(
                job = job_name(job),
                tries = GIVE_UP_TRIES,
                "the lease could not be given up: another server takes the job when it ends"
            );
        }
    }
    kept
}

/// How many times a stopping server tries to give up each lease.
pub(crate) const GIVE_UP_TRIES: usize = 3;

/// A job's name in a log line.
fn job_name(job: Job) -> &'static str {
    match job {
        Job::Sweep => "purge sweep",
        Job::Pack => "pack run",
        Job::Checkpoint => "audit checkpoint",
    }
}

/// [`sweep`], asking `held` before each tenant, and stopping when it
/// answers false: the lease went to another server, which sweeps the
/// rest, or the server is stopping. `stopping` is asked inside a tenant's
/// step, between the versions it purges: the lease is renewed only before
/// each tenant, and a stop ends the step after the version under way.
pub fn sweep_while(
    tenants: &Tenants,
    default: Retention,
    held: &mut dyn FnMut() -> bool,
    stopping: &dyn Fn() -> bool,
) -> SweepReport {
    let mut report = SweepReport::default();
    match tenants.ids() {
        Ok(ids) => {
            for id in ids {
                if !held() {
                    break;
                }
                #[cfg(test)]
                tenants.job_steps_for_test("purge sweep");
                // A live vCon past its tenant's `live_retention` is deleted
                // first, so its versions are purged below at once when the
                // tenant's retention has passed. The setting is read afresh
                // here and before each vCon: a change while the step runs
                // ends it, and the next sweep applies the new one.
                let step = tenants.for_job(id, |store| {
                    let expired = tenants.live_retention(id).map(|live| match live {
                        None => Ok(ExpireReport::default()),
                        Some(live) => {
                            let changed = || tenants.live_retention(id).ok() != Some(Some(live));
                            store.expire_due_until(live, &|| stopping() || changed())
                        }
                    });
                    let purged = tenants.retention(id).map(|own| {
                        store.purge_due_until(crate::tenants::kept_for(own, default), stopping)
                    });
                    (expired, purged)
                });
                let mut swept = false;
                if let Ok((expired, purged)) = step {
                    swept = true;
                    match expired {
                        Ok(Ok(done)) => report.expired += done.expired,
                        _ => swept = false,
                    }
                    match purged {
                        Ok(Ok(done)) => report.purged += done.purged,
                        _ => swept = false,
                    }
                }
                if !swept {
                    report.failed += 1;
                }
            }
        }
        Err(_) => report.failed += 1,
    }
    tracing::info!(
        purged = report.purged,
        expired = report.expired,
        failed = report.failed,
        "purge sweep"
    );
    report
}

/// What one purge sweep did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SweepReport {
    /// Versions purged, over every tenant.
    pub purged: u64,
    /// Live vCons expired under a tenant's `live_retention`, over every
    /// tenant.
    pub expired: u64,
    /// Tenants that could not be swept; they wait for the next sweep.
    pub failed: u64,
}

/// When a background job's first run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstRun {
    /// At once, as the server starts.
    AtStart,
    /// One interval after the server starts.
    AfterInterval,
}

/// The audit checkpoint job's first run. Not at start: a run there takes
/// a blocking thread while the first requests are answered, so how many
/// threads a start makes would depend on timing (the perf gate counts
/// them). The start's own audit check reads the checkpoints already made.
pub const CHECKPOINT_FIRST_RUN: FirstRun = FirstRun::AfterInterval;

/// Runs `job` at once, then again `interval` after each run ends, until
/// `shutdown` completes. A run going when it does is awaited to its end,
/// so whoever awaits `every` waits for the run; no run begins after it.
pub async fn every<F, Fut>(interval: Duration, shutdown: impl Future<Output = ()>, job: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
{
    every_from(FirstRun::AtStart, interval, shutdown, job).await;
}

/// [`every`], with the first run at start or one interval after it.
pub async fn every_from<F, Fut>(
    first: FirstRun,
    interval: Duration,
    shutdown: impl Future<Output = ()>,
    mut job: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
{
    tokio::pin!(shutdown);
    if first == FirstRun::AfterInterval && shut_down_within(interval, shutdown.as_mut()).await {
        return;
    }
    loop {
        tokio::select! {
            biased;
            () = &mut shutdown => return,
            () = std::future::ready(()) => {}
        }
        job().await;
        if shut_down_within(interval, shutdown.as_mut()).await {
            return;
        }
    }
}

/// Waits `interval`, or less when `shutdown` completes first: true when it
/// did. A shutdown already complete wins over an interval of zero. One
/// function for both of [`every_from`]'s waits: CodeQL's Rust extractor
/// failed to expand a `select!` written inside its `if` (serve.rs:913,
/// "macro expansion failed for '$crate::select_priv_declare_output_enum'"),
/// and scripts/codeql_extraction.py holds the files it cannot read at 0.
async fn shut_down_within(
    interval: Duration,
    shutdown: std::pin::Pin<&mut impl Future<Output = ()>>,
) -> bool {
    tokio::select! {
        biased;
        () = shutdown => true,
        () = tokio::time::sleep(interval) => false,
    }
}

/// The configuration key that names the operator listener's key file:
/// `operator.tls.key`, or `tls.key` when the `[operator]` table names no
/// pair of its own and the listener takes the server's.
fn operator_key_name(config: &Config, operator: &Operator) -> &'static str {
    if operator.tls_key == config.tls_key && operator.tls_cert == config.tls_cert {
        "tls.key"
    } else {
        "operator.tls.key"
    }
}

/// The signature policy the configuration sets: `[signatures]`, with the
/// trusted keys read from `signatures.trusted_keys`. A key for an algorithm
/// `signatures.algorithms` does not allow refuses the start.
fn signature_policy(
    settings: &crate::config::SignatureSettings,
) -> Result<crate::signature::Policy, ServeError> {
    let keys = match &settings.trusted_keys {
        None => crate::signature::TrustedKeys::default(),
        Some(file) => {
            let named = |why: String| ServeError::SignatureKeys {
                file: file.clone(),
                why,
            };
            let text = std::fs::read_to_string(file).map_err(|e| named(e.to_string()))?;
            let keys = crate::signature::TrustedKeys::from_jwks(&text);
            match &settings.algorithms {
                None => keys,
                Some(allowed) => keys.and_then(|keys| keys.allowing(allowed)),
            }
            .map_err(|e| named(e.to_string()))?
        }
    };
    Ok(crate::signature::Policy {
        require: settings.require,
        refuse_unsigned: settings.refuse_unsigned,
        keys,
    })
}

/// What the API serves from on a listener of `plane`, as the
/// configuration sets it.
fn app_from(
    config: &Config,
    tenants: Arc<Tenants>,
    plane: Plane,
    signatures: &crate::signature::Policy,
    fetcher: &crate::fetch::Fetcher,
    decryption: &crate::decryption::Keys,
    bodies: &Arc<crate::api::Bodies>,
) -> App {
    tenants.allow_no_expiry(config.keys_no_expiry);
    App {
        tenants,
        limits: Limits {
            body: config.body_limit,
            inflated: config.inflated_limit,
            body_timeout: config.read_timeout,
        },
        bodies: Arc::clone(bodies),
        supported: config.supported_critical.clone(),
        signatures: signatures.clone(),
        retention_default: config.retention_default,
        mcp: config.mcp,
        plane,
        reports: crate::api::ReportGate::new(config.reports),
        rates: crate::limits::Gate::new(config.rates),
        quotas: crate::limits::Quotas::new(config.quota),
        origin: origin_for(config, plane),
        search: crate::search::Search {
            settings: config.search,
            gate: crate::search::Gate::default(),
        },
        persons: crate::person::Turns::default(),
        fetcher: fetcher.clone(),
        decryption: decryption.clone(),
        #[cfg(feature = "fleet")]
        inventory: None,
    }
}

/// The inventory of a server that serves it (`fleet.inventory = true`),
/// set up after its `listeners` are bound: its instance id, read or made in
/// the data directory, the installation's id, read or made in the registry,
/// and the facts of its configuration.
#[cfg(feature = "fleet")]
fn inventory_at_start(
    config: &Config,
    tenants: &Tenants,
    listeners: Vec<crate::inventory::Listener>,
) -> Result<crate::inventory::Inventory, ServeError> {
    use crate::config::{CatalogStore, ObjectStore};
    use crate::inventory::{self, Facts};
    let instance_id = inventory::instance_id(&config.data_dir).map_err(|e| {
        ServeError::Inventory(format!(
            "{}: {e}",
            config.data_dir.join(inventory::INSTANCE_FILE).display()
        ))
    })?;
    let archive_id = tenants
        .deployment()
        .map(|id| crate::audit::chain::hex(&id))
        .map_err(ServeError::Registry)?;
    Ok(inventory::Inventory::new(Facts {
        instance_id,
        archive_id,
        hostname: inventory::hostname(),
        group: config.fleet.group.clone(),
        started_at: time::OffsetDateTime::now_utc(),
        config_sha256: config.source_sha256.clone(),
        tls_profile: config.tls_profile.name(),
        allow_classical_tls: config.tls_profile.allows_classical(),
        listeners,
        catalog_backend: match config.catalog {
            CatalogStore::Local => "local",
            CatalogStore::Postgres(_) => "postgres",
        },
        storage_backend: match (&config.storage.objects, config.storage.parquet) {
            (ObjectStore::Local, _) => "local",
            (ObjectStore::S3(_), None) => "s3",
            (ObjectStore::S3(_), Some(_)) => "parquet",
        },
        data_dir: config.data_dir.clone(),
        retention_default: config.retention_default.to_string(),
        purge_interval_secs: config.purge_interval.as_secs(),
        checkpoint_interval_secs: config.audit.checkpoint_interval.as_secs(),
        anchor_file: config.audit.anchor.is_some(),
        keys_no_expiry: config.keys_no_expiry,
        master_key_backend: config
            .key_wrap
            .backend
            .map_or("file", crate::key_wrap::blob::BackendKind::name),
    }))
}

/// The public origin of the listener of `plane`: `operator.public_origin`
/// for the operator listener, `public_origin` for the tenant listener and
/// for the one listener of a server with no operator listener.
fn origin_for(config: &Config, plane: Plane) -> Option<crate::session::Origin> {
    match plane {
        Plane::Both | Plane::Tenant => config.public_origin.clone(),
        Plane::Operator => config
            .operator
            .as_ref()
            .and_then(|operator| operator.public_origin.clone()),
    }
}

/// Whether key rotation is overdue: the oldest purge or removal waiting
/// for it is older than `rotation_warn`.
pub fn rotation_overdue(
    backlog: &RotationBacklog,
    rotation_warn: Duration,
    now: OffsetDateTime,
) -> bool {
    [backlog.oldest_purge, backlog.oldest_removal]
        .into_iter()
        .flatten()
        .any(|at| now - at > rotation_warn)
}

/// How often `serve` looks at the rotation backlog.
const ROTATION_CHECK: Duration = Duration::from_secs(86_400);

/// The rotation backlog when key rotation is overdue, else `None`, judged
/// by the registry's clock, which wrote the purge and removal times.
pub(crate) fn overdue_backlog(
    tenants: &Tenants,
    rotation_warn: Duration,
) -> Result<Option<RotationBacklog>, TenantError> {
    let backlog = tenants.rotation_backlog()?;
    let now = tenants.registry_clock()?;
    Ok(rotation_overdue(&backlog, rotation_warn, now).then_some(backlog))
}

/// How often the "key cache" job closes the Stores past the bounds, None
/// when no bound is set: half of `idle_close_after`, from 1 s to 60 s, so
/// a Store closes at most half the bound late; 60 s with only
/// `max_open_tenants`, whose opens trim at once and whose passes close
/// what a held Store kept open.
fn key_cache_interval(bounds: crate::tenants::CacheBounds) -> Option<Duration> {
    const MOST: Duration = Duration::from_secs(60);
    match (bounds.idle_close_after, bounds.max_open_tenants) {
        (Some(idle), _) => Some((idle / 2).clamp(Duration::from_secs(1), MOST)),
        (None, Some(_)) => Some(MOST),
        (None, None) => None,
    }
}

/// The "key cache" job: with `key_wrap.idle_close_after` or
/// `max_open_tenants`, it closes the Stores past them, their keys dropped,
/// at [`key_cache_interval`]; None without a bound.
fn key_cache_job(tenants: &Arc<Tenants>) -> Option<Background> {
    let interval = key_cache_interval(tenants.cache_bounds())?;
    let cached = tenants.clone();
    Some(Background::start("key cache", interval, move |_| {
        cached.close_idle();
    }))
}

/// Logs a warning, with counts only, when key rotation is overdue.
fn warn_if_rotation_overdue(tenants: &Tenants, rotation_warn: Duration) {
    let _job = holds::working(By::Rotation);
    match overdue_backlog(tenants, rotation_warn) {
        Ok(Some(backlog)) => {
            tracing::warn!(
                tenants_with_purges = backlog.tenants_with_purges,
                purges = backlog.purges,
                removals = backlog.removals,
                "key rotation overdue: purged vCons and removed tenants stay readable on old copies until it"
            );
        }
        Ok(None) => {}
        Err(_) => tracing::warn!("the key rotation backlog could not be read"),
    }
}

/// How often the server looks for keys that expire soon: at its start, then
/// daily.
const KEY_EXPIRY_CHECK: Duration = Duration::from_secs(86_400);

/// Logs a warning for each key, not revoked, that expires within
/// `keys.expiry_warning_days`
/// ([`Tenants::expiry_warning_days`](crate::tenants::Tenants::expiry_warning_days)):
/// its id, its tenant (none for an operator key) and its expiry. A key's
/// label is not logged, since its maker chose its words.
fn warn_of_expiring_keys(tenants: &Tenants) {
    match tenants.keys_expiring_soon() {
        Ok(keys) => {
            for key in keys {
                let expires_at = key
                    .expires_at
                    .and_then(crate::clock::from_nanos)
                    .and_then(|at| {
                        at.format(&time::format_description::well_known::Rfc3339)
                            .ok()
                    })
                    .unwrap_or_default();
                let tenant = key.tenant.map(|t| t.to_string()).unwrap_or_default();
                tracing::warn!(
                    key = %key.id,
                    tenant = %tenant,
                    expires_at = %expires_at,
                    "a key expires soon: make its replacement and give it to whoever uses this one; from its expiry on, requests with it are refused with key-expired"
                );
            }
        }
        Err(_) => tracing::warn!("the keys could not be read to find those that expire soon"),
    }
}

#[cfg(test)]
mod rotation_clock_tests;

#[cfg(test)]
mod start_tests;

#[cfg(test)]
mod stop_tests;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::envelope::Key;

    mod startup {
        use time::macros::datetime;

        use super::*;

        /// The refusal names the table that was taken out, says what goes
        /// wrong without it, and where the tenants are named.
        #[test]
        fn a_start_without_storage_parquet_over_packed_versions_names_the_table() {
            assert_eq!(
                ServeError::ParquetRemoved { tenants: 2 }.to_string(),
                "2 tenant(s) have versions packed into Parquet files, and the configuration has no \
                 [storage.parquet]: without it the server packs no more, and the start no longer \
                 refuses a bucket with Object Lock or versioning, either of which keeps the bytes of \
                 a pack file that a purge rewrote; put the [storage.parquet] table back, since packed \
                 versions cannot be turned back into objects; vcon-server check names the tenants",
                "the refusal's text"
            );
        }

        const NOW: OffsetDateTime = datetime!(2026-10-25 12:00 UTC);
        const DAY: Duration = Duration::from_secs(86_400);

        #[test]
        fn rotation_is_overdue_once_the_oldest_waiting_work_passes_rotation_warn() {
            let backlog =
                |purge: Option<OffsetDateTime>, removal: Option<OffsetDateTime>| RotationBacklog {
                    tenants_with_purges: u64::from(purge.is_some()),
                    purges: u64::from(purge.is_some()),
                    oldest_purge: purge,
                    removals: u64::from(removal.is_some()),
                    oldest_removal: removal,
                };
            let day_ago = Some(datetime!(2026-10-24 12:00 UTC));
            let older = Some(datetime!(2026-10-24 11:59:59 UTC));
            for (b, overdue) in [
                (backlog(None, None), false),
                (backlog(day_ago, None), false),
                (backlog(older, None), true),
                (backlog(None, older), true),
                (backlog(day_ago, older), true),
            ] {
                assert_eq!(rotation_overdue(&b, DAY, NOW), overdue, "{b:?}");
            }
        }

        #[test]
        fn a_refusal_for_keys_out_of_order_counts_and_points_at_check() {
            let order = KeyOrder {
                wrapped_elsewhere: 1,
                rotations_stopped: 2,
                data_under_other_keys: 3,
                ..KeyOrder::default()
            };
            assert_eq!(
                ServeError::KeysOutOfOrder(order).to_string(),
                "1 tenant key(s) do not unwrap under the master key; \
                 2 key rotation(s) stopped part way; run rekey tenant again; \
                 3 tenant(s) with data under another key; \
                 vcon-server check names the tenants",
                "each count in its fixed place, then where to look"
            );
        }

        /// Catalogs the server may not open are counted apart from keys,
        /// with the system's error, and never a tenant or a path.
        #[test]
        fn a_refusal_for_catalogs_it_may_not_open_gives_the_error_not_a_key() {
            let order = KeyOrder {
                catalogs_unopened: 2,
                unopened_error: Some("Permission denied (os error 13)".to_owned()),
                ..KeyOrder::default()
            };
            assert_eq!(
                ServeError::KeysOutOfOrder(order).to_string(),
                "2 tenant catalog(s) cannot be opened: Permission denied (os error 13); vcon-server check names the tenants"
            );
        }

        /// The anchor refusals name the file, what was found, and what
        /// the operator puts back.
        #[test]
        fn an_anchor_file_ahead_of_the_registry_names_the_file() {
            let file = PathBuf::from("/var/log/vcon-server/anchor.log");
            assert_eq!(
                ServeError::AuditAnchorBehind { file }.to_string(),
                "the audit anchor file /var/log/vcon-server/anchor.log holds a server \
                 checkpoint newer than any the registry holds: the registry was put back from \
                 an older copy; put back its newest copy, then start again",
                "the refusal's text"
            );
        }

        #[test]
        fn an_anchor_file_that_differs_names_the_file() {
            let file = PathBuf::from("/var/log/vcon-server/anchor.log");
            assert_eq!(
                ServeError::AuditAnchorDiffers { file }.to_string(),
                "the audit anchor file /var/log/vcon-server/anchor.log ends with a line that is \
                 not the registry's server checkpoint of that number: the registry or the file \
                 was changed; put back the newest copy of each, then start again",
                "the refusal's text"
            );
        }

        #[test]
        fn the_refused_tenants_warning_gives_a_count_and_names_none() {
            assert_eq!(
                refused_warning(3),
                "3 tenant(s) refused: their audit log is behind, differs from, or could not be \
                 read to compare with, the newest server checkpoint; vcon-server check names them",
                "the warning"
            );
        }

        /// A master key file the tests can open the same registry with
        /// twice.
        fn master_file(dir: &Path) -> PathBuf {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join("master.key");
            std::fs::write(&path, [7u8; 32]).expect("written");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("0600");
            path
        }

        fn started(config: &Config, master: &Path) -> Result<Tenants, ServeError> {
            open_or_give_up(
                config,
                Key::load_master(master).expect("the master key"),
                &crate::backend::Catalogs::Local,
            )
        }

        fn with_anchor(data: &Path, anchor: &Path) -> Config {
            let mut config = super::configured("", "");
            config.data_dir = data.to_owned();
            config.audit.anchor = Some(anchor.to_owned());
            config
        }

        #[test]
        fn a_start_whose_anchor_line_differs_is_refused() {
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            let anchor = outside.path().join("anchor.log");
            std::fs::write(&anchor, "not a line the server writes\n").expect("written");
            let master = master_file(outside.path());
            let refused = started(&with_anchor(data.path(), &anchor), &master);
            assert!(
                matches!(&refused, Err(ServeError::AuditAnchorDiffers { file }) if *file == anchor),
                "refused naming the file: {:?}",
                refused.err()
            );
        }

        #[test]
        fn a_start_behind_its_anchor_file_is_refused() {
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            let anchor = outside.path().join("anchor.log");
            // A line past a registry that holds no server checkpoint.
            std::fs::write(&anchor, "audit_checkpoint n=1 root=00 size=1\n").expect("written");
            let master = master_file(outside.path());
            let refused = started(&with_anchor(data.path(), &anchor), &master);
            assert!(
                matches!(&refused, Err(ServeError::AuditAnchorBehind { file }) if *file == anchor),
                "refused naming the file: {:?}",
                refused.err()
            );
        }

        #[test]
        fn a_start_with_an_anchor_file_not_made_yet_opens() {
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            let anchor = outside.path().join("anchor.log");
            let master = master_file(outside.path());
            assert!(
                started(&with_anchor(data.path(), &anchor), &master).is_ok(),
                "a first start"
            );
        }

        #[test]
        fn a_start_that_cannot_read_its_anchor_file_is_refused() {
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            // A directory where the file should be.
            let master = master_file(outside.path());
            let refused = started(&with_anchor(data.path(), outside.path()), &master);
            assert!(
                matches!(&refused, Err(ServeError::Registry(TenantError::Io))),
                "not read: {:?}",
                refused.err()
            );
        }

        /// A tenant whose catalog was put back from an older copy is
        /// refused by the start; the start goes on.
        #[test]
        fn a_start_refuses_a_rolled_back_tenant_and_serves() {
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            let master = master_file(outside.path());
            let mut config = super::configured("", "");
            config.data_dir = data.path().to_owned();
            let record = |tenants: &Tenants, id| {
                tenants
                    .store(id)
                    .expect("opens")
                    .log(&crate::audit::Entry {
                        actor: crate::audit::Actor::Cli,
                        action: crate::audit::Action::Retention,
                        target: None,
                        version: None,
                        status: crate::audit::NO_ANSWER,
                    })
                    .expect("recorded");
                tenants.checkpoint_tick(
                    Duration::from_secs(120),
                    crate::audit::checkpoint::SignatureScheme::Ed25519,
                    None,
                    &|| false,
                );
            };
            let catalog = |id: crate::ids::TenantId| {
                let dir = data.path().join("tenants").join(id.to_string());
                let mut files: Vec<_> = std::fs::read_dir(&dir)
                    .expect("list")
                    .map(|e| e.expect("entry").path())
                    .filter(|p| p.to_string_lossy().contains("catalog.sqlite"))
                    .collect();
                files.sort();
                files
            };
            let (id, other) = {
                let tenants = started(&config, &master).expect("opens");
                let id = tenants
                    .create(crate::audit::Actor::Cli, "acme", None)
                    .expect("made");
                let other = tenants
                    .create(crate::audit::Actor::Cli, "beta", None)
                    .expect("made");
                record(&tenants, id);
                (id, other)
            };
            let old: Vec<_> = catalog(id)
                .into_iter()
                .map(|p| (p.clone(), std::fs::read(&p).expect("read")))
                .collect();
            {
                let tenants = started(&config, &master).expect("opens");
                record(&tenants, id);
            }
            for path in catalog(id) {
                std::fs::remove_file(path).expect("removed");
            }
            for (path, bytes) in &old {
                std::fs::write(path, bytes).expect("put back");
            }
            let tenants = started(&config, &master).expect("the start goes on");
            assert_eq!(
                tenants.store(id).err(),
                Some(TenantError::RolledBack),
                "acme is refused"
            );
            assert!(tenants.store(other).is_ok(), "beta serves");
        }

        // What a start removes: only what is a leftover in the newest
        // registry and catalogs there were.

        /// Every file below `dir` whose path holds `part`, with its bytes.
        fn files_below(dir: &Path, part: &str) -> Vec<(PathBuf, Vec<u8>)> {
            let mut found = Vec::new();
            let mut left = vec![dir.to_owned()];
            while let Some(dir) = left.pop() {
                for entry in std::fs::read_dir(&dir).expect("list") {
                    let path = entry.expect("entry").path();
                    if path.is_dir() {
                        left.push(path);
                    } else if path.to_string_lossy().contains(part) {
                        let bytes = std::fs::read(&path).expect("read");
                        found.push((path, bytes));
                    }
                }
            }
            found.sort();
            found
        }

        /// Puts the files `old` back in place of every file below `dir`
        /// whose path holds `part`.
        fn put_back(dir: &Path, part: &str, old: &[(PathBuf, Vec<u8>)]) {
            for (path, _) in files_below(dir, part) {
                std::fs::remove_file(path).expect("removed");
            }
            for (path, bytes) in old {
                std::fs::write(path, bytes).expect("put back");
            }
        }

        const WHO: crate::store::Caller = crate::store::Caller {
            key: crate::ids::KeyId([7; 8]),
        };

        /// Stores the `n`th vCon for `id`, then makes the checkpoints of
        /// the logs, with the server checkpoint's line in `anchor`.
        fn store_and_tick(
            tenants: &Tenants,
            id: crate::ids::TenantId,
            n: u8,
            anchor: Option<&Path>,
        ) -> uuid::Uuid {
            let (found, body) = crate::store::testing::vcon(
                &format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc{n:02x}"),
                "kept",
            );
            tenants
                .store(id)
                .expect("opens")
                .create(&WHO, &found, &body)
                .expect("stored");
            tenants.checkpoint_tick(
                Duration::from_secs(120),
                crate::audit::checkpoint::SignatureScheme::Ed25519,
                anchor,
                &|| false,
            );
            found.uuid
        }

        fn tenant(tenants: &Tenants, name: &str) -> crate::ids::TenantId {
            tenants
                .create(crate::audit::Actor::Cli, name, None)
                .expect("made")
        }

        /// The configuration names `anchor`, if any; else none.
        fn on(data: &Path, anchor: Option<&Path>) -> Config {
            let mut config = super::configured("", "");
            config.data_dir = data.to_owned();
            config.audit.anchor = anchor.map(Path::to_owned);
            config
        }

        #[test]
        fn a_start_that_refuses_a_rolled_back_tenant_removes_none_of_its_objects() {
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            let (data, master) = (data.path(), master_file(outside.path()));
            let config = on(data, None);
            let id = {
                let tenants = started(&config, &master).expect("opens");
                let id = tenant(&tenants, "acme");
                store_and_tick(&tenants, id, 1, None);
                id
            };
            let dir = data.join("tenants").join(id.to_string());
            let older = files_below(&dir, "catalog.sqlite");
            let late = {
                let tenants = started(&config, &master).expect("opens");
                store_and_tick(&tenants, id, 2, None)
            };
            let newest = files_below(&dir, "catalog.sqlite");
            let objects = files_below(&dir, "/objects/");
            assert_eq!(objects.len(), 2, "one for each vCon");
            put_back(&dir, "catalog.sqlite", &older);
            {
                let tenants = started(&config, &master).expect("the start goes on");
                assert_eq!(
                    tenants.store(id).err(),
                    Some(TenantError::RolledBack),
                    "acme is refused"
                );
                assert_eq!(tenants.recover_all(), Ok(1), "the sweep leaves it too");
            }
            assert_eq!(
                files_below(&dir, "/objects/"),
                objects,
                "the older catalog names one object: the other is not a leftover"
            );
            // What the problem's page tells the operator to do.
            put_back(&dir, "catalog.sqlite", &newest);
            let tenants = started(&config, &master).expect("starts");
            assert!(
                tenants.store(id).expect("whole").get(&WHO, late).is_ok(),
                "the vCon stored after the older copy reads"
            );
        }

        /// The registry as a command that runs alone opens it.
        fn alone(data: &Path, master: &Path) -> Tenants {
            Tenants::open_unrecovered_in(
                data,
                Key::load_master(master).expect("the master key"),
                Arc::new(OsFs),
                Arc::new(SystemClock),
                crate::backend::ObjectPlace::Local,
                &crate::backend::Catalogs::Local,
            )
            .expect("opens")
        }

        #[test]
        fn a_rolled_back_tenant_gets_no_new_key_until_its_newest_catalog_is_back() {
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            let (data, master) = (data.path(), master_file(outside.path()));
            let config = on(data, None);
            let id = {
                let tenants = started(&config, &master).expect("opens");
                let id = tenant(&tenants, "acme");
                store_and_tick(&tenants, id, 1, None);
                id
            };
            let dir = data.join("tenants").join(id.to_string());
            let older = files_below(&dir, "catalog.sqlite");
            let late = {
                let tenants = started(&config, &master).expect("opens");
                store_and_tick(&tenants, id, 2, None)
            };
            let newest = files_below(&dir, "catalog.sqlite");
            put_back(&dir, "catalog.sqlite", &older);
            {
                let command = alone(data, &master);
                command.recover_alone(None).expect("goes on");
                assert_eq!(
                    command.rekey_tenant(crate::audit::Actor::Cli, id),
                    Err(crate::tenants::TenantError::RolledBack),
                    "refused before anything is changed"
                );
                let order = command.key_order().expect("read");
                assert_eq!(order.rotations_stopped, 0, "no key is pending");
            }
            put_back(&dir, "catalog.sqlite", &newest);
            let command = alone(data, &master);
            command.recover_alone(None).expect("recovers");
            command
                .rekey_tenant(crate::audit::Actor::Cli, id)
                .expect("rotated");
            let read = command.store(id).expect("opens").get(&WHO, late);
            assert_eq!(read.err(), None, "the newest vCon under the new key");
        }

        #[test]
        fn a_tenant_whose_catalog_is_lost_can_be_given_up_and_the_server_starts() {
            use crate::tenants::{Removal, TenantError};
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            let (data, master) = (data.path(), master_file(outside.path()));
            let config = on(data, None);
            let (lost, kept, uuid) = {
                let tenants = started(&config, &master).expect("opens");
                let lost = tenant(&tenants, "acme");
                store_and_tick(&tenants, lost, 1, None);
                let kept = tenant(&tenants, "beta");
                (lost, kept, store_and_tick(&tenants, kept, 2, None))
            };
            let dir = data.join("tenants").join(lost.to_string());
            put_back(&dir, "catalog.sqlite", &[]);
            {
                let command = alone(data, &master);
                command.recover_alone(None).expect("goes on");
                for removal in [Removal::Empty, Removal::Force] {
                    assert_eq!(
                        command.remove(crate::audit::Actor::Cli, lost, removal),
                        Err(TenantError::Io),
                        "{removal:?}: what the tenant kept, or a hold, cannot be ruled out"
                    );
                }
                assert!(dir.exists(), "its objects are still there");
                command
                    .remove(
                        crate::audit::Actor::Cli,
                        lost,
                        Removal::ForceOverridingHolds,
                    )
                    .expect("given up");
            }
            assert!(!dir.exists(), "what was left of it is gone");
            let tenants = started(&config, &master).expect("starts again");
            let read = tenants.store(kept).expect("opens").get(&WHO, uuid);
            assert_eq!(read.err(), None, "the other tenant is served");
        }

        #[test]
        fn a_command_alone_removes_no_object_of_a_rolled_back_tenant() {
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            let (data, master) = (data.path(), master_file(outside.path()));
            let config = on(data, None);
            let (id, older) = {
                let tenants = started(&config, &master).expect("opens");
                let id = tenant(&tenants, "acme");
                store_and_tick(&tenants, id, 1, None);
                drop(tenants);
                let dir = data.join("tenants").join(id.to_string());
                (id, files_below(&dir, "catalog.sqlite"))
            };
            {
                let tenants = started(&config, &master).expect("opens");
                store_and_tick(&tenants, id, 2, None);
            }
            let dir = data.join("tenants").join(id.to_string());
            let objects = files_below(&dir, "/objects/");
            put_back(&dir, "catalog.sqlite", &older);
            let command = alone(data, &master);
            command.recover_alone(None).expect("recovers what is whole");
            drop(command.store(id).expect("the command opens the tenant"));
            assert_eq!(
                files_below(&dir, "/objects/"),
                objects,
                "the vCon stored after the older copy keeps its object"
            );
        }

        #[test]
        fn a_start_behind_its_anchor_removes_no_tenant_and_no_object() {
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            let (data, master) = (data.path(), master_file(outside.path()));
            let anchor = outside.path().join("anchor.log");
            let config = on(data, Some(&anchor));
            {
                let tenants = started(&config, &master).expect("opens");
                let first = tenant(&tenants, "acme");
                store_and_tick(&tenants, first, 1, Some(&anchor));
            }
            let older = files_below(data, "server.sqlite");
            let late = {
                let tenants = started(&config, &master).expect("opens");
                let late = tenant(&tenants, "beta");
                store_and_tick(&tenants, late, 2, Some(&anchor));
                late
            };
            let objects = files_below(data, "/objects/");
            assert_eq!(objects.len(), 2, "one for each tenant");
            put_back(data, "server.sqlite", &older);
            let refused = started(&config, &master);
            assert!(
                matches!(&refused, Err(ServeError::AuditAnchorBehind { .. })),
                "refused: {:?}",
                refused.err()
            );
            let command = alone(data, &master);
            command
                .recover_alone(Some(&anchor))
                .expect("goes on without the recovery");
            assert!(
                data.join("tenants")
                    .join(late.to_string())
                    .join("catalog.sqlite")
                    .exists(),
                "the tenant the older registry has no row of is kept"
            );
            assert_eq!(files_below(data, "/objects/"), objects, "and every object");
        }

        #[test]
        fn a_missing_tenant_catalog_is_refused_and_its_objects_are_kept() {
            for empty in [false, true] {
                let (data, outside) = (
                    tempfile::tempdir().expect("dir"),
                    tempfile::tempdir().expect("dir"),
                );
                let (data, master) = (data.path(), master_file(outside.path()));
                let config = on(data, None);
                let id = {
                    let tenants = started(&config, &master).expect("opens");
                    let id = tenant(&tenants, "acme");
                    store_and_tick(&tenants, id, 1, None);
                    id
                };
                let dir = data.join("tenants").join(id.to_string());
                let objects = files_below(&dir, "/objects/");
                assert_eq!(objects.len(), 1, "the vCon's");
                put_back(&dir, "catalog.sqlite", &[]);
                let catalog = dir.join("catalog.sqlite");
                if empty {
                    std::fs::write(&catalog, "").expect("a copy that stopped at once");
                }
                let Err(refused) = started(&config, &master) else {
                    panic!("empty {empty}: the start is refused");
                };
                let refused = refused.to_string();
                let wanted = format!(
                    "the catalog of tenant {id} is missing or empty: put back its newest copy, \
                     or give up its vCons with tenant remove {id} --force --override-holds; \
                     vcon-server check"
                );
                assert!(
                    refused.contains(&wanted),
                    "empty {empty}: the tenant and both ways on, not cut: {refused}"
                );
                assert_eq!(
                    files_below(&dir, "/objects/"),
                    objects,
                    "empty {empty}: nothing was taken for a leftover"
                );
                assert_eq!(catalog.exists(), empty, "and no catalog was made");
            }
        }

        #[test]
        fn a_start_still_removes_the_leftovers_of_a_whole_tenant() {
            let (data, outside) = (
                tempfile::tempdir().expect("dir"),
                tempfile::tempdir().expect("dir"),
            );
            let (data, master) = (data.path(), master_file(outside.path()));
            let config = on(data, None);
            let id = {
                let tenants = started(&config, &master).expect("opens");
                let id = tenant(&tenants, "acme");
                store_and_tick(&tenants, id, 1, None);
                id
            };
            let dir = data.join("tenants").join(id.to_string());
            let kept = files_below(&dir, "/objects/");
            let leftover = crate::ids::VersionId::generate().to_string();
            std::fs::write(dir.join("objects").join(&leftover), "cut off").expect("written");
            let no_row = data
                .join("tenants")
                .join(crate::ids::TenantId::generate().to_string());
            std::fs::create_dir(&no_row).expect("a create cut off");
            drop(started(&config, &master).expect("starts"));
            assert_eq!(
                files_below(&dir, "/objects/"),
                kept,
                "the object no row names is gone before the server listens"
            );
            assert!(!no_row.exists(), "and the tenant with no row");
        }
    }
    use crate::retention::Retention;

    #[test]
    fn the_api_takes_its_limits_and_extensions_from_the_configuration() {
        let dir = tempfile::tempdir().expect("temp dir");
        let tenants = Arc::new(
            Tenants::open(
                dir.path(),
                Key::generate().expect("key"),
                Arc::new(OsFs),
                Arc::new(SystemClock),
            )
            .expect("opens"),
        );
        let config = Config {
            listen: "127.0.0.1:8443".parse().expect("address"),
            tls_cert: "cert.pem".into(),
            tls_key: "key.pem".into(),
            tls_profile: crate::tls::Profile::default(),
            data_dir: dir.path().to_owned(),
            master_key: Some("master.key".into()),
            retention_default: Retention::Months(18),
            purge_interval: Duration::from_secs(3600),
            rotation_warn: Duration::from_secs(86400),
            body_limit: 12_345,
            body_memory: 98_765,
            inflated_limit: 67_890,
            read_timeout: Duration::from_secs(17),
            connection: crate::api::ConnectionLimits::default(),
            threads: crate::runtime::serve_default(),
            supported_critical: ["known".to_owned()].into(),
            mcp: crate::mcp::Limits {
                calls_per_second: 3,
                concurrent: 4,
                response_bytes: 5,
                write_tools: crate::mcp::WriteTools::ALL,
            },
            search: crate::search::Settings {
                enabled: true,
                max_scan: 6,
                ..crate::search::Settings::DEFAULT
            },
            reports: crate::api::ReportLimits::DEFAULT,
            rates: crate::config::RateLimits::default(),
            quota: crate::limits::Quota::default(),
            storage: crate::config::Storage::default(),
            export: crate::config::Export::default(),
            catalog: crate::config::CatalogStore::Local,
            operator: None,
            public_origin: None,
            keys_no_expiry: false,
            keys_expiry_warning_days: 45,
            key_wrap: crate::config::KeyWrapSettings::default(),
            audit: crate::config::AuditSettings::default(),
            backup: crate::config::BackupSettings::default(),
            signatures: crate::config::SignatureSettings::default(),
            url_fetch: crate::fetch::Settings::default(),
            decryption_key_dir: None,
            recording_law_acknowledged: false,
            log_catalog_holds: false,
            fleet: crate::config::FleetSettings::default(),
            source_sha256: None,
        };
        let other = tempfile::tempdir().expect("temp dir");
        let mut three = config.clone();
        three.data_dir = other.path().to_owned();
        three.key_wrap.start_parallel = 3;
        let started = open_or_give_up(
            &three,
            Key::generate().expect("key"),
            &crate::backend::Catalogs::Local,
        )
        .expect("a start opens a new registry");
        assert_eq!(
            started.start_parallel(),
            3,
            "key_wrap.start_parallel reaches the start's key check"
        );
        assert_eq!(
            started.expiry_warning_days(),
            45,
            "keys.expiry_warning_days reaches the registry before the warning job and the gauge read it"
        );
        drop(started);
        let mut bounded = config.clone();
        let fourth = tempfile::tempdir().expect("temp dir");
        bounded.data_dir = fourth.path().to_owned();
        bounded.key_wrap.idle_close_after = Some(Duration::from_secs(900));
        bounded.key_wrap.max_open_tenants = std::num::NonZeroUsize::new(64);
        let started = open_or_give_up(
            &bounded,
            Key::generate().expect("key"),
            &crate::backend::Catalogs::Local,
        )
        .expect("a start opens a new registry");
        assert_eq!(
            started.cache_bounds(),
            bounded.key_wrap.cache_bounds(),
            "key_wrap.idle_close_after and max_open_tenants reach the registry before its key check"
        );
        drop(started);
        assert!(
            tenants.no_expiry_allowed(),
            "before the configuration is applied a key may have no expiry"
        );
        let fetcher = crate::fetch::Fetcher::new(config.url_fetch.clone(), config.tls_profile)
            .expect("a client");
        let bodies = Arc::new(crate::api::Bodies::new(
            config.body_memory,
            config.largest_held(),
        ));
        let app = app_from(
            &config,
            tenants.clone(),
            Plane::Tenant,
            &Default::default(),
            &fetcher,
            &Default::default(),
            &bodies,
        );
        assert!(
            Arc::ptr_eq(&app.bodies, &bodies),
            "the room the listeners share"
        );
        assert!(
            !tenants.no_expiry_allowed(),
            "keys.no_expiry = false reaches the registry the API makes keys in"
        );
        assert_eq!(app.plane, Plane::Tenant, "the plane it was given");
        assert!(Arc::ptr_eq(&app.tenants, &tenants));
        assert_eq!(app.limits.body, 12_345);
        assert_eq!(app.limits.inflated, 67_890);
        assert_eq!(app.limits.body_timeout, Duration::from_secs(17));
        assert_eq!(app.supported, config.supported_critical);
        assert_eq!(app.retention_default, config.retention_default);
        assert_eq!(app.mcp, config.mcp);
        assert_eq!(app.origin, None, "no public origin is configured");
    }

    /// The registry a server's start opens serves each tenant on local
    /// objects with the group sync of its commits (synchronous NORMAL), as
    /// #280 made it; release 0.4.18 served them with FULL.
    #[test]
    fn a_start_serves_tenants_on_local_objects_with_the_group_sync() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut config = configured("", "");
        config.data_dir = dir.path().to_owned();
        let tenants = open_or_give_up(
            &config,
            Key::generate().expect("key"),
            &crate::backend::Catalogs::Local,
        )
        .expect("a start opens a new registry");
        let id = tenants
            .create(crate::audit::Actor::Cli, "acme", None)
            .expect("made");
        let synchronous: i64 = tenants
            .store(id)
            .expect("its store")
            .conn_for_test()
            .pragma_query_value(None, "synchronous", |r| r.get(0))
            .expect("reads synchronous");
        assert_eq!(
            synchronous, 1,
            "NORMAL: the served tenant's commits share a group sync"
        );
    }

    fn bounds(idle: Option<u64>, cap: Option<usize>) -> crate::tenants::CacheBounds {
        crate::tenants::CacheBounds {
            idle_close_after: idle.map(Duration::from_secs),
            max_open_tenants: cap.and_then(std::num::NonZeroUsize::new),
        }
    }

    #[test]
    fn without_bounds_no_key_cache_job_runs() {
        assert_eq!(
            key_cache_interval(bounds(None, None)),
            None,
            "nothing to close"
        );
    }

    #[tokio::test]
    async fn the_key_cache_job_closes_an_idle_store_and_stops() {
        let dir = tempfile::tempdir().expect("temp dir");
        let start = time::macros::datetime!(2026-11-26 12:00 UTC);
        let clock = Arc::new(crate::clock::ManualClock::at(start));
        let tenants = Arc::new(
            Tenants::open(
                dir.path(),
                Key::generate().expect("key"),
                Arc::new(OsFs),
                clock.clone(),
            )
            .expect("opens"),
        );
        assert!(key_cache_job(&tenants).is_none(), "no bound, no job");
        let id = tenants
            .create(crate::audit::Actor::Cli, "acme", None)
            .expect("made");
        let weak = Arc::downgrade(&tenants.store(id).expect("opened"));
        tenants.set_cache_bounds(bounds(Some(1), None));
        clock.set(start + time::Duration::seconds(2));
        let job = key_cache_job(&tenants).expect("a bound, a job");
        // The job's first run is at its start; wait for it, bounded.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while weak.upgrade().is_some() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Background::stop_all(vec![job]).await;
        assert!(
            weak.upgrade().is_none(),
            "the idle Store was closed by the job"
        );
    }

    #[test]
    fn the_key_cache_job_runs_at_half_the_idle_bound() {
        assert_eq!(
            key_cache_interval(bounds(Some(10), None)),
            Some(Duration::from_secs(5)),
            "a Store closes at most 5 s late"
        );
    }

    #[test]
    fn the_key_cache_job_runs_at_least_once_a_minute() {
        assert_eq!(
            key_cache_interval(bounds(Some(900), Some(64))),
            Some(Duration::from_secs(60)),
            "half of 900 s is past the minute"
        );
        assert_eq!(
            key_cache_interval(bounds(None, Some(64))),
            Some(Duration::from_secs(60)),
            "with only the cap, once a minute"
        );
    }

    #[test]
    fn the_key_cache_job_runs_at_most_once_a_second() {
        assert_eq!(
            key_cache_interval(bounds(Some(1), None)),
            Some(Duration::from_secs(1)),
            "half of 1 s is raised to 1 s"
        );
    }

    /// A registry of `n` tenants in a new directory, the first `packed` of
    /// them with one version placed in a pack file, every Store closed:
    /// the directory and a master key file to open it again with.
    fn made_registry(n: usize, packed: usize) -> (tempfile::TempDir, std::path::PathBuf) {
        use std::io::Read as _;
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("temp dir");
        let key = dir.path().join("master.key");
        let mut bytes = [0_u8; 32];
        std::fs::File::open("/dev/urandom")
            .expect("urandom")
            .read_exact(&mut bytes)
            .expect("32 random bytes");
        std::fs::write(&key, bytes).expect("key file");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o400)).expect("mode");
        let tenants = reopened(dir.path(), &key);
        let caller = crate::store::Caller {
            key: Key::generate().expect("key").id(),
        };
        for i in 0..n {
            let id = tenants
                .create(crate::audit::Actor::Cli, &format!("tenant-{i}"), None)
                .expect("made");
            if i < packed {
                let store = tenants.store(id).expect("its store");
                let (found, body) =
                    crate::store::testing::vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc40", "k");
                store.create(&caller, &found, &body).expect("stored");
                let changed = store
                    .conn_for_test()
                    .execute(
                        "UPDATE version SET place_file = randomblob(16), place_group = 0, \
                         place_row = 0",
                        [],
                    )
                    .expect("placed in a pack file");
                assert_eq!(changed, 1, "one version placed");
            }
        }
        (dir, key)
    }

    /// The registry in `dir` opened afresh under the key in `key`: no
    /// Store open, none counted.
    fn reopened(dir: &std::path::Path, key: &std::path::Path) -> Tenants {
        Tenants::open(
            dir,
            Key::load_master(key).expect("master key"),
            Arc::new(OsFs),
            Arc::new(crate::clock::ManualClock::at(
                time::macros::datetime!(2026-11-27 12:00 UTC),
            )),
        )
        .expect("opens")
    }

    /// A configuration with `max_open_tenants` set to `cap`, or none.
    fn capped(cap: Option<usize>) -> Config {
        let mut config = configured("", "");
        config.key_wrap.max_open_tenants = cap.and_then(std::num::NonZeroUsize::new);
        config
    }

    #[test]
    fn a_start_opens_each_tenants_store_once() {
        let (dir, key) = made_registry(5, 0);
        let tenants = reopened(dir.path(), &key);
        examine_at_start(&tenants, &capped(None)).expect("a sound registry starts");
        assert_eq!(tenants.opens_for_test(), 5, "one open a tenant");
    }

    /// Found on 2026-11-27: with max_open_tenants, the key check left only
    /// the cap open and the packed-version check opened every other
    /// tenant's Store again, so a start opened each Store twice.
    #[test]
    fn a_start_capped_at_one_opens_each_tenants_store_once() {
        let (dir, key) = made_registry(5, 0);
        let tenants = reopened(dir.path(), &key);
        examine_at_start(&tenants, &capped(Some(1))).expect("a sound registry starts");
        assert_eq!(tenants.opens_for_test(), 5, "one open a tenant, not two");
    }

    #[test]
    fn a_start_capped_below_the_tenants_opens_each_store_once() {
        let (dir, key) = made_registry(8, 0);
        let tenants = reopened(dir.path(), &key);
        examine_at_start(&tenants, &capped(Some(3))).expect("a sound registry starts");
        assert_eq!(tenants.opens_for_test(), 8, "one open a tenant, not two");
    }

    #[test]
    fn a_start_capped_at_the_tenants_keeps_every_store_open() {
        let (dir, key) = made_registry(4, 0);
        let tenants = reopened(dir.path(), &key);
        let config = capped(Some(4));
        examine_at_start(&tenants, &config).expect("a sound registry starts");
        // A second check finds every Store still open: none was closed.
        examine_at_start(&tenants, &config).expect("and starts again");
        assert_eq!(
            tenants.opens_for_test(),
            4,
            "nothing closed, nothing opened twice"
        );
    }

    #[test]
    fn a_capped_start_leaves_no_more_than_the_cap_open() {
        let (dir, key) = made_registry(5, 0);
        let tenants = reopened(dir.path(), &key);
        let config = capped(Some(2));
        examine_at_start(&tenants, &config).expect("a sound registry starts");
        // The cap set again by hand: a pass now closes what the start left
        // past it.
        tenants.set_cache_bounds(config.key_wrap.cache_bounds());
        let closed = tenants.close_idle();
        assert_eq!(
            closed.closed, 0,
            "the start kept to the cap itself: {closed:?}"
        );
    }

    #[test]
    fn a_capped_start_refuses_a_packed_version_without_parquet_storage() {
        // The packed tenant is the first: the cap of 1 closes its Store
        // long before the key check ends.
        let (dir, key) = made_registry(3, 1);
        let tenants = reopened(dir.path(), &key);
        assert!(
            matches!(
                examine_at_start(&tenants, &capped(Some(1))),
                Err(ServeError::ParquetRemoved { tenants: 1 })
            ),
            "the packed tenant is counted though its Store was closed"
        );
    }

    #[test]
    fn a_start_counts_the_same_packed_tenants_with_and_without_a_cap() {
        let (dir, key) = made_registry(4, 2);
        for cap in [None, Some(1), Some(3)] {
            let tenants = reopened(dir.path(), &key);
            assert!(
                matches!(
                    examine_at_start(&tenants, &capped(cap)),
                    Err(ServeError::ParquetRemoved { tenants: 2 })
                ),
                "two packed tenants, cap {cap:?}"
            );
        }
    }

    #[test]
    fn a_start_with_no_tenant_opens_nothing() {
        let (dir, key) = made_registry(0, 0);
        let tenants = reopened(dir.path(), &key);
        examine_at_start(&tenants, &capped(Some(1))).expect("an empty registry starts");
        assert_eq!(tenants.opens_for_test(), 0, "no Store to open");
    }

    #[test]
    fn a_capped_start_with_parquet_storage_opens_each_store_once() {
        let (dir, key) = made_registry(5, 1);
        let tenants = reopened(dir.path(), &key);
        let mut config = capped(Some(1));
        config.storage.parquet = Some(ParquetSettings {
            pack_interval: crate::config::PACK_INTERVAL,
            pack_limit: crate::config::PACK_LIMIT,
            reader_grace: crate::config::READER_GRACE,
        });
        examine_at_start(&tenants, &config).expect("packed versions are kept with Parquet on");
        assert_eq!(tenants.opens_for_test(), 5, "no packed-version pass at all");
    }

    /// A configuration with these lines before and after the least one.
    fn configured(first: &str, last: &str) -> Config {
        let text = format!(
            "{first}listen = \"127.0.0.1:8443\"\ndata_dir = \"/var/lib/vcon-server\"\n\
             master_key = \"/etc/vcon-server/master.key\"\n[tls]\ncert = \"/c.pem\"\n\
             key = \"/k.pem\"\n{last}"
        );
        crate::config::parse(&text).expect("a configuration")
    }

    const OPERATOR: &str =
        "[operator]\nlisten = \"127.0.0.1:8444\"\npublic_origin = \"https://ops.example.com\"\n";

    #[test]
    fn each_listener_takes_its_own_public_origin() {
        let config = configured("public_origin = \"https://vcon.example.com\"\n", OPERATOR);
        let origin = |plane| origin_for(&config, plane).map(|o| o.as_str().to_owned());
        assert_eq!(
            origin(Plane::Tenant).as_deref(),
            Some("https://vcon.example.com"),
            "`listen` takes public_origin"
        );
        assert_eq!(
            origin(Plane::Operator).as_deref(),
            Some("https://ops.example.com"),
            "`operator.listen` takes operator.public_origin"
        );
    }

    #[test]
    fn the_one_listener_of_a_server_takes_public_origin_for_both_planes() {
        let config = configured("public_origin = \"https://vcon.example.com\"\n", "");
        assert_eq!(
            origin_for(&config, Plane::Both),
            crate::session::Origin::parse("https://vcon.example.com"),
            "tenants' and operators' sessions come from the one origin"
        );
    }

    #[test]
    fn a_listener_with_no_public_origin_has_none_and_does_not_take_the_other_s() {
        let config = configured("", OPERATOR);
        assert_eq!(
            origin_for(&config, Plane::Tenant),
            None,
            "not the operator's"
        );
        let config = configured("public_origin = \"https://vcon.example.com\"\n", "");
        assert_eq!(
            origin_for(&config, Plane::Operator),
            None,
            "not the tenant's"
        );
        let config = configured("", "");
        assert_eq!(origin_for(&config, Plane::Both), None, "none is configured");
    }

    mod sweeps {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        use time::macros::datetime;
        use uuid::Uuid;

        use crate::audit::Actor;
        use crate::ids::{KeyId, TenantId};
        use crate::retention::Retention;
        use crate::serve::{
            PackRunReport, SweepReport, every, lead_checkpoint, lead_pack, lead_sweep, lease_for,
            sweep, sweep_while,
        };
        use crate::store::Caller;
        use crate::store::testing::vcon;
        use crate::tenants::{Tenants, fixture};

        const CALLER: Caller = Caller { key: KeyId([7; 8]) };

        /// A vCon stored and deleted in `id` while seven years apply, so
        /// it waits hidden for a sweep.
        fn deleted(tenants: &Tenants, id: TenantId, uuid: &str) -> Uuid {
            let store = tenants.store(id).expect("its store");
            let (found, body) = vcon(uuid, "kept");
            store.create(&CALLER, &found, &body).expect("stored");
            store
                .delete(&CALLER, found.uuid, Retention::Years(7))
                .expect("deleted");
            found.uuid
        }

        /// How many versions `id` still keeps.
        fn kept(tenants: &Tenants, id: TenantId) -> u64 {
            tenants
                .store(id)
                .expect("its store")
                .counts()
                .expect("counts")
                .versions
        }

        #[test]
        fn a_sweep_purges_what_is_due_in_each_tenant_under_its_own_period() {
            let f = fixture();
            let own = f
                .tenants
                .create(Actor::Cli, "own", Some(Retention::Days(1)))
                .expect("made");
            let default = f.tenants.create(Actor::Cli, "default", None).expect("made");
            let long = f
                .tenants
                .create(Actor::Cli, "long", Some(Retention::Years(7)))
                .expect("made");
            deleted(&f.tenants, own, "0199e5c6-0d7a-7c11-8000-000000000001");
            deleted(&f.tenants, default, "0199e5c6-0d7a-7c11-8000-000000000002");
            deleted(&f.tenants, long, "0199e5c6-0d7a-7c11-8000-000000000003");
            f.clock.set(datetime!(2026-10-25 13:00 UTC));

            let report = sweep(&f.tenants, Retention::Days(1), &|| false);

            assert_eq!(
                report,
                SweepReport {
                    purged: 2,
                    expired: 0,
                    failed: 0
                }
            );
            assert_eq!(kept(&f.tenants, own), 0);
            assert_eq!(kept(&f.tenants, default), 0);
            assert_eq!(kept(&f.tenants, long), 1, "seven years have not passed");
        }

        const T0: time::OffsetDateTime = datetime!(2026-10-23 12:00 UTC);

        /// A vCon stored live in `id` at the clock's time.
        fn live(tenants: &Tenants, id: TenantId, uuid: &str) -> Uuid {
            let store = tenants.store(id).expect("its store");
            let (found, body) = vcon(uuid, "live");
            store.create(&CALLER, &found, &body).expect("stored");
            found.uuid
        }

        fn is_live(tenants: &Tenants, id: TenantId, uuid: Uuid) -> bool {
            let store = tenants.store(id).expect("its store");
            store.get(&CALLER, uuid).is_ok()
        }

        fn set_live_retention(tenants: &Tenants, id: TenantId, period: &str) {
            tenants
                .set_settings(
                    Actor::Cli,
                    id,
                    &serde_json::json!({ "live_retention": period }),
                )
                .expect("set");
        }

        fn expired_by(f: &crate::tenants::Fixture, at: time::OffsetDateTime) -> u64 {
            f.clock.set(at);
            let report = sweep(&f.tenants, Retention::Years(7), &|| false);
            assert_eq!(report.failed, 0, "swept");
            report.expired
        }

        #[test]
        fn a_tenant_with_the_setting_off_is_never_touched() {
            let f = fixture();
            let id = f.tenants.create(Actor::Cli, "off", None).expect("made");
            let uuid = live(&f.tenants, id, "0199e5c6-0d7a-7c11-8000-000000000001");

            assert_eq!(
                expired_by(&f, T0 + time::Duration::days(20_000)),
                0,
                "fifty years on"
            );
            assert!(is_live(&f.tenants, id, uuid), "a live vCon is never purged");

            set_live_retention(&f.tenants, id, "off");
            assert_eq!(
                expired_by(&f, T0 + time::Duration::days(20_001)),
                0,
                "off set explicitly is off"
            );
            assert!(is_live(&f.tenants, id, uuid), "still live");
        }

        #[test]
        fn turning_the_setting_on_expires_nothing_until_a_full_period_has_passed() {
            let f = fixture();
            let id = f.tenants.create(Actor::Cli, "on", None).expect("made");
            let uuid = live(&f.tenants, id, "0199e5c6-0d7a-7c11-8000-000000000001");
            // The vCon is more than a year old when the setting is set.
            let set_at = T0 + time::Duration::days(400);
            f.clock.set(set_at);
            set_live_retention(&f.tenants, id, "30d");

            assert_eq!(expired_by(&f, set_at), 0, "not at once");
            assert_eq!(
                expired_by(
                    &f,
                    set_at + time::Duration::days(30) - time::Duration::seconds(1)
                ),
                0,
                "not a second before the period"
            );
            assert!(is_live(&f.tenants, id, uuid), "kept");
            assert_eq!(
                expired_by(&f, set_at + time::Duration::days(30)),
                1,
                "one period after it was set"
            );
            assert!(!is_live(&f.tenants, id, uuid), "expired");
            assert_eq!(
                expired_by(&f, set_at + time::Duration::days(31)),
                0,
                "a sweep again finds nothing"
            );
        }

        #[test]
        fn a_changed_period_restarts_the_floor_and_the_same_one_does_not() {
            let f = fixture();
            let id = f.tenants.create(Actor::Cli, "change", None).expect("made");
            let uuid = live(&f.tenants, id, "0199e5c6-0d7a-7c11-8000-000000000001");
            let set_at = T0 + time::Duration::days(400);
            f.clock.set(set_at);
            set_live_retention(&f.tenants, id, "30d");

            // The same period again, 20 days in: no change.
            f.clock.set(set_at + time::Duration::days(20));
            set_live_retention(&f.tenants, id, "30d");
            // A longer one, 25 days in: a change, from then on.
            f.clock.set(set_at + time::Duration::days(25));
            set_live_retention(&f.tenants, id, "60d");

            assert_eq!(
                expired_by(&f, set_at + time::Duration::days(84)),
                0,
                "60 days after the change are not over"
            );
            assert!(is_live(&f.tenants, id, uuid), "kept");
            assert_eq!(
                expired_by(&f, set_at + time::Duration::days(85)),
                1,
                "60 days after the change"
            );
        }

        #[test]
        fn a_held_vcon_is_kept_and_a_renewed_one_restarts() {
            let f = fixture();
            let id = f.tenants.create(Actor::Cli, "held", None).expect("made");
            let held = live(&f.tenants, id, "0199e5c6-0d7a-7c11-8000-000000000001");
            let renewed = live(&f.tenants, id, "0199e5c6-0d7a-7c11-8000-000000000002");
            let plain = live(&f.tenants, id, "0199e5c6-0d7a-7c11-8000-000000000003");
            let store = f.tenants.store(id).expect("its store");
            store.set_hold(&CALLER, held, true).expect("held");
            set_live_retention(&f.tenants, id, "30d");
            f.clock.set(T0 + time::Duration::days(20));
            store.renew(&CALLER, renewed).expect("renewed");

            assert_eq!(
                expired_by(&f, T0 + time::Duration::days(30)),
                1,
                "only the one neither held nor renewed"
            );
            assert!(is_live(&f.tenants, id, held), "held");
            assert!(is_live(&f.tenants, id, renewed), "renewed");
            assert!(!is_live(&f.tenants, id, plain), "plain");
            assert_eq!(
                expired_by(&f, T0 + time::Duration::days(50)),
                1,
                "the renewed one, a period after its renewal"
            );
            assert!(is_live(&f.tenants, id, held), "held for ever");
        }

        #[test]
        fn an_expired_vcon_is_purged_by_the_tenants_retention_in_the_same_sweep() {
            let f = fixture();
            let id = f
                .tenants
                .create(Actor::Cli, "short", Some(Retention::Days(1)))
                .expect("made");
            let long = f
                .tenants
                .create(Actor::Cli, "long", Some(Retention::Years(7)))
                .expect("made");
            live(&f.tenants, id, "0199e5c6-0d7a-7c11-8000-000000000001");
            live(&f.tenants, long, "0199e5c6-0d7a-7c11-8000-000000000002");
            set_live_retention(&f.tenants, id, "30d");
            set_live_retention(&f.tenants, long, "30d");
            f.clock.set(T0 + time::Duration::days(30));

            let report = sweep(&f.tenants, Retention::Years(7), &|| false);

            assert_eq!(
                report,
                SweepReport {
                    purged: 1,
                    expired: 2,
                    failed: 0
                },
                "both expired; the version of the short retention is purged at once"
            );
            assert_eq!(kept(&f.tenants, id), 0, "nothing left");
            assert_eq!(
                kept(&f.tenants, long),
                1,
                "hidden until its retention passes"
            );
            let records = f.tenants.store(long).expect("its store").records();
            let expire = records
                .iter()
                .find(|r| r["action"] == "expire")
                .expect("an expire record");
            assert_eq!(expire["actor"], "sweep", "by the sweep");
        }

        #[test]
        fn a_tenant_whose_settings_do_not_read_back_expires_nothing_and_is_counted() {
            let f = fixture();
            let damaged = f.tenants.create(Actor::Cli, "damaged", None).expect("made");
            let fine = f.tenants.create(Actor::Cli, "fine", None).expect("made");
            let one = live(&f.tenants, damaged, "0199e5c6-0d7a-7c11-8000-000000000001");
            let two = live(&f.tenants, fine, "0199e5c6-0d7a-7c11-8000-000000000002");
            f.tenants
                .put_setting_unseen_for_test(damaged, "live_retention", "1d");
            set_live_retention(&f.tenants, fine, "1d");
            f.clock.set(T0 + time::Duration::days(2));

            let report = sweep(&f.tenants, Retention::Years(7), &|| false);

            assert_eq!(report.failed, 1, "the damaged tenant");
            assert_eq!(report.expired, 1, "the other tenant is swept");
            assert!(is_live(&f.tenants, damaged, one), "nothing of it expired");
            assert!(!is_live(&f.tenants, fine, two), "expired");
        }

        #[test]
        fn a_change_of_the_setting_while_a_step_runs_ends_it() {
            let f = fixture();
            let id = f.tenants.create(Actor::Cli, "moving", None).expect("made");
            for n in 1..=3 {
                live(
                    &f.tenants,
                    id,
                    &format!("0199e5c6-0d7a-7c11-8000-00000000000{n}"),
                );
            }
            set_live_retention(&f.tenants, id, "1d");
            f.clock.set(T0 + time::Duration::days(2));
            let asked = AtomicUsize::new(0);
            // The stop test is asked before the tenant, then before the
            // second vCon: the administrator lengthens the period there.
            let stopping = || {
                if asked.fetch_add(1, Ordering::SeqCst) == 1 {
                    set_live_retention(&f.tenants, id, "30d");
                }
                false
            };

            let report = sweep(&f.tenants, Retention::Years(7), &stopping);

            assert_eq!(
                report.expired, 1,
                "the first vCon, judged by the old setting"
            );
            assert_eq!(
                expired_by(&f, T0 + time::Duration::days(3)),
                0,
                "the new setting holds the rest a full period from the change"
            );
        }

        #[test]
        fn a_lease_lasts_two_intervals_so_its_holder_renews_it_in_time() {
            assert_eq!(
                lease_for(Duration::from_secs(3_600)),
                Duration::from_secs(7_200),
                "an hour's sweep holds its lease two hours"
            );
        }

        #[test]
        fn a_server_with_a_data_directory_always_leads_the_sweep() {
            let f = fixture();
            let own = f
                .tenants
                .create(Actor::Cli, "own", Some(Retention::Days(1)))
                .expect("made");
            deleted(&f.tenants, own, "0199e5c6-0d7a-7c11-8000-000000000001");
            f.clock.set(datetime!(2026-10-25 13:00 UTC));
            assert_eq!(
                lead_sweep(
                    &f.tenants,
                    Retention::Days(1),
                    lease_for(Duration::from_secs(60)),
                    &|| false
                ),
                Some(SweepReport {
                    purged: 1,
                    expired: 0,
                    failed: 0
                }),
                "one process: it always holds the lease"
            );
            assert_eq!(kept(&f.tenants, own), 0, "purged");
        }

        #[test]
        fn a_server_with_a_data_directory_always_leads_the_pack_run() {
            let f = fixture();
            let settings = crate::config::ParquetSettings {
                pack_interval: crate::config::PACK_INTERVAL,
                pack_limit: crate::config::PACK_LIMIT,
                reader_grace: crate::config::READER_GRACE,
            };
            assert_eq!(
                lead_pack(
                    &f.tenants,
                    &settings,
                    lease_for(settings.pack_interval),
                    &|| false
                ),
                Some(PackRunReport::default()),
                "no tenant, nothing packed, and the run was this server's"
            );
        }

        /// One record in tenant `id`'s audit log.
        fn audited(tenants: &Tenants, id: TenantId) {
            tenants
                .store(id)
                .expect("its store")
                .log(&crate::audit::Entry {
                    actor: Actor::Cli,
                    action: crate::audit::Action::Retention,
                    target: None,
                    version: None,
                    status: crate::audit::NO_ANSWER,
                })
                .expect("recorded");
        }

        #[test]
        fn a_server_with_a_data_directory_always_leads_the_audit_checkpoint() {
            let f = fixture();
            let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
            audited(&f.tenants, id);
            let settings = crate::config::AuditSettings::default();
            let report = lead_checkpoint(
                &f.tenants,
                &settings,
                lease_for(settings.checkpoint_interval),
                &|| false,
            )
            .expect("one process: it always holds the lease");
            assert_eq!(
                (report.made, report.failed),
                (2, 0),
                "the tenant's log and the admin log: {report:?}"
            );
            assert!(report.line.is_some(), "a server checkpoint was made");
        }

        #[test]
        fn a_stopping_server_leads_no_audit_checkpoint() {
            let f = fixture();
            let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
            audited(&f.tenants, id);
            let settings = crate::config::AuditSettings::default();
            assert_eq!(
                lead_checkpoint(&f.tenants, &settings, lease_for(MINUTE), &|| true),
                None,
                "no run while the server stops"
            );
        }

        #[test]
        fn the_audit_checkpoint_appends_to_the_configured_anchor_file() {
            let f = fixture();
            let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
            audited(&f.tenants, id);
            let outside = tempfile::tempdir().expect("dir");
            let anchor = outside.path().join("anchor.log");
            let settings = crate::config::AuditSettings {
                anchor: Some(anchor.clone()),
                ..Default::default()
            };
            let report =
                lead_checkpoint(&f.tenants, &settings, lease_for(MINUTE), &|| false).expect("led");
            assert_eq!(
                std::fs::read_to_string(&anchor).expect("the anchor file"),
                format!("{}\n", report.line.expect("a line")),
                "the line, appended"
            );
        }

        /// The closes a run makes, in tenant `id`'s log.
        fn closes(tenants: &Tenants, id: TenantId) -> i64 {
            tenants
                .store(id)
                .expect("its store")
                .conn_for_test()
                .query_row(
                    "SELECT count(*) FROM audit WHERE action = 'count_closed'",
                    [],
                    |r| r.get(0),
                )
                .expect("count")
        }

        /// `audit.close_after` reaches the run: a count ten minutes old
        /// is closed under 5 minutes and left open under an hour.
        #[test]
        fn the_audit_checkpoint_closes_a_count_by_its_close_after() {
            for (close_after, expected) in [(300, 1), (3600, 0)] {
                let f = fixture();
                let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
                audited(&f.tenants, id);
                f.tenants
                    .store(id)
                    .expect("its store")
                    .count(&crate::audit::Entry {
                        actor: Actor::Cli,
                        action: crate::audit::Action::Retention,
                        target: None,
                        version: None,
                        status: 403,
                    })
                    .expect("counted");
                f.clock.set(datetime!(2026-10-23 12:10 UTC));
                let settings = crate::config::AuditSettings {
                    close_after: Duration::from_secs(close_after),
                    ..Default::default()
                };
                lead_checkpoint(&f.tenants, &settings, lease_for(MINUTE), &|| false).expect("led");
                assert_eq!(
                    closes(&f.tenants, id),
                    expected,
                    "close_after = {close_after} s"
                );
            }
        }

        /// `audit.signature_algorithm` reaches the run: every checkpoint of
        /// it, the server's included, is signed with that algorithm, and the
        /// logs verify.
        #[test]
        fn the_audit_checkpoints_are_signed_with_the_configured_algorithm() {
            let f = fixture();
            let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
            audited(&f.tenants, id);
            let scheme = crate::audit::checkpoint::SignatureScheme::MlDsa65;
            let settings = crate::config::AuditSettings {
                signature_algorithm: scheme,
                ..Default::default()
            };
            let report =
                lead_checkpoint(&f.tenants, &settings, lease_for(MINUTE), &|| false).expect("led");
            assert_eq!(report.failed, 0, "{report:?}");
            let store = f.tenants.store(id).expect("its store");
            let (stored, keys) = store.checkpoints(0).expect("the checkpoints");
            let line = crate::audit::server::key_line(&keys[0]);
            assert!(line.contains(r#""alg":"ML-DSA-65""#), "{line}");
            assert!(
                crate::audit::checkpoint::verify_signature(
                    scheme.byte(),
                    &keys[0].public,
                    &stored[0].payload,
                    &stored[0].signature
                ),
                "the tenant's checkpoint"
            );
            let (_, admin) = f.tenants.admin_checkpoints(0).expect("the admin log's");
            assert_eq!(admin[0].public.len(), scheme.public_len(), "its key");
        }

        const MINUTE: Duration = Duration::from_secs(60);

        /// `[signatures]` reaches the policy: a key for an algorithm that is
        /// not allowed refuses the start, and names the file.
        #[test]
        fn a_trusted_key_of_an_algorithm_that_is_not_allowed_refuses_the_start() {
            use crate::signature::Algorithm;
            let dir = tempfile::tempdir().expect("dir");
            let file = dir.path().join("keys.jwks");
            // RFC 8037, appendix A.2.
            let ed25519 = r#"{"keys": [{"kty": "OKP", "crv": "Ed25519",
                "x": "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"}]}"#;
            std::fs::write(&file, ed25519).expect("written");
            let policy = |algorithms| {
                crate::serve::signature_policy(&crate::config::SignatureSettings {
                    trusted_keys: Some(file.clone()),
                    algorithms,
                    require: true,
                    refuse_unsigned: false,
                })
            };
            assert_eq!(
                policy(None).expect("every algorithm").keys.len(),
                1,
                "one key"
            );
            let both = Some(vec![Algorithm::EdDsa, Algorithm::MlDsa65]);
            assert_eq!(
                policy(both).expect("EdDSA is allowed").keys.len(),
                1,
                "one key"
            );
            let refused = policy(Some(vec![Algorithm::MlDsa65])).expect_err("EdDSA is not");
            assert_eq!(
                refused.to_string(),
                format!(
                    "signatures.trusted_keys {} cannot be used: key 1: is for EdDSA, which is \
                     not allowed",
                    file.display()
                ),
                "the file, the key and its algorithm"
            );
        }

        #[test]
        fn a_sweep_stops_at_the_tenant_where_its_lease_was_lost() {
            let f = fixture();
            let first = f
                .tenants
                .create(Actor::Cli, "a-first", Some(Retention::Days(1)))
                .expect("made");
            let second = f
                .tenants
                .create(Actor::Cli, "b-second", Some(Retention::Days(1)))
                .expect("made");
            deleted(&f.tenants, first, "0199e5c6-0d7a-7c11-8000-000000000001");
            deleted(&f.tenants, second, "0199e5c6-0d7a-7c11-8000-000000000002");
            f.clock.set(datetime!(2026-10-25 13:00 UTC));
            let mut asked = 0;
            let report = sweep_while(
                &f.tenants,
                Retention::Days(1),
                &mut || {
                    asked += 1;
                    asked == 1
                },
                &|| false,
            );
            assert_eq!(report.purged, 1, "the first tenant only: {report:?}");
            assert_eq!(asked, 2, "asked before each tenant");
            assert_eq!(
                kept(&f.tenants, first) + kept(&f.tenants, second),
                1,
                "the other waits for the next holder"
            );
        }

        #[test]
        fn a_sweep_that_does_not_hold_its_lease_at_the_start_sweeps_nothing() {
            let f = fixture();
            let own = f
                .tenants
                .create(Actor::Cli, "own", Some(Retention::Days(1)))
                .expect("made");
            deleted(&f.tenants, own, "0199e5c6-0d7a-7c11-8000-000000000001");
            f.clock.set(datetime!(2026-10-25 13:00 UTC));
            let report = sweep_while(&f.tenants, Retention::Days(1), &mut || false, &|| false);
            assert_eq!(report, SweepReport::default(), "nothing");
            assert_eq!(kept(&f.tenants, own), 1, "kept for the holder");
        }

        #[test]
        fn a_pack_run_stops_at_the_tenant_where_its_lease_was_lost() {
            let f = fixture();
            for name in ["a-first", "b-second"] {
                f.tenants.create(Actor::Cli, name, None).expect("made");
            }
            let settings = crate::config::ParquetSettings {
                pack_interval: crate::config::PACK_INTERVAL,
                pack_limit: crate::config::PACK_LIMIT,
                reader_grace: crate::config::READER_GRACE,
            };
            // The lease is asked for before each tenant: a run that lost it
            // at the first is asked no more.
            let mut asked = 0;
            super::super::pack_while(
                &f.tenants,
                &settings,
                &mut || {
                    asked += 1;
                    true
                },
                &|| false,
            );
            assert_eq!(asked, 2, "asked before each tenant");
            let mut asked = 0;
            let none = super::super::pack_while(
                &f.tenants,
                &settings,
                &mut || {
                    asked += 1;
                    false
                },
                &|| false,
            );
            assert_eq!(asked, 1, "the run stopped at the first tenant");
            assert_eq!(none, PackRunReport::default(), "nothing done: {none:?}");
        }

        #[test]
        fn a_lease_never_lasts_less_than_a_minute() {
            assert_eq!(
                lease_for(Duration::from_secs(10)),
                Duration::from_secs(60),
                "a short interval still gives a renewal time to arrive"
            );
            assert_eq!(lease_for(Duration::ZERO), Duration::from_secs(60), "zero");
        }

        #[test]
        fn a_lease_of_the_longest_interval_does_not_overflow() {
            assert_eq!(lease_for(Duration::MAX), Duration::MAX, "saturates");
        }

        #[test]
        fn a_sweep_goes_on_past_a_tenant_it_cannot_sweep() {
            let f = fixture();
            let damaged = f.tenants.create(Actor::Cli, "damaged", None).expect("made");
            let fine = f.tenants.create(Actor::Cli, "fine", None).expect("made");
            deleted(&f.tenants, damaged, "0199e5c6-0d7a-7c11-8000-000000000001");
            deleted(&f.tenants, fine, "0199e5c6-0d7a-7c11-8000-000000000002");
            f.tenants
                .conn_for_test()
                .execute(
                    "UPDATE tenant SET retention = '7w' WHERE id = ?1",
                    [damaged.0],
                )
                .expect("damaged");
            f.clock.set(datetime!(2026-10-25 13:00 UTC));

            let report = sweep(&f.tenants, Retention::Days(1), &|| false);

            assert_eq!(
                report,
                SweepReport {
                    purged: 1,
                    expired: 0,
                    failed: 1
                }
            );
            assert_eq!(kept(&f.tenants, fine), 0);
            assert_eq!(kept(&f.tenants, damaged), 1, "left for a later sweep");
        }

        // The audit checkpoint job's first run waits one interval: a run at
        // start took a blocking thread while the first requests were
        // answered, so how many threads a start made depended on timing,
        // and the perf gate's thread count fell from 10 to 9 between two
        // workloads (CI on the audit-chain pull request; locally 19 to 21
        // threads over three runs of each workload, where main made 18 or
        // 19 and its base always 18).
        #[test]
        fn the_checkpoint_job_runs_first_one_interval_after_start() {
            assert_eq!(
                crate::serve::CHECKPOINT_FIRST_RUN,
                crate::serve::FirstRun::AfterInterval,
                "not at start, with the first requests"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn every_after_runs_first_after_one_interval_then_each_interval_until_shutdown() {
            let runs = Arc::new(AtomicUsize::new(0));
            let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
            let counted = runs.clone();
            let task = tokio::spawn(crate::serve::every_from(
                crate::serve::FirstRun::AfterInterval,
                Duration::from_secs(60),
                async move {
                    let _ = stopped.await;
                },
                move || {
                    counted.fetch_add(1, Ordering::SeqCst);
                    async {}
                },
            ));
            let settle = || async {
                for _ in 0..10 {
                    tokio::task::yield_now().await;
                }
            };

            settle().await;
            assert_eq!(runs.load(Ordering::SeqCst), 0, "none at start");
            tokio::time::advance(Duration::from_secs(59)).await;
            settle().await;
            assert_eq!(runs.load(Ordering::SeqCst), 0, "none before the interval");
            tokio::time::advance(Duration::from_secs(1)).await;
            settle().await;
            assert_eq!(
                runs.load(Ordering::SeqCst),
                1,
                "the first after one interval"
            );
            tokio::time::advance(Duration::from_secs(60)).await;
            settle().await;
            assert_eq!(runs.load(Ordering::SeqCst), 2, "then each interval");

            stop.send(()).expect("still running");
            task.await.expect("ends on shutdown");
            tokio::time::advance(Duration::from_secs(600)).await;
            assert_eq!(runs.load(Ordering::SeqCst), 2, "none after shutdown");
        }

        #[tokio::test(start_paused = true)]
        async fn a_wait_with_the_shutdown_already_done_says_so_even_at_zero() {
            for interval in [Duration::ZERO, Duration::from_secs(60)] {
                let shutdown = std::pin::pin!(std::future::ready(()));
                assert!(
                    crate::serve::shut_down_within(interval, shutdown).await,
                    "a shutdown already done ends a wait of {interval:?} as shut down"
                );
            }
        }

        #[tokio::test(start_paused = true)]
        async fn a_wait_with_no_shutdown_ends_after_its_interval_not_before() {
            let start = tokio::time::Instant::now();
            let shutdown = std::pin::pin!(std::future::pending::<()>());
            assert!(
                !crate::serve::shut_down_within(Duration::from_secs(60), shutdown).await,
                "a wait with no shutdown ends as not shut down"
            );
            assert_eq!(
                start.elapsed(),
                Duration::from_secs(60),
                "it ends after its interval, not before"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn a_wait_ends_when_the_shutdown_comes_within_it() {
            let start = tokio::time::Instant::now();
            let shutdown = std::pin::pin!(tokio::time::sleep(Duration::from_secs(20)));
            assert!(
                crate::serve::shut_down_within(Duration::from_secs(60), shutdown).await,
                "a shutdown within the interval ends the wait as shut down"
            );
            assert_eq!(
                start.elapsed(),
                Duration::from_secs(20),
                "it ends when the shutdown comes"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn every_after_stopped_before_the_interval_never_runs() {
            let runs = Arc::new(AtomicUsize::new(0));
            let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
            let counted = runs.clone();
            let task = tokio::spawn(crate::serve::every_from(
                crate::serve::FirstRun::AfterInterval,
                Duration::from_secs(60),
                async move {
                    let _ = stopped.await;
                },
                move || {
                    counted.fetch_add(1, Ordering::SeqCst);
                    async {}
                },
            ));
            tokio::time::advance(Duration::from_secs(30)).await;
            stop.send(()).expect("still running");
            task.await.expect("ends on shutdown");
            tokio::time::advance(Duration::from_secs(600)).await;
            assert_eq!(
                runs.load(Ordering::SeqCst),
                0,
                "stopped before its first run"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn every_runs_at_start_then_after_each_interval_until_shutdown() {
            let runs = Arc::new(AtomicUsize::new(0));
            let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
            let counted = runs.clone();
            let task = tokio::spawn(every(
                Duration::from_secs(60),
                async move {
                    let _ = stopped.await;
                },
                move || {
                    counted.fetch_add(1, Ordering::SeqCst);
                    async {}
                },
            ));
            let settle = || async {
                for _ in 0..10 {
                    tokio::task::yield_now().await;
                }
            };

            settle().await;
            assert_eq!(runs.load(Ordering::SeqCst), 1, "at start");
            tokio::time::advance(Duration::from_secs(59)).await;
            settle().await;
            assert_eq!(runs.load(Ordering::SeqCst), 1, "not before the interval");
            tokio::time::advance(Duration::from_secs(1)).await;
            settle().await;
            assert_eq!(runs.load(Ordering::SeqCst), 2, "after the interval");

            stop.send(()).expect("still running");
            task.await.expect("ends on shutdown");
            tokio::time::advance(Duration::from_secs(600)).await;
            assert_eq!(runs.load(Ordering::SeqCst), 2, "none after shutdown");
        }

        /// A run that is going when shutdown comes is awaited, so whoever
        /// awaits `every` waits for the run.
        #[tokio::test(start_paused = true)]
        async fn every_returns_only_after_a_run_going_at_shutdown_has_ended() {
            let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
            let (release, released) = tokio::sync::oneshot::channel::<()>();
            let released = Arc::new(tokio::sync::Mutex::new(Some(released)));
            let ended = Arc::new(AtomicUsize::new(0));
            let (held, done) = (released.clone(), ended.clone());
            let task = tokio::spawn(every(
                Duration::from_secs(60),
                async move {
                    let _ = stopped.await;
                },
                move || {
                    let (held, done) = (held.clone(), done.clone());
                    async move {
                        if let Some(released) = held.lock().await.take() {
                            let _ = released.await;
                        }
                        done.fetch_add(1, Ordering::SeqCst);
                    }
                },
            ));
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
            stop.send(()).expect("still running");
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
            assert!(
                !task.is_finished(),
                "every waits for the run going at shutdown"
            );
            release.send(()).expect("the run waits");
            task.await.expect("ends once the run has");
            assert_eq!(
                ended.load(Ordering::SeqCst),
                1,
                "the run ended, and no other began"
            );
        }
    }
}
