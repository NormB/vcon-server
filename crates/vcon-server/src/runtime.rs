// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The async runtimes of the long-lived commands, with a bounded number of
//! threads.
//!
//! The server locks all of its memory (`envelope::lock_all_memory`), so each
//! thread's stack counts against the lock limit for as long as the thread
//! lives. Tokio's defaults are one worker for each CPU and up to 512 threads
//! for blocking work, and `serve` runs every catalog and file call on those
//! blocking threads: a burst of slow calls grew a server to 249 threads
//! (measured 2026-11-27, not re-measured). Every runtime here is built by [`build`], with the bound its
//! caller gives.

use std::io;
use std::num::NonZeroUsize;

/// How many threads a runtime may run: its async workers, and at most
/// `blocking` threads for blocking work. A blocking call that finds every
/// blocking thread busy waits in the runtime's queue for one to be free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Threads {
    /// The async workers, started with the runtime.
    pub workers: NonZeroUsize,
    /// The most threads for blocking work at once, started as needed.
    pub blocking: NonZeroUsize,
}

/// The most async workers `serve` starts unless `limits.workers` says: one
/// for each CPU up to this many. At 256 clients, 4 workers stored as many
/// vCons a second as 14 did (measured 2026-11-27, not re-measured;
/// website/content/docs/scale.md).
pub const WORKERS_DEFAULT_MOST: NonZeroUsize = NonZeroUsize::new(16).expect("above 0");

/// `serve`'s blocking threads unless `limits.blocking_threads` says: the
/// smallest bound whose stores a second at 256 clients stayed within the
/// spread of two unbounded runs, in a sweep of 32, 64, 128 and 512
/// (measured 2026-11-27, not re-measured; website/content/docs/scale.md).
pub const BLOCKING_DEFAULT: NonZeroUsize = NonZeroUsize::new(128).expect("above 0");

/// The most `limits.workers` and `limits.blocking_threads` may each be set
/// to: tokio's own default for blocking threads is 512, and a mistyped
/// number must not ask for millions of locked stacks.
pub const THREADS_MAX: usize = 1024;

/// `vcon-server mcp`: one agent's requests, forwarded over HTTPS. Its
/// blocking threads resolve the server's name.
pub const MCP_STDIO: Threads = fixed(2, 4);

/// `vcon-server fleet inventory`: up to 64 servers asked at once, each
/// name resolved on a blocking thread.
pub const FLEET_PULL: Threads = fixed(2, 16);

/// The S3 client's own runtime, beside the caller's: its blocking threads
/// resolve the bucket's name for each new connection.
pub const S3_CLIENT: Threads = fixed(2, 8);

/// The PostgreSQL catalog's own runtime: its blocking threads resolve the
/// database's names for each new connection.
pub const POSTGRES_CLIENT: Threads = fixed(2, 8);

/// A key backend's client's own runtime (a transit engine's): its one
/// blocking thread resolves the service's name for each new connection.
pub const KEY_BACKEND_CLIENT: Threads = fixed(1, 1);

const fn fixed(workers: usize, blocking: usize) -> Threads {
    Threads {
        workers: NonZeroUsize::new(workers).expect("above 0"),
        blocking: NonZeroUsize::new(blocking).expect("above 0"),
    }
}

/// `serve`'s workers unless configured, on a host with `cpus` CPUs.
#[must_use]
pub fn default_workers(cpus: NonZeroUsize) -> NonZeroUsize {
    cpus.min(WORKERS_DEFAULT_MOST)
}

/// `serve`'s threads unless configured, on this host.
#[must_use]
pub fn serve_default() -> Threads {
    let cpus = std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    Threads {
        workers: default_workers(cpus),
        blocking: BLOCKING_DEFAULT,
    }
}

/// The most malloc arenas the binary lets glibc make, the main one counted,
/// unless the operator set `MALLOC_ARENA_MAX` or `glibc.malloc.arena_max`.
/// glibc's own limit is 8 for each CPU, and each arena past the main one
/// reserves 64 MiB, which the memory lock counts: 2.21 GB of a server's
/// 2.34 GB locked at 8 clients, and 7.2 of 7.8 GB at 256 (measured
/// 2026-11-27, not re-measured).
pub const MALLOC_ARENAS: i32 = 2;

/// Whether the operator chose the arena limit, from `MALLOC_ARENA_MAX` and
/// `GLIBC_TUNABLES` as the process got them: glibc read them at start.
#[must_use]
pub fn operator_set_arenas(
    malloc_arena_max: Option<&std::ffi::OsStr>,
    tunables: Option<&std::ffi::OsStr>,
) -> bool {
    malloc_arena_max.is_some()
        || tunables.is_some_and(|tunables| {
            tunables
                .to_string_lossy()
                .split(':')
                .any(|tunable| tunable.starts_with("glibc.malloc.arena_max="))
        })
}

/// Limits glibc's malloc to `arenas` arenas. Call it before the process
/// starts a thread: an arena already made stays. Returns whether the
/// allocator took the limit: false where the C library is not glibc.
#[must_use]
#[allow(unsafe_code, reason = "glibc's malloc is set through C alone")]
pub fn limit_malloc_arenas(arenas: i32) -> bool {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: mallopt takes two integers; glibc checks the value.
        unsafe { libc::mallopt(libc::M_ARENA_MAX, arenas) == 1 }
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        let _ = arenas;
        false
    }
}

/// Limits malloc to [`MALLOC_ARENAS`] arenas unless the operator chose a
/// limit ([`operator_set_arenas`]). The binary calls it first, before any
/// thread starts. Returns whether the limit was set here.
#[must_use]
pub fn limit_malloc_arenas_unless_set() -> bool {
    !operator_set_arenas(
        std::env::var_os("MALLOC_ARENA_MAX").as_deref(),
        std::env::var_os("GLIBC_TUNABLES").as_deref(),
    ) && limit_malloc_arenas(MALLOC_ARENAS)
}

/// This host's name as the system gives it, or none when it does not.
#[cfg(any(feature = "fleet", feature = "postgres"))]
#[allow(unsafe_code, reason = "rustix cannot say that the call failed")]
pub(crate) fn host_name() -> Option<Vec<u8>> {
    // Linux takes names of at most 64 bytes, so the NUL always fits.
    let mut name = [0u8; 256];
    // SAFETY: the pointer and the length are those of `name`, which
    // gethostname writes at most that many bytes into.
    let done = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) };
    if done != 0 {
        return None;
    }
    let name = std::ffi::CStr::from_bytes_until_nul(&name).ok()?;
    Some(name.to_bytes().to_vec())
}

/// A multi-threaded runtime with every driver on, whose threads are named
/// `name` and are never more than `threads` allows.
///
/// # Errors
///
/// The error the runtime gives when it cannot start, for example when a
/// thread cannot be made.
pub fn build(threads: Threads, name: &str) -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads.workers.get())
        .max_blocking_threads(threads.blocking.get())
        .thread_name(name)
        .enable_all()
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(value: usize) -> NonZeroUsize {
        NonZeroUsize::new(value).expect("above 0")
    }

    // Success.

    #[test]
    fn a_host_with_fewer_cpus_than_the_most_gets_one_worker_for_each() {
        for cpus in [2, 4, 14] {
            assert_eq!(default_workers(n(cpus)), n(cpus), "{cpus} CPUs");
        }
    }

    #[test]
    fn a_host_with_more_cpus_than_the_most_gets_the_most() {
        for cpus in [17, 64, 192] {
            assert_eq!(default_workers(n(cpus)), n(16), "{cpus} CPUs");
        }
    }

    #[test]
    fn serve_blocks_on_at_most_128_threads_unless_told() {
        assert_eq!(serve_default().blocking, n(128), "the measured default");
    }

    // Failure.

    #[test]
    fn a_host_whose_cpus_cannot_be_read_still_gets_at_least_one_worker() {
        // available_parallelism's error falls back to one CPU.
        assert_eq!(default_workers(NonZeroUsize::MIN), n(1), "one worker");
    }

    #[test]
    fn the_default_workers_never_pass_the_most_threads_a_key_takes() {
        assert!(
            default_workers(NonZeroUsize::MAX).get() <= THREADS_MAX,
            "a default the configuration would refuse"
        );
    }

    #[test]
    fn the_default_blocking_threads_are_within_the_bound_a_key_takes() {
        assert!(
            BLOCKING_DEFAULT.get() <= THREADS_MAX,
            "a default the configuration would refuse"
        );
    }

    // Edge.

    #[test]
    fn a_host_with_exactly_the_most_cpus_gets_one_worker_for_each() {
        assert_eq!(default_workers(n(16)), n(16), "16 CPUs");
    }

    #[test]
    fn a_host_of_one_cpu_gets_one_worker() {
        assert_eq!(default_workers(n(1)), n(1), "1 CPU");
    }

    #[test]
    fn this_hosts_default_is_its_cpus_up_to_the_most() {
        let cpus = std::thread::available_parallelism().expect("this host's CPUs");
        assert_eq!(
            serve_default().workers.get(),
            cpus.get().min(16),
            "the default on this host"
        );
    }

    /// A key backend's client runs at most 2 threads, which the
    /// locked-memory formula counts (operations.md and
    /// bound-open-tenants.md).
    #[test]
    fn the_key_backend_client_runtime_is_at_most_the_2_threads_the_formula_counts() {
        assert_eq!(
            KEY_BACKEND_CLIENT.workers.get() + KEY_BACKEND_CLIENT.blocking.get(),
            2,
            "workers and blocking threads"
        );
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../website/content/docs");
        for page in ["operations.md", "bound-open-tenants.md"] {
            let text = std::fs::read_to_string(format!("{root}/{page}")).expect("the page");
            assert!(
                text.split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .contains("1 worker and at most 1 blocking thread"),
                "{page} states the key backend client's bound"
            );
        }
    }

    /// The S3 and PostgreSQL clients' runtimes are at most 10 threads each,
    /// which the locked-memory formula counts (operations.md and
    /// bound-open-tenants.md); before, it counted neither.
    #[test]
    fn each_client_runtime_is_at_most_the_10_threads_the_formula_counts() {
        for (name, threads) in [("S3", S3_CLIENT), ("PostgreSQL", POSTGRES_CLIENT)] {
            assert_eq!(
                threads.workers.get() + threads.blocking.get(),
                10,
                "{name}: workers and blocking threads"
            );
        }
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../website/content/docs");
        for page in ["operations.md", "bound-open-tenants.md"] {
            let text = std::fs::read_to_string(format!("{root}/{page}")).expect("the page");
            assert!(
                text.contains("at most 8 blocking threads"),
                "{page} states the clients' bound"
            );
        }
    }
}
