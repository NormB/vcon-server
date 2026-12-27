// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! An SQLite catalog, encrypted with SQLCipher under its catalog key.

use std::ffi::c_int;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, ErrorCode};

use crate::envelope::Key;
use crate::ids::TenantId;

/// The schema version this build makes and reads. Version 2 added the
/// time each uuid was first stored to a tenant catalog's vcon table;
/// version 3 added each tenant's metadata level to server.sqlite; version
/// 4 added the places of packed versions and the pack tables to a tenant
/// catalog; version 5 added the users and memberships tables to
/// server.sqlite, and lets every catalog's audit log hold no status;
/// version 6 added each tenant's role cap to server.sqlite; version 7 added
/// the table of the settings a tenant's administrator sets; version 8
/// added the table of the sessions of users who signed in; version 9 added
/// each access key's expiry and last-used time to server.sqlite; version
/// 10 added to every audit log the mark of the records a count made, the
/// only ones a count adds to; version 11 added to server.sqlite the
/// key-encryption key a key backend wrapped each tenant key under; version
/// 12 ([`TENANT_USAGE_VERSION`]) added a tenant catalog's storage counter;
/// version 13 ([`AUDIT_TREE_VERSION`]) added to every audit log the hash
/// tree: each record's place and leaf, the place a record closes, and the
/// table of where the tree started; version 14 ([`CONSENT_VERSION`]) added
/// each uuid's consent record to a tenant catalog's vcon table; version 15
/// ([`RENEWED_VERSION`]) added when each uuid was last renewed; version 16
/// ([`AUDIT_DETAIL_VERSION`]) added to every audit log the purpose and the
/// signer a record may hold; version 17 ([`AUDIT_FINGERPRINT_VERSION`])
/// added to every audit log the fingerprint of the party an erasure
/// erased; version 18 ([`AUDIT_SIGNATURES_VERSION`]) let every audit log
/// hold checkpoints and keys of ML-DSA. A build refuses every version it
/// does not know, so a catalog this build has opened is refused by release
/// 0.6.6 and earlier.
pub const SCHEMA_VERSION: i64 = AUDIT_SIGNATURES_VERSION;

/// The schema version that let the signatures and the public keys of the
/// audit checkpoints be longer than those of Ed25519 (`SIGNATURES` of the
/// audit module, `SERVER_SIGNATURES` of its server part). One constant, so
/// the version can be renumbered in one place when another change takes
/// this number first.
pub const AUDIT_SIGNATURES_VERSION: i64 = 18;

/// The schema version that added the fingerprint of the party an erasure
/// erased, to every audit log: one column, NULL for every record there is
/// (`FINGERPRINT_COLUMN` of the audit module). One constant, so the
/// version can be renumbered in one place when another change takes this
/// number first.
pub const AUDIT_FINGERPRINT_VERSION: i64 = 17;

/// The schema version that added the purpose and the signer of an audit
/// record, to every audit log: four columns, NULL for every record there
/// is (`DETAIL_COLUMNS` of the audit module). One constant, so the version can
/// be renumbered in one place when another change takes this number first.
pub const AUDIT_DETAIL_VERSION: i64 = 16;

/// The schema version that added when each uuid was last renewed. One
/// constant, so the version can be renumbered in one place when another
/// change takes this number first.
pub const RENEWED_VERSION: i64 = 15;

/// Brings a tenant catalog's vcon table from version 14 to 15: when each
/// uuid was last renewed, nanoseconds since the epoch as the table's other
/// times are, NULL for every uuid there is: none was renewed. The row's own
/// removal, at a purge, removes the time.
const VCON_RENEWED: &str = "
ALTER TABLE vcon ADD COLUMN renewed_at INTEGER;
";

/// The schema version that added each uuid's consent record. One
/// constant, so the version can be renumbered in one place when another
/// change takes this number first.
pub const CONSENT_VERSION: i64 = 14;

/// Brings a tenant catalog's vcon table from version 13 to 14: each uuid's
/// consent record, as JSON text (`crate::consent`), NULL for every uuid
/// there is: none has a record. The row's own removal, at a purge, removes
/// the record.
const VCON_CONSENT: &str = "
ALTER TABLE vcon ADD COLUMN consent TEXT;
";

/// The schema version that added every audit log's hash tree. One
/// constant, so the version can be renumbered in one place when another
/// change takes this number first.
pub const AUDIT_TREE_VERSION: i64 = 13;

/// Brings server.sqlite from version 10 to 11: for each tenant, the
/// key-encryption key its tenant key is wrapped under, as a key backend
/// wrapped it (the backend's key reference and the `key-wrap` blob), and
/// the same for its pending key. All four are NULL for every tenant
/// there is: its keys are under the master key file. Each CHECK keeps a
/// pair whole. One line per column, as SQLite keeps the text.
const TENANT_KEY_WRAP: &str = "
ALTER TABLE tenant ADD COLUMN wrap_ref TEXT;
ALTER TABLE tenant ADD COLUMN wrapped_kek BLOB CHECK ((wrap_ref IS NULL) = (wrapped_kek IS NULL));
ALTER TABLE tenant ADD COLUMN pending_wrap_ref TEXT;
ALTER TABLE tenant ADD COLUMN pending_wrapped_kek BLOB CHECK ((pending_wrap_ref IS NULL) = (pending_wrapped_kek IS NULL));
";

/// Brings server.sqlite from version 8 to 9: each access key's expiry and
/// its last-used time, both NULL for every key there is. A key made
/// before version 9 was made with no expiry, and keeps none.
const KEY_LIFE: &str = "
ALTER TABLE api_key ADD COLUMN expires_at INTEGER;
ALTER TABLE api_key ADD COLUMN last_used_at INTEGER;
";

/// The sessions of the users who signed in, as a new registry and an
/// upgraded one both make them (version 8): one row for each live session,
/// found by the SHA-256 of its id. Neither the id nor the CSRF token is
/// kept, only the hash of each. The times are in nanoseconds, as every
/// time in the registry is. A session is removed when it ends, when its
/// user's roles change or its user is deactivated, and with its tenant.
pub(crate) const SESSIONS: &str = "
CREATE TABLE session (
    id_hash BLOB PRIMARY KEY NOT NULL CHECK (length(id_hash) = 32),
    user BLOB NOT NULL,
    tenant BLOB,
    scopes TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    idle_expires_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    idle_seconds INTEGER NOT NULL,
    amr TEXT NOT NULL,
    csrf_hash BLOB NOT NULL CHECK (length(csrf_hash) = 32)
);
CREATE INDEX session_of_user ON session (user);
CREATE INDEX session_in_tenant ON session (tenant);
";

/// The users and their memberships in server.sqlite, as a new registry
/// and an upgraded one both make them. A user is a person who signs in:
/// a display label, and the identity an identity provider knows the
/// person by (its issuer and the subject it gives), or neither for a local
/// account. An identity belongs to one active user; a deactivated user
/// keeps its row, for the logs that name its id. A membership gives a user
/// roles in one tenant, or as an operator (no tenant): at most one for
/// each, which the two indexes hold, since a UNIQUE over a NULL tenant
/// holds nothing. Times are nanoseconds since the epoch.
pub(crate) const USER_TABLES: &str = "
CREATE TABLE user_account (
    id BLOB PRIMARY KEY NOT NULL,
    label TEXT NOT NULL,
    issuer TEXT,
    subject TEXT,
    created_at INTEGER NOT NULL,
    deactivated_at INTEGER,
    CHECK ((issuer IS NULL) = (subject IS NULL))
);
CREATE UNIQUE INDEX user_account_identity ON user_account (issuer, subject)
    WHERE issuer IS NOT NULL AND deactivated_at IS NULL;
CREATE TABLE membership (
    user BLOB NOT NULL,
    tenant BLOB,
    roles TEXT NOT NULL,
    granted_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX membership_in_tenant ON membership (user, tenant)
    WHERE tenant IS NOT NULL;
CREATE UNIQUE INDEX membership_as_operator ON membership (user)
    WHERE tenant IS NULL;
CREATE INDEX membership_of_tenant ON membership (tenant);
";

/// Brings a version-4 audit log to version 5: the same records under the
/// same numbers, in a table whose status may be NULL, with NULL where
/// version 4 wrote 0 for a record that answers no request
/// (`audit::NO_ANSWER`). SQLite cannot drop a NOT NULL from a column, so
/// the table is made again, by the text a new catalog makes it with, and
/// the rows copied. The highest number the old log ever gave is carried
/// over, so no number is given twice: the copy leaves the new table's
/// counter at the highest number copied (SQLite writes the counter's row
/// even when it copies no record), and the UPDATE raises it to the old
/// table's, which is past that when the old log's last records are gone. A
/// log that never held a record has no old counter, and keeps the new one.
fn audit_without_zero() -> String {
    format!(
        "ALTER TABLE audit RENAME TO audit_v4;
DROP INDEX audit_counted;
{}
INSERT INTO audit (seq, at, actor, action, target, version, status, count)
    SELECT seq, at, actor, action, target, version, nullif(status, 0), count
    FROM audit_v4 ORDER BY seq;
UPDATE sqlite_sequence
    SET seq = coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'audit_v4'), seq)
    WHERE name = 'audit';
DROP TABLE audit_v4;",
        crate::audit::SCHEMA
    )
}

/// Brings a version-1 tenant catalog to version 2: each uuid's first store
/// time, taken from its earliest kept version (the closest record left of
/// it), and the index the list reads it by. The column is declared as a
/// new catalog declares it.
const VCON_STORED_AT: &str = "
ALTER TABLE vcon ADD COLUMN stored_at INTEGER NOT NULL DEFAULT 0;
UPDATE vcon SET stored_at =
    coalesce((SELECT min(stored_at) FROM version WHERE version.uuid = vcon.uuid), 0);
CREATE INDEX vcon_listed ON vcon (stored_at, uuid);
";

/// Brings server.sqlite from version 2 to 3: each tenant's metadata level,
/// NULL (`none`) for every tenant there is.
const TENANT_METADATA: &str = "ALTER TABLE tenant ADD COLUMN metadata TEXT;";

/// Brings server.sqlite from version 5 to 6: each tenant's role cap, NULL
/// (no cap: every tenant role is allowed) for every tenant there is.
const TENANT_ROLE_CAP: &str = "ALTER TABLE tenant ADD COLUMN role_cap TEXT;";

/// The settings a tenant's administrator has set, as a new registry and an
/// upgraded one both make them (version 7): one row for each name a tenant
/// has set, the name and the value as `crate::settings` writes them. A
/// name with no row has its default.
pub(crate) const TENANT_SETTINGS: &str = "
CREATE TABLE tenant_setting (
    tenant BLOB NOT NULL,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (tenant, name)
);
";

/// The tables of a tenant catalog's pack files, as a new catalog and an
/// upgraded one both make them. A pack file's row records its UTC store
/// date (its name holds it), its rows and the rows still kept, its length,
/// when it was made and when the catalog stopped naming it. A purge that
/// must still rewrite a file lists it in purge_pending, and each change of
/// which files hold which rows takes the next manifest number, which
/// AUTOINCREMENT never gives twice, even after a row is removed: a manifest
/// is written once under its number's name.
pub(crate) const PACK_TABLES: &str = "
CREATE INDEX version_place ON version (place_file);
CREATE TABLE parquet_file (
    file_id BLOB PRIMARY KEY NOT NULL,
    date TEXT NOT NULL,
    rows INTEGER NOT NULL,
    live_rows INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    unnamed_at INTEGER
);
CREATE TABLE purge_pending (
    file_id BLOB PRIMARY KEY NOT NULL
);
CREATE TABLE manifest (
    seq INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
    published_at INTEGER
);
";

/// The schema version that added a tenant catalog's storage counter (the
/// table `tenant_usage`). One constant, so the version can be renumbered in
/// one place when another change takes this number first.
pub const TENANT_USAGE_VERSION: i64 = 12;

/// A tenant catalog's storage counter (version [`TENANT_USAGE_VERSION`]):
/// at most one row, the bytes of every kept version as received, the kept
/// versions and the uuids that hold one. No row means not counted yet: a
/// new catalog and an upgraded one both start so, and the Store counts
/// the rows under the write lock when it first needs the figure. Each
/// write that adds or purges a version changes the row in its own
/// transaction, so the row is exact while it is there.
pub(crate) const TENANT_USAGE: &str = "
CREATE TABLE tenant_usage (
    only INTEGER PRIMARY KEY NOT NULL CHECK (only = 1),
    bytes INTEGER NOT NULL CHECK (bytes >= 0),
    versions INTEGER NOT NULL CHECK (versions >= 0),
    vcons INTEGER NOT NULL CHECK (vcons >= 0)
);
";

/// The limits an operator has set for each tenant, in server.sqlite (also
/// version [`TENANT_USAGE_VERSION`], so a new registry and an upgraded one
/// both make it): one row for each value set, the name and the value as
/// `crate::limits::TenantLimits::rows` writes them. A name with no row has
/// the server's value. It is not `tenant_setting`, which a tenant's
/// administrator reads and writes: a tenant does not set its own limits.
pub(crate) const TENANT_LIMITS: &str = "
CREATE TABLE tenant_limit (
    tenant BLOB NOT NULL,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (tenant, name)
);
";

/// Brings a version-3 tenant catalog to version 4: every version is in its
/// object (no place), and no pack file is recorded. The columns are
/// declared as a new catalog's version table declares them, last.
const VERSION_PLACES: &str = "
ALTER TABLE version ADD COLUMN place_file BLOB;
ALTER TABLE version ADD COLUMN place_group INTEGER;
ALTER TABLE version ADD COLUMN place_row INTEGER;
";

/// How long a statement waits for another connection's lock before it
/// fails busy. It is rusqlite's own default, stated so it is chosen, not
/// inherited; a caller that must not wait inside SQLite sets zero for the
/// call and restores this.
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// How many prepared statements a catalog connection keeps for reuse.
/// A tenant catalog's and server.sqlite's work each use fewer distinct
/// statements than this, so none is parsed twice.
pub(crate) const STATEMENT_CACHE: usize = 64;

/// `query_row` and `execute` through the connection's cache of prepared
/// statements: the statement is parsed on its first use and kept, reset
/// and with its bindings cleared, for the next. The catalogs' own work
/// runs through these; a statement that carries a key (`PRAGMA key`) is
/// never run through them.
pub(crate) trait Cached {
    /// [`Connection::query_row`] on the kept statement for `sql`.
    fn cached_row<T, P, F>(&self, sql: &str, params: P, f: F) -> rusqlite::Result<T>
    where
        P: rusqlite::Params,
        F: FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>;

    /// [`Connection::execute`] on the kept statement for `sql`.
    fn cached_run<P: rusqlite::Params>(&self, sql: &str, params: P) -> rusqlite::Result<usize>;
}

impl Cached for Connection {
    fn cached_row<T, P, F>(&self, sql: &str, params: P, f: F) -> rusqlite::Result<T>
    where
        P: rusqlite::Params,
        F: FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    {
        self.prepare_cached(sql)?.query_row(params, f)
    }

    fn cached_run<P: rusqlite::Params>(&self, sql: &str, params: P) -> rusqlite::Result<usize> {
        self.prepare_cached(sql)?.execute(params)
    }
}

/// Why a catalog did not open.
#[derive(Debug)]
pub enum CatalogError {
    /// The key is not the one the catalog was made with.
    WrongKey,
    /// The file of the tenant's catalog, which was made, is not there, or
    /// is empty: a restore that stopped part way, or a file that was
    /// removed.
    Missing(TenantId),
    /// The catalog's schema version is not one this build knows.
    UnknownSchema(i64),
    /// SQLite failed.
    Sqlite(rusqlite::Error),
    /// A file around the catalog could not be read, written or renamed.
    Io(std::io::Error),
    /// This process may not read and write `path`, the catalog or the
    /// directory that holds it (where SQLite makes its `-wal` and `-shm`
    /// files), such as when another user owns it.
    Access {
        path: PathBuf,
        error: std::io::Error,
    },
    /// The catalog at `path` holds `tables` (by name, in order) but reads
    /// schema version 0, which only a new, empty catalog has: it is
    /// damaged, or another program wrote it. SQLite keeps the version in
    /// 32 bits, so a value outside them reads back as another: 2^32,
    /// i64::MIN and i64::MAX all read back as 0.
    Unversioned { path: PathBuf, tables: Vec<String> },
    /// The catalog at `path` is at schema version `from`, older than this
    /// build's `to`, and was opened to be read as it is
    /// ([`Upgrade::Refuse`]): it is left at `from`.
    Older { path: PathBuf, from: i64, to: i64 },
}

/// What [`open_as`] does with a catalog of an older schema version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Upgrade {
    /// Brings it up to this build's version, in one transaction: `serve`,
    /// `migrate` and every command but `check`.
    Migrate,
    /// Refuses it with [`CatalogError::Older`] and writes nothing: `check`,
    /// which reports on the data as it is and must leave an older build
    /// able to open it.
    Refuse,
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CatalogError::WrongKey => {
                f.write_str("the key is not the one the catalog was made with")
            }
            // Both ways on, in the 200 characters that a start shows
            // (`tenants::CAUSE_LIMIT`).
            CatalogError::Missing(tenant) => write!(
                f,
                "the catalog of tenant {tenant} is missing or empty: put back its newest copy, \
                 or give up its vCons with tenant remove {tenant} --force --override-holds"
            ),
            CatalogError::UnknownSchema(version) => {
                write!(f, "schema version {version} is not one this build knows")
            }
            CatalogError::Sqlite(_) => f.write_str("sqlite failed"),
            CatalogError::Io(_) => {
                f.write_str("a file around the catalog could not be read, written or renamed")
            }
            CatalogError::Access { path, .. } => {
                write!(f, "this process may not read and write {}", path.display())
            }
            CatalogError::Unversioned { path, tables } => write!(
                f,
                // The cause first: `check` shows the first 200 characters.
                "{} is damaged, or another program wrote it: it holds tables but no schema version ({})",
                path.display(),
                tables.join(", ")
            ),
            CatalogError::Older { path, from, to } => write!(
                f,
                // The cause first: `check` shows the first 200 characters.
                "schema version {from} is older than this build's {to}, and check does not \
                 migrate it: run vcon-server migrate, which migrates it ({})",
                path.display()
            ),
        }
    }
}

impl std::error::Error for CatalogError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CatalogError::Sqlite(e) => Some(e),
            CatalogError::Io(e) | CatalogError::Access { error: e, .. } => Some(e),
            CatalogError::WrongKey
            | CatalogError::Missing(_)
            | CatalogError::UnknownSchema(_)
            | CatalogError::Unversioned { .. }
            | CatalogError::Older { .. } => None,
        }
    }
}

impl From<rusqlite::Error> for CatalogError {
    fn from(e: rusqlite::Error) -> CatalogError {
        CatalogError::Sqlite(e)
    }
}

/// The slots of the page cache [`initialize`] gives SQLite: the most pages
/// it holds there before it asks malloc for more. The perf gate's
/// workloads peaked at 146 pages (1,000 stores into one tenant, its
/// registry with it; 112 for 500 stores and 1,000 list pages), read with
/// SQLITE_STATUS_PAGECACHE_OVERFLOW on main a910bc9; 256 is that and 75%
/// more. Each slot is a page and SQLite's header (4,368 bytes measured),
/// so the buffer is about 1.07 MiB of locked memory.
pub const PAGE_CACHE_SLOTS: usize = 256;

/// The catalogs' page: SQLCipher's default page size, which they keep.
const CATALOG_PAGE: usize = 4096;

/// Opens a connection to the SQLite file at `path`.
fn connect(path: &Path) -> Result<Connection, CatalogError> {
    if !crate::crypto::ignore_openssl_config() {
        return Err(CatalogError::Io(std::io::Error::other(
            "OpenSSL could not be set up",
        )));
    }
    Ok(Connection::open(path)?)
}

/// SQLite's one-time set-up, done once per process:
///
/// - OpenSSL reads no configuration of the host.
/// - its page cache: a buffer of [`PAGE_CACHE_SLOTS`] pages it takes pages
///   from before malloc. Page-cache growth then grows no malloc arena; it
///   moved between the main arena and a secondary one between runs of one
///   binary, about 75 heap-growth steps (mprotect) of 4 KiB each.
/// - SQLCipher's OpenSSL provider: its tables (about 280 KiB) are made
///   here, in the main malloc arena when the binary calls this on its main
///   thread before any other thread starts. Made at the first tenant open,
///   on a runtime thread, they landed in a secondary arena in some runs,
///   about 70 more steps (gdb trace of the perf gate's workloads, main
///   a910bc9, glibc 2.39).
///
/// A connection opened without it sets SQLite up itself, with no buffer.
///
/// # Errors
///
/// The code SQLite answers when it cannot take the buffer or set itself
/// up; every later call answers the same.
#[allow(unsafe_code, reason = "SQLite is set up through its C interface")]
pub fn initialize() -> Result<(), i32> {
    static DONE: std::sync::OnceLock<Result<(), i32>> = std::sync::OnceLock::new();
    *DONE.get_or_init(|| {
        if !crate::crypto::ignore_openssl_config() {
            return Err(rusqlite::ffi::SQLITE_ERROR);
        }
        let mut header: std::ffi::c_int = 0;
        // SAFETY: SQLITE_CONFIG_PCACHE_HDRSZ writes one int through the
        // pointer, which is to a live int; SQLite takes it at any time.
        let rc = unsafe {
            rusqlite::ffi::sqlite3_config(
                rusqlite::ffi::SQLITE_CONFIG_PCACHE_HDRSZ,
                &raw mut header,
            )
        };
        if rc != rusqlite::ffi::SQLITE_OK {
            return Err(rc);
        }
        let header = usize::try_from(header).map_err(|_| rusqlite::ffi::SQLITE_ERROR)?;
        // SQLite wants each slot 8-byte aligned; u64s are.
        let slot = (CATALOG_PAGE + header).next_multiple_of(8);
        // Kept until the process ends: SQLite holds it from now on.
        let buffer: &'static mut [u64] =
            Box::leak(vec![0_u64; slot / 8 * PAGE_CACHE_SLOTS].into_boxed_slice());
        let (slot, slots) = (
            std::ffi::c_int::try_from(slot).map_err(|_| rusqlite::ffi::SQLITE_ERROR)?,
            std::ffi::c_int::try_from(PAGE_CACHE_SLOTS).map_err(|_| rusqlite::ffi::SQLITE_ERROR)?,
        );
        // SAFETY: the buffer lives for the rest of the process and holds
        // `slots` slots of `slot` bytes, as SQLITE_CONFIG_PAGECACHE needs.
        let rc = unsafe {
            rusqlite::ffi::sqlite3_config(
                rusqlite::ffi::SQLITE_CONFIG_PAGECACHE,
                buffer.as_mut_ptr().cast::<std::ffi::c_void>(),
                slot,
                slots,
            )
        };
        if rc != rusqlite::ffi::SQLITE_OK {
            return Err(rc);
        }
        // SAFETY: sqlite3_initialize takes no argument and may be called
        // from any thread.
        match unsafe { rusqlite::ffi::sqlite3_initialize() } {
            rusqlite::ffi::SQLITE_OK => Ok(()),
            code => Err(code),
        }
    })
}

/// The OpenSSL this build encrypts catalogs with, as the library names
/// itself: `OpenSSL <version> <date>`. With the cargo feature `aws-lc` it is
/// compiled in; with `openssl` it is the system's, which everything else
/// uses too.
///
/// # Errors
///
/// SQLite's error, or [`CatalogError::Io`] when no key can be made.
pub fn openssl() -> Result<String, CatalogError> {
    let conn = connect(Path::new(":memory:"))?;
    conn.pragma_update(None, "cipher_log_level", "NONE")?;
    // SQLCipher names its provider only on a database that has a key.
    let key = Key::generate().map_err(|e| CatalogError::Io(std::io::Error::other(e)))?;
    set_key(&conn, &key)?;
    Ok(conn.pragma_query_value(None, "cipher_provider_version", |r| r.get(0))?)
}

/// Opens the catalog at `path` under `key`, making it with `schema` if it
/// is new, and migrating it if it is older ([`Upgrade::Migrate`]).
pub fn open(path: &Path, key: &Key, schema: &str) -> Result<Connection, CatalogError> {
    open_as(path, key, schema, Upgrade::Migrate)
}

/// Opens the catalog at `path` under `key`, making it with `schema` if it
/// is new; a catalog of an older schema version is migrated or refused as
/// `upgrade` says.
pub fn open_as(
    path: &Path,
    key: &Key,
    schema: &str,
    upgrade: Upgrade,
) -> Result<Connection, CatalogError> {
    // SQLite opens a file it may not write read-only and fails later with
    // its own code, which no longer says why; asking the system first
    // gives the path and its error.
    if let Some(dir) = path.parent() {
        may_use(dir, libc::W_OK | libc::X_OK)?;
    }
    if path.exists() {
        may_use(path, libc::R_OK | libc::W_OK)?;
    } else {
        make_file(path)?;
    }
    let conn = connect(path)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE);
    // SQLCipher otherwise writes its own error lines to standard error, a
    // wrong key among them; this program says what went wrong itself.
    conn.pragma_update(None, "cipher_log_level", "NONE")?;
    set_key(&conn, key)?;
    // SQLCipher reads nothing until the first query, so a wrong key shows
    // here, as a file that is not a database.
    match conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())) {
        Err(e) if e.sqlite_error_code() == Some(ErrorCode::NotADatabase) => {
            return Err(CatalogError::WrongKey);
        }
        other => other?,
    }
    // Each setting is stated even where this build's default already
    // matches (synchronous and secure_delete do), so a change of build
    // flags cannot drop one; the tests read each back.
    let mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
    debug_assert_eq!(mode, "wal");
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    match conn.pragma_query_value(None, "user_version", |r| r.get(0))? {
        0 => {
            // Only a new, empty catalog reads 0. One with tables at 0 is
            // damaged, or another program wrote it (a version outside 32
            // bits reads back as 0): making the tables in it would fail on
            // the first that exists, and say neither the file nor why.
            let found = schema_names(&conn)?;
            if !found.is_empty() {
                return Err(CatalogError::Unversioned {
                    path: path.to_owned(),
                    tables: found,
                });
            }
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(schema)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        from @ 1..SCHEMA_VERSION if upgrade == Upgrade::Refuse => {
            return Err(CatalogError::Older {
                path: path.to_owned(),
                from,
                to: SCHEMA_VERSION,
            });
        }
        from @ 1..SCHEMA_VERSION => {
            // One transaction, so a failed upgrade leaves the old version
            // whole. A tenant catalog has a vcon table, server.sqlite a
            // tenant table, and both an audit log.
            let tx = conn.unchecked_transaction()?;
            let has = |table: &str| -> rusqlite::Result<bool> {
                tx.query_row(
                    "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |r| r.get(0),
                )
            };
            if from < 2 && has("vcon")? {
                tx.execute_batch(VCON_STORED_AT)?;
            }
            if from < 3 && has("tenant")? {
                tx.execute_batch(TENANT_METADATA)?;
            }
            if from < 4 && has("version")? {
                tx.execute_batch(VERSION_PLACES)?;
                tx.execute_batch(PACK_TABLES)?;
            }
            if from < 5 && has("tenant")? {
                tx.execute_batch(USER_TABLES)?;
            }
            if from < 5 && has("audit")? {
                tx.execute_batch(&audit_without_zero())?;
            }
            if from < 6 && has("tenant")? {
                tx.execute_batch(TENANT_ROLE_CAP)?;
            }
            if from < 7 && has("tenant")? {
                tx.execute_batch(TENANT_SETTINGS)?;
            }
            if from < 8 && has("tenant")? {
                tx.execute_batch(SESSIONS)?;
            }
            if from < 9 && has("api_key")? {
                tx.execute_batch(KEY_LIFE)?;
            }
            if from < 10 && has("audit")? {
                // A log older than 5 was made again above from this
                // build's text, the column included.
                if from >= 5 {
                    tx.execute_batch(crate::audit::COUNTED_COLUMN)?;
                }
                tx.execute_batch(crate::audit::COUNTED_BEFORE_10)?;
            }
            if from < 11 && has("tenant")? {
                tx.execute_batch(TENANT_KEY_WRAP)?;
            }
            if from < TENANT_USAGE_VERSION && has("version")? {
                tx.execute_batch(TENANT_USAGE)?;
            }
            if from < TENANT_USAGE_VERSION && has("tenant")? {
                tx.execute_batch(TENANT_LIMITS)?;
            }
            // A log older than 5 was made again above from this build's
            // text, its hash tree included.
            if (5..AUDIT_TREE_VERSION).contains(&from) && has("audit")? {
                tx.execute_batch(crate::audit::TREE_COLUMNS)?;
            }
            if from < AUDIT_TREE_VERSION && has("tenant")? {
                tx.execute_batch(crate::audit::server::SERVER_TABLES)?;
            }
            if from < CONSENT_VERSION && has("vcon")? {
                tx.execute_batch(VCON_CONSENT)?;
            }
            if from < RENEWED_VERSION && has("vcon")? {
                tx.execute_batch(VCON_RENEWED)?;
            }
            // A log older than 5 was made again above from this build's
            // text, its detail columns included.
            if (5..AUDIT_DETAIL_VERSION).contains(&from) && has("audit")? {
                tx.execute_batch(crate::audit::DETAIL_COLUMNS)?;
            }
            if (5..AUDIT_FINGERPRINT_VERSION).contains(&from) && has("audit")? {
                tx.execute_batch(crate::audit::FINGERPRINT_COLUMN)?;
            }
            let has_tree = (AUDIT_TREE_VERSION..AUDIT_SIGNATURES_VERSION).contains(&from);
            if has_tree && has("audit_checkpoint")? {
                tx.execute_batch(crate::audit::SIGNATURES)?;
            }
            if has_tree && has("server_checkpoint")? {
                tx.execute_batch(crate::audit::server::SERVER_SIGNATURES)?;
            }
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        SCHEMA_VERSION => {}
        other => return Err(CatalogError::UnknownSchema(other)),
    }
    Ok(conn)
}

/// The names of the tables and views in the catalog's schema, in order,
/// leaving out SQLite's own (`sqlite_` names): what a catalog that is not
/// new holds.
fn schema_names(conn: &Connection) -> Result<Vec<String>, CatalogError> {
    let mut found = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type IN ('table', 'view') \
         AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name",
    )?;
    let names = found
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(names)
}

/// Whether this process, by its effective ids, may use `path` as `how`
/// asks (`R_OK`, `W_OK`, `X_OK`); if not, the path and the system's error.
#[allow(
    unsafe_code,
    reason = "only the C library answers for the effective ids before Linux 5.8"
)]
pub(crate) fn may_use(path: &Path, how: c_int) -> Result<(), CatalogError> {
    let denied = |error| CatalogError::Access {
        path: path.to_owned(),
        error,
    };
    let text = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| denied(std::io::ErrorKind::InvalidInput.into()))?;
    // SAFETY: `text` is a NUL-terminated path that outlives the call, and
    // faccessat reads only it and the flags.
    if unsafe { libc::faccessat(libc::AT_FDCWD, text.as_ptr(), how, libc::AT_EACCESS) } != 0 {
        return Err(denied(std::io::Error::last_os_error()));
    }
    Ok(())
}

/// Copies the catalog `source` is open on to a new file at `to`, kept
/// under `key`, which must be the key `source` was opened with. It uses
/// SQLite's online backup API and copies every page in one step, so the
/// copy is the catalog as one commit left it, the WAL's committed frames
/// included, while other connections go on writing. `to` must not exist:
/// it is made empty first, so a file already there is never written over.
/// The copy and its directory are synced.
pub fn backup(source: &Connection, to: &Path, key: &Key) -> Result<(), CatalogError> {
    let io = CatalogError::Io;
    make_file(to)?;
    {
        let mut copy = connect(to)?;
        copy.pragma_update(None, "cipher_log_level", "NONE")?;
        set_key(&copy, key)?;
        let backup = rusqlite::backup::Backup::new(source, &mut copy)?;
        // A negative count copies every remaining page in this one step.
        match backup.step(-1)? {
            rusqlite::backup::StepResult::Done => {}
            _ => {
                return Err(io(std::io::Error::other(
                    "the catalog was busy and could not be copied in one step",
                )));
            }
        }
    }
    std::fs::File::open(to)
        .and_then(|f| f.sync_all())
        .map_err(io)?;
    let dir = to.parent().unwrap_or(Path::new("."));
    std::fs::File::open(dir)
        .and_then(|f| f.sync_all())
        .map_err(io)?;
    Ok(())
}

/// Re-encrypts the catalog at `path`, kept under `old`, so that it is kept
/// under `new`: every row, the schema and its version are written to a new
/// file under `new`, which then replaces the old one by rename. A crash
/// leaves either the whole old file or the whole new one, and nothing of
/// the old file's pages is carried into the new one. A file left by an
/// interrupted run is replaced.
pub fn reencrypt(path: &Path, old: &Key, new: &Key) -> Result<(), CatalogError> {
    let copy = copy_under(path, old, new)?;
    replace(path, &copy)
}

/// Writes every row, the schema and its version of the catalog at `path`,
/// kept under `old`, to a new file beside it kept under `new`, and returns
/// that file's path. The old file is only read. A file left there by an
/// interrupted run is replaced.
pub fn copy_under(path: &Path, old: &Key, new: &Key) -> Result<PathBuf, CatalogError> {
    let target = sibling(path, ".rekey");
    for stale in [
        target.clone(),
        sibling(&target, "-wal"),
        sibling(&target, "-shm"),
    ] {
        remove_if_there(&stale)?;
    }
    make_file(&target)?;
    let conn = open(path, old, "")?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let target_text = target
        .to_str()
        .ok_or_else(|| CatalogError::Io(std::io::Error::other("the catalog path is not UTF-8")))?;
    conn.execute("ATTACH DATABASE ?1 AS rekeyed", [target_text])?;
    set_key_of(&conn, c"rekeyed", new)?;
    conn.query_row("SELECT sqlcipher_export('rekeyed')", [], |_| Ok(()))?;
    // A pragma takes no bound parameter; the version is a number read
    // from the catalog itself.
    conn.execute_batch(&format!("PRAGMA rekeyed.user_version = {version}"))?;
    conn.execute("DETACH DATABASE rekeyed", [])?;
    Ok(target)
}

/// Refuses a catalog that is not whole in its one file: a last close empties
/// the WAL, and says nothing when it cannot, on a full disk for one. The
/// changes in it would then be missing from the file taken alone.
pub(crate) fn settled(path: &Path) -> Result<(), CatalogError> {
    match std::fs::metadata(sibling(path, "-wal")) {
        Ok(wal) if wal.len() > 0 => Err(CatalogError::Io(std::io::Error::other(
            "a catalog's WAL was not emptied",
        ))),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(CatalogError::Io(e)),
        _ => Ok(()),
    }
}

/// Makes `copy` the catalog at `path`: it is synced, renamed over `path`,
/// and the directory synced. Every connection to either file must be
/// closed. Their WAL files must be empty, as a last close leaves them; one
/// still holding frames would sit beside the wrong file, so it is refused.
pub fn replace(path: &Path, copy: &Path) -> Result<(), CatalogError> {
    for file in [path, copy] {
        settled(file)?;
        remove_if_there(&sibling(file, "-wal"))?;
        remove_if_there(&sibling(file, "-shm"))?;
    }
    let io = CatalogError::Io;
    std::fs::File::open(copy)
        .and_then(|f| f.sync_all())
        .map_err(io)?;
    std::fs::rename(copy, path).map_err(io)?;
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::File::open(dir)
        .and_then(|f| f.sync_all())
        .map_err(io)?;
    Ok(())
}

/// Makes an empty file at `path`, which must not exist, with the server's
/// file mode: SQLite then opens it as a new database, and makes its WAL
/// and shared-memory files with the same mode.
fn make_file(path: &Path) -> Result<(), CatalogError> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(crate::fs::FILE_MODE)
        .open(path)
        .map(drop)
        .map_err(CatalogError::Io)
}

fn remove_if_there(file: &Path) -> Result<(), CatalogError> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(CatalogError::Io(e)),
        _ => Ok(()),
    }
}

/// `path` with `suffix` added to its file name.
pub(crate) fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Gives SQLCipher the key of `conn`'s database.
fn set_key(conn: &Connection, key: &Key) -> Result<(), CatalogError> {
    set_key_of(conn, c"main", key)
}

/// Gives SQLCipher the key of the attached database `schema` as a raw key,
/// never a passphrase. sqlite3_key_v2 takes the literal straight from its
/// zeroing buffer; a PRAGMA would copy it into SQL text that is not zeroed.
#[allow(
    unsafe_code,
    reason = "SQLCipher takes a key through its C interface alone"
)]
fn set_key_of(conn: &Connection, schema: &std::ffi::CStr, key: &Key) -> Result<(), CatalogError> {
    let literal = key.sqlcipher_raw();
    let len = c_int::try_from(literal.len()).expect("a 67-byte literal");
    // SAFETY: the handle is this open connection's; the name is a valid C
    // string and the key pointer and length are the literal's, both of
    // which outlive the call.
    let rc = unsafe {
        rusqlite::ffi::sqlite3_key_v2(conn.handle(), schema.as_ptr(), literal.as_ptr().cast(), len)
    };
    // The call does not fail on an open connection, so no test reaches this
    // check; it stays to fail closed.
    if rc != rusqlite::ffi::SQLITE_OK {
        return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rc), None).into());
    }
    Ok(())
}

/// Checks on a catalog's schema, for tests.
#[cfg(test)]
mod v5_tests;

#[cfg(test)]
mod v6_tests;

#[cfg(test)]
mod v7_tests;

#[cfg(test)]
mod v8_tests;

#[cfg(test)]
mod v9_tests;

#[cfg(test)]
mod v10_tests;

#[cfg(test)]
mod v11_tests;

#[cfg(test)]
mod v12_tests;

#[cfg(test)]
mod v13_tests;

#[cfg(test)]
mod v14_tests;

#[cfg(test)]
mod v15_tests;

#[cfg(test)]
mod v16_tests;

#[cfg(test)]
mod v17_tests;

#[cfg(test)]
mod v18_tests;

#[cfg(test)]
mod unversioned_more_tests;
#[cfg(test)]
mod unversioned_tests;

#[cfg(test)]
#[allow(
    unsafe_code,
    reason = "SQLite lists the statements of a connection in C alone"
)]
pub(crate) mod testing {
    use std::collections::BTreeMap;
    use std::ffi::CStr;

    use rusqlite::Connection;

    /// The statements `conn` holds prepared: each one's address, and its
    /// SQL with runs of white space made one space.
    pub(crate) fn prepared(conn: &Connection) -> BTreeMap<usize, String> {
        statements(conn)
            .into_iter()
            .map(|(at, (sql, _))| (at, sql))
            .collect()
    }

    /// The statements `conn` holds that SQLite has prepared again since
    /// their first preparation, with how many times: SQLite does so when
    /// the schema changed, or when a new value bound to a parameter may
    /// change the query plan, and each time parses the statement anew.
    pub(crate) fn reprepared(conn: &Connection) -> Vec<(String, i32)> {
        statements(conn)
            .into_values()
            .filter(|(_, again)| *again > 0)
            .collect()
    }

    /// Each statement `conn` holds, by address: its SQL with runs of white
    /// space made one space, and how many times it was prepared again.
    fn statements(conn: &Connection) -> BTreeMap<usize, (String, i32)> {
        let mut kept = BTreeMap::new();
        // SAFETY: the handle is the live connection's, used only on this
        // thread while `conn` is borrowed, and only to walk its statements.
        let db = unsafe { conn.handle() };
        let mut stmt = std::ptr::null_mut();
        loop {
            // SAFETY: `db` is a live connection and `stmt` is null or a
            // statement it gave, which nothing finalizes while `conn` is
            // borrowed.
            stmt = unsafe { rusqlite::ffi::sqlite3_next_stmt(db, stmt) };
            if stmt.is_null() {
                return kept;
            }
            // SAFETY: `stmt` is a live statement of `db`; SQLite keeps its
            // text until the statement is finalized.
            let text = unsafe { rusqlite::ffi::sqlite3_sql(stmt) };
            let sql = if text.is_null() {
                String::new()
            } else {
                // SAFETY: a non-null sqlite3_sql is a NUL-terminated string
                // that lives as long as the statement.
                let sql = unsafe { CStr::from_ptr(text) };
                sql.to_string_lossy()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            // SAFETY: `stmt` is a live statement of `db`; reading a counter
            // without resetting it changes nothing.
            let again = unsafe {
                rusqlite::ffi::sqlite3_stmt_status(
                    stmt,
                    rusqlite::ffi::SQLITE_STMTSTATUS_REPREPARE,
                    0,
                )
            };
            kept.insert(stmt as usize, (sql, again));
        }
    }

    /// Whether some statement `conn` keeps starts with `start`.
    pub(crate) fn keeps(conn: &Connection, start: &str) -> bool {
        prepared(conn).values().any(|sql| sql.starts_with(start))
    }

    /// The columns of `table` that take NULL. `row` gives a value for each
    /// column; each column is tried as NULL in that row, and nothing is
    /// kept. The whole row must insert, so a refusal is the column's.
    pub(crate) fn columns_taking_null(
        conn: &Connection,
        table: &str,
        row: &[(&str, &str)],
    ) -> Vec<String> {
        let insert = |empty: Option<&str>| {
            let columns: Vec<&str> = row.iter().map(|(c, _)| *c).collect();
            let values: Vec<&str> = row
                .iter()
                .map(|(c, v)| if Some(*c) == empty { "NULL" } else { *v })
                .collect();
            let sql = format!(
                "INSERT INTO {table} ({}) VALUES ({})",
                columns.join(", "),
                values.join(", ")
            );
            let tx = conn.unchecked_transaction().expect("begin");
            let taken = tx.execute(&sql, []).is_ok();
            drop(tx);
            taken
        };
        assert!(insert(None), "a whole {table} row inserts");
        row.iter()
            .filter(|(column, _)| insert(Some(column)))
            .map(|(column, _)| format!("{table}.{column}"))
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SCHEMA: &str = "CREATE TABLE note (text TEXT NOT NULL);";
    const MARKER: &str = "plain-record-marker-5f3c9a";

    fn path(dir: &tempfile::TempDir) -> std::path::PathBuf {
        dir.path().join("catalog.sqlite")
    }

    /// Reads one of SQLCipher's own settings.
    pub(crate) fn cipher_setting(conn: &Connection, name: &str) -> String {
        conn.pragma_query_value(None, name, |r| r.get(0))
            .expect(name)
    }

    /// The SQLite in the SQLCipher this build links, as a catalog reports
    /// it: (major, minor, patch).
    fn linked_sqlite(conn: &Connection) -> (u32, u32, u32) {
        let text: String = conn
            .query_row("SELECT sqlite_version()", [], |r| r.get(0))
            .expect("the version");
        let mut parts = text.split('.').map(|part| part.parse().expect("a number"));
        let mut next = || parts.next().expect("three parts");
        (next(), next(), next())
    }

    #[test]
    fn the_linked_sqlite_is_not_one_cve_2026_119375_affects() {
        // RUSTSEC-2026-0459: SQLite before 3.54.0 can return uninitialized
        // page-cache memory when a database is opened beside a -wal file of
        // another page size. An encrypted catalog reports the SQLite that
        // serves it, so this fails if a dependency change brings an
        // affected one back.
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let conn = open(&path(&dir), &key, SCHEMA).expect("opens");
        let linked = linked_sqlite(&conn);
        assert!(linked >= (3, 54, 0), "SQLite {linked:?} is before 3.54.0");
        assert_eq!(
            rusqlite::version_number(),
            i32::try_from(linked.0 * 1_000_000 + linked.1 * 1_000 + linked.2).expect("fits"),
            "the library rusqlite links is the one the catalog runs on"
        );
        let cipher = cipher_setting(&conn, "cipher_version");
        assert!(
            cipher.starts_with("4."),
            "SQLCipher 4, whose file format release 0.4.3 wrote: {cipher}"
        );
    }

    #[test]
    fn a_catalog_runs_with_the_required_settings() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let conn = open(&path(&dir), &key, SCHEMA).expect("opens");
        let text = |p: &str| -> String { conn.pragma_query_value(None, p, |r| r.get(0)).expect(p) };
        let number = |p: &str| -> i64 { conn.pragma_query_value(None, p, |r| r.get(0)).expect(p) };
        assert_eq!(text("journal_mode"), "wal");
        assert_eq!(number("synchronous"), 2, "FULL");
        assert_eq!(number("secure_delete"), 1);
        assert_eq!(number("temp_store"), 2, "MEMORY");
        assert_eq!(number("busy_timeout"), 5000, "milliseconds");
        assert_eq!(cipher_setting(&conn, "cipher_provider"), "openssl");
        assert_eq!(
            cipher_setting(&conn, "cipher_log_level"),
            "NONE",
            "SQLCipher writes no log of its own"
        );
    }

    /// The SQLCipher settings a catalog runs with, read back through
    /// rusqlite's pragma helpers on a second connection to the same file,
    /// equal what plain SQL reads on the first. `open` and `cipher_setting`
    /// use the helpers, so the values must not differ between the two ways
    /// of setting and reading them.
    #[test]
    fn sqlcipher_settings_read_the_same_through_the_pragma_helpers() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let conn = open(&path(&dir), &key, SCHEMA).expect("opens");
        let names = ["cipher_log_level", "cipher_provider", "cipher_page_size"];
        let plain: Vec<String> = names
            .iter()
            .map(|n| {
                conn.query_row(&format!("PRAGMA {n}"), [], |r| r.get(0))
                    .unwrap_or_else(|e| panic!("{n} as plain SQL: {e}"))
            })
            .collect();

        let helpers = Connection::open(path(&dir)).expect("opens again");
        // Before the key, as `open` does it: the helper must not need to
        // read an encrypted file to take the name.
        helpers
            .pragma_update(None, "cipher_log_level", "NONE")
            .expect("cipher_log_level through pragma_update");
        set_key(&helpers, &key).expect("keyed");
        let notes: i64 = helpers
            .query_row("SELECT count(*) FROM note", [], |r| r.get(0))
            .expect("the key opens the same catalog");
        assert_eq!(notes, 0);
        let read: Vec<String> = names
            .iter()
            .map(|n| {
                helpers
                    .pragma_query_value(None, n, |r| r.get(0))
                    .unwrap_or_else(|e| panic!("{n} through pragma_query_value: {e}"))
            })
            .collect();
        assert_eq!(read, plain);
        assert_eq!(plain[0], "NONE");
        let ours: Vec<String> = names.iter().map(|n| cipher_setting(&conn, n)).collect();
        assert_eq!(ours, plain, "cipher_setting reads what plain SQL reads");
    }

    /// rusqlite's pragma helpers take SQLCipher's pragma names, which
    /// rusqlite 0.41.0 refused with "Invalid pragma" (0.41.1 stopped
    /// checking names in a SQLCipher build). `open` and `backup` set
    /// `cipher_log_level` through a helper, so a rusqlite that refuses the
    /// name again must fail here, by name, not in every test that opens a
    /// catalog.
    #[test]
    fn rusqlite_takes_sqlcipher_names_in_its_pragma_helpers() {
        let conn = Connection::open_in_memory().expect("opens");
        let taken = conn.pragma_update(None, "cipher_log_level", "NONE");
        assert!(
            taken.is_ok(),
            "this rusqlite refuses SQLCipher's pragma names ({taken:?}): catalog::open and \
             catalog::backup set cipher_log_level through pragma_update"
        );
        let level: String = conn
            .pragma_query_value(None, "cipher_log_level", |r| r.get(0))
            .expect("cipher_log_level through pragma_query_value");
        assert_eq!(level, "NONE", "and reads back what was set");
    }

    /// Every dependency comes from crates.io. Until rusqlite 0.41.1 the
    /// tests used a git fork of rusqlite, with a `[patch]` for its
    /// libsqlite3-sys, so every build fetched from github.com; these hold
    /// the manifests, the lockfiles and the pages to the state without it.
    mod sources {
        use std::path::PathBuf;

        fn read(relative: &str) -> String {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative);
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        }

        fn table(text: &str) -> toml::Table {
            text.parse().expect("toml")
        }

        /// The dependencies of `manifest` that name a git repository, as
        /// `<table>.<name>`, from the three dependency tables.
        fn git_dependencies(manifest: &toml::Table) -> Vec<String> {
            ["dependencies", "dev-dependencies", "build-dependencies"]
                .iter()
                .filter_map(|kind| Some((kind, manifest.get(*kind)?.as_table()?)))
                .flat_map(|(kind, deps)| {
                    deps.iter()
                        .filter(|(_, spec)| spec.get("git").is_some())
                        .map(move |(name, _)| format!("{kind}.{name}"))
                })
                .collect()
        }

        #[test]
        fn the_git_dependency_reader_finds_one_in_any_table() {
            let manifest = table(
                "[dependencies]\nplain = \"1\"\n\
                 [dev-dependencies]\nforked = { package = \"plain\", git = \"https://example.com/forked\" }\n\
                 [build-dependencies]\nother = { git = \"https://example.com/other\", rev = \"abc\" }\n",
            );
            assert_eq!(
                git_dependencies(&manifest),
                ["dev-dependencies.forked", "build-dependencies.other"],
                "each git dependency, with its table"
            );
            assert!(
                git_dependencies(&table("[dependencies]\nplain = \"1\"\n")).is_empty(),
                "a crates.io dependency is not one"
            );
            assert!(
                git_dependencies(&table("[package]\nname = \"none\"\n")).is_empty(),
                "a manifest with no dependency table has none"
            );
        }

        #[test]
        fn no_dependency_comes_from_a_git_repository() {
            let manifest = table(&read("Cargo.toml"));
            assert_eq!(
                git_dependencies(&manifest),
                [] as [&str; 0],
                "vcon-server's Cargo.toml"
            );
            let server = &manifest["dependencies"]["rusqlite"];
            assert!(
                server.get("version").is_some()
                    && server.get("git").is_none()
                    && server.get("path").is_none(),
                "the server's rusqlite comes from crates.io"
            );
            assert!(
                manifest["dev-dependencies"].get("rusqlite_fork").is_none(),
                "the fork is gone"
            );
        }

        #[test]
        fn the_workspace_patches_nothing() {
            let workspace = table(&read("../../Cargo.toml"));
            assert!(
                workspace.get("patch").is_none(),
                "no [patch] table: {:?}",
                workspace.get("patch")
            );
        }

        #[test]
        fn no_lockfile_names_a_git_source() {
            for lockfile in ["../../Cargo.lock", "../../fuzz/Cargo.lock"] {
                let lock = read(lockfile);
                let git: Vec<&str> = lock
                    .lines()
                    .filter(|l| l.starts_with("source = \"git+"))
                    .collect();
                assert_eq!(git, [] as [&str; 0], "{lockfile}");
            }
        }

        /// SQLCipher uses the library that everything else uses.
        #[cfg(feature = "openssl")]
        #[test]
        fn the_linked_openssl_is_the_system_s() {
            assert_eq!(
                super::super::openssl().expect("the provider names itself"),
                crate::crypto::library(),
                "one library in the process"
            );
        }

        #[cfg(feature = "aws-lc")]
        #[test]
        fn the_linked_openssl_is_the_one_the_lockfile_names() {
            // scripts/check_bundled_openssl.py judges the lockfile, so a
            // build that took OpenSSL from anywhere else would pass it.
            let lock = table(&read("../../Cargo.lock"));
            let locked = lock["package"]
                .as_array()
                .expect("packages")
                .iter()
                .find(|p| p["name"].as_str() == Some("openssl-src"))
                .and_then(|p| p["version"].as_str()?.split_once('+'))
                .map(|(_, openssl)| format!("OpenSSL {openssl} "))
                .expect("openssl-src names the OpenSSL release it holds");
            let linked = super::super::openssl().expect("the provider names itself");
            assert!(
                linked.starts_with(&locked),
                "linked {linked:?}, locked {locked:?}"
            );
        }

        #[test]
        fn the_pages_name_no_fork() {
            let development = read("../../website/content/docs/development.md");
            assert!(
                !development.contains("\n## Test dependency from a fork\n"),
                "the Development page's section on the fork is gone"
            );
            let install = read("../../website/content/docs/install.md");
            let build = install
                .split("\n## ")
                .find(|s| s.starts_with("Build from source\n"))
                .expect("a Build from source section");
            assert!(
                build.contains("mkdir -p .cargo && cargo vendor >> .cargo/config.toml\n"),
                "the vendoring command"
            );
            assert!(build.contains("cargo build --release --offline\n"));
            for page in [&development, &install] {
                assert!(!page.contains("NormB/rusqlite"), "no page names the fork");
                assert!(!page.contains("rusqlite fork"), "no page speaks of a fork");
            }
            let release = install
                .split("\n## ")
                .find(|s| s.starts_with("Download a release\n"))
                .expect("a release section");
            assert!(
                release.contains("crates.io"),
                "says where the release's rusqlite comes from"
            );
        }
    }

    #[test]
    fn the_schema_is_made_once_at_the_current_version() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let conn = open(&path(&dir), &key, SCHEMA).expect("opens");
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("version");
        assert_eq!(version, SCHEMA_VERSION);
        conn.execute("INSERT INTO note (text) VALUES ('kept')", [])
            .expect("insert");
        drop(conn);
        let conn =
            open(&path(&dir), &key, SCHEMA).expect("reopens without making the schema again");
        let kept: String = conn
            .query_row("SELECT text FROM note", [], |r| r.get(0))
            .expect("row");
        assert_eq!(kept, "kept");
    }

    #[test]
    fn an_unknown_schema_version_is_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let conn = open(&path(&dir), &key, SCHEMA).expect("opens");
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .expect("set version");
        drop(conn);
        assert!(matches!(
            open(&path(&dir), &key, SCHEMA),
            Err(CatalogError::UnknownSchema(v)) if v == SCHEMA_VERSION + 1
        ));
    }

    /// A catalog made at version 1 opens at the current version, its rows
    /// kept. One with no vCon table and no tenant table changes only its
    /// number; the tenant catalog's upgrade is tested with the Store, and
    /// server.sqlite's with the registry.
    #[test]
    fn a_version_1_catalog_is_upgraded_to_the_current_version() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let conn = open(&path(&dir), &key, SCHEMA).expect("opens");
        conn.execute("INSERT INTO note (text) VALUES ('kept')", [])
            .expect("insert");
        conn.pragma_update(None, "user_version", 1)
            .expect("set version");
        drop(conn);
        let conn = open(&path(&dir), &key, "").expect("upgrades");
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("version");
        assert_eq!(
            version, SCHEMA_VERSION,
            "the catalog is brought to the current version"
        );
        assert_eq!(notes(&conn), vec!["kept"]);
    }

    /// The path a re-encryption writes before its rename.
    fn rekeyed(dir: &tempfile::TempDir) -> std::path::PathBuf {
        dir.path().join("catalog.sqlite.rekey")
    }

    fn notes(conn: &Connection) -> Vec<String> {
        conn.prepare("SELECT text FROM note ORDER BY rowid")
            .expect("prepare")
            .query_map([], |r| r.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows")
    }

    #[test]
    fn a_reencrypted_catalog_opens_under_the_new_key_only_and_keeps_every_row() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (old, new) = (Key::generate().expect("key"), Key::generate().expect("key"));
        let conn = open(&path(&dir), &old, SCHEMA).expect("opens");
        for n in 0..300 {
            conn.execute("INSERT INTO note (text) VALUES (?1)", [format!("note {n}")])
                .expect("insert");
        }
        drop(conn);
        reencrypt(&path(&dir), &old, &new).expect("re-encrypted");
        let raw = std::fs::read(path(&dir)).expect("the file");
        assert!(
            !raw.windows(8).any(|w| w == b"note 299"),
            "no row is written in the clear"
        );
        assert!(matches!(
            open(&path(&dir), &old, SCHEMA),
            Err(CatalogError::WrongKey)
        ));
        let conn = open(&path(&dir), &new, SCHEMA).expect("opens under the new key");
        let kept = notes(&conn);
        assert_eq!(
            kept,
            (0..300).map(|n| format!("note {n}")).collect::<Vec<_>>(),
            "every row is kept, each with its own text, in order"
        );
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("version");
        assert_eq!(version, SCHEMA_VERSION, "the schema version is kept");
        let mode: String = conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .expect("mode");
        assert_eq!(mode, "wal");
        drop(conn);
        let mut left: Vec<String> = std::fs::read_dir(dir.path())
            .expect("list")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["catalog.sqlite"], "no temporary file is left");
    }

    #[test]
    fn a_file_left_by_an_interrupted_reencryption_is_replaced() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (old, new) = (Key::generate().expect("key"), Key::generate().expect("key"));
        let conn = open(&path(&dir), &old, SCHEMA).expect("opens");
        conn.execute("INSERT INTO note (text) VALUES ('kept')", [])
            .expect("insert");
        drop(conn);
        std::fs::write(rekeyed(&dir), b"half a file").expect("leftover");
        reencrypt(&path(&dir), &old, &new).expect("re-encrypted");
        let conn = open(&path(&dir), &new, SCHEMA).expect("opens");
        assert_eq!(notes(&conn), ["kept"]);
        assert!(!rekeyed(&dir).exists());
    }

    /// A WAL holding frames belongs to its own file: renaming that file
    /// without them would lose committed rows, and leaving the old one's
    /// beside the new file would corrupt it. Either refuses the rename.
    #[test]
    fn a_replace_refuses_while_either_wal_holds_frames() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let copy = dir.path().join("catalog.sqlite.rekey");
        for busy in [path(&dir), copy.clone()] {
            for file in [path(&dir), copy.clone()] {
                for leftover in ["", "-wal", "-shm"] {
                    let _ = std::fs::remove_file(sibling(&file, leftover));
                }
                drop(open(&file, &key, SCHEMA).expect("made"));
            }
            let held = open(&busy, &key, SCHEMA).expect("opens");
            held.pragma_update(None, "wal_autocheckpoint", 0)
                .expect("no checkpoint");
            held.execute("INSERT INTO note (text) VALUES ('in the wal')", [])
                .expect("insert");
            assert!(
                std::fs::metadata(sibling(&busy, "-wal")).is_ok_and(|m| m.len() > 0),
                "the WAL holds the row"
            );
            assert!(
                matches!(replace(&path(&dir), &copy), Err(CatalogError::Io(_))),
                "{}",
                busy.display()
            );
            assert!(copy.exists(), "nothing was renamed");
            drop(held);
        }
    }

    #[test]
    fn reencrypting_under_the_wrong_key_changes_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (old, new) = (Key::generate().expect("key"), Key::generate().expect("key"));
        drop(open(&path(&dir), &old, SCHEMA).expect("opens"));
        let other = Key::generate().expect("key");
        assert!(matches!(
            reencrypt(&path(&dir), &other, &new),
            Err(CatalogError::WrongKey)
        ));
        assert!(
            open(&path(&dir), &old, SCHEMA).is_ok(),
            "still under the old key"
        );
    }

    #[test]
    fn a_backup_holds_every_committed_row_and_opens_under_the_same_key_only() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let source = open(&path(&dir), &key, SCHEMA).expect("opens");
        source
            .execute("INSERT INTO note (text) VALUES ('committed')", [])
            .expect("insert");
        // A second connection holds a write transaction open: its row is
        // not committed, so the copy must not hold it.
        let writer = open(&path(&dir), &key, SCHEMA).expect("opens");
        writer.execute_batch("BEGIN IMMEDIATE").expect("begin");
        writer
            .execute("INSERT INTO note (text) VALUES ('uncommitted')", [])
            .expect("insert");
        let copy = dir.path().join("copy.sqlite");
        backup(&source, &copy, &key).expect("backs up");
        writer.execute_batch("COMMIT").expect("commit");
        assert!(
            !sibling(&copy, "-wal").exists()
                || std::fs::metadata(sibling(&copy, "-wal"))
                    .expect("wal")
                    .len()
                    == 0,
            "the copy is whole in its own file"
        );
        let reopened = open(&copy, &key, "").expect("the copy opens under the same key");
        let notes: Vec<String> = reopened
            .prepare("SELECT text FROM note")
            .expect("prepare")
            .query_map([], |r| r.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows");
        assert_eq!(notes, ["committed"]);
        let version: i64 = reopened
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("version");
        assert_eq!(version, SCHEMA_VERSION);
        drop(reopened);
        let other = Key::generate().expect("key");
        assert!(matches!(
            open(&copy, &other, ""),
            Err(CatalogError::WrongKey)
        ));
    }

    #[test]
    fn a_backup_holds_rows_still_in_the_source_wal_and_no_plain_text() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let source = open(&path(&dir), &key, SCHEMA).expect("opens");
        source
            .execute("INSERT INTO note (text) VALUES (?1)", [MARKER])
            .expect("insert");
        assert!(
            std::fs::metadata(sibling(&path(&dir), "-wal"))
                .expect("wal")
                .len()
                > 0,
            "the row is still in the WAL"
        );
        let copy = dir.path().join("copy.sqlite");
        backup(&source, &copy, &key).expect("backs up");
        let bytes = std::fs::read(&copy).expect("read the copy");
        assert!(
            !bytes.windows(MARKER.len()).any(|w| w == MARKER.as_bytes()),
            "the copy is encrypted"
        );
        let reopened = open(&copy, &key, "").expect("opens");
        let count: i64 = reopened
            .query_row("SELECT count(*) FROM note WHERE text = ?1", [MARKER], |r| {
                r.get(0)
            })
            .expect("count");
        assert_eq!(count, 1);
    }

    #[test]
    fn a_backup_never_writes_over_a_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let source = open(&path(&dir), &key, SCHEMA).expect("opens");
        let copy = dir.path().join("copy.sqlite");
        std::fs::write(&copy, b"something else").expect("write");
        assert!(matches!(
            backup(&source, &copy, &key),
            Err(CatalogError::Io(_))
        ));
        assert_eq!(std::fs::read(&copy).expect("read"), b"something else");
    }

    #[test]
    fn a_wrong_key_does_not_open_the_catalog() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        drop(open(&path(&dir), &key, SCHEMA).expect("opens"));
        let other = Key::generate().expect("key");
        assert!(matches!(
            open(&path(&dir), &other, SCHEMA),
            Err(CatalogError::WrongKey)
        ));
        assert!(
            open(&path(&dir), &key, SCHEMA).is_ok(),
            "the right key still opens it"
        );
    }

    /// A catalog file or directory this process may not write is named,
    /// with the system's error, and never taken for a wrong key.
    #[test]
    fn a_catalog_the_process_may_not_write_is_an_access_error_naming_the_path() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path, m| {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).expect("chmod")
        };
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        drop(open(&path(&dir), &key, SCHEMA).expect("opens"));
        for (target, read_only) in [(path(&dir), 0o400), (dir.path().to_owned(), 0o500)] {
            mode(&target, read_only);
            let refused = open(&path(&dir), &key, SCHEMA);
            mode(&target, if target.is_dir() { 0o700 } else { 0o600 });
            match refused {
                Err(CatalogError::Access { path, error }) => {
                    assert_eq!(path, target);
                    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
                }
                other => panic!("{}: {other:?}", target.display()),
            }
        }
        assert!(
            open(&path(&dir), &key, SCHEMA).is_ok(),
            "opens once allowed"
        );
    }

    /// A row that cannot insert at all would make every column look as if
    /// it refused NULL.
    #[test]
    #[should_panic(expected = "a whole note row inserts")]
    fn the_null_check_needs_a_row_that_inserts() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let conn = open(&path(&dir), &key, SCHEMA).expect("opens");
        testing::columns_taking_null(&conn, "note", &[("misspelt", "'a'")]);
    }

    /// Run while the connection is open, so the commit is still in the WAL.
    #[test]
    fn no_plain_record_reaches_the_catalog_or_its_wal() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let conn = open(&path(&dir), &key, SCHEMA).expect("opens");
        conn.execute("INSERT INTO note (text) VALUES (?1)", [MARKER])
            .expect("insert");
        let wal = std::fs::metadata(dir.path().join("catalog.sqlite-wal")).expect("a WAL");
        assert!(wal.len() > 0, "the commit is in the WAL");
        for entry in std::fs::read_dir(dir.path()).expect("list") {
            let file = entry.expect("entry").path();
            let bytes = std::fs::read(&file).expect("read");
            assert!(
                !bytes.windows(MARKER.len()).any(|w| w == MARKER.as_bytes()),
                "plain record in {}",
                file.display()
            );
        }
        drop(conn);
    }
}
