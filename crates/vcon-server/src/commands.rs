// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The commands other than `serve`: tenants, keys and the audit logs. Each
//! takes the data directory as its work shares it, opens the registry with
//! recovery when it runs alone and without when it may run beside a server,
//! and prints what the matching admin route answers: one JSON object a
//! line.

use std::fmt;
use std::io::{self, Write};
use std::sync::Arc;

use crate::access::{Scope, Scopes};
use crate::audit::server::Standing;
use crate::audit::{Actor, AuditError};
use crate::backend;
use crate::clock::{Clock, SystemClock};
use crate::config::{Config, StorageError};
use crate::datadir::{self, LockError, Sharing, Work};
use crate::envelope::{Key, KeyError};
use crate::fs::OsFs;
use crate::ids::{KeyId, TenantId, UserId};
use crate::key_wrap::blob::BackendKind;
use crate::key_wrap::transit::Transit;
use crate::key_wrap::{Backend as _, BackendWrap, FileWrap, KeyWrap, Root, RootError};
use crate::retention::Retention;
use crate::roles::{Role, Roles};
use crate::store::ExamineError;
use crate::tenants::{
    self, BackupError, Identity, KeyLife, OpenFailure, OpensWith, RegistryError, Removal,
    TenantError, TenantExamination, Tenants, Unexamined, UserError,
};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// A command, as written on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    TenantCreate {
        name: String,
        retention: Option<String>,
    },
    TenantList,
    /// `retention` is a period, or `default` for the server's.
    TenantSetRetention {
        id: String,
        retention: String,
    },
    TenantRemove {
        id: String,
        force: bool,
        override_holds: bool,
    },
    /// `metadata` is `none`, `counts` or `full`.
    TenantSetMetadata {
        id: String,
        metadata: String,
    },
    /// Changes a tenant's own limits, each (name, text) as a flag gave it:
    /// a number, `none` for no limit, or `default` for the server's. With
    /// no change, prints the limits and the tenant's usage.
    TenantLimits {
        id: String,
        change: Vec<(String, String)>,
    },
    /// Counts a tenant's usage again from its rows and keeps the count as
    /// its counter.
    TenantRecount {
        id: String,
    },
    /// Sets the roles a membership in the tenant may be given; `roles`
    /// None removes the cap.
    TenantSetRoleCap {
        id: String,
        roles: Option<Vec<String>>,
    },
    /// Prints the tenant's role cap.
    TenantRoleCap {
        id: String,
    },
    /// Moves every tenant's sealed objects from the data directory to the
    /// bucket `storage.objects = "s3"` names. Runs only while no server
    /// does.
    StorageMoveObjects,
    /// Writes the tenant's kept versions as Parquet files to `to`, a
    /// directory or an `s3://bucket/prefix`, beside a running server.
    /// `since` and `until` are RFC 3339 times; `omit_names` leaves out the
    /// columns that hold names and numbers.
    ExportParquet {
        tenant: String,
        to: String,
        since: Option<String>,
        until: Option<String>,
        omit_names: bool,
    },
    KeyCreate {
        owner: Owner,
        label: String,
        /// When the key expires: by default, in a number of days, or never.
        life: KeyLife,
    },
    KeyList {
        tenant: Option<String>,
    },
    KeyRevoke {
        id: String,
    },
    /// Makes a user. `identity` is the issuer and subject an identity
    /// provider knows the user by; None makes a local account.
    UserAdd {
        label: String,
        identity: Option<(String, String)>,
    },
    UserList,
    UserDeactivate {
        id: String,
    },
    /// Gives a user roles in a tenant, or the operator role.
    MembershipGrant {
        user: String,
        place: Place,
    },
    /// Takes roles from a user's membership; with no role named, all of
    /// them.
    MembershipRevoke {
        user: String,
        place: Place,
    },
    AuditExport {
        log: Log,
        since: Option<i64>,
    },
    /// Checks an audit log against its leaves and signed checkpoints, and
    /// names the first record that breaks it.
    AuditVerify(audit_verify::Request),
    /// Reports what a restore from an earlier backup undid in a tenant, from
    /// an export of its log taken before the restore, and with `apply` runs
    /// the missing erasures again. Runs only while no server does.
    AuditErasuresMissing(restore::Request),
    /// Rotates a tenant's key.
    RekeyTenant {
        id: String,
    },
    /// Rotates the master key to the one in `new_master`; with
    /// `to_backend`, moves the registry root to the backend it names: the
    /// master key file `new_master` (`file`), or the transit engine of
    /// Vault or OpenBao its `[key_wrap.<kind>]` table names.
    RekeyMaster {
        new_master: Option<std::path::PathBuf>,
        to_backend: Option<String>,
        /// Go on although sealed backups need the old root.
        acknowledge_backups: bool,
    },
    /// Examines every tenant and reports what needs attention.
    Check,
    /// Reads every stored vCon again under this release's rules, and with
    /// `apply` stores the 0.5.0 rewrite of each unsigned 0.4.0 one. Runs
    /// only while no server does.
    Recheck(recheck::Request),
    /// Writes a consistent copy of the data directory to `to`, which must
    /// not exist, beside a running server.
    Backup {
        to: std::path::PathBuf,
    },
    /// Writes the data directory into one sealed file or stream, beside a
    /// running server.
    SealBackup {
        to: std::path::PathBuf,
        how: sealing::Sealing,
    },
    /// Seals files that other programs made, such as a dump of the catalog
    /// database.
    SealFiles {
        to: std::path::PathBuf,
        how: sealing::Sealing,
        source: sealing::Source,
    },
    /// Moves the registry and every tenant's catalog between the data
    /// directory and the PostgreSQL database the configuration names
    /// (`to` is `postgres` or `local`), compares them, and moves the bucket
    /// prefix's claim; with `dry_run`, only its refusals run. Runs only
    /// while no server does.
    CatalogMove {
        to: String,
        dry_run: bool,
    },
}

/// Whose key `key create` makes. An operator key's scopes are `admin`
/// when the command names none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    Tenant { id: String, scopes: Vec<String> },
    Operator { scopes: Vec<String> },
}

/// Where a membership is: in a tenant, with the roles the command names,
/// or as an operator, whose one role the command does not name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Tenant { id: String, roles: Vec<String> },
    Operator,
}

/// Which audit log `audit export` writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Log {
    Tenant(String),
    Admin,
}

impl Command {
    /// The work this command does in the data directory.
    pub fn work(&self) -> Work {
        match self {
            Command::TenantCreate { .. } => Work::TenantCreate,
            Command::TenantList => Work::TenantList,
            Command::TenantSetRetention { .. } => Work::TenantSetRetention,
            Command::TenantRemove { .. } => Work::TenantRemove,
            Command::TenantSetMetadata { .. } => Work::TenantSetMetadata,
            Command::TenantLimits { .. } => Work::TenantLimits,
            Command::TenantRecount { .. } => Work::TenantRecount,
            Command::TenantSetRoleCap { .. } => Work::TenantSetRoleCap,
            Command::TenantRoleCap { .. } => Work::TenantRoleCap,
            Command::ExportParquet { .. } => Work::ExportParquet,
            Command::StorageMoveObjects => Work::StorageMoveObjects,
            Command::KeyCreate { .. } => Work::KeyCreate,
            Command::KeyList { .. } => Work::KeyList,
            Command::KeyRevoke { .. } => Work::KeyRevoke,
            Command::UserAdd { .. } => Work::UserAdd,
            Command::UserList => Work::UserList,
            Command::UserDeactivate { .. } => Work::UserDeactivate,
            Command::MembershipGrant { .. } => Work::MembershipGrant,
            Command::MembershipRevoke { .. } => Work::MembershipRevoke,
            Command::AuditExport { .. } => Work::AuditExport,
            Command::AuditVerify(_) => Work::AuditVerify,
            Command::AuditErasuresMissing(_) => Work::AuditErasuresMissing,
            Command::RekeyTenant { .. } => Work::RekeyTenant,
            Command::RekeyMaster { .. } => Work::RekeyMaster,
            Command::Check => Work::Check,
            Command::Recheck(_) => Work::Recheck,
            Command::Backup { .. } | Command::SealBackup { .. } | Command::SealFiles { .. } => {
                Work::Backup
            }
            Command::CatalogMove { .. } => Work::CatalogMove,
        }
    }
}

/// Why a command did not complete.
#[derive(Debug)]
pub enum CommandError {
    DataDir(LockError),
    MasterKey(KeyError),
    /// The key backend that holds the root key, or the one a move goes to,
    /// cannot be used; the text says why.
    KeyBackend(String),
    /// `rekey master` was given flags that do not go together; the text
    /// says which it needs.
    RekeyFlags(&'static str),
    /// server.sqlite was made under another master key.
    WrongMasterKey,
    /// The registry in the catalog database was made under another master
    /// key.
    WrongDatabaseKey,
    /// A period that is neither like 7y, 18m or 90d nor, where allowed,
    /// `default`.
    BadPeriod(String),
    Tenant(TenantError),
    /// The registry could not be opened.
    Open(RegistryError),
    /// No key has this id.
    UnknownKey,
    /// A user or membership command was refused.
    User(UserError),
    /// The output could not be written.
    Output(io::Error),
    /// The new master key is the one already in use.
    SameMasterKey,
    /// `--to-backend` names a key backend this release does not move keys
    /// to.
    BackendLater(BackendKind),
    /// `--to-backend` names no key backend.
    NoSuchBackend(String),
    /// `check` found this many problems; its report says which.
    CheckFound(usize),
    /// `recheck` found this many vCons that break a rule or wait to be
    /// migrated; its report says which.
    RecheckFound(usize),
    /// A key of `[decryption]` cannot be used.
    Decryption(String),
    /// `audit erasures-missing` found this many things a restore undid and
    /// that are still undone; its report says which.
    RestoreUndid(usize),
    /// The exported log `audit erasures-missing` reads cannot be read.
    LogFile {
        path: std::path::PathBuf,
        why: String,
    },
    /// No record of the exported log is in the tenant's log as restored.
    NoSharedRecord,
    Backup(BackupError),
    /// The storage the configuration names cannot be used.
    Storage(StorageError),
    /// Not `none`, `counts` or `full`.
    BadLevel(String),
    /// Not an RFC 3339 time.
    BadTime(String),
    /// Neither a directory nor an `s3://bucket/prefix`.
    BadTarget(String),
    /// An `s3://` target with no `[export.s3]` or `[storage.s3]` table, or
    /// in a build without S3.
    NoS3,
    Export(crate::export::ExportError),
    /// Moving a tenant's objects to the bucket stopped; what was moved
    /// stays moved, and running the command again moves the rest.
    Move {
        tenant: TenantId,
        why: String,
    },
    /// The file `convert` reads cannot be read.
    VconFile {
        path: std::path::PathBuf,
        why: String,
    },
    /// `convert` was given a vCon it does not migrate.
    Convert(vcon::migrate::MigrateError),
    /// `catalog move` refused, or stopped, and why.
    CatalogMove(String),
    /// `audit verify` found the log broken; its report says where.
    AuditBroken(crate::audit::verify::Break),
    /// A file `audit verify` reads is not `what`.
    VerifyFile {
        path: std::path::PathBuf,
        what: &'static str,
        why: String,
    },
    /// `audit verify` was asked for what it cannot check, and why.
    AuditVerify(String),
    /// A backup was not sealed, and why.
    NotSealed(Box<sealing::NotSealed>),
    /// A command on sealed backups failed.
    Sealed(sealed::SealedError),
    /// This many sealed backups need the root key `rekey master` replaces.
    NeedOldRoot(usize),
}

impl From<sealed::SealedError> for CommandError {
    fn from(e: sealed::SealedError) -> CommandError {
        CommandError::Sealed(e)
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::DataDir(e) => write!(f, "{e}"),
            CommandError::MasterKey(KeyError::Refused(why)) => {
                write!(f, "the master key cannot be read: {why}")
            }
            CommandError::MasterKey(e) => write!(f, "the master key cannot be read: {e:?}"),
            CommandError::KeyBackend(why) => write!(f, "the key backend cannot be used: {why}"),
            CommandError::RekeyFlags(why) => f.write_str(why),
            CommandError::Open(e) => write!(
                f,
                "the registry cannot be opened: {}",
                crate::tenants::with_causes(e)
            ),
            CommandError::WrongMasterKey | CommandError::Tenant(TenantError::WrongKey) => {
                f.write_str("the master key is not the one server.sqlite was made under")
            }
            CommandError::WrongDatabaseKey => f.write_str(crate::tenants::WRONG_DATABASE_KEY),
            CommandError::CatalogMove(why) => f.write_str(why),
            CommandError::AuditBroken(broken) => write!(
                f,
                "the audit log breaks at place {}{}: {}; see its report",
                broken.n,
                broken
                    .seq
                    .map_or_else(String::new, |seq| format!(", record {seq}")),
                broken.kind.as_str()
            ),
            CommandError::VerifyFile { path, what, why } => {
                write!(f, "{} is not {what}: {why}", path.display())
            }
            CommandError::AuditVerify(why) => f.write_str(why),
            CommandError::BadPeriod(text) => write!(
                f,
                "{text:?} is not a period such as 7y, 18m or 90d (or, for set-retention, default)"
            ),
            CommandError::UnknownKey => f.write_str("no key has this id"),
            CommandError::User(e) => f.write_str(match e {
                UserError::CliOnly => "only the command line may do this",
                UserError::BadLabel => {
                    "a user label is 1 to 128 characters, with no control characters and no space at either end"
                }
                UserError::BadIdentity => {
                    "an issuer is an https:// URL of at most 255 bytes with no query or fragment, and a subject is 1 to 255 ASCII characters with no space at either end"
                }
                UserError::IdentityTaken => "an active user has this issuer and subject",
                UserError::NoUser => "no user has this id",
                UserError::Deactivated => "the user is deactivated",
                UserError::NoTenant => "no tenant has this id",
                UserError::Closing => "the tenant is being removed",
                UserError::BadRoles => {
                    "a tenant membership's roles are one or more of reader, producer, records, legal, auditor and tenant-admin; an operator membership holds operator alone"
                }
                UserError::OverCap => "a role named is outside the tenant's role cap",
                UserError::BadCap => {
                    "a role cap is one or more of reader, producer, records, legal, auditor and tenant-admin"
                }
                UserError::NoMembership => "the user has no such membership",
                UserError::Registry(_) => "the data could not be read or written",
            }),
            CommandError::Output(e) => write!(f, "the output could not be written: {e}"),
            CommandError::SameMasterKey => {
                f.write_str("the new master key is the one already in use")
            }
            CommandError::BackendLater(kind) => write!(
                f,
                "--to-backend {kind}: this release moves the keys only to a master key file \
                 (--to-backend file) or to the transit engine of HashiCorp Vault or OpenBao \
                 (vault-transit, openbao-transit)"
            ),
            CommandError::NoSuchBackend(name) => write!(
                f,
                "--to-backend {name} is not a key backend: file, aws-kms, gcp-kms, \
                 azure-key-vault, vault-transit, openbao-transit or pkcs11"
            ),
            CommandError::CheckFound(n) => write!(f, "check found {n} problem(s); see its report"),
            CommandError::RecheckFound(n) => write!(
                f,
                "recheck found {n} vCon(s) that break a rule or wait to be migrated; see its report"
            ),
            CommandError::Decryption(why) => f.write_str(why),
            CommandError::RestoreUndid(n) => write!(
                f,
                "{n} thing(s) the restore undid are still undone; see the report"
            ),
            CommandError::LogFile { path, why } => write!(
                f,
                "the exported log {} cannot be read: {why}",
                path.display()
            ),
            CommandError::NoSharedRecord => f.write_str(
                "no record of the exported log is in the tenant's log as restored: name the \
                 tenant whose log was exported, or give --since",
            ),
            CommandError::Storage(e) => write!(f, "the storage cannot be used: {e}"),
            CommandError::BadLevel(text) => write!(
                f,
                "{text:?} is not a metadata level: none, counts or full"
            ),
            CommandError::BadTime(text) => write!(
                f,
                "{text:?} is not an RFC 3339 time such as 2026-11-05T00:00:00Z"
            ),
            CommandError::BadTarget(text) => write!(
                f,
                "{text:?} is not a directory or an s3://bucket/prefix"
            ),
            CommandError::NoS3 => f.write_str(
                "an s3:// target needs an [export.s3] or [storage.s3] table, in a build with the s3 feature",
            ),
            CommandError::Export(e) => write!(f, "{e}"),
            CommandError::Move { tenant, why } => write!(
                f,
                "moving tenant {tenant}'s objects to the bucket stopped: {why}; what moved stays \
                 moved, and running storage move-objects again moves the rest"
            ),
            CommandError::VconFile { path, why } => {
                write!(f, "the vCon file {} cannot be read: {why}", path.display())
            }
            CommandError::Convert(e) => write!(f, "the vCon is not converted: {e}"),
            CommandError::NotSealed(e) => e.fmt(f),
            CommandError::Sealed(e) => e.fmt(f),
            CommandError::NeedOldRoot(n) => write!(
                f,
                "{n} sealed backup(s) open only with the root key this would replace, or may need \
                 it; the lines above name them. Nothing was changed. Keep the old key until the last of them \
                 is destroyed, or give them up on purpose; then run it again with \
                 --acknowledge-backups"
            ),
            CommandError::Backup(BackupError::DoesNotOpen(why)) => write!(
                f,
                "the backup was made but does not open, so it was removed: {why}"
            ),
            CommandError::Backup(e) => f.write_str(match e {
                BackupError::Exists => {
                    "the backup's path already exists; a backup is written to a new directory"
                }
                BackupError::KeptChanging => {
                    "tenants were removed or versions purged during each try; try again"
                }
                BackupError::Io => "the backup could not be written, or the data could not be read",
                BackupError::AuditFailed => "the audit record could not be written",
                BackupError::NoFileBackup => tenants::NO_FILE_BACKUP,
                BackupError::DoesNotOpen(_) => "the backup does not open",
            }),
            CommandError::Tenant(TenantError::UnknownSchema(version)) => write!(
                f,
                "the tenant's catalog is at schema version {version}, which this build does not \
                 know: a newer build upgraded it; run that build or a newer one"
            ),
            CommandError::Tenant(TenantError::BadLimit(why)) => write!(f, "{why}"),
            CommandError::Tenant(e) => f.write_str(match e {
                TenantError::NotFound => "no tenant has this id",
                TenantError::NameTaken => "another tenant has this name",
                TenantError::BadName => {
                    "a tenant name is 1 to 128 characters, with no control characters and no space at either end"
                }
                TenantError::BadLabel => {
                    "a key's label is 1 to 128 characters, with no control characters and no space at either end"
                }
                TenantError::HoldsVcons => "the tenant holds vCons; add --force to remove them too",
                TenantError::UnderHold => {
                    "a vCon of the tenant is under a legal hold; only --override-holds removes it"
                }
                TenantError::BadScopes => {
                    "a tenant key's scopes are one or more of write, read, delete, legal, audit and tenant_admin, each named once; an operator key holds one of admin, metrics and inventory"
                }
                TenantError::BadExpiry => {
                    "a key expires in 1 to 365 days, or never where keys.no_expiry allows it"
                }
                TenantError::LimitReached => {
                    "the master key has wrapped all the tenant keys it may; run rekey master"
                }
                TenantError::AuditFailed => "the audit record could not be written",
                TenantError::RolledBack => {
                    "the tenant's audit log is behind the newest server checkpoint: its catalog \
                     was put back from an older copy; vcon-server check names it"
                }
                TenantError::Closing => "the tenant is being removed",
                TenantError::Busy => {
                    "a transaction in the catalog database kept the tenant busy, so it was not removed; run the command again"
                }
                TenantError::CliOnly => "only the command line may do this",
                TenantError::BadSetting(_) => {
                    "a setting's name or value is not one the tenant may set"
                }
                TenantError::WrongKey | TenantError::BadLimit(_) => unreachable!("matched above"),
                TenantError::NoFileBackup => {
                    "the registry is kept in PostgreSQL, which this backend does not copy into a file; back up the catalog database with pg_dump"
                }
                TenantError::UnknownSchema(_) => unreachable!("matched above"),
                TenantError::Io => "the data could not be read or written",
            }),
        }
    }
}

/// Runs `command` against the data directory `config` names, writing its
/// answer to `out`.
/// `vcon-server migrate`: makes or brings up to date the schema of the
/// catalogs `config` names, and prints what it did. On PostgreSQL it uses
/// no data directory and no master key. In the data directory it runs
/// alone, as a server does not run beside it, and brings server.sqlite and
/// each tenant's catalog to this build's schema, one line each.
///
/// # Errors
///
/// [`CommandError::Storage`] when this build has no PostgreSQL support or
/// the database's migration was refused; for the data directory, the
/// errors of a command that runs alone.
pub fn migrate(config: &Config, out: &mut dyn Write) -> Result<(), CommandError> {
    if matches!(config.catalog, crate::config::CatalogStore::Local) {
        return migrate_data_dir(config, out);
    }
    let done = backend::migrate_for_command(&config.catalog).map_err(CommandError::Storage)?;
    line(out, &done)
}

/// `migrate` on the catalogs in the data directory. Each catalog is first
/// opened as `check` opens it, which reads its schema version and writes
/// nothing, and then as a command alone opens it, which migrates it in one
/// transaction.
fn migrate_data_dir(config: &Config, out: &mut dyn Write) -> Result<(), CommandError> {
    let _lock = datadir::lock(&config.data_dir, Sharing::Alone).map_err(CommandError::DataDir)?;
    let objects =
        backend::objects_for(&config.storage, &config.data_dir, &backend::Catalogs::Local)
            .map_err(CommandError::Storage)?;
    // The key is read for each open, as it is not copied in memory.
    let opened = |check: bool| -> Result<Tenants, CommandError> {
        let open = if check {
            Tenants::open_to_check_in
        } else {
            Tenants::open_unrecovered_in
        };
        let tenants = open(
            &config.data_dir,
            load_root(config)?,
            Arc::new(OsFs),
            Arc::new(SystemClock),
            objects.clone(),
            &backend::Catalogs::Local,
        )
        .map_err(|e| match e {
            RegistryError::WrongKey => CommandError::WrongMasterKey,
            other => CommandError::Open(other),
        })?;
        // Nothing for `check`, which recovers nothing.
        tenants
            .recover_alone(config.audit.anchor.as_deref())
            .map_err(CommandError::Open)?;
        Ok(tenants)
    };
    let to = crate::catalog::SCHEMA_VERSION;
    let registry_from = match opened(true) {
        Ok(_) => to,
        Err(CommandError::Open(RegistryError::Failed { step, path, source })) => {
            match source.downcast_ref() {
                Some(crate::catalog::CatalogError::Older { from, .. }) => *from,
                _ => {
                    return Err(CommandError::Open(RegistryError::Failed {
                        step,
                        path,
                        source,
                    }));
                }
            }
        }
        Err(e) => return Err(e),
    };
    // Opened alone, server.sqlite is migrated; the tenants' catalogs are
    // read only once it is, as their keys are in it.
    drop(opened(false)?);
    let behind = opened(true)?.catalogs_behind()?;
    let tenants = opened(false)?;
    let said = |catalog: serde_json::Value, from: i64| {
        serde_json::json!({
            "catalog": catalog,
            "migrated": from != to,
            "from": from,
            "to": to,
        })
    };
    line(
        out,
        &said(serde_json::json!("server.sqlite"), registry_from),
    )?;
    for (id, from) in behind {
        drop(tenants.store(id)?);
        line(out, &said(serde_json::json!(id.to_string()), from))?;
    }
    Ok(())
}

/// `vcon-server convert <file>`: prints, as one line, the 0.5.0 vCon that
/// the unsigned 0.4.0 vCon in `file` becomes (`vcon::migrate`), read within
/// the configuration's inflation limit and supported extensions, with
/// `updated_at` set to now, since converting it modifies it (core-05
/// 4.1.6). It opens no data directory and no catalog, so it changes
/// nothing stored.
///
/// # Errors
///
/// [`CommandError::VconFile`] when `file` cannot be read, and
/// [`CommandError::Convert`] when the vCon is not migrated: nothing is
/// printed for either.
pub fn convert(
    config: &Config,
    file: &std::path::Path,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    let body = std::fs::read(file).map_err(|e| CommandError::VconFile {
        path: file.to_owned(),
        why: e.to_string(),
    })?;
    let limits = vcon::read::Limits::new(config.inflated_limit);
    let new = vcon::migrate::to_0_5_0(&body, &limits, &config.supported_critical)
        .map_err(CommandError::Convert)?;
    let new = updated_now(&new, time::OffsetDateTime::now_utc());
    out.write_all(&new)
        .and_then(|()| out.write_all(b"\n"))
        .map_err(CommandError::Output)
}

/// `vcon`, a vCon `vcon::migrate` wrote, with its `updated_at` set to
/// `now`, in UTC to the second; the other members as they were.
pub(crate) fn updated_now(vcon: &[u8], now: time::OffsetDateTime) -> Vec<u8> {
    let Ok(serde_json::Value::Object(mut members)) = serde_json::from_slice(vcon) else {
        return vcon.to_vec();
    };
    let stamp = now
        .replace_nanosecond(0)
        .unwrap_or(now)
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    members.insert("updated_at".to_owned(), stamp.into());
    serde_json::Value::Object(members).to_string().into_bytes()
}

pub fn run(config: &Config, command: &Command, out: &mut dyn Write) -> Result<(), CommandError> {
    // An export in files is checked with no data directory, key or
    // catalog.
    if let Command::AuditVerify(request) = command
        && request.files.is_some()
    {
        return audit_verify::files(request, out);
    }
    if matches!(command, Command::Backup { .. }) {
        crate::stderr::line(&format!("vcon-server: {}", sealing::plain(config)?));
    }
    let sharing = command.work().sharing();
    let _lock = datadir::lock(&config.data_dir, sharing).map_err(CommandError::DataDir)?;
    let root = load_root(config)?;
    // With the catalogs in PostgreSQL the command holds the locks of its
    // kind on the database, as it holds the data directory's: beside a
    // server, or alone.
    let catalogs = backend::catalog_for(&config.catalog, sharing).map_err(CommandError::Storage)?;
    run_and_give_up(config, command, root, &catalogs, out)
}

/// The holder of the root key the configuration names ([`Root::load`]).
fn load_root(config: &Config) -> Result<Root, CommandError> {
    Root::load(config).map_err(|e| match e {
        RootError::MasterKey(e) => CommandError::MasterKey(e),
        RootError::Backend(why) => CommandError::KeyBackend(why),
    })
}

/// Runs `command` on `catalogs`, and then gives up the command's locks on
/// the catalog database, done or refused, while the connections still
/// answer: the next command or server finds the database free at once.
pub(crate) fn run_and_give_up(
    config: &Config,
    command: &Command,
    root: impl Into<Root>,
    catalogs: &backend::Catalogs,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    let done = run_on(config, command, root.into(), catalogs, out);
    catalogs.give_up_locks();
    done
}

/// Whether `command` opens the registry and its tenants as a command
/// beside a server does: without start-up recovery, and with each tenant
/// catalog's commits synced inside COMMIT (Durability::Beside). A command
/// beside a running server must not run recovery: it would take the
/// server's work in progress for a crash's leftovers. Nor does `check`,
/// which reports what recovery would remove. Every other command holds
/// the data directory alone and opens as a server does, recovery and the
/// group sync of each tenant's commits included.
pub(crate) fn opens_beside(command: &Command) -> bool {
    command.work().sharing() == Sharing::Beside || matches!(command, Command::Check)
}

/// [`run`], with the data directory locked and the catalogs reached.
fn run_on(
    config: &Config,
    command: &Command,
    root: Root,
    catalogs: &backend::Catalogs,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    // A master rotation renames over server.sqlite, so nothing may hold it
    // open: it runs before the registry is opened.
    if let Command::RekeyMaster {
        new_master,
        to_backend,
        acknowledge_backups,
    } = command
    {
        if let Some(old) = sealing::root_of(&root, config) {
            sealing::needing_old_root(config, &old, *acknowledge_backups, out)?;
        }
        return rekey_master(
            config,
            root,
            new_master.as_deref(),
            to_backend.as_deref(),
            catalogs,
            out,
        );
    }
    // The move opens both deployments itself.
    if let Command::CatalogMove { to, dry_run } = command {
        return catalog_move::run(config, catalogs, to, *dry_run, out);
    }
    // Refused before anything is opened or claimed: a PostgreSQL catalog
    // has no objects in a data directory to move.
    if matches!(command, Command::StorageMoveObjects) && catalogs.server().is_some() {
        return Err(nothing_to_move_on_a_database());
    }
    // `check` reports on the data as it is: it migrates no catalog, so an
    // older build still opens what it checked.
    let open = if matches!(command, Command::Check) {
        Tenants::open_to_check_in
    } else if opens_beside(command) {
        Tenants::open_beside_in
    } else {
        Tenants::open_unrecovered_in
    };
    let objects = backend::objects_for(&config.storage, &config.data_dir, catalogs)
        .map_err(CommandError::Storage)?;
    // The bucket the objects move to, for `storage move-objects`.
    #[cfg(feature = "s3")]
    let bucket = match &objects {
        backend::ObjectPlace::S3(s3) => Some(s3.clone()),
        backend::ObjectPlace::Local => None,
    };
    let tenants = open(
        &config.data_dir,
        root,
        Arc::new(OsFs),
        Arc::new(SystemClock),
        objects,
        catalogs,
    )
    .map_err(|e| match e {
        RegistryError::WrongKey => CommandError::WrongMasterKey,
        RegistryError::WrongDatabaseKey => CommandError::WrongDatabaseKey,
        other => CommandError::Open(other),
    })?;
    // For a command that runs alone; one beside a server recovers nothing.
    tenants
        .recover_alone(config.audit.anchor.as_deref())
        .map_err(CommandError::Open)?;
    tenants.allow_no_expiry(config.keys_no_expiry);
    tenants.set_expiry_warning_days(config.keys_expiry_warning_days);
    let who = Actor::Cli;
    match command {
        Command::TenantCreate { name, retention } => {
            let retention = retention.as_deref().map(period).transpose()?;
            let id = tenants.create(who, name, retention)?;
            line(out, &serde_json::json!({ "id": id.to_string() }))
        }
        Command::TenantList => {
            for tenant in tenants.list(who)? {
                line(out, &tenant.to_json())?;
            }
            Ok(())
        }
        Command::TenantSetRetention { id, retention } => {
            let retention = match retention.as_str() {
                "default" => None,
                text => Some(period(text)?),
            };
            let id = tenant_id(id)?;
            tenants.set_retention(who, id, retention)?;
            line(
                out,
                &serde_json::json!({
                    "id": id.to_string(),
                    "retention": retention.map(|r| r.to_string()),
                }),
            )
        }
        Command::TenantRemove {
            id,
            force,
            override_holds,
        } => {
            let removal = match (force, override_holds) {
                (_, true) => Removal::ForceOverridingHolds,
                (true, false) => Removal::Force,
                (false, false) => Removal::Empty,
            };
            Ok(tenants.remove(who, tenant_id(id)?, removal)?)
        }
        Command::KeyCreate { owner, label, life } => {
            let (tenant, scopes) = match owner {
                Owner::Tenant { id, scopes } => (
                    Some(tenant_id(id)?),
                    Scopes::named(scopes).ok_or(CommandError::Tenant(TenantError::BadScopes))?,
                ),
                Owner::Operator { scopes } if scopes.is_empty() => {
                    (None, Scopes::of(&[Scope::Admin]))
                }
                Owner::Operator { scopes } => (
                    None,
                    Scopes::named(scopes).ok_or(CommandError::Tenant(TenantError::BadScopes))?,
                ),
            };
            let made = tenants.create_key_for(who, tenant, scopes, label, *life)?;
            let shown = made
                .to_json()
                .ok_or(CommandError::Tenant(TenantError::Io))?;
            line(out, &shown)
        }
        Command::KeyList { tenant } => {
            let tenant = tenant.as_deref().map(tenant_id).transpose()?;
            for key in tenants.list_keys(who, tenant)? {
                let shown = key.to_json().ok_or(CommandError::Tenant(TenantError::Io))?;
                line(out, &shown)?;
            }
            Ok(())
        }
        Command::KeyRevoke { id } => {
            let id = KeyId::parse(id).ok_or(CommandError::UnknownKey)?;
            tenants.revoke_key(who, id).map_err(|e| match e {
                TenantError::NotFound => CommandError::UnknownKey,
                other => CommandError::Tenant(other),
            })
        }
        Command::UserAdd { label, identity } => {
            let identity = identity.as_ref().map(|(issuer, subject)| Identity {
                issuer: issuer.clone(),
                subject: subject.clone(),
            });
            let id = tenants.add_user(who, label, identity.as_ref())?;
            line(out, &serde_json::json!({ "id": id.to_string() }))
        }
        Command::UserList => {
            for user in tenants.list_users(who)? {
                let shown = user
                    .to_json()
                    .ok_or(CommandError::Tenant(TenantError::Io))?;
                line(out, &shown)?;
            }
            Ok(())
        }
        Command::UserDeactivate { id } => Ok(tenants.deactivate_user(who, user_id(id)?)?),
        Command::MembershipGrant { user, place } => {
            let user = user_id(user)?;
            let (tenant, roles) = match place {
                Place::Tenant { id, roles } => (Some(tenant_id(id)?), named_roles(roles)?),
                Place::Operator => (None, Roles::of(&[Role::Operator])),
            };
            let held = tenants.grant_membership(who, user, tenant, roles)?;
            membership_line(out, user, tenant, held)
        }
        Command::MembershipRevoke { user, place } => {
            let user = user_id(user)?;
            // No role named takes every role the membership holds.
            let (tenant, roles) = match place {
                Place::Tenant { id, roles } if roles.is_empty() => (Some(tenant_id(id)?), None),
                Place::Tenant { id, roles } => (Some(tenant_id(id)?), Some(named_roles(roles)?)),
                Place::Operator => (None, None),
            };
            let left = tenants.revoke_membership(who, user, tenant, roles)?;
            membership_line(out, user, tenant, left)
        }
        Command::TenantSetMetadata { id, metadata } => {
            let level = crate::export::Metadata::parse(metadata)
                .ok_or_else(|| CommandError::BadLevel(metadata.clone()))?;
            let id = tenant_id(id)?;
            tenants.set_metadata(who, id, level)?;
            line(
                out,
                &serde_json::json!({ "id": id.to_string(), "metadata": level.as_str() }),
            )
        }
        Command::TenantLimits { id, change } => {
            let id = tenant_id(id)?;
            let view =
                |limits: &crate::limits::TenantLimits| limits.to_json(config.rates, config.quota);
            if change.is_empty() {
                let (own, usage) = tenants.limits_and_usage(who, id)?;
                return line(
                    out,
                    &serde_json::json!({
                        "id": id.to_string(),
                        "limits": view(&own),
                        "usage": usage.to_json(),
                    }),
                );
            }
            let own = tenants.set_limits(who, id, &limits_body(change))?;
            line(
                out,
                &serde_json::json!({ "id": id.to_string(), "limits": view(&own) }),
            )
        }
        Command::TenantRecount { id } => {
            let id = tenant_id(id)?;
            let usage = tenants.recount(id)?;
            line(
                out,
                &serde_json::json!({ "id": id.to_string(), "usage": usage.to_json() }),
            )
        }
        Command::TenantSetRoleCap { id, roles } => {
            // A name that is no role's is refused as a cap that names
            // operator is: neither can be a cap.
            let cap = roles
                .as_ref()
                .map(|names| Roles::named(names).ok_or(CommandError::User(UserError::BadCap)))
                .transpose()?;
            let id = tenant_id(id)?;
            tenants.set_role_cap(who, id, cap)?;
            role_cap_line(out, id, cap)
        }
        Command::TenantRoleCap { id } => {
            let id = tenant_id(id)?;
            let cap = tenants.role_cap(who, id)?;
            role_cap_line(out, id, cap)
        }
        Command::ExportParquet {
            tenant,
            to,
            since,
            until,
            omit_names,
        } => export_parquet(
            config,
            &tenants,
            tenant,
            to,
            (since.as_deref(), until.as_deref()),
            *omit_names,
            out,
        ),
        Command::RekeyTenant { id } => Ok(tenants.rekey_tenant(who, tenant_id(id)?)?),
        Command::RekeyMaster { .. } => unreachable!("rotated before the registry is opened"),
        Command::CatalogMove { .. } => unreachable!("moved before the registry is opened"),
        Command::Check => check(config, &tenants, catalogs.server_problem(), out),
        Command::Recheck(request) => recheck::recheck(config, &tenants, request, out),
        Command::AuditErasuresMissing(request) => {
            restore::erasures_missing(config, &tenants, request, out)
        }
        Command::AuditVerify(request) => audit_verify::live(&tenants, request, out),
        #[cfg(feature = "s3")]
        Command::StorageMoveObjects => match bucket {
            Some(s3) => move_objects(config, &tenants, &s3, out),
            None => Err(not_a_bucket()),
        },
        #[cfg(not(feature = "s3"))]
        Command::StorageMoveObjects => Err(not_a_bucket()),
        Command::SealBackup { to, how } => sealing::backup(config, &tenants, how, to, out),
        Command::SealFiles { to, how, source } => {
            sealing::seal_files(config, &tenants, how, source, to, out)
        }
        Command::Backup { to } => {
            let done = tenants.backup(who, to).map_err(CommandError::Backup)?;
            let not_copied = tenants::not_copied(&config.data_dir, to)
                .map_err(|_| CommandError::Backup(BackupError::Io))?;
            let mut report = serde_json::json!({
                "tenants": done.tenants,
                "versions": done.versions,
                "tries": done.tries,
                "not_copied": not_copied,
            });
            // The key to keep for as long as the copy, named as `rekey
            // master` names it.
            match done.key {
                OpensWith::MasterKey(id) => {
                    report["backend"] = "file".into();
                    report["master_key_id"] = id.to_string().into();
                }
                OpensWith::Backend { key, versions } => {
                    report["backend"] = key.kind().name().into();
                    report["key"] = key.to_string().into();
                    report["key_versions"] = versions.into();
                }
            }
            line(out, &report)
        }
        Command::AuditExport { log, since } => {
            let exported = match log {
                Log::Admin => tenants.export_admin(*since, out),
                Log::Tenant(id) => tenants.store(tenant_id(id)?)?.export(*since, out),
            };
            exported.map_err(|e| match e {
                AuditError::Write(e) => CommandError::Output(e),
                // An export adds no count, so CountTooLarge is not its answer.
                AuditError::Sqlite(_) | AuditError::Database(_) | AuditError::CountTooLarge => {
                    CommandError::Tenant(TenantError::Io)
                }
            })
        }
    }
}

impl From<TenantError> for CommandError {
    fn from(e: TenantError) -> CommandError {
        CommandError::Tenant(e)
    }
}

impl From<UserError> for CommandError {
    /// A registry failure is the error every other command gives for it.
    fn from(e: UserError) -> CommandError {
        match e {
            UserError::Registry(e) => CommandError::Tenant(e),
            other => CommandError::User(other),
        }
    }
}

/// A user id as written; text that is no id names no user.
fn user_id(text: &str) -> Result<UserId, CommandError> {
    UserId::parse(text).ok_or(CommandError::User(UserError::NoUser))
}

/// The roles `names` name; a name that is no role's is refused as roles
/// no membership can hold.
fn named_roles(names: &[String]) -> Result<Roles, CommandError> {
    Roles::named(names).ok_or(CommandError::User(UserError::BadRoles))
}

/// The line a role cap command prints: the tenant, and the roles of its
/// cap or null for no cap.
fn role_cap_line(
    out: &mut dyn Write,
    tenant: TenantId,
    cap: Option<Roles>,
) -> Result<(), CommandError> {
    line(
        out,
        &serde_json::json!({
            "id": tenant.to_string(),
            "role_cap": cap.map(Roles::names),
        }),
    )
}

/// The line a membership command prints: the user, the tenant (null for
/// an operator membership) and the roles the membership now holds.
fn membership_line(
    out: &mut dyn Write,
    user: UserId,
    tenant: Option<TenantId>,
    roles: Roles,
) -> Result<(), CommandError> {
    line(
        out,
        &serde_json::json!({
            "user": user.to_string(),
            "tenant": tenant.map(|t| t.to_string()),
            "roles": roles.names(),
        }),
    )
}

/// Exports a tenant's kept versions as Parquet files and prints what was
/// written. Every argument is checked before anything is written.
fn export_parquet(
    config: &Config,
    tenants: &Tenants,
    tenant: &str,
    to: &str,
    (since, until): (Option<&str>, Option<&str>),
    omit_names: bool,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    use crate::export::target::Place;
    use crate::export::{self, Plan};
    let time = |text: Option<&str>| {
        text.map(|t| {
            OffsetDateTime::parse(t, &Rfc3339)
                .map(crate::clock::nanos_within)
                .map_err(|_| CommandError::BadTime(t.to_owned()))
        })
        .transpose()
    };
    let (since, until) = (time(since)?, time(until)?);
    let place = Place::parse(to).ok_or_else(|| CommandError::BadTarget(to.to_owned()))?;
    let id = tenant_id(tenant)?;
    let level = tenants.metadata(id)?;
    let target: Box<dyn export::Target> = match place {
        Place::Dir(dir) => Box::new(export::DirTarget::new(&dir, Arc::new(OsFs))),
        Place::S3 { bucket, prefix } => s3_target(config, &bucket, &prefix)?,
    };
    let store = tenants.store(id)?;
    let plan = Plan {
        level,
        omit_names,
        since,
        until,
        sizes: export::SIZES,
        limits: vcon::read::Limits::new(config.inflated_limit),
    };
    let done = export::export(&store, &plan, target.as_ref(), SystemClock.now())
        .map_err(CommandError::Export)?;
    line(
        out,
        &serde_json::json!({
            "tenant": id.to_string(),
            "metadata": level.as_str(),
            "personal": export::columns::personal(level, omit_names),
            "to": target.describe(),
            "manifest": done.manifest,
            "seq": done.seq,
            "files": done.files.len(),
            "rows": done.rows,
            "bytes": done.bytes,
            "skipped": done.skipped,
            "unread": done.unread,
        }),
    )
}

/// The bucket target `--to` names, reached through `[export.s3]`, else
/// `[storage.s3]`'s service and keys.
#[cfg(feature = "s3")]
fn s3_target(
    config: &Config,
    bucket: &str,
    prefix: &str,
) -> Result<Box<dyn crate::export::Target>, CommandError> {
    use crate::config::{ExportS3, ObjectStore};
    let (service, table) = match (&config.export.s3, &config.storage.objects) {
        (Some(service), _) => (service.clone(), "export.s3"),
        (None, ObjectStore::S3(storage)) => (ExportS3::from(storage), "storage.s3"),
        (None, ObjectStore::Local) => return Err(CommandError::NoS3),
    };
    let target = crate::export::s3::S3Target::connect(&service.for_bucket(bucket, prefix), table)
        .map_err(CommandError::Storage)?;
    Ok(Box::new(target))
}

#[cfg(not(feature = "s3"))]
fn s3_target(
    _config: &Config,
    _bucket: &str,
    _prefix: &str,
) -> Result<Box<dyn crate::export::Target>, CommandError> {
    Err(CommandError::NoS3)
}

/// How many rows of a table a master rotation in PostgreSQL reads and
/// writes in one statement.
#[cfg(feature = "postgres")]
const REKEY_MASTER_BATCH: i64 = 1_000;

/// The refusal of `storage move-objects` with the catalogs in PostgreSQL.
fn nothing_to_move_on_a_database() -> CommandError {
    CommandError::Storage(StorageError(
        "storage move-objects moves the objects of a data directory's catalogs to the bucket; \
         with catalog.backend = \"postgres\" every object is in the bucket from its first \
         write and there is nothing to move: to move a data directory's objects, run it with \
         the [catalog] and [catalog.postgres] tables removed"
            .to_owned(),
    ))
}

/// What the operator does after `rekey master`.
const AFTER_REKEY_MASTER: &str = "point master_key in the configuration at the new key file, \
                                  start the server, then destroy every copy of the old master key";

/// What the operator does after `rekey master --to-backend file` from a
/// key backend.
const AFTER_BACKEND_TO_FILE: &str = "set master_key in the configuration to the new key file \
                                     and key_wrap.backend = \"file\", then start the server";

/// What the operator does after `rekey master --to-backend <kind>` to the
/// transit engine `kind`.
fn after_to_backend(kind: BackendKind) -> String {
    format!(
        "set key_wrap.backend = \"{kind}\" and remove master_key in the configuration, start \
         the server, then destroy every copy of the old master key"
    )
}

/// The key backend `--to-backend` names, when this release moves keys to
/// it: None for the master key file, or a transit engine's kind.
fn to_backend(name: &str) -> Result<Option<BackendKind>, CommandError> {
    if name == "file" {
        return Ok(None);
    }
    Err(match BackendKind::from_name(name) {
        Some(kind @ (BackendKind::VaultTransit | BackendKind::OpenbaoTransit)) => {
            return Ok(Some(kind));
        }
        Some(kind) => CommandError::BackendLater(kind),
        None => CommandError::NoSuchBackend(name.to_owned()),
    })
}

/// Rotates the master key, or with `to_backend` moves the registry root to
/// that backend: the master key file `new_master`, or a transit engine;
/// and says what the operator does next.
fn rekey_master(
    config: &Config,
    root: Root,
    new_master: Option<&std::path::Path>,
    to_backend: Option<&str>,
    catalogs: &backend::Catalogs,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    let target = to_backend.map(self::to_backend).transpose()?.flatten();
    if let Some(kind) = target {
        if new_master.is_some() {
            return Err(CommandError::RekeyFlags(
                "--new-master names a master key file; a move to a key backend takes none",
            ));
        }
        return rekey_to_transit(config, root, kind, catalogs, out);
    }
    let Some(new_master) = new_master else {
        return Err(CommandError::RekeyFlags(
            "rekey master needs --new-master <file>, or --to-backend with a key backend",
        ));
    };
    let new =
        Key::load_master_named(new_master, "--new-master").map_err(CommandError::MasterKey)?;
    let master = match root {
        Root::File(master) => master,
        Root::Transit(transit) if to_backend.is_some() => {
            return rekey_from_transit(config, *transit, &new, out);
        }
        Root::Transit(_) => {
            return Err(CommandError::RekeyFlags(
                "a key backend holds the root key, so there is no master key to rotate: move \
                 the root to a new master key file with --to-backend file --new-master <file>",
            ));
        }
    };
    let master = &master;
    if new.id() == master.id() {
        return Err(CommandError::SameMasterKey);
    }
    // The master key file is the source: a registry whose root a key
    // backend wraps is not under it.
    tenants::refuse_wrapped_root(&config.data_dir, catalogs).map_err(CommandError::Open)?;
    let moved = match catalogs {
        backend::Catalogs::Local => Some(
            tenants::rekey_root(
                &config.data_dir,
                &FileWrap::borrowing(master),
                &FileWrap::borrowing(&new),
                None,
                SystemClock.now(),
            )
            .map_err(|e| match e {
                TenantError::WrongKey => CommandError::WrongMasterKey,
                other => CommandError::Tenant(other),
            })?,
        ),
        // The registry's rows are made again under the new key in one
        // transaction, with this command's locks held: no server and no
        // other command has the database.
        #[cfg(feature = "postgres")]
        backend::Catalogs::Postgres(database) => {
            backend::postgres::PgRegistry::rekey_master(database, master, &new, REKEY_MASTER_BATCH)
                .map_err(|e| match e {
                    TenantError::WrongKey => CommandError::WrongDatabaseKey,
                    other => CommandError::Tenant(other),
                })?;
            None
        }
    };
    let master_key_id = new.id().to_string();
    if to_backend.is_none() {
        return line(
            out,
            &serde_json::json!({
                "master_key_id": master_key_id,
                "next": AFTER_REKEY_MASTER,
            }),
        );
    }
    let mut report = serde_json::json!({
        "backend": "file",
        "master_key_id": master_key_id,
        "next": AFTER_REKEY_MASTER,
    });
    // A PostgreSQL registry moves in one transaction, which does not say
    // whether a run before had moved it.
    if let Some(moved) = moved {
        said_moved(&mut report, moved);
    }
    line(out, &report)
}

/// `moved`, and with the tenants moved their number, in `report`.
fn said_moved(report: &mut serde_json::Value, moved: tenants::Moved) {
    match moved {
        tenants::Moved::Tenants(n) => {
            report["moved"] = true.into();
            report["tenants"] = n.into();
        }
        tenants::Moved::Already => report["moved"] = false.into(),
    }
}

/// What a failed move of the root is, as the command reports it.
fn moving(e: TenantError) -> CommandError {
    match e {
        TenantError::WrongKey => CommandError::WrongMasterKey,
        other => CommandError::Tenant(other),
    }
}

/// `rekey master --to-backend <kind>`: moves the local registry's root
/// from the key that holds it now (the master key file, or another
/// transit engine) to a root the transit engine `kind` wraps, as
/// [`tenants::rekey_root`] moves it. A move stopped part way is finished
/// with the root it left in registry.key.next; a move already made says so.
fn rekey_to_transit(
    config: &Config,
    root: Root,
    kind: BackendKind,
    catalogs: &backend::Catalogs,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    if !matches!(catalogs, backend::Catalogs::Local) {
        return Err(CommandError::RekeyFlags(
            "this release moves the root key of a registry in PostgreSQL only between master \
             key files",
        ));
    }
    let settings = config.key_wrap.transit(kind).ok_or_else(|| {
        CommandError::KeyBackend(format!(
            "--to-backend {kind} needs the [key_wrap.{kind}] table in the configuration: the \
             service's address, its key and the file of its token"
        ))
    })?;
    let target = Transit::new(settings, config.tls_profile).map_err(CommandError::KeyBackend)?;
    let dir = &config.data_dir;
    let backend_error = |e: crate::key_wrap::WrapError| CommandError::KeyBackend(e.to_string());
    let root_file = tenants::read_root(dir, tenants::ROOT_FILE).map_err(CommandError::Open)?;
    let from: Box<dyn KeyWrap> = match root {
        Root::File(master) => {
            // The master key file was the source, and registry.key is
            // there: a move made before, when its root opens under the
            // target's key; another key backend's root is refused.
            if let Some(blob) = &root_file
                && tenants::read_root(dir, crate::backend::local::NEXT_ROOT_FILE)
                    .map_err(CommandError::Open)?
                    .is_none()
            {
                let reference = target.reference().to_string();
                BackendWrap::open(target, blob).map_err(backend_error)?;
                let mut report = serde_json::json!({
                    "backend": kind.name(),
                    "key": reference,
                    "next": after_to_backend(kind),
                });
                said_moved(&mut report, tenants::Moved::Already);
                return line(out, &report);
            }
            Box::new(FileWrap::new(master))
        }
        Root::Transit(source) => {
            if source.reference() == target.reference() {
                return Err(CommandError::RekeyFlags(
                    "the root key is held by that key backend's key already",
                ));
            }
            let blob = root_file.ok_or(CommandError::Open(RegistryError::NoRoot))?;
            Box::new(BackendWrap::open(*source, &blob).map_err(backend_error)?)
        }
    };
    let reference = target.reference().to_string();
    // A move stopped part way left its root in registry.key.next: it is
    // finished with that root, which must be under the target's key.
    let (to, blob) = match tenants::read_root(dir, crate::backend::local::NEXT_ROOT_FILE)
        .map_err(CommandError::Open)?
    {
        Some(blob) => (
            BackendWrap::open(target, &blob).map_err(backend_error)?,
            blob,
        ),
        None => BackendWrap::create(target).map_err(backend_error)?,
    };
    let moved = tenants::rekey_root(dir, from.as_ref(), &to, Some(&blob), SystemClock.now())
        .map_err(moving)?;
    let mut report = serde_json::json!({
        "backend": kind.name(),
        "key": reference,
        "next": after_to_backend(kind),
    });
    said_moved(&mut report, moved);
    line(out, &report)
}

/// `rekey master --to-backend file --new-master <file>` with a transit
/// engine holding the root: moves the local registry's root to the
/// master key `new`, as [`tenants::rekey_root`] moves it; a move already
/// made says so.
fn rekey_from_transit(
    config: &Config,
    source: Transit,
    new: &Key,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    let dir = &config.data_dir;
    let moved = match tenants::read_root(dir, tenants::ROOT_FILE).map_err(CommandError::Open)? {
        Some(blob) => {
            let from = BackendWrap::open(source, &blob)
                .map_err(|e| CommandError::KeyBackend(e.to_string()))?;
            tenants::rekey_root(
                dir,
                &from,
                &FileWrap::borrowing(new),
                None,
                SystemClock.now(),
            )
            .map_err(moving)?
        }
        // The root file goes once server.sqlite is under the new key: a
        // move made before, when it opens under that key.
        None if crate::backend::local::registry_under(dir, new).map_err(moving)? => {
            tenants::Moved::Already
        }
        None => return Err(CommandError::Open(RegistryError::NoRoot)),
    };
    let mut report = serde_json::json!({
        "backend": "file",
        "master_key_id": new.id().to_string(),
        "next": AFTER_BACKEND_TO_FILE,
    });
    said_moved(&mut report, moved);
    line(out, &report)
}

/// Examines every tenant, prints a line for each and a summary, and fails
/// when anything needs the operator.
/// The refusal of `storage move-objects` with the objects kept in the data
/// directory.
fn not_a_bucket() -> CommandError {
    CommandError::Storage(StorageError(
        "storage move-objects moves the objects to the bucket that storage.objects = \"s3\" \
         names; this configuration keeps them in the data directory"
            .to_owned(),
    ))
}

/// `storage move-objects`: each tenant's object files, under its directory
/// in the data directory, moved to the bucket, as `backend::migrate` does;
/// one line per tenant with what moved and what `check` then finds missing,
/// and a total.
#[cfg(feature = "s3")]
fn move_objects(
    config: &Config,
    tenants: &Tenants,
    s3: &Arc<crate::backend::s3::S3>,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    use crate::backend::migrate::MoveError;
    let mut total = 0;
    for id in tenants.ids()? {
        let dir = config
            .data_dir
            .join("tenants")
            .join(id.to_string())
            .join("objects");
        let moved = if dir.exists() {
            let from = crate::backend::local::LocalObjects::new(dir, Arc::new(OsFs));
            crate::backend::migrate::move_objects(&from, &s3.tenant(id)).map_err(|e| {
                let why = match e {
                    MoveError::From(e) => {
                        format!("an object file could not be read or removed: {e}")
                    }
                    MoveError::To(e) => format!("the bucket could not be written or read: {e}"),
                    MoveError::Differs(version) => format!(
                        "version {version} read back from the bucket differs from its file, \
                         which stays in the data directory"
                    ),
                };
                CommandError::Move { tenant: id, why }
            })?
        } else {
            0
        };
        let missing = tenants
            .store(id)?
            .check()
            .map_err(|e| CommandError::Move {
                tenant: id,
                why: format!("the objects in the bucket could not be checked: {e:?}"),
            })?
            .len();
        total += moved;
        line(
            out,
            &serde_json::json!({ "tenant": id.to_string(), "moved": moved, "missing": missing }),
        )?;
    }
    line(out, &serde_json::json!({ "moved": total }))
}

/// `catalog_problem` is why the catalog database's PostgreSQL release is
/// not supported ([`backend::Catalogs::server_problem`]): one problem more.
pub(crate) fn check(
    config: &Config,
    tenants: &Tenants,
    catalog_problem: Option<&str>,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    // The registry's clock wrote the store times judged here: on a
    // database the database's, not this host's.
    let now = tenants.registry_clock()?;
    let found = tenants.examine(config.retention_default, now)?;
    let time = |at: Option<OffsetDateTime>| at.and_then(|at| at.format(&Rfc3339).ok());
    // Each tenant whose audit log is not whole against the newest server
    // checkpoint: the ones serve refuses.
    let standing = tenants.audit_standing()?;
    let mut total = 0;
    for tenant in &found.tenants {
        let mut named = problems(
            tenant,
            config.purge_interval,
            now,
            config.storage.parquet.is_some(),
        );
        named.extend(
            standing
                .iter()
                .filter(|(id, _)| *id == tenant.id)
                .filter_map(|(_, s)| audit_problem(*s)),
        );
        total += named.len();
        let store = tenant.store.as_ref().ok();
        line(
            out,
            &serde_json::json!({
                "tenant": tenant.id.to_string(),
                "name": tenant.name,
                "versions": store.map(|s| s.versions),
                "packed": store.map(|s| s.packed),
                "uuids_with_time": store.map(|s| s.uuids_with_time),
                "usage": store.map(|s| s.counted.to_json()),
                "usage_counter": store.and_then(|s| s.usage).map(crate::limits::Usage::to_json),
                "damaged": store.map(|s| s.damaged.iter().map(ToString::to_string).collect::<Vec<_>>()),
                "leftovers": store.map(|s| &s.leftovers),
                "past_due": store.map(|s| s.due),
                "oldest_past_due": time(store.and_then(|s| s.oldest_due_since)),
                "purges_awaiting_rotation": store.map(|s| s.purges_since_key),
                "oldest_purge_awaiting_rotation": time(store.and_then(|s| s.oldest_purge_since_key)),
                "rotation_stopped": tenant.rotation_stopped,
                "problems": named,
            }),
        )?;
    }
    let openssl = crate::catalog::openssl().map_err(tenants::io)?;
    let master_problem = wrap_problem("the master key", "rekey master", found.master_key_wraps);
    total += usize::from(master_problem.is_some());
    total += usize::from(catalog_problem.is_some());
    line(
        out,
        &serde_json::json!({
            "tenants": found.tenants.len(),
            "removed_tenants_awaiting_master_rotation": found.removed_since_master,
            "oldest_removal_awaiting_master_rotation": time(found.oldest_removed_since_master),
            "master_key_wraps": found.master_key_wraps,
            "master_key_problem": master_problem,
            "catalog_problem": catalog_problem,
            "crypto": crate::crypto::library(),
            "openssl": openssl,
            "problems": total,
        }),
    )?;
    match total {
        0 => Ok(()),
        n => Err(CommandError::CheckFound(n)),
    }
}

/// `check`'s problem for a tenant whose audit log stands as `standing`
/// against the newest server checkpoint; none when it is whole.
pub(crate) fn audit_problem(standing: Standing) -> Option<String> {
    match standing {
        Standing::Whole => None,
        Standing::Behind => Some(
            "its audit log is behind the newest server checkpoint: its catalog was put back \
             from an older copy, and serve refuses its requests; put back the newest copy of \
             its catalog"
                .to_owned(),
        ),
        Standing::Differs => Some(
            "its audit log differs from what the newest server checkpoint holds of it: its \
             catalog was changed or put back from another copy, and serve refuses its \
             requests; put back the newest copy of its catalog"
                .to_owned(),
        ),
        Standing::Unchecked => Some(
            "its audit log could not be read to compare it with the newest server checkpoint, \
             and serve refuses its requests until a request finds it readable and whole"
                .to_owned(),
        ),
    }
}

/// `check`'s problem for a key (`what`) that has made `wraps` wraps: from
/// half the limit on, the key needs rotating with `command`; at the limit,
/// writes that need a wrap are refused until it is.
pub(crate) fn wrap_problem(what: &str, command: &str, wraps: u64) -> Option<String> {
    match crate::envelope::wrap_limit(wraps) {
        crate::envelope::WrapLimit::Allow => None,
        crate::envelope::WrapLimit::Warn => Some(format!(
            "{what} has made {wraps} of the {} wraps it may make: rotate it with {command} \
             before it reaches the limit and writes are refused",
            crate::envelope::MAX_WRAPS
        )),
        crate::envelope::WrapLimit::Refuse => Some(format!(
            "{what} has made the {} wraps it may make, and writes that need a new key are \
             refused: rotate it with {command}",
            crate::envelope::MAX_WRAPS
        )),
    }
}

/// `check`'s line for a tenant whose Store did not open: a key that does
/// not open its catalog is a key problem; anything else is named with its
/// cause (the path and the system's error, the schema version, or the
/// catalog's error), or, with none known, the refusal.
pub(crate) fn open_problem(failure: &OpenFailure) -> String {
    match failure {
        OpenFailure::WrongKey => "its catalog does not open under its tenant key".to_owned(),
        OpenFailure::Access { path, error } => {
            format!("its catalog cannot be opened: {}: {error}", path.display())
        }
        OpenFailure::Refused(e) => match failure.cause() {
            Some(cause) => format!("its catalog cannot be opened: {cause}"),
            None => format!("its catalog cannot be opened: {e:?}"),
        },
        OpenFailure::Catalog(_) => format!(
            "its catalog cannot be opened: {}",
            failure.cause().unwrap_or_default()
        ),
    }
}

/// What in one tenant's examination needs the operator. A stalled sweep is
/// one whose oldest due version has waited longer than `purge_interval`;
/// a shorter wait is the next sweep's work. Packed versions are a problem
/// when the configuration has no `[storage.parquet]` (`parquet` false),
/// since `serve` then refuses to start. Leftover files and work waiting
/// for rotation are reported but are not problems.
pub fn problems(
    tenant: &TenantExamination,
    purge_interval: std::time::Duration,
    now: OffsetDateTime,
    parquet: bool,
) -> Vec<String> {
    let mut found = Vec::new();
    if tenant.rotation_stopped {
        found.push("a key rotation was stopped part way; run rekey tenant again".to_owned());
    }
    match &tenant.store {
        Err(Unexamined::Open(failure)) => found.push(open_problem(failure)),
        Err(Unexamined::Examine(ExamineError::Objects { kind, os_error })) => {
            let number = os_error
                .map(|n| format!(" (os error {n})"))
                .unwrap_or_default();
            found.push(format!("its objects cannot be read: {kind}{number}"));
        }
        Err(Unexamined::Examine(ExamineError::Failed(e))) => {
            found.push(format!("it could not be examined: {e:?}"));
        }
        Ok(store) => {
            if let Some(usage) = store.usage
                && usage != store.counted
            {
                found.push(format!(
                    "its storage counter ({} bytes, {} versions, {} vCons) differs from its rows \
                     ({} bytes, {} versions, {} vCons)",
                    usage.bytes,
                    usage.versions,
                    usage.vcons,
                    store.counted.bytes,
                    store.counted.versions,
                    store.counted.vcons
                ));
            }
            if store.packed > 0 && !parquet {
                found.push(format!(
                    "{} version(s) are packed into Parquet files, and the configuration has no \
                     [storage.parquet]: serve refuses to start until the table is put back",
                    store.packed
                ));
            }
            for version in &store.damaged {
                found.push(format!("version {version} is missing or does not open"));
            }
            if let Some(problem) = wrap_problem("its tenant key", "rekey tenant", store.key_wraps) {
                found.push(problem);
            }
            if let Some(since) = store.oldest_due_since
                && now - since > purge_interval
            {
                found.push(format!(
                    "{} version(s) due for purge, the oldest longer than purge_interval: the sweep is not keeping up",
                    store.due
                ));
            }
        }
    }
    found
}

/// A period as a command line writes it.
fn period(text: &str) -> Result<Retention, CommandError> {
    Retention::parse(text).ok_or_else(|| CommandError::BadPeriod(text.to_owned()))
}

/// A tenant id as a command line writes it; one that does not parse names
/// no tenant.
fn tenant_id(text: &str) -> Result<TenantId, CommandError> {
    TenantId::parse(text).ok_or(CommandError::Tenant(TenantError::NotFound))
}

/// The body `PUT /admin/tenants/{id}/limits` would carry for the flags of
/// `tenant limits`: `default` is null, `none` stays `none`, digits are a
/// number, and any other text goes as text, which the one rule of the
/// route and the command, `TenantLimits::changed`, refuses.
fn limits_body(change: &[(String, String)]) -> serde_json::Value {
    let value = |text: &str| match text {
        "default" => serde_json::Value::Null,
        text if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => text
            .parse::<u64>()
            .map_or_else(|_| serde_json::json!(text), |n| serde_json::json!(n)),
        text => serde_json::json!(text),
    };
    serde_json::Value::Object(
        change
            .iter()
            .map(|(name, text)| (name.clone(), value(text)))
            .collect(),
    )
}

/// Writes one JSON object as a line.
fn line(out: &mut dyn Write, value: &serde_json::Value) -> Result<(), CommandError> {
    writeln!(out, "{value}").map_err(CommandError::Output)
}

pub mod audit_verify;
pub(crate) mod catalog_move;
pub mod cert;
pub mod jwk;
pub mod recheck;
pub mod restore;
pub mod sealed;
pub mod sealing;

#[cfg(test)]
mod check_clock_tests;

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::store::Caller;
    use crate::store::testing::vcon;

    const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

    // Which opener each command uses: a command alone on the data
    // directory opens as a server does (recovery, group sync); one beside
    // a server, and `check`, open beside.

    #[test]
    fn a_tenant_create_opens_as_the_directory_s_only_writer() {
        let command = Command::TenantCreate {
            name: "acme".to_owned(),
            retention: None,
        };
        assert!(!opens_beside(&command), "alone: recovery and group sync");
    }

    #[test]
    fn a_tenant_removal_opens_as_the_directory_s_only_writer() {
        let command = Command::TenantRemove {
            id: "t".to_owned(),
            force: false,
            override_holds: false,
        };
        assert!(!opens_beside(&command), "alone: recovery and group sync");
    }

    #[test]
    fn a_tenant_rekey_opens_as_the_directory_s_only_writer() {
        let command = Command::RekeyTenant { id: "t".to_owned() };
        assert!(!opens_beside(&command), "alone: recovery and group sync");
    }

    #[test]
    fn moving_objects_opens_as_the_directory_s_only_writer() {
        assert!(
            !opens_beside(&Command::StorageMoveObjects),
            "alone: recovery and group sync"
        );
    }

    #[test]
    fn a_tenant_list_opens_beside_a_server() {
        assert!(
            opens_beside(&Command::TenantList),
            "beside: no recovery, commits synced inside COMMIT"
        );
    }

    #[test]
    fn an_audit_export_opens_beside_a_server() {
        let command = Command::AuditExport {
            log: Log::Admin,
            since: None,
        };
        assert!(
            opens_beside(&command),
            "beside: no recovery, commits synced inside COMMIT"
        );
    }

    #[test]
    fn a_key_create_opens_beside_a_server() {
        let command = Command::KeyCreate {
            owner: Owner::Operator { scopes: Vec::new() },
            label: "ops".to_owned(),
            life: KeyLife::default(),
        };
        assert!(
            opens_beside(&command),
            "beside: no recovery, commits synced inside COMMIT"
        );
    }

    #[test]
    fn a_backup_opens_beside_a_server() {
        let command = Command::Backup {
            to: std::path::PathBuf::from("/nonexistent/backup"),
        };
        assert!(
            opens_beside(&command),
            "beside: no recovery, commits synced inside COMMIT"
        );
    }

    /// `check` runs alone, but opens beside: it reports what recovery would
    /// remove, so it must not run recovery.
    #[test]
    fn check_runs_alone_and_still_opens_beside() {
        assert_eq!(
            Command::Check.work().sharing(),
            Sharing::Alone,
            "check holds the directory alone"
        );
        assert!(opens_beside(&Command::Check), "and opens without recovery");
    }

    struct Setup {
        _dir: tempfile::TempDir,
        config: Config,
    }

    fn chmod(path: &std::path::Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().expect("temp dir");
        let data = dir.path().join("data");
        std::fs::create_dir(&data).expect("data dir");
        let master = dir.path().join("master.key");
        std::fs::write(&master, [0x5a; 32]).expect("master key file");
        chmod(&master, 0o600);
        let config = crate::config::parse(&format!(
            "listen = \"127.0.0.1:1\"\ndata_dir = {data:?}\nmaster_key = {master:?}\n\
             [tls]\ncert = \"c\"\nkey = \"k\"\n"
        ))
        .expect("a configuration");
        Setup { _dir: dir, config }
    }

    impl Setup {
        /// The master key file the configuration names.
        fn master(&self) -> &std::path::Path {
            self.config
                .master_key
                .as_deref()
                .expect("a master key file")
        }

        /// Runs `command` and parses each line it prints.
        fn run(&self, command: Command) -> Result<Vec<Value>, CommandError> {
            let mut out = Vec::new();
            run(&self.config, &command, &mut out)?;
            Ok(String::from_utf8(out)
                .expect("text")
                .lines()
                .map(|line| serde_json::from_str(line).expect("a JSON line"))
                .collect())
        }

        fn create(&self, name: &str) -> String {
            let out = self
                .run(Command::TenantCreate {
                    name: name.to_owned(),
                    retention: None,
                })
                .expect("made");
            out[0]["id"].as_str().expect("an id").to_owned()
        }

        /// The registry as a test reads it, with the command's locks free.
        fn tenants(&self) -> Tenants {
            Tenants::open_beside(
                &self.config.data_dir,
                Key::load_master(self.master()).expect("master"),
                Arc::new(OsFs),
                Arc::new(SystemClock),
            )
            .expect("opens")
        }

        fn tenant_dirs(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.config.data_dir.join("tenants"))
                .expect("tenants dir")
                .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    /// `key create` for a tenant key that reads, with this life.
    fn key_with(s: &Setup, tenant: &str, life: KeyLife) -> Result<Vec<Value>, CommandError> {
        s.run(Command::KeyCreate {
            owner: Owner::Tenant {
                id: tenant.to_owned(),
                scopes: vec!["read".to_owned()],
            },
            label: "dated".to_owned(),
            life,
        })
    }

    fn rfc3339(value: &Value) -> time::OffsetDateTime {
        time::OffsetDateTime::parse(
            value.as_str().expect("a time as text"),
            &time::format_description::well_known::Rfc3339,
        )
        .expect("RFC 3339")
    }

    /// The second a key was made in. A key's expiry is a whole second:
    /// its life is counted from here.
    fn made_in(value: &Value) -> time::OffsetDateTime {
        rfc3339(value)
            .replace_nanosecond(0)
            .expect("zero is in range")
    }

    #[test]
    fn key_create_prints_the_expiry_of_the_key_it_makes() {
        let s = setup();
        let tenant = s.create("acme");
        let made = key_with(&s, &tenant, KeyLife::Default).expect("made");
        let listed = s.run(Command::KeyList { tenant: None }).expect("listed");
        assert_eq!(
            rfc3339(&made[0]["expires_at"]) - made_in(&listed[0]["created_at"]),
            time::Duration::days(90),
            "the default life"
        );
        assert_eq!(
            made[0]["expires_at"], listed[0]["expires_at"],
            "the list shows the same expiry"
        );
        assert!(listed[0]["last_used_at"].is_null(), "a key never used");
    }

    #[test]
    fn key_create_makes_a_key_for_the_days_asked_or_with_no_expiry() {
        let s = setup();
        let tenant = s.create("acme");
        let week = key_with(&s, &tenant, KeyLife::Days(7)).expect("made");
        let never = key_with(&s, &tenant, KeyLife::Never).expect("made");
        let listed = s.run(Command::KeyList { tenant: None }).expect("listed");
        assert_eq!(
            rfc3339(&week[0]["expires_at"]) - made_in(&listed[0]["created_at"]),
            time::Duration::days(7),
            "seven days"
        );
        assert!(
            never[0]["expires_at"].is_null(),
            "no expiry is printed as null"
        );
        assert!(listed[1]["expires_at"].is_null(), "and listed as null");
    }

    #[test]
    fn key_create_refuses_days_outside_1_to_365() {
        let s = setup();
        let tenant = s.create("acme");
        for days in [0, 366] {
            assert!(
                matches!(
                    key_with(&s, &tenant, KeyLife::Days(days)),
                    Err(CommandError::Tenant(TenantError::BadExpiry))
                ),
                "{days} days"
            );
        }
        let listed = s.run(Command::KeyList { tenant: None }).expect("listed");
        assert_eq!(listed.len(), 0, "no key was made");
    }

    #[test]
    fn key_create_refuses_no_expiry_where_the_configuration_says_so() {
        let mut s = setup();
        let tenant = s.create("acme");
        s.config.keys_no_expiry = false;
        assert!(
            matches!(
                key_with(&s, &tenant, KeyLife::Never),
                Err(CommandError::Tenant(TenantError::BadExpiry))
            ),
            "a tenant key"
        );
        let operator = s.run(Command::KeyCreate {
            owner: Owner::Operator { scopes: Vec::new() },
            label: "ops".to_owned(),
            life: KeyLife::Never,
        });
        assert!(
            matches!(operator, Err(CommandError::Tenant(TenantError::BadExpiry))),
            "an operator key"
        );
        assert!(
            key_with(&s, &tenant, KeyLife::Default).is_ok(),
            "a key with an expiry is still made"
        );
    }

    #[test]
    fn an_operator_key_may_have_no_expiry_by_default() {
        let s = setup();
        let made = s
            .run(Command::KeyCreate {
                owner: Owner::Operator { scopes: Vec::new() },
                label: "ops".to_owned(),
                life: KeyLife::Never,
            })
            .expect("made");
        assert!(made[0]["expires_at"].is_null(), "no expiry");
    }

    fn tenant_error(result: Result<Vec<Value>, CommandError>) -> TenantError {
        match result {
            Err(CommandError::Tenant(e)) => e,
            // What a command prints is not shown: `key create` prints a token.
            Ok(_) => panic!("the command succeeded, and a tenant error was expected"),
            Err(other) => panic!("not a tenant error: {other:?}"),
        }
    }

    #[test]
    fn tenant_create_prints_the_new_id_and_list_shows_it() {
        let s = setup();
        let out = s
            .run(Command::TenantCreate {
                name: "acme".to_owned(),
                retention: Some("18m".to_owned()),
            })
            .expect("made");
        assert_eq!(out.len(), 1);
        let id = out[0]["id"].as_str().expect("an id").to_owned();
        assert!(TenantId::parse(&id).is_some(), "{id}");
        assert_eq!(out[0], json!({ "id": id }));
        let beta = s.create("beta");
        assert_eq!(
            s.run(Command::TenantList).expect("listed"),
            [
                json!({ "id": id, "name": "acme", "retention": "18m", "metadata": "none" }),
                json!({ "id": beta, "name": "beta", "retention": null, "metadata": "none" }),
            ]
        );
    }

    #[test]
    fn a_bad_period_is_refused_before_anything_is_made() {
        let s = setup();
        let error = s
            .run(Command::TenantCreate {
                name: "acme".to_owned(),
                retention: Some("7w".to_owned()),
            })
            .expect_err("refused");
        assert!(
            matches!(&error, CommandError::BadPeriod(p) if p == "7w"),
            "{error:?}"
        );
        assert!(error.to_string().contains("7w"), "{error}");
        assert_eq!(
            s.run(Command::TenantList).expect("listed"),
            Vec::<Value>::new()
        );
        let id = s.create("acme");
        let error = s
            .run(Command::TenantSetRetention {
                id,
                retention: "forever".to_owned(),
            })
            .expect_err("refused");
        assert!(matches!(&error, CommandError::BadPeriod(p) if p == "forever"));
    }

    #[test]
    fn set_retention_takes_a_period_or_default() {
        let s = setup();
        let id = s.create("acme");
        let set = |retention: &str| {
            s.run(Command::TenantSetRetention {
                id: id.clone(),
                retention: retention.to_owned(),
            })
            .expect("set")
        };
        assert_eq!(set("90d"), [json!({ "id": id, "retention": "90d" })]);
        assert_eq!(
            s.run(Command::TenantList).expect("listed")[0]["retention"],
            "90d"
        );
        assert_eq!(set("default"), [json!({ "id": id, "retention": null })]);
        assert_eq!(
            s.run(Command::TenantList).expect("listed")[0]["retention"],
            Value::Null
        );
    }

    #[test]
    fn an_unknown_or_malformed_tenant_is_not_found() {
        let s = setup();
        for id in [TenantId::generate().to_string(), "not-an-id".to_owned()] {
            assert_eq!(
                tenant_error(s.run(Command::TenantSetRetention {
                    id: id.clone(),
                    retention: "7y".to_owned()
                })),
                TenantError::NotFound
            );
            assert_eq!(
                tenant_error(s.run(Command::TenantRemove {
                    id: id.clone(),
                    force: true,
                    override_holds: false
                })),
                TenantError::NotFound
            );
            assert_eq!(
                tenant_error(s.run(Command::KeyCreate {
                    owner: Owner::Tenant {
                        id: id.clone(),
                        scopes: vec!["read".to_owned()]
                    },
                    label: "l".to_owned(),
                    life: KeyLife::Default,
                })),
                TenantError::NotFound
            );
            assert_eq!(
                tenant_error(s.run(Command::KeyList {
                    tenant: Some(id.clone())
                })),
                TenantError::NotFound
            );
            assert_eq!(
                tenant_error(s.run(Command::AuditExport {
                    log: Log::Tenant(id.clone()),
                    since: None
                })),
                TenantError::NotFound
            );
        }
    }

    /// Without --force a tenant holding vCons stays; --force does not pass
    /// a legal hold; --override-holds does.
    #[test]
    fn remove_goes_as_far_as_its_flags_allow() {
        let s = setup();
        let empty = s.create("empty");
        let full = s.create("full");
        {
            let tenants = s.tenants();
            let store = tenants
                .store(TenantId::parse(&full).expect("id"))
                .expect("store");
            let caller = Caller { key: KeyId([1; 8]) };
            let (found, body) = vcon(UUID, "kept");
            store.create(&caller, &found, &body).expect("stored");
            store.set_hold(&caller, found.uuid, true).expect("held");
        }
        let remove = |id: &str, force, override_holds| {
            s.run(Command::TenantRemove {
                id: id.to_owned(),
                force,
                override_holds,
            })
        };
        assert_eq!(
            remove(&empty, false, false).expect("removed"),
            Vec::<Value>::new()
        );
        assert_eq!(
            tenant_error(remove(&full, false, false)),
            TenantError::HoldsVcons
        );
        assert_eq!(
            tenant_error(remove(&full, true, false)),
            TenantError::UnderHold
        );
        assert_eq!(
            remove(&full, true, true).expect("removed"),
            Vec::<Value>::new()
        );
        assert_eq!(
            s.run(Command::TenantList).expect("listed"),
            Vec::<Value>::new()
        );
        assert_eq!(s.tenant_dirs(), Vec::<String>::new());
    }

    #[test]
    fn keys_are_made_listed_and_revoked() {
        let s = setup();
        let tenant = s.create("acme");
        let made = s
            .run(Command::KeyCreate {
                owner: Owner::Tenant {
                    id: tenant.clone(),
                    scopes: vec!["write".to_owned(), "read".to_owned()],
                },
                label: "producer".to_owned(),
                life: KeyLife::Default,
            })
            .expect("made");
        let id = made[0]["id"].as_str().expect("id").to_owned();
        let token = made[0]["token"].as_str().expect("token").to_owned();
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].as_object().expect("object").len(), 3);
        assert!(
            token.starts_with(&format!("vcs_{id}_")),
            "the token starts with vcs_ and the key's id {id}"
        );
        let operator = s
            .run(Command::KeyCreate {
                owner: Owner::Operator { scopes: Vec::new() },
                label: "ops".to_owned(),
                life: KeyLife::Default,
            })
            .expect("made")[0]["id"]
            .as_str()
            .expect("id")
            .to_owned();

        let listed = s.run(Command::KeyList { tenant: None }).expect("listed");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0]["id"], id.as_str());
        assert_eq!(listed[0]["tenant"], tenant.as_str());
        assert_eq!(listed[0]["scopes"], json!(["write", "read"]));
        assert_eq!(listed[0]["label"], "producer");
        assert_eq!(listed[0]["revoked_at"], Value::Null);
        assert!(
            listed[0]["created_at"]
                .as_str()
                .is_some_and(|t| t.ends_with('Z'))
        );
        assert!(
            listed.iter().all(|k| k.get("token").is_none()),
            "never a token"
        );
        assert_eq!(listed[1]["id"], operator.as_str());
        assert_eq!(listed[1]["tenant"], Value::Null);
        assert_eq!(listed[1]["scopes"], json!(["admin"]));

        let own = s
            .run(Command::KeyList {
                tenant: Some(tenant.clone()),
            })
            .expect("listed");
        assert_eq!(own, listed[..1]);

        assert_eq!(
            s.run(Command::KeyRevoke { id: id.clone() })
                .expect("revoked"),
            Vec::<Value>::new()
        );
        let listed = s.run(Command::KeyList { tenant: None }).expect("listed");
        assert!(listed[0]["revoked_at"].as_str().is_some(), "{listed:?}");
        assert_eq!(listed[1]["revoked_at"], Value::Null);
    }

    #[test]
    fn bad_scopes_and_unknown_keys_are_refused() {
        let s = setup();
        let tenant = s.create("acme");
        for scopes in [
            vec!["superuser"],
            vec!["read", "superuser"],
            vec!["read", "read"],
            vec!["admin"],
            vec![],
        ] {
            let error = s.run(Command::KeyCreate {
                owner: Owner::Tenant {
                    id: tenant.clone(),
                    scopes: scopes.iter().map(|s| (*s).to_owned()).collect(),
                },
                label: "l".to_owned(),
                life: KeyLife::Default,
            });
            assert_eq!(tenant_error(error), TenantError::BadScopes, "{scopes:?}");
        }
        assert_eq!(
            s.run(Command::KeyList { tenant: None }).expect("listed"),
            Vec::<Value>::new()
        );
        for id in ["0123456789abcdef".to_owned(), "nope".to_owned()] {
            assert!(
                matches!(
                    s.run(Command::KeyRevoke { id }),
                    Err(CommandError::UnknownKey)
                ),
                "unknown"
            );
        }
    }

    #[test]
    fn audit_export_writes_either_log_from_a_sequence_number() {
        let s = setup();
        let tenant = s.create("acme");
        s.run(Command::TenantList).expect("listed");
        s.run(Command::KeyCreate {
            owner: Owner::Tenant {
                id: tenant.clone(),
                scopes: vec!["read".to_owned()],
            },
            label: "l".to_owned(),
            life: KeyLife::Default,
        })
        .expect("made");

        let admin = s
            .run(Command::AuditExport {
                log: Log::Admin,
                since: None,
            })
            .expect("exported");
        let actions: Vec<&str> = admin
            .iter()
            .map(|r| r["action"].as_str().expect("action"))
            .collect();
        assert_eq!(actions, ["tenant_create", "tenant_list", "key_create"]);
        assert!(admin.iter().all(|r| r["actor"] == "cli"));
        let since = admin[0]["seq"].as_i64().expect("seq");
        let later = s
            .run(Command::AuditExport {
                log: Log::Admin,
                since: Some(since),
            })
            .expect("exported");
        assert_eq!(later, admin[1..]);

        let own = s
            .run(Command::AuditExport {
                log: Log::Tenant(tenant),
                since: None,
            })
            .expect("exported");
        let actions: Vec<&str> = own
            .iter()
            .map(|r| r["action"].as_str().expect("action"))
            .collect();
        assert_eq!(actions, ["key_create"]);
    }

    #[test]
    fn rekey_tenant_rotates_the_key_and_prints_nothing() {
        let s = setup();
        let id = s.create("acme");
        let tenant = TenantId::parse(&id).expect("id");
        let before = s.tenants().tenant_key_id_for_test(tenant);
        assert_eq!(
            s.run(Command::RekeyTenant { id: id.clone() })
                .expect("rekeyed"),
            Vec::<Value>::new()
        );
        assert_ne!(s.tenants().tenant_key_id_for_test(tenant), before);
        assert_eq!(
            tenant_error(s.run(Command::RekeyTenant {
                id: TenantId::generate().to_string()
            })),
            TenantError::NotFound
        );
        let server = datadir::lock(&s.config.data_dir, Sharing::Serve).expect("a server");
        assert!(matches!(
            s.run(Command::RekeyTenant { id }),
            Err(CommandError::DataDir(LockError::InUse(Sharing::Alone)))
        ));
        drop(server);
    }

    #[test]
    fn rekey_master_moves_the_data_to_the_new_master_key() {
        let mut s = setup();
        s.create("acme");
        let new_file = s.master().with_file_name("new.key");
        std::fs::write(&new_file, [0x5c; 32]).expect("new key");
        chmod(&new_file, 0o600);
        assert!(matches!(
            s.run(Command::RekeyMaster {
                new_master: Some(s.master().to_path_buf()),
                to_backend: None,
                acknowledge_backups: false,
            }),
            Err(CommandError::SameMasterKey)
        ));
        let server = datadir::lock(&s.config.data_dir, Sharing::Serve).expect("a server");
        assert!(matches!(
            s.run(Command::RekeyMaster {
                new_master: Some(new_file.clone()),
                to_backend: None,
                acknowledge_backups: false,
            }),
            Err(CommandError::DataDir(LockError::InUse(Sharing::Alone)))
        ));
        drop(server);
        let out = s
            .run(Command::RekeyMaster {
                new_master: Some(new_file.clone()),
                to_backend: None,
                acknowledge_backups: false,
            })
            .expect("rotated");
        let new_id = Key::load_master(&new_file).expect("key").id().to_string();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["master_key_id"], new_id.as_str());
        assert!(
            out[0]["next"]
                .as_str()
                .is_some_and(|n| n.contains("destroy"))
        );
        assert!(matches!(
            s.run(Command::TenantList),
            Err(CommandError::WrongMasterKey)
        ));
        s.config.master_key = Some(new_file);
        assert_eq!(s.run(Command::TenantList).expect("listed").len(), 1);
    }

    mod recheck {
        use super::*;
        use crate::commands::recheck::Request;

        const V040: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16c1a0";
        const UNVERSIONED: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16c1a1";
        const V050: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16c1a2";

        fn unsigned(uuid: &str, version: Option<&str>) -> Vec<u8> {
            let mut v = json!({
                "uuid": uuid,
                "created_at": "2026-10-23T12:00:00Z",
                "parties": [{"name": "Alice"}],
            });
            if let Some(version) = version {
                v["vcon"] = version.into();
            }
            v.to_string().into_bytes()
        }

        /// A tenant holding a 0.4.0 vCon, one with no `vcon` member, a
        /// 0.5.0 one and the signed vector of suite core-04 (no `vcon`
        /// member), stored as an earlier release took them; its id and the
        /// signed vCon's uuid.
        fn stored(s: &Setup) -> (String, String) {
            let id = s.create("acme");
            let tenants = s.tenants();
            let store = tenants
                .store(TenantId::parse(&id).expect("id"))
                .expect("store");
            let signed = std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../conformance/core-04/valid/signed.vcon"),
            )
            .expect("the vector");
            let limits = vcon::read::Limits::new(1 << 20);
            let earlier = vcon::rules::Allow::default().with_unversioned(true);
            let mut signed_uuid = String::new();
            for body in [
                unsigned(V040, Some("0.4.0")),
                unsigned(UNVERSIONED, None),
                unsigned(V050, Some("0.5.0")),
                signed,
            ] {
                let found = vcon::read::inspect_allowing(
                    &body,
                    None,
                    &limits,
                    &Default::default(),
                    earlier,
                )
                .expect("an earlier release took it");
                if found.form == vcon::Form::Signed {
                    signed_uuid = found.uuid.to_string();
                }
                store
                    .create(&Caller { key: KeyId([1; 8]) }, &found, &body)
                    .expect("stored");
            }
            (id, signed_uuid)
        }

        fn recheck(s: &Setup, apply: bool) -> (Result<(), CommandError>, Vec<Value>) {
            let mut printed = Vec::new();
            let request = Request {
                tenant: None,
                apply,
            };
            let done = run(&s.config, &Command::Recheck(request), &mut printed);
            let lines = String::from_utf8(printed)
                .expect("text")
                .lines()
                .map(|line| serde_json::from_str(line).expect("a JSON line"))
                .collect();
            (done, lines)
        }

        fn line_of<'a>(lines: &'a [Value], uuid: &str) -> Option<&'a Value> {
            lines.iter().find(|line| line["uuid"] == uuid)
        }

        #[test]
        fn reports_what_breaks_a_rule_and_what_would_migrate_and_changes_nothing() {
            let s = setup();
            let (_, signed) = stored(&s);
            let (done, lines) = recheck(&s, false);
            assert!(
                matches!(done, Err(CommandError::RecheckFound(3))),
                "three need attention: {done:?} {lines:#?}"
            );
            let v040 = line_of(&lines, V040).expect("the 0.4.0 vCon");
            assert_eq!(v040["migrates"], true, "convert would rewrite it: {v040}");
            assert!(
                v040.get("breaks").is_none(),
                "it keeps the rules of -04: {v040}"
            );
            let bare = line_of(&lines, UNVERSIONED).expect("the unversioned vCon");
            assert_eq!(
                (&bare["breaks"]["rule"], &bare["migrates"]),
                (&json!("4.1.1-present"), &json!(true)),
                "refused now, and convert would give it a vcon member: {bare}"
            );
            let signed = line_of(&lines, &signed).expect("the signed vCon");
            assert_eq!(
                signed["breaks"]["rule"], "4.1.1-present",
                "refused now: {signed}"
            );
            assert!(
                line_of(&lines, V050).is_none(),
                "a sound 0.5.0 vCon is not listed"
            );
            let tenant = &lines[lines.len() - 2];
            assert_eq!(
                (
                    &tenant["checked"],
                    &tenant["to_migrate"],
                    &tenant["migrated"]
                ),
                (&json!(4), &json!(2), &json!(0)),
                "the tenant's counts: {tenant}"
            );
            let (again, _) = recheck(&s, false);
            assert!(
                matches!(again, Err(CommandError::RecheckFound(3))),
                "nothing was changed: {again:?}"
            );
        }

        #[test]
        fn apply_stores_the_rewrite_keeps_history_and_never_touches_a_signed_vcon() {
            let s = setup();
            let (id, signed) = stored(&s);
            let tenant = TenantId::parse(&id).expect("id");
            s.tenants()
                .set_settings(Actor::Cli, tenant, &json!({"unversioned_vcons": "accept"}))
                .expect("a setting");
            let (done, lines) = recheck(&s, true);
            assert!(done.is_ok(), "nothing left: {done:?} {lines:#?}");
            for (name, id) in [
                ("the 0.4.0 vCon", V040),
                ("the unversioned one", UNVERSIONED),
            ] {
                let line = line_of(&lines, id).expect("listed");
                assert!(line["new_version"].is_string(), "{name} migrated");
            }
            let signed_line = line_of(&lines, &signed).expect("the signed vCon");
            assert_eq!(
                signed_line["migrates"], false,
                "a signed vCon is never rewritten: {signed_line}"
            );
            assert!(
                signed_line["why"]
                    .as_str()
                    .is_some_and(|w| w.contains("signed")),
                "and the line says why: {signed_line}"
            );
            let tenants = s.tenants();
            let store = tenants.store(tenant).expect("store");
            let kept = store.kept_versions(None, None).expect("listed");
            assert_eq!(
                kept.len(),
                6,
                "two new versions, the old ones kept: {kept:?}"
            );
            for (name, id) in [
                ("the 0.4.0 vCon", V040),
                ("the unversioned one", UNVERSIONED),
            ] {
                let current = kept
                    .iter()
                    .find(|k| k.live && k.uuid.to_string() == id)
                    .expect("a current version");
                let sealed = store.sealed_of(current).expect("read").expect("kept");
                let body: Value =
                    serde_json::from_slice(&store.open_sealed(current, &sealed).expect("opened"))
                        .expect("JSON");
                assert_eq!(body["vcon"], "0.5.0", "{name} is 0.5.0 now");
                assert!(body["updated_at"].is_string(), "{name} says when");
            }
            let replaces: Vec<Value> = store
                .records()
                .into_iter()
                .filter(|r| r["action"] == "replace")
                .collect();
            assert_eq!(
                replaces.len(),
                2,
                "each rewrite is in the audit log: {replaces:?}"
            );
            assert!(
                replaces
                    .iter()
                    .all(|r| r["actor"] == "cli" && r["status"] == 200),
                "recorded as the command's: {replaces:?}"
            );
            let (again, lines) = recheck(&s, false);
            assert!(again.is_ok(), "nothing left to migrate: {again:?}");
            assert!(
                lines.iter().all(|line| line["migrates"] != true),
                "{lines:#?}"
            );
        }
    }

    mod check {
        use time::macros::datetime;

        use super::*;
        use crate::ids::VersionId;
        use crate::store::{Examination, StoreError};

        const NOW: OffsetDateTime = datetime!(2026-10-25 12:00 UTC);
        const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);

        fn sound() -> Examination {
            Examination {
                versions: 3,
                packed: 0,
                uuids_with_time: 2,
                damaged: vec![],
                leftovers: vec!["a.tmp".to_owned()],
                due: 0,
                oldest_due_since: None,
                purges_since_key: 4,
                oldest_purge_since_key: Some(datetime!(2026-10-01 00:00 UTC)),
                key_wraps: 64,
                usage: Some(crate::limits::Usage {
                    bytes: 300,
                    versions: 3,
                    vcons: 2,
                }),
                counted: crate::limits::Usage {
                    bytes: 300,
                    versions: 3,
                    vcons: 2,
                },
            }
        }

        /// A tenant key is a problem from half its wrap limit on: before
        /// the refusal, so the operator rotates it while writes still work.
        #[test]
        fn a_tenant_key_from_half_its_wrap_limit_is_a_problem() {
            let at = |key_wraps| {
                problems(
                    &tenant(
                        Ok(Examination {
                            key_wraps,
                            ..sound()
                        }),
                        false,
                    ),
                    HOUR,
                    NOW,
                    true,
                )
            };
            assert_eq!(at((1 << 31) - 1), Vec::<String>::new(), "one short of half");
            let half = at(1 << 31);
            assert_eq!(half.len(), 1, "half the limit: {half:?}");
            assert!(
                half[0].contains("its tenant key has made 2147483648 of the 4294967296"),
                "the count and the limit: {half:?}"
            );
            assert!(half[0].contains("rekey tenant"), "the rotation: {half:?}");
            let refused = at(1 << 32);
            assert_eq!(refused.len(), 1, "the limit: {refused:?}");
            assert!(
                refused[0].contains("are refused: rotate it with rekey tenant"),
                "the refusal: {refused:?}"
            );
            assert_eq!(at(u64::MAX).len(), 1, "past the limit, one problem");
        }

        #[test]
        fn wrap_problem_names_the_key_and_its_command() {
            assert_eq!(
                wrap_problem("the master key", "rekey master", 0),
                None,
                "none made"
            );
            let problem =
                wrap_problem("the master key", "rekey master", 3 << 30).expect("past half");
            assert!(
                problem.starts_with("the master key has made 3221225472 of"),
                "{problem}"
            );
            assert!(problem.contains("rekey master"), "{problem}");
        }

        #[test]
        fn a_counter_that_differs_from_the_rows_is_a_problem() {
            let drifted = Examination {
                usage: Some(crate::limits::Usage {
                    bytes: 299,
                    versions: 3,
                    vcons: 2,
                }),
                ..sound()
            };
            let named = problems(&tenant(Ok(drifted), false), HOUR, NOW, true);
            assert_eq!(named.len(), 1, "one problem: {named:?}");
            assert!(
                named[0].contains("storage counter"),
                "it names the storage counter: {named:?}"
            );
            let uncounted = Examination {
                usage: None,
                ..sound()
            };
            assert!(
                problems(&tenant(Ok(uncounted), false), HOUR, NOW, true).is_empty(),
                "a tenant not counted yet is no problem"
            );
            assert!(
                problems(&tenant(Ok(sound()), false), HOUR, NOW, true).is_empty(),
                "a counter equal to the rows is no problem"
            );
        }

        fn tenant(store: Result<Examination, Unexamined>, stopped: bool) -> TenantExamination {
            TenantExamination {
                id: TenantId([1; 16]),
                name: "acme".to_owned(),
                rotation_stopped: stopped,
                store,
            }
        }

        #[test]
        fn leftovers_and_work_waiting_for_rotation_are_not_problems() {
            assert_eq!(
                problems(&tenant(Ok(sound()), false), HOUR, NOW, true),
                Vec::<String>::new()
            );
        }

        #[test]
        fn each_problem_is_named() {
            let damaged = Examination {
                damaged: vec![VersionId([2; 16]), VersionId([3; 16])],
                ..sound()
            };
            assert_eq!(
                problems(&tenant(Ok(damaged), false), HOUR, NOW, true),
                [
                    "version 02020202020202020202020202020202 is missing or does not open",
                    "version 03030303030303030303030303030303 is missing or does not open",
                ],
                "one line per damaged version, in its order"
            );
            assert_eq!(
                problems(&tenant(Ok(sound()), true), HOUR, NOW, true),
                ["a key rotation was stopped part way; run rekey tenant again"],
                "a stopped rotation is named with the command that finishes it"
            );
            assert_eq!(
                problems(
                    &tenant(
                        Err(Unexamined::Open(OpenFailure::Refused(TenantError::Io))),
                        false
                    ),
                    HOUR,
                    NOW,
                    true,
                ),
                ["its catalog cannot be opened: Io"],
                "a refused catalog names the refusal, not a key"
            );
        }

        /// Only a catalog its key does not open is a key problem; one the
        /// process may not open is named with its path and the system's
        /// error.
        #[test]
        fn a_key_problem_and_an_access_problem_are_told_apart() {
            let key = problems(
                &tenant(Err(Unexamined::Open(OpenFailure::WrongKey)), false),
                HOUR,
                NOW,
                true,
            );
            assert_eq!(key, ["its catalog does not open under its tenant key"]);
            let access = OpenFailure::Access {
                path: std::path::PathBuf::from("/srv/data/tenants/01/catalog.sqlite"),
                error: std::io::Error::from_raw_os_error(libc::EACCES),
            };
            assert_eq!(
                problems(
                    &tenant(Err(Unexamined::Open(access)), false),
                    HOUR,
                    NOW,
                    true
                ),
                [
                    "its catalog cannot be opened: /srv/data/tenants/01/catalog.sqlite: Permission denied (os error 13)"
                ]
            );
        }

        /// Packed versions with no `[storage.parquet]` in the
        /// configuration are a problem, named with the setting; with the
        /// table, or with nothing packed, they are not.
        #[test]
        fn packed_versions_without_storage_parquet_are_a_problem() {
            let packed = Examination {
                packed: 2,
                ..sound()
            };
            assert_eq!(
                problems(&tenant(Ok(packed.clone()), false), HOUR, NOW, false),
                [
                    "2 version(s) are packed into Parquet files, and the configuration has no [storage.parquet]: serve refuses to start until the table is put back"
                ],
                "without the table"
            );
            assert_eq!(
                problems(&tenant(Ok(packed), false), HOUR, NOW, true),
                Vec::<String>::new(),
                "with the table"
            );
            assert_eq!(
                problems(&tenant(Ok(sound()), false), HOUR, NOW, false),
                Vec::<String>::new(),
                "nothing packed"
            );
        }

        /// A Store that opened and whose objects the storage did not read
        /// is named as that, with the error's kind and the system's error
        /// number when there is one, and never as a catalog that does not
        /// open; any other failed examination says so with its error.
        #[test]
        fn objects_that_cannot_be_read_are_told_apart_from_a_catalog() {
            let unread = |kind, os_error| {
                problems(
                    &tenant(
                        Err(Unexamined::Examine(ExamineError::Objects {
                            kind,
                            os_error,
                        })),
                        false,
                    ),
                    HOUR,
                    NOW,
                    true,
                )
            };
            assert_eq!(
                unread(std::io::ErrorKind::PermissionDenied, Some(libc::EACCES)),
                ["its objects cannot be read: permission denied (os error 13)"],
                "a file the process may not read"
            );
            assert_eq!(
                unread(std::io::ErrorKind::TimedOut, None),
                ["its objects cannot be read: timed out"],
                "a service's failure has a kind and no system error number"
            );
            assert_eq!(
                problems(
                    &tenant(
                        Err(Unexamined::Examine(ExamineError::Failed(StoreError::Io))),
                        false
                    ),
                    HOUR,
                    NOW,
                    true,
                ),
                ["it could not be examined: Io"],
                "any other failure, with its error"
            );
        }

        #[test]
        fn a_sweep_is_stalled_only_once_a_version_waited_longer_than_the_interval() {
            let waited = |since| Examination {
                due: 1,
                oldest_due_since: Some(since),
                ..sound()
            };
            let ok = waited(datetime!(2026-10-25 11:00 UTC));
            assert_eq!(
                problems(&tenant(Ok(ok), false), HOUR, NOW, true),
                Vec::<String>::new()
            );
            let stalled = waited(datetime!(2026-10-25 10:59:59 UTC));
            assert_eq!(
                problems(&tenant(Ok(stalled), false), HOUR, NOW, true),
                [
                    "1 version(s) due for purge, the oldest longer than purge_interval: the sweep is not keeping up"
                ],
                "one second past purge_interval is a stalled sweep"
            );
        }

        /// `check` names a tenant key and the master key past half their
        /// wrap limits, counts each as a problem, and prints the master
        /// key's count; nothing below half is a problem.
        #[test]
        fn check_names_keys_past_half_their_wrap_limit() {
            let s = setup();
            let id = s.create("acme");
            let out = s.run(Command::Check).expect("nothing wrong");
            assert_eq!(out[1]["master_key_wraps"], 1, "acme's key wrapped once");
            assert_eq!(out[1]["master_key_problem"], Value::Null, "below half");
            {
                let tenants = s.tenants();
                let tenant = TenantId::parse(&id).expect("id");
                let store = tenants.store(tenant).expect("store");
                store
                    .conn_for_test()
                    .execute(
                        "INSERT INTO key_use (tenant_key_id, wraps) VALUES (?1, ?2)",
                        rusqlite::params![tenants.tenant_key_id_for_test(tenant), 1_i64 << 31],
                    )
                    .expect("a count past half");
                tenants
                    .conn_for_test()
                    .execute("UPDATE master_key_use SET wraps = ?1", [(1_i64 << 31) + 5])
                    .expect("a count past half");
            }
            let mut printed = Vec::new();
            let found = run(&s.config, &Command::Check, &mut printed);
            assert!(
                matches!(found, Err(CommandError::CheckFound(2))),
                "two keys: {found:?}"
            );
            let lines: Vec<Value> = String::from_utf8(printed)
                .expect("text")
                .lines()
                .map(|l| serde_json::from_str(l).expect("json"))
                .collect();
            let tenant_problems = lines[0]["problems"].as_array().expect("a list");
            assert_eq!(tenant_problems.len(), 1, "{tenant_problems:?}");
            assert!(
                tenant_problems[0]
                    .as_str()
                    .is_some_and(|p| p.contains("its tenant key has made 2147483648")),
                "{tenant_problems:?}"
            );
            assert_eq!(lines[1]["master_key_wraps"], (1_u64 << 31) + 5, "the count");
            assert!(
                lines[1]["master_key_problem"]
                    .as_str()
                    .is_some_and(|p| p.contains("rekey master")),
                "{}",
                lines[1]
            );
            assert_eq!(lines[1]["problems"], 2, "both keys");
        }

        #[test]
        fn check_reports_each_tenant_and_a_summary_and_exits_1_on_a_problem() {
            let s = setup();
            let id = s.create("acme");
            let out = s.run(Command::Check).expect("nothing wrong");
            assert_eq!(out.len(), 2);
            assert_eq!(out[0]["tenant"], id.as_str());
            assert_eq!(out[0]["problems"], json!([]));
            assert_eq!(out[1]["tenants"], 1);
            assert_eq!(out[1]["problems"], 0);

            let tenant = TenantId::parse(&id).expect("id");
            let version = {
                let tenants = s.tenants();
                let store = tenants.store(tenant).expect("store");
                let (found, body) = vcon(UUID, "kept");
                let Ok(crate::store::Created::New(v)) =
                    store.create(&Caller { key: KeyId([1; 8]) }, &found, &body)
                else {
                    panic!("stored")
                };
                v
            };
            let objects = s.config.data_dir.join("tenants").join(&id).join("objects");
            let name = version.to_string();
            std::fs::remove_file(objects.join(&name[..2]).join(&name)).expect("remove");
            std::fs::write(objects.join(format!("{version}.tmp")), b"x").expect("leftover");
            let mut printed = Vec::new();
            let found = run(&s.config, &Command::Check, &mut printed);
            assert!(
                matches!(found, Err(CommandError::CheckFound(1))),
                "{found:?}"
            );
            let lines: Vec<Value> = String::from_utf8(printed)
                .expect("text")
                .lines()
                .map(|l| serde_json::from_str(l).expect("json"))
                .collect();
            assert_eq!(lines[0]["damaged"], json!([version.to_string()]));
            assert_eq!(lines[0]["leftovers"], json!([format!("{version}.tmp")]));
            assert_eq!(lines[1]["problems"], 1);
            assert!(
                objects.join(format!("{version}.tmp")).exists(),
                "check reports leftovers; it does not remove them"
            );
            let server = datadir::lock(&s.config.data_dir, Sharing::Serve).expect("a server");
            assert!(matches!(
                s.run(Command::Check),
                Err(CommandError::DataDir(LockError::InUse(Sharing::Alone)))
            ));
            drop(server);
        }

        #[test]
        fn a_whole_audit_log_is_no_problem() {
            assert_eq!(audit_problem(Standing::Whole), None, "nothing to name");
        }

        #[test]
        fn an_audit_log_behind_says_what_was_put_back() {
            assert_eq!(
                audit_problem(Standing::Behind).as_deref(),
                Some(
                    "its audit log is behind the newest server checkpoint: its catalog was put \
                     back from an older copy, and serve refuses its requests; put back the \
                     newest copy of its catalog"
                ),
                "the problem"
            );
        }

        #[test]
        fn an_audit_log_that_differs_says_it_was_changed() {
            assert_eq!(
                audit_problem(Standing::Differs).as_deref(),
                Some(
                    "its audit log differs from what the newest server checkpoint holds of it: \
                     its catalog was changed or put back from another copy, and serve refuses \
                     its requests; put back the newest copy of its catalog"
                ),
                "the problem"
            );
        }

        #[test]
        fn an_audit_log_that_could_not_be_read_says_it_is_refused_until_read() {
            assert_eq!(
                audit_problem(Standing::Unchecked).as_deref(),
                Some(
                    "its audit log could not be read to compare it with the newest server \
                     checkpoint, and serve refuses its requests until a request finds it \
                     readable and whole"
                ),
                "the problem"
            );
        }

        /// One record in tenant `id`'s log, then a checkpoint run.
        fn audited(s: &Setup, id: TenantId) {
            let tenants = s.tenants();
            tenants
                .store(id)
                .expect("its store")
                .log(&crate::audit::Entry {
                    actor: crate::audit::Actor::Cli,
                    action: crate::audit::Action::Retention,
                    target: None,
                    version: None,
                    status: crate::audit::NO_ANSWER,
                })
                .expect("recorded");
            tenants.checkpoint_tick(
                std::time::Duration::from_secs(120),
                crate::audit::checkpoint::SignatureScheme::Ed25519,
                None,
                &|| false,
            );
        }

        /// The catalog files of tenant `id`, by path, read now.
        fn catalog_of(s: &Setup, id: TenantId) -> Vec<(std::path::PathBuf, Vec<u8>)> {
            let dir = s.config.data_dir.join("tenants").join(id.to_string());
            std::fs::read_dir(&dir)
                .expect("list")
                .map(|e| e.expect("entry").path())
                .filter(|p| p.to_string_lossy().contains("catalog.sqlite"))
                .map(|p| {
                    let bytes = std::fs::read(&p).expect("read");
                    (p, bytes)
                })
                .collect()
        }

        #[test]
        fn check_names_a_tenant_whose_audit_log_was_put_back() {
            let s = setup();
            let acme = TenantId::parse(&s.create("acme")).expect("id");
            let beta = TenantId::parse(&s.create("beta")).expect("id");
            audited(&s, acme);
            audited(&s, beta);
            let old = catalog_of(&s, acme);
            audited(&s, acme);
            for (path, _) in catalog_of(&s, acme) {
                std::fs::remove_file(path).expect("removed");
            }
            for (path, bytes) in &old {
                std::fs::write(path, bytes).expect("put back");
            }
            let mut printed = Vec::new();
            let found = run(&s.config, &Command::Check, &mut printed);
            assert!(
                matches!(found, Err(CommandError::CheckFound(1))),
                "one problem: {found:?}"
            );
            let lines: Vec<Value> = String::from_utf8(printed)
                .expect("text")
                .lines()
                .map(|l| serde_json::from_str(l).expect("json"))
                .collect();
            let of = |id: TenantId| {
                lines
                    .iter()
                    .find(|l| l["tenant"] == id.to_string())
                    .unwrap_or_else(|| panic!("a line for {id}: {lines:?}"))
                    .clone()
            };
            assert_eq!(
                of(acme)["problems"],
                json!([audit_problem(Standing::Behind).expect("a problem")]),
                "acme is named, behind"
            );
            assert_eq!(of(beta)["problems"], json!([]), "beta is whole");
        }

        #[test]
        fn check_of_a_server_with_no_server_checkpoint_names_no_audit_problem() {
            let s = setup();
            s.create("acme");
            let out = s.run(Command::Check).expect("nothing wrong");
            assert_eq!(out[0]["problems"], json!([]), "no checkpoint yet");
        }
    }

    /// The commands that run alone are refused while a server holds the
    /// data directory; the others run beside it.
    #[test]
    fn beside_a_server_only_the_beside_commands_run() {
        let s = setup();
        let tenant = s.create("acme");
        let server = datadir::lock(&s.config.data_dir, Sharing::Serve).expect("a server");
        for command in [
            Command::TenantCreate {
                name: "beta".to_owned(),
                retention: None,
            },
            Command::TenantRemove {
                id: tenant.clone(),
                force: true,
                override_holds: false,
            },
        ] {
            assert!(
                matches!(
                    s.run(command.clone()),
                    Err(CommandError::DataDir(LockError::InUse(Sharing::Alone)))
                ),
                "{command:?}"
            );
        }
        s.run(Command::TenantList).expect("beside");
        s.run(Command::TenantSetRetention {
            id: tenant.clone(),
            retention: "1y".to_owned(),
        })
        .expect("beside");
        s.run(Command::KeyList { tenant: None }).expect("beside");
        let made = s
            .run(Command::KeyCreate {
                owner: Owner::Operator { scopes: Vec::new() },
                label: "l".to_owned(),
                life: KeyLife::Default,
            })
            .expect("beside");
        s.run(Command::KeyRevoke {
            id: made[0]["id"].as_str().expect("an id").to_owned(),
        })
        .expect("beside");
        s.run(Command::AuditExport {
            log: Log::Admin,
            since: None,
        })
        .expect("beside");
        s.run(Command::Backup {
            to: s._dir.path().join("backup"),
        })
        .expect("beside");
        drop(server);
        assert_eq!(s.run(Command::TenantList).expect("listed").len(), 1);
    }

    /// A command beside a server opens without recovery, so a create the
    /// server has in progress stays; one that runs alone recovers.
    #[test]
    fn only_a_command_that_runs_alone_recovers() {
        let s = setup();
        s.create("acme");
        let in_progress = TenantId::generate().to_string();
        std::fs::create_dir(s.config.data_dir.join("tenants").join(&in_progress))
            .expect("a directory with no row");
        s.run(Command::TenantList).expect("listed");
        s.run(Command::KeyList { tenant: None }).expect("listed");
        assert!(
            s.tenant_dirs().contains(&in_progress),
            "left by beside commands"
        );
        s.create("beta");
        assert!(
            !s.tenant_dirs().contains(&in_progress),
            "removed by an alone command"
        );
    }

    #[test]
    fn a_master_key_other_users_may_read_stops_every_command() {
        let s = setup();
        s.create("acme");
        chmod(s.master(), 0o644);
        let error = s.run(Command::TenantList).expect_err("refused");
        let path = s.master().display();
        assert_eq!(
            error.to_string(),
            format!(
                "the master key cannot be read: master_key {path}: other users may read or \
                 change the file (mode 0644); run `chmod 600 {path}`, or `chmod 640 {path}` for \
                 a group that only reads it"
            ),
            "the command stops with the rule's text, naming the key, the file and the fix"
        );
    }

    #[test]
    fn rekey_master_refuses_a_new_key_other_users_may_read_under_its_option() {
        let s = setup();
        s.create("acme");
        let new_file = s.master().with_file_name("new.key");
        std::fs::write(&new_file, [0x5c; 32]).expect("new key");
        chmod(&new_file, 0o644);
        let error = s
            .run(Command::RekeyMaster {
                new_master: Some(new_file.clone()),
                to_backend: None,
                acknowledge_backups: false,
            })
            .expect_err("refused");
        assert!(
            error
                .to_string()
                .contains(&format!("--new-master {}: other users", new_file.display())),
            "{error}"
        );
    }

    /// A second master key file beside the configuration's, mode 0600.
    fn new_master_file(s: &Setup) -> std::path::PathBuf {
        let new_file = s.master().with_file_name("new.key");
        std::fs::write(&new_file, [0x5d; 32]).expect("new key");
        chmod(&new_file, 0o600);
        new_file
    }

    fn to_file(new_master: &std::path::Path) -> Command {
        Command::RekeyMaster {
            new_master: Some(new_master.to_path_buf()),
            to_backend: Some("file".to_owned()),
            acknowledge_backups: false,
        }
    }

    #[test]
    fn rekey_master_to_backend_file_moves_the_data_to_the_new_master_key() {
        let mut s = setup();
        s.create("acme");
        let new_file = new_master_file(&s);
        let out = s.run(to_file(&new_file)).expect("moved");
        let new_id = Key::load_master(&new_file).expect("key").id().to_string();
        assert_eq!(out.len(), 1, "one line: {out:?}");
        assert_eq!(out[0]["backend"], "file", "the target backend");
        assert_eq!(out[0]["master_key_id"], new_id.as_str(), "the new key");
        assert_eq!(out[0]["moved"], true, "server.sqlite moved");
        assert_eq!(out[0]["tenants"], 1, "one tenant");
        assert!(
            out[0]["next"]
                .as_str()
                .is_some_and(|n| n.contains("destroy every copy of the old master key")),
            "what comes next: {out:?}"
        );
        s.config.master_key = Some(new_file);
        assert_eq!(
            s.run(Command::TenantList).expect("listed").len(),
            1,
            "the tenant opens under the new key"
        );
    }

    #[test]
    fn rekey_master_to_backend_file_run_again_says_nothing_was_left() {
        let s = setup();
        s.create("acme");
        let new_file = new_master_file(&s);
        s.run(to_file(&new_file)).expect("moved");
        let out = s.run(to_file(&new_file));
        // The configuration still names the old key: the data is under the
        // new one, so nothing is left to move.
        let out = out.expect("a run after completion succeeds");
        assert_eq!(out[0]["moved"], false, "nothing moved: {out:?}");
        assert!(out[0].get("tenants").is_none(), "no count: {out:?}");
    }

    #[test]
    fn rekey_master_to_a_backend_this_release_lacks_is_refused_by_name() {
        let s = setup();
        s.create("acme");
        let new_file = new_master_file(&s);
        let before = std::fs::read(s.config.data_dir.join("server.sqlite")).expect("read");
        let error = s
            .run(Command::RekeyMaster {
                new_master: Some(new_file),
                to_backend: Some("pkcs11".to_owned()),
                acknowledge_backups: false,
            })
            .expect_err("refused");
        assert!(
            matches!(error, CommandError::BackendLater(BackendKind::Pkcs11)),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "--to-backend pkcs11: this release moves the keys only to a master key file \
             (--to-backend file) or to the transit engine of HashiCorp Vault or OpenBao \
             (vault-transit, openbao-transit)",
            "the text"
        );
        assert_eq!(
            std::fs::read(s.config.data_dir.join("server.sqlite")).expect("read"),
            before,
            "nothing changed"
        );
    }

    /// A `[key_wrap.openbao-transit]` table for `s`, at `address`, with its
    /// token file beside the master key.
    fn with_transit(s: &mut Setup, address: &str) {
        let token = s.master().with_file_name("bao.token");
        std::fs::write(&token, "s.token\n").expect("token");
        chmod(&token, 0o600);
        let raw = format!(
            "listen = \"127.0.0.1:1\"\ndata_dir = {:?}\nmaster_key = {:?}\n\
             [tls]\ncert = \"c\"\nkey = \"k\"\n\
             [key_wrap.openbao-transit]\naddress = {address:?}\nkey = \"vcon\"\n\
             token_file = {token:?}\nallow_http = true\ntimeout = 2\n",
            s.config.data_dir,
            s.master()
        );
        s.config = crate::config::parse(&raw).expect("a configuration");
    }

    /// The files of the data directory a move to a key backend writes or
    /// replaces, as they are.
    fn root_files(s: &Setup) -> Vec<Option<Vec<u8>>> {
        ["server.sqlite", tenants::ROOT_FILE, "registry.key.next"]
            .map(|f| std::fs::read(s.config.data_dir.join(f)).ok())
            .to_vec()
    }

    #[test]
    fn rekey_master_to_a_transit_engine_without_its_table_is_refused() {
        let s = setup();
        s.create("acme");
        let before = root_files(&s);
        let error = s.run(to_bao()).expect_err("refused");
        assert_eq!(
            error.to_string(),
            "the key backend cannot be used: --to-backend openbao-transit needs the \
             [key_wrap.openbao-transit] table in the configuration: the service's address, its \
             key and the file of its token",
            "the text"
        );
        assert_eq!(root_files(&s), before, "nothing changed");
    }

    #[test]
    fn rekey_master_to_a_transit_engine_that_is_not_there_changes_nothing() {
        let mut s = setup();
        s.create("acme");
        let closed = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
            format!("http://{}", listener.local_addr().expect("address"))
        };
        with_transit(&mut s, &closed);
        let before = root_files(&s);
        let error = s.run(to_bao()).expect_err("refused");
        assert!(
            matches!(&error, CommandError::KeyBackend(why)
            if why.starts_with(&format!(
                "the key backend is unavailable: openbao-transit at {closed}: "
            ))),
            "{error:?}"
        );
        assert_eq!(root_files(&s), before, "nothing changed");
        assert_eq!(
            s.run(Command::TenantList).expect("listed").len(),
            1,
            "still opens under the master key"
        );
    }

    #[test]
    fn rekey_master_flags_that_do_not_go_together_are_refused() {
        let s = setup();
        s.create("acme");
        let new_file = new_master_file(&s);
        let before = root_files(&s);
        for (command, why) in [
            (
                Command::RekeyMaster {
                    new_master: None,
                    to_backend: None,
                    acknowledge_backups: false,
                },
                "rekey master needs --new-master <file>, or --to-backend with a key backend",
            ),
            (
                Command::RekeyMaster {
                    new_master: None,
                    to_backend: Some("file".to_owned()),
                    acknowledge_backups: false,
                },
                "rekey master needs --new-master <file>, or --to-backend with a key backend",
            ),
            (
                Command::RekeyMaster {
                    new_master: Some(new_file.clone()),
                    to_backend: Some("openbao-transit".to_owned()),
                    acknowledge_backups: false,
                },
                "--new-master names a master key file; a move to a key backend takes none",
            ),
        ] {
            let error = s.run(command).expect_err(why);
            assert!(
                matches!(&error, CommandError::RekeyFlags(text) if *text == why),
                "{error:?}"
            );
        }
        assert_eq!(root_files(&s), before, "nothing changed");
    }

    fn to_bao() -> Command {
        Command::RekeyMaster {
            new_master: None,
            to_backend: Some("openbao-transit".to_owned()),
            acknowledge_backups: false,
        }
    }

    #[test]
    fn rekey_master_to_an_unknown_backend_is_refused() {
        let s = setup();
        let new_file = new_master_file(&s);
        let error = s
            .run(Command::RekeyMaster {
                new_master: Some(new_file),
                to_backend: Some("filez".to_owned()),
                acknowledge_backups: false,
            })
            .expect_err("refused");
        assert!(
            matches!(&error, CommandError::NoSuchBackend(name) if name == "filez"),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "--to-backend filez is not a key backend: file, aws-kms, gcp-kms, azure-key-vault, \
             vault-transit, openbao-transit or pkcs11",
            "the text names every backend"
        );
    }

    #[test]
    fn rekey_master_to_backend_file_with_the_same_key_is_refused() {
        let s = setup();
        assert!(
            matches!(s.run(to_file(s.master())), Err(CommandError::SameMasterKey)),
            "the key in use"
        );
    }

    #[test]
    fn rekey_master_to_backend_file_is_refused_while_a_server_runs() {
        let s = setup();
        let new_file = new_master_file(&s);
        let server = datadir::lock(&s.config.data_dir, Sharing::Serve).expect("a server");
        assert!(
            matches!(
                s.run(to_file(&new_file)),
                Err(CommandError::DataDir(LockError::InUse(Sharing::Alone)))
            ),
            "the data directory is in use"
        );
        drop(server);
    }

    #[test]
    fn rekey_master_refuses_a_registry_whose_root_a_backend_wraps() {
        for to_backend in [None, Some("file".to_owned())] {
            let s = setup();
            s.create("acme");
            let new_file = new_master_file(&s);
            let reference = crate::key_wrap::blob::WrapRef::new(BackendKind::Pkcs11, "vcon-1")
                .expect("a reference");
            let blob = crate::key_wrap::blob::Blob::new(reference, vec![1])
                .expect("a blob")
                .encode();
            let root_file = s.config.data_dir.join(tenants::ROOT_FILE);
            std::fs::write(&root_file, blob).expect("write");
            chmod(&root_file, 0o600);
            let before = std::fs::read(s.config.data_dir.join("server.sqlite")).expect("read");
            let error = s
                .run(Command::RekeyMaster {
                    new_master: Some(new_file),
                    to_backend: to_backend.clone(),
                    acknowledge_backups: false,
                })
                .expect_err("refused");
            assert!(
                matches!(
                    error,
                    CommandError::Open(RegistryError::RootWrapped(Some(BackendKind::Pkcs11), _))
                ),
                "{to_backend:?}: {error:?}"
            );
            assert_eq!(
                std::fs::read(s.config.data_dir.join("server.sqlite")).expect("read"),
                before,
                "{to_backend:?}: nothing changed"
            );
        }
    }

    #[test]
    fn rekey_master_to_backend_file_with_no_tenants_moves_the_empty_registry() {
        let mut s = setup();
        s.run(Command::TenantList).expect("makes the registry");
        let new_file = new_master_file(&s);
        let out = s.run(to_file(&new_file)).expect("moved");
        assert_eq!(out[0]["tenants"], 0, "no tenant: {out:?}");
        s.config.master_key = Some(new_file);
        assert_eq!(
            s.run(Command::TenantList).expect("listed").len(),
            0,
            "opens under the new key"
        );
    }

    #[cfg(feature = "s3")]
    #[test]
    fn an_export_secret_other_users_may_read_is_refused_under_export_s3() {
        let s = setup();
        let secret = s.master().with_file_name("export.secret");
        std::fs::write(&secret, "k3y-0123\n").expect("secret");
        chmod(&secret, 0o644);
        let mut config = s.config.clone();
        config.export = crate::config::parse(&format!(
            "listen = \"127.0.0.1:1\"\ndata_dir = \"/d\"\nmaster_key = \"/m\"\n\
             [tls]\ncert = \"c\"\nkey = \"k\"\n\
             [export.s3]\nendpoint = \"http://127.0.0.1:9\"\nregion = \"eu-west-3\"\n\
             access_key_id = \"id\"\nsecret_access_key_file = {secret:?}\nallow_http = true\n"
        ))
        .expect("a configuration")
        .export;
        let error = s3_target(&config, "vcon", "").err().expect("refused");
        let text = error.to_string();
        assert!(
            text.contains(&format!(
                "export.s3.secret_access_key_file {}: other users",
                secret.display()
            )),
            "{text}"
        );
        assert!(!text.contains("k3y"), "{text}");
    }

    /// A user or membership command that fails in the registry says what
    /// every other command says for the same failure.
    #[test]
    fn a_user_commands_registry_failure_is_the_registrys_error() {
        for (failure, words) in [
            (
                TenantError::AuditFailed,
                "the audit record could not be written",
            ),
            (
                TenantError::WrongKey,
                "is not the one server.sqlite was made under",
            ),
        ] {
            let error = CommandError::from(UserError::Registry(failure));
            assert!(
                matches!(error, CommandError::Tenant(e) if e == failure),
                "{failure:?} is carried as the registry's error: {error:?}"
            );
            assert!(error.to_string().contains(words), "{error}");
        }
        assert!(
            matches!(
                CommandError::from(UserError::NoUser),
                CommandError::User(UserError::NoUser)
            ),
            "a refusal stays a user error"
        );
    }

    #[test]
    fn a_wrong_master_key_is_named() {
        let s = setup();
        s.create("acme");
        std::fs::write(s.master(), [0x5b; 32]).expect("another key");
        let error = s.run(Command::TenantList).expect_err("refused");
        assert!(matches!(error, CommandError::WrongMasterKey), "{error:?}");
        assert!(error.to_string().contains("master key"), "{error}");
        std::fs::write(s.master(), [0x5a; 31]).expect("short key");
        let error = s.run(Command::TenantList).expect_err("refused");
        assert!(matches!(error, CommandError::MasterKey(_)), "{error:?}");
    }

    #[test]
    fn backup_prints_what_it_copied_and_check_finds_the_copy_whole() {
        let s = setup();
        s.create("acme");
        s.create("globex");
        let to = s._dir.path().join("backup");
        let out = s.run(Command::Backup { to: to.clone() }).expect("backs up");
        assert_eq!(
            out,
            [serde_json::json!({
                "tenants": 2,
                "versions": 0,
                "tries": 1,
                "backend": "file",
                "master_key_id": Key::load_master(s.master()).expect("master").id().to_string(),
                "not_copied": [],
            })]
        );
        let copy = Setup {
            _dir: tempfile::tempdir().expect("temp dir"),
            config: Config {
                data_dir: to,
                ..s.config.clone()
            },
        };
        let checked = copy.run(Command::Check).expect("check finds no problem");
        assert_eq!(checked.last().expect("a summary")["problems"], 0);
        let names: Vec<_> = copy
            .run(Command::TenantList)
            .expect("lists")
            .iter()
            .map(|t| t["name"].clone())
            .collect();
        assert_eq!(names, ["acme", "globex"]);
    }

    /// Every file of the data directory is in the backup, or named as left
    /// out on purpose; and the master key, which is all that opens the
    /// backup, is not in it.
    #[test]
    fn a_backup_forgets_no_file_and_never_holds_the_master_key() {
        use crate::tenants::backup::copies;
        let s = setup();
        std::fs::write(s.master(), [0x5a, 0xc3].repeat(16)).expect("a key to look for");
        let id = s.create("acme");
        store_one(&s, &id);
        let data = &s.config.data_dir;
        #[cfg(feature = "fleet")]
        crate::inventory::instance_id(data).expect("the instance's id");
        // As a move of the root stopped part way leaves it.
        std::fs::write(data.join("registry.key.next"), b"next").expect("a file");
        let to = s._dir.path().join("backup");
        let out = s.run(Command::Backup { to: to.clone() }).expect("backs up");
        assert_eq!(
            out[0]["not_copied"],
            serde_json::json!([]),
            "the command knows every file"
        );
        assert_eq!(
            copies::forgotten(data, &to),
            Vec::<std::path::PathBuf>::new(),
            "a file the server makes is copied, or named in LEFT_OUT"
        );
        let master = Key::load_master(s.master()).expect("the master key");
        assert_eq!(
            copies::holding(&to, &master),
            Vec::<std::path::PathBuf>::new(),
            "the master key is in no file of the backup"
        );
        assert!(
            !to.join(tenants::ROOT_FILE).exists(),
            "and there is no registry.key under a master key file"
        );
    }

    /// A copy made by 0.6.2 to 0.6.4 with the root in a key backend: `check`
    /// says which file is missing and where it is. Nothing is asked of the
    /// service, which is not there.
    #[test]
    fn check_of_a_copy_without_its_root_says_how_to_repair_it() {
        let mut s = setup();
        s.create("acme");
        with_transit(&mut s, "http://127.0.0.1:1");
        s.config.key_wrap.backend = Some(BackendKind::OpenbaoTransit);
        s.config.master_key = None;
        let error = s.run(Command::Check).expect_err("refused");
        assert!(
            matches!(error, CommandError::Open(RegistryError::NoRoot)),
            "{error:?}"
        );
        let said = error.to_string();
        for part in [
            "registry.key is missing",
            "releases 0.6.2 to 0.6.4 left the file out",
            "copy registry.key into it from the data directory it was made of",
        ] {
            assert!(said.contains(part), "{part:?} is in {said:?}");
        }
        assert!(
            !said.contains("server.sqlite is under the master key file"),
            "it does not say what it cannot know: {said}"
        );
    }

    #[test]
    fn a_backup_path_already_there_is_refused() {
        let s = setup();
        let to = s._dir.path().join("backup");
        std::fs::create_dir(&to).expect("dir");
        let error = s.run(Command::Backup { to }).expect_err("refused");
        assert!(
            matches!(error, CommandError::Backup(BackupError::Exists)),
            "{error:?}"
        );
    }

    /// Words the message of `error` must hold to say what went wrong. The
    /// matches have no catch-all arm, so a new error fails to compile here
    /// until its words are given.
    fn says(error: &CommandError) -> &'static str {
        match error {
            CommandError::DataDir(_) => "the data directory is in use",
            CommandError::MasterKey(_) => "the master key cannot be read",
            // The step, the file and the error under it, all three.
            CommandError::Open(_) => "opening /srv/data/server.sqlite failed: disk I/O error",
            CommandError::WrongMasterKey => "is not the one server.sqlite was made under",
            CommandError::WrongDatabaseKey => {
                "is not the one the registry in the catalog database was made under"
            }
            CommandError::BadPeriod(_) => "\"7w\" is not a period",
            CommandError::NotSealed(_) => "if its private key is lost, this backup is lost",
            CommandError::Sealed(_) => "what could be read of the backup is written",
            CommandError::NeedOldRoot(_) => {
                "2 sealed backup(s) open only with the root key this would replace, or may need it"
            }
            CommandError::UnknownKey => "no key has this id",
            CommandError::User(e) => match e {
                UserError::CliOnly => "command line",
                UserError::BadLabel => "a user label is",
                UserError::BadIdentity => "an issuer is an https:// URL",
                UserError::IdentityTaken => "an active user has this issuer and subject",
                UserError::NoUser => "no user has this id",
                UserError::Deactivated => "the user is deactivated",
                UserError::NoTenant => "no tenant has this id",
                UserError::Closing => "being removed",
                UserError::BadRoles => "reader, producer, records, legal, auditor and tenant-admin",
                UserError::OverCap => "outside the tenant's role cap",
                UserError::BadCap => "a role cap is one or more of",
                UserError::NoMembership => "the user has no such membership",
                UserError::Registry(_) => "could not be read or written",
            },
            CommandError::Output(_) => "the output could not be written",
            CommandError::SameMasterKey => "already in use",
            CommandError::KeyBackend(_) => "the key backend cannot be used: openbao-transit at",
            CommandError::RekeyFlags(_) => "rekey master needs --new-master",
            CommandError::BackendLater(_) => "only to a master key file",
            CommandError::NoSuchBackend(_) => "is not a key backend",
            CommandError::CheckFound(_) => "check found 2 problem(s)",
            CommandError::RecheckFound(_) => "recheck found 4 vCon(s) that break a rule",
            CommandError::Decryption(_) => "decryption.key_dir /etc/keys/x.pem",
            CommandError::RestoreUndid(_) => "3 thing(s) the restore undid are still undone",
            CommandError::LogFile { .. } => "the exported log /srv/before.jsonl cannot be read",
            CommandError::NoSharedRecord => "give --since",
            CommandError::Storage(_) => "the storage cannot be used: bucket \"vcon\"",
            CommandError::BadLevel(_) => "\"most\" is not a metadata level",
            CommandError::BadTime(_) => "\"yesterday\" is not an RFC 3339 time",
            CommandError::BadTarget(_) => "\"s3://\" is not a directory or an s3://bucket/prefix",
            CommandError::NoS3 => "[export.s3] or [storage.s3]",
            CommandError::Export(_) => "another export wrote",
            CommandError::Move { .. } => "running storage move-objects again moves the rest",
            CommandError::VconFile { .. } => "the vCon file /srv/old.vcon cannot be read",
            CommandError::Convert(_) => "the vCon is not converted: a vCon in the signed form",
            CommandError::CatalogMove(_) => "the database is not empty",
            CommandError::AuditBroken(_) => "breaks at place 3, record 9: leaf; see its report",
            CommandError::VerifyFile { .. } => {
                "/srv/keys.jsonl is not checkpoint key lines: line 2"
            }
            CommandError::AuditVerify(_) => "--trusted-key xyz is not a public key",
            CommandError::Backup(e) => match e {
                BackupError::Exists => "already exists",
                BackupError::KeptChanging => "try again",
                BackupError::Io => "could not be written",
                BackupError::AuditFailed => "audit record",
                BackupError::NoFileBackup => "back up the catalog database with pg_dump",
                BackupError::DoesNotOpen(_) => "does not open, so it was removed: registry.key",
            },
            CommandError::Tenant(e) => match e {
                TenantError::NotFound => "no tenant",
                TenantError::NameTaken => "another tenant has this name",
                TenantError::BadName => "a tenant name is",
                TenantError::BadLabel => "a key's label is",
                TenantError::HoldsVcons => "--force",
                TenantError::UnderHold => "--override-holds",
                TenantError::LimitReached => "rekey master",
                TenantError::AuditFailed => "audit record",
                TenantError::RolledBack => "older copy",
                TenantError::Closing => "being removed",
                TenantError::Busy => "kept the tenant busy",
                TenantError::CliOnly => "command line",
                TenantError::BadScopes => "scopes",
                TenantError::BadExpiry => "1 to 365 days",
                TenantError::BadSetting(_) => "setting",
                TenantError::BadLimit(_) => "a tenant's limits are",
                // Display folds a registry made under another master key
                // into WrongMasterKey's message.
                TenantError::WrongKey => "is not the one server.sqlite was made under",
                TenantError::NoFileBackup => "back up the catalog database with pg_dump",
                TenantError::UnknownSchema(_) => "schema version 11",
                TenantError::Io => "could not be read or written",
            },
        }
    }

    /// With the objects kept in the data directory there is no bucket to
    /// move them to: the command is refused, naming the setting.
    #[test]
    fn storage_move_objects_needs_a_bucket() {
        let s = setup();
        s.create("acme");
        let error = s.run(Command::StorageMoveObjects).expect_err("refused");
        assert!(
            error.to_string().contains("storage.objects = \"s3\""),
            "names the setting: {error}"
        );
    }

    /// Against the test service: a data directory's objects move to the
    /// bucket, byte for byte; the vCon then reads back from the bucket, no
    /// object file is left, and a second run moves nothing.
    #[cfg(feature = "backend-tests")]
    #[test]
    fn storage_move_objects_moves_each_tenants_objects_to_the_bucket() {
        use crate::backend::Objects;
        let s = setup();
        let id = s.create("acme");
        store_one(&s, &id);
        let tenant = TenantId::parse(&id).expect("an id");
        let local = s.config.data_dir.join("tenants").join(&id).join("objects");
        let files = || {
            crate::backend::local::LocalObjects::new(local.clone(), Arc::new(OsFs))
                .list()
                .expect("listed")
                .into_iter()
                .filter(|name| crate::ids::VersionId::parse(name).is_some())
                .count()
        };
        assert_eq!(files(), 1, "one object file");
        let (bucket, mut settings) = crate::backend::s3::remote::bucket(false);
        let secret = crate::backend::s3::remote::secret_file();
        settings.secret_access_key_file = Some(secret.1.clone());
        let mut config = s.config.clone();
        config.storage = crate::config::Storage {
            objects: crate::config::ObjectStore::S3(settings),
            parquet: None,
        };
        let moving = |config: &Config| -> Vec<Value> {
            let mut out = Vec::new();
            run(config, &Command::StorageMoveObjects, &mut out).expect("moved");
            String::from_utf8(out)
                .expect("text")
                .lines()
                .map(|l| serde_json::from_str(l).expect("a JSON line"))
                .collect()
        };
        assert_eq!(
            moving(&config),
            [
                json!({"tenant": id, "moved": 1, "missing": 0}),
                json!({"moved": 1})
            ],
            "one object moved, and nothing missing"
        );
        assert_eq!(files(), 0, "no object file is left");
        assert_eq!(
            bucket.tenant(tenant).list().expect("listed").len(),
            1,
            "the object is in the bucket"
        );
        let tenants = Tenants::open_beside_in(
            &config.data_dir,
            Key::load_master(config.master_key.as_deref().expect("a master key file"))
                .expect("master"),
            Arc::new(OsFs),
            Arc::new(SystemClock),
            crate::backend::ObjectPlace::S3(bucket.clone()),
            &crate::backend::Catalogs::Local,
        )
        .expect("opens");
        let (_, body) = vcon(UUID, "exported");
        assert_eq!(
            tenants
                .store(tenant)
                .expect("its store")
                .get(&Caller { key: KeyId([7; 8]) }, UUID.parse().expect("uuid"))
                .expect("reads")
                .body,
            body,
            "the vCon reads back from the bucket"
        );
        drop(tenants);
        assert_eq!(
            moving(&config),
            [
                json!({"tenant": id, "moved": 0, "missing": 0}),
                json!({"moved": 0})
            ],
            "a second run moves nothing"
        );
    }

    /// `tenant limits <id>` with each (flag name, text).
    fn limits(s: &Setup, id: &str, change: &[(&str, &str)]) -> Result<Vec<Value>, CommandError> {
        s.run(Command::TenantLimits {
            id: id.to_owned(),
            change: change
                .iter()
                .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
                .collect(),
        })
    }

    fn recount(s: &Setup, id: &str) -> Result<Vec<Value>, CommandError> {
        s.run(Command::TenantRecount { id: id.to_owned() })
    }

    #[test]
    fn tenant_limits_sets_values_and_prints_each_with_its_source() {
        let s = setup();
        let id = s.create("acme");
        let out = limits(&s, &id, &[("rate", "10"), ("bytes", "none")]).expect("set");
        assert_eq!(out.len(), 1, "one line: {out:?}");
        assert_eq!(out[0]["id"], id.as_str(), "{out:?}");
        let shown = &out[0]["limits"];
        assert_eq!(
            shown["rate"],
            json!({"value": 10, "source": "tenant"}),
            "{out:?}"
        );
        assert_eq!(
            shown["bytes"],
            json!({"value": null, "source": "tenant"}),
            "{out:?}"
        );
        assert_eq!(
            shown["vcons"],
            json!({"value": null, "source": "server"}),
            "{out:?}"
        );
    }

    #[test]
    fn tenant_limits_with_no_flag_prints_the_values_and_the_usage() {
        let s = setup();
        let id = s.create("acme");
        store_one(&s, &id);
        limits(&s, &id, &[("vcons", "5")]).expect("set");
        let out = limits(&s, &id, &[]).expect("read");
        assert_eq!(out[0]["limits"]["vcons"]["value"], 5, "{out:?}");
        assert_eq!(out[0]["usage"]["vcons"], 1, "{out:?}");
        assert_eq!(out[0]["usage"]["versions"], 1, "{out:?}");
    }

    #[test]
    fn tenant_limits_set_on_the_command_line_are_the_registry_s() {
        let s = setup();
        let id = s.create("acme");
        limits(&s, &id, &[("key_rate", "3"), ("key_burst", "6")]).expect("set");
        let tenant = TenantId::parse(&id).expect("an id");
        let (own, _) = s.tenants().limits_of(tenant).expect("read");
        assert_eq!(
            own.key_rate,
            Some(crate::limits::Setting::Value(3)),
            "the rate, as a server reads it"
        );
        assert_eq!(
            own.key_burst,
            Some(crate::limits::Setting::Value(6)),
            "and its burst"
        );
    }

    #[test]
    fn default_returns_a_value_to_the_server_s() {
        let s = setup();
        let id = s.create("acme");
        limits(&s, &id, &[("vcons", "5")]).expect("set");
        let out = limits(&s, &id, &[("vcons", "default")]).expect("set");
        assert_eq!(
            out[0]["limits"]["vcons"],
            json!({"value": null, "source": "server"}),
            "{out:?}"
        );
    }

    #[test]
    fn tenant_recount_sets_the_counter_to_the_rows() {
        let s = setup();
        let id = s.create("acme");
        store_one(&s, &id);
        let store = s
            .tenants()
            .store(TenantId::parse(&id).expect("an id"))
            .expect("the store");
        // A counter that differs from the rows, as `check` would report.
        // With no quota a create keeps no counter row, so the row is
        // written whole.
        let planted = store
            .conn_for_test()
            .execute(
                "INSERT OR REPLACE INTO tenant_usage (only, bytes, versions, vcons) \
                 VALUES (1, 1, 9, 99)",
                [],
            )
            .expect("a wrong counter");
        assert_eq!(planted, 1, "the counter row is there");
        assert_eq!(
            store.usage().expect("the counter").vcons,
            99,
            "the server reads the wrong counter before the recount"
        );
        drop(store);
        let out = recount(&s, &id).expect("counted");
        assert_eq!(out[0]["id"], id.as_str(), "{out:?}");
        assert_eq!(out[0]["usage"]["vcons"], 1, "{out:?}");
        assert_eq!(out[0]["usage"]["versions"], 1, "{out:?}");
        let kept = s
            .tenants()
            .store(TenantId::parse(&id).expect("an id"))
            .expect("the store")
            .usage()
            .expect("the counter");
        assert_eq!(kept.to_json(), out[0]["usage"], "the counter is the count");
    }

    #[test]
    fn tenant_limits_and_recount_run_beside_a_server() {
        for command in [
            Command::TenantLimits {
                id: String::new(),
                change: Vec::new(),
            },
            Command::TenantRecount { id: String::new() },
        ] {
            assert_eq!(command.work().sharing(), Sharing::Beside, "{command:?}");
        }
    }

    #[test]
    fn tenant_limits_of_an_unknown_or_malformed_tenant_are_not_found() {
        let s = setup();
        for id in [TenantId::generate().to_string(), "not-an-id".to_owned()] {
            assert_eq!(
                tenant_error(limits(&s, &id, &[("vcons", "1")])),
                TenantError::NotFound,
                "{id}"
            );
            assert_eq!(
                tenant_error(limits(&s, &id, &[])),
                TenantError::NotFound,
                "{id}: nor its view"
            );
            assert_eq!(
                tenant_error(recount(&s, &id)),
                TenantError::NotFound,
                "{id}"
            );
        }
    }

    #[test]
    fn a_bad_limit_is_refused_with_its_reason_and_changes_nothing() {
        let s = setup();
        let id = s.create("acme");
        limits(&s, &id, &[("vcons", "4")]).expect("set");
        for change in [
            [("vcons", "0")],
            [("vcons", "many")],
            [("rate_burst", "3")],
            [("bytes", "-1")],
        ] {
            let error = limits(&s, &id, &change).expect_err("refused");
            assert!(
                matches!(error, CommandError::Tenant(TenantError::BadLimit(_))),
                "{change:?}: {error:?}"
            );
            assert!(!error.to_string().is_empty(), "{change:?}: a reason");
        }
        let out = limits(&s, &id, &[]).expect("read");
        assert_eq!(out[0]["limits"]["vcons"]["value"], 4, "unchanged: {out:?}");
    }

    #[test]
    fn a_rate_past_its_bound_is_refused() {
        let s = setup();
        let id = s.create("acme");
        let error = limits(&s, &id, &[("rate", "1000001")]).expect_err("refused");
        assert!(
            matches!(error, CommandError::Tenant(TenantError::BadLimit(_))),
            "{error:?}"
        );
    }

    #[test]
    fn the_largest_bytes_and_a_rate_of_one_are_taken() {
        let s = setup();
        let id = s.create("acme");
        let largest = i64::MAX.to_string();
        let out = limits(&s, &id, &[("bytes", &largest), ("rate", "1")]).expect("set");
        assert_eq!(out[0]["limits"]["bytes"]["value"], i64::MAX, "{out:?}");
        assert_eq!(out[0]["limits"]["rate"]["value"], 1, "{out:?}");
        let past = (u64::MAX).to_string();
        assert!(
            limits(&s, &id, &[("bytes", &past)]).is_err(),
            "past the largest quota"
        );
    }

    #[test]
    fn default_on_a_value_never_set_changes_nothing() {
        let s = setup();
        let id = s.create("acme");
        let out = limits(&s, &id, &[("rate", "default")]).expect("set");
        assert_eq!(
            out[0]["limits"]["rate"],
            json!({"value": null, "source": "server"}),
            "{out:?}"
        );
        let tenant = TenantId::parse(&id).expect("an id");
        assert!(
            s.tenants().limit_rows_for_test(tenant).is_empty(),
            "no row was written"
        );
    }

    #[test]
    fn recount_of_an_empty_tenant_is_zero() {
        let s = setup();
        let id = s.create("acme");
        let out = recount(&s, &id).expect("counted");
        assert_eq!(
            out[0]["usage"],
            json!({"bytes": 0, "versions": 0, "vcons": 0}),
            "{out:?}"
        );
    }

    /// One vCon stored in the tenant `id`.
    fn store_one(s: &Setup, id: &str) {
        let store = s
            .tenants()
            .store(TenantId::parse(id).expect("an id"))
            .expect("the store");
        let (found, body) = vcon(UUID, "exported");
        store
            .create(&Caller { key: KeyId([7; 8]) }, &found, &body)
            .expect("stored");
    }

    /// Every file under `dir`, by its path there, with its bytes.
    fn files_under(
        dir: &std::path::Path,
    ) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        fn walk(
            dir: &std::path::Path,
            base: &std::path::Path,
            out: &mut std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>,
        ) {
            for entry in std::fs::read_dir(dir).expect("read the directory") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    walk(&path, base, out);
                } else {
                    let bytes = std::fs::read(&path).expect("read the file");
                    out.insert(path.strip_prefix(base).expect("under").to_owned(), bytes);
                }
            }
        }
        let mut out = std::collections::BTreeMap::new();
        walk(dir, dir, &mut out);
        out
    }

    /// Each command that changes no data, alone (`check`, `recheck` and
    /// `audit erasures-missing` without `--apply`, a `migrate` with nothing
    /// to do) or beside a server (`audit export`), leaves every byte of
    /// the data directory as it was, `lock` and `lock.commands` too: with
    /// `lock` empty, and with the id a stopped server left there. An
    /// upgrade proves the new binary's `check` changes nothing this way
    /// (issue #449). The reads that record themselves in an audit log (the
    /// lists, `tenant limits`, `tenant role-cap`, `backup`, `export
    /// parquet`) change that log, and never a lock file.
    #[test]
    fn a_command_that_changes_no_data_changes_no_byte_of_the_data_directory() {
        let s = setup();
        let id = s.create("acme");
        store_one(&s, &id);
        key_with(&s, &id, KeyLife::Default).expect("a key");
        s.run(Command::UserAdd {
            label: "ops".to_owned(),
            identity: None,
        })
        .expect("a user");
        let log = s._dir.path().join("before.jsonl");
        let mut exported = Vec::new();
        run(
            &s.config,
            &Command::AuditExport {
                log: Log::Tenant(id.clone()),
                since: None,
            },
            &mut exported,
        )
        .expect("the log exported");
        std::fs::write(&log, exported).expect("the log written");
        // Anything the setup left to do on open is done before the first
        // look: the registry and the tenant's catalog are current.
        s.run(Command::Check).expect("a clean check");
        // `backup` and `export parquet` write to a new place each time.
        let runs = std::cell::Cell::new(0);
        let elsewhere = |name: &str| {
            runs.set(runs.get() + 1);
            s._dir.path().join(format!("{name}-{}", runs.get()))
        };
        // Each command, whether it records itself in an audit log (which
        // is data it changes), and how it runs.
        type Runs<'a> = Box<dyn Fn() -> Result<(), CommandError> + 'a>;
        let commands: Vec<(&str, bool, Runs)> = vec![
            ("check", false, Box::new(|| s.run(Command::Check).map(drop))),
            (
                "recheck",
                false,
                // The stored vCon is an older form, which recheck reports.
                Box::new(|| {
                    match s.run(Command::Recheck(crate::commands::recheck::Request {
                        tenant: None,
                        apply: false,
                    })) {
                        Err(CommandError::RecheckFound(1)) => Ok(()),
                        other => other.map(drop),
                    }
                }),
            ),
            (
                "audit erasures-missing",
                false,
                Box::new(|| {
                    s.run(Command::AuditErasuresMissing(
                        crate::commands::restore::Request {
                            tenant: id.clone(),
                            log: log.clone(),
                            since: None,
                            apply: false,
                            trust_index: false,
                            erase_shared: false,
                        },
                    ))
                    .map(drop)
                }),
            ),
            (
                "migrate",
                false,
                Box::new(|| migrate(&s.config, &mut Vec::new())),
            ),
            (
                "tenant list",
                true,
                Box::new(|| s.run(Command::TenantList).map(drop)),
            ),
            (
                "tenant limits",
                true,
                Box::new(|| {
                    s.run(Command::TenantLimits {
                        id: id.clone(),
                        change: Vec::new(),
                    })
                    .map(drop)
                }),
            ),
            (
                "tenant role-cap",
                true,
                Box::new(|| s.run(Command::TenantRoleCap { id: id.clone() }).map(drop)),
            ),
            (
                "key list",
                true,
                Box::new(|| s.run(Command::KeyList { tenant: None }).map(drop)),
            ),
            (
                "user list",
                true,
                Box::new(|| s.run(Command::UserList).map(drop)),
            ),
            (
                "backup",
                true,
                Box::new(|| {
                    s.run(Command::Backup {
                        to: elsewhere("backup"),
                    })
                    .map(drop)
                }),
            ),
            (
                "export parquet",
                true,
                Box::new(|| {
                    s.run(Command::ExportParquet {
                        tenant: id.clone(),
                        to: elsewhere("parquet").display().to_string(),
                        since: Some("2000-01-01T00:00:00Z".to_owned()),
                        until: None,
                        omit_names: false,
                    })
                    .map(drop)
                }),
            ),
            (
                "audit export",
                false,
                Box::new(|| {
                    s.run(Command::AuditExport {
                        log: Log::Admin,
                        since: None,
                    })
                    .map(drop)
                }),
            ),
        ];
        let data = &s.config.data_dir;
        for left in ["", "4242424\n"] {
            std::fs::write(data.join("lock"), left).expect("the lock file");
            std::fs::write(data.join("lock.commands"), "").expect("the commands' lock file");
            for (name, audited, command) in &commands {
                let before = files_under(data);
                let done = command();
                assert!(done.is_ok(), "{name} with lock {left:?}: {done:?}");
                let after = files_under(data);
                // A command that records itself changes the catalog that
                // holds the log, and still never a lock file.
                let watched = |path: &std::path::Path| {
                    !audited
                        || path
                            .to_str()
                            .is_some_and(|p| ["lock", "lock.commands"].contains(&p))
                };
                let changed: Vec<&std::path::PathBuf> = before
                    .keys()
                    .chain(after.keys())
                    .filter(|path| watched(path) && before.get(*path) != after.get(*path))
                    .collect();
                assert!(
                    changed.is_empty(),
                    "{name} with lock {left:?} changed {changed:?}"
                );
            }
        }
    }

    #[test]
    fn tenant_set_metadata_prints_the_level_and_list_shows_it() {
        let s = setup();
        let id = s.create("acme");
        let out = s
            .run(Command::TenantSetMetadata {
                id: id.clone(),
                metadata: "counts".to_owned(),
            })
            .expect("set");
        assert_eq!(
            out,
            [json!({ "id": id, "metadata": "counts" })],
            "the command prints the tenant and its level"
        );
        assert_eq!(
            s.run(Command::TenantList).expect("listed")[0]["metadata"],
            "counts",
            "the list shows the level"
        );
        assert!(
            matches!(
                s.run(Command::TenantSetMetadata {
                    id: id.clone(),
                    metadata: "most".to_owned(),
                }),
                Err(CommandError::BadLevel(text)) if text == "most"
            ),
            "a level that is not one is refused, naming it"
        );
        assert_eq!(
            tenant_error(s.run(Command::TenantSetMetadata {
                id: TenantId::generate().to_string(),
                metadata: "full".to_owned(),
            })),
            TenantError::NotFound,
            "a tenant id no tenant has is not found"
        );
    }

    /// The export runs beside a server, at the tenant's level, and prints
    /// one line; it is refused beside a command that runs alone.
    #[test]
    fn export_parquet_runs_beside_a_server_and_prints_what_it_wrote() {
        let s = setup();
        let id = s.create("acme");
        store_one(&s, &id);
        s.run(Command::TenantSetMetadata {
            id: id.clone(),
            metadata: "counts".to_owned(),
        })
        .expect("set");
        let to = s._dir.path().join("export");
        let export = Command::ExportParquet {
            tenant: id.clone(),
            to: to.display().to_string(),
            since: Some("2000-01-01T00:00:00Z".to_owned()),
            until: None,
            omit_names: false,
        };
        let server = datadir::lock(&s.config.data_dir, Sharing::Serve).expect("a server");
        let out = s.run(export.clone()).expect("exports beside a server");
        drop(server);
        assert_eq!(out.len(), 1, "{out:?}");
        let line = &out[0];
        let manifest = format!("tenant={id}/manifest/00000000000000000001.json");
        assert_eq!(line["tenant"], id, "the line names the tenant");
        assert_eq!(
            line["metadata"], "counts",
            "the export is at the tenant's level"
        );
        assert_eq!(
            line["to"],
            to.display().to_string(),
            "the line names the target"
        );
        assert_eq!(line["manifest"], manifest, "the line names the manifest");
        assert_eq!(line["seq"], 1, "the first export to the target");
        assert_eq!(line["files"], 1, "one store date, one file");
        assert_eq!(line["rows"], 1, "the one vCon stored");
        assert_eq!(line["skipped"], 0, "nothing was purged during the run");
        assert_eq!(line["unread"], 0, "every body was read");
        let m: Value =
            serde_json::from_slice(&std::fs::read(to.join(&manifest)).expect("the manifest"))
                .expect("JSON");
        assert_eq!(m["bytes"], line["bytes"], "the bytes the manifest names");
        assert_eq!(
            m["since"], "2000-01-01T00:00:00Z",
            "the manifest records --since"
        );
        let alone = datadir::lock(&s.config.data_dir, Sharing::Alone).expect("alone");
        assert!(
            matches!(
                s.run(export),
                Err(CommandError::DataDir(LockError::InUse(Sharing::Beside)))
            ),
            "an export does not run beside a command that runs alone"
        );
        drop(alone);
    }

    /// `9999-12-31` is a usual way to say that a range has no end.
    #[test]
    fn an_export_bound_outside_the_nanosecond_range_does_not_panic() {
        let s = setup();
        let id = s.create("acme");
        for (since, until) in [
            (Some("0001-01-01T00:00:00Z"), Some("9999-12-31T23:59:59Z")),
            (Some("9999-12-31T23:59:59Z"), None),
            (None, Some("0001-01-01T00:00:00Z")),
        ] {
            let dir = tempfile::tempdir().expect("temp dir");
            let done = s.run(Command::ExportParquet {
                tenant: id.clone(),
                to: dir.path().join("out").display().to_string(),
                since: since.map(str::to_owned),
                until: until.map(str::to_owned),
                omit_names: false,
            });
            assert!(done.is_ok(), "{since:?} to {until:?}: {done:?}");
        }
    }

    #[test]
    fn export_parquet_refuses_a_bad_time_target_or_tenant() {
        let s = setup();
        let id = s.create("acme");
        let export = |to: &str, since: Option<&str>, until: Option<&str>| Command::ExportParquet {
            tenant: id.clone(),
            to: to.to_owned(),
            since: since.map(str::to_owned),
            until: until.map(str::to_owned),
            omit_names: false,
        };
        let dir = s._dir.path().join("out").display().to_string();
        assert!(
            matches!(
                s.run(export(&dir, Some("yesterday"), None)),
                Err(CommandError::BadTime(t)) if t == "yesterday"
            ),
            "a word that is not an RFC 3339 time is refused, naming it"
        );
        assert!(
            matches!(
                s.run(export(&dir, None, Some("2026-13-01T00:00:00Z"))),
                Err(CommandError::BadTime(_))
            ),
            "a month 13 is not a time"
        );
        assert!(
            matches!(
                s.run(export("s3://", None, None)),
                Err(CommandError::BadTarget(t)) if t == "s3://"
            ),
            "an s3:// URL with no bucket is refused, naming it"
        );
        assert!(
            matches!(
                s.run(export("s3://reports/vcon", None, None)),
                Err(CommandError::NoS3)
            ),
            "no S3 service is configured"
        );
        assert_eq!(
            tenant_error(s.run(Command::ExportParquet {
                tenant: TenantId::generate().to_string(),
                to: dir.clone(),
                since: None,
                until: None,
                omit_names: false,
            })),
            TenantError::NotFound,
            "an unknown tenant is not found"
        );
        assert!(
            !std::path::Path::new(&dir).exists(),
            "a refused export writes nothing"
        );
    }

    #[test]
    fn each_error_says_what_went_wrong() {
        let tenant = [
            TenantError::NotFound,
            TenantError::NameTaken,
            TenantError::BadName,
            TenantError::BadLabel,
            TenantError::HoldsVcons,
            TenantError::UnderHold,
            TenantError::LimitReached,
            TenantError::AuditFailed,
            TenantError::Closing,
            TenantError::Busy,
            TenantError::CliOnly,
            TenantError::BadScopes,
            TenantError::BadExpiry,
            TenantError::BadSetting(crate::settings::SettingError::UnknownName),
            TenantError::BadLimit(crate::limits::BadLimit::UnknownName),
            TenantError::WrongKey,
            TenantError::NoFileBackup,
            TenantError::UnknownSchema(11),
            TenantError::Io,
        ]
        .map(CommandError::Tenant);
        let backup = [
            BackupError::Exists,
            BackupError::KeptChanging,
            BackupError::Io,
            BackupError::AuditFailed,
            BackupError::NoFileBackup,
            BackupError::DoesNotOpen("registry.key: No such file or directory".to_owned()),
        ]
        .map(CommandError::Backup);
        let rest = [
            CommandError::DataDir(LockError::InUse(Sharing::Alone)),
            CommandError::MasterKey(crate::envelope::KeyError::WrongSize),
            CommandError::Open(RegistryError::failed(
                tenants::OpenStep::OpenCatalog,
                std::path::PathBuf::from("/srv/data/server.sqlite"),
                io::Error::other("disk I/O error"),
            )),
            CommandError::WrongMasterKey,
            CommandError::WrongDatabaseKey,
            CommandError::BadPeriod("7w".to_owned()),
            CommandError::UnknownKey,
            CommandError::Output(io::Error::other("closed")),
            CommandError::SameMasterKey,
            CommandError::KeyBackend("openbao-transit at https://bao:8200: HTTP 503".to_owned()),
            CommandError::RekeyFlags(
                "rekey master needs --new-master <file>, or --to-backend with a key backend",
            ),
            CommandError::BackendLater(BackendKind::Pkcs11),
            CommandError::NoSuchBackend("hsm".to_owned()),
            CommandError::CheckFound(2),
            CommandError::RecheckFound(4),
            CommandError::Decryption(
                "decryption.key_dir /etc/keys/x.pem: each file is named <tenant id>.pem".to_owned(),
            ),
            CommandError::RestoreUndid(3),
            CommandError::LogFile {
                path: "/srv/before.jsonl".into(),
                why: "No such file or directory (os error 2)".to_owned(),
            },
            CommandError::NoSharedRecord,
            CommandError::Storage(StorageError(
                "bucket \"vcon\" cannot be reached or read".to_owned(),
            )),
            CommandError::BadLevel("most".to_owned()),
            CommandError::BadTime("yesterday".to_owned()),
            CommandError::BadTarget("s3://".to_owned()),
            CommandError::NoS3,
            CommandError::Export(crate::export::ExportError::Raced("m".to_owned())),
            CommandError::Move {
                tenant: TenantId([1; 16]),
                why: "the bucket could not be written".to_owned(),
            },
            CommandError::VconFile {
                path: "/srv/old.vcon".into(),
                why: "No such file or directory (os error 2)".to_owned(),
            },
            CommandError::Convert(vcon::migrate::MigrateError::NotUnsigned(vcon::Form::Signed)),
            CommandError::CatalogMove("the database is not empty".to_owned()),
            sealing::NotSealed::OneRecipient.into(),
            sealed::SealedError::Incomplete.into(),
            CommandError::NeedOldRoot(2),
            CommandError::AuditBroken(crate::audit::verify::Break {
                kind: crate::audit::verify::BreakKind::Leaf,
                n: 3,
                seq: Some(9),
            }),
            CommandError::VerifyFile {
                path: "/srv/keys.jsonl".into(),
                what: "checkpoint key lines",
                why: "line 2 is not a JSON object".to_owned(),
            },
            CommandError::AuditVerify(
                "--trusted-key xyz is not a public key: the lowercase hex digits of an Ed25519 or an \
                 ML-DSA key".to_owned(),
            ),
        ];
        let user = [
            UserError::CliOnly,
            UserError::BadLabel,
            UserError::BadIdentity,
            UserError::IdentityTaken,
            UserError::NoUser,
            UserError::Deactivated,
            UserError::NoTenant,
            UserError::Closing,
            UserError::BadRoles,
            UserError::NoMembership,
            UserError::Registry(TenantError::Io),
        ]
        .map(CommandError::User);
        for error in tenant.into_iter().chain(backup).chain(rest).chain(user) {
            let text = error.to_string();
            assert!(text.contains(says(&error)), "{error:?}: {text}");
        }
    }
}
