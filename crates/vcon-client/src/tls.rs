// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The TLS profiles: the three of vcon-server, with the same algorithms in the
//! same order. A test below holds them to the server's.

use std::sync::Arc;

use rustls::SignatureScheme;
use rustls::crypto::aws_lc_rs::{self, cipher_suite, kx_group};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};

use crate::Error;

/// Which algorithms a connection may use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Profile {
    /// X25519MLKEM768 first, then the classical groups; TLS 1.3 and 1.2.
    #[default]
    Hybrid,
    /// `Hybrid` without X25519 alone and ChaCha20-Poly1305, the two that no
    /// NIST standard approves.
    Approved,
    /// CNSA 2.0: TLS 1.3, TLS_AES_256_GCM_SHA384, ML-KEM-1024 and ML-DSA-87
    /// only, with no fallback.
    Cnsa2,
}

impl Profile {
    const ALL: [Profile; 3] = [Profile::Hybrid, Profile::Approved, Profile::Cnsa2];

    /// The profile's name, as a client file writes it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Profile::Hybrid => "hybrid",
            Profile::Approved => "approved",
            Profile::Cnsa2 => "cnsa2",
        }
    }

    /// The profile named `text`.
    ///
    /// # Errors
    ///
    /// [`Error::Settings`], which names the profiles there are.
    pub fn parse(text: &str) -> Result<Profile, Error> {
        Profile::ALL
            .into_iter()
            .find(|profile| profile.name() == text)
            .ok_or_else(|| {
                Error::Settings(format!(
                    "tls_profile: {text:?} is not \"hybrid\", \"approved\" or \"cnsa2\""
                ))
            })
    }

    /// The algorithms of the profile, for rustls; without a classical key
    /// exchange unless `allow_classical`. The protocol versions follow from
    /// the cipher suites: `cnsa2` has one, of TLS 1.3.
    pub(crate) fn provider(self, allow_classical: bool) -> Arc<CryptoProvider> {
        let provider = self.with_classical();
        if allow_classical || self == Profile::Cnsa2 {
            return provider;
        }
        let mut provider = Arc::unwrap_or_clone(provider);
        // The groups are for TLS 1.3 only.
        provider
            .cipher_suites
            .retain(|suite| suite.tls13().is_some());
        provider.kx_groups = vec![kx_group::X25519MLKEM768, kx_group::SECP256R1MLKEM768];
        Arc::new(provider)
    }

    /// The profile as it is with a classical key exchange allowed.
    fn with_classical(self) -> Arc<CryptoProvider> {
        match self {
            Profile::Hybrid => Arc::new(CryptoProvider {
                kx_groups: vec![
                    kx_group::X25519MLKEM768,
                    kx_group::X25519,
                    kx_group::SECP256R1,
                    kx_group::SECP384R1,
                ],
                ..aws_lc_rs::default_provider()
            }),
            // Written out, so that one a later AWS-LC adds is not taken
            // before someone has looked for its standard.
            Profile::Approved => Arc::new(CryptoProvider {
                cipher_suites: vec![
                    cipher_suite::TLS13_AES_256_GCM_SHA384,
                    cipher_suite::TLS13_AES_128_GCM_SHA256,
                    cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
                    cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
                    cipher_suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
                    cipher_suite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
                ],
                kx_groups: vec![
                    kx_group::X25519MLKEM768,
                    kx_group::SECP256R1,
                    kx_group::SECP384R1,
                ],
                ..aws_lc_rs::default_provider()
            }),
            Profile::Cnsa2 => Arc::new(CryptoProvider {
                cipher_suites: vec![cipher_suite::TLS13_AES_256_GCM_SHA384],
                kx_groups: vec![kx_group::MLKEM1024],
                signature_verification_algorithms: ml_dsa_87(),
                ..aws_lc_rs::default_provider()
            }),
        }
    }
}

/// Verification of ML-DSA-87 alone; of nothing, so that every signature is
/// refused, if the library has none for it.
fn ml_dsa_87() -> WebPkiSupportedAlgorithms {
    let mapping = aws_lc_rs::default_provider()
        .signature_verification_algorithms
        .mapping;
    match mapping
        .iter()
        .find(|(scheme, _)| *scheme == SignatureScheme::ML_DSA_87)
    {
        Some(entry) => WebPkiSupportedAlgorithms {
            all: entry.1,
            mapping: std::slice::from_ref(entry),
        },
        None => WebPkiSupportedAlgorithms {
            all: &[],
            mapping: &[],
        },
    }
}

/// What a refusal without a classical key exchange adds, in the words of the
/// server.
const NEEDS_ML_KEM: &str = "allow_classical_tls = false (--no-classical-tls) offers only TLS 1.3 \
     and a post-quantum key exchange with ML-KEM (FIPS 203): X25519MLKEM768 or SecP256r1MLKEM768";

/// `error` as a message, with the setting that refused the peer when a
/// classical key exchange is not allowed and that is what the peer lacks.
pub(crate) fn describe(error: &rustls::Error, allow_classical: bool) -> String {
    use rustls::{AlertDescription as Alert, Error as Tls, PeerMisbehaved as Misbehaved};
    let refused = matches!(
        error,
        Tls::PeerIncompatible(_)
            | Tls::PeerMisbehaved(Misbehaved::SelectedUnofferedKxGroup)
            | Tls::AlertReceived(
                Alert::HandshakeFailure | Alert::ProtocolVersion | Alert::InsufficientSecurity
            )
    );
    if refused && !allow_classical {
        format!("{error}: {NEEDS_ML_KEM}")
    } else {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_profile_is_the_servers_profile_of_that_name() {
        let names = vcon_server::tls::Profile::ALL.map(vcon_server::tls::Profile::name);
        assert_eq!(Profile::ALL.map(Profile::name), names, "every profile");
        for profile in Profile::ALL {
            for allow in [true, false] {
                let theirs = vcon_server::tls::Profile::chosen(Some(profile.name()), Some(allow));
                assert_eq!(
                    vcon_server::tls::Profile::of(&profile.provider(allow)),
                    theirs.ok(),
                    "{}, classical {allow}: the same groups, suites and signatures in the same \
                     order",
                    profile.name()
                );
            }
        }
    }

    #[test]
    fn the_hybrid_key_exchange_comes_first() {
        assert_eq!(
            Profile::Hybrid.provider(true).kx_groups[0].name(),
            rustls::NamedGroup::X25519MLKEM768,
            "X25519MLKEM768 is the first group"
        );
    }
}
