// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A digest of the answers a phase received: each answer's `ETag` and
//! body, hashed (64-bit FNV-1a) and summed, so the digest does not depend
//! on the order the answers came in (several clients) and an answer
//! received twice counts twice. The performance gate runs each workload
//! twice and refuses two digests that differ: the server's inputs were
//! not fixed (scripts/perf_gate.py, LIST-IR-RUN-SPREAD).

use std::sync::atomic::{AtomicU64, Ordering};

/// The digest of a phase's answers.
#[derive(Debug, Default)]
pub struct Answers(AtomicU64);

impl Answers {
    /// The digest of no answer.
    #[must_use]
    pub const fn new() -> Answers {
        Answers(AtomicU64::new(0))
    }

    /// Adds one answer: its `ETag` (None when it has none) and its body.
    pub fn add(&self, etag: Option<&[u8]>, body: &[u8]) {
        self.0.fetch_add(hash(etag, body), Ordering::Relaxed);
    }

    /// The digest so far.
    #[must_use]
    pub fn value(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// One answer's hash: a byte that says whether it has an `ETag`, the tag's
/// length (8 bytes) and the tag, then the body.
#[must_use]
pub fn hash(etag: Option<&[u8]>, body: &[u8]) -> u64 {
    match etag {
        None => fnv1a(&[&[0], body]),
        Some(tag) => fnv1a(&[&[1], &(tag.len() as u64).to_be_bytes(), tag, body]),
    }
}

/// 64-bit FNV-1a of `parts`, one after another.
#[must_use]
pub fn fnv1a(parts: &[&[u8]]) -> u64 {
    parts
        .iter()
        .flat_map(|part| part.iter())
        .fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

#[cfg(test)]
mod tests {
    use super::{Answers, fnv1a, hash};

    #[test]
    fn success_fnv1a_gives_the_published_values() {
        assert_eq!(fnv1a(&[b""]), 0xcbf2_9ce4_8422_2325, "the empty string");
        assert_eq!(fnv1a(&[b"a"]), 0xaf63_dc4c_8601_ec8c, "\"a\"");
        assert_eq!(fnv1a(&[b"foobar"]), 0x85944171f73967e8, "\"foobar\"");
    }

    #[test]
    fn success_fnv1a_of_parts_is_that_of_the_parts_joined() {
        assert_eq!(fnv1a(&[b"foo", b"bar"]), fnv1a(&[b"foobar"]), "parts join");
    }

    #[test]
    fn edge_no_answer_is_zero() {
        assert_eq!(Answers::new().value(), 0, "nothing added");
    }

    #[test]
    fn success_the_order_of_the_answers_does_not_matter() {
        let (a, b) = (Answers::new(), Answers::new());
        a.add(Some(b"\"1\""), b"one");
        a.add(None, b"two");
        b.add(None, b"two");
        b.add(Some(b"\"1\""), b"one");
        assert_eq!(a.value(), b.value(), "two orders, one digest");
        assert_ne!(a.value(), 0, "and not the empty digest");
    }

    #[test]
    fn success_an_answer_received_twice_counts_twice() {
        let (once, twice) = (Answers::new(), Answers::new());
        once.add(None, b"page");
        twice.add(None, b"page");
        twice.add(None, b"page");
        assert_ne!(once.value(), twice.value(), "a repeat is not lost");
        assert_ne!(twice.value(), 0, "nor does it cancel itself");
    }

    #[test]
    fn failure_another_body_gives_another_digest() {
        let (a, b) = (Answers::new(), Answers::new());
        a.add(None, b"{\"stored_at\":\"2026-10-25T12:34:56.123456789Z\"}");
        b.add(None, b"{\"stored_at\":\"2026-10-25T12:34:56.123456788Z\"}");
        assert_ne!(a.value(), b.value(), "one digit apart");
    }

    #[test]
    fn failure_another_etag_gives_another_digest() {
        assert_ne!(
            hash(Some(b"\"aa\""), b""),
            hash(Some(b"\"ab\""), b""),
            "a version id apart"
        );
    }

    #[test]
    fn edge_no_etag_and_an_empty_etag_differ() {
        assert_ne!(
            hash(None, b"x"),
            hash(Some(b""), b"x"),
            "absent is not empty"
        );
    }

    #[test]
    fn edge_the_tag_and_the_body_do_not_run_together() {
        assert_ne!(
            hash(Some(b"ab"), b"c"),
            hash(Some(b"a"), b"bc"),
            "the tag's length is in the hash"
        );
    }

    #[test]
    fn success_a_digest_is_the_sum_of_its_answers_hashes() {
        let a = Answers::new();
        a.add(Some(b"t"), b"x");
        a.add(None, b"y");
        assert_eq!(
            a.value(),
            hash(Some(b"t"), b"x").wrapping_add(hash(None, b"y")),
            "the wrapping sum"
        );
    }

    #[test]
    fn edge_answers_added_by_several_threads_give_the_sequential_digest() {
        let (shared, alone) = (Answers::new(), Answers::new());
        std::thread::scope(|scope| {
            for t in 0..4u8 {
                let shared = &shared;
                scope.spawn(move || {
                    for i in 0..250u8 {
                        shared.add(None, &[t, i]);
                    }
                });
            }
        });
        for t in 0..4u8 {
            for i in 0..250u8 {
                alone.add(None, &[t, i]);
            }
        }
        assert_eq!(shared.value(), alone.value(), "4 threads, one digest");
    }
}
