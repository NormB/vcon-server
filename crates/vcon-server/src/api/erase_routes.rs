// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The erasure route of a vCon: `POST /vcons/{uuid}/erase-party`. A key
//! with `delete` erases one party's data from the current version, named
//! by `If-Match`: the server writes a new version without it and destroys
//! the data keys of every older version, in one commit
//! (src/store/erase.rs; website/content/docs/per-party-erasure.md). The
//! answer holds indices and counts only, never content.

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header::{CONTENT_TYPE, ETAG};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use uuid::Uuid;

use super::bodies::counted;
use super::{
    Admitted, App, Problem, StoreError, UriPath, admit_with_body, blocking, entity_tag, failed,
    if_match, refusal, to_the_end,
};
use crate::access::Scope;
use crate::audit::{Action, Actor};
use crate::erasure::Request;
use crate::ids::{KeyId, TenantId, VersionId};
use crate::store::{EraseError, Erasure, Shared, Store};

/// A whole number at least 0, as JSON Schema's `integer` takes it: `1.0`
/// is the integer 1. A float is whole only up to 2^53.
fn index(value: &Value) -> Option<usize> {
    const EXACT: f64 = 9_007_199_254_740_992.0;
    let whole = value.as_u64().or_else(|| {
        let f = value.as_f64()?;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "f is whole and in 0..=2^53, so the cast is exact"
        )]
        (f.fract() == 0.0 && (0.0..=EXACT).contains(&f)).then_some(f as u64)
    })?;
    usize::try_from(whole).ok()
}

/// What a request body asks for: one JSON object whose only members are
/// `party`, a whole number (`index`), and optionally `shared` and `subject`,
/// each the one value `"erase"`, and `times`, the one value `"coarse"`. None
/// for anything else.
fn parse(body: &[u8]) -> Option<Request> {
    let Value::Object(members) = crate::small_json::read(body)? else {
        return None;
    };
    let mut party = None;
    let mut asked = Request::default();
    for (name, value) in &members {
        match name.as_str() {
            "party" => party = Some(index(value)?),
            "shared" if value == "erase" => asked.shared = true,
            "subject" if value == "erase" => asked.subject = true,
            "times" if value == "coarse" => asked.coarse_times = true,
            _ => return None,
        }
    }
    Some(Request {
        party: party?,
        ..asked
    })
}

/// The answer's body: indices and counts.
fn answer(done: &Erasure) -> Value {
    json!({
        "version": done.version.to_string(),
        "party": done.party,
        "erased": {
            "dialog": done.dialog,
            "sessions": done.sessions,
            "events": done.events,
            "analysis": done.analysis,
            "attachments": done.attachments,
            "subject": done.subject,
        },
        "not_attributed": {
            "analysis": done.not_attributed_analysis,
            "attachments": done.not_attributed_attachments,
            "subject": done.subject_kept,
        },
        "external": done.external,
        "versions_purged": done.versions_purged,
    })
}

/// The problem of `party-shared`, which also lists the parts the request
/// would erase and that another party shares.
fn shared_problem(shared: &Shared) -> Response {
    let mut document = Problem::PartyShared.document();
    document["shared"] = json!({
        "dialog": shared.dialog,
        "sessions": shared.sessions,
        "events": shared.events,
        "analysis": shared.analysis,
        "attachments": shared.attachments,
    });
    (
        StatusCode::CONFLICT,
        [(CONTENT_TYPE, "application/problem+json")],
        document.to_string(),
    )
        .into_response()
}

/// `POST /vcons/{uuid}/erase-party`: erases party `party` of the current
/// version, which `If-Match` names. Answers 200 with the new `ETag` and the
/// indices erased; 404 for a uuid never stored or a party that is not
/// there, 410 for a deleted or purged one, 409 for a signed or encrypted
/// vCon, a legal hold, or a shared part, 412 for a tag that is not
/// current, 422 for a vCon that cannot be rewritten, 503 with `Retry-After`
/// when the vCon has no room among the bodies held at once or the tenant has
/// as many erasures under way as it may ([`super::Bodies`]). Each answer is
/// counted in the process's metrics by its outcome ([`crate::metrics`]),
/// once the pipeline has admitted it: a request with no valid key, or
/// with a key that may not delete, is answered and not counted, so no one
/// without a delete key moves the count.
///
/// An admitted erasure goes on when its client is gone: it ends in one record
/// and one count, as if the client had waited. A client with a short time limit
/// would else ask for ever, get nothing erased, and leave no trace of it. A
/// server that stops ends it after the step it is in: before the last one
/// nothing is changed and nothing recorded.
pub(super) async fn erase_party(
    State(app): State<Arc<App>>,
    UriPath(uuid): UriPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let action = Action::EraseParty;
    let (admitted, body) = match admit_with_body(&app, &headers, body, Scope::Delete, action).await
    {
        Ok(admitted) => admitted,
        Err(problem) => return problem.into_response(),
    };
    let Some(erasing) = app.bodies.erasing(admitted.tenant) else {
        let problem = Problem::Store(StoreError::Busy);
        let entry = refusal(admitted.caller.key, action, problem);
        let (outcome, answer) = refused(app.refuse(Some(admitted.tenant), entry, problem).await);
        app.tenants.metrics().erase_party(outcome);
        return answer;
    };
    let erasure = to_the_end(async move {
        let _erasing = erasing;
        let (outcome, answer) = erase(&app, &uuid, &headers, admitted, body).await;
        app.tenants.metrics().erase_party(outcome);
        answer
    });
    erasure
        .await
        .unwrap_or_else(|| Problem::Store(StoreError::Io).into_response())
}

/// The outcome of a problem's answer: its type's name.
fn refused(problem: Problem) -> (&'static str, Response) {
    (problem.name().0, problem.into_response())
}

/// The route's work: its answer, with its outcome, `done` or the type of
/// the problem it is refused with.
async fn erase(
    app: &Arc<App>,
    uuid: &str,
    headers: &HeaderMap,
    admitted: Admitted,
    body: Bytes,
) -> (&'static str, Response) {
    let action = Action::EraseParty;
    let (shared, key, tenant) = (app, admitted.caller.key, admitted.tenant);
    let refuse = |problem| async move {
        let entry = refusal(key, action, problem);
        refused(shared.refuse(Some(tenant), entry, problem).await)
    };
    let Some(uuid) = vcon::parse_uuid(uuid) else {
        return refuse(Problem::BadPathUuid).await;
    };
    let current = match if_match(headers) {
        None => return refuse(Problem::PreconditionRequired).await,
        Some(None) => return refuse(Problem::Store(StoreError::PreconditionFailed)).await,
        Some(Some(current)) => current,
    };
    let Some(request) = parse(&body) else {
        return refuse(Problem::InvalidBody).await;
    };
    // Its few bytes count as the tenant's, and a vCon larger than what the
    // tenant's reads may have is read only when the tenant holds nothing.
    drop(body);
    // Store records what it erased or refused.
    match erased(app, admitted.store, (key, tenant), uuid, current, request).await {
        Ok(done) => (
            "done",
            (
                StatusCode::OK,
                [
                    (CONTENT_TYPE, "application/json".to_owned()),
                    (ETAG, entity_tag(done.version)),
                ],
                answer(&done).to_string(),
            )
                .into_response(),
        ),
        Err(error) => match error {
            EraseError::Store(StoreError::NoRoom) => refused(Problem::NoRoom),
            EraseError::Store(error) => refused(failed(error)),
            EraseError::UnderHold => refused(Problem::UnderHold),
            EraseError::PartyNotFound => refused(Problem::PartyNotFound),
            EraseError::PartyShared(shared) => {
                (Problem::PartyShared.name().0, shared_problem(&shared))
            }
            EraseError::Unsupported => refused(Problem::ErasureUnsupported),
            EraseError::NotTheParty => unreachable!("only a restore names a fingerprint"),
        },
    }
}

/// The erasure, in three steps. The first reads the vCon and the last writes
/// it anew: each waits for the tenant's catalog and for the storage, which can
/// be slow. The one between needs a CPU and several copies of the vCon, so it
/// has a turn, and it alone: every tenant waits for the same turns.
///
/// The vCon counts in the room for bodies from before it is read until the
/// end, twice, since the new version has its sealed copy beside it.
///
/// What happens to the vCon between two steps is the last one's to find: it
/// checks the state again before it writes.
async fn erased(
    app: &App,
    store: Arc<Store>,
    (key, tenant): (KeyId, TenantId),
    uuid: Uuid,
    current: VersionId,
    request: Request,
) -> Result<Erasure, EraseError> {
    let limit = app.limits.inflated;
    let place = app.bodies.answer(tenant, None);
    let (read, store, place) = blocking(move || {
        let room = |bytes| place.hold(counted(bytes)).is_ok();
        let read = store.to_erase(Actor::Key(key), uuid, current, request, &room);
        (read, store, place)
    })
    .await;
    let read = read?;
    let turn = app.bodies.turn(Some(tenant)).await;
    let (rewritten, store, place) = blocking(move || {
        let _turn = turn;
        (store.rewrite(read, None, limit), store, place)
    })
    .await;
    blocking(move || {
        let _place = place;
        store.write_erasure(rewritten)
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use axum::body::Body;
    use axum::extract::State;
    use axum::http::HeaderMap;
    use axum::response::Response;
    use reqwest::Method;
    use serde_json::{Value, json};
    use tokio::runtime::Handle;
    use tokio::sync::Semaphore;
    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
    use tokio::task::JoinHandle;

    use super::super::UriPath;
    use super::super::bodies::Turn;
    use super::super::reveal_routes::{call, get, recorded, stored_as};
    use super::super::tests::pipeline::{LIMIT, Server, problem, server};
    use crate::access::{Scope, Scopes};
    use crate::audit::Actor;
    use crate::store::Store;

    const ERASE: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
    const OTHER: &str = "0199e5c6-0d7a-7c11-8000-000000000001";

    fn path(uuid: &str) -> String {
        format!("/vcons/{uuid}/erase-party")
    }

    /// Alice (party 0) and Bob (party 1); a text of each and, when
    /// `with_call`, a recording of both.
    fn body(with_call: bool) -> Vec<u8> {
        let mut dialog = vec![
            json!({"type": "text", "start": "2026-10-23T12:00:01Z", "parties": 0,
                   "mediatype": "text/plain", "body": "hello from alice", "encoding": "none"}),
            json!({"type": "text", "start": "2026-10-23T12:00:02Z", "parties": 1,
                   "mediatype": "text/plain", "body": "hello from bob", "encoding": "none"}),
        ];
        if with_call {
            dialog.push(json!({"type": "recording", "start": "2026-10-23T12:00:03Z",
                               "duration": 3.5, "parties": [0, 1], "mediatype": "audio/x-mp3",
                               "url": "https://media.example.com/call.mp3",
                               "content_hash": "sha512-abc"}));
        }
        serde_json::to_vec(&json!({
            "vcon": "0.4.0",
            "uuid": ERASE, "created_at": "2026-10-23T12:00:00Z", "subject": "s",
            "parties": [{"tel": "+15555550100", "name": "Alice"},
                        {"tel": "+15555550101", "name": "Bob"}],
            "dialog": dialog, "analysis": [], "attachments": []
        }))
        .expect("json")
    }

    async fn stored(s: &Server, with_call: bool) -> String {
        stored_as(s, "application/vcon", body(with_call)).await
    }

    async fn post(
        s: &Server,
        uuid: &str,
        token: &str,
        tag: &str,
        body: &Value,
    ) -> reqwest::Response {
        s.client()
            .post(s.url(&path(uuid)))
            .bearer_auth(token)
            .header("if-match", tag)
            .json(body)
            .send()
            .await
            .expect("an answer")
    }

    async fn current(s: &Server, reader: &str) -> Value {
        let read = get(s, &format!("/vcons/{ERASE}"), reader).await;
        serde_json::from_slice(&read.bytes().await.expect("body")).expect("json")
    }

    /// Alice and Bob without a dialog, under a uuid of its own: small, since
    /// the test holds one for each core.
    fn numbered(n: usize) -> (String, Vec<u8>) {
        let uuid = format!("01a07da8-c2bb-83e5-b9a2-{n:012x}");
        let mut vcon: Value = serde_json::from_slice(&body(false)).expect("json");
        vcon["uuid"] = json!(uuid);
        vcon["dialog"] = json!([]);
        (uuid, serde_json::to_vec(&vcon).expect("json"))
    }

    /// An erasure of party 0 by the route itself and no client: dropped, it
    /// is dropped at once.
    fn alone(s: &Server, uuid: &str, token: &str, tag: &str) -> JoinHandle<Response> {
        let mut headers = HeaderMap::new();
        let bearer = format!("Bearer {token}");
        headers.insert("authorization", bearer.parse().expect("a header"));
        headers.insert("if-match", tag.parse().expect("a header"));
        tokio::spawn(super::erase_party(
            State(s.app.clone()),
            UriPath(uuid.to_owned()),
            headers,
            Body::from(json!({"party": 0}).to_string()),
        ))
    }

    /// Every turn to read a vCon, for the operator: no erasure is worked out
    /// until they are dropped.
    async fn every_turn(s: &Server) -> Vec<Turn> {
        let turns = std::thread::available_parallelism().map_or(1, usize::from);
        let mut taken = Vec::new();
        for _ in 0..turns {
            taken.push(s.app.bodies.turn(None).await);
        }
        taken
    }

    /// Stops each write of `store` between its object and its last
    /// transaction, when it has said so, until `go` lets it end.
    fn stand_still(
        store: &Arc<Store>,
        stands: UnboundedSender<()>,
        go: Arc<Semaphore>,
        runtime: Handle,
    ) {
        let again = Arc::downgrade(store);
        store.on_between(Box::new(move || {
            let store = again.upgrade().expect("the store is open");
            // The next write finds a hook before this one says it stands.
            stand_still(&store, stands.clone(), go.clone(), runtime.clone());
            stands.send(()).expect("the test listens");
            runtime
                .block_on(go.acquire())
                .expect("never closed")
                .forget();
        }));
    }

    /// Erasures that wait for their storage, as many as there are turns to
    /// read a vCon, hold up no other tenant.
    #[tokio::test]
    async fn erasures_that_wait_keep_no_other_tenant_from_storing() {
        const PATIENCE: Duration = Duration::from_secs(20);
        let s = Arc::new(server().await);
        let turns = std::thread::available_parallelism().map_or(1, usize::from);
        let mut vcons = Vec::new();
        for n in 0..turns {
            let (uuid, body) = numbered(n);
            let tag = stored_as(&s, "application/vcon", body).await;
            vcons.push((uuid, tag));
        }
        let (stands, mut standing) = unbounded_channel();
        let go = Arc::new(Semaphore::new(0));
        let store = s.tenants.store(s.tenant).expect("a store");
        stand_still(&store, stands, go.clone(), Handle::current());
        let deleter = s.key(&[Scope::Delete]);
        let mut erasures = Vec::new();
        for (uuid, tag) in vcons {
            let (s, deleter) = (s.clone(), deleter.clone());
            erasures.push(tokio::spawn(async move {
                post(&s, &uuid, &deleter, &tag, &json!({"party": 0}))
                    .await
                    .status()
            }));
            tokio::time::timeout(PATIENCE, standing.recv())
                .await
                .expect("the erasure comes to its last transaction")
                .expect("it says so");
        }

        let other = s
            .tenants
            .create(Actor::Cli, "other", None)
            .expect("a tenant");
        let writer = s
            .tenants
            .create_key(
                Actor::Cli,
                Some(other),
                Scopes::of(&[Scope::Write]),
                "writer",
            )
            .expect("a key")
            .token;
        let store = s
            .client()
            .post(s.url("/vcons"))
            .bearer_auth(writer)
            .header("content-type", "application/vcon")
            .body(body(false))
            .send();
        let answer = tokio::time::timeout(PATIENCE, store).await;
        go.add_permits(turns);

        let answer = answer
            .expect("the other tenant does not wait for them")
            .expect("an answer");
        assert_eq!(answer.status(), 201, "it stores");
        for erasure in erasures {
            assert_eq!(
                erasure.await.expect("joins"),
                200,
                "and each erasure is done"
            );
        }
    }

    /// An erasure whose client leaves while it waits is done all the same,
    /// and recorded once.
    #[tokio::test]
    async fn an_erasure_whose_client_left_is_done_and_recorded_once() {
        const PATIENCE: Duration = Duration::from_secs(20);
        let s = server().await;
        let tag = stored(&s, false).await;
        let taken = every_turn(&s).await;
        let request = alone(&s, ERASE, &s.key(&[Scope::Delete]), &tag);
        // The vCon takes room, more than the request does, once the erasure
        // has found it. Then it waits for a turn.
        let has_all_but = |rest: usize| {
            let place = s.app.bodies.place(Some(s.tenant));
            place.fits(2 * LIMIT - rest)
        };
        let deadline = std::time::Instant::now() + PATIENCE;
        while has_all_but(256) {
            assert!(
                std::time::Instant::now() < deadline,
                "the erasure reads the vCon"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        request.abort();
        assert!(
            request.await.expect_err("dropped").is_cancelled(),
            "the request ends unanswered"
        );
        let erasures = || {
            let mut log = recorded(&s);
            log.retain(|(action, ..)| action == "erase_party");
            log
        };
        assert!(erasures().is_empty(), "nothing is done without a turn");
        drop(taken);

        while erasures().is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "the erasure goes on without its client"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Its room is given back when it has ended.
        while !has_all_but(0) {
            assert!(
                std::time::Instant::now() < deadline,
                "the erasure comes to its end"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let log = erasures();
        assert_eq!(log.len(), 1, "one record: {log:?}");
        assert_eq!(log[0].1, 200, "it is done: {log:?}");
        assert_eq!(
            current(&s, &s.key(&[Scope::Read])).await["parties"][0],
            json!({}),
            "the party is erased"
        );
    }

    /// The route holds one Store from its first step to its last, and a
    /// rotation of the tenant's key waits for it. With a Store fetched anew
    /// for a step, the erasure would be refused, or end after the rotation.
    #[tokio::test]
    async fn a_rotation_waits_for_an_erasure_on_its_way_through_the_route() {
        const PATIENCE: Duration = Duration::from_secs(20);
        let s = server().await;
        let tag = stored(&s, false).await;
        let taken = every_turn(&s).await;
        let erasure = alone(&s, ERASE, &s.key(&[Scope::Delete]), &tag);
        let deadline = std::time::Instant::now() + PATIENCE;
        while s.app.bodies.erasures_of(s.tenant) == 0 {
            assert!(std::time::Instant::now() < deadline, "the erasure begins");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let (tenants, tenant) = (s.tenants.clone(), s.tenant);
        let rotation =
            tokio::task::spawn_blocking(move || tenants.rekey_tenant(Actor::Cli, tenant));
        while s.tenants.store(s.tenant).is_ok() {
            assert!(
                std::time::Instant::now() < deadline,
                "the rotation closes the tenant"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(taken);

        let answer = tokio::time::timeout(PATIENCE, erasure)
            .await
            .expect("the erasure ends")
            .expect("joins");
        assert_eq!(answer.status(), 200, "it is done, though the tenant closes");
        tokio::time::timeout(PATIENCE, rotation)
            .await
            .expect("the rotation ends once the erasure has")
            .expect("joins")
            .expect("rotated");
        let log: Vec<String> = recorded(&s).into_iter().map(|(what, ..)| what).collect();
        assert_eq!(
            log[log.len() - 2..],
            ["erase_party", "rekey_tenant"],
            "the rotation came after it"
        );
        let now = current(&s, &s.key(&[Scope::Read])).await;
        assert_eq!(now["parties"][0], json!({}), "the party is erased");
        assert_eq!(
            now["parties"][1]["name"], "Bob",
            "and the vCon opens under the new key"
        );
    }

    /// A tenant has a number of erasures under way, with a client or without,
    /// and one more is refused until one has ended.
    #[tokio::test]
    async fn erasures_whose_clients_left_are_so_many_at_a_time() {
        const PATIENCE: Duration = Duration::from_secs(20);
        let s = server().await;
        let most = s.app.bodies.most_erasures;
        let mut vcons = Vec::new();
        for n in 0..=most {
            let (uuid, body) = numbered(n);
            let tag = stored_as(&s, "application/vcon", body).await;
            vcons.push((uuid, tag));
        }
        let taken = every_turn(&s).await;
        let deadline = std::time::Instant::now() + PATIENCE;
        let under_way = async |wanted: usize| {
            while s.app.bodies.erasures_of(s.tenant) != wanted {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{wanted} are under way"
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let deleter = s.key(&[Scope::Delete]);
        let (last, last_tag) = vcons.pop().expect("one more than a tenant may");
        for (n, (uuid, tag)) in (1..).zip(&vcons) {
            let request = alone(&s, uuid, &deleter, tag);
            under_way(n).await;
            request.abort();
            assert!(
                request.await.expect_err("dropped").is_cancelled(),
                "request {n} ends unanswered"
            );
        }

        let asked = json!({"party": 0});
        let one_more = post(&s, &last, &deleter, &last_tag, &asked);
        let answer = tokio::time::timeout(PATIENCE, one_more)
            .await
            .expect("it waits for none of them");
        assert_eq!(answer.status(), 503, "the tenant has as many as it may");
        assert!(
            answer.headers().contains_key("retry-after"),
            "they will end: {:?}",
            answer.headers()
        );
        assert_eq!(problem(answer).await, "unavailable", "the problem");
        drop(taken);
        under_way(0).await;
        let answer = post(&s, &last, &deleter, &last_tag, &asked).await;
        assert_eq!(answer.status(), 200, "later it is done");
        let statuses = |wanted: u64| {
            recorded(&s)
                .iter()
                .filter(|(action, status, ..)| action == "erase_party" && *status == wanted)
                .count()
        };
        assert_eq!(statuses(503), 1, "the refusal is recorded");
        assert_eq!(statuses(200), most + 1, "and so is each erasure");
    }

    /// Only the work takes a turn: what the catalog refuses is answered
    /// while all turns are taken.
    #[tokio::test]
    async fn an_erasure_asks_the_catalog_before_it_takes_a_turn() {
        let s = server().await;
        let taken = every_turn(&s).await;
        let deleter = s.key(&[Scope::Delete]);
        let tag = "\"5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\"";
        let asked = json!({"party": 0});
        let erasure = post(&s, OTHER, &deleter, tag, &asked);
        let answer = tokio::time::timeout(Duration::from_secs(20), erasure)
            .await
            .expect("it waits for no turn");
        drop(taken);
        assert_eq!(answer.status(), 404, "no such vCon");
    }

    /// The vCon counts as a body from before it is read.
    #[tokio::test]
    async fn an_erasure_with_no_room_is_refused_recorded_and_done_later() {
        let s = server().await;
        let tag = stored(&s, false).await;
        let (deleter, asked) = (s.key(&[Scope::Delete]), json!({"party": 0}));
        let held = s.app.bodies.place(Some(s.tenant));
        // The rest is room for the request, and not for the vCon.
        held.take(2 * LIMIT - 256).expect("room");

        let answer = post(&s, ERASE, &deleter, &tag, &asked).await;

        assert_eq!(answer.status(), 503, "there is no room for the vCon");
        assert!(
            answer.headers().contains_key("retry-after"),
            "there will be: {:?}",
            answer.headers()
        );
        assert_eq!(problem(answer).await, "unavailable", "the problem");
        assert!(
            recorded(&s)
                .iter()
                .any(|(action, status, ..)| action == "erase_party" && *status == 503),
            "recorded: {:?}",
            recorded(&s)
        );
        drop(held);
        let answer = post(&s, ERASE, &deleter, &tag, &asked).await;
        assert_eq!(answer.status(), 200, "nothing had changed");
    }

    /// A tenant with no byte left erases a party of a vCon that has one
    /// version: a full tenant must be able to do what it is asked by law.
    #[tokio::test]
    async fn a_tenant_over_its_quota_still_erases() {
        let s = server().await;
        let tag = stored(&s, false).await;
        s.app.quotas.set_default(crate::limits::Quota {
            bytes: Some(1),
            vcons: Some(1),
        });
        let refused = s
            .client()
            .put(s.url(&format!("/vcons/{ERASE}")))
            .bearer_auth(s.key(&[Scope::Write]))
            .header("content-type", "application/vcon")
            .header("if-match", &tag)
            .body(body(true))
            .send()
            .await
            .expect("an answer");
        assert_eq!(refused.status(), 507, "the tenant is full: no replace");

        let answer = post(
            &s,
            ERASE,
            &s.key(&[Scope::Delete]),
            &tag,
            &json!({"party": 0}),
        )
        .await;

        assert_eq!(answer.status(), 200, "and the erasure goes through");
        assert_eq!(
            current(&s, &s.key(&[Scope::Read])).await["parties"][0],
            json!({}),
            "the party is erased"
        );
    }

    #[tokio::test]
    async fn a_key_with_delete_erases_a_party_and_gets_indices_back() {
        let s = server().await;
        let tag = stored(&s, false).await;
        let (deleter, reader) = (s.key(&[Scope::Delete]), s.key(&[Scope::Read]));

        let answer = post(&s, ERASE, &deleter, &tag, &json!({"party": 0})).await;

        assert_eq!(answer.status(), 200, "answer.status() == 200");
        let new_tag = answer.headers()["etag"].to_str().expect("tag").to_owned();
        assert_ne!(new_tag, tag, "a new version, a new tag");
        let text = answer.text().await.expect("body");
        let said: Value = serde_json::from_str(&text).expect("json");
        assert_eq!(said["party"], 0, "said[\"party\"] == 0");
        assert_eq!(
            said["erased"]["dialog"],
            json!([0]),
            "said[\"erased\"][\"dialog\"] == json!([0])"
        );
        assert_eq!(said["versions_purged"], 1, "said[\"versions_purged\"] == 1");
        assert_eq!(
            said["version"],
            new_tag.trim_matches('"'),
            "said[\"version\"] == new_tag.trim_matches('\"')"
        );
        assert!(
            !text.contains("Alice") && !text.contains("alice") && !text.contains("+1555555"),
            "no content in the answer: {text}"
        );
        let now = current(&s, &reader).await;
        assert_eq!(
            now["parties"][0],
            json!({}),
            "now[\"parties\"][0] == json!({{}})"
        );
        assert_eq!(
            now["parties"][1]["name"], "Bob",
            "now[\"parties\"][1][\"name\"] == \"Bob\""
        );
        assert_eq!(
            now["redacted"]["type"], "party-erasure",
            "now[\"redacted\"][\"type\"] == \"party-erasure\""
        );
        let log = recorded(&s);
        assert!(
            log.iter()
                .any(|(action, status, target, version)| action == "erase_party"
                    && *status == 200
                    && *target == json!(format!("{ERASE}/0"))
                    && *version == json!(new_tag.trim_matches('"'))),
            "recorded: {log:?}"
        );
        assert!(
            log.iter().any(|(action, _, _, _)| action == "purge"),
            "log.iter().any(|(action, _, _, _)| action == \"purge\")"
        );
    }

    /// Alice and Bob in one session of a vCon of 0.5.0: a message of hers,
    /// a recording of both, two events of hers, and an analysis and an
    /// attachment of the session.
    fn body_0_5_0() -> Vec<u8> {
        serde_json::to_vec(&json!({
            "vcon": "0.5.0", "uuid": ERASE, "created_at": "2026-10-23T12:00:00Z",
            "subject": "s",
            "parties": [{"tel": "+15555550100", "name": "Alice"},
                        {"tel": "+15555550101", "name": "Bob"}],
            "sessions": [{"start": "2026-10-23T12:00:00Z", "parties": [0, 1], "originator": 0,
                          "dialog": [0, 1],
                          "session_id": {"local": "alice-leg", "remote": "bob-leg"}}],
            "events": [
                {"type": "join", "time": "2026-10-23T12:00:00Z", "sessions": 0, "party": 0},
                {"type": "keydown", "time": "2026-10-23T12:00:04Z", "sessions": 0, "party": 0,
                 "button": "5"}
            ],
            "dialog": [
                {"type": "text", "start": "2026-10-23T12:00:01Z", "parties": 0,
                 "mediatype": "text/plain", "body": "hello from alice", "encoding": "none"},
                {"type": "recording", "start": "2026-10-23T12:00:03Z", "duration": 3.5,
                 "parties": [0, 1], "mediatype": "audio/x-mp3",
                 "url": "https://media.example.com/call.mp3", "content_hash": "sha512-abc"}
            ],
            "analysis": [{"type": "summary", "sessions": 0, "vendor": "example",
                          "body": "alice called bob", "encoding": "none"}],
            "attachments": [{"purpose": "note", "start": "2026-10-23T12:00:00Z", "party": 0, "session": 0,
                             "mediatype": "text/plain", "body": "a note of alice",
                             "encoding": "none"}]
        }))
        .expect("json")
    }

    /// The uuid of `body` as the reader takes it for a create: every rule
    /// of the version the vCon names holds.
    fn taken(body: &[u8]) -> Result<String, vcon::read::Rejection> {
        vcon::read::inspect(
            body,
            None,
            &vcon::read::Limits::new(1 << 20),
            &std::collections::BTreeSet::new(),
        )
        .map(|found| found.uuid.to_string())
    }

    /// Every body the server makes or returns of an erased vCon is a vCon
    /// of the version it names: a producer can send it back.
    #[tokio::test]
    async fn what_the_server_returns_of_an_erased_vcon_keeps_the_rules_of_its_version() {
        let mut legacy: Value = serde_json::from_slice(&body(true)).expect("json");
        legacy["vcon"] = json!("0.4.0");
        let legacy = serde_json::to_vec(&legacy).expect("json");
        for (stored_body, marker, other) in [
            (body_0_5_0(), "redacted_from", "redacted"),
            (legacy, "redacted", "redacted_from"),
        ] {
            let s = server().await;
            assert_eq!(
                taken(&stored_body).as_deref(),
                Ok(ERASE),
                "the vCon keeps the rules before the erasure"
            );
            let tag = stored_as(&s, "application/vcon", stored_body).await;
            let (deleter, reader, legal) = (
                s.key(&[Scope::Delete]),
                s.key(&[Scope::Read]),
                s.key(&[Scope::Legal]),
            );
            let answer = post(
                &s,
                ERASE,
                &deleter,
                &tag,
                &json!({"party": 0, "shared": "erase"}),
            )
            .await;
            assert_eq!(answer.status(), 200, "the erasure is done ({marker})");
            let said: Value = answer.json().await.expect("json");
            if marker == "redacted_from" {
                assert_eq!(said["erased"]["sessions"], json!([0]), "her session");
                assert_eq!(said["erased"]["events"], json!([1]), "the key she pressed");
                assert_eq!(said["erased"]["analysis"], json!([0]), "of her session");
                assert_eq!(said["erased"]["attachments"], json!([0]), "her note");
            } else {
                assert_eq!(
                    said["erased"]["sessions"],
                    json!([]),
                    "0.4.0 has no session"
                );
                assert_eq!(said["erased"]["events"], json!([]), "0.4.0 has no event");
            }
            assert_eq!(
                said["erased"]["dialog"].as_array().map(Vec::len),
                Some(2),
                "dialogs"
            );

            // The read, the legal read and the body behind every other
            // view are the bytes of the new version.
            let read = get(&s, &format!("/vcons/{ERASE}"), &reader).await;
            assert_eq!(read.status(), 200, "the read ({marker})");
            let read = read.bytes().await.expect("body");
            assert_eq!(
                taken(&read).as_deref(),
                Ok(ERASE),
                "the erased vCon keeps every rule of its version ({marker})"
            );
            let now: Value = serde_json::from_slice(&read).expect("json");
            assert_eq!(
                now[marker],
                json!({"type": "party-erasure"}),
                "marked in its own syntax"
            );
            assert!(now.get(other).is_none(), "and not in the other's ({other})");
            assert_eq!(now["parties"][0], json!({}), "the placeholder");
            let text = String::from_utf8_lossy(&read).to_lowercase();
            assert!(
                !text.contains("alice") && !text.contains("+15555550100"),
                "nothing of her is left: {text}"
            );

            let legal_read = get(&s, &format!("/legal/vcons/{ERASE}"), &legal).await;
            assert_eq!(legal_read.status(), 200, "the legal read ({marker})");
            assert_eq!(
                legal_read.bytes().await.expect("body"),
                read,
                "the legal read answers the same vCon"
            );

            // What an export at `full` copies is read from it.
            let fields = vcon::read::fields(&read, &vcon::read::Limits::new(1 << 20))
                .expect("a vCon")
                .expect("unsigned");
            assert_eq!(
                fields.parties.as_ref().map(Vec::len),
                Some(2),
                "both parties are still counted"
            );
            assert_eq!(
                fields.parties.expect("parties")[0],
                vcon::read::Party::default(),
                "the erased party has no member to export"
            );

            let masked = get(&s, &format!("/vcons/{ERASE}?view=masked"), &reader).await;
            assert_eq!(masked.status(), 200, "the masked view ({marker})");
            let view: Value = masked.json().await.expect("json");
            assert_eq!(
                view["parties"][0], "Party 1: no number, address or name",
                "the masked view of the erased party"
            );
            let dialogs = if marker == "redacted_from" { 2 } else { 3 };
            assert_eq!(
                view["dialogs"], dialogs,
                "and of the dialogs, which stay in their places"
            );
        }
    }

    #[tokio::test]
    async fn only_a_key_with_delete_erases() {
        let s = server().await;
        let tag = stored(&s, false).await;
        let others = s.key(&[Scope::Read, Scope::Write, Scope::Legal]);

        let answer = post(&s, ERASE, &others, &tag, &json!({"party": 0})).await;

        assert_eq!(answer.status(), 403, "answer.status() == 403");
        assert!(
            !recorded(&s)
                .iter()
                .any(|(action, status, _, _)| action == "erase_party" && *status == 200),
            "!recorded(&s) .iter() .any(|(action, status, _, _)| action == \"eras..."
        );
    }

    #[tokio::test]
    async fn a_missing_key_is_401_and_a_bad_uuid_is_400() {
        let s = server().await;
        let answer = s
            .client()
            .post(s.url(&path(ERASE)))
            .json(&json!({"party": 0}))
            .send()
            .await
            .expect("an answer");
        assert_eq!(answer.status(), 401, "answer.status() == 401");
        let deleter = s.key(&[Scope::Delete]);
        let answer = post(&s, "not-a-uuid", &deleter, "\"x\"", &json!({"party": 0})).await;
        assert_eq!(answer.status(), 400, "answer.status() == 400");
        assert_eq!(
            problem(answer).await,
            "bad-path-uuid",
            "problem(answer).await == \"bad-path-uuid\""
        );
    }

    #[tokio::test]
    async fn the_tag_is_required_and_must_be_the_current_one() {
        let s = server().await;
        let tag = stored(&s, false).await;
        let deleter = s.key(&[Scope::Delete]);
        let none = s
            .client()
            .post(s.url(&path(ERASE)))
            .bearer_auth(&deleter)
            .json(&json!({"party": 0}))
            .send()
            .await
            .expect("an answer");
        assert_eq!(none.status(), 428, "none.status() == 428");
        assert_eq!(
            problem(none).await,
            "precondition-required",
            "problem(none).await == \"precondition-required\""
        );

        for wrong in ["*", "W/\"x\"", "\"01a07da8c2bb83e5b9a2279e0d16bc46\""] {
            let answer = post(&s, ERASE, &deleter, wrong, &json!({"party": 0})).await;
            assert_eq!(answer.status(), 412, "{wrong}");
            assert_eq!(
                problem(answer).await,
                "precondition-failed",
                "problem(answer).await == \"precondition-failed\""
            );
        }
        let reader = s.key(&[Scope::Read]);
        assert_eq!(
            current(&s, &reader).await["parties"][0]["name"],
            "Alice",
            "current(&s, &reader).await[\"parties\"][0][\"name\"] == \"Alice\""
        );
        let right = post(&s, ERASE, &deleter, &tag, &json!({"party": 0})).await;
        assert_eq!(right.status(), 200, "right.status() == 200");
    }

    #[tokio::test]
    async fn a_body_that_is_not_the_one_the_route_takes_is_422_but_a_whole_float_is_a_party() {
        let s = server().await;
        let tag = stored(&s, false).await;
        let deleter = s.key(&[Scope::Delete]);
        for bad in [
            json!({}),
            json!({"party": "0"}),
            json!({"party": 0.5}),
            json!({"party": -1}),
            json!({"party": -0.5}),
            json!({"party": 1e300}),
            json!({"party": null}),
            json!({"party": 0, "shared": "yes"}),
            json!({"party": 0, "shared": true}),
            json!({"party": 0, "subject": true}),
            json!({"party": 0, "subject": "keep"}),
            json!({"party": 0, "times": "exact"}),
            json!({"party": 0, "times": null}),
            json!({"party": 0, "extra": 1}),
            json!([0]),
        ] {
            let answer = post(&s, ERASE, &deleter, &tag, &bad).await;
            assert_eq!(answer.status(), 422, "{bad}");
            assert_eq!(problem(answer).await, "invalid-body", "{bad}");
        }
        let raw = s
            .client()
            .post(s.url(&path(ERASE)))
            .bearer_auth(&deleter)
            .header("if-match", &tag)
            .body("not json")
            .send()
            .await
            .expect("an answer");
        assert_eq!(raw.status(), 422, "raw.status() == 422");
        let reader = s.key(&[Scope::Read]);
        assert_eq!(
            current(&s, &reader).await["parties"][0]["name"],
            "Alice",
            "current(&s, &reader).await[\"parties\"][0][\"name\"] == \"Alice\""
        );
        let whole = post(&s, ERASE, &deleter, &tag, &json!({"party": 0.0})).await;
        assert_eq!(whole.status(), 200, "0.0 is the integer 0 to JSON Schema");
        assert_eq!(
            current(&s, &reader).await["parties"][0],
            json!({}),
            "party 0.0 erased party 0"
        );
    }

    #[tokio::test]
    async fn a_shared_part_is_listed_and_the_request_may_be_sent_again_allowing_it() {
        let s = server().await;
        let tag = stored(&s, true).await;
        let deleter = s.key(&[Scope::Delete]);

        let answer = post(&s, ERASE, &deleter, &tag, &json!({"party": 0})).await;

        assert_eq!(answer.status(), 409, "answer.status() == 409");
        let said: Value = answer.json().await.expect("json");
        assert!(
            said["type"]
                .as_str()
                .expect("type")
                .ends_with("/party-shared"),
            "said[\"type\"] .as_str() .expect(\"type\") .ends_with(\"/party-shared\")"
        );
        assert_eq!(
            said["shared"]["dialog"],
            json!([2]),
            "said[\"shared\"][\"dialog\"] == json!([2])"
        );

        let again = post(
            &s,
            ERASE,
            &deleter,
            &tag,
            &json!({"party": 0, "shared": "erase"}),
        )
        .await;
        assert_eq!(again.status(), 200, "again.status() == 200");
        let said: Value = again.json().await.expect("json");
        assert_eq!(
            said["erased"]["dialog"],
            json!([0, 2]),
            "said[\"erased\"][\"dialog\"] == json!([0, 2])"
        );
        assert_eq!(
            said["external"],
            json!([2]),
            "said[\"external\"] == json!([2])"
        );
    }

    #[tokio::test]
    async fn a_party_that_is_not_there_is_404_and_a_legal_hold_is_409() {
        let s = server().await;
        let tag = stored(&s, false).await;
        let (deleter, legal) = (s.key(&[Scope::Delete]), s.key(&[Scope::Legal]));

        let answer = post(&s, ERASE, &deleter, &tag, &json!({"party": 9})).await;
        assert_eq!(answer.status(), 404, "answer.status() == 404");
        assert_eq!(
            problem(answer).await,
            "party-not-found",
            "problem(answer).await == \"party-not-found\""
        );

        let held = call(
            &s,
            Method::PUT,
            &format!("/legal/vcons/{ERASE}/hold"),
            &legal,
        )
        .await;
        assert_eq!(held.status(), 204, "held.status() == 204");
        let answer = post(&s, ERASE, &deleter, &tag, &json!({"party": 0})).await;
        assert_eq!(answer.status(), 409, "answer.status() == 409");
        assert_eq!(
            problem(answer).await,
            "under-hold",
            "problem(answer).await == \"under-hold\""
        );
        let reader = s.key(&[Scope::Read]);
        assert_eq!(
            current(&s, &reader).await["parties"][0]["name"],
            "Alice",
            "current(&s, &reader).await[\"parties\"][0][\"name\"] == \"Alice\""
        );
        let log = recorded(&s);
        for status in [404, 409] {
            assert!(
                log.iter()
                    .any(|(action, got, _, _)| action == "erase_party" && *got == status),
                "an erase_party of {status} is recorded: {log:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_uuid_never_stored_is_404_and_a_deleted_one_is_410() {
        let s = server().await;
        let tag = stored(&s, false).await;
        let deleter = s.key(&[Scope::Delete]);

        let answer = post(&s, OTHER, &deleter, &tag, &json!({"party": 0})).await;
        assert_eq!(answer.status(), 404, "answer.status() == 404");
        assert_eq!(
            problem(answer).await,
            "not-found",
            "problem(answer).await == \"not-found\""
        );

        let gone = call(&s, Method::DELETE, &format!("/vcons/{ERASE}"), &deleter).await;
        assert_eq!(gone.status(), 204, "gone.status() == 204");
        let answer = post(&s, ERASE, &deleter, &tag, &json!({"party": 0})).await;
        assert_eq!(answer.status(), 410, "answer.status() == 410");
        assert_eq!(
            problem(answer).await,
            "gone",
            "problem(answer).await == \"gone\""
        );
    }

    #[tokio::test]
    async fn a_vcon_with_an_amended_member_is_422() {
        let s = server().await;
        let text = String::from_utf8(body(false)).expect("text").replacen(
            "\"analysis\"",
            "\"amended\":{\"uuid\":\"11111111-2222-3333-4444-555555555555\"},\"analysis\"",
            1,
        );
        let tag = stored_as(&s, "application/vcon", text.into_bytes()).await;
        let deleter = s.key(&[Scope::Delete]);

        let answer = post(&s, ERASE, &deleter, &tag, &json!({"party": 0})).await;

        assert_eq!(answer.status(), 422, "answer.status() == 422");
        assert_eq!(
            problem(answer).await,
            "erasure-unsupported",
            "problem(answer).await == \"erasure-unsupported\""
        );
    }
}
