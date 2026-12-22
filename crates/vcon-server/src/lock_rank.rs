// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The order the server's locks are taken in, checked in debug builds.
//!
//! A thread that holds one of these locks takes only those after it in
//! [`Rank`]'s order: the registry's transaction, then a tenant catalog's
//! transaction, then a Store's group-commit queue, then a catalog's
//! durable state, then the PostgreSQL pool's idle list. A thread that took
//! them the other way round, or took a second of a kind it holds, could
//! wait on itself or on a thread that waits on it; the check panics there
//! instead, naming both locks, before the lock is taken. No Store is opened while
//! the thread holds a registry transaction either ([`forbid`]): opening one
//! reads the registry, so on server.sqlite it waits on the connection its
//! own transaction holds (the `tenant limits` self-deadlock of 2026-11-30).
//!
//! Each holder keeps a [`Held`] for as long as it holds the lock; its drop
//! ends the hold. In a release build `Held` is empty and every call here
//! is nothing: the check costs only debug and test builds.

/// The locks, in the order a thread may take them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rank {
    /// A transaction on the registry (server.sqlite or PostgreSQL).
    Registry,
    /// A transaction on a tenant's catalog.
    Catalog,
    /// A Store's queue of reads waiting for group commit (store/group.rs).
    Group,
    /// A local catalog's durable state (backend/local/durable.rs).
    Durable,
    /// The PostgreSQL pool's idle connections (backend/postgres/pool.rs).
    #[cfg_attr(
        not(any(test, feature = "postgres")),
        expect(dead_code, reason = "only the PostgreSQL pool takes it")
    )]
    Pool,
}

impl Rank {
    /// The lock's name in a panic message.
    #[cfg(debug_assertions)]
    fn name(self) -> &'static str {
        match self {
            Rank::Registry => "registry transaction",
            Rank::Catalog => "tenant catalog transaction",
            Rank::Group => "group commit queue",
            Rank::Durable => "durable state",
            Rank::Pool => "pool idle list",
        }
    }
}

/// The order, as a panic message states it.
#[cfg(debug_assertions)]
const ORDER: &str = "the order is registry transaction, tenant catalog transaction, \
                     group commit queue, durable state, pool idle list";

#[cfg(debug_assertions)]
thread_local! {
    /// The ranks of the locks this thread holds, in the order taken.
    static HELD: std::cell::RefCell<Vec<Rank>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// One hold of a ranked lock, ended when dropped. It stays on the thread
/// that took it (it is not Send), as the list of holds is that thread's.
#[derive(Debug)]
#[must_use = "the hold ends when this is dropped"]
pub(crate) struct Held {
    #[cfg(debug_assertions)]
    rank: Rank,
    on_this_thread: std::marker::PhantomData<*const ()>,
}

/// Records that this thread takes a lock of rank `rank`; call it just
/// before the lock is taken and keep the result as long as it is held.
/// In debug builds, panics if the thread holds a lock of the same rank or
/// of one after it.
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn take(rank: Rank) -> Held {
    #[cfg(debug_assertions)]
    {
        HELD.with_borrow_mut(|held| {
            if let Some(&had) = held.iter().find(|&&had| had >= rank) {
                panic!(
                    "lock rank: this thread takes a {} while it holds a {}; {ORDER}",
                    rank.name(),
                    had.name()
                );
            }
            held.push(rank);
        });
        Held {
            rank,
            on_this_thread: std::marker::PhantomData,
        }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = rank;
        Held {
            on_this_thread: std::marker::PhantomData,
        }
    }
}

/// In debug builds, panics if this thread holds a lock of rank `rank`;
/// `doing` names what it was about to do.
#[cfg_attr(not(debug_assertions), inline(always))]
pub(crate) fn forbid(rank: Rank, doing: &str) {
    #[cfg(debug_assertions)]
    HELD.with_borrow(|held| {
        if held.contains(&rank) {
            panic!(
                "lock rank: this thread is {doing} while it holds a {}",
                rank.name()
            );
        }
    });
    #[cfg(not(debug_assertions))]
    let _ = (rank, doing);
}

#[cfg(debug_assertions)]
impl Drop for Held {
    fn drop(&mut self) {
        // A thread ending drops its holds after its own list may be gone.
        let _ = HELD.try_with(|held| {
            let mut held = held.borrow_mut();
            if let Some(i) = held.iter().rposition(|&rank| rank == self.rank) {
                held.remove(i);
            }
        });
    }
}

/// Runs `run` as if on a thread of its own, with none of this thread's
/// holds: for a test that plays a second server or client while the first
/// holds a transaction. What `run` takes it must give back before it ends.
#[cfg(all(test, not(debug_assertions)))]
pub(crate) fn as_another_thread<T>(run: impl FnOnce() -> T) -> T {
    run()
}

/// As above, with the check on.
#[cfg(all(test, debug_assertions))]
pub(crate) fn as_another_thread<T>(run: impl FnOnce() -> T) -> T {
    /// Puts the holds back, on a panic too.
    struct Back(Vec<Rank>);
    impl Drop for Back {
        fn drop(&mut self) {
            let own = std::mem::take(&mut self.0);
            let left = HELD.with_borrow_mut(|held| std::mem::replace(held, own));
            if !std::thread::panicking() {
                assert_eq!(left, [], "the other thread gave back all it took");
            }
        }
    }
    let _back = Back(HELD.with_borrow_mut(std::mem::take));
    run()
}

/// A lock's guard with its hold, which ends after the guard is dropped.
#[derive(Debug)]
pub(crate) struct Ranked<G> {
    guard: G,
    _held: Held,
}

impl<G> Ranked<G> {
    /// `guard`, held under `held`.
    pub(crate) fn new(held: Held, guard: G) -> Ranked<G> {
        Ranked { guard, _held: held }
    }
}

impl<'a, T> Ranked<std::sync::MutexGuard<'a, T>> {
    /// Waits on `turn` as [`std::sync::Condvar::wait`] does. The hold goes
    /// on while the thread waits: it takes nothing else until it wakes.
    pub(crate) fn wait(
        self,
        turn: &std::sync::Condvar,
    ) -> std::sync::LockResult<Ranked<std::sync::MutexGuard<'a, T>>> {
        let Ranked { guard, _held: held } = self;
        match turn.wait(guard) {
            Ok(guard) => Ok(Ranked::new(held, guard)),
            Err(poisoned) => Err(std::sync::PoisonError::new(Ranked::new(
                held,
                poisoned.into_inner(),
            ))),
        }
    }
}

impl<G: std::ops::Deref> std::ops::Deref for Ranked<G> {
    type Target = G::Target;

    fn deref(&self) -> &G::Target {
        &self.guard
    }
}

impl<G: std::ops::DerefMut> std::ops::DerefMut for Ranked<G> {
    fn deref_mut(&mut self) -> &mut G::Target {
        &mut self.guard
    }
}

#[cfg(all(test, debug_assertions))]
mod rank_tests;
