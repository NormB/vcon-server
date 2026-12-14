// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The upgrade to schema version 16, tested from catalogs made as schema
//! version 15 made them: a tenant catalog as this build makes one, with
//! the four columns of an audit record's purpose and signer taken off the
//! audit table and the version put back to 15, and server.sqlite as
//! `v13_tests` builds it.
//!
//! Version 16 adds `purpose`, `signer_kid`, `signer_alg` and
//! `signer_check` to every audit log, NULL for every record there is. No
//! record is changed and none is hashed again: the leaves stored before
//! the upgrade, pinned here from a program that did not run this code, are
//! the leaves of the same records after it.

use super::v5_tests::{Old, declared, number, rows, version};
use super::{AUDIT_DETAIL_VERSION, AUDIT_FINGERPRINT_VERSION, SCHEMA_VERSION};
use crate::audit::{self, Action, Actor, Entry, chain};
use crate::backend::local::TABLES;
use crate::ids::{KeyId, VersionId};

/// The stored leaves of two records of `audit::testing::LOG`, a read at
/// place 0 and a create at place 1, as release 0.4.22 computed them:
/// SHA-256 of 0x00 and the record's bytes in version 1 of the form, found
/// by a separate program written from the form's description.
const READ_LEAF: &str = "53ed8a30a4427b6692b896a1c1b506f8c232fe5d908ad67b2f8d0eba5214d067";
const CREATE_LEAF: &str = "5f29c4cf86b88b6d329074148e587bd7a3ecaef8125149bf0781619623aed4d7";

const TARGET: &str = "urn:uuid:0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";

/// The audit table as version 15 declared it: a new catalog's, less the
/// column of version 17 and the four columns of version 16.
pub(super) const WITHOUT_DETAIL: &str = "ALTER TABLE audit DROP COLUMN fingerprint;
ALTER TABLE audit DROP COLUMN signer_check;
ALTER TABLE audit DROP COLUMN signer_alg;
ALTER TABLE audit DROP COLUMN signer_kid;
ALTER TABLE audit DROP COLUMN purpose;";

fn schema() -> String {
    format!(
        "{TABLES}{}{}{}",
        super::PACK_TABLES,
        super::TENANT_USAGE,
        audit::SCHEMA
    )
}

/// The two records, as rows of a version 15 log, each with its leaf.
fn old_rows() -> String {
    format!(
        "INSERT INTO audit (at, actor, action, target, version, status, count, counted, n, leaf)
         VALUES
         ('2026-11-27T05:00:00Z', '0101010101010101', 'read', '{TARGET}',
          '0198a1b2c3d47e5f8a9b0c1d2e3f4a5b', 200, 1, 0, 0, x'{READ_LEAF}'),
         ('2026-11-27T05:00:01Z', '0101010101010101', 'create', '{TARGET}',
          '0198a1b2c3d47e5f8a9b0c1d2e3f4a5c', 201, 1, 0, 1, x'{CREATE_LEAF}');"
    )
}

/// A tenant catalog at version 15 holding the two records.
fn tenant() -> Old {
    Old::at(
        AUDIT_DETAIL_VERSION - 1,
        &[&schema(), WITHOUT_DETAIL, &old_rows()],
    )
}

fn entry(action: Action, status: u16) -> Entry {
    Entry {
        actor: Actor::Key(KeyId([1; 8])),
        action,
        target: Some(TARGET.to_owned()),
        version: Some(VersionId::generate()),
        status,
    }
}

#[test]
fn the_audit_detail_is_version_16_before_the_fingerprint() {
    assert_eq!(AUDIT_DETAIL_VERSION, 16, "a catalog at 16 has the columns");
    assert_eq!(
        AUDIT_FINGERPRINT_VERSION,
        AUDIT_DETAIL_VERSION + 1,
        "the fingerprint is the version after it"
    );
}

#[test]
fn a_version_15_log_gains_four_empty_columns_and_keeps_its_rows() {
    let old = tenant();
    let text = "SELECT seq, at, actor, action, target, version, status, count, counted, n,
                       hex(leaf), closes FROM audit ORDER BY seq";
    let before = rows(&old.raw(), text);
    let conn = old.upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    assert_eq!(rows(&conn, text), before, "every row as it was");
    assert_eq!(
        number(
            &conn,
            "SELECT count(*) FROM audit WHERE purpose IS NULL AND signer_kid IS NULL
             AND signer_alg IS NULL AND signer_check IS NULL"
        ),
        2,
        "no record has a purpose or a signer"
    );
}

#[test]
fn the_leaves_stored_before_the_upgrade_are_the_leaves_of_the_same_records_after_it() {
    let conn = tenant().upgraded();
    let lines = audit::testing::exported(&conn, None);
    assert_eq!(lines.len(), 2, "the two records are exported: {lines:?}");
    assert!(
        lines
            .iter()
            .all(|l| l.get("purpose").is_none() && l.get("signer").is_none()),
        "a record that has neither exports neither: {lines:?}"
    );
    assert_eq!(
        audit::testing::leaves_of(&lines, audit::testing::LOG),
        2,
        "both leaves are the leaves of this build's form"
    );
    assert_eq!(
        [lines[0]["leaf"].as_str(), lines[1]["leaf"].as_str()],
        [Some(READ_LEAF), Some(CREATE_LEAF)],
        "and they are the pinned ones"
    );
}

#[test]
fn a_record_written_after_the_upgrade_states_its_purpose_and_signer_and_has_its_leaf() {
    let conn = tenant().upgraded();
    let signer = chain::Signer {
        kid: "key-1".to_owned(),
        alg: "ES256".to_owned(),
        check: Some(chain::Check::Verified),
    };
    let now = time::macros::datetime!(2026-11-27 05:01:00 UTC);
    audit::record_with(
        &conn,
        audit::testing::LOG,
        &entry(Action::Read, 200),
        chain::Detail {
            purpose: Some("support"),
            ..chain::Detail::NONE
        },
        now,
    )
    .expect("a read with a purpose");
    audit::record_with(
        &conn,
        audit::testing::LOG,
        &entry(Action::Create, 201),
        chain::Detail {
            signer: Some(&signer),
            ..chain::Detail::NONE
        },
        now,
    )
    .expect("a create with a signer");
    audit::record(&conn, audit::testing::LOG, &entry(Action::Read, 200), now)
        .expect("a read with neither");
    let lines = audit::testing::exported(&conn, Some(2));
    assert_eq!(lines.len(), 3, "three new records: {lines:?}");
    assert_eq!(lines[0]["purpose"], "support", "the purpose");
    assert!(lines[0].get("signer").is_none(), "and no signer");
    assert_eq!(
        lines[1]["signer"],
        serde_json::json!({"kid": "key-1", "alg": "ES256", "check": "verified"}),
        "the signer"
    );
    assert!(lines[1].get("purpose").is_none(), "and no purpose");
    assert!(
        lines[2].get("purpose").is_none() && lines[2].get("signer").is_none(),
        "a record with neither states neither"
    );
    let all = audit::testing::exported(&conn, None);
    assert_eq!(
        audit::testing::leaves_of(&all, audit::testing::LOG),
        5,
        "every leaf of the five records, old and new, is one of this build's form"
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
fn a_registry_gains_the_columns_too() {
    let conn = super::v13_tests::registry().upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    assert_eq!(
        number(
            &conn,
            "SELECT count(*) FROM pragma_table_info('audit')
             WHERE name IN ('purpose', 'signer_kid', 'signer_alg', 'signer_check')"
        ),
        4,
        "server.sqlite's log has the four columns"
    );
}

#[test]
fn a_signer_check_other_than_the_two_words_is_refused_by_the_table() {
    let conn = tenant().upgraded();
    let refused = conn.execute(
        "UPDATE audit SET signer_kid = 'k', signer_alg = 'a', signer_check = 'maybe'
         WHERE seq = 1",
        [],
    );
    assert!(refused.is_err(), "a check is verified or unverified");
}
