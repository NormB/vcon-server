// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `audit erasures-missing` against a data directory restored from a
//! backup taken before the erasures it must find: the backup is made by
//! `vcon-server backup`, the log exported by `audit export`, and the
//! restored directory is the backup itself.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use uuid::Uuid;
use vcon::read::{Limits, inspect};

use super::Request;
use crate::audit::chain::{hex, leaf_hash};
use crate::audit::{Log as AuditLog, lines};
use crate::clock::SystemClock;
use crate::commands::{Command, CommandError, Log, run};
use crate::config::Config;
use crate::envelope::Key;
use crate::fs::OsFs;
use crate::ids::{KeyId, TenantId, VersionId};
use crate::retention::Retention;
use crate::store::{Caller, Created, Store};
use crate::tenants::Tenants;

const LIMIT: u64 = 1 << 20;
const FIRST: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const SECOND: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc47";

/// A data directory with one tenant, and the place its backup goes.
struct Setup {
    dir: tempfile::TempDir,
    config: Config,
    tenant: String,
}

fn config_for(data: &Path, master: &Path) -> Config {
    crate::config::parse(&format!(
        "listen = \"127.0.0.1:1\"\ndata_dir = {data:?}\nmaster_key = {master:?}\n\
         [tls]\ncert = \"c\"\nkey = \"k\"\n"
    ))
    .expect("a configuration")
}

fn setup() -> Setup {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("temp dir");
    let data = dir.path().join("data");
    std::fs::create_dir(&data).expect("data dir");
    let master = dir.path().join("master.key");
    std::fs::write(&master, [0x5a; 32]).expect("master key file");
    std::fs::set_permissions(&master, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    let config = config_for(&data, &master);
    let mut out = Vec::new();
    run(
        &config,
        &Command::TenantCreate {
            name: "acme".to_owned(),
            retention: None,
        },
        &mut out,
    )
    .expect("a tenant");
    let made: Value = serde_json::from_slice(&out).expect("a JSON line");
    let tenant = made["id"].as_str().expect("an id").to_owned();
    Setup {
        dir,
        config,
        tenant,
    }
}

impl Setup {
    /// The registry of the directory `config` names, opened as a test
    /// reads it, with no command's lock held.
    fn tenants(config: &Config) -> Tenants {
        Tenants::open_beside(
            &config.data_dir,
            Key::load_master(config.master_key.as_deref().expect("a master key file"))
                .expect("master"),
            Arc::new(OsFs),
            Arc::new(SystemClock),
        )
        .expect("opens")
    }

    fn store(&self, config: &Config) -> Arc<Store> {
        Setup::tenants(config)
            .store(TenantId::parse(&self.tenant).expect("an id"))
            .expect("the tenant's store")
    }

    /// Takes the backup, and answers the configuration of the directory
    /// restored from it: the backup itself, under the same master key.
    fn backup(&self) -> Config {
        let to = self.dir.path().join("backup");
        let mut out = Vec::new();
        run(&self.config, &Command::Backup { to: to.clone() }, &mut out).expect("backed up");
        config_for(
            &to,
            self.config
                .master_key
                .as_deref()
                .expect("a master key file"),
        )
    }

    /// Exports the tenant's log of the live directory to a file.
    fn export(&self) -> PathBuf {
        let mut out = Vec::new();
        run(
            &self.config,
            &Command::AuditExport {
                log: Log::Tenant(self.tenant.clone()),
                since: None,
            },
            &mut out,
        )
        .expect("exported");
        let path = self.dir.path().join("before.jsonl");
        std::fs::write(&path, out).expect("written");
        path
    }

    fn request(&self, log: &Path) -> Request {
        Request {
            tenant: self.tenant.clone(),
            log: log.to_owned(),
            since: None,
            apply: false,
            trust_index: false,
            erase_shared: false,
        }
    }
}

/// Runs the command on `restored`: its lines, and its error.
fn missing(restored: &Config, request: Request) -> (Vec<Value>, Result<(), CommandError>) {
    let mut out = Vec::new();
    let done = run(restored, &Command::AuditErasuresMissing(request), &mut out);
    let lines = String::from_utf8(out)
        .expect("text")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect();
    (lines, done)
}

/// The lines of one action, and the last line, the counts.
fn of<'a>(lines: &'a [Value], action: &str) -> Vec<&'a Value> {
    lines.iter().filter(|l| l["action"] == action).collect()
}

fn counts(lines: &[Value]) -> &Value {
    lines.last().expect("the line of counts")
}

fn caller() -> Caller {
    Caller { key: KeyId([1; 8]) }
}

/// Stores a vCon of `parties` under `uuid`, with a text of party 0 and,
/// when `shared`, a recording of parties 0 and 1.
fn stored(store: &Store, uuid: &str, parties: &Value, shared: bool) -> VersionId {
    let mut dialog = vec![json!({"type": "text", "start": "2026-10-23T12:00:01Z",
        "parties": 0, "mediatype": "text/plain", "body": "hello", "encoding": "none"})];
    if shared {
        dialog.push(json!({"type": "text", "start": "2026-10-23T12:00:02Z",
            "parties": [0, 1], "mediatype": "text/plain", "body": "both", "encoding": "none"}));
    }
    let body = serde_json::to_vec(&json!({
        "vcon": "0.4.0",
        "uuid": uuid,
        "created_at": "2026-10-23T12:00:00Z",
        "parties": parties,
        "dialog": dialog,
        "analysis": [],
        "attachments": []
    }))
    .expect("JSON");
    let found = inspect(&body, None, &Limits::new(LIMIT), &BTreeSet::new()).expect("a vCon");
    match store.create(&caller(), &found, &body) {
        Ok(Created::New(version)) => version,
        other => panic!("a new vCon: {other:?}"),
    }
}

fn alice_and_bob() -> Value {
    json!([{"tel": "+15555550100", "name": "Alice"}, {"tel": "+15555550101", "name": "Bob"}])
}

fn uuid(text: &str) -> Uuid {
    Uuid::parse_str(text).expect("a uuid")
}

/// An erasure of one party, with nothing else asked.
fn asked(party: usize, shared: bool) -> crate::erasure::Request {
    crate::erasure::Request {
        party,
        shared,
        ..Default::default()
    }
}

fn erase(store: &Store, uuid: Uuid, version: VersionId, party: usize) -> VersionId {
    store
        .erase_party(&caller(), uuid, version, asked(party, false), LIMIT)
        .expect("erased")
        .version
}

/// The parties of `uuid` in the directory `config` names.
fn parties(s: &Setup, config: &Config, uuid: Uuid) -> Value {
    let read = s.store(config).get(&caller(), uuid).expect("reads");
    serde_json::from_slice::<Value>(&read.body).expect("JSON")["parties"].clone()
}

/// The records of `action` in the tenant's log in `config`'s directory.
fn records(s: &Setup, config: &Config, action: &str) -> Vec<Value> {
    let mut out = Vec::new();
    s.store(config).export(None, &mut out).expect("exported");
    String::from_utf8(out)
        .expect("text")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("JSON"))
        .filter(|r| r["action"] == action)
        .collect()
}

/// A line of a log that says no more than which record it is.
fn plain(seq: i64, action: &str, target: &str, version: &str) -> lines::Line {
    lines::Line {
        seq,
        n: None,
        leaf: None,
        at: "2026-10-25T12:00:00Z".to_owned(),
        actor: "cli".to_owned(),
        action: action.to_owned(),
        target: Some(target.to_owned()),
        version: Some(version.to_owned()),
        status: Some(200),
        counted: false,
        count: 1,
        closes: None,
        purpose: None,
        signer: None,
        fingerprint: None,
    }
}

#[test]
fn what_an_erasure_asked_for_is_told_by_the_later_records_of_its_version() {
    let log = [
        plain(1, "erase_subject", "a/0", "v2"),
        plain(2, "erase_party", "a/0", "v2"),
        plain(3, "coarsen_times", "a/0", "v2"),
        plain(4, "erase_party", "a/0", "v3"),
        plain(5, "erase_subject", "a/1", "v3"),
        plain(6, "erase_party", "b/0", "v4"),
        plain(7, "erase_subject", "b/0", "v4"),
        plain(8, "coarsen_times", "b/0", "v4"),
    ];
    let beside = super::Beside::of(&log);
    for (record, asked, why) in [
        (1, [false, true], "an earlier record is not its own"),
        (3, [false, false], "nor one of another version or party"),
        (5, [true, true], "both"),
    ] {
        assert_eq!(beside.asked(&log[record]), asked, "{why}");
    }
}

/// Every erasure once looked through the whole log twice: a log of this
/// length then took minutes.
#[test]
fn a_log_of_many_erasures_is_looked_through_once() {
    const ERASURES: i64 = 100_000;
    let log: Vec<lines::Line> = (0..ERASURES)
        .flat_map(|n| {
            let version = format!("v{n}");
            [
                plain(2 * n, "erase_party", "a/0", &version),
                plain(2 * n + 1, "erase_subject", "a/0", &version),
            ]
        })
        .collect();
    let started = std::time::Instant::now();
    let beside = super::Beside::of(&log);
    let found = log
        .iter()
        .filter(|record| record.action == "erase_party")
        .filter(|record| beside.asked(record) == [true, false])
        .count();
    assert_eq!(found, 100_000, "each has its own");
    assert!(
        started.elapsed().as_secs() < 20,
        "in {:?}",
        started.elapsed()
    );
}

/// A restore that lost one erasure, of Alice from `FIRST`.
fn lost_one(s: &Setup) -> (Config, PathBuf) {
    let store = s.store(&s.config);
    let version = stored(&store, FIRST, &alice_and_bob(), false);
    let restored = s.backup();
    erase(&store, uuid(FIRST), version, 0);
    (restored, s.export())
}

// What must work.

#[test]
fn an_erasure_made_after_the_backup_is_found_missing() {
    let s = setup();
    let (restored, log) = lost_one(&s);
    let (lines, done) = missing(&restored, s.request(&log));
    let erasures = of(&lines, "erase_party");
    assert_eq!(erasures.len(), 1, "one erasure after the backup: {lines:?}");
    let e = erasures[0];
    assert_eq!(
        (
            &e["uuid"],
            &e["index"],
            &e["vcon"],
            &e["party"],
            &e["fingerprint"],
            &e["missing"]
        ),
        (
            &json!(FIRST),
            &json!(0),
            &json!("live"),
            &json!("present"),
            &json!("matches"),
            &json!(true)
        ),
        "the restored vCon still holds the party the record names: {e}"
    );
    assert_eq!(counts(&lines)["erasures_missing"], 1, "{lines:?}");
    assert!(
        matches!(done, Err(CommandError::RestoreUndid(1))),
        "the command fails while one is missing: {done:?}"
    );
    assert_eq!(
        parties(&s, &restored, uuid(FIRST))[0]["name"],
        "Alice",
        "the report changes nothing"
    );
}

#[test]
fn apply_erases_the_party_again_as_the_actor_restore_and_then_nothing_is_missing() {
    let s = setup();
    let (restored, log) = lost_one(&s);
    let mut request = s.request(&log);
    request.apply = true;
    let (lines, done) = missing(&restored, request.clone());
    assert!(done.is_ok(), "nothing left undone: {done:?} {lines:?}");
    let e = of(&lines, "erase_party")[0];
    assert_eq!(e["applied"], true, "run again: {e}");
    assert_eq!(counts(&lines)["erasures_applied"], 1, "{lines:?}");
    assert_eq!(
        parties(&s, &restored, uuid(FIRST))[0],
        json!({}),
        "Alice erased in the restored directory"
    );
    let erasures = records(&s, &restored, "erase_party");
    assert_eq!(
        (&erasures[0]["actor"], &erasures[0]["status"]),
        (&json!("restore"), &json!(200)),
        "recorded with the actor restore: {erasures:?}"
    );
    // The command's own records are not in the export, so the backup's
    // place is found again, and the erasure is now applied.
    let (lines, done) = missing(&restored, request);
    assert!(done.is_ok(), "a second run finds nothing: {done:?}");
    let e = of(&lines, "erase_party")[0];
    assert_eq!(
        (&e["party"], &e["missing"]),
        (&json!("erased"), &json!(false)),
        "already applied, skipped: {e}"
    );
    assert!(e.get("applied").is_none(), "not run again: {e}");
}

#[test]
fn an_erasure_the_restored_data_already_has_is_not_missing() {
    let s = setup();
    let store = s.store(&s.config);
    let version = stored(&store, FIRST, &alice_and_bob(), false);
    erase(&store, uuid(FIRST), version, 0);
    let restored = s.backup();
    let log = s.export();
    let mut request = s.request(&log);
    request.since = Some("2000-01-01T00:00:00Z".to_owned());
    let (lines, done) = missing(&restored, request);
    assert!(done.is_ok(), "nothing missing: {done:?} {lines:?}");
    let e = of(&lines, "erase_party")[0];
    assert_eq!(
        (&e["party"], &e["missing"]),
        (&json!("erased"), &json!(false)),
        "the backup already has it: {e}"
    );
    assert_eq!(counts(&lines)["since"], "2000-01-01T00:00:00Z", "{lines:?}");
}

#[test]
fn a_deletion_and_a_key_revocation_after_the_backup_are_listed_as_undone() {
    let s = setup();
    let store = s.store(&s.config);
    stored(&store, SECOND, &alice_and_bob(), false);
    let mut out = Vec::new();
    run(
        &s.config,
        &Command::KeyCreate {
            owner: crate::commands::Owner::Tenant {
                id: s.tenant.clone(),
                scopes: vec!["read".to_owned()],
            },
            label: "reader".to_owned(),
            life: crate::tenants::KeyLife::Default,
        },
        &mut out,
    )
    .expect("a key");
    let key: Value = serde_json::from_slice(&out).expect("JSON");
    let key = key["id"].as_str().expect("an id").to_owned();
    let restored = s.backup();
    store
        .delete(
            &caller(),
            uuid(SECOND),
            Retention::parse("1y").expect("a period"),
        )
        .expect("deleted");
    run(
        &s.config,
        &Command::KeyRevoke { id: key.clone() },
        &mut Vec::new(),
    )
    .expect("revoked");
    let (lines, done) = missing(&restored, s.request(&s.export()));
    let deletion = of(&lines, "delete");
    assert_eq!(
        (
            &deletion[0]["uuid"],
            &deletion[0]["vcon"],
            &deletion[0]["missing"]
        ),
        (&json!(SECOND), &json!("live"), &json!(true)),
        "the restore brought the vCon back: {lines:?}"
    );
    let revocation = of(&lines, "key_revoke");
    assert_eq!(
        (
            &revocation[0]["key"],
            &revocation[0]["key_state"],
            &revocation[0]["missing"]
        ),
        (&json!(key), &json!("active"), &json!(true)),
        "and the key: {lines:?}"
    );
    assert_eq!(
        (
            &counts(&lines)["deletions_undone"],
            &counts(&lines)["revocations_undone"]
        ),
        (&json!(1), &json!(1)),
        "{lines:?}"
    );
    assert!(
        matches!(done, Err(CommandError::RestoreUndid(2))),
        "two things undone: {done:?}"
    );
}

#[test]
fn an_erasure_of_a_vcon_the_restored_data_holds_deleted_is_missing_and_refused() {
    let s = setup();
    let store = s.store(&s.config);
    stored(&store, FIRST, &alice_and_bob(), false);
    store
        .delete(
            &caller(),
            uuid(FIRST),
            Retention::parse("1y").expect("a period"),
        )
        .expect("deleted");
    let restored = s.backup();
    let version = store.restore(&caller(), uuid(FIRST)).expect("restored");
    erase(&store, uuid(FIRST), version, 0);
    let mut request = s.request(&s.export());
    request.apply = true;
    let (lines, done) = missing(&restored, request);
    let e = of(&lines, "erase_party")[0];
    assert_eq!(
        (&e["vcon"], &e["missing"], &e["applied"]),
        (&json!("deleted"), &json!(true), &json!(false)),
        "a deleted vCon keeps its versions, Alice's among them, until its purge: {e}"
    );
    assert!(
        e["refused"]
            .as_str()
            .is_some_and(|why| why.contains("deleted")),
        "an erasure refuses a deleted vCon: {e}"
    );
    assert!(
        matches!(done, Err(CommandError::RestoreUndid(1))),
        "still undone: {done:?}"
    );
}

#[test]
fn a_refused_erasure_after_the_backup_is_not_run_again() {
    let s = setup();
    let store = s.store(&s.config);
    let version = stored(&store, SECOND, &alice_and_bob(), true);
    let restored = s.backup();
    store
        .erase_party(&caller(), uuid(SECOND), version, asked(1, false), LIMIT)
        .expect_err("Bob shares a dialog with Alice");
    let mut request = s.request(&s.export());
    request.apply = true;
    request.trust_index = true;
    request.erase_shared = true;
    let (lines, done) = missing(&restored, request);
    assert!(done.is_ok(), "nothing undone: {done:?} {lines:?}");
    assert!(
        of(&lines, "erase_party").is_empty(),
        "a refusal erased nothing, so there is nothing to run again: {lines:?}"
    );
    assert_eq!(counts(&lines)["erasures"], 0, "{lines:?}");
    assert_eq!(
        parties(&s, &restored, uuid(SECOND))[1]["name"],
        "Bob",
        "Bob is not erased"
    );
}

// What must be refused.

#[test]
fn apply_refuses_a_party_whose_fingerprint_is_not_the_record_s() {
    let s = setup();
    let store = s.store(&s.config);
    // The backup holds Carol at 0; after it the vCon is replaced with
    // Alice at 0, and Alice is erased.
    let carol = json!([{"tel": "+15555550102", "name": "Carol"}, {"tel": "+15555550100"}]);
    let first = stored(&store, FIRST, &carol, false);
    let restored = s.backup();
    let body = serde_json::to_vec(&json!({
        "vcon": "0.4.0",
        "uuid": FIRST,
        "created_at": "2026-10-23T12:00:00Z",
        "parties": alice_and_bob(),
        "dialog": [],
        "analysis": [],
        "attachments": []
    }))
    .expect("JSON");
    let found = inspect(&body, None, &Limits::new(LIMIT), &BTreeSet::new()).expect("a vCon");
    let second = store
        .replace(&caller(), first, &found, &body)
        .expect("replaced");
    erase(&store, uuid(FIRST), second, 0);
    let mut request = s.request(&s.export());
    request.apply = true;
    request.trust_index = true;
    let (lines, done) = missing(&restored, request);
    let e = of(&lines, "erase_party")[0];
    assert_eq!(
        (&e["fingerprint"], &e["applied"]),
        (&json!("differs"), &json!(false)),
        "not Alice, so not erased, even with --trust-index: {e}"
    );
    assert!(
        e["refused"]
            .as_str()
            .is_some_and(|why| why.contains("not the one the record's fingerprint names")),
        "and says why: {e}"
    );
    assert_eq!(
        parties(&s, &restored, uuid(FIRST))[0]["name"],
        "Carol",
        "Carol is kept"
    );
    assert!(
        matches!(done, Err(CommandError::RestoreUndid(1))),
        "still missing: {done:?}"
    );
}

/// The export at `log` with every `fingerprint` taken off, as a release
/// before fingerprints wrote it: each leaf is that of the record without
/// it, so the chain holds.
fn without_fingerprints(log: &Path, tenant: &str) -> PathBuf {
    let tenant = TenantId::parse(tenant).expect("an id");
    let text = std::fs::read_to_string(log).expect("the export");
    let old: String = text
        .lines()
        .map(|line| {
            let mut record: Value = serde_json::from_str(line).expect("JSON");
            let object = record.as_object_mut().expect("an object");
            object.remove("fingerprint");
            let mut parsed = lines::parse(line).expect("a line").remove(0);
            parsed.fingerprint = None;
            if let Some(n) = parsed.n {
                let leaf = leaf_hash(AuditLog::Tenant(tenant), n, &parsed.record());
                object.insert("leaf".to_owned(), hex(&leaf).into());
            }
            format!("{record}\n")
        })
        .collect();
    let path = log.with_extension("old.jsonl");
    std::fs::write(&path, old).expect("written");
    path
}

#[test]
fn apply_refuses_a_record_with_no_fingerprint_unless_the_index_is_trusted() {
    let s = setup();
    let (restored, log) = lost_one(&s);
    let old = without_fingerprints(&log, &s.tenant);
    let mut request = s.request(&old);
    request.apply = true;
    let (lines, done) = missing(&restored, request.clone());
    let e = of(&lines, "erase_party")[0];
    assert_eq!(
        (&e["fingerprint"], &e["applied"]),
        (&json!("none"), &json!(false)),
        "an old record is not run again by itself: {e}"
    );
    assert!(
        e["refused"]
            .as_str()
            .is_some_and(|why| why.contains("by its index alone") && why.contains("--trust-index")),
        "it says why, and what to add: {e}"
    );
    assert!(done.is_err(), "still missing: {done:?}");
    let refusals: Vec<_> = records(&s, &restored, "erase_party")
        .iter()
        .map(|r| (r["actor"].clone(), r["status"].clone(), r["target"].clone()))
        .collect();
    assert_eq!(
        refusals,
        vec![(json!("restore"), json!(409), json!(format!("{FIRST}/0")))],
        "the refusal is recorded as the store records its own"
    );
    request.trust_index = true;
    let (lines, done) = missing(&restored, request);
    assert!(
        done.is_ok(),
        "applied with --trust-index: {done:?} {lines:?}"
    );
    assert_eq!(
        parties(&s, &restored, uuid(FIRST))[0],
        json!({}),
        "party 0 erased"
    );
}

#[test]
fn a_fingerprint_made_under_a_tenant_key_rotated_after_the_backup_needs_the_index_trusted() {
    let s = setup();
    let version = stored(&s.store(&s.config), FIRST, &alice_and_bob(), false);
    let restored = s.backup();
    run(
        &s.config,
        &Command::RekeyTenant {
            id: s.tenant.clone(),
        },
        &mut Vec::new(),
    )
    .expect("rotated");
    erase(&s.store(&s.config), uuid(FIRST), version, 0);
    let mut request = s.request(&s.export());
    request.apply = true;
    let (lines, done) = missing(&restored, request.clone());
    let e = of(&lines, "erase_party")[0];
    assert_eq!(
        (&e["fingerprint"], &e["applied"]),
        (&json!("another_key"), &json!(false)),
        "the restored tenant key is not the one the fingerprint was made under: {e}"
    );
    assert!(
        e["refused"]
            .as_str()
            .is_some_and(|why| why.contains("another tenant key") && why.contains("--trust-index")),
        "it says why: {e}"
    );
    assert!(done.is_err(), "still missing: {done:?}");
    request.trust_index = true;
    let (_, done) = missing(&restored, request);
    assert!(done.is_ok(), "applied with --trust-index: {done:?}");
    assert_eq!(
        parties(&s, &restored, uuid(FIRST))[0],
        json!({}),
        "party 0 erased"
    );
}

#[test]
fn apply_keeps_the_refusals_of_an_erasure() {
    let s = setup();
    let store = s.store(&s.config);
    let first = stored(&store, FIRST, &alice_and_bob(), true);
    let restored = s.backup();
    store
        .erase_party(&caller(), uuid(FIRST), first, asked(0, true), LIMIT)
        .expect("erased, shared parts too");
    let mut request = s.request(&s.export());
    request.apply = true;
    let (lines, _) = missing(&restored, request.clone());
    let e = of(&lines, "erase_party")[0];
    assert!(
        e["refused"]
            .as_str()
            .is_some_and(|why| why.contains("--erase-shared")),
        "a shared part, refused without --erase-shared: {e}"
    );
    let held = s.store(&restored);
    held.set_hold(&caller(), uuid(FIRST), true).expect("held");
    request.erase_shared = true;
    let (lines, _) = missing(&restored, request.clone());
    let e = of(&lines, "erase_party")[0];
    assert!(
        e["refused"]
            .as_str()
            .is_some_and(|why| why.contains("legal hold")),
        "a hold: {e}"
    );
    let refusals = records(&s, &restored, "erase_party");
    assert!(
        refusals
            .iter()
            .all(|r| r["actor"] == "restore" && r["status"] == 409),
        "each refusal recorded as the actor restore: {refusals:?}"
    );
    held.set_hold(&caller(), uuid(FIRST), false)
        .expect("released");
    let (_, done) = missing(&restored, request);
    assert!(done.is_ok(), "applied once allowed and released: {done:?}");
}

#[test]
fn a_log_that_shares_no_record_with_the_restored_one_is_refused() {
    let s = setup();
    let (restored, _) = lost_one(&s);
    let other = s.dir.path().join("other.jsonl");
    std::fs::write(
        &other,
        "{\"seq\":1,\"at\":\"2026-01-01T00:00:00Z\",\"actor\":\"cli\",\"action\":\"read\",\
         \"target\":null,\"version\":null,\"status\":200,\"count\":1,\"n\":null,\"leaf\":null,\
         \"counted\":false,\"closes\":null}\n",
    )
    .expect("written");
    let (_, done) = missing(&restored, s.request(&other));
    assert!(
        matches!(done, Err(CommandError::NoSharedRecord)),
        "the wrong tenant's log, or another directory's: {done:?}"
    );
}

/// The export at `log`, each line passed through `change`, written beside
/// it as `name`; a line `change` answers None for is left out.
fn changed(log: &Path, name: &str, change: impl Fn(Value) -> Option<Value>) -> PathBuf {
    let text = std::fs::read_to_string(log).expect("the export");
    let out: String = text
        .lines()
        .filter_map(|line| change(serde_json::from_str(line).expect("JSON")))
        .map(|record| format!("{record}\n"))
        .collect();
    let path = log.with_file_name(name);
    std::fs::write(&path, out).expect("written");
    path
}

#[test]
fn an_export_whose_chain_does_not_hold_is_refused() {
    let s = setup();
    let (restored, log) = lost_one(&s);
    let erasure = records(&s, &s.config, "erase_party")[0]["seq"].clone();
    let retargeted = changed(&log, "retargeted.jsonl", |mut r| {
        if r["seq"] == erasure {
            r["target"] = json!(format!("{SECOND}/0"));
        }
        Some(r)
    });
    let purge = records(&s, &s.config, "purge")[0]["seq"].clone();
    let cut = changed(&log, "cut.jsonl", |r| (r["seq"] != purge).then_some(r));
    for (what, path) in [
        ("a record changed", retargeted),
        ("a record taken out", cut),
    ] {
        let mut request = s.request(&path);
        request.apply = true;
        request.trust_index = true;
        let (lines, done) = missing(&restored, request);
        assert!(
            matches!(&done, Err(CommandError::LogFile { why, .. }) if why.contains("hash chain")),
            "{what}: {done:?}"
        );
        assert!(lines.is_empty(), "{what}: nothing reported: {lines:?}");
    }
    assert_eq!(
        parties(&s, &restored, uuid(FIRST))[0]["name"],
        "Alice",
        "nothing erased"
    );
}

#[test]
fn a_log_that_is_not_an_export_is_refused_by_its_path() {
    let s = setup();
    let (restored, _) = lost_one(&s);
    let bad = s.dir.path().join("bad.jsonl");
    std::fs::write(&bad, "not json\n").expect("written");
    let (_, done) = missing(&restored, s.request(&bad));
    assert!(
        matches!(&done, Err(CommandError::LogFile { path, .. }) if *path == bad),
        "{done:?}"
    );
}

#[test]
fn the_command_runs_only_while_no_server_does() {
    assert_eq!(
        Command::AuditErasuresMissing(Request {
            tenant: String::new(),
            log: PathBuf::new(),
            since: None,
            apply: false,
            trust_index: false,
            erase_shared: false,
        })
        .work()
        .sharing(),
        crate::datadir::Sharing::Alone,
        "a report of a restored directory, and its erasures, made alone"
    );
}

/// The subject and the exact times an erasure took come back with a restore
/// as the party does, and go again with it.
#[test]
fn an_erasure_run_again_takes_the_subject_and_the_exact_times_too() {
    let s = setup();
    let store = s.store(&s.config);
    let first = stored(&store, FIRST, &alice_and_bob(), false);
    let everything = crate::erasure::Request {
        coarse_times: true,
        subject: true,
        ..asked(0, false)
    };
    let restored = s.backup();
    store
        .erase_party(&caller(), uuid(FIRST), first, everything, LIMIT)
        .expect("erased");
    let mut request = s.request(&s.export());
    request.apply = true;
    let (lines, done) = missing(&restored, request.clone());
    assert!(done.is_ok(), "{done:?} {lines:?}");
    let e = of(&lines, "erase_party")[0];
    assert_eq!(e["subject"], true, "{e}");
    assert_eq!(e["coarse_times"], true, "{e}");
    assert_eq!(e["applied"], true, "{e}");
    let body = s
        .store(&restored)
        .get(&caller(), uuid(FIRST))
        .expect("reads")
        .body;
    let body: Value = serde_json::from_slice(&body).expect("JSON");
    assert_eq!(body["parties"][0], json!({}), "the party is erased again");
    assert_eq!(
        body["dialog"][0]["start"], "2026-10-23T00:00:00Z",
        "and the start is cut to its day"
    );
}

/// Replaces the vCon `FIRST`, whose current version is `version`, by one of
/// an erased party, Bob and `subject`.
fn written_again(store: &Store, version: VersionId, subject: &str) -> VersionId {
    let body = serde_json::to_vec(&json!({
        "vcon": "0.4.0", "uuid": FIRST, "created_at": "2026-10-23T12:00:00Z",
        "subject": subject,
        "parties": [{}, {"tel": "+15555550101", "name": "Bob"}],
        "dialog": [], "analysis": [], "attachments": []
    }))
    .expect("JSON");
    let found = inspect(&body, None, &Limits::new(LIMIT), &BTreeSet::new()).expect("a vCon");
    store
        .replace(&caller(), version, &found, &body)
        .expect("replaced")
}

/// The subject of `FIRST` in the directory `config` names.
fn subject(s: &Setup, config: &Config) -> Value {
    let read = s.store(config).get(&caller(), uuid(FIRST)).expect("reads");
    serde_json::from_slice::<Value>(&read.body).expect("JSON")["subject"].clone()
}

/// An erasure of party 0 with the subject.
fn with_subject() -> crate::erasure::Request {
    crate::erasure::Request {
        subject: true,
        ..asked(0, false)
    }
}

/// With `--since` the command looks at erasures the backup has already. A
/// caller that wrote the vCon again after one, with a subject of its own, has
/// lost nothing, and loses nothing.
#[test]
fn a_subject_set_after_the_erasure_is_not_erased_again() {
    let s = setup();
    let store = s.store(&s.config);
    let first = stored(&store, FIRST, &alice_and_bob(), false);
    let erased = store
        .erase_party(&caller(), uuid(FIRST), first, with_subject(), LIMIT)
        .expect("erased")
        .version;
    written_again(&store, erased, "A new matter");
    let restored = s.backup();
    let mut request = s.request(&s.export());
    request.since = Some("2020-01-01T00:00:00Z".to_owned());
    request.apply = true;
    let (lines, done) = missing(&restored, request);
    assert!(done.is_ok(), "nothing is missing: {done:?} {lines:?}");
    let e = of(&lines, "erase_party")[0];
    assert_eq!(
        (&e["party"], &e["missing"], e.get("applied")),
        (&json!("erased"), &json!(false), None),
        "the erasure is in the restored data: {e}"
    );
    assert_eq!(subject(&s, &restored), "A new matter", "it is kept");
}

/// A vCon that a caller wrote after the restore may hold the old subject or a
/// new one, which no log tells: the operator has to look.
#[test]
fn a_subject_set_after_the_restore_is_erased_only_with_trust_index() {
    let s = setup();
    let store = s.store(&s.config);
    let first = stored(&store, FIRST, &alice_and_bob(), false);
    let second = erase(&store, uuid(FIRST), first, 0);
    let third = written_again(&store, second, "The old matter");
    let restored = s.backup();
    store
        .erase_party(&caller(), uuid(FIRST), third, with_subject(), LIMIT)
        .expect("erased");
    let mut request = s.request(&s.export());
    request.apply = true;
    written_again(&s.store(&restored), third, "Perhaps a new matter");
    let (lines, done) = missing(&restored, request.clone());
    assert!(done.is_err(), "it is reported: {lines:?}");
    let e = of(&lines, "erase_party")[0];
    assert_eq!(
        (&e["missing"], &e["applied"]),
        (&json!(true), &json!(false)),
        "and not run: {e}"
    );
    assert!(
        e["refused"]
            .as_str()
            .is_some_and(|why| why.contains("--trust-index")),
        "it says how to go on: {e}"
    );
    assert_eq!(subject(&s, &restored), "Perhaps a new matter", "kept");
    request.trust_index = true;
    let (lines, done) = missing(&restored, request);
    assert!(done.is_ok(), "{done:?} {lines:?}");
    assert_eq!(subject(&s, &restored), Value::Null, "the operator said so");
}

/// A backup taken after the party was erased and before its exact times
/// were made coarse holds no party to miss: the times are missed all the
/// same, and made coarse again.
#[test]
fn times_made_coarse_after_the_party_was_erased_are_not_forgotten() {
    let s = setup();
    let store = s.store(&s.config);
    let first = stored(&store, FIRST, &alice_and_bob(), false);
    let second = erase(&store, uuid(FIRST), first, 0);
    let restored = s.backup();
    let coarse = crate::erasure::Request {
        coarse_times: true,
        ..asked(0, false)
    };
    store
        .erase_party(&caller(), uuid(FIRST), second, coarse, LIMIT)
        .expect("made coarse");
    let mut request = s.request(&s.export());
    let (lines, done) = missing(&restored, request.clone());
    assert!(done.is_err(), "something is missing: {lines:?}");
    let e = of(&lines, "erase_party")[0];
    assert_eq!(
        (&e["party"], &e["missing"]),
        (&json!("erased"), &json!(true)),
        "{e}"
    );
    request.apply = true;
    let (lines, done) = missing(&restored, request.clone());
    assert!(done.is_ok(), "{done:?} {lines:?}");
    let (lines, done) = missing(&restored, request);
    assert!(done.is_ok(), "nothing is left: {lines:?}");
}
