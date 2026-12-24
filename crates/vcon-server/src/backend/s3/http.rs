// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The HTTPS client the AWS SDK sends its requests with: reqwest, on the
//! server's TLS profile. The SDK's own client brings a cryptographic
//! library and a list of algorithms with it, and takes neither from us.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use aws_smithy_runtime_api::client::http::{
    HttpClient, HttpConnector, HttpConnectorFuture, HttpConnectorSettings, SharedHttpConnector,
};
use aws_smithy_runtime_api::client::orchestrator::{HttpRequest, HttpResponse};
use aws_smithy_runtime_api::client::result::ConnectorError;
use aws_smithy_runtime_api::client::runtime_components::RuntimeComponents;
use aws_smithy_types::body::SdkBody;
use rustls::ClientConfig;

use crate::tls::Profile;

/// Which authorities a connection trusts.
#[derive(Debug, Clone, Copy)]
pub(super) enum Trust<'a> {
    /// The system's.
    System,
    /// The system's, or none when there are none, for a client that may
    /// send all of its requests over plain HTTP.
    SystemIfAny,
    /// These PEM certificates alone, as with curl's `--cacert`.
    Only(&'a [u8]),
    /// None: plain HTTP to this machine, as `allow_http` lets it
    /// ([`crate::plain_http`]).
    ThisMachine,
}

/// One client for each connect timeout the SDK asks for, which is one for
/// the bucket and one for the metadata service.
type Clients = Mutex<Vec<(Option<Duration>, reqwest::Client)>>;

/// The SDK's HTTP client.
#[derive(Debug)]
pub(super) struct Https {
    tls: ClientConfig,
    proxies: bool,
    this_machine: bool,
    clients: Clients,
}

impl Https {
    /// A client whose connections keep to `profile`. With the system's
    /// authorities it goes through the proxies the environment names
    /// (`HTTPS_PROXY`, `NO_PROXY`), as the SDK's own client does; with
    /// `Trust::Only` it connects directly, and with `Trust::ThisMachine`
    /// directly and to a loopback address alone.
    ///
    /// # Errors
    ///
    /// TLS cannot be set up, or the system's authorities cannot be read.
    pub(super) fn new(profile: Profile, trust: Trust<'_>) -> Result<Self, rustls::Error> {
        use rustls::pki_types::CertificateDer;
        use rustls::pki_types::pem::PemObject as _;
        use rustls_platform_verifier::BuilderVerifierExt as _;

        let builder = || profile.client_builder();
        let none = rustls::RootCertStore::empty;
        let mut tls = match trust {
            Trust::System => builder()?.with_platform_verifier()?,
            Trust::SystemIfAny => match builder()?.with_platform_verifier() {
                Ok(system) => system,
                Err(_) => builder()?.with_root_certificates(none()),
            },
            Trust::Only(pem) => {
                // read_ca has parsed and taken every certificate already.
                let mut roots = none();
                let (_, _) = roots.add_parsable_certificates(
                    CertificateDer::pem_slice_iter(pem).filter_map(Result::ok),
                );
                builder()?.with_root_certificates(roots)
            }
            Trust::ThisMachine => builder()?.with_root_certificates(none()),
        }
        .with_no_client_auth();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        crate::tls::unapproved::watch(&mut tls);
        Ok(Self {
            tls,
            proxies: matches!(trust, Trust::System | Trust::SystemIfAny),
            this_machine: matches!(trust, Trust::ThisMachine),
            clients: Mutex::default(),
        })
    }

    /// The client whose connections must be made within `connect`.
    fn client(&self, connect: Option<Duration>) -> Result<reqwest::Client, reqwest::Error> {
        let mut clients = self.clients.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, client)) = clients.iter().find(|(of, _)| *of == connect) {
            return Ok(client.clone());
        }
        let mut builder = reqwest::Client::builder()
            .tls_backend_preconfigured(self.tls.clone())
            .redirect(reqwest::redirect::Policy::none());
        if !self.proxies {
            builder = builder.no_proxy();
        }
        if self.this_machine {
            builder = builder.dns_resolver(Arc::new(crate::plain_http::LoopbackOnly));
        }
        if let Some(connect) = connect {
            builder = builder.connect_timeout(connect);
        }
        let client = builder.build()?;
        clients.push((connect, client.clone()));
        Ok(client)
    }
}

impl HttpClient for Https {
    fn http_connector(
        &self,
        settings: &HttpConnectorSettings,
        _components: &RuntimeComponents,
    ) -> SharedHttpConnector {
        SharedHttpConnector::new(Connector {
            client: self.client(settings.connect_timeout()).map_err(Arc::new),
            read: settings.read_timeout(),
            this_machine: self.this_machine,
        })
    }
}

/// [`Https`] with the timeouts of one operation.
#[derive(Debug)]
struct Connector {
    client: Result<reqwest::Client, Arc<reqwest::Error>>,
    /// How long the head of an answer may take.
    read: Option<Duration>,
    /// Whether an address of another machine is refused, as a name that
    /// resolves to one is.
    this_machine: bool,
}

impl HttpConnector for Connector {
    fn call(&self, request: HttpRequest) -> HttpConnectorFuture {
        let (client, read, this_machine) = (self.client.clone(), self.read, self.this_machine);
        HttpConnectorFuture::new(async move {
            let client = client.map_err(|e| ConnectorError::other(e.into(), None))?;
            let request = as_sent(request)?;
            if this_machine && !crate::plain_http::may_reach(request.url()) {
                return Err(ConnectorError::user(crate::plain_http::THIS_MACHINE.into()));
            }
            let answer = client.execute(request);
            let answer = match read {
                None => answer.await,
                Some(read) => tokio::time::timeout(read, answer)
                    .await
                    .map_err(|late| ConnectorError::timeout(late.into()))?,
            };
            let answer = axum::http::Response::<reqwest::Body>::from(answer.map_err(failed)?);
            HttpResponse::try_from(answer.map(SdkBody::from_body_1_x))
                .map_err(|e| ConnectorError::other(e.into(), None))
        })
    }
}

/// The SDK's request as reqwest sends it. The SDK has signed the path and
/// the query as they are, so a name that reqwest would write in another way,
/// such as one with `..` between slashes, is refused here and not by the
/// service's word about a wrong signature.
fn as_sent(request: HttpRequest) -> Result<reqwest::Request, ConnectorError> {
    let request = request
        .try_into_http1x()
        .map_err(|e| ConnectorError::user(e.into()))?;
    let signed = request
        .uri()
        .path_and_query()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_default();
    let request = reqwest::Request::try_from(request.map(reqwest::Body::wrap))
        .map_err(|e| ConnectorError::user(e.into()))?;
    let url = request.url();
    let sent = match url.query() {
        None => url.path().to_owned(),
        Some(query) => format!("{}?{query}", url.path()),
    };
    if signed.trim_end_matches('?') != sent.trim_end_matches('?') && !signed.is_empty() {
        return Err(ConnectorError::user(
            format!("the object's name cannot be sent as it is: {signed:?} would be {sent:?}")
                .into(),
        ));
    }
    Ok(request)
}

/// A failed request as the SDK sorts it: what it tries again, and what it
/// does not.
fn failed(error: reqwest::Error) -> ConnectorError {
    if error.is_timeout() {
        ConnectorError::timeout(error.into())
    } else if error.is_builder() {
        ConnectorError::user(error.into())
    } else {
        // A connection refused, reset or closed, and a handshake that failed.
        ConnectorError::io(error.into())
    }
}
