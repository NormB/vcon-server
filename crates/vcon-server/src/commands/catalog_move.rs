// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server catalog move --to postgres`: the registry and every
//! tenant's catalog copied from the data directory into the PostgreSQL
//! database the configuration names, compared, and only then the bucket
//! prefix's claim moved to the database.
//!
//! The steps, each of which a run cut off anywhere leaves safe:
//!
//! 1. Refusals, before anything is written: the database must be empty
//!    (migrated, with no tenant, key, user, record or claim), the data
//!    directory must hold catalogs and have claimed the bucket prefix, and
//!    no tenant may have pack files. `--dry-run` stops after them.
//! 2. The copy: the registry in one transaction, then each tenant's
//!    catalog. The data directory is only read.
//! 3. The comparison: every row read back out of the database against the
//!    data directory's, and every kept version read through both, byte for
//!    byte. A difference stops the move, and the data directory stays in
//!    charge; the database then holds a copy, which a second run refuses,
//!    so it is made again first.
//! 4. The claim moves: the move is recorded in the data directory's admin
//!    log, its claim file is renamed to `storage.claim.moved`, so no
//!    server serves it again from the data directory, and the database
//!    keeps the claim. The move is recorded in the database's admin log. A
//!    run cut off in this step is finished by the next run, which finds
//!    the renamed file.
//!
//! Nothing is deleted: the data directory's catalogs stay where they were.

use std::io::Write;

use super::CommandError;
use crate::backend::Catalogs;
use crate::config::Config;

/// The refusal of a move, with `why`.
fn refused(why: impl Into<String>) -> CommandError {
    CommandError::CatalogMove(why.into())
}

/// Runs `catalog move --to <to>`, alone, with `catalogs` reached.
#[cfg_attr(
    not(feature = "postgres"),
    expect(
        unused_variables,
        reason = "a build without PostgreSQL support refuses the move before it reads anything"
    )
)]
pub(crate) fn run(
    config: &Config,
    catalogs: &Catalogs,
    to: &str,
    dry_run: bool,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    if to != "postgres" && to != "local" {
        return Err(refused(format!(
            "catalog move --to {to:?}: the catalogs move to postgres or to local"
        )));
    }
    #[cfg(feature = "postgres")]
    {
        let Catalogs::Postgres(database) = catalogs else {
            return Err(refused(format!(
                "catalog move --to {to} runs under the configuration with catalog.backend = \
                 \"postgres\", its [catalog.postgres] table naming the database, and the data \
                 directory and bucket of the deployment"
            )));
        };
        if to == "local" {
            return to_local::run(config, database, dry_run, out);
        }
        to_postgres::run(config, database, dry_run, out)
    }
    #[cfg(not(feature = "postgres"))]
    Err(refused(
        "catalog move: this build has no PostgreSQL support (the cargo feature postgres)",
    ))
}

#[cfg(feature = "postgres")]
mod to_postgres {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::Arc;

    use super::refused;
    use crate::audit::{Action, Actor, Entry};
    use crate::backend::moving::{RegistryRows, TenantRows};
    use crate::backend::postgres::{Database, PgCatalog, PgClaim, PgRegistry};
    use crate::backend::s3::claim::{self, Home};
    use crate::backend::{Catalogs, ObjectPlace};
    use crate::clock::SystemClock;
    use crate::commands::{CommandError, line};
    use crate::config::Config;
    use crate::envelope::{self, Key};
    use crate::fs::{Fs, OsFs};
    use crate::ids::TenantId;
    use crate::tenants::{RegistryError, Tenants};

    pub(super) fn store_io(_: crate::store::StoreError) -> CommandError {
        CommandError::Tenant(crate::tenants::TenantError::Io)
    }

    /// The name the data directory's claim file takes once its catalogs are
    /// in the database.
    pub(super) const MOVED_CLAIM: &str = "storage.claim.moved";

    /// What the operator does after a move.
    pub(super) const AFTER_MOVE: &str = "start the servers with this configuration; the catalogs in \
         the data directory are no longer served, and may be deleted once the database's backup \
         holds them";

    /// The record of a move `to` postgres or local in an admin log.
    pub(super) fn record(to: &str) -> Entry {
        Entry {
            actor: Actor::Cli,
            action: Action::CatalogMove,
            target: Some(to.to_owned()),
            version: None,
            status: 200,
        }
    }

    /// The master key: a registry in PostgreSQL keeps its root in the
    /// master key file only, which configuration loading holds to.
    pub(super) fn master(config: &Config) -> Result<Key, CommandError> {
        let path = config.master_key.as_deref().ok_or_else(|| {
            CommandError::KeyBackend(
                "catalog move needs the root key in the master key file (key_wrap.backend = \"file\")"
                    .to_owned(),
            )
        })?;
        Key::load_master(path).map_err(CommandError::MasterKey)
    }

    pub(super) fn opened(e: RegistryError) -> CommandError {
        match e {
            RegistryError::WrongKey => CommandError::WrongMasterKey,
            RegistryError::WrongDatabaseKey => CommandError::WrongDatabaseKey,
            other => CommandError::Open(other),
        }
    }

    /// The tenants' rows, by id.
    pub(super) type TenantMap = BTreeMap<[u8; 16], (TenantId, TenantRows)>;

    /// Every row of the deployment `source` opened: its registry's and
    /// each tenant's. A tenant with pack files is refused.
    pub(super) fn rows_of(
        source: &Tenants,
        master: crate::ids::KeyId,
    ) -> Result<(RegistryRows, TenantMap), CommandError> {
        let registry = source.moved_registry(master)?;
        let mut tenants = TenantMap::new();
        for tenant in &registry.tenants {
            let rows = source.store(tenant.id)?.moved_rows().map_err(store_io)?;
            if rows.packs != 0 || rows.versions.iter().any(|v| v.place.is_some()) {
                return Err(refused(format!(
                    "tenant {} has packed versions ([storage.parquet]); this release does not \
                     move pack files",
                    tenant.id
                )));
            }
            tenants.insert(tenant.id.0, (tenant.id, rows));
        }
        Ok((registry, tenants))
    }

    /// The line a move `to` prints: what it moves.
    pub(super) fn report_of(
        to: &str,
        registry: &RegistryRows,
        tenants: &TenantMap,
    ) -> serde_json::Value {
        let versions: usize = tenants.values().map(|(_, t)| t.versions.len()).sum();
        let records: usize = registry.log.records.len()
            + tenants
                .values()
                .map(|(_, t)| t.log.records.len())
                .sum::<usize>();
        serde_json::json!({
            "to": to,
            "tenants": tenants.len(),
            "versions": versions,
            "audit_records": records,
        })
    }

    /// What a move to postgres that stops before the claim moves says.
    const STAYS: &str = "Nothing was moved: the data directory still holds the bucket prefix's \
         claim, and a server with catalog.backend = \"local\" serves it as before. The database \
         holds the copy: make the database again, run migrate, and run catalog move again";

    /// The refusal when the copy is not the source's, with `stays`
    /// saying what is still in charge and what to do.
    fn differs(what: &str, stays: &str) -> CommandError {
        refused(format!(
            "the copy differs from what it was copied from: {what}. {stays}"
        ))
    }

    pub(super) fn run(
        config: &Config,
        database: &Arc<Database>,
        dry_run: bool,
        out: &mut dyn std::io::Write,
    ) -> Result<(), CommandError> {
        let dir = config.data_dir.as_path();
        let claim_file = claim::read_file(dir).map_err(CommandError::Storage)?;
        let moved = moved_claim(dir)?;
        if let (None, Some(id)) = (&claim_file, &moved) {
            return finish(config, database, id, dry_run, out);
        }
        if moved.is_some() {
            return Err(refused(format!(
                "the data directory holds both {} and {MOVED_CLAIM}: a server claimed the bucket \
                 prefix for the data directory again after a move; the operator decides which \
                 catalogs are kept",
                claim::FILE
            )));
        }
        if !dir.join("server.sqlite").exists() {
            return Err(refused(format!(
                "the data directory {} holds no catalogs to move (no server.sqlite)",
                dir.display()
            )));
        }
        let Some(claim_id) = claim_file else {
            return Err(refused(
                "the data directory has not claimed the bucket prefix, so its objects are not in \
                 the bucket: run storage move-objects with catalog.backend = \"local\" first",
            ));
        };
        // The data directory's deployment, as a server of it would open it,
        // with no recovery: the move removes nothing.
        let objects = crate::backend::objects_for(&config.storage, dir, &Catalogs::Local)
            .map_err(CommandError::Storage)?;
        let ObjectPlace::S3(s3) = &objects else {
            return Err(refused(
                "catalog.backend = \"postgres\" keeps the objects in a bucket (storage.objects = \
                 \"s3\")",
            ));
        };
        let s3 = s3.clone();
        let master_id = master(config)?.id();
        let source = Tenants::open_beside_in(
            dir,
            master(config)?,
            Arc::new(OsFs),
            Arc::new(SystemClock),
            objects,
            &Catalogs::Local,
        )
        .map_err(opened)?;
        let (registry_rows, tenants) = rows_of(&source, master_id)?;
        let catalog_key = envelope::catalog_key(&master(config)?)
            .map_err(|_| CommandError::Tenant(crate::tenants::TenantError::Io))?;
        let target = PgRegistry::open(database.clone(), &catalog_key)?;
        empty(database, &target, master_id)?;
        let mut report = report_of("postgres", &registry_rows, &tenants);
        if dry_run {
            report["dry_run"] = true.into();
            report["next"] = "run catalog move --to postgres without --dry-run".into();
            return line(out, &report);
        }
        // The copy.
        target.load_moved(&registry_rows, master_id)?;
        drop(target);
        for (id, rows) in tenants.values() {
            let id = *id;
            let key = source.store(id)?.catalog_key().map_err(store_io)?;
            PgCatalog::load_moved(database.clone(), id, &key, rows).map_err(|_| {
                refused(format!(
                    "tenant {id}'s catalog cannot be written to the database. Nothing was moved: \
                     the data directory is still in charge. The database holds part of a copy: \
                     make the database again, run migrate, and run catalog move again"
                ))
            })?;
        }
        // The comparison, on the database's deployment opened as a server
        // beside another would open it: no recovery, nothing removed.
        let copy = Tenants::open_beside_in(
            dir,
            master(config)?,
            Arc::new(OsFs),
            Arc::new(SystemClock),
            ObjectPlace::S3(s3),
            &Catalogs::Postgres(database.clone()),
        )
        .map_err(opened)?;
        compare(&source, &copy, &registry_rows, &tenants, master_id, STAYS)?;
        // The claim moves.
        source.record_alone(&record("postgres"))?;
        retire(dir)?;
        keep(database, &claim_id)?;
        copy.record_alone(&record("postgres"))?;
        report["moved"] = true.into();
        report["next"] = AFTER_MOVE.into();
        line(out, &report)
    }

    /// The claim id in the data directory's renamed claim file, if there
    /// is one.
    fn moved_claim(dir: &Path) -> Result<Option<String>, CommandError> {
        let path = dir.join(MOVED_CLAIM);
        match std::fs::read_to_string(&path) {
            Ok(text) => claim::parse_id(&text)
                .map(|id| Some(id.to_owned()))
                .ok_or_else(|| {
                    refused(format!(
                        "{} does not hold a claim id (32 hexadecimal digits)",
                        path.display()
                    ))
                }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(refused(format!("{}: {e}", path.display()))),
        }
    }

    /// Refuses unless the database holds nothing a deployment writes.
    fn empty(
        database: &Arc<Database>,
        target: &PgRegistry,
        master: crate::ids::KeyId,
    ) -> Result<(), CommandError> {
        use crate::backend::Registry;
        let rows: RegistryRows = target.moved_rows(master)?;
        let catalogs = PgCatalog::present(database)
            .map_err(|_| CommandError::Tenant(crate::tenants::TenantError::Io))?;
        let claimed = PgClaim(database.clone())
            .read()
            .map_err(CommandError::Storage)?;
        if rows.tenants.is_empty()
            && rows.keys.is_empty()
            && rows.users.is_empty()
            && rows.log.records.is_empty()
            && rows.deployment.is_none()
            && rows.servers.is_empty()
            && catalogs.is_empty()
            && claimed.is_none()
        {
            return Ok(());
        }
        Err(refused(
            "the database is not empty: it holds tenants, keys, users, audit records or a claim \
             of a bucket prefix. A move copies into a database that only migrate has written: \
             make the database again and run migrate. Nothing was written",
        ))
    }

    /// Compares the copy with the catalogs it was copied from: every row,
    /// and every kept version's plaintext, read through each. A refusal
    /// ends with `stays`.
    pub(super) fn compare(
        source: &Tenants,
        copy: &Tenants,
        registry: &RegistryRows,
        tenants: &TenantMap,
        master: crate::ids::KeyId,
        stays: &str,
    ) -> Result<(), CommandError> {
        let held = copy.moved_registry(master)?;
        if let Some(what) = registry.differs(&held) {
            return Err(differs(&format!("the registry: {what}"), stays));
        }
        for (id, rows) in tenants.values() {
            let id = *id;
            let theirs = copy.store(id)?;
            let held = theirs.moved_rows().map_err(store_io)?;
            if let Some(what) = rows.differs(&held) {
                return Err(differs(&format!("tenant {id}: {what}"), stays));
            }
            let ours = source.store(id)?;
            for version in &rows.versions {
                let a = ours.moved_body(version.uuid, version.version);
                let b = theirs.moved_body(version.uuid, version.version);
                match (a, b) {
                    (Ok(a), Ok(b)) if a == b => {}
                    (Err(_), _) => {
                        return Err(refused(format!(
                            "tenant {id}: a kept version cannot be read from the catalog it is \
                             copied from and the bucket; run check on it. {stays}"
                        )));
                    }
                    _ => {
                        return Err(differs(
                            &format!("tenant {id}: a kept version's bytes"),
                            stays,
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Renames the data directory's claim file to [`MOVED_CLAIM`],
    /// durably: from here no server serves the data directory's catalogs.
    fn retire(dir: &Path) -> Result<(), CommandError> {
        let failed =
            |e: std::io::Error| refused(format!("{}: {e}", dir.join(claim::FILE).display()));
        OsFs.rename(&dir.join(claim::FILE), &dir.join(MOVED_CLAIM))
            .map_err(failed)?;
        OsFs.sync_dir(dir).map_err(failed)
    }

    /// Keeps `id` as the database's claim of the bucket prefix.
    fn keep(database: &Arc<Database>, id: &str) -> Result<(), CommandError> {
        let kept = PgClaim(database.clone())
            .keep(id)
            .map_err(CommandError::Storage)?;
        if kept != id {
            return Err(refused(
                "the database holds a claim of another bucket prefix; the move is not finished",
            ));
        }
        Ok(())
    }

    /// Finishes a move whose copy was compared and whose data directory's
    /// claim was renamed: the database keeps the claim, and the move is
    /// recorded there. A move finished already is reported as moved.
    fn finish(
        config: &Config,
        database: &Arc<Database>,
        id: &str,
        dry_run: bool,
        out: &mut dyn std::io::Write,
    ) -> Result<(), CommandError> {
        let held = PgClaim(database.clone())
            .read()
            .map_err(CommandError::Storage)?;
        let mut report = serde_json::json!({ "to": "postgres", "moved": true });
        match held {
            Some(held) if held == id => {}
            Some(_) => {
                return Err(refused(
                    "the database holds a claim of another bucket prefix than the one the data \
                     directory gave up; the move cannot be finished on this database",
                ));
            }
            None if dry_run => {
                report["moved"] = false.into();
                report["dry_run"] = true.into();
                report["next"] = "run catalog move --to postgres without --dry-run to finish \
                                  the move"
                    .into();
                return line(out, &report);
            }
            None => {
                let catalog_key = envelope::catalog_key(&master(config)?)
                    .map_err(|_| CommandError::Tenant(crate::tenants::TenantError::Io))?;
                let registry = PgRegistry::open(database.clone(), &catalog_key)?;
                let rows = {
                    use crate::backend::Registry;
                    registry.moved_rows(master(config)?.id())?
                };
                drop(registry);
                if rows.tenants.is_empty() && rows.log.records.is_empty() {
                    return Err(refused(
                        "the data directory gave up its claim for a move, and this database \
                         holds no copy: run catalog move against the database it was moved to",
                    ));
                }
                keep(database, id)?;
                let objects = crate::backend::objects_for(
                    &config.storage,
                    &config.data_dir,
                    &Catalogs::Postgres(database.clone()),
                )
                .map_err(CommandError::Storage)?;
                let copy = Tenants::open_beside_in(
                    &config.data_dir,
                    master(config)?,
                    Arc::new(OsFs),
                    Arc::new(SystemClock),
                    objects,
                    &Catalogs::Postgres(database.clone()),
                )
                .map_err(opened)?;
                copy.record_alone(&record("postgres"))?;
            }
        }
        report["next"] = AFTER_MOVE.into();
        line(out, &report)
    }
}

/// `catalog move --to local`: the database's registry and catalogs copied
/// into the configuration's data directory, which holds none, compared,
/// and then the bucket prefix given to the data directory.
///
/// The claim moves in three durable steps: the data directory keeps a new
/// claim id in `storage.claim.moving`; the bucket's claim object is
/// written over with it, so no server on the database serves the prefix
/// again; the file is renamed to `storage.claim`, so a server on the data
/// directory serves it. A run cut off after the first step finds the
/// bucket still the database's: servers on the database may have written
/// since, so the copy is not trusted, and the run is refused until the
/// data directory's copy is removed. A run cut off after the second step is
/// finished by the next run.
#[cfg(feature = "postgres")]
mod to_local {
    use std::path::Path;
    use std::sync::Arc;

    use super::refused;
    use super::to_postgres::{compare, master, opened, record, report_of, rows_of, store_io};
    use crate::backend::postgres::{Database, PgClaim};
    use crate::backend::s3::S3;
    use crate::backend::s3::claim::{self, Home};
    use crate::backend::{Catalogs, ObjectPlace};
    use crate::clock::SystemClock;
    use crate::commands::{CommandError, line};
    use crate::config::Config;
    use crate::envelope;
    use crate::fs::{Fs, OsFs};
    use crate::tenants::Tenants;

    /// The data directory's claim while the bucket's moves to it.
    const MOVING_CLAIM: &str = "storage.claim.moving";

    /// What the operator does after a move.
    const AFTER_MOVE: &str = "remove the [catalog] and [catalog.postgres] tables from the \
         configuration and start the servers; the database's catalogs are no longer served, and \
         may be dropped once a backup of the data directory holds them";

    /// What a move to local that stops before the bucket's claim moves
    /// says.
    const STAYS: &str = "Nothing was moved: the database still holds the bucket prefix, and its \
         servers serve it as before. The data directory holds the copy: remove server.sqlite, \
         tenants/ and storage.claim.moving from it, and run catalog move again";

    fn failed(path: &Path) -> impl Fn(std::io::Error) -> CommandError + '_ {
        move |e| refused(format!("{}: {e}", path.display()))
    }

    /// Writes `id` as the file `name` in `dir`, durably.
    fn write_claim(dir: &Path, name: &str, id: &str) -> Result<(), CommandError> {
        let path = dir.join(name);
        let tmp = dir.join(format!("{name}.tmp"));
        match OsFs.remove(&tmp) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(failed(&tmp)(e)),
            _ => {}
        }
        OsFs.write_new(&tmp, format!("{id}\n").as_bytes())
            .map_err(failed(&tmp))?;
        OsFs.sync_file(&tmp).map_err(failed(&tmp))?;
        OsFs.rename(&tmp, &path).map_err(failed(&path))?;
        OsFs.sync_dir(dir).map_err(failed(dir))
    }

    /// The claim id in the file `name` of `dir`, if there is one.
    fn read_claim(dir: &Path, name: &str) -> Result<Option<String>, CommandError> {
        let path = dir.join(name);
        match std::fs::read_to_string(&path) {
            Ok(text) => claim::parse_id(&text)
                .map(|id| Some(id.to_owned()))
                .ok_or_else(|| {
                    refused(format!(
                        "{} does not hold a claim id (32 hexadecimal digits)",
                        path.display()
                    ))
                }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(failed(&path)(e)),
        }
    }

    /// The bucket the configuration names, reached with no claim settled.
    fn bucket(config: &Config) -> Result<Arc<S3>, CommandError> {
        let crate::config::ObjectStore::S3(settings) = &config.storage.objects else {
            return Err(refused(
                "catalog.backend = \"postgres\" keeps the objects in a bucket (storage.objects = \
                 \"s3\")",
            ));
        };
        crate::backend::s3::client_for(settings, "storage.s3").map_err(CommandError::Storage)
    }

    pub(super) fn run(
        config: &Config,
        database: &Arc<Database>,
        dry_run: bool,
        out: &mut dyn std::io::Write,
    ) -> Result<(), CommandError> {
        let dir = config.data_dir.as_path();
        if let Some(id) = read_claim(dir, MOVING_CLAIM)? {
            return finish(config, dir, &id, dry_run, out);
        }
        // A move finished already: the bucket is the data directory's.
        if let Some(id) = claim::read_file(dir).map_err(CommandError::Storage)?
            && dir.join("server.sqlite").exists()
            && bucket(config)?
                .read_claim()
                .map_err(|e| refused(format!("the bucket's claim cannot be read: {e}")))?
                .as_deref()
                == Some(id.as_str())
        {
            return line(
                out,
                &serde_json::json!({ "to": "local", "moved": true, "next": AFTER_MOVE }),
            );
        }
        let held: Vec<&str> = [
            "server.sqlite",
            "tenants",
            // A root key left by a registry under a key backend: the copy,
            // under the master key file, would not open beside it.
            crate::tenants::ROOT_FILE,
            claim::FILE,
            "storage.claim.moved",
        ]
        .into_iter()
        .filter(|name| dir.join(name).exists())
        .collect();
        if !held.is_empty() {
            return Err(refused(format!(
                "the data directory {} holds catalogs or a claim ({}): a move to local writes \
                 into a data directory that holds neither. Remove them, once a backup holds \
                 them, and run catalog move again. Nothing was written",
                dir.display(),
                held.join(", ")
            )));
        }
        let Some(claim_id) = PgClaim(database.clone())
            .read()
            .map_err(CommandError::Storage)?
        else {
            return Err(refused(
                "the database holds no claim of a bucket prefix, so no server has served it: \
                 there is nothing to move",
            ));
        };
        // The database's deployment, as a server beside another opens it:
        // no recovery, nothing removed.
        let objects = crate::backend::objects_for(
            &config.storage,
            dir,
            &Catalogs::Postgres(database.clone()),
        )
        .map_err(CommandError::Storage)?;
        let ObjectPlace::S3(s3) = &objects else {
            return Err(refused(
                "catalog.backend = \"postgres\" keeps the objects in a bucket (storage.objects = \
                 \"s3\")",
            ));
        };
        let s3 = s3.clone();
        let master_id = master(config)?.id();
        let source = Tenants::open_beside_in(
            dir,
            master(config)?,
            Arc::new(OsFs),
            Arc::new(SystemClock),
            objects,
            &Catalogs::Postgres(database.clone()),
        )
        .map_err(opened)?;
        let (registry_rows, tenants) = rows_of(&source, master_id)?;
        let mut report = report_of("local", &registry_rows, &tenants);
        if dry_run {
            report["dry_run"] = true.into();
            report["next"] = "run catalog move --to local without --dry-run".into();
            return line(out, &report);
        }
        // The copy.
        let copied = |what: String| {
            refused(format!(
                "{what} cannot be written to the data directory. {STAYS}"
            ))
        };
        let catalog_key = envelope::catalog_key(&master(config)?)
            .map_err(|_| CommandError::Tenant(crate::tenants::TenantError::Io))?;
        crate::backend::local::LocalRegistry::load_moved(
            dir,
            catalog_key,
            &registry_rows,
            master_id,
        )
        .map_err(|_| copied("the registry".to_owned()))?;
        for (id, rows) in tenants.values() {
            let key = source.store(*id)?.catalog_key().map_err(store_io)?;
            crate::backend::local::load_moved_tenant(dir, *id, key, rows)
                .map_err(|_| copied(format!("tenant {id}'s catalog")))?;
        }
        let copy = Tenants::open_beside_in(
            dir,
            master(config)?,
            Arc::new(OsFs),
            Arc::new(SystemClock),
            ObjectPlace::S3(s3.clone()),
            &Catalogs::Local,
        )
        .map_err(opened)?;
        compare(&source, &copy, &registry_rows, &tenants, master_id, STAYS)?;
        // The claim moves.
        source.record_alone(&record("local"))?;
        let new_id = claim::new_id();
        write_claim(dir, MOVING_CLAIM, &new_id)?;
        s3.replace_claim(&claim_id, &new_id).map_err(|e| {
            refused(format!(
                "the bucket's claim cannot be given to the data directory: {e}. Nothing was \
                 moved: the database is still in charge. The data directory holds the copy: \
                 remove server.sqlite, tenants/ and {MOVING_CLAIM} from it, and run catalog \
                 move again"
            ))
        })?;
        settle(dir)?;
        copy.record_alone(&record("local"))?;
        report["moved"] = true.into();
        report["next"] = AFTER_MOVE.into();
        line(out, &report)
    }

    /// Renames the moving claim to the data directory's claim, durably.
    fn settle(dir: &Path) -> Result<(), CommandError> {
        OsFs.rename(&dir.join(MOVING_CLAIM), &dir.join(claim::FILE))
            .map_err(failed(dir))?;
        OsFs.sync_dir(dir).map_err(failed(dir))
    }

    /// Finishes a move whose data directory holds the moving claim `id`:
    /// when the bucket's claim is `id`, the bucket moved, and the file
    /// becomes the data directory's claim. When it is not, the switch never
    /// happened, and the copy is not trusted.
    fn finish(
        config: &Config,
        dir: &Path,
        id: &str,
        dry_run: bool,
        out: &mut dyn std::io::Write,
    ) -> Result<(), CommandError> {
        let bucket_claim = bucket(config)?
            .read_claim()
            .map_err(|e| refused(format!("the bucket's claim cannot be read: {e}")))?;
        if bucket_claim.as_deref() != Some(id) {
            return Err(refused(format!(
                "a move to local stopped before the bucket's claim moved, and the database's \
                 servers may have written since: the copy is not trusted. {STAYS}"
            )));
        }
        let mut report = serde_json::json!({ "to": "local", "moved": true });
        if dry_run {
            report["moved"] = false.into();
            report["dry_run"] = true.into();
            report["next"] =
                "run catalog move --to local without --dry-run to finish the move".into();
            return line(out, &report);
        }
        settle(dir)?;
        let copy = Tenants::open_beside_in(
            dir,
            master(config)?,
            Arc::new(OsFs),
            Arc::new(SystemClock),
            ObjectPlace::S3(bucket(config)?),
            &Catalogs::Local,
        )
        .map_err(opened)?;
        copy.record_alone(&record("local"))?;
        report["next"] = AFTER_MOVE.into();
        line(out, &report)
    }
}
