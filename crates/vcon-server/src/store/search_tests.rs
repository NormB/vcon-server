// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `Store::search`: the window, the bounds, the records, and that a hit
//! is answered only as the uuid's current version, once recorded.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use serde_json::{Value, json};
use time::OffsetDateTime;
use time::macros::datetime;
use uuid::Uuid;
use vcon::read::{Inspection, Limits, inspect};

use super::search::{Found, Hit, Stopped, frame_most, hit_most, hits_within};
use super::tests::{Fixture, fixture};
use crate::fs::Fs;
use crate::ids::VersionId;
use crate::retention::Retention;
use crate::search::{Counts, Query, Settings};
use crate::store::{Created, ListQuery, StoreError};

const T0: OffsetDateTime = datetime!(2026-10-23 12:00 UTC);

fn uuid(n: u32) -> String {
    format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
}

/// vCon `n` with this subject and dialog text.
fn vcon(n: u32, subject: &str, said: &str) -> (Inspection, Vec<u8>) {
    let body = serde_json::to_vec(&json!({
        "vcon": "0.4.0",
        "uuid": uuid(n),
        "created_at": "2026-10-23T12:00:00Z",
        "subject": subject,
        "parties": [{"name": "Agent Example"}],
        "dialog": [{"type": "text", "start": "2026-10-23T12:00:00Z", "parties": [0],
                    "mediatype": "text/plain", "encoding": "none", "body": said}],
    }))
    .expect("JSON");
    let found = inspect(&body, None, &Limits::new(1 << 20), &BTreeSet::new()).expect("a vCon");
    (found, body)
}

/// Stores vCon `n` at minute `minute` after T0.
fn store(f: &Fixture, n: u32, minute: i64, subject: &str, said: &str) -> VersionId {
    f.clock.set(T0 + time::Duration::minutes(minute));
    let (found, body) = vcon(n, subject, said);
    match f.store.create(&f.caller, &found, &body) {
        Ok(Created::New(version)) => version,
        other => panic!("vCon {n}: {other:?}"),
    }
}

fn settings() -> Settings {
    Settings {
        enabled: true,
        ..Settings::DEFAULT
    }
}

/// A query for `text` over the day from T0, with `extra` fields.
fn query(text: &str, extra: &Value) -> Query {
    let mut body =
        json!({"text": text, "since": "2026-10-23T12:00:00Z", "until": "2026-10-24T12:00:00Z"});
    if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        body.extend(extra.clone());
    }
    Query::from_json(&body, &settings(), T0).expect("a query")
}

fn search(f: &Fixture, q: &Query, s: &Settings) -> Found {
    f.clock.set(T0 + time::Duration::hours(2));
    f.store.search(&f.caller, q, s).expect("a search")
}

fn records(f: &Fixture, action: &str) -> Vec<Value> {
    f.store
        .records()
        .into_iter()
        .filter(|r| r["action"] == action)
        .collect()
}

fn hit_uuids(found: &Found) -> Vec<String> {
    found.hits.iter().map(|h| h.uuid.to_string()).collect()
}

// Success.

#[test]
fn the_matching_vcons_are_hits_newest_first_with_their_parts_and_versions() {
    let f = fixture();
    let one = store(&f, 1, 1, "refund asked", "hello");
    store(&f, 2, 2, "other", "nothing");
    let three = store(&f, 3, 3, "other", "the refund was sent");
    let found = search(&f, &query("refund", &json!({})), &settings());
    assert_eq!(hit_uuids(&found), vec![uuid(3), uuid(1)], "newest first");
    assert_eq!(found.hits[0].version, three, "vCon 3's version");
    assert_eq!(found.hits[1].version, one, "vCon 1's version");
    assert_eq!(
        found.hits[0].counts,
        Counts {
            dialog: 1,
            ..Counts::default()
        },
        "3: dialog"
    );
    assert_eq!(
        found.hits[1].counts,
        Counts {
            subject: 1,
            ..Counts::default()
        },
        "1: subject"
    );
    assert_eq!(
        (found.scanned, found.stopped, found.next),
        (3, Stopped::End, None),
        "the whole window"
    );
}

#[test]
fn each_hit_and_the_search_are_recorded_with_the_window() {
    let f = fixture();
    let version = store(&f, 1, 1, "refund", "x");
    store(&f, 2, 2, "other", "y");
    search(&f, &query("refund", &json!({})), &settings());
    let hits = records(&f, "search_hit");
    assert_eq!(hits.len(), 1, "one hit record: {hits:?}");
    assert_eq!(hits[0]["target"], uuid(1), "the hit's uuid");
    assert_eq!(hits[0]["version"], version.to_string(), "the hit's version");
    assert_eq!(hits[0]["status"], 200, "answered");
    let searches = records(&f, "search");
    assert_eq!(searches.len(), 1, "one search record: {searches:?}");
    assert_eq!(
        searches[0]["target"], "2026-10-23T12:00:00Z/2026-10-24T12:00:00Z",
        "the window"
    );
    assert_eq!(searches[0]["status"], 200, "answered");
}

#[test]
fn following_next_covers_the_window_exactly_once() {
    let f = fixture();
    for n in 1..=7 {
        store(&f, n, i64::from(n), "refund", "x");
    }
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    for call in 0..10 {
        let q = query("refund", &json!({"scan": 3, "cursor": cursor}));
        let found = search(&f, &q, &settings());
        seen.extend(hit_uuids(&found));
        match found.next {
            Some(next) => cursor = Some(next.to_string()),
            None => {
                assert_eq!(found.stopped, Stopped::End, "the last call ends the window");
                break;
            }
        }
        assert!(call < 9, "the cursors end");
    }
    let wanted: Vec<String> = (1..=7).rev().map(uuid).collect();
    assert_eq!(seen, wanted, "every vCon once, newest first");
}

#[test]
fn a_search_with_no_hit_is_recorded_too() {
    let f = fixture();
    store(&f, 1, 1, "other", "x");
    let found = search(&f, &query("refund", &json!({})), &settings());
    assert!(found.hits.is_empty(), "no hit");
    assert_eq!(found.scanned, 1, "one scanned");
    assert_eq!(records(&f, "search").len(), 1, "recorded");
    assert!(records(&f, "search_hit").is_empty(), "no hit record");
}

// Failure.

#[test]
fn a_search_whose_record_cannot_be_kept_answers_no_hit() {
    let f = fixture();
    store(&f, 1, 1, "refund", "x");
    f.store.break_audit();
    let got = f
        .store
        .search(&f.caller, &query("refund", &json!({})), &settings());
    assert_eq!(
        got.map(|found| found.hits.len()),
        Err(StoreError::AuditFailed),
        "no answer"
    );
}

#[test]
fn a_vcon_whose_object_does_not_open_is_named_unreadable() {
    let f = fixture();
    for (n, minute) in [(1, 1), (2, 2)] {
        let version = store(&f, n, minute, "refund", "x");
        let file = f.store.object_file(version);
        let mut blob = f.fs.read(&file).expect("the object");
        let last = blob.len() - 1;
        blob[last] ^= 1;
        f.fs.remove(&file).expect("removes");
        f.fs.write_new(&file, &blob).expect("writes it damaged");
    }
    let found = search(&f, &query("refund", &json!({})), &settings());
    let mut unreadable: Vec<String> = found.unreadable.iter().map(Uuid::to_string).collect();
    unreadable.sort();
    assert_eq!(
        unreadable,
        vec![uuid(1), uuid(2)],
        "both named, never left out"
    );
    assert!(found.hits.is_empty(), "no hit from damage");
}

/// Makes every audit insert of `action` fail, and only those.
fn break_records_of(f: &Fixture, action: &str) {
    f.store
        .conn_for_test()
        .execute_batch(&format!(
            "CREATE TEMP TRIGGER no_{action} BEFORE INSERT ON audit WHEN NEW.action = '{action}'
             BEGIN SELECT RAISE(ABORT, 'no record'); END;"
        ))
        .expect("trigger");
}

#[test]
fn a_hit_whose_record_cannot_be_kept_is_not_answered() {
    let f = fixture();
    store(&f, 1, 1, "refund", "x");
    break_records_of(&f, "search_hit");
    let got = f
        .store
        .search(&f.caller, &query("refund", &json!({})), &settings());
    assert_eq!(
        got.map(|found| found.hits.len()),
        Err(StoreError::AuditFailed),
        "no answer"
    );
    assert!(records(&f, "search").is_empty(), "nothing committed");
}

#[test]
fn a_search_whose_own_record_cannot_be_kept_is_not_answered() {
    let f = fixture();
    store(&f, 1, 1, "refund", "x");
    break_records_of(&f, "search");
    let got = f
        .store
        .search(&f.caller, &query("refund", &json!({})), &settings());
    assert_eq!(
        got.map(|found| found.hits.len()),
        Err(StoreError::AuditFailed),
        "no answer"
    );
    assert!(
        records(&f, "search_hit").is_empty(),
        "the hit records are rolled back"
    );
}

// Edge.

#[test]
fn a_deleted_vcon_is_not_searched() {
    let f = fixture();
    store(&f, 1, 1, "refund", "x");
    store(&f, 2, 2, "refund", "x");
    let gone = Uuid::parse_str(&uuid(1)).expect("uuid");
    f.store
        .delete(&f.caller, gone, Retention::Years(7))
        .expect("deletes");
    let found = search(&f, &query("refund", &json!({})), &settings());
    assert_eq!(hit_uuids(&found), vec![uuid(2)], "the live one only");
    assert_eq!(found.scanned, 1, "the deleted one is not scanned");
}

#[test]
fn a_purged_vcon_is_not_searched() {
    let f = fixture();
    store(&f, 1, 1, "refund", "x");
    let gone = Uuid::parse_str(&uuid(1)).expect("uuid");
    f.store
        .delete(&f.caller, gone, Retention::Years(7))
        .expect("deletes");
    f.clock.set(T0 + time::Duration::days(3));
    f.store.purge_due(Retention::Days(1)).expect("purges");
    let mut body = json!({"text": "refund", "since": "2026-10-23T12:00:00Z"});
    body["until"] = json!("2026-10-27T12:00:00Z");
    let q = Query::from_json(&body, &settings(), T0).expect("a query");
    let found = f
        .store
        .search(&f.caller, &q, &settings())
        .expect("a search");
    assert_eq!(
        (found.scanned, found.hits.len()),
        (0, 0),
        "nothing left to scan"
    );
}

#[test]
fn only_the_current_version_of_a_replaced_vcon_is_searched() {
    let f = fixture();
    let first = store(&f, 1, 1, "old refund", "x");
    let (found, body) = vcon(1, "new subject", "x");
    let second = f
        .store
        .replace(&f.caller, first, &found, &body)
        .expect("replaces");
    let old = search(&f, &query("refund", &json!({})), &settings());
    assert!(
        old.hits.is_empty(),
        "the old version is not searched: {old:?}"
    );
    let new = search(&f, &query("new subject", &json!({})), &settings());
    assert_eq!(new.hits.len(), 1, "the current one is");
    assert_eq!(new.hits[0].version, second, "under its version");
}

#[test]
fn the_window_holds_its_start_and_not_its_end() {
    let f = fixture();
    store(&f, 1, 0, "refund", "x");
    store(&f, 2, 30, "refund", "x");
    store(&f, 3, 60, "refund", "x");
    let q = query(
        "refund",
        &json!({"since": "2026-10-23T12:00:00Z", "until": "2026-10-23T13:00:00Z"}),
    );
    let found = search(&f, &q, &settings());
    assert_eq!(
        hit_uuids(&found),
        vec![uuid(2), uuid(1)],
        "12:00 in, 13:00 out"
    );
}

#[test]
fn the_scan_bound_stops_with_a_cursor() {
    let f = fixture();
    for n in 1..=5 {
        store(&f, n, i64::from(n), "other", "x");
    }
    let found = search(&f, &query("refund", &json!({"scan": 2})), &settings());
    assert_eq!(
        (found.scanned, found.stopped),
        (2, Stopped::Scan),
        "two scanned"
    );
    assert!(found.next.is_some(), "a cursor to go on");
}

#[test]
fn a_bound_reached_on_the_windows_last_vcon_ends_the_window() {
    let f = fixture();
    for n in 1..=3 {
        store(&f, n, i64::from(n), "other", "x");
    }
    let found = search(&f, &query("refund", &json!({"scan": 3})), &settings());
    assert_eq!(
        (found.scanned, found.stopped, found.next),
        (3, Stopped::End, None),
        "nothing after"
    );
}

#[test]
fn the_hits_bound_stops_with_a_cursor() {
    let f = fixture();
    for n in 1..=5 {
        store(&f, n, i64::from(n), "refund", "x");
    }
    let found = search(&f, &query("refund", &json!({"hits": 2})), &settings());
    assert_eq!(
        (found.hits.len(), found.scanned, found.stopped),
        (2, 2, Stopped::Hits),
        "two hits"
    );
    assert!(found.next.is_some(), "a cursor to go on");
}

#[test]
fn the_byte_bound_stops_with_a_cursor() {
    let f = fixture();
    for n in 1..=4 {
        store(&f, n, i64::from(n), "refund", "x");
    }
    let s = Settings {
        max_bytes: 1,
        ..settings()
    };
    let found = search(&f, &query("refund", &json!({})), &s);
    assert_eq!(
        (found.scanned, found.stopped),
        (1, Stopped::Bytes),
        "one vCon, then the bound"
    );
    assert!(found.next.is_some(), "a cursor to go on");
}

#[test]
fn the_time_bound_stops_with_a_cursor() {
    let f = fixture();
    for n in 1..=4 {
        store(&f, n, i64::from(n), "refund", "x");
    }
    let clock = f.clock.clone();
    *f.store.hooks.scanned.lock().expect("hook") = Some(Arc::new(move || {
        clock.set(T0 + time::Duration::hours(3));
    }));
    let found = search(&f, &query("refund", &json!({})), &settings());
    assert_eq!(
        (found.scanned, found.stopped),
        (1, Stopped::Time),
        "five seconds passed after one"
    );
    assert!(found.next.is_some(), "a cursor to go on");
}

#[test]
fn a_vcon_larger_than_a_search_reads_is_skipped_and_counted() {
    let f = fixture();
    store(&f, 1, 1, "refund", "x");
    let s = Settings {
        max_vcon_bytes: 10,
        ..settings()
    };
    let found = search(&f, &query("refund", &json!({})), &s);
    assert_eq!(
        (found.too_large, found.hits.len()),
        (1, 0),
        "counted, not matched"
    );
}

#[test]
fn a_hit_replaced_before_the_last_step_is_dropped_and_not_recorded() {
    let f = fixture();
    let first = store(&f, 1, 1, "refund", "x");
    let beside = Arc::new(f.open_beside_store());
    let (caller, done) = (
        f.caller,
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    *f.store.hooks.scanned.lock().expect("hook") = Some(Arc::new(move || {
        if !done.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let (found, body) = vcon(1, "changed", "x");
            beside
                .replace(&caller, first, &found, &body)
                .expect("replaces");
        }
    }));
    let found = search(&f, &query("refund", &json!({})), &settings());
    assert_eq!(
        (found.hits.len(), found.changed),
        (0, 1),
        "dropped, counted"
    );
    assert!(records(&f, "search_hit").is_empty(), "never recorded");
}

#[test]
fn each_snapshot_reads_at_most_a_chunk_of_rows_and_the_scan_goes_on_past_it() {
    let f = fixture();
    let chunk = usize::try_from(super::search::CHUNK).expect("fits");
    for n in 1..=u32::try_from(chunk + 1).expect("fits") {
        store(&f, n, i64::from(n), "other", "x");
    }
    let sizes = Arc::new(Mutex::new(Vec::new()));
    let seen = sizes.clone();
    *f.store.hooks.chunk.lock().expect("hook") = Some(Arc::new(move |rows| {
        seen.lock().expect("sizes").push(rows);
    }));
    let found = search(&f, &query("refund", &json!({})), &settings());
    assert_eq!(
        (found.scanned, found.stopped),
        (65, Stopped::End),
        "the whole window"
    );
    assert_eq!(
        *sizes.lock().expect("sizes"),
        vec![chunk, 1],
        "one chunk, then the rest"
    );
}

#[test]
fn the_catalog_is_free_while_a_body_is_opened_and_matched() {
    let f = fixture();
    store(&f, 1, 1, "refund", "x");
    store(&f, 2, 2, "refund", "x");
    let (ask, asked) = mpsc::channel::<()>();
    let (answer, answered) = mpsc::channel::<()>();
    let answered = Mutex::new(answered);
    let free = Arc::new(Mutex::new(Vec::new()));
    let (store_ref, caller) = (&f.store, f.caller);
    std::thread::scope(|s| {
        let reader = s.spawn(move || {
            for () in asked {
                let all = ListQuery {
                    limit: 1,
                    cursor: None,
                    since: None,
                    until: None,
                };
                store_ref.list(&caller, &all).expect("lists");
                if answer.send(()).is_err() {
                    break;
                }
            }
        });
        let seen = free.clone();
        *f.store.hooks.scanned.lock().expect("hook") = Some(Arc::new(move || {
            ask.send(()).expect("asks the reader");
            // Ten seconds is the most a free catalog is allowed to take;
            // a held one never answers before the snapshot ends.
            let got = answered
                .lock()
                .expect("answers")
                .recv_timeout(Duration::from_secs(10));
            seen.lock().expect("seen").push(got.is_ok());
        }));
        let found = search(&f, &query("refund", &json!({})), &settings());
        *f.store.hooks.scanned.lock().expect("hook") = None;
        reader.join().expect("the reader ends");
        assert_eq!(found.hits.len(), 2, "the search ran");
    });
    assert_eq!(
        *free.lock().expect("seen"),
        vec![true, true],
        "another caller read the catalog during each body"
    );
}

#[test]
fn the_byte_bound_holds_at_exactly_the_bound() {
    let f = fixture();
    for n in 1..=3 {
        store(&f, n, i64::from(n), "refund", "x");
    }
    let one = u64::try_from(vcon(1, "refund", "x").1.len()).expect("fits");
    let s = Settings {
        max_bytes: one,
        ..settings()
    };
    let found = search(&f, &query("refund", &json!({})), &s);
    assert_eq!(
        (found.scanned, found.stopped),
        (1, Stopped::Bytes),
        "one vCon reaches the bound"
    );
}

#[test]
fn the_time_bound_holds_at_exactly_the_deadline() {
    let f = fixture();
    for n in 1..=3 {
        store(&f, n, i64::from(n), "refund", "x");
    }
    let clock = f.clock.clone();
    *f.store.hooks.scanned.lock().expect("hook") = Some(Arc::new(move || {
        clock.set(T0 + time::Duration::hours(2) + time::Duration::seconds(5));
    }));
    let found = search(&f, &query("refund", &json!({})), &settings());
    assert_eq!(
        (found.scanned, found.stopped),
        (1, Stopped::Time),
        "the deadline itself ends the scan"
    );
}

/// A list under consent ends its page after a number of vCons it leaves
/// out; the search goes on from there until its window or its time ends.
#[test]
fn a_search_under_consent_passes_many_vcons_and_keeps_to_its_time() {
    let f = fixture();
    let record = |purpose: &str| crate::consent::Consent {
        purposes: vec![purpose.to_owned()],
        scope: crate::consent::Scope::Full,
        expires_at: None,
        granted_by: None,
        revoked_at: None,
    };
    for n in 1..=250 {
        store(&f, n, i64::from(n), "refund", "x");
        let purpose = if n == 1 { "support" } else { "billing" };
        let id = uuid(n).parse().expect("a uuid");
        f.store
            .set_consent(&f.caller, id, &record(purpose))
            .expect("a record");
    }
    let mut q = query("refund", &json!({}));
    q.asked = crate::consent::Asked {
        purpose: Some("support".to_owned()),
        required: true,
    };
    let found = search(&f, &q, &settings());
    assert_eq!(
        hit_uuids(&found),
        [uuid(1)],
        "the oldest, behind 249 others"
    );
    assert_eq!(
        (found.scanned, found.stopped, found.next),
        (1, Stopped::End, None),
        "the window ended"
    );
    let clock = f.clock.clone();
    *f.store.hooks.chunk.lock().expect("hook") = Some(Arc::new(move |_| {
        clock.set(T0 + time::Duration::hours(2) + time::Duration::seconds(5));
    }));
    let found = search(&f, &q, &settings());
    assert_eq!(
        (found.scanned, found.stopped, found.next.is_some()),
        (0, Stopped::Time, true),
        "a page of nothing does not pass the deadline"
    );
}

#[test]
fn a_catalog_that_fails_during_a_search_is_recorded_as_a_failed_search() {
    let f = fixture();
    store(&f, 1, 1, "refund", "x");
    f.store
        .conn_for_test()
        .execute_batch("CREATE TEMP TABLE vcon (unrelated INTEGER)")
        .expect("shadows the catalog's table");
    let got = f
        .store
        .search(&f.caller, &query("refund", &json!({})), &settings());
    assert!(
        matches!(got, Err(ref e) if *e != StoreError::AuditFailed),
        "a catalog error: {got:?}"
    );
    let searches = records(&f, "search");
    assert_eq!(searches.len(), 1, "recorded: {searches:?}");
    assert_eq!(searches[0]["status"], 500, "as failed");
    assert!(records(&f, "search_hit").is_empty(), "no hit record");
}

#[test]
fn a_hit_deleted_before_the_last_step_is_dropped_and_not_recorded() {
    let f = fixture();
    store(&f, 1, 1, "refund", "x");
    let beside = Arc::new(f.open_beside_store());
    let caller = f.caller;
    *f.store.hooks.scanned.lock().expect("hook") = Some(Arc::new(move || {
        let gone = Uuid::parse_str(&uuid(1)).expect("uuid");
        beside
            .delete(&caller, gone, Retention::Years(7))
            .expect("deletes");
    }));
    let found = search(&f, &query("refund", &json!({})), &settings());
    assert_eq!(
        (found.hits.len(), found.changed),
        (0, 1),
        "dropped, counted"
    );
    assert!(records(&f, "search_hit").is_empty(), "never recorded");
}

#[test]
fn an_unreadable_vcon_deleted_before_the_last_step_is_not_named() {
    let f = fixture();
    let version = store(&f, 1, 1, "refund", "x");
    let file = f.store.object_file(version);
    let mut blob = f.fs.read(&file).expect("the object");
    let last = blob.len() - 1;
    blob[last] ^= 1;
    f.fs.remove(&file).expect("removes");
    f.fs.write_new(&file, &blob).expect("writes it damaged");
    let beside = Arc::new(f.open_beside_store());
    let caller = f.caller;
    *f.store.hooks.scanned.lock().expect("hook") = Some(Arc::new(move || {
        let gone = Uuid::parse_str(&uuid(1)).expect("uuid");
        beside
            .delete(&caller, gone, Retention::Years(7))
            .expect("deletes");
    }));
    let found = search(&f, &query("refund", &json!({})), &settings());
    assert_eq!(found.scanned, 1, "it was scanned");
    assert!(
        found.unreadable.is_empty(),
        "a deleted vCon is not damage: {found:?}"
    );
}

#[test]
fn the_search_text_is_in_no_record() {
    let f = fixture();
    store(&f, 1, 1, "zebra-term", "x");
    search(&f, &query("zebra-term", &json!({})), &settings());
    let all = serde_json::to_string(&f.store.records()).expect("JSON");
    assert!(!all.contains("zebra"), "the term is not recorded: {all}");
}

#[test]
fn a_search_writes_no_file() {
    let f = fixture();
    store(&f, 1, 1, "refund", "x");
    let before = f.fs.log().len();
    let found = search(&f, &query("refund", &json!({})), &settings());
    assert_eq!(found.hits.len(), 1, "the search ran");
    // The one entry is the sync of the commit that holds the search's audit
    // records, made before the answer is returned (the catalog's commits
    // sync the WAL through the filesystem since main 8977bce).
    assert_eq!(
        f.fs.log()[before..],
        [crate::fs::Op::SyncData(super::tests::wal(&f))],
        "no write, rename or removal; only the records' commit synced"
    );
}

// Edge: the answer's byte bound, by which MCP holds an answer to
// mcp.response_bytes.

/// The latest time RFC 3339 writes, with every fraction digit.
const LATEST: OffsetDateTime = datetime!(9999-12-31 23:59:59.999_999_999 UTC);

/// A hit at its longest: every part matched, each count at its largest.
fn longest_hit() -> Hit {
    Hit {
        uuid: Uuid::max(),
        version: VersionId([0xff; 16]),
        stored_at: LATEST,
        updated_at: LATEST,
        counts: Counts {
            parties: u32::MAX,
            subject: u32::MAX,
            dialog: u32::MAX,
            analysis: u32::MAX,
        },
    }
}

/// An answer at its longest but for its hits and unreadable vCons, with a
/// real cursor (every cursor is 32 characters).
fn longest_frame(f: &Fixture) -> Found {
    store(f, 1, 1, "refund", "x");
    store(f, 2, 2, "refund", "x");
    let next = search(f, &query("refund", &json!({"hits": 1})), &settings()).next;
    assert!(next.is_some(), "a cursor for the frame");
    Found {
        hits: Vec::new(),
        scanned: u32::MAX,
        encrypted: u32::MAX,
        too_large: u32::MAX,
        not_json: u32::MAX,
        unreadable: Vec::new(),
        changed: u32::MAX,
        stopped: Stopped::Bytes,
        next,
        since: LATEST,
        until: LATEST,
    }
}

fn text_size(found: &Found) -> usize {
    serde_json::to_string(&found.to_json()).expect("JSON").len()
}

/// vCons 1..=n, each a hit for "refund".
fn refunds(f: &Fixture, n: u32) {
    for k in 1..=n {
        store(f, k, i64::from(k), "refund", "x");
    }
}

/// A query for "refund" whose answer is held to `bytes`.
fn held_to(bytes: usize) -> Query {
    let mut q = query("refund", &json!({}));
    q.answer_bytes = Some(bytes);
    q
}

#[test]
fn a_hit_at_its_longest_adds_exactly_hit_most_bytes_with_its_comma() {
    let f = fixture();
    let mut frame = longest_frame(&f);
    frame.hits.push(longest_hit());
    let one = text_size(&frame);
    frame.hits.push(longest_hit());
    let two = text_size(&frame);
    assert_eq!(two - one, hit_most(), "a second longest hit adds hit_most");
    let first = one - text_size(&longest_frame(&fixture()));
    assert!(
        first < hit_most(),
        "the first hit has no comma: {first} < {}",
        hit_most()
    );
}

#[test]
fn a_frame_at_its_longest_is_exactly_frame_most_bytes() {
    let f = fixture();
    assert_eq!(
        text_size(&longest_frame(&f)),
        frame_most(),
        "the longest frame"
    );
}

#[test]
fn an_unreadable_uuid_adds_no_more_than_a_hit() {
    let f = fixture();
    let mut frame = longest_frame(&f);
    frame.unreadable.push(Uuid::max());
    let one = text_size(&frame);
    frame.unreadable.push(Uuid::max());
    let added = text_size(&frame) - one;
    assert!(
        added <= hit_most(),
        "an unreadable uuid adds {added}, at most {}",
        hit_most()
    );
}

#[test]
fn hits_within_counts_whole_hits_at_the_exact_budget() {
    let (frame, hit) = (frame_most(), hit_most());
    assert_eq!(hits_within(frame + 3 * hit), Some(3), "exactly three hits");
    assert_eq!(hits_within(frame + hit), Some(1), "exactly one hit");
}

#[test]
fn hits_within_drops_a_hit_one_byte_under_the_budget() {
    let (frame, hit) = (frame_most(), hit_most());
    assert_eq!(
        hits_within(frame + 3 * hit - 1),
        Some(2),
        "one byte short of three"
    );
    assert_eq!(
        hits_within(frame + hit - 1),
        None,
        "one byte short of one: none fits"
    );
}

#[test]
fn hits_within_is_none_for_a_budget_under_the_frame() {
    assert_eq!(hits_within(0), None, "no budget");
    assert_eq!(hits_within(frame_most()), None, "the frame alone");
}

#[test]
fn hits_within_saturates_at_the_largest_count() {
    assert_eq!(hits_within(usize::MAX), Some(u32::MAX), "a huge budget");
}

#[test]
fn an_answer_held_to_its_exact_budget_stops_at_bytes_with_a_cursor() {
    let f = fixture();
    refunds(&f, 5);
    let budget = frame_most() + 2 * hit_most();
    let found = search(&f, &held_to(budget), &settings());
    assert_eq!(
        (found.hits.len(), found.stopped),
        (2, Stopped::Bytes),
        "two hits fit: {found:?}"
    );
    assert_eq!(found.scanned, 2, "the third vCon is not scanned");
    assert!(found.next.is_some(), "a cursor to go on");
    assert!(
        text_size(&found) <= budget,
        "{} <= {budget}",
        text_size(&found)
    );
}

#[test]
fn an_answer_one_byte_short_of_two_hits_holds_one() {
    let f = fixture();
    refunds(&f, 5);
    let budget = frame_most() + 2 * hit_most() - 1;
    let found = search(&f, &held_to(budget), &settings());
    assert_eq!(
        (found.hits.len(), found.stopped),
        (1, Stopped::Bytes),
        "one hit fits: {found:?}"
    );
    assert!(found.next.is_some(), "a cursor to go on");
    assert!(
        text_size(&found) <= budget,
        "{} <= {budget}",
        text_size(&found)
    );
}

#[test]
fn unreadable_vcons_count_toward_the_answers_budget() {
    let f = fixture();
    for (n, minute) in [(1, 1), (2, 2), (3, 3)] {
        let version = store(&f, n, minute, "refund", "x");
        let file = f.store.object_file(version);
        let mut blob = f.fs.read(&file).expect("the object");
        let last = blob.len() - 1;
        blob[last] ^= 1;
        f.fs.remove(&file).expect("removes");
        f.fs.write_new(&file, &blob).expect("writes it damaged");
    }
    let found = search(&f, &held_to(frame_most() + 2 * hit_most()), &settings());
    assert_eq!(
        (found.unreadable.len(), found.stopped),
        (2, Stopped::Bytes),
        "two named: {found:?}"
    );
    assert!(found.next.is_some(), "a cursor to go on");
}

#[test]
fn a_held_answer_that_fits_the_whole_window_ends_it() {
    let f = fixture();
    refunds(&f, 2);
    let found = search(&f, &held_to(frame_most() + 2 * hit_most()), &settings());
    assert_eq!(
        (found.hits.len(), found.stopped, found.next),
        (2, Stopped::End, None),
        "all of it"
    );
}

#[test]
fn following_next_of_held_answers_covers_the_window_exactly_once() {
    let f = fixture();
    refunds(&f, 5);
    let mut seen = Vec::new();
    let mut q = held_to(frame_most() + 2 * hit_most());
    for _ in 0..5 {
        let found = search(&f, &q, &settings());
        seen.extend(hit_uuids(&found));
        match found.next {
            Some(next) => q.cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(
        seen,
        (1..=5).rev().map(uuid).collect::<Vec<_>>(),
        "each once, newest first"
    );
}

#[test]
fn the_pages_state_the_answer_sizes_the_code_computes() {
    let (hit, frame) = (hit_most(), frame_most());
    let docs = concat!(env!("CARGO_MANIFEST_DIR"), "/../../website/content/docs/");
    for (page, wanted) in [
        (
            "mcp.md",
            vec![
                format!("{hit} bytes each, after {frame} bytes"),
                format!("under {} bytes", frame + hit),
            ],
        ),
        (
            "search-text.md",
            vec![
                format!("{hit} bytes each after\n{frame} bytes"),
                format!("under {} bytes", frame + hit),
            ],
        ),
        (
            "configuration.md",
            vec![format!("at least `{}`", frame + hit)],
        ),
    ] {
        let text = std::fs::read_to_string(format!("{docs}{page}")).expect("the page");
        for line in wanted {
            assert!(text.contains(&line), "{page} states {line:?}");
        }
    }
}

#[test]
fn a_budget_under_one_entry_still_scans_one_vcon_so_the_cursor_moves() {
    let f = fixture();
    refunds(&f, 3);
    let found = search(&f, &held_to(0), &settings());
    assert_eq!(
        (found.scanned, found.stopped),
        (1, Stopped::Bytes),
        "one vCon: {found:?}"
    );
    assert!(found.next.is_some(), "a cursor past it");
}

#[test]
fn an_answer_with_no_budget_is_held_by_the_other_bounds_only() {
    let f = fixture();
    refunds(&f, 5);
    let q = query("refund", &json!({}));
    assert_eq!(
        q.answer_bytes, None,
        "the request rule sets no answer budget"
    );
    let found = search(&f, &q, &settings());
    assert_eq!(
        (found.hits.len(), found.stopped),
        (5, Stopped::End),
        "all five"
    );
}
