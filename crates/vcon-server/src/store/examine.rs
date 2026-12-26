// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! What `check` reads of one tenant's Store: every kept version opened,
//! the files no row names, versions due for purge, and purges since the
//! tenant key was last rotated. Reading changes nothing.

use std::collections::BTreeSet;

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::{Kept, Store, StoreError, Unopened, due, storage_failed};
use crate::backend::ObjectError;
use crate::clock::from_nanos;
use crate::ids::{VersionId, holds_time};
use crate::retention::Retention;

/// One Store as `check` found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Examination {
    /// Every kept version, live or hidden.
    pub versions: u64,
    /// Those packed into pack files.
    pub packed: u64,
    /// The vCons kept whose uuid holds the time it was made, which can be
    /// that of the call: the audit log keeps the uuid after the vCon.
    pub uuids_with_time: u64,
    /// Versions whose object file is missing or does not open.
    pub damaged: Vec<VersionId>,
    /// Files under `objects/` that are a version's, or its temporary, and
    /// that no row names: what start-up recovery removes.
    pub leftovers: Vec<String>,
    /// Versions due for purge now.
    pub due: u64,
    /// When the longest-waiting of them fell due.
    pub oldest_due_since: Option<OffsetDateTime>,
    /// Purges recorded since `key_since`: their keys are destroyed only by
    /// the next rotation.
    pub purges_since_key: u64,
    /// When the oldest of those purges was made.
    pub oldest_purge_since_key: Option<OffsetDateTime>,
    /// The storage counter as the catalog holds it; None for a tenant not
    /// counted yet.
    pub usage: Option<crate::limits::Usage>,
    /// The storage counted from the rows, which the counter must equal.
    pub counted: crate::limits::Usage,
    /// The wraps counted against the tenant key (reserved ones included),
    /// which [`envelope::wrap_limit`](crate::envelope::wrap_limit) judges.
    pub key_wraps: u64,
}

/// Why a Store could not be examined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExamineError {
    /// The storage failed to read a version's object or pack file, or to
    /// list the objects: the error's kind and the system's error number,
    /// as the server logs them. The error's text is not kept, since a
    /// service's message may name an object's key.
    Objects {
        kind: std::io::ErrorKind,
        os_error: Option<i32>,
    },
    /// Anything else, such as a catalog read that failed.
    Failed(StoreError),
}

impl From<StoreError> for ExamineError {
    fn from(e: StoreError) -> ExamineError {
        ExamineError::Failed(e)
    }
}

impl ExamineError {
    /// A failure of the storage, logged as a read's is.
    fn storage(e: &std::io::Error) -> ExamineError {
        storage_failed(e);
        ExamineError::Objects {
            kind: e.kind(),
            os_error: e.raw_os_error(),
        }
    }
}

/// A listing of the objects that failed: the storage's failure, unless it
/// says there is nothing of the name, which a listing never means.
fn unlisted(e: ObjectError) -> ExamineError {
    match e {
        ObjectError::Io(e) | ObjectError::DirectoryFull(e) => ExamineError::storage(&e),
        ObjectError::Missing => ExamineError::Failed(StoreError::Io),
    }
}

impl Store {
    /// Examines the Store under `retention` at `now`, counting purges made
    /// since `key_since`.
    pub fn examine(
        &self,
        retention: Retention,
        key_since: OffsetDateTime,
        now: OffsetDateTime,
    ) -> Result<Examination, ExamineError> {
        let mut tx = self.catalog.snapshot()?;
        let rows = tx.examined()?;
        let time = |nanos| from_nanos(nanos).ok_or(StoreError::Damaged);
        let mut found = Examination {
            versions: rows.len() as u64,
            packed: tx.count_packed()?,
            uuids_with_time: rows
                .iter()
                .map(|row| row.uuid)
                .filter(|&uuid| holds_time(uuid, now))
                .collect::<BTreeSet<_>>()
                .len() as u64,
            damaged: Vec::new(),
            leftovers: Vec::new(),
            due: 0,
            oldest_due_since: None,
            purges_since_key: 0,
            oldest_purge_since_key: None,
            usage: tx.usage()?,
            counted: tx.counted_usage()?,
            key_wraps: tx.wraps(self.tenant_key.id())?,
        };
        for row in &rows {
            let (version, stored_at, held) = (row.version, row.stored_at, row.held);
            match self.read_or_why(&mut tx, row.uuid, version) {
                Ok(_) => {}
                Err(Unopened::Store(StoreError::Damaged)) => found.damaged.push(version),
                Err(Unopened::Store(e)) => return Err(e.into()),
                Err(Unopened::Storage(e)) => return Err(ExamineError::storage(&e)),
            }
            let Some(hidden_at) = row.hidden_at else {
                continue;
            };
            let stored_at = time(stored_at)?;
            let kept = Kept {
                stored_at,
                hidden: true,
                held,
            };
            if !due(&kept, retention, now) {
                continue;
            }
            // Due once its period ended, or from its hiding if that came
            // later.
            let end = retention.after(stored_at).ok_or(StoreError::Damaged)?;
            let since = end.max(time(hidden_at)?);
            found.due += 1;
            found.oldest_due_since = Some(found.oldest_due_since.map_or(since, |o| o.min(since)));
        }
        // The objects the catalog names, as start-up recovery reads them: a
        // version's object, unless its row says the version is packed.
        let named: BTreeSet<String> = tx
            .places()?
            .into_iter()
            .filter(|(_, place)| super::names_its_object(place))
            .map(|(version, _)| version.to_string())
            .collect();
        for name in self.objects.list().map_err(unlisted)? {
            let name = name.as_str();
            let (id, temporary) = match name.strip_suffix(".tmp") {
                Some(id) => (id, true),
                None => (name, false),
            };
            if VersionId::parse(id).is_some() && (temporary || !named.contains(id)) {
                found.leftovers.push(name.to_owned());
            }
        }
        found.leftovers.sort();
        // Nothing is reported from what may be lost (CatalogTx::end).
        tx.end()?;
        (found.purges_since_key, found.oldest_purge_since_key) = self.purges_since(key_since)?;
        Ok(found)
    }

    /// How many purges were recorded since `since`, and when the oldest of
    /// them was made: work only the tenant key's next rotation finishes.
    pub fn purges_since(
        &self,
        since: OffsetDateTime,
    ) -> Result<(u64, Option<OffsetDateTime>), StoreError> {
        let purged = self.read(|tx| tx.purge_times())?;
        let (mut count, mut oldest) = (0, None::<OffsetDateTime>);
        for at in purged {
            let at = OffsetDateTime::parse(&at, &Rfc3339).map_err(|_| StoreError::Damaged)?;
            if at >= since {
                count += 1;
                oldest = Some(oldest.map_or(at, |o| o.min(at)));
            }
        }
        Ok((count, oldest))
    }

    /// The tenant's storage as its counter holds it, read without a
    /// write: None while it is not counted yet (`tenant recount`).
    #[cfg(feature = "fleet")]
    pub fn counted_usage(&self) -> Result<Option<crate::limits::Usage>, StoreError> {
        self.read(|tx| tx.usage())
    }

    /// How many purges the log records, and how many of them were recorded
    /// since `since`: the counts of `GET /metrics` ([`crate::metrics`]).
    pub fn purge_counts(&self, since: OffsetDateTime) -> Result<(u64, u64), StoreError> {
        let purged = self.read(|tx| tx.purge_times())?;
        let mut recent = 0;
        for at in &purged {
            let at = OffsetDateTime::parse(at, &Rfc3339).map_err(|_| StoreError::Damaged)?;
            if at >= since {
                recent += 1;
            }
        }
        Ok((purged.len() as u64, recent))
    }
}

#[cfg(test)]
mod examine_tests {
    use time::macros::datetime;

    use super::super::testing::vcon;
    use super::super::tests::{Fixture, fixture};
    use super::*;
    use crate::fs::Fs;
    use crate::store::Created;

    const START: OffsetDateTime = datetime!(2026-10-23 12:00 UTC);

    fn stored(f: &Fixture, n: u8) -> (uuid::Uuid, VersionId) {
        let (found, body) = vcon(&format!("01a07da8-c2bb-83e5-b9a2-279e0d16bc4{n}"), "kept");
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        (found.uuid, version)
    }

    fn examine(f: &Fixture, retention: Retention, now: OffsetDateTime) -> Examination {
        f.store.examine(retention, START, now).expect("examined")
    }

    /// An examination that read a commit whose sync then failed reports
    /// nothing: what it read may be lost.
    #[test]
    fn an_examination_that_read_a_commit_whose_sync_failed_is_refused() {
        let f = fixture();
        stored(&f, 0);
        let (found, body) = vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc49", "kept");
        f.fs.hold_syncs();
        std::thread::scope(|t| {
            let creating = t.spawn(|| f.store.create(&f.caller, &found, &body));
            f.fs.await_held(1);
            let examining = t.spawn(|| f.store.examine(Retention::Years(7), START, START));
            f.store.catalog.await_sync_waiters(2);
            f.fs.fail_syncs();
            assert!(creating.join().expect("ends").is_err(), "the create");
            assert!(
                matches!(
                    examining.join().expect("ends"),
                    Err(ExamineError::Failed(StoreError::Io))
                ),
                "no report from what may be lost"
            );
        });
    }

    #[test]
    fn a_sound_store_reports_its_versions_and_nothing_else() {
        let f = fixture();
        stored(&f, 0);
        stored(&f, 1);
        assert_eq!(
            examine(&f, Retention::Years(7), START),
            Examination {
                versions: 2,
                packed: 0,
                uuids_with_time: 2,
                damaged: vec![],
                leftovers: vec![],
                due: 0,
                oldest_due_since: None,
                purges_since_key: 0,
                oldest_purge_since_key: None,
                key_wraps: crate::store::WRAP_RESERVE,
                usage: None,
                counted: crate::limits::Usage {
                    bytes: 2 * vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc40", "kept").1.len() as u64,
                    versions: 2,
                    vcons: 2,
                },
            }
        );
    }

    /// Each vCon is counted once, however many versions it has, and only
    /// one whose uuid holds a time.
    #[test]
    fn the_vcons_whose_uuid_holds_a_time_are_counted_once_each() {
        let f = fixture();
        for uuid in [
            "01a07da8-c2bb-83e5-b9a2-279e0d16bc40",
            "01a07da8-c2bb-7001-8000-000000000001",
            "6ba7b810-9dad-11d1-80b4-00c04fd430c8",
            "8f0d1a3c-52b1-4c1e-9d2f-3a4b5c6d7e8f",
            "00000000-0000-8000-8000-000000000001",
            "f0000000-0000-8000-8000-000000000001",
        ] {
            let (found, body) = vcon(uuid, "kept");
            assert!(
                f.store.create(&f.caller, &found, &body).is_ok(),
                "a vCon with a uuid of its own is stored"
            );
        }
        let id = "01a07da8-c2bb-83e5-b9a2-279e0d16bc40";
        let (found, body) = vcon(id, "changed");
        let now = f.store.get(&f.caller, found.uuid).expect("the first vCon");
        f.store
            .replace(&f.caller, now.version, &found, &body)
            .expect("replaced");
        let examined = examine(&f, Retention::Years(7), START);
        assert_eq!(
            (examined.versions, examined.uuids_with_time),
            (7, 3),
            "seven versions of six vCons, three with a time"
        );
    }

    #[test]
    fn a_missing_or_unreadable_object_is_damage() {
        let f = fixture();
        let (_, missing) = stored(&f, 0);
        let (_, altered) = stored(&f, 1);
        stored(&f, 2);
        f.fs.remove(&f.store.object_file(missing)).expect("remove");
        f.fs.remove(&f.store.object_file(altered)).expect("remove");
        f.fs.write_new(&f.store.object_file(altered), b"not a sealed body")
            .expect("write");
        let mut expected = vec![missing, altered];
        expected.sort_by_key(|v| v.0);
        assert_eq!(examine(&f, Retention::Years(7), START).damaged, expected);
    }

    #[test]
    fn files_no_row_names_are_leftovers_and_foreign_files_are_not_ours() {
        let f = fixture();
        let (_, version) = stored(&f, 0);
        let orphan = VersionId([0x0e; 16]);
        let objects = f.store.objects_dir.clone();
        for name in [
            orphan.to_string(),
            format!("{orphan}.tmp"),
            format!("{version}.tmp"),
            "notes.txt".to_owned(),
        ] {
            f.fs.write_new(&objects.join(name), b"x").expect("write");
        }
        let mut expected = vec![
            orphan.to_string(),
            format!("{orphan}.tmp"),
            format!("{version}.tmp"),
        ];
        expected.sort();
        let found = examine(&f, Retention::Years(7), START);
        assert_eq!(found.leftovers, expected);
        assert_eq!(found.damaged, Vec::<VersionId>::new());
    }

    #[test]
    fn versions_due_are_counted_from_when_each_fell_due_and_a_hold_keeps_them() {
        let f = fixture();
        let (deleted_early, _) = stored(&f, 0);
        let (deleted_late, _) = stored(&f, 1);
        let (held, _) = stored(&f, 2);
        stored(&f, 3);
        f.store
            .delete(&f.caller, deleted_early, Retention::Years(7))
            .expect("deleted");
        f.store
            .delete(&f.caller, held, Retention::Years(7))
            .expect("deleted");
        f.store.set_hold(&f.caller, held, true).expect("held");
        // Deleted after its period had already run out: due from the delete.
        f.clock.set(datetime!(2026-10-26 09:00 UTC));
        f.store
            .delete(&f.caller, deleted_late, Retention::Years(7))
            .expect("deleted");
        let found = examine(&f, Retention::Days(1), datetime!(2026-10-27 12:00 UTC));
        assert_eq!(found.due, 2, "the held one is not due");
        assert_eq!(
            found.oldest_due_since,
            Some(datetime!(2026-10-24 12:00 UTC)),
            "a day after it was stored"
        );
        let later = examine(&f, Retention::Years(7), datetime!(2026-10-27 12:00 UTC));
        assert_eq!((later.due, later.oldest_due_since), (0, None));
        assert_eq!(later.versions, 4);
    }

    /// A version hidden after its period had run out became due when it was
    /// hidden, not when the period ended.
    #[test]
    fn a_version_hidden_late_is_due_from_its_hiding() {
        let f = fixture();
        let (uuid, _) = stored(&f, 0);
        f.clock.set(datetime!(2026-10-26 09:00 UTC));
        f.store
            .delete(&f.caller, uuid, Retention::Years(7))
            .expect("deleted");
        let found = examine(&f, Retention::Days(1), datetime!(2026-10-27 12:00 UTC));
        assert_eq!(found.due, 1);
        assert_eq!(
            found.oldest_due_since,
            Some(datetime!(2026-10-26 09:00 UTC))
        );
    }

    #[test]
    fn purges_since_the_key_was_rotated_are_counted() {
        let f = fixture();
        let (first, _) = stored(&f, 0);
        let (second, _) = stored(&f, 1);
        f.clock.set(datetime!(2026-10-24 12:00 UTC));
        f.store
            .delete(&f.caller, first, Retention::Days(0))
            .expect("deleted and purged");
        f.clock.set(datetime!(2026-10-25 12:00 UTC));
        f.store
            .delete(&f.caller, second, Retention::Days(0))
            .expect("deleted and purged");
        // A purge that failed was recorded too; it erased nothing.
        f.store
            .conn()
            .execute(
                "INSERT INTO audit (at, actor, action, target, version, status, count)
                 VALUES ('2026-10-23T13:00:00Z', 'sweep', 'purge', NULL, NULL, 500, 1)",
                [],
            )
            .expect("a failed purge's record");
        let now = datetime!(2026-10-26 12:00 UTC);
        let all = f
            .store
            .examine(Retention::Days(0), START, now)
            .expect("examined");
        assert_eq!(all.purges_since_key, 2);
        assert_eq!(
            all.oldest_purge_since_key,
            Some(datetime!(2026-10-24 12:00 UTC))
        );
        let since = f
            .store
            .examine(Retention::Days(0), datetime!(2026-10-25 00:00 UTC), now)
            .expect("examined");
        assert_eq!(since.purges_since_key, 1);
        assert_eq!(
            since.oldest_purge_since_key,
            Some(datetime!(2026-10-25 12:00 UTC))
        );
        assert_eq!(since.versions, 0);
    }
}
