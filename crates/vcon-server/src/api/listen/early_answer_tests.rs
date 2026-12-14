// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The early-answer rule and the drain, driven by their arguments.

use std::collections::VecDeque;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody};

use super::{AfterAnswer, Drained, after_answer, content_length, drain, is_continue};

const MOST: u64 = 1024;

// The rule: success.

#[test]
fn nothing_left_keeps_the_connection() {
    for (expects_continue, declared) in [
        (false, None),
        (true, None),
        (false, Some(10)),
        (false, Some(MOST + 1)),
    ] {
        assert_eq!(
            after_answer(false, expects_continue, declared, MOST),
            AfterAnswer::Keep,
            "continue {expects_continue}, declared {declared:?}: a body read whole, or none"
        );
    }
}

#[test]
fn a_rest_within_the_bound_is_drained() {
    for declared in [None, Some(1), Some(MOST)] {
        assert_eq!(
            after_answer(true, false, declared, MOST),
            AfterAnswer::CloseAndDrain,
            "declared {declared:?}"
        );
    }
}

#[test]
fn a_chunked_rest_is_drained_up_to_the_bound() {
    assert_eq!(
        after_answer(true, false, None, MOST),
        AfterAnswer::CloseAndDrain,
        "no declared length: read until the bound"
    );
}

// The rule: refusals of the drain.

#[test]
fn a_rest_declared_over_the_bound_is_not_read() {
    for declared in [MOST + 1, u64::MAX] {
        assert_eq!(
            after_answer(true, false, Some(declared), MOST),
            AfterAnswer::Close,
            "declared {declared}"
        );
    }
}

#[test]
fn a_request_waiting_to_continue_is_not_read() {
    for declared in [None, Some(1), Some(MOST), Some(MOST + 1)] {
        assert_eq!(
            after_answer(true, true, declared, MOST),
            AfterAnswer::Close,
            "declared {declared:?}: the client sends nothing until told"
        );
    }
}

// The rule: edges.

#[test]
fn the_bound_itself_is_drained_and_one_more_is_not() {
    assert_eq!(
        after_answer(true, false, Some(MOST), MOST),
        AfterAnswer::CloseAndDrain,
        "at the bound"
    );
    assert_eq!(
        after_answer(true, false, Some(MOST + 1), MOST),
        AfterAnswer::Close,
        "one past it"
    );
}

#[test]
fn a_bound_of_zero_drains_only_an_empty_rest() {
    assert_eq!(
        after_answer(true, false, Some(0), 0),
        AfterAnswer::CloseAndDrain,
        "nothing to read"
    );
    assert_eq!(
        after_answer(true, false, Some(1), 0),
        AfterAnswer::Close,
        "one byte is over"
    );
}

#[test]
fn expect_continue_is_read_as_its_one_value() {
    for value in [
        &b"100-continue"[..],
        b"100-Continue",
        b" 100-continue ",
        b"100-CONTINUE\t",
    ] {
        assert!(is_continue(value), "{:?}", String::from_utf8_lossy(value));
    }
    for value in [
        &b""[..],
        b"100",
        b"continue",
        b"100-continue, x",
        b"200-continue",
    ] {
        assert!(!is_continue(value), "{:?}", String::from_utf8_lossy(value));
    }
}

#[test]
fn a_content_length_is_one_number() {
    assert_eq!(content_length(b"0"), Some(0), "zero");
    assert_eq!(
        content_length(b" 1048576 "),
        Some(1_048_576),
        "spaces around it"
    );
    assert_eq!(
        content_length(b"18446744073709551615"),
        Some(u64::MAX),
        "the largest"
    );
    for value in [
        &b""[..],
        b"-1",
        b"1,2",
        b"0x10",
        b"18446744073709551616",
        b"\xff",
    ] {
        assert_eq!(
            content_length(value),
            None,
            "{:?}",
            String::from_utf8_lossy(value)
        );
    }
}

// The drain.

/// A body that gives `chunks` in turn, then ends; or, when `stall`, never
/// gives anything more.
struct Chunks {
    chunks: VecDeque<Result<Bytes, std::io::Error>>,
    stall: bool,
}

impl HttpBody for Chunks {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, std::io::Error>>> {
        match self.chunks.pop_front() {
            Some(chunk) => Poll::Ready(Some(chunk.map(http_body::Frame::data))),
            // A body that stalls is never woken: as a peer that sends no
            // more.
            None if self.stall => Poll::Pending,
            None => Poll::Ready(None),
        }
    }
}

fn body_of(chunks: Vec<Result<Bytes, std::io::Error>>) -> Body {
    Body::new(Chunks {
        chunks: chunks.into(),
        stall: false,
    })
}

#[tokio::test]
async fn a_rest_within_the_bound_is_read_to_its_end() {
    let body = body_of(vec![
        Ok(Bytes::from(vec![0; 600])),
        Ok(Bytes::from(vec![0; 424])),
    ]);
    assert_eq!(
        drain(body, MOST, Duration::from_secs(20)).await,
        Drained::Ended(MOST),
        "1024 bytes read and dropped"
    );
}

#[tokio::test]
async fn an_empty_rest_ends_at_once() {
    assert_eq!(
        drain(Body::empty(), MOST, Duration::from_secs(20)).await,
        Drained::Ended(0),
        "nothing to read"
    );
}

#[tokio::test]
async fn a_rest_past_the_bound_stops_the_drain() {
    let body = body_of(vec![
        Ok(Bytes::from(vec![0; 1000])),
        Ok(Bytes::from(vec![0; 25])),
    ]);
    assert_eq!(
        drain(body, MOST, Duration::from_secs(20)).await,
        Drained::OverBytes(MOST + 1),
        "one byte over"
    );
}

#[tokio::test]
async fn a_failed_rest_stops_the_drain() {
    let body = body_of(vec![
        Ok(Bytes::from(vec![0; 10])),
        Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
    ]);
    assert_eq!(
        drain(body, MOST, Duration::from_secs(20)).await,
        Drained::Failed(10),
        "the peer reset after 10 bytes"
    );
}

#[tokio::test]
async fn a_rest_that_never_comes_stops_at_the_time_bound() {
    let body = Body::new(Chunks {
        chunks: VecDeque::new(),
        stall: true,
    });
    assert_eq!(
        drain(body, MOST, Duration::from_millis(50)).await,
        Drained::OverTime,
        "nothing arrives"
    );
}
