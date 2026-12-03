// SPDX-License-Identifier: MIT OR Apache-2.0

//! The one TLS crypto provider: every connection the server makes or accepts
//! that can take a provider is built on [`provider`].
//!
//! It is AWS-LC with the key-exchange groups named here, in this order:
//! X25519MLKEM768 (the hybrid of X25519 and ML-KEM-768), then X25519,
//! secp256r1 and secp384r1. The order is written out rather than taken from
//! rustls's defaults, because those depend on the rustls cargo feature
//! `prefer-post-quantum`: without it the hybrid group moves to last place,
//! and every client would quietly stop preferring it.
//!
//! Who uses it:
//!
//! - the API and operator listeners ([`crate::api::tls_config_named`]);
//! - the PostgreSQL catalog client (`backend::postgres::connect`);
//! - the reqwest clients (the MCP stdio proxy, the TUI, `vcon-scale`),
//!   through the process default that [`install_default`] sets: reqwest 0.13
//!   takes its provider from there.
//!
//! The S3 client cannot take one: the AWS SDK's `CryptoMode::Custom` needs
//! the `aws_sdk_unstable` cfg. It keeps `CryptoMode::AwsLc`, whose provider
//! is rustls's AWS-LC default; a test holds that it prefers the hybrid group.
//!
//! A new TLS client or listener (a KMS backend, an ACME client, a webhook)
//! takes [`provider`] and gets a negotiated-group test of its own.

use std::sync::Arc;

use rustls::NamedGroup;
use rustls::crypto::CryptoProvider;
use rustls::crypto::aws_lc_rs::{self, kx_group};

/// The provider every TLS connection is built on: AWS-LC, with
/// X25519MLKEM768 first and the classical groups after it.
#[must_use]
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        kx_groups: vec![
            kx_group::X25519MLKEM768,
            kx_group::X25519,
            kx_group::SECP256R1,
            kx_group::SECP384R1,
        ],
        ..aws_lc_rs::default_provider()
    })
}

/// Make [`provider`] the process's default, for the clients that take their
/// provider from there (reqwest). Safe to call more than once.
///
/// # Returns
///
/// Whether the process default now lists X25519MLKEM768 first. It is false
/// only when another crate installed a different default first, which a
/// caller reports rather than ignores.
#[must_use]
pub fn install_default() -> bool {
    let groups = Arc::unwrap_or_clone(provider());
    // An error means a default is installed already; the check below says
    // whether it is one that prefers the hybrid group.
    let _ = groups.install_default();
    CryptoProvider::get_default()
        .and_then(|p| p.kx_groups.first().map(|g| g.name()))
        .is_some_and(|g| g == NamedGroup::X25519MLKEM768)
}

/// TLS connections the listeners completed, by the key-exchange group they
/// agreed. A connection from a client on the same provider (sipnab's
/// `--vcon-forward` after 0.5.282, this server's own clients) counts as
/// X25519MLKEM768; a classical count means a client without the hybrid
/// group.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgreedCounts {
    /// X25519MLKEM768.
    pub x25519mlkem768: u64,
    /// X25519.
    pub x25519: u64,
    /// secp256r1.
    pub secp256r1: u64,
    /// secp384r1.
    pub secp384r1: u64,
    /// Any other group, or none reported.
    pub other: u64,
}

/// The counts behind [`agreed_counts`], in [`AgreedCounts`]'s field order.
static AGREED: [std::sync::atomic::AtomicU64; 5] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 5];

/// Count one completed handshake by the group it agreed. One relaxed atomic
/// add per connection, nothing per request. The first connection of each
/// group since the server started is logged at info, so the log shows
/// whether any client agreed on a classical group: at most five lines a run.
pub(crate) fn count_agreed(group: Option<NamedGroup>) {
    let slot = match group {
        Some(NamedGroup::X25519MLKEM768) => 0,
        Some(NamedGroup::X25519) => 1,
        Some(NamedGroup::secp256r1) => 2,
        Some(NamedGroup::secp384r1) => 3,
        _ => 4,
    };
    if AGREED[slot].fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
        let group = group.map_or_else(|| "none".to_owned(), |g| format!("{g:?}"));
        tracing::info!(
            %group,
            "the first TLS connection since the start to agree on this key-exchange group"
        );
    }
}

/// The handshakes counted so far in this process, by group.
#[must_use]
pub fn agreed_counts() -> AgreedCounts {
    let read = |i: usize| AGREED[i].load(std::sync::atomic::Ordering::Relaxed);
    AgreedCounts {
        x25519mlkem768: read(0),
        x25519: read(1),
        secp256r1: read(2),
        secp384r1: read(3),
        other: read(4),
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
