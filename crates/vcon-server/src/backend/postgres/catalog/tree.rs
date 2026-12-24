// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The statements of a PostgreSQL log's checkpoint
//! ([`audit::tree::TreeTx`] on a transaction of a tenant or of the
//! registry), the reads of its checkpoints and keys, and the registry's
//! server checkpoints and installation id (schema version 18). The rule
//! is `audit::tree`'s, run as the local catalog runs it
//! (`audit::local_tree`); only the statements differ. A signing key's
//! seed is kept sealed under the transaction's column keys, the tenant's
//! (the registry's for the admin log), as the audit keys are, and a
//! reseal or a rotation seals it again ([`reseal_signing_keys`]).

use time::OffsetDateTime;
use tokio_postgres::Row;
use tokio_postgres::types::Type;

use super::{Param, PgTx, audit_failed, io};
use crate::audit::chain::{self, Frontier, Hash};
use crate::audit::checkpoint::{SignatureScheme, Signer};
use crate::audit::lines::{self, Line};
use crate::audit::server::{StoredServer, covered_bytes, covered_from};
use crate::audit::tree::{self, Job, Open, Outcome, PublicKey, Stored, StoredKey, TreeTx};
use crate::audit::{self, AuditError};
use crate::envelope::{self as column, ColumnContext, ColumnKeys, REGISTRY};
use crate::store::StoreError;

/// The checkpoint tables of a transaction's log.
pub(super) struct Tables {
    pub(super) checkpoint: &'static str,
    /// The table of signing keys, with its schema.
    pub(super) key: &'static str,
    pub(super) chain: &'static str,
}

const SERVER_COLUMNS: &str = "n, payload, signature, key_id, at, covered";
const CHECKPOINT_COLUMNS: &str = "n, frontier, payload, signature, key_id, at";

fn wrong(what: &str) -> AuditError {
    AuditError::Database(format!("the audit log holds {what} that is out of range"))
}

fn signed(n: u64) -> Result<i64, AuditError> {
    i64::try_from(n).map_err(|_| wrong("a place"))
}

fn unsigned(n: i64) -> Result<u64, AuditError> {
    u64::try_from(n).map_err(|_| wrong("a place"))
}

fn fixed<const N: usize>(bytes: Vec<u8>) -> Result<[u8; N], AuditError> {
    bytes.try_into().map_err(|_| wrong("a hash or key"))
}

fn get<'r, T: tokio_postgres::types::FromSql<'r>>(row: &'r Row, i: usize) -> Result<T, AuditError> {
    row.try_get(i).map_err(|e| audit_failed(&e))
}

/// A stored checkpoint from its row ([`CHECKPOINT_COLUMNS`]).
fn stored(row: &Row) -> Result<Stored, AuditError> {
    let n = unsigned(get(row, 0)?)?;
    let frontier: Vec<u8> = get(row, 1)?;
    let (roots, rest) = frontier.as_chunks::<32>();
    if !rest.is_empty() {
        return Err(wrong("a frontier"));
    }
    Ok(Stored {
        n,
        frontier: Frontier::from_parts(n, roots.to_vec()).map_err(|_| wrong("a frontier"))?,
        payload: get(row, 2)?,
        signature: get(row, 3)?,
        key_id: fixed(get(row, 4)?)?,
        at: get(row, 5)?,
    })
}

/// A server checkpoint from its row ([`SERVER_COLUMNS`]).
fn server(row: &Row) -> Result<StoredServer, AuditError> {
    let covered: Vec<u8> = get(row, 5)?;
    Ok(StoredServer {
        n: unsigned(get(row, 0)?)?,
        payload: get(row, 1)?,
        signature: get(row, 2)?,
        key_id: fixed(get(row, 3)?)?,
        at: get(row, 4)?,
        covered: covered_from(&covered).ok_or_else(|| wrong("a server checkpoint"))?,
    })
}

/// Where the seed of the key `key_id` of `tenant`'s log, or of the
/// registry's, is sealed.
pub(super) fn seed_context<'c>(
    tenant: crate::ids::TenantId,
    key_id: &'c [u8],
) -> ColumnContext<'c> {
    ColumnContext {
        tenant,
        table: if tenant == REGISTRY {
            "admin_audit_signing_key"
        } else {
            "audit_signing_key"
        },
        column: "wrapped",
        row: key_id,
    }
}

impl PgTx<'_> {
    pub(super) fn tree_tables(&self) -> Tables {
        if self.tenant == REGISTRY {
            Tables {
                checkpoint: "vcon.admin_audit_checkpoint",
                key: "vcon.admin_audit_signing_key",
                chain: "vcon.admin_audit_chain",
            }
        } else {
            Tables {
                checkpoint: "vcon.audit_checkpoint",
                key: "vcon.audit_signing_key",
                chain: "vcon.audit_chain",
            }
        }
    }

    /// The rows of `sql`, whose tenant filter (`{tenant}`, made by
    /// [`PgTx::of_tenant`]) takes the parameter after `params`.
    pub(super) fn tree_rows(
        &self,
        sql: &str,
        params: &[Param<'_>],
    ) -> Result<Vec<Row>, AuditError> {
        let tenant = self.tenant.0.as_slice();
        let mut all: Vec<Param<'_>> = params.to_vec();
        let first = sql.contains("{where}") || sql.contains("{and}");
        let number = all.len() + 1;
        if first && self.audit_table().by_tenant {
            all.push((&tenant, Type::BYTEA));
        }
        let text = sql
            .replace("{where}", &self.of_tenant(number, false))
            .replace("{and}", &self.of_tenant(number, true));
        self.query_checked(&text, &all)
            .map_err(|e| audit_failed(&e))
    }

    /// A write of `sql` with the tenant, for a tenant's table, as the
    /// parameter after `params` and the column `tenant` (`{column}`,
    /// `{value}`).
    fn tree_insert(&self, sql: &str, params: &[Param<'_>]) -> Result<u64, AuditError> {
        let tenant = self.tenant.0.as_slice();
        let mut all: Vec<Param<'_>> = params.to_vec();
        let (column, value) = if self.audit_table().by_tenant {
            all.push((&tenant, Type::BYTEA));
            (", tenant".to_owned(), format!(", ${}", all.len()))
        } else {
            (String::new(), String::new())
        };
        let text = sql.replace("{column}", &column).replace("{value}", &value);
        self.execute_checked(&text, &all)
            .map_err(|e| audit_failed(&e))
    }

    /// A checkpoint of the transaction's log at `now`, with a new key's
    /// seed from the system's random source.
    pub(in crate::backend::postgres) fn tree_checkpoint(
        &self,
        job: &Job,
        now: OffsetDateTime,
    ) -> Result<Outcome, AuditError> {
        tree::checkpoint(
            &mut PgTree(self),
            &job.plan(self.log(), now),
            &mut tree::random_seed,
        )
    }

    /// The checkpoints that cover more than `after` records, by n.
    pub(in crate::backend::postgres) fn tree_checkpoints(
        &self,
        after: u64,
    ) -> Result<Vec<Stored>, AuditError> {
        let after = signed(after)?;
        self.tree_rows(
            &format!(
                "SELECT {CHECKPOINT_COLUMNS} FROM {} WHERE n > $1 {{and}} ORDER BY n",
                self.tree_tables().checkpoint
            ),
            &[(&after, Type::INT8)],
        )?
        .iter()
        .map(stored)
        .collect()
    }

    /// The log's signing keys, by ordinal, without their seeds.
    pub(in crate::backend::postgres) fn tree_keys(&self) -> Result<Vec<PublicKey>, AuditError> {
        self.tree_rows(
            &format!(
                "SELECT ordinal, key_id, public FROM {} {{where}} ORDER BY ordinal",
                self.tree_tables().key
            ),
            &[],
        )?
        .iter()
        .map(|row| {
            Ok(PublicKey {
                ordinal: u32::try_from(get::<i32>(row, 0)?).map_err(|_| wrong("an ordinal"))?,
                key_id: fixed(get(row, 1)?)?,
                public: get(row, 2)?,
            })
        })
        .collect()
    }

    /// The newest checkpoint: the records it covers and the SHA-256 of
    /// its payload.
    pub(in crate::backend::postgres) fn tree_newest(
        &self,
    ) -> Result<Option<(u64, Hash)>, AuditError> {
        let rows = self.tree_rows(
            &format!(
                "SELECT n, payload FROM {} {{where}} ORDER BY n DESC LIMIT 1",
                self.tree_tables().checkpoint
            ),
            &[],
        )?;
        rows.first()
            .map(|row| {
                let payload: Vec<u8> = get(row, 1)?;
                Ok((unsigned(get(row, 0)?)?, chain::sha256(&payload)))
            })
            .transpose()
    }

    /// The SHA-256 of the payload of the checkpoint at `n`, if there is
    /// one.
    pub(in crate::backend::postgres) fn tree_hash_at(
        &self,
        n: u64,
    ) -> Result<Option<Hash>, AuditError> {
        let n = signed(n)?;
        let rows = self.tree_rows(
            &format!(
                "SELECT payload FROM {} WHERE n = $1 {{and}}",
                self.tree_tables().checkpoint
            ),
            &[(&n, Type::INT8)],
        )?;
        rows.first()
            .map(|row| Ok(chain::sha256(&get::<Vec<u8>>(row, 0)?)))
            .transpose()
    }

    /// The registry's signer: the admin log's newest key, or a new one
    /// stored with its `checkpoint_key` record at `now`, of `scheme`.
    pub(in crate::backend::postgres) fn tree_signer(
        &self,
        scheme: SignatureScheme,
        now: OffsetDateTime,
    ) -> Result<Signer, AuditError> {
        let key = tree::key_or_new(
            &mut PgTree(self),
            scheme,
            &audit::rfc3339(now),
            &mut tree::random_seed,
        )?;
        Ok(Signer::from_seed(scheme, &key.seed))
    }

    /// The installation's id, if it has one yet (the registry's).
    pub(in crate::backend::postgres) fn deployment(&self) -> Result<Option<[u8; 16]>, AuditError> {
        let rows = self.tree_rows("SELECT id FROM vcon.audit_deployment", &[])?;
        rows.first().map(|row| fixed(get(row, 0)?)).transpose()
    }

    /// Stores `id` as the installation's id unless it has one; answers
    /// the id it has after.
    pub(in crate::backend::postgres) fn make_deployment(
        &self,
        id: [u8; 16],
    ) -> Result<[u8; 16], AuditError> {
        let bytes = id.as_slice();
        self.execute_checked(
            "INSERT INTO vcon.audit_deployment (one, id) VALUES (true, $1) \
             ON CONFLICT (one) DO NOTHING",
            &[(&bytes, Type::BYTEA)],
        )
        .map_err(|e| audit_failed(&e))?;
        self.deployment()?
            .ok_or_else(|| wrong("no installation id"))
    }

    /// The newest server checkpoint, or with `at` the one numbered `at`.
    fn server_where(&self, at: Option<u64>) -> Result<Option<StoredServer>, AuditError> {
        let rows = match at {
            None => self.tree_rows(
                &format!(
                    "SELECT {SERVER_COLUMNS} FROM vcon.server_checkpoint ORDER BY n DESC LIMIT 1"
                ),
                &[],
            )?,
            Some(n) => {
                let Ok(n) = i64::try_from(n) else {
                    return Ok(None);
                };
                self.tree_rows(
                    &format!("SELECT {SERVER_COLUMNS} FROM vcon.server_checkpoint WHERE n = $1"),
                    &[(&n, Type::INT8)],
                )?
            }
        };
        rows.first().map(server).transpose()
    }

    /// The newest server checkpoint.
    pub(in crate::backend::postgres) fn newest_server(
        &self,
    ) -> Result<Option<StoredServer>, AuditError> {
        self.server_where(None)
    }

    /// The server checkpoint numbered `n`, if there is one.
    pub(in crate::backend::postgres) fn server_at(
        &self,
        n: u64,
    ) -> Result<Option<StoredServer>, AuditError> {
        self.server_where(Some(n))
    }

    /// Every server checkpoint, by n.
    pub(in crate::backend::postgres) fn server_checkpoints(
        &self,
    ) -> Result<Vec<StoredServer>, AuditError> {
        self.tree_rows(
            &format!("SELECT {SERVER_COLUMNS} FROM vcon.server_checkpoint ORDER BY n"),
            &[],
        )?
        .iter()
        .map(server)
        .collect()
    }

    /// Stores a server checkpoint.
    pub(in crate::backend::postgres) fn add_server(
        &self,
        stored: &StoredServer,
    ) -> Result<(), AuditError> {
        let n = signed(stored.n)?;
        let key_id = stored.key_id.as_slice();
        let covered = covered_bytes(&stored.covered);
        self.execute_checked(
            &format!("INSERT INTO vcon.server_checkpoint ({SERVER_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6)"),
            &[
                (&n, Type::INT8),
                (&stored.payload, Type::BYTEA),
                (&stored.signature, Type::BYTEA),
                (&key_id, Type::BYTEA),
                (&stored.at, Type::TEXT),
                (&covered, Type::BYTEA),
            ],
        )
        .map_err(|e| audit_failed(&e))?;
        Ok(())
    }
}

/// Seals the seed of each signing key of the log of the transaction's
/// tenant, or of the registry, again with the keys `to`, as
/// `reseal_audit_keys` seals its audit keys: one UPDATE of `wrapped` for
/// each. A seed that does not open is not moved, and the reseal stops:
/// the log could not sign again.
pub(in crate::backend::postgres) fn reseal_signing_keys(
    tx: &PgTx<'_>,
    to: &ColumnKeys,
) -> Result<(), StoreError> {
    let tables = tx.tree_tables();
    let rows = tx
        .tree_rows(
            &format!("SELECT key_id, wrapped FROM {} {{where}}", tables.key),
            &[],
        )
        .map_err(io)?;
    for row in rows {
        let key_id: Vec<u8> = row.try_get(0).map_err(io)?;
        let wrapped: Vec<u8> = row.try_get(1).map_err(io)?;
        let ctx = seed_context(tx.tenant, &key_id);
        let seed =
            column::open_column(tx.keys()?, &ctx, &wrapped).map_err(|_| StoreError::Damaged)?;
        let again = column::seal_column(to, &ctx, &seed).map_err(io)?;
        let changed = tx
            .tree_rows(
                &format!(
                    "UPDATE {} SET wrapped = $2 WHERE key_id = $1 {{and}} RETURNING 1",
                    tables.key
                ),
                &[(&key_id, Type::BYTEA), (&again, Type::BYTEA)],
            )
            .map_err(io)?;
        super::all_changed(u64::try_from(changed.len()).map_err(io)?, 1)?;
    }
    Ok(())
}

/// A log's transaction, as a checkpoint runs it.
pub(super) struct PgTree<'t, 'a>(pub(super) &'t PgTx<'a>);

impl TreeTx for PgTree<'_, '_> {
    fn is_empty(&mut self) -> Result<bool, AuditError> {
        let rows = self.0.tree_rows(
            &format!(
                "SELECT NOT EXISTS (SELECT 1 FROM {} {{where}})",
                self.0.audit_table().sql
            ),
            &[],
        )?;
        rows.first()
            .map(|row| get(row, 0))
            .ok_or_else(|| wrong("no answer"))?
    }

    fn chain_start(&mut self) -> Result<Option<(u64, u64)>, AuditError> {
        let rows = self.0.tree_rows(
            &format!(
                "SELECT legacy_max_seq, legacy_count FROM {} {{where}}",
                self.0.tree_tables().chain
            ),
            &[],
        )?;
        rows.first()
            .map(|row| Ok((unsigned(get(row, 0)?)?, unsigned(get(row, 1)?)?)))
            .transpose()
    }

    fn legacy(&mut self, max_seq: u64) -> Result<Vec<Line>, AuditError> {
        let max_seq = signed(max_seq)?;
        let mut out = Vec::new();
        self.0.lines_where(
            "seq <= $1 AND n IS NULL",
            "",
            vec![(&max_seq, Type::INT8)],
            &mut out,
        )?;
        let text = String::from_utf8(out).map_err(|_| wrong("a record"))?;
        lines::parse(&text).map_err(|_| wrong("a record"))
    }

    fn newest_checkpoint(&mut self) -> Result<Option<Stored>, AuditError> {
        let rows = self.0.tree_rows(
            &format!(
                "SELECT {CHECKPOINT_COLUMNS} FROM {} {{where}} ORDER BY n DESC LIMIT 1",
                self.0.tree_tables().checkpoint
            ),
            &[],
        )?;
        rows.first().map(stored).transpose()
    }

    fn end(&mut self) -> Result<u64, AuditError> {
        let rows = self.0.tree_rows(
            &format!(
                "SELECT coalesce(max(n) + 1, 0) FROM {} WHERE n IS NOT NULL {{and}}",
                self.0.audit_table().sql
            ),
            &[],
        )?;
        unsigned(get(rows.first().ok_or_else(|| wrong("no answer"))?, 0)?)
    }

    fn leaves(&mut self, from: u64) -> Result<Vec<Hash>, AuditError> {
        let from = signed(from)?;
        self.0
            .tree_rows(
                &format!(
                    "SELECT leaf FROM {} WHERE n >= $1 {{and}} ORDER BY n",
                    self.0.audit_table().sql
                ),
                &[(&from, Type::INT8)],
            )?
            .iter()
            .map(|row| fixed(get(row, 0)?))
            .collect()
    }

    fn open_counts(&mut self, from: u64, until: &str, limit: u32) -> Result<Vec<Open>, AuditError> {
        let table = self.0.audit_table();
        let same_tenant = if table.by_tenant {
            "AND c.tenant = a.tenant"
        } else {
            ""
        };
        let limit = i64::from(limit);
        self.0
            .tree_rows(
                &format!(
                    "SELECT a.n, a.at, a.count FROM {t} a \
                     WHERE a.counted AND a.n >= $3 AND a.at <= $1 {{and}} \
                     AND NOT EXISTS (SELECT 1 FROM {t} c WHERE c.closes = a.n {same_tenant}) \
                     ORDER BY a.n LIMIT $2",
                    t = table.sql
                ),
                &[
                    (&until, Type::TEXT),
                    (&limit, Type::INT8),
                    (&signed(from)?, Type::INT8),
                ],
            )?
            .iter()
            .map(|row| {
                Ok(Open {
                    n: unsigned(get(row, 0)?)?,
                    at: get(row, 1)?,
                    count: get(row, 2)?,
                })
            })
            .collect()
    }

    fn append(&mut self, record: &chain::Record<'_>) -> Result<(), AuditError> {
        self.0.append(record)
    }

    fn signing_key(&mut self) -> Result<Option<StoredKey>, AuditError> {
        let rows = self.0.tree_rows(
            &format!(
                "SELECT ordinal, key_id, public, wrapped FROM {} {{where}} \
                 ORDER BY ordinal DESC LIMIT 1",
                self.0.tree_tables().key
            ),
            &[],
        )?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let key_id: Vec<u8> = get(row, 1)?;
        let wrapped: Vec<u8> = get(row, 3)?;
        let keys = self.0.keys().map_err(|_| wrong("a seed"))?;
        let seed = column::open_column(keys, &seed_context(self.0.tenant, &key_id), &wrapped)
            .map_err(|_| AuditError::Database("a signing key's seed does not open".to_owned()))?;
        Ok(Some(StoredKey {
            ordinal: u32::try_from(get::<i32>(row, 0)?).map_err(|_| wrong("an ordinal"))?,
            key_id: fixed(key_id)?,
            public: get(row, 2)?,
            seed: fixed(seed)?,
        }))
    }

    fn add_signing_key(&mut self, key: &StoredKey) -> Result<(), AuditError> {
        let tables = self.0.tree_tables();
        let keys = self.0.keys().map_err(|_| wrong("a seed"))?;
        let wrapped =
            column::seal_column(keys, &seed_context(self.0.tenant, &key.key_id), &key.seed)
                .map_err(|_| {
                    AuditError::Database("a signing key's seed cannot be sealed".to_owned())
                })?;
        let ordinal = i32::try_from(key.ordinal).map_err(|_| wrong("an ordinal"))?;
        let key_id = key.key_id.as_slice();
        let public = key.public.as_slice();
        self.0.tree_insert(
            &format!(
                "INSERT INTO {} (ordinal, key_id, public, wrapped{{column}}) \
                 VALUES ($1, $2, $3, $4{{value}})",
                tables.key
            ),
            &[
                (&ordinal, Type::INT4),
                (&key_id, Type::BYTEA),
                (&public, Type::BYTEA),
                (&wrapped, Type::BYTEA),
            ],
        )?;
        Ok(())
    }

    fn add_checkpoint(&mut self, checkpoint: &Stored) -> Result<(), AuditError> {
        let n = signed(checkpoint.n)?;
        let frontier: Vec<u8> = checkpoint.frontier.roots().concat();
        let key_id = checkpoint.key_id.as_slice();
        self.0.tree_insert(
            &format!(
                "INSERT INTO {} ({CHECKPOINT_COLUMNS}{{column}}) \
                 VALUES ($1, $2, $3, $4, $5, $6{{value}})",
                self.0.tree_tables().checkpoint
            ),
            &[
                (&n, Type::INT8),
                (&frontier, Type::BYTEA),
                (&checkpoint.payload, Type::BYTEA),
                (&checkpoint.signature, Type::BYTEA),
                (&key_id, Type::BYTEA),
                (&checkpoint.at, Type::TEXT),
            ],
        )?;
        Ok(())
    }
}
