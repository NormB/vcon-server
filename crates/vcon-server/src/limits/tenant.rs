// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Per-tenant values: an operator's own rates and quota for one tenant, in
//! place of the server's `[limits]`.
//!
//! Each of the six values is absent (the server's applies), a number, or
//! `none` (no limit for this tenant, though the server sets one). The
//! registry keeps one row a value set, `(tenant, name, value)`, and every
//! server serves them from a [`Table`] in memory. A change on this server
//! is in force at once; a change on another server, or by the command
//! line, is in force here once the table is [`STALE`] and a request has
//! refreshed it. No request waits for a refresh: a request that finds the
//! table stale starts one in the background, at most one at a time, and
//! is served from the table it found.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant};

use super::{MOST, Quota, Rate, TenantId};
use crate::config::{QUOTA_MAX, RateLimits};
use crate::settings::{EncryptedVcons, Rule};

/// How old the table may be before a request starts its refresh: the most
/// time a change on one server takes to be in force on the others.
pub const STALE: Duration = Duration::from_secs(10);

/// One of a tenant's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    /// This number in place of the server's.
    Value(u64),
    /// No limit, though the server sets one.
    Unlimited,
}

impl Setting {
    /// The value as the registry and the command line write it.
    #[must_use]
    pub fn text(self) -> String {
        match self {
            Setting::Value(n) => n.to_string(),
            Setting::Unlimited => "none".to_owned(),
        }
    }
}

/// The name of one of a tenant's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Name {
    /// Requests a second of all the tenant's keys and sessions.
    Rate,
    /// The tenant's burst above `rate`.
    RateBurst,
    /// Requests a second of each of the tenant's keys.
    KeyRate,
    /// Each key's burst above `key_rate`.
    KeyBurst,
    /// The most bytes the tenant may keep.
    Bytes,
    /// The most vCons the tenant may keep.
    Vcons,
}

impl Name {
    /// Every name, in the order the views and the rows list them.
    pub const ALL: [Name; 6] = [
        Name::Rate,
        Name::RateBurst,
        Name::KeyRate,
        Name::KeyBurst,
        Name::Bytes,
        Name::Vcons,
    ];

    /// The name as a body, a row and the command line write it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Name::Rate => "rate",
            Name::RateBurst => "rate_burst",
            Name::KeyRate => "key_rate",
            Name::KeyBurst => "key_burst",
            Name::Bytes => "bytes",
            Name::Vcons => "vcons",
        }
    }

    /// The name `text` writes, if it is one.
    #[must_use]
    pub fn parse(text: &str) -> Option<Name> {
        Name::ALL.into_iter().find(|name| name.as_str() == text)
    }

    /// The highest number the value may be: a rate's or a quota's bound,
    /// as the configuration's.
    fn most(self) -> u64 {
        match self {
            Name::Rate | Name::RateBurst | Name::KeyRate | Name::KeyBurst => u64::from(MOST),
            Name::Bytes | Name::Vcons => QUOTA_MAX,
        }
    }

    /// Whether the value may be `none`: a burst is a number only, since a
    /// burst of no rate is no setting.
    fn may_be_unlimited(self) -> bool {
        !matches!(self, Name::RateBurst | Name::KeyBurst)
    }

    /// The setting `value` gives this name, within its bounds.
    fn setting(self, value: &serde_json::Value) -> Result<Setting, BadLimit> {
        match value {
            serde_json::Value::String(text) if text == "none" && self.may_be_unlimited() => {
                Ok(Setting::Unlimited)
            }
            serde_json::Value::Number(n) => n
                .as_u64()
                .filter(|n| (1..=self.most()).contains(n))
                .map(Setting::Value)
                .ok_or(BadLimit::BadValue(self)),
            _ => Err(BadLimit::BadValue(self)),
        }
    }

    /// The setting a row's text gives this name, as [`Name::setting`].
    fn stored(self, text: &str) -> Result<Setting, BadLimit> {
        if text == "none" {
            return self.setting(&serde_json::Value::String(text.to_owned()));
        }
        let n: u64 = text.parse().map_err(|_| BadLimit::BadValue(self))?;
        self.setting(&serde_json::Value::from(n))
    }
}

/// Why a change of a tenant's values, or a row of them, is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadLimit {
    /// The body is not a JSON object.
    NotAnObject,
    /// A member that names no value.
    UnknownName,
    /// A value out of its bounds, or not a number or `none`.
    BadValue(Name),
    /// A burst left without a rate of the tenant's own.
    BurstWithoutRate(Name),
}

impl std::fmt::Display for BadLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BadLimit::NotAnObject => f.write_str("the limits are a JSON object"),
            BadLimit::UnknownName => f.write_str(
                "a tenant's limits are rate, rate_burst, key_rate, key_burst, bytes and vcons",
            ),
            BadLimit::BadValue(name) => {
                let most = name.most();
                if name.may_be_unlimited() {
                    write!(f, "{} is 1 to {most}, \"none\" or null", name.as_str())
                } else {
                    write!(f, "{} is 1 to {most} or null", name.as_str())
                }
            }
            BadLimit::BurstWithoutRate(name) => {
                let rate = if *name == Name::KeyBurst {
                    "key_rate"
                } else {
                    "rate"
                };
                write!(f, "{} needs a {rate} of the tenant's own", name.as_str())
            }
        }
    }
}

/// A tenant's own values; None is the server's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TenantLimits {
    /// [`Name::Rate`].
    pub rate: Option<Setting>,
    /// [`Name::RateBurst`]: only a number, and only beside a `rate`.
    pub rate_burst: Option<Setting>,
    /// [`Name::KeyRate`].
    pub key_rate: Option<Setting>,
    /// [`Name::KeyBurst`]: only a number, and only beside a `key_rate`.
    pub key_burst: Option<Setting>,
    /// [`Name::Bytes`].
    pub bytes: Option<Setting>,
    /// [`Name::Vcons`].
    pub vcons: Option<Setting>,
    /// Not a limit: whether the tenant's setting `consent_required` is on
    /// (src/settings.rs). It is carried here because every request already
    /// reads this table, so a read of a vCon by a tenant that does not
    /// require consent asks the registry nothing. It is in none of the
    /// rows, the view or the change of the limits.
    pub consent_required: bool,
    /// Not a limit: the tenant's setting `analysis_sources`, carried here
    /// for the same reason: a store by a tenant that does not require the
    /// source of each insight asks the registry nothing, and does not look
    /// at the body. It is in none of the rows, the view or the change of
    /// the limits.
    pub analysis_sources: Rule,
    /// Not a limit: the tenant's setting `voice_metadata`, carried here for
    /// the same reason: a store by a tenant that does not require the codec
    /// and sampling rate of each audio recording asks the registry nothing,
    /// and does not look at the body. It is in none of the rows, the view or
    /// the change of the limits.
    pub voice_metadata: Rule,
    /// Not a limit: the tenant's setting `url_fetch`, carried here for the
    /// same reason: a store by a tenant that does not fetch the files of a
    /// vCon asks the registry nothing, and does not look at the body. It is
    /// in none of the rows, the view or the change of the limits.
    pub url_fetch: Rule,
    /// Not a limit: the tenant's setting `encrypted_vcons`, carried here for
    /// the same reason: a store by a tenant asks the registry nothing to
    /// learn whether an encrypted vCon is stored. It is in none of the
    /// rows, the view or the change of the limits.
    pub encrypted_vcons: EncryptedVcons,
    /// Not a limit: the rules of the vCon's draft the tenant's settings
    /// `unversioned_vcons` and `unlisted_members` relax, carried here for
    /// the same reason: a store asks the registry nothing to learn them. It
    /// is in none of the rows, the view or the change of the limits.
    pub allow: vcon::rules::Allow,
}

/// The rows a change writes: a value set, or None for a row to delete.
pub type Changes = Vec<(Name, Option<Setting>)>;

impl TenantLimits {
    /// The value `name` has.
    #[must_use]
    pub fn get(&self, name: Name) -> Option<Setting> {
        match name {
            Name::Rate => self.rate,
            Name::RateBurst => self.rate_burst,
            Name::KeyRate => self.key_rate,
            Name::KeyBurst => self.key_burst,
            Name::Bytes => self.bytes,
            Name::Vcons => self.vcons,
        }
    }

    fn slot(&mut self, name: Name) -> &mut Option<Setting> {
        match name {
            Name::Rate => &mut self.rate,
            Name::RateBurst => &mut self.rate_burst,
            Name::KeyRate => &mut self.key_rate,
            Name::KeyBurst => &mut self.key_burst,
            Name::Bytes => &mut self.bytes,
            Name::Vcons => &mut self.vcons,
        }
    }

    /// The values after `body`, a change as `PUT
    /// /admin/tenants/{id}/limits` takes it: a number or `"none"` sets a
    /// member, null returns it to the server's, and a member left out is
    /// left. Also the rows the change writes, in the order of the names.
    ///
    /// # Errors
    ///
    /// The first member refused, or a burst the change leaves without a
    /// rate of the tenant's own; nothing is changed then.
    pub fn changed(&self, body: &serde_json::Value) -> Result<(TenantLimits, Changes), BadLimit> {
        let members = body.as_object().ok_or(BadLimit::NotAnObject)?;
        let mut asked = Vec::new();
        for (member, value) in members {
            let name = Name::parse(member).ok_or(BadLimit::UnknownName)?;
            let setting = match value {
                serde_json::Value::Null => None,
                value => Some(name.setting(value)?),
            };
            asked.push((name, setting));
        }
        let mut after = *self;
        let mut changes = Changes::new();
        for name in Name::ALL {
            if let Some(&(_, setting)) = asked.iter().find(|(asked, _)| *asked == name) {
                *after.slot(name) = setting;
                changes.push((name, setting));
            }
        }
        after.check_bursts()?;
        Ok((after, changes))
    }

    /// Whether each burst set has a rate of the tenant's own to be the
    /// burst of.
    fn check_bursts(&self) -> Result<(), BadLimit> {
        for (burst, rate) in [
            (Name::RateBurst, Name::Rate),
            (Name::KeyBurst, Name::KeyRate),
        ] {
            let has_rate = matches!(self.get(rate), Some(Setting::Value(_)));
            if self.get(burst).is_some() && !has_rate {
                return Err(BadLimit::BurstWithoutRate(burst));
            }
        }
        Ok(())
    }

    /// The registry's rows of these values, one a value set, in the order
    /// of the names.
    #[must_use]
    pub fn rows(&self) -> Vec<(String, String)> {
        Name::ALL
            .into_iter()
            .filter_map(|name| {
                self.get(name)
                    .map(|setting| (name.as_str().to_owned(), setting.text()))
            })
            .collect()
    }

    /// The values the registry's `rows` of one tenant hold.
    ///
    /// # Errors
    ///
    /// A row of no name, or of a value the change would have refused.
    pub fn from_rows(rows: &[(String, String)]) -> Result<TenantLimits, BadLimit> {
        let mut limits = TenantLimits::default();
        for (name, text) in rows {
            let name = Name::parse(name).ok_or(BadLimit::UnknownName)?;
            *limits.slot(name) = Some(name.stored(text)?);
        }
        limits.check_bursts()?;
        Ok(limits)
    }

    /// The rates in force for this tenant on a server of `defaults`.
    #[must_use]
    pub fn rates(&self, defaults: RateLimits) -> RateLimits {
        RateLimits {
            key: own_rate(self.key_rate, self.key_burst, defaults.key),
            tenant: own_rate(self.rate, self.rate_burst, defaults.tenant),
        }
    }

    /// The quota in force for this tenant on a server of `default`.
    #[must_use]
    pub fn quota(&self, default: Quota) -> Quota {
        let own = |setting: Option<Setting>, default: Option<u64>| match setting {
            None => default,
            Some(Setting::Unlimited) => None,
            Some(Setting::Value(n)) => Some(n),
        };
        Quota {
            bytes: own(self.bytes, default.bytes),
            vcons: own(self.vcons, default.vcons),
        }
    }

    /// Each value in force on a server of `rates` and `quota`, and whether
    /// it is the tenant's or the server's: `{"rate": {"value": 10,
    /// "source": "tenant"}, ...}`, with a null value for no limit.
    #[must_use]
    pub fn to_json(&self, rates: RateLimits, quota: Quota) -> serde_json::Value {
        let (rates, quota) = (self.rates(rates), self.quota(quota));
        let rate = |rate: Option<Rate>| rate.map(|r| u64::from(r.per_second));
        let burst = |rate: Option<Rate>| rate.map(|r| u64::from(r.burst));
        let mut view = serde_json::Map::new();
        for name in Name::ALL {
            let value = match name {
                Name::Rate => rate(rates.tenant),
                Name::RateBurst => burst(rates.tenant),
                Name::KeyRate => rate(rates.key),
                Name::KeyBurst => burst(rates.key),
                Name::Bytes => quota.bytes,
                Name::Vcons => quota.vcons,
            };
            // A burst is the tenant's when its rate is.
            let own = match name {
                Name::RateBurst => self.rate.is_some(),
                Name::KeyBurst => self.key_rate.is_some(),
                name => self.get(name).is_some(),
            };
            let source = if own { "tenant" } else { "server" };
            view.insert(
                name.as_str().to_owned(),
                serde_json::json!({ "value": value, "source": source }),
            );
        }
        serde_json::Value::Object(view)
    }
}

/// The rate of a tenant's own `rate` and `burst`, or the server's.
fn own_rate(rate: Option<Setting>, burst: Option<Setting>, default: Option<Rate>) -> Option<Rate> {
    match rate {
        None => default,
        Some(Setting::Unlimited) => None,
        Some(Setting::Value(per_second)) => {
            let per_second = u32::try_from(per_second).unwrap_or(MOST);
            let burst = match burst {
                Some(Setting::Value(burst)) => u32::try_from(burst).unwrap_or(MOST),
                _ => per_second,
            };
            Some(Rate { per_second, burst })
        }
    }
}

/// What a refresh did with the rows it read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refreshed {
    /// They are the table now, but for the tenants changed on this server
    /// while they were read: the values held of those are newer.
    Replaced,
    /// They could not be read, and the table is kept; `first` is true when
    /// the refresh before succeeded, so a failure that goes on is logged
    /// once.
    Kept {
        /// The first failure since a success.
        first: bool,
    },
}

/// The table as loaded: when, what, the tenants changed here since the last
/// refresh began, and whether the last refresh failed.
#[derive(Debug)]
struct Loaded {
    at: Instant,
    by: HashMap<TenantId, TenantLimits>,
    changed: HashSet<TenantId>,
    failing: bool,
}

/// Every tenant's own values, as one server serves them.
#[derive(Debug)]
pub struct Table {
    loaded: RwLock<Loaded>,
    refreshing: AtomicBool,
    #[cfg(test)]
    finished: std::sync::atomic::AtomicUsize,
}

impl Table {
    /// A table of `by`, loaded at `now`.
    #[must_use]
    pub fn new(by: HashMap<TenantId, TenantLimits>, now: Instant) -> Table {
        Table {
            loaded: RwLock::new(Loaded {
                at: now,
                by,
                changed: HashSet::new(),
                failing: false,
            }),
            refreshing: AtomicBool::new(false),
            #[cfg(test)]
            finished: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// `tenant`'s values, and at `now`, when the table is [`STALE`] and no
    /// refresh runs, the refresh this caller is to run.
    pub fn of(self: &Arc<Self>, tenant: TenantId, now: Instant) -> (TenantLimits, Option<Refresh>) {
        let loaded = self.loaded.read().unwrap_or_else(PoisonError::into_inner);
        let limits = loaded.by.get(&tenant).copied().unwrap_or_default();
        let stale = now.saturating_duration_since(loaded.at) >= STALE;
        drop(loaded);
        let refresh = (stale
            && self
                .refreshing
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok())
        .then(|| {
            // A change is stored before it is put here, so the rows this
            // refresh is about to read hold every one put until now.
            self.loaded
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .changed
                .clear();
            Refresh {
                table: Arc::clone(self),
                done: false,
            }
        });
        (limits, refresh)
    }

    /// Puts `tenant`'s values in force on this server at once.
    pub fn put(&self, tenant: TenantId, limits: TenantLimits) {
        let mut loaded = self.loaded.write().unwrap_or_else(PoisonError::into_inner);
        // The limits' rows say nothing of the settings, which stay as they are.
        let held = loaded.by.get(&tenant);
        let limits = TenantLimits {
            consent_required: held.is_some_and(|held| held.consent_required),
            analysis_sources: held.map_or_else(Rule::default, |held| held.analysis_sources),
            voice_metadata: held.map_or_else(Rule::default, |held| held.voice_metadata),
            url_fetch: held.map_or_else(Rule::default, |held| held.url_fetch),
            encrypted_vcons: held.map_or_else(EncryptedVcons::default, |held| held.encrypted_vcons),
            allow: held.map_or_else(vcon::rules::Allow::default, |held| held.allow),
            ..limits
        };
        if limits == TenantLimits::default() {
            loaded.by.remove(&tenant);
        } else {
            loaded.by.insert(tenant, limits);
        }
        loaded.changed.insert(tenant);
    }

    /// Puts whether `tenant` requires consent in force on this server at
    /// once, its limits as they are.
    pub fn put_consent(&self, tenant: TenantId, required: bool) {
        self.put_setting(tenant, |limits| limits.consent_required = required);
    }

    /// Puts `tenant`'s `analysis_sources` in force on this server at once,
    /// its limits as they are.
    pub fn put_analysis_sources(&self, tenant: TenantId, sources: Rule) {
        self.put_setting(tenant, |limits| limits.analysis_sources = sources);
    }

    /// Puts `tenant`'s `voice_metadata` in force on this server at once,
    /// its limits as they are.
    pub fn put_voice_metadata(&self, tenant: TenantId, rule: Rule) {
        self.put_setting(tenant, |limits| limits.voice_metadata = rule);
    }

    /// Puts `tenant`'s `url_fetch` in force on this server at once, its
    /// limits as they are.
    pub fn put_url_fetch(&self, tenant: TenantId, rule: Rule) {
        self.put_setting(tenant, |limits| limits.url_fetch = rule);
    }

    /// Puts `tenant`'s `encrypted_vcons` in force on this server at once,
    /// its limits as they are.
    pub fn put_encrypted_vcons(&self, tenant: TenantId, encrypted: EncryptedVcons) {
        self.put_setting(tenant, |limits| limits.encrypted_vcons = encrypted);
    }

    /// Puts `tenant`'s settings `unversioned_vcons` and `unlisted_members`
    /// in the table, as [`Table::put_consent`] does its consent flag.
    pub fn put_allow(&self, tenant: TenantId, allow: vcon::rules::Allow) {
        self.put_setting(tenant, |limits| limits.allow = allow);
    }

    fn put_setting(&self, tenant: TenantId, set: impl FnOnce(&mut TenantLimits)) {
        let mut loaded = self.loaded.write().unwrap_or_else(PoisonError::into_inner);
        let mut limits = loaded.by.get(&tenant).copied().unwrap_or_default();
        set(&mut limits);
        if limits == TenantLimits::default() {
            loaded.by.remove(&tenant);
        } else {
            loaded.by.insert(tenant, limits);
        }
        // Also for a value it had here already: the row a refresh is
        // reading may be another server's, which this change replaced.
        loaded.changed.insert(tenant);
    }

    /// Drops a removed tenant's values.
    pub fn remove(&self, tenant: TenantId) {
        let mut loaded = self.loaded.write().unwrap_or_else(PoisonError::into_inner);
        loaded.by.remove(&tenant);
        loaded.changed.insert(tenant);
    }

    /// Makes the table [`STALE`], as if loaded that long ago.
    #[cfg(test)]
    pub(crate) fn age(&self) {
        let mut loaded = self.loaded.write().expect("the table");
        loaded.at = loaded.at.checked_sub(STALE).expect("a time that old");
    }

    /// How many refreshes have finished.
    #[cfg(test)]
    pub(crate) fn refreshes(&self) -> usize {
        self.finished.load(Ordering::SeqCst)
    }
}

/// The one refresh of a [`Table`] a caller runs: read every row, then
/// [`Refresh::finish`]. Dropped unfinished, it lets the next request start
/// one.
#[derive(Debug)]
pub struct Refresh {
    table: Arc<Table>,
    done: bool,
}

impl Refresh {
    /// Ends the refresh with the rows it read at `now`, or the failure to
    /// read them. A failure keeps the table and counts as a load, so the
    /// next refresh starts after [`STALE`]. A tenant changed on this server
    /// meanwhile keeps the values held of it, and every other tenant gets
    /// its rows: one tenant's changes hold up no other's.
    pub fn finish(
        mut self,
        loaded: Result<HashMap<TenantId, TenantLimits>, ()>,
        now: Instant,
    ) -> Refreshed {
        self.done = true;
        let outcome = {
            let mut table = self
                .table
                .loaded
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            table.at = now;
            let changed = std::mem::take(&mut table.changed);
            match loaded {
                Ok(mut by) => {
                    for tenant in changed {
                        match table.by.get(&tenant) {
                            Some(held) => by.insert(tenant, *held),
                            None => by.remove(&tenant),
                        };
                    }
                    table.by = by;
                    table.failing = false;
                    Refreshed::Replaced
                }
                Err(()) => {
                    let first = !table.failing;
                    table.failing = true;
                    Refreshed::Kept { first }
                }
            }
        };
        self.table.refreshing.store(false, Ordering::Release);
        #[cfg(test)]
        self.table.finished.fetch_add(1, Ordering::SeqCst);
        outcome
    }
}

impl Drop for Refresh {
    fn drop(&mut self) {
        if !self.done {
            self.table.refreshing.store(false, Ordering::Release);
        }
    }
}
