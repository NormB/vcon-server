// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The transit secrets engine of OpenBao or HashiCorp Vault as a key
//! [`Backend`]: a key named in the engine, which never leaves it, wraps
//! the registry root and each tenant's key-encryption key. Both services
//! answer the same requests, `POST /v1/<mount>/encrypt/<key>` and
//! `/decrypt/<key>`; the kind is recorded in each blob.
//!
//! Each request binds what it wraps with the engine's `associated_data`
//! (the key must be an AEAD key, such as `aes256-gcm96`): `vcon-server/v1
//! registry` for the root and `vcon-server/v1 tenant <id>` for a tenant's
//! key-encryption key, so a ciphertext moved to another tenant's row does
//! not decrypt. The token is read from its file at each request, so an
//! agent that renews it in the file needs no restart.
//!
//! The key's base64 is built in, and read back from, buffers this module
//! zeroes when it drops them, and an unwrapped key is decoded straight
//! into its locked page. Copies the HTTP client and TLS make on the way
//! (its write buffers, TLS records, the token's header) are freed without
//! being zeroed; the process's locked memory keeps them out of swap.

use std::borrow::Cow;
use std::fmt;
use std::sync::mpsc;
use std::time::Duration;

use serde::Deserialize;
use zeroize::{Zeroize as _, Zeroizing};

use super::blob::{BackendKind, Blob, WrapRef};
use super::{Backend, WrapContext, WrapError};
use crate::config::TransitSettings;
use crate::envelope::{Key, KeyError};
use crate::plain_http;

/// The most bytes of an answer read: the engine's answers to these
/// requests are a few hundred bytes.
const ANSWER_LIMIT: usize = 64 * 1024;

/// The most characters of the engine's own error text kept in an error.
const ERROR_TEXT_LIMIT: usize = 200;

/// The start of every ciphertext the engine returns.
const CIPHERTEXT_PREFIX: &str = "vault:v";

/// A transit key: the client that reaches it, and the runtime its
/// requests run on, apart from the caller's.
pub struct Transit {
    kind: BackendKind,
    reference: WrapRef,
    address: String,
    encrypt: reqwest::Url,
    decrypt: reqwest::Url,
    token_file: std::path::PathBuf,
    token_key: String,
    client: reqwest::Client,
    runtime: Option<tokio::runtime::Runtime>,
}

impl fmt::Debug for Transit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transit")
            .field("reference", &format_args!("{}", self.reference))
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl Drop for Transit {
    fn drop(&mut self) {
        // A runtime dropped inside another runtime's task panics; this way
        // it never waits for its threads.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Transit {
    /// The client of the transit key `settings` names, whose TLS keeps to
    /// `profile`. Nothing is asked of the service here, and the token file
    /// is not read: each request reads it.
    ///
    /// # Errors
    ///
    /// The text of why the client cannot be made: the CA file cannot be
    /// read or holds no certificate, the profile cannot set TLS up, the
    /// system's certificate authorities cannot be read, or the runtime
    /// cannot start.
    pub fn new(
        settings: &TransitSettings,
        profile: crate::tls::Profile,
    ) -> Result<Transit, String> {
        use rustls_platform_verifier::BuilderVerifierExt as _;
        let table = settings.table();
        let reference = WrapRef::new(
            settings.kind,
            format!("{}/{}", settings.mount, settings.key),
        )
        .map_err(|e| format!("{table}: the key cannot be named: {e}"))?;
        let base =
            reqwest::Url::parse(&settings.address).map_err(|e| format!("{table}.address: {e}"))?;
        // An address in the URL is not resolved, so the resolver below never
        // sees it: it is judged here.
        if base.scheme() == "http" && !(settings.allow_http && plain_http::may_reach(&base)) {
            return Err(format!("{table}.address: {}", plain_http::THIS_MACHINE));
        }
        let url = |op: &str| {
            base.join(&format!("v1/{}/{op}/{}", settings.mount, settings.key))
                .map_err(|e| format!("{table}.address: {e}"))
        };
        let (encrypt, decrypt) = (url("encrypt")?, url("decrypt")?);
        let cannot = |e: rustls::Error| format!("{table}: TLS cannot be set up: {e}");
        let builder = profile.client_builder().map_err(cannot)?;
        let mut tls = match &settings.ca_file {
            Some(path) => {
                use rustls::pki_types::CertificateDer;
                use rustls::pki_types::pem::PemObject as _;
                // read_ca has parsed and taken every certificate already.
                let pem = crate::tls::read_ca(path, table)?;
                let mut roots = rustls::RootCertStore::empty();
                let (_, _) = roots.add_parsable_certificates(
                    CertificateDer::pem_slice_iter(&pem).filter_map(Result::ok),
                );
                builder.with_root_certificates(roots).with_no_client_auth()
            }
            None => builder
                .with_platform_verifier()
                .map_err(cannot)?
                .with_no_client_auth(),
        };
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        crate::tls::unapproved::watch(&mut tls);
        let mut client = reqwest::Client::builder().tls_backend_preconfigured(tls);
        client = if base.scheme() == "http" {
            client.dns_resolver(std::sync::Arc::new(plain_http::LoopbackOnly))
        } else {
            client.https_only(true)
        };
        let client = client
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(settings.timeout)
            .connect_timeout(settings.timeout)
            .build()
            .map_err(|e| format!("{table}: the HTTP client cannot be made: {e}"))?;
        let runtime = crate::runtime::build(crate::runtime::KEY_BACKEND_CLIENT, "vcon-key-backend")
            .map_err(|e| format!("{table}: the runtime cannot start: {e}"))?;
        Ok(Transit {
            kind: settings.kind,
            reference,
            address: settings.address.clone(),
            encrypt,
            decrypt,
            token_file: settings.token_file.clone(),
            token_key: format!("{table}.token_file"),
            client,
            runtime: Some(runtime),
        })
    }

    /// The text that starts each error: the backend and its address.
    fn at(&self) -> String {
        format!("{} at {}", self.kind, self.address)
    }

    /// The token, read from its file under the secret-file rule: one line,
    /// its line ending left out.
    fn token(&self) -> Result<reqwest::header::HeaderValue, WrapError> {
        let bytes = crate::secret_file::read(&self.token_file, &self.token_key)
            .map_err(WrapError::Refused)?;
        let refused = |why: &str| {
            WrapError::Refused(format!(
                "{} {}: {why}",
                self.token_key,
                self.token_file.display()
            ))
        };
        let text = std::str::from_utf8(&bytes).map_err(|_| refused("the file is not UTF-8"))?;
        let line = crate::secret_file::secret_line(text).map_err(refused)?;
        let mut value = reqwest::header::HeaderValue::from_str(&line)
            .map_err(|_| refused("the token holds a character a header cannot"))?;
        value.set_sensitive(true);
        Ok(value)
    }

    /// Sends `body` to `url` and gives the answer's status and bytes.
    fn call(
        &self,
        url: &reqwest::Url,
        body: Zeroizing<Vec<u8>>,
    ) -> Result<(reqwest::StatusCode, Zeroizing<Vec<u8>>), WrapError> {
        let token = self.token()?;
        let request = self
            .client
            .post(url.clone())
            .header("X-Vault-Token", token)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(reqwest::Body::from(bytes::Bytes::from_owner(Owned(body))));
        let at = self.at();
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| WrapError::Unavailable(format!("{at}: the client is stopped")))?;
        let (tx, rx) = mpsc::sync_channel(1);
        runtime.spawn(async move {
            // The receiver waits below, so a send fails only if this call
            // was abandoned, which leaves nothing to report.
            let _ = tx.send(answer(request).await);
        });
        rx.recv()
            .map_err(|_| WrapError::Unavailable(format!("{at}: the request was dropped")))?
            .map_err(|e| WrapError::Unavailable(format!("{at}: {e}")))
    }

    /// The error an answer other than 200 is.
    fn refusal(&self, status: reqwest::StatusCode, body: &[u8], decrypting: bool) -> WrapError {
        let said = service_text(body);
        let detail = format!("{}: HTTP {}: {said}", self.at(), status.as_u16());
        if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return WrapError::Unavailable(detail);
        }
        if decrypting && status == reqwest::StatusCode::BAD_REQUEST && is_damage(&said) {
            return WrapError::Damaged;
        }
        WrapError::Refused(detail)
    }
}

/// A body the client sends, zeroed when the client drops it.
struct Owned(Zeroizing<Vec<u8>>);

impl AsRef<[u8]> for Owned {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// Sends `request` and reads its answer, at most [`ANSWER_LIMIT`] bytes,
/// into a buffer zeroed when dropped; each chunk the client gave is
/// zeroed once copied, when the client holds no other copy of it.
async fn answer(
    request: reqwest::RequestBuilder,
) -> Result<(reqwest::StatusCode, Zeroizing<Vec<u8>>), String> {
    let mut answer = request.send().await.map_err(|e| {
        crate::plain_http::refusal(&e)
            .map(ToString::to_string)
            .unwrap_or_else(|| e.without_url().to_string())
    })?;
    let status = answer.status();
    let mut body = Zeroizing::new(Vec::with_capacity(1024));
    while let Some(chunk) = answer
        .chunk()
        .await
        .map_err(|e| e.without_url().to_string())?
    {
        if body.len() + chunk.len() > ANSWER_LIMIT {
            return Err(format!("the answer is longer than {ANSWER_LIMIT} bytes"));
        }
        body.extend_from_slice(&chunk);
        if let Ok(mut chunk) = chunk.try_into_mut() {
            chunk.zeroize();
        }
    }
    Ok((status, body))
}

/// The engine's own error text in `body` (its `errors`, joined by "; "),
/// with each run of spaces and characters that are not printable ASCII
/// made one space, cut to [`ERROR_TEXT_LIMIT`] characters; "no error
/// text" when there is none.
fn service_text(body: &[u8]) -> String {
    #[derive(Deserialize)]
    struct Errors {
        #[serde(default)]
        errors: Vec<String>,
    }
    let joined = serde_json::from_slice::<Errors>(body)
        .map(|e| e.errors.join("; "))
        .unwrap_or_default();
    // Each run of other characters (a line break, a tab, a byte that is
    // not ASCII) becomes one space.
    let printable: String = joined
        .chars()
        .map(|c| if c.is_ascii_graphic() { c } else { ' ' })
        .collect();
    let text: String = printable
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(ERROR_TEXT_LIMIT)
        .collect();
    if text.is_empty() {
        "no error text".to_owned()
    } else {
        text
    }
}

/// Whether the engine's error says the ciphertext did not decrypt: it was
/// changed, made for another context, or is not one of its ciphertexts.
fn is_damage(said: &str) -> bool {
    said.contains("message authentication failed") || said.starts_with("invalid ciphertext")
}

/// What the engine binds a wrapped key to.
fn associated_data(ctx: WrapContext) -> String {
    match ctx {
        WrapContext::Registry => "vcon-server/v1 registry".to_owned(),
        WrapContext::Tenant(tenant) => format!("vcon-server/v1 tenant {tenant}"),
    }
}

/// The JSON body `{"<field>":"<value>","associated_data":"<base64>"}`, in a
/// buffer zeroed when dropped and made at its final size.
fn body(field: &str, value: &str, ctx: WrapContext) -> Zeroizing<Vec<u8>> {
    use base64::Engine as _;
    let aad = base64::engine::general_purpose::STANDARD.encode(associated_data(ctx));
    let parts: [&str; 7] = [
        "{\"",
        field,
        "\":\"",
        value,
        "\",\"associated_data\":\"",
        &aad,
        "\"}",
    ];
    let mut out = Zeroizing::new(Vec::with_capacity(parts.iter().map(|p| p.len()).sum()));
    for part in parts {
        out.extend_from_slice(part.as_bytes());
    }
    out
}

/// The `data` of an answer to encrypt or decrypt.
#[derive(Deserialize)]
struct Answer<'a> {
    #[serde(borrow)]
    data: Option<Data<'a>>,
}

#[derive(Deserialize)]
struct Data<'a> {
    #[serde(borrow, default)]
    ciphertext: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    plaintext: Option<Cow<'a, str>>,
}

/// The version of the engine's key that made `ciphertext`, which the engine
/// writes in clear at its start (`vault:v1:`, of OpenBao too); None for the
/// ciphertext of another backend.
pub(crate) fn key_version(ciphertext: &[u8]) -> Option<u64> {
    std::str::from_utf8(ciphertext)
        .ok()?
        .strip_prefix("vault:v")?
        .split_once(':')?
        .0
        .parse()
        .ok()
}

impl Backend for Transit {
    fn reference(&self) -> WrapRef {
        self.reference.clone()
    }

    fn wrap(&self, ctx: WrapContext, key: &Key) -> Result<Vec<u8>, WrapError> {
        let (status, answer) =
            self.call(&self.encrypt, body("plaintext", &key.to_base64(), ctx))?;
        if status != reqwest::StatusCode::OK {
            return Err(self.refusal(status, &answer, false));
        }
        let ciphertext = serde_json::from_slice::<Answer<'_>>(&answer)
            .ok()
            .and_then(|a| a.data)
            .and_then(|d| d.ciphertext)
            .filter(|c| c.starts_with(CIPHERTEXT_PREFIX))
            .ok_or_else(|| {
                WrapError::Unavailable(format!("{}: the answer holds no ciphertext", self.at()))
            })?;
        Ok(ciphertext.as_bytes().to_vec())
    }

    fn unwrap(&self, ctx: WrapContext, blob: &Blob) -> Result<Key, WrapError> {
        // Only a ciphertext of the engine's is sent to it.
        let ciphertext = std::str::from_utf8(blob.ciphertext())
            .ok()
            .filter(|c| c.starts_with(CIPHERTEXT_PREFIX) && !c.contains(['"', '\\']))
            .ok_or(WrapError::Damaged)?;
        let (status, answer) = self.call(&self.decrypt, body("ciphertext", ciphertext, ctx))?;
        if status != reqwest::StatusCode::OK {
            return Err(self.refusal(status, &answer, true));
        }
        let plaintext = serde_json::from_slice::<Answer<'_>>(&answer)
            .ok()
            .and_then(|a| a.data)
            .and_then(|d| d.plaintext)
            .ok_or_else(|| {
                WrapError::Unavailable(format!("{}: the answer holds no plaintext", self.at()))
            })?;
        let key = Key::from_base64(plaintext.as_bytes());
        // An escaped answer was copied out of the buffer: zero the copy.
        if let Cow::Owned(mut copy) = plaintext {
            copy.zeroize();
        }
        key.map_err(|e| match e {
            KeyError::Memory(e) => WrapError::Memory(e),
            _ => WrapError::Damaged,
        })
    }
}

#[cfg(test)]
mod tests;

/// Against real OpenBao and Vault dev servers, whose addresses and root
/// tokens come from `VCON_TEST_OPENBAO_ADDR`, `VCON_TEST_OPENBAO_TOKEN`,
/// `VCON_TEST_VAULT_ADDR` and `VCON_TEST_VAULT_TOKEN`. Built only with the
/// `backend-tests` feature; without the addresses every test fails, so a
/// run that cannot reach the services never passes by skipping.
#[cfg(all(test, feature = "backend-tests"))]
pub(crate) mod live;

/// How long a request to the engine may take unless configured.
pub const TIMEOUT_DEFAULT: Duration = Duration::from_secs(10);
