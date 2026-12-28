// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The one place that uses the HTTP library: one request after the other,
//! repeated while the server is busy or does not answer.

use std::io::Read;
use std::time::{Duration, Instant};

use rustls::RootCertStore;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use ureq::Agent;
use ureq::http::header::{
    AUTHORIZATION, CONTENT_TYPE, ETAG, EXPECT, HeaderName, LOCATION, RETRY_AFTER,
};
use ureq::http::{HeaderMap, HeaderValue, Uri};
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use zeroize::Zeroizing;

use crate::{Error, Key, Options, Problem};

/// The longest head of an answer, in bytes.
const MAX_HEAD: usize = 16 << 10;

/// How much of the body of a refusal is read, in bytes. A vcon-server's is
/// far shorter; of a longer one, of a proxy, the status is enough.
const MAX_REFUSAL: u64 = 64 << 10;

/// A body longer than this is sent once the server says that it takes it,
/// so that a refusal by its length arrives before the connection ends.
const ASK_FIRST: usize = 1 << 20;

/// The first wait before a request is repeated, and the longest.
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub(crate) struct Http {
    agent: Agent,
    base: String,
    /// `Authorization`, marked as sensitive, so its `Debug` hides it.
    bearer: HeaderValue,
    retry_for: Duration,
    /// Called once for a request that will be repeated, with why and with
    /// how long it is repeated at most.
    pub(crate) on_repeat: Option<fn(&Error, Duration)>,
    max_answer: u64,
    allow_classical_tls: bool,
}

/// A request: a `GET`, or a `POST` when it has a body.
#[derive(Default)]
pub(crate) struct Request<'a> {
    pub(crate) path: &'a str,
    pub(crate) query: &'a [(&'a str, &'a str)],
    pub(crate) headers: &'a [(HeaderName, &'a str)],
    pub(crate) body: Option<&'a [u8]>,
}

/// An answer with a status that was expected.
#[derive(Debug)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    headers: HeaderMap,
    pub(crate) body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: HeaderName) -> &str {
        self.headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
    }

    pub(crate) fn content_type(&self) -> &str {
        self.header(CONTENT_TYPE)
    }

    pub(crate) fn location(&self) -> &str {
        self.header(LOCATION)
    }

    /// The version in `ETag`: 32 hexadecimal digits in quotes.
    pub(crate) fn version(&self) -> Result<String, Error> {
        self.header(ETAG)
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .filter(|version| is_version(version))
            .map(str::to_owned)
            .ok_or_else(|| Error::Protocol("it names no version".to_owned()))
    }

    /// The seconds of `Retry-After`. Its other form, a date, is passed over.
    fn retry_after(&self) -> Option<Duration> {
        let seconds = self.header(RETRY_AFTER).trim().parse().ok()?;
        Some(Duration::from_secs(seconds))
    }
}

/// Whether `text` is a version id: 32 lower-case hexadecimal digits.
pub(crate) fn is_version(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Why one exchange has no whole answer.
enum Failure {
    /// The request may have better luck the next time.
    Lost(String),
    /// It never will.
    Final(Error),
}

impl Http {
    pub(crate) fn new(url: &str, key: &Key, options: &Options) -> Result<Http, Error> {
        let base = base(url)?;
        let bearer = Zeroizing::new(format!("Bearer {}", key.expose()));
        let mut bearer = HeaderValue::from_str(&bearer)
            .map_err(|_| Error::Settings("the key cannot be sent in a header".to_owned()))?;
        bearer.set_sensitive(true);
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::new_with_certs(&roots(options.ca.as_deref())?))
            .unversioned_rustls_crypto_provider(
                options.tls_profile.provider(options.allow_classical_tls),
            )
            .build();
        let agent = Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            // A redirect is an answer like any other, and never followed:
            // the key goes to no other host.
            .max_redirects(0)
            .max_redirects_will_error(false)
            // Otherwise the library reads HTTPS_PROXY and its like.
            .proxy(None)
            .max_response_header_size(MAX_HEAD)
            .timeout_connect(Some(options.connect_timeout.max(Duration::from_millis(1))))
            .timeout_global(Some(options.timeout.max(Duration::from_millis(1))))
            .user_agent(concat!("vcon-client/", env!("CARGO_PKG_VERSION")))
            .tls_config(tls)
            .build()
            .new_agent();
        Ok(Http {
            agent,
            base,
            bearer,
            retry_for: options.retry_for,
            on_repeat: None,
            max_answer: options.max_answer,
            allow_classical_tls: options.allow_classical_tls,
        })
    }

    pub(crate) fn base(&self) -> &str {
        &self.base
    }

    /// Sends `request`, again while the server is busy or does not answer,
    /// and gives an answer whose status is in `expected`.
    pub(crate) fn send(&self, request: &Request<'_>, expected: &[u16]) -> Result<Answer, Error> {
        let mut failed: Option<Instant> = None;
        let mut pause = FIRST_PAUSE;
        loop {
            let (error, asked) = match self.once(request, expected) {
                Ok(answer) if expected.contains(&answer.status) => return Ok(answer),
                Ok(answer) if matches!(answer.status, 408 | 429 | 502..=504) => {
                    let retry_after = answer.retry_after();
                    let error = Error::Busy {
                        status: answer.status,
                        problem: Problem::read(answer.status, &answer.body),
                        retry_after,
                    };
                    (error, retry_after)
                }
                Ok(answer) => return Err(refusal(&answer)),
                Err(Failure::Final(error)) => return Err(error),
                Err(Failure::Lost(why)) => (Error::NoAnswer(why), None),
            };
            let first = failed.is_none();
            // How long it has failed, which no setting can overflow.
            let since = failed.get_or_insert_with(Instant::now).elapsed();
            let left = self.retry_for.saturating_sub(since);
            // What the server asks for is kept or not tried at all; the
            // client's own pause is cut to what is left, for a last try.
            let wait = asked.map_or(pause.min(left), |asked| asked.max(FIRST_PAUSE));
            if left.is_zero() || wait > left {
                return Err(error);
            }
            if first && let Some(tell) = self.on_repeat {
                tell(&error, self.retry_for);
            }
            std::thread::sleep(wait);
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }

    fn once(&self, request: &Request<'_>, expected: &[u16]) -> Result<Answer, Failure> {
        let url = format!("{}{}", self.base, request.path);
        let query = request.query.iter().copied();
        let headers = || {
            request
                .headers
                .iter()
                .map(|(name, value)| (name.clone(), *value))
        };
        let sent = match request.body {
            Some(body) => {
                let mut post = self.agent.post(&url).query_pairs(query);
                for (name, value) in headers() {
                    post = post.header(name, value);
                }
                if body.len() > ASK_FIRST {
                    post = post.header(EXPECT, "100-continue");
                }
                post.header(AUTHORIZATION, self.bearer.clone()).send(body)
            }
            None => {
                let mut get = self.agent.get(&url).query_pairs(query);
                for (name, value) in headers() {
                    get = get.header(name, value);
                }
                get.header(AUTHORIZATION, self.bearer.clone()).call()
            }
        };
        let (parts, mut body) = sent
            .map_err(|error| failure(error, self.allow_classical_tls))?
            .into_parts();
        let status = parts.status.as_u16();
        let wanted = expected.contains(&status);
        let limit = if wanted { self.max_answer } else { MAX_REFUSAL };
        let mut bytes = Vec::new();
        body.as_reader()
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| Failure::Lost(error.to_string()))?;
        if wanted && bytes.len() as u64 > limit {
            return Err(Failure::Final(Error::TooLong { limit }));
        }
        Ok(Answer {
            status,
            headers: parts.headers,
            body: bytes,
        })
    }
}

/// The error for an answer that is neither expected nor "come back later".
fn refusal(answer: &Answer) -> Error {
    let status = answer.status;
    match Problem::read(status, &answer.body) {
        Some(problem) if status >= 400 => Error::Refused(problem),
        _ if (300..400).contains(&status) => Error::Protocol(format!(
            "it leads to another address (status {status}), which is not followed"
        )),
        _ => Error::Protocol(format!("status {status} with no problem document")),
    }
}

fn failure(error: ureq::Error, allow_classical: bool) -> Failure {
    let tls = match &error {
        ureq::Error::Rustls(tls) => Some(tls),
        ureq::Error::Io(io) => io.get_ref().and_then(|inner| inner.downcast_ref()),
        _ => None,
    };
    if let Some(tls) = tls {
        return Failure::Final(Error::Untrusted(crate::tls::describe(tls, allow_classical)));
    }
    match error {
        ureq::Error::Io(_)
        | ureq::Error::Timeout(_)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed => Failure::Lost(error.to_string()),
        _ => Failure::Final(Error::Protocol(error.to_string())),
    }
}

/// The server's address without a slash at its end, so a path can follow.
/// Nothing is resolved or sent. Whoever has a key still to read asks this
/// first, so that no wrong address costs a look at the key. A refusal names
/// the host alone: the rest of what was given may hold a secret.
pub(crate) fn base(url: &str) -> Result<String, Error> {
    let refused = |why: &str| Error::Settings(format!("url: {why}"));
    let not_https = "the address is not an https:// URL; give https://host:port";
    let uri: Uri = url.parse().map_err(|_| refused(not_https))?;
    let host = uri.authority().ok_or_else(|| refused(not_https))?;
    if host.as_str().contains('@') {
        return Err(refused(
            "the address holds a user name or a password, which is not repeated here; the key \
             is the only credential, and it comes from its file",
        ));
    }
    match uri.scheme_str() {
        Some("https") => {}
        Some("http") => {
            return Err(refused(&format!(
                "http://{host} is plain HTTP, which is refused on this machine too; give \
                 https://{host}, and when this system does not trust the server's certificate, \
                 the file of its authority with --ca FILE or as ca in the client file"
            )));
        }
        _ => return Err(refused(not_https)),
    }
    if uri.path() != "/" || uri.query().is_some() || url.contains('#') {
        return Err(refused(&format!(
            "the address has more than the server's; give https://{host}"
        )));
    }
    Ok(url.trim_end_matches('/').to_owned())
}

/// The certificate authorities to trust: those in the PEM text, each held
/// to be usable, or those of the system.
fn roots(pem: Option<&[u8]>) -> Result<Vec<Certificate<'static>>, Error> {
    let refused = |why: String| Error::Settings(format!("ca: {why}"));
    let found: Vec<CertificateDer<'static>> = match pem {
        None => rustls_native_certs::load_native_certs().certs,
        Some(pem) => CertificateDer::pem_slice_iter(pem)
            .collect::<Result<_, _>>()
            .map_err(|_| refused("not PEM that can be read".to_owned()))?,
    };
    if found.is_empty() {
        return Err(refused(match pem {
            None => "this system trusts no certificate authority".to_owned(),
            Some(_) => "the file holds no certificate".to_owned(),
        }));
    }
    if pem.is_some() {
        // The library would leave out a damaged one without a word.
        let mut store = RootCertStore::empty();
        for certificate in &found {
            store
                .add(certificate.clone())
                .map_err(|error| refused(format!("a certificate cannot be trusted: {error}")))?;
        }
    }
    Ok(found
        .iter()
        .map(|found| Certificate::from_der(found).to_owned())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_of_a_server_is_taken_without_its_last_slash() {
        for url in [
            "https://vcon.example.com:8443",
            "https://vcon.example.com:8443/",
        ] {
            assert_eq!(
                base(url),
                Ok("https://vcon.example.com:8443".to_owned()),
                "a path can follow"
            );
        }
    }

    #[test]
    fn any_other_address_is_refused() {
        for url in [
            "http://127.0.0.1:8443",
            "vcon.example.com",
            "https://",
            "https://vcon.example.com/mcp",
            "https://vcon.example.com?x=1",
            "https://vcon.example.com/#x",
            "https://me@vcon.example.com",
        ] {
            assert!(
                matches!(base(url), Err(Error::Settings(_))),
                "{url} is refused"
            );
        }
    }

    #[test]
    fn a_ca_file_without_a_usable_certificate_is_refused() {
        let garbage = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
        for text in ["", "no PEM", garbage] {
            assert!(roots(Some(text.as_bytes())).is_err(), "{text:?} is refused");
        }
    }

    #[test]
    fn a_version_is_32_lower_case_hexadecimal_digits() {
        assert!(is_version(&"0f".repeat(16)), "32 digits");
        for text in ["", "0f", &"0F".repeat(16), &"0g".repeat(16)] {
            assert!(!is_version(text), "{text:?} is no version");
        }
    }
}
