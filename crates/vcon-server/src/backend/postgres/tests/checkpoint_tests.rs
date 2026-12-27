// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Checkpoints as the PostgreSQL catalog and registry store them: the
//! rule of `audit::tree` run on the database's own statements, each
//! checkpoint read back and checked by the verifier from the log's lines;
//! the signing key's seed sealed under the catalog's column keys, and
//! sealed again by a reseal or a rotation; the tables' rules (no change,
//! no delete, one tenant's rows only). Every test here is live.

#[cfg(feature = "backend-tests")]
mod on_a_server {
    use std::sync::Arc;
    use std::time::Duration;

    use time::OffsetDateTime;
    use time::macros::datetime;

    use super::super::super::catalog::{Database, PgCatalog};
    use super::super::super::registry::PgRegistry;
    use super::super::catalog_tests::on_a_server::{database, owner_reads, tenant_catalog};
    use super::super::schema_tests::live::{Db, in_scope};
    use crate::audit::chain::Log;
    use crate::audit::checkpoint::{Payload, SignatureScheme};
    use crate::audit::lines::{self, Line};
    use crate::audit::tree::{CLOSE_LIMIT, Job, Outcome, PublicKey, Stored};
    use crate::audit::verify::{self, BreakKind, Input, Key as VerifyKey, Report, Signed};
    use crate::audit::{Action, Actor, Entry};
    use crate::backend::{Catalog, Registry};
    use crate::envelope::{self as column, Key};
    use crate::ids::TenantId;

    const T0: OffsetDateTime = datetime!(2026-11-27 06:00:00 UTC);

    const JOB: Job = Job {
        deployment: [0x5e; 16],
        close_after: Duration::from_secs(120),
        close_limit: CLOSE_LIMIT,
        open_from: 0,
        scheme: SignatureScheme::Ed25519,
    };

    const BATCH: i64 = 1_000;

    fn secs(n: i64) -> time::Duration {
        time::Duration::seconds(n)
    }

    fn read(target: &str) -> Entry {
        Entry {
            actor: Actor::Cli,
            action: Action::Read,
            target: Some(target.to_owned()),
            version: None,
            status: 200,
        }
    }

    fn refused() -> Entry {
        Entry {
            actor: Actor::Cli,
            action: Action::AuthFailed,
            target: None,
            version: None,
            status: 401,
        }
    }

    /// `k` reads, each in a transaction of its own.
    fn reads(catalog: &dyn Catalog, k: usize) {
        for i in 0..k {
            let mut tx = catalog.immediate().expect("begins");
            tx.record(&read(&format!("t{i}")), T0).expect("records");
            tx.commit().expect("commits");
        }
    }

    fn count(catalog: &dyn Catalog, at: OffsetDateTime) {
        let mut tx = catalog.immediate().expect("begins");
        tx.count(&refused(), at).expect("counts");
        tx.commit().expect("commits");
    }

    /// A checkpoint at `now`, committed when one was made.
    fn checkpoint(catalog: &dyn Catalog, now: OffsetDateTime) -> Outcome {
        let mut tx = catalog.immediate().expect("begins");
        let outcome = tx.checkpoint(&JOB, now).expect("the checkpoint runs");
        if matches!(outcome, Outcome::Made(_)) {
            tx.commit().expect("commits");
        }
        outcome
    }

    fn admin_checkpoint(registry: &dyn Registry, now: OffsetDateTime) -> Outcome {
        let mut tx = registry.immediate().expect("begins");
        let outcome = tx.checkpoint(&JOB, now).expect("the checkpoint runs");
        if matches!(outcome, Outcome::Made(_)) {
            tx.commit().expect("commits");
        }
        outcome
    }

    fn lines_of(catalog: &dyn Catalog) -> Vec<Line> {
        let mut tx = catalog.snapshot().expect("begins");
        let mut out = Vec::new();
        tx.audit_lines(0, None, &mut out).expect("the lines");
        lines::parse(&String::from_utf8(out).expect("UTF-8")).expect("they read back")
    }

    fn stored(catalog: &dyn Catalog, after: u64) -> (Vec<Stored>, Vec<PublicKey>) {
        let mut tx = catalog.snapshot().expect("begins");
        let checkpoints = tx.checkpoints(after).expect("the checkpoints");
        let keys = tx.checkpoint_keys().expect("the keys");
        (checkpoints, keys)
    }

    fn verified(log: Log, lines: &[Line], checkpoints: &[Stored], keys: &[PublicKey]) -> Report {
        let entries = lines::entries(lines);
        let legacy = lines::legacy(lines);
        let signed: Vec<Signed> = checkpoints
            .iter()
            .map(|c| Signed {
                payload: Payload::from_bytes(&c.payload).expect("a payload"),
                signature: c.signature.clone(),
            })
            .collect();
        let keys: Vec<VerifyKey> = keys
            .iter()
            .map(|k| VerifyKey {
                key_id: k.key_id,
                public: k.public.clone(),
            })
            .collect();
        verify::verify(&Input {
            log,
            entries: &entries,
            checkpoints: &signed,
            keys: &keys,
            trusted: None,
            witnesses: &[],
            legacy: &legacy,
            from: None,
        })
    }

    fn tenant_report(tenant: TenantId, catalog: &dyn Catalog) -> Report {
        let lines = lines_of(catalog);
        let (checkpoints, keys) = stored(catalog, 0);
        verified(Log::Tenant(tenant), &lines, &checkpoints, &keys)
    }

    /// Asserts that the checkpoints verify and the newest covers every
    /// record.
    fn covered(report: &Report, checkpoints: u64) {
        assert_eq!(report.broken, None, "verifies: {report:?}");
        assert_eq!(report.checkpoints, checkpoints, "checkpoints: {report:?}");
        assert_eq!(report.unsigned_tail, 0, "covers every record: {report:?}");
    }

    /// A tenant's log of four reads, a count and four reads more,
    /// checkpointed after the count's minute closed.
    fn busy() -> (Db, Arc<Database>, TenantId, Key, PgCatalog) {
        let (db, database) = database();
        let (tenant, key, catalog) = tenant_catalog(&database);
        reads(&catalog, 4);
        count(&catalog, T0);
        reads(&catalog, 4);
        assert!(
            matches!(checkpoint(&catalog, T0 + secs(600)), Outcome::Made(_)),
            "a checkpoint is made"
        );
        (db, database, tenant, key, catalog)
    }

    fn rows(db: &Db, tenant: TenantId, sql: &str) -> String {
        owner_reads(db, tenant, sql).concat()
    }

    /// The server's message when `sql`, run in `tenant`'s scope by the
    /// application role, or by the schema's owner with `owner`, is
    /// refused; None when it runs.
    fn refusal(db: &Db, tenant: TenantId, owner: bool, sql: &str) -> Option<String> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(async {
                let client = if owner {
                    let admin = db.admin().await;
                    admin
                        .batch_execute("SET ROLE vcon_owner")
                        .await
                        .expect("the owner role");
                    admin
                } else {
                    db.app().await
                };
                in_scope(&client, &tenant.to_string(), sql).await.err()
            })
    }

    fn registry_of(database: &Arc<Database>, master: &Key) -> PgRegistry {
        let catalog_key = column::catalog_key(master).expect("the registry's key");
        PgRegistry::open(database.clone(), &catalog_key).expect("the registry opens")
    }

    fn admin_report(registry: &PgRegistry) -> Report {
        let mut out = Vec::new();
        registry.export(0, &mut out).expect("the admin log");
        let lines = lines::parse(&String::from_utf8(out).expect("UTF-8")).expect("lines");
        let mut tx = registry.snapshot().expect("begins");
        let checkpoints = tx.checkpoints(0).expect("the checkpoints");
        let keys = tx.checkpoint_keys().expect("the keys");
        verified(Log::Admin, &lines, &checkpoints, &keys)
    }

    // What must work.

    #[test]
    fn a_tenant_s_checkpoint_verifies_from_the_log_s_lines() {
        let (_db, _database, tenant, _key, catalog) = busy();
        let report = tenant_report(tenant, &catalog);
        covered(&report, 1);
        assert_eq!(report.open_counts, 0, "the count was closed: {report:?}");
    }

    #[test]
    fn the_checkpoint_covers_every_place_of_the_log() {
        let (_db, _database, _tenant, _key, catalog) = busy();
        let Outcome::Idle(Some(newest)) = checkpoint(&catalog, T0 + secs(601)) else {
            panic!("idle after the checkpoint");
        };
        // 8 reads, 1 count, the key's record, the close.
        assert_eq!(newest.n, 11, "every place");
        assert_eq!(lines_of(&catalog).len(), 11, "the log's records");
    }

    #[test]
    fn the_key_is_stored_once_and_one_record_names_it() {
        let (db, _database, tenant, _key, catalog) = busy();
        reads(&catalog, 1);
        checkpoint(&catalog, T0 + secs(700));
        let (checkpoints, keys) = stored(&catalog, 0);
        assert_eq!(
            (checkpoints.len(), keys.len()),
            (2, 1),
            "two checkpoints, one key"
        );
        assert_eq!(
            rows(&db, tenant, "SELECT count(*) FROM vcon.audit_signing_key"),
            "1",
            "one row"
        );
        let named: Vec<String> = lines_of(&catalog)
            .iter()
            .filter(|l| l.action == "checkpoint_key")
            .filter_map(|l| l.target.clone())
            .collect();
        assert_eq!(
            named,
            [crate::audit::chain::hex(&keys[0].key_id)],
            "one record names the key"
        );
    }

    #[test]
    fn checkpoints_after_a_place_are_read_back_in_order() {
        let (_db, _database, tenant, _key, catalog) = busy();
        reads(&catalog, 2);
        checkpoint(&catalog, T0 + secs(700));
        reads(&catalog, 1);
        checkpoint(&catalog, T0 + secs(800));
        let (all, _) = stored(&catalog, 0);
        let places: Vec<u64> = all.iter().map(|c| c.n).collect();
        assert_eq!(places, [11, 13, 14], "every checkpoint, by n");
        let (after, _) = stored(&catalog, 11);
        let places: Vec<u64> = after.iter().map(|c| c.n).collect();
        assert_eq!(places, [13, 14], "only those after 11");
        covered(&tenant_report(tenant, &catalog), 3);
    }

    #[test]
    fn the_newest_checkpoint_and_the_hash_at_its_place_agree() {
        let (_db, _database, _tenant, _key, catalog) = busy();
        let mut tx = catalog.snapshot().expect("begins");
        let (n, hash) = tx
            .newest_checkpoint()
            .expect("reads")
            .expect("a newest checkpoint");
        assert_eq!(n, 11, "the newest covers 11");
        assert_eq!(
            tx.checkpoint_hash_at(11).expect("reads"),
            Some(hash),
            "the checkpoint at 11 is the newest"
        );
        drop(tx);
        let (all, _) = stored(&catalog, 0);
        assert_eq!(
            hash,
            crate::audit::chain::sha256(&all[0].payload),
            "the hash is of the payload"
        );
    }

    #[test]
    fn an_older_checkpoint_s_hash_is_read_at_its_place() {
        let (_db, _database, _tenant, _key, catalog) = busy();
        reads(&catalog, 1);
        checkpoint(&catalog, T0 + secs(700));
        let (all, _) = stored(&catalog, 0);
        let mut tx = catalog.snapshot().expect("begins");
        assert_eq!(
            tx.checkpoint_hash_at(11).expect("reads"),
            Some(crate::audit::chain::sha256(&all[0].payload)),
            "the first checkpoint's hash"
        );
        assert_eq!(
            tx.newest_checkpoint().expect("reads").map(|(n, _)| n),
            Some(12),
            "the newest is the second"
        );
    }

    #[test]
    fn a_count_inside_its_margin_stays_open_and_is_reported_open() {
        let (_db, database) = database();
        let (tenant, _key, catalog) = tenant_catalog(&database);
        count(&catalog, T0);
        checkpoint(&catalog, T0 + secs(60));
        let report = tenant_report(tenant, &catalog);
        covered(&report, 1);
        assert_eq!(report.open_counts, 1, "the count is open: {report:?}");
    }

    #[test]
    fn records_from_before_the_tree_are_covered_by_the_checkpoint() {
        let (db, database) = database();
        let (tenant, _key, catalog) = tenant_catalog(&database);
        owner_reads(
            &db,
            tenant,
            &format!(
                "INSERT INTO vcon.audit (tenant, at, actor, action, count, counted) VALUES \
                 ('\\x{tenant}', '2026-11-20T10:00:00Z', 'cli', 'health', 4, true), \
                 ('\\x{tenant}', '2026-11-20T10:01:00Z', 'cli', 'health', 2, true)"
            ),
        );
        reads(&catalog, 2);
        assert!(
            matches!(checkpoint(&catalog, T0 + secs(600)), Outcome::Made(_)),
            "made"
        );
        covered(&tenant_report(tenant, &catalog), 1);
    }

    #[test]
    fn the_admin_log_is_checkpointed_under_its_own_name() {
        let (_db, database) = database();
        let registry = registry_of(&database, &Key::generate().expect("a key"));
        {
            let mut tx = registry.immediate().expect("begins");
            tx.record(&read("admin"), T0).expect("records");
            tx.commit().expect("commits");
        }
        assert!(
            matches!(
                admin_checkpoint(&registry, T0 + secs(600)),
                Outcome::Made(_)
            ),
            "made"
        );
        covered(&admin_report(&registry), 1);
    }

    #[test]
    fn the_server_signer_is_the_admin_log_s_key() {
        let (_db, database) = database();
        let registry = registry_of(&database, &Key::generate().expect("a key"));
        let signer = {
            let mut tx = registry.immediate().expect("begins");
            let signer = tx
                .server_signer(SignatureScheme::Ed25519, T0)
                .expect("a signer");
            tx.commit().expect("commits");
            signer
        };
        let again = {
            let mut tx = registry.immediate().expect("begins");
            tx.server_signer(SignatureScheme::Ed25519, T0 + secs(1))
                .expect("the signer")
        };
        assert_eq!(signer.key_id(), again.key_id(), "made once");
        let mut tx = registry.snapshot().expect("begins");
        let keys = tx.checkpoint_keys().expect("the keys");
        assert_eq!(keys.len(), 1, "one admin key");
        assert_eq!(keys[0].key_id, signer.key_id(), "the admin log's key");
        assert_eq!(keys[0].public, signer.public_key(), "its public key");
    }

    #[test]
    fn a_reseal_keeps_the_tenant_s_signing_key() {
        let (_db, database, tenant, old, catalog) = busy();
        let (_, before) = stored(&catalog, 0);
        drop(catalog);
        let new = Key::generate().expect("a key");
        PgCatalog::reseal(&database, tenant, &old, &new, new.id(), BATCH).expect("resealed");
        let catalog = PgCatalog::open(database.clone(), tenant, &new).expect("opens");
        reads(&catalog, 1);
        assert!(
            matches!(checkpoint(&catalog, T0 + secs(700)), Outcome::Made(_)),
            "signs after the reseal"
        );
        let (_, after) = stored(&catalog, 0);
        assert_eq!(after, before, "the same key");
        covered(&tenant_report(tenant, &catalog), 2);
    }

    #[test]
    fn a_rotation_keeps_the_admin_log_s_signing_key() {
        let (_db, database) = database();
        let old = Key::generate().expect("a key");
        let registry = registry_of(&database, &old);
        let before = {
            let mut tx = registry.immediate().expect("begins");
            let signer = tx
                .server_signer(SignatureScheme::Ed25519, T0)
                .expect("a signer");
            tx.commit().expect("commits");
            signer.key_id()
        };
        drop(registry);
        let new = Key::generate().expect("a key");
        PgRegistry::rekey_master(&database, &old, &new, BATCH).expect("rotated");
        let registry = registry_of(&database, &new);
        let mut tx = registry.immediate().expect("begins");
        let after = tx
            .server_signer(SignatureScheme::Ed25519, T0 + secs(1))
            .expect("the signer opens");
        assert_eq!(after.key_id(), before, "the same key");
        assert!(
            matches!(tx.checkpoint(&JOB, T0 + secs(600)), Ok(Outcome::Made(_))),
            "signs after the rotation"
        );
    }

    #[test]
    fn the_installation_id_is_made_once() {
        let (_db, database) = database();
        let registry = registry_of(&database, &Key::generate().expect("a key"));
        let mut tx = registry.immediate().expect("begins");
        assert_eq!(tx.deployment().expect("reads"), None, "none yet");
        assert_eq!(tx.make_deployment([1; 16]).expect("made"), [1; 16], "made");
        assert_eq!(
            tx.make_deployment([2; 16]).expect("kept"),
            [1; 16],
            "the first is kept"
        );
        tx.commit().expect("commits");
        let mut tx = registry.snapshot().expect("begins");
        assert_eq!(tx.deployment().expect("reads"), Some([1; 16]), "read back");
    }

    fn server_checkpoint(n: u64) -> crate::audit::server::StoredServer {
        crate::audit::server::StoredServer {
            n,
            payload: vec![u8::try_from(n % 256).expect("a byte"); 40],
            signature: vec![7; 64],
            key_id: [9; 16],
            at: format!("2026-11-27T06:0{n}:00Z"),
            covered: vec![crate::audit::server::Covered {
                log: Log::Tenant(TenantId([3; 16])).into(),
                n: n * 10,
                hash: [u8::try_from(n % 256).expect("a byte"); 32],
            }],
        }
    }

    #[test]
    fn server_checkpoints_are_read_back_by_n() {
        let (_db, database) = database();
        let registry = registry_of(&database, &Key::generate().expect("a key"));
        let mut tx = registry.immediate().expect("begins");
        for n in [1, 2, 3] {
            tx.add_server_checkpoint(&server_checkpoint(n))
                .expect("stored");
        }
        tx.commit().expect("commits");
        let mut tx = registry.snapshot().expect("begins");
        assert_eq!(
            tx.newest_server_checkpoint().expect("reads"),
            Some(server_checkpoint(3)),
            "the newest"
        );
        assert_eq!(
            tx.server_checkpoint_at(2).expect("reads"),
            Some(server_checkpoint(2)),
            "the one at 2"
        );
        assert_eq!(
            tx.server_checkpoints().expect("reads"),
            [1, 2, 3].map(server_checkpoint),
            "every one, by n"
        );
    }

    // What must be found or refused.

    #[test]
    fn the_application_role_cannot_change_a_checkpoint() {
        let (db, _database, tenant, _key, _catalog) = busy();
        let refused = refusal(
            &db,
            tenant,
            false,
            "UPDATE vcon.audit_checkpoint SET at = 'later'",
        );
        assert!(
            refused
                .as_deref()
                .is_some_and(|m| m.contains("permission denied")),
            "the update is refused: {refused:?}"
        );
    }

    #[test]
    fn the_application_role_cannot_delete_a_checkpoint() {
        let (db, _database, tenant, _key, _catalog) = busy();
        let refused = refusal(&db, tenant, false, "DELETE FROM vcon.audit_checkpoint");
        assert!(
            refused
                .as_deref()
                .is_some_and(|m| m.contains("permission denied")),
            "the delete is refused: {refused:?}"
        );
    }

    #[test]
    fn the_owner_cannot_change_a_checkpoint_with_its_rule_on() {
        let (db, _database, tenant, _key, _catalog) = busy();
        let refused = refusal(
            &db,
            tenant,
            true,
            "UPDATE vcon.audit_checkpoint SET at = 'later'",
        );
        assert!(
            refused
                .as_deref()
                .is_some_and(|m| m.contains("a checkpoint is not changed or deleted")),
            "the trigger refuses the owner too: {refused:?}"
        );
    }

    #[test]
    fn another_tenant_reads_none_of_a_tenant_s_checkpoints_or_keys() {
        let (_db, database, _tenant, _key, _catalog) = busy();
        let (_, _, other) = tenant_catalog(&database);
        let (checkpoints, keys) = stored(&other, 0);
        assert_eq!(
            (checkpoints.len(), keys.len()),
            (0, 0),
            "nothing of the first tenant's"
        );
        let mut tx = other.snapshot().expect("begins");
        assert_eq!(tx.newest_checkpoint().expect("reads"), None, "no newest");
    }

    #[test]
    fn the_seed_is_kept_sealed_not_in_the_clear() {
        let (db, _database, tenant, _key, _catalog) = busy();
        // A sealed 32-byte key: format, nonce, ciphertext, tag.
        assert_eq!(
            rows(
                &db,
                tenant,
                "SELECT octet_length(wrapped) FROM vcon.audit_signing_key"
            ),
            (1 + 12 + 32 + 16).to_string(),
            "the seed's sealed size"
        );
    }

    #[test]
    fn a_seed_moved_from_another_tenant_does_not_sign() {
        let (db, database, tenant, _key, catalog) = busy();
        let (other, _, other_catalog) = tenant_catalog(&database);
        reads(&other_catalog, 1);
        checkpoint(&other_catalog, T0 + secs(600));
        let wrapped = rows(
            &db,
            other,
            "SELECT encode(wrapped, 'hex') FROM vcon.audit_signing_key",
        );
        owner_reads(
            &db,
            tenant,
            &format!("UPDATE vcon.audit_signing_key SET wrapped = '\\x{wrapped}'"),
        );
        reads(&catalog, 1);
        let mut tx = catalog.immediate().expect("begins");
        assert!(
            tx.checkpoint(&JOB, T0 + secs(700)).is_err(),
            "the moved seed does not open"
        );
    }

    #[test]
    fn a_changed_checkpoint_signature_is_found() {
        let (db, _database, tenant, _key, catalog) = busy();
        owner_reads(
            &db,
            tenant,
            "ALTER TABLE vcon.audit_checkpoint DISABLE TRIGGER append_only; \
             UPDATE vcon.audit_checkpoint SET signature = set_byte(signature, 0, \
             get_byte(signature, 0) # 1); \
             ALTER TABLE vcon.audit_checkpoint ENABLE TRIGGER append_only",
        );
        let report = tenant_report(tenant, &catalog);
        assert!(report.broken.is_some(), "a break: {report:?}");
    }

    #[test]
    fn a_changed_record_under_a_checkpoint_breaks_its_leaf() {
        let (db, _database, tenant, _key, catalog) = busy();
        owner_reads(
            &db,
            tenant,
            "ALTER TABLE vcon.audit DISABLE TRIGGER append_only; \
             UPDATE vcon.audit SET status = 500 WHERE n = 2; \
             ALTER TABLE vcon.audit ENABLE TRIGGER append_only",
        );
        let report = tenant_report(tenant, &catalog);
        let broken = report.broken.expect("a break");
        assert_eq!((broken.kind, broken.n), (BreakKind::Leaf, 2), "at place 2");
    }

    #[test]
    fn a_second_server_checkpoint_at_one_n_is_refused() {
        let (_db, database) = database();
        let registry = registry_of(&database, &Key::generate().expect("a key"));
        let mut tx = registry.immediate().expect("begins");
        tx.add_server_checkpoint(&server_checkpoint(1))
            .expect("stored");
        assert!(
            tx.add_server_checkpoint(&server_checkpoint(1)).is_err(),
            "the same n twice is refused"
        );
    }

    // Edges.

    #[test]
    fn an_empty_log_checkpoints_nothing() {
        let (db, database) = database();
        let (tenant, _key, catalog) = tenant_catalog(&database);
        assert_eq!(
            checkpoint(&catalog, T0),
            Outcome::Idle(None),
            "nothing to sign"
        );
        assert_eq!(
            rows(&db, tenant, "SELECT count(*) FROM vcon.audit_signing_key"),
            "0",
            "no key is made"
        );
    }

    #[test]
    fn an_idle_log_writes_nothing_after_its_checkpoint() {
        let (db, _database, tenant, _key, catalog) = busy();
        let Outcome::Idle(Some(newest)) = checkpoint(&catalog, T0 + secs(900)) else {
            panic!("idle");
        };
        assert_eq!(newest.n, 11, "the newest");
        assert_eq!(
            rows(&db, tenant, "SELECT count(*) FROM vcon.audit_checkpoint"),
            "1",
            "one checkpoint"
        );
    }

    #[test]
    fn a_rolled_back_checkpoint_leaves_nothing() {
        let (db, database) = database();
        let (tenant, _key, catalog) = tenant_catalog(&database);
        reads(&catalog, 3);
        {
            let mut tx = catalog.immediate().expect("begins");
            assert!(
                matches!(tx.checkpoint(&JOB, T0 + secs(600)), Ok(Outcome::Made(_))),
                "made, not committed"
            );
        }
        assert_eq!(
            rows(
                &db,
                tenant,
                "SELECT (SELECT count(*) FROM vcon.audit_checkpoint) || ' ' || \
                 (SELECT count(*) FROM vcon.audit_signing_key) || ' ' || \
                 (SELECT count(*) FROM vcon.audit)"
            ),
            "0 0 3",
            "no checkpoint, no key, no key record"
        );
    }

    #[test]
    fn no_checkpoint_hash_is_read_where_none_was_made() {
        let (_db, _database, _tenant, _key, catalog) = busy();
        let mut tx = catalog.snapshot().expect("begins");
        assert_eq!(
            tx.checkpoint_hash_at(10).expect("reads"),
            None,
            "none at 10"
        );
        assert_eq!(
            tx.checkpoint_hash_at(12).expect("reads"),
            None,
            "none at 12"
        );
        assert_eq!(tx.checkpoint_hash_at(0).expect("reads"), None, "none at 0");
    }

    #[test]
    fn no_server_checkpoint_is_read_past_the_newest_or_past_i64() {
        let (_db, database) = database();
        let registry = registry_of(&database, &Key::generate().expect("a key"));
        let mut tx = registry.immediate().expect("begins");
        assert_eq!(tx.newest_server_checkpoint().expect("reads"), None, "none");
        tx.add_server_checkpoint(&server_checkpoint(1))
            .expect("stored");
        assert_eq!(
            tx.server_checkpoint_at(2).expect("reads"),
            None,
            "none at 2"
        );
        assert_eq!(
            tx.server_checkpoint_at(u64::MAX).expect("reads"),
            None,
            "none past i64"
        );
    }

    #[test]
    fn checkpoints_after_the_newest_are_none() {
        let (_db, _database, _tenant, _key, catalog) = busy();
        let (after, keys) = stored(&catalog, 11);
        assert!(after.is_empty(), "none after 11");
        assert_eq!(keys.len(), 1, "the key is still published");
    }

    #[test]
    fn a_long_non_ascii_target_is_covered() {
        let (_db, database) = database();
        let (tenant, _key, catalog) = tenant_catalog(&database);
        let target = "Ünïcödé-目標-".repeat(200);
        let mut tx = catalog.immediate().expect("begins");
        tx.record(&read(&target), T0).expect("records");
        tx.commit().expect("commits");
        checkpoint(&catalog, T0 + secs(600));
        covered(&tenant_report(tenant, &catalog), 1);
    }

    #[test]
    fn more_due_counts_than_the_limit_close_over_two_checkpoints() {
        let (_db, database) = database();
        let (tenant, _key, catalog) = tenant_catalog(&database);
        for minute in 0..3 {
            count(&catalog, T0 + secs(60 * minute));
        }
        let small = Job {
            close_limit: 2,
            ..JOB
        };
        let closed = || -> Vec<u64> {
            let mut closed: Vec<u64> = lines_of(&catalog).iter().filter_map(|l| l.closes).collect();
            closed.sort_unstable();
            closed
        };
        for (at, expected) in [(600, vec![0, 1]), (601, vec![0, 1, 2])] {
            let mut tx = catalog.immediate().expect("begins");
            tx.checkpoint(&small, T0 + secs(at)).expect("runs");
            tx.commit().expect("commits");
            assert_eq!(closed(), expected, "the oldest counts close first");
        }
        let closes = lines_of(&catalog)
            .iter()
            .filter(|l| l.closes.is_some())
            .count();
        assert_eq!(closes, 3, "two closed, then the third");
        let report = tenant_report(tenant, &catalog);
        covered(&report, 2);
        assert_eq!(report.open_counts, 0, "{report:?}");
    }

    #[test]
    fn a_tenant_s_transaction_reads_none_of_the_registry_s_checkpoint_tables() {
        let (db, _database, tenant, _key, _catalog) = busy();
        for table in [
            "admin_audit_checkpoint",
            "admin_audit_signing_key",
            "server_checkpoint",
            "audit_deployment",
        ] {
            let refused = refusal(&db, tenant, false, &format!("SELECT 1 FROM vcon.{table}"));
            assert!(
                refused
                    .as_deref()
                    .is_some_and(|m| m.contains("not the registry's")),
                "{table}: {refused:?}"
            );
        }
    }
}
