// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Schema version 18: every audit log is a hash tree. Each record has its
//! place, its leaf and the place it closes; a log's first record of the
//! tree writes its chain row; a count is added only to an open counted
//! record of the tree. Each live test of the migration starts from a
//! database at version 17.

use super::super::super::schema::{MIGRATIONS, SCHEMA_VERSION, version_refusal};

/// The position of this version's migration.
const THIS: usize = 17;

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
fn version_18_adds_the_three_columns_to_both_logs() {
    let line = one_line();
    for table in ["vcon.audit", "vcon.admin_audit"] {
        assert!(
            line.contains(&format!(
                "ALTER TABLE {table} ADD COLUMN n bigint, ADD COLUMN leaf bytea, \
                 ADD COLUMN closes bigint,"
            )),
            "{table}: the columns, nullable, in one statement: {line}"
        );
    }
}

#[test]
fn version_18_keeps_a_place_and_its_leaf_together() {
    let line = one_line();
    for check in [
        "ADD CONSTRAINT audit_tree_whole CHECK ((n IS NULL) = (leaf IS NULL))",
        "ADD CONSTRAINT admin_audit_tree_whole CHECK ((n IS NULL) = (leaf IS NULL))",
        "ADD CONSTRAINT audit_leaf_size CHECK (octet_length(leaf) = 32)",
        "ADD CONSTRAINT admin_audit_leaf_size CHECK (octet_length(leaf) = 32)",
    ] {
        assert!(line.contains(check), "{check}: {line}");
    }
}

#[test]
fn version_18_holds_one_record_at_each_place_of_a_log() {
    let line = one_line();
    for index in [
        "CREATE UNIQUE INDEX audit_n ON vcon.audit (tenant, n) WHERE n IS NOT NULL;",
        "CREATE UNIQUE INDEX admin_audit_n ON vcon.admin_audit (n) WHERE n IS NOT NULL;",
    ] {
        assert!(line.contains(index), "{index}: {line}");
    }
}

#[test]
fn version_18_finds_a_close_by_an_index() {
    let line = one_line();
    for index in [
        "CREATE INDEX audit_closes ON vcon.audit (tenant, closes) WHERE closes IS NOT NULL;",
        "CREATE INDEX admin_audit_closes ON vcon.admin_audit (closes) WHERE closes IS NOT NULL;",
    ] {
        assert!(line.contains(index), "{index}: {line}");
    }
}

#[test]
fn the_chain_tables_are_read_and_written_once_by_the_application_role() {
    let line = one_line();
    assert!(
        line.contains(
            "GRANT SELECT, INSERT ON vcon.audit_chain, vcon.admin_audit_chain TO vcon_app;"
        ),
        "read and insert: {line}"
    );
    assert!(
        line.contains(
            "GRANT SELECT, INSERT ON vcon.audit_checkpoint, vcon.admin_audit_checkpoint, \
             vcon.audit_signing_key, vcon.admin_audit_signing_key, vcon.server_checkpoint, \
             vcon.audit_deployment TO vcon_app;"
        ),
        "the checkpoint tables, read and insert: {line}"
    );
    assert!(
        line.contains(
            "GRANT UPDATE (wrapped) ON vcon.audit_signing_key, vcon.admin_audit_signing_key \
             TO vcon_app;"
        ),
        "a seed sealed again, and no other column: {line}"
    );
    assert_eq!(line.matches("GRANT").count(), 3, "and no other grant");
}

#[test]
fn a_checkpoint_is_not_changed_deleted_or_emptied() {
    let line = one_line();
    for table in [
        "vcon.audit_checkpoint",
        "vcon.admin_audit_checkpoint",
        "vcon.server_checkpoint",
    ] {
        for part in [
            format!(
                "CREATE TRIGGER append_only BEFORE UPDATE OR DELETE ON {table} FOR EACH ROW \
                 EXECUTE FUNCTION vcon.checkpoint_append_only();"
            ),
            format!(
                "CREATE TRIGGER not_emptied BEFORE TRUNCATE ON {table} FOR EACH STATEMENT \
                 EXECUTE FUNCTION vcon.checkpoint_append_only();"
            ),
        ] {
            assert!(line.contains(&part), "{part}: {line}");
        }
    }
    assert_eq!(
        line.matches("CREATE TRIGGER").count(),
        6,
        "two for each checkpoint table, none else"
    );
}

#[test]
fn every_checkpoint_table_is_under_its_policy() {
    let line = one_line();
    for table in ["audit_checkpoint", "audit_signing_key"] {
        let part = format!(
            "CREATE POLICY tenant_rows ON vcon.{table} USING (tenant = vcon.tenant()) \
             WITH CHECK (tenant = vcon.tenant());"
        );
        assert!(line.contains(&part), "{part}: {line}");
    }
    for table in [
        "audit_checkpoint",
        "audit_signing_key",
        "admin_audit_checkpoint",
        "admin_audit_signing_key",
        "server_checkpoint",
        "audit_deployment",
    ] {
        let part = format!("ALTER TABLE vcon.{table} FORCE ROW LEVEL SECURITY;");
        assert!(line.contains(&part), "{part}: {line}");
    }
    assert_eq!(
        line.matches("CREATE POLICY registry_rows").count(),
        5,
        "the admin chain and the four registry checkpoint tables"
    );
}

#[test]
fn a_tenant_s_chain_row_is_under_its_policy() {
    let line = one_line();
    for part in [
        "ALTER TABLE vcon.audit_chain FORCE ROW LEVEL SECURITY;",
        "CREATE POLICY tenant_rows ON vcon.audit_chain USING (tenant = vcon.tenant()) \
         WITH CHECK (tenant = vcon.tenant());",
        "ALTER TABLE vcon.admin_audit_chain FORCE ROW LEVEL SECURITY;",
    ] {
        assert!(line.contains(part), "{part}: {line}");
    }
}

#[test]
fn the_rule_adds_no_count_to_a_closed_record() {
    let line = one_line();
    assert!(
        line.contains("IF OLD.counted AND NEW.count > OLD.count"),
        "a counted record, as version 9: {line}"
    );
    assert!(
        line.contains(
            "'an audit record is not changed, but for a larger count of a counted record'"
        ),
        "the words of version 9: {line}"
    );
    assert!(
        line.contains("WHERE c.tenant = OLD.tenant AND c.closes = OLD.n"),
        "no close of it in the tenant's log: {line}"
    );
    assert!(
        line.contains("CREATE OR REPLACE FUNCTION vcon.audit_append_only()"),
        "the triggers of version 8 run it by its name: {line}"
    );
}

#[test]
fn the_binary_s_version_is_at_least_18() {
    assert!(
        usize::try_from(SCHEMA_VERSION).expect("positive") > THIS,
        "this binary's version: {SCHEMA_VERSION}"
    );
}

#[test]
fn the_migration_says_no_record_is_read_or_rewritten() {
    assert!(
        comment().contains("No row is read, hashed or rewritten"),
        "why its time does not grow with a log: {}",
        comment()
    );
}

#[test]
fn the_how_to_says_what_version_18_changes_under_schema_versions() {
    let page = flat("../../website/content/docs/postgres-catalog.md");
    let (before, versions) = page
        .split_once(" ### Schema versions ")
        .expect("the how-to has the section Schema versions");
    assert!(
        versions.contains("Version 18 makes every audit log a hash tree"),
        "version 18, in the section of the schema's versions"
    );
    assert!(
        before.contains(&format!(
            "schema version 6 to schema version {SCHEMA_VERSION}"
        )),
        "the upgrade step names this binary's version"
    );
}

#[test]
fn the_status_page_names_version_18() {
    let page = flat("../../website/content/docs/status.md");
    assert!(
        page.contains("Version 18 makes every audit log a hash tree"),
        "in the entry of the PostgreSQL preview's schema version"
    );
}

// What must be refused.

#[test]
fn a_version_17_database_is_refused_with_the_command_that_upgrades_it() {
    let why = version_refusal(Some(17)).expect("refused");
    assert!(
        why.contains(&format!(
            "version 17, older than this binary's {SCHEMA_VERSION}"
        )) && why.contains("vcon-server migrate"),
        "the versions and the command: {why}"
    );
}

#[test]
fn version_18_drops_nothing_and_deletes_nothing() {
    let line = one_line();
    // The rule's function names DELETE and TRUNCATE as the operations it
    // refuses; no statement of the migration runs one.
    for word in ["DROP", "DELETE FROM", "TRUNCATE vcon", "UPDATE vcon."] {
        assert!(
            !line.contains(word),
            "{word} is not in the migration: {line}"
        );
    }
}

#[test]
fn version_18_writes_no_row() {
    let line = one_line();
    assert!(!line.contains("INSERT INTO"), "no row is written: {line}");
}

// The edges.

#[test]
fn a_place_and_a_close_are_never_negative() {
    let line = one_line();
    for check in [
        "ADD CONSTRAINT audit_place CHECK (n >= 0 AND closes >= 0)",
        "ADD CONSTRAINT admin_audit_place CHECK (n >= 0 AND closes >= 0)",
    ] {
        assert!(line.contains(check), "{check}: {line}");
    }
}

#[test]
fn the_registry_s_branch_reads_no_tenant_column() {
    let line = one_line();
    assert!(
        line.contains("ELSIF NOT EXISTS (SELECT 1 FROM vcon.admin_audit c WHERE c.closes = OLD.n)"),
        "the registry's log is read by its place only: {line}"
    );
}

#[test]
fn version_18_makes_eight_tables_and_four_indexes() {
    let line = one_line();
    assert_eq!(
        line.matches("CREATE TABLE").count(),
        8,
        "the two chain tables, the four of checkpoints and keys, the server's two"
    );
    assert_eq!(
        line.matches("CREATE UNIQUE INDEX").count() + line.matches("CREATE INDEX").count(),
        4,
        "two unique places, two closes"
    );
}

#[cfg(feature = "backend-tests")]
mod on_a_server {
    use super::super::super::super::schema::{MIGRATIONS, Migrated};
    use super::super::live::{Db, in_scope};
    use super::super::v8::on_a_server::{one, owner, refused};
    use super::THIS;

    /// A tenant's scope.
    const TENANT: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";

    /// A counted record of tenant a1, as version 17 wrote one.
    const BEFORE_THE_TREE: &str = "INSERT INTO vcon.audit (tenant, at, actor, action, count, \
         counted) VALUES ('\\xa1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1', '2026-11-27T05:00:00Z', 'cli', \
         'health', 3, true)";

    /// A counted record of tenant a1 at place `n` with the leaf `leaf`.
    fn counted(n: &str, leaf: &str) -> String {
        format!(
            "INSERT INTO vcon.audit (tenant, at, actor, action, count, counted, n, leaf) \
             VALUES ('\\x{TENANT}', '2026-11-27T05:00:00Z', 'cli', 'health', 3, true, {n}, \
             {leaf})"
        )
    }

    /// A leaf of 32 bytes.
    const LEAF: &str = "decode(repeat('ab', 32), 'hex')";

    /// The words of the rule's refusal.
    const NOT_CHANGED: &str = "an audit record is not changed";

    async fn at_version_17() -> Db {
        let db = Db::fresh().await;
        assert_eq!(
            db.migrate_with(&MIGRATIONS[..THIS])
                .await
                .expect("version 17"),
            Migrated { from: 0, to: 17 },
            "the first sixteen migrations alone"
        );
        db
    }

    async fn at_version_18() -> Db {
        let db = at_version_17().await;
        db.migrate_with(&MIGRATIONS[..=THIS])
            .await
            .expect("version 18");
        db
    }

    async fn run(client: &tokio_postgres::Client, sql: &str) {
        in_scope(client, TENANT, sql)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    // What must work.

    #[tokio::test]
    async fn a_version_17_database_is_brought_to_version_18() {
        let db = at_version_17().await;
        assert_eq!(
            db.migrate_with(&MIGRATIONS[..=THIS])
                .await
                .expect("version 18"),
            Migrated { from: 17, to: 18 },
            "the seventeenth migration alone"
        );
    }

    #[tokio::test]
    async fn a_record_of_version_17_keeps_no_place_after_it() {
        let db = at_version_17().await;
        let owner = owner(&db).await;
        run(&owner, BEFORE_THE_TREE).await;
        db.migrate_with(&MIGRATIONS[..=THIS])
            .await
            .expect("version 18");
        assert_eq!(
            one(&owner, TENANT, "SELECT coalesce(n::text, 'NULL') || coalesce(encode(leaf, 'hex'), 'NULL') FROM vcon.audit").await,
            "NULLNULL",
            "no place and no leaf"
        );
    }

    #[tokio::test]
    async fn an_open_counted_record_of_the_tree_takes_a_larger_count() {
        let db = at_version_18().await;
        let owner = owner(&db).await;
        run(&owner, &counted("0", LEAF)).await;
        run(&owner, "UPDATE vcon.audit SET count = 9 WHERE n = 0").await;
        assert_eq!(
            one(&owner, TENANT, "SELECT count::text FROM vcon.audit").await,
            "9",
            "the count grew"
        );
    }

    // What must be refused.

    #[tokio::test]
    async fn a_count_of_a_closed_record_is_refused() {
        let db = at_version_18().await;
        let owner = owner(&db).await;
        run(&owner, &counted("0", LEAF)).await;
        run(
            &owner,
            "INSERT INTO vcon.audit (tenant, at, actor, action, count, counted, n, leaf, closes) \
             VALUES ('\\xa1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1', '2026-11-27T05:03:00Z', '', \
             'count_closed', 3, false, 1, decode(repeat('cd', 32), 'hex'), 0)",
        )
        .await;
        let why = refused(
            &owner,
            TENANT,
            "UPDATE vcon.audit SET count = 9 WHERE n = 0",
        )
        .await;
        assert!(why.contains(NOT_CHANGED), "the rule refuses it: {why}");
    }

    #[tokio::test]
    async fn a_counted_record_from_before_the_tree_still_takes_a_larger_count() {
        // The server never sends this (it adds only to records of the
        // tree); the rule of version 9 holds such a record as before.
        let db = at_version_18().await;
        let owner = owner(&db).await;
        run(&owner, BEFORE_THE_TREE).await;
        run(&owner, "UPDATE vcon.audit SET count = 9").await;
        assert_eq!(
            one(&owner, TENANT, "SELECT count::text FROM vcon.audit").await,
            "9",
            "the count grew"
        );
    }

    #[tokio::test]
    async fn a_second_record_at_a_place_is_refused() {
        let db = at_version_18().await;
        let owner = owner(&db).await;
        run(&owner, &counted("0", LEAF)).await;
        assert!(
            in_scope(&owner, TENANT, &counted("0", LEAF)).await.is_err(),
            "the unique index holds one record per place"
        );
    }

    #[tokio::test]
    async fn a_place_without_a_leaf_is_refused() {
        let db = at_version_18().await;
        let owner = owner(&db).await;
        let half = counted("0", "NULL");
        assert!(
            in_scope(&owner, TENANT, &half).await.is_err(),
            "a place and a leaf go together"
        );
    }
}
