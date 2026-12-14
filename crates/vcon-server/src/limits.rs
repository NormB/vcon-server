// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Per-key and per-tenant request rates, and the storage-quota rule.
//!
//! A rate is a token bucket, kept in its GCRA form: each bucket is one
//! time, its theoretical arrival time (TAT). A bucket of rate `r` a second
//! and burst `b` takes a request at `now` when `max(TAT, now)` is no more
//! than `(b - 1) / r` past `now`, and the request moves its TAT on by
//! `1 / r`. That is a bucket of `b` tokens refilled at `r` a second, with
//! no refill timer and one time per bucket. `1 / r` is rounded up to the
//! nanosecond, so a bucket never takes more than `r` a second.
//!
//! A request of a tenant's key takes from the key's bucket and from the
//! tenant's, both or neither: a request refused by one costs the other
//! nothing. An operator key (no tenant) has a key bucket only.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use time::OffsetDateTime;

use crate::ids::{KeyId, TenantId};

/// A rate: requests a second, and how many may come at once above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    /// Requests a second, from 1.
    pub per_second: u32,
    /// Requests taken at one instant from a full bucket, from 1.
    pub burst: u32,
}

/// The highest `per_second` and `burst` a configuration may set.
pub const MOST: u32 = 1_000_000;

impl Rate {
    /// The time one request moves a bucket on: one second over the rate,
    /// rounded up to the nanosecond.
    fn interval(self) -> Duration {
        Duration::from_nanos(1_000_000_000_u64.div_ceil(u64::from(self.per_second.max(1))))
    }

    /// How far past `now` a bucket's arrival time may be while it still
    /// takes a request: `burst - 1` intervals.
    fn tolerance(self) -> Duration {
        self.interval() * self.burst.max(1).saturating_sub(1)
    }
}

/// Takes one request at `now` from the bucket whose arrival time is
/// `tat` (None: a full bucket), or answers how long until it would be
/// taken. A refusal leaves `tat` as it was.
///
/// # Errors
///
/// The wait until the bucket takes a request, when it is empty.
pub fn take(tat: &mut Option<Instant>, rate: Rate, now: Instant) -> Result<(), Duration> {
    *tat = Some(next(*tat, rate, now)?);
    Ok(())
}

/// The bucket's arrival time after one more request at `now`, or the
/// wait, without changing it.
fn next(tat: Option<Instant>, rate: Rate, now: Instant) -> Result<Instant, Duration> {
    // A time before `now` is a bucket that has refilled: it counts from
    // `now`, so a clock read earlier than the last grants nothing.
    let from = tat.map_or(now, |tat| tat.max(now));
    let ahead = from.saturating_duration_since(now);
    let tolerance = rate.tolerance();
    if ahead > tolerance {
        return Err(ahead - tolerance);
    }
    Ok(from + rate.interval())
}

/// Which limit refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// The key's own rate.
    Key,
    /// The rate every key and session of the tenant share.
    Tenant,
}

impl Limit {
    /// The name the problem document's `limit` member carries.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Limit::Key => "key",
            Limit::Tenant => "tenant",
        }
    }
}

/// A request a rate refused: which, and the wait until it would be taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused {
    /// The limit that refused it.
    pub limit: Limit,
    /// How long until that limit would take it.
    pub wait: Duration,
}

/// What a bucket belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Owner {
    Key(KeyId),
    Tenant(TenantId),
}

/// How many shards the buckets are kept in.
const SHARDS: usize = 16;

/// Past this many buckets in a shard, the full ones are dropped: a full
/// bucket is the same as none.
pub(crate) const KEPT: usize = 1024;

/// Every bucket of a server, in shards chosen by the tenant (or, for an
/// operator key, by the key), so one lock covers a key's bucket and its
/// tenant's.
#[derive(Debug)]
pub struct Rates {
    shards: [Mutex<HashMap<Owner, Instant>>; SHARDS],
}

impl Default for Rates {
    fn default() -> Self {
        Rates {
            shards: std::array::from_fn(|_| Mutex::new(HashMap::new())),
        }
    }
}

impl Rates {
    /// Takes one request of `key` (of `tenant`) at `now` from the key's
    /// bucket under `key_rate` and the tenant's under `tenant_rate`; a
    /// rate of None does not limit. Both are charged or neither.
    ///
    /// # Errors
    ///
    /// The limit that refused, and the wait; when both refuse, the one
    /// with the longer wait, since a retry before it would be refused.
    pub fn admit(
        &self,
        key: KeyId,
        tenant: Option<TenantId>,
        key_rate: Option<Rate>,
        tenant_rate: Option<Rate>,
        now: Instant,
    ) -> Result<(), Refused> {
        let tenant_rate = tenant.and(tenant_rate);
        if key_rate.is_none() && tenant_rate.is_none() {
            return Ok(());
        }
        let shard = tenant.map_or(key.0[0], |tenant| tenant.0[0]);
        let mut buckets = self.shard(shard);
        prune(&mut buckets, now);
        let key_next = key_rate.map(|rate| {
            next(buckets.get(&Owner::Key(key)).copied(), rate, now).map_err(|wait| Refused {
                limit: Limit::Key,
                wait,
            })
        });
        let tenant_next = tenant.zip(tenant_rate).map(|(tenant, rate)| {
            let tat = buckets.get(&Owner::Tenant(tenant)).copied();
            next(tat, rate, now).map_err(|wait| Refused {
                limit: Limit::Tenant,
                wait,
            })
        });
        match (key_next, tenant_next) {
            (Some(Err(a)), Some(Err(b))) => Err(if b.wait > a.wait { b } else { a }),
            (Some(Err(refused)), _) | (_, Some(Err(refused))) => Err(refused),
            (key_next, tenant_next) => {
                if let Some(Ok(tat)) = key_next {
                    buckets.insert(Owner::Key(key), tat);
                }
                if let (Some(tenant), Some(Ok(tat))) = (tenant, tenant_next) {
                    buckets.insert(Owner::Tenant(tenant), tat);
                }
                Ok(())
            }
        }
    }

    /// The shard chosen by `first`, a first byte of an id.
    fn shard(&self, first: u8) -> std::sync::MutexGuard<'_, HashMap<Owner, Instant>> {
        self.shards[usize::from(first) % SHARDS]
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Takes one request of a session of `tenant` from the tenant's
    /// bucket alone.
    ///
    /// # Errors
    ///
    /// The tenant limit and the wait.
    pub fn admit_session(
        &self,
        tenant: TenantId,
        tenant_rate: Option<Rate>,
        now: Instant,
    ) -> Result<(), Refused> {
        let Some(rate) = tenant_rate else {
            return Ok(());
        };
        let mut buckets = self.shard(tenant.0[0]);
        prune(&mut buckets, now);
        let owner = Owner::Tenant(tenant);
        let tat = next(buckets.get(&owner).copied(), rate, now).map_err(|wait| Refused {
            limit: Limit::Tenant,
            wait,
        })?;
        buckets.insert(owner, tat);
        Ok(())
    }

    /// The buckets one shard holds, for the tests of pruning.
    #[cfg(test)]
    fn held(&self) -> usize {
        self.shards
            .iter()
            .map(|s| s.lock().expect("shard").len())
            .sum()
    }
}

/// Drops the full buckets of a shard that holds more than [`KEPT`]: a
/// bucket whose arrival time has passed is the same as none.
fn prune(buckets: &mut HashMap<Owner, Instant>, now: Instant) {
    if buckets.len() > KEPT {
        buckets.retain(|_, tat| *tat > now);
    }
}

/// Where a gate reads the time: the system's monotonic clock, or in tests
/// a time that moves only when the test moves it.
#[derive(Debug)]
enum GateClock {
    System,
    #[cfg(test)]
    Still(Instant, Mutex<Duration>),
}

/// A server's request rates: the configured defaults and every bucket.
#[derive(Debug)]
pub struct Gate {
    defaults: crate::config::RateLimits,
    rates: Rates,
    clock: GateClock,
    tally: Mutex<Tally>,
}

impl Gate {
    /// A gate under `defaults` on the system's clock.
    #[must_use]
    pub fn new(defaults: crate::config::RateLimits) -> Gate {
        Gate {
            defaults,
            rates: Rates::default(),
            clock: GateClock::System,
            tally: Mutex::default(),
        }
    }

    /// A gate whose clock stands still until [`Gate::advance`] moves it.
    #[cfg(test)]
    pub(crate) fn still(defaults: crate::config::RateLimits) -> Gate {
        Gate {
            defaults,
            rates: Rates::default(),
            clock: GateClock::Still(Instant::now(), Mutex::new(Duration::ZERO)),
            tally: Mutex::default(),
        }
    }

    /// Moves a still clock on by `by`.
    #[cfg(test)]
    pub(crate) fn advance(&self, by: Duration) {
        if let GateClock::Still(_, offset) = &self.clock {
            *offset.lock().expect("offset") += by;
        }
    }

    fn now(&self) -> Instant {
        match &self.clock {
            GateClock::System => Instant::now(),
            #[cfg(test)]
            GateClock::Still(at, offset) => *at + *offset.lock().expect("offset"),
        }
    }

    /// The rates of `[limits.rate]`, which a tenant without its own values
    /// has.
    #[must_use]
    pub fn defaults(&self) -> crate::config::RateLimits {
        self.defaults
    }

    /// Takes one request of `caller` from its key's bucket and its
    /// tenant's, under its tenant's `limits` over the configured rates. A
    /// key of no tenant, an operator's, has the configured rates alone.
    ///
    /// # Errors
    ///
    /// The limit that refused it, and the wait.
    pub fn admit(
        &self,
        caller: &crate::access::Caller,
        limits: &TenantLimits,
    ) -> Result<(), Refused> {
        let rates = if caller.tenant.is_some() {
            limits.rates(self.defaults)
        } else {
            self.defaults
        };
        self.rates.admit(
            caller.key,
            caller.tenant,
            rates.key,
            rates.tenant,
            self.now(),
        )
    }

    /// Takes one request of a session of `tenant` from its tenant's
    /// bucket, under the tenant's `limits` over the configured rate.
    ///
    /// # Errors
    ///
    /// The tenant limit and the wait.
    pub fn admit_session(&self, tenant: TenantId, limits: &TenantLimits) -> Result<(), Refused> {
        let rates = limits.rates(self.defaults);
        self.rates.admit_session(tenant, rates.tenant, self.now())
    }

    /// Adds one refusal of `key` (of `tenant`) in `minute`. The answer says
    /// whether it is the first refusal of that minute, which starts the
    /// wait to write the minute's counts, and holds the counts of an
    /// earlier minute that are not written yet, which the caller writes.
    pub fn count_refusal(
        &self,
        key: KeyId,
        tenant: Option<TenantId>,
        minute: OffsetDateTime,
    ) -> Counted {
        let mut tally = self
            .tally
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut earlier = Vec::new();
        if tally.minute != Some(minute) {
            if let Some(before) = tally.minute {
                earlier = drain(&mut tally.refused, before);
            }
            tally.minute = Some(minute);
        }
        let first = tally.refused.is_empty();
        *tally.refused.entry((key, tenant)).or_insert(0) += 1;
        Counted { first, earlier }
    }

    /// The refusals of `minute` that are not written yet, which the caller
    /// writes; they are counted here no longer.
    pub fn take_refusals(&self, minute: OffsetDateTime) -> Vec<Refusals> {
        let mut tally = self
            .tally
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if tally.minute == Some(minute) {
            drain(&mut tally.refused, minute)
        } else {
            Vec::new()
        }
    }
}

/// The refusals of one key in one minute, to be written as one record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusals {
    /// The key refused.
    pub key: KeyId,
    /// Its tenant; None for an operator key, whose count is in the admin
    /// log.
    pub tenant: Option<TenantId>,
    /// The minute of the refusals.
    pub minute: OffsetDateTime,
    /// How many.
    pub count: u64,
}

/// What counting one refusal found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counted {
    /// The first refusal of its minute.
    pub first: bool,
    /// An earlier minute's refusals that no record holds yet.
    pub earlier: Vec<Refusals>,
}

/// The refusals of the current minute, by key.
#[derive(Debug, Default)]
struct Tally {
    minute: Option<OffsetDateTime>,
    refused: HashMap<(KeyId, Option<TenantId>), u64>,
}

/// Every count of `refused`, as the refusals of `minute`, leaving it empty.
fn drain(
    refused: &mut HashMap<(KeyId, Option<TenantId>), u64>,
    minute: OffsetDateTime,
) -> Vec<Refusals> {
    refused
        .drain()
        .map(|((key, tenant), count)| Refusals {
            key,
            tenant,
            minute,
            count,
        })
        .collect()
}

/// The seconds a `Retry-After` header says for `wait`: rounded up, and at
/// least 1.
#[must_use]
pub fn retry_after_seconds(wait: Duration) -> u64 {
    let whole = wait.as_secs();
    let up = if wait.subsec_nanos() > 0 {
        whole.saturating_add(1)
    } else {
        whole
    };
    up.max(1)
}

/// The milliseconds `retry_after_ms` says for `wait`: rounded up, and at
/// least 1, so a wait under a millisecond is not read as none.
#[must_use]
pub fn retry_after_ms(wait: Duration) -> u64 {
    let millis = wait.as_nanos().div_ceil(1_000_000);
    u64::try_from(millis).unwrap_or(u64::MAX).max(1)
}

/// A tenant's storage as its catalog counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    /// The bodies of every kept version, in bytes, as received.
    pub bytes: u64,
    /// Every kept version, live or hidden.
    pub versions: u64,
    /// The uuids that hold a kept version.
    pub vcons: u64,
}

impl Usage {
    /// The usage as `check` writes it.
    #[must_use]
    pub fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "bytes": self.bytes,
            "versions": self.versions,
            "vcons": self.vcons,
        })
    }
}

/// A tenant's storage quota; None does not limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Quota {
    /// The most bytes, as [`Usage::bytes`] counts them.
    pub bytes: Option<u64>,
    /// The most vCons, as [`Usage::vcons`] counts them.
    pub vcons: Option<u64>,
}

/// Which quota a write would pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// `limits.quota.bytes`.
    Bytes,
    /// `limits.quota.vcons`.
    Vcons,
}

impl Over {
    /// The name the problem document's `limit` member carries.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Over::Bytes => "bytes",
            Over::Vcons => "vcons",
        }
    }
}

/// The storage quota of each tenant: the server's (`[limits.quota]`).
#[derive(Debug, Default)]
pub struct Quotas {
    default: std::sync::RwLock<Quota>,
}

impl Quotas {
    /// Every tenant under `default`.
    #[must_use]
    pub fn new(default: Quota) -> Quotas {
        Quotas {
            default: std::sync::RwLock::new(default),
        }
    }

    /// The quota of a tenant with `limits` of its own: its values, and the
    /// server's for the rest.
    #[must_use]
    pub fn of(&self, limits: &TenantLimits) -> Quota {
        limits.quota(self.default_quota())
    }

    /// The quota of `[limits.quota]`, which a tenant without its own values
    /// has.
    #[must_use]
    pub fn default_quota(&self) -> Quota {
        *self
            .default
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Puts every tenant under `default`.
    #[cfg(test)]
    pub(crate) fn set_default(&self, default: Quota) {
        *self
            .default
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = default;
    }
}

/// A write a quota refused: which quota, the tenant's usage of it and the
/// quota, as the problem document states them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverQuota {
    /// The quota the write would pass.
    pub over: Over,
    /// The tenant's usage of it before the write.
    pub used: u64,
    /// The quota.
    pub quota: u64,
}

/// Whether a write that adds `bytes` and `vcons` to `usage` stays within
/// `quota`: at the quota is within it, one past is not.
///
/// # Errors
///
/// The quota the write would pass, bytes first.
pub fn fits(usage: Usage, quota: Quota, bytes: u64, vcons: u64) -> Result<(), Over> {
    let within = |used: u64, added: u64, most: Option<u64>| {
        most.is_none_or(|most| used.checked_add(added).is_some_and(|sum| sum <= most))
    };
    if !within(usage.bytes, bytes, quota.bytes) {
        return Err(Over::Bytes);
    }
    if !within(usage.vcons, vcons, quota.vcons) {
        return Err(Over::Vcons);
    }
    Ok(())
}

mod tenant;

pub use tenant::{
    BadLimit, Changes, Name, Refresh, Refreshed, STALE, Setting, Table, TenantLimits,
};

#[cfg(test)]
mod tenant_tests;
#[cfg(test)]
mod tests;
