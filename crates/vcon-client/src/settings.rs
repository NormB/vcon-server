// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Where the server is and whom to trust: the client file, and the options
//! of a connection.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::{Error, Profile};

/// The client file that `vcon-server tui` reads, too: TOML with `url`,
/// `key_file`, and optionally `ca`, `tls_profile` and `allow_classical_tls`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClientFile {
    /// The server, as `https://host:port`.
    pub url: String,
    /// A file that holds the API key and nothing else.
    pub key_file: PathBuf,
    /// The PEM file of the only authorities to trust for the server; those
    /// of the system when absent.
    pub ca: Option<PathBuf>,
    /// The algorithms a connection may use.
    pub tls_profile: Profile,
    /// Whether a server without a post-quantum key exchange will do: yes
    /// when absent.
    pub allow_classical_tls: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    url: String,
    key_file: PathBuf,
    ca: Option<PathBuf>,
    tls_profile: Option<String>,
    allow_classical_tls: Option<bool>,
}

impl ClientFile {
    /// Reads the file at `path`. The key file it names is not opened.
    ///
    /// # Errors
    ///
    /// [`Error::Settings`] when it cannot be read or is no client file.
    pub fn read(path: &Path) -> Result<ClientFile, Error> {
        let named = |why: String| Error::Settings(format!("{}: {why}", path.display()));
        let text = std::fs::read_to_string(path).map_err(|error| named(error.to_string()))?;
        ClientFile::parse(&text).map_err(|error| named(error.to_string()))
    }

    /// Reads the text of a client file.
    ///
    /// # Errors
    ///
    /// [`Error::Settings`] when it is not TOML, lacks a member, or has one
    /// that a client file does not take.
    pub fn parse(text: &str) -> Result<ClientFile, Error> {
        let raw: Raw =
            toml::from_str(text).map_err(|error| Error::Settings(error.message().to_owned()))?;
        Ok(ClientFile {
            url: raw.url,
            key_file: raw.key_file,
            ca: raw.ca,
            tls_profile: raw
                .tls_profile
                .as_deref()
                .map_or(Ok(Profile::default()), Profile::parse)?,
            allow_classical_tls: raw.allow_classical_tls.unwrap_or(true),
        })
    }
}

/// How to connect, and how long to try. Start from `Options::default()`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Options {
    /// The PEM text of the only certificate authorities to trust; those of
    /// the system when `None`.
    pub ca: Option<Vec<u8>>,
    /// The algorithms a connection may use.
    pub tls_profile: Profile,
    /// Whether a server without a post-quantum key exchange will do: true.
    /// False leaves TLS 1.3 with X25519MLKEM768 or SecP256r1MLKEM768
    /// (ML-KEM, FIPS 203), with no fallback; [`Profile::Cnsa2`] has no
    /// classical key exchange whatever this says.
    pub allow_classical_tls: bool,
    /// The longest time for a connection, TLS included: 10 seconds.
    pub connect_timeout: Duration,
    /// The longest time for one request and its answer: 60 seconds.
    pub timeout: Duration,
    /// How long one request is repeated while the server is busy or does
    /// not answer: 60 seconds. Zero repeats nothing.
    pub retry_for: Duration,
    /// The longest answer that is read, in bytes: 64 MiB.
    pub max_answer: u64,
    /// The most bytes a gzipped vCon on this side may inflate to when its
    /// uuid is read: 64 MiB, as the server has it by default.
    pub max_inflated: u64,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            ca: None,
            tls_profile: Profile::default(),
            allow_classical_tls: true,
            connect_timeout: Duration::from_secs(10),
            timeout: Duration::from_secs(60),
            retry_for: Duration::from_secs(60),
            max_answer: 64 << 20,
            max_inflated: 64 << 20,
        }
    }
}

impl Options {
    /// The defaults, with the authorities and the profile of `file`.
    ///
    /// # Errors
    ///
    /// [`Error::Settings`] when the file of the authorities cannot be read.
    pub fn from_file(file: &ClientFile) -> Result<Options, Error> {
        Ok(Options {
            ca: file.ca.as_deref().map(read_ca).transpose()?,
            tls_profile: file.tls_profile,
            allow_classical_tls: file.allow_classical_tls,
            ..Options::default()
        })
    }
}

/// The bytes of a file of certificate authorities, for [`Options::ca`].
///
/// # Errors
///
/// [`Error::Settings`], which names the file.
pub fn read_ca(path: &Path) -> Result<Vec<u8>, Error> {
    std::fs::read(path).map_err(|error| Error::Settings(format!("ca {}: {error}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_file_is_read() {
        let file = ClientFile::parse(
            "url = \"https://vcon.example.com:8443\"\nkey_file = \"/k\"\nca = \"/ca.pem\"\n\
             tls_profile = \"cnsa2\"\nallow_classical_tls = false\n",
        );
        assert_eq!(
            file,
            Ok(ClientFile {
                url: "https://vcon.example.com:8443".to_owned(),
                key_file: "/k".into(),
                ca: Some("/ca.pem".into()),
                tls_profile: Profile::Cnsa2,
                allow_classical_tls: false,
            }),
            "every member is read"
        );
        let short = ClientFile::parse("url = \"u\"\nkey_file = \"k\"\n").expect("reads");
        assert_eq!(
            (short.ca, short.tls_profile, short.allow_classical_tls),
            (None, Profile::Hybrid, true),
            "ca, tls_profile and allow_classical_tls may be left out"
        );
    }

    #[test]
    fn a_file_that_is_no_client_file_is_refused_with_the_member_at_fault() {
        for (text, at_fault) in [
            ("key_file = \"k\"\n", "url"),
            ("url = \"u\"\n", "key_file"),
            ("url = \"u\"\nkey_file = \"k\"\nkey = \"x\"\n", "key"),
            (
                "url = \"u\"\nkey_file = \"k\"\ntls_profile = \"best\"\n",
                "tls_profile",
            ),
        ] {
            let why = ClientFile::parse(text).expect_err("refused").to_string();
            assert!(why.contains(at_fault), "{at_fault} is named: {why}");
        }
    }
}
