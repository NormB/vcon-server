//! A vCon's consent record: set, read and revoked by uuid. The record is
//! catalog metadata beside the vCon: none of these calls adds a version,
//! changes the current one or touches the sealed object. Each call is
//! recorded, and a uuid that is purged or deleted is Gone, one never
//! stored NotFound, as for every other per-uuid call.

use uuid::Uuid;

use super::{Caller, State, Store, StoreError, Tx, commit, state};
use crate::audit::{Action, Actor, Entry};
use crate::consent::Consent;

/// The status a call records for `answer`, `ok` when it succeeded.
fn status<T>(answer: &Result<T, StoreError>, ok: u16) -> u16 {
    match answer {
        Ok(_) => ok,
        Err(StoreError::Gone) => 410,
        Err(StoreError::NotFound) => 404,
        Err(_) => 500,
    }
}

/// The record of a uuid that is live, or why there is none: NotFound for
/// a uuid never stored and for a live one with no record.
fn found(tx: &mut Tx, uuid: Uuid) -> Result<Consent, StoreError> {
    match state(tx, uuid)? {
        State::Gone => Err(StoreError::Gone),
        State::Absent => Err(StoreError::NotFound),
        State::Live(_) => tx.consent(uuid)?.ok_or(StoreError::NotFound),
    }
}

impl Store {
    /// Replaces the consent record of `uuid` with `record`, and clears any
    /// revocation: the record kept never has a `revoked_at` the caller
    /// gave. Answers the record as kept. Recorded as `consent_set`.
    pub fn set_consent(
        &self,
        who: &Caller,
        uuid: Uuid,
        record: &Consent,
    ) -> Result<Consent, StoreError> {
        let kept = Consent {
            revoked_at: None,
            ..record.clone()
        };
        let mut tx = self.catalog.immediate()?;
        let answer = match state(&mut tx, uuid)? {
            State::Gone => Err(StoreError::Gone),
            State::Absent => Err(StoreError::NotFound),
            State::Live(_) => tx.set_consent(uuid, &kept).map(|()| kept),
        };
        self.record_consent(&mut tx, who, Action::ConsentSet, uuid, status(&answer, 200))?;
        commit(tx)?;
        answer
    }

    /// The consent record of `uuid`, revoked or expired or not: the
    /// record is shown as kept and the reader judges it. A live uuid with
    /// no record is NotFound. Recorded as `consent_read`.
    pub fn consent(&self, who: &Caller, uuid: Uuid) -> Result<Consent, StoreError> {
        let mut tx = self.catalog.immediate()?;
        let answer = found(&mut tx, uuid);
        self.record_consent(
            &mut tx,
            who,
            Action::ConsentRead,
            uuid,
            status(&answer, 200),
        )?;
        commit(tx)?;
        answer
    }

    /// Revokes the consent record of `uuid`: its `revoked_at` is set to
    /// now and the record stays. A record already revoked keeps the time
    /// it was revoked at. A live uuid with no record is NotFound. Recorded
    /// as `consent_revoke`.
    pub fn revoke_consent(&self, who: &Caller, uuid: Uuid) -> Result<(), StoreError> {
        let mut tx = self.catalog.immediate()?;
        let answer = found(&mut tx, uuid).and_then(|mut record| {
            if record.revoked_at.is_none() {
                record.revoked_at = Some(self.clock.now());
                tx.set_consent(uuid, &record)?;
            }
            Ok(())
        });
        self.record_consent(
            &mut tx,
            who,
            Action::ConsentRevoke,
            uuid,
            status(&answer, 204),
        )?;
        commit(tx)?;
        answer
    }

    fn record_consent(
        &self,
        tx: &mut Tx,
        who: &Caller,
        action: Action,
        uuid: Uuid,
        status: u16,
    ) -> Result<(), StoreError> {
        let entry = Entry {
            actor: Actor::Key(who.key),
            action,
            target: Some(uuid.to_string()),
            version: None,
            status,
        };
        self.record(tx, &entry)
    }
}
