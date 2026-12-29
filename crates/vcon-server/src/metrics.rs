// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The server's metrics, which `GET /metrics` serves in Prometheus's text
//! format (website/content/docs/http-api.md, section Metrics): the erasures
//! this process answered, by outcome, what it did with encrypted vCons,
//! which it cannot read, and each tenant's purges, read from its audit log.
//!
//! The erasure counts and the counts of encrypted vCons are this process's,
//! from its start. The purge counts
//! are read from the catalogs, as `check` reads them, so they hold across
//! restarts, across the servers that share a catalog, and across a
//! `rekey tenant`, which runs with no server. That reading opens every
//! tenant's catalog, so it is made at most once each [`READ_AGAIN`].

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::ids::TenantId;

/// How long a reading of the purges is served before the next scrape reads
/// the catalogs again.
pub const READ_AGAIN: Duration = Duration::from_secs(60);

/// The content type of the text format, version 0.0.4.
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// One tenant's purges, as its audit log records them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TenantPurges {
    /// The tenant.
    pub tenant: TenantId,
    /// Every purge its log records (action `purge`, status 200).
    pub recorded: u64,
    /// Those made since its key was last rotated: their copies are
    /// destroyed only by the next `rekey tenant`.
    pub awaiting_rotation: u64,
    /// The wraps counted against its tenant key, reserved ones included.
    pub key_wraps: u64,
}

/// The purges of every tenant whose catalog could be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Purges {
    /// Each tenant read, in the registry's order.
    pub tenants: Vec<TenantPurges>,
    /// The tenants whose catalog could not be opened or read, which have no
    /// line of their own.
    pub unread: u64,
    /// The wraps counted against the master key.
    pub master_key_wraps: u64,
    /// The keys, tenants' and operators', still taken that expire within
    /// the configured warning period, `keys.expiry_warning_days`.
    pub keys_expiring_soon: u64,
}

/// What the server did with an encrypted (JWE) vCon. It holds no producer's
/// key, so nothing that reads a vCon's content can run on one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encrypted {
    /// Stored as received. No check of its content ran: not the tenant's
    /// `analysis_sources` or `voice_metadata`, not `critical`, not a
    /// signature, and no lawful basis or consent written inside it.
    StoredUnchecked,
    /// Refused: the tenant's setting `encrypted_vcons` is `refuse`.
    Refused,
    /// Passed over by a search, which matches readable content only.
    SearchSkipped,
    /// Shown in a masked view as its form alone.
    MaskedViewUnread,
}

impl Encrypted {
    /// Every outcome, in the order the text lists them.
    pub const ALL: [Encrypted; 4] = [
        Encrypted::StoredUnchecked,
        Encrypted::Refused,
        Encrypted::SearchSkipped,
        Encrypted::MaskedViewUnread,
    ];

    /// The outcome as its label writes it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Encrypted::StoredUnchecked => "stored_unchecked",
            Encrypted::Refused => "refused",
            Encrypted::SearchSkipped => "search_skipped",
            Encrypted::MaskedViewUnread => "masked_view_unread",
        }
    }
}

/// The metrics a process keeps. One is shared by every listener.
#[derive(Debug, Default)]
pub struct Metrics {
    /// The answers of `POST /vcons/{uuid}/erase-party`, by outcome.
    erasures: Mutex<BTreeMap<&'static str, u64>>,
    /// Encrypted vCons, by what was done with each, in the order of
    /// [`Encrypted::ALL`].
    encrypted: [AtomicU64; 4],
    /// The last reading of the purges, and when it was made.
    purges: Mutex<Option<(Instant, Arc<Purges>)>>,
}

impl Metrics {
    /// Counts one answer of `POST /vcons/{uuid}/erase-party` to an admitted
    /// caller: `done`, or the type of the problem it was refused with.
    pub fn erase_party(&self, outcome: &'static str) {
        let mut erasures = self
            .erasures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *erasures.entry(outcome).or_insert(0) += 1;
    }

    /// Counts `vcons` encrypted vCons that met `outcome`.
    pub fn encrypted(&self, outcome: Encrypted, vcons: u64) {
        self.encrypted[outcome as usize].fetch_add(vcons, Ordering::Relaxed);
    }

    /// How many encrypted vCons met `outcome` since the process started.
    #[must_use]
    pub fn encrypted_count(&self, outcome: Encrypted) -> u64 {
        self.encrypted[outcome as usize].load(Ordering::Relaxed)
    }

    /// The purges as `read` reads them, or as a reading younger than
    /// [`READ_AGAIN`] read them. A reading that fails is not kept. The
    /// lock is held while `read` runs, so scrapes at once read once.
    ///
    /// # Errors
    ///
    /// The error of `read`.
    pub fn purges<E>(&self, read: impl FnOnce() -> Result<Purges, E>) -> Result<Arc<Purges>, E> {
        let mut kept = self
            .purges
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((at, purges)) = kept.as_ref()
            && at.elapsed() < READ_AGAIN
        {
            return Ok(purges.clone());
        }
        let purges = Arc::new(read()?);
        *kept = Some((Instant::now(), purges.clone()));
        Ok(purges)
    }

    /// The metrics in the text format, with `purges`.
    #[must_use]
    pub fn text(&self, purges: &Purges) -> String {
        let erasures = self
            .erasures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let encrypted = Encrypted::ALL.map(|outcome| self.encrypted_count(outcome));
        render(&erasures, encrypted, purges)
    }
}

/// Writes one metric's `HELP` and `TYPE` lines.
fn head(out: &mut String, name: &str, kind: &str, help: &str) {
    // A String's writes do not fail.
    let _ = writeln!(out, "# HELP {name} {help}\n# TYPE {name} {kind}");
}

/// The text format of `erasures`, `encrypted` (in the order of
/// [`Encrypted::ALL`]) and `purges`. Every label value is a problem type's
/// name, an outcome's or a tenant's id in hex, so none needs escaping.
fn render(erasures: &BTreeMap<&'static str, u64>, encrypted: [u64; 4], purges: &Purges) -> String {
    let mut out = String::new();
    head(
        &mut out,
        "vcon_erase_party_total",
        "counter",
        "Answers of POST /vcons/{uuid}/erase-party to a key that may delete, by this process since it started, by outcome: done, or the problem type of the refusal.",
    );
    let _ = writeln!(
        out,
        "vcon_erase_party_total{{outcome=\"done\"}} {}",
        erasures.get("done").copied().unwrap_or(0)
    );
    for (outcome, count) in erasures.iter().filter(|(o, _)| **o != "done") {
        let _ = writeln!(
            out,
            "vcon_erase_party_total{{outcome=\"{outcome}\"}} {count}"
        );
    }
    head(
        &mut out,
        "vcon_encrypted_vcons_total",
        "counter",
        "Encrypted (JWE) vCons, which the server cannot read, by this process since it started, by outcome: stored_unchecked (stored as received; no check of its content, lawful basis or consent ran), refused (the tenant's encrypted_vcons is refuse), search_skipped (passed over by a search), masked_view_unread (a masked view showed its form only).",
    );
    for (outcome, count) in Encrypted::ALL.into_iter().zip(encrypted) {
        let _ = writeln!(
            out,
            "vcon_encrypted_vcons_total{{outcome=\"{}\"}} {count}",
            outcome.as_str()
        );
    }
    let per_tenant = [
        (
            "vcon_purges_total",
            "counter",
            "Purges the tenant's audit log records.",
            (|p: &TenantPurges| p.recorded) as fn(&TenantPurges) -> u64,
        ),
        (
            "vcon_purges_rotated_total",
            "counter",
            "Purges made before the tenant key's last rotation, which destroyed their copies.",
            |p| p.recorded.saturating_sub(p.awaiting_rotation),
        ),
        (
            "vcon_purges_awaiting_rotation",
            "gauge",
            "Purges made since the tenant key's last rotation: their copies stay readable on backups until the next rekey tenant.",
            |p| p.awaiting_rotation,
        ),
        (
            "vcon_tenant_key_wraps",
            "gauge",
            "Wraps counted against the tenant key, reserved ones included: check warns from 2147483648 (2^31), and writes are refused at 4294967296 (2^32) until rekey tenant.",
            |p| p.key_wraps,
        ),
    ];
    for (name, kind, help, value) in per_tenant {
        head(&mut out, name, kind, help);
        for tenant in &purges.tenants {
            let _ = writeln!(
                out,
                "{name}{{tenant=\"{}\"}} {}",
                tenant.tenant,
                value(tenant)
            );
        }
    }
    head(
        &mut out,
        "vcon_metrics_tenants_unread",
        "gauge",
        "Tenants whose catalog the last reading could not open or read, and which have no purge lines.",
    );
    let _ = writeln!(out, "vcon_metrics_tenants_unread {}", purges.unread);
    head(
        &mut out,
        "vcon_master_key_wraps",
        "gauge",
        "Wraps counted against the master key: check warns from 2147483648 (2^31), and tenant creations and rotations are refused at 4294967296 (2^32) until rekey master.",
    );
    let _ = writeln!(out, "vcon_master_key_wraps {}", purges.master_key_wraps);
    let warned = purges
        .tenants
        .iter()
        .map(|t| t.key_wraps)
        .chain([purges.master_key_wraps])
        .filter(|&wraps| crate::envelope::wrap_limit(wraps) != crate::envelope::WrapLimit::Allow)
        .count();
    head(
        &mut out,
        "vcon_keys_past_wrap_warning",
        "gauge",
        "Tenant keys and the master key with 2^31 or more wraps counted: each needs rotating before writes are refused at 2^32.",
    );
    let _ = writeln!(out, "vcon_keys_past_wrap_warning {warned}");
    head(
        &mut out,
        "vcon_keys_expiring_soon",
        "gauge",
        "Access keys, tenants' and operators', not revoked, that expire within the configured warning period (keys.expiry_warning_days): each is refused with key-expired from its expiry on, so make its replacement first.",
    );
    let _ = writeln!(out, "vcon_keys_expiring_soon {}", purges.keys_expiring_soon);
    out
}

/// The count of the lock a server lost on the catalog database, which only a
/// server with its catalogs there has.
pub(crate) fn lock_losses_text(losses: u64) -> String {
    let mut out = String::new();
    head(
        &mut out,
        "vcon_catalog_lock_losses_total",
        "counter",
        "Times this process lost its lock on the catalog database, since it started: a restart or failover of the database ends it. Requests are refused until the process has the lock again.",
    );
    let _ = writeln!(out, "vcon_catalog_lock_losses_total {losses}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: TenantId = TenantId([0xa1; 16]);
    const B: TenantId = TenantId([0xb2; 16]);

    fn purges() -> Purges {
        Purges {
            tenants: vec![
                TenantPurges {
                    tenant: A,
                    recorded: 5,
                    awaiting_rotation: 2,
                    key_wraps: 64,
                },
                TenantPurges {
                    tenant: B,
                    recorded: 0,
                    awaiting_rotation: 0,
                    key_wraps: 0,
                },
            ],
            unread: 1,
            master_key_wraps: 2,
            keys_expiring_soon: 3,
        }
    }

    fn sample<'a>(text: &'a str, name: &str) -> Option<&'a str> {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
    }

    #[test]
    fn the_keys_expiring_soon_are_a_gauge_of_the_reading() {
        let text = Metrics::default().text(&purges());
        assert_eq!(
            sample(&text, "vcon_keys_expiring_soon"),
            Some("3"),
            "the reading's count"
        );
    }

    /// The period is configured, so the help names the setting and no
    /// number of days that a configuration can make untrue.
    #[test]
    fn the_keys_expiring_soon_help_names_the_setting_and_no_days() {
        let text = Metrics::default().text(&purges());
        let help = text
            .lines()
            .find_map(|line| line.strip_prefix("# HELP vcon_keys_expiring_soon "))
            .expect("the gauge has a HELP line");
        assert!(
            help.contains("within the configured warning period (keys.expiry_warning_days)"),
            "the help names the setting: {help}"
        );
        assert!(
            !help.contains(" days"),
            "the help gives no number of days: {help}"
        );
    }

    /// Keys from 2^31 wraps on are counted as past the warning, the master
    /// key with the tenant keys; one short of it is not.
    #[test]
    fn keys_past_half_their_wrap_limit_are_counted() {
        let at = |a: u64, b: u64, master: u64| {
            let mut read = purges();
            read.tenants[0].key_wraps = a;
            read.tenants[1].key_wraps = b;
            read.master_key_wraps = master;
            let text = Metrics::default().text(&read);
            sample(&text, "vcon_keys_past_wrap_warning")
                .expect("the sample")
                .to_owned()
        };
        assert_eq!(at((1 << 31) - 1, 0, (1 << 31) - 1), "0", "each one short");
        assert_eq!(at(1 << 31, 0, 0), "1", "a tenant key at half");
        assert_eq!(at(0, 0, 1 << 31), "1", "the master key at half");
        assert_eq!(
            at(1 << 32, 1 << 31, u64::MAX),
            "3",
            "all three, the limit too"
        );
    }

    #[test]
    fn each_tenants_key_wraps_and_the_master_keys_are_gauges() {
        let text = Metrics::default().text(&purges());
        assert_eq!(
            sample(&text, &format!("vcon_tenant_key_wraps{{tenant=\"{A}\"}}")),
            Some("64"),
            "{text}"
        );
        assert_eq!(sample(&text, "vcon_master_key_wraps"), Some("2"), "{text}");
        assert!(
            text.contains("# HELP vcon_tenant_key_wraps ") && text.contains("2147483648 (2^31)"),
            "the help names where the warning starts: {text}"
        );
    }

    /// The lines a scraper reads: each sample once, `done` first and
    /// present at 0, the refusals by problem type, each tenant's three.
    #[test]
    fn the_text_has_every_sample_with_its_type() {
        let metrics = Metrics::default();
        metrics.erase_party("under-hold");
        metrics.erase_party("done");
        metrics.erase_party("under-hold");
        metrics.encrypted(Encrypted::StoredUnchecked, 1);
        metrics.encrypted(Encrypted::SearchSkipped, 3);
        metrics.encrypted(Encrypted::SearchSkipped, 4);
        let text = metrics.text(&purges());
        let samples: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        let (a, b) = (A.to_string(), B.to_string());
        assert_eq!(
            samples,
            [
                "vcon_erase_party_total{outcome=\"done\"} 1".to_owned(),
                "vcon_erase_party_total{outcome=\"under-hold\"} 2".to_owned(),
                "vcon_encrypted_vcons_total{outcome=\"stored_unchecked\"} 1".to_owned(),
                "vcon_encrypted_vcons_total{outcome=\"refused\"} 0".to_owned(),
                "vcon_encrypted_vcons_total{outcome=\"search_skipped\"} 7".to_owned(),
                "vcon_encrypted_vcons_total{outcome=\"masked_view_unread\"} 0".to_owned(),
                format!("vcon_purges_total{{tenant=\"{a}\"}} 5"),
                format!("vcon_purges_total{{tenant=\"{b}\"}} 0"),
                format!("vcon_purges_rotated_total{{tenant=\"{a}\"}} 3"),
                format!("vcon_purges_rotated_total{{tenant=\"{b}\"}} 0"),
                format!("vcon_purges_awaiting_rotation{{tenant=\"{a}\"}} 2"),
                format!("vcon_purges_awaiting_rotation{{tenant=\"{b}\"}} 0"),
                format!("vcon_tenant_key_wraps{{tenant=\"{a}\"}} 64"),
                format!("vcon_tenant_key_wraps{{tenant=\"{b}\"}} 0"),
                "vcon_metrics_tenants_unread 1".to_owned(),
                "vcon_master_key_wraps 2".to_owned(),
                "vcon_keys_past_wrap_warning 0".to_owned(),
                "vcon_keys_expiring_soon 3".to_owned(),
            ],
            "the samples, in order"
        );
        for (name, kind) in [
            ("vcon_erase_party_total", "counter"),
            ("vcon_encrypted_vcons_total", "counter"),
            ("vcon_purges_total", "counter"),
            ("vcon_purges_rotated_total", "counter"),
            ("vcon_purges_awaiting_rotation", "gauge"),
            ("vcon_tenant_key_wraps", "gauge"),
            ("vcon_metrics_tenants_unread", "gauge"),
            ("vcon_master_key_wraps", "gauge"),
            ("vcon_keys_past_wrap_warning", "gauge"),
            ("vcon_keys_expiring_soon", "gauge"),
        ] {
            assert_eq!(
                text.matches(&format!("# TYPE {name} {kind}\n")).count(),
                1,
                "{name} is typed {kind}, once"
            );
        }
    }

    #[test]
    fn a_process_that_erased_nothing_says_zero_done() {
        let text = Metrics::default().text(&Purges::default());
        assert!(
            text.contains("\nvcon_erase_party_total{outcome=\"done\"} 0\n"),
            "{text}"
        );
    }

    /// A reading is served again until it is READ_AGAIN old; a failed one
    /// is not kept, so the next scrape reads.
    #[test]
    fn a_reading_is_kept_and_a_failure_is_not() {
        let metrics = Metrics::default();
        let failed: Result<_, &str> = metrics.purges(|| Err("unread"));
        assert_eq!(failed.err(), Some("unread"), "the error is the answer");
        let first = metrics
            .purges::<()>(|| Ok(purges()))
            .expect("the first reading");
        let again = metrics
            .purges::<()>(|| panic!("read again within READ_AGAIN"))
            .expect("the kept reading");
        assert_eq!(again, first, "the same reading");
    }

    /// A reading as old as [`READ_AGAIN`] is not served again: the next
    /// scrape reads the catalogs.
    #[test]
    fn a_reading_a_minute_old_is_read_again() {
        let metrics = Metrics::default();
        metrics
            .purges::<()>(|| Ok(purges()))
            .expect("the first reading");
        let a_minute_ago = Instant::now()
            .checked_sub(READ_AGAIN)
            .expect("the host has run a minute");
        metrics
            .purges
            .lock()
            .expect("the lock")
            .as_mut()
            .expect("the reading kept")
            .0 = a_minute_ago;
        let read = metrics
            .purges::<()>(|| Ok(Purges::default()))
            .expect("the second reading");
        assert_eq!(*read, Purges::default(), "read again, not the kept one");
    }
}
