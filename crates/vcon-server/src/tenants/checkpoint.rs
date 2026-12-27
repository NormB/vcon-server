// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The checkpoint job's tick over every log a server keeps, and the
//! start's check of each tenant's log against the newest server
//! checkpoint (design 3.2, 3.4). Kept apart from `tenants.rs`, which only
//! declares it.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Duration;

use super::{TenantError, Tenants};
use crate::audit::chain::Log;
use crate::audit::checkpoint::SignatureScheme;
use crate::audit::server::{self, Covered, LogKey, ServerPayload, Standing};
use crate::audit::tree::{CLOSE_LIMIT, Job, Newest, Outcome, PublicKey, Stored};
use crate::audit::{self, AuditError};
use crate::backend::Stamp;
use crate::ids::TenantId;
use crate::store::Store;

/// A closed tenant whose log had nothing to cover and nothing to close.
#[derive(Debug, Clone, Copy)]
pub(super) struct Settled {
    /// Its catalog's files as the tick that found it so left them.
    stamp: Stamp,
    /// The newest checkpoint of its log.
    newest: Option<Newest>,
}

/// What one tick did, in counts only: no tenant is named.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TickReport {
    /// Logs whose checkpoint was made.
    pub made: u64,
    /// Logs whose checkpoint failed; they wait for the next tick, and the
    /// server checkpoint keeps what the one before it held of them.
    pub failed: u64,
    /// The line of the server checkpoint made, if one was.
    pub line: Option<String>,
}

impl Tenants {
    /// One tick of the checkpoint job: each tenant's log, then the admin
    /// log, each in a transaction of its own, and, when what it would cover
    /// differs from what the newest one covers, the server checkpoint over
    /// every log's newest, in the registry. Each
    /// is signed with `scheme`. The server checkpoint's
    /// line is printed, and appended to `anchor`, only after its commit
    /// returned. `stopping` is asked before each tenant.
    pub fn checkpoint_tick(
        &self,
        close_after: Duration,
        scheme: SignatureScheme,
        anchor: Option<&Path>,
        stopping: &dyn Fn() -> bool,
    ) -> TickReport {
        let mut report = TickReport::default();
        let deployment = match self.deployment() {
            Ok(id) => id,
            Err(_) => {
                report.failed += 1;
                return report;
            }
        };
        let job = Job {
            deployment,
            close_after,
            close_limit: CLOSE_LIMIT,
            // Each Store says its own (Store::checkpoint).
            open_from: 0,
            scheme,
        };
        let previous = self
            .registry
            .snapshot()
            .ok()
            .and_then(|mut tx| tx.newest_server_checkpoint().ok())
            .flatten();
        let held = |log: LogKey| {
            previous
                .as_ref()
                .and_then(|p| p.covered.iter().find(|c| c.log == log).copied())
        };
        let mut covered = Vec::new();
        let ids = match self.ids() {
            Ok(ids) => ids,
            Err(_) => {
                report.failed += 1;
                return report;
            }
        };
        for id in ids {
            if stopping() {
                return report;
            }
            let log = Log::Tenant(id);
            let outcome = self.checkpoint_tenant(id, &job);
            #[cfg(test)]
            let made = matches!(outcome, Ok(Outcome::Made(_)));
            note(&mut report, &mut covered, log, outcome, held(log.into()));
            #[cfg(test)]
            super::trace::emit_when(made, super::trace::Event::Cp(id));
        }
        let admin = self.checkpoint_admin(&job);
        #[cfg(test)]
        let admin_made = matches!(admin, Ok(Outcome::Made(_)));
        #[cfg(test)]
        super::trace::emit_when(admin_made, super::trace::Event::AdminCp);
        note(
            &mut report,
            &mut covered,
            Log::Admin,
            admin,
            held(Log::Admin.into()),
        );
        // Not only when a log made a checkpoint: one a crash or a failed
        // commit left uncovered is covered now, though every log is idle.
        if previous
            .as_ref()
            .is_some_and(|p| server::covers_the_same(p, &covered))
        {
            return report;
        }
        if covered.is_empty() {
            return report;
        }
        match self.add_server_checkpoint(previous.as_ref(), covered, deployment, scheme) {
            Ok(line) => {
                tracing::info!("{line}");
                if let Some(anchor) = anchor {
                    match append_line(anchor, &line) {
                        Ok(()) => {
                            #[cfg(test)]
                            super::trace::emit(super::trace::Event::Anchor);
                        }
                        Err(_) => tracing::error!(
                            "the audit anchor file could not be written; the next checkpoint tries again"
                        ),
                    }
                }
                report.line = Some(line);
            }
            Err(_) => report.failed += 1,
        }
        report
    }

    /// The installation's id, made with the first tick, or by the first
    /// start that serves the inventory: the inventory's `archive_id`.
    pub(crate) fn deployment(&self) -> Result<[u8; 16], TenantError> {
        let found = self
            .registry
            .snapshot()?
            .deployment()
            .map_err(audit_failed)?;
        if let Some(id) = found {
            return Ok(id);
        }
        let mut tx = self.registry.immediate()?;
        let id = tx
            .make_deployment(
                audit::tree::random_seed()[..16]
                    .try_into()
                    .expect("16 bytes"),
            )
            .map_err(audit_failed)?;
        super::commit(tx)?;
        Ok(id)
    }

    /// The checkpoint of tenant `id`'s log. It is no use of the tenant
    /// ([`Tenants::for_job`]), and a closed tenant is opened only when it
    /// may have something to cover: one that had nothing, and whose
    /// catalog's files no one has written since, is answered as it was.
    /// A catalog that gives no stamp (PostgreSQL) is opened each time.
    fn checkpoint_tenant(&self, id: TenantId, job: &Job) -> Result<Outcome, ()> {
        // Before the Store opens: what another process writes from here on
        // shows as a change.
        let before = self.space.stamp(id);
        let held = {
            let mut settled = self.settled.lock().map_err(|_| ())?;
            settled.remove(&id)
        };
        if let Some(held) = held
            && before == Some(held.stamp)
            && !self.is_open(id)
        {
            self.settled.lock().map_err(|_| ())?.insert(id, held);
            return Ok(Outcome::Idle(held.newest));
        }
        let (outcome, at_rest) = self
            .for_job(id, |store| {
                let outcome = store.checkpoint(job)?;
                // A counted record still open is closed by a later tick.
                let at_rest = matches!(outcome, Outcome::Idle(_)) && store.counts_closed()?;
                Ok::<_, crate::store::StoreError>((outcome, at_rest))
            })
            .map_err(|_| ())?
            .map_err(|_| ())?;
        if let Outcome::Idle(newest) = outcome
            && at_rest
            && let Some(stamp) = before
            && !self.is_open(id)
            && self.space.stamp(id) == Some(stamp)
        {
            self.settled
                .lock()
                .map_err(|_| ())?
                .insert(id, Settled { stamp, newest });
        }
        Ok(outcome)
    }

    /// The admin log's checkpoint, in a transaction of its own.
    fn checkpoint_admin(&self, job: &Job) -> Result<Outcome, ()> {
        let mut tx = self.registry.immediate().map_err(|_| ())?;
        let outcome = tx.checkpoint(job, self.clock.now()).map_err(|_| ())?;
        if let Outcome::Made(_) = outcome {
            super::commit(tx).map_err(|_| ())?;
        }
        Ok(outcome)
    }

    /// Makes, signs with the admin log's key and commits the server
    /// checkpoint after `previous`; answers its line.
    fn add_server_checkpoint(
        &self,
        previous: Option<&server::StoredServer>,
        covered: Vec<Covered>,
        deployment: [u8; 16],
        scheme: SignatureScheme,
    ) -> Result<String, TenantError> {
        let now = self.clock.now();
        let mut tx = self.registry.immediate()?;
        let signer = tx.server_signer(scheme, now).map_err(audit_failed)?;
        let stored = server::make(previous, covered, deployment, audit::rfc3339(now), &signer)
            .map_err(|_| TenantError::AuditFailed)?;
        tx.add_server_checkpoint(&stored).map_err(audit_failed)?;
        super::commit(tx)?;
        #[cfg(test)]
        super::trace::emit(super::trace::Event::ServerCp(stored.n));
        let payload =
            ServerPayload::from_bytes(&stored.payload).map_err(|_| TenantError::AuditFailed)?;
        Ok(payload.line())
    }

    /// Each tenant whose log is not whole against the newest server
    /// checkpoint, and how it stands. A tenant whose log cannot be read
    /// is unchecked: whole is not known of it.
    pub fn audit_standing(&self) -> Result<Vec<(TenantId, Standing)>, TenantError> {
        let Some(newest) = self.newest_server()? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for id in self.ids()? {
            let standing = self.standing_of(id, &newest).unwrap_or(Standing::Unchecked);
            if standing != Standing::Whole {
                out.push((id, standing));
            }
        }
        Ok(out)
    }

    /// How tenant `id`'s log stands against `newest`, the newest server
    /// checkpoint; the error when its Store does not open or its newest
    /// checkpoint cannot be read. A log `newest` does not cover is whole
    /// and is not read.
    fn standing_of(
        &self,
        id: TenantId,
        newest: &server::StoredServer,
    ) -> Result<Standing, TenantError> {
        let key = LogKey::from(Log::Tenant(id));
        let Some(covered) = newest.covered.iter().find(|c| c.log == key) else {
            return Ok(Standing::Whole);
        };
        // Not `store`: a tenant the start refused is still read.
        let store = self.store_or_why(id).map_err(TenantError::from)?;
        standing_in(&store, covered)
    }

    /// Whether the log in `store`, tenant `id`'s, is whole against the
    /// newest server checkpoint; false too when either cannot be read. For
    /// a caller that holds the stores lock and has the Store in hand.
    pub(super) fn is_whole(&self, id: TenantId, store: &Store) -> bool {
        let Ok(newest) = self.newest_server() else {
            return false;
        };
        let key = LogKey::from(Log::Tenant(id));
        newest
            .as_ref()
            .and_then(|newest| newest.covered.iter().find(|c| c.log == key))
            .is_none_or(|covered| standing_in(store, covered) == Ok(Standing::Whole))
    }

    /// Whether tenant `id`'s log is known to be behind the newest server
    /// checkpoint, or to differ from it. False when it cannot be read:
    /// the caller's own open says why.
    pub(super) fn is_rolled_back(&self, id: TenantId) -> Result<bool, TenantError> {
        let Some(newest) = self.newest_server()? else {
            return Ok(false);
        };
        Ok(matches!(
            self.standing_of(id, &newest),
            Ok(Standing::Behind | Standing::Differs)
        ))
    }

    fn newest_server(&self) -> Result<Option<server::StoredServer>, TenantError> {
        self.registry
            .snapshot()?
            .newest_server_checkpoint()
            .map_err(audit_failed)
    }
}

impl Tenants {
    /// Every server checkpoint, by n.
    pub fn server_checkpoints(&self) -> Result<Vec<server::StoredServer>, TenantError> {
        self.registry
            .snapshot()?
            .server_checkpoints()
            .map_err(audit_failed)
    }

    /// The admin log's checkpoints that cover more than `after` records,
    /// by n, and its signing keys, public parts only, read in one
    /// snapshot.
    pub fn admin_checkpoints(
        &self,
        after: u64,
    ) -> Result<(Vec<Stored>, Vec<PublicKey>), TenantError> {
        let mut tx = self.registry.snapshot()?;
        let stored = tx.checkpoints(after).map_err(audit_failed)?;
        let keys = tx.checkpoint_keys().map_err(audit_failed)?;
        Ok((stored, keys))
    }
}

/// What the start's audit check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartCheck {
    /// The anchor file's newest line is not the registry's: the start is
    /// refused, and no tenant is checked.
    Anchor(Standing),
    /// This many tenants were refused; the others serve.
    Refused(usize),
}

impl Tenants {
    /// The start's audit check: the anchor file at `anchor`, when one is
    /// configured, against the newest server checkpoint; then, when that
    /// is whole, each tenant against it ([`Tenants::refuse_rolled_back`]).
    pub fn audit_start(&self, anchor: Option<&Path>) -> Result<StartCheck, TenantError> {
        if let Some(path) = anchor {
            let standing = self.anchor_standing(path)?;
            if standing != Standing::Whole {
                return Ok(StartCheck::Anchor(standing));
            }
        }
        Ok(StartCheck::Refused(self.refuse_rolled_back()?.len()))
    }

    /// The start's check: each tenant not whole against the newest server
    /// checkpoint is refused from now on, and named with how it stands.
    pub fn refuse_rolled_back(&self) -> Result<Vec<(TenantId, Standing)>, TenantError> {
        let named = self.audit_standing()?;
        #[cfg(test)]
        super::trace::emit(super::trace::Event::start_of(&named));
        let mut refused = self.refused.lock().map_err(|_| TenantError::Io)?;
        refused.extend(named.iter().copied());
        Ok(named)
    }

    /// Whether tenant `id`'s requests are refused: a tenant the start
    /// found not whole is. One it could not read is read now: served from
    /// here on when whole, refused as it stands when not, and refused with
    /// the read's own error while it still cannot be read.
    pub(super) fn audit_refusal(&self, id: TenantId) -> Result<(), TenantError> {
        let held = self
            .refused
            .lock()
            .map_err(|_| TenantError::RolledBack)?
            .get(&id)
            .copied();
        match held {
            None => Ok(()),
            Some(Standing::Unchecked) => {
                let standing = match self.newest_server()? {
                    Some(newest) => self.standing_of(id, &newest)?,
                    None => Standing::Whole,
                };
                let mut refused = self.refused.lock().map_err(|_| TenantError::RolledBack)?;
                if standing == Standing::Whole {
                    refused.remove(&id);
                    return Ok(());
                }
                refused.insert(id, standing);
                Err(TenantError::RolledBack)
            }
            Some(_) => Err(TenantError::RolledBack),
        }
    }

    /// How server.sqlite stands against the anchor file at `path`: behind
    /// when the file's newest line is past its newest server checkpoint.
    /// A file that does not exist yet is whole.
    pub fn anchor_standing(&self, path: &Path) -> Result<Standing, TenantError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Standing::Whole),
            Err(_) => return Err(TenantError::Io),
        };
        let mut tx = self.registry.snapshot()?;
        let newest = tx.newest_server_checkpoint().map_err(audit_failed)?;
        // The server checkpoint of the line's n, read only when server.sqlite
        // has reached it: the line must be that checkpoint's.
        let at_n = match (server::anchor_n(&text), &newest) {
            (Some(n), Some(newest)) if newest.n >= n => {
                tx.server_checkpoint_at(n).map_err(audit_failed)?
            }
            _ => None,
        };
        let standing = server::anchor_standing(&text, newest.as_ref(), at_n.as_ref());
        #[cfg(test)]
        let refused = standing != Standing::Whole;
        #[cfg(test)]
        super::trace::emit_when(refused, super::trace::Event::StartRefused(standing));
        Ok(standing)
    }
}

/// How the log in `store` stands against `covered`, what a server
/// checkpoint holds of it.
fn standing_in(store: &Store, covered: &Covered) -> Result<Standing, TenantError> {
    let (mine, at_covered) = store
        .checkpoint_and_hash_at(covered.n)
        .map_err(|_| TenantError::AuditFailed)?;
    Ok(server::standing(Some(covered), mine, at_covered))
}

fn audit_failed(_: AuditError) -> TenantError {
    TenantError::AuditFailed
}

/// Adds what one log's checkpoint did to the tick: its newest to cover,
/// or, when it failed, what the server checkpoint before held of it.
fn note(
    report: &mut TickReport,
    covered: &mut Vec<Covered>,
    log: Log,
    outcome: Result<Outcome, ()>,
    held: Option<Covered>,
) {
    let newest = match outcome {
        Ok(Outcome::Made(newest)) => {
            report.made += 1;
            Some(newest)
        }
        Ok(Outcome::Idle(newest)) => newest,
        Err(()) => {
            report.failed += 1;
            covered.extend(held);
            return;
        }
    };
    if let Some(newest) = newest {
        covered.push(Covered {
            log: log.into(),
            n: newest.n,
            hash: newest.hash,
        });
    }
}

/// How many bytes `whole_len` reads at a time, back from the file's end.
const READ_BACK: u64 = 4096;

/// Appends `line` to the anchor file after its last whole line and syncs
/// it and its directory. A line a crash or a failed write cut part way is
/// dropped first:
/// written onto it, the new line would read as the cut one's start.
pub(super) fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    append_line_with(path, line, &sync_dir)
}

/// `append_line`, syncing the file's directory with `sync_dir`.
pub(super) fn append_line_with(
    path: &Path,
    line: &str,
    sync_dir: &dyn Fn(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    let whole = whole_len(&mut file)?;
    file.set_len(whole)?;
    file.seek(SeekFrom::Start(whole))?;
    file.write_all(format!("{line}\n").as_bytes())?;
    file.sync_all()?;
    // The file's entry in its directory: without it a power cut after the
    // first line can lose the file. Every line, so a failed sync is tried
    // again by the next.
    sync_dir(anchor_dir(path))
}

/// The directory that holds `path`'s entry: its parent, or the current
/// directory for a bare file name.
pub(super) fn anchor_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Syncs directory `dir`, so an entry made in it lasts a power cut.
pub(super) fn sync_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

/// The length of `file`'s whole lines: up to and with its last newline,
/// 0 when it has none.
fn whole_len(file: &mut std::fs::File) -> std::io::Result<u64> {
    let mut end = file.metadata()?.len();
    let mut block = [0_u8; READ_BACK as usize];
    while end > 0 {
        let start = end.saturating_sub(READ_BACK);
        let part = &mut block[..usize::try_from(end - start).expect("at most one block")];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(part)?;
        if let Some(at) = part.iter().rposition(|&b| b == b'\n') {
            return Ok(start + at as u64 + 1);
        }
        end = start;
    }
    Ok(0)
}
