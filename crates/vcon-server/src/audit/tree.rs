// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The checkpoint of one log: what the checkpoint job does in one write
//! transaction of a log, the one rule both catalogs run. It closes the
//! counted records whose minute ended `close_after` ago, makes the log's
//! signing key if it has none (with a `checkpoint_key` record), folds the
//! leaves after the newest checkpoint onto that checkpoint's frontier, and
//! signs and stores a checkpoint of every record of the tree. The catalog
//! gives only its statements ([`TreeTx`]), so the rule is in one place.

use std::time::Duration;

use time::OffsetDateTime;

use super::chain::{self, Frontier, Hash, Log};
use super::checkpoint::{Payload, SignatureScheme, Signer};
use super::lines::Line;
use super::{Action, AuditError, minute_of, rfc3339};

/// A checkpoint as a catalog stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// The records it covers.
    pub n: u64,
    /// The subtree roots of those records, to fold the next leaves onto.
    pub frontier: Frontier,
    /// The payload's bytes ([`Payload::to_bytes`]).
    pub payload: Vec<u8>,
    /// The key's signature of the payload.
    pub signature: Vec<u8>,
    /// The id of the key that signed it.
    pub key_id: [u8; 16],
    /// When it was made, as the payload holds it.
    pub at: String,
}

/// A log's signing key as a catalog stores it.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredKey {
    /// 0 for a log's first key, one more for each key after it.
    pub ordinal: u32,
    pub key_id: [u8; 16],
    /// The public key, whose length says its scheme.
    pub public: Vec<u8>,
    /// The private key's seed. Kept inside the catalog, under its keys.
    pub seed: [u8; 32],
}

impl std::fmt::Debug for StoredKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredKey")
            .field("ordinal", &self.ordinal)
            .field("key_id", &self.key_id)
            .finish_non_exhaustive()
    }
}

/// A log's signing key as it is published: no seed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKey {
    pub ordinal: u32,
    pub key_id: [u8; 16],
    /// Its length says its scheme.
    pub public: Vec<u8>,
}

/// An open counted record: its place, its time and the count it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub n: u64,
    pub at: String,
    pub count: i64,
}

/// The statements of one log that a checkpoint runs, in one write
/// transaction of that log.
pub trait TreeTx {
    /// Whether the log holds no record at all.
    fn is_empty(&mut self) -> Result<bool, AuditError>;
    /// The `audit_chain` row: the largest seq and the count of the
    /// records from before the tree; None before the tree started.
    fn chain_start(&mut self) -> Result<Option<(u64, u64)>, AuditError>;
    /// The records with a seq up to `max_seq`, by seq.
    fn legacy(&mut self, max_seq: u64) -> Result<Vec<Line>, AuditError>;
    /// The checkpoint that covers the most records, if there is one.
    fn newest_checkpoint(&mut self) -> Result<Option<Stored>, AuditError>;
    /// How many places of the tree are used: one past the last.
    fn end(&mut self) -> Result<u64, AuditError>;
    /// The leaves at place `from` and after, by place.
    fn leaves(&mut self, from: u64) -> Result<Vec<Hash>, AuditError>;
    /// At most `limit` open counted records of the tree at place `from` or
    /// after whose time is at or before `until` (a minute's start, as a
    /// count writes it), oldest place first.
    fn open_counts(&mut self, from: u64, until: &str, limit: u32) -> Result<Vec<Open>, AuditError>;
    /// Appends a record at the log's next place, as every record is.
    fn append(&mut self, record: &chain::Record<'_>) -> Result<(), AuditError>;
    /// The key with the largest ordinal, if the log has one.
    fn signing_key(&mut self) -> Result<Option<StoredKey>, AuditError>;
    fn add_signing_key(&mut self, key: &StoredKey) -> Result<(), AuditError>;
    fn add_checkpoint(&mut self, checkpoint: &Stored) -> Result<(), AuditError>;
}

/// The most counted records one checkpoint closes; the rest wait for the
/// next.
pub const CLOSE_LIMIT: u32 = 256;

/// What a checkpoint is made with.
#[derive(Debug, Clone, Copy)]
pub struct Plan {
    pub log: Log,
    /// The installation's id.
    pub deployment: [u8; 16],
    /// The time the checkpoint, its closes and a new key's record carry.
    pub now: OffsetDateTime,
    /// How long after its minute ends a counted record is closed.
    pub close_after: Duration,
    /// The most records closed at once.
    pub close_limit: u32,
    /// As [`Job::open_from`].
    pub open_from: u64,
    /// As [`Job::scheme`].
    pub scheme: SignatureScheme,
}

/// What every checkpoint of a tick is made with; a log's transaction
/// adds its log and its time ([`Job::plan`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Job {
    pub deployment: [u8; 16],
    pub close_after: Duration,
    pub close_limit: u32,
    /// A place of the log before which every counted record is closed; 0
    /// when it is not known. A record is counted from the start or never,
    /// and a close is never undone, so it stays true.
    pub open_from: u64,
    /// What a checkpoint is signed with. A log whose newest key is of
    /// another scheme gets a new key.
    pub scheme: SignatureScheme,
}

impl Job {
    /// The plan of one log's checkpoint at `now`.
    pub fn plan(&self, log: Log, now: OffsetDateTime) -> Plan {
        Plan {
            log,
            deployment: self.deployment,
            now,
            close_after: self.close_after,
            close_limit: self.close_limit,
            open_from: self.open_from,
            scheme: self.scheme,
        }
    }
}

/// A new signing key's seed, from the system's random source.
pub fn random_seed() -> [u8; 32] {
    crate::crypto::random_bytes()
}

/// A log's newest checkpoint, as the server checkpoint covers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Newest {
    pub n: u64,
    /// SHA-256 of its payload.
    pub hash: Hash,
}

/// What a checkpoint did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing was written: the log has nothing after its newest
    /// checkpoint (None: it has none) and nothing to close.
    Idle(Option<Newest>),
    /// A checkpoint was stored; the transaction is to be committed.
    Made(Newest),
}

/// Makes a checkpoint of the log `tx` is a transaction of, as the module
/// says; `seed` gives a new key's seed. Writes nothing when the log has
/// nothing new.
pub fn checkpoint(
    tx: &mut dyn TreeTx,
    plan: &Plan,
    seed: &mut dyn FnMut() -> [u8; 32],
) -> Result<Outcome, AuditError> {
    let newest = tx.newest_checkpoint()?;
    let previous = newest
        .as_ref()
        .map(|stored| {
            Payload::from_bytes(&stored.payload)
                .map(|payload| (stored, payload))
                .map_err(|e| AuditError::Database(format!("the newest checkpoint: {e}")))
        })
        .transpose()?;
    let covered = newest.as_ref().map_or(0, |stored| stored.n);
    let due = tx.open_counts(plan.open_from, &due_until(plan), plan.close_limit)?;
    let end = tx.end()?;
    if end < covered {
        return Err(AuditError::Database(format!(
            "the newest checkpoint covers {covered} records and the log holds {end}"
        )));
    }
    // A log whose tree has not started but which holds records from before
    // it starts the tree here, so those are covered within one interval.
    let unstarted = end == 0 && tx.chain_start()?.is_none() && !tx.is_empty()?;
    if due.is_empty() && end == covered && !unstarted {
        return Ok(Outcome::Idle(previous.map(|(_, payload)| Newest {
            n: payload.n,
            hash: payload.hash(),
        })));
    }
    let at = rfc3339(plan.now);
    let key = key_or_new(tx, plan.scheme, &at, seed)?;
    for open in &due {
        tx.append(&no_answer(
            &at,
            Action::CountClosed,
            None,
            open.count,
            Some(open.n),
        ))?;
    }
    let end = tx.end()?;
    let mut frontier = newest
        .as_ref()
        .map_or_else(Frontier::new, |stored| stored.frontier.clone());
    for leaf in tx.leaves(covered)? {
        frontier.push(leaf);
    }
    if frontier.n() != end {
        return Err(AuditError::Database(format!(
            "the log's tree holds {} leaves, not the {end} its places say",
            frontier.n()
        )));
    }
    let (legacy_max_seq, legacy_count, legacy_digest) = match &previous {
        Some((_, payload)) => (
            payload.legacy_max_seq,
            payload.legacy_count,
            payload.legacy_digest,
        ),
        None => legacy(tx, plan.log)?,
    };
    let signer = Signer::from_seed(plan.scheme, &key.seed);
    let payload = Payload {
        log: plan.log,
        deployment: plan.deployment,
        n: end,
        root: frontier.root(),
        at: at.clone(),
        prev: previous.map_or([0; 32], |(_, payload)| payload.hash()),
        alg: signer.scheme().byte(),
        key_id: key.key_id,
        legacy_max_seq,
        legacy_count,
        legacy_digest,
    };
    tx.add_checkpoint(&Stored {
        n: end,
        frontier,
        payload: payload.to_bytes(),
        signature: signer.sign(&payload),
        key_id: key.key_id,
        at,
    })?;
    Ok(Outcome::Made(Newest {
        n: end,
        hash: payload.hash(),
    }))
}

/// The log's newest signing key when it is of `scheme`; else a new key from
/// `seed`, stored with a `checkpoint_key` record at `at` that names it. The
/// keys before it stay published, so what they signed still verifies.
pub fn key_or_new(
    tx: &mut dyn TreeTx,
    scheme: SignatureScheme,
    at: &str,
    seed: &mut dyn FnMut() -> [u8; 32],
) -> Result<StoredKey, AuditError> {
    let ordinal = match tx.signing_key()? {
        Some(key) if SignatureScheme::of_public(&key.public) == Some(scheme) => return Ok(key),
        Some(key) => key.ordinal + 1,
        None => 0,
    };
    let seed = seed();
    let signer = Signer::from_seed(scheme, &seed);
    let key = StoredKey {
        ordinal,
        key_id: signer.key_id(),
        public: signer.public_key().to_vec(),
        seed,
    };
    tx.add_signing_key(&key)?;
    let id = chain::hex(&key.key_id);
    tx.append(&no_answer(at, Action::CheckpointKey, Some(&id), 1, None))?;
    Ok(key)
}

/// The time at or before which a counted record is due to close: its
/// minute ended `close_after` before the plan's time. A count's time is
/// the start of its minute, so the start of the minute of `now - 60 s -
/// close_after` is the last one due, and the texts compare as times.
fn due_until(plan: &Plan) -> String {
    let margin = time::Duration::try_from(plan.close_after).unwrap_or(time::Duration::MAX);
    let last = plan
        .now
        .checked_sub(margin)
        .and_then(|t| t.checked_sub(time::Duration::MINUTE))
        .unwrap_or(OffsetDateTime::UNIX_EPOCH);
    rfc3339(minute_of(last))
}

/// A record the server writes that answers no request.
fn no_answer<'a>(
    at: &'a str,
    action: Action,
    target: Option<&'a str>,
    count: i64,
    closes: Option<u64>,
) -> chain::Record<'a> {
    chain::Record {
        at,
        actor: "",
        action: action.as_str(),
        target,
        version: None,
        status: None,
        counted: false,
        count,
        closes,
        detail: chain::Detail::NONE,
    }
}

/// The legacy fields of a log's first checkpoint: the `audit_chain` row,
/// and the digest of the records it names (zeros when there are none).
fn legacy(tx: &mut dyn TreeTx, log: Log) -> Result<(u64, u64, Hash), AuditError> {
    let Some((max_seq, count)) = tx.chain_start()? else {
        return Ok((0, 0, [0; 32]));
    };
    if count == 0 {
        return Ok((max_seq, 0, [0; 32]));
    }
    let lines = tx.legacy(max_seq)?;
    let records: Vec<chain::Record<'_>> = lines.iter().map(Line::record).collect();
    Ok((max_seq, count, chain::legacy_digest(log, &records)))
}

#[cfg(test)]
mod tests;
