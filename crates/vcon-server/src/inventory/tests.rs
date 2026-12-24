// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The inventory's pure parts: the certificate reader, the text cleaner,
//! the instance id file and the document built from a reading.

use serde_json::{Value, json};
use time::macros::datetime;

use super::{
    EXPIRING_LISTED, INSTANCE_FILE, Live, Sweep, TEXT_MAX, certificate, der_time, document, dotted,
    instance_id, key_algorithm, printable, sample_facts,
};
use crate::backend::KeyRow;
use crate::ids::{KeyId, TenantId};
use crate::limits::{Quota, Usage};
use crate::tenants::fleet::{NEAR_QUOTA_PERCENT, Reading, near_quota};

const DAY: i64 = 86_400 * 1_000_000_000;

/// A self-signed certificate of `algorithm`, valid until `not_after`.
fn made(algorithm: &'static rcgen::SignatureAlgorithm, not_after: (i32, u8, u8)) -> Vec<u8> {
    let key = rcgen::KeyPair::generate_for(algorithm).expect("a key");
    let mut params =
        rcgen::CertificateParams::new(vec!["server.example".to_owned()]).expect("params");
    params.not_after = rcgen::date_time_ymd(not_after.0, not_after.1, not_after.2);
    params.self_signed(&key).expect("signed").der().to_vec()
}

#[test]
fn a_certificates_expiry_and_key_algorithm_are_read() {
    for (algorithm, name) in [
        (&rcgen::PKCS_ECDSA_P256_SHA256, "ecdsa-p256"),
        (&rcgen::PKCS_ECDSA_P384_SHA384, "ecdsa-p384"),
        (&rcgen::PKCS_ED25519, "ed25519"),
    ] {
        let read = certificate(&made(algorithm, (2031, 5, 6))).expect(name);
        assert_eq!(
            read.not_after,
            datetime!(2031-05-06 00:00 UTC),
            "{name}: not_after, a GeneralizedTime past 2049 or a UTCTime before"
        );
        assert_eq!(read.key_algorithm, name, "{name}: the key's algorithm");
        assert_eq!(read.subject_sha256.len(), 64, "{name}: a SHA-256 in hex");
    }
    let past_2049 = certificate(&made(&rcgen::PKCS_ED25519, (2051, 1, 2))).expect("2051");
    assert_eq!(
        past_2049.not_after,
        datetime!(2051-01-02 00:00 UTC),
        "a GeneralizedTime from 2050 on"
    );
}

#[test]
fn two_subjects_have_two_digests_and_one_subject_one() {
    let one = certificate(&made(&rcgen::PKCS_ED25519, (2031, 1, 1))).expect("one");
    let again = certificate(&made(&rcgen::PKCS_ED25519, (2032, 1, 1))).expect("again");
    assert_eq!(
        one.subject_sha256, again.subject_sha256,
        "the same subject, another key and expiry: the same digest"
    );
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519).expect("a key");
    let mut params = rcgen::CertificateParams::new(vec!["other.example".to_owned()]).expect("p");
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "other");
    let other = certificate(params.self_signed(&key).expect("signed").der()).expect("other");
    assert_ne!(
        one.subject_sha256, other.subject_sha256,
        "another subject, another digest"
    );
}

#[test]
fn bytes_that_are_not_a_certificate_are_none() {
    let der = made(&rcgen::PKCS_ED25519, (2031, 5, 6));
    for cut in [0, 1, 2, 10, der.len() / 2, der.len() - 1] {
        assert_eq!(certificate(&der[..cut]), None, "cut at {cut}");
    }
    assert_eq!(certificate(b"not DER at all"), None, "text");
    assert_eq!(
        certificate(&[0x30, 0x84, 0xff, 0xff, 0xff, 0xff]),
        None,
        "a length past the input"
    );
}

#[test]
fn utc_time_reads_two_digit_years_as_rfc_5280_says() {
    assert_eq!(
        der_time(0x17, b"491231235959Z"),
        Some(datetime!(2049-12-31 23:59:59 UTC)),
        "49 is 2049"
    );
    assert_eq!(
        der_time(0x17, b"500101000000Z"),
        Some(datetime!(1950-01-01 00:00 UTC)),
        "50 is 1950"
    );
    assert_eq!(
        der_time(0x18, b"20510102030405Z"),
        Some(datetime!(2051-01-02 03:04:05 UTC)),
        "GeneralizedTime"
    );
    for (tag, text) in [
        (0x17, &b"491231235959"[..]),
        (0x17, b"4912312359Z"),
        (0x18, b"491231235959Z"),
        (0x17, b"491331235959Z"),
        (0x04, b"491231235959Z"),
    ] {
        assert_eq!(der_time(tag, text), None, "{tag:#x} {text:?}");
    }
}

#[test]
fn an_unknown_key_algorithm_is_named_by_its_object_identifier() {
    assert_eq!(
        key_algorithm("1.2.3.4.5", None),
        "1.2.3.4.5",
        "no parameter"
    );
    assert_eq!(
        key_algorithm("1.2.840.10045.2.1", Some("1.2.3")),
        "1.2.840.10045.2.1/1.2.3",
        "an unknown curve"
    );
    assert_eq!(
        dotted(&[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01]).as_deref(),
        Some("1.2.840.113549.1.1.1"),
        "rsaEncryption"
    );
}

#[test]
fn control_characters_become_the_replacement_character() {
    assert_eq!(
        printable("\u{1b}[2J"),
        "\u{fffd}[2J",
        "an escape that clears a screen"
    );
    assert_eq!(
        printable("a\u{85}b\u{7f}c\nd"),
        "a\u{fffd}b\u{fffd}c\u{fffd}d",
        "C1, DEL, line feed"
    );
    assert_eq!(printable("eu-west"), "eu-west", "plain text is kept");
}

#[test]
fn text_is_cut_to_256_bytes_at_a_characters_boundary() {
    let long = "é".repeat(200);
    let cut = printable(&long);
    assert_eq!(cut.len(), TEXT_MAX, "128 two-byte characters");
    assert!(cut.chars().all(|c| c == 'é'), "no character is split");
    let odd = format!("a{long}");
    assert_eq!(
        printable(&odd).len(),
        TEXT_MAX - 1,
        "a character that would pass the limit is left out whole"
    );
}

#[test]
fn the_instance_id_is_made_once_private_and_kept() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("dir");
    let first = instance_id(dir.path()).expect("made");
    assert_eq!(first.len(), 32, "128 bits in hex");
    assert_eq!(
        instance_id(dir.path()).expect("read"),
        first,
        "a second start reads the same id"
    );
    let mode = std::fs::metadata(dir.path().join(INSTANCE_FILE))
        .expect("the file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "readable by the server's user alone");
    let other = tempfile::tempdir().expect("dir");
    assert_ne!(
        instance_id(other.path()).expect("made"),
        first,
        "another data directory, another id"
    );
}

#[test]
fn a_damaged_instance_file_refuses_the_start() {
    let dir = tempfile::tempdir().expect("dir");
    for text in ["", "xyz\n", "0123456789ABCDEF0123456789ABCDEF\n"] {
        std::fs::write(dir.path().join(INSTANCE_FILE), text).expect("written");
        let error = instance_id(dir.path()).expect_err(text);
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::InvalidData,
            "{text:?}: not an id"
        );
    }
}

#[test]
fn a_tenant_near_a_quota_is_one_at_90_percent_of_either_limit() {
    let usage = |bytes, vcons| Usage {
        bytes,
        versions: 0,
        vcons,
    };
    let quota = Quota {
        bytes: Some(1000),
        vcons: Some(10),
    };
    assert_eq!(NEAR_QUOTA_PERCENT, 90, "the share");
    assert!(near_quota(usage(900, 0), quota), "90% of the bytes");
    assert!(!near_quota(usage(899, 8), quota), "just under both");
    assert!(near_quota(usage(0, 9), quota), "90% of the vCons");
    assert!(
        !near_quota(usage(u64::MAX, u64::MAX), Quota::default()),
        "no quota, never near"
    );
    assert!(
        near_quota(
            usage(u64::MAX, 0),
            Quota {
                bytes: Some(u64::MAX),
                vcons: None
            }
        ),
        "no overflow at the largest values"
    );
}

const NOW: i64 = 1_800_000_000 * 1_000_000_000;

fn key(id: u8, tenant: Option<u8>, expires_in_days: Option<i64>, revoked: bool) -> KeyRow {
    KeyRow {
        id: KeyId([id; 8]),
        tenant: tenant.map(|t| TenantId([t; 16])),
        token_hash: vec![0xee; 32],
        scopes: "read".to_owned(),
        label: format!("CANARY-LABEL-{id}"),
        created_at: NOW - 10 * DAY,
        revoked_at: revoked.then_some(NOW - DAY),
        expires_at: expires_in_days.map(|days| NOW + days * DAY),
        last_used_at: None,
    }
}

fn reading(keys: Vec<KeyRow>) -> Reading {
    Reading {
        now: NOW,
        tenants: 3,
        unread: 1,
        newer_schema: 1,
        older_schema: 0,
        usage: Usage {
            bytes: 10,
            versions: 2,
            vcons: 1,
        },
        uncounted: 0,
        near_quota: 1,
        purges_awaiting_rotation: 4,
        tenants_awaiting_rotation: 2,
        oldest_awaiting_rotation: Some(datetime!(2026-11-01 00:00 UTC)),
        tenant_keys_past_wrap_warning: 0,
        oldest_tenant_key: Some(datetime!(2026-01-01 00:00 UTC)),
        master_key: KeyId([9; 8]),
        master_key_wraps: 1 << 31,
        master_key_since: None,
        keys,
        last_backup: Some(datetime!(2026-12-18 03:00 UTC)),
        server_checkpoint: None,
    }
}

fn live(days: u32) -> Live {
    Live {
        now: datetime!(2027-01-15 08:00 UTC),
        uptime_secs: 5,
        binary_sha256: Some("ab".repeat(32)),
        filesystem: Ok((1000, 50)),
        expiry_warning_days: days,
        stderr_dropped: 3,
        healthy: true,
        last_sweep: Some(Sweep {
            at: datetime!(2027-01-15 07:00 UTC),
            report: crate::serve::SweepReport {
                purged: 12,
                expired: 2,
                failed: 1,
            },
        }),
    }
}

fn answered(days: u32, keys: Vec<KeyRow>) -> Value {
    let dir = tempfile::tempdir().expect("dir");
    document(
        &sample_facts(dir.path()),
        &live(days),
        datetime!(2027-01-15 07:59 UTC),
        &reading(keys),
    )
}

#[test]
fn the_keys_listed_are_those_taken_that_expire_within_the_servers_period() {
    let keys = vec![
        key(1, Some(1), Some(30), false),
        key(2, None, Some(40), false),
        key(3, Some(1), Some(5), true),
        key(4, Some(2), None, false),
        key(5, Some(2), Some(-1), false),
    ];
    let short = answered(31, keys.clone());
    let access = &short["keys"]["access"];
    assert_eq!(
        access["expiry_warning_days"],
        json!({"days": 31, "configurable": true}),
        "the server's own period"
    );
    let listed: Vec<&str> = access["expiring"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|k| k["id"].as_str().expect("an id"))
        .collect();
    assert_eq!(
        listed,
        ["0101010101010101"],
        "30 days in, not 40, not revoked, not expired, not without expiry"
    );
    assert_eq!(access["expiring_count"], 1, "the count");
    assert_eq!(access["no_expiry"], 1, "one key with no expiry");
    assert_eq!(access["taken"], 3, "revoked and expired keys are not taken");
    let long = answered(45, keys);
    assert_eq!(
        long["keys"]["access"]["expiring_count"], 2,
        "with 45 days the 40-day key is in the period too"
    );
    assert_eq!(
        long["keys"]["access"]["expiring"][1]["tenant"],
        Value::Null,
        "an operator key has no tenant"
    );
}

#[test]
fn at_most_100_expiring_keys_are_listed_and_all_are_counted() {
    let keys = (0..=255u8)
        .map(|id| key(id, Some(1), Some(1 + i64::from(id) % 20), false))
        .collect();
    let answer = answered(31, keys);
    assert_eq!(
        answer["keys"]["access"]["expiring"]
            .as_array()
            .expect("a list")
            .len(),
        EXPIRING_LISTED,
        "the list is bounded"
    );
    assert_eq!(
        answer["keys"]["access"]["expiring_count"], 256,
        "the count is whole"
    );
    assert!(
        answer.to_string().len() < 16 * 1024,
        "the answer stays under 16 KiB: {}",
        answer.to_string().len()
    );
}

#[test]
fn no_label_token_digest_or_tenant_name_is_in_the_document() {
    let answer = answered(31, vec![key(1, Some(1), Some(3), false)]).to_string();
    assert!(!answer.contains("CANARY-LABEL"), "no key label: {answer}");
    assert!(!answer.contains(&"ee".repeat(32)), "no token digest");
    assert!(!answer.contains("acme"), "no tenant name");
}

#[test]
fn each_block_says_where_its_values_come_from() {
    let answer = answered(31, Vec::new());
    for block in [
        "identity",
        "clock",
        "build",
        "process",
        "config",
        "tls",
        "retention",
        "health",
    ] {
        assert_eq!(answer[block]["source"], "live", "{block}");
    }
    for block in ["catalog", "tenants", "storage", "keys", "audit", "backup"] {
        assert_eq!(answer[block]["source"], "cached", "{block}");
        assert_eq!(
            answer[block]["read_at"], "2027-01-15T07:59:00Z",
            "{block}: when it was read"
        );
    }
    assert_eq!(
        answer["tls"]["certificates"][0]["source"], "unavailable",
        "a certificate that was not read says so"
    );
    assert_eq!(answer["schema_version"], 1, "the form's version");
    assert_eq!(answer["self_reported"], true, "a claim, labelled so");
    assert_eq!(
        answer["build"]["signature"], "unverified",
        "never verified here"
    );
    assert_eq!(
        answer["clock"]["sent_at"], "2027-01-15T08:00:00Z",
        "the server's clock"
    );
}

#[test]
fn the_reading_is_reported_as_read() {
    let answer = answered(31, Vec::new());
    assert_eq!(
        answer["keys"]["master"]["past_wrap_warning"], true,
        "2^31 wraps is past the warning"
    );
    assert_eq!(
        answer["keys"]["purges_awaiting_rotation"],
        json!({"purges": 4, "tenants": 2, "oldest": "2026-11-01T00:00:00Z"}),
        "purges awaiting a rotation"
    );
    assert_eq!(
        answer["catalog"]["tenant_catalogs"],
        json!({"at_schema_version": 2, "older_schema": 0, "newer_schema": 1, "unread": 1}),
        "the catalogs by schema"
    );
    assert_eq!(
        answer["storage"]["filesystem"],
        json!({"source": "live", "total_bytes": 1000, "free_bytes": 50}),
        "the file system"
    );
    assert_eq!(
        answer["backup"]["last_at"], "2026-12-18T03:00:00Z",
        "the last backup"
    );
}

#[test]
fn the_last_sweep_health_and_dropped_log_lines_are_reported_as_found() {
    let answer = answered(31, Vec::new());
    assert_eq!(
        answer["retention"]["last_sweep"],
        json!({"at": "2027-01-15T07:00:00Z", "purged": 12, "expired": 2, "failed": 1}),
        "the last sweep this server ran"
    );
    assert_eq!(answer["health"]["status"], "ok", "a registry that answers");
    assert_eq!(
        answer["process"]["stderr_dropped_lines"], 3,
        "the log lines dropped"
    );
    let dir = tempfile::tempdir().expect("dir");
    let answer = document(
        &sample_facts(dir.path()),
        &Live {
            healthy: false,
            last_sweep: None,
            ..live(31)
        },
        datetime!(2027-01-15 07:59 UTC),
        &reading(Vec::new()),
    );
    assert_eq!(
        answer["retention"]["last_sweep"],
        Value::Null,
        "no sweep run since the start, or another server of the group runs them"
    );
    assert_eq!(
        answer["health"]["status"], "unavailable",
        "a registry that does not answer"
    );
}

#[test]
fn free_text_from_the_host_is_cleaned_at_the_source() {
    let dir = tempfile::tempdir().expect("dir");
    let mut facts = sample_facts(dir.path());
    facts.hostname = Some("host\u{1b}[2J".to_owned());
    facts.listeners[0].certificates = vec![Err("bad\u{7}".to_owned())];
    let answer = document(
        &facts,
        &Live {
            filesystem: Err("gone\u{9b}31m".to_owned()),
            ..live(31)
        },
        datetime!(2027-01-15 07:59 UTC),
        &reading(Vec::new()),
    );
    assert_eq!(
        answer["identity"]["hostname"], "host\u{fffd}[2J",
        "the host name"
    );
    assert_eq!(
        answer["tls"]["certificates"][0]["reason"], "bad\u{fffd}",
        "a reason"
    );
    assert_eq!(
        answer["storage"]["filesystem"]["reason"], "gone\u{fffd}31m",
        "a C1 escape"
    );
}
