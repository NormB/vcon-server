// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Checkpoints of a local log: the rule of `tree` run on SQLite's own
//! statements, each checkpoint read back and checked by the verifier from
//! the log's export, and each tamper made the way a holder of the file and
//! its key makes it, on the rows.

use std::time::Duration;

use rusqlite::{Connection, params};
use time::OffsetDateTime;
use time::macros::datetime;

use super::{checkpoint, checkpoint_with, checkpoints, keys};
use crate::audit::chain::{self, Log};
use crate::audit::checkpoint::{Payload, SignatureScheme};
use crate::audit::tree::{CLOSE_LIMIT, Job, Outcome};
use crate::audit::verify::{BreakKind, Input, Key, Report, Signed, verify};
use crate::audit::{Action, Actor, Entry, NO_ANSWER, SCHEMA, count_many, export, lines, record};
use crate::catalog;
use crate::envelope::Key as CatalogKey;
use crate::ids::{KeyId, TenantId};

const LOG: Log = Log::Tenant(TenantId([0x3c; 16]));
const T0: OffsetDateTime = datetime!(2026-11-27 06:00:00 UTC);

const JOB: Job = Job {
    deployment: [0x5e; 16],
    close_after: Duration::from_secs(120),
    close_limit: CLOSE_LIMIT,
    open_from: 0,
    scheme: SignatureScheme::Ed25519,
};

struct Db {
    _dir: tempfile::TempDir,
    conn: Connection,
}

fn db() -> Db {
    let dir = tempfile::tempdir().expect("temp dir");
    let key = CatalogKey::generate().expect("key");
    let conn = catalog::open(&dir.path().join("catalog.sqlite"), &key, SCHEMA).expect("opens");
    Db { _dir: dir, conn }
}

fn secs(n: i64) -> time::Duration {
    time::Duration::seconds(n)
}

fn read(status: u16) -> Entry {
    Entry {
        actor: Actor::Key(KeyId([7; 8])),
        action: Action::Read,
        target: Some("0193b6a0-0000-7000-8000-000000000001".to_owned()),
        version: None,
        status,
    }
}

fn refused() -> Entry {
    Entry {
        actor: Actor::Unparsed,
        action: Action::AuthFailed,
        target: None,
        version: None,
        status: 401,
    }
}

impl Db {
    fn reads(&self, n: i64, from: OffsetDateTime) {
        let tx = self.conn.unchecked_transaction().expect("tx");
        for i in 0..n {
            record(&tx, LOG, &read(200), from + secs(i)).expect("record");
        }
        tx.commit().expect("commit");
    }

    fn count(&self, at: OffsetDateTime, times: u64) {
        let tx = self.conn.unchecked_transaction().expect("tx");
        count_many(&tx, LOG, &refused(), at, times).expect("count");
        tx.commit().expect("commit");
    }

    fn checkpoint(&self, now: OffsetDateTime) -> Outcome {
        let tx = self.conn.unchecked_transaction().expect("tx");
        let outcome = checkpoint(&tx, LOG, &JOB, now).expect("checkpoint");
        tx.commit().expect("commit");
        outcome
    }

    fn sql(&self, sql: &str) {
        self.conn.execute_batch(sql).expect("the change applies");
    }

    fn rows(&self, sql: &str) -> i64 {
        self.conn.query_row(sql, [], |r| r.get(0)).expect("a count")
    }

    fn verified(&self) -> Report {
        let mut out = Vec::new();
        export(&self.conn, None, &mut out).expect("export");
        let text = String::from_utf8(out).expect("utf-8");
        let parsed = lines::parse(&text).expect("export lines");
        let entries = lines::entries(&parsed);
        let legacy = lines::legacy(&parsed);
        let signed: Vec<Signed> = checkpoints(&self.conn, 0)
            .expect("checkpoints")
            .iter()
            .map(|c| Signed {
                payload: Payload::from_bytes(&c.payload).expect("payload"),
                signature: c.signature.clone(),
            })
            .collect();
        let keys: Vec<Key> = keys(&self.conn)
            .expect("keys")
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

    /// Asserts that one checkpoint covers every record and verifies.
    fn covered(&self) {
        let report = self.verified();
        assert_eq!(report.broken, None, "verifies: {report:?}");
        assert_eq!(report.checkpoints, 1, "one checkpoint: {report:?}");
        assert_eq!(report.unsigned_tail, 0, "covers every record: {report:?}");
    }

    fn broken(&self) -> (BreakKind, u64) {
        let report = self.verified();
        let broken = report
            .broken
            .unwrap_or_else(|| panic!("a break: {report:?}"));
        (broken.kind, broken.n)
    }
}

/// A log of eight reads and a count, checkpointed after the count closed.
fn busy() -> Db {
    let db = db();
    db.reads(4, T0);
    db.count(T0, 3);
    db.reads(4, T0 + secs(10));
    assert!(
        matches!(db.checkpoint(T0 + secs(600)), Outcome::Made(_)),
        "made"
    );
    db
}

// Success.

#[test]
fn a_checkpoint_of_a_local_log_verifies_from_its_export() {
    let db = busy();
    let report = db.verified();
    assert_eq!(report.broken, None, "{report:?}");
    assert_eq!(report.checkpoints, 1, "{report:?}");
    assert_eq!(report.unsigned_tail, 0, "{report:?}");
    assert_eq!(report.open_counts, 0, "the count was closed: {report:?}");
}

#[test]
fn the_checkpoint_covers_every_place() {
    let db = busy();
    let Outcome::Idle(Some(newest)) = db.checkpoint(T0 + secs(601)) else {
        panic!("idle after the checkpoint");
    };
    // 8 reads, 1 count, the key's record, the close.
    assert_eq!(newest.n, 11, "every place");
    assert_eq!(
        db.rows("SELECT max(n) + 1 FROM audit"),
        11,
        "the log's places"
    );
}

#[test]
fn the_key_is_stored_once_and_published_in_the_log() {
    let db = busy();
    db.reads(1, T0 + secs(700));
    db.checkpoint(T0 + secs(701));
    let keys = keys(&db.conn).expect("keys");
    assert_eq!(keys.len(), 1, "one key");
    assert_eq!(
        db.rows("SELECT count(*) FROM audit_signing_key"),
        1,
        "one row"
    );
    assert_eq!(
        db.rows(
            "SELECT count(*) FROM audit WHERE action = 'checkpoint_key' AND target IS NOT NULL"
        ),
        1,
        "one record names it"
    );
}

#[test]
fn checkpoints_are_read_back_in_order_after_a_place() {
    let db = busy();
    db.reads(2, T0 + secs(700));
    db.checkpoint(T0 + secs(701));
    let all = checkpoints(&db.conn, 0).expect("all");
    assert_eq!(
        all.iter().map(|c| c.n).collect::<Vec<_>>(),
        vec![11, 13],
        "both, in order"
    );
    let later = checkpoints(&db.conn, 11).expect("after 11");
    assert_eq!(
        later.iter().map(|c| c.n).collect::<Vec<_>>(),
        vec![13],
        "after 11"
    );
    assert_eq!(
        later[0].frontier.n(),
        13,
        "the stored frontier is read back"
    );
}

#[test]
fn a_count_after_its_close_makes_a_new_counted_record() {
    let db = busy();
    db.count(T0, 2);
    assert_eq!(
        db.rows("SELECT count(*) FROM audit WHERE counted = 1"),
        2,
        "a second counted record for the closed minute"
    );
    assert_eq!(
        db.rows("SELECT count FROM audit WHERE counted = 1 AND n = 4"),
        3,
        "the closed one keeps its count"
    );
    db.checkpoint(T0 + secs(1200));
    assert_eq!(db.verified().broken, None, "verifies");
}

#[test]
fn a_count_inside_its_margin_adds_to_the_same_record() {
    let db = db();
    db.count(T0, 1);
    db.checkpoint(T0 + secs(30));
    db.count(T0 + secs(40), 1);
    assert_eq!(
        db.rows("SELECT count(*) FROM audit WHERE counted = 1"),
        1,
        "one record"
    );
    assert_eq!(
        db.rows("SELECT count FROM audit WHERE counted = 1"),
        2,
        "both counts"
    );
}

#[test]
fn a_log_from_before_the_tree_is_covered_by_its_digest() {
    let db = db();
    db.sql(
        "INSERT INTO audit (at, actor, action, count) VALUES
           ('2026-01-01T00:00:00Z', 'k', 'create', 1),
           ('2026-01-01T00:00:01Z', 'k', 'read', 1);",
    );
    assert!(matches!(db.checkpoint(T0), Outcome::Made(_)), "made");
    let report = db.verified();
    assert_eq!(report.broken, None, "{report:?}");
    assert_eq!(report.legacy, 2, "{report:?}");
}

#[test]
fn every_tenant_log_signs_with_its_own_key() {
    let (a, b) = (busy(), busy());
    let (ka, kb) = (keys(&a.conn).expect("a"), keys(&b.conn).expect("b"));
    assert_ne!(ka[0].key_id, kb[0].key_id, "a key of its own");
}

#[test]
fn the_admin_log_is_checkpointed_under_its_own_name() {
    let db = db();
    let tx = db.conn.unchecked_transaction().expect("tx");
    record(&tx, Log::Admin, &read(200), T0).expect("record");
    let outcome = checkpoint(&tx, Log::Admin, &JOB, T0 + secs(1)).expect("checkpoint");
    tx.commit().expect("commit");
    assert!(matches!(outcome, Outcome::Made(_)), "made");
    let stored = &checkpoints(&db.conn, 0).expect("read")[0];
    let payload = Payload::from_bytes(&stored.payload).expect("payload");
    assert_eq!(payload.log, Log::Admin, "the admin log");
}

#[test]
fn a_given_seed_is_the_keys() {
    let db = db();
    db.reads(1, T0);
    let tx = db.conn.unchecked_transaction().expect("tx");
    checkpoint_with(&tx, &JOB.plan(LOG, T0), &mut || [0x11; 32]).expect("checkpoint");
    tx.commit().expect("commit");
    let key = &keys(&db.conn).expect("keys")[0];
    let signer = crate::audit::checkpoint::Signer::from_seed(SignatureScheme::Ed25519, &[0x11; 32]);
    assert_eq!(key.public, signer.public_key(), "the seed's public key");
}

// Failure: each tamper, made on the rows after a checkpoint, is found.

#[test]
fn an_edited_field_breaks_its_leaf() {
    let db = busy();
    db.sql("UPDATE audit SET status = 500 WHERE n = 2");
    assert_eq!(db.broken(), (BreakKind::Leaf, 2), "the edited record");
}

#[test]
fn a_deleted_record_is_a_gap() {
    let db = busy();
    db.sql("DELETE FROM audit WHERE n = 3");
    assert_eq!(db.broken().0, BreakKind::Gap, "the missing place");
}

#[test]
fn a_forged_record_with_its_leaf_computed_again_breaks_the_root() {
    let db = busy();
    // The forger writes a record of their own at place 5, with the leaf
    // that record would have there: every leaf checks, the root does not.
    let forged = chain::Record {
        at: "2026-11-27T06:00:05Z",
        actor: "",
        action: "read",
        target: None,
        version: None,
        status: Some(200),
        counted: false,
        count: 1,
        closes: None,
        detail: chain::Detail::NONE,
    };
    db.conn
        .execute(
            "UPDATE audit SET at = ?1, actor = '', action = 'read', target = NULL, version = NULL,
                 status = 200, count = 1, counted = 0, closes = NULL, leaf = ?2
             WHERE n = 5",
            params![forged.at, chain::leaf_hash(LOG, 5, &forged).as_slice()],
        )
        .expect("forged");
    assert_eq!(db.broken().0, BreakKind::Root, "the checkpoint's root");
}

#[test]
fn a_cut_tail_under_its_checkpoint_is_truncated() {
    let db = busy();
    db.sql("DELETE FROM audit WHERE n >= 9");
    assert_eq!(
        db.broken().0,
        BreakKind::Truncated,
        "the checkpoint covers more"
    );
}

#[test]
fn a_raised_count_after_its_close_is_found() {
    let db = busy();
    db.sql("UPDATE audit SET count = 99 WHERE counted = 1");
    assert_eq!(db.broken().0, BreakKind::Count, "the close holds 3");
}

#[test]
fn a_changed_record_from_before_the_tree_is_found() {
    let db = db();
    db.sql("INSERT INTO audit (at, actor, action, count) VALUES ('2026-01-01T00:00:00Z', 'k', 'create', 1);");
    db.checkpoint(T0);
    db.sql("UPDATE audit SET actor = 'x' WHERE n IS NULL");
    assert_eq!(db.broken().0, BreakKind::Legacy, "the digest");
}

#[test]
fn a_flipped_signature_is_found() {
    let db = busy();
    db.sql("UPDATE audit_checkpoint SET signature = zeroblob(64)");
    assert_eq!(db.broken().0, BreakKind::Signature, "the signature");
}

#[test]
fn a_replaced_key_is_found() {
    let db = busy();
    let other = crate::audit::checkpoint::Signer::from_seed(SignatureScheme::Ed25519, &[0x77; 32]);
    db.conn
        .execute(
            "UPDATE audit_signing_key SET public = ?1",
            params![other.public_key()],
        )
        .expect("replaced");
    let kind = db.broken().0;
    assert!(
        matches!(kind, BreakKind::Signature | BreakKind::UntrustedKey),
        "a key that did not sign: {kind:?}"
    );
}

#[test]
fn a_record_moved_from_another_tenants_log_breaks_its_leaf() {
    let db = busy();
    let other = Log::Tenant(TenantId([0x99; 16]));
    let moved = chain::Record {
        at: "2026-11-27T06:00:00Z",
        actor: "",
        action: "read",
        target: None,
        version: None,
        status: Some(200),
        counted: false,
        count: 1,
        closes: None,
        detail: chain::Detail::NONE,
    };
    db.conn
        .execute(
            "INSERT INTO audit (at, actor, action, status, count, n, leaf) VALUES (?1, '', 'read', 200, 1, 11, ?2)",
            params![moved.at, chain::leaf_hash(other, 11, &moved).as_slice()],
        )
        .expect("moved in");
    assert_eq!(db.broken(), (BreakKind::Leaf, 11), "the moved record");
}

#[test]
fn a_log_without_the_checkpoint_table_fails_the_checkpoint() {
    let db = db();
    db.reads(1, T0);
    db.sql("DROP TABLE audit_checkpoint");
    let tx = db.conn.unchecked_transaction().expect("tx");
    assert!(
        checkpoint(&tx, LOG, &JOB, T0 + secs(1)).is_err(),
        "the failure is answered"
    );
}

#[test]
fn a_checkpoint_beyond_the_log_refuses_the_next() {
    let db = busy();
    db.sql("DELETE FROM audit WHERE n >= 9");
    db.count(T0 + secs(900), 1);
    let tx = db.conn.unchecked_transaction().expect("tx");
    assert!(
        checkpoint(&tx, LOG, &JOB, T0 + secs(2000)).is_err(),
        "a log shorter than its checkpoint is not signed again"
    );
}

#[test]
fn a_second_checkpoint_at_the_same_place_is_refused_by_the_table() {
    let db = busy();
    let result = db.conn.execute(
        "INSERT INTO audit_checkpoint (n, frontier, payload, signature, key_id, at)
         SELECT n, frontier, payload, signature, key_id, at FROM audit_checkpoint",
        [],
    );
    assert!(result.is_err(), "one checkpoint per place");
}

// Edge.

#[test]
fn an_empty_log_writes_nothing() {
    let db = db();
    assert_eq!(db.checkpoint(T0), Outcome::Idle(None), "idle");
    assert_eq!(db.rows("SELECT count(*) FROM audit"), 0, "no record");
    assert_eq!(
        db.rows("SELECT count(*) FROM audit_signing_key"),
        0,
        "no key"
    );
    assert_eq!(
        db.rows("SELECT count(*) FROM audit_checkpoint"),
        0,
        "no checkpoint"
    );
}

#[test]
fn an_idle_log_writes_nothing_after_its_checkpoint() {
    let db = busy();
    let before = db.rows("SELECT total_changes()");
    db.checkpoint(T0 + secs(601));
    assert_eq!(db.rows("SELECT total_changes()"), before, "no row changed");
}

#[test]
fn an_open_count_is_reported_open() {
    let db = db();
    db.count(T0, 5);
    db.checkpoint(T0 + secs(30));
    let report = db.verified();
    assert_eq!(report.broken, None, "{report:?}");
    assert_eq!(report.open_counts, 1, "{report:?}");
    assert_eq!(report.checkpoints, 1, "a checkpoint was made: {report:?}");
}

#[test]
fn records_after_the_checkpoint_are_the_unsigned_tail() {
    let db = busy();
    db.reads(3, T0 + secs(700));
    let report = db.verified();
    assert_eq!(report.broken, None, "{report:?}");
    assert_eq!(report.unsigned_tail, 3, "{report:?}");
}

#[test]
fn a_record_with_no_answer_is_covered() {
    let db = db();
    let tx = db.conn.unchecked_transaction().expect("tx");
    record(&tx, LOG, &read(NO_ANSWER), T0).expect("record");
    tx.commit().expect("commit");
    db.checkpoint(T0 + secs(1));
    db.covered();
}

#[test]
fn a_long_non_ascii_target_is_covered() {
    let db = db();
    let mut entry = read(200);
    entry.target = Some("é".repeat(4096));
    let tx = db.conn.unchecked_transaction().expect("tx");
    record(&tx, LOG, &entry, T0).expect("record");
    tx.commit().expect("commit");
    db.checkpoint(T0 + secs(1));
    db.covered();
}

#[test]
fn more_due_counts_than_the_limit_close_over_several_checkpoints() {
    let db = db();
    for minute in 0..5 {
        db.count(T0 + secs(60 * minute), 1);
    }
    let small = Job {
        close_limit: 2,
        ..JOB
    };
    for (run, closed) in [(1, 2), (2, 4), (3, 5)] {
        let tx = db.conn.unchecked_transaction().expect("tx");
        checkpoint(&tx, LOG, &small, T0 + secs(3600 + run)).expect("checkpoint");
        tx.commit().expect("commit");
        assert_eq!(
            db.rows("SELECT count(*) FROM audit WHERE action = 'count_closed'"),
            closed,
            "after run {run}"
        );
    }
    assert_eq!(db.verified().broken, None, "verifies");
}

#[test]
fn a_rolled_back_checkpoint_leaves_nothing() {
    let db = busy();
    db.reads(1, T0 + secs(700));
    {
        let tx = db.conn.unchecked_transaction().expect("tx");
        checkpoint(&tx, LOG, &JOB, T0 + secs(701)).expect("checkpoint");
        // Dropped: rolled back.
    }
    assert_eq!(
        db.rows("SELECT count(*) FROM audit_checkpoint"),
        1,
        "only the first"
    );
    db.checkpoint(T0 + secs(702));
    assert_eq!(db.verified().broken, None, "the next one verifies");
}

#[test]
fn a_second_installation_id_made_keeps_the_first() {
    // Two servers on one registry can both find no id and both make one:
    // the second must answer the first's, which every checkpoint names.
    let db = db();
    db.conn
        .execute_batch(crate::audit::server::SERVER_TABLES)
        .expect("server tables");
    let first = super::make_deployment(&db.conn, [0x01; 16]).expect("made");
    let second = super::make_deployment(&db.conn, [0x02; 16]).expect("made again");
    assert_eq!(
        (first, second),
        ([0x01; 16], [0x01; 16]),
        "the first id kept"
    );
}
