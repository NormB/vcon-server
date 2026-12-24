// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Checks an audit log against its leaves and signed checkpoints, and
//! names the first record that breaks it.
//!
//! The input is the log as an export holds it, so the same check runs on
//! a live catalog and on a file. A record after the last checkpoint is
//! reported as the unsigned tail: nothing outside the log yet vouches
//! for it.

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::chain::{Frontier, Hash, LegacyDigest, Log, Record, leaf_hash};
use super::checkpoint::{Payload, SignatureScheme, key_id, verify_signature};

/// A record of the chain with its place, seq and stored leaf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry<'a> {
    pub n: u64,
    pub seq: i64,
    pub leaf: Hash,
    pub record: Record<'a>,
}

/// A checkpoint and its signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signed {
    pub payload: Payload,
    pub signature: Vec<u8>,
}

/// A root at n held outside the log: a line the server printed, an
/// anchor file, an auditor's copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Witness {
    pub n: u64,
    pub root: Hash,
}

/// A public key the log published, by its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub key_id: [u8; 16],
    /// Its length says its scheme.
    pub public: Vec<u8>,
}

/// Where a check that does not start at the first record starts: after a
/// checkpoint already trusted, with its frontier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub frontier: Frontier,
    /// The hash of that checkpoint's payload.
    pub prev: Hash,
}

/// The kinds of break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakKind {
    /// A record's fields do not give its stored leaf.
    Leaf,
    /// A place is missing or repeated.
    Gap,
    /// A seq does not rise with the place.
    Order,
    /// A checkpoint's root is not the root of the records at its n.
    Root,
    /// A checkpoint does not name the checkpoint before it.
    Prev,
    /// A checkpoint's signature does not verify.
    Signature,
    /// A checkpoint is signed by a key not published or not trusted, by one
    /// listed under an id not its own, or by one published before the key of
    /// the checkpoint before it.
    UntrustedKey,
    /// A checkpoint is of another log.
    WrongLog,
    /// A checkpoint covers records the log does not hold.
    Truncated,
    /// A witness covers records the log does not hold.
    WitnessAhead,
    /// A witness's root is not the log's root at its n.
    WitnessDiffers,
    /// A counted record's count is not the count its close holds.
    Count,
    /// The records before the chain are not the ones the checkpoints hold.
    Legacy,
}

impl BreakKind {
    /// The kind's name in `audit verify`'s output.
    pub fn as_str(self) -> &'static str {
        match self {
            BreakKind::Leaf => "leaf",
            BreakKind::Gap => "gap",
            BreakKind::Order => "order",
            BreakKind::Root => "root",
            BreakKind::Prev => "prev",
            BreakKind::Signature => "signature",
            BreakKind::UntrustedKey => "untrusted-key",
            BreakKind::WrongLog => "wrong-log",
            BreakKind::Truncated => "truncated",
            BreakKind::WitnessAhead => "witness-ahead",
            BreakKind::WitnessDiffers => "witness-differs",
            BreakKind::Count => "count",
            BreakKind::Legacy => "legacy",
        }
    }
}

/// The first break: its kind, the place it is at, and that record's seq
/// when the log holds one there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Break {
    pub kind: BreakKind,
    pub n: u64,
    pub seq: Option<i64>,
}

/// What is odd but not a break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning {
    /// The record's time is more than five minutes before the time of
    /// the record before it: the clocks of two servers differ.
    ClockBack { n: u64 },
}

/// The key that signed a checkpoint, and its algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignedBy {
    pub key_id: [u8; 16],
    pub scheme: SignatureScheme,
}

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    /// The chain's records checked.
    pub records: u64,
    /// The checkpoints that verified.
    pub checkpoints: u64,
    /// The records the last verified checkpoint covers.
    pub verified_to: u64,
    /// Who signed that checkpoint; None when none verified. Its signature
    /// covers every record before it, so this key vouches for them all.
    pub signed_by: Option<SignedBy>,
    /// The records after it.
    pub unsigned_tail: u64,
    /// Counted records not yet closed.
    pub open_counts: u64,
    /// The records before the chain.
    pub legacy: u64,
    pub warnings: Vec<Warning>,
    pub broken: Option<Break>,
}

/// What a check reads besides the log's records.
#[derive(Debug, Clone, Copy)]
pub struct Setup<'a> {
    pub log: Log,
    pub checkpoints: &'a [Signed],
    /// The published keys, oldest first, as the log lists them.
    pub keys: &'a [Key],
    /// When given, only these public keys may sign.
    pub trusted: Option<&'a [Vec<u8>]>,
    pub witnesses: &'a [Witness],
    pub from: Option<&'a Start>,
}

/// What to check: a log held whole.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    pub log: Log,
    /// The chain's records, in the order the log holds them.
    pub entries: &'a [Entry<'a>],
    pub checkpoints: &'a [Signed],
    /// The published keys, oldest first, as the log lists them.
    pub keys: &'a [Key],
    /// When given, only these public keys may sign.
    pub trusted: Option<&'a [Vec<u8>]>,
    pub witnesses: &'a [Witness],
    /// The records before the chain, in seq order.
    pub legacy: &'a [Record<'a>],
    pub from: Option<&'a Start>,
}

/// How far a record's time may be before the one before it without a
/// warning.
pub const CLOCK_BACK: time::Duration = time::Duration::minutes(5);

/// Checks `input`, in the order of the log: each record's place, leaf,
/// seq and close, then each checkpoint and witness at the place it
/// covers, then what lies past the log's end. The check stops at the
/// first break.
pub fn verify(input: &Input<'_>) -> Report {
    let mut check = Verifier::new(Setup {
        log: input.log,
        checkpoints: input.checkpoints,
        keys: input.keys,
        trusted: input.trusted,
        witnesses: input.witnesses,
        from: input.from,
    });
    for record in input.legacy {
        check.legacy(record);
    }
    for entry in input.entries {
        if check.is_broken() {
            break;
        }
        check.entry(entry);
    }
    check.finish()
}

/// A check of a log read one record at a time, oldest first, as
/// [`verify`] checks a log held whole: the records from before the chain
/// first, then the chain's. Nothing of a record is kept but what the
/// checks after it need, so a log of any length is checked in little
/// memory.
#[derive(Debug)]
pub struct Verifier<'a> {
    setup: Setup<'a>,
    frontier: Frontier,
    prev: Hash,
    checkpoints: Vec<&'a Signed>,
    next_checkpoint: usize,
    /// The place among the published keys of the one that signed the last
    /// verified checkpoint.
    signer: usize,
    witnesses: Vec<Witness>,
    next_witness: usize,
    /// Whether the checkpoints and witnesses at the start were checked:
    /// at the first record of the chain, or at the end of a log with none.
    started: bool,
    /// The counted records seen, by place: their count, and whether a
    /// close was seen.
    counts: std::collections::BTreeMap<u64, (i64, bool)>,
    last_seq: Option<i64>,
    last_at: Option<OffsetDateTime>,
    /// The records before the chain, hashed as they come.
    legacy: Option<LegacyDigest>,
    legacy_count: u64,
    /// The digest of the records before the chain, once a checkpoint
    /// needed it.
    legacy_digest: Option<Hash>,
    report: Report,
}

impl<'a> Verifier<'a> {
    /// A check of `setup.log` that has read no record yet.
    pub fn new(setup: Setup<'a>) -> Self {
        let (frontier, prev) = match setup.from {
            Some(start) => (start.frontier.clone(), start.prev),
            None => (Frontier::new(), [0; 32]),
        };
        let start = frontier.n();
        // From a start, the checkpoint there is the one already trusted;
        // from the first record, a checkpoint of no records is checked.
        let after_start = |n: u64| {
            if setup.from.is_some() {
                n > start
            } else {
                n >= start
            }
        };
        let mut checkpoints: Vec<&Signed> = setup
            .checkpoints
            .iter()
            .filter(|c| after_start(c.payload.n))
            .collect();
        checkpoints.sort_by_key(|c| c.payload.n);
        checkpoints.dedup_by(|a, b| a == b);
        let mut witnesses: Vec<Witness> = setup
            .witnesses
            .iter()
            .filter(|w| w.n >= start)
            .copied()
            .collect();
        witnesses.sort_by_key(|w| w.n);
        Verifier {
            setup,
            prev,
            checkpoints,
            next_checkpoint: 0,
            signer: 0,
            witnesses,
            next_witness: 0,
            started: false,
            counts: std::collections::BTreeMap::new(),
            last_seq: None,
            last_at: None,
            legacy: Some(LegacyDigest::new(setup.log)),
            legacy_count: 0,
            legacy_digest: None,
            report: Report {
                verified_to: start,
                ..Report::default()
            },
            frontier,
        }
    }

    /// Whether a break was found: what is read after it is not checked.
    pub fn is_broken(&self) -> bool {
        self.report.broken.is_some()
    }

    /// Reads a record from before the chain. Each comes before the
    /// chain's first record, as a log holds them; one after it breaks as
    /// [`BreakKind::Legacy`].
    pub fn legacy(&mut self, record: &Record<'_>) {
        if self.is_broken() {
            return;
        }
        match (&mut self.legacy, self.started) {
            (Some(digest), false) => {
                digest.push(record);
                self.legacy_count += 1;
            }
            _ => {
                let n = self.frontier.n();
                self.broke(BreakKind::Legacy, n, None);
            }
        }
    }

    /// Reads the chain's next record and checks it, and every checkpoint
    /// and witness at the place it reaches.
    pub fn entry(&mut self, entry: &Entry<'_>) {
        if self.is_broken() || self.start().is_err() {
            return;
        }
        if self.record(entry).is_ok() {
            let _ = self.at_place();
        }
    }

    /// The report, once every record was read: a checkpoint or witness
    /// past the log's end breaks it.
    pub fn finish(mut self) -> Report {
        if !self.is_broken() && self.start().is_ok() {
            let end = self.frontier.n();
            if let Some(c) = self.checkpoints.get(self.next_checkpoint) {
                let n = c.payload.n;
                self.broke(BreakKind::Truncated, n, None);
            } else if let Some(w) = self.witnesses.get(self.next_witness) {
                let n = w.n;
                debug_assert!(
                    n > end,
                    "a witness at or before the end was checked at its place"
                );
                self.broke(BreakKind::WitnessAhead, n, None);
            }
        }
        self.report.legacy = self.legacy_count;
        self.report.open_counts = self.counts.values().filter(|(_, closed)| !closed).count() as u64;
        self.report.unsigned_tail = self.frontier.n() - self.report.verified_to;
        self.report
    }

    /// Checks, once, what lies at the start: every record from before
    /// the chain has been read by then.
    fn start(&mut self) -> Result<(), ()> {
        if self.started {
            return Ok(());
        }
        self.started = true;
        self.at_place()
    }

    fn broke(&mut self, kind: BreakKind, n: u64, seq: Option<i64>) {
        self.report.broken = Some(Break { kind, n, seq });
    }

    /// Checks one record, and adds its leaf.
    fn record(&mut self, entry: &Entry<'_>) -> Result<(), ()> {
        let expected = self.frontier.n();
        let seq = Some(entry.seq);
        if entry.n != expected {
            self.broke(BreakKind::Gap, expected, seq);
            return Err(());
        }
        if leaf_hash(self.setup.log, entry.n, &entry.record) != entry.leaf {
            self.broke(BreakKind::Leaf, entry.n, seq);
            return Err(());
        }
        if self.last_seq.is_some_and(|last| entry.seq <= last) {
            self.broke(BreakKind::Order, entry.n, seq);
            return Err(());
        }
        self.last_seq = seq;
        if let Ok(at) = OffsetDateTime::parse(entry.record.at, &Rfc3339) {
            if self.last_at.is_some_and(|last| last - at > CLOCK_BACK) {
                self.report.warnings.push(Warning::ClockBack { n: entry.n });
            }
            self.last_at = Some(at);
        }
        if entry.record.counted {
            self.counts.insert(entry.n, (entry.record.count, false));
        }
        if let Some(of) = entry.record.closes {
            // A record before the check's start is not seen, so its close
            // cannot be checked here.
            let start = self.setup.from.map_or(0, |s| s.frontier.n());
            if of >= start {
                match self.counts.get_mut(&of) {
                    Some((count, closed)) if *count == entry.record.count && !*closed => {
                        *closed = true;
                    }
                    _ => {
                        self.broke(BreakKind::Count, of, None);
                        return Err(());
                    }
                }
            }
        }
        self.frontier.push(entry.leaf);
        self.report.records += 1;
        Ok(())
    }

    /// Checks every checkpoint and witness at the place the check has
    /// reached.
    fn at_place(&mut self) -> Result<(), ()> {
        let n = self.frontier.n();
        while let Some(&signed) = self.checkpoints.get(self.next_checkpoint) {
            if signed.payload.n != n {
                break;
            }
            self.checkpoint(signed)?;
            self.next_checkpoint += 1;
        }
        while let Some(witness) = self.witnesses.get(self.next_witness).copied() {
            if witness.n != n {
                break;
            }
            if witness.root != self.frontier.root() {
                self.broke(BreakKind::WitnessDiffers, n, None);
                return Err(());
            }
            self.next_witness += 1;
        }
        Ok(())
    }

    fn checkpoint(&mut self, signed: &Signed) -> Result<(), ()> {
        let p = &signed.payload;
        let signer = if p.log != self.setup.log {
            Err(BreakKind::WrongLog)
        } else if p.root != self.frontier.root() {
            Err(BreakKind::Root)
        } else if p.prev != self.prev {
            Err(BreakKind::Prev)
        } else {
            self.signature(signed)
        };
        let (signer, signed_by) = match signer {
            Ok(found) => found,
            Err(kind) => {
                self.broke(kind, p.n, None);
                return Err(());
            }
        };
        if !self.legacy_holds(p) {
            self.broke(BreakKind::Legacy, 0, None);
            return Err(());
        }
        self.prev = p.hash();
        self.signer = signer;
        self.report.signed_by = Some(signed_by);
        self.report.checkpoints += 1;
        self.report.verified_to = p.n;
        Ok(())
    }

    /// The key that signed the checkpoint, with its place among the
    /// published ones, or the signature's break.
    ///
    /// A log signs with its newest key, so a key's checkpoints end where the
    /// next key's begin. An older key that signs again is refused: whoever
    /// forged the algorithm it is of could otherwise go on with it after the
    /// log changed to another.
    fn signature(&self, signed: &Signed) -> Result<(usize, SignedBy), BreakKind> {
        let p = &signed.payload;
        let (place, key) = self
            .setup
            .keys
            .iter()
            .enumerate()
            .find(|(_, k)| k.key_id == p.key_id)
            .ok_or(BreakKind::UntrustedKey)?;
        // The report names the key by its id, so the id must be the key's own:
        // a list could give the id of the real key to another one.
        if key_id(&key.public) != key.key_id {
            return Err(BreakKind::UntrustedKey);
        }
        if place < self.signer {
            return Err(BreakKind::UntrustedKey);
        }
        if self
            .setup
            .trusted
            .is_some_and(|trusted| !trusted.contains(&key.public))
        {
            return Err(BreakKind::UntrustedKey);
        }
        if !verify_signature(p.alg, &key.public, &p.to_bytes(), &signed.signature) {
            return Err(BreakKind::Signature);
        }
        let scheme = SignatureScheme::of_public(&key.public).ok_or(BreakKind::Signature)?;
        let signed_by = SignedBy {
            key_id: key.key_id,
            scheme,
        };
        Ok((place, signed_by))
    }

    /// Whether the checkpoint's legacy fields are those of the records
    /// before the chain. Each checkpoint carries the same fields, so the
    /// digest is made once.
    fn legacy_holds(&mut self, p: &Payload) -> bool {
        if p.legacy_count != self.legacy_count {
            return false;
        }
        let digest = match (self.legacy_digest, self.legacy.take()) {
            (Some(digest), _) => digest,
            (None, digest) => {
                let made = match digest {
                    Some(digest) if digest.count() > 0 => digest.finish(),
                    _ => [0; 32],
                };
                self.legacy_digest = Some(made);
                made
            }
        };
        p.legacy_digest == digest
    }
}

#[cfg(test)]
mod tests;
