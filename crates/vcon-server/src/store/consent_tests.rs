// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The consent routes of the store, against a store of its own.

use serde_json::Value;
use time::Duration;
use time::macros::datetime;
use uuid::Uuid;

use super::testing::vcon;
use super::tests::{Fixture, count, fixture};
use crate::clock::Clock;
use crate::consent::{Consent, Scope};
use crate::retention::Retention;
use crate::store::{Created, StoreError};

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const OTHER: &str = "0199e5c6-0d7a-7c11-8000-000000000001";

fn uuid() -> Uuid {
    UUID.parse().expect("uuid")
}

fn stored(f: &Fixture, uuid: &str, subject: &str) -> crate::ids::VersionId {
    let (found, body) = vcon(uuid, subject);
    let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };
    version
}

fn record(purposes: &[&str], scope: Scope) -> Consent {
    Consent {
        purposes: purposes.iter().map(|p| (*p).to_owned()).collect(),
        scope,
        expires_at: Some(datetime!(2027-01-02 03:04:05 UTC)),
        granted_by: Some("ticket 42".to_owned()),
        revoked_at: None,
    }
}

fn last(f: &Fixture, action: &str) -> Value {
    f.store
        .records()
        .into_iter()
        .rfind(|r| r["action"] == action)
        .expect("a record")
}

#[test]
fn a_record_set_reads_back_as_set() {
    let f = fixture();
    stored(&f, UUID, "first");
    let set = record(&["support", "qa"], Scope::Summary);

    assert_eq!(
        f.store.set_consent(&f.caller, uuid(), &set),
        Ok(set.clone()),
        "set answers the record kept"
    );
    assert_eq!(
        f.store.consent(&f.caller, uuid()),
        Ok(set),
        "and a read answers it again"
    );
}

#[test]
fn a_set_replaces_the_whole_record_and_clears_a_revocation() {
    let f = fixture();
    stored(&f, UUID, "first");
    f.store
        .set_consent(&f.caller, uuid(), &record(&["a"], Scope::Full))
        .expect("set");
    f.store.revoke_consent(&f.caller, uuid()).expect("revoked");
    let second = Consent {
        expires_at: None,
        granted_by: None,
        ..record(&["b"], Scope::Summary)
    };

    // A caller's own `revoked_at` is not kept either.
    let sent = Consent {
        revoked_at: Some(datetime!(2020-01-01 00:00 UTC)),
        ..second.clone()
    };
    assert_eq!(
        f.store.set_consent(&f.caller, uuid(), &sent),
        Ok(second.clone()),
        "the record is replaced and not revoked"
    );
    assert_eq!(
        f.store.consent(&f.caller, uuid()),
        Ok(second),
        "nothing of the first record is left"
    );
}

#[test]
fn a_revoke_sets_the_time_and_keeps_the_record() {
    let f = fixture();
    stored(&f, UUID, "first");
    let set = record(&["a"], Scope::Full);
    f.store.set_consent(&f.caller, uuid(), &set).expect("set");
    f.clock.set(datetime!(2026-10-24 08:00 UTC));

    assert_eq!(f.store.revoke_consent(&f.caller, uuid()), Ok(()), "revoked");

    assert_eq!(
        f.store.consent(&f.caller, uuid()),
        Ok(Consent {
            revoked_at: Some(datetime!(2026-10-24 08:00 UTC)),
            ..set
        }),
        "the record stays, revoked now"
    );
}

#[test]
fn a_second_revoke_keeps_the_first_time() {
    let f = fixture();
    stored(&f, UUID, "first");
    f.store
        .set_consent(&f.caller, uuid(), &record(&["a"], Scope::Full))
        .expect("set");
    f.clock.set(datetime!(2026-10-24 08:00 UTC));
    f.store.revoke_consent(&f.caller, uuid()).expect("revoked");
    f.clock.set(f.clock.now() + Duration::days(1));

    assert_eq!(f.store.revoke_consent(&f.caller, uuid()), Ok(()), "again");

    let kept = f.store.consent(&f.caller, uuid()).expect("read");
    assert_eq!(
        kept.revoked_at,
        Some(datetime!(2026-10-24 08:00 UTC)),
        "the first time"
    );
}

#[test]
fn a_live_vcon_with_no_record_has_none_to_read_or_revoke() {
    let f = fixture();
    stored(&f, UUID, "first");

    assert_eq!(
        f.store.consent(&f.caller, uuid()),
        Err(StoreError::NotFound),
        "read"
    );
    assert_eq!(
        f.store.revoke_consent(&f.caller, uuid()),
        Err(StoreError::NotFound),
        "revoke"
    );
    assert_eq!(last(&f, "consent_read")["status"], 404, "read recorded");
    assert_eq!(last(&f, "consent_revoke")["status"], 404, "revoke recorded");
}

#[test]
fn a_uuid_never_stored_is_not_found_by_every_call() {
    let f = fixture();
    let set = record(&["a"], Scope::Full);

    assert_eq!(
        f.store.set_consent(&f.caller, uuid(), &set),
        Err(StoreError::NotFound),
        "set"
    );
    assert_eq!(
        f.store.consent(&f.caller, uuid()),
        Err(StoreError::NotFound),
        "read"
    );
    assert_eq!(
        f.store.revoke_consent(&f.caller, uuid()),
        Err(StoreError::NotFound),
        "revoke"
    );
    assert_eq!(last(&f, "consent_set")["status"], 404, "recorded");
}

#[test]
fn a_deleted_or_purged_uuid_is_gone_to_every_call() {
    let f = fixture();
    stored(&f, UUID, "first");
    f.store
        .set_consent(&f.caller, uuid(), &record(&["a"], Scope::Full))
        .expect("set");
    f.store
        .delete(&f.caller, uuid(), Retention::Days(30))
        .expect("deleted");
    let set = record(&["b"], Scope::Full);
    for purged in [false, true] {
        if purged {
            f.clock.set(f.clock.now() + Duration::days(31));
            f.store.purge_due(Retention::Days(30)).expect("purged");
        }
        assert_eq!(
            f.store.set_consent(&f.caller, uuid(), &set),
            Err(StoreError::Gone),
            "set, purged: {purged}"
        );
        assert_eq!(
            f.store.consent(&f.caller, uuid()),
            Err(StoreError::Gone),
            "read, purged: {purged}"
        );
        assert_eq!(
            f.store.revoke_consent(&f.caller, uuid()),
            Err(StoreError::Gone),
            "revoke, purged: {purged}"
        );
    }
    assert_eq!(last(&f, "consent_read")["status"], 410, "recorded");
}

#[test]
fn a_purge_leaves_no_record_of_the_uuid_behind() {
    let f = fixture();
    stored(&f, UUID, "first");
    f.store
        .set_consent(&f.caller, uuid(), &record(&["a"], Scope::Full))
        .expect("set");
    f.store
        .delete(&f.caller, uuid(), Retention::Days(30))
        .expect("deleted");
    f.clock.set(f.clock.now() + Duration::days(31));
    assert_eq!(
        f.store
            .purge_due(Retention::Days(30))
            .expect("purged")
            .purged,
        1,
        "the purge ran"
    );

    let left: i64 = f
        .store
        .conn()
        .query_row(
            "SELECT count(*) FROM vcon WHERE consent IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(left, 0, "no row holds a record");
}

#[test]
fn consent_changes_no_version_and_no_other_vcons_record() {
    let f = fixture();
    let version = stored(&f, UUID, "first");
    stored(&f, OTHER, "other");
    let before = f.store.get(&f.caller, uuid()).expect("read");

    f.store
        .set_consent(&f.caller, uuid(), &record(&["a"], Scope::Summary))
        .expect("set");
    f.store.revoke_consent(&f.caller, uuid()).expect("revoked");

    let after = f.store.get(&f.caller, uuid()).expect("read");
    assert_eq!(after, before, "the vCon reads back as it did");
    assert_eq!(after.version, version, "the ETag is the same version");
    assert_eq!(
        count(&f.store, "SELECT count(*) FROM version"),
        2,
        "no version was added by the three calls"
    );
    assert_eq!(
        f.store
            .consent(&f.caller, Uuid::parse_str(OTHER).expect("uuid")),
        Err(StoreError::NotFound),
        "the other vCon has none"
    );
}

#[test]
fn a_replace_keeps_the_record() {
    let f = fixture();
    let first = stored(&f, UUID, "first");
    let set = record(&["a"], Scope::Full);
    f.store.set_consent(&f.caller, uuid(), &set).expect("set");
    let (found, body) = vcon(UUID, "second");
    f.store
        .replace(&f.caller, first, &found, &body)
        .expect("replaced");

    assert_eq!(f.store.consent(&f.caller, uuid()), Ok(set), "kept");
}

#[test]
fn each_call_is_recorded_with_its_action_and_the_uuid() {
    let f = fixture();
    stored(&f, UUID, "first");
    f.store
        .set_consent(&f.caller, uuid(), &record(&["a"], Scope::Full))
        .expect("set");
    f.store.consent(&f.caller, uuid()).expect("read");
    f.store.revoke_consent(&f.caller, uuid()).expect("revoked");

    for (action, status) in [
        ("consent_set", 200),
        ("consent_read", 200),
        ("consent_revoke", 204),
    ] {
        let found = last(&f, action);
        assert_eq!(found["status"], status, "{action}: status");
        assert_eq!(found["target"], UUID, "{action}: target");
        assert_eq!(found["version"], Value::Null, "{action}: no version");
    }
}
