// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A tenant's catalog in PostgreSQL: the store conformance suite, with the
//! objects in a bucket as a PostgreSQL catalog needs, and the rules that
//! are the PostgreSQL catalog's own. The tests run against the servers
//! `scripts/pg-test-server.sh` starts and an S3-compatible service, as the
//! parent module's and `backend::s3`'s do. Each test has a database of its
//! own.

use super::super::catalog::{
    Begin, CatalogError, SMALLEST_POOL, begin_text, commit_failure, gzip_byte, gzip_of, id_of,
    packed, pool_refusal, size_bytes, size_of,
};
use tokio_postgres::error::Severity;

use crate::backend::CommitError;
use crate::ids::{KeyId, TenantId};
use crate::store::StoreError;

const TENANT: TenantId = TenantId([0xab; 16]);

/// Sixteen bytes, as a pack file's id is kept.
fn file_id() -> Option<Vec<u8>> {
    Some(vec![7; 16])
}

#[test]
fn a_write_begins_read_committed_sets_the_tenant_and_locks_its_row() {
    let hex = "ab".repeat(16);
    assert_eq!(
        begin_text(Begin::Write, TENANT, None),
        format!(
            "BEGIN ISOLATION LEVEL READ COMMITTED; SET LOCAL vcon.tenant = '{hex}'; \
             DO $$BEGIN \
             PERFORM 1 FROM vcon.tenant_lock WHERE tenant = '\\x{hex}' AND NOT removing FOR UPDATE; \
             IF NOT FOUND THEN RAISE EXCEPTION 'tenant {hex} has no lock row'; END IF; \
             END$$"
        ),
        "one batch: the transaction, the tenant, the lock, and an error with no lock row \
         or a lock row marked removing"
    );
}

#[test]
fn a_write_compares_the_catalog_s_key_after_it_has_the_lock_row() {
    let text = begin_text(Begin::Write, TENANT, Some(KeyId([0xcd; 8])));
    let lock = text.find("FOR UPDATE").expect("the lock row");
    let key = text
        .find(&format!("catalog_key_id = '\\x{}'", "cd".repeat(8)))
        .expect("the key's id");
    assert!(
        lock < key,
        "a write that waited for a rotation reads the id the rotation wrote: {text}"
    );
    assert_eq!(
        text.matches("RAISE EXCEPTION").count(),
        2,
        "no lock row, or another key: {text}"
    );
}

#[test]
fn a_read_compares_the_catalog_s_key_and_takes_no_lock() {
    let text = begin_text(Begin::Read, TENANT, Some(KeyId([0xcd; 8])));
    assert!(
        text.contains(&format!("catalog_key_id = '\\x{}'", "cd".repeat(8)))
            && text.contains("RAISE EXCEPTION"),
        "rows are found by an HMAC under the key, so another key finds none: {text}"
    );
    assert!(!text.contains("FOR UPDATE"), "no lock: {text}");
}

#[test]
fn only_a_write_asks_for_the_lock_row() {
    for how in [Begin::Read, Begin::Create] {
        let text = begin_text(how, TENANT, None);
        assert!(
            !text.contains("tenant_lock") && !text.contains("DO $$"),
            "a read takes no lock, and the write that makes the row cannot hold it yet: {text}"
        );
    }
}

#[test]
fn a_read_begins_repeatable_read_read_only_and_sets_the_tenant() {
    let text = begin_text(Begin::Read, TENANT, None);
    assert!(
        text.starts_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; "),
        "one consistent state, and no write: {text}"
    );
    assert!(
        text.ends_with(&format!("SET LOCAL vcon.tenant = '{}'", "ab".repeat(16))),
        "the tenant the policies read: {text}"
    );
}

#[test]
fn the_write_that_makes_a_tenant_sets_the_tenant_and_writes() {
    let text = begin_text(Begin::Create, TENANT, None);
    assert!(
        text.contains("READ COMMITTED") && !text.contains("READ ONLY"),
        "it writes: {text}"
    );
    assert!(
        text.contains("SET LOCAL vcon.tenant"),
        "in the tenant: {text}"
    );
}

#[test]
fn a_gzip_flag_reads_back_from_its_byte() {
    for gzip in [false, true] {
        assert_eq!(gzip_of(&gzip_byte(gzip)), Ok(gzip), "{gzip} reads back");
    }
}

#[test]
fn a_size_reads_back_from_its_eight_bytes() {
    for size in [0, 1, 255, 256, 1 << 40, i64::MAX] {
        assert_eq!(size_of(&size_bytes(size)), Ok(size), "{size} reads back");
    }
}

#[test]
fn a_version_with_no_place_columns_is_an_object_of_its_own() {
    assert_eq!(
        packed(None, None, None, None, None),
        Ok(None),
        "no pack file names it"
    );
}

#[test]
fn a_version_with_every_place_column_is_a_row_of_its_pack_file() {
    let place = packed(
        file_id(),
        Some(3),
        Some(9),
        Some("2026-11-12".to_owned()),
        Some(4096),
    )
    .expect("reads")
    .expect("a place");
    assert_eq!(place.file.0, [7; 16], "the file");
    assert_eq!(
        (place.place.group, place.place.row),
        (3, 9),
        "the row group and the row"
    );
    assert_eq!(
        (place.date.as_str(), place.bytes),
        ("2026-11-12", 4096),
        "the file's date and size"
    );
}

#[test]
fn a_commit_the_server_refused_was_rolled_back() {
    assert_eq!(
        commit_failure(Some(Severity::Error)),
        CommitError::RolledBack,
        "the server answered COMMIT with an error and goes on with the session"
    );
}

#[test]
fn a_pool_too_small_to_serve_is_refused_by_its_key_and_the_least() {
    let why = pool_refusal(1);
    assert!(
        why.starts_with("catalog.postgres.pool is 1: ") && why.contains("at least 2"),
        "names the key, the value and the least: {why}"
    );
}

#[test]
fn an_id_of_sixteen_bytes_reads() {
    assert_eq!(id_of(&[9; 16]), Ok([9; 16]), "a version, file or tenant id");
}

#[test]
fn a_commit_with_no_answer_may_or_may_not_have_been_kept() {
    assert_eq!(
        commit_failure(None),
        CommitError::Unknown,
        "the connection failed while COMMIT was outstanding"
    );
}

// A server that ends the session says so with FATAL or PANIC. That message
// can be read as the answer to a COMMIT it was not an answer to, so it
// does not say the transaction was rolled back; saying so of a kept
// transaction would have its object removed.
#[test]
fn a_commit_answered_by_a_server_ending_the_session_is_unknown() {
    for severity in [Severity::Fatal, Severity::Panic] {
        assert_eq!(
            commit_failure(Some(severity)),
            CommitError::Unknown,
            "{severity:?}"
        );
    }
}

#[test]
fn a_commit_answered_with_less_than_an_error_is_unknown() {
    for severity in [
        Severity::Warning,
        Severity::Notice,
        Severity::Debug,
        Severity::Info,
        Severity::Log,
    ] {
        assert_eq!(
            commit_failure(Some(severity)),
            CommitError::Unknown,
            "{severity:?}: not a refusal of the COMMIT"
        );
    }
}

#[test]
fn a_gzip_byte_that_is_not_0_or_1_is_damage() {
    for byte in [2_u8, 0x30, 0xff] {
        assert_eq!(gzip_of(&[byte]), Err(StoreError::Damaged), "{byte}");
    }
}

#[test]
fn a_gzip_value_of_another_length_is_damage() {
    assert_eq!(gzip_of(&[]), Err(StoreError::Damaged), "no byte");
    assert_eq!(gzip_of(&[0, 0]), Err(StoreError::Damaged), "two bytes");
}

#[test]
fn a_size_of_another_length_is_damage() {
    assert_eq!(size_of(&[0; 7]), Err(StoreError::Damaged), "seven bytes");
    assert_eq!(size_of(&[0; 9]), Err(StoreError::Damaged), "nine bytes");
    assert_eq!(size_of(&[]), Err(StoreError::Damaged), "no bytes");
}

#[test]
fn an_id_of_another_length_is_damage() {
    assert_eq!(id_of(&[1; 15]), Err(StoreError::Damaged), "fifteen bytes");
    assert_eq!(id_of(&[1; 17]), Err(StoreError::Damaged), "seventeen bytes");
    assert_eq!(id_of(&[]), Err(StoreError::Damaged), "no bytes");
}

#[test]
fn a_place_with_some_columns_and_not_others_is_damage() {
    let date = || Some("2026-11-12".to_owned());
    for (file, group, row) in [
        (file_id(), None, None),
        (None, Some(1), None),
        (None, None, Some(1)),
        (file_id(), Some(1), None),
        (file_id(), None, Some(1)),
        (None, Some(1), Some(1)),
    ] {
        assert_eq!(
            packed(file.clone(), group, row, date(), Some(1)),
            Err(StoreError::Damaged),
            "{file:?} {group:?} {row:?}"
        );
    }
}

#[test]
fn a_place_whose_file_row_is_missing_is_damage() {
    assert_eq!(
        packed(file_id(), Some(1), Some(1), None, None),
        Err(StoreError::Damaged),
        "the version names a file the catalog has no row for"
    );
    assert_eq!(
        packed(
            file_id(),
            Some(1),
            Some(1),
            Some("2026-11-12".to_owned()),
            None
        ),
        Err(StoreError::Damaged),
        "a date and no size"
    );
}

#[test]
fn a_place_with_a_negative_number_is_damage() {
    let date = || Some("2026-11-12".to_owned());
    assert_eq!(
        packed(file_id(), Some(-1), Some(0), date(), Some(1)),
        Err(StoreError::Damaged),
        "a negative row group"
    );
    assert_eq!(
        packed(file_id(), Some(0), Some(-1), date(), Some(1)),
        Err(StoreError::Damaged),
        "a negative row"
    );
    assert_eq!(
        packed(file_id(), Some(0), Some(0), date(), Some(-1)),
        Err(StoreError::Damaged),
        "a negative size"
    );
}

#[test]
fn a_place_whose_file_id_is_not_sixteen_bytes_is_damage() {
    assert_eq!(
        packed(
            Some(vec![7; 15]),
            Some(0),
            Some(0),
            Some("2026-11-12".to_owned()),
            Some(1)
        ),
        Err(StoreError::Damaged),
        "fifteen bytes"
    );
}

#[test]
fn a_negative_size_reads_back_as_it_was_sealed() {
    for size in [-1, i64::MIN] {
        assert_eq!(size_of(&size_bytes(size)), Ok(size), "{size}");
    }
}

#[test]
fn an_object_of_its_own_ignores_a_date_and_size_no_file_gave() {
    assert_eq!(
        packed(None, None, None, Some("2026-11-12".to_owned()), Some(1)),
        Ok(None),
        "the three place columns decide"
    );
}

#[test]
fn a_place_at_the_largest_row_group_reads_and_one_past_it_is_damage() {
    let date = || Some("2026-11-12".to_owned());
    let most = i64::from(u32::MAX);
    let place = packed(file_id(), Some(most), Some(most), date(), Some(i64::MAX))
        .expect("reads")
        .expect("a place");
    assert_eq!(
        (place.place.group, place.place.row),
        (u32::MAX, u32::MAX),
        "the largest numbers a place holds"
    );
    assert_eq!(
        packed(file_id(), Some(most + 1), Some(0), date(), Some(1)),
        Err(StoreError::Damaged),
        "one past the largest row group"
    );
}

#[test]
fn the_tenant_of_all_zeros_is_written_as_thirty_two_digits() {
    let text = begin_text(Begin::Write, TenantId([0; 16]), None);
    assert!(
        text.contains(&format!("'\\x{}'", "0".repeat(32))),
        "the lock row's key in full: {text}"
    );
}

#[test]
fn each_way_a_catalog_does_not_open_has_its_own_words() {
    let said: std::collections::BTreeSet<String> = [
        CatalogError::WrongKey,
        CatalogError::NoTenant,
        CatalogError::Exists,
        CatalogError::Io,
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    assert_eq!(said.len(), 4, "four different messages: {said:?}");
}

#[test]
fn the_smallest_pool_is_the_lock_and_one_transaction() {
    assert_eq!(SMALLEST_POOL, 2, "one connection each");
    assert!(
        pool_refusal(0).contains("is 0"),
        "a pool of none is named as it is"
    );
}

#[cfg(feature = "backend-tests")]
pub(super) mod on_a_server {
    use crate::backend::postgres::tests::live::wait;
    use std::sync::Arc;

    use time::OffsetDateTime;
    use uuid::Uuid;

    use super::super::super::catalog::{
        Begin, CatalogError, Database, PgCatalog, PgTx, pool_refusal,
    };
    use super::super::super::schema::{COMMANDS_LOCK, MIGRATIONS, SERVER_LOCK_HELD, SERVERS_LOCK};
    use super::super::live::{value, within_of};
    use super::super::schema_tests::live::{Db, in_scope, waiters};
    use crate::audit::{Action, Actor, AuditError, Entry};
    use crate::backend::conformance::{self, Harness, TestClock};
    use crate::backend::s3::remote::{AgeFor, CatalogAndS3, CatalogFor, bucket, on_the_test_clock};
    use crate::backend::{Before, Catalog, CommitError, NewVersion, PageQuery};
    use crate::config::StorageError;
    use crate::consent::{Consent, Scope as ConsentScope};
    use crate::envelope::Key;
    use crate::ids::{KeyId, TenantId, VersionId};
    use crate::live_deadline::LIVE_DEADLINE;
    use crate::store::{Caller, ListQuery, StoreError};

    /// The round trips to the database of one `Store::create`, one
    /// `Store::get` and one page of `Store::list`, as measured; a change
    /// that adds one is seen here. A `get` is two transactions of four:
    /// two reads and the version's row, or two reads and the audit
    /// record, with the begin in the first one's round trip, then the end.
    /// A create was 13 from schema version 14: its first transaction adds
    /// the pending row of its write and its last deletes it. It is 12 with
    /// the wrap reserve (store.rs WRAP_RESERVE): this first create of a
    /// Store reserves its wraps in one statement where the wrap was read
    /// and added in two; a create whose wrap comes from the reserve is 11
    /// (wrap_reserve_tests.rs). From schema version 17 the version's row
    /// and its size added to the tenant's storage counter are one
    /// statement, so the counter adds no round trip.
    const CREATE_TRIPS: usize = 12;
    const GET_TRIPS: usize = 8;
    const LIST_TRIPS: usize = 3;

    /// A migrated database of the test's own and the application role's
    /// pool on it. The runtime that made the database is dropped before
    /// any catalog call, which waits on the pool's own.
    pub(crate) fn database() -> (Db, Arc<Database>) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let db = runtime.block_on(Db::migrated());
        let (_dir, settings) = db.settings("vcon_app");
        let database = Database::connect(&settings).expect("the application role connects");
        (db, database)
    }

    /// A new tenant's catalog in `database`, under a new catalog key.
    pub(crate) fn tenant_catalog(database: &Arc<Database>) -> (TenantId, Key, PgCatalog) {
        let tenant = TenantId::generate();
        let key = Key::generate().expect("a key");
        let catalog = PgCatalog::create(database.clone(), tenant, &key).expect("the catalog");
        (tenant, key, catalog)
    }

    /// Catalogs in `database`: made at a tenant's first open, opened under
    /// the same key after.
    fn postgres_catalogs(database: &Arc<Database>) -> CatalogFor {
        let database = database.clone();
        Arc::new(move |tenant, catalog_key| {
            let catalog = if PgCatalog::exists(&database, tenant).expect("reads the tenant") {
                PgCatalog::open(database.clone(), tenant, &catalog_key).expect("opens")
            } else {
                PgCatalog::create(database.clone(), tenant, &catalog_key).expect("creates")
            };
            Box::new(catalog)
        })
    }

    /// `Fresh::age` on a database: every time the tenant's catalog keeps
    /// and judges (pending rows, store times, unnamed pack files, written
    /// manifests) is made older, as the schema's owner, since the catalog
    /// keeps and judges them by the database's clock, which the test
    /// clock does not move.
    fn aging(db: Arc<Db>) -> AgeFor {
        Arc::new(move |tenant: TenantId, by: i64| {
            let sql = format!(
                "UPDATE vcon.pending_write SET started_at = started_at - {by}; \
                 UPDATE vcon.pending_file SET started_at = started_at - {by}; \
                 UPDATE vcon.version SET stored_at = stored_at - {by}; \
                 UPDATE vcon.vcon SET stored_at = stored_at - {by}; \
                 UPDATE vcon.vcon SET renewed_at = renewed_at - {by} \
                 WHERE renewed_at IS NOT NULL; \
                 UPDATE vcon.parquet_file SET unnamed_at = unnamed_at - {by} \
                 WHERE unnamed_at IS NOT NULL; \
                 UPDATE vcon.manifest SET published_at = published_at - {by} \
                 WHERE published_at IS NOT NULL"
            );
            wait(async {
                let owner = db.admin().await;
                owner
                    .batch_execute("SET ROLE vcon_owner")
                    .await
                    .expect("the owner role");
                in_scope(&owner, &tenant.to_string(), &sql)
                    .await
                    .unwrap_or_else(|e| panic!("{sql}: {e}"));
            });
        })
    }

    #[test]
    fn a_postgres_catalog_with_s3_objects_conforms() {
        let (db, database) = database();
        let (s3, _) = bucket(false);
        conformance::run(&CatalogAndS3 {
            catalog: postgres_catalogs(&database),
            s3,
            packed: false,
            age: aging(Arc::new(db)),
        });
    }

    /// One tenant's Store on each of two servers of one database: each
    /// server its own connection pool and lease holder, the objects in one
    /// directory, as two servers behind a load balancer share a bucket.
    fn two_servers_of_one_tenant() -> (
        Db,
        tempfile::TempDir,
        crate::store::Store,
        crate::store::Store,
    ) {
        let (db, first) = database();
        let (_settings_dir, settings) = db.settings("vcon_app");
        let second = Database::connect(&settings).expect("the second server connects");
        assert_ne!(first.holder(), second.holder(), "two servers");
        let objects = tempfile::tempdir().expect("an objects directory");
        let tenant = TenantId::generate();
        let master = Key::generate().expect("master");
        let ctx = crate::envelope::Context::Tenant { tenant };
        let wrapped = crate::envelope::wrap(&master, &ctx, &Key::generate().expect("key"));
        let clock = TestClock::at(conformance::START);
        let open = |database: &Arc<Database>| {
            let key = crate::envelope::unwrap(&master, &ctx, &wrapped).expect("unwraps");
            let catalog_key = crate::envelope::catalog_key(&key).expect("catalog key");
            crate::store::Store::open_on(
                tenant,
                key,
                postgres_catalogs(database)(tenant, catalog_key),
                Arc::new(crate::backend::local::LocalObjects::new(
                    objects.path().to_path_buf(),
                    Arc::new(crate::fs::OsFs),
                )),
                None,
                Arc::new(crate::fs::OsFs),
                clock.clone(),
                Some(crate::store::pending::Writers::Maybe),
            )
            .expect("opens")
        };
        let a = open(&first);
        let b = open(&second);
        (db, objects, a, b)
    }

    #[test]
    fn two_servers_racing_for_a_tenant_s_last_room_never_pass_its_quota() {
        let (_db, _objects, a, b) = two_servers_of_one_tenant();
        let who = conformance::caller();
        let one = conformance::vcon(&conformance::uuid(0), "s").1.len() as u64;
        let quota = crate::limits::Quota {
            bytes: Some(one * 10),
            vcons: None,
        };
        let taken = std::thread::scope(|scope| {
            let racers: Vec<_> = (1..=24u8)
                .map(|n| {
                    let store = if n % 2 == 0 { &a } else { &b };
                    let who = &who;
                    scope.spawn(move || {
                        let (found, body) = conformance::vcon(&conformance::uuid(n), "s");
                        match store.create_within(who, &found, &body, quota) {
                            Ok(_) => true,
                            Err(StoreError::OverQuota(_)) => false,
                            Err(other) => panic!("racer {n}: {other:?}"),
                        }
                    })
                })
                .collect();
            racers
                .into_iter()
                .map(|r| r.join().expect("a racer"))
                .filter(|stored| *stored)
                .count()
        });
        assert_eq!(
            taken, 10,
            "of 24 racers on two servers for 10 bodies of room, exactly 10 are stored"
        );
        let usage = a.usage().expect("server a reads the counter");
        assert_eq!(usage.bytes, one * 10, "the counter is exactly the quota");
        assert_eq!(usage.vcons, 10, "and counts each stored vCon once");
        assert_eq!(
            b.usage().expect("server b reads the counter"),
            usage,
            "both servers read the one counter"
        );
        assert_eq!(
            b.recount(),
            Ok(usage),
            "and it equals a recount of the rows"
        );
    }

    #[test]
    fn two_servers_creating_and_replacing_at_once_keep_the_counter_exact() {
        let (_db, _objects, a, b) = two_servers_of_one_tenant();
        let who = conformance::caller();
        let none = crate::limits::Quota::default();
        let first: Vec<VersionId> = (1..=6u8)
            .map(|n| {
                let (found, body) = conformance::vcon(&conformance::uuid(n), "first");
                match a.create_within(&who, &found, &body, none).expect("stores") {
                    crate::store::Created::New(version) | crate::store::Created::Same(version) => {
                        version
                    }
                }
            })
            .collect();
        std::thread::scope(|scope| {
            let who = &who;
            let replacing = scope.spawn(|| {
                for (n, version) in (1..=6u8).zip(&first) {
                    let (found, body) =
                        conformance::vcon(&conformance::uuid(n), "a longer second subject");
                    a.replace_within(who, *version, &found, &body, none)
                        .unwrap_or_else(|e| panic!("server a replaces {n}: {e:?}"));
                }
            });
            let creating = scope.spawn(|| {
                for n in 40..=45u8 {
                    let (found, body) = conformance::vcon(&conformance::uuid(n), "new");
                    b.create_within(who, &found, &body, none)
                        .unwrap_or_else(|e| panic!("server b stores {n}: {e:?}"));
                }
            });
            replacing.join().expect("the replacing server");
            creating.join().expect("the creating server");
        });
        let usage = b.usage().expect("reads the counter");
        assert_eq!(
            (usage.versions, usage.vcons),
            (18, 12),
            "six replaced vCons of two versions each and six new ones"
        );
        assert_eq!(
            a.recount(),
            Ok(usage),
            "the counter equals a recount of the rows"
        );
    }

    #[test]
    fn a_postgres_catalog_with_parquet_storage_in_the_bucket_conforms() {
        let (db, database) = database();
        let (s3, _) = bucket(false);
        conformance::run(&CatalogAndS3 {
            catalog: postgres_catalogs(&database),
            s3,
            packed: true,
            age: aging(Arc::new(db)),
        });
    }

    /// Runs `sql` as the schema's owner, around the application role.
    fn as_owner(db: &Db, sql: &str) {
        wait(async {
            db.admin()
                .await
                .batch_execute(&format!("SET ROLE vcon_owner; {sql}"))
                .await
                .unwrap_or_else(|e| panic!("{sql}: {e}"));
        });
    }

    /// The first column of each row `sql` gives the owner in `tenant`'s
    /// scope.
    pub(crate) fn owner_reads(db: &Db, tenant: TenantId, sql: &str) -> Vec<String> {
        wait(async {
            let admin = db.admin().await;
            admin
                .batch_execute("SET ROLE vcon_owner")
                .await
                .expect("the owner role");
            in_scope(&admin, &tenant.to_string(), sql)
                .await
                .unwrap_or_else(|e| panic!("{sql}: {e}"))
                .iter()
                .filter_map(|m| match m {
                    tokio_postgres::SimpleQueryMessage::Row(row) => {
                        Some(row.get(0).unwrap_or("").to_owned())
                    }
                    _ => None,
                })
                .collect()
        })
    }

    fn a_uuid(n: u8) -> Uuid {
        Uuid::from_bytes([n; 16])
    }

    /// A version row for `uuid`, stored at `stored_at`.
    fn new_version(uuid: Uuid, version: VersionId, stored_at: i64) -> NewVersion<'static> {
        NewVersion {
            version,
            uuid,
            form: "unsigned",
            gzip: false,
            size: 321,
            stored_at,
            key: KeyId([5; 8]),
            wrapped: b"wrapped-key-bytes",
        }
    }

    /// Stores a vCon of `uuid` with one version, in a transaction of its
    /// own, and gives the version's id.
    fn store_one(catalog: &PgCatalog, uuid: Uuid, stored_at: i64) -> VersionId {
        let version = VersionId::generate();
        let mut tx = catalog.immediate().expect("begins");
        tx.insert_version(&new_version(uuid, version, stored_at))
            .expect("inserts the version");
        tx.insert_vcon(uuid, version, stored_at)
            .expect("inserts the vCon");
        tx.commit().expect("commits");
        version
    }

    pub(crate) fn entry(target: &str) -> Entry {
        Entry {
            actor: Actor::Cli,
            action: Action::Purge,
            target: Some(target.to_owned()),
            version: None,
            status: 200,
        }
    }

    /// The audit records of `catalog`, each parsed.
    fn exported(catalog: &PgCatalog) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        catalog.export(0, &mut out).expect("exports");
        String::from_utf8(out)
            .expect("text")
            .lines()
            .map(|line| serde_json::from_str(line).expect("a JSON line"))
            .collect()
    }

    #[test]
    fn a_server_connects_the_moment_migrate_has_returned() {
        for round in 0..5 {
            let (_db, database) = database();
            assert!(
                PgCatalog::exists(&database, TenantId::generate()).is_ok(),
                "round {round}: the server reads the database"
            );
        }
    }

    #[test]
    fn a_new_tenants_catalog_is_made_once_and_opens_under_its_key() {
        let (_db, database) = database();
        let tenant = TenantId::generate();
        assert_eq!(
            PgCatalog::exists(&database, tenant),
            Ok(false),
            "no catalog before it is made"
        );
        let key = Key::generate().expect("a key");
        PgCatalog::create(database.clone(), tenant, &key).expect("made");
        assert_eq!(
            PgCatalog::exists(&database, tenant),
            Ok(true),
            "there once made"
        );
        let opened = PgCatalog::open(database.clone(), tenant, &key).expect("opens");
        assert_eq!(
            opened.snapshot().expect("begins").count_versions(),
            Ok(0),
            "a new tenant has no version"
        );
    }

    #[test]
    fn a_vcon_and_its_version_read_back_as_they_were_stored() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let version = store_one(&catalog, a_uuid(1), 77);
        let mut tx = catalog.snapshot().expect("begins");
        let vcon = tx.vcon_row(a_uuid(1)).expect("reads").expect("a row");
        assert_eq!(
            (vcon.current, vcon.deleted_at),
            (Some(version), None),
            "the vCon names its version"
        );
        let row = tx.version_row(version).expect("reads").expect("a row");
        assert_eq!(
            (row.form.as_str(), row.gzip, row.wrapped.as_slice()),
            ("unsigned", false, b"wrapped-key-bytes".as_slice()),
            "the sealed form and flag open, and the wrapped key is as given"
        );
        assert!(row.place.is_none(), "an object of its own");
        assert_eq!(
            tx.has_version(version, a_uuid(1)),
            Ok(true),
            "the version is that uuid's"
        );
        assert_eq!(
            tx.has_version(version, a_uuid(2)),
            Ok(false),
            "and no other's"
        );
    }

    #[test]
    fn the_database_holds_no_uuid_form_size_or_audit_target_in_the_clear() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        let uuid = Uuid::parse_str("01a07da8-c2bb-83e5-b9a2-279e0d16bc01").expect("a uuid");
        store_one(&catalog, uuid, 77);
        let mut tx = catalog.immediate().expect("begins");
        tx.record(&entry("target-in-the-clear"), OffsetDateTime::UNIX_EPOCH)
            .expect("records");
        tx.tombstone(a_uuid(9), 5).expect("a tombstone");
        tx.commit().expect("commits");
        let mut held = String::new();
        for table in ["vcon", "version", "tombstone", "audit"] {
            let rows = owner_reads(&db, tenant, &format!("SELECT t::text FROM vcon.{table} t"));
            assert!(!rows.is_empty(), "{table} holds a row to look in");
            held.push_str(&rows.join("\n"));
        }
        let simple = uuid.simple().to_string();
        for (what, text) in [
            ("the uuid's bytes", simple.as_str()),
            ("the uuid as text", "01a07da8-c2bb-83e5-b9a2-279e0d16bc01"),
            ("the tombstoned uuid", "09090909090909090909090909090909"),
            ("the form", "unsigned"),
            ("the form's bytes", "756e7369676e6564"),
            ("the audit target", "target-in-the-clear"),
            ("the audit target's bytes", "7461726765742d696e"),
            ("the size's bytes", "0000000000000141"),
        ] {
            assert!(!held.contains(text), "{what} is not in a row: {text}");
        }
        assert!(
            held.contains(&tenant.to_string()),
            "the rows were read: each holds its tenant in the clear"
        );
    }

    /// A consent record whose words are found in no row of the database.
    fn secret_consent() -> Consent {
        Consent {
            purposes: vec!["purpose-in-the-clear".to_owned()],
            scope: ConsentScope::Summary,
            expires_at: None,
            granted_by: Some("granter-in-the-clear".to_owned()),
            revoked_at: None,
        }
    }

    fn set_consent(catalog: &PgCatalog, uuid: Uuid, record: &Consent) {
        let mut tx = catalog.immediate().expect("begins");
        tx.set_consent(uuid, record).expect("sets the record");
        tx.commit().expect("commits");
    }

    fn consent_of(catalog: &PgCatalog, uuid: Uuid) -> Result<Option<Consent>, StoreError> {
        catalog.snapshot().expect("begins").consent(uuid)
    }

    #[test]
    fn a_consent_record_is_sealed_and_reads_back() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        store_one(&catalog, a_uuid(1), 1);
        store_one(&catalog, a_uuid(2), 2);
        assert_eq!(consent_of(&catalog, a_uuid(1)), Ok(None), "none yet");
        set_consent(&catalog, a_uuid(1), &secret_consent());
        assert_eq!(
            consent_of(&catalog, a_uuid(1)),
            Ok(Some(secret_consent())),
            "the record reads back"
        );
        assert_eq!(consent_of(&catalog, a_uuid(2)), Ok(None), "another uuid's");
        assert_eq!(
            consent_of(&catalog, a_uuid(3)),
            Ok(None),
            "a uuid with no row has none"
        );
        let rows = owner_reads(&db, tenant, "SELECT t::text FROM vcon.vcon t").join("\n");
        for (what, text) in [
            ("a purpose", "purpose-in-the-clear"),
            ("a purpose's bytes", "707572706f73652d696e"),
            ("granted_by", "granter-in-the-clear"),
            ("the member names", "purposes"),
            ("the scope", "summary"),
        ] {
            assert!(!rows.contains(text), "{what} is not in a row: {text}");
        }
    }

    #[test]
    fn a_sealed_consent_record_copied_to_another_vcon_does_not_open() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        store_one(&catalog, a_uuid(1), 1);
        store_one(&catalog, a_uuid(2), 2);
        set_consent(&catalog, a_uuid(1), &secret_consent());
        owner_reads(
            &db,
            tenant,
            "UPDATE vcon.vcon SET consent_sealed = \
             (SELECT consent_sealed FROM vcon.vcon WHERE stored_at = 1) \
             WHERE stored_at = 2 RETURNING 'moved'",
        );
        assert_eq!(
            consent_of(&catalog, a_uuid(2)),
            Err(StoreError::Damaged),
            "a record sealed for another row is damage, never that vCon's record"
        );
        assert_eq!(
            consent_of(&catalog, a_uuid(1)),
            Ok(Some(secret_consent())),
            "the row it was sealed for still opens"
        );
    }

    #[test]
    fn a_consent_record_that_is_changed_or_cut_short_is_damage() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        store_one(&catalog, a_uuid(1), 1);
        set_consent(&catalog, a_uuid(1), &secret_consent());
        for change in [
            "set_byte(consent_sealed, 20, get_byte(consent_sealed, 20) # 1)",
            "substring(consent_sealed from 1 for 5)",
            "''::bytea",
        ] {
            owner_reads(
                &db,
                tenant,
                &format!("UPDATE vcon.vcon SET consent_sealed = {change} RETURNING 'changed'"),
            );
            assert_eq!(
                consent_of(&catalog, a_uuid(1)),
                Err(StoreError::Damaged),
                "{change}: the record does not open"
            );
        }
    }

    #[test]
    fn a_tombstone_takes_the_consent_record_with_the_vcon_row() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        store_one(&catalog, a_uuid(1), 1);
        store_one(&catalog, a_uuid(2), 2);
        set_consent(&catalog, a_uuid(1), &secret_consent());
        set_consent(&catalog, a_uuid(2), &secret_consent());
        let mut tx = catalog.immediate().expect("begins");
        tx.tombstone(a_uuid(1), 5).expect("a tombstone");
        tx.commit().expect("commits");
        assert_eq!(
            owner_reads(
                &db,
                tenant,
                "SELECT count(*)::text FROM vcon.vcon WHERE consent_sealed IS NOT NULL"
            ),
            ["1"],
            "only the other vCon's record is left"
        );
        assert_eq!(
            consent_of(&catalog, a_uuid(1)),
            Ok(None),
            "none for the purged"
        );
        assert_eq!(
            consent_of(&catalog, a_uuid(2)),
            Ok(Some(secret_consent())),
            "the other's reads back"
        );
    }

    #[test]
    fn the_newest_version_and_the_order_of_versions_follow_storing_at_one_time() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let uuid = a_uuid(1);
        let first = store_one(&catalog, uuid, 100);
        let mut stored = vec![first];
        for _ in 0..6 {
            let version = VersionId::generate();
            let mut tx = catalog.immediate().expect("begins");
            tx.insert_version(&new_version(uuid, version, 100))
                .expect("inserts");
            tx.commit().expect("commits");
            stored.push(version);
        }
        let mut tx = catalog.snapshot().expect("begins");
        assert_eq!(
            tx.latest(uuid),
            Ok(stored.last().copied()),
            "the version stored last, though every stored_at is the same"
        );
        let kept: Vec<VersionId> = tx
            .kept(uuid)
            .expect("reads")
            .iter()
            .map(|row| row.version)
            .collect();
        assert_eq!(kept, stored, "in the order they were stored");
    }

    #[test]
    fn pages_at_one_stored_time_give_every_vcon_once() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let mut all = std::collections::BTreeSet::new();
        for n in 1..=7 {
            store_one(&catalog, a_uuid(n), 500);
            all.insert(a_uuid(n));
        }
        let mut seen = Vec::new();
        let mut before = None;
        loop {
            let page = catalog
                .snapshot()
                .expect("begins")
                .page(&PageQuery {
                    before,
                    since: None,
                    until: None,
                    rows: 3,
                    consented: false,
                })
                .expect("a page");
            let Some(last) = page.last() else { break };
            before = Some(Before::Vcon(last.stored_at, last.uuid));
            seen.extend(page.iter().map(|row| row.uuid));
        }
        assert_eq!(seen.len(), 7, "seven vCons over three pages: {seen:?}");
        assert_eq!(
            seen.iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>(),
            all,
            "each once"
        );
    }

    #[test]
    fn a_record_and_a_count_are_exported_with_the_target_opened() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let at = OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(90);
        let mut tx = catalog.immediate().expect("begins");
        tx.record(&entry("one"), at).expect("records");
        // A record's time is the transaction's reading of the database's
        // clock; a counted record's minute is the one given.
        let recorded = crate::audit::rfc3339(
            OffsetDateTime::from_unix_timestamp_nanos(i128::from(tx.clock_now(0).expect("clock")))
                .expect("a time"),
        );
        tx.count(&entry("one"), at).expect("counts");
        tx.count(&entry("one"), at).expect("counts again");
        tx.count(&entry("two"), at).expect("counts another target");
        tx.commit().expect("commits");
        let lines = exported(&catalog);
        let shown: Vec<(&str, &str, i64)> = lines
            .iter()
            .map(|l| {
                (
                    l["target"].as_str().expect("a target"),
                    l["at"].as_str().expect("a time"),
                    l["count"].as_i64().expect("a count"),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("one", recorded.as_str(), 1),
                ("one", "1970-01-01T00:01:00Z", 2),
                ("two", "1970-01-01T00:01:00Z", 1),
            ],
            "the record at the database's reading, and one counted record a target in the minute"
        );
        assert!(
            lines.iter().all(|l| l["actor"] == "cli"
                && l["action"] == Action::Purge.as_str()
                && l["status"] == 200
                && l["version"].is_null()),
            "the clear members: {lines:?}"
        );
        assert!(
            lines
                .windows(2)
                .all(|w| w[0]["seq"].as_i64() < w[1]["seq"].as_i64()),
            "oldest first"
        );
    }

    #[test]
    fn a_page_of_the_log_holds_the_records_after_a_seq_up_to_its_limit() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let mut tx = catalog.immediate().expect("begins");
        for n in 0..5 {
            tx.record(&entry(&format!("t{n}")), OffsetDateTime::UNIX_EPOCH)
                .expect("records");
        }
        tx.commit().expect("commits");
        let all = exported(&catalog);
        let second = all[1]["seq"].as_i64().expect("a seq");
        let mut out = Vec::new();
        catalog
            .snapshot()
            .expect("begins")
            .audit_lines(second, Some(2), &mut out)
            .expect("a page");
        let page: Vec<serde_json::Value> = String::from_utf8(out)
            .expect("text")
            .lines()
            .map(|l| serde_json::from_str(l).expect("JSON"))
            .collect();
        assert_eq!(
            page.iter().map(|l| l["target"].clone()).collect::<Vec<_>>(),
            ["t2", "t3"],
            "the two records after the second"
        );
    }

    /// The smallest pool a server starts with leaves one connection for
    /// transactions (the other holds the locks). The one the mark was made
    /// on is back in the pool while the objects go, so it serves the rest.
    #[test]
    fn a_tenant_is_removed_with_the_smallest_pool() {
        let (db, _) = database();
        let (_dir, mut settings) = db.settings("vcon_app");
        settings.pool = 2;
        settings.connect_timeout = std::time::Duration::from_secs(5);
        let one = Database::connect(&settings).expect("the application role connects");
        let (tenant, _, catalog) = tenant_catalog(&one);
        store_one(&catalog, a_uuid(1), 1);
        let mut waiting = None;
        let removed = PgCatalog::remove(&one, tenant, 1000, || {
            waiting = Some(one.idle());
            Ok(())
        });
        assert_eq!(
            waiting,
            Some(1),
            "the connection of the mark waits unused while the objects go"
        );
        assert_eq!(removed, Ok(()), "the rows go on that connection");
        assert_eq!(
            PgCatalog::exists(&one, tenant),
            Ok(false),
            "the tenant is gone"
        );
    }

    #[test]
    fn a_snapshot_reads_one_state_while_a_write_commits() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        store_one(&catalog, a_uuid(1), 1);
        let mut snapshot = catalog.snapshot().expect("begins");
        assert_eq!(snapshot.count_versions(), Ok(1), "one version at the start");
        crate::lock_rank::as_another_thread(|| store_one(&catalog, a_uuid(2), 2));
        assert_eq!(
            snapshot.count_versions(),
            Ok(1),
            "the snapshot does not see the later commit"
        );
        drop(snapshot);
        assert_eq!(
            catalog.snapshot().expect("begins").count_versions(),
            Ok(2),
            "a new snapshot does"
        );
    }

    #[test]
    fn a_second_write_of_a_tenant_waits_for_the_first_to_end() {
        let (db, database) = database();
        let (tenant, key, catalog) = tenant_catalog(&database);
        let mut first = catalog.immediate().expect("the first write begins");
        assert_eq!(
            first.wraps(KeyId([1; 8])),
            Ok(0),
            "its first statement takes the lock"
        );
        let second = std::thread::spawn({
            let database = database.clone();
            move || {
                let catalog = PgCatalog::open(database, tenant, &key).expect("opens");
                let begun = catalog
                    .immediate()
                    .and_then(|mut tx| tx.wraps(KeyId([1; 8])))
                    .map(drop);
                // The transaction borrows the catalog, so it ends first.
                drop(catalog);
                begun
            }
        });
        let waiting = wait(async {
            let admin = db.admin().await;
            within_of(&admin, &waiters(None), "1", LIVE_DEADLINE).await
        });
        assert!(waiting, "the second write waits for the tenant's lock row");
        assert!(
            !second.is_finished(),
            "and its first statement has no answer"
        );
        first.commit().expect("the first commits");
        assert_eq!(
            second.join().expect("the thread ends"),
            Ok(()),
            "then the second begins"
        );
    }

    #[test]
    fn writes_of_two_tenants_do_not_wait_for_each_other() {
        let (_db, database) = database();
        let (_, _, one) = tenant_catalog(&database);
        let (_, _, two) = tenant_catalog(&database);
        let mut held = one.immediate().expect("one tenant's write begins");
        assert_eq!(
            held.wraps(KeyId([1; 8])),
            Ok(0),
            "and holds its tenant's lock"
        );
        crate::lock_rank::as_another_thread(|| store_one(&two, a_uuid(1), 1));
        held.commit().expect("and commits after the other's");
        assert_eq!(
            two.snapshot().expect("begins").count_versions(),
            Ok(1),
            "the other tenant's write was kept"
        );
    }

    #[test]
    fn a_tenant_reads_and_changes_no_row_of_another() {
        let (_db, database) = database();
        let (_, _, one) = tenant_catalog(&database);
        let (_, _, two) = tenant_catalog(&database);
        let version = store_one(&one, a_uuid(1), 1);
        let mut tx = two.immediate().expect("begins");
        assert_eq!(tx.count_versions(), Ok(0), "none of the other's versions");
        assert!(
            tx.vcon_row(a_uuid(1)).expect("reads").is_none(),
            "the same uuid is another vCon in another tenant"
        );
        assert!(
            tx.version_row(version).expect("reads").is_none(),
            "a version id of another tenant finds nothing"
        );
        tx.delete_version(version).expect("deletes nothing");
        tx.commit().expect("commits");
        assert_eq!(
            one.snapshot().expect("begins").count_versions(),
            Ok(1),
            "the first tenant's version is still there"
        );
    }

    #[test]
    fn a_wrap_count_starts_at_none_and_adds_one_a_wrap() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let key = KeyId([3; 8]);
        let mut tx = catalog.immediate().expect("begins");
        assert_eq!(tx.wraps(key), Ok(0), "a key no version is wrapped under");
        for _ in 0..3 {
            tx.add_wrap(key).expect("adds");
        }
        assert_eq!(tx.wraps(key), Ok(3), "three wraps");
        assert_eq!(
            tx.wraps(KeyId([4; 8])),
            Ok(0),
            "another key's count is its own"
        );
        tx.commit().expect("commits");
    }

    #[test]
    fn a_part_that_is_rolled_back_leaves_what_came_before_it() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let mut tx = catalog.immediate().expect("begins");
        tx.add_wrap(KeyId([1; 8])).expect("before the part");
        tx.begin_part().expect("a part");
        tx.add_wrap(KeyId([2; 8])).expect("in the part");
        tx.rollback_part().expect("rolled back");
        tx.begin_part().expect("another part");
        tx.add_wrap(KeyId([3; 8])).expect("in it");
        tx.release_part().expect("kept");
        tx.commit().expect("commits");
        let mut tx = catalog.snapshot().expect("begins");
        assert_eq!(
            (
                tx.wraps(KeyId([1; 8])),
                tx.wraps(KeyId([2; 8])),
                tx.wraps(KeyId([3; 8]))
            ),
            (Ok(1), Ok(0), Ok(1)),
            "the write before, not the part rolled back, and the part kept"
        );
    }

    #[test]
    fn a_transaction_dropped_without_a_commit_keeps_nothing_and_frees_the_lock() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let mut tx = catalog.immediate().expect("begins");
        tx.add_wrap(KeyId([1; 8])).expect("writes");
        drop(tx);
        let mut tx = catalog.immediate().expect("the lock is free");
        assert_eq!(tx.wraps(KeyId([1; 8])), Ok(0), "the write was rolled back");
        tx.commit().expect("commits");
    }

    #[test]
    fn a_pooled_connection_serves_one_tenant_after_another() {
        let (_db, database) = database();
        let (_, _, one) = tenant_catalog(&database);
        let (_, _, two) = tenant_catalog(&database);
        for round in 0..4 {
            store_one(&one, a_uuid(round), 1);
            assert_eq!(
                two.snapshot().expect("begins").count_versions(),
                Ok(0),
                "round {round}: the connection the first tenant used reads the second's rows only"
            );
        }
        assert_eq!(
            one.snapshot().expect("begins").count_versions(),
            Ok(4),
            "the first tenant's four"
        );
    }

    /// One answer of `sql` on `lease`'s connection, outside any
    /// transaction: the text of its first column, None for NULL.
    fn on_the_connection(lease: &super::super::super::pool::Lease, sql: &str) -> Option<String> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(lease.client().query_one(sql, &[]))
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
            .get(0)
    }

    /// The reading of the clock a transaction keeps in its setting
    /// `vcon.clock` ends with it, committed or rolled back: a later
    /// transaction on the same pooled connection whose begin answered no
    /// reading reads its own begin's setting, never an earlier one.
    #[test]
    fn the_clock_reading_ends_with_its_transaction_on_its_pooled_connection() {
        let (_db, database) = database();
        let (tenant, _, _catalog) = tenant_catalog(&database);
        for commit in [true, false] {
            let lease = database.lease().expect("a connection");
            let pid = on_the_connection(&lease, "SELECT pg_backend_pid()::text");
            let tx = PgTx::begin(&database, lease, tenant, None, Begin::Read);
            let at = tx.clock().expect("the transaction's reading");
            // The connection goes back to the pool with the transaction,
            // whichever way it ends.
            if commit {
                tx.finish().expect("commits");
            } else {
                drop(tx);
            }
            // The pool's other connections are held until it gives this
            // one again.
            let mut others = Vec::new();
            let lease = loop {
                let lease = database.lease().expect("a connection");
                if on_the_connection(&lease, "SELECT pg_backend_pid()::text") == pid {
                    break lease;
                }
                others.push(lease);
                assert!(others.len() < 32, "the pool gives the connection again");
            };
            drop(others);
            let left = on_the_connection(&lease, "SELECT current_setting('vcon.clock', true)");
            assert!(
                left.as_deref().is_none_or(str::is_empty),
                "commit {commit}: the reading {at} is gone with its transaction: {left:?}"
            );
            drop(lease);
        }
    }

    #[test]
    fn the_calls_of_a_transaction_are_one_round_trip_each() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let start = database.round_trips();
        let mut tx = catalog.immediate().expect("begins");
        assert_eq!(
            database.round_trips() - start,
            0,
            "the begin waits for the first statement"
        );
        tx.vcon_row(a_uuid(1)).expect("reads");
        assert_eq!(
            database.round_trips() - start,
            1,
            "begin, tenant and lock, with a read and its savepoint"
        );
        tx.add_wrap(KeyId([1; 8])).expect("writes");
        assert_eq!(database.round_trips() - start, 2, "a write");
        tx.commit().expect("commits");
        assert_eq!(database.round_trips() - start, 3, "the commit");
        let start = database.round_trips();
        let mut tx = catalog.snapshot().expect("begins");
        assert_eq!(tx.count_versions(), Ok(0), "reads");
        drop(tx);
        assert_eq!(
            database.round_trips() - start,
            2,
            "a snapshot begins with its read in one and its drop rolls back in one"
        );
    }

    #[test]
    fn a_transaction_that_sends_no_statement_costs_no_round_trip() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let idle = database.idle();
        let start = database.round_trips();
        drop(catalog.snapshot().expect("begins"));
        drop(catalog.immediate().expect("begins"));
        assert_eq!(
            catalog.immediate().expect("begins").commit(),
            Ok(()),
            "nothing to keep is kept"
        );
        assert_eq!(
            database.round_trips(),
            start,
            "no begin, no rollback and no commit was sent"
        );
        assert_eq!(database.idle(), idle, "each connection went back");
    }

    #[test]
    fn a_write_sent_first_is_in_the_transaction_it_began() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let start = database.round_trips();
        let mut tx = catalog.immediate().expect("begins");
        tx.add_wrap(KeyId([1; 8])).expect("writes");
        assert_eq!(
            database.round_trips() - start,
            1,
            "the begin went with the write"
        );
        drop(tx);
        let mut tx = catalog.immediate().expect("begins");
        assert_eq!(
            tx.wraps(KeyId([1; 8])),
            Ok(0),
            "the drop rolled the write back, so it was inside the transaction"
        );
        tx.add_wrap(KeyId([1; 8])).expect("writes");
        tx.commit().expect("commits");
        assert_eq!(
            catalog.snapshot().expect("begins").wraps(KeyId([1; 8])),
            Ok(1),
            "and a committed one is kept"
        );
    }

    #[test]
    fn a_part_sent_first_begins_the_transaction() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let start = database.round_trips();
        let mut tx = catalog.immediate().expect("begins");
        tx.begin_part().expect("a savepoint needs a transaction");
        assert_eq!(
            database.round_trips() - start,
            1,
            "the begin went with the savepoint"
        );
        tx.add_wrap(KeyId([1; 8])).expect("writes");
        tx.rollback_part().expect("back to the savepoint");
        tx.add_wrap(KeyId([2; 8])).expect("writes");
        tx.commit().expect("commits");
        let mut tx = catalog.snapshot().expect("begins");
        assert_eq!(
            (tx.wraps(KeyId([1; 8])), tx.wraps(KeyId([2; 8]))),
            (Ok(0), Ok(1)),
            "the part was undone and the write after it kept"
        );
    }

    #[test]
    fn after_a_purge_the_tables_are_vacuumed() {
        let (db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let version = store_one(&catalog, a_uuid(1), 1);
        let mut tx = catalog.immediate().expect("begins");
        tx.delete_version(version).expect("deletes");
        tx.commit().expect("commits");
        // A stop already asked for and no patience at all: the database
        // has no WAL checkpoint a reader holds off, so neither is used.
        let asked = std::cell::Cell::new(0);
        let stopping = || {
            asked.set(asked.get() + 1);
            true
        };
        assert_eq!(
            catalog.after_purge(&stopping, std::time::Duration::ZERO),
            Ok(crate::backend::Checkpointed::Done),
            "VACUUM is no error"
        );
        assert_eq!(asked.get(), 0, "the stop test is not asked");
        let vacuumed = wait(async {
            let admin = db.admin().await;
            let counted = "SELECT count(*) FROM pg_stat_all_tables \
                 WHERE schemaname = 'vcon' AND relname IN ('version', 'vcon', 'tombstone') \
                   AND vacuum_count > 0";
            within_of(&admin, counted, "3", LIVE_DEADLINE).await
        });
        assert!(
            vacuumed,
            "the role's VACUUM runs on the three tables, by its MAINTAIN grant"
        );
    }

    #[test]
    fn recover_has_nothing_to_do_and_says_so() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let start = database.round_trips();
        assert_eq!(catalog.recover(), Ok(()), "PostgreSQL recovers its own log");
        assert_eq!(database.round_trips(), start, "no statement is sent");
    }

    #[test]
    fn a_second_server_on_the_database_shares_it() {
        let (db, first) = database();
        let (_dir, settings) = db.settings("vcon_app");
        let second = Database::connect(&settings).expect("the second server connects");
        assert_ne!(first.holder(), second.holder(), "two holders of leases");
        assert_eq!(
            PgCatalog::exists(&second, TenantId::generate()),
            Ok(false),
            "the second server reads the database"
        );
    }

    #[test]
    fn a_second_server_is_refused_while_a_command_alone_holds_the_lock() {
        let (db, first) = database();
        first.give_up_lock();
        let (_dir, settings) = db.settings("vcon_app");
        let _alone = Database::connect_as(&settings, super::super::super::schema::Holds::Alone)
            .expect("the command alone");
        let StorageError(why) = Database::connect(&settings).expect_err("refused");
        assert_eq!(
            why,
            format!("catalog.postgres: {SERVER_LOCK_HELD}"),
            "names the lock"
        );
    }

    #[test]
    fn a_server_is_refused_while_migrate_holds_the_locks() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let db = runtime.block_on(Db::migrated());
        let _holder = runtime.block_on(async {
            let holder = db.admin().await;
            holder
                .batch_execute(&format!("SELECT pg_advisory_lock({SERVERS_LOCK})"))
                .await
                .expect("holds the lock migrate takes");
            holder
        });
        let (_dir, settings) = db.settings("vcon_app");
        let StorageError(why) = Database::connect(&settings).expect_err("refused");
        assert!(why.contains("holds this database's lock"), "says so: {why}");
    }

    #[test]
    fn migrate_is_refused_while_a_server_is_connected() {
        let (db, _database) = database();
        let refused = wait(db.migrate_with(MIGRATIONS)).expect_err("refused");
        assert!(
            refused.contains("another server or command holds the database's locks"),
            "says so: {refused}"
        );
    }

    #[test]
    fn a_pool_of_one_is_refused_before_any_connection() {
        let (db, database) = database();
        drop(database);
        let (_dir, mut settings) = db.settings("vcon_app");
        settings.pool = 1;
        settings.hosts = vec!["host.invalid".to_owned()];
        let StorageError(why) = Database::connect(&settings).expect_err("refused");
        assert_eq!(
            why,
            pool_refusal(1),
            "the pool's rule, with no server named"
        );
    }

    #[test]
    fn a_catalog_under_another_key_does_not_open() {
        let (_db, database) = database();
        let (tenant, _, _catalog) = tenant_catalog(&database);
        let other = Key::generate().expect("a key");
        assert_eq!(
            PgCatalog::open(database.clone(), tenant, &other).err(),
            Some(CatalogError::WrongKey),
            "the key id kept with the tenant is another's"
        );
    }

    #[test]
    fn a_tenant_with_no_catalog_does_not_open() {
        let (_db, database) = database();
        let key = Key::generate().expect("a key");
        assert_eq!(
            PgCatalog::open(database.clone(), TenantId::generate(), &key).err(),
            Some(CatalogError::NoTenant),
            "nothing was made for it"
        );
    }

    #[test]
    fn a_catalog_is_not_made_twice() {
        let (_db, database) = database();
        let (tenant, key, _catalog) = tenant_catalog(&database);
        assert_eq!(
            PgCatalog::create(database.clone(), tenant, &key).err(),
            Some(CatalogError::Exists),
            "the tenant has its lock row"
        );
        let other = Key::generate().expect("a key");
        assert_eq!(
            PgCatalog::create(database.clone(), tenant, &other).err(),
            Some(CatalogError::Exists),
            "under another key too"
        );
        assert!(
            PgCatalog::open(database.clone(), tenant, &key).is_ok(),
            "and the first key still opens it"
        );
    }

    #[test]
    fn a_write_of_a_removed_tenant_does_not_begin() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        owner_reads(&db, tenant, "DELETE FROM vcon.tenant_lock RETURNING 'gone'");
        let idle = database.idle();
        let mut tx = catalog.immediate().expect("a connection");
        assert_eq!(
            tx.wraps(KeyId([1; 8])),
            Err(StoreError::Io),
            "no lock row: the tenant was removed, and the first statement says so"
        );
        assert_eq!(
            tx.wraps(KeyId([1; 8])),
            Err(StoreError::Io),
            "a statement after it is refused too"
        );
        assert_eq!(
            tx.commit(),
            Err(CommitError::RolledBack),
            "and the commit says nothing was kept"
        );
        assert_eq!(
            database.idle(),
            idle,
            "the connection went back to the pool"
        );
        assert_eq!(
            catalog.snapshot().expect("a read begins").count_versions(),
            Ok(0),
            "and the connection it used went back to the pool usable"
        );
    }

    #[test]
    fn a_removed_tenant_s_first_write_is_refused_and_writes_nothing() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        owner_reads(&db, tenant, "DELETE FROM vcon.tenant_lock RETURNING 'gone'");
        let mut tx = catalog.immediate().expect("a connection");
        let refused = tx.record(&entry("never"), OffsetDateTime::UNIX_EPOCH);
        let Err(AuditError::Database(why)) = &refused else {
            panic!("the record is refused: {refused:?}");
        };
        assert!(
            why.contains(&format!("tenant {tenant} has no lock row")),
            "the begin's own error, not the statement's: {why}"
        );
        assert_eq!(
            tx.commit(),
            Err(CommitError::RolledBack),
            "nothing was kept"
        );
        assert_eq!(
            owner_reads(&db, tenant, "SELECT count(*) FROM vcon.audit"),
            ["0"],
            "the write sent with the begin did not run"
        );
    }

    #[test]
    fn a_tenant_marked_removing_has_its_first_write_refused_and_writes_nothing() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        owner_reads(
            &db,
            tenant,
            "UPDATE vcon.tenant_lock SET removing = true RETURNING 'marked'",
        );
        let mut tx = catalog.immediate().expect("a connection");
        let refused = tx.record(&entry("never"), OffsetDateTime::UNIX_EPOCH);
        let Err(AuditError::Database(why)) = &refused else {
            panic!("the record is refused: {refused:?}");
        };
        assert!(
            why.contains(&format!("tenant {tenant} has no lock row")),
            "refused as a removed tenant's: {why}"
        );
        assert_eq!(
            tx.commit(),
            Err(CommitError::RolledBack),
            "nothing was kept"
        );
        assert_eq!(
            owner_reads(&db, tenant, "SELECT count(*) FROM vcon.audit"),
            ["0"],
            "the write sent with the begin did not run"
        );
    }

    #[test]
    fn a_tenant_marked_removing_is_still_present_for_the_next_removal() {
        let (db, database) = database();
        let (tenant, _, _catalog) = tenant_catalog(&database);
        owner_reads(
            &db,
            tenant,
            "UPDATE vcon.tenant_lock SET removing = true RETURNING 'marked'",
        );
        assert!(
            PgCatalog::present(&database)
                .expect("present")
                .contains(&tenant),
            "a removal cut off after the mark is made again at the next start"
        );
    }

    #[test]
    fn a_read_snapshot_of_a_tenant_marked_removing_still_begins() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        owner_reads(
            &db,
            tenant,
            "UPDATE vcon.tenant_lock SET removing = true RETURNING 'marked'",
        );
        assert_eq!(
            catalog.snapshot().expect("a read begins").count_versions(),
            Ok(0),
            "a read takes no lock row: its last step, a write, is the one refused"
        );
    }

    #[test]
    fn rolling_back_a_part_does_not_begin_a_removed_tenant_s_write() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        owner_reads(&db, tenant, "DELETE FROM vcon.tenant_lock RETURNING 'gone'");
        let mut tx = catalog.immediate().expect("a connection");
        assert_eq!(
            tx.begin_part(),
            Err(StoreError::Io),
            "the part's savepoint is the first statement"
        );
        assert_eq!(
            tx.rollback_part(),
            Err(StoreError::Io),
            "there is no savepoint to go back to"
        );
        assert_eq!(
            tx.add_wrap(KeyId([1; 8])),
            Err(StoreError::Io),
            "a write after it is refused"
        );
        assert_eq!(
            tx.commit(),
            Err(CommitError::RolledBack),
            "and the commit says nothing was kept"
        );
        assert_eq!(
            owner_reads(&db, tenant, "SELECT count(*) FROM vcon.key_use"),
            ["0"],
            "no write of the removed tenant was kept"
        );
    }

    #[test]
    fn a_first_read_that_fails_leaves_the_transaction_begun_and_usable() {
        let (db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        as_owner(&db, "REVOKE SELECT ON vcon.audit FROM vcon_app");
        let mut tx = catalog.immediate().expect("begins");
        let mut out = Vec::new();
        let failed = tx.audit_lines(0, Some(10), &mut out);
        assert!(
            matches!(failed, Err(AuditError::Database(_))),
            "the read sent with the begin is refused: {failed:?}"
        );
        tx.add_wrap(KeyId([1; 8]))
            .expect("the begin was kept, so a write runs");
        tx.commit().expect("and commits");
        as_owner(&db, "GRANT SELECT ON vcon.audit TO vcon_app");
        assert_eq!(
            catalog.snapshot().expect("begins").wraps(KeyId([1; 8])),
            Ok(1),
            "the write was kept"
        );
    }

    #[test]
    fn a_read_that_fails_leaves_the_transaction_usable() {
        let (db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let mut tx = catalog.immediate().expect("begins");
        tx.record(&entry("before"), OffsetDateTime::UNIX_EPOCH)
            .expect("records");
        // An append reads the log's end (schema version 18), so the role
        // keeps the two columns that read takes, and no other.
        as_owner(
            &db,
            "REVOKE SELECT ON vcon.audit FROM vcon_app; \
             GRANT SELECT (tenant, n) ON vcon.audit TO vcon_app",
        );
        let mut out = Vec::new();
        let failed = tx.audit_lines(0, Some(10), &mut out);
        assert!(
            matches!(failed, Err(AuditError::Database(_))),
            "the read is refused: {failed:?}"
        );
        assert!(out.is_empty(), "and wrote nothing");
        tx.record(&entry("after"), OffsetDateTime::UNIX_EPOCH)
            .expect("the transaction still takes a record");
        assert_eq!(
            tx.wraps(KeyId([1; 8])),
            Ok(0),
            "and a read of another table"
        );
        tx.commit().expect("and commits");
        as_owner(&db, "GRANT SELECT ON vcon.audit TO vcon_app");
        assert_eq!(
            exported(&catalog)
                .iter()
                .map(|l| l["target"].clone())
                .collect::<Vec<_>>(),
            ["before", "after"],
            "both records were kept"
        );
    }

    #[test]
    fn a_write_that_fails_aborts_the_transaction_and_its_commit_is_rolled_back() {
        let (db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let mut tx = catalog.immediate().expect("begins");
        tx.add_wrap(KeyId([1; 8])).expect("a write before");
        as_owner(&db, "REVOKE INSERT ON vcon.tombstone FROM vcon_app");
        assert_eq!(
            tx.tombstone(a_uuid(1), 1),
            Err(StoreError::Io),
            "the write is refused"
        );
        assert_eq!(
            tx.wraps(KeyId([1; 8])),
            Err(StoreError::Io),
            "every later call fails"
        );
        assert_eq!(
            tx.add_wrap(KeyId([1; 8])),
            Err(StoreError::Io),
            "a write too"
        );
        assert_eq!(
            tx.commit(),
            Err(CommitError::RolledBack),
            "and the commit says nothing was kept"
        );
        let mut tx = catalog
            .immediate()
            .expect("the lock and the connection are free");
        assert_eq!(
            tx.wraps(KeyId([1; 8])),
            Ok(0),
            "the write before was not kept"
        );
        tx.commit().expect("commits");
    }

    #[test]
    fn rolling_back_a_part_ends_the_abort_its_failed_write_left() {
        let (db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        as_owner(&db, "REVOKE INSERT ON vcon.tombstone FROM vcon_app");
        let mut tx = catalog.immediate().expect("begins");
        tx.add_wrap(KeyId([1; 8])).expect("before the part");
        tx.begin_part().expect("a part");
        assert_eq!(
            tx.tombstone(a_uuid(1), 1),
            Err(StoreError::Io),
            "the part's write is refused"
        );
        tx.rollback_part().expect("back to the part's start");
        tx.add_wrap(KeyId([1; 8])).expect("the transaction goes on");
        tx.commit().expect("and commits");
        assert_eq!(
            catalog.snapshot().expect("begins").wraps(KeyId([1; 8])),
            Ok(2),
            "both writes outside the part were kept"
        );
    }

    #[test]
    fn a_commit_whose_connection_is_lost_is_unknown_and_the_connection_is_not_reused() {
        let (db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let idle = database.idle();
        assert!(idle >= 1, "the connection that made the tenant waits");
        let mut tx = catalog.immediate().expect("begins");
        tx.add_wrap(KeyId([1; 8])).expect("writes");
        let ended = wait(async {
            // A role may end a session of its own.
            let same_role = db.app().await;
            value(
                &same_role,
                "SELECT count(pg_terminate_backend(pid)) FROM pg_stat_activity \
                 WHERE datname = current_database() AND state = 'idle in transaction' \
                   AND pid <> pg_backend_pid()",
            )
            .await
        });
        assert_eq!(ended, "1", "the one open transaction's connection is ended");
        assert_eq!(
            tx.commit(),
            Err(CommitError::Unknown),
            "no answer to COMMIT, or the notice that the session was ended"
        );
        assert_eq!(
            database.idle(),
            idle - 1,
            "the lost connection did not go back to the pool"
        );
        let mut tx = catalog.immediate().expect("a new connection");
        assert_eq!(
            tx.wraps(KeyId([1; 8])),
            Ok(0),
            "the server rolled the lost transaction back"
        );
        tx.commit().expect("commits");
    }

    #[test]
    fn the_commit_faults_a_test_sets_end_the_transaction_as_they_say() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        catalog.fail_commit(1, CommitError::Unknown);
        let idle = database.idle();
        assert!(idle >= 1, "the connection that made the tenant waits");
        let mut tx = catalog.immediate().expect("begins");
        tx.add_wrap(KeyId([1; 8])).expect("writes");
        assert_eq!(
            tx.commit(),
            Err(CommitError::Unknown),
            "reported as unknown"
        );
        // This connection is sound, and is closed all the same: after an
        // unknown commit a connection is not used again.
        assert_eq!(
            database.idle(),
            idle - 1,
            "the connection of an unknown commit did not go back to the pool"
        );
        catalog.fail_commit(2, CommitError::RolledBack);
        let mut tx = catalog.immediate().expect("begins");
        tx.add_wrap(KeyId([1; 8])).expect("writes");
        tx.commit().expect("the first commit after is real");
        let mut tx = catalog.immediate().expect("begins");
        tx.add_wrap(KeyId([1; 8])).expect("writes");
        assert_eq!(
            tx.commit(),
            Err(CommitError::RolledBack),
            "the second is rolled back"
        );
        assert_eq!(
            catalog.snapshot().expect("begins").wraps(KeyId([1; 8])),
            Ok(2),
            "the unknown one was kept, the real one too, the rolled back one not"
        );
    }

    #[test]
    fn a_sealed_value_copied_to_another_row_does_not_open() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        let one = store_one(&catalog, a_uuid(1), 1);
        let two = store_one(&catalog, a_uuid(2), 2);
        owner_reads(
            &db,
            tenant,
            &format!(
                "UPDATE vcon.version SET form_sealed = \
                 (SELECT form_sealed FROM vcon.version WHERE version = '\\x{one}') \
                 WHERE version = '\\x{two}' RETURNING 'moved'"
            ),
        );
        let mut tx = catalog.snapshot().expect("begins");
        assert!(
            matches!(tx.version_row(two), Err(StoreError::Damaged)),
            "the form sealed for another version is damage"
        );
        assert!(
            tx.version_row(one).expect("reads").is_some(),
            "the row it was sealed for still opens"
        );
    }

    #[test]
    fn a_sealed_uuid_copied_to_another_vcon_does_not_open() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        store_one(&catalog, a_uuid(1), 1);
        store_one(&catalog, a_uuid(2), 2);
        owner_reads(
            &db,
            tenant,
            "UPDATE vcon.vcon SET uuid_sealed = \
             (SELECT uuid_sealed FROM vcon.vcon ORDER BY stored_at LIMIT 1) \
             WHERE stored_at = 2 RETURNING 'moved'",
        );
        let page = catalog.snapshot().expect("begins").page(&PageQuery {
            before: None,
            since: None,
            until: None,
            rows: 10,
            consented: false,
        });
        assert!(
            matches!(page, Err(StoreError::Damaged)),
            "a uuid sealed for another row is damage, never another vCon's uuid"
        );
    }

    #[test]
    fn a_row_sealed_under_another_tenants_key_does_not_open() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        let (other, _, theirs) = tenant_catalog(&database);
        let version = store_one(&catalog, a_uuid(1), 1);
        let their_version = store_one(&theirs, a_uuid(1), 1);
        let sealed = owner_reads(
            &db,
            other,
            &format!(
                "SELECT encode(form_sealed, 'hex') FROM vcon.version \
                 WHERE version = '\\x{their_version}'"
            ),
        );
        owner_reads(
            &db,
            tenant,
            &format!(
                "UPDATE vcon.version SET form_sealed = '\\x{}' WHERE version = '\\x{version}' \
                 RETURNING 'planted'",
                sealed[0]
            ),
        );
        assert!(
            matches!(
                catalog.snapshot().expect("begins").version_row(version),
                Err(StoreError::Damaged)
            ),
            "another tenant's sealed value is damage here"
        );
    }

    #[test]
    fn a_sealed_value_cut_short_or_changed_is_damage() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        let version = store_one(&catalog, a_uuid(1), 1);
        for change in [
            "set_byte(size_sealed, 20, get_byte(size_sealed, 20) # 1)",
            "substring(size_sealed from 1 for 5)",
            "''::bytea",
        ] {
            owner_reads(
                &db,
                tenant,
                &format!("UPDATE vcon.version SET size_sealed = {change} RETURNING 'changed'"),
            );
            assert!(
                matches!(
                    catalog.snapshot().expect("begins").unpacked(),
                    Err(StoreError::Damaged)
                ),
                "{change}: the size does not open"
            );
        }
        assert!(
            catalog
                .snapshot()
                .expect("begins")
                .is_unpacked(version)
                .expect("a clear column still reads"),
            "the clear columns are not touched by it"
        );
    }

    #[test]
    fn a_backup_into_a_file_is_not_a_postgres_catalogs() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let dir = tempfile::tempdir().expect("a directory");
        assert!(
            matches!(
                catalog.backup_into(&dir.path().join("copy.sqlite")),
                Err(StoreError::Io)
            ),
            "the database's own backup is the catalog's"
        );
        assert_eq!(
            catalog.unpack_copy(&dir.path().join("copy.sqlite")),
            Err(StoreError::Io),
            "and there is no copy to unpack"
        );
        assert_eq!(
            std::fs::read_dir(dir.path()).expect("reads").count(),
            0,
            "no file was made"
        );
    }

    #[test]
    fn a_count_adds_only_to_a_record_a_count_made() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        // The minute's first instant: a record and a count hold one time.
        let at = OffsetDateTime::UNIX_EPOCH + time::Duration::minutes(3);
        let mut tx = catalog.immediate().expect("begins");
        tx.record(&entry("same"), at).expect("records");
        tx.count(&entry("same"), at).expect("counts");
        tx.commit().expect("commits");
        let counts: Vec<i64> = exported(&catalog)
            .iter()
            .map(|l| l["count"].as_i64().expect("a count"))
            .collect();
        assert_eq!(
            counts,
            [1, 1],
            "the request's own record is not changed by a later count"
        );
    }

    #[test]
    fn a_record_with_no_target_and_no_status_is_exported_with_nulls() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let mut tx = catalog.immediate().expect("begins");
        let version = VersionId::generate();
        tx.record(
            &Entry {
                actor: Actor::Sweep,
                action: Action::Purge,
                target: None,
                version: Some(version),
                status: crate::audit::NO_ANSWER,
            },
            OffsetDateTime::UNIX_EPOCH,
        )
        .expect("records");
        tx.count(
            &Entry {
                actor: Actor::Sweep,
                action: Action::Purge,
                target: None,
                version: None,
                status: crate::audit::NO_ANSWER,
            },
            OffsetDateTime::UNIX_EPOCH,
        )
        .expect("counts");
        tx.count(
            &Entry {
                actor: Actor::Sweep,
                action: Action::Purge,
                target: None,
                version: None,
                status: crate::audit::NO_ANSWER,
            },
            OffsetDateTime::UNIX_EPOCH,
        )
        .expect("counts the same record");
        tx.commit().expect("commits");
        let lines = exported(&catalog);
        assert_eq!(
            lines.len(),
            2,
            "one record and one counted record: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .all(|l| l["target"].is_null() && l["status"].is_null()),
            "no target and no status: {lines:?}"
        );
        assert_eq!(
            (lines[0]["version"].as_str(), lines[1]["count"].as_i64()),
            (Some(version.to_string().as_str()), Some(2)),
            "the version as text, and NULLs matched by the count"
        );
    }

    #[test]
    fn a_hold_a_delete_and_a_tombstone_read_back() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let version = store_one(&catalog, a_uuid(1), 10);
        let mut tx = catalog.immediate().expect("begins");
        tx.set_hold(a_uuid(1), true).expect("holds");
        tx.mark_deleted(a_uuid(1), 20).expect("deletes");
        let hidden = tx
            .hidden_row(version)
            .expect("reads")
            .expect("a hidden row");
        assert_eq!(
            (hidden.uuid, hidden.stored_at, hidden.held, hidden.deleted),
            (a_uuid(1), 10, true, true),
            "the uuid opened, and the hold and the delete"
        );
        assert_eq!(tx.count_held(), Ok(1), "one vCon held");
        assert_eq!(
            tx.hidden_versions(a_uuid(1)),
            Ok(vec![version]),
            "the version is hidden"
        );
        assert_eq!(
            tx.hidden_versions(a_uuid(2)),
            Ok(vec![]),
            "none for another uuid"
        );
        tx.delete_version(version).expect("purges the version");
        tx.tombstone(a_uuid(1), 30).expect("and leaves a tombstone");
        assert_eq!(tx.tombstoned(a_uuid(1)), Ok(true), "the uuid is gone");
        assert_eq!(tx.tombstoned(a_uuid(2)), Ok(false), "another is not");
        assert!(
            tx.vcon_row(a_uuid(1)).expect("reads").is_none(),
            "and its vCon row with it"
        );
        tx.commit().expect("commits");
    }

    /// The nil uuid is a uuid like any other: its HMAC puts it anywhere
    /// among the vCons of one time, and a page after it goes on from there.
    /// Release 0.7.3 took it for the end of that time, and left out every
    /// vCon after it.
    #[test]
    fn a_page_after_the_nil_uuid_goes_on_within_its_time() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let mut all = vec![Uuid::nil()];
        all.extend((1..=20).map(a_uuid));
        for uuid in &all {
            store_one(&catalog, *uuid, 50);
        }
        let page = |before| {
            catalog
                .snapshot()
                .expect("begins")
                .page(&PageQuery {
                    before,
                    since: None,
                    until: None,
                    rows: 1,
                    consented: false,
                })
                .expect("a page")
        };
        let mut seen = Vec::new();
        let mut before = None;
        while let Some(row) = page(before).pop() {
            before = Some(Before::Vcon(row.stored_at, row.uuid));
            seen.push(row.uuid);
            assert!(seen.len() <= all.len(), "none is given twice");
        }
        seen.sort_unstable();
        all.sort_unstable();
        assert_eq!(seen, all, "each is given once");
        assert!(
            page(Some(Before::Time(50))).is_empty(),
            "and none after the end of their time"
        );
    }

    #[test]
    fn a_page_with_no_vcon_and_a_cursor_past_the_last_are_empty() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        let query = |before| PageQuery {
            before,
            since: None,
            until: None,
            rows: 5,
            consented: false,
        };
        assert_eq!(
            catalog
                .snapshot()
                .expect("begins")
                .page(&query(None))
                .expect("a page")
                .len(),
            0,
            "an empty tenant"
        );
        store_one(&catalog, a_uuid(1), 50);
        assert_eq!(
            catalog
                .snapshot()
                .expect("begins")
                .page(&query(Some(Before::Vcon(50, a_uuid(1)))))
                .expect("a page")
                .len(),
            0,
            "nothing before the only vCon"
        );
        assert_eq!(
            catalog
                .snapshot()
                .expect("begins")
                .page(&PageQuery {
                    before: None,
                    since: Some(51),
                    until: None,
                    rows: 5,
                    consented: false,
                })
                .expect("a page")
                .len(),
            0,
            "nothing stored since a later time"
        );
    }

    #[test]
    fn a_snapshot_takes_no_write() {
        let (_db, database) = database();
        let (_, _, catalog) = tenant_catalog(&database);
        drop(catalog.snapshot().expect("a read begins and ends"));
        let idle = database.idle();
        assert!(idle >= 1, "the read's connection waits in the pool");
        let mut tx = catalog.snapshot().expect("begins");
        assert_eq!(
            tx.add_wrap(KeyId([1; 8])),
            Err(StoreError::Io),
            "a read-only transaction refuses the write"
        );
        assert_eq!(
            tx.commit(),
            Err(CommitError::RolledBack),
            "and ends rolled back"
        );
        // The same refusal is what a server turned read-only gives every
        // write, so a connection that met it is closed, not kept.
        assert_eq!(
            database.idle(),
            idle - 1,
            "the connection that was refused a write did not go back to the pool"
        );
        drop(catalog.snapshot().expect("a read on a new connection"));
        assert_eq!(database.idle(), idle, "which is kept as the first was");
    }

    #[test]
    fn a_server_connects_the_moment_another_has_stopped() {
        let (db, database) = database();
        database.give_up_lock();
        drop(database);
        let (_dir, settings) = db.settings("vcon_app");
        for round in 0..5 {
            let database = Database::connect(&settings)
                .unwrap_or_else(|e| panic!("round {round}: the lock is free: {e:?}"));
            assert_eq!(
                PgCatalog::exists(&database, TenantId::generate()),
                Ok(false),
                "round {round}: and the server reads the database"
            );
            database.give_up_lock();
        }
    }

    // A server that stops gives the lock up itself, while its connection
    // still answers: the next server does not wait for PostgreSQL to
    // notice a closed connection. Here the first server's connections are
    // all still open when the second connects.
    #[test]
    fn a_server_that_has_given_up_the_lock_lets_the_next_in_while_still_connected() {
        let (db, first) = database();
        let (_dir, settings) = db.settings("vcon_app");
        let alone = super::super::super::schema::Holds::Alone;
        assert!(
            Database::connect_as(&settings, alone).is_err(),
            "a command alone is refused while the server holds the lock"
        );
        first.give_up_lock();
        let command = Database::connect_as(&settings, alone).expect("the lock is free at once");
        assert_eq!(
            PgCatalog::exists(&command, TenantId::generate()),
            Ok(false),
            "the command reads the database"
        );
        assert_eq!(
            PgCatalog::exists(&first, TenantId::generate()),
            Ok(false),
            "and the first's pool still answers until it is dropped"
        );
        first.give_up_lock();
        assert!(
            Database::connect(&settings).is_err(),
            "giving up twice takes nothing from the command"
        );
    }

    #[test]
    fn a_migrate_refused_by_one_lock_does_not_keep_the_other() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let db = runtime.block_on(Db::migrated());
        let holder = runtime.block_on(async {
            let holder = db.admin().await;
            holder
                .batch_execute(&format!("SELECT pg_advisory_lock({COMMANDS_LOCK})"))
                .await
                .expect("a command's lock");
            holder
        });
        // migrate gets the servers' lock, is refused the commands', and
        // gives the first back before it answers.
        let refused = runtime
            .block_on(db.migrate_with(MIGRATIONS))
            .expect_err("refused");
        assert!(refused.contains("another"), "says so: {refused}");
        let (_dir, settings) = db.settings("vcon_app");
        assert!(
            Database::connect(&settings).is_ok(),
            "a server takes the servers' lock at once"
        );
        drop(holder);
    }

    #[test]
    fn a_pool_of_two_serves_one_transaction_at_a_time() {
        let (db, database) = database();
        drop(database);
        let (_dir, mut settings) = db.settings("vcon_app");
        settings.pool = 2;
        let database = Database::connect(&settings).expect("the smallest pool connects");
        let (_, _, catalog) = tenant_catalog(&database);
        store_one(&catalog, a_uuid(1), 1);
        assert_eq!(
            catalog.snapshot().expect("begins").count_versions(),
            Ok(1),
            "one connection holds the lock and the other serves"
        );
    }

    #[test]
    fn a_store_call_costs_a_fixed_number_of_round_trips() {
        let (_db, database) = database();
        let (s3, _) = bucket(false);
        let harness = CatalogAndS3 {
            catalog: postgres_catalogs(&database),
            s3,
            packed: false,
            age: on_the_test_clock(),
        };
        let fresh = harness.fresh(TestClock::at(conformance::START));
        let who = Caller {
            key: Key::generate().expect("key").id(),
        };
        let uuid = "01a07da8-c2bb-83e5-b9a2-279e0d16bc01";
        let (found, body) = conformance::vcon(uuid, "counted");
        let start = database.round_trips();
        fresh.store.create(&who, &found, &body).expect("creates");
        let create = database.round_trips() - start;
        let start = database.round_trips();
        fresh.store.get(&who, found.uuid).expect("reads");
        let get = database.round_trips() - start;
        let start = database.round_trips();
        fresh
            .store
            .list(
                &who,
                &ListQuery {
                    limit: 10,
                    cursor: None,
                    since: None,
                    until: None,
                },
            )
            .expect("lists");
        let list = database.round_trips() - start;
        assert_eq!(
            (create, get, list),
            (CREATE_TRIPS, GET_TRIPS, LIST_TRIPS),
            "create, get and a list page, each counted at the database"
        );
    }

    /// A store on a new database with one vCon stored, its caller and the
    /// vCon's uuid.
    fn store_with_one() -> (Db, conformance::Fresh, Caller, Uuid) {
        let (db, database) = database();
        let (s3, _) = bucket(false);
        let harness = CatalogAndS3 {
            catalog: postgres_catalogs(&database),
            s3,
            packed: false,
            age: on_the_test_clock(),
        };
        let fresh = harness.fresh(TestClock::at(conformance::START));
        let who = Caller {
            key: Key::generate().expect("key").id(),
        };
        let (found, body) = conformance::vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc02", "kept");
        fresh.store.create(&who, &found, &body).expect("creates");
        (db, fresh, who, found.uuid)
    }

    /// Makes every new audit record of the database refused, as the local
    /// tests do with a trigger (`Store::break_audit`).
    fn refuse_records(db: &Db) {
        as_owner(
            db,
            "CREATE FUNCTION vcon.test_no_audit() RETURNS trigger LANGUAGE plpgsql \
             AS 'BEGIN RAISE EXCEPTION ''no audit''; END'; \
             CREATE TRIGGER a_test_no_audit BEFORE INSERT ON vcon.audit \
             FOR EACH ROW EXECUTE FUNCTION vcon.test_no_audit()",
        );
    }

    /// Lets records be written again.
    fn take_records(db: &Db) {
        as_owner(db, "DROP TRIGGER a_test_no_audit ON vcon.audit");
    }

    #[test]
    fn a_create_whose_record_is_refused_stores_nothing() {
        let (db, fresh, who, _) = store_with_one();
        refuse_records(&db);
        let (found, body) = conformance::vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc03", "never");
        assert_eq!(
            fresh.store.create(&who, &found, &body).map(drop),
            Err(StoreError::AuditFailed),
            "no record, no write"
        );
        take_records(&db);
        assert_eq!(
            fresh.store.get(&who, found.uuid).map(drop),
            Err(StoreError::NotFound),
            "the vCon was not stored"
        );
    }

    #[test]
    fn a_read_whose_record_is_refused_gives_no_body() {
        let (db, fresh, who, uuid) = store_with_one();
        refuse_records(&db);
        assert_eq!(
            fresh.store.get(&who, uuid).map(drop),
            Err(StoreError::AuditFailed),
            "no record, no body"
        );
        take_records(&db);
        assert!(
            fresh.store.get(&who, uuid).is_ok(),
            "and the vCon is read once a record can be written"
        );
    }

    #[test]
    fn a_list_whose_record_is_refused_gives_no_page() {
        let (db, fresh, who, _) = store_with_one();
        refuse_records(&db);
        let query = ListQuery {
            limit: 10,
            cursor: None,
            since: None,
            until: None,
        };
        assert_eq!(
            fresh.store.list(&who, &query).map(drop),
            Err(StoreError::AuditFailed),
            "no record, no page"
        );
    }

    #[test]
    fn a_delete_whose_record_is_refused_deletes_nothing() {
        let (db, fresh, who, uuid) = store_with_one();
        refuse_records(&db);
        assert_eq!(
            fresh
                .store
                .delete(&who, uuid, crate::retention::Retention::Years(7)),
            Err(StoreError::AuditFailed),
            "no record, no delete"
        );
        take_records(&db);
        assert!(
            fresh.store.get(&who, uuid).is_ok(),
            "the vCon is still there"
        );
    }

    #[test]
    fn a_page_of_the_log_whose_record_is_refused_is_not_given() {
        let (db, fresh, who, _) = store_with_one();
        refuse_records(&db);
        let query = crate::audit::AuditQuery {
            after: 0,
            limit: 10,
        };
        assert_eq!(
            fresh.store.audit_page(&who, &query),
            Err(StoreError::AuditFailed),
            "the read of the log is recorded too, or not carried out"
        );
    }

    #[test]
    fn the_server_s_own_statements_pass_the_append_only_triggers() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        let mut tx = catalog.immediate().expect("begins");
        for _ in 0..3 {
            tx.count(&entry("counted"), OffsetDateTime::UNIX_EPOCH)
                .expect("counts");
        }
        tx.record(&entry("counted"), OffsetDateTime::UNIX_EPOCH)
            .expect("records");
        tx.commit().expect("commits");
        assert_eq!(
            owner_reads(
                &db,
                tenant,
                "SELECT count::text || ' ' || counted::text FROM vcon.audit ORDER BY seq"
            ),
            ["3 true", "1 false"],
            "one counted record added to twice, and one record of its own"
        );
    }

    #[test]
    fn a_change_the_log_refuses_is_an_audit_failure_and_keeps_the_record() {
        let (db, database) = database();
        let (tenant, _, catalog) = tenant_catalog(&database);
        let mut tx = catalog.immediate().expect("begins");
        tx.record(&entry("kept"), OffsetDateTime::UNIX_EPOCH)
            .expect("records");
        tx.commit().expect("commits");
        // A record made by `record` is not counted; marked so around the
        // server, it would take the next count.
        as_owner(&db, "GRANT UPDATE (counted) ON vcon.audit TO vcon_app");
        let app_marks = wait(async {
            in_scope(
                &db.app().await,
                &tenant.to_string(),
                "UPDATE vcon.audit SET counted = true",
            )
            .await
        });
        assert_eq!(
            app_marks.map(drop),
            Err(
                "an audit record is not changed, but for a larger count of a counted record"
                    .to_owned()
            ),
            "the trigger holds a role that was granted more than the schema grants"
        );
        assert_eq!(
            owner_reads(
                &db,
                tenant,
                "SELECT count::text || ' ' || counted::text FROM vcon.audit"
            ),
            ["1 false"],
            "the record is as written"
        );
    }
}
