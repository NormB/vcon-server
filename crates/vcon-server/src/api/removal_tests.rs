// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A tenant removal under a bounded blocking pool (`limits.blocking_threads`).
//!
//! A removal drains the tenant: it waits until every request that holds the
//! tenant's Store has let it go. A request holds its Store across awaits, and
//! its next step needs a blocking thread of its own. A removal that waited on a
//! blocking thread could hold every such thread while the requests it waits
//! for wait in the pool's queue: neither would ever end. Each test here runs on
//! a runtime with one or two blocking threads and ends by the live deadline,
//! so a removal that never ends fails it by name.

use std::sync::Arc;
use std::time::Instant;

use tokio::runtime::Runtime;
use tokio::sync::oneshot;

use super::{blocking, remove_tenant};
use crate::audit::Actor;
use crate::ids::{KeyId, TenantId};
use crate::live_deadline::LIVE_DEADLINE;
use crate::runtime::{Threads, build};
use crate::store::Caller;
use crate::store::testing::vcon;
use crate::tenants::{Removal, TenantError, Tenants, fixture};

const UUID: &str = "018f3c5e-7b2a-7c3d-8e4f-1a2b3c4d5e6f";

/// A runtime with one worker and `blocking` blocking threads.
fn bounded(blocking: usize) -> Runtime {
    build(
        Threads {
            workers: 1.try_into().expect("above 0"),
            blocking: blocking.try_into().expect("above 0"),
        },
        "vcon-rm-test",
    )
    .expect("the runtime starts")
}

/// A request in flight on a tenant: it holds the tenant's Store, waits
/// without a thread until `go` is sent, then makes one more blocking call
/// with the Store held and lets it go.
struct InFlight {
    go: oneshot::Sender<()>,
}

impl InFlight {
    fn start(runtime: &Runtime, tenants: &Arc<Tenants>, id: TenantId) -> Self {
        let (go, gone) = oneshot::channel();
        let (held, holds) = std::sync::mpsc::channel();
        let tenants = tenants.clone();
        runtime.spawn(async move {
            let store = blocking(move || tenants.store(id))
                .await
                .expect("the request's Store");
            held.send(()).expect("the test waits");
            let _ = gone.await;
            blocking(move || {
                let _ = store.counts();
                drop(store);
            })
            .await;
        });
        holds
            .recv_timeout(LIVE_DEADLINE)
            .expect("the request holds its Store");
        Self { go }
    }

    fn let_go(self) {
        let _ = self.go.send(());
    }
}

/// Waits, from the test's thread, until `id` answers `Closing`: its removal
/// has begun to drain it.
fn until_draining(tenants: &Tenants, id: TenantId) {
    let end = Instant::now() + LIVE_DEADLINE;
    while tenants.store(id).err() != Some(TenantError::Closing) {
        assert!(Instant::now() < end, "the removal never began to drain");
        std::thread::yield_now();
    }
}

/// `work` on `runtime`, or `None` when it has not ended by the live
/// deadline. The runtime is then shut down without waiting for a thread
/// that never ends.
fn ended<T: Send + 'static>(
    runtime: Runtime,
    work: impl Future<Output = T> + Send + 'static,
) -> Option<T> {
    let handle = runtime.spawn(work);
    let result = runtime.block_on(async { tokio::time::timeout(LIVE_DEADLINE, handle).await });
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    result
        .ok()
        .map(|joined| joined.expect("the work does not panic"))
}

fn tenant(tenants: &Tenants, name: &str) -> TenantId {
    tenants.create(Actor::Cli, name, None).expect("made")
}

// Success.

#[test]
fn a_removal_ends_while_its_tenants_request_waits_for_the_only_blocking_thread() {
    let f = fixture();
    let tenants = Arc::new(f.tenants);
    let id = tenant(&tenants, "acme");
    let runtime = bounded(1);
    let request = InFlight::start(&runtime, &tenants, id);
    let removal = runtime.spawn(remove_tenant(
        tenants.clone(),
        Actor::Cli,
        id,
        Removal::Empty,
    ));
    until_draining(&tenants, id);
    request.let_go();
    let removed = ended(runtime, removal);
    assert_eq!(
        removed.map(|r| r.expect("joined")),
        Some(Ok(())),
        "the removal ended within {LIVE_DEADLINE:?}"
    );
    assert_eq!(tenants.store(id).err(), Some(TenantError::NotFound), "gone");
}

#[test]
fn as_many_removals_as_blocking_threads_each_waiting_on_a_request_all_end() {
    let f = fixture();
    let tenants = Arc::new(f.tenants);
    let ids = [tenant(&tenants, "acme"), tenant(&tenants, "globex")];
    let runtime = bounded(2);
    let requests: Vec<_> = ids
        .iter()
        .map(|&id| InFlight::start(&runtime, &tenants, id))
        .collect();
    let removals: Vec<_> = ids
        .iter()
        .map(|&id| {
            runtime.spawn(remove_tenant(
                tenants.clone(),
                Actor::Cli,
                id,
                Removal::Empty,
            ))
        })
        .collect();
    for &id in &ids {
        until_draining(&tenants, id);
    }
    for request in requests {
        request.let_go();
    }
    let removed = ended(runtime, async move {
        let mut all = Vec::new();
        for removal in removals {
            all.push(removal.await.expect("joined"));
        }
        all
    });
    assert_eq!(
        removed,
        Some(vec![Ok(()), Ok(())]),
        "both removals ended within {LIVE_DEADLINE:?}"
    );
}

#[test]
fn a_removal_with_no_request_in_flight_ends_and_the_tenant_is_gone() {
    let f = fixture();
    let tenants = Arc::new(f.tenants);
    let id = tenant(&tenants, "acme");
    tenants.store(id).expect("opened once");
    let removed = ended(
        bounded(1),
        remove_tenant(tenants.clone(), Actor::Cli, id, Removal::Empty),
    );
    assert_eq!(removed, Some(Ok(())), "ended within {LIVE_DEADLINE:?}");
    assert_eq!(tenants.store(id).err(), Some(TenantError::NotFound), "gone");
}

// Failure.

#[test]
fn a_second_removal_of_a_draining_tenant_is_refused_and_the_first_still_ends() {
    let f = fixture();
    let tenants = Arc::new(f.tenants);
    let id = tenant(&tenants, "acme");
    let runtime = bounded(1);
    let request = InFlight::start(&runtime, &tenants, id);
    let first = runtime.spawn(remove_tenant(
        tenants.clone(),
        Actor::Cli,
        id,
        Removal::Empty,
    ));
    until_draining(&tenants, id);
    let second = runtime.spawn(remove_tenant(
        tenants.clone(),
        Actor::Cli,
        id,
        Removal::Empty,
    ));
    let refused = runtime.block_on(async { tokio::time::timeout(LIVE_DEADLINE, second).await });
    request.let_go();
    let removed = ended(runtime, first);
    assert_eq!(
        refused.ok().map(|r| r.expect("joined")),
        Some(Err(TenantError::Closing)),
        "the second removal was refused within {LIVE_DEADLINE:?}"
    );
    assert_eq!(
        removed.map(|r| r.expect("joined")),
        Some(Ok(())),
        "the first removal ended within {LIVE_DEADLINE:?}"
    );
}

#[test]
fn removing_an_unknown_tenant_answers_not_found_without_waiting() {
    let f = fixture();
    let tenants = Arc::new(f.tenants);
    let unknown = TenantId([9; 16]);
    let removed = ended(
        bounded(1),
        remove_tenant(tenants.clone(), Actor::Cli, unknown, Removal::Empty),
    );
    assert_eq!(
        removed,
        Some(Err(TenantError::NotFound)),
        "answered within {LIVE_DEADLINE:?}"
    );
}

#[test]
fn a_refused_removal_after_a_drain_leaves_the_tenant_served_again() {
    let f = fixture();
    let tenants = Arc::new(f.tenants);
    let id = tenant(&tenants, "acme");
    let (found, body) = vcon(UUID, "kept");
    tenants
        .store(id)
        .expect("its store")
        .create(&Caller { key: KeyId([7; 8]) }, &found, &body)
        .expect("a version to keep");
    let runtime = bounded(1);
    let request = InFlight::start(&runtime, &tenants, id);
    let removal = runtime.spawn(remove_tenant(
        tenants.clone(),
        Actor::Cli,
        id,
        Removal::Empty,
    ));
    until_draining(&tenants, id);
    request.let_go();
    let removed = ended(runtime, removal);
    assert_eq!(
        removed.map(|r| r.expect("joined")),
        Some(Err(TenantError::HoldsVcons)),
        "refused within {LIVE_DEADLINE:?}: the tenant keeps a version"
    );
    assert!(tenants.store(id).is_ok(), "the tenant is served again");
}

// Edge.

#[test]
fn a_removal_whose_caller_went_away_mid_drain_still_ends() {
    let f = fixture();
    let tenants = Arc::new(f.tenants);
    let id = tenant(&tenants, "acme");
    let runtime = bounded(2);
    let request = InFlight::start(&runtime, &tenants, id);
    // The caller's own task, as a request's is, ended while it waits.
    let caller = runtime.spawn(remove_tenant(
        tenants.clone(),
        Actor::Cli,
        id,
        Removal::Empty,
    ));
    until_draining(&tenants, id);
    caller.abort();
    request.let_go();
    let end = Instant::now() + LIVE_DEADLINE;
    while tenants.store(id).err() != Some(TenantError::NotFound) {
        assert!(
            Instant::now() < end,
            "the removal did not end without its caller: the tenant answers {:?}",
            tenants.store(id).err()
        );
        std::thread::yield_now();
    }
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
}

#[test]
fn a_request_that_lets_go_before_the_removal_begins_does_not_delay_it() {
    let f = fixture();
    let tenants = Arc::new(f.tenants);
    let id = tenant(&tenants, "acme");
    let runtime = bounded(1);
    InFlight::start(&runtime, &tenants, id).let_go();
    let removed = ended(
        runtime,
        remove_tenant(tenants.clone(), Actor::Cli, id, Removal::Empty),
    );
    assert_eq!(removed, Some(Ok(())), "ended within {LIVE_DEADLINE:?}");
}

#[test]
fn a_removal_behind_a_slow_call_that_holds_the_only_thread_ends_once_it_is_done() {
    let f = fixture();
    let tenants = Arc::new(f.tenants);
    let id = tenant(&tenants, "acme");
    let runtime = bounded(1);
    let (free, freed) = std::sync::mpsc::channel::<()>();
    let (busy, is_busy) = std::sync::mpsc::channel();
    runtime.spawn(blocking(move || {
        busy.send(()).expect("the test waits");
        let _ = freed.recv_timeout(LIVE_DEADLINE);
    }));
    is_busy
        .recv_timeout(LIVE_DEADLINE)
        .expect("the slow call holds the thread");
    let removal = runtime.spawn(remove_tenant(
        tenants.clone(),
        Actor::Cli,
        id,
        Removal::Empty,
    ));
    free.send(()).expect("the slow call waits");
    let removed = ended(runtime, removal);
    assert_eq!(
        removed.map(|r| r.expect("joined")),
        Some(Ok(())),
        "ended within {LIVE_DEADLINE:?}"
    );
}
