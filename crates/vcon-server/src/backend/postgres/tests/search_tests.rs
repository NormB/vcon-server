//! A text search on a PostgreSQL catalog: the scan's snapshots, the last
//! step's check of each hit and the records it commits, on a real server.
//! The live tests need a PostgreSQL server.

#[cfg(feature = "backend-tests")]
mod on_a_server {
    use std::sync::Arc;

    use serde_json::{Value, json};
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

    /// Stores vCon `n` at `n` minutes after START, so newest first is the
    /// order of `n` down; ties are the list's own order, which differs by
    /// backend.
    fn stored(t: &Tenant, n: u32, subject: &str) -> VersionId {
        t.clock.set(START + time::Duration::minutes(i64::from(n)));
        let (found, body) = vcon(&uuid(n), subject);
        let Ok(Created::New(version)) = t.store.create(&t.caller, &found, &body) else {
            panic!("vCon {n} is new")
        };
        version
    }

    /// A search for `text` over the hour around START, with `extra` fields.
    fn search(t: &Tenant, text: &str, extra: &Value) -> Found {
        let settings = Settings {
            enabled: true,
            ..Settings::DEFAULT
        };
        let mut body = json!({
            "text": text,
            "since": "2026-10-23T11:00:00Z",
            "until": "2026-10-23T13:00:00Z",
        });
        if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            body.extend(extra.clone());
        }
        let query = Query::from_json(&body, &settings, START).expect("a query");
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
    fn a_search_on_postgresql_answers_its_hits_and_records_each() {
        assert_eq!(
            START,
            time::macros::datetime!(2026-10-23 12:00 UTC),
            "the window holds START"
        );
        let (_db, t) = tenant();
        let one = stored(&t, 1, "refund asked");
        stored(&t, 2, "other");
        stored(&t, 3, "refund sent");
        let found = search(&t, "refund", &json!({}));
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
        assert_eq!(
            searches[0]["target"], "2026-10-23T11:00:00Z/2026-10-23T13:00:00Z",
            "the window, not the text"
        );
    }

    #[test]
    fn following_next_on_postgresql_covers_the_window_exactly_once() {
        let (_db, t) = tenant();
        for n in 1..=5 {
            stored(&t, n, "refund");
        }
        let (mut seen, mut cursor) = (Vec::new(), None::<String>);
        for _ in 0..5 {
            let extra = match &cursor {
                Some(next) => json!({"hits": 2, "cursor": next}),
                None => json!({"hits": 2}),
            };
            let found = search(&t, "refund", &extra);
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
        stored(&t, 1, "refund");
        stored(&t, 2, "refund");
        let gone = Uuid::parse_str(&uuid(2)).expect("a uuid");
        t.store
            .delete(&t.caller, gone, Retention::Years(7))
            .expect("deletes");
        let found = search(&t, "refund", &json!({}));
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
        stored(&a, 1, "refund");
        let found = search(&b, "refund", &json!({}));
        assert!(
            found.hits.is_empty() && found.scanned == 0,
            "b sees none of a's: {found:?}"
        );
        assert_eq!(
            hit_uuids(&search(&a, "refund", &json!({}))),
            vec![uuid(1)],
            "a sees its own"
        );
        drop((a, b));
        drop(db);
    }

    #[test]
    fn the_search_text_is_in_no_record_on_postgresql() {
        let (_db, t) = tenant();
        stored(&t, 1, "zebra-term");
        search(&t, "zebra-term", &json!({}));
        let other = PgCatalog::open(t.database.clone(), t.tenant, &t.catalog_key)
            .expect("a second catalog");
        let mut out = Vec::new();
        other.export(0, &mut out).expect("exports");
        let all = String::from_utf8(out).expect("text");
        assert!(!all.contains("zebra"), "the term is not recorded: {all}");
    }
}
