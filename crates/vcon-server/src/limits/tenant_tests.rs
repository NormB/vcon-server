// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Per-tenant values: the change an operator sends, the rows the
//! registry keeps, the values in force, and the table every request reads
//! with its one refresh at a time.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use serde_json::json;

use super::{
    BadLimit, Gate, Limit, MOST, Name, Quota, Quotas, Rate, Refreshed, STALE, Setting, Table,
    TenantId, TenantLimits,
};
use crate::config::{QUOTA_MAX, RateLimits};

fn tenant(n: u8) -> TenantId {
    TenantId([n; 16])
}

fn rate(per_second: u32, burst: u32) -> Rate {
    Rate { per_second, burst }
}

fn server() -> RateLimits {
    RateLimits {
        key: Some(rate(50, 60)),
        tenant: Some(rate(100, 200)),
    }
}

fn changed(from: &TenantLimits, body: serde_json::Value) -> Result<TenantLimits, BadLimit> {
    from.changed(&body).map(|(after, _)| after)
}

fn with(f: impl FnOnce(&mut TenantLimits)) -> TenantLimits {
    let mut limits = TenantLimits::default();
    f(&mut limits);
    limits
}

// Success.

#[test]
fn a_tenant_rate_overrides_the_server_default_with_its_own_burst() {
    let limits = with(|l| l.rate = Some(Setting::Value(7)));
    let rates = limits.rates(server());
    assert_eq!(
        rates.tenant,
        Some(rate(7, 7)),
        "a rate with no burst of its own takes a burst of the rate"
    );
    assert_eq!(
        rates.key,
        Some(rate(50, 60)),
        "the key rate is the server's"
    );
}

#[test]
fn a_tenant_rate_and_burst_are_both_in_force() {
    let limits = with(|l| {
        l.rate = Some(Setting::Value(7));
        l.rate_burst = Some(Setting::Value(30));
    });
    assert_eq!(limits.rates(server()).tenant, Some(rate(7, 30)), "both set");
}

#[test]
fn a_tenant_key_rate_overrides_the_server_key_rate() {
    let limits = with(|l| {
        l.key_rate = Some(Setting::Value(3));
        l.key_burst = Some(Setting::Value(4));
    });
    let rates = limits.rates(server());
    assert_eq!(rates.key, Some(rate(3, 4)), "the tenant's key rate");
    assert_eq!(
        rates.tenant,
        Some(rate(100, 200)),
        "the server's tenant rate"
    );
}

#[test]
fn none_removes_the_server_rate_for_one_tenant() {
    let limits = with(|l| {
        l.rate = Some(Setting::Unlimited);
        l.key_rate = Some(Setting::Unlimited);
    });
    let rates = limits.rates(server());
    assert_eq!(rates.tenant, None, "no tenant rate");
    assert_eq!(rates.key, None, "no key rate");
}

#[test]
fn a_tenant_with_no_values_has_the_server_rates_and_quota() {
    let limits = TenantLimits::default();
    assert_eq!(limits.rates(server()), server(), "the server's rates");
    let quota = Quota {
        bytes: Some(10),
        vcons: Some(2),
    };
    assert_eq!(limits.quota(quota), quota, "the server's quota");
}

#[test]
fn a_tenant_quota_overrides_the_server_quota() {
    let limits = with(|l| {
        l.bytes = Some(Setting::Value(1_000));
        l.vcons = Some(Setting::Unlimited);
    });
    let quota = limits.quota(Quota {
        bytes: Some(10),
        vcons: Some(2),
    });
    assert_eq!(quota.bytes, Some(1_000), "the tenant's bytes");
    assert_eq!(quota.vcons, None, "none removes the vcons quota");
}

#[test]
fn a_tenant_quota_applies_on_a_server_that_sets_none() {
    let limits = with(|l| l.vcons = Some(Setting::Value(5)));
    let quota = limits.quota(Quota::default());
    assert_eq!(quota.vcons, Some(5), "a quota where the server has none");
    assert_eq!(quota.bytes, None, "bytes stay unlimited");
}

#[test]
fn a_change_sets_numbers_and_none_and_leaves_absent_members() {
    let before = with(|l| l.bytes = Some(Setting::Value(9)));
    let after = changed(&before, json!({"rate": 10, "vcons": "none"})).expect("taken");
    assert_eq!(after.rate, Some(Setting::Value(10)), "rate set");
    assert_eq!(after.vcons, Some(Setting::Unlimited), "vcons removed");
    assert_eq!(
        after.bytes,
        Some(Setting::Value(9)),
        "an absent member is left"
    );
}

#[test]
fn null_returns_a_value_to_the_server_default() {
    let before = with(|l| l.bytes = Some(Setting::Value(9)));
    let (after, changes) = before.changed(&json!({"bytes": null})).expect("taken");
    assert_eq!(after.bytes, None, "back to the server's");
    assert_eq!(changes, vec![(Name::Bytes, None)], "one row to delete");
}

#[test]
fn the_changes_name_each_member_the_body_sets() {
    let (_, changes) = TenantLimits::default()
        .changed(&json!({"key_rate": 5, "key_burst": 6, "bytes": "none"}))
        .expect("taken");
    assert_eq!(
        changes,
        vec![
            (Name::KeyRate, Some(Setting::Value(5))),
            (Name::KeyBurst, Some(Setting::Value(6))),
            (Name::Bytes, Some(Setting::Unlimited)),
        ],
        "in the order of the names"
    );
}

#[test]
fn rows_and_values_go_both_ways() {
    let limits = with(|l| {
        l.rate = Some(Setting::Value(10));
        l.rate_burst = Some(Setting::Value(20));
        l.bytes = Some(Setting::Unlimited);
    });
    let rows = limits.rows();
    assert_eq!(
        rows,
        vec![
            ("rate".to_owned(), "10".to_owned()),
            ("rate_burst".to_owned(), "20".to_owned()),
            ("bytes".to_owned(), "none".to_owned()),
        ],
        "one row a value, in the order of the names"
    );
    assert_eq!(TenantLimits::from_rows(&rows), Ok(limits), "read back");
}

#[test]
fn every_name_reads_back_from_its_text() {
    for name in Name::ALL {
        assert_eq!(Name::parse(name.as_str()), Some(name), "{}", name.as_str());
    }
    assert_eq!(Name::ALL.len(), 6, "six values a tenant may have");
}

#[test]
fn the_view_names_each_value_and_its_source() {
    let limits = with(|l| {
        l.rate = Some(Setting::Value(10));
        l.vcons = Some(Setting::Unlimited);
    });
    let view = limits.to_json(
        server(),
        Quota {
            bytes: Some(4_096),
            vcons: Some(3),
        },
    );
    assert_eq!(
        view["rate"],
        json!({"value": 10, "source": "tenant"}),
        "{view}"
    );
    assert_eq!(
        view["rate_burst"],
        json!({"value": 10, "source": "tenant"}),
        "{view}"
    );
    assert_eq!(
        view["key_rate"],
        json!({"value": 50, "source": "server"}),
        "{view}"
    );
    assert_eq!(
        view["key_burst"],
        json!({"value": 60, "source": "server"}),
        "{view}"
    );
    assert_eq!(
        view["bytes"],
        json!({"value": 4_096, "source": "server"}),
        "{view}"
    );
    assert_eq!(
        view["vcons"],
        json!({"value": null, "source": "tenant"}),
        "{view}"
    );
}

#[test]
fn a_local_change_is_in_force_at_once() {
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    let limits = with(|l| l.bytes = Some(Setting::Value(5)));
    table.put(tenant(1), limits);
    let (found, refresh) = table.of(tenant(1), now);
    assert_eq!(found, limits, "the change, with no reload");
    assert!(refresh.is_none(), "a fresh table starts no refresh");
}

#[test]
fn a_refresh_replaces_the_table() {
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    let (_, refresh) = table.of(tenant(1), now + STALE);
    let refresh = refresh.expect("a stale table starts one");
    let limits = with(|l| l.vcons = Some(Setting::Value(2)));
    let outcome = refresh.finish(Ok(HashMap::from([(tenant(1), limits)])), now + STALE);
    assert_eq!(outcome, Refreshed::Replaced, "the new rows are in force");
    assert_eq!(
        table.of(tenant(1), now + STALE).0,
        limits,
        "read from the table"
    );
}

#[test]
fn a_removed_tenant_has_no_values_left() {
    let now = Instant::now();
    let limits = with(|l| l.rate = Some(Setting::Value(1)));
    let table = Arc::new(Table::new(HashMap::from([(tenant(1), limits)]), now));
    table.remove(tenant(1));
    assert_eq!(table.of(tenant(1), now).0, TenantLimits::default(), "gone");
}

// Failure.

#[test]
fn a_body_that_is_not_an_object_is_refused() {
    for body in [json!([]), json!(3), json!("rate"), json!(null)] {
        assert_eq!(
            changed(&TenantLimits::default(), body.clone()),
            Err(BadLimit::NotAnObject),
            "{body}"
        );
    }
}

#[test]
fn an_unknown_member_is_refused_by_name() {
    assert_eq!(
        changed(&TenantLimits::default(), json!({"rate": 1, "speed": 2})),
        Err(BadLimit::UnknownName),
        "speed is no limit"
    );
}

#[test]
fn a_rate_of_zero_or_past_the_bound_is_refused() {
    for value in [json!(0), json!(u64::from(MOST) + 1), json!(-1), json!(1.5)] {
        assert_eq!(
            changed(&TenantLimits::default(), json!({"rate": value})),
            Err(BadLimit::BadValue(Name::Rate)),
            "{value}"
        );
    }
}

#[test]
fn a_quota_of_zero_or_past_the_bound_is_refused() {
    for value in [json!(0), json!(QUOTA_MAX + 1), json!("lots"), json!(true)] {
        assert_eq!(
            changed(&TenantLimits::default(), json!({"bytes": value})),
            Err(BadLimit::BadValue(Name::Bytes)),
            "{value}"
        );
    }
}

#[test]
fn a_burst_without_a_rate_of_the_tenant_is_refused() {
    assert_eq!(
        changed(&TenantLimits::default(), json!({"rate_burst": 5})),
        Err(BadLimit::BurstWithoutRate(Name::RateBurst)),
        "the server's rate is not the tenant's"
    );
    assert_eq!(
        changed(&TenantLimits::default(), json!({"key_burst": 5})),
        Err(BadLimit::BurstWithoutRate(Name::KeyBurst)),
        "the same for a key burst"
    );
}

#[test]
fn a_burst_with_no_limit_is_refused() {
    assert_eq!(
        changed(
            &TenantLimits::default(),
            json!({"rate": 5, "rate_burst": "none"})
        ),
        Err(BadLimit::BadValue(Name::RateBurst)),
        "a burst is a number"
    );
}

#[test]
fn a_rate_returned_to_the_default_under_its_burst_is_refused() {
    let before = with(|l| {
        l.rate = Some(Setting::Value(5));
        l.rate_burst = Some(Setting::Value(9));
    });
    assert_eq!(
        changed(&before, json!({"rate": null})),
        Err(BadLimit::BurstWithoutRate(Name::RateBurst)),
        "the burst would be left without its rate"
    );
    assert_eq!(
        changed(&before, json!({"rate": "none"})),
        Err(BadLimit::BurstWithoutRate(Name::RateBurst)),
        "a burst of no rate"
    );
}

#[test]
fn a_refused_change_leaves_the_values_as_they_were() {
    let before = with(|l| l.bytes = Some(Setting::Value(9)));
    let copy = before;
    assert!(
        before.changed(&json!({"bytes": 1, "vcons": 0})).is_err(),
        "vcons 0 is refused"
    );
    assert_eq!(before, copy, "nothing changed");
}

#[test]
fn a_row_the_server_cannot_read_is_refused() {
    let rows = [("rate".to_owned(), "ten".to_owned())];
    assert_eq!(
        TenantLimits::from_rows(&rows),
        Err(BadLimit::BadValue(Name::Rate)),
        "not a number"
    );
    let rows = [("speed".to_owned(), "1".to_owned())];
    assert_eq!(
        TenantLimits::from_rows(&rows),
        Err(BadLimit::UnknownName),
        "no such name"
    );
    let rows = [("vcons".to_owned(), "0".to_owned())];
    assert_eq!(
        TenantLimits::from_rows(&rows),
        Err(BadLimit::BadValue(Name::Vcons)),
        "out of bounds as stored"
    );
}

#[test]
fn a_reload_error_keeps_the_old_table_and_says_so_once() {
    let now = Instant::now();
    let limits = with(|l| l.bytes = Some(Setting::Value(5)));
    let table = Arc::new(Table::new(HashMap::from([(tenant(1), limits)]), now));
    let first = table.of(tenant(1), now + STALE).1.expect("stale");
    assert_eq!(
        first.finish(Err(()), now + STALE),
        Refreshed::Kept { first: true },
        "the first failure is logged"
    );
    assert_eq!(
        table.of(tenant(1), now + STALE).0,
        limits,
        "the old values stay"
    );
    let second = table
        .of(tenant(1), now + STALE * 2)
        .1
        .expect("retried after the interval");
    assert_eq!(
        second.finish(Err(()), now + STALE * 2),
        Refreshed::Kept { first: false },
        "a failure that goes on is not logged again"
    );
    let third = table
        .of(tenant(1), now + STALE * 3)
        .1
        .expect("retried again");
    assert_eq!(
        third.finish(Ok(HashMap::new()), now + STALE * 3),
        Refreshed::Replaced,
        "back"
    );
    let fourth = table.of(tenant(1), now + STALE * 4).1.expect("stale again");
    assert_eq!(
        fourth.finish(Err(()), now + STALE * 4),
        Refreshed::Kept { first: true },
        "a new failure after a success is logged"
    );
}

#[test]
fn a_failed_reload_is_not_retried_before_the_interval() {
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    let refresh = table.of(tenant(1), now + STALE).1.expect("stale");
    refresh.finish(Err(()), now + STALE);
    assert!(
        table.of(tenant(1), now + STALE + STALE / 2).1.is_none(),
        "the failure counts as a load for the interval"
    );
}

// Edges.

#[test]
fn a_table_just_under_the_interval_starts_no_refresh() {
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    assert!(
        table
            .of(tenant(1), now + STALE - Duration::from_nanos(1))
            .1
            .is_none(),
        "not stale yet"
    );
    assert!(
        table.of(tenant(1), now + STALE).1.is_some(),
        "stale at the interval"
    );
}

#[test]
fn a_hundred_stale_requests_start_exactly_one_refresh() {
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    let started = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(100));
    let held = Arc::new(std::sync::Mutex::new(Vec::new()));
    let threads: Vec<_> = (0..100)
        .map(|_| {
            let (table, started, barrier, held) = (
                Arc::clone(&table),
                Arc::clone(&started),
                Arc::clone(&barrier),
                Arc::clone(&held),
            );
            std::thread::spawn(move || {
                barrier.wait();
                if let (_, Some(refresh)) = table.of(tenant(1), now + STALE) {
                    started.fetch_add(1, Ordering::SeqCst);
                    // Held to the end, as a running refresh is.
                    held.lock().expect("held").push(refresh);
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().expect("joins");
    }
    assert_eq!(started.load(Ordering::SeqCst), 1, "one refresh at a time");
}

#[test]
fn a_refresh_dropped_unfinished_lets_the_next_request_start_one() {
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    drop(table.of(tenant(1), now + STALE).1.expect("stale"));
    assert!(
        table.of(tenant(1), now + STALE).1.is_some(),
        "a refresh that never ran does not hold the flag"
    );
}

#[test]
fn a_local_change_during_a_refresh_is_not_undone_by_it() {
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    let refresh = table.of(tenant(1), now + STALE).1.expect("stale");
    let limits = with(|l| l.rate = Some(Setting::Value(3)));
    table.put(tenant(1), limits);
    // The refresh read the rows before the change was written.
    assert_eq!(
        refresh.finish(Ok(HashMap::new()), now + STALE),
        Refreshed::Replaced,
        "the other tenants' rows are taken"
    );
    assert_eq!(
        table.of(tenant(1), now + STALE).0,
        limits,
        "the change stands"
    );
    let next = table.of(tenant(1), now + STALE * 2).1.expect("stale again");
    next.finish(Ok(HashMap::new()), now + STALE * 2);
    assert_eq!(
        table.of(tenant(1), now + STALE * 2).0,
        TenantLimits::default(),
        "until rows read after it say otherwise"
    );
}

#[test]
fn a_refresh_applies_other_tenants_rows_when_one_tenant_changed_meanwhile() {
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    let lower = with(|l| l.rate = Some(Setting::Value(1)));
    // Another server lowered tenant 2's rate and removed tenant 3's row;
    // tenant 1's administrator changes a setting at every refresh.
    table.put(tenant(3), lower);
    for round in 1..=3_u32 {
        let at = now + STALE * round;
        let refresh = table.of(tenant(1), at).1.expect("stale");
        table.put_consent(tenant(1), round % 2 == 1);
        refresh.finish(Ok(HashMap::from([(tenant(2), lower)])), at);
        assert_eq!(
            table.of(tenant(2), at).0,
            lower,
            "round {round}: tenant 2's lower rate is in force"
        );
        assert_eq!(
            table.of(tenant(3), at).0,
            TenantLimits::default(),
            "round {round}: and tenant 3's is gone"
        );
        assert_eq!(
            table.of(tenant(1), at).0.consent_required,
            round % 2 == 1,
            "round {round}: tenant 1's own change stands"
        );
    }
}

#[test]
fn a_tenant_removed_during_a_refresh_is_not_put_back_by_it() {
    let now = Instant::now();
    let limits = with(|l| l.rate = Some(Setting::Value(3)));
    let rows = HashMap::from([(tenant(1), limits)]);
    let table = Arc::new(Table::new(rows.clone(), now));
    let refresh = table.of(tenant(1), now + STALE).1.expect("stale");
    table.remove(tenant(1));
    refresh.finish(Ok(rows), now + STALE);
    assert_eq!(
        table.of(tenant(1), now + STALE).0,
        TenantLimits::default(),
        "its rows were read before it was removed"
    );
}

#[test]
fn the_bounds_themselves_are_taken() {
    let after = changed(
        &TenantLimits::default(),
        json!({"rate": 1, "rate_burst": MOST, "key_rate": MOST, "key_burst": 1,
               "bytes": QUOTA_MAX, "vcons": 1}),
    )
    .expect("every bound is in");
    assert_eq!(
        after.rate_burst,
        Some(Setting::Value(u64::from(MOST))),
        "top rate"
    );
    assert_eq!(after.bytes, Some(Setting::Value(QUOTA_MAX)), "top quota");
    assert_eq!(
        after.rates(server()).tenant,
        Some(rate(1, MOST)),
        "as a Rate"
    );
}

#[test]
fn an_empty_change_changes_nothing() {
    let before = with(|l| l.vcons = Some(Setting::Value(4)));
    let (after, changes) = before.changed(&json!({})).expect("taken");
    assert_eq!(after, before, "the same values");
    assert!(changes.is_empty(), "no row written");
}

#[test]
fn null_for_a_value_that_was_never_set_writes_its_delete() {
    let (after, changes) = TenantLimits::default()
        .changed(&json!({"vcons": null}))
        .expect("taken");
    assert_eq!(after, TenantLimits::default(), "still the server's");
    assert_eq!(
        changes,
        vec![(Name::Vcons, None)],
        "a delete of no row is harmless"
    );
}

#[test]
fn a_rate_and_its_burst_go_back_to_the_default_together() {
    let before = with(|l| {
        l.key_rate = Some(Setting::Value(5));
        l.key_burst = Some(Setting::Value(9));
    });
    let after = changed(&before, json!({"key_rate": null, "key_burst": null})).expect("both");
    assert_eq!(after, TenantLimits::default(), "both the server's");
}

#[test]
fn a_tenant_rate_on_a_server_with_no_rate_is_in_force() {
    let limits = with(|l| l.rate = Some(Setting::Value(2)));
    let rates = limits.rates(RateLimits::default());
    assert_eq!(
        rates.tenant,
        Some(rate(2, 2)),
        "a rate where the server has none"
    );
    assert_eq!(rates.key, None, "keys stay unlimited");
}

#[test]
fn none_on_a_server_with_no_limit_changes_nothing_in_force() {
    let limits = with(|l| {
        l.rate = Some(Setting::Unlimited);
        l.bytes = Some(Setting::Unlimited);
    });
    assert_eq!(
        limits.rates(RateLimits::default()),
        RateLimits::default(),
        "no rate"
    );
    assert_eq!(limits.quota(Quota::default()), Quota::default(), "no quota");
}

#[test]
fn a_view_of_a_server_with_no_limits_is_all_null_from_the_server() {
    let view = TenantLimits::default().to_json(RateLimits::default(), Quota::default());
    for name in Name::ALL {
        assert_eq!(
            view[name.as_str()],
            json!({"value": null, "source": "server"}),
            "{}",
            name.as_str()
        );
    }
}

#[test]
fn a_tenant_of_its_own_and_one_without_are_kept_apart() {
    let now = Instant::now();
    let limits = with(|l| l.vcons = Some(Setting::Value(1)));
    let table = Arc::new(Table::new(HashMap::from([(tenant(1), limits)]), now));
    assert_eq!(
        table.of(tenant(2), now).0,
        TenantLimits::default(),
        "the other tenant"
    );
}

#[test]
fn a_clock_read_before_the_load_is_not_stale() {
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now + STALE));
    assert!(
        table.of(tenant(1), now).1.is_none(),
        "an earlier time is not later"
    );
}

// The gate and the quotas with a tenant's own limits.

fn caller(key: u8, tenant: Option<TenantId>) -> crate::access::Caller {
    crate::access::Caller {
        key: crate::ids::KeyId([key; 8]),
        tenant,
        scopes: crate::access::Scopes::of(&[crate::access::Scope::Read]),
    }
}

fn own_rate(per_second: u64) -> TenantLimits {
    with(|l| l.rate = Some(Setting::Value(per_second)))
}

#[test]
fn a_tenant_s_own_rate_is_the_one_its_requests_take() {
    let gate = Gate::still(server());
    let limits = own_rate(1);
    let asking = caller(1, Some(tenant(1)));
    assert_eq!(gate.admit(&asking, &limits), Ok(()), "the burst of one");
    assert_eq!(
        gate.admit(&asking, &limits).map_err(|r| r.limit),
        Err(Limit::Tenant),
        "the tenant's rate of one, not the server's hundred"
    );
}

#[test]
fn a_tenant_without_its_own_limits_takes_the_server_s() {
    let gate = Gate::still(server());
    let asking = caller(1, Some(tenant(1)));
    for n in 0..60 {
        assert_eq!(
            gate.admit(&asking, &TenantLimits::default()),
            Ok(()),
            "request {n} is within the server's key burst of 60"
        );
    }
    assert_eq!(
        gate.admit(&asking, &TenantLimits::default())
            .map_err(|r| r.limit),
        Err(Limit::Key),
        "the 61st is past it"
    );
}

#[test]
fn a_tenant_s_own_key_rate_holds_each_key() {
    let gate = Gate::still(server());
    let limits = with(|l| l.key_rate = Some(Setting::Value(2)));
    let (one, two) = (caller(1, Some(tenant(1))), caller(2, Some(tenant(1))));
    for asking in [&one, &two] {
        for n in 0..2 {
            assert_eq!(gate.admit(asking, &limits), Ok(()), "{n}: within two");
        }
        assert_eq!(
            gate.admit(asking, &limits).map_err(|r| r.limit),
            Err(Limit::Key),
            "each key's own rate of two"
        );
    }
}

#[test]
fn a_session_takes_the_tenant_s_own_rate() {
    let gate = Gate::still(server());
    let limits = own_rate(1);
    assert_eq!(gate.admit_session(tenant(1), &limits), Ok(()), "the first");
    assert_eq!(
        gate.admit_session(tenant(1), &limits).map_err(|r| r.limit),
        Err(Limit::Tenant),
        "the second, past the tenant's own rate"
    );
}

#[test]
fn a_tenant_s_quota_is_its_own_and_the_server_s_for_the_rest() {
    let quotas = Quotas::new(Quota {
        bytes: Some(1000),
        vcons: Some(10),
    });
    let limits = with(|l| l.vcons = Some(Setting::Value(3)));
    assert_eq!(
        quotas.of(&limits),
        Quota {
            bytes: Some(1000),
            vcons: Some(3)
        },
        "vCons the tenant's, bytes the server's"
    );
    assert_eq!(
        quotas.of(&TenantLimits::default()),
        quotas.default_quota(),
        "no own value is the server's quota"
    );
}

#[test]
fn the_gate_answers_the_server_s_rates() {
    assert_eq!(Gate::still(server()).defaults(), server(), "as configured");
}

#[test]
fn none_lets_a_tenant_past_the_server_s_rates() {
    let one = Some(rate(1, 1));
    let gate = Gate::still(RateLimits {
        key: one,
        tenant: one,
    });
    let limits = with(|l| {
        l.rate = Some(Setting::Unlimited);
        l.key_rate = Some(Setting::Unlimited);
    });
    let asking = caller(1, Some(tenant(1)));
    for n in 0..10 {
        assert_eq!(
            gate.admit(&asking, &limits),
            Ok(()),
            "request {n} is not limited"
        );
    }
}

#[test]
fn none_lets_a_tenant_past_the_server_s_quota() {
    let quotas = Quotas::new(Quota {
        bytes: Some(1),
        vcons: Some(1),
    });
    let limits = with(|l| {
        l.bytes = Some(Setting::Unlimited);
        l.vcons = Some(Setting::Unlimited);
    });
    assert_eq!(quotas.of(&limits), Quota::default(), "no limit at all");
}

#[test]
fn an_operator_key_takes_the_server_s_key_rate_whatever_limits_it_is_given() {
    let one = Some(rate(1, 1));
    let gate = Gate::still(RateLimits {
        key: one,
        tenant: None,
    });
    let limits = with(|l| l.key_rate = Some(Setting::Unlimited));
    let operator = caller(9, None);
    assert_eq!(gate.admit(&operator, &limits), Ok(()), "the first");
    assert_eq!(
        gate.admit(&operator, &limits).map_err(|r| r.limit),
        Err(Limit::Key),
        "a tenant's limits never reach a key of no tenant"
    );
}

#[test]
fn a_change_of_limits_keeps_the_consent_flag_and_a_flag_keeps_the_limits() {
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    table.put_consent(tenant(1), true);
    let limits = with(|l| l.vcons = Some(Setting::Value(3)));
    table.put(tenant(1), limits);
    let (found, _) = table.of(tenant(1), now);
    assert!(
        found.consent_required,
        "a change of limits left the flag on"
    );
    assert_eq!(found.vcons, limits.vcons, "and put its own limits in force");
    table.put_consent(tenant(1), false);
    let (found, _) = table.of(tenant(1), now);
    assert!(!found.consent_required, "the flag went off");
    assert_eq!(found.vcons, limits.vcons, "the limits stayed");
    table.put_consent(tenant(2), true);
    table.remove(tenant(2));
    assert!(
        !table.of(tenant(2), now).0.consent_required,
        "a removed tenant keeps no flag"
    );
}

#[test]
fn a_change_of_limits_keeps_analysis_sources_and_it_keeps_the_limits() {
    use crate::settings::Rule;
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    table.put_analysis_sources(tenant(1), Rule::Require);
    table.put_consent(tenant(1), true);
    let limits = with(|l| l.vcons = Some(Setting::Value(3)));
    table.put(tenant(1), limits);
    let (found, _) = table.of(tenant(1), now);
    assert_eq!(
        found.analysis_sources,
        Rule::Require,
        "left on by a change of limits"
    );
    assert!(found.consent_required, "the other setting stayed too");
    assert_eq!(found.vcons, limits.vcons, "and the limits are in force");
    table.put_analysis_sources(tenant(1), Rule::Off);
    let (found, _) = table.of(tenant(1), now);
    assert_eq!(found.analysis_sources, Rule::Off, "put back off");
    assert_eq!(found.vcons, limits.vcons, "the limits stayed");
    table.put_analysis_sources(tenant(2), Rule::Require);
    table.remove(tenant(2));
    assert_eq!(
        table.of(tenant(2), now).0.analysis_sources,
        Rule::Off,
        "a removed tenant keeps none"
    );
}

#[test]
fn a_change_of_limits_keeps_voice_metadata_and_it_keeps_the_other_settings() {
    use crate::settings::Rule;
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    table.put_voice_metadata(tenant(1), Rule::Require);
    table.put_analysis_sources(tenant(1), Rule::Require);
    let limits = with(|l| l.vcons = Some(Setting::Value(3)));
    table.put(tenant(1), limits);
    let (found, _) = table.of(tenant(1), now);
    assert_eq!(
        found.voice_metadata,
        Rule::Require,
        "left on by a change of limits"
    );
    assert_eq!(found.analysis_sources, Rule::Require, "the other stayed");
    assert_eq!(found.vcons, limits.vcons, "and the limits are in force");
    table.put_voice_metadata(tenant(1), Rule::Off);
    let (found, _) = table.of(tenant(1), now);
    assert_eq!(found.voice_metadata, Rule::Off, "put back off");
    assert_eq!(
        found.analysis_sources,
        Rule::Require,
        "without touching the other"
    );
    table.put_voice_metadata(tenant(2), Rule::Require);
    table.remove(tenant(2));
    assert_eq!(
        table.of(tenant(2), now).0.voice_metadata,
        Rule::Off,
        "a removed tenant keeps none"
    );
}

#[test]
fn a_change_of_limits_keeps_encrypted_vcons_and_it_keeps_the_other_settings() {
    use crate::settings::{EncryptedVcons, Rule};
    let now = Instant::now();
    let table = Arc::new(Table::new(HashMap::new(), now));
    table.put_encrypted_vcons(tenant(1), EncryptedVcons::Refuse);
    table.put_voice_metadata(tenant(1), Rule::Require);
    let unversioned = vcon::rules::Allow::default().with_unversioned(true);
    table.put_allow(tenant(1), unversioned);
    let limits = with(|l| l.vcons = Some(Setting::Value(3)));
    table.put(tenant(1), limits);
    let (found, _) = table.of(tenant(1), now);
    assert_eq!(
        found.encrypted_vcons,
        EncryptedVcons::Refuse,
        "left at refuse by a change of limits"
    );
    assert_eq!(
        found.allow, unversioned,
        "the relaxed rules are left by a change of limits"
    );
    assert_eq!(found.voice_metadata, Rule::Require, "the other stayed");
    assert_eq!(found.vcons, limits.vcons, "and the limits are in force");
    table.put_encrypted_vcons(tenant(1), EncryptedVcons::Accept);
    let (found, _) = table.of(tenant(1), now);
    assert_eq!(
        found.encrypted_vcons,
        EncryptedVcons::Accept,
        "changed to accept"
    );
    assert_eq!(
        found.voice_metadata,
        Rule::Require,
        "without touching the other"
    );
    table.put_encrypted_vcons(tenant(2), EncryptedVcons::Refuse);
    table.remove(tenant(2));
    assert_eq!(
        table.of(tenant(2), now).0.encrypted_vcons,
        EncryptedVcons::Auto,
        "a removed tenant keeps none"
    );
}

#[test]
fn the_consent_flag_is_in_no_row_and_no_view_of_the_limits() {
    let on = TenantLimits {
        consent_required: true,
        ..TenantLimits::default()
    };
    assert!(on.rows().is_empty(), "the flag is no row of the limits");
    let view = on.to_json(server(), crate::limits::Quota::default());
    let off = TenantLimits::default().to_json(server(), crate::limits::Quota::default());
    assert_eq!(view, off, "the flag is no member of the view");
}
