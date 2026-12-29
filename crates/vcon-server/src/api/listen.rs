// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The listener: connections accepted, taken through TLS within a time
//! limit, and served.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::Request;
use axum::http::header::{CONNECTION, CONTENT_LENGTH, EXPECT};
use axum::http::{HeaderValue, Version};
use axum::middleware::{self, Next};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use hyper_util::service::TowerToHyperService;
use rustls::ServerConfig;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;
use tokio_rustls::TlsAcceptor;

mod early_answer;
mod held;

use held::{End, Held, InFlight, Sparse};

/// Where connections come from: a bound socket, or in a test one that
/// fails first.
pub trait Accept {
    /// The next connection, or why none could be taken.
    fn accept(&self) -> impl Future<Output = io::Result<TcpStream>> + Send;

    /// The address the connections come to, for the log, when it is known.
    fn local(&self) -> Option<SocketAddr> {
        None
    }
}

impl Accept for TcpListener {
    async fn accept(&self) -> io::Result<TcpStream> {
        TcpListener::accept(self).await.map(|(tcp, _)| tcp)
    }

    fn local(&self) -> Option<SocketAddr> {
        self.local_addr().ok()
    }
}

/// The address a connection came from, on each of its requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Peer(pub(crate) std::net::IpAddr);

/// The requests an HTTP/2 connection carries at a time: the least that RFC
/// 9113 (section 6.5.2) advises a server to allow. A client with more waits
/// for one to end.
pub(super) const HTTP2_STREAMS: u32 = 100;

/// The bytes of request bodies an HTTP/2 client may send before the server
/// reads them, on one stream and on the whole connection.
const HTTP2_WINDOW: u32 = 1 << 20;

/// The most bytes of an answer that are given to HTTP/2 at a time. It takes
/// the next part once the client has room, and keeps a part it took until the
/// client has all of it, so this is what a client that takes nothing holds for
/// each stream.
const HTTP2_PART: usize = 64 * 1024;

/// The least time between two log lines that say a listener is full.
const FULL_LOG_EVERY: Duration = Duration::from_secs(60);

/// How long a connection may take over each step before it is closed, and
/// how long the listener waits after it could take no connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionLimits {
    /// The TLS handshake, from the connection's start to its end.
    pub handshake: Duration,
    /// The head of the connection's first request, counted from the end
    /// of the handshake, on HTTP/1.1 and HTTP/2.
    pub first_head: Duration,
    /// The head of each HTTP/1.1 request, from its first bytes to its end.
    pub head: Duration,
    /// The wait for the next request on a connection that has had one: on
    /// HTTP/1.1 between requests, on HTTP/2 while no stream is open. The
    /// connection is then told to close, with GOAWAY on HTTP/2. Also the
    /// wait for the client to take a part of an answer that is made: past
    /// it the connection is closed.
    pub idle: Duration,
    /// How long a connection told to close has to end before it is closed.
    pub goodbye: Duration,
    /// The wait after the system refused to hand over a connection, such
    /// as when the process is out of file descriptors.
    pub accept_pause: Duration,
    /// The most connections the listener holds at once. At that number it
    /// takes no more until one ends; the system keeps those that wait.
    pub max: usize,
    /// The most bytes of a request body read and dropped after an answer
    /// given before the body was read, so the connection ends cleanly: the
    /// largest body the server takes (`limits.body`).
    pub drain_bytes: u64,
    /// The longest such a body is read for.
    pub drain_time: Duration,
}

impl Default for ConnectionLimits {
    fn default() -> Self {
        Self {
            handshake: Duration::from_secs(10),
            first_head: Duration::from_secs(30),
            head: Duration::from_secs(30),
            idle: Duration::from_secs(120),
            goodbye: Duration::from_secs(5),
            accept_pause: Duration::from_secs(1),
            max: 512,
            drain_bytes: crate::config::BODY_LIMIT as u64,
            drain_time: DRAIN_TIME,
        }
    }
}

/// [`ConnectionLimits::drain_time`]: as sipnab's listeners (its
/// early_answer.rs), so both servers keep one rule.
pub const DRAIN_TIME: Duration = Duration::from_secs(5);

/// What the listener does after it could take no connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFailure {
    /// Take the next one at once: the failure was that one connection's.
    Next,
    /// Wait first: the failure is the system's and would repeat.
    Pause,
}

/// What follows a failed accept. A connection that ended before it was
/// taken is its own failure; anything else is the system's.
#[must_use]
pub fn after_failure(error: &io::Error) -> AfterFailure {
    match error.kind() {
        io::ErrorKind::ConnectionAborted
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionRefused => AfterFailure::Next,
        _ => AfterFailure::Pause,
    }
}

/// Serves `app` on `listener` over TLS until `shutdown` completes, within
/// the default [`ConnectionLimits`]. A connection whose handshake fails,
/// such as plain HTTP, is dropped; the server goes on.
pub async fn serve(
    listener: impl Accept,
    tls: Arc<ServerConfig>,
    app: Router,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    serve_within(listener, tls, app, shutdown, ConnectionLimits::default()).await
}

/// [`serve`], within `limits`. A failed accept never ends serving: the
/// listener goes on, after `limits.accept_pause` when the failure is the
/// system's ([`after_failure`]). A connection is closed when its
/// handshake is not done within `limits.handshake`, when no request head
/// has arrived within `limits.first_head` of the handshake, when an
/// HTTP/1.1 request head takes longer than `limits.head` from its first
/// bytes, and when it has waited `limits.idle` for its next request or for
/// the client to take an answer. The listener holds at most `limits.max`
/// connections at once.
pub async fn serve_within(
    listener: impl Accept,
    tls: Arc<ServerConfig>,
    app: Router,
    shutdown: impl Future<Output = ()>,
    limits: ConnectionLimits,
) -> io::Result<()> {
    serve_observed(listener, tls, app, shutdown, limits, || {}).await
}

/// [`serve_within`], calling `full` each time the listener finds every
/// one of its places held: once for each time it fills, however long it
/// stays full and however many connections wait. The listener also logs
/// a warning then, at most once a minute.
pub async fn serve_observed(
    listener: impl Accept,
    tls: Arc<ServerConfig>,
    app: Router,
    shutdown: impl Future<Output = ()>,
    limits: ConnectionLimits,
    full: impl Fn(),
) -> io::Result<()> {
    // The profile the configuration was made for, so a refused handshake
    // can be logged by the requirement it failed.
    let profile = crate::tls::Profile::of(tls.crypto_provider()).unwrap_or_default();
    let acceptor = TlsAcceptor::from(tls);
    let mut shutdown = std::pin::pin!(shutdown);
    // One place for each connection held. The listener takes a place
    // before it takes a connection, so at `limits.max` it takes none: the
    // system keeps those that wait, as many as its own queue holds.
    let places = Arc::new(Semaphore::new(limits.max));
    let mut said = Sparse::default();
    loop {
        let place = if let Ok(place) = places.clone().try_acquire_owned() {
            place
        } else {
            full();
            if said.due(Instant::now(), FULL_LOG_EVERY) {
                // The listener's own address, and no caller's: none of
                // those that wait was taken.
                let listener = listener
                    .local()
                    .map_or_else(String::new, |addr| addr.to_string());
                tracing::warn!(
                    %listener,
                    connections = limits.max,
                    "the listener is full: it holds limits.connections connections and takes no more until one ends"
                );
            }
            let Some(place) = next_place(&places, shutdown.as_mut()).await else {
                return Ok(());
            };
            place
        };
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            () = &mut shutdown => return Ok(()),
        };
        let tcp = match accepted {
            Ok(tcp) => tcp,
            Err(error) => {
                if after_failure(&error) == AfterFailure::Pause {
                    // The error's text names no caller: none was taken.
                    tracing::warn!(%error, "no connection could be taken");
                    tokio::select! {
                        () = tokio::time::sleep(limits.accept_pause) => {}
                        () = &mut shutdown => return Ok(()),
                    }
                }
                continue;
            }
        };
        let (acceptor, app) = (acceptor.clone(), app.clone());
        tokio::spawn(async move {
            connection(tcp, acceptor, app, limits, profile).await;
            // The connection has ended: its place is free.
            drop(place);
        });
    }
}

/// One connection, from its handshake to its end. Its own errors end only
/// the connection.
/// The next of `places` to come free, or None once `shutdown` completes
/// first (or the places are closed, which nothing here does). A function
/// of its own: inside the accept loop's `else` block, CodeQL's Rust
/// extractor (2.27.6) failed to expand this `select!` ("macro expansion
/// failed for '$crate::select_priv_declare_output_enum'") and analyzed
/// listen.rs in part, while it expands the two `select!`s that are
/// statements of the loop. The cause in the extractor is not known.
async fn next_place(
    places: &Arc<Semaphore>,
    shutdown: Pin<&mut impl Future<Output = ()>>,
) -> Option<OwnedSemaphorePermit> {
    let place = tokio::select! {
        place = places.clone().acquire_owned() => place,
        () = shutdown => return None,
    };
    place.ok()
}

async fn connection(
    tcp: TcpStream,
    acceptor: TlsAcceptor,
    app: Router,
    limits: ConnectionLimits,
    profile: crate::tls::Profile,
) {
    let peer = tcp.peer_addr().ok().map(|peer| peer.ip());
    // Handshake records and answers are written in more than one part.
    // With Nagle's algorithm on, a later part waits for the client to
    // acknowledge the first, which a client delays by up to 40 ms (Linux):
    // in the scale pilot, reads were p50 3.0 ms and p95 43.5 ms without
    // the option and p95 4.2 ms with it. The option fails only on a socket
    // already gone, which the handshake then finds.
    let _ = tcp.set_nodelay(true);
    let stream = match tokio::time::timeout(limits.handshake, acceptor.accept(tcp)).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(refused)) => {
            crate::tls::count_refused(profile, &refused);
            return;
        }
        Err(_) => return,
    };
    crate::tls::count_agreed(
        stream
            .get_ref()
            .1
            .negotiated_key_exchange_group()
            .map(|g| g.name()),
    );
    crate::tls::unapproved::accepted(peer, stream.get_ref().1);
    // What the connection is doing: told of the bytes that arrive, of
    // each request and of the end of each answer.
    let held = Held::new(stream.get_ref().1.alpn_protocol() == Some(b"h2"));
    let seen = held.clone();
    let app = Router::new()
        .fallback_service(app)
        .layer(middleware::from_fn(
            move |mut request: Request, next: Next| {
                // Where the connection comes from, for a route that counts by
                // source address.
                if let Some(peer) = peer {
                    request.extensions_mut().insert(Peer(peer));
                }
                let http2 = request.version() == Version::HTTP_2;
                let request_in_flight = seen.begin(http2);
                // An HTTP/1 request's body is watched to its end, so that
                // an answer given before it is read ends the connection
                // cleanly (early_answer.rs).
                let watched = (request.version() < Version::HTTP_2
                    && !request.body().is_end_stream())
                .then(|| {
                    let headers = request.headers();
                    let expects_continue = headers
                        .get(EXPECT)
                        .is_some_and(|v| early_answer::is_continue(v.as_bytes()));
                    let declared = headers
                        .get(CONTENT_LENGTH)
                        .and_then(|v| early_answer::content_length(v.as_bytes()));
                    (expects_continue, declared)
                });
                let request = if watched.is_some() {
                    let held = seen.clone();
                    request.map(|body| Body::new(early_answer::Reading::new(body, held)))
                } else {
                    request
                };
                let held = seen.clone();
                async move {
                    let mut answer = next.run(request).await;
                    if let Some((expects_continue, declared)) = watched {
                        let left = held.take_left();
                        let after = early_answer::after_answer(
                            left.is_some(),
                            expects_continue,
                            declared,
                            limits.drain_bytes,
                        );
                        if after != early_answer::AfterAnswer::Keep {
                            answer
                                .headers_mut()
                                .insert(CONNECTION, HeaderValue::from_static("close"));
                        }
                        if let (early_answer::AfterAnswer::CloseAndDrain, Some(rest)) =
                            (after, left)
                        {
                            // Counted as a request in flight while it is
                            // read: the bytes that arrive are its body, not
                            // a request head under the head limit.
                            let reading = held.begin(false);
                            tokio::spawn(async move {
                                early_answer::drain(rest, limits.drain_bytes, limits.drain_time)
                                    .await;
                                drop(reading);
                            });
                        }
                    }
                    answer.map(|body| {
                        Body::new(Answering {
                            body,
                            rest: Bytes::new(),
                            most: if http2 { HTTP2_PART } else { usize::MAX },
                            request: request_in_flight,
                        })
                    })
                }
            },
        ));
    let mut builder = auto::Builder::new(TokioExecutor::new());
    // The limits on a request head are kept here, by `held`: hyper's own
    // limit on a head also counts the wait for the head to begin.
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(None);
    builder
        .http2()
        .max_concurrent_streams(HTTP2_STREAMS)
        .initial_stream_window_size(HTTP2_WINDOW)
        .initial_connection_window_size(HTTP2_WINDOW);
    let stream = Watched {
        stream,
        held: held.clone(),
    };
    let served = builder.serve_connection(TokioIo::new(stream), TowerToHyperService::new(app));
    let mut served = std::pin::pin!(served);
    loop {
        let limit = held.due(&limits);
        let reached = async {
            match limit {
                Some((at, _)) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = &mut served => return,
            () = held.changed() => {}
            // What the connection is doing may have changed while the
            // limit ran out: it is read again.
            () = reached => match held.reached(&limits) {
                Some(End::Close) => return,
                Some(End::Goodbye) => {
                    served.as_mut().graceful_shutdown();
                    held.tell();
                }
                None => {}
            },
        }
    }
}

/// A connection's stream, which tells [`Held`] when bytes arrive on it.
struct Watched<S> {
    stream: S,
    held: Arc<Held>,
}

impl<S: AsyncRead + Unpin> AsyncRead for Watched<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let read = Pin::new(&mut self.stream).poll_read(cx, buf);
        if buf.filled().len() > before {
            self.held.bytes();
        }
        read
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Watched<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }
}

/// The body of an answer. The request it answers is in flight until the
/// body has been sent whole or is dropped.
struct Answering {
    body: Body,
    /// What is left of the part of `body` that is being given on.
    rest: Bytes,
    /// The most bytes given on at a time.
    most: usize,
    request: InFlight,
}

impl HttpBody for Answering {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, axum::Error>>> {
        // hyper asks for the next part once the client has room for the
        // last one, and lets the body go once that was the last.
        self.request.taken();
        if self.rest.is_empty() {
            match std::task::ready!(Pin::new(&mut self.body).poll_frame(cx)) {
                Some(Ok(frame)) => match frame.into_data() {
                    Ok(data) => self.rest = data,
                    Err(trailers) => {
                        self.request.offer();
                        return Poll::Ready(Some(Ok(trailers)));
                    }
                },
                ended => return Poll::Ready(ended),
            }
        }
        // A part shares the bytes of the whole: nothing is copied.
        let part = self.rest.len().min(self.most);
        let part = self.rest.split_to(part);
        self.request.offer();
        Poll::Ready(Some(Ok(http_body::Frame::data(part))))
    }

    fn is_end_stream(&self) -> bool {
        self.rest.is_empty() && self.body.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        let body = self.body.size_hint();
        let rest = self.rest.len() as u64;
        let mut hint = http_body::SizeHint::new();
        hint.set_lower(body.lower() + rest);
        if let Some(upper) = body.upper() {
            hint.set_upper(upper + rest);
        }
        hint
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::net::SocketAddr;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    use axum::routing::get;
    use rustls::pki_types::CertificateDer;
    use rustls::pki_types::pem::PemObject;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::client::TlsStream;

    use super::*;

    /// A listener that fails with each of `failures` in turn before it
    /// takes connections from its socket.
    struct Failing {
        socket: TcpListener,
        failures: Mutex<VecDeque<io::Error>>,
        /// How many times the server has asked it for a connection: the
        /// server asks only with a place in hand, so once this counts past
        /// the connections taken and failures given, the server has dealt
        /// with each of them and waits for the next.
        asked: Arc<AtomicUsize>,
        /// How many connections it has handed over.
        taken: Arc<AtomicUsize>,
        /// A second descriptor of each socket it handed over, so a test
        /// can read the options the server set on its side; kept only
        /// when `keep`, since a copy holds the socket open after the
        /// server closes its own.
        kept: Arc<Mutex<Vec<std::net::TcpStream>>>,
        keep: bool,
    }

    impl Accept for Failing {
        async fn accept(&self) -> io::Result<TcpStream> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let failure = self.failures.lock().expect("the failures").pop_front();
            match failure {
                Some(failure) => Err(failure),
                None => {
                    let tcp = Accept::accept(&self.socket).await?;
                    if self.keep {
                        let copy = std::os::fd::AsFd::as_fd(&tcp).try_clone_to_owned()?;
                        self.kept
                            .lock()
                            .expect("the kept sockets")
                            .push(copy.into());
                    }
                    self.taken.fetch_add(1, Ordering::SeqCst);
                    Ok(tcp)
                }
            }
        }
    }

    /// Limits no test waits out, so only the one a test sets is felt.
    const NEVER: ConnectionLimits = ConnectionLimits {
        handshake: Duration::from_secs(3600),
        first_head: Duration::from_secs(3600),
        head: Duration::from_secs(3600),
        idle: Duration::from_secs(3600),
        goodbye: Duration::from_secs(3600),
        accept_pause: Duration::from_secs(3600),
        max: 10_000,
        drain_bytes: 16 << 20,
        drain_time: Duration::from_secs(3600),
    };

    /// The longest a test waits for the server to do what it should.
    const PATIENCE: Duration = Duration::from_secs(20);

    /// A short limit: long enough to be told from no wait at all. Tests use
    /// it where the time itself is what they test (a limit, a pause, a
    /// client that is slow on purpose). Where a test needs the server to
    /// have reached a state, it waits for that state with [`until`].
    const SHORT: Duration = Duration::from_millis(300);

    /// Waits until `done` holds, checking it each millisecond, and fails
    /// the test naming `what` when it still does not after [`PATIENCE`].
    /// On these tests' one-thread runtime, the server's task has run to
    /// its next wait by the time the check sees its counter move.
    async fn until(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + PATIENCE;
        while !done() {
            assert!(
                Instant::now() < end,
                "{what} did not happen within {PATIENCE:?}"
            );
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    struct Running {
        addr: SocketAddr,
        pem: String,
        stop: Option<tokio::sync::oneshot::Sender<()>>,
        server: tokio::task::JoinHandle<io::Result<()>>,
        /// How many times the server asked the listener for a connection.
        asked: Arc<AtomicUsize>,
        /// How many connections the listener has taken.
        taken: Arc<AtomicUsize>,
        /// How many times the listener found every place held.
        full: Arc<AtomicUsize>,
        /// The server's side of each connection taken, by a second
        /// descriptor.
        kept: Arc<Mutex<Vec<std::net::TcpStream>>>,
    }

    impl Running {
        fn taken(&self) -> usize {
            self.taken.load(Ordering::SeqCst)
        }

        fn asked(&self) -> usize {
            self.asked.load(Ordering::SeqCst)
        }

        /// TCP_NODELAY on the server's side of each connection taken so
        /// far, in the order they were taken.
        fn no_delay(&self) -> Vec<bool> {
            self.kept
                .lock()
                .expect("the kept sockets")
                .iter()
                .map(|tcp| tcp.nodelay().expect("the option reads"))
                .collect()
        }

        fn full(&self) -> usize {
            self.full.load(Ordering::SeqCst)
        }

        /// A client that speaks HTTP/1.1 only.
        fn client_http1(&self) -> reqwest::Client {
            reqwest::Client::builder()
                .http1_only()
                .tls_certs_only([reqwest::Certificate::from_pem(self.pem.as_bytes()).expect("pem")])
                .resolve("localhost", self.addr)
                .no_proxy()
                .build()
                .expect("a client")
        }

        fn url(&self, path: &str) -> String {
            format!("https://localhost:{}{path}", self.addr.port())
        }

        /// Stops the server and gives what `serve_within` returned.
        async fn stopped(mut self) -> io::Result<()> {
            self.stop.take().expect("not yet stopped").send(()).ok();
            tokio::time::timeout(PATIENCE, self.server)
                .await
                .expect("the server stops when asked")
                .expect("the server's task joins")
        }

        fn client(&self) -> reqwest::Client {
            reqwest::Client::builder()
                .tls_certs_only([reqwest::Certificate::from_pem(self.pem.as_bytes()).expect("pem")])
                .resolve("localhost", self.addr)
                .no_proxy()
                .build()
                .expect("a client")
        }

        /// The status and body of `GET /ping` from a new client.
        async fn ping(&self) -> (u16, String) {
            let answer = tokio::time::timeout(
                PATIENCE,
                self.client()
                    .get(format!("https://localhost:{}/ping", self.addr.port()))
                    .send(),
            )
            .await
            .expect("an answer in time")
            .expect("an answer");
            (
                answer.status().as_u16(),
                answer.text().await.expect("a body"),
            )
        }

        async fn tcp(&self) -> TcpStream {
            TcpStream::connect(self.addr).await.expect("connects")
        }

        /// A connection taken through the TLS handshake, offering `alpn`,
        /// or no protocol when it is empty.
        async fn tls(&self, alpn: &[u8]) -> TlsStream<TcpStream> {
            let mut roots = rustls::RootCertStore::empty();
            for cert in CertificateDer::pem_slice_iter(self.pem.as_bytes()) {
                roots.add(cert.expect("pem")).expect("a root");
            }
            let provider = crate::tls::provider();
            let mut config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
            if !alpn.is_empty() {
                config.alpn_protocols = vec![alpn.to_vec()];
            }
            tokio_rustls::TlsConnector::from(Arc::new(config))
                .connect("localhost".try_into().expect("name"), self.tcp().await)
                .await
                .expect("handshake")
        }
    }

    /// A server answering `GET /ping` within `limits`, whose listener
    /// fails with `failures` first.
    async fn running(limits: ConnectionLimits, failures: Vec<io::Error>) -> Running {
        running_kept(limits, failures, false).await
    }

    /// [`running`], and when `keep`, a second descriptor of each
    /// connection's socket is kept for [`Running::no_delay`].
    async fn running_kept(
        limits: ConnectionLimits,
        failures: Vec<io::Error>,
        keep: bool,
    ) -> Running {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
            .expect("a certificate");
        let dir = tempfile::tempdir().expect("temp dir");
        let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
        let pem = made.cert.pem();
        std::fs::write(&cert, &pem).expect("write");
        std::fs::write(&key, made.signing_key.serialize_pem()).expect("write");
        std::fs::set_permissions(
            &key,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
        )
        .expect("chmod 0600");
        let tls = crate::api::tls_config(&cert, &key).expect("loads");
        let socket = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = socket.local_addr().expect("addr");
        let asked = Arc::new(AtomicUsize::new(0));
        let taken = Arc::new(AtomicUsize::new(0));
        let full = Arc::new(AtomicUsize::new(0));
        let kept = Arc::new(Mutex::new(Vec::new()));
        let listener = Failing {
            socket,
            failures: Mutex::new(failures.into()),
            asked: asked.clone(),
            taken: taken.clone(),
            kept: kept.clone(),
            keep,
        };
        let app = Router::new()
            .route("/ping", get(|| async { "pong" }))
            // An answer given before the body is read, as the server's
            // refusals are (401, 403, 413 by length, 429).
            .route(
                "/refuse/{status}",
                axum::routing::post(
                    |axum::extract::Path(status): axum::extract::Path<u16>| async move {
                        (
                            axum::http::StatusCode::from_u16(status).expect("a status"),
                            "no",
                        )
                    },
                ),
            )
            // An answer given after the whole body is read.
            .route(
                "/read",
                axum::routing::post(
                    |body: axum::body::Bytes| async move { body.len().to_string() },
                ),
            )
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(SHORT * 3).await;
                    "done"
                }),
            )
            .route("/large", get(|| async { vec![b'x'; 1 << 20] }))
            .route("/never", get(std::future::pending::<&'static str>));
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let found_full = full.clone();
        let server = tokio::spawn(serve_observed(
            listener,
            tls,
            app,
            async {
                stopped.await.ok();
            },
            limits,
            move || {
                found_full.fetch_add(1, Ordering::SeqCst);
            },
        ));
        Running {
            addr,
            pem,
            stop: Some(stop),
            server,
            asked,
            taken,
            full,
            kept,
        }
    }

    /// The error the system gives a process that is out of file
    /// descriptors (EMFILE).
    fn out_of_descriptors() -> io::Error {
        io::Error::from_raw_os_error(24)
    }

    /// How long until the server closes `stream`, reading what it sends
    /// until then. Panics when it is still open after [`PATIENCE`].
    async fn closed_after(stream: &mut (impl AsyncReadExt + Unpin)) -> Duration {
        let started = Instant::now();
        let mut sink = [0; 1024];
        tokio::time::timeout(PATIENCE, async {
            // An error is the connection reset: closed as well.
            while matches!(stream.read(&mut sink).await, Ok(n) if n > 0) {}
        })
        .await
        .expect("the server closes the connection");
        started.elapsed()
    }

    /// Whether the server still holds `stream` open after `wait`.
    async fn open_after(stream: &mut (impl AsyncReadExt + Unpin), wait: Duration) -> bool {
        let mut sink = [0; 1024];
        tokio::time::timeout(wait, async {
            while matches!(stream.read(&mut sink).await, Ok(n) if n > 0) {}
        })
        .await
        .is_err()
    }

    // The listener after a failed accept.

    #[tokio::test]
    async fn the_server_goes_on_after_it_is_out_of_file_descriptors() {
        let limits = ConnectionLimits {
            accept_pause: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![out_of_descriptors()]).await;
        assert_eq!(
            s.ping().await,
            (200, "pong".to_owned()),
            "served after the failure"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    /// Without TCP_NODELAY, an answer written in two parts waits for the
    /// client's delayed acknowledgement, about 40 ms on Linux: the scale
    /// pilot's reads were p50 3.0 ms and p95 43.5 ms for that reason.
    #[tokio::test]
    async fn an_answered_connection_sends_without_delay() {
        let s = running_kept(NEVER, vec![], true).await;
        let answer = tokio::time::timeout(PATIENCE, s.client_http1().get(s.url("/ping")).send())
            .await
            .expect("an answer in time")
            .expect("an answer");
        assert_eq!(answer.status().as_u16(), 200, "the ping is answered");
        assert_eq!(
            s.no_delay(),
            vec![true],
            "the one connection has TCP_NODELAY"
        );
        drop(answer);
        s.stopped().await.expect("serving ended without an error");
    }

    /// The option is set before the TLS handshake, whose records are
    /// written in parts too, and so before any request comes.
    #[tokio::test]
    async fn a_connection_sends_without_delay_from_its_handshake() {
        let s = running_kept(NEVER, vec![], true).await;
        let tls = tokio::time::timeout(PATIENCE, s.tls(b""))
            .await
            .expect("a handshake in time");
        assert_eq!(
            s.no_delay(),
            vec![true],
            "TCP_NODELAY is set once the handshake is done, before a request"
        );
        drop(tls);
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_connection_after_a_failed_accept_sends_without_delay() {
        let limits = ConnectionLimits {
            accept_pause: SHORT,
            ..NEVER
        };
        let s = running_kept(limits, vec![out_of_descriptors()], true).await;
        assert_eq!(s.ping().await.0, 200, "served after the failure");
        assert_eq!(
            s.no_delay(),
            vec![true],
            "the connection taken after the failure has TCP_NODELAY"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn the_server_goes_on_after_several_failures_in_a_row() {
        let limits = ConnectionLimits {
            accept_pause: Duration::from_millis(50),
            ..NEVER
        };
        let failures = vec![
            out_of_descriptors(),
            io::Error::from_raw_os_error(23),
            io::Error::other("the system's"),
            out_of_descriptors(),
        ];
        let s = running(limits, failures).await;
        assert_eq!(s.ping().await.0, 200, "served after four failures in a row");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_connection_gone_before_it_was_taken_costs_no_wait() {
        // The pause is an hour: an answer at all shows it was not taken.
        let failures = vec![
            io::Error::from(io::ErrorKind::ConnectionAborted),
            io::Error::from(io::ErrorKind::ConnectionReset),
            io::Error::from(io::ErrorKind::ConnectionRefused),
        ];
        let s = running(NEVER, failures).await;
        assert_eq!(s.ping().await.0, 200, "served without the pause");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn the_listener_waits_after_the_system_refused_a_connection() {
        let limits = ConnectionLimits {
            accept_pause: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![out_of_descriptors()]).await;
        let started = Instant::now();
        assert_eq!(s.ping().await.0, 200, "served after the pause");
        assert!(
            started.elapsed() >= SHORT - Duration::from_millis(50),
            "the pause was taken: {:?}",
            started.elapsed()
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_stop_during_the_pause_ends_serving_at_once() {
        let s = running(NEVER, vec![out_of_descriptors()]).await;
        // The first ask meets the failure, and the server goes straight on
        // into the hour's pause, with no wait between: once the ask is
        // counted, the pause has begun.
        until("the failure is met", || s.asked() >= 1).await;
        assert_eq!(s.taken(), 0, "the failure was the only answer so far");
        let started = Instant::now();
        s.stopped().await.expect("serving ended without an error");
        assert!(
            started.elapsed() < PATIENCE,
            "the stop did not wait for the pause"
        );
    }

    #[tokio::test]
    async fn a_failure_is_not_returned_as_the_servers_end() {
        let limits = ConnectionLimits {
            accept_pause: Duration::from_millis(10),
            ..NEVER
        };
        let s = running(limits, vec![out_of_descriptors()]).await;
        // A second ask comes only after the failure and its pause; a server
        // that returned the failure finishes instead.
        until("a second ask, or the server's end", || {
            s.asked() >= 2 || s.server.is_finished()
        })
        .await;
        assert!(
            !s.server.is_finished(),
            "the server is still serving after the failure"
        );
        assert_eq!(s.asked(), 2, "it asked again after the failure");
        s.stopped().await.expect("serving ended without an error");
    }

    #[test]
    fn only_a_connections_own_end_is_passed_over_without_a_wait() {
        for kind in [
            io::ErrorKind::ConnectionAborted,
            io::ErrorKind::ConnectionReset,
            io::ErrorKind::ConnectionRefused,
        ] {
            assert_eq!(
                after_failure(&io::Error::from(kind)),
                AfterFailure::Next,
                "{kind:?} is the connection's own"
            );
        }
        for error in [
            out_of_descriptors(),
            io::Error::from_raw_os_error(23),
            io::Error::from_raw_os_error(105),
            io::Error::from_raw_os_error(12),
            io::Error::other("unknown"),
            io::Error::from(io::ErrorKind::PermissionDenied),
            io::Error::from(io::ErrorKind::TimedOut),
        ] {
            assert_eq!(
                after_failure(&error),
                AfterFailure::Pause,
                "{error:?} is the system's"
            );
        }
    }

    // A connection that stalls.

    #[tokio::test]
    async fn a_connection_that_sends_nothing_is_closed_at_the_handshake_limit() {
        let limits = ConnectionLimits {
            handshake: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut silent = s.tcp().await;
        let after = closed_after(&mut silent).await;
        assert!(
            after >= SHORT - Duration::from_millis(50),
            "not before the limit: {after:?}"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_handshake_begun_and_left_is_closed_at_the_handshake_limit() {
        let limits = ConnectionLimits {
            handshake: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut begun = s.tcp().await;
        // The first five bytes of a TLS record: a handshake of 512 bytes
        // that never come.
        begun
            .write_all(&[0x16, 0x03, 0x01, 0x02, 0x00])
            .await
            .expect("sent");
        closed_after(&mut begun).await;
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn many_silent_connections_are_all_closed_and_the_next_is_served() {
        let limits = ConnectionLimits {
            handshake: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut silent = Vec::new();
        for _ in 0..20 {
            silent.push(s.tcp().await);
        }
        for stream in &mut silent {
            closed_after(stream).await;
        }
        assert_eq!(s.ping().await.0, 200, "served after them");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_silent_connection_does_not_delay_another() {
        let s = running(NEVER, vec![]).await;
        let _silent = s.tcp().await;
        assert_eq!(s.ping().await.0, 200, "served beside a silent connection");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_handshake_within_the_limit_is_served() {
        let limits = ConnectionLimits {
            handshake: Duration::from_secs(10),
            first_head: Duration::from_secs(10),
            head: Duration::from_secs(10),
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut slow = s.tcp().await;
        tokio::time::sleep(SHORT).await;
        // Plain HTTP where TLS is due: refused, which shows the server
        // was still reading after the wait.
        slow.write_all(b"GET /ping HTTP/1.1\r\n\r\n")
            .await
            .expect("sent");
        closed_after(&mut slow).await;
        assert_eq!(s.ping().await.0, 200, "and TLS is served");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_connection_silent_after_the_handshake_is_closed_at_the_head_limit() {
        for alpn in [&b"http/1.1"[..], &b"h2"[..]] {
            let limits = ConnectionLimits {
                first_head: SHORT,
                ..NEVER
            };
            let s = running(limits, vec![]).await;
            let mut silent = s.tls(alpn).await;
            let after = closed_after(&mut silent).await;
            assert!(
                after >= SHORT - Duration::from_millis(50),
                "not before the limit: {after:?}"
            );
            s.stopped().await.expect("serving ended without an error");
        }
    }

    #[tokio::test]
    async fn a_connection_that_offers_no_protocol_and_sends_nothing_is_closed() {
        let limits = ConnectionLimits {
            first_head: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut silent = s.tls(b"").await;
        closed_after(&mut silent).await;
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_request_head_begun_and_left_is_closed_at_the_head_limit() {
        let limits = ConnectionLimits {
            head: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut begun = s.tls(b"http/1.1").await;
        begun
            .write_all(b"GET /ping HTTP/1.1\r\nhost: localhost\r\n")
            .await
            .expect("sent");
        let mut answer = Vec::new();
        tokio::time::timeout(PATIENCE, begun.read_to_end(&mut answer))
            .await
            .expect("closed")
            .ok();
        assert!(
            !String::from_utf8_lossy(&answer).contains("200 OK"),
            "an unfinished head is not served"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_head_sent_a_byte_at_a_time_past_the_limit_is_closed() {
        let limits = ConnectionLimits {
            head: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut slow = s.tls(b"http/1.1").await;
        let started = Instant::now();
        let mut refused = false;
        // A byte each 50 ms never ends the head; the limit is on the whole
        // head, not on the gap between bytes.
        for byte in b"GET /ping HTTP/1.1\r\nx-slow: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" {
            if slow.write_all(&[*byte]).await.is_err() || slow.flush().await.is_err() {
                refused = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if !refused {
            closed_after(&mut slow).await;
        }
        assert!(
            started.elapsed() < PATIENCE,
            "closed while the head was still arriving"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_request_within_the_limits_is_served_over_each_protocol() {
        let limits = ConnectionLimits {
            handshake: Duration::from_secs(10),
            first_head: Duration::from_secs(10),
            head: Duration::from_secs(10),
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut one = s.tls(b"http/1.1").await;
        tokio::time::sleep(SHORT).await;
        one.write_all(b"GET /ping HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
            .await
            .expect("sent");
        let mut answer = Vec::new();
        tokio::time::timeout(PATIENCE, one.read_to_end(&mut answer))
            .await
            .expect("answered")
            .ok();
        let answer = String::from_utf8_lossy(&answer);
        assert!(answer.starts_with("HTTP/1.1 200 OK"), "HTTP/1.1: {answer}");
        assert!(answer.ends_with("pong"), "the body: {answer}");
        let two = s
            .client()
            .get(format!("https://localhost:{}/ping", s.addr.port()))
            .send()
            .await
            .expect("an answer");
        assert_eq!(two.version(), reqwest::Version::HTTP_2, "h2 by ALPN");
        assert_eq!(two.text().await.expect("a body"), "pong", "over h2");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_connection_stays_open_until_its_limit() {
        let limits = ConnectionLimits {
            handshake: Duration::from_secs(3600),
            first_head: Duration::from_secs(3600),
            head: Duration::from_secs(3600),
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut plain = s.tcp().await;
        assert!(
            open_after(&mut plain, SHORT).await,
            "a connection inside the handshake limit is kept"
        );
        let mut secured = s.tls(b"http/1.1").await;
        assert!(
            open_after(&mut secured, SHORT).await,
            "a connection inside the head limit is kept"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn two_requests_on_one_connection_are_both_served() {
        let limits = ConnectionLimits {
            first_head: Duration::from_secs(10),
            head: Duration::from_secs(10),
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let client = s.client();
        for n in 0..2 {
            let answer = client
                .get(format!("https://localhost:{}/ping", s.addr.port()))
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 200, "request {n}");
        }
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_connection_idle_after_its_answer_is_closed_at_the_idle_limit() {
        let limits = ConnectionLimits {
            idle: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut kept = s.tls(b"http/1.1").await;
        kept.write_all(b"GET /ping HTTP/1.1\r\nhost: localhost\r\n\r\n")
            .await
            .expect("sent");
        let mut answer = Vec::new();
        tokio::time::timeout(PATIENCE, kept.read_to_end(&mut answer))
            .await
            .expect("closed once idle past the limit")
            .ok();
        let answer = String::from_utf8_lossy(&answer);
        assert!(
            answer.starts_with("HTTP/1.1 200 OK"),
            "answered first: {answer}"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    // An answer given before the request's body is read. hyper (1.12,
    // proto/h1/conn.rs poll_drain_or_close_read) then ends the connection
    // unless the rest of the body is already at hand, after the answer's
    // head is written: an answer that does not say so is one a client
    // reuses, and its next request finds the connection gone (the API
    // schema fuzz's SSLError "EOF occurred in violation of protocol", CI
    // run 46700414234).

    /// The head of the next answer on `stream`, its body read past by its
    /// content-length.
    async fn answer_head(stream: &mut (impl AsyncReadExt + Unpin)) -> String {
        let mut read = Vec::new();
        let mut byte = [0; 1];
        while !read.ends_with(b"\r\n\r\n") {
            let n = tokio::time::timeout(PATIENCE, stream.read(&mut byte))
                .await
                .expect("an answer in time")
                .expect("an answer, not an error");
            assert_eq!(n, 1, "the connection ended inside an answer's head");
            read.push(byte[0]);
        }
        let head = String::from_utf8(read).expect("a head in ASCII");
        let length: usize = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().expect("a length"))
            })
            .expect("a content-length");
        let mut body = vec![0; length];
        tokio::time::timeout(PATIENCE, stream.read_exact(&mut body))
            .await
            .expect("the body in time")
            .expect("the body");
        head
    }

    /// Whether `head` says the connection ends after it.
    fn says_close(head: &str) -> bool {
        head.lines().any(|line| {
            line.split_once(':').is_some_and(|(name, value)| {
                name.eq_ignore_ascii_case("connection")
                    && value.trim().eq_ignore_ascii_case("close")
            })
        })
    }

    /// The refusals the server answers before it reads a body.
    const REFUSALS: [u16; 4] = [401, 403, 413, 429];

    #[tokio::test]
    async fn an_answer_before_the_body_arrives_says_the_connection_ends() {
        let s = running(NEVER, vec![]).await;
        for status in REFUSALS {
            let mut c = s.tls(b"http/1.1").await;
            // The head alone: the body is still to come when the answer
            // is given, as when a client writes them apart.
            c.write_all(
                format!(
                    "POST /refuse/{status} HTTP/1.1\r\nhost: localhost\r\ncontent-length: 10\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .expect("sent");
            let head = answer_head(&mut c).await;
            assert!(
                head.starts_with(&format!("HTTP/1.1 {status} ")),
                "{status}: answered: {head}"
            );
            assert!(
                says_close(&head),
                "{status}: the answer says the connection ends, so it is not reused: {head}"
            );
            // The body, sent after the answer, is read and dropped; then
            // the connection ends in order.
            c.write_all(b"0123456789")
                .await
                .expect("the body is taken after the answer");
            ends_in_order(&mut c, &format!("{status}")).await;
        }
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_refusal_of_a_large_body_on_a_kept_connection_says_the_connection_ends() {
        let s = running(NEVER, vec![]).await;
        let body = vec![b'x'; 100 * 1024];
        for status in REFUSALS {
            let mut c = s.tls(b"http/1.1").await;
            let mut request = format!(
                "POST /refuse/{status} HTTP/1.1\r\nhost: localhost\r\ncontent-length: {}\r\n\r\n",
                body.len()
            )
            .into_bytes();
            request.extend_from_slice(&body);
            c.write_all(&request).await.expect("sent");
            let head = answer_head(&mut c).await;
            assert!(
                head.starts_with(&format!("HTTP/1.1 {status} ")),
                "{status}: answered: {head}"
            );
            assert!(
                says_close(&head),
                "{status}: 100 KiB left unread: the answer says the connection ends: {head}"
            );
        }
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_body_read_whole_keeps_the_connection_for_the_next_request() {
        let s = running(NEVER, vec![]).await;
        let body = vec![b'x'; 100 * 1024];
        let mut c = s.tls(b"http/1.1").await;
        for _ in 0..2 {
            let mut request = format!(
                "POST /read HTTP/1.1\r\nhost: localhost\r\ncontent-length: {}\r\n\r\n",
                body.len()
            )
            .into_bytes();
            request.extend_from_slice(&body);
            c.write_all(&request).await.expect("sent");
            let head = answer_head(&mut c).await;
            assert!(head.starts_with("HTTP/1.1 200 "), "read whole: {head}");
            assert!(!says_close(&head), "the connection is kept: {head}");
        }
        c.write_all(b"GET /ping HTTP/1.1\r\nhost: localhost\r\n\r\n")
            .await
            .expect("sent");
        let head = answer_head(&mut c).await;
        assert!(
            head.starts_with("HTTP/1.1 200 "),
            "the next request on it is answered: {head}"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    // The rest of a refused body is read and dropped, within
    // ConnectionLimits::drain_bytes and drain_time, so a client still
    // writing it reads the answer.

    /// Sends `request`'s head, then `size` body bytes in 16 KiB writes with
    /// `pause` between them. Panics naming `what` when a write fails.
    async fn write_slowly(
        c: &mut (impl AsyncWriteExt + Unpin),
        head: &str,
        size: usize,
        pause: Duration,
        what: &str,
    ) {
        c.write_all(head.as_bytes())
            .await
            .expect("the head is sent");
        let chunk = vec![b'x'; 16 * 1024];
        let mut sent = 0;
        while sent < size {
            let n = chunk.len().min(size - sent);
            tokio::time::timeout(PATIENCE, c.write_all(&chunk[..n]))
                .await
                .unwrap_or_else(|_| panic!("{what}: a write in time after {sent} bytes"))
                .unwrap_or_else(|e| {
                    panic!("{what}: the body is taken whole, failed after {sent} bytes: {e}")
                });
            sent += n;
            tokio::time::sleep(pause).await;
        }
    }

    /// Reads to the end of `c` and requires an ordered end: TLS's
    /// close_notify, then nothing more.
    async fn ends_in_order(c: &mut (impl AsyncReadExt + Unpin), what: &str) {
        let mut rest = Vec::new();
        let ended = tokio::time::timeout(PATIENCE, c.read_to_end(&mut rest))
            .await
            .unwrap_or_else(|_| panic!("{what}: the server ends the connection"));
        assert!(
            ended.is_ok() && rest.is_empty(),
            "{what}: ended in order, with close_notify: {ended:?} after {} bytes",
            rest.len()
        );
    }

    #[tokio::test]
    async fn a_refused_body_written_slowly_is_read_and_the_answer_reaches_the_client() {
        let s = running(NEVER, vec![]).await;
        for size in [64 * 1024, 256 * 1024, 1024 * 1024, 4 * 1024 * 1024] {
            for status in REFUSALS {
                let what = format!("{status} of {size} bytes");
                let mut c = s.tls(b"http/1.1").await;
                let head = format!(
                    "POST /refuse/{status} HTTP/1.1\r\nhost: localhost\r\ncontent-length: {size}\r\n\r\n"
                );
                write_slowly(&mut c, &head, size, Duration::from_millis(1), &what).await;
                let answer = answer_head(&mut c).await;
                assert!(
                    answer.starts_with(&format!("HTTP/1.1 {status} ")),
                    "{what}: answered: {answer}"
                );
                assert!(
                    says_close(&answer),
                    "{what}: says the connection ends: {answer}"
                );
                ends_in_order(&mut c, &what).await;
            }
        }
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_drain_outlasts_the_head_limit() {
        // Body bytes that arrive after the answer are not a request head:
        // the head limit does not end the connection while they are read.
        let limits = ConnectionLimits {
            head: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let size = 1024 * 1024;
        let mut c = s.tls(b"http/1.1").await;
        let head = format!(
            "POST /refuse/403 HTTP/1.1\r\nhost: localhost\r\ncontent-length: {size}\r\n\r\n"
        );
        // 64 writes 20 ms apart: longer than SHORT.
        write_slowly(&mut c, &head, size, Duration::from_millis(20), "slow 1 MiB").await;
        let answer = answer_head(&mut c).await;
        assert!(answer.starts_with("HTTP/1.1 403 "), "answered: {answer}");
        ends_in_order(&mut c, "slow 1 MiB").await;
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_drain_stops_at_its_time_bound() {
        let limits = ConnectionLimits {
            drain_time: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut c = s.tls(b"http/1.1").await;
        // A megabyte declared, 64 KiB sent, then nothing.
        let head =
            "POST /refuse/403 HTTP/1.1\r\nhost: localhost\r\ncontent-length: 1048576\r\n\r\n";
        write_slowly(&mut c, head, 64 * 1024, Duration::ZERO, "stalled").await;
        let answer = answer_head(&mut c).await;
        assert!(answer.starts_with("HTTP/1.1 403 "), "answered: {answer}");
        assert!(says_close(&answer), "says the connection ends: {answer}");
        let waited = closed_after(&mut c).await;
        assert!(
            waited >= SHORT / 2,
            "the rest is waited for until the drain's time bound: closed after {waited:?}"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_body_declared_over_the_drain_bound_is_not_read() {
        let limits = ConnectionLimits {
            drain_bytes: 64 * 1024,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut c = s.tls(b"http/1.1").await;
        // Over the bound: the connection ends after the answer, with no
        // wait for the body (drain_time is NEVER's hour).
        c.write_all(
            b"POST /refuse/403 HTTP/1.1\r\nhost: localhost\r\ncontent-length: 1048576\r\n\r\n",
        )
        .await
        .expect("sent");
        let answer = answer_head(&mut c).await;
        assert!(says_close(&answer), "says the connection ends: {answer}");
        closed_after(&mut c).await;
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_refusal_of_a_request_that_waits_to_continue_is_not_drained() {
        // A client that sent `Expect: 100-continue` sends no body until
        // told to: waiting for it would hold the connection for nothing.
        let s = running(NEVER, vec![]).await;
        let mut c = s.tls(b"http/1.1").await;
        c.write_all(
            b"POST /refuse/401 HTTP/1.1\r\nhost: localhost\r\nexpect: 100-continue\r\ncontent-length: 1048576\r\n\r\n",
        )
        .await
        .expect("sent");
        let answer = answer_head(&mut c).await;
        assert!(answer.starts_with("HTTP/1.1 401 "), "answered: {answer}");
        assert!(says_close(&answer), "says the connection ends: {answer}");
        closed_after(&mut c).await;
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_request_without_a_body_keeps_the_connection() {
        let s = running(NEVER, vec![]).await;
        let mut c = s.tls(b"http/1.1").await;
        for status in REFUSALS {
            c.write_all(
                format!(
                    "POST /refuse/{status} HTTP/1.1\r\nhost: localhost\r\ncontent-length: 0\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .expect("sent");
            let head = answer_head(&mut c).await;
            assert!(
                head.starts_with(&format!("HTTP/1.1 {status} ")),
                "{status}: answered: {head}"
            );
            assert!(
                !says_close(&head),
                "{status}: nothing was left unread, so the connection is kept: {head}"
            );
        }
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_head_that_arrives_in_two_parts_within_the_limit_is_served() {
        let limits = ConnectionLimits {
            first_head: Duration::from_secs(10),
            head: Duration::from_secs(10),
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut split = s.tls(b"http/1.1").await;
        split.write_all(b"G").await.expect("sent");
        split.flush().await.expect("flushed");
        tokio::time::sleep(SHORT).await;
        split
            .write_all(b"ET /ping HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
            .await
            .expect("sent");
        let mut answer = Vec::new();
        tokio::time::timeout(PATIENCE, split.read_to_end(&mut answer))
            .await
            .expect("answered")
            .ok();
        let answer = String::from_utf8_lossy(&answer);
        assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_answer_that_takes_longer_than_the_head_limit_is_still_given() {
        // The limit is on the head's arrival, not on the request's work.
        for version in [reqwest::Version::HTTP_11, reqwest::Version::HTTP_2] {
            let limits = ConnectionLimits {
                first_head: SHORT,
                head: SHORT,
                ..NEVER
            };
            let s = running(limits, vec![]).await;
            let client = if version == reqwest::Version::HTTP_11 {
                reqwest::Client::builder().http1_only()
            } else {
                reqwest::Client::builder()
            }
            .tls_certs_only([reqwest::Certificate::from_pem(s.pem.as_bytes()).expect("pem")])
            .resolve("localhost", s.addr)
            .no_proxy()
            .build()
            .expect("a client");
            let answer = tokio::time::timeout(
                PATIENCE,
                client
                    .get(format!("https://localhost:{}/slow", s.addr.port()))
                    .send(),
            )
            .await
            .expect("an answer in time")
            .expect("the connection was kept while the request ran");
            assert_eq!(answer.version(), version, "the protocol asked for");
            assert_eq!(answer.text().await.expect("a body"), "done", "{version:?}");
            s.stopped().await.expect("serving ended without an error");
        }
    }

    #[tokio::test]
    async fn the_first_head_limit_alone_does_not_close_a_connection_idle_after_its_answer() {
        let limits = ConnectionLimits {
            first_head: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut kept = s.tls(b"http/1.1").await;
        kept.write_all(b"GET /ping HTTP/1.1\r\nhost: localhost\r\n\r\n")
            .await
            .expect("sent");
        let mut answer = [0; 1024];
        let read = tokio::time::timeout(PATIENCE, kept.read(&mut answer))
            .await
            .expect("answered")
            .expect("read");
        assert!(
            String::from_utf8_lossy(&answer[..read]).starts_with("HTTP/1.1 200 OK"),
            "answered first"
        );
        assert!(
            open_after(&mut kept, SHORT * 3).await,
            "kept: the limit on later heads is an hour"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn the_later_head_limit_alone_does_not_close_an_http2_connection_that_sends_nothing() {
        let limits = ConnectionLimits {
            head: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut silent = s.tls(b"h2").await;
        assert!(
            open_after(&mut silent, SHORT * 3).await,
            "kept: the limit on the first head is an hour"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    // The most connections at once.

    /// Whether a new connection gets through its handshake within `wait`.
    async fn taken_within(s: &Running, wait: Duration) -> Option<TlsStream<TcpStream>> {
        tokio::time::timeout(wait, s.tls(b"http/1.1")).await.ok()
    }

    #[tokio::test]
    async fn a_connection_past_the_most_at_once_waits_until_one_ends() {
        let limits = ConnectionLimits { max: 2, ..NEVER };
        let s = running(limits, vec![]).await;
        let first = s.tls(b"http/1.1").await;
        let _second = s.tls(b"http/1.1").await;
        assert!(
            taken_within(&s, SHORT * 2).await.is_none(),
            "a third is not taken while two are held"
        );
        drop(first);
        assert!(
            taken_within(&s, PATIENCE).await.is_some(),
            "taken once one of the two ended"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn connections_up_to_the_most_at_once_are_all_taken() {
        let limits = ConnectionLimits { max: 3, ..NEVER };
        let s = running(limits, vec![]).await;
        let mut held = Vec::new();
        for n in 0..3 {
            held.push(
                taken_within(&s, PATIENCE)
                    .await
                    .unwrap_or_else(|| panic!("connection {n} of 3 is taken")),
            );
        }
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn one_at_a_time_serves_one_request_after_another() {
        let limits = ConnectionLimits { max: 1, ..NEVER };
        let s = running(limits, vec![]).await;
        for n in 0..5 {
            // A new client each time: a new connection each time.
            assert_eq!(s.ping().await.0, 200, "request {n}");
        }
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_connection_closed_at_the_handshake_limit_gives_its_place_back() {
        let limits = ConnectionLimits {
            max: 1,
            handshake: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let _silent = s.tcp().await;
        // The silent connection holds the one place until its limit.
        assert_eq!(s.ping().await.0, 200, "served after the limit closed it");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_silent_connection_holds_a_place_until_its_limit() {
        let limits = ConnectionLimits { max: 1, ..NEVER };
        let s = running(limits, vec![]).await;
        let silent = s.tcp().await;
        until("the listener takes the silent connection", || {
            s.taken() == 1
        })
        .await;
        assert!(
            taken_within(&s, SHORT * 2).await.is_none(),
            "the one place is held"
        );
        drop(silent);
        assert!(
            taken_within(&s, PATIENCE).await.is_some(),
            "taken once the silent one went away"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_failed_accept_takes_no_place() {
        let limits = ConnectionLimits {
            max: 1,
            accept_pause: Duration::from_millis(10),
            ..NEVER
        };
        let failures = vec![
            out_of_descriptors(),
            io::Error::from(io::ErrorKind::ConnectionAborted),
            out_of_descriptors(),
        ];
        let s = running(limits, failures).await;
        assert_eq!(
            s.ping().await.0,
            200,
            "the one place is free after three failures"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_stop_while_every_place_is_held_ends_serving() {
        let limits = ConnectionLimits { max: 1, ..NEVER };
        let s = running(limits, vec![]).await;
        let _held = s.tls(b"http/1.1").await;
        let _waiting = s.tcp().await;
        // The stop must reach a listener that waits for a place.
        until("the listener finds its one place held", || s.full() == 1).await;
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_connection_that_waited_for_a_place_is_served_whole() {
        let limits = ConnectionLimits { max: 1, ..NEVER };
        let s = running(limits, vec![]).await;
        let held = s.tls(b"http/1.1").await;
        let waiting = tokio::spawn({
            let client = s.client();
            let url = format!("https://localhost:{}/ping", s.addr.port());
            async move { client.get(url).send().await }
        });
        tokio::time::sleep(SHORT).await;
        assert!(!waiting.is_finished(), "it waits while the place is held");
        drop(held);
        let answer = tokio::time::timeout(PATIENCE, waiting)
            .await
            .expect("answered once the place was free")
            .expect("joins")
            .expect("an answer");
        assert_eq!(answer.text().await.expect("a body"), "pong", "the answer");
        s.stopped().await.expect("serving ended without an error");
    }

    // A connection that waits between requests.

    /// An HTTP/2 client that writes its own frames, so a test decides what
    /// it answers and when.
    struct H2 {
        stream: TlsStream<TcpStream>,
        /// The stream the next request opens.
        next: u32,
    }

    /// One HTTP/2 frame.
    #[derive(Debug, PartialEq, Eq)]
    struct Frame {
        kind: u8,
        flags: u8,
        stream: u32,
        payload: Vec<u8>,
    }

    const DATA: u8 = 0;
    const HEADERS: u8 = 1;
    const SETTINGS: u8 = 4;
    const WINDOW_UPDATE: u8 = 8;
    const PING: u8 = 6;
    const GOAWAY: u8 = 7;
    const ACK: u8 = 1;

    impl H2 {
        /// A connection that has sent the client preface and its settings.
        async fn open(s: &Running) -> Self {
            Self::open_offering(s, b"h2").await
        }

        /// [`H2::open`], offering `alpn` in the handshake, or no protocol
        /// when it is empty: HTTP/2 by its preface alone.
        async fn open_offering(s: &Running, alpn: &[u8]) -> Self {
            Self::open_with(s, alpn, &[]).await
        }

        /// [`H2::open_offering`], with `settings` as the client's own.
        async fn open_with(s: &Running, alpn: &[u8], settings: &[u8]) -> Self {
            let mut stream = s.tls(alpn).await;
            stream
                .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n")
                .await
                .expect("the preface");
            let mut h2 = Self { stream, next: 1 };
            h2.send(SETTINGS, 0, 0, settings).await;
            h2
        }

        async fn send(&mut self, kind: u8, flags: u8, stream: u32, payload: &[u8]) {
            let length = u32::try_from(payload.len()).expect("a short frame");
            let mut frame = length.to_be_bytes()[1..].to_vec();
            frame.extend([kind, flags]);
            frame.extend(stream.to_be_bytes());
            frame.extend(payload);
            self.stream.write_all(&frame).await.expect("a frame sent");
            self.stream.flush().await.expect("flushed");
        }

        /// Sends `GET path` with no body, and gives the stream it opened.
        async fn get(&mut self, path: &str) -> u32 {
            // HPACK: `:method: GET` and `:scheme: https` by index, then
            // `:path` and `:authority` as literals.
            let mut block = vec![0x82, 0x87, 0x44];
            block.push(u8::try_from(path.len()).expect("a short path"));
            block.extend(path.as_bytes());
            block.extend([0x41, 9]);
            block.extend(b"localhost");
            let stream = self.next;
            self.next += 2;
            // END_STREAM and END_HEADERS.
            self.send(HEADERS, 0x5, stream, &block).await;
            stream
        }

        /// The next frame, or None once the server closed the connection.
        /// A polite client acknowledges settings and pings.
        async fn frame(&mut self, polite: bool) -> Option<Frame> {
            let read = tokio::time::timeout(PATIENCE, async {
                let mut head = [0; 9];
                self.stream.read_exact(&mut head).await.ok()?;
                let length = u32::from_be_bytes([0, head[0], head[1], head[2]]);
                let mut payload = vec![0; length as usize];
                self.stream.read_exact(&mut payload).await.ok()?;
                Some(Frame {
                    kind: head[3],
                    flags: head[4],
                    stream: u32::from_be_bytes([head[5], head[6], head[7], head[8]]) & 0x7fff_ffff,
                    payload,
                })
            })
            .await
            .expect("a frame or the connection's end in time");
            if let Some(frame) = &read
                && polite
                && frame.flags & ACK == 0
            {
                if frame.kind == SETTINGS {
                    self.send(SETTINGS, ACK, 0, &[]).await;
                } else if frame.kind == PING {
                    let payload = frame.payload.clone();
                    // The server may have closed since: the answer is lost.
                    let mut answer = vec![0, 0, 8, PING, ACK, 0, 0, 0, 0];
                    answer.extend(payload);
                    let _ = self.stream.write_all(&answer).await;
                    let _ = self.stream.flush().await;
                }
            }
            read
        }

        /// The body of the answer on `stream`, read to its end.
        async fn body(&mut self, stream: u32, polite: bool) -> String {
            let mut body = Vec::new();
            loop {
                let frame = self.frame(polite).await.expect("open until answered");
                if frame.stream != stream {
                    continue;
                }
                if frame.kind == DATA {
                    body.extend(&frame.payload);
                }
                // END_STREAM.
                if matches!(frame.kind, DATA | HEADERS) && frame.flags & 0x1 != 0 {
                    return String::from_utf8(body).expect("text");
                }
            }
        }

        /// Every frame from now until the server closes the connection,
        /// and how long that took.
        async fn rest(&mut self, polite: bool) -> (Vec<Frame>, Duration) {
            let started = Instant::now();
            let mut frames = Vec::new();
            while let Some(frame) = self.frame(polite).await {
                frames.push(frame);
            }
            (frames, started.elapsed())
        }
    }

    /// The error codes of the GOAWAY frames among `frames`.
    fn goaways(frames: &[Frame]) -> Vec<u32> {
        frames
            .iter()
            .filter(|frame| frame.kind == GOAWAY)
            .map(|frame| u32::from_be_bytes(frame.payload[4..8].try_into().expect("four bytes")))
            .collect()
    }

    /// An HTTP/1.1 connection that has had `GET /ping` answered.
    async fn answered_http1(s: &Running) -> TlsStream<TcpStream> {
        let mut kept = s.tls(b"http/1.1").await;
        kept.write_all(b"GET /ping HTTP/1.1\r\nhost: localhost\r\n\r\n")
            .await
            .expect("sent");
        let mut answer = [0; 1024];
        let mut read = 0;
        while !answer[..read].ends_with(b"pong") {
            read += tokio::time::timeout(PATIENCE, kept.read(&mut answer[read..]))
                .await
                .expect("answered")
                .expect("read");
        }
        assert!(answer.starts_with(b"HTTP/1.1 200 OK"), "answered first");
        kept
    }

    #[tokio::test]
    async fn an_idle_http2_connection_is_sent_goaway_and_closed_at_the_idle_limit() {
        let limits = ConnectionLimits {
            idle: SHORT * 2,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut h2 = H2::open(&s).await;
        let stream = h2.get("/ping").await;
        assert_eq!(h2.body(stream, true).await, "pong", "answered first");
        let (frames, after) = h2.rest(true).await;
        assert!(
            after >= SHORT * 2 - Duration::from_millis(50),
            "not before the limit: {after:?}"
        );
        let codes = goaways(&frames);
        assert!(!codes.is_empty(), "told with GOAWAY: {frames:?}");
        assert!(
            codes.iter().all(|code| *code == 0),
            "NO_ERROR, an orderly close: {codes:?}"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    /// SETTINGS_INITIAL_WINDOW_SIZE of 0: no answer has room until the
    /// client says so.
    const NO_WINDOW: [u8; 6] = [0, 4, 0, 0, 0, 0];

    #[tokio::test]
    async fn an_http2_answer_the_client_gives_no_window_for_is_closed_at_the_idle_limit() {
        let limits = ConnectionLimits {
            max: 1,
            idle: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut h2 = H2::open_with(&s, b"h2", &NO_WINDOW).await;
        h2.get("/ping").await;
        let (frames, after) = h2.rest(true).await;
        assert!(
            frames.iter().all(|frame| frame.kind != DATA),
            "it had no room for the body: {frames:?}"
        );
        assert!(
            after >= SHORT - Duration::from_millis(50),
            "not before the limit: {after:?}"
        );
        assert_eq!(s.ping().await.0, 200, "the one place is free again");
        s.stopped().await.expect("serving ended without an error");
    }

    /// SETTINGS_INITIAL_WINDOW_SIZE of 1: an answer has room for one byte.
    const ONE_BYTE: [u8; 6] = [0, 4, 0, 0, 0, 1];

    /// The limit holds for each answer, whatever else the connection has open.
    #[tokio::test]
    async fn an_http2_client_that_takes_one_byte_of_a_large_answer_is_closed_at_the_idle_limit() {
        let limits = ConnectionLimits {
            max: 1,
            idle: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut h2 = H2::open_with(&s, b"h2", &ONE_BYTE).await;
        h2.get("/never").await;
        h2.get("/large").await;
        let (frames, after) = h2.rest(true).await;
        let taken: usize = frames
            .iter()
            .filter(|frame| frame.kind == DATA)
            .map(|frame| frame.payload.len())
            .sum();
        assert_eq!(taken, 1, "it had room for one byte: {frames:?}");
        assert!(
            after >= SHORT - Duration::from_millis(50),
            "not before the limit: {after:?}"
        );
        assert_eq!(s.ping().await.0, 200, "the one place is free again");
        s.stopped().await.expect("serving ended without an error");
    }

    /// A body of these parts, whose length it does not tell.
    struct Streamed(VecDeque<&'static [u8]>);

    impl HttpBody for Streamed {
        type Data = Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<http_body::Frame<Bytes>, Self::Error>>> {
            let part = self.0.pop_front().map(Bytes::from_static);
            Poll::Ready(part.map(|part| Ok(http_body::Frame::data(part))))
        }
    }

    /// The parts that `Answering` gives on of `body`, `most` bytes at a time,
    /// each with the size that was left before it.
    async fn parts(body: Body, most: usize) -> Vec<(Bytes, u64)> {
        let mut answering = Answering {
            body,
            rest: Bytes::new(),
            most,
            request: Held::new(true).begin(true),
        };
        let mut parts = Vec::new();
        loop {
            let left = answering.size_hint().lower();
            let next = std::future::poll_fn(|cx| Pin::new(&mut answering).poll_frame(cx)).await;
            let Some(part) = next else {
                return parts;
            };
            assert!(
                answering.rest.is_empty() || !answering.is_end_stream(),
                "not at its end with a part left"
            );
            let part = part.expect("no error").into_data().expect("bytes");
            parts.push((part, left));
        }
    }

    #[tokio::test]
    async fn an_answer_is_given_on_in_parts_of_the_most_bytes_and_whole() {
        let part = |bytes: &'static [u8], left| (Bytes::from_static(bytes), left);
        assert_eq!(
            parts(Body::from("abcdefgh"), 3).await,
            [part(b"abc", 8), part(b"def", 5), part(b"gh", 2)],
            "each with what is left before it"
        );
        assert_eq!(
            parts(Body::from("abcdefgh"), usize::MAX).await,
            [part(b"abcdefgh", 8)],
            "over HTTP/1.1"
        );
        assert_eq!(
            parts(Body::new(Streamed([&b"abcd"[..], b"e"].into())), 3).await,
            [part(b"abc", 0), part(b"d", 1), part(b"e", 0)],
            "a stream's parts are not joined"
        );
    }

    #[tokio::test]
    async fn an_http2_answer_the_client_makes_room_for_in_time_is_given() {
        let limits = ConnectionLimits {
            idle: SHORT * 8,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut h2 = H2::open_with(&s, b"h2", &NO_WINDOW).await;
        let stream = h2.get("/ping").await;
        tokio::time::sleep(SHORT).await;
        h2.send(WINDOW_UPDATE, 0, stream, &4_u32.to_be_bytes())
            .await;
        assert_eq!(h2.body(stream, true).await, "pong", "whole");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_http2_connection_is_told_how_many_requests_it_may_have_open() {
        let s = running(NEVER, vec![]).await;
        let mut h2 = H2::open(&s).await;
        let settings = loop {
            let frame = h2.frame(true).await.expect("open");
            if frame.kind == SETTINGS && frame.flags & ACK == 0 {
                break frame.payload;
            }
        };
        // SETTINGS_MAX_CONCURRENT_STREAMS is 3 (RFC 9113, section 6.5.2).
        let streams = settings
            .chunks(6)
            .find(|setting| setting[..2] == [0, 3])
            .map(|setting| u32::from_be_bytes(setting[2..].try_into().expect("four bytes")));
        assert_eq!(streams, Some(HTTP2_STREAMS), "the server's own number");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_http2_connection_is_kept_until_the_idle_limit() {
        let limits = ConnectionLimits {
            idle: SHORT * 8,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut h2 = H2::open(&s).await;
        let stream = h2.get("/ping").await;
        assert_eq!(h2.body(stream, true).await, "pong", "answered first");
        assert!(
            open_after(&mut h2.stream, SHORT * 2).await,
            "kept: a quarter of the limit has passed"
        );
        // And it still serves.
        let stream = h2.get("/ping").await;
        assert_eq!(h2.body(stream, true).await, "pong", "served again");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_http2_connection_with_a_stream_open_is_not_closed_at_the_idle_limit() {
        let limits = ConnectionLimits {
            idle: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut h2 = H2::open(&s).await;
        let first = h2.get("/ping").await;
        assert_eq!(h2.body(first, true).await, "pong", "answered first");
        // The answer takes three times the idle limit.
        let slow = h2.get("/slow").await;
        let started = Instant::now();
        assert_eq!(
            h2.body(slow, true).await,
            "done",
            "the stream in flight was answered whole"
        );
        assert!(
            started.elapsed() >= SHORT * 2,
            "the answer outlasted the idle limit: {:?}",
            started.elapsed()
        );
        // Idle from the end of that answer, it is then closed.
        let (frames, after) = h2.rest(true).await;
        assert!(
            after >= SHORT - Duration::from_millis(50),
            "idle is counted from the end of the answer: {after:?}"
        );
        assert!(!goaways(&frames).is_empty(), "then told to close");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_idle_http2_connection_gives_its_place_back() {
        let limits = ConnectionLimits {
            max: 1,
            idle: SHORT,
            goodbye: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut h2 = H2::open(&s).await;
        let stream = h2.get("/ping").await;
        assert_eq!(h2.body(stream, true).await, "pong", "answered first");
        // The client keeps its side open and says nothing more.
        assert_eq!(
            s.ping().await.0,
            200,
            "the one place was free once the idle limit closed it"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_http2_client_that_reconnects_after_goaway_is_served() {
        let limits = ConnectionLimits {
            idle: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let client = s.client();
        let first = client.get(s.url("/ping")).send().await.expect("an answer");
        assert_eq!(first.version(), reqwest::Version::HTTP_2, "over h2");
        assert_eq!(
            first.text().await.expect("a body"),
            "pong",
            "the first answer"
        );
        tokio::time::sleep(SHORT * 4).await;
        let second = tokio::time::timeout(PATIENCE, client.get(s.url("/ping")).send())
            .await
            .expect("in time")
            .expect("an answer on a new connection");
        assert_eq!(
            second.text().await.expect("a body"),
            "pong",
            "the second answer"
        );
        assert_eq!(s.taken(), 2, "the client opened a second connection");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn requests_inside_the_idle_limit_share_one_connection() {
        for http1 in [false, true] {
            let limits = ConnectionLimits {
                idle: Duration::from_secs(30),
                ..NEVER
            };
            let s = running(limits, vec![]).await;
            let client = if http1 { s.client_http1() } else { s.client() };
            for n in 0..3 {
                let answer = client.get(s.url("/ping")).send().await.expect("an answer");
                assert_eq!(answer.text().await.expect("a body"), "pong", "{n}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert_eq!(s.taken(), 1, "http1 {http1}: the connection was kept");
            s.stopped().await.expect("serving ended without an error");
        }
    }

    #[tokio::test]
    async fn pings_do_not_keep_an_idle_http2_connection_open() {
        // The client below reads nothing, so it never answers the ping an
        // orderly close waits for: the goodbye wait ends the connection.
        let limits = ConnectionLimits {
            idle: SHORT * 2,
            goodbye: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut h2 = H2::open(&s).await;
        let stream = h2.get("/ping").await;
        assert_eq!(h2.body(stream, true).await, "pong", "answered first");
        let started = Instant::now();
        let closed = tokio::time::timeout(PATIENCE, async {
            loop {
                // A ping each 50 ms: bytes arrive, and no stream is open.
                let ping = [0, 0, 8, PING, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
                if h2.stream.write_all(&ping).await.is_err() || h2.stream.flush().await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        assert!(closed.is_ok(), "closed although pings kept arriving");
        assert!(
            started.elapsed() >= SHORT * 2 - Duration::from_millis(50),
            "not before the limit: {:?}",
            started.elapsed()
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_http2_connection_that_agreed_no_protocol_is_idle_like_any_other() {
        // No protocol in the handshake: the server learns that this is
        // HTTP/2 from the preface. Frames that arrive between requests
        // are then no request head, and the idle limit applies.
        let limits = ConnectionLimits {
            idle: SHORT * 2,
            goodbye: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut h2 = H2::open_offering(&s, b"").await;
        let stream = h2.get("/ping").await;
        assert_eq!(h2.body(stream, true).await, "pong", "served over HTTP/2");
        h2.send(PING, 0, 0, &[1, 2, 3, 4, 5, 6, 7, 8]).await;
        let (frames, after) = h2.rest(true).await;
        assert!(
            after >= SHORT * 2 - Duration::from_millis(50),
            "not before the idle limit: {after:?}"
        );
        assert!(!goaways(&frames).is_empty(), "told to close: {frames:?}");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_http2_peer_that_does_not_answer_the_goodbye_is_closed_after_the_wait() {
        let limits = ConnectionLimits {
            max: 1,
            idle: SHORT,
            goodbye: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut h2 = H2::open(&s).await;
        let stream = h2.get("/ping").await;
        assert_eq!(h2.body(stream, false).await, "pong", "answered first");
        // It reads what it is sent and answers nothing, not even the ping
        // an orderly close waits for.
        let (frames, after) = h2.rest(false).await;
        assert!(!goaways(&frames).is_empty(), "told to close: {frames:?}");
        assert!(
            after >= SHORT - Duration::from_millis(50),
            "not before the idle limit: {after:?}"
        );
        assert_eq!(s.ping().await.0, 200, "and its place is free");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_connection_that_has_sent_no_request_is_not_under_the_idle_limit() {
        for alpn in [&b"http/1.1"[..], &b"h2"[..]] {
            let limits = ConnectionLimits {
                idle: SHORT,
                ..NEVER
            };
            let s = running(limits, vec![]).await;
            let mut silent = s.tls(alpn).await;
            if alpn == b"h2" {
                silent
                    .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0")
                    .await
                    .expect("the preface and settings");
            }
            assert!(
                open_after(&mut silent, SHORT * 3).await,
                "kept: the limit on the first head is an hour"
            );
            s.stopped().await.expect("serving ended without an error");
        }
    }

    #[tokio::test]
    async fn an_idle_http1_connection_is_kept_until_the_idle_limit() {
        let limits = ConnectionLimits {
            idle: SHORT * 8,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut kept = answered_http1(&s).await;
        assert!(
            open_after(&mut kept, SHORT * 2).await,
            "kept: a quarter of the limit has passed"
        );
        kept.write_all(b"GET /ping HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
            .await
            .expect("sent");
        let mut answer = Vec::new();
        tokio::time::timeout(PATIENCE, kept.read_to_end(&mut answer))
            .await
            .expect("answered")
            .ok();
        assert!(
            String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 200 OK"),
            "and it still serves"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_idle_http1_connection_is_not_closed_before_the_idle_limit() {
        let limits = ConnectionLimits {
            idle: SHORT * 2,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut kept = answered_http1(&s).await;
        let after = closed_after(&mut kept).await;
        assert!(
            after >= SHORT * 2 - Duration::from_millis(50),
            "not before the limit: {after:?}"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn the_head_limit_alone_does_not_close_a_connection_that_waits_between_requests() {
        let limits = ConnectionLimits {
            head: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut kept = answered_http1(&s).await;
        assert!(
            open_after(&mut kept, SHORT * 3).await,
            "kept: no head has begun, and the idle limit is an hour"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_later_head_begun_and_left_is_closed_at_the_head_limit() {
        let limits = ConnectionLimits {
            head: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut kept = answered_http1(&s).await;
        kept.write_all(b"GET /ping HTTP/1.1\r\nhost: loc")
            .await
            .expect("sent");
        kept.flush().await.expect("flushed");
        let mut rest = Vec::new();
        let started = Instant::now();
        tokio::time::timeout(PATIENCE, kept.read_to_end(&mut rest))
            .await
            .expect("closed at the head limit, with the idle limit an hour")
            .ok();
        assert!(
            started.elapsed() >= SHORT - Duration::from_millis(50),
            "not before the limit: {:?}",
            started.elapsed()
        );
        assert!(
            !String::from_utf8_lossy(&rest).contains("200 OK"),
            "an unfinished head is not served"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_later_head_begun_before_the_idle_limit_has_the_head_limit_to_arrive() {
        let limits = ConnectionLimits {
            idle: SHORT * 2,
            head: Duration::from_secs(10),
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut kept = answered_http1(&s).await;
        tokio::time::sleep(SHORT).await;
        kept.write_all(b"GET /ping HTTP/1.1\r\n")
            .await
            .expect("sent");
        kept.flush().await.expect("flushed");
        // Past the idle limit, inside the head limit.
        tokio::time::sleep(SHORT * 3).await;
        kept.write_all(b"host: localhost\r\nconnection: close\r\n\r\n")
            .await
            .expect("the head's end is taken");
        let mut answer = Vec::new();
        tokio::time::timeout(PATIENCE, kept.read_to_end(&mut answer))
            .await
            .expect("answered")
            .ok();
        let answer = String::from_utf8_lossy(&answer);
        assert!(answer.starts_with("HTTP/1.1 200 OK"), "served: {answer}");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_idle_http1_connection_gives_its_place_back() {
        let limits = ConnectionLimits {
            max: 1,
            idle: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let _kept = answered_http1(&s).await;
        assert_eq!(
            s.ping().await.0,
            200,
            "the one place was free once the idle limit closed it"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_http1_client_that_reconnects_after_an_idle_close_is_served() {
        let limits = ConnectionLimits {
            idle: SHORT,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let client = s.client_http1();
        let first = client.get(s.url("/ping")).send().await.expect("an answer");
        assert_eq!(first.version(), reqwest::Version::HTTP_11, "over HTTP/1.1");
        assert_eq!(
            first.text().await.expect("a body"),
            "pong",
            "the first answer"
        );
        tokio::time::sleep(SHORT * 4).await;
        let second = tokio::time::timeout(PATIENCE, client.get(s.url("/ping")).send())
            .await
            .expect("in time")
            .expect("an answer on a new connection");
        assert_eq!(
            second.text().await.expect("a body"),
            "pong",
            "the second answer"
        );
        assert_eq!(s.taken(), 2, "the client opened a second connection");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn an_answer_that_takes_longer_than_the_idle_limit_is_still_given() {
        // The limit is on the wait between requests, not on a request's work.
        for http1 in [false, true] {
            let limits = ConnectionLimits {
                idle: SHORT,
                ..NEVER
            };
            let s = running(limits, vec![]).await;
            let client = if http1 { s.client_http1() } else { s.client() };
            // One answered request first, so the connection can be idle.
            let first = client.get(s.url("/ping")).send().await.expect("an answer");
            assert_eq!(
                first.text().await.expect("a body"),
                "pong",
                "the first answer"
            );
            let slow = tokio::time::timeout(PATIENCE, client.get(s.url("/slow")).send())
                .await
                .expect("in time")
                .expect("the connection was kept while the request ran");
            assert_eq!(slow.text().await.expect("a body"), "done", "http1 {http1}");
            assert_eq!(s.taken(), 1, "http1 {http1}: on the one connection");
            s.stopped().await.expect("serving ended without an error");
        }
    }

    #[tokio::test]
    async fn the_idle_limit_of_an_http1_connection_counts_from_the_end_of_its_answer() {
        let limits = ConnectionLimits {
            idle: SHORT * 2,
            ..NEVER
        };
        let s = running(limits, vec![]).await;
        let mut kept = answered_http1(&s).await;
        // An answer that takes longer than the idle limit.
        kept.write_all(b"GET /slow HTTP/1.1\r\nhost: localhost\r\n\r\n")
            .await
            .expect("sent");
        let mut answer = [0; 1024];
        let mut read = 0;
        while !answer[..read].ends_with(b"done") {
            read += tokio::time::timeout(PATIENCE, kept.read(&mut answer[read..]))
                .await
                .expect("answered")
                .expect("read");
        }
        let after = closed_after(&mut kept).await;
        assert!(
            after >= SHORT * 2 - Duration::from_millis(50),
            "the whole idle limit after the answer: {after:?}"
        );
        s.stopped().await.expect("serving ended without an error");
    }

    // The body of an answer.

    /// `body` as the listener sends it, for a request of `held`.
    fn answering(held: &Arc<Held>, body: Body) -> Answering {
        Answering {
            body,
            rest: Bytes::new(),
            most: usize::MAX,
            request: held.begin(false),
        }
    }

    #[tokio::test]
    async fn an_answers_body_keeps_its_length() {
        let held = Held::new(false);
        let body = answering(&held, Body::from("pong"));
        assert_eq!(
            body.size_hint().exact(),
            Some(4),
            "the length is known, so the answer is not sent in chunks"
        );
        assert!(!body.is_end_stream(), "four bytes are still to come");
    }

    #[tokio::test]
    async fn an_answer_with_no_body_is_at_its_end_from_the_start() {
        let held = Held::new(false);
        let body = answering(&held, Body::empty());
        assert!(body.is_end_stream(), "nothing to send");
        assert_eq!(body.size_hint().exact(), Some(0), "and its length is none");
    }

    #[tokio::test]
    async fn an_answers_body_arrives_whole_and_the_request_is_in_flight_until_it_is_dropped() {
        use http_body_util::BodyExt;
        let held = Held::new(false);
        let mut body = answering(&held, Body::from("pong"));
        assert_eq!(held.due(&NEVER), None, "in flight while the body waits");
        let frame = body.frame().await.expect("a frame").expect("no error");
        assert_eq!(frame.into_data().expect("data"), "pong", "the bytes");
        assert!(body.frame().await.is_none(), "and then its end");
        assert_eq!(held.due(&NEVER), None, "in flight until it is dropped");
        drop(body);
        assert_eq!(
            held.due(&NEVER).map(|(_, end)| end),
            Some(End::Goodbye),
            "idle once the body is gone"
        );
    }

    // A listener that is full.

    #[tokio::test]
    async fn a_listener_below_its_limit_is_never_found_full() {
        let limits = ConnectionLimits { max: 3, ..NEVER };
        let s = running(limits, vec![]).await;
        let _first = s.tls(b"http/1.1").await;
        let _second = s.tls(b"http/1.1").await;
        // The listener asks for a third connection only after it has
        // looked for a free place for it: from then on, a listener that
        // found itself full would have said so.
        until("the listener asks for a third connection", || {
            s.asked() == 3
        })
        .await;
        assert_eq!(s.taken(), 2, "two were taken");
        assert_eq!(s.full(), 0, "two of three places are held");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_listener_at_its_limit_is_found_full_once() {
        let limits = ConnectionLimits { max: 2, ..NEVER };
        let s = running(limits, vec![]).await;
        let first = s.tls(b"http/1.1").await;
        let _second = s.tls(b"http/1.1").await;
        until("the listener finds every place held", || s.full() >= 1).await;
        assert_eq!(s.full(), 1, "every place is held");
        // More that wait add nothing: it is the same time of being full.
        // Freeing one place then lets exactly one of them in, and the
        // listener is full a second time: a count past 2 is one the
        // waiting connections added.
        let _waiting = [s.tcp().await, s.tcp().await, s.tcp().await];
        drop(first);
        until("a waiting connection takes the freed place", || {
            s.taken() == 3 && s.full() >= 2
        })
        .await;
        assert_eq!(s.full(), 2, "once for each time it filled");
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_listener_is_found_full_again_each_time_it_fills() {
        let limits = ConnectionLimits { max: 1, ..NEVER };
        let s = running(limits, vec![]).await;
        for time in 1..=3 {
            // The handshake ends only once the listener has taken the
            // connection, so the place freed before it is seen by then.
            let held = s.tls(b"http/1.1").await;
            until("the listener finds its one place held", || s.full() >= time).await;
            assert_eq!(s.full(), time, "full for the {time}. time");
            drop(held);
        }
        s.stopped().await.expect("serving ended without an error");
    }

    #[tokio::test]
    async fn a_failed_accept_does_not_make_a_listener_full() {
        let limits = ConnectionLimits {
            max: 1,
            accept_pause: Duration::from_millis(10),
            ..NEVER
        };
        let s = running(limits, vec![out_of_descriptors(), out_of_descriptors()]).await;
        // A third ask follows both failures, each with its place given back.
        until("a third ask after two failures", || s.asked() == 3).await;
        assert_eq!(s.full(), 0, "no connection is held");
        s.stopped().await.expect("serving ended without an error");
    }

    #[test]
    fn the_default_limits_are_ten_seconds_thirty_seconds_and_one_second() {
        assert_eq!(
            ConnectionLimits::default(),
            ConnectionLimits {
                handshake: Duration::from_secs(10),
                first_head: Duration::from_secs(30),
                head: Duration::from_secs(30),
                idle: Duration::from_secs(120),
                goodbye: Duration::from_secs(5),
                accept_pause: Duration::from_secs(1),
                max: 512,
                drain_bytes: 16 << 20,
                drain_time: Duration::from_secs(5),
            },
            "the limits serve applies"
        );
    }
}
