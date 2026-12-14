// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rate and quota rules, driven with their own clock.

use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use super::{
    KEPT, KeyId, Limit, MOST, Over, Quota, Rate, Rates, Refused, TenantId, Usage, fits,
    retry_after_ms, retry_after_seconds, take,
};

const SECOND: Duration = Duration::from_secs(1);

fn rate(per_second: u32, burst: u32) -> Rate {
    Rate { per_second, burst }
}

fn key(n: u8) -> KeyId {
    KeyId([n; 8])
}

fn tenant(n: u8) -> TenantId {
    TenantId([n; 16])
}

// Success.

#[test]
fn a_full_bucket_takes_its_burst_at_one_instant() {
    let now = Instant::now();
    let mut tat = None;
    for n in 1..=5 {
        assert_eq!(
            take(&mut tat, rate(1, 5), now),
            Ok(()),
            "request {n} of a burst of 5 is taken"
        );
    }
    assert!(
        take(&mut tat, rate(1, 5), now).is_err(),
        "the 6th request at the same instant is refused"
    );
}

#[test]
fn a_bucket_refills_at_its_rate() {
    let now = Instant::now();
    let mut tat = None;
    assert_eq!(
        take(&mut tat, rate(4, 1), now),
        Ok(()),
        "the first is taken"
    );
    assert!(
        take(&mut tat, rate(4, 1), now).is_err(),
        "a burst of 1 takes no second request at once"
    );
    let quarter = now + Duration::from_millis(250);
    assert_eq!(
        take(&mut tat, rate(4, 1), quarter),
        Ok(()),
        "at 4 a second one more is taken 250 ms later"
    );
    assert!(
        take(&mut tat, rate(4, 1), quarter + Duration::from_millis(249)).is_err(),
        "and not 1 ms before the next 250 ms have passed"
    );
}

#[test]
fn a_bucket_takes_its_rate_over_a_second() {
    let start = Instant::now();
    let mut tat = None;
    let mut taken = 0;
    for ms in 0..1000 {
        if take(&mut tat, rate(10, 1), start + Duration::from_millis(ms)).is_ok() {
            taken += 1;
        }
    }
    assert_eq!(
        taken, 10,
        "a request each millisecond for a second: 10 taken at 10 a second"
    );
}

#[test]
fn two_keys_of_one_tenant_have_their_own_key_buckets() {
    let rates = Rates::default();
    let now = Instant::now();
    let one = Some(rate(1, 1));
    assert_eq!(
        rates.admit(key(1), Some(tenant(1)), one, None, now),
        Ok(()),
        "key 1"
    );
    assert_eq!(
        rates.admit(key(2), Some(tenant(1)), one, None, now),
        Ok(()),
        "key 2 of the same tenant has its own bucket"
    );
    assert_eq!(
        rates
            .admit(key(1), Some(tenant(1)), one, None, now)
            .map_err(|r| r.limit),
        Err(Limit::Key),
        "key 1's bucket is empty"
    );
}

#[test]
fn two_tenants_have_their_own_tenant_buckets() {
    let rates = Rates::default();
    let now = Instant::now();
    let one = Some(rate(1, 1));
    assert_eq!(
        rates.admit(key(1), Some(tenant(1)), None, one, now),
        Ok(()),
        "tenant 1"
    );
    assert_eq!(
        rates.admit(key(2), Some(tenant(2)), None, one, now),
        Ok(()),
        "tenant 2 has its own bucket"
    );
    assert_eq!(
        rates
            .admit(key(3), Some(tenant(1)), None, one, now)
            .map_err(|r| r.limit),
        Err(Limit::Tenant),
        "tenant 1's bucket is shared by its other key and is empty"
    );
}

#[test]
fn an_operator_key_takes_from_its_key_bucket_only() {
    let rates = Rates::default();
    let now = Instant::now();
    let one = Some(rate(1, 1));
    assert_eq!(
        rates.admit(key(9), None, one, one, now),
        Ok(()),
        "the first is taken"
    );
    assert_eq!(
        rates
            .admit(key(9), None, one, one, now)
            .map_err(|r| r.limit),
        Err(Limit::Key),
        "an operator key has no tenant bucket to refuse it"
    );
    assert_eq!(rates.held(), 1, "one bucket, the key's, is held");
}

#[test]
fn no_rate_limits_nothing_and_holds_no_bucket() {
    let rates = Rates::default();
    let now = Instant::now();
    for n in 0..10_000 {
        assert_eq!(
            rates.admit(key(1), Some(tenant(1)), None, None, now),
            Ok(()),
            "request {n} with no rate is taken"
        );
    }
    assert_eq!(rates.held(), 0, "no rate, no bucket");
}

#[test]
fn a_session_takes_from_its_tenants_bucket() {
    let rates = Rates::default();
    let now = Instant::now();
    let one = Some(rate(1, 1));
    assert_eq!(
        rates.admit_session(tenant(1), one, now),
        Ok(()),
        "the session's first"
    );
    assert_eq!(
        rates
            .admit(key(1), Some(tenant(1)), None, one, now)
            .map_err(|r| r.limit),
        Err(Limit::Tenant),
        "a key of the tenant shares the bucket the session emptied"
    );
}

#[test]
fn a_write_within_the_quota_fits() {
    let usage = Usage {
        bytes: 100,
        versions: 3,
        vcons: 2,
    };
    let quota = Quota {
        bytes: Some(1000),
        vcons: Some(10),
    };
    assert_eq!(
        fits(usage, quota, 500, 1),
        Ok(()),
        "600 of 1000 bytes and 3 of 10 vCons"
    );
    assert_eq!(
        fits(usage, Quota::default(), u64::MAX, u64::MAX),
        Ok(()),
        "no quota"
    );
}

// Failure.

#[test]
fn a_refusal_by_the_tenant_charges_no_key_token() {
    let rates = Rates::default();
    let now = Instant::now();
    let (one, two) = (Some(rate(1, 1)), Some(rate(1, 2)));
    assert_eq!(
        rates.admit(key(1), Some(tenant(1)), None, one, now),
        Ok(()),
        "empties the tenant"
    );
    assert_eq!(
        rates
            .admit(key(2), Some(tenant(1)), two, one, now)
            .map_err(|r| r.limit),
        Err(Limit::Tenant),
        "the tenant refuses key 2"
    );
    // Key 2 still has both of its tokens: with no tenant rate, two pass.
    assert_eq!(
        rates.admit(key(2), Some(tenant(1)), two, None, now),
        Ok(()),
        "key 2's 1st token"
    );
    assert_eq!(
        rates.admit(key(2), Some(tenant(1)), two, None, now),
        Ok(()),
        "key 2's 2nd token"
    );
}

#[test]
fn a_refusal_by_the_key_charges_no_tenant_token() {
    let rates = Rates::default();
    let now = Instant::now();
    let one = Some(rate(1, 1));
    assert_eq!(
        rates.admit(key(1), Some(tenant(1)), one, None, now),
        Ok(()),
        "empties key 1"
    );
    assert_eq!(
        rates
            .admit(key(1), Some(tenant(1)), one, one, now)
            .map_err(|r| r.limit),
        Err(Limit::Key),
        "key 1 is refused by its own bucket"
    );
    assert_eq!(
        rates.admit(key(2), Some(tenant(1)), None, one, now),
        Ok(()),
        "the tenant's one token is still there for key 2"
    );
}

#[test]
fn a_refused_request_leaves_its_bucket_as_it_was() {
    let now = Instant::now();
    let mut tat = None;
    take(&mut tat, rate(1, 1), now).expect("the first is taken");
    let before = tat;
    for _ in 0..100 {
        assert!(take(&mut tat, rate(1, 1), now).is_err(), "refused");
    }
    assert_eq!(tat, before, "100 refusals do not move the bucket on");
    assert_eq!(
        take(&mut tat, rate(1, 1), now + SECOND),
        Ok(()),
        "a second later it takes again"
    );
}

#[test]
fn the_wait_is_until_the_next_token() {
    let now = Instant::now();
    let mut tat = None;
    take(&mut tat, rate(4, 1), now).expect("the first is taken");
    assert_eq!(
        take(&mut tat, rate(4, 1), now + Duration::from_millis(100)),
        Err(Duration::from_millis(150)),
        "100 ms into a 250 ms interval, 150 ms are left"
    );
}

#[test]
fn when_both_refuse_the_longer_wait_is_answered() {
    let rates = Rates::default();
    let now = Instant::now();
    let (fast, slow) = (Some(rate(10, 1)), Some(rate(1, 1)));
    rates
        .admit(key(1), Some(tenant(1)), fast, slow, now)
        .expect("the first");
    let refused = rates
        .admit(key(1), Some(tenant(1)), fast, slow, now)
        .expect_err("both buckets are empty");
    assert_eq!(
        refused,
        Refused {
            limit: Limit::Tenant,
            wait: SECOND
        },
        "the tenant's 1 s wait, not the key's 100 ms"
    );
}

#[test]
fn a_write_past_the_bytes_quota_does_not_fit() {
    let usage = Usage {
        bytes: 900,
        versions: 1,
        vcons: 1,
    };
    let quota = Quota {
        bytes: Some(1000),
        vcons: Some(10),
    };
    assert_eq!(
        fits(usage, quota, 101, 0),
        Err(Over::Bytes),
        "1001 of 1000 bytes"
    );
}

#[test]
fn a_write_past_the_vcons_quota_does_not_fit() {
    let usage = Usage {
        bytes: 0,
        versions: 10,
        vcons: 10,
    };
    let quota = Quota {
        bytes: None,
        vcons: Some(10),
    };
    assert_eq!(fits(usage, quota, 1, 1), Err(Over::Vcons), "11 of 10 vCons");
    assert_eq!(
        fits(usage, quota, 1, 0),
        Ok(()),
        "a replace adds no vCon and fits"
    );
}

#[test]
fn bytes_are_judged_before_vcons() {
    let usage = Usage {
        bytes: 10,
        versions: 1,
        vcons: 1,
    };
    let quota = Quota {
        bytes: Some(10),
        vcons: Some(1),
    };
    assert_eq!(
        fits(usage, quota, 1, 1),
        Err(Over::Bytes),
        "both passed: bytes is answered"
    );
}

// Edge.

#[test]
fn retry_after_rounds_up_to_whole_seconds_and_is_at_least_one() {
    for (wait, seconds) in [
        (Duration::ZERO, 1),
        (Duration::from_nanos(1), 1),
        (Duration::from_millis(999), 1),
        (SECOND, 1),
        (SECOND + Duration::from_nanos(1), 2),
        (Duration::from_secs(90), 90),
    ] {
        assert_eq!(
            retry_after_seconds(wait),
            seconds,
            "Retry-After for {wait:?}"
        );
    }
}

#[test]
fn retry_after_ms_rounds_up_and_is_at_least_one() {
    for (wait, millis) in [
        (Duration::ZERO, 1),
        (Duration::from_nanos(1), 1),
        (Duration::from_micros(1500), 2),
        (Duration::from_millis(250), 250),
        (Duration::MAX, u64::MAX),
    ] {
        assert_eq!(retry_after_ms(wait), millis, "retry_after_ms for {wait:?}");
    }
}

#[test]
fn a_clock_that_steps_back_grants_no_token() {
    let now = Instant::now() + Duration::from_secs(10);
    let mut tat = None;
    take(&mut tat, rate(1, 1), now).expect("the first");
    assert!(
        take(&mut tat, rate(1, 1), now - Duration::from_secs(5)).is_err(),
        "an earlier time is not a refill"
    );
}

#[test]
fn the_highest_rate_and_burst_do_not_overflow() {
    let now = Instant::now();
    let mut tat = None;
    for n in 0..1000 {
        assert_eq!(take(&mut tat, rate(MOST, MOST), now), Ok(()), "request {n}");
    }
    let mut slow = None;
    take(&mut slow, rate(1, MOST), now).expect("rate 1 with the highest burst");
    let mut tight = None;
    take(&mut tight, rate(MOST, 1), now).expect("the highest rate with burst 1");
    assert_eq!(
        take(&mut tight, rate(MOST, 1), now),
        Err(Duration::from_micros(1)),
        "a million a second waits one microsecond"
    );
}

#[test]
fn an_interval_is_rounded_up_so_the_rate_is_never_passed() {
    assert_eq!(
        rate(3, 1).interval(),
        Duration::from_nanos(333_333_334),
        "1 s / 3, rounded up"
    );
    assert_eq!(rate(1, 1).interval(), SECOND, "1 s / 1");
    assert_eq!(
        rate(MOST, 1).interval(),
        Duration::from_micros(1),
        "1 s / 1,000,000"
    );
}

#[test]
fn full_buckets_are_dropped_once_a_shard_is_large() {
    let rates = Rates::default();
    let now = Instant::now();
    let one = Some(rate(1, 1));
    // Operator keys whose first byte is the same go to one shard.
    for n in 0..=KEPT as u32 {
        let mut id = [0; 8];
        id[4..].copy_from_slice(&n.to_be_bytes());
        rates
            .admit(KeyId(id), None, one, None, now)
            .expect("a first request");
    }
    let held = rates.held();
    assert_eq!(held, KEPT + 1, "every bucket is held while none is full");
    let later = now + Duration::from_secs(2);
    rates
        .admit(key(0), None, one, None, later)
        .expect("a request a second later");
    assert_eq!(
        rates.held(),
        1,
        "the full buckets were dropped, the new one kept"
    );
    // A dropped bucket is a full one.
    rates
        .admit(KeyId([0, 0, 0, 0, 0, 0, 0, 1]), None, one, None, later)
        .expect("a dropped key starts full");
}

#[test]
fn a_bucket_with_burst_10_takes_exactly_10_of_64_racing_requests() {
    let rates = Arc::new(Rates::default());
    let barrier = Arc::new(Barrier::new(64));
    let now = Instant::now();
    let workers: Vec<_> = (0..64)
        .map(|_| {
            let (rates, barrier) = (rates.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                rates
                    .admit(key(1), Some(tenant(1)), None, Some(rate(1, 10)), now)
                    .is_ok()
            })
        })
        .collect();
    let taken = workers
        .into_iter()
        .map(|w| w.join().expect("a worker"))
        .filter(|&taken| taken)
        .count();
    assert_eq!(
        taken, 10,
        "64 racing requests on a burst of 10: exactly 10 taken"
    );
}

#[test]
fn a_write_that_exactly_fills_the_quota_fits_and_one_byte_more_does_not() {
    let usage = Usage {
        bytes: 999,
        versions: 1,
        vcons: 1,
    };
    let quota = Quota {
        bytes: Some(1000),
        vcons: None,
    };
    assert_eq!(
        fits(usage, quota, 1, 0),
        Ok(()),
        "999 + 1 is the quota, which is within it"
    );
    assert_eq!(
        fits(usage, quota, 2, 0),
        Err(Over::Bytes),
        "999 + 2 passes it"
    );
}

#[test]
fn usage_past_a_lowered_quota_refuses_even_an_empty_write() {
    let usage = Usage {
        bytes: 2000,
        versions: 5,
        vcons: 5,
    };
    let quota = Quota {
        bytes: Some(1000),
        vcons: None,
    };
    assert_eq!(
        fits(usage, quota, 0, 0),
        Err(Over::Bytes),
        "already past the quota"
    );
}

#[test]
fn sums_near_the_largest_count_do_not_wrap() {
    let usage = Usage {
        bytes: u64::MAX - 1,
        versions: 1,
        vcons: u64::MAX,
    };
    let quota = Quota {
        bytes: Some(u64::MAX),
        vcons: Some(u64::MAX),
    };
    assert_eq!(fits(usage, quota, 1, 0), Ok(()), "reaches u64::MAX exactly");
    assert_eq!(
        fits(usage, quota, 2, 0),
        Err(Over::Bytes),
        "a sum past u64::MAX does not wrap to fit"
    );
    assert_eq!(
        fits(usage, quota, 0, 1),
        Err(Over::Vcons),
        "vCons past u64::MAX do not wrap"
    );
}

#[test]
fn the_limit_names_are_the_problem_members() {
    assert_eq!(Limit::Key.as_str(), "key", "the key limit's name");
    assert_eq!(Limit::Tenant.as_str(), "tenant", "the tenant limit's name");
}
