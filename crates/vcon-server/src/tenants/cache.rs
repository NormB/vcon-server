// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Bounds on the tenants whose Stores stay open. An open Store holds its
//! tenant's key and its catalog key (SQLCipher keeps the latter while the
//! connection is open), so a Store closed is a tenant's keys out of memory;
//! the next request opens it again under the key its row holds. Without a
//! bound, which is the default, a Store stays open for the life of the
//! process, as before.
//!
//! Which Stores to close is one rule, [`to_close`], a function of the open
//! Stores, the time and the bounds, so tests drive it without a registry.

use std::num::NonZeroUsize;

use time::OffsetDateTime;

use crate::ids::TenantId;

/// How long a Store may stay open unused, and how many may be open at
/// once (`key_wrap.idle_close_after`, `key_wrap.max_open_tenants`). None
/// is no bound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheBounds {
    /// A Store no request has used for this long is closed. A background
    /// job's visit is no use (`Tenants::for_job`).
    pub idle_close_after: Option<std::time::Duration>,
    /// Past this many open Stores, the least recently used idle ones are
    /// closed.
    pub max_open_tenants: Option<NonZeroUsize>,
}

/// An open Store, as [`to_close`] sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Open {
    pub(super) id: TenantId,
    /// When a request last took the Store; the epoch when none has.
    pub(super) last_used: OffsetDateTime,
    /// A request, export, backup or scan holds the Store now: it is never
    /// closed under it.
    pub(super) in_use: bool,
}

/// The tenants whose Stores to close, least recently used first: each
/// idle past `idle_close_after`, then, while more than `max_open_tenants`
/// stay open, the least recently used of the rest. A Store in use is
/// never among them (the Store a request is opening is in use: its opener
/// holds it), so the bound can be passed while every Store over it is in
/// use. A `last_used` after `now` (a clock set back) counts as just used.
pub(super) fn to_close(open: &[Open], now: OffsetDateTime, bounds: CacheBounds) -> Vec<TenantId> {
    let mut free: Vec<&Open> = open.iter().filter(|o| !o.in_use).collect();
    free.sort_by_key(|o| (o.last_used, o.id.0));
    let idle = |o: &Open| {
        bounds.idle_close_after.is_some_and(|after| {
            let elapsed = now - o.last_used;
            !elapsed.is_negative() && elapsed.unsigned_abs() >= after
        })
    };
    // The idle ones are the oldest, a prefix of `free`; the cap then takes
    // the next oldest, so the list stays least recently used first.
    let mut close: Vec<TenantId> = free.iter().filter(|o| idle(o)).map(|o| o.id).collect();
    if let Some(cap) = bounds.max_open_tenants {
        let mut left = open.len() - close.len();
        for o in free.iter().skip(close.len()) {
            if left <= cap.get() {
                break;
            }
            close.push(o.id);
            left -= 1;
        }
    }
    close
}
