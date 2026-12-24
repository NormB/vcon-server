// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The checkpoint job's tick over every log of a local server, and the
//! check of each tenant's log against the newest server checkpoint.

use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;
use time::macros::datetime;

use super::checkpoint::{StartCheck, TickReport};
use super::tests::{Fixture, fixture};
use super::trace::{self, Event, traced};
use super::{Actor, TenantError};
use crate::audit::chain::{self, Log};
use crate::audit::checkpoint::verify_signature;
use crate::audit::server::{self, LogKey, ServerPayload, Standing};
use crate::audit::{Action, Entry, NO_ANSWER, local_tree};
use crate::ids::TenantId;

const CLOSE_AFTER: Duration = Duration::from_secs(120);

/// A new tenant; its making is a record in the admin log.
fn made(f: &Fixture, name: &str) -> TenantId {
    let id = f.tenants.create(Actor::Cli, name, None).expect("made");
    trace::tenant(id, name);
    trace::emit(Event::Admin);
    id
}

/// One record in the tenant's log.
fn record(f: &Fixture, id: TenantId) {
    f.tenants
        .store(id)
        .expect("opens")
        .log(&Entry {
            actor: Actor::Cli,
            action: Action::Retention,
            target: None,
            version: None,
            status: NO_ANSWER,
        })
        .expect("recorded");
    trace::emit(Event::Append(id));
}

/// Tenant `id`'s catalog put back from `old`, the copy taken when
/// [`trace::copied`] was told last; the process has stopped.
fn restore_tenant(dir: &Path, id: TenantId, old: &[(std::ffi::OsString, Vec<u8>)]) {
    put_back(dir, old);
    trace::emit(Event::RestoreTenant(id));
}

/// The process stops, and server.sqlite is put back to its state before
/// the server checkpoint numbered `n` and those after it.
fn restore_server(f: &mut Fixture, n: u64) {
    trace::emit(Event::Stop);
    f.conn()
        .execute(
            "DELETE FROM server_checkpoint WHERE n >= ?1",
            [i64::try_from(n).expect("an n SQLite holds")],
        )
        .expect("put back");
    trace::emit(Event::RestoreServer { scps: n - 1 });
    f.restart();
}

fn tick(f: &Fixture) -> TickReport {
    f.tenants.checkpoint_tick(
        CLOSE_AFTER,
        crate::audit::checkpoint::SignatureScheme::Ed25519,
        None,
        &|| false,
    )
}

fn tick_to(f: &Fixture, anchor: &Path) -> TickReport {
    f.tenants.checkpoint_tick(
        CLOSE_AFTER,
        crate::audit::checkpoint::SignatureScheme::Ed25519,
        Some(anchor),
        &|| false,
    )
}

/// The server checkpoints in server.sqlite, by n.
fn servers(conn: &Connection) -> Vec<server::StoredServer> {
    let mut rows = conn
        .prepare(
            "SELECT n, payload, signature, key_id, at, covered FROM server_checkpoint ORDER BY n",
        )
        .expect("prepare");
    rows.query_map([], |r| {
        Ok(server::StoredServer {
            n: r.get::<_, i64>(0)?.try_into().expect("n"),
            payload: r.get(1)?,
            signature: r.get(2)?,
            key_id: r.get::<_, Vec<u8>>(3)?.try_into().expect("16 bytes"),
            at: r.get(4)?,
            covered: server::covered_from(&r.get::<_, Vec<u8>>(5)?).expect("whole entries"),
        })
    })
    .expect("query")
    .collect::<Result<_, _>>()
    .expect("rows")
}

fn payload(stored: &server::StoredServer) -> ServerPayload {
    ServerPayload::from_bytes(&stored.payload).expect("parses")
}

/// The tenant's newest checkpoint: n and the hash of its payload.
fn newest(f: &Fixture, id: TenantId) -> Option<(u64, chain::Hash)> {
    let store = f.tenants.store(id).expect("opens");
    let conn = store.conn_for_test();
    local_tree::checkpoints(&conn, 0)
        .expect("read")
        .last()
        .map(|c| (c.n, chain::sha256(&c.payload)))
}

/// The files of the tenant's catalog (the file, its WAL and shared
/// memory), by name.
fn copy_catalog(dir: &Path) -> Vec<(std::ffi::OsString, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).expect("list") {
        let entry = entry.expect("entry");
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("catalog.sqlite") {
            files.push((name, std::fs::read(entry.path()).expect("read")));
        }
    }
    assert!(
        !files.is_empty(),
        "the catalog's files are in {}",
        dir.display()
    );
    files
}

/// Puts back the catalog files `copy_catalog` took, and removes the ones
/// made after it.
fn put_back(dir: &Path, files: &[(std::ffi::OsString, Vec<u8>)]) {
    for entry in std::fs::read_dir(dir).expect("list") {
        let entry = entry.expect("entry");
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("catalog.sqlite")
        {
            std::fs::remove_file(entry.path()).expect("removed");
        }
    }
    for (name, bytes) in files {
        std::fs::write(dir.join(name), bytes).expect("put back");
    }
}

fn covered_of(stored: &server::StoredServer, log: Log) -> Option<server::Covered> {
    stored
        .covered
        .iter()
        .find(|c| c.log == LogKey::from(log))
        .copied()
}

// Success.

#[test]
fn a_tick_checkpoints_a_tenant_and_the_admin_log_and_covers_both() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let report = tick(&f);
    assert_eq!(report.failed, 0, "nothing failed: {report:?}");
    assert_eq!(
        report.made, 2,
        "the tenant's log and the admin log: {report:?}"
    );
    let stored = servers(&f.conn());
    assert_eq!(stored.len(), 1, "one server checkpoint");
    assert_eq!(
        covered_of(&stored[0], Log::Tenant(id)).map(|c| (c.n, c.hash)),
        newest(&f, id),
        "the tenant's newest checkpoint is covered"
    );
    assert!(
        covered_of(&stored[0], Log::Admin).is_some(),
        "the admin log is covered"
    );
}

#[test]
fn the_report_holds_the_stored_checkpoints_line() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let report = tick(&f);
    let stored = servers(&f.conn());
    assert_eq!(
        report.line,
        Some(payload(&stored[0]).line()),
        "the line printed"
    );
    assert!(
        report
            .line
            .as_deref()
            .is_some_and(|l| l.starts_with("audit_checkpoint n=1 root=")),
        "the line's form: {:?}",
        report.line
    );
}

#[test]
fn the_server_checkpoint_is_signed_by_the_admin_logs_key() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    let stored = servers(&f.conn());
    let keys = local_tree::keys(&f.conn()).expect("keys");
    let key = keys
        .iter()
        .find(|k| k.key_id == stored[0].key_id)
        .expect("the admin log has the key that signed");
    assert!(
        verify_signature(1, &key.public, &stored[0].payload, &stored[0].signature),
        "the signature verifies with the admin log's published key"
    );
}

#[test]
fn a_tick_after_new_records_names_the_server_checkpoint_before() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    record(&f, id);
    let report = tick(&f);
    assert!(
        report.line.is_some(),
        "a second server checkpoint: {report:?}"
    );
    let stored = servers(&f.conn());
    assert_eq!(stored.len(), 2, "two");
    let (one, two) = (payload(&stored[0]), payload(&stored[1]));
    assert_eq!(
        (two.n, two.prev),
        (2, one.hash()),
        "the second names the first"
    );
    assert_eq!(two.deployment, one.deployment, "one deployment");
}

#[test]
fn the_anchor_file_gets_the_line() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let anchor = f.dir.path().join("anchor.log");
    let report = tick_to(&f, &anchor);
    let text = std::fs::read_to_string(&anchor).expect("the anchor file");
    assert_eq!(
        Some(text),
        report.line.map(|l| format!("{l}\n")),
        "one line, the server checkpoint's"
    );
}

#[test]
fn the_anchor_file_keeps_each_line_in_order() {
    traced(
        "the_anchor_file_keeps_each_line_in_order",
        the_anchor_file_keeps_each_line_in_order_body,
    );
}

fn the_anchor_file_keeps_each_line_in_order_body() {
    let f = fixture();
    let id = made(&f, "acme");
    let anchor = f.dir.path().join("anchor.log");
    record(&f, id);
    let one = tick_to(&f, &anchor).line.expect("first");
    record(&f, id);
    let two = tick_to(&f, &anchor).line.expect("second");
    assert_eq!(
        std::fs::read_to_string(&anchor).expect("read"),
        format!("{one}\n{two}\n"),
        "appended"
    );
}

#[test]
fn every_tenant_with_records_is_covered() {
    let f = fixture();
    let ids: Vec<TenantId> = ["a1", "b2", "c3"].iter().map(|n| made(&f, n)).collect();
    for id in &ids {
        record(&f, *id);
    }
    tick(&f);
    let stored = servers(&f.conn());
    for id in ids {
        assert!(
            covered_of(&stored[0], Log::Tenant(id)).is_some(),
            "{id} covered"
        );
    }
    assert_eq!(
        payload(&stored[0]).logs,
        4,
        "three tenants and the admin log"
    );
}

#[test]
fn a_log_that_did_not_change_is_covered_by_its_newest_checkpoint() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    record(&f, a);
    record(&f, b);
    tick(&f);
    record(&f, a);
    tick(&f);
    let stored = servers(&f.conn());
    assert_eq!(
        covered_of(&stored[1], Log::Tenant(b)),
        covered_of(&stored[0], Log::Tenant(b)),
        "beta's entry is its same newest checkpoint"
    );
    assert_eq!(
        covered_of(&stored[1], Log::Tenant(a)).map(|c| (c.n, c.hash)),
        newest(&f, a),
        "acme's newest"
    );
}

#[test]
fn every_tenant_is_whole_after_a_tick() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        Vec::new(),
        "nothing named"
    );
}

#[test]
fn a_tenant_made_after_the_server_checkpoint_is_whole() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    let late = made(&f, "late");
    record(&f, late);
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        Vec::new(),
        "not covered yet"
    );
}

#[test]
fn a_tick_closes_a_due_count() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    f.tenants
        .store(id)
        .expect("opens")
        .count(&Entry {
            actor: Actor::Cli,
            action: Action::Retention,
            target: None,
            version: None,
            status: 403,
        })
        .expect("counted");
    f.clock.set(datetime!(2026-10-23 12:10 UTC));
    tick(&f);
    let store = f.tenants.store(id).expect("opens");
    let closes: i64 = store
        .conn_for_test()
        .query_row(
            "SELECT count(*) FROM audit WHERE action = 'count_closed'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(
        closes, 1,
        "the count's minute ended more than close_after ago"
    );
}

#[test]
fn the_deployment_is_made_once() {
    let mut f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    f.restart();
    record(&f, id);
    tick(&f);
    let stored = servers(&f.conn());
    assert_eq!(
        payload(&stored[0]).deployment,
        payload(&stored[1]).deployment,
        "the same id after a restart"
    );
    let rows: i64 = f.count("SELECT count(*) FROM audit_deployment");
    assert_eq!(rows, 1, "one row");
}

// Failure.

#[test]
fn a_tenant_put_back_from_an_older_copy_is_behind() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    // The catalog and its WAL together are the older copy: the file alone
    // would be read through the newer WAL left beside it.
    let dir = f.tenants_dir().join(id.to_string());
    f.tenants.forget_store(id);
    let old = copy_catalog(&dir);
    record(&f, id);
    tick(&f);
    f.tenants.forget_store(id);
    put_back(&dir, &old);
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        vec![(id, Standing::Behind)],
        "the older copy is named"
    );
}

#[test]
fn a_tenant_whose_checkpoints_are_gone_is_behind() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    f.tenants
        .store(id)
        .expect("opens")
        .conn_for_test()
        .execute_batch("DELETE FROM audit_checkpoint")
        .expect("deleted");
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        vec![(id, Standing::Behind)],
        "named"
    );
}

#[test]
fn a_tenant_with_another_checkpoint_at_the_same_place_differs() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    let store = f.tenants.store(id).expect("opens");
    store
        .conn_for_test()
        // `||` makes text of a blob: cast back, as a payload is a blob.
        .execute_batch("UPDATE audit_checkpoint SET payload = CAST(payload || x'00' AS BLOB)")
        .expect("changed");
    let held = covered_of(&servers(&f.conn())[0], Log::Tenant(id)).expect("covered");
    let mine = store.newest_checkpoint().expect("read").expect("one");
    assert_eq!(mine.0, held.n, "the same place");
    assert_ne!(mine.1, held.hash, "the store reads the changed payload");
    drop(store);
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        vec![(id, Standing::Differs)],
        "named"
    );
}

#[test]
fn only_the_changed_tenant_is_named() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    record(&f, a);
    record(&f, b);
    tick(&f);
    f.tenants
        .store(b)
        .expect("opens")
        .conn_for_test()
        .execute_batch("DELETE FROM audit_checkpoint")
        .expect("deleted");
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        vec![(b, Standing::Behind)],
        "beta only"
    );
}

#[test]
fn a_failed_commit_of_the_server_checkpoint_prints_and_anchors_nothing() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let anchor = f.dir.path().join("anchor.log");
    // The admin log's checkpoint is the registry's first commit of the
    // tick after the deployment's; the server checkpoint's is the next.
    tick_to(&f, &anchor);
    record(&f, id);
    f.tenants
        .fail_registry_commit(1, crate::backend::CommitError::RolledBack);
    let report = tick_to(&f, &anchor);
    assert_eq!(report.line, None, "no line: {report:?}");
    assert!(report.failed >= 1, "counted: {report:?}");
    assert_eq!(
        std::fs::read_to_string(&anchor)
            .expect("read")
            .lines()
            .count(),
        1,
        "only the first tick's line"
    );
}

#[test]
fn a_tenant_that_does_not_open_keeps_its_entry_and_is_counted() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    record(&f, a);
    record(&f, b);
    tick(&f);
    let before = covered_of(&servers(&f.conn())[0], Log::Tenant(b));
    // Forgotten, not closing: the broken file is what fails the open.
    f.tenants.forget_store(b);
    let path = f.tenants_dir().join(b.to_string()).join("catalog.sqlite");
    std::fs::write(&path, b"not a catalog").expect("broken");
    record(&f, a);
    let report = tick(&f);
    assert_eq!(report.failed, 1, "beta counted: {report:?}");
    let stored = servers(&f.conn());
    assert_eq!(
        covered_of(&stored[1], Log::Tenant(b)),
        before,
        "the server checkpoint keeps what it held of beta"
    );
}

#[test]
fn an_anchor_file_that_cannot_be_written_leaves_the_checkpoint() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let anchor = f.dir.path().join("no-such-dir").join("anchor.log");
    let report = tick_to(&f, &anchor);
    assert!(report.line.is_some(), "the checkpoint stands: {report:?}");
    assert_eq!(servers(&f.conn()).len(), 1, "stored");
    assert!(!anchor.exists(), "no file");
}

#[test]
fn a_stopping_server_checkpoints_no_tenant() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let report = f.tenants.checkpoint_tick(
        CLOSE_AFTER,
        crate::audit::checkpoint::SignatureScheme::Ed25519,
        None,
        &|| true,
    );
    assert_eq!(report, TickReport::default(), "nothing done");
    assert_eq!(newest(&f, id), None, "no checkpoint");
    assert!(servers(&f.conn()).is_empty(), "no server checkpoint");
}

#[test]
fn a_changed_server_checkpoint_payload_does_not_verify() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    let stored = servers(&f.conn());
    let key = &local_tree::keys(&f.conn()).expect("keys")[0];
    let mut bytes = stored[0].payload.clone();
    bytes[40] ^= 1;
    assert!(
        !verify_signature(1, &key.public, &bytes, &stored[0].signature),
        "the signature covers the payload"
    );
}

#[test]
fn an_inclusion_proof_shows_each_log_in_the_server_root() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    record(&f, a);
    record(&f, b);
    tick(&f);
    let stored = &servers(&f.conn())[0];
    let leaves: Vec<chain::Hash> = stored.covered.iter().map(server::Covered::leaf).collect();
    let root = payload(stored).root;
    for (m, leaf) in leaves.iter().enumerate() {
        let proof = server::inclusion_proof(&leaves, m).expect("a leaf");
        assert!(
            server::verify_inclusion(leaf, m as u64, leaves.len() as u64, &proof, &root),
            "log {m}"
        );
    }
    let mut other = leaves[0];
    other[0] ^= 1;
    let proof = server::inclusion_proof(&leaves, 0).expect("a leaf");
    assert!(
        !server::verify_inclusion(&other, 0, leaves.len() as u64, &proof, &root),
        "a changed entry is not in the root"
    );
}

// Edge.

#[test]
fn a_server_with_no_records_makes_no_server_checkpoint() {
    let f = fixture();
    let report = tick(&f);
    assert_eq!(report.line, None, "nothing to cover: {report:?}");
    assert!(servers(&f.conn()).is_empty(), "none stored");
}

#[test]
fn a_second_tick_with_nothing_new_makes_nothing() {
    traced(
        "a_second_tick_with_nothing_new_makes_nothing",
        a_second_tick_with_nothing_new_makes_nothing_body,
    );
}

fn a_second_tick_with_nothing_new_makes_nothing_body() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    let report = tick(&f);
    assert_eq!(
        (report.made, report.line.clone()),
        (0, None),
        "idle: {report:?}"
    );
    assert_eq!(servers(&f.conn()).len(), 1, "still one");
}

#[test]
fn a_tenant_with_an_empty_log_is_not_covered() {
    let f = fixture();
    let (a, empty) = (made(&f, "acme"), made(&f, "empty"));
    record(&f, a);
    f.tenants
        .store(empty)
        .expect("opens")
        .conn_for_test()
        .execute_batch("DELETE FROM audit")
        .expect("emptied");
    tick(&f);
    assert_eq!(
        covered_of(&servers(&f.conn())[0], Log::Tenant(empty)),
        None,
        "an empty log has no checkpoint to cover"
    );
}

#[test]
fn a_restart_keeps_the_server_checkpoints() {
    let mut f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    f.restart();
    assert_eq!(servers(&f.conn()).len(), 1, "synced with its commit");
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        Vec::new(),
        "whole"
    );
}

#[test]
fn a_removed_tenant_is_left_out_of_the_next_server_checkpoint() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    record(&f, a);
    record(&f, b);
    tick(&f);
    f.tenants
        .remove(Actor::Cli, b, super::Removal::Force)
        .expect("removed");
    tick(&f);
    let stored = servers(&f.conn());
    assert_eq!(
        stored.len(),
        2,
        "the removal is an admin record, so a new one"
    );
    assert_eq!(covered_of(&stored[1], Log::Tenant(b)), None, "beta gone");
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        Vec::new(),
        "nothing named"
    );
}

#[test]
fn the_server_checkpoint_numbers_rise_by_one() {
    let f = fixture();
    let id = made(&f, "acme");
    for _ in 0..3 {
        record(&f, id);
        tick(&f);
    }
    let numbers: Vec<u64> = servers(&f.conn()).iter().map(|s| s.n).collect();
    assert_eq!(numbers, vec![1, 2, 3], "one more each");
}

#[test]
fn a_tenant_ahead_of_the_server_checkpoint_is_whole() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    record(&f, id);
    f.tenants
        .store(id)
        .expect("opens")
        .checkpoint(&crate::audit::tree::Job {
            deployment: [0; 16],
            close_after: CLOSE_AFTER,
            close_limit: crate::audit::tree::CLOSE_LIMIT,
            open_from: 0,
            scheme: crate::audit::checkpoint::SignatureScheme::Ed25519,
        })
        .expect("a checkpoint the server checkpoint has not seen");
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        Vec::new(),
        "ahead is whole"
    );
}

// The start's refusal of a tenant put back from an older copy (design
// A12: that tenant is refused, the rest serves), and its anchor check.

/// Puts tenant `id`'s catalog back from the copy taken before a later
/// record and tick: its log is then behind the newest server checkpoint.
fn roll_back(f: &Fixture, id: TenantId) {
    let dir = f.tenants_dir().join(id.to_string());
    record(f, id);
    tick(f);
    f.tenants.forget_store(id);
    let old = copy_catalog(&dir);
    trace::copied(id);
    record(f, id);
    tick(f);
    f.tenants.forget_store(id);
    trace::emit(Event::Stop);
    restore_tenant(&dir, id, &old);
}

#[test]
fn a_tenant_behind_the_server_checkpoint_is_refused() {
    traced(
        "a_tenant_behind_the_server_checkpoint_is_refused",
        a_tenant_behind_the_server_checkpoint_is_refused_body,
    );
}

fn a_tenant_behind_the_server_checkpoint_is_refused_body() {
    let f = fixture();
    let id = made(&f, "acme");
    roll_back(&f, id);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        vec![(id, Standing::Behind)],
        "the start names it"
    );
    assert_eq!(
        f.tenants.store(id).err(),
        Some(TenantError::RolledBack),
        "its requests are refused"
    );
}

#[test]
fn the_other_tenants_still_serve_beside_a_refused_one() {
    traced(
        "the_other_tenants_still_serve_beside_a_refused_one",
        the_other_tenants_still_serve_beside_a_refused_one_body,
    );
}

fn the_other_tenants_still_serve_beside_a_refused_one_body() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    record(&f, b);
    roll_back(&f, a);
    f.tenants.refuse_rolled_back().expect("read");
    assert!(f.tenants.store(b).is_ok(), "beta serves");
    assert_eq!(
        f.tenants.store(a).err(),
        Some(TenantError::RolledBack),
        "acme refused"
    );
}

#[test]
fn a_whole_server_refuses_no_tenant() {
    traced(
        "a_whole_server_refuses_no_tenant",
        a_whole_server_refuses_no_tenant_body,
    );
}

fn a_whole_server_refuses_no_tenant_body() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    trace::emit(Event::Stop);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        Vec::new(),
        "nothing"
    );
    assert!(f.tenants.store(id).is_ok(), "serves");
}

#[test]
fn a_tenant_with_another_checkpoint_at_its_place_is_refused() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    f.tenants
        .store(id)
        .expect("opens")
        .conn_for_test()
        .execute_batch("UPDATE audit_checkpoint SET payload = CAST(payload || x'00' AS BLOB)")
        .expect("changed");
    f.tenants.forget_store(id);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        vec![(id, Standing::Differs)],
        "named"
    );
    assert_eq!(
        f.tenants.store(id).err(),
        Some(TenantError::RolledBack),
        "refused"
    );
}

#[test]
fn a_refused_tenant_is_still_named_by_the_standing_check() {
    let f = fixture();
    let id = made(&f, "acme");
    roll_back(&f, id);
    f.tenants.refuse_rolled_back().expect("read");
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        vec![(id, Standing::Behind)],
        "check still names it after the refusal"
    );
}

#[test]
fn a_refused_tenant_keeps_its_entry_in_the_next_server_checkpoint() {
    traced(
        "a_refused_tenant_keeps_its_entry_in_the_next_server_checkpoint",
        a_refused_tenant_keeps_its_entry_in_the_next_server_checkpoint_body,
    );
}

fn a_refused_tenant_keeps_its_entry_in_the_next_server_checkpoint_body() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    roll_back(&f, a);
    f.tenants.refuse_rolled_back().expect("read");
    let held = covered_of(servers(&f.conn()).last().expect("one"), Log::Tenant(a));
    assert!(held.is_some(), "covered before");
    record(&f, b);
    let report = tick(&f);
    assert_eq!(
        report.failed, 1,
        "the refused log is not checkpointed: {report:?}"
    );
    assert_eq!(
        covered_of(servers(&f.conn()).last().expect("one"), Log::Tenant(a)),
        held,
        "the older copy's checkpoint is never covered over the newer one"
    );
}

#[test]
fn a_refused_tenant_stays_refused_on_a_second_start_check() {
    let f = fixture();
    let id = made(&f, "acme");
    roll_back(&f, id);
    f.tenants.refuse_rolled_back().expect("read");
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read again"),
        vec![(id, Standing::Behind)],
        "named again"
    );
    assert_eq!(
        f.tenants.store(id).err(),
        Some(TenantError::RolledBack),
        "refused"
    );
}

#[test]
fn a_server_with_no_server_checkpoint_refuses_no_tenant() {
    traced(
        "a_server_with_no_server_checkpoint_refuses_no_tenant",
        a_server_with_no_server_checkpoint_refuses_no_tenant_body,
    );
}

fn a_server_with_no_server_checkpoint_refuses_no_tenant_body() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    trace::emit(Event::Stop);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        Vec::new(),
        "nothing to compare"
    );
    assert!(f.tenants.store(id).is_ok(), "serves");
}

#[test]
fn an_anchor_file_that_does_not_exist_is_whole() {
    let f = fixture();
    let anchor = f.dir.path().join("anchor.log");
    assert_eq!(
        f.tenants.anchor_standing(&anchor),
        Ok(Standing::Whole),
        "a first start"
    );
}

#[test]
fn an_anchor_file_written_by_the_tick_is_whole() {
    traced(
        "an_anchor_file_written_by_the_tick_is_whole",
        an_anchor_file_written_by_the_tick_is_whole_body,
    );
}

fn an_anchor_file_written_by_the_tick_is_whole_body() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let anchor = f.dir.path().join("anchor.log");
    tick_to(&f, &anchor);
    record(&f, id);
    tick_to(&f, &anchor);
    assert_eq!(
        f.tenants.anchor_standing(&anchor),
        Ok(Standing::Whole),
        "in step"
    );
}

#[test]
fn server_sqlite_put_back_behind_its_anchor_file_is_behind() {
    traced(
        "server_sqlite_put_back_behind_its_anchor_file_is_behind",
        server_sqlite_put_back_behind_its_anchor_file_is_behind_body,
    );
}

fn server_sqlite_put_back_behind_its_anchor_file_is_behind_body() {
    let mut f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let anchor = f.dir.path().join("anchor.log");
    tick_to(&f, &anchor);
    record(&f, id);
    tick_to(&f, &anchor);
    // server.sqlite as it was before the second tick, the anchor file not.
    restore_server(&mut f, 2);
    assert_eq!(
        f.tenants.anchor_standing(&anchor),
        Ok(Standing::Behind),
        "refused start"
    );
}

#[test]
fn an_anchor_file_that_cannot_be_read_is_an_error() {
    let f = fixture();
    // A directory where the file should be.
    let anchor = f.dir.path().to_path_buf();
    assert_eq!(
        f.tenants.anchor_standing(&anchor),
        Err(TenantError::Io),
        "not whole"
    );
}

// The start's whole check: the anchor file first, then each tenant.

#[test]
fn a_whole_start_refuses_nothing() {
    traced(
        "a_whole_start_refuses_nothing",
        a_whole_start_refuses_nothing_body,
    );
}

fn a_whole_start_refuses_nothing_body() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let anchor = f.dir.path().join("anchor.log");
    tick_to(&f, &anchor);
    trace::emit(Event::Stop);
    assert_eq!(
        f.tenants.audit_start(Some(&anchor)),
        Ok(StartCheck::Refused(0)),
        "whole, with an anchor file"
    );
    assert!(f.tenants.store(id).is_ok(), "serves");
}

#[test]
fn a_start_without_an_anchor_refuses_a_rolled_back_tenant() {
    traced(
        "a_start_without_an_anchor_refuses_a_rolled_back_tenant",
        a_start_without_an_anchor_refuses_a_rolled_back_tenant_body,
    );
}

fn a_start_without_an_anchor_refuses_a_rolled_back_tenant_body() {
    let f = fixture();
    let id = made(&f, "acme");
    roll_back(&f, id);
    assert_eq!(
        f.tenants.audit_start(None),
        Ok(StartCheck::Refused(1)),
        "one tenant refused"
    );
    assert_eq!(
        f.tenants.store(id).err(),
        Some(TenantError::RolledBack),
        "its requests are refused"
    );
}

#[test]
fn a_start_with_a_whole_anchor_still_refuses_a_rolled_back_tenant() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    record(&f, b);
    roll_back(&f, a);
    // The anchor file holds the newest server checkpoint's line.
    let anchor = f.dir.path().join("anchor.log");
    let line = payload(servers(&f.conn()).last().expect("one")).line();
    std::fs::write(&anchor, format!("{line}\n")).expect("written");
    assert_eq!(
        f.tenants.audit_start(Some(&anchor)),
        Ok(StartCheck::Refused(1)),
        "acme only"
    );
    assert!(f.tenants.store(b).is_ok(), "beta serves");
}

#[test]
fn a_start_with_a_missing_anchor_file_checks_the_tenants() {
    let f = fixture();
    let id = made(&f, "acme");
    roll_back(&f, id);
    let anchor = f.dir.path().join("not-yet.log");
    assert_eq!(
        f.tenants.audit_start(Some(&anchor)),
        Ok(StartCheck::Refused(1)),
        "a first start with an anchor configured"
    );
}

#[test]
fn a_start_behind_its_anchor_file_is_refused_whole() {
    traced(
        "a_start_behind_its_anchor_file_is_refused_whole",
        a_start_behind_its_anchor_file_is_refused_whole_body,
    );
}

fn a_start_behind_its_anchor_file_is_refused_whole_body() {
    let mut f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let anchor = f.dir.path().join("anchor.log");
    tick_to(&f, &anchor);
    record(&f, id);
    tick_to(&f, &anchor);
    restore_server(&mut f, 2);
    assert_eq!(
        f.tenants.audit_start(Some(&anchor)),
        Ok(StartCheck::Anchor(Standing::Behind)),
        "the start is refused"
    );
}

#[test]
fn a_start_whose_anchor_line_differs_is_refused_whole() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let anchor = f.dir.path().join("anchor.log");
    tick_to(&f, &anchor);
    std::fs::write(&anchor, "not a line the server writes\n").expect("written");
    assert_eq!(
        f.tenants.audit_start(Some(&anchor)),
        Ok(StartCheck::Anchor(Standing::Differs)),
        "the start is refused"
    );
}

#[test]
fn a_start_refused_by_its_anchor_refuses_no_tenant_itself() {
    let f = fixture();
    let id = made(&f, "acme");
    roll_back(&f, id);
    let anchor = f.dir.path().join("anchor.log");
    std::fs::write(&anchor, "not a line the server writes\n").expect("written");
    assert_eq!(
        f.tenants.audit_start(Some(&anchor)),
        Ok(StartCheck::Anchor(Standing::Differs)),
        "the anchor is read first"
    );
    // The tenants are not checked: the server does not start.
    assert_ne!(
        f.tenants.store(id).err(),
        Some(TenantError::RolledBack),
        "no tenant was put in the refused set"
    );
}

#[test]
fn a_start_whose_anchor_cannot_be_read_is_an_error() {
    let f = fixture();
    let anchor = f.dir.path().to_path_buf();
    assert_eq!(
        f.tenants.audit_start(Some(&anchor)),
        Err(TenantError::Io),
        "a directory where the file should be"
    );
}

#[test]
fn two_rolled_back_tenants_are_counted() {
    traced(
        "two_rolled_back_tenants_are_counted",
        two_rolled_back_tenants_are_counted_body,
    );
}

fn two_rolled_back_tenants_are_counted_body() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    // Both put back from copies taken before the last tick; one tick
    // between two roll_back calls would cover the first one again.
    let dirs = [a, b].map(|id| f.tenants_dir().join(id.to_string()));
    record(&f, a);
    record(&f, b);
    tick(&f);
    f.tenants.forget_store(a);
    f.tenants.forget_store(b);
    let old = dirs.each_ref().map(|dir| copy_catalog(dir));
    trace::copied(a);
    trace::copied(b);
    record(&f, a);
    record(&f, b);
    tick(&f);
    f.tenants.forget_store(a);
    f.tenants.forget_store(b);
    trace::emit(Event::Stop);
    restore_tenant(&dirs[0], a, &old[0]);
    restore_tenant(&dirs[1], b, &old[1]);
    assert_eq!(
        f.tenants.audit_start(None),
        Ok(StartCheck::Refused(2)),
        "both"
    );
}

// An anchor line cut by a crash or a failed write (TLA+ finding 1): the
// next line is written after the last whole one, never onto the cut one.

/// Ticks one line into a new anchor file, appends `cut` to it as a crash
/// part way through a line leaves it, ticks again and answers the file's
/// text with the two ticks' lines.
fn torn(cut: &str) -> (Fixture, std::path::PathBuf, String, String, String) {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    let anchor = f.dir.path().join("anchor.log");
    let first = tick_to(&f, &anchor).line.expect("the first line");
    let mut text = std::fs::read_to_string(&anchor).expect("read");
    text.push_str(cut);
    std::fs::write(&anchor, &text).expect("cut");
    record(&f, id);
    let second = tick_to(&f, &anchor).line.expect("the second line");
    let after = std::fs::read_to_string(&anchor).expect("read");
    (f, anchor, after, first, second)
}

#[test]
fn a_line_cut_inside_its_n_is_dropped_before_the_next_line() {
    for cut in [
        "audit_checkpoint n",
        "audit_checkpoint n=",
        "audit_checkpoint n=2",
    ] {
        let (f, anchor, after, first, second) = torn(cut);
        assert_eq!(
            after,
            format!("{first}\n{second}\n"),
            "the cut {cut:?} is gone and the new line stands alone"
        );
        assert_eq!(
            f.tenants.anchor_standing(&anchor),
            Ok(Standing::Whole),
            "a start after the cut {cut:?} is not refused"
        );
    }
}

#[test]
fn a_line_cut_inside_its_prefix_is_dropped_before_the_next_line() {
    for cut in ["a", "audit_chec", "audit_checkpoint"] {
        let (f, anchor, after, first, second) = torn(cut);
        assert_eq!(
            after,
            format!("{first}\n{second}\n"),
            "the cut {cut:?} is gone and the new line stands alone"
        );
        assert_eq!(
            f.tenants.anchor_standing(&anchor),
            Ok(Standing::Whole),
            "a start after the cut {cut:?} is not refused"
        );
    }
}

#[test]
fn a_line_cut_after_its_number_is_dropped_before_the_next_line() {
    // Read as one line with the next, the cut one's n would be the newest
    // and an older server.sqlite would read as ahead of it.
    for cut in ["audit_checkpoint n=1 ", "audit_checkpoint n=1 root=0a"] {
        let (f, anchor, after, first, second) = torn(cut);
        assert_eq!(
            after,
            format!("{first}\n{second}\n"),
            "the cut {cut:?} is gone and the new line stands alone"
        );
        assert_eq!(
            after.lines().last(),
            Some(second.as_str()),
            "the newest line is the second tick's"
        );
        assert_eq!(
            f.tenants.anchor_standing(&anchor),
            Ok(Standing::Whole),
            "a start after the cut {cut:?} is not refused"
        );
    }
}

#[test]
fn server_sqlite_put_back_after_a_cut_line_is_still_behind() {
    // The model's example: line 1 cut after its number, line 2 written
    // after it; server.sqlite put back to before tick 2 is behind.
    let (mut f, anchor, _, _, _) = torn("audit_checkpoint n=1 ");
    f.conn()
        .execute_batch("DELETE FROM server_checkpoint WHERE n = 2")
        .expect("put back");
    f.restart();
    assert_eq!(
        f.tenants.anchor_standing(&anchor),
        Ok(Standing::Behind),
        "the start is refused"
    );
}

#[test]
fn an_anchor_file_of_only_a_cut_line_holds_only_the_new_line() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("anchor.log");
    std::fs::write(&path, "audit_checkpoint n=7 ro").expect("cut");
    super::checkpoint::append_line(&path, "next").expect("appended");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "next\n",
        "the cut line had no whole line before it"
    );
}

#[test]
fn an_empty_anchor_file_gets_the_line() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("anchor.log");
    std::fs::write(&path, "").expect("empty");
    super::checkpoint::append_line(&path, "one").expect("appended");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "one\n",
        "the line alone"
    );
}

#[test]
fn whole_lines_are_kept_as_they_are() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("anchor.log");
    std::fs::write(&path, "one\ntwo\n").expect("whole");
    super::checkpoint::append_line(&path, "three").expect("appended");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "one\ntwo\nthree\n",
        "nothing whole is cut"
    );
}

#[test]
fn a_cut_line_longer_than_one_read_back_is_dropped() {
    // The file is read back from its end in blocks: a cut line, or a run
    // of whole lines, longer than one block still finds the last newline.
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("anchor.log");
    let whole = "w".repeat(9_000);
    let cut = "c".repeat(10_000);
    std::fs::write(&path, format!("{whole}\n{cut}")).expect("cut");
    super::checkpoint::append_line(&path, "next").expect("appended");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        format!("{whole}\nnext\n"),
        "cut back to the newline 10,000 bytes from the end"
    );
}

#[test]
fn a_long_cut_line_with_no_newline_at_all_is_dropped() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("anchor.log");
    std::fs::write(&path, "c".repeat(20_000)).expect("cut");
    super::checkpoint::append_line(&path, "next").expect("appended");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "next\n",
        "nothing whole was there"
    );
}

// A tenant the start cannot read (TLA+ finding 2): refused as unchecked
// until an open reads it, never served unchecked.

/// Makes tenant `id`'s catalog unreadable, its Store forgotten; answers
/// the catalog's files as they were, to put back.
fn unreadable(f: &Fixture, id: TenantId) -> Vec<(std::ffi::OsString, Vec<u8>)> {
    let dir = f.tenants_dir().join(id.to_string());
    f.tenants.forget_store(id);
    let files = copy_catalog(&dir);
    std::fs::write(dir.join("catalog.sqlite"), b"not a catalog").expect("broken");
    files
}

#[test]
fn a_tenant_the_start_cannot_read_is_refused_as_unchecked() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    unreadable(&f, id);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        vec![(id, Standing::Unchecked)],
        "named as unchecked"
    );
    assert!(f.tenants.store(id).is_err(), "not served while unreadable");
}

#[test]
fn a_tenant_put_back_and_unreadable_at_the_start_is_refused_once_read() {
    // The model's example: the catalog put back from an older copy, and
    // its open fails once at the start.
    let f = fixture();
    let id = made(&f, "acme");
    roll_back(&f, id);
    let older = unreadable(&f, id);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        vec![(id, Standing::Unchecked)],
        "unchecked at the start"
    );
    put_back(&f.tenants_dir().join(id.to_string()), &older);
    assert_eq!(
        f.tenants.store(id).err(),
        Some(TenantError::RolledBack),
        "the older copy is never served"
    );
    assert_eq!(
        f.tenants.store(id).err(),
        Some(TenantError::RolledBack),
        "and stays refused"
    );
    // What the open found is kept: a later failed read does not turn it
    // back into another error.
    unreadable(&f, id);
    assert_eq!(
        f.tenants.store(id).err(),
        Some(TenantError::RolledBack),
        "still refused as behind"
    );
}

#[test]
fn an_unchecked_tenant_found_whole_by_an_open_is_served() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    let whole = unreadable(&f, id);
    f.tenants.refuse_rolled_back().expect("read");
    put_back(&f.tenants_dir().join(id.to_string()), &whole);
    assert!(f.tenants.store(id).is_ok(), "served once read and whole");
    assert_eq!(
        f.tenants.audit_standing().expect("read"),
        Vec::new(),
        "nothing named"
    );
}

#[test]
fn an_unchecked_tenant_keeps_its_entry_in_the_next_server_checkpoint() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    record(&f, a);
    record(&f, b);
    tick(&f);
    let held = covered_of(servers(&f.conn()).last().expect("one"), Log::Tenant(a));
    unreadable(&f, a);
    f.tenants.refuse_rolled_back().expect("read");
    record(&f, b);
    let report = tick(&f);
    assert_eq!(report.failed, 1, "the unread log is counted: {report:?}");
    assert_eq!(
        covered_of(servers(&f.conn()).last().expect("one"), Log::Tenant(a)),
        held,
        "the entry is left as it was"
    );
}

#[test]
fn a_start_counts_an_unreadable_tenant_as_refused() {
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    record(&f, a);
    record(&f, b);
    tick(&f);
    unreadable(&f, a);
    assert_eq!(
        f.tenants.audit_start(None),
        Ok(StartCheck::Refused(1)),
        "one refused"
    );
    assert!(f.tenants.store(b).is_ok(), "beta serves");
}

#[test]
fn a_tenant_whose_checkpoints_cannot_be_read_is_unchecked() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    f.tenants
        .store(id)
        .expect("opens")
        .conn_for_test()
        .execute_batch("DROP TABLE audit_checkpoint")
        .expect("dropped");
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        vec![(id, Standing::Unchecked)],
        "the open worked, the read did not"
    );
    assert!(f.tenants.store(id).is_err(), "not served");
}

#[test]
fn a_tenant_not_covered_is_whole_without_being_read() {
    // A tenant made after the newest server checkpoint has nothing to be
    // compared with: an unreadable one is not refused for it.
    let f = fixture();
    let a = made(&f, "acme");
    record(&f, a);
    tick(&f);
    let late = made(&f, "late");
    unreadable(&f, late);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        Vec::new(),
        "nothing to compare"
    );
}

// A log checkpoint no server checkpoint covers (TLA+ finding 3): the next
// tick covers it, even when every log is idle by then.

/// A tenant checkpoint made as a tick makes it, with no server
/// checkpoint after it: what a crash between the two commits leaves.
fn checkpoint_alone(f: &Fixture, id: TenantId) {
    f.tenants
        .store(id)
        .expect("opens")
        .checkpoint(&crate::audit::tree::Job {
            deployment: [0; 16],
            close_after: CLOSE_AFTER,
            close_limit: crate::audit::tree::CLOSE_LIMIT,
            open_from: 0,
            scheme: crate::audit::checkpoint::SignatureScheme::Ed25519,
        })
        .expect("a checkpoint the server checkpoint has not seen");
}

#[test]
fn a_checkpoint_a_crash_left_uncovered_is_covered_by_the_next_idle_tick() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    record(&f, id);
    checkpoint_alone(&f, id);
    let report = tick(&f);
    assert_eq!(report.made, 0, "every log idle: {report:?}");
    assert!(report.line.is_some(), "a server checkpoint: {report:?}");
    assert_eq!(
        covered_of(servers(&f.conn()).last().expect("one"), Log::Tenant(id)).map(|c| (c.n, c.hash)),
        newest(&f, id),
        "it covers the tenant's newest checkpoint"
    );
}

#[test]
fn a_checkpoint_whose_server_checkpoint_failed_is_covered_by_the_next_tick() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    record(&f, id);
    f.tenants
        .fail_registry_commit(1, crate::backend::CommitError::RolledBack);
    let failed = tick(&f);
    assert_eq!(
        failed.line, None,
        "the server checkpoint failed: {failed:?}"
    );
    let report = tick(&f);
    assert!(report.line.is_some(), "made by the next tick: {report:?}");
    assert_eq!(
        covered_of(servers(&f.conn()).last().expect("one"), Log::Tenant(id)).map(|c| (c.n, c.hash)),
        newest(&f, id),
        "it covers the tenant's newest checkpoint"
    );
}

#[test]
fn a_tenant_put_back_to_before_an_uncovered_checkpoint_is_behind_after_a_tick() {
    // The model's example: the checkpoint the crash left uncovered, then
    // idle ticks, then the catalog put back to the copy before it.
    let f = fixture();
    let id = made(&f, "acme");
    let dir = f.tenants_dir().join(id.to_string());
    record(&f, id);
    tick(&f);
    f.tenants.forget_store(id);
    let older = copy_catalog(&dir);
    record(&f, id);
    checkpoint_alone(&f, id);
    tick(&f);
    tick(&f);
    f.tenants.forget_store(id);
    put_back(&dir, &older);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        vec![(id, Standing::Behind)],
        "the restore is seen"
    );
}

#[test]
fn a_tick_whose_failed_log_keeps_its_entry_makes_no_server_checkpoint() {
    // Nothing a server checkpoint would cover changed: the failed log's
    // entry is the one held, the other log is idle.
    let f = fixture();
    let (a, b) = (made(&f, "acme"), made(&f, "beta"));
    record(&f, a);
    record(&f, b);
    tick(&f);
    unreadable(&f, b);
    let report = tick(&f);
    assert_eq!(report.failed, 1, "beta failed: {report:?}");
    assert_eq!(report.line, None, "nothing new to cover: {report:?}");
    assert_eq!(servers(&f.conn()).len(), 1, "still one");
}

// The anchor's newest line against server.sqlite's checkpoint of the same
// n, when server.sqlite is ahead of the file (TLA+ finding 4).

/// An anchor file whose newest line is server checkpoint 1's, and a
/// server.sqlite one checkpoint ahead of it (the line of 2 never reached
/// the file); answers the file's path and line 1.
fn anchor_one_behind(f: &Fixture) -> (std::path::PathBuf, String) {
    let id = made(f, "acme");
    record(f, id);
    let anchor = f.dir.path().join("anchor.log");
    let line = tick_to(f, &anchor).line.expect("line 1");
    record(f, id);
    tick(f);
    assert_eq!(servers(&f.conn()).len(), 2, "server.sqlite at 2");
    (anchor, line)
}

#[test]
fn an_anchor_one_line_behind_server_sqlite_is_whole() {
    // A crash between the commit and the anchor line leaves the file one
    // behind: not a rollback.
    let f = fixture();
    let (anchor, _) = anchor_one_behind(&f);
    assert_eq!(
        f.tenants.anchor_standing(&anchor),
        Ok(Standing::Whole),
        "line 1 is server.sqlite's checkpoint 1"
    );
}

#[test]
fn an_anchor_line_server_sqlite_does_not_hold_differs_though_it_is_ahead() {
    let f = fixture();
    let (anchor, line) = anchor_one_behind(&f);
    let other = if line.ends_with('0') { '1' } else { '0' };
    let changed = format!("{}{other}\n", &line[..line.len() - 1]);
    std::fs::write(&anchor, &changed).expect("another history's line 1");
    assert_eq!(
        f.tenants.anchor_standing(&anchor),
        Ok(Standing::Differs),
        "server.sqlite's checkpoint 1 is not the anchor's"
    );
}

#[test]
fn an_anchor_line_whose_checkpoint_server_sqlite_lost_differs() {
    let mut f = fixture();
    let (anchor, _) = anchor_one_behind(&f);
    f.conn()
        .execute_batch("DELETE FROM server_checkpoint WHERE n = 1")
        .expect("lost");
    f.restart();
    assert_eq!(
        f.tenants.anchor_standing(&anchor),
        Ok(Standing::Differs),
        "no checkpoint 1 to match the line"
    );
}

// The anchor file's directory is synced after each line, so the file's
// entry lasts a power cut after its first line (F5).

/// Appends `line` to `path`, recording each directory synced and the
/// file's text at that moment.
fn append_recorded(
    path: &Path,
    line: &str,
) -> (std::io::Result<()>, Vec<(std::path::PathBuf, String)>) {
    let synced = std::cell::RefCell::new(Vec::new());
    let result = super::checkpoint::append_line_with(path, line, &|dir| {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        synced.borrow_mut().push((dir.to_path_buf(), text));
        Ok(())
    });
    (result, synced.into_inner())
}

#[test]
fn the_new_anchor_files_directory_is_synced_after_its_line() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("anchor.log");
    let (result, synced) = append_recorded(&path, "one");
    assert!(result.is_ok(), "appended: {result:?}");
    assert_eq!(
        synced,
        vec![(dir.path().to_path_buf(), "one\n".to_owned())],
        "the directory once, after the line is in the file"
    );
}

#[test]
fn the_directory_is_synced_after_every_line() {
    // A directory sync that failed once is tried again by the next line.
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("anchor.log");
    append_recorded(&path, "one").0.expect("first");
    let (result, synced) = append_recorded(&path, "two");
    assert!(result.is_ok(), "appended: {result:?}");
    assert_eq!(
        synced,
        vec![(dir.path().to_path_buf(), "one\ntwo\n".to_owned())],
        "synced again"
    );
}

#[test]
fn a_failed_directory_sync_fails_the_append() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("anchor.log");
    let result = super::checkpoint::append_line_with(&path, "one", &|_| {
        Err(std::io::Error::other("sync failed"))
    });
    assert!(
        result.is_err(),
        "the tick logs it and tries again: {result:?}"
    );
}

#[test]
fn a_directory_that_cannot_be_opened_does_not_sync() {
    let dir = tempfile::tempdir().expect("dir");
    assert!(
        super::checkpoint::sync_dir(&dir.path().join("gone")).is_err(),
        "a missing directory is an error"
    );
    assert!(
        super::checkpoint::sync_dir(dir.path()).is_ok(),
        "a directory syncs"
    );
}

#[test]
fn the_anchor_files_directory_is_its_parent_or_the_current_one() {
    assert_eq!(
        super::checkpoint::anchor_dir(Path::new("/var/lib/anchor/anchor.log")),
        Path::new("/var/lib/anchor"),
        "the parent"
    );
    assert_eq!(
        super::checkpoint::anchor_dir(Path::new("anchor.log")),
        Path::new("."),
        "a bare name is in the current directory"
    );
}

// A tenant ahead of the covered checkpoint that does not hold it (TLA+
// finding 6): two restores, the first one unseen.

#[test]
fn a_tenant_restored_twice_ahead_without_the_covered_checkpoint_differs() {
    // TLC's trace, one tenant: (1) records and a checkpoint the crash
    // leaves uncovered; (2) the catalog put back to the copy before them,
    // unseen since nothing covered them; (3) a tick checkpoints that copy
    // and covers it; (4) the catalog put back to the copy of step 1.
    let f = fixture();
    let id = made(&f, "acme");
    let dir = f.tenants_dir().join(id.to_string());
    record(&f, id);
    f.tenants.forget_store(id);
    let before = copy_catalog(&dir);
    record(&f, id);
    record(&f, id);
    checkpoint_alone(&f, id);
    let ahead = newest(&f, id).expect("a checkpoint");
    f.tenants.forget_store(id);
    let other = copy_catalog(&dir);
    put_back(&dir, &before);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        Vec::new(),
        "the first restore is not seen: no server checkpoint yet"
    );
    tick(&f);
    let held =
        covered_of(servers(&f.conn()).last().expect("one"), Log::Tenant(id)).expect("covered");
    assert!(
        ahead.0 > held.n,
        "the other copy is ahead: {ahead:?} {held:?}"
    );
    f.tenants.forget_store(id);
    put_back(&dir, &other);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        vec![(id, Standing::Differs)],
        "it lacks the covered checkpoint"
    );
    assert_eq!(
        f.tenants.store(id).err(),
        Some(TenantError::RolledBack),
        "not served"
    );
}

#[test]
fn a_tenant_ahead_that_holds_the_covered_checkpoint_is_whole() {
    let f = fixture();
    let id = made(&f, "acme");
    record(&f, id);
    tick(&f);
    record(&f, id);
    checkpoint_alone(&f, id);
    record(&f, id);
    checkpoint_alone(&f, id);
    f.tenants.forget_store(id);
    assert_eq!(
        f.tenants.refuse_rolled_back().expect("read"),
        Vec::new(),
        "two checkpoints past the covered one, which it still holds"
    );
}
