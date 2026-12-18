// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rows `vcon-server catalog move` copies, read out of the database
//! and written into it ([`crate::backend::moving`]): a tenant's catalog
//! and an audit log, a tenant's or the registry's, each sealed and keyed
//! as the catalog's own statements seal and key them.

use std::collections::HashMap;
use std::sync::Arc;

use tokio_postgres::types::Type;
use uuid::Uuid;

use super::tree::{PgTree, seed_context};
use super::{
    Begin, CatalogError, Database, Param, PgCatalog, PgTx, gzip_byte, gzip_of, id_of, size_bytes,
    size_of,
};
use crate::audit::tree::{StoredKey, TreeTx};
use crate::backend::CatalogTx;
use crate::backend::moving::{LogRows, RecordRow, TenantRows, VconRaw, VersionRaw};
use crate::envelope::{self as column, ColumnContext, Key};
use crate::ids::{FileId, KeyId, TenantId, VersionId};
use crate::store::StoreError;

fn io<E>(_: E) -> StoreError {
    StoreError::Io
}

impl PgTx<'_> {
    /// The columns of the log's records, in [`RecordRow`]'s order.
    const RECORD_COLUMNS: &'static str = "seq, at, actor, action, target_mac, target_sealed, \
         version, status, count, counted, n, leaf, closes, purpose, signer_kid, signer_alg, \
         signer_check, fingerprint, key_id";

    /// Every record of the transaction's log, its tree's start, its
    /// checkpoints and its signing keys with their seeds.
    pub(in crate::backend::postgres) fn moved_log(&self) -> Result<LogRows, StoreError> {
        let table = self.audit_table();
        let tenant = self.tenant.0.as_slice();
        let mut params: Vec<Param<'_>> = Vec::new();
        if table.by_tenant {
            params.push((&tenant, Type::BYTEA));
        }
        let rows = self.query(
            &format!(
                "SELECT {} FROM {} {} ORDER BY seq",
                Self::RECORD_COLUMNS,
                table.sql,
                self.of_tenant(1, false)
            ),
            &params,
        )?;
        let mut records = Vec::with_capacity(rows.len());
        for row in rows {
            let mac: Option<Vec<u8>> = row.try_get(4).map_err(io)?;
            let sealed: Option<Vec<u8>> = row.try_get(5).map_err(io)?;
            let target = match (mac, sealed) {
                (Some(mac), Some(sealed)) => {
                    let key_id: Option<Vec<u8>> = row.try_get(18).map_err(io)?;
                    let keys = self.audit_reader(key_id.as_deref())?;
                    let ctx = ColumnContext {
                        tenant: self.tenant,
                        table: table.sealed_as,
                        column: "target_sealed",
                        row: &mac,
                    };
                    let bytes = column::open_column(keys, &ctx, &sealed)
                        .map_err(|_| StoreError::Damaged)?;
                    Some(String::from_utf8(bytes).map_err(|_| StoreError::Damaged)?)
                }
                (None, None) => None,
                _ => return Err(StoreError::Damaged),
            };
            records.push(RecordRow {
                seq: row.try_get(0).map_err(io)?,
                at: row.try_get(1).map_err(io)?,
                actor: row.try_get(2).map_err(io)?,
                action: row.try_get(3).map_err(io)?,
                target,
                version: row.try_get(6).map_err(io)?,
                status: row.try_get(7).map_err(io)?,
                count: row.try_get(8).map_err(io)?,
                counted: row.try_get(9).map_err(io)?,
                n: row.try_get(10).map_err(io)?,
                leaf: row.try_get(11).map_err(io)?,
                closes: row.try_get(12).map_err(io)?,
                purpose: row.try_get(13).map_err(io)?,
                signer_kid: row.try_get(14).map_err(io)?,
                signer_alg: row.try_get(15).map_err(io)?,
                signer_check: row.try_get(16).map_err(io)?,
                fingerprint: row.try_get(17).map_err(io)?,
            });
        }
        let tables = self.tree_tables();
        let chain = self
            .tree_rows(
                &format!(
                    "SELECT legacy_max_seq, legacy_count FROM {} {{where}}",
                    tables.chain
                ),
                &[],
            )
            .map_err(io)?
            .first()
            .map(|row| -> Result<(i64, i64), StoreError> {
                Ok((row.try_get(0).map_err(io)?, row.try_get(1).map_err(io)?))
            })
            .transpose()?;
        let checkpoints = self.tree_checkpoints(0).map_err(io)?;
        let mut keys = Vec::new();
        let rows = self
            .tree_rows(
                &format!(
                    "SELECT ordinal, key_id, public, wrapped FROM {} {{where}} ORDER BY ordinal",
                    tables.key
                ),
                &[],
            )
            .map_err(io)?;
        for row in rows {
            let key_id: Vec<u8> = row.try_get(1).map_err(io)?;
            let wrapped: Vec<u8> = row.try_get(3).map_err(io)?;
            let seed =
                column::open_column(self.keys()?, &seed_context(self.tenant, &key_id), &wrapped)
                    .map_err(|_| StoreError::Damaged)?;
            let public: Vec<u8> = row.try_get(2).map_err(io)?;
            keys.push(StoredKey {
                ordinal: u32::try_from(row.try_get::<_, i32>(0).map_err(io)?).map_err(io)?,
                key_id: key_id.try_into().map_err(io)?,
                public: public.try_into().map_err(io)?,
                seed: seed.try_into().map_err(io)?,
            });
        }
        Ok(LogRows {
            records,
            chain,
            checkpoints,
            keys,
        })
    }

    /// Writes `log` into the transaction's log, which holds no record:
    /// every record in its order, each target sealed under the log's
    /// newest audit key, its place and leaf as they were; the tree's start
    /// after the records from before the tree, naming the last one's seq
    /// here; the signing keys and the checkpoints. A record whose leaf is
    /// not the one its columns make is refused, and nothing is written.
    pub(in crate::backend::postgres) fn load_log(&self, log: &LogRows) -> Result<(), StoreError> {
        if log.records.iter().any(|r| !r.leaf_holds(self.log())) {
            return Err(StoreError::Damaged);
        }
        let table = self.audit_table();
        let (keys, key_id) = self.audit_writer()?;
        let tenant = self.tenant.0.as_slice();
        let (column_name, value) = if table.by_tenant {
            (", tenant", ", $19")
        } else {
            ("", "")
        };
        let text = format!(
            "INSERT INTO {} (at, actor, action, target_mac, target_sealed, version, status, \
             count, counted, key_id, n, leaf, closes, purpose, signer_kid, signer_alg, \
             signer_check, fingerprint{column_name}) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, \
             $10, $11, $12, $13, $14, $15, $16, $17, $18{value})",
            table.sql
        );
        for record in &log.records {
            let (mac, sealed) = self.sealed_target(keys, record.target.as_deref())?;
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
                (&record.n, Type::INT8),
                (&record.leaf, Type::BYTEA),
                (&record.closes, Type::INT8),
                (&record.purpose, Type::TEXT),
                (&record.signer_kid, Type::TEXT),
                (&record.signer_alg, Type::TEXT),
                (&record.signer_check, Type::TEXT),
                (&record.fingerprint, Type::TEXT),
            ];
            if table.by_tenant {
                params.push((&tenant, Type::BYTEA));
            }
            if self.execute(&text, &params)? != 1 {
                return Err(StoreError::Io);
            }
        }
        if let Some((_, count)) = log.chain {
            let mut params: Vec<Param<'_>> = vec![(&count, Type::INT8)];
            if table.by_tenant {
                params.push((&tenant, Type::BYTEA));
            }
            let (chain_column, chain_value) = if table.by_tenant {
                (", tenant", ", $2")
            } else {
                ("", "")
            };
            let tables = self.tree_tables();
            let added = self.execute(
                &format!(
                    "INSERT INTO {} (legacy_max_seq, legacy_count{chain_column}) \
                     SELECT coalesce((SELECT max(seq) FROM {} WHERE n IS NULL {}), 0), \
                     $1{chain_value}",
                    tables.chain,
                    table.sql,
                    self.of_tenant(2, true)
                ),
                &params,
            )?;
            if added != 1 {
                return Err(StoreError::Io);
            }
        }
        let mut tree = PgTree(self);
        for key in &log.keys {
            tree.add_signing_key(key).map_err(io)?;
        }
        for checkpoint in &log.checkpoints {
            tree.add_checkpoint(checkpoint).map_err(io)?;
        }
        Ok(())
    }

    /// Every row of the tenant's catalog, its log included.
    fn moved_tenant(&self) -> Result<TenantRows, StoreError> {
        let tenant = self.tenant.0.as_slice();
        let of: [Param<'_>; 1] = [(&tenant, Type::BYTEA)];
        let mut uuids: HashMap<Vec<u8>, Uuid> = HashMap::new();
        let mut vcons = Vec::new();
        for row in self.query(
            "SELECT uuid_mac, uuid_sealed, current, deleted_at, hold, stored_at, consent_sealed, \
             renewed_at FROM vcon.vcon WHERE tenant = $1",
            &of,
        )? {
            let mac: Vec<u8> = row.try_get(0).map_err(io)?;
            let sealed: Vec<u8> = row.try_get(1).map_err(io)?;
            let uuid = self.uuid_of("vcon", &mac, &sealed)?;
            let consent = row
                .try_get::<_, Option<Vec<u8>>>(6)
                .map_err(io)?
                .map(|sealed| self.unseal("vcon", "consent_sealed", &mac, &sealed))
                .transpose()?;
            let current = row
                .try_get::<_, Option<Vec<u8>>>(2)
                .map_err(io)?
                .map(|id| id_of(&id).map(VersionId))
                .transpose()?;
            vcons.push(VconRaw {
                uuid,
                current,
                deleted_at: row.try_get(3).map_err(io)?,
                hold: row.try_get(4).map_err(io)?,
                stored_at: row.try_get(5).map_err(io)?,
                consent,
                renewed_at: row.try_get(7).map_err(io)?,
            });
            uuids.insert(mac, uuid);
        }
        let mut tombstones = Vec::new();
        for row in self.query(
            "SELECT uuid_mac, uuid_sealed, purged_at FROM vcon.tombstone WHERE tenant = $1",
            &of,
        )? {
            let mac: Vec<u8> = row.try_get(0).map_err(io)?;
            let sealed: Vec<u8> = row.try_get(1).map_err(io)?;
            let uuid = self.uuid_of("tombstone", &mac, &sealed)?;
            tombstones.push((uuid, row.try_get(2).map_err(io)?));
            uuids.insert(mac, uuid);
        }
        let mut versions = Vec::new();
        for row in self.query(
            "SELECT version, uuid_mac, form_sealed, gzip_sealed, size_sealed, stored_at, \
             hidden_at, tenant_key_id, wrapped_key, place_file, place_group, place_row \
             FROM vcon.version WHERE tenant = $1 ORDER BY seq",
            &of,
        )? {
            let version = VersionId(id_of(&row.try_get::<_, Vec<u8>>(0).map_err(io)?)?);
            let mac: Vec<u8> = row.try_get(1).map_err(io)?;
            let uuid = *uuids.get(&mac).ok_or(StoreError::Damaged)?;
            let opened = |at: usize, column: &str| -> Result<Vec<u8>, StoreError> {
                let sealed: Vec<u8> = row.try_get(at).map_err(io)?;
                self.unseal("version", column, &version.0, &sealed)
            };
            let form = String::from_utf8(opened(2, "form_sealed")?).map_err(io)?;
            let gzip = gzip_of(&opened(3, "gzip_sealed")?)?;
            let size = size_of(&opened(4, "size_sealed")?)?;
            let file: Option<Vec<u8>> = row.try_get(9).map_err(io)?;
            let place = match (
                file,
                row.try_get::<_, Option<i64>>(10).map_err(io)?,
                row.try_get::<_, Option<i64>>(11).map_err(io)?,
            ) {
                (Some(file), Some(group), Some(at)) => Some((FileId(id_of(&file)?), group, at)),
                _ => None,
            };
            versions.push(VersionRaw {
                version,
                uuid,
                form,
                gzip,
                size,
                stored_at: row.try_get(5).map_err(io)?,
                hidden_at: row.try_get(6).map_err(io)?,
                key: KeyId(
                    row.try_get::<_, Vec<u8>>(7)
                        .map_err(io)?
                        .try_into()
                        .map_err(io)?,
                ),
                wrapped: row.try_get(8).map_err(io)?,
                place,
            });
        }
        let mut key_use = Vec::new();
        for row in self.query(
            "SELECT tenant_key_id, wraps FROM vcon.key_use WHERE tenant = $1",
            &of,
        )? {
            let key = KeyId(
                row.try_get::<_, Vec<u8>>(0)
                    .map_err(io)?
                    .try_into()
                    .map_err(io)?,
            );
            key_use.push((key, row.try_get(1).map_err(io)?));
        }
        let usage = self
            .query(
                "SELECT bytes, versions, vcons FROM vcon.tenant_usage WHERE tenant = $1",
                &of,
            )?
            .first()
            .map(|row| -> Result<(i64, i64, i64), StoreError> {
                Ok((
                    row.try_get(0).map_err(io)?,
                    row.try_get(1).map_err(io)?,
                    row.try_get(2).map_err(io)?,
                ))
            })
            .transpose()?;
        let packs = self.count_of(
            "SELECT (SELECT count(*) FROM vcon.parquet_file WHERE tenant = $1) \
             + (SELECT count(*) FROM vcon.manifest WHERE tenant = $1) \
             + (SELECT count(*) FROM vcon.purge_pending WHERE tenant = $1)",
            &of,
        )?;
        Ok(TenantRows {
            vcons,
            versions,
            tombstones,
            key_use,
            usage,
            packs,
            log: self.moved_log()?,
        })
    }

    /// Writes `rows` into the tenant's catalog, which holds none: the
    /// vCons, the versions in their order, the purged uuids, the counts
    /// of wraps, the storage counter and the log. A catalog with pack
    /// files is not written.
    fn load_tenant(&self, rows: &TenantRows) -> Result<(), StoreError> {
        if rows.packs != 0 || rows.versions.iter().any(|v| v.place.is_some()) {
            return Err(StoreError::Io);
        }
        let tenant = self.tenant.0.as_slice();
        for vcon in &rows.vcons {
            let mac = self.uuid_mac(vcon.uuid)?;
            let sealed = self.seal("vcon", "uuid_sealed", &mac, vcon.uuid.as_bytes())?;
            let consent = vcon
                .consent
                .as_deref()
                .map(|json| self.seal("vcon", "consent_sealed", &mac, json))
                .transpose()?;
            let current = vcon.current.map(|v| v.0.to_vec());
            self.execute(
                "INSERT INTO vcon.vcon (tenant, uuid_mac, uuid_sealed, current, deleted_at, \
                 hold, stored_at, consent_sealed, renewed_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
                &[
                    (&tenant, Type::BYTEA),
                    (&mac.as_slice(), Type::BYTEA),
                    (&sealed, Type::BYTEA),
                    (&current, Type::BYTEA),
                    (&vcon.deleted_at, Type::INT8),
                    (&vcon.hold, Type::INT8),
                    (&vcon.stored_at, Type::INT8),
                    (&consent, Type::BYTEA),
                    (&vcon.renewed_at, Type::INT8),
                ],
            )?;
        }
        for version in &rows.versions {
            let mac = self.uuid_mac(version.uuid)?;
            let id = version.version.0;
            let form = self.seal("version", "form_sealed", &id, version.form.as_bytes())?;
            let gzip = self.seal("version", "gzip_sealed", &id, &gzip_byte(version.gzip))?;
            let size = self.seal("version", "size_sealed", &id, &size_bytes(version.size))?;
            self.execute(
                "INSERT INTO vcon.version (tenant, version, uuid_mac, form_sealed, gzip_sealed, \
                 size_sealed, stored_at, hidden_at, tenant_key_id, wrapped_key) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
                &[
                    (&tenant, Type::BYTEA),
                    (&id.as_slice(), Type::BYTEA),
                    (&mac.as_slice(), Type::BYTEA),
                    (&form, Type::BYTEA),
                    (&gzip, Type::BYTEA),
                    (&size, Type::BYTEA),
                    (&version.stored_at, Type::INT8),
                    (&version.hidden_at, Type::INT8),
                    (&version.key.0.as_slice(), Type::BYTEA),
                    (&version.wrapped, Type::BYTEA),
                ],
            )?;
        }
        for (uuid, purged_at) in &rows.tombstones {
            let mac = self.uuid_mac(*uuid)?;
            let sealed = self.seal("tombstone", "uuid_sealed", &mac, uuid.as_bytes())?;
            self.execute(
                "INSERT INTO vcon.tombstone (tenant, uuid_mac, uuid_sealed, purged_at) \
                 VALUES ($1, $2, $3, $4)",
                &[
                    (&tenant, Type::BYTEA),
                    (&mac.as_slice(), Type::BYTEA),
                    (&sealed, Type::BYTEA),
                    (purged_at, Type::INT8),
                ],
            )?;
        }
        for (key, wraps) in &rows.key_use {
            self.execute(
                "INSERT INTO vcon.key_use (tenant, tenant_key_id, wraps) VALUES ($1, $2, $3)",
                &[
                    (&tenant, Type::BYTEA),
                    (&key.0.as_slice(), Type::BYTEA),
                    (wraps, Type::INT8),
                ],
            )?;
        }
        if let Some((bytes, versions, vcons)) = &rows.usage {
            self.execute(
                "INSERT INTO vcon.tenant_usage (tenant, bytes, versions, vcons) \
                 VALUES ($1, $2, $3, $4)",
                &[
                    (&tenant, Type::BYTEA),
                    (bytes, Type::INT8),
                    (versions, Type::INT8),
                    (vcons, Type::INT8),
                ],
            )?;
        }
        self.load_log(&rows.log)
    }
}

impl PgCatalog {
    /// Every row of the tenant's catalog, read in one snapshot.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`] when the database cannot be read, and
    /// [`StoreError::Damaged`] when a sealed value does not open.
    pub(crate) fn moved_rows(&self) -> Result<TenantRows, StoreError> {
        self.begin(Begin::Read)?.moved_tenant()
    }

    /// Makes the catalog of `tenant`, sealed under `catalog_key`, and
    /// writes `rows` into it, in a transaction of its own after the one
    /// that makes it.
    ///
    /// # Errors
    ///
    /// [`CatalogError::Exists`] when the database has a catalog for the
    /// tenant, and [`CatalogError::Io`] when a row cannot be written or a
    /// record of the log does not hold together.
    pub(crate) fn load_moved(
        database: Arc<Database>,
        tenant: TenantId,
        catalog_key: &Key,
        rows: &TenantRows,
    ) -> Result<(), CatalogError> {
        drop(PgCatalog::create(database.clone(), tenant, catalog_key)?);
        let catalog = PgCatalog::open(database, tenant, catalog_key)?;
        let tx = catalog.begin(Begin::Write).map_err(|_| CatalogError::Io)?;
        tx.load_tenant(rows).map_err(|_| CatalogError::Io)?;
        Box::new(tx).commit().map_err(|_| CatalogError::Io)
    }
}
