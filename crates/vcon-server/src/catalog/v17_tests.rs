// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The upgrade to schema version 17, tested from catalogs made as schema
//! version 16 made them: a tenant catalog as this build makes one, with
//! the column of an audit record's fingerprint taken off the audit table
//! and the version put back to 16, and server.sqlite as `v13_tests`
//! builds it.
//!
//! Version 17 adds `fingerprint` to every audit log, NULL for every record
//! there is. No record is changed and none is hashed again: the leaves
//! stored before the upgrade, of version 1 and version 2 of the form and
//! pinned here from a program that did not run this code, are the leaves
//! of the same records after it.

use super::v5_tests::{Old, declared, number, rows, version};
use super::{AUDIT_FINGERPRINT_VERSION, SCHEMA_VERSION};
use crate::audit::{self, Action, Actor, Entry, chain};
use crate::backend::local::TABLES;
use crate::ids::{KeyId, VersionId};

/// The stored leaves of three records of `audit::testing::LOG`: a read at
/// place 0 and a create at place 1, as release 0.4.22 computed them
/// (version 1 of the form), and a read at place 2 that named the purpose
/// `support` (version 2), each SHA-256 of 0x00 and the record's bytes,
/// found by a separate program written from the form's description.
const READ_LEAF: &str = "53ed8a30a4427b6692b896a1c1b506f8c232fe5d908ad67b2f8d0eba5214d067";
const CREATE_LEAF: &str = "5f29c4cf86b88b6d329074148e587bd7a3ecaef8125149bf0781619623aed4d7";
const PURPOSE_LEAF: &str = "850f303de15972d352bd61009a6d71f667fd7ea65ce5472651105014ecdefc15";

const TARGET: &str = "urn:uuid:0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";

/// A fingerprint as an `erase_party` record states it: the id of the key,
/// a colon, and the HMAC in hex. Its value is not checked by the log.
const FINGERPRINT: &str =
    "0123456789abcdef:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

/// The audit table as version 16 declared it: a new catalog's, less the
/// column of version 17.
pub(super) const WITHOUT_FINGERPRINT: &str = "ALTER TABLE audit DROP COLUMN fingerprint;";

fn schema() -> String {
    format!(
        "{TABLES}{}{}{}",
        super::PACK_TABLES,
        super::TENANT_USAGE,
        audit::SCHEMA
    )
}

/// The three records, as rows of a version 16 log, each with its leaf.
fn old_rows() -> String {
    format!(
        "INSERT INTO audit (at, actor, action, target, version, status, count, counted, n, leaf,
                            purpose)
         VALUES
         ('2026-11-27T05:00:00Z', '0101010101010101', 'read', '{TARGET}',
          '0198a1b2c3d47e5f8a9b0c1d2e3f4a5b', 200, 1, 0, 0, x'{READ_LEAF}', NULL),
         ('2026-11-27T05:00:01Z', '0101010101010101', 'create', '{TARGET}',
          '0198a1b2c3d47e5f8a9b0c1d2e3f4a5c', 201, 1, 0, 1, x'{CREATE_LEAF}', NULL),
         ('2026-11-27T05:00:02Z', '0101010101010101', 'read', '{TARGET}',
          '0198a1b2c3d47e5f8a9b0c1d2e3f4a5c', 200, 1, 0, 2, x'{PURPOSE_LEAF}', 'support');"
    )
}

/// A tenant catalog at version 16 holding the three records.
fn tenant() -> Old {
    Old::at(
        AUDIT_FINGERPRINT_VERSION - 1,
        &[&schema(), WITHOUT_FINGERPRINT, &old_rows()],
    )
}

fn erasure() -> Entry {
    Entry {
        actor: Actor::Key(KeyId([1; 8])),
        action: Action::EraseParty,
        target: Some(format!("{TARGET}/0")),
        version: Some(VersionId::generate()),
        status: 200,
    }
}

#[test]
fn the_fingerprint_is_version_17_and_this_builds_last() {
    assert_eq!(
        AUDIT_FINGERPRINT_VERSION, 17,
        "a catalog at 17 has the column"
    );
    assert_eq!(
        SCHEMA_VERSION, AUDIT_FINGERPRINT_VERSION,
        "the newest change"
    );
}

#[test]
fn a_version_16_log_gains_one_empty_column_and_keeps_its_rows() {
    let old = tenant();
    let text = "SELECT seq, at, actor, action, target, version, status, count, counted, n,
                       hex(leaf), closes, purpose FROM audit ORDER BY seq";
    let before = rows(&old.raw(), text);
    let conn = old.upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    assert_eq!(rows(&conn, text), before, "every row as it was");
    assert_eq!(
        number(
            &conn,
            "SELECT count(*) FROM audit WHERE fingerprint IS NULL"
        ),
        3,
        "no record has a fingerprint"
    );
}

#[test]
fn the_leaves_of_both_earlier_forms_are_the_leaves_of_the_same_records_after_it() {
    let conn = tenant().upgraded();
    let lines = audit::testing::exported(&conn, None);
    assert_eq!(lines.len(), 3, "the three records are exported: {lines:?}");
    assert!(
        lines.iter().all(|l| l.get("fingerprint").is_none()),
        "a record that has no fingerprint exports none: {lines:?}"
    );
    assert_eq!(
        audit::testing::leaves_of(&lines, audit::testing::LOG),
        3,
        "every leaf is a leaf of this build's forms"
    );
    assert_eq!(
        [
            lines[0]["leaf"].as_str(),
            lines[1]["leaf"].as_str(),
            lines[2]["leaf"].as_str()
        ],
        [Some(READ_LEAF), Some(CREATE_LEAF), Some(PURPOSE_LEAF)],
        "and they are the pinned ones"
    );
}

#[test]
fn a_record_written_after_the_upgrade_states_its_fingerprint_and_has_its_leaf() {
    let conn = tenant().upgraded();
    let now = time::macros::datetime!(2026-11-27 05:01:00 UTC);
    audit::record_with(
        &conn,
        audit::testing::LOG,
        &erasure(),
        chain::Detail {
            fingerprint: Some(FINGERPRINT),
            ..chain::Detail::NONE
        },
        now,
    )
    .expect("an erasure with a fingerprint");
    audit::record(&conn, audit::testing::LOG, &erasure(), now)
        .expect("an erasure without one, as a refusal is written");
    let lines = audit::testing::exported(&conn, Some(3));
    assert_eq!(lines.len(), 2, "two new records: {lines:?}");
    assert_eq!(lines[0]["fingerprint"], FINGERPRINT, "the fingerprint");
    assert!(
        lines[0].get("purpose").is_none() && lines[0].get("signer").is_none(),
        "and neither a purpose nor a signer: {lines:?}"
    );
    assert!(
        lines[1].get("fingerprint").is_none(),
        "a record without a fingerprint states none: {lines:?}"
    );
    let all = audit::testing::exported(&conn, None);
    assert_eq!(
        audit::testing::leaves_of(&all, audit::testing::LOG),
        5,
        "every leaf of the five records, old and new, is one of this build's forms"
    );
}

#[test]
fn an_upgraded_catalog_declares_its_audit_table_as_a_new_one_does() {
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
fn opening_an_upgraded_catalog_again_changes_nothing() {
    let old = tenant();
    let first = declared(&old.upgraded());
    assert_eq!(declared(&old.upgraded()), first, "the second open");
}

#[test]
fn a_registry_gains_the_column_too() {
    let conn = super::v13_tests::registry().upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    assert_eq!(
        number(
            &conn,
            "SELECT count(*) FROM pragma_table_info('audit') WHERE name = 'fingerprint'"
        ),
        1,
        "server.sqlite's log has the column"
    );
}
