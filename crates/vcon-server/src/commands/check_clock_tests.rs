// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `check` judges each tenant at the registry's clock, the clock that
//! wrote the store times it judges (backlog
//! CLOCK-SEAM-ROTATION-WARNING-AND-CHECK). On a data directory that clock
//! is the `Tenants`' own, which these tests drive with a [`ManualClock`]
//! set apart from the host's; on PostgreSQL it is the database's.

use std::sync::Arc;

use time::OffsetDateTime;
use time::macros::datetime;

use super::{CommandError, check};
use crate::audit::Actor;
use crate::clock::ManualClock;
use crate::config::Config;
use crate::envelope::Key;
use crate::fs::OsFs;
use crate::ids::TenantId;
use crate::retention::Retention;
use crate::store::Caller;
use crate::store::testing::vcon;
use crate::tenants::Tenants;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
const CALLER: Caller = Caller {
    key: crate::ids::KeyId([7; 8]),
};
/// The registry's time in these tests, well before the host's.
const AT: OffsetDateTime = datetime!(2026-10-23 12:00 UTC);

struct World {
    _dir: tempfile::TempDir,
    config: Config,
    clock: Arc<ManualClock>,
}

fn world() -> World {
    let dir = tempfile::tempdir().expect("temp dir");
    let data = dir.path().join("data");
    std::fs::create_dir(&data).expect("data dir");
    let master = dir.path().join("master.key");
    std::fs::write(&master, [0x5a; 32]).expect("master key file");
    std::fs::set_permissions(
        &master,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
    )
    .expect("chmod 0600");
    let config = crate::config::parse(&format!(
        "listen = \"127.0.0.1:1\"\ndata_dir = {data:?}\nmaster_key = {master:?}\n\
         [tls]\ncert = \"c\"\nkey = \"k\"\n"
    ))
    .expect("a configuration");
    World {
        _dir: dir,
        config,
        clock: Arc::new(ManualClock::at(AT)),
    }
}

impl World {
    /// The registry, on the world's clock.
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
            self.clock.clone(),
        )
        .expect("opens")
    }

    /// A tenant kept for one day, with one vCon deleted at `AT`.
    fn deleted_at_at(&self) -> TenantId {
        let t = self.tenants();
        let id = t
            .create(Actor::Cli, "acme", Some(Retention::Days(1)))
            .expect("made");
        let store = t.store(id).expect("store");
        let (found, body) = vcon(UUID, "kept");
        store.create(&CALLER, &found, &body).expect("stored");
        store
            .delete(&CALLER, found.uuid, Retention::Days(1))
            .expect("deleted");
        id
    }

    /// `check`'s result and the lines it printed.
    fn check(&self) -> (Result<(), CommandError>, Vec<serde_json::Value>) {
        self.check_on(None)
    }

    /// [`World::check`] with the catalog database's `catalog_problem`.
    fn check_on(
        &self,
        catalog_problem: Option<&str>,
    ) -> (Result<(), CommandError>, Vec<serde_json::Value>) {
        let mut out = Vec::new();
        let found = check(&self.config, &self.tenants(), catalog_problem, &mut out);
        let lines = String::from_utf8(out)
            .expect("text")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect();
        (found, lines)
    }
}

/// A day of retention, then more than purge_interval for the sweep.
fn stalled(w: &World) -> OffsetDateTime {
    AT + time::Duration::days(1)
        + time::Duration::try_from(w.config.purge_interval).expect("an interval")
        + time::Duration::seconds(1)
}

// Success.

#[test]
fn an_unsupported_postgresql_release_is_one_problem_in_the_summary() {
    let w = world();
    let (found, lines) = w.check_on(Some("PostgreSQL 16 is not supported; 18 is"));
    assert!(
        matches!(found, Err(CommandError::CheckFound(1))),
        "the release is counted as a problem: {found:?}"
    );
    let summary = lines.last().expect("a summary line");
    assert_eq!(
        summary["catalog_problem"],
        serde_json::json!("PostgreSQL 16 is not supported; 18 is"),
        "the summary names it: {summary}"
    );
    assert_eq!(summary["problems"], 1, "and counts it: {summary}");
}

#[test]
fn a_supported_catalog_has_a_null_catalog_problem() {
    let (found, lines) = world().check();
    assert!(found.is_ok(), "no problem: {found:?} {lines:?}");
    assert_eq!(
        lines.last().expect("a summary line")["catalog_problem"],
        serde_json::Value::Null,
        "null, not missing or empty"
    );
}

#[test]
fn a_vcon_the_registry_deleted_just_now_is_no_problem_whatever_the_host_says() {
    let w = world();
    w.deleted_at_at();
    assert!(
        OffsetDateTime::now_utc() > stalled(&w),
        "the host's clock stands past a stalled sweep of the registry's deletion"
    );
    let (found, lines) = w.check();
    assert!(
        found.is_ok(),
        "by the registry's clock nothing is due: {found:?} {lines:?}"
    );
    assert_eq!(
        lines[0]["problems"],
        serde_json::json!([]),
        "no problem named"
    );
}

#[test]
fn a_sweep_stalled_by_the_registry_s_clock_is_a_problem() {
    let w = world();
    w.deleted_at_at();
    w.clock.set(stalled(&w));
    let (found, lines) = w.check();
    assert!(
        matches!(found, Err(CommandError::CheckFound(1))),
        "one problem by the registry's clock: {found:?}"
    );
    assert_eq!(lines[1]["problems"], 1, "the summary counts it");
}

#[test]
fn check_judges_at_the_registry_clock_ahead_of_the_host_too() {
    let w = world();
    w.deleted_at_at();
    w.clock.set(datetime!(2036-10-23 12:00 UTC));
    let (found, _) = w.check();
    assert!(
        matches!(found, Err(CommandError::CheckFound(1))),
        "ten years on by the registry's clock: {found:?}"
    );
}

// Edge.

#[test]
fn due_but_within_purge_interval_is_the_next_sweep_s_work() {
    let w = world();
    w.deleted_at_at();
    w.clock
        .set(AT + time::Duration::days(1) + time::Duration::seconds(1));
    let (found, lines) = w.check();
    assert!(found.is_ok(), "due, not stalled: {found:?} {lines:?}");
}

#[test]
fn a_registry_clock_behind_the_deletion_is_no_problem() {
    let w = world();
    w.deleted_at_at();
    w.clock.set(AT - time::Duration::days(30));
    let (found, _) = w.check();
    assert!(
        found.is_ok(),
        "a deletion in the registry's future is not due: {found:?}"
    );
}

// Failure.

#[test]
fn a_catalog_that_does_not_open_is_a_problem_at_any_clock() {
    let w = world();
    let id = w.deleted_at_at();
    let catalog = w
        .config
        .data_dir
        .join("tenants")
        .join(id.to_string())
        .join("catalog.sqlite");
    std::fs::write(&catalog, b"not a catalog").expect("damage the catalog");
    let (found, lines) = w.check();
    assert!(
        matches!(found, Err(CommandError::CheckFound(1))),
        "the damaged catalog is named: {found:?} {lines:?}"
    );
}
