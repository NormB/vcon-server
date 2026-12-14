// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The upgrade to schema version 14, tested from catalogs made as schema
//! version 13 made them: a tenant catalog as this build makes one, with
//! the consent column taken off the vcon table and the version put back
//! to 13, and server.sqlite as `v13_tests` builds it.
//!
//! Version 14 adds each uuid's consent record to a tenant catalog's vcon
//! table, as a TEXT column that is NULL for every uuid there is. Nothing
//! else changes: no row is read or rewritten, and server.sqlite, which has
//! no vcon table, gains nothing.

use super::v5_tests::{Old, declared, number, rows, version};
use super::{CONSENT_VERSION, RENEWED_VERSION, SCHEMA_VERSION};
use crate::audit;
use crate::backend::local::TABLES;

/// A tenant catalog at version 13: a new catalog's tables less the
/// consent column, with the two uuids it holds (one held, one not) and a
/// version row for each.
fn tenant() -> Old {
    let schema = format!(
        "{TABLES}{}{}{}",
        super::PACK_TABLES,
        super::TENANT_USAGE,
        audit::SCHEMA
    );
    Old::at(
        CONSENT_VERSION - 1,
        &[
            &schema,
            "INSERT INTO vcon (uuid, current, hold, stored_at) VALUES
                 (x'01', x'a1', 1, 100), (x'02', x'a2', 0, 200);
             ALTER TABLE vcon DROP COLUMN renewed_at;
             ALTER TABLE vcon DROP COLUMN consent;",
            super::v16_tests::WITHOUT_DETAIL,
        ],
    )
}

#[test]
fn the_consent_record_is_version_14_before_this_builds_last() {
    assert_eq!(CONSENT_VERSION, 14, "a catalog at 14 has the column");
    assert_eq!(
        RENEWED_VERSION,
        CONSENT_VERSION + 1,
        "the renewal time is the version after it"
    );
}

#[test]
fn a_version_13_tenant_catalog_gains_the_column_empty_and_keeps_its_rows() {
    let old = tenant();
    let before = rows(
        &old.raw(),
        "SELECT uuid, current, hold, stored_at FROM vcon ORDER BY uuid",
    );
    let conn = old.upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    assert_eq!(
        rows(
            &conn,
            "SELECT uuid, current, hold, stored_at FROM vcon ORDER BY uuid"
        ),
        before,
        "every row as it was"
    );
    assert_eq!(
        number(&conn, "SELECT count(*) FROM vcon WHERE consent IS NULL"),
        2,
        "no uuid has a record"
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
            &format!(
                "{TABLES}{}{}{}",
                super::PACK_TABLES,
                super::TENANT_USAGE,
                audit::SCHEMA
            ),
        )
        .expect("a new catalog"),
    );
    assert_eq!(
        upgraded, new,
        "the same tables and indexes, with their text"
    );
}

#[test]
fn a_record_set_after_the_upgrade_is_kept() {
    let conn = tenant().upgraded();
    conn.execute(
        "UPDATE vcon SET consent = '{\"purposes\":[\"a\"],\"scope\":\"full\"}' WHERE uuid = x'01'",
        [],
    )
    .expect("a record");
    assert_eq!(
        rows(&conn, "SELECT uuid, consent FROM vcon ORDER BY uuid"),
        ["01|{\"purposes\":[\"a\"],\"scope\":\"full\"}", "02|NULL"],
        "the record of one uuid alone"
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

/// `with_tree`'s catalog text, as the upgrades to versions 14 and 15 leave
/// it: the vcon table's text ends with the consent column and then the
/// renewal column, as SQLite writes an added column. Nothing else changes.
pub(super) fn with_consent(before: Vec<String>) -> Vec<String> {
    before
        .into_iter()
        .map(|line| {
            if line.starts_with("table|vcon|vcon|") {
                let kept = line
                    .strip_suffix("\n)")
                    .unwrap_or_else(|| panic!("the old vcon table ends so: {line}"));
                format!("{kept}\n, consent TEXT, renewed_at INTEGER)")
            } else {
                line
            }
        })
        .collect()
}
