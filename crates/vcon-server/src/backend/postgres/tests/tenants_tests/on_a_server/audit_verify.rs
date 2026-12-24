// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `audit verify` of a tenant's log and the admin log kept in PostgreSQL:
//! read beside the server they verify, and a record changed or removed by
//! the database's owner is named at its place.

use std::time::Duration;

use serde_json::Value;

use super::super::super::catalog_tests::on_a_server::owner_reads;
use super::{Actor, TenantId, Tenants, world};
use crate::audit::{Action, Entry, NO_ANSWER};
use crate::commands::audit_verify::{Request, live};
use crate::commands::{CommandError, Log};

fn retention() -> Entry {
    Entry {
        actor: Actor::Cli,
        action: Action::Retention,
        target: None,
        version: None,
        status: NO_ANSWER,
    }
}

/// A tenant whose log holds six records under a checkpoint and two after
/// it, and an admin log under a checkpoint.
fn logged(tenants: &Tenants) -> TenantId {
    let id = tenants.create(Actor::Cli, "acme", None).expect("a tenant");
    let store = tenants.store(id).expect("the store");
    for _ in 0..6 {
        store.log(&retention()).expect("recorded");
    }
    let report = tenants.checkpoint_tick(
        Duration::from_secs(120),
        crate::audit::checkpoint::SignatureScheme::Ed25519,
        None,
        &|| false,
    );
    assert_eq!(report.failed, 0, "every log checkpointed: {report:?}");
    for _ in 0..2 {
        store.log(&retention()).expect("recorded");
    }
    id
}

/// The report `audit verify` prints for `log`, and how it ended.
fn verified(tenants: &Tenants, log: Log) -> (Value, Result<(), CommandError>) {
    let mut out = Vec::new();
    let done = live(
        tenants,
        &Request {
            log,
            files: None,
            witnesses: Vec::new(),
            trusted: Vec::new(),
        },
        &mut out,
    );
    let report = serde_json::from_slice(&out).expect("a JSON line");
    (report, done)
}

fn broken(done: &Result<(), CommandError>) -> (&'static str, u64) {
    match done {
        Err(CommandError::AuditBroken(b)) => (b.kind.as_str(), b.n),
        other => panic!("a break: {other:?}"),
    }
}

#[test]
fn a_tenant_log_and_the_admin_log_in_the_database_verify_beside_the_server() {
    let w = world();
    let (_serving, server) = w.serve();
    let id = logged(&server);
    let (_beside, tenants) = w.beside();
    let (report, done) = verified(&tenants, Log::Tenant(id.to_string()));
    assert!(done.is_ok(), "verifies: {done:?} {report}");
    assert_eq!(report["checkpoints"], 1, "one checkpoint: {report}");
    assert_eq!(report["unsigned_tail"], 2, "two records after it: {report}");
    let (report, done) = verified(&tenants, Log::Admin);
    assert!(done.is_ok(), "the admin log verifies: {done:?} {report}");
}

#[test]
fn records_changed_or_removed_by_the_owner_are_named() {
    let w = world();
    let (_serving, server) = w.serve();
    let id = logged(&server);
    let (_beside, tenants) = w.beside();
    let tenant = Log::Tenant(id.to_string());
    let tamper = |sql: &str| {
        owner_reads(
            &w.db,
            id,
            &format!(
                "ALTER TABLE vcon.audit DISABLE TRIGGER append_only; {sql}; \
                 ALTER TABLE vcon.audit ENABLE TRIGGER append_only"
            ),
        );
    };
    tamper("UPDATE vcon.audit SET status = 500 WHERE n = 5");
    let (_, done) = verified(&tenants, tenant.clone());
    assert_eq!(broken(&done), ("leaf", 5), "the changed record");
    // A removal before it is the first break now.
    tamper("DELETE FROM vcon.audit WHERE n = 1");
    let (report, done) = verified(&tenants, tenant);
    assert_eq!(broken(&done), ("gap", 1), "the removed record");
    assert_eq!(report["records"], 1, "the read stopped there: {report}");
}
