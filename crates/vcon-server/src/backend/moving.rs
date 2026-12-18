// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Every row a deployment's catalogs hold, read out of one backend to be
//! written into the other by `vcon-server catalog move`, and compared
//! after the copy: a tenant's catalog ([`TenantRows`]) and the registry
//! ([`RegistryRows`]), each with its audit log ([`LogRows`]).
//!
//! The values are the ones the catalogs mean, whatever either backend
//! seals or keys: a uuid, a form, a consent record and an audit record's
//! target in the clear, a wrapped data key and a time as stored. What
//! cannot be kept across backends is left out of the comparison and
//! named here: the `seq` of an audit record (one numbering for every
//! tenant in PostgreSQL, one per catalog in a data directory) and the
//! `seq` the start of a log's tree names, which is that numbering's. A
//! record's place `n` and its leaf, which the tree and its signed
//! checkpoints are made of, are kept.

use rusqlite::{Connection, OptionalExtension};

use crate::audit::chain::{self, Check, Detail, Log, Record, Signer};
use crate::audit::server::StoredServer;
use crate::audit::tree::{Stored, StoredKey};
use crate::backend::{KeyRow, MembershipRow, RegistryTx, TenantRow, UserRow};
use crate::ids::{FileId, KeyId, TenantId, VersionId};
use crate::tenants::TenantError;
use uuid::Uuid;

/// One record of an audit log, every column of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordRow {
    /// The record's number in its backend: not compared, not copied.
    pub seq: i64,
    pub at: String,
    pub actor: String,
    pub action: String,
    pub target: Option<String>,
    pub version: Option<String>,
    pub status: Option<i64>,
    pub count: i64,
    pub counted: bool,
    pub n: Option<i64>,
    pub leaf: Option<Vec<u8>>,
    pub closes: Option<i64>,
    pub purpose: Option<String>,
    pub signer_kid: Option<String>,
    pub signer_alg: Option<String>,
    pub signer_check: Option<String>,
    pub fingerprint: Option<String>,
}

impl RecordRow {
    /// The record without its backend's number.
    fn kept(&self) -> RecordRow {
        RecordRow {
            seq: 0,
            ..self.clone()
        }
    }

    /// Whether the record's stored leaf is the leaf its columns make at
    /// its place in `log`: a record of the tree that does not hold
    /// together is not copied. A record from before the tree has neither.
    pub fn leaf_holds(&self, log: Log) -> bool {
        let (Some(n), Some(leaf)) = (self.n, self.leaf.as_deref()) else {
            return self.n.is_none() && self.leaf.is_none();
        };
        let Ok(n) = u64::try_from(n) else {
            return false;
        };
        let check = match self.signer_check.as_deref() {
            None => None,
            Some(word) => match Check::named(word) {
                Some(check) => Some(check),
                None => return false,
            },
        };
        let signer = match (&self.signer_kid, &self.signer_alg) {
            (Some(kid), Some(alg)) => Some(Signer {
                kid: kid.clone(),
                alg: alg.clone(),
                check,
            }),
            (None, None) if check.is_none() => None,
            _ => return false,
        };
        let closes = match self.closes.map(u64::try_from) {
            None => None,
            Some(Ok(closes)) => Some(closes),
            Some(Err(_)) => return false,
        };
        let record = Record {
            at: &self.at,
            actor: &self.actor,
            action: &self.action,
            target: self.target.as_deref(),
            version: self.version.as_deref(),
            status: self.status,
            counted: self.counted,
            count: self.count,
            closes,
            detail: Detail {
                purpose: self.purpose.as_deref(),
                signer: signer.as_ref(),
                fingerprint: self.fingerprint.as_deref(),
            },
        };
        chain::leaf_hash(log, n, &record).as_slice() == leaf
    }
}

/// An audit log: its records by seq, the start of its tree (the seq of
/// the last record before the tree, and how many there were), its signed
/// checkpoints by n, and its signing keys by ordinal, seeds included.
#[derive(Debug, Clone, Default)]
pub struct LogRows {
    pub records: Vec<RecordRow>,
    pub chain: Option<(i64, i64)>,
    pub checkpoints: Vec<Stored>,
    pub keys: Vec<StoredKey>,
}

impl LogRows {
    /// The first difference between two logs, by what the move keeps.
    fn differs(&self, other: &LogRows) -> Option<&'static str> {
        if self.records.len() != other.records.len() {
            return Some("the number of audit records");
        }
        if self
            .records
            .iter()
            .zip(&other.records)
            .any(|(a, b)| a.kept() != b.kept())
        {
            return Some("an audit record");
        }
        if self.chain.map(|c| c.1) != other.chain.map(|c| c.1) {
            return Some("the start of the audit log's tree");
        }
        if self.checkpoints != other.checkpoints {
            return Some("the audit log's checkpoints");
        }
        let keys = |log: &LogRows| {
            log.keys
                .iter()
                .map(|k| (k.ordinal, k.key_id, k.public, k.seed))
                .collect::<Vec<_>>()
        };
        if keys(self) != keys(other) {
            return Some("the audit log's signing keys");
        }
        None
    }
}

/// A vCon's row: its uuid, current version, deletion, hold, first store,
/// consent record as stored, and renewal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VconRaw {
    pub uuid: Uuid,
    pub current: Option<VersionId>,
    pub deleted_at: Option<i64>,
    pub hold: i64,
    pub stored_at: i64,
    pub consent: Option<Vec<u8>>,
    pub renewed_at: Option<i64>,
}

/// A version's row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRaw {
    pub version: VersionId,
    pub uuid: Uuid,
    pub form: String,
    pub gzip: bool,
    pub size: i64,
    pub stored_at: i64,
    pub hidden_at: Option<i64>,
    pub key: KeyId,
    pub wrapped: Vec<u8>,
    /// The pack file, row group and row; None for a version in its object.
    pub place: Option<(FileId, i64, i64)>,
}

/// Every row of a tenant's catalog. Versions are in the order they were
/// written, which a copy keeps.
#[derive(Debug, Clone, Default)]
pub struct TenantRows {
    pub vcons: Vec<VconRaw>,
    pub versions: Vec<VersionRaw>,
    pub tombstones: Vec<(Uuid, i64)>,
    pub key_use: Vec<(KeyId, i64)>,
    /// The storage counter: bytes, versions, vCons.
    pub usage: Option<(i64, i64, i64)>,
    /// The pack files, manifests and purges of pack files the catalog
    /// records: a catalog with any is not moved.
    pub packs: u64,
    pub log: LogRows,
}

impl TenantRows {
    /// The first difference between two copies of a catalog.
    pub fn differs(&self, other: &TenantRows) -> Option<&'static str> {
        let sorted = |mut v: Vec<VconRaw>| {
            v.sort_by_key(|v| v.uuid);
            v
        };
        let mut a = self.versions.clone();
        let mut b = other.versions.clone();
        a.sort_by_key(|v| v.version.0);
        b.sort_by_key(|v| v.version.0);
        let tombs = |mut t: Vec<(Uuid, i64)>| {
            t.sort();
            t
        };
        let uses = |mut k: Vec<(KeyId, i64)>| {
            k.sort_by_key(|(key, _)| key.0);
            k
        };
        if sorted(self.vcons.clone()) != sorted(other.vcons.clone()) {
            Some("the vCons")
        } else if a != b {
            Some("the versions")
        } else if tombs(self.tombstones.clone()) != tombs(other.tombstones.clone()) {
            Some("the purged uuids")
        } else if uses(self.key_use.clone()) != uses(other.key_use.clone()) {
            Some("the tenant keys' counts of wraps")
        } else if self.usage != other.usage {
            Some("the storage counter")
        } else if self.packs != other.packs {
            Some("the pack files")
        } else {
            self.log.differs(&other.log)
        }
    }
}

/// Every row of the registry that a move keeps. The sessions of users
/// who signed in are not kept: they end at the move.
#[derive(Debug, Clone, Default)]
pub struct RegistryRows {
    pub tenants: Vec<TenantRow>,
    pub keys: Vec<KeyRow>,
    pub users: Vec<UserRow>,
    pub memberships: Vec<MembershipRow>,
    pub settings: Vec<(TenantId, String, String)>,
    pub limits: Vec<(TenantId, String, String)>,
    /// The master key's count of wraps and when its use began.
    pub master: Option<(i64, i64)>,
    pub deployment: Option<[u8; 16]>,
    pub servers: Vec<StoredServer>,
    pub log: LogRows,
}

impl RegistryRows {
    /// The first difference between two copies of a registry.
    pub fn differs(&self, other: &RegistryRows) -> Option<&'static str> {
        let tenants = |r: &RegistryRows| {
            let mut t = r.tenants.clone();
            t.sort_by_key(|t| t.id.0);
            t
        };
        let members = |r: &RegistryRows| {
            let mut m = r.memberships.clone();
            m.sort_by_key(|m| (m.user.0, m.tenant.map(|t| t.0)));
            m
        };
        let named = |rows: &[(TenantId, String, String)]| {
            let mut rows = rows.to_vec();
            rows.sort_by(|a, b| (a.0.0, &a.1).cmp(&(b.0.0, &b.1)));
            rows
        };
        if tenants(self) != tenants(other) {
            Some("the tenants")
        } else if self.keys != other.keys {
            Some("the access keys")
        } else if self.users != other.users {
            Some("the users")
        } else if members(self) != members(other) {
            Some("the memberships")
        } else if named(&self.settings) != named(&other.settings) {
            Some("the tenants' settings")
        } else if named(&self.limits) != named(&other.limits) {
            Some("the tenants' limits")
        } else if self.master != other.master {
            Some("the master key's count of wraps")
        } else if self.deployment != other.deployment {
            Some("the deployment's id")
        } else if self.servers != other.servers {
            Some("the server checkpoints")
        } else {
            self.log.differs(&other.log)
        }
    }
}

/// Every row of the registry `tx` reads that a move keeps, but its log,
/// which each backend reads its own way: `log`. `master` is the id of the
/// master key whose use is counted.
///
/// # Errors
///
/// [`TenantError::Io`] when a row cannot be read.
pub fn registry_rows(
    tx: &mut dyn RegistryTx,
    master: KeyId,
    log: LogRows,
) -> Result<RegistryRows, TenantError> {
    let wraps = i64::try_from(tx.master_wraps(master)?).map_err(|_| TenantError::Io)?;
    let master = tx.master_since(master)?.map(|since| (wraps, since));
    Ok(RegistryRows {
        tenants: tx.tenants()?,
        keys: tx.keys(None)?,
        users: tx.users()?,
        memberships: tx.memberships()?,
        settings: tx.all_settings()?,
        limits: tx.all_limits()?,
        master,
        deployment: tx.deployment().map_err(|_| TenantError::Io)?,
        servers: tx.server_checkpoints().map_err(|_| TenantError::Io)?,
        log,
    })
}

/// Writes `rows` but the log into the empty registry of `tx`, whose
/// master key is `master`.
///
/// # Errors
///
/// [`TenantError::Io`] when a row cannot be written.
pub fn load_registry(
    tx: &mut dyn RegistryTx,
    rows: &RegistryRows,
    master: KeyId,
) -> Result<(), TenantError> {
    for tenant in &rows.tenants {
        tx.insert_tenant(tenant)?;
    }
    for key in &rows.keys {
        tx.insert_key(key)?;
    }
    for user in &rows.users {
        tx.insert_user(user)?;
    }
    for membership in &rows.memberships {
        tx.insert_membership(membership)?;
    }
    for (tenant, name, value) in &rows.settings {
        tx.put_setting(*tenant, name, value)?;
    }
    for (tenant, name, value) in &rows.limits {
        tx.put_limit(*tenant, name, value)?;
    }
    if let Some((wraps, since)) = rows.master {
        for _ in 0..wraps {
            tx.add_master_wrap(master, since)?;
        }
    }
    if let Some(id) = rows.deployment
        && tx.make_deployment(id).map_err(|_| TenantError::Io)? != id
    {
        return Err(TenantError::Io);
    }
    for server in &rows.servers {
        tx.add_server_checkpoint(server)
            .map_err(|_| TenantError::Io)?;
    }
    Ok(())
}

/// A 16-byte id from a column.
fn id16(bytes: Vec<u8>) -> rusqlite::Result<[u8; 16]> {
    fixed(bytes)
}

/// `N` bytes from a column.
fn fixed<const N: usize>(bytes: Vec<u8>) -> rusqlite::Result<[u8; N]> {
    bytes.try_into().map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Blob,
            "a column is not the length of its kind".into(),
        )
    })
}

/// Every record, the tree's start, the checkpoints and the signing keys
/// of the local log in `conn` (a tenant's catalog or server.sqlite).
///
/// # Errors
///
/// The database's error when a row cannot be read.
pub fn local_log(conn: &Connection) -> Result<LogRows, crate::audit::AuditError> {
    let mut statement = conn.prepare(
        "SELECT seq, at, actor, action, target, version, status, count, counted, n, leaf, \
         closes, purpose, signer_kid, signer_alg, signer_check, fingerprint FROM audit ORDER BY seq",
    )?;
    let records = statement
        .query_map([], |r| {
            Ok(RecordRow {
                seq: r.get(0)?,
                at: r.get(1)?,
                actor: r.get(2)?,
                action: r.get(3)?,
                target: r.get(4)?,
                version: r.get(5)?,
                status: r.get(6)?,
                count: r.get(7)?,
                counted: r.get(8)?,
                n: r.get(9)?,
                leaf: r.get(10)?,
                closes: r.get(11)?,
                purpose: r.get(12)?,
                signer_kid: r.get(13)?,
                signer_alg: r.get(14)?,
                signer_check: r.get(15)?,
                fingerprint: r.get(16)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let chain = conn
        .query_row(
            "SELECT legacy_max_seq, legacy_count FROM audit_chain",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let checkpoints = crate::audit::local_tree::checkpoints(conn, 0)?;
    let mut statement = conn
        .prepare("SELECT ordinal, key_id, public, seed FROM audit_signing_key ORDER BY ordinal")?;
    let keys = statement
        .query_map([], |r| {
            Ok(StoredKey {
                ordinal: r.get(0)?,
                key_id: id16(r.get(1)?)?,
                public: fixed(r.get(2)?)?,
                seed: fixed(r.get(3)?)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(LogRows {
        records,
        chain,
        checkpoints,
        keys,
    })
}

/// Every row of the local tenant catalog in `conn`, its log included.
///
/// # Errors
///
/// The database's error when a row cannot be read.
pub fn local_tenant(conn: &Connection) -> Result<TenantRows, crate::audit::AuditError> {
    let uuid = |bytes: Vec<u8>| id16(bytes).map(Uuid::from_bytes);
    let mut statement = conn.prepare(
        "SELECT uuid, current, deleted_at, hold, stored_at, consent, renewed_at FROM vcon \
         ORDER BY rowid",
    )?;
    let vcons = statement
        .query_map([], |r| {
            Ok(VconRaw {
                uuid: uuid(r.get(0)?)?,
                current: r
                    .get::<_, Option<Vec<u8>>>(1)?
                    .map(|v| id16(v).map(VersionId))
                    .transpose()?,
                deleted_at: r.get(2)?,
                hold: r.get(3)?,
                stored_at: r.get(4)?,
                consent: r.get::<_, Option<String>>(5)?.map(String::into_bytes),
                renewed_at: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut statement = conn.prepare(
        "SELECT version, uuid, form, gzip, size, stored_at, hidden_at, tenant_key_id, \
         wrapped_key, place_file, place_group, place_row FROM version ORDER BY rowid",
    )?;
    let versions = statement
        .query_map([], |r| {
            let file: Option<Vec<u8>> = r.get(9)?;
            let place = match (
                file,
                r.get::<_, Option<i64>>(10)?,
                r.get::<_, Option<i64>>(11)?,
            ) {
                (Some(file), Some(group), Some(row)) => Some((FileId(id16(file)?), group, row)),
                _ => None,
            };
            Ok(VersionRaw {
                version: VersionId(id16(r.get(0)?)?),
                uuid: uuid(r.get(1)?)?,
                form: r.get(2)?,
                gzip: r.get(3)?,
                size: r.get(4)?,
                stored_at: r.get(5)?,
                hidden_at: r.get(6)?,
                key: KeyId(fixed(r.get(7)?)?),
                wrapped: r.get(8)?,
                place,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut statement = conn.prepare("SELECT uuid, purged_at FROM tombstone ORDER BY rowid")?;
    let tombstones = statement
        .query_map([], |r| Ok((uuid(r.get(0)?)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut statement = conn.prepare("SELECT tenant_key_id, wraps FROM key_use")?;
    let key_use = statement
        .query_map([], |r| Ok((KeyId(fixed(r.get(0)?)?), r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let usage = conn
        .query_row("SELECT bytes, versions, vcons FROM tenant_usage", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    let packs: i64 = conn.query_row(
        "SELECT (SELECT count(*) FROM parquet_file) + (SELECT count(*) FROM manifest) \
         + (SELECT count(*) FROM purge_pending)",
        [],
        |r| r.get(0),
    )?;
    Ok(TenantRows {
        vcons,
        versions,
        tombstones,
        key_use,
        usage,
        packs: u64::try_from(packs).unwrap_or(u64::MAX),
        log: local_log(conn)?,
    })
}

/// Writes `log` into the empty local log in `conn`, inside the caller's
/// transaction: every record in its order, numbered from 1 by the
/// catalog; the tree's start, naming the last record before the tree; the
/// signing keys and the checkpoints. A record of `log_id` whose leaf is
/// not the one its columns make is refused, and nothing is written.
///
/// # Errors
///
/// [`crate::audit::AuditError::Database`] for such a record, and the
/// database's error when a row cannot be written.
pub fn load_local_log(
    conn: &Connection,
    log: &LogRows,
    log_id: Log,
) -> Result<(), crate::audit::AuditError> {
    if log.records.iter().any(|r| !r.leaf_holds(log_id)) {
        return Err(crate::audit::AuditError::Database(
            "an audit record does not hold together".to_owned(),
        ));
    }
    let mut insert = conn.prepare(
        "INSERT INTO audit (at, actor, action, target, version, status, count, counted, n, leaf, \
         closes, purpose, signer_kid, signer_alg, signer_check, fingerprint) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
    )?;
    for r in &log.records {
        insert.execute(rusqlite::params![
            r.at,
            r.actor,
            r.action,
            r.target,
            r.version,
            r.status,
            r.count,
            r.counted,
            r.n,
            r.leaf,
            r.closes,
            r.purpose,
            r.signer_kid,
            r.signer_alg,
            r.signer_check,
            r.fingerprint,
        ])?;
    }
    if let Some((_, count)) = log.chain {
        conn.execute(
            "INSERT INTO audit_chain (one, legacy_max_seq, legacy_count) \
             SELECT 0, coalesce((SELECT max(seq) FROM audit WHERE n IS NULL), 0), ?1",
            [count],
        )?;
    }
    for key in &log.keys {
        conn.execute(
            "INSERT INTO audit_signing_key (ordinal, key_id, public, seed) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![key.ordinal, key.key_id, key.public, key.seed],
        )?;
    }
    for checkpoint in &log.checkpoints {
        conn.execute(
            "INSERT INTO audit_checkpoint (n, frontier, payload, signature, key_id, at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                i64::try_from(checkpoint.n).map_err(|_| {
                    crate::audit::AuditError::Database("a checkpoint is out of range".to_owned())
                })?,
                checkpoint.frontier.roots().concat(),
                checkpoint.payload,
                checkpoint.signature,
                checkpoint.key_id,
                checkpoint.at,
            ],
        )?;
    }
    Ok(())
}

/// Writes `rows` into the empty local tenant catalog in `conn`, inside the
/// caller's transaction, its log included. A catalog with pack files is
/// not written.
///
/// # Errors
///
/// As [`load_local_log`], and [`crate::audit::AuditError::Database`] for
/// pack files or a consent record that is not text.
pub fn load_local_tenant(
    conn: &Connection,
    rows: &TenantRows,
    log_id: Log,
) -> Result<(), crate::audit::AuditError> {
    let refused = |what: &str| crate::audit::AuditError::Database(what.to_owned());
    if rows.packs != 0 || rows.versions.iter().any(|v| v.place.is_some()) {
        return Err(refused("a catalog with pack files does not move"));
    }
    for v in &rows.vcons {
        let consent = v
            .consent
            .as_deref()
            .map(std::str::from_utf8)
            .transpose()
            .map_err(|_| refused("a consent record is not text"))?;
        conn.execute(
            "INSERT INTO vcon (uuid, current, deleted_at, hold, stored_at, consent, renewed_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                v.uuid.as_bytes(),
                v.current.map(|c| c.0),
                v.deleted_at,
                v.hold,
                v.stored_at,
                consent,
                v.renewed_at,
            ],
        )?;
    }
    for v in &rows.versions {
        conn.execute(
            "INSERT INTO version (version, uuid, form, gzip, size, stored_at, hidden_at, \
             tenant_key_id, wrapped_key) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                v.version.0,
                v.uuid.as_bytes(),
                v.form,
                v.gzip,
                v.size,
                v.stored_at,
                v.hidden_at,
                v.key.0,
                v.wrapped,
            ],
        )?;
    }
    for (uuid, purged_at) in &rows.tombstones {
        conn.execute(
            "INSERT INTO tombstone (uuid, purged_at) VALUES (?1, ?2)",
            rusqlite::params![uuid.as_bytes(), purged_at],
        )?;
    }
    for (key, wraps) in &rows.key_use {
        conn.execute(
            "INSERT INTO key_use (tenant_key_id, wraps) VALUES (?1, ?2)",
            rusqlite::params![key.0, wraps],
        )?;
    }
    if let Some((bytes, versions, vcons)) = rows.usage {
        conn.execute(
            "INSERT INTO tenant_usage (only, bytes, versions, vcons) VALUES (1, ?1, ?2, ?3)",
            rusqlite::params![bytes, versions, vcons],
        )?;
    }
    load_local_log(conn, &rows.log, log_id)
}

#[cfg(test)]
mod tests {
    use super::{LogRows, RecordRow};
    use crate::audit::chain::{self, Detail, Log, Record};
    use crate::ids::TenantId;

    /// A record of the tree at place 3 of `log`, its leaf made from its
    /// columns.
    fn record(log: Log) -> RecordRow {
        let mut row = RecordRow {
            seq: 41,
            at: "2026-12-18T09:00:00Z".to_owned(),
            actor: "key:0123456789abcdef".to_owned(),
            action: "read".to_owned(),
            target: Some("01a07da8-c2bb-83e5-b9a2-279e0d16bc41".to_owned()),
            version: None,
            status: Some(200),
            count: 1,
            counted: false,
            n: Some(3),
            leaf: None,
            closes: None,
            purpose: Some("care".to_owned()),
            signer_kid: None,
            signer_alg: None,
            signer_check: None,
            fingerprint: None,
        };
        let leaf = chain::leaf_hash(
            log,
            3,
            &Record {
                at: &row.at,
                actor: &row.actor,
                action: &row.action,
                target: row.target.as_deref(),
                version: None,
                status: row.status,
                counted: false,
                count: 1,
                closes: None,
                detail: Detail {
                    purpose: row.purpose.as_deref(),
                    signer: None,
                    fingerprint: None,
                },
            },
        );
        row.leaf = Some(leaf.to_vec());
        row
    }

    #[test]
    fn a_record_whose_columns_make_its_leaf_is_copied() {
        let log = Log::Tenant(TenantId([7; 16]));
        assert!(record(log).leaf_holds(log), "the leaf is the columns'");
    }

    #[test]
    fn a_record_changed_after_its_leaf_was_made_is_not_copied() {
        let log = Log::Tenant(TenantId([7; 16]));
        let mut changed = record(log);
        changed.target = Some("01a07da8-c2bb-83e5-b9a2-279e0d16bc42".to_owned());
        assert!(!changed.leaf_holds(log), "a changed target breaks the leaf");
        let mut moved = record(log);
        moved.n = Some(4);
        assert!(
            !moved.leaf_holds(log),
            "a record at another place breaks the leaf"
        );
        assert!(
            !record(log).leaf_holds(Log::Tenant(TenantId([8; 16]))),
            "another tenant's log breaks the leaf"
        );
    }

    #[test]
    fn a_record_with_half_a_place_or_an_unknown_check_is_not_copied() {
        let log = Log::Admin;
        let mut half = record(log);
        half.leaf = None;
        assert!(!half.leaf_holds(log), "a place with no leaf is refused");
        let mut unknown = record(log);
        unknown.signer_kid = Some("k".to_owned());
        unknown.signer_alg = Some("ES256".to_owned());
        unknown.signer_check = Some("maybe".to_owned());
        assert!(
            !unknown.leaf_holds(log),
            "a check no build writes is refused"
        );
        let mut legacy = record(log);
        legacy.n = None;
        legacy.leaf = None;
        assert!(
            legacy.leaf_holds(log),
            "a record from before the tree has neither"
        );
    }

    #[test]
    fn two_logs_differ_by_what_a_move_keeps_and_not_by_seq() {
        let log = Log::Tenant(TenantId([7; 16]));
        let ours = LogRows {
            records: vec![record(log)],
            chain: Some((0, 0)),
            ..LogRows::default()
        };
        let mut theirs = ours.clone();
        theirs.records[0].seq = 9_001;
        theirs.chain = Some((9_000, 0));
        assert_eq!(ours.differs(&theirs), None, "seq is the backend's own");
        theirs.records[0].count = 2;
        assert_eq!(
            ours.differs(&theirs),
            Some("an audit record"),
            "any other column is compared"
        );
        let mut started = ours.clone();
        started.chain = Some((0, 5));
        assert_eq!(
            ours.differs(&started),
            Some("the start of the audit log's tree"),
            "the count before the tree is compared"
        );
    }
}
