// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Schema version 23: the signatures and the public keys of the audit
//! checkpoints may be those of ML-DSA.

use super::super::super::schema::{MIGRATIONS, SCHEMA_VERSION, version_refusal};
use crate::audit::checkpoint::SignatureScheme;

/// The position of this version's migration.
const THIS: usize = 22;

/// The migration's statements as one line, every run of white space one
/// space.
fn one_line() -> String {
    MIGRATIONS[THIS]
        .lines()
        .filter(|line| !line.trim_start().starts_with("--"))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn version_23_takes_the_lengths_of_every_scheme() {
    let list = |len: fn(SignatureScheme) -> usize| {
        let lengths = SignatureScheme::ALL.map(|scheme| len(scheme).to_string());
        lengths.join(", ")
    };
    let line = one_line();
    for (table, column, lengths) in [
        (
            "audit_checkpoint",
            "signature",
            list(SignatureScheme::signature_len),
        ),
        (
            "admin_audit_checkpoint",
            "signature",
            list(SignatureScheme::signature_len),
        ),
        (
            "server_checkpoint",
            "signature",
            list(SignatureScheme::signature_len),
        ),
        (
            "audit_signing_key",
            "public",
            list(SignatureScheme::public_len),
        ),
        (
            "admin_audit_signing_key",
            "public",
            list(SignatureScheme::public_len),
        ),
    ] {
        let name = format!("{table}_{column}_check");
        assert!(
            line.contains(&format!(
                "ALTER TABLE vcon.{table} DROP CONSTRAINT {name}, ADD CONSTRAINT {name} \
                 CHECK (octet_length({column}) IN ({lengths}));"
            )),
            "{table}: {line}"
        );
    }
}

#[test]
fn a_version_22_database_is_refused_with_the_command_that_upgrades_it() {
    let why = version_refusal(Some(22)).expect("refused");
    assert!(
        why.contains(&format!(
            "version 22, older than this binary's {SCHEMA_VERSION}"
        )) && why.contains("vcon-server migrate"),
        "the versions and the command: {why}"
    );
}

#[cfg(feature = "backend-tests")]
mod on_a_server {
    use super::super::super::super::schema::{MIGRATIONS, Migrated};
    use super::super::live::Db;
    use super::super::v8::on_a_server::{one, owner};
    use super::THIS;

    #[tokio::test]
    async fn a_version_22_database_holds_each_table_to_the_new_lengths() {
        let db = Db::fresh().await;
        db.migrate_with(&MIGRATIONS[..THIS])
            .await
            .expect("version 22");
        let held = "SELECT string_agg(pg_get_constraintdef(oid), ' ' ORDER BY conname) \
                    FROM pg_constraint WHERE conname LIKE '%\\_signature\\_check' \
                    OR conname LIKE '%audit\\_signing\\_key\\_public\\_check'";
        let owner = owner(&db).await;
        let tenant = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
        assert!(
            !one(&owner, tenant, held).await.contains("3309"),
            "Ed25519 alone before"
        );
        assert_eq!(
            db.migrate_with(&MIGRATIONS[..=THIS])
                .await
                .expect("version 23"),
            Migrated { from: 22, to: 23 },
            "the twenty-third migration alone"
        );
        let after = one(&owner, tenant, held).await;
        assert_eq!(after.matches("3309").count(), 3, "signatures: {after}");
        assert_eq!(after.matches("1952").count(), 2, "public keys: {after}");
        assert_eq!(after.matches("CHECK").count(), 5, "one each: {after}");
    }
}
