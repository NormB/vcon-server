// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The wrap reserve on the local catalog: a write's wrap is covered by a
//! synced reservation in `key_use` before it is made, so a crash at any
//! point can leave wraps counted and never made, never one made and not
//! counted. The NIST SP 800-38D 8.3 limit (envelope::wrap_limit) acts on
//! the reserved count, and a reservation never crosses it.

use super::testing::vcon;
use super::tests::{Fixture, UUID, count, fixture, logged, restart};
use super::{Created, StoreError, WRAP_RESERVE};
use crate::backend::CommitError;
use crate::fs::Op;

const LIMIT: i64 = 1 << 32;

fn uuid(n: u32) -> String {
    format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
}

fn reserved(f: &Fixture) -> i64 {
    count(&f.store, "SELECT coalesce(sum(wraps), 0) FROM key_use")
}

/// The wraps made so far: each object written is one wrap of the key.
fn made(f: &Fixture) -> usize {
    f.fs.log()
        .iter()
        .filter(|op| matches!(op, Op::Write(p) if p.starts_with(&f.store.objects_dir)))
        .count()
}

fn create(f: &Fixture, n: u32) -> Result<Created, StoreError> {
    let (found, body) = vcon(&uuid(n), &format!("vcon {n}"));
    f.store.create(&f.caller, &found, &body)
}

/// The log of one create from now on.
fn create_log(f: &Fixture, n: u32) -> Vec<Op> {
    let before = f.fs.log().len();
    create(f, n).expect("created");
    f.fs.log()[before..].to_vec()
}

fn first(ops: &[Op], is: impl Fn(&Op) -> bool) -> Option<usize> {
    ops.iter().position(is)
}

/// A store whose key has `left` wraps before the limit, with no reserve
/// held (a restart drops it).
fn near_the_limit(left: i64) -> Fixture {
    let mut f = fixture();
    create(&f, 0).expect("created");
    f.store
        .conn()
        .execute_batch(&format!("UPDATE key_use SET wraps = {}", LIMIT - left))
        .expect("sets the count");
    restart(&mut f);
    f
}

// Success.

#[test]
fn a_first_create_syncs_its_reservation_before_its_object() {
    let f = fixture();
    let ops = create_log(&f, 1);
    let sync = first(&ops, |op| matches!(op, Op::SyncData(_))).expect("a WAL sync");
    let write = first(&ops, |op| matches!(op, Op::Write(_))).expect("the object");
    assert!(
        sync < write,
        "the reservation is synced before the wrap: {ops:?}"
    );
}

#[test]
fn a_first_create_reserves_a_whole_block() {
    let f = fixture();
    create(&f, 1).expect("created");
    assert_eq!(reserved(&f), WRAP_RESERVE as i64, "one block reserved");
}

#[test]
fn creates_within_a_block_reserve_nothing_more() {
    let f = fixture();
    for n in 0..WRAP_RESERVE as u32 {
        create(&f, n).expect("created");
    }
    assert_eq!(reserved(&f), WRAP_RESERVE as i64, "still one block");
    assert_eq!(made(&f), WRAP_RESERVE as usize, "a block of wraps made");
}

#[test]
fn a_create_past_a_block_reserves_the_next() {
    let f = fixture();
    for n in 0..=WRAP_RESERVE as u32 {
        create(&f, n).expect("created");
    }
    assert_eq!(reserved(&f), 2 * WRAP_RESERVE as i64, "two blocks");
}

#[test]
fn a_create_from_the_reserve_syncs_nothing_before_its_object() {
    let f = fixture();
    create(&f, 0).expect("created");
    let ops = create_log(&f, 1);
    let write = first(&ops, |op| matches!(op, Op::Write(_))).expect("the object");
    assert_eq!(
        first(&ops[..write], |op| matches!(op, Op::SyncData(_))),
        None,
        "no WAL sync before the object: {ops:?}"
    );
}

#[test]
fn a_replace_takes_its_wrap_from_the_reserve() {
    let f = fixture();
    let (found, body) = vcon(UUID, "first");
    let Ok(Created::New(old)) = f.store.create(&f.caller, &found, &body) else {
        panic!("stored")
    };
    let (_, newer) = vcon(UUID, "second");
    f.store
        .replace(&f.caller, old, &found, &newer)
        .expect("replaced");
    assert_eq!(reserved(&f), WRAP_RESERVE as i64, "one block for both");
}

#[test]
fn the_wraps_made_never_pass_the_wraps_reserved() {
    let mut f = fixture();
    for round in 0..3u32 {
        for n in 0..5 {
            create(&f, round * 100 + n).expect("created");
        }
        restart(&mut f);
        assert!(
            made(&f) as i64 <= reserved(&f),
            "round {round}: {} made, {} reserved",
            made(&f),
            reserved(&f)
        );
    }
}

// Failure.

#[test]
fn a_reservation_that_rolls_back_makes_no_wrap_and_credits_nothing() {
    let f = fixture();
    f.store.catalog.fail_commit(1, CommitError::RolledBack);
    assert_eq!(create(&f, 1), Err(StoreError::Io), "refused");
    assert_eq!(made(&f), 0, "no wrap made");
    assert_eq!(reserved(&f), 0, "nothing reserved");
    create(&f, 2).expect("the next create reserves anew");
    assert_eq!(reserved(&f), WRAP_RESERVE as i64, "one block");
}

#[test]
fn a_reservation_whose_sync_fails_makes_no_wrap() {
    let f = fixture();
    f.fs.fail_from(f.fs.log().len());
    assert_eq!(create(&f, 1), Err(StoreError::Io), "refused");
    assert_eq!(made(&f), 0, "no object written: {:?}", f.fs.log());
}

#[test]
fn a_reservation_whose_outcome_is_unknown_makes_no_wrap() {
    let mut f = fixture();
    f.store.catalog.fail_commit(1, CommitError::Unknown);
    assert_eq!(create(&f, 1), Err(StoreError::Io), "refused");
    assert_eq!(made(&f), 0, "no wrap made");
    restart(&mut f);
    create(&f, 2).expect("created after the restart");
    assert!(made(&f) as i64 <= reserved(&f), "covered");
}

#[test]
fn a_key_at_the_limit_refuses_and_reserves_nothing() {
    let f = near_the_limit(0);
    let before = made(&f);
    assert_eq!(create(&f, 1), Err(StoreError::LimitReached), "refused");
    assert_eq!(made(&f), before, "no wrap made");
    assert_eq!(reserved(&f), LIMIT, "the count stays at the limit");
}

// Edge: the limit, a crash at every step.

#[test]
fn a_reservation_that_would_cross_the_limit_is_shrunk_to_it() {
    let f = near_the_limit(3);
    create(&f, 1).expect("created");
    assert_eq!(reserved(&f), LIMIT, "shrunk to the limit, never past it");
}

#[test]
fn a_shrunk_reservation_serves_its_wraps_and_then_refuses() {
    let f = near_the_limit(3);
    for n in 1..=3 {
        create(&f, n).expect("within the limit");
    }
    assert_eq!(create(&f, 4), Err(StoreError::LimitReached), "the limit");
    assert_eq!(reserved(&f), LIMIT, "never past the limit");
}

#[test]
fn one_wrap_left_is_reserved_and_made() {
    let f = near_the_limit(1);
    create(&f, 1).expect("the last wrap");
    assert_eq!(create(&f, 2), Err(StoreError::LimitReached), "then refused");
    assert_eq!(reserved(&f), LIMIT, "exactly the limit");
}

#[test]
fn a_restart_leaves_at_most_a_block_less_one_unused() {
    let mut f = fixture();
    create(&f, 1).expect("created");
    restart(&mut f);
    create(&f, 2).expect("created");
    let unused = reserved(&f) - made(&f) as i64;
    assert!(
        unused <= 2 * (WRAP_RESERVE as i64 - 1),
        "{unused} unused after one restart"
    );
    assert_eq!(
        reserved(&f),
        2 * WRAP_RESERVE as i64,
        "a new block after it"
    );
}

#[test]
fn a_crash_at_any_step_of_a_reserving_create_leaves_every_wrap_covered() {
    let steps = {
        let f = fixture();
        create_log(&f, 1).len()
    };
    for step in 0..=steps {
        let mut f = fixture();
        f.fs.fail_from(f.fs.log().len() + step);
        let _ = create(&f, 1);
        restart(&mut f);
        assert!(
            made(&f) as i64 <= reserved(&f),
            "step {step}: {} made, {} reserved",
            made(&f),
            reserved(&f)
        );
    }
}

// Concurrent writes on one store: a reservation under way is the only one.

/// A write that begins while another write's reservation waits for its
/// sync does not reserve a block of its own: it waits for that
/// reservation and takes its wrap from it.
#[test]
fn a_write_during_a_reservation_takes_its_wrap_from_it() {
    let f = fixture();
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let first = t.spawn(|| create(&f, 1));
        f.fs.await_held(1);
        let second = t.spawn(|| create(&f, 2));
        super::sync_tests::still_waiting(&second, "the second write waits while the sync is held");
        f.fs.release_syncs();
        assert!(
            first.join().expect("ends").is_ok(),
            "the first write is stored"
        );
        assert!(
            second.join().expect("ends").is_ok(),
            "the second write is stored"
        );
    });
    assert_eq!(
        reserved(&f),
        WRAP_RESERVE as i64,
        "one block for both writes"
    );
    assert_eq!(made(&f), 2, "two wraps made");
}

/// Eight first creates at once on a fresh store, its syncs held: the first
/// reserves a block and waits for that commit's sync holding the reserve,
/// so it is the one thread waiting for a sync; the other seven wait for the
/// reserve, not for syncs of their own. Once the sync is let go, every
/// create is answered within a bound, each wrap from that one block.
#[test]
fn concurrent_first_creates_wait_in_turn_behind_one_reservation() {
    const WRITERS: u32 = 8;
    let f = fixture();
    let f = &f;
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let writers: Vec<_> = (0..WRITERS)
            .map(|n| t.spawn(move || create(f, n)))
            .collect();
        f.fs.await_held(1);
        for writer in &writers {
            super::sync_tests::still_waiting(
                writer,
                "no answer while the reservation's sync is held",
            );
        }
        assert_eq!(
            f.store.sync_waiters(),
            1,
            "only the reservation waits for a sync; the other creates wait for the reserve"
        );
        f.fs.release_syncs();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for (n, writer) in writers.into_iter().enumerate() {
            while !writer.is_finished() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "create {n} answered within 20 s of the release"
                );
                std::thread::yield_now();
            }
            assert!(writer.join().expect("ends").is_ok(), "create {n} is stored");
        }
    });
    assert_eq!(reserved(f), WRAP_RESERVE as i64, "one block for all eight");
    assert_eq!(made(f), WRITERS as usize, "one wrap per create");
}

/// Eight first writes at once on a fresh store reserve one block between
/// them, so a crash after them leaves at most a block less eight unused.
#[test]
fn concurrent_first_writes_reserve_one_block() {
    let f = fixture();
    let f = &f;
    std::thread::scope(|t| {
        let writers: Vec<_> = (0..8u32).map(|n| t.spawn(move || create(f, n))).collect();
        for (n, writer) in writers.into_iter().enumerate() {
            assert!(writer.join().expect("ends").is_ok(), "write {n} is stored");
        }
    });
    assert_eq!(
        reserved(f),
        WRAP_RESERVE as i64,
        "one block for eight writes"
    );
    assert_eq!(made(f), 8, "eight wraps made");
}

/// However many writes run at once, the wraps counted and not made stay
/// under one block: the bound the encryption page states for a crash.
#[test]
fn concurrent_writes_leave_less_than_a_block_unused() {
    let f = fixture();
    let writes = WRAP_RESERVE as u32 + 5;
    std::thread::scope(|t| {
        let writers: Vec<_> = (0..8u32)
            .map(|w| {
                let f = &f;
                t.spawn(move || {
                    for n in (w..writes).step_by(8) {
                        create(f, n).expect("stored");
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().expect("a writer ends");
        }
    });
    let unused = reserved(&f) - made(&f) as i64;
    assert_eq!(made(&f), writes as usize, "every write made its wrap");
    assert!(
        (0..WRAP_RESERVE as i64).contains(&unused),
        "{unused} counted and not made, {} reserved",
        reserved(&f)
    );
}

/// A write waiting for a reservation whose sync then fails makes no wrap:
/// the reservation may be lost, and nothing else covers it.
#[test]
fn a_write_waiting_for_a_reservation_whose_sync_fails_makes_no_wrap() {
    let f = fixture();
    f.fs.hold_syncs();
    std::thread::scope(|t| {
        let first = t.spawn(|| create(&f, 1));
        f.fs.await_held(1);
        let second = t.spawn(|| create(&f, 2));
        super::sync_tests::still_waiting(&second, "the second write waits while the sync is held");
        f.fs.fail_syncs();
        assert_eq!(
            first.join().expect("ends"),
            Err(StoreError::Io),
            "first refused"
        );
        assert_eq!(
            second.join().expect("ends"),
            Err(StoreError::Io),
            "second refused"
        );
    });
    assert_eq!(made(&f), 0, "no wrap made: {:?}", f.fs.log());
}

#[test]
fn a_crash_at_any_step_of_a_create_from_the_reserve_leaves_every_wrap_covered() {
    let steps = {
        let f = fixture();
        create(&f, 0).expect("created");
        create_log(&f, 1).len()
    };
    for step in 0..=steps {
        let mut f = fixture();
        create(&f, 0).expect("created");
        f.fs.fail_from(f.fs.log().len() + step);
        let _ = create(&f, 1);
        restart(&mut f);
        assert!(
            made(&f) as i64 <= reserved(&f),
            "step {step}: {} made, {} reserved",
            made(&f),
            reserved(&f)
        );
    }
}

// The warning at half the limit (envelope::warn_on_crossing).

/// The words of the warning a tenant key's crossing logs.
const WARNING: &str = "a tenant key has made half the wraps it may make";

/// A store whose key has `counted` wraps, with no reserve held.
fn counted_at(counted: i64) -> Fixture {
    near_the_limit(LIMIT - counted)
}

#[test]
fn a_reservation_that_crosses_half_the_limit_logs_one_warning() {
    let f = counted_at(LIMIT / 2 - 1);
    let (created, log) = logged(|| create(&f, 1));
    created.expect("stored: the warning refuses nothing");
    assert_eq!(log.matches(WARNING).count(), 1, "one warning: {log}");
    assert!(log.contains("WARN"), "at warning level: {log}");
    assert!(
        log.contains(&format!("key={}", f.store.tenant_key.id())),
        "names the key: {log}"
    );
    assert!(
        log.contains(&format!("wraps={}", LIMIT / 2 - 1 + WRAP_RESERVE as i64)),
        "the count with the block: {log}"
    );
    assert!(log.contains("rekey tenant"), "names the rotation: {log}");
    assert!(
        !log.contains(&f.store.tenant.to_string()),
        "the tenant is not named: {log}"
    );
}

#[test]
fn a_reservation_that_ends_exactly_at_half_the_limit_warns() {
    let f = counted_at(LIMIT / 2 - WRAP_RESERVE as i64);
    let (created, log) = logged(|| create(&f, 1));
    created.expect("stored");
    assert_eq!(
        log.matches(WARNING).count(),
        1,
        "the block ends at 2^31: {log}"
    );
}

#[test]
fn a_reservation_that_ends_one_short_of_half_the_limit_logs_nothing() {
    let f = counted_at(LIMIT / 2 - WRAP_RESERVE as i64 - 1);
    let (created, log) = logged(|| create(&f, 1));
    created.expect("stored");
    assert_eq!(log.matches(WARNING).count(), 0, "below 2^31: {log}");
}

#[test]
fn a_key_far_from_the_limit_logs_nothing() {
    let f = fixture();
    let (created, log) = logged(|| {
        (0..=WRAP_RESERVE as u32)
            .map(|n| create(&f, n))
            .collect::<Result<Vec<_>, _>>()
    });
    created.expect("stored");
    assert_eq!(
        log.matches(WARNING).count(),
        0,
        "two blocks, no warning: {log}"
    );
}

#[test]
fn the_next_block_past_half_the_limit_logs_no_second_warning() {
    let f = counted_at(LIMIT / 2 - 1);
    let (_, first) = logged(|| create(&f, 1).expect("stored"));
    assert_eq!(first.matches(WARNING).count(), 1, "the crossing: {first}");
    let (created, log) = logged(|| {
        (2..=WRAP_RESERVE as u32 + 1)
            .map(|n| create(&f, n))
            .collect::<Result<Vec<_>, _>>()
    });
    created.expect("stored");
    assert_eq!(
        reserved(&f),
        LIMIT / 2 - 1 + 2 * WRAP_RESERVE as i64,
        "a second block was reserved"
    );
    assert_eq!(
        log.matches(WARNING).count(),
        0,
        "one line per crossing: {log}"
    );
}

#[test]
fn a_restart_past_half_the_limit_logs_no_second_warning() {
    let mut f = counted_at(LIMIT / 2 - 1);
    create(&f, 1).expect("stored");
    restart(&mut f);
    let (created, log) = logged(|| create(&f, 2));
    created.expect("stored");
    assert_eq!(log.matches(WARNING).count(), 0, "already past: {log}");
}

#[test]
fn a_replace_whose_reservation_crosses_half_the_limit_warns() {
    let mut f = fixture();
    let (found, body) = vcon(UUID, "first");
    let Ok(Created::New(first)) = f.store.create(&f.caller, &found, &body) else {
        panic!("stored")
    };
    f.store
        .conn()
        .execute_batch(&format!("UPDATE key_use SET wraps = {}", LIMIT / 2 - 1))
        .expect("sets the count");
    restart(&mut f);
    let (found, body) = vcon(UUID, "second");
    let (replaced, log) = logged(|| f.store.replace(&f.caller, first, &found, &body));
    replaced.expect("replaced");
    assert_eq!(
        log.matches(WARNING).count(),
        1,
        "the replace's block: {log}"
    );
}

#[test]
fn a_rewrap_that_crosses_half_the_limit_of_the_new_key_warns() {
    let f = fixture();
    create(&f, 1).expect("stored");
    let new = crate::envelope::Key::generate().expect("a key");
    f.store
        .conn()
        .execute(
            "INSERT INTO key_use (tenant_key_id, wraps) VALUES (?1, ?2)",
            rusqlite::params![new.id().bytes(), LIMIT / 2 - 1],
        )
        .expect("sets the new key's count");
    let (rewrapped, log) = logged(|| f.store.rewrap(&new, 10));
    assert_eq!(rewrapped, Ok(1), "the one data key rewrapped");
    assert_eq!(
        log.matches(WARNING).count(),
        1,
        "the new key crossed: {log}"
    );
    assert!(
        log.contains(&format!("key={}", new.id())),
        "names the new key: {log}"
    );
}
