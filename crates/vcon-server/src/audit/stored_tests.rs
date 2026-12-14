// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The hash tree as a local log stores it: each record appended with its
//! place and leaf in the transaction that writes it, a log from before the
//! tree started by a record that counts its earlier records, and counts
//! added only to an open counted record of the tree. Each tamper is made
//! the way a holder of the file and its key can make it, on the rows, and
//! found by the verifier from the log's own export.

use rusqlite::{Connection, params};
use time::OffsetDateTime;
use time::macros::datetime;

use super::chain::{Hash, Log, leaf_hash, tree_hash};
use super::lines::{self, Line};
use super::verify::{self, BreakKind, Input, Report, Witness};
use super::{
    Action, Actor, AuditQuery, Entry, NO_ANSWER, SCHEMA, count, count_many, export, page, record,
};
use crate::catalog;
use crate::envelope::Key;
use crate::ids::{KeyId, TenantId};

const ACME: Log = Log::Tenant(TenantId([0xac; 16]));
const BETA: Log = Log::Tenant(TenantId([0xbe; 16]));

/// A time at the start of a minute.
const T0: OffsetDateTime = datetime!(2026-11-27 05:00:00 UTC);

struct Db {
    dir: tempfile::TempDir,
    key: Key,
    conn: Connection,
}

fn db() -> Db {
    let dir = tempfile::tempdir().expect("temp dir");
    let key = Key::generate().expect("key");
    let conn = catalog::open(&dir.path().join("catalog.sqlite"), &key, SCHEMA).expect("opens");
    Db { dir, key, conn }
}

impl Db {
    fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("catalog.sqlite")
    }

    /// The file closed and opened again, as a new process opens it.
    fn reopen(&mut self) {
        self.close();
        self.conn = catalog::open(&self.path(), &self.key, SCHEMA).expect("opens again");
    }

    /// The connection closed: its last close moves the WAL into the file.
    fn close(&mut self) {
        self.conn = Connection::open_in_memory().expect("a stand-in");
    }

    /// The file replaced by `copy`, as one who holds an older copy puts it
    /// back, and opened again.
    fn put_back(&mut self, copy: &std::path::Path) {
        self.close();
        std::fs::copy(copy, self.path()).expect("put back");
        for end in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(catalog::sibling(&self.path(), end));
        }
        self.reopen();
    }
}

/// Runs `f` in a transaction and commits it.
fn write(conn: &Connection, f: impl FnOnce(&Connection)) {
    let tx = conn.unchecked_transaction().expect("tx");
    f(&tx);
    tx.commit().expect("commit");
}

fn read_by(key: u8) -> Entry {
    Entry {
        actor: Actor::Key(KeyId([key; 8])),
        action: Action::Read,
        target: Some(format!("uuid-{key}")),
        version: None,
        status: 200,
    }
}

fn refused() -> Entry {
    Entry {
        actor: Actor::Cli,
        action: Action::Read,
        target: None,
        version: None,
        status: 429,
    }
}

/// `k` reads, each in a transaction of its own, a second apart.
fn reads(conn: &Connection, log: Log, k: u8) {
    for i in 0..k {
        write(conn, |tx| {
            record(
                tx,
                log,
                &read_by(i),
                T0 + time::Duration::seconds(i64::from(i)),
            )
            .expect("recorded");
        });
    }
}

fn text(conn: &Connection) -> String {
    let mut out = Vec::new();
    export(conn, None, &mut out).expect("export");
    String::from_utf8(out).expect("UTF-8")
}

fn lines_of(conn: &Connection) -> Vec<Line> {
    lines::parse(&text(conn)).expect("the export reads back")
}

fn check(log: Log, lines: &[Line], witnesses: &[Witness]) -> Report {
    let entries = lines::entries(lines);
    let legacy = lines::legacy(lines);
    verify::verify(&Input {
        log,
        entries: &entries,
        checkpoints: &[],
        keys: &[],
        trusted: None,
        witnesses,
        legacy: &legacy,
        from: None,
    })
}

fn leaves(lines: &[Line]) -> Vec<Hash> {
    lines.iter().filter_map(|l| l.leaf).collect()
}

/// What an outside copy of the log's root at `n` holds.
fn witness(conn: &Connection, n: u64) -> Witness {
    let leaves = leaves(&lines_of(conn));
    let n_usize = usize::try_from(n).expect("small");
    Witness {
        n,
        root: tree_hash(&leaves[..n_usize]),
    }
}

/// The first break the verifier finds: its kind and place.
fn broken(report: &Report) -> Option<(BreakKind, u64)> {
    report.broken.map(|b| (b.kind, b.n))
}

fn number(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).expect(sql)
}

/// A record from before the tree, as an upgraded log holds it: no place,
/// no leaf.
fn legacy_row(conn: &Connection, at: &str, action: &str, count: i64, counted: bool) {
    conn.execute(
        "INSERT INTO audit (at, actor, action, target, version, status, count, counted)
         VALUES (?1, 'cli', ?2, NULL, NULL, 200, ?3, ?4)",
        params![at, action, count, counted],
    )
    .expect("a legacy row");
}

// What must work.

#[test]
fn the_first_record_of_a_new_log_is_at_place_0_with_the_leaf_of_its_fields() {
    let db = db();
    reads(&db.conn, ACME, 1);
    let lines = lines_of(&db.conn);
    assert_eq!(lines[0].n, Some(0), "place 0");
    assert_eq!(
        lines[0].leaf,
        Some(leaf_hash(ACME, 0, &lines[0].record())),
        "the leaf of the fields the export prints"
    );
}

#[test]
fn records_take_the_places_from_0_in_the_order_of_their_commits() {
    let db = db();
    reads(&db.conn, ACME, 5);
    let places: Vec<Option<u64>> = lines_of(&db.conn).iter().map(|l| l.n).collect();
    assert_eq!(
        places,
        [Some(0), Some(1), Some(2), Some(3), Some(4)],
        "0 to 4"
    );
}

#[test]
fn a_new_log_starts_its_tree_with_no_record_of_its_own() {
    let db = db();
    reads(&db.conn, ACME, 2);
    assert_eq!(lines_of(&db.conn).len(), 2, "only the two reads");
    assert_eq!(
        db.conn
            .query_row(
                "SELECT legacy_max_seq, legacy_count FROM audit_chain",
                [],
                |r| { Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)) }
            )
            .expect("one row"),
        (0, 0),
        "no record before the tree"
    );
}

#[test]
fn an_export_of_a_busy_log_verifies() {
    let db = db();
    reads(&db.conn, ACME, 12);
    write(&db.conn, |tx| {
        count_many(tx, ACME, &refused(), T0, 4).expect("counted");
        count(tx, ACME, &refused(), T0 + time::Duration::seconds(5)).expect("counted");
    });
    reads(&db.conn, ACME, 3);
    let report = check(ACME, &lines_of(&db.conn), &[]);
    assert_eq!(broken(&report), None, "no break");
    assert_eq!(report.records, 16, "12 + 1 counted + 3");
    assert_eq!(report.open_counts, 1, "the counted record is open");
}

#[test]
fn a_root_taken_earlier_holds_after_more_records() {
    let db = db();
    reads(&db.conn, ACME, 4);
    let earlier = witness(&db.conn, 4);
    reads(&db.conn, ACME, 6);
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[earlier])),
        None,
        "the log extends the root at 4"
    );
}

#[test]
fn a_counted_record_is_a_leaf_without_its_count() {
    let db = db();
    write(&db.conn, |tx| {
        count_many(tx, ACME, &refused(), T0, 3).expect("counted");
    });
    let before = lines_of(&db.conn);
    write(&db.conn, |tx| {
        count_many(tx, ACME, &refused(), T0 + time::Duration::seconds(30), 5).expect("counted");
    });
    let after = lines_of(&db.conn);
    assert_eq!((after.len(), after[0].count), (1, 8), "one record, 3 + 5");
    assert!(after[0].counted, "counted");
    assert_eq!(
        after[0].leaf, before[0].leaf,
        "the count is not in the leaf"
    );
    assert_eq!(broken(&check(ACME, &after, &[])), None, "verifies");
}

#[test]
fn a_count_adds_to_the_open_counted_record_of_its_minute() {
    let db = db();
    write(&db.conn, |tx| {
        count(tx, ACME, &refused(), T0).expect("counted");
    });
    reads(&db.conn, ACME, 2);
    write(&db.conn, |tx| {
        count(tx, ACME, &refused(), T0 + time::Duration::seconds(50)).expect("counted");
    });
    let lines = lines_of(&db.conn);
    assert_eq!(lines.len(), 3, "no new record");
    assert_eq!(
        (lines[0].n, lines[0].count),
        (Some(0), 2),
        "place 0 holds both"
    );
}

#[test]
fn the_admin_log_names_no_tenant_in_its_leaves() {
    let db = db();
    reads(&db.conn, Log::Admin, 3);
    let lines = lines_of(&db.conn);
    assert_eq!(
        lines[2].leaf,
        Some(leaf_hash(Log::Admin, 2, &lines[2].record())),
        "the admin log's leaf"
    );
    assert_eq!(
        broken(&check(Log::Admin, &lines, &[])),
        None,
        "verifies as the admin log"
    );
}

#[test]
fn a_page_holds_the_lines_the_export_writes() {
    let db = db();
    reads(&db.conn, ACME, 5);
    let mut paged = Vec::new();
    page(
        &db.conn,
        &AuditQuery {
            after: 0,
            limit: 10,
        },
        &mut paged,
    )
    .expect("page");
    let paged = String::from_utf8(paged).expect("UTF-8");
    assert_eq!(paged, text(&db.conn), "byte for byte");
    assert_eq!(
        lines::parse(&paged).expect("reads back")[4].n,
        Some(4),
        "places included"
    );
}

#[test]
fn an_export_line_has_the_members_of_the_tree() {
    let db = db();
    reads(&db.conn, ACME, 1);
    let line: serde_json::Value =
        serde_json::from_str(text(&db.conn).trim_end()).expect("one JSON line");
    let mut members: Vec<&str> = line
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    members.sort_unstable();
    assert_eq!(
        members,
        [
            "action", "actor", "at", "closes", "count", "counted", "leaf", "n", "seq", "status",
            "target", "version"
        ],
        "eight members and the tree's four"
    );
    assert_eq!(
        line["leaf"].as_str().map(str::len),
        Some(64),
        "the leaf in hex"
    );
}

#[test]
fn a_log_with_earlier_records_starts_its_tree_with_a_record_that_counts_them() {
    let db = db();
    legacy_row(&db.conn, "2026-11-20T10:00:00.5Z", "read", 1, false);
    legacy_row(&db.conn, "2026-11-20T10:01:00Z", "health", 6, true);
    reads(&db.conn, ACME, 1);
    let lines = lines_of(&db.conn);
    let start = &lines[2];
    assert_eq!(
        (start.n, start.action.as_str(), start.count),
        (Some(0), "audit_chain_start", 2),
        "place 0 counts the two"
    );
    assert_eq!(
        (start.actor.as_str(), start.target.as_deref(), start.status),
        ("", None, None),
        "it answers no request"
    );
    assert_eq!(lines[3].n, Some(1), "the read is at place 1");
    assert_eq!(
        db.conn
            .query_row(
                "SELECT legacy_max_seq, legacy_count FROM audit_chain",
                [],
                |r| { Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)) }
            )
            .expect("one row"),
        (2, 2),
        "seq 2 is the last earlier record"
    );
}

#[test]
fn an_export_with_earlier_records_verifies_and_counts_them() {
    let db = db();
    legacy_row(&db.conn, "2026-11-20T10:00:00.5Z", "read", 1, false);
    reads(&db.conn, ACME, 3);
    let report = check(ACME, &lines_of(&db.conn), &[]);
    assert_eq!(broken(&report), None, "verifies");
    assert_eq!(
        (report.legacy, report.records),
        (1, 4),
        "1 earlier; start + 3"
    );
}

#[test]
fn a_catalog_opened_again_goes_on_from_its_last_place() {
    let mut db = db();
    reads(&db.conn, ACME, 3);
    db.reopen();
    reads(&db.conn, ACME, 2);
    let places: Vec<Option<u64>> = lines_of(&db.conn).iter().map(|l| l.n).collect();
    assert_eq!(
        places,
        [Some(0), Some(1), Some(2), Some(3), Some(4)],
        "no state lost"
    );
}

// What must be found or refused.

#[test]
fn an_edited_field_breaks_the_leaf_at_its_place() {
    let db = db();
    reads(&db.conn, ACME, 5);
    db.conn
        .execute("UPDATE audit SET status = 403 WHERE n = 3", [])
        .expect("tampered");
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[])),
        Some((BreakKind::Leaf, 3)),
        "leaf at 3"
    );
}

#[test]
fn a_deleted_record_is_a_gap_at_its_place() {
    let db = db();
    reads(&db.conn, ACME, 5);
    db.conn
        .execute("DELETE FROM audit WHERE n = 2", [])
        .expect("tampered");
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[])),
        Some((BreakKind::Gap, 2)),
        "gap at 2"
    );
}

#[test]
fn a_forged_record_with_every_leaf_made_again_differs_from_a_root_taken_before() {
    let db = db();
    reads(&db.conn, ACME, 4);
    let earlier = witness(&db.conn, 4);
    // The forger moves places 2 and 3, and their seqs, up one, writes a
    // record at place 2 and seq 3, and makes every leaf again: the log is
    // whole, and its root at 4 is another.
    db.conn
        .execute_batch(
            "UPDATE audit SET seq = seq + 1000, n = n + 1000 WHERE n >= 2;
             UPDATE audit SET seq = seq - 999, n = n - 999 WHERE n >= 1000;",
        )
        .expect("moved");
    db.conn
        .execute(
            "INSERT INTO audit (seq, at, actor, action, target, version, status, count, counted, n,
                                leaf)
             VALUES (3, '2026-11-27T05:00:01.5Z', 'cli', 'read', NULL, NULL, 200, 1, 0, 2,
                     zeroblob(32))",
            [],
        )
        .expect("forged");
    let mut fixed = Vec::new();
    for line in lines_of(&db.conn) {
        let n = line.n.expect("chained");
        fixed.push((n, leaf_hash(ACME, n, &line.record()).to_vec()));
    }
    for (n, leaf) in fixed {
        db.conn
            .execute(
                "UPDATE audit SET leaf = ?2 WHERE n = ?1",
                params![i64::try_from(n).expect("small"), leaf],
            )
            .expect("leaf made again");
    }
    let report = check(ACME, &lines_of(&db.conn), &[earlier]);
    assert_eq!(
        broken(&report),
        Some((BreakKind::WitnessDiffers, 4)),
        "the root at 4 is not the one taken"
    );
}

#[test]
fn two_swapped_places_are_a_gap() {
    let db = db();
    reads(&db.conn, ACME, 4);
    db.conn
        .execute_batch(
            "UPDATE audit SET n = -1 WHERE n = 1;
             UPDATE audit SET n = 1 WHERE n = 2;
             UPDATE audit SET n = 2 WHERE n = -1;",
        )
        .expect("swapped");
    // The export reads by seq, so the records keep their order and the
    // places come out as 0, 2, 1, 3.
    let report = check(ACME, &lines_of(&db.conn), &[]);
    assert_eq!(
        broken(&report),
        Some((BreakKind::Gap, 1)),
        "place 2 where 1 is due"
    );
}

#[test]
fn records_swapped_with_their_places_break_the_leaf_of_the_first() {
    let db = db();
    reads(&db.conn, ACME, 4);
    db.conn
        .execute(
            "UPDATE audit SET target = CASE n WHEN 1 THEN 'uuid-2' ELSE 'uuid-1' END
             WHERE n IN (1, 2)",
            [],
        )
        .expect("swapped");
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[])),
        Some((BreakKind::Leaf, 1)),
        "leaf at 1"
    );
}

#[test]
fn a_cut_tail_is_behind_a_root_taken_before() {
    let db = db();
    reads(&db.conn, ACME, 6);
    let earlier = witness(&db.conn, 6);
    db.conn
        .execute("DELETE FROM audit WHERE n >= 4", [])
        .expect("cut");
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[earlier])),
        Some((BreakKind::WitnessAhead, 6)),
        "the witness covers 6, the log holds 4"
    );
}

#[test]
fn an_older_copy_put_back_is_behind_a_root_taken_before() {
    let mut db = db();
    reads(&db.conn, ACME, 3);
    let copy = db.dir.path().join("copy.sqlite");
    catalog::backup(&db.conn, &copy, &db.key).expect("a copy");
    reads(&db.conn, ACME, 3);
    let earlier = witness(&db.conn, 6);
    db.put_back(&copy);
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[earlier])),
        Some((BreakKind::WitnessAhead, 6)),
        "the copy holds 3"
    );
}

#[test]
fn an_older_copy_with_other_records_differs_from_a_root_taken_before() {
    let mut db = db();
    reads(&db.conn, ACME, 3);
    let copy = db.dir.path().join("copy.sqlite");
    catalog::backup(&db.conn, &copy, &db.key).expect("a copy");
    reads(&db.conn, ACME, 3);
    let earlier = witness(&db.conn, 6);
    db.put_back(&copy);
    write(&db.conn, |tx| {
        for i in 0..3 {
            record(tx, ACME, &refused(), T0 + time::Duration::minutes(i)).expect("recorded");
        }
    });
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[earlier])),
        Some((BreakKind::WitnessDiffers, 6)),
        "6 records, not the 6 the root covers"
    );
}

#[test]
fn a_log_moved_to_another_tenant_breaks_at_place_0() {
    let db = db();
    reads(&db.conn, ACME, 3);
    assert_eq!(
        broken(&check(BETA, &lines_of(&db.conn), &[])),
        Some((BreakKind::Leaf, 0)),
        "the leaves name acme"
    );
}

#[test]
fn a_record_copied_from_another_tenants_log_breaks_its_leaf() {
    let acme = db();
    let beta = db();
    reads(&acme.conn, ACME, 2);
    reads(&beta.conn, BETA, 3);
    let theirs = &lines_of(&beta.conn)[2];
    acme.conn
        .execute(
            "INSERT INTO audit (at, actor, action, target, version, status, count, counted, n, leaf)
             VALUES (?1, ?2, ?3, ?4, NULL, 200, 1, 0, 2, ?5)",
            params![
                theirs.at,
                theirs.actor,
                theirs.action,
                theirs.target,
                theirs.leaf.expect("a leaf").to_vec()
            ],
        )
        .expect("copied");
    assert_eq!(
        broken(&check(ACME, &lines_of(&acme.conn), &[])),
        Some((BreakKind::Leaf, 2)),
        "a leaf of beta's log"
    );
}

#[test]
fn a_second_record_at_a_place_is_refused() {
    let db = db();
    reads(&db.conn, ACME, 2);
    let again = db.conn.execute(
        "INSERT INTO audit (at, actor, action, count, n, leaf) VALUES ('t', '', 'read', 1, 1, zeroblob(32))",
        [],
    );
    let error = again.expect_err("refused").to_string();
    assert!(
        error.contains("UNIQUE constraint failed: audit.n"),
        "the unique index holds one record per place: {error}"
    );
}

#[test]
fn a_place_without_a_leaf_is_refused() {
    let db = db();
    let half = db.conn.execute(
        "INSERT INTO audit (at, actor, action, count, n) VALUES ('t', '', 'read', 1, 0)",
        [],
    );
    let error = half.expect_err("refused").to_string();
    assert!(
        error.contains("CHECK constraint failed"),
        "a record of the tree has both: {error}"
    );
}

#[test]
fn a_count_adds_nothing_to_a_closed_record() {
    let db = db();
    write(&db.conn, |tx| {
        count_many(tx, ACME, &refused(), T0, 2).expect("counted");
    });
    db.conn
        .execute(
            "INSERT INTO audit (at, actor, action, count, n, leaf, closes)
             VALUES ('2026-11-27T05:03:00Z', '', 'count_closed', 2, 1, zeroblob(32), 0)",
            [],
        )
        .expect("a close of place 0");
    write(&db.conn, |tx| {
        count_many(tx, ACME, &refused(), T0 + time::Duration::seconds(9), 7).expect("counted");
    });
    let lines = lines_of(&db.conn);
    assert_eq!(lines[0].count, 2, "the closed record keeps its count");
    assert_eq!(
        (lines.len(), lines[2].n, lines[2].count, lines[2].counted),
        (3, Some(2), 7, true),
        "a new counted record of the minute"
    );
}

#[test]
fn a_count_adds_nothing_to_a_counted_record_from_before_the_tree() {
    let db = db();
    legacy_row(&db.conn, "2026-11-27T05:00:00Z", "read", 5, true);
    db.conn
        .execute("UPDATE audit SET actor = 'cli', status = 429", [])
        .expect("the refused read's fields");
    write(&db.conn, |tx| {
        count_many(tx, ACME, &refused(), T0 + time::Duration::seconds(3), 3).expect("counted");
    });
    let lines = lines_of(&db.conn);
    assert_eq!(lines[0].count, 5, "the earlier record is as it was");
    assert_eq!(
        (lines.len(), lines[2].n, lines[2].count),
        (3, Some(1), 3),
        "start, then a counted record of the tree"
    );
}

#[test]
fn an_edited_counted_mark_breaks_the_leaf() {
    let db = db();
    reads(&db.conn, ACME, 3);
    db.conn
        .execute("UPDATE audit SET counted = 1 WHERE n = 1", [])
        .expect("tampered");
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[])),
        Some((BreakKind::Leaf, 1)),
        "leaf at 1"
    );
}

#[test]
fn a_close_written_into_a_record_breaks_its_leaf() {
    let db = db();
    reads(&db.conn, ACME, 3);
    db.conn
        .execute("UPDATE audit SET closes = 0 WHERE n = 2", [])
        .expect("tampered");
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[])),
        Some((BreakKind::Leaf, 2)),
        "leaf at 2"
    );
}

#[test]
fn a_place_moved_on_is_a_gap() {
    let db = db();
    reads(&db.conn, ACME, 3);
    db.conn
        .execute("UPDATE audit SET n = 9 WHERE n = 2", [])
        .expect("tampered");
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[])),
        Some((BreakKind::Gap, 2)),
        "9 where 2 is due"
    );
}

#[test]
fn a_changed_leaf_breaks_at_its_place() {
    let db = db();
    reads(&db.conn, ACME, 3);
    db.conn
        .execute("UPDATE audit SET leaf = zeroblob(32) WHERE n = 1", [])
        .expect("tampered");
    assert_eq!(
        broken(&check(ACME, &lines_of(&db.conn), &[])),
        Some((BreakKind::Leaf, 1)),
        "leaf at 1"
    );
}

// The limits and odd inputs.

#[test]
fn an_empty_log_exports_nothing_and_verifies() {
    let db = db();
    let report = check(ACME, &lines_of(&db.conn), &[]);
    assert_eq!(
        (broken(&report), report.records),
        (None, 0),
        "nothing to break"
    );
}

#[test]
fn a_part_rolled_back_uses_no_place() {
    let db = db();
    write(&db.conn, |tx| {
        tx.execute_batch("SAVEPOINT part").expect("part");
        record(tx, ACME, &read_by(1), T0).expect("recorded");
        tx.execute_batch("ROLLBACK TO part; RELEASE part")
            .expect("rolled back");
        record(tx, ACME, &read_by(2), T0).expect("recorded");
    });
    let lines = lines_of(&db.conn);
    assert_eq!(
        (lines.len(), lines[0].n, lines[0].target.as_deref()),
        (1, Some(0), Some("uuid-2")),
        "the second takes place 0"
    );
}

#[test]
fn a_rolled_back_start_of_the_tree_leaves_no_tree() {
    let db = db();
    legacy_row(&db.conn, "2026-11-20T10:00:00.5Z", "read", 1, false);
    {
        let tx = db.conn.unchecked_transaction().expect("tx");
        record(&tx, ACME, &read_by(1), T0).expect("recorded");
        tx.rollback().expect("rolled back");
    }
    assert_eq!(
        number(&db.conn, "SELECT count(*) FROM audit_chain"),
        0,
        "no tree"
    );
    reads(&db.conn, ACME, 1);
    let lines = lines_of(&db.conn);
    assert_eq!(
        (lines[1].action.as_str(), lines[1].n, lines[2].n),
        ("audit_chain_start", Some(0), Some(1)),
        "started once, by the next record"
    );
}

#[test]
fn a_record_that_answers_no_request_has_no_status_in_its_leaf() {
    let db = db();
    let full = Entry {
        actor: Actor::Unparsed,
        action: Action::ListenerFull,
        target: None,
        version: None,
        status: NO_ANSWER,
    };
    write(&db.conn, |tx| {
        record(tx, ACME, &full, T0).expect("recorded")
    });
    let lines = lines_of(&db.conn);
    assert_eq!(lines[0].status, None, "no status");
    assert_eq!(broken(&check(ACME, &lines, &[])), None, "verifies");
}

#[test]
fn a_long_target_of_other_scripts_verifies() {
    let db = db();
    let entry = Entry {
        target: Some("\u{00e9}\u{4e2d}\u{1f600}".repeat(400)),
        ..read_by(1)
    };
    write(&db.conn, |tx| {
        record(tx, ACME, &entry, T0).expect("recorded")
    });
    let report = check(ACME, &lines_of(&db.conn), &[]);
    assert_eq!(
        (broken(&report), report.records),
        (None, 1),
        "the UTF-8 bytes are hashed as stored"
    );
}

#[test]
fn a_count_of_nothing_uses_no_place() {
    let db = db();
    write(&db.conn, |tx| {
        count_many(tx, ACME, &refused(), T0, 0).expect("nothing");
    });
    reads(&db.conn, ACME, 1);
    assert_eq!(lines_of(&db.conn)[0].n, Some(0), "the read is at 0");
}

#[test]
fn a_counted_and_a_plain_record_at_one_minute_start_take_two_places() {
    let db = db();
    write(&db.conn, |tx| {
        record(tx, ACME, &refused(), T0).expect("recorded");
        count(tx, ACME, &refused(), T0).expect("counted");
    });
    let lines = lines_of(&db.conn);
    assert_eq!(
        lines.iter().map(|l| (l.n, l.counted)).collect::<Vec<_>>(),
        [(Some(0), false), (Some(1), true)],
        "two records, two places"
    );
}

#[test]
fn the_next_place_is_read_from_the_index() {
    let db = db();
    let plan: String = db
        .conn
        .query_row(
            "EXPLAIN QUERY PLAN SELECT max(n) FROM audit WHERE n IS NOT NULL",
            [],
            |r| r.get(3),
        )
        .expect("a plan");
    assert!(
        plan.contains("audit_n"),
        "the probe reads the index: {plan}"
    );
}

#[test]
fn two_logs_each_start_at_place_0() {
    let acme = db();
    let beta = db();
    reads(&acme.conn, ACME, 2);
    reads(&beta.conn, BETA, 1);
    assert_eq!(
        (lines_of(&acme.conn)[0].n, lines_of(&beta.conn)[0].n),
        (Some(0), Some(0)),
        "each its own tree"
    );
}

#[test]
fn the_start_names_the_largest_earlier_seq_not_their_count() {
    let db = db();
    db.conn
        .execute_batch(
            "INSERT INTO audit (seq, at, actor, action, count) VALUES (10, 't', 'cli', 'read', 1);
             INSERT INTO audit (seq, at, actor, action, count) VALUES (40, 't', 'cli', 'read', 1);",
        )
        .expect("two earlier records");
    reads(&db.conn, ACME, 1);
    assert_eq!(
        db.conn
            .query_row(
                "SELECT legacy_max_seq, legacy_count FROM audit_chain",
                [],
                |r| { Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)) }
            )
            .expect("one row"),
        (40, 2),
        "seq 40, two records"
    );
}

#[test]
fn places_stay_whole_when_seq_skips() {
    let db = db();
    reads(&db.conn, ACME, 2);
    db.conn
        .execute(
            "UPDATE sqlite_sequence SET seq = seq + 100 WHERE name = 'audit'",
            [],
        )
        .expect("the counter moved on");
    reads(&db.conn, ACME, 2);
    let lines = lines_of(&db.conn);
    assert_eq!(lines[2].n, Some(2), "place 2 after seq 103");
    assert_eq!(broken(&check(ACME, &lines, &[])), None, "verifies");
}

#[test]
fn the_start_counts_earlier_records_of_both_kinds() {
    let db = db();
    legacy_row(&db.conn, "2026-11-20T10:00:00.5Z", "read", 1, false);
    legacy_row(&db.conn, "2026-11-20T10:01:00Z", "health", 40, true);
    legacy_row(&db.conn, "2026-11-20T10:02:00Z", "health", 2, true);
    reads(&db.conn, ACME, 1);
    assert_eq!(lines_of(&db.conn)[3].count, 3, "records, not their counts");
}

#[test]
fn a_count_in_the_minute_of_the_upgrade_adds_up_across_two_records() {
    let db = db();
    legacy_row(&db.conn, "2026-11-27T05:00:00Z", "read", 5, true);
    db.conn
        .execute("UPDATE audit SET status = 429", [])
        .expect("the refused read's status");
    write(&db.conn, |tx| {
        count_many(tx, ACME, &refused(), T0 + time::Duration::seconds(1), 3).expect("counted");
        count_many(tx, ACME, &refused(), T0 + time::Duration::seconds(2), 4).expect("counted");
    });
    let total: i64 = lines_of(&db.conn)
        .iter()
        .filter(|l| l.counted)
        .map(|l| l.count)
        .sum();
    assert_eq!(total, 12, "5 before the tree, 7 in it");
}
