// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Schema version 17: each tenant's storage counter, the table
//! `tenant_usage`, for the storage quota, and the registry's table of each
//! tenant's own limits, `tenant_limit`. Each live test of the migration
//! starts from a database at version 16.

use super::super::super::schema::{MIGRATIONS, SCHEMA_VERSION, version_refusal};

/// The position of this version's migration.
const THIS: usize = 16;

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
fn version_17_makes_the_table_of_each_tenant_s_counter() {
    assert!(
        one_line().contains(
            "CREATE TABLE vcon.tenant_usage ( tenant bytea PRIMARY KEY, \
             bytes bigint NOT NULL CHECK (bytes >= 0), \
             versions bigint NOT NULL CHECK (versions >= 0), \
             vcons bigint NOT NULL CHECK (vcons >= 0) );"
        ),
        "one row a tenant, three counts that are never negative: {}",
        one_line()
    );
}

#[test]
fn the_counter_s_rows_are_held_to_their_tenant() {
    let line = one_line();
    for statement in [
        "ALTER TABLE vcon.tenant_usage ENABLE ROW LEVEL SECURITY;",
        "ALTER TABLE vcon.tenant_usage FORCE ROW LEVEL SECURITY;",
        "CREATE POLICY tenant_rows ON vcon.tenant_usage USING (tenant = vcon.tenant()) \
         WITH CHECK (tenant = vcon.tenant());",
    ] {
        assert!(line.contains(statement), "{statement}: {line}");
    }
}

#[test]
fn the_application_role_keeps_the_counter_and_the_limits() {
    let line = one_line();
    for table in ["tenant_usage", "tenant_limit"] {
        assert!(
            line.contains(&format!(
                "GRANT SELECT, INSERT, UPDATE, DELETE ON vcon.{table} TO vcon_app;"
            )),
            "the grant on {table}: {line}"
        );
    }
    assert_eq!(line.matches("GRANT").count(), 2, "and no other grant");
}

#[test]
fn version_17_makes_the_table_of_each_tenant_s_limits() {
    assert!(
        one_line().contains(
            "CREATE TABLE vcon.tenant_limit ( tenant bytea NOT NULL, \
             name text NOT NULL, value_sealed bytea NOT NULL, \
             PRIMARY KEY (tenant, name) );"
        ),
        "one sealed value a tenant and name: {}",
        one_line()
    );
}

#[test]
fn the_limits_are_the_registry_s_rows() {
    let line = one_line();
    for statement in [
        "ALTER TABLE vcon.tenant_limit ENABLE ROW LEVEL SECURITY;",
        "ALTER TABLE vcon.tenant_limit FORCE ROW LEVEL SECURITY;",
        "CREATE POLICY registry_rows ON vcon.tenant_limit USING (vcon.in_registry() = \
         (tenant IS NOT NULL)) WITH CHECK (vcon.in_registry());",
    ] {
        assert!(line.contains(statement), "{statement}: {line}");
    }
}

#[test]
fn the_migration_says_a_tenant_does_not_set_its_own_limits() {
    assert!(
        comment().contains("a tenant does not set its own limits"),
        "why the limits are the registry's: {}",
        comment()
    );
}

#[test]
fn the_binary_s_version_is_at_least_17() {
    assert!(
        usize::try_from(SCHEMA_VERSION).expect("positive") > THIS,
        "this binary's version: {SCHEMA_VERSION}"
    );
}

#[test]
fn the_migration_says_why_it_adds_no_row() {
    assert!(
        comment().contains("No row means the tenant is not counted yet: this migration adds none"),
        "why no tenant is counted by the migration: {}",
        comment()
    );
}

#[test]
fn the_how_to_says_what_version_17_changes_under_schema_versions() {
    let page = flat("../../website/content/docs/postgres-catalog.md");
    let (_, versions) = page
        .split_once(" ### Schema versions ")
        .expect("the how-to has the section Schema versions");
    // The upgrade step names the binary's version, 18 from schema version
    // 18 on (schema_tests::v18).
    assert!(
        versions.contains("Version 17 adds the table `tenant_usage`"),
        "version 17, in the section of the schema's versions"
    );
    assert!(
        versions.contains("Version 17 also adds the table `tenant_limit`"),
        "with the table of the tenants' own limits"
    );
}

// What must be refused.

#[test]
fn a_version_16_database_is_refused_with_the_command_that_upgrades_it() {
    let why = version_refusal(Some(16)).expect("refused");
    assert!(
        why.contains(&format!(
            "version 16, older than this binary's {SCHEMA_VERSION}"
        )) && why.contains("vcon-server migrate"),
        "the versions and the command: {why}"
    );
}

#[test]
fn version_17_drops_nothing_and_writes_no_row() {
    let line = one_line();
    for words in [
        "DROP",
        "INSERT INTO",
        "DELETE FROM",
        "UPDATE vcon.",
        "ALTER COLUMN",
    ] {
        assert!(
            !line.contains(words),
            "{words} is not in the migration: {line}"
        );
    }
}

// The edges.

#[test]
fn version_17_changes_no_other_table() {
    let line = one_line();
    assert_eq!(
        line.matches("vcon.").count(),
        line.matches("vcon.tenant_usage ").count()
            + line.matches("vcon.tenant_limit ").count()
            + line.matches("vcon.tenant()").count()
            + line.matches("vcon.in_registry()").count(),
        "every name is one of the two tables or a scope function: {line}"
    );
    assert_eq!(
        line.matches("CREATE TABLE").count(),
        2,
        "two tables are made"
    );
}

#[cfg(feature = "backend-tests")]
mod on_a_server {
    use super::super::super::super::schema::{MIGRATIONS, Migrated};
    use super::super::live::{Db, TENANT_A, TENANT_B, in_scope, insert_tenant_row};
    use super::super::v8::on_a_server::{one, owner, refused};
    use super::THIS;

    /// A row of the counter for the tenant `t` (hex), with `bytes`.
    fn counter(t: &str, bytes: i64) -> String {
        format!(
            "INSERT INTO vcon.tenant_usage (tenant, bytes, versions, vcons) \
             VALUES ('\\x{t}', {bytes}, 1, 1)"
        )
    }

    /// The tenant's counter as `bytes|versions|vcons`.
    const READ: &str = "SELECT coalesce(string_agg(bytes || '|' || versions || '|' || vcons, ','), '') \
         FROM vcon.tenant_usage";

    async fn run(client: &tokio_postgres::Client, scope: &str, sql: &str) {
        in_scope(client, scope, sql)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    /// A database at version 16.
    async fn at_version_16() -> Db {
        let db = Db::fresh().await;
        assert_eq!(
            db.migrate_with(&MIGRATIONS[..THIS])
                .await
                .expect("version 16"),
            Migrated { from: 0, to: 16 },
            "the first sixteen migrations alone"
        );
        db
    }

    // What must work.

    #[tokio::test]
    async fn a_version_16_database_is_brought_to_version_17() {
        let db = at_version_16().await;
        assert_eq!(
            db.migrate_with(&MIGRATIONS[..=THIS])
                .await
                .expect("version 17"),
            Migrated { from: 16, to: 17 },
            "the seventeenth migration alone"
        );
    }

    #[tokio::test]
    async fn a_tenant_with_versions_at_16_is_not_counted_after_it() {
        let db = at_version_16().await;
        let owner = owner(&db).await;
        run(&owner, TENANT_A, &insert_tenant_row("version", TENANT_A)).await;
        db.migrate().await;
        let app = db.app().await;
        assert_eq!(
            one(&app, TENANT_A, READ).await,
            "",
            "no counter row: the tenant is counted when a server first needs it"
        );
        assert_eq!(
            one(&app, TENANT_A, "SELECT count(*) FROM vcon.version").await,
            "1",
            "its version is as it was"
        );
    }

    #[tokio::test]
    async fn the_application_role_writes_and_reads_its_tenant_s_counter() {
        let db = Db::migrated().await;
        let app = db.app().await;
        run(&app, TENANT_A, &counter(TENANT_A, 10)).await;
        run(
            &app,
            TENANT_A,
            "UPDATE vcon.tenant_usage SET bytes = bytes + 5, versions = versions + 1",
        )
        .await;
        assert_eq!(
            one(&app, TENANT_A, READ).await,
            "15|2|1",
            "the row, changed"
        );
        run(&app, TENANT_A, "DELETE FROM vcon.tenant_usage").await;
        assert_eq!(one(&app, TENANT_A, READ).await, "", "and removed");
    }

    // What must be refused.

    #[tokio::test]
    async fn a_negative_count_is_refused() {
        let db = Db::migrated().await;
        let app = db.app().await;
        run(&app, TENANT_A, &counter(TENANT_A, 0)).await;
        for column in ["bytes", "versions", "vcons"] {
            let why = refused(
                &app,
                TENANT_A,
                &format!("UPDATE vcon.tenant_usage SET {column} = -1"),
            )
            .await;
            assert!(
                why.contains("tenant_usage_") && why.contains("check"),
                "{column}: {why}"
            );
        }
    }

    #[tokio::test]
    async fn a_tenant_may_not_write_another_tenant_s_counter() {
        let db = Db::migrated().await;
        let app = db.app().await;
        let why = refused(&app, TENANT_A, &counter(TENANT_B, 1)).await;
        assert!(
            why.contains("row-level security"),
            "the policy's check: {why}"
        );
    }

    #[tokio::test]
    async fn a_second_counter_row_for_one_tenant_is_refused() {
        let db = Db::migrated().await;
        let app = db.app().await;
        run(&app, TENANT_A, &counter(TENANT_A, 1)).await;
        let why = refused(&app, TENANT_A, &counter(TENANT_A, 2)).await;
        assert!(why.contains("tenant_usage_pkey"), "one row a tenant: {why}");
    }

    // The edges.

    #[tokio::test]
    async fn a_tenant_does_not_see_another_tenant_s_counter() {
        let db = Db::migrated().await;
        let app = db.app().await;
        run(&app, TENANT_B, &counter(TENANT_B, 7)).await;
        assert_eq!(one(&app, TENANT_A, READ).await, "", "none of the other's");
        assert_eq!(one(&app, TENANT_B, READ).await, "7|1|1", "its own");
    }

    /// A limit of the tenant `t` (hex), named `name`.
    fn limit(t: &str, name: &str) -> String {
        format!(
            "INSERT INTO vcon.tenant_limit (tenant, name, value_sealed) \
             VALUES ('\\x{t}', '{name}', '\\x01')"
        )
    }

    /// The limits' names, by name.
    const LIMITS: &str =
        "SELECT coalesce(string_agg(name, ',' ORDER BY name), '') FROM vcon.tenant_limit";

    #[tokio::test]
    async fn the_registry_writes_and_reads_a_tenant_s_limits() {
        let db = Db::migrated().await;
        let app = db.app().await;
        run(&app, "registry", &limit(TENANT_A, "rate")).await;
        run(&app, "registry", &limit(TENANT_B, "bytes")).await;
        assert_eq!(
            one(&app, "registry", LIMITS).await,
            "bytes,rate",
            "both rows"
        );
        run(
            &app,
            "registry",
            "DELETE FROM vcon.tenant_limit WHERE name = 'rate'",
        )
        .await;
        assert_eq!(one(&app, "registry", LIMITS).await, "bytes", "one is left");
    }

    #[tokio::test]
    async fn a_tenant_may_not_set_its_own_limit() {
        let db = Db::migrated().await;
        let app = db.app().await;
        let why = refused(&app, TENANT_A, &limit(TENANT_A, "rate")).await;
        assert!(
            why.contains("this transaction is a tenant's, not the registry's"),
            "the policy's function refuses a tenant's transaction: {why}"
        );
    }

    #[tokio::test]
    async fn a_second_limit_of_one_name_is_refused() {
        let db = Db::migrated().await;
        let app = db.app().await;
        run(&app, "registry", &limit(TENANT_A, "rate")).await;
        let why = refused(&app, "registry", &limit(TENANT_A, "rate")).await;
        assert!(why.contains("tenant_limit_pkey"), "one a name: {why}");
    }

    #[tokio::test]
    async fn a_tenant_cannot_read_its_limits() {
        let db = Db::migrated().await;
        let app = db.app().await;
        run(&app, "registry", &limit(TENANT_A, "rate")).await;
        let why = refused(&app, TENANT_A, LIMITS).await;
        assert!(
            why.contains("this transaction is a tenant's, not the registry's"),
            "a tenant's read is refused, not answered empty: {why}"
        );
        assert_eq!(
            one(&app, "registry", LIMITS).await,
            "rate",
            "the registry's"
        );
    }

    #[tokio::test]
    async fn migrate_on_a_database_at_this_binary_s_version_keeps_the_counter() {
        let db = Db::migrated().await;
        let app = db.app().await;
        run(&app, TENANT_A, &counter(TENANT_A, 3)).await;
        db.migrate().await;
        assert_eq!(one(&app, TENANT_A, READ).await, "3|1|1", "kept");
    }
}
