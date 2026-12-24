// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server fleet inventory --hosts FILE` (cargo feature `fleet`): reads
//! `GET /admin/inventory` from every server a hosts file names, at most
//! [`Fanout::concurrency`] at once, and reports them together: which
//! servers share one archive (one PostgreSQL database), and the findings
//! of section 11 of the fleet design that one look can make.
//!
//! Every answer is a server's claim and is read as untrusted: a target
//! comes from the hosts file only, never from what a server says; each
//! address a name resolves to is checked, and the connection goes to that
//! address; an answer is bounded in time, header lines and bytes; and
//! every text a server supplies is cleaned of control characters
//! ([`crate::inventory::printable`]) before anything prints it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::config::ConfigError;
use crate::inventory::printable;

/// The most servers one hosts file names.
pub const MAX_HOSTS: usize = 10_000;

/// The longest name of a server in a hosts file, in bytes.
pub const NAME_MAX: usize = 64;

/// The schema version of the inventory this release reads.
pub const READS_SCHEMA: u64 = 1;

/// How a pull reaches its targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fanout {
    /// The most servers asked at once.
    pub concurrency: usize,
    /// The most time one server may take, from resolving its name to the
    /// last byte of its answer.
    pub timeout: Duration,
    /// The most header lines of one answer.
    pub header_lines: usize,
    /// The most bytes of one answer's headers.
    pub header_bytes: usize,
    /// The most bytes of one answer's body.
    pub body_bytes: usize,
    /// Whether a target may be a loopback address (`--allow-loopback`).
    pub allow_loopback: bool,
}

impl Fanout {
    /// 64 at once, 10 seconds each, at most 64 header lines of 16 KiB and
    /// a body of 1 MiB; no loopback target.
    pub const DEFAULT: Fanout = Fanout {
        concurrency: 64,
        timeout: Duration::from_secs(10),
        header_lines: 64,
        header_bytes: 16 * 1024,
        body_bytes: 1 << 20,
        allow_loopback: false,
    };
}

/// The thresholds of the findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    /// A listener certificate that expires within this many days is
    /// `tls_expiring`.
    pub tls_days: u32,
    /// A purge that has awaited a tenant key's rotation longer than this
    /// many days is `purges_awaiting_rotation`.
    pub purge_days: u32,
}

impl Thresholds {
    /// 30 days each.
    pub const DEFAULT: Thresholds = Thresholds {
        tls_days: 30,
        purge_days: 30,
    };
}

/// One server of a hosts file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    /// The operator's name for it.
    pub name: String,
    /// Its operator listener: `https://host:port`.
    pub url: reqwest::Url,
    /// The file that holds its `inventory` key.
    pub key_file: PathBuf,
    /// PEM certificates to trust for it; the system's roots when absent.
    pub ca: Option<PathBuf>,
}

/// A hosts file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hosts {
    /// The algorithms every connection may use (`tls_profile` and
    /// `allow_classical_tls`).
    pub tls_profile: crate::tls::Profile,
    /// The servers, in the file's order.
    pub servers: Vec<Host>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawHosts {
    tls_profile: Option<String>,
    allow_classical_tls: Option<bool>,
    #[serde(default)]
    server: Vec<RawHost>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawHost {
    name: String,
    url: String,
    key_file: PathBuf,
    ca: Option<PathBuf>,
}

/// Reads the hosts file at `path`.
///
/// # Errors
///
/// [`ConfigError`] when it cannot be read or [`parse_hosts`] refuses it.
pub fn hosts_file(path: &Path) -> Result<Hosts, ConfigError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| ConfigError(format!("{}: {e}", path.display())))?;
    parse_hosts(&text).map_err(|e| ConfigError(format!("{}: {e}", path.display())))
}

/// Reads a hosts file's text: a `[[server]]` table for each server, with
/// its `name`, its operator listener's `url`, its `key_file` and an
/// optional `ca`, and an optional top-level `tls_profile` and
/// `allow_classical_tls`.
///
/// # Errors
///
/// [`ConfigError`] naming the key at fault: no server, more than
/// [`MAX_HOSTS`], a name that is not 1 to [`NAME_MAX`] letters, digits,
/// `.`, `_` or `-` or is given twice, or a URL that is not `https://`, a
/// host and a port with nothing after them.
pub fn parse_hosts(text: &str) -> Result<Hosts, ConfigError> {
    let raw: RawHosts = toml::from_str(text).map_err(|e| ConfigError(e.to_string()))?;
    if raw.server.is_empty() {
        return Err(ConfigError("no [[server]] is named".to_owned()));
    }
    if raw.server.len() > MAX_HOSTS {
        return Err(ConfigError(format!(
            "{} servers are named: at most {MAX_HOSTS}",
            raw.server.len()
        )));
    }
    let tls_profile =
        crate::tls::Profile::chosen(raw.tls_profile.as_deref(), raw.allow_classical_tls)
            .map_err(|why| ConfigError(format!("tls_profile: {why}")))?;
    let mut servers = Vec::with_capacity(raw.server.len());
    for raw in raw.server {
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        if raw.name.is_empty() || raw.name.len() > NAME_MAX || !raw.name.chars().all(allowed) {
            return Err(ConfigError(format!(
                "server.name {:?}: 1 to {NAME_MAX} ASCII letters, digits, '.', '_' or '-'",
                printable(&raw.name)
            )));
        }
        if servers.iter().any(|h: &Host| h.name == raw.name) {
            return Err(ConfigError(format!(
                "server.name {:?} is named twice",
                raw.name
            )));
        }
        let bad = |why: &str| {
            ConfigError(format!(
                "server {}: url {:?} {why}",
                raw.name,
                printable(&raw.url)
            ))
        };
        let url = reqwest::Url::parse(&raw.url).map_err(|_| bad("is not a URL"))?;
        if url.scheme() != "https" {
            return Err(bad("is not an https:// URL"));
        }
        if url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(bad(
                "must be https://, a host and an optional port, and nothing else",
            ));
        }
        servers.push(Host {
            name: raw.name,
            url,
            key_file: raw.key_file,
            ca: raw.ca,
        });
    }
    Ok(Hosts {
        tls_profile,
        servers,
    })
}

/// Why an address may not be a target, or None when it may: never an
/// unspecified, broadcast, multicast or link-local address, and a loopback
/// address only when `allow_loopback`. An IPv4 address mapped into IPv6 is
/// judged as the IPv4 address.
#[must_use]
pub fn address_refused(ip: IpAddr, allow_loopback: bool) -> Option<&'static str> {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    };
    let link_local = match ip {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_unicast_link_local(),
    };
    let broadcast = matches!(ip, IpAddr::V4(v4) if v4.is_broadcast());
    if ip.is_unspecified() {
        Some("an unspecified address")
    } else if broadcast {
        Some("a broadcast address")
    } else if ip.is_multicast() {
        Some("a multicast address")
    } else if link_local {
        Some("a link-local address")
    } else if ip.is_loopback() && !allow_loopback {
        Some("a loopback address (allowed with --allow-loopback)")
    } else {
        None
    }
}

/// One certificate of a listener, as `tls.certificates` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenerCertificate {
    /// The plane of its listener.
    pub plane: String,
    /// Its key's algorithm, if read.
    pub key_algorithm: Option<String>,
    /// When it expires, if read.
    pub not_after: Option<OffsetDateTime>,
}

/// What one server's inventory says that this command reads, each text
/// already cleaned. Every field a server may leave out is optional, and
/// every field this release does not know is ignored.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Member {
    /// `identity.instance_id`.
    pub instance_id: Option<String>,
    /// `identity.archive_id`.
    pub archive_id: Option<String>,
    /// `identity.hostname`.
    pub hostname: Option<String>,
    /// `identity.fleet_group`.
    pub fleet_group: Option<String>,
    /// `build.version`.
    pub version: Option<String>,
    /// `build.commit`.
    pub commit: Option<String>,
    /// `catalog.backend`.
    pub catalog_backend: Option<String>,
    /// Tenant catalogs at an older or a newer schema than the server's.
    pub schema_behind: u64,
    /// Of those, at a newer schema.
    pub schema_newer: u64,
    /// `keys.access.expiry_warning_days.days`.
    pub expiry_warning_days: Option<u64>,
    /// `keys.access.expiring_count`.
    pub expiring_count: u64,
    /// The ids of the keys listed as expiring.
    pub expiring: Vec<String>,
    /// Each certificate of each listener.
    pub certificates: Vec<ListenerCertificate>,
    /// `keys.purges_awaiting_rotation.purges`.
    pub purges_awaiting_rotation: u64,
    /// `keys.purges_awaiting_rotation.oldest`.
    pub oldest_purge: Option<OffsetDateTime>,
}

/// A text field at `pointer`, cleaned; None when absent or not text.
fn text(value: &Value, pointer: &str) -> Option<String> {
    value.pointer(pointer)?.as_str().map(printable)
}

fn count(value: &Value, pointer: &str) -> u64 {
    value.pointer(pointer).and_then(Value::as_u64).unwrap_or(0)
}

fn time_at(value: &Value, pointer: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(value.pointer(pointer)?.as_str()?, &Rfc3339).ok()
}

/// Reads one server's answer: its bytes as an inventory of
/// [`READS_SCHEMA`].
///
/// # Errors
///
/// Why it is not one this release reads: not JSON, another product, or
/// another schema version.
pub fn read_inventory(body: &[u8]) -> Result<Member, String> {
    let value: Value =
        serde_json::from_slice(body).map_err(|e| format!("the answer is not JSON: {e}"))?;
    if value["product"] != "vcon-server" {
        return Err("the answer is not a vcon-server inventory".to_owned());
    }
    match value["schema_version"].as_u64() {
        Some(READS_SCHEMA) => {}
        Some(other) => {
            return Err(format!(
                "inventory schema_version {other}: this release reads {READS_SCHEMA}"
            ));
        }
        None => return Err("the inventory has no schema_version".to_owned()),
    }
    let certificates = value
        .pointer("/tls/certificates")
        .and_then(Value::as_array)
        .map(|all| {
            all.iter()
                .map(|c| ListenerCertificate {
                    plane: text(c, "/plane").unwrap_or_default(),
                    key_algorithm: text(c, "/key_algorithm"),
                    not_after: time_at(c, "/not_after"),
                })
                .collect()
        })
        .unwrap_or_default();
    let expiring = value
        .pointer("/keys/access/expiring")
        .and_then(Value::as_array)
        .map(|all| all.iter().filter_map(|k| text(k, "/id")).collect())
        .unwrap_or_default();
    let older = count(&value, "/catalog/tenant_catalogs/older_schema");
    let newer = count(&value, "/catalog/tenant_catalogs/newer_schema");
    Ok(Member {
        instance_id: text(&value, "/identity/instance_id"),
        archive_id: text(&value, "/identity/archive_id"),
        hostname: text(&value, "/identity/hostname"),
        fleet_group: text(&value, "/identity/fleet_group"),
        version: text(&value, "/build/version"),
        commit: text(&value, "/build/commit"),
        catalog_backend: text(&value, "/catalog/backend"),
        schema_behind: older.saturating_add(newer),
        schema_newer: newer,
        expiry_warning_days: value
            .pointer("/keys/access/expiry_warning_days/days")
            .and_then(Value::as_u64),
        expiring_count: count(&value, "/keys/access/expiring_count"),
        expiring,
        certificates,
        purges_awaiting_rotation: count(&value, "/keys/purges_awaiting_rotation/purges"),
        oldest_purge: time_at(&value, "/keys/purges_awaiting_rotation/oldest"),
    })
}

/// What asking one server gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Its inventory.
    Answered(Box<Member>),
    /// No inventory: why, a cleaned text.
    Unreachable(String),
    /// An inventory this release does not read: why.
    Incompatible(String),
}

/// Asks every server of `hosts` for its inventory, at most
/// `fanout.concurrency` at once, and gives each outcome in the file's
/// order.
pub async fn pull(hosts: &Hosts, fanout: Fanout) -> Vec<Outcome> {
    let gate = Arc::new(tokio::sync::Semaphore::new(fanout.concurrency.max(1)));
    let mut asked = Vec::with_capacity(hosts.servers.len());
    for host in &hosts.servers {
        let (gate, host, profile) = (gate.clone(), host.clone(), hosts.tls_profile);
        asked.push(tokio::spawn(async move {
            // The semaphore is never closed.
            let _permit = gate.acquire_owned().await;
            match tokio::time::timeout(fanout.timeout, ask(&host, profile, fanout)).await {
                Ok(outcome) => outcome,
                Err(_) => Outcome::Unreachable(format!(
                    "no whole answer within {} seconds",
                    fanout.timeout.as_secs()
                )),
            }
        }));
    }
    let mut outcomes = Vec::with_capacity(asked.len());
    for one in asked {
        outcomes.push(
            one.await
                .unwrap_or_else(|_| Outcome::Unreachable("the request stopped".to_owned())),
        );
    }
    outcomes
}

/// Asks one server, on a connection of its own to an address its name
/// resolved to, every one of which was checked first.
async fn ask(host: &Host, profile: crate::tls::Profile, fanout: Fanout) -> Outcome {
    let unreachable = |why: String| Outcome::Unreachable(printable(&why));
    let Some(name) = host.url.host_str() else {
        return unreachable("the URL has no host".to_owned());
    };
    let port = host.url.port_or_known_default().unwrap_or(443);
    let bare = name.trim_start_matches('[').trim_end_matches(']');
    let addresses: Vec<SocketAddr> = match tokio::net::lookup_host((bare, port)).await {
        Ok(found) => found.collect(),
        Err(e) => return unreachable(format!("{name} does not resolve: {e}")),
    };
    if addresses.is_empty() {
        return unreachable(format!("{name} resolves to no address"));
    }
    if let Some(why) = addresses
        .iter()
        .find_map(|a| address_refused(a.ip(), fanout.allow_loopback).map(|why| (a, why)))
    {
        return unreachable(format!("{name} resolves to {}, {}", why.0.ip(), why.1));
    }
    let token = match crate::mcp::stdio::token(&host.key_file) {
        Ok(token) => token,
        Err(e) => return unreachable(e.to_string()),
    };
    let client = match crate::mcp::stdio::https_client_builder(host.ca.as_deref(), profile) {
        Ok(builder) => builder
            .resolve_to_addrs(bare, &addresses)
            .redirect(reqwest::redirect::Policy::none())
            .http1_only()
            .http1_max_headers(fanout.header_lines)
            .pool_max_idle_per_host(0)
            .build(),
        Err(e) => return unreachable(e.to_string()),
    };
    let client = match client {
        Ok(client) => client,
        Err(e) => return unreachable(e.to_string()),
    };
    let mut url = host.url.clone();
    url.set_path("/admin/inventory");
    let answer = match client.get(url).bearer_auth(token.as_str()).send().await {
        Ok(answer) => answer,
        Err(e) => return unreachable(full_error(&e)),
    };
    let header_bytes: usize = answer
        .headers()
        .iter()
        .map(|(k, v)| k.as_str().len() + v.len() + 4)
        .sum();
    if header_bytes > fanout.header_bytes {
        return unreachable(format!(
            "the answer's headers pass {} bytes",
            fanout.header_bytes
        ));
    }
    let status = answer.status();
    let body = match bounded_body(answer, fanout.body_bytes).await {
        Ok(body) => body,
        Err(why) => return unreachable(why),
    };
    if !status.is_success() {
        let problem = serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|v| {
                v["type"]
                    .as_str()
                    .map(|t| t.rsplit('/').next().unwrap_or(t).to_owned())
            })
            .unwrap_or_default();
        return unreachable(format!("the server answered {} {problem}", status.as_u16()));
    }
    match read_inventory(&body) {
        Ok(member) => Outcome::Answered(Box::new(member)),
        Err(why) => Outcome::Incompatible(printable(&why)),
    }
}

/// An error with each error under it, as one line.
fn full_error(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(next) = cause {
        let _ = write!(text, ": {next}");
        cause = next.source();
    }
    text
}

/// An answer's body, refused once it passes `limit` bytes.
async fn bounded_body(mut answer: reqwest::Response, limit: usize) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await.map_err(|e| full_error(&e))? {
        if body.len() + chunk.len() > limit {
            return Err(format!("the answer passes {limit} bytes"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// One finding: a rule that fired for a server, with what it saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// The rule: `unreachable`, `incompatible`, `version_split_group`,
    /// `version_split`, `schema_pending`, `key_expiring`, `tls_expiring` or
    /// `purges_awaiting_rotation`.
    pub rule: &'static str,
    /// `critical`, `warning` or `info`.
    pub severity: &'static str,
    /// The servers it names, by their names in the hosts file.
    pub servers: Vec<String>,
    /// What it saw, cleaned.
    pub detail: String,
}

/// The release a member runs, as the version and the commit.
fn release(member: &Member) -> String {
    match (&member.version, &member.commit) {
        (Some(version), Some(commit)) => format!("{version} ({commit})"),
        (Some(version), None) => version.clone(),
        (None, _) => "unknown".to_owned(),
    }
}

/// The servers of each archive: the names of the answered servers that
/// report one `archive_id`, by archive.
#[must_use]
pub fn archives(hosts: &Hosts, outcomes: &[Outcome]) -> BTreeMap<String, Vec<String>> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (host, outcome) in hosts.servers.iter().zip(outcomes) {
        if let Outcome::Answered(member) = outcome
            && let Some(archive) = &member.archive_id
        {
            found
                .entry(archive.clone())
                .or_default()
                .push(host.name.clone());
        }
    }
    found
}

/// The findings of `outcomes` at `now`: one look, so a rule fires on what
/// the servers say at once, with no `for:` duration.
#[must_use]
pub fn findings(
    hosts: &Hosts,
    outcomes: &[Outcome],
    now: OffsetDateTime,
    thresholds: Thresholds,
) -> Vec<Finding> {
    let mut found = Vec::new();
    let answered: Vec<(&Host, &Member)> = hosts
        .servers
        .iter()
        .zip(outcomes)
        .filter_map(|(host, outcome)| match outcome {
            Outcome::Answered(member) => Some((host, &**member)),
            _ => None,
        })
        .collect();
    for (host, outcome) in hosts.servers.iter().zip(outcomes) {
        let (rule, severity, why) = match outcome {
            Outcome::Answered(_) => continue,
            Outcome::Unreachable(why) => ("unreachable", "critical", why),
            Outcome::Incompatible(why) => ("incompatible", "warning", why),
        };
        found.push(Finding {
            rule,
            severity,
            servers: vec![host.name.clone()],
            detail: why.clone(),
        });
    }
    for (archive, names) in archives(hosts, outcomes) {
        let releases: BTreeMap<String, Vec<String>> = answered
            .iter()
            .filter(|(_, m)| m.archive_id.as_deref() == Some(archive.as_str()))
            .fold(BTreeMap::new(), |mut by, (h, m)| {
                by.entry(release(m))
                    .or_insert_with(Vec::new)
                    .push(h.name.clone());
                by
            });
        if releases.len() > 1 {
            found.push(Finding {
                rule: "version_split_group",
                severity: "critical",
                servers: names,
                detail: format!(
                    "the servers of archive {archive} run different releases: {}",
                    split(&releases)
                ),
            });
        }
    }
    let mut groups: BTreeMap<Option<String>, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for (host, member) in &answered {
        groups
            .entry(member.fleet_group.clone())
            .or_default()
            .entry(release(member))
            .or_default()
            .push(host.name.clone());
    }
    for (group, releases) in groups {
        if releases.len() > 1 {
            found.push(Finding {
                rule: "version_split",
                severity: "info",
                servers: releases.values().flatten().cloned().collect(),
                detail: format!(
                    "{} runs {} releases: {}",
                    group.map_or("the servers in no group".to_owned(), |g| format!(
                        "group {g}"
                    )),
                    releases.len(),
                    split(&releases)
                ),
            });
        }
    }
    for (host, member) in &answered {
        let one = |rule, detail| Finding {
            rule,
            severity: "warning",
            servers: vec![host.name.clone()],
            detail,
        };
        if member.schema_behind > 0 {
            found.push(one(
                "schema_pending",
                format!(
                    "{} tenant catalogs are not at the server's schema ({} newer); run vcon-server check there",
                    member.schema_behind, member.schema_newer
                ),
            ));
        }
        if member.expiring_count > 0 {
            found.push(one(
                "key_expiring",
                format!(
                    "{} access keys expire within the server's {} days: {}",
                    member.expiring_count,
                    member
                        .expiry_warning_days
                        .map_or("unknown".to_owned(), |d| d.to_string()),
                    member.expiring.join(", ")
                ),
            ));
        }
        let soon = now + time::Duration::days(i64::from(thresholds.tls_days));
        for certificate in &member.certificates {
            if let Some(at) = certificate.not_after
                && at <= soon
            {
                let listener = match certificate.plane.as_str() {
                    "both" => "the one listener".to_owned(),
                    other => format!("the {other} listener"),
                };
                // A listener may serve two, each renewed on its own.
                let kind = certificate
                    .key_algorithm
                    .as_ref()
                    .map_or_else(String::new, |algorithm| format!("{algorithm} "));
                found.push(one(
                    "tls_expiring",
                    format!(
                        "the {kind}certificate of {listener} expires {}",
                        at.format(&Rfc3339).unwrap_or_default()
                    ),
                ));
            }
        }
        let old = now - time::Duration::days(i64::from(thresholds.purge_days));
        if let Some(oldest) = member.oldest_purge
            && oldest < old
        {
            found.push(one(
                "purges_awaiting_rotation",
                format!(
                    "{} purges await a tenant key's rotation, the oldest since {}: run rekey tenant",
                    member.purges_awaiting_rotation,
                    oldest.format(&Rfc3339).unwrap_or_default()
                ),
            ));
        }
    }
    found
}

/// Releases and the servers on each, as one line.
fn split(releases: &BTreeMap<String, Vec<String>>) -> String {
    releases
        .iter()
        .map(|(release, names)| format!("{release} on {}", names.join(", ")))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The report as JSON: each server, each archive and each finding.
#[must_use]
pub fn report_json(hosts: &Hosts, outcomes: &[Outcome], found: &[Finding]) -> Value {
    let servers: Vec<Value> = hosts
        .servers
        .iter()
        .zip(outcomes)
        .map(|(host, outcome)| match outcome {
            Outcome::Answered(m) => json!({
                "name": host.name,
                "status": "answered",
                "instance_id": m.instance_id,
                "archive_id": m.archive_id,
                "hostname": m.hostname,
                "fleet_group": m.fleet_group,
                "version": m.version,
                "commit": m.commit,
                "catalog_backend": m.catalog_backend,
            }),
            Outcome::Unreachable(why) => {
                json!({"name": host.name, "status": "unreachable", "cause": why})
            }
            Outcome::Incompatible(why) => {
                json!({"name": host.name, "status": "incompatible", "cause": why})
            }
        })
        .collect();
    json!({
        "servers": servers,
        "archives": archives(hosts, outcomes),
        "findings": found.iter().map(|f| json!({
            "rule": f.rule,
            "severity": f.severity,
            "servers": f.servers,
            "detail": f.detail,
        })).collect::<Vec<_>>(),
    })
}

/// The report as lines of text: one per server, then each archive of more
/// than one server, then each finding.
#[must_use]
pub fn report_text(hosts: &Hosts, outcomes: &[Outcome], found: &[Finding]) -> String {
    let mut out = String::new();
    let dash = || "-".to_owned();
    for (host, outcome) in hosts.servers.iter().zip(outcomes) {
        let _ = match outcome {
            Outcome::Answered(m) => writeln!(
                out,
                "{}  answered  {}  archive {}  group {}  host {}",
                host.name,
                release(m),
                m.archive_id.clone().unwrap_or_else(dash),
                m.fleet_group.clone().unwrap_or_else(dash),
                m.hostname.clone().unwrap_or_else(dash),
            ),
            Outcome::Unreachable(why) => writeln!(out, "{}  unreachable  {why}", host.name),
            Outcome::Incompatible(why) => writeln!(out, "{}  incompatible  {why}", host.name),
        };
    }
    for (archive, names) in archives(hosts, outcomes) {
        if names.len() > 1 {
            let _ = writeln!(out, "archive {archive}: {}", names.join(", "));
        }
    }
    for f in found {
        let _ = writeln!(
            out,
            "{} {} [{}]: {}",
            f.severity,
            f.rule,
            f.servers.join(", "),
            f.detail
        );
    }
    out
}

/// `vcon-server fleet inventory`: pulls the inventory of every server of
/// the hosts file at `path`, writes the report to `out`, and answers
/// whether every server answered and nothing was found.
///
/// # Errors
///
/// The hosts file cannot be read or is refused, or `out` cannot be
/// written.
pub async fn inventory(
    path: &Path,
    fanout: Fanout,
    thresholds: Thresholds,
    as_json: bool,
    out: &mut dyn std::io::Write,
) -> Result<bool, String> {
    let hosts = hosts_file(path).map_err(|e| format!("hosts file: {e}"))?;
    let outcomes = pull(&hosts, fanout).await;
    let found = findings(&hosts, &outcomes, OffsetDateTime::now_utc(), thresholds);
    let text = if as_json {
        format!("{}\n", report_json(&hosts, &outcomes, &found))
    } else {
        report_text(&hosts, &outcomes, &found)
    };
    out.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(found.is_empty())
}

#[cfg(test)]
mod tests;
