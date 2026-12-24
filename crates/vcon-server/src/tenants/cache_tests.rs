// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The bounds on open Stores: the rule that names the Stores to close
//! (`cache::to_close`, driven with no registry), and `Tenants` keeping to
//! it as requests open Stores and as `close_idle` runs.

use std::num::NonZeroUsize;
use std::sync::{Arc, Barrier};
use std::time::Duration;

use time::OffsetDateTime;
use time::macros::datetime;

use super::cache::{CacheBounds, Open, to_close};
use super::{Closed, Removal, TenantError, Tenants, fixture};
use crate::audit::Actor;
use crate::envelope::Key;
use crate::ids::TenantId;
use crate::store::Caller;
use crate::store::testing::vcon;

const NOW: OffsetDateTime = datetime!(2026-11-26 12:00 UTC);
const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

fn t(n: u8) -> TenantId {
    TenantId([n; 16])
}

fn open(n: u8, used_s_ago: i64, in_use: bool) -> Open {
    Open {
        id: t(n),
        last_used: NOW - time::Duration::seconds(used_s_ago),
        in_use,
    }
}

fn idle(secs: u64) -> CacheBounds {
    CacheBounds {
        idle_close_after: Some(Duration::from_secs(secs)),
        max_open_tenants: None,
    }
}

fn cap(n: usize) -> CacheBounds {
    CacheBounds {
        idle_close_after: None,
        max_open_tenants: Some(NonZeroUsize::new(n).expect("above 0")),
    }
}

fn caller() -> Caller {
    Caller {
        key: Key::generate().expect("key").id(),
    }
}

/// Moves a fixture's clock `secs` past [`NOW`]-based start.
fn later(f: &super::Fixture, secs: i64) {
    f.clock
        .set(datetime!(2026-10-23 12:00 UTC) + time::Duration::seconds(secs));
}

fn made(tenants: &Tenants, n: usize) -> Vec<TenantId> {
    (0..n)
        .map(|i| {
            tenants
                .create(Actor::Cli, &format!("tenant-{i}"), None)
                .expect("made")
        })
        .collect()
}

/// How many Stores the registry holds open.
fn open_count(tenants: &Tenants) -> usize {
    tenants
        .stores()
        .values()
        .filter(|s| matches!(s, super::Slot::Open { .. }))
        .count()
}

// The rule. Success.

#[test]
fn a_store_idle_past_the_bound_is_closed() {
    let got = to_close(&[open(1, 901, false), open(2, 10, false)], NOW, idle(900));
    assert_eq!(got, vec![t(1)], "only the one idle 901 s of 900");
}

#[test]
fn past_the_cap_the_least_recently_used_close() {
    let got = to_close(
        &[
            open(1, 30, false),
            open(2, 50, false),
            open(3, 10, false),
            open(4, 40, false),
        ],
        NOW,
        cap(2),
    );
    assert_eq!(
        got,
        vec![t(2), t(4)],
        "the two used longest ago, oldest first"
    );
}

#[test]
fn no_bounds_close_nothing() {
    let got = to_close(
        &[open(1, 1_000_000, false), open(2, 0, false)],
        NOW,
        CacheBounds::default(),
    );
    assert!(
        got.is_empty(),
        "without a bound a Store stays open: {got:?}"
    );
}

#[test]
fn idle_ones_go_first_and_the_cap_counts_what_is_left() {
    let mut bounds = idle(100);
    bounds.max_open_tenants = NonZeroUsize::new(2);
    let got = to_close(
        &[
            open(1, 500, false),
            open(2, 50, false),
            open(3, 40, false),
            open(4, 30, false),
        ],
        NOW,
        bounds,
    );
    assert_eq!(
        got,
        vec![t(1), t(2)],
        "1 is idle; then 3 are left for a cap of 2"
    );
}

// The rule. Edge.

#[test]
fn a_store_in_use_is_never_closed() {
    let mut bounds = idle(10);
    bounds.max_open_tenants = NonZeroUsize::new(1);
    let got = to_close(&[open(1, 999, true), open(2, 999, true)], NOW, bounds);
    assert!(got.is_empty(), "both are held: neither closes: {got:?}");
}

#[test]
fn a_held_store_idle_past_the_bound_and_over_the_cap_stays() {
    let got = to_close(&[open(1, 999, true)], NOW, cap(1).with_idle(1));
    assert!(got.is_empty(), "held, so it stays: {got:?}");
}

#[test]
fn a_last_use_after_now_counts_as_just_used() {
    let got = to_close(&[open(1, -3600, false)], NOW, idle(60));
    assert!(
        got.is_empty(),
        "a clock set back does not make a Store idle: {got:?}"
    );
}

#[test]
fn a_store_idle_exactly_the_bound_is_closed() {
    let got = to_close(&[open(1, 900, false)], NOW, idle(900));
    assert_eq!(got, vec![t(1)], "900 s of 900 is idle");
}

#[test]
fn a_store_one_second_short_of_the_bound_stays() {
    let got = to_close(&[open(1, 899, false)], NOW, idle(900));
    assert!(got.is_empty(), "899 s of 900 is not idle: {got:?}");
}

#[test]
fn as_many_open_as_the_cap_close_none() {
    let got = to_close(&[open(1, 9, false), open(2, 8, false)], NOW, cap(2));
    assert!(got.is_empty(), "two open for a cap of two: {got:?}");
}

#[test]
fn a_store_both_idle_and_over_the_cap_is_named_once() {
    let mut bounds = idle(10);
    bounds.max_open_tenants = NonZeroUsize::new(1);
    let got = to_close(&[open(1, 99, false), open(2, 98, false)], NOW, bounds);
    assert_eq!(got, vec![t(1), t(2)], "each once, oldest first");
}

#[test]
fn over_the_cap_with_every_other_store_held_closes_only_the_free_ones() {
    let got = to_close(
        &[open(1, 90, true), open(2, 80, false), open(3, 70, true)],
        NOW,
        cap(1),
    );
    assert_eq!(
        got,
        vec![t(2)],
        "the cap is passed while the held ones stay"
    );
}

#[test]
fn a_thousand_open_at_a_cap_of_one_close_all_but_the_newest() {
    let open: Vec<Open> = (0..1000u16)
        .map(|i| Open {
            id: TenantId(i.to_be_bytes().repeat(8).try_into().expect("16 bytes")),
            last_used: NOW - time::Duration::seconds(i64::from(i)),
            in_use: false,
        })
        .collect();
    let got = to_close(&open, NOW, cap(1));
    assert_eq!(got.len(), 999, "one stays open");
    assert!(
        !got.contains(&open[0].id),
        "the most recently used is the one kept"
    );
    assert_eq!(got[0], open[999].id, "the oldest goes first");
}

#[test]
fn no_open_store_closes_nothing() {
    assert!(
        to_close(&[], NOW, cap(1).with_idle(1)).is_empty(),
        "nothing to close"
    );
}

// A registry keeping to the bounds. Success.

#[test]
fn an_idle_store_closes_and_the_next_request_opens_it_again() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    let (found, body) = vcon(UUID, "kept");
    f.tenants
        .store(id)
        .expect("store")
        .create(&caller(), &found, &body)
        .expect("stored");
    f.tenants.set_cache_bounds(idle(900));
    later(&f, 901);
    assert_eq!(
        f.tenants.close_idle(),
        Closed {
            closed: 1,
            failed: 0
        },
        "the idle Store closed"
    );
    assert_eq!(open_count(&f.tenants), 0, "no Store is left open");
    let again = f.tenants.store(id).expect("opens again");
    assert_eq!(
        again.get(&caller(), found.uuid).expect("reads").body,
        body,
        "the reopened Store reads what was stored"
    );
}

#[test]
fn an_open_past_the_cap_closes_the_least_recently_used() {
    let f = fixture();
    let ids = made(&f.tenants, 3);
    f.tenants.set_cache_bounds(cap(2));
    drop(f.tenants.store(ids[0]).expect("0"));
    later(&f, 1);
    drop(f.tenants.store(ids[1]).expect("1"));
    later(&f, 2);
    drop(f.tenants.store(ids[0]).expect("0 again"));
    later(&f, 3);
    drop(f.tenants.store(ids[2]).expect("2"));
    let stores = f.tenants.stores();
    assert!(stores.contains_key(&ids[0]), "0 was used last of the two");
    assert!(
        !stores.contains_key(&ids[1]),
        "1 was the least recently used"
    );
    assert!(stores.contains_key(&ids[2]), "2 was just opened");
}

#[test]
fn a_store_used_within_the_bound_stays_open() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    f.tenants.set_cache_bounds(idle(900));
    drop(f.tenants.store(id).expect("opened"));
    later(&f, 800);
    drop(f.tenants.store(id).expect("used"));
    later(&f, 1600);
    assert_eq!(f.tenants.close_idle(), Closed::default(), "used 800 s ago");
    assert_eq!(open_count(&f.tenants), 1, "still open");
}

#[test]
fn without_bounds_a_store_stays_open() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    let first = f.tenants.store(id).expect("opened");
    drop(f.tenants.store(id).expect("used"));
    later(&f, 10 * 365 * 86_400);
    assert_eq!(f.tenants.close_idle(), Closed::default(), "no bound set");
    assert!(
        Arc::ptr_eq(&first, &f.tenants.store(id).expect("the same")),
        "the same Store, as before bounds existed"
    );
}

#[test]
fn the_bounds_read_back_as_set() {
    let f = fixture();
    assert_eq!(
        f.tenants.cache_bounds(),
        CacheBounds::default(),
        "none unless set"
    );
    let bounds = cap(64).with_idle(900);
    f.tenants.set_cache_bounds(bounds);
    assert_eq!(f.tenants.cache_bounds(), bounds, "as set");
}

#[test]
fn a_closed_store_is_gone_and_its_keys_with_it() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    let weak = Arc::downgrade(&f.tenants.store(id).expect("opened"));
    f.tenants.set_cache_bounds(idle(1));
    later(&f, 2);
    assert_eq!(f.tenants.close_idle().closed, 1, "closed");
    assert!(
        weak.upgrade().is_none(),
        "no handle is left, so the Store's key pages were zeroed as they dropped (envelope/locked.rs)"
    );
}

#[test]
fn a_reopened_store_is_a_new_store() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    let first = Arc::downgrade(&f.tenants.store(id).expect("opened"));
    f.tenants.set_cache_bounds(idle(1));
    later(&f, 2);
    f.tenants.close_idle();
    let second = f.tenants.store(id).expect("opens again");
    assert!(first.upgrade().is_none(), "the first is gone");
    assert_eq!(Arc::strong_count(&second), 2, "the map and this handle");
}

#[test]
fn a_tenant_rekeyed_after_its_store_closed_opens_under_the_new_key() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    let (found, body) = vcon(UUID, "kept");
    f.tenants
        .store(id)
        .expect("store")
        .create(&caller(), &found, &body)
        .expect("stored");
    f.tenants.set_cache_bounds(idle(1));
    later(&f, 2);
    assert_eq!(f.tenants.close_idle().closed, 1, "closed");
    f.tenants.rekey_tenant(Actor::Cli, id).expect("rekeyed");
    assert_eq!(
        f.tenants
            .store(id)
            .expect("opens")
            .get(&caller(), found.uuid)
            .expect("reads")
            .body,
        body,
        "read under the new key"
    );
}

// A registry keeping to the bounds. Failure.

#[test]
fn a_close_whose_sync_failed_is_counted_and_the_store_still_drops() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    let store = f.tenants.store(id).expect("opened");
    let weak = Arc::downgrade(&store);
    drop(store);
    f.tenants
        .hooks
        .close_results
        .lock()
        .expect("hook")
        .push(Err(crate::store::StoreError::Io));
    f.tenants.set_cache_bounds(idle(1));
    later(&f, 2);
    assert_eq!(
        f.tenants.close_idle(),
        Closed {
            closed: 1,
            failed: 1
        },
        "the failed sync is reported, not lost"
    );
    assert!(weak.upgrade().is_none(), "dropped all the same");
}

/// Every acknowledged write waited for its own syncs before its answer
/// (a catalog commit, backend/local.rs `commit`; an object, `put`), so a
/// close only reports: a failed close loses nothing a request was told
/// is stored, even through a crash right after it.
#[test]
fn a_write_acknowledged_before_a_failed_close_survives_a_crash() {
    let mut f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    let (found, body) = vcon(UUID, "acknowledged");
    f.tenants
        .store(id)
        .expect("store")
        .create(&caller(), &found, &body)
        .expect("acknowledged");
    f.tenants
        .hooks
        .close_results
        .lock()
        .expect("hook")
        .push(Err(crate::store::StoreError::Io));
    f.tenants.set_cache_bounds(idle(1));
    later(&f, 2);
    assert_eq!(f.tenants.close_idle().failed, 1, "the close failed");
    f.restart();
    assert_eq!(
        f.tenants
            .store(id)
            .expect("opens after the crash")
            .get(&caller(), found.uuid)
            .expect("still there")
            .body,
        body,
        "the acknowledged vCon reads back"
    );
}

#[test]
fn a_tenant_being_removed_is_not_closed_and_still_refuses_requests() {
    let f = fixture();
    let ids = made(&f.tenants, 2);
    drop(f.tenants.store(ids[1]).expect("opened"));
    f.tenants.close(ids[0]);
    f.tenants.set_cache_bounds(idle(1));
    later(&f, 2);
    assert_eq!(f.tenants.close_idle().closed, 1, "only the open one");
    assert_eq!(
        f.tenants.store(ids[0]).err(),
        Some(TenantError::Closing),
        "the closing tenant still refuses"
    );
}

#[test]
fn an_open_that_fails_closes_no_other_store() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    drop(f.tenants.store(id).expect("opened"));
    f.tenants.set_cache_bounds(cap(1));
    later(&f, 5);
    assert_eq!(
        f.tenants.store(TenantId::generate()).err(),
        Some(TenantError::NotFound),
        "no such tenant"
    );
    assert!(f.tenants.stores().contains_key(&id), "the open Store stays");
}

#[test]
fn a_removed_tenant_is_not_opened_again_by_a_close() {
    let f = fixture();
    let ids = made(&f.tenants, 2);
    drop(f.tenants.store(ids[0]).expect("opened"));
    f.tenants
        .remove(Actor::Cli, ids[0], Removal::Empty)
        .expect("removed");
    f.tenants.set_cache_bounds(cap(1).with_idle(1));
    later(&f, 2);
    f.tenants.close_idle();
    assert_eq!(
        f.tenants.store(ids[0]).err(),
        Some(TenantError::NotFound),
        "a removed tenant stays removed"
    );
}

#[test]
fn a_closed_store_of_a_removed_tenant_reads_nothing_back() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    drop(f.tenants.store(id).expect("opened"));
    f.tenants.set_cache_bounds(idle(1));
    later(&f, 2);
    assert_eq!(f.tenants.close_idle().closed, 1, "closed");
    f.tenants
        .remove(Actor::Cli, id, Removal::Empty)
        .expect("removed");
    assert_eq!(
        f.tenants.store(id).err(),
        Some(TenantError::NotFound),
        "the removal of a closed tenant leaves no Store to reopen"
    );
}

// A registry keeping to the bounds. Edge.

#[test]
fn a_held_store_is_left_open_until_its_handle_drops() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    let held = f.tenants.store(id).expect("opened");
    f.tenants.set_cache_bounds(idle(1));
    later(&f, 2);
    assert_eq!(
        f.tenants.close_idle(),
        Closed::default(),
        "held: not closed"
    );
    let (found, body) = vcon(UUID, "while held");
    held.create(&caller(), &found, &body)
        .expect("the holder keeps working");
    drop(held);
    assert_eq!(f.tenants.close_idle().closed, 1, "closed on the next pass");
}

#[test]
fn a_cap_of_one_never_closes_the_store_being_opened() {
    let f = fixture();
    let ids = made(&f.tenants, 2);
    f.tenants.set_cache_bounds(cap(1));
    drop(f.tenants.store(ids[0]).expect("0"));
    let one = f.tenants.store(ids[1]).expect("1");
    let stores = f.tenants.stores();
    assert!(stores.contains_key(&ids[1]), "the one opened stays");
    assert!(!stores.contains_key(&ids[0]), "the other went");
    drop(stores);
    drop(one);
}

#[test]
fn concurrent_opens_at_the_cap_keep_to_it() {
    let f = fixture();
    let ids = made(&f.tenants, 8);
    f.tenants.set_cache_bounds(cap(2));
    let start = Barrier::new(ids.len());
    std::thread::scope(|s| {
        for id in &ids {
            let (tenants, start) = (&f.tenants, &start);
            s.spawn(move || {
                start.wait();
                for _ in 0..5 {
                    let store = tenants.store(*id).expect("opens");
                    store.counts().expect("reads");
                }
            });
        }
    });
    // Opens past the cap while the others were held left them open; the
    // next pass, with no handle held, trims to the cap.
    f.tenants.close_idle();
    assert_eq!(
        open_count(&f.tenants),
        2,
        "the cap's worth stays open once no handle is held"
    );
}

#[test]
fn a_reopen_racing_an_idle_close_always_gets_a_working_store() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    let (found, body) = vcon(UUID, "raced");
    f.tenants
        .store(id)
        .expect("store")
        .create(&caller(), &found, &body)
        .expect("stored");
    f.tenants.set_cache_bounds(idle(0));
    let closed = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                closed.fetch_add(
                    f.tenants.close_idle().closed,
                    std::sync::atomic::Ordering::Relaxed,
                );
            }
        });
        // Each round takes the Store, reads, and lets it go: a close
        // can come between any two rounds, and the next opens afresh. A
        // round takes some milliseconds; 500 bound the test to seconds.
        for _ in 0..500 {
            if closed.load(std::sync::atomic::Ordering::Relaxed) >= 5 {
                break;
            }
            let store = f.tenants.store(id).expect("opens");
            assert_eq!(
                store.get(&caller(), found.uuid).expect("reads").body,
                body,
                "every handle reads what was stored"
            );
            drop(store);
            std::thread::yield_now();
        }
        done.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    assert!(
        closed.load(std::sync::atomic::Ordering::Relaxed) >= 5,
        "closes ran between the reads"
    );
}

#[test]
fn an_eviction_during_a_rekey_leaves_both_tenants_readable() {
    let f = fixture();
    let ids = made(&f.tenants, 2);
    let (found, body) = vcon(UUID, "rekeyed");
    for id in &ids {
        f.tenants
            .store(*id)
            .expect("store")
            .create(&caller(), &found, &body)
            .expect("stored");
    }
    f.tenants.set_cache_bounds(cap(1).with_idle(0));
    std::thread::scope(|s| {
        s.spawn(|| {
            for _ in 0..20 {
                f.tenants.close_idle();
                drop(f.tenants.store(ids[1]).expect("the other opens"));
            }
        });
        f.tenants.rekey_tenant(Actor::Cli, ids[0]).expect("rekeyed");
    });
    for id in &ids {
        assert_eq!(
            f.tenants
                .store(*id)
                .expect("opens")
                .get(&caller(), found.uuid)
                .expect("reads")
                .body,
            body,
            "each tenant reads back after the rekey"
        );
    }
}

#[test]
fn a_close_during_a_long_operation_waits_for_it() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    f.tenants.set_cache_bounds(idle(0));
    let started = Barrier::new(2);
    let checked = Barrier::new(2);
    std::thread::scope(|s| {
        s.spawn(|| {
            let store = f.tenants.store(id).expect("opens");
            started.wait();
            checked.wait();
            for i in 0..5u8 {
                let (found, body) =
                    vcon(&format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc4{i}"), "long");
                store
                    .create(&caller(), &found, &body)
                    .expect("the operation keeps its Store");
            }
        });
        started.wait();
        // Read before the barrier and asserted after it, so a failure
        // cannot leave the operation's thread waiting at the barrier.
        let during = f.tenants.close_idle();
        checked.wait();
        assert_eq!(
            during,
            Closed::default(),
            "the Store an operation holds is not closed under it"
        );
    });
    assert_eq!(f.tenants.close_idle().closed, 1, "closed once it ended");
}

#[test]
fn ten_tenants_at_a_cap_of_one_keep_one_open() {
    // Ten, on the real file system: each create and open syncs its catalog
    // (SQLite synchronous=FULL), so the run time follows the host's disk. A
    // hundred passed in 1 to 6 s and failed nextest's 180 s once under a
    // busy disk (2026-12-01). The rule over a thousand is
    // a_thousand_open_at_a_cap_of_one_close_all_but_the_newest, and the
    // scale harness opens a thousand tenants through a server.
    let dir = tempfile::tempdir().expect("a directory");
    let tenants = Tenants::open(
        dir.path(),
        Key::generate().expect("a master key"),
        Arc::new(crate::fs::OsFs),
        Arc::new(crate::clock::ManualClock::at(NOW)),
    )
    .expect("opens");
    let ids = made(&tenants, 10);
    tenants.set_cache_bounds(cap(1));
    for id in &ids {
        drop(tenants.store(*id).expect("opens"));
    }
    assert_eq!(open_count(&tenants), 1, "one of ten stays open");
    assert!(
        tenants.stores().contains_key(&ids[9]),
        "the last one opened"
    );
}

#[test]
fn a_close_pass_with_no_open_store_does_nothing() {
    let f = fixture();
    made(&f.tenants, 3);
    f.tenants.set_cache_bounds(cap(1).with_idle(0));
    assert_eq!(f.tenants.close_idle(), Closed::default(), "nothing open");
}

impl CacheBounds {
    /// These bounds with `idle_close_after` set to `secs`.
    fn with_idle(mut self, secs: u64) -> CacheBounds {
        self.idle_close_after = Some(Duration::from_secs(secs));
        self
    }
}

// Background jobs.

/// One tick of the checkpoint job, as `serve` runs it each minute.
fn tick(tenants: &Tenants) -> super::checkpoint::TickReport {
    tenants.checkpoint_tick(
        Duration::from_secs(60),
        crate::audit::checkpoint::SignatureScheme::Ed25519,
        None,
        &|| false,
    )
}

#[test]
fn the_checkpoint_job_does_not_keep_an_idle_tenant_open() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    drop(f.tenants.store(id).expect("a request"));
    f.tenants.set_cache_bounds(idle(900));
    let mut closed = 0;
    for minute in 1..=15 {
        later(&f, minute * 60);
        assert_eq!(tick(&f.tenants).failed, 0, "the tick at minute {minute}");
        closed += f.tenants.close_idle().closed;
    }
    assert_eq!(closed, 1, "closed 900 s after its last request");
    assert_eq!(open_count(&f.tenants), 0, "its keys are out of memory");
}

#[test]
fn the_checkpoint_job_leaves_a_closed_tenant_at_rest_closed() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    drop(f.tenants.store(id).expect("a request"));
    f.tenants.set_cache_bounds(idle(1));
    // The log is covered, the Store closes, and one more visit finds
    // nothing to do.
    for minute in 1..=3 {
        later(&f, minute * 60);
        tick(&f.tenants);
        f.tenants.close_idle();
    }
    let opens = f.tenants.opens_for_test();
    for minute in 4..=9 {
        later(&f, minute * 60);
        assert_eq!(tick(&f.tenants).failed, 0, "the tick at minute {minute}");
        f.tenants.close_idle();
    }
    assert_eq!(
        f.tenants.opens_for_test(),
        opens,
        "no tick opened the tenant again"
    );
}

#[test]
fn a_record_another_process_wrote_to_a_closed_tenant_is_covered() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    drop(f.tenants.store(id).expect("a request"));
    f.tenants.set_cache_bounds(idle(1));
    for minute in 1..=5 {
        later(&f, minute * 60);
        tick(&f.tenants);
        f.tenants.close_idle();
    }
    let newest = |tenants: &Tenants| {
        tenants
            .store(id)
            .expect("opens")
            .newest_checkpoint()
            .expect("reads")
            .map_or(0, |(n, _)| n)
    };
    // A command beside the server, in a process of its own.
    let beside = Tenants::open_beside(f.dir.path(), f.master_key(), f.fs.clone(), f.clock.clone())
        .expect("opens beside");
    let before = newest(&beside);
    let (found, body) = vcon(UUID, "beside");
    beside
        .store(id)
        .expect("its store")
        .create(&caller(), &found, &body)
        .expect("stored");
    later(&f, 360);
    assert_eq!(
        tick(&f.tenants).made,
        1,
        "the log changed, so it is visited"
    );
    assert!(newest(&beside) > before, "and the new record is covered");
}

#[test]
fn a_store_a_job_opened_closes_as_the_job_leaves_it() {
    let f = fixture();
    let ids = made(&f.tenants, 3);
    f.tenants.set_cache_bounds(cap(1));
    drop(f.tenants.store(ids[0]).expect("a request"));
    f.tenants
        .rotation_backlog()
        .expect("a job over every tenant");
    assert!(
        f.tenants.is_open(ids[0]),
        "the tenant requests use keeps its place"
    );
    assert_eq!(open_count(&f.tenants), 1, "the others were closed again");
}

#[test]
fn a_store_a_request_takes_from_a_job_stays_open() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    f.tenants.set_cache_bounds(idle(900));
    f.tenants
        .for_job(id, |_| drop(f.tenants.store(id).expect("a request")))
        .expect("the job");
    assert!(f.tenants.is_open(id), "used by a request meanwhile");
}

#[test]
fn without_a_bound_a_job_leaves_its_store_open() {
    let f = fixture();
    let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
    f.tenants.for_job(id, |_| ()).expect("the job");
    assert!(f.tenants.is_open(id), "as before bounds existed");
}
