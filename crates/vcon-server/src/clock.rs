// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Time, behind an interface so tests can set it.

use time::OffsetDateTime;

/// Where the server gets the time.
pub trait Clock: Send + Sync {
    /// The time now, in UTC.
    fn now(&self) -> OffsetDateTime;
}

/// A time as the catalogs keep it: nanoseconds since the Unix epoch. For a
/// time this process or the catalog's clock gave; one that came from
/// outside, in a vCon or an argument, may be past what 64 bits hold and
/// goes through [`nanos_of`] or [`nanos_within`].
pub(crate) fn nanos(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos()).expect("a time before 2262")
}

/// [`nanos`] of a time from outside: None when it is before 1677 or after
/// 2262, which 64 bits of nanoseconds do not hold.
pub(crate) fn nanos_of(at: OffsetDateTime) -> Option<i64> {
    i64::try_from(at.unix_timestamp_nanos()).ok()
}

/// [`nanos`] of a time from outside that bounds a range of stored times: a
/// bound past either end of what 64 bits hold says the same of every
/// stored time as that end does, so it is taken as that end.
pub(crate) fn nanos_within(at: OffsetDateTime) -> i64 {
    let held = at
        .unix_timestamp_nanos()
        .clamp(i128::from(i64::MIN), i128::from(i64::MAX));
    i64::try_from(held).expect("clamped to an i64")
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
    /// The system's time; in the performance gate's measurement build
    /// only, one fixed time (crate::perf_inputs).
    fn now(&self) -> OffsetDateTime {
        crate::perf_inputs::reading(crate::perf_inputs::BUILT)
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
