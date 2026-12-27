// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The server checkpoint: one signed root over the newest checkpoint of
//! every log a server keeps, the admin log's included, made after each
//! tick's checkpoints and kept in the registry. A tenant log rolled back
//! to an older copy is behind it or differs from it, with no service
//! outside the server; and its line on stderr, one per tick for the whole
//! server, is what an operator's collector or an anchor file keeps.

use std::fmt;
use std::path::Path;

use super::chain::{self, Hash, Log, sha256};
use super::checkpoint::{PayloadError, Reader, SignatureScheme, Signer};
use super::tree::{PublicKey, Stored};

/// The table of the server checkpoints, as every registry declares it.
macro_rules! server_text {
    () => {
        "
CREATE TABLE server_checkpoint (
    n INTEGER PRIMARY KEY NOT NULL CHECK (n > 0),
    payload BLOB NOT NULL,
    signature BLOB NOT NULL CHECK (length(signature) IN (64, 2420, 3309, 4627)),
    key_id BLOB NOT NULL CHECK (length(key_id) = 16),
    at TEXT NOT NULL,
    covered BLOB NOT NULL CHECK (length(covered) % 57 = 0)
);
"
    };
}

/// The tables of server.sqlite that hold the server checkpoints and the
/// installation's id (catalog schema version 13): a new registry and an
/// upgraded one both make them.
pub(crate) const SERVER_TABLES: &str = concat!(
    server_text!(),
    "CREATE TABLE audit_deployment (
    one INTEGER PRIMARY KEY NOT NULL CHECK (one = 0),
    id BLOB NOT NULL CHECK (length(id) = 16)
);
"
);

/// Brings a registry of catalog schema version 13 to 17 to version 18: the
/// table of the server checkpoints made again, where a signature is of any
/// [`SignatureScheme`], with every row as it was.
pub(crate) const SERVER_SIGNATURES: &str = concat!(
    "ALTER TABLE server_checkpoint RENAME TO server_checkpoint_17;",
    server_text!(),
    "INSERT INTO server_checkpoint (n, payload, signature, key_id, at, covered)
SELECT n, payload, signature, key_id, at, covered FROM server_checkpoint_17;
DROP TABLE server_checkpoint_17;
"
);

/// The start of every server payload: the form's name and version.
const SERVER_FORM: &[u8] = b"vcon-server/server-checkpoint/1\0";

/// The start of every server leaf's bytes.
const LEAF_FORM: &[u8] = b"vcon-server/server-leaf/1\0";

/// One log's newest checkpoint, as a server checkpoint covers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Covered {
    pub log: LogKey,
    /// The records the checkpoint covers.
    pub n: u64,
    /// SHA-256 of its payload.
    pub hash: Hash,
}

/// A log, ordered by kind, then id: each tenant's log (kind 0) by id,
/// then the admin log (kind 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogKey {
    pub kind: u8,
    pub id: [u8; 16],
}

impl From<Log> for LogKey {
    fn from(log: Log) -> LogKey {
        LogKey {
            kind: log.kind(),
            id: log.id(),
        }
    }
}

impl Covered {
    /// The leaf of the server's tree: SHA-256 of 0x00, the form, the log's
    /// kind and id, n and the hash.
    pub fn leaf(&self) -> Hash {
        let mut bytes = Vec::with_capacity(1 + LEAF_FORM.len() + 1 + 16 + 8 + 32);
        bytes.push(0);
        bytes.extend_from_slice(LEAF_FORM);
        bytes.push(self.log.kind);
        bytes.extend_from_slice(&self.log.id);
        bytes.extend_from_slice(&self.n.to_be_bytes());
        bytes.extend_from_slice(&self.hash);
        sha256(&bytes)
    }
}

/// What a server checkpoint says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerPayload {
    pub deployment: [u8; 16],
    /// 1 for the first server checkpoint, one more for each after it.
    pub n: u64,
    /// How many logs it covers.
    pub logs: u64,
    /// The root over their leaves, in log order.
    pub root: Hash,
    pub at: String,
    /// SHA-256 of the server checkpoint before it; zeros for the first.
    pub prev: Hash,
    pub alg: u8,
    pub key_id: [u8; 16],
}

impl ServerPayload {
    /// The payload's bytes: the form's name, the deployment (16), `n` and
    /// `logs` (8 each, big-endian), the root (32), the time's length (4,
    /// big-endian) and UTF-8 bytes, `prev` (32), `alg` (1) and the key id
    /// (16).
    ///
    /// # Panics
    ///
    /// When the time is 4 GiB or longer.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(SERVER_FORM.len() + 150 + self.at.len());
        out.extend_from_slice(SERVER_FORM);
        out.extend_from_slice(&self.deployment);
        out.extend_from_slice(&self.n.to_be_bytes());
        out.extend_from_slice(&self.logs.to_be_bytes());
        out.extend_from_slice(&self.root);
        let len = u32::try_from(self.at.len()).expect("a time is under 4 GiB");
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(self.at.as_bytes());
        out.extend_from_slice(&self.prev);
        out.push(self.alg);
        out.extend_from_slice(&self.key_id);
        out
    }

    /// The payload in `bytes`.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, PayloadError> {
        let rest = bytes.strip_prefix(SERVER_FORM).ok_or(PayloadError::Form)?;
        let mut r = Reader(rest);
        let deployment = r.array()?;
        let n = u64::from_be_bytes(r.array()?);
        let logs = u64::from_be_bytes(r.array()?);
        let root = r.array()?;
        let len = u32::from_be_bytes(r.array()?) as usize;
        let at = String::from_utf8(r.take(len)?.to_vec()).map_err(|_| PayloadError::Time)?;
        let payload = ServerPayload {
            deployment,
            n,
            logs,
            root,
            at,
            prev: r.array()?,
            alg: r.array::<1>()?[0],
            key_id: r.array()?,
        };
        if !r.0.is_empty() {
            return Err(PayloadError::Long);
        }
        Ok(payload)
    }

    /// SHA-256 of its bytes.
    pub fn hash(&self) -> Hash {
        sha256(&self.to_bytes())
    }

    /// The line the server prints on stderr and an anchor file keeps.
    pub fn line(&self) -> String {
        format!(
            "audit_checkpoint n={} root={} hash={}",
            self.n,
            chain::hex(&self.root),
            chain::hex(&self.hash())
        )
    }
}

/// A server checkpoint as the registry stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredServer {
    pub n: u64,
    pub payload: Vec<u8>,
    pub signature: Vec<u8>,
    pub key_id: [u8; 16],
    pub at: String,
    /// What it covers, in log order.
    pub covered: Vec<Covered>,
}

/// The bytes one covered log takes in [`StoredServer::covered`]'s stored
/// form: kind, id, n, hash.
pub const COVERED_LEN: usize = 1 + 16 + 8 + 32;

/// `covered` in its stored form.
pub fn covered_bytes(covered: &[Covered]) -> Vec<u8> {
    let mut out = Vec::with_capacity(covered.len() * COVERED_LEN);
    for c in covered {
        out.push(c.log.kind);
        out.extend_from_slice(&c.log.id);
        out.extend_from_slice(&c.n.to_be_bytes());
        out.extend_from_slice(&c.hash);
    }
    out
}

/// The covered logs in `bytes`; None when they are not whole entries.
///
/// # Panics
///
/// Never: each field is cut from an entry of [`COVERED_LEN`] bytes at its
/// fixed length.
pub fn covered_from(bytes: &[u8]) -> Option<Vec<Covered>> {
    let (entries, rest) = bytes.as_chunks::<COVERED_LEN>();
    if !rest.is_empty() {
        return None;
    }
    Some(
        entries
            .iter()
            .map(|c| Covered {
                log: LogKey {
                    kind: c[0],
                    id: c[1..17].try_into().expect("16 bytes"),
                },
                n: u64::from_be_bytes(c[17..25].try_into().expect("8 bytes")),
                hash: c[25..57].try_into().expect("32 bytes"),
            })
            .collect(),
    )
}

/// The next server checkpoint after `previous`, over `covered` (sorted
/// here), signed by `signer`.
pub fn make(
    previous: Option<&StoredServer>,
    covered: Vec<Covered>,
    deployment: [u8; 16],
    at: String,
    signer: &Signer,
) -> Result<StoredServer, PayloadError> {
    let covered = in_order(covered);
    let (n, prev) = match previous {
        Some(stored) => {
            let payload = ServerPayload::from_bytes(&stored.payload)?;
            (payload.n + 1, payload.hash())
        }
        None => (1, [0; 32]),
    };
    let leaves: Vec<Hash> = covered.iter().map(Covered::leaf).collect();
    let payload = ServerPayload {
        deployment,
        n,
        logs: covered.len() as u64,
        root: chain::tree_hash(&leaves),
        at: at.clone(),
        prev,
        alg: signer.scheme().byte(),
        key_id: signer.key_id(),
    };
    let bytes = payload.to_bytes();
    let signature = signer.sign_bytes(&bytes);
    Ok(StoredServer {
        n,
        payload: bytes,
        signature,
        key_id: payload.key_id,
        at,
        covered,
    })
}

/// Whether a server checkpoint over `covered` would cover what `previous`
/// covers: the same logs at the same checkpoints, in any order.
pub fn covers_the_same(previous: &StoredServer, covered: &[Covered]) -> bool {
    previous.covered == in_order(covered.to_vec())
}

/// `covered` as a server checkpoint holds it: by log, one entry each.
fn in_order(mut covered: Vec<Covered>) -> Vec<Covered> {
    covered.sort();
    covered.dedup_by_key(|c| c.log);
    covered
}

/// How a log stands against the newest server checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Its newest checkpoint is the one covered, or a later one, or the
    /// server checkpoint does not cover the log.
    Whole,
    /// Its newest checkpoint covers fewer records than the one covered:
    /// the log was put back from an older copy.
    Behind,
    /// Its newest checkpoint covers the same records as the one covered,
    /// with another payload.
    Differs,
    /// Its Store did not open, or its newest checkpoint could not be read,
    /// so how it stands is not known: refused until an open reads it.
    Unchecked,
}

impl Standing {
    pub fn as_str(self) -> &'static str {
        match self {
            Standing::Whole => "whole",
            Standing::Behind => "behind",
            Standing::Differs => "differs",
            Standing::Unchecked => "unchecked",
        }
    }
}

impl fmt::Display for Standing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How the log whose newest checkpoint is `newest` (n and hash) stands
/// against `covered`, what the newest server checkpoint holds of it.
/// `at_covered` is the hash of the log's own checkpoint at the covered n,
/// if it has one: a log past the covered place must still hold the
/// covered checkpoint there.
pub fn standing(
    covered: Option<&Covered>,
    newest: Option<(u64, Hash)>,
    at_covered: Option<Hash>,
) -> Standing {
    let Some(covered) = covered else {
        return Standing::Whole;
    };
    match newest {
        None => Standing::Behind,
        Some((n, _)) if n < covered.n => Standing::Behind,
        Some((n, hash)) if n == covered.n && hash != covered.hash => Standing::Differs,
        Some((n, _)) if n > covered.n && at_covered != Some(covered.hash) => Standing::Differs,
        Some(_) => Standing::Whole,
    }
}

/// What a start says while no anchor file is configured; None with one.
fn unset_notice(anchor: Option<&Path>) -> Option<&'static str> {
    anchor.is_none().then_some(
        "audit.anchor.file is not set: a start cannot tell a registry put back from an older copy \
         from the newest one, and removes the tenants made since that copy; set it to a file \
         outside data_dir (https://vcon-server.com/docs/operations/)",
    )
}

/// Logs [`unset_notice`] at `WARN`, once.
pub(crate) fn warn_at_start(anchor: Option<&Path>) {
    if let Some(text) = unset_notice(anchor) {
        tracing::warn!("{text}");
    }
}

/// How `newest`, the newest server checkpoint, stands against the anchor
/// file's `text`: behind when the file's newest whole line is past it,
/// different when `at_n`, server.sqlite's checkpoint of that line's n
/// ([`anchor_n`]), is missing or has another line, or when the line is
/// not one the server writes. A line with no newline was cut by a crash
/// while written, and the one before it is read.
pub fn anchor_standing(
    text: &str,
    newest: Option<&StoredServer>,
    at_n: Option<&StoredServer>,
) -> Standing {
    let Some(line) = anchor_line(text) else {
        return Standing::Whole;
    };
    let Some(n) = line_n(line) else {
        return Standing::Differs;
    };
    let Some(newest) = newest else {
        return Standing::Behind;
    };
    if newest.n < n {
        return Standing::Behind;
    }
    // Ahead or level: the line must be server.sqlite's own checkpoint of
    // its n, not only a number below its newest. A checkpoint of another
    // n has another line, since the line names its n.
    let Some(at_n) = at_n else {
        return Standing::Differs;
    };
    match ServerPayload::from_bytes(&at_n.payload) {
        Ok(payload) if payload.line() == line => Standing::Whole,
        _ => Standing::Differs,
    }
}

/// The anchor file's newest whole line, if it has one: what follows the
/// last newline was cut.
fn anchor_line(text: &str) -> Option<&str> {
    let whole = text.rfind('\n').map_or("", |end| &text[..end]);
    whole.rsplit('\n').next().filter(|l| !l.is_empty())
}

fn line_n(line: &str) -> Option<u64> {
    line.strip_prefix("audit_checkpoint n=")
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse::<u64>().ok())
}

/// The n the anchor file's newest whole line names, if it names one: the
/// server checkpoint [`anchor_standing`] compares it with.
pub fn anchor_n(text: &str) -> Option<u64> {
    anchor_line(text).and_then(line_n)
}

/// The RFC 9162 inclusion proof (section 2.1.3, its generation) of leaf `m` in the tree
/// of `leaves`; None when `m` is not a leaf of it.
pub fn inclusion_proof(leaves: &[Hash], m: usize) -> Option<Vec<Hash>> {
    if m >= leaves.len() {
        return None;
    }
    let mut path = Vec::new();
    path_into(leaves, m, &mut path);
    Some(path)
}

fn path_into(leaves: &[Hash], m: usize, path: &mut Vec<Hash>) {
    let n = leaves.len();
    if n <= 1 {
        return;
    }
    let k = split(n);
    if m < k {
        path_into(&leaves[..k], m, path);
        path.push(chain::tree_hash(&leaves[k..]));
    } else {
        path_into(&leaves[k..], m - k, path);
        path.push(chain::tree_hash(&leaves[..k]));
    }
}

/// The largest power of two below `n` (n > 1).
fn split(n: usize) -> usize {
    let mut k = 1;
    while k * 2 < n {
        k *= 2;
    }
    k
}

/// Whether `proof` shows `leaf` at index `m` of a tree of `n` leaves
/// whose root is `root` (RFC 9162 section 2.1.3, its verification).
pub fn verify_inclusion(leaf: &Hash, m: u64, n: u64, proof: &[Hash], root: &Hash) -> bool {
    if m >= n {
        return false;
    }
    let (mut fnode, mut snode) = (m, n - 1);
    let mut r = *leaf;
    for p in proof {
        if snode == 0 {
            return false;
        }
        if fnode & 1 == 1 || fnode == snode {
            r = chain::node_hash(p, &r);
            if fnode & 1 == 0 {
                while fnode & 1 == 0 && fnode != 0 {
                    fnode >>= 1;
                    snode >>= 1;
                }
            }
        } else {
            r = chain::node_hash(&r, p);
        }
        fnode >>= 1;
        snode >>= 1;
    }
    snode == 0 && r == *root
}

/// One line of `GET /audit/checkpoints` (and the admin log's twin):
/// `stored`, a checkpoint of `log`, with what a verifier reads (its
/// payload, signature, key id and frontier in hex), and under `server`
/// the first of `servers` that covers it, with the RFC 9162 inclusion
/// proof of its leaf; `server` is null when none covers it yet.
pub fn checkpoint_line(log: Log, stored: &Stored, servers: &[StoredServer]) -> String {
    let key = LogKey::from(log);
    let hash = sha256(&stored.payload);
    let server = servers.iter().find_map(|server| {
        let index = server
            .covered
            .iter()
            // The payload's hash binds its n.
            .position(|c| c.log == key && c.hash == hash)?;
        let leaves: Vec<Hash> = server.covered.iter().map(Covered::leaf).collect();
        let proof = inclusion_proof(&leaves, index)?;
        Some(serde_json::json!({
            "n": server.n,
            "index": index,
            "size": leaves.len(),
            "proof": proof.iter().map(|h| chain::hex(h)).collect::<Vec<_>>(),
            "payload": chain::hex(&server.payload),
            "signature": chain::hex(&server.signature),
            "key_id": chain::hex(&server.key_id),
        }))
    });
    let line = serde_json::json!({
        "n": stored.n,
        "at": stored.at,
        "key_id": chain::hex(&stored.key_id),
        "payload": chain::hex(&stored.payload),
        "signature": chain::hex(&stored.signature),
        "frontier": stored.frontier.roots().iter().map(|h| chain::hex(h)).collect::<Vec<_>>(),
        "server": server,
    });
    format!("{line}\n")
}

/// One line of `GET /audit/checkpoint-keys`: a log's signing key, public
/// part only.
pub fn key_line(key: &PublicKey) -> String {
    let line = serde_json::json!({
        "ordinal": key.ordinal,
        "key_id": chain::hex(&key.key_id),
        "alg": SignatureScheme::of_public(&key.public).map(SignatureScheme::name),
        "public": chain::hex(&key.public),
    });
    format!("{line}\n")
}

#[cfg(test)]
mod tests;
