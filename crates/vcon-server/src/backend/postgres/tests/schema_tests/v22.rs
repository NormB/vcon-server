// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Schema version 22: the fingerprint of the party an erasure erased, one
//! column of `vcon.audit` and of `vcon.admin_audit`. Each live test of the
//! migration starts from a database at version 21.

use super::super::super::schema::{MIGRATIONS, SCHEMA_VERSION, version_refusal};

/// The position of this version's migration.
const THIS: usize = 21;

/// This version's migration, or a panic that says there is none.
fn text() -> &'static str {
    assert!(
        MIGRATIONS.len() > THIS,
        "there are {} migrations",
        MIGRATIONS.len()
    );
    MIGRATIONS[THIS]
}

/// The migration's statements as one line, every run of white space one
/// space.
fn one_line() -> String {
    text()
        .lines()
        .filter(|line| !line.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The migration's comment as one line, without the comment marks.
fn comment() -> String {
    text()
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("--"))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

// What must work.

#[test]
fn version_22_adds_the_column_to_both_audit_tables() {
    let line = one_line();
    for table in ["vcon.audit", "vcon.admin_audit"] {
        assert!(
            line.contains(&format!("ALTER TABLE {table} ADD COLUMN fingerprint text;")),
            "{table} gains the nullable column: {line}"
        );
    }
}

#[test]
fn the_migration_says_no_row_is_read_hashed_or_rewritten() {
    assert!(
        comment().contains("No row is read, hashed or rewritten"),
        "why its time does not grow with a log: {}",
        comment()
    );
}

#[test]
fn the_binary_s_version_is_at_least_22() {
    assert!(
        usize::try_from(SCHEMA_VERSION).expect("positive") > THIS,
        "this binary's version: {SCHEMA_VERSION}"
    );
}

/// A file of the repository as one line, every run of white space one
/// space.
fn flat(path: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_how_to_says_what_version_22_changes_under_schema_versions() {
    let page = flat("../../website/content/docs/postgres-catalog.md");
    let (_, versions) = page
        .split_once(" ### Schema versions ")
        .expect("the how-to has the section Schema versions");
    assert!(
        versions
            .contains("Version 22 adds the column `fingerprint` to `audit` and to `admin_audit`"),
        "version 22, in the section of the schema's versions"
    );
}

#[test]
fn the_status_page_names_version_22() {
    let page = flat("../../website/content/docs/status.md");
    assert!(
        page.contains("Version 22 adds the column `fingerprint` to `audit` and `admin_audit`"),
        "in the entry of the PostgreSQL preview's schema version"
    );
}

// What must be refused.

#[test]
fn a_version_21_database_is_refused_with_the_command_that_upgrades_it() {
    let why = version_refusal(Some(21)).expect("refused");
    assert!(
        why.contains(&format!(
            "version 21, older than this binary's {SCHEMA_VERSION}"
        )) && why.contains("vcon-server migrate"),
        "the versions and the command: {why}"
    );
}

#[test]
fn version_22_drops_deletes_writes_and_grants_nothing() {
    let line = one_line();
    for word in [
        "DROP", "DELETE", "TRUNCATE", "UPDATE", "INSERT", "GRANT", "POLICY",
    ] {
        assert!(
            !line.contains(word),
            "{word} is not in the migration: {line}"
        );
    }
}

#[cfg(feature = "backend-tests")]
mod on_a_server {
    use super::super::super::super::schema::{MIGRATIONS, Migrated};
    use super::super::live::Db;
    use super::super::v8::on_a_server::{one, owner};
    use super::THIS;

    /// A tenant's scope.
    const TENANT: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";

    #[tokio::test]
    async fn a_version_21_database_is_brought_to_version_22_with_the_column_of_both_logs() {
        let db = Db::fresh().await;
        assert_eq!(
            db.migrate_with(&MIGRATIONS[..THIS])
                .await
                .expect("version 21"),
            Migrated { from: 0, to: 21 },
            "the first twenty-one migrations alone"
        );
        assert_eq!(
            db.migrate_with(&MIGRATIONS[..=THIS])
                .await
                .expect("version 22"),
            Migrated { from: 21, to: 22 },
            "the twenty-second migration alone"
        );
        let owner = owner(&db).await;
        for table in ["audit", "admin_audit"] {
            assert_eq!(
                one(
                    &owner,
                    TENANT,
                    &format!(
                        "SELECT count(*)::text FROM information_schema.columns \
                         WHERE table_schema = 'vcon' AND table_name = '{table}' \
                         AND column_name = 'fingerprint'"
                    )
                )
                .await,
                "1",
                "{table} has the column"
            );
        }
    }
}
