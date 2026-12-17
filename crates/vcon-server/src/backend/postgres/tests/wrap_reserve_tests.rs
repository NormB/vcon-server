// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The wrap reserve on a PostgreSQL catalog that more than one server
//! shares. Each server's Store holds a reserve of its own, and each
//! reservation adds its wraps to `vcon.key_use` under the tenant's lock
//! and the key row's lock before the first of them is made, so the wraps
//! all servers make together never pass the count, and the count never
//! passes the NIST SP 800-38D 8.3 limit of 2^32 for the key. The live
//! tests need a PostgreSQL server.

#[cfg(feature = "backend-tests")]
mod on_a_server {
    use std::sync::Arc;

    use super::super::super::catalog::{Database, PgCatalog};
    use super::super::catalog_tests::on_a_server::database;
    use super::super::schema_tests::live::{Db, in_scope};
    use crate::backend::conformance::{START, TestClock, vcon};
    use crate::backend::local::LocalObjects;
    use crate::envelope::{self, Key, MAX_WRAPS};
    use crate::fs::OsFs;
    use crate::ids::TenantId;
    use crate::store::{Caller, Created, Store, StoreError, WRAP_RESERVE};
    use tokio_postgres::SimpleQueryMessage;

    /// A tenant on a database of the test's own, and what a server needs
    /// to open a Store of it: each server's objects go to a directory of
    /// its own, so the wraps each made can be counted apart.
    struct Tenant {
        tenant: TenantId,
        /// The tenant key, wrapped under `master`: each server unwraps a
        /// copy of its own, as each server's start does.
        master: Key,
        wrapped: Vec<u8>,
        catalog_key: Key,
        database: Arc<Database>,
        caller: Caller,
    }

    impl Tenant {
        fn key(&self) -> Key {
            let ctx = envelope::Context::Tenant {
                tenant: self.tenant,
            };
            envelope::unwrap(&self.master, &ctx, &self.wrapped).expect("the tenant key")
        }
    }

    /// One server's Store of the tenant, and its objects directory.
    struct Server {
        store: Store,
        objects: tempfile::TempDir,
    }

    /// The test's database (bound first, so it is dropped last) and a new
    /// tenant on it, its catalog made.
    fn tenant() -> (Db, Tenant) {
        let (db, database) = database();
        let tenant = TenantId::generate();
        let key = Key::generate().expect("a tenant key");
        let catalog_key = envelope::catalog_key(&key).expect("the catalog key");
        PgCatalog::create(database.clone(), tenant, &catalog_key).expect("the catalog");
        let master = Key::generate().expect("a master key");
        let wrapped = envelope::wrap(&master, &envelope::Context::Tenant { tenant }, &key);
        let caller = Caller {
            key: Key::generate().expect("a key").id(),
        };
        (
            db,
            Tenant {
                tenant,
                master,
                wrapped,
                catalog_key,
                database,
                caller,
            },
        )
    }

    /// A server's Store of the tenant, as `serve` opens it: a catalog of
    /// its own on the shared database, and an empty reserve.
    fn server(t: &Tenant) -> Server {
        let objects = tempfile::tempdir().expect("a directory");
        let catalog = PgCatalog::open(t.database.clone(), t.tenant, &t.catalog_key)
            .expect("a catalog of the server's own");
        let store = Store::open_on(
            t.tenant,
            t.key(),
            Box::new(catalog),
            Arc::new(LocalObjects::new(objects.path().to_owned(), Arc::new(OsFs))),
            None,
            Arc::new(OsFs),
            TestClock::at(START),
            Some(crate::store::pending::Writers::Maybe),
        )
        .expect("opens");
        Server { store, objects }
    }

    fn uuid(n: u32) -> String {
        format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
    }

    fn create(t: &Tenant, s: &Server, n: u32) -> Result<Created, StoreError> {
        let (found, body) = vcon(&uuid(n), &format!("vcon {n}"));
        s.store.create(&t.caller, &found, &body)
    }

    /// The wraps the server made: one object each.
    fn made(s: &Server) -> i64 {
        let n = std::fs::read_dir(s.objects.path())
            .expect("the objects directory")
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .count();
        i64::try_from(n).expect("a count")
    }

    /// `statement` in a transaction of the tenant's scope (the row-level
    /// security policies refuse the table without one), as the database's
    /// owner; the first column of its first row.
    fn in_tenant(db: &Db, t: &Tenant, statement: &str) -> Option<String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let messages = runtime
            .block_on(async { in_scope(&db.admin().await, &t.tenant.to_string(), statement).await })
            .unwrap_or_else(|e| panic!("{statement}: {e}"));
        messages.into_iter().find_map(|m| match m {
            SimpleQueryMessage::Row(row) => row.get(0).map(str::to_owned),
            _ => None,
        })
    }

    /// The tenant key's count in `vcon.key_use`, read as an operator would.
    fn counted(db: &Db, t: &Tenant) -> i64 {
        in_tenant(db, t, "SELECT coalesce(sum(wraps), 0) FROM vcon.key_use")
            .expect("a row")
            .parse()
            .expect("a count")
    }

    /// Sets the key's count so `left` wraps remain before the limit.
    fn leave(db: &Db, t: &Tenant, left: i64) {
        let limit = i64::try_from(MAX_WRAPS).expect("fits");
        in_tenant(
            db,
            t,
            &format!("UPDATE vcon.key_use SET wraps = {}", limit - left),
        );
        assert_eq!(counted(db, t), limit - left, "the count is set");
    }

    /// The vCon a test stores first, on a server of its own, to make the
    /// key's row: a number no later write of the test uses, since each
    /// server reads only its own objects.
    const FIRST: u32 = 0xffff_fff0;

    const BLOCK: i64 = WRAP_RESERVE as i64;
    const LIMIT: i64 = 1 << 32;

    /// `writes` creates on `s` from `threads` threads at once, numbered from
    /// `from`; how many were stored and how many refused at the limit.
    fn at_once(t: &Tenant, s: &Server, from: u32, writes: u32, threads: u32) -> (u32, u32) {
        std::thread::scope(|scope| {
            let writers: Vec<_> = (0..threads)
                .map(|w| {
                    scope.spawn(move || {
                        let (mut stored, mut refused) = (0, 0);
                        for n in (w..writes).step_by(threads as usize) {
                            match create(t, s, from + n) {
                                Ok(Created::New(_)) => stored += 1,
                                Err(StoreError::LimitReached) => refused += 1,
                                other => panic!("write {n}: stored or refused, got {other:?}"),
                            }
                        }
                        (stored, refused)
                    })
                })
                .collect();
            writers
                .into_iter()
                .map(|w| w.join().expect("a writer ends"))
                .fold((0, 0), |(s, r), (s2, r2)| (s + s2, r + r2))
        })
    }

    // Success.

    #[test]
    fn a_servers_first_create_counts_a_whole_block() {
        let (db, t) = tenant();
        let one = server(&t);
        create(&t, &one, 1).expect("stored");
        assert_eq!(counted(&db, &t), BLOCK, "one block counted");
        assert_eq!(made(&one), 1, "one wrap made");
    }

    #[test]
    fn creates_within_a_block_count_nothing_more() {
        let (db, t) = tenant();
        let one = server(&t);
        for n in 0..5 {
            create(&t, &one, n).expect("stored");
        }
        assert_eq!(counted(&db, &t), BLOCK, "still one block");
        assert_eq!(made(&one), 5, "five wraps made");
    }

    #[test]
    fn two_servers_each_count_a_block_of_their_own() {
        let (db, t) = tenant();
        let (one, two) = (server(&t), server(&t));
        create(&t, &one, 1).expect("stored on one");
        create(&t, &two, 2).expect("stored on two");
        assert_eq!(counted(&db, &t), 2 * BLOCK, "a block for each server");
    }

    #[test]
    fn two_servers_writing_at_once_never_make_a_wrap_past_the_count() {
        let (db, t) = tenant();
        let (one, two) = (server(&t), server(&t));
        let writes = 2 * WRAP_RESERVE as u32 + 3;
        let ((a, _), (b, _)) = std::thread::scope(|scope| {
            let first = scope.spawn(|| at_once(&t, &one, 0, writes, 4));
            let second = scope.spawn(|| at_once(&t, &two, 100_000, writes, 4));
            (
                first.join().expect("server one ends"),
                second.join().expect("server two ends"),
            )
        });
        assert_eq!((a, b), (writes, writes), "every write stored");
        let made = made(&one) + made(&two);
        assert_eq!(made, 2 * i64::from(writes), "one wrap per write");
        let counted = counted(&db, &t);
        assert!(made <= counted, "{made} made, {counted} counted");
        assert!(
            counted - made <= 2 * (BLOCK - 1),
            "at most a block less one unused per server: {made} made, {counted} counted"
        );
    }

    /// A server's first create reserves its wraps in one statement; the
    /// next takes its wrap from the reserve and sends none for it
    /// (catalog_tests.rs CREATE_TRIPS holds the first).
    #[test]
    fn a_create_from_the_reserve_costs_one_round_trip_less() {
        let (_db, t) = tenant();
        let one = server(&t);
        let start = t.database.round_trips();
        create(&t, &one, 1).expect("stored");
        let first = t.database.round_trips() - start;
        let start = t.database.round_trips();
        create(&t, &one, 2).expect("stored");
        let next = t.database.round_trips() - start;
        assert_eq!(
            (first, next),
            (12, 11),
            "a reserving create, then one from the reserve"
        );
    }

    #[test]
    fn a_restarted_server_counts_a_new_block() {
        let (db, t) = tenant();
        let one = server(&t);
        create(&t, &one, 1).expect("stored");
        drop(one);
        let again = server(&t);
        create(&t, &again, 2).expect("stored after the restart");
        assert_eq!(
            counted(&db, &t),
            2 * BLOCK,
            "the old reserve is counted, never made"
        );
    }

    #[test]
    fn a_replace_takes_its_wrap_from_the_servers_reserve() {
        let (db, t) = tenant();
        let one = server(&t);
        let (found, body) = vcon(&uuid(1), "first");
        let Ok(Created::New(old)) = one.store.create(&t.caller, &found, &body) else {
            panic!("stored")
        };
        let (_, newer) = vcon(&uuid(1), "second");
        one.store
            .replace(&t.caller, old, &found, &newer)
            .expect("replaced");
        assert_eq!(counted(&db, &t), BLOCK, "one block for both writes");
        assert_eq!(made(&one), 2, "two wraps made");
    }

    // Failure.

    #[test]
    fn a_key_at_the_limit_refuses_and_counts_nothing_more() {
        let (db, t) = tenant();
        create(&t, &server(&t), FIRST).expect("the key's row made");
        leave(&db, &t, 0);
        let one = server(&t);
        assert_eq!(
            create(&t, &one, 1),
            Err(StoreError::LimitReached),
            "refused"
        );
        assert_eq!(made(&one), 0, "no wrap made");
        assert_eq!(counted(&db, &t), LIMIT, "the count stays at the limit");
    }

    #[test]
    fn a_replace_at_the_limit_is_refused_and_counts_nothing_more() {
        let (db, t) = tenant();
        let first = server(&t);
        let (found, body) = vcon(&uuid(1), "first");
        let Ok(Created::New(old)) = first.store.create(&t.caller, &found, &body) else {
            panic!("stored")
        };
        drop(first);
        leave(&db, &t, 0);
        let one = server(&t);
        let (_, newer) = vcon(&uuid(1), "second");
        assert_eq!(
            one.store.replace(&t.caller, old, &found, &newer),
            Err(StoreError::LimitReached),
            "refused"
        );
        assert_eq!(made(&one), 0, "no wrap made");
        assert_eq!(counted(&db, &t), LIMIT, "the count stays at the limit");
    }

    #[test]
    fn two_servers_at_the_limit_both_refuse() {
        let (db, t) = tenant();
        create(&t, &server(&t), FIRST).expect("the key's row made");
        leave(&db, &t, 0);
        let (one, two) = (server(&t), server(&t));
        assert_eq!(at_once(&t, &one, 0, 4, 2), (0, 4), "server one refuses");
        assert_eq!(at_once(&t, &two, 100, 4, 2), (0, 4), "server two refuses");
        assert_eq!(made(&one) + made(&two), 0, "no wrap made");
        assert_eq!(counted(&db, &t), LIMIT, "the count stays at the limit");
    }

    // Edge: the limit.

    #[test]
    fn a_reservation_near_the_limit_is_shrunk_to_it() {
        let (db, t) = tenant();
        create(&t, &server(&t), FIRST).expect("the key's row made");
        leave(&db, &t, 3);
        let one = server(&t);
        create(&t, &one, 1).expect("stored");
        assert_eq!(
            counted(&db, &t),
            LIMIT,
            "shrunk to the limit, never past it"
        );
    }

    #[test]
    fn a_shrunk_reservation_serves_its_wraps_and_then_refuses() {
        let (db, t) = tenant();
        create(&t, &server(&t), FIRST).expect("the key's row made");
        leave(&db, &t, 3);
        let one = server(&t);
        for n in 1..=3 {
            create(&t, &one, n).expect("within the limit");
        }
        assert_eq!(
            create(&t, &one, 4),
            Err(StoreError::LimitReached),
            "the limit"
        );
        assert_eq!(made(&one), 3, "three wraps made");
        assert_eq!(counted(&db, &t), LIMIT, "never past the limit");
    }

    #[test]
    fn two_servers_near_the_limit_make_only_the_wraps_left() {
        let (db, t) = tenant();
        create(&t, &server(&t), FIRST).expect("the key's row made");
        let left = 5;
        leave(&db, &t, left);
        let (one, two) = (server(&t), server(&t));
        let ((a, ra), (b, rb)) = std::thread::scope(|scope| {
            let first = scope.spawn(|| at_once(&t, &one, 0, 8, 4));
            let second = scope.spawn(|| at_once(&t, &two, 100, 8, 4));
            (
                first.join().expect("server one ends"),
                second.join().expect("server two ends"),
            )
        });
        assert_eq!(i64::from(a + b), left, "exactly the wraps left are stored");
        assert_eq!(ra + rb, 16 - 5, "the rest refused");
        assert_eq!(made(&one) + made(&two), left, "one wrap per stored write");
        assert_eq!(
            counted(&db, &t),
            LIMIT,
            "the count reaches the limit, never past it"
        );
    }

    #[test]
    fn one_wrap_left_is_counted_and_made() {
        let (db, t) = tenant();
        create(&t, &server(&t), FIRST).expect("the key's row made");
        leave(&db, &t, 1);
        let one = server(&t);
        create(&t, &one, 1).expect("the last wrap");
        assert_eq!(
            create(&t, &one, 2),
            Err(StoreError::LimitReached),
            "then refused"
        );
        assert_eq!(counted(&db, &t), LIMIT, "exactly the limit");
    }

    /// Two servers on one catalog log one warning between them: the
    /// reservation that crosses 2^31 is made under the tenant's lock, and
    /// the other server's next one reads the count past it.
    #[test]
    fn two_servers_crossing_half_the_limit_log_one_warning() {
        let (db, t) = tenant();
        create(&t, &server(&t), FIRST).expect("the key's row made");
        leave(&db, &t, LIMIT / 2 + 1);
        let (one, two) = (server(&t), server(&t));
        let (stored, log) = crate::store::tests::logged(|| {
            create(&t, &one, 1)?;
            create(&t, &two, 2)
        });
        stored.expect("both stored");
        assert_eq!(
            log.matches("a tenant key has made half the wraps it may make")
                .count(),
            1,
            "one line between the two servers: {log}"
        );
        assert!(
            log.contains(&format!("wraps={}", LIMIT / 2 - 1 + BLOCK)),
            "the count read back from the database: {log}"
        );
        assert_eq!(counted(&db, &t), LIMIT / 2 - 1 + 2 * BLOCK, "two blocks");
    }

    #[test]
    fn the_warning_counts_reserved_wraps() {
        let (db, t) = tenant();
        create(&t, &server(&t), FIRST).expect("the key's row made");
        leave(&db, &t, LIMIT / 2 + 1);
        let one = server(&t);
        create(&t, &one, 1).expect("stored");
        let counted = u64::try_from(counted(&db, &t)).expect("a count");
        assert_eq!(
            envelope::wrap_limit(counted),
            envelope::WrapLimit::Warn,
            "{counted} counted: the block reserved passes half the limit, one wrap of it made"
        );
    }
}
