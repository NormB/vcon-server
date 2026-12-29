// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The expiry of a live vCon and its renewal, against a store of its own.

use time::macros::datetime;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::expire::expired;
use super::testing::vcon;
use super::tests::{Fixture, fixture};
use super::{ExpireReport, Live};
use crate::backend::LiveClock;
use crate::clock::nanos;
use crate::ids::VersionId;
use crate::retention::Retention;
use crate::store::{Created, StoreError};

const UUIDS: [&str; 5] = [
    "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
    "0199e5c6-0d7a-7c11-8000-000000000001",
    "0199e5c6-0d7a-7c11-8000-000000000002",
    "0199e5c6-0d7a-7c11-8000-000000000003",
    "0199e5c6-0d7a-7c11-8000-000000000004",
];

/// The day the fixture's clock starts at: the store time of what a test
/// stores first.
const START: OffsetDateTime = datetime!(2026-10-23 12:00 UTC);

fn uuid(n: usize) -> Uuid {
    UUIDS[n].parse().expect("uuid")
}

fn stored(f: &Fixture, n: usize) -> VersionId {
    let (found, body) = vcon(UUIDS[n], "first");
    let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
        panic!("a new vCon")
    };
    version
}

/// A period of `days` days that was set at `since`.
fn live(days: u32, since: OffsetDateTime) -> Live {
    Live {
        period: Retention::Days(days),
        since,
    }
}

fn never() -> bool {
    false
}

fn expire(f: &Fixture, live: Live) -> u64 {
    f.store
        .expire_due_until(live, &never)
        .expect("a step")
        .expired
}

/// Whether the vCon is still live: a read of it succeeds.
fn is_live(f: &Fixture, n: usize) -> bool {
    match f.store.get(&f.caller, uuid(n)) {
        Ok(_) => true,
        Err(StoreError::Gone) => false,
        Err(other) => panic!("neither live nor gone: {other:?}"),
    }
}

fn last(f: &Fixture, action: &str) -> serde_json::Value {
    f.store
        .records()
        .into_iter()
        .rfind(|r| r["action"] == action)
        .unwrap_or_else(|| panic!("a record of {action}"))
}

// Success.

#[test]
fn a_vcon_expires_when_the_period_has_passed_since_its_current_version_was_stored() {
    let f = fixture();
    stored(&f, 0);
    // The setting was made long before: only the vCon's age counts.
    let setting = live(90, START - Duration::days(400));
    let due = START + Duration::days(90);

    f.clock.set(due - Duration::seconds(1));
    assert_eq!(expire(&f, setting), 0, "a second short of the period");
    assert!(is_live(&f, 0), "still live");

    f.clock.set(due);
    assert_eq!(expire(&f, setting), 1, "at the period");
    assert!(!is_live(&f, 0), "deleted as a delete deletes it");
}

#[test]
fn an_expiry_is_a_delete_recorded_as_expire_by_the_sweep() {
    let f = fixture();
    stored(&f, 0);
    let setting = live(1, START - Duration::days(10));
    f.clock.set(START + Duration::days(1));
    assert_eq!(expire(&f, setting), 1, "expired");

    let record = last(&f, "expire");
    assert_eq!(record["actor"], "sweep", "the actor is the sweep");
    assert_eq!(record["target"], UUIDS[0], "the uuid");
    assert_eq!(record["status"], 200, "succeeded");
    assert_eq!(
        f.store.renew(&f.caller, uuid(0)),
        Err(StoreError::Gone),
        "gone, as a deleted vCon is"
    );
    // Its version is hidden, and the normal rule purges it when its own
    // retention has passed.
    assert_eq!(
        f.store
            .purge_due(Retention::Days(30))
            .expect("purged")
            .purged,
        0,
        "not yet, under a longer retention"
    );
    f.clock.set(START + Duration::days(31));
    assert_eq!(
        f.store
            .purge_due(Retention::Days(30))
            .expect("purged")
            .purged,
        1,
        "purged by the retention rule"
    );
}

#[test]
fn turning_the_setting_on_expires_nothing_until_one_period_after_it_was_set() {
    let f = fixture();
    stored(&f, 0);
    // Two years later the vCon is far older than the period, and the
    // setting is turned on now.
    let now = START + Duration::days(730);
    f.clock.set(now);
    let setting = live(90, now);

    assert_eq!(expire(&f, setting), 0, "not at once");
    assert!(is_live(&f, 0), "an old vCon is kept");

    f.clock.set(now + Duration::days(90) - Duration::seconds(1));
    assert_eq!(expire(&f, setting), 0, "not a second before the period");
    assert!(is_live(&f, 0), "still kept");

    f.clock.set(now + Duration::days(90));
    assert_eq!(expire(&f, setting), 1, "one full period after it was set");
    assert!(!is_live(&f, 0), "expired");
}

#[test]
fn a_held_vcon_never_expires_and_one_released_does() {
    let f = fixture();
    stored(&f, 0);
    stored(&f, 1);
    f.store.set_hold(&f.caller, uuid(0), true).expect("held");
    let setting = live(10, START - Duration::days(100));
    f.clock.set(START + Duration::days(400));

    assert_eq!(expire(&f, setting), 1, "only the one without a hold");
    assert!(is_live(&f, 0), "the held vCon stays");
    assert!(!is_live(&f, 1), "the other expired");

    f.store
        .set_hold(&f.caller, uuid(0), false)
        .expect("released");
    assert_eq!(expire(&f, setting), 1, "once released it is due");
}

#[test]
fn a_renewal_restarts_the_clock_from_the_renewal() {
    let f = fixture();
    stored(&f, 0);
    stored(&f, 1);
    let setting = live(90, START - Duration::days(400));
    f.clock.set(START + Duration::days(60));
    assert_eq!(f.store.renew(&f.caller, uuid(0)), Ok(()), "renewed");

    f.clock.set(START + Duration::days(90));
    assert_eq!(expire(&f, setting), 1, "the vCon not renewed");
    assert!(is_live(&f, 0), "the renewed one is kept");
    assert!(!is_live(&f, 1), "the other expired");

    f.clock
        .set(START + Duration::days(150) - Duration::seconds(1));
    assert_eq!(expire(&f, setting), 0, "a second short of the new period");
    f.clock.set(START + Duration::days(150));
    assert_eq!(expire(&f, setting), 1, "one period after the renewal");
    assert!(!is_live(&f, 0), "expired");
}

#[test]
fn a_renewal_makes_no_version_and_changes_no_etag() {
    let f = fixture();
    let version = stored(&f, 0);
    f.clock.set(START + Duration::days(1));

    f.store.renew(&f.caller, uuid(0)).expect("renewed");

    let read = f.store.get(&f.caller, uuid(0)).expect("read");
    assert_eq!(read.version, version, "the current version is the same");
    let versions: i64 = f
        .store
        .conn()
        .query_row("SELECT count(*) FROM version", [], |r| r.get(0))
        .expect("a count");
    assert_eq!(versions, 1, "no version was made");
}

#[test]
fn a_replace_restarts_the_clock_from_the_new_version() {
    let f = fixture();
    let first = stored(&f, 0);
    let setting = live(90, START - Duration::days(400));
    f.clock.set(START + Duration::days(60));
    let (found, body) = vcon(UUIDS[0], "second");
    f.store
        .replace(&f.caller, first, &found, &body)
        .expect("replaced");

    f.clock.set(START + Duration::days(90));
    assert_eq!(expire(&f, setting), 0, "the new version is 30 days old");
    f.clock.set(START + Duration::days(150));
    assert_eq!(expire(&f, setting), 1, "one period after the replace");
}

#[test]
fn a_restored_vcon_gets_a_full_period_again() {
    let f = fixture();
    stored(&f, 0);
    let setting = live(30, START - Duration::days(400));
    f.clock.set(START + Duration::days(30));
    assert_eq!(expire(&f, setting), 1, "expired");

    f.clock.set(START + Duration::days(100));
    f.store.restore(&f.caller, uuid(0)).expect("restored");
    assert_eq!(expire(&f, setting), 0, "not expired again at once");
    assert!(is_live(&f, 0), "live");

    f.clock.set(START + Duration::days(130));
    assert_eq!(expire(&f, setting), 1, "a period after the restore");
}

#[test]
fn a_period_in_months_is_counted_by_the_calendar() {
    let f = fixture();
    stored(&f, 0);
    let setting = Live {
        period: Retention::Months(3),
        since: START - Duration::days(400),
    };
    f.clock.set(datetime!(2027-01-23 11:59:59 UTC));
    assert_eq!(expire(&f, setting), 0, "a second short of three months");
    f.clock.set(datetime!(2027-01-23 12:00 UTC));
    assert_eq!(expire(&f, setting), 1, "three calendar months on");
}

#[test]
fn a_sweep_that_has_expired_what_is_due_finds_nothing_more() {
    let f = fixture();
    stored(&f, 0);
    stored(&f, 1);
    let setting = live(1, START - Duration::days(10));
    f.clock.set(START + Duration::days(2));

    assert_eq!(expire(&f, setting), 2, "both");
    assert_eq!(expire(&f, setting), 0, "the second sweep: nothing");
    let records = f
        .store
        .records()
        .into_iter()
        .filter(|r| r["action"] == "expire")
        .count();
    assert_eq!(records, 2, "one record each");
}

/// vCons of one store time are told apart by uuid, so a page that ends
/// between them loses none; and each page is found by the index where the
/// last one ended, not from the oldest vCon again.
#[test]
fn a_page_goes_on_between_vcons_of_one_time_by_the_index() {
    let f = fixture();
    for n in 0..5 {
        stored(&f, n);
    }
    let setting = live(1, START - Duration::days(10));
    f.clock.set(START + Duration::days(3));
    let report = f
        .store
        .expire_pages(setting, 2, true, &never)
        .expect("a step");
    assert_eq!(report, ExpireReport { expired: 5 }, "all five, two a page");

    let conn = f.store.conn();
    let sql = crate::catalog::testing::prepared(&conn)
        .into_values()
        .find(|sql| sql.contains("ORDER BY c.stored_at, c.uuid"))
        .expect("the statement of a page");
    let mut statement = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .expect("a statement");
    let mut rows = statement.raw_query();
    let mut plan = Vec::new();
    while let Some(row) = rows.next().expect("a row") {
        plan.push(row.get::<_, String>(3).expect("its text"));
    }
    assert!(
        plan[0].contains("vcon_listed ((stored_at,uuid)>(?,?) AND stored_at<?)"),
        "both ends by the index: {plan:?}"
    );
    assert!(
        !plan.iter().any(|step| step.contains("TEMP")),
        "nothing is sorted: {plan:?}"
    );
}

#[test]
fn a_step_reaches_every_vcon_across_pages() {
    let f = fixture();
    for n in 0..5 {
        stored(&f, n);
        f.clock
            .set(START + Duration::minutes(i64::try_from(n).expect("n") + 1));
    }
    let setting = live(1, START - Duration::days(10));
    f.clock.set(START + Duration::days(3));

    let report = f
        .store
        .expire_pages(setting, 2, true, &never)
        .expect("a step");

    assert_eq!(report, ExpireReport { expired: 5 }, "all five, two a page");
    assert!((0..5).all(|n| !is_live(&f, n)), "none is live");
}

#[test]
fn a_stop_ends_the_step_after_the_vcon_under_way() {
    let f = fixture();
    for n in 0..3 {
        stored(&f, n);
    }
    let setting = live(1, START - Duration::days(10));
    f.clock.set(START + Duration::days(2));

    let report = f.store.expire_due_until(setting, &|| true).expect("a step");

    assert_eq!(report.expired, 1, "the first vCon is done, the rest wait");
    assert_eq!(expire(&f, setting), 2, "the next step does them");
}

#[test]
fn a_vcon_that_became_held_after_it_was_listed_is_kept() {
    let f = fixture();
    stored(&f, 0);
    stored(&f, 1);
    let setting = live(1, START - Duration::days(10));
    f.clock.set(START + Duration::days(2));
    // The vCons are taken in the order of their uuids, so uuid 1 is the
    // first. The hold on uuid 0 lands after the step has listed both and
    // before the second one's own transaction.
    let hold = || {
        f.store.set_hold(&f.caller, uuid(0), true).expect("held");
        false
    };
    let hold_after_first = std::cell::Cell::new(false);
    let stop = || {
        if !hold_after_first.replace(true) {
            return hold();
        }
        false
    };

    let report = f.store.expire_due_until(setting, &stop).expect("a step");

    assert_eq!(report.expired, 1, "only the one without a hold");
    assert!(!is_live(&f, 1), "the first expired");
    assert!(is_live(&f, 0), "the vCon held in between is kept");
}

// Failure.

#[test]
fn renewing_a_uuid_never_stored_is_not_found_and_a_deleted_one_is_gone() {
    let f = fixture();
    stored(&f, 0);
    stored(&f, 1);
    f.store
        .delete(&f.caller, uuid(1), Retention::Days(30))
        .expect("deleted");

    assert_eq!(
        f.store.renew(&f.caller, uuid(2)),
        Err(StoreError::NotFound),
        "never stored"
    );
    assert_eq!(
        f.store.renew(&f.caller, uuid(1)),
        Err(StoreError::Gone),
        "deleted"
    );
    assert_eq!(
        f.store
            .records()
            .into_iter()
            .filter(|r| r["action"] == "renew")
            .map(|r| r["status"].as_u64().expect("status"))
            .collect::<Vec<_>>(),
        [404, 410],
        "each refusal is recorded"
    );
}

#[test]
fn a_purged_uuid_is_gone_and_leaves_no_renewal_behind() {
    let f = fixture();
    stored(&f, 0);
    f.store.renew(&f.caller, uuid(0)).expect("renewed");
    f.store
        .delete(&f.caller, uuid(0), Retention::Days(0))
        .expect("deleted and purged at once");

    assert_eq!(
        f.store.renew(&f.caller, uuid(0)),
        Err(StoreError::Gone),
        "purged"
    );
    let rows: i64 = f
        .store
        .conn()
        .query_row("SELECT count(*) FROM vcon", [], |r| r.get(0))
        .expect("a count");
    assert_eq!(rows, 0, "no row of the uuid is left to hold a renewal");
}

#[test]
fn a_renewal_is_recorded_as_renew_by_the_key() {
    let f = fixture();
    stored(&f, 0);
    f.store.renew(&f.caller, uuid(0)).expect("renewed");

    let record = last(&f, "renew");
    assert_eq!(record["status"], 204, "succeeded");
    assert_eq!(record["target"], UUIDS[0], "the uuid");
    assert_ne!(record["actor"], "sweep", "a key's request");
}

// The rule alone.

fn clock_of(stored: OffsetDateTime, renewed: Option<OffsetDateTime>, held: bool) -> LiveClock {
    LiveClock {
        uuid: uuid(0),
        held,
        stored_at: nanos(stored),
        renewed_at: renewed.map(nanos),
        listed_at: nanos(stored),
    }
}

#[test]
fn the_rule_never_expires_a_vcon_before_a_period_after_the_setting_was_set() {
    // Stored two years before the setting was set: its own age says it is
    // due, and the floor says not yet.
    let since = START + Duration::days(730);
    let setting = live(90, since);
    let clock = clock_of(START, None, false);

    assert!(
        !expired(&clock, setting, since),
        "not when the setting is set"
    );
    assert!(
        !expired(
            &clock,
            setting,
            since + Duration::days(90) - Duration::seconds(1)
        ),
        "not a second before the floor"
    );
    assert!(
        expired(&clock, setting, since + Duration::days(90)),
        "at the floor"
    );
}

#[test]
fn the_rule_counts_from_the_latest_of_store_renewal_and_setting() {
    let setting = live(30, START);
    let stored = clock_of(START + Duration::days(5), None, false);
    assert!(
        !expired(&stored, setting, START + Duration::days(34)),
        "the store time is later than the setting"
    );
    assert!(
        expired(&stored, setting, START + Duration::days(35)),
        "a period after the store time"
    );
    let renewed = clock_of(
        START + Duration::days(5),
        Some(START + Duration::days(20)),
        false,
    );
    assert!(
        !expired(&renewed, setting, START + Duration::days(49)),
        "the renewal is later than the store time"
    );
    assert!(
        expired(&renewed, setting, START + Duration::days(50)),
        "a period after the renewal"
    );
    let renewed_early = clock_of(
        START + Duration::days(8),
        Some(START + Duration::days(2)),
        false,
    );
    assert!(
        expired(&renewed_early, setting, START + Duration::days(38)),
        "a renewal before the store time does not delay the expiry"
    );
}

#[test]
fn the_rule_never_expires_a_held_vcon() {
    let setting = live(1, START);
    let held = clock_of(START, None, true);
    assert!(
        !expired(&held, setting, START + Duration::days(10_000)),
        "however old"
    );
}

#[test]
fn a_period_that_ends_past_the_last_time_never_passes() {
    let setting = Live {
        period: Retention::Years(u32::MAX),
        since: START,
    };
    assert!(
        !expired(
            &clock_of(START, None, false),
            setting,
            START + Duration::days(36_500)
        ),
        "no end, no expiry"
    );
}

#[test]
fn each_vcons_own_transaction_holds_the_floor_without_the_early_stop() {
    let f = fixture();
    stored(&f, 0);
    // Stored a year before the setting was set: due by its age, not by
    // the floor.
    let now = START + Duration::days(365);
    f.clock.set(now);
    let setting = live(90, now);

    let report = f
        .store
        .expire_pages(setting, 256, false, &never)
        .expect("a step");
    assert_eq!(
        report.expired, 0,
        "inside the floor, listed and not judged due"
    );
    assert!(is_live(&f, 0), "kept");

    f.clock.set(now + Duration::days(90));
    let report = f
        .store
        .expire_pages(setting, 256, false, &never)
        .expect("a step");
    assert_eq!(report.expired, 1, "a period after the setting");
}
