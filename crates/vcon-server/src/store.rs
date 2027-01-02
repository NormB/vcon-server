// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! One tenant's vCons: a sealed object per kept version and a catalog row
//! for it. The catalog is the truth: a version exists once its row is
//! committed, and an object with no row is garbage. Every rule is here;
//! the catalog and the objects are reached through the backend traits.

#[cfg(test)]
pub(crate) use group_tests::{allocated_bytes, peak_of};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(test)]
use crate::backend::local::LocalConn;

use uuid::Uuid;
use vcon::read::Inspection;

use crate::audit::chain::{Detail, Signer};
use crate::audit::{self, Action, Actor, Entry};
use crate::backend::local::{Durability, LocalCatalog, LocalObjects};
use crate::backend::{
    Catalog, CatalogTx, CommitError, Looked, NewVersion, ObjectError, Objects, Packed, Packs,
    UsageChange,
};
use crate::catalog;
use crate::clock::{Clock, nanos};
use crate::envelope::{self, Context, Key};
use crate::fs::Fs;
use crate::holds::{self, By};
use crate::ids::{KeyId, TenantId, VersionId};
use crate::limits::{Over, OverQuota, Quota, Usage, fits};
use crate::retention::Retention;
use crate::reveal::Part;
use pending::Writers;

mod backup;
pub(crate) mod between;
#[cfg(test)]
mod clock_reading_tests;
mod compact;
mod consent;
#[cfg(test)]
mod consent_tests;
mod erase;
#[cfg(test)]
mod erase_tests;
mod examine;
mod expire;
#[cfg(test)]
mod expire_tests;
mod export;
mod group;
#[allow(unsafe_code, reason = "an allocator that counts is an unsafe trait")]
#[cfg(test)]
mod group_tests;
mod legal;
mod list;
pub(crate) mod manifest;
#[cfg(test)]
mod manifest_grace_tests;
#[cfg(test)]
mod object_places_tests;
#[cfg(test)]
mod pack_pending_tests;
pub(crate) mod packed;
pub(crate) mod packer;
#[cfg(test)]
mod parts_tests;
pub(crate) mod pending;
mod person;
#[cfg(test)]
mod person_tests;
mod purge;
#[cfg(test)]
mod read_race_tests;
mod rekey;
mod rewrite;
mod sealing;
mod search;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod statement_tests;
#[cfg(test)]
mod stop_measure_tests;
#[cfg(test)]
mod stop_within_tests;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod wal_checkpoint_tests;
#[cfg(test)]
mod window_tests;
#[cfg(test)]
mod wrap_reserve_tests;

pub use backup::{BackupError, Copied, TRIES};
pub use erase::{EraseError, Erasure, Look, PartyAt, Shared};
pub use examine::{Examination, ExamineError};
pub use expire::{ExpireReport, Live};
pub use export::KeptVersion;
pub use legal::{Legal, VersionInfo};
pub(crate) use list::time_bound;
pub use list::{Cursor, ListQuery, Listed, Listing};
pub use person::{Bounds, LeftOut, Place, Standing, Walked};
pub use purge::{Kept, PurgeReport, due};
pub(crate) use sealing::SendError;
pub use search::{Found, Hit, Stopped};
pub(crate) use search::{frame_most, hit_most, hits_within};

/// Who is calling, for the audit record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caller {
    pub key: KeyId,
}

/// What `create` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Created {
    /// Stored as a new vCon.
    New(VersionId),
    /// The same bytes were already current; nothing was written.
    Same(VersionId),
}

/// Asks for the room for a stored body of so many bytes, once its vCon is
/// found and before its object is read, and says whether there is some. A
/// read that starts again asks again, in place of what it asked before.
pub(crate) type Room<'a> = &'a (dyn Fn(usize) -> bool + 'a);

/// A read that is not held to any room: a command's, or a test's.
const ANY_ROOM: Room<'static> = &|_| true;

/// A version as `get` returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub version: VersionId,
    pub form: vcon::Form,
    /// Whether the body is gzipped, as it arrived.
    pub gzip: bool,
    /// The body exactly as it arrived.
    pub body: Vec<u8>,
}

/// What a tenant's Store keeps, as removal checks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    /// Versions kept, hidden ones included.
    pub versions: u64,
    /// Uuids under a legal hold.
    pub held: u64,
}

/// Why a Store call was refused or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    Conflict,
    Gone,
    NotFound,
    NotDeleted,
    PreconditionFailed,
    Immutable,
    /// A list's cursor is not one this tenant's key sealed: the key was
    /// rotated since, or the text was changed.
    BadCursor,
    /// The tenant key is at its wrap limit and must be rotated.
    LimitReached,
    /// A row's object file is missing or does not open.
    Damaged,
    /// The audit record could not be written, so nothing was done.
    AuditFailed,
    /// The tenant's catalog was held by other work for as long as the
    /// request may wait (holds.rs): nothing was done.
    Busy,
    /// There is no room for the vCon (`Room`): its object was not read.
    NoRoom,
    /// The tenant's objects directory takes no more files, though the disk
    /// has room (an ext4 directory's index is full); nothing was kept.
    DirectoryFull,
    Io,
    /// The write would pass the tenant's storage quota; nothing was kept.
    OverQuota(crate::limits::OverQuota),
}

/// Why a tenant's Store did not open: kept apart so a key that does not
/// open its catalog is never confused with files this process may not use.
#[derive(Debug)]
pub enum OpenError {
    /// The catalog does not open under the tenant's catalog key.
    WrongKey,
    /// This process may not use `path`, a file or directory the Store
    /// needs; `error` is the system's.
    Access {
        path: PathBuf,
        error: std::io::Error,
    },
    /// The catalog's schema version is not one this build knows, such as
    /// one a newer build upgraded it to.
    UnknownSchema(i64),
    /// The catalog did not open for another reason, held as the error
    /// that says it.
    Catalog(Box<dyn std::error::Error + Send + Sync>),
    /// Anything else.
    Store(StoreError),
}

/// What a catalog at schema version `version`, which this build does not
/// know, is refused with: the catalog's own text, for `check` and `serve`.
pub(crate) fn schema_refusal(version: i64) -> String {
    catalog::CatalogError::UnknownSchema(version).to_string()
}

impl From<OpenError> for StoreError {
    /// How the Store's callers see a Store that did not open.
    fn from(_: OpenError) -> StoreError {
        StoreError::Io
    }
}

impl From<StoreError> for OpenError {
    fn from(e: StoreError) -> OpenError {
        OpenError::Store(e)
    }
}

impl From<catalog::CatalogError> for OpenError {
    fn from(e: catalog::CatalogError) -> OpenError {
        match e {
            catalog::CatalogError::WrongKey => OpenError::WrongKey,
            catalog::CatalogError::Access { path, error } => OpenError::Access { path, error },
            catalog::CatalogError::UnknownSchema(version) => OpenError::UnknownSchema(version),
            // The cause goes with it: `check` and `serve` print it.
            other => OpenError::Catalog(Box::new(other)),
        }
    }
}

/// A catalog transaction.
type Tx<'a> = Box<dyn CatalogTx + 'a>;

/// What a create finds of a uuid that is taken: the current version, which
/// holds the bytes it was given, or its refusal: the status and version to
/// record, and the error.
type Taken = Result<VersionId, (u16, Option<VersionId>, StoreError)>;

/// A log's newest checkpoint (n and the SHA-256 of its payload), and the
/// hash of its checkpoint at a given n, if it has one.
pub type NewestAndAt = (
    Option<(u64, audit::chain::Hash)>,
    Option<audit::chain::Hash>,
);

/// One tenant's vCons.
/// The wraps a store reserves for its tenant key at a time: one synced
/// commit adds this many to the key's count (`key_use`) before the first
/// of them is made, and the writes after it take theirs from the reserve
/// with no commit of the count. A restart or a crash leaves at most this
/// many less one counted and never made; none is ever made uncounted.
pub(crate) const WRAP_RESERVE: u64 = 64;

pub struct Store {
    tenant: TenantId,
    tenant_key: Key,
    catalog: Box<dyn Catalog>,
    objects: Arc<dyn Objects>,
    /// The pack files of packed versions; None where the storage keeps
    /// none.
    packs: Option<Arc<dyn Packs>>,
    /// The footers of the pack files read.
    footers: packed::Footers,
    /// The filesystem a backup is written to.
    fs: Arc<dyn Fs>,
    clock: Arc<dyn Clock>,
    /// The reads waiting to record themselves, committed together.
    group: group::Group,
    /// The wraps of the tenant key reserved by a synced commit and not
    /// yet taken (WRAP_RESERVE), and the key they are of.
    reserve: Mutex<Option<(KeyId, u64)>>,
    /// A place of the audit log before which every counted record is
    /// closed (`look_for_open_counts`).
    open_counts_from: AtomicU64,
    /// Whether a checkpoint after a purge is owed: one that a reader or a
    /// stop cut short, which the next purge makes.
    checkpoint: purge::Owed,
    /// How long the checkpoint after a purge waits for a reader to let the
    /// WAL go: [`purge::CHECKPOINT_PATIENCE`], shorter in tests.
    checkpoint_patience: std::time::Duration,
    /// The local objects directory, for tests that look at its files.
    #[cfg(test)]
    objects_dir: PathBuf,
    #[cfg(test)]
    hooks: tests::Hooks,
}

impl Store {
    /// Opens the tenant's local catalog under its catalog key, making it
    /// if new, then runs start-up recovery.
    pub fn open(
        dir: &Path,
        tenant: TenantId,
        tenant_key: Key,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
    ) -> Result<Store, OpenError> {
        // Every process that runs recovery holds the catalog alone: a
        // server or a command that runs alone (datadir.rs).
        let store = Store::open_as(
            dir,
            tenant,
            tenant_key,
            fs,
            clock,
            Durability::Group,
            catalog::Upgrade::Migrate,
        )?;
        store.recover(Writers::None)?;
        Ok(store)
    }

    /// Opens the store as a command running beside a server does: without
    /// start-up recovery, which would take the server's writes in progress
    /// for a crash's leftovers, and syncing what it reads (Durability).
    pub fn open_beside(
        dir: &Path,
        tenant: TenantId,
        tenant_key: Key,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
    ) -> Result<Store, OpenError> {
        Store::open_as(
            dir,
            tenant,
            tenant_key,
            fs,
            clock,
            Durability::Beside,
            catalog::Upgrade::Migrate,
        )
    }

    /// Opens the store without start-up recovery, its catalog made durable
    /// as `durability` says, and migrated or refused as `upgrade` says when
    /// its schema is older.
    pub(crate) fn open_as(
        dir: &Path,
        tenant: TenantId,
        tenant_key: Key,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
        durability: Durability,
        upgrade: catalog::Upgrade,
    ) -> Result<Store, OpenError> {
        let catalog_key = envelope::catalog_key(&tenant_key).map_err(|_| StoreError::Io)?;
        let catalog = LocalCatalog::open_as(
            &dir.join("catalog.sqlite"),
            catalog_key,
            &*fs,
            durability,
            crate::audit::Log::Tenant(tenant),
            upgrade,
        )?;
        let objects = dir.join("objects");
        fs.create_dir_all(&objects).map_err(|_| StoreError::Io)?;
        // Each version is written into objects/, so it must be writable too.
        catalog::may_use(&objects, libc::W_OK | libc::X_OK)?;
        // A new directory survives a crash only once the directory that
        // holds it is synced; without this a crash could take the objects
        // directory, synced files and all, while the catalog keeps its rows.
        fs.sync_dir(dir).map_err(|_| StoreError::Io)?;
        #[cfg_attr(
            not(test),
            allow(unused_mut, reason = "only tests set the objects directory after")
        )]
        let mut store = Store::with_backends(
            tenant,
            tenant_key,
            Box::new(catalog),
            Arc::new(LocalObjects::new(objects.clone(), fs.clone())),
            None,
            fs,
            clock,
        );
        #[cfg(test)]
        {
            store.objects_dir = objects;
        }
        Ok(store)
    }

    /// A Store over the given catalog, objects and pack files; with
    /// `recover`, start-up recovery runs, assuming the writers it names.
    #[cfg(feature = "s3")]
    #[expect(
        clippy::too_many_arguments,
        reason = "each backend is its own argument"
    )]
    pub(crate) fn open_on(
        tenant: TenantId,
        tenant_key: Key,
        catalog: Box<dyn Catalog>,
        objects: Arc<dyn Objects>,
        packs: Option<Arc<dyn Packs>>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
        recover: Option<Writers>,
    ) -> Result<Store, OpenError> {
        let store = Store::with_backends(tenant, tenant_key, catalog, objects, packs, fs, clock);
        if let Some(writers) = recover {
            // Writers::None for a process that holds the catalog alone
            // (the data directory's lock, or a command alone on a
            // database); Writers::Maybe for a server among several.
            store.recover(writers)?;
        }
        Ok(store)
    }

    /// A Store over the given catalog, objects and pack files, opened as
    /// `open_beside` opens one: without start-up recovery.
    pub(crate) fn with_backends(
        tenant: TenantId,
        tenant_key: Key,
        catalog: Box<dyn Catalog>,
        objects: Arc<dyn Objects>,
        packs: Option<Arc<dyn Packs>>,
        fs: Arc<dyn Fs>,
        clock: Arc<dyn Clock>,
    ) -> Store {
        Store {
            tenant,
            tenant_key,
            catalog,
            objects,
            packs,
            footers: packed::Footers::new(packed::FOOTERS),
            fs,
            clock,
            group: group::Group::default(),
            reserve: Mutex::new(None),
            open_counts_from: AtomicU64::new(0),
            checkpoint: purge::Owed::default(),
            checkpoint_patience: purge::CHECKPOINT_PATIENCE,
            #[cfg(test)]
            objects_dir: PathBuf::new(),
            #[cfg(test)]
            hooks: tests::Hooks::default(),
        }
    }

    /// The catalog's clock in `tx` ([`CatalogTx::clock_now`]), `host`
    /// being this process's.
    fn catalog_now(&self, tx: &mut dyn CatalogTx, host: i64) -> Result<i64, StoreError> {
        let now = tx.clock_now(host)?;
        #[cfg(test)]
        let now = {
            let mut steps = self.hooks.clock_steps.lock().expect("hook");
            if steps.is_empty() {
                now
            } else {
                now + steps.remove(0)
            }
        };
        Ok(now)
    }

    /// The time in `tx` by the catalog's clock: what the transaction
    /// writes as a time, and judges a time another server wrote by. On a
    /// database it is the database's clock, so the host clocks of the
    /// servers on it do not matter; on a data directory, this process's.
    pub(crate) fn now_in(&self, tx: &mut dyn CatalogTx) -> Result<i64, StoreError> {
        self.catalog_now(tx, nanos(self.clock.now()))
    }

    /// Start-up recovery: the catalog recovers itself, and temporary
    /// objects, objects with no row and pack files with no row are
    /// removed, unless a write is under way for them (store/pending.rs),
    /// and how many is logged. A name that is not a version id, with or
    /// without `.tmp`, or not a pack file's, is not ours and is left alone.
    ///
    /// The order is what keeps a write under way safe. A pending row no
    /// write can still be under way for is deleted first, so that write's
    /// last transaction refuses to add its row. The objects and the pack
    /// files are listed next, and the rows read after: a write adds its
    /// pending row before it puts its object or its file, so every one
    /// listed has its pending row or its own row in that read.
    pub(crate) fn recover(&self, writers: Writers) -> Result<(), StoreError> {
        let _job = holds::working(By::Recovery);
        self.catalog.recover()?;
        let host = nanos(self.clock.now());
        let now = {
            let mut tx = self.catalog.immediate()?;
            let now = self.catalog_now(tx.as_mut(), host)?;
            for (version, started_at) in tx.pending()? {
                if !pending::under_way(writers, started_at, now) {
                    tx.drop_pending(version)?;
                }
            }
            for (file, started_at) in tx.pending_files()? {
                if !pending::under_way(writers, started_at, now) {
                    tx.drop_pending_file(file)?;
                }
            }
            commit(tx)?;
            now
        };
        let names = self.objects.list().map_err(io)?;
        let pack_names = match &self.packs {
            Some(packs) => packs.list().map_err(io)?,
            None => Vec::new(),
        };
        // The objects no row is known to name yet, and the temporary names.
        let mut leftovers = std::collections::HashSet::new();
        let mut temporary = Vec::new();
        for name in names {
            match name.strip_suffix(".tmp") {
                Some(id) => temporary.extend(VersionId::parse(id)),
                None => leftovers.extend(VersionId::parse(&name)),
            }
        }
        // Nothing is removed on what a read saw until it is durable.
        let (files, writing, putting) = self.read(|tx| {
            let files: std::collections::HashSet<_> = tx.pack_files()?.into_iter().collect();
            let writing: std::collections::HashSet<VersionId> = tx
                .pending()?
                .into_iter()
                .filter(|(_, started_at)| pending::under_way(writers, *started_at, now))
                .map(|(version, _)| version)
                .collect();
            let putting: std::collections::HashSet<crate::ids::FileId> = tx
                .pending_files()?
                .into_iter()
                .filter(|(_, started_at)| pending::under_way(writers, *started_at, now))
                .map(|(file, _)| file)
                .collect();
            Ok((files, writing, putting))
        })?;
        // The version rows after the pending ones, a part at a time so the
        // tenant's requests go on: a listed object whose write was not
        // pending had its row, or no write, before the first part is read.
        let mut after = None;
        while !leftovers.is_empty() {
            let part = self.read(|tx| tx.places_part(after))?;
            for (version, place) in &part.rows {
                if names_its_object(place) {
                    leftovers.remove(version);
                }
            }
            after = part.next;
            if after.is_none() {
                break;
            }
        }
        #[cfg(test)]
        {
            let hook = self.hooks.after_snapshot.lock().expect("hook").take();
            if let Some(hook) = hook {
                hook(self);
            }
        }
        let mut removed: u64 = 0;
        let listed = leftovers
            .into_iter()
            .map(|version| (version, false))
            .chain(temporary.into_iter().map(|version| (version, true)));
        for (version, temporary) in listed {
            if !pending::leftover(false, temporary, writing.contains(&version)) {
                continue;
            }
            let name = if temporary {
                format!("{version}.tmp")
            } else {
                version.to_string()
            };
            match self.objects.remove_name(&name) {
                Ok(()) => removed += 1,
                // Its write or a purge removed it since the listing.
                Err(ObjectError::Missing) => {}
                Err(e) => return Err(io(e)),
            }
        }
        if let Some(packs) = &self.packs {
            let mut unnamed: u64 = 0;
            // A file a rewrite wrote but did not record is removed below; a
            // purge whose file side was cut off is finished after.
            for name in pack_names {
                let Some((_, file)) = packed::parse_name(&name) else {
                    continue;
                };
                if pending::leftover(files.contains(&file), false, putting.contains(&file)) {
                    packs.remove(&name).map_err(io)?;
                    unnamed += 1;
                }
            }
            if unnamed > 0 {
                tracing::info!(
                    removed = unnamed,
                    "start-up recovery removed pack files that no catalog row names"
                );
            }
        }
        self.finish_purges()?;
        self.publish()?;
        if removed > 0 {
            self.objects.sync().map_err(io)?;
            // A count only, as the purge sweep logs, never a tenant or a
            // name.
            tracing::info!(
                removed,
                "start-up recovery removed objects that no catalog row names"
            );
        }
        Ok(())
    }

    /// Stores a new vCon. The uuid's state is checked before anything is
    /// sealed, the body is written in the order below, and the
    /// commit checks the state again, so of two racing writers one wins
    /// and the other's object is removed. The other is answered as if it
    /// had come after: Same for the bytes now current, else a conflict.
    pub fn create(
        &self,
        who: &Caller,
        found: &Inspection,
        body: &[u8],
    ) -> Result<Created, StoreError> {
        self.create_within(who, found, body, Quota::default())
    }

    /// Stores a new vCon as [`Store::create`] does, within `quota`. The
    /// quota is checked before the object is written, which refuses most
    /// writes past it at no cost, and again in the transaction that adds
    /// the row, under the tenant's write lock: that second check is the
    /// one that holds when writes race, and a write it refuses has its
    /// object removed. The bytes already current answer Same before
    /// either check, since they write nothing.
    pub fn create_within(
        &self,
        who: &Caller,
        found: &Inspection,
        body: &[u8],
        quota: Quota,
    ) -> Result<Created, StoreError> {
        self.create_signed(who, found, None, body, quota)
    }

    /// Stores a new vCon as [`Store::create_within`] does, and when it
    /// accepts it (a 201, or a 200 for the bytes already current) the
    /// audit record of the store states `signer`, the signer the signed
    /// vCon claims. A refused store states none.
    pub fn create_signed(
        &self,
        who: &Caller,
        found: &Inspection,
        signer: Option<&Signer>,
        body: &[u8],
        quota: Quota,
    ) -> Result<Created, StoreError> {
        let size = u64::try_from(body.len()).map_err(io)?;
        let uuid = found.uuid;
        let entry = |status, version| Entry {
            actor: Actor::Key(who.key),
            action: Action::Create,
            target: Some(uuid.to_string()),
            version,
            status,
        };
        // What a uuid that is taken answers: its current version when it
        // holds these bytes, else the refusal. None when it is free. Asked
        // before the write and again at its commit.
        let taken = |tx: &mut Tx| -> Result<Option<Taken>, StoreError> {
            Ok(match state(tx, uuid)? {
                State::Absent => None,
                State::Gone => Some(Err((410, None, StoreError::Gone))),
                State::Live(current) => Some(match self.read_version(tx, uuid, current) {
                    Ok(stored) if stored == body => Ok(current),
                    Ok(_) => Err((409, None, StoreError::Conflict)),
                    Err(StoreError::Damaged) => Err((500, Some(current), StoreError::Damaged)),
                    Err(e) => return Err(e),
                }),
            })
        };
        let key_id = self.tenant_key.id();
        let version = VersionId::generate();
        {
            let mut tx = self.catalog.immediate()?;
            let next = match taken(&mut tx)? {
                Some(Ok(current)) => {
                    self.record_with(&mut tx, &entry(200, Some(current)), signed(signer))?;
                    commit(tx)?;
                    return Ok(Created::Same(current));
                }
                Some(Err(refused)) => Err(refused),
                // The wrap is counted before it is made, so every wrap is
                // counted once whether this write wins or loses. The
                // pending row marks the object as a write under way until
                // its row is added (store/pending.rs).
                // The quota is checked first, so a write it refuses takes
                // no wrap.
                None => match over_quota(&mut tx, quota, size, 1)? {
                    Some(over) => Err((507, None, StoreError::OverQuota(over))),
                    None => match self.wrap(&mut tx, key_id)? {
                        None => Err((503, None, StoreError::LimitReached)),
                        Some(taken) => {
                            tx.add_pending(version, nanos(self.clock.now()))?;
                            Ok(taken)
                        }
                    },
                },
            };
            let wrap = match next {
                Ok(wrap) => wrap,
                Err((status, version, error)) => {
                    self.record(&mut tx, &entry(status, version))?;
                    commit(tx)?;
                    return Err(error);
                }
            };
            self.begin_write(tx, key_id, wrap)?;
        }
        self.begun();

        let wrapped = self.write_version(uuid, version, body)?;
        self.pause();

        let unknown = std::cell::Cell::new(false);
        let committed = (|| {
            let mut tx = self.catalog.immediate()?;
            let mine = tx.drop_pending(version)?;
            // Another create of the uuid committed since the first look: its
            // bytes are compared as that look does.
            match taken(&mut tx)? {
                None => {}
                Some(Ok(current)) => {
                    self.record_with(&mut tx, &entry(200, Some(current)), signed(signer))?;
                    commit(tx)?;
                    return Ok(Created::Same(current));
                }
                Some(Err((status, version, error))) => {
                    self.record(&mut tx, &entry(status, version))?;
                    commit(tx)?;
                    return Err(error);
                }
            }
            if !mine {
                // Recovery took the write for a leftover and removed its
                // object: a row now would name nothing.
                self.record(&mut tx, &entry(500, None))?;
                commit(tx)?;
                return Err(StoreError::Io);
            }
            if let Some(over) = over_quota(&mut tx, quota, size, 1)? {
                self.record(&mut tx, &entry(507, None))?;
                commit(tx)?;
                return Err(StoreError::OverQuota(over));
            }
            // The version's time, and the uuid's first: the list keeps
            // its place by it through replace, delete and restore.
            let stored_at = self.now_in(tx.as_mut())?;
            // The version's row and its size on the counter are one
            // statement where a statement is a round trip.
            tx.insert_counted_version(
                &NewVersion {
                    version,
                    uuid,
                    form: form_name(found.form),
                    gzip: found.gzip,
                    size: i64::try_from(body.len()).map_err(io)?,
                    stored_at,
                    key: key_id,
                    wrapped: &wrapped,
                },
                added(size, 1)?,
            )?;
            tx.insert_vcon(uuid, version, stored_at)?;
            self.record_with(&mut tx, &entry(201, Some(version)), signed(signer))?;
            kept(tx.commit(), &unknown)?;
            Ok(Created::New(version))
        })();
        let stored = matches!(committed, Ok(Created::New(_)));
        self.drop_unless_kept(!stored, unknown.get(), version);
        #[cfg(test)]
        if stored {
            self.forced_pack();
        }
        committed
    }

    /// Reads the current version of `uuid`. The body is decrypted whole,
    /// then one transaction checks that the version is still current and
    /// commits the audit record; only then is the body returned. If the
    /// version changed meanwhile, the read starts again.
    pub fn get(&self, who: &Caller, uuid: Uuid) -> Result<Stored, StoreError> {
        self.read_as(who, uuid, Action::Read, None, ANY_ROOM)
    }

    /// Reads the current version of `uuid` as [`Store::get`] does, for a
    /// caller about to show `part` of it: the same answer, recorded under
    /// the reveal action of that part.
    pub fn reveal(&self, who: &Caller, uuid: Uuid, part: Part) -> Result<Stored, StoreError> {
        self.read_as(who, uuid, Action::Reveal(part), None, ANY_ROOM)
    }

    /// Reads the current version of `uuid` as [`Store::get`] does, for a
    /// caller that answers its masked view: the same body, recorded as
    /// `read_masked`.
    pub fn read_masked(&self, who: &Caller, uuid: Uuid) -> Result<Stored, StoreError> {
        self.read_as(who, uuid, Action::ReadMasked, None, ANY_ROOM)
    }

    /// The read behind `get`, `reveal` and `read_masked`: every outcome is
    /// recorded as `action`, with `purpose`, the one the caller named, when
    /// there is one. A vCon that has no `room` is NoRoom, recorded as 503;
    /// one that is not there is not found, whatever room there is.
    pub(crate) fn read_as(
        &self,
        who: &Caller,
        uuid: Uuid,
        action: Action,
        purpose: Option<&str>,
        room: Room<'_>,
    ) -> Result<Stored, StoreError> {
        loop {
            // The first step only reads, and takes no write lock (on
            // PostgreSQL, no lock on the tenant): the last step checks
            // again under the lock, and records the read or its refusal.
            let found = self.read(|tx| {
                Ok(match state(tx, uuid)? {
                    State::Live(version) => {
                        #[cfg(test)]
                        {
                            let hook = self.hooks.in_first_step.lock().expect("hook").clone();
                            if let Some(hook) = hook {
                                hook();
                            }
                        }
                        Some((version, version_row(tx, version)))
                    }
                    State::Gone | State::Absent => None,
                })
            })?;
            let (version, opened, place) = match found {
                Some((version, row)) => {
                    let place = row.as_ref().ok().and_then(|r| r.place.clone());
                    #[cfg(test)]
                    {
                        let hook = self.hooks.before_read.lock().expect("hook").take();
                        if let Some(hook) = hook {
                            hook();
                        }
                    }
                    let opened = row.and_then(|row| {
                        if !room(row.size) {
                            return Err(StoreError::NoRoom);
                        }
                        let body = self.open_version(uuid, version, &row)?;
                        Ok(Stored {
                            version,
                            form: row.form,
                            gzip: row.gzip,
                            body,
                        })
                    });
                    (Some(version), Some(opened), place)
                }
                None => (None, None, None),
            };
            self.pause();
            #[cfg(test)]
            {
                let hook = self.hooks.before_confirm.lock().expect("hook").clone();
                if let Some(hook) = hook {
                    hook();
                }
            }
            let read = group::Confirm {
                key: who.key,
                action,
                uuid,
                version,
                status: match &opened {
                    Some(Ok(_)) => 200,
                    Some(Err(StoreError::NoRoom)) => 503,
                    _ => 500,
                },
                place,
                purpose: purpose.map(str::to_owned),
            };
            match self.group.confirm(self, read)? {
                // The last step answers only a read that read a version, so
                // `opened` holds that version's outcome; without one (no
                // such step answers so) the read would start again.
                group::Confirmed::Answer => match opened {
                    Some(opened) => return opened,
                    None => continue,
                },
                group::Confirmed::Again => continue,
                group::Confirmed::Refused(error) => return Err(error),
            }
        }
    }

    /// Replaces the current version of `found.uuid`, if it is `if_match`
    /// and neither signed nor encrypted. The caller has checked that the
    /// body's uuid is the one asked for. The old version is hidden, and
    /// kept for legal reads until it is purged. As in `create`, the state
    /// is checked before sealing and again at the commit, so of two racing
    /// replaces one wins and the other's object is removed.
    pub fn replace(
        &self,
        who: &Caller,
        if_match: VersionId,
        found: &Inspection,
        body: &[u8],
    ) -> Result<VersionId, StoreError> {
        self.replace_within(who, if_match, found, body, Quota::default())
    }

    /// Replaces as [`Store::replace`] does, within `quota`, checked as
    /// [`Store::create_within`] checks it. The old version is kept, so a
    /// replace adds its whole body, however small.
    pub fn replace_within(
        &self,
        who: &Caller,
        if_match: VersionId,
        found: &Inspection,
        body: &[u8],
        quota: Quota,
    ) -> Result<VersionId, StoreError> {
        self.replace_signed(who, if_match, found, None, body, quota)
    }

    /// Replaces as [`Store::replace_within`] does, and when it accepts the
    /// new version the audit record states `signer`, as
    /// [`Store::create_signed`] does for a store.
    pub fn replace_signed(
        &self,
        who: &Caller,
        if_match: VersionId,
        found: &Inspection,
        signer: Option<&Signer>,
        body: &[u8],
        quota: Quota,
    ) -> Result<VersionId, StoreError> {
        self.replace_by(Actor::Key(who.key), if_match, found, signer, body, quota)
    }

    /// Replaces as [`Store::replace_signed`] does, with the audit records
    /// naming `actor`: a command run on the host replaces as
    /// [`Actor::Cli`].
    pub(crate) fn replace_by(
        &self,
        actor: Actor,
        if_match: VersionId,
        found: &Inspection,
        signer: Option<&Signer>,
        body: &[u8],
        quota: Quota,
    ) -> Result<VersionId, StoreError> {
        let size = u64::try_from(body.len()).map_err(io)?;
        let uuid = found.uuid;
        let entry = |status, version| Entry {
            actor,
            action: Action::Replace,
            target: Some(uuid.to_string()),
            version,
            status,
        };
        let key_id = self.tenant_key.id();
        let version = VersionId::generate();
        // Why the state does not allow this replace, if it does not.
        let refusal = |tx: &mut Tx| -> Result<Option<(u16, StoreError)>, StoreError> {
            Ok(match state(tx, uuid)? {
                State::Absent => Some((404, StoreError::NotFound)),
                State::Gone => Some((410, StoreError::Gone)),
                State::Live(current) if version_row(tx, current)?.form != vcon::Form::Unsigned => {
                    Some((409, StoreError::Immutable))
                }
                State::Live(current) if current != if_match => {
                    Some((412, StoreError::PreconditionFailed))
                }
                State::Live(_) => None,
            })
        };
        {
            let mut tx = self.catalog.immediate()?;
            // The quota is checked before the wrap, so a replace it refuses
            // takes no wrap.
            let next = match refusal(&mut tx)? {
                None => match over_quota(&mut tx, quota, size, 0)? {
                    Some(over) => Err((507, StoreError::OverQuota(over))),
                    None => self
                        .wrap(&mut tx, key_id)?
                        .ok_or((503, StoreError::LimitReached)),
                },
                Some(refused) => Err(refused),
            };
            let wrap = match next {
                Ok(wrap) => wrap,
                Err((status, error)) => {
                    self.record(&mut tx, &entry(status, None))?;
                    commit(tx)?;
                    return Err(error);
                }
            };
            tx.add_pending(version, nanos(self.clock.now()))?;
            self.begin_write(tx, key_id, wrap)?;
        }
        self.begun();

        let wrapped = self.write_version(uuid, version, body)?;
        self.pause();

        let unknown = std::cell::Cell::new(false);
        let committed = (|| {
            let mut tx = self.catalog.immediate()?;
            let mine = tx.drop_pending(version)?;
            if let Some((status, error)) = refusal(&mut tx)? {
                self.record(&mut tx, &entry(status, None))?;
                commit(tx)?;
                return Err(error);
            }
            if !mine {
                // As in `create`: recovery removed the object.
                self.record(&mut tx, &entry(500, None))?;
                commit(tx)?;
                return Err(StoreError::Io);
            }
            if let Some(over) = over_quota(&mut tx, quota, size, 0)? {
                self.record(&mut tx, &entry(507, None))?;
                commit(tx)?;
                return Err(StoreError::OverQuota(over));
            }
            let now = self.now_in(tx.as_mut())?;
            tx.insert_counted_version(
                &NewVersion {
                    version,
                    uuid,
                    form: form_name(found.form),
                    gzip: found.gzip,
                    size: i64::try_from(body.len()).map_err(io)?,
                    stored_at: now,
                    key: key_id,
                    wrapped: &wrapped,
                },
                added(size, 0)?,
            )?;
            tx.hide_version(if_match, now)?;
            tx.set_current(uuid, version)?;
            self.record_with(&mut tx, &entry(200, Some(version)), signed(signer))?;
            kept(tx.commit(), &unknown)?;
            Ok(version)
        })();
        self.drop_unless_kept(committed.is_err(), unknown.get(), version);
        #[cfg(test)]
        if committed.is_ok() {
            self.forced_pack();
        }
        committed
    }

    /// Deletes `uuid`: one transaction marks it deleted, empties its
    /// current version and hides every kept version, with the audit
    /// record. Its versions stay for legal reads until they are purged;
    /// any already as old as `retention` is purged at once, so a zero
    /// period erases the vCon inside the request.
    /// Deleting a deleted or purged uuid succeeds again. A legal hold does
    /// not stop a delete, only a purge.
    pub fn delete(&self, who: &Caller, uuid: Uuid, retention: Retention) -> Result<(), StoreError> {
        let entry = |status| Entry {
            actor: Actor::Key(who.key),
            action: Action::Delete,
            target: Some(uuid.to_string()),
            version: None,
            status,
        };
        {
            let mut tx = self.catalog.immediate()?;
            let outcome = match state(&mut tx, uuid)? {
                State::Absent => Err(StoreError::NotFound),
                State::Gone => Ok(()),
                State::Live(_) => {
                    tx.mark_deleted(uuid, nanos(self.clock.now()))?;
                    Ok(())
                }
            };
            let status = if outcome.is_ok() { 204 } else { 404 };
            self.record(&mut tx, &entry(status))?;
            commit(tx)?;
            outcome?;
        }
        // A version already as old as `retention` is erased now, not at
        // the next sweep.
        self.purge_hidden(Actor::Key(who.key), retention, Some(uuid))?;
        Ok(())
    }

    /// Every version whose object is missing, or, for a packed version,
    /// whose pack file is missing or not the length its row says. Such a
    /// version answers 500 when read; it is reported, never dropped.
    pub fn check(&self) -> Result<Vec<VersionId>, StoreError> {
        let versions = self.read(|tx| tx.places())?;
        let present: std::collections::BTreeSet<String> =
            self.objects.list().map_err(io)?.into_iter().collect();
        let mut whole = std::collections::HashMap::new();
        let mut missing = Vec::new();
        for (version, place) in versions {
            let kept = match place {
                Err(_) => false,
                Ok(None) => present.contains(&version.to_string()),
                Ok(Some(packed)) => match whole.get(&packed.file) {
                    Some(&kept) => kept,
                    None => {
                        let kept = match &self.packs {
                            None => false,
                            Some(packs) => {
                                let name = crate::backend::pack::name(&packed.date, packed.file);
                                packs.size(&name).map_err(io)? == Some(packed.bytes)
                            }
                        };
                        whole.insert(packed.file, kept);
                        kept
                    }
                },
            };
            if !kept {
                missing.push(version);
            }
        }
        Ok(missing)
    }

    /// Seals `body` as a new version of `uuid` under a new data key, wraps
    /// that key under the tenant key, and writes the object as `version`.
    /// Returns the wrapped key.
    fn write_version(
        &self,
        uuid: Uuid,
        version: VersionId,
        body: &[u8],
    ) -> Result<Vec<u8>, StoreError> {
        let ctx = Context::Version {
            tenant: self.tenant,
            uuid,
            version,
        };
        let data_key = Key::generate().map_err(|_| StoreError::Io)?;
        let blob = envelope::seal(&data_key, &ctx, body);
        let wrapped = envelope::wrap(&self.tenant_key, &ctx, &data_key);
        self.objects
            .put(version, blob)
            .map_err(|e| write_failed(&e))?;
        Ok(wrapped)
    }

    /// Removes a new version's object when the write failed and its rows
    /// were surely not kept. After a commit whose outcome is unknown the
    /// object stays: its rows may be kept, and a row without its object is
    /// damage, while an object without a row is a leftover that start-up
    /// recovery removes.
    fn drop_unless_kept(&self, failed: bool, unknown: bool, version: VersionId) {
        if failed && !unknown {
            // Best effort: start-up recovery removes any object left over.
            let _ = self.objects.remove(version);
        }
    }

    /// In tests, runs the hook set for the gap between a write's first
    /// transaction and its object.
    fn begun(&self) {
        #[cfg(test)]
        {
            let hook = self.hooks.before_object.lock().expect("hook").take();
            if let Some(hook) = hook {
                hook();
            }
        }
    }

    /// In tests, runs the hook set for the gap between work done outside
    /// the catalog lock and the transaction that confirms it.
    fn pause(&self) {
        #[cfg(test)]
        {
            let hook = self.hooks.between.lock().expect("hook").take();
            if let Some(hook) = hook {
                hook();
            }
        }
    }

    /// The plaintext of a stored version. A missing row or object, or one
    /// that does not open, is damage; a read the storage fails is Io.
    fn read_version(
        &self,
        tx: &mut Tx,
        uuid: Uuid,
        version: VersionId,
    ) -> Result<Vec<u8>, StoreError> {
        self.read_or_why(tx, uuid, version)
            .map_err(Unopened::into_store)
    }

    /// `read_version`, keeping a storage failure as the storage's error.
    fn read_or_why(
        &self,
        tx: &mut Tx,
        uuid: Uuid,
        version: VersionId,
    ) -> Result<Vec<u8>, Unopened> {
        let row = version_row(tx, version)?;
        self.open_or_why(uuid, version, &row)
    }

    /// Opens a version's sealed blob, from its object or its pack file,
    /// with its wrapped data key.
    fn open_version(
        &self,
        uuid: Uuid,
        version: VersionId,
        row: &VersionRow,
    ) -> Result<Vec<u8>, StoreError> {
        self.open_or_why(uuid, version, row)
            .map_err(Unopened::into_store)
    }

    /// `open_version`, keeping a storage failure as the storage's error,
    /// for `examine`, which reports its kind.
    fn open_or_why(
        &self,
        uuid: Uuid,
        version: VersionId,
        row: &VersionRow,
    ) -> Result<Vec<u8>, Unopened> {
        let ctx = Context::Version {
            tenant: self.tenant,
            uuid,
            version,
        };
        let data_key =
            envelope::unwrap(&self.tenant_key, &ctx, &row.wrapped).map_err(key_failed)?;
        let blob = match self.sealed_blob(version, row.place.as_ref()) {
            Ok(blob) => blob,
            Err(packed::Unread::Object(ObjectError::Io(e) | ObjectError::DirectoryFull(e))) => {
                return Err(Unopened::Storage(e));
            }
            Err(other) => return Err(Unopened::Store(other.into_store())),
        };
        Ok(envelope::open_in_place(&data_key, &ctx, blob).map_err(|_| StoreError::Damaged)?)
    }

    /// How many versions are packed into pack files: once there are any,
    /// the storage must keep Parquet storage on, since nothing turns them
    /// back into objects.
    pub fn packed_versions(&self) -> Result<u64, StoreError> {
        self.read(|tx| tx.count_packed())
    }

    /// Waits until every commit this Store made is durable and answers
    /// whether it is (Io: a sync failed, and a commit may be lost). For a
    /// caller that closes an idle store: it calls this, begins nothing
    /// more, and drops the Store. Dropping without it stays safe: every
    /// commit has already waited for its own sync.
    pub fn close(&self) -> Result<(), StoreError> {
        self.catalog.close()
    }

    /// How many versions the Store keeps and how many uuids are held.
    /// The tenant's storage as its counter holds it. A tenant not counted
    /// yet is counted first, under the write lock, and the count kept.
    pub fn usage(&self) -> Result<Usage, StoreError> {
        let mut tx = self.catalog.immediate()?;
        let usage = known_usage(&mut tx)?;
        commit(tx)?;
        Ok(usage)
    }

    /// Counts the tenant's storage again from its rows, under the write
    /// lock, and keeps that count: what repairs a counter `check` found
    /// to differ from the rows.
    pub fn recount(&self) -> Result<Usage, StoreError> {
        let mut tx = self.catalog.immediate()?;
        let usage = tx.counted_usage()?;
        tx.set_usage(Some(usage))?;
        commit(tx)?;
        Ok(usage)
    }

    /// Makes the counter unknown, as an upgraded catalog's is.
    #[cfg(test)]
    pub(crate) fn forget_usage(&self) {
        let mut tx = self.catalog.immediate().expect("begins");
        tx.set_usage(None).expect("forgets");
        commit(tx).expect("commits");
    }

    pub fn counts(&self) -> Result<Counts, StoreError> {
        self.read(|tx| {
            Ok(Counts {
                versions: tx.count_versions()?,
                held: tx.count_held()?,
            })
        })
    }

    /// Runs `read` in a snapshot and ends it (CatalogTx::end): what it
    /// returns is given back only once every commit it may have seen is
    /// durable, so nothing answered or done after it rests on a commit that
    /// may be lost. A failed end overrides the result.
    pub(crate) fn read<T>(
        &self,
        read: impl FnOnce(&mut Tx<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let mut tx = self.catalog.snapshot()?;
        let out = read(&mut tx);
        tx.end()?;
        out
    }

    /// Every row of the tenant's catalog, for `catalog move`.
    #[cfg(feature = "postgres")]
    pub(crate) fn moved_rows(&self) -> Result<crate::backend::moving::TenantRows, StoreError> {
        self.catalog.moved_rows()
    }

    /// The plaintext of `version` of `uuid`, read with no audit record,
    /// for the comparison `catalog move` makes after its copy.
    #[cfg(feature = "postgres")]
    pub(crate) fn moved_body(&self, uuid: Uuid, version: VersionId) -> Result<Vec<u8>, StoreError> {
        self.read(|tx| self.read_version(tx, uuid, version))
    }

    /// The key the tenant's catalog is sealed under, for `catalog move`.
    #[cfg(feature = "postgres")]
    pub(crate) fn catalog_key(&self) -> Result<Key, StoreError> {
        envelope::catalog_key(&self.tenant_key).map_err(|_| StoreError::Io)
    }

    /// Writes the tenant's log after `since` as JSON lines, oldest first.
    /// Not recorded: reading the log changes nothing.
    pub fn export(
        &self,
        since: Option<i64>,
        out: &mut dyn std::io::Write,
    ) -> Result<(), audit::AuditError> {
        self.catalog.export(since.unwrap_or(0), out)
    }

    /// A page of the tenant's log as JSON lines, the lines `export` writes
    /// for the same records. The read is recorded as audit_read in the same
    /// log and transaction, after the page is read, so a page never holds
    /// its own record.
    pub fn audit_page(
        &self,
        who: &Caller,
        query: &audit::AuditQuery,
    ) -> Result<Vec<u8>, StoreError> {
        let mut tx = self.catalog.immediate()?;
        let mut out = Vec::new();
        let read = tx.audit_lines(query.after, Some(query.limit), &mut out);
        self.record(
            &mut tx,
            &Entry {
                actor: Actor::Key(who.key),
                action: Action::AuditRead,
                target: None,
                version: None,
                status: if read.is_ok() { 200 } else { 500 },
            },
        )?;
        commit(tx)?;
        read.map(|()| out).map_err(io)
    }

    /// The time by the catalog's clock ([`Store::now_in`]), read in a
    /// transaction of its own: on a database the database's clock, which
    /// every stored time is kept by; on a data directory this process's.
    /// Where a search that names no end ends.
    ///
    /// # Errors
    ///
    /// The catalog's, when the transaction or the reading fails; Damaged
    /// for a reading no time can hold.
    pub(crate) fn catalog_time(&self) -> Result<time::OffsetDateTime, StoreError> {
        let mut tx = self.catalog.snapshot()?;
        let now = self.now_in(tx.as_mut())?;
        crate::clock::from_nanos(now).ok_or(StoreError::Damaged)
    }

    /// A checkpoint of the tenant's log, in a write transaction of its own,
    /// committed only when one was made: an idle log writes nothing.
    pub fn checkpoint(&self, job: &audit::tree::Job) -> Result<audit::tree::Outcome, StoreError> {
        let job = audit::tree::Job {
            open_from: self.look_for_open_counts()?,
            ..*job
        };
        let mut tx = self.catalog.immediate()?;
        let outcome = tx
            .checkpoint(&job, self.clock.now())
            .map_err(|_| StoreError::AuditFailed)?;
        if let audit::tree::Outcome::Made(_) = outcome {
            commit(tx)?;
        }
        Ok(outcome)
    }

    /// The place of the log's first counted record that is not closed, or
    /// one before it. Looked for from the place found last, a part of the
    /// log at a time so the tenant's requests go on: the first look after a
    /// start goes through the whole log, a later one through what is new.
    fn look_for_open_counts(&self) -> Result<u64, StoreError> {
        self.first_open_count().map(|(from, _)| from)
    }

    /// Whether every counted record of the log is closed.
    pub(crate) fn counts_closed(&self) -> Result<bool, StoreError> {
        self.first_open_count().map(|(_, open)| !open)
    }

    /// [`Store::look_for_open_counts`], and whether a record there is open.
    fn first_open_count(&self) -> Result<(u64, bool), StoreError> {
        let mut from = self.open_counts_from.load(Ordering::Relaxed);
        loop {
            let looked = self.read(|tx| {
                tx.look_for_open_count(from)
                    .map_err(|_| StoreError::AuditFailed)
            })?;
            let (next, found) = match looked {
                Looked::Open(n) => (n, Some(true)),
                Looked::End(n) => (n, Some(false)),
                Looked::More(n) => (n, None),
            };
            from = next;
            self.open_counts_from.fetch_max(from, Ordering::Relaxed);
            if let Some(open) = found {
                return Ok((from, open));
            }
        }
    }

    /// The tenant's newest checkpoint: the records it covers and the
    /// SHA-256 of its payload.
    pub fn newest_checkpoint(&self) -> Result<Option<(u64, audit::chain::Hash)>, StoreError> {
        let mut tx = self.catalog.snapshot()?;
        let newest = tx
            .newest_checkpoint()
            .map_err(|_| StoreError::AuditFailed)?;
        tx.end()?;
        Ok(newest)
    }

    /// The tenant's newest checkpoint (n and the SHA-256 of its payload)
    /// and the hash of its checkpoint at `n`, read in one snapshot: what
    /// its standing against a server checkpoint that covers `n` needs.
    pub fn checkpoint_and_hash_at(&self, n: u64) -> Result<NewestAndAt, StoreError> {
        let mut tx = self.catalog.snapshot()?;
        let newest = tx
            .newest_checkpoint()
            .map_err(|_| StoreError::AuditFailed)?;
        let at = tx
            .checkpoint_hash_at(n)
            .map_err(|_| StoreError::AuditFailed)?;
        tx.end()?;
        Ok((newest, at))
    }

    /// The tenant's checkpoints that cover more than `after` records, by
    /// n, and its signing keys, public parts only, read in one snapshot.
    pub fn checkpoints(
        &self,
        after: u64,
    ) -> Result<(Vec<audit::tree::Stored>, Vec<audit::tree::PublicKey>), StoreError> {
        let mut tx = self.catalog.snapshot()?;
        let read = tx
            .checkpoints(after)
            .and_then(|stored| Ok((stored, tx.checkpoint_keys()?)))
            .map_err(|_| StoreError::AuditFailed)?;
        tx.end()?;
        Ok(read)
    }

    /// Records, in a transaction of its own, an action on the tenant taken
    /// elsewhere, such as a change to its retention period.
    pub fn log(&self, entry: &Entry) -> Result<(), StoreError> {
        let mut tx = self.catalog.immediate()?;
        self.record(&mut tx, entry)?;
        commit(tx)
    }

    /// Records, in a transaction of its own, a read of a vCon that was
    /// refused before the store was asked, as [`Store::log`] does, stating
    /// `purpose`, the purpose the caller named, when it named one.
    pub fn log_for(&self, entry: &Entry, purpose: Option<&str>) -> Result<(), StoreError> {
        let mut tx = self.catalog.immediate()?;
        let detail = Detail {
            purpose,
            ..Detail::NONE
        };
        self.record_with(&mut tx, entry, detail)?;
        commit(tx)
    }

    #[cfg(test)]
    pub(crate) fn break_audit(&self) {
        self.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'no audit'); END;",
            )
            .expect("trigger");
    }

    /// For tests: after every write that adds a version, a pack run with
    /// `plan`, so each version is packed before the next step. Pack
    /// storage is S3's, so only an S3 build's harnesses call it.
    #[cfg(all(test, feature = "s3"))]
    pub(crate) fn pack_after_every_write(&mut self, plan: packer::PackPlan) {
        *self.hooks.pack_always.lock().expect("hook") = Some(plan);
    }

    #[cfg(test)]
    fn forced_pack(&self) {
        let plan = *self.hooks.pack_always.lock().expect("hook");
        if let Some(plan) = plan {
            self.pack(&plan).expect("the forced pack run");
        }
    }

    /// In tests, sets the hook every read runs after its first step and
    /// before its last; None removes it. The live PostgreSQL read tests
    /// use it.
    #[cfg(all(test, feature = "postgres", feature = "backend-tests"))]
    pub(crate) fn on_last_step(&self, hook: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.hooks.before_confirm.lock().expect("hook") = hook;
    }

    /// In tests, sets the hook every read runs in its first step, after it
    /// finds the vCon's current version and before it reads that
    /// version's row; None removes it.
    #[cfg(all(test, feature = "postgres", feature = "backend-tests"))]
    pub(crate) fn in_first_step(&self, hook: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.hooks.in_first_step.lock().expect("hook") = hook;
    }

    /// In tests, sets the hook the next read runs once, after its first
    /// step and before it opens the version's body.
    #[cfg(all(test, feature = "postgres", feature = "backend-tests"))]
    pub(crate) fn once_before_open(&self, hook: Box<dyn FnOnce() + Send>) {
        *self.hooks.before_read.lock().expect("hook") = Some(hook);
    }

    /// Sets the hook a write runs once, between its object and its last
    /// transaction.
    #[cfg(test)]
    pub(crate) fn on_between(&self, hook: Box<dyn FnOnce() + Send>) {
        *self.hooks.between.lock().expect("hook") = Some(hook);
    }

    /// Sets the hook a write runs once, after its first transaction and
    /// before its object is written.
    #[cfg(test)]
    pub(crate) fn on_before_object(&self, hook: Box<dyn FnOnce() + Send>) {
        *self.hooks.before_object.lock().expect("hook") = Some(hook);
    }

    /// The wraps the catalog counts for this Store's tenant key, reserved
    /// ones included: what `GET /metrics` reports.
    pub(crate) fn wraps_counted(&self) -> Result<u64, StoreError> {
        self.read(|tx| tx.wraps(self.tenant_key.id()))
    }

    /// The catalog's pending rows, for tests.
    #[cfg(test)]
    pub(crate) fn pending_writes(&self) -> Result<Vec<(VersionId, i64)>, StoreError> {
        self.read(|tx| tx.pending())
    }

    /// In tests, deletes every pending row, as a power cut that lost the
    /// commits that added them would leave the catalog.
    #[cfg(test)]
    pub(crate) fn forget_pending_writes(&self) -> Result<(), StoreError> {
        let mut tx = self.catalog.immediate()?;
        for (version, _) in tx.pending()? {
            tx.drop_pending(version)?;
        }
        commit(tx)
    }

    #[cfg(test)]
    pub(crate) fn on_backup_copied(&self, hook: tests::BackupHook) {
        *self.hooks.copied.lock().expect("hook") = Some(hook);
    }

    /// The names of the store's objects, for tests.
    #[cfg(test)]
    pub(crate) fn object_list(&self) -> Vec<String> {
        self.objects.list().expect("the objects listed")
    }

    /// The file this build writes `version`'s object as, for tests.
    #[cfg(test)]
    pub(crate) fn object_file(&self, version: VersionId) -> PathBuf {
        let name = version.to_string();
        self.objects_dir.join(&name[..2]).join(name)
    }

    #[cfg(test)]
    pub(crate) fn conn_for_test(&self) -> MutexGuard<'_, LocalConn> {
        self.conn()
    }

    /// In tests, waits until `n` threads wait for a sync of the catalog's
    /// WAL (panics after 20 s); a catalog with no group sync returns at
    /// once.
    #[cfg(test)]
    pub(crate) fn await_sync_waiters(&self, n: usize) {
        self.catalog.await_sync_waiters(n);
    }

    /// In tests, the threads waiting now for a sync of the catalog's WAL.
    #[cfg(test)]
    pub(crate) fn sync_waiters(&self) -> usize {
        self.catalog.sync_waiters()
    }

    #[cfg(test)]
    pub(crate) fn records(&self) -> Vec<serde_json::Value> {
        crate::audit::testing::exported(&self.conn(), None)
    }

    /// Runs `hook` in every search after each vCon it scans.
    #[cfg(test)]
    pub(crate) fn on_scanned(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        *self.hooks.scanned.lock().expect("hook") = Some(hook);
    }

    /// Counts, in a transaction of its own, an event the tenant's log
    /// keeps one record per minute for, such as a failed check of one of
    /// its keys.
    pub fn count(&self, entry: &Entry) -> Result<(), StoreError> {
        let mut tx = self.catalog.immediate()?;
        tx.count(entry, self.clock.now())
            .map_err(|_| StoreError::AuditFailed)?;
        commit(tx)
    }

    /// Counts `times` events of the minute of `at` in one transaction: what
    /// was added up in memory, written once.
    pub(crate) fn count_many(
        &self,
        entry: &Entry,
        at: time::OffsetDateTime,
        times: u64,
    ) -> Result<(), StoreError> {
        let mut tx = self.catalog.immediate()?;
        tx.count_many(entry, at, times)
            .map_err(|_| StoreError::AuditFailed)?;
        commit(tx)
    }

    /// Writes an audit record in `tx`; if it cannot, nothing is done.
    /// The time given is this process's clock, which a data directory's
    /// log keeps; a database's log writes the transaction's reading of
    /// its own clock instead, in the statement, so the record costs no
    /// reading of its own: a purge's record is judged against the time
    /// the tenant's key was rotated, which another server may have
    /// written.
    fn record(&self, tx: &mut Tx, entry: &Entry) -> Result<(), StoreError> {
        tx.record(entry, self.clock.now())
            .map_err(|_| StoreError::AuditFailed)
    }

    /// Writes an audit record as [`Store::record`] does, with the purpose
    /// and signer `detail` holds.
    fn record_with(
        &self,
        tx: &mut Tx,
        entry: &Entry,
        detail: Detail<'_>,
    ) -> Result<(), StoreError> {
        tx.record_with(entry, detail, self.clock.now())
            .map_err(|_| StoreError::AuditFailed)
    }

    /// The tenant's audit log, for tests that compute a leaf.
    #[cfg(test)]
    pub(crate) fn log_id(&self) -> audit::Log {
        audit::Log::Tenant(self.tenant)
    }

    /// The local catalog's connection, for tests.
    #[cfg(test)]
    fn conn(&self) -> MutexGuard<'_, LocalConn> {
        self.catalog.local_conn()
    }
}

/// The detail of the record of a store that accepted a vCon signed by
/// `signer`, if it was signed.
fn signed(signer: Option<&Signer>) -> Detail<'_> {
    Detail {
        signer,
        ..Detail::NONE
    }
}

enum State {
    Absent,
    Live(VersionId),
    Gone,
}

/// The tenant's usage from its counter, counting the rows first, and
/// keeping the count, when it is not counted yet.
fn known_usage(tx: &mut Tx) -> Result<Usage, StoreError> {
    if let Some(usage) = tx.usage()? {
        return Ok(usage);
    }
    let usage = tx.counted_usage()?;
    tx.set_usage(Some(usage))?;
    Ok(usage)
}

/// Why a write adding `bytes` and `vcons` would pass `quota`, or None when
/// it fits. With no quota the counter is not read.
fn over_quota(
    tx: &mut Tx,
    quota: Quota,
    bytes: u64,
    vcons: u64,
) -> Result<Option<OverQuota>, StoreError> {
    if quota == Quota::default() {
        return Ok(None);
    }
    let usage = known_usage(tx)?;
    Ok(fits(usage, quota, bytes, vcons).err().map(|over| {
        let (used, most) = match over {
            Over::Bytes => (usage.bytes, quota.bytes),
            Over::Vcons => (usage.vcons, quota.vcons),
        };
        OverQuota {
            over,
            used,
            // `fits` refuses only under a quota it was given.
            quota: most.unwrap_or(u64::MAX),
        }
    }))
}

/// The counter's change for one version of `bytes` that adds `vcons`.
fn added(bytes: u64, vcons: i64) -> Result<UsageChange, StoreError> {
    Ok(UsageChange {
        bytes: i64::try_from(bytes).map_err(io)?,
        versions: 1,
        vcons,
    })
}

/// A uuid's state: purged or deleted is Gone. A row that is neither
/// deleted nor current is damage.
fn state(tx: &mut Tx, uuid: Uuid) -> Result<State, StoreError> {
    if tx.tombstoned(uuid)? {
        return Ok(State::Gone);
    }
    match tx.vcon_row(uuid)? {
        None => Ok(State::Absent),
        Some(row) if row.deleted_at.is_some() => Ok(State::Gone),
        Some(row) => row.current.map(State::Live).ok_or(StoreError::Damaged),
    }
}

/// Whether a version row, with `place` as its place, names the version's
/// object: unless the row says the version is packed. A row whose place is
/// broken names its object, which is kept, since damage is reported and
/// never removed.
fn names_its_object(place: &Result<Option<Packed>, StoreError>) -> bool {
    !matches!(place, Ok(Some(_)))
}

struct VersionRow {
    form: vcon::Form,
    gzip: bool,
    /// The body's size in bytes, as stored.
    size: usize,
    wrapped: Vec<u8>,
    place: Option<Packed>,
}

/// A version's row; one missing, or with a form this build does not
/// know, is damage.
fn version_row(tx: &mut Tx, version: VersionId) -> Result<VersionRow, StoreError> {
    let row = tx.version_row(version)?.ok_or(StoreError::Damaged)?;
    let form = match row.form.as_str() {
        "unsigned" => vcon::Form::Unsigned,
        "signed" => vcon::Form::Signed,
        "encrypted" => vcon::Form::Encrypted,
        _ => return Err(StoreError::Damaged),
    };
    Ok(VersionRow {
        form,
        gzip: row.gzip,
        size: usize::try_from(row.size).map_err(|_| StoreError::Damaged)?,
        wrapped: row.wrapped,
        place: row.place,
    })
}

fn commit(tx: Tx) -> Result<(), StoreError> {
    tx.commit().map_err(io)
}

/// The reserve, locked: the tenant key's wraps counted and not yet taken.
type Reserve<'a> = MutexGuard<'a, Option<(KeyId, u64)>>;

/// A write's wrap of the tenant key, before its object is written: taken
/// from the reserve, or reserved in the write's first transaction.
enum Wrap<'a> {
    /// Taken from wraps a synced commit already counted.
    Taken,
    /// Reserved in this transaction, this many in all: its commit must be
    /// synced before the wrap is made, and the rest go to the reserve. The
    /// reserve stays locked until then, so a write that begins meanwhile
    /// waits and takes its wrap from this reservation instead of making
    /// one of its own.
    Reserved(u64, Reserve<'a>),
}

impl Store {
    /// The wrap a write of the tenant key makes, counted before it is
    /// made: from the reserve, or a new reservation in `tx` of up to
    /// WRAP_RESERVE wraps, never past the key's limit. None at the limit.
    fn wrap(&self, tx: &mut Tx, key: KeyId) -> Result<Option<Wrap<'_>>, StoreError> {
        let mut reserve = self
            .reserve
            .lock()
            .expect("no thread panicked holding the reserve");
        if let Some((held, left)) = reserve.as_mut()
            && *held == key
            && *left > 0
        {
            *left -= 1;
            return Ok(Some(Wrap::Taken));
        }
        let reserved = tx.reserve_wraps(key, WRAP_RESERVE, envelope::MAX_WRAPS)?;
        let granted = reserved.granted;
        envelope::warn_on_crossing(
            envelope::WrapKey::Tenant,
            key,
            reserved.counted - granted,
            reserved.counted,
        );
        Ok((granted > 0).then_some(Wrap::Reserved(granted, reserve)))
    }

    /// Ends a write's first transaction. With a wrap taken from the
    /// reserve, it holds only the pending row, and is not waited for
    /// (`ahead`). With a new reservation, it is committed and synced, and
    /// only then is the rest of the reservation put in the reserve: no wrap
    /// is ever made that a synced commit has not counted. The reserve was
    /// empty for this key, and stayed locked, so it then holds the
    /// reservation less this write's wrap: at most WRAP_RESERVE - 1. A
    /// failed commit leaves it as it was.
    fn begin_write(&self, tx: Tx, key: KeyId, wrap: Wrap<'_>) -> Result<(), StoreError> {
        match wrap {
            Wrap::Taken => ahead(tx),
            Wrap::Reserved(granted, mut reserve) => {
                commit(tx)?;
                *reserve = Some((key, granted - 1));
                Ok(())
            }
        }
    }
}

/// A write's first commit when its wrap came from the reserve: it holds
/// the pending row (a table of the connection's own, never in the file),
/// so a recovery that runs while the write is under way keeps its object.
/// It is written and seen by every later transaction but not waited for:
/// nothing in it needs to outlive a crash, and the write's last commit,
/// later in the same catalog, is waited for before any answer. A power cut
/// meanwhile leaves the object named by no row, which start-up recovery
/// finds by listing the storage and removes (backend/conformance.rs
/// a_create_cut_off_with_its_pending_row_lost_leaves_nothing).
fn ahead(tx: Tx) -> Result<(), StoreError> {
    tx.commit_unsynced().map_err(io)
}

/// The commit that adds a version's rows: an error is Io, and one whose
/// outcome is unknown is noted in `unknown`, since its rows may be kept.
fn kept(
    outcome: Result<(), CommitError>,
    unknown: &std::cell::Cell<bool>,
) -> Result<(), StoreError> {
    outcome.map_err(|e| {
        unknown.set(e == CommitError::Unknown);
        StoreError::Io
    })
}

/// A wrapped data key that did not open: damage if it does not open under
/// the tenant key, and Io if its memory could not be locked.
fn key_failed(e: envelope::KeyError) -> StoreError {
    match e {
        envelope::KeyError::Damaged => StoreError::Damaged,
        _ => StoreError::Io,
    }
}

/// A read of the object a version row names that failed: an object the
/// storage does not hold is damage; any other failure (a disk error, a
/// refused key, no answer in time) says nothing about the stored data, so
/// it is Io and is logged by its kind. Its text is not logged: a service's
/// message may name the object's key.
fn read_failed(e: ObjectError) -> StoreError {
    match e {
        ObjectError::Missing => StoreError::Damaged,
        ObjectError::Io(e) | ObjectError::DirectoryFull(e) => {
            storage_failed(&e);
            StoreError::Io
        }
    }
}

/// A write of an object that failed, logged by its kind only, as a failed
/// read is. A directory that takes no more names is told apart from a full
/// disk, whose error it gives.
fn write_failed(e: &ObjectError) -> StoreError {
    match e {
        ObjectError::DirectoryFull(_) => {
            tracing::error!(
                "a version's object could not be written: the tenant's objects directory takes no more files, though the disk has room; see https://vcon-server.com/docs/troubleshooting/#directory-full"
            );
            StoreError::DirectoryFull
        }
        ObjectError::Io(e) => {
            tracing::warn!(
                kind = %e.kind(),
                os_error = e.raw_os_error(),
                "a version's object could not be written"
            );
            StoreError::Io
        }
        ObjectError::Missing => StoreError::Io,
    }
}

/// Logs a read the storage failed by the error's kind and system error
/// number only: its text is not logged, since a service's message may name
/// the object's key.
fn storage_failed(e: &std::io::Error) {
    tracing::warn!(
        kind = %e.kind(),
        os_error = e.raw_os_error(),
        "a stored version's object could not be read"
    );
}

/// Why a version's blob did not open: as a read answers it, or a failure
/// of the storage itself, kept so `examine` can report its kind.
#[derive(Debug)]
enum Unopened {
    Store(StoreError),
    Storage(std::io::Error),
}

impl Unopened {
    /// How a read answers: a storage failure is logged by its kind and is
    /// Io, as `read_failed` has it.
    fn into_store(self) -> StoreError {
        match self {
            Unopened::Store(e) => e,
            Unopened::Storage(e) => read_failed(ObjectError::Io(e)),
        }
    }
}

impl From<StoreError> for Unopened {
    fn from(e: StoreError) -> Unopened {
        Unopened::Store(e)
    }
}

fn io<E>(_: E) -> StoreError {
    StoreError::Io
}

/// The name the catalog stores for `form`.
fn form_name(form: vcon::Form) -> &'static str {
    form.as_str()
}

impl From<ObjectError> for StoreError {
    fn from(_: ObjectError) -> StoreError {
        StoreError::Io
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::collections::BTreeSet;

    use vcon::Form;
    use vcon::read::{Inspection, Limits, inspect};

    /// An unsigned vCon with this uuid, and what `inspect` makes of it.
    pub(crate) fn vcon(uuid: &str, subject: &str) -> (Inspection, Vec<u8>) {
        let body = format!(
            r#"{{"vcon": "0.4.0", "uuid": "{uuid}", "created_at": "2026-10-23T12:00:00Z", "subject": "{subject}", "parties": []}}"#
        )
        .into_bytes();
        let found =
            inspect(&body, None, &Limits::new(1 << 20), &BTreeSet::new()).expect("a valid vCon");
        assert_eq!(found.form, Form::Unsigned);
        (found, body)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;

    use serde_json::Value;
    use time::macros::datetime;
    use vcon::read::{Limits, inspect};

    use super::testing::vcon;
    use super::*;
    use crate::audit::testing::exported;

    /// Each version is written into objects/: a Store that may not write
    /// there does not open, and says so with the path and the system's
    /// error, as it does for its catalog.
    #[test]
    fn an_objects_directory_the_process_may_not_write_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let f = fixture();
        let objects = f.dir.path().join("objects");
        let mode = |m| {
            std::fs::set_permissions(&objects, std::fs::Permissions::from_mode(m)).expect("chmod")
        };
        mode(0o500);
        let refused = f.open_or_why();
        mode(0o700);
        match refused {
            Err(OpenError::Access { path, error }) => {
                assert_eq!(path, objects);
                assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
            }
            other => panic!("{:?}", other.map(|_| "opened")),
        }
        assert!(f.open_or_why().is_ok(), "opens once allowed");
    }
    use crate::catalog::testing::columns_taking_null;
    use crate::clock::ManualClock;
    use rusqlite::{Connection, params};

    use crate::catalog;
    use crate::fs::{CrashFs, Op};

    pub(super) const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

    /// What a backup runs at each try, after it copies the catalog.
    pub(crate) type BackupHook = Box<dyn FnMut(&Store) + Send>;

    /// What a hook that runs once inside the Store is given: the Store.
    pub(crate) type StoreHook = Box<dyn FnOnce(&Store) + Send>;

    /// What a search runs after each snapshot, with the rows it read.
    pub(crate) type ChunkHook = Arc<dyn Fn(usize) + Send + Sync>;

    /// Test-only points where a test can step in.
    #[derive(Default)]
    pub(super) struct Hooks {
        /// Runs once, between work done outside the catalog lock (a
        /// write's files, a read's decryption) and the transaction that
        /// confirms it.
        pub(super) between: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// Runs once, in a write, after its first transaction and before
        /// its object is written.
        pub(super) before_object: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// Runs at each try of a backup, after the catalog is copied and
        /// before its versions' files are.
        pub(super) copied: Mutex<Option<BackupHook>>,
        /// Runs once, in a read, between the transaction that finds the
        /// version's place and the read of its blob.
        pub(super) before_read: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// A pack run after every write that adds a version.
        pub(super) pack_always: Mutex<Option<super::packer::PackPlan>>,
        /// Runs in every read, after its body is read and before it joins
        /// the queue for its last step.
        pub(super) before_confirm: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
        /// Runs once, in the next batch of reads' last steps, in its
        /// transaction, before the first read's step.
        pub(super) in_batch: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// Runs in every read's first step, between the read of the
        /// vCon's current version and the read of that version's row.
        pub(super) in_first_step: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
        /// Runs before each step of a page under consent, which holds no
        /// transaction then.
        pub(super) page_step: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
        /// Runs once, in recovery, after it reads the catalog's rows and
        /// before it removes anything.
        pub(super) after_snapshot: Mutex<Option<StoreHook>>,
        /// Nanoseconds added to the next readings of the catalog's clock
        /// ([`Store::now_in`], recovery's too), one per reading, in order:
        /// time passing on the clock, which no test can make a database's
        /// clock do.
        pub(super) clock_steps: Mutex<Vec<i64>>,
        /// Runs in a search after each vCon it scans, outside any
        /// transaction.
        pub(super) scanned: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
        /// Runs in a search after each snapshot, with the rows it read.
        pub(super) chunk: Mutex<Option<ChunkHook>>,
    }

    impl Store {
        /// Adds `steps` to the next readings of the catalog's clock, one
        /// per reading, in order ([`Hooks::clock_steps`]).
        pub(crate) fn step_clock(&self, steps: Vec<i64>) {
            *self.hooks.clock_steps.lock().expect("hook") = steps;
        }
    }

    pub(crate) struct Fixture {
        pub(crate) dir: tempfile::TempDir,
        pub(crate) fs: Arc<CrashFs>,
        pub(crate) clock: Arc<ManualClock>,
        /// The tenant key, wrapped under `master`, so a test can open the
        /// store again with the same key.
        master: Key,
        wrapped: Vec<u8>,
        pub(crate) store: Store,
        pub(crate) caller: Caller,
        /// The pack storage the Store is opened with, as an S3 store is;
        /// None, as a local one is.
        pub(crate) packs: Option<Arc<dyn Packs>>,
    }

    pub(super) const TENANT: TenantId = TenantId([0x11; 16]);

    impl Fixture {
        pub(super) fn open(&self) -> Result<Store, StoreError> {
            self.open_or_why().map_err(StoreError::from)
        }

        /// `open`, saying why a Store that did not open did not.
        pub(super) fn open_or_why(&self) -> Result<Store, OpenError> {
            let ctx = Context::Tenant { tenant: TENANT };
            let tenant_key = envelope::unwrap(&self.master, &ctx, &self.wrapped).expect("unwraps");
            // As `Store::open` does, with the fixture's pack storage given
            // before recovery runs.
            let mut store = Store::open_beside(
                self.dir.path(),
                TENANT,
                tenant_key,
                self.fs.clone(),
                self.clock.clone(),
            )?;
            store.packs = self.packs.clone();
            store.recover(super::pending::Writers::None)?;
            Ok(store)
        }

        /// The tenant key the Store was made under.
        pub(crate) fn tenant_key(&self) -> Key {
            let ctx = Context::Tenant { tenant: TENANT };
            envelope::unwrap(&self.master, &ctx, &self.wrapped).expect("unwraps")
        }

        pub(crate) fn tenant(&self) -> TenantId {
            TENANT
        }

        /// A second Store on the same catalog and objects, opened as a
        /// command beside a server opens one: for a test that must hand a
        /// Store to another thread.
        pub(crate) fn open_beside_store(&self) -> Store {
            self.open_beside().expect("opens beside")
        }

        /// Opens the store again as a command beside a server would.
        fn open_beside(&self) -> Result<Store, StoreError> {
            let ctx = Context::Tenant { tenant: TENANT };
            let tenant_key = envelope::unwrap(&self.master, &ctx, &self.wrapped).expect("unwraps");
            Store::open_beside(
                self.dir.path(),
                TENANT,
                tenant_key,
                self.fs.clone(),
                self.clock.clone(),
            )
            .map_err(StoreError::from)
        }

        /// Closes the store and opens it again, as a restart would.
        pub(super) fn reopen(&mut self) {
            let placeholder = self.open().expect("opens");
            drop(std::mem::replace(&mut self.store, placeholder));
            self.store = self.open().expect("reopens");
        }
    }

    pub(crate) fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("temp dir");
        let fs = Arc::new(CrashFs::new(dir.path()));
        let clock = Arc::new(ManualClock::at(datetime!(2026-10-23 12:00 UTC)));
        let master = Key::generate().expect("master key");
        let tenant_key = Key::generate().expect("tenant key");
        let wrapped = envelope::wrap(&master, &Context::Tenant { tenant: TENANT }, &tenant_key);
        let store =
            Store::open(dir.path(), TENANT, tenant_key, fs.clone(), clock.clone()).expect("opens");
        let caller = Caller {
            key: Key::generate().expect("caller key").id(),
        };
        Fixture {
            dir,
            fs,
            clock,
            master,
            wrapped,
            store,
            caller,
            packs: None,
        }
    }

    fn audit_log(store: &Store) -> Vec<Value> {
        exported(&store.conn(), None)
    }

    pub(super) fn count(store: &Store, sql: &str) -> i64 {
        store.conn().query_row(sql, [], |r| r.get(0)).expect(sql)
    }

    fn wraps(store: &Store) -> i64 {
        store
            .conn()
            .query_row("SELECT coalesce(sum(wraps), 0) FROM key_use", [], |r| {
                r.get(0)
            })
            .expect("wraps")
    }

    /// The body the store holds for `version`, opened as `get` will.
    fn stored_body(f: &Fixture, uuid: Uuid, version: VersionId) -> Vec<u8> {
        let wrapped: Vec<u8> = f
            .store
            .conn()
            .query_row(
                "SELECT wrapped_key FROM version WHERE version = ?1",
                [version.0],
                |r| r.get(0),
            )
            .expect("row");
        let ctx = Context::Version {
            tenant: f.store.tenant,
            uuid,
            version,
        };
        let data_key = envelope::unwrap(&f.store.tenant_key, &ctx, &wrapped).expect("unwraps");
        let blob = f.fs.read(&f.store.object_file(version)).expect("file");
        envelope::open(&data_key, &ctx, &blob).expect("opens")
    }

    fn audit_page(f: &Fixture, after: i64, limit: u32) -> Result<Vec<u8>, StoreError> {
        f.store
            .audit_page(&f.caller, &audit::AuditQuery { after, limit })
    }

    fn export_text(store: &Store, since: Option<i64>) -> Vec<u8> {
        let mut out = Vec::new();
        store.export(since, &mut out).expect("export");
        out
    }

    #[test]
    fn an_audit_page_is_export_s_lines_and_records_its_read_after_them() {
        let f = fixture();
        for n in 0..3 {
            let (found, body) = vcon(&format!("01a07da8-c2bb-83e5-b9a2-27900000000{n}"), "x");
            f.store.create(&f.caller, &found, &body).expect("stored");
        }
        let before = export_text(&f.store, None);
        assert_eq!(audit_page(&f, 0, 1000), Ok(before.clone()));
        let read = audit_log(&f.store);
        assert_eq!(read.len(), 4, "three creates and the read");
        assert_eq!(read[3]["action"], "audit_read");
        assert_eq!(read[3]["actor"], f.caller.key.to_string());
        assert_eq!(read[3]["status"], 200);
        assert_eq!(read[3]["seq"], 4);
        assert_eq!(read[3]["target"], Value::Null);
        // A page of two from seq 1: the second and third creates.
        let lines: Vec<&[u8]> = before.split_inclusive(|b| *b == b'\n').collect();
        assert_eq!(audit_page(&f, 1, 2), Ok(lines[1..3].concat()));
        // Past the end: nothing but the earlier reads' records.
        let tail = audit_page(&f, 4, 1000).expect("a page");
        assert_eq!(tail, export_text(&f.store, Some(4))[..tail.len()]);
        assert_eq!(String::from_utf8(tail).expect("UTF-8").lines().count(), 1);
    }

    /// A record that cannot be read back (a status past any HTTP status)
    /// fails the page, and the read is still recorded, as 500.
    #[test]
    fn an_audit_page_that_cannot_be_read_is_a_failure_and_recorded() {
        let f = fixture();
        f.store
            .conn_for_test()
            .execute(
                "INSERT INTO audit (at, actor, action, status, count)
                 VALUES ('2026-10-23T12:00:00Z', 'cli', 'read', 70000, 1)",
                [],
            )
            .expect("damaged");
        assert_eq!(audit_page(&f, 0, 10), Err(StoreError::Io));
        let mut recorded = Vec::new();
        f.store.export(Some(1), &mut recorded).expect("export");
        // The damaged record is from before the hash tree, so the read's
        // record follows the tree's start.
        let text = String::from_utf8(recorded).expect("UTF-8");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "the tree's start and the read: {text}");
        let start: Value = serde_json::from_str(lines[0]).expect("a record");
        assert_eq!(start["action"], "audit_chain_start", "the tree's start");
        let recorded: Value = serde_json::from_str(lines[1]).expect("a record");
        assert_eq!(recorded["action"], "audit_read");
        assert_eq!(recorded["status"], 500);
    }

    #[test]
    fn an_audit_page_whose_record_fails_is_refused() {
        let f = fixture();
        f.store.break_audit();
        assert_eq!(audit_page(&f, 0, 10), Err(StoreError::AuditFailed));
    }

    /// The tenant catalog's WAL, whose syncs the crash filesystem logs.
    pub(super) fn wal(f: &Fixture) -> std::path::PathBuf {
        f.dir.path().join("catalog.sqlite-wal")
    }

    /// Since log entry `ops`, a refused or unchanged request wrote no file:
    /// the one entry is the sync of the commit holding its audit record,
    /// made before the answer was returned.
    fn only_its_record_synced(f: &Fixture, ops: usize) {
        assert_eq!(
            f.fs.log()[ops..],
            [Op::SyncData(wal(f))],
            "no file written; the record's commit synced before the answer"
        );
    }

    #[test]
    fn a_new_vcon_is_written_in_order_and_recorded() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let ops = f.fs.log().len();
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        let done = f.store.object_file(version);
        let tmp = done.with_extension("tmp");
        let below = done.parent().expect("a directory").to_owned();
        assert_eq!(
            f.fs.log()[ops..],
            [
                // A fresh store's first write reserves a block of wraps:
                // that commit is synced before the object, so no wrap is
                // made that a crash could leave uncounted (WRAP_RESERVE).
                Op::SyncData(wal(&f)),
                // The first file of its directory: made, and durable before
                // anything is in it.
                Op::CreateDir(below.clone()),
                Op::SyncDir(f.store.objects_dir.clone()),
                Op::Write(tmp.clone()),
                Op::SyncFile(tmp.clone()),
                Op::Rename(tmp, done),
                Op::SyncDir(below),
                // The version's row and its record: synced before the answer.
                Op::SyncData(wal(&f)),
            ],
            "every change and sync of a create, in order"
        );
        assert_eq!(
            f.fs.log().len() - ops,
            WRITE_STEPS,
            "the steps a cut can hit"
        );
        assert_eq!(stored_body(&f, found.uuid, version), body);
        assert_eq!(
            count(
                &f.store,
                "SELECT count(*) FROM version WHERE hidden_at IS NULL"
            ),
            1
        );
        let current: Vec<u8> = f
            .store
            .conn()
            .query_row(
                "SELECT current FROM vcon WHERE uuid = ?1",
                [found.uuid.as_bytes()],
                |r| r.get(0),
            )
            .expect("vcon row");
        assert_eq!(current, version.0);
        assert_eq!(
            wraps(&f.store),
            WRAP_RESERVE as i64,
            "one data key wrapped, counted in the block reserved for it"
        );
        let log = audit_log(&f.store);
        assert_eq!(log.len(), 1);
        assert_eq!(log[0]["action"], "create");
        assert_eq!(log[0]["actor"], f.caller.key.to_string());
        assert_eq!(log[0]["target"], UUID);
        assert_eq!(log[0]["version"], version.to_string());
        assert_eq!(log[0]["status"], 201);
    }

    #[test]
    fn a_replace_is_written_in_order_and_synced() {
        let f = fixture();
        every_directory(&f);
        let (found, old) = stored(&f, "first");
        let (_, newer) = vcon(UUID, "second");
        let ops = f.fs.log().len();
        let version = f
            .store
            .replace(&f.caller, old, &found, &newer)
            .expect("replaced");
        let done = f.store.object_file(version);
        let tmp = done.with_extension("tmp");
        let below = done.parent().expect("a directory").to_owned();
        assert_eq!(
            f.fs.log()[ops..],
            [
                Op::Write(tmp.clone()),
                Op::SyncFile(tmp.clone()),
                Op::Rename(tmp, done),
                Op::SyncDir(below),
                Op::SyncData(wal(&f)),
            ],
            "every change and sync of a replace, in order"
        );
        assert_eq!(
            f.fs.log().len() - ops,
            REPLACE_STEPS,
            "the steps a cut can hit"
        );
    }

    #[test]
    fn the_same_body_again_is_same_and_writes_nothing() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        let ops = f.fs.log().len();
        assert_eq!(
            f.store.create(&f.caller, &found, &body),
            Ok(Created::Same(version))
        );
        only_its_record_synced(&f, ops);
        assert_eq!(count(&f.store, "SELECT count(*) FROM version"), 1);
        assert_eq!(
            wraps(&f.store),
            WRAP_RESERVE as i64,
            "the stored vCon's block, nothing more reserved"
        );
        let log = audit_log(&f.store);
        assert_eq!(
            (log[1]["status"].clone(), log[1]["version"].clone()),
            (200.into(), version.to_string().into())
        );
    }

    #[test]
    fn another_body_for_a_stored_uuid_is_a_conflict_and_writes_nothing() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        f.store.create(&f.caller, &found, &body).expect("stored");
        let ops = f.fs.log().len();
        // The same length as the first body, so only the bytes differ.
        let (found, other) = vcon(UUID, "other");
        assert_eq!(
            f.store.create(&f.caller, &found, &other),
            Err(StoreError::Conflict)
        );
        only_its_record_synced(&f, ops);
        assert_eq!(
            wraps(&f.store),
            WRAP_RESERVE as i64,
            "the stored vCon's block, nothing more reserved"
        );
        assert_eq!(audit_log(&f.store)[1]["status"], 409);
    }

    #[test]
    fn a_deleted_or_purged_uuid_is_gone_and_writes_nothing() {
        for sql in [
            "INSERT INTO vcon (uuid, current, deleted_at) VALUES (?1, NULL, 1)",
            "INSERT INTO tombstone (uuid, purged_at) VALUES (?1, 1)",
        ] {
            let f = fixture();
            let (found, body) = vcon(UUID, "first");
            f.store
                .conn()
                .execute(sql, [found.uuid.as_bytes()])
                .expect(sql);
            let ops = f.fs.log().len();
            assert_eq!(
                f.store.create(&f.caller, &found, &body),
                Err(StoreError::Gone),
                "{sql}"
            );
            only_its_record_synced(&f, ops);
            assert_eq!(wraps(&f.store), 0, "nothing wrapped");
            assert_eq!(audit_log(&f.store)[0]["status"], 410);
        }
    }

    #[test]
    fn counts_include_hidden_versions_and_held_uuids() {
        let f = fixture();
        let none = Counts {
            versions: 0,
            held: 0,
        };
        assert_eq!(f.store.counts(), Ok(none));
        let (found, old) = stored(&f, "first");
        let (_, newer) = vcon(UUID, "second");
        f.store
            .replace(&f.caller, old, &found, &newer)
            .expect("replaced");
        f.store
            .delete(&f.caller, found.uuid, Retention::Years(7))
            .expect("deleted");
        let (other, body) = vcon("01a07da8-c2bb-83e5-b9a2-279e0d16bc47", "other");
        f.store.create(&f.caller, &other, &body).expect("stored");
        assert_eq!(
            f.store.counts(),
            Ok(Counts {
                versions: 3,
                held: 0
            }),
            "two hidden versions and a live one"
        );
        f.store
            .conn()
            .execute(
                "UPDATE vcon SET hold = 1 WHERE uuid = ?1",
                [found.uuid.as_bytes()],
            )
            .expect("a hold");
        assert_eq!(f.store.counts().map(|c| c.held), Ok(1));
    }

    #[test]
    fn a_negative_wrap_count_is_damage_and_stores_nothing() {
        let f = fixture();
        f.store
            .conn()
            .execute(
                "INSERT INTO key_use (tenant_key_id, wraps) VALUES (?1, -1)",
                [f.store.tenant_key.id().bytes()],
            )
            .expect("a damaged count");
        let (found, body) = vcon(UUID, "first");
        let ops = f.fs.log().len();
        assert_eq!(
            f.store.create(&f.caller, &found, &body),
            Err(StoreError::Io)
        );
        assert_eq!(f.fs.log().len(), ops, "no file written");
    }

    #[test]
    fn a_tenant_key_at_its_wrap_limit_refuses_new_vcons() {
        let f = fixture();
        f.store
            .conn()
            .execute(
                "INSERT INTO key_use (tenant_key_id, wraps) VALUES (?1, ?2)",
                params![f.store.tenant_key.id().bytes(), 1_i64 << 32],
            )
            .expect("at the limit");
        let (found, body) = vcon(UUID, "first");
        let ops = f.fs.log().len();
        assert_eq!(
            f.store.create(&f.caller, &found, &body),
            Err(StoreError::LimitReached)
        );
        only_its_record_synced(&f, ops);
        assert_eq!(audit_log(&f.store)[0]["status"], 503);
    }

    #[test]
    fn a_missing_current_file_is_damage_not_a_conflict() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        f.fs.remove(&f.store.object_file(version)).expect("remove");
        assert_eq!(
            f.store.create(&f.caller, &found, &body),
            Err(StoreError::Damaged)
        );
        assert_eq!(audit_log(&f.store)[1]["status"], 500);
    }

    /// A create of "first" while another create of the uuid, of `other`,
    /// commits between its two looks at the uuid: what it answers, with
    /// the winner's version and the statuses and versions of the log. One
    /// version and one object are left, and both wraps are counted.
    fn overtaken(
        other: &'static str,
    ) -> (Result<Created, StoreError>, VersionId, Vec<(Value, Value)>) {
        let f = Arc::new(fixture());
        let (found, body) = vcon(UUID, "first");
        let won = Arc::new(std::sync::Mutex::new(None));
        let (winner, kept) = (f.clone(), won.clone());
        *f.store.hooks.between.lock().expect("hook") = Some(Box::new(move || {
            let (found, other) = vcon(UUID, other);
            let Ok(Created::New(version)) = winner.store.create(&winner.caller, &found, &other)
            else {
                panic!("the winner stores a new vCon")
            };
            *kept.lock().expect("won") = Some(version);
        }));
        let answer = f.store.create(&f.caller, &found, &body);
        assert_eq!(
            count(&f.store, "SELECT count(*) FROM version"),
            1,
            "{other}: only the winner"
        );
        assert_eq!(
            f.store.objects.list().expect("list").len(),
            1,
            "{other}: the loser's file is gone"
        );
        assert_eq!(
            wraps(&f.store),
            WRAP_RESERVE as i64,
            "{other}: both wraps are counted, in one reserved block"
        );
        let log = audit_log(&f.store)
            .iter()
            .map(|r| (r["status"].clone(), r["version"].clone()))
            .collect();
        let won = won.lock().expect("won").expect("the winner ran");
        (answer, won, log)
    }

    #[test]
    fn a_racing_create_of_other_bytes_that_loses_gets_a_conflict_and_leaves_no_file() {
        let (answer, won, log) = overtaken("second");
        assert_eq!(answer, Err(StoreError::Conflict), "other bytes: refused");
        assert_eq!(
            log,
            [
                (serde_json::json!(201), serde_json::json!(won.to_string())),
                (serde_json::json!(409), Value::Null)
            ],
            "the winner's store, then the refusal"
        );
    }

    /// A client that sends one vCon twice at once is told twice that it is
    /// stored: as when the second comes after the first.
    #[test]
    fn a_racing_create_of_the_same_bytes_that_loses_answers_the_stored_version() {
        let (answer, won, log) = overtaken("first");
        assert_eq!(answer, Ok(Created::Same(won)), "the version that is there");
        assert_eq!(
            log,
            [
                (serde_json::json!(201), serde_json::json!(won.to_string())),
                (serde_json::json!(200), serde_json::json!(won.to_string()))
            ],
            "both are recorded with the one version"
        );
    }

    #[test]
    fn a_create_whose_audit_record_fails_leaves_no_row_and_no_file() {
        let f = fixture();
        // Every audit insert now fails, as a full disk or a broken log would.
        f.store
            .conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'audit fails'); END;",
            )
            .expect("trigger");
        let (found, body) = vcon(UUID, "first");
        assert_eq!(
            f.store.create(&f.caller, &found, &body),
            Err(StoreError::AuditFailed)
        );
        assert_eq!(count(&f.store, "SELECT count(*) FROM version"), 0);
        assert_eq!(count(&f.store, "SELECT count(*) FROM vcon"), 0);
        assert_eq!(f.store.objects.list().expect("list"), Vec::<String>::new());
    }

    #[test]
    fn a_create_whose_commit_outcome_is_unknown_keeps_its_object() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        // The wrap count commits first; the second commit, which adds the
        // rows, is kept and then reported as failed, as a lost connection
        // reports a commit the database made.
        f.store.catalog.fail_commit(2, CommitError::Unknown);
        assert_eq!(
            f.store.create(&f.caller, &found, &body),
            Err(StoreError::Io),
            "a_create_whose_commit_outcome_is_unknown_keeps_its_object: f.store.create(&f.caller, &found, &body)"
        );
        let stored = f
            .store
            .get(&f.caller, found.uuid)
            .expect("the kept row reads");
        assert_eq!(
            stored.body, body,
            "a_create_whose_commit_outcome_is_unknown_keeps_its_object: stored.body"
        );
        assert_eq!(f.store.check(), Ok(Vec::new()), "no row without its object");
        drop(f.open().expect("reopens"));
        assert_eq!(
            f.store.get(&f.caller, found.uuid).map(|s| s.body),
            Ok(body),
            "recovery keeps an object a row names"
        );
    }

    #[test]
    fn a_replace_whose_commit_outcome_is_unknown_keeps_its_object() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let Ok(Created::New(first)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        let (found, second) = vcon(UUID, "second");
        f.store.catalog.fail_commit(2, CommitError::Unknown);
        assert_eq!(
            f.store.replace(&f.caller, first, &found, &second),
            Err(StoreError::Io),
            "a_replace_whose_commit_outcome_is_unknown_keeps_its_object: f.store.replace(&f.caller, first, &found, &second)"
        );
        let stored = f
            .store
            .get(&f.caller, found.uuid)
            .expect("the kept row reads");
        assert_eq!(
            stored.body, second,
            "a_replace_whose_commit_outcome_is_unknown_keeps_its_object: stored.body"
        );
        assert_eq!(f.store.check(), Ok(Vec::new()), "no row without its object");
    }

    #[test]
    fn a_create_whose_commit_rolls_back_leaves_no_object() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        f.store.catalog.fail_commit(2, CommitError::RolledBack);
        assert_eq!(
            f.store.create(&f.caller, &found, &body),
            Err(StoreError::Io),
            "a_create_whose_commit_rolls_back_leaves_no_object: f.store.create(&f.caller, &found, &body)"
        );
        assert_eq!(
            count(&f.store, "SELECT count(*) FROM version"),
            0,
            "a_create_whose_commit_rolls_back_leaves_no_object: count(&f.store, \"SELECT count(*) FROM version\")"
        );
        assert_eq!(
            f.store.objects.list().expect("list"),
            Vec::<String>::new(),
            "a_create_whose_commit_rolls_back_leaves_no_object: f.store.objects.list().expect(\"list\")"
        );
    }

    fn get_entry_status(f: &Fixture) -> Value {
        audit_log(&f.store).last().expect("a record")["status"].clone()
    }

    #[test]
    fn a_stored_vcon_reads_back_byte_for_byte_and_is_recorded() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        let stored = f.store.get(&f.caller, found.uuid).expect("reads");
        assert_eq!(
            stored,
            Stored {
                version,
                form: vcon::Form::Unsigned,
                gzip: false,
                body
            }
        );
        let log = audit_log(&f.store);
        let read = log.last().expect("a record");
        assert_eq!(read["action"], "read");
        assert_eq!(read["status"], 200);
        assert_eq!(read["version"], version.to_string());
        assert_eq!(read["target"], UUID);
    }

    #[test]
    fn a_uuid_never_stored_is_not_found() {
        let f = fixture();
        let (found, _) = vcon(UUID, "first");
        assert_eq!(
            f.store.get(&f.caller, found.uuid),
            Err(StoreError::NotFound)
        );
        assert_eq!(get_entry_status(&f), 404);
    }

    #[test]
    fn a_deleted_or_purged_uuid_is_gone() {
        for sql in [
            "UPDATE vcon SET current = NULL, deleted_at = 1 WHERE uuid = ?1",
            "DELETE FROM vcon WHERE uuid = ?1; INSERT INTO tombstone (uuid, purged_at) VALUES (?1, 1)",
        ] {
            let f = fixture();
            let (found, body) = vcon(UUID, "first");
            f.store.create(&f.caller, &found, &body).expect("stored");
            for statement in sql.split("; ") {
                f.store
                    .conn()
                    .execute(statement, [found.uuid.as_bytes()])
                    .expect(statement);
            }
            assert_eq!(
                f.store.get(&f.caller, found.uuid),
                Err(StoreError::Gone),
                "{sql}"
            );
            assert_eq!(get_entry_status(&f), 410);
        }
    }

    #[test]
    fn a_missing_or_damaged_file_is_a_500_never_an_empty_body() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        let file = f.store.object_file(version);
        let blob = f.fs.read(&file).expect("file");
        f.fs.remove(&file).expect("remove");
        assert_eq!(
            f.store.get(&f.caller, found.uuid),
            Err(StoreError::Damaged),
            "missing"
        );
        assert_eq!(get_entry_status(&f), 500);
        let mut bad = blob.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        f.fs.write_new(&file, &bad).expect("write");
        assert_eq!(
            f.store.get(&f.caller, found.uuid),
            Err(StoreError::Damaged),
            "tampered"
        );
    }

    /// The room is asked for with the stored size, once the vCon is found
    /// and before its object is read: the object here is gone, which a read
    /// that touched it would answer as damage.
    #[test]
    fn a_read_with_no_room_touches_no_object_and_is_recorded_as_unavailable() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        f.fs.remove(&f.store.object_file(version)).expect("remove");
        let asked = std::cell::RefCell::new(Vec::new());
        let none = |bytes: usize| {
            asked.borrow_mut().push(bytes);
            false
        };
        for action in [Action::Read, Action::ReadMasked] {
            assert_eq!(
                f.store
                    .read_as(&f.caller, found.uuid, action, None, &none)
                    .map(drop),
                Err(StoreError::NoRoom),
                "{action:?}"
            );
            assert_eq!(get_entry_status(&f), 503, "{action:?}: the record");
        }
        assert_eq!(asked.take(), [body.len(); 2], "the stored size, each time");
        assert_eq!(
            f.store
                .read_as(&f.caller, Uuid::max(), Action::Read, None, &none)
                .map(drop),
            Err(StoreError::NotFound),
            "one that is not there"
        );
        assert_eq!(asked.take(), [0; 0], "is not asked for");
    }

    /// Makes the failure a read gives.
    pub(super) type Fail = fn() -> ObjectError;

    /// Objects whose every read fails as `fail` makes the failure, and
    /// whose other calls reach `inner`.
    pub(super) struct ReadsFail {
        pub(super) inner: Arc<dyn Objects>,
        pub(super) fail: Fail,
    }

    impl Objects for ReadsFail {
        fn put(&self, version: VersionId, blob: Vec<u8>) -> Result<(), ObjectError> {
            self.inner.put(version, blob)
        }

        fn get(&self, _: VersionId) -> Result<Vec<u8>, ObjectError> {
            Err((self.fail)())
        }

        fn remove(&self, version: VersionId) -> Result<(), ObjectError> {
            self.inner.remove(version)
        }

        fn list(&self) -> Result<Vec<String>, ObjectError> {
            self.inner.list()
        }

        fn remove_name(&self, name: &str) -> Result<(), ObjectError> {
            self.inner.remove_name(name)
        }

        fn sync(&self) -> Result<(), ObjectError> {
            self.inner.sync()
        }
    }

    /// Objects that are read as stored, and a listing that fails.
    struct ListFails {
        inner: Arc<dyn Objects>,
        fail: Fail,
    }

    impl Objects for ListFails {
        fn put(&self, version: VersionId, blob: Vec<u8>) -> Result<(), ObjectError> {
            self.inner.put(version, blob)
        }

        fn get(&self, version: VersionId) -> Result<Vec<u8>, ObjectError> {
            self.inner.get(version)
        }

        fn remove(&self, version: VersionId) -> Result<(), ObjectError> {
            self.inner.remove(version)
        }

        fn list(&self) -> Result<Vec<String>, ObjectError> {
            Err((self.fail)())
        }

        fn remove_name(&self, name: &str) -> Result<(), ObjectError> {
            self.inner.remove_name(name)
        }

        fn sync(&self) -> Result<(), ObjectError> {
            self.inner.sync()
        }
    }

    /// A listing of the objects that the storage fails is the storage's
    /// failure, with its kind, as a read's is; a listing that says no
    /// object has the name, which no listing means, is a failed
    /// examination, not a storage error.
    #[test]
    fn a_listing_the_storage_fails_is_reported_with_its_kind() {
        let cases: [(Fail, ExamineError); 2] = [
            (
                || storage_failed(std::io::ErrorKind::PermissionDenied),
                ExamineError::Objects {
                    kind: std::io::ErrorKind::PermissionDenied,
                    os_error: None,
                },
            ),
            (
                || ObjectError::Missing,
                ExamineError::Failed(StoreError::Io),
            ),
        ];
        for (fail, expected) in cases {
            let mut f = fixture();
            let (found, body) = vcon(UUID, "first");
            f.store.create(&f.caller, &found, &body).expect("stored");
            f.store.objects = Arc::new(ListFails {
                inner: f.store.objects.clone(),
                fail,
            });
            assert_eq!(
                f.store
                    .examine(
                        Retention::Years(7),
                        datetime!(2026-10-23 12:00 UTC),
                        datetime!(2026-10-23 12:00 UTC),
                    )
                    .err(),
                Some(expected),
                "examine fails with the listing's failure"
            );
        }
    }

    /// A storage failure, of the kind the system or the S3 backend gives.
    fn storage_failed(kind: std::io::ErrorKind) -> ObjectError {
        ObjectError::Io(std::io::Error::from(kind))
    }

    /// Only an object the storage says is not there is damage: a read the
    /// storage fails (a disk error, a refused key, no answer in time) is
    /// a failure of the server, in every read that opens a version.
    #[test]
    fn a_read_the_storage_fails_is_io_and_only_a_missing_object_is_damage() {
        let cases: [(Fail, StoreError, &str); 5] = [
            (|| ObjectError::Missing, StoreError::Damaged, "missing"),
            (
                || ObjectError::Io(std::io::Error::from_raw_os_error(libc::EIO)),
                StoreError::Io,
                "EIO",
            ),
            (
                || storage_failed(std::io::ErrorKind::PermissionDenied),
                StoreError::Io,
                "permission denied",
            ),
            (
                || storage_failed(std::io::ErrorKind::ConnectionRefused),
                StoreError::Io,
                "connection refused",
            ),
            (
                || storage_failed(std::io::ErrorKind::TimedOut),
                StoreError::Io,
                "timed out",
            ),
        ];
        for (fail, expected, why) in cases {
            let mut f = fixture();
            let (found, body) = vcon(UUID, "first");
            let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
                panic!("a new vCon")
            };
            f.store.objects = Arc::new(ReadsFail {
                inner: f.store.objects.clone(),
                fail,
            });
            assert_eq!(
                f.store.get(&f.caller, found.uuid),
                Err(expected),
                "{why}: get"
            );
            assert_eq!(get_entry_status(&f), 500, "{why}: get is recorded");
            assert_eq!(
                f.store.create(&f.caller, &found, &body),
                Err(expected),
                "{why}: create of the same body"
            );
            for asked in [None, Some(version)] {
                assert_eq!(
                    f.store.legal_get(&f.caller, found.uuid, asked).err(),
                    Some(expected),
                    "{why}: legal_get {asked:?}"
                );
            }
            let examined = f.store.examine(
                Retention::Years(7),
                datetime!(2026-10-23 12:00 UTC),
                datetime!(2026-10-23 12:00 UTC),
            );
            match expected {
                StoreError::Damaged => assert_eq!(
                    examined.map(|e| e.damaged),
                    Ok(vec![version]),
                    "{why}: examine lists the version"
                ),
                _ => {
                    let ObjectError::Io(failed) = fail() else {
                        panic!("{why}: a storage failure")
                    };
                    assert_eq!(
                        examined.err(),
                        Some(ExamineError::Objects {
                            kind: failed.kind(),
                            os_error: failed.raw_os_error(),
                        }),
                        "{why}: examine fails with the storage's error kind, listing nothing as damaged"
                    );
                }
            }
        }
    }

    /// Collects what the log writes.
    #[derive(Clone, Default)]
    pub(super) struct Capture(pub(super) Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("lock").extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
        type Writer = Capture;

        fn make_writer(&'a self) -> Capture {
            self.clone()
        }
    }

    /// What `run` returns, and the text the log wrote on this thread while
    /// it ran.
    pub(crate) fn logged<T>(run: impl FnOnce() -> T) -> (T, String) {
        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .with_ansi(false)
            .log_internal_errors(false)
            .finish();
        let out = tracing::subscriber::with_default(subscriber, run);
        let log = String::from_utf8(capture.0.lock().expect("lock").clone()).expect("UTF-8");
        (out, log)
    }

    /// The text of a storage failure that names the object's key and a
    /// credential, as a service's message might.
    const LEAKY: &str = "tenants/1111/objects/0e0e AKIAIOSFODNN7EXAMPLE wJalrXUtnFEMI";

    /// A failed read is logged with the failure's kind, and nothing of its
    /// text, the tenant, the uuid or the version, which may name an
    /// object's key or a credential.
    #[test]
    fn a_failed_read_is_logged_by_its_kind_only() {
        let mut f = fixture();
        let (found, body) = vcon(UUID, "first");
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        f.store.objects = Arc::new(ReadsFail {
            inner: f.store.objects.clone(),
            fail: || {
                ObjectError::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    LEAKY,
                ))
            },
        });
        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .with_ansi(false)
            .log_internal_errors(false)
            .finish();
        let read =
            tracing::subscriber::with_default(subscriber, || f.store.get(&f.caller, found.uuid));
        assert_eq!(read, Err(StoreError::Io), "the read fails as Io");
        let log = String::from_utf8(capture.0.lock().expect("lock").clone()).expect("UTF-8");
        assert!(log.contains("WARN"), "a warning: {log}");
        assert!(
            log.contains("kind=permission denied"),
            "the kind is logged: {log}"
        );
        // Each value is named by what it is, so a failure prints no value.
        let version = version.to_string();
        let tenant = TENANT.to_string();
        for (what, value) in [
            ("the error's text", LEAKY),
            ("the object's key", "tenants/1111"),
            ("the access key id", "AKIAIOSFODNN7EXAMPLE"),
            ("the secret key", "wJalrXUtnFEMI"),
            ("the uuid", UUID),
            ("the version id", version.as_str()),
            ("the tenant id", tenant.as_str()),
        ] {
            assert!(!log.contains(value), "{what} is logged");
        }

        // A file's failure carries the system's error number too.
        f.store.objects = Arc::new(ReadsFail {
            inner: f.store.objects.clone(),
            fail: || ObjectError::Io(std::io::Error::from_raw_os_error(libc::EIO)),
        });
        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .with_ansi(false)
            .log_internal_errors(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || f.store.get(&f.caller, found.uuid))
            .expect_err("fails");
        let log = String::from_utf8(capture.0.lock().expect("lock").clone()).expect("UTF-8");
        assert!(
            log.contains(&format!("os_error={}", libc::EIO)),
            "the error number is logged: {log}"
        );
    }

    /// A data key that does not open is damage; a key page the system will
    /// not lock is a failure of the server, not of the stored data.
    #[test]
    fn only_a_wrapped_key_that_does_not_open_is_damage() {
        assert_eq!(
            key_failed(envelope::KeyError::Damaged),
            StoreError::Damaged,
            "a key that does not open"
        );
        assert_eq!(
            key_failed(envelope::KeyError::Memory(
                std::io::Error::from_raw_os_error(libc::ENOMEM)
            )),
            StoreError::Io,
            "a key page that cannot be locked"
        );
    }

    #[test]
    fn a_read_racing_a_delete_never_returns_the_body() {
        let f = Arc::new(fixture());
        let (found, body) = vcon(UUID, "first");
        f.store.create(&f.caller, &found, &body).expect("stored");
        let deleter = f.clone();
        *f.store.hooks.between.lock().expect("hook") = Some(Box::new(move || {
            deleter
                .store
                .conn()
                .execute(
                    "UPDATE vcon SET current = NULL, deleted_at = 1 WHERE uuid = ?1",
                    [found.uuid.as_bytes()],
                )
                .expect("delete");
        }));
        assert_eq!(f.store.get(&f.caller, found.uuid), Err(StoreError::Gone));
        assert_eq!(get_entry_status(&f), 410);
    }

    #[test]
    fn a_read_racing_a_new_version_starts_again_and_returns_the_new_one() {
        let f = Arc::new(fixture());
        let (found, body) = vcon(UUID, "first");
        f.store.create(&f.caller, &found, &body).expect("stored");
        let (_, newer) = vcon(UUID, "newer");
        let version = VersionId::generate();
        let wrapped = f
            .store
            .write_version(found.uuid, version, &newer)
            .expect("written");
        let writer = f.clone();
        *f.store.hooks.between.lock().expect("hook") = Some(Box::new(move || {
            let conn = writer.store.conn();
            conn.execute(
                "INSERT INTO version
                     (version, uuid, form, gzip, size, stored_at, tenant_key_id, wrapped_key)
                 VALUES (?1, ?2, 'unsigned', 0, 0, 0, ?3, ?4)",
                params![
                    version.0,
                    found.uuid.as_bytes(),
                    writer.store.tenant_key.id().bytes(),
                    wrapped
                ],
            )
            .expect("new version");
            conn.execute(
                "UPDATE vcon SET current = ?1 WHERE uuid = ?2",
                params![version.0, found.uuid.as_bytes()],
            )
            .expect("made current");
        }));
        let stored = f.store.get(&f.caller, found.uuid).expect("reads");
        assert_eq!((stored.version, stored.body), (version, newer));
        let reads = audit_log(&f.store)
            .iter()
            .filter(|r| r["action"] == "read")
            .count();
        assert_eq!(reads, 1, "one record for the one request");
    }

    #[test]
    fn every_form_and_the_gzip_flag_read_back_as_stored() {
        use base64::Engine;
        use std::io::Write;
        let f = fixture();
        let uuids = [
            "01a07da8-c2bb-83e5-b9a2-279e0d16bc01",
            "01a07da8-c2bb-83e5-b9a2-279e0d16bc02",
            "01a07da8-c2bb-83e5-b9a2-279e0d16bc03",
        ];
        let (_, unsigned) = vcon(uuids[0], "plain");
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&unsigned).expect("gzip");
        let gzipped = gz.finish().expect("gzip");
        let (_, inner) = vcon(uuids[1], "signed");
        let signed = format!(
            r#"{{"payload": "{}", "signatures": [{{"header": {{"x5c": ["Yw=="]}}, "protected": "eyJhbGciOiJSUzI1NiJ9", "signature": "cw"}}]}}"#,
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(inner)
        )
        .into_bytes();
        let encrypted = format!(
            r#"{{"unprotected": {{"uuid": "{}", "enc": "A256CBC-HS512"}}, "recipients": [{{"header": {{"alg": "RSA-OAEP"}}, "encrypted_key": "aw"}}], "iv": "aXY", "ciphertext": "Y3Q", "tag": "dGFn"}}"#,
            uuids[2]
        )
        .into_bytes();
        let cases = [
            (gzipped, vcon::Form::Unsigned, true),
            (signed, vcon::Form::Signed, false),
            (encrypted, vcon::Form::Encrypted, false),
        ];
        for (body, form, gzip) in cases {
            let found = inspect(&body, None, &Limits::new(1 << 20), &BTreeSet::new())
                .expect("a valid vCon");
            assert_eq!((found.form, found.gzip), (form, gzip));
            f.store.create(&f.caller, &found, &body).expect("stored");
            let stored = f.store.get(&f.caller, found.uuid).expect("reads");
            assert_eq!((stored.form, stored.gzip, stored.body), (form, gzip, body));
        }
    }

    /// Stores `subject` under UUID and returns its version.
    pub(super) fn stored(f: &Fixture, subject: &str) -> (Inspection, VersionId) {
        let (found, body) = vcon(UUID, subject);
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        (found, version)
    }

    #[test]
    fn a_replace_makes_a_new_current_version_and_hides_the_old_one() {
        let f = fixture();
        let (found, old) = stored(&f, "first");
        let (_, newer) = vcon(UUID, "second");
        let version = f
            .store
            .replace(&f.caller, old, &found, &newer)
            .expect("replaced");
        assert_ne!(version, old);
        let stored = f.store.get(&f.caller, found.uuid).expect("reads");
        assert_eq!((stored.version, stored.body), (version, newer));
        let hidden: Option<i64> = f
            .store
            .conn()
            .query_row(
                "SELECT hidden_at FROM version WHERE version = ?1",
                [old.0],
                |r| r.get(0),
            )
            .expect("the old row is kept");
        assert_eq!(
            hidden,
            Some(crate::clock::nanos(datetime!(2026-10-23 12:00 UTC))),
            "the old version is hidden at the replace's time"
        );
        assert!(
            f.fs.read(&f.store.object_file(old)).is_ok(),
            "its file is kept"
        );
        let record = audit_log(&f.store)
            .into_iter()
            .find(|r| r["action"] == "replace")
            .expect("a replace record");
        assert_eq!(
            (record["status"].clone(), record["version"].clone()),
            (200.into(), version.to_string().into())
        );
    }

    #[test]
    fn a_replace_of_a_missing_or_gone_uuid_is_refused() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let any = VersionId([7; 16]);
        assert_eq!(
            f.store.replace(&f.caller, any, &found, &body),
            Err(StoreError::NotFound)
        );
        assert_eq!(get_entry_status(&f), 404);
        let (found, old) = stored(&f, "first");
        f.store
            .conn()
            .execute(
                "UPDATE vcon SET current = NULL, deleted_at = 1 WHERE uuid = ?1",
                [found.uuid.as_bytes()],
            )
            .expect("delete");
        assert_eq!(
            f.store.replace(&f.caller, old, &found, &body),
            Err(StoreError::Gone)
        );
        assert_eq!(get_entry_status(&f), 410);
    }

    #[test]
    fn a_stale_if_match_is_refused_and_writes_nothing() {
        let f = fixture();
        let (found, _) = stored(&f, "first");
        let ops = f.fs.log().len();
        let (_, newer) = vcon(UUID, "second");
        assert_eq!(
            f.store
                .replace(&f.caller, VersionId([7; 16]), &found, &newer),
            Err(StoreError::PreconditionFailed)
        );
        only_its_record_synced(&f, ops);
        assert_eq!(
            wraps(&f.store),
            WRAP_RESERVE as i64,
            "the stored vCon's block, nothing more reserved"
        );
        assert_eq!(get_entry_status(&f), 412);
    }

    #[test]
    fn a_signed_or_encrypted_current_version_is_immutable() {
        use base64::Engine;
        let f = fixture();
        let (found, old) = stored(&f, "first");
        let (_, inner) = vcon(UUID, "signed");
        let signed = format!(
            r#"{{"payload": "{}", "signatures": [{{"header": {{"x5c": ["Yw=="]}}, "protected": "eyJhbGciOiJSUzI1NiJ9", "signature": "cw"}}]}}"#,
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(inner)
        )
        .into_bytes();
        let signed_found =
            inspect(&signed, None, &Limits::new(1 << 20), &BTreeSet::new()).expect("a signed vCon");
        let version = f
            .store
            .replace(&f.caller, old, &signed_found, &signed)
            .expect("an unsigned vCon may be replaced by a signed one");
        let (_, newer) = vcon(UUID, "second");
        let ops = f.fs.log().len();
        assert_eq!(
            f.store.replace(&f.caller, version, &found, &newer),
            Err(StoreError::Immutable)
        );
        only_its_record_synced(&f, ops);
        assert_eq!(get_entry_status(&f), 409);

        let g = fixture();
        let encrypted = format!(
            r#"{{"unprotected": {{"uuid": "{UUID}", "enc": "A256CBC-HS512"}}, "recipients": [{{"header": {{"alg": "RSA-OAEP"}}, "encrypted_key": "aw"}}], "iv": "aXY", "ciphertext": "Y3Q", "tag": "dGFn"}}"#
        )
        .into_bytes();
        let enc_found = inspect(&encrypted, None, &Limits::new(1 << 20), &BTreeSet::new())
            .expect("an encrypted vCon");
        let Ok(Created::New(enc_version)) = g.store.create(&g.caller, &enc_found, &encrypted)
        else {
            panic!("stored")
        };
        assert_eq!(
            g.store.replace(&g.caller, enc_version, &found, &newer),
            Err(StoreError::Immutable)
        );
    }

    #[test]
    fn a_replace_at_the_wrap_limit_is_refused() {
        let mut f = fixture();
        let (found, old) = stored(&f, "first");
        f.store
            .conn()
            .execute("UPDATE key_use SET wraps = ?1", [1_i64 << 32])
            .expect("at the limit");
        // A restart drops the reserve the create left: the replace must
        // reserve, and the key has no wrap left.
        restart(&mut f);
        let (_, newer) = vcon(UUID, "second");
        assert_eq!(
            f.store.replace(&f.caller, old, &found, &newer),
            Err(StoreError::LimitReached)
        );
        assert_eq!(get_entry_status(&f), 503);
    }

    /// The quota of one byte: every new version is past it.
    fn one_byte() -> Quota {
        Quota {
            bytes: Some(1),
            vcons: None,
        }
    }

    // The quota is checked before the wrap, in create and in replace: a
    // write the quota refuses takes no wrap from the reserve and reserves
    // none. So a replace both past its quota and at its key's wrap limit
    // answers 507, not 503.
    #[test]
    fn a_replace_past_its_quota_at_the_wrap_limit_is_refused_for_the_quota() {
        let mut f = fixture();
        let (found, old) = stored(&f, "first");
        f.store
            .conn()
            .execute("UPDATE key_use SET wraps = ?1", [1_i64 << 32])
            .expect("at the limit");
        restart(&mut f);
        let (_, newer) = vcon(UUID, "second");
        let refused = f
            .store
            .replace_within(&f.caller, old, &found, &newer, one_byte());
        assert!(
            matches!(refused, Err(StoreError::OverQuota(_))),
            "the quota answers before the wrap limit, got {refused:?}"
        );
        assert_eq!(get_entry_status(&f), 507, "the record says 507");
    }

    #[test]
    fn a_replace_past_its_quota_reserves_no_wrap() {
        let mut f = fixture();
        let (found, old) = stored(&f, "first");
        // A restart drops the reserve the create left: a replace that took
        // a wrap now would reserve a new block.
        restart(&mut f);
        let before = wraps(&f.store);
        let (_, newer) = vcon(UUID, "second");
        let refused = f
            .store
            .replace_within(&f.caller, old, &found, &newer, one_byte());
        assert!(
            matches!(refused, Err(StoreError::OverQuota(_))),
            "past the quota, got {refused:?}"
        );
        assert_eq!(wraps(&f.store), before, "no wrap was reserved");
        assert_eq!(get_entry_status(&f), 507, "the record says 507");
    }

    #[test]
    fn a_create_past_its_quota_reserves_no_wrap() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let refused = f.store.create_within(&f.caller, &found, &body, one_byte());
        assert!(
            matches!(refused, Err(StoreError::OverQuota(_))),
            "past the quota, got {refused:?}"
        );
        assert_eq!(wraps(&f.store), 0, "no wrap was reserved");
        assert_eq!(get_entry_status(&f), 507, "the record says 507");
    }

    #[test]
    fn of_two_replaces_racing_on_one_version_the_second_to_commit_loses() {
        let f = Arc::new(fixture());
        let (found, old) = stored(&f, "first");
        let winner = f.clone();
        let racer = found.clone();
        *f.store.hooks.between.lock().expect("hook") = Some(Box::new(move || {
            let (_, body) = vcon(UUID, "winner");
            winner
                .store
                .replace(&winner.caller, old, &racer, &body)
                .expect("wins");
        }));
        let (_, body) = vcon(UUID, "loser");
        assert_eq!(
            f.store.replace(&f.caller, old, &found, &body),
            Err(StoreError::PreconditionFailed)
        );
        assert_eq!(
            f.store.objects.list().expect("list").len(),
            2,
            "first and winner only"
        );
        assert_eq!(
            wraps(&f.store),
            WRAP_RESERVE as i64,
            "every wrap counted, in one reserved block"
        );
        assert_eq!(get_entry_status(&f), 412);
    }

    #[test]
    fn two_threads_replacing_with_the_same_if_match_one_wins() {
        let f = Arc::new(fixture());
        let (_, old) = stored(&f, "first");
        let threads: Vec<_> = ["one", "two"]
            .into_iter()
            .map(|subject| {
                let f = f.clone();
                std::thread::spawn(move || {
                    let (found, body) = vcon(UUID, subject);
                    f.store.replace(&f.caller, old, &found, &body)
                })
            })
            .collect();
        let results: Vec<_> = threads
            .into_iter()
            .map(|t| t.join().expect("thread"))
            .collect();
        assert_eq!(
            results.iter().filter(|r| r.is_ok()).count(),
            1,
            "{results:?}"
        );
        assert!(
            results.contains(&Err(StoreError::PreconditionFailed)),
            "{results:?}"
        );
    }

    #[test]
    fn a_replace_whose_audit_record_fails_changes_nothing() {
        let f = fixture();
        let (found, old) = stored(&f, "first");
        f.store
            .conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'audit fails'); END;",
            )
            .expect("trigger");
        let (_, newer) = vcon(UUID, "second");
        assert_eq!(
            f.store.replace(&f.caller, old, &found, &newer),
            Err(StoreError::AuditFailed)
        );
        f.store
            .conn()
            .execute_batch("DROP TRIGGER no_audit")
            .expect("drop trigger");
        assert_eq!(
            f.store.get(&f.caller, found.uuid).expect("reads").version,
            old
        );
        assert_eq!(
            f.store.objects.list().expect("list").len(),
            1,
            "only the first file"
        );
    }

    fn hidden_versions(f: &Fixture) -> i64 {
        count(
            &f.store,
            "SELECT count(*) FROM version WHERE hidden_at IS NOT NULL",
        )
    }

    #[test]
    fn a_deleted_uuid_answers_gone_and_keeps_its_versions_hidden() {
        let f = fixture();
        let (found, old) = stored(&f, "first");
        let (_, newer) = vcon(UUID, "second");
        f.clock.set(datetime!(2026-10-23 13:00 UTC));
        let current = f
            .store
            .replace(&f.caller, old, &found, &newer)
            .expect("replaced");
        f.clock.set(datetime!(2026-10-23 14:00 UTC));
        assert_eq!(
            f.store.delete(&f.caller, found.uuid, Retention::Years(7)),
            Ok(())
        );
        let record = audit_log(&f.store).pop().expect("a record");
        assert_eq!(
            (record["action"].clone(), record["status"].clone()),
            ("delete".into(), 204.into())
        );
        let hidden_at = |version: VersionId| -> i64 {
            f.store
                .conn()
                .query_row(
                    "SELECT hidden_at FROM version WHERE version = ?1",
                    [version.0],
                    |r| r.get(0),
                )
                .expect("hidden")
        };
        assert_eq!(
            hidden_at(old),
            nanos(datetime!(2026-10-23 13:00 UTC)),
            "hidden by the replace"
        );
        assert_eq!(
            hidden_at(current),
            nanos(datetime!(2026-10-23 14:00 UTC)),
            "hidden by the delete"
        );
        assert_eq!(f.store.get(&f.caller, found.uuid), Err(StoreError::Gone));
        let (_, body) = vcon(UUID, "third");
        assert_eq!(
            f.store.create(&f.caller, &found, &body),
            Err(StoreError::Gone)
        );
        assert_eq!(hidden_versions(&f), 2, "both versions hidden");
        assert_eq!(
            f.store.objects.list().expect("list").len(),
            2,
            "files kept for legal reads"
        );
        let (current, deleted_at): (Option<Vec<u8>>, Option<i64>) = f
            .store
            .conn()
            .query_row(
                "SELECT current, deleted_at FROM vcon WHERE uuid = ?1",
                [found.uuid.as_bytes()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("row");
        assert_eq!(current, None);
        assert_eq!(deleted_at, Some(nanos(datetime!(2026-10-23 14:00 UTC))));
    }

    #[test]
    fn deleting_a_deleted_or_purged_uuid_succeeds_again() {
        let f = fixture();
        let (found, _) = stored(&f, "first");
        f.store
            .delete(&f.caller, found.uuid, Retention::Years(7))
            .expect("deleted");
        assert_eq!(
            f.store.delete(&f.caller, found.uuid, Retention::Years(7)),
            Ok(())
        );
        assert_eq!(get_entry_status(&f), 204);
        let g = fixture();
        g.store
            .conn()
            .execute(
                "INSERT INTO tombstone (uuid, purged_at) VALUES (?1, 1)",
                [found.uuid.as_bytes()],
            )
            .expect("purged");
        assert_eq!(
            g.store.delete(&g.caller, found.uuid, Retention::Years(7)),
            Ok(())
        );
        assert_eq!(get_entry_status(&g), 204);
    }

    #[test]
    fn deleting_a_uuid_never_stored_is_not_found() {
        let f = fixture();
        let (found, _) = vcon(UUID, "first");
        assert_eq!(
            f.store.delete(&f.caller, found.uuid, Retention::Years(7)),
            Err(StoreError::NotFound)
        );
        assert_eq!(get_entry_status(&f), 404);
    }

    #[test]
    fn a_hold_does_not_stop_a_delete() {
        let f = fixture();
        let (found, _) = stored(&f, "first");
        f.store
            .conn()
            .execute(
                "UPDATE vcon SET hold = 1 WHERE uuid = ?1",
                [found.uuid.as_bytes()],
            )
            .expect("hold");
        assert_eq!(
            f.store.delete(&f.caller, found.uuid, Retention::Years(7)),
            Ok(())
        );
        assert_eq!(f.store.get(&f.caller, found.uuid), Err(StoreError::Gone));
    }

    #[test]
    fn a_delete_whose_audit_record_fails_changes_nothing() {
        let f = fixture();
        let (found, version) = stored(&f, "first");
        f.store
            .conn()
            .execute_batch(
                "CREATE TEMP TRIGGER no_audit BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'audit fails'); END;",
            )
            .expect("trigger");
        assert_eq!(
            f.store.delete(&f.caller, found.uuid, Retention::Years(7)),
            Err(StoreError::AuditFailed)
        );
        f.store
            .conn()
            .execute_batch("DROP TRIGGER no_audit")
            .expect("drop trigger");
        assert_eq!(
            f.store
                .get(&f.caller, found.uuid)
                .expect("still live")
                .version,
            version
        );
        assert_eq!(hidden_versions(&f), 0);
    }

    #[test]
    fn only_the_optional_catalog_columns_may_be_empty() {
        let f = fixture();
        let conn = f.store.conn();
        let tables: [(&str, &[(&str, &str)]); 8] = [
            (
                "vcon",
                &[
                    ("uuid", "x'01'"),
                    ("current", "x'02'"),
                    ("deleted_at", "1"),
                    ("hold", "0"),
                ],
            ),
            (
                "version",
                &[
                    ("version", "x'02'"),
                    ("uuid", "x'01'"),
                    ("form", "'unsigned'"),
                    ("gzip", "0"),
                    ("size", "1"),
                    ("stored_at", "1"),
                    ("hidden_at", "1"),
                    ("tenant_key_id", "x'03'"),
                    ("wrapped_key", "x'04'"),
                    ("place_file", "x'05'"),
                    ("place_group", "0"),
                    ("place_row", "0"),
                ],
            ),
            (
                "parquet_file",
                &[
                    ("file_id", "x'05'"),
                    ("date", "'2026-10-23'"),
                    ("rows", "1"),
                    ("live_rows", "1"),
                    ("bytes", "1"),
                    ("created_at", "1"),
                    ("unnamed_at", "1"),
                ],
            ),
            ("purge_pending", &[("file_id", "x'05'")]),
            ("manifest", &[("seq", "1"), ("published_at", "1")]),
            ("tombstone", &[("uuid", "x'01'"), ("purged_at", "1")]),
            ("key_use", &[("tenant_key_id", "x'03'"), ("wraps", "1")]),
            (
                "audit",
                &[
                    ("at", "'2026-10-23T12:00Z'"),
                    ("actor", "'cli'"),
                    ("action", "'create'"),
                    ("target", "'x'"),
                    ("version", "'y'"),
                    ("status", "201"),
                    ("count", "1"),
                ],
            ),
        ];
        let may_be_empty: Vec<String> = tables
            .iter()
            .flat_map(|(table, row)| columns_taking_null(&conn, table, row))
            .collect();
        assert_eq!(
            may_be_empty,
            [
                "vcon.current",
                "vcon.deleted_at",
                "version.hidden_at",
                "version.place_file",
                "version.place_group",
                "version.place_row",
                "parquet_file.unnamed_at",
                // A rowid: NULL takes the next number, never a used one.
                "manifest.seq",
                "manifest.published_at",
                "audit.target",
                "audit.version",
                // A record that answers no request has no status.
                "audit.status"
            ]
        );
    }

    #[test]
    fn a_new_stores_objects_directory_survives_a_crash() {
        let f = fixture();
        f.fs.crash();
        assert_eq!(
            f.fs.list(f.dir.path()).expect("list"),
            [std::ffi::OsString::from("objects")]
        );
    }

    #[test]
    fn opening_removes_temporary_and_orphaned_files_and_nothing_else() {
        let mut f = fixture();
        let (found, version) = stored(&f, "first");
        let orphan = VersionId([0x0e; 16]);
        let objects = f.store.objects_dir.clone();
        for name in [
            format!("{orphan}"),
            format!("{orphan}.tmp"),
            format!("{version}.tmp"),
            "notes.txt".to_owned(),
        ] {
            f.fs.write_new(&objects.join(name), b"x").expect("write");
        }
        f.reopen();
        assert_eq!(
            object_names(&f),
            [version.to_string(), "notes.txt".to_owned()],
            "the version's object and the file that is not ours"
        );
        assert_eq!(
            f.store
                .get(&f.caller, found.uuid)
                .expect("still reads")
                .version,
            version
        );
        let log = f.fs.log();
        let last_removal = log
            .iter()
            .rposition(|op| matches!(op, Op::Remove(_)))
            .expect("files were removed");
        assert!(
            log[last_removal..].contains(&Op::SyncDir(objects)),
            "the removals are synced"
        );
    }

    /// A command beside a running server must not take the server's
    /// writes in progress for a crash's leftovers.
    #[test]
    fn opening_beside_a_server_removes_nothing() {
        let f = fixture();
        let (found, version) = stored(&f, "first");
        let orphan = VersionId([0x0e; 16]);
        let objects = f.store.objects_dir.clone();
        let mut written = vec![version.to_string()];
        for name in [
            format!("{orphan}"),
            format!("{orphan}.tmp"),
            format!("{version}.tmp"),
        ] {
            f.fs.write_new(&objects.join(&name), b"x").expect("write");
            written.push(name);
        }
        written.sort();
        let ops = f.fs.log().len();
        let beside = f.open_beside().expect("opens beside");
        assert_eq!(object_names(&f), written, "every file is still there");
        assert!(
            !f.fs.log()[ops..]
                .iter()
                .any(|op| matches!(op, Op::Remove(_))),
            "nothing removed"
        );
        assert_eq!(
            beside.get(&f.caller, found.uuid).expect("reads").version,
            version
        );
    }

    #[test]
    fn opening_checkpoints_the_wal_with_truncation() {
        let mut f = fixture();
        stored(&f, "first");
        let wal = f.dir.path().join("catalog.sqlite-wal");
        assert!(
            std::fs::metadata(&wal).expect("a WAL").len() > 0,
            "the WAL holds the write"
        );
        f.reopen();
        assert_eq!(std::fs::metadata(&wal).expect("a WAL").len(), 0);
    }

    #[test]
    fn check_reports_a_version_whose_file_is_missing() {
        let f = fixture();
        let (_, version) = stored(&f, "first");
        assert_eq!(f.store.check(), Ok(vec![]));
        f.fs.remove(&f.store.object_file(version)).expect("remove");
        assert_eq!(f.store.check(), Ok(vec![version]));
    }

    #[test]
    fn opening_refuses_while_a_reader_stops_the_wal_from_being_truncated() {
        let f = fixture();
        stored(&f, "first");
        let ctx = Context::Tenant { tenant: TENANT };
        let tenant_key = envelope::unwrap(&f.master, &ctx, &f.wrapped).expect("unwraps");
        let catalog_key = envelope::catalog_key(&tenant_key).expect("catalog key");
        let mut reader = catalog::open(&f.dir.path().join("catalog.sqlite"), &catalog_key, "")
            .expect("a second connection");
        let read = reader.transaction().expect("read transaction");
        let _: i64 = read
            .query_row("SELECT count(*) FROM vcon", [], |r| r.get(0))
            .expect("a read holds a snapshot");
        assert!(matches!(f.open(), Err(StoreError::Io)));
        drop(read);
        assert!(f.open().is_ok(), "opens once the reader is done");
    }

    /// The filesystem steps a fresh store's first create makes when nothing
    /// fails (pinned by a_new_vcon_is_written_in_order_and_recorded): the
    /// wrap reservation's sync, make the object's directory, sync the one
    /// that holds it, write, sync, rename, sync the directory, the final
    /// commit's sync.
    pub(super) const WRITE_STEPS: usize = 8;

    /// The steps of a replace after a create, whose wrap comes from the
    /// reserve (pinned by a_replace_is_written_in_order_and_synced): write,
    /// sync, rename, sync the directory, the final commit's sync, which
    /// covers the unsynced first commit too.
    pub(super) const REPLACE_STEPS: usize = 5;

    /// After a restart, no row lacks its file and every file has a row.
    pub(super) fn assert_whole(f: &Fixture, step: usize) {
        assert_eq!(
            f.store.check(),
            Ok(vec![]),
            "a row without its file at step {step}"
        );
        for name in f.store.objects.list().expect("list") {
            let version = VersionId::parse(&name)
                .unwrap_or_else(|| panic!("{name} left over at step {step}"));
            let rows = count(
                &f.store,
                &format!("SELECT count(*) FROM version WHERE hex(version) = upper('{version}')"),
            );
            assert_eq!(rows, 1, "{name} has no row at step {step}");
        }
    }

    /// A second connection to the store's catalog, outside the store, on
    /// which a test makes a trigger that every connection then meets (a
    /// TEMP trigger would hold only for this one).
    pub(super) fn second_connection(f: &Fixture) -> Connection {
        let ctx = Context::Tenant { tenant: TENANT };
        let tenant_key = envelope::unwrap(&f.master, &ctx, &f.wrapped).expect("unwraps");
        let catalog_key = envelope::catalog_key(&tenant_key).expect("catalog key");
        catalog::open(&f.dir.path().join("catalog.sqlite"), &catalog_key, "")
            .expect("second connection")
    }

    fn die_before_commit(f: &Fixture) {
        let other = second_connection(f);
        let fs = f.fs.clone();
        *f.store.hooks.between.lock().expect("hook") = Some(Box::new(move || {
            fs.fail_from(0);
            other
                .execute_batch(
                    "CREATE TRIGGER dead BEFORE INSERT ON audit
                     BEGIN SELECT RAISE(ABORT, 'the process has died'); END;",
                )
                .expect("trigger");
        }));
    }

    pub(super) fn restart(f: &mut Fixture) {
        f.fs.crash();
        f.store
            .conn()
            .execute_batch("DROP TRIGGER IF EXISTS dead")
            .expect("drop trigger");
        f.reopen();
    }

    /// The log a write makes from a fresh fixture when nothing fails.
    fn uncut_log(write: impl Fn(&Fixture)) -> Vec<Op> {
        let f = fixture();
        let ops = f.fs.log().len();
        write(&f);
        f.fs.log()[ops..].to_vec()
    }

    /// A cut at a WAL sync is a failed fdatasync: the request is refused
    /// with Io (its commit's outcome is unknown) and the catalog is
    /// poisoned. With the filesystem working again, a read is still
    /// refused: nothing is answered until the catalog is reopened.
    fn assert_poisoned_at_a_sync(
        f: &Fixture,
        uncut: &[Op],
        step: usize,
        result: Result<(), StoreError>,
    ) {
        if !matches!(uncut.get(step), Some(Op::SyncData(_))) {
            return;
        }
        assert_eq!(result, Err(StoreError::Io), "step {step}: a failed sync");
        f.fs.revive();
        assert_eq!(
            f.store
                .get(&f.caller, Uuid::parse_str(UUID).expect("uuid"))
                .map(|_| ()),
            Err(StoreError::Io),
            "step {step}: poisoned until the catalog is reopened"
        );
    }

    #[test]
    fn a_create_cut_off_at_any_step_leaves_no_vcon_or_the_whole_vcon() {
        let (found, body) = vcon(UUID, "first");
        let uncut = uncut_log(|f| {
            f.store.create(&f.caller, &found, &body).expect("created");
        });
        assert_eq!(
            uncut.len(),
            WRITE_STEPS,
            "every step of a create: {uncut:?}"
        );
        for step in 0..=WRITE_STEPS {
            let mut f = fixture();
            f.fs.fail_from(f.fs.log().len() + step);
            let result = f.store.create(&f.caller, &found, &body);
            assert_eq!(
                result.is_ok(),
                step == WRITE_STEPS,
                "step {step}: {result:?}"
            );
            assert_poisoned_at_a_sync(&f, &uncut, step, result.map(|_| ()));
            restart(&mut f);
            match f.store.get(&f.caller, found.uuid) {
                Ok(stored) => assert_eq!(stored.body, body, "step {step}"),
                Err(StoreError::NotFound) => {
                    assert!(result.is_err(), "acknowledged, then lost, at step {step}")
                }
                other => panic!("half a vCon at step {step}: {other:?}"),
            }
            assert_whole(&f, step);
        }
    }

    #[test]
    fn a_create_cut_off_between_its_file_and_its_commit_leaves_nothing() {
        let mut f = fixture();
        let (found, body) = vcon(UUID, "first");
        die_before_commit(&f);
        assert!(f.store.create(&f.caller, &found, &body).is_err());
        restart(&mut f);
        assert_eq!(
            f.store.get(&f.caller, found.uuid),
            Err(StoreError::NotFound)
        );
        assert_whole(&f, WRITE_STEPS);
    }

    /// A crash between a write's object and its version's commit that
    /// also lost the pending row (the commit that added it): the synced
    /// object outlives the crash, and the restart's recovery, which lists
    /// the objects directory, removes it with no row to go by.
    pub(super) fn cut_with_its_pending_row_lost(f: &mut Fixture) {
        f.fs.crash();
        f.store
            .conn()
            .execute_batch("DROP TRIGGER IF EXISTS dead; DELETE FROM pending_write;")
            .expect("the pending row lost");
        f.reopen();
    }

    /// The store's objects, by name.
    pub(super) fn object_names(f: &Fixture) -> Vec<String> {
        f.store.objects.list().expect("list")
    }

    /// Writes an object into each of the 256 directories and removes it, so
    /// a later write makes no directory and syncs none above its own,
    /// whatever its random id.
    pub(super) fn every_directory(f: &Fixture) {
        for n in 0..=u8::MAX {
            let version = VersionId([n; 16]);
            f.store
                .objects
                .put(version, b"any".to_vec())
                .expect("written");
            f.store.objects.remove(version).expect("removed");
        }
        f.store.objects.sync().expect("synced");
    }

    #[test]
    fn a_create_cut_off_with_its_pending_row_lost_leaves_no_object() {
        let mut f = fixture();
        let (found, body) = vcon(UUID, "first");
        die_before_commit(&f);
        assert!(
            f.store.create(&f.caller, &found, &body).is_err(),
            "the process died before the version's commit"
        );
        f.fs.crash();
        assert_eq!(
            object_names(&f).len(),
            1,
            "the synced object outlives the crash"
        );
        cut_with_its_pending_row_lost(&mut f);
        assert_eq!(
            object_names(&f),
            Vec::<String>::new(),
            "recovery removed the object with no pending row"
        );
        assert_eq!(
            f.store.get(&f.caller, found.uuid),
            Err(StoreError::NotFound),
            "no vCon"
        );
        assert_whole(&f, WRITE_STEPS);
    }

    #[test]
    fn a_replace_cut_off_with_its_pending_row_lost_leaves_only_the_old_object() {
        let mut f = fixture();
        let (found, old) = stored(&f, "first");
        let (_, newer) = vcon(UUID, "second");
        die_before_commit(&f);
        assert!(
            f.store.replace(&f.caller, old, &found, &newer).is_err(),
            "the process died before the version's commit"
        );
        f.fs.crash();
        assert_eq!(
            object_names(&f).len(),
            2,
            "the new synced object outlives the crash"
        );
        cut_with_its_pending_row_lost(&mut f);
        assert_eq!(
            object_names(&f),
            vec![old.to_string()],
            "recovery removed the new object with no pending row"
        );
        assert_eq!(
            f.store.get(&f.caller, found.uuid).map(|s| s.version),
            Ok(old),
            "the old version is current"
        );
        assert_whole(&f, REPLACE_STEPS);
    }

    #[test]
    fn a_replace_cut_off_at_any_step_leaves_the_old_version_or_the_new() {
        let (found, old_body) = vcon(UUID, "first");
        let (_, new_body) = vcon(UUID, "second");
        let uncut = {
            let f = fixture();
            let Ok(Created::New(old)) = f.store.create(&f.caller, &found, &old_body) else {
                panic!("stored")
            };
            every_directory(&f);
            let ops = f.fs.log().len();
            f.store
                .replace(&f.caller, old, &found, &new_body)
                .expect("replaced");
            f.fs.log()[ops..].to_vec()
        };
        assert_eq!(
            uncut.len(),
            REPLACE_STEPS,
            "every step of a replace: {uncut:?}"
        );
        let last_sync = uncut
            .iter()
            .rposition(|op| matches!(op, Op::SyncData(_)))
            .expect("the final commit syncs");
        for step in 0..=REPLACE_STEPS {
            let mut f = fixture();
            let Ok(Created::New(old)) = f.store.create(&f.caller, &found, &old_body) else {
                panic!("stored")
            };
            every_directory(&f);
            f.fs.fail_from(f.fs.log().len() + step);
            let result = f.store.replace(&f.caller, old, &found, &new_body);
            assert_eq!(
                result.is_ok(),
                step == REPLACE_STEPS,
                "step {step}: {result:?}"
            );
            assert_poisoned_at_a_sync(&f, &uncut, step, result.map(|_| ()));
            restart(&mut f);
            let stored = f
                .store
                .get(&f.caller, found.uuid)
                .unwrap_or_else(|e| panic!("step {step}: {e:?}"));
            match result {
                Ok(new) => assert_eq!(
                    (stored.version, stored.body),
                    (new, new_body.clone()),
                    "step {step}"
                ),
                // The final commit's sync failed: its frames were written,
                // so whether it is kept is unknown, and the refusal says
                // so; either whole version is right.
                Err(_) if step == last_sync && stored.version != old => {
                    assert_eq!(stored.body, new_body, "step {step}: the new version whole")
                }
                Err(_) => assert_eq!(
                    (stored.version, stored.body),
                    (old, old_body.clone()),
                    "step {step}"
                ),
            }
            assert_whole(&f, step);
        }
    }

    #[test]
    fn a_replace_cut_off_between_its_file_and_its_commit_keeps_the_old_version() {
        let mut f = fixture();
        let (found, old) = stored(&f, "first");
        let (_, newer) = vcon(UUID, "second");
        die_before_commit(&f);
        assert!(f.store.replace(&f.caller, old, &found, &newer).is_err());
        restart(&mut f);
        assert_eq!(
            f.store.get(&f.caller, found.uuid).expect("reads").version,
            old
        );
        assert_eq!(hidden_versions(&f), 0);
        assert_whole(&f, WRITE_STEPS);
    }

    #[test]
    fn a_delete_cut_off_before_its_commit_leaves_the_vcon_live() {
        let mut f = fixture();
        let (found, version) = stored(&f, "first");
        let other = second_connection(&f);
        other
            .execute_batch(
                "CREATE TRIGGER dead BEFORE INSERT ON audit
                 BEGIN SELECT RAISE(ABORT, 'the process has died'); END;",
            )
            .expect("trigger");
        assert!(
            f.store
                .delete(&f.caller, found.uuid, Retention::Years(7))
                .is_err()
        );
        drop(other);
        restart(&mut f);
        assert_eq!(
            f.store
                .get(&f.caller, found.uuid)
                .expect("still live")
                .version,
            version
        );
        assert_eq!(hidden_versions(&f), 0);
    }

    /// The record of the last request, without its seq and time.
    fn last_record(f: &Fixture) -> (String, Value, Value, Value) {
        let log = audit_log(&f.store);
        let last = log.last().expect("a record");
        (
            last["action"].as_str().expect("an action").to_owned(),
            last["status"].clone(),
            last["version"].clone(),
            last["target"].clone(),
        )
    }

    #[test]
    fn a_reveal_reads_what_a_read_does_and_is_recorded_under_its_part() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        let read = f.store.get(&f.caller, found.uuid).expect("reads");
        for part in Part::ALL {
            let revealed = f.store.reveal(&f.caller, found.uuid, part).expect("reads");
            assert_eq!(revealed, read, "{part:?}");
            assert_eq!(
                last_record(&f),
                (
                    format!("reveal_{}", part.name()),
                    200.into(),
                    version.to_string().into(),
                    UUID.into()
                ),
                "{part:?}"
            );
        }
    }

    #[test]
    fn a_reveal_of_a_uuid_never_stored_is_not_found_and_recorded_as_the_reveal() {
        let f = fixture();
        let (found, _) = vcon(UUID, "first");
        assert_eq!(
            f.store.reveal(&f.caller, found.uuid, Part::Dialog),
            Err(StoreError::NotFound),
            "the answer"
        );
        assert_eq!(
            last_record(&f),
            (
                "reveal_dialog".to_owned(),
                404.into(),
                Value::Null,
                UUID.into()
            ),
            "the record"
        );
    }

    #[test]
    fn a_reveal_of_a_deleted_vcon_is_gone_and_recorded_as_the_reveal() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        f.store.create(&f.caller, &found, &body).expect("stored");
        f.store
            .delete(&f.caller, found.uuid, Retention::Years(7))
            .expect("deleted");
        assert_eq!(
            f.store.reveal(&f.caller, found.uuid, Part::Parties),
            Err(StoreError::Gone),
            "the answer"
        );
        assert_eq!(
            last_record(&f),
            (
                "reveal_parties".to_owned(),
                410.into(),
                Value::Null,
                UUID.into()
            ),
            "the record"
        );
    }

    #[test]
    fn a_reveal_of_a_version_whose_file_is_missing_is_damage_recorded_as_the_reveal() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        let Ok(Created::New(version)) = f.store.create(&f.caller, &found, &body) else {
            panic!("a new vCon")
        };
        f.fs.remove(&f.store.object_file(version)).expect("remove");
        assert_eq!(
            f.store.reveal(&f.caller, found.uuid, Part::All),
            Err(StoreError::Damaged),
            "the answer"
        );
        assert_eq!(
            last_record(&f),
            (
                "reveal_all".to_owned(),
                500.into(),
                version.to_string().into(),
                UUID.into()
            ),
            "the record"
        );
    }

    /// The marker changes one record's action: the reads before and after
    /// a reveal are recorded as the reads they are.
    #[test]
    fn a_read_before_and_after_a_reveal_is_still_recorded_as_a_read() {
        let f = fixture();
        let (found, body) = vcon(UUID, "first");
        f.store.create(&f.caller, &found, &body).expect("stored");
        f.store.get(&f.caller, found.uuid).expect("reads");
        f.store
            .reveal(&f.caller, found.uuid, Part::Subject)
            .expect("reads");
        f.store.get(&f.caller, found.uuid).expect("reads");
        let actions: Vec<String> = audit_log(&f.store)
            .iter()
            .map(|r| r["action"].as_str().expect("an action").to_owned())
            .collect();
        assert_eq!(
            actions,
            ["create", "read", "reveal_subject", "read"],
            "the record"
        );
    }
}
