// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! What `GET /admin/inventory` reads from the registry and the tenants'
//! catalogs ([`crate::inventory`]): counts and times, and the ids of keys,
//! never a tenant's name, a key's label, a token or a uuid.
//!
//! The reading opens every tenant's catalog, as the purge counts of
//! `GET /metrics` do, so the inventory keeps it for a while. A tenant whose
//! catalog does not open is counted, by why, and the others are read.

use time::OffsetDateTime;

use super::limits::stored as stored_limits;
use super::{OpenFailure, TenantError, Tenants, from_nanos};
use crate::audit::Action;
use crate::audit::server::StoredServer;
use crate::backend::KeyRow;
use crate::envelope::WrapLimit;
use crate::ids::KeyId;
use crate::limits::{Quota, Usage};

/// The share of a quota from which a tenant is counted as near it, in
/// percent.
pub const NEAR_QUOTA_PERCENT: u64 = 90;

/// One reading of the registry and the catalogs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The registry's clock when it was read, in nanoseconds.
    pub now: i64,
    /// The tenants the registry holds.
    pub tenants: u64,
    /// Tenants whose catalog did not open or could not be read: counted
    /// here and in nothing below.
    pub unread: u64,
    /// Of those, the catalogs at a schema version this build does not
    /// know, written by a newer release.
    pub newer_schema: u64,
    /// Of those, the catalogs at an older schema version that were not
    /// brought up to this build's.
    pub older_schema: u64,
    /// The storage of the tenants whose usage is counted, added up.
    pub usage: Usage,
    /// Tenants read whose usage is not counted yet (`tenant recount`).
    pub uncounted: u64,
    /// Tenants at [`NEAR_QUOTA_PERCENT`] or more of a storage quota.
    pub near_quota: u64,
    /// Purges since each tenant key's last rotation, added up: their
    /// copies stay readable on backups until `rekey tenant`.
    pub purges_awaiting_rotation: u64,
    /// The tenants with such purges.
    pub tenants_awaiting_rotation: u64,
    /// The oldest such purge.
    pub oldest_awaiting_rotation: Option<OffsetDateTime>,
    /// Tenant keys with 2^31 or more wraps counted.
    pub tenant_keys_past_wrap_warning: u64,
    /// The oldest of the tenant keys' last rotations.
    pub oldest_tenant_key: Option<OffsetDateTime>,
    /// The master key's id.
    pub master_key: KeyId,
    /// The wraps counted against the master key.
    pub master_key_wraps: u64,
    /// When the master key's use began, if recorded.
    pub master_key_since: Option<OffsetDateTime>,
    /// Every access key, tenants' and operators', revoked ones included.
    pub keys: Vec<KeyRow>,
    /// The time of the newest `backup` the admin log records as done.
    pub last_backup: Option<OffsetDateTime>,
    /// The newest server checkpoint.
    pub server_checkpoint: Option<StoredServer>,
}

impl Reading {
    /// Whether the master key has 2^31 or more wraps counted.
    #[must_use]
    pub fn master_key_past_wrap_warning(&self) -> bool {
        crate::envelope::wrap_limit(self.master_key_wraps) != WrapLimit::Allow
    }
}

/// Whether `usage` is at [`NEAR_QUOTA_PERCENT`] or more of a limit of
/// `quota`.
#[must_use]
pub fn near_quota(usage: Usage, quota: Quota) -> bool {
    let near = |used: u64, limit: Option<u64>| {
        limit.is_some_and(|limit| {
            u128::from(used) * 100 >= u128::from(limit) * u128::from(NEAR_QUOTA_PERCENT)
        })
    };
    near(usage.bytes, quota.bytes) || near(usage.vcons, quota.vcons)
}

impl Tenants {
    /// Reads the registry and every tenant's catalog for the inventory,
    /// with `default_quota` for a tenant that sets no quota of its own.
    /// Nothing is recorded or written.
    ///
    /// # Errors
    ///
    /// The registry cannot be read.
    pub fn fleet_reading(&self, default_quota: Quota) -> Result<Reading, TenantError> {
        let (now, rows, keys, master_since, master_key_wraps, backups, server_checkpoint, limits) = {
            let mut tx = self.registry.snapshot()?;
            let now = self.now_in(tx.as_mut())?;
            let rows = tx.tenants()?;
            let keys = tx.keys(None)?;
            let master_since = tx.master_since(self.wrap.key_id())?;
            let wraps = tx.master_wraps(self.wrap.key_id())?;
            let backups = tx.record_times(Action::Backup, 200)?;
            let checkpoint = tx
                .newest_server_checkpoint()
                .map_err(|_| TenantError::AuditFailed)?;
            let limits = tx.all_limits()?;
            // The snapshot ends here, before any tenant's Store is opened.
            drop(tx);
            (
                now,
                rows,
                keys,
                master_since,
                wraps,
                backups,
                checkpoint,
                limits,
            )
        };
        let time = |nanos| from_nanos(nanos).ok_or(TenantError::Io);
        let mut reading = Reading {
            now,
            tenants: rows.len() as u64,
            unread: 0,
            newer_schema: 0,
            older_schema: 0,
            usage: Usage::default(),
            uncounted: 0,
            near_quota: 0,
            purges_awaiting_rotation: 0,
            tenants_awaiting_rotation: 0,
            oldest_awaiting_rotation: None,
            tenant_keys_past_wrap_warning: 0,
            oldest_tenant_key: None,
            master_key: self.wrap.key_id(),
            master_key_wraps,
            master_key_since: master_since.map(time).transpose()?,
            keys,
            last_backup: backups
                .iter()
                .filter_map(|at| {
                    OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339).ok()
                })
                .max(),
            server_checkpoint,
        };
        for row in rows {
            let key_since = time(row.key_since)?;
            reading.oldest_tenant_key = earliest(reading.oldest_tenant_key, Some(key_since));
            let read = self.for_job_or_why(row.id, |store| {
                let (purges, oldest) = store.purges_since(key_since)?;
                let wraps = store.wraps_counted()?;
                let usage = store.counted_usage()?;
                Ok::<_, crate::store::StoreError>((purges, oldest, wraps, usage))
            });
            let read = match read {
                Ok(read) => read,
                Err(why) => {
                    reading.unread += 1;
                    match why {
                        OpenFailure::Refused(TenantError::UnknownSchema(_)) => {
                            reading.newer_schema += 1;
                        }
                        OpenFailure::Catalog(cause)
                            if crate::backend::older_schema(&*cause).is_some() =>
                        {
                            reading.older_schema += 1;
                        }
                        _ => {}
                    }
                    continue;
                }
            };
            let Ok((purges, oldest, wraps, usage)) = read else {
                reading.unread += 1;
                continue;
            };
            if purges > 0 {
                reading.tenants_awaiting_rotation += 1;
                reading.purges_awaiting_rotation += purges;
                reading.oldest_awaiting_rotation =
                    earliest(reading.oldest_awaiting_rotation, oldest);
            }
            if crate::envelope::wrap_limit(wraps) != WrapLimit::Allow {
                reading.tenant_keys_past_wrap_warning += 1;
            }
            match usage {
                None => reading.uncounted += 1,
                Some(usage) => {
                    reading.usage.bytes = reading.usage.bytes.saturating_add(usage.bytes);
                    reading.usage.versions = reading.usage.versions.saturating_add(usage.versions);
                    reading.usage.vcons = reading.usage.vcons.saturating_add(usage.vcons);
                    let own: Vec<(String, String)> = limits
                        .iter()
                        .filter(|(tenant, _, _)| *tenant == row.id)
                        .map(|(_, name, value)| (name.clone(), value.clone()))
                        .collect();
                    if near_quota(usage, stored_limits(&own)?.quota(default_quota)) {
                        reading.near_quota += 1;
                    }
                }
            }
        }
        Ok(reading)
    }
}

/// The earlier of two times, either of which may be absent.
fn earliest(a: Option<OffsetDateTime>, b: Option<OffsetDateTime>) -> Option<OffsetDateTime> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}
