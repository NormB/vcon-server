// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The upgrade to schema version 13, tested from catalogs made as schema
//! version 12 made them: server.sqlite as `v11_tests` builds version 10
//! with the key-wrap columns and the tenant limits' table added, and a
//! tenant catalog as release 0.4.2's tables with version 5's audit log,
//! the mark and the storage counter.
//!
//! Version 13 adds the hash tree to every audit log: each record's place
//! `n` and `leaf`, and `closes` for a record that closes a counted one,
//! all three NULL for every record there is; a unique index on the place
//! and an index on the close; and the `audit_chain` table, empty until the
//! log's first record of the tree. No record is changed.

use rusqlite::Connection;

use super::v5_tests::{
    AUDIT_READ, Old, REGISTRY_ROWS, REGISTRY_V4, TENANT_V4, declared, number, rows, version,
};
use super::v6_tests::{AUDIT_V5, ROWS_V5, USERS_V5, columns};
use super::v8_tests::ADDED_V7;
use super::{
    AUDIT_TREE_VERSION, CatalogError, KEY_LIFE, SCHEMA_VERSION, SESSIONS, TENANT_KEY_WRAP,
    TENANT_LIMITS, TENANT_USAGE, open,
};
use crate::audit::{self, Action, Actor, COUNTED_COLUMN, Entry};
use crate::envelope::Key;
use crate::ids::TenantId;

/// The version this file's catalogs are made at: the one before the
/// tree's.
const BEFORE: i64 = AUDIT_TREE_VERSION - 1;

const LOG: audit::Log = audit::Log::Tenant(TenantId([0xa1; 16]));

/// A tenant catalog's records at version 12: a read, and a counted health
/// check.
const TENANT_ROWS: &str = "
INSERT INTO audit (at, actor, action, target, version, status, count, counted) VALUES
    ('2026-11-26T10:00:00.25Z', '0303030303030303', 'read', 'u-1', 'v-1', 200, 1, 0),
    ('2026-11-26T10:01:00Z', '0303030303030303', 'health', NULL, NULL, 200, 7, 1);
";

pub(super) fn registry() -> Old {
    Old::at(
        BEFORE,
        &[
            REGISTRY_V4,
            USERS_V5,
            AUDIT_V5,
            REGISTRY_ROWS,
            ROWS_V5,
            ADDED_V7,
            SESSIONS,
            KEY_LIFE,
            COUNTED_COLUMN,
            TENANT_KEY_WRAP,
            TENANT_LIMITS,
        ],
    )
}

fn tenant(rows: &str) -> Old {
    Old::at(
        BEFORE,
        &[TENANT_V4, AUDIT_V5, COUNTED_COLUMN, TENANT_USAGE, rows],
    )
}

#[test]
fn the_tree_is_version_13_before_this_builds_last() {
    assert_eq!(
        AUDIT_TREE_VERSION, 13,
        "a catalog at version 13 has the tree, so its number does not move"
    );
    assert_eq!(
        super::CONSENT_VERSION,
        AUDIT_TREE_VERSION + 1,
        "the consent record is the version after it"
    );
}

/// The audit log's tables and indexes as `conn` declares them.
fn audit_text(conn: &Connection) -> Vec<String> {
    rows(
        conn,
        "SELECT type, name, sql FROM sqlite_master
         WHERE tbl_name IN ('audit', 'audit_chain') ORDER BY name",
    )
}

/// The same, as a new catalog declares them.
fn new_audit_text() -> Vec<String> {
    let dir = tempfile::tempdir().expect("temp dir");
    let conn = open(
        &dir.path().join("catalog.sqlite"),
        &Key::generate().expect("key"),
        audit::SCHEMA,
    )
    .expect("a new catalog");
    audit_text(&conn)
}

/// `before`, a catalog's tables and indexes as `declared` reads them at a
/// version from 5 to 12 with the audit log's mark, as the upgrade to
/// version 13 leaves them: the audit table with the tree's three columns
/// last, and the tree's two indexes and its three tables (chain,
/// checkpoints, signing keys), each as a new catalog declares it. Nothing
/// else changes.
pub(super) fn with_tree(before: Vec<String>) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temp dir");
    let new = declared(
        &open(
            &dir.path().join("catalog.sqlite"),
            &Key::generate().expect("key"),
            audit::SCHEMA,
        )
        .expect("a new catalog"),
    );
    let named = |name: &str| {
        new.iter()
            .find(|line| line.split('|').nth(1) == Some(name))
            .cloned()
            .unwrap_or_else(|| panic!("a new catalog declares {name}"))
    };
    let mark = "CHECK (counted IN (0, 1))";
    let audit = named("audit");
    let (_, tree_columns) = audit.split_once(mark).expect("the mark in the new table");
    let mut after: Vec<String> = before
        .into_iter()
        .map(|line| {
            if line.starts_with("table|audit|audit|") {
                let old_end = format!("{mark})");
                let kept = line
                    .strip_suffix(&old_end)
                    .unwrap_or_else(|| panic!("the old table ends with the mark: {line}"));
                format!("{kept}{mark}{tree_columns}")
            } else {
                line
            }
        })
        .collect();
    after.extend(
        [
            "audit_chain",
            "audit_checkpoint",
            "audit_closes",
            "audit_n",
            "audit_signing_key",
        ]
        .map(named),
    );
    after.sort_by(|a, b| a.split('|').nth(1).cmp(&b.split('|').nth(1)));
    after
}

fn read() -> Entry {
    Entry {
        actor: Actor::Cli,
        action: Action::Read,
        target: Some("u-2".to_owned()),
        version: None,
        status: 200,
    }
}

fn recorded(conn: &Connection) {
    audit::record(
        conn,
        LOG,
        &read(),
        time::macros::datetime!(2026-11-27 06:00 UTC),
    )
    .expect("a record");
}

const ADDED: [&str; 3] = ["n", "leaf", "closes"];

/// The columns of versions 16 and 17, which follow them.
const DETAIL: usize = 5;

// What must work.

#[test]
fn a_version_12_registry_gains_the_three_columns_at_the_end() {
    let conn = registry().upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    let audit = columns(&conn, "audit");
    assert_eq!(
        &audit[audit.len() - DETAIL - 3..audit.len() - DETAIL],
        ADDED,
        "n, leaf, closes, before the columns of versions 16 and 17"
    );
}

#[test]
fn a_version_12_tenant_catalog_gains_the_three_columns_at_the_end() {
    let conn = tenant(TENANT_ROWS).upgraded();
    let audit = columns(&conn, "audit");
    assert_eq!(
        &audit[audit.len() - DETAIL - 3..audit.len() - DETAIL],
        ADDED,
        "n, leaf, closes, before the columns of versions 16 and 17"
    );
}

#[test]
fn an_upgraded_registry_declares_its_audit_log_as_a_new_one_does() {
    assert_eq!(
        audit_text(&registry().upgraded()),
        new_audit_text(),
        "the same table, indexes and tree table"
    );
}

#[test]
fn an_upgraded_tenant_catalog_declares_its_audit_log_as_a_new_one_does() {
    assert_eq!(
        audit_text(&tenant(TENANT_ROWS).upgraded()),
        new_audit_text(),
        "the same table, indexes and tree table"
    );
}

#[test]
fn every_record_is_kept_with_no_place_and_no_leaf() {
    let old = tenant(TENANT_ROWS);
    let before = rows(&old.raw(), AUDIT_READ);
    let conn = old.upgraded();
    assert_eq!(rows(&conn, AUDIT_READ), before, "every record as it was");
    assert_eq!(
        rows(&conn, "SELECT n, leaf, closes FROM audit ORDER BY seq"),
        ["NULL|NULL|NULL", "NULL|NULL|NULL"],
        "no record is of the tree yet"
    );
}

#[test]
fn the_upgrade_starts_no_tree() {
    let conn = tenant(TENANT_ROWS).upgraded();
    assert_eq!(
        number(&conn, "SELECT count(*) FROM audit_chain"),
        0,
        "the first record of the tree starts it"
    );
}

#[test]
fn the_first_record_after_the_upgrade_starts_the_tree_counting_the_earlier_ones() {
    let conn = tenant(TENANT_ROWS).upgraded();
    recorded(&conn);
    assert_eq!(
        rows(
            &conn,
            "SELECT seq, action, count, n FROM audit WHERE n IS NOT NULL ORDER BY n"
        ),
        ["3|audit_chain_start|2|0", "4|read|1|1"],
        "a start counting 2, then the read"
    );
    assert_eq!(
        rows(
            &conn,
            "SELECT legacy_max_seq, legacy_count FROM audit_chain"
        ),
        ["2|2"],
        "the earlier records are seq 1 to 2"
    );
}

#[test]
fn a_new_catalog_is_made_at_this_version_with_the_columns() {
    let dir = tempfile::tempdir().expect("temp dir");
    let conn = open(
        &dir.path().join("catalog.sqlite"),
        &Key::generate().expect("key"),
        audit::SCHEMA,
    )
    .expect("a new catalog");
    assert_eq!(version(&conn), SCHEMA_VERSION, "this build's version");
    let audit = columns(&conn, "audit");
    assert_eq!(
        &audit[audit.len() - DETAIL - 3..audit.len() - DETAIL],
        ADDED,
        "the three columns"
    );
}

#[test]
fn opening_an_upgraded_registry_again_changes_nothing() {
    let old = registry();
    let first = declared(&old.upgraded());
    assert_eq!(declared(&old.upgraded()), first, "no second step");
}

#[test]
fn a_version_4_log_reaches_this_version_declared_as_a_new_one() {
    let conn = Old::registry().upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    assert_eq!(
        audit_text(&conn),
        new_audit_text(),
        "made again from this build's text, the tree included"
    );
}

#[test]
fn an_upgraded_registry_takes_records_of_the_tree() {
    let conn = registry().upgraded();
    let legacy = number(&conn, "SELECT count(*) FROM audit");
    recorded(&conn);
    assert_eq!(
        number(&conn, "SELECT count FROM audit WHERE n = 0"),
        legacy,
        "the start counts every earlier record"
    );
    assert_eq!(
        number(&conn, "SELECT max(n) FROM audit"),
        1,
        "the read at place 1"
    );
}

#[test]
fn the_upgraded_log_exports_its_places_and_leaves() {
    let conn = tenant(TENANT_ROWS).upgraded();
    recorded(&conn);
    let lines = audit::testing::exported(&conn, None);
    assert_eq!(
        (lines[0]["n"].clone(), lines[3]["n"].clone()),
        (serde_json::Value::Null, serde_json::json!(1)),
        "an earlier record has no place; the read is at 1"
    );
    assert_eq!(
        audit::testing::leaves_of(&lines, LOG),
        2,
        "the start and the read are leaves of the log"
    );
}

// What must be refused.

#[test]
fn a_failed_upgrade_leaves_version_12_whole() {
    let old = tenant(TENANT_ROWS);
    // A column of that name makes the step's ALTER fail.
    old.raw()
        .execute_batch("ALTER TABLE audit ADD COLUMN leaf BLOB;")
        .expect("a column in the way");
    let before = rows(&old.raw(), AUDIT_READ);
    assert!(
        matches!(old.open(), Err(CatalogError::Sqlite(_))),
        "the upgrade fails"
    );
    let raw = old.raw();
    assert_eq!(version(&raw), BEFORE, "still version 12");
    assert_eq!(rows(&raw, AUDIT_READ), before, "every record as it was");
    assert!(
        !columns(&raw, "audit").contains(&"n".to_owned()),
        "no column of the step is left"
    );
}

#[test]
fn a_catalog_of_the_next_version_is_refused() {
    let old = Old::at(SCHEMA_VERSION + 1, &[TENANT_V4]);
    assert!(
        matches!(old.open(), Err(CatalogError::UnknownSchema(v)) if v == SCHEMA_VERSION + 1),
        "a later build's catalog"
    );
}

// The limits and odd inputs.

#[test]
fn an_empty_version_12_log_starts_its_tree_at_place_0_with_no_start_record() {
    let conn = tenant("").upgraded();
    recorded(&conn);
    assert_eq!(
        rows(&conn, "SELECT action, n FROM audit"),
        ["read|0"],
        "nothing to count"
    );
}

#[test]
fn the_seq_goes_on_from_the_last_record_after_the_upgrade() {
    let conn = tenant(TENANT_ROWS).upgraded();
    recorded(&conn);
    assert_eq!(
        number(&conn, "SELECT max(seq) FROM audit"),
        4,
        "seq 3 and 4: the start and the read"
    );
}

/// The tables `conn` declares whose names are `names`, as declared.
fn tables_named(conn: &Connection, names: &[&str]) -> Vec<String> {
    declared(conn)
        .into_iter()
        .filter(|row| {
            names
                .iter()
                .any(|n| row.starts_with(&format!("table|{n}|")))
        })
        .collect()
}

const SERVER: [&str; 2] = ["audit_deployment", "server_checkpoint"];

#[test]
fn a_version_12_registry_gains_the_server_checkpoint_tables_as_a_new_one_declares_them() {
    let new = Connection::open_in_memory().expect("memory");
    new.execute_batch(audit::server::SERVER_TABLES)
        .expect("made");
    let upgraded = tables_named(&registry().upgraded(), &SERVER);
    assert_eq!(upgraded.len(), 2, "both tables: {upgraded:?}");
    assert_eq!(upgraded, tables_named(&new, &SERVER), "the same text");
}

#[test]
fn a_version_12_tenant_catalog_gains_no_server_checkpoint_table() {
    assert_eq!(
        tables_named(&tenant(TENANT_ROWS).upgraded(), &SERVER),
        Vec::<String>::new(),
        "only server.sqlite holds them"
    );
}
