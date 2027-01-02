// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The private keys the server opens a tenant's encrypted vCons with, so
//! that the vCon inside is checked as any stored vCon is (core-05 6.3,
//! 6.3.1): the `[decryption]` table's `key_dir`, a directory holding one
//! file per tenant, named `<tenant id>.pem`, of an RSA private key in
//! PKCS #8 PEM. Each file is a secret file (the rule of `secret_file`): a
//! file other users may read is refused before it is read, and the key is
//! held in memory only, never logged; Debug names the tenants alone.
//!
//! A tenant without a file is as before: its encrypted vCons are stored
//! unread or refused by its setting `encrypted_vcons`. The ciphertext is
//! what is stored, as received; the plaintext is dropped, zeroed, once
//! the vCon inside is checked.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use rustls::pki_types::PrivatePkcs8KeyDer;
use rustls::pki_types::pem::PemObject;
use vcon::decrypt::RsaOaepKey;

use crate::ids::TenantId;

/// The configuration key the files are named by in errors.
const KEY: &str = "decryption.key_dir";

/// Each tenant's decryption key.
#[derive(Clone, Default)]
pub struct Keys(HashMap<TenantId, Arc<RsaOaepKey>>);

impl Keys {
    /// The keys in `dir`, none without one.
    ///
    /// # Errors
    ///
    /// A sentence naming the file, or the directory, that cannot be used:
    /// one not named `<tenant id>.pem`, a secret file refused by its owner
    /// or its mode, or one that holds no RSA private key of 2048 to 8192
    /// bits in PKCS #8 PEM. It names nothing of a key.
    pub fn load(dir: Option<&Path>) -> Result<Keys, String> {
        let Some(dir) = dir else {
            return Ok(Keys::default());
        };
        let entries =
            std::fs::read_dir(dir).map_err(|e| format!("{KEY} {}: {e}", dir.display()))?;
        let mut keys = HashMap::new();
        for entry in entries {
            let path = entry
                .map_err(|e| format!("{KEY} {}: {e}", dir.display()))?
                .path();
            let tenant = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".pem"))
                .and_then(TenantId::parse)
                .ok_or_else(|| {
                    format!(
                        "{KEY} {}: each file is named <tenant id>.pem, the tenant's id in hex",
                        path.display()
                    )
                })?;
            let pem = crate::secret_file::read(&path, KEY)?;
            let der = PrivatePkcs8KeyDer::from_pem_slice(&pem).map_err(|_| {
                format!(
                    "{KEY} {}: the file holds no private key in PKCS #8 PEM",
                    path.display()
                )
            })?;
            let key = RsaOaepKey::from_pkcs8(der.secret_pkcs8_der())
                .map_err(|e| format!("{KEY} {}: {e}", path.display()))?;
            keys.insert(tenant, Arc::new(key));
        }
        Ok(Keys(keys))
    }

    /// The key of `tenant`, if it has one.
    #[must_use]
    pub fn of(&self, tenant: TenantId) -> Option<Arc<RsaOaepKey>> {
        self.0.get(&tenant).cloned()
    }

    /// Keys with one entry, for tests.
    #[cfg(test)]
    pub(crate) fn with(tenant: TenantId, key: RsaOaepKey) -> Keys {
        Keys(HashMap::from([(tenant, Arc::new(key))]))
    }
}

impl fmt::Debug for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut tenants: Vec<String> = self.0.keys().map(ToString::to_string).collect();
        tenants.sort_unstable();
        f.debug_set().entries(tenants).finish()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::unix::fs::PermissionsExt;

    use aws_lc_rs::encoding::AsDer;
    use aws_lc_rs::rsa::{KeySize, PrivateDecryptingKey};

    use super::Keys;
    use crate::ids::TenantId;

    /// A new RSA key of 2048 bits as PKCS #8 PEM.
    pub(crate) fn pem() -> String {
        let key = PrivateDecryptingKey::generate(KeySize::Rsa2048).expect("a key");
        let der = key.as_der().expect("DER");
        let body = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, der.as_ref());
        let lines: Vec<&str> = body
            .as_bytes()
            .chunks(64)
            .map(|c| std::str::from_utf8(c).expect("ASCII"))
            .collect();
        format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            lines.join("\n")
        )
    }

    fn write(dir: &std::path::Path, name: &str, text: &str, mode: u32) {
        let path = dir.join(name);
        std::fs::write(&path, text).expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
    }

    #[test]
    fn a_directory_of_tenant_files_loads_each_and_debug_names_tenants_only() {
        let dir = tempfile::tempdir().expect("temp dir");
        let tenant = TenantId([7; 16]);
        write(dir.path(), &format!("{tenant}.pem"), &pem(), 0o600);
        let keys = Keys::load(Some(dir.path())).expect("loads");
        assert!(keys.of(tenant).is_some(), "the tenant's key");
        assert!(keys.of(TenantId([8; 16])).is_none(), "no other tenant's");
        assert_eq!(
            format!("{keys:?}"),
            format!("{{\"{tenant}\"}}"),
            "the tenant ids, nothing of a key"
        );
        assert!(
            Keys::load(None).expect("none").of(tenant).is_none(),
            "no key_dir, no key"
        );
    }

    #[test]
    fn an_unreadable_key_file_is_refused_without_its_content() {
        use crate::tls::broken_pem::{assert_no_content, unreadable};
        let name = format!("{}.pem", TenantId([7; 16]));
        for (fault, text) in unreadable("PRIVATE KEY") {
            let dir = tempfile::tempdir().expect("temp dir");
            write(dir.path(), &name, &text, 0o600);
            let refused = Keys::load(Some(dir.path())).expect_err(fault);
            assert!(
                refused.contains(&name),
                "{fault}: it names the file: {refused}"
            );
            assert_no_content(&refused, fault);
        }
    }

    #[test]
    fn a_bad_file_stops_the_load_and_names_it() {
        let tenant = TenantId([7; 16]);
        let cases = [
            ("key.pem", pem(), 0o600, "is named <tenant id>.pem"),
            (&*format!("{tenant}.pem"), pem(), 0o644, "other users"),
            (
                &*format!("{tenant}.pem"),
                "not PEM".to_owned(),
                0o600,
                "no private key",
            ),
        ];
        for (name, text, mode, said) in cases {
            let dir = tempfile::tempdir().expect("temp dir");
            write(dir.path(), name, &text, mode);
            let refused = Keys::load(Some(dir.path())).expect_err("refused");
            assert!(refused.contains(said), "{name} {mode:o}: {refused}");
            assert!(
                refused.contains("decryption.key_dir"),
                "names the key: {refused}"
            );
            assert!(
                !refused.contains("PRIVATE KEY-----\nMII"),
                "nothing of the key: {refused}"
            );
        }
    }
}
