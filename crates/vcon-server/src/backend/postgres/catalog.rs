// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A tenant's catalog in PostgreSQL: [`Catalog`] and [`CatalogTx`] as
//! statements on the tables `vcon-server migrate` makes.
//!
//! - One [`Database`] is the process's pool, on a runtime of its own, and
//!   the lock every server shares. A call waits on that runtime
//!   ([`Database::wait`]), so it runs on a thread that is not a runtime's
//!   worker: a blocking task, a command, or a test.
//! - A transaction is one pooled connection. Its first round trip begins
//!   it, sets `vcon.tenant` for the row-level security policies, and, for
//!   a write, locks the tenant's row of `vcon.tenant_lock`, which gives
//!   the tenant's writes one order, as `BEGIN IMMEDIATE` gives a local
//!   catalog's. That round trip is the one of the transaction's first
//!   statement: the begin is sent ahead of it on the same connection, so a
//!   tenant's writes queue at their first statement, and a transaction
//!   that sends no statement sends nothing. The tenant is set here and
//!   nowhere else; every statement names it too, and the policy is the
//!   second check.
//! - A statement is sent with its parameter types (`query_typed`), in one
//!   round trip and with no prepared statement, so the server plans each
//!   with the tenant set and keeps no plan.
//! - What names a vCon is sealed or keyed ([`crate::envelope::column`]):
//!   the uuid is found by its HMAC and read from its sealed copy; a
//!   version's form, gzip flag and size, and an audit record's target, are
//!   sealed. The times, the holds, the counts and the random ids are
//!   clear.
//! - A read runs inside a savepoint, so a read that fails leaves the
//!   transaction usable, which `Store` relies on when it records a failed
//!   read. A write that fails aborts the transaction: every later call
//!   fails, and its commit answers [`CommitError::RolledBack`].

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
#[cfg(test)]
use std::sync::Mutex;
use std::time::{Duration, Instant};

use time::OffsetDateTime;
use tokio_postgres::error::{DbError, Severity};
use tokio_postgres::types::{ToSql, Type};
use tokio_postgres::{Client, Row};
use uuid::Uuid;

use super::connect::{Connector, Purpose, with_causes};
use super::pool::{Lease, Pool, PoolError, must_drop};
use super::schema;
use super::secrets::Secrets;
use crate::audit::{self, Action, AuditError, Entry};
use crate::backend::pack::Place;
use crate::backend::{
    Before, Catalog, CatalogTx, Checkpointed, CommitError, ExaminedRow, ExportedRow, HiddenRow,
    KeptRow, ListedRow, LiveClock, Looked, NewPackFile, NewVersion, PackFileRow, Packed, PageQuery,
    Part, UnpackedRow, UsageChange, VconRow, VersionRow, WrappedRow,
};
use crate::config::{PostgresSettings, StorageError};
use crate::consent::Consent;
use crate::envelope::{self as column, ColumnContext, ColumnKeys, Key, REGISTRY};
use crate::ids::{FileId, KeyId, TenantId, VersionId};
use crate::limits::Usage;
use crate::store::StoreError;

mod moved;
mod tree;

use tree::reseal_signing_keys;

/// An audit record's target as its two columns hold it, the HMAC and the
/// sealed copy; both absent for a record with no target.
type SealedTarget = (Option<Vec<u8>>, Option<Vec<u8>>);

/// A statement's parameter with its PostgreSQL type.
pub(super) type Param<'a> = (&'a (dyn ToSql + Sync), Type);

/// The process's connections to the catalog database: the pool, the
/// runtime its connections run on, and the lock a server holds.
pub(crate) struct Database {
    // Dropped first: the lease and the pool close their connections while
    // the runtime that drives them is still there.
    lock: std::sync::Mutex<Lock>,
    pool: Pool,
    runtime: OwnRuntime,
    /// The server the lock's connection reached, as a log line names it.
    server: String,
    /// Why that server's release is not supported, if it is not.
    unsupported: Option<String>,
    /// The name this connection to the database holds its leases under
    /// (lease.rs): new at each connect, so a server that starts again
    /// never holds its earlier run's lease.
    holder: String,
    /// The work this process does with the database: a server, a command
    /// beside servers, or a command alone.
    holds: schema::Holds,
    /// How many times the lock was lost.
    losses: std::sync::atomic::AtomicU64,
    /// In tests, how many times a call waited on the database: the round
    /// trips, since each wait sends one batch and reads its answer.
    #[cfg(test)]
    trips: std::sync::atomic::AtomicUsize,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database")
            .field("pool", &self.pool)
            .finish_non_exhaustive()
    }
}

/// What became of the locks a process took on the database.
enum Lock {
    /// The connection that holds them. PostgreSQL gives them up when its
    /// session ends: a restart or a failover ends it, or an operator.
    Held(Arc<Lease>),
    /// Its session ended, and the locks with it.
    Lost {
        /// When they were last asked for again.
        tried: Instant,
        /// Why they were not given then.
        why: String,
    },
    /// The process ends, and gave them up itself.
    GivenUp,
}

/// How long a server that lost its lock refuses work before it asks for the
/// lock again.
const LOCK_RETRY: Duration = Duration::from_secs(1);

/// How long the connection that holds the lock, or a new one, may take to
/// answer.
const LOCK_ANSWER: Duration = Duration::from_secs(5);

/// The database's runtime, ended without waiting when it is dropped. A
/// `tokio::runtime::Runtime` dropped where a runtime is entered panics,
/// and the last holder of a database may end in serve's async body: on a
/// start refused after the catalogs were opened, and when a server stops.
struct OwnRuntime(Option<tokio::runtime::Runtime>);

impl std::ops::Deref for OwnRuntime {
    type Target = tokio::runtime::Runtime;

    fn deref(&self) -> &tokio::runtime::Runtime {
        self.0
            .as_ref()
            .expect("the runtime is there until the drop")
    }
}

impl Drop for OwnRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// The fewest connections a server's pool may have: the one that holds
/// the servers' lock, and one for a transaction.
pub(crate) const SMALLEST_POOL: u32 = 2;

impl Database {
    /// In tests, `connect_as` for a server.
    #[cfg(all(test, feature = "backend-tests"))]
    pub(crate) fn connect(settings: &PostgresSettings) -> Result<Arc<Database>, StorageError> {
        Database::connect_as(settings, schema::Holds::Serve)
    }

    /// Reads the secret files, connects with the application role, and
    /// takes the locks of the work `holds`, on a connection kept for that
    /// alone: a server, a command beside one, or a command alone, each
    /// with the locks of its kind.
    ///
    /// # Errors
    ///
    /// A `StorageError` naming the step that refused: a secret file, the
    /// pool's size, the server reached, or the lock, whose refusal says
    /// what may hold the database against this work.
    pub(crate) fn connect_as(
        settings: &PostgresSettings,
        holds: schema::Holds,
    ) -> Result<Arc<Database>, StorageError> {
        if settings.pool < SMALLEST_POOL {
            return Err(StorageError(pool_refusal(settings.pool)));
        }
        let secrets = Secrets::read(settings)?;
        let connector = Connector::new(settings, secrets, Purpose::Serve)?;
        let runtime = OwnRuntime(Some(
            crate::runtime::build(crate::runtime::POSTGRES_CLIENT, "vcon-postgres")
                .map_err(|e| StorageError(format!("the runtime cannot start: {e}")))?,
        ));
        let pool = Pool::new(connector, settings.pool, settings.connect_timeout);
        let lock = runtime
            .block_on(pool.get())
            .map_err(|e| StorageError(format!("catalog.postgres: {e}")))?;
        runtime
            .block_on(schema::take_locks_for(lock.client(), holds))
            .map_err(|why| StorageError(format!("catalog.postgres: {why}")))?;
        let server = lock.server().to_string();
        let unsupported = lock.server().unsupported();
        Ok(Arc::new(Database {
            lock: std::sync::Mutex::new(Lock::Held(Arc::new(lock))),
            pool,
            runtime,
            server,
            unsupported,
            holder: super::lease::new_holder(),
            holds,
            losses: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            trips: std::sync::atomic::AtomicUsize::new(0),
        }))
    }

    /// The server reached and the role logged in as, such as `PostgreSQL
    /// 18.6 at db1.example.com:5432 as vcon_app over TLS`.
    pub(crate) fn server(&self) -> &str {
        &self.server
    }

    /// Why the server's PostgreSQL release is not supported, such as
    /// `PostgreSQL 16 is not supported; 18 is`; None when it is.
    pub(crate) fn unsupported(&self) -> Option<&str> {
        self.unsupported.as_deref()
    }

    /// The name this process's leases are held under
    /// ([`super::lease::new_holder`]).
    pub(crate) fn holder(&self) -> &str {
        &self.holder
    }

    /// The work this process took the database's locks for.
    pub(crate) fn holds(&self) -> schema::Holds {
        self.holds
    }

    /// Waits for `call` on the pool's runtime. The calling thread must not
    /// be a runtime's worker.
    fn wait<T>(&self, call: impl Future<Output = T>) -> T {
        #[cfg(test)]
        self.trips.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.runtime.handle().block_on(call)
    }

    /// Gives up the servers' lock, as a server that stops does, while the
    /// connection still answers: the next server finds it free at once. A
    /// lock left to the end of the session, as a process that dies leaves
    /// it, is held until PostgreSQL notices the closed connection. A
    /// second call does nothing. The connection that held the lock goes
    /// back to the pool.
    pub(crate) fn give_up_lock(&self) {
        let held = std::mem::replace(&mut *self.locked(), Lock::GivenUp);
        if let Lock::Held(mut lock) = held {
            let unlocked = self.runtime.block_on(
                lock.client()
                    .batch_execute("SELECT pg_advisory_unlock_all()"),
            );
            if unlocked.is_err()
                && let Some(lock) = Arc::get_mut(&mut lock)
            {
                // No answer: the lock goes when the server closes the
                // session, and the connection is not used again.
                lock.discard();
            }
        }
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, Lock> {
        self.lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether this process may work on the database: it holds its locks
    /// there, or gave them up itself. While it does, this sends nothing.
    ///
    /// A server whose lock was lost asks for it again here, at most once
    /// each [`LOCK_RETRY`], and works on when it gets it. It does not while
    /// a command that runs alone has the database, such as a rotation or a
    /// migration, nor on a schema that a migration has changed. A command
    /// that lost its locks has no right to go on: another may have changed
    /// what it read.
    pub(crate) fn keep_lock(&self) -> bool {
        self.lock_kept().is_some()
    }

    /// [`Database::keep_lock`], with [`Pool::emptied`] as it is while the
    /// lock is held: the pool is emptied with `lock` taken only, so a
    /// connection got since then belongs to this lock and to no earlier one.
    fn lock_kept(&self) -> Option<u64> {
        let mut lock = self.locked();
        let known = match &*lock {
            Lock::GivenUp => Some(true),
            Lock::Held(lease) => (!lease.client().is_closed()).then_some(true),
            Lock::Lost { tried, .. } => (tried.elapsed() < LOCK_RETRY).then_some(false),
        };
        known
            .unwrap_or_else(|| self.take_lock_again(&mut lock))
            .then(|| self.pool.emptied())
    }

    /// Asks the connection that holds the lock for an answer, and treats it
    /// as closed when none comes: a peer that is gone without a word would
    /// otherwise be noticed only when TCP gives up, hours later.
    pub(crate) fn probe_lock(&self) {
        let held = match &*self.locked() {
            Lock::Held(lease) => Some(lease.clone()),
            Lock::Lost { .. } | Lock::GivenUp => None,
        };
        let Some(held) = held else {
            self.keep_lock();
            return;
        };
        let answered = self.runtime.block_on(async {
            tokio::time::timeout(LOCK_ANSWER, held.client().batch_execute("SELECT 1")).await
        });
        if matches!(answered, Ok(Ok(()))) {
            return;
        }
        let mut lock = self.locked();
        // Another thread may have found it closed meanwhile.
        if matches!(&*lock, Lock::Held(now) if Arc::ptr_eq(now, &held)) {
            drop(held);
            self.take_lock_again(&mut lock);
        }
    }

    /// How many times this process lost its locks.
    pub(crate) fn lock_losses(&self) -> u64 {
        self.losses.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Asks for the locks of a server again, on a new connection, and says
    /// in the log what changed.
    fn take_lock_again(&self, lock: &mut Lock) -> bool {
        // Before the old connection gives its place back: one that waits for
        // the place is then refused and hands it on, and the new connection
        // has it. Each new one is checked against the schema as it is now.
        self.pool.empty();
        let before = std::mem::replace(
            lock,
            Lock::Lost {
                tried: Instant::now(),
                why: String::new(),
            },
        );
        let told = match before {
            Lock::Lost { why, .. } => why,
            Lock::GivenUp => String::new(),
            Lock::Held(ended) => {
                // Its place in the pool is free for the new connection.
                drop(ended);
                self.losses
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tracing::warn!(
                    catalog = %self.server,
                    "the connection that held this process's lock on the catalog database ended, \
                     and the lock with it"
                );
                String::new()
            }
        };
        let taken = match self.holds {
            schema::Holds::Serve => self.lock_anew(),
            schema::Holds::Beside | schema::Holds::Alone => {
                Err("a command does not go on without its lock: run it again".to_owned())
            }
        };
        match taken {
            Ok(lease) => {
                *lock = Lock::Held(Arc::new(lease));
                tracing::info!(
                    catalog = %self.server,
                    "this server holds its lock on the catalog database again; if a key was \
                     rotated meanwhile, restart this server"
                );
                true
            }
            Err(why) => {
                if why != told {
                    tracing::warn!(
                        catalog = %self.server,
                        "without its lock this process does nothing on the catalog database: {why}"
                    );
                }
                *lock = Lock::Lost {
                    tried: Instant::now(),
                    why,
                };
                false
            }
        }
    }

    /// A new connection with this process's locks, from the emptied pool.
    fn lock_anew(&self) -> Result<Lease, String> {
        self.runtime.block_on(async {
            let mut lease = self.pool.get().await.map_err(|e| e.to_string())?;
            // The database answers here, so what waits on an older connection
            // waits for nothing, or works where a command may be at work. If
            // it does not answer, it may only be slow: they go on waiting.
            self.pool.close_older();
            let taken = tokio::time::timeout(
                LOCK_ANSWER,
                schema::take_locks_for(lease.client(), self.holds),
            )
            .await
            .unwrap_or_else(|_| Err("the database does not answer".to_owned()));
            if let Err(why) = taken {
                lease.discard();
                return Err(why);
            }
            Ok(lease)
        })
    }

    /// A connection from the pool, for a process that holds its locks
    /// ([`Database::keep_lock`]). Taking one that waits unused sends
    /// nothing, so it is not a round trip.
    pub(super) fn lease(&self) -> Result<Lease, StoreError> {
        let lost = || {
            if crate::holds::may_refuse() {
                StoreError::Busy
            } else {
                StoreError::Io
            }
        };
        let emptied = self.lock_kept().ok_or_else(lost)?;
        let lease = self.runtime.handle().block_on(self.pool.get_since(emptied));
        lease.map_err(|e| match e {
            PoolError::Emptied => lost(),
            PoolError::Busy { .. } | PoolError::Connect(_) => StoreError::Io,
        })
    }

    /// In tests, the round trips so far.
    #[cfg(all(test, feature = "backend-tests"))]
    pub(crate) fn round_trips(&self) -> usize {
        self.trips.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// In tests, how many of the pool's connections wait unused.
    #[cfg(all(test, feature = "backend-tests"))]
    pub(crate) fn idle(&self) -> usize {
        self.pool.idle()
    }
}

/// Why a pool of `size` connections cannot serve.
pub(crate) fn pool_refusal(size: u32) -> String {
    format!(
        "catalog.postgres.pool is {size}: a server needs at least {SMALLEST_POOL} connections, \
         one for the lock every server holds and one for a transaction"
    )
}

/// Why a tenant's catalog could not be made or opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CatalogError {
    /// The catalog's columns are sealed under another key.
    WrongKey,
    /// The database has no catalog for the tenant.
    NoTenant,
    /// The database already has a catalog for the tenant.
    Exists,
    /// The database could not be reached or read.
    Io,
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CatalogError::WrongKey => "the tenant's catalog is under another key",
            CatalogError::NoTenant => "the database has no catalog for the tenant",
            CatalogError::Exists => "the database already has a catalog for the tenant",
            CatalogError::Io => "the database could not be read",
        })
    }
}

impl std::error::Error for CatalogError {}

/// How a transaction begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Begin {
    /// A write: read committed, with the tenant's lock row held.
    Write,
    /// A read of one consistent state: repeatable read, read only.
    Read,
    /// The write that makes the tenant's lock row, which it cannot hold
    /// yet.
    Create,
}

/// The one batch that begins a transaction of `tenant` as `how`: the
/// transaction, the tenant the policies read, and for a write the lock on
/// the tenant's row. A tenant with no such row was removed, and the batch
/// then ends in an error: it is sent in one round trip with the
/// transaction's first statement ([`PgTx::trip`]), and after an error the
/// server refuses that statement and every one after it until the
/// rollback. The tenant's id is 32 hex digits, so it is written into the
/// text as it is.
///
/// `key` is the id of the catalog key the transaction seals and finds rows
/// with. A read and a write end in the same error when the catalog names
/// another key: the tenant's key was rotated since this process opened the
/// catalog. Without the check such a process would write rows that no
/// later open can read, and would find no row that is there. A write looks
/// after it has the lock row, which the rotation holds to its commit, and
/// each statement of a read-committed block reads what is committed when
/// it starts, so a write that waited for the rotation sees the new id.
pub(crate) fn begin_text(how: Begin, tenant: TenantId, key: Option<KeyId>) -> String {
    let set = format!("SET LOCAL vcon.tenant = '{tenant}'");
    let same_key = key.map_or_else(String::new, |key| {
        format!(
            " PERFORM 1 FROM vcon.tenant_catalog \
             WHERE tenant = '\\x{tenant}' AND catalog_key_id = '\\x{key}'; \
             IF NOT FOUND THEN RAISE EXCEPTION \
             'the catalog of tenant {tenant} is not under this process''s key'; END IF;"
        )
    });
    match how {
        Begin::Write => format!(
            "BEGIN ISOLATION LEVEL READ COMMITTED; {set}; \
             DO $$BEGIN \
             PERFORM 1 FROM vcon.tenant_lock WHERE tenant = '\\x{tenant}' AND NOT removing FOR UPDATE; \
             IF NOT FOUND THEN RAISE EXCEPTION 'tenant {tenant} has no lock row'; END IF;\
             {same_key} \
             END$$"
        ),
        Begin::Read if key.is_some() => format!(
            "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; {set}; \
             DO $$BEGIN{same_key} END$$"
        ),
        Begin::Read => format!("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; {set}"),
        Begin::Create => format!("BEGIN ISOLATION LEVEL READ COMMITTED; {set}"),
    }
}

/// The advisory lock a write of the registry holds to its end, a constant
/// all instances share: the registry has one writer at a time, as the
/// local registry's one connection gives it.
pub(crate) const REGISTRY_LOCK: i64 = 0x7663_6f6e_5247_0001;

/// The one batch that begins a transaction of the registry as `how`: the
/// transaction, the marker the registry's policies read in place of a
/// tenant, and for a write the registry's lock, which the transaction's
/// end gives up.
///
/// With `key`, the id of the catalog key the registry was opened under, a
/// write ends in an error when the database names another one, as
/// [`begin_text`] says for a tenant: the master key was rotated since. The
/// two writes that compare the id themselves, the first open's and the
/// rotation's, begin as [`Begin::Create`], which does not.
pub(crate) fn registry_begin_text(how: Begin, key: Option<KeyId>) -> String {
    let set = "SET LOCAL vcon.tenant = 'registry'";
    match (how, key) {
        (Begin::Write, Some(key)) => format!(
            "BEGIN ISOLATION LEVEL READ COMMITTED; {set}; \
             SELECT pg_advisory_xact_lock({REGISTRY_LOCK}); \
             DO $$BEGIN \
             PERFORM 1 FROM vcon.registry_key WHERE catalog_key_id = '\\x{key}'; \
             IF NOT FOUND THEN RAISE EXCEPTION \
             'the registry is not under this process''s key'; END IF; \
             END$$"
        ),
        (Begin::Write | Begin::Create, _) => format!(
            "BEGIN ISOLATION LEVEL READ COMMITTED; {set}; \
             SELECT pg_advisory_xact_lock({REGISTRY_LOCK})"
        ),
        (Begin::Read, _) => {
            format!("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; {set}")
        }
    }
}

/// The audit table of a transaction: a tenant's log, or the registry's.
struct AuditTable {
    /// The table, with its schema.
    sql: &'static str,
    /// The table's name in a sealed target's context.
    sealed_as: &'static str,
    /// Whether rows carry a tenant; the registry's log has no such column.
    by_tenant: bool,
}

/// A commit fault a test set: the commits to go before it, and how it
/// fails.
#[cfg(test)]
pub(super) type Fault = Mutex<Option<(usize, CommitError)>>;

/// What a COMMIT that failed means, from the severity of the server's
/// answer, or `None` for no answer. Only an answer of ERROR says the
/// transaction was rolled back: the server refused the COMMIT and goes on
/// with the session. FATAL and PANIC end the session, and such a message
/// may have been sent before the COMMIT arrived, so it is no answer to it;
/// with no answer the transaction may or may not have been kept. Unknown
/// is the answer that loses nothing: `Store` keeps the object, and
/// recovery decides by the row.
pub(crate) fn commit_failure(severity: Option<Severity>) -> CommitError {
    match severity {
        Some(Severity::Error) => CommitError::RolledBack,
        _ => CommitError::Unknown,
    }
}

/// A version's gzip flag as the byte that is sealed.
pub(crate) fn gzip_byte(gzip: bool) -> [u8; 1] {
    [u8::from(gzip)]
}

/// The gzip flag a sealed byte holds; any other bytes are damage.
pub(crate) fn gzip_of(bytes: &[u8]) -> Result<bool, StoreError> {
    match bytes {
        [0] => Ok(false),
        [1] => Ok(true),
        _ => Err(StoreError::Damaged),
    }
}

/// A version's size as the eight bytes that are sealed.
pub(crate) fn size_bytes(size: i64) -> [u8; 8] {
    size.to_be_bytes()
}

/// The size eight sealed bytes hold; any other length is damage.
pub(crate) fn size_of(bytes: &[u8]) -> Result<i64, StoreError> {
    bytes
        .try_into()
        .map(i64::from_be_bytes)
        .map_err(|_| StoreError::Damaged)
}

/// The sixteen bytes of an id column; any other length is damage.
pub(crate) fn id_of(bytes: &[u8]) -> Result<[u8; 16], StoreError> {
    bytes.try_into().map_err(|_| StoreError::Damaged)
}

/// A pack place from the five columns a row holds for it: all absent for
/// an object of its own, all present for a row of a pack file, and
/// anything else is damage.
pub(crate) fn packed(
    file: Option<Vec<u8>>,
    group: Option<i64>,
    row: Option<i64>,
    date: Option<String>,
    bytes: Option<i64>,
) -> Result<Option<Packed>, StoreError> {
    match (file, group, row, date, bytes) {
        (None, None, None, _, _) => Ok(None),
        (Some(file), Some(group), Some(row), Some(date), Some(bytes)) => {
            let damaged = |_| StoreError::Damaged;
            Ok(Some(Packed {
                file: FileId(id_of(&file)?),
                date,
                bytes: u64::try_from(bytes).map_err(damaged)?,
                place: Place {
                    group: u32::try_from(group).map_err(damaged)?,
                    row: u32::try_from(row).map_err(damaged)?,
                },
            }))
        }
        _ => Err(StoreError::Damaged),
    }
}

fn io<E>(_: E) -> StoreError {
    StoreError::Io
}

fn audit_failed(e: &tokio_postgres::Error) -> AuditError {
    AuditError::Database(with_causes(e))
}

/// The place columns of a version `v` and the join that reads them.
const PLACE: &str = "v.place_file, v.place_group, v.place_row, f.date, f.bytes";
const PLACE_JOIN: &str =
    "LEFT JOIN vcon.parquet_file f ON f.tenant = v.tenant AND f.file_id = v.place_file";

/// The join from a version `v` to its vCon `c`.
const VCON_JOIN: &str = "JOIN vcon.vcon c ON c.tenant = v.tenant AND c.uuid_mac = v.uuid_mac";

/// The tables a purge deletes from, which [`Catalog::after_purge`]
/// vacuums.
pub(crate) const PURGED_TABLES: &str = "vcon.version, vcon.vcon, vcon.tombstone";

/// A key of a tenant's audit log, opened: the targets of the log's
/// records and their MACs are made with its keys, not with the catalog
/// key's, so that a move of the catalog to a new key changes no record
/// (schema version 11).
pub(super) struct AuditKey {
    /// The id the records it sealed name: the key's own.
    id: Vec<u8>,
    keys: ColumnKeys,
}

/// The table that holds the audit keys of `tenant`'s log: a tenant's, or
/// with [`REGISTRY`] the registry's (schema version 12).
fn audit_key_table(tenant: TenantId) -> &'static str {
    if tenant == REGISTRY {
        "admin_audit_key"
    } else {
        "audit_key"
    }
}

/// Where the audit key `id` of `tenant`, or of the registry, is sealed.
fn audit_key_context(tenant: TenantId, id: &[u8]) -> ColumnContext<'_> {
    ColumnContext {
        tenant,
        table: audit_key_table(tenant),
        column: "wrapped",
        row: id,
    }
}

/// A new audit key for the log of `tenant`, or of the registry: the key
/// opened, and its copy sealed with `keys` for the log's table of keys.
///
/// # Errors
///
/// [`StoreError::Io`] when the key cannot be made or sealed.
pub(super) fn new_audit_key(
    tenant: TenantId,
    keys: &ColumnKeys,
) -> Result<(AuditKey, Vec<u8>), StoreError> {
    let key = Key::generate().map_err(io)?;
    let id = key.id().0.to_vec();
    let wrapped = column::wrap_key(keys, &audit_key_context(tenant, &id), &key).map_err(io)?;
    let opened = AuditKey {
        keys: ColumnKeys::derive(&key).map_err(io)?,
        id,
    };
    Ok((opened, wrapped))
}

/// The id of an opened audit key.
pub(super) fn audit_key_id(key: &AuditKey) -> &[u8] {
    &key.id
}

/// The audit keys in `rows` (`key_id`, `wrapped`, oldest first) of the
/// log of `tenant`, or of the registry, each opened with `keys`. An older
/// key that does not open is left out, and the records that name it
/// cannot be read.
///
/// # Errors
///
/// [`StoreError::Damaged`] when the newest does not open: it seals the
/// new records. [`StoreError::Io`] when a row cannot be read.
pub(super) fn open_audit_keys(
    tenant: TenantId,
    keys: &ColumnKeys,
    rows: &[Row],
) -> Result<Vec<AuditKey>, StoreError> {
    let mut opened = Vec::with_capacity(rows.len());
    for (at, row) in rows.iter().enumerate() {
        let id: Vec<u8> = row.try_get(0).map_err(io)?;
        let wrapped: Vec<u8> = row.try_get(1).map_err(io)?;
        match column::unwrap_key(keys, &audit_key_context(tenant, &id), &wrapped) {
            Ok(key) => opened.push(AuditKey {
                keys: ColumnKeys::derive(&key).map_err(io)?,
                id,
            }),
            Err(_) if at + 1 < rows.len() => {}
            Err(_) => return Err(StoreError::Damaged),
        }
    }
    Ok(opened)
}

/// A tenant's catalog in the database.
pub(crate) struct PgCatalog {
    database: Arc<Database>,
    tenant: TenantId,
    keys: ColumnKeys,
    /// The keys of the tenant's audit log that opened, oldest first: the
    /// last seals the new records.
    audit: Vec<AuditKey>,
    /// The place the tenant's next audit record takes, as this process
    /// last appended.
    next: NextPlace,
    #[cfg(test)]
    fault: Mutex<Option<(usize, CommitError)>>,
}

/// The place a log's next record takes, as this process's last append to
/// it left it: a hint, never trusted. The append's INSERT writes only when
/// the place is one past the log's last, so a hint gone wrong (a rolled
/// back transaction, a commit whose outcome is not known, another server's
/// append) costs one read of the log's end and changes no record.
#[derive(Debug)]
pub(super) struct NextPlace(std::sync::atomic::AtomicI64);

/// Where an append writes: the place, and for a record that starts the
/// log's tree, the largest seq and the number of the records before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AuditPlace {
    n: u64,
    starts: Option<(i64, i64)>,
}

/// A place or count of a log that is no place: only a changed row holds
/// one.
fn out_of_range() -> AuditError {
    AuditError::Database("a place in the audit log is out of range".to_owned())
}

impl NextPlace {
    /// Not known: the first append reads the log's end.
    pub(super) fn unknown() -> NextPlace {
        NextPlace(std::sync::atomic::AtomicI64::new(-1))
    }

    /// The place after `last`, the log's last place as a read at open
    /// found it, `any` whether the log held a record then: place 0 for a
    /// log with no record, whose first record starts the tree; not known
    /// for a log of records from before the tree only, whose first append
    /// reads them to start it.
    pub(super) fn after(last: Option<i64>, any: bool) -> NextPlace {
        let next = NextPlace::unknown();
        next.set(match last {
            Some(last) => u64::try_from(last)
                .ok()
                .and_then(|last| last.checked_add(1)),
            None if !any => Some(0),
            None => None,
        });
        next
    }

    fn get(&self) -> Option<u64> {
        u64::try_from(self.0.load(std::sync::atomic::Ordering::Relaxed)).ok()
    }

    fn set(&self, n: Option<u64>) {
        let value = n.and_then(|n| i64::try_from(n).ok()).unwrap_or(-1);
        self.0.store(value, std::sync::atomic::Ordering::Relaxed);
    }
}

impl PgCatalog {
    fn with(
        database: Arc<Database>,
        tenant: TenantId,
        catalog_key: &Key,
    ) -> Result<PgCatalog, CatalogError> {
        if tenant == REGISTRY {
            // The id of all zeros is the registry's in a sealed column's
            // context and in a transaction's scope: no tenant has it.
            return Err(CatalogError::NoTenant);
        }
        Ok(PgCatalog {
            database,
            tenant,
            keys: ColumnKeys::derive(catalog_key).map_err(|_| CatalogError::Io)?,
            audit: Vec::new(),
            next: NextPlace::unknown(),
            #[cfg(test)]
            fault: Mutex::new(None),
        })
    }

    /// Makes the catalog of a new tenant, sealed under `catalog_key`: the
    /// row its writes lock, the id of the key, and the key of its audit
    /// log, random and sealed under the catalog's keys.
    ///
    /// # Errors
    ///
    /// [`CatalogError::Exists`] when the tenant has one, [`CatalogError::Io`]
    /// when the database cannot be written.
    pub(crate) fn create(
        database: Arc<Database>,
        tenant: TenantId,
        catalog_key: &Key,
    ) -> Result<PgCatalog, CatalogError> {
        let mut catalog = PgCatalog::with(database, tenant, catalog_key)?;
        let (audit, wrapped) =
            new_audit_key(tenant, &catalog.keys).map_err(|_| CatalogError::Io)?;
        let tx = catalog.begin(Begin::Create).map_err(|_| CatalogError::Io)?;
        let made = tx
            .execute(
                "INSERT INTO vcon.tenant_lock (tenant) VALUES ($1) ON CONFLICT DO NOTHING",
                &[(&tenant.0.as_slice(), Type::BYTEA)],
            )
            .map_err(|_| CatalogError::Io)?;
        if made == 0 {
            return Err(CatalogError::Exists);
        }
        tx.execute(
            "INSERT INTO vcon.tenant_catalog (tenant, catalog_key_id) VALUES ($1, $2)",
            &[
                (&tenant.0.as_slice(), Type::BYTEA),
                (&catalog_key.id().0.as_slice(), Type::BYTEA),
            ],
        )
        .map_err(|_| CatalogError::Io)?;
        tx.execute(
            // After any key the tenant's id had before: a removal keeps
            // the keys of the log with its records.
            "INSERT INTO vcon.audit_key (tenant, key_id, ordinal, wrapped)
             SELECT $1, $2, coalesce(max(ordinal), 0) + 1, $3
             FROM vcon.audit_key WHERE tenant = $1",
            &[
                (&tenant.0.as_slice(), Type::BYTEA),
                (&audit.id, Type::BYTEA),
                (&wrapped, Type::BYTEA),
            ],
        )
        .map_err(|_| CatalogError::Io)?;
        Box::new(tx).commit().map_err(|_| CatalogError::Io)?;
        catalog.audit.push(audit);
        // A new tenant's log holds no record: its first one takes place 0
        // and starts the tree, with no read of the log's end. A tenant made
        // again after its removal keeps its old records; the append's guard
        // finds them, and the log's end is read then.
        catalog.next.set(Some(0));
        Ok(catalog)
    }

    /// The keys of the tenant's audit log, oldest first, each opened with
    /// the catalog's keys. An older key that does not open is left out,
    /// and the records that name it cannot be read; the newest must open,
    /// since it seals the new records. With them, in the same statement,
    /// the log's last place, which the first append then needs no read for.
    fn audit_keys(&self) -> Result<(Vec<AuditKey>, NextPlace), CatalogError> {
        let tx = self.begin(Begin::Read).map_err(|_| CatalogError::Io)?;
        let rows = tx
            .query(
                "SELECT key_id, wrapped, (SELECT max(n) FROM vcon.audit \
                 WHERE tenant = $1 AND n IS NOT NULL), \
                 EXISTS (SELECT 1 FROM vcon.audit WHERE tenant = $1) \
                 FROM vcon.audit_key WHERE tenant = $1 ORDER BY ordinal",
                &[(&self.tenant.0.as_slice(), Type::BYTEA)],
            )
            .map_err(|_| CatalogError::Io)?;
        let keys = open_audit_keys(self.tenant, &self.keys, &rows).map_err(|_| CatalogError::Io)?;
        if keys.is_empty() {
            // A log with no key takes no record.
            return Err(CatalogError::Io);
        }
        let last: Option<i64> = rows[0].try_get(2).map_err(|_| CatalogError::Io)?;
        let any: bool = rows[0].try_get(3).map_err(|_| CatalogError::Io)?;
        Ok((keys, NextPlace::after(last, any)))
    }

    /// Whether the database has a catalog for `tenant`.
    ///
    /// # Errors
    ///
    /// [`CatalogError::Io`] when the database cannot be read.
    #[cfg(all(test, feature = "backend-tests"))]
    pub(crate) fn exists(database: &Arc<Database>, tenant: TenantId) -> Result<bool, CatalogError> {
        Ok(PgCatalog::key_id(database, tenant)?.is_some())
    }

    /// The id of the key `tenant`'s catalog is sealed under, if it has a
    /// catalog.
    fn key_id(database: &Arc<Database>, tenant: TenantId) -> Result<Option<Vec<u8>>, CatalogError> {
        if tenant == REGISTRY {
            // The registry's id is no tenant's, and a transaction of it
            // reads no tenant's rows.
            return Ok(None);
        }
        let lease = database.lease().map_err(|_| CatalogError::Io)?;
        let tx = PgTx::begin(database, lease, tenant, None, Begin::Read);
        let rows = tx
            .query(
                "SELECT catalog_key_id FROM vcon.tenant_catalog WHERE tenant = $1",
                &[(&tenant.0.as_slice(), Type::BYTEA)],
            )
            .map_err(|_| CatalogError::Io)?;
        rows.first()
            .map(|row| row.try_get::<_, Vec<u8>>(0).map_err(|_| CatalogError::Io))
            .transpose()
    }

    /// Opens the catalog of `tenant` under `catalog_key`.
    ///
    /// # Errors
    ///
    /// [`CatalogError::NoTenant`] when the database has none,
    /// [`CatalogError::WrongKey`] when it is sealed under another key, and
    /// [`CatalogError::Io`] when the database cannot be read, or the key
    /// of the tenant's audit log is missing or does not open.
    pub(crate) fn open(
        database: Arc<Database>,
        tenant: TenantId,
        catalog_key: &Key,
    ) -> Result<PgCatalog, CatalogError> {
        let held = PgCatalog::key_id(&database, tenant)?.ok_or(CatalogError::NoTenant)?;
        if held != catalog_key.id().0 {
            return Err(CatalogError::WrongKey);
        }
        let mut catalog = PgCatalog::with(database, tenant, catalog_key)?;
        (catalog.audit, catalog.next) = catalog.audit_keys()?;
        Ok(catalog)
    }

    /// Every tenant that has a lock row, by id.
    ///
    /// # Errors
    ///
    /// [`CatalogError::Io`] when the database cannot be read.
    pub(crate) fn present(database: &Arc<Database>) -> Result<Vec<TenantId>, CatalogError> {
        let lease = database.lease().map_err(|_| CatalogError::Io)?;
        // A registry transaction reads every tenant's lock row (schema
        // version 10); a tenant's reads its own.
        let tx = PgTx::begin(database, lease, REGISTRY, None, Begin::Read);
        tx.query("SELECT tenant FROM vcon.tenant_lock ORDER BY tenant", &[])
            .map_err(|_| CatalogError::Io)?
            .iter()
            .map(|row| {
                let bytes: Vec<u8> = row.try_get(0).map_err(|_| CatalogError::Io)?;
                id_of(&bytes).map(TenantId).map_err(|_| CatalogError::Io)
            })
            .collect()
    }

    /// A transaction that removes rows of `tenant`: it holds the tenant's
    /// lock row to its end, as a write does, when there is one. A removal
    /// that is made again finds none and still deletes what is left.
    fn begin_removal(database: &Arc<Database>, tenant: TenantId) -> Result<PgTx<'_>, CatalogError> {
        let lease = database.lease().map_err(|_| CatalogError::Io)?;
        let tx = PgTx::begin(database, lease, tenant, None, Begin::Create);
        tx.query(
            "SELECT 1 FROM vcon.tenant_lock WHERE tenant = $1 FOR UPDATE",
            &[(&tenant.0.as_slice(), Type::BYTEA)],
        )
        .map_err(|_| CatalogError::Io)?;
        Ok(tx)
    }

    /// Removes `tenant`. First, in one transaction, its lock row is
    /// marked `removing`: that waits for every transaction holding the
    /// row, and from its commit on every write or read step that takes
    /// the row ([`begin_text`]) is refused as a removed tenant's, so no
    /// read can find the vCon's row with its object gone and answer it
    /// damaged. Then its objects go, with `objects`, then every row but
    /// its audit records, at most `batch` rows of a table in one
    /// transaction ([`PgCatalog::remove_in`]). A tenant with no lock row
    /// (a removal cut off) is removed the same way.
    ///
    /// # Errors
    ///
    /// [`CatalogError::NoTenant`] for the registry's id; the error of
    /// `objects`; and those of [`PgCatalog::remove_in`].
    pub(crate) fn remove(
        database: &Arc<Database>,
        tenant: TenantId,
        batch: i64,
        objects: impl FnOnce() -> Result<(), CatalogError>,
    ) -> Result<(), CatalogError> {
        if tenant == REGISTRY {
            return Err(CatalogError::NoTenant);
        }
        let tx = PgCatalog::begin_removal(database, tenant)?;
        tx.execute(
            "UPDATE vcon.tenant_lock SET removing = true WHERE tenant = $1",
            &[(&tenant.0.as_slice(), Type::BYTEA)],
        )
        .map_err(|_| CatalogError::Io)?;
        tx.finish().map_err(|_| CatalogError::Io)?;
        objects()?;
        PgCatalog::remove_in(database, tenant, batch)
    }

    /// Removes every row of `tenant` but its audit records, at most
    /// `batch` rows of a table in one transaction.
    ///
    /// # Errors
    ///
    /// [`CatalogError::NoTenant`] for the registry's id, and
    /// [`CatalogError::Io`] when the database cannot be written or `batch`
    /// is not positive.
    pub(crate) fn remove_in(
        database: &Arc<Database>,
        tenant: TenantId,
        batch: i64,
    ) -> Result<(), CatalogError> {
        if tenant == REGISTRY {
            return Err(CatalogError::NoTenant);
        }
        let most = u64::try_from(batch).map_err(|_| CatalogError::Io)?;
        if most == 0 {
            return Err(CatalogError::Io);
        }
        let id = tenant.0.as_slice();
        // The tables that grow with the vCons stored, a batch in each
        // transaction, so that no one transaction holds every row.
        for (table, key) in [
            ("version", "version"),
            ("vcon", "uuid_mac"),
            ("tombstone", "uuid_mac"),
        ] {
            let delete = format!(
                "DELETE FROM vcon.{table} WHERE tenant = $1 AND {key} IN \
                 (SELECT {key} FROM vcon.{table} WHERE tenant = $1 LIMIT $2)"
            );
            loop {
                let tx = PgCatalog::begin_removal(database, tenant)?;
                let deleted = tx
                    .execute(&delete, &[(&id, Type::BYTEA), (&batch, Type::INT8)])
                    .map_err(|_| CatalogError::Io)?;
                tx.finish().map_err(|_| CatalogError::Io)?;
                if deleted < most {
                    break;
                }
            }
        }
        // The rest in one transaction, the lock row last: until it is
        // gone the tenant is present, and a removal cut off is made again.
        // The audit records stay (`vcon.audit` refuses a DELETE).
        let tx = PgCatalog::begin_removal(database, tenant)?;
        for table in [
            "key_use",
            "tenant_usage",
            "parquet_file",
            "pending_file",
            "pending_write",
            "purge_pending",
            "manifest",
            "tenant_catalog",
            "tenant_lock",
        ] {
            tx.execute(
                &format!("DELETE FROM vcon.{table} WHERE tenant = $1"),
                &[(&id, Type::BYTEA)],
            )
            .map_err(|_| CatalogError::Io)?;
        }
        tx.finish().map_err(|_| CatalogError::Io)
    }

    /// Which of two catalog keys the catalog of `tenant` is under.
    ///
    /// # Errors
    ///
    /// [`CatalogError::NoTenant`] when the database has no catalog for the
    /// tenant, [`CatalogError::WrongKey`] when it is under neither key,
    /// and [`CatalogError::Io`] when the database cannot be read.
    pub(crate) fn under(
        database: &Arc<Database>,
        tenant: TenantId,
        old: &Key,
        new: &Key,
    ) -> Result<crate::backend::Under, CatalogError> {
        let held = PgCatalog::key_id(database, tenant)?.ok_or(CatalogError::NoTenant)?;
        if held == old.id().0 {
            Ok(crate::backend::Under::Old)
        } else if held == new.id().0 {
            Ok(crate::backend::Under::New)
        } else {
            Err(CatalogError::WrongKey)
        }
    }

    /// Moves the catalog of `tenant` from the catalog key `old` to `new`,
    /// in one transaction that holds the tenant's lock row: every sealed
    /// column and every MAC of the tenant's vCons, versions and tombstones
    /// is made again with the keys of `new`, each key of the tenant's
    /// audit log is sealed again, and the catalog then names `new`. It
    /// reads and writes at most `batch` rows of a table in one statement.
    ///
    /// No audit record is changed: a record's target is sealed under the
    /// audit key, which stays the same. A catalog that is under `new`
    /// already is left as it is, so a move that was made can be asked for
    /// again. Every server is stopped for it, as for the rotation it is a
    /// step of: an open catalog holds the keys it was opened with.
    ///
    /// Every data key must be wrapped under the tenant key `wrapped`
    /// already. That is counted with the lock row held, so none is stored
    /// between the count and the move.
    ///
    /// # Errors
    ///
    /// [`CatalogError::NoTenant`] when the database has no catalog for
    /// the tenant, [`CatalogError::WrongKey`] when it is under neither
    /// key, and [`CatalogError::Io`] when a row cannot be read under
    /// `old`, a version is under a tenant key other than `wrapped`, the
    /// database cannot be written, or `batch` is not positive.
    /// After an error nothing is changed, unless the commit got no
    /// answer: [`PgCatalog::under`] then says which key the catalog is
    /// under.
    pub(crate) fn reseal(
        database: &Arc<Database>,
        tenant: TenantId,
        old: &Key,
        new: &Key,
        wrapped: KeyId,
        batch: i64,
    ) -> Result<(), CatalogError> {
        if batch < 1 {
            return Err(CatalogError::Io);
        }
        let held = PgCatalog::key_id(database, tenant)?.ok_or(CatalogError::NoTenant)?;
        if held == new.id().0 {
            return Ok(());
        }
        if held != old.id().0 {
            return Err(CatalogError::WrongKey);
        }
        let from = ColumnKeys::derive(old).map_err(|_| CatalogError::Io)?;
        let to = ColumnKeys::derive(new).map_err(|_| CatalogError::Io)?;
        let lease = database.lease().map_err(|_| CatalogError::Io)?;
        let mut tx = PgTx::begin(database, lease, tenant, Some(&from), Begin::Write);
        let apart = tx.count_not_under(wrapped).map_err(|_| CatalogError::Io)?;
        if apart > 0 {
            tracing::error!(
                "tenant {tenant}: {apart} versions were stored under the old key during the \
                 rotation, so the old key is kept: stop every server of this database, then \
                 run the rotation again"
            );
            return Err(CatalogError::Io);
        }
        let moved = reseal_audit_keys(&tx, &to)
            .and_then(|()| reseal_uuids(&tx, "vcon", &to, batch))
            .and_then(|()| reseal_uuids(&tx, "tombstone", &to, batch))
            .and_then(|()| reseal_versions(&tx, &to, batch))
            .and_then(|()| {
                // The id is compared again, now with the lock row held.
                let named = tx.execute(
                    "UPDATE vcon.tenant_catalog SET catalog_key_id = $2
                     WHERE tenant = $1 AND catalog_key_id = $3",
                    &[
                        (&tenant.0.as_slice(), Type::BYTEA),
                        (&new.id().0.as_slice(), Type::BYTEA),
                        (&old.id().0.as_slice(), Type::BYTEA),
                    ],
                )?;
                if named == 1 {
                    Ok(())
                } else {
                    Err(StoreError::Io)
                }
            });
        moved.map_err(|_| CatalogError::Io)?;
        tx.finish().map_err(|_| CatalogError::Io)
    }

    fn begin(&self, how: Begin) -> Result<PgTx<'_>, StoreError> {
        let lease = self.database.lease()?;
        let tx = PgTx::begin(&self.database, lease, self.tenant, Some(&self.keys), how)
            .with_audit(&self.audit, &self.next);
        #[cfg(test)]
        let tx = tx.with_fault(&self.fault);
        Ok(tx)
    }
}

/// The number of rows a statement of a re-seal must have changed.
pub(super) fn all_changed(changed: u64, of: usize) -> Result<(), StoreError> {
    if u64::try_from(of).is_ok_and(|of| of == changed) {
        Ok(())
    } else {
        Err(StoreError::Io)
    }
}

/// The statements that read the keys of an audit log, oldest first, and
/// seal one again: a tenant's log, whose statements take the tenant as
/// their last parameter, or with [`REGISTRY`] the registry's, whose table
/// has no column for one.
pub(super) fn audit_key_statements(tenant: TenantId) -> (&'static str, &'static str) {
    if tenant == REGISTRY {
        (
            "SELECT key_id, wrapped FROM vcon.admin_audit_key ORDER BY ordinal",
            "UPDATE vcon.admin_audit_key SET wrapped = $2 WHERE key_id = $1",
        )
    } else {
        (
            "SELECT key_id, wrapped FROM vcon.audit_key WHERE tenant = $1 ORDER BY ordinal",
            "UPDATE vcon.audit_key SET wrapped = $2 WHERE key_id = $1 AND tenant = $3",
        )
    }
}

/// Seals each key of the audit log of the transaction's tenant, or of
/// the registry, again with the keys `to`. A key that does not open
/// under the transaction's keys is left as it is, as
/// [`PgCatalog::audit_keys`] leaves it out; the newest must open. The
/// seeds of the log's signing keys are sealed again with them
/// ([`reseal_signing_keys`]), each of which must open.
pub(super) fn reseal_audit_keys(tx: &PgTx<'_>, to: &ColumnKeys) -> Result<(), StoreError> {
    let tenant = tx.tenant;
    let id_of_tenant = tenant.0.as_slice();
    let (select, update) = audit_key_statements(tenant);
    // The registry's statements name no tenant.
    let whose: &[Param<'_>] = if tenant == REGISTRY {
        &[]
    } else {
        &[(&id_of_tenant, Type::BYTEA)]
    };
    let rows = tx.query(select, whose)?;
    if rows.is_empty() {
        // A catalog that would not open is not moved.
        return Err(StoreError::Io);
    }
    for (at, row) in rows.iter().enumerate() {
        let id: Vec<u8> = row.try_get(0).map_err(io)?;
        let wrapped: Vec<u8> = row.try_get(1).map_err(io)?;
        let ctx = audit_key_context(tenant, &id);
        match column::unwrap_key(tx.keys()?, &ctx, &wrapped) {
            Ok(key) => {
                let again = column::wrap_key(to, &ctx, &key).map_err(io)?;
                let mut params: Vec<Param<'_>> = vec![(&id, Type::BYTEA), (&again, Type::BYTEA)];
                params.extend_from_slice(whose);
                let changed = tx.execute(update, &params)?;
                all_changed(changed, 1)?;
            }
            Err(_) if at + 1 < rows.len() => {}
            Err(_) => return Err(StoreError::Damaged),
        }
    }
    reseal_signing_keys(tx, to)
}

/// Makes the MAC and the sealed copy of each uuid in `table`, the vCons
/// or the tombstones, again with the keys `to`, and gives each version
/// of such a uuid its new MAC. A vCon's sealed consent record is bound to
/// the row's MAC, so it is sealed again with the new one. The rows are
/// read through a cursor, which shows the table as it was when the cursor
/// was made: a row this transaction has moved is not read a second time.
fn reseal_uuids(
    tx: &PgTx<'_>,
    table: &'static str,
    to: &ColumnKeys,
    batch: i64,
) -> Result<(), StoreError> {
    let tenant = tx.tenant;
    let id = tenant.0.as_slice();
    // Only the vCons' table has a consent record.
    let has_consent = table == "vcon";
    let (read_consent, set_consent, consents) = if has_consent {
        (
            "consent_sealed",
            ", consent_sealed = n.consent",
            ", $5::bytea[]",
        )
    } else {
        ("NULL::bytea", "", "")
    };
    // The tenant's id is 32 hex digits, so it is written into the text
    // as it is; a DECLARE takes no parameter.
    tx.batch(&format!(
        "DECLARE reseal_rows NO SCROLL CURSOR FOR \
         SELECT uuid_mac, uuid_sealed, {read_consent} FROM vcon.{table} \
         WHERE tenant = '\\x{tenant}'"
    ))?;
    let fetch = format!("FETCH {batch} FROM reseal_rows");
    let move_rows = format!(
        "UPDATE vcon.{table} t SET uuid_mac = n.now, uuid_sealed = n.sealed{set_consent}
         FROM unnest($2::bytea[], $3::bytea[], $4::bytea[]{consents})
              AS n(was, now, sealed{names})
         WHERE t.tenant = $1 AND t.uuid_mac = n.was",
        names = if has_consent { ", consent" } else { "" },
    );
    loop {
        let rows = tx.query(&fetch, &[])?;
        if rows.is_empty() {
            break;
        }
        let mut was = Vec::with_capacity(rows.len());
        let mut now = Vec::with_capacity(rows.len());
        let mut sealed = Vec::with_capacity(rows.len());
        let mut consent: Vec<Option<Vec<u8>>> = Vec::with_capacity(rows.len());
        for row in &rows {
            let mac: Vec<u8> = row.try_get(0).map_err(io)?;
            let old: Vec<u8> = row.try_get(1).map_err(io)?;
            let uuid = tx.unseal(table, "uuid_sealed", &mac, &old)?;
            let new_mac = column::mac(to, &uuid).to_vec();
            let ctx = ColumnContext {
                tenant,
                table,
                column: "uuid_sealed",
                row: &new_mac,
            };
            sealed.push(column::seal_column(to, &ctx, &uuid).map_err(io)?);
            let record: Option<Vec<u8>> = row.try_get(2).map_err(io)?;
            consent.push(match record {
                None => None,
                Some(old) => {
                    let plain = tx.unseal(table, "consent_sealed", &mac, &old)?;
                    let ctx = ColumnContext {
                        tenant,
                        table,
                        column: "consent_sealed",
                        row: &new_mac,
                    };
                    Some(column::seal_column(to, &ctx, &plain).map_err(io)?)
                }
            });
            was.push(mac);
            now.push(new_mac);
        }
        let mut params: Vec<Param<'_>> = vec![
            (&id, Type::BYTEA),
            (&was, Type::BYTEA_ARRAY),
            (&now, Type::BYTEA_ARRAY),
            (&sealed, Type::BYTEA_ARRAY),
        ];
        if has_consent {
            params.push((&consent, Type::BYTEA_ARRAY));
        }
        let changed = tx.execute(&move_rows, &params)?;
        all_changed(changed, rows.len())?;
        // A uuid may have any number of versions, or none.
        tx.execute(
            "UPDATE vcon.version v SET uuid_mac = n.now
             FROM unnest($2::bytea[], $3::bytea[]) AS n(was, now)
             WHERE v.tenant = $1 AND v.uuid_mac = n.was",
            &[
                (&id, Type::BYTEA),
                (&was, Type::BYTEA_ARRAY),
                (&now, Type::BYTEA_ARRAY),
            ],
        )?;
    }
    tx.batch("CLOSE reseal_rows")
}

/// Seals the form, the gzip flag and the size of each version again with
/// the keys `to`, in the order of the versions' ids, which a re-seal does
/// not change. A version whose uuid neither a vCon nor a tombstone holds
/// keeps the MAC it had: no row says which uuid it was made from.
fn reseal_versions(tx: &PgTx<'_>, to: &ColumnKeys, batch: i64) -> Result<(), StoreError> {
    const COLUMNS: [&str; 3] = ["form_sealed", "gzip_sealed", "size_sealed"];
    let tenant = tx.tenant;
    let id = tenant.0.as_slice();
    let mut after: Vec<u8> = Vec::new();
    loop {
        let rows = tx.query(
            "SELECT version, form_sealed, gzip_sealed, size_sealed FROM vcon.version
             WHERE tenant = $1 AND version > $2 ORDER BY version LIMIT $3",
            &[
                (&id, Type::BYTEA),
                (&after, Type::BYTEA),
                (&batch, Type::INT8),
            ],
        )?;
        let Some(last) = rows.last() else {
            break;
        };
        after = last.try_get(0).map_err(io)?;
        let mut versions = Vec::with_capacity(rows.len());
        let mut sealed: [Vec<Vec<u8>>; 3] = [const { Vec::new() }; 3];
        for row in &rows {
            let version: Vec<u8> = row.try_get(0).map_err(io)?;
            for (at, column) in COLUMNS.into_iter().enumerate() {
                let old: Vec<u8> = row.try_get(at + 1).map_err(io)?;
                let plain = tx.unseal("version", column, &version, &old)?;
                let ctx = ColumnContext {
                    tenant,
                    table: "version",
                    column,
                    row: &version,
                };
                sealed[at].push(column::seal_column(to, &ctx, &plain).map_err(io)?);
            }
            versions.push(version);
        }
        let [form, gzip, size] = &sealed;
        let changed = tx.execute(
            "UPDATE vcon.version v
             SET form_sealed = n.form, gzip_sealed = n.gzip, size_sealed = n.size
             FROM unnest($2::bytea[], $3::bytea[], $4::bytea[], $5::bytea[])
                  AS n(version, form, gzip, size)
             WHERE v.tenant = $1 AND v.version = n.version",
            &[
                (&id, Type::BYTEA),
                (&versions, Type::BYTEA_ARRAY),
                (form, Type::BYTEA_ARRAY),
                (gzip, Type::BYTEA_ARRAY),
                (size, Type::BYTEA_ARRAY),
            ],
        )?;
        all_changed(changed, rows.len())?;
    }
    Ok(())
}

impl Catalog for PgCatalog {
    fn immediate(&self) -> Result<Box<dyn CatalogTx + '_>, StoreError> {
        Ok(Box::new(self.begin(Begin::Write)?))
    }

    fn snapshot(&self) -> Result<Box<dyn CatalogTx + '_>, StoreError> {
        Ok(Box::new(self.begin(Begin::Read)?))
    }

    /// Nothing: PostgreSQL recovers its own write-ahead log at start.
    fn recover(&self) -> Result<(), StoreError> {
        Ok(())
    }

    /// `VACUUM` of the tables a purge deletes from, so the bytes of the
    /// deleted rows leave the table files sooner. The server skips a
    /// table the role may not vacuum (before PostgreSQL 17 only the owner
    /// may) and says so in a warning, not an error; autovacuum then does
    /// the same work later. The database has no WAL checkpoint for a
    /// reader to hold off, so `stopping` is not asked, `patience` is not
    /// used, and a VACUUM that succeeds answers `Done`.
    fn after_purge(
        &self,
        _stopping: &dyn Fn() -> bool,
        _patience: std::time::Duration,
    ) -> Result<Checkpointed, StoreError> {
        let mut lease = self.database.lease()?;
        let done = self.database.wait(
            lease
                .client()
                .batch_execute(&format!("VACUUM {PURGED_TABLES}")),
        );
        done.map(|()| Checkpointed::Done).map_err(|e| {
            lease.failed(&e);
            StoreError::Io
        })
    }

    /// Not for a PostgreSQL catalog: its backup is the database's own
    /// (`pg_basebackup`, `pg_dump`), which the how-to covers.
    #[cfg(feature = "postgres")]
    fn moved_rows(&self) -> Result<crate::backend::moving::TenantRows, StoreError> {
        PgCatalog::moved_rows(self)
    }

    fn backup_into(&self, _to: &Path) -> Result<(), StoreError> {
        Err(StoreError::Io)
    }

    /// Not for a PostgreSQL catalog, as [`Catalog::backup_into`].
    fn copied_versions(
        &self,
        _copy: &Path,
        _after: Option<VersionId>,
        _most: usize,
    ) -> Result<Vec<(VersionId, Option<Packed>)>, StoreError> {
        Err(StoreError::Io)
    }

    /// Not for a PostgreSQL catalog, as [`Catalog::backup_into`].
    fn unpack_copy(&self, _copy: &Path) -> Result<(), StoreError> {
        Err(StoreError::Io)
    }

    fn export(&self, after: i64, out: &mut dyn Write) -> Result<(), AuditError> {
        let tx = self
            .begin(Begin::Read)
            .map_err(|_| AuditError::Database("the database could not be reached".to_owned()))?;
        tx.audit_lines(after, None, out)
    }

    #[cfg(test)]
    fn fail_commit(&self, nth: usize, how: CommitError) {
        *self.fault.lock().expect("fault") = Some((nth, how));
    }

    #[cfg(test)]
    fn on_checkpoint_wait(&self, _busy: std::sync::mpsc::Sender<()>) {
        // A PostgreSQL catalog has no checkpoint of its own to wait for.
    }

    #[cfg(test)]
    fn local_conn(&self) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
        panic!("a PostgreSQL catalog has no local connection")
    }
}

/// A transaction on a tenant's catalog, or on the registry: one pooled
/// connection, rolled back when dropped without a commit.
pub(super) struct PgTx<'a> {
    database: &'a Database,
    lease: Lease,
    /// Whose rows the transaction reads and writes: a tenant's, or with
    /// [`REGISTRY`] the registry's.
    tenant: TenantId,
    /// The keys that seal and open the columns; none for the read that
    /// finds a tenant's key id before there is a catalog.
    keys: Option<&'a ColumnKeys>,
    /// The keys of the tenant's audit log, oldest first; none for the
    /// registry, whose log is sealed with `keys`, and none for a
    /// transaction that writes and reads no audit record.
    audit: &'a [AuditKey],
    /// The hint of the log's next place, of the catalog or registry the
    /// transaction is of; none reads the log's end at each append.
    next: Option<&'a NextPlace>,
    /// The commit fault of the catalog or registry the transaction is of.
    #[cfg(test)]
    fault: Option<&'a Fault>,
    /// How the transaction begins, until its first statement is sent:
    /// the begin goes with that statement, in its round trip.
    pending: Cell<Option<Begin>>,
    /// The begin was sent and no end yet: the drop rolls back.
    open: Cell<bool>,
    /// The begin failed: nothing of this transaction is kept, whatever
    /// is rolled back to after.
    refused: Cell<bool>,
    /// A write failed: the server refuses every statement but the end.
    aborted: Cell<bool>,
    /// A statement failed in a way that says the connection cannot be
    /// used again ([`must_drop`]): it is closed when the transaction ends.
    broken: Cell<bool>,
    /// The database's clock as the transaction began its work
    /// ([`TX_CLOCK`]), read in the begin's batch: every time the
    /// transaction writes or judges, on whichever server runs it.
    clock: Cell<Option<i64>>,
    /// Its hold as a registry or catalog transaction (lock_rank.rs),
    /// ended after its lease goes back to the pool.
    _rank: crate::lock_rank::Held,
}

impl Drop for PgTx<'_> {
    fn drop(&mut self) {
        if self.open.get() {
            let rolled = self
                .database
                .wait(self.lease.client().batch_execute("ROLLBACK"));
            if rolled.is_err() {
                self.broken.set(true);
            }
        }
        if self.broken.get() {
            self.lease.discard();
        }
    }
}

impl<'a> PgTx<'a> {
    /// The transaction, with the commit fault a test set on its catalog
    /// or registry.
    #[cfg(test)]
    pub(super) fn with_fault(mut self, fault: &'a Fault) -> PgTx<'a> {
        self.fault = Some(fault);
        self
    }

    /// A transaction of `tenant`, or with [`REGISTRY`] of the registry, on
    /// the connection of `lease`. Nothing is sent yet: the begin goes with
    /// the first statement ([`PgTx::trip`]).
    pub(super) fn begin(
        database: &'a Database,
        lease: Lease,
        tenant: TenantId,
        keys: Option<&'a ColumnKeys>,
        how: Begin,
    ) -> PgTx<'a> {
        PgTx {
            database,
            lease,
            tenant,
            keys,
            audit: &[],
            next: None,
            #[cfg(test)]
            fault: None,
            pending: Cell::new(Some(how)),
            open: Cell::new(false),
            refused: Cell::new(false),
            aborted: Cell::new(false),
            broken: Cell::new(false),
            clock: Cell::new(None),
            _rank: crate::lock_rank::take(if tenant == REGISTRY {
                crate::lock_rank::Rank::Registry
            } else {
                crate::lock_rank::Rank::Catalog
            }),
        }
    }

    /// The transaction, with the keys of the audit log it writes, a
    /// tenant's or the registry's, and the hint of the log's next place.
    pub(super) fn with_audit(mut self, audit: &'a [AuditKey], next: &'a NextPlace) -> PgTx<'a> {
        self.audit = audit;
        self.next = Some(next);
        self
    }

    /// The log this transaction appends to, as its leaves name it.
    fn log(&self) -> audit::Log {
        if self.tenant == REGISTRY {
            audit::Log::Admin
        } else {
            audit::Log::Tenant(self.tenant)
        }
    }

    fn client(&self) -> &Client {
        self.lease.client()
    }

    /// One round trip of the transaction: `call`, and before it in the
    /// same round trip the begin ([`begin_text`]), when `call` is the
    /// transaction's first. The two are written to the connection in this
    /// order before either answer is read, and the server runs them in
    /// that order. When the begin fails, its error is the answer: the
    /// server then refuses `call` and every later statement, the commit
    /// answers [`CommitError::RolledBack`], and the drop rolls back.
    ///
    /// A begin whose `BEGIN` itself did not run would leave `call` outside
    /// any transaction. The batch is fixed text that the server parses
    /// whole, so that is not expected; if it happened, no tenant would be
    /// set, and the policies refuse a row read or written with no tenant.
    fn trip<T>(
        &self,
        call: impl Future<Output = Result<T, tokio_postgres::Error>>,
    ) -> Result<T, tokio_postgres::Error> {
        let Some(how) = self.pending.take() else {
            return self.database.wait(call);
        };
        let key = self.keys.map(ColumnKeys::catalog_id);
        let begin = if self.tenant == REGISTRY {
            registry_begin_text(how, key)
        } else {
            begin_text(how, self.tenant, key)
        };
        let text = format!("{begin}; {TX_CLOCK}");
        let client = self.lease.client();
        self.open.set(true);
        let (began, done) = self
            .database
            .wait(async { tokio::join!(biased; client.simple_query(&text), call) });
        match began {
            Ok(answers) => {
                self.clock.set(clock_reading(&answers));
                done
            }
            Err(e) => {
                self.refused.set(true);
                Err(e)
            }
        }
    }

    /// The database's clock for this transaction, in nanoseconds: the
    /// reading its begin's batch took ([`TX_CLOCK`]). A transaction not
    /// begun yet begins here, in a round trip of its own; one whose batch
    /// answered no reading reads the setting the batch made. Either way
    /// the answer is the batch's reading, the one the statements read in
    /// SQL ([`CLOCK_NANOS`]), and each call answers the same time.
    pub(super) fn clock(&self) -> Result<i64, StoreError> {
        self.clock_checked().map_err(io)?.ok_or(StoreError::Io)
    }

    /// [`PgTx::clock`], with the database's own error when the round trip
    /// fails (a begin's refusal among them), and None when its answer
    /// holds no reading.
    fn clock_checked(&self) -> Result<Option<i64>, tokio_postgres::Error> {
        if let Some(at) = self.clock.get() {
            return Ok(Some(at));
        }
        let rows = self.query_checked(&format!("SELECT {CLOCK_NANOS}"), &[])?;
        let at = match self.clock.get() {
            Some(at) => Some(at),
            None => rows.first().and_then(|row| row.try_get(0).ok()),
        };
        if at.is_some() {
            self.clock.set(at);
        }
        Ok(at)
    }

    /// Notes a statement's failure: whether the connection may be kept.
    fn failed(&self, e: &tokio_postgres::Error) {
        if must_drop(e) {
            self.broken.set(true);
        }
    }

    pub(super) fn keys(&self) -> Result<&ColumnKeys, StoreError> {
        self.keys.ok_or(StoreError::Io)
    }

    /// The log this transaction writes and reads.
    fn audit_table(&self) -> AuditTable {
        if self.tenant == REGISTRY {
            AuditTable {
                sql: "vcon.admin_audit",
                sealed_as: "admin_audit",
                by_tenant: false,
            }
        } else {
            AuditTable {
                sql: "vcon.audit",
                sealed_as: "audit",
                by_tenant: true,
            }
        }
    }

    /// A read, inside a savepoint sent with it in one round trip: when it
    /// fails, the transaction is as it was before it.
    pub(super) fn query(&self, sql: &str, params: &[Param<'_>]) -> Result<Vec<Row>, StoreError> {
        self.query_checked(sql, params).map_err(io)
    }

    /// [`PgTx::query`], with the database's own error.
    pub(super) fn query_checked(
        &self,
        sql: &str,
        params: &[Param<'_>],
    ) -> Result<Vec<Row>, tokio_postgres::Error> {
        let client = self.lease.client();
        let outcome = self.trip(async {
            let (saved, rows, released) = tokio::join!(
                biased;
                client.batch_execute("SAVEPOINT read"),
                client.query_typed(sql, params),
                client.batch_execute("RELEASE SAVEPOINT read"),
            );
            match saved.and(rows) {
                Ok(rows) => released.map(|()| rows),
                Err(e) => {
                    // Back to the savepoint; if that fails too, the
                    // transaction stays aborted and its end rolls back.
                    let _ = client
                        .batch_execute("ROLLBACK TO SAVEPOINT read; RELEASE SAVEPOINT read")
                        .await;
                    Err(e)
                }
            }
        });
        if let Err(e) = &outcome {
            self.failed(e);
        }
        outcome
    }

    /// A write, and the number of rows it changed. A write that fails
    /// aborts the transaction.
    pub(super) fn execute(&self, sql: &str, params: &[Param<'_>]) -> Result<u64, StoreError> {
        self.execute_checked(sql, params).map_err(io)
    }

    fn execute_checked(
        &self,
        sql: &str,
        params: &[Param<'_>],
    ) -> Result<u64, tokio_postgres::Error> {
        let outcome = self.trip(self.lease.client().execute_typed(sql, params));
        if let Err(e) = &outcome {
            self.aborted.set(true);
            self.failed(e);
        }
        outcome
    }

    /// A write that returns rows, such as an INSERT with RETURNING: it
    /// runs as a write, with no savepoint.
    fn returning(&self, sql: &str, params: &[Param<'_>]) -> Result<Vec<Row>, StoreError> {
        let outcome = self.trip(self.lease.client().query_typed(sql, params));
        outcome.map_err(|e| {
            self.aborted.set(true);
            self.failed(&e);
            StoreError::Io
        })
    }

    pub(super) fn batch(&self, sql: &str) -> Result<(), StoreError> {
        let outcome = self.trip(self.client().batch_execute(sql));
        outcome.map_err(|e| {
            self.aborted.set(true);
            self.failed(&e);
            StoreError::Io
        })
    }

    pub(super) fn exists(&self, sql: &str, params: &[Param<'_>]) -> Result<bool, StoreError> {
        Ok(!self.query(sql, params)?.is_empty())
    }

    fn count_of(&self, sql: &str, params: &[Param<'_>]) -> Result<u64, StoreError> {
        let rows = self.query(sql, params)?;
        let n: i64 = rows.first().ok_or(StoreError::Io)?.try_get(0).map_err(io)?;
        u64::try_from(n).map_err(io)
    }

    /// The ids in the first column of what `sql` selects, in its order.
    fn ids(&self, sql: &str, params: &[Param<'_>]) -> Result<Vec<[u8; 16]>, StoreError> {
        self.query(sql, params)?
            .iter()
            .map(|row| id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?))
            .collect()
    }

    /// The consent record sealed in the row of the uuid whose MAC is `mac`.
    fn consent_of(&self, mac: &[u8], sealed: &[u8]) -> Result<Consent, StoreError> {
        let json = self.unseal("vcon", "consent_sealed", mac, sealed)?;
        Consent::from_stored(&json).ok_or(StoreError::Damaged)
    }

    pub(super) fn seal(
        &self,
        table: &str,
        column: &str,
        row: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, StoreError> {
        let ctx = ColumnContext {
            tenant: self.tenant,
            table,
            column,
            row,
        };
        column::seal_column(self.keys()?, &ctx, plaintext).map_err(io)
    }

    pub(super) fn unseal(
        &self,
        table: &str,
        column: &str,
        row: &[u8],
        sealed: &[u8],
    ) -> Result<Vec<u8>, StoreError> {
        let ctx = ColumnContext {
            tenant: self.tenant,
            table,
            column,
            row,
        };
        column::open_column(self.keys()?, &ctx, sealed).map_err(|_| StoreError::Damaged)
    }

    /// The HMAC a uuid is found by.
    fn uuid_mac(&self, uuid: Uuid) -> Result<[u8; 32], StoreError> {
        Ok(column::mac(self.keys()?, uuid.as_bytes()))
    }

    /// The uuid a row of `table` holds sealed, bound to the HMAC that is
    /// the row's key.
    fn uuid_of(&self, table: &str, mac: &[u8], sealed: &[u8]) -> Result<Uuid, StoreError> {
        let bytes = self.unseal(table, "uuid_sealed", mac, sealed)?;
        Ok(Uuid::from_bytes(id_of(&bytes)?))
    }

    /// The uuid in the columns `sealed` and `mac` of `row`, a vCon's.
    fn row_uuid(&self, row: &Row, sealed: usize, mac: usize) -> Result<Uuid, StoreError> {
        let sealed: Vec<u8> = row.try_get(sealed).map_err(io)?;
        let mac: Vec<u8> = row.try_get(mac).map_err(io)?;
        self.uuid_of("vcon", &mac, &sealed)
    }

    /// The pack place in the five columns of `row` from `at`.
    fn row_place(row: &Row, at: usize) -> Result<Option<Packed>, StoreError> {
        packed(
            row.try_get(at).map_err(io)?,
            row.try_get(at + 1).map_err(io)?,
            row.try_get(at + 2).map_err(io)?,
            row.try_get(at + 3).map_err(io)?,
            row.try_get(at + 4).map_err(io)?,
        )
    }

    /// The three sealed values of a version in `row` from `at`, opened:
    /// its form, its gzip flag and its size.
    fn row_sealed(
        &self,
        row: &Row,
        version: VersionId,
        at: usize,
    ) -> Result<(String, bool, i64), StoreError> {
        let get = |i: usize| row.try_get::<_, Vec<u8>>(i).map_err(io);
        let form = self.unseal("version", "form_sealed", &version.0, &get(at)?)?;
        let gzip = self.unseal("version", "gzip_sealed", &version.0, &get(at + 1)?)?;
        let size = self.unseal("version", "size_sealed", &version.0, &get(at + 2)?)?;
        Ok((
            String::from_utf8(form).map_err(|_| StoreError::Damaged)?,
            gzip_of(&gzip)?,
            size_of(&size)?,
        ))
    }

    /// The keys that seal the target of a new audit record, and the id
    /// of the audit key the record names: the newest audit key of the
    /// log, a tenant's or the registry's.
    fn audit_writer(&self) -> Result<(&ColumnKeys, &[u8]), StoreError> {
        let newest = self.audit.last().ok_or(StoreError::Io)?;
        Ok((&newest.keys, &newest.id))
    }

    /// The keys that open the target of a record that names the audit
    /// key `id`. A record that names no key, or a key that is not among
    /// the opened ones, cannot be read.
    fn audit_reader(&self, id: Option<&[u8]>) -> Result<&ColumnKeys, StoreError> {
        let id = id.ok_or(StoreError::Damaged)?;
        self.audit
            .iter()
            .find(|key| key.id == id)
            .map(|key| &key.keys)
            .ok_or(StoreError::Damaged)
    }

    /// The HMAC and the sealed copy of an audit record's target, made
    /// with `keys`.
    fn sealed_target(
        &self,
        keys: &ColumnKeys,
        target: Option<&str>,
    ) -> Result<SealedTarget, StoreError> {
        let Some(target) = target else {
            return Ok((None, None));
        };
        let mac = column::mac(keys, target.as_bytes());
        let ctx = ColumnContext {
            tenant: self.tenant,
            table: self.audit_table().sealed_as,
            column: "target_sealed",
            row: &mac,
        };
        let sealed = column::seal_column(keys, &ctx, target.as_bytes()).map_err(io)?;
        Ok((Some(mac.to_vec()), Some(sealed)))
    }

    /// Writes at most `limit` records after the seq `after` as JSON
    /// lines, oldest first, as the local log does (`audit::export`).
    pub(super) fn audit_lines(
        &self,
        after: i64,
        limit: Option<i64>,
        out: &mut dyn Write,
    ) -> Result<(), AuditError> {
        self.lines_where(
            "seq > $1",
            "LIMIT $2",
            vec![(&after, Type::INT8), (&limit, Type::INT8)],
            out,
        )
    }

    /// Writes the records of the log that meet `condition`, by seq, as
    /// JSON lines; `tail` follows the order (a limit), and `params` are
    /// the parameters both name. One decoder serves the export and the
    /// checkpoint's read of the records from before the tree.
    fn lines_where(
        &self,
        condition: &str,
        tail: &str,
        params: Vec<Param<'_>>,
        out: &mut dyn Write,
    ) -> Result<(), AuditError> {
        let table = self.audit_table();
        let tenant = self.tenant.0.as_slice();
        let mut params: Vec<Param<'_>> = params;
        // The tenant is the last parameter, which only a tenant's log has.
        let of_tenant = self.of_tenant(params.len() + 1, true);
        if table.by_tenant {
            params.push((&tenant, Type::BYTEA));
        }
        let rows = self
            .query_checked(
                &format!(
                    // A record names the audit key that sealed its target.
                    "SELECT seq, at, actor, action, target_mac, target_sealed, version, status, \
                     count, key_id, n, leaf, counted, closes, purpose, signer_kid, signer_alg, \
                     signer_check, fingerprint FROM {} WHERE {condition} \
                     {of_tenant} ORDER BY seq {tail}",
                    table.sql
                ),
                &params,
            )
            .map_err(|e| audit_failed(&e))?;
        let damaged = || AuditError::Database("an audit record cannot be read".to_owned());
        for row in rows {
            let get = |e: tokio_postgres::Error| audit_failed(&e);
            let mac: Option<Vec<u8>> = row.try_get(4).map_err(get)?;
            let sealed: Option<Vec<u8>> = row.try_get(5).map_err(get)?;
            let target = match (mac, sealed) {
                (Some(mac), Some(sealed)) => {
                    let key_id: Option<Vec<u8>> = row.try_get(9).map_err(get)?;
                    let keys = self
                        .audit_reader(key_id.as_deref())
                        .map_err(|_| damaged())?;
                    let ctx = ColumnContext {
                        tenant: self.tenant,
                        table: table.sealed_as,
                        column: "target_sealed",
                        row: &mac,
                    };
                    let bytes = column::open_column(keys, &ctx, &sealed).map_err(|_| damaged())?;
                    Some(String::from_utf8(bytes).map_err(|_| damaged())?)
                }
                (None, None) => None,
                _ => return Err(damaged()),
            };
            let record = audit::Line {
                seq: row.try_get(0).map_err(get)?,
                at: row.try_get(1).map_err(get)?,
                actor: row.try_get(2).map_err(get)?,
                action: row.try_get(3).map_err(get)?,
                target,
                version: row.try_get(6).map_err(get)?,
                status: row.try_get(7).map_err(get)?,
                count: row.try_get(8).map_err(get)?,
                n: row.try_get(10).map_err(get)?,
                leaf: row
                    .try_get::<_, Option<Vec<u8>>>(11)
                    .map_err(get)?
                    .as_deref()
                    .map(audit::chain::hex),
                counted: row.try_get(12).map_err(get)?,
                closes: row.try_get(13).map_err(get)?,
                purpose: row.try_get(14).map_err(get)?,
                signer: audit::LineSigner::of(
                    row.try_get(15).map_err(get)?,
                    row.try_get(16).map_err(get)?,
                    row.try_get(17).map_err(get)?,
                ),
                fingerprint: row.try_get(18).map_err(get)?,
            };
            record.write(out)?;
        }
        Ok(())
    }

    /// Appends one audit record of `entry` at `at`, counting `count`, with
    /// the purpose and signer `detail` holds; `counted` marks a record
    /// [`PgTx::count_record`] adds to.
    fn insert_audit(
        &self,
        entry: &Entry,
        detail: audit::chain::Detail<'_>,
        at: &str,
        count: i64,
        counted: bool,
    ) -> Result<(), AuditError> {
        let actor = entry.actor.name();
        let version = entry.version.map(|v| v.to_string());
        self.append(&audit::chain::Record {
            at,
            actor: &actor,
            action: entry.action.as_str(),
            target: entry.target.as_deref(),
            version: version.as_deref(),
            status: audit::stored(entry.status).map(i64::from),
            counted,
            count,
            closes: None,
            detail,
        })
    }

    /// Appends `record` at the log's next place: the hint's, or the log's
    /// end when there is none; when the INSERT finds the place taken or
    /// not yet due, the log's end once more. Two misses in a row mean
    /// another writer appends between the read and the INSERT, which the
    /// tenant's lock row rules out; the record is then not written.
    fn append(&self, record: &audit::chain::Record<'_>) -> Result<(), AuditError> {
        let mut at = match self.next.and_then(NextPlace::get) {
            // Only a new log's catalog is told place 0 (`PgCatalog::create`):
            // its first record also starts the tree, with nothing before it.
            Some(0) => AuditPlace {
                n: 0,
                starts: Some((0, 0)),
            },
            Some(n) => AuditPlace { n, starts: None },
            None => self.next_place(record.at)?,
        };
        for _ in 0..2 {
            if self.insert_at(&at, record)? {
                if let Some(next) = self.next {
                    next.set(at.n.checked_add(1));
                }
                return Ok(());
            }
            at = self.next_place(record.at)?;
        }
        if let Some(next) = self.next {
            next.set(None);
        }
        Err(AuditError::Database(
            "the audit log's next place moved during the append".to_owned(),
        ))
    }

    /// The tenant filter of a statement on the log, by its parameter
    /// number: only a tenant's log has it.
    fn of_tenant(&self, number: usize, and: bool) -> String {
        if self.audit_table().by_tenant {
            format!("{} tenant = ${number}", if and { "AND" } else { "WHERE" })
        } else {
            String::new()
        }
    }

    /// Where the log's next record goes: one past the last place. A log
    /// with no record of the tree starts it here: when it holds records
    /// from before the tree, place 0 is a record that counts them, at
    /// `at`, answering no request, and the next record takes place 1;
    /// when it holds none, the next record takes place 0 and starts it.
    fn next_place(&self, at: &str) -> Result<AuditPlace, AuditError> {
        let table = self.audit_table();
        let tenant = self.tenant.0.as_slice();
        let params: Vec<Param<'_>> = if table.by_tenant {
            vec![(&tenant, Type::BYTEA)]
        } else {
            Vec::new()
        };
        let failed = |e: tokio_postgres::Error| audit_failed(&e);
        let one = |sql: String| -> Result<Row, AuditError> {
            self.query_checked(&sql, &params)
                .map_err(failed)?
                .into_iter()
                .next()
                .ok_or_else(|| {
                    AuditError::Database("the audit log's end cannot be read".to_owned())
                })
        };
        let last: Option<i64> = one(format!(
            "SELECT max(n) FROM {} WHERE n IS NOT NULL {}",
            table.sql,
            self.of_tenant(1, true)
        ))?
        .try_get(0)
        .map_err(failed)?;
        if let Some(last) = last {
            let n = u64::try_from(last)
                .ok()
                .and_then(|last| last.checked_add(1))
                .ok_or_else(out_of_range)?;
            return Ok(AuditPlace { n, starts: None });
        }
        let before = one(format!(
            "SELECT count(*), coalesce(max(seq), 0) FROM {} {}",
            table.sql,
            self.of_tenant(1, false)
        ))?;
        let count: i64 = before.try_get(0).map_err(failed)?;
        let max_seq: i64 = before.try_get(1).map_err(failed)?;
        if count == 0 {
            return Ok(AuditPlace {
                n: 0,
                starts: Some((max_seq, 0)),
            });
        }
        let start = audit::chain::Record {
            at,
            actor: "",
            action: Action::AuditChainStart.as_str(),
            target: None,
            version: None,
            status: None,
            counted: false,
            count,
            closes: None,
            detail: audit::chain::Detail::NONE,
        };
        let place = AuditPlace {
            n: 0,
            starts: Some((max_seq, count)),
        };
        if !self.insert_at(&place, &start)? {
            return Err(out_of_range());
        }
        Ok(AuditPlace { n: 1, starts: None })
    }

    /// Inserts `record` at place `at.n`, with its leaf, if that place is
    /// one past the log's last: whether it did. The leaf is of the target
    /// in the clear; the row holds it sealed. A record that starts the
    /// tree also writes the log's chain row, in the same statement, and
    /// is written only while the log's largest seq is the one the start
    /// names, so no record comes between the count and the start.
    fn insert_at(
        &self,
        at: &AuditPlace,
        record: &audit::chain::Record<'_>,
    ) -> Result<bool, AuditError> {
        let unsealed = || AuditError::Database("an audit record cannot be sealed".to_owned());
        let (keys, key_id) = self.audit_writer().map_err(|_| unsealed())?;
        let (mac, sealed) = self
            .sealed_target(keys, record.target)
            .map_err(|_| unsealed())?;
        let leaf = audit::chain::leaf_hash(self.log(), at.n, record).to_vec();
        let place = i64::try_from(at.n).map_err(|_| out_of_range())?;
        let closes = record.closes.and_then(|c| i64::try_from(c).ok());
        let (max_seq, count) = at.starts.unwrap_or((0, 0));
        let table = self.audit_table();
        let tenant = self.tenant.0.as_slice();
        // The detail's columns, declared before the parameters that
        // borrow them.
        let signer = record.detail.signer;
        let kid = signer.map(|s| s.kid.as_str());
        let alg = signer.map(|s| s.alg.as_str());
        let check = signer
            .and_then(|s| s.check)
            .map(audit::chain::Check::as_str);
        let mut params: Vec<Param<'_>> = vec![
            (&record.at, Type::TEXT),
            (&record.actor, Type::TEXT),
            (&record.action, Type::TEXT),
            (&mac, Type::BYTEA),
            (&sealed, Type::BYTEA),
            (&record.version, Type::TEXT),
            (&record.status, Type::INT8),
            (&record.count, Type::INT8),
            (&record.counted, Type::BOOL),
            (&key_id, Type::BYTEA),
            (&place, Type::INT8),
            (&leaf, Type::BYTEA),
            (&closes, Type::INT8),
        ];
        // The tenant is the parameter after the record's, which only a
        // tenant's log has; the start's two numbers come last.
        let (column, value) = if table.by_tenant {
            params.push((&tenant, Type::BYTEA));
            (", tenant", ", $14")
        } else {
            ("", "")
        };
        // The place is one past the last; for a start, the log's largest seq
        // is also the one the start names. The chain row is written under
        // the same condition, read in the same snapshot.
        let mut due = format!(
            "(SELECT coalesce(max(n), -1) + 1 FROM {t} WHERE n IS NOT NULL {f}) = $11",
            t = table.sql,
            f = self.of_tenant(14, true),
        );
        let chain = if at.starts.is_some() {
            let first = params.len() + 1;
            params.push((&max_seq, Type::INT8));
            params.push((&count, Type::INT8));
            due.push_str(&format!(
                " AND (SELECT coalesce(max(seq), 0) FROM {} {}) = ${first}",
                table.sql,
                self.of_tenant(14, false)
            ));
            let (chain_table, of) = if table.by_tenant {
                (
                    "vcon.audit_chain (legacy_max_seq, legacy_count, tenant)",
                    ", $14",
                )
            } else {
                ("vcon.admin_audit_chain (legacy_max_seq, legacy_count)", "")
            };
            format!(
                "WITH chain AS (INSERT INTO {chain_table} SELECT ${first}, ${}{of} WHERE {due} \
                 ON CONFLICT DO NOTHING) ",
                first + 1
            )
        } else {
            String::new()
        };
        // A record with no detail is written by the statement it always
        // was; one with a detail names its five columns after the rest,
        // whose parameters come last.
        let (detail_columns, detail_values) = if record.detail.is_none() {
            (String::new(), String::new())
        } else {
            let first = params.len() + 1;
            params.push((&record.detail.purpose, Type::TEXT));
            params.push((&kid, Type::TEXT));
            params.push((&alg, Type::TEXT));
            params.push((&check, Type::TEXT));
            params.push((&record.detail.fingerprint, Type::TEXT));
            (
                ", purpose, signer_kid, signer_alg, signer_check, fingerprint".to_owned(),
                format!(
                    ", ${first}, ${}, ${}, ${}, ${}",
                    first + 1,
                    first + 2,
                    first + 3,
                    first + 4
                ),
            )
        };
        let added = self
            .execute_checked(
                &format!(
                    "{chain}INSERT INTO {t} (at, actor, action, target_mac, target_sealed, \
                     version, status, count, counted, key_id, n, leaf, closes{column}\
                     {detail_columns}) \
                     SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13{value}\
                     {detail_values} WHERE {due}",
                    t = table.sql,
                ),
                &params,
            )
            .map_err(|e| audit_failed(&e))?;
        Ok(added == 1)
    }

    /// Appends one audit record at the transaction's reading of the
    /// database's clock (`PgTx::clock`), the time its leaf covers: the
    /// process's clock, `_now`, is not read, so servers whose host clocks
    /// differ write their records by one clock.
    pub(super) fn record(&self, entry: &Entry, now: OffsetDateTime) -> Result<(), AuditError> {
        self.record_with(entry, audit::chain::Detail::NONE, now)
    }

    /// [`PgTx::record`] with the purpose and signer `detail` holds.
    pub(super) fn record_with(
        &self,
        entry: &Entry,
        detail: audit::chain::Detail<'_>,
        _now: OffsetDateTime,
    ) -> Result<(), AuditError> {
        let clock = || AuditError::Database("the database's clock cannot be read".to_owned());
        let nanos = self
            .clock_checked()
            .map_err(|e| audit_failed(&e))?
            .ok_or_else(clock)?;
        let at =
            OffsetDateTime::from_unix_timestamp_nanos(i128::from(nanos)).map_err(|_| clock())?;
        self.insert_audit(entry, detail, &audit::rfc3339(at), 1, false)
    }

    /// Adds `times` to the record for this actor, action, target, version
    /// and status in the minute of `now`, making it if there is none. Only
    /// a record this call made is added to (`counted`). A count of nothing
    /// makes no record.
    ///
    /// A new record is written with its whole count, and a record that is
    /// there is added to in one UPDATE: since schema version 9 an UPDATE
    /// of a log makes a count larger and changes nothing else
    /// (`vcon.audit_append_only`). A sum past the largest count the column
    /// holds is the server's error and adds nothing.
    pub(super) fn count_record(
        &self,
        entry: &Entry,
        now: OffsetDateTime,
        times: u64,
    ) -> Result<(), AuditError> {
        if times == 0 {
            return Ok(());
        }
        let times = i64::try_from(times).unwrap_or(i64::MAX);
        let unsealed = || AuditError::Database("an audit record cannot be sealed".to_owned());
        let at = audit::rfc3339(audit::minute_of(now));
        // The MAC of a tenant's record is made with its newest audit
        // key, so a record under an older key is not added to: a new one
        // is made, which names the newest.
        let (keys, _) = self.audit_writer().map_err(|_| unsealed())?;
        let mac = entry
            .target
            .as_deref()
            .map(|target| column::mac(keys, target.as_bytes()).to_vec());
        let actor = entry.actor.name();
        let version = entry.version.map(|v| v.to_string());
        let status = audit::stored(entry.status).map(i64::from);
        let action = entry.action.as_str();
        let table = self.audit_table();
        let tenant = self.tenant.0.as_slice();
        // The tenant is the last parameter, which only a tenant's log has.
        let mut params: Vec<Param<'_>> = vec![
            (&at, Type::TEXT),
            (&actor, Type::TEXT),
            (&action, Type::TEXT),
            (&mac, Type::BYTEA),
            (&version, Type::TEXT),
            (&status, Type::INT8),
            (&times, Type::INT8),
        ];
        let of_tenant = if table.by_tenant {
            params.push((&tenant, Type::BYTEA));
            "AND tenant = $8"
        } else {
            ""
        };
        // Only an open counted record of the hash tree is added to, which
        // is also all that version 18's trigger lets through: one from
        // before the tree keeps the count the tree's start found, and a
        // closed one the count its close holds.
        let same_tenant = if table.by_tenant {
            "AND c.tenant = a.tenant"
        } else {
            ""
        };
        let more = format!(
            "UPDATE {t} a SET count = count + $7
             WHERE counted AND n IS NOT NULL AND at = $1 AND actor = $2 AND action = $3
               AND target_mac IS NOT DISTINCT FROM $4 AND version IS NOT DISTINCT FROM $5
               AND status IS NOT DISTINCT FROM $6 {of_tenant}
               AND NOT EXISTS (SELECT 1 FROM {t} c WHERE c.closes = a.n {same_tenant})",
            t = table.sql
        );
        let added = self
            .execute_checked(&more, &params)
            .map_err(|e| audit_failed(&e))?;
        if added == 0 {
            return self.insert_audit(entry, audit::chain::Detail::NONE, &at, times, true);
        }
        Ok(())
    }

    /// Ends the transaction, keeping what it wrote, and gives its
    /// connection back to the pool: it takes the transaction, so no
    /// caller holds the connection past the commit.
    pub(super) fn finish(self) -> Result<(), CommitError> {
        #[cfg(test)]
        if let Some(how) = self.fault.and_then(injected) {
            let end = match how {
                CommitError::Unknown => "COMMIT",
                CommitError::RolledBack => "ROLLBACK",
            };
            if self.open.get() {
                let ended = self.database.wait(self.client().batch_execute(end));
                ended.expect("ends the transaction");
            }
            self.pending.set(None);
            self.open.set(false);
            return self.ended(Err(how));
        }
        if self.aborted.get() || self.refused.get() {
            // The drop sends the ROLLBACK the server is waiting for.
            return Err(CommitError::RolledBack);
        }
        if self.pending.take().is_some() {
            // No statement was sent, so no begin was: nothing to keep.
            return Ok(());
        }
        let outcome = self.database.wait(self.client().batch_execute("COMMIT"));
        self.open.set(false);
        let outcome =
            outcome.map_err(|e| commit_failure(e.as_db_error().and_then(DbError::parsed_severity)));
        self.ended(outcome)
    }
}

/// The reading of the database's clock that a transaction's begin batch
/// ends with, in nanoseconds: `clock_timestamp()`, the time the statement
/// runs, so a write reads it after the lock its begin waits for, and two
/// writes of one tenant, which that lock puts in order, read times in the
/// same order. One reading serves the whole transaction ([`PgTx::clock`]):
/// the times it writes, and the times it judges others' rows by, so
/// servers whose host clocks differ agree on every one. The reading is
/// also the transaction's setting `vcon.clock`, which a statement reads
/// in SQL ([`CLOCK_NANOS`]): a statement that is the transaction's
/// first needs no reading of its own before it, which would cost a
/// round trip.
pub(super) const TX_CLOCK: &str = "SELECT set_config('vcon.clock', \
     ((extract(epoch FROM clock_timestamp()) * 1000000000)::bigint)::text, true)";

/// The transaction's reading of the clock ([`TX_CLOCK`]), in SQL, as
/// nanoseconds.
pub(super) const CLOCK_NANOS: &str = "current_setting('vcon.clock')::bigint";

/// The transaction's reading of the clock as the text of an audit
/// record's time: what `audit::rfc3339` writes for the same instant, in
/// UTC, whole seconds then the fraction with no trailing zero, and `Z`.
/// Since schema version 18 a record's time is that text made in Rust, the
/// text its leaf covers; a test holds the two equal, for a database's log
/// written before then. Only that live test reads it.
#[cfg(all(test, feature = "backend-tests"))]
pub(super) const CLOCK_RFC3339: &str = "(to_char(to_timestamp(div(current_setting('vcon.clock')::bigint, \
     1000000000)) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS') || CASE WHEN \
     mod(current_setting('vcon.clock')::bigint, 1000000000) = 0 THEN '' ELSE '.' || \
     rtrim(lpad(mod(current_setting('vcon.clock')::bigint, 1000000000)::text, 9, '0'), '0') \
     END || 'Z')";

/// The clock reading a begin batch answered: the value of its last row,
/// the batch's last statement being [`TX_CLOCK`]. None when the answer
/// holds no such value, and the transaction then reads its clock alone.
fn clock_reading(answers: &[tokio_postgres::SimpleQueryMessage]) -> Option<i64> {
    answers.iter().rev().find_map(|answer| match answer {
        tokio_postgres::SimpleQueryMessage::Row(row) => row.get(0)?.parse().ok(),
        _ => None,
    })
}

impl CatalogTx for PgTx<'_> {
    fn tombstoned(&mut self, uuid: Uuid) -> Result<bool, StoreError> {
        let mac = self.uuid_mac(uuid)?;
        self.exists(
            "SELECT 1 FROM vcon.tombstone WHERE tenant = $1 AND uuid_mac = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
            ],
        )
    }

    fn vcon_row(&mut self, uuid: Uuid) -> Result<Option<VconRow>, StoreError> {
        let mac = self.uuid_mac(uuid)?;
        let rows = self.query(
            "SELECT current, deleted_at FROM vcon.vcon WHERE tenant = $1 AND uuid_mac = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
            ],
        )?;
        rows.first()
            .map(|row| {
                let current: Option<Vec<u8>> = row.try_get(0).map_err(io)?;
                Ok(VconRow {
                    current: current
                        .map(|bytes| id_of(&bytes).map(VersionId))
                        .transpose()?,
                    deleted_at: row.try_get(1).map_err(io)?,
                })
            })
            .transpose()
    }

    fn version_row(&mut self, version: VersionId) -> Result<Option<VersionRow>, StoreError> {
        let rows = self.query(
            &format!(
                "SELECT v.form_sealed, v.gzip_sealed, v.size_sealed, v.wrapped_key, {PLACE}
                 FROM vcon.version v {PLACE_JOIN} WHERE v.tenant = $1 AND v.version = $2"
            ),
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
            ],
        )?;
        rows.first()
            .map(|row| {
                let (form, gzip, size) = self.row_sealed(row, version, 0)?;
                Ok(VersionRow {
                    form,
                    gzip,
                    size: u64::try_from(size).map_err(|_| StoreError::Damaged)?,
                    wrapped: row.try_get(3).map_err(io)?,
                    place: PgTx::row_place(row, 4)?,
                })
            })
            .transpose()
    }

    fn has_version(&mut self, version: VersionId, uuid: Uuid) -> Result<bool, StoreError> {
        let mac = self.uuid_mac(uuid)?;
        self.exists(
            "SELECT 1 FROM vcon.version WHERE tenant = $1 AND version = $2 AND uuid_mac = $3",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
            ],
        )
    }

    fn insert_version(&mut self, row: &NewVersion) -> Result<(), StoreError> {
        let mac = self.uuid_mac(row.uuid)?;
        let id = row.version.0;
        let form = self.seal("version", "form_sealed", &id, row.form.as_bytes())?;
        let gzip = self.seal("version", "gzip_sealed", &id, &gzip_byte(row.gzip))?;
        let size = self.seal("version", "size_sealed", &id, &size_bytes(row.size))?;
        self.execute(
            "INSERT INTO vcon.version
                 (tenant, version, uuid_mac, form_sealed, gzip_sealed, size_sealed, stored_at,
                  hidden_at, tenant_key_id, wrapped_key)
             VALUES ($1, $2, $3, $4, $5, $6, $7, NULL, $8, $9)",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&id.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
                (&form, Type::BYTEA),
                (&gzip, Type::BYTEA),
                (&size, Type::BYTEA),
                (&row.stored_at, Type::INT8),
                (&row.key.0.as_slice(), Type::BYTEA),
                (&row.wrapped, Type::BYTEA),
            ],
        )
        .map(drop)
    }

    fn insert_vcon(
        &mut self,
        uuid: Uuid,
        current: VersionId,
        stored_at: i64,
    ) -> Result<(), StoreError> {
        let mac = self.uuid_mac(uuid)?;
        let sealed = self.seal("vcon", "uuid_sealed", &mac, uuid.as_bytes())?;
        self.execute(
            "INSERT INTO vcon.vcon (tenant, uuid_mac, uuid_sealed, current, stored_at)
             VALUES ($1, $2, $3, $4, $5)",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
                (&sealed, Type::BYTEA),
                (&current.0.as_slice(), Type::BYTEA),
                (&stored_at, Type::INT8),
            ],
        )
        .map(drop)
    }

    fn set_current(&mut self, uuid: Uuid, current: VersionId) -> Result<(), StoreError> {
        let mac = self.uuid_mac(uuid)?;
        self.execute(
            "UPDATE vcon.vcon SET current = $3 WHERE tenant = $1 AND uuid_mac = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
                (&current.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(drop)
    }

    fn hide_version(&mut self, version: VersionId, at: i64) -> Result<(), StoreError> {
        self.execute(
            "UPDATE vcon.version SET hidden_at = $3 WHERE tenant = $1 AND version = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
                (&at, Type::INT8),
            ],
        )
        .map(drop)
    }

    fn mark_deleted(&mut self, uuid: Uuid, at: i64) -> Result<(), StoreError> {
        let mac = self.uuid_mac(uuid)?;
        let params: [Param<'_>; 3] = [
            (&self.tenant.0.as_slice(), Type::BYTEA),
            (&mac.as_slice(), Type::BYTEA),
            (&at, Type::INT8),
        ];
        self.execute(
            "UPDATE vcon.vcon SET current = NULL, deleted_at = $3
             WHERE tenant = $1 AND uuid_mac = $2",
            &params,
        )?;
        self.execute(
            "UPDATE vcon.version SET hidden_at = $3
             WHERE tenant = $1 AND uuid_mac = $2 AND hidden_at IS NULL",
            &params,
        )
        .map(drop)
    }

    fn wraps(&mut self, key: KeyId) -> Result<u64, StoreError> {
        let rows = self.query(
            "SELECT wraps FROM vcon.key_use WHERE tenant = $1 AND tenant_key_id = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&key.0.as_slice(), Type::BYTEA),
            ],
        )?;
        let wraps: i64 = rows
            .first()
            .map(|row| row.try_get(0).map_err(io))
            .transpose()?
            .unwrap_or(0);
        u64::try_from(wraps).map_err(io)
    }

    fn add_wrap(&mut self, key: KeyId) -> Result<(), StoreError> {
        self.execute(
            "INSERT INTO vcon.key_use (tenant, tenant_key_id, wraps) VALUES ($1, $2, 1)
             ON CONFLICT (tenant, tenant_key_id) DO UPDATE SET wraps = vcon.key_use.wraps + 1",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&key.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(drop)
    }

    /// One statement, in one round trip: the key's row is made if new, and
    /// its count raised by what is left below `limit`, at most `most`; it
    /// returns that rise. Every write of the tenant, here and on any other
    /// server, holds the tenant's lock from its begin (`begin_text`), so no
    /// other transaction changes the count between this statement's
    /// snapshot, which `old` reads, and its upsert: a second server's
    /// reservation waits for this transaction's end and then reads what it
    /// added. `old` takes no row lock: a lock on the row this statement's
    /// own upsert changes skips that row, and the whole count would then be
    /// taken for the rise.
    fn reserve_wraps(
        &mut self,
        key: KeyId,
        most: u64,
        limit: u64,
    ) -> Result<crate::backend::Reservation, StoreError> {
        let tenant = self.tenant.0.to_vec();
        let key = key.0.to_vec();
        let most = i64::try_from(most).map_err(io)?;
        let limit = i64::try_from(limit).map_err(io)?;
        let rows = self.query(
            "WITH old AS (
                 SELECT wraps FROM vcon.key_use
                 WHERE tenant = $1 AND tenant_key_id = $2
             ), new AS (
                 INSERT INTO vcon.key_use AS k (tenant, tenant_key_id, wraps)
                 VALUES ($1, $2, LEAST($3, GREATEST($4, 0)))
                 ON CONFLICT (tenant, tenant_key_id)
                 DO UPDATE SET wraps = k.wraps + LEAST($3, GREATEST($4 - k.wraps, 0))
                 RETURNING wraps
             )
             SELECT (SELECT wraps FROM new) - coalesce((SELECT wraps FROM old), 0),
                    (SELECT wraps FROM new)",
            &[
                (&tenant, Type::BYTEA),
                (&key, Type::BYTEA),
                (&most, Type::INT8),
                (&limit, Type::INT8),
            ],
        )?;
        let row = rows.first().ok_or(StoreError::Io)?;
        let granted: i64 = row.try_get(0).map_err(io)?;
        let counted: i64 = row.try_get(1).map_err(io)?;
        Ok(crate::backend::Reservation {
            granted: u64::try_from(granted).map_err(io)?,
            counted: u64::try_from(counted).map_err(io)?,
        })
    }

    /// The time is the transaction's reading of the database's clock
    /// ([`PgTx::clock`]); the process's clock, `_at`, is not read.
    fn add_pending(&mut self, version: VersionId, _at: i64) -> Result<(), StoreError> {
        let at = self.clock()?;
        self.execute(
            "INSERT INTO vcon.pending_write (tenant, version, started_at) VALUES ($1, $2, $3)",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
                (&at, Type::INT8),
            ],
        )
        .map(drop)
    }

    /// The transaction's reading of the database's clock
    /// ([`PgTx::clock`]): the host's clock, `_host`, is not read.
    fn clock_now(&mut self, _host: i64) -> Result<i64, StoreError> {
        self.clock()
    }

    fn drop_pending(&mut self, version: VersionId) -> Result<bool, StoreError> {
        self.execute(
            "DELETE FROM vcon.pending_write WHERE tenant = $1 AND version = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(|deleted| deleted > 0)
    }

    fn pending(&mut self) -> Result<Vec<(VersionId, i64)>, StoreError> {
        let rows = self.query(
            "SELECT version, started_at FROM vcon.pending_write WHERE tenant = $1
             ORDER BY version",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        rows.iter()
            .map(|row| {
                let version = VersionId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?);
                Ok((version, row.try_get(1).map_err(io)?))
            })
            .collect()
    }

    /// The database's time, as in `add_pending`.
    fn add_pending_file(&mut self, file: FileId, _at: i64) -> Result<(), StoreError> {
        let at = self.clock()?;
        self.execute(
            "INSERT INTO vcon.pending_file (tenant, file_id, started_at) VALUES ($1, $2, $3)",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&file.0.as_slice(), Type::BYTEA),
                (&at, Type::INT8),
            ],
        )
        .map(drop)
    }

    fn drop_pending_file(&mut self, file: FileId) -> Result<bool, StoreError> {
        self.execute(
            "DELETE FROM vcon.pending_file WHERE tenant = $1 AND file_id = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&file.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(|deleted| deleted > 0)
    }

    fn pending_files(&mut self) -> Result<Vec<(FileId, i64)>, StoreError> {
        let rows = self.query(
            "SELECT file_id, started_at FROM vcon.pending_file WHERE tenant = $1
             ORDER BY file_id",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        rows.iter()
            .map(|row| {
                let file = FileId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?);
                Ok((file, row.try_get(1).map_err(io)?))
            })
            .collect()
    }

    fn unpacked(&mut self) -> Result<Vec<UnpackedRow>, StoreError> {
        let rows = self.query(
            "SELECT version, stored_at, size_sealed FROM vcon.version
             WHERE tenant = $1 AND place_file IS NULL ORDER BY stored_at, version",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        rows.iter()
            .map(|row| {
                let version = VersionId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?);
                let sealed: Vec<u8> = row.try_get(2).map_err(io)?;
                let size = self.unseal("version", "size_sealed", &version.0, &sealed)?;
                Ok(UnpackedRow {
                    version,
                    stored_at: row.try_get(1).map_err(io)?,
                    size: size_of(&size)?,
                })
            })
            .collect()
    }

    fn is_unpacked(&mut self, version: VersionId) -> Result<bool, StoreError> {
        self.exists(
            "SELECT 1 FROM vcon.version
             WHERE tenant = $1 AND version = $2 AND place_file IS NULL",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
            ],
        )
    }

    fn insert_pack_file(&mut self, row: &NewPackFile) -> Result<(), StoreError> {
        self.execute(
            "INSERT INTO vcon.parquet_file (tenant, file_id, date, rows, live_rows, bytes, created_at)
             VALUES ($1, $2, $3, $4, $4, $5, $6)",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&row.file.0.as_slice(), Type::BYTEA),
                (&row.date, Type::TEXT),
                (&row.rows, Type::INT8),
                (&row.bytes, Type::INT8),
                (&row.created_at, Type::INT8),
            ],
        )
        .map(drop)
    }

    fn set_place(
        &mut self,
        version: VersionId,
        file: FileId,
        place: Place,
    ) -> Result<(), StoreError> {
        self.execute(
            "UPDATE vcon.version SET place_file = $3, place_group = $4, place_row = $5
             WHERE tenant = $1 AND version = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
                (&file.0.as_slice(), Type::BYTEA),
                (&i64::from(place.group), Type::INT8),
                (&i64::from(place.row), Type::INT8),
            ],
        )
        .map(drop)
    }

    fn pack_files(&mut self) -> Result<Vec<FileId>, StoreError> {
        let ids = self.ids(
            "SELECT file_id FROM vcon.parquet_file WHERE tenant = $1 ORDER BY file_id",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        Ok(ids.into_iter().map(FileId).collect())
    }

    fn pack_file(&mut self, file: FileId) -> Result<Option<PackFileRow>, StoreError> {
        let rows = self.query(
            "SELECT date, bytes, unnamed_at FROM vcon.parquet_file
             WHERE tenant = $1 AND file_id = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&file.0.as_slice(), Type::BYTEA),
            ],
        )?;
        rows.first()
            .map(|row| {
                let bytes: i64 = row.try_get(1).map_err(io)?;
                Ok(PackFileRow {
                    date: row.try_get(0).map_err(io)?,
                    bytes: u64::try_from(bytes).map_err(|_| StoreError::Damaged)?,
                    unnamed_at: row.try_get(2).map_err(io)?,
                })
            })
            .transpose()
    }

    fn placed_in(&mut self, file: FileId) -> Result<Vec<(VersionId, i64, Packed)>, StoreError> {
        let rows = self.query(
            &format!(
                "SELECT v.version, v.stored_at, {PLACE} FROM vcon.version v {PLACE_JOIN}
                 WHERE v.tenant = $1 AND v.place_file = $2 ORDER BY v.place_group, v.place_row"
            ),
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&file.0.as_slice(), Type::BYTEA),
            ],
        )?;
        rows.iter()
            .map(|row| {
                let version = VersionId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?);
                let packed = PgTx::row_place(row, 2)?.ok_or(StoreError::Damaged)?;
                Ok((version, row.try_get(1).map_err(io)?, packed))
            })
            .collect()
    }

    fn add_purge_pending(&mut self, file: FileId) -> Result<(), StoreError> {
        self.execute(
            "INSERT INTO vcon.purge_pending (tenant, file_id) VALUES ($1, $2)
             ON CONFLICT DO NOTHING",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&file.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(drop)
    }

    fn purge_pending(&mut self) -> Result<Vec<FileId>, StoreError> {
        let ids = self.ids(
            "SELECT file_id FROM vcon.purge_pending WHERE tenant = $1 ORDER BY file_id",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        Ok(ids.into_iter().map(FileId).collect())
    }

    fn delete_purge_pending(&mut self, file: FileId) -> Result<(), StoreError> {
        self.execute(
            "DELETE FROM vcon.purge_pending WHERE tenant = $1 AND file_id = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&file.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(drop)
    }

    fn unname_pack_file(&mut self, file: FileId, at: i64) -> Result<(), StoreError> {
        self.execute(
            "UPDATE vcon.parquet_file SET unnamed_at = $3, live_rows = 0
             WHERE tenant = $1 AND file_id = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&file.0.as_slice(), Type::BYTEA),
                (&at, Type::INT8),
            ],
        )
        .map(drop)
    }

    fn unnamed_files(&mut self) -> Result<Vec<FileId>, StoreError> {
        let ids = self.ids(
            "SELECT file_id FROM vcon.parquet_file
             WHERE tenant = $1 AND unnamed_at IS NOT NULL ORDER BY file_id",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        Ok(ids.into_iter().map(FileId).collect())
    }

    fn delete_pack_file(&mut self, file: FileId) -> Result<(), StoreError> {
        self.execute(
            "DELETE FROM vcon.parquet_file WHERE tenant = $1 AND file_id = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&file.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(drop)
    }

    fn allocate_manifest(&mut self) -> Result<i64, StoreError> {
        let rows = self.returning(
            "INSERT INTO vcon.manifest (tenant, published_at) VALUES ($1, NULL) RETURNING seq",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        rows.first().ok_or(StoreError::Io)?.try_get(0).map_err(io)
    }

    fn unpublished_manifests(&mut self) -> Result<Vec<i64>, StoreError> {
        let rows = self.query(
            "SELECT seq FROM vcon.manifest
             WHERE tenant = $1 AND published_at IS NULL ORDER BY seq",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        rows.iter().map(|row| row.try_get(0).map_err(io)).collect()
    }

    fn mark_published(&mut self, seq: i64, at: i64) -> Result<(), StoreError> {
        self.execute(
            "UPDATE vcon.manifest SET published_at = $3 WHERE tenant = $1 AND seq = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&seq, Type::INT8),
                (&at, Type::INT8),
            ],
        )
        .map(drop)
    }

    fn published_manifests(&mut self) -> Result<Vec<(i64, i64)>, StoreError> {
        let rows = self.query(
            "SELECT seq, published_at FROM vcon.manifest
             WHERE tenant = $1 AND published_at IS NOT NULL ORDER BY seq",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        rows.iter()
            .map(|row| Ok((row.try_get(0).map_err(io)?, row.try_get(1).map_err(io)?)))
            .collect()
    }

    fn delete_manifest(&mut self, seq: i64) -> Result<(), StoreError> {
        self.execute(
            "DELETE FROM vcon.manifest WHERE tenant = $1 AND seq = $2",
            &[(&self.tenant.0.as_slice(), Type::BYTEA), (&seq, Type::INT8)],
        )
        .map(drop)
    }

    fn named_files(&mut self) -> Result<Vec<(FileId, PackFileRow, i64)>, StoreError> {
        let rows = self.query(
            "SELECT file_id, date, bytes, rows FROM vcon.parquet_file
             WHERE tenant = $1 AND unnamed_at IS NULL ORDER BY date, file_id",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        rows.iter()
            .map(|row| {
                let file = FileId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?);
                let bytes: i64 = row.try_get(2).map_err(io)?;
                let info = PackFileRow {
                    date: row.try_get(1).map_err(io)?,
                    bytes: u64::try_from(bytes).map_err(|_| StoreError::Damaged)?,
                    unnamed_at: None,
                };
                Ok((file, info, row.try_get(3).map_err(io)?))
            })
            .collect()
    }

    fn live_versions(&mut self) -> Result<Vec<VersionId>, StoreError> {
        let ids = self.ids(
            "SELECT current FROM vcon.vcon
             WHERE tenant = $1 AND current IS NOT NULL AND deleted_at IS NULL ORDER BY current",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        Ok(ids.into_iter().map(VersionId).collect())
    }

    fn places(
        &mut self,
    ) -> Result<Vec<(VersionId, Result<Option<Packed>, StoreError>)>, StoreError> {
        let rows = self.query(
            &format!(
                "SELECT v.version, {PLACE} FROM vcon.version v {PLACE_JOIN}
                 WHERE v.tenant = $1 ORDER BY v.version"
            ),
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        rows.iter()
            .map(|row| {
                let version = VersionId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?);
                Ok((version, PgTx::row_place(row, 1)))
            })
            .collect()
    }

    fn count_versions(&mut self) -> Result<u64, StoreError> {
        self.count_of(
            "SELECT count(*) FROM vcon.version WHERE tenant = $1",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )
    }

    fn usage(&mut self) -> Result<Option<Usage>, StoreError> {
        let rows = self.query(
            "SELECT bytes, versions, vcons FROM vcon.tenant_usage WHERE tenant = $1",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        rows.first()
            .map(|row| {
                let count = |at: usize| -> Result<u64, StoreError> {
                    let n: i64 = row.try_get(at).map_err(io)?;
                    u64::try_from(n).map_err(|_| StoreError::Damaged)
                };
                Ok(Usage {
                    bytes: count(0)?,
                    versions: count(1)?,
                    vcons: count(2)?,
                })
            })
            .transpose()
    }

    /// The version's row and the counter's change in one statement, one
    /// round trip: the UPDATE runs in a data-changing WITH, which the
    /// database runs whether or not the INSERT reads it.
    fn insert_counted_version(
        &mut self,
        row: &NewVersion,
        change: UsageChange,
    ) -> Result<(), StoreError> {
        let mac = self.uuid_mac(row.uuid)?;
        let id = row.version.0;
        let form = self.seal("version", "form_sealed", &id, row.form.as_bytes())?;
        let gzip = self.seal("version", "gzip_sealed", &id, &gzip_byte(row.gzip))?;
        let size = self.seal("version", "size_sealed", &id, &size_bytes(row.size))?;
        self.execute(
            "WITH counted AS (
                 UPDATE vcon.tenant_usage SET bytes = bytes + $10, versions = versions + $11,
                     vcons = vcons + $12
                 WHERE tenant = $1
             )
             INSERT INTO vcon.version
                 (tenant, version, uuid_mac, form_sealed, gzip_sealed, size_sealed, stored_at,
                  hidden_at, tenant_key_id, wrapped_key)
             VALUES ($1, $2, $3, $4, $5, $6, $7, NULL, $8, $9)",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&id.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
                (&form, Type::BYTEA),
                (&gzip, Type::BYTEA),
                (&size, Type::BYTEA),
                (&row.stored_at, Type::INT8),
                (&row.key.0.as_slice(), Type::BYTEA),
                (&row.wrapped, Type::BYTEA),
                (&change.bytes, Type::INT8),
                (&change.versions, Type::INT8),
                (&change.vcons, Type::INT8),
            ],
        )
        .map(drop)
    }

    /// The DELETE answers the row's sealed size, so the purge needs no
    /// SELECT of it first.
    fn delete_version_sized(&mut self, version: VersionId) -> Result<Option<u64>, StoreError> {
        let rows = self.query(
            "DELETE FROM vcon.version WHERE tenant = $1 AND version = $2 RETURNING size_sealed",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
            ],
        )?;
        rows.first()
            .map(|row| {
                let sealed: Vec<u8> = row.try_get(0).map_err(io)?;
                let size = size_of(&self.unseal("version", "size_sealed", &version.0, &sealed)?)?;
                u64::try_from(size).map_err(|_| StoreError::Damaged)
            })
            .transpose()
    }

    fn add_usage(&mut self, change: UsageChange) -> Result<(), StoreError> {
        // No row is a tenant not counted yet: nothing to change.
        self.execute(
            "UPDATE vcon.tenant_usage SET bytes = bytes + $2, versions = versions + $3, \
             vcons = vcons + $4 WHERE tenant = $1",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&change.bytes, Type::INT8),
                (&change.versions, Type::INT8),
                (&change.vcons, Type::INT8),
            ],
        )
        .map(drop)
    }

    fn set_usage(&mut self, usage: Option<Usage>) -> Result<(), StoreError> {
        let tenant = self.tenant.0;
        let Some(usage) = usage else {
            return self
                .execute(
                    "DELETE FROM vcon.tenant_usage WHERE tenant = $1",
                    &[(&tenant.as_slice(), Type::BYTEA)],
                )
                .map(drop);
        };
        let count = |n: u64| i64::try_from(n).map_err(io);
        let (bytes, versions, vcons) = (
            count(usage.bytes)?,
            count(usage.versions)?,
            count(usage.vcons)?,
        );
        self.execute(
            "INSERT INTO vcon.tenant_usage (tenant, bytes, versions, vcons) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (tenant) DO UPDATE SET bytes = EXCLUDED.bytes, \
             versions = EXCLUDED.versions, vcons = EXCLUDED.vcons",
            &[
                (&tenant.as_slice(), Type::BYTEA),
                (&bytes, Type::INT8),
                (&versions, Type::INT8),
                (&vcons, Type::INT8),
            ],
        )
        .map(drop)
    }

    /// Each version's size is sealed, so the count reads and opens every
    /// one: one pass over the tenant's versions, made only when the
    /// counter is not there.
    fn counted_usage(&mut self) -> Result<Usage, StoreError> {
        let rows = self.query(
            "SELECT version, size_sealed FROM vcon.version WHERE tenant = $1",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        let mut bytes: u64 = 0;
        for row in &rows {
            let version = id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?;
            let sealed: Vec<u8> = row.try_get(1).map_err(io)?;
            let size = size_of(&self.unseal("version", "size_sealed", &version, &sealed)?)?;
            let size = u64::try_from(size).map_err(|_| StoreError::Damaged)?;
            bytes = bytes.checked_add(size).ok_or(StoreError::Damaged)?;
        }
        Ok(Usage {
            bytes,
            versions: u64::try_from(rows.len()).map_err(io)?,
            vcons: self.count_of(
                "SELECT count(*) FROM vcon.vcon WHERE tenant = $1",
                &[(&self.tenant.0.as_slice(), Type::BYTEA)],
            )?,
        })
    }

    fn version_size(&mut self, version: VersionId) -> Result<Option<u64>, StoreError> {
        let rows = self.query(
            "SELECT size_sealed FROM vcon.version WHERE tenant = $1 AND version = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
            ],
        )?;
        rows.first()
            .map(|row| {
                let sealed: Vec<u8> = row.try_get(0).map_err(io)?;
                let size = size_of(&self.unseal("version", "size_sealed", &version.0, &sealed)?)?;
                u64::try_from(size).map_err(|_| StoreError::Damaged)
            })
            .transpose()
    }

    fn count_packed(&mut self) -> Result<u64, StoreError> {
        self.count_of(
            "SELECT count(*) FROM vcon.version WHERE tenant = $1 AND place_file IS NOT NULL",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )
    }

    fn count_held(&mut self) -> Result<u64, StoreError> {
        self.count_of(
            "SELECT count(*) FROM vcon.vcon WHERE tenant = $1 AND hold <> 0",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )
    }

    /// Every row in one part: a scan holds up no other transaction of the
    /// tenant here.
    fn places_part(
        &mut self,
        _after: Option<i64>,
    ) -> Result<Part<(VersionId, Result<Option<Packed>, StoreError>)>, StoreError> {
        Ok(Part {
            rows: self.places()?,
            next: None,
        })
    }

    fn hidden_versions(&mut self, uuid: Uuid) -> Result<Vec<VersionId>, StoreError> {
        let mac = self.uuid_mac(uuid)?.to_vec();
        let ids = self.ids(
            "SELECT version FROM vcon.version
             WHERE tenant = $1 AND hidden_at IS NOT NULL AND uuid_mac = $2
             ORDER BY seq",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac, Type::BYTEA),
            ],
        )?;
        Ok(ids.into_iter().map(VersionId).collect())
    }

    /// Every hidden version in one part, as `places_part`.
    fn hidden_part(&mut self, _after: Option<i64>) -> Result<Part<VersionId>, StoreError> {
        let ids = self.ids(
            "SELECT version FROM vcon.version
             WHERE tenant = $1 AND hidden_at IS NOT NULL ORDER BY seq",
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        Ok(Part {
            rows: ids.into_iter().map(VersionId).collect(),
            next: None,
        })
    }

    fn hidden_row(&mut self, version: VersionId) -> Result<Option<HiddenRow>, StoreError> {
        let rows = self.query(
            &format!(
                "SELECT c.uuid_sealed, c.uuid_mac, v.stored_at, c.hold <> 0, c.deleted_at IS NOT NULL
                 FROM vcon.version v {VCON_JOIN}
                 WHERE v.tenant = $1 AND v.version = $2 AND v.hidden_at IS NOT NULL"
            ),
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
            ],
        )?;
        rows.first()
            .map(|row| {
                Ok(HiddenRow {
                    uuid: self.row_uuid(row, 0, 1)?,
                    stored_at: row.try_get(2).map_err(io)?,
                    held: row.try_get(3).map_err(io)?,
                    deleted: row.try_get(4).map_err(io)?,
                })
            })
            .transpose()
    }

    fn delete_version(&mut self, version: VersionId) -> Result<(), StoreError> {
        self.execute(
            "DELETE FROM vcon.version WHERE tenant = $1 AND version = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(drop)
    }

    fn versions_of(&mut self, uuid: Uuid) -> Result<u64, StoreError> {
        let mac = self.uuid_mac(uuid)?;
        self.count_of(
            "SELECT count(*) FROM vcon.version WHERE tenant = $1 AND uuid_mac = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
            ],
        )
    }

    fn tombstone(&mut self, uuid: Uuid, at: i64) -> Result<(), StoreError> {
        let mac = self.uuid_mac(uuid)?;
        let sealed = self.seal("tombstone", "uuid_sealed", &mac, uuid.as_bytes())?;
        self.execute(
            "DELETE FROM vcon.vcon WHERE tenant = $1 AND uuid_mac = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
            ],
        )?;
        self.execute(
            "INSERT INTO vcon.tombstone (tenant, uuid_mac, uuid_sealed, purged_at)
             VALUES ($1, $2, $3, $4)",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
                (&sealed, Type::BYTEA),
                (&at, Type::INT8),
            ],
        )
        .map(drop)
    }

    fn latest(&mut self, uuid: Uuid) -> Result<Option<VersionId>, StoreError> {
        let mac = self.uuid_mac(uuid)?;
        let ids = self.ids(
            "SELECT version FROM vcon.version WHERE tenant = $1 AND uuid_mac = $2
             ORDER BY stored_at DESC, seq DESC LIMIT 1",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
            ],
        )?;
        Ok(ids.first().copied().map(VersionId))
    }

    fn kept(&mut self, uuid: Uuid) -> Result<Vec<KeptRow>, StoreError> {
        let mac = self.uuid_mac(uuid)?;
        let rows = self.query(
            "SELECT version, stored_at, hidden_at FROM vcon.version
             WHERE tenant = $1 AND uuid_mac = $2 ORDER BY stored_at, seq",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
            ],
        )?;
        rows.iter()
            .map(|row| {
                Ok(KeptRow {
                    version: VersionId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?),
                    stored_at: row.try_get(1).map_err(io)?,
                    hidden_at: row.try_get(2).map_err(io)?,
                })
            })
            .collect()
    }

    fn unhide(&mut self, version: VersionId) -> Result<(), StoreError> {
        self.execute(
            "UPDATE vcon.version SET hidden_at = NULL WHERE tenant = $1 AND version = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(drop)
    }

    fn undelete(&mut self, uuid: Uuid, version: VersionId) -> Result<(), StoreError> {
        let mac = self.uuid_mac(uuid)?;
        self.execute(
            "UPDATE vcon.vcon SET current = $3, deleted_at = NULL
             WHERE tenant = $1 AND uuid_mac = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(drop)
    }

    fn set_hold(&mut self, uuid: Uuid, on: bool) -> Result<(), StoreError> {
        let mac = self.uuid_mac(uuid)?;
        self.execute(
            "UPDATE vcon.vcon SET hold = $3 WHERE tenant = $1 AND uuid_mac = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
                (&i64::from(on), Type::INT8),
            ],
        )
        .map(drop)
    }

    fn consent(&mut self, uuid: Uuid) -> Result<Option<Consent>, StoreError> {
        let mac = self.uuid_mac(uuid)?;
        let rows = self.query(
            "SELECT consent_sealed FROM vcon.vcon WHERE tenant = $1 AND uuid_mac = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
            ],
        )?;
        let sealed: Option<Vec<u8>> = match rows.first() {
            Some(row) => row.try_get(0).map_err(io)?,
            None => None,
        };
        sealed
            .map(|sealed| self.consent_of(&mac, &sealed))
            .transpose()
    }

    fn set_consent(&mut self, uuid: Uuid, record: &Consent) -> Result<(), StoreError> {
        let mac = self.uuid_mac(uuid)?;
        let sealed = self.seal("vcon", "consent_sealed", &mac, &record.to_json())?;
        self.execute(
            "UPDATE vcon.vcon SET consent_sealed = $3 WHERE tenant = $1 AND uuid_mac = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
                (&sealed.as_slice(), Type::BYTEA),
            ],
        )
        .map(drop)
    }

    fn live_clock(&mut self, uuid: Uuid) -> Result<Option<LiveClock>, StoreError> {
        let mac = self.uuid_mac(uuid)?;
        let rows = self.query(
            "SELECT c.hold <> 0, v.stored_at, c.renewed_at, c.stored_at
             FROM vcon.vcon c
             JOIN vcon.version v ON v.tenant = c.tenant AND v.version = c.current
             WHERE c.tenant = $1 AND c.uuid_mac = $2 AND c.deleted_at IS NULL",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
            ],
        )?;
        rows.first()
            .map(|row| {
                Ok(LiveClock {
                    uuid,
                    held: row.try_get(0).map_err(io)?,
                    stored_at: row.try_get(1).map_err(io)?,
                    renewed_at: row.try_get(2).map_err(io)?,
                    listed_at: row.try_get(3).map_err(io)?,
                })
            })
            .transpose()
    }

    fn set_renewed_at(&mut self, uuid: Uuid, at: i64) -> Result<(), StoreError> {
        let mac = self.uuid_mac(uuid)?;
        self.execute(
            "UPDATE vcon.vcon SET renewed_at = $3 WHERE tenant = $1 AND uuid_mac = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&mac.as_slice(), Type::BYTEA),
                (&at, Type::INT8),
            ],
        )
        .map(drop)
    }

    /// The order within one first store time is the uuid's HMAC, as the
    /// list's is (`page`); a cursor's uuid is found by its HMAC.
    fn expirable(
        &mut self,
        by: i64,
        after: Option<(i64, Uuid)>,
        rows: i64,
    ) -> Result<Vec<LiveClock>, StoreError> {
        // The step starts where the last one ended, by the index. The first
        // starts at the lowest place there is: no HMAC is empty.
        let (after_at, after_mac) = match after {
            Some((at, uuid)) => (at, self.uuid_mac(uuid)?.to_vec()),
            None => (i64::MIN, Vec::new()),
        };
        let found = self.query(
            "SELECT c.uuid_sealed, c.uuid_mac, c.hold <> 0, v.stored_at, c.renewed_at, c.stored_at
             FROM vcon.vcon c
             JOIN vcon.version v ON v.tenant = c.tenant AND v.version = c.current
             WHERE c.tenant = $1 AND c.deleted_at IS NULL AND c.hold = 0
               AND c.stored_at <= $2 AND v.stored_at <= $2
               AND (c.renewed_at IS NULL OR c.renewed_at <= $2)
               AND (c.stored_at, c.uuid_mac) > ($3, $4)
             ORDER BY c.stored_at, c.uuid_mac
             LIMIT $5",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&by, Type::INT8),
                (&after_at, Type::INT8),
                (&after_mac, Type::BYTEA),
                (&rows, Type::INT8),
            ],
        )?;
        found
            .iter()
            .map(|row| {
                Ok(LiveClock {
                    uuid: self.row_uuid(row, 0, 1)?,
                    held: row.try_get(2).map_err(io)?,
                    stored_at: row.try_get(3).map_err(io)?,
                    renewed_at: row.try_get(4).map_err(io)?,
                    listed_at: row.try_get(5).map_err(io)?,
                })
            })
            .collect()
    }

    /// The order within one `stored_at` is the uuid's HMAC, since the
    /// uuid itself is not in the database: it is as fixed as the local
    /// catalog's uuid order, and a cursor's uuid is found by its HMAC. The
    /// end of a time has none, and no HMAC is less than NULL.
    fn page(&mut self, query: &PageQuery) -> Result<Vec<ListedRow>, StoreError> {
        let (newest, oldest) = query.times();
        let before_at = query.before.map(Before::at);
        let before_mac = query
            .before
            .and_then(Before::uuid)
            .map(|uuid| self.uuid_mac(uuid).map(|mac| mac.to_vec()))
            .transpose()?;
        let rows = self.query(
            "SELECT c.uuid_sealed, c.uuid_mac, c.current, c.stored_at, v.stored_at,
                    CASE WHEN $7::boolean THEN c.consent_sealed END
             FROM vcon.vcon c
             LEFT JOIN vcon.version v ON v.tenant = c.tenant AND v.version = c.current
             WHERE c.tenant = $1 AND c.current IS NOT NULL
               AND c.stored_at <= $2 AND c.stored_at >= $3
               AND ($4::bigint IS NULL OR c.stored_at < $4 OR c.uuid_mac < $5)
             ORDER BY c.stored_at DESC, c.uuid_mac DESC
             LIMIT $6",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&newest, Type::INT8),
                (&oldest, Type::INT8),
                (&before_at, Type::INT8),
                (&before_mac, Type::BYTEA),
                (&query.rows, Type::INT8),
                (&query.consented, Type::BOOL),
            ],
        )?;
        rows.iter()
            .map(|row| {
                let sealed: Option<Vec<u8>> = row.try_get(5).map_err(io)?;
                Ok(ListedRow {
                    uuid: self.row_uuid(row, 0, 1)?,
                    version: VersionId(id_of(&row.try_get::<_, Vec<u8>>(2).map_err(io)?)?),
                    stored_at: row.try_get(3).map_err(io)?,
                    updated_at: row.try_get(4).map_err(io)?,
                    consent: sealed
                        .map(|sealed| {
                            let mac: Vec<u8> = row.try_get(1).map_err(io)?;
                            self.consent_of(&mac, &sealed).map(Box::new)
                        })
                        .transpose()?,
                })
            })
            .collect()
    }

    fn wrapped_under(&mut self, key: KeyId, limit: usize) -> Result<Vec<WrappedRow>, StoreError> {
        let limit = i64::try_from(limit).map_err(io)?;
        let rows = self.query(
            &format!(
                "SELECT v.version, c.uuid_sealed, c.uuid_mac, v.wrapped_key
                 FROM vcon.version v {VCON_JOIN}
                 WHERE v.tenant = $1 AND v.tenant_key_id = $2 ORDER BY v.version LIMIT $3"
            ),
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&key.0.as_slice(), Type::BYTEA),
                (&limit, Type::INT8),
            ],
        )?;
        rows.iter()
            .map(|row| {
                Ok(WrappedRow {
                    version: VersionId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?),
                    uuid: self.row_uuid(row, 1, 2)?,
                    wrapped: row.try_get(3).map_err(io)?,
                })
            })
            .collect()
    }

    fn set_wrapped(
        &mut self,
        version: VersionId,
        key: KeyId,
        wrapped: &[u8],
    ) -> Result<(), StoreError> {
        self.execute(
            "UPDATE vcon.version SET wrapped_key = $3, tenant_key_id = $4
             WHERE tenant = $1 AND version = $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&version.0.as_slice(), Type::BYTEA),
                (&wrapped, Type::BYTEA),
                (&key.0.as_slice(), Type::BYTEA),
            ],
        )
        .map(drop)
    }

    fn count_not_under(&mut self, key: KeyId) -> Result<u64, StoreError> {
        self.count_of(
            "SELECT count(*) FROM vcon.version WHERE tenant = $1 AND tenant_key_id <> $2",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&key.0.as_slice(), Type::BYTEA),
            ],
        )
    }

    fn examined(&mut self) -> Result<Vec<ExaminedRow>, StoreError> {
        let rows = self.query(
            &format!(
                "SELECT v.version, c.uuid_sealed, c.uuid_mac, v.stored_at, v.hidden_at, c.hold <> 0
                 FROM vcon.version v {VCON_JOIN} WHERE v.tenant = $1 ORDER BY v.version"
            ),
            &[(&self.tenant.0.as_slice(), Type::BYTEA)],
        )?;
        rows.iter()
            .map(|row| {
                Ok(ExaminedRow {
                    version: VersionId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?),
                    uuid: self.row_uuid(row, 1, 2)?,
                    stored_at: row.try_get(3).map_err(io)?,
                    hidden_at: row.try_get(4).map_err(io)?,
                    held: row.try_get(5).map_err(io)?,
                })
            })
            .collect()
    }

    fn exported(
        &mut self,
        since: Option<i64>,
        until: Option<i64>,
    ) -> Result<Vec<ExportedRow>, StoreError> {
        let tenant = self.tenant;
        self.exported_rows(
            "($2::bigint IS NULL OR v.stored_at >= $2)
                   AND ($3::bigint IS NULL OR v.stored_at < $3)",
            "",
            &[
                (&tenant.0.as_slice(), Type::BYTEA),
                (&since, Type::INT8),
                (&until, Type::INT8),
            ],
        )
    }

    fn exported_after(
        &mut self,
        after: Option<(i64, VersionId)>,
        rows: u32,
    ) -> Result<Vec<ExportedRow>, StoreError> {
        let tenant = self.tenant;
        let rows = i64::from(rows);
        match after {
            None => self.exported_rows(
                "TRUE",
                "LIMIT $2",
                &[(&tenant.0.as_slice(), Type::BYTEA), (&rows, Type::INT8)],
            ),
            Some((at, version)) => self.exported_rows(
                "(v.stored_at, v.version) > ($2, $3)",
                "LIMIT $4",
                &[
                    (&tenant.0.as_slice(), Type::BYTEA),
                    (&at, Type::INT8),
                    (&version.0.as_slice(), Type::BYTEA),
                    (&rows, Type::INT8),
                ],
            ),
        }
    }

    fn purge_times(&mut self) -> Result<Vec<String>, StoreError> {
        let rows = self.query(
            "SELECT at FROM vcon.audit WHERE tenant = $1 AND action = $2 AND status = 200",
            &[
                (&self.tenant.0.as_slice(), Type::BYTEA),
                (&Action::Purge.as_str(), Type::TEXT),
            ],
        )?;
        rows.iter().map(|row| row.try_get(0).map_err(io)).collect()
    }

    fn begin_part(&mut self) -> Result<(), StoreError> {
        self.batch("SAVEPOINT part")
    }

    fn release_part(&mut self) -> Result<(), StoreError> {
        self.batch("RELEASE SAVEPOINT part")
    }

    /// Back to where the part began. It also ends the abort a failed
    /// write of the part left, so the transaction goes on.
    fn rollback_part(&mut self) -> Result<(), StoreError> {
        let outcome = self.trip(
            self.client()
                .batch_execute("ROLLBACK TO SAVEPOINT part; RELEASE SAVEPOINT part"),
        );
        match outcome {
            Ok(()) => {
                self.aborted.set(false);
                Ok(())
            }
            Err(e) => {
                self.aborted.set(true);
                self.failed(&e);
                Err(StoreError::Io)
            }
        }
    }

    fn record_with(
        &mut self,
        entry: &Entry,
        detail: audit::chain::Detail<'_>,
        now: OffsetDateTime,
    ) -> Result<(), AuditError> {
        PgTx::record_with(self, entry, detail, now)
    }

    fn count(&mut self, entry: &Entry, now: OffsetDateTime) -> Result<(), AuditError> {
        self.count_record(entry, now, 1)
    }

    fn count_many(
        &mut self,
        entry: &Entry,
        now: OffsetDateTime,
        times: u64,
    ) -> Result<(), AuditError> {
        self.count_record(entry, now, times)
    }

    /// Not looked: the checkpoint itself finds the open ones.
    fn look_for_open_count(&mut self, from: u64) -> Result<Looked, AuditError> {
        Ok(Looked::Open(from))
    }

    fn checkpoint(
        &mut self,
        job: &audit::tree::Job,
        now: OffsetDateTime,
    ) -> Result<audit::tree::Outcome, AuditError> {
        self.tree_checkpoint(job, now)
    }

    fn newest_checkpoint(&mut self) -> Result<Option<(u64, audit::chain::Hash)>, AuditError> {
        self.tree_newest()
    }

    fn checkpoint_hash_at(&mut self, n: u64) -> Result<Option<audit::chain::Hash>, AuditError> {
        self.tree_hash_at(n)
    }

    fn checkpoints(&mut self, after: u64) -> Result<Vec<audit::tree::Stored>, AuditError> {
        self.tree_checkpoints(after)
    }

    fn checkpoint_keys(&mut self) -> Result<Vec<audit::tree::PublicKey>, AuditError> {
        self.tree_keys()
    }

    fn audit_lines(
        &mut self,
        after: i64,
        limit: Option<u32>,
        out: &mut dyn Write,
    ) -> Result<(), AuditError> {
        PgTx::audit_lines(self, after, limit.map(i64::from), out)
    }

    fn commit(self: Box<Self>) -> Result<(), CommitError> {
        self.finish()
    }
}

impl PgTx<'_> {
    /// The kept versions that `which` takes, in the order they were stored.
    /// `$1` is the tenant.
    fn exported_rows(
        &self,
        which: &str,
        limit: &str,
        values: &[Param<'_>],
    ) -> Result<Vec<ExportedRow>, StoreError> {
        let rows = self.query(
            &format!(
                "SELECT v.version, c.uuid_sealed, c.uuid_mac, v.form_sealed, v.gzip_sealed,
                        v.size_sealed, v.stored_at,
                        c.current IS NOT DISTINCT FROM v.version AND c.deleted_at IS NULL,
                        v.wrapped_key, {PLACE}
                 FROM vcon.version v {VCON_JOIN} {PLACE_JOIN}
                 WHERE v.tenant = $1 AND {which}
                 ORDER BY v.stored_at, v.version {limit}"
            ),
            values,
        )?;
        rows.iter()
            .map(|row| {
                let version = VersionId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?);
                let (form, gzip, size) = self.row_sealed(row, version, 3)?;
                Ok(ExportedRow {
                    version,
                    uuid: self.row_uuid(row, 1, 2)?,
                    form,
                    gzip,
                    size,
                    stored_at: row.try_get(6).map_err(io)?,
                    live: row.try_get(7).map_err(io)?,
                    wrapped: row.try_get(8).map_err(io)?,
                    place: PgTx::row_place(row, 9)?,
                })
            })
            .collect()
    }

    /// A commit's outcome, on its way to the caller: after an unknown one
    /// the connection's state is not known either, so it is closed and
    /// not kept.
    fn ended(&self, outcome: Result<(), CommitError>) -> Result<(), CommitError> {
        if outcome == Err(CommitError::Unknown) {
            self.broken.set(true);
        }
        outcome
    }
}

/// In tests, the commit fault set for this commit, if any, as the local
/// catalog's: Unknown commits and reports failure; RolledBack rolls back.
#[cfg(test)]
fn injected(fault: &Fault) -> Option<CommitError> {
    let mut fault = fault.lock().expect("fault");
    match *fault {
        Some((1, how)) => {
            *fault = None;
            Some(how)
        }
        Some((nth, how)) => {
            *fault = Some((nth - 1, how));
            None
        }
        None => None,
    }
}
