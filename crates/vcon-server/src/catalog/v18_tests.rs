// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The upgrade to schema version 18, which lets the signatures and the
//! public keys of the audit checkpoints be those of ML-DSA. The catalogs it
//! starts from are declared as version 17 declared them, where each was
//! held to the length of Ed25519's.

use rusqlite::Connection;

use super::v5_tests::{Old, declared, number, rows, version};
use super::{AUDIT_FINGERPRINT_VERSION, AUDIT_SIGNATURES_VERSION, SCHEMA_VERSION};
use crate::audit::{self, server};
use crate::backend::local::TABLES;

/// `text` as version 17 had it.
fn before(text: &str) -> String {
    let old = text
        .replace("IN (64, 2420, 3309, 4627)", "= 64")
        .replace("IN (32, 1312, 1952, 2592)", "= 32");
    assert_ne!(old, text, "this build's text has both checks");
    old
}

fn schema() -> String {
    format!(
        "{TABLES}{}{}{}",
        super::PACK_TABLES,
        super::TENANT_USAGE,
        audit::SCHEMA
    )
}

const LOG_ROWS: &str = "
INSERT INTO audit_checkpoint VALUES (3, x'aa', x'bb', randomblob(64), randomblob(16), 'then');
INSERT INTO audit_checkpoint VALUES (9, x'cc', x'dd', randomblob(64), randomblob(16), 'later');
INSERT INTO audit_signing_key VALUES (0, randomblob(16), randomblob(32), randomblob(32));
";

fn tenant() -> Old {
    Old::at(AUDIT_FINGERPRINT_VERSION, &[&before(&schema()), LOG_ROWS])
}

/// Every row of the tables of the checkpoints and the keys.
fn signed(conn: &Connection) -> Vec<String> {
    let mut all = rows(
        conn,
        "SELECT n, hex(frontier), hex(payload), hex(signature), hex(key_id), at
         FROM audit_checkpoint ORDER BY n",
    );
    all.extend(rows(
        conn,
        "SELECT ordinal, hex(key_id), hex(public), hex(seed) FROM audit_signing_key",
    ));
    all
}

#[test]
fn it_is_the_newest_version() {
    assert_eq!(AUDIT_SIGNATURES_VERSION, 18, "its number does not move");
    assert_eq!(SCHEMA_VERSION, AUDIT_SIGNATURES_VERSION, "the newest");
}

#[test]
fn an_upgraded_log_keeps_its_checkpoints_and_keys_and_is_declared_as_a_new_one() {
    let old = tenant();
    let held = signed(&old.raw());
    assert_eq!(held.len(), 3, "two checkpoints and a key");
    let conn = old.upgraded();
    assert_eq!(version(&conn), SCHEMA_VERSION, "upgraded");
    assert_eq!(signed(&conn), held, "every row as it was");
    let dir = tempfile::tempdir().expect("temp dir");
    let key = crate::envelope::Key::generate().expect("key");
    let new = super::open(&dir.path().join("catalog.sqlite"), &key, &schema());
    assert_eq!(
        declared(&conn),
        declared(&new.expect("a new catalog")),
        "the same tables and indexes, with their text"
    );
}

#[test]
fn an_upgraded_log_takes_the_lengths_of_every_scheme_and_no_other() {
    let conn = tenant().upgraded();
    let checkpoint = |len: usize| {
        let len = i64::try_from(len).expect("small");
        conn.execute(
            "INSERT INTO audit_checkpoint VALUES (?1, x'', x'', zeroblob(?1), zeroblob(16), '')",
            [len],
        )
    };
    let key = |len: usize| {
        let len = i64::try_from(len).expect("small");
        conn.execute(
            "INSERT INTO audit_signing_key VALUES (?1, randomblob(16), zeroblob(?1), zeroblob(32))",
            [len],
        )
    };
    for scheme in audit::checkpoint::SignatureScheme::ALL {
        checkpoint(scheme.signature_len()).expect("a signature");
        key(scheme.public_len()).expect("a public key");
        assert!(
            checkpoint(scheme.signature_len() + 1).is_err(),
            "{scheme:?}"
        );
        assert!(key(scheme.public_len() + 1).is_err(), "{scheme:?}");
    }
}

#[test]
fn an_upgraded_registry_keeps_its_server_checkpoints_and_takes_longer_signatures() {
    let old = Old::at(
        AUDIT_FINGERPRINT_VERSION,
        &[
            super::v5_tests::REGISTRY_V4,
            &before(audit::SCHEMA),
            &before(server::SERVER_TABLES),
            "INSERT INTO server_checkpoint
             VALUES (1, x'aa', randomblob(64), randomblob(16), 'then', zeroblob(57))",
        ],
    );
    let all = "SELECT n, hex(payload), hex(signature), hex(key_id), at, hex(covered)
               FROM server_checkpoint";
    let held = rows(&old.raw(), all);
    let conn = old.upgraded();
    assert_eq!(rows(&conn, all), held, "the row as it was");
    conn.execute(
        "INSERT INTO server_checkpoint
         VALUES (2, x'aa', zeroblob(3309), zeroblob(16), 'now', zeroblob(57))",
        [],
    )
    .expect("a signature of ML-DSA-65");
    assert_eq!(
        number(
            &conn,
            "SELECT count(*) FROM sqlite_master WHERE name LIKE '%_17'"
        ),
        0,
        "no table of the upgrade is left"
    );
    assert_eq!(
        number(&conn, "SELECT count(*) FROM audit_signing_key"),
        0,
        "its own log's tables are made again too"
    );
}
