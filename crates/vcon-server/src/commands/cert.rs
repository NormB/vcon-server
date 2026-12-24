// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server cert create`: a certificate and its key for a first try or a
//! private network, in the two files `[tls]` names, and the certificate
//! authority a client trusts (website/content/docs/command-line.md).
//!
//! The authority is made for this one certificate, and its key is dropped
//! once it has signed: it is written nowhere, so nothing can be signed with
//! it again. A self-signed certificate would need one file less, but a
//! client that trusts it as an authority would then take whatever the
//! holder of `key.pem` signs, for any name.
//!
//! It does so twice: once with ECDSA on P-256, and once with ML-DSA-65 (FIPS
//! 204), for the clients that check it. Each file then holds both, the
//! classical one first, because a program that reads one certificate and one
//! key from a file reads the first; the listener gives each client the one it
//! can check (`crate::tls`).

mod x509;

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde_json::json;
use time::{Duration, OffsetDateTime};
use zeroize::Zeroizing;

use self::x509::{Key, Validity};
use crate::crypto::SignatureScheme;

/// The certificate's file in the directory: mode 0644, for it is public.
pub const CERTIFICATE: &str = "cert.pem";

/// The key's file in the directory: mode 0600.
pub const KEY: &str = "key.pem";

/// The certificate authority's file in the directory, the one clients get:
/// mode 0644.
pub const AUTHORITY: &str = "ca.pem";

/// The subject of the certificate authority.
const AUTHORITY_NAME: &str = "vcon-server cert create";

/// The days a certificate is good for unless `--days` says otherwise.
pub const DAYS: u16 = 90;

/// The most days `--days` takes: Apple's systems refuse a server
/// certificate that is good for longer.
pub const DAYS_MAX: u16 = 825;

/// How far before now a certificate starts, for a client whose clock is
/// behind.
const CLOCK_SLACK: Duration = Duration::hours(1);

/// The longest common name X.509 allows (`ub-common-name`).
const COMMON_NAME_MAX: usize = 64;

/// Which certificates `cert create` makes.
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    /// One with ML-DSA-65 and one with ECDSA P-256, in the same files.
    Both,
    /// Post-quantum: ML-DSA-65 (FIPS 204). A client without it cannot
    /// connect.
    #[value(name = "ml-dsa-65")]
    MlDsa65,
    /// Post-quantum: ML-DSA-87, the one tls.profile = "cnsa2" takes.
    #[value(name = "ml-dsa-87")]
    MlDsa87,
    /// Classical: ECDSA with P-256.
    Es256,
}

/// One kind of key.
#[derive(Clone, Copy)]
enum Kind {
    P256,
    MlDsa(SignatureScheme),
}

impl Kind {
    fn key(self) -> Key {
        match self {
            Kind::P256 => Key::p256(),
            Kind::MlDsa(scheme) => Key::ml_dsa(scheme),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::P256 => "ECDSA P-256",
            Kind::MlDsa(scheme) => scheme.name(),
        }
    }

    /// The authority's subject. Those of one run have two names, so that a
    /// client that looks an issuer up by its name finds one.
    fn authority(self) -> String {
        match self {
            Kind::P256 => AUTHORITY_NAME.to_owned(),
            Kind::MlDsa(_) => format!("{AUTHORITY_NAME}, {}", self.name()),
        }
    }
}

impl Algorithm {
    /// The keys of its certificates, the classical one first.
    fn kinds(self) -> &'static [Kind] {
        const P256: Kind = Kind::P256;
        const ML_DSA_65: Kind = Kind::MlDsa(SignatureScheme::MlDsa65);
        match self {
            Algorithm::Both => &[P256, ML_DSA_65],
            Algorithm::MlDsa65 => &[ML_DSA_65],
            Algorithm::MlDsa87 => &[Kind::MlDsa(SignatureScheme::MlDsa87)],
            Algorithm::Es256 => &[P256],
        }
    }
}

/// What `cert create` is asked to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The DNS names and IP addresses clients reach the server by.
    pub names: Vec<String>,
    /// The directory the three files are written in.
    pub dir: PathBuf,
    /// The days the certificate is good for, from 1 to [`DAYS_MAX`].
    pub days: u16,
    /// Which certificates to make.
    pub algorithm: Algorithm,
}

/// Makes the certificates, their keys and the authorities, and prints one
/// JSON line: the three files, the names, the algorithms and when the
/// certificates expire.
///
/// # Errors
///
/// The text of why nothing was made: a name that is neither a DNS name nor
/// an IP address, a file that is there already, or a directory that cannot
/// be written.
pub fn create(request: &Request, now: OffsetDateTime, out: &mut dyn Write) -> Result<(), String> {
    let names = request
        .names
        .iter()
        .map(|name| checked(name))
        .collect::<Result<Vec<_>, _>>()?;
    let expires = now + Duration::days(i64::from(request.days));
    let kinds = request.algorithm.kinds();
    let made = make(&names, kinds, now, expires);
    let files = [
        (KEY, 0o600, made.key.as_bytes()),
        (CERTIFICATE, 0o644, made.certificate.as_bytes()),
        (AUTHORITY, 0o644, made.authority.as_bytes()),
    ];
    for (n, (name, mode, bytes)) in files.iter().enumerate() {
        if let Err(why) = write_new(&request.dir.join(name), *mode, bytes) {
            // The files this run made: each is of no use without the rest,
            // and would stop the next run.
            for (name, ..) in &files[..n] {
                let _ = std::fs::remove_file(request.dir.join(name));
            }
            return Err(why);
        }
    }
    let shown = |name: &str| request.dir.join(name).display().to_string();
    let line = json!({
        "cert": shown(CERTIFICATE),
        "key": shown(KEY),
        "ca": shown(AUTHORITY),
        "names": names,
        "algorithms": kinds.iter().map(|kind| kind.name()).collect::<Vec<_>>(),
        "expires_at": crate::audit::rfc3339(expires),
    });
    writeln!(out, "{line}").map_err(|e| format!("the output cannot be written: {e}"))
}

/// `name` as the certificate holds it: an IP address, or a DNS name in
/// lower case, which may start with `*.`.
fn checked(name: &str) -> Result<String, String> {
    if let Ok(ip) = name.parse::<IpAddr>() {
        return Ok(ip.to_string());
    }
    let lower = name.to_ascii_lowercase();
    if crate::fetch::is_host_pattern(&lower) {
        return Ok(lower);
    }
    Err(format!(
        "--name {name:?} is not a DNS name or an IP address: give the name alone, such as \
         vcon.example.com or 192.0.2.10, with no scheme and no port"
    ))
}

/// `der` added to `out` as PEM, in lines of 64 characters.
fn add_pem(out: &mut String, label: &str, der: &[u8]) {
    // Reserved whole, so that no part of a key is left where it was moved
    // from.
    out.reserve(der.len() * 3 / 2 + 128);
    out.push_str(&format!("-----BEGIN {label}-----\n"));
    for line in der.chunks(48) {
        base64::engine::general_purpose::STANDARD.encode_string(line, out);
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
}

/// What [`make`] gives, each as PEM.
struct Made {
    certificate: String,
    key: Zeroizing<String>,
    authority: String,
}

/// For each of `kinds` a certificate for `names`, its key, and the authority
/// that signed it, good until `expires`.
fn make(names: &[String], kinds: &[Kind], now: OffsetDateTime, expires: OffsetDateTime) -> Made {
    let common = names
        .iter()
        .find(|name| name.len() <= COMMON_NAME_MAX)
        .map_or("vcon-server", String::as_str);
    let validity = Validity {
        from: now - CLOCK_SLACK,
        until: expires,
    };
    let mut made = Made {
        certificate: String::new(),
        // For two keys: they are at most 200 bytes each.
        key: Zeroizing::new(String::with_capacity(1024)),
        authority: String::new(),
    };
    for kind in kinds {
        // The authority's key ends with this turn: it is written nowhere.
        let (by, key) = (kind.key(), kind.key());
        let issuer = kind.authority();
        let authority = x509::authority(&issuer, &by, validity);
        let server = x509::server((common, names), &key, validity, (&issuer, &by));
        add_pem(&mut made.authority, "CERTIFICATE", &authority);
        add_pem(&mut made.certificate, "CERTIFICATE", &server);
        add_pem(&mut made.key, "PRIVATE KEY", &key.pkcs8());
    }
    made
}

/// Writes `bytes` to a new file at `path`, on disk when this returns. A
/// file or a link that is there already is refused and stays as it is.
fn write_new(path: &Path, mode: u32, bytes: &[u8]) -> Result<(), String> {
    let shown = path.display();
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => format!(
                "{shown} is there already and is not overwritten: move it away, or name another \
                 --dir"
            ),
            _ => format!("{shown} cannot be written: {e}"),
        })?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| {
            let _ = std::fs::remove_file(path);
            format!("{shown} cannot be written: {e}")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(dir: &Path, names: &[&str]) -> Request {
        Request {
            names: names.iter().map(|&n| n.to_owned()).collect(),
            dir: dir.to_path_buf(),
            days: DAYS,
            algorithm: Algorithm::Both,
        }
    }

    #[test]
    fn a_name_that_is_no_name_or_address_is_refused_and_nothing_is_made() {
        for name in [
            "",
            "https://vcon.example.com",
            "vcon.example.com:8443",
            "vcon example",
            "a..b",
            "-a.example.com",
        ] {
            let dir = tempfile::tempdir().expect("temp dir");
            let refused = create(
                &request(dir.path(), &["vcon.example.com", name]),
                OffsetDateTime::now_utc(),
                &mut Vec::new(),
            )
            .expect_err("refused");
            assert!(
                refused.starts_with(&format!("--name {name:?} is not a DNS name")),
                "{name:?}: the refusal names it: {refused}"
            );
            let left = std::fs::read_dir(dir.path())
                .expect("the directory")
                .count();
            assert_eq!(left, 0, "{name:?}: nothing was written");
        }
    }
}
