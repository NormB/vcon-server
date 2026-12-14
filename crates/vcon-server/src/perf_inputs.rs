// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The fixed inputs of the performance gate's measurement build.
//!
//! The gate (scripts/perf_gate.py) counts the instructions, syscalls and
//! heap blocks a create, a read and a list page cost. Those counts followed
//! values that change from run to run (backlog LIST-IR-RUN-SPREAD,
//! measured on CI, scratch pull request #334):
//!
//! - the clock: a list page writes 200 times; each field of a time
//!   under 10 (an hour of 08, a minute of 05) is padded with a zero, and
//!   each pad character goes through serde_json's escaping on its own, so a
//!   run before 10:00 UTC counted about 0.9% more a page than one after;
//! - the random ids: a version id decides where its row goes in SQLite's
//!   b-trees, so the pages written, encrypted and hashed differ by run.
//!
//! A build made with `--cfg vcon_perf_inputs` (only `perf_gate.py build`
//! passes it) reads [`FIXED_NANOS`] from its clock every time and draws
//! each kind of id from a sequence of its own. Every other build has
//! [`BUILT`] false: the code below is compiled and tested there, but no
//! path reaches it, and no setting or variable turns it on. Keys, secrets,
//! nonces and SQLCipher's IVs stay random in every build: they change no
//! count (the page writes were equal on every runner without them fixed).

use std::sync::atomic::{AtomicU64, Ordering};

use time::OffsetDateTime;

/// Whether this is the performance gate's measurement build.
pub(crate) const BUILT: bool = cfg!(vcon_perf_inputs);

/// The one time a measurement build's clock reads, in nanoseconds since
/// the epoch: 2026-10-25T12:34:56.123456789Z. Every field has two digits
/// and the fraction nine, none of them a zero at either end, so no part of
/// its text is padded or trimmed.
pub(crate) const FIXED_NANOS: i128 = 1_792_931_696_123_456_789;

/// The fixed clock's reading. One time, not a time that steps: a reading
/// on another thread (the purge sweep at start) then changes no other.
pub(crate) fn fixed_now() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp_nanos(FIXED_NANOS).expect("a time in range")
}

/// A kind of id, each drawn from a sequence of its own, so that a draw of
/// one kind on another thread does not move the ids of another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stream {
    /// Access key ids.
    Key,
    /// Tenant ids.
    Tenant,
    /// User ids.
    User,
    /// Version ids.
    Version,
    /// File ids.
    File,
    /// The request id of the log.
    Request,
}

/// How many kinds of id there are.
const STREAMS: usize = 6;

/// The sequences, one a kind of id: SplitMix64 states.
#[derive(Debug)]
pub(crate) struct Draws([AtomicU64; STREAMS]);

impl Draws {
    /// The sequences at their start: each kind's from a state of its own.
    pub(crate) const fn new() -> Draws {
        Draws([
            AtomicU64::new(0x5eed_0000_0000_0001),
            AtomicU64::new(0x5eed_0000_0000_0002),
            AtomicU64::new(0x5eed_0000_0000_0003),
            AtomicU64::new(0x5eed_0000_0000_0004),
            AtomicU64::new(0x5eed_0000_0000_0005),
            AtomicU64::new(0x5eed_0000_0000_0006),
        ])
    }

    /// Fills `bytes` from the sequence of `stream`, eight bytes a step.
    fn fill(&self, stream: Stream, bytes: &mut [u8]) {
        let state = &self.0[stream as usize];
        for chunk in bytes.chunks_mut(8) {
            // SplitMix64: one atomic step a value, so two threads never
            // take the same one.
            let mut z = state
                .fetch_add(GOLDEN, Ordering::Relaxed)
                .wrapping_add(GOLDEN);
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^= z >> 31;
            chunk.copy_from_slice(&z.to_be_bytes()[..chunk.len()]);
        }
    }
}

/// SplitMix64's step.
const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;

/// The measurement build's sequences.
static DRAWS: Draws = Draws::new();

/// What the clock reads: the fixed time in a measurement build (`built`),
/// the system's time in any other.
pub(crate) fn reading(built: bool) -> OffsetDateTime {
    if built {
        fixed_now()
    } else {
        OffsetDateTime::now_utc()
    }
}

/// In a measurement build (`built`), replaces the random `bytes` of an id
/// with the next of `stream` in `draws`; in any other, leaves them as they
/// are.
pub(crate) fn replace(built: bool, draws: &Draws, stream: Stream, bytes: &mut [u8]) {
    if built {
        draws.fill(stream, bytes);
    }
}

/// [`replace`] with this build's flag and sequences: what an id's
/// generator calls after drawing its random bytes.
pub(crate) fn fix_if_built(stream: Stream, bytes: &mut [u8]) {
    replace(BUILT, &DRAWS, stream, bytes);
}

/// The warning a measurement build (`built`) logs when it starts serving;
/// None in any other.
pub(crate) fn notice(built: bool) -> Option<&'static str> {
    built.then_some(
        "this is the performance gate's measurement build: its clock is fixed and its ids are \
         a fixed sequence; never serve with it",
    )
}

#[cfg(test)]
mod tests;
