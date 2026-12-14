// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A text search on a PostgreSQL catalog: the scan's snapshots, the last
//! step's check of each hit and the records it commits, on a real server.
//! The live tests need a PostgreSQL server.

#[cfg(feature = "backend-tests")]
mod on_a_server {
    use std::sync::Arc;

    use serde_json::{Value, json};
    use time::OffsetDateTime;
    use time::format_description::well_known::Rfc3339;
    use uuid::Uuid;

    use super::super::super::catalog::{Database, PgCatalog};
    use super::super::catalog_tests::on_a_server::database;
    use super::super::schema_tests::live::Db;
    use crate::backend::Catalog;
    use crate::backend::conformance::{START, TestClock, vcon};
    use crate::backend::local::LocalObjects;
    use crate::envelope::{self, Key};
    use crate::fs::OsFs;
    use crate::ids::{TenantId, VersionId};
    use crate::retention::Retention;
    use crate::search::{Query, Settings};
    use crate::store::{Caller, Created, Found, Stopped, Store};

    /// A tenant's Store on the test's database, its objects in a directory.
    struct Tenant {
        store: Store,
        clock: Arc<TestClock>,
        caller: Caller,
        catalog_key: Key,
        tenant: TenantId,
        database: Arc<Database>,
        _objects: tempfile::TempDir,
    }

    /// A new tenant on `database`.
    fn tenant_on(database: &Arc<Database>) -> Tenant {
        let tenant = TenantId::generate();
        let key = Key::generate().expect("a tenant key");
        let catalog_key = envelope::catalog_key(&key).expect("the catalog key");
        let catalog =
            PgCatalog::create(database.clone(), tenant, &catalog_key).expect("the catalog");
        let objects = tempfile::tempdir().expect("a directory");
        let clock = TestClock::at(START);
        let store = Store::open_on(
            tenant,
            key,
            Box::new(catalog),
            Arc::new(LocalObjects::new(objects.path().to_owned(), Arc::new(OsFs))),
            None,
            Arc::new(OsFs),
            clock.clone(),
            Some(crate::store::pending::Writers::None),
        )
        .expect("opens");
        Tenant {
            store,
            clock,
            caller: Caller {
                key: Key::generate().expect("a key").id(),
            },
            catalog_key,
            tenant,
            database: database.clone(),
            _objects: objects,
        }
    }

    /// The test's database, bound first so it is dropped last, and a
    /// tenant on it.
    fn tenant() -> (Db, Tenant) {
        let (db, database) = database();
        let t = tenant_on(&database);
        (db, t)
    }

    fn uuid(n: u32) -> String {
        format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
    }

    /// One minute, in the nanoseconds the catalog's clock is stepped by.
    const MINUTE_NANOS: i64 = 60_000_000_000;

    /// The database's clock now, to the second: a stored time is the
    /// database's, not this host's (main 6a1a085), so the window is built
    /// around it.
    fn base(t: &Tenant) -> OffsetDateTime {
        t.store
            .catalog_time()
            .expect("the database's clock")
            .replace_nanosecond(0)
            .expect("a whole second")
    }

    /// The window of [`search`]: the hour before and after `base`, as the
    /// request and the record write it.
    fn window(base: OffsetDateTime) -> (String, String) {
        let text = |at: OffsetDateTime| at.format(&Rfc3339).expect("RFC 3339");
        (
            text(base - time::Duration::hours(1)),
            text(base + time::Duration::hours(1)),
        )
    }

    /// Stores vCon `n` at `n` minutes past the database's clock, so newest
    /// first is the order of `n` down; ties are the list's own order,
    /// which differs by backend.
    fn stored(t: &Tenant, n: u32, subject: &str) -> VersionId {
        t.clock.set(START + time::Duration::minutes(i64::from(n)));
        t.store.step_clock(vec![i64::from(n) * MINUTE_NANOS]);
        let (found, body) = vcon(&uuid(n), subject);
        let Ok(Created::New(version)) = t.store.create(&t.caller, &found, &body) else {
            panic!("vCon {n} is new")
        };
        version
    }

    /// A search for `text` over the hour around `base`, with `extra`
    /// fields.
    fn search(t: &Tenant, base: OffsetDateTime, text: &str, extra: &Value) -> Found {
        let settings = Settings {
            enabled: true,
            ..Settings::DEFAULT
        };
        let (since, until) = window(base);
        let mut body = json!({
            "text": text,
            "since": since,
            "until": until,
        });
        if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            body.extend(extra.clone());
        }
        let query = Query::from_json(&body, &settings, base).expect("a query");
        t.store
            .search(&t.caller, &query, &settings)
            .expect("a search")
    }

    /// The tenant's records of `action`, read by a second catalog, as
    /// another server would.
    fn records(t: &Tenant, action: &str) -> Vec<Value> {
        let other = PgCatalog::open(t.database.clone(), t.tenant, &t.catalog_key)
            .expect("a second catalog");
        let mut out = Vec::new();
        other.export(0, &mut out).expect("exports");
        String::from_utf8(out)
            .expect("text")
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("a JSON line"))
            .filter(|r| r["action"] == action)
            .collect()
    }

    fn hit_uuids(found: &Found) -> Vec<String> {
        found.hits.iter().map(|h| h.uuid.to_string()).collect()
    }

    #[test]
    fn the_end_of_a_window_without_until_is_the_databases_clock() {
        // The route ends a window without `until` at Store::catalog_time:
        // on PostgreSQL the database's clock, which the stored times are
        // kept by, never this host's (the test's clock is at START, weeks
        // before the database's).
        let (_db, t) = tenant();
        let now = t.store.catalog_time().expect("the database's clock");
        let wall = OffsetDateTime::now_utc();
        assert!(
            (now - wall).abs() < time::Duration::hours(1),
            "the database's clock ({now}), not the host clock's START ({START})"
        );
        let stored_one = stored(&t, 0, "refund");
        let settings = Settings {
            enabled: true,
            ..Settings::DEFAULT
        };
        let (since, _) = window(base(&t));
        let query = Query::from_json(
            &json!({"text": "refund", "since": since}),
            &settings,
            t.store.catalog_time().expect("the database's clock"),
        )
        .expect("a query");
        let found = t
            .store
            .search(&t.caller, &query, &settings)
            .expect("a search");
        assert_eq!(
            found.hits.iter().map(|h| h.version).collect::<Vec<_>>(),
            vec![stored_one],
            "a vCon stored a moment ago is in the window"
        );
    }

    #[test]
    fn a_search_on_postgresql_answers_its_hits_and_records_each() {
        let (_db, t) = tenant();
        let base = base(&t);
        let one = stored(&t, 1, "refund asked");
        stored(&t, 2, "other");
        stored(&t, 3, "refund sent");
        let found = search(&t, base, "refund", &json!({}));
        assert_eq!(
            hit_uuids(&found),
            vec![uuid(3), uuid(1)],
            "the two hits, newest first"
        );
        assert_eq!(
            (found.scanned, found.stopped, found.next),
            (3, Stopped::End, None),
            "the window"
        );
        let hits = records(&t, "search_hit");
        assert_eq!(hits.len(), 2, "a record per hit: {hits:?}");
        assert!(
            hits.iter()
                .any(|r| r["target"] == uuid(1) && r["version"] == one.to_string()),
            "vCon 1's hit under its version: {hits:?}"
        );
        let searches = records(&t, "search");
        assert_eq!(searches.len(), 1, "one search record: {searches:?}");
        let (since, until) = window(base);
        assert_eq!(
            searches[0]["target"],
            format!("{since}/{until}"),
            "the window, not the text"
        );
    }

    #[test]
    fn following_next_on_postgresql_covers_the_window_exactly_once() {
        let (_db, t) = tenant();
        let base = base(&t);
        for n in 1..=5 {
            stored(&t, n, "refund");
        }
        let (mut seen, mut cursor) = (Vec::new(), None::<String>);
        for _ in 0..5 {
            let extra = match &cursor {
                Some(next) => json!({"hits": 2, "cursor": next}),
                None => json!({"hits": 2}),
            };
            let found = search(&t, base, "refund", &extra);
            seen.extend(hit_uuids(&found));
            cursor = found.next.map(|c| c.to_string());
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(
            seen,
            (1..=5).rev().map(uuid).collect::<Vec<_>>(),
            "each once, in order"
        );
    }

    #[test]
    fn a_deleted_vcon_on_postgresql_is_not_searched() {
        let (_db, t) = tenant();
        let base = base(&t);
        stored(&t, 1, "refund");
        stored(&t, 2, "refund");
        let gone = Uuid::parse_str(&uuid(2)).expect("a uuid");
        t.store
            .delete(&t.caller, gone, Retention::Years(7))
            .expect("deletes");
        let found = search(&t, base, "refund", &json!({}));
        assert_eq!(
            (hit_uuids(&found), found.scanned),
            (vec![uuid(1)], 1),
            "the live one only"
        );
    }

    #[test]
    fn a_search_on_postgresql_sees_only_its_own_tenant() {
        let (db, database) = database();
        let (a, b) = (tenant_on(&database), tenant_on(&database));
        let base = base(&a);
        stored(&a, 1, "refund");
        let found = search(&b, base, "refund", &json!({}));
        assert!(
            found.hits.is_empty() && found.scanned == 0,
            "b sees none of a's: {found:?}"
        );
        assert_eq!(
            hit_uuids(&search(&a, base, "refund", &json!({}))),
            vec![uuid(1)],
            "a sees its own"
        );
        drop((a, b));
        drop(db);
    }

    #[test]
    fn the_search_text_is_in_no_record_on_postgresql() {
        let (_db, t) = tenant();
        let base = base(&t);
        stored(&t, 1, "zebra-term");
        let found = search(&t, base, "zebra-term", &json!({}));
        assert_eq!(
            hit_uuids(&found),
            vec![uuid(1)],
            "the search ran and hit, so its records were written"
        );
        let other = PgCatalog::open(t.database.clone(), t.tenant, &t.catalog_key)
            .expect("a second catalog");
        let mut out = Vec::new();
        other.export(0, &mut out).expect("exports");
        let all = String::from_utf8(out).expect("text");
        assert!(!all.contains("zebra"), "the term is not recorded: {all}");
    }
}
