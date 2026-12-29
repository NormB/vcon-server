// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! What `check` reads of the registry: each tenant's Store examined under
//! its own retention period, rotations left part way, and tenant removals
//! since the master key was last rotated. Reading changes nothing.

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::{OpenFailure, TenantError, Tenants, io, stored_retention};
use crate::audit::Action;
use crate::clock::from_nanos;
use crate::ids::TenantId;
use crate::retention::Retention;
use crate::store::{Examination, ExamineError};

/// One tenant as `check` found it.
#[derive(Debug)]
pub struct TenantExamination {
    pub id: TenantId,
    pub name: String,
    /// A key rotation of this tenant was stopped part way.
    pub rotation_stopped: bool,
    /// Its Store examined, or why it was not.
    pub store: Result<Examination, Unexamined>,
}

/// Why a tenant's Store was not examined: it did not open, or it opened
/// and the examination failed, as when the objects cannot be read.
#[derive(Debug)]
pub enum Unexamined {
    /// The Store did not open.
    Open(OpenFailure),
    /// The Store opened, and examining it failed.
    Examine(ExamineError),
}

/// The registry as `check` found it.
#[derive(Debug)]
pub struct RegistryExamination {
    pub tenants: Vec<TenantExamination>,
    /// Tenants removed since the master key was last rotated: their keys
    /// are destroyed only by the next rotation.
    pub removed_since_master: u64,
    /// When the oldest of those removals was made.
    pub oldest_removed_since_master: Option<OffsetDateTime>,
    /// The wraps counted against the master key.
    pub master_key_wraps: u64,
}

/// Whether every tenant's data is under its current key, as `serve`
/// requires before it starts: counts of tenants only, never which, and no
/// path, since a path names a tenant.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyOrder {
    /// Tenants whose key does not unwrap under the master key.
    pub wrapped_elsewhere: u64,
    /// Tenants with a key rotation stopped part way.
    pub rotations_stopped: u64,
    /// Tenants whose catalog does not open under their key, or with a
    /// version row naming another key.
    pub data_under_other_keys: u64,
    /// Tenants whose Store did not open for a reason other than its key,
    /// such as files this process may not use.
    pub catalogs_unopened: u64,
    /// The system's error for the first of those that has one, such as
    /// `Permission denied (os error 13)`.
    pub unopened_error: Option<String>,
}

impl KeyOrder {
    pub fn is_sound(&self) -> bool {
        *self == KeyOrder::default()
    }
}

/// Work that only a key rotation finishes: purges since each tenant key's
/// rotation, and tenant removals since the master key's. Read from the
/// audit logs only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RotationBacklog {
    pub tenants_with_purges: u64,
    pub purges: u64,
    pub oldest_purge: Option<OffsetDateTime>,
    pub removals: u64,
    pub oldest_removal: Option<OffsetDateTime>,
}

impl Tenants {
    /// Sets how many tenant keys [`Tenants::key_order`] unwraps at once
    /// (`key_wrap.start_parallel`); 0 is taken as 1.
    pub fn set_start_parallel(&self, n: usize) {
        self.start_parallel
            .store(n.max(1), std::sync::atomic::Ordering::Relaxed);
    }

    /// How many tenant keys [`Tenants::key_order`] unwraps at once.
    #[must_use]
    pub fn start_parallel(&self) -> usize {
        self.start_parallel
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Counts the tenants whose data is not all under their current key.
    pub fn key_order(&self) -> Result<KeyOrder, TenantError> {
        self.key_order_and_packed(false).map(|(order, _)| order)
    }

    /// [`Tenants::key_order`], and with `count_packed` also how many
    /// tenants have a version packed into a pack file
    /// ([`Tenants::tenants_with_packed_versions`]), in the same pass: each
    /// Store is opened once, so with `max_open_tenants` a start does not
    /// open again the Stores the key check closed. The count is of the
    /// tenants whose Store opened; read it only when the order is sound.
    pub(crate) fn key_order_and_packed(
        &self,
        count_packed: bool,
    ) -> Result<(KeyOrder, u64), TenantError> {
        let rows = self.registry.snapshot()?.tenants()?;
        let opens = self.unwrap_all(&rows);
        let mut order = KeyOrder::default();
        let mut packed = 0;
        for (row, opens) in rows.into_iter().zip(opens) {
            let (id, pending) = (row.id, row.pending.is_some());
            if !opens {
                order.wrapped_elsewhere += 1;
                continue;
            }
            if pending {
                order.rotations_stopped += 1;
            }
            let elsewhere = match self.store_or_why(id) {
                Ok(store) => {
                    if count_packed && store.packed_versions().map_err(io)? > 0 {
                        packed += 1;
                    }
                    store.rows_under_other_keys().map_err(io)? > 0
                }
                Err(OpenFailure::WrongKey) => true,
                Err(failure) => {
                    order.catalogs_unopened += 1;
                    if let Some(cause) = failure.cause() {
                        order.unopened_error.get_or_insert(cause);
                    }
                    false
                }
            };
            if elsewhere {
                order.data_under_other_keys += 1;
            }
        }
        Ok((order, packed))
    }

    /// Whether each row's tenant key unwraps, in the rows' order, with at
    /// most `start_parallel` unwraps in flight: each worker takes the next
    /// row until none is left.
    fn unwrap_all(&self, rows: &[crate::backend::TenantRow]) -> Vec<bool> {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let opens: Vec<std::sync::atomic::AtomicBool> = rows
            .iter()
            .map(|_| std::sync::atomic::AtomicBool::new(false))
            .collect();
        let workers = self.start_parallel().min(rows.len());
        let wrap = &*self.wrap;
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(row) = rows.get(at) else { break };
                        let ok = wrap.unwrap(row.id, &row.wrapped, row.kek.as_ref()).is_ok();
                        opens[at].store(ok, std::sync::atomic::Ordering::Relaxed);
                    }
                });
            }
        });
        opens
            .into_iter()
            .map(std::sync::atomic::AtomicBool::into_inner)
            .collect()
    }

    /// How many tenants have a version packed into a pack file: with any,
    /// `serve` needs `[storage.parquet]`.
    pub fn tenants_with_packed_versions(&self) -> Result<u64, TenantError> {
        let rows = self.registry.snapshot()?.tenants()?;
        let mut count = 0;
        for row in rows {
            if self.store(row.id)?.packed_versions().map_err(io)? > 0 {
                count += 1;
            }
        }
        Ok(count)
    }

    /// The time now by the registry's clock, the clock that wrote the
    /// purge, removal and store times the rotation warning and `check`
    /// judge: on a database the database's, so a server's host clock set
    /// apart from it changes no verdict; on a data directory this
    /// process's, as `Tenants::now_in` reads it.
    pub fn registry_clock(&self) -> Result<OffsetDateTime, TenantError> {
        let mut tx = self.registry.snapshot()?;
        let now = self.now_in(tx.as_mut())?;
        from_nanos(now).ok_or(TenantError::Io)
    }

    /// The rotation backlog: purges per tenant since its key's rotation,
    /// and removals since the master key's.
    pub fn rotation_backlog(&self) -> Result<RotationBacklog, TenantError> {
        let rows = self.registry.snapshot()?.tenants()?;
        let mut backlog = RotationBacklog::default();
        for row in rows {
            let key_since = from_nanos(row.key_since).ok_or(TenantError::Io)?;
            let (purges, oldest) = self
                .for_job(row.id, |store| store.purges_since(key_since))?
                .map_err(io)?;
            if purges > 0 {
                backlog.tenants_with_purges += 1;
                backlog.purges += purges;
                backlog.oldest_purge = earliest(backlog.oldest_purge, oldest);
            }
        }
        (backlog.removals, backlog.oldest_removal) = self.removals_since_master()?;
        Ok(backlog)
    }

    /// Each tenant's purges for `GET /metrics`: those its log records and
    /// those since its key's rotation, as `check` counts them. A tenant
    /// whose catalog cannot be opened or read is counted as unread, so one
    /// such tenant does not hide the others.
    ///
    /// # Errors
    ///
    /// The registry cannot be read.
    pub fn purges(&self) -> Result<crate::metrics::Purges, TenantError> {
        let rows = self.registry.snapshot()?.tenants()?;
        let mut purges = crate::metrics::Purges::default();
        for row in rows {
            let key_since = from_nanos(row.key_since).ok_or(TenantError::Io)?;
            let counted = self
                .for_job(row.id, |store| {
                    let (recorded, awaiting_rotation) = store.purge_counts(key_since).ok()?;
                    Some((recorded, awaiting_rotation, store.wraps_counted().ok()?))
                })
                .ok()
                .flatten();
            match counted {
                Some((recorded, awaiting_rotation, key_wraps)) => {
                    purges.tenants.push(crate::metrics::TenantPurges {
                        tenant: row.id,
                        recorded,
                        awaiting_rotation,
                        key_wraps,
                    });
                }
                None => purges.unread += 1,
            }
        }
        purges.master_key_wraps = self.master_key_wraps()?;
        purges.keys_expiring_soon = self.keys_expiring_soon()?.len() as u64;
        Ok(purges)
    }

    /// The wraps counted against the master key.
    fn master_key_wraps(&self) -> Result<u64, TenantError> {
        self.registry.snapshot()?.master_wraps(self.wrap.key_id())
    }

    /// The process's metrics, which every listener counts in.
    #[must_use]
    pub fn metrics(&self) -> &crate::metrics::Metrics {
        &self.metrics
    }

    /// The text `GET /metrics` answers: the process's counts and each
    /// tenant's [`purges`](Tenants::purges), read again once the last
    /// reading is [`READ_AGAIN`](crate::metrics::READ_AGAIN) old.
    ///
    /// # Errors
    ///
    /// The registry cannot be read.
    pub fn metrics_text(&self) -> Result<String, TenantError> {
        let purges = self.metrics.purges(|| self.purges())?;
        let mut text = self.metrics.text(&purges) + &crate::tls::unapproved::text();
        if let Some(losses) = self.lock_losses() {
            text += &crate::metrics::lock_losses_text(losses);
        }
        Ok(text)
    }

    /// Tenant removals since the master key's rotation, and the oldest.
    fn removals_since_master(&self) -> Result<(u64, Option<OffsetDateTime>), TenantError> {
        let (since, removals) = {
            let mut tx = self.registry.snapshot()?;
            let since = tx.master_since(self.wrap.key_id())?;
            let removals = tx.record_times(Action::TenantRemove, 204)?;
            (since, removals)
        };
        let since = since
            .map(|s| from_nanos(s).ok_or(TenantError::Io))
            .transpose()?;
        let (mut count, mut oldest) = (0, None);
        for at in removals {
            let at = OffsetDateTime::parse(&at, &Rfc3339).map_err(io)?;
            if since.is_none_or(|since| at >= since) {
                count += 1;
                oldest = earliest(oldest, Some(at));
            }
        }
        Ok((count, oldest))
    }

    /// Examines every tenant at `now`, under its own retention period or
    /// `default`.
    pub fn examine(
        &self,
        default: Retention,
        now: OffsetDateTime,
    ) -> Result<RegistryExamination, TenantError> {
        let rows = self.registry.snapshot()?.tenants()?;
        let time = |nanos| from_nanos(nanos).ok_or(TenantError::Io);
        let mut tenants = Vec::new();
        for row in rows {
            let (id, name, retention, key_since) = (row.id, row.name, row.retention, row.key_since);
            let rotation_stopped = row.pending.is_some();
            let retention = super::kept_for(stored_retention(retention)?, default);
            let key_since = time(key_since)?;
            let store = self
                .store_or_why(id)
                .map_err(Unexamined::Open)
                .and_then(|store| {
                    store
                        .examine(retention, key_since, now)
                        .map_err(Unexamined::Examine)
                });
            tenants.push(TenantExamination {
                id,
                name,
                rotation_stopped,
                store,
            });
        }
        let (removed_since_master, oldest_removed_since_master) = self.removals_since_master()?;
        let found = RegistryExamination {
            tenants,
            removed_since_master,
            oldest_removed_since_master,
            master_key_wraps: self.master_key_wraps()?,
        };
        Ok(found)
    }
}

/// The earlier of two times, either of which may be absent.
fn earliest(a: Option<OffsetDateTime>, b: Option<OffsetDateTime>) -> Option<OffsetDateTime> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod examine_tests {
    use time::macros::datetime;

    use super::super::tests::fixture;
    use super::*;
    use crate::audit::Actor;
    use crate::store::Caller;
    use crate::store::testing::vcon;

    const CALLER: Caller = Caller {
        key: crate::ids::KeyId([7; 8]),
    };

    #[test]
    fn each_tenant_is_examined_under_its_own_period_or_the_default() {
        let f = fixture();
        let own = f
            .tenants
            .create(Actor::Cli, "own", Some(Retention::Days(1)))
            .expect("made");
        let default = f.tenants.create(Actor::Cli, "default", None).expect("made");
        for id in [own, default] {
            let store = f.tenants.store(id).expect("store");
            let (found, body) = vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc46", "kept");
            store.create(&CALLER, &found, &body).expect("stored");
            store
                .delete(&CALLER, found.uuid, Retention::Years(7))
                .expect("deleted");
        }
        let found = f
            .tenants
            .examine(Retention::Years(7), datetime!(2026-10-30 12:00 UTC))
            .expect("examined");
        let by_name = |name: &str| found.tenants.iter().find(|t| t.name == name).expect(name);
        let own = by_name("own");
        assert_eq!(
            own.store.as_ref().expect("opens").due,
            1,
            "a day has passed"
        );
        assert!(!own.rotation_stopped);
        assert_eq!(by_name("default").store.as_ref().expect("opens").due, 0);
        assert_eq!(found.tenants.len(), 2);
    }

    #[test]
    fn a_rotation_stopped_part_way_is_reported_and_a_catalog_that_does_not_open_too() {
        let f = fixture();
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        *f.tenants.hooks.rekey_stop.lock().expect("hook") =
            Some(super::super::rekey::RekeyStep::Reencrypted);
        assert_eq!(f.tenants.rekey_tenant(Actor::Cli, id), Err(TenantError::Io));
        let found = f
            .tenants
            .examine(Retention::Years(7), datetime!(2026-10-23 12:00 UTC))
            .expect("examined");
        let acme = &found.tenants[0];
        assert!(acme.rotation_stopped);
        assert!(
            matches!(acme.store, Err(Unexamined::Open(OpenFailure::WrongKey))),
            "its catalog is under the pending key: {:?}",
            acme.store
        );
    }

    /// A tenant's files this process may not write, such as ones a command
    /// run as root left, are reported as that, with the path and the
    /// system's error; only a key that does not open the catalog is a key
    /// problem.
    #[test]
    fn a_catalog_the_process_may_not_open_is_an_access_failure_not_a_key_one() {
        use std::os::unix::fs::PermissionsExt;
        let f = fixture();
        // Made, but not yet opened through the registry, as at start-up.
        let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
        let dir = f.dir.path().join("tenants").join(id.to_string());
        let mode =
            |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).expect("chmod");
        mode(0o500);
        let order = f.tenants.key_order();
        let found = f
            .tenants
            .examine(Retention::Years(7), datetime!(2026-10-23 12:00 UTC));
        mode(0o700);
        let order = order.expect("read");
        assert_eq!(order.data_under_other_keys, 0, "{order:?}");
        assert_eq!(order.catalogs_unopened, 1, "{order:?}");
        assert_eq!(
            order.unopened_error.as_deref(),
            Some("Permission denied (os error 13)")
        );
        assert!(!order.is_sound());
        match &found.expect("examined").tenants[0].store {
            Err(Unexamined::Open(OpenFailure::Access { path, error })) => {
                assert_eq!(path, &dir);
                assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
            }
            other => panic!("{other:?}"),
        }
        assert!(
            f.tenants.key_order().expect("read").is_sound(),
            "once allowed"
        );
    }

    /// The tenants with a version whose catalog row names a pack file, as
    /// a pack run leaves them: counted per tenant, not per version, and
    /// none while every version is in its object.
    #[test]
    fn tenants_with_packed_versions_are_counted() {
        let f = fixture();
        let mut ids = Vec::new();
        for name in ["acme", "beta", "gamma"] {
            let id = f.tenants.create(Actor::Cli, name, None).expect("made");
            let store = f.tenants.store(id).expect("store");
            for n in 0..2 {
                let (found, body) = vcon(&format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc4{n}"), "k");
                store.create(&CALLER, &found, &body).expect("stored");
            }
            ids.push(id);
        }
        assert_eq!(
            f.tenants.tenants_with_packed_versions(),
            Ok(0),
            "every version in its object"
        );
        // Both versions of the first tenant, and one of the second.
        for (id, limit) in [(ids[0], 2_i64), (ids[1], 1)] {
            let store = f.tenants.store(id).expect("store");
            let changed = store
                .conn_for_test()
                .execute(
                    "UPDATE version SET place_file = randomblob(16), place_group = 0, place_row = 0
                     WHERE version IN (SELECT version FROM version ORDER BY version LIMIT ?1)",
                    [limit],
                )
                .expect("placed in a pack file");
            assert_eq!(i64::try_from(changed), Ok(limit), "placed");
        }
        assert_eq!(
            f.tenants.tenants_with_packed_versions(),
            Ok(2),
            "two tenants, one with a single packed version"
        );
    }

    mod key_order {
        use super::*;
        use crate::envelope::{self, Context, Key};
        use crate::tenants::rekey::RekeyStep;

        fn with_vcons(f: &super::super::super::tests::Fixture) -> TenantId {
            let id = f.tenants.create(Actor::Cli, "acme", None).expect("made");
            let store = f.tenants.store(id).expect("store");
            for n in 0..3 {
                let (found, body) = vcon(&format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc4{n}"), "k");
                store.create(&CALLER, &found, &body).expect("stored");
            }
            id
        }

        #[test]
        fn a_sound_registry_is_in_order() {
            let f = fixture();
            with_vcons(&f);
            assert!(f.tenants.key_order().expect("read").is_sound());
        }

        #[test]
        fn a_rotation_stopped_at_any_step_is_out_of_order() {
            for (step, data) in [
                (RekeyStep::Pending, 0),
                (RekeyStep::Batch, 1),
                (RekeyStep::Rewrapped, 1),
                (RekeyStep::Reencrypted, 1),
            ] {
                let f = fixture();
                let id = with_vcons(&f);
                *f.tenants.hooks.rekey_stop.lock().expect("hook") = Some(step);
                assert!(f.tenants.rekey_in_batches(Actor::Cli, id, 2).is_err());
                assert_eq!(
                    f.tenants.key_order().expect("read"),
                    KeyOrder {
                        wrapped_elsewhere: 0,
                        rotations_stopped: 1,
                        data_under_other_keys: data,
                        ..KeyOrder::default()
                    },
                    "{step:?}"
                );
                f.tenants.rekey_tenant(Actor::Cli, id).expect("finished");
                assert!(f.tenants.key_order().expect("read").is_sound(), "{step:?}");
            }
        }

        #[test]
        fn a_tenant_key_wrapped_under_another_key_is_out_of_order() {
            let f = fixture();
            let id = with_vcons(&f);
            let other = Key::generate().expect("key");
            let foreign =
                envelope::wrap(&other, &Context::Tenant { tenant: id }, &f.tenant_key(id));
            f.conn()
                .execute(
                    "UPDATE tenant SET wrapped_tenant_key = ?1 WHERE id = ?2",
                    rusqlite::params![foreign, id.0],
                )
                .expect("rewritten");
            f.tenants.close(id);
            assert_eq!(f.tenants.key_order().expect("read").wrapped_elsewhere, 1);
        }
    }

    #[test]
    fn the_rotation_backlog_counts_purges_and_removals_from_the_logs() {
        let f = fixture();
        let purging = f
            .tenants
            .create(Actor::Cli, "purging", Some(Retention::Days(0)))
            .expect("made");
        f.tenants.create(Actor::Cli, "quiet", None).expect("made");
        let gone = f.tenants.create(Actor::Cli, "gone", None).expect("made");
        let store = f.tenants.store(purging).expect("store");
        for (n, at) in [
            (0, datetime!(2026-10-24 10:00 UTC)),
            (1, datetime!(2026-10-24 11:00 UTC)),
        ] {
            f.clock.set(at);
            let (found, body) = vcon(&format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc4{n}"), "k");
            store.create(&CALLER, &found, &body).expect("stored");
            store
                .delete(&CALLER, found.uuid, Retention::Days(0))
                .expect("deleted and purged");
        }
        drop(store);
        f.clock.set(datetime!(2026-10-24 12:00 UTC));
        f.tenants
            .remove(Actor::Cli, gone, crate::tenants::Removal::Empty)
            .expect("removed");
        assert_eq!(
            f.tenants.rotation_backlog().expect("read"),
            RotationBacklog {
                tenants_with_purges: 1,
                purges: 2,
                oldest_purge: Some(datetime!(2026-10-24 10:00 UTC)),
                removals: 1,
                oldest_removal: Some(datetime!(2026-10-24 12:00 UTC)),
            }
        );
    }

    #[test]
    fn removals_since_the_master_key_was_rotated_are_counted() {
        let f = fixture();
        let gone = f.tenants.create(Actor::Cli, "gone", None).expect("made");
        f.tenants.create(Actor::Cli, "kept", None).expect("made");
        f.clock.set(datetime!(2026-10-24 08:00 UTC));
        f.tenants
            .remove(Actor::Cli, gone, crate::tenants::Removal::Empty)
            .expect("removed");
        // A removal from before the master key's rotation, and a refused one.
        f.conn()
            .execute_batch(
                "INSERT INTO audit (at, actor, action, target, version, status, count)
                 VALUES ('2026-10-01T00:00:00Z', 'cli', 'tenant_remove', NULL, NULL, 204, 1),
                        ('2026-10-24T09:00:00Z', 'cli', 'tenant_remove', NULL, NULL, 409, 1);",
            )
            .expect("older records");
        let found = f
            .tenants
            .examine(Retention::Years(7), datetime!(2026-10-25 12:00 UTC))
            .expect("examined");
        assert_eq!(found.removed_since_master, 1);
        assert_eq!(
            found.oldest_removed_since_master,
            Some(datetime!(2026-10-24 08:00 UTC))
        );
        assert_eq!(found.tenants.len(), 1);
    }
}
