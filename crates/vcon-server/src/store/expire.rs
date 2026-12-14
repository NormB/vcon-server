// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The expiry of a live vCon, and its renewal. A tenant that sets
//! `live_retention` has each live vCon expire when that period has passed
//! since the latest of its current version's store time, its last renewal
//! and the time the setting was last set; the purge sweep then deletes it,
//! as `DELETE /vcons/{uuid}` does. The renewal time is catalog metadata
//! beside the vCon: it makes no version, changes no ETag and touches no
//! sealed object.

use time::OffsetDateTime;
use uuid::Uuid;

use super::between::Between;
use super::{Caller, State, Store, StoreError, commit, state};
use crate::audit::{Action, Actor, Entry};
use crate::backend::LiveClock;
use crate::clock::{from_nanos, nanos};
use crate::retention::Retention;

/// A tenant's `live_retention` in force: the period, and when the setting
/// was last turned on or changed. Nothing expires earlier than one period
/// after `since`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Live {
    pub period: Retention,
    pub since: OffsetDateTime,
}

/// How many vCons a step reads at a time.
const PAGE: i64 = 256;

/// When the vCon `clock` describes expires under `live`: the period after
/// the latest of its current version's store time, its last renewal and
/// `live.since`. The last is the safety floor: whatever the vCon's age,
/// nothing expires earlier than one period after the setting was set.
/// None if that time is past the last time this build can hold, or a time
/// of the catalog does not read back: such a vCon never expires.
fn expires_at(clock: &LiveClock, live: Live) -> Option<OffsetDateTime> {
    let latest = clock
        .stored_at
        .max(clock.renewed_at.unwrap_or(i64::MIN))
        .max(nanos(live.since));
    live.period.after(from_nanos(latest)?)
}

/// Whether the vCon `clock` describes is due to expire at `now` under
/// `live`: its period has passed, as the purge rule counts one, and it has
/// no legal hold.
pub fn expired(clock: &LiveClock, live: Live, now: OffsetDateTime) -> bool {
    !clock.held && expires_at(clock, live).is_some_and(|end| end <= now)
}

/// What an expiry step did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExpireReport {
    /// vCons expired.
    pub expired: u64,
}

impl Store {
    /// Renews a live `uuid`: its renewal time is set to now, so it expires
    /// one full period after now at the earliest. A deleted or purged uuid
    /// is Gone, one never stored NotFound. Recorded as `renew`.
    pub fn renew(&self, who: &Caller, uuid: Uuid) -> Result<(), StoreError> {
        let mut tx = self.catalog.immediate()?;
        let answer = match state(&mut tx, uuid)? {
            State::Gone => Err(StoreError::Gone),
            State::Absent => Err(StoreError::NotFound),
            State::Live(_) => Ok(()),
        };
        let answer = answer.and_then(|()| {
            let now = self.now_in(tx.as_mut())?;
            tx.set_renewed_at(uuid, now)
        });
        let status = match &answer {
            Ok(()) => 204,
            Err(StoreError::Gone) => 410,
            Err(_) => 404,
        };
        let entry = Entry {
            actor: Actor::Key(who.key),
            action: Action::Renew,
            target: Some(uuid.to_string()),
            version: None,
            status,
        };
        self.record(&mut tx, &entry)?;
        commit(tx)?;
        answer
    }

    /// Expires every live vCon that is due under `live`.
    pub fn expire_due_until(
        &self,
        live: Live,
        stopping: &dyn Fn() -> bool,
    ) -> Result<ExpireReport, StoreError> {
        self.expire_pages(live, PAGE, true, stopping)
    }

    /// `expire_due_until`, reading `page` vCons at a time. With `guard`
    /// off the step does not stop early inside the floor, so a test can
    /// see that the rule of each vCon's own transaction holds the floor.
    pub(super) fn expire_pages(
        &self,
        live: Live,
        page: i64,
        guard: bool,
        stopping: &dyn Fn() -> bool,
    ) -> Result<ExpireReport, StoreError> {
        let between = Between::new(stopping);
        let now =
            from_nanos(self.read(|tx| self.now_in(tx.as_mut()))?).ok_or(StoreError::Damaged)?;
        // Nothing expires before one period after the setting was set, so
        // a setting just turned on lists no vCon at all.
        if guard
            && live
                .period
                .after(live.since)
                .is_none_or(|floor| now < floor)
        {
            return Ok(ExpireReport::default());
        }
        // A vCon older than the period's shortest span is a candidate;
        // each is judged exactly, in the transaction that deletes it.
        let Some(oldest) = now.checked_sub(live.period.shortest()) else {
            return Ok(ExpireReport::default());
        };
        let by = nanos(oldest);
        let mut report = ExpireReport::default();
        let mut after = None;
        loop {
            let listed = self.read(|tx| tx.expirable(by, after, page))?;
            // A hold, a renewal or a delete may commit here, between the
            // listing and each vCon's own transaction, which judges again.
            self.pause();
            let Some(last) = listed.last() else { break };
            after = Some((last.listed_at, last.uuid));
            let full = i64::try_from(listed.len()).is_ok_and(|n| n >= page);
            for clock in &listed {
                if between.stop() {
                    return Ok(report);
                }
                if self.expire_one(live, clock.uuid)? {
                    report.expired += 1;
                }
            }
            if !full {
                break;
            }
        }
        Ok(report)
    }

    /// Expires `uuid` if it is due: a delete, recorded as `expire` by the
    /// sweep. False if it is not, or is gone.
    fn expire_one(&self, live: Live, uuid: Uuid) -> Result<bool, StoreError> {
        let mut tx = self.catalog.immediate()?;
        let Some(clock) = tx.live_clock(uuid)? else {
            return Ok(false);
        };
        let at = self.now_in(tx.as_mut())?;
        if !expired(&clock, live, from_nanos(at).ok_or(StoreError::Damaged)?) {
            return Ok(false);
        }
        tx.mark_deleted(uuid, at)?;
        let entry = Entry {
            actor: Actor::Sweep,
            action: Action::Expire,
            target: Some(uuid.to_string()),
            version: None,
            status: 200,
        };
        self.record(&mut tx, &entry)?;
        commit(tx)?;
        Ok(true)
    }
}
