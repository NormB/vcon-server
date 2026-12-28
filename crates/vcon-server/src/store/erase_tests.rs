// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The erasure of one party's data from a live vCon (store/erase.rs).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;

use serde_json::{Value, json};
use time::Duration;
use uuid::Uuid;
use vcon::read::{Inspection, Limits, inspect};

use super::erase::{EraseError, Shared};
use super::tests::{Fixture, fixture};
use super::{Created, StoreError, VersionId};
use crate::clock::{Clock, nanos};
use crate::erasure::Request;
use crate::fs::{Fs, Op};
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
        "vcon": "0.4.0",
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
    f.store
        .erase_party(&f.caller, uuid, if_match, asked(party, shared), LIMIT)
}

/// The request to erase party `party` and nothing more.
fn asked(party: usize, shared: bool) -> Request {
    Request {
        party,
        shared,
        ..Request::default()
    }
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
    f.fs.read(&f.store.object_file(version)).is_ok()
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
            sessions: vec![],
            events: vec![],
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

/// The statuses of the erasures in the log, in order.
fn erasures(f: &Fixture) -> Vec<Value> {
    records(f, "erase_party")
        .into_iter()
        .map(|r| r["status"].clone())
        .collect()
}

#[test]
fn an_erasure_whose_new_version_cannot_be_written_is_recorded_and_can_be_sent_again() {
    let f = fixture();
    let (uuid, first) = stored(&f, "first", false);
    f.fs.take_names(Some(0), true);
    assert_eq!(
        erase(&f, uuid, first, 0, false),
        Err(StoreError::DirectoryFull.into()),
        "the directory takes no more names"
    );
    f.fs.take_names(Some(0), false);
    assert_eq!(
        erase(&f, uuid, first, 0, false),
        Err(StoreError::Io.into()),
        "the disk is full"
    );
    f.fs.take_names(None, true);
    assert_eq!(erasures(&f), [507, 500], "each is recorded as answered");
    assert_eq!(
        current_body(&f, uuid)["parties"][0]["name"],
        "Alice",
        "nothing is erased"
    );

    erase(&f, uuid, first, 0, false).expect("the storage is back");
    assert_eq!(erasures(&f), [507, 500, 200], "and so is the one done");
    assert_eq!(current_body(&f, uuid)["parties"][0], json!({}), "erased");
}

#[test]
fn an_erasure_of_a_body_that_does_not_inflate_within_the_limit_is_recorded() {
    let f = fixture();
    let (_, plain) = vcon_of("first", false);
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut z, &plain).expect("writes");
    let body = z.finish().expect("finishes");
    let found = inspect(&body, None, &Limits::new(LIMIT), &BTreeSet::new()).expect("a vCon");
    let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };
    let less = plain.len() as u64 - 1;
    assert_eq!(
        f.store
            .erase_party(&f.caller, found.uuid, version, asked(0, false), less),
        Err(StoreError::Damaged.into()),
        "one byte too many"
    );
    assert_eq!(erasures(&f), [500], "it is recorded");
}

/// Once the commit has destroyed the keys, the erasure is done. The storage
/// that then removes nothing has the client told so all the same: sent
/// again, the erasure would be refused as another version's.
#[test]
fn an_erasure_whose_cleaning_fails_is_answered_as_done() {
    let whole = fixture();
    let (uuid, tag) = stored(&whole, "first", false);
    let written = Arc::new(AtomicUsize::new(0));
    let (seen, fs) = (Arc::clone(&written), Arc::clone(&whole.fs));
    whole
        .store
        .on_between(Box::new(move || seen.store(fs.log().len(), Relaxed)));
    erase(&whole, uuid, tag, 0, false).expect("erased");
    // The changes between the new version's object and the first removal.
    let commit = whole.fs.log()[written.load(Relaxed)..]
        .iter()
        .position(|op| matches!(op, Op::Remove(_)))
        .expect("the old object is removed");

    let mut f = fixture();
    let (uuid, first) = stored(&f, "first", false);
    let second = replaced(&f, first, "second", false);
    let fs = Arc::clone(&f.fs);
    f.store
        .on_between(Box::new(move || fs.fail_from(fs.log().len() + commit)));

    let done = erase(&f, uuid, second, 0, false).expect("the erasure is done");

    assert_eq!(done.versions_purged, 2, "both older versions are gone");
    assert!(
        object_exists(&f, first) && object_exists(&f, second),
        "the storage removed nothing"
    );
    super::tests::restart(&mut f);
    assert_eq!(erasures(&f), [200], "one record, and it says done");
    assert!(
        !object_exists(&f, first) && !object_exists(&f, second),
        "the next start ends the cleaning"
    );
    assert_eq!(current_body(&f, uuid)["parties"][0], json!({}), "erased");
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

// The fingerprint in the record, and an erasure run again after a restore.

/// The fingerprint of `party`, a party's JSON text, under the fixture's
/// tenant key.
fn fingerprint_of(f: &Fixture, party: &str) -> String {
    let key = crate::envelope::fingerprint_key(&f.store.tenant_key).expect("a key");
    crate::erasure::fingerprint(&key, party).expect("JSON")
}

const ALICE: &str = r#"{"tel":"+15555550100","name":"Alice"}"#;
const BOB: &str = r#"{"tel":"+15555550101","name":"Bob"}"#;

fn reapply(
    f: &Fixture,
    uuid: Uuid,
    if_match: VersionId,
    party: usize,
    shared: bool,
    fingerprint: Option<&str>,
) -> Result<super::erase::Erasure, EraseError> {
    f.store
        .reapply_erasure(uuid, if_match, asked(party, shared), fingerprint, LIMIT)
}

#[test]
fn an_erasure_states_the_fingerprint_of_the_party_it_erased_in_a_leaf_of_form_3() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);
    erase(&f, uuid, version, 0, false).expect("erased");
    let erasures = records(&f, "erase_party");
    assert_eq!(erasures.len(), 1, "one record: {erasures:?}");
    assert_eq!(
        erasures[0]["fingerprint"],
        fingerprint_of(&f, ALICE),
        "Alice's fingerprint, under the tenant's key"
    );
    let all = f.store.records();
    assert!(
        crate::audit::testing::leaves_of(&all, f.store.log_id()) > 0,
        "every leaf, the fingerprint's included, is one of this build's forms"
    );
}

#[test]
fn an_erasure_with_the_party_already_erased_states_no_fingerprint() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);
    let done = erase(&f, uuid, version, 0, false).expect("erased");
    erase(&f, uuid, done.version, 0, false).expect("nothing left, still answered");
    let erasures = records(&f, "erase_party");
    assert_eq!(erasures.len(), 2, "two records: {erasures:?}");
    assert!(
        erasures[1].get("fingerprint").is_none(),
        "a party that was {{}} names no one: {erasures:?}"
    );
}

#[test]
fn a_refused_erasure_states_no_fingerprint() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", true);
    assert!(
        matches!(
            erase(&f, uuid, version, 0, false),
            Err(EraseError::PartyShared(_))
        ),
        "the shared recording refuses it"
    );
    let erasures = records(&f, "erase_party");
    assert_eq!(erasures[0]["status"], 409, "the refusal: {erasures:?}");
    assert!(
        erasures[0].get("fingerprint").is_none(),
        "a refusal erased no one: {erasures:?}"
    );
}

#[test]
fn look_says_whether_a_uuid_is_live_and_what_is_at_an_index() {
    use super::erase::{Look, PartyAt};
    let f = fixture();
    let absent = Uuid::parse_str("01a07da8-c2bb-83e5-b9a2-279e0d16bc47").expect("a uuid");
    assert_eq!(f.store.look(absent), Ok(Look::Absent), "never stored");
    let (uuid, version) = stored(&f, "first", false);
    assert_eq!(f.store.look(uuid), Ok(Look::Live(version)), "live");
    assert_eq!(
        f.store.look_party(uuid, version, 1, LIMIT),
        Ok(PartyAt::Present {
            fingerprint: fingerprint_of(&f, BOB)
        }),
        "Bob, with his fingerprint"
    );
    assert_eq!(
        f.store.look_party(uuid, version, 2, LIMIT),
        Ok(PartyAt::NotFound),
        "no party 2"
    );
    let done = erase(&f, uuid, version, 1, false).expect("erased");
    assert_eq!(
        f.store.look_party(uuid, done.version, 1, LIMIT),
        Ok(PartyAt::Erased),
        "Bob erased"
    );
    f.store
        .delete(&f.caller, uuid, Retention::parse("1y").expect("a period"))
        .expect("deleted");
    assert_eq!(f.store.look(uuid), Ok(Look::Deleted), "deleted");
}

#[test]
fn an_erasure_run_again_with_the_party_s_fingerprint_erases_it_as_the_actor_restore() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);
    let done = reapply(
        &f,
        uuid,
        version,
        0,
        false,
        Some(&fingerprint_of(&f, ALICE)),
    )
    .expect("erased again");
    assert_ne!(done.version, version, "a new version");
    assert_eq!(
        current_body(&f, uuid)["parties"][0],
        json!({}),
        "Alice erased"
    );
    let erasures = records(&f, "erase_party");
    assert_eq!(
        (&erasures[0]["actor"], &erasures[0]["status"]),
        (&json!("restore"), &json!(200)),
        "recorded with the actor restore: {erasures:?}"
    );
    assert_eq!(
        erasures[0]["fingerprint"],
        fingerprint_of(&f, ALICE),
        "and the fingerprint, as any erasure states it"
    );
    assert!(
        records(&f, "purge").iter().all(|r| r["actor"] == "restore"),
        "the versions it destroyed are purged as the actor restore too"
    );
}

#[test]
fn an_erasure_run_again_on_another_party_is_refused_and_recorded() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);
    let refused = reapply(&f, uuid, version, 0, false, Some(&fingerprint_of(&f, BOB)));
    assert_eq!(
        refused,
        Err(EraseError::NotTheParty),
        "Bob's fingerprint, Alice at 0"
    );
    assert_eq!(
        current_body(&f, uuid)["parties"][0]["name"],
        "Alice",
        "nothing erased"
    );
    let erasures = records(&f, "erase_party");
    assert_eq!(
        (&erasures[0]["actor"], &erasures[0]["status"]),
        (&json!("restore"), &json!(409)),
        "the refusal is recorded: {erasures:?}"
    );
}

#[test]
fn an_erasure_run_again_on_an_erased_party_is_refused_as_another_party() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);
    let done = erase(&f, uuid, version, 0, false).expect("erased");
    assert_eq!(
        reapply(
            &f,
            uuid,
            done.version,
            0,
            false,
            Some(&fingerprint_of(&f, ALICE))
        ),
        Err(EraseError::NotTheParty),
        "{{}} is not Alice"
    );
}

#[test]
fn an_erasure_run_again_keeps_every_refusal_of_an_erasure() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", true);
    let alice = fingerprint_of(&f, ALICE);
    assert!(
        matches!(
            reapply(&f, uuid, version, 0, false, Some(&alice)),
            Err(EraseError::PartyShared(_))
        ),
        "a shared recording, refused without the shared choice"
    );
    f.store.set_hold(&f.caller, uuid, true).expect("held");
    assert_eq!(
        reapply(&f, uuid, version, 0, true, Some(&alice)),
        Err(EraseError::UnderHold),
        "a hold"
    );
    f.store.set_hold(&f.caller, uuid, false).expect("released");
    let next = replaced(&f, version, "second", true);
    assert_eq!(
        reapply(&f, uuid, version, 0, true, Some(&alice)),
        Err(EraseError::Store(StoreError::PreconditionFailed)),
        "a version no longer current"
    );
    let done = reapply(&f, uuid, next, 0, true, Some(&alice)).expect("allowed, erased");
    assert_eq!(done.dialog, vec![0, 2], "the text and the shared recording");
}

#[test]
fn an_erasure_run_again_with_no_fingerprint_takes_the_index_as_the_party() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);
    reapply(&f, uuid, version, 1, false, None).expect("erased");
    assert_eq!(
        current_body(&f, uuid)["parties"][1],
        json!({}),
        "party 1 erased"
    );
}

/// core-05 4.1.6: an unsigned vCon that is modified has its `updated_at`
/// set. The time is the store's clock's.
#[test]
fn an_erasure_of_a_vcon_of_0_5_0_sets_updated_at_from_the_stores_clock() {
    let f = fixture();
    let body = serde_json::to_vec(&json!({
        "vcon": "0.5.0",
        "uuid": UUID,
        "created_at": "2026-10-23T12:00:00Z",
        "updated_at": "2026-10-23T12:00:05Z",
        "parties": [{"name": "Alice"}, {"name": "Bob"}],
        "sessions": [{"parties": [0], "dialog": [0]}],
        "dialog": [{"type": "text", "start": "2026-10-23T12:00:01Z", "parties": 0,
                    "mediatype": "text/plain", "body": "hello from alice",
                    "encoding": "none"}]
    }))
    .expect("json");
    let found = inspect(&body, None, &Limits::new(LIMIT), &BTreeSet::new()).expect("a vCon");
    let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };
    let at = time::macros::datetime!(2026-11-05 04:03:02.5 UTC);
    f.clock.set(at);

    let erasure = erase(&f, found.uuid, version, 0, false).expect("erased");

    let after = current_body(&f, found.uuid);
    assert_eq!(
        after["updated_at"],
        json!("2026-11-05T04:03:02Z"),
        "the time the store's clock gave, to the second"
    );
    assert_eq!(
        after["created_at"],
        json!("2026-10-23T12:00:00Z"),
        "created_at does not change (core-05 4.1.5)"
    );

    // Nothing left to erase: nothing is modified, so the time stays.
    f.clock.set(at + Duration::days(1));
    erase(&f, found.uuid, erasure.version, 0, false).expect("answers");
    assert_eq!(
        current_body(&f, found.uuid)["updated_at"],
        json!("2026-11-05T04:03:02Z"),
        "an erasure that writes nothing does not move updated_at"
    );
}

#[test]
fn an_erasure_of_a_vcon_of_0_4_0_adds_no_updated_at() {
    let f = fixture();
    let (uuid, version) = stored(&f, "first", false);
    erase(&f, uuid, version, 0, false).expect("erased");
    assert!(
        current_body(&f, uuid).get("updated_at").is_none(),
        "a vCon of 0.4.0 is erased as it was before"
    );
}

/// An erasure that also takes the subject and the exact times says so in
/// records of its own, with the target and version of its first: a restore
/// from an earlier backup has nothing else to tell it by.
#[test]
fn an_erasure_records_what_else_it_was_asked_for() {
    let f = fixture();
    let (uuid, first) = stored(&f, "Alice calls", false);
    let plain = erase(&f, uuid, first, 1, false).expect("erased");
    assert!(plain.subject_kept && !plain.subject, "{plain:?}");
    assert_eq!(
        current_body(&f, uuid)["subject"],
        "Alice calls",
        "the subject stays"
    );
    for action in ["erase_subject", "coarsen_times"] {
        assert!(records(&f, action).is_empty(), "{action}: not asked");
    }

    let request = Request {
        party: 0,
        subject: true,
        coarse_times: true,
        ..Request::default()
    };
    let done = f
        .store
        .erase_party(&f.caller, uuid, plain.version, request, LIMIT)
        .expect("erased");
    assert!(done.subject && !done.subject_kept, "{done:?}");
    let body = current_body(&f, uuid);
    assert_eq!(body.get("subject"), None, "{body}");
    assert_eq!(
        body["created_at"], "2026-10-23T00:00:00Z",
        "the vCon's own time is cut to its day"
    );
    assert_eq!(
        body["dialog"][0]["start"], "2026-10-23T00:00:00Z",
        "and the dialog's"
    );
    assert_eq!(
        body["dialog"][1]["start"], "2026-10-23T12:00:02Z",
        "the other party's part keeps its time"
    );
    for action in ["erase_subject", "coarsen_times"] {
        let made = records(&f, action);
        assert_eq!(made.len(), 1, "{action}: {made:?}");
        assert_eq!(made[0]["target"], format!("{uuid}/0"), "{action}");
        assert_eq!(made[0]["version"], done.version.to_string(), "{action}");
        assert_eq!(made[0]["status"], 200, "{action}");
    }
    assert!(
        !f.store
            .erasure_left(uuid, done.version, request, LIMIT)
            .expect("read"),
        "nothing is left to do"
    );
}
