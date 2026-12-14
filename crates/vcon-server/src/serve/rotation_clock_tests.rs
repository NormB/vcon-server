// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rotation warning judges the backlog by the registry's clock, the
//! clock that wrote the times it judges (backlog
//! CLOCK-SEAM-ROTATION-WARNING-AND-CHECK). On a data directory that clock
//! is the `Tenants`' own, which these tests drive with a [`ManualClock`]
//! set apart from the host's: the registry stands at 2026-10-23, years
//! before or weeks after nothing the host says. On PostgreSQL it is the
//! database's; tests/serve.rs's `postgres::` tests hold that.

use std::sync::Arc;
use std::time::Duration;

use time::OffsetDateTime;
use time::macros::datetime;

use super::overdue_backlog;
use super::start_tests::{World, tenants, world};
use crate::audit::Actor;
use crate::clock::ManualClock;
use crate::envelope::Key;
use crate::fs::OsFs;
use crate::tenants::{Removal, Tenants};

const DAY: Duration = Duration::from_secs(86_400);
/// The registry's time in these tests, well before the host's.
const AT: OffsetDateTime = datetime!(2026-10-23 12:00 UTC);

/// A registry on `w`'s data directory whose clock is `clock`.
fn tenants_at(w: &World, clock: &Arc<ManualClock>) -> Tenants {
    // Writes the master key file, as a first start does.
    drop(tenants(w));
    let master = w.dir.path().join("master.key");
    Tenants::open(
        w.dir.path(),
        Key::load_master(&master).expect("the master key"),
        Arc::new(OsFs),
        clock.clone(),
    )
    .expect("the registry opens")
}

/// A registry whose clock stands at `AT` and that removed one tenant then.
fn one_removal() -> (World, Arc<ManualClock>, Tenants) {
    let w = world("");
    let clock = Arc::new(ManualClock::at(AT));
    let t = tenants_at(&w, &clock);
    let id = t.create(Actor::Cli, "gone", None).expect("made");
    t.remove(Actor::Cli, id, Removal::Empty).expect("removed");
    (w, clock, t)
}

// Success.

#[test]
fn a_removal_the_registry_made_a_day_and_more_ago_is_overdue() {
    let (_w, clock, t) = one_removal();
    clock.set(AT + time::Duration::days(1) + time::Duration::seconds(1));
    let found = overdue_backlog(&t, DAY).expect("the backlog reads");
    let backlog = found.expect("overdue by the registry's clock");
    assert_eq!(backlog.removals, 1, "the one removal waits for a rotation");
    assert_eq!(backlog.oldest_removal, Some(AT), "at the registry's time");
}

#[test]
fn a_removal_the_registry_made_just_now_is_not_overdue_whatever_the_host_says() {
    let (_w, _clock, t) = one_removal();
    assert!(
        OffsetDateTime::now_utc() - AT > time::Duration::days(1),
        "the host's clock stands more than a day after the registry's"
    );
    assert_eq!(
        overdue_backlog(&t, DAY)
            .expect("the backlog reads")
            .map(|b| b.removals),
        None,
        "by the registry's clock the removal is 0 s old, under rotation_warn"
    );
}

#[test]
fn the_registry_clock_reads_the_registry_s_time_not_the_host_s() {
    let (_w, clock, t) = one_removal();
    assert_eq!(
        t.registry_clock().expect("reads"),
        AT,
        "the registry's clock"
    );
    clock.set(datetime!(2031-01-01 00:00 UTC));
    assert_eq!(
        t.registry_clock().expect("reads"),
        datetime!(2031-01-01 00:00 UTC),
        "it follows the registry's clock, ahead of the host's too"
    );
}

// Edge.

#[test]
fn exactly_rotation_warn_old_is_not_yet_overdue() {
    let (_w, clock, t) = one_removal();
    clock.set(AT + time::Duration::days(1));
    assert_eq!(
        overdue_backlog(&t, DAY).expect("reads").map(|b| b.removals),
        None,
        "a removal exactly rotation_warn old is not past it"
    );
}

#[test]
fn a_registry_with_nothing_waiting_is_never_overdue() {
    let w = world("");
    let clock = Arc::new(ManualClock::at(AT));
    let t = tenants_at(&w, &clock);
    t.create(Actor::Cli, "kept", None).expect("made");
    clock.set(datetime!(2036-10-23 12:00 UTC));
    assert_eq!(
        overdue_backlog(&t, DAY).expect("reads").map(|b| b.removals),
        None,
        "no purge and no removal waits"
    );
}

#[test]
fn a_registry_clock_behind_the_removal_is_not_overdue() {
    let (_w, clock, t) = one_removal();
    clock.set(AT - time::Duration::days(30));
    assert_eq!(
        overdue_backlog(&t, DAY).expect("reads").map(|b| b.removals),
        None,
        "a removal in the registry's future is not overdue"
    );
}

// Failure.

#[test]
fn a_backlog_that_cannot_be_read_is_an_error_not_a_verdict() {
    let w = world("");
    let clock = Arc::new(ManualClock::at(AT));
    let id = {
        let t = tenants_at(&w, &clock);
        t.create(Actor::Cli, "damaged", None).expect("made")
    };
    let catalog = w
        .dir
        .path()
        .join("tenants")
        .join(id.to_string())
        .join("catalog.sqlite");
    std::fs::write(&catalog, b"not a catalog").expect("damage the catalog");
    let t = tenants_at(&w, &clock);
    clock.set(datetime!(2036-10-23 12:00 UTC));
    assert!(
        overdue_backlog(&t, DAY).is_err(),
        "a tenant whose catalog does not open gives no verdict"
    );
}
