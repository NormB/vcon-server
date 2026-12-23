// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! The peers whose connections used plain X25519 or ChaCha20-Poly1305.
//!
//! `tls.profile = "hybrid"` offers both and the coming default, `approved`,
//! neither. Until the default changes, an operator reads here which peers
//! to look at first: one line in the log for each peer and algorithm. A
//! gauge in `GET /metrics` says when each algorithm was last used. It names
//! no peer: a key that may read the metrics may read nothing else, and must
//! not learn the addresses of the operator's systems.
//!
//! A connection the listeners take is read once its handshake is done. One
//! the server makes is read from what rustls gives its session store
//! ([`watch`]): the group of each TLS 1.3 handshake, and the cipher suite
//! with a TLS 1.3 session ticket. So a server that speaks only TLS 1.2, or
//! that sends no ticket, may use either unseen. The S3 client takes no
//! configuration of ours and is not read at all.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::net::IpAddr;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use rustls::client::{
    ClientSessionMemoryCache, ClientSessionStore, Resumption, Tls12ClientSessionValue,
    Tls13ClientSessionValue,
};
use rustls::pki_types::ServerName;
use rustls::{CipherSuite, ClientConfig, NamedGroup, ServerConnection};

/// The most pairs of peer and algorithm that get a line of their own.
/// Anyone who can reach a listener can finish a handshake, so without a
/// bound a stranger could fill the memory and the log.
const NAMED: usize = 100;

/// What stands in the log for every peer after the first [`NAMED`].
const OTHERS: &str = "other";

/// The sessions kept for resumption, for all servers of one client:
/// rustls's own default.
const SESSIONS: usize = 256;

/// Which end began the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Direction {
    /// The peer did: it is a client of a listener.
    Inbound,
    /// This server did: the peer is a server it uses.
    Outbound,
}

impl Direction {
    fn name(self) -> &'static str {
        match self {
            Direction::Inbound => "inbound",
            Direction::Outbound => "outbound",
        }
    }
}

/// The name of `group` when `approved` does not offer it but `hybrid` does.
fn group_name(group: NamedGroup) -> Option<&'static str> {
    (group == NamedGroup::X25519).then_some("X25519")
}

/// The name of `suite`'s cipher when `approved` does not offer it but
/// `hybrid` does.
fn cipher_name(suite: CipherSuite) -> Option<&'static str> {
    matches!(
        suite,
        CipherSuite::TLS13_CHACHA20_POLY1305_SHA256
            | CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256
            | CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256
    )
    .then_some("ChaCha20-Poly1305")
}

#[derive(Debug, Default)]
pub(super) struct Seen(Mutex<Uses>);

#[derive(Debug, Default)]
struct Uses {
    /// Each algorithm used, and when last, in seconds since 1970.
    last: BTreeMap<(Direction, &'static str), u64>,
    /// Each peer and algorithm the log has named.
    logged: BTreeSet<(Direction, String, &'static str)>,
}

/// What this process has seen.
static SEEN: LazyLock<Arc<Seen>> = LazyLock::new(Arc::default);

impl Seen {
    /// Notes that a connection with `peer` used `algorithm` at `now`. The
    /// first time for a pair is logged.
    pub(super) fn note(&self, direction: Direction, peer: &str, algorithm: &'static str, now: u64) {
        let first = {
            let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            seen.last.insert((direction, algorithm), now);
            let mut key = (direction, peer.to_owned(), algorithm);
            if seen.logged.len() >= NAMED && !seen.logged.contains(&key) {
                OTHERS.clone_into(&mut key.1);
            }
            let named = key.1.clone();
            seen.logged.insert(key).then_some(named)
        };
        if let Some(peer) = first {
            tracing::warn!(
                %peer,
                direction = direction.name(),
                algorithm,
                "a TLS connection used an algorithm that tls.profile = \"approved\", the default \
                 of a coming release, does not offer: see \
                 https://vcon-server.com/docs/post-quantum-tls/#the-coming-default"
            );
        }
    }

    /// The gauge, in Prometheus's text format.
    pub(super) fn text(&self) -> String {
        const NAME: &str = "vcon_tls_unapproved_last_use_timestamp_seconds";
        let mut out = format!(
            "# HELP {NAME} When a TLS connection last used an algorithm that tls.profile = \
             \"approved\" does not offer, in seconds since 1970, by this process since it \
             started. The log names the peers.\n\
             # TYPE {NAME} gauge\n"
        );
        let seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for ((direction, algorithm), at) in &seen.last {
            // A String's writes do not fail.
            let _ = writeln!(
                out,
                "{NAME}{{direction=\"{}\",algorithm=\"{algorithm}\"}} {at}",
                direction.name()
            );
        }
        out
    }
}

/// Seconds since 1970; 0 on a host whose clock is before that.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Notes what a connection the listener took agreed with `peer`.
pub(crate) fn accepted(peer: Option<IpAddr>, connection: &ServerConnection) {
    let group = connection
        .negotiated_key_exchange_group()
        .and_then(|g| group_name(g.name()));
    let cipher = connection
        .negotiated_cipher_suite()
        .and_then(|s| cipher_name(s.suite()));
    for algorithm in [group, cipher].into_iter().flatten() {
        let peer = peer.map_or_else(
            || "unknown".to_owned(),
            |peer| peer.to_canonical().to_string(),
        );
        SEEN.note(Direction::Inbound, &peer, algorithm, now());
    }
}

/// Makes the connections of `config` noted.
pub(crate) fn watch(config: &mut ClientConfig) {
    watch_in(Arc::clone(&SEEN), config);
}

/// [`watch`], noting in `seen`; the tests pass their own.
pub(super) fn watch_in(seen: Arc<Seen>, config: &mut ClientConfig) {
    config.resumption = Resumption::store(Arc::new(Watched {
        sessions: ClientSessionMemoryCache::new(SESSIONS),
        seen,
    }));
}

/// The gauge of `GET /metrics`.
pub(crate) fn text() -> String {
    SEEN.text()
}

/// rustls's session store, which notes what it is told.
#[derive(Debug)]
struct Watched {
    sessions: ClientSessionMemoryCache,
    seen: Arc<Seen>,
}

impl Watched {
    fn note(&self, server: &ServerName<'_>, algorithm: Option<&'static str>) {
        if let Some(algorithm) = algorithm {
            self.seen
                .note(Direction::Outbound, &server.to_str(), algorithm, now());
        }
    }
}

impl ClientSessionStore for Watched {
    fn set_kx_hint(&self, server_name: ServerName<'static>, group: NamedGroup) {
        self.note(&server_name, group_name(group));
        self.sessions.set_kx_hint(server_name, group);
    }

    fn kx_hint(&self, server_name: &ServerName<'_>) -> Option<NamedGroup> {
        self.sessions.kx_hint(server_name)
    }

    fn set_tls12_session(&self, server_name: ServerName<'static>, value: Tls12ClientSessionValue) {
        self.sessions.set_tls12_session(server_name, value);
    }

    fn tls12_session(&self, server_name: &ServerName<'_>) -> Option<Tls12ClientSessionValue> {
        self.sessions.tls12_session(server_name)
    }

    fn remove_tls12_session(&self, server_name: &ServerName<'static>) {
        self.sessions.remove_tls12_session(server_name);
    }

    fn insert_tls13_ticket(
        &self,
        server_name: ServerName<'static>,
        value: Tls13ClientSessionValue,
    ) {
        self.note(&server_name, cipher_name(value.suite().common.suite));
        self.sessions.insert_tls13_ticket(server_name, value);
    }

    fn take_tls13_ticket(
        &self,
        server_name: &ServerName<'static>,
    ) -> Option<Tls13ClientSessionValue> {
        self.sessions.take_tls13_ticket(server_name)
    }
}
