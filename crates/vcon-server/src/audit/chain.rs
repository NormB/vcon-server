// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The hash tree of an audit log: each record is a leaf, and the tree
//! hash of the first n leaves is the log's root at n.
//!
//! Hashing is RFC 9162's (section 2.1.1) with SHA-256: a leaf is
//! `SHA-256(0x00 || d)`, a node `SHA-256(0x01 || left || right)`, and the
//! tree hash of no leaves is `SHA-256()`. The record bytes `d` are a fixed
//! binary form of the record as `audit export` prints it, so a program
//! that holds only an export can compute every leaf.

use std::fmt;

use aws_lc_rs::digest::{Context, SHA256, digest};

use crate::ids::TenantId;

/// A SHA-256 hash.
pub type Hash = [u8; 32];

/// The start of the bytes of a record that has no [`Detail`]: the form's
/// name and version. Every record written before the purpose and the
/// signer were recorded has these bytes, so its leaf is the one it always
/// had.
const LEAF_FORM: &[u8] = b"vcon-server/audit-leaf/1\0";

/// The start of the bytes of a record that has a [`Detail`]: version 2 of
/// the form, which is version 1 with the detail's four fields after
/// `closes`. A record with no detail is never hashed under this name, and
/// one with a detail never under the name above, so a verifier that does
/// not know a detail finds the leaf wrong and does not skip the member.
const LEAF_FORM_DETAIL: &[u8] = b"vcon-server/audit-leaf/2\0";

/// The start of the bytes of a record that has a fingerprint: version 3 of
/// the form, which is version 2 with the fingerprint after the signer's
/// check. A record without a fingerprint is never hashed under this name,
/// and one with it never under the names above, so a verifier that knows
/// only versions 1 and 2 finds the leaf wrong and does not skip the member.
const LEAF_FORM_FINGERPRINT: &[u8] = b"vcon-server/audit-leaf/3\0";

/// Whether the signature of a signed vCon was checked against the keys
/// the operator trusts when the vCon was stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// A trusted key made a signature of the vCon.
    Verified,
    /// Checking was on and no trusted key made a signature of it.
    Unverified,
}

impl Check {
    /// The word an export holds.
    pub fn as_str(self) -> &'static str {
        match self {
            Check::Verified => "verified",
            Check::Unverified => "unverified",
        }
    }

    /// The check a word of an export names.
    pub fn named(word: &str) -> Option<Check> {
        match word {
            "verified" => Some(Check::Verified),
            "unverified" => Some(Check::Unverified),
            _ => None,
        }
    }
}

/// The signer a signed vCon claims, as the record of its store says: the
/// `kid` and `alg` of the signature's protected header, or else of its
/// `header`, as the vCon wrote them (none gives empty text), and the outcome of
/// the check when checking was on. Never the signature, and never a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
    pub kid: String,
    pub alg: String,
    pub check: Option<Check>,
}

/// The members of a record that exist only when they have a value: the
/// purpose a read named, the signer of the vCon a store accepted, and the
/// fingerprint of the party an erasure erased. A record with none is the
/// record it was before they existed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Detail<'a> {
    pub purpose: Option<&'a str>,
    pub signer: Option<&'a Signer>,
    /// The keyed fingerprint of the party an `erase_party` record erased
    /// (`crate::erasure::Fingerprint`), as the export writes it.
    pub fingerprint: Option<&'a str>,
}

impl Detail<'_> {
    /// The detail of a record that has none.
    pub const NONE: Detail<'static> = Detail {
        purpose: None,
        signer: None,
        fingerprint: None,
    };

    /// Whether the record has no detail.
    pub fn is_none(&self) -> bool {
        self.purpose.is_none() && self.signer.is_none() && self.fingerprint.is_none()
    }
}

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
    /// The purpose and signer, when there are any.
    pub detail: Detail<'a>,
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
/// A record with a [`Detail`] has the form's version 2 for its name, and
/// after `closes` four fields more, as the others are written: `purpose`,
/// the signer's `kid` and `alg` (both absent when there is no signer),
/// and the signer's check, `verified` or `unverified`, absent when
/// checking was off. A record with a fingerprint has the form's version 3
/// for its name, and after those four fields a fifth, the fingerprint.
///
/// # Panics
///
/// When a field is 4 GiB or longer, which no request can make.
pub fn leaf_bytes(log: Log, n: u64, record: &Record<'_>) -> Vec<u8> {
    leaf_input(&[], log, n, record)
}

/// `prefix`, then the bytes of the record at place `n` of `log` (the form
/// [`leaf_bytes`] states), in one allocation of their exact length: a
/// leaf's input is 0x00 and these bytes, so the leaf is hashed without
/// shifting them, and no number is formatted on the heap.
///
/// # Panics
///
/// When a field is 4 GiB or longer, which no request can make.
fn leaf_input(prefix: &[u8], log: Log, n: u64, record: &Record<'_>) -> Vec<u8> {
    let status = record.status.map(Decimal::of_i64);
    let count = Decimal::of_i64(if record.counted { 0 } else { record.count });
    let closes = record.closes.map(Decimal::of_u64);
    let counted: &[u8] = if record.counted { b"1" } else { b"0" };
    let fields = [
        Some(record.at.as_bytes()),
        Some(record.actor.as_bytes()),
        Some(record.action.as_bytes()),
        record.target.map(str::as_bytes),
        record.version.map(str::as_bytes),
        status.as_ref().map(Decimal::as_bytes),
        Some(counted),
        Some(count.as_bytes()),
        closes.as_ref().map(Decimal::as_bytes),
    ];
    // The detail's four fields, only for a record that has a detail: one
    // without it has the bytes it always had. The fingerprint is a fifth,
    // only for a record that has one: one with a purpose or a signer and
    // no fingerprint has the bytes of version 2.
    let detail = record.detail;
    let extra = (!detail.is_none()).then(|| {
        [
            detail.purpose.map(str::as_bytes),
            detail.signer.map(|s| s.kid.as_bytes()),
            detail.signer.map(|s| s.alg.as_bytes()),
            detail
                .signer
                .and_then(|s| s.check)
                .map(|check| check.as_str().as_bytes()),
        ]
    });
    let fingerprint = detail.fingerprint.map(|f| Some(f.as_bytes()));
    let form = match (&extra, &fingerprint) {
        (_, Some(_)) => LEAF_FORM_FINGERPRINT,
        (Some(_), None) => LEAF_FORM_DETAIL,
        (None, None) => LEAF_FORM,
    };
    let fields = fields
        .iter()
        .chain(extra.iter().flatten())
        .chain(fingerprint.iter());
    // The name, the kind (1), the id (16) and n (8); then each field's
    // marker (1), and for a field that is there its length (4) and bytes.
    let length = prefix.len()
        + form.len()
        + 1
        + 16
        + 8
        + fields
            .clone()
            .map(|field| field.map_or(1, |bytes| 1 + 4 + bytes.len()))
            .sum::<usize>();
    let mut out = Vec::with_capacity(length);
    out.extend_from_slice(prefix);
    out.extend_from_slice(form);
    out.push(log.kind());
    out.extend_from_slice(&log.id());
    out.extend_from_slice(&n.to_be_bytes());
    for field in fields {
        match field {
            None => out.push(0),
            Some(bytes) => {
                out.push(1);
                let len = u32::try_from(bytes.len()).expect("an audit field is under 4 GiB");
                out.extend_from_slice(&len.to_be_bytes());
                out.extend_from_slice(bytes);
            }
        }
    }
    out
}

/// A number in decimal, as `to_string` writes it, held on the stack: a
/// leaf's numbers are written without an allocation each. Twenty bytes
/// hold every u64 (20 digits) and every i64 (19 digits and a sign).
#[derive(Debug, Clone, Copy)]
struct Decimal {
    digits: [u8; 20],
    /// Where the number starts: it ends at the end of `digits`.
    start: usize,
}

impl Decimal {
    /// `value` in decimal.
    fn of_u64(mut value: u64) -> Decimal {
        let mut digits = [0; 20];
        let mut start = digits.len();
        loop {
            start -= 1;
            digits[start] = b'0' + u8::try_from(value % 10).expect("a remainder of 10 is a digit");
            value /= 10;
            if value == 0 {
                break;
            }
        }
        Decimal { digits, start }
    }

    /// `value` in decimal, with a `-` before a negative one.
    fn of_i64(value: i64) -> Decimal {
        let mut decimal = Decimal::of_u64(value.unsigned_abs());
        if value < 0 {
            decimal.start -= 1;
            decimal.digits[decimal.start] = b'-';
        }
        decimal
    }

    /// The number's ASCII bytes.
    fn as_bytes(&self) -> &[u8] {
        &self.digits[self.start..]
    }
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
    sha256(&leaf_input(&[0x00], log, n, record))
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
    let mut digest = LegacyDigest::new(log);
    for record in records {
        digest.push(record);
    }
    digest.finish()
}

/// A [`legacy_digest`] made one record at a time, so a log read as a
/// stream is never held whole.
pub struct LegacyDigest {
    log: Log,
    n: u64,
    context: Context,
}

impl fmt::Debug for LegacyDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LegacyDigest")
            .field("log", &self.log)
            .field("n", &self.n)
            .finish_non_exhaustive()
    }
}

impl LegacyDigest {
    /// The digest of no record yet, of `log`.
    pub fn new(log: Log) -> Self {
        let mut context = Context::new(&SHA256);
        context.update(LEGACY_FORM);
        LegacyDigest { log, n: 0, context }
    }

    /// Adds the next record, in the order of their seq.
    pub fn push(&mut self, record: &Record<'_>) {
        self.context.update(&leaf_hash(self.log, self.n, record));
        self.n += 1;
    }

    /// The records added.
    pub fn count(&self) -> u64 {
        self.n
    }

    /// The digest of the records added.
    pub fn finish(self) -> Hash {
        let mut out = [0; 32];
        out.copy_from_slice(self.context.finish().as_ref());
        out
    }
}

#[cfg(test)]
mod tests;
