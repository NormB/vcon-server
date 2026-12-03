//! Time, behind an interface so tests can set it.

use time::OffsetDateTime;

/// Where the server gets the time.
pub trait Clock: Send + Sync {
    /// The time now, in UTC.
    fn now(&self) -> OffsetDateTime;
}

/// A time as the catalogs keep it: nanoseconds since the Unix epoch.
pub(crate) fn nanos(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos()).expect("a time before 2262")
}

/// A time the catalogs kept as `nanos` wrote it, or None if it is out of
/// range.
pub(crate) fn from_nanos(at: i64) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(at)).ok()
}

/// The system's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> OffsetDateTime {
        if diag::clock() {
            return diag::now();
        }
        OffsetDateTime::now_utc()
    }
}

/// DIAGNOSTIC ONLY: the LIST-IR-RUN-SPREAD scratch pull request, closed
/// unmerged. `VCON_DIAG_CLOCK` makes the clock start at a fixed time and
/// step 1 microsecond a reading (its timestamp is the key's creation too, so
/// the key is current); `VCON_DIAG_IDS` makes the ids and the
/// request id a fixed sequence; `VCON_DIAG_LOG` drops the log's time.
pub mod diag {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};

    use time::OffsetDateTime;

    fn on(name: &str, cell: &'static OnceLock<bool>) -> bool {
        *cell.get_or_init(|| std::env::var_os(name).is_some())
    }

    /// Whether the clock is the fixed one.
    #[must_use]
    pub fn clock() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        on("VCON_DIAG_CLOCK", &ON)
    }

    /// Whether the ids are the fixed sequence.
    #[must_use]
    pub fn ids() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        on("VCON_DIAG_IDS", &ON)
    }

    /// Whether the log's lines carry no time.
    #[must_use]
    pub fn log() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        on("VCON_DIAG_LOG", &ON)
    }

    static TICK: AtomicU64 = AtomicU64::new(0);

    /// The fixed clock's next reading.
    pub(crate) fn now() -> OffsetDateTime {
        let n = TICK.fetch_add(1, Ordering::Relaxed);
        // 2026-10-25T12:34:56.123456789Z: every field two digits, a
        // fraction of nine, so no reading's text is padded.
        OffsetDateTime::from_unix_timestamp_nanos(1_792_931_696_123_456_789 + i128::from(n) * 1000)
            .expect("a time before 2262")
    }

    static DRAW: AtomicU64 = AtomicU64::new(0x5eed);

    /// Fills `bytes` from the fixed sequence (SplitMix64).
    pub fn fill(bytes: &mut [u8]) {
        for chunk in bytes.chunks_mut(8) {
            let mut z = DRAW
                .fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed)
                .wrapping_add(0x9e37_79b9_7f4a_7c15);
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^= z >> 31;
            chunk.copy_from_slice(&z.to_be_bytes()[..chunk.len()]);
        }
    }
}

#[cfg(test)]
pub(crate) use manual::ManualClock;

#[cfg(test)]
mod manual {
    use std::sync::Mutex;

    use time::OffsetDateTime;

    use super::Clock;

    /// A clock that stands still until a test moves it.
    pub(crate) struct ManualClock(Mutex<OffsetDateTime>);

    impl ManualClock {
        pub(crate) fn at(now: OffsetDateTime) -> ManualClock {
            ManualClock(Mutex::new(now))
        }

        pub(crate) fn set(&self, now: OffsetDateTime) {
            *self.0.lock().expect("clock") = now;
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> OffsetDateTime {
            *self.0.lock().expect("clock")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_clock_is_close_to_now() {
        let before = OffsetDateTime::now_utc();
        let now = SystemClock.now();
        let after = OffsetDateTime::now_utc();
        assert!(
            before <= now && now <= after,
            "the system clock reads the time now: {before} <= {now} <= {after}"
        );
        assert!(
            now.offset().is_utc(),
            "the trait promises UTC, and comparing instants alone cannot tell"
        );
    }
}
