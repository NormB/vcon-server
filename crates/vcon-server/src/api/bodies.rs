// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The memory of the bodies the server holds at once (`limits.body_memory`):
//! those of requests as they arrive, and those of answers that are a whole
//! vCon. `limits.body` bounds one of them, and a client may send many: over
//! HTTP/2 a connection carries `listen::HTTP2_STREAMS` requests at a time.
//!
//! The bytes of a request's body are counted from when they arrive until the
//! last copy of the body is let go. A request that was given up can leave
//! work in the queue that still holds its body, so what is counted is the
//! body and not the request. An MCP message is counted until its tool has
//! ended: the tool keeps text of it that is no copy of the body. A stored vCon
//! is counted before it is read, by the size its row names, until it is sent.
//!
//! The room is shared, and each tenant has a floor beside it, so that no
//! others can hold all there is: the bytes held are at most
//! `limits.body_memory` and, for each tenant that holds some, one of the
//! largest requests.
//!
//! The erasures of a tenant are counted here too: it has a number of them at
//! a time, beside the room that their vCons take. So are those of its requests
//! that wait for a turn to read a vCon ([`Bodies::turn`]).

use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, ready};

use axum::body::{Body, Bytes, HttpBody};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::ids::TenantId;

/// How many times a request's body counts. Its parts are joined into one
/// body, and one that is stored has its sealed copy beside it: two copies at
/// a time at most.
const COPIES: usize = 2;

/// The bytes that a request's body of `length` counts for.
pub(crate) fn counted(length: usize) -> usize {
    length.saturating_mul(COPIES)
}

/// The most erasures of one tenant at a time, on a server with no more CPUs
/// than this. They write one after the other, so more would end no sooner, and
/// each can hold one of the `limits.blocking_threads`, 128 by default.
const ERASURES: usize = 16;

/// The room for bodies. The listeners of a server share one.
#[derive(Debug)]
pub struct Bodies {
    /// The room that is shared.
    most: usize,
    /// A tenant's part of it.
    most_each: usize,
    /// The most that one request holds: each tenant's floor.
    largest: usize,
    held: Mutex<Held>,
    /// The turns to read a vCon, which all tenants share.
    reading: Arc<Semaphore>,
    /// How many turns there are.
    turns: usize,
    /// The most erasures of one tenant at a time: as many as there are turns,
    /// and no fewer than [`ERASURES`].
    pub(super) most_erasures: usize,
}

#[derive(Debug, Default)]
struct Held {
    all: usize,
    /// By tenant, and under None for the operator's keys. A tenant with
    /// nothing held has no entry.
    each: HashMap<Option<TenantId>, usize>,
    /// The erasures under way, by tenant. A tenant with none has no entry.
    erasures: HashMap<TenantId, usize>,
    /// The lines for a turn to read a vCon, by tenant, and under None the
    /// operator's. A tenant with nobody in its line has no entry.
    lines: HashMap<Option<TenantId>, Line>,
}

/// A tenant's own line for the turns.
#[derive(Debug, Default)]
struct Line {
    /// How many wait in it or have a turn.
    length: usize,
    /// Where those past the first [`Bodies::turns`] wait until one of the
    /// first leaves. Made once somebody has to: most tenants never have so
    /// many requests at a time.
    open: Option<Arc<Semaphore>>,
}

impl Held {
    fn of(&self, tenant: Option<TenantId>) -> usize {
        self.each.get(&tenant).copied().unwrap_or(0)
    }

    /// Counts `to` bytes of `tenant` in place of `from`.
    fn change(&mut self, tenant: Option<TenantId>, from: usize, to: usize) {
        self.all = self.all - from + to;
        let mine = self.each.entry(tenant).or_default();
        *mine = *mine - from + to;
        if *mine == 0 {
            self.each.remove(&tenant);
        }
    }
}

impl Bodies {
    /// Room for `most` bytes, where one request holds `largest` at most: its
    /// body twice (`counted`), and the file it is checked with. A tenant
    /// has at most half of it, so that one alone leaves room for the others.
    #[must_use]
    pub fn new(most: usize, largest: usize) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            most: most.max(largest),
            most_each: (most / 2).max(largest),
            largest,
            held: Mutex::default(),
            reading: Arc::new(Semaphore::new(cores)),
            turns: cores,
            most_erasures: cores.max(ERASURES),
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        // A panic while the lock is held leaves counts that are whole.
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place for the body of one request of `tenant`, or of the operator,
    /// with nothing in it yet.
    pub(crate) fn place(self: &Arc<Self>, tenant: Option<TenantId>) -> Place {
        self.place_for(tenant, Side::Request, None)
    }

    /// A place for a file that a vCon refers to, fetched for the request of
    /// `tenant` whose own bytes `message` counts, if they stay until the file
    /// is checked.
    pub(crate) fn file(self: &Arc<Self>, tenant: TenantId, message: Option<&Arc<Place>>) -> Place {
        self.place_for(Some(tenant), Side::Request, message.cloned())
    }

    /// A place for one stored vCon that is read for `tenant`, with nothing
    /// in it yet, for the request whose own bytes `message` counts, if they
    /// stay while it is read.
    pub(crate) fn answer(
        self: &Arc<Self>,
        tenant: TenantId,
        message: Option<&Arc<Place>>,
    ) -> Place {
        self.place_for(Some(tenant), Side::Answer, message.cloned())
    }

    fn place_for(
        self: &Arc<Self>,
        tenant: Option<TenantId>,
        side: Side,
        message: Option<Arc<Place>>,
    ) -> Place {
        Place {
            bodies: Arc::clone(self),
            tenant,
            side,
            message,
            bytes: AtomicUsize::new(0),
        }
    }

    /// A turn to read a vCon for `tenant`, or for the operator: to inflate it
    /// and hold its JSON, which takes several times the memory of its body.
    /// The work needs a core all the time, so there are as many turns as
    /// cores, and more would end no sooner.
    ///
    /// The turns go to all tenants in the order they are asked for, but only
    /// so many of a tenant's requests ask at a time as there are turns. Its
    /// others wait in a line of its own. So a tenant alone has every turn, and
    /// one that sends many requests has none of them before another's.
    pub(crate) async fn turn(self: &Arc<Self>, tenant: Option<TenantId>) -> Turn {
        let (mut in_line, open) = self.join(tenant);
        if let Some(open) = open {
            // The place is given on by `in_line`, not by the permit.
            permit(open).await.forget();
            in_line.first = true;
        }
        let shared = permit(Arc::clone(&self.reading)).await;
        Turn {
            _shared: shared,
            _in_line: in_line,
        }
    }

    /// Joins the line of `tenant`, and gives what to wait for unless the
    /// request is among the first.
    fn join(self: &Arc<Self>, tenant: Option<TenantId>) -> (InLine, Option<Arc<Semaphore>>) {
        let mut held = self.held();
        let line = held.lines.entry(tenant).or_default();
        line.length += 1;
        if line.length > self.turns && line.open.is_none() {
            // All before this one are the first ones, so none can follow yet.
            line.open = Some(Arc::new(Semaphore::new(0)));
        }
        let open = line.open.clone();
        drop(held);
        let in_line = InLine {
            bodies: Arc::clone(self),
            tenant,
            first: open.is_none(),
        };
        (in_line, open)
    }

    /// How many requests of `tenant` have a turn or wait for one.
    #[cfg(test)]
    pub(super) fn in_line(&self, tenant: Option<TenantId>) -> usize {
        self.held().lines.get(&tenant).map_or(0, |line| line.length)
    }

    /// Counts one more erasure of `tenant` until what this returns is dropped.
    /// None when the tenant has as many as it may.
    pub(crate) fn erasing(self: &Arc<Self>, tenant: TenantId) -> Option<Erasing> {
        let mut held = self.held();
        let now = held.erasures.entry(tenant).or_default();
        if *now >= self.most_erasures {
            return None;
        }
        *now += 1;
        drop(held);
        Some(Erasing {
            bodies: Arc::clone(self),
            tenant,
        })
    }

    /// How many erasures of `tenant` are under way.
    #[cfg(test)]
    pub(super) fn erasures_of(&self, tenant: TenantId) -> usize {
        self.held().erasures.get(&tenant).copied().unwrap_or(0)
    }
}

/// One of what `open` lets through at a time.
async fn permit(open: Arc<Semaphore>) -> OwnedSemaphorePermit {
    open.acquire_owned()
        .await
        .expect("the turns are never closed")
}

/// A turn to read a vCon, given back when it is dropped.
#[derive(Debug)]
pub(crate) struct Turn {
    _shared: OwnedSemaphorePermit,
    _in_line: InLine,
}

/// A request in its tenant's line, until it is dropped.
#[derive(Debug)]
struct InLine {
    bodies: Arc<Bodies>,
    tenant: Option<TenantId>,
    /// Whether it is among the first of the line: they have a turn, or are
    /// among those of all tenants that get the next ones.
    first: bool,
}

impl Drop for InLine {
    fn drop(&mut self) {
        let mut held = self.bodies.held();
        if let Some(line) = held.lines.get_mut(&self.tenant) {
            line.length -= 1;
            if line.length == 0 {
                held.lines.remove(&self.tenant);
            } else if self.first
                && let Some(open) = &line.open
            {
                open.add_permits(1);
            }
        }
    }
}

/// One erasure under way, counted for its tenant until it is dropped.
#[derive(Debug)]
pub(crate) struct Erasing {
    bodies: Arc<Bodies>,
    tenant: TenantId,
}

impl Drop for Erasing {
    fn drop(&mut self) {
        let mut held = self.bodies.held();
        if let Some(now) = held.erasures.get_mut(&self.tenant) {
            *now -= 1;
            if *now == 0 {
                held.erasures.remove(&self.tenant);
            }
        }
    }
}

/// There is no room for more of a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NoRoom;

impl NoRoom {
    /// Whether `error` is this one, or was caused by it.
    pub(crate) fn caused(error: &(dyn Error + 'static)) -> bool {
        std::iter::successors(Some(error), |&error| error.source()).any(|error| error.is::<Self>())
    }
}

impl fmt::Display for NoRoom {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str("the server holds as many bytes of bodies as limits.body_memory allows")
    }
}

impl Error for NoRoom {}

/// What a place is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// What a request brings.
    Request,
    /// A stored vCon that a request reads.
    Answer,
}

/// The bytes counted for one body, given back when it is dropped.
#[derive(Debug)]
pub(crate) struct Place {
    bodies: Arc<Bodies>,
    tenant: Option<TenantId>,
    side: Side,
    /// Where the same request's own bytes are counted, when they stay as long
    /// as these: an MCP message does, until its tool has ended.
    message: Option<Arc<Place>>,
    bytes: AtomicUsize,
}

impl Place {
    /// The bytes that this place's request holds, here and in its message.
    fn of_request(&self) -> usize {
        let message = self
            .message
            .as_ref()
            .map_or(0, |message| message.bytes.load(Ordering::Relaxed));
        self.bytes.load(Ordering::Relaxed).saturating_add(message)
    }

    /// Whether `more` bytes would have room now. Nothing always has.
    pub(crate) fn fits(&self, more: usize) -> bool {
        more == 0 || self.admits(&self.bodies.held(), more)
    }

    /// Whether `more` bytes, beside those the request holds, would have room
    /// when no other one held any: if not, waiting does not help.
    pub(crate) fn can_ever_take(&self, more: usize) -> bool {
        self.of_request().saturating_add(more) <= self.bodies.most_each
    }

    /// Whether `more` bytes have room beside what is `held`: in the tenant's
    /// part of the shared room, or else in its floor, whatever the others
    /// hold.
    ///
    /// The tenant's reads leave the last quarter of its part, or one of the
    /// largest requests when that is more, and half of its floor, to what it
    /// sends: a client that reads much, or takes no answer, does not keep
    /// the tenant's own writers out. A vCon stored under a larger
    /// `limits.body` can be larger than all of that. It has room when the
    /// tenant holds nothing but this request, or it could never be read.
    fn admits(&self, held: &Held, more: usize) -> bool {
        let Bodies {
            most,
            most_each,
            largest,
            ..
        } = *self.bodies;
        let mine = held.of(self.tenant);
        let within = |limit: usize, now: usize| now.saturating_add(more) <= limit;
        let (part, floor) = match self.side {
            Side::Request => (most_each, largest),
            // A tenant's part is never less than one of the largest.
            Side::Answer => (most_each - (most_each / 4).max(largest), largest / COPIES),
        };
        within(floor, mine)
            || (within(part, mine) && within(most, held.all))
            || (self.side == Side::Answer && mine == self.of_request())
    }

    /// Counts `more` bytes, if they have room.
    pub(crate) fn take(&self, more: usize) -> Result<(), NoRoom> {
        let mut held = self.bodies.held();
        let before = self.bytes.load(Ordering::Relaxed);
        self.change(&mut held, before, before.saturating_add(more))
    }

    /// Counts `bytes` in place of what was counted here before, if the more
    /// of them have room.
    pub(crate) fn hold(&self, bytes: usize) -> Result<(), NoRoom> {
        let mut held = self.bodies.held();
        let before = self.bytes.load(Ordering::Relaxed);
        self.change(&mut held, before, bytes)
    }

    fn change(&self, held: &mut Held, from: usize, to: usize) -> Result<(), NoRoom> {
        if to > from && !self.admits(held, to - from) {
            return Err(NoRoom);
        }
        held.change(self.tenant, from, to);
        self.bytes.store(to, Ordering::Relaxed);
        Ok(())
    }

    /// `body`, whose bytes are counted here until its last copy is dropped.
    pub(crate) fn keep(self: Arc<Self>, body: impl AsRef<[u8]> + Send + 'static) -> Bytes {
        Bytes::from_owner(Kept { body, _place: self })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let bytes = *self.bytes.get_mut();
        if bytes > 0 {
            self.bodies.held().change(self.tenant, bytes, 0);
        }
    }
}

/// A whole body with its place.
struct Kept<B> {
    body: B,
    _place: Arc<Place>,
}

impl<B: AsRef<[u8]>> AsRef<[u8]> for Kept<B> {
    fn as_ref(&self) -> &[u8] {
        self.body.as_ref()
    }
}

/// A request's body whose bytes are counted ([`counted`]) as they arrive. It
/// ends with [`NoRoom`] at the first part that has none.
///
/// Only the first `most` bytes are counted. The reader refuses a body with
/// more, and that one is too large, room or not: a client told that there is
/// no room would send it again.
pub(crate) struct Counted {
    body: Body,
    place: Arc<Place>,
    /// How many more bytes are counted.
    left: usize,
}

impl Counted {
    pub(crate) fn new(body: Body, place: Arc<Place>, most: usize) -> Self {
        Self {
            body,
            place,
            left: most,
        }
    }
}

impl HttpBody for Counted {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, axum::Error>>> {
        let part = ready!(Pin::new(&mut self.body).poll_frame(cx));
        if let Some(Ok(frame)) = &part
            && let Some(data) = frame.data_ref()
        {
            let within = data.len().min(self.left);
            self.left -= within;
            if let Err(full) = self.place.take(counted(within)) {
                return Poll::Ready(Some(Err(axum::Error::new(full))));
            }
        }
        Poll::Ready(part)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.body.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::http::header::CONTENT_LENGTH;
    use axum::http::{HeaderMap, HeaderValue};

    use super::*;
    use crate::api::{Limits, Problem, read_body};

    const BODY: usize = 100;

    /// Room for four bodies, two of them of one tenant.
    fn bodies() -> Arc<Bodies> {
        Arc::new(Bodies::new(4 * counted(BODY), counted(BODY)))
    }

    fn tenant(n: u8) -> Option<TenantId> {
        Some(TenantId([n; 16]))
    }

    fn limits(body_timeout: Duration) -> Limits {
        Limits {
            body: BODY,
            inflated: 1 << 20,
            body_timeout,
        }
    }

    const PATIENCE: Duration = Duration::from_secs(60);

    /// A body that gives `part` and then nothing more, as a client that
    /// stops in the middle of one sends it.
    struct Stopping(Option<Bytes>);

    impl HttpBody for Stopping {
        type Data = Bytes;
        type Error = axum::Error;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<http_body::Frame<Bytes>, axum::Error>>> {
            self.0.take().map_or(Poll::Pending, |part| {
                Poll::Ready(Some(Ok(http_body::Frame::data(part))))
            })
        }
    }

    async fn read(
        bodies: &Arc<Bodies>,
        of: Option<TenantId>,
        size: usize,
    ) -> Result<Bytes, Problem> {
        read_body(
            Body::from(vec![b'x'; size]),
            &HeaderMap::new(),
            &limits(PATIENCE),
            Some(Arc::new(bodies.place(of))),
        )
        .await
    }

    #[tokio::test]
    async fn bodies_buffered_at_once_stay_within_the_room() {
        let bodies = bodies();
        let mut kept = Vec::new();
        for n in [1, 1, 2, 2] {
            kept.push(read(&bodies, tenant(n), BODY).await.expect("room"));
        }
        assert_eq!(bodies.held().all, 4 * counted(BODY), "all of it is held");
        for n in [1, 2] {
            assert_eq!(
                read(&bodies, tenant(n), 1).await,
                Err(Problem::NoRoom),
                "tenant {n} gets not one byte more"
            );
        }
        kept.pop();
        assert_eq!(
            read(&bodies, tenant(2), BODY).await.map(|body| body.len()),
            Ok(BODY),
            "one was let go"
        );
        drop(kept);
        assert_eq!(bodies.held().all, 0, "nothing is held at the end");
        assert!(bodies.held().each.is_empty(), "nor counted for a tenant");
    }

    #[tokio::test]
    async fn one_tenant_leaves_half_of_the_room_to_the_others() {
        let bodies = bodies();
        let _first = read(&bodies, tenant(1), BODY).await.expect("room");
        let _second = read(&bodies, tenant(1), BODY).await.expect("room");
        assert_eq!(
            read(&bodies, tenant(1), 1).await,
            Err(Problem::NoRoom),
            "its half is held"
        );
        assert!(read(&bodies, tenant(2), BODY).await.is_ok(), "another's");
        assert!(read(&bodies, None, BODY).await.is_ok(), "the operator's");
    }

    /// Two tenants that hold all of the shared room, with answers their
    /// clients do not take or with bodies that never end, keep no other out,
    /// nor the operator: each can send and read one of the largest.
    #[tokio::test]
    async fn two_tenants_that_hold_the_room_keep_no_other_out() {
        let bodies = bodies();
        let filled = [1, 2].map(|n| {
            let place = bodies.place(tenant(n));
            place.take(2 * counted(BODY)).expect("a tenant's half");
            place
        });
        assert_eq!(bodies.held().all, 4 * counted(BODY), "nothing is left");
        for of in [tenant(3), tenant(4), None] {
            let body = read(&bodies, of, BODY).await;
            assert!(body.is_ok(), "it sends a body of the largest size");
            assert_eq!(
                read(&bodies, of, 1).await,
                Err(Problem::NoRoom),
                "it has no more than its floor"
            );
            assert_eq!(
                read(&bodies, of, 0).await.map(|body| body.len()),
                Ok(0),
                "a request with no body needs no room"
            );
        }
        let answers = [3, 4].map(|n| {
            let place = bodies.answer(TenantId([n; 16]), None);
            place.hold(BODY).expect("a vCon of the largest size");
            place
        });
        assert_eq!(
            bodies.held().all,
            4 * counted(BODY) + 2 * BODY,
            "the floors are beside the shared room"
        );
        drop((filled, answers));
        assert_eq!(bodies.held().all, 0, "all of it is given back");
        assert!(bodies.held().each.is_empty(), "and no tenant is left");
    }

    #[test]
    fn a_tenant_has_a_number_of_erasures_at_a_time_and_another_has_its_own() {
        let bodies = bodies();
        let (one, other) = (TenantId([1; 16]), TenantId([2; 16]));
        let mut under_way = Vec::new();
        while let Some(erasing) = bodies.erasing(one) {
            under_way.push(erasing);
            assert!(under_way.len() <= bodies.most_erasures, "one too many");
        }
        assert_eq!(under_way.len(), bodies.most_erasures, "as many as it may");
        assert!(bodies.erasing(other).is_some(), "another tenant's");
        under_way.pop();
        assert!(bodies.erasing(one).is_some(), "one has ended");
        drop(under_way);
        assert!(bodies.held().erasures.is_empty(), "no tenant is left");
    }

    /// A tenant alone has every turn. With a hundred requests more in its
    /// line, the next turn that ends is another tenant's all the same.
    #[tokio::test(start_paused = true)]
    async fn a_tenant_with_many_requests_leaves_the_next_turn_to_another() {
        let bodies = bodies();
        let (busy, other) = (tenant(1), tenant(2));
        let ask = |of| {
            let bodies = Arc::clone(&bodies);
            tokio::spawn(async move { bodies.turn(of).await })
        };
        let mut turns = Vec::new();
        for _ in 0..bodies.turns {
            let turn = tokio::time::timeout(PATIENCE, bodies.turn(busy)).await;
            turns.push(turn.expect("alone it has every turn"));
        }
        let waiting: Vec<_> = (0..100).map(|_| ask(busy)).collect();
        while bodies.in_line(busy) < bodies.turns + 100 {
            tokio::task::yield_now().await;
        }
        let next = ask(other);
        while bodies.in_line(other) == 0 {
            tokio::task::yield_now().await;
        }
        assert!(!next.is_finished(), "every turn is taken");

        turns.pop();
        let turn = tokio::time::timeout(PATIENCE, next)
            .await
            .expect("the turn that ended is the other tenant's")
            .expect("joins");
        assert!(
            waiting.iter().all(|one| !one.is_finished()),
            "and none of the busy one's came before it"
        );
        drop(turn);
        while waiting.iter().all(|one| !one.is_finished()) {
            tokio::task::yield_now().await;
        }

        // Some have a turn now and some wait. All of them are given up.
        for one in waiting {
            one.abort();
            drop(one.await);
        }
        drop(turns);
        assert!(bodies.held().lines.is_empty(), "nobody is in a line");
        assert_eq!(
            bodies.reading.available_permits(),
            bodies.turns,
            "every turn was given back"
        );
    }

    /// The place of one that ends goes to the first that waits, past one that
    /// gave up, and a line that nobody waits in needs nothing to wait for.
    #[tokio::test(start_paused = true)]
    async fn a_place_in_a_tenant_s_line_goes_to_the_next_that_waits() {
        let bodies = bodies();
        let of = tenant(1);
        let mut turns = Vec::new();
        for _ in 0..bodies.turns {
            turns.push(bodies.turn(of).await);
        }
        assert!(bodies.held().lines[&of].open.is_none(), "nobody waits");
        for round in 0..3 {
            let gave_up = tokio::time::timeout(PATIENCE, bodies.turn(of)).await;
            assert!(gave_up.is_err(), "{round}: every turn is taken");
            let waits = {
                let bodies = Arc::clone(&bodies);
                tokio::spawn(async move { bodies.turn(of).await })
            };
            while bodies.in_line(of) == bodies.turns {
                tokio::task::yield_now().await;
            }
            turns.pop();
            let next = tokio::time::timeout(PATIENCE, waits).await;
            turns.push(next.expect("it has the place").expect("joins"));
            assert_eq!(bodies.in_line(of), bodies.turns, "{round}: as before");
        }
        drop(turns);
        assert!(bodies.held().lines.is_empty(), "nobody is in the line");
    }

    /// The routes that read a vCon ask for a turn of their own tenant.
    #[tokio::test]
    async fn each_read_of_a_vcon_waits_in_its_tenant_s_line() {
        use crate::access::Scope;
        use crate::api::tests::pipeline::server;

        let s = server().await;
        let token = s.key(&[Scope::Write, Scope::Read, Scope::Delete]);
        let uuid = |n: u8| format!("01a07da8-c2bb-83e5-b9a2-0000000000{n:02}");
        let store = |n: u8| {
            s.client()
                .post(s.url("/vcons"))
                .bearer_auth(&token)
                .header("content-type", "application/vcon")
                .body(
                    serde_json::json!({
                        "vcon": "0.4.0", "uuid": uuid(n),
                        "created_at": "2026-10-23T12:00:00Z",
                        "parties": [{"name": "Alice"}],
                    })
                    .to_string(),
                )
        };
        let stored = store(1).send().await.expect("an answer");
        let tag = stored.headers()["etag"].to_str().expect("text").to_owned();
        let one = s.url(&format!("/vcons/{}", uuid(1)));
        let mut turns = Vec::new();
        for _ in 0..s.app.bodies.turns {
            turns.push(s.app.bodies.turn(None).await);
        }

        let deadline = std::time::Instant::now() + PATIENCE;
        let mut asked = Vec::new();
        for (what, request, status) in [
            ("a store", store(2), 201),
            (
                "a masked view",
                s.client()
                    .get(format!("{one}?view=masked"))
                    .bearer_auth(&token),
                200,
            ),
            (
                "an erasure",
                s.client()
                    .post(format!("{one}/erase-party"))
                    .bearer_auth(&token)
                    .header("if-match", tag)
                    .json(&serde_json::json!({"party": 0})),
                200,
            ),
        ] {
            asked.push((what, tokio::spawn(request.send()), status));
            while s.app.bodies.in_line(Some(s.tenant)) < asked.len() {
                assert!(std::time::Instant::now() < deadline, "{what} waits");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
        drop(turns);
        for (what, answer, status) in asked {
            let answer = answer.await.expect("joins").expect("an answer");
            assert_eq!(answer.status(), status, "{what} is done after it");
        }
    }

    /// A read key that takes no answer holds what reads may hold, and the
    /// tenant's writer still gets its bodies in.
    #[tokio::test]
    async fn a_tenant_s_reads_leave_room_for_its_writers() {
        // At four of the largest requests, the default for a large
        // `limits.body`, a quarter of the tenant's half is less than one.
        for (largest, reads) in [(16, 12), (8, 6), (4, 2)] {
            let bodies = Arc::new(Bodies::new(largest * counted(BODY), counted(BODY)));
            let reader = TenantId([1; 16]);
            let mut stalled = Vec::new();
            loop {
                let place = bodies.answer(reader, None);
                if place.hold(BODY).is_err() {
                    break;
                }
                stalled.push(place);
            }
            assert_eq!(stalled.len(), reads, "room for {largest}: the reads' part");
            assert!(
                read(&bodies, Some(reader), BODY).await.is_ok(),
                "room for {largest}: its writer stores a body of the largest size"
            );
        }
    }

    #[test]
    fn a_vcon_larger_than_a_tenant_s_part_is_read_alone() {
        let bodies = bodies();
        let of = TenantId([1; 16]);
        let large = 100 * BODY;
        let first = bodies.answer(of, None);
        assert_eq!(first.hold(large), Ok(()), "the tenant holds nothing else");
        assert_eq!(first.hold(large + 1), Ok(()), "a read that starts again");
        assert_eq!(
            bodies.answer(of, None).hold(large),
            Err(NoRoom),
            "not two at a time"
        );
        drop(first);
        let again = bodies.answer(of, None);
        assert_eq!(again.hold(large), Ok(()), "once it was sent");
        drop(again);

        let message = Arc::new(bodies.place(Some(of)));
        message.take(3).expect("room");
        let asked = bodies.answer(of, Some(&message));
        assert_eq!(
            asked.hold(large),
            Ok(()),
            "the message that asks for it is not another request"
        );
        drop(asked);
        let other = bodies.place(Some(of));
        other.take(1).expect("room");
        assert_eq!(
            bodies.answer(of, Some(&message)).hold(large),
            Err(NoRoom),
            "one more request is"
        );
    }

    /// A file that has no room beside the message it came with, whoever else
    /// holds some, is told from one that has to wait.
    #[test]
    fn a_file_is_measured_with_the_message_it_came_with() {
        let bodies = bodies();
        let of = TenantId([1; 16]);
        let part = bodies.most_each;
        let message = Arc::new(bodies.place(Some(of)));
        message.take(part - 10).expect("room");
        let file = bodies.file(of, Some(&message));
        assert!(file.can_ever_take(10), "both together are the part");
        assert!(!file.can_ever_take(11), "they will never have room");
        assert!(
            bodies.file(of, None).can_ever_take(11),
            "alone the file would have"
        );
    }

    #[tokio::test]
    async fn the_part_of_a_body_that_arrived_counts_while_the_rest_is_awaited() {
        let bodies = bodies();
        let slow = |of| {
            let place = Arc::new(bodies.place(of));
            tokio::spawn(async move {
                let part = Bytes::from(vec![b'x'; BODY - 1]);
                read_body(
                    Body::new(Stopping(Some(part))),
                    &HeaderMap::new(),
                    &limits(PATIENCE),
                    Some(place),
                )
                .await
            })
        };
        let waiting = [slow(tenant(1)), slow(tenant(1))];
        while bodies.held().all < 2 * counted(BODY - 1) {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            read(&bodies, tenant(1), 3).await,
            Err(Problem::NoRoom),
            "a body of two bytes is what the tenant's half has left"
        );
        for one in waiting {
            one.abort();
            assert!(one.await.is_err(), "given up");
        }
        assert_eq!(bodies.held().all, 0, "what arrived is let go");
    }

    #[tokio::test]
    async fn a_body_declared_past_the_room_is_refused_before_it_is_read() {
        let bodies = bodies();
        let _most = read(&bodies, tenant(1), BODY).await.expect("room");
        let _more = read(&bodies, tenant(1), 1).await.expect("room");
        let headers = HeaderMap::from_iter([(CONTENT_LENGTH, HeaderValue::from(BODY))]);
        let refused = read_body(
            Body::new(Stopping(None)),
            &headers,
            &limits(PATIENCE),
            Some(Arc::new(bodies.place(tenant(1)))),
        )
        .await;
        assert_eq!(refused, Err(Problem::NoRoom), "at once");
    }

    #[tokio::test]
    async fn a_reset_stream_keeps_its_room_until_its_queued_work_ends() {
        let bodies = bodies();
        let body = read(&bodies, tenant(1), BODY).await.expect("room");
        let (end, ended) = std::sync::mpsc::channel::<()>();
        let queued = body.clone();
        let work = std::thread::spawn(move || {
            ended.recv().ok();
            queued.len()
        });
        // The request is gone, and its handler's copy with it.
        drop(body);
        assert_eq!(
            bodies.held().all,
            counted(BODY),
            "the work still holds the body"
        );
        end.send(()).expect("the work waits");
        assert_eq!(work.join().expect("joins"), BODY, "the work read it");
        assert_eq!(bodies.held().all, 0, "and let it go");
    }

    #[tokio::test]
    async fn a_body_that_is_refused_or_late_leaves_nothing_counted() {
        let bodies = bodies();
        assert_eq!(
            read(&bodies, tenant(1), BODY + 1).await,
            Err(Problem::TooLarge),
            "past limits.body, though there is room"
        );
        let late = read_body(
            Body::new(Stopping(Some(Bytes::from_static(b"x")))),
            &HeaderMap::new(),
            &limits(Duration::from_millis(1)),
            Some(Arc::new(bodies.place(tenant(1)))),
        )
        .await;
        assert_eq!(late, Err(Problem::Timeout), "late");
        assert_eq!(bodies.held().all, 0, "both were let go");
    }

    #[test]
    fn an_answer_is_counted_from_before_it_is_read_until_it_is_sent() {
        let bodies = bodies();
        let place = bodies.answer(TenantId([1; 16]), None);
        place.hold(BODY).expect("room");
        assert_eq!(bodies.held().all, BODY, "before there is a body");
        place.hold(BODY / 2).expect("less");
        assert_eq!(bodies.held().all, BODY / 2, "a second look replaces it");
        let answer = Arc::new(place).keep(vec![b'x'; BODY / 2]);
        assert_eq!(answer, vec![b'x'; BODY / 2], "the bytes it was given");
        assert_eq!(bodies.held().all, BODY / 2, "it is being sent");
        drop(answer);
        assert_eq!(bodies.held().all, 0, "sent");
    }

    /// The routes ask for the room: with a tenant's half held, neither a
    /// body it sends nor a vCon it reads is taken into memory, over either
    /// protocol, and another request is answered as before. A vCon that is
    /// not there is not found, room or not: the 503 tells no one of a vCon.
    #[tokio::test]
    async fn a_request_without_room_is_answered_unavailable_and_served_later() {
        use crate::access::Scope;
        use crate::api::tests::pipeline::{LIMIT, problem, server};

        let s = server().await;
        let token = s.key(&[Scope::Write, Scope::Read]);
        let uuid = |n: u8| format!("01a07da8-c2bb-83e5-b9a2-0000000000{n:02}");
        let post = async |client: &reqwest::Client, n: u8| {
            client
                .post(s.url("/vcons"))
                .bearer_auth(&token)
                .header("content-type", "application/vcon")
                .body(
                    serde_json::json!({
                        "vcon": "0.4.0", "uuid": uuid(n),
                        "created_at": "2026-10-23T12:00:00Z", "parties": [],
                    })
                    .to_string(),
                )
                .send()
                .await
                .expect("an answer")
        };
        let get = async |client: &reqwest::Client, path: &str| {
            client
                .get(s.url(path))
                .bearer_auth(&token)
                .send()
                .await
                .expect("an answer")
        };
        let one = format!("/vcons/{}", uuid(1));
        assert_eq!(post(&s.client(), 1).await.status(), 201, "there is room");
        for (n, client, version) in [
            (2, s.client_http1(), reqwest::Version::HTTP_11),
            (3, s.client(), reqwest::Version::HTTP_2),
        ] {
            let half = s.app.bodies.place(Some(s.tenant));
            half.take(2 * LIMIT).expect("the tenant's half");
            for refused in [post(&client, n).await, get(&client, &one).await] {
                assert_eq!(refused.version(), version, "the protocol asked for");
                assert_eq!(refused.status(), 503, "{version:?}");
                let wait = refused.headers()["retry-after"].to_str().expect("text");
                let wait = wait.parse::<u64>().expect("seconds");
                assert!((10..=15).contains(&wait), "{version:?}: {wait}");
                assert_eq!(problem(refused).await, "unavailable", "{version:?}");
            }
            let absent = get(&client, &format!("/vcons/{}", uuid(99))).await;
            assert_eq!(absent.status(), 404, "{version:?}: not there");
            let listed = get(&client, "/vcons").await;
            assert_eq!(listed.status(), 200, "a list is not refused");
            drop(half);
            let stored = post(&client, n).await;
            assert_eq!(stored.status(), 201, "{version:?}: later");
            let read = get(&client, &one).await;
            assert_eq!(read.status(), 200, "{version:?}: later");
        }
    }

    /// `uuid` with a subject that makes its body `size` bytes long.
    fn vcon_of(uuid: &str, size: usize) -> String {
        let with = |subject: String| {
            serde_json::json!({
                "vcon": "0.4.0", "uuid": uuid, "subject": subject,
                "created_at": "2026-10-23T12:00:00Z", "parties": [],
            })
            .to_string()
        };
        with("x".repeat(size - with(String::new()).len()))
    }

    const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

    /// Each route that takes no body answers as it does without one when it is
    /// sent the largest there may be: the body takes no room beside the vCon
    /// that is read. The description names the routes: those that can answer
    /// 413 read what they are sent.
    #[tokio::test]
    async fn a_body_that_a_route_does_not_take_changes_no_answer() {
        use std::collections::BTreeSet;

        use crate::access::{Scope, Scopes};
        use crate::api::description::document;
        use crate::api::tests::pipeline::{LIMIT, server};
        use crate::audit::Actor;

        let vcon = format!("/vcons/{UUID}");
        let legal = format!("/legal/vcons/{UUID}");
        // The method, the route, what stands for its last part or its query,
        // and the answer, in an order in which each finds what it needs.
        let table = [
            ("GET", "/vcons", "", 200),
            ("GET", "/vcons/{uuid}", "", 200),
            ("GET", "/vcons/{uuid}", "?view=masked", 200),
            ("GET", "/vcons/{uuid}", "?reveal=all", 200),
            ("POST", "/vcons/{uuid}/renew", "", 204),
            ("GET", "/vcons/{uuid}/consent", "", 404),
            ("DELETE", "/vcons/{uuid}/consent", "", 404),
            ("GET", "/legal/vcons/{uuid}", "", 200),
            ("GET", "/legal/vcons/{uuid}", "?view=masked", 200),
            ("GET", "/legal/vcons/{uuid}/versions", "", 200),
            ("GET", "/legal/vcons/{uuid}/versions/{version}", "", 200),
            ("PUT", "/legal/vcons/{uuid}/hold", "", 204),
            ("DELETE", "/legal/vcons/{uuid}/hold", "", 204),
            ("DELETE", "/vcons/{uuid}", "", 204),
            ("POST", "/legal/vcons/{uuid}/restore", "", 200),
            ("GET", "/audit", "", 200),
            ("GET", "/audit/checkpoints", "", 200),
            ("GET", "/audit/checkpoint-keys", "", 200),
            ("GET", "/tenant/settings", "", 200),
            ("GET", "/tenant/usage", "", 200),
            ("GET", "/tenant/memberships", "", 200),
            ("GET", "/tenant/keys", "", 200),
            ("DELETE", "/tenant/keys/{id}", "", 204),
            ("GET", "/admin/audit", "", 200),
            ("GET", "/admin/audit/checkpoints", "", 200),
            ("GET", "/admin/audit/checkpoint-keys", "", 200),
            ("GET", "/admin/tenants", "", 200),
            ("GET", "/admin/tenants/{id}/limits", "", 200),
            ("GET", "/admin/tenants/{id}/keys", "", 200),
            ("DELETE", "/admin/keys/{id}", "", 204),
            ("DELETE", "/admin/tenants/{id}", "", 204),
        ];
        let described = document();
        let mut routes = BTreeSet::new();
        for (path, methods) in described["paths"].as_object().expect("paths") {
            for (method, route) in methods.as_object().expect("methods") {
                if route["responses"].get("413").is_some() && route.get("requestBody").is_none() {
                    routes.insert((method.to_uppercase(), path.clone()));
                }
            }
        }
        let asked: BTreeSet<_> = table
            .iter()
            .map(|(method, path, ..)| ((*method).to_owned(), (*path).to_owned()))
            .collect();
        assert_eq!(asked, routes, "every such route is in the table");

        for sent in [0, LIMIT] {
            let s = server().await;
            let token = s.key(&[
                Scope::Write,
                Scope::Read,
                Scope::Delete,
                Scope::Legal,
                Scope::Audit,
                Scope::TenantAdmin,
            ]);
            let made = |of, scope, label| {
                let scopes = Scopes::of(&[scope]);
                let made = s.tenants.create_key(Actor::Cli, of, scopes, label);
                made.expect("a key")
            };
            let operator = made(None, Scope::Admin, "operator").token;
            let spare = s.tenants.create(Actor::Cli, "spare", None);
            let spare = spare.expect("a tenant");
            let stored = s
                .client()
                .post(s.url("/vcons"))
                .bearer_auth(&token)
                .header("content-type", "application/vcon")
                .body(vcon_of(UUID, LIMIT / 2))
                .send()
                .await
                .expect("an answer");
            assert_eq!(stored.status(), 201, "stored");
            let tag = stored.headers()["etag"].to_str().expect("text").to_owned();
            for (method, route, query, expected) in &table {
                let path = route
                    .replace("/legal/vcons/{uuid}", &legal)
                    .replace("/vcons/{uuid}", &vcon)
                    .replace("{version}", tag.trim_matches('"'))
                    .replace("/tenants/{id}", &format!("/tenants/{spare}"));
                let path = if path.contains("{id}") {
                    let key = made(Some(s.tenant), Scope::Read, "spare").id;
                    path.replace("{id}", &key.to_string())
                } else {
                    path
                };
                let key = if route.starts_with("/admin") {
                    &operator
                } else {
                    &token
                };
                let answer = s
                    .client()
                    .request(method.parse().expect("a method"), s.url(&path) + query)
                    .bearer_auth(key)
                    .body(vec![b'x'; sent])
                    .send()
                    .await
                    .expect("an answer");
                assert_eq!(
                    answer.status().as_u16(),
                    *expected,
                    "{method} {route}{query} with a body of {sent} bytes"
                );
                answer.bytes().await.expect("the whole answer");
            }
        }
    }

    /// While a read that was sent a body is still at work, the same tenant's
    /// other reads and writes have the room that they have without it.
    #[tokio::test]
    async fn a_body_that_a_read_does_not_take_keeps_no_other_request_out() {
        use crate::access::Scope;
        use crate::api::tests::pipeline::{LIMIT, server};

        let s = server().await;
        let token = s.key(&[Scope::Write, Scope::Read]);
        let post = async |uuid: &str, size: usize| {
            s.client()
                .post(s.url("/vcons"))
                .bearer_auth(&token)
                .header("content-type", "application/vcon")
                .body(vcon_of(uuid, size))
                .send()
                .await
                .expect("an answer")
                .status()
                .as_u16()
        };
        let size = LIMIT * 3 / 20;
        assert_eq!(post(UUID, size).await, 201, "stored");
        // A masked view waits for a turn with its vCon in memory, and all
        // turns are another tenant's.
        let mut turns = Vec::new();
        for _ in 0..s.app.bodies.turns {
            turns.push(s.app.bodies.turn(tenant(9)).await);
        }
        let read = |query: &str, body: usize| {
            s.client()
                .get(s.url(&format!("/vcons/{UUID}{query}")))
                .bearer_auth(&token)
                .body(vec![b'x'; body])
                .send()
        };
        let waiting = tokio::spawn(read("?view=masked", LIMIT * 2 / 5));
        tokio::time::timeout(PATIENCE, async {
            while s.app.bodies.in_line(Some(s.tenant)) == 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("it waits for its turn");

        let held = s.app.bodies.held().of(Some(s.tenant));
        assert_eq!(held, size, "the vCon alone is counted, not the body");
        let other = read("", 0).await.expect("an answer");
        assert_eq!(other.status(), 200, "another read of the tenant");

        turns.clear();
        let first = waiting.await.expect("no panic").expect("an answer");
        assert_eq!(first.status(), 200, "and the first one");
    }

    /// The room is for right requests of the largest size: a body counts
    /// twice, and one of `limits.body` is stored and replaced.
    #[tokio::test]
    async fn a_vcon_of_the_largest_size_is_stored_replaced_and_read() {
        use crate::access::Scope;
        use crate::api::tests::pipeline::{LIMIT, server};

        let s = server().await;
        let token = s.key(&[Scope::Write, Scope::Read]);
        let mut tag = None;
        for (method, path, status) in [
            ("POST", "/vcons".to_owned(), 201),
            ("PUT", format!("/vcons/{UUID}"), 200),
        ] {
            let mut body = vcon_of(UUID, LIMIT);
            if tag.is_some() {
                body = body.replacen("xx", "yy", 1);
            }
            assert_eq!(body.len(), LIMIT, "as large as may be");
            let mut request = s
                .client()
                .request(method.parse().expect("a method"), s.url(&path))
                .bearer_auth(&token)
                .header("content-type", "application/vcon")
                .body(body);
            if let Some(tag) = &tag {
                request = request.header("if-match", tag);
            }
            let answer = request.send().await.expect("an answer");
            assert_eq!(answer.status().as_u16(), status, "{method}");
            tag = Some(answer.headers()["etag"].to_str().expect("text").to_owned());
        }
        let read = s
            .client()
            .get(s.url(&format!("/vcons/{UUID}")))
            .bearer_auth(&token)
            .send()
            .await
            .expect("an answer");
        assert_eq!(read.status(), 200, "read");
        assert_eq!(read.bytes().await.expect("a body").len(), LIMIT, "whole");
    }

    #[test]
    fn a_tenant_always_has_room_for_one_body() {
        let largest = counted(BODY);
        let bodies = Arc::new(Bodies::new(largest, largest));
        assert!(bodies.place(tenant(1)).fits(largest), "one whole body");
        assert!(!bodies.place(tenant(1)).fits(largest + 1), "and no more");
    }
}
