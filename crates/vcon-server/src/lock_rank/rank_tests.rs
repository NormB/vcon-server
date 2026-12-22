// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The rank check: a lock taken against the order, or a second of a kind,
//! panics and names both locks; locks taken in order, and holds that have
//! ended, do not.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{Rank, as_another_thread, forbid, take};

const IN_ORDER: [Rank; 5] = [
    Rank::Registry,
    Rank::Catalog,
    Rank::Group,
    Rank::Durable,
    Rank::Pool,
];

/// The message `f` panicked with, or None if it returned.
fn panic_of(f: impl FnOnce()) -> Option<String> {
    let payload = catch_unwind(AssertUnwindSafe(f)).err()?;
    Some(
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default(),
    )
}

// Success.

#[test]
fn every_lock_taken_in_order_is_taken() {
    let held: Vec<_> = IN_ORDER.iter().map(|&rank| take(rank)).collect();
    assert_eq!(held.len(), IN_ORDER.len(), "each lock in order is held");
}

#[test]
fn a_lock_whose_hold_ended_does_not_count() {
    drop(take(Rank::Pool));
    let catalog = take(Rank::Catalog);
    drop(catalog);
    assert_eq!(
        panic_of(|| drop(take(Rank::Registry))),
        None,
        "nothing is held once each hold is dropped"
    );
}

#[test]
fn what_runs_as_another_thread_sees_none_of_this_one_s_holds() {
    let _catalog = take(Rank::Catalog);
    let registry = as_another_thread(|| panic_of(|| drop(take(Rank::Registry))));
    assert_eq!(registry, None, "the other thread holds nothing");
    assert!(
        panic_of(|| drop(take(Rank::Registry))).is_some(),
        "this thread's hold is back after it"
    );
    let nested = as_another_thread(|| {
        let _registry = take(Rank::Registry);
        panic_of(|| drop(take(Rank::Registry)))
    });
    assert!(nested.is_some(), "the other thread's own order is checked");
}

#[test]
fn this_thread_s_holds_are_back_after_the_other_panics() {
    let _catalog = take(Rank::Catalog);
    assert!(
        panic_of(|| as_another_thread(|| panic!("the other thread's"))).is_some(),
        "the panic goes on"
    );
    assert!(
        panic_of(|| drop(take(Rank::Registry))).is_some(),
        "the hold is still counted"
    );
}

#[test]
fn another_thread_s_holds_do_not_count() {
    let _pool = take(Rank::Pool);
    let other = std::thread::spawn(|| panic_of(|| drop(take(Rank::Registry))))
        .join()
        .expect("the other thread ends");
    assert_eq!(other, None, "the other thread holds nothing");
}

#[test]
fn opening_a_store_holding_no_registry_transaction_is_allowed() {
    let _catalog = take(Rank::Catalog);
    assert_eq!(
        panic_of(|| forbid(Rank::Registry, "opening a Store")),
        None,
        "only a registry transaction forbids it"
    );
}

// Failure.

#[test]
fn a_registry_transaction_taken_inside_a_catalog_transaction_panics_naming_both() {
    let _catalog = take(Rank::Catalog);
    let message = panic_of(|| drop(take(Rank::Registry))).expect("taking it panics");
    assert!(
        message
            .contains("takes a registry transaction while it holds a tenant catalog transaction"),
        "the message names both locks: {message}"
    );
}

#[test]
fn every_lock_taken_after_one_later_in_the_order_panics() {
    for (i, &held) in IN_ORDER.iter().enumerate() {
        for &wanted in &IN_ORDER[..=i] {
            let hold = take(held);
            let message = panic_of(|| drop(take(wanted)));
            drop(hold);
            let message = message
                .unwrap_or_else(|| panic!("taking {wanted:?} while holding {held:?} panics"));
            assert!(
                message.contains(&format!(
                    "takes a {} while it holds a {}",
                    wanted.name(),
                    held.name()
                )),
                "{wanted:?} after {held:?} names both: {message}"
            );
        }
    }
}

#[test]
fn a_failed_take_leaves_the_thread_s_holds_as_they_were() {
    let group = take(Rank::Group);
    assert!(
        panic_of(|| drop(take(Rank::Catalog))).is_some(),
        "the catalog after the queue panics"
    );
    drop(group);
    assert_eq!(
        panic_of(|| drop(take(Rank::Catalog))),
        None,
        "the refused catalog was never held, and the queue is let go"
    );
}

#[test]
fn opening_a_store_inside_a_registry_transaction_panics() {
    let _registry = take(Rank::Registry);
    let message =
        panic_of(|| forbid(Rank::Registry, "opening a Store")).expect("opening one panics");
    assert!(
        message.contains("opening a Store while it holds a registry transaction"),
        "the message names what was done and the lock: {message}"
    );
}
