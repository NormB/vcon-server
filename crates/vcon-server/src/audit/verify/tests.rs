// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The verifier over logs held in memory: every kind of tamper an
//! attacker with the rows can make, made here on the entries directly,
//! and the logs that must pass. The catalogs' own tests make the same
//! changes in SQLite and PostgreSQL.

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use time::macros::datetime;

use super::{Break, BreakKind, Entry, Input, Key, Report, Signed, Start, Warning, Witness, verify};
use crate::audit::chain::{Detail, Frontier, Hash, Log, Record, leaf_hash, legacy_digest};
use crate::audit::checkpoint::{Payload, SignatureScheme, Signer};
use crate::ids::TenantId;

const LOG: Log = Log::Tenant(TenantId([0x44; 16]));
const START: OffsetDateTime = datetime!(2026-10-23 12:00:00 UTC);

/// `text` as a `&'static str`, which a record of the chain borrows for its
/// fields. Each distinct text is kept once for the whole test run, in
/// `TEXTS`, so the memory stays reachable from a static: LeakSanitizer
/// reports only memory nothing points to, and CI's AddressSanitizer job
/// failed on the bare `Box::leak` of every call this replaces.
fn leak(text: String) -> &'static str {
    static TEXTS: std::sync::Mutex<std::collections::BTreeSet<&'static str>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut texts = TEXTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(kept) = texts.get(text.as_str()) {
        return kept;
    }
    let kept: &'static str = Box::leak(text.into_boxed_str());
    texts.insert(kept);
    kept
}

#[test]
fn a_text_kept_twice_is_the_same_text() {
    let first = leak("urn:uuid:kept".to_owned());
    let second = leak("urn:uuid:kept".to_owned());
    assert_eq!(first, second, "the same text");
    assert!(std::ptr::eq(first, second), "kept once, not a second copy");
}

/// The time `seconds` after the start, as a record holds it.
fn at(seconds: i64) -> &'static str {
    leak(
        (START + time::Duration::seconds(seconds))
            .format(&Rfc3339)
            .expect("formats"),
    )
}

/// The read at place `i`, a second after the one before it.
fn read(i: u64) -> Record<'static> {
    Record {
        at: at(i as i64),
        actor: "cli",
        action: "read",
        target: Some(leak(format!("urn:uuid:{i:032x}"))),
        version: None,
        status: Some(200),
        counted: false,
        count: 1,
        closes: None,
        detail: Detail::NONE,
    }
}

fn counted(i: u64, count: i64) -> Record<'static> {
    Record {
        actor: "anonymous",
        action: "auth_failed",
        target: None,
        status: Some(401),
        counted: true,
        count,
        ..read(i)
    }
}

fn close(i: u64, of: u64, count: i64) -> Record<'static> {
    Record {
        actor: "server",
        action: "count_closed",
        target: None,
        status: None,
        count,
        closes: Some(of),
        ..read(i)
    }
}

/// The chain of `records` as the server writes it: places from 0, seq
/// rising by two, each leaf of its record.
fn chain(records: &[Record<'static>]) -> Vec<Entry<'static>> {
    (0_u64..)
        .zip(records)
        .map(|(n, record)| Entry {
            n,
            seq: 2 * n as i64 + 1,
            leaf: leaf_hash(LOG, n, record),
            record: *record,
        })
        .collect()
}

fn reads(count: u64) -> Vec<Record<'static>> {
    (0..count).map(read).collect()
}

fn signer() -> Signer {
    Signer::from_seed(SignatureScheme::Ed25519, &[0x5a; 32])
}

fn keys(signers: &[&Signer]) -> Vec<Key> {
    signers
        .iter()
        .map(|s| Key {
            key_id: s.key_id(),
            public: s.public_key().to_vec(),
        })
        .collect()
}

/// The legacy fields a checkpoint carries.
#[derive(Clone, Copy)]
struct LegacyFields {
    max_seq: u64,
    count: u64,
    digest: Hash,
}

const NO_LEGACY: LegacyFields = LegacyFields {
    max_seq: 0,
    count: 0,
    digest: [0; 32],
};

/// Checkpoints at each of `at_n`, of the leaves stored in `entries`,
/// each naming the one before it, signed by `by`.
fn checkpoints(
    entries: &[Entry<'_>],
    at_n: &[u64],
    by: &Signer,
    legacy: LegacyFields,
) -> Vec<Signed> {
    let signed: Vec<(u64, &Signer)> = at_n.iter().map(|&n| (n, by)).collect();
    checkpoints_by(entries, &signed, legacy)
}

/// As [`checkpoints`], each signed by the signer beside its place.
fn checkpoints_by(
    entries: &[Entry<'_>],
    signed: &[(u64, &Signer)],
    legacy: LegacyFields,
) -> Vec<Signed> {
    let mut prev = [0; 32];
    let mut out = Vec::new();
    for &(n, by) in signed {
        let mut frontier = Frontier::new();
        for entry in &entries[..n as usize] {
            frontier.push(entry.leaf);
        }
        let payload = Payload {
            log: LOG,
            deployment: [9; 16],
            n,
            root: frontier.root(),
            at: at(10_000 + n as i64).to_owned(),
            prev,
            alg: by.scheme().byte(),
            key_id: by.key_id(),
            legacy_max_seq: legacy.max_seq,
            legacy_count: legacy.count,
            legacy_digest: legacy.digest,
        };
        prev = payload.hash();
        let signature = by.sign(&payload);
        out.push(Signed { payload, signature });
    }
    out
}

fn input<'a>(entries: &'a [Entry<'a>], checkpoints: &'a [Signed], keys: &'a [Key]) -> Input<'a> {
    Input {
        log: LOG,
        entries,
        checkpoints,
        keys,
        trusted: None,
        witnesses: &[],
        legacy: &[],
        from: None,
    }
}

fn broken(report: &Report) -> Option<(BreakKind, u64)> {
    report.broken.map(|b| (b.kind, b.n))
}

/// Recomputes every stored leaf from the entries' records and places:
/// what an attacker with the rows does to hide a change from the leaf
/// check.
fn reseal(entries: &mut [Entry<'_>]) {
    for entry in entries {
        entry.leaf = leaf_hash(LOG, entry.n, &entry.record);
    }
}

// Success.

#[test]
fn an_intact_log_verifies_to_its_last_checkpoint() {
    let entries = chain(&reads(25));
    let signer = signer();
    let cps = checkpoints(&entries, &[10, 20], &signer, NO_LEGACY);
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        report.broken, None,
        "an intact log has no break: {report:?}"
    );
    assert_eq!(report.records, 25, "every record is checked");
    assert_eq!(report.checkpoints, 2, "both checkpoints verify");
    assert_eq!(
        report.verified_to, 20,
        "the last checkpoint covers 20 records"
    );
    assert_eq!(report.unsigned_tail, 5, "five records follow it");
}

#[test]
fn a_log_whose_last_checkpoint_covers_it_all_has_no_unsigned_tail() {
    let entries = chain(&reads(8));
    let signer = signer();
    let cps = checkpoints(&entries, &[8], &signer, NO_LEGACY);
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(report.broken, None, "no break: {report:?}");
    assert_eq!(
        (report.verified_to, report.unsigned_tail),
        (8, 0),
        "all 8 are signed"
    );
}

#[test]
fn a_check_from_a_trusted_checkpoint_agrees_with_a_whole_check() {
    let entries = chain(&reads(30));
    let signer = signer();
    let cps = checkpoints(&entries, &[12, 24], &signer, NO_LEGACY);
    let keys = keys(&[&signer]);
    let whole = verify(&input(&entries, &cps, &keys));
    let mut frontier = Frontier::new();
    for entry in &entries[..12] {
        frontier.push(entry.leaf);
    }
    let start = Start {
        frontier,
        prev: cps[0].payload.hash(),
    };
    let tail = Input {
        entries: &entries[12..],
        from: Some(&start),
        ..input(&entries, &cps, &keys)
    };
    let report = verify(&tail);
    assert_eq!(
        report.broken, None,
        "the tail verifies from the trusted checkpoint: {report:?}"
    );
    assert_eq!(
        report.verified_to, whole.verified_to,
        "both reach the same checkpoint"
    );
    assert_eq!(
        report.records, 18,
        "only the 18 records after the start are read"
    );
}

#[test]
fn a_closed_count_verifies_and_an_open_one_is_listed() {
    let records = vec![
        read(0),
        counted(1, 5),
        read(2),
        close(3, 1, 5),
        counted(4, 2),
    ];
    let entries = chain(&records);
    let signer = signer();
    let cps = checkpoints(&entries, &[5], &signer, NO_LEGACY);
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        report.broken, None,
        "a close that holds the count verifies: {report:?}"
    );
    assert_eq!(
        report.open_counts, 1,
        "the counted record at 4 is still open"
    );
}

#[test]
fn records_before_the_chain_verify_against_the_legacy_digest() {
    let legacy = vec![read(100), counted(101, 7)];
    let entries = chain(&reads(4));
    let signer = signer();
    let fields = LegacyFields {
        max_seq: 9,
        count: 2,
        digest: legacy_digest(LOG, &legacy),
    };
    let cps = checkpoints(&entries, &[4], &signer, fields);
    let keys = keys(&[&signer]);
    let report = verify(&Input {
        legacy: &legacy,
        ..input(&entries, &cps, &keys)
    });
    assert_eq!(
        report.broken, None,
        "the legacy records match the digest: {report:?}"
    );
    assert_eq!(report.legacy, 2, "two records before the chain");
}

#[test]
fn a_pinned_key_verifies() {
    let entries = chain(&reads(3));
    let signer = signer();
    let cps = checkpoints(&entries, &[3], &signer, NO_LEGACY);
    let keys = keys(&[&signer]);
    let pinned = [signer.public_key().to_vec()];
    let report = verify(&Input {
        trusted: Some(&pinned),
        ..input(&entries, &cps, &keys)
    });
    assert_eq!(
        report.broken, None,
        "a checkpoint by the pinned key: {report:?}"
    );
    assert_eq!(report.checkpoints, 1, "it verifies");
}

#[test]
fn a_witness_that_matches_verifies() {
    let entries = chain(&reads(9));
    let signer = signer();
    let cps = checkpoints(&entries, &[9], &signer, NO_LEGACY);
    let keys = keys(&[&signer]);
    let witnesses = [Witness {
        n: 6,
        root: crate::audit::chain::tree_hash(
            &entries[..6].iter().map(|e| e.leaf).collect::<Vec<_>>(),
        ),
    }];
    let report = verify(&Input {
        witnesses: &witnesses,
        ..input(&entries, &cps, &keys)
    });
    assert_eq!(
        report.broken, None,
        "a witness of the root at 6 matches: {report:?}"
    );
}

#[test]
fn checkpoints_by_two_keys_after_a_rotation_both_verify() {
    let entries = chain(&reads(10));
    let (old, new) = (
        signer(),
        Signer::from_seed(SignatureScheme::Ed25519, &[0x6b; 32]),
    );
    let mut cps = checkpoints(&entries, &[4, 10], &old, NO_LEGACY);
    let payload = Payload {
        key_id: new.key_id(),
        ..cps[1].payload.clone()
    };
    cps[1] = Signed {
        signature: new.sign(&payload),
        payload,
    };
    let keys = keys(&[&old, &new]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        report.broken, None,
        "each checkpoint verifies by its own key: {report:?}"
    );
    assert_eq!(report.checkpoints, 2, "both verify");
}

#[test]
fn checkpoints_given_out_of_order_are_checked_in_order() {
    let entries = chain(&reads(12));
    let signer = signer();
    let mut cps = checkpoints(&entries, &[3, 6, 12], &signer, NO_LEGACY);
    cps.reverse();
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        report.broken, None,
        "the order they are given in does not matter: {report:?}"
    );
    assert_eq!(report.verified_to, 12, "all three verify");
}

#[test]
fn the_break_kinds_have_their_output_names() {
    let names: Vec<&str> = [
        BreakKind::Leaf,
        BreakKind::Gap,
        BreakKind::Order,
        BreakKind::Root,
        BreakKind::Prev,
        BreakKind::Signature,
        BreakKind::UntrustedKey,
        BreakKind::WrongLog,
        BreakKind::Truncated,
        BreakKind::WitnessAhead,
        BreakKind::WitnessDiffers,
        BreakKind::Count,
        BreakKind::Legacy,
    ]
    .iter()
    .map(|k| k.as_str())
    .collect();
    assert_eq!(
        names,
        [
            "leaf",
            "gap",
            "order",
            "root",
            "prev",
            "signature",
            "untrusted-key",
            "wrong-log",
            "truncated",
            "witness-ahead",
            "witness-differs",
            "count",
            "legacy"
        ],
        "the names audit verify prints"
    );
}

// Failure: every tamper kind.

#[test]
fn an_edited_record_breaks_at_its_leaf() {
    let mut entries = chain(&reads(10));
    let signer = signer();
    let cps = checkpoints(&entries, &[10], &signer, NO_LEGACY);
    entries[4].record.action = "delete";
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        report.broken,
        Some(Break {
            kind: BreakKind::Leaf,
            n: 4,
            seq: Some(9)
        }),
        "the edited record is named with its place and seq"
    );
}

#[test]
fn an_edited_record_with_its_leaf_recomputed_breaks_at_the_checkpoint() {
    let mut entries = chain(&reads(10));
    let signer = signer();
    let cps = checkpoints(&entries, &[3, 10], &signer, NO_LEGACY);
    entries[4].record.status = Some(404);
    reseal(&mut entries);
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Root, 10)),
        "the root at 10 covers record 4"
    );
    assert_eq!(
        report.verified_to, 3,
        "the checkpoint before the change still verified"
    );
}

#[test]
fn a_deleted_record_breaks_as_a_gap() {
    let mut entries = chain(&reads(10));
    let signer = signer();
    let cps = checkpoints(&entries, &[10], &signer, NO_LEGACY);
    entries.remove(6);
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Gap, 6)),
        "place 6 is missing"
    );
}

#[test]
fn an_inserted_record_breaks_as_a_gap_or_at_the_checkpoint() {
    let signer = signer();
    let keys = keys(&[&signer]);
    let mut entries = chain(&reads(10));
    let cps = checkpoints(&entries, &[10], &signer, NO_LEGACY);
    let forged = Entry {
        n: 5,
        seq: 10,
        leaf: leaf_hash(LOG, 5, &read(50)),
        record: read(50),
    };
    entries.insert(5, forged);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Gap, 6)),
        "two records at place 5"
    );
    // The attacker renumbers the places after it and recomputes leaves.
    for (n, entry) in (0_u64..).zip(entries.iter_mut()) {
        entry.n = n;
    }
    reseal(&mut entries);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Root, 10)),
        "the root at 10 differs"
    );
}

#[test]
fn two_swapped_records_break() {
    let signer = signer();
    let keys = keys(&[&signer]);
    let mut entries = chain(&reads(10));
    let cps = checkpoints(&entries, &[10], &signer, NO_LEGACY);
    entries.swap(2, 3);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Gap, 2)),
        "places out of order"
    );
    // Places kept in order, records moved: each leaf holds its place.
    let (a, b) = (entries[2].record, entries[3].record);
    entries[2].n = 2;
    entries[3].n = 3;
    entries[2].seq = 5;
    entries[3].seq = 7;
    let (la, lb) = (entries[2].leaf, entries[3].leaf);
    entries[2].leaf = lb;
    entries[3].leaf = la;
    entries[2].record = a;
    entries[3].record = b;
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Leaf, 2)),
        "a moved record's leaf is wrong"
    );
}

#[test]
fn a_seq_that_does_not_rise_breaks_as_order() {
    let mut entries = chain(&reads(6));
    entries[3].seq = 3;
    let signer = signer();
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &[], &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Order, 3)),
        "seq 3 after seq 5"
    );
}

#[test]
fn a_tail_cut_with_its_checkpoint_kept_breaks_as_truncated() {
    let mut entries = chain(&reads(10));
    let signer = signer();
    let cps = checkpoints(&entries, &[4, 10], &signer, NO_LEGACY);
    entries.truncate(7);
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Truncated, 10)),
        "checkpoint 10, 7 records"
    );
}

#[test]
fn a_tail_cut_with_its_checkpoints_is_found_by_a_witness() {
    let entries = chain(&reads(10));
    let signer = signer();
    let all = checkpoints(&entries, &[4, 10], &signer, NO_LEGACY);
    let witnesses = [Witness {
        n: 10,
        root: all[1].payload.root,
    }];
    let kept = &entries[..7];
    let cps = &all[..1];
    let keys = keys(&[&signer]);
    let report = verify(&Input {
        witnesses: &witnesses,
        ..input(kept, cps, &keys)
    });
    assert_eq!(
        broken(&report),
        Some((BreakKind::WitnessAhead, 10)),
        "the witness holds 10 records; the log 7"
    );
}

#[test]
fn a_rewritten_log_is_found_by_a_witness_of_the_old_root() {
    let original = chain(&reads(10));
    let signer = signer();
    let old = checkpoints(&original, &[10], &signer, NO_LEGACY);
    let witnesses = [Witness {
        n: 10,
        root: old[0].payload.root,
    }];
    // Data and key: the attacker rewrites a record and signs again.
    let mut forged = original.clone();
    forged[2].record.actor = "key:attacker";
    reseal(&mut forged);
    let cps = checkpoints(&forged, &[10], &signer, NO_LEGACY);
    let keys = keys(&[&signer]);
    let report = verify(&Input {
        witnesses: &witnesses,
        ..input(&forged, &cps, &keys)
    });
    assert_eq!(
        broken(&report),
        Some((BreakKind::WitnessDiffers, 10)),
        "the old root differs"
    );
}

#[test]
fn a_flipped_signature_breaks() {
    let entries = chain(&reads(5));
    let signer = signer();
    let mut cps = checkpoints(&entries, &[5], &signer, NO_LEGACY);
    cps[0].signature[0] ^= 1;
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Signature, 5)),
        "the signature at 5"
    );
    assert_eq!(report.checkpoints, 0, "it does not count as verified");
}

/// A log that changed to ML-DSA: the old Ed25519 key stays published, and
/// whoever can forge its signatures goes on with it.
#[test]
fn a_later_checkpoint_by_the_key_before_breaks() {
    let entries = chain(&reads(12));
    let old = signer();
    let new = Signer::from_seed(SignatureScheme::MlDsa65, &[7; 32]);
    let keys = keys(&[&old, &new]);
    let changed = checkpoints_by(&entries, &[(4, &old), (8, &new), (12, &new)], NO_LEGACY);
    let report = verify(&input(&entries, &changed, &keys));
    assert_eq!(report.broken, None, "a change of key is no break");
    assert_eq!(
        report.signed_by.map(|by| (by.key_id, by.scheme)),
        Some((new.key_id(), SignatureScheme::MlDsa65)),
        "the last checkpoint's key"
    );
    let back = checkpoints_by(&entries, &[(4, &old), (8, &new), (12, &old)], NO_LEGACY);
    let report = verify(&input(&entries, &back, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::UntrustedKey, 12)),
        "the old key signs no more"
    );
    assert_eq!(report.verified_to, 8, "what the new key signed holds");
}

/// Whoever can change an export and its key list signs the log again with a
/// key of their own, listed under the id of the real one, which an auditor
/// compares.
#[test]
fn another_key_under_the_id_of_the_real_one_breaks() {
    let entries = chain(&reads(8));
    let real = Signer::from_seed(SignatureScheme::MlDsa65, &[7; 32]);
    let other = Signer::from_seed(SignatureScheme::MlDsa65, &[8; 32]);
    let mut again = checkpoints(&entries, &[8], &other, NO_LEGACY);
    again[0].payload.key_id = real.key_id();
    again[0].signature = other.sign(&again[0].payload);
    let listed = [Key {
        key_id: real.key_id(),
        public: other.public_key().to_vec(),
    }];
    let report = verify(&input(&entries, &again, &listed));
    assert_eq!(
        broken(&report),
        Some((BreakKind::UntrustedKey, 8)),
        "the id is not that key's"
    );
    assert_eq!(report.signed_by, None, "and the report does not name it");
}

/// Signed again from the start by the old key, the log is whole by its own
/// keys: the report says which key vouches for it.
#[test]
fn a_log_signed_again_by_the_old_key_shows_that_key() {
    let entries = chain(&reads(12));
    let old = signer();
    let new = Signer::from_seed(SignatureScheme::MlDsa65, &[7; 32]);
    let keys = keys(&[&old, &new]);
    let again = checkpoints(&entries, &[4, 8, 12], &old, NO_LEGACY);
    let report = verify(&input(&entries, &again, &keys));
    assert_eq!(report.broken, None, "each signature verifies");
    assert_eq!(
        report.signed_by.map(|by| (by.key_id, by.scheme)),
        Some((old.key_id(), SignatureScheme::Ed25519)),
        "and it is not the new key's"
    );
    let unsigned = verify(&input(&entries, &[], &keys));
    assert_eq!(unsigned.signed_by, None, "no checkpoint, no signer");
}

#[test]
fn a_key_not_pinned_breaks() {
    let entries = chain(&reads(5));
    let signer = signer();
    let cps = checkpoints(&entries, &[5], &signer, NO_LEGACY);
    let keys = keys(&[&signer]);
    let pinned = [Signer::from_seed(SignatureScheme::Ed25519, &[1; 32])
        .public_key()
        .to_vec()];
    let report = verify(&Input {
        trusted: Some(&pinned),
        ..input(&entries, &cps, &keys)
    });
    assert_eq!(
        broken(&report),
        Some((BreakKind::UntrustedKey, 5)),
        "signed by an unpinned key"
    );
}

#[test]
fn a_key_the_log_never_published_breaks() {
    let entries = chain(&reads(5));
    let cps = checkpoints(&entries, &[5], &signer(), NO_LEGACY);
    let other = Signer::from_seed(SignatureScheme::Ed25519, &[2; 32]);
    let keys = keys(&[&other]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::UntrustedKey, 5)),
        "no published key has its id"
    );
}

#[test]
fn a_checkpoint_that_does_not_name_the_one_before_breaks() {
    let entries = chain(&reads(8));
    let signer = signer();
    let mut cps = checkpoints(&entries, &[4, 8], &signer, NO_LEGACY);
    let payload = Payload {
        prev: [0; 32],
        ..cps[1].payload.clone()
    };
    cps[1] = Signed {
        signature: signer.sign(&payload),
        payload,
    };
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Prev, 8)),
        "checkpoint 8 drops checkpoint 4"
    );
}

#[test]
fn a_checkpoint_of_another_log_breaks() {
    let entries = chain(&reads(4));
    let signer = signer();
    let mut cps = checkpoints(&entries, &[4], &signer, NO_LEGACY);
    let payload = Payload {
        log: Log::Admin,
        ..cps[0].payload.clone()
    };
    cps[0] = Signed {
        signature: signer.sign(&payload),
        payload,
    };
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::WrongLog, 4)),
        "the admin log's checkpoint"
    );
}

#[test]
fn a_count_raised_after_its_close_breaks() {
    let mut entries = chain(&[read(0), counted(1, 5), close(2, 1, 5)]);
    entries[1].record.count = 6;
    let signer = signer();
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &[], &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Count, 1)),
        "the counted record at 1"
    );
}

#[test]
fn a_close_of_a_record_that_is_not_counted_breaks() {
    let entries = chain(&[read(0), close(1, 0, 1)]);
    let report = verify(&input(&entries, &[], &[]));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Count, 0)),
        "record 0 is not a count"
    );
}

#[test]
fn a_changed_legacy_record_breaks() {
    let legacy = vec![read(100), read(101)];
    let entries = chain(&reads(2));
    let signer = signer();
    let fields = LegacyFields {
        max_seq: 4,
        count: 2,
        digest: legacy_digest(LOG, &legacy),
    };
    let cps = checkpoints(&entries, &[2], &signer, fields);
    let mut changed = legacy.clone();
    changed[1].status = Some(500);
    let keys = keys(&[&signer]);
    let report = verify(&Input {
        legacy: &changed,
        ..input(&entries, &cps, &keys)
    });
    assert_eq!(
        broken(&report),
        Some((BreakKind::Legacy, 0)),
        "the legacy digest differs"
    );
}

#[test]
fn a_removed_legacy_record_breaks() {
    let legacy = vec![read(100), read(101)];
    let entries = chain(&reads(2));
    let signer = signer();
    let fields = LegacyFields {
        max_seq: 4,
        count: 2,
        digest: legacy_digest(LOG, &legacy),
    };
    let cps = checkpoints(&entries, &[2], &signer, fields);
    let keys = keys(&[&signer]);
    let report = verify(&Input {
        legacy: &legacy[..1],
        ..input(&entries, &cps, &keys)
    });
    assert_eq!(
        broken(&report),
        Some((BreakKind::Legacy, 0)),
        "one legacy record of two"
    );
}

#[test]
fn a_checkpoint_whose_legacy_count_is_not_the_records_breaks() {
    let legacy = vec![read(100), read(101)];
    let entries = chain(&reads(2));
    let signer = signer();
    let fields = LegacyFields {
        max_seq: 4,
        count: 3,
        digest: legacy_digest(LOG, &legacy),
    };
    let cps = checkpoints(&entries, &[2], &signer, fields);
    let keys = keys(&[&signer]);
    let report = verify(&Input {
        legacy: &legacy,
        ..input(&entries, &cps, &keys)
    });
    assert_eq!(
        broken(&report),
        Some((BreakKind::Legacy, 0)),
        "a signed count of 3 for 2 records, whose digest matches, is a break"
    );
}

#[test]
fn a_counted_record_closed_twice_breaks() {
    let entries = chain(&[counted(0, 4), close(1, 0, 4), close(2, 0, 4)]);
    let report = verify(&input(&entries, &[], &[]));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Count, 0)),
        "a second close of the counted record at 0"
    );
}

// Edge.

#[test]
fn an_empty_log_verifies() {
    let signer = signer();
    let cps = checkpoints(&[], &[0], &signer, NO_LEGACY);
    let keys = keys(&[&signer]);
    let report = verify(&input(&[], &cps, &keys));
    assert_eq!(
        report.broken, None,
        "no records, a checkpoint of the empty root: {report:?}"
    );
    assert_eq!((report.records, report.checkpoints), (0, 1), "it verifies");
}

#[test]
fn a_log_with_no_checkpoint_is_all_unsigned_tail() {
    let entries = chain(&reads(4));
    let report = verify(&input(&entries, &[], &[]));
    assert_eq!(report.broken, None, "no break: {report:?}");
    assert_eq!(
        (report.verified_to, report.unsigned_tail),
        (0, 4),
        "nothing vouches for them"
    );
}

#[test]
fn a_clock_six_minutes_back_warns_and_does_not_break() {
    let mut records = reads(4);
    records[2].at = at(1 - 360);
    let entries = chain(&records);
    let report = verify(&input(&entries, &[], &[]));
    assert_eq!(
        report.broken, None,
        "a clock step is not a break: {report:?}"
    );
    assert_eq!(
        report.warnings,
        vec![Warning::ClockBack { n: 2 }],
        "it warns at place 2"
    );
}

#[test]
fn a_clock_four_minutes_back_does_not_warn() {
    let mut records = reads(4);
    records[2].at = at(1 - 240);
    let entries = chain(&records);
    let report = verify(&input(&entries, &[], &[]));
    assert_eq!(report.warnings, vec![], "four minutes is within the margin");
}

#[test]
fn a_repeated_place_breaks_as_a_gap() {
    let mut entries = chain(&reads(5));
    entries[3].n = 2;
    let report = verify(&input(&entries, &[], &[]));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Gap, 3)),
        "place 3 expected, 2 again found"
    );
}

#[test]
fn a_close_of_a_record_before_the_start_is_not_checked() {
    let entries = chain(&[counted(0, 3), read(1), close(2, 0, 3)]);
    let mut frontier = Frontier::new();
    frontier.push(entries[0].leaf);
    let start = Start {
        frontier,
        prev: [0; 32],
    };
    let tail = Input {
        entries: &entries[1..],
        from: Some(&start),
        ..input(&entries, &[], &[])
    };
    let report = verify(&tail);
    assert_eq!(
        report.broken, None,
        "record 0 is before the start, so not seen: {report:?}"
    );
}

#[test]
fn a_checkpoint_given_twice_verifies_once() {
    let entries = chain(&reads(6));
    let signer = signer();
    let mut cps = checkpoints(&entries, &[6], &signer, NO_LEGACY);
    cps.push(cps[0].clone());
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        report.broken, None,
        "the same checkpoint twice is no break: {report:?}"
    );
    assert_eq!(report.checkpoints, 1, "and counts once");
}

#[test]
fn a_record_with_no_target_version_or_status_verifies() {
    let bare = Record {
        target: None,
        version: None,
        status: None,
        ..read(0)
    };
    let entries = chain(&[bare]);
    let signer = signer();
    let cps = checkpoints(&entries, &[1], &signer, NO_LEGACY);
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(report.broken, None, "absent fields verify: {report:?}");
}

#[test]
fn a_checkpoint_of_an_unknown_algorithm_breaks_as_its_signature() {
    let entries = chain(&reads(2));
    let signer = signer();
    let mut cps = checkpoints(&entries, &[2], &signer, NO_LEGACY);
    let payload = Payload {
        alg: 2,
        ..cps[0].payload.clone()
    };
    cps[0] = Signed {
        signature: signer.sign(&payload),
        payload,
    };
    let keys = keys(&[&signer]);
    let report = verify(&input(&entries, &cps, &keys));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Signature, 2)),
        "alg 2, of ML-DSA-44, is not read as Ed25519"
    );
}

#[test]
fn the_first_break_is_the_one_reported() {
    let mut entries = chain(&reads(10));
    entries[3].record.actor = "x";
    entries[7].record.actor = "y";
    let report = verify(&input(&entries, &[], &[]));
    assert_eq!(
        broken(&report),
        Some((BreakKind::Leaf, 3)),
        "the first of two edits"
    );
    assert_eq!(report.records, 3, "the check stops at it");
}
