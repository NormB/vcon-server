//! The hash tree of an audit log: each record is a leaf, and the tree
//! hash of the first n leaves is the log's root at n.
//!
//! Hashing is RFC 9162's (section 2.1.1) with SHA-256: a leaf is
//! `SHA-256(0x00 || d)`, a node `SHA-256(0x01 || left || right)`, and the
//! tree hash of no leaves is `SHA-256()`. The record bytes `d` are a fixed
//! binary form of the record as `audit export` prints it, so a program
//! that holds only an export can compute every leaf.

use std::fmt;

use aws_lc_rs::digest::{SHA256, digest};

use crate::ids::TenantId;

/// A SHA-256 hash.
pub type Hash = [u8; 32];

/// The start of every record's bytes: the form's name and version.
const LEAF_FORM: &[u8] = b"vcon-server/audit-leaf/1\0";

/// Which log a record is in: a tenant's, or the admin log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Log {
    Tenant(TenantId),
    Admin,
}

impl Log {
    /// The byte that names the kind of log.
    pub(crate) fn kind(self) -> u8 {
        match self {
            Log::Tenant(_) => 0,
            Log::Admin => 1,
        }
    }

    /// The tenant's id, or 16 zero bytes for the admin log.
    pub(crate) fn id(self) -> [u8; 16] {
        match self {
            Log::Tenant(tenant) => tenant.0,
            Log::Admin => [0; 16],
        }
    }
}

/// The fields of a record a leaf covers, as an export line holds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record<'a> {
    pub at: &'a str,
    pub actor: &'a str,
    pub action: &'a str,
    pub target: Option<&'a str>,
    pub version: Option<&'a str>,
    /// None for a record that answers no request.
    pub status: Option<i64>,
    /// A record a count adds to: its count is not in its leaf, but in
    /// the record that closes it.
    pub counted: bool,
    pub count: i64,
    /// The place of the counted record this record closes.
    pub closes: Option<u64>,
}

/// The bytes of the record at place `n` of `log`, which its leaf hashes.
///
/// The form: its name, the kind of log (one byte), the tenant's id (16
/// bytes, zeros for the admin log), `n` (8 bytes, big-endian), then each
/// field as one byte 1 and its length (4 bytes, big-endian) and bytes,
/// or one byte 0 when it is absent: `at`, `actor`, `action`, `target`,
/// `version`, `status` in decimal, `counted` as "0" or "1", `count` in
/// decimal ("0" for a counted record), `closes` in decimal.
///
/// # Panics
///
/// When a field is 4 GiB or longer, which no request can make.
pub fn leaf_bytes(log: Log, n: u64, record: &Record<'_>) -> Vec<u8> {
    let mut out = Vec::with_capacity(LEAF_FORM.len() + 25 + 160);
    out.extend_from_slice(LEAF_FORM);
    out.push(log.kind());
    out.extend_from_slice(&log.id());
    out.extend_from_slice(&n.to_be_bytes());
    let status = record.status.map(|s| s.to_string());
    let count = if record.counted { 0 } else { record.count }.to_string();
    let closes = record.closes.map(|c| c.to_string());
    let fields = [
        Some(record.at),
        Some(record.actor),
        Some(record.action),
        record.target,
        record.version,
        status.as_deref(),
        Some(if record.counted { "1" } else { "0" }),
        Some(count.as_str()),
        closes.as_deref(),
    ];
    for value in fields {
        match value {
            None => out.push(0),
            Some(text) => {
                out.push(1);
                let len = u32::try_from(text.len()).expect("an audit field is under 4 GiB");
                out.extend_from_slice(&len.to_be_bytes());
                out.extend_from_slice(text.as_bytes());
            }
        }
    }
    out
}

/// `bytes` as lowercase hex digits, two to a byte: how an export writes a
/// leaf.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// The leaf of the record at place `n` of `log`.
pub fn leaf_hash(log: Log, n: u64, record: &Record<'_>) -> Hash {
    let mut bytes = leaf_bytes(log, n, record);
    bytes.insert(0, 0x00);
    sha256(&bytes)
}

/// The hash of a node over two subtrees.
pub fn node_hash(left: &Hash, right: &Hash) -> Hash {
    let mut bytes = [0_u8; 65];
    bytes[0] = 0x01;
    bytes[1..33].copy_from_slice(left);
    bytes[33..].copy_from_slice(right);
    sha256(&bytes)
}

/// The tree hash of no leaves.
pub fn empty_root() -> Hash {
    sha256(b"")
}

/// SHA-256 of `bytes`.
pub(crate) fn sha256(bytes: &[u8]) -> Hash {
    let mut out = [0; 32];
    out.copy_from_slice(digest(&SHA256, bytes).as_ref());
    out
}

/// The roots of the perfect subtrees that the first n leaves make, the
/// largest first: what a root at n and every root after it are folded
/// from. It holds one hash for each 1 bit of n.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frontier {
    n: u64,
    roots: Vec<Hash>,
}

/// Why subtree roots cannot be a frontier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontierError {
    pub n: u64,
    pub expected: u32,
    pub found: usize,
}

impl fmt::Display for FrontierError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a frontier of {} leaves holds {} subtree roots, not {}",
            self.n, self.expected, self.found
        )
    }
}

impl std::error::Error for FrontierError {}

impl Frontier {
    /// The frontier of no leaves.
    pub fn new() -> Self {
        Frontier::default()
    }

    /// The frontier of `n` leaves whose subtree roots are `roots`, the
    /// largest first.
    pub fn from_parts(n: u64, roots: Vec<Hash>) -> Result<Self, FrontierError> {
        if roots.len() != n.count_ones() as usize {
            return Err(FrontierError {
                n,
                expected: n.count_ones(),
                found: roots.len(),
            });
        }
        Ok(Frontier { n, roots })
    }

    /// The leaves it covers.
    pub fn n(&self) -> u64 {
        self.n
    }

    /// The subtree roots, the largest first.
    pub fn roots(&self) -> &[Hash] {
        &self.roots
    }

    /// Adds the next leaf.
    ///
    /// # Panics
    ///
    /// Never: a frontier holds one root for each 1 bit of n, which
    /// [`Frontier::from_parts`] and this function keep.
    pub fn push(&mut self, leaf: Hash) {
        // Each 1 bit at the bottom of n is a subtree of the same size as
        // the one the new leaf completes: they join, as a carry does.
        let mut node = leaf;
        let mut size = self.n;
        while size & 1 == 1 {
            let left = self.roots.pop().expect("one root per 1 bit of n");
            node = node_hash(&left, &node);
            size >>= 1;
        }
        self.roots.push(node);
        self.n += 1;
    }

    /// The tree hash of the leaves it covers: the subtree roots folded
    /// from the smallest, on the right, to the largest.
    pub fn root(&self) -> Hash {
        let Some((last, rest)) = self.roots.split_last() else {
            return empty_root();
        };
        rest.iter()
            .rev()
            .fold(*last, |right, left| node_hash(left, &right))
    }
}

/// The tree hash of `leaves`.
pub fn tree_hash(leaves: &[Hash]) -> Hash {
    let mut frontier = Frontier::new();
    for leaf in leaves {
        frontier.push(*leaf);
    }
    frontier.root()
}

/// The start of a legacy digest's bytes.
const LEGACY_FORM: &[u8] = b"vcon-server/audit-legacy/1\0";

/// The digest of the records a log held before its chain started, in
/// the order of their seq: SHA-256 of the form's name and each record's
/// leaf, at its place in that order.
pub fn legacy_digest(log: Log, records: &[Record<'_>]) -> Hash {
    let mut bytes = Vec::with_capacity(LEGACY_FORM.len() + 32 * records.len());
    bytes.extend_from_slice(LEGACY_FORM);
    for (n, record) in (0_u64..).zip(records) {
        bytes.extend_from_slice(&leaf_hash(log, n, record));
    }
    sha256(&bytes)
}

#[cfg(test)]
mod tests;
