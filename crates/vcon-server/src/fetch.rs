// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Fetching the files a vCon refers to by `url`, for a tenant whose
//! setting `url_fetch` is `require`, so that each can be held to the rules
//! only the file can judge (`vcon::external`): its `content_hash`, its
//! media type, and the channels of a recording.
//!
//! A fetch goes only where the server's `[url_fetch]` table lets it:
//!
//! - HTTPS only, under the server's `tls.profile` and with the system's
//!   certificate authorities, and no proxy;
//! - only to a host of `url_fetch.hosts`: a name, or `*.` and a name for
//!   the names under it; with none listed, nothing is fetched;
//! - never to an address that is not public: a name that resolves to a
//!   loopback, private, link-local, shared, documentation, multicast or
//!   reserved address, of IPv4 or IPv6 (an IPv4 address mapped into IPv6
//!   is judged as IPv4), is not fetched, and the connection goes to the
//!   addresses that were checked;
//! - a redirect is followed only to the same host and port over HTTPS,
//!   five at most;
//! - a file larger than `url_fetch.max_bytes` is not read past that size,
//!   a fetch that takes longer than `url_fetch.timeout_seconds` is given
//!   up, and a vCon that refers to more than `url_fetch.max_files` files is
//!   not fetched at all.
//!
//! Each failure refuses the store with
//! [`url-unfetched`](https://vcon-server.com/problems/url-unfetched/),
//! naming the `url` and why ([`Failure`]); the URL itself is never logged
//! or answered, since it may carry a token.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::{Attempt, Policy};

/// The `[url_fetch]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Settings {
    /// The hosts a file may be fetched from (`url_fetch.hosts`): a name in
    /// lower case, or `*.` and a name for every name under it. None unless
    /// configured, and then nothing is fetched.
    pub hosts: Vec<String>,
    /// The largest file fetched (`url_fetch.max_bytes`).
    pub max_bytes: u64,
    /// How long one fetch may take, its redirects and its body with it
    /// (`url_fetch.timeout_seconds`).
    pub timeout: Duration,
    /// The most files of one vCon fetched (`url_fetch.max_files`).
    pub max_files: usize,
}

/// The largest file fetched unless configured: 64 MiB.
pub const MAX_BYTES: u64 = 64 << 20;

/// How long one fetch may take unless configured.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// The most files of one vCon fetched unless configured.
pub const MAX_FILES: usize = 16;

/// The most redirects one fetch follows.
const REDIRECTS: usize = 5;

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            hosts: Vec::new(),
            max_bytes: MAX_BYTES,
            timeout: TIMEOUT,
            max_files: MAX_FILES,
        }
    }
}

impl Settings {
    /// Settings with `hosts` and every other value at its default.
    #[must_use]
    pub fn with_hosts(hosts: Vec<String>) -> Settings {
        Settings {
            hosts,
            ..Settings::default()
        }
    }

    /// Whether `host` (in lower case) is one `hosts` lets a file come from.
    fn allows(&self, host: &str) -> bool {
        self.hosts
            .iter()
            .any(|allowed| match allowed.strip_prefix("*.") {
                Some(domain) => host
                    .strip_suffix(domain)
                    .is_some_and(|sub| sub.len() > 1 && sub.ends_with('.')),
                None => allowed == host,
            })
    }
}

/// Whether `text` is a host `url_fetch.hosts` may list: a DNS name of
/// letters, digits, hyphens and dots in lower case, or one after `*.`.
#[must_use]
pub fn is_host_pattern(text: &str) -> bool {
    let name = text.strip_prefix("*.").unwrap_or(text);
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// Why a file was not fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Failure {
    /// The vCon refers to more files than `url_fetch.max_files`.
    TooManyFiles,
    /// The URL is not an https URL with a host.
    NotHttps,
    /// The host is not in `url_fetch.hosts`.
    HostNotListed,
    /// The host is, or resolves to, an address that is not public.
    NotPublic,
    /// The host has no address.
    NoAddress,
    /// A redirect went to another host, port or scheme, or there were
    /// more than five.
    Redirect,
    /// The answer's status was not 200.
    Status(u16),
    /// The file is larger than `url_fetch.max_bytes`.
    TooLarge,
    /// The fetch took longer than `url_fetch.timeout_seconds`.
    Timeout,
    /// The connection, TLS or HTTP failed.
    Transport,
    /// The server has no room for more of the file now
    /// (`limits.body_memory`).
    NoRoom,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::TooManyFiles => {
                f.write_str("the vCon refers to more files than url_fetch.max_files")
            }
            Failure::NotHttps => f.write_str("the url is not an https URL with a host"),
            Failure::HostNotListed => f.write_str("its host is not in url_fetch.hosts"),
            Failure::NotPublic => {
                f.write_str("its host is, or resolves to, an address that is not public")
            }
            Failure::NoAddress => f.write_str("its host has no address"),
            Failure::Redirect => f.write_str(
                "a redirect went to another host, port or scheme, or there were more than five",
            ),
            Failure::Status(status) => write!(f, "the answer's status was {status}, not 200"),
            Failure::TooLarge => f.write_str("the file is larger than url_fetch.max_bytes"),
            Failure::Timeout => f.write_str("the fetch took longer than url_fetch.timeout_seconds"),
            Failure::Transport => f.write_str("the connection, TLS or HTTP failed"),
            Failure::NoRoom => {
                f.write_str("the server holds as many bytes as limits.body_memory allows")
            }
        }
    }
}

/// A file fetched: its bytes and the `Content-Type` it was answered with.
#[derive(Debug)]
pub struct Fetched {
    /// The body of the answer.
    pub bytes: Vec<u8>,
    /// The answer's `Content-Type`, when it had one that is text.
    pub content_type: Option<String>,
}

/// The fetcher of a server: one HTTP client, held to [`Settings`].
#[derive(Clone)]
pub struct Fetcher {
    client: reqwest::Client,
    settings: Arc<Settings>,
    addresses: Addresses,
}

impl fmt::Debug for Fetcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fetcher")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// Which addresses a fetch may connect to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Addresses {
    /// Public addresses only: the server's policy.
    Public,
    /// Any address: for tests, whose servers listen on loopback.
    #[cfg(test)]
    Any,
}

impl Addresses {
    fn allows(self, ip: IpAddr) -> bool {
        match self {
            Addresses::Public => is_public(ip),
            #[cfg(test)]
            Addresses::Any => true,
        }
    }
}

/// The resolver of a fetch: the system's, refusing a name with any
/// address that is not allowed, so the connection goes only to addresses
/// that were checked.
struct Checked(Addresses);

/// A name resolved to an address that is not public.
#[derive(Debug)]
struct NotPublicAddress;

impl fmt::Display for NotPublicAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the name resolves to an address that is not public")
    }
}

impl std::error::Error for NotPublicAddress {}

impl Resolve for Checked {
    fn resolve(&self, name: Name) -> Resolving {
        let addresses = self.0;
        Box::pin(async move {
            let found: Vec<SocketAddr> =
                tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if found.iter().any(|addr| !addresses.allows(addr.ip())) {
                return Err(Box::new(NotPublicAddress) as Box<dyn std::error::Error + Send + Sync>);
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

impl Fetcher {
    /// The fetcher of `settings`, whose connections keep to `profile`.
    ///
    /// # Errors
    ///
    /// The HTTP client could not be made: the profile has no cipher suite,
    /// or the system's certificate authorities could not be read. With no
    /// host listed nothing is fetched, so they are not read: a host
    /// without them still starts.
    pub fn new(settings: Settings, profile: crate::tls::Profile) -> Result<Fetcher, String> {
        use rustls_platform_verifier::BuilderVerifierExt;
        let cannot = |e: rustls::Error| format!("url_fetch: TLS cannot be set up: {e}");
        let builder = profile.client_builder().map_err(cannot)?;
        let mut tls = if settings.hosts.is_empty() {
            builder.with_root_certificates(rustls::RootCertStore::empty())
        } else {
            builder.with_platform_verifier().map_err(cannot)?
        }
        .with_no_client_auth();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        crate::tls::unapproved::watch(&mut tls);
        let builder = reqwest::Client::builder().tls_backend_preconfigured(tls);
        Fetcher::build(settings, Addresses::Public, builder)
    }

    /// A fetcher for tests: any address, and `ca` as the only certificate
    /// authority.
    #[cfg(test)]
    pub(crate) fn for_tests(settings: Settings, ca: &str) -> Fetcher {
        let builder = reqwest::Client::builder()
            .tls_certs_only([reqwest::Certificate::from_pem(ca.as_bytes()).expect("a PEM")]);
        Fetcher::build(settings, Addresses::Any, builder).expect("a client")
    }

    fn build(
        settings: Settings,
        addresses: Addresses,
        builder: reqwest::ClientBuilder,
    ) -> Result<Fetcher, String> {
        let client = builder
            .https_only(true)
            .no_proxy()
            .timeout(settings.timeout)
            .redirect(Policy::custom(same_origin))
            .dns_resolver(Arc::new(Checked(addresses)))
            .build()
            .map_err(|e| format!("url_fetch: the HTTP client cannot be made: {e}"))?;
        Ok(Fetcher {
            client,
            settings: Arc::new(settings),
            addresses,
        })
    }

    /// The most files of one vCon fetched.
    #[must_use]
    pub fn max_files(&self) -> usize {
        self.settings.max_files
    }

    /// Fetches the file at `url`.
    ///
    /// # Errors
    ///
    /// The [`Failure`] that stopped it.
    pub async fn fetch(&self, url: &str) -> Result<Fetched, Failure> {
        self.fetch_within(url, |_| true).await
    }

    /// [`Fetcher::fetch`], asking `room` for each part of the file as it
    /// arrives, by its size. The fetch ends with [`Failure::NoRoom`] when
    /// there is none.
    pub(crate) async fn fetch_within(
        &self,
        url: &str,
        room: impl Fn(usize) -> bool,
    ) -> Result<Fetched, Failure> {
        let parsed = reqwest::Url::parse(url).map_err(|_| Failure::NotHttps)?;
        if parsed.scheme() != "https" {
            return Err(Failure::NotHttps);
        }
        let host = parsed
            .host_str()
            .filter(|host| !host.is_empty())
            .ok_or(Failure::NotHttps)?
            .to_ascii_lowercase();
        // An address in the URL is not resolved, so it is judged here.
        let literal = host.trim_start_matches('[').trim_end_matches(']');
        if let Ok(ip) = literal.parse::<IpAddr>() {
            self.address(ip)?;
        }
        if !self.settings.allows(&host) {
            return Err(Failure::HostNotListed);
        }
        let mut answer = self.client.get(parsed).send().await.map_err(failure)?;
        if answer.status() != reqwest::StatusCode::OK {
            return Err(Failure::Status(answer.status().as_u16()));
        }
        let max = self.settings.max_bytes;
        if answer.content_length().is_some_and(|length| length > max) {
            return Err(Failure::TooLarge);
        }
        let content_type = answer
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let mut bytes = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(failure)? {
            if bytes.len() as u64 + chunk.len() as u64 > max {
                return Err(Failure::TooLarge);
            }
            if !room(chunk.len()) {
                return Err(Failure::NoRoom);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Fetched {
            bytes,
            content_type,
        })
    }

    fn address(&self, ip: IpAddr) -> Result<(), Failure> {
        if self.addresses.allows(ip) {
            Ok(())
        } else {
            Err(Failure::NotPublic)
        }
    }
}

/// A redirect is followed to the same scheme, host and port as the first
/// URL, five at most.
fn same_origin(attempt: Attempt<'_>) -> reqwest::redirect::Action {
    let first = &attempt.previous()[0];
    let next = attempt.url();
    let same = next.scheme() == "https"
        && next.host_str() == first.host_str()
        && next.port_or_known_default() == first.port_or_known_default();
    if same && attempt.previous().len() <= REDIRECTS {
        attempt.follow()
    } else {
        attempt.error(RedirectRefused)
    }
}

/// A redirect that was not followed.
#[derive(Debug)]
struct RedirectRefused;

impl fmt::Display for RedirectRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the redirect is not followed")
    }
}

impl std::error::Error for RedirectRefused {}

/// The [`Failure`] a reqwest error is.
fn failure(error: reqwest::Error) -> Failure {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(&error);
    while let Some(cause) = source {
        if cause.is::<NotPublicAddress>() {
            return Failure::NotPublic;
        }
        if cause.is::<RedirectRefused>() {
            return Failure::Redirect;
        }
        source = cause.source();
    }
    if error.is_timeout() {
        Failure::Timeout
    } else if error.is_redirect() {
        Failure::Redirect
    } else if error.is_connect() && error.to_string().contains("dns") {
        Failure::NoAddress
    } else {
        Failure::Transport
    }
}

/// Whether `ip` is a public address: none of the special-purpose blocks
/// of the IANA registries (RFC 6890) that are not globally reachable.
#[must_use]
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(v4) => is_public_v4(v4),
            None => is_public_v6(ip),
        },
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a == 10
        || a == 127
        || (a == 100 && (64..128).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..32).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 0 && c == 2)
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (18..20).contains(&b))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a >= 224)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // The NAT64 well-known prefix (RFC 6052, 96 bits) carries an IPv4
    // address in its last 32 bits.
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        let [hi, lo] = [s[6], s[7]];
        let v4 = Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo));
        return is_public_v4(v4);
    }
    !(ip.is_unspecified()
        || ip.is_loopback()
        // The IPv4-compatible block (96 zero bits) and the discard block
        // (RFC 6666).
        || s[..6] == [0; 6]
        || s[..4] == [0x100, 0, 0, 0]
        // The NAT64 prefix for local use (RFC 8215): where the translator
        // leads is its network's own choice.
        || s[..3] == [0x64, 0xff9b, 1]
        // Unique local (RFC 4193), link-local, site-local and multicast.
        || (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xffc0) == 0xfe80
        || (s[0] & 0xffc0) == 0xfec0
        || (s[0] & 0xff00) == 0xff00
        // The IETF protocol assignments (Teredo, ORCHID and others), the
        // documentation block of RFC 3849, 6to4 (RFC 3056) and the
        // documentation block of RFC 9637.
        || (s[0] == 0x2001 && s[1] < 0x0200)
        || (s[0] == 0x2001 && s[1] == 0x0db8)
        || s[0] == 0x2002
        || (s[0] == 0x3fff && s[1] < 0x1000))
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    use axum::Router;
    use axum::http::header::{CONTENT_TYPE, LOCATION};
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::get;
    use tokio::net::TcpListener;

    use super::{Failure, Fetcher, Settings, is_host_pattern, is_public};

    #[test]
    fn only_public_addresses_are_fetched_from() {
        let v4 = |a, b, c, d| IpAddr::V4(Ipv4Addr::new(a, b, c, d));
        let v6 = |s: [u16; 8]| IpAddr::V6(Ipv6Addr::from(s));
        let cases = [
            (v4(93, 184, 215, 14), true),
            (v6([0x2606, 0x4700, 0, 0, 0, 0, 0, 0x1111]), true),
            (v4(127, 0, 0, 1), false),
            (v4(10, 1, 2, 3), false),
            (v4(100, 64, 0, 1), false),
            (v4(169, 254, 169, 254), false),
            (v4(172, 31, 0, 1), false),
            (v4(192, 168, 1, 1), false),
            (v4(198, 18, 0, 1), false),
            (v4(203, 0, 113, 9), false),
            (v4(224, 0, 0, 1), false),
            (v4(255, 255, 255, 255), false),
            (v4(0, 0, 0, 0), false),
            (v6([0, 0, 0, 0, 0, 0, 0, 1]), false),
            (v6([0; 8]), false),
            (v6([0xfd00, 0, 0, 0, 0, 0, 0, 1]), false),
            (v6([0xfe80, 0, 0, 0, 0, 0, 0, 1]), false),
            (v6([0xff02, 0, 0, 0, 0, 0, 0, 1]), false),
            (v6([0x2001, 0xdb8, 0, 0, 0, 0, 0, 1]), false),
            (v6([0, 0, 0, 0, 0, 0xffff, 0x7f00, 1]), false),
            (v6([0, 0, 0, 0, 0, 0xffff, 0x5db8, 0xd70e]), true),
            (v6([0x64, 0xff9b, 0, 0, 0, 0, 0x0a00, 1]), false),
            (v6([0x64, 0xff9b, 0, 0, 0, 0, 0x5db8, 0xd70e]), true),
            (v6([0x64, 0xff9b, 1, 0, 0, 0, 0x0a00, 1]), false),
            (v6([0x64, 0xff9b, 1, 0xffff, 0, 0, 0x5db8, 0xd70e]), false),
            (v6([0x2002, 0x7f00, 1, 0, 0, 0, 0, 0]), false),
        ];
        for (ip, public) in cases {
            assert_eq!(is_public(ip), public, "{ip}");
        }
    }

    #[test]
    fn a_host_pattern_is_a_lower_case_name_or_a_wildcard_over_one() {
        for good in [
            "example.com",
            "*.example.com",
            "media-1.example.com",
            "localhost",
        ] {
            assert!(is_host_pattern(good), "{good}");
        }
        for bad in [
            "",
            "*.",
            "Example.com",
            "https://example.com",
            "a..b",
            "-a.com",
            "a.com:443",
            "*",
        ] {
            assert!(!is_host_pattern(bad), "{bad:?}");
        }
        let settings =
            Settings::with_hosts(vec!["*.example.com".to_owned(), "files.test".to_owned()]);
        assert!(
            settings.allows("a.example.com"),
            "a name under the wildcard"
        );
        assert!(
            !settings.allows("example.com"),
            "the wildcard is for names under it"
        );
        assert!(
            !settings.allows("badexample.com"),
            "a suffix that is not a label"
        );
        assert!(settings.allows("files.test"), "a name listed");
        assert!(!settings.allows("other.test"), "a name not listed");
    }

    /// A server for `localhost` on a loopback port, with the routes of
    /// `app`, and the PEM of its certificate.
    async fn server(app: Router) -> (SocketAddr, String, tokio::sync::oneshot::Sender<()>) {
        let dir = tempfile::tempdir().expect("temp dir");
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
            .expect("a certificate");
        let pem = made.cert.pem();
        let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
        std::fs::write(&cert, &pem).expect("write");
        std::fs::write(&key, made.signing_key.serialize_pem()).expect("write");
        std::fs::set_permissions(
            &key,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
        )
        .expect("chmod 0600");
        let tls = crate::api::tls_config(&cert, &key).expect("loads");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(crate::api::serve(listener, tls, app, async {
            stopped.await.ok();
        }));
        (addr, pem, stop)
    }

    fn typed(body: &'static [u8]) -> ([(axum::http::HeaderName, &'static str); 1], &'static [u8]) {
        ([(CONTENT_TYPE, "audio/x-wav")], body)
    }

    #[tokio::test]
    async fn a_fetch_keeps_to_its_host_its_size_and_its_redirects() {
        let app = Router::new()
            .route("/file", get(|| async { typed(b"RIFF") }))
            .route(
                "/untyped",
                get(|| async { axum::response::Response::new(axum::body::Body::from("bytes")) }),
            )
            .route("/big", get(|| async { vec![0u8; 2048] }))
            .route("/missing", get(|| async { StatusCode::NOT_FOUND }))
            .route(
                "/here",
                get(|| async {
                    let mut headers = HeaderMap::new();
                    headers.insert(LOCATION, "/file".parse().expect("a header"));
                    (StatusCode::FOUND, headers)
                }),
            )
            .route(
                "/away",
                get(|| async {
                    let mut headers = HeaderMap::new();
                    headers.insert(
                        LOCATION,
                        "https://elsewhere.test/file".parse().expect("a header"),
                    );
                    (StatusCode::FOUND, headers)
                }),
            )
            .route(
                "/loop",
                get(|| async {
                    let mut headers = HeaderMap::new();
                    headers.insert(LOCATION, "/loop".parse().expect("a header"));
                    (StatusCode::FOUND, headers)
                }),
            );
        let (addr, pem, _stop) = server(app).await;
        let settings = Settings {
            max_bytes: 1024,
            ..Settings::with_hosts(vec!["localhost".to_owned()])
        };
        let fetcher = Fetcher::for_tests(settings, &pem);
        let at = |path: &str| format!("https://localhost:{}{path}", addr.port());
        let file = fetcher.fetch(&at("/file")).await.expect("fetched");
        assert_eq!(file.bytes, b"RIFF", "the body");
        assert_eq!(
            file.content_type.as_deref(),
            Some("audio/x-wav"),
            "its type"
        );
        assert_eq!(
            fetcher
                .fetch_within(&at("/file"), |size| size > 1 << 20)
                .await
                .map(|_| ()),
            Err(Failure::NoRoom),
            "no more is held than there is room for"
        );
        let untyped = fetcher.fetch(&at("/untyped")).await.expect("fetched");
        assert_eq!(untyped.content_type, None, "no Content-Type");
        let redirected = fetcher.fetch(&at("/here")).await.expect("followed");
        assert_eq!(
            redirected.bytes, b"RIFF",
            "a redirect on the same host is followed"
        );
        let cases = [
            (at("/big"), Failure::TooLarge),
            (at("/missing"), Failure::Status(404)),
            (at("/away"), Failure::Redirect),
            (at("/loop"), Failure::Redirect),
            (
                format!("http://localhost:{}/file", addr.port()),
                Failure::NotHttps,
            ),
            (
                format!("https://127.0.0.1:{}/file", addr.port()),
                Failure::HostNotListed,
            ),
            (
                "https://elsewhere.test/file".to_owned(),
                Failure::HostNotListed,
            ),
        ];
        for (url, failure) in cases {
            assert_eq!(fetcher.fetch(&url).await.map(|_| ()), Err(failure), "{url}");
        }
        let public = Fetcher::new(
            Settings::with_hosts(vec!["localhost".to_owned()]),
            crate::tls::Profile::Hybrid,
        )
        .expect("a client");
        assert_eq!(
            public.fetch(&at("/file")).await.map(|_| ()),
            Err(Failure::NotPublic),
            "the server's policy fetches nothing from a loopback address"
        );
    }
}
