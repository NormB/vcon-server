// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A real vcon-server for one test, on the loopback address with a data
//! directory of its own; what can stand between it and the client; and the
//! program, run as its own process.

#![allow(dead_code, reason = "each test crate uses part of it")]

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::oneshot;
use vcon_client::{Client, Key, Options};
use vcon_server::access::{Scope, Scopes};
use vcon_server::audit::Actor;
use vcon_server::clock::SystemClock;
use vcon_server::envelope::Key as MasterKey;
use vcon_server::fs::OsFs;
use vcon_server::serve::ServeError;
use vcon_server::tenants::Tenants;

use stub_server::StubServer;

#[path = "../../../vcon-server/tests/support/stub_server.rs"]
pub mod stub_server;

/// Longer than any start here takes, on a loaded host.
const WAIT: Duration = Duration::from_secs(60);

/// What stops the server, and its thread.
type Running = (oneshot::Sender<()>, JoinHandle<Result<(), ServeError>>);

/// A running server, its tenant and two keys. It stops when dropped.
pub struct Server {
    pub dir: tempfile::TempDir,
    /// The port it listens on, kept over a restart.
    pub port: u16,
    pub tenant: String,
    more: String,
    running: Option<Running>,
}

impl Server {
    pub fn start() -> Server {
        Server::start_with("")
    }

    /// With more tables in its configuration.
    pub fn start_with(more: &str) -> Server {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
            .expect("a certificate");
        let (cert, key) = (made.cert.pem(), made.signing_key.serialize_pem());
        Server::start_as(more, "hybrid", &cert, &key, &cert)
    }

    /// With a TLS profile, a certificate, its key and its authority.
    pub fn start_as(more: &str, profile: &str, cert: &str, key: &str, ca: &str) -> Server {
        let dir = tempfile::tempdir().expect("a directory");
        let at = |name: &str| dir.path().join(name);
        std::fs::create_dir(at("data")).expect("the data directory");
        let mut master = [0u8; 32];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut random| random.read_exact(&mut master))
            .expect("32 random bytes");
        private(&at("master.key"), &master);
        std::fs::write(at("cert.pem"), cert).expect("written");
        std::fs::write(at("ca.pem"), ca).expect("written");
        private(&at("key.pem"), key.as_bytes());
        let tenants = Tenants::open(
            &at("data"),
            MasterKey::load_master(&at("master.key")).expect("the master key"),
            Arc::new(OsFs),
            Arc::new(SystemClock),
        )
        .expect("opens");
        let tenant = tenants.create(Actor::Cli, "acme", None).expect("a tenant");
        for (name, scopes) in [
            (
                "client.token",
                &[Scope::Write, Scope::Read, Scope::Delete][..],
            ),
            ("read.token", &[Scope::Read]),
            ("legal.token", &[Scope::Legal]),
            ("admin.token", &[Scope::TenantAdmin]),
        ] {
            let made = tenants
                .create_key(Actor::Cli, Some(tenant), Scopes::of(scopes), name)
                .expect("a key");
            private(&at(name), format!("{}\n", made.token).as_bytes());
        }
        let operator = tenants
            .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "operator")
            .expect("a key");
        private(&at("operator.token"), operator.token.as_bytes());
        drop(tenants);
        let mut server = Server {
            port: 0,
            tenant: tenant.to_string(),
            more: format!("profile = \"{profile}\"\n{more}"),
            running: None,
            dir,
        };
        server.run();
        std::fs::write(
            server.path("client.toml"),
            format!(
                "url = \"{}\"\nkey_file = {:?}\nca = {:?}\ntls_profile = \"{profile}\"\n",
                server.url(),
                server.path("client.token"),
                server.path("ca.pem"),
            ),
        )
        .expect("written");
        server
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn url(&self) -> String {
        url(self.port)
    }

    /// Runs it, on its port or, the first time, on a free one. The port is
    /// chosen before the server binds it, so one that was taken meanwhile
    /// is given up for another.
    pub fn run(&mut self) {
        loop {
            let port = match self.port {
                0 => TcpListener::bind("127.0.0.1:0")
                    .and_then(|free| free.local_addr())
                    .expect("a free port")
                    .port(),
                port => port,
            };
            let text = format!(
                "listen = \"127.0.0.1:{port}\"\ndata_dir = {:?}\nmaster_key = {:?}\n\n[tls]\n\
                 cert = {:?}\nkey = {:?}\n{}",
                self.path("data"),
                self.path("master.key"),
                self.path("cert.pem"),
                self.path("key.pem"),
                self.more
            );
            let config = vcon_server::config::parse(&text).expect("a configuration");
            let (stop, stopped) = oneshot::channel::<()>();
            let thread = std::thread::spawn(move || {
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .expect("a runtime")
                    .block_on(vcon_server::serve::run(&config, async {
                        let _ = stopped.await;
                    }))
            });
            let until = Instant::now() + WAIT;
            while !thread.is_finished() {
                if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                    self.port = port;
                    self.running = Some((stop, thread));
                    return;
                }
                assert!(Instant::now() < until, "the server listens in time");
                std::thread::sleep(Duration::from_millis(20));
            }
            match thread.join().expect("the server does not panic") {
                Err(ServeError::Listen(_)) if self.port == 0 => {}
                ended => panic!("the server ended: {:?}", ended.map_err(|e| e.to_string())),
            }
        }
    }

    /// The files of the tenant's sealed objects, one for each version.
    pub fn objects(&self) -> Vec<PathBuf> {
        let tenant = self.path("data/tenants").join(&self.tenant);
        let (mut files, mut folders) = (Vec::new(), vec![tenant.join("objects")]);
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).expect("a folder of objects") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    files.push(path);
                }
            }
        }
        files
    }

    pub fn stop(&mut self) {
        if let Some((stop, thread)) = self.running.take() {
            let _ = stop.send(());
            let ended = thread.join().expect("the server does not panic");
            assert!(ended.is_ok() || std::thread::panicking(), "it stops well");
        }
    }

    pub fn key(&self) -> Key {
        Key::from_file(&self.path("client.token")).expect("a key")
    }

    pub fn options(&self) -> Options {
        let mut options = Options::default();
        options.ca = Some(std::fs::read(self.path("ca.pem")).expect("the authority"));
        options
    }

    /// The library's client of it.
    pub fn client(&self) -> Client {
        Client::new(&self.url(), &self.key(), &self.options()).expect("a client")
    }

    /// The program with its client file.
    pub fn program(&self) -> Command {
        let mut command = program();
        command.arg("--client").arg(self.path("client.toml"));
        command
    }

    /// Makes a request that the client has no command for, with the key in
    /// the file `token_file`.
    pub fn send(&self, method: &str, path: &str, token_file: &str, body: &[u8]) -> u16 {
        self.send_with(method, path, token_file, &[], body)
    }

    pub fn send_with(
        &self,
        method: &str,
        path: &str,
        token_file: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> u16 {
        let key = std::fs::read_to_string(self.path(token_file)).expect("the key's file");
        let ca = std::fs::read(self.path("ca.pem")).expect("the authority");
        let ca = ureq::tls::Certificate::from_pem(&ca).expect("PEM");
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::new_with_certs(&[ca]))
            .unversioned_rustls_crypto_provider(vcon_server::tls::provider())
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .build()
            .new_agent();
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.url()))
            .header("authorization", format!("Bearer {}", key.trim()));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(body).expect("a request");
        agent.run(request).expect("an answer").status().as_u16()
    }

    /// A stand-in for it that has its certificate and answers each of the
    /// first connections with the next of `answers`, and then lets every
    /// connection through to the server.
    pub fn behind(&self, answers: Vec<String>) -> Front {
        self.front(answers.into_iter().map(Reply::Say).collect())
    }

    /// As `behind`, but each of the first `lost` connections ends after its
    /// request was passed on to the server, without the answer.
    pub fn losing(&self, lost: usize) -> Front {
        self.front((0..lost).map(|_| Reply::Lose(self.client())).collect())
    }

    fn front(&self, answers: Vec<Reply>) -> Front {
        let tls = vcon_server::api::tls_config(&self.path("cert.pem"), &self.path("key.pem"))
            .expect("the server's certificate");
        let real = SocketAddr::from(([127, 0, 0, 1], self.port));
        let seen = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&seen);
        let stub = StubServer::start(move |stream| {
            match answers.get(count.fetch_add(1, Ordering::SeqCst)) {
                Some(reply) => canned(stream, Arc::clone(&tls), reply),
                None => relay(stream, real, u64::MAX),
            }
        });
        Front { stub, seen }
    }

    /// A relay to it that cuts each of the first `cuts` connections after
    /// `up` bytes to the server.
    pub fn cut(&self, cuts: usize, up: u64) -> Front {
        let real = SocketAddr::from(([127, 0, 0, 1], self.port));
        let seen = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&seen);
        let stub = StubServer::start(move |stream| {
            if count.fetch_add(1, Ordering::SeqCst) < cuts {
                relay(stream, real, up);
            } else {
                relay(stream, real, u64::MAX);
            }
        });
        Front { stub, seen }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What stands between the client and the server.
pub struct Front {
    stub: StubServer,
    seen: Arc<AtomicUsize>,
}

impl Front {
    pub fn url(&self) -> String {
        url(self.stub.address().port())
    }

    /// The connections it was asked for so far.
    pub fn connections(&self) -> usize {
        self.seen.load(Ordering::SeqCst)
    }
}

fn url(port: u16) -> String {
    format!("https://localhost:{port}")
}

/// An answer of HTTP/1.1 that ends its connection.
pub fn answer(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nconnection: close\r\ncontent-length: {}\r\n{headers}\r\n{body}",
        body.len()
    )
}

/// What a stand-in does with a request.
enum Reply {
    /// Answers this.
    Say(String),
    /// Stores the vCon, and ends the connection without a word.
    Lose(Client),
}

fn canned(tcp: TcpStream, tls: Arc<rustls::ServerConfig>, reply: &Reply) {
    let Ok(session) = rustls::ServerConnection::new(tls) else {
        return;
    };
    let mut stream = rustls::StreamOwned::new(session, tcp);
    let (mut head, mut byte) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return,
        }
    }
    let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
    let length = head
        .split("content-length: ")
        .nth(1)
        .and_then(|rest| rest.split("\r\n").next()?.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    if stream.read_exact(&mut body).is_err() {
        return;
    }
    match reply {
        Reply::Say(answer) => {
            let _ = stream.write_all(answer.as_bytes());
            stream.conn.send_close_notify();
            let _ = stream.flush();
        }
        Reply::Lose(client) => {
            client.store(&body).expect("the server takes it");
        }
    }
}

/// Passes bytes both ways until one side ends or a limit is reached.
fn relay(client: TcpStream, server: SocketAddr, up: u64) {
    let Ok(server) = TcpStream::connect(server) else {
        return;
    };
    let pass = |from: &TcpStream, to: &TcpStream, limit: u64| {
        let (mut from_read, mut to_write) = (from, to);
        let _ = std::io::copy(&mut (&mut from_read).take(limit), &mut to_write);
        for stream in [from, to] {
            let _ = stream.shutdown(Shutdown::Both);
        }
    };
    std::thread::scope(|scope| {
        scope.spawn(|| pass(&client, &server, up));
        pass(&server, &client, u64::MAX);
    });
}

/// Writes a file that only its owner can read.
pub fn private(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).expect("written");
    mode(path, 0o600);
}

/// Changes the last byte of a sealed object.
pub fn damage(object: &Path) {
    let mut bytes = std::fs::read(object).expect("the sealed object");
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(object, bytes).expect("written");
}

pub fn mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

/// The uuid of the vCon number `n`.
pub fn uuid(n: u64) -> String {
    format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
}

/// The vCon number `n`, which follows all the advice of its draft.
pub fn vcon(n: u64) -> Vec<u8> {
    vcon_with(n, "")
}

/// The vCon number `n` with a subject.
pub fn vcon_with(n: u64, subject: &str) -> Vec<u8> {
    format!(
        "{{\"vcon\":\"0.5.0\",\"uuid\":\"{}\",\"created_at\":\"2026-10-23T00:00:00Z\",\
         \"subject\":\"{subject}\",\"parties\":[]}}\n",
        uuid(n)
    )
    .into_bytes()
}

/// A folder of the vCons with these numbers, `<n>.vcon`.
pub fn folder(path: &Path, numbers: std::ops::Range<u64>) {
    std::fs::create_dir_all(path).expect("a folder");
    for n in numbers {
        std::fs::write(path.join(format!("{n}.vcon")), vcon(n)).expect("written");
    }
}

pub fn program() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vcon-client"));
    command.stdin(Stdio::null());
    command
}

/// The program with the server's client file, where no file can grow past
/// 1 KiB: a write past it fails, as on a full disk.
pub fn with_a_full_disk(server: &Server) -> Command {
    let mut command = Command::new("bash");
    command
        .args(["-c", "trap '' XFSZ; ulimit -f 1; exec \"$@\"", "bash"])
        .arg(env!("CARGO_BIN_EXE_vcon-client"))
        .arg("--client")
        .arg(server.path("client.toml"))
        .stdin(Stdio::null())
        // A build that measures coverage writes its profile as it ends, and
        // says after the report that it could not.
        .env("LLVM_PROFILE_FILE", "/dev/null");
    command
}

/// What a run of the program gave.
#[derive(Debug)]
pub struct Ran {
    pub code: i32,
    pub stdout: Vec<u8>,
    /// The last line of standard error.
    pub report: Value,
}

impl Ran {
    /// The lines of standard output.
    pub fn lines(&self) -> Vec<Value> {
        String::from_utf8_lossy(&self.stdout)
            .lines()
            .map(|line| serde_json::from_str(line).expect("a line is JSON"))
            .collect()
    }

    /// The results of the lines, sorted.
    pub fn results(&self) -> Vec<String> {
        let mut results: Vec<String> = self
            .lines()
            .iter()
            .map(|line| line["result"].as_str().expect("a result").to_owned())
            .collect();
        results.sort();
        results
    }
}

pub fn run(command: &mut Command) -> Ran {
    let output = command.output().expect("it runs");
    let stderr = String::from_utf8(output.stderr).expect("text");
    let last = stderr.lines().last().unwrap_or_default();
    Ran {
        code: output.status.code().expect("it ends by itself"),
        stdout: output.stdout,
        report: serde_json::from_str(last)
            .unwrap_or_else(|error| panic!("the last line is the report ({error}): {stderr}")),
    }
}
