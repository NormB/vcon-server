// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The upgrade to schema version 15, tested from catalogs made as schema
//! version 14 made them: a tenant catalog as this build makes one, with
//! the renewal column taken off the vcon table and the version put back
//! to 14, and server.sqlite as `v13_tests` builds it.
//!
//! Version 15 adds when each uuid was last renewed to a tenant catalog's
//! vcon table, as an INTEGER column that is NULL for every uuid there is.
//! Nothing else changes: no row is read or rewritten, and server.sqlite,
//! which has no vcon table, gains nothing.

use super::v5_tests::{Old, declared, number, rows, version};
use super::{AUDIT_DETAIL_VERSION, RENEWED_VERSION, SCHEMA_VERSION};
use crate::audit;
use crate::backend::local::TABLES;

const VCON_TEXT: &str = "SELECT uuid, current, hold, stored_at, consent FROM vcon ORDER BY uuid";

fn schema() -> String {
    format!(
        "{TABLES}{}{}{}",
        super::PACK_TABLES,
        super::TENANT_USAGE,
        audit::SCHEMA
    )
}

/// A tenant catalog at version 14: a new catalog's tables less the
/// renewal column, with the two uuids it holds (one held, one with a
/// consent record) and a version row for each.
fn tenant() -> Old {
    Old::at(
        RENEWED_VERSION - 1,
        &[
            &schema(),
            "INSERT INTO vcon (uuid, current, hold, stored_at, consent) VALUES
                 (x'01', x'a1', 1, 100, NULL), (x'02', x'a2', 0, 200, '{\"purposes\":[]}');
             ALTER TABLE vcon DROP COLUMN renewed_at;",
            super::v16_tests::WITHOUT_DETAIL,
        ],
    )
}

#[test]
fn the_renewal_time_is_version_15_before_the_audit_detail() {
    assert_eq!(RENEWED_VERSION, 15, "a catalog at 15 has the column");
    assert_eq!(
        AUDIT_DETAIL_VERSION,
        RENEWED_VERSION + 1,
        "the audit detail is the version after it"
    );
}

#[test]
fn a_version_14_tenant_catalog_gains_the_column_empty_and_keeps_its_rows() {
    let old = tenant();
    let before = rows(&old.raw(), VCON_TEXT);
    let conn = old.upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    assert_eq!(rows(&conn, VCON_TEXT), before, "every row as it was");
    assert_eq!(
        number(&conn, "SELECT count(*) FROM vcon WHERE renewed_at IS NULL"),
        2,
        "no uuid was renewed"
    );
}

#[test]
fn an_upgraded_catalog_declares_its_vcon_table_as_a_new_one_does() {
    let old = tenant();
    let upgraded = declared(&old.upgraded());
    let dir = tempfile::tempdir().expect("temp dir");
    let new = declared(
        &super::open(
            &dir.path().join("catalog.sqlite"),
            &crate::envelope::Key::generate().expect("key"),
            &schema(),
        )
        .expect("a new catalog"),
    );
    assert_eq!(
        upgraded, new,
        "the same tables and indexes, with their text"
    );
}

#[test]
fn a_time_set_after_the_upgrade_is_kept_for_its_uuid_alone() {
    let conn = tenant().upgraded();
    conn.execute("UPDATE vcon SET renewed_at = 300 WHERE uuid = x'01'", [])
        .expect("a time");
    assert_eq!(
        rows(&conn, "SELECT uuid, renewed_at FROM vcon ORDER BY uuid"),
        ["01|300", "02|NULL"],
        "the time of one uuid alone"
    );
}

#[test]
fn opening_an_upgraded_catalog_again_changes_nothing() {
    let old = tenant();
    let first = declared(&old.upgraded());
    assert_eq!(declared(&old.upgraded()), first, "the second open");
}

#[test]
fn a_registry_gains_no_vcon_table() {
    let old = super::v13_tests::registry();
    let conn = old.upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    assert_eq!(
        number(
            &conn,
            "SELECT count(*) FROM sqlite_master WHERE name = 'vcon'"
        ),
        0,
        "server.sqlite has no vcon table"
    );
}
