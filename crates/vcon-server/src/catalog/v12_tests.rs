// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The upgrade to schema version 12, tested from catalogs made as schema
//! version 11 made them: a tenant catalog as release 0.4.2's tables with
//! version 5's audit log and version 10's mark, and server.sqlite as
//! `v11_tests` builds it.
//!
//! Version 12 adds a tenant catalog's storage counter, the table
//! `tenant_usage`, with no row: a tenant not counted yet, which the Store
//! counts from its rows when it first needs the figure. server.sqlite
//! gains the table `tenant_limit`, empty: every tenant has the server's
//! limits until an operator sets its own.

use rusqlite::Connection;

use super::v5_tests::{
    Old, REGISTRY_ROWS, REGISTRY_V4, TENANT_V4, declared, number, rows, tables, version,
};
use super::v6_tests::{AUDIT_V5, ROWS_V5, USERS_V5};
use super::v8_tests::ADDED_V7;
use super::{
    KEY_LIFE, SCHEMA_VERSION, SESSIONS, TENANT_KEY_WRAP, TENANT_USAGE, TENANT_USAGE_VERSION,
};
use crate::audit::COUNTED_COLUMN;
use crate::backend::Registry;
use crate::backend::local::LocalRegistry;
use crate::envelope::Key;

/// A version-11 registry with two tenants, acme and beta, as v11_tests
/// builds version 10 with version 11's columns.
fn registry() -> Old {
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
        ],
    )
}

#[test]
fn a_version_11_registry_gains_the_limit_table_empty() {
    let old = registry();
    assert!(
        !tables(&old.raw()).contains(&"tenant_limit".to_owned()),
        "version 11 has no limits"
    );
    let conn = old.upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    assert!(
        tables(&conn).contains(&"tenant_limit".to_owned()),
        "the table is there: {:?}",
        tables(&conn)
    );
    assert_eq!(
        number(&conn, "SELECT count(*) FROM tenant_limit"),
        0,
        "no tenant has a limit of its own"
    );
}

#[test]
fn an_upgraded_version_11_registry_is_declared_as_a_new_one_is() {
    let dir = tempfile::tempdir().expect("temp dir");
    let new = LocalRegistry::open(dir.path(), Key::generate().expect("key")).expect("a new one");
    assert_eq!(
        declared(&registry().upgraded()),
        declared(&new.local_conn()),
        "tables and indexes, with their text"
    );
}

#[test]
fn a_version_11_registry_keeps_its_tenants_and_gains_no_counter() {
    let old = registry();
    let before = rows(&old.raw(), "SELECT * FROM tenant");
    let conn = old.upgraded();
    assert_eq!(
        rows(&conn, "SELECT * FROM tenant"),
        before,
        "every tenant row"
    );
    assert!(
        !tables(&conn).contains(&"tenant_usage".to_owned()),
        "the counter is a tenant catalog's, not the registry's"
    );
}

#[test]
fn a_limit_is_taken_once_a_tenant_and_name() {
    let conn = registry().upgraded();
    conn.execute_batch(
        "INSERT INTO tenant_limit (tenant, name, value) VALUES (x'a1', 'rate', '1')",
    )
    .expect("one row");
    let again = conn
        .execute_batch("INSERT INTO tenant_limit (tenant, name, value) VALUES (x'a1', 'rate', '2')")
        .expect_err("a second row of the name");
    assert!(
        again.to_string().contains("UNIQUE"),
        "the key refuses it: {again}"
    );
}

#[test]
fn an_upgraded_registry_s_limits_read_back_through_the_registry() {
    let old = registry();
    drop(old.upgraded());
    let Old { dir, key } = old;
    let registry = LocalRegistry::open(dir.path(), key).expect("opens");
    assert_eq!(
        registry.snapshot().expect("reads").all_limits(),
        Ok(Vec::new()),
        "an empty table reads as no limits"
    );
}

/// The version this file's catalogs are made at: the one before the
/// counter's.
const BEFORE: i64 = TENANT_USAGE_VERSION - 1;

/// `before`, the lines of `declared` for a tenant catalog made before
/// version 12, with the line version 12's table adds, in name order.
pub(super) fn with_usage(mut before: Vec<String>) -> Vec<String> {
    let line = format!(
        "table|tenant_usage|tenant_usage|{}",
        TENANT_USAGE.trim().trim_end_matches(';')
    );
    let name = |l: &str| l.split('|').nth(1).unwrap_or("").to_owned();
    let at = before
        .iter()
        .position(|l| name(l).as_str() > "tenant_usage")
        .unwrap_or(before.len());
    before.insert(at, line);
    before
}

/// `before`, the table names of a tenant catalog made before version 12,
/// with the counter's, in name order.
pub(super) fn with_usage_table(mut before: Vec<String>) -> Vec<String> {
    before.push("tenant_usage".to_owned());
    before.sort();
    before
}

/// A version-11 tenant catalog.
fn tenant() -> Old {
    Old::at(BEFORE, &[TENANT_V4, AUDIT_V5, COUNTED_COLUMN])
}

fn usage_rows(conn: &Connection) -> Vec<String> {
    rows(
        conn,
        "SELECT only, bytes, versions, vcons FROM tenant_usage",
    )
}

// What must work.

#[test]
fn the_counter_is_version_12_before_this_builds_last() {
    assert_eq!(
        TENANT_USAGE_VERSION, 12,
        "a catalog at version 12 has the counter, so its number does not move"
    );
    assert_eq!(
        super::AUDIT_TREE_VERSION,
        TENANT_USAGE_VERSION + 1,
        "the hash tree is the version after it"
    );
}

#[test]
fn a_version_11_tenant_catalog_gains_the_counter_and_then_the_tree() {
    let old = tenant();
    let before = declared(&old.raw());
    let conn = old.upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "the number");
    assert_eq!(
        declared(&conn),
        super::v14_tests::with_consent(super::v13_tests::with_tree(with_usage(before))),
        "the counter's table, then version 13's hash tree"
    );
}

#[test]
fn an_upgraded_tenant_is_not_counted_yet() {
    let conn = tenant().upgraded();
    assert!(usage_rows(&conn).is_empty(), "no row: not counted yet");
}

#[test]
fn a_counter_row_is_taken_after_the_upgrade() {
    let conn = tenant().upgraded();
    conn.execute(
        "INSERT INTO tenant_usage (only, bytes, versions, vcons) VALUES (1, 10, 2, 1)",
        [],
    )
    .expect("a counter row");
    assert_eq!(usage_rows(&conn), ["1|10|2|1"], "the row as written");
}

// What must be refused.

#[test]
fn a_second_counter_row_is_refused() {
    let conn = tenant().upgraded();
    conn.execute(
        "INSERT INTO tenant_usage (only, bytes, versions, vcons) VALUES (1, 0, 0, 0)",
        [],
    )
    .expect("the first row");
    assert!(
        conn.execute(
            "INSERT INTO tenant_usage (only, bytes, versions, vcons) VALUES (2, 0, 0, 0)",
            [],
        )
        .is_err(),
        "only 1 is a counter row's key"
    );
}

#[test]
fn a_negative_count_is_refused() {
    let conn = tenant().upgraded();
    for (column, values) in [
        ("bytes", "(1, -1, 0, 0)"),
        ("versions", "(1, 0, -1, 0)"),
        ("vcons", "(1, 0, 0, -1)"),
    ] {
        assert!(
            conn.execute(
                &format!("INSERT INTO tenant_usage (only, bytes, versions, vcons) VALUES {values}"),
                [],
            )
            .is_err(),
            "a negative {column} is refused"
        );
    }
}

// The edges.

#[test]
fn opening_an_upgraded_tenant_catalog_again_changes_nothing() {
    let old = tenant();
    let first = declared(&old.upgraded());
    assert_eq!(
        declared(&old.upgraded()),
        first,
        "the second open changes nothing"
    );
}

#[test]
fn a_catalog_with_no_version_table_gains_no_counter() {
    let old = Old::at(BEFORE, &[AUDIT_V5, COUNTED_COLUMN]);
    let mut before = tables(&old.raw());
    let conn = old.upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "the number");
    before.extend(["audit_chain", "audit_checkpoint", "audit_signing_key"].map(str::to_owned));
    before.sort();
    assert_eq!(
        tables(&conn),
        before,
        "no counter where no versions are kept; version 13's tree tables only"
    );
}
