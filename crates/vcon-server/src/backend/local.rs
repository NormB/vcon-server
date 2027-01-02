// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The local backend: a tenant's catalog is a SQLCipher file,
//! `catalog.sqlite`, and its objects are files in `objects/`, each written
//! to a temporary name, synced, renamed to its version id and its directory
//! synced.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use rusqlite::{Connection, OptionalExtension, params};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    Before, Catalog, CatalogTx, Checkpointed, CommitError, ExaminedRow, ExportedRow, HiddenRow,
    Job, KeptRow, KeyRow, ListedRow, LiveClock, Looked, MembershipRow, NewPackFile, NewVersion,
    ObjectError, ObjectPlace, Objects, PART_ROWS, PackFileRow, Packed, PageQuery, Part, Registry,
    RegistryTx, SessionRow, Stamp, TenantRow, TenantSpace, Under, UnpackedRow, UsageChange,
    UserRow, VconRow, VersionRow, WrappedKek, WrappedRow, kek_of,
};
use crate::audit::{self, Action, Actor, AuditError, Entry, Log};
use crate::catalog::{self, Cached};
use crate::clock::{Clock, nanos};
use crate::consent::Consent;
use crate::envelope::{self, Key};
use crate::fs::Fs;
use crate::holds::{Class, HOLDS, Hold, Holds, Turn, Turned};
use crate::ids::{FileId, KeyId, TenantId, UserId, VersionId};
use crate::limits::Usage;
use crate::lock_rank::{self, Rank, Ranked};
use crate::store::{OpenError, Store, StoreError};
use crate::tenants::{OpenStep, RegistryError, TenantError};

mod durable;

/// Refuses the catalog at `path` when changes to it are still in its WAL:
/// its one file, taken alone, would lack them.
pub(crate) fn settled(path: &Path) -> std::io::Result<()> {
    catalog::settled(path).map_err(std::io::Error::other)
}

/// The size of the catalog at `path` with its WAL. A file that cannot be
/// read counts nothing: copying it reports why.
pub(crate) fn file_sizes(path: &Path) -> u64 {
    [path.to_owned(), catalog::sibling(path, "-wal")]
        .iter()
        .filter_map(|file| std::fs::metadata(file).ok())
        .map(|file| file.len())
        .sum()
}

/// The connection tests reach the local catalogs through.
#[cfg(test)]
pub(crate) type LocalConn = Connection;

/// The tables of a tenant's catalog, besides its audit log. A key column
/// says NOT NULL because SQLite lets a PRIMARY KEY other than an INTEGER
/// one hold NULL.
pub(crate) const TABLES: &str = "
CREATE TABLE vcon (
    uuid BLOB PRIMARY KEY NOT NULL,
    current BLOB,
    deleted_at INTEGER,
    hold INTEGER NOT NULL DEFAULT 0,
    stored_at INTEGER NOT NULL DEFAULT 0
, consent TEXT, renewed_at INTEGER);
CREATE INDEX vcon_listed ON vcon (stored_at, uuid);
CREATE TABLE version (
    version BLOB PRIMARY KEY NOT NULL,
    uuid BLOB NOT NULL,
    form TEXT NOT NULL,
    gzip INTEGER NOT NULL,
    size INTEGER NOT NULL,
    stored_at INTEGER NOT NULL,
    hidden_at INTEGER,
    tenant_key_id BLOB NOT NULL,
    wrapped_key BLOB NOT NULL,
    place_file BLOB,
    place_group INTEGER,
    place_row INTEGER
);
CREATE INDEX version_uuid ON version (uuid);
CREATE TABLE tombstone (
    uuid BLOB PRIMARY KEY NOT NULL,
    purged_at INTEGER NOT NULL
);
CREATE TABLE key_use (
    tenant_key_id BLOB PRIMARY KEY NOT NULL,
    wraps INTEGER NOT NULL
);
";

/// The pending rows of the writes under way (store/pending.rs): a table of
/// the connection's own, in memory (`temp_store = MEMORY`) and never in
/// the file, so the catalog's schema and version stay as they are. A data
/// directory is written by one process, which holds its lock, so every
/// write under way is one of this process's, on this connection; a row
/// goes with the process, as its write does. The pack files under way
/// are kept the same way.
const PENDING_WRITES: &str = "
CREATE TEMP TABLE pending_write (
    version BLOB PRIMARY KEY NOT NULL,
    started_at INTEGER NOT NULL
);
CREATE TEMP TABLE pending_file (
    file_id BLOB PRIMARY KEY NOT NULL,
    started_at INTEGER NOT NULL
);
";

/// The creating rows of the tenant creates under way (store/pending.rs):
/// a table of the registry connection's own, kept out of server.sqlite as
/// `pending_write` is kept out of a catalog, and for the same reason: a
/// data directory is written by one process, so every create under way is
/// one of this process's.
const PENDING_TENANTS: &str = "
CREATE TEMP TABLE pending_tenant (
    id BLOB PRIMARY KEY NOT NULL,
    started_at INTEGER NOT NULL
);
";

/// How long a checkpoint waits before it tries again while a reader still
/// holds the WAL.
const CHECKPOINT_RETRY: std::time::Duration = std::time::Duration::from_millis(10);

/// What the checkpoint after a purge does after a try, `waited` after its
/// first: `Done` when the WAL let it through; when a reader held the WAL
/// (`busy`), `Stopped` once `stopping` answers true, else `Busy` once
/// `waited` reaches `patience`, else None, to try again. `stopping` is
/// asked only after a busy try, so the first try is always made and a
/// checkpoint made is never reported stopped.
pub(crate) fn after_try(
    busy: bool,
    stopping: &dyn Fn() -> bool,
    waited: std::time::Duration,
    patience: std::time::Duration,
) -> Option<Checkpointed> {
    if !busy {
        Some(Checkpointed::Done)
    } else if stopping() {
        Some(Checkpointed::Stopped)
    } else if waited >= patience {
        Some(Checkpointed::Busy)
    } else {
        None
    }
}

/// How a tenant catalog's commits are made durable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Durability {
    /// The process that writes the data directory: a server, or a command
    /// that runs alone. The connection runs with `synchronous = NORMAL`; a
    /// commit lets the connection go once its frames are in the WAL and
    /// returns after one fdatasync of the WAL covers it (a group sync), and
    /// a transaction that only read waits until every commit it may have
    /// seen is durable (durable.rs).
    Group,
    /// A command beside a server. Its own commits sync inside COMMIT
    /// (`synchronous = FULL`), so the server never sees one of them before
    /// it is durable; and since it can read the server's commits before
    /// the server has synced them, which it cannot count, each of its
    /// transactions syncs the WAL at its end, before anything is answered.
    Beside,
}

/// The durability of a tenant catalog the tenant space opens, whatever
/// holds its objects: an open that runs start-up recovery is the process
/// that writes the data directory (`Group`); one without is a command
/// beside a server (`Beside`).
fn durability_of(recover: Option<crate::store::pending::Writers>) -> Durability {
    match recover {
        Some(_) => Durability::Group,
        None => Durability::Beside,
    }
}

/// A tenant catalog in a SQLCipher file.
pub struct LocalCatalog {
    /// Taken before `conn`, by every holder: a wait for it can end.
    turn: Turn,
    conn: Mutex<Connection>,
    /// The tenant's log, which every leaf of its audit records names.
    log: Log,
    catalog_key: Key,
    durable: durable::Durable,
    durability: Durability,
    holds: &'static Holds,
    #[cfg(test)]
    fault: Mutex<Option<(usize, CommitError)>>,
    #[cfg(test)]
    checkpoint_wait: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

impl LocalCatalog {
    /// Opens the catalog at `path` under `catalog_key`, making it if new,
    /// and opens its WAL for the syncs `durability` makes, through `fs`.
    /// Its audit records are appended to `log`, the tenant's.
    #[cfg(test)]
    pub fn open(
        path: &Path,
        catalog_key: Key,
        fs: &dyn Fs,
        durability: Durability,
        log: Log,
    ) -> Result<LocalCatalog, catalog::CatalogError> {
        LocalCatalog::open_as(
            path,
            catalog_key,
            fs,
            durability,
            log,
            catalog::Upgrade::Migrate,
        )
    }

    /// Opens the catalog as `open` does, with a catalog of an older schema
    /// migrated or refused as `upgrade` says.
    pub(crate) fn open_as(
        path: &Path,
        catalog_key: Key,
        fs: &dyn Fs,
        durability: Durability,
        log: Log,
        upgrade: catalog::Upgrade,
    ) -> Result<LocalCatalog, catalog::CatalogError> {
        let schema = format!(
            "{TABLES}{}{}{}",
            catalog::PACK_TABLES,
            catalog::TENANT_USAGE,
            audit::SCHEMA
        );
        let conn = catalog::open_as(path, &catalog_key, &schema, upgrade)?;
        conn.execute_batch(PENDING_WRITES)?;
        if durability == Durability::Group {
            conn.pragma_update(None, "synchronous", "NORMAL")?;
        }
        // The WAL exists once the connection has read the file in WAL mode
        // (catalog::open reads its schema version). It is opened here, once,
        // so the handle sees every writeback error from now on; synced, so
        // commits an earlier process left unsynced (a process that crashed)
        // are durable before anything here answers from them; and the
        // directory synced, so the file's entry is too.
        let wal = fs
            .open_for_sync(&catalog::sibling(path, "-wal"))
            .and_then(|wal| wal.sync_data().map(|()| wal))
            .and_then(|wal| {
                fs.sync_dir(path.parent().unwrap_or(Path::new(".")))
                    .map(|()| wal)
            })
            .map_err(catalog::CatalogError::Io)?;
        Ok(LocalCatalog {
            turn: Turn::default(),
            conn: Mutex::new(conn),
            log,
            catalog_key,
            durable: durable::Durable::new(wal),
            durability,
            holds: &HOLDS,
            #[cfg(test)]
            fault: Mutex::new(None),
            #[cfg(test)]
            checkpoint_wait: Mutex::new(None),
        })
    }

    /// The connection, held as a catalog transaction is (lock_rank.rs) and
    /// timed as `class` (holds.rs).
    /// Busy when a request's wait for it ran out.
    fn conn(&self, class: Class) -> Result<Connected<'_>, StoreError> {
        let held = lock_rank::take(Rank::Catalog);
        let asked = Instant::now();
        let turn = self.turn.take().ok_or(StoreError::Busy)?;
        let conn = Ranked::new(held, hold(&self.conn).map_err(io)?);
        Ok(Connected {
            conn,
            _turn: turn,
            hold: self.holds.got(class, asked),
        })
    }

    fn begin(&self, how: &str, class: Class) -> Result<Box<dyn CatalogTx + '_>, StoreError> {
        let conn = self.conn(class)?;
        self.durable.check().map_err(io)?;
        conn.cached_run(how, []).map_err(io)?;
        Ok(Box::new(LocalTx {
            conn: Held::On(conn),
            log: self.log,
            durable: &self.durable,
            durability: self.durability,
            open: true,
            #[cfg(test)]
            fault: &self.fault,
        }))
    }
}

/// A tenant's connection while it is held. The fields drop in this order:
/// the connection is let go before a long hold is logged.
struct Connected<'a> {
    conn: Ranked<MutexGuard<'a, Connection>>,
    _turn: Turned<'a>,
    hold: Hold,
}

impl std::ops::Deref for Connected<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.conn
    }
}

/// A transaction's hold on the tenant's connection, let go before the
/// transaction waits for a sync.
enum Held<'a> {
    On(Connected<'a>),
    Gone,
}

impl std::ops::Deref for Held<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Held::On(conn) => conn,
            Held::Gone => unreachable!("a transaction uses its connection only until it ends"),
        }
    }
}

impl Catalog for LocalCatalog {
    fn immediate(&self) -> Result<Box<dyn CatalogTx + '_>, StoreError> {
        self.begin("BEGIN IMMEDIATE", Class::Write)
    }

    fn snapshot(&self) -> Result<Box<dyn CatalogTx + '_>, StoreError> {
        self.begin("BEGIN DEFERRED", Class::Read)
    }

    fn recover(&self) -> Result<(), StoreError> {
        let busy: i64 = self
            .conn(Class::WalCheckpoint)?
            .cached_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
            .map_err(io)?;
        if busy != 0 {
            return Err(StoreError::Io);
        }
        Ok(())
    }

    /// Checkpoints the WAL with truncation, trying again while a reader
    /// holds it. Each try asks without waiting, so the wait for a reader
    /// happens here, between tries, with the catalog free to other callers,
    /// not inside SQLite with the catalog locked. After each busy try the
    /// wait ends as `after_try` says: on a stop, or once it has lasted
    /// `patience`, so a reader that never lets go (a long read, a backup,
    /// a stuck client) holds up neither the purge nor a shutdown.
    fn after_purge(
        &self,
        stopping: &dyn Fn() -> bool,
        patience: std::time::Duration,
    ) -> Result<Checkpointed, StoreError> {
        let began = std::time::Instant::now();
        loop {
            let busy: i64 = {
                let conn = self.conn(Class::WalCheckpoint)?;
                conn.busy_timeout(std::time::Duration::ZERO).map_err(io)?;
                let busy = conn.cached_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0));
                conn.busy_timeout(catalog::BUSY_TIMEOUT).map_err(io)?;
                busy.map_err(io)?
            };
            if let Some(outcome) = after_try(busy != 0, stopping, began.elapsed(), patience) {
                return Ok(outcome);
            }
            #[cfg(test)]
            if let Some(busy) = &*self.checkpoint_wait.lock().expect("hook") {
                let _ = busy.send(());
            }
            std::thread::sleep(CHECKPOINT_RETRY);
        }
    }

    /// The copy holds only what is durable: with `Group`, every commit
    /// written is synced before the copy is made (no commit can start while
    /// the connection is held); with `Beside`, the WAL is synced after the
    /// copy is made, before it is returned.
    #[cfg(feature = "postgres")]
    fn moved_rows(&self) -> Result<crate::backend::moving::TenantRows, StoreError> {
        let conn = self.conn(Class::Copy)?;
        crate::backend::moving::local_tenant(&conn).map_err(io)
    }

    fn backup_into(&self, to: &Path) -> Result<(), StoreError> {
        let conn = self.conn(Class::Copy)?;
        if self.durability == Durability::Group {
            self.durable.wait(self.durable.seen()).map_err(io)?;
        }
        catalog::backup(&conn, to, &self.catalog_key).map_err(io)?;
        if self.durability == Durability::Beside {
            self.durable.sync_seen(data_version(&conn)).map_err(io)?;
        }
        Ok(())
    }

    fn copied_versions(
        &self,
        copy: &Path,
        after: Option<VersionId>,
        most: usize,
    ) -> Result<Vec<(VersionId, Option<Packed>)>, StoreError> {
        let copy = catalog::open(copy, &self.catalog_key, "").map_err(io)?;
        let mut rows = copy
            .prepare_cached(&format!(
                "SELECT v.version, {PLACE} FROM version v {PLACE_JOIN}
                 WHERE v.version > CAST(?1 AS BLOB) ORDER BY v.version LIMIT ?2"
            ))
            .map_err(io)?;
        // Every id is after the empty one.
        let after = after.map_or(Vec::new(), |version| version.0.to_vec());
        rows.query_map(params![after, most as i64], |r| {
            Ok((VersionId(r.get(0)?), raw_place(r, 1)?))
        })
        .map_err(io)?
        .map(|row| {
            let (version, place) = row.map_err(io)?;
            Ok((version, packed(place)?))
        })
        .collect()
    }

    fn unpack_copy(&self, copy: &Path) -> Result<(), StoreError> {
        let copy = catalog::open(copy, &self.catalog_key, "").map_err(io)?;
        copy.execute_batch(
            "BEGIN IMMEDIATE;
             UPDATE version SET place_file = NULL, place_group = NULL, place_row = NULL;
             DELETE FROM parquet_file;
             DELETE FROM purge_pending;
             DELETE FROM manifest;
             COMMIT;",
        )
        .map_err(io)
    }

    /// Writes nothing that is not durable: with `Group`, every commit
    /// written is synced first (none can start while the connection is
    /// held); with `Beside`, a read transaction fixes what is read, the WAL
    /// is synced, and only then are the records written out.
    fn export(&self, after: i64, out: &mut dyn Write) -> Result<(), AuditError> {
        let conn = self
            .conn(Class::Copy)
            .map_err(|e| AuditError::Database(format!("the catalog: {e:?}")))?;
        let poisoned = |_| AuditError::Sqlite(not_durable());
        match self.durability {
            Durability::Group => {
                self.durable.wait(self.durable.seen()).map_err(poisoned)?;
                audit::export(&conn, Some(after), out)
            }
            Durability::Beside => {
                conn.execute_batch("BEGIN DEFERRED")?;
                let exported = (|| {
                    let _: i64 =
                        conn.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
                    self.durable
                        .sync_seen(data_version(&conn))
                        .map_err(poisoned)?;
                    audit::export(&conn, Some(after), out)
                })();
                let _ = conn.execute_batch("ROLLBACK");
                exported
            }
        }
    }

    /// With `Group`: holding the connection (no commit can begin), waits
    /// until a sync covers every commit written, which is no wait when
    /// each has returned; Io once any sync failed. With `Beside`, whose
    /// own commits sync inside COMMIT and whose reads synced at their end:
    /// Io once a sync failed.
    fn close(&self) -> Result<(), StoreError> {
        let _conn = self.conn(Class::Read)?;
        match self.durability {
            Durability::Group => self.durable.wait(self.durable.seen()).map_err(io),
            Durability::Beside => self.durable.check().map_err(io),
        }
    }

    #[cfg(test)]
    fn fail_commit(&self, nth: usize, how: CommitError) {
        *self.fault.lock().expect("fault") = Some((nth, how));
    }

    #[cfg(test)]
    fn on_checkpoint_wait(&self, busy: std::sync::mpsc::Sender<()>) {
        *self.checkpoint_wait.lock().expect("hook") = Some(busy);
    }

    #[cfg(test)]
    fn time_in(&mut self, holds: &'static Holds) {
        self.holds = holds;
    }

    #[cfg(test)]
    fn local_conn(&self) -> MutexGuard<'_, Connection> {
        hold(&self.conn).expect("the catalog's connection")
    }

    #[cfg(test)]
    fn await_sync_waiters(&self, n: usize) {
        self.durable.await_waiting(n);
    }

    #[cfg(test)]
    fn sync_waiters(&self) -> usize {
        self.durable.waiting()
    }
}

/// A transaction on a local catalog, begun with `BEGIN`, and rolled back
/// when dropped without a commit.
struct LocalTx<'a> {
    conn: Held<'a>,
    /// The log the transaction's records are appended to.
    log: Log,
    durable: &'a durable::Durable,
    durability: Durability,
    open: bool,
    #[cfg(test)]
    fault: &'a Mutex<Option<(usize, CommitError)>>,
}

impl Drop for LocalTx<'_> {
    fn drop(&mut self) {
        // A failed wait cannot be reported here; the catalog is poisoned,
        // so every later transaction fails (CatalogTx::end).
        let _ = self.finish();
    }
}

impl LocalTx<'_> {
    /// Ends the transaction if it is not ended: rolls back what is open,
    /// lets the connection go, then waits until every commit it may have
    /// seen is durable.
    fn finish(&mut self) -> Result<(), durable::Poisoned> {
        if matches!(self.conn, Held::Gone) {
            return Ok(());
        }
        if self.open && !self.conn.is_autocommit() {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        match self.durability {
            Durability::Group => {
                let seen = self.durable.seen();
                self.conn = Held::Gone;
                self.durable.wait(seen)
            }
            Durability::Beside => {
                let version = data_version(&self.conn);
                self.conn = Held::Gone;
                self.durable.sync_seen(version)
            }
        }
    }
}

/// Locks a catalog's or server.sqlite's connection. A thread that panicked
/// holding it left the lock poisoned, and maybe a transaction open (a
/// LocalTx rolls back as it is dropped, but that ROLLBACK's error is not
/// seen). Such a connection is used again only once SQLite says it is in
/// no transaction, after a ROLLBACK if it was in one: what the panicked
/// thread did is then undone, and every later caller begins from a
/// committed state, as on a connection just opened. Until then each caller
/// gets an error, and the next one tries again. The lock guards nothing
/// but the connection, so no other state is left half changed.
fn hold(conn: &Mutex<Connection>) -> rusqlite::Result<MutexGuard<'_, Connection>> {
    let held = match conn.lock() {
        Ok(held) => return Ok(held),
        Err(poisoned) => poisoned.into_inner(),
    };
    if !held.is_autocommit() {
        held.execute_batch("ROLLBACK")?;
    }
    if !held.is_autocommit() {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
            Some("a transaction is still open after ROLLBACK".to_owned()),
        ));
    }
    conn.clear_poison();
    Ok(held)
}

/// The error of a catalog whose WAL could not be synced (durable.rs).
fn not_durable() -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
        Some("the catalog's WAL could not be synced".to_owned()),
    )
}

/// SQLite's data_version of the file as `conn` sees it: it changes when
/// another connection commits. None if it cannot be read.
fn data_version(conn: &Connection) -> Option<i64> {
    conn.cached_row("PRAGMA data_version", [], |r| r.get(0))
        .ok()
}

impl LocalTx<'_> {
    fn count_of(&self, sql: &str, args: impl rusqlite::Params) -> Result<u64, StoreError> {
        let n: i64 = self.conn.cached_row(sql, args, |r| r.get(0)).map_err(io)?;
        u64::try_from(n).map_err(io)
    }

    fn exists(&self, sql: &str, args: impl rusqlite::Params) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .cached_row(sql, args, |_| Ok(()))
            .optional()
            .map_err(io)?
            .is_some())
    }

    /// The file ids `sql` selects, in its order.
    fn file_ids(&self, sql: &str) -> Result<Vec<FileId>, StoreError> {
        let mut rows = self.conn.prepare_cached(sql).map_err(io)?;
        rows.query_map([], |r| r.get::<_, [u8; 16]>(0))
            .map_err(io)?
            .map(|row| row.map(FileId).map_err(io))
            .collect()
    }

    fn versions(
        &self,
        sql: &str,
        args: impl rusqlite::Params,
    ) -> Result<Vec<VersionId>, StoreError> {
        let mut rows = self.conn.prepare_cached(sql).map_err(io)?;
        rows.query_map(args, |r| r.get::<_, [u8; 16]>(0))
            .map_err(io)?
            .map(|row| row.map(VersionId).map_err(io))
            .collect()
    }
}

impl CatalogTx for LocalTx<'_> {
    fn tombstoned(&mut self, uuid: Uuid) -> Result<bool, StoreError> {
        self.exists("SELECT 1 FROM tombstone WHERE uuid = ?1", [uuid.as_bytes()])
    }

    fn vcon_row(&mut self, uuid: Uuid) -> Result<Option<VconRow>, StoreError> {
        let row: Option<(Option<[u8; 16]>, Option<i64>)> = self
            .conn
            .cached_row(
                "SELECT current, deleted_at FROM vcon WHERE uuid = ?1",
                [uuid.as_bytes()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(io)?;
        Ok(row.map(|(current, deleted_at)| VconRow {
            current: current.map(VersionId),
            deleted_at,
        }))
    }

    fn version_row(&mut self, version: VersionId) -> Result<Option<VersionRow>, StoreError> {
        let row: Option<(String, bool, i64, Vec<u8>, RawPlace)> = self
            .conn
            .cached_row(
                // CAST: a bare `?1` here, with the join, makes SQLite mark the
                // statement to be prepared again when the value changes, and
                // the kept statement is then parsed on every read.
                &format!(
                    "SELECT v.form, v.gzip, v.size, v.wrapped_key, {PLACE}
                     FROM version v {PLACE_JOIN}
                     WHERE v.version = CAST(?1 AS BLOB)"
                ),
                [version.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, raw_place(r, 4)?)),
            )
            .optional()
            .map_err(io)?;
        row.map(|(form, gzip, size, wrapped, place)| {
            Ok(VersionRow {
                form,
                gzip,
                size: u64::try_from(size).map_err(|_| StoreError::Damaged)?,
                wrapped,
                place: packed(place)?,
            })
        })
        .transpose()
    }

    fn has_version(&mut self, version: VersionId, uuid: Uuid) -> Result<bool, StoreError> {
        self.exists(
            "SELECT 1 FROM version WHERE version = ?1 AND uuid = ?2",
            (version.0, uuid.as_bytes()),
        )
    }

    fn insert_version(&mut self, row: &NewVersion) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "INSERT INTO version
                     (version, uuid, form, gzip, size, stored_at, hidden_at, tenant_key_id, wrapped_key)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8)",
                params![
                    row.version.0,
                    row.uuid.as_bytes(),
                    row.form,
                    row.gzip,
                    row.size,
                    row.stored_at,
                    row.key.bytes(),
                    row.wrapped,
                ],
            )
            .map_err(io)?;
        Ok(())
    }

    fn insert_vcon(
        &mut self,
        uuid: Uuid,
        current: VersionId,
        stored_at: i64,
    ) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "INSERT INTO vcon (uuid, current, stored_at) VALUES (?1, ?2, ?3)",
                params![uuid.as_bytes(), current.0, stored_at],
            )
            .map_err(io)?;
        Ok(())
    }

    fn set_current(&mut self, uuid: Uuid, current: VersionId) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE vcon SET current = ?1 WHERE uuid = ?2",
                params![current.0, uuid.as_bytes()],
            )
            .map_err(io)?;
        Ok(())
    }

    fn hide_version(&mut self, version: VersionId, at: i64) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE version SET hidden_at = ?1 WHERE version = ?2",
                params![at, version.0],
            )
            .map_err(io)?;
        Ok(())
    }

    fn mark_deleted(&mut self, uuid: Uuid, at: i64) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE vcon SET current = NULL, deleted_at = ?1 WHERE uuid = ?2",
                params![at, uuid.as_bytes()],
            )
            .map_err(io)?;
        self.conn
            .cached_run(
                "UPDATE version SET hidden_at = ?1 WHERE uuid = ?2 AND hidden_at IS NULL",
                params![at, uuid.as_bytes()],
            )
            .map_err(io)?;
        Ok(())
    }

    fn wraps(&mut self, key: KeyId) -> Result<u64, StoreError> {
        let wraps: Option<i64> = self
            .conn
            .cached_row(
                "SELECT wraps FROM key_use WHERE tenant_key_id = ?1",
                [key.bytes()],
                |r| r.get(0),
            )
            .optional()
            .map_err(io)?;
        u64::try_from(wraps.unwrap_or(0)).map_err(io)
    }

    fn add_wrap(&mut self, key: KeyId) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "INSERT INTO key_use (tenant_key_id, wraps) VALUES (?1, 1)
                 ON CONFLICT (tenant_key_id) DO UPDATE SET wraps = wraps + 1",
                [key.bytes()],
            )
            .map_err(io)?;
        Ok(())
    }

    /// Inside the catalog's one immediate transaction at a time, which
    /// holds the file's write lock from the read to the add.
    fn reserve_wraps(
        &mut self,
        key: KeyId,
        most: u64,
        limit: u64,
    ) -> Result<crate::backend::Reservation, StoreError> {
        let counted = self.wraps(key)?;
        let granted = limit.saturating_sub(counted).min(most);
        if granted > 0 {
            let n = i64::try_from(granted).map_err(io)?;
            self.conn
                .cached_run(
                    "INSERT INTO key_use (tenant_key_id, wraps) VALUES (?1, ?2)
                     ON CONFLICT (tenant_key_id) DO UPDATE SET wraps = wraps + ?2",
                    rusqlite::params![key.bytes(), n],
                )
                .map_err(io)?;
        }
        Ok(crate::backend::Reservation {
            granted,
            counted: counted + granted,
        })
    }

    fn add_pending(&mut self, version: VersionId, at: i64) -> Result<(), StoreError> {
        self.conn
            .execute(
                "INSERT INTO pending_write (version, started_at) VALUES (?1, ?2)",
                params![version.0, at],
            )
            .map(drop)
            .map_err(io)
    }

    /// This process's clock: one process holds a data directory (its
    /// lock), so the clock that wrote every pending row is this one.
    fn clock_now(&mut self, host: i64) -> Result<i64, StoreError> {
        Ok(host)
    }

    fn drop_pending(&mut self, version: VersionId) -> Result<bool, StoreError> {
        self.conn
            .execute("DELETE FROM pending_write WHERE version = ?1", [version.0])
            .map(|deleted| deleted > 0)
            .map_err(io)
    }

    fn pending(&mut self) -> Result<Vec<(VersionId, i64)>, StoreError> {
        let mut rows = self
            .conn
            .prepare("SELECT version, started_at FROM pending_write ORDER BY version")
            .map_err(io)?;
        rows.query_map([], |r| Ok((VersionId(r.get(0)?), r.get(1)?)))
            .map_err(io)?
            .collect::<Result<_, _>>()
            .map_err(io)
    }

    fn add_pending_file(&mut self, file: FileId, at: i64) -> Result<(), StoreError> {
        self.conn
            .execute(
                "INSERT INTO pending_file (file_id, started_at) VALUES (?1, ?2)",
                params![file.0, at],
            )
            .map(drop)
            .map_err(io)
    }

    fn drop_pending_file(&mut self, file: FileId) -> Result<bool, StoreError> {
        self.conn
            .execute("DELETE FROM pending_file WHERE file_id = ?1", [file.0])
            .map(|deleted| deleted > 0)
            .map_err(io)
    }

    fn pending_files(&mut self) -> Result<Vec<(FileId, i64)>, StoreError> {
        let mut rows = self
            .conn
            .prepare("SELECT file_id, started_at FROM pending_file ORDER BY file_id")
            .map_err(io)?;
        rows.query_map([], |r| Ok((FileId(r.get(0)?), r.get(1)?)))
            .map_err(io)?
            .collect::<Result<_, _>>()
            .map_err(io)
    }

    fn unpacked(&mut self) -> Result<Vec<UnpackedRow>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(
                "SELECT version, stored_at, size FROM version WHERE place_file IS NULL
                 ORDER BY stored_at, version",
            )
            .map_err(io)?;
        rows.query_map([], |r| {
            Ok(UnpackedRow {
                version: VersionId(r.get(0)?),
                stored_at: r.get(1)?,
                size: r.get(2)?,
            })
        })
        .map_err(io)?
        .map(|row| row.map_err(io))
        .collect()
    }

    fn is_unpacked(&mut self, version: VersionId) -> Result<bool, StoreError> {
        self.exists(
            "SELECT 1 FROM version WHERE version = ?1 AND place_file IS NULL",
            [version.0],
        )
    }

    fn insert_pack_file(&mut self, row: &NewPackFile) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "INSERT INTO parquet_file (file_id, date, rows, live_rows, bytes, created_at)
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5)",
                params![row.file.0, row.date, row.rows, row.bytes, row.created_at],
            )
            .map(drop)
            .map_err(io)
    }

    fn set_place(
        &mut self,
        version: VersionId,
        file: FileId,
        place: super::pack::Place,
    ) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE version SET place_file = ?1, place_group = ?2, place_row = ?3
                 WHERE version = ?4",
                params![file.0, place.group, place.row, version.0],
            )
            .map(drop)
            .map_err(io)
    }

    fn pack_files(&mut self) -> Result<Vec<FileId>, StoreError> {
        self.file_ids("SELECT file_id FROM parquet_file ORDER BY file_id")
    }

    fn pack_file(&mut self, file: FileId) -> Result<Option<PackFileRow>, StoreError> {
        let row: Option<(String, i64, Option<i64>)> = self
            .conn
            .cached_row(
                "SELECT date, bytes, unnamed_at FROM parquet_file WHERE file_id = ?1",
                [file.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(io)?;
        row.map(|(date, bytes, unnamed_at)| {
            Ok(PackFileRow {
                date,
                bytes: u64::try_from(bytes).map_err(|_| StoreError::Damaged)?,
                unnamed_at,
            })
        })
        .transpose()
    }

    fn placed_in(&mut self, file: FileId) -> Result<Vec<(VersionId, i64, Packed)>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(&format!(
                "SELECT v.version, v.stored_at, {PLACE} FROM version v {PLACE_JOIN}
                 WHERE v.place_file = ?1 ORDER BY v.place_group, v.place_row"
            ))
            .map_err(io)?;
        rows.query_map([file.0], |r| {
            Ok((VersionId(r.get(0)?), r.get(1)?, raw_place(r, 2)?))
        })
        .map_err(io)?
        .map(|row| {
            let (version, stored_at, place) = row.map_err(io)?;
            let packed = packed(place)?.ok_or(StoreError::Damaged)?;
            Ok((version, stored_at, packed))
        })
        .collect()
    }

    fn add_purge_pending(&mut self, file: FileId) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "INSERT OR IGNORE INTO purge_pending (file_id) VALUES (?1)",
                [file.0],
            )
            .map(drop)
            .map_err(io)
    }

    fn purge_pending(&mut self) -> Result<Vec<FileId>, StoreError> {
        self.file_ids("SELECT file_id FROM purge_pending ORDER BY file_id")
    }

    fn delete_purge_pending(&mut self, file: FileId) -> Result<(), StoreError> {
        self.conn
            .cached_run("DELETE FROM purge_pending WHERE file_id = ?1", [file.0])
            .map(drop)
            .map_err(io)
    }

    fn unname_pack_file(&mut self, file: FileId, at: i64) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE parquet_file SET unnamed_at = ?2, live_rows = 0 WHERE file_id = ?1",
                params![file.0, at],
            )
            .map(drop)
            .map_err(io)
    }

    fn unnamed_files(&mut self) -> Result<Vec<FileId>, StoreError> {
        self.file_ids(
            "SELECT file_id FROM parquet_file WHERE unnamed_at IS NOT NULL ORDER BY file_id",
        )
    }

    fn delete_pack_file(&mut self, file: FileId) -> Result<(), StoreError> {
        self.conn
            .cached_run("DELETE FROM parquet_file WHERE file_id = ?1", [file.0])
            .map(drop)
            .map_err(io)
    }

    fn allocate_manifest(&mut self) -> Result<i64, StoreError> {
        self.conn
            .cached_run("INSERT INTO manifest (published_at) VALUES (NULL)", [])
            .map_err(io)?;
        Ok(self.conn.last_insert_rowid())
    }

    fn unpublished_manifests(&mut self) -> Result<Vec<i64>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached("SELECT seq FROM manifest WHERE published_at IS NULL ORDER BY seq")
            .map_err(io)?;
        rows.query_map([], |r| r.get(0))
            .map_err(io)?
            .map(|row| row.map_err(io))
            .collect()
    }

    fn mark_published(&mut self, seq: i64, at: i64) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE manifest SET published_at = ?2 WHERE seq = ?1",
                params![seq, at],
            )
            .map(drop)
            .map_err(io)
    }

    fn published_manifests(&mut self) -> Result<Vec<(i64, i64)>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(
                "SELECT seq, published_at FROM manifest WHERE published_at IS NOT NULL
                 ORDER BY seq",
            )
            .map_err(io)?;
        rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(io)?
            .map(|row| row.map_err(io))
            .collect()
    }

    fn delete_manifest(&mut self, seq: i64) -> Result<(), StoreError> {
        self.conn
            .cached_run("DELETE FROM manifest WHERE seq = ?1", [seq])
            .map(drop)
            .map_err(io)
    }

    fn named_files(&mut self) -> Result<Vec<(FileId, PackFileRow, i64)>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(
                "SELECT file_id, date, bytes, rows FROM parquet_file WHERE unnamed_at IS NULL
                 ORDER BY date, file_id",
            )
            .map_err(io)?;
        rows.query_map([], |r| {
            Ok((
                r.get::<_, [u8; 16]>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })
        .map_err(io)?
        .map(|row| {
            let (file, date, bytes, count) = row.map_err(io)?;
            let bytes = u64::try_from(bytes).map_err(|_| StoreError::Damaged)?;
            let info = PackFileRow {
                date,
                bytes,
                unnamed_at: None,
            };
            Ok((FileId(file), info, count))
        })
        .collect()
    }

    fn live_versions(&mut self) -> Result<Vec<VersionId>, StoreError> {
        self.versions(
            "SELECT current FROM vcon WHERE current IS NOT NULL AND deleted_at IS NULL
             ORDER BY current",
            [],
        )
    }

    fn places(
        &mut self,
    ) -> Result<Vec<(VersionId, Result<Option<Packed>, StoreError>)>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(&format!(
                "SELECT v.version, {PLACE} FROM version v {PLACE_JOIN} ORDER BY v.version"
            ))
            .map_err(io)?;
        rows.query_map([], |r| Ok((VersionId(r.get(0)?), raw_place(r, 1)?)))
            .map_err(io)?
            .map(|row| {
                let (version, place) = row.map_err(io)?;
                Ok((version, packed(place)))
            })
            .collect()
    }

    fn count_versions(&mut self) -> Result<u64, StoreError> {
        self.count_of("SELECT count(*) FROM version", [])
    }

    fn usage(&mut self) -> Result<Option<Usage>, StoreError> {
        let row = self
            .conn
            .cached_row("SELECT bytes, versions, vcons FROM tenant_usage", [], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .optional()
            .map_err(io)?;
        row.map(|(bytes, versions, vcons)| {
            let count = |n: i64| u64::try_from(n).map_err(|_| StoreError::Damaged);
            Ok(Usage {
                bytes: count(bytes)?,
                versions: count(versions)?,
                vcons: count(vcons)?,
            })
        })
        .transpose()
    }

    fn add_usage(&mut self, change: UsageChange) -> Result<(), StoreError> {
        // No row is a tenant not counted yet: nothing to change.
        self.conn
            .cached_run(
                "UPDATE tenant_usage SET bytes = bytes + ?1, versions = versions + ?2, \
                 vcons = vcons + ?3",
                params![change.bytes, change.versions, change.vcons],
            )
            .map_err(io)?;
        Ok(())
    }

    fn set_usage(&mut self, usage: Option<Usage>) -> Result<(), StoreError> {
        self.conn
            .cached_run("DELETE FROM tenant_usage", [])
            .map_err(io)?;
        if let Some(usage) = usage {
            let count = |n: u64| i64::try_from(n).map_err(|_| StoreError::Io);
            self.conn
                .cached_run(
                    "INSERT INTO tenant_usage (only, bytes, versions, vcons) VALUES (1, ?1, ?2, ?3)",
                    params![count(usage.bytes)?, count(usage.versions)?, count(usage.vcons)?],
                )
                .map_err(io)?;
        }
        Ok(())
    }

    fn counted_usage(&mut self) -> Result<Usage, StoreError> {
        let bytes = self.count_of("SELECT coalesce(sum(size), 0) FROM version", [])?;
        Ok(Usage {
            bytes,
            versions: self.count_versions()?,
            vcons: self.count_of("SELECT count(*) FROM vcon", [])?,
        })
    }

    fn version_size(&mut self, version: VersionId) -> Result<Option<u64>, StoreError> {
        let size: Option<i64> = self
            .conn
            .cached_row(
                "SELECT size FROM version WHERE version = ?1",
                [version.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(io)?;
        size.map(|n| u64::try_from(n).map_err(|_| StoreError::Damaged))
            .transpose()
    }

    fn count_packed(&mut self) -> Result<u64, StoreError> {
        self.count_of(
            "SELECT count(*) FROM version WHERE place_file IS NOT NULL",
            [],
        )
    }

    fn count_held(&mut self) -> Result<u64, StoreError> {
        self.count_of("SELECT count(*) FROM vcon WHERE hold != 0", [])
    }

    /// By rowid, the order the rows lie in: by version id, a random one,
    /// each row would be a page of its own to read and decrypt. A new row's
    /// rowid is past every other's, so no part misses a row there before
    /// the first.
    fn places_part(
        &mut self,
        after: Option<i64>,
    ) -> Result<Part<(VersionId, Result<Option<Packed>, StoreError>)>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(&format!(
                "SELECT v.rowid, v.version, {PLACE} FROM version v {PLACE_JOIN}
                 WHERE v.rowid > ?1 ORDER BY v.rowid LIMIT ?2"
            ))
            .map_err(io)?;
        let mut rows = rows
            .query([after.unwrap_or(i64::MIN), PART_ROWS])
            .map_err(io)?;
        let mut read = Vec::new();
        let mut last = None;
        while let Some(row) = rows.next().map_err(io)? {
            last = Some(row.get(0).map_err(io)?);
            let place = raw_place(row, 2).map_err(io)?;
            read.push((VersionId(row.get(1).map_err(io)?), packed(place)));
        }
        let full = i64::try_from(read.len()).is_ok_and(|n| n == PART_ROWS);
        Ok(Part {
            rows: read,
            next: last.filter(|_| full),
        })
    }

    fn hidden_versions(&mut self, uuid: Uuid) -> Result<Vec<VersionId>, StoreError> {
        self.versions(
            "SELECT version FROM version WHERE uuid = ?1 AND hidden_at IS NOT NULL",
            [uuid.as_bytes()],
        )
    }

    fn hidden_part(&mut self, after: Option<i64>) -> Result<Part<VersionId>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(
                "SELECT rowid, CASE WHEN hidden_at IS NOT NULL THEN version END FROM version
                 WHERE rowid > ?1 ORDER BY rowid LIMIT ?2",
            )
            .map_err(io)?;
        let mut rows = rows
            .query([after.unwrap_or(i64::MIN), PART_ROWS])
            .map_err(io)?;
        let mut hidden = Vec::new();
        let (mut last, mut read) = (None, 0);
        while let Some(row) = rows.next().map_err(io)? {
            last = Some(row.get(0).map_err(io)?);
            read += 1;
            hidden.extend(
                row.get::<_, Option<[u8; 16]>>(1)
                    .map_err(io)?
                    .map(VersionId),
            );
        }
        Ok(Part {
            rows: hidden,
            next: last.filter(|_| read == PART_ROWS),
        })
    }

    fn hidden_row(&mut self, version: VersionId) -> Result<Option<HiddenRow>, StoreError> {
        let row: Option<([u8; 16], i64, bool, bool)> = self
            .conn
            .cached_row(
                "SELECT v.uuid, v.stored_at, c.hold != 0, c.deleted_at IS NOT NULL
                 FROM version v JOIN vcon c ON c.uuid = v.uuid
                 WHERE v.version = CAST(?1 AS BLOB) AND v.hidden_at IS NOT NULL",
                [version.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(io)?;
        Ok(row.map(|(uuid, stored_at, held, deleted)| HiddenRow {
            uuid: Uuid::from_bytes(uuid),
            stored_at,
            held,
            deleted,
        }))
    }

    fn delete_version(&mut self, version: VersionId) -> Result<(), StoreError> {
        self.conn
            .cached_run("DELETE FROM version WHERE version = ?1", [version.0])
            .map_err(io)?;
        Ok(())
    }

    fn versions_of(&mut self, uuid: Uuid) -> Result<u64, StoreError> {
        self.count_of(
            "SELECT count(*) FROM version WHERE uuid = ?1",
            [uuid.as_bytes()],
        )
    }

    fn tombstone(&mut self, uuid: Uuid, at: i64) -> Result<(), StoreError> {
        self.conn
            .cached_run("DELETE FROM vcon WHERE uuid = ?1", [uuid.as_bytes()])
            .map_err(io)?;
        self.conn
            .cached_run(
                "INSERT INTO tombstone (uuid, purged_at) VALUES (?1, ?2)",
                params![uuid.as_bytes(), at],
            )
            .map_err(io)?;
        Ok(())
    }

    fn latest(&mut self, uuid: Uuid) -> Result<Option<VersionId>, StoreError> {
        self.conn
            .cached_row(
                "SELECT version FROM version WHERE uuid = ?1
                 ORDER BY stored_at DESC, rowid DESC LIMIT 1",
                [uuid.as_bytes()],
                |r| r.get(0),
            )
            .optional()
            .map(|found| found.map(VersionId))
            .map_err(io)
    }

    fn kept(&mut self, uuid: Uuid) -> Result<Vec<KeptRow>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(
                "SELECT version, stored_at, hidden_at FROM version WHERE uuid = ?1
                 ORDER BY stored_at, rowid",
            )
            .map_err(io)?;
        rows.query_map([uuid.as_bytes()], |r| {
            Ok(KeptRow {
                version: VersionId(r.get(0)?),
                stored_at: r.get(1)?,
                hidden_at: r.get(2)?,
            })
        })
        .map_err(io)?
        .map(|row| row.map_err(io))
        .collect()
    }

    fn unhide(&mut self, version: VersionId) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE version SET hidden_at = NULL WHERE version = ?1",
                [version.0],
            )
            .map_err(io)?;
        Ok(())
    }

    fn undelete(&mut self, uuid: Uuid, version: VersionId) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE vcon SET current = ?1, deleted_at = NULL WHERE uuid = ?2",
                (version.0, uuid.as_bytes()),
            )
            .map_err(io)?;
        Ok(())
    }

    fn set_hold(&mut self, uuid: Uuid, on: bool) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE vcon SET hold = ?1 WHERE uuid = ?2",
                (on, uuid.as_bytes()),
            )
            .map_err(io)?;
        Ok(())
    }

    fn consent(&mut self, uuid: Uuid) -> Result<Option<Consent>, StoreError> {
        let text: Option<Option<String>> = self
            .conn
            .cached_row(
                "SELECT consent FROM vcon WHERE uuid = ?1",
                [uuid.as_bytes()],
                |r| r.get(0),
            )
            .optional()
            .map_err(io)?;
        text.flatten()
            .map(|text| Consent::from_stored(text.as_bytes()).ok_or(StoreError::Damaged))
            .transpose()
    }

    fn set_consent(&mut self, uuid: Uuid, record: &Consent) -> Result<(), StoreError> {
        let json = String::from_utf8(record.to_json()).map_err(io)?;
        self.conn
            .cached_run(
                "UPDATE vcon SET consent = ?1 WHERE uuid = ?2",
                (json, uuid.as_bytes()),
            )
            .map_err(io)?;
        Ok(())
    }

    fn live_clock(&mut self, uuid: Uuid) -> Result<Option<LiveClock>, StoreError> {
        let row: Option<LiveClock> = self
            .conn
            .cached_row(
                "SELECT c.uuid, c.hold != 0, v.stored_at, c.renewed_at, c.stored_at
                 FROM vcon c JOIN version v ON v.version = c.current
                 WHERE c.uuid = ?1 AND c.deleted_at IS NULL",
                [uuid.as_bytes()],
                live_clock_of,
            )
            .optional()
            .map_err(io)?;
        Ok(row)
    }

    fn set_renewed_at(&mut self, uuid: Uuid, at: i64) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE vcon SET renewed_at = ?1 WHERE uuid = ?2",
                (at, uuid.as_bytes()),
            )
            .map_err(io)?;
        Ok(())
    }

    fn expirable(
        &mut self,
        by: i64,
        after: Option<(i64, Uuid)>,
        rows: i64,
    ) -> Result<Vec<LiveClock>, StoreError> {
        // The step starts where the last one ended, by the index. The first
        // starts at the lowest place there is: no uuid is empty.
        let (after_at, after_uuid) = match &after {
            Some((at, uuid)) => (*at, uuid.as_bytes().as_slice()),
            None => (i64::MIN, [].as_slice()),
        };
        let mut found = self
            .conn
            .prepare_cached(
                "SELECT c.uuid, c.hold != 0, v.stored_at, c.renewed_at, c.stored_at
                 FROM vcon c JOIN version v ON v.version = c.current
                 WHERE c.deleted_at IS NULL AND c.hold = 0
                   AND c.stored_at <= ?1 AND v.stored_at <= ?1
                   AND (c.renewed_at IS NULL OR c.renewed_at <= ?1)
                   AND (c.stored_at, c.uuid) > (?2, ?3)
                 ORDER BY c.stored_at, c.uuid
                 LIMIT ?4",
            )
            .map_err(io)?;
        found
            .query_map(params![by, after_at, after_uuid, rows], live_clock_of)
            .map_err(io)?
            .map(|row| row.map_err(io))
            .collect()
    }

    /// Two statements, so that a page that asks for no consent record pays
    /// for no column of it.
    fn page(&mut self, query: &PageQuery) -> Result<Vec<ListedRow>, StoreError> {
        macro_rules! page_sql {
            ($column:literal) => {
                concat!(
                    "SELECT vcon.uuid, vcon.current, vcon.stored_at, version.stored_at",
                    $column,
                    " FROM vcon LEFT JOIN version ON version.version = vcon.current
                     WHERE vcon.current IS NOT NULL
                       AND vcon.stored_at <= ?1 AND vcon.stored_at >= ?2
                       AND (?3 IS NULL OR vcon.stored_at < ?3 OR vcon.uuid < ?4)
                     ORDER BY vcon.stored_at DESC, vcon.uuid DESC
                     LIMIT ?5"
                )
            };
        }
        let mut statement = self
            .conn
            .prepare_cached(if query.consented {
                page_sql!(", vcon.consent")
            } else {
                page_sql!("")
            })
            .map_err(io)?;
        let (newest, oldest) = query.times();
        let mut rows = statement
            .query(params![
                newest,
                oldest,
                query.before.map(Before::at),
                // NULL for the end of a time: no uuid is less than it.
                query
                    .before
                    .and_then(Before::uuid)
                    .map(|uuid| uuid.as_bytes().to_vec()),
                query.rows,
            ])
            .map_err(io)?;
        let mut page = Vec::new();
        while let Some(row) = rows.next().map_err(io)? {
            let consent = if query.consented {
                let text = row.get_ref(4).map_err(io)?.as_str_or_null().map_err(io)?;
                text.map(|text| {
                    Consent::from_stored(text.as_bytes())
                        .map(Box::new)
                        .ok_or(StoreError::Damaged)
                })
                .transpose()?
            } else {
                None
            };
            page.push(ListedRow {
                uuid: Uuid::from_bytes(row.get(0).map_err(io)?),
                version: VersionId(row.get(1).map_err(io)?),
                stored_at: row.get(2).map_err(io)?,
                updated_at: row.get(3).map_err(io)?,
                consent,
            });
        }
        Ok(page)
    }

    fn wrapped_under(&mut self, key: KeyId, limit: usize) -> Result<Vec<WrappedRow>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(
                "SELECT version, uuid, wrapped_key FROM version
                 WHERE tenant_key_id = ?1 ORDER BY version LIMIT ?2",
            )
            .map_err(io)?;
        rows.query_map(
            params![key.bytes(), i64::try_from(limit).map_err(io)?],
            |r| {
                Ok(WrappedRow {
                    version: VersionId(r.get(0)?),
                    uuid: Uuid::from_bytes(r.get(1)?),
                    wrapped: r.get(2)?,
                })
            },
        )
        .map_err(io)?
        .map(|row| row.map_err(io))
        .collect()
    }

    fn set_wrapped(
        &mut self,
        version: VersionId,
        key: KeyId,
        wrapped: &[u8],
    ) -> Result<(), StoreError> {
        self.conn
            .cached_run(
                "UPDATE version SET wrapped_key = ?1, tenant_key_id = ?2 WHERE version = ?3",
                params![wrapped, key.bytes(), version.0],
            )
            .map_err(io)?;
        Ok(())
    }

    fn count_not_under(&mut self, key: KeyId) -> Result<u64, StoreError> {
        self.count_of(
            "SELECT count(*) FROM version WHERE tenant_key_id != ?1",
            [key.bytes()],
        )
    }

    fn examined(&mut self) -> Result<Vec<ExaminedRow>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(
                "SELECT v.version, v.uuid, v.stored_at, v.hidden_at, c.hold != 0
                 FROM version v JOIN vcon c ON c.uuid = v.uuid ORDER BY v.version",
            )
            .map_err(io)?;
        rows.query_map([], |r| {
            Ok(ExaminedRow {
                version: VersionId(r.get(0)?),
                uuid: Uuid::from_bytes(r.get(1)?),
                stored_at: r.get(2)?,
                hidden_at: r.get(3)?,
                held: r.get(4)?,
            })
        })
        .map_err(io)?
        .map(|row| row.map_err(io))
        .collect()
    }

    fn exported(
        &mut self,
        since: Option<i64>,
        until: Option<i64>,
    ) -> Result<Vec<ExportedRow>, StoreError> {
        self.exported_rows(
            "(?1 IS NULL OR v.stored_at >= ?1) AND (?2 IS NULL OR v.stored_at < ?2)",
            "",
            params![since, until],
        )
    }

    fn exported_after(
        &mut self,
        after: Option<(i64, VersionId)>,
        rows: u32,
    ) -> Result<Vec<ExportedRow>, StoreError> {
        match after {
            None => self.exported_rows("TRUE", "LIMIT ?1", params![rows]),
            Some((at, version)) => self.exported_rows(
                "(v.stored_at, v.version) > (?1, ?2)",
                "LIMIT ?3",
                params![at, version.0, rows],
            ),
        }
    }

    fn purge_times(&mut self) -> Result<Vec<String>, StoreError> {
        let mut rows = self
            .conn
            // An index holds the records by actor, then action and status:
            // each actor is found by one step in it, so only the purges
            // themselves are read, never the whole log.
            .prepare_cached(
                "WITH RECURSIVE actors (actor) AS (
                     SELECT min(actor) FROM audit
                     UNION ALL
                     SELECT (SELECT min(actor) FROM audit WHERE actor > actors.actor)
                     FROM actors WHERE actors.actor IS NOT NULL
                 )
                 SELECT audit.at FROM actors CROSS JOIN audit
                 WHERE audit.actor = actors.actor AND audit.action = ?1 AND audit.status = 200",
            )
            .map_err(io)?;
        rows.query_map([Action::Purge.as_str()], |r| r.get(0))
            .map_err(io)?
            .map(|row| row.map_err(io))
            .collect()
    }

    fn begin_part(&mut self) -> Result<(), StoreError> {
        self.conn
            .cached_run("SAVEPOINT part", [])
            .map(drop)
            .map_err(io)
    }

    fn release_part(&mut self) -> Result<(), StoreError> {
        self.conn
            .cached_run("RELEASE part", [])
            .map(drop)
            .map_err(io)
    }

    fn rollback_part(&mut self) -> Result<(), StoreError> {
        self.conn
            .execute_batch("ROLLBACK TO part; RELEASE part")
            .map_err(io)
    }

    fn record_with(
        &mut self,
        entry: &Entry,
        detail: audit::chain::Detail<'_>,
        now: OffsetDateTime,
    ) -> Result<(), AuditError> {
        audit::record_with(&self.conn, self.log, entry, detail, now)
    }

    fn look_for_open_count(&mut self, from: u64) -> Result<Looked, AuditError> {
        audit::local_tree::look_for_open_count(&self.conn, from, PART_ROWS)
    }

    fn checkpoint(
        &mut self,
        job: &audit::tree::Job,
        now: OffsetDateTime,
    ) -> Result<audit::tree::Outcome, AuditError> {
        audit::local_tree::checkpoint(&self.conn, self.log, job, now)
    }

    fn newest_checkpoint(&mut self) -> Result<Option<(u64, audit::chain::Hash)>, AuditError> {
        audit::local_tree::newest(&self.conn)
    }

    fn checkpoint_hash_at(&mut self, n: u64) -> Result<Option<audit::chain::Hash>, AuditError> {
        audit::local_tree::hash_at(&self.conn, n)
    }

    fn checkpoints(&mut self, after: u64) -> Result<Vec<audit::tree::Stored>, AuditError> {
        audit::local_tree::checkpoints(&self.conn, after)
    }

    fn checkpoint_keys(&mut self) -> Result<Vec<audit::tree::PublicKey>, AuditError> {
        audit::local_tree::keys(&self.conn)
    }

    fn count(&mut self, entry: &Entry, now: OffsetDateTime) -> Result<(), AuditError> {
        audit::count(&self.conn, self.log, entry, now)
    }

    fn count_many(
        &mut self,
        entry: &Entry,
        now: OffsetDateTime,
        times: u64,
    ) -> Result<(), AuditError> {
        audit::count_many(&self.conn, self.log, entry, now, times)
    }

    fn audit_lines(
        &mut self,
        after: i64,
        limit: Option<u32>,
        out: &mut dyn Write,
    ) -> Result<(), AuditError> {
        match limit {
            Some(limit) => audit::page(&self.conn, &audit::AuditQuery { after, limit }, out),
            None => audit::export(&self.conn, Some(after), out),
        }
    }

    /// With `Group`: numbered, COMMIT (frames written, not synced), the
    /// connection let go, then the wait for the group sync; with `Beside`,
    /// COMMIT syncs (FULL), which covers every frame before it as well.
    fn commit(mut self: Box<Self>) -> Result<(), CommitError> {
        match self.write_commit()? {
            Some(n) => self.durable.wait(n).map_err(|_| CommitError::Unknown),
            None => Ok(()),
        }
    }

    /// With `Group`: numbered and written, the connection let go, and no
    /// wait for the group sync; the caller's next commit waits for it.
    /// With `Beside`, as `commit`: COMMIT syncs.
    fn commit_unsynced(mut self: Box<Self>) -> Result<(), CommitError> {
        self.write_commit().map(drop)
    }

    fn end(mut self: Box<Self>) -> Result<(), StoreError> {
        self.finish().map_err(io)
    }
}

impl LocalTx<'_> {
    /// The kept versions that `which` takes, in the order they were stored.
    fn exported_rows(
        &self,
        which: &str,
        limit: &str,
        values: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<ExportedRow>, StoreError> {
        let mut rows = self
            .conn
            .prepare_cached(&format!(
                "SELECT v.version, v.uuid, v.form, v.gzip, v.size, v.stored_at,
                            c.current IS v.version AND c.deleted_at IS NULL, v.wrapped_key,
                            {PLACE}
                     FROM version v JOIN vcon c ON c.uuid = v.uuid {PLACE_JOIN}
                     WHERE {which}
                     ORDER BY v.stored_at, v.version {limit}"
            ))
            .map_err(io)?;
        rows.query_map(values, |r| {
            Ok((
                ExportedRow {
                    version: VersionId(r.get(0)?),
                    uuid: Uuid::from_bytes(r.get(1)?),
                    form: r.get(2)?,
                    gzip: r.get(3)?,
                    size: r.get(4)?,
                    stored_at: r.get(5)?,
                    live: r.get(6)?,
                    wrapped: r.get(7)?,
                    place: None,
                },
                raw_place(r, 8)?,
            ))
        })
        .map_err(io)?
        .map(|row| {
            let (row, place) = row.map_err(io)?;
            Ok(ExportedRow {
                place: packed(place)?,
                ..row
            })
        })
        .collect()
    }

    /// COMMIT, numbered for the group sync with `Group`, and the
    /// connection let go: the commit's number, for its wait, or None when
    /// there is nothing to wait for.
    fn write_commit(&mut self) -> Result<Option<u64>, CommitError> {
        let number = match self.durability {
            // Poisoned: nothing more is written to this catalog; Drop
            // rolls the transaction back.
            Durability::Group => Some(
                self.durable
                    .begin_commit()
                    .map_err(|_| CommitError::RolledBack)?,
            ),
            Durability::Beside => None,
        };
        #[cfg(test)]
        if let Some(outcome) = injected(&self.conn, self.fault) {
            self.open = false;
            if let Some(n) = number {
                self.durable.written(n);
            }
            // An injected outcome is the commit's whole answer: nothing
            // to wait for.
            return outcome.map(|()| None);
        }
        let outcome = match &mut self.conn {
            Held::On(Connected { conn, hold, .. }) => hold.commit(|| end(conn)),
            Held::Gone => unreachable!("a transaction commits before it ends"),
        };
        if let Some(n) = number {
            self.durable.written(n);
        }
        self.open = outcome == Err(CommitError::RolledBack) && !self.conn.is_autocommit();
        outcome?;
        self.conn = Held::Gone;
        Ok(number)
    }
}

/// A tenant's object files. Each is written into the directory below the
/// tenant's `objects/` named by the first two digits of its version id
/// (`objects/ab/ab…`), made when its first file is written: a directory of
/// ext4 takes a bounded number of names. Releases up to 0.6.4 wrote every
/// file into `objects/` itself, where it is still read and removed.
pub struct LocalObjects {
    dir: PathBuf,
    fs: Arc<dyn Fs>,
    /// The directories below `dir` that changed since `sync`.
    changed: Mutex<BTreeSet<PathBuf>>,
    /// Which of the 256 directories this value has made sure outlive a
    /// crash, by the first byte of the ids in them. One that is there may
    /// not: a process that died, or another write, may have made it and not
    /// synced `dir` yet.
    durable: [AtomicBool; 256],
}

impl LocalObjects {
    pub fn new(dir: PathBuf, fs: Arc<dyn Fs>) -> LocalObjects {
        LocalObjects {
            dir,
            fs,
            changed: Mutex::new(BTreeSet::new()),
            durable: [const { AtomicBool::new(false) }; 256],
        }
    }

    /// The directory below `dir` that `name`, a version id with or without
    /// `.tmp`, belongs in.
    fn below(&self, name: &str) -> Option<PathBuf> {
        VersionId::parse(name.strip_suffix(".tmp").unwrap_or(name))?;
        Some(self.dir.join(&name[..2]))
    }

    /// The file `name`'s object is written as. One allocation: every read
    /// makes this path.
    fn file(&self, name: &str) -> PathBuf {
        let dir = self.dir.as_os_str().len();
        let mut file = PathBuf::with_capacity(dir + name.len() + "/ab/".len());
        file.push(&self.dir);
        file.push(&name[..2]);
        file.push(name);
        file
    }

    /// Notes that `below` changed, for the next `sync`.
    fn note(&self, below: PathBuf) {
        self.changed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(below);
    }

    /// Writes an object in order: a temporary file, synced, renamed to its
    /// version id. The first write into a directory makes it, if it is not
    /// there, and syncs the one that holds it. The object is durable once
    /// its directory, which this answers, is synced.
    fn write(&self, version: VersionId, blob: &[u8]) -> Result<PathBuf, ObjectError> {
        let name = version.to_string();
        let below = self.dir.join(&name[..2]);
        let (tmp, file) = (below.join(format!("{name}.tmp")), below.join(&name));
        let durable = &self.durable[usize::from(version.0[0])];
        let made = if durable.load(Ordering::Acquire) {
            Ok(())
        } else {
            self.fs
                .create_dir_all(&below)
                .and_then(|()| self.fs.sync_dir(&self.dir))
                .map(|()| durable.store(true, Ordering::Release))
        };
        let written = made
            .and_then(|()| self.fs.write_new(&tmp, blob))
            .and_then(|()| self.fs.sync_file(&tmp))
            .and_then(|()| self.fs.rename(&tmp, &file));
        match written {
            Ok(()) => Ok(below),
            Err(e) => Err(self.not_written(&below, &name, blob, e)),
        }
    }

    /// Removes what a write that failed with `e` left, and says why it
    /// failed.
    fn not_written(&self, below: &Path, name: &str, blob: &[u8], e: std::io::Error) -> ObjectError {
        // Best effort: start-up recovery removes any file left over.
        let _ = self.fs.remove(&below.join(format!("{name}.tmp")));
        let _ = self.fs.remove(&below.join(name));
        let bytes = u64::try_from(blob.len()).unwrap_or(u64::MAX);
        if e.raw_os_error() == Some(libc::ENOSPC)
            && self.fs.has_room(&self.dir, bytes).unwrap_or(false)
        {
            ObjectError::DirectoryFull(e)
        } else {
            ObjectError::Io(e)
        }
    }

    /// Writes an object of a copy, which `sync` makes durable with every
    /// other: a temporary file an earlier try left is replaced.
    pub(crate) fn copy_in(&self, version: VersionId, blob: &[u8]) -> Result<(), ObjectError> {
        match self.remove_file(&format!("{version}.tmp")) {
            Err(e) if !absent(&e) => return Err(ObjectError::Io(e)),
            _ => {}
        }
        let below = self.write(version, blob)?;
        self.note(below);
        Ok(())
    }

    /// Removes `name` from the place it is in; `NotFound` when it is in
    /// neither. A second copy, which only a restore over newer files can
    /// leave, is then named by no row, and the next recovery removes it.
    fn remove_file(&self, name: &str) -> std::io::Result<()> {
        if let Some(below) = self.below(name) {
            match self.fs.remove(&below.join(name)) {
                Err(e) if absent(&e) => {}
                removed => {
                    self.note(below);
                    return removed;
                }
            }
        }
        self.fs.remove(&self.dir.join(name))
    }
}

/// Whether an error says there is no such file: no name, or no directory to
/// hold it.
fn absent(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// Whether `name` names a directory of [`LocalObjects::below`].
fn is_prefix(name: &str) -> bool {
    name.len() == 2 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn object_error(e: std::io::Error) -> ObjectError {
    match e.kind() {
        std::io::ErrorKind::NotFound => ObjectError::Missing,
        _ => ObjectError::Io(e),
    }
}

impl Objects for LocalObjects {
    /// Written as `write` does, and its directory synced.
    fn put(&self, version: VersionId, blob: Vec<u8>) -> Result<(), ObjectError> {
        HOLDS.step(Class::ObjectWrite, || {
            let below = self.write(version, &blob)?;
            self.fs
                .sync_dir(&below)
                .map_err(|e| self.not_written(&below, &version.to_string(), &blob, e))
        })
    }

    fn get(&self, version: VersionId) -> Result<Vec<u8>, ObjectError> {
        let name = version.to_string();
        match self.fs.read(&self.file(&name)) {
            Err(e) if absent(&e) => self.fs.read(&self.dir.join(&name)).map_err(object_error),
            read => read.map_err(object_error),
        }
    }

    fn remove(&self, version: VersionId) -> Result<(), ObjectError> {
        self.remove_file(&version.to_string()).map_err(object_error)
    }

    /// A version's object is named by its id alone, wherever it is; one in
    /// both places, once. A name that is in the wrong directory, or that is
    /// no version's, is given with its directory: no read finds it, so it is
    /// not ours.
    fn list(&self) -> Result<Vec<String>, ObjectError> {
        let read = |dir: &Path| {
            Ok(self
                .fs
                .list(dir)?
                .into_iter()
                .filter_map(|name| name.into_string().ok())
                .collect::<Vec<_>>())
        };
        let mut names = read(&self.dir).map_err(object_error)?;
        let prefixes: Vec<String> = names.iter().filter(|n| is_prefix(n)).cloned().collect();
        for prefix in &prefixes {
            let below = self.dir.join(prefix);
            match read(&below) {
                Ok(found) => {
                    names.retain(|name| name != prefix);
                    names.extend(found.into_iter().map(|name| {
                        if self.below(&name).as_ref() == Some(&below) {
                            name
                        } else {
                            format!("{prefix}/{name}")
                        }
                    }));
                }
                // A file with such a name, or one removed since.
                Err(e) if absent(&e) => {}
                Err(e) => return Err(object_error(e)),
            }
        }
        if !prefixes.is_empty() {
            names.sort_unstable();
            names.dedup();
        }
        Ok(names)
    }

    fn remove_name(&self, name: &str) -> Result<(), ObjectError> {
        self.remove_file(name).map_err(object_error)
    }

    fn sync(&self) -> Result<(), ObjectError> {
        let changed = std::mem::take(
            &mut *self
                .changed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for below in &changed {
            self.fs.sync_dir(below).map_err(ObjectError::Io)?;
        }
        self.fs.sync_dir(&self.dir).map_err(ObjectError::Io)
    }
}

/// A version's place as selected by `PLACE`: its file, row group and
/// row, and the file's date and length from its row.
type RawPlace = (
    Option<[u8; 16]>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<i64>,
);

/// The columns of a version's place, `v` being its version row and `f` its
/// file's, which `PLACE_JOIN` joins.
const PLACE: &str = "v.place_file, v.place_group, v.place_row, f.date, f.bytes";

/// Joins a version row `v` to its pack file's row, if it has one.
const PLACE_JOIN: &str = "LEFT JOIN parquet_file f ON f.file_id = v.place_file";

/// The `PLACE` columns of `r`, starting at column `at`.
/// A [`LiveClock`] from a row of the columns `live_clock` selects.
fn live_clock_of(r: &rusqlite::Row) -> rusqlite::Result<LiveClock> {
    Ok(LiveClock {
        uuid: Uuid::from_bytes(r.get(0)?),
        held: r.get(1)?,
        stored_at: r.get(2)?,
        renewed_at: r.get(3)?,
        listed_at: r.get(4)?,
    })
}

fn raw_place(r: &rusqlite::Row, at: usize) -> rusqlite::Result<RawPlace> {
    Ok((
        r.get(at)?,
        r.get(at + 1)?,
        r.get(at + 2)?,
        r.get(at + 3)?,
        r.get(at + 4)?,
    ))
}

/// A version's place: None with no file; a file with no row of its own,
/// or a part of the place missing or out of range, is damage.
fn packed(raw: RawPlace) -> Result<Option<Packed>, StoreError> {
    match raw {
        (None, None, None, _, _) => Ok(None),
        (Some(file), Some(group), Some(row), Some(date), Some(bytes)) => {
            let damaged = |_| StoreError::Damaged;
            Ok(Some(Packed {
                file: FileId(file),
                date,
                bytes: u64::try_from(bytes).map_err(damaged)?,
                place: super::pack::Place {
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

/// The tables of server.sqlite, besides the admin audit log. A key column
/// says NOT NULL because SQLite lets a PRIMARY KEY other than an INTEGER
/// one hold NULL. Times are nanoseconds since the epoch. A retention period
/// is written as `Retention` writes it; NULL means the server default. A
/// metadata level is written as `Metadata` writes it; NULL means `none`.
/// A role cap is written as `Roles` writes it; NULL means no cap. Its column
/// is declared after the closing line break of `metadata` because that is
/// the text SQLite keeps for a column an upgrade adds to a table. The
/// four columns of a key-encryption key (schema version 11) follow it for
/// the same reason; NULL in both of a pair means the key is under the
/// master key file.
pub(crate) const REGISTRY_TABLES: &str = "
CREATE TABLE tenant (
    id BLOB PRIMARY KEY NOT NULL,
    name TEXT NOT NULL UNIQUE,
    retention TEXT,
    created_at INTEGER NOT NULL,
    tenant_key_id BLOB NOT NULL,
    wrapped_tenant_key BLOB NOT NULL,
    pending_wrapped_tenant_key BLOB,
    key_since INTEGER NOT NULL,
    metadata TEXT
, role_cap TEXT, wrap_ref TEXT, wrapped_kek BLOB CHECK ((wrap_ref IS NULL) = (wrapped_kek IS NULL)), pending_wrap_ref TEXT, pending_wrapped_kek BLOB CHECK ((pending_wrap_ref IS NULL) = (pending_wrapped_kek IS NULL)));
CREATE TABLE master_key_use (
    master_key_id BLOB PRIMARY KEY NOT NULL,
    wraps INTEGER NOT NULL,
    since INTEGER NOT NULL
);
CREATE TABLE api_key (
    id BLOB PRIMARY KEY NOT NULL,
    tenant BLOB,
    token_hash BLOB NOT NULL,
    scopes TEXT NOT NULL,
    label TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    revoked_at INTEGER
, expires_at INTEGER, last_used_at INTEGER);
CREATE INDEX api_key_tenant ON api_key (tenant);
";

/// The registry in `server.sqlite`.
pub struct LocalRegistry {
    conn: Mutex<Connection>,
    catalog_key: Key,
    #[cfg(test)]
    fault: Mutex<Option<(usize, CommitError)>>,
}

impl LocalRegistry {
    /// Opens `<dir>/server.sqlite` under `catalog_key`, making it if new.
    #[cfg(test)]
    pub fn open(dir: &Path, catalog_key: Key) -> Result<LocalRegistry, RegistryError> {
        LocalRegistry::open_as(dir, catalog_key, catalog::Upgrade::Migrate)
    }

    /// Opens `server.sqlite` as `open` does, with a catalog of an older
    /// schema migrated or refused as `upgrade` says.
    pub(crate) fn open_as(
        dir: &Path,
        catalog_key: Key,
        upgrade: catalog::Upgrade,
    ) -> Result<LocalRegistry, RegistryError> {
        let schema = format!(
            "{REGISTRY_TABLES}{}{}{}{}{}{}",
            catalog::USER_TABLES,
            catalog::TENANT_SETTINGS,
            catalog::TENANT_LIMITS,
            catalog::SESSIONS,
            audit::SCHEMA,
            audit::server::SERVER_TABLES
        );
        let path = dir.join("server.sqlite");
        let conn =
            catalog::open_as(&path, &catalog_key, &schema, upgrade).map_err(|e| match e {
                catalog::CatalogError::WrongKey => RegistryError::WrongKey,
                e => RegistryError::failed(OpenStep::OpenCatalog, path.clone(), e),
            })?;
        conn.execute_batch(PENDING_TENANTS)
            .map_err(|e| RegistryError::failed(OpenStep::OpenCatalog, path.clone(), e))?;
        Ok(LocalRegistry {
            conn: Mutex::new(conn),
            catalog_key,
            #[cfg(test)]
            fault: Mutex::new(None),
        })
    }

    /// The connection, held as a registry transaction is (lock_rank.rs).
    fn conn(&self) -> rusqlite::Result<Ranked<MutexGuard<'_, Connection>>> {
        let held = lock_rank::take(Rank::Registry);
        hold(&self.conn).map(|conn| Ranked::new(held, conn))
    }

    fn begin(&self, how: &str) -> Result<Box<dyn RegistryTx + '_>, TenantError> {
        let conn = self.conn().map_err(tenant_io)?;
        conn.cached_run(how, []).map_err(tenant_io)?;
        Ok(Box::new(LocalRegistryTx {
            conn,
            open: true,
            #[cfg(test)]
            fault: &self.fault,
        }))
    }
}

impl Registry for LocalRegistry {
    fn immediate(&self) -> Result<Box<dyn RegistryTx + '_>, TenantError> {
        self.begin("BEGIN IMMEDIATE")
    }

    fn snapshot(&self) -> Result<Box<dyn RegistryTx + '_>, TenantError> {
        self.begin("BEGIN DEFERRED")
    }

    fn export(&self, after: i64, out: &mut dyn Write) -> Result<(), AuditError> {
        audit::export(&*self.conn()?, Some(after), out)
    }

    #[cfg(feature = "postgres")]
    fn moved_rows(
        &self,
        master: KeyId,
    ) -> Result<crate::backend::moving::RegistryRows, TenantError> {
        // The log first, on the connection the transaction then holds.
        let log = {
            let conn = self.conn().map_err(tenant_io)?;
            crate::backend::moving::local_log(&conn).map_err(tenant_io)?
        };
        let mut tx = self.snapshot()?;
        crate::backend::moving::registry_rows(&mut *tx, master, log)
    }

    fn backup_into(&self, to: &Path) -> Result<Vec<TenantId>, TenantError> {
        catalog::backup(&*self.conn().map_err(tenant_io)?, to, &self.catalog_key)
            .map_err(tenant_io)?;
        let copy = catalog::open(to, &self.catalog_key, "").map_err(tenant_io)?;
        let mut rows = copy
            .prepare_cached("SELECT id FROM tenant ORDER BY id")
            .map_err(tenant_io)?;
        rows.query_map([], |r| r.get::<_, [u8; 16]>(0))
            .map_err(tenant_io)?
            .map(|row| row.map(TenantId).map_err(tenant_io))
            .collect()
    }

    /// Always held: the data directory's lock (datadir.rs) lets one
    /// process serve it, so no other server shares the work.
    fn lead(&self, _job: Job, _ttl: std::time::Duration) -> Result<bool, TenantError> {
        Ok(true)
    }

    /// Nothing to give up: no other process waits for the work.
    fn step_down(&self, _job: Job) -> Result<(), TenantError> {
        Ok(())
    }

    #[cfg(test)]
    fn fail_commit(&self, nth: usize, how: CommitError) {
        *self.fault.lock().expect("fault") = Some((nth, how));
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
impl LocalRegistry {
    /// The connection to server.sqlite, for tests that read or break the
    /// registry directly.
    pub(crate) fn local_conn(&self) -> MutexGuard<'_, Connection> {
        hold(&self.conn).expect("server.sqlite's connection")
    }
}

#[cfg(feature = "postgres")]
impl LocalRegistry {
    /// Makes server.sqlite in `dir` under `catalog_key` and writes `rows`
    /// into it, its log included, in one transaction, for `catalog move
    /// --to local`. The master key's use is counted under `master`.
    ///
    /// # Errors
    ///
    /// [`TenantError::Io`] when the file cannot be made or a row cannot be
    /// written, or a record of the log does not hold together; nothing is
    /// then written.
    pub(crate) fn load_moved(
        dir: &Path,
        catalog_key: Key,
        rows: &crate::backend::moving::RegistryRows,
        master: KeyId,
    ) -> Result<(), TenantError> {
        let registry = LocalRegistry::open_as(dir, catalog_key, catalog::Upgrade::Migrate)
            .map_err(|_| TenantError::Io)?;
        let conn = registry.conn().map_err(tenant_io)?;
        conn.execute_batch("BEGIN IMMEDIATE").map_err(tenant_io)?;
        let mut tx = LocalRegistryTx {
            conn,
            open: true,
            #[cfg(test)]
            fault: &registry.fault,
        };
        crate::backend::moving::load_registry(&mut tx, rows, master)?;
        crate::backend::moving::load_local_log(&tx.conn, &rows.log, Log::Admin)
            .map_err(tenant_io)?;
        Box::new(tx).commit().map_err(tenant_io)
    }
}

/// Makes the catalog of tenant `id` in the data directory `data` under
/// `catalog_key` and writes `rows` into it, its log included, in one
/// transaction, for `catalog move --to local`.
///
/// # Errors
///
/// [`StoreError::Io`] when the catalog cannot be made or a row cannot be
/// written, or a record of the log does not hold together; nothing is
/// then written.
#[cfg(feature = "postgres")]
pub(crate) fn load_moved_tenant(
    data: &Path,
    id: TenantId,
    catalog_key: Key,
    rows: &crate::backend::moving::TenantRows,
) -> Result<(), StoreError> {
    let fs = crate::fs::OsFs;
    let tenants = data.join("tenants");
    let dir = tenants.join(id.to_string());
    fs.create_dir_all(&dir).map_err(io)?;
    let catalog = LocalCatalog::open_as(
        &dir.join("catalog.sqlite"),
        catalog_key,
        &fs,
        Durability::Beside,
        Log::Tenant(id),
        catalog::Upgrade::Migrate,
    )
    .map_err(io)?;
    let conn = catalog.conn(Class::Copy)?;
    conn.execute_batch("BEGIN IMMEDIATE").map_err(io)?;
    match crate::backend::moving::load_local_tenant(&conn, rows, Log::Tenant(id)) {
        Ok(()) => conn.execute_batch("COMMIT").map_err(io)?,
        Err(_) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(StoreError::Io);
        }
    }
    drop(conn);
    fs.sync_dir(&tenants).map_err(io)?;
    fs.sync_dir(data).map_err(io)
}

/// A transaction on server.sqlite, rolled back when dropped without a
/// commit.
struct LocalRegistryTx<'a> {
    conn: Ranked<MutexGuard<'a, Connection>>,
    open: bool,
    #[cfg(test)]
    fault: &'a Mutex<Option<(usize, CommitError)>>,
}

impl Drop for LocalRegistryTx<'_> {
    fn drop(&mut self) {
        if self.open && !self.conn.is_autocommit() {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
    }
}

const TENANT_COLUMNS: &str = "id, name, retention, created_at, tenant_key_id,
    wrapped_tenant_key, pending_wrapped_tenant_key, key_since, metadata, role_cap,
    wrap_ref, wrapped_kek, pending_wrap_ref, pending_wrapped_kek";

/// A tenant's row; the outer error is the read's, the inner one a row no
/// build writes (half a key-encryption key).
fn tenant_row(r: &rusqlite::Row) -> rusqlite::Result<Result<TenantRow, TenantError>> {
    let kek = kek_of(r.get(10)?, r.get(11)?);
    let pending_kek = kek_of(r.get(12)?, r.get(13)?);
    let (kek, pending_kek) = match (kek, pending_kek) {
        (Ok(kek), Ok(pending_kek)) => (kek, pending_kek),
        (Err(e), _) | (_, Err(e)) => return Ok(Err(e)),
    };
    Ok(Ok(TenantRow {
        id: TenantId(r.get(0)?),
        name: r.get(1)?,
        retention: r.get(2)?,
        created_at: r.get(3)?,
        tenant_key_id: KeyId(r.get(4)?),
        wrapped: r.get(5)?,
        pending: r.get(6)?,
        key_since: r.get(7)?,
        metadata: r.get(8)?,
        role_cap: r.get(9)?,
        kek,
        pending_kek,
    }))
}

const KEY_COLUMNS: &str =
    "id, tenant, token_hash, scopes, label, created_at, revoked_at, expires_at, last_used_at";

fn key_row(r: &rusqlite::Row) -> rusqlite::Result<KeyRow> {
    Ok(KeyRow {
        id: KeyId(r.get(0)?),
        tenant: r.get::<_, Option<[u8; 16]>>(1)?.map(TenantId),
        token_hash: r.get(2)?,
        scopes: r.get(3)?,
        label: r.get(4)?,
        created_at: r.get(5)?,
        revoked_at: r.get(6)?,
        expires_at: r.get(7)?,
        last_used_at: r.get(8)?,
    })
}

const USER_COLUMNS: &str = "id, label, issuer, subject, created_at, deactivated_at";

fn user_row(r: &rusqlite::Row) -> rusqlite::Result<UserRow> {
    let issuer: Option<String> = r.get(2)?;
    let subject: Option<String> = r.get(3)?;
    Ok(UserRow {
        id: UserId(r.get(0)?),
        label: r.get(1)?,
        // The table's CHECK holds that both are there or neither is.
        identity: issuer.zip(subject),
        created_at: r.get(4)?,
        deactivated_at: r.get(5)?,
    })
}

const MEMBERSHIP_COLUMNS: &str = "user, tenant, roles, granted_at";

fn membership_row(r: &rusqlite::Row) -> rusqlite::Result<MembershipRow> {
    Ok(MembershipRow {
        user: UserId(r.get(0)?),
        tenant: r.get::<_, Option<[u8; 16]>>(1)?.map(TenantId),
        roles: r.get(2)?,
        granted_at: r.get(3)?,
    })
}

const SESSION_COLUMNS: &str = "id_hash, user, tenant, scopes, created_at, last_seen_at, \
     idle_expires_at, expires_at, idle_seconds, amr, csrf_hash";

fn session_row(r: &rusqlite::Row) -> rusqlite::Result<SessionRow> {
    Ok(SessionRow {
        id_hash: r.get(0)?,
        user: UserId(r.get(1)?),
        tenant: r.get::<_, Option<[u8; 16]>>(2)?.map(TenantId),
        scopes: r.get(3)?,
        created_at: r.get(4)?,
        last_seen_at: r.get(5)?,
        idle_expires_at: r.get(6)?,
        expires_at: r.get(7)?,
        idle_seconds: r.get(8)?,
        amr: r.get(9)?,
        csrf_hash: r.get(10)?,
    })
}

impl RegistryTx for LocalRegistryTx<'_> {
    fn tenant(&mut self, id: TenantId) -> Result<Option<TenantRow>, TenantError> {
        self.conn
            .cached_row(
                &format!("SELECT {TENANT_COLUMNS} FROM tenant WHERE id = ?1"),
                [id.0],
                tenant_row,
            )
            .optional()
            .map_err(tenant_io)?
            .transpose()
    }

    fn tenants(&mut self) -> Result<Vec<TenantRow>, TenantError> {
        let mut rows = self
            .conn
            .prepare_cached(&format!(
                "SELECT {TENANT_COLUMNS} FROM tenant ORDER BY name"
            ))
            .map_err(tenant_io)?;
        rows.query_map([], tenant_row)
            .map_err(tenant_io)?
            .map(|row| row.map_err(tenant_io)?)
            .collect()
    }

    fn name_taken(&mut self, name: &str) -> Result<bool, TenantError> {
        Ok(self
            .conn
            .cached_row("SELECT 1 FROM tenant WHERE name = ?1", [name], |_| Ok(()))
            .optional()
            .map_err(tenant_io)?
            .is_some())
    }

    fn insert_tenant(&mut self, row: &TenantRow) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "INSERT INTO tenant (id, name, retention, created_at, tenant_key_id,
                     wrapped_tenant_key, pending_wrapped_tenant_key, key_since, metadata,
                     role_cap, wrap_ref, wrapped_kek, pending_wrap_ref, pending_wrapped_kek)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    row.id.0,
                    row.name,
                    row.retention,
                    row.created_at,
                    row.tenant_key_id.bytes(),
                    row.wrapped,
                    row.pending,
                    row.key_since,
                    row.metadata,
                    row.role_cap,
                    row.kek.as_ref().map(|k| &k.wrap_ref),
                    row.kek.as_ref().map(|k| &k.blob),
                    row.pending_kek.as_ref().map(|k| &k.wrap_ref),
                    row.pending_kek.as_ref().map(|k| &k.blob),
                ],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn set_role_cap(&mut self, id: TenantId, cap: Option<&str>) -> Result<bool, TenantError> {
        let changed = self
            .conn
            .cached_run(
                "UPDATE tenant SET role_cap = ?2 WHERE id = ?1",
                params![id.0, cap],
            )
            .map_err(tenant_io)?;
        Ok(changed != 0)
    }

    fn set_metadata(&mut self, id: TenantId, level: Option<&str>) -> Result<bool, TenantError> {
        let changed = self
            .conn
            .cached_run(
                "UPDATE tenant SET metadata = ?2 WHERE id = ?1",
                params![id.0, level],
            )
            .map_err(tenant_io)?;
        Ok(changed != 0)
    }

    fn set_retention(
        &mut self,
        id: TenantId,
        retention: Option<&str>,
    ) -> Result<bool, TenantError> {
        let changed = self
            .conn
            .cached_run(
                "UPDATE tenant SET retention = ?2 WHERE id = ?1",
                params![id.0, retention],
            )
            .map_err(tenant_io)?;
        Ok(changed != 0)
    }

    /// The caller's drain shut out every writer: the data directory has
    /// one process that writes it.
    fn close_tenant(
        &mut self,
        _id: TenantId,
        _removal: crate::tenants::Removal,
    ) -> Result<Option<TenantError>, TenantError> {
        Ok(None)
    }

    fn delete_tenant(&mut self, id: TenantId, at: i64) -> Result<(), TenantError> {
        self.conn
            .cached_run("DELETE FROM tenant WHERE id = ?1", [id.0])
            .map_err(tenant_io)?;
        self.conn
            .cached_run(
                "UPDATE api_key SET revoked_at = ?2 WHERE tenant = ?1 AND revoked_at IS NULL",
                params![id.0, at],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn set_pending(
        &mut self,
        id: TenantId,
        pending: &[u8],
        kek: Option<&WrappedKek>,
    ) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "UPDATE tenant SET pending_wrapped_tenant_key = ?1, pending_wrap_ref = ?2,
                    pending_wrapped_kek = ?3 WHERE id = ?4",
                params![
                    pending,
                    kek.map(|k| &k.wrap_ref),
                    kek.map(|k| &k.blob),
                    id.0
                ],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn promote_pending(&mut self, id: TenantId, key: KeyId, at: i64) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "UPDATE tenant SET tenant_key_id = ?1,
                    wrapped_tenant_key = pending_wrapped_tenant_key,
                    pending_wrapped_tenant_key = NULL, key_since = ?2,
                    wrap_ref = pending_wrap_ref, wrapped_kek = pending_wrapped_kek,
                    pending_wrap_ref = NULL, pending_wrapped_kek = NULL
                 WHERE id = ?3",
                params![key.bytes(), at, id.0],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn master_wraps(&mut self, key: KeyId) -> Result<u64, TenantError> {
        let wraps: Option<i64> = self
            .conn
            .cached_row(
                "SELECT wraps FROM master_key_use WHERE master_key_id = ?1",
                [key.bytes()],
                |r| r.get(0),
            )
            .optional()
            .map_err(tenant_io)?;
        u64::try_from(wraps.unwrap_or(0)).map_err(tenant_io)
    }

    fn add_master_wrap(&mut self, key: KeyId, at: i64) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "INSERT INTO master_key_use (master_key_id, wraps, since) VALUES (?1, 1, ?2)
                 ON CONFLICT (master_key_id) DO UPDATE SET wraps = wraps + 1",
                params![key.bytes(), at],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn add_creating(&mut self, id: TenantId, at: i64) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "INSERT INTO pending_tenant (id, started_at) VALUES (?1, ?2)",
                params![id.0, at],
            )
            .map(drop)
            .map_err(tenant_io)
    }

    /// This process's clock, as for a catalog's pending rows.
    fn clock_now(&mut self, host: i64) -> Result<i64, TenantError> {
        Ok(host)
    }

    fn drop_creating(&mut self, id: TenantId) -> Result<bool, TenantError> {
        self.conn
            .cached_run("DELETE FROM pending_tenant WHERE id = ?1", [id.0])
            .map(|deleted| deleted > 0)
            .map_err(tenant_io)
    }

    fn creating(&mut self) -> Result<Vec<(TenantId, i64)>, TenantError> {
        let mut rows = self
            .conn
            .prepare_cached("SELECT id, started_at FROM pending_tenant ORDER BY id")
            .map_err(tenant_io)?;
        rows.query_map([], |r| {
            let id: Vec<u8> = r.get(0)?;
            Ok((id, r.get::<_, i64>(1)?))
        })
        .map_err(tenant_io)?
        .map(|row| {
            let (id, at) = row.map_err(tenant_io)?;
            let id: [u8; 16] = id.try_into().map_err(tenant_io)?;
            Ok((TenantId(id), at))
        })
        .collect()
    }

    fn master_since(&mut self, key: KeyId) -> Result<Option<i64>, TenantError> {
        self.conn
            .cached_row(
                "SELECT since FROM master_key_use WHERE master_key_id = ?1",
                [key.bytes()],
                |r| r.get(0),
            )
            .optional()
            .map_err(tenant_io)
    }

    fn key(&mut self, id: KeyId) -> Result<Option<KeyRow>, TenantError> {
        self.conn
            .cached_row(
                &format!("SELECT {KEY_COLUMNS} FROM api_key WHERE id = ?1"),
                [id.bytes()],
                key_row,
            )
            .optional()
            .map_err(tenant_io)
    }

    fn keys(&mut self, tenant: Option<TenantId>) -> Result<Vec<KeyRow>, TenantError> {
        let mut rows = self
            .conn
            .prepare_cached(&format!(
                "SELECT {KEY_COLUMNS} FROM api_key
                 WHERE ?1 IS NULL OR tenant = ?1 ORDER BY created_at, id"
            ))
            .map_err(tenant_io)?;
        rows.query_map([tenant.map(|t| t.0)], key_row)
            .map_err(tenant_io)?
            .map(|row| row.map_err(tenant_io))
            .collect()
    }

    fn insert_key(&mut self, row: &KeyRow) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                &format!(
                    "INSERT INTO api_key ({KEY_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
                ),
                params![
                    row.id.bytes(),
                    row.tenant.map(|t| t.0),
                    row.token_hash,
                    row.scopes,
                    row.label,
                    row.created_at,
                    row.revoked_at,
                    row.expires_at,
                    row.last_used_at,
                ],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn touch_key(&mut self, id: KeyId, at: i64) -> Result<bool, TenantError> {
        let changed = self
            .conn
            .cached_run(
                "UPDATE api_key SET last_used_at = ?2
                 WHERE id = ?1 AND (last_used_at IS NULL OR last_used_at < ?2)",
                params![id.bytes(), at],
            )
            .map_err(tenant_io)?;
        Ok(changed > 0)
    }

    fn revoke_key(&mut self, id: KeyId, at: i64) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "UPDATE api_key SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
                params![id.bytes(), at],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn user(&mut self, id: UserId) -> Result<Option<UserRow>, TenantError> {
        self.conn
            .cached_row(
                &format!("SELECT {USER_COLUMNS} FROM user_account WHERE id = ?1"),
                [id.0],
                user_row,
            )
            .optional()
            .map_err(tenant_io)
    }

    fn users(&mut self) -> Result<Vec<UserRow>, TenantError> {
        let mut rows = self
            .conn
            .prepare_cached(&format!(
                "SELECT {USER_COLUMNS} FROM user_account ORDER BY created_at, id"
            ))
            .map_err(tenant_io)?;
        rows.query_map([], user_row)
            .map_err(tenant_io)?
            .map(|row| row.map_err(tenant_io))
            .collect()
    }

    fn identity_taken(&mut self, issuer: &str, subject: &str) -> Result<bool, TenantError> {
        self.conn
            .cached_row(
                "SELECT count(*) > 0 FROM user_account
                 WHERE issuer = ?1 AND subject = ?2 AND deactivated_at IS NULL",
                params![issuer, subject],
                |r| r.get(0),
            )
            .map_err(tenant_io)
    }

    fn insert_user(&mut self, row: &UserRow) -> Result<(), TenantError> {
        let (issuer, subject) = match &row.identity {
            Some((issuer, subject)) => (Some(issuer), Some(subject)),
            None => (None, None),
        };
        self.conn
            .cached_run(
                &format!(
                    "INSERT INTO user_account ({USER_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6)"
                ),
                params![
                    row.id.0,
                    row.label,
                    issuer,
                    subject,
                    row.created_at,
                    row.deactivated_at,
                ],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn deactivate_user(&mut self, id: UserId, at: i64) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "UPDATE user_account SET deactivated_at = ?2
                 WHERE id = ?1 AND deactivated_at IS NULL",
                params![id.0, at],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn membership(
        &mut self,
        user: UserId,
        tenant: Option<TenantId>,
    ) -> Result<Option<MembershipRow>, TenantError> {
        self.conn
            .cached_row(
                &format!(
                    "SELECT {MEMBERSHIP_COLUMNS} FROM membership WHERE user = ?1 AND tenant IS ?2"
                ),
                params![user.0, tenant.map(|t| t.0)],
                membership_row,
            )
            .optional()
            .map_err(tenant_io)
    }

    fn memberships(&mut self) -> Result<Vec<MembershipRow>, TenantError> {
        let mut rows = self
            .conn
            .prepare_cached(&format!(
                "SELECT {MEMBERSHIP_COLUMNS} FROM membership ORDER BY user, granted_at, tenant"
            ))
            .map_err(tenant_io)?;
        rows.query_map([], membership_row)
            .map_err(tenant_io)?
            .map(|row| row.map_err(tenant_io))
            .collect()
    }

    fn insert_membership(&mut self, row: &MembershipRow) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                &format!("INSERT INTO membership ({MEMBERSHIP_COLUMNS}) VALUES (?1, ?2, ?3, ?4)"),
                params![
                    row.user.0,
                    row.tenant.map(|t| t.0),
                    row.roles,
                    row.granted_at
                ],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn set_roles(&mut self, row: &MembershipRow) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "UPDATE membership SET roles = ?3 WHERE user = ?1 AND tenant IS ?2",
                params![row.user.0, row.tenant.map(|t| t.0), row.roles],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_membership(
        &mut self,
        user: UserId,
        tenant: Option<TenantId>,
    ) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "DELETE FROM membership WHERE user = ?1 AND tenant IS ?2",
                params![user.0, tenant.map(|t| t.0)],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_memberships_of_user(&mut self, user: UserId) -> Result<(), TenantError> {
        self.conn
            .cached_run("DELETE FROM membership WHERE user = ?1", [user.0])
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_memberships_in(&mut self, tenant: TenantId) -> Result<(), TenantError> {
        self.conn
            .cached_run("DELETE FROM membership WHERE tenant = ?1", [tenant.0])
            .map_err(tenant_io)?;
        Ok(())
    }

    fn session(&mut self, id_hash: &[u8]) -> Result<Option<SessionRow>, TenantError> {
        self.conn
            .cached_row(
                &format!("SELECT {SESSION_COLUMNS} FROM session WHERE id_hash = ?1"),
                [id_hash],
                session_row,
            )
            .optional()
            .map_err(tenant_io)
    }

    fn insert_session(&mut self, row: &SessionRow) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                &format!(
                    "INSERT INTO session ({SESSION_COLUMNS})
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"
                ),
                params![
                    row.id_hash,
                    row.user.0,
                    row.tenant.map(|t| t.0),
                    row.scopes,
                    row.created_at,
                    row.last_seen_at,
                    row.idle_expires_at,
                    row.expires_at,
                    row.idle_seconds,
                    row.amr,
                    row.csrf_hash
                ],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn touch_session(
        &mut self,
        id_hash: &[u8],
        last_seen_at: i64,
        idle_expires_at: i64,
    ) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "UPDATE session SET last_seen_at = ?2, idle_expires_at = ?3 WHERE id_hash = ?1",
                params![id_hash, last_seen_at, idle_expires_at],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_session(&mut self, id_hash: &[u8]) -> Result<(), TenantError> {
        self.conn
            .cached_run("DELETE FROM session WHERE id_hash = ?1", [id_hash])
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_sessions_of_user(&mut self, user: UserId) -> Result<(), TenantError> {
        self.conn
            .cached_run("DELETE FROM session WHERE user = ?1", [user.0])
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_sessions_in(&mut self, tenant: TenantId) -> Result<(), TenantError> {
        self.conn
            .cached_run("DELETE FROM session WHERE tenant = ?1", [tenant.0])
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_sessions_ended(&mut self, at: i64) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "DELETE FROM session WHERE idle_expires_at <= ?1 OR expires_at <= ?1",
                [at],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn settings(&mut self, tenant: TenantId) -> Result<Vec<(String, String)>, TenantError> {
        let mut rows = self
            .conn
            .prepare_cached(
                "SELECT name, value FROM tenant_setting WHERE tenant = ?1 ORDER BY name",
            )
            .map_err(tenant_io)?;
        rows.query_map([tenant.0], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(tenant_io)?
            .map(|row| row.map_err(tenant_io))
            .collect()
    }

    fn all_settings(&mut self) -> Result<Vec<(TenantId, String, String)>, TenantError> {
        let mut rows = self
            .conn
            .prepare_cached("SELECT tenant, name, value FROM tenant_setting ORDER BY tenant, name")
            .map_err(tenant_io)?;
        rows.query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get(1)?, r.get(2)?)))
            .map_err(tenant_io)?
            .map(|row| {
                let (tenant, name, value) = row.map_err(tenant_io)?;
                let tenant = <[u8; 16]>::try_from(tenant).map_err(|_| TenantError::Io)?;
                Ok((TenantId(tenant), name, value))
            })
            .collect()
    }

    fn put_setting(
        &mut self,
        tenant: TenantId,
        name: &str,
        value: &str,
    ) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "INSERT INTO tenant_setting (tenant, name, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT (tenant, name) DO UPDATE SET value = excluded.value",
                params![tenant.0, name, value],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_setting(&mut self, tenant: TenantId, name: &str) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "DELETE FROM tenant_setting WHERE tenant = ?1 AND name = ?2",
                params![tenant.0, name],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_settings_in(&mut self, tenant: TenantId) -> Result<(), TenantError> {
        self.conn
            .cached_run("DELETE FROM tenant_setting WHERE tenant = ?1", [tenant.0])
            .map_err(tenant_io)?;
        Ok(())
    }

    fn limits(&mut self, tenant: TenantId) -> Result<Vec<(String, String)>, TenantError> {
        let mut rows = self
            .conn
            .prepare_cached("SELECT name, value FROM tenant_limit WHERE tenant = ?1 ORDER BY name")
            .map_err(tenant_io)?;
        rows.query_map([tenant.0], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(tenant_io)?
            .map(|row| row.map_err(tenant_io))
            .collect()
    }

    fn all_limits(&mut self) -> Result<Vec<(TenantId, String, String)>, TenantError> {
        let mut rows = self
            .conn
            .prepare_cached("SELECT tenant, name, value FROM tenant_limit ORDER BY tenant, name")
            .map_err(tenant_io)?;
        rows.query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get(1)?, r.get(2)?)))
            .map_err(tenant_io)?
            .map(|row| {
                let (tenant, name, value) = row.map_err(tenant_io)?;
                let tenant = <[u8; 16]>::try_from(tenant).map_err(|_| TenantError::Io)?;
                Ok((TenantId(tenant), name, value))
            })
            .collect()
    }

    fn put_limit(&mut self, tenant: TenantId, name: &str, value: &str) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "INSERT INTO tenant_limit (tenant, name, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT (tenant, name) DO UPDATE SET value = excluded.value",
                params![tenant.0, name, value],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_limit(&mut self, tenant: TenantId, name: &str) -> Result<(), TenantError> {
        self.conn
            .cached_run(
                "DELETE FROM tenant_limit WHERE tenant = ?1 AND name = ?2",
                params![tenant.0, name],
            )
            .map_err(tenant_io)?;
        Ok(())
    }

    fn delete_limits_in(&mut self, tenant: TenantId) -> Result<(), TenantError> {
        self.conn
            .cached_run("DELETE FROM tenant_limit WHERE tenant = ?1", [tenant.0])
            .map_err(tenant_io)?;
        Ok(())
    }

    fn record_times(&mut self, action: Action, status: u16) -> Result<Vec<String>, TenantError> {
        let mut rows = self
            .conn
            .prepare_cached("SELECT at FROM audit WHERE action = ?1 AND status = ?2")
            .map_err(tenant_io)?;
        rows.query_map(params![action.as_str(), status], |r| r.get(0))
            .map_err(tenant_io)?
            .map(|row| row.map_err(tenant_io))
            .collect()
    }

    fn newest_with_target(
        &mut self,
        action: Action,
        status: u16,
    ) -> Result<Option<i64>, TenantError> {
        self.conn
            .cached_row(
                "SELECT max(seq) FROM audit
                 WHERE action = ?1 AND status = ?2 AND target IS NOT NULL",
                params![action.as_str(), status],
                |r| r.get(0),
            )
            .map_err(tenant_io)
    }

    fn record(&mut self, entry: &Entry, now: OffsetDateTime) -> Result<(), AuditError> {
        audit::record(&self.conn, Log::Admin, entry, now)
    }

    fn count(&mut self, entry: &Entry, now: OffsetDateTime) -> Result<(), AuditError> {
        audit::count(&self.conn, Log::Admin, entry, now)
    }

    fn checkpoint(
        &mut self,
        job: &audit::tree::Job,
        now: OffsetDateTime,
    ) -> Result<audit::tree::Outcome, AuditError> {
        audit::local_tree::checkpoint(&self.conn, Log::Admin, job, now)
    }

    fn deployment(&mut self) -> Result<Option<[u8; 16]>, AuditError> {
        audit::local_tree::deployment(&self.conn)
    }

    fn make_deployment(&mut self, id: [u8; 16]) -> Result<[u8; 16], AuditError> {
        audit::local_tree::make_deployment(&self.conn, id)
    }

    fn newest_server_checkpoint(
        &mut self,
    ) -> Result<Option<audit::server::StoredServer>, AuditError> {
        audit::local_tree::newest_server(&self.conn)
    }

    fn server_checkpoint_at(
        &mut self,
        n: u64,
    ) -> Result<Option<audit::server::StoredServer>, AuditError> {
        audit::local_tree::server_at(&self.conn, n)
    }

    fn server_checkpoints(&mut self) -> Result<Vec<audit::server::StoredServer>, AuditError> {
        audit::local_tree::server_checkpoints(&self.conn)
    }

    fn checkpoints(&mut self, after: u64) -> Result<Vec<audit::tree::Stored>, AuditError> {
        audit::local_tree::checkpoints(&self.conn, after)
    }

    fn checkpoint_keys(&mut self) -> Result<Vec<audit::tree::PublicKey>, AuditError> {
        audit::local_tree::keys(&self.conn)
    }

    fn add_server_checkpoint(
        &mut self,
        stored: &audit::server::StoredServer,
    ) -> Result<(), AuditError> {
        audit::local_tree::add_server(&self.conn, stored)
    }

    fn server_signer(
        &mut self,
        scheme: audit::checkpoint::SignatureScheme,
        now: OffsetDateTime,
    ) -> Result<audit::checkpoint::Signer, AuditError> {
        audit::local_tree::signer(&self.conn, Log::Admin, scheme, now)
    }

    fn count_many(
        &mut self,
        entry: &Entry,
        now: OffsetDateTime,
        times: u64,
    ) -> Result<(), AuditError> {
        audit::count_many(&self.conn, Log::Admin, entry, now, times)
    }

    fn audit_lines(
        &mut self,
        after: i64,
        limit: Option<u32>,
        out: &mut dyn Write,
    ) -> Result<(), AuditError> {
        match limit {
            Some(limit) => audit::page(&self.conn, &audit::AuditQuery { after, limit }, out),
            None => audit::export(&self.conn, Some(after), out),
        }
    }

    fn commit(mut self: Box<Self>) -> Result<(), CommitError> {
        #[cfg(test)]
        if let Some(outcome) = injected(&self.conn, self.fault) {
            self.open = false;
            return outcome;
        }
        let outcome = end(&self.conn);
        self.open = outcome == Err(CommitError::RolledBack) && !self.conn.is_autocommit();
        outcome
    }
}

/// Each tenant's directory under `<data>/tenants`: its catalog file and
/// its objects directory.
pub struct LocalTenantSpace {
    tenants: PathBuf,
    fs: Arc<dyn Fs>,
    objects: ObjectPlace,
    /// What opening a tenant catalog of an older schema does.
    upgrade: catalog::Upgrade,
}

impl LocalTenantSpace {
    /// The space under `<data>/tenants`, made if new and made durable,
    /// with each tenant's objects kept in `objects`.
    #[cfg(test)]
    pub(crate) fn open(
        data: &Path,
        fs: Arc<dyn Fs>,
        objects: ObjectPlace,
    ) -> Result<LocalTenantSpace, RegistryError> {
        LocalTenantSpace::open_as(data, fs, objects, catalog::Upgrade::Migrate)
    }

    /// The space as `open` makes it, whose tenant catalogs of an older
    /// schema are migrated or refused as `upgrade` says.
    pub(crate) fn open_as(
        data: &Path,
        fs: Arc<dyn Fs>,
        objects: ObjectPlace,
        upgrade: catalog::Upgrade,
    ) -> Result<LocalTenantSpace, RegistryError> {
        let tenants = data.join("tenants");
        fs.create_dir_all(&tenants)
            .map_err(|e| RegistryError::failed(OpenStep::MakeTenantsDir, tenants.clone(), e))?;
        fs.sync_dir(data)
            .map_err(|e| RegistryError::failed(OpenStep::SyncDataDir, data.to_path_buf(), e))?;
        Ok(LocalTenantSpace {
            tenants,
            fs,
            objects,
            upgrade,
        })
    }

    fn dir(&self, id: TenantId) -> PathBuf {
        self.tenants.join(id.to_string())
    }

    fn catalog(&self, id: TenantId) -> PathBuf {
        self.dir(id).join("catalog.sqlite")
    }

    /// Opens the tenant's Store without recovery, making its catalog if it
    /// is new.
    fn opened(
        &self,
        id: TenantId,
        key: Key,
        recovery: Option<crate::store::pending::Writers>,
        clock: Arc<dyn Clock>,
    ) -> Result<Store, OpenError> {
        let durability = durability_of(recovery);
        match &self.objects {
            ObjectPlace::Local => Store::open_as(
                &self.dir(id),
                id,
                key,
                self.fs.clone(),
                clock,
                durability,
                self.upgrade,
            ),
            #[cfg(feature = "s3")]
            ObjectPlace::S3(s3) => {
                let catalog_key = envelope::catalog_key(&key).map_err(|_| StoreError::Io)?;
                let catalog = LocalCatalog::open_as(
                    &self.catalog(id),
                    catalog_key,
                    &*self.fs,
                    durability,
                    Log::Tenant(id),
                    self.upgrade,
                )?;
                Store::open_on(
                    id,
                    key,
                    Box::new(catalog),
                    Arc::new(s3.tenant(id)),
                    Some(Arc::new(s3.packs(id))),
                    self.fs.clone(),
                    clock,
                    None,
                )
            }
        }
    }
}

impl TenantSpace for LocalTenantSpace {
    /// The directory and its catalog are made, and made durable: the
    /// directory's entry in `tenants/` by syncing it.
    fn make(&self, id: TenantId, key: Key, clock: Arc<dyn Clock>) -> Result<(), OpenError> {
        let dir = self.dir(id);
        self.fs.create_dir_all(&dir).map_err(|_| StoreError::Io)?;
        let alone = crate::store::pending::Writers::None;
        self.opened(id, key, Some(alone), clock)?.recover(alone)?;
        self.fs
            .sync_dir(&self.tenants)
            .map_err(|_| StoreError::Io)?;
        Ok(())
    }

    /// SQLite makes a file that is not there, and takes an empty one for a
    /// new database. Such a catalog would open with no row, and recovery
    /// would then remove every object of the tenant as a leftover, so both
    /// are refused here. A catalog made by [`TenantSpace::make`] is never
    /// empty: its first page is written as it is set to WAL.
    fn open_unrecovered(
        &self,
        id: TenantId,
        key: Key,
        recovery: Option<crate::store::pending::Writers>,
        clock: Arc<dyn Clock>,
    ) -> Result<Store, OpenError> {
        match std::fs::metadata(self.catalog(id)) {
            Ok(file) if file.len() == 0 => return Err(catalog::CatalogError::Missing(id).into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(catalog::CatalogError::Missing(id).into());
            }
            // Any other error is the open's to name.
            Ok(_) | Err(_) => {}
        }
        self.opened(id, key, recovery, clock)
    }

    fn stamp(&self, id: TenantId) -> Option<Stamp> {
        use std::os::unix::fs::MetadataExt as _;
        let look = |name: &str| match std::fs::metadata(self.dir(id).join(name)) {
            Ok(m) => Some(Some((m.ino(), m.len(), m.mtime(), m.mtime_nsec()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(None),
            Err(_) => None,
        };
        Some(Stamp([
            look("catalog.sqlite")?,
            look("catalog.sqlite-wal")?,
        ]))
    }

    /// A name that is not a tenant id is not ours and is left out. With
    /// a bucket, a tenant that has objects there but no directory here is
    /// present too: a create or removal cut off part way leaves one.
    fn present(&self) -> Result<Vec<TenantId>, TenantError> {
        let mut ids: Vec<TenantId> = self
            .fs
            .list(&self.tenants)
            .map_err(tenant_io)?
            .iter()
            .filter_map(|name| name.to_str().and_then(TenantId::parse))
            .collect();
        #[cfg(feature = "s3")]
        if let ObjectPlace::S3(s3) = &self.objects {
            ids.extend(s3.tenants().map_err(tenant_io)?);
        }
        ids.sort_by_key(|id| id.0);
        ids.dedup();
        Ok(ids)
    }

    /// The bucket's objects go first: a directory left behind is found and
    /// removed at the next start, as is a tenant with objects but no
    /// directory.
    fn remove(&self, id: TenantId) -> Result<(), TenantError> {
        match &self.objects {
            ObjectPlace::Local => self.fs.remove_dir_all(&self.dir(id)).map_err(tenant_io),
            #[cfg(feature = "s3")]
            ObjectPlace::S3(s3) => {
                s3.remove_tenant(id).map_err(tenant_io)?;
                match self.fs.remove_dir_all(&self.dir(id)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(tenant_io(e)),
                    _ => Ok(()),
                }
            }
        }
    }

    fn catalog_under(&self, id: TenantId, old: &Key, new: &Key) -> Result<Under, TenantError> {
        let path = self.catalog(id);
        match catalog::open(&path, old, "") {
            Ok(conn) => {
                drop(conn);
                Ok(Under::Old)
            }
            Err(catalog::CatalogError::WrongKey) => {
                drop(catalog::open(&path, new, "").map_err(tenant_io)?);
                Ok(Under::New)
            }
            Err(e) => Err(tenant_io(e)),
        }
    }

    /// The data directory's lock keeps every other process out for the
    /// whole rotation, so no version is stored after the last rewrap and
    /// there is none to count.
    fn reseal(
        &self,
        id: TenantId,
        old: &Key,
        new: &Key,
        _wrapped: KeyId,
    ) -> Result<(), TenantError> {
        catalog::reencrypt(&self.catalog(id), old, new).map_err(tenant_io)
    }
}

fn tenant_io<E>(_: E) -> TenantError {
    TenantError::Io
}

/// Moves the root of the local registry in `dir`, as
/// `tenants::rekey_root` describes.
pub(crate) fn rekey_root(
    dir: &Path,
    from: &dyn crate::key_wrap::KeyWrap,
    to: &dyn crate::key_wrap::KeyWrap,
    to_root: Option<&[u8]>,
    now: OffsetDateTime,
    stop: Option<crate::tenants::MasterStep>,
) -> Result<crate::tenants::Moved, TenantError> {
    use crate::tenants::{MasterStep, Moved};
    let stop_after = |step| match stop == Some(step) {
        true => Err(TenantError::Io),
        false => Ok(()),
    };
    let path = dir.join("server.sqlite");
    let next = dir.join(NEXT_ROOT_FILE);
    let old_catalog = envelope::catalog_key(from.root()).map_err(tenant_io)?;
    let new_catalog = envelope::catalog_key(to.root()).map_err(tenant_io)?;
    match catalog::open(&path, &old_catalog, "") {
        Ok(conn) => drop(conn),
        // A run stopped after its rename left server.sqlite under the new
        // root: at most the root file is left to put in place.
        Err(catalog::CatalogError::WrongKey) => {
            return match catalog::open(&path, &new_catalog, "") {
                Ok(conn) => {
                    drop(conn);
                    place_root(dir, to_root.is_some())?;
                    Ok(Moved::Already)
                }
                Err(catalog::CatalogError::WrongKey) => Err(TenantError::WrongKey),
                Err(e) => Err(tenant_io(e)),
            };
        }
        Err(e) => return Err(tenant_io(e)),
    }
    if let Some(root) = to_root {
        // The directory too: once server.sqlite is replaced, this file is
        // the only copy of the root key it is under.
        write_synced(&next, root)
            .and_then(|()| sync_dir(dir))
            .map_err(tenant_io)?;
    }
    let copy = catalog::copy_under(&path, &old_catalog, &new_catalog).map_err(tenant_io)?;
    stop_after(MasterStep::Copied)?;
    let moved = {
        let mut conn = catalog::open(&copy, &new_catalog, "").map_err(tenant_io)?;
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(tenant_io)?;
        let rows: Vec<MovedRow> = tx
            .prepare_cached(
                "SELECT id, wrapped_tenant_key, wrap_ref, wrapped_kek, \
                 pending_wrapped_tenant_key, pending_wrap_ref, pending_wrapped_kek FROM tenant",
            )
            .map_err(tenant_io)?
            .query_map([], |r| {
                Ok(MovedRow {
                    id: TenantId(r.get(0)?),
                    wrapped: r.get(1)?,
                    kek: (r.get(2)?, r.get(3)?),
                    pending: r.get(4)?,
                    pending_kek: (r.get(5)?, r.get(6)?),
                })
            })
            .map_err(tenant_io)?
            .collect::<Result<_, _>>()
            .map_err(tenant_io)?;
        let mut wraps = 0_i64;
        let tenants = u64::try_from(rows.len()).map_err(tenant_io)?;
        for row in rows {
            let id = row.id;
            let again = |wrapped: &[u8], kek: (Option<String>, Option<Vec<u8>>)| {
                let kek = super::kek_of(kek.0, kek.1)?;
                let key = from.unwrap(id, wrapped, kek.as_ref()).map_err(tenant_io)?;
                to.wrap(id, &key).map_err(tenant_io)
            };
            let current = again(&row.wrapped, row.kek)?;
            let pending = row
                .pending
                .as_deref()
                .map(|p| again(p, row.pending_kek))
                .transpose()?;
            wraps += 1 + i64::from(pending.is_some());
            let (pending_key, pending_kek) = match pending {
                Some(p) => (Some(p.key), p.kek),
                None => (None, None),
            };
            tx.cached_run(
                "UPDATE tenant SET wrapped_tenant_key = ?1, wrap_ref = ?2, wrapped_kek = ?3,
                 pending_wrapped_tenant_key = ?4, pending_wrap_ref = ?5, pending_wrapped_kek = ?6
                 WHERE id = ?7",
                params![
                    current.key,
                    current.kek.as_ref().map(|k| &k.wrap_ref),
                    current.kek.as_ref().map(|k| &k.blob),
                    pending_key,
                    pending_kek.as_ref().map(|k| &k.wrap_ref),
                    pending_kek.as_ref().map(|k| &k.blob),
                    id.0
                ],
            )
            .map_err(tenant_io)?;
        }
        tx.cached_run("DELETE FROM master_key_use", [])
            .map_err(tenant_io)?;
        tx.cached_run(
            "INSERT INTO master_key_use (master_key_id, wraps, since) VALUES (?1, ?2, ?3)",
            params![to.key_id().bytes(), wraps, nanos(now)],
        )
        .map_err(tenant_io)?;
        let entry = Entry {
            actor: Actor::Cli,
            action: Action::RekeyMaster,
            target: None,
            version: None,
            status: 200,
        };
        audit::record(&tx, Log::Admin, &entry, now).map_err(|_| TenantError::AuditFailed)?;
        tx.commit().map_err(tenant_io)?;
        tenants
    };
    stop_after(MasterStep::Rewrapped)?;
    catalog::replace(&path, &copy).map_err(tenant_io)?;
    stop_after(MasterStep::Renamed)?;
    place_root(dir, to_root.is_some())?;
    Ok(Moved::Tenants(moved))
}

/// The root file a move writes before its copy of server.sqlite, and
/// renames over registry.key once the copy has replaced server.sqlite.
pub(crate) const NEXT_ROOT_FILE: &str = "registry.key.next";

/// Whether server.sqlite in `dir` opens under `root`'s catalog key.
pub(crate) fn registry_under(dir: &Path, root: &Key) -> Result<bool, TenantError> {
    let key = envelope::catalog_key(root).map_err(tenant_io)?;
    match catalog::open(&dir.join("server.sqlite"), &key, "") {
        Ok(conn) => {
            drop(conn);
            Ok(true)
        }
        Err(catalog::CatalogError::WrongKey) => Ok(false),
        Err(e) => Err(tenant_io(e)),
    }
}

/// A tenant's row as a move of the root reads it.
struct MovedRow {
    id: TenantId,
    wrapped: Vec<u8>,
    kek: (Option<String>, Option<Vec<u8>>),
    pending: Option<Vec<u8>>,
    pending_kek: (Option<String>, Option<Vec<u8>>),
}

/// Puts the root file of a finished move in place: registry.key.next over
/// registry.key when a key backend wraps the new root (`wrapped`), else
/// registry.key removed, with any registry.key.next a stopped move to a
/// key backend left. Each is synced with the directory; one already
/// done is done.
fn place_root(dir: &Path, wrapped: bool) -> Result<(), TenantError> {
    let root = dir.join(crate::tenants::ROOT_FILE);
    let next = dir.join(NEXT_ROOT_FILE);
    let changed = if wrapped {
        match std::fs::rename(&next, &root) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && root.exists() => false,
            Err(e) => return Err(tenant_io(e)),
        }
    } else {
        let mut changed = false;
        for file in [&root, &next] {
            match std::fs::remove_file(file) {
                Ok(()) => changed = true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(tenant_io(e)),
            }
        }
        changed
    };
    if changed {
        sync_dir(dir).map_err(tenant_io)?;
    }
    Ok(())
}

/// Writes the registry root's `key-wrap` blob of a new data directory to
/// registry.key in `dir`, synced with the directory, before server.sqlite
/// is made under the root.
pub(crate) fn write_root(dir: &Path, blob: &[u8]) -> std::io::Result<()> {
    write_synced(&dir.join(crate::tenants::ROOT_FILE), blob)?;
    sync_dir(dir)
}

/// Makes the entries of `dir` durable.
fn sync_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

/// Writes `bytes` to `path`, replacing what is there, mode 0600, synced.
fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Commits the transaction open on `conn`. A COMMIT that fails while the
/// transaction is still open kept nothing, and the transaction's drop
/// rolls it back; one that fails with the transaction gone may have been
/// kept.
fn end(conn: &Connection) -> Result<(), CommitError> {
    match conn.cached_run("COMMIT", []) {
        Ok(_) => Ok(()),
        Err(_) if !conn.is_autocommit() => Err(CommitError::RolledBack),
        Err(_) => Err(CommitError::Unknown),
    }
}

/// In tests, the commit fault set for this commit, if any: Unknown commits
/// and reports failure; RolledBack rolls back.
#[cfg(test)]
fn injected(
    conn: &Connection,
    fault: &Mutex<Option<(usize, CommitError)>>,
) -> Option<Result<(), CommitError>> {
    let mut fault = fault.lock().expect("fault");
    match *fault {
        Some((1, how)) => {
            *fault = None;
            let sql = match how {
                CommitError::Unknown => "COMMIT",
                CommitError::RolledBack => "ROLLBACK",
            };
            conn.execute_batch(sql).expect("ends the transaction");
            Some(Err(how))
        }
        Some((nth, how)) => {
            *fault = Some((nth - 1, how));
            None
        }
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::fs::OsFs;

    /// The catalog key under `parent`: the same key at each call.
    fn under(parent: &Key) -> Key {
        envelope::catalog_key(parent).expect("a catalog key")
    }

    /// A new tenant catalog in `dir`, and the key its catalog key is
    /// derived from.
    fn tenant_catalog(dir: &tempfile::TempDir) -> (std::path::PathBuf, Key, LocalCatalog) {
        let path = dir.path().join("catalog.sqlite");
        let key = Key::generate().expect("a key");
        let catalog = LocalCatalog::open(
            &path,
            under(&key),
            &OsFs,
            Durability::Group,
            crate::audit::testing::LOG,
        )
        .expect("the catalog opens");
        (path, key, catalog)
    }

    /// Whether the catalog at `conn` has a table `name`.
    fn has_table(conn: &Connection, name: &str) -> bool {
        conn.query_row(
            "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |r| r.get(0),
        )
        .expect("reads the schema")
    }

    #[test]
    fn each_hold_of_the_connection_is_timed_by_its_class() {
        use crate::holds::tests::holds;
        use crate::store::tests::logged;
        use std::time::Duration;
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, mut catalog) = tenant_catalog(&dir);
        catalog.holds = holds(Duration::ZERO, Duration::from_secs(3600));
        type Work = fn(&LocalCatalog);
        let cases: [(&str, Work); 4] = [
            ("write", |c| {
                let mut tx = c.immediate().expect("a write");
                tx.add_pending(VersionId([0x01; 16]), 1).expect("adds");
                tx.commit().expect("commits");
            }),
            ("read", |c| {
                c.snapshot().expect("a snapshot").end().expect("ends");
            }),
            ("WAL checkpoint", |c| c.recover().expect("recovers")),
            ("copy", |c| {
                let mut out = Vec::new();
                c.export(0, &mut out).expect("exports");
            }),
        ];
        for (class, work) in cases {
            let ((), text) = logged(|| work(&catalog));
            assert_eq!(text.lines().count(), 1, "{class}: one hold: {text}");
            assert!(
                text.contains(&format!("job=\"request\" class=\"{class}\"")),
                "{class}: the class of the work: {text}"
            );
        }
    }

    #[test]
    fn a_new_tenant_catalog_has_no_pending_write() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.snapshot().expect("a snapshot");
        assert_eq!(tx.pending().expect("reads"), vec![], "no write is pending");
    }

    #[test]
    fn a_pending_write_reads_back_with_its_time_until_it_is_dropped() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let version = VersionId::generate();
        let mut tx = catalog.immediate().expect("a write");
        tx.add_pending(version, 42).expect("adds the row");
        tx.commit().expect("commits");
        let mut tx = catalog.immediate().expect("a write");
        assert_eq!(
            tx.pending().expect("reads"),
            vec![(version, 42)],
            "the pending row, with the time its write began"
        );
        assert!(
            tx.drop_pending(version).expect("drops"),
            "the row was there"
        );
        assert_eq!(tx.pending().expect("reads"), vec![], "no row is left");
        assert!(
            !tx.drop_pending(version).expect("drops"),
            "a second drop finds no row"
        );
    }

    #[test]
    fn pending_writes_read_back_by_version_id() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.immediate().expect("a write");
        let high = VersionId([0xff; 16]);
        let low = VersionId([0x01; 16]);
        tx.add_pending(high, 1).expect("adds");
        tx.add_pending(low, 2).expect("adds");
        assert_eq!(
            tx.pending().expect("reads"),
            vec![(low, 2), (high, 1)],
            "by version id"
        );
    }

    #[test]
    fn a_second_pending_row_for_one_version_is_refused() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let version = VersionId::generate();
        let mut tx = catalog.immediate().expect("a write");
        tx.add_pending(version, 1).expect("adds");
        assert!(
            matches!(tx.add_pending(version, 2), Err(StoreError::Io)),
            "a version's write begins once"
        );
    }

    #[test]
    fn a_pending_row_of_a_rolled_back_write_is_not_kept() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.immediate().expect("a write");
        tx.add_pending(VersionId::generate(), 1).expect("adds");
        drop(tx);
        let mut tx = catalog.snapshot().expect("a snapshot");
        assert_eq!(tx.pending().expect("reads"), vec![], "nothing committed");
    }

    #[test]
    fn a_pending_row_keeps_a_time_at_either_end_of_the_range() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.immediate().expect("a write");
        let (a, b) = (VersionId([0x01; 16]), VersionId([0x02; 16]));
        tx.add_pending(a, i64::MIN).expect("adds");
        tx.add_pending(b, i64::MAX).expect("adds");
        assert_eq!(
            tx.pending().expect("reads"),
            vec![(a, i64::MIN), (b, i64::MAX)],
            "both ends of the range read back"
        );
    }

    #[test]
    fn the_pending_table_is_not_in_the_file_and_the_version_stays() {
        let dir = tempfile::tempdir().expect("a directory");
        let (path, key, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.immediate().expect("a write");
        tx.add_pending(VersionId::generate(), 1).expect("adds");
        tx.commit().expect("commits");
        let conn = catalog::open(&path, &under(&key), "").expect("a second connection");
        assert!(
            !has_table(&conn, "pending_write"),
            "the file's schema has no pending table"
        );
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("the version");
        assert_eq!(
            version,
            catalog::SCHEMA_VERSION,
            "the catalog's schema version is this build's: the pending table changes none"
        );
    }

    #[test]
    fn a_pending_row_goes_with_the_catalog_that_added_it() {
        let dir = tempfile::tempdir().expect("a directory");
        let (path, key, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.immediate().expect("a write");
        tx.add_pending(VersionId::generate(), 1).expect("adds");
        tx.add_wrap(KeyId([7; 8])).expect("a row of the file");
        tx.commit().expect("commits");
        drop(catalog);
        let catalog = LocalCatalog::open(
            &path,
            under(&key),
            &OsFs,
            Durability::Group,
            crate::audit::testing::LOG,
        )
        .expect("opens again");
        let mut tx = catalog.snapshot().expect("a snapshot");
        assert_eq!(
            tx.pending().expect("reads"),
            vec![],
            "a new process has no write under way"
        );
        assert_eq!(tx.wraps(KeyId([7; 8])).expect("reads"), 1, "the file's row");
    }

    #[test]
    fn a_new_tenant_catalog_has_no_pending_file() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.snapshot().expect("a snapshot");
        assert_eq!(
            tx.pending_files().expect("reads"),
            vec![],
            "no pack file is being written"
        );
    }

    #[test]
    fn a_pending_file_reads_back_with_its_time_until_it_is_dropped() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let file = FileId::generate();
        let mut tx = catalog.immediate().expect("a write");
        tx.add_pending_file(file, 42).expect("adds the row");
        tx.commit().expect("commits");
        let mut tx = catalog.immediate().expect("a write");
        assert_eq!(
            tx.pending_files().expect("reads"),
            vec![(file, 42)],
            "the pending row, with the time the file's writing began"
        );
        assert_eq!(
            tx.pending().expect("reads"),
            vec![],
            "a pending file is no pending write"
        );
        assert!(
            tx.drop_pending_file(file).expect("drops"),
            "the row was there"
        );
        assert_eq!(tx.pending_files().expect("reads"), vec![], "no row is left");
        assert!(
            !tx.drop_pending_file(file).expect("drops"),
            "a second drop finds no row"
        );
    }

    #[test]
    fn pending_files_read_back_by_file_id() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.immediate().expect("a write");
        let (high, low) = (FileId([0xff; 16]), FileId([0x01; 16]));
        tx.add_pending_file(high, 1).expect("adds");
        tx.add_pending_file(low, 2).expect("adds");
        assert_eq!(
            tx.pending_files().expect("reads"),
            vec![(low, 2), (high, 1)],
            "by file id"
        );
    }

    #[test]
    fn a_second_pending_row_for_one_file_is_refused() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let file = FileId::generate();
        let mut tx = catalog.immediate().expect("a write");
        tx.add_pending_file(file, 1).expect("adds");
        assert!(
            matches!(tx.add_pending_file(file, 2), Err(StoreError::Io)),
            "a file's writing begins once"
        );
    }

    #[test]
    fn a_pending_file_row_of_a_rolled_back_transaction_is_not_kept() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.immediate().expect("a write");
        tx.add_pending_file(FileId::generate(), 1).expect("adds");
        drop(tx);
        let mut tx = catalog.snapshot().expect("a snapshot");
        assert_eq!(
            tx.pending_files().expect("reads"),
            vec![],
            "nothing committed"
        );
    }

    #[test]
    fn the_pending_file_table_is_not_in_the_file_and_goes_with_the_catalog() {
        let dir = tempfile::tempdir().expect("a directory");
        let (path, key, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.immediate().expect("a write");
        tx.add_pending_file(FileId::generate(), 1).expect("adds");
        tx.commit().expect("commits");
        let conn = catalog::open(&path, &under(&key), "").expect("a second connection");
        assert!(
            !has_table(&conn, "pending_file"),
            "the file's schema has no pending file table"
        );
        drop(conn);
        drop(catalog);
        let catalog = LocalCatalog::open(
            &path,
            under(&key),
            &OsFs,
            Durability::Group,
            crate::audit::testing::LOG,
        )
        .expect("opens again");
        let mut tx = catalog.snapshot().expect("a snapshot");
        assert_eq!(
            tx.pending_files().expect("reads"),
            vec![],
            "a new process has no pack file under way"
        );
    }

    #[test]
    fn a_registry_has_no_pending_table() {
        let dir = tempfile::tempdir().expect("a directory");
        let key = Key::generate().expect("a key");
        drop(LocalRegistry::open(dir.path(), under(&key)).expect("a registry"));
        let path = dir.path().join("server.sqlite");
        let conn = catalog::open(&path, &under(&key), "").expect("opens");
        assert!(
            !has_table(&conn, "pending_write"),
            "a registry has no pending table"
        );
    }

    #[test]
    fn a_backup_of_a_catalog_holds_no_pending_row() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, key, catalog) = tenant_catalog(&dir);
        let mut tx = catalog.immediate().expect("a write");
        tx.add_pending(VersionId::generate(), 1).expect("adds");
        tx.commit().expect("commits");
        let copy = dir.path().join("copy.sqlite");
        catalog.backup_into(&copy).expect("backs up");
        let conn = catalog::open(&copy, &under(&key), "").expect("opens the copy");
        assert!(
            !has_table(&conn, "pending_write"),
            "the copy has no pending table"
        );
    }

    /// Only an absent file is a missing object; every other error the
    /// system gives is a failure of the storage, as S3's are.
    #[test]
    fn only_an_absent_file_is_a_missing_object() {
        assert!(
            matches!(
                object_error(std::io::Error::from_raw_os_error(libc::ENOENT)),
                ObjectError::Missing
            ),
            "ENOENT is a missing object"
        );
        for errno in [libc::EIO, libc::EACCES, libc::EISDIR, libc::ENOSPC] {
            match object_error(std::io::Error::from_raw_os_error(errno)) {
                ObjectError::Io(e) => {
                    assert_eq!(e.raw_os_error(), Some(errno), "errno {errno} is kept");
                }
                other => panic!("errno {errno} is a failure of the storage: {other:?}"),
            }
        }
    }

    /// An object file the process may not read is a storage failure, with
    /// the system's error, not a missing object.
    #[test]
    fn an_object_file_the_process_may_not_read_is_a_failure_not_missing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let objects = LocalObjects::new(dir.path().to_owned(), Arc::new(OsFs));
        let version = VersionId::generate();
        objects.put(version, b"sealed bytes".to_vec()).expect("put");
        let name = version.to_string();
        let file = dir.path().join(&name[..2]).join(&name);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        let read = objects.get(version);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        match read {
            Err(ObjectError::Io(e)) => {
                assert_eq!(
                    e.kind(),
                    std::io::ErrorKind::PermissionDenied,
                    "the system's error: {e}"
                );
            }
            Err(e) => panic!("a file that is there is not missing: {e}"),
            Ok(_) => panic!("read a file without permission: is the test run as root?"),
        }
        assert_eq!(
            objects.get(version).expect("reads once allowed"),
            b"sealed bytes",
            "the file reads back once it may be read"
        );
        std::fs::remove_file(&file).expect("remove");
        assert!(
            matches!(objects.get(version), Err(ObjectError::Missing)),
            "a removed file is a missing object"
        );
    }

    /// A tenant catalog in a crash filesystem's root, whose WAL syncs the
    /// filesystem holds, fails and counts.
    struct Synced {
        dir: tempfile::TempDir,
        fs: Arc<crate::fs::CrashFs>,
        key: Key,
        catalog: LocalCatalog,
    }

    impl Synced {
        fn path(&self) -> PathBuf {
            self.dir.path().join("catalog.sqlite")
        }

        fn wal(&self) -> PathBuf {
            self.dir.path().join("catalog.sqlite-wal")
        }

        fn syncs(&self) -> usize {
            self.fs.syncs(&self.wal())
        }

        /// Another catalog on the same file, as another process opens it.
        fn open(&self, durability: Durability) -> LocalCatalog {
            LocalCatalog::open(
                &self.path(),
                under(&self.key),
                &*self.fs,
                durability,
                crate::audit::testing::LOG,
            )
            .expect("opens again")
        }
    }

    fn synced(durability: Durability) -> Synced {
        let dir = tempfile::tempdir().expect("a directory");
        let fs = Arc::new(crate::fs::CrashFs::new(dir.path()));
        let key = Key::generate().expect("a key");
        let catalog = LocalCatalog::open(
            &dir.path().join("catalog.sqlite"),
            under(&key),
            &*fs,
            durability,
            crate::audit::testing::LOG,
        )
        .expect("the catalog opens");
        Synced {
            dir,
            fs,
            key,
            catalog,
        }
    }

    /// A commit that writes a frame to the WAL: one more wrap under a key.
    fn wrap(catalog: &LocalCatalog, key: KeyId) -> Result<(), CommitError> {
        let mut tx = catalog.immediate().expect("a write begins");
        tx.add_wrap(key).expect("adds a wrap");
        tx.commit()
    }

    fn a_key() -> KeyId {
        Key::generate().expect("a key").id()
    }

    fn synchronous(catalog: &LocalCatalog) -> i64 {
        catalog
            .local_conn()
            .pragma_query_value(None, "synchronous", |r| r.get(0))
            .expect("reads synchronous")
    }

    #[test]
    fn a_catalog_written_by_its_own_process_runs_with_synchronous_normal() {
        let s = synced(Durability::Group);
        assert_eq!(
            synchronous(&s.catalog),
            1,
            "NORMAL: COMMIT does not sync; the group sync does, after the connection is let go"
        );
    }

    #[test]
    fn an_open_that_runs_recovery_syncs_in_groups() {
        use crate::store::pending::Writers;
        assert_eq!(
            durability_of(Some(Writers::None)),
            Durability::Group,
            "a server or a command alone on the data directory"
        );
        assert_eq!(
            durability_of(Some(Writers::Maybe)),
            Durability::Group,
            "a server among others on a database"
        );
    }

    #[test]
    fn an_open_without_recovery_is_beside_a_server() {
        assert_eq!(
            durability_of(None),
            Durability::Beside,
            "a command beside a server syncs inside COMMIT"
        );
    }

    /// A tenant opened by the tenant space, with local objects, appends its
    /// records to its own log: each leaf names the tenant's id, whether the
    /// tenant is served or opened beside a server (backend::s3's tests
    /// hold the same for objects in a bucket).
    #[test]
    fn the_tenant_space_opens_a_tenants_log_under_its_id() {
        let dir = tempfile::tempdir().expect("a directory");
        let fs: Arc<dyn Fs> = Arc::new(crate::fs::OsFs);
        let space = LocalTenantSpace::open(dir.path(), fs, ObjectPlace::Local).expect("opens");
        let id = TenantId::generate();
        let master = Key::generate().expect("a master key");
        let ctx = envelope::Context::Tenant { tenant: id };
        let wrapped = envelope::wrap(&master, &ctx, &Key::generate().expect("a key"));
        let key = || envelope::unwrap(&master, &ctx, &wrapped).expect("unwraps");
        let clock: Arc<dyn Clock> = Arc::new(crate::clock::SystemClock);
        space.make(id, key(), clock.clone()).expect("made");
        let health = Entry {
            actor: Actor::Cli,
            action: Action::Health,
            target: None,
            version: None,
            status: 200,
        };
        for recover in [Some(crate::store::pending::Writers::None), None] {
            let store = space
                .open(id, key(), recover, clock.clone())
                .expect("opens");
            store.count(&health).expect("counted");
            assert!(
                audit::testing::leaves_of(&store.records(), Log::Tenant(id)) >= 1,
                "the count is a leaf of the tenant's log"
            );
        }
    }

    /// The one rule for every object place: a served tenant with local
    /// objects is opened for group sync, and one opened beside a server is
    /// not (the bucket's place is checked in backend::s3's live tests).
    #[test]
    fn the_tenant_space_opens_a_served_tenant_for_group_sync() {
        let dir = tempfile::tempdir().expect("a directory");
        let fs: Arc<dyn Fs> = Arc::new(crate::fs::OsFs);
        let space = LocalTenantSpace::open(dir.path(), fs, ObjectPlace::Local).expect("opens");
        let id = TenantId::generate();
        // A key cannot be copied: each open unwraps it again, as the
        // registry does.
        let master = Key::generate().expect("a master key");
        let ctx = envelope::Context::Tenant { tenant: id };
        let wrapped = envelope::wrap(&master, &ctx, &Key::generate().expect("a key"));
        let key = || envelope::unwrap(&master, &ctx, &wrapped).expect("unwraps");
        let clock: Arc<dyn Clock> = Arc::new(crate::clock::SystemClock);
        space.make(id, key(), clock.clone()).expect("made");
        let sync = |recover| {
            let store = space
                .open(id, key(), recover, clock.clone())
                .expect("opens");
            let value: i64 = store
                .conn_for_test()
                .pragma_query_value(None, "synchronous", |r| r.get(0))
                .expect("reads synchronous");
            value
        };
        assert_eq!(
            sync(Some(crate::store::pending::Writers::None)),
            1,
            "served: NORMAL, a group sync"
        );
        assert_eq!(sync(None), 2, "beside a server: FULL");
    }

    #[test]
    fn a_catalog_opened_beside_a_server_keeps_synchronous_full() {
        let s = synced(Durability::Beside);
        assert_eq!(
            synchronous(&s.catalog),
            2,
            "FULL: the server never sees a commit of a command beside it before it is durable"
        );
    }

    #[test]
    fn opening_a_catalog_syncs_its_wal_then_its_directory() {
        let s = synced(Durability::Group);
        let order: Vec<crate::fs::Op> =
            s.fs.log()
                .into_iter()
                .filter(|op| matches!(op, crate::fs::Op::SyncData(_) | crate::fs::Op::SyncDir(_)))
                .collect();
        assert_eq!(
            order,
            [
                crate::fs::Op::SyncData(s.wal()),
                crate::fs::Op::SyncDir(s.dir.path().to_owned()),
            ],
            "the WAL a crash could otherwise lose with commits a restart saw, then its entry"
        );
    }

    #[test]
    fn a_catalog_whose_wal_cannot_be_synced_does_not_open() {
        let dir = tempfile::tempdir().expect("a directory");
        let fs = crate::fs::CrashFs::new(dir.path());
        fs.fail_syncs();
        let key = Key::generate().expect("a key");
        assert!(
            LocalCatalog::open(
                &dir.path().join("catalog.sqlite"),
                under(&key),
                &fs,
                Durability::Group,
                crate::audit::testing::LOG
            )
            .is_err(),
            "commits a restart can read must be durable before anything is served"
        );
    }

    #[test]
    fn a_catalog_whose_directory_cannot_be_synced_does_not_open() {
        let dir = tempfile::tempdir().expect("a directory");
        let tenant = dir.path().join("tenant");
        std::fs::create_dir(&tenant).expect("made on disk, outside the model");
        let fs = crate::fs::CrashFs::new(dir.path());
        let key = Key::generate().expect("a key");
        assert!(
            LocalCatalog::open(
                &tenant.join("catalog.sqlite"),
                under(&key),
                &fs,
                Durability::Group,
                crate::audit::testing::LOG
            )
            .is_err(),
            "the directory sync failed (the model has no such directory)"
        );
    }

    #[test]
    fn a_commit_returns_only_after_its_sync() {
        let s = synced(Durability::Group);
        let key = a_key();
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, key));
            s.fs.await_held(1);
            assert!(
                !committing.is_finished(),
                "no return while the sync is held"
            );
            s.fs.release_syncs();
            committing
                .join()
                .expect("the commit thread ends")
                .expect("commits once synced");
        });
        assert_eq!(s.syncs(), 2, "the open's sync and the commit's");
    }

    #[test]
    fn a_snapshot_reads_while_a_commit_waits_for_its_sync_and_ends_after_it() {
        let s = synced(Durability::Group);
        let key = a_key();
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, key));
            s.fs.await_held(1);
            let (read, seen) = std::sync::mpsc::channel();
            let catalog = &s.catalog;
            let ending = t.spawn(move || {
                let mut tx = catalog.snapshot()?;
                read.send(tx.wraps(key)?).expect("the test listens");
                tx.end()
            });
            assert_eq!(
                seen.recv_timeout(std::time::Duration::from_secs(20))
                    .expect("the snapshot reads while the commit's sync is held"),
                1,
                "the commit is visible before it is durable"
            );
            s.fs.release_syncs();
            committing.join().expect("ends").expect("commits");
            ending
                .join()
                .expect("ends")
                .expect("the snapshot ends once what it saw is durable");
        });
    }

    #[test]
    fn a_snapshot_that_saw_an_unsynced_commit_does_not_end_before_the_sync() {
        let s = synced(Durability::Group);
        let key = a_key();
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, key));
            s.fs.await_held(1);
            let ending = t.spawn(|| s.catalog.snapshot()?.end());
            // The syncing commit's wait is held; the snapshot's end waits
            // for it, and holds no sync of its own.
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
            while std::time::Instant::now() < deadline {
                assert!(!ending.is_finished(), "nothing it saw is durable yet");
                std::thread::yield_now();
            }
            s.fs.release_syncs();
            committing.join().expect("ends").expect("commits");
            ending.join().expect("ends").expect("ends after the sync");
        });
    }

    #[test]
    fn a_snapshot_that_saw_no_commit_ends_without_a_sync() {
        let s = synced(Durability::Group);
        let before = s.syncs();
        let mut tx = s.catalog.snapshot().expect("a snapshot");
        assert_eq!(tx.wraps(a_key()).expect("reads"), 0, "nothing there");
        tx.end().expect("ends");
        assert_eq!(s.syncs(), before, "everything it saw was durable already");
    }

    #[test]
    fn a_snapshot_after_a_synced_commit_ends_without_another_sync() {
        let s = synced(Durability::Group);
        wrap(&s.catalog, a_key()).expect("commits");
        let before = s.syncs();
        s.catalog
            .snapshot()
            .expect("a snapshot")
            .end()
            .expect("ends");
        assert_eq!(s.syncs(), before, "the commit's own sync covers it");
    }

    #[test]
    fn a_dropped_snapshot_still_waits_for_what_it_saw() {
        let s = synced(Durability::Group);
        let key = a_key();
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, key));
            s.fs.await_held(1);
            let dropping = t.spawn(|| drop(s.catalog.snapshot().expect("a snapshot")));
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
            while std::time::Instant::now() < deadline {
                assert!(!dropping.is_finished(), "a drop is an end too");
                std::thread::yield_now();
            }
            s.fs.release_syncs();
            committing.join().expect("ends").expect("commits");
            dropping.join().expect("the drop ends after the sync");
        });
    }

    /// A commit that writes a frame to the WAL, not waited for.
    fn wrap_unsynced(catalog: &LocalCatalog, key: KeyId) -> Result<(), CommitError> {
        let mut tx = catalog.immediate().expect("a write begins");
        tx.add_wrap(key).expect("adds a wrap");
        tx.commit_unsynced()
    }

    /// Waits up to 20 s for `thread` to end: an unsynced commit must
    /// return with every sync held.
    fn ends_while_held<T>(thread: &std::thread::ScopedJoinHandle<'_, T>, what: &str) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !thread.is_finished() {
            assert!(std::time::Instant::now() < deadline, "{what}");
            std::thread::yield_now();
        }
    }

    #[test]
    fn an_unsynced_commit_returns_while_every_sync_is_held() {
        let s = synced(Durability::Group);
        let key = a_key();
        let before = s.syncs();
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap_unsynced(&s.catalog, key));
            ends_while_held(&committing, "an unsynced commit does not wait for a sync");
            s.fs.release_syncs();
            committing
                .join()
                .expect("ends")
                .expect("commits without its sync");
        });
        assert_eq!(s.syncs(), before, "no sync made for it");
    }

    #[test]
    fn an_unsynced_commit_is_seen_by_the_next_transaction() {
        let s = synced(Durability::Group);
        let key = a_key();
        wrap_unsynced(&s.catalog, key).expect("commits");
        let mut tx = s.catalog.immediate().expect("a write begins");
        assert_eq!(tx.wraps(key).expect("reads"), 1, "the commit is visible");
    }

    #[test]
    fn a_commit_after_an_unsynced_one_makes_both_durable_with_one_sync() {
        let s = synced(Durability::Group);
        let key = a_key();
        let before = s.syncs();
        wrap_unsynced(&s.catalog, key).expect("the first commits");
        wrap(&s.catalog, key).expect("the second commits");
        assert_eq!(s.syncs() - before, 1, "one sync covers both");
        let mut tx = s.catalog.snapshot().expect("a snapshot");
        assert_eq!(tx.wraps(key).expect("reads"), 2, "both commits are kept");
        tx.end().expect("ends without another sync");
        assert_eq!(s.syncs() - before, 1, "nothing left to sync");
    }

    #[test]
    fn a_commit_after_an_unsynced_one_waits_for_the_sync() {
        let s = synced(Durability::Group);
        let key = a_key();
        wrap_unsynced(&s.catalog, key).expect("the first commits");
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, key));
            s.fs.await_held(1);
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
            while std::time::Instant::now() < deadline {
                assert!(!committing.is_finished(), "the waited commit waits");
                std::thread::yield_now();
            }
            s.fs.release_syncs();
            committing
                .join()
                .expect("ends")
                .expect("commits once synced");
        });
    }

    #[test]
    fn a_snapshot_that_saw_an_unsynced_commit_ends_only_after_a_sync() {
        let s = synced(Durability::Group);
        let key = a_key();
        wrap_unsynced(&s.catalog, key).expect("commits");
        let before = s.syncs();
        let mut tx = s.catalog.snapshot().expect("a snapshot");
        assert_eq!(tx.wraps(key).expect("reads"), 1, "it sees the commit");
        tx.end().expect("ends after the sync");
        assert_eq!(
            s.syncs() - before,
            1,
            "what it saw is made durable before it ends"
        );
    }

    #[test]
    fn a_failed_sync_after_an_unsynced_commit_fails_the_next_commit_as_unknown() {
        let s = synced(Durability::Group);
        let key = a_key();
        wrap_unsynced(&s.catalog, key).expect("the first commits");
        s.fs.fail_syncs();
        assert_eq!(
            wrap(&s.catalog, key),
            Err(CommitError::Unknown),
            "the sync covering both failed: both may or may not be kept"
        );
        s.fs.heal_syncs();
        assert!(
            s.catalog.immediate().is_err(),
            "the catalog is poisoned: no later write begins"
        );
    }

    /// A write that began before another commit's sync failed is refused
    /// at its unsynced COMMIT, and leaves nothing in the file.
    #[test]
    fn an_unsynced_commit_on_a_poisoned_catalog_writes_nothing() {
        let s = synced(Durability::Group);
        let key = a_key();
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            // This commit lets the connection go and waits for its sync.
            let waited = t.spawn(|| wrap(&s.catalog, key));
            s.fs.await_held(1);
            let mut tx = s.catalog.immediate().expect("a write begins");
            tx.add_wrap(key).expect("adds a wrap");
            s.fs.fail_syncs();
            assert_eq!(
                waited.join().expect("ends"),
                Err(CommitError::Unknown),
                "the held sync failed"
            );
            assert_eq!(
                tx.commit_unsynced(),
                Err(CommitError::RolledBack),
                "refused before COMMIT: the catalog is poisoned"
            );
        });
        s.fs.heal_syncs();
        s.fs.release_syncs();
        let reopened = s.open(Durability::Group);
        let mut tx = reopened.snapshot().expect("a snapshot");
        assert_eq!(
            tx.wraps(key).expect("reads"),
            1,
            "only the first commit, whose outcome was unknown, is in the file"
        );
    }

    #[test]
    fn a_close_after_an_unsynced_commit_syncs_it() {
        let s = synced(Durability::Group);
        wrap_unsynced(&s.catalog, a_key()).expect("commits");
        let before = s.syncs();
        assert_eq!(s.catalog.close(), Ok(()), "durable once closed");
        assert_eq!(s.syncs() - before, 1, "the close made it durable");
    }

    #[test]
    fn a_close_after_an_unsynced_commit_whose_sync_fails_says_so() {
        let s = synced(Durability::Group);
        wrap_unsynced(&s.catalog, a_key()).expect("commits");
        s.fs.fail_syncs();
        assert_eq!(
            s.catalog.close(),
            Err(StoreError::Io),
            "a commit may be lost: the close says so"
        );
    }

    #[test]
    fn an_unsynced_commit_beside_a_server_is_synced_inside_commit() {
        let s = synced(Durability::Group);
        let beside = s.open(Durability::Beside);
        let key = a_key();
        let before = s.syncs();
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            // FULL: COMMIT syncs the WAL itself, not through the held
            // handle, and there is no wait after it.
            let committing = t.spawn(|| wrap_unsynced(&beside, key));
            ends_while_held(&committing, "COMMIT syncs; nothing waits on the handle");
            s.fs.release_syncs();
            committing.join().expect("ends").expect("commits");
        });
        assert_eq!(s.syncs(), before, "no group sync for a FULL commit");
        assert_eq!(synchronous(&beside), 2, "the connection beside is FULL");
    }

    #[test]
    fn a_write_dropped_without_commit_still_waits_for_what_it_saw() {
        let s = synced(Durability::Group);
        let (first, second) = (a_key(), a_key());
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, first));
            s.fs.await_held(1);
            let dropping = t.spawn(|| {
                let mut tx = s.catalog.immediate().expect("a write begins");
                tx.add_wrap(second).expect("adds");
                // Refused part-way, as a request that fails after a read.
                drop(tx);
            });
            s.catalog.durable.await_waiting(2);
            assert!(
                !dropping.is_finished(),
                "the drop ends only once what the write read is durable"
            );
            s.fs.release_syncs();
            committing.join().expect("ends").expect("commits");
            dropping.join().expect("the drop ends after the sync");
        });
        let mut tx = s.catalog.snapshot().expect("a snapshot");
        assert_eq!(
            (
                tx.wraps(first).expect("reads"),
                tx.wraps(second).expect("reads")
            ),
            (1, 0),
            "the commit is kept and the dropped write rolled back"
        );
    }

    /// The accepted decision for a write dropped without commit whose wait
    /// fails: Drop cannot return the error, so the request is refused with
    /// the error it already had, and the poisoned catalog refuses every
    /// later request until it is reopened.
    #[test]
    fn a_write_dropped_without_commit_after_a_failed_sync_leaves_later_requests_refused() {
        let s = synced(Durability::Group);
        let (first, second) = (a_key(), a_key());
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, first));
            s.fs.await_held(1);
            let dropping = t.spawn(|| {
                let mut tx = s.catalog.immediate().expect("a write begins");
                tx.add_wrap(second).expect("adds");
                drop(tx);
            });
            s.catalog.durable.await_waiting(2);
            s.fs.fail_syncs();
            assert_eq!(
                committing.join().expect("ends"),
                Err(CommitError::Unknown),
                "the commit it saw"
            );
            dropping
                .join()
                .expect("the drop ends; its failed wait is not lost");
        });
        s.fs.heal_syncs();
        s.fs.release_syncs();
        assert!(
            matches!(s.catalog.immediate(), Err(StoreError::Io)),
            "the next write is refused"
        );
        assert!(
            matches!(s.catalog.snapshot(), Err(StoreError::Io)),
            "the next read is refused"
        );
        let again = s.open(Durability::Group);
        let mut tx = again.snapshot().expect("a reopened catalog reads");
        assert_eq!(
            tx.wraps(second).expect("reads"),
            0,
            "the dropped write is not there"
        );
    }

    #[test]
    fn a_close_waits_for_the_sync_of_a_commit_made_before_it() {
        let s = synced(Durability::Group);
        let key = a_key();
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, key));
            s.fs.await_held(1);
            let closing = t.spawn(|| s.catalog.close());
            s.catalog.await_sync_waiters(2);
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
            while std::time::Instant::now() < deadline {
                assert!(
                    !closing.is_finished(),
                    "no close while the commit's sync is held"
                );
                std::thread::yield_now();
            }
            s.fs.release_syncs();
            assert_eq!(committing.join().expect("ends"), Ok(()), "committed");
            assert_eq!(
                closing.join().expect("ends"),
                Ok(()),
                "closed once the commit is durable"
            );
        });
    }

    #[test]
    fn a_close_whose_commit_sync_fails_while_it_waits_answers_the_error() {
        let s = synced(Durability::Group);
        let key = a_key();
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, key));
            s.fs.await_held(1);
            let closing = t.spawn(|| s.catalog.close());
            s.catalog.await_sync_waiters(2);
            s.fs.fail_syncs();
            assert_eq!(
                committing.join().expect("ends"),
                Err(CommitError::Unknown),
                "the commit's sync failed"
            );
            assert_eq!(
                closing.join().expect("ends"),
                Err(StoreError::Io),
                "the close says a commit may be lost"
            );
        });
    }

    #[test]
    fn a_close_whose_last_sync_failed_answers_the_error() {
        let s = synced(Durability::Group);
        s.fs.fail_syncs();
        assert!(wrap(&s.catalog, a_key()).is_err(), "the sync failed");
        s.fs.heal_syncs();
        assert_eq!(
            s.catalog.close(),
            Err(StoreError::Io),
            "a close after a failed sync answers it, though syncs work again"
        );
    }

    #[test]
    fn a_close_with_nothing_pending_answers_ok_without_a_sync() {
        let s = synced(Durability::Group);
        wrap(&s.catalog, a_key()).expect("committed and synced");
        let before = s.syncs();
        assert_eq!(s.catalog.close(), Ok(()), "every commit is durable");
        assert_eq!(s.syncs(), before, "nothing to sync: the close made none");
    }

    #[test]
    fn a_close_of_a_catalog_opened_beside_a_server_answers_a_failed_sync() {
        let s = synced(Durability::Group);
        let beside = s.open(Durability::Beside);
        assert_eq!(beside.close(), Ok(()), "nothing failed");
        s.fs.fail_syncs();
        assert!(
            beside.snapshot().and_then(|tx| tx.end()).is_err(),
            "its end's sync failed"
        );
        s.fs.heal_syncs();
        assert_eq!(beside.close(), Err(StoreError::Io), "the close answers it");
    }

    #[test]
    fn a_failed_sync_makes_the_commit_unknown() {
        let s = synced(Durability::Group);
        s.fs.fail_syncs();
        assert_eq!(
            wrap(&s.catalog, a_key()),
            Err(CommitError::Unknown),
            "the frames are in the WAL; whether they reach the disk is not known"
        );
    }

    #[test]
    fn after_a_failed_sync_no_transaction_begins_until_the_catalog_is_reopened() {
        let s = synced(Durability::Group);
        s.fs.fail_syncs();
        assert!(wrap(&s.catalog, a_key()).is_err(), "the sync failed");
        s.fs.heal_syncs();
        assert!(
            matches!(s.catalog.immediate(), Err(StoreError::Io)),
            "no write begins on a poisoned catalog"
        );
        assert!(
            matches!(s.catalog.snapshot(), Err(StoreError::Io)),
            "nor a read"
        );
        let again = s.open(Durability::Group);
        wrap(&again, a_key()).expect("a reopened catalog commits again");
    }

    #[test]
    fn a_snapshot_that_saw_a_commit_whose_sync_failed_ends_with_an_error() {
        let s = synced(Durability::Group);
        let key = a_key();
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, key));
            s.fs.await_held(1);
            let ending = t.spawn(|| s.catalog.snapshot()?.end());
            s.catalog.durable.await_waiting(2);
            s.fs.fail_syncs();
            assert_eq!(
                committing.join().expect("ends"),
                Err(CommitError::Unknown),
                "the commit"
            );
            assert!(
                matches!(ending.join().expect("ends"), Err(StoreError::Io)),
                "the snapshot read what may be lost: its end fails, nothing is answered"
            );
        });
    }

    #[test]
    fn a_commit_begun_on_a_poisoned_catalog_keeps_nothing() {
        let s = synced(Durability::Group);
        let (first, second) = (a_key(), a_key());
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, first));
            s.fs.await_held(1);
            // The connection is free while the first commit waits: a second
            // write begins, then the first one's sync fails.
            let mut tx = s.catalog.immediate().expect("begins before the failure");
            tx.add_wrap(second).expect("adds");
            s.fs.fail_syncs();
            assert_eq!(
                committing.join().expect("ends"),
                Err(CommitError::Unknown),
                "the first commit"
            );
            assert_eq!(
                tx.commit(),
                Err(CommitError::RolledBack),
                "a commit on a poisoned catalog rolls back: nothing of it is kept"
            );
        });
        s.fs.heal_syncs();
        s.fs.release_syncs();
        let again = s.open(Durability::Group);
        let mut tx = again.snapshot().expect("a snapshot");
        assert_eq!(
            tx.wraps(second).expect("reads"),
            0,
            "the second write is not there"
        );
    }

    #[test]
    fn a_catalog_beside_a_server_syncs_the_wal_at_a_snapshot_end() {
        let s = synced(Durability::Beside);
        let server = s.open(Durability::Group);
        let before = s.syncs();
        wrap(&server, a_key()).expect("the server commits");
        s.catalog
            .snapshot()
            .expect("a snapshot")
            .end()
            .expect("ends");
        assert_eq!(
            s.syncs(),
            before + 2,
            "the server's commit synced once, and the command's end syncs again: it cannot count the server's commits"
        );
    }

    #[test]
    fn a_catalog_beside_a_server_does_not_sync_again_when_nothing_changed() {
        let s = synced(Durability::Beside);
        s.catalog
            .snapshot()
            .expect("a snapshot")
            .end()
            .expect("ends");
        let before = s.syncs();
        s.catalog
            .snapshot()
            .expect("a snapshot")
            .end()
            .expect("ends");
        assert_eq!(
            s.syncs(),
            before,
            "no other connection committed since the last sync, which covered everything"
        );
    }

    #[test]
    fn a_catalog_beside_a_server_syncs_its_own_commit_inside_commit() {
        let s = synced(Durability::Beside);
        let before = s.syncs();
        wrap(&s.catalog, a_key()).expect("commits");
        assert_eq!(
            s.syncs(),
            before,
            "FULL syncs inside COMMIT, before the server can see it: no sync of ours"
        );
    }

    #[test]
    fn an_export_waits_for_the_records_it_may_write() {
        let s = synced(Durability::Group);
        s.fs.hold_syncs();
        std::thread::scope(|t| {
            let committing = t.spawn(|| wrap(&s.catalog, a_key()));
            s.fs.await_held(1);
            let exporting = t.spawn(|| {
                let mut out = Vec::new();
                s.catalog.export(0, &mut out).map(|()| out)
            });
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
            while std::time::Instant::now() < deadline {
                assert!(!exporting.is_finished(), "no output before the sync");
                std::thread::yield_now();
            }
            s.fs.release_syncs();
            committing.join().expect("ends").expect("commits");
            exporting.join().expect("ends").expect("exports");
        });
    }

    #[test]
    fn an_export_beside_a_server_syncs_before_writing() {
        let s = synced(Durability::Beside);
        let server = s.open(Durability::Group);
        let before = s.syncs();
        wrap(&server, a_key()).expect("the server commits");
        let mut out = Vec::new();
        s.catalog.export(0, &mut out).expect("exports");
        assert_eq!(
            s.syncs(),
            before + 2,
            "the server's sync, then the export's"
        );
    }

    #[test]
    fn a_backup_beside_a_server_syncs_what_it_copied() {
        let s = synced(Durability::Beside);
        let server = s.open(Durability::Group);
        let before = s.syncs();
        wrap(&server, a_key()).expect("the server commits");
        let to = tempfile::tempdir().expect("a directory");
        s.catalog
            .backup_into(&to.path().join("catalog.sqlite"))
            .expect("backs up");
        assert_eq!(
            s.syncs(),
            before + 2,
            "the server's sync, then the backup's"
        );
    }

    #[test]
    fn a_backup_on_a_poisoned_catalog_fails() {
        let s = synced(Durability::Group);
        s.fs.fail_syncs();
        assert!(wrap(&s.catalog, a_key()).is_err(), "poisoned");
        let to = tempfile::tempdir().expect("a directory");
        assert!(
            s.catalog
                .backup_into(&to.path().join("catalog.sqlite"))
                .is_err(),
            "a copy could hold a commit that may be lost"
        );
    }

    // A thread that panics holding a connection: the next caller gets the
    // connection outside any transaction, or an error, never a panic.

    /// Runs `f`, which panics, and returns once it has.
    fn panics_in(f: impl FnOnce()) {
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        assert!(ended.is_err(), "the planted panic happened");
    }

    /// `f`'s result, or a failed test naming `what` if `f` panicked.
    fn without_panic<T>(what: &str, f: impl FnOnce() -> T) -> T {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            .unwrap_or_else(|_| panic!("{what} panicked: a poisoned connection was not recovered"))
    }

    #[test]
    fn a_transaction_that_panics_leaves_the_catalog_serving() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        let version = VersionId::generate();
        panics_in(|| {
            let mut tx = catalog.immediate().expect("a write");
            tx.add_pending(version, 7).expect("adds the row");
            panic!("a planted panic in a transaction");
        });
        let pending = without_panic("the next transaction", || {
            catalog
                .immediate()
                .expect("the next transaction begins")
                .pending()
                .expect("reads")
        });
        assert_eq!(
            pending,
            vec![],
            "the panicked transaction's row was not kept"
        );
    }

    #[test]
    fn a_panic_inside_an_open_sql_transaction_is_rolled_back_before_reuse() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        panics_in(|| {
            let conn = catalog.local_conn();
            conn.execute_batch("BEGIN IMMEDIATE; CREATE TABLE planted (x);")
                .expect("a transaction is left open");
            panic!("a planted panic inside BEGIN");
        });
        without_panic("the next snapshot", || {
            drop(catalog.snapshot().expect("a snapshot begins"));
        });
        assert!(
            !has_table(&catalog.local_conn(), "planted"),
            "what the open transaction did was rolled back"
        );
    }

    #[test]
    fn a_recovered_catalog_is_no_longer_poisoned() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        panics_in(|| {
            let _conn = catalog.local_conn();
            panic!("a planted panic holding the connection");
        });
        without_panic("the recovery", || {
            drop(catalog.snapshot().expect("a snapshot"))
        });
        assert!(
            !catalog.conn.is_poisoned(),
            "recovered once: a later caller does not recover again"
        );
    }

    #[test]
    fn a_catalog_close_after_a_panic_does_not_panic() {
        let dir = tempfile::tempdir().expect("a directory");
        let (_, _, catalog) = tenant_catalog(&dir);
        panics_in(|| {
            let _conn = catalog.local_conn();
            panic!("a planted panic holding the connection");
        });
        without_panic("close", || catalog.close().expect("closes"));
    }

    #[test]
    fn a_registry_transaction_that_panics_leaves_the_registry_serving() {
        let dir = tempfile::tempdir().expect("a directory");
        let key = Key::generate().expect("a key");
        let registry = LocalRegistry::open(dir.path(), under(&key)).expect("a registry");
        panics_in(|| {
            let conn = registry.local_conn();
            conn.execute_batch("BEGIN IMMEDIATE; CREATE TABLE planted (x);")
                .expect("a transaction is left open");
            panic!("a planted panic inside BEGIN");
        });
        without_panic("the next registry transaction", || {
            drop(registry.immediate().expect("the next transaction begins"));
        });
        assert!(
            !has_table(&registry.local_conn(), "planted"),
            "what the open transaction did was rolled back"
        );
        assert!(!registry.conn.is_poisoned(), "and the lock is not poisoned");
    }
}
