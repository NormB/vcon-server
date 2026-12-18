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
    if to != "postgres" {
        return Err(refused(format!(
            "catalog move --to {to:?}: this release moves the catalogs to postgres only"
        )));
    }
    #[cfg(feature = "postgres")]
    {
        let Catalogs::Postgres(database) = catalogs else {
            return Err(refused(
                "catalog move --to postgres runs under the configuration the servers will run \
                 under after the move: catalog.backend = \"postgres\", with its \
                 [catalog.postgres] table, and the data directory and bucket of the deployment \
                 to move",
            ));
        };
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

    fn store_io(_: crate::store::StoreError) -> CommandError {
        CommandError::Tenant(crate::tenants::TenantError::Io)
    }

    /// The name the data directory's claim file takes once its catalogs are
    /// in the database.
    pub(super) const MOVED_CLAIM: &str = "storage.claim.moved";

    /// What the operator does after a move.
    pub(super) const AFTER_MOVE: &str = "start the servers with this configuration; the catalogs in \
         the data directory are no longer served, and may be deleted once the database's backup \
         holds them";

    /// The record of the move in an admin log.
    fn record() -> Entry {
        Entry {
            actor: Actor::Cli,
            action: Action::CatalogMove,
            target: Some("postgres".to_owned()),
            version: None,
            status: 200,
        }
    }

    fn master(config: &Config) -> Result<Key, CommandError> {
        Key::load_master(&config.master_key).map_err(CommandError::MasterKey)
    }

    fn opened(e: RegistryError) -> CommandError {
        match e {
            RegistryError::WrongKey => CommandError::WrongMasterKey,
            RegistryError::WrongDatabaseKey => CommandError::WrongDatabaseKey,
            other => CommandError::Open(other),
        }
    }

    /// The refusal when the database's copy is not the data directory's.
    fn differs(what: &str) -> CommandError {
        refused(format!(
            "the copy in the database differs from the data directory: {what}. Nothing was moved: \
             the data directory still holds the bucket prefix's claim, and a server with \
             catalog.backend = \"local\" serves it as before. The database holds the copy: make \
             the database again, run migrate, and run catalog move again"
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
        let registry_rows = source.moved_registry(master_id)?;
        let mut tenants: BTreeMap<[u8; 16], (TenantId, TenantRows)> = BTreeMap::new();
        for tenant in &registry_rows.tenants {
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
        let catalog_key = envelope::catalog_key(&master(config)?)
            .map_err(|_| CommandError::Tenant(crate::tenants::TenantError::Io))?;
        let target = PgRegistry::open(database.clone(), &catalog_key)?;
        empty(database, &target, master_id)?;
        let versions: usize = tenants.values().map(|(_, t)| t.versions.len()).sum();
        let records: usize = registry_rows.log.records.len()
            + tenants
                .values()
                .map(|(_, t)| t.log.records.len())
                .sum::<usize>();
        let mut report = serde_json::json!({
            "to": "postgres",
            "tenants": tenants.len(),
            "versions": versions,
            "audit_records": records,
        });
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
        compare(&source, &copy, &registry_rows, &tenants, master_id)?;
        // The claim moves.
        source.record_alone(&record())?;
        retire(dir)?;
        keep(database, &claim_id)?;
        copy.record_alone(&record())?;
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

    /// Compares the database's copy with the data directory's catalogs:
    /// every row, and every kept version's plaintext, read through each.
    fn compare(
        source: &Tenants,
        copy: &Tenants,
        registry: &RegistryRows,
        tenants: &BTreeMap<[u8; 16], (TenantId, TenantRows)>,
        master: crate::ids::KeyId,
    ) -> Result<(), CommandError> {
        let held = copy.moved_registry(master)?;
        if let Some(what) = registry.differs(&held) {
            return Err(differs(&format!("the registry: {what}")));
        }
        for (id, rows) in tenants.values() {
            let id = *id;
            let theirs = copy.store(id)?;
            let held = theirs.moved_rows().map_err(store_io)?;
            if let Some(what) = rows.differs(&held) {
                return Err(differs(&format!("tenant {id}: {what}")));
            }
            let ours = source.store(id)?;
            for version in &rows.versions {
                let a = ours.moved_body(version.uuid, version.version);
                let b = theirs.moved_body(version.uuid, version.version);
                match (a, b) {
                    (Ok(a), Ok(b)) if a == b => {}
                    (Err(_), _) => {
                        return Err(refused(format!(
                            "tenant {id}: a kept version cannot be read from the data \
                             directory's catalog and the bucket; run check with \
                             catalog.backend = \"local\". Nothing was moved: the data directory \
                             is still in charge. The database holds the copy: make the database \
                             again, run migrate, and run catalog move again"
                        )));
                    }
                    _ => return Err(differs(&format!("tenant {id}: a kept version's bytes"))),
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
                copy.record_alone(&record())?;
            }
        }
        report["next"] = AFTER_MOVE.into();
        line(out, &report)
    }
}
