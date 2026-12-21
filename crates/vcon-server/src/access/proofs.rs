// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Kani proofs of the scope check: [`require`], [`tenant_for`] and the
//! [`Scopes`] set they read. Compiled only by `cargo kani`
//! (scripts/kani.sh); the development page says what each proves, its
//! bound, and what none of them covers.
//!
//! Every input is quantified in full: all 65536 values of a set's two bytes, every
//! [`Scope`], a key of a tenant with any id or of the operator. Nothing
//! under proof loops over input. Each proof still names its unwind bound,
//! so a loop added to the code later fails the proof at once: [`LIST`] + 1
//! where a list is read, and [`FIXED`] elsewhere.

use super::{AuthError, Caller, Scope, Scopes, require, tenant_for};
use crate::ids::{KeyId, TenantId};

/// The most scopes a list in these proofs names: one more than there are
/// scopes, so a list can name each scope and one of them twice.
const LIST: usize = Scope::ALL.len() + 1;

/// The unwind bound of a proof that reads no list: past the 16 bytes of an
/// id, the longest value compared here.
const FIXED: u32 = 18;

// The bounds are repeated in the proofs' attributes, which take a literal.
const _: () = assert!(LIST + 1 == 11 && FIXED == 18, "the attributes' bounds");

/// Any set of scopes, as any bits a key's row could hold.
fn any_scopes() -> Scopes {
    Scopes(kani::any())
}

/// The set of every scope: the bits a set the code makes can hold.
fn every_scope() -> Scopes {
    Scopes::of(&Scope::ALL)
}

/// Any caller: any key id, any tenant or the operator, any set of scopes.
fn any_caller() -> Caller {
    Caller {
        key: KeyId(kani::any()),
        tenant: kani::any::<Option<[u8; 16]>>().map(TenantId),
        scopes: any_scopes(),
    }
}

/// Any list of up to [`LIST`] scopes, as the start of `storage`.
fn any_list(storage: &[Scope; LIST]) -> &[Scope] {
    let len: usize = kani::any();
    kani::assume(len <= LIST);
    &storage[..len]
}

/// Whether `list` names `scope`, by a loop of this file's own and not by
/// the bits the code under proof keeps.
fn names(list: &[Scope], scope: Scope) -> bool {
    let mut found = false;
    for held in list {
        if *held == scope {
            found = true;
        }
    }
    found
}

/// A key passes a check only for a scope it holds: for every list of scopes
/// a key is made from, every scope asked for and every kind of key, a scope
/// the list does not name is refused, and the refusal names that scope.
#[kani::proof]
#[kani::unwind(11)]
fn a_key_never_passes_for_a_scope_it_lacks() {
    let storage: [Scope; LIST] = kani::any();
    let held = any_list(&storage);
    let wanted: Scope = kani::any();
    let caller = Caller {
        scopes: Scopes::of(held),
        ..any_caller()
    };
    if !names(held, wanted) {
        assert!(
            require(&caller, wanted) == Err(AuthError::Forbidden(wanted)),
            "a scope the key lacks is refused, by name"
        );
        assert!(
            tenant_for(&caller, wanted) == Err(AuthError::Forbidden(wanted)),
            "and gives no tenant"
        );
    }
}

/// No scope grants another: a key holding exactly one scope passes for no
/// other scope, whatever kind of key it is.
#[kani::proof]
#[kani::unwind(18)]
fn no_scope_grants_another() {
    let held: Scope = kani::any();
    let wanted: Scope = kani::any();
    let caller = Caller {
        scopes: Scopes::of(&[held]),
        ..any_caller()
    };
    if wanted != held {
        assert!(
            require(&caller, wanted).is_err(),
            "holding one scope passes no check for another"
        );
    }
}

/// The check over every byte a set can be, not only those `Scopes::of`
/// makes: it passes exactly when the set holds the scope and the scope is of
/// the key's kind. So a tenant's key never passes for an operator's scope
/// and an operator's key never passes for a tenant's, even holding every
/// bit; and a refusal always names the scope asked for.
#[kani::proof]
#[kani::unwind(18)]
fn the_check_passes_only_for_a_held_scope_of_the_keys_kind() {
    let caller = any_caller();
    let wanted: Scope = kani::any();
    let of_operator = matches!(wanted, Scope::Admin | Scope::Metrics | Scope::Inventory);
    match require(&caller, wanted) {
        Ok(()) => {
            assert!(caller.scopes.contains(wanted), "passed, so held");
            assert!(
                of_operator == caller.tenant.is_none(),
                "passed, so of the key's kind"
            );
        }
        Err(refused) => {
            assert!(
                refused == AuthError::Forbidden(wanted),
                "a refusal names the scope asked for"
            );
            assert!(
                !caller.scopes.contains(wanted) || of_operator != caller.tenant.is_none(),
                "refused, so not held or not of the key's kind"
            );
        }
    }
}

/// The tenant a request acts on is the key's own: `tenant_for` gives a
/// tenant only when the check passes, and then the caller's, so an
/// operator's key gets none.
#[kani::proof]
#[kani::unwind(18)]
fn the_tenant_of_a_request_is_the_keys_own() {
    let caller = any_caller();
    let wanted: Scope = kani::any();
    match tenant_for(&caller, wanted) {
        Ok(tenant) => {
            assert!(caller.tenant == Some(tenant), "the key's own tenant");
            assert!(require(&caller, wanted).is_ok(), "and the check passed");
        }
        Err(refused) => {
            assert!(
                refused == AuthError::Forbidden(wanted),
                "a refusal names the scope asked for"
            );
        }
    }
}

/// A set made from a list holds exactly the scopes the list names: each
/// scope has a bit of its own, so no two share one and none is lost.
#[kani::proof]
#[kani::unwind(11)]
fn a_set_holds_exactly_the_scopes_it_was_made_from() {
    let storage: [Scope; LIST] = kani::any();
    let held = any_list(&storage);
    let scope: Scope = kani::any();
    let set = Scopes::of(held);
    assert!(
        set.contains(scope) == names(held, scope),
        "held exactly when named"
    );
    assert!(set.is_empty() == held.is_empty(), "empty exactly when so");
    assert!(set.within(every_scope()), "no bit past the last scope's");
}

/// The union and the subset test, which the role caps are built on, add
/// nothing: a union holds a scope only if one side does, and a set within
/// another holds no scope the other lacks.
#[kani::proof]
#[kani::unwind(18)]
fn union_and_subset_add_no_scope() {
    let (a, b) = (any_scopes(), any_scopes());
    let scope: Scope = kani::any();
    assert!(
        a.with(b).contains(scope) == (a.contains(scope) || b.contains(scope)),
        "a union holds what either side holds, and no more"
    );
    if a.within(b) && a.contains(scope) {
        assert!(b.contains(scope), "within, so every scope is the other's");
    }
    if a.within(every_scope()) && !a.within(b) {
        // Some scope shows the difference: every bit of a set the code
        // makes is a scope's (a_set_holds_exactly_the_scopes_it_was_made_from),
        // where any_scopes gives bits past the last scope's too.
        let mut shown = false;
        for candidate in Scope::ALL {
            if a.contains(candidate) && !b.contains(candidate) {
                shown = true;
            }
        }
        assert!(shown, "not within, so some scope is held beyond the other");
    }
}
