// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The transit backend against real OpenBao and Vault dev servers. Each
//! test makes a key of its own in the `transit` mount, which the first
//! test to run enables.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::Transit;
use crate::clock::SystemClock;
use crate::commands::{self, Command, CommandError};
use crate::config::TransitSettings;
use crate::envelope::Key;
use crate::fs::OsFs;
use crate::ids::TenantId;
use crate::key_wrap::blob::{BackendKind, Blob};
use crate::key_wrap::{Backend as _, BackendWrap, KeyWrap, Root, WrapContext, WrapError};
use crate::tenants::{self, MasterStep, RegistryError, Tenants};

/// One of the two services under test.
#[derive(Debug, Clone, Copy)]
enum Service {
    OpenBao,
    Vault,
}

const BOTH: [Service; 2] = [Service::OpenBao, Service::Vault];

impl Service {
    fn kind(self) -> BackendKind {
        match self {
            Service::OpenBao => BackendKind::OpenbaoTransit,
            Service::Vault => BackendKind::VaultTransit,
        }
    }

    fn var(self, what: &str) -> String {
        let name = match self {
            Service::OpenBao => format!("VCON_TEST_OPENBAO_{what}"),
            Service::Vault => format!("VCON_TEST_VAULT_{what}"),
        };
        std::env::var(&name).unwrap_or_else(|_| {
            panic!("{name} is not set: these tests need real OpenBao and Vault dev servers")
        })
    }

    fn address(self) -> String {
        self.var("ADDR")
    }

    fn token(self) -> String {
        self.var("TOKEN")
    }
}

/// Sends `body` to `path` of `service` with its root token, and gives the
/// status.
fn admin(service: Service, path: &str, body: &str) -> u16 {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let url = format!("{}/v1/{path}", service.address());
    runtime.block_on(async {
        reqwest::Client::new()
            .post(url)
            .header("X-Vault-Token", service.token())
            .body(body.to_owned())
            .send()
            .await
            .expect("the service answers")
            .status()
            .as_u16()
    })
}

/// A new key in the `transit` mount of `service`, which is enabled first
/// if it is not: its name.
fn new_key(service: Service) -> String {
    // 400 when the mount is there already.
    let status = admin(service, "sys/mounts/transit", r#"{"type":"transit"}"#);
    assert!(matches!(status, 200 | 204 | 400), "the mount: {status}");
    let name = format!("vcon-{}", uuid::Uuid::new_v4().simple());
    let status = admin(
        service,
        &format!("transit/keys/{name}"),
        r#"{"type":"aes256-gcm96"}"#,
    );
    assert!(matches!(status, 200 | 204), "the key {name}: {status}");
    name
}

/// The settings of `key` at `service`, with the token file in `dir`.
fn settings(service: Service, dir: &Path, key: &str, token: &str) -> TransitSettings {
    let token_file = dir.join(format!("{key}.token"));
    std::fs::write(&token_file, format!("{token}\n")).expect("token file");
    set_mode(&token_file, 0o600);
    TransitSettings {
        kind: service.kind(),
        address: service.address(),
        mount: "transit".to_owned(),
        key: key.to_owned(),
        token_file,
        ca_file: None,
        allow_http: true,
        timeout: Duration::from_secs(10),
    }
}

fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

fn transit(settings: &TransitSettings) -> Transit {
    Transit::new(settings, crate::tls::Profile::default()).expect("a client")
}

const ACME: TenantId = TenantId([1; 16]);
const OTHER: TenantId = TenantId([2; 16]);

#[test]
fn a_root_and_a_tenant_key_round_trip_through_each_service() {
    for service in BOTH {
        let dir = tempfile::tempdir().expect("dir");
        let key = new_key(service);
        let settings = settings(service, dir.path(), &key, &service.token());
        let (wrap, root_blob) = BackendWrap::create(transit(&settings)).expect("a root");
        let tenant_key = Key::generate().expect("a tenant key");
        let wrapped = wrap.wrap(ACME, &tenant_key).expect("wrapped");
        let kek = wrapped.kek.as_ref().expect("a key-encryption key");
        assert_eq!(
            kek.wrap_ref,
            format!("{}:transit/{key}", service.kind()),
            "{service:?}: the reference names the kind, mount and key"
        );
        // Another process: the root from its blob, the key from the row.
        let again = BackendWrap::open(transit(&settings), &root_blob).expect("the root opens");
        assert_eq!(
            again.root().id(),
            wrap.root().id(),
            "{service:?}: the same root"
        );
        let back = again
            .unwrap(ACME, &wrapped.key, Some(kek))
            .expect("the tenant key opens");
        assert_eq!(
            back.id(),
            tenant_key.id(),
            "{service:?}: the same tenant key"
        );
    }
}

#[test]
fn a_key_encryption_key_moved_to_another_tenant_does_not_open() {
    for service in BOTH {
        let dir = tempfile::tempdir().expect("dir");
        let key = new_key(service);
        let settings = settings(service, dir.path(), &key, &service.token());
        let backend = transit(&settings);
        let kek = Key::generate().expect("a key");
        let ciphertext = backend
            .wrap(WrapContext::Tenant(ACME), &kek)
            .expect("wrapped");
        let blob = Blob::new(backend.reference(), ciphertext).expect("a blob");
        assert!(
            matches!(
                backend.unwrap(WrapContext::Tenant(OTHER), &blob),
                Err(WrapError::Damaged)
            ),
            "{service:?}: the service's binding refuses it"
        );
        assert!(
            matches!(
                backend.unwrap(WrapContext::Registry, &blob),
                Err(WrapError::Damaged)
            ),
            "{service:?}: nor does it open as the root"
        );
        assert_eq!(
            backend
                .unwrap(WrapContext::Tenant(ACME), &blob)
                .expect("its own tenant")
                .id(),
            kek.id(),
            "{service:?}: it opens for its tenant"
        );
    }
}

/// An OpenBao dev server with TLS (`-dev-tls`), at
/// `VCON_TEST_OPENBAO_TLS_ADDR`, its CA certificate in the file
/// `VCON_TEST_OPENBAO_TLS_CA` and its root token in
/// `VCON_TEST_OPENBAO_TLS_TOKEN`, with the transit engine at `transit`.
fn tls_var(what: &str) -> String {
    let name = format!("VCON_TEST_OPENBAO_TLS_{what}");
    std::env::var(&name).unwrap_or_else(|_| {
        panic!("{name} is not set: this test needs an OpenBao dev server with TLS")
    })
}

#[test]
fn a_service_over_tls_is_trusted_by_its_ca_file_only() {
    let dir = tempfile::tempdir().expect("dir");
    let token_file = dir.path().join("token");
    std::fs::write(&token_file, format!("{}\n", tls_var("TOKEN"))).expect("token file");
    set_mode(&token_file, 0o600);
    let address = tls_var("ADDR");
    let mut settings = TransitSettings {
        kind: BackendKind::OpenbaoTransit,
        address: address.clone(),
        mount: "transit".to_owned(),
        key: "vcon-tls".to_owned(),
        token_file,
        ca_file: Some(tls_var("CA").into()),
        allow_http: false,
        timeout: Duration::from_secs(10),
    };
    let key = Key::generate().expect("a key");
    // The root token may make the key on first use (an upsert): this test
    // is about TLS, not the policy.
    let ciphertext = transit(&settings)
        .wrap(WrapContext::Registry, &key)
        .expect("wrapped over TLS with the CA file");
    let blob = Blob::new(transit(&settings).reference(), ciphertext).expect("a blob");
    assert_eq!(
        transit(&settings)
            .unwrap(WrapContext::Registry, &blob)
            .expect("unwrapped over TLS")
            .id(),
        key.id(),
        "the same key"
    );
    settings.ca_file = None;
    let error = transit(&settings)
        .unwrap(WrapContext::Registry, &blob)
        .expect_err("the system's authorities do not know the dev CA");
    assert!(
        matches!(&error, WrapError::Unavailable(d) if d.starts_with(&format!("openbao-transit at {address}: "))),
        "{error:?}"
    );
}

#[test]
fn a_token_the_service_does_not_know_is_refused() {
    for service in BOTH {
        let dir = tempfile::tempdir().expect("dir");
        let key = new_key(service);
        let settings = settings(service, dir.path(), &key, "s.not-a-token");
        let error = transit(&settings)
            .wrap(WrapContext::Registry, &Key::generate().expect("a key"))
            .expect_err("refused");
        assert!(
            // OpenBao says "permission denied"; Vault 2.2 says "2 errors
            // occurred: * permission denied * invalid token".
            matches!(&error, WrapError::Refused(d) if d.contains("HTTP 403: ") && d.contains("permission denied")),
            "{service:?}: {error:?}"
        );
    }
}

#[test]
fn a_key_the_engine_does_not_have_is_refused_at_decrypt() {
    for service in BOTH {
        let dir = tempfile::tempdir().expect("dir");
        let key = new_key(service);
        let made = settings(service, dir.path(), &key, &service.token());
        let backend = transit(&made);
        let ciphertext = backend
            .wrap(WrapContext::Registry, &Key::generate().expect("a key"))
            .expect("wrapped");
        let missing = format!("{key}-missing");
        let other = transit(&settings(service, dir.path(), &missing, &service.token()));
        let blob = Blob::new(other.reference(), ciphertext).expect("a blob");
        let error = other
            .unwrap(WrapContext::Registry, &blob)
            .expect_err("refused");
        assert!(
            matches!(&error, WrapError::Refused(d) if d.contains("HTTP 400")),
            "{service:?}: {error:?}"
        );
    }
}

/// A data directory and its configuration: the master key file, and the
/// `[key_wrap.<kind>]` table of a new key at `service`.
struct Deployment {
    dir: tempfile::TempDir,
    config: crate::config::Config,
    key: String,
}

impl Deployment {
    fn new(service: Service) -> Deployment {
        let dir = tempfile::tempdir().expect("dir");
        let data = dir.path().join("data");
        std::fs::create_dir(&data).expect("data dir");
        let master = dir.path().join("master.key");
        std::fs::write(&master, [0x5a; 32]).expect("master key");
        set_mode(&master, 0o600);
        let key = new_key(service);
        let token = dir.path().join("token");
        std::fs::write(&token, format!("{}\n", service.token())).expect("token");
        set_mode(&token, 0o600);
        let kind = service.kind();
        let config = crate::config::parse(&format!(
            "listen = \"127.0.0.1:1\"\ndata_dir = {data:?}\nmaster_key = {master:?}\n\
             [tls]\ncert = \"c\"\nkey = \"k\"\n\
             [key_wrap.{kind}]\naddress = {:?}\nkey = {key:?}\ntoken_file = {token:?}\n\
             allow_http = true\n",
            service.address()
        ))
        .expect("a configuration");
        Deployment { dir, config, key }
    }

    fn run(&self, command: Command) -> Result<Vec<serde_json::Value>, CommandError> {
        let mut out = Vec::new();
        commands::run(&self.config, &command, &mut out)?;
        Ok(String::from_utf8(out)
            .expect("text")
            .lines()
            .map(|l| serde_json::from_str(l).expect("a JSON line"))
            .collect())
    }

    fn create(&self, name: &str) -> String {
        self.run(Command::TenantCreate {
            name: name.to_owned(),
            retention: None,
        })
        .expect("made")[0]["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    }

    /// The configuration with the root in the key backend: backend set,
    /// master_key left out.
    fn on_backend(&mut self, kind: BackendKind) {
        self.config.key_wrap.backend = Some(kind);
        self.config.master_key = None;
    }

    fn data(&self) -> &Path {
        &self.config.data_dir
    }

    fn new_master(&self) -> PathBuf {
        let path = self.dir.path().join("new.key");
        std::fs::write(&path, [0x6b; 32]).expect("new key");
        set_mode(&path, 0o600);
        path
    }
}

fn to(kind: &str) -> Command {
    Command::RekeyMaster {
        new_master: None,
        to_backend: Some(kind.to_owned()),
        acknowledge_backups: false,
    }
}

#[test]
fn rekey_master_moves_the_data_to_each_service_and_back_to_a_file() {
    for service in BOTH {
        let kind = service.kind();
        let mut d = Deployment::new(service);
        let id = d.create("acme");
        let out = d.run(to(kind.name())).expect("moved");
        assert_eq!(out[0]["backend"], kind.name(), "{service:?}: the target");
        assert_eq!(
            out[0]["key"],
            format!("{kind}:transit/{}", d.key),
            "{service:?}: the key"
        );
        assert_eq!(out[0]["moved"], true, "{service:?}: moved");
        assert_eq!(out[0]["tenants"], 1, "{service:?}: one tenant");
        assert!(
            out[0]["next"].as_str().is_some_and(|n| n.contains(&format!(
                "set key_wrap.backend = \"{kind}\" and remove master_key"
            ))),
            "{service:?}: what comes next: {out:?}"
        );
        assert!(
            d.data().join(tenants::ROOT_FILE).exists(),
            "{service:?}: registry.key"
        );
        // The master key file no longer opens it.
        assert!(
            matches!(
                d.run(Command::TenantList),
                Err(CommandError::Open(RegistryError::RootWrapped(Some(k), _))) if k == kind
            ),
            "{service:?}: the master key file is refused"
        );
        // Run again with the old configuration: nothing left.
        assert_eq!(
            d.run(to(kind.name())).expect("again")[0]["moved"],
            false,
            "{service:?}: made before"
        );
        d.on_backend(kind);
        let listed = d
            .run(Command::TenantList)
            .expect("listed under the backend");
        assert_eq!(
            listed[0]["id"],
            id.as_str(),
            "{service:?}: the tenant opens"
        );
        d.create("second");
        // And back to a master key file.
        let new = d.new_master();
        let out = d
            .run(Command::RekeyMaster {
                new_master: Some(new.clone()),
                to_backend: Some("file".to_owned()),
                acknowledge_backups: false,
            })
            .expect("moved back");
        assert_eq!(out[0]["backend"], "file", "{service:?}: to a file");
        assert_eq!(out[0]["tenants"], 2, "{service:?}: both tenants");
        assert!(
            !d.data().join(tenants::ROOT_FILE).exists(),
            "{service:?}: no root file"
        );
        assert_eq!(
            d.run(Command::RekeyMaster {
                new_master: Some(new.clone()),
                to_backend: Some("file".to_owned()),
                acknowledge_backups: false,
            })
            .expect("again")[0]["moved"],
            false,
            "{service:?}: made before"
        );
        d.config.key_wrap.backend = None;
        d.config.master_key = Some(new);
        assert_eq!(
            d.run(Command::TenantList).expect("listed").len(),
            2,
            "{service:?}: both open under the new master key"
        );
    }
}

#[test]
fn a_move_stopped_at_each_step_is_finished_by_running_it_again() {
    let service = Service::OpenBao;
    for stop in [
        MasterStep::Copied,
        MasterStep::Rewrapped,
        MasterStep::Renamed,
    ] {
        let mut d = Deployment::new(service);
        d.create("acme");
        let kind = service.kind();
        let master = crate::envelope::Key::load_master(
            d.config.master_key.as_deref().expect("a master key file"),
        )
        .expect("master");
        let table = d.config.key_wrap.transit(kind).expect("the table").clone();
        let (target, blob) = BackendWrap::create(transit(&table)).expect("a root");
        tenants::rekey_root_stopping(
            d.data(),
            &crate::key_wrap::FileWrap::borrowing(&master),
            &target,
            Some(&blob),
            crate::clock::Clock::now(&SystemClock),
            Some(stop),
        )
        .expect_err("stopped");
        assert!(
            d.data().join("registry.key.next").exists(),
            "{stop:?}: the root waits in registry.key.next"
        );
        let out = d.run(to(kind.name())).expect("finished");
        assert_eq!(
            out[0]["moved"],
            serde_json::json!(stop != MasterStep::Renamed),
            "{stop:?}: {out:?}"
        );
        assert!(
            !d.data().join("registry.key.next").exists(),
            "{stop:?}: put in place"
        );
        d.on_backend(kind);
        assert_eq!(
            d.run(Command::TenantList).expect("listed").len(),
            1,
            "{stop:?}: opens under the root the stopped move made"
        );
    }
}

#[test]
fn a_move_to_a_backend_that_refuses_changes_nothing() {
    let service = Service::OpenBao;
    let mut d = Deployment::new(service);
    d.create("acme");
    let before = std::fs::read(d.data().join("server.sqlite")).expect("read");
    let kind = service.kind();
    let mut table = d.config.key_wrap.openbao_transit.clone().expect("table");
    std::fs::write(&table.token_file, "s.not-a-token\n").expect("bad token");
    table.timeout = Duration::from_secs(5);
    d.config.key_wrap.openbao_transit = Some(table);
    let error = d.run(to(kind.name())).expect_err("refused");
    assert!(
        error.to_string().contains("permission denied"),
        "names what the service said: {error}"
    );
    assert_eq!(
        std::fs::read(d.data().join("server.sqlite")).expect("read"),
        before,
        "server.sqlite unchanged"
    );
    for file in [tenants::ROOT_FILE, "registry.key.next"] {
        assert!(!d.data().join(file).exists(), "no {file}");
    }
}

#[test]
fn a_new_data_directory_on_a_backend_keeps_its_root_there() {
    let service = Service::Vault;
    let mut d = Deployment::new(service);
    d.on_backend(service.kind());
    let id = d.create("acme");
    assert!(
        d.data().join(tenants::ROOT_FILE).exists(),
        "registry.key made"
    );
    assert_eq!(
        d.run(Command::TenantList).expect("listed")[0]["id"],
        id.as_str(),
        "opens again"
    );
    // The same data under another key of the service does not open.
    let other = new_key(service);
    let mut table = d.config.key_wrap.vault_transit.clone().expect("table");
    table.key = other;
    let opened = Tenants::open(
        d.data(),
        Root::Transit(Box::new(transit(&table))),
        Arc::new(OsFs),
        Arc::new(SystemClock),
    );
    assert!(
        matches!(
            opened,
            Err(RegistryError::KeyBackend(_, WrapError::Elsewhere { .. }))
        ),
        "another key is refused before any request: {:?}",
        opened.err()
    );
}

#[test]
fn a_data_directory_under_the_master_key_is_refused_on_a_backend() {
    let service = Service::OpenBao;
    let mut d = Deployment::new(service);
    d.create("acme");
    d.on_backend(service.kind());
    let error = d.run(Command::TenantList).expect_err("refused");
    assert!(
        matches!(error, CommandError::Open(RegistryError::NoRoot)),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("rekey master --to-backend"),
        "says how to move it: {error}"
    );
    assert!(
        !d.data().join(tenants::ROOT_FILE).exists(),
        "no root was made beside the data"
    );
}

/// A backup under each service is whole: it opens with the service's key
/// alone, once the data directory it was made of is gone, and no file was
/// forgotten. Without registry.key, as 0.6.2 to 0.6.4 made it, `check`
/// names the file, and the file put back repairs the copy.
#[test]
fn a_backup_under_each_service_restores_without_the_original() {
    use crate::store::testing::vcon;
    use crate::tenants::backup::copies;
    use std::os::unix::fs::PermissionsExt as _;
    const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";
    for service in BOTH {
        let mut d = Deployment::new(service);
        let id = d.create("acme");
        d.run(to(service.kind().name())).expect("moved");
        d.on_backend(service.kind());
        // The tenant's key-encryption key is under a newer version of the
        // service's key than the root.
        let status = admin(service, &format!("transit/keys/{}/rotate", d.key), "{}");
        assert!(matches!(status, 200 | 204), "rotated: {status}");
        d.run(Command::RekeyTenant { id: id.clone() })
            .expect("the tenant's key rotated");
        let caller = crate::store::Caller {
            key: crate::ids::KeyId([7; 8]),
        };
        let opened = |d: &Deployment| {
            let table = d.config.key_wrap.transit(service.kind()).expect("table");
            Tenants::open(
                d.data(),
                Root::Transit(Box::new(transit(table))),
                Arc::new(OsFs),
                Arc::new(SystemClock),
            )
            .expect("opens")
        };
        let id = TenantId::parse(&id).expect("an id");
        let (found, body) = vcon(UUID, "kept");
        opened(&d)
            .store(id)
            .expect("its store")
            .create(&caller, &found, &body)
            .expect("stored");
        let to = d.dir.path().join("backup");
        let out = d.run(Command::Backup { to: to.clone() }).expect("backs up");
        assert_eq!(
            out[0],
            serde_json::json!({
                "tenants": 1, "versions": 1, "tries": 1, "not_copied": [],
                "backend": service.kind().name(),
                "key": format!("{}:transit/{}", service.kind(), d.key),
                "key_versions": [1, 2],
            }),
            "{service:?}: the output names the key and each version the backup needs"
        );
        assert_eq!(
            copies::forgotten(d.data(), &to),
            Vec::<PathBuf>::new(),
            "{service:?}: no file is forgotten"
        );
        let root = std::fs::read(d.data().join(tenants::ROOT_FILE)).expect("registry.key");
        // The original is lost.
        std::fs::remove_dir_all(d.data()).expect("removed");
        d.config.data_dir = to.clone();
        let checked = d.run(Command::Check).expect("the backup is whole");
        assert_eq!(
            checked.last().expect("a summary")["problems"],
            0,
            "{service:?}: check finds no problem"
        );
        assert_eq!(
            opened(&d)
                .store(id)
                .expect("its store")
                .get(&caller, UUID.parse().expect("uuid"))
                .expect("reads back")
                .body,
            body,
            "{service:?}: the vCon reads back from the backup"
        );
        let file = to.join(tenants::ROOT_FILE);
        let mode = std::fs::metadata(&file)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o7777, 0o600, "{service:?}: the account's alone");
        // As 0.6.2 to 0.6.4 left it, and repaired.
        std::fs::remove_file(&file).expect("removed");
        let error = d.run(Command::Check).expect_err("refused");
        assert!(
            error.to_string().contains("registry.key is missing"),
            "{service:?}: names the file: {error}"
        );
        crate::backend::local::write_root(&to, &root).expect("put back");
        d.run(Command::Check).expect("the repaired backup is whole");
    }
}

/// A backup beside the leftovers of a move stopped before it replaced
/// server.sqlite is under the root the registry is still under.
#[test]
fn a_backup_after_a_stopped_move_opens_under_the_root_in_use() {
    let service = Service::OpenBao;
    let mut d = Deployment::new(service);
    d.on_backend(service.kind());
    d.create("acme");
    let table = d
        .config
        .key_wrap
        .transit(service.kind())
        .expect("table")
        .clone();
    let root = std::fs::read(d.data().join(tenants::ROOT_FILE)).expect("registry.key");
    let from = BackendWrap::open(transit(&table), &root).expect("the root opens");
    let (target, blob) = BackendWrap::create(transit(&table)).expect("another root");
    tenants::rekey_root_stopping(
        d.data(),
        &from,
        &target,
        Some(&blob),
        crate::clock::Clock::now(&SystemClock),
        Some(MasterStep::Rewrapped),
    )
    .expect_err("stopped");
    let to = d.dir.path().join("backup");
    d.run(Command::Backup { to: to.clone() }).expect("backs up");
    assert_eq!(
        std::fs::read(to.join(tenants::ROOT_FILE)).expect("registry.key"),
        root,
        "the root in use, not the next one"
    );
    d.config.data_dir = to;
    d.run(Command::Check).expect("the backup is whole");
}
