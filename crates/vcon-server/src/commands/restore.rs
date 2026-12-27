// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server audit erasures-missing`: what a restore from an earlier
//! backup undid in one tenant, read from an export of the tenant's audit
//! log taken before the restore, and, with `--apply`, the erasures it
//! lists run again (website/content/docs/backup-and-restore.md).

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;

use serde_json::json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use super::{CommandError, line, tenant_id};
use crate::audit::chain::tree_hash;
use crate::audit::lines::{self, Line};
use crate::audit::verify::{self, Input, Witness};
use crate::audit::{Action, Actor, AuditError, Entry, Log};
use crate::config::Config;
use crate::erasure;
use crate::ids::KeyId;
use crate::store::{EraseError, Look, PartyAt, Store, StoreError};
use crate::tenants::{TenantError, Tenants};

/// What `audit erasures-missing` is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The tenant whose log `log` is an export of.
    pub tenant: String,
    /// The exported log, taken before the restore.
    pub log: std::path::PathBuf,
    /// Only the records after this RFC 3339 time; by default, those after
    /// the newest record the restored log shares with the export.
    pub since: Option<String>,
    /// Run each missing erasure again.
    pub apply: bool,
    /// Take the party at a record's index to be the one meant when the
    /// record has no fingerprint to check it by.
    pub trust_index: bool,
    /// Erase parts the party shares with another party, as a request with
    /// `"shared": "erase"` does.
    pub erase_shared: bool,
}

/// Where the records a restore undid start.
enum After {
    /// After the record of this seq, the newest the two logs share.
    Record(i64),
    /// After this time.
    Time(OffsetDateTime),
}

/// What the report counts.
#[derive(Default)]
struct Counts {
    erasures: usize,
    erasures_missing: usize,
    erasures_applied: usize,
    exports: usize,
    key_revocations: usize,
    revocations_undone: usize,
    deletions: usize,
    deletions_undone: usize,
}

/// Runs `audit erasures-missing`: one line for each record of interest
/// after the backup's time, then one line of counts; an error naming how
/// many things are still undone when any is.
pub(crate) fn erasures_missing(
    config: &Config,
    tenants: &Tenants,
    request: &Request,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    let id = tenant_id(&request.tenant)?;
    let exported = read_log(&request.log)?;
    let store = tenants.store(id)?;
    let restored = restored_log(&store)?;
    let after = match &request.since {
        Some(text) => After::Time(
            OffsetDateTime::parse(text, &Rfc3339)
                .map_err(|_| CommandError::BadTime(text.clone()))?,
        ),
        None => After::Record(newest_shared(&restored, &exported)?),
    };
    check_chain(&request.log, Log::Tenant(id), &exported, &restored, &after)?;
    let beside = Beside::of(&exported);
    let made = Made::of(&exported, &restored);
    let mut counts = Counts::default();
    for record in &exported {
        if !is_after(record, &after)? || !record.status.is_some_and(|s| (200..300).contains(&s)) {
            continue;
        }
        match record.action.as_str() {
            "erase_party" => {
                counts.erasures += 1;
                let (missing, applied) =
                    erasure(config, &store, &beside, &made, record, request, out)?;
                counts.erasures_missing += usize::from(missing && !applied);
                counts.erasures_applied += usize::from(applied);
            }
            "export" => {
                counts.exports += 1;
                line(
                    out,
                    &json!({
                        "record": record.seq,
                        "at": record.at,
                        "action": "export",
                        "target": record.target,
                    }),
                )?;
            }
            "key_revoke" => {
                counts.key_revocations += 1;
                let key = record.target.as_deref().and_then(KeyId::parse);
                let state = match key.map(|key| tenants.key_revoked(key)).transpose()? {
                    Some(Some(true)) => "revoked",
                    Some(Some(false)) => "active",
                    Some(None) | None => "unknown",
                };
                let undone = state == "active";
                counts.revocations_undone += usize::from(undone);
                line(
                    out,
                    &json!({
                        "record": record.seq,
                        "at": record.at,
                        "action": "key_revoke",
                        "key": record.target,
                        "key_state": state,
                        "missing": undone,
                    }),
                )?;
            }
            action @ ("delete" | "expire") => {
                counts.deletions += 1;
                let look = record
                    .target
                    .as_deref()
                    .and_then(|t| Uuid::parse_str(t).ok())
                    .map(|uuid| store.look(uuid))
                    .transpose()
                    .map_err(store_failed)?;
                let undone = matches!(look, Some(Look::Live(_)));
                counts.deletions_undone += usize::from(undone);
                line(
                    out,
                    &json!({
                        "record": record.seq,
                        "at": record.at,
                        "action": action,
                        "uuid": record.target,
                        "vcon": look.map(vcon_state),
                        "missing": undone,
                    }),
                )?;
            }
            _ => {}
        }
    }
    let missing = counts.erasures_missing + counts.revocations_undone + counts.deletions_undone;
    let (after_record, since) = match after {
        After::Record(seq) => (Some(seq), None),
        After::Time(_) => (None, request.since.clone()),
    };
    line(
        out,
        &json!({
            "tenant": id.to_string(),
            "after_record": after_record,
            "since": since,
            "erasures": counts.erasures,
            "erasures_missing": counts.erasures_missing,
            "erasures_applied": counts.erasures_applied,
            "exports": counts.exports,
            "key_revocations": counts.key_revocations,
            "revocations_undone": counts.revocations_undone,
            "deletions": counts.deletions,
            "deletions_undone": counts.deletions_undone,
            "missing": missing,
        }),
    )?;
    match missing {
        0 => Ok(()),
        n => Err(CommandError::RestoreUndid(n)),
    }
}

/// The exported log at `path`, read.
fn read_log(path: &Path) -> Result<Vec<Line>, CommandError> {
    let bad = |why: String| CommandError::LogFile {
        path: path.to_owned(),
        why,
    };
    let text = std::fs::read_to_string(path).map_err(|e| bad(e.to_string()))?;
    lines::parse(&text).map_err(|e| bad(e.to_string()))
}

/// The tenant's log as restored, read.
fn restored_log(store: &Store) -> Result<Vec<Line>, CommandError> {
    let mut text = Vec::new();
    store.export(None, &mut text).map_err(|e| match e {
        AuditError::Write(e) => CommandError::Output(e),
        AuditError::Sqlite(_) | AuditError::Database(_) | AuditError::CountTooLarge => {
            CommandError::Tenant(TenantError::Io)
        }
    })?;
    let text = String::from_utf8(text).map_err(|_| CommandError::Tenant(TenantError::Io))?;
    lines::parse(&text).map_err(|_| CommandError::Tenant(TenantError::Io))
}

/// Refuses an export whose hash chain does not hold: a record whose fields
/// do not give its leaf (a record changed, or the log of another tenant),
/// a place missing or repeated (a record taken out, or the file cut at its
/// start or in its middle), or a seq that does not rise. After the newest
/// record the two logs share, the export must also hold the restored
/// log's records up to it, leaf for leaf: the restored log's root there is
/// a witness. A file cut at its end cannot be told from a log that ended
/// there.
fn check_chain(
    path: &Path,
    log: Log,
    exported: &[Line],
    restored: &[Line],
    after: &After,
) -> Result<(), CommandError> {
    let witness = match after {
        After::Record(shared) => {
            let leaves: Vec<_> = restored
                .iter()
                .filter(|r| r.seq <= *shared)
                .filter_map(|r| r.leaf)
                .collect();
            (!leaves.is_empty()).then(|| Witness {
                n: leaves.len() as u64,
                root: tree_hash(&leaves),
            })
        }
        After::Time(_) => None,
    };
    let entries = lines::entries(exported);
    let legacy = lines::legacy(exported);
    let report = verify::verify(&Input {
        log,
        entries: &entries,
        checkpoints: &[],
        keys: &[],
        trusted: None,
        witnesses: witness.as_slice(),
        legacy: &legacy,
        from: None,
    });
    match report.broken {
        None => Ok(()),
        Some(broken) => Err(CommandError::LogFile {
            path: path.to_owned(),
            why: format!(
                "its hash chain breaks at place {}{} ({}): it is not this tenant's log as \
                 the server wrote it, whole, or the restored log is not a part of it",
                broken.n,
                broken
                    .seq
                    .map_or_else(String::new, |seq| format!(", record {seq}")),
                broken.kind.as_str()
            ),
        }),
    }
}

/// The seq of the newest record of the restored log that the export holds
/// too: the export's records after it are the ones the restore undid.
fn newest_shared(restored: &[Line], exported: &[Line]) -> Result<i64, CommandError> {
    let same = |a: &Line, b: &Line| {
        a.seq == b.seq
            && a.at == b.at
            && a.actor == b.actor
            && a.action == b.action
            && a.target == b.target
            && a.version == b.version
    };
    restored
        .iter()
        .rev()
        .find(|r| {
            exported
                .binary_search_by_key(&r.seq, |e| e.seq)
                .is_ok_and(|i| same(r, &exported[i]))
        })
        .map(|r| r.seq)
        .ok_or(CommandError::NoSharedRecord)
}

/// Whether `record` is after `after`.
fn is_after(record: &Line, after: &After) -> Result<bool, CommandError> {
    Ok(match after {
        After::Record(seq) => record.seq > *seq,
        After::Time(since) => {
            OffsetDateTime::parse(&record.at, &Rfc3339)
                .map_err(|_| CommandError::BadTime(record.at.clone()))?
                > *since
        }
    })
}

/// The word a report uses for `look`.
fn vcon_state(look: Look) -> &'static str {
    match look {
        Look::Absent => "absent",
        Look::Deleted => "deleted",
        Look::Live(_) => "live",
    }
}

/// A store failure while the restored data is read: the error every other
/// command gives for data it cannot read.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a map_err callback, which gets the error by value"
)]
fn store_failed(_: StoreError) -> CommandError {
    CommandError::Tenant(TenantError::Io)
}

/// The key id of a fingerprint, the text before its colon.
fn key_of(fingerprint: &str) -> &str {
    fingerprint.split_once(':').map_or("", |(key, _)| key)
}

/// What the erasures of a log asked for beside a party: for each target and
/// version, the newest record that the subject was erased and the newest
/// that the times were made coarse. An erasure's commit writes them after
/// its own record, so they are its own when they are newer than it.
/// Collected in one pass: a log is long, and may hold many erasures.
#[derive(Debug, Default)]
struct Beside<'a>(HashMap<(Option<&'a str>, Option<&'a str>), [i64; 2]>);

impl<'a> Beside<'a> {
    fn of(log: &'a [Line]) -> Self {
        let mut newest = HashMap::<_, [i64; 2]>::new();
        for record in log {
            let which = if record.action == Action::EraseSubject.as_str() {
                0
            } else if record.action == Action::CoarsenTimes.as_str() {
                1
            } else {
                continue;
            };
            let key = (record.target.as_deref(), record.version.as_deref());
            let seq = &mut newest.entry(key).or_insert([i64::MIN; 2])[which];
            *seq = record.seq.max(*seq);
        }
        Self(newest)
    }

    /// Whether the erasure of `record` erased the subject, and whether it
    /// made the times coarse.
    fn asked(&self, record: &Line) -> [bool; 2] {
        let key = (record.target.as_deref(), record.version.as_deref());
        self.0
            .get(&key)
            .map_or([false; 2], |newest| newest.map(|seq| seq > record.seq))
    }
}

/// Which versions the logs say were made, and when: what tells a subject that
/// an erasure missed from one that was set after it.
#[derive(Debug, Default)]
struct Made<'a> {
    /// The record that made each version of the export.
    exported: HashMap<&'a str, i64>,
    /// The versions that only the restored log has, made by a request after
    /// the restore.
    since: HashSet<&'a str>,
}

/// When a version of the restored data was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    /// Before the erasure, or by this command.
    Before,
    /// After it: the version was made of what the erasure left, or a caller
    /// wrote it as it is.
    After,
    /// By a caller after the restore, from what no log can tell.
    Since,
}

impl<'a> Made<'a> {
    fn of(exported: &'a [Line], restored: &'a [Line]) -> Self {
        let makes = |record: &Line, actions: &[Action]| {
            record.status.is_some_and(|s| (200..300).contains(&s))
                && actions
                    .iter()
                    .any(|action| record.action == action.as_str())
        };
        let mut made = Self::default();
        for record in exported {
            if makes(
                record,
                &[Action::Create, Action::Replace, Action::EraseParty],
            ) && let Some(version) = record.version.as_deref()
            {
                made.exported.entry(version).or_insert(record.seq);
            }
        }
        for record in restored {
            if makes(record, &[Action::Create, Action::Replace])
                && let Some(version) = record.version.as_deref()
                && !made.exported.contains_key(version)
            {
                made.since.insert(version);
            }
        }
        made
    }

    /// When `version` was made, by the record of an erasure at `erased`.
    fn when(&self, version: &str, erased: i64) -> When {
        match self.exported.get(version) {
            Some(&seq) if seq >= erased => When::After,
            Some(_) => When::Before,
            None if self.since.contains(version) => When::Since,
            None => When::Before,
        }
    }
}

/// Reports one `erase_party` record, and runs it again when asked and
/// allowed. Answers whether the restored data misses the erasure, and
/// whether it was run again.
#[expect(
    clippy::too_many_lines,
    reason = "one report, field by field, and the one decision it ends in"
)]
fn erasure(
    config: &Config,
    store: &Store,
    beside: &Beside<'_>,
    made: &Made<'_>,
    record: &Line,
    request: &Request,
    out: &mut dyn Write,
) -> Result<(bool, bool), CommandError> {
    let target = record.target.as_deref().unwrap_or_default();
    let parsed = target
        .split_once('/')
        .and_then(|(uuid, index)| Some((Uuid::parse_str(uuid).ok()?, index.parse().ok()?)));
    let Some((uuid, index)) = parsed else {
        line(
            out,
            &json!({
                "record": record.seq,
                "at": record.at,
                "action": "erase_party",
                "target": record.target,
                "missing": false,
                "note": "the target is not a uuid and a party's index",
            }),
        )?;
        return Ok((false, false));
    };
    let limit = config.inflated_limit;
    let [subject, coarse_times] = beside.asked(record);
    let again = erasure::Request {
        party: index,
        shared: request.erase_shared,
        subject,
        coarse_times,
    };
    let look = store.look(uuid).map_err(store_failed)?;
    let party = match look {
        Look::Live(version) => Some(
            store
                .look_party(uuid, version, index, limit)
                .map_err(store_failed)?,
        ),
        Look::Absent | Look::Deleted => None,
    };
    let fingerprint = record.fingerprint.as_deref();
    // How the record's fingerprint compares with the party at the index.
    let compared = match (&party, fingerprint) {
        (Some(PartyAt::Present { fingerprint: now }), Some(then))
            if key_of(now) != key_of(then) =>
        {
            Some("another_key")
        }
        (Some(PartyAt::Present { fingerprint: now }), Some(then)) if now == then => Some("matches"),
        (Some(PartyAt::Present { .. }), Some(_)) => Some("differs"),
        (_, None) => Some("none"),
        (_, Some(_)) => None,
    };
    // The party can be gone in the restored data and the subject or the
    // exact times still there: an earlier erasure took only the party. In a
    // version made after this erasure they are new ones, which it never saw.
    let when = match look {
        Look::Live(version) => made.when(&version.to_string(), record.seq),
        Look::Absent | Look::Deleted => When::Before,
    };
    let left = match (look, &party) {
        (Look::Live(version), Some(PartyAt::Erased))
            if (again.subject || again.coarse_times) && when != When::After =>
        {
            store
                .erasure_left(uuid, version, again, limit)
                .map_err(store_failed)?
        }
        _ => false,
    };
    // The restored data may hold the party: a deleted vCon keeps its
    // versions until its purge.
    let missing = left
        || matches!(
            (look, &party),
            (Look::Deleted, _) | (_, Some(PartyAt::Present { .. } | PartyAt::Sealed))
        );
    let mut report = json!({
        "record": record.seq,
        "at": record.at,
        "action": "erase_party",
        "uuid": uuid.to_string(),
        "index": index,
        "version": record.version,
        "vcon": vcon_state(look),
        "restored_version": match look {
            Look::Live(version) => Some(version.to_string()),
            Look::Absent | Look::Deleted => None,
        },
        "party": party.as_ref().map(|p| match p {
            PartyAt::Sealed => "sealed",
            PartyAt::NotFound => "not_found",
            PartyAt::Erased => "erased",
            PartyAt::Present { .. } => "present",
        }),
        "fingerprint": compared,
        "subject": again.subject,
        "coarse_times": again.coarse_times,
        "missing": missing,
    });
    let mut applied = false;
    if request.apply && missing {
        let outcome = match (look, compared) {
            (Look::Live(version), _) => {
                let expect = match compared {
                    _ if left && when == When::Since && !request.trust_index => Err(
                        "the vCon was written again after the restore, so its subject and times \
                         may be new ones; read it and, if they are those the erasure took, run \
                         again with --trust-index"
                            .to_owned(),
                    ),
                    // No party is left to mistake for another.
                    _ if left => Ok(None),
                    Some("differs") => Err(format!(
                        "the party at index {index} is not the one the record's fingerprint \
                         names: the vCon was changed after the backup; it is not erased"
                    )),
                    Some("another_key") if !request.trust_index => Err(format!(
                        "the record's fingerprint was made under another tenant key than the \
                         restored one (the key was rotated between the backup and the \
                         erasure), so it cannot be matched; read party {index} of the restored \
                         vCon and, if it is the person meant, run again with --trust-index"
                    )),
                    Some("none") if !request.trust_index => Err(format!(
                        "the record names the party by its index alone (it was written before \
                         records stated a fingerprint); read party {index} of the restored vCon \
                         and, if it is the person meant, run again with --trust-index"
                    )),
                    Some("matches") => Ok(fingerprint),
                    _ => Ok(None),
                };
                match expect {
                    Err(why) => {
                        // Recorded as the store records its own refusals.
                        store
                            .log(&Entry {
                                actor: Actor::Restore,
                                action: Action::EraseParty,
                                target: Some(format!("{uuid}/{index}")),
                                version: None,
                                status: 409,
                            })
                            .map_err(store_failed)?;
                        Err(why)
                    }
                    Ok(expect) => store
                        .reapply_erasure(uuid, version, again, expect, limit)
                        .map(|done| done.version)
                        .map_err(|e| refusal(&e)),
                }
            }
            (Look::Deleted, _) => Err("the vCon is deleted in the restored data: an erasure \
                 refuses a deleted vCon, and its versions go at its purge"
                .to_owned()),
            (Look::Absent, _) => Err("the vCon is not in the restored data".to_owned()),
        };
        let object = report.as_object_mut().expect("a JSON object");
        match outcome {
            Ok(version) => {
                applied = true;
                object.insert("applied".to_owned(), true.into());
                object.insert("new_version".to_owned(), version.to_string().into());
            }
            Err(why) => {
                object.insert("applied".to_owned(), false.into());
                object.insert("refused".to_owned(), why.into());
            }
        }
    }
    line(out, &report)?;
    Ok((missing, applied))
}

/// Why the store refused to run an erasure again, for the report.
fn refusal(error: &EraseError) -> String {
    match error {
        EraseError::Store(StoreError::NotFound) => {
            "the vCon is not in the restored data".to_owned()
        }
        EraseError::Store(StoreError::Gone) => {
            "the vCon is deleted in the restored data".to_owned()
        }
        EraseError::Store(StoreError::Immutable) => {
            "the vCon is signed or encrypted, and an erasure refuses it".to_owned()
        }
        EraseError::Store(StoreError::PreconditionFailed) => {
            "the vCon changed while the command ran; run it again".to_owned()
        }
        EraseError::Store(StoreError::LimitReached) => {
            "the tenant key has wrapped all the data keys it may; run rekey tenant".to_owned()
        }
        EraseError::Store(other) => format!("the store failed: {other:?}"),
        EraseError::UnderHold => {
            "the vCon is under a legal hold; once it is released, run the command again".to_owned()
        }
        EraseError::PartyNotFound => "the vCon has no party at the index".to_owned(),
        EraseError::PartyShared(shared) => format!(
            "parts the party shares with another party would be erased (dialog {:?}, sessions \
             {:?}, events {:?}, analysis {:?}, attachments {:?}); the record does not say \
             whether the erasure allowed it: run again with --erase-shared to erase them",
            shared.dialog, shared.sessions, shared.events, shared.analysis, shared.attachments
        ),
        EraseError::Unsupported => "the vCon cannot be rewritten: it is not one JSON object, or \
                                    it has an amended_from member (amended in a vCon of 0.4.0)"
            .to_owned(),
        EraseError::NotTheParty => "the party at the index is not the one the record's \
                                    fingerprint names"
            .to_owned(),
    }
}

#[cfg(test)]
#[path = "restore_tests.rs"]
mod tests;
