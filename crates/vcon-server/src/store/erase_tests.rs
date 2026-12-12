//! The erasure of one party's data from a live vCon (store/erase.rs).

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Value, json};
use time::Duration;
use uuid::Uuid;
use vcon::read::{Inspection, Limits, inspect};

use super::erase::{EraseError, Shared};
use super::tests::{Fixture, fixture};
use super::{Created, StoreError, VersionId};
use crate::clock::{Clock, nanos};
use crate::fs::Fs;
use crate::limits::Quota;
use crate::retention::Retention;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const LIMIT: u64 = 1 << 20;

/// A vCon of two parties: Alice (0) and Bob (1), a text of each, and a
/// recording of both when `with_call`.
fn vcon_of(subject: &str, with_call: bool) -> (Inspection, Vec<u8>) {
    let mut dialog = vec![
        json!({"type": "text", "start": "2026-10-23T12:00:01Z", "parties": 0,
               "mediatype": "text/plain", "body": "hello from alice", "encoding": "none"}),
        json!({"type": "text", "start": "2026-10-23T12:00:02Z", "parties": 1,
               "mediatype": "text/plain", "body": "hello from bob", "encoding": "none"}),
    ];
    if with_call {
        dialog.push(json!({"type": "recording", "start": "2026-10-23T12:00:03Z",
                           "duration": 3.5, "parties": [0, 1], "mediatype": "audio/x-mp3",
                           "url": "https://media.example.com/call.mp3",
                           "content_hash": "sha512-abc"}));
    }
    let body = serde_json::to_vec(&json!({
        "uuid": UUID,
        "created_at": "2026-10-23T12:00:00Z",
        "subject": subject,
        "parties": [
            {"tel": "+15555550100", "name": "Alice"},
            {"tel": "+15555550101", "name": "Bob"}
        ],
        "dialog": dialog,
        "analysis": [],
        "attachments": []
    }))
    .expect("json");
    let found = inspect(&body, None, &Limits::new(LIMIT), &BTreeSet::new()).expect("a vCon");
    (found, body)
}

fn stored(f: &Fixture, subject: &str, with_call: bool) -> (Uuid, VersionId) {
    let (found, body) = vcon_of(subject, with_call);
    let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };
    (found.uuid, version)
}

fn replaced(f: &Fixture, current: VersionId, subject: &str, with_call: bool) -> VersionId {
    let (found, body) = vcon_of(subject, with_call);
    f.store
        .replace(&f.caller, current, &found, &body)
        .expect("replaces")
}

fn erase(
    f: &Fixture,
    uuid: Uuid,
    if_match: VersionId,
    party: usize,
    shared: bool,
) -> Result<super::erase::Erasure, EraseError> {
    f.store.erase_party(
        &f.caller,
        uuid,
        if_match,
        party,
        shared,
        Quota::default(),
        LIMIT,
    )
}

fn current_body(f: &Fixture, uuid: Uuid) -> Value {
    let read = f.store.get(&f.caller, uuid).expect("reads");
    serde_json::from_slice(&read.body).expect("json")
}

fn count(f: &Fixture, sql: &str, uuid: Uuid) -> i64 {
    f.store
        .conn()
        .query_row(sql, [uuid.as_bytes()], |r| r.get(0))
        .expect(sql)
}

fn object_exists(f: &Fixture, version: VersionId) -> bool {
    f.fs.read(&f.store.objects_dir.join(version.to_string()))
        .is_ok()
}

fn records(f: &Fixture, action: &str) -> Vec<Value> {
    f.store
        .records()
        .into_iter()
        .filter(|r| r["action"] == action)
        .collect()
}

#[test]
fn an_erasure_writes_a_new_version_without_the_party_and_destroys_every_older_one() {
    let f = fixture();
    let (uuid, first) = stored(&f, "first", false);
    let second = replaced(&f, first, "second", false);
    f.clock.set(f.clock.now() + Duration::hours(1));
    let stored_at_before: i64 = f
        .store
        .conn()
        .query_row(
            "SELECT stored_at FROM version WHERE version = ?1",
            [second.0],
            |r| r.get(0),
        )
        .expect("row");

    let done = erase(&f, uuid, second, 0, false).expect("erased");

    assert_ne!(done.version, second, "a new version");
    assert_eq!(done.dialog, vec![0], "done.dialog == vec![0]");
    assert_eq!(done.versions_purged, 2, "done.versions_purged == 2");
    let body = current_body(&f, uuid);
    assert_eq!(body["parties"][0], json!({}), "the party stays in place");
    assert_eq!(body["parties"][1]["name"], "Bob", "the other party stays");
    assert!(
        body["dialog"][0].get("body").is_none(),
        "the party's dialog lost its content"
    );
    assert_eq!(
        body["dialog"][1]["body"], "hello from bob",
        "body[\"dialog\"][1][\"body\"] == \"hello from bob\""
    );
    assert_eq!(
        body["redacted"],
        json!({"type": "party-erasure"}),
        "body[\"redacted\"] == json!({{\"type\": \"party-erasure\"}})"
    );
    assert_eq!(
        count(&f, "SELECT count(*) FROM version WHERE uuid = ?1", uuid),
        1,
        "only the new version is left: no wrapped key of another one"
    );
    assert!(
        !object_exists(&f, first) && !object_exists(&f, second),
        "!object_exists(&f, first) && !object_exists(&f, second)"
    );
    assert!(
        object_exists(&f, done.version),
        "object_exists(&f, done.version)"
    );
    let stored_at_after: i64 = f
        .store
        .conn()
        .query_row(
            "SELECT stored_at FROM version WHERE version = ?1",
            [done.version.0],
            |r| r.get(0),
        )
        .expect("row");
    assert_eq!(
        stored_at_after, stored_at_before,
        "the new version takes the replaced version's time"
    );
    assert!(
        nanos(f.clock.now()) > stored_at_after,
        "nanos(f.clock.now()) > stored_at_after"
    );
    // The records: one purge for each destroyed version, then the erasure.
    let all: Vec<Value> = f
        .store
        .records()
        .into_iter()
        .filter(|r| r["action"] == "erase_party" || r["action"] == "purge")
        .collect();
    let tail: Vec<&Value> = all.iter().rev().take(3).collect();
    assert_eq!(
        tail[0]["action"], "erase_party",
        "tail[0][\"action\"] == \"erase_party\""
    );
    assert_eq!(
        tail[0]["target"],
        format!("{uuid}/0"),
        "tail[0][\"target\"] == format!(\"{{uuid}}/0\")"
    );
    assert_eq!(
        tail[0]["version"],
        done.version.to_string(),
        "tail[0][\"version\"] == done.version.to_string()"
    );
    assert_eq!(tail[0]["status"], 200, "tail[0][\"status\"] == 200");
    assert_eq!(
        tail[1]["action"], "purge",
        "tail[1][\"action\"] == \"purge\""
    );
    assert_eq!(
        tail[2]["action"], "purge",
        "tail[2][\"action\"] == \"purge\""
    );
    assert_eq!(f.store.check(), Ok(vec![]), "no damage");
}

#[test]
fn an_erasure_leaves_no_trace_of_the_party_in_what_the_answer_says() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);

    let done = erase(&f, uuid, version, 0, false).expect("erased");

    let text = format!("{done:?}");
    assert!(
        !text.contains("alice") && !text.contains("+1555555"),
        "!text.contains(\"alice\") && !text.contains(\"+1555555\")"
    );
}

#[test]
fn a_legal_hold_refuses_the_erasure_and_records_it() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);
    f.store.set_hold(&f.caller, uuid, true).expect("held");

    assert_eq!(
        erase(&f, uuid, version, 0, false),
        Err(EraseError::UnderHold),
        "erase(&f, uuid, version, 0, false) == Err(EraseError::UnderHold)"
    );

    assert_eq!(
        current_body(&f, uuid)["parties"][0]["name"],
        "Alice",
        "current_body(&f, uuid)[\"parties\"][0][\"name\"] == \"Alice\""
    );
    let refused = records(&f, "erase_party");
    assert_eq!(refused.len(), 1, "refused.len() == 1");
    assert_eq!(refused[0]["status"], 409, "refused[0][\"status\"] == 409");
    assert_eq!(
        refused[0]["version"],
        Value::Null,
        "refused[0][\"version\"] == Value::Null"
    );
}

#[test]
fn a_hold_set_between_the_read_and_the_commit_stops_the_erasure() {
    let f = Arc::new(fixture());
    let (uuid, version) = stored(&f, "first", false);
    let racer = f.clone();
    *f.store.hooks.between.lock().expect("hook") = Some(Box::new(move || {
        racer
            .store
            .set_hold(&racer.caller, uuid, true)
            .expect("held");
    }));

    assert_eq!(
        erase(&f, uuid, version, 0, false),
        Err(EraseError::UnderHold),
        "erase(&f, uuid, version, 0, false) == Err(EraseError::UnderHold)"
    );

    assert_eq!(
        current_body(&f, uuid)["parties"][0]["name"],
        "Alice",
        "current_body(&f, uuid)[\"parties\"][0][\"name\"] == \"Alice\""
    );
    assert_eq!(
        count(&f, "SELECT count(*) FROM version WHERE uuid = ?1", uuid),
        1,
        "count(&f, \"SELECT count(*) FROM version WHERE uuid = ?1\", uuid) == 1"
    );
    assert_eq!(
        f.store.check(),
        Ok(vec![]),
        "the object the refused erasure wrote is removed"
    );
}

#[test]
fn a_tag_that_is_not_current_is_refused_and_nothing_changes() {
    let f = Arc::new(fixture());
    let (uuid, first) = stored(&f, "first", false);
    let second = replaced(&f, first, "second", false);

    assert_eq!(
        erase(&f, uuid, first, 0, false),
        Err(EraseError::Store(StoreError::PreconditionFailed)),
        "erase(&f, uuid, first, 0, false) == Err(EraseError::Store(StoreErro..."
    );

    assert_eq!(
        f.store.get(&f.caller, uuid).expect("reads").version,
        second,
        "f.store.get(&f.caller, uuid).expect(\"reads\").version == second"
    );
    assert_eq!(
        records(&f, "erase_party")[0]["status"],
        412,
        "records(&f, \"erase_party\")[0][\"status\"] == 412"
    );
}

#[test]
fn a_replace_that_wins_the_race_refuses_the_erasure() {
    let f = Arc::new(fixture());
    let (uuid, first) = stored(&f, "first", false);
    let racer = f.clone();
    *f.store.hooks.between.lock().expect("hook") = Some(Box::new(move || {
        let (found, body) = vcon_of("raced", false);
        racer
            .store
            .replace(&racer.caller, first, &found, &body)
            .expect("replaced");
    }));

    assert_eq!(
        erase(&f, uuid, first, 0, false),
        Err(EraseError::Store(StoreError::PreconditionFailed)),
        "erase(&f, uuid, first, 0, false) == Err(EraseError::Store(StoreErro..."
    );

    assert_eq!(
        current_body(&f, uuid)["subject"],
        "raced",
        "current_body(&f, uuid)[\"subject\"] == \"raced\""
    );
    assert_eq!(
        current_body(&f, uuid)["parties"][0]["name"],
        "Alice",
        "current_body(&f, uuid)[\"parties\"][0][\"name\"] == \"Alice\""
    );
}

#[test]
fn an_unknown_and_a_deleted_vcon_are_refused() {
    let f = fixture();
    let unknown = Uuid::parse_str("11111111-2222-3333-4444-555555555555").expect("uuid");
    assert_eq!(
        erase(&f, unknown, VersionId::generate(), 0, false),
        Err(EraseError::Store(StoreError::NotFound)),
        "erase(&f, unknown, VersionId::generate(), 0, false) == Err(EraseErr..."
    );
    let (uuid, version) = stored(&f, "first", false);
    f.store
        .delete(&f.caller, uuid, Retention::Years(7))
        .expect("deleted");

    assert_eq!(
        erase(&f, uuid, version, 0, false),
        Err(EraseError::Store(StoreError::Gone)),
        "erase(&f, uuid, version, 0, false) == Err(EraseError::Store(StoreEr..."
    );

    let statuses: Vec<_> = records(&f, "erase_party")
        .iter()
        .map(|r| r["status"].clone())
        .collect();
    assert_eq!(
        statuses,
        vec![json!(404), json!(410)],
        "statuses == vec![json!(404), json!(410)]"
    );
}

#[test]
fn a_party_that_is_not_there_is_refused() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);

    assert_eq!(
        erase(&f, uuid, version, 2, false),
        Err(EraseError::PartyNotFound),
        "erase(&f, uuid, version, 2, false) == Err(EraseError::PartyNotFound)"
    );

    assert_eq!(
        records(&f, "erase_party")[0]["status"],
        404,
        "records(&f, \"erase_party\")[0][\"status\"] == 404"
    );
    assert_eq!(
        records(&f, "erase_party")[0]["target"],
        format!("{uuid}/2"),
        "records(&f, \"erase_party\")[0][\"target\"] == format!(\"{{uuid}}/2\")"
    );
}

#[test]
fn a_shared_dialog_is_refused_unless_the_request_allows_its_erasure() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", true);

    assert_eq!(
        erase(&f, uuid, version, 0, false),
        Err(EraseError::PartyShared(Shared {
            dialog: vec![2],
            analysis: vec![],
            attachments: vec![]
        })),
        "erase(&f, uuid, version, 0, false) == Err(EraseError::PartyShared(S..."
    );
    assert_eq!(
        records(&f, "erase_party")[0]["status"],
        409,
        "records(&f, \"erase_party\")[0][\"status\"] == 409"
    );
    assert_eq!(
        current_body(&f, uuid)["dialog"][2]["url"],
        "https://media.example.com/call.mp3",
        "current_body(&f, uuid)[\"dialog\"][2][\"url\"] == \"https://media.exampl..."
    );

    let done = erase(&f, uuid, version, 0, true).expect("erased");

    assert_eq!(done.dialog, vec![0, 2], "done.dialog == vec![0, 2]");
    assert_eq!(
        done.external,
        vec![2],
        "the file at the url is the operator's"
    );
    let body = current_body(&f, uuid);
    assert!(
        body["dialog"][2].get("url").is_none(),
        "body[\"dialog\"][2].get(\"url\").is_none()"
    );
    assert!(
        body["dialog"][2].get("content_hash").is_none(),
        "body[\"dialog\"][2].get(\"content_hash\").is_none()"
    );
    assert_eq!(
        body["dialog"][2]["parties"],
        json!([0, 1]),
        "the shape stays"
    );
}

#[test]
fn a_vcon_that_is_amended_cannot_be_rewritten() {
    let f = fixture();
    let (found, mut body) = vcon_of("first", false);
    let text = String::from_utf8(body.clone()).expect("text");
    body = text
        .replacen(
            "\"analysis\"",
            "\"amended\":{\"uuid\":\"11111111-2222-3333-4444-555555555555\"},\"analysis\"",
            1,
        )
        .into_bytes();
    let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };

    assert_eq!(
        erase(&f, found.uuid, version, 0, false),
        Err(EraseError::Unsupported),
        "erase(&f, found.uuid, version, 0, false) == Err(EraseError::Unsuppo..."
    );

    assert_eq!(
        records(&f, "erase_party")[0]["status"],
        422,
        "records(&f, \"erase_party\")[0][\"status\"] == 422"
    );
}

#[test]
fn erasing_a_party_already_erased_writes_nothing_and_is_recorded() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);
    let first = erase(&f, uuid, version, 0, false).expect("erased");
    let versions = count(&f, "SELECT count(*) FROM version WHERE uuid = ?1", uuid);

    let again = erase(&f, uuid, first.version, 0, false).expect("again");

    assert_eq!(
        again.version, first.version,
        "the same version, the same tag"
    );
    assert!(
        again.dialog.is_empty() && again.versions_purged == 0,
        "again.dialog.is_empty() && again.versions_purged == 0"
    );
    assert_eq!(
        count(&f, "SELECT count(*) FROM version WHERE uuid = ?1", uuid),
        versions,
        "count(&f, \"SELECT count(*) FROM version WHERE uuid = ?1\", uuid) == ..."
    );
    let recorded = records(&f, "erase_party");
    assert_eq!(recorded.len(), 2, "both are recorded");
    assert_eq!(
        recorded[1]["version"],
        first.version.to_string(),
        "recorded[1][\"version\"] == first.version.to_string()"
    );
    assert_eq!(recorded[1]["status"], 200, "recorded[1][\"status\"] == 200");
}

#[test]
fn an_erasure_does_not_renew_the_vcon_or_move_its_listing() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);
    let before: (Option<i64>, i64) = f
        .store
        .conn()
        .query_row(
            "SELECT renewed_at, stored_at FROM vcon WHERE uuid = ?1",
            [uuid.as_bytes()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("row");
    f.clock.set(f.clock.now() + Duration::days(3));

    erase(&f, uuid, version, 0, false).expect("erased");

    let after: (Option<i64>, i64) = f
        .store
        .conn()
        .query_row(
            "SELECT renewed_at, stored_at FROM vcon WHERE uuid = ?1",
            [uuid.as_bytes()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("row");
    assert_eq!(after, before, "after == before");
}

#[test]
fn an_erasure_keeps_the_counter_right() {
    let f = fixture();
    let (uuid, first) = stored(&f, "first", false);
    let second = replaced(&f, first, "second", false);
    f.store.usage().expect("counted");

    erase(&f, uuid, second, 0, false).expect("erased");

    let counted = f.store.usage().expect("usage");
    let recounted = f.store.recount().expect("recount");
    assert_eq!(counted, recounted, "the counter agrees with the rows");
    assert_eq!(recounted.versions, 1, "recounted.versions == 1");
}

#[test]
fn a_tenant_that_is_full_can_still_erase() {
    let f = fixture();
    let (uuid, first) = stored(&f, "first", false);
    let second = replaced(&f, first, "second", false);
    let used = f.store.recount().expect("usage").bytes;

    // The quota is what is used now: a replace would be refused, an
    // erasure frees two bodies and adds one.
    let done = f.store.erase_party(
        &f.caller,
        uuid,
        second,
        0,
        false,
        Quota {
            bytes: Some(used),
            vcons: None,
        },
        LIMIT,
    );

    assert!(done.is_ok(), "{done:?}");
}

#[test]
fn an_erasure_cut_off_before_its_commit_leaves_every_version_whole() {
    let mut f = fixture();
    let (uuid, first) = stored(&f, "first", false);
    let second = replaced(&f, first, "second", false);
    let other = super::tests::second_connection(&f);
    other
        .execute_batch(
            "CREATE TRIGGER dead BEFORE INSERT ON audit
             WHEN NEW.action = 'erase_party'
             BEGIN SELECT RAISE(ABORT, 'the process has died'); END;",
        )
        .expect("trigger");

    assert!(
        erase(&f, uuid, second, 0, false).is_err(),
        "erase(&f, uuid, second, 0, false).is_err()"
    );
    drop(other);
    super::tests::restart(&mut f);

    assert_eq!(
        f.store.get(&f.caller, uuid).expect("reads").version,
        second,
        "f.store.get(&f.caller, uuid).expect(\"reads\").version == second"
    );
    assert_eq!(
        current_body(&f, uuid)["parties"][0]["name"],
        "Alice",
        "current_body(&f, uuid)[\"parties\"][0][\"name\"] == \"Alice\""
    );
    assert_eq!(
        count(&f, "SELECT count(*) FROM version WHERE uuid = ?1", uuid),
        2,
        "count(&f, \"SELECT count(*) FROM version WHERE uuid = ?1\", uuid) == 2"
    );
    assert!(
        object_exists(&f, first) && object_exists(&f, second),
        "object_exists(&f, first) && object_exists(&f, second)"
    );
    assert_eq!(f.store.check(), Ok(vec![]), "f.store.check() == Ok(vec![])");
    assert!(
        records(&f, "purge").is_empty(),
        "the purge records are rolled back with the rest"
    );
}

#[test]
fn an_erasure_cut_off_at_its_file_step_is_finished_by_recovery() {
    // Step 0 fails the removal itself; step 1 removes it unsynced, so a
    // crash brings the file back: the data is ciphertext that no key opens.
    for step in 0..=1 {
        let mut f = fixture();
        let (uuid, first) = stored(&f, "first", false);
        let second = replaced(&f, first, "second", false);
        f.fs.fail_from(f.fs.log().len() + step + 4);
        let _ = erase(&f, uuid, second, 0, false);
        super::tests::restart(&mut f);

        let versions = count(&f, "SELECT count(*) FROM version WHERE uuid = ?1", uuid);
        let body = f.store.get(&f.caller, uuid);
        if versions == 1 {
            // The commit stood: nothing opens the old objects, and
            // recovery removed them.
            assert_eq!(
                body.map(
                    |b| serde_json::from_slice::<Value>(&b.body).expect("json")["parties"][0]
                        .clone()
                ),
                Ok(json!({})),
                "step {step}"
            );
            assert!(!object_exists(&f, first), "step {step}");
            assert!(!object_exists(&f, second), "step {step}");
        } else {
            // The cut came before the commit: the old versions are whole.
            assert_eq!(versions, 2, "step {step}");
            assert_eq!(body.expect("reads").version, second, "step {step}");
        }
        assert_eq!(f.store.check(), Ok(vec![]), "step {step}");
    }
}

#[test]
fn the_catalog_s_log_is_truncated_after_an_erasure_so_no_old_key_is_left_in_it() {
    let f = fixture();
    let (uuid, first) = stored(&f, "first", false);
    let second = replaced(&f, first, "second", false);

    erase(&f, uuid, second, 0, false).expect("erased");

    let mut wal = f.dir.path().join("catalog.sqlite").into_os_string();
    wal.push("-wal");
    assert_eq!(
        std::fs::metadata(&wal).expect("WAL").len(),
        0,
        "pages that held the old keys do not stay in the WAL"
    );
}
