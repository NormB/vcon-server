// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `audit verify` on a data directory whose logs have signed checkpoints:
//! the live logs and their exports verify, and a copy changed in each way
//! the hash tree detects is reported broken at the first record it
//! changed, live in the catalogs and in the files.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use time::OffsetDateTime;

use super::{Files, Request};
use crate::audit::chain::{Log as AuditLog, hex, leaf_hash};
use crate::audit::server::{checkpoint_line, key_line};
use crate::audit::{Action, Actor, Entry, NO_ANSWER, lines};
use crate::clock::ManualClock;
use crate::commands::{Command, CommandError, Log, run};
use crate::config::Config;
use crate::envelope::Key;
use crate::fs::OsFs;
use crate::ids::TenantId;
use crate::tenants::Tenants;

const CLOSE_AFTER: Duration = Duration::from_secs(120);

/// A data directory with two tenants. The first one's log holds records
/// under two checkpoints, a counted record closed under the first, and two
/// records after the second, the unsigned tail; the second's log holds a
/// record under a checkpoint of its own.
struct Deployment {
    dir: tempfile::TempDir,
    config: Config,
    tenant: TenantId,
    other: TenantId,
}

fn config_for(data: &Path, master: &Path) -> Config {
    crate::config::parse(&format!(
        "listen = \"127.0.0.1:1\"\ndata_dir = {data:?}\nmaster_key = {master:?}\n\
         [tls]\ncert = \"c\"\nkey = \"k\"\n"
    ))
    .expect("a configuration")
}

fn made(config: &Config, name: &str) -> TenantId {
    let mut out = Vec::new();
    run(
        config,
        &Command::TenantCreate {
            name: name.to_owned(),
            retention: None,
        },
        &mut out,
    )
    .expect("a tenant");
    let made: Value = serde_json::from_slice(&out).expect("a JSON line");
    TenantId::parse(made["id"].as_str().expect("an id")).expect("a tenant id")
}

fn retention() -> Entry {
    Entry {
        actor: Actor::Cli,
        action: Action::Retention,
        target: None,
        version: None,
        status: NO_ANSWER,
    }
}

fn refused() -> Entry {
    Entry {
        actor: Actor::Cli,
        action: Action::AuthFailed,
        target: None,
        version: None,
        status: 401,
    }
}

fn deployment() -> Deployment {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("temp dir");
    let data = dir.path().join("data");
    std::fs::create_dir(&data).expect("data dir");
    let master = dir.path().join("master.key");
    std::fs::write(&master, [0x5a; 32]).expect("master key file");
    std::fs::set_permissions(&master, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    let config = config_for(&data, &master);
    let tenant = made(&config, "acme");
    let other = made(&config, "other");
    // A clock of the test's own, so the counted record's minute ends and
    // its close is due at the first checkpoint.
    let now = OffsetDateTime::now_utc();
    let clock = Arc::new(ManualClock::at(now));
    let tenants = Tenants::open_beside(
        &data,
        Key::load_master(&master).expect("master"),
        Arc::new(OsFs),
        clock.clone(),
    )
    .expect("opens");
    let store = tenants.store(tenant).expect("the tenant's store");
    for _ in 0..5 {
        store.log(&retention()).expect("recorded");
    }
    store.count(&refused()).expect("counted");
    tenants
        .store(other)
        .expect("the other store")
        .log(&retention())
        .expect("recorded");
    clock.set(now + time::Duration::minutes(4));
    tick(&tenants);
    for _ in 0..3 {
        store.log(&retention()).expect("recorded");
    }
    clock.set(now + time::Duration::minutes(5));
    tick(&tenants);
    for _ in 0..2 {
        store.log(&retention()).expect("recorded");
    }
    Deployment {
        dir,
        config,
        tenant,
        other,
    }
}

fn tick(tenants: &Tenants) {
    let report = tenants.checkpoint_tick(
        CLOSE_AFTER,
        crate::audit::checkpoint::SignatureScheme::Ed25519,
        None,
        &|| false,
    );
    assert_eq!(report.failed, 0, "every log checkpointed: {report:?}");
}

impl Deployment {
    fn tenants(&self) -> Tenants {
        Tenants::open_beside(
            &self.config.data_dir,
            Key::load_master(
                self.config
                    .master_key
                    .as_deref()
                    .expect("a master key file"),
            )
            .expect("master"),
            Arc::new(OsFs),
            Arc::new(crate::clock::SystemClock),
        )
        .expect("opens")
    }

    /// What `audit export` writes of the tenant's log.
    fn export(&self, log: &Log) -> String {
        let mut out = Vec::new();
        run(
            &self.config,
            &Command::AuditExport {
                log: log.clone(),
                since: None,
            },
            &mut out,
        )
        .expect("exported");
        String::from_utf8(out).expect("text")
    }

    /// The checkpoint lines and key lines `GET /audit/checkpoints` and
    /// `GET /audit/checkpoint-keys` serve for `id`'s log.
    fn published(&self, id: TenantId) -> (String, String) {
        let tenants = self.tenants();
        let (stored, keys) = tenants
            .store(id)
            .expect("the store")
            .checkpoints(0)
            .expect("the checkpoints");
        let servers = tenants
            .server_checkpoints()
            .expect("the server checkpoints");
        let checkpoints = stored
            .iter()
            .map(|c| checkpoint_line(AuditLog::Tenant(id), c, &servers))
            .collect();
        let keys = keys.iter().map(key_line).collect();
        (checkpoints, keys)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).expect("written");
        path
    }

    fn log(&self) -> Log {
        Log::Tenant(self.tenant.to_string())
    }

    /// `audit verify` of the export `log` with `checkpoints` and `keys`.
    fn verify_files(&self, log: &str, checkpoints: &str, keys: &str) -> Verified {
        self.verify_files_with(log, checkpoints, keys, Vec::new(), Vec::new())
    }

    fn verify_files_with(
        &self,
        log: &str,
        checkpoints: &str,
        keys: &str,
        witnesses: Vec<PathBuf>,
        trusted: Vec<String>,
    ) -> Verified {
        let request = Request {
            log: self.log(),
            files: Some(Files {
                log: self.file("log.jsonl", log),
                checkpoints: Some(self.file("checkpoints.jsonl", checkpoints)),
                keys: Some(self.file("keys.jsonl", keys)),
            }),
            witnesses,
            trusted,
        };
        verified(&self.config, request)
    }

    /// `audit verify` of the live log `log`.
    fn verify_live(&self, log: Log) -> Verified {
        verified(
            &self.config,
            Request {
                log,
                files: None,
                witnesses: Vec::new(),
                trusted: Vec::new(),
            },
        )
    }
}

/// The report line `audit verify` printed, and how it ended.
struct Verified {
    report: Value,
    done: Result<(), CommandError>,
}

impl Verified {
    /// The kind and place of the break, which the report and the error
    /// both name.
    fn broken(&self) -> (String, u64) {
        let Err(CommandError::AuditBroken(broken)) = &self.done else {
            panic!("a break: {:?} {}", self.done, self.report);
        };
        let kind = self.report["break"]["kind"]
            .as_str()
            .expect("the report names the kind")
            .to_owned();
        assert_eq!(kind, broken.kind.as_str(), "the report and the error agree");
        assert_eq!(
            self.report["break"]["n"], broken.n,
            "the report and the error name one place"
        );
        (kind, broken.n)
    }

    fn intact(&self) -> &Value {
        assert!(
            self.done.is_ok(),
            "it verifies: {:?} {}",
            self.done,
            self.report
        );
        assert!(self.report["break"].is_null(), "no break: {}", self.report);
        &self.report
    }
}

fn verified(config: &Config, request: Request) -> Verified {
    let mut out = Vec::new();
    let done = run(config, &Command::AuditVerify(request), &mut out);
    let text = String::from_utf8(out).expect("text");
    let mut lines = text.lines();
    let report = serde_json::from_str(lines.next().expect("a report line")).expect("JSON");
    assert!(lines.next().is_none(), "one line: {text}");
    Verified { report, done }
}

/// The lines of `text`, as JSON objects.
fn objects(text: &str) -> Vec<Value> {
    text.lines()
        .map(|l| serde_json::from_str(l).expect("a JSON line"))
        .collect()
}

fn joined(lines: &[Value]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// The index of the line at place `n`.
fn at(lines: &[Value], n: u64) -> usize {
    lines
        .iter()
        .position(|l| l["n"] == n)
        .expect("a record at the place")
}

/// The places the checkpoints cover, in order.
fn covered(checkpoints: &str) -> Vec<u64> {
    objects(checkpoints)
        .iter()
        .map(|c| c["n"].as_u64().expect("n"))
        .collect()
}

/// `line` with its leaf made again from its fields: a change made by
/// someone who knows how a leaf is made.
fn releafed(log: AuditLog, line: &mut Value) {
    let read = lines::parse_line(1, &line.to_string()).expect("a record");
    let leaf = leaf_hash(log, read.n.expect("a place"), &read.record());
    line["leaf"] = Value::String(hex(&leaf));
}

// What must work.

#[test]
fn a_live_tenant_log_verifies_to_its_last_checkpoint() {
    let d = deployment();
    let (checkpoints, _) = d.published(d.tenant);
    let last = *covered(&checkpoints).last().expect("a checkpoint");
    let v = d.verify_live(d.log());
    let report = v.intact();
    assert_eq!(report["log"], d.tenant.to_string(), "the tenant's log");
    assert_eq!(report["checkpoints"], 2, "both checkpoints verify");
    assert_eq!(report["verified_to"], last, "to the last checkpoint");
    assert_eq!(report["unsigned_tail"], 2, "the two records after it");
    assert_eq!(report["records"], last + 2, "every record");
    assert_eq!(report["open_counts"], 0, "the count was closed");
    assert_eq!(report["legacy"], 0, "no record from before the tree");
}

#[test]
fn the_live_admin_log_verifies() {
    let d = deployment();
    let v = d.verify_live(Log::Admin);
    let report = v.intact();
    assert_eq!(report["log"], "admin", "the admin log");
    assert!(
        report["checkpoints"].as_u64() >= Some(1),
        "checkpointed: {report}"
    );
}

#[test]
fn an_export_with_its_checkpoints_verifies_as_the_live_log_does() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let files = d.verify_files(&d.export(&d.log()), &checkpoints, &keys);
    let live = d.verify_live(d.log());
    assert_eq!(files.intact(), live.intact(), "one report");
    let key = &objects(&keys)[0];
    assert_eq!(
        live.intact()["signed_by"],
        serde_json::json!({"key_id": key["key_id"], "alg": "ed25519"}),
        "the key that signed the last checkpoint"
    );
}

#[test]
fn a_pinned_key_that_signed_verifies() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let public = objects(&keys)[0]["public"]
        .as_str()
        .expect("hex")
        .to_owned();
    let v = d.verify_files_with(
        &d.export(&d.log()),
        &checkpoints,
        &keys,
        Vec::new(),
        vec![public],
    );
    v.intact();
}

#[test]
fn a_witness_kept_from_an_earlier_read_verifies() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let witness = d.file("witness.jsonl", &checkpoints);
    let v = d.verify_files_with(
        &d.export(&d.log()),
        &checkpoints,
        &keys,
        vec![witness],
        Vec::new(),
    );
    v.intact();
}

#[test]
fn an_export_alone_verifies_as_an_unsigned_tail() {
    let d = deployment();
    let request = Request {
        log: d.log(),
        files: Some(Files {
            log: d.file("log.jsonl", &d.export(&d.log())),
            checkpoints: None,
            keys: None,
        }),
        witnesses: Vec::new(),
        trusted: Vec::new(),
    };
    let v = verified(&d.config, request);
    let report = v.intact();
    assert_eq!(report["verified_to"], 0, "nothing signed");
    assert_eq!(
        report["unsigned_tail"], report["records"],
        "every record in the tail"
    );
}

// What must be found: an export changed in each way.

#[test]
fn an_edited_record_breaks_at_its_leaf() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let mut log = objects(&d.export(&d.log()));
    let i = at(&log, 2);
    log[i]["status"] = Value::from(500);
    let v = d.verify_files(&joined(&log), &checkpoints, &keys);
    assert_eq!(v.broken(), ("leaf".to_owned(), 2), "at place 2");
    assert_eq!(v.report["records"], 2, "the read stopped at the break");
}

#[test]
fn an_edited_record_with_its_leaf_made_again_breaks_at_the_checkpoint() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let first = covered(&checkpoints)[0];
    let mut log = objects(&d.export(&d.log()));
    let i = at(&log, 2);
    log[i]["status"] = Value::from(500);
    releafed(AuditLog::Tenant(d.tenant), &mut log[i]);
    let v = d.verify_files(&joined(&log), &checkpoints, &keys);
    assert_eq!(v.broken(), ("root".to_owned(), first), "at its checkpoint");
}

#[test]
fn a_removed_record_breaks_as_a_gap() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let mut log = objects(&d.export(&d.log()));
    log.remove(at(&log, 3));
    let v = d.verify_files(&joined(&log), &checkpoints, &keys);
    assert_eq!(v.broken(), ("gap".to_owned(), 3), "at place 3");
}

#[test]
fn two_swapped_records_break_as_a_gap() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let mut log = objects(&d.export(&d.log()));
    let i = at(&log, 3);
    log.swap(i, i + 1);
    let v = d.verify_files(&joined(&log), &checkpoints, &keys);
    assert_eq!(v.broken(), ("gap".to_owned(), 3), "at place 3");
}

#[test]
fn a_seq_that_does_not_rise_breaks_as_order() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let mut log = objects(&d.export(&d.log()));
    let i = at(&log, 4);
    log[i]["seq"] = log[i - 1]["seq"].clone();
    let v = d.verify_files(&joined(&log), &checkpoints, &keys);
    assert_eq!(v.broken(), ("order".to_owned(), 4), "at place 4");
}

#[test]
fn a_raised_count_breaks_at_the_counted_record() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let mut log = objects(&d.export(&d.log()));
    let i = log
        .iter()
        .position(|l| l["counted"] == true)
        .expect("a counted record");
    let n = log[i]["n"].as_u64().expect("a place");
    log[i]["count"] = Value::from(7);
    let v = d.verify_files(&joined(&log), &checkpoints, &keys);
    assert_eq!(v.broken(), ("count".to_owned(), n), "at the counted record");
}

#[test]
fn a_tail_cut_under_its_checkpoint_breaks_as_truncated() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let last = *covered(&checkpoints).last().expect("a checkpoint");
    let mut log = objects(&d.export(&d.log()));
    log.truncate(at(&log, last - 1));
    let v = d.verify_files(&joined(&log), &checkpoints, &keys);
    assert_eq!(v.broken(), ("truncated".to_owned(), last), "its checkpoint");
}

#[test]
fn a_tail_cut_with_its_checkpoints_is_found_by_a_witness() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let witness = d.file("witness.jsonl", &checkpoints);
    let first = covered(&checkpoints)[0];
    let last = *covered(&checkpoints).last().expect("a checkpoint");
    let mut log = objects(&d.export(&d.log()));
    log.truncate(at(&log, first));
    let kept = joined(&objects(&checkpoints)[..1]);
    let v = d.verify_files_with(&joined(&log), &kept, &keys, vec![witness], Vec::new());
    assert_eq!(
        v.broken(),
        ("witness-ahead".to_owned(), last),
        "the witness's last place"
    );
}

#[test]
fn a_log_rewritten_without_its_checkpoints_is_found_by_a_witness() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let witness = d.file("witness.jsonl", &checkpoints);
    let first = covered(&checkpoints)[0];
    let mut log = objects(&d.export(&d.log()));
    let i = at(&log, 1);
    log[i]["status"] = Value::from(500);
    releafed(AuditLog::Tenant(d.tenant), &mut log[i]);
    let v = d.verify_files_with(&joined(&log), "", &keys, vec![witness], Vec::new());
    assert_eq!(
        v.broken(),
        ("witness-differs".to_owned(), first),
        "at the witness's first place"
    );
}

#[test]
fn a_removed_checkpoint_breaks_the_next_one_as_prev() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let last = *covered(&checkpoints).last().expect("a checkpoint");
    let kept = joined(&objects(&checkpoints)[1..]);
    let v = d.verify_files(&d.export(&d.log()), &kept, &keys);
    assert_eq!(
        v.broken(),
        ("prev".to_owned(), last),
        "the second checkpoint"
    );
}

#[test]
fn a_flipped_signature_breaks() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let first = covered(&checkpoints)[0];
    let mut lines = objects(&checkpoints);
    let signature = lines[0]["signature"].as_str().expect("hex").to_owned();
    let flipped = if signature.starts_with('0') { "1" } else { "0" };
    lines[0]["signature"] = Value::String(format!("{flipped}{}", &signature[1..]));
    let v = d.verify_files(&d.export(&d.log()), &joined(&lines), &keys);
    assert_eq!(v.broken(), ("signature".to_owned(), first), "the first");
}

#[test]
fn a_key_that_is_not_pinned_breaks() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let first = covered(&checkpoints)[0];
    let v = d.verify_files_with(
        &d.export(&d.log()),
        &checkpoints,
        &keys,
        Vec::new(),
        vec!["ab".repeat(32)],
    );
    assert_eq!(v.broken(), ("untrusted-key".to_owned(), first), "the first");
}

#[test]
fn checkpoints_of_another_log_break_as_wrong_log() {
    let d = deployment();
    let (theirs, their_keys) = d.published(d.other);
    let n = covered(&theirs)[0];
    let v = d.verify_files(&d.export(&d.log()), &theirs, &their_keys);
    assert_eq!(v.broken(), ("wrong-log".to_owned(), n), "their checkpoint");
}

#[test]
fn a_record_from_before_the_tree_added_breaks_as_legacy() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let mut log = objects(&d.export(&d.log()));
    let mut old = log[0].clone();
    old["n"] = Value::Null;
    old["leaf"] = Value::Null;
    log.insert(0, old);
    let v = d.verify_files(&joined(&log), &checkpoints, &keys);
    assert_eq!(v.broken(), ("legacy".to_owned(), 0), "the legacy digest");
}

#[test]
fn a_record_from_before_the_tree_after_its_start_breaks_as_legacy() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let mut log = objects(&d.export(&d.log()));
    let i = at(&log, 3);
    log[i]["n"] = Value::Null;
    log[i]["leaf"] = Value::Null;
    let v = d.verify_files(&joined(&log), &checkpoints, &keys);
    assert_eq!(v.broken(), ("legacy".to_owned(), 3), "where it stands");
}

// What must be found: the live catalogs changed.

#[test]
fn a_changed_record_in_a_tenant_catalog_breaks_at_its_leaf() {
    let d = deployment();
    d.tenants()
        .store(d.tenant)
        .expect("the store")
        .conn_for_test()
        .execute("UPDATE audit SET status = 500 WHERE n = 2", [])
        .expect("changed");
    let v = d.verify_live(d.log());
    assert_eq!(v.broken(), ("leaf".to_owned(), 2), "at place 2");
}

#[test]
fn a_deleted_record_in_a_tenant_catalog_breaks_as_a_gap() {
    let d = deployment();
    d.tenants()
        .store(d.tenant)
        .expect("the store")
        .conn_for_test()
        .execute("DELETE FROM audit WHERE n = 3", [])
        .expect("deleted");
    let v = d.verify_live(d.log());
    assert_eq!(v.broken(), ("gap".to_owned(), 3), "at place 3");
}

#[test]
fn reordered_records_in_a_tenant_catalog_break_as_a_gap() {
    let d = deployment();
    let store = d.tenants().store(d.tenant).expect("the store");
    let conn = store.conn_for_test();
    let seq = |n: i64| -> i64 {
        conn.query_row("SELECT seq FROM audit WHERE n = ?1", [n], |r| r.get(0))
            .expect("a record")
    };
    let (third, fourth) = (seq(3), seq(4));
    for (n, to) in [(3, -1), (4, third), (3, fourth)] {
        conn.execute("UPDATE audit SET seq = ?2 WHERE n = ?1", [n, to])
            .expect("reordered");
    }
    drop(conn);
    let v = d.verify_live(d.log());
    assert_eq!(v.broken(), ("gap".to_owned(), 3), "at place 3");
}

#[test]
fn a_changed_checkpoint_signature_in_a_tenant_catalog_breaks() {
    let d = deployment();
    let (checkpoints, _) = d.published(d.tenant);
    let first = covered(&checkpoints)[0];
    d.tenants()
        .store(d.tenant)
        .expect("the store")
        .conn_for_test()
        .execute(
            "UPDATE audit_checkpoint SET signature = zeroblob(64) WHERE n = ?1",
            [i64::try_from(first).expect("a place SQLite holds")],
        )
        .expect("changed");
    let v = d.verify_live(d.log());
    assert_eq!(v.broken(), ("signature".to_owned(), first), "the first");
}

#[test]
fn a_changed_record_in_the_admin_log_breaks_at_its_leaf() {
    let d = deployment();
    d.tenants()
        .conn_for_test()
        .execute("UPDATE audit SET actor = 'someone' WHERE n = 0", [])
        .expect("changed");
    let v = d.verify_live(Log::Admin);
    assert_eq!(v.broken(), ("leaf".to_owned(), 0), "at place 0");
}

// The edges.

#[test]
fn an_export_whose_last_line_has_no_newline_verifies() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let log = d.export(&d.log());
    let v = d.verify_files(log.trim_end(), &checkpoints, &keys);
    v.intact();
}

#[test]
fn a_line_that_is_no_record_is_refused_with_its_number() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let log = format!("{}not json\n", d.export(&d.log()));
    let request = Request {
        log: d.log(),
        files: Some(Files {
            log: d.file("log.jsonl", &log),
            checkpoints: Some(d.file("checkpoints.jsonl", &checkpoints)),
            keys: Some(d.file("keys.jsonl", &keys)),
        }),
        witnesses: Vec::new(),
        trusted: Vec::new(),
    };
    let mut out = Vec::new();
    let done = run(&d.config, &Command::AuditVerify(request), &mut out);
    assert!(out.is_empty(), "no report");
    let Err(CommandError::VerifyFile { what, why, .. }) = &done else {
        panic!("the file is refused: {done:?}");
    };
    let number = log.lines().count();
    assert_eq!(*what, "an audit export", "the export");
    assert!(
        why.contains(&format!("line {number} ")),
        "names line {number}: {why}"
    );
}

#[test]
fn a_witness_of_another_log_is_refused() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let (theirs, _) = d.published(d.other);
    let witness = d.file("witness.jsonl", &theirs);
    let request = Request {
        log: d.log(),
        files: Some(Files {
            log: d.file("log.jsonl", &d.export(&d.log())),
            checkpoints: Some(d.file("checkpoints.jsonl", &checkpoints)),
            keys: Some(d.file("keys.jsonl", &keys)),
        }),
        witnesses: vec![witness],
        trusted: Vec::new(),
    };
    let mut out = Vec::new();
    let done = run(&d.config, &Command::AuditVerify(request), &mut out);
    assert!(
        matches!(
            done,
            Err(CommandError::VerifyFile {
                what: "checkpoint lines of this log",
                ..
            })
        ),
        "refused: {done:?}"
    );
    assert!(out.is_empty(), "no report");
}

#[test]
fn a_trusted_key_that_is_not_hex_is_refused() {
    let d = deployment();
    let request = Request {
        log: d.log(),
        files: None,
        witnesses: Vec::new(),
        trusted: vec!["not-a-key".to_owned()],
    };
    let mut out = Vec::new();
    let done = run(&d.config, &Command::AuditVerify(request), &mut out);
    let Err(CommandError::AuditVerify(why)) = done else {
        panic!("refused: {done:?}");
    };
    assert!(why.contains("--trusted-key not-a-key"), "names it: {why}");
}

#[test]
fn files_are_checked_with_no_data_directory() {
    let d = deployment();
    let (checkpoints, keys) = d.published(d.tenant);
    let log = d.export(&d.log());
    let elsewhere = config_for(
        Path::new("/nonexistent/data"),
        Path::new("/nonexistent/key"),
    );
    let request = Request {
        log: d.log(),
        files: Some(Files {
            log: d.file("log.jsonl", &log),
            checkpoints: Some(d.file("checkpoints.jsonl", &checkpoints)),
            keys: Some(d.file("keys.jsonl", &keys)),
        }),
        witnesses: Vec::new(),
        trusted: Vec::new(),
    };
    verified(&elsewhere, request).intact();
}
