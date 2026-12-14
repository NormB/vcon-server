// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Schema version 19: each uuid's consent record, the column
//! `consent_sealed` of `vcon.vcon`. Each live test of the migration starts
//! from a database at version 18.

use super::super::super::schema::{MIGRATIONS, SCHEMA_VERSION, version_refusal};

/// The position of this version's migration.
const THIS: usize = 18;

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

// What must work.

#[test]
fn version_19_adds_the_sealed_consent_column_to_the_vcon_table() {
    assert_eq!(
        one_line(),
        "ALTER TABLE vcon.vcon ADD COLUMN consent_sealed bytea;",
        "one nullable column, and nothing else"
    );
}

#[test]
fn the_migration_says_no_row_is_read_sealed_or_rewritten() {
    assert!(
        comment().contains("no row is read, sealed or rewritten"),
        "why its time does not grow with a tenant: {}",
        comment()
    );
}

#[test]
fn the_binary_s_version_is_at_least_19() {
    assert!(
        usize::try_from(SCHEMA_VERSION).expect("positive") > THIS,
        "this binary's version: {SCHEMA_VERSION}"
    );
}

#[test]
fn the_how_to_says_what_version_19_changes_under_schema_versions() {
    let page = flat("../../website/content/docs/postgres-catalog.md");
    let (_, versions) = page
        .split_once(" ### Schema versions ")
        .expect("the how-to has the section Schema versions");
    assert!(
        versions.contains("Version 19 adds the column `consent_sealed` to `vcon`"),
        "version 19, in the section of the schema's versions"
    );
}

#[test]
fn the_status_page_names_version_19() {
    let page = flat("../../website/content/docs/status.md");
    assert!(
        page.contains("Version 19 adds the sealed column `consent_sealed` to `vcon`"),
        "in the entry of the PostgreSQL preview's schema version"
    );
}

// What must be refused.

#[test]
fn a_version_18_database_is_refused_with_the_command_that_upgrades_it() {
    let why = version_refusal(Some(18)).expect("refused");
    assert!(
        why.contains(&format!(
            "version 18, older than this binary's {SCHEMA_VERSION}"
        )) && why.contains("vcon-server migrate"),
        "the versions and the command: {why}"
    );
}

#[test]
fn version_19_drops_deletes_writes_and_grants_nothing() {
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
    use super::super::live::{Db, in_scope};
    use super::super::v8::on_a_server::{one, owner};
    use super::THIS;

    /// A tenant's scope.
    const TENANT: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";

    /// Another tenant's.
    const OTHER: &str = "b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2";

    /// A vCon row of tenant `tenant`, as version 18 wrote one.
    fn vcon(tenant: &str, mac: &str) -> String {
        format!(
            "INSERT INTO vcon.vcon (tenant, uuid_mac, uuid_sealed, stored_at) \
             VALUES ('\\x{tenant}', '\\x{mac}', '\\x02', 1)"
        )
    }

    async fn at_version_18() -> Db {
        let db = Db::fresh().await;
        assert_eq!(
            db.migrate_with(&MIGRATIONS[..THIS])
                .await
                .expect("version 18"),
            Migrated { from: 0, to: 18 },
            "the first eighteen migrations alone"
        );
        db
    }

    #[tokio::test]
    async fn a_version_18_database_is_brought_to_version_19() {
        let db = at_version_18().await;
        assert_eq!(
            db.migrate_with(&MIGRATIONS[..=THIS])
                .await
                .expect("version 19"),
            Migrated { from: 18, to: 19 },
            "the eighteenth migration alone"
        );
    }

    #[tokio::test]
    async fn a_vcon_of_version_18_keeps_its_row_and_has_no_record() {
        let db = at_version_18().await;
        let owner = owner(&db).await;
        in_scope(&owner, TENANT, &vcon(TENANT, "01"))
            .await
            .expect("a row");
        db.migrate_with(&MIGRATIONS[..=THIS])
            .await
            .expect("version 19");
        assert_eq!(
            one(
                &owner,
                TENANT,
                "SELECT encode(uuid_mac, 'hex') || ' ' || stored_at || ' ' || \
                 coalesce(encode(consent_sealed, 'hex'), 'NULL') FROM vcon.vcon"
            )
            .await,
            "01 1 NULL",
            "the row as it was, with no record"
        );
    }

    #[tokio::test]
    async fn the_application_role_sets_and_reads_the_column_within_its_tenant() {
        let db = at_version_18().await;
        let owner = owner(&db).await;
        for tenant in [TENANT, OTHER] {
            in_scope(&owner, tenant, &vcon(tenant, "01"))
                .await
                .expect("a row");
        }
        // The application role connects only to a database at this binary's
        // version, which keeps the column.
        db.migrate().await;
        let app = db.app().await;
        in_scope(
            &app,
            TENANT,
            "UPDATE vcon.vcon SET consent_sealed = '\\xabcd'",
        )
        .await
        .expect("the application role sets it");
        assert_eq!(
            one(
                &app,
                TENANT,
                "SELECT encode(consent_sealed, 'hex') FROM vcon.vcon"
            )
            .await,
            "abcd",
            "and reads it"
        );
        assert_eq!(
            one(
                &owner,
                OTHER,
                "SELECT coalesce(encode(consent_sealed, 'hex'), 'NULL') FROM vcon.vcon"
            )
            .await,
            "NULL",
            "another tenant's row is not changed: the policy holds each statement to its tenant"
        );
    }
}
