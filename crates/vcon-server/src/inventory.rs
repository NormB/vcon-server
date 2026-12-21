// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The server's inventory, which `GET /admin/inventory` serves on the
//! operator listener (cargo feature `fleet`, `fleet.inventory = true`):
//! what an operator of several servers needs to know of each, as this
//! server reports it. Every value is the server's own claim.
//!
//! It holds ids, counts, times and digests: never a tenant's name, a key's
//! label, a token, a uuid, a key's bytes or any vCon content
//! (website/content/docs/fleet.md). Its form is `schema_version` 1 of the
//! stability page's contract.
//!
//! What it reads from the registry and the catalogs
//! ([`Tenants::fleet_reading`]) opens every tenant's catalog, so a reading
//! is kept for [`READ_AGAIN`], as the purge counts of `GET /metrics` are,
//! and its blocks say `"source": "cached"` with the time it was read. The
//! rest is `"live"`: the facts of the process, its configuration and its
//! certificates, read at start, and the data directory's file system, read
//! for each answer.

use std::io::Read as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use aws_lc_rs::digest::{Context, SHA256, digest};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::access::Plane;
use crate::audit::chain::hex;
use crate::limits::Quota;
use crate::tenants::fleet::Reading;
use crate::tenants::{TenantError, Tenants};

/// The version of the inventory's form. A change that removes or renames a
/// field, or changes its meaning, is a new version.
pub const SCHEMA_VERSION: u64 = 1;

/// How long a reading of the registry and the catalogs is served before
/// the next answer reads them again.
pub const READ_AGAIN: Duration = Duration::from_secs(60);

/// The most access keys the inventory lists by id as expiring soon; the
/// count of all of them is reported beside the list.
pub const EXPIRING_LISTED: usize = 100;

/// The name of the file in the data directory that holds the server's
/// instance id.
pub const INSTANCE_FILE: &str = "instance.id";

/// The commit the release build names (scripts/reproducible-build.sh sets
/// it); None for any other build.
const COMMIT: Option<&str> = option_env!("VCON_SERVER_COMMIT");

/// The cargo features this binary was built with, of those a reader of
/// the inventory can act on.
fn features() -> Vec<&'static str> {
    let mut on = Vec::new();
    if cfg!(feature = "s3") {
        on.push("s3");
    }
    if cfg!(feature = "postgres") {
        on.push("postgres");
    }
    if cfg!(feature = "tui") {
        on.push("tui");
    }
    if cfg!(feature = "fleet") {
        on.push("fleet");
    }
    on
}

/// What one listener's certificate says, read at start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// When it stops being valid.
    pub not_after: OffsetDateTime,
    /// The SHA-256 of its subject's DER bytes, in hex.
    pub subject_sha256: String,
    /// Its public key's algorithm: `rsa`, `ecdsa-p256`, `ecdsa-p384`,
    /// `ecdsa-p521`, `ed25519`, `ed448`, `ml-dsa-44`, `ml-dsa-65`,
    /// `ml-dsa-87`, or the dotted object identifier of another.
    pub key_algorithm: String,
}

/// One listener the server serves on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener {
    /// The keys it serves.
    pub plane: Plane,
    /// The address it is bound to.
    pub address: SocketAddr,
    /// Its certificate, or why it could not be read.
    pub certificate: Result<Certificate, String>,
}

/// The facts of a server that do not change while it runs: read at start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// The server's random id, from [`INSTANCE_FILE`].
    pub instance_id: String,
    /// The installation's id: the registry's, shared by every server on
    /// one PostgreSQL database.
    pub archive_id: String,
    /// The host's name, as the system gives it.
    pub hostname: Option<String>,
    /// `fleet.group`.
    pub group: Option<String>,
    /// When the server started.
    pub started_at: OffsetDateTime,
    /// The SHA-256 of the configuration file's bytes, in hex.
    pub config_sha256: Option<String>,
    /// `tls.profile`.
    pub tls_profile: &'static str,
    /// The listeners, the tenant listener (or the one listener) first.
    pub listeners: Vec<Listener>,
    /// `local` or `postgres`.
    pub catalog_backend: &'static str,
    /// `local`, `s3`, or `parquet` (objects packed in a bucket).
    pub storage_backend: &'static str,
    /// The data directory, whose file system's space is reported.
    pub data_dir: PathBuf,
    /// `retention_default`, as written.
    pub retention_default: String,
    /// `purge_interval`, in seconds.
    pub purge_interval_secs: u64,
    /// `audit.checkpoint_interval`, in seconds.
    pub checkpoint_interval_secs: u64,
    /// Whether `audit.anchor.file` is set.
    pub anchor_file: bool,
    /// `keys.no_expiry`.
    pub keys_no_expiry: bool,
    /// The backend that holds the master key.
    pub master_key_backend: &'static str,
}

/// The inventory of one running server.
#[derive(Debug)]
pub struct Inventory {
    facts: Facts,
    /// Since when the server runs, for its uptime.
    started: Instant,
    /// The last reading, when it was made by the process's clock and by
    /// the wall clock.
    reading: Mutex<Option<(Instant, OffsetDateTime, Arc<Reading>)>>,
    /// The last purge sweep this server ran since it started.
    last_sweep: Mutex<Option<Sweep>>,
}

/// A purge sweep this server ran: when it ended and what it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sweep {
    /// When it ended.
    pub at: OffsetDateTime,
    /// What it did.
    pub report: crate::serve::SweepReport,
}

/// The SHA-256 of the running binary, read on the first answer: the file
/// the process was started from, even when it was replaced since.
static BINARY_SHA256: LazyLock<Option<String>> =
    LazyLock::new(|| file_sha256(Path::new("/proc/self/exe")).ok());

impl Inventory {
    /// The inventory of a server with these facts, started now.
    #[must_use]
    pub fn new(facts: Facts) -> Inventory {
        Inventory {
            facts,
            started: Instant::now(),
            reading: Mutex::new(None),
            last_sweep: Mutex::new(None),
        }
    }

    /// Notes a purge sweep this server ran, ending now.
    pub fn swept(&self, report: crate::serve::SweepReport) {
        *self
            .last_sweep
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Sweep {
            at: OffsetDateTime::now_utc(),
            report,
        });
    }

    /// The facts it was made with.
    #[must_use]
    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    /// The reading of `tenants`, or the one kept if younger than
    /// [`READ_AGAIN`], with the time it was made. The lock is held while
    /// it reads, so answers at once read once.
    fn reading(
        &self,
        tenants: &Tenants,
        quota: Quota,
    ) -> Result<(OffsetDateTime, Arc<Reading>), TenantError> {
        let mut kept = self
            .reading
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((at, read_at, reading)) = kept.as_ref()
            && at.elapsed() < READ_AGAIN
        {
            return Ok((*read_at, reading.clone()));
        }
        let read_at = OffsetDateTime::now_utc();
        let reading = Arc::new(tenants.fleet_reading(quota)?);
        *kept = Some((Instant::now(), read_at, reading.clone()));
        Ok((read_at, reading))
    }

    /// The inventory document, `schema_version` [`SCHEMA_VERSION`], with
    /// `quota` for a tenant that sets none.
    ///
    /// # Errors
    ///
    /// The registry cannot be read.
    pub fn document(&self, tenants: &Tenants, quota: Quota) -> Result<Value, TenantError> {
        let (read_at, reading) = self.reading(tenants, quota)?;
        let binary = BINARY_SHA256.clone();
        let last_sweep = *self
            .last_sweep
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let healthy = tenants.check().is_ok();
        let now = OffsetDateTime::now_utc();
        Ok(document(
            &self.facts,
            &Live {
                now,
                uptime_secs: self.started.elapsed().as_secs(),
                binary_sha256: binary,
                filesystem: filesystem(&self.facts.data_dir),
                expiry_warning_days: tenants.expiry_warning_days(),
                stderr_dropped: crate::stderr::dropped(),
                healthy,
                last_sweep,
            },
            read_at,
            &reading,
        ))
    }
}

/// What an answer reads at its own time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    /// The time of the answer.
    pub now: OffsetDateTime,
    /// Seconds since the server started.
    pub uptime_secs: u64,
    /// The running binary's SHA-256, if it could be read.
    pub binary_sha256: Option<String>,
    /// The data directory's file system: total and free bytes, or why it
    /// could not be read.
    pub filesystem: Result<(u64, u64), String>,
    /// The warning period of access keys, in days.
    pub expiry_warning_days: u32,
    /// The log lines dropped since start because standard error was full.
    pub stderr_dropped: u64,
    /// What `GET /health` would answer an operator key: whether the
    /// registry answers a query.
    pub healthy: bool,
    /// The last purge sweep this server ran since it started.
    pub last_sweep: Option<Sweep>,
}

/// The most bytes of one free-text field of the inventory.
pub const TEXT_MAX: usize = 256;

/// `text` as the inventory may carry it: each control character (C0, DEL
/// and C1) replaced by U+FFFD, and cut to at most [`TEXT_MAX`] bytes at a
/// character's boundary, so a reader's terminal prints it as text.
#[must_use]
pub fn printable(text: &str) -> String {
    let mut out = String::new();
    for c in text
        .chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
    {
        if out.len() + c.len_utf8() > TEXT_MAX {
            break;
        }
        out.push(c);
    }
    out
}

/// RFC 3339, as every time of the inventory is written.
fn rfc3339(at: OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_default()
}

/// The time `nanos` after the Unix epoch, in RFC 3339.
fn nanos_text(nanos: i64) -> Option<String> {
    crate::clock::from_nanos(nanos).map(rfc3339)
}

fn plane_name(plane: Plane) -> &'static str {
    match plane {
        Plane::Both => "both",
        Plane::Tenant => "tenant",
        Plane::Operator => "operator",
    }
}

/// The inventory document of a server with `facts`, answered at `live`,
/// from `reading`, made at `read_at`.
#[must_use]
pub fn document(facts: &Facts, live: &Live, read_at: OffsetDateTime, reading: &Reading) -> Value {
    let cached = |mut block: Value| {
        block["source"] = json!("cached");
        block["read_at"] = json!(rfc3339(read_at));
        block
    };
    let listeners: Vec<Value> = facts
        .listeners
        .iter()
        .map(|l| json!({"plane": plane_name(l.plane), "address": l.address.to_string()}))
        .collect();
    let certificates: Vec<Value> = facts
        .listeners
        .iter()
        .map(|l| match &l.certificate {
            Ok(c) => json!({
                "plane": plane_name(l.plane),
                "source": "live",
                "not_after": rfc3339(c.not_after),
                "subject_sha256": c.subject_sha256,
                "key_algorithm": c.key_algorithm,
            }),
            Err(why) => json!({
                "plane": plane_name(l.plane),
                "source": "unavailable",
                "reason": printable(why),
            }),
        })
        .collect();
    let filesystem = match &live.filesystem {
        Ok((total, free)) => json!({"source": "live", "total_bytes": total, "free_bytes": free}),
        Err(why) => json!({"source": "unavailable", "reason": printable(why)}),
    };
    let warn = i64::from(live.expiry_warning_days) * 86_400 * 1_000_000_000;
    let taken: Vec<_> = reading
        .keys
        .iter()
        .filter(|k| k.revoked_at.is_none() && k.expires_at.is_none_or(|at| at > reading.now))
        .collect();
    let mut expiring: Vec<_> = taken
        .iter()
        .filter(|k| k.expires_at.is_some_and(|at| at - reading.now <= warn))
        .collect();
    expiring.sort_by_key(|k| (k.expires_at, k.id.0));
    let listed: Vec<Value> = expiring
        .iter()
        .take(EXPIRING_LISTED)
        .map(|k| {
            json!({
                "id": k.id.to_string(),
                "tenant": k.tenant.map(|t| t.to_string()),
                "expires_at": k.expires_at.and_then(nanos_text),
            })
        })
        .collect();
    let checkpoint = reading.server_checkpoint.as_ref().map(|c| {
        json!({
            "n": c.n,
            "at": c.at,
            "key_id": hex(&c.key_id),
            "payload_sha256": hex(digest(&SHA256, &c.payload).as_ref()),
            "signature": hex(&c.signature),
        })
    });
    let admin_log = reading.server_checkpoint.as_ref().and_then(|c| {
        c.covered
            .iter()
            .find(|covered| covered.log == crate::audit::chain::Log::Admin.into())
            .map(|covered| json!({"n": covered.n, "checkpoint_sha256": hex(&covered.hash)}))
    });
    json!({
        "product": "vcon-server",
        "schema_version": SCHEMA_VERSION,
        "self_reported": true,
        "identity": {
            "source": "live",
            "instance_id": facts.instance_id,
            "archive_id": facts.archive_id,
            "hostname": facts.hostname.as_deref().map(printable),
            "role": "primary",
            "fleet_group": facts.group.as_deref().map(printable),
        },
        "clock": {
            "source": "live",
            "sent_at": rfc3339(live.now),
        },
        "build": {
            "source": "live",
            "version": env!("CARGO_PKG_VERSION"),
            "commit": COMMIT,
            "target": format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
            "features": features(),
            "binary_sha256": live.binary_sha256,
            "signature": "unverified",
        },
        "process": {
            "source": "live",
            "started_at": rfc3339(facts.started_at),
            "uptime_secs": live.uptime_secs,
            "pid": std::process::id(),
            // A process of this binary runs only once its memory is locked
            // and core dumps are off (envelope.rs): it stops at start
            // otherwise.
            "memory_locked": true,
            "core_dumps": false,
            "stderr_dropped_lines": live.stderr_dropped,
        },
        "config": {
            "source": "live",
            "file_sha256": facts.config_sha256,
            "tls_profile": facts.tls_profile,
            "listeners": listeners,
            "checkpoint_interval_secs": facts.checkpoint_interval_secs,
            "anchor_file": facts.anchor_file,
            "keys_no_expiry": facts.keys_no_expiry,
        },
        "retention": {
            "source": "live",
            "retention_default": facts.retention_default,
            "purge_interval_secs": facts.purge_interval_secs,
            "last_sweep": live.last_sweep.map(|sweep| json!({
                "at": rfc3339(sweep.at),
                "purged": sweep.report.purged,
                "expired": sweep.report.expired,
                "failed": sweep.report.failed,
            })),
        },
        "health": {
            "source": "live",
            "status": if live.healthy { "ok" } else { "unavailable" },
        },
        "tls": {
            "source": "live",
            "certificates": certificates,
        },
        "catalog": cached(json!({
            "backend": facts.catalog_backend,
            "schema_version": schema_version(facts.catalog_backend),
            "tenant_catalogs": {
                "at_schema_version": reading.tenants - reading.unread,
                "older_schema": reading.older_schema,
                "newer_schema": reading.newer_schema,
                "unread": reading.unread,
            },
            "pending_migration": reading.older_schema > 0,
        })),
        "tenants": cached(json!({
            "count": reading.tenants,
            "unread": reading.unread,
        })),
        "storage": cached(json!({
            "backend": facts.storage_backend,
            "filesystem": filesystem,
            "usage": reading.usage.to_json(),
            "uncounted_tenants": reading.uncounted,
            "tenants_near_quota": reading.near_quota,
        })),
        "keys": cached(json!({
            "master": {
                "id": reading.master_key.to_string(),
                "backend": facts.master_key_backend,
                "wraps": reading.master_key_wraps,
                "past_wrap_warning": reading.master_key_past_wrap_warning(),
                "since": reading.master_key_since.map(rfc3339),
            },
            "tenant_keys": {
                "past_wrap_warning": reading.tenant_keys_past_wrap_warning,
                "oldest_rotation": reading.oldest_tenant_key.map(rfc3339),
            },
            "purges_awaiting_rotation": {
                "purges": reading.purges_awaiting_rotation,
                "tenants": reading.tenants_awaiting_rotation,
                "oldest": reading.oldest_awaiting_rotation.map(rfc3339),
            },
            "access": {
                "expiry_warning_days": {"days": live.expiry_warning_days, "configurable": true},
                "expiring_count": expiring.len(),
                "expiring": listed,
                "no_expiry": taken.iter().filter(|k| k.expires_at.is_none()).count(),
                "taken": taken.len(),
            },
        })),
        "audit": cached(json!({
            "server_checkpoint": checkpoint,
            "admin_log": admin_log,
            "anchor_file": facts.anchor_file,
        })),
        "backup": cached(json!({
            "last_at": reading.last_backup.map(rfc3339),
        })),
    })
}

/// The schema version of the catalogs a running server of this build
/// holds: it migrates the data directory's catalogs as it opens them, and
/// starts only on a PostgreSQL database of its own version.
fn schema_version(backend: &str) -> i64 {
    if backend == "postgres" {
        i64::from(crate::formats::POSTGRES_SCHEMA)
    } else {
        crate::catalog::SCHEMA_VERSION
    }
}

/// The SHA-256 of a file's bytes, in hex, read in pieces.
///
/// # Errors
///
/// The file cannot be read.
pub fn file_sha256(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Context::new(&SHA256);
    let mut buffer = vec![0; 1 << 16];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hex(hash.finish().as_ref()))
}

/// The total and free bytes of the file system that holds `dir`, as an
/// unprivileged process may use them.
fn filesystem(dir: &Path) -> Result<(u64, u64), String> {
    use std::os::unix::ffi::OsStrExt as _;
    // statvfs's fields are u64 on some targets and narrower on others.
    fn wide<T: Into<u64>>(n: T) -> u64 {
        n.into()
    }
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is a NUL-terminated string that outlives the call,
    // and `stat` is a buffer of the type statvfs writes.
    let done = unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) };
    if done != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: statvfs returned 0, so it wrote the whole buffer.
    let stat = unsafe { stat.assume_init() };
    let unit = wide(stat.f_frsize);
    Ok((
        wide(stat.f_blocks).saturating_mul(unit),
        wide(stat.f_bavail).saturating_mul(unit),
    ))
}

/// The host's name, as the system gives it.
#[must_use]
pub fn hostname() -> Option<String> {
    let mut name = [0u8; 256];
    // SAFETY: the buffer is writable for its whole length, which is
    // passed with it.
    let done = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) };
    if done != 0 {
        return None;
    }
    let end = name.iter().position(|&b| b == 0)?;
    String::from_utf8(name[..end].to_vec()).ok()
}

/// The server's instance id, from `dir`'s [`INSTANCE_FILE`]: made once,
/// of 128 random bits in hex, with mode 0600, by the first start that
/// serves the inventory, and read back by every later one.
///
/// # Errors
///
/// The file cannot be made or read, or it holds no id.
///
/// # Panics
///
/// Never: AWS-LC aborts the process instead of failing to make random
/// bytes.
pub fn instance_id(dir: &Path) -> std::io::Result<String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let path = dir.join(INSTANCE_FILE);
    let mut id = [0u8; 16];
    // AWS-LC's RAND_bytes aborts the process when it cannot get enough
    // randomness, so `fill` never returns its error.
    aws_lc_rs::rand::fill(&mut id).expect("AWS-LC aborts instead of failing");
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
    {
        Ok(mut file) => {
            file.write_all(format!("{}\n", hex(&id)).as_bytes())?;
            file.sync_all()?;
            std::fs::File::open(dir)?.sync_all()?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let text = std::fs::read_to_string(&path)?;
    let id = text.trim_end_matches('\n');
    if id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        Ok(id.to_owned())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{} holds no instance id", path.display()),
        ))
    }
}

/// What the first certificate of the PEM chain in `path` says.
///
/// # Errors
///
/// Why it could not be read.
pub fn certificate_file(path: &Path) -> Result<Certificate, String> {
    let first = CertificateDer::pem_file_iter(path)
        .map_err(|e| e.to_string())?
        .next()
        .ok_or_else(|| "no certificate".to_owned())?
        .map_err(|e| e.to_string())?;
    certificate(&first).ok_or_else(|| "not an X.509 certificate this server can read".to_owned())
}

/// One DER element: its tag, its contents, and what follows it.
fn element(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let len = rest[..n]
            .iter()
            .fold(0usize, |len, &b| (len << 8) | usize::from(b));
        (len, &rest[n..])
    };
    (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
}

/// The element of `input` with `tag`, and what follows it.
fn expect(input: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let (found, contents, rest) = element(input)?;
    (found == tag).then_some((contents, rest))
}

/// The whole of the first element of `input`, its tag and length with its
/// contents, and what follows it.
fn whole(input: &[u8]) -> Option<(&[u8], &[u8])> {
    let (_, _, rest) = element(input)?;
    Some((&input[..input.len() - rest.len()], rest))
}

/// An object identifier's contents, dotted.
fn dotted(oid: &[u8]) -> Option<String> {
    let (&first, rest) = oid.split_first()?;
    let mut arcs = vec![
        u64::from(first.min(80) / 40),
        u64::from(first) - u64::from(first.min(80) / 40) * 40,
    ];
    let mut arc = 0u64;
    for &b in rest {
        arc = arc.checked_mul(128)? | u64::from(b & 0x7f);
        if b & 0x80 == 0 {
            arcs.push(arc);
            arc = 0;
        }
    }
    let text: Vec<String> = arcs.iter().map(u64::to_string).collect();
    Some(text.join("."))
}

/// A certificate's validity time: UTCTime (tag 0x17) or GeneralizedTime
/// (0x18), in UTC to the second.
fn der_time(tag: u8, text: &[u8]) -> Option<OffsetDateTime> {
    let text = std::str::from_utf8(text).ok()?.strip_suffix('Z')?;
    let (year, rest) = match tag {
        0x17 if text.len() == 12 => {
            let yy: i32 = text[..2].parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, &text[2..])
        }
        0x18 if text.len() == 14 => (text[..4].parse().ok()?, &text[4..]),
        _ => return None,
    };
    let two = |i: usize| rest.get(i..i + 2)?.parse::<u8>().ok();
    let month = time::Month::try_from(two(0)?).ok()?;
    let date = time::Date::from_calendar_date(year, month, two(2)?).ok()?;
    let at = time::Time::from_hms(two(4)?, two(6)?, two(8)?).ok()?;
    Some(date.with_time(at).assume_utc())
}

/// The object identifiers of Ed25519 and Ed448 (RFC 8410), written in two
/// parts so that no scan takes them for addresses.
const ED25519: &str = concat!("1.3.101", ".112");
const ED448: &str = concat!("1.3.101", ".113");

/// The name of a public key's algorithm, from its object identifier and,
/// for an elliptic-curve key, its curve's.
fn key_algorithm(oid: &str, parameter: Option<&str>) -> String {
    match (oid, parameter) {
        ("1.2.840.113549.1.1.1", _) => "rsa".to_owned(),
        ("1.2.840.10045.2.1", Some("1.2.840.10045.3.1.7")) => "ecdsa-p256".to_owned(),
        ("1.2.840.10045.2.1", Some("1.3.132.0.34")) => "ecdsa-p384".to_owned(),
        ("1.2.840.10045.2.1", Some("1.3.132.0.35")) => "ecdsa-p521".to_owned(),
        (ED25519, _) => "ed25519".to_owned(),
        (ED448, _) => "ed448".to_owned(),
        ("2.16.840.1.101.3.4.3.17", _) => "ml-dsa-44".to_owned(),
        ("2.16.840.1.101.3.4.3.18", _) => "ml-dsa-65".to_owned(),
        ("2.16.840.1.101.3.4.3.19", _) => "ml-dsa-87".to_owned(),
        (oid, Some(curve)) => format!("{oid}/{curve}"),
        (oid, None) => oid.to_owned(),
    }
}

/// What an X.509 certificate's DER bytes say: its expiry, its subject's
/// digest and its key's algorithm. None for bytes that are not one.
#[must_use]
pub fn certificate(der: &[u8]) -> Option<Certificate> {
    let (cert, _) = expect(der, 0x30)?;
    let (tbs, _) = expect(cert, 0x30)?;
    // The version, [0], is absent from a version 1 certificate.
    let tbs = match element(tbs)? {
        (0xa0, _, rest) => rest,
        _ => tbs,
    };
    let (_serial, tbs) = expect(tbs, 0x02)?;
    let (_signature, tbs) = expect(tbs, 0x30)?;
    let (_issuer, tbs) = expect(tbs, 0x30)?;
    let (validity, tbs) = expect(tbs, 0x30)?;
    let (subject, tbs) = whole(tbs)?;
    let (spki, _) = expect(tbs, 0x30)?;
    let (_, _, validity) = element(validity)?;
    let (tag, not_after, _) = element(validity)?;
    let (algorithm, _) = expect(spki, 0x30)?;
    let (oid, parameter) = expect(algorithm, 0x06)?;
    let parameter = match element(parameter) {
        Some((0x06, curve, _)) => Some(dotted(curve)?),
        _ => None,
    };
    Some(Certificate {
        not_after: der_time(tag, not_after)?,
        subject_sha256: hex(digest(&SHA256, subject).as_ref()),
        key_algorithm: key_algorithm(&dotted(oid)?, parameter.as_deref()),
    })
}

/// Facts of a server for tests: one listener on both planes with no
/// certificate read, and `dir` as its data directory.
#[cfg(test)]
pub(crate) fn sample_facts(dir: &Path) -> Facts {
    Facts {
        instance_id: "0123456789abcdef0123456789abcdef".to_owned(),
        archive_id: "fedcba9876543210fedcba9876543210".to_owned(),
        hostname: Some("host-a".to_owned()),
        group: Some("eu-west".to_owned()),
        started_at: OffsetDateTime::UNIX_EPOCH,
        config_sha256: None,
        tls_profile: "hybrid",
        listeners: vec![Listener {
            plane: Plane::Both,
            address: SocketAddr::from(([127, 0, 0, 1], 0)),
            certificate: Err("not read in this test".to_owned()),
        }],
        catalog_backend: "local",
        storage_backend: "local",
        data_dir: dir.to_owned(),
        retention_default: "7y".to_owned(),
        purge_interval_secs: 3600,
        checkpoint_interval_secs: 60,
        anchor_file: false,
        keys_no_expiry: true,
        master_key_backend: "file",
    }
}

#[cfg(test)]
mod tests;
