// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! An HTTP/1 answer given before the request's body is read: it says the
//! connection ends, and the rest of the body is read and dropped first, so
//! the connection ends cleanly.
//!
//! The server answers many requests before it reads their bodies: 401 and
//! 403 at authentication, 413 by `Content-Length`, 429 by rate. hyper 1.12
//! writes such an answer's head, and only then sees that the handler let go
//! of the body (proto/h1/dispatch.rs `poll_read`): it reads what is already
//! at hand and otherwise gives up on the rest and closes the read side
//! (proto/h1/conn.rs `poll_drain_or_close_read`). The answer did not say
//! the connection ends, so a client sent its next request on it; and with
//! body bytes still unread the close was a reset, which reached a client
//! still writing the body before it could read the answer (packet capture
//! of 2026-12-01: the answer, close_notify, FIN, then RST).
//!
//! [`Reading`] gives the unread rest of a body to the connection's
//! [`Held`]; the connection's middleware then applies [`after_answer`]:
//! `Connection: close` on the answer, and [`drain`] of the rest within
//! [`ConnectionLimits::drain_bytes`] and
//! [`ConnectionLimits::drain_time`]. hyper then reads the request to its
//! end and closes with a FIN and TLS's close_notify. sipnab's listeners
//! apply the same rule (its src/early_answer.rs).

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody};

use super::held::Held;

/// What follows an answer on an HTTP/1 connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AfterAnswer {
    /// The body was read to its end, or there was none: the connection is
    /// kept.
    Keep,
    /// The answer says `Connection: close` and the rest of the body is
    /// read and dropped within the bounds, so the close is clean.
    CloseAndDrain,
    /// The answer says `Connection: close` and the rest is not read: the
    /// client waits to be told to send it (`Expect: 100-continue`), or it
    /// is declared longer than the bound.
    Close,
}

/// The rule, from whether body bytes were left unread when the answer was
/// given (`left`), whether the request asked to be told to continue, its
/// declared length, and the most bytes a drain reads.
pub(super) fn after_answer(
    left: bool,
    expects_continue: bool,
    declared: Option<u64>,
    most: u64,
) -> AfterAnswer {
    if !left {
        AfterAnswer::Keep
    } else if expects_continue || declared.is_some_and(|n| n > most) {
        AfterAnswer::Close
    } else {
        AfterAnswer::CloseAndDrain
    }
}

/// Whether an `Expect` value asks for `100-continue`.
pub(super) fn is_continue(value: &[u8]) -> bool {
    value.trim_ascii().eq_ignore_ascii_case(b"100-continue")
}

/// A `Content-Length` value, when it is one number.
pub(super) fn content_length(value: &[u8]) -> Option<u64> {
    std::str::from_utf8(value).ok()?.trim().parse().ok()
}

/// How a drain ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Drained {
    /// The body ended after this many bytes.
    Ended(u64),
    /// More than the bound arrived; reading stopped.
    OverBytes(u64),
    /// The time bound passed first.
    OverTime,
    /// The body failed (the peer reset or closed) after this many bytes.
    Failed(u64),
}

/// Reads `body` to its end and drops what it holds, within `most` bytes
/// and `time`. When it stops early, the body is dropped with the rest
/// unread and hyper closes the connection.
pub(super) async fn drain(mut body: Body, most: u64, time: Duration) -> Drained {
    let read = async {
        let mut read = 0u64;
        loop {
            match std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
                None => return Drained::Ended(read),
                Some(Err(_)) => return Drained::Failed(read),
                Some(Ok(frame)) => {
                    if let Some(data) = frame.data_ref() {
                        read = read.saturating_add(data.len() as u64);
                        if read > most {
                            return Drained::OverBytes(read);
                        }
                    }
                }
            }
        }
    };
    tokio::time::timeout(time, read)
        .await
        .unwrap_or(Drained::OverTime)
}

/// An HTTP/1 request body that, dropped before its end, gives what is left
/// of it to the connection's [`Held`].
pub(super) struct Reading {
    /// The body; None once it has ended or failed.
    inner: Option<Body>,
    held: Arc<Held>,
}

impl Reading {
    pub(super) fn new(body: Body, held: Arc<Held>) -> Self {
        Self {
            inner: Some(body),
            held,
        }
    }
}

impl HttpBody for Reading {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, axum::Error>>> {
        let Some(body) = self.inner.as_mut() else {
            return Poll::Ready(None);
        };
        let polled = Pin::new(body).poll_frame(cx);
        // An end or an error: nothing more can be read from it.
        if matches!(polled, Poll::Ready(None | Some(Err(_)))) {
            self.inner = None;
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.inner.as_ref().is_none_or(HttpBody::is_end_stream)
    }

    fn size_hint(&self) -> http_body::SizeHint {
        // Passed on: a body limit refuses a declared length by it.
        self.inner
            .as_ref()
            .map_or_else(|| http_body::SizeHint::with_exact(0), HttpBody::size_hint)
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        if let Some(body) = self.inner.take()
            && !body.is_end_stream()
        {
            self.held.leave(body);
        }
    }
}

#[cfg(test)]
#[path = "early_answer_tests.rs"]
mod tests;
