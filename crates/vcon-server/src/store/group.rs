// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Group commit of reads' audit records. A read ends with a transaction
//! that checks its version is still current and records the read, or, when
//! its first step found the vCon deleted or not there, checks that again
//! and records the refusal; the record must be durable before the read is
//! answered. Reads that reach
//! that step while another read's transaction holds the catalog wait in
//! one queue, and the next of them to run takes the whole queue into one
//! transaction: each read's check and record in a part of its own, then
//! one commit, so one sync of the log makes all of them durable. No read
//! is answered before the commit that holds its record has returned.

use std::sync::{Condvar, Mutex, MutexGuard};

use uuid::Uuid;

use super::{State, Store, StoreError, Tx, commit, state, version_row};
use crate::audit::chain::Detail;
use crate::audit::{Action, Actor, Entry};
use crate::backend::Packed;
use crate::ids::{KeyId, VersionId};
use crate::lock_rank::{self, Rank, Ranked};

/// A read's last step: what it read, and how.
pub(super) struct Confirm {
    pub(super) key: KeyId,
    pub(super) action: Action,
    pub(super) uuid: Uuid,
    /// The version read, or None when the first step found the vCon
    /// deleted or not there.
    pub(super) version: Option<VersionId>,
    /// The status to record of a version that is still current: 200 when
    /// its body opened, 503 when there was no room to read it, else 500.
    pub(super) status: u16,
    /// The version's place when it was read, if it is packed.
    pub(super) place: Option<Packed>,
    /// The purpose the read named, which its record states.
    pub(super) purpose: Option<String>,
}

/// What the last step found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Confirmed {
    /// The version is still current; the read is recorded with the status
    /// its body gave.
    Answer,
    /// The version changed, or its pack file moved: the read starts again.
    /// Nothing is recorded.
    Again,
    /// The vCon is gone or not found; the refusal is recorded.
    Refused(StoreError),
}

/// The reads waiting for their last step, and whether one of them is
/// running it.
#[derive(Default)]
struct Queue {
    /// Some read holds, or is waiting for, the catalog for a batch.
    leading: bool,
    /// The reads not yet taken into a batch, each with its ticket.
    waiting: Vec<(u64, Confirm)>,
    /// The outcomes of batches committed, by ticket, until each read takes
    /// its own.
    done: Vec<(u64, Result<Confirmed, StoreError>)>,
    next: u64,
}

/// The queue of one Store's reads.
#[derive(Default)]
pub(super) struct Group {
    queue: Mutex<Queue>,
    turn: Condvar,
    /// The size of each batch committed, for tests.
    #[cfg(test)]
    pub(super) batches: Mutex<Vec<usize>>,
    /// The parts batches have opened, for tests.
    #[cfg(test)]
    pub(super) parts: std::sync::atomic::AtomicUsize,
}

impl Group {
    fn lock(&self) -> Ranked<MutexGuard<'_, Queue>> {
        let held = lock_rank::take(Rank::Group);
        let queue = self
            .queue
            .lock()
            .expect("no thread panicked holding the queue");
        Ranked::new(held, queue)
    }

    /// Runs `read`'s last step, in a batch with every other read waiting
    /// for it, and returns its outcome once the batch is committed.
    pub(super) fn confirm(&self, store: &Store, read: Confirm) -> Result<Confirmed, StoreError> {
        self.queued(
            read,
            || store.catalog.immediate(),
            |tx, batch| batch_in(store, tx, batch),
        )
    }

    /// `confirm`'s queue: `begin` opens a batch's transaction and `each`
    /// runs the batch in it. Apart from the catalog, so that tests can run
    /// batches that do what no catalog can be made to do, such as panic.
    pub(super) fn queued<T>(
        &self,
        read: Confirm,
        begin: impl Fn() -> Result<T, StoreError>,
        each: impl Fn(T, &[(u64, Confirm)]) -> Vec<Result<Confirmed, StoreError>>,
    ) -> Result<Confirmed, StoreError> {
        let mut queue = self.lock();
        let ticket = queue.next;
        queue.next += 1;
        queue.waiting.push((ticket, read));
        loop {
            if let Some(at) = queue.done.iter().position(|(t, _)| *t == ticket) {
                return queue.done.swap_remove(at).1;
            }
            if queue.leading {
                queue = queue
                    .wait(&self.turn)
                    .expect("no thread panicked holding the queue");
                continue;
            }
            queue.leading = true;
            drop(queue);
            // The lead is dropped, handing the turn on, before the queue is
            // locked again.
            Lead {
                group: self,
                own: ticket,
                taken: Vec::new(),
                outcomes: None,
            }
            .run(&begin, &each);
            queue = self.lock();
        }
    }

    /// The reads waiting for a batch, for tests.
    #[cfg(test)]
    pub(super) fn waiting(&self) -> usize {
        self.lock().waiting.len()
    }

    /// The outcomes no read has taken yet, for tests.
    #[cfg(test)]
    pub(super) fn untaken(&self) -> usize {
        self.lock().done.len()
    }
}

/// The read that runs a batch. Dropped, also on a panic, it gives each read
/// the batch took its outcome and hands the turn on, so no read waits for
/// an outcome or a batch that will not come.
struct Lead<'a> {
    group: &'a Group,
    /// The ticket of the read that leads.
    own: u64,
    /// The reads the batch took, with their tickets: the queue's own list,
    /// kept here so that answering them allocates nothing.
    taken: Vec<(u64, Confirm)>,
    /// Their outcomes, once the batch has run.
    outcomes: Option<Vec<Result<Confirmed, StoreError>>>,
}

impl Lead<'_> {
    fn run<T>(
        &mut self,
        begin: impl Fn() -> Result<T, StoreError>,
        each: impl Fn(T, &[(u64, Confirm)]) -> Vec<Result<Confirmed, StoreError>>,
    ) {
        let tx = begin();
        // Taken once the catalog is held: every read that came while this
        // one waited for it is in the batch.
        self.taken = std::mem::take(&mut self.group.lock().waiting);
        let outcomes = match tx {
            Ok(tx) => each(tx, &self.taken),
            Err(e) => vec![Err(e); self.taken.len()],
        };
        #[cfg(test)]
        self.group
            .batches
            .lock()
            .expect("batches")
            .push(self.taken.len());
        self.outcomes = Some(outcomes);
    }
}

impl Drop for Lead<'_> {
    /// The one place a batch's outcomes are given. A batch that panicked
    /// has none: its transaction was dropped without a commit, so each
    /// other read it took gets an error, and the lead's own read, which is
    /// ending in that panic, is taken out of the queue if no batch took
    /// it, so no later batch records a read that was not answered.
    fn drop(&mut self) {
        let mut queue = self.group.lock();
        match self.outcomes.take() {
            Some(outcomes) => {
                // A batch gives one outcome for each read; a read it gave
                // none fails rather than waits.
                let mut outcomes = outcomes.into_iter();
                let given = self
                    .taken
                    .iter()
                    .map(|&(t, _)| (t, outcomes.next().unwrap_or(Err(StoreError::Io))));
                queue.done.extend(given);
            }
            None => {
                let own = self.own;
                queue.waiting.retain(|(t, _)| *t != own);
                let failed = self
                    .taken
                    .iter()
                    .filter(|&&(t, _)| t != own)
                    .map(|&(t, _)| (t, Err(StoreError::Io)));
                queue.done.extend(failed);
            }
        }
        queue.leading = false;
        drop(queue);
        self.group.turn.notify_all();
    }
}

/// Runs each read's step in `tx`, then commits if any read recorded
/// something; with nothing recorded the transaction is rolled back. With
/// more than one read, each runs in a part of its own, so that one read's
/// failure undoes only its own work (PostgreSQL aborts a whole transaction
/// at a failed statement until its part is rolled back); a lone read needs
/// no part, since the whole transaction is its own. A failed commit fails
/// every read that recorded something; a read that starts again recorded
/// nothing, and still starts again.
fn batch_in(
    store: &Store,
    mut tx: Tx,
    batch: &[(u64, Confirm)],
) -> Vec<Result<Confirmed, StoreError>> {
    #[cfg(test)]
    {
        let hook = store.hooks.in_batch.lock().expect("hook").take();
        if let Some(hook) = hook {
            hook();
        }
    }
    let lone = batch.len() == 1;
    let mut outcomes: Vec<_> = batch
        .iter()
        .map(|(_, read)| {
            if lone {
                one(store, &mut tx, read)
            } else {
                #[cfg(test)]
                store
                    .group
                    .parts
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                in_part(&mut tx, |tx| one(store, tx, read))
            }
        })
        .collect();
    let recorded = |outcome: &Result<Confirmed, StoreError>| {
        matches!(outcome, Ok(Confirmed::Answer | Confirmed::Refused(_)))
    };
    if !outcomes.iter().any(recorded) {
        return outcomes;
    }
    if let Err(e) = commit(tx) {
        for outcome in &mut outcomes {
            if recorded(outcome) {
                *outcome = Err(e);
            }
        }
    }
    outcomes
}

/// `step` in a part of `tx`: kept if it succeeds, undone if it fails.
fn in_part(
    tx: &mut Tx,
    step: impl FnOnce(&mut Tx) -> Result<Confirmed, StoreError>,
) -> Result<Confirmed, StoreError> {
    tx.begin_part()?;
    match step(tx) {
        Ok(outcome) => {
            if let Err(e) = tx.release_part() {
                let _ = tx.rollback_part();
                return Err(e);
            }
            Ok(outcome)
        }
        Err(e) => {
            tx.rollback_part()?;
            Err(e)
        }
    }
}

/// One read's step: the checks and the record the read made in its own
/// transaction before batches.
fn one(store: &Store, tx: &mut Tx, read: &Confirm) -> Result<Confirmed, StoreError> {
    let detail = Detail {
        purpose: read.purpose.as_deref(),
        ..Detail::NONE
    };
    let entry = |status, version| Entry {
        actor: Actor::Key(read.key),
        action: read.action,
        target: Some(read.uuid.to_string()),
        version,
        status,
    };
    match state(tx, read.uuid)? {
        // The version may have moved after its place was read: a packed
        // version's file rewritten and deleted, or an unpacked version
        // packed and its object removed. Read again at the new place. The
        // same place still failing, or a row that does not read, is the
        // answer.
        State::Live(now)
            if Some(now) == read.version
                && read.status == 500
                && matches!(version_row(tx, now), Ok(r) if r.place != read.place) =>
        {
            Ok(Confirmed::Again)
        }
        State::Live(now) if Some(now) == read.version => {
            store.record_with(tx, &entry(read.status, Some(now)), detail)?;
            Ok(Confirmed::Answer)
        }
        // Another version, or a vCon stored since the first step found
        // none: the read starts again.
        State::Live(_) => Ok(Confirmed::Again),
        State::Gone => {
            store.record_with(tx, &entry(410, None), detail)?;
            Ok(Confirmed::Refused(StoreError::Gone))
        }
        State::Absent => {
            store.record_with(tx, &entry(404, None), detail)?;
            Ok(Confirmed::Refused(StoreError::NotFound))
        }
    }
}
