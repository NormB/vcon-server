// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The audit log: one record per request, written in the same transaction
//! as the change it describes. A record holds no vCon content, no token
//! and no client address.

use std::io::{self, Write};

use rusqlite::{Connection, params};

use crate::catalog::Cached;
pub use chain::Log;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::ids::{KeyId, UserId, VersionId};
use crate::query::{self, BadQuery};
use crate::reveal::Part;

/// The indexes and the table of a log's hash tree, which a new log and an
/// upgraded one both make: one record at each place, records found by the
/// place they close, and the one row that says where the tree started.
/// A macro, so that both texts are made from it at compile time.
macro_rules! tree_text {
    () => {
        "CREATE UNIQUE INDEX audit_n ON audit (n) WHERE n IS NOT NULL;
CREATE INDEX audit_closes ON audit (closes) WHERE closes IS NOT NULL;
CREATE TABLE audit_chain (
    one INTEGER PRIMARY KEY NOT NULL CHECK (one = 0),
    legacy_max_seq INTEGER NOT NULL,
    legacy_count INTEGER NOT NULL
);
"
    };
}

/// The tables of a log's checkpoints and of the keys that sign them, as
/// every catalog declares them.
macro_rules! signed_text {
    () => {
        "CREATE TABLE audit_checkpoint (
    n INTEGER PRIMARY KEY NOT NULL CHECK (n > 0),
    frontier BLOB NOT NULL,
    payload BLOB NOT NULL,
    signature BLOB NOT NULL CHECK (length(signature) IN (64, 2420, 3309, 4627)),
    key_id BLOB NOT NULL CHECK (length(key_id) = 16),
    at TEXT NOT NULL
);
CREATE TABLE audit_signing_key (
    ordinal INTEGER PRIMARY KEY NOT NULL CHECK (ordinal >= 0),
    key_id BLOB NOT NULL UNIQUE CHECK (length(key_id) = 16),
    public BLOB NOT NULL CHECK (length(public) IN (32, 1312, 1952, 2592)),
    seed BLOB NOT NULL CHECK (length(seed) = 32)
);
"
    };
}

/// The audit table, part of every catalog that holds a log. `counted` is 1
/// for a record [`count_many`] made, the only kind a count adds to, and 0
/// for a record of one request ([`record`]). `n` is the record's place in
/// the log's hash tree and `leaf` its leaf (`chain::leaf_hash`), both NULL
/// for a record from before the tree; `closes` is the place of the counted
/// record a record closes. `purpose`, `signer_kid`, `signer_alg` and
/// `signer_check` are the record's [`chain::Detail`], NULL for a record
/// that has none (every record before version 16): `signer_kid` and
/// `signer_alg` are both set or both NULL, and `signer_check` is NULL
/// when checking was off. `fingerprint` is the keyed fingerprint of the
/// party an `erase_party` record erased, NULL for every other record (and
/// every record before version 17). The columns after `count` are
/// declared as `COUNTED_COLUMN`, `TREE_COLUMNS`, `DETAIL_COLUMNS` and
/// `FINGERPRINT_COLUMN` add them to an older log, so a new log and an
/// upgraded one are declared alike.
pub const SCHEMA: &str = concat!(
    "
CREATE TABLE audit (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT,
    version TEXT,
    status INTEGER,
    count INTEGER NOT NULL
, counted INTEGER NOT NULL DEFAULT 0 CHECK (counted IN (0, 1)), n INTEGER, leaf BLOB CHECK ((n IS NULL) = (leaf IS NULL) AND (leaf IS NULL OR length(leaf) = 32)), closes INTEGER, purpose TEXT, signer_kid TEXT, signer_alg TEXT, signer_check TEXT CHECK (signer_check IN ('verified', 'unverified')), fingerprint TEXT);
CREATE INDEX audit_counted ON audit (actor, action, status, at);
",
    tree_text!(),
    signed_text!()
);

/// Brings an audit log of catalog schema version 5 to 12 (one older than
/// 5 is made again from [`SCHEMA`], tree included) to version 13: the
/// three columns of the hash tree, NULL for every record there is, and the
/// tree's indexes and table. No record is changed; the tree starts with
/// the log's next record ([`record`]).
pub(crate) const TREE_COLUMNS: &str = concat!(
    "ALTER TABLE audit ADD COLUMN n INTEGER;
ALTER TABLE audit ADD COLUMN leaf BLOB CHECK ((n IS NULL) = (leaf IS NULL) AND (leaf IS NULL OR length(leaf) = 32));
ALTER TABLE audit ADD COLUMN closes INTEGER;
",
    tree_text!(),
    signed_text!()
);

/// Brings an audit log of catalog schema version 5 to 15 (one older than
/// 5 is made again from [`SCHEMA`], the columns included) to version 16:
/// the four columns of a record's [`chain::Detail`], NULL for every record
/// there is. No record is changed, and none is hashed again: a record with
/// no detail has the leaf it always had.
pub(crate) const DETAIL_COLUMNS: &str = "ALTER TABLE audit ADD COLUMN purpose TEXT;
ALTER TABLE audit ADD COLUMN signer_kid TEXT;
ALTER TABLE audit ADD COLUMN signer_alg TEXT;
ALTER TABLE audit ADD COLUMN signer_check TEXT CHECK (signer_check IN ('verified', 'unverified'));
";

/// Brings an audit log of catalog schema version 5 to 16 (one older than
/// 5 is made again from [`SCHEMA`], the column included) to version 17:
/// the column of a record's fingerprint, NULL for every record there is.
/// No record is changed, and none is hashed again.
pub(crate) const FINGERPRINT_COLUMN: &str = "ALTER TABLE audit ADD COLUMN fingerprint TEXT;";

/// Brings an audit log of catalog schema version 13 to 17 to version 18: the
/// tables of its checkpoints and signing keys made again, where a signature
/// and a public key are of any [`checkpoint::SignatureScheme`], with every
/// row as it was. An older log got them with its tree.
pub(crate) const SIGNATURES: &str = concat!(
    "ALTER TABLE audit_checkpoint RENAME TO audit_checkpoint_17;
ALTER TABLE audit_signing_key RENAME TO audit_signing_key_17;
",
    signed_text!(),
    "INSERT INTO audit_checkpoint (n, frontier, payload, signature, key_id, at)
SELECT n, frontier, payload, signature, key_id, at FROM audit_checkpoint_17;
INSERT INTO audit_signing_key (ordinal, key_id, public, seed)
SELECT ordinal, key_id, public, seed FROM audit_signing_key_17;
DROP TABLE audit_checkpoint_17;
DROP TABLE audit_signing_key_17;
"
);

/// Brings an audit log from catalog schema version 9 or earlier (5 to 9:
/// a log made before 5 is made again from [`SCHEMA`], column included) to
/// version 10: the `counted` column, 0 for every record there is.
pub(crate) const COUNTED_COLUMN: &str =
    "ALTER TABLE audit ADD COLUMN counted INTEGER NOT NULL DEFAULT 0 CHECK (counted IN (0, 1));";

/// Marks the records of a log older than version 10 that a count made,
/// the second step of its upgrade. Such a log does not say which they are,
/// so only a record that a count must have made is marked: one at the
/// start of a minute (the only time a count writes) whose count is above
/// 1 (a record of one request is written with 1), or whose action every
/// release from 0.4.0 to 0.4.16 only counted and never recorded. Every
/// other record stays plain. The limits: a count of 1 of another action
/// (an MCP call refused 429 or 503) stays plain, so a count in the very
/// minute of the upgrade makes a second record of that minute, the two
/// adding up to the same total; and a plain record that a count already
/// added to is marked counted, since what each added cannot be told apart.
pub(crate) const COUNTED_BEFORE_10: &str = "
UPDATE audit SET counted = 1
WHERE at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:00Z'
  AND (count > 1
       OR action IN ('health', 'auth_failed', 'wrong_listener', 'listener_full', 'csp_report'));
";

/// Who made a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    /// A caller's key.
    Key(KeyId),
    /// The purge sweep.
    Sweep,
    /// A command run on the host.
    Cli,
    /// `vcon-server audit erasures-missing --apply`, running again an
    /// erasure that a restore from an earlier backup undid.
    Restore,
    /// A user who signed in, by a session.
    User(UserId),
    /// A caller with no known key: its token did not parse, or names a key
    /// id the key table does not hold; or a caller with no known session.
    Unparsed,
}

/// What a request asked for. A refused request records what it asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Create,
    Replace,
    Read,
    /// A read of the vCon's masked view (`?view=masked`): its summary,
    /// with no content.
    ReadMasked,
    /// A read marked as a reveal of one part of the vCon.
    Reveal(Part),
    Delete,
    Purge,
    LegalRead,
    /// A legal read of the version's masked view (`?view=masked`): its
    /// summary, with no content.
    LegalReadMasked,
    /// A legal read marked as a reveal of one part of the version read.
    LegalReveal(Part),
    LegalVersions,
    Restore,
    Hold,
    Release,
    /// A live vCon renewed (`POST /vcons/{uuid}/renew`).
    Renew,
    /// One party's data erased from a live vCon
    /// (`POST /vcons/{uuid}/erase-party`); its target is the uuid, a
    /// slash and the party's index.
    EraseParty,
    /// The vCon's `subject` erased with a party, by a request that asked for
    /// it: beside the `erase_party` record, with its target and version.
    EraseSubject,
    /// The times of a party's parts cut to the day, by a request that asked
    /// for it: beside the `erase_party` record, with its target and version.
    CoarsenTimes,
    /// A live vCon expired by the purge sweep under the tenant's
    /// `live_retention`: deleted as `DELETE /vcons/{uuid}` deletes it.
    Expire,
    /// A vCon's consent record set (`PUT /vcons/{uuid}/consent`).
    ConsentSet,
    /// A vCon's consent record revoked (`DELETE /vcons/{uuid}/consent`).
    ConsentRevoke,
    /// A vCon's consent record read (`GET /vcons/{uuid}/consent`).
    ConsentRead,
    KeyCreate,
    KeyRevoke,
    KeyList,
    KeyInfo,
    Retention,
    Health,
    AuthFailed,
    TenantCreate,
    TenantList,
    TenantRetention,
    TenantRemove,
    RekeyMaster,
    /// The catalogs moved between the data directory and PostgreSQL
    /// (`vcon-server catalog move`).
    CatalogMove,
    RekeyTenant,
    List,
    AuditRead,
    Openapi,
    Backup,
    /// An export of the tenant's versions, as Parquet files.
    Export,
    /// A tenant's metadata level set, in the admin log.
    TenantMetadata,
    /// The tenant's metadata level set, in its own log.
    Metadata,
    /// A tenant's own limits set, in the admin log.
    TenantLimits,
    /// The tenant's own limits set, in its own log.
    Limits,
    /// A tenant's limits and usage read by an operator, in the admin log.
    TenantLimitsRead,
    /// The tenant's usage read by its administrator, in its own log.
    UsageRead,
    /// A request to the MCP server, counted (`count`), not recorded.
    Mcp,
    /// A valid key refused because the listener it came to serves the
    /// other kind of key; counted (`count`), not recorded.
    WrongListener,
    /// A listener that found every one of its places held
    /// (`limits.connections`); counted (`count`), not recorded.
    ListenerFull,
    /// A report of a content-security-policy violation that a browser
    /// sent to the console (`POST /console/csp-report`), under the status
    /// that answered it; counted (`count`), not recorded.
    CspReport,
    /// A scrape of the server's metrics (`GET /metrics`), under the status
    /// that answered it; counted (`count`), not recorded, since a scraper
    /// asks every few seconds.
    Metrics,
    /// Requests of a key refused by a rate of `[limits.rate]`, the key's or
    /// its tenant's: counted by the minute, as one record that says how
    /// many, in the key's tenant log or, for an operator key, the admin
    /// log.
    RateLimited,
    /// A user made, in the admin log.
    UserAdd,
    /// The users listed, in the admin log.
    UserList,
    /// A user deactivated and its memberships removed.
    UserDeactivate,
    /// Roles given to a user in a tenant, or as an operator.
    MembershipGrant,
    /// Roles taken from a user in a tenant, or as an operator.
    MembershipRevoke,
    /// A tenant's role cap set or removed.
    RoleCapSet,
    /// A tenant's role cap read, in the admin log.
    RoleCapRead,
    /// A tenant's settings read by its administrator.
    SettingsRead,
    /// A tenant's settings changed by its administrator.
    SettingsSet,
    /// A tenant's memberships listed by its administrator.
    MembershipList,
    /// A session started for a user who signed in.
    SessionStart,
    /// A session read by its own browser (`GET /session`), counted.
    SessionRead,
    /// A session ended by its user.
    SessionEnd,
    /// A search of the tenant's vCon text (`POST /vcons/search`); its
    /// target is the window searched, never the text.
    Search,
    /// A vCon a search answered as a hit, under its version.
    SearchHit,
    /// A look for a person in every version kept (`POST
    /// /legal/person-find`), with a keyed fingerprint of what was asked; its
    /// target says in numbers what was found and left out.
    PersonFind,
    /// A version the person is in, or may be in.
    PersonFindHit,
    /// The first record of a log's hash tree, written before the first
    /// record of a log that holds records from before the tree: its count
    /// is how many those are. It answers no request.
    AuditChainStart,
    /// The close of a counted record, written by a checkpoint once the
    /// record's minute ended: `closes` names the record and `count` is its
    /// count, which a count adds nothing to after it. It answers no
    /// request.
    CountClosed,
    /// The publication of a log's checkpoint signing key, written by the
    /// checkpoint that first uses it: the target is the key's id in hex.
    /// It answers no request.
    CheckpointKey,
    /// A read of the server's inventory (`GET /admin/inventory`), under the
    /// status that answered it; counted (`count`), not recorded, as a
    /// scrape of the metrics is.
    Inventory,
}

impl Action {
    /// The name written in the log.
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Create => "create",
            Action::Replace => "replace",
            Action::Read => "read",
            Action::ReadMasked => "read_masked",
            Action::Reveal(Part::Parties) => "reveal_parties",
            Action::Reveal(Part::Subject) => "reveal_subject",
            Action::Reveal(Part::Dialog) => "reveal_dialog",
            Action::Reveal(Part::Analysis) => "reveal_analysis",
            Action::Reveal(Part::Links) => "reveal_links",
            Action::Reveal(Part::All) => "reveal_all",
            Action::Reveal(Part::Audio) => "reveal_audio",
            Action::Delete => "delete",
            Action::Purge => "purge",
            Action::LegalRead => "legal_read",
            Action::LegalReadMasked => "legal_read_masked",
            Action::LegalReveal(Part::Parties) => "legal_reveal_parties",
            Action::LegalReveal(Part::Subject) => "legal_reveal_subject",
            Action::LegalReveal(Part::Dialog) => "legal_reveal_dialog",
            Action::LegalReveal(Part::Analysis) => "legal_reveal_analysis",
            Action::LegalReveal(Part::Links) => "legal_reveal_links",
            Action::LegalReveal(Part::All) => "legal_reveal_all",
            Action::LegalReveal(Part::Audio) => "legal_reveal_audio",
            Action::LegalVersions => "legal_versions",
            Action::Restore => "restore",
            Action::Hold => "hold",
            Action::Release => "release",
            Action::Renew => "renew",
            Action::EraseParty => "erase_party",
            Action::EraseSubject => "erase_subject",
            Action::CoarsenTimes => "coarsen_times",
            Action::Expire => "expire",
            Action::ConsentSet => "consent_set",
            Action::ConsentRevoke => "consent_revoke",
            Action::ConsentRead => "consent_read",
            Action::KeyCreate => "key_create",
            Action::KeyRevoke => "key_revoke",
            Action::KeyList => "key_list",
            Action::KeyInfo => "key_info",
            Action::Retention => "retention",
            Action::Health => "health",
            Action::AuthFailed => "auth_failed",
            Action::TenantCreate => "tenant_create",
            Action::TenantList => "tenant_list",
            Action::TenantRetention => "tenant_retention",
            Action::TenantRemove => "tenant_remove",
            Action::RekeyMaster => "rekey_master",
            Action::CatalogMove => "catalog_move",
            Action::RekeyTenant => "rekey_tenant",
            Action::List => "list",
            Action::AuditRead => "audit_read",
            Action::Openapi => "openapi",
            Action::Backup => "backup",
            Action::Export => "export",
            Action::TenantMetadata => "tenant_metadata",
            Action::Metadata => "metadata",
            Action::TenantLimits => "tenant_limits",
            Action::Limits => "limits",
            Action::TenantLimitsRead => "tenant_limits_read",
            Action::UsageRead => "usage_read",
            Action::Mcp => "mcp",
            Action::WrongListener => "wrong_listener",
            Action::ListenerFull => "listener_full",
            Action::CspReport => "csp_report",
            Action::Metrics => "metrics",
            Action::RateLimited => "rate_limited",
            Action::UserAdd => "user_add",
            Action::UserList => "user_list",
            Action::UserDeactivate => "user_deactivate",
            Action::MembershipGrant => "membership_grant",
            Action::MembershipRevoke => "membership_revoke",
            Action::RoleCapSet => "role_cap_set",
            Action::RoleCapRead => "role_cap_read",
            Action::SettingsRead => "settings_read",
            Action::SettingsSet => "settings_set",
            Action::MembershipList => "membership_list",
            Action::SessionStart => "session_start",
            Action::SessionRead => "session_read",
            Action::SessionEnd => "session_end",
            Action::Search => "search",
            Action::SearchHit => "search_hit",
            Action::PersonFind => "person_find",
            Action::PersonFindHit => "person_find_hit",
            Action::AuditChainStart => "audit_chain_start",
            Action::CountClosed => "count_closed",
            Action::CheckpointKey => "checkpoint_key",
            Action::Inventory => "inventory",
        }
    }
}

/// One request, as recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub actor: Actor,
    pub action: Action,
    /// The vCon's uuid, or the tenant or key id for an admin action.
    pub target: Option<String>,
    /// The version written, read or purged, if there is one.
    pub version: Option<VersionId>,
    /// The HTTP status answered, or the command's result; [`NO_ANSWER`]
    /// for a record of something that answers no request.
    pub status: u16,
}

/// The `status` of a record that answers no request, such as a listener
/// that filled. No HTTP status is 0. The number is an entry's only: the
/// log's column holds NULL for it (`stored`), and a record read back
/// (`export`, `page`) has `null` there. Catalogs before schema version 5
/// held the number, and the upgrade to 5 replaces it.
pub const NO_ANSWER: u16 = 0;

/// What the log's column holds for an entry's `status`: the status, or
/// NULL for [`NO_ANSWER`]. The one place the number becomes no status.
pub(crate) fn stored(status: u16) -> Option<u16> {
    Some(status).filter(|status| *status != NO_ANSWER)
}

/// Why a record could not be written or exported.
#[derive(Debug)]
pub enum AuditError {
    Sqlite(rusqlite::Error),
    /// A log kept in a database server could not be written or read; the
    /// text says why.
    Database(String),
    Write(io::Error),
    /// A count would pass the largest number a record's count holds
    /// (i64::MAX); the record keeps the count it had.
    CountTooLarge,
}

impl std::fmt::Display for AuditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuditError::Sqlite(e) => write!(f, "sqlite failed: {e}"),
            AuditError::Database(why) => f.write_str(why),
            AuditError::Write(e) => write!(f, "the records could not be written: {e}"),
            AuditError::CountTooLarge => write!(
                f,
                "the record's count is at most {}, so the count was not added",
                i64::MAX
            ),
        }
    }
}

impl From<rusqlite::Error> for AuditError {
    fn from(e: rusqlite::Error) -> AuditError {
        AuditError::Sqlite(e)
    }
}

impl Actor {
    /// The name written in the log: the key id, `sweep`, `cli`, `restore`,
    /// `user:<id>`, or empty.
    pub(crate) fn name(self) -> String {
        match self {
            Actor::User(id) => format!("user:{id}"),
            Actor::Key(id) => id.to_string(),
            Actor::Sweep => "sweep".to_owned(),
            Actor::Cli => "cli".to_owned(),
            Actor::Restore => "restore".to_owned(),
            Actor::Unparsed => String::new(),
        }
    }
}

/// `now` in RFC 3339, in UTC.
pub(crate) fn rfc3339(now: OffsetDateTime) -> String {
    now.to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .expect("every UTC time from the clock formats")
}

/// The start of the minute `now` is in, in UTC: the time of the record
/// [`count`] adds to.
pub(crate) fn minute_of(now: OffsetDateTime) -> OffsetDateTime {
    now.to_offset(time::UtcOffset::UTC)
        .replace_second(0)
        .and_then(|t| t.replace_nanosecond(0))
        .expect("0 is a valid second and nanosecond")
}

/// Appends one record of `log`, at `now`, in `tx`.
pub fn record(
    tx: &Connection,
    log: Log,
    entry: &Entry,
    now: OffsetDateTime,
) -> Result<(), AuditError> {
    record_with(tx, log, entry, chain::Detail::NONE, now)
}

/// Appends one record of `log`, at `now`, in `tx`, with the purpose and
/// signer `detail` holds, when it holds any.
pub fn record_with(
    tx: &Connection,
    log: Log,
    entry: &Entry,
    detail: chain::Detail<'_>,
    now: OffsetDateTime,
) -> Result<(), AuditError> {
    let at = rfc3339(now);
    let actor = entry.actor.name();
    let version = entry.version.map(|v| v.to_string());
    append(
        tx,
        log,
        &chain::Record {
            at: &at,
            actor: &actor,
            action: entry.action.as_str(),
            target: entry.target.as_deref(),
            version: version.as_deref(),
            status: stored(entry.status).map(i64::from),
            counted: false,
            count: 1,
            closes: None,
            detail,
        },
    )
}

/// A log's place or count that is no place: only a changed row holds one.
fn no_place() -> AuditError {
    AuditError::Database("a place in the audit log is out of range".to_owned())
}

/// Appends `record` at the log's next place, with its leaf.
fn append(tx: &Connection, log: Log, record: &chain::Record<'_>) -> Result<(), AuditError> {
    let n = next_place(tx, log, record.at)?;
    insert(tx, log, n, record)
}

/// Inserts `record` at place `n` of `log`, with its leaf. A record with no
/// detail is written by the statement it was written by before there was
/// one, binding no more than it did.
fn insert(tx: &Connection, log: Log, n: u64, record: &chain::Record<'_>) -> Result<(), AuditError> {
    let place = |n: u64| i64::try_from(n).map_err(|_| no_place());
    let leaf = chain::leaf_hash(log, n, record);
    if record.detail.is_none() {
        tx.cached_run(
            "INSERT INTO audit (at, actor, action, target, version, status, count, counted, n, leaf,
                                closes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                record.at,
                record.actor,
                record.action,
                record.target,
                record.version,
                record.status,
                record.count,
                record.counted,
                place(n)?,
                leaf.as_slice(),
                record.closes.map(place).transpose()?,
            ],
        )?;
        return Ok(());
    }
    let signer = record.detail.signer;
    tx.cached_run(
        "INSERT INTO audit (at, actor, action, target, version, status, count, counted, n, leaf,
                            closes, purpose, signer_kid, signer_alg, signer_check, fingerprint)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            record.at,
            record.actor,
            record.action,
            record.target,
            record.version,
            record.status,
            record.count,
            record.counted,
            place(n)?,
            leaf.as_slice(),
            record.closes.map(place).transpose()?,
            record.detail.purpose,
            signer.map(|s| s.kid.as_str()),
            signer.map(|s| s.alg.as_str()),
            signer.and_then(|s| s.check).map(chain::Check::as_str),
            record.detail.fingerprint,
        ],
    )?;
    Ok(())
}

/// The place the log's next record takes: one past the last. A log with no
/// record of the tree starts it here, in the same transaction: the
/// `audit_chain` row names the records before it, and when there are any,
/// place 0 is a record that counts them, at `at`, answering no request.
fn next_place(tx: &Connection, log: Log, at: &str) -> Result<u64, AuditError> {
    let last: Option<i64> =
        tx.cached_row("SELECT max(n) FROM audit WHERE n IS NOT NULL", [], |r| {
            r.get(0)
        })?;
    if let Some(last) = last {
        return u64::try_from(last)
            .ok()
            .and_then(|last| last.checked_add(1))
            .ok_or_else(no_place);
    }
    let (count, max_seq): (i64, i64) = tx.cached_row(
        "SELECT count(*), coalesce(max(seq), 0) FROM audit",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    tx.cached_run(
        "INSERT INTO audit_chain (one, legacy_max_seq, legacy_count) VALUES (0, ?1, ?2)",
        params![max_seq, count],
    )?;
    if count == 0 {
        return Ok(0);
    }
    insert(
        tx,
        log,
        0,
        &chain::Record {
            at,
            actor: "",
            action: Action::AuditChainStart.as_str(),
            target: None,
            version: None,
            status: None,
            counted: false,
            count,
            closes: None,
            detail: chain::Detail::NONE,
        },
    )?;
    Ok(1)
}

/// Adds one to the record for this actor, action and status in the minute
/// of `now`, making it if needed. For requests that could otherwise grow a
/// log one row each: failed authentications and health checks.
pub fn count(
    tx: &Connection,
    log: Log,
    entry: &Entry,
    now: OffsetDateTime,
) -> Result<(), AuditError> {
    count_many(tx, log, entry, now, 1)
}

/// Adds `times` to the record for this actor, action and status in the
/// minute of `now`, making it if needed: [`count`] for what was added up
/// before it is written, so that many requests cost one write.
pub fn count_many(
    tx: &Connection,
    log: Log,
    entry: &Entry,
    now: OffsetDateTime,
    times: u64,
) -> Result<(), AuditError> {
    // A count of nothing makes no record.
    if times == 0 {
        return Ok(());
    }
    let times = i64::try_from(times).unwrap_or(i64::MAX);
    let at = rfc3339(minute_of(now));
    let actor = entry.actor.name();
    let version = entry.version.map(|v| v.to_string());
    let status = stored(entry.status).map(i64::from);
    // Only an open counted record of the tree is added to: a record of one
    // request at the start of a minute has the same time and fields, and
    // keeps its 1; a closed one keeps the count its close holds; and one
    // from before the tree keeps the count the tree's start found.
    // SQLite's `+` gives a REAL past i64::MAX instead of failing, so the
    // UPDATE adds only to a record with room for the sum (?7 is at least
    // 1, so the bound does not overflow), and a record without room is
    // refused, unchanged, as PostgreSQL refuses the sum.
    let added = tx.cached_run(
        "UPDATE audit SET count = count + ?7
         WHERE counted = 1 AND n IS NOT NULL AND at = ?1 AND actor = ?2 AND action = ?3
           AND target IS ?4 AND version IS ?5 AND status IS ?6
           AND NOT EXISTS (SELECT 1 FROM audit c WHERE c.closes = audit.n)
           AND count <= 9223372036854775807 - ?7",
        params![
            at,
            actor,
            entry.action.as_str(),
            entry.target,
            version,
            status,
            times
        ],
    )?;
    if added == 0 {
        let full = tx.cached_row(
            "SELECT EXISTS (SELECT 1 FROM audit
             WHERE counted = 1 AND n IS NOT NULL AND at = ?1 AND actor = ?2 AND action = ?3
               AND target IS ?4 AND version IS ?5 AND status IS ?6
               AND NOT EXISTS (SELECT 1 FROM audit c WHERE c.closes = audit.n))",
            params![
                at,
                actor,
                entry.action.as_str(),
                entry.target,
                version,
                status
            ],
            |row| row.get::<_, bool>(0),
        )?;
        if full {
            return Err(AuditError::CountTooLarge);
        }
        append(
            tx,
            log,
            &chain::Record {
                at: &at,
                actor: &actor,
                action: entry.action.as_str(),
                target: entry.target.as_deref(),
                version: version.as_deref(),
                status,
                counted: true,
                count: times,
                closes: None,
                detail: chain::Detail::NONE,
            },
        )?;
    }
    Ok(())
}

/// Writes every record after `since` as JSON lines, oldest first.
pub fn export(log: &Connection, since: Option<i64>, out: &mut dyn Write) -> Result<(), AuditError> {
    // SQLite reads a negative limit as none.
    lines(log, since.unwrap_or(0), -1, out)
}

/// Writes at most `limit` records after `after` as JSON lines, oldest
/// first: the one rendering both `export` and `page` write.
fn lines(log: &Connection, after: i64, limit: i64, out: &mut dyn Write) -> Result<(), AuditError> {
    let mut rows = log.prepare_cached(
        "SELECT seq, at, actor, action, target, version, status, count, n, leaf, counted, closes,
                purpose, signer_kid, signer_alg, signer_check, fingerprint
         FROM audit WHERE seq > ?1 ORDER BY seq LIMIT ?2",
    )?;
    let mut rows = rows.query(params![after, limit])?;
    while let Some(row) = rows.next()? {
        // A record that answers no request has no status to show.
        let status = row.get::<_, Option<u16>>(6)?;
        let leaf = row.get::<_, Option<Vec<u8>>>(9)?;
        let record = Line {
            seq: row.get(0)?,
            at: row.get(1)?,
            actor: row.get(2)?,
            action: row.get(3)?,
            target: row.get(4)?,
            version: row.get(5)?,
            status: status.map(i64::from),
            count: row.get(7)?,
            n: row.get(8)?,
            leaf: leaf.as_deref().map(chain::hex),
            counted: row.get(10)?,
            closes: row.get(11)?,
            purpose: row.get(12)?,
            signer: LineSigner::of(row.get(13)?, row.get(14)?, row.get(15)?),
            fingerprint: row.get(16)?,
        };
        record.write(out)?;
    }
    Ok(())
}

/// A record as an export writes it, its members in the order of their names.
/// It has `purpose`, `signer` and `fingerprint`, the keyed fingerprint of the
/// party an erasure erased, only when they have a value, so every record
/// written before they existed is exported byte for byte as it was.
#[derive(serde::Serialize)]
pub(crate) struct Line {
    pub(crate) action: String,
    pub(crate) actor: String,
    pub(crate) at: String,
    pub(crate) closes: Option<i64>,
    pub(crate) count: i64,
    pub(crate) counted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) fingerprint: Option<String>,
    pub(crate) leaf: Option<String>,
    pub(crate) n: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) purpose: Option<String>,
    pub(crate) seq: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) signer: Option<LineSigner>,
    pub(crate) status: Option<i64>,
    pub(crate) target: Option<String>,
    pub(crate) version: Option<String>,
}

impl Line {
    /// Writes the record as one line of JSON.
    pub(crate) fn write(&self, out: &mut dyn Write) -> Result<(), AuditError> {
        serde_json::to_writer(&mut *out, self)
            .map_err(io::Error::from)
            .and_then(|()| out.write_all(b"\n"))
            .map_err(AuditError::Write)
    }
}

/// The `signer` of a [`Line`]: `alg` and `kid` and, when checking was on,
/// `check`.
#[derive(serde::Serialize)]
pub(crate) struct LineSigner {
    alg: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    check: Option<String>,
    kid: String,
}

impl LineSigner {
    /// The signer of a record's three columns. One that is NULL while its
    /// partner is not reads as empty text, so a row that was changed is
    /// shown, not hidden, and its leaf then fails.
    pub(crate) fn of(
        kid: Option<String>,
        alg: Option<String>,
        check: Option<String>,
    ) -> Option<LineSigner> {
        (kid.is_some() || alg.is_some() || check.is_some()).then(|| LineSigner {
            alg: alg.unwrap_or_default(),
            check,
            kid: kid.unwrap_or_default(),
        })
    }
}

/// What an audit read asks for: at most `limit` records after the seq
/// `after`, oldest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditQuery {
    pub after: i64,
    pub limit: u32,
}

impl AuditQuery {
    pub const DEFAULT_LIMIT: u32 = 1000;
    pub const MAX_LIMIT: u32 = 10000;

    /// An audit query from its parameters' values, the one rule for them
    /// wherever they come from: `after` a seq (0, the default, is the
    /// start of the log), `limit` 1 to `MAX_LIMIT`.
    pub fn new(after: Option<u64>, limit: Option<u64>) -> Result<AuditQuery, BadQuery> {
        let after = after
            .map(|n| i64::try_from(n).map_err(|_| BadQuery))
            .transpose()?
            .unwrap_or(0);
        let limit = match limit {
            None => AuditQuery::DEFAULT_LIMIT,
            Some(n) => u32::try_from(n)
                .ok()
                .filter(|n| (1..=AuditQuery::MAX_LIMIT).contains(n))
                .ok_or(BadQuery)?,
        };
        Ok(AuditQuery { after, limit })
    }

    /// An audit query from an HTTP query string, which may name `after` and
    /// `limit`, each at most once.
    pub fn from_query(text: Option<&str>) -> Result<AuditQuery, BadQuery> {
        let read = query::pairs(text, &["after", "limit"])?;
        let number = |name| {
            read.get(name)
                .map(|n: &String| n.parse::<u64>().map_err(|_| BadQuery))
                .transpose()
        };
        AuditQuery::new(number("after")?, number("limit")?)
    }
}

/// Writes at most `query.limit` records after `query.after` as JSON lines,
/// oldest first: the first lines `export` writes from the same place.
pub fn page(log: &Connection, query: &AuditQuery, out: &mut dyn Write) -> Result<(), AuditError> {
    lines(log, query.after, i64::from(query.limit), out)
}

/// Reading a log back, for tests.
#[cfg(test)]
pub(crate) mod testing {
    use rusqlite::Connection;
    use serde_json::Value;

    use super::Log;
    use crate::ids::TenantId;

    /// The log the unit tests write: a tenant's, under a fixed id.
    pub(crate) const LOG: Log = Log::Tenant(TenantId([0x5a; 16]));

    /// How many of `records`, export lines parsed, are records of the
    /// hash tree; panics at the first whose leaf is not a leaf of `log`.
    pub(crate) fn leaves_of(records: &[Value], log: Log) -> usize {
        let text: String = records.iter().map(|r| format!("{r}\n")).collect();
        let lines = super::lines::parse(&text).expect("export lines");
        let mut chained = 0;
        for line in &lines {
            if let (Some(n), Some(leaf)) = (line.n, line.leaf) {
                assert_eq!(
                    leaf,
                    super::chain::leaf_hash(log, n, &line.record()),
                    "the leaf at {n} is one of {log:?}"
                );
                chained += 1;
            }
        }
        chained
    }

    /// The records `export` writes after `since`, parsed.
    pub(crate) fn exported(log: &Connection, since: Option<i64>) -> Vec<Value> {
        let mut out = Vec::new();
        super::export(log, since, &mut out).expect("export");
        String::from_utf8(out)
            .expect("UTF-8")
            .lines()
            .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
            .collect()
    }
}

pub mod chain;
pub mod checkpoint;
pub mod lines;
pub mod local_tree;
pub mod server;
pub mod tree;
pub mod verify;

#[cfg(test)]
mod counted_tests;
#[cfg(test)]
mod overflow_tests;

#[cfg(test)]
mod stored_tests;

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use time::macros::datetime;

    use super::testing::exported;
    use super::*;
    use crate::catalog;
    use crate::envelope::Key;

    struct Log {
        _dir: tempfile::TempDir,
        conn: Connection,
    }

    fn log() -> Log {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = Key::generate().expect("key");
        let conn = catalog::open(&dir.path().join("catalog.sqlite"), &key, SCHEMA).expect("opens");
        Log { _dir: dir, conn }
    }

    /// A line has the bytes it had when it was written from a tree of values,
    /// whose members are in the order of their names, with each member that is
    /// left out when it has no value and without them.
    #[test]
    fn a_line_is_written_as_the_tree_of_its_values_was() {
        let text = |t: &str| Some(t.to_owned());
        let line = |detail: bool, check: Option<String>| Line {
            action: "read".to_owned(),
            actor: "a \"key\"\n\u{e9}".to_owned(),
            at: "2026-10-23T12:34:00Z".to_owned(),
            closes: detail.then_some(3),
            count: i64::MAX,
            counted: detail,
            fingerprint: text("fp").filter(|_| detail),
            leaf: detail.then(|| chain::hex(&[0x0f, 0xa0])),
            n: detail.then_some(7),
            purpose: text("support").filter(|_| detail),
            seq: 1,
            signer: LineSigner::of(text("kid").filter(|_| detail), None, check),
            status: detail.then_some(200),
            target: text("t").filter(|_| detail),
            version: None,
        };
        let bare = json!({"seq": 1, "at": "2026-10-23T12:34:00Z", "actor": "a \"key\"\n\u{e9}",
            "action": "read", "target": null, "version": null, "status": null, "count": i64::MAX,
            "n": null, "leaf": null, "counted": false, "closes": null});
        let mut full = bare.clone();
        for (name, value) in [
            ("target", json!("t")),
            ("status", json!(200)),
            ("n", json!(7)),
            ("leaf", json!("0fa0")),
            ("counted", json!(true)),
            ("closes", json!(3)),
            ("fingerprint", json!("fp")),
            ("purpose", json!("support")),
            (
                "signer",
                json!({"alg": "", "kid": "kid", "check": "verified"}),
            ),
        ] {
            full[name] = value;
        }
        for (line, tree) in [
            (line(false, None), bare),
            (line(true, text("verified")), full),
        ] {
            let mut out = Vec::new();
            line.write(&mut out).expect("written to memory");
            assert_eq!(
                String::from_utf8(out).expect("UTF-8"),
                format!("{tree}\n"),
                "the same bytes"
            );
        }
    }

    fn read_by(key: KeyId, status: u16) -> Entry {
        Entry {
            actor: Actor::Key(key),
            action: Action::Read,
            target: Some("01a07da8-c2bb-83e5-b9a2-279e0d16bc46".into()),
            version: Some(VersionId([0x22; 16])),
            status,
        }
    }

    #[test]
    fn records_are_written_and_exported_back() {
        let mut log = log();
        let key = Key::generate().expect("key").id();
        let tx = log.conn.transaction().expect("tx");
        record(
            &tx,
            crate::audit::testing::LOG,
            &read_by(key, 200),
            datetime!(2026-10-23 12:34:56.789 UTC),
        )
        .expect("record");
        let purge = Entry {
            actor: Actor::Sweep,
            action: Action::Purge,
            target: Some("01a07da8-c2bb-83e5-b9a2-279e0d16bc46".into()),
            version: None,
            status: 200,
        };
        record(
            &tx,
            crate::audit::testing::LOG,
            &purge,
            datetime!(2026-10-23 12:35:00 UTC),
        )
        .expect("record");
        tx.commit().expect("commit");
        assert_eq!(
            fields(exported(&log.conn, None)),
            [
                json!({"seq": 1, "at": "2026-10-23T12:34:56.789Z", "actor": key.to_string(),
                       "action": "read", "target": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
                       "version": "22".repeat(16), "status": 200, "count": 1}),
                json!({"seq": 2, "at": "2026-10-23T12:35:00Z", "actor": "sweep",
                       "action": "purge", "target": "01a07da8-c2bb-83e5-b9a2-279e0d16bc46",
                       "version": null, "status": 200, "count": 1}),
            ]
        );
        assert_eq!(
            exported(&log.conn, Some(1)).len(),
            1,
            "only records after seq 1"
        );
        assert_eq!(exported(&log.conn, Some(2)).len(), 0);
    }

    #[test]
    fn times_are_written_in_utc() {
        let mut log = log();
        let key = Key::generate().expect("key").id();
        let tx = log.conn.transaction().expect("tx");
        record(
            &tx,
            crate::audit::testing::LOG,
            &read_by(key, 200),
            datetime!(2026-10-23 14:34:56 +02:00),
        )
        .expect("record");
        tx.commit().expect("commit");
        assert_eq!(exported(&log.conn, None)[0]["at"], "2026-10-23T12:34:56Z");
    }

    /// A listener that filled: a record that answers no request.
    fn filled(target: &str) -> Entry {
        Entry {
            actor: Actor::Unparsed,
            action: Action::ListenerFull,
            target: Some(target.to_owned()),
            version: None,
            status: NO_ANSWER,
        }
    }

    #[test]
    fn a_record_that_answers_no_request_is_read_back_with_no_status() {
        let mut log = log();
        let tx = log.conn.transaction().expect("tx");
        count(
            &tx,
            crate::audit::testing::LOG,
            &filled("listen"),
            datetime!(2026-10-23 12:34:56 UTC),
        )
        .expect("count");
        tx.commit().expect("commit");
        assert_eq!(
            fields(exported(&log.conn, None)),
            [json!({"seq": 1, "at": "2026-10-23T12:34:00Z", "actor": "",
                       "action": "listener_full", "target": "listen",
                       "version": null, "status": null, "count": 1}),],
            "null, not a status no caller was sent"
        );
    }

    #[test]
    fn a_record_with_no_status_is_written_as_a_json_null_in_export_and_in_a_page() {
        let mut log = log();
        let tx = log.conn.transaction().expect("tx");
        count(
            &tx,
            crate::audit::testing::LOG,
            &filled("listen"),
            datetime!(2026-10-23 12:34:56 UTC),
        )
        .expect("count");
        tx.commit().expect("commit");
        for text in [exported_text(&log.conn, None), paged(&log.conn, 0, 10)] {
            assert!(
                text.contains(r#""status":null"#),
                "the member is there: {text}"
            );
            assert!(!text.contains(r#""status":0"#), "and is no number: {text}");
        }
    }

    #[test]
    fn records_with_no_status_are_counted_by_the_minute_like_any_other() {
        let mut log = log();
        let tx = log.conn.transaction().expect("tx");
        for second in [0, 20, 40] {
            let now = datetime!(2026-10-23 12:34:00 UTC) + time::Duration::seconds(second);
            count(&tx, crate::audit::testing::LOG, &filled("listen"), now).expect("count");
        }
        count(
            &tx,
            crate::audit::testing::LOG,
            &filled("operator.listen"),
            datetime!(2026-10-23 12:34:30 UTC),
        )
        .expect("count");
        tx.commit().expect("commit");
        let rows: Vec<_> = exported(&log.conn, None)
            .iter()
            .map(|r| (r["target"].clone(), r["status"].clone(), r["count"].clone()))
            .collect();
        assert_eq!(
            rows,
            [
                ("listen".into(), Value::Null, 3.into()),
                ("operator.listen".into(), Value::Null, 1.into()),
            ],
            "one row for each target, each with no status"
        );
    }

    #[test]
    fn a_record_with_a_status_keeps_it_beside_one_with_none() {
        let mut log = log();
        let tx = log.conn.transaction().expect("tx");
        let health = Entry {
            action: Action::Health,
            target: None,
            status: 200,
            ..filled("listen")
        };
        count(
            &tx,
            crate::audit::testing::LOG,
            &health,
            datetime!(2026-10-23 12:34:00 UTC),
        )
        .expect("count");
        count(
            &tx,
            crate::audit::testing::LOG,
            &filled("listen"),
            datetime!(2026-10-23 12:34:00 UTC),
        )
        .expect("count");
        let failed = Entry {
            status: 503,
            ..health.clone()
        };
        count(
            &tx,
            crate::audit::testing::LOG,
            &failed,
            datetime!(2026-10-23 12:34:00 UTC),
        )
        .expect("count");
        tx.commit().expect("commit");
        let statuses: Vec<_> = exported(&log.conn, None)
            .iter()
            .map(|r| r["status"].clone())
            .collect();
        assert_eq!(
            statuses,
            [200.into(), Value::Null, 503.into()],
            "only the record that answers no request has none"
        );
    }

    #[test]
    fn no_http_status_is_the_number_kept_for_no_answer() {
        assert_eq!(NO_ANSWER, 0, "the number an entry holds in memory");
        assert!(
            axum::http::StatusCode::from_u16(NO_ANSWER).is_err(),
            "it is not a status a server can answer"
        );
    }

    #[test]
    fn counted_records_hold_one_row_per_actor_action_status_and_minute() {
        let mut log = log();
        let health = |status| Entry {
            actor: Actor::Unparsed,
            action: Action::Health,
            target: None,
            version: None,
            status,
        };
        let tx = log.conn.transaction().expect("tx");
        for second in [0, 30, 59] {
            let now = datetime!(2026-10-23 12:34:00 UTC) + time::Duration::seconds(second);
            count(&tx, crate::audit::testing::LOG, &health(200), now).expect("count");
        }
        count(
            &tx,
            crate::audit::testing::LOG,
            &health(200),
            datetime!(2026-10-23 12:35:00 UTC),
        )
        .expect("next minute");
        count(
            &tx,
            crate::audit::testing::LOG,
            &health(503),
            datetime!(2026-10-23 12:34:10 UTC),
        )
        .expect("other status");
        // Same actor, status and minute as the 503 health record above,
        // so only the action keeps the two apart.
        let failed = Entry {
            action: Action::AuthFailed,
            ..health(503)
        };
        count(
            &tx,
            crate::audit::testing::LOG,
            &failed,
            datetime!(2026-10-23 12:34:20 UTC),
        )
        .expect("other action");
        let cli = Entry {
            actor: Actor::Cli,
            ..health(200)
        };
        count(
            &tx,
            crate::audit::testing::LOG,
            &cli,
            datetime!(2026-10-23 12:34:40 UTC),
        )
        .expect("other actor");
        tx.commit().expect("commit");
        let rows: Vec<(String, String, String, u64, u64)> = exported(&log.conn, None)
            .iter()
            .map(|r| {
                (
                    r["at"].as_str().expect("at").to_owned(),
                    r["actor"].as_str().expect("actor").to_owned(),
                    r["action"].as_str().expect("action").to_owned(),
                    r["status"].as_u64().expect("status"),
                    r["count"].as_u64().expect("count"),
                )
            })
            .collect();
        let row = |at: &str, actor: &str, action: &str, status, count| {
            (
                at.to_owned(),
                actor.to_owned(),
                action.to_owned(),
                status,
                count,
            )
        };
        assert_eq!(
            rows,
            [
                row("2026-10-23T12:34:00Z", "", "health", 200, 3),
                row("2026-10-23T12:35:00Z", "", "health", 200, 1),
                row("2026-10-23T12:34:00Z", "", "health", 503, 1),
                row("2026-10-23T12:34:00Z", "", "auth_failed", 503, 1),
                row("2026-10-23T12:34:00Z", "cli", "health", 200, 1),
            ]
        );
    }

    #[test]
    fn a_record_in_a_transaction_that_does_not_commit_is_not_kept() {
        let mut log = log();
        let tx = log.conn.transaction().expect("tx");
        let key = Key::generate().expect("key").id();
        record(
            &tx,
            crate::audit::testing::LOG,
            &read_by(key, 200),
            datetime!(2026-10-23 12:00:00 UTC),
        )
        .expect("record");
        drop(tx);
        assert_eq!(exported(&log.conn, None), Vec::<Value>::new());
    }

    #[test]
    fn every_action_has_its_name_in_the_log() {
        // The name each action has in the logs, which exports and the audit
        // routes give to operators. The match has no catch-all arm, so a
        // new action fails to compile here until its name is written down.
        let named = |action: Action| match action {
            Action::Create => "create",
            Action::Replace => "replace",
            Action::Read => "read",
            Action::ReadMasked => "read_masked",
            Action::Reveal(Part::Parties) => "reveal_parties",
            Action::Reveal(Part::Subject) => "reveal_subject",
            Action::Reveal(Part::Dialog) => "reveal_dialog",
            Action::Reveal(Part::Analysis) => "reveal_analysis",
            Action::Reveal(Part::Links) => "reveal_links",
            Action::Reveal(Part::All) => "reveal_all",
            Action::Reveal(Part::Audio) => "reveal_audio",
            Action::Delete => "delete",
            Action::Purge => "purge",
            Action::LegalRead => "legal_read",
            Action::LegalReadMasked => "legal_read_masked",
            Action::LegalReveal(Part::Parties) => "legal_reveal_parties",
            Action::LegalReveal(Part::Subject) => "legal_reveal_subject",
            Action::LegalReveal(Part::Dialog) => "legal_reveal_dialog",
            Action::LegalReveal(Part::Analysis) => "legal_reveal_analysis",
            Action::LegalReveal(Part::Links) => "legal_reveal_links",
            Action::LegalReveal(Part::All) => "legal_reveal_all",
            Action::LegalReveal(Part::Audio) => "legal_reveal_audio",
            Action::LegalVersions => "legal_versions",
            Action::Restore => "restore",
            Action::Hold => "hold",
            Action::Release => "release",
            Action::Renew => "renew",
            Action::EraseParty => "erase_party",
            Action::EraseSubject => "erase_subject",
            Action::CoarsenTimes => "coarsen_times",
            Action::Expire => "expire",
            Action::ConsentSet => "consent_set",
            Action::ConsentRevoke => "consent_revoke",
            Action::ConsentRead => "consent_read",
            Action::KeyCreate => "key_create",
            Action::KeyRevoke => "key_revoke",
            Action::KeyList => "key_list",
            Action::KeyInfo => "key_info",
            Action::Retention => "retention",
            Action::Health => "health",
            Action::AuthFailed => "auth_failed",
            Action::TenantCreate => "tenant_create",
            Action::TenantList => "tenant_list",
            Action::TenantRetention => "tenant_retention",
            Action::TenantRemove => "tenant_remove",
            Action::RekeyMaster => "rekey_master",
            Action::CatalogMove => "catalog_move",
            Action::RekeyTenant => "rekey_tenant",
            Action::List => "list",
            Action::AuditRead => "audit_read",
            Action::Openapi => "openapi",
            Action::Backup => "backup",
            Action::Export => "export",
            Action::TenantMetadata => "tenant_metadata",
            Action::Metadata => "metadata",
            Action::TenantLimits => "tenant_limits",
            Action::Limits => "limits",
            Action::TenantLimitsRead => "tenant_limits_read",
            Action::UsageRead => "usage_read",
            Action::Mcp => "mcp",
            Action::WrongListener => "wrong_listener",
            Action::ListenerFull => "listener_full",
            Action::CspReport => "csp_report",
            Action::Metrics => "metrics",
            Action::RateLimited => "rate_limited",
            Action::UserAdd => "user_add",
            Action::UserList => "user_list",
            Action::UserDeactivate => "user_deactivate",
            Action::MembershipGrant => "membership_grant",
            Action::MembershipRevoke => "membership_revoke",
            Action::RoleCapSet => "role_cap_set",
            Action::RoleCapRead => "role_cap_read",
            Action::SettingsRead => "settings_read",
            Action::SettingsSet => "settings_set",
            Action::MembershipList => "membership_list",
            Action::SessionStart => "session_start",
            Action::SessionRead => "session_read",
            Action::SessionEnd => "session_end",
            Action::Search => "search",
            Action::SearchHit => "search_hit",
            Action::PersonFind => "person_find",
            Action::PersonFindHit => "person_find_hit",
            Action::AuditChainStart => "audit_chain_start",
            Action::CountClosed => "count_closed",
            Action::CheckpointKey => "checkpoint_key",
            Action::Inventory => "inventory",
        };
        let every = [
            Action::Create,
            Action::Replace,
            Action::Read,
            Action::ReadMasked,
            Action::Reveal(Part::Parties),
            Action::Reveal(Part::Subject),
            Action::Reveal(Part::Dialog),
            Action::Reveal(Part::Analysis),
            Action::Reveal(Part::Links),
            Action::Reveal(Part::All),
            Action::Reveal(Part::Audio),
            Action::Delete,
            Action::Purge,
            Action::LegalRead,
            Action::LegalReadMasked,
            Action::LegalReveal(Part::Parties),
            Action::LegalReveal(Part::Subject),
            Action::LegalReveal(Part::Dialog),
            Action::LegalReveal(Part::Analysis),
            Action::LegalReveal(Part::Links),
            Action::LegalReveal(Part::All),
            Action::LegalReveal(Part::Audio),
            Action::LegalVersions,
            Action::Restore,
            Action::Hold,
            Action::Release,
            Action::Renew,
            Action::EraseParty,
            Action::EraseSubject,
            Action::CoarsenTimes,
            Action::Expire,
            Action::ConsentSet,
            Action::ConsentRevoke,
            Action::ConsentRead,
            Action::KeyCreate,
            Action::KeyRevoke,
            Action::KeyList,
            Action::KeyInfo,
            Action::Retention,
            Action::Health,
            Action::AuthFailed,
            Action::TenantCreate,
            Action::TenantList,
            Action::TenantRetention,
            Action::TenantRemove,
            Action::RekeyMaster,
            Action::CatalogMove,
            Action::RekeyTenant,
            Action::List,
            Action::AuditRead,
            Action::Openapi,
            Action::Backup,
            Action::Export,
            Action::TenantMetadata,
            Action::Metadata,
            Action::TenantLimits,
            Action::Limits,
            Action::TenantLimitsRead,
            Action::UsageRead,
            Action::Mcp,
            Action::WrongListener,
            Action::ListenerFull,
            Action::CspReport,
            Action::Metrics,
            Action::RateLimited,
            Action::UserAdd,
            Action::UserList,
            Action::UserDeactivate,
            Action::MembershipGrant,
            Action::MembershipRevoke,
            Action::RoleCapSet,
            Action::RoleCapRead,
            Action::SettingsRead,
            Action::SettingsSet,
            Action::MembershipList,
            Action::SessionStart,
            Action::SessionRead,
            Action::SessionEnd,
            Action::Search,
            Action::SearchHit,
            Action::PersonFind,
            Action::PersonFindHit,
            Action::AuditChainStart,
            Action::CountClosed,
            Action::CheckpointKey,
            Action::Inventory,
        ];
        let mut seen = std::collections::BTreeSet::new();
        for action in every {
            assert_eq!(action.as_str(), named(action), "{action:?}");
            assert!(
                seen.insert(action.as_str()),
                "{action:?}: a name of its own"
            );
        }
    }

    /// Five read records, at whole seconds.
    fn five(log: &mut Log) {
        let key = Key::generate().expect("key").id();
        let tx = log.conn.transaction().expect("tx");
        for second in 0..5 {
            let now = datetime!(2026-10-23 12:00:00 UTC) + time::Duration::seconds(second);
            record(&tx, crate::audit::testing::LOG, &read_by(key, 200), now).expect("record");
        }
        tx.commit().expect("commit");
    }

    /// Each record with the hash tree's members taken out (stored_tests
    /// checks those): the eight members every release wrote.
    fn fields(records: Vec<Value>) -> Vec<Value> {
        records
            .into_iter()
            .map(|mut record| {
                let object = record.as_object_mut().expect("an object");
                for member in ["n", "leaf", "counted", "closes"] {
                    assert!(object.remove(member).is_some(), "{member} is written");
                }
                record
            })
            .collect()
    }

    fn exported_text(log: &Connection, since: Option<i64>) -> String {
        let mut out = Vec::new();
        export(log, since, &mut out).expect("export");
        String::from_utf8(out).expect("UTF-8")
    }

    fn paged(log: &Connection, after: i64, limit: u32) -> String {
        let mut out = Vec::new();
        page(log, &AuditQuery { after, limit }, &mut out).expect("page");
        String::from_utf8(out).expect("UTF-8")
    }

    #[test]
    fn a_page_is_the_first_lines_export_writes_from_the_same_place() {
        let mut log = log();
        five(&mut log);
        for after in 0..=6 {
            let lines: Vec<String> = exported_text(&log.conn, Some(after))
                .lines()
                .map(|l| format!("{l}\n"))
                .collect();
            for limit in 1..=6 {
                let take = lines.len().min(usize::try_from(limit).expect("small"));
                assert_eq!(
                    paged(&log.conn, after, limit),
                    lines[..take].concat(),
                    "after {after}, limit {limit}"
                );
            }
        }
        assert_eq!(paged(&log.conn, 0, 10), exported_text(&log.conn, None));
    }

    #[test]
    fn an_audit_query_takes_a_seq_and_a_limit_of_1_to_10000() {
        let q = |after, limit| AuditQuery { after, limit };
        assert_eq!(AuditQuery::new(None, None), Ok(q(0, 1000)));
        assert_eq!(AuditQuery::new(Some(7), Some(1)), Ok(q(7, 1)));
        assert_eq!(AuditQuery::new(None, Some(10000)), Ok(q(0, 10000)));
        assert_eq!(
            AuditQuery::new(Some(i64::MAX as u64), None),
            Ok(q(i64::MAX, 1000))
        );
        for (after, limit) in [
            (None, Some(0)),
            (None, Some(10001)),
            (None, Some(u64::MAX)),
            (Some(i64::MAX as u64 + 1), None),
        ] {
            assert_eq!(
                AuditQuery::new(after, limit),
                Err(BadQuery),
                "{after:?} {limit:?}"
            );
        }
        assert_eq!(AuditQuery::from_query(None), Ok(q(0, 1000)));
        assert_eq!(
            AuditQuery::from_query(Some("after=12&limit=3")),
            Ok(q(12, 3))
        );
        for bad in [
            "after=-1",
            "after=x",
            "after=",
            "limit=0",
            "limit=1&limit=1",
            "since=3",
            "after=1.0",
        ] {
            assert_eq!(AuditQuery::from_query(Some(bad)), Err(BadQuery), "{bad}");
        }
    }
}
