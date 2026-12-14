// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
use std::collections::HashSet;

use time::OffsetDateTime;

use super::{BUILT, Draws, FIXED_NANOS, Stream, fixed_now, notice, reading, replace};
use crate::clock::{Clock, SystemClock};
use crate::ids::{FileId, KeyId, TenantId, UserId, VersionId};

const ALL: [Stream; 6] = [
    Stream::Key,
    Stream::Tenant,
    Stream::User,
    Stream::Version,
    Stream::File,
    Stream::Request,
];

fn draw(draws: &Draws, stream: Stream) -> [u8; 16] {
    let mut bytes = [0; 16];
    replace(true, draws, stream, &mut bytes);
    bytes
}

// The fixed time.

#[test]
fn success_the_fixed_time_is_2026_10_25_12_34_56_123456789() {
    let at = fixed_now();
    assert_eq!(
        (at.year(), u8::from(at.month()), at.day()),
        (2026, 10, 25),
        "the date"
    );
    assert_eq!(
        (at.hour(), at.minute(), at.second(), at.nanosecond()),
        (12, 34, 56, 123_456_789),
        "the time of day"
    );
    assert_eq!(at.offset(), time::UtcOffset::UTC, "in UTC");
    assert_eq!(at.unix_timestamp_nanos(), FIXED_NANOS, "FIXED_NANOS");
}

#[test]
fn success_no_field_of_the_fixed_time_is_padded() {
    let at = fixed_now();
    for (name, value) in [
        ("month", u32::from(u8::from(at.month()))),
        ("day", u32::from(at.day())),
        ("hour", u32::from(at.hour())),
        ("minute", u32::from(at.minute())),
        ("second", u32::from(at.second())),
    ] {
        assert!(
            (10..100).contains(&value),
            "{name} {value} has two digits: no zero is padded"
        );
    }
    let fraction = at.nanosecond();
    assert!(
        fraction >= 100_000_000,
        "the fraction {fraction} has nine digits: no zero is padded"
    );
    assert_ne!(
        fraction % 10,
        0,
        "the fraction {fraction} ends in no zero: none is trimmed"
    );
}

#[test]
fn success_the_fixed_clock_reads_one_time_always() {
    let first = fixed_now();
    for _ in 0..1000 {
        assert_eq!(fixed_now(), first, "every reading is the same");
    }
}

#[test]
fn success_a_measurement_builds_clock_reads_the_fixed_time() {
    assert_eq!(reading(true), fixed_now(), "built: the fixed time");
}

#[test]
fn failure_another_builds_clock_reads_the_systems_time() {
    let before = OffsetDateTime::now_utc();
    let got = reading(false);
    let after = OffsetDateTime::now_utc();
    assert!(
        before <= got && got <= after,
        "not built: the system's time ({before} <= {got} <= {after})"
    );
    assert_ne!(got, fixed_now(), "not the fixed time");
}

// The sequences.

#[test]
fn success_two_fresh_sequences_give_the_same_ids() {
    let (a, b) = (Draws::new(), Draws::new());
    for stream in ALL {
        for n in 0..100 {
            assert_eq!(
                draw(&a, stream),
                draw(&b, stream),
                "draw {n} of {stream:?} is the same in two runs"
            );
        }
    }
}

#[test]
fn success_a_sequence_never_repeats_an_id_in_10000_draws() {
    let draws = Draws::new();
    let seen: HashSet<[u8; 16]> = (0..10_000).map(|_| draw(&draws, Stream::Version)).collect();
    assert_eq!(seen.len(), 10_000, "every version id is new");
}

#[test]
fn success_each_kind_of_id_has_its_own_sequence() {
    let draws = Draws::new();
    let firsts: HashSet<[u8; 16]> = ALL.iter().map(|s| draw(&draws, *s)).collect();
    assert_eq!(firsts.len(), ALL.len(), "the first draws of the six differ");
}

#[test]
fn success_draws_of_one_kind_do_not_move_another() {
    let (quiet, busy) = (Draws::new(), Draws::new());
    for _ in 0..37 {
        draw(&busy, Stream::Request);
        draw(&busy, Stream::Tenant);
    }
    for n in 0..10 {
        assert_eq!(
            draw(&busy, Stream::Version),
            draw(&quiet, Stream::Version),
            "version draw {n} is the same after other kinds were drawn"
        );
    }
}

#[test]
fn success_every_byte_position_of_an_id_varies() {
    let draws = Draws::new();
    let ids: Vec<[u8; 16]> = (0..256).map(|_| draw(&draws, Stream::Version)).collect();
    for position in 0..16 {
        let values: HashSet<u8> = ids.iter().map(|id| id[position]).collect();
        assert!(
            values.len() > 100,
            "byte {position} takes {} values over 256 ids",
            values.len()
        );
    }
}

#[test]
fn edge_a_fill_of_a_length_not_a_multiple_of_eight_fills_every_byte() {
    let draws = Draws::new();
    let mut seen = [false; 5];
    for _ in 0..64 {
        let mut bytes = [0u8; 5];
        replace(true, &draws, Stream::Key, &mut bytes);
        for (seen, byte) in seen.iter_mut().zip(bytes) {
            *seen |= byte != 0;
        }
    }
    assert_eq!(seen, [true; 5], "each of the 5 bytes is written");
}

#[test]
fn edge_a_fill_of_no_bytes_draws_nothing() {
    let (a, b) = (Draws::new(), Draws::new());
    let mut none: [u8; 0] = [];
    replace(true, &a, Stream::Version, &mut none);
    assert_eq!(
        draw(&a, Stream::Version),
        draw(&b, Stream::Version),
        "an empty fill takes no draw"
    );
}

#[test]
fn edge_concurrent_draws_never_hand_out_one_id_twice() {
    let draws = Draws::new();
    let all: Vec<[u8; 16]> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    (0..1000)
                        .map(|_| draw(&draws, Stream::Version))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("a drawing thread"))
            .collect()
    });
    let unique: HashSet<_> = all.iter().collect();
    assert_eq!(unique.len(), 4000, "4 threads x 1000 draws, all different");
}

#[test]
fn success_a_measurement_build_replaces_the_random_bytes() {
    let (draws, fresh) = (Draws::new(), Draws::new());
    let mut bytes = [0xab; 16];
    replace(true, &draws, Stream::Version, &mut bytes);
    assert_eq!(
        bytes,
        draw(&fresh, Stream::Version),
        "built: the sequence's id"
    );
}

#[test]
fn failure_another_build_keeps_the_random_bytes() {
    let (draws, fresh) = (Draws::new(), Draws::new());
    let mut bytes = [0xab; 16];
    replace(false, &draws, Stream::Version, &mut bytes);
    assert_eq!(bytes, [0xab; 16], "not built: the bytes as drawn");
    assert_eq!(
        draw(&draws, Stream::Version),
        draw(&fresh, Stream::Version),
        "and the sequence did not move"
    );
}

// This build: a test build is never the measurement build, so the server
// these tests run has the system's clock and random ids.

#[test]
fn failure_a_test_build_is_not_the_measurement_build() {
    // BUILT is a constant of the build; black_box keeps the check a check.
    assert!(
        !std::hint::black_box(BUILT),
        "only perf_gate.py build passes --cfg vcon_perf_inputs"
    );
    assert_eq!(notice(BUILT), None, "and it logs no warning");
}

#[test]
fn failure_the_system_clock_reads_the_systems_time_here() {
    let before = OffsetDateTime::now_utc();
    let got = SystemClock.now();
    let after = OffsetDateTime::now_utc();
    assert!(
        before <= got && got <= after,
        "SystemClock: {before} <= {got} <= {after}"
    );
}

#[test]
fn failure_ids_are_random_here() {
    let fixed = Draws::new();
    let sequence: HashSet<[u8; 16]> = (0..256).map(|_| draw(&fixed, Stream::Version)).collect();
    let made: HashSet<[u8; 16]> = (0..256).map(|_| VersionId::generate().0).collect();
    assert_eq!(made.len(), 256, "256 new version ids, all different");
    assert!(
        made.is_disjoint(&sequence),
        "none is one of the fixed sequence's"
    );
    let fresh = Draws::new();
    assert_ne!(
        TenantId::generate().0,
        draw(&fresh, Stream::Tenant),
        "tenant id"
    );
    assert_ne!(UserId::generate().0, draw(&fresh, Stream::User), "user id");
    assert_ne!(FileId::generate().0, draw(&fresh, Stream::File), "file id");
    assert_ne!(
        KeyId::generate().0[..],
        draw(&fresh, Stream::Key)[..8],
        "key id"
    );
}

#[test]
fn success_a_measurement_build_says_so_when_it_serves() {
    let text = notice(true).expect("built: a warning");
    for word in ["measurement build", "fixed", "clock", "ids", "never"] {
        assert!(text.contains(word), "the warning names {word:?}: {text}");
    }
}

#[test]
fn failure_another_build_says_nothing() {
    assert_eq!(notice(false), None, "not built: no warning");
}
