// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The checkpoint rule over a log held in memory: the fake below runs the
//! statements as a catalog does (the next place, the chain's start before
//! the first record of a log with older records), and each checkpoint it
//! is given is checked by the verifier, so what the rule writes is what an
//! auditor accepts. The catalogs' own tests run the same rule on SQLite and
//! PostgreSQL.

use std::time::Duration;

use time::OffsetDateTime;
use time::macros::datetime;

use super::{CLOSE_LIMIT, Newest, Open, Outcome, Plan, Stored, StoredKey, TreeTx, checkpoint};
use crate::audit::chain::{self, Hash, Log, legacy_digest};
use crate::audit::checkpoint::{Payload, SignatureScheme, Signer};
use crate::audit::lines::{self, Line};
use crate::audit::verify::{Input, Key, Report, Signed, verify};
use crate::audit::{AuditError, rfc3339};
use crate::ids::TenantId;

const LOG: Log = Log::Tenant(TenantId([0x61; 16]));
const START: OffsetDateTime = datetime!(2026-11-27 12:00:00 UTC);
const DEPLOYMENT: [u8; 16] = [0x7d; 16];

/// A log in memory, failing the one statement `fail` names.
#[derive(Default)]
struct Fake {
    rows: Vec<Line>,
    chain: Option<(u64, u64)>,
    keys: Vec<StoredKey>,
    checkpoints: Vec<Stored>,
    fail: Option<&'static str>,
    /// Leaves left out of what `leaves` answers, from the end.
    short: usize,
}

fn failed(what: &str) -> AuditError {
    AuditError::Database(format!("{what} failed"))
}

impl Fake {
    fn check(&self, what: &'static str) -> Result<(), AuditError> {
        if self.fail == Some(what) {
            return Err(failed(what));
        }
        Ok(())
    }

    /// A record from before the tree.
    fn legacy_row(&mut self, action: &str) {
        let seq = i64::try_from(self.rows.len()).expect("small") + 1;
        self.rows.push(line(
            seq,
            None,
            None,
            "2026-11-01T00:00:00Z",
            action,
            false,
            1,
            None,
        ));
    }

    fn plain(&mut self, at: OffsetDateTime) {
        let at = rfc3339(at);
        self.append(&record(&at, "read", false, 1, None))
            .expect("append");
    }

    /// A counted record in the minute that starts at `minute`.
    fn counted(&mut self, minute: OffsetDateTime, count: i64) {
        let at = rfc3339(minute);
        self.append(&record(&at, "auth_failed", true, count, None))
            .expect("append");
    }

    fn of(&self, action: &str) -> Vec<&Line> {
        self.rows.iter().filter(|l| l.action == action).collect()
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "one argument per field of the export line a test writes"
)]
fn line(
    seq: i64,
    n: Option<u64>,
    leaf: Option<Hash>,
    at: &str,
    action: &str,
    counted: bool,
    count: i64,
    closes: Option<u64>,
) -> Line {
    Line {
        seq,
        n,
        leaf,
        at: at.to_owned(),
        actor: String::new(),
        action: action.to_owned(),
        target: None,
        version: None,
        status: None,
        counted,
        count,
        closes,
        purpose: None,
        signer: None,
        fingerprint: None,
    }
}

fn record<'a>(
    at: &'a str,
    action: &'a str,
    counted: bool,
    count: i64,
    closes: Option<u64>,
) -> chain::Record<'a> {
    chain::Record {
        at,
        actor: "",
        action,
        target: None,
        version: None,
        status: None,
        counted,
        count,
        closes,
        detail: chain::Detail::NONE,
    }
}

impl TreeTx for Fake {
    fn is_empty(&mut self) -> Result<bool, AuditError> {
        self.check("is_empty")?;
        Ok(self.rows.is_empty())
    }

    fn chain_start(&mut self) -> Result<Option<(u64, u64)>, AuditError> {
        self.check("chain_start")?;
        Ok(self.chain)
    }

    fn legacy(&mut self, max_seq: u64) -> Result<Vec<Line>, AuditError> {
        self.check("legacy")?;
        Ok(self
            .rows
            .iter()
            .filter(|l| u64::try_from(l.seq).expect("positive") <= max_seq)
            .cloned()
            .collect())
    }

    fn newest_checkpoint(&mut self) -> Result<Option<Stored>, AuditError> {
        self.check("newest_checkpoint")?;
        Ok(self.checkpoints.iter().max_by_key(|c| c.n).cloned())
    }

    fn end(&mut self) -> Result<u64, AuditError> {
        self.check("end")?;
        Ok(self
            .rows
            .iter()
            .filter_map(|l| l.n)
            .max()
            .map_or(0, |n| n + 1))
    }

    fn leaves(&mut self, from: u64) -> Result<Vec<Hash>, AuditError> {
        self.check("leaves")?;
        let mut leaves: Vec<(u64, Hash)> = self
            .rows
            .iter()
            .filter_map(|l| Some((l.n?, l.leaf?)))
            .filter(|(n, _)| *n >= from)
            .collect();
        leaves.sort_by_key(|(n, _)| *n);
        leaves.truncate(leaves.len().saturating_sub(self.short));
        Ok(leaves.into_iter().map(|(_, leaf)| leaf).collect())
    }

    fn open_counts(&mut self, from: u64, until: &str, limit: u32) -> Result<Vec<Open>, AuditError> {
        self.check("open_counts")?;
        let closed: Vec<u64> = self.rows.iter().filter_map(|l| l.closes).collect();
        let mut open: Vec<Open> = self
            .rows
            .iter()
            .filter(|l| l.counted && l.at.as_str() <= until)
            .filter_map(|l| Some((l.n?, l)))
            .filter(|(n, _)| *n >= from && !closed.contains(n))
            .map(|(n, l)| Open {
                n,
                at: l.at.clone(),
                count: l.count,
            })
            .collect();
        open.sort_by_key(|o| o.n);
        open.truncate(usize::try_from(limit).expect("small"));
        Ok(open)
    }

    fn append(&mut self, r: &chain::Record<'_>) -> Result<(), AuditError> {
        self.check("append")?;
        let next_seq = |rows: &Vec<Line>| i64::try_from(rows.len()).expect("small") + 1;
        let n = match self.end()? {
            0 if self.chain.is_none() => {
                let legacy = u64::try_from(self.rows.len()).expect("small");
                let max_seq = self.rows.last().map_or(0, |l| l.seq);
                self.chain = Some((u64::try_from(max_seq).expect("positive"), legacy));
                if legacy == 0 {
                    0
                } else {
                    let count = i64::try_from(legacy).expect("small");
                    let start = record(r.at, "audit_chain_start", false, count, None);
                    let leaf = chain::leaf_hash(LOG, 0, &start);
                    let seq = next_seq(&self.rows);
                    self.rows.push(line(
                        seq,
                        Some(0),
                        Some(leaf),
                        r.at,
                        "audit_chain_start",
                        false,
                        count,
                        None,
                    ));
                    1
                }
            }
            n => n,
        };
        let leaf = chain::leaf_hash(LOG, n, r);
        let seq = next_seq(&self.rows);
        let mut row = line(
            seq,
            Some(n),
            Some(leaf),
            r.at,
            r.action,
            r.counted,
            r.count,
            r.closes,
        );
        row.actor = r.actor.to_owned();
        row.target = r.target.map(str::to_owned);
        row.version = r.version.map(str::to_owned);
        row.status = r.status;
        self.rows.push(row);
        Ok(())
    }

    fn signing_key(&mut self) -> Result<Option<StoredKey>, AuditError> {
        self.check("signing_key")?;
        Ok(self.keys.iter().max_by_key(|k| k.ordinal).cloned())
    }

    fn add_signing_key(&mut self, key: &StoredKey) -> Result<(), AuditError> {
        self.check("add_signing_key")?;
        self.keys.push(key.clone());
        Ok(())
    }

    fn add_checkpoint(&mut self, c: &Stored) -> Result<(), AuditError> {
        self.check("add_checkpoint")?;
        self.checkpoints.push(c.clone());
        Ok(())
    }
}

fn plan(now: OffsetDateTime) -> Plan {
    Plan {
        log: LOG,
        deployment: DEPLOYMENT,
        now,
        close_after: Duration::from_secs(120),
        close_limit: CLOSE_LIMIT,
        open_from: 0,
        scheme: SignatureScheme::Ed25519,
    }
}

/// Seeds 1, 2, 3, ... in the first byte.
fn seeds() -> impl FnMut() -> [u8; 32] {
    let mut next = 0_u8;
    move || {
        next += 1;
        [next; 32]
    }
}

fn run(fake: &mut Fake, now: OffsetDateTime) -> Result<Outcome, AuditError> {
    checkpoint(fake, &plan(now), &mut seeds())
}

fn made(fake: &mut Fake, now: OffsetDateTime) -> Newest {
    match run(fake, now).expect("the checkpoint is made") {
        Outcome::Made(newest) => newest,
        Outcome::Idle(newest) => panic!("a checkpoint was made, not idle with {newest:?}"),
    }
}

fn payload(stored: &Stored) -> Payload {
    Payload::from_bytes(&stored.payload).expect("a stored payload parses")
}

/// The verifier's report on the fake's log and checkpoints.
fn verified(fake: &Fake) -> Report {
    let entries = lines::entries(&fake.rows);
    let legacy = lines::legacy(&fake.rows);
    let signed: Vec<Signed> = fake
        .checkpoints
        .iter()
        .map(|c| Signed {
            payload: payload(c),
            signature: c.signature.clone(),
        })
        .collect();
    let keys: Vec<Key> = fake
        .keys
        .iter()
        .map(|k| Key {
            key_id: k.key_id,
            public: k.public.clone(),
        })
        .collect();
    verify(&Input {
        log: LOG,
        entries: &entries,
        checkpoints: &signed,
        keys: &keys,
        trusted: None,
        witnesses: &[],
        legacy: &legacy,
        from: None,
    })
}

fn secs(n: i64) -> time::Duration {
    time::Duration::seconds(n)
}

// Success.

#[test]
fn a_log_with_records_gets_a_checkpoint_that_verifies() {
    let mut fake = Fake::default();
    for i in 0..5 {
        fake.plain(START + secs(i));
    }
    let newest = made(&mut fake, START + secs(10));
    let report = verified(&fake);
    assert_eq!(report.broken, None, "the checkpoint verifies: {report:?}");
    assert_eq!(report.checkpoints, 1, "one checkpoint: {report:?}");
    assert_eq!(report.unsigned_tail, 0, "every record covered: {report:?}");
    assert_eq!(newest.n, 6, "five records and the key's record: {newest:?}");
}

#[test]
fn the_first_checkpoint_makes_the_signing_key_and_records_it() {
    let mut fake = Fake::default();
    fake.plain(START);
    made(&mut fake, START + secs(1));
    assert_eq!(fake.keys.len(), 1, "one key made");
    let key = &fake.keys[0];
    assert_eq!(key.ordinal, 0, "the first key's ordinal");
    let signer = Signer::from_seed(SignatureScheme::Ed25519, &key.seed);
    assert_eq!(
        key.public,
        signer.public_key(),
        "the stored public key is the seed's"
    );
    assert_eq!(key.key_id, signer.key_id(), "the stored id is the key's");
    let named = fake.of("checkpoint_key");
    assert_eq!(named.len(), 1, "one checkpoint_key record");
    assert_eq!(
        named[0].target.as_deref(),
        Some(chain::hex(&key.key_id).as_str()),
        "the record names the key id in hex"
    );
    assert_eq!(named[0].status, None, "the record answers no request");
}

#[test]
fn the_checkpoint_is_signed_by_the_logs_key() {
    let mut fake = Fake::default();
    fake.plain(START);
    made(&mut fake, START + secs(1));
    let stored = &fake.checkpoints[0];
    let key = &fake.keys[0];
    assert_eq!(stored.key_id, key.key_id, "the checkpoint names the key");
    assert_eq!(
        payload(stored).key_id,
        key.key_id,
        "the payload names the key"
    );
    assert!(
        crate::audit::checkpoint::verify_signature(
            1,
            &key.public,
            &stored.payload,
            &stored.signature
        ),
        "the signature verifies with the public key"
    );
}

#[test]
fn a_second_checkpoint_names_the_first_as_prev() {
    let mut fake = Fake::default();
    fake.plain(START);
    let first = made(&mut fake, START + secs(1));
    fake.plain(START + secs(2));
    made(&mut fake, START + secs(3));
    let second = payload(&fake.checkpoints[1]);
    assert_eq!(second.prev, first.hash, "prev is the first payload's hash");
    assert_eq!(verified(&fake).broken, None, "both verify");
}

#[test]
fn a_second_checkpoint_keeps_the_key() {
    let mut fake = Fake::default();
    fake.plain(START);
    made(&mut fake, START + secs(1));
    fake.plain(START + secs(2));
    made(&mut fake, START + secs(3));
    assert_eq!(fake.keys.len(), 1, "no second key");
    assert_eq!(fake.of("checkpoint_key").len(), 1, "no second key record");
}

#[test]
fn the_newest_key_signs() {
    let mut fake = Fake::default();
    fake.plain(START);
    made(&mut fake, START + secs(1));
    let newer = Signer::from_seed(SignatureScheme::Ed25519, &[0x99; 32]);
    fake.keys.push(StoredKey {
        ordinal: 1,
        key_id: newer.key_id(),
        public: newer.public_key().to_vec(),
        seed: [0x99; 32],
    });
    fake.plain(START + secs(2));
    made(&mut fake, START + secs(3));
    assert_eq!(
        fake.checkpoints[1].key_id,
        newer.key_id(),
        "the key of the largest ordinal signs"
    );
    assert_eq!(
        verified(&fake).broken,
        None,
        "both keys verify their checkpoints"
    );
}

#[test]
fn the_payload_names_the_plan() {
    let mut fake = Fake::default();
    fake.plain(START);
    let now = START + secs(7);
    let newest = made(&mut fake, now);
    let p = payload(&fake.checkpoints[0]);
    assert_eq!(p.log, LOG, "the log");
    assert_eq!(p.deployment, DEPLOYMENT, "the deployment");
    assert_eq!(p.at, rfc3339(now), "the time");
    assert_eq!(p.prev, [0; 32], "no checkpoint before it");
    assert_eq!(p.n, newest.n, "the records covered");
    assert_eq!(p.hash(), newest.hash, "the outcome's hash is the payload's");
    assert_eq!(fake.checkpoints[0].at, rfc3339(now), "the stored time");
}

#[test]
fn the_checkpoint_covers_every_record_before_it() {
    let mut fake = Fake::default();
    for i in 0..9 {
        fake.plain(START + secs(i));
    }
    let newest = made(&mut fake, START + secs(20));
    let leaves: Vec<Hash> = fake.rows.iter().filter_map(|l| l.leaf).collect();
    assert_eq!(newest.n, 10, "nine records and the key's record");
    assert_eq!(
        payload(&fake.checkpoints[0]).root,
        chain::tree_hash(&leaves),
        "the root is the tree's root"
    );
    assert_eq!(
        fake.checkpoints[0].frontier.n(),
        10,
        "the frontier holds every leaf"
    );
}

#[test]
fn checkpoints_between_each_record_each_verify() {
    let mut fake = Fake::default();
    for i in 0..33 {
        fake.plain(START + secs(i));
        made(&mut fake, START + secs(i));
        let report = verified(&fake);
        assert_eq!(report.broken, None, "after record {i}: {report:?}");
        assert_eq!(report.unsigned_tail, 0, "after record {i}: {report:?}");
    }
    assert_eq!(fake.checkpoints.len(), 33, "one checkpoint each");
}

#[test]
fn a_due_counted_record_is_closed_with_its_count() {
    let mut fake = Fake::default();
    fake.counted(START, 41);
    made(&mut fake, START + secs(60 + 120));
    let closes = fake.of("count_closed");
    assert_eq!(closes.len(), 1, "one close");
    assert_eq!(closes[0].closes, Some(0), "it closes place 0");
    assert_eq!(closes[0].count, 41, "it holds the count");
    assert_eq!(
        closes[0].at,
        rfc3339(START + secs(180)),
        "at the checkpoint's time"
    );
    let report = verified(&fake);
    assert_eq!(report.broken, None, "the closed count verifies: {report:?}");
    assert_eq!(report.open_counts, 0, "nothing open: {report:?}");
}

#[test]
fn the_close_is_inside_the_checkpoint() {
    let mut fake = Fake::default();
    fake.counted(START, 3);
    let newest = made(&mut fake, START + secs(300));
    let close = fake.of("count_closed")[0].n.expect("a place");
    assert!(
        close < newest.n,
        "the close at {close} is covered by {newest:?}"
    );
}

#[test]
fn several_due_records_are_closed_oldest_first() {
    let mut fake = Fake::default();
    fake.counted(START, 1);
    fake.counted(START + secs(60), 2);
    fake.counted(START + secs(120), 3);
    made(&mut fake, START + secs(3600));
    let closed: Vec<(Option<u64>, i64)> = fake
        .of("count_closed")
        .iter()
        .map(|l| (l.closes, l.count))
        .collect();
    assert_eq!(
        closed,
        vec![(Some(0), 1), (Some(1), 2), (Some(2), 3)],
        "in place order"
    );
}

#[test]
fn the_first_checkpoint_of_an_upgraded_log_holds_its_legacy_digest() {
    let mut fake = Fake::default();
    for action in ["create", "read", "purge"] {
        fake.legacy_row(action);
    }
    fake.plain(START);
    made(&mut fake, START + secs(1));
    let p = payload(&fake.checkpoints[0]);
    let legacy = lines::legacy(&fake.rows);
    assert_eq!(p.legacy_count, 3, "three records before the tree");
    assert_eq!(p.legacy_max_seq, 3, "the last of them");
    assert_eq!(p.legacy_digest, legacy_digest(LOG, &legacy), "their digest");
    let report = verified(&fake);
    assert_eq!(report.broken, None, "the legacy records verify: {report:?}");
    assert_eq!(report.legacy, 3, "{report:?}");
}

#[test]
fn a_later_checkpoint_carries_the_same_legacy_fields() {
    let mut fake = Fake::default();
    fake.legacy_row("create");
    fake.legacy_row("read");
    fake.plain(START);
    made(&mut fake, START + secs(1));
    fake.plain(START + secs(2));
    // A later checkpoint does not read the records before the tree again.
    fake.fail = Some("legacy");
    made(&mut fake, START + secs(3));
    let (first, second) = (payload(&fake.checkpoints[0]), payload(&fake.checkpoints[1]));
    assert_eq!(
        (
            second.legacy_max_seq,
            second.legacy_count,
            second.legacy_digest
        ),
        (
            first.legacy_max_seq,
            first.legacy_count,
            first.legacy_digest
        ),
        "copied from the checkpoint before"
    );
}

#[test]
fn only_a_due_close_still_makes_a_checkpoint() {
    let mut fake = Fake::default();
    fake.counted(START, 5);
    made(&mut fake, START + secs(10));
    let before = fake.checkpoints.len();
    let newest = made(&mut fake, START + secs(600));
    assert_eq!(fake.checkpoints.len(), before + 1, "a second checkpoint");
    assert_eq!(fake.of("count_closed").len(), 1, "for the close");
    assert_eq!(verified(&fake).broken, None, "it verifies at {newest:?}");
}

// Failure.

fn fails_writing_nothing(what: &'static str, fake: &mut Fake, now: OffsetDateTime) {
    fake.fail = Some(what);
    let checkpoints = fake.checkpoints.len();
    let got = run(fake, now);
    match got {
        Err(AuditError::Database(why)) => assert_eq!(why, format!("{what} failed"), "{what}"),
        other => panic!("{what}: the failure is answered, not {other:?}"),
    }
    assert_eq!(
        fake.checkpoints.len(),
        checkpoints,
        "{what}: no checkpoint stored"
    );
}

fn busy() -> Fake {
    let mut fake = Fake::default();
    fake.plain(START);
    fake.counted(START, 2);
    fake
}

#[test]
fn a_failed_read_of_the_newest_checkpoint_fails_it() {
    fails_writing_nothing("newest_checkpoint", &mut busy(), START + secs(600));
}

#[test]
fn a_failed_read_of_the_open_counts_fails_it() {
    fails_writing_nothing("open_counts", &mut busy(), START + secs(600));
}

#[test]
fn a_failed_read_of_the_end_fails_it() {
    fails_writing_nothing("end", &mut busy(), START + secs(600));
}

#[test]
fn a_failed_read_of_the_leaves_fails_it() {
    fails_writing_nothing("leaves", &mut busy(), START + secs(600));
}

#[test]
fn a_failed_read_of_the_key_fails_it() {
    fails_writing_nothing("signing_key", &mut busy(), START + secs(600));
}

#[test]
fn a_failed_write_of_the_key_fails_it() {
    fails_writing_nothing("add_signing_key", &mut busy(), START + secs(600));
}

#[test]
fn a_failed_append_fails_it() {
    fails_writing_nothing("append", &mut busy(), START + secs(600));
}

#[test]
fn a_failed_write_of_the_checkpoint_is_answered() {
    let mut fake = busy();
    fake.fail = Some("add_checkpoint");
    assert!(
        matches!(
            run(&mut fake, START + secs(600)),
            Err(AuditError::Database(_))
        ),
        "the failure is answered"
    );
}

#[test]
fn a_failed_read_of_the_chain_start_fails_the_first_checkpoint() {
    let mut fake = Fake::default();
    fake.legacy_row("read");
    fails_writing_nothing("chain_start", &mut fake, START + secs(1));
}

#[test]
fn a_failed_read_of_the_legacy_records_fails_the_first_checkpoint() {
    let mut fake = Fake::default();
    fake.legacy_row("read");
    fake.plain(START);
    fails_writing_nothing("legacy", &mut fake, START + secs(1));
}

#[test]
fn a_failed_read_of_whether_the_log_is_empty_fails_it() {
    fails_writing_nothing("is_empty", &mut Fake::default(), START);
}

#[test]
fn leaves_missing_from_the_tree_are_refused() {
    let mut fake = busy();
    fake.short = 1;
    let got = run(&mut fake, START + secs(5));
    assert!(
        matches!(&got, Err(AuditError::Database(why)) if why.contains("leaves")),
        "a tree with a missing leaf is not signed: {got:?}"
    );
    assert!(fake.checkpoints.is_empty(), "no checkpoint stored");
}

#[test]
fn a_newest_checkpoint_that_does_not_parse_is_refused() {
    let mut fake = busy();
    made(&mut fake, START + secs(5));
    fake.checkpoints[0].payload.truncate(10);
    fake.plain(START + secs(6));
    let got = run(&mut fake, START + secs(7));
    assert!(
        matches!(got, Err(AuditError::Database(_))),
        "refused: {got:?}"
    );
    assert_eq!(fake.checkpoints.len(), 1, "no second checkpoint");
}

#[test]
fn a_newest_checkpoint_beyond_the_log_is_refused() {
    let mut fake = busy();
    made(&mut fake, START + secs(5));
    // The log lost its last records, or the checkpoint is of another copy.
    let kept = fake.rows.len() - 2;
    fake.rows.truncate(kept);
    fake.counted(START + secs(60), 1);
    let got = run(&mut fake, START + secs(600));
    assert!(
        matches!(got, Err(AuditError::Database(_))),
        "refused: {got:?}"
    );
    assert_eq!(fake.checkpoints.len(), 1, "no second checkpoint");
}

// Edge.

#[test]
fn an_empty_log_is_idle_and_writes_nothing() {
    let mut fake = Fake::default();
    assert_eq!(
        run(&mut fake, START).expect("idle"),
        Outcome::Idle(None),
        "idle"
    );
    assert!(fake.rows.is_empty(), "no record");
    assert!(fake.keys.is_empty(), "no key");
    assert!(fake.checkpoints.is_empty(), "no checkpoint");
}

#[test]
fn a_log_with_nothing_new_is_idle_and_answers_its_newest() {
    let mut fake = busy();
    let newest = made(&mut fake, START + secs(5));
    let rows = fake.rows.len();
    assert_eq!(
        run(&mut fake, START + secs(6)).expect("idle"),
        Outcome::Idle(Some(newest)),
        "idle, with the newest"
    );
    assert_eq!(fake.rows.len(), rows, "no record");
    assert_eq!(fake.checkpoints.len(), 1, "no checkpoint");
}

#[test]
fn an_open_count_not_yet_due_leaves_the_log_idle() {
    let mut fake = busy();
    made(&mut fake, START + secs(5));
    // Due at START + 60 s (its minute's end) + 120 s.
    assert!(
        matches!(
            run(&mut fake, START + secs(179)).expect("idle"),
            Outcome::Idle(Some(_))
        ),
        "one second before due: idle"
    );
    assert!(fake.of("count_closed").is_empty(), "not closed");
}

#[test]
fn a_count_is_closed_the_moment_it_is_due() {
    let mut fake = busy();
    made(&mut fake, START + secs(5));
    assert!(
        matches!(
            run(&mut fake, START + secs(180)).expect("made"),
            Outcome::Made(_)
        ),
        "at its due time: made"
    );
    assert_eq!(fake.of("count_closed").len(), 1, "closed");
}

#[test]
fn a_count_in_the_minute_of_the_checkpoint_stays_open() {
    let mut fake = Fake::default();
    fake.counted(START, 4);
    made(&mut fake, START + secs(30));
    assert!(
        fake.of("count_closed").is_empty(),
        "its minute has not ended"
    );
    assert_eq!(verified(&fake).open_counts, 1, "reported open");
}

#[test]
fn more_than_the_limit_due_closes_the_oldest_first_and_the_rest_next() {
    let mut fake = Fake::default();
    for i in 0..5 {
        fake.counted(START + secs(60 * i), i + 1);
    }
    let mut small = plan(START + secs(3600));
    small.close_limit = 2;
    checkpoint(&mut fake, &small, &mut seeds()).expect("first");
    let closed = |fake: &Fake| -> Vec<Option<u64>> {
        fake.of("count_closed").iter().map(|l| l.closes).collect()
    };
    assert_eq!(closed(&fake), vec![Some(0), Some(1)], "the two oldest");
    checkpoint(&mut fake, &small, &mut seeds()).expect("second");
    assert_eq!(
        closed(&fake),
        vec![Some(0), Some(1), Some(2), Some(3)],
        "the next two"
    );
    assert_eq!(verified(&fake).broken, None, "verifies");
}

#[test]
fn a_log_of_only_older_records_starts_its_tree_at_the_checkpoint() {
    let mut fake = Fake::default();
    fake.legacy_row("create");
    fake.legacy_row("read");
    let newest = made(&mut fake, START);
    assert_eq!(fake.chain, Some((2, 2)), "the tree started");
    assert_eq!(
        fake.of("audit_chain_start").len(),
        1,
        "with its start record"
    );
    assert_eq!(newest.n, 2, "the start and the key's record");
    let report = verified(&fake);
    assert_eq!(report.broken, None, "{report:?}");
    assert_eq!(report.legacy, 2, "{report:?}");
}

#[test]
fn a_log_with_no_older_records_has_a_zero_digest() {
    let mut fake = Fake::default();
    fake.plain(START);
    made(&mut fake, START + secs(1));
    let p = payload(&fake.checkpoints[0]);
    assert_eq!(
        (p.legacy_max_seq, p.legacy_count, p.legacy_digest),
        (0, 0, [0; 32]),
        "nothing before the tree"
    );
}

#[test]
fn a_closed_count_is_not_closed_again() {
    let mut fake = Fake::default();
    fake.counted(START, 9);
    made(&mut fake, START + secs(600));
    fake.plain(START + secs(601));
    made(&mut fake, START + secs(1200));
    assert_eq!(fake.of("count_closed").len(), 1, "one close only");
}

#[test]
fn the_key_is_made_once_from_one_seed() {
    let mut fake = busy();
    let mut asked = 0;
    let mut seed = || {
        asked += 1;
        [0x42; 32]
    };
    checkpoint(&mut fake, &plan(START + secs(5)), &mut seed).expect("made");
    fake.plain(START + secs(6));
    checkpoint(&mut fake, &plan(START + secs(7)), &mut seed).expect("made");
    assert_eq!(asked, 1, "one seed asked for");
    assert_eq!(fake.keys[0].seed, [0x42; 32], "the seed given is kept");
}

#[test]
fn an_idle_log_asks_for_no_seed() {
    let mut fake = Fake::default();
    let mut asked = 0;
    let mut seed = || {
        asked += 1;
        [0; 32]
    };
    checkpoint(&mut fake, &plan(START), &mut seed).expect("idle");
    assert_eq!(asked, 0, "no seed");
}

#[test]
fn an_admin_log_is_checkpointed_as_its_own_log() {
    let mut fake = Fake::default();
    fake.plain(START);
    let mut admin = plan(START + secs(1));
    admin.log = Log::Admin;
    checkpoint(&mut fake, &admin, &mut seeds()).expect("made");
    assert_eq!(
        payload(&fake.checkpoints[0]).log,
        Log::Admin,
        "the payload names the admin log"
    );
}

/// A log whose checkpoints are to be signed with another scheme gets a new
/// key, once, and what the old one signed still verifies.
#[test]
fn a_change_of_scheme_makes_a_new_key_and_the_whole_log_verifies() {
    let mut fake = Fake::default();
    let mut seeds = seeds();
    let schemes = [
        SignatureScheme::Ed25519,
        SignatureScheme::MlDsa65,
        SignatureScheme::MlDsa65,
        SignatureScheme::Ed25519,
    ];
    for (at, scheme) in (0..).zip(schemes) {
        fake.plain(START + secs(2 * at));
        let plan = Plan {
            scheme,
            ..plan(START + secs(2 * at + 1))
        };
        let outcome = checkpoint(&mut fake, &plan, &mut seeds).expect("a checkpoint");
        assert!(matches!(outcome, Outcome::Made(_)), "{scheme:?}: made");
        let last = fake.checkpoints.last().expect("one");
        assert_eq!(payload(last).alg, scheme.byte(), "it names its scheme");
        assert_eq!(
            last.signature.len(),
            scheme.signature_len(),
            "and is signed with it"
        );
    }
    let keys: Vec<_> = fake
        .keys
        .iter()
        .map(|key| (key.ordinal, SignatureScheme::of_public(&key.public)))
        .collect();
    assert_eq!(
        keys,
        [
            (0, Some(SignatureScheme::Ed25519)),
            (1, Some(SignatureScheme::MlDsa65)),
            (2, Some(SignatureScheme::Ed25519)),
        ],
        "a key for each change"
    );
    assert_eq!(
        fake.of("checkpoint_key").len(),
        3,
        "each named by a record of the log"
    );
    assert_eq!(verified(&fake).broken, None, "the whole log");
}
