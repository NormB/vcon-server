// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The statements of a local log's checkpoint ([`super::tree::TreeTx`] on
//! SQLite), and the reads of its checkpoints and keys. The tables are
//! part of the log's schema (`super::SCHEMA`, `super::TREE_COLUMNS`).

use rusqlite::{Connection, OptionalExtension, params};
use time::OffsetDateTime;

use super::AuditError;
use super::chain::{self, Frontier, Hash, Log};
use super::checkpoint::{SignatureScheme, Signer};
use super::lines::Line;
use super::server::{StoredServer, covered_bytes, covered_from};
use super::tree::{Job, Open, Outcome, Plan, PublicKey, Stored, StoredKey, TreeTx};
use crate::backend::Looked;
use crate::catalog::Cached;

/// The checkpoint of `log`, the log `tx` holds, at `now`, with a new key's
/// seed from the system's random source.
pub fn checkpoint(
    tx: &Connection,
    log: Log,
    job: &Job,
    now: OffsetDateTime,
) -> Result<Outcome, AuditError> {
    checkpoint_with(tx, &job.plan(log, now), &mut super::tree::random_seed)
}

/// [`checkpoint`] with the plan and the seed given.
pub fn checkpoint_with(
    tx: &Connection,
    plan: &Plan,
    seed: &mut dyn FnMut() -> [u8; 32],
) -> Result<Outcome, AuditError> {
    super::tree::checkpoint(
        &mut Local {
            conn: tx,
            log: plan.log,
        },
        plan,
        seed,
    )
}

/// Looks through the `rows` records from place `from` for a counted one
/// that no close names.
pub(crate) fn look_for_open_count(
    log: &Connection,
    from: u64,
    rows: i64,
) -> Result<Looked, AuditError> {
    let mut found = log.prepare_cached(
        "SELECT n, counted = 1 AND NOT EXISTS (SELECT 1 FROM audit c WHERE c.closes = audit.n)
         FROM audit WHERE n >= ?1 ORDER BY n LIMIT ?2",
    )?;
    let mut found = found.query([signed(from)?, rows])?;
    let (mut next, mut read) = (from, 0);
    while let Some(row) = found.next()? {
        let n = unsigned(row.get(0)?)?;
        if row.get(1)? {
            return Ok(Looked::Open(n));
        }
        next = n + 1;
        read += 1;
    }
    Ok(if read == rows {
        Looked::More(next)
    } else {
        Looked::End(next)
    })
}

/// The checkpoints that cover more than `after` records, by n.
pub fn checkpoints(log: &Connection, after: u64) -> Result<Vec<Stored>, AuditError> {
    let mut rows = log.prepare_cached(
        "SELECT n, frontier, payload, signature, key_id, at FROM audit_checkpoint
         WHERE n > ?1 ORDER BY n",
    )?;
    let mut rows = rows.query([signed(after)?])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(stored(row)?);
    }
    Ok(out)
}

/// The log's signing keys, by ordinal, without their seeds.
pub fn keys(log: &Connection) -> Result<Vec<PublicKey>, AuditError> {
    let mut rows = log
        .prepare_cached("SELECT ordinal, key_id, public FROM audit_signing_key ORDER BY ordinal")?;
    let mut rows = rows.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(PublicKey {
            ordinal: row.get(0)?,
            key_id: fixed(row.get(1)?)?,
            public: row.get(2)?,
        });
    }
    Ok(out)
}

/// The log's newest checkpoint: the records it covers and the SHA-256 of
/// its payload.
pub fn newest(log: &Connection) -> Result<Option<(u64, Hash)>, AuditError> {
    let row = log
        .cached_row(
            "SELECT n, payload FROM audit_checkpoint ORDER BY n DESC LIMIT 1",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)),
        )
        .optional()?;
    row.map(|(n, payload)| Ok((unsigned(n)?, chain::sha256(&payload))))
        .transpose()
}

/// The SHA-256 of the payload of the log's checkpoint at `n`, if it has
/// one.
pub fn hash_at(log: &Connection, n: u64) -> Result<Option<Hash>, AuditError> {
    let payload = log
        .cached_row(
            "SELECT payload FROM audit_checkpoint WHERE n = ?1",
            [signed(n)?],
            |r| r.get::<_, Vec<u8>>(0),
        )
        .optional()?;
    Ok(payload.map(|payload| chain::sha256(&payload)))
}

/// The signer of `log`, the log `tx` holds: its newest key, or a new one
/// stored with its `checkpoint_key` record at `now`, of `scheme`.
pub fn signer(
    tx: &Connection,
    log: Log,
    scheme: SignatureScheme,
    now: OffsetDateTime,
) -> Result<Signer, AuditError> {
    let key = super::tree::key_or_new(
        &mut Local { conn: tx, log },
        scheme,
        &super::rfc3339(now),
        &mut super::tree::random_seed,
    )?;
    Ok(Signer::from_seed(scheme, &key.seed))
}

/// The installation's id, if it has one yet (server.sqlite).
pub fn deployment(registry: &Connection) -> Result<Option<[u8; 16]>, AuditError> {
    let id = registry
        .cached_row("SELECT id FROM audit_deployment", [], |r| {
            r.get::<_, Vec<u8>>(0)
        })
        .optional()?;
    id.map(fixed).transpose()
}

/// Stores `id` as the installation's id unless it has one; answers the id
/// it has after.
pub fn make_deployment(registry: &Connection, id: [u8; 16]) -> Result<[u8; 16], AuditError> {
    registry.cached_run(
        "INSERT INTO audit_deployment (one, id) VALUES (0, ?1) ON CONFLICT (one) DO NOTHING",
        [id.as_slice()],
    )?;
    deployment(registry)?.ok_or_else(|| wrong("no installation id"))
}

/// The newest server checkpoint (server.sqlite).
pub fn newest_server(registry: &Connection) -> Result<Option<StoredServer>, AuditError> {
    let row = registry
        .cached_row(
            "SELECT n, payload, signature, key_id, at, covered FROM server_checkpoint
             ORDER BY n DESC LIMIT 1",
            [],
            server_row,
        )
        .optional()?;
    row.map(server_from).transpose()
}

/// The server checkpoint numbered `n` (server.sqlite), if there is one.
pub fn server_at(registry: &Connection, n: u64) -> Result<Option<StoredServer>, AuditError> {
    let Ok(n) = i64::try_from(n) else {
        return Ok(None);
    };
    let row = registry
        .cached_row(
            "SELECT n, payload, signature, key_id, at, covered FROM server_checkpoint WHERE n = ?1",
            [n],
            server_row,
        )
        .optional()?;
    row.map(server_from).transpose()
}

/// Every server checkpoint, by n.
pub fn server_checkpoints(registry: &Connection) -> Result<Vec<StoredServer>, AuditError> {
    let mut rows = registry.prepare_cached(
        "SELECT n, payload, signature, key_id, at, covered FROM server_checkpoint ORDER BY n",
    )?;
    let rows = rows.query_map([], server_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(server_from(row?)?);
    }
    Ok(out)
}

/// A server checkpoint row's columns as read.
type ServerRow = (i64, Vec<u8>, Vec<u8>, Vec<u8>, String, Vec<u8>);

fn server_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ServerRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
    ))
}

fn server_from(
    (n, payload, signature, key_id, at, covered): ServerRow,
) -> Result<StoredServer, AuditError> {
    Ok(StoredServer {
        n: unsigned(n)?,
        payload,
        signature,
        key_id: fixed(key_id)?,
        at,
        covered: covered_from(&covered).ok_or_else(|| wrong("a server checkpoint"))?,
    })
}

/// Stores a server checkpoint (server.sqlite).
pub fn add_server(registry: &Connection, stored: &StoredServer) -> Result<(), AuditError> {
    registry.cached_run(
        "INSERT INTO server_checkpoint (n, payload, signature, key_id, at, covered)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            signed(stored.n)?,
            stored.payload,
            stored.signature,
            stored.key_id.as_slice(),
            stored.at,
            covered_bytes(&stored.covered)
        ],
    )?;
    Ok(())
}

/// A log's transaction, as a checkpoint runs it.
struct Local<'c> {
    conn: &'c Connection,
    log: Log,
}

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

/// A stored checkpoint from its row (n, frontier, payload, signature,
/// key_id, at).
fn stored(row: &rusqlite::Row<'_>) -> Result<Stored, AuditError> {
    let n = unsigned(row.get(0)?)?;
    let frontier: Vec<u8> = row.get(1)?;
    let (roots, rest) = frontier.as_chunks::<32>();
    if !rest.is_empty() {
        return Err(wrong("a frontier"));
    }
    let roots = roots.to_vec();
    Ok(Stored {
        n,
        frontier: Frontier::from_parts(n, roots).map_err(|_| wrong("a frontier"))?,
        payload: row.get(2)?,
        signature: row.get(3)?,
        key_id: fixed(row.get(4)?)?,
        at: row.get(5)?,
    })
}

impl TreeTx for Local<'_> {
    fn is_empty(&mut self) -> Result<bool, AuditError> {
        Ok(self
            .conn
            .cached_row("SELECT NOT EXISTS (SELECT 1 FROM audit)", [], |r| r.get(0))?)
    }

    fn chain_start(&mut self) -> Result<Option<(u64, u64)>, AuditError> {
        let row = self
            .conn
            .cached_row(
                "SELECT legacy_max_seq, legacy_count FROM audit_chain",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?;
        row.map(|(max_seq, count)| Ok((unsigned(max_seq)?, unsigned(count)?)))
            .transpose()
    }

    fn legacy(&mut self, max_seq: u64) -> Result<Vec<Line>, AuditError> {
        let mut rows = self.conn.prepare_cached(
            "SELECT seq, at, actor, action, target, version, status, counted, count FROM audit
             WHERE seq <= ?1 AND n IS NULL ORDER BY seq",
        )?;
        let mut rows = rows.query([signed(max_seq)?])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(Line {
                seq: row.get(0)?,
                n: None,
                leaf: None,
                at: row.get(1)?,
                actor: row.get(2)?,
                action: row.get(3)?,
                target: row.get(4)?,
                version: row.get(5)?,
                status: row.get(6)?,
                counted: row.get(7)?,
                count: row.get(8)?,
                closes: None,
                purpose: None,
                signer: None,
                fingerprint: None,
            });
        }
        Ok(out)
    }

    fn newest_checkpoint(&mut self) -> Result<Option<Stored>, AuditError> {
        let mut rows = self.conn.prepare_cached(
            "SELECT n, frontier, payload, signature, key_id, at FROM audit_checkpoint
             ORDER BY n DESC LIMIT 1",
        )?;
        let mut rows = rows.query([])?;
        rows.next()?.map(stored).transpose()
    }

    fn end(&mut self) -> Result<u64, AuditError> {
        unsigned(self.conn.cached_row(
            "SELECT coalesce(max(n) + 1, 0) FROM audit WHERE n IS NOT NULL",
            [],
            |r| r.get(0),
        )?)
    }

    fn leaves(&mut self, from: u64) -> Result<Vec<Hash>, AuditError> {
        let mut rows = self
            .conn
            .prepare_cached("SELECT leaf FROM audit WHERE n >= ?1 ORDER BY n")?;
        let mut rows = rows.query([signed(from)?])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(fixed(row.get(0)?)?);
        }
        Ok(out)
    }

    fn open_counts(&mut self, from: u64, until: &str, limit: u32) -> Result<Vec<Open>, AuditError> {
        let mut rows = self.conn.prepare_cached(
            "SELECT n, at, count FROM audit
             WHERE n >= ?3 AND counted = 1 AND at <= ?1
               AND NOT EXISTS (SELECT 1 FROM audit c WHERE c.closes = audit.n)
             ORDER BY n LIMIT ?2",
        )?;
        let mut rows = rows.query(params![until, limit, signed(from)?])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(Open {
                n: unsigned(row.get(0)?)?,
                at: row.get(1)?,
                count: row.get(2)?,
            });
        }
        Ok(out)
    }

    fn append(&mut self, record: &chain::Record<'_>) -> Result<(), AuditError> {
        super::append(self.conn, self.log, record)
    }

    fn signing_key(&mut self) -> Result<Option<StoredKey>, AuditError> {
        let row = self
            .conn
            .cached_row(
                "SELECT ordinal, key_id, public, seed FROM audit_signing_key
                 ORDER BY ordinal DESC LIMIT 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, u32>(0)?,
                        r.get::<_, Vec<u8>>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                        r.get::<_, Vec<u8>>(3)?,
                    ))
                },
            )
            .optional()?;
        row.map(|(ordinal, key_id, public, seed)| {
            Ok(StoredKey {
                ordinal,
                key_id: fixed(key_id)?,
                public,
                seed: fixed(seed)?,
            })
        })
        .transpose()
    }

    fn add_signing_key(&mut self, key: &StoredKey) -> Result<(), AuditError> {
        self.conn.cached_run(
            "INSERT INTO audit_signing_key (ordinal, key_id, public, seed) VALUES (?1, ?2, ?3, ?4)",
            params![
                key.ordinal,
                key.key_id.as_slice(),
                key.public.as_slice(),
                key.seed.as_slice()
            ],
        )?;
        Ok(())
    }

    fn add_checkpoint(&mut self, checkpoint: &Stored) -> Result<(), AuditError> {
        let frontier: Vec<u8> = checkpoint.frontier.roots().concat();
        self.conn.cached_run(
            "INSERT INTO audit_checkpoint (n, frontier, payload, signature, key_id, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                signed(checkpoint.n)?,
                frontier,
                checkpoint.payload,
                checkpoint.signature,
                checkpoint.key_id.as_slice(),
                checkpoint.at
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
