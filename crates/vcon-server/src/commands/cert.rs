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
//! The keys are ECDSA on P-256, and the signatures ECDSA with SHA-256.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyIdMethod, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256, PublicKeyData, SerialNumber,
    SignatureAlgorithm, SigningKey,
};
use serde_json::json;
use time::{Duration, OffsetDateTime};
use zeroize::Zeroizing;

use crate::crypto::{self, P256Key};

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

/// What `cert create` is asked to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The DNS names and IP addresses clients reach the server by.
    pub names: Vec<String>,
    /// The directory the three files are written in.
    pub dir: PathBuf,
    /// The days the certificate is good for, from 1 to [`DAYS_MAX`].
    pub days: u16,
}

/// Makes the certificate, its key and the authority, and prints one JSON
/// line: the three files, the names and when the certificate expires.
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
    let made =
        make(&names, now, expires).map_err(|e| format!("the certificate cannot be made: {e}"))?;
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

/// A new key, as the encoder takes one.
struct CertificateKey(P256Key);

impl PublicKeyData for CertificateKey {
    fn der_bytes(&self) -> &[u8] {
        self.0.public()
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ECDSA_P256_SHA256
    }
}

impl SigningKey for CertificateKey {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, rcgen::Error> {
        Ok(self.0.sign(message))
    }
}

/// The private key as PEM: PKCS #8, in lines of 64 characters.
fn private_key_pem(key: &P256Key) -> Zeroizing<String> {
    let der = key.pkcs8();
    let mut pem = Zeroizing::new(String::with_capacity(2 * der.len() + 64));
    pem.push_str("-----BEGIN PRIVATE KEY-----\n");
    for line in der.chunks(48) {
        base64::engine::general_purpose::STANDARD.encode_string(line, &mut pem);
        pem.push('\n');
    }
    pem.push_str("-----END PRIVATE KEY-----\n");
    pem
}

/// What [`make`] gives, each as PEM.
struct Made {
    certificate: String,
    key: Zeroizing<String>,
    authority: String,
}

/// A certificate for `names`, its key, and the authority that signed it,
/// good until `expires`.
fn make(
    names: &[String],
    now: OffsetDateTime,
    expires: OffsetDateTime,
) -> Result<Made, rcgen::Error> {
    let params = |names: &[String], common: &str, key: &P256Key| {
        let mut params = CertificateParams::new(names)?;
        params.distinguished_name = DistinguishedName::new();
        params.distinguished_name.push(DnType::CommonName, common);
        params.not_before = now - CLOCK_SLACK;
        params.not_after = expires;
        // Positive, and 16 of the 20 bytes RFC 5280 allows.
        let mut serial = crypto::random_bytes::<16>();
        serial[0] = serial[0] & 0x7f | 0x40;
        params.serial_number = Some(SerialNumber::from_slice(&serial));
        let id = crypto::sha256(key.public())[..20].to_vec();
        params.key_identifier_method = KeyIdMethod::PreSpecified(id);
        Ok::<_, rcgen::Error>(params)
    };
    let authority_key = CertificateKey(P256Key::generate());
    let mut authority = params(&[], AUTHORITY_NAME, &authority_key.0)?;
    authority.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    authority.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let authority_pem = authority.self_signed(&authority_key)?.pem();

    let common = names
        .iter()
        .find(|name| name.len() <= COMMON_NAME_MAX)
        .map_or("vcon-server", String::as_str);
    let key = CertificateKey(P256Key::generate());
    let mut server = params(names, common, &key.0)?;
    server.is_ca = IsCa::ExplicitNoCa;
    server.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    server.use_authority_key_identifier_extension = true;
    let certificate = server.signed_by(&key, &Issuer::new(authority, authority_key))?;
    Ok(Made {
        certificate: certificate.pem(),
        key: private_key_pem(&key.0),
        authority: authority_pem,
    })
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

    #[test]
    fn a_long_name_is_in_the_certificate_and_not_its_common_name() {
        let long = format!("{}.example.com", "a".repeat(60));
        let now = OffsetDateTime::now_utc();
        assert!(
            make(&[long], now, now + Duration::days(1)).is_ok(),
            "a name longer than a common name may be"
        );
    }
}
