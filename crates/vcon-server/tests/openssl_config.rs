// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The OpenSSL that SQLCipher links reads no configuration of the host and
//! loads no provider from it: what encrypts the catalogs is what the build
//! compiled in.
//!
//! Each check runs a child process whose `OPENSSL_CONF` names a
//! configuration that lists a provider, and whose `OPENSSL_MODULES` names
//! the directory that holds it. The provider is a shared library that
//! makes a file when it is loaded, before OpenSSL looks into it.
//! [`the_planted_provider_is_loaded_without_the_catalog_s_set_up`] shows
//! that the plant works, so its absence elsewhere means something.

use std::path::{Path, PathBuf};
use std::process::Command;

const CHILD_TEST: &str = "child_uses_sqlcipher";
const CHILD_DOES: &str = "VCON_TEST_OPENSSL_CONFIG";
const LOADED: &str = "VCON_TEST_PROVIDER_LOADED";

const PROVIDER: &str = r#"
#include <stdio.h>
#include <stdlib.h>
__attribute__((constructor)) static void loaded(void) {
    const char *path = getenv("VCON_TEST_PROVIDER_LOADED");
    FILE *file = path ? fopen(path, "w") : NULL;
    if (file) fclose(file);
}
"#;

const CONFIG: &str = "openssl_conf = init
[init]
providers = providers
[providers]
default = default_provider
planted = planted_provider
[default_provider]
activate = 1
[planted_provider]
activate = 1
";

/// A directory with the provider and the configuration that lists it.
struct Planted {
    dir: tempfile::TempDir,
}

impl Planted {
    fn new() -> Planted {
        let dir = tempfile::tempdir().expect("a directory");
        let source = dir.path().join("planted.c");
        std::fs::write(&source, PROVIDER).expect("the source");
        std::fs::write(dir.path().join("openssl.cnf"), CONFIG).expect("the configuration");
        let built = Command::new("cc")
            .args(["-shared", "-fPIC", "-o"])
            .arg(dir.path().join("planted.so"))
            .arg(&source)
            .output()
            .expect("the C compiler the build needs too");
        assert!(built.status.success(), "the provider is built: {built:?}");
        Planted { dir }
    }

    fn loaded(&self) -> PathBuf {
        self.dir.path().join("loaded")
    }

    /// Runs `command` with the plant in its environment: whether the
    /// provider was loaded.
    fn is_loaded_by(&self, command: &mut Command) -> bool {
        let out = command
            .env("OPENSSL_CONF", self.dir.path().join("openssl.cnf"))
            .env("OPENSSL_MODULES", self.dir.path())
            .env(LOADED, self.loaded())
            .output()
            .expect("the child runs");
        assert!(out.status.success(), "the child: {out:?}");
        self.loaded().exists()
    }

    /// This test binary again, running [`CHILD_TEST`] alone, which does
    /// `what`.
    fn is_loaded_by_child(&self, what: &str) -> bool {
        self.is_loaded_by(
            Command::new(std::env::current_exe().expect("this test binary"))
                .args([CHILD_TEST, "--exact", "--test-threads=1"])
                .env(CHILD_DOES, what),
        )
    }
}

/// Runs in a child only: uses SQLCipher in the way the variable names.
#[test]
fn child_uses_sqlcipher() {
    let Some(what) = std::env::var_os(CHILD_DOES) else {
        return;
    };
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("catalog.sqlite");
    if what == "bare" {
        let conn = rusqlite::Connection::open(&path).expect("opens");
        conn.pragma_update(None, "key", "test").expect("keyed");
        conn.execute_batch("CREATE TABLE t (x)").expect("a table");
        return;
    }
    if what == "initialize" {
        vcon_server::catalog::initialize().expect("set up");
    }
    let key = vcon_server::envelope::Key::generate().expect("a key");
    vcon_server::catalog::open(&path, &key, "CREATE TABLE t (x);").expect("opens");
}

#[test]
fn the_planted_provider_is_loaded_without_the_catalog_s_set_up() {
    assert!(
        Planted::new().is_loaded_by_child("bare"),
        "a plain SQLCipher connection loads what the configuration lists"
    );
}

#[test]
fn a_catalog_loads_no_provider_of_the_host() {
    for what in ["open", "initialize"] {
        assert!(
            !Planted::new().is_loaded_by_child(what),
            "{what}: the configuration is not read"
        );
    }
}

fn write_config(dir: &Path) -> PathBuf {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let data = dir.join("data");
    std::fs::create_dir(&data).expect("the data directory");
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).expect("its mode");
    let master = dir.join("master.key");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o400)
        .open(&master)
        .expect("the master key");
    std::io::Write::write_all(&mut file, &[7; 32]).expect("its bytes");
    let config = dir.join("vcon-server.toml");
    let text = format!(
        "listen = \"127.0.0.1:0\"\ndata_dir = {data:?}\nmaster_key = {master:?}\n\n[tls]\ncert = {:?}\nkey = {:?}\n",
        dir.join("cert.pem"),
        dir.join("key.pem"),
    );
    std::fs::write(&config, text).expect("the configuration");
    config
}

#[test]
fn the_server_s_commands_load_no_provider_of_the_host() {
    let dir = tempfile::tempdir().expect("a directory");
    let config = write_config(dir.path());
    let mut command = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
    command
        .args(["tenant", "create", "acme", "--config"])
        .arg(&config);
    assert!(
        !Planted::new().is_loaded_by(&mut command),
        "the command opens server.sqlite and a tenant's catalog without it"
    );
}
