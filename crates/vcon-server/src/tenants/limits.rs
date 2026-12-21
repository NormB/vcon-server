// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Each tenant's own limits, as an operator sets them: kept in the
//! registry's `tenant_limit`, served from one [`Table`] that both
//! listeners' requests read, and changed only through
//! [`Tenants::set_limits`], which the route and the command line both
//! call.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use super::{TenantError, Tenants, commit, io};
use crate::audit::{Action, Actor, Entry};
use crate::ids::TenantId;
use crate::limits::{Refresh, Refreshed, Table, TenantLimits, Usage};
use crate::settings::{EncryptedVcons, Rule, Settings};

/// A tenant's limits as the registry keeps them. A row this server cannot
/// read is damage, answered 500 `internal`, not a refused change: the
/// rows are written only through `TenantLimits::rows`.
pub(super) fn stored(rows: &[(String, String)]) -> Result<TenantLimits, TenantError> {
    TenantLimits::from_rows(rows).map_err(|why| {
        tracing::error!(%why, "a tenant's stored limits cannot be read");
        TenantError::Io
    })
}

impl Tenants {
    /// The table, read from the registry on its first use.
    fn limit_table(&self) -> Result<&Arc<Table>, TenantError> {
        if let Some(table) = self.limits.get() {
            return Ok(table);
        }
        let loaded = Arc::new(Table::new(self.read_limits()?, Instant::now()));
        // Another caller may have loaded it meanwhile; either is current.
        Ok(self.limits.get_or_init(|| loaded))
    }

    /// Every tenant's limits as the registry holds them, and which
    /// tenants' settings `consent_required`, `analysis_sources`,
    /// `voice_metadata`, `url_fetch` and `encrypted_vcons` are away from
    /// their defaults,
    /// in one snapshot.
    fn read_limits(&self) -> Result<HashMap<TenantId, TenantLimits>, TenantError> {
        let mut tx = self.registry.snapshot()?;
        let rows = tx.all_limits()?;
        let mut by: HashMap<TenantId, Vec<(String, String)>> = HashMap::new();
        for (tenant, name, value) in rows {
            by.entry(tenant).or_default().push((name, value));
        }
        let mut table = by
            .into_iter()
            .map(|(tenant, rows)| stored(&rows).map(|limits| (tenant, limits)))
            .collect::<Result<HashMap<_, _>, _>>()?;
        let mut named: HashMap<TenantId, Vec<(String, String)>> = HashMap::new();
        for (tenant, name, value) in tx.all_settings()? {
            named.entry(tenant).or_default().push((name, value));
        }
        for (tenant, rows) in named {
            // Settings that do not read back are damage, and the tenant
            // is held to consent: a read refused is a safer error than
            // a read let through. The other tenants are not affected.
            let stored = Settings::stored(&rows);
            if stored.is_none() {
                tracing::error!("a tenant's stored settings cannot be read");
            }
            // Damage holds the tenant to all four rules.
            let required = stored.is_none_or(|settings| settings.consent_required());
            let sources = stored.map_or(Rule::Require, |settings| settings.analysis_sources());
            let voice = stored.map_or(Rule::Require, |settings| settings.voice_metadata());
            let fetch = stored.map_or(Rule::Require, |settings| settings.url_fetch());
            let encrypted = stored.map_or(EncryptedVcons::Refuse, |settings| {
                settings.encrypted_vcons()
            });
            if required {
                table.entry(tenant).or_default().consent_required = true;
            }
            if sources != Rule::Off {
                table.entry(tenant).or_default().analysis_sources = sources;
            }
            if voice != Rule::Off {
                table.entry(tenant).or_default().voice_metadata = voice;
            }
            if fetch != Rule::Off {
                table.entry(tenant).or_default().url_fetch = fetch;
            }
            if encrypted != EncryptedVcons::Auto {
                table.entry(tenant).or_default().encrypted_vcons = encrypted;
            }
            // Damage relaxes no rule.
            let allow = stored.map(|settings| settings.allow()).unwrap_or_default();
            if allow != vcon::rules::Allow::default() {
                table.entry(tenant).or_default().allow = allow;
            }
        }
        Ok(table)
    }

    /// `tenant`'s own limits as this server has them, and the refresh the
    /// caller is to run in the background when the table is stale. The
    /// first call reads the registry.
    ///
    /// # Errors
    ///
    /// The registry could not be read the first time.
    pub fn limits_of(
        &self,
        tenant: TenantId,
    ) -> Result<(TenantLimits, Option<Refresh>), TenantError> {
        Ok(self.limit_table()?.of(tenant, Instant::now()))
    }

    /// `tenant`'s own limits as [`Tenants::limits_of`] answers them, or
    /// None before the table's first read, which reads the registry: a
    /// caller on an async thread asks here first, and moves to a blocking
    /// thread only for that one read.
    pub fn loaded_limits_of(&self, tenant: TenantId) -> Option<(TenantLimits, Option<Refresh>)> {
        self.limits
            .get()
            .map(|table| table.of(tenant, Instant::now()))
    }

    /// Runs `refresh`: reads every tenant's limits and puts them in force,
    /// or, when they cannot be read, keeps the table and logs the first
    /// failure since a success.
    pub fn refresh_limits(&self, refresh: Refresh) {
        let read = self.read_limits().map_err(|_| ());
        if refresh.finish(read, Instant::now()) == (Refreshed::Kept { first: true }) {
            tracing::warn!(
                "the tenants' limits could not be read again; the ones read before stay in force"
            );
        }
    }

    /// Changes `id`'s own limits as `change` says (a body of `PUT
    /// /admin/tenants/{id}/limits`), records `tenant_limits` in the admin
    /// log and `limits` in the tenant's, and puts them in force on this
    /// server at once. Answers the limits after the change.
    ///
    /// # Errors
    ///
    /// NotFound, Closing, BadLimit (422, nothing changed), or the
    /// registry's or the log's failure, which changes nothing.
    pub fn set_limits(
        &self,
        who: Actor,
        id: TenantId,
        change: &serde_json::Value,
    ) -> Result<TenantLimits, TenantError> {
        let entry = |action, status| Entry {
            actor: who,
            action,
            target: Some(id.to_string()),
            version: None,
            status,
        };
        let table = self.limit_table()?;
        let (mut tx, _) = self.begin(id, |status| entry(Action::TenantLimits, status))?;
        let before = stored(&tx.limits(id)?)?;
        let (after, changes) = match before.changed(change) {
            Ok(changed) => changed,
            Err(why) => {
                self.record(&mut tx, &entry(Action::TenantLimits, 422))?;
                commit(tx)?;
                return Err(TenantError::BadLimit(why));
            }
        };
        for (name, setting) in &changes {
            match setting {
                Some(setting) => tx.put_limit(id, name.as_str(), &setting.text())?,
                None => tx.delete_limit(id, name.as_str())?,
            }
        }
        self.record(&mut tx, &entry(Action::TenantLimits, 200))?;
        commit(tx)?;
        table.put(id, after);
        self.copy_to_tenant(id, &entry(Action::Limits, 200))?;
        Ok(after)
    }

    /// `id`'s own limits as the registry holds them and its usage, for an
    /// operator; recorded as `tenant_limits_read` in the admin log.
    ///
    /// # Errors
    ///
    /// NotFound, Closing, or a failure to read either.
    pub fn limits_and_usage(
        &self,
        who: Actor,
        id: TenantId,
    ) -> Result<(TenantLimits, Usage), TenantError> {
        let entry = |status| Entry {
            actor: who,
            action: Action::TenantLimitsRead,
            target: Some(id.to_string()),
            version: None,
            status,
        };
        // Opening a Store reads the registry, so it is opened before the
        // registry's transaction, which would otherwise wait on itself; a
        // tenant that is not there is refused and recorded by `begin`.
        let store = self.store(id);
        let (mut tx, _) = self.begin(id, entry)?;
        let limits = stored(&tx.limits(id)?)?;
        let usage = store?.usage().map_err(io)?;
        self.record(&mut tx, &entry(200))?;
        commit(tx)?;
        Ok((limits, usage))
    }

    /// The tenant's own limits and usage, for its administrator; recorded
    /// as `usage_read` in the admin log and the tenant's.
    ///
    /// # Errors
    ///
    /// NotFound, Closing, or a failure to read either.
    pub fn usage(
        &self,
        who: Actor,
        tenant: TenantId,
    ) -> Result<(TenantLimits, Usage), TenantError> {
        let entry = |status| Entry {
            actor: who,
            action: Action::UsageRead,
            target: Some(tenant.to_string()),
            version: None,
            status,
        };
        // The Store first, as in `limits_and_usage`.
        let store = self.store(tenant);
        let (mut tx, _) = self.begin(tenant, entry)?;
        let limits = stored(&tx.limits(tenant)?)?;
        let usage = store?.usage().map_err(io)?;
        self.end(tx, tenant, &entry(200))?;
        Ok((limits, usage))
    }

    /// Counts `tenant`'s usage again from its rows and sets its counter to
    /// it, for an operator who finds the counter wrong (`check`); answers
    /// the counted usage.
    ///
    /// # Errors
    ///
    /// NotFound, or a failure to count or to write.
    pub fn recount(&self, tenant: TenantId) -> Result<Usage, TenantError> {
        self.store(tenant)?.recount().map_err(io)
    }

    /// Makes the table stale, as if read [`crate::limits::STALE`] ago.
    #[cfg(test)]
    pub(crate) fn age_limits(&self) {
        self.limit_table().expect("the table").age();
    }

    /// How many refreshes of the table have finished.
    #[cfg(test)]
    pub(crate) fn limit_refreshes(&self) -> usize {
        self.limit_table().expect("the table").refreshes()
    }

    /// The registry's rows of `tenant`'s limits.
    #[cfg(test)]
    pub(crate) fn limit_rows_for_test(&self, tenant: TenantId) -> Vec<(String, String)> {
        let mut tx = self.registry.snapshot().expect("a read");
        tx.limits(tenant).expect("the rows")
    }

    /// Sets a setting in the registry as another server sharing it would:
    /// this server's table is not told.
    #[cfg(test)]
    pub(crate) fn put_setting_unseen_for_test(&self, tenant: TenantId, name: &str, value: &str) {
        let mut tx = self.registry.immediate().expect("a write");
        tx.put_setting(tenant, name, value).expect("the row");
        commit(tx).expect("committed");
    }

    /// Drops a removed tenant's limits from this server's table.
    pub(super) fn forget_limits(&self, tenant: TenantId) {
        if let Some(table) = self.limits.get() {
            table.remove(tenant);
        }
    }
}
