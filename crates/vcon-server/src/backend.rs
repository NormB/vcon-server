// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Where the server's data is kept: each tenant's catalog of rows and its
//! sealed objects, the registry of tenants and keys, and the places
//! tenants are made in.
//!
//! These are traits because Store and Tenants are written once over more
//! than one backend: the local data directory now, and a PostgreSQL
//! catalog and S3-compatible objects next. Store and Tenants hold every
//! rule and call these for each statement they need; a backend implements
//! statements, never a rule, so the rules cannot drift between backends.
//!
//! The local backend, SQLCipher catalog files and directories of object
//! files, is in `local`.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use time::OffsetDateTime;
use uuid::Uuid;

use crate::audit::{Action, AuditError, Entry};
use crate::clock::Clock;
use crate::consent::Consent;
use crate::envelope::Key;
use crate::ids::{FileId, KeyId, TenantId, UserId, VersionId};
use crate::store::{OpenError, Store, StoreError};
use crate::tenants::{Removal, TenantError};

#[cfg(test)]
pub(crate) mod conformance;
pub mod local;
#[cfg(test)]
mod registry_conformance;
// Moving objects into a bucket, so only a build with S3 has it.
#[cfg(feature = "s3")]
pub(crate) mod migrate;
// The rows `catalog move` copies between the backends.
#[cfg(feature = "postgres")]
pub(crate) mod moving;
pub(crate) mod pack;
// The catalogs in PostgreSQL, a preview: several servers serve a database.
#[cfg(feature = "postgres")]
pub(crate) mod postgres;
#[cfg(feature = "s3")]
pub(crate) mod s3;

/// What [`CatalogTx::reserve_wraps`] granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reservation {
    /// The wraps granted; 0 at the limit.
    pub granted: u64,
    /// The key's wraps counted, the granted ones included.
    pub counted: u64,
}

/// A tenant's catalog row for a uuid, as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VconRow {
    pub current: Option<VersionId>,
    pub deleted_at: Option<i64>,
}

/// A version row's columns that reading it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRow {
    /// The form's name as stored: unsigned, signed or encrypted.
    pub form: String,
    pub gzip: bool,
    /// The body's size in bytes, as received.
    pub size: u64,
    pub wrapped: Vec<u8>,
    /// Where its sealed blob is when it is packed; None: in its object.
    pub place: Option<Packed>,
}

/// A packed version's row in its pack file, and the file as its catalog
/// row records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packed {
    pub file: FileId,
    /// The UTC store date of the file's rows, as its name writes it.
    pub date: String,
    /// The file's length in bytes.
    pub bytes: u64,
    pub place: pack::Place,
}

/// What one write or purge changes in a tenant's storage counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageChange {
    /// Body bytes added, or taken away when negative.
    pub bytes: i64,
    /// Versions added or taken away.
    pub versions: i64,
    /// vCons added or taken away.
    pub vcons: i64,
}

/// A version row to add.
#[derive(Debug, Clone, Copy)]
pub struct NewVersion<'a> {
    pub version: VersionId,
    pub uuid: Uuid,
    pub form: &'static str,
    pub gzip: bool,
    pub size: i64,
    pub stored_at: i64,
    pub key: KeyId,
    pub wrapped: &'a [u8],
}

/// A hidden version as the purge rule reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HiddenRow {
    pub uuid: Uuid,
    pub stored_at: i64,
    pub held: bool,
    pub deleted: bool,
}

/// What the expiry of a live vCon reads of one uuid (store/expire.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveClock {
    pub uuid: Uuid,
    /// Whether the uuid is under a legal hold.
    pub held: bool,
    /// When the current version was stored.
    pub stored_at: i64,
    /// When the uuid was last renewed; None if it never was.
    pub renewed_at: Option<i64>,
    /// When the uuid was first stored: the order of the vCons' index.
    pub listed_at: i64,
}

/// A kept version as a legal listing reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptRow {
    pub version: VersionId,
    pub stored_at: i64,
    pub hidden_at: Option<i64>,
}

/// A live uuid as the list reads it: its current version, the uuid's first
/// store time, and the current version's store time if its row is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedRow {
    pub uuid: Uuid,
    pub version: VersionId,
    pub stored_at: i64,
    pub updated_at: Option<i64>,
    /// Its consent record, when it has one and the page asked for them.
    /// Boxed, so that a row without one stays small.
    pub consent: Option<Box<Consent>>,
}

/// A place in the list's order, which the rows of a page come after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Before {
    /// The place of this vCon, first stored at this time.
    Vcon(i64, Uuid),
    /// The end of the vCons first stored at this time: the page goes on with
    /// an earlier one, whatever the order within one time is.
    Time(i64),
}

impl Before {
    pub(crate) fn at(self) -> i64 {
        match self {
            Before::Vcon(at, _) | Before::Time(at) => at,
        }
    }

    pub(crate) fn uuid(self) -> Option<Uuid> {
        match self {
            Before::Vcon(_, uuid) => Some(uuid),
            Before::Time(_) => None,
        }
    }
}

/// What a page of the list asks the catalog for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageQuery {
    /// Rows strictly after this place in the list's order, which goes back
    /// in time.
    pub before: Option<Before>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    /// How many rows at most.
    pub rows: i64,
    /// Each row with the vCon's consent record, when it has one: what a
    /// tenant that requires consent is listed by.
    pub consented: bool,
}

impl PageQuery {
    /// The newest and the oldest time a row of the page may have: a catalog
    /// starts at the one and stops at the other by its index. It could not
    /// with `before` and `until` as conditions that may be absent: it would
    /// begin at the newest row each time, and test every row on the way.
    pub(crate) fn times(&self) -> (i64, i64) {
        let before = self.before.map_or(i64::MAX, Before::at);
        // No vCon was stored in the first nanosecond there is.
        let until = self.until.map_or(i64::MAX, |until| until.saturating_sub(1));
        (before.min(until), self.since.unwrap_or(i64::MIN))
    }
}

/// A version row as `check` and `examine` read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExaminedRow {
    pub version: VersionId,
    pub uuid: Uuid,
    pub stored_at: i64,
    pub hidden_at: Option<i64>,
    pub held: bool,
}

/// A kept version as the export reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedRow {
    pub version: VersionId,
    pub uuid: Uuid,
    pub form: String,
    pub gzip: bool,
    pub size: i64,
    pub stored_at: i64,
    /// Its uuid's current version, and the uuid not deleted.
    pub live: bool,
    pub wrapped: Vec<u8>,
    /// Where its sealed blob is when it is packed; None: in its object.
    pub place: Option<Packed>,
}

/// A version still in its own object, as a pack run plans it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnpackedRow {
    pub version: VersionId,
    pub stored_at: i64,
    /// The body's size in bytes, as received.
    pub size: i64,
}

/// A recorded pack file, as its row says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackFileRow {
    pub date: String,
    pub bytes: u64,
    /// When no place named it any more; None while one may.
    pub unnamed_at: Option<i64>,
}

/// A new pack file's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewPackFile<'a> {
    pub file: FileId,
    pub date: &'a str,
    pub rows: i64,
    pub bytes: i64,
    pub created_at: i64,
}

/// A data key to rewrap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedRow {
    pub version: VersionId,
    pub uuid: Uuid,
    pub wrapped: Vec<u8>,
}

/// How a commit that did not succeed ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum CommitError {
    /// Nothing of the transaction was kept.
    RolledBack,
    /// The transaction may or may not have been kept.
    Unknown,
}

impl std::fmt::Display for CommitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CommitError::RolledBack => "the transaction was rolled back",
            CommitError::Unknown => "the transaction may or may not have been kept",
        })
    }
}

impl std::error::Error for CommitError {}

/// What the checkpoint after a purge ([`Catalog::after_purge`]) came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checkpointed {
    /// Made: the WAL holds no page written before it.
    Done,
    /// Not made: a reader held the WAL and the caller is stopping.
    Stopped,
    /// Not made: a reader held the WAL for the whole of the patience.
    Busy,
}

/// How many rows of a local catalog one [`Part`] reads. A tenant's requests
/// wait while a part is read, a few milliseconds, and get their turn before
/// the next.
pub const PART_ROWS: i64 = 4096;

/// A part of a scan over every row of a table. A scan in one transaction
/// would hold a local catalog's one connection for as long as it takes,
/// which grows with the tenant, and every request of the tenant would wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part<T> {
    pub rows: Vec<T>,
    /// What to read the next part after; None when this was the last.
    pub next: Option<i64>,
}

/// What a part of a log held ([`CatalogTx::look_for_open_count`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Looked {
    /// The first counted record that no close names is at this place, or
    /// may be.
    Open(u64),
    /// There is none before this place, where the next part begins.
    More(u64),
    /// There is none in the log, whose next record takes this place.
    End(u64),
}

/// One tenant's catalog.
pub trait Catalog: Send + Sync {
    /// A transaction that writes: one at a time per tenant, so a tenant's
    /// writes queue here, or, in a catalog that begins the transaction
    /// with its first statement, at that statement. A caller does nothing
    /// that needs the tenant's writes held off between this call and the
    /// transaction's first statement.
    fn immediate(&self) -> Result<Box<dyn CatalogTx + '_>, StoreError>;
    /// A transaction that only reads, seeing one consistent state.
    fn snapshot(&self) -> Result<Box<dyn CatalogTx + '_>, StoreError>;
    /// Start-up recovery of the catalog itself (local: the WAL is
    /// checkpointed with truncation).
    fn recover(&self) -> Result<(), StoreError>;
    /// What follows purges (local: the WAL is checkpointed with truncation,
    /// asking without waiting and waiting between tries). While a reader
    /// holds the WAL, `stopping` is asked between tries, and the wait ends
    /// once it answers true or once it has lasted `patience`: the answer
    /// then says which, and the checkpoint is owed to a later purge. The
    /// first try is made whatever `stopping` answers. A catalog with no
    /// such checkpoint (PostgreSQL) answers `Done` without asking.
    fn after_purge(
        &self,
        stopping: &dyn Fn() -> bool,
        patience: std::time::Duration,
    ) -> Result<Checkpointed, StoreError>;
    /// Waits until every commit made so far is durable and answers whether
    /// it is: Io when a sync failed, so a commit may be lost. A caller
    /// closing an idle store calls it before dropping the store, and
    /// begins nothing after it. A catalog whose commits are durable when
    /// they return (PostgreSQL) answers Ok at once.
    fn close(&self) -> Result<(), StoreError> {
        Ok(())
    }
    /// Copies the catalog, as it is in one transaction, into a local
    /// catalog file at `to` under the same catalog key.
    fn backup_into(&self, to: &Path) -> Result<(), StoreError>;
    /// The next `most` versions after `after`, in the order of their ids,
    /// of the copy `backup_into` wrote at `copy`, each with its place in
    /// that copy.
    fn copied_versions(
        &self,
        copy: &Path,
        after: Option<VersionId>,
        most: usize,
    ) -> Result<Vec<(VersionId, Option<Packed>)>, StoreError>;
    /// Every row of the catalog, its audit log included, for
    /// `catalog move`.
    #[cfg(feature = "postgres")]
    fn moved_rows(&self) -> Result<moving::TenantRows, StoreError>;
    /// Makes the copy `backup_into` wrote at `copy` say that every version
    /// is in its own object: no place, no pack file, no purge left to
    /// finish.
    fn unpack_copy(&self, copy: &Path) -> Result<(), StoreError>;
    /// Writes every audit record after the seq `after` as JSON lines,
    /// oldest first.
    fn export(&self, after: i64, out: &mut dyn Write) -> Result<(), AuditError>;
    /// The local connection, for tests that read or break the catalog
    /// directly.
    /// Makes the `nth` commit from now fail as `how` says: kept and then
    /// reported unknown, or rolled back.
    #[cfg(test)]
    fn fail_commit(&self, nth: usize, how: CommitError);
    /// For tests: `busy` is sent a message each time a checkpoint after a
    /// purge finds a reader in its way and is about to wait.
    #[cfg(test)]
    fn on_checkpoint_wait(&self, busy: std::sync::mpsc::Sender<()>);
    #[cfg(test)]
    fn local_conn(&self) -> std::sync::MutexGuard<'_, rusqlite::Connection>;
    /// For tests: a local catalog's holds are timed in `holds` from now on.
    #[cfg(test)]
    fn time_in(&mut self, _holds: &'static crate::holds::Holds) {}
    /// For tests: returns once `n` threads wait for a sync of the local
    /// catalog's WAL (panics after 20 s); a catalog with no such sync
    /// returns at once.
    #[cfg(test)]
    fn await_sync_waiters(&self, _n: usize) {}
    /// For tests: the threads waiting now for a sync of the local
    /// catalog's WAL; 0 for a catalog with no such sync.
    #[cfg(test)]
    fn sync_waiters(&self) -> usize {
        0
    }
}

/// The statements Store runs in a catalog transaction. Dropping one
/// without `commit` rolls it back.
pub trait CatalogTx {
    /// Whether the uuid has a tombstone: it was purged.
    fn tombstoned(&mut self, uuid: Uuid) -> Result<bool, StoreError>;
    fn vcon_row(&mut self, uuid: Uuid) -> Result<Option<VconRow>, StoreError>;
    fn version_row(&mut self, version: VersionId) -> Result<Option<VersionRow>, StoreError>;
    /// Whether `version` is a kept version of `uuid`.
    fn has_version(&mut self, version: VersionId, uuid: Uuid) -> Result<bool, StoreError>;
    fn insert_version(&mut self, row: &NewVersion) -> Result<(), StoreError>;
    fn insert_vcon(
        &mut self,
        uuid: Uuid,
        current: VersionId,
        stored_at: i64,
    ) -> Result<(), StoreError>;
    fn set_current(&mut self, uuid: Uuid, current: VersionId) -> Result<(), StoreError>;
    fn hide_version(&mut self, version: VersionId, at: i64) -> Result<(), StoreError>;
    /// Marks the uuid deleted at `at` with no current version, and hides
    /// every version of it not hidden yet.
    fn mark_deleted(&mut self, uuid: Uuid, at: i64) -> Result<(), StoreError>;
    /// Wraps counted against a tenant key.
    fn wraps(&mut self, key: KeyId) -> Result<u64, StoreError>;
    fn add_wrap(&mut self, key: KeyId) -> Result<(), StoreError>;
    /// Reserves up to `most` wraps of `key` without passing `limit` wraps
    /// counted in all: adds what it grants to the count, read and added
    /// inside the write transaction, which holds the tenant's one write
    /// order (a local catalog's immediate transaction, PostgreSQL's tenant
    /// lock), so two servers on one catalog never grant past `limit`
    /// together. The wraps granted (0 at the limit), and the key's count
    /// with them.
    fn reserve_wraps(
        &mut self,
        key: KeyId,
        most: u64,
        limit: u64,
    ) -> Result<Reservation, StoreError>;
    /// Records that a write of `version` began, before its object is
    /// written: until the row that names the object is added, this
    /// pending row tells recovery the object is a write under way. `at` is
    /// this process's clock, which a data directory's catalog records; a
    /// database records the time by its own clock instead
    /// ([`CatalogTx::clock_now`]).
    fn add_pending(&mut self, version: VersionId, at: i64) -> Result<(), StoreError>;
    /// The time, in nanoseconds since the epoch, by the clock that this
    /// catalog keeps every time by and judges every time by: pending rows,
    /// store times, unnamed pack files, written manifests and audit
    /// records. On a data directory it is `host`, this process's clock
    /// (one process holds a data directory, so one clock wrote every
    /// row); on a database, the database's clock, read once as the
    /// transaction begins, so that servers whose host clocks differ agree
    /// on each time. Each call in one transaction answers the same time.
    fn clock_now(&mut self, host: i64) -> Result<i64, StoreError>;
    /// Deletes the pending row of `version`, and says whether there was
    /// one.
    fn drop_pending(&mut self, version: VersionId) -> Result<bool, StoreError>;
    /// Every pending row: the version and when its write began, by
    /// version id.
    fn pending(&mut self) -> Result<Vec<(VersionId, i64)>, StoreError>;
    /// Records that the writing of pack file `file` began, before the file
    /// is put: until the file's row is added, this pending row tells
    /// recovery the file is a write under way. `at` is as in
    /// [`CatalogTx::add_pending`].
    fn add_pending_file(&mut self, file: FileId, at: i64) -> Result<(), StoreError>;
    /// Deletes the pending row of pack file `file`, and says whether there
    /// was one.
    fn drop_pending_file(&mut self, file: FileId) -> Result<bool, StoreError>;
    /// Every pending row of a pack file: the file and when its writing
    /// began, by file id.
    fn pending_files(&mut self) -> Result<Vec<(FileId, i64)>, StoreError>;
    /// Every version still in its own object, by store time and then
    /// version id.
    fn unpacked(&mut self) -> Result<Vec<UnpackedRow>, StoreError>;
    /// Whether `version` is kept and still in its own object.
    fn is_unpacked(&mut self, version: VersionId) -> Result<bool, StoreError>;
    fn insert_pack_file(&mut self, row: &NewPackFile) -> Result<(), StoreError>;
    /// Moves `version`'s place to `place` in `file`.
    fn set_place(
        &mut self,
        version: VersionId,
        file: FileId,
        place: pack::Place,
    ) -> Result<(), StoreError>;
    /// Every pack file the catalog records.
    fn pack_files(&mut self) -> Result<Vec<FileId>, StoreError>;
    /// A recorded pack file's row; None if it has none.
    fn pack_file(&mut self, file: FileId) -> Result<Option<PackFileRow>, StoreError>;
    /// Every kept version packed in `file`, with its store time and place,
    /// by row group and row.
    fn placed_in(&mut self, file: FileId) -> Result<Vec<(VersionId, i64, Packed)>, StoreError>;
    /// Lists `file` for a purge's rewrite; one listed already stays listed.
    fn add_purge_pending(&mut self, file: FileId) -> Result<(), StoreError>;
    fn purge_pending(&mut self) -> Result<Vec<FileId>, StoreError>;
    fn delete_purge_pending(&mut self, file: FileId) -> Result<(), StoreError>;
    /// Marks `file` as no longer named by any place, at `at`.
    fn unname_pack_file(&mut self, file: FileId, at: i64) -> Result<(), StoreError>;
    /// Every recorded file marked unnamed.
    fn unnamed_files(&mut self) -> Result<Vec<FileId>, StoreError>;
    fn delete_pack_file(&mut self, file: FileId) -> Result<(), StoreError>;
    /// Takes the next manifest number, never one given before.
    fn allocate_manifest(&mut self) -> Result<i64, StoreError>;
    /// The manifest numbers taken and not yet marked written, in order.
    fn unpublished_manifests(&mut self) -> Result<Vec<i64>, StoreError>;
    fn mark_published(&mut self, seq: i64, at: i64) -> Result<(), StoreError>;
    /// Every manifest marked written, with when, by number.
    fn published_manifests(&mut self) -> Result<Vec<(i64, i64)>, StoreError>;
    fn delete_manifest(&mut self, seq: i64) -> Result<(), StoreError>;
    /// Every pack file the catalog names (not unnamed), with its date, its
    /// rows and its length, by date and then file id.
    fn named_files(&mut self) -> Result<Vec<(FileId, PackFileRow, i64)>, StoreError>;
    /// The versions a read returns: current, of a uuid not deleted, in
    /// version order.
    fn live_versions(&mut self) -> Result<Vec<VersionId>, StoreError>;
    /// Every version id with its place, in version order; a place that is
    /// not whole is `Damaged` for that version alone.
    #[expect(clippy::type_complexity, reason = "one result per version")]
    fn places(
        &mut self,
    ) -> Result<Vec<(VersionId, Result<Option<Packed>, StoreError>)>, StoreError>;
    fn count_versions(&mut self) -> Result<u64, StoreError>;
    /// The versions whose row names a pack file.
    fn count_packed(&mut self) -> Result<u64, StoreError>;
    fn count_held(&mut self) -> Result<u64, StoreError>;
    /// The version rows after `after`, a [`Part`] of them, each with its
    /// place as [`CatalogTx::places`] gives it. Rows that were there before
    /// the first part was read, and still are, are each in one part.
    #[expect(clippy::type_complexity, reason = "one result per version")]
    fn places_part(
        &mut self,
        after: Option<i64>,
    ) -> Result<Part<(VersionId, Result<Option<Packed>, StoreError>)>, StoreError>;
    /// The hidden versions of `uuid`.
    fn hidden_versions(&mut self, uuid: Uuid) -> Result<Vec<VersionId>, StoreError>;
    /// The hidden ones of the version rows after `after`, read in parts as
    /// [`CatalogTx::places_part`] reads them.
    fn hidden_part(&mut self, after: Option<i64>) -> Result<Part<VersionId>, StoreError>;
    /// A hidden version with its uuid's hold and deletion; None if it is
    /// gone or not hidden.
    fn hidden_row(&mut self, version: VersionId) -> Result<Option<HiddenRow>, StoreError>;
    fn delete_version(&mut self, version: VersionId) -> Result<(), StoreError>;
    fn versions_of(&mut self, uuid: Uuid) -> Result<u64, StoreError>;
    /// Removes the uuid's row and adds its tombstone.
    fn tombstone(&mut self, uuid: Uuid, at: i64) -> Result<(), StoreError>;
    /// The latest kept version of a uuid, by store time and then by the
    /// order the rows were added.
    fn latest(&mut self, uuid: Uuid) -> Result<Option<VersionId>, StoreError>;
    /// Every kept version of a uuid, oldest first, in the same order.
    fn kept(&mut self, uuid: Uuid) -> Result<Vec<KeptRow>, StoreError>;
    fn unhide(&mut self, version: VersionId) -> Result<(), StoreError>;
    /// Makes `version` current and clears the uuid's deletion.
    fn undelete(&mut self, uuid: Uuid, version: VersionId) -> Result<(), StoreError>;
    fn set_hold(&mut self, uuid: Uuid, on: bool) -> Result<(), StoreError>;
    /// The consent record of the uuid's vCon row; None when it has none.
    /// A uuid with no row has none.
    fn consent(&mut self, uuid: Uuid) -> Result<Option<Consent>, StoreError>;
    /// Replaces the consent record of the uuid's vCon row. The record
    /// lives and dies with the row, so a purge removes it.
    fn set_consent(&mut self, uuid: Uuid, record: &Consent) -> Result<(), StoreError>;
    /// The expiry clock of a live uuid; None for a uuid with no row or a
    /// deleted one.
    fn live_clock(&mut self, uuid: Uuid) -> Result<Option<LiveClock>, StoreError>;
    /// Sets when the uuid was last renewed. The time lives and dies with
    /// the uuid's vCon row, so a purge removes it. A uuid with no row has
    /// none.
    fn set_renewed_at(&mut self, uuid: Uuid, at: i64) -> Result<(), StoreError>;
    /// Up to `rows` live uuids with no hold whose current version was
    /// stored, and which were renewed, at or before `by`, in the order of
    /// the vCons' index (first store time, then uuid), after `after`.
    fn expirable(
        &mut self,
        by: i64,
        after: Option<(i64, Uuid)>,
        rows: i64,
    ) -> Result<Vec<LiveClock>, StoreError>;
    fn page(&mut self, query: &PageQuery) -> Result<Vec<ListedRow>, StoreError>;
    /// Up to `limit` data keys wrapped under `key`, in version order.
    fn wrapped_under(&mut self, key: KeyId, limit: usize) -> Result<Vec<WrappedRow>, StoreError>;
    fn set_wrapped(
        &mut self,
        version: VersionId,
        key: KeyId,
        wrapped: &[u8],
    ) -> Result<(), StoreError>;
    fn count_not_under(&mut self, key: KeyId) -> Result<u64, StoreError>;
    /// Every version row with its uuid's hold, in version order.
    fn examined(&mut self) -> Result<Vec<ExaminedRow>, StoreError>;
    /// Every kept version stored at or after `since` and before `until`,
    /// by store time and then version id.
    fn exported(
        &mut self,
        since: Option<i64>,
        until: Option<i64>,
    ) -> Result<Vec<ExportedRow>, StoreError>;
    /// Up to `rows` kept versions, as `exported` lists them, after the one
    /// stored at `after`'s time with its id.
    fn exported_after(
        &mut self,
        after: Option<(i64, VersionId)>,
        rows: u32,
    ) -> Result<Vec<ExportedRow>, StoreError>;
    /// The times of every successful purge recorded, as stored.
    fn purge_times(&mut self) -> Result<Vec<String>, StoreError>;
    /// Starts a nested part that `rollback_part` undoes and `release_part`
    /// keeps.
    fn begin_part(&mut self) -> Result<(), StoreError>;
    fn release_part(&mut self) -> Result<(), StoreError>;
    fn rollback_part(&mut self) -> Result<(), StoreError>;
    /// Appends an audit record.
    fn record(&mut self, entry: &Entry, now: OffsetDateTime) -> Result<(), AuditError> {
        self.record_with(entry, crate::audit::chain::Detail::NONE, now)
    }
    /// Appends an audit record with the purpose and signer `detail` holds,
    /// when it holds any.
    fn record_with(
        &mut self,
        entry: &Entry,
        detail: crate::audit::chain::Detail<'_>,
        now: OffsetDateTime,
    ) -> Result<(), AuditError>;
    /// The tenant's storage counter, or None when it is not counted yet.
    fn usage(&mut self) -> Result<Option<crate::limits::Usage>, StoreError>;
    /// Changes the counter by `change`; a tenant not counted yet stays so.
    fn add_usage(&mut self, change: UsageChange) -> Result<(), StoreError>;
    /// Adds the version `row` and changes the counter by `change`, as
    /// `insert_version` then `add_usage` do. A backend whose every
    /// statement is a round trip does both in one.
    fn insert_counted_version(
        &mut self,
        row: &NewVersion,
        change: UsageChange,
    ) -> Result<(), StoreError> {
        self.insert_version(row)?;
        self.add_usage(change)
    }
    /// Deletes `version`'s row and answers its body size as stored, or
    /// None when no row has it, as `version_size` then `delete_version`
    /// do. A backend whose every statement is a round trip does both in
    /// one.
    fn delete_version_sized(&mut self, version: VersionId) -> Result<Option<u64>, StoreError> {
        let size = self.version_size(version)?;
        if size.is_some() {
            self.delete_version(version)?;
        }
        Ok(size)
    }
    /// Sets the counter to `usage`, or with None makes it not counted.
    fn set_usage(&mut self, usage: Option<crate::limits::Usage>) -> Result<(), StoreError>;
    /// The tenant's storage counted from its rows.
    fn counted_usage(&mut self) -> Result<crate::limits::Usage, StoreError>;
    /// The body size of `version` as stored, or None when no row has it.
    fn version_size(&mut self, version: VersionId) -> Result<Option<u64>, StoreError>;
    /// Adds one to a counted audit record.
    fn count(&mut self, entry: &Entry, now: OffsetDateTime) -> Result<(), AuditError>;
    /// Adds `times` to the counted audit record of the minute of `now`: what
    /// was added up in memory, written once.
    fn count_many(
        &mut self,
        entry: &Entry,
        now: OffsetDateTime,
        times: u64,
    ) -> Result<(), AuditError>;
    /// Looks through the log's records from place `from`, a part of them,
    /// for a counted record that no close names.
    fn look_for_open_count(&mut self, from: u64) -> Result<Looked, AuditError>;
    /// Makes a checkpoint of the log at `now` (`audit::tree::checkpoint`);
    /// the transaction is to be committed when one was made.
    fn checkpoint(
        &mut self,
        job: &crate::audit::tree::Job,
        now: OffsetDateTime,
    ) -> Result<crate::audit::tree::Outcome, AuditError>;
    /// The log's newest checkpoint: the records it covers and the SHA-256
    /// of its payload.
    fn newest_checkpoint(&mut self)
    -> Result<Option<(u64, crate::audit::chain::Hash)>, AuditError>;
    /// The SHA-256 of the payload of the log's checkpoint at `n`, if it
    /// has one.
    fn checkpoint_hash_at(
        &mut self,
        n: u64,
    ) -> Result<Option<crate::audit::chain::Hash>, AuditError>;
    /// The log's checkpoints that cover more than `after` records, by n.
    fn checkpoints(&mut self, after: u64) -> Result<Vec<crate::audit::tree::Stored>, AuditError>;
    /// The log's signing keys, by ordinal, without their seeds.
    fn checkpoint_keys(&mut self) -> Result<Vec<crate::audit::tree::PublicKey>, AuditError>;
    /// Writes at most `limit` audit records after the seq `after` as JSON
    /// lines, oldest first; None is no limit.
    fn audit_lines(
        &mut self,
        after: i64,
        limit: Option<u32>,
        out: &mut dyn Write,
    ) -> Result<(), AuditError>;
    fn commit(self: Box<Self>) -> Result<(), CommitError>;
    /// Commits, and returns once the commit is written and seen by every
    /// later transaction, without waiting until it is durable where
    /// `commit` would wait for that (the local catalog's group sync); a
    /// catalog whose COMMIT is durable when it returns commits as `commit`
    /// does. Only for a commit that nothing is answered from, and whose
    /// caller commits again on this catalog, waiting, before it answers:
    /// the later commit is durable only with every one before it (a WAL
    /// keeps a prefix of its commits), so its wait covers this one.
    fn commit_unsynced(self: Box<Self>) -> Result<(), CommitError> {
        self.commit()
    }
    /// Ends a transaction without committing it, once nothing it read can
    /// be lost: the local catalog rolls it back, lets the connection go and
    /// waits until every commit it may have seen is durable. Dropping a
    /// transaction does the same but cannot report a failed wait, so what is
    /// answered from what a transaction read is answered after this.
    ///
    /// # Errors
    ///
    /// `Io` if a commit it may have seen could not be made durable.
    fn end(self: Box<Self>) -> Result<(), StoreError> {
        Ok(())
    }
}

/// Why an object call failed.
#[derive(Debug)]
#[must_use]
pub enum ObjectError {
    /// No object has the name.
    Missing,
    /// The storage failed; the error says how.
    Io(std::io::Error),
    /// A write failed as on a full disk, and the disk has room: the
    /// tenant's directory takes no more names.
    DirectoryFull(std::io::Error),
}

impl std::fmt::Display for ObjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ObjectError::Missing => f.write_str("no object has the name"),
            ObjectError::Io(e) => write!(f, "the object storage failed: {e}"),
            ObjectError::DirectoryFull(e) => {
                write!(f, "the directory of the objects takes no more files: {e}")
            }
        }
    }
}

impl std::error::Error for ObjectError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ObjectError::Missing => None,
            ObjectError::Io(e) | ObjectError::DirectoryFull(e) => Some(e),
        }
    }
}

/// One tenant's sealed objects, named by version id.
pub trait Objects: Send + Sync {
    /// Writes a new object; it is durable once this returns Ok. On an
    /// error nothing of it is left that `list` would call a version.
    fn put(&self, version: VersionId, blob: Vec<u8>) -> Result<(), ObjectError>;
    fn get(&self, version: VersionId) -> Result<Vec<u8>, ObjectError>;
    /// Removes an object. One already absent is `Missing`, or Ok where the
    /// storage cannot tell (S3 answers success either way); callers treat
    /// both as removed.
    fn remove(&self, version: VersionId) -> Result<(), ObjectError>;
    /// Every name held, sorted, leftovers included.
    fn list(&self) -> Result<Vec<String>, ObjectError>;
    /// Removes a name `list` returned.
    fn remove_name(&self, name: &str) -> Result<(), ObjectError>;
    /// Makes removals durable.
    fn sync(&self) -> Result<(), ObjectError>;
}

/// One tenant's pack files, each named by `pack::name` under the tenant's
/// own directory. A file never changes once written.
pub trait Packs: Send + Sync + std::fmt::Debug {
    /// `len` bytes of the file `name` from byte `start`; fewer if the file
    /// ends sooner. `Missing` if no file has the name.
    fn read(&self, name: &str, start: u64, len: u64) -> Result<Vec<u8>, ObjectError>;
    /// The file's length; None if no file has the name.
    fn size(&self, name: &str) -> Result<Option<u64>, ObjectError>;
    /// Writes a new file, durable once this returns, only if no file has
    /// the name (`If-None-Match: *` on S3). A name already taken is
    /// `Ok(false)` and writes nothing.
    fn put_new(&self, name: &str, bytes: &[u8]) -> Result<bool, ObjectError>;
    /// Removes a file; one already gone is removed too.
    fn remove(&self, name: &str) -> Result<(), ObjectError>;
    /// Every file name under the tenant's `parquet/`, as `pack::name`
    /// writes them and any other, sorted.
    fn list(&self) -> Result<Vec<String>, ObjectError>;
}

/// A tenant's row in the registry, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantRow {
    pub id: TenantId,
    pub name: String,
    /// The period as `Retention` writes it; None is the server default.
    pub retention: Option<String>,
    /// The metadata level as `Metadata` writes it; None is `none`.
    pub metadata: Option<String>,
    /// The role cap as `Roles` writes it; None is no cap.
    pub role_cap: Option<String>,
    pub created_at: i64,
    pub tenant_key_id: KeyId,
    pub wrapped: Vec<u8>,
    pub pending: Option<Vec<u8>>,
    pub key_since: i64,
    /// The key-encryption key `wrapped` is wrapped under, as a key backend
    /// wrapped it; None when `wrapped` is under the master key file, as in
    /// every row a release before schema version 11 wrote.
    pub kek: Option<WrappedKek>,
    /// The same for `pending`.
    pub pending_kek: Option<WrappedKek>,
}

pub use crate::key_wrap::WrappedKek;

/// The wrapped key-encryption key of a registry row from its two columns:
/// None when both are NULL, an error when only one is (a row no build
/// writes).
pub(crate) fn kek_of(
    wrap_ref: Option<String>,
    blob: Option<Vec<u8>>,
) -> Result<Option<WrappedKek>, TenantError> {
    match (wrap_ref, blob) {
        (Some(wrap_ref), Some(blob)) => Ok(Some(WrappedKek { wrap_ref, blob })),
        (None, None) => Ok(None),
        _ => Err(TenantError::Io),
    }
}

/// An access key's row in the registry, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRow {
    pub id: KeyId,
    pub tenant: Option<TenantId>,
    pub token_hash: Vec<u8>,
    /// The scopes as `Scopes` writes them.
    pub scopes: String,
    pub label: String,
    pub created_at: i64,
    pub revoked_at: Option<i64>,
    /// From when the key is refused; None for a key with no expiry.
    pub expires_at: Option<i64>,
    /// The start of the minute of the key's latest accepted request that
    /// was written; None for a key no request has used.
    pub last_used_at: Option<i64>,
}

/// A user's row in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    pub id: UserId,
    pub label: String,
    /// The identity provider's issuer and its subject for the user; None
    /// for a local account.
    pub identity: Option<(String, String)>,
    pub created_at: i64,
    pub deactivated_at: Option<i64>,
}

/// A membership's row in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MembershipRow {
    pub user: UserId,
    /// None for an operator membership.
    pub tenant: Option<TenantId>,
    /// The roles, as `Roles` writes them.
    pub roles: String,
    pub granted_at: i64,
}

/// A session's row in the registry: one for each live session of a user
/// who signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    /// The SHA-256 of the session's id; the id itself is not kept.
    pub id_hash: Vec<u8>,
    pub user: UserId,
    /// The tenant of the membership the session is for; None for an
    /// operator membership.
    pub tenant: Option<TenantId>,
    /// The scopes the session was given when it started, as `Scopes`
    /// writes them.
    pub scopes: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    /// When the session ends unless a request is seen before.
    pub idle_expires_at: i64,
    /// When the session ends whatever is seen.
    pub expires_at: i64,
    /// The time a request adds to `idle_expires_at`.
    pub idle_seconds: i64,
    /// The authentication methods the sign-in showed, joined with spaces.
    pub amr: String,
    /// The SHA-256 of the session's CSRF token.
    pub csrf_hash: Vec<u8>,
}

/// The work one server does for every server of its catalogs, under a
/// lease ([`Registry::lead`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// The purge sweep, with the recovery that runs before it.
    Sweep,
    /// The pack run.
    Pack,
    /// The audit checkpoint run.
    Checkpoint,
}

/// The registry: tenants, access keys, users, their memberships and
/// sessions, master-key use and the admin log.
pub trait Registry: Send + Sync {
    /// A transaction that writes: one at a time.
    fn immediate(&self) -> Result<Box<dyn RegistryTx + '_>, TenantError>;
    /// A transaction that only reads, seeing one consistent state.
    fn snapshot(&self) -> Result<Box<dyn RegistryTx + '_>, TenantError>;
    /// Writes every admin record after the seq `after` as JSON lines,
    /// oldest first.
    fn export(&self, after: i64, out: &mut dyn Write) -> Result<(), AuditError>;
    /// Copies the registry, as it is in one transaction, into a local
    /// registry file at `to` under the same key, and returns the tenants
    /// that copy lists, by id.
    fn backup_into(&self, to: &Path) -> Result<Vec<TenantId>, TenantError>;
    /// Every row of the registry a move keeps, its audit log included,
    /// with the use of the master key `master` (`catalog move`).
    #[cfg(feature = "postgres")]
    fn moved_rows(&self, master: KeyId) -> Result<moving::RegistryRows, TenantError>;
    /// Takes the lease of `job` for `ttl`, or renews it when this process
    /// holds it already; true when this process holds it now, until `ttl`
    /// from now by the catalogs' clock. A registry in a data directory has
    /// one process, which always holds it; in a database, one server of
    /// those that serve it does.
    fn lead(&self, job: Job, ttl: std::time::Duration) -> Result<bool, TenantError>;
    /// Gives up the lease of `job` when this process holds it, so another
    /// server may take it at once; another's lease is left as it is.
    fn step_down(&self, job: Job) -> Result<(), TenantError>;
    /// Whether this process still has the right to work on the catalogs: a
    /// lock that a database keeps can be lost, and is asked for again here.
    /// The data directory's lock is a file this process keeps open.
    fn keep_lock(&self) -> bool {
        true
    }
    /// Finds out whether a lock kept elsewhere is still there.
    fn probe_lock(&self) {}
    /// How many times such a lock was lost; None where it cannot be.
    fn lock_losses(&self) -> Option<u64> {
        None
    }
    /// Makes the `nth` commit from now fail as `how` says.
    #[cfg(test)]
    fn fail_commit(&self, nth: usize, how: CommitError);
    /// The registry as its own type, for a test that reads or breaks one
    /// backend's storage directly and so must know which backend it has.
    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any;
}

/// The statements Tenants runs in a registry transaction. Dropping one
/// without `commit` rolls it back.
pub trait RegistryTx {
    fn tenant(&mut self, id: TenantId) -> Result<Option<TenantRow>, TenantError>;
    /// Every tenant, by name.
    fn tenants(&mut self) -> Result<Vec<TenantRow>, TenantError>;
    fn name_taken(&mut self, name: &str) -> Result<bool, TenantError>;
    fn insert_tenant(&mut self, row: &TenantRow) -> Result<(), TenantError>;
    /// Sets a tenant's retention; false if no tenant has the id.
    fn set_retention(&mut self, id: TenantId, retention: Option<&str>)
    -> Result<bool, TenantError>;
    /// Sets a tenant's metadata level; false if no tenant has the id.
    fn set_metadata(&mut self, id: TenantId, level: Option<&str>) -> Result<bool, TenantError>;
    /// Sets a tenant's role cap, or with None removes it; false if no tenant
    /// has the id.
    fn set_role_cap(&mut self, id: TenantId, cap: Option<&str>) -> Result<bool, TenantError>;
    /// Closes tenant `id` to every process that shares the registry, as
    /// part of this transaction, or answers why `removal` may not remove
    /// it: it keeps a version, or a uuid under a legal hold. What it keeps
    /// is read with the tenant's writers shut out, and they stay out once
    /// this transaction commits, so nothing is added between the answer and
    /// the removal. The caller has counted already
    /// ([`crate::store::Store::counts`]); a registry that one process
    /// writes, which has drained the tenant, has nothing to add to that.
    /// [`TenantError::Busy`] when another transaction keeps the tenant's
    /// writers' place: this one is then to be dropped, since it holds up
    /// every other change of the registry, and the removal tried again.
    fn close_tenant(
        &mut self,
        id: TenantId,
        removal: Removal,
    ) -> Result<Option<TenantError>, TenantError>;
    /// Removes a tenant's row and revokes its access keys at `at`.
    fn delete_tenant(&mut self, id: TenantId, at: i64) -> Result<(), TenantError>;
    /// Sets a tenant's pending key, wrapped under the master key file when
    /// `kek` is None and under `kek` otherwise.
    fn set_pending(
        &mut self,
        id: TenantId,
        pending: &[u8],
        kek: Option<&WrappedKek>,
    ) -> Result<(), TenantError>;
    /// Makes the pending key current, with its key-encryption key, as
    /// `key` since `at`.
    fn promote_pending(&mut self, id: TenantId, key: KeyId, at: i64) -> Result<(), TenantError>;
    /// Wraps counted against a master key.
    fn master_wraps(&mut self, key: KeyId) -> Result<u64, TenantError>;
    fn add_master_wrap(&mut self, key: KeyId, at: i64) -> Result<(), TenantError>;
    /// Records that a create of tenant `id` began, before its space is
    /// made: until the tenant's row is added, this creating row tells
    /// recovery the space is a create under way (store/pending.rs). `at`
    /// is this process's clock, which a data directory's registry records;
    /// a database records the time by its own clock instead
    /// ([`RegistryTx::clock_now`]).
    fn add_creating(&mut self, id: TenantId, at: i64) -> Result<(), TenantError>;
    /// The time by the clock that the registry keeps every time by that
    /// one server writes and another judges (creating rows, sessions,
    /// access keys' expiry and last use, the start of a key's use, audit
    /// records), as [`CatalogTx::clock_now`] is for a catalog.
    fn clock_now(&mut self, host: i64) -> Result<i64, TenantError>;
    /// Deletes the creating row of `id`, and says whether there was one.
    fn drop_creating(&mut self, id: TenantId) -> Result<bool, TenantError>;
    /// Every creating row: the tenant and when its create began, by id.
    fn creating(&mut self) -> Result<Vec<(TenantId, i64)>, TenantError>;
    /// When the master key's use began, if it is recorded.
    fn master_since(&mut self, key: KeyId) -> Result<Option<i64>, TenantError>;
    fn key(&mut self, id: KeyId) -> Result<Option<KeyRow>, TenantError>;
    /// Every access key, or one tenant's, by creation time then id.
    fn keys(&mut self, tenant: Option<TenantId>) -> Result<Vec<KeyRow>, TenantError>;
    fn insert_key(&mut self, row: &KeyRow) -> Result<(), TenantError>;
    /// Revokes a key at `at` unless it is revoked already.
    fn revoke_key(&mut self, id: KeyId, at: i64) -> Result<(), TenantError>;
    /// Sets a key's last-used time to `at` unless the key already has that
    /// time or a later one; whether a row was changed.
    fn touch_key(&mut self, id: KeyId, at: i64) -> Result<bool, TenantError>;
    fn user(&mut self, id: UserId) -> Result<Option<UserRow>, TenantError>;
    /// Every user, oldest first.
    fn users(&mut self) -> Result<Vec<UserRow>, TenantError>;
    /// Whether an active user has this identity.
    fn identity_taken(&mut self, issuer: &str, subject: &str) -> Result<bool, TenantError>;
    fn insert_user(&mut self, row: &UserRow) -> Result<(), TenantError>;
    /// Deactivates a user at `at` unless it is deactivated already.
    fn deactivate_user(&mut self, id: UserId, at: i64) -> Result<(), TenantError>;
    /// The user's membership in `tenant`, or as an operator for None.
    fn membership(
        &mut self,
        user: UserId,
        tenant: Option<TenantId>,
    ) -> Result<Option<MembershipRow>, TenantError>;
    /// Every membership, each user's oldest first.
    fn memberships(&mut self) -> Result<Vec<MembershipRow>, TenantError>;
    fn insert_membership(&mut self, row: &MembershipRow) -> Result<(), TenantError>;
    /// Sets the roles of the membership `row` names by its user and
    /// tenant.
    fn set_roles(&mut self, row: &MembershipRow) -> Result<(), TenantError>;
    fn delete_membership(
        &mut self,
        user: UserId,
        tenant: Option<TenantId>,
    ) -> Result<(), TenantError>;
    /// Removes every membership a user holds.
    fn delete_memberships_of_user(&mut self, user: UserId) -> Result<(), TenantError>;
    /// Removes every membership in a tenant.
    fn delete_memberships_in(&mut self, tenant: TenantId) -> Result<(), TenantError>;
    /// The session whose id has this SHA-256, ended or not.
    fn session(&mut self, id_hash: &[u8]) -> Result<Option<SessionRow>, TenantError>;
    fn insert_session(&mut self, row: &SessionRow) -> Result<(), TenantError>;
    /// Sets when a session was last seen and when it ends unless seen
    /// again.
    fn touch_session(
        &mut self,
        id_hash: &[u8],
        last_seen_at: i64,
        idle_expires_at: i64,
    ) -> Result<(), TenantError>;
    /// Removes one session, if it is there.
    fn delete_session(&mut self, id_hash: &[u8]) -> Result<(), TenantError>;
    /// Removes every session of a user, in every tenant and as an
    /// operator.
    fn delete_sessions_of_user(&mut self, user: UserId) -> Result<(), TenantError>;
    /// Removes every session in a tenant.
    fn delete_sessions_in(&mut self, tenant: TenantId) -> Result<(), TenantError>;
    /// Removes every session either of whose limits is at or before `at`.
    fn delete_sessions_ended(&mut self, at: i64) -> Result<(), TenantError>;
    /// The settings a tenant has set, as (name, value) by name. The table
    /// does not know tenants or names: the caller checks both.
    fn settings(&mut self, tenant: TenantId) -> Result<Vec<(String, String)>, TenantError>;
    /// Every tenant's settings, as (tenant, name, value), by the tenant's
    /// bytes then the name's. Like `settings`, it knows neither tenants
    /// nor names.
    fn all_settings(&mut self) -> Result<Vec<(TenantId, String, String)>, TenantError>;
    /// Sets one of a tenant's settings, over the value it had.
    fn put_setting(&mut self, tenant: TenantId, name: &str, value: &str)
    -> Result<(), TenantError>;
    /// Removes one of a tenant's settings, if it was set.
    fn delete_setting(&mut self, tenant: TenantId, name: &str) -> Result<(), TenantError>;
    /// Removes every setting of a tenant.
    fn delete_settings_in(&mut self, tenant: TenantId) -> Result<(), TenantError>;
    /// The limits an operator has set for a tenant (`tenant_limit`), as
    /// (name, value) by name. The table does not know the names: the
    /// caller reads them.
    fn limits(&mut self, tenant: TenantId) -> Result<Vec<(String, String)>, TenantError>;
    /// Every tenant's limits, as (tenant, name, value), by the tenant's
    /// bytes then the name's.
    fn all_limits(&mut self) -> Result<Vec<(TenantId, String, String)>, TenantError>;
    /// Sets one of a tenant's limits, over the value it had.
    fn put_limit(&mut self, tenant: TenantId, name: &str, value: &str) -> Result<(), TenantError>;
    /// Removes one of a tenant's limits, if it was set.
    fn delete_limit(&mut self, tenant: TenantId, name: &str) -> Result<(), TenantError>;
    /// Removes every limit of a tenant.
    fn delete_limits_in(&mut self, tenant: TenantId) -> Result<(), TenantError>;
    /// The times of the admin records of `action` with `status`, as
    /// stored.
    fn record_times(&mut self, action: Action, status: u16) -> Result<Vec<String>, TenantError>;
    /// The seq of the newest admin record of `action` with `status` that
    /// has a target.
    fn newest_with_target(
        &mut self,
        action: Action,
        status: u16,
    ) -> Result<Option<i64>, TenantError>;
    fn record(&mut self, entry: &Entry, now: OffsetDateTime) -> Result<(), AuditError>;
    fn count(&mut self, entry: &Entry, now: OffsetDateTime) -> Result<(), AuditError>;
    /// Adds `times` to a counted audit record in the minute of `now`.
    fn count_many(
        &mut self,
        entry: &Entry,
        now: OffsetDateTime,
        times: u64,
    ) -> Result<(), AuditError>;
    fn audit_lines(
        &mut self,
        after: i64,
        limit: Option<u32>,
        out: &mut dyn Write,
    ) -> Result<(), AuditError>;
    /// Makes a checkpoint of the admin log at `now`.
    fn checkpoint(
        &mut self,
        job: &crate::audit::tree::Job,
        now: OffsetDateTime,
    ) -> Result<crate::audit::tree::Outcome, AuditError>;
    /// The installation's id, if it has one yet.
    fn deployment(&mut self) -> Result<Option<[u8; 16]>, AuditError>;
    /// Stores `id` as the installation's id unless it has one; answers the
    /// id it has after.
    fn make_deployment(&mut self, id: [u8; 16]) -> Result<[u8; 16], AuditError>;
    /// The newest server checkpoint.
    fn newest_server_checkpoint(
        &mut self,
    ) -> Result<Option<crate::audit::server::StoredServer>, AuditError>;
    /// The server checkpoint numbered `n`, if there is one.
    fn server_checkpoint_at(
        &mut self,
        n: u64,
    ) -> Result<Option<crate::audit::server::StoredServer>, AuditError>;
    /// Every server checkpoint, by n.
    fn server_checkpoints(&mut self)
    -> Result<Vec<crate::audit::server::StoredServer>, AuditError>;
    /// The admin log's checkpoints that cover more than `after` records,
    /// by n.
    fn checkpoints(&mut self, after: u64) -> Result<Vec<crate::audit::tree::Stored>, AuditError>;
    /// The admin log's signing keys, by ordinal, without their seeds.
    fn checkpoint_keys(&mut self) -> Result<Vec<crate::audit::tree::PublicKey>, AuditError>;
    /// Stores a server checkpoint.
    fn add_server_checkpoint(
        &mut self,
        stored: &crate::audit::server::StoredServer,
    ) -> Result<(), AuditError>;
    /// The admin log's signer, made (with its `checkpoint_key` record at
    /// `now`) when the admin log's newest key is not one of `scheme`.
    fn server_signer(
        &mut self,
        scheme: crate::audit::checkpoint::SignatureScheme,
        now: OffsetDateTime,
    ) -> Result<crate::audit::checkpoint::Signer, AuditError>;
    fn commit(self: Box<Self>) -> Result<(), CommitError>;
}

/// Where each tenant's catalog and objects are made, opened and removed.
pub trait TenantSpace: Send + Sync {
    /// Makes a new tenant's catalog and objects, durably.
    fn make(&self, id: TenantId, key: Key, clock: Arc<dyn Clock>) -> Result<(), OpenError>;
    /// Opens a tenant's Store without start-up recovery. `recovery` is what
    /// the caller will run on it, or none for a process beside a server:
    /// the process that recovers is the one that writes the data, so its
    /// commits sync as a group. A tenant whose catalog is missing is
    /// refused: only [`TenantSpace::make`] makes one.
    fn open_unrecovered(
        &self,
        id: TenantId,
        key: Key,
        recovery: Option<crate::store::pending::Writers>,
        clock: Arc<dyn Clock>,
    ) -> Result<Store, OpenError>;
    /// Opens a tenant's Store; with `recover`, runs start-up recovery,
    /// which assumes the writers it names.
    #[cfg(test)]
    fn open(
        &self,
        id: TenantId,
        key: Key,
        recover: Option<crate::store::pending::Writers>,
        clock: Arc<dyn Clock>,
    ) -> Result<Store, OpenError> {
        let store = self.open_unrecovered(id, key, recover, clock)?;
        if let Some(writers) = recover {
            store.recover(writers)?;
        }
        Ok(store)
    }
    /// What the tenant's catalog looks like from outside, without opening
    /// it: equal stamps mean that no one wrote to it between them. None
    /// when that cannot be told.
    fn stamp(&self, _id: TenantId) -> Option<Stamp> {
        None
    }
    /// Every tenant that has a catalog or objects here, by id.
    fn present(&self) -> Result<Vec<TenantId>, TenantError>;
    /// Removes a tenant's catalog and objects.
    fn remove(&self, id: TenantId) -> Result<(), TenantError>;
    /// Which catalog key the tenant's catalog is under now, `old` or
    /// `new`; under neither is an error.
    fn catalog_under(&self, id: TenantId, old: &Key, new: &Key) -> Result<Under, TenantError>;
    /// Moves the tenant's catalog from the catalog key `old` to `new`.
    /// `wrapped` is the tenant key every data key was wrapped under before
    /// this: an implementation whose catalog another process can reach
    /// refuses the move while a version is under another one.
    fn reseal(&self, id: TenantId, old: &Key, new: &Key, wrapped: KeyId)
    -> Result<(), TenantError>;
}

/// A catalog file and its WAL as [`TenantSpace::stamp`] sees them: each
/// one's inode, length and times of change, None for one that is not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp(pub(crate) [Option<(u64, u64, i64, i64)>; 2]);

/// The key a tenant catalog is under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Under {
    Old,
    New,
}

/// Where each tenant's sealed objects are kept, as the configuration says.
#[derive(Debug, Clone, Default)]
pub(crate) enum ObjectPlace {
    /// Files in each tenant's directory.
    #[default]
    Local,
    /// An S3-compatible bucket, under each tenant's own name.
    #[cfg(feature = "s3")]
    S3(Arc<s3::S3>),
}

/// The registry and the tenants' space of one backend, as
/// `Tenants::with_backends` takes them.
pub(crate) type Backends = (Box<dyn Registry>, Box<dyn TenantSpace>);

/// Where the registry and each tenant's catalog are kept, as the
/// configuration says.
#[derive(Debug, Clone)]
pub(crate) enum Catalogs {
    /// SQLCipher files in the data directory.
    Local,
    /// A PostgreSQL database, connected, with this process's locks held.
    #[cfg(feature = "postgres")]
    Postgres(Arc<postgres::Database>),
}

impl Catalogs {
    /// Gives up the locks this process holds on the catalog database, as a
    /// server or a command that ends does, so that the next finds them free
    /// at once. The local catalog's locks are the data directory's files,
    /// which go with their holder. It waits on the database, so inside a
    /// runtime it is called from a blocking task.
    pub(crate) fn give_up_locks(&self) {
        match self {
            Catalogs::Local => {}
            #[cfg(feature = "postgres")]
            Catalogs::Postgres(database) => database.give_up_lock(),
        }
    }

    /// Who else may write while this process recovers: no one in a data
    /// directory, whose lock lets one process serve it, nor beside a
    /// command alone on a database, which holds every lock; other servers
    /// otherwise, since several serve one database.
    pub(crate) fn writers(&self) -> crate::store::pending::Writers {
        match self {
            Catalogs::Local => crate::store::pending::Writers::None,
            #[cfg(feature = "postgres")]
            Catalogs::Postgres(database) => match database.holds() {
                postgres::Holds::Alone => crate::store::pending::Writers::None,
                postgres::Holds::Serve | postgres::Holds::Beside => {
                    crate::store::pending::Writers::Maybe
                }
            },
        }
    }

    /// The database server reached and the role logged in as, for the
    /// start's log line; `None` for the local catalog.
    pub(crate) fn server(&self) -> Option<&str> {
        match self {
            Catalogs::Local => None,
            #[cfg(feature = "postgres")]
            Catalogs::Postgres(database) => Some(database.server()),
        }
    }

    /// Why the database server's PostgreSQL release is not supported, for
    /// the start's warning and `check`'s problem; `None` for a supported
    /// release and for the local catalog.
    pub(crate) fn server_problem(&self) -> Option<&str> {
        match self {
            Catalogs::Local => None,
            #[cfg(feature = "postgres")]
            Catalogs::Postgres(database) => database.unsupported(),
        }
    }
}

/// The object place `storage` names, reached and checked: for a bucket,
/// the secret key is read from its file, the client made, and the bucket's
/// versioning read, which also shows that the bucket can be reached. The
/// bucket's prefix is then bound to where the catalogs are: to the
/// database of `catalogs`, in its claim row, or else to the data
/// directory, in its claim file.
///
/// # Errors
///
/// A `StorageError` that says which setting or step failed.
pub(crate) fn objects_for(
    storage: &crate::config::Storage,
    #[cfg_attr(
        not(feature = "s3"),
        expect(
            unused_variables,
            reason = "only a bucket is bound to a data directory"
        )
    )]
    data_dir: &Path,
    #[cfg_attr(
        not(feature = "s3"),
        expect(
            unused_variables,
            reason = "only a bucket is bound to where the catalogs are"
        )
    )]
    catalogs: &Catalogs,
) -> Result<ObjectPlace, crate::config::StorageError> {
    match &storage.objects {
        crate::config::ObjectStore::Local => Ok(ObjectPlace::Local),
        #[cfg(feature = "s3")]
        crate::config::ObjectStore::S3(settings) => match catalogs {
            Catalogs::Local => s3::place(settings, storage.parquet.is_some(), data_dir),
            #[cfg(feature = "postgres")]
            Catalogs::Postgres(database) => s3::place_for(
                settings,
                storage.parquet.is_some(),
                &postgres::PgClaim(database.clone()),
            ),
        },
        #[cfg(not(feature = "s3"))]
        crate::config::ObjectStore::S3(_) => Err(crate::config::StorageError(
            "storage.objects is \"s3\", but this build has no S3 support (cargo feature s3)"
                .to_owned(),
        )),
    }
}

/// Where the catalogs `catalog` names are, reached before anything is
/// opened. The local catalog needs nothing more. For a PostgreSQL catalog
/// the secret files are read, the pool connects, the server, the role and
/// the schema's version are checked, and the locks of `sharing` are taken
/// on a connection kept for them: a server's, those of a command beside a
/// server, or those of a command alone.
///
/// The database waits on a runtime of its own, so inside a runtime this is
/// called from a blocking task (`tokio::task::spawn_blocking`).
///
/// # Errors
///
/// A `StorageError` for a PostgreSQL catalog: the step that refused it.
pub(crate) fn catalog_for(
    catalog: &crate::config::CatalogStore,
    #[cfg_attr(
        not(feature = "postgres"),
        expect(
            unused_variables,
            reason = "only a database has locks for each kind of work"
        )
    )]
    sharing: crate::datadir::Sharing,
) -> Result<Catalogs, crate::config::StorageError> {
    match catalog {
        crate::config::CatalogStore::Local => Ok(Catalogs::Local),
        #[cfg(feature = "postgres")]
        crate::config::CatalogStore::Postgres(settings) => {
            postgres::Database::connect_as(settings, postgres::Holds::from(sharing))
                .map(Catalogs::Postgres)
        }
        #[cfg(not(feature = "postgres"))]
        crate::config::CatalogStore::Postgres(_) => Err(crate::config::StorageError(
            "catalog.backend is \"postgres\", but this build has no PostgreSQL support (cargo \
             feature postgres)"
                .to_owned(),
        )),
    }
}

/// What opening a local catalog of an older schema does: the registry and
/// the commands choose it, and only the local backend reads it.
pub(crate) use crate::catalog::Upgrade;

/// The schema version a catalog that did not open was left at, when the
/// cause is that it is older than this build's and was opened to be read
/// as it is ([`Upgrade::Refuse`]).
pub(crate) fn older_schema(cause: &(dyn std::error::Error + 'static)) -> Option<i64> {
    match cause.downcast_ref() {
        Some(crate::catalog::CatalogError::Older { from, .. }) => Some(*from),
        _ => None,
    }
}

/// Whether a catalog did not open because its file is missing or empty, so
/// that nothing of it is left to read.
pub(crate) fn catalog_missing(cause: &(dyn std::error::Error + 'static)) -> bool {
    matches!(
        cause.downcast_ref(),
        Some(crate::catalog::CatalogError::Missing(_))
    )
}

/// `vcon-server migrate`: applies the migrations of the PostgreSQL catalog
/// `catalog` names, on a runtime of its own, and gives the line to print.
///
/// # Errors
///
/// A `StorageError` when the catalog is local, this build has no PostgreSQL
/// support, or the step that refused it says why.
pub(crate) fn migrate_for_command(
    catalog: &crate::config::CatalogStore,
) -> Result<serde_json::Value, crate::config::StorageError> {
    match catalog {
        crate::config::CatalogStore::Local => Err(crate::config::StorageError(
            "migrate is for a PostgreSQL catalog: catalog.backend is \"local\"".to_owned(),
        )),
        #[cfg(feature = "postgres")]
        crate::config::CatalogStore::Postgres(settings) => {
            let migrated = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| crate::config::StorageError(format!("the runtime cannot start: {e}")))?
                .block_on(postgres::migrate(settings))?;
            Ok(migrated.line())
        }
        #[cfg(not(feature = "postgres"))]
        crate::config::CatalogStore::Postgres(_) => Err(crate::config::StorageError(
            "catalog.backend is \"postgres\", but this build has no PostgreSQL support (cargo \
             feature postgres)"
                .to_owned(),
        )),
    }
}

#[cfg(test)]
mod kek_tests {
    use super::{TenantError, WrappedKek, kek_of};

    #[test]
    fn both_columns_make_the_kek() {
        assert_eq!(
            kek_of(Some("pkcs11:k".to_owned()), Some(vec![1, 6, 2])),
            Ok(Some(WrappedKek {
                wrap_ref: "pkcs11:k".to_owned(),
                blob: vec![1, 6, 2],
            })),
            "the reference and the blob"
        );
    }

    #[test]
    fn neither_column_is_the_file_key() {
        assert_eq!(kek_of(None, None), Ok(None), "under the master key file");
    }

    #[test]
    fn a_reference_without_a_blob_is_refused() {
        assert_eq!(
            kek_of(Some("pkcs11:k".to_owned()), None),
            Err(TenantError::Io),
            "half a KEK"
        );
    }

    #[test]
    fn a_blob_without_a_reference_is_refused() {
        assert_eq!(
            kek_of(None, Some(vec![1])),
            Err(TenantError::Io),
            "half a KEK"
        );
    }

    #[test]
    fn empty_columns_are_not_null_ones() {
        assert_eq!(
            kek_of(Some(String::new()), Some(Vec::new())),
            Ok(Some(WrappedKek {
                wrap_ref: String::new(),
                blob: Vec::new(),
            })),
            "an empty value is a value; its blob is checked where it is opened"
        );
    }
}

#[cfg(test)]
mod catalog_tests {
    use super::*;
    use crate::config::CatalogStore;

    use crate::datadir::Sharing;

    #[test]
    fn the_local_catalog_is_in_the_data_directory_for_every_kind_of_work() {
        for sharing in [Sharing::Serve, Sharing::Beside, Sharing::Alone] {
            let found = catalog_for(&CatalogStore::Local, sharing);
            assert!(
                matches!(found, Ok(Catalogs::Local)),
                "the SQLCipher files open as before, {sharing:?}: {found:?}"
            );
        }
    }

    #[tokio::test]
    async fn the_local_catalog_is_found_inside_a_runtime_without_a_blocking_task() {
        let found = catalog_for(&CatalogStore::Local, Sharing::Serve);
        assert!(
            matches!(found, Ok(Catalogs::Local)),
            "nothing connects, so nothing waits: {found:?}"
        );
    }

    #[test]
    fn local_objects_are_bound_to_nothing_whatever_the_catalogs() {
        let dir = tempfile::tempdir().expect("dir");
        let place = objects_for(
            &crate::config::Storage::default(),
            dir.path(),
            &Catalogs::Local,
        );
        assert!(
            matches!(place, Ok(ObjectPlace::Local)),
            "files in the data directory: {place:?}"
        );
        assert_eq!(
            std::fs::read_dir(dir.path()).expect("lists").count(),
            0,
            "and no claim is written for them"
        );
    }

    #[test]
    fn migrate_is_refused_with_a_local_catalog_and_says_why() {
        let crate::config::StorageError(message) =
            migrate_for_command(&CatalogStore::Local).expect_err("refused");
        assert!(
            message.contains("PostgreSQL catalog") && message.contains("\"local\""),
            "names the setting: {message}"
        );
    }

    /// Settings for a PostgreSQL catalog in `dir`, at a port of the
    /// loopback address nothing listens on.
    #[cfg(feature = "postgres")]
    fn unreachable(dir: &Path) -> crate::config::PostgresSettings {
        use std::os::unix::fs::PermissionsExt;
        let password = dir.join("pg.password");
        std::fs::write(&password, "p\n").expect("writes");
        std::fs::set_permissions(&password, std::fs::Permissions::from_mode(0o600)).expect("mode");
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .expect("binds")
            .local_addr()
            .expect("an address")
            .port();
        crate::config::PostgresSettings {
            hosts: vec!["127.0.0.1".to_owned()],
            port,
            dbname: "vcon".to_owned(),
            user: "vcon_app".to_owned(),
            ca_file: None,
            password_file: Some(password),
            client_cert_file: None,
            client_key_file: None,
            pool: 1,
            tls_profile: crate::tls::Profile::default(),
            connect_timeout: std::time::Duration::from_secs(1),
            statement_timeout: std::time::Duration::from_secs(1),
            lock_timeout: std::time::Duration::from_secs(1),
        }
    }

    /// A command runs outside any runtime; the database makes its own.
    #[cfg(feature = "postgres")]
    #[test]
    fn a_postgres_catalog_that_cannot_be_reached_is_refused_with_why() {
        let dir = tempfile::tempdir().expect("dir");
        let mut settings = unreachable(dir.path());
        settings.pool = 2;
        for sharing in [Sharing::Serve, Sharing::Beside, Sharing::Alone] {
            let crate::config::StorageError(message) =
                catalog_for(&CatalogStore::Postgres(Box::new(settings.clone())), sharing)
                    .expect_err("refused");
            assert!(
                message.starts_with("catalog.postgres: no server could be used: ")
                    && message.contains(&format!("127.0.0.1:{}", settings.port)),
                "names the key and the server, {sharing:?}: {message}"
            );
        }
    }

    /// One connection would hold the locks and leave none for a
    /// transaction.
    #[cfg(feature = "postgres")]
    #[test]
    fn a_postgres_catalog_with_a_pool_of_one_is_refused_before_it_connects() {
        let dir = tempfile::tempdir().expect("dir");
        let settings = unreachable(dir.path());
        let crate::config::StorageError(message) =
            catalog_for(&CatalogStore::Postgres(Box::new(settings)), Sharing::Serve)
                .expect_err("refused");
        assert!(
            message.contains("catalog.postgres.pool") && !message.contains("no server"),
            "names the setting, and no server was tried: {message}"
        );
    }

    #[cfg(not(feature = "postgres"))]
    #[test]
    fn a_build_without_postgres_refuses_migrate_by_its_feature() {
        let dir = tempfile::tempdir().expect("dir");
        let settings = crate::config::PostgresSettings {
            hosts: vec!["db1.example.com".to_owned()],
            port: 5432,
            dbname: "vcon".to_owned(),
            user: "vcon_migrate".to_owned(),
            ca_file: None,
            password_file: Some(dir.path().join("pg.password")),
            client_cert_file: None,
            client_key_file: None,
            pool: 1,
            tls_profile: crate::tls::Profile::default(),
            connect_timeout: std::time::Duration::from_secs(1),
            statement_timeout: std::time::Duration::from_secs(1),
            lock_timeout: std::time::Duration::from_secs(1),
        };
        let crate::config::StorageError(message) =
            migrate_for_command(&CatalogStore::Postgres(Box::new(settings))).expect_err("refused");
        assert!(
            message.contains("cargo feature postgres"),
            "names the feature: {message}"
        );
    }

    #[cfg(not(feature = "postgres"))]
    #[test]
    fn a_build_without_postgres_refuses_a_postgres_catalog_by_its_feature() {
        let settings = crate::config::PostgresSettings {
            hosts: vec!["db1.example.com".to_owned()],
            port: 5432,
            dbname: "vcon".to_owned(),
            user: "vcon_app".to_owned(),
            ca_file: None,
            password_file: Some("/etc/vcon-server/pg.password".into()),
            client_cert_file: None,
            client_key_file: None,
            pool: 1,
            tls_profile: crate::tls::Profile::default(),
            connect_timeout: std::time::Duration::from_secs(1),
            statement_timeout: std::time::Duration::from_secs(1),
            lock_timeout: std::time::Duration::from_secs(1),
        };
        let crate::config::StorageError(message) =
            catalog_for(&CatalogStore::Postgres(Box::new(settings)), Sharing::Serve)
                .expect_err("refused");
        assert!(
            message.contains("catalog.backend") && message.contains("cargo feature postgres"),
            "names the setting and the feature: {message}"
        );
    }
}
