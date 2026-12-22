// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! How long a local tenant catalog's one connection is held, by which job
//! and for which class of work. Every request of a tenant waits for that
//! connection, so one long hold stops the tenant.
//!
//! A hold of [`LONG`] or more logs one `WARN` line when it ends. With
//! `log.catalog_holds = true` the server also logs, once a minute, one
//! `INFO` line for each job and class that held a connection or, beside it,
//! wrote an object file or synced a WAL. Lines hold counts and times only,
//! never a tenant. With the setting off, a hold costs three readings of the
//! monotonic clock and a comparison.
//!
//! A request does not wait for a held connection for ever: after
//! [`PATIENCE`] it is refused, with nothing done.

use std::cell::Cell as Local;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A hold this long is logged when it ends.
pub(crate) const LONG: Duration = Duration::from_secs(1);

/// How often the totals are logged.
const EVERY: Duration = Duration::from_secs(60);

/// Whose work a thread does while it holds a catalog's connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum By {
    /// A request, or a command.
    Request,
    Sweep,
    Recovery,
    Pack,
    Checkpoint,
    Rotation,
}

impl By {
    const ALL: [By; 6] = [
        By::Request,
        By::Sweep,
        By::Recovery,
        By::Pack,
        By::Checkpoint,
        By::Rotation,
    ];

    fn as_str(self) -> &'static str {
        match self {
            By::Request => "request",
            By::Sweep => "purge sweep",
            By::Recovery => "recovery",
            By::Pack => "pack run",
            By::Checkpoint => "audit checkpoint",
            By::Rotation => "rotation warning",
        }
    }
}

/// What the time went to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    /// The statements of a transaction that only reads.
    Read,
    /// The statements of a transaction that may write, its COMMIT apart.
    Write,
    /// COMMIT, with the checkpoint SQLite makes in it once the WAL is long.
    Commit,
    /// A checkpoint of the WAL with truncation.
    WalCheckpoint,
    /// A copy of the catalog or of its audit log: a backup, an export.
    Copy,
    /// An object file written, synced and renamed: no connection is held.
    ObjectWrite,
    /// A group sync of the WAL: no connection is held.
    WalSync,
}

impl Class {
    const ALL: [Class; 7] = [
        Class::Read,
        Class::Write,
        Class::Commit,
        Class::WalCheckpoint,
        Class::Copy,
        Class::ObjectWrite,
        Class::WalSync,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Class::Read => "read",
            Class::Write => "write",
            Class::Commit => "commit",
            Class::WalCheckpoint => "WAL checkpoint",
            Class::Copy => "copy",
            Class::ObjectWrite => "object write",
            Class::WalSync => "WAL sync",
        }
    }
}

/// How long a request waits for its tenant's catalog, from when its work
/// was given out: below the 60 seconds and more that HTTP clients and
/// proxies wait by default, and above what other work may hold a catalog.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

/// The seconds a request that waited so long in vain is told to wait before
/// it is sent again (`Retry-After`).
pub(crate) const RETRY_AFTER: u64 = 10;

thread_local! {
    static BY: Local<By> = const { Local::new(By::Request) };
    static UNTIL: Local<Option<Instant>> = const { Local::new(None) };
}

/// Runs `work`, which waits for a tenant's catalog until `until` at the
/// latest and is then refused (`StoreError::Busy`). Work outside this, a
/// job's or a command's, waits for as long as it takes.
pub(crate) fn waiting_until<T>(until: Instant, work: impl FnOnce() -> T) -> T {
    limited(Some(until), work)
}

/// Runs `work`, the rest of a request whose change is committed, which
/// waits for the catalog for as long as it takes: refused now, the request
/// would answer that nothing was done.
pub(crate) fn finishing<T>(work: impl FnOnce() -> T) -> T {
    limited(None, work)
}

fn limited<T>(until: Option<Instant>, work: impl FnOnce() -> T) -> T {
    /// Puts the thread's limit back, on a panic too.
    struct Back(Option<Instant>);
    impl Drop for Back {
        fn drop(&mut self) {
            UNTIL.set(self.0);
        }
    }
    let _back = Back(UNTIL.replace(until));
    work()
}

/// This thread's limit, for tests.
#[cfg(test)]
pub(crate) fn limit() -> Option<Instant> {
    UNTIL.get()
}

/// The turn at a catalog's connection: one holder at a time, and a wait
/// for it that can end.
#[derive(Default)]
pub(crate) struct Turn {
    taken: Mutex<bool>,
    free: Condvar,
}

/// A turn held, given back when dropped.
pub(crate) struct Turned<'a>(&'a Turn);

impl Turn {
    /// The turn, once it is free; None when this thread's limit
    /// ([`waiting_until`]) passes first.
    pub(crate) fn take(&self) -> Option<Turned<'_>> {
        let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        while *taken {
            taken = match UNTIL.get() {
                None => self
                    .free
                    .wait(taken)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(until) => {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        // The wake this thread may have taken goes on.
                        self.free.notify_one();
                        return None;
                    }
                    self.free
                        .wait_timeout(taken, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
        *taken = true;
        Some(Turned(self))
    }
}

impl Drop for Turned<'_> {
    fn drop(&mut self) {
        *self.0.taken.lock().unwrap_or_else(PoisonError::into_inner) = false;
        self.0.free.notify_one();
    }
}

/// The job a thread works for, until dropped; then the one before it.
#[must_use = "the thread works for the job until this is dropped"]
pub(crate) struct Working {
    before: By,
    on_this_thread: std::marker::PhantomData<*const ()>,
}

/// The job this thread works for, for tests.
#[cfg(test)]
pub(crate) fn works_for() -> By {
    BY.get()
}

/// This thread works for `by` until the answer is dropped.
pub(crate) fn working(by: By) -> Working {
    Working {
        before: BY.replace(by),
        on_this_thread: std::marker::PhantomData,
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        BY.set(self.before);
    }
}

/// The totals of one job and class since they were last logged, in
/// microseconds.
struct Total {
    times: AtomicU64,
    took: AtomicU64,
    longest: AtomicU64,
    waited: AtomicU64,
}

impl Total {
    const fn new() -> Total {
        Total {
            times: AtomicU64::new(0),
            took: AtomicU64::new(0),
            longest: AtomicU64::new(0),
            waited: AtomicU64::new(0),
        }
    }
}

fn micros(time: Duration) -> u64 {
    u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
}

/// The holds of a process's local catalogs.
pub(crate) struct Holds {
    long: Duration,
    every: Duration,
    /// `log.catalog_holds`.
    on: AtomicBool,
    totals: [[Total; Class::ALL.len()]; By::ALL.len()],
    /// When the totals were last logged.
    logged: Mutex<Option<Instant>>,
}

/// This process's.
pub(crate) static HOLDS: Holds = Holds::new(LONG, EVERY);

impl Holds {
    const fn new(long: Duration, every: Duration) -> Holds {
        Holds {
            long,
            every,
            on: AtomicBool::new(false),
            totals: [const { [const { Total::new() }; Class::ALL.len()] }; By::ALL.len()],
            logged: Mutex::new(None),
        }
    }

    /// Whether the totals are kept and logged (`log.catalog_holds`).
    pub(crate) fn log_totals(&self, on: bool) {
        *self.logged.lock().unwrap_or_else(PoisonError::into_inner) = on.then(Instant::now);
        self.on.store(on, Ordering::Relaxed);
    }

    /// The hold of a connection asked for at `asked` and got now.
    pub(crate) fn got(&'static self, class: Class, asked: Instant) -> Hold {
        let since = Instant::now();
        Hold {
            holds: self,
            class,
            since,
            waited: since.duration_since(asked),
            commit: Duration::ZERO,
        }
    }

    /// Runs `step`, which holds no connection, and adds its time to the
    /// totals when they are kept.
    pub(crate) fn step<T>(&self, class: Class, step: impl FnOnce() -> T) -> T {
        if !self.on.load(Ordering::Relaxed) {
            return step();
        }
        let began = Instant::now();
        let done = step();
        self.add(BY.get(), class, began.elapsed(), Duration::ZERO);
        self.log_if_due();
        done
    }

    /// How many times `by` worked in `class` since the totals began, for
    /// tests.
    #[cfg(test)]
    pub(crate) fn times(&self, by: By, class: Class) -> u64 {
        self.totals[by as usize][class as usize]
            .times
            .load(Ordering::Relaxed)
    }

    fn add(&self, by: By, class: Class, took: Duration, waited: Duration) {
        let total = &self.totals[by as usize][class as usize];
        let took = micros(took);
        total.times.fetch_add(1, Ordering::Relaxed);
        total.took.fetch_add(took, Ordering::Relaxed);
        total.longest.fetch_max(took, Ordering::Relaxed);
        total.waited.fetch_add(micros(waited), Ordering::Relaxed);
    }

    /// Logs the totals and starts them again, once `every` has passed since
    /// they were last logged. A hold that outlasts a minute is in the lines
    /// logged when it ends, whose `seconds` says how long they cover.
    fn log_if_due(&self) {
        let covered = {
            // Another thread is looking: it logs them.
            let Ok(mut logged) = self.logged.try_lock() else {
                return;
            };
            match *logged {
                Some(at) if at.elapsed() >= self.every => {
                    *logged = Some(Instant::now());
                    at.elapsed()
                }
                _ => return,
            }
        };
        for by in By::ALL {
            for class in Class::ALL {
                let total = &self.totals[by as usize][class as usize];
                let times = total.times.swap(0, Ordering::Relaxed);
                if times == 0 {
                    continue;
                }
                tracing::info!(
                    seconds = covered.as_secs(),
                    job = by.as_str(),
                    class = class.as_str(),
                    times,
                    took_ms = total.took.swap(0, Ordering::Relaxed) / 1000,
                    longest_ms = total.longest.swap(0, Ordering::Relaxed) / 1000,
                    waited_ms = total.waited.swap(0, Ordering::Relaxed) / 1000,
                    "tenant catalogs' connections"
                );
            }
        }
    }
}

/// One hold of a catalog's connection. Drop it after the connection is let
/// go: its drop ends the hold and logs it when it was long.
pub(crate) struct Hold {
    holds: &'static Holds,
    class: Class,
    since: Instant,
    waited: Duration,
    commit: Duration,
}

impl Hold {
    /// Runs `commit`, this hold's COMMIT, and keeps its time apart.
    pub(crate) fn commit<T>(&mut self, commit: impl FnOnce() -> T) -> T {
        let began = Instant::now();
        let done = commit();
        self.commit = began.elapsed();
        done
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let held = self.since.elapsed();
        let by = BY.get();
        if held >= self.holds.long {
            tracing::warn!(
                job = by.as_str(),
                class = self.class.as_str(),
                held_ms = micros(held) / 1000,
                commit_ms = micros(self.commit) / 1000,
                waited_ms = micros(self.waited) / 1000,
                "a tenant catalog's connection was held for long: the tenant's other requests waited"
            );
        }
        if self.holds.on.load(Ordering::Relaxed) {
            self.holds.add(
                by,
                self.class,
                held.saturating_sub(self.commit),
                self.waited,
            );
            if !self.commit.is_zero() {
                self.holds
                    .add(by, Class::Commit, self.commit, Duration::ZERO);
            }
            self.holds.log_if_due();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::tests::logged;

    /// Holds of a test's own, long from `long` and logged each `every`.
    /// They stay named here, so the leak check of a sanitizer build knows
    /// they are kept on purpose.
    pub(crate) fn holds(long: Duration, every: Duration) -> &'static Holds {
        static KEPT: Mutex<Vec<&'static Holds>> = Mutex::new(Vec::new());
        let made: &'static Holds = Box::leak(Box::new(Holds::new(long, every)));
        KEPT.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(made);
        made
    }

    const NEVER: Duration = Duration::from_secs(3600);

    #[test]
    fn a_long_hold_is_logged_with_its_job_and_class_and_no_tenant() {
        let holds = holds(Duration::ZERO, NEVER);
        let ((), text) = logged(|| {
            let _job = working(By::Recovery);
            drop(holds.got(Class::Read, Instant::now()));
        });
        assert_eq!(text.lines().count(), 1, "one line a hold: {text}");
        for part in [
            "WARN",
            "job=\"recovery\"",
            "class=\"read\"",
            "held_ms=",
            "commit_ms=0",
            "waited_ms=",
        ] {
            assert!(text.contains(part), "the line has {part}: {text}");
        }
    }

    #[test]
    fn a_short_hold_logs_nothing_and_adds_nothing_when_the_totals_are_off() {
        let holds = holds(NEVER, Duration::ZERO);
        let ((), text) = logged(|| {
            drop(holds.got(Class::Write, Instant::now()));
            holds.step(Class::WalSync, || ());
        });
        assert_eq!(text, "", "nothing is logged");
        assert!(
            holds
                .totals
                .iter()
                .flatten()
                .all(|t| t.times.load(Ordering::Relaxed) == 0),
            "no total is kept"
        );
    }

    #[test]
    fn the_totals_are_logged_by_job_and_class_and_start_again() {
        let holds = holds(NEVER, Duration::ZERO);
        holds.log_totals(true);
        let ((), text) = logged(|| {
            let mut hold = holds.got(Class::Write, Instant::now());
            hold.commit(|| std::thread::sleep(Duration::from_millis(3)));
            drop(hold);
        });
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "the statements and the COMMIT: {text}");
        assert!(
            lines[0].contains("job=\"request\" class=\"write\" times=1"),
            "the statements: {text}"
        );
        assert!(
            lines[1].contains("class=\"commit\" times=1") && !lines[1].contains("took_ms=0"),
            "the COMMIT, with its time: {text}"
        );
        let ((), text) = logged(|| holds.step(Class::ObjectWrite, || ()));
        assert_eq!(text.lines().count(), 1, "the totals started again: {text}");
        assert!(text.contains("class=\"object write\""), "{text}");
    }

    #[test]
    fn the_totals_wait_for_their_minute() {
        let holds = holds(NEVER, NEVER);
        holds.log_totals(true);
        let ((), text) = logged(|| drop(holds.got(Class::Read, Instant::now())));
        assert_eq!(text, "", "no line before the time");
        assert_eq!(
            holds.times(By::Request, Class::Read),
            1,
            "and the hold is kept for it"
        );
    }

    #[test]
    fn a_turn_is_refused_once_the_limit_passes_and_given_after() {
        let turn = Turn::default();
        let held = turn.take().expect("free");
        std::thread::scope(|t| {
            let refused = t.spawn(|| {
                let until = Instant::now() + Duration::from_millis(30);
                waiting_until(until, || turn.take().is_none() && Instant::now() >= until)
            });
            assert!(
                refused.join().expect("ends"),
                "refused, and not before its limit"
            );
        });
        drop(held);
        let past = Instant::now();
        assert!(
            waiting_until(past, || turn.take().is_some()),
            "a free turn is given whatever the limit"
        );
        assert_eq!(UNTIL.get(), None, "the thread's limit is put back");
    }

    #[test]
    fn a_turn_without_a_limit_waits_until_it_is_free() {
        let turn = Turn::default();
        let held = turn.take().expect("free");
        std::thread::scope(|t| {
            let waiting = t.spawn(|| turn.take().is_some());
            std::thread::sleep(Duration::from_millis(30));
            assert!(!waiting.is_finished(), "it waits while the turn is held");
            drop(held);
            assert!(waiting.join().expect("ends"), "and gets it");
        });
    }

    #[test]
    fn a_job_inside_a_job_gives_the_thread_back() {
        let sweep = working(By::Sweep);
        drop(working(By::Recovery));
        assert_eq!(BY.get(), By::Sweep, "the recovery inside it ended");
        drop(sweep);
        assert_eq!(BY.get(), By::Request, "no job is left");
    }
}
