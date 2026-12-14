// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Writes a vCon signed with RS256 and encrypted with RSA-OAEP and
//! A256CBC-HS512, for scripts/jose_interop.py to open with jwcrypto, a JOSE
//! library this crate does not use.
//!
//! Usage: `jose_interop <directory>`. The directory holds the keys the
//! script made, in DER: `signer.pk8` (PKCS #8), `signer.cer` (its
//! certificate), and `alice.spki` and `bob.spki` (the two recipients'
//! public keys). The example writes into it `vcon.json`, the unsigned
//! vCon as signed; `signed.json` and `signed-gzip.json`, the JWS with a
//! plain and a gzipped payload; and `encrypted.json` and
//! `encrypted-gzip.json`, the JWE of `signed.json` for both recipients,
//! with a plain and a gzipped plaintext.

use std::path::Path;
use std::process::ExitCode;
use std::{env, fs};

use vcon::read::Limits;
use vcon::write::{
    A256CbcHs512, Chain, Compression, Date, Party, Rs256, RsaOaep, Vcon, encrypt, sign, uuid_v8,
};

fn main() -> ExitCode {
    let Some(dir) = env::args_os().nth(1) else {
        eprintln!("usage: jose_interop <directory>");
        return ExitCode::from(2);
    };
    match write_all(Path::new(&dir)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("jose_interop: {e}");
            ExitCode::FAILURE
        }
    }
}

fn write_all(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let read = |name: &str| fs::read(dir.join(name));
    let signer = Rs256::from_pkcs8(&read("signer.pk8")?, Chain::X5c(vec![read("signer.cer")?]))?;
    let alice = RsaOaep::from_spki(&read("alice.spki")?)?;
    let bob = RsaOaep::from_spki(&read("bob.spki")?)?;

    let mut v = Vcon::new(
        uuid_v8(1_793_059_200_000, 0x0a1, "vcon.example.com"),
        "2026-10-27T00:00:00Z".parse()?,
    );
    v.set_subject("A call to check the JOSE algorithms");
    v.add_party(Party::new().tel("+15555550100").name("Alice"));
    v.add_party(Party::new().mailto("bob@example.com").name("Bob"));
    let signed_at: Date = "2026-10-27T01:00:00Z".parse()?;

    let signed = sign(&v, signed_at.clone(), Compression::None, &[&signer])?;
    let signed_gzip = sign(&v, signed_at.clone(), Compression::Gzip, &[&signer])?;
    v.set_updated_at(signed_at);
    let limits = Limits::new(1 << 24);
    let content = A256CbcHs512::new();
    let recipients: [&dyn vcon::write::KeyEncrypter; 2] = [&alice, &bob];
    let encrypted = encrypt(&signed, Compression::None, &content, &recipients, limits)?;
    let encrypted_gzip = encrypt(&signed, Compression::Gzip, &content, &recipients, limits)?;

    fs::write(dir.join("vcon.json"), v.to_json()?)?;
    fs::write(dir.join("signed.json"), &signed)?;
    fs::write(dir.join("signed-gzip.json"), signed_gzip)?;
    fs::write(dir.join("encrypted.json"), encrypted)?;
    fs::write(dir.join("encrypted-gzip.json"), encrypted_gzip)?;
    Ok(())
}
