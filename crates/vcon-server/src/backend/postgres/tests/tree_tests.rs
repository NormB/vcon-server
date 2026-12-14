// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The hash tree as the PostgreSQL catalog stores it: each record appended
//! at the log's next place with its leaf, by the guarded INSERT, in the
//! transaction that writes it; the hint of the next place corrected when
//! another server appended; a tenant's records leaves of its own log and
//! the registry's of the admin log. Each tamper is made by the schema's
//! owner with the log's trigger turned off, and found by the verifier from
//! the log's own lines. Every test here is live.

#[cfg(feature = "backend-tests")]
mod on_a_server {
    use time::OffsetDateTime;

    use super::super::super::catalog::{Begin, CLOCK_RFC3339, PgCatalog, PgTx};
    use super::super::catalog_tests::on_a_server::{database, entry, owner_reads, tenant_catalog};
    use crate::audit::chain::Log;
    use crate::audit::lines::{self, Line};
    use crate::audit::verify::{self, BreakKind, Input};
    use crate::audit::{Action, Actor, Entry};
    use crate::backend::Catalog;
    use crate::ids::TenantId;

    /// `k` records, each in a transaction of its own.
    fn records(catalog: &PgCatalog, k: usize) {
        for i in 0..k {
            let mut tx = catalog.immediate().expect("begins");
            tx.record(&entry(&format!("t{i}")), OffsetDateTime::UNIX_EPOCH)
                .expect("records");
            tx.commit().expect("commits");
        }
    }

    fn lines_of(catalog: &PgCatalog) -> Vec<Line> {
        let mut tx = catalog.snapshot().expect("begins");
        let mut out = Vec::new();
        tx.audit_lines(0, None, &mut out).expect("the lines");
        lines::parse(&String::from_utf8(out).expect("UTF-8")).expect("they read back")
    }

    fn broken(log: Log, lines: &[Line]) -> Option<(BreakKind, u64)> {
        let entries = lines::entries(lines);
        let legacy = lines::legacy(lines);
        verify::verify(&Input {
            log,
            entries: &entries,
            checkpoints: &[],
            keys: &[],
            trusted: None,
            witnesses: &[],
            legacy: &legacy,
            from: None,
        })
        .broken
        .map(|b| (b.kind, b.n))
    }

    /// `sql` run by the schema's owner in `tenant`'s scope, with the logs'
    /// rule turned off, as the owner can.
    fn tampered(db: &super::super::schema_tests::live::Db, tenant: TenantId, sql: &str) {
        owner_reads(
            db,
            tenant,
            &format!(
                "ALTER TABLE vcon.audit DISABLE TRIGGER append_only; {sql}; \
                 ALTER TABLE vcon.audit ENABLE TRIGGER append_only"
            ),
        );
    }

    fn refused_health() -> Entry {
        Entry {
            actor: Actor::Cli,
            action: Action::Health,
            target: None,
            version: None,
            status: 503,
        }
    }

    // What must work.

    #[test]
    fn a_tenant_s_records_take_places_from_0_as_leaves_of_its_log() {
        let (_db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        records(&catalog, 5);
        let lines = lines_of(&catalog);
        let places: Vec<Option<u64>> = lines.iter().map(|l| l.n).collect();
        assert_eq!(
            places,
            [Some(0), Some(1), Some(2), Some(3), Some(4)],
            "0 to 4"
        );
        assert_eq!(broken(Log::Tenant(tenant), &lines), None, "verifies");
    }

    #[test]
    fn two_servers_appending_by_turns_keep_one_tree() {
        let (_db, database) = database();
        let (tenant, key, first) = tenant_catalog(&database);
        let second = PgCatalog::open(database.clone(), tenant, &key).expect("a second server");
        for turn in 0..6 {
            records(if turn % 2 == 0 { &first } else { &second }, 1);
        }
        let lines = lines_of(&first);
        assert_eq!(lines.len(), 6, "six records");
        assert_eq!(
            broken(Log::Tenant(tenant), &lines),
            None,
            "each hint went wrong and was read again; no place twice"
        );
    }

    #[test]
    fn a_count_adds_to_its_open_counted_record_of_the_tree() {
        let (_db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        let at = time::macros::datetime!(2026-11-27 05:00:10 UTC);
        for _ in 0..3 {
            let mut tx = catalog.immediate().expect("begins");
            tx.count(&refused_health(), at).expect("counted");
            tx.commit().expect("commits");
        }
        let lines = lines_of(&catalog);
        assert_eq!(
            (lines.len(), lines[0].count, lines[0].counted),
            (1, 3, true),
            "one counted record holds the three"
        );
        assert_eq!(broken(Log::Tenant(tenant), &lines), None, "verifies");
    }

    #[test]
    fn the_time_a_leaf_covers_is_the_text_the_database_writes_for_its_clock() {
        let (_db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        drop(catalog);
        let lease = database.lease().expect("a connection");
        let tx = PgTx::begin(&database, lease, tenant, None, Begin::Read);
        let nanos = tx.clock().expect("the reading");
        let rust = crate::audit::rfc3339(
            OffsetDateTime::from_unix_timestamp_nanos(i128::from(nanos)).expect("a time"),
        );
        let rows = tx
            .query(&format!("SELECT {CLOCK_RFC3339}"), &[])
            .expect("the text");
        let sql: String = rows[0].try_get(0).expect("text");
        assert_eq!(rust, sql, "one text for one instant");
    }

    #[test]
    fn records_from_before_the_tree_are_counted_by_its_start() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        owner_reads(
            &db,
            tenant,
            &format!(
                "INSERT INTO vcon.audit (tenant, at, actor, action, count, counted) VALUES \
                 ('\\x{tenant}', '2026-11-20T10:00:00Z', 'cli', 'health', 4, true), \
                 ('\\x{tenant}', '2026-11-20T10:01:00Z', 'cli', 'health', 2, true)"
            ),
        );
        records(&catalog, 1);
        let lines = lines_of(&catalog);
        assert_eq!(
            (lines[2].action.as_str(), lines[2].n, lines[2].count),
            ("audit_chain_start", Some(0), 2),
            "the start counts the two"
        );
        assert_eq!(lines[3].n, Some(1), "the record after it");
        assert_eq!(broken(Log::Tenant(tenant), &lines), None, "verifies");
    }

    // What must be found or refused.

    #[test]
    fn an_edited_field_breaks_the_leaf_at_its_place() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        records(&catalog, 4);
        tampered(
            &db,
            tenant,
            "UPDATE vcon.audit SET status = 403 WHERE n = 2",
        );
        assert_eq!(
            broken(Log::Tenant(tenant), &lines_of(&catalog)),
            Some((BreakKind::Leaf, 2)),
            "leaf at 2"
        );
    }

    #[test]
    fn a_deleted_record_is_a_gap_at_its_place() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        records(&catalog, 4);
        tampered(&db, tenant, "DELETE FROM vcon.audit WHERE n = 1");
        assert_eq!(
            broken(Log::Tenant(tenant), &lines_of(&catalog)),
            Some((BreakKind::Gap, 1)),
            "gap at 1"
        );
    }

    #[test]
    fn a_log_moved_to_another_tenant_breaks_at_place_0() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        records(&catalog, 2);
        assert_eq!(
            broken(Log::Tenant(TenantId([0xee; 16])), &lines_of(&catalog)),
            Some((BreakKind::Leaf, 0)),
            "the leaves name their tenant"
        );
    }

    #[test]
    fn a_count_adds_nothing_to_a_closed_record() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        let at = time::macros::datetime!(2026-11-27 05:00:10 UTC);
        let count = || {
            let mut tx = catalog.immediate().expect("begins");
            tx.count(&refused_health(), at).expect("counted");
            tx.commit().expect("commits");
        };
        count();
        owner_reads(
            &db,
            tenant,
            &format!(
                "INSERT INTO vcon.audit (tenant, at, actor, action, count, counted, n, leaf, \
                 closes) VALUES ('\\x{tenant}', '2026-11-27T05:03:00Z', '', 'count_closed', 1, \
                 false, 1, decode(repeat('cd', 32), 'hex'), 0)"
            ),
        );
        count();
        let lines = lines_of(&catalog);
        assert_eq!(lines[0].count, 1, "the closed record keeps its count");
        assert_eq!(
            (lines.len(), lines[2].n, lines[2].counted),
            (3, Some(2), true),
            "a new counted record of the minute, past the close"
        );
    }

    // The limits and odd inputs.

    #[test]
    fn a_rolled_back_append_leaves_its_place_to_the_next_record() {
        let (_db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        records(&catalog, 1);
        {
            let mut tx = catalog.immediate().expect("begins");
            tx.record(&entry("gone"), OffsetDateTime::UNIX_EPOCH)
                .expect("records");
            drop(tx);
        }
        records(&catalog, 1);
        let lines = lines_of(&catalog);
        assert_eq!(
            lines.iter().map(|l| l.n).collect::<Vec<_>>(),
            [Some(0), Some(1)],
            "the hint past the rolled back place is read again"
        );
        assert_eq!(broken(Log::Tenant(tenant), &lines), None, "verifies");
    }

    #[test]
    fn an_empty_log_starts_its_tree_at_place_0_with_no_start_record() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        records(&catalog, 1);
        let lines = lines_of(&catalog);
        assert_eq!(
            (lines.len(), lines[0].n, lines[0].action.as_str()),
            (1, Some(0), "purge"),
            "nothing to count"
        );
    }
}
