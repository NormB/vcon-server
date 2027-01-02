// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server serve`, run as its own process: it starts from its
//! configuration, stores and reads, holds its memory locked and out of core
//! dumps, and stops on SIGTERM. Each way it refuses to start is tried too.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use joined::Joined;
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::process::{Pid, Resource, Rlimit, Signal, getuid, kill_process, setrlimit};
use time::OffsetDateTime;

use vcon_server::access::{Scope, Scopes};
use vcon_server::audit::{Action, Actor, Entry, NO_ANSWER};
use vcon_server::clock::{Clock, SystemClock};
use vcon_server::envelope::Key;
use vcon_server::fs::OsFs;
use vcon_server::ids::{KeyId, TenantId, VersionId};
use vcon_server::retention::Retention;
use vcon_server::store::Caller;
use vcon_server::tenants::Tenants;

#[path = "support/broken_pem.rs"]
mod broken_pem;
#[path = "support/joined.rs"]
mod joined;
#[cfg(all(feature = "backend-tests", feature = "postgres"))]
mod pg;

#[cfg(feature = "backend-tests")]
#[path = "support/live_deadline.rs"]
#[allow(
    dead_code,
    reason = "this module is part of several test crates; each uses part of it"
)]
mod live_deadline;

const UUID: &str = "01a07da8-c2bb-83e5-b9a2-279e0d16bc46";

/// A data directory with one tenant and a key for it, a certificate and a
/// configuration file, ready for `serve`. The configuration listens on
/// port 0, so each server takes a port of its own when it binds, and
/// `start` reads that port from the `serving` line.
struct Setup {
    dir: tempfile::TempDir,
    config: PathBuf,
    master_key: PathBuf,
    tls_key: PathBuf,
    pem: String,
    token: String,
    data: PathBuf,
    tenant: TenantId,
}

/// A clock a fixed time behind the system's.
struct Behind(Duration);

impl Clock for Behind {
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc() - self.0
    }
}

fn random_key_file(path: &std::path::Path) {
    let mut bytes = [0u8; 32];
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .expect("urandom")
        .read_exact(&mut bytes)
        .expect("32 random bytes");
    std::fs::write(path, bytes).expect("write the key file");
    chmod(path, 0o600);
}

fn chmod(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

fn setup() -> Setup {
    setup_on(Arc::new(SystemClock))
}

/// `setup`, with the tenant and its key made at `clock`'s time.
fn setup_on(clock: Arc<dyn Clock>) -> Setup {
    let dir = tempfile::tempdir().expect("temp dir");
    let data = dir.path().join("data");
    std::fs::create_dir(&data).expect("data dir");
    let master_key = dir.path().join("master.key");
    random_key_file(&master_key);
    let tenants = Tenants::open(
        &data,
        Key::load_master(&master_key).expect("the master key"),
        Arc::new(OsFs),
        clock,
    )
    .expect("opens");
    let tenant = tenants.create(Actor::Cli, "acme", None).expect("a tenant");
    let token = tenants
        .create_key(
            Actor::Cli,
            Some(tenant),
            Scopes::of(&[Scope::Write, Scope::Read]),
            "test",
        )
        .expect("a key")
        .token;
    drop(tenants);

    let made =
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("a certificate");
    let pem = made.cert.pem();
    let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
    std::fs::write(&cert, &pem).expect("write");
    std::fs::write(&key, made.signing_key.serialize_pem()).expect("write");
    chmod(&key, 0o600);
    let config = dir.path().join("vcon-server.toml");
    std::fs::write(
        &config,
        format!(
            r#"listen = "127.0.0.1:0"
data_dir = "{data}"
master_key = "{master}"
purge_interval = 3600
rotation_warn = 2592000

[tls]
cert = "{cert}"
key = "{key}"

[limits]
body = 10485760
inflated = 104857600

[limits.timeouts]
read = 30
"#,
            data = data.display(),
            master = master_key.display(),
            cert = cert.display(),
            key = key.display(),
        ),
    )
    .expect("write the configuration");
    Setup {
        dir,
        config,
        master_key,
        tls_key: key,
        pem,
        token,
        data,
        tenant,
    }
}

fn serve(s: &Setup) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
    command.arg("serve").arg("--config").arg(&s.config);
    command
}

/// Runs a `serve` that is expected to refuse to start.
fn refused(mut command: Command) -> Output {
    let mut running = Running(
        command
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starts"),
        None,
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while running.0.try_wait().expect("wait").is_none() {
        assert!(Instant::now() < deadline, "serve did not refuse to start");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut stderr = Vec::new();
    use std::io::Read;
    running
        .0
        .stderr
        .take()
        .expect("piped")
        .read_to_end(&mut stderr)
        .expect("read stderr");
    let output = Output {
        status: running.0.wait().expect("wait"),
        stdout: Vec::new(),
        stderr,
    };
    assert!(!output.status.success(), "it refused: {output:?}");
    output
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A running server, killed when dropped, so a failed assertion leaves no
/// server behind.
/// A server, and the thread that reads its stderr if one does: joined
/// after the drop has ended the server, which ends the pipe.
struct Running(Child, Option<Joined<()>>);

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

/// A server that has said where it listens: the address its `serving`
/// line names, and its stderr, line by line, including the lines it wrote
/// before that one.
struct Started {
    running: Running,
    addr: SocketAddr,
    early: VecDeque<String>,
    lines: Receiver<String>,
}

/// Starts `command` with its stderr piped, and waits for its `serving`
/// line.
fn start(mut command: Command) -> Started {
    let mut running = Running(
        command
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starts"),
        None,
    );
    let stderr = running.0.stderr.take().expect("piped");
    let (line_tx, lines) = std::sync::mpsc::channel();
    running.1 = Some(Joined::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
        {
            if line_tx.send(line).is_err() {
                break;
            }
        }
    }));
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut early = VecDeque::new();
    let addr = loop {
        match lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(line) => match bound(&line) {
                Some(addr) => break addr,
                None => early.push_back(line),
            },
            Err(_) => panic!(
                "serve never said where it listens ({:?}): {early:?}",
                running.0.try_wait()
            ),
        }
    };
    assert_ne!(
        addr.port(),
        0,
        "the serving line names the port bound, not the port configured"
    );
    Started {
        running,
        addr,
        early,
        lines,
    }
}

impl Started {
    /// The next stderr line that contains `pattern`, if one comes within
    /// `within`.
    fn line_with(&mut self, pattern: &str, within: Duration) -> Option<String> {
        while let Some(line) = self.early.pop_front() {
            if line.contains(pattern) {
                return Some(line);
            }
        }
        let deadline = Instant::now() + within;
        loop {
            let line = self
                .lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok()?;
            if line.contains(pattern) {
                return Some(line);
            }
        }
    }

    /// A client that trusts `s`'s certificate and reaches this server as
    /// localhost.
    fn client(&self, s: &Setup) -> reqwest::Client {
        reqwest::Client::builder()
            .tls_certs_only([reqwest::Certificate::from_pem(s.pem.as_bytes()).expect("pem")])
            .resolve("localhost", self.addr)
            .no_proxy()
            .build()
            .expect("a client")
    }

    /// The URL of `path` on this server.
    fn url(&self, path: &str) -> String {
        format!("https://localhost:{}{path}", self.addr.port())
    }
}

/// The address a `serving` line names, from its `listen=` field.
fn bound(line: &str) -> Option<SocketAddr> {
    let mut fields = line.split_whitespace();
    fields.find(|f| *f == "serving")?;
    fields.find_map(|f| f.strip_prefix("listen="))?.parse().ok()
}

/// A field of a process's status, in kB.
fn status_kb(pid: u32, field: &str) -> u64 {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .expect("read status")
        .lines()
        .find_map(|line| {
            let value = line.strip_prefix(field)?.strip_prefix(':')?;
            value.trim().strip_suffix(" kB")?.parse().ok()
        })
        .unwrap_or_else(|| panic!("{field}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn mlock_serve_stores_reads_keeps_its_memory_locked_and_stops_on_sigterm() {
    let s = setup();
    let mut started = start(serve(&s));
    let pid = started.running.0.id();

    let client = started.client(&s);
    let url = |path: &str| started.url(path);
    let body = std::fs::read_to_string(format!(
        "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("A.4")
    // A.4 has no `vcon` member, which the server asks for.
    .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
    .into_bytes();
    let stored = client
        .post(url("/vcons"))
        .bearer_auth(&s.token)
        .header("content-type", "application/vcon")
        .body(body.clone())
        .send()
        .await
        .expect("an answer");
    assert_eq!(stored.status(), 201);
    let read = client
        .get(url(&format!("/vcons/{UUID}")))
        .bearer_auth(&s.token)
        .send()
        .await
        .expect("an answer");
    assert_eq!(read.status(), 200);
    assert_eq!(read.bytes().await.expect("body").as_ref(), body.as_slice());

    // A process that is not dumpable has its /proc files owned by root
    // (proc_pid(5)); this test does not run as root, so the owner tells.
    assert!(!getuid().is_root(), "the test runs as a user");
    let owner = std::fs::metadata(format!("/proc/{pid}/status"))
        .expect("status")
        .uid();
    assert_eq!(owner, 0, "the server is not dumpable");
    let (locked, resident) = (status_kb(pid, "VmLck"), status_kb(pid, "VmRSS"));
    assert!(
        locked >= resident,
        "{locked} kB locked of {resident} kB resident"
    );

    let second = refused(serve(&s));
    assert!(
        stderr(&second).contains("data directory"),
        "a second server on the same data: {}",
        stderr(&second)
    );

    send(&started.running, Signal::TERM);
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = started.running.0.try_wait().expect("wait") {
            break status;
        }
        assert!(Instant::now() < deadline, "serve did not stop on SIGTERM");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "it stopped cleanly: {status:?}");
}

// ---- The threads and the locked memory of a server under a burst. ----
//
// `limits.workers` and `limits.blocking_threads` bound serve's threads, and
// serve limits glibc to `runtime::MALLOC_ARENAS` malloc arenas, each past
// the main one a 64 MiB reservation the memory lock counts. A burst of reads
// at once needs a blocking thread for each; the threads it starts stay ten
// seconds after it (tokio's keep-alive), so a count right after it sees them.

/// The threads serve runs besides its runtime's: the main thread and the
/// stderr writer (crate::stderr). Measured 2 at 8 and 256 clients on
/// 2026-11-27.
const OTHER_THREADS: u64 = 2;

/// Reads sent at once in a burst.
const BURST: usize = 64;

/// `s`'s configuration with `lines` added to its `[limits]` table.
fn with_limits(s: &Setup, lines: &str) {
    let text = std::fs::read_to_string(&s.config).expect("read the configuration");
    let edited = text.replacen("[limits]\n", &format!("[limits]\n{lines}"), 1);
    assert_ne!(text, edited, "the configuration has a [limits] table");
    std::fs::write(&s.config, edited).expect("write the configuration");
}

/// A count field of a process's status, such as `Threads`.
fn status_count(pid: u32, field: &str) -> u64 {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .expect("read status")
        .lines()
        .find_map(|line| {
            line.strip_prefix(field)?
                .strip_prefix(':')?
                .trim()
                .parse()
                .ok()
        })
        .unwrap_or_else(|| panic!("{field}"))
}

/// Stores the A.4 vCon, then reads it `reads` times at once; the statuses
/// of the reads.
async fn read_burst(started: &Started, s: &Setup, reads: usize) -> Vec<u16> {
    let client = started.client(s);
    let body = std::fs::read_to_string(format!(
        "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("A.4")
    // A.4 has no `vcon` member, which the server asks for.
    .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
    .into_bytes();
    let stored = client
        .post(started.url("/vcons"))
        .bearer_auth(&s.token)
        .header("content-type", "application/vcon")
        .body(body)
        .send()
        .await
        .expect("an answer");
    assert_eq!(stored.status(), 201, "the vCon is stored");
    let mut all = tokio::task::JoinSet::new();
    for _ in 0..reads {
        let read = client
            .get(started.url(&format!("/vcons/{UUID}")))
            .bearer_auth(&s.token)
            .send();
        all.spawn(async move { read.await.expect("an answer").status().as_u16() });
    }
    all.join_all().await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_burst_never_grows_serve_past_its_workers_and_blocking_threads() {
    let s = setup();
    with_limits(&s, "workers = 2\nblocking_threads = 4\n");
    let started = start(serve(&s));
    let pid = started.running.0.id();
    let statuses = read_burst(&started, &s, BURST).await;
    assert!(
        statuses.iter().all(|&s| s == 200),
        "every read answered: {statuses:?}"
    );
    let threads = status_count(pid, "Threads");
    assert!(
        threads <= 2 + 4 + OTHER_THREADS,
        "{threads} threads after a burst of {BURST}, with 2 workers and 4 blocking threads"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_burst_locks_no_more_than_its_threads_stacks_and_one_arena() {
    let s = setup();
    with_limits(&s, "workers = 2\nblocking_threads = 4\n");
    let started = start(serve(&s));
    let pid = started.running.0.id();
    let idle = status_kb(pid, "VmLck");
    let statuses = read_burst(&started, &s, BURST).await;
    assert!(
        statuses.iter().all(|&s| s == 200),
        "every read answered: {statuses:?}"
    );
    let busy = status_kb(pid, "VmLck");
    // Four new blocking threads, each a 2 MiB stack and its guard, at most
    // one arena past the main one (MALLOC_ARENAS = 2), and 32 MiB for what
    // the reads themselves hold. glibc's own limit (8 for each CPU) gave
    // each new thread an arena of its own: 64 MiB each.
    let most = 4 * 2200 + 64 * 1024 + 32 * 1024;
    assert!(
        busy.saturating_sub(idle) <= most,
        "{idle} kB locked idle and {busy} kB after a burst of {BURST}: more than {most} kB more"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_with_one_blocking_thread_answers_every_read_of_a_burst() {
    let s = setup();
    with_limits(&s, "workers = 1\nblocking_threads = 1\n");
    let started = start(serve(&s));
    let pid = started.running.0.id();
    let statuses = read_burst(&started, &s, BURST).await;
    assert_eq!(
        statuses,
        vec![200; BURST],
        "every read waited for the one thread and was answered"
    );
    let threads = status_count(pid, "Threads");
    assert!(
        threads <= 1 + 1 + OTHER_THREADS,
        "{threads} threads with 1 worker and 1 blocking thread"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_left_at_its_defaults_stays_within_them_under_a_burst() {
    let s = setup();
    let started = start(serve(&s));
    let pid = started.running.0.id();
    // More reads at once than the default bound, so an unbounded pool
    // would pass it.
    let statuses = read_burst(&started, &s, 200).await;
    assert!(
        statuses.iter().all(|&s| s == 200),
        "every read answered: {statuses:?}"
    );
    let threads = status_count(pid, "Threads");
    let workers = std::thread::available_parallelism()
        .expect("this host's CPUs")
        .get()
        .min(16) as u64;
    assert!(
        threads <= workers + 128 + OTHER_THREADS,
        "{threads} threads with {workers} workers and 128 blocking threads"
    );
}

// ---- A server or a command whose stderr is closed. ----
//
// A log reader can go away while the server runs (a `serve 2>&1 | tee`
// whose reader ends, a log collector restarted). Each write to stderr then
// fails with EPIPE; the server must go on serving and the commands must
// still exit with their own status, never by a panic (101).

/// Starts `command` with its stderr piped, reads it up to the `serving`
/// line, then closes the reading end: the server's next write to stderr
/// fails. The running server and the address it listens on.
fn start_then_close_stderr(mut command: Command) -> (Running, SocketAddr) {
    use std::io::BufRead;
    let mut running = Running(
        command
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starts"),
        None,
    );
    let mut reader = std::io::BufReader::new(running.0.stderr.take().expect("piped"));
    let mut line = String::new();
    let addr = loop {
        line.clear();
        let read = reader.read_line(&mut line).expect("reads stderr");
        assert_ne!(read, 0, "serve ended before its serving line");
        if let Some(addr) = bound(&line) {
            break addr;
        }
    };
    drop(reader);
    (running, addr)
}

/// A client that trusts `s`'s certificate and reaches `addr` as localhost.
fn client_at(s: &Setup, addr: SocketAddr) -> reqwest::Client {
    reqwest::Client::builder()
        .tls_certs_only([reqwest::Certificate::from_pem(s.pem.as_bytes()).expect("pem")])
        .resolve("localhost", addr)
        .no_proxy()
        .build()
        .expect("a client")
}

fn url_at(addr: SocketAddr, path: &str) -> String {
    format!("https://localhost:{}{path}", addr.port())
}

/// Runs `command` with a stderr whose reading end is closed before it
/// starts: its exit status.
fn status_with_stderr_closed(mut command: Command) -> std::process::ExitStatus {
    let (reader, writer) = std::io::pipe().expect("a pipe");
    drop(reader);
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::from(writer))
        .spawn()
        .expect("starts");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().expect("wait") {
            return status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the command did not end");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Sends `signal` to `running`.
fn send(running: &Running, signal: Signal) {
    kill_process(Pid::from_child(&running.0), signal).expect("the signal is sent");
}

/// Sends SIGTERM to `running` and waits up to 20 s for it to end.
fn terminate(running: &mut Running) -> std::process::ExitStatus {
    send(running, Signal::TERM);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = running.0.try_wait().expect("wait") {
            return status;
        }
        assert!(Instant::now() < deadline, "serve did not stop on SIGTERM");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// Success.

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_closed_still_answers_health() {
    let s = setup();
    let (_running, addr) = start_then_close_stderr(serve(&s));
    let client = client_at(&s, addr);
    for round in 0..5 {
        let answer = client
            .get(url_at(addr, "/health"))
            .bearer_auth(&s.token)
            .send()
            .await
            .unwrap_or_else(|e| panic!("round {round}: an answer, not a reset stream: {e:?}"));
        assert_eq!(answer.status(), 200, "round {round}: healthy");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_closed_still_stores_and_reads_a_vcon() {
    let s = setup();
    let (_running, addr) = start_then_close_stderr(serve(&s));
    let client = client_at(&s, addr);
    let body = std::fs::read_to_string(format!(
        "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("A.4")
    // A.4 has no `vcon` member, which the server asks for.
    .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
    .into_bytes();
    let stored = client
        .post(url_at(addr, "/vcons"))
        .bearer_auth(&s.token)
        .header("content-type", "application/vcon")
        .body(body.clone())
        .send()
        .await
        .expect("an answer to the store");
    assert_eq!(stored.status(), 201, "stored");
    let read = client
        .get(url_at(addr, &format!("/vcons/{UUID}")))
        .bearer_auth(&s.token)
        .send()
        .await
        .expect("an answer to the read");
    assert_eq!(read.status(), 200, "read");
    assert_eq!(
        read.bytes().await.expect("a body").as_ref(),
        body.as_slice(),
        "the bytes stored"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_closed_answers_many_requests() {
    // Each request writes a log line, so each one fails to write.
    let s = setup();
    let (_running, addr) = start_then_close_stderr(serve(&s));
    let client = client_at(&s, addr);
    for round in 0..50 {
        let answer = client
            .get(url_at(addr, "/health"))
            .bearer_auth(&s.token)
            .send()
            .await
            .unwrap_or_else(|e| panic!("request {round}: an answer: {e:?}"));
        assert_eq!(answer.status(), 200, "request {round}");
    }
}

// Failure.

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_closed_still_refuses_a_wrong_key_with_401() {
    let s = setup();
    let (_running, addr) = start_then_close_stderr(serve(&s));
    let answer = client_at(&s, addr)
        .get(url_at(addr, &format!("/vcons/{UUID}")))
        .bearer_auth("vcs_not-a-key")
        .send()
        .await
        .expect("an answer, not a reset stream");
    assert_eq!(answer.status(), 401, "refused as without a log");
}

#[test]
fn serve_refused_with_stderr_closed_exits_1_without_a_panic() {
    let s = setup();
    std::fs::write(&s.config, "listen = 3\n").expect("a configuration serve refuses");
    let status = status_with_stderr_closed(serve(&s));
    assert_eq!(
        status.code(),
        Some(1),
        "the refusal's own status, not 101: {status:?}"
    );
}

#[test]
fn a_command_refused_with_stderr_closed_exits_1_without_a_panic() {
    let s = setup();
    let mut command = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
    command
        .args(["tenant", "list", "--config"])
        .arg(s.dir.path().join("no-such.toml"));
    let status = status_with_stderr_closed(command);
    assert_eq!(
        status.code(),
        Some(1),
        "the refusal's own status, not 101: {status:?}"
    );
}

#[test]
fn a_second_server_refused_with_stderr_closed_exits_1_without_a_panic() {
    // Refused after the log is set up: the data directory is in use.
    let s = setup();
    let (_running, _) = start_then_close_stderr(serve(&s));
    let status = status_with_stderr_closed(serve(&s));
    assert_eq!(
        status.code(),
        Some(1),
        "the refusal's own status, not 101: {status:?}"
    );
}

// Edge.

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_closed_stops_cleanly_on_sigterm() {
    let s = setup();
    let (mut running, addr) = start_then_close_stderr(serve(&s));
    let answer = client_at(&s, addr)
        .get(url_at(addr, "/health"))
        .bearer_auth(&s.token)
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 200, "served first");
    let status = terminate(&mut running);
    assert_eq!(status.code(), Some(0), "stops as with a log: {status:?}");
}

#[test]
fn a_server_whose_stderr_closed_stops_cleanly_with_no_request() {
    let s = setup();
    let (mut running, _) = start_then_close_stderr(serve(&s));
    let status = terminate(&mut running);
    assert_eq!(
        status.code(),
        Some(0),
        "its stop lines fail to write, and it stops: {status:?}"
    );
}

#[test]
fn a_command_that_succeeds_with_stderr_closed_exits_0() {
    let s = setup();
    let mut command = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
    command.args(["tenant", "list", "--config"]).arg(&s.config);
    let status = status_with_stderr_closed(command);
    assert_eq!(
        status.code(),
        Some(0),
        "nothing to write to stderr: {status:?}"
    );
}

/// Runs the binary with `args` and `s`'s configuration, its stderr closed
/// before it starts, and asserts the refusal's own exit status, 1. `mcp`
/// and `tui` are given it as their client file, with `--client`.
fn refuses_with_stderr_closed(s: &Setup, args: &[&str]) {
    let flag = match args.first() {
        Some(&"mcp" | &"tui") => "--client",
        _ => "--config",
    };
    let mut command = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
    command.args(args).arg(flag).arg(&s.config);
    let status = status_with_stderr_closed(command);
    assert_eq!(
        status.code(),
        Some(1),
        "{args:?} is refused with exit 1, not 101: {status:?}"
    );
}

/// An id of the right form that names nothing.
const NO_SUCH_ID: &str = "00000000000000000000000000000000";

#[test]
fn check_refused_with_stderr_closed_exits_1() {
    let s = setup();
    std::fs::remove_file(&s.master_key).expect("the master key taken away");
    refuses_with_stderr_closed(&s, &["check"]);
}

#[test]
fn migrate_refused_with_stderr_closed_exits_1() {
    // Without its master key, migrate cannot open the catalogs of the
    // data directory.
    let s = setup();
    std::fs::remove_file(&s.master_key).expect("the master key is removed");
    refuses_with_stderr_closed(&s, &["migrate"]);
}

#[test]
fn tenant_create_refused_with_stderr_closed_exits_1() {
    // setup made a tenant of this name.
    let s = setup();
    refuses_with_stderr_closed(&s, &["tenant", "create", "acme"]);
}

#[test]
fn tenant_remove_refused_with_stderr_closed_exits_1() {
    let s = setup();
    refuses_with_stderr_closed(&s, &["tenant", "remove", NO_SUCH_ID]);
}

#[test]
fn key_create_refused_with_stderr_closed_exits_1() {
    let s = setup();
    refuses_with_stderr_closed(
        &s,
        &[
            "key", "create", "--tenant", NO_SUCH_ID, "--scope", "read", "--label", "x",
        ],
    );
}

#[test]
fn key_revoke_refused_with_stderr_closed_exits_1() {
    let s = setup();
    refuses_with_stderr_closed(&s, &["key", "revoke", NO_SUCH_ID]);
}

#[test]
fn user_deactivate_refused_with_stderr_closed_exits_1() {
    let s = setup();
    refuses_with_stderr_closed(&s, &["user", "deactivate", NO_SUCH_ID]);
}

#[test]
fn audit_export_refused_with_stderr_closed_exits_1() {
    let s = setup();
    refuses_with_stderr_closed(&s, &["audit", "export", "--tenant", NO_SUCH_ID]);
}

#[test]
fn export_parquet_refused_with_stderr_closed_exits_1() {
    let s = setup();
    let to = s.dir.path().join("export");
    refuses_with_stderr_closed(
        &s,
        &[
            "export",
            "parquet",
            "--tenant",
            NO_SUCH_ID,
            "--to",
            to.to_str().expect("UTF-8"),
        ],
    );
}

#[test]
fn rekey_tenant_refused_with_stderr_closed_exits_1() {
    let s = setup();
    refuses_with_stderr_closed(&s, &["rekey", "tenant", NO_SUCH_ID]);
}

#[test]
fn backup_refused_with_stderr_closed_exits_1() {
    // The destination is a file, not a directory to write into.
    let s = setup();
    let to = s.dir.path().join("a-file");
    std::fs::write(&to, b"x").expect("write");
    refuses_with_stderr_closed(&s, &["backup", to.to_str().expect("UTF-8")]);
}

#[test]
fn mcp_refused_with_stderr_closed_exits_1() {
    // A server's configuration is not an MCP client file.
    let s = setup();
    refuses_with_stderr_closed(&s, &["mcp"]);
}

#[test]
fn tui_refused_with_stderr_closed_exits_1() {
    let s = setup();
    refuses_with_stderr_closed(&s, &["tui"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_reader_closes_mid_run_goes_on_answering() {
    // The reader reads the lines of the first requests, then goes away.
    let s = setup();
    let started = start(serve(&s));
    let client = started.client(&s);
    let url = started.url("/health");
    let health = |round: usize| {
        let (client, url, token) = (client.clone(), url.clone(), s.token.clone());
        async move {
            let answer = client
                .get(url)
                .bearer_auth(token)
                .send()
                .await
                .unwrap_or_else(|e| panic!("request {round}: an answer: {e:?}"));
            assert_eq!(answer.status(), 200, "request {round}");
        }
    };
    for round in 0..3 {
        health(round).await;
    }
    let Started { running, lines, .. } = started;
    drop(lines);
    for round in 3..13 {
        health(round).await;
    }
    drop(running);
}

// ---- A server or a command whose stderr is open but never read. ----
//
// A log reader can stop reading and keep its end open (a stopped `less`, a
// collector that hangs). The pipe then fills, about 64 KiB on Linux, and a
// write to it waits until the reader reads. The server must go on answering
// and stop when asked; a command must still exit with its own status. The
// lines that find the pipe full are dropped and counted, and the count is
// written once the reader reads again.

/// How long each request may take with the log unread: a stalled server
/// answers none in this time.
const STALL: Duration = Duration::from_secs(10);

/// The length of the extension method [`Held::long_lines`] sends. The
/// request line logs the method, so each such request logs a line of a
/// little more than this many bytes.
const LONG_METHOD: usize = 8_000;

/// Enough requests of [`LONG_METHOD`] to fill the server's queue (1 MiB)
/// and the pipe (64 KiB on Linux) about three times over, so some lines
/// are dropped. With health requests' lines of about 140 bytes the same
/// took 10,000 requests, whose time grew with the host's load past the
/// test's time limit.
const OVERFLOW: usize = 400;

/// An extension method of [`LONG_METHOD`] times `letter`.
fn long_method(letter: char) -> reqwest::Method {
    reqwest::Method::from_bytes(letter.to_string().repeat(LONG_METHOD).as_bytes())
        .expect("a method")
}

/// The start of the line of each request of [`long_method`] of `letter`,
/// and of no other.
fn long_method_field(letter: char) -> String {
    format!("method={}", letter.to_string().repeat(16))
}

/// A server whose stderr is held open by the test and read only when the
/// test asks.
struct Held {
    running: Running,
    addr: SocketAddr,
    reader: std::io::BufReader<std::process::ChildStderr>,
}

/// Starts `command` with its stderr piped, reads it up to the `serving`
/// line, and then reads no more: the pipe fills with the lines that come
/// after.
fn start_then_hold_stderr(mut command: Command) -> Held {
    use std::io::BufRead;
    let mut running = Running(
        command
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starts"),
        None,
    );
    let mut reader = std::io::BufReader::new(running.0.stderr.take().expect("piped"));
    let mut line = String::new();
    let addr = loop {
        line.clear();
        let read = reader.read_line(&mut line).expect("reads stderr");
        assert_ne!(read, 0, "serve ended before its serving line");
        if let Some(addr) = bound(&line) {
            break addr;
        }
    };
    Held {
        running,
        addr,
        reader,
    }
}

impl Held {
    /// A client for this server that gives up on a request after [`STALL`].
    fn client(&self, s: &Setup) -> reqwest::Client {
        reqwest::Client::builder()
            .tls_certs_only([reqwest::Certificate::from_pem(s.pem.as_bytes()).expect("pem")])
            .resolve("localhost", self.addr)
            .no_proxy()
            .timeout(STALL)
            .build()
            .expect("a client")
    }

    /// The URL of `path` on this server.
    fn url(&self, path: &str) -> String {
        url_at(self.addr, path)
    }

    /// Sends `count` health requests one after another, numbered from
    /// `first`, and asserts each answers 200 within [`STALL`].
    async fn health(&self, s: &Setup, first: usize, count: usize) {
        let client = self.client(s);
        let url = self.url("/health");
        for round in first..first + count {
            let answer = client
                .get(&url)
                .bearer_auth(&s.token)
                .send()
                .await
                .unwrap_or_else(|e| {
                    panic!("request {round}: no answer with the log unread: {e:?}")
                });
            assert_eq!(answer.status(), 200, "request {round}");
        }
    }

    /// Sends `count` requests one after another to `/health` with the
    /// extension method of `X`s ([`long_method`]), which the route does
    /// not take, and asserts each is refused with 405 within [`STALL`]:
    /// each logs a line of about 8 KiB.
    async fn long_lines(&self, s: &Setup, count: usize) {
        let client = self.client(s);
        let url = self.url("/health");
        let method = long_method('X');
        for round in 0..count {
            let answer = client
                .request(method.clone(), &url)
                .send()
                .await
                .unwrap_or_else(|e| {
                    panic!("request {round}: no answer with the log unread: {e:?}")
                });
            assert_eq!(answer.status(), 405, "request {round}");
        }
    }

    /// Reads the held stderr again, on a thread of its own: the lines it
    /// reads, as they come.
    fn read_again(self) -> (Running, SocketAddr, Receiver<String>) {
        let Held {
            mut running,
            addr,
            reader,
        } = self;
        let (line_tx, lines) = std::sync::mpsc::channel();
        running.1 = Some(Joined::spawn(move || {
            use std::io::BufRead;
            for line in reader.lines().map_while(Result::ok) {
                if line_tx.send(line).is_err() {
                    break;
                }
            }
        }));
        (running, addr, lines)
    }
}

/// The count a `log lines dropped` line names, if `line` is one.
fn dropped_count(line: &str) -> Option<u64> {
    let (_, rest) = line.split_once("vcon-server: ")?;
    let (count, rest) = rest.split_once(' ')?;
    (rest.starts_with("log line dropped") || rest.starts_with("log lines dropped"))
        .then(|| count.parse().ok())
        .flatten()
}

/// The lines `lines` gives until none comes for `quiet`, at most `within`.
fn lines_until_quiet(lines: &Receiver<String>, quiet: Duration, within: Duration) -> Vec<String> {
    let deadline = Instant::now() + within;
    let mut out = Vec::new();
    while let Ok(line) =
        lines.recv_timeout(quiet.min(deadline.saturating_duration_since(Instant::now())))
    {
        out.push(line);
        if Instant::now() >= deadline {
            break;
        }
    }
    out
}

/// The writing end of a pipe that is full, and its reading end, held open
/// and never read: a write to it waits.
fn full_pipe() -> (std::io::PipeReader, std::io::PipeWriter) {
    use std::io::Write;
    let (reader, mut writer) = std::io::pipe().expect("a pipe");
    let flags = fcntl_getfl(&writer).expect("the pipe's flags are read");
    fcntl_setfl(&writer, flags | OFlags::NONBLOCK)
        .expect("the pipe is made non-blocking to fill it");
    let chunk = [b'x'; 4096];
    let mut filled = 0usize;
    loop {
        match writer.write(&chunk) {
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(e) => panic!("the pipe is filled: {e}"),
        }
        assert!(filled < 64 << 20, "a pipe fills before 64 MiB");
    }
    // The child gets a blocking pipe, as a shell gives.
    fcntl_setfl(&writer, flags).expect("the pipe is made blocking again");
    assert!(filled > 0, "the pipe took bytes before it was full");
    (reader, writer)
}

/// How long the binary waits at exit for its last stderr lines.
const DRAIN: Duration = vcon_server::stderr::EXIT_DRAIN;

/// Runs `command` with a stderr pipe that is full and never read: its exit
/// status, or a panic after 20 s. A process whose last line waits for the
/// pipe waits [`DRAIN`] for it, so the run takes at least that; the child
/// cannot be watched waiting (it is not dumpable, so /proc hides its
/// threads' state), and this lower bound is what shows the wait.
fn status_with_stderr_full(mut command: Command) -> std::process::ExitStatus {
    let (reader, writer) = full_pipe();
    let began = Instant::now();
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::from(writer))
        .spawn()
        .expect("starts");
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait") {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the command did not end with its stderr full");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(reader);
    assert!(
        began.elapsed() >= DRAIN,
        "the command waited for its last line before it exited: {:?}",
        began.elapsed()
    );
    status
}

// Success.

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_is_never_read_answers_2000_requests() {
    // Each request logs a line, so the pipe is full long before the last.
    let s = setup();
    let held = start_then_hold_stderr(serve(&s));
    held.health(&s, 0, 2000).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_is_never_read_answers_requests_at_once() {
    let s = setup();
    let held = Arc::new(start_then_hold_stderr(serve(&s)));
    let s = Arc::new(s);
    let mut tasks = Vec::new();
    for task in 0..8 {
        let (held, s) = (held.clone(), s.clone());
        tasks.push(tokio::spawn(async move {
            held.health(&s, task * 250, 250).await;
        }));
    }
    for task in tasks {
        task.await.expect("each task's requests are answered");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_is_never_read_stores_and_reads_a_vcon() {
    let s = setup();
    let held = start_then_hold_stderr(serve(&s));
    held.health(&s, 0, 1000).await;
    let client = held.client(&s);
    let body = std::fs::read_to_string(format!(
        "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("A.4")
    // A.4 has no `vcon` member, which the server asks for.
    .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
    .into_bytes();
    let stored = client
        .post(held.url("/vcons"))
        .bearer_auth(&s.token)
        .header("content-type", "application/vcon")
        .body(body.clone())
        .send()
        .await
        .expect("an answer to the store with the log unread");
    assert_eq!(stored.status(), 201, "stored");
    let read = client
        .get(held.url(&format!("/vcons/{UUID}")))
        .bearer_auth(&s.token)
        .send()
        .await
        .expect("an answer to the read with the log unread");
    assert_eq!(read.status(), 200, "read");
    assert_eq!(
        read.bytes().await.expect("a body").as_ref(),
        body.as_slice(),
        "the bytes stored"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_that_reads_again_is_told_how_many_lines_were_dropped() {
    let s = setup();
    let held = start_then_hold_stderr(serve(&s));
    held.long_lines(&s, OVERFLOW).await;
    let (_running, _addr, lines) = held.read_again();
    let read = lines_until_quiet(&lines, Duration::from_secs(2), Duration::from_secs(20));
    let dropped: Vec<u64> = read.iter().filter_map(|l| dropped_count(l)).collect();
    assert!(
        !dropped.is_empty(),
        "a line counts the lines dropped: {:?}",
        read.last()
    );
    assert!(
        dropped.iter().all(|&n| n > 0),
        "each count is of at least one line: {dropped:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lines_read_and_the_lines_counted_add_up_to_every_request() {
    // Each request logs one line: each is read or counted.
    let s = setup();
    let held = start_then_hold_stderr(serve(&s));
    held.long_lines(&s, OVERFLOW).await;
    let (_running, _addr, lines) = held.read_again();
    let read = lines_until_quiet(&lines, Duration::from_secs(2), Duration::from_secs(20));
    let field = long_method_field('X');
    let requests = read.iter().filter(|l| l.contains(&field)).count();
    let dropped: u64 = read.iter().filter_map(|l| dropped_count(l)).sum();
    assert!(dropped > 0, "the queue overflowed: {requests} read");
    assert!(requests < OVERFLOW, "no request line twice: {requests}");
    assert!(
        requests as u64 + dropped >= OVERFLOW as u64,
        "every request's line is read or counted: {requests} read, {dropped} dropped"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lines_written_after_the_reader_reads_again_reach_it() {
    let s = setup();
    let held = start_then_hold_stderr(serve(&s));
    held.long_lines(&s, OVERFLOW).await;
    let (_running, addr, lines) = held.read_again();
    let _ = lines_until_quiet(&lines, Duration::from_secs(2), Duration::from_secs(20));
    // A line of about 8 KiB, as long as each line that filled the queue:
    // it fits only in the room the written lines gave back, not in what
    // the full queue had left over.
    let client = client_at(&s, addr);
    let answer = client
        .request(long_method('Y'), url_at(addr, "/health"))
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 405, "refused, and logged");
    let next = lines_until_quiet(&lines, Duration::from_secs(5), Duration::from_secs(20));
    let field = long_method_field('Y');
    assert!(
        next.iter().any(|l| l.contains(&field)),
        "the new request's line is read: {} lines, the last {:?}",
        next.len(),
        next.last().map(|l| &l[..l.len().min(200)])
    );
}

// Failure.

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_is_never_read_refuses_a_wrong_key_with_401() {
    let s = setup();
    let held = start_then_hold_stderr(serve(&s));
    held.health(&s, 0, 1000).await;
    let answer = held
        .client(&s)
        .get(held.url("/health"))
        .bearer_auth("not-a-key")
        .send()
        .await
        .expect("an answer with the log unread");
    assert_eq!(answer.status(), 401, "refused");
}

#[test]
fn a_command_refused_with_its_stderr_full_exits_1() {
    let s = setup();
    std::fs::remove_file(&s.master_key).expect("the master key taken away");
    let mut command = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
    command.arg("check").arg("--config").arg(&s.config);
    let status = status_with_stderr_full(command);
    assert_eq!(status.code(), Some(1), "refused with exit 1: {status:?}");
}

#[test]
fn serve_refused_with_its_stderr_full_exits_1() {
    let s = setup();
    std::fs::remove_file(&s.master_key).expect("the master key taken away");
    let status = status_with_stderr_full(serve(&s));
    assert_eq!(status.code(), Some(1), "refused with exit 1: {status:?}");
}

// Edge.

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_is_never_read_stops_on_sigterm() {
    let s = setup();
    let mut held = start_then_hold_stderr(serve(&s));
    held.health(&s, 0, 1000).await;
    let status = terminate(&mut held.running);
    assert_eq!(status.code(), Some(0), "an orderly stop: {status:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_stopped_after_its_reader_reads_again_logs_stopped() {
    let s = setup();
    let held = start_then_hold_stderr(serve(&s));
    held.health(&s, 0, 1000).await;
    let (mut running, _addr, lines) = held.read_again();
    let _ = lines_until_quiet(&lines, Duration::from_secs(2), Duration::from_secs(20));
    let status = terminate(&mut running);
    assert_eq!(status.code(), Some(0), "an orderly stop: {status:?}");
    let rest = lines_until_quiet(&lines, Duration::from_secs(2), Duration::from_secs(20));
    assert!(
        rest.iter().any(|l| l.ends_with("stopped")),
        "the stopped line reaches the reader: {rest:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_stderr_was_never_full_drops_nothing() {
    let s = setup();
    let held = start_then_hold_stderr(serve(&s));
    held.health(&s, 0, 20).await;
    let (_running, _addr, lines) = held.read_again();
    let read = lines_until_quiet(&lines, Duration::from_secs(2), Duration::from_secs(20));
    assert_eq!(
        read.iter().filter(|l| l.contains("route=/health")).count(),
        20,
        "every request's line: {read:?}"
    );
    assert!(
        read.iter().all(|l| dropped_count(l).is_none()),
        "nothing dropped: {read:?}"
    );
}

/// Starts a server and sends it `signal` as soon as its serving line is
/// read, `rounds` times over; each must stop as it does on a signal that
/// comes later: cleanly, with exit status 0.
fn stops_cleanly_on_a_signal_at_the_serving_line(signal: Signal, rounds: usize) {
    for round in 0..rounds {
        let s = setup();
        let mut started = start(serve(&s));
        send(&started.running, signal);
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            if let Some(status) = started.running.0.try_wait().expect("wait") {
                break status;
            }
            assert!(Instant::now() < deadline, "serve did not stop");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(
            status.success(),
            "round {round}: a signal at the serving line is an orderly stop, not {status:?}"
        );
    }
}

/// The serving line says the server can be stopped as well as reached: a
/// supervisor that stops it the moment it reads the line gets an orderly
/// stop.
#[test]
fn a_sigterm_at_the_serving_line_stops_cleanly() {
    stops_cleanly_on_a_signal_at_the_serving_line(Signal::TERM, 8);
}

#[test]
fn a_sigint_at_the_serving_line_stops_cleanly() {
    stops_cleanly_on_a_signal_at_the_serving_line(Signal::INT, 8);
}

/// The target of the notice on recording law, which only its line has.
const RECORDING_LAW: &str = "vcon_server::recording_law";

/// Runs a `serve` with both of its streams piped, stops it with SIGTERM
/// once it has logged its `serving` line, and returns everything it wrote:
/// its standard output, and its standard error line by line.
fn served_then_stopped(mut command: Command) -> (String, Vec<String>) {
    use std::io::{BufRead, Read};
    let mut running = Running(
        command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starts"),
        None,
    );
    let mut reader = std::io::BufReader::new(running.0.stderr.take().expect("piped"));
    let mut lines = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).expect("reads stderr");
        assert_ne!(read, 0, "serve ended before its serving line: {lines:?}");
        lines.push(line.trim_end().to_owned());
        if bound(&line).is_some() {
            break;
        }
    }
    send(&running, Signal::TERM);
    // The lines after `serving`, to the end: the server's exit ends the pipe.
    lines.extend(reader.lines().map_while(Result::ok));
    let mut stdout = String::new();
    running
        .0
        .stdout
        .take()
        .expect("piped")
        .read_to_string(&mut stdout)
        .expect("reads stdout");
    let status = running.0.wait().expect("wait");
    assert!(status.success(), "an orderly stop: {status:?}: {lines:?}");
    (stdout, lines)
}

/// `s`'s configuration with `table` added at its end.
fn with_table(s: &Setup, table: &str) {
    let mut text = std::fs::read_to_string(&s.config).expect("read the configuration");
    text.push_str(table);
    std::fs::write(&s.config, text).expect("write the configuration");
}

/// Whoever runs the server is told, where they read, that recording and
/// keeping conversations is regulated and theirs to determine: one WARN
/// line a start, on standard error, after the `serving` line.
#[test]
fn a_start_warns_once_on_stderr_that_recording_is_regulated() {
    let s = setup();
    let (stdout, lines) = served_then_stopped(serve(&s));
    let notices: Vec<&String> = lines.iter().filter(|l| l.contains(RECORDING_LAW)).collect();
    assert_eq!(notices.len(), 1, "one line of the notice: {lines:?}");
    let notice = notices[0];
    assert!(notice.contains(" WARN "), "a warning: {notice}");
    for words in [
        "you are responsible for determining",
        "https://vcon-server.com/docs/recording-law/",
        "not legal advice",
        "recording_law.acknowledged = true",
        "does not make a recording lawful",
    ] {
        assert!(
            notice.contains(words),
            "the notice says {words:?}: {notice}"
        );
    }
    let serving = lines.iter().position(|l| bound(l).is_some());
    let at = lines.iter().position(|l| l.contains(RECORDING_LAW));
    assert!(serving < at, "after the serving line: {lines:?}");
    assert_eq!(stdout, "", "nothing on standard output");
}

#[test]
fn a_start_warns_once_while_no_anchor_file_is_set() {
    let notices = |lines: &[String]| {
        lines
            .iter()
            .filter(|l| l.contains("audit.anchor.file is not set"))
            .count()
    };
    let s = setup();
    let (_, lines) = served_then_stopped(serve(&s));
    assert_eq!(notices(&lines), 1, "one line without it: {lines:?}");
    let outside = tempfile::tempdir().expect("temp dir");
    let file = outside.path().join("anchor.log");
    with_table(
        &s,
        &format!("\n[audit.anchor]\nfile = \"{}\"\n", file.display()),
    );
    let (_, lines) = served_then_stopped(serve(&s));
    assert_eq!(notices(&lines), 0, "none with it: {lines:?}");
}

#[test]
fn a_start_whose_configuration_acknowledges_the_notice_is_not_warned() {
    let s = setup();
    with_table(&s, "\n[recording_law]\nacknowledged = true\n");
    let (stdout, lines) = served_then_stopped(serve(&s));
    assert!(
        lines.iter().any(|l| l.contains("stopped")),
        "it served and stopped: {lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("recording")),
        "no line names recording law: {lines:?}"
    );
    assert_eq!(stdout, "", "nothing on standard output");
}

#[test]
fn acknowledged_set_to_false_is_warned_as_no_setting_is() {
    let s = setup();
    with_table(&s, "\n[recording_law]\nacknowledged = false\n");
    let (_, lines) = served_then_stopped(serve(&s));
    let notices = lines.iter().filter(|l| l.contains(RECORDING_LAW)).count();
    assert_eq!(notices, 1, "one line of the notice: {lines:?}");
}

/// A command that starts no server stores nothing: it logs no notice.
#[test]
fn a_command_that_starts_no_server_logs_no_notice() {
    let s = setup();
    let output = Command::new(env!("CARGO_BIN_EXE_vcon-server"))
        .args(["tenant", "list", "--config"])
        .arg(&s.config)
        .output()
        .expect("runs");
    assert!(output.status.success(), "tenant list: {output:?}");
    assert!(
        !stderr(&output).contains("recording"),
        "no notice from a command: {}",
        stderr(&output)
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("recording"),
        "nor in what it prints: {output:?}"
    );
}

#[test]
fn the_help_of_serve_says_who_is_responsible_and_names_the_page() {
    for flag in ["--help", "-h"] {
        let output = Command::new(env!("CARGO_BIN_EXE_vcon-server"))
            .args(["serve", flag])
            .output()
            .expect("runs");
        assert!(output.status.success(), "serve {flag}: {output:?}");
        let help = String::from_utf8_lossy(&output.stdout);
        for words in [
            "Recording conversations and keeping them is regulated.",
            "https://vcon-server.com/docs/recording-law/",
            "recording_law.acknowledged = true",
            "not make a recording lawful",
        ] {
            assert!(help.contains(words), "serve {flag} says {words:?}: {help}");
        }
    }
}

/// The connection limits come from the configuration: with a handshake
/// limit of one second, a connection that sends nothing is closed after
/// about a second, where the default keeps it ten.
#[test]
fn serve_closes_a_silent_connection_at_the_configured_handshake_limit() {
    use std::io::Read;
    let s = setup();
    let text = std::fs::read_to_string(&s.config)
        .expect("read")
        .replace("read = 30\n", "read = 30\nhandshake = 1\n");
    assert!(text.contains("handshake = 1"), "the key was written");
    std::fs::write(&s.config, text).expect("write");
    let started = start(serve(&s));
    let mut silent = std::net::TcpStream::connect(started.addr).expect("connects");
    silent
        .set_read_timeout(Some(Duration::from_secs(8)))
        .expect("a read limit");
    let begun = Instant::now();
    let mut sink = [0; 16];
    // Closed is a read of nothing, or a reset; still open is a timeout.
    let closed = match silent.read(&mut sink) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => !matches!(
            e.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
    };
    assert!(
        closed,
        "closed within 8 seconds, before the default's 10: {:?}",
        begun.elapsed()
    );
    assert!(
        begun.elapsed() >= Duration::from_millis(900),
        "not before the limit: {:?}",
        begun.elapsed()
    );
}

/// The most connections at once comes from the configuration: with one
/// place, a silent connection holds it, and a request is answered only
/// once the handshake limit of two seconds has closed that connection.
#[tokio::test(flavor = "multi_thread")]
async fn serve_holds_as_many_connections_at_once_as_the_configuration_says() {
    let s = setup();
    let text = std::fs::read_to_string(&s.config)
        .expect("read")
        .replace("[limits]\n", "[limits]\nconnections = 1\n")
        .replace("read = 30\n", "read = 30\nhandshake = 2\n");
    assert!(text.contains("connections = 1"), "the key was written");
    assert!(text.contains("handshake = 2"), "the key was written");
    std::fs::write(&s.config, text).expect("write");
    let mut started = start(serve(&s));
    let _silent = std::net::TcpStream::connect(started.addr).expect("connects");
    // The listener has taken the silent connection once it finds its one
    // place held, which it logs.
    started
        .line_with("the listener is full", Duration::from_secs(10))
        .expect("the silent connection holds the one place");
    let begun = Instant::now();
    let answer = started
        .client(&s)
        .get(started.url("/key"))
        .bearer_auth(&s.token)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .expect("an answer once the place is free");
    assert_eq!(answer.status(), 200, "served");
    assert!(
        begun.elapsed() >= Duration::from_millis(1200),
        "it waited for the one place: {:?}",
        begun.elapsed()
    );
}

/// `setup`, with `limits` written at the head of the `[limits]` table and
/// `timeouts` at the head of `[limits.timeouts]`.
fn setup_with_limits(limits: &str, timeouts: &str) -> Setup {
    let s = setup();
    let text = std::fs::read_to_string(&s.config)
        .expect("read")
        .replace("[limits]\n", &format!("[limits]\n{limits}"))
        .replace("read = 30\n", &format!("read = 30\n{timeouts}"));
    assert!(text.contains(limits), "the [limits] keys were written");
    assert!(text.contains(timeouts), "the timeouts were written");
    std::fs::write(&s.config, text).expect("write");
    s
}

/// A unit with `Type=notify` is started when the server says so.
#[test]
fn the_service_manager_is_told_once_the_server_serves_and_not_of_a_start_that_failed() {
    let s = setup();
    let told = s.dir.path().join("notify");
    let socket = std::os::unix::net::UnixDatagram::bind(&told).expect("a socket");
    let mut bytes = [0; 64];

    let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let text = std::fs::read_to_string(&s.config).expect("read");
    let address = format!("listen = \"{}\"", taken.local_addr().expect("addr"));
    let in_use = text.replacen("listen = \"127.0.0.1:0\"", &address, 1);
    assert_ne!(in_use, text, "the address was changed");
    std::fs::write(&s.config, in_use).expect("write");
    let mut command = serve(&s);
    command.env("NOTIFY_SOCKET", &told);
    refused(command);
    socket.set_nonblocking(true).expect("does not wait");
    let nothing = socket.recv(&mut bytes).expect_err("nothing was told");
    assert_eq!(nothing.kind(), std::io::ErrorKind::WouldBlock, "{nothing}");

    std::fs::write(&s.config, text).expect("write");
    let mut command = serve(&s);
    command.env("NOTIFY_SOCKET", &told);
    let _started = start(command);
    socket.set_nonblocking(false).expect("waits");
    socket
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("a limit");
    let read = socket.recv(&mut bytes).expect("told");
    assert_eq!(&bytes[..read], b"READY=1", "that it serves");
}

/// The idle limit comes from the configuration. With one place and an
/// idle limit of one second, a client that keeps its connection after its
/// answer holds the place, and a second client is answered once the idle
/// limit has closed that connection: well inside the 15 seconds it waits,
/// where the default of 120 seconds would leave it without an answer.
async fn an_idle_connection_gives_its_place_up(http1: bool) {
    let s = setup_with_limits("connections = 1\n", "idle = 1\n");
    let started = start(serve(&s));
    let client = |http1: bool| {
        let builder = reqwest::Client::builder()
            .tls_certs_only([reqwest::Certificate::from_pem(s.pem.as_bytes()).expect("pem")])
            .resolve("localhost", started.addr)
            .no_proxy()
            .timeout(Duration::from_secs(15));
        if http1 { builder.http1_only() } else { builder }
            .build()
            .expect("a client")
    };
    let keeps = client(http1);
    let first = keeps
        .get(started.url("/key"))
        .bearer_auth(&s.token)
        .send()
        .await
        .expect("an answer");
    assert_eq!(first.status(), 200, "the first client is served");
    let version = first.version();
    assert_eq!(
        version == reqwest::Version::HTTP_11,
        http1,
        "the protocol asked for: {version:?}"
    );
    drop(first.bytes().await);
    // `keeps` is alive, and its connection with it.
    let begun = Instant::now();
    let second = client(http1)
        .get(started.url("/key"))
        .bearer_auth(&s.token)
        .send()
        .await
        .expect("an answer once the idle connection was closed");
    assert_eq!(second.status(), 200, "the second client is served");
    assert!(
        begun.elapsed() >= Duration::from_millis(500),
        "it waited for the place the idle connection held: {:?}",
        begun.elapsed()
    );
    // The client whose connection was closed opens another and is served.
    let again = keeps
        .get(started.url("/key"))
        .bearer_auth(&s.token)
        .send()
        .await
        .expect("an answer on a new connection");
    assert_eq!(again.status(), 200, "served after the close");
}

#[tokio::test(flavor = "multi_thread")]
async fn serve_closes_an_idle_http2_connection_at_the_configured_idle_limit() {
    an_idle_connection_gives_its_place_up(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn serve_closes_an_idle_http1_connection_at_the_configured_idle_limit() {
    an_idle_connection_gives_its_place_up(true).await;
}

/// The `listener_full` records of the admin log, as `audit export` writes
/// them beside the running server.
fn listener_full_records(s: &Setup) -> Vec<serde_json::Value> {
    String::from_utf8(beside(s, &["audit", "export", "--admin"]))
        .expect("text")
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("JSON"))
        .filter(|record| record["action"] == "listener_full")
        .collect()
}

/// [`listener_full_records`], once they say `listener` was full `times`
/// times or more, or as they are after ten seconds: the server writes a
/// count off the listener's task, a moment after the listener filled.
fn listener_full_records_at(s: &Setup, listener: &str, times: u64) -> Vec<serde_json::Value> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let records = listener_full_records(s);
        if times_full(&records, listener) >= times || Instant::now() >= deadline {
            return records;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// How many times the records say `listener` was full.
fn times_full(records: &[serde_json::Value], listener: &str) -> u64 {
    records
        .iter()
        .filter(|record| record["target"] == listener)
        .map(|record| record["count"].as_u64().expect("a count"))
        .sum()
}

/// A full listener can be seen: one warning in the log, however often it
/// fills inside a minute, and each time counted in the admin log.
#[tokio::test(flavor = "multi_thread")]
async fn serve_logs_a_full_listener_once_and_counts_each_time() {
    let s = setup_with_limits("connections = 1\n", "handshake = 1\n");
    let mut started = start(serve(&s));
    assert_eq!(
        listener_full_records(&s),
        Vec::<serde_json::Value>::new(),
        "nothing before a connection"
    );
    // One connection fills a listener of one place.
    let silent = std::net::TcpStream::connect(started.addr).expect("connects");
    let line = started
        .line_with("the listener is full", Duration::from_secs(10))
        .expect("a warning that the listener is full");
    assert!(
        line.contains(
            " WARN vcon_server::api::listen: the listener is full: it holds \
             limits.connections connections and takes no more until one ends listener="
        ),
        "the line the configuration page shows: {line}"
    );
    assert!(
        line.ends_with(" connections=1"),
        "the limit comes last: {line}"
    );
    assert!(line.contains("connections=1"), "the limit: {line}");
    assert!(
        line.contains(&format!("listener={}", started.addr)),
        "the listener's address: {line}"
    );
    assert!(
        !line.contains(&silent.local_addr().expect("an address").to_string()),
        "no caller's address: {line}"
    );
    drop(silent);
    // Each request is a connection that fills the listener again.
    for n in 0..3 {
        let answer = started
            .client(&s)
            .get(started.url("/key"))
            .bearer_auth(&s.token)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .expect("an answer");
        assert_eq!(answer.status(), 200, "request {n}");
    }
    let records = listener_full_records_at(&s, "listen", 4);
    assert!(
        times_full(&records, "listen") >= 4,
        "the silent connection and three requests: {records:?}"
    );
    for record in &records {
        assert_eq!(record["actor"], "", "no caller: {record}");
        assert!(
            record["status"].is_null(),
            "no status, since no request was answered: {record}"
        );
        assert_eq!(record["target"], "listen", "the listener's key: {record}");
    }
    assert_eq!(
        started.line_with("the listener is full", Duration::from_secs(1)),
        None,
        "one line a minute, though it filled four times"
    );
}

/// A server whose listener is never full says nothing of it.
#[tokio::test(flavor = "multi_thread")]
async fn serve_neither_logs_nor_counts_a_listener_that_is_not_full() {
    let s = setup();
    let mut started = start(serve(&s));
    for n in 0..3 {
        let answer = started
            .client(&s)
            .get(started.url("/key"))
            .bearer_auth(&s.token)
            .send()
            .await
            .expect("an answer");
        assert_eq!(answer.status(), 200, "request {n}");
    }
    assert_eq!(
        listener_full_records(&s),
        Vec::<serde_json::Value>::new(),
        "512 places, three connections"
    );
    assert_eq!(
        started.line_with("the listener is full", Duration::from_secs(1)),
        None,
        "no warning"
    );
}

/// A key of the tenant's administrator, made while no server runs.
fn administrator(s: &Setup) -> String {
    let tenants = Tenants::open(
        &s.data,
        Key::load_master(&s.master_key).expect("the master key"),
        Arc::new(OsFs),
        Arc::new(SystemClock),
    )
    .expect("opens");
    tenants
        .create_key(
            Actor::Cli,
            Some(s.tenant),
            Scopes::of(&[Scope::TenantAdmin]),
            "admin",
        )
        .expect("a key")
        .token
}

/// The status a served `POST /tenant/keys` answers to a body that asks
/// for a key with no expiry.
async fn no_expiry_status(s: &Setup, admin: &str) -> u16 {
    let started = start(serve(s));
    started
        .client(s)
        .post(started.url("/tenant/keys"))
        .bearer_auth(admin)
        .json(&serde_json::json!({"scopes": ["read"], "label": "forever", "no_expiry": true}))
        .send()
        .await
        .expect("an answer")
        .status()
        .as_u16()
}

/// `keys.no_expiry` reaches the served API: without the key a key with no
/// expiry is made, and with `false` the same request is refused.
#[tokio::test(flavor = "multi_thread")]
async fn serve_refuses_a_key_with_no_expiry_only_where_the_configuration_says_so() {
    let s = setup();
    let admin = administrator(&s);
    assert_eq!(no_expiry_status(&s, &admin).await, 201, "by default");
    let mut text = std::fs::read_to_string(&s.config).expect("the configuration");
    text.push_str("\n[keys]\nno_expiry = false\n");
    std::fs::write(&s.config, text).expect("written");
    assert_eq!(
        no_expiry_status(&s, &admin).await,
        422,
        "with keys.no_expiry = false"
    );
}

/// A key made before keys had an expiry has none in server.sqlite, and a
/// served request by it is accepted and leaves its last-used time.
#[tokio::test(flavor = "multi_thread")]
async fn serve_accepts_a_key_with_no_expiry_and_writes_when_it_was_last_used() {
    let s = setup();
    let conn = server_sqlite(&s);
    conn.execute("UPDATE api_key SET expires_at = NULL", [])
        .expect("the key as release 0.4.3 left it");
    drop(conn);
    let started = start(serve(&s));
    let answer = started
        .client(&s)
        .get(started.url("/key"))
        .bearer_auth(&s.token)
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 200, "a key with no expiry is accepted");
    drop(started);
    let used: Option<i64> = server_sqlite(&s)
        .query_row("SELECT last_used_at FROM api_key", [], |r| r.get(0))
        .expect("the key's row");
    let used = used.expect("a last-used time");
    assert_eq!(used % 60_000_000_000, 0, "the start of a minute");
}

#[test]
fn a_wrong_master_key_stops_the_start() {
    let s = setup();
    random_key_file(&s.master_key);
    let output = refused(serve(&s));
    // Not "the master key cannot be read", which is a key file that is
    // missing or of the wrong size.
    assert!(
        stderr(&output).contains("the master key is not the one server.sqlite was made under"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_master_key_other_users_may_read_stops_the_start_and_names_the_fix() {
    let s = setup();
    chmod(&s.master_key, 0o644);
    let text = stderr(&refused(serve(&s)));
    let path = s.master_key.display();
    assert!(
        text.contains(&format!("the master key cannot be read: master_key {path}: other users may read or change the file (mode 0644); run `chmod 600 {path}`")),
        "{text}"
    );
}

#[test]
fn a_tls_key_other_users_may_read_stops_the_start_and_names_the_fix() {
    let s = setup();
    chmod(&s.tls_key, 0o644);
    let text = stderr(&refused(serve(&s)));
    let path = s.tls_key.display();
    assert!(
        text.contains(&format!("the TLS certificate or key cannot be used: tls.key {path}: other users may read or change the file (mode 0644); run `chmod 600 {path}`")),
        "{text}"
    );
}

#[test]
fn a_tls_key_its_group_may_read_serves() {
    let s = setup();
    chmod(&s.tls_key, 0o640);
    let _running = start(serve(&s));
}

#[test]
fn a_configuration_error_stops_the_start_and_names_the_key() {
    let s = setup();
    let text = std::fs::read_to_string(&s.config).expect("read");
    let without_listen: String = text
        .lines()
        .filter(|l| !l.starts_with("listen"))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&s.config, without_listen).expect("write");
    let output = refused(serve(&s));
    assert!(stderr(&output).contains("`listen`"), "{}", stderr(&output));
}

#[test]
fn mlock_memory_that_cannot_be_locked_stops_the_start() {
    let s = setup();
    let mut command = serve(&s);
    let limit_locked_memory = || {
        let small = Rlimit {
            current: Some(64 * 1024),
            maximum: Some(64 * 1024),
        };
        Ok(setrlimit(Resource::Memlock, small)?)
    };
    // SAFETY: the closure runs in the child between fork and exec, where
    // only async-signal-safe calls may be made; its one call is one system
    // call, which takes no lock and allocates nothing.
    unsafe {
        command.pre_exec(limit_locked_memory);
    }
    let output = refused(command);
    // Not "the data directory cannot be locked", the other refusal that
    // speaks of a lock. A limit above zero but too small is ENOMEM
    // (mlockall(2)), the line getting-started.md shows.
    assert!(
        stderr(&output).contains(
            "vcon-server: memory cannot be locked: Cannot allocate memory (os error 12); \
             allow it, for example LimitMEMLOCK=infinity"
        ),
        "{}",
        stderr(&output)
    );
    let _ = &s.dir;
}

/// server.sqlite opened directly, to put the registry in a state no
/// command would leave it in.
fn server_sqlite(s: &Setup) -> rusqlite::Connection {
    let master = Key::load_master(&s.master_key).expect("the master key");
    vcon_server::catalog::open(
        &s.data.join("server.sqlite"),
        &vcon_server::envelope::catalog_key(&master).expect("catalog key"),
        "",
    )
    .expect("opens")
}

#[test]
fn serve_refuses_while_a_key_rotation_is_stopped_part_way() {
    let s = setup();
    server_sqlite(&s)
        .execute(
            "UPDATE tenant SET pending_wrapped_tenant_key = wrapped_tenant_key",
            [],
        )
        .expect("a pending key");
    let output = refused(serve(&s));
    assert!(
        stderr(&output).contains("key rotation"),
        "{}",
        stderr(&output)
    );
    assert!(
        stderr(&output).contains("vcon-server check"),
        "{}",
        stderr(&output)
    );
    assert!(
        !stderr(&output).contains(&s.tenant.to_string()),
        "no tenant id in the log"
    );
}

#[test]
fn serve_refuses_a_tenant_key_wrapped_under_another_key() {
    let s = setup();
    server_sqlite(&s)
        .execute("UPDATE tenant SET wrapped_tenant_key = randomblob(61)", [])
        .expect("a foreign wrap");
    let output = refused(serve(&s));
    assert_eq!(
        stderr(&output),
        "vcon-server: 1 tenant key(s) do not unwrap under the master key; \
         vcon-server check names the tenants\n",
        "the one tenant key wrapped under another key is counted, and no tenant is named"
    );
}

#[test]
fn serve_warns_when_key_rotation_is_overdue() {
    // The tenant and its key made 32 days ago, and a purge 31 days ago:
    // older than rotation_warn (30 days), with no rotation since.
    const DAY: Duration = Duration::from_secs(86_400);
    let s = setup_on(Arc::new(Behind(32 * DAY)));
    assert_eq!(
        std::fs::read_to_string(&s.config)
            .expect("configuration")
            .matches("rotation_warn = 2592000")
            .count(),
        1,
        "rotation_warn is 30 days"
    );
    let tenants = registry_on(&s, Arc::new(Behind(31 * DAY)));
    let store = tenants.store(s.tenant).expect("its store");
    let body = std::fs::read_to_string(format!(
        "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("A.4")
    // A.4 has no `vcon` member, which the server asks for.
    .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
    .into_bytes();
    let found = vcon::read::inspect(
        &body,
        Some("application/vcon"),
        &vcon::read::Limits::new(1 << 20),
        &Default::default(),
    )
    .expect("a valid vCon");
    let caller = Caller { key: KeyId([7; 8]) };
    store.create(&caller, &found, &body).expect("stored");
    store
        .delete(&caller, found.uuid, Retention::Days(0))
        .expect("deleted and purged");
    drop(store);
    drop(tenants);
    let warned = start(serve(&s))
        .line_with("key rotation overdue", Duration::from_secs(20))
        .expect("serve warned of no overdue rotation");
    assert!(warned.contains("WARN"), "{warned}");
    let fields: Vec<&str> = warned.split_whitespace().collect();
    for field in ["tenants_with_purges=1", "purges=1", "removals=0"] {
        assert!(fields.contains(&field), "{field}: {warned}");
    }
    assert!(
        !warned.contains(&s.tenant.to_string()),
        "no tenant id: {warned}"
    );
}

/// The registry of `s`'s data directory, opened as `serve` opens it.
fn registry(s: &Setup) -> Tenants {
    registry_on(s, Arc::new(SystemClock))
}

/// `registry`, on `clock`.
fn registry_on(s: &Setup, clock: Arc<dyn Clock>) -> Tenants {
    Tenants::open(
        &s.data,
        Key::load_master(&s.master_key).expect("the master key"),
        Arc::new(OsFs),
        clock,
    )
    .expect("opens")
}

/// Puts `s`'s tenant's catalog back from a copy taken before one more
/// record and server checkpoint, as an operator who restores that catalog
/// alone from an older backup does: its audit log is then behind the
/// newest server checkpoint.
fn put_the_catalog_back(s: &Setup) {
    let record = |tenants: &Tenants| {
        tenants
            .store(s.tenant)
            .expect("opens")
            .log(&Entry {
                actor: Actor::Cli,
                action: Action::Retention,
                target: None,
                version: None,
                status: NO_ANSWER,
            })
            .expect("recorded");
        let tick = tenants.checkpoint_tick(
            Duration::from_secs(120),
            vcon_server::audit::checkpoint::SignatureScheme::Ed25519,
            None,
            &|| false,
        );
        assert!(tick.line.is_some(), "a server checkpoint is made");
    };
    let dir = s.data.join("tenants").join(s.tenant.to_string());
    let catalog = || {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .expect("list")
            .map(|e| e.expect("entry").path())
            .filter(|p| p.to_string_lossy().contains("catalog.sqlite"))
            .collect();
        files.sort();
        files
    };
    record(&registry(s));
    let old: Vec<(PathBuf, Vec<u8>)> = catalog()
        .into_iter()
        .map(|p| {
            let bytes = std::fs::read(&p).expect("read");
            (p, bytes)
        })
        .collect();
    record(&registry(s));
    for path in catalog() {
        std::fs::remove_file(path).expect("removed");
    }
    for (path, bytes) in &old {
        std::fs::write(path, bytes).expect("put back");
    }
}

/// A tenant whose catalog was put back from an older copy is refused by
/// the start, and its requests, a write, a read, `GET /key`, the API
/// description and `/mcp`, are answered with the problem that says so,
/// `audit-rolled-back` (503), not `unavailable`; `GET /health` still
/// answers 200. Each refusal is recorded in the admin log, as the tenant's
/// own log is the one put back.
#[tokio::test(flavor = "multi_thread")]
async fn serve_answers_audit_rolled_back_to_a_tenant_put_back_from_an_older_copy() {
    let s = setup();
    put_the_catalog_back(&s);
    let mut started = start(serve(&s));
    assert!(
        started
            .line_with("1 tenant(s) refused", Duration::from_secs(10))
            .is_some(),
        "the start refuses the tenant"
    );
    let client = started.client(&s);
    let body = std::fs::read_to_string(format!(
        "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("A.4")
    // A.4 has no `vcon` member, which the server asks for.
    .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
    .into_bytes();
    let tools_list = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let requests = [
        (
            "create",
            client
                .post(started.url("/vcons"))
                .header("content-type", "application/vcon")
                .body(body),
        ),
        ("read", client.get(started.url(&format!("/vcons/{UUID}")))),
        ("key_info", client.get(started.url("/key"))),
        ("openapi", client.get(started.url("/openapi.json"))),
        (
            "mcp",
            client
                .post(started.url("/mcp"))
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .body(tools_list.to_string()),
        ),
    ];
    for (action, request) in requests {
        let answer = request
            .bearer_auth(&s.token)
            .send()
            .await
            .expect("an answer");
        let status = answer.status().as_u16();
        let text = answer.text().await.expect("a body");
        let problem: serde_json::Value = serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("{action}: {e}: a problem document: {text}"));
        assert_eq!(
            (status, problem["type"].as_str(), problem["status"].as_u64()),
            (
                503,
                Some("https://vcon-server.com/problems/audit-rolled-back"),
                Some(503)
            ),
            "{action}: {text}"
        );
    }
    // `GET /health` reports the server, which serves: the problem page
    // names it as the one request the refusal leaves alone.
    let health = client
        .get(started.url("/health"))
        .bearer_auth(&s.token)
        .send()
        .await
        .expect("an answer");
    assert_eq!(health.status().as_u16(), 200, "the server is healthy");
    let admin = String::from_utf8(beside(&s, &["audit", "export", "--admin"])).expect("text");
    let refused: Vec<String> = admin
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("JSON"))
        .filter(|record| record["status"] == 503)
        .filter_map(|record| record["action"].as_str().map(str::to_owned))
        .collect();
    for action in ["create", "read", "key_info", "openapi", "mcp"] {
        assert!(
            refused.iter().any(|a| a == action),
            "{action} refused and recorded in the admin log: {refused:?}"
        );
    }
}

/// The objects a crash leaves (a temporary file, and an object no row
/// names) are removed at start, and the server logs how many, with no
/// tenant and no name, so an operator can see that recovery removed
/// something.
#[test]
fn serve_logs_how_many_objects_start_up_recovery_removes() {
    let s = setup();
    let objects = s
        .data
        .join("tenants")
        .join(s.tenant.to_string())
        .join("objects");
    std::fs::create_dir_all(&objects).expect("the objects directory");
    let orphan = VersionId::generate().to_string();
    let temporary = format!("{}.tmp", VersionId::generate());
    for name in [&orphan, &temporary] {
        std::fs::write(objects.join(name), b"left by a crash").expect("plants a leftover");
    }
    let mut started = start(serve(&s));
    let line = started
        .line_with("start-up recovery removed", Duration::from_secs(20))
        .expect("serve logged no start-up recovery removal");
    assert!(
        line.contains("removed=2"),
        "both leftovers are counted: {line}"
    );
    assert!(
        !line.contains(&s.tenant.to_string()) && !line.contains(&orphan),
        "the line names no tenant and no object: {line}"
    );
    let left: Vec<_> = std::fs::read_dir(&objects)
        .expect("reads")
        .map(|e| e.expect("entry").file_name())
        .collect();
    assert!(left.is_empty(), "the leftovers are gone: {left:?}");
}

#[test]
fn serve_purges_what_is_due_when_it_starts() {
    let s = setup();
    // A vCon deleted while seven years applied, then the tenant's period set
    // to zero: due, and waiting for a sweep.
    let tenants = registry(&s);
    let store = tenants.store(s.tenant).expect("its store");
    let body = std::fs::read_to_string(format!(
        "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("A.4")
    // A.4 has no `vcon` member, which the server asks for.
    .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
    .into_bytes();
    let found = vcon::read::inspect(
        &body,
        Some("application/vcon"),
        &vcon::read::Limits::new(1 << 20),
        &Default::default(),
    )
    .expect("a valid vCon");
    let caller = Caller { key: KeyId([7; 8]) };
    store.create(&caller, &found, &body).expect("stored");
    store
        .delete(&caller, found.uuid, Retention::Years(7))
        .expect("deleted");
    tenants
        .set_retention(Actor::Cli, s.tenant, Some(Retention::Days(0)))
        .expect("set");
    drop(store);
    drop(tenants);

    let mut started = start(serve(&s));
    let swept = started
        .line_with("purge sweep", Duration::from_secs(20))
        .expect("serve logged no purge sweep");
    assert!(swept.contains("purged=1"), "{swept}");
    assert!(swept.contains("failed=0"), "{swept}");
    assert!(
        !swept.contains(&s.tenant.to_string()),
        "a sweep logs counts, never a tenant: {swept}"
    );
    assert!(
        started
            .line_with("purge sweep", Duration::from_secs(3))
            .is_none(),
        "no second sweep long before purge_interval (an hour here)"
    );
    drop(started);

    let tenants = registry(&s);
    let counts = tenants
        .store(s.tenant)
        .expect("its store")
        .counts()
        .expect("counts");
    assert_eq!(counts.versions, 0, "the due version is gone");
}

#[test]
fn serve_sweeps_again_once_purge_interval_has_passed() {
    let s = setup();
    let text = std::fs::read_to_string(&s.config).expect("read");
    assert_eq!(text.matches("purge_interval = 3600").count(), 1);
    std::fs::write(
        &s.config,
        text.replace("purge_interval = 3600", "purge_interval = 1"),
    )
    .expect("write");
    let mut started = start(serve(&s));
    let first = started
        .line_with("purge sweep", Duration::from_secs(20))
        .expect("a sweep at start");
    let second = started
        .line_with("purge sweep", Duration::from_secs(10))
        .expect("a second sweep after purge_interval");
    // Each line is stamped when the sweep is logged, at its end; the next
    // sweep starts purge_interval after that.
    let gap = logged_at(&second) - logged_at(&first);
    assert!(
        gap >= time::Duration::SECOND,
        "not before purge_interval: {gap}\n{first}\n{second}"
    );
}

/// The messages of serve's background jobs: none comes before the
/// serving line (scripts/docs_test.py BACKGROUND_LINES lists the same).
const BACKGROUND_LINES: [&str; 4] = [
    "purge sweep",
    "pack run",
    "key rotation overdue",
    "the key rotation backlog could not be read",
];

/// The text of `path`, relative to the repository root.
fn repository_file(path: &str) -> String {
    std::fs::read_to_string(format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR")))
        .unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The pages' lint (scripts/docs_test.py) and these tests name the same
/// background lines, and those are the lines serve's three jobs log.
#[test]
fn the_background_lines_are_the_ones_the_jobs_log() {
    let script = repository_file("scripts/docs_test.py");
    let start = script
        .find("BACKGROUND_LINES = (")
        .expect("docs_test.py has BACKGROUND_LINES");
    let end = start + script[start..].find("\n)").expect("the tuple ends");
    let listed: Vec<&str> = script[start..end]
        .lines()
        .skip(1)
        .map(|l| l.trim().trim_end_matches(',').trim_matches('"'))
        .collect();
    assert_eq!(
        listed, BACKGROUND_LINES,
        "docs_test.py lists the lines these tests check"
    );
    let source = repository_file("crates/vcon-server/src/serve.rs");
    let mut logged = Vec::new();
    for name in [
        "fn pack_while(",
        "pub fn lead_pack(",
        "pub fn sweep_while(",
        "pub fn lead_sweep(",
        "fn warn_if_rotation_overdue(",
    ] {
        let at = source
            .find(&format!("\n{name}"))
            .unwrap_or_else(|| panic!("serve.rs has {name}"));
        let body = &source[at..at + source[at..].find("\n}\n").expect("its end")];
        for (i, _) in body.match_indices("tracing::") {
            // The message is the call's last argument: the string whose
            // closing quote the call's `)` follows.
            let call = &body[i..];
            let close = call
                .match_indices('"')
                .map(|(q, _)| q)
                .find(|&q| call[q + 1..].trim_start().starts_with(')'))
                .expect("the call ends with its message");
            let open = call[..close].rfind('"').expect("the message opens");
            logged.push(call[open + 1..close].to_owned());
        }
    }
    assert_eq!(logged.len(), 6, "the lines the three jobs log: {logged:?}");
    for message in &logged {
        assert!(
            BACKGROUND_LINES.iter().any(|m| message.starts_with(m)),
            "{message:?} is listed in BACKGROUND_LINES"
        );
    }
}

/// The lines `started` wrote before its serving line that a background
/// job logged.
fn background_before_serving(started: &Started) -> Vec<String> {
    started
        .early
        .iter()
        .filter(|l| BACKGROUND_LINES.iter().any(|m| l.contains(m)))
        .cloned()
        .collect()
}

// The order on the real binary. The lib tests (serve/start_tests.rs) hold
// it without timing; on the order before this fix these starts showed the
// sweep's line first only when the scheduler ran the sweep first, as on
// main's run 43745634437, so they are the second, end-to-end check.
#[test]
fn serve_logs_serving_before_the_first_sweep() {
    let s = setup();
    for round in 0..5 {
        let mut started = start(serve(&s));
        assert_eq!(
            background_before_serving(&started),
            Vec::<String>::new(),
            "round {round}: no background line before serving"
        );
        assert!(
            started
                .line_with("purge sweep", Duration::from_secs(20))
                .is_some(),
            "round {round}: the first sweep is logged after serving"
        );
    }
}

#[test]
fn serve_logs_serving_before_the_rotation_warning() {
    const DAY: Duration = Duration::from_secs(86_400);
    let s = setup_on(Arc::new(Behind(32 * DAY)));
    let tenants = registry_on(&s, Arc::new(Behind(31 * DAY)));
    let store = tenants.store(s.tenant).expect("its store");
    let (found, body) = {
        let body = std::fs::read_to_string(format!(
            "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("A.4")
        // A.4 has no `vcon` member, which the server asks for.
        .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
        .into_bytes();
        let found = vcon::read::inspect(
            &body,
            Some("application/vcon"),
            &vcon::read::Limits::new(1 << 20),
            &Default::default(),
        )
        .expect("a valid vCon");
        (found, body)
    };
    let caller = Caller { key: KeyId([7; 8]) };
    store.create(&caller, &found, &body).expect("stored");
    store
        .delete(&caller, found.uuid, Retention::Days(0))
        .expect("deleted and purged");
    drop(store);
    drop(tenants);
    let mut started = start(serve(&s));
    assert_eq!(
        background_before_serving(&started),
        Vec::<String>::new(),
        "no background line before serving"
    );
    assert!(
        started
            .line_with("key rotation overdue", Duration::from_secs(20))
            .is_some(),
        "the warning is logged after serving"
    );
}

/// The time a log line was written, from the timestamp it starts with.
fn logged_at(line: &str) -> OffsetDateTime {
    let stamp = line.split_whitespace().next().expect("a timestamp");
    OffsetDateTime::parse(stamp, &time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|e| panic!("{e}: {line}"))
}

/// Runs a command beside the server and returns what it printed.
fn beside(s: &Setup, args: &[&str]) -> Vec<u8> {
    let output = Command::new(env!("CARGO_BIN_EXE_vcon-server"))
        .args(args)
        .arg("--config")
        .arg(&s.config)
        .output()
        .expect("runs");
    // What the command printed is not shown: `key create` prints a token.
    assert!(
        output.status.success(),
        "{args:?}: {:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn token_of(printed: &[u8]) -> String {
    let made: serde_json::Value = serde_json::from_slice(printed).expect("JSON");
    made["token"].as_str().expect("a token").to_owned()
}

/// Each audit route answers exactly the lines `audit export` writes for
/// the same records, read from the running server and the command line.
#[tokio::test(flavor = "multi_thread")]
async fn the_audit_routes_answer_what_audit_export_writes() {
    let s = setup();
    let started = start(serve(&s));
    let client = started.client(&s);
    let url = |path: &str| started.url(path);
    let tenant = s.tenant.to_string();
    let body = std::fs::read_to_string(format!(
        "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("A.4")
    // A.4 has no `vcon` member, which the server asks for.
    .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
    .into_bytes();
    let stored = client
        .post(url("/vcons"))
        .bearer_auth(&s.token)
        .header("content-type", "application/vcon")
        .body(body)
        .send()
        .await
        .expect("an answer");
    assert_eq!(stored.status(), 201);
    let auditor = token_of(&beside(
        &s,
        &[
            "key", "create", "--tenant", &tenant, "--scope", "audit", "--label", "a",
        ],
    ));
    let operator = token_of(&beside(
        &s,
        &["key", "create", "--operator", "--label", "o"],
    ));

    for (path, token, export) in [
        (
            "/audit?after=1",
            &auditor,
            vec!["audit", "export", "--tenant", &tenant, "--since", "1"],
        ),
        (
            "/admin/audit",
            &operator,
            vec!["audit", "export", "--admin"],
        ),
    ] {
        let answer = client
            .get(url(path))
            .bearer_auth(token)
            .send()
            .await
            .expect("an answer");
        assert_eq!(answer.status(), 200, "{path}");
        assert_eq!(answer.headers()["content-type"], "application/jsonl");
        let page = answer.bytes().await.expect("body").to_vec();
        assert!(!page.is_empty(), "{path}");
        // The export runs after the read, so it also holds the read's own
        // record; the page is every line before it.
        let exported = beside(&s, &export);
        assert_eq!(page, exported[..page.len()], "{path}");
        let rest = String::from_utf8(exported[page.len()..].to_vec()).expect("UTF-8");
        assert_eq!(rest.lines().count(), 1, "{path}: {rest}");
        assert!(rest.contains("\"action\":\"audit_read\""), "{path}: {rest}");
    }
}

/// A backup taken beside a running server while vCons are being stored is
/// whole: `check` on it finds no problem, and a server started on it serves
/// what was stored before it.
#[tokio::test(flavor = "multi_thread")]
async fn a_backup_taken_under_write_load_checks_whole_and_serves() {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    let s = setup();
    let started = start(serve(&s));
    let client = started.client(&s);
    let first = std::fs::read_to_string(format!(
        "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("A.4")
    // A.4 has no `vcon` member, which the server asks for.
    .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
    .into_bytes();
    let port = started.addr.port();
    let stored = client
        .post(format!("https://localhost:{port}/vcons"))
        .bearer_auth(&s.token)
        .header("content-type", "application/vcon")
        .body(first.clone())
        .send()
        .await
        .expect("an answer");
    assert_eq!(stored.status(), 201);

    // Writes go on for the whole backup.
    let stop = Arc::new(AtomicBool::new(false));
    let written = Arc::new(AtomicU64::new(0));
    let load = {
        let (client, token, stop, written) = (
            client.clone(),
            s.token.clone(),
            stop.clone(),
            written.clone(),
        );
        tokio::spawn(async move {
            let mut n = 0u64;
            while !stop.load(Ordering::SeqCst) {
                let body = format!(
                    r#"{{"vcon": "0.4.0", "uuid": "01a07da8-c2bb-83e5-b9a2-{n:012x}", "created_at": "2026-10-23T12:00:00Z", "parties": []}}"#
                );
                let answer = client
                    .post(format!("https://localhost:{port}/vcons"))
                    .bearer_auth(&token)
                    .header("content-type", "application/vcon")
                    .body(body)
                    .send()
                    .await
                    .expect("an answer");
                assert_eq!(answer.status(), 201);
                n += 1;
                written.store(n, Ordering::SeqCst);
            }
        })
    };
    while written.load(Ordering::SeqCst) < 5 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let before = written.load(Ordering::SeqCst);
    let to = s.dir.path().join("backup");
    let printed = {
        let (config, to) = (s.config.clone(), to.clone());
        tokio::task::spawn_blocking(move || {
            Command::new(env!("CARGO_BIN_EXE_vcon-server"))
                .arg("backup")
                .arg(&to)
                .arg("--config")
                .arg(&config)
                .output()
                .expect("runs")
        })
        .await
        .expect("joins")
    };
    let after = written.load(Ordering::SeqCst);
    stop.store(true, Ordering::SeqCst);
    load.await.expect("the load");
    assert!(printed.status.success(), "{printed:?}");
    assert!(after > before, "vCons were stored while the backup ran");
    let done: serde_json::Value = serde_json::from_slice(&printed.stdout).expect("a JSON line");
    assert_eq!(done["tenants"], 1);
    assert!(
        done["versions"].as_u64().expect("versions") > before,
        "{done}"
    );

    // The backup as a data directory of its own, on a port of its own.
    let text = std::fs::read_to_string(&s.config).expect("the configuration");
    let config = s.dir.path().join("backup.toml");
    std::fs::write(
        &config,
        text.replace(&s.data.display().to_string(), &to.display().to_string()),
    )
    .expect("write");
    let checked = Command::new(env!("CARGO_BIN_EXE_vcon-server"))
        .arg("check")
        .arg("--config")
        .arg(&config)
        .output()
        .expect("runs");
    assert!(checked.status.success(), "{checked:?}");
    let lines: Vec<serde_json::Value> = String::from_utf8(checked.stdout)
        .expect("UTF-8")
        .lines()
        .map(|l| serde_json::from_str(l).expect("a JSON line"))
        .collect();
    assert_eq!(lines[0]["damaged"], serde_json::json!([]));
    assert_eq!(lines[0]["leftovers"], serde_json::json!([]));
    assert_eq!(lines[0]["versions"], done["versions"]);
    assert_eq!(lines.last().expect("a summary")["problems"], 0);

    let mut restore = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
    restore.arg("serve").arg("--config").arg(&config);
    let restored = start(restore);
    assert_ne!(
        restored.addr, started.addr,
        "each server binds a port of its own"
    );
    let client = restored.client(&s);
    let read = client
        .get(restored.url(&format!("/vcons/{UUID}")))
        .bearer_auth(&s.token)
        .send()
        .await
        .expect("an answer");
    assert_eq!(read.status(), 200);
    assert_eq!(read.bytes().await.expect("body").to_vec(), first);
}

/// `tenant recount` beside a running server that is storing vCons, two
/// processes on one catalog, leaves the counter exact: each recount and
/// each store are a transaction of their own under the catalog's write
/// lock, so once the writes stop, the counter the server reads is a count
/// of the rows, and the vCons the load stored are all in it.
#[tokio::test(flavor = "multi_thread")]
async fn a_recount_beside_a_server_under_write_load_keeps_the_counter_exact() {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    let s = setup();
    let started = start(serve(&s));
    let client = started.client(&s);
    let port = started.addr.port();
    let tenant = s.tenant.to_string();
    let operator = token_of(&beside(
        &s,
        &["key", "create", "--operator", "--label", "o"],
    ));
    let usage_of_server = || {
        let (client, operator) = (client.clone(), operator.clone());
        let url = format!("https://localhost:{port}/admin/tenants/{tenant}/limits");
        async move {
            let answer = client
                .get(url)
                .bearer_auth(&operator)
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 200, "the operator reads the usage");
            let body: serde_json::Value =
                serde_json::from_slice(&answer.bytes().await.expect("body")).expect("JSON");
            body["usage"].clone()
        }
    };
    let before = usage_of_server().await;

    let stop = Arc::new(AtomicBool::new(false));
    let written = Arc::new(AtomicU64::new(0));
    let load = {
        let (client, token, stop, written) = (
            client.clone(),
            s.token.clone(),
            stop.clone(),
            written.clone(),
        );
        tokio::spawn(async move {
            let mut n = 0u64;
            while !stop.load(Ordering::SeqCst) {
                let body = format!(
                    r#"{{"vcon": "0.4.0", "uuid": "01a07da8-c2bb-83e5-b9a2-{n:012x}", "created_at": "2026-10-23T12:00:00Z", "parties": []}}"#
                );
                let answer = client
                    .post(format!("https://localhost:{port}/vcons"))
                    .bearer_auth(&token)
                    .header("content-type", "application/vcon")
                    .body(body)
                    .send()
                    .await
                    .expect("an answer");
                assert_eq!(answer.status(), 201, "store {n}");
                n += 1;
                written.store(n, Ordering::SeqCst);
            }
        })
    };
    while written.load(Ordering::SeqCst) < 5 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let recount = || {
        let (config, tenant) = (s.config.clone(), tenant.clone());
        tokio::task::spawn_blocking(move || {
            Command::new(env!("CARGO_BIN_EXE_vcon-server"))
                .args(["tenant", "recount", &tenant, "--config"])
                .arg(&config)
                .output()
                .expect("runs")
        })
    };
    let at_start = written.load(Ordering::SeqCst);
    for n in 0..3 {
        let out = recount().await.expect("joins");
        assert!(
            out.status.success(),
            "recount {n} beside the server: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    assert!(
        written.load(Ordering::SeqCst) > at_start,
        "vCons were stored while the recounts ran"
    );
    stop.store(true, Ordering::SeqCst);
    load.await.expect("the load");
    let stored = written.load(Ordering::SeqCst);

    let counter = usage_of_server().await;
    let out = recount().await.expect("joins");
    assert!(out.status.success(), "the last recount");
    let printed: serde_json::Value = serde_json::from_slice(&out.stdout).expect("a JSON line");
    assert_eq!(printed["id"], tenant.as_str(), "{printed}");
    assert_eq!(
        counter, printed["usage"],
        "the counter the server kept is the count of the rows"
    );
    assert_eq!(
        counter["vcons"].as_u64(),
        before["vcons"].as_u64().map(|v| v + stored),
        "every stored vCon is counted once: {counter}"
    );
}

/// The PostgreSQL schema version `vcon-server migrate` leaves: the number
/// of migration files, `schema_v<n>.sql`, in the source. Read from the
/// files, so a test that states the version does not fall behind a new
/// migration: one that pinned the number failed only where a PostgreSQL
/// server was at hand.
fn postgres_schema_version() -> usize {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/backend/postgres");
    std::fs::read_dir(&dir)
        .expect("the PostgreSQL backend's source")
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.strip_prefix("schema_v")
                .and_then(|rest| rest.strip_suffix(".sql"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .count()
}

#[test]
fn the_postgresql_schema_version_is_the_number_of_migration_files() {
    let version = postgres_schema_version();
    assert!(
        version >= 4,
        "schema_v1.sql to schema_v4.sql at least: {version}"
    );
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/backend/postgres");
    for n in 1..=version {
        assert!(
            dir.join(format!("schema_v{n}.sql")).is_file(),
            "the migrations are numbered from 1 with none left out: schema_v{n}.sql"
        );
    }
    assert!(
        !dir.join(format!("schema_v{}.sql", version + 1)).exists(),
        "and {version} is the last"
    );
}

/// Against the S3-compatible service the `VCON_TEST_S3_*` variables name
/// (see src/backend/s3.rs), with its keys given only in the AWS
/// environment variables, as the AWS default credential chain reads them.
#[cfg(feature = "backend-tests")]
mod s3 {
    use super::*;

    fn var(name: &str) -> String {
        std::env::var(name).unwrap_or_else(|_| {
            panic!("{name} is not set: these tests need a real S3-compatible service")
        })
    }

    /// curl, signing its request for S3 with the test service's keys.
    pub(super) fn signed(method: &str, path: &str) -> String {
        let output = crate::live_deadline::curl(crate::live_deadline::LIVE_DEADLINE)
            .args(["-sS", "--fail-with-body", "-X", method])
            .args(["--aws-sigv4", "aws:amz:us-east-1:s3", "--user"])
            .arg(format!(
                "{}:{}",
                var("VCON_TEST_S3_ACCESS_KEY"),
                var("VCON_TEST_S3_SECRET_KEY")
            ))
            .arg(format!("{}/{path}", var("VCON_TEST_S3_ENDPOINT")))
            .output()
            .expect("runs curl");
        assert!(output.status.success(), "{method} {path}: {output:?}");
        String::from_utf8(output.stdout).expect("UTF-8")
    }

    /// Every object name in `bucket`.
    fn names(bucket: &str) -> Vec<String> {
        signed("GET", &format!("{bucket}?list-type=2"))
            .split("<Key>")
            .skip(1)
            .filter_map(|rest| rest.split_once("</Key>").map(|(key, _)| key.to_owned()))
            .collect()
    }

    /// `s`'s configuration with its objects in `bucket`, and no keys, each
    /// request given the live-test deadline.
    pub(super) fn in_bucket(s: &Setup, bucket: &str) {
        let mut text = std::fs::read_to_string(&s.config).expect("reads");
        text.push_str(&crate::live_deadline::s3_tables(
            &var("VCON_TEST_S3_ENDPOINT"),
            bucket,
            crate::live_deadline::LIVE_DEADLINE,
        ));
        std::fs::write(&s.config, text).expect("writes");
    }

    #[test]
    fn a_configuration_in_a_bucket_gives_each_request_the_live_deadline() {
        let s = setup();
        in_bucket(&s, "vcon-deadline-test");
        let config = vcon_server::config::load(&s.config).expect("reads the configuration");
        let vcon_server::config::ObjectStore::S3(s3) = &config.storage.objects else {
            panic!("the objects are in S3: {config:?}");
        };
        assert_eq!(
            s3.timeout,
            crate::live_deadline::LIVE_DEADLINE,
            "the binary waits the live deadline for each S3 request"
        );
    }

    /// `serve`, with the test service's keys in the environment only.
    fn serve_with_keys(s: &Setup) -> Command {
        with_keys(serve(s))
    }

    /// `command`, with the test service's keys in the environment only.
    pub(super) fn with_keys(mut command: Command) -> Command {
        for name in ["AWS_PROFILE", "AWS_SESSION_TOKEN", "AWS_CONFIG_FILE"] {
            command.env_remove(name);
        }
        command
            .env("AWS_ACCESS_KEY_ID", var("VCON_TEST_S3_ACCESS_KEY"))
            .env("AWS_SECRET_ACCESS_KEY", var("VCON_TEST_S3_SECRET_KEY"))
            .env("AWS_SHARED_CREDENTIALS_FILE", "/nonexistent")
            .env("AWS_EC2_METADATA_DISABLED", "true");
        command
    }

    // No mlock_ prefix, though serve locks its memory: the prefix keeps a
    // test out of the AddressSanitizer job, which checks that each mlock_
    // test in the source is in its build, and that build never has the
    // backend-tests feature this test needs.
    #[tokio::test(flavor = "multi_thread")]
    async fn serve_keeps_its_objects_in_the_bucket_with_keys_from_the_environment() {
        let bucket = format!("vcon-serve-{}", &TenantId::generate().to_string()[..12]);
        signed("PUT", &bucket);
        let s = setup();
        in_bucket(&s, &bucket);
        let mut started = start(serve_with_keys(&s));
        let client = started.client(&s);
        let body = std::fs::read_to_string(format!(
            "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("A.4")
        // A.4 has no `vcon` member, which the server asks for.
        .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
        .into_bytes();
        let stored = client
            .post(started.url("/vcons"))
            .bearer_auth(&s.token)
            .header("content-type", "application/vcon")
            .body(body.clone())
            .send()
            .await
            .expect("an answer");
        assert_eq!(stored.status(), 201, "the vCon is stored");
        let read = client
            .get(started.url(&format!("/vcons/{UUID}")))
            .bearer_auth(&s.token)
            .send()
            .await
            .expect("an answer");
        assert_eq!(read.status(), 200, "the vCon is read");
        assert_eq!(
            read.bytes().await.expect("body").as_ref(),
            body.as_slice(),
            "it reads back byte for byte"
        );

        let mut kept = names(&bucket);
        kept.sort();
        let objects = format!("tenants/{}/objects/", s.tenant);
        assert_eq!(kept.len(), 2, "the claim and one version: {kept:?}");
        assert!(kept.iter().any(|k| k == "vcon-server.claim"), "{kept:?}");
        assert!(
            kept.iter().any(|k| k.starts_with(&objects)),
            "the version is under its tenant's name: {kept:?}"
        );
        let local = s
            .data
            .join("tenants")
            .join(s.tenant.to_string())
            .join("objects");
        let files = std::fs::read_dir(&local).map_or(0, Iterator::count);
        assert_eq!(files, 0, "no object file is written in the data directory");

        let other = setup();
        in_bucket(&other, &bucket);
        let refused = refused(serve_with_keys(&other));
        assert!(
            stderr(&refused).contains("another data directory"),
            "a second data directory on the same bucket and prefix: {}",
            stderr(&refused)
        );
        assert_eq!(
            names(&bucket).len(),
            2,
            "and nothing of the first is removed"
        );

        send(&started.running, Signal::TERM);
        let status = started.running.0.wait().expect("waits");
        assert!(status.success(), "it stopped cleanly: {status:?}");
        let mut logged: Vec<String> = started.early.drain(..).collect();
        logged.extend(started.lines.try_iter());
        let secret = var("VCON_TEST_S3_SECRET_KEY");
        assert!(!logged.is_empty(), "the server logged its start");
        for line in logged.iter().chain(std::iter::once(&stderr(&refused))) {
            assert!(!line.contains(&secret), "the secret is logged: {line}");
        }
    }

    /// With `[storage.parquet]`, the server's pack run moves a stored
    /// version from its object into a Parquet file in the bucket, logs the
    /// run, and the vCon still reads back byte for byte.
    #[tokio::test(flavor = "multi_thread")]
    async fn serve_packs_its_objects_into_parquet_files_in_the_bucket() {
        let bucket = format!("vcon-pack-{}", &TenantId::generate().to_string()[..12]);
        signed("PUT", &bucket);
        let s = setup();
        in_bucket(&s, &bucket);
        let mut text = std::fs::read_to_string(&s.config).expect("reads");
        text.push_str("\n[storage.parquet]\npack_interval = 1\n");
        std::fs::write(&s.config, text).expect("writes");
        let mut started = start(serve_with_keys(&s));
        let client = started.client(&s);
        let body = std::fs::read_to_string(format!(
            "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("A.4")
        // A.4 has no `vcon` member, which the server asks for.
        .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
        .into_bytes();
        let stored = client
            .post(started.url("/vcons"))
            .bearer_auth(&s.token)
            .header("content-type", "application/vcon")
            .body(body.clone())
            .send()
            .await
            .expect("an answer");
        assert_eq!(stored.status(), 201, "the vCon is stored");
        wait_until_packed(&s, &bucket);
        let read = client
            .get(started.url(&format!("/vcons/{UUID}")))
            .bearer_auth(&s.token)
            .send()
            .await
            .expect("an answer");
        assert_eq!(read.status(), 200, "the vCon is read");
        assert_eq!(
            read.bytes().await.expect("body").as_ref(),
            body.as_slice(),
            "it reads back byte for byte from its row"
        );
        // The run logs once it has finished, which may be after the bucket
        // shows its work.
        let mut logged: Vec<String> = started.early.drain(..).collect();
        let packed_line = |l: &String| l.contains("pack run") && l.contains("versions=1");
        let deadline = std::time::Instant::now() + crate::live_deadline::LIVE_DEADLINE;
        while !logged.iter().any(packed_line) && std::time::Instant::now() < deadline {
            if let Ok(line) = started
                .lines
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            {
                logged.push(line);
            }
        }
        assert!(
            logged.iter().any(packed_line),
            "the run that packed it is logged: {logged:?}"
        );
    }

    /// Waits until the tenant's objects are all packed into Parquet files
    /// in `bucket`, for at most the live-test deadline.
    fn wait_until_packed(s: &Setup, bucket: &str) {
        let objects = format!("tenants/{}/objects/", s.tenant);
        let files = format!("tenants/{}/parquet/date=", s.tenant);
        let packed = crate::live_deadline::poll(
            crate::live_deadline::LIVE_DEADLINE,
            std::time::Duration::from_millis(500),
            || {
                let kept = names(bucket);
                kept.iter()
                    .any(|k| k.starts_with(&files) && k.ends_with(".parquet"))
                    && !kept.iter().any(|k| k.starts_with(&objects))
            },
        );
        assert!(
            packed,
            "packed within the live-test deadline: {:?}",
            names(bucket)
        );
    }

    /// Once a version is packed, a start whose configuration no longer has
    /// `[storage.parquet]` is refused, naming the table and why; `check`
    /// names the problem for the tenant without refusing; with the table
    /// back the server starts and the vCon reads back from its row.
    #[tokio::test(flavor = "multi_thread")]
    async fn serve_refuses_to_start_without_storage_parquet_once_versions_are_packed() {
        let bucket = format!("vcon-unpack-{}", &TenantId::generate().to_string()[..12]);
        signed("PUT", &bucket);
        let s = setup();
        in_bucket(&s, &bucket);
        let without = std::fs::read_to_string(&s.config).expect("reads");
        let with = format!("{without}\n[storage.parquet]\npack_interval = 1\n");
        std::fs::write(&s.config, &with).expect("writes");
        let started = start(serve_with_keys(&s));
        let client = started.client(&s);
        let body = std::fs::read_to_string(format!(
            "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("A.4")
        // A.4 has no `vcon` member, which the server asks for.
        .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
        .into_bytes();
        let stored = client
            .post(started.url("/vcons"))
            .bearer_auth(&s.token)
            .header("content-type", "application/vcon")
            .body(body.clone())
            .send()
            .await
            .expect("an answer");
        assert_eq!(stored.status(), 201, "the vCon is stored");
        wait_until_packed(&s, &bucket);
        drop(started);

        std::fs::write(&s.config, &without).expect("the table taken out");
        let refusal = refused(serve_with_keys(&s));
        assert_eq!(refusal.status.code(), Some(1), "{}", stderr(&refusal));
        // The last line: the S3 client may warn first about the
        // credentials file the test points at nothing.
        let said = stderr(&refusal);
        assert_eq!(
            said.lines().last(),
            Some(
                "vcon-server: 1 tenant(s) have versions packed into Parquet files, and the \
             configuration has no [storage.parquet]: without it the server packs no more, and the \
             start no longer refuses a bucket with Object Lock or versioning, either of which keeps \
             the bytes of a pack file that a purge rewrote; put the [storage.parquet] table back, \
             since packed versions cannot be turned back into objects; vcon-server check names \
             the tenants"
            ),
            "{said}"
        );
        let mut check = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
        check.arg("check").arg("--config").arg(&s.config);
        let checked = with_keys(check).output().expect("check runs");
        assert_eq!(checked.status.code(), Some(1), "{}", stderr(&checked));
        let report: Vec<serde_json::Value> = String::from_utf8(checked.stdout)
            .expect("text")
            .lines()
            .map(|l| serde_json::from_str(l).expect("a JSON line"))
            .collect();
        let tenant = report
            .iter()
            .find(|line| line["tenant"] == s.tenant.to_string())
            .expect("the tenant's line");
        assert_eq!(tenant["packed"], 1, "{tenant}");
        assert_eq!(
            tenant["problems"],
            serde_json::json!([
                "1 version(s) are packed into Parquet files, and the configuration has no \
                 [storage.parquet]: serve refuses to start until the table is put back"
            ]),
            "{tenant}"
        );

        std::fs::write(&s.config, &with).expect("the table put back");
        let started = start(serve_with_keys(&s));
        let read = started
            .client(&s)
            .get(started.url(&format!("/vcons/{UUID}")))
            .bearer_auth(&s.token)
            .send()
            .await
            .expect("an answer");
        assert_eq!(read.status(), 200, "the vCon is read");
        assert_eq!(
            read.bytes().await.expect("body").as_ref(),
            body.as_slice(),
            "it reads back byte for byte from its row"
        );
    }

    /// An object under the tenant's name in the bucket that no row names,
    /// as a crash between the upload and the commit leaves, is removed at
    /// the next start, and the server logs how many it removed.
    #[test]
    fn serve_logs_how_many_bucket_objects_start_up_recovery_removes() {
        let bucket = format!("vcon-recover-{}", &TenantId::generate().to_string()[..12]);
        signed("PUT", &bucket);
        let s = setup();
        in_bucket(&s, &bucket);
        // The first start claims the bucket; the leftover is planted after.
        let first = start(serve_with_keys(&s));
        drop(first);
        let orphan = format!("tenants/{}/objects/{}", s.tenant, VersionId::generate());
        signed("PUT", &format!("{bucket}/{orphan}"));
        assert!(names(&bucket).contains(&orphan), "the leftover is planted");
        let mut started = start(serve_with_keys(&s));
        let line = started
            .line_with(
                "start-up recovery removed",
                crate::live_deadline::LIVE_DEADLINE,
            )
            .expect("serve logged no start-up recovery removal");
        assert!(
            line.contains("removed=1"),
            "the leftover is counted: {line}"
        );
        assert!(
            !line.contains(&s.tenant.to_string()),
            "the line names no tenant: {line}"
        );
        assert_eq!(
            names(&bucket),
            ["vcon-server.claim"],
            "only the claim is left in the bucket"
        );
    }
}

/// With the catalogs in PostgreSQL: against the servers
/// `scripts/pg-test-server.sh` starts (`VCON_TEST_PG_*`) and the
/// S3-compatible service of `VCON_TEST_S3_*`, since a PostgreSQL catalog
/// needs its objects in a bucket. One server serves a database, so each
/// test has a database of its own (`pg::Db`).
#[cfg(all(feature = "backend-tests", feature = "postgres"))]
mod postgres {
    use super::pg::{self, var};
    use super::*;

    /// A new bucket's name, the bucket made.
    fn new_bucket() -> String {
        let bucket = format!("vcon-pg-{}", &TenantId::generate().to_string()[..12]);
        s3::signed("PUT", &bucket);
        bucket
    }

    /// `s`'s configuration with its objects in `bucket` and its catalogs
    /// in the database `dbname` of the test primary, trusting the CA in
    /// `ca`. The local registry `setup` made in the data directory is
    /// removed: the registry is the database's.
    fn on_database(s: &Setup, ca: &str, dbname: &str, bucket: &str) {
        use std::os::unix::fs::PermissionsExt;
        for name in ["server.sqlite", "server.sqlite-wal", "server.sqlite-shm"] {
            let _ = std::fs::remove_file(s.data.join(name));
        }
        std::fs::remove_dir_all(s.data.join("tenants")).expect("removes the local tenants");
        s3::in_bucket(s, bucket);
        let password = s.dir.path().join("pg.password");
        std::fs::copy(pg::dir().join("password"), &password).expect("copies the password");
        std::fs::set_permissions(&password, std::fs::Permissions::from_mode(0o600)).expect("mode");
        let mut text = std::fs::read_to_string(&s.config).expect("reads");
        text.push_str(&pg::catalog_tables(
            dbname,
            "vcon_app",
            &pg::dir().join(ca),
            &password,
        ));
        std::fs::write(&s.config, text).expect("writes");
    }

    /// `on_database` for a new bucket and the shared database `vcon`.
    fn on_postgres(s: &Setup, ca: &str) {
        on_database(s, ca, "vcon", &new_bucket());
    }

    #[test]
    fn a_configuration_on_the_database_gives_the_servers_the_live_deadline() {
        let s = setup();
        on_postgres(&s, "ca.pem");
        let config = vcon_server::config::load(&s.config).expect("reads the configuration");
        let vcon_server::config::CatalogStore::Postgres(pg) = &config.catalog else {
            panic!("the catalogs are in PostgreSQL: {config:?}");
        };
        assert_eq!(
            pg.connect_timeout,
            crate::live_deadline::LIVE_DEADLINE,
            "the binary waits the live deadline for each connection"
        );
        let vcon_server::config::ObjectStore::S3(s3) = &config.storage.objects else {
            panic!("the objects are in S3: {config:?}");
        };
        assert_eq!(
            s3.timeout,
            crate::live_deadline::LIVE_DEADLINE,
            "the binary waits the live deadline for each S3 request"
        );
    }

    /// A deployment: a migrated database and a bucket of the test's own,
    /// the tenant `acme` and a key that writes and reads, made by the
    /// commands as an operator makes them.
    struct World {
        s: Setup,
        db: pg::Db,
        bucket: String,
        tenant: String,
    }

    /// A configuration on an empty database of the test's own.
    fn unmigrated() -> World {
        let s = setup();
        let db = pg::Db::fresh();
        let bucket = new_bucket();
        on_database(&s, "ca.pem", &db.name, &bucket);
        World {
            s,
            db,
            bucket,
            tenant: String::new(),
        }
    }

    fn world() -> World {
        let mut w = unmigrated();
        migrate(&w.s);
        w.tenant = ok(&w.s, &["tenant", "create", "acme"])[0]["id"]
            .as_str()
            .expect("an id")
            .to_owned();
        w.s.token = token_of(
            &run(
                &w.s,
                &[
                    "key", "create", "--tenant", &w.tenant, "--scope", "write", "--scope", "read",
                    "--label", "test",
                ],
            )
            .stdout,
        );
        w
    }

    /// Another host of the same deployment: a data directory of its own,
    /// the same database, bucket and master key.
    fn another_host(w: &World) -> Setup {
        let s = setup();
        on_database(&s, "ca.pem", &w.db.name, &w.bucket);
        std::fs::copy(&w.s.master_key, &s.master_key).expect("the same master key");
        s
    }

    /// Runs the command `args` on `s`'s configuration, with the bucket's
    /// keys in the environment.
    fn run(s: &Setup, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
        command.args(args).arg("--config").arg(&s.config);
        s3::with_keys(command).output().expect("runs")
    }

    /// The lines a command that succeeds prints, as JSON. What it printed
    /// is not shown when it fails: `key create` prints a token.
    fn ok(s: &Setup, args: &[&str]) -> Vec<serde_json::Value> {
        let out = run(s, args);
        assert!(
            out.status.success(),
            "{args:?}: {:?}: {}",
            out.status,
            stderr(&out)
        );
        String::from_utf8(out.stdout)
            .expect("UTF-8")
            .lines()
            .map(|line| serde_json::from_str(line).expect("a JSON line"))
            .collect()
    }

    /// What a command that is refused says, with exit status 1.
    fn refusal(s: &Setup, args: &[&str]) -> String {
        let out = run(s, args);
        let said = stderr(&out);
        assert_eq!(out.status.code(), Some(1), "{args:?} exits 1: {said}");
        said
    }

    /// What `serve` says when it refuses to start, with exit status 1.
    fn serve_refusal(s: &Setup) -> String {
        let out = refused(s3::with_keys(serve(s)));
        let said = stderr(&out);
        assert_eq!(out.status.code(), Some(1), "serve exits 1: {said}");
        said
    }

    fn started(s: &Setup) -> Started {
        start(s3::with_keys(serve(s)))
    }

    /// Two servers on one database are one archive: `fleet inventory`
    /// lists both, under the archive id they both report, beside a server
    /// in a data directory of its own, which is an archive alone.
    #[cfg(feature = "fleet")]
    #[test]
    fn fleet_inventory_groups_the_servers_of_one_database_by_their_archive() {
        use std::os::unix::fs::PermissionsExt as _;
        let w = world();
        let other = another_host(&w);
        let alone = setup();
        for s in [&w.s, &other, &alone] {
            let mut text = std::fs::read_to_string(&s.config).expect("reads");
            text.push_str("\n[fleet]\ninventory = true\n");
            std::fs::write(&s.config, text).expect("writes");
        }
        let key_of = |s: &Setup, out: Output| {
            assert!(out.status.success(), "an inventory key: {}", stderr(&out));
            let file = s.dir.path().join("inventory.key");
            std::fs::write(&file, token_of(&out.stdout)).expect("writes");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("mode");
            file
        };
        let make = [
            "key",
            "create",
            "--operator",
            "--scope",
            "inventory",
            "--label",
            "fleet",
        ];
        let shared = key_of(&w.s, run(&w.s, &make));
        let own = key_of(
            &alone,
            Command::new(env!("CARGO_BIN_EXE_vcon-server"))
                .args(make)
                .arg("--config")
                .arg(&alone.config)
                .output()
                .expect("runs"),
        );
        let (first, second, third) = (started(&w.s), started(&other), start(serve(&alone)));
        let entry = |name: &str, at: &Started, key: &std::path::Path, s: &Setup| {
            format!(
                "[[server]]\nname = {name:?}\nurl = \"https://localhost:{}\"\nkey_file = {key:?}\nca = {:?}\n",
                at.addr.port(),
                s.dir.path().join("cert.pem"),
            )
        };
        let hosts = alone.dir.path().join("hosts.toml");
        std::fs::write(
            &hosts,
            [
                entry("pg-1", &first, &shared, &w.s),
                entry("pg-2", &second, &shared, &other),
                entry("alone", &third, &own, &alone),
            ]
            .concat(),
        )
        .expect("writes");
        let out = Command::new(env!("CARGO_BIN_EXE_vcon-server"))
            .args([
                "fleet",
                "inventory",
                "--json",
                "--allow-loopback",
                "--hosts",
            ])
            .arg(&hosts)
            .output()
            .expect("runs");
        let report: serde_json::Value =
            serde_json::from_slice(&out.stdout).expect("one JSON document");
        let servers = report["servers"].as_array().expect("servers");
        for server in servers {
            assert_eq!(
                server["status"], "answered",
                "every server answers: {report}"
            );
        }
        assert_eq!(
            servers[0]["archive_id"], servers[1]["archive_id"],
            "one database, one archive: {report}"
        );
        assert_ne!(
            servers[0]["archive_id"], servers[2]["archive_id"],
            "a data directory of its own is another archive: {report}"
        );
        let archive = servers[0]["archive_id"].as_str().expect("an archive id");
        assert_eq!(
            report["archives"][archive],
            serde_json::json!(["pg-1", "pg-2"]),
            "the archive lists its two servers: {report}"
        );
        assert_ne!(
            servers[0]["instance_id"], servers[1]["instance_id"],
            "each server of the archive has its own instance id: {report}"
        );
    }

    /// Sends SIGTERM and waits for the server to end; its exit status.
    fn stop(mut started: Started) -> std::process::ExitStatus {
        send(&started.running, Signal::TERM);
        let deadline = Instant::now() + crate::live_deadline::LIVE_DEADLINE;
        loop {
            if let Some(status) = started.running.0.try_wait().expect("wait") {
                return status;
            }
            assert!(Instant::now() < deadline, "serve did not stop on SIGTERM");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// One request to a running server with `s`'s key: the status and
    /// the body.
    fn request(
        started: &Started,
        s: &Setup,
        method: reqwest::Method,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> (u16, Vec<u8>) {
        let (client, url, token) = (started.client(s), started.url(path), s.token.clone());
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime")
                .block_on(async {
                    let mut request = client.request(method, url).bearer_auth(token);
                    if let Some(body) = body {
                        request = request
                            .header("content-type", "application/vcon")
                            .body(body);
                    }
                    let answer = request.send().await.expect("an answer");
                    let status = answer.status().as_u16();
                    (status, answer.bytes().await.expect("a body").to_vec())
                })
        })
        .join()
        .expect("the request's thread")
    }

    /// The IETF draft's example vCon, whose uuid is `UUID`.
    fn example() -> Vec<u8> {
        std::fs::read_to_string(format!(
            "{}/../vcon/tests/fixtures/ietf/ab_call_ext_rec.vcon",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("A.4")
        // A.4 has no `vcon` member, which the server asks for.
        .replacen("{", "{\"vcon\": \"0.4.0\", ", 1)
        .into_bytes()
    }

    fn store_example(started: &Started, s: &Setup) {
        let (status, _) = request(started, s, reqwest::Method::POST, "/vcons", Some(example()));
        assert_eq!(status, 201, "the vCon is stored");
    }

    fn read_example(started: &Started, s: &Setup) -> (u16, Vec<u8>) {
        request(
            started,
            s,
            reqwest::Method::GET,
            &format!("/vcons/{UUID}"),
            None,
        )
    }

    /// The names in `s`'s data directory, sorted.
    fn data_files(s: &Setup) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&s.data)
            .expect("lists")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .into_string()
                    .expect("UTF-8")
            })
            .collect();
        names.sort();
        names
    }

    /// How many advisory locks sessions hold in `db`.
    fn locks_held(db: &pg::Db) -> String {
        db.as_owner(
            "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND database = (SELECT \
             oid FROM pg_database WHERE datname = current_database())",
        )
        .concat()
    }

    /// Waits until `db` holds `count` advisory locks.
    fn until_locks_held(db: &pg::Db, count: &str) {
        let deadline = Instant::now() + crate::live_deadline::LIVE_DEADLINE;
        while locks_held(db) != count {
            assert!(
                Instant::now() < deadline,
                "the database never held {count} advisory lock(s)"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// `vcon-server migrate` refused, on the configuration `migrate` wrote
    /// for `s`: what it said, with exit status 1.
    fn migrate_refusal(s: &Setup) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_vcon-server"))
            .args(["migrate", "--config"])
            .arg(s.dir.path().join("vcon-migrate.toml"))
            .output()
            .expect("runs");
        let said = stderr(&out);
        assert_eq!(out.status.code(), Some(1), "migrate exits 1: {said}");
        said
    }

    /// A new master key file beside `s`'s; its path.
    fn new_master(s: &Setup) -> String {
        let path = s.dir.path().join("new-master.key");
        random_key_file(&path);
        path.to_str().expect("a UTF-8 path").to_owned()
    }

    /// `s`'s configuration naming the master key file at `path`.
    fn with_master(s: &Setup, path: &str) {
        let text = std::fs::read_to_string(&s.config).expect("reads");
        let old = format!("master_key = \"{}\"", s.master_key.display());
        assert!(text.contains(&old), "the configuration names the key file");
        std::fs::write(
            &s.config,
            text.replace(&old, &format!("master_key = \"{path}\"")),
        )
        .expect("writes");
    }

    /// Runs `vcon-server migrate` as `vcon_migrate`, on a copy of `s`'s
    /// configuration with that login, and checks what it printed: the
    /// schema is at this binary's version, whichever run made it.
    fn migrate(s: &Setup) {
        let text = std::fs::read_to_string(&s.config).expect("reads");
        let migrate_config = s.dir.path().join("vcon-migrate.toml");
        std::fs::write(
            &migrate_config,
            text.replace("user = \"vcon_app\"", "user = \"vcon_migrate\""),
        )
        .expect("writes");
        let out = Command::new(env!("CARGO_BIN_EXE_vcon-server"))
            .args(["migrate", "--config"])
            .arg(&migrate_config)
            .output()
            .expect("runs");
        let printed = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success()
                && printed.contains(&format!("\"to\":{}", super::postgres_schema_version())),
            "migrate succeeded and left this binary's version: {printed} {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // What must work.

    #[test]
    fn serve_on_postgresql_starts_stores_reads_back_and_stops_on_sigterm() {
        let w = world();
        let mut server = started(&w.s);
        let reached = server
            // Printed before the listen line, so `started` holds it already:
            // no wait at all.
            .line_with("the catalogs are in PostgreSQL", Duration::ZERO)
            .expect("the start names the database server before the serving line");
        assert!(
            reached.contains(&format!("PostgreSQL {}.", var("VCON_TEST_PG_MAJOR")))
                && reached.contains("as vcon_app over TLS"),
            "the version and the role: {reached}"
        );
        assert!(!reached.contains(&pg::password()), "never the password");
        store_example(&server, &w.s);
        let (status, body) = read_example(&server, &w.s);
        assert_eq!(status, 200, "the vCon reads back");
        assert_eq!(body, example(), "byte for byte");
        let status = stop(server);
        assert!(status.success(), "it stopped cleanly: {status:?}");
    }

    #[test]
    fn a_restarted_server_reads_what_the_first_stored() {
        let w = world();
        let first = started(&w.s);
        store_example(&first, &w.s);
        assert!(stop(first).success(), "the first server stops");
        let second = started(&w.s);
        let (status, body) = read_example(&second, &w.s);
        assert_eq!(status, 200, "the catalogs are the database's");
        assert_eq!(body, example(), "byte for byte");
    }

    #[test]
    fn another_host_serves_the_database_once_the_first_has_stopped() {
        let w = world();
        let first = started(&w.s);
        store_example(&first, &w.s);
        assert!(stop(first).success(), "the first server stops");
        let mut other = another_host(&w);
        other.token = w.s.token.clone();
        let second = started(&other);
        let (status, _) = read_example(&second, &other);
        assert_eq!(
            status, 200,
            "the claim of the bucket is the database's, whichever data directory starts"
        );
    }

    #[test]
    fn a_stopped_server_gives_the_database_up_at_once() {
        let w = world();
        for round in 0..3 {
            let server = started(&w.s);
            assert!(stop(server).success(), "round {round} stops");
        }
        assert_eq!(
            locks_held(&w.db),
            "0",
            "no advisory lock is left on the database"
        );
    }

    #[test]
    fn commands_beside_a_server_on_postgresql_read_and_write_the_registry() {
        let mut w = world();
        let server = started(&w.s);
        let listed = ok(&w.s, &["tenant", "list"]);
        assert_eq!(listed.len(), 1, "the tenant the server serves");
        assert_eq!(listed[0]["name"], "acme", "by its name");
        store_example(&server, &w.s);
        w.s.token = token_of(
            &run(
                &w.s,
                &[
                    "key", "create", "--tenant", &w.tenant, "--scope", "read", "--label", "late",
                ],
            )
            .stdout,
        );
        let (status, _) = read_example(&server, &w.s);
        assert_eq!(status, 200, "the server takes the key the command made");
    }

    #[test]
    fn rekey_master_on_postgresql_moves_the_registry_to_the_new_key() {
        let w = world();
        let server = started(&w.s);
        store_example(&server, &w.s);
        assert!(stop(server).success(), "the server stops for the rotation");
        let new = new_master(&w.s);
        let done = ok(&w.s, &["rekey", "master", "--new-master", &new]);
        assert!(
            done[0]["master_key_id"].is_string() && done[0]["next"].is_string(),
            "it names the new key and what comes next: {done:?}"
        );
        let old = serve_refusal(&w.s);
        assert!(
            old.contains("the registry in the catalog database was made under"),
            "the old key no longer opens the registry: {old}"
        );
        with_master(&w.s, &new);
        let server = started(&w.s);
        let (status, body) = read_example(&server, &w.s);
        assert_eq!(status, 200, "under the new key the vCon reads");
        assert_eq!(body, example(), "byte for byte");
    }

    #[test]
    fn rekey_master_to_backend_file_on_postgresql_moves_the_registry_to_the_new_key() {
        let w = world();
        let server = started(&w.s);
        store_example(&server, &w.s);
        assert!(stop(server).success(), "the server stops for the move");
        let new = new_master(&w.s);
        let done = ok(
            &w.s,
            &[
                "rekey",
                "master",
                "--to-backend",
                "file",
                "--new-master",
                &new,
            ],
        );
        assert_eq!(done[0]["backend"], "file", "the target: {done:?}");
        assert!(
            done[0].get("moved").is_none() && done[0].get("tenants").is_none(),
            "one transaction says no count: {done:?}"
        );
        with_master(&w.s, &new);
        let server = started(&w.s);
        let (status, body) = read_example(&server, &w.s);
        assert_eq!(status, 200, "under the new key the vCon reads");
        assert_eq!(body, example(), "byte for byte");
    }

    #[test]
    fn check_on_postgresql_examines_the_tenant_and_exits_0() {
        let w = world();
        let server = started(&w.s);
        store_example(&server, &w.s);
        assert!(stop(server).success(), "check runs alone");
        let report = ok(&w.s, &["check"]);
        assert_eq!(report[0]["tenant"], w.tenant.as_str(), "the tenant");
        assert_eq!(report[0]["versions"], 1, "its one version");
        assert_eq!(report[1]["problems"], 0, "nothing needs the operator");
    }

    #[test]
    fn the_admin_log_on_postgresql_holds_what_the_commands_did() {
        let w = world();
        let records = ok(&w.s, &["audit", "export", "--admin"]);
        let actions: Vec<&str> = records
            .iter()
            .filter_map(|r| r["action"].as_str())
            .collect();
        assert!(
            actions.contains(&"tenant_create") && actions.contains(&"key_create"),
            "the tenant and its key: {actions:?}"
        );
    }

    #[test]
    fn a_tenant_key_is_rotated_on_postgresql_and_the_vcon_still_reads() {
        let w = world();
        let server = started(&w.s);
        store_example(&server, &w.s);
        assert!(stop(server).success(), "rekey tenant runs alone");
        assert_eq!(
            ok(&w.s, &["rekey", "tenant", &w.tenant]),
            Vec::<serde_json::Value>::new(),
            "it prints nothing"
        );
        let server = started(&w.s);
        assert_eq!(
            read_example(&server, &w.s).0,
            200,
            "under the new tenant key"
        );
    }

    #[test]
    fn a_removed_tenant_is_gone_from_the_database_and_the_server_starts() {
        let w = world();
        ok(&w.s, &["tenant", "remove", &w.tenant]);
        assert_eq!(
            ok(&w.s, &["tenant", "list"]),
            Vec::<serde_json::Value>::new(),
            "no tenant is listed"
        );
        let server = started(&w.s);
        assert_eq!(
            read_example(&server, &w.s).0,
            401,
            "the removed tenant's key is refused"
        );
    }

    // What must be refused.

    #[test]
    fn a_second_server_on_another_host_serves_the_database_beside_the_first() {
        let w = world();
        let first = started(&w.s);
        let mut other = another_host(&w);
        other.token = w.s.token.clone();
        let second = started(&other);
        store_example(&first, &w.s);
        assert_eq!(
            read_example(&second, &other).0,
            200,
            "the second reads what the first stored"
        );
        assert!(stop(second).success(), "the second stops");
        assert_eq!(read_example(&first, &w.s).0, 200, "the first serves on");
        assert!(stop(first).success(), "the first stops");
    }

    /// Two hosts of one deployment, each sweeping every second, both
    /// started: the first's setup and the second's, with the same token.
    fn two_sweeping(w: &World) -> (Started, Setup, Started) {
        sweep_every_second(&w.s);
        let mut other = another_host(w);
        other.token = w.s.token.clone();
        sweep_every_second(&other);
        let first = started(&w.s);
        let second = started(&other);
        (first, other, second)
    }

    /// Sets `purge_interval` to one second in `s`'s configuration.
    fn sweep_every_second(s: &Setup) {
        let text = std::fs::read_to_string(&s.config).expect("reads");
        assert_eq!(
            text.matches("purge_interval = 3600\n").count(),
            1,
            "the setup's interval: {text}"
        );
        let text = text.replace("purge_interval = 3600\n", "purge_interval = 1\n");
        std::fs::write(&s.config, text).expect("writes");
    }

    /// The holder of the sweep's lease, or `none`, read as the owner in a
    /// registry transaction.
    fn sweep_holder(db: &pg::Db) -> String {
        db.as_owner(
            "BEGIN; SET LOCAL vcon.tenant = 'registry'; SELECT coalesce((SELECT holder FROM \
             vcon.lease WHERE name = 'sweep'), 'none'); COMMIT",
        )
        .concat()
    }

    /// The process id a holder names, after its last `:`.
    fn holder_pid(holder: &str) -> u32 {
        holder
            .rsplit_once(':')
            .and_then(|(_, pid)| pid.parse().ok())
            .unwrap_or_else(|| panic!("a holder names its process: {holder}"))
    }

    /// Waits up to 20 seconds for the sweep's holder to be the process
    /// `pid`; the holder then.
    fn until_sweep_held_by(db: &pg::Db, pid: u32) -> String {
        let deadline = Instant::now() + crate::live_deadline::LIVE_DEADLINE;
        loop {
            let holder = sweep_holder(db);
            if holder != "none" && holder_pid(&holder) == pid {
                return holder;
            }
            assert!(
                Instant::now() < deadline,
                "process {pid} never held the sweep: {holder}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Waits up to 20 seconds for either server to hold the sweep; the
    /// holder.
    fn until_sweep_held(db: &pg::Db) -> String {
        let deadline = Instant::now() + crate::live_deadline::LIVE_DEADLINE;
        loop {
            let holder = sweep_holder(db);
            if holder != "none" {
                return holder;
            }
            assert!(Instant::now() < deadline, "no server held the sweep");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Sweeps of the server `started` logged so far: the lines naming the
    /// purge sweep, read without waiting.
    fn sweep_lines(started: &mut Started) -> Vec<String> {
        let mut lines: Vec<String> = started.early.drain(..).collect();
        lines.extend(started.lines.try_iter());
        lines
            .into_iter()
            .filter(|l| l.contains("purge sweep"))
            .collect()
    }

    #[test]
    fn of_two_servers_one_holds_the_sweep_and_keeps_it_while_it_runs() {
        let w = world();
        let (first, _other, second) = two_sweeping(&w);
        let pids = [first.running.0.id(), second.running.0.id()];
        let holder = until_sweep_held(&w.db);
        assert!(
            pids.contains(&holder_pid(&holder)),
            "one of the two holds it: {holder} of {pids:?}"
        );
        let watched = Instant::now();
        while watched.elapsed() < Duration::from_secs(3) {
            assert_eq!(sweep_holder(&w.db), holder, "the holder renews it");
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(stop(first).success() && stop(second).success(), "both stop");
    }

    #[test]
    fn the_server_that_does_not_hold_the_sweep_logs_that_another_does() {
        let w = world();
        let (first, _other, second) = two_sweeping(&w);
        let holder = holder_pid(&until_sweep_held(&w.db));
        let (mut holding, mut waiting) = if holder == first.running.0.id() {
            (first, second)
        } else {
            (second, first)
        };
        let deadline = Instant::now() + crate::live_deadline::LIVE_DEADLINE;
        let mut lines = Vec::new();
        while !lines
            .iter()
            .any(|l: &String| l.contains("another server holds it"))
        {
            assert!(Instant::now() < deadline, "the waiting server: {lines:?}");
            std::thread::sleep(Duration::from_millis(200));
            lines.extend(sweep_lines(&mut waiting));
        }
        assert!(
            !sweep_lines(&mut holding)
                .iter()
                .any(|l| l.contains("another server holds it")),
            "the holder sweeps"
        );
        assert!(
            stop(holding).success() && stop(waiting).success(),
            "both stop"
        );
    }

    #[test]
    fn a_server_that_stops_hands_the_sweep_to_the_other_at_once() {
        let w = world();
        let (first, _other, second) = two_sweeping(&w);
        let holder = holder_pid(&until_sweep_held(&w.db));
        let (holding, waiting) = if holder == first.running.0.id() {
            (first, second)
        } else {
            (second, first)
        };
        let next = waiting.running.0.id();
        assert!(stop(holding).success(), "the holder stops");
        until_sweep_held_by(&w.db, next);
        assert!(stop(waiting).success(), "the other stops");
    }

    #[test]
    fn a_server_killed_keeps_the_sweep_until_its_lease_ends_by_the_database_s_clock() {
        let w = world();
        let (first, _other, second) = two_sweeping(&w);
        let holder = until_sweep_held(&w.db);
        let (mut holding, waiting) = if holder_pid(&holder) == first.running.0.id() {
            (first, second)
        } else {
            (second, first)
        };
        holding.running.0.kill().expect("SIGKILL");
        holding.running.0.wait().expect("reaped");
        let watched = Instant::now();
        while watched.elapsed() < Duration::from_secs(3) {
            assert_eq!(
                sweep_holder(&w.db),
                holder,
                "the lease of a killed server is held until it ends"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
        w.db.as_owner(
            "BEGIN; SET LOCAL vcon.tenant = 'registry'; UPDATE vcon.lease SET expires_at = now() \
             - interval '1 second' WHERE name = 'sweep'; COMMIT",
        );
        until_sweep_held_by(&w.db, waiting.running.0.id());
        assert!(stop(waiting).success(), "the other stops");
    }

    #[test]
    fn a_command_beside_runs_while_two_servers_serve_and_a_command_alone_is_refused() {
        let w = world();
        let first = started(&w.s);
        let mut other = another_host(&w);
        other.token = w.s.token.clone();
        let second = started(&other);
        assert_eq!(
            ok(&w.s, &["tenant", "list"]).len(),
            1,
            "a command beside lists the tenant"
        );
        let third = another_host(&w);
        let said = refusal(&third, &["tenant", "create", "other"]);
        assert!(
            said.contains("a server or another command holds this database's locks"),
            "a command alone waits for both servers: {said}"
        );
        assert!(stop(first).success() && stop(second).success(), "both stop");
    }

    #[test]
    fn a_second_server_on_the_data_directory_is_refused_before_the_database() {
        let w = world();
        let _first = started(&w.s);
        let said = serve_refusal(&w.s);
        assert!(
            said.contains("data directory") && !said.contains("catalog.postgres"),
            "the data directory's lock comes first: {said}"
        );
    }

    #[test]
    fn a_wrong_master_key_is_refused_and_names_the_database() {
        let w = world();
        with_master(&w.s, &new_master(&w.s));
        let said = serve_refusal(&w.s);
        assert!(
            said.contains(
                "the master key is not the one the registry in the catalog database was made under"
            ) && !said.contains("server.sqlite"),
            "the registry is not a file: {said}"
        );
        let command = refusal(&w.s, &["tenant", "list"]);
        assert!(
            command.contains("the registry in the catalog database was made under"),
            "a command says the same: {command}"
        );
    }

    #[test]
    fn a_database_never_migrated_is_refused_with_the_command_to_run() {
        let w = unmigrated();
        let said = serve_refusal(&w.s);
        assert!(
            said.contains("the database has no vCon schema: run vcon-server migrate"),
            "{said}"
        );
    }

    #[test]
    fn a_schema_older_than_the_binary_is_refused_with_the_command_to_run() {
        let w = world();
        let newest = super::postgres_schema_version();
        w.db.as_owner(&format!(
            "DELETE FROM vcon.schema_version WHERE version = {newest}"
        ));
        let said = serve_refusal(&w.s);
        assert!(
            said.contains(&format!(
                "the database schema is version {}, older than this binary's {newest}: run \
                 vcon-server migrate",
                newest - 1
            )),
            "{said}"
        );
        let command = refusal(&w.s, &["tenant", "list"]);
        assert!(command.contains("older than this binary's"), "{command}");
    }

    #[test]
    fn a_schema_newer_than_the_binary_is_refused_and_says_to_upgrade() {
        let w = world();
        let newer = super::postgres_schema_version() + 1;
        w.db.as_owner(&format!(
            "INSERT INTO vcon.schema_version (version) VALUES ({newer})"
        ));
        let said = serve_refusal(&w.s);
        assert!(
            said.contains(&format!(
                "the database schema is newer than this binary (version {newer}, this binary {}): \
                 upgrade this server",
                newer - 1
            )),
            "{said}"
        );
    }

    #[test]
    fn a_bucket_another_database_claimed_is_refused() {
        let w = world();
        let first = started(&w.s);
        assert!(
            stop(first).success(),
            "the first database claims the bucket"
        );
        let other = setup();
        let second_db = pg::Db::fresh();
        on_database(&other, "ca.pem", &second_db.name, &w.bucket);
        migrate(&other);
        let said = serve_refusal(&other);
        assert!(
            said.contains(&w.bucket) && said.contains("belongs to another database"),
            "the bucket and what claimed it: {said}"
        );
        assert_eq!(
            second_db.as_owner(
                "ALTER TABLE vcon.storage_claim DISABLE ROW LEVEL SECURITY; \
                 SELECT count(*) FROM vcon.storage_claim"
            ),
            ["0"],
            "the second database keeps no claim"
        );
    }

    #[test]
    fn migrate_is_refused_while_a_server_serves_the_database() {
        let w = world();
        let _server = started(&w.s);
        let said = migrate_refusal(&w.s);
        assert!(
            said.contains("catalog.postgres: another server or command holds the database's locks"),
            "{said}"
        );
    }

    #[test]
    fn migrate_is_refused_while_a_command_runs_beside_no_server() {
        let w = world();
        // A session that holds the commands' lock shared, as a command
        // beside a server does for as long as it runs.
        let holder = std::thread::spawn({
            let name = w.db.name.clone();
            move || {
                // The commands' lock (COMMANDS_LOCK in
                // backend/postgres/schema.rs).
                pg::tester(
                    &name,
                    "SELECT pg_advisory_lock_shared(x'76636f6e434d0001'::bigint); \
                     SELECT pg_sleep(4)",
                )
            }
        });
        until_locks_held(&w.db, "1");
        let said = migrate_refusal(&w.s);
        assert!(
            said.contains("catalog.postgres: another server or command holds the database's locks"),
            "{said}"
        );
        holder.join().expect("the holder").expect("held and slept");
    }

    #[test]
    fn a_command_that_runs_alone_is_refused_while_another_host_serves() {
        let w = world();
        let _server = started(&w.s);
        let other = another_host(&w);
        let said = refusal(&other, &["tenant", "create", "beta"]);
        assert!(
            said.contains("a server or another command holds this database's locks"),
            "{said}"
        );
        let rotation = refusal(
            &other,
            &["rekey", "master", "--new-master", &new_master(&other)],
        );
        assert!(
            rotation.contains("a server or another command holds this database's locks"),
            "a master rotation runs with every server stopped: {rotation}"
        );
    }

    #[test]
    fn backup_on_postgresql_is_refused_and_says_what_to_use() {
        let w = world();
        let to = w.s.dir.path().join("backup");
        let said = refusal(&w.s, &["backup", to.to_str().expect("UTF-8")]);
        assert!(
            said.contains("back up the catalog database with pg_dump"),
            "{said}"
        );
        assert!(!to.exists(), "nothing is left at the backup's path");
    }

    #[test]
    fn storage_move_objects_on_postgresql_is_refused_and_says_why() {
        let w = world();
        let said = refusal(&w.s, &["storage", "move-objects"]);
        assert!(
            said.contains("there is nothing to move")
                && said.contains("[catalog] and [catalog.postgres] tables removed"),
            "{said}"
        );
    }

    #[test]
    fn a_pool_of_one_connection_is_refused_and_names_the_setting() {
        let w = world();
        let text = std::fs::read_to_string(&w.s.config).expect("reads");
        std::fs::write(&w.s.config, format!("{text}pool = 1\n")).expect("writes");
        let said = serve_refusal(&w.s);
        assert!(said.contains("catalog.postgres.pool is 1"), "{said}");
    }

    // The edges.

    #[test]
    fn the_data_directory_of_a_postgresql_server_holds_only_its_locks() {
        let w = world();
        let server = started(&w.s);
        store_example(&server, &w.s);
        assert!(stop(server).success(), "stops");
        assert_eq!(
            data_files(&w.s),
            ["lock", "lock.commands"],
            "no server.sqlite, no tenants directory, no storage.claim"
        );
    }

    #[test]
    fn a_killed_server_leaves_the_database_free_for_the_next() {
        let w = world();
        let mut server = started(&w.s);
        store_example(&server, &w.s);
        server.running.0.kill().expect("SIGKILL");
        server.running.0.wait().expect("ends");
        // PostgreSQL frees the lock when it sees the session closed.
        until_locks_held(&w.db, "0");
        let next = started(&w.s);
        assert_eq!(read_example(&next, &w.s).0, 200, "what was stored reads");
    }

    #[test]
    fn a_sigterm_at_the_serving_line_stops_a_postgresql_server_cleanly() {
        let w = world();
        for round in 0..5 {
            let status = stop(started(&w.s));
            assert!(status.success(), "round {round}: {status:?}");
        }
    }

    #[test]
    fn a_master_rotation_asked_for_again_changes_nothing_and_exits_0() {
        let w = world();
        let new = new_master(&w.s);
        ok(&w.s, &["rekey", "master", "--new-master", &new]);
        let again = ok(&w.s, &["rekey", "master", "--new-master", &new]);
        assert!(
            again[0]["master_key_id"].is_string(),
            "the run that was cut off after its commit ends as the first did: {again:?}"
        );
        with_master(&w.s, &new);
        assert_eq!(ok(&w.s, &["tenant", "list"]).len(), 1, "under the new key");
    }

    #[test]
    fn a_command_beside_no_server_runs_on_postgresql() {
        let w = world();
        let keys = ok(&w.s, &["key", "list"]);
        assert_eq!(keys.len(), 1, "the key made for the tenant");
        assert_eq!(locks_held(&w.db), "0", "and it left no lock");
    }

    #[test]
    fn a_refused_start_gives_the_database_up() {
        let w = world();
        with_master(&w.s, &new_master(&w.s));
        serve_refusal(&w.s);
        assert_eq!(
            locks_held(&w.db),
            "0",
            "a start refused after it connected holds nothing"
        );
    }

    // What must be refused.

    #[test]
    fn serve_refuses_a_postgresql_server_whose_certificate_another_authority_signed() {
        let s = setup();
        on_postgres(&s, "wrong-ca.pem");
        let text = stderr(&refused(s3::with_keys(serve(&s))));
        assert!(
            text.contains("not signed by an authority in catalog.postgres.ca_file"),
            "{text}"
        );
    }
}

/// `serve` with an `[operator]` table: a second listener that serves
/// operator keys only, while `listen` serves tenant keys only.
mod operator_listener {
    use super::*;

    /// `setup`, with an operator key made, and `table` added to the
    /// configuration.
    fn setup_with(table: &str) -> (Setup, String) {
        let s = setup();
        let operator = registry(&s)
            .create_key(Actor::Cli, None, Scopes::of(&[Scope::Admin]), "operator")
            .expect("an operator key")
            .token;
        let mut text = std::fs::read_to_string(&s.config).expect("read");
        text.push_str(table);
        std::fs::write(&s.config, text).expect("write");
        (s, operator)
    }

    const TABLE: &str = "\n[operator]\nlisten = \"127.0.0.1:0\"\n";

    #[test]
    fn the_operator_line_and_serving_come_before_the_first_sweep() {
        let (s, _) = setup_with(TABLE);
        let mut started = start(serve(&s));
        assert_eq!(
            background_before_serving(&started),
            Vec::<String>::new(),
            "no background line before serving"
        );
        assert_eq!(
            started.early.back().map(|l| l.contains("operator_listen=")),
            Some(true),
            "the operator line just before serving: {:?}",
            started.early
        );
        assert!(
            started
                .line_with("purge sweep", Duration::from_secs(20))
                .is_some(),
            "the first sweep is logged after serving"
        );
    }

    /// The address the operator listener's line names.
    fn operator_addr(started: &mut Started) -> SocketAddr {
        let line = started
            .line_with("operator_listen=", Duration::from_secs(20))
            .expect("a line that names the operator listener");
        line.split_whitespace()
            .find_map(|f| f.strip_prefix("operator_listen="))
            .expect("the field")
            .parse()
            .expect("an address")
    }

    /// A client that trusts `pem` and reaches `addr` as localhost.
    fn client(pem: &str, addr: SocketAddr) -> reqwest::Client {
        reqwest::Client::builder()
            .tls_certs_only([reqwest::Certificate::from_pem(pem.as_bytes()).expect("pem")])
            .resolve("localhost", addr)
            .no_proxy()
            .timeout(Duration::from_secs(20))
            .build()
            .expect("a client")
    }

    /// The status of `GET path` at `addr` with `token`, and the last part
    /// of the problem type when the answer is a problem.
    async fn get(pem: &str, addr: SocketAddr, path: &str, token: &str) -> (u16, String) {
        let answer = client(pem, addr)
            .get(format!("https://localhost:{}{path}", addr.port()))
            .bearer_auth(token)
            .send()
            .await
            .expect("an answer");
        let status = answer.status().as_u16();
        let problem = answer
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|body| body["type"].as_str().map(str::to_owned))
            .and_then(|url| url.rsplit('/').next().map(str::to_owned))
            .unwrap_or_default();
        (status, problem)
    }

    fn stop(started: &mut Started) {
        send(&started.running, Signal::TERM);
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            if let Some(status) = started.running.0.try_wait().expect("wait") {
                break status;
            }
            assert!(Instant::now() < deadline, "serve did not stop on SIGTERM");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(status.success(), "it stopped cleanly: {status:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn each_listener_serves_its_own_kind_of_key_and_refuses_the_other() {
        let (s, operator) = setup_with(TABLE);
        let mut started = start(serve(&s));
        let (tenant_addr, operator_addr) = (started.addr, operator_addr(&mut started));
        assert_ne!(tenant_addr, operator_addr, "two sockets");

        assert_eq!(
            get(&s.pem, tenant_addr, "/key", &s.token).await.0,
            200,
            "a tenant key on the tenant listener"
        );
        assert_eq!(
            get(&s.pem, operator_addr, "/admin/tenants", &operator)
                .await
                .0,
            200,
            "an operator key on the operator listener"
        );
        assert_eq!(
            get(&s.pem, tenant_addr, "/admin/tenants", &operator).await,
            (403, "wrong-listener".to_owned()),
            "an operator key on the tenant listener"
        );
        assert_eq!(
            get(&s.pem, operator_addr, "/vcons", &s.token).await,
            (403, "wrong-listener".to_owned()),
            "a tenant key on the operator listener"
        );
        stop(&mut started);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn without_the_table_the_one_listener_serves_both_kinds_as_before() {
        let (s, operator) = setup_with("");
        let mut started = start(serve(&s));
        let addr = started.addr;
        assert_eq!(
            get(&s.pem, addr, "/key", &s.token).await.0,
            200,
            "a tenant key"
        );
        assert_eq!(
            get(&s.pem, addr, "/admin/tenants", &operator).await.0,
            200,
            "an operator key"
        );
        assert_eq!(
            started.line_with("operator_listen=", Duration::from_millis(300)),
            None,
            "no operator listener is named"
        );
        stop(&mut started);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn both_listeners_serve_the_console_without_a_key() {
        let (s, _) = setup_with(TABLE);
        let mut started = start(serve(&s));
        for addr in [started.addr, operator_addr(&mut started)] {
            let answer = client(&s.pem, addr)
                .get(format!("https://localhost:{}/console/", addr.port()))
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status(), 200, "{addr}");
        }
        stop(&mut started);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_operator_listener_presents_its_own_certificate_when_it_has_one() {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
            .expect("a certificate");
        let own_pem = made.cert.pem();
        let (s, operator) = setup_with("");
        let (cert, key) = (s.dir.path().join("ops.pem"), s.dir.path().join("ops.key"));
        std::fs::write(&cert, &own_pem).expect("write");
        std::fs::write(&key, made.signing_key.serialize_pem()).expect("write");
        chmod(&key, 0o600);
        let mut text = std::fs::read_to_string(&s.config).expect("read");
        text.push_str(&format!(
            "{TABLE}\n[operator.tls]\ncert = \"{}\"\nkey = \"{}\"\n",
            cert.display(),
            key.display()
        ));
        std::fs::write(&s.config, text).expect("write");
        let mut started = start(serve(&s));
        let (tenant_addr, operator_addr) = (started.addr, operator_addr(&mut started));

        assert_eq!(
            get(&own_pem, operator_addr, "/key", &operator).await.0,
            200,
            "the operator listener, trusted by its own certificate"
        );
        assert_eq!(
            get(&s.pem, tenant_addr, "/key", &s.token).await.0,
            200,
            "the tenant listener, trusted by the server's"
        );
        let crossed = client(&s.pem, operator_addr)
            .get(format!("https://localhost:{}/key", operator_addr.port()))
            .bearer_auth(&operator)
            .send()
            .await;
        assert!(
            crossed.is_err(),
            "the operator listener does not present the server's certificate: {crossed:?}"
        );
        stop(&mut started);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sigterm_stops_both_listeners() {
        let (s, _) = setup_with(TABLE);
        let mut started = start(serve(&s));
        let (tenant_addr, operator_addr) = (started.addr, operator_addr(&mut started));
        for addr in [tenant_addr, operator_addr] {
            assert!(
                std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(5)).is_ok(),
                "{addr} listens while the server runs"
            );
        }
        // `stop` waits for the process to end and holds its exit status to
        // success. A process that has ended holds no socket, so both
        // listeners are closed. The two ports are not tried after: they
        // are free from that moment, and another test's server, started
        // on a port the system chooses, may be given one of them and
        // accept the connection.
        stop(&mut started);
        assert!(
            matches!(started.running.0.try_wait(), Ok(Some(status)) if status.success()),
            "the one process that held both listeners has ended"
        );
    }

    #[test]
    fn the_serving_line_still_names_the_tenant_listener() {
        let (s, _) = setup_with(TABLE);
        let mut started = start(serve(&s));
        let tenant_addr = started.addr;
        let operator_addr = operator_addr(&mut started);
        assert_ne!(tenant_addr.port(), 0, "the port bound");
        assert_ne!(operator_addr.port(), 0, "the port bound");
        assert_ne!(tenant_addr.port(), operator_addr.port(), "a port each");
        assert!(tenant_addr.ip().is_loopback(), "{tenant_addr}");
        assert!(operator_addr.ip().is_loopback(), "{operator_addr}");
    }

    #[test]
    fn the_operator_listener_is_named_before_the_serving_line() {
        // A script that waits for the serving line finds both listeners
        // bound when it sees it.
        let (s, _) = setup_with(TABLE);
        let started = start(serve(&s));
        assert!(
            started
                .early
                .iter()
                .any(|line| line.contains("operator_listen=127.0.0.1:")),
            "named before the serving line: {:?}",
            started.early
        );
    }

    #[test]
    fn an_operator_address_that_is_taken_stops_the_start() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = taken.local_addr().expect("addr");
        let (s, _) = setup_with(&format!("\n[operator]\nlisten = \"{addr}\"\n"));
        let text = stderr(&refused(serve(&s)));
        assert!(
            text.contains("the operator listening address cannot be bound: Address already in use"),
            "{text}"
        );
        assert!(
            text.contains(&format!("(operator.listen = \"{addr}\")")),
            "names the setting: {text}"
        );
    }

    #[test]
    fn a_tenant_address_that_is_taken_is_still_named_as_the_listening_address() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = taken.local_addr().expect("addr");
        let (s, _) = setup_with(TABLE);
        let text = std::fs::read_to_string(&s.config).expect("read").replace(
            "listen = \"127.0.0.1:0\"\ndata_dir",
            &format!("listen = \"{addr}\"\ndata_dir"),
        );
        std::fs::write(&s.config, text).expect("write");
        let text = stderr(&refused(serve(&s)));
        assert!(
            text.contains("the listening address cannot be bound: Address already in use"),
            "{text}"
        );
        let port = addr.port();
        assert!(
            text.contains(&format!("has port {port} (listen = \"{addr}\")"))
                && text.contains(&format!("ss -ltnp 'sport = :{port}'")),
            "names the port, the setting and how to find the program: {text}"
        );
        assert!(!text.contains("operator"), "{text}");
    }

    #[test]
    fn the_tenant_listeners_own_socket_stops_the_start_and_names_the_key() {
        let (s, _) = setup_with("\n[operator]\nlisten = \"127.0.0.1:8443\"\n");
        let text = std::fs::read_to_string(&s.config).expect("read").replace(
            "listen = \"127.0.0.1:0\"\ndata_dir",
            "listen = \"127.0.0.1:8443\"\ndata_dir",
        );
        std::fs::write(&s.config, text).expect("write");
        let text = stderr(&refused(serve(&s)));
        assert!(text.contains("operator.listen: 127.0.0.1:8443"), "{text}");
    }

    #[test]
    fn an_operator_key_file_other_users_may_read_stops_the_start_and_names_the_fix() {
        let (s, _) = setup_with("");
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
            .expect("a certificate");
        let (cert, key) = (s.dir.path().join("ops.pem"), s.dir.path().join("ops.key"));
        std::fs::write(&cert, made.cert.pem()).expect("write");
        std::fs::write(&key, made.signing_key.serialize_pem()).expect("write");
        chmod(&key, 0o644);
        let mut text = std::fs::read_to_string(&s.config).expect("read");
        text.push_str(&format!(
            "{TABLE}\n[operator.tls]\ncert = \"{}\"\nkey = \"{}\"\n",
            cert.display(),
            key.display()
        ));
        std::fs::write(&s.config, text).expect("write");
        let text = stderr(&refused(serve(&s)));
        let path = key.display();
        assert!(
            text.contains(&format!(
                "the operator listener's TLS certificate or key cannot be used: operator.tls.key {path}: other users may read or change the file (mode 0644); run `chmod 600 {path}`"
            )),
            "{text}"
        );
    }

    #[test]
    fn an_operator_certificate_that_is_missing_stops_the_start() {
        let (s, _) = setup_with("");
        let mut text = std::fs::read_to_string(&s.config).expect("read");
        text.push_str(&format!(
            "{TABLE}\n[operator.tls]\ncert = \"{}\"\nkey = \"{}\"\n",
            s.dir.path().join("missing.pem").display(),
            s.tls_key.display()
        ));
        std::fs::write(&s.config, text).expect("write");
        let text = stderr(&refused(serve(&s)));
        assert!(
            text.contains("the operator listener's TLS certificate or key cannot be used"),
            "{text}"
        );
    }

    #[test]
    fn an_operator_table_without_its_address_stops_the_start_and_names_the_key() {
        let (s, _) = setup_with("\n[operator]\n");
        let text = stderr(&refused(serve(&s)));
        assert!(text.contains("`listen`"), "{text}");
    }

    /// Each listener has its own places: with one connection at once, a
    /// silent connection that holds the tenant listener's place takes
    /// nothing from the operator listener.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_full_tenant_listener_takes_no_place_from_the_operator_listener() {
        let (s, operator) = setup_with(TABLE);
        let text = std::fs::read_to_string(&s.config)
            .expect("read")
            .replace("[limits]\n", "[limits]\nconnections = 1\n");
        assert!(text.contains("connections = 1"), "the key was written");
        std::fs::write(&s.config, text).expect("write");
        let mut started = start(serve(&s));
        let (tenant_addr, operator_addr) = (started.addr, operator_addr(&mut started));
        let _silent = std::net::TcpStream::connect(tenant_addr).expect("connects");
        // The tenant listener has taken the silent connection once it
        // finds its one place held, which it logs with its address.
        let line = started
            .line_with("the listener is full", Duration::from_secs(10))
            .expect("the silent connection holds the tenant listener's place");
        assert!(
            line.contains(&format!("listener={tenant_addr}")),
            "the tenant listener is the full one: {line}"
        );
        let begun = Instant::now();
        assert_eq!(
            get(&s.pem, operator_addr, "/key", &operator).await.0,
            200,
            "the operator listener answers"
        );
        assert!(
            begun.elapsed() < Duration::from_secs(5),
            "at once, not after the tenant listener's handshake limit: {:?}",
            begun.elapsed()
        );
        let waiting = client(&s.pem, tenant_addr)
            .get(format!("https://localhost:{}/key", tenant_addr.port()))
            .bearer_auth(&s.token)
            .timeout(Duration::from_secs(2))
            .send()
            .await;
        assert!(
            waiting.is_err(),
            "the tenant listener's one place is held: {waiting:?}"
        );
        stop(&mut started);
    }

    /// Each listener's times of being full are counted under its own
    /// configuration key, and logged with its own address.
    #[tokio::test(flavor = "multi_thread")]
    async fn each_listener_that_is_full_is_counted_under_its_own_key() {
        for operator_is_full in [true, false] {
            let (s, _operator) = setup_with(TABLE);
            let text = std::fs::read_to_string(&s.config)
                .expect("read")
                .replace("[limits]\n", "[limits]\nconnections = 1\n");
            assert!(text.contains("connections = 1"), "the key was written");
            std::fs::write(&s.config, text).expect("write");
            let mut started = start(serve(&s));
            let (tenant_addr, operator_addr) = (started.addr, operator_addr(&mut started));
            let (full, other, key, other_key) = if operator_is_full {
                (operator_addr, tenant_addr, "operator.listen", "listen")
            } else {
                (tenant_addr, operator_addr, "listen", "operator.listen")
            };
            let _silent = std::net::TcpStream::connect(full).expect("connects");
            let line = started
                .line_with("the listener is full", Duration::from_secs(10))
                .expect("a warning that a listener is full");
            assert!(
                line.contains(&format!("listener={full}")),
                "the full listener's address: {line}"
            );
            assert!(
                !line.contains(&format!("listener={other}")),
                "not the other's: {line}"
            );
            let records = listener_full_records_at(&s, key, 1);
            assert_eq!(times_full(&records, key), 1, "{key}: {records:?}");
            assert_eq!(
                times_full(&records, other_key),
                0,
                "{other_key}: {records:?}"
            );
            stop(&mut started);
        }
    }
}

/// Without a certificate there is no server: no plain HTTP takes its place,
/// and the refusal gives both ways to one, with the command.
#[test]
fn a_start_without_a_certificate_is_refused_with_the_two_ways_to_one() {
    let s = setup();
    let text = std::fs::read_to_string(&s.config).expect("the configuration");
    let without_table: String = text
        .lines()
        .filter(|l| !l.starts_with("[tls]") && !l.starts_with("cert") && !l.starts_with("key"))
        .map(|l| format!("{l}\n"))
        .collect();
    let without_file = text.replace("cert.pem", "missing.pem");
    for (changed, starts) in [
        (without_table, "configuration: missing field `tls`: "),
        (without_file, "the TLS certificate cannot be used: "),
    ] {
        assert_ne!(changed, text, "the certificate is taken away");
        std::fs::write(&s.config, changed).expect("write");
        let said = stderr(&refused(serve(&s)));
        for words in [
            starts,
            "has no plain HTTP mode",
            "set tls.cert and tls.key to a certificate you have",
            "`vcon-server cert create --name vcon.example.com --dir /etc/vcon-server`",
        ] {
            assert!(said.contains(words), "it says {words:?}: {said}");
        }
    }
}

/// A service over plain HTTP is warned of at each start, before anything is
/// sent to it: here nothing listens, so the start then stops.
#[cfg(feature = "s3")]
#[test]
fn a_start_with_plain_http_storage_warns_before_it_reaches_it() {
    let s = setup();
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("a free port");
    with_table(
        &s,
        &format!(
            "\n[storage]\nobjects = \"s3\"\n[storage.s3]\nregion = \"us-east-1\"\nbucket = \"b\"\n\
             endpoint = \"http://{closed}\"\nallow_http = true\ntimeout = 1\n"
        ),
    );
    // Nothing goes to a proxy that the environment names.
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    proxy.set_nonblocking(true).expect("nonblocking");
    let proxy_url = format!("http://{}", proxy.local_addr().expect("its address"));
    for start in ["the first start", "the next start"] {
        let mut command = serve(&s);
        for name in ["HTTP_PROXY", "http_proxy", "ALL_PROXY"] {
            command.env(name, &proxy_url);
        }
        command
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .env("AWS_ACCESS_KEY_ID", "id")
            .env("AWS_SECRET_ACCESS_KEY", "secret");
        let said = stderr(&refused(command));
        let at = |words: &str| {
            said.find(words)
                .unwrap_or_else(|| panic!("{start} says {words:?}: {said}"))
        };
        assert!(
            at(" WARN vcon_server::plain_http: storage.s3.allow_http = true: ")
                < at("the storage cannot be used"),
            "{start}: warned before the storage was reached: {said}"
        );
        at(" WARN vcon_server::plain_http: storage.s3.access_key_id is not set: ");
        assert!(proxy.accept().is_err(), "{start}: the proxy got nothing");
    }
}

/// A certificate or key file that is not PEM stops the start: the server
/// names the file and the kind of fault, and shows nothing of the file.
#[test]
fn an_unreadable_certificate_or_key_is_named_without_its_content() {
    let s = setup();
    let cert = s.dir.path().join("cert.pem");
    for (path, label, named) in [
        (&cert, "CERTIFICATE", "tls.cert"),
        (&s.tls_key, "PRIVATE KEY", "tls.key"),
    ] {
        let good = std::fs::read(path).expect("read");
        for (fault, text) in broken_pem::unreadable(label) {
            std::fs::write(path, text).expect("write");
            let message = stderr(&refused(serve(&s)));
            named_with_its_fault(&message, named, path, fault);
        }
        std::fs::write(path, good).expect("write");
    }
}

/// The message names the file by its setting and its path, says what is
/// wrong with it, and shows nothing of it.
fn named_with_its_fault(message: &str, named: &str, path: &std::path::Path, fault: &str) {
    let file = format!("{named} {}: ", path.display());
    let why = message.split_once(&file).map(|(_, why)| why);
    assert!(
        why.is_some_and(
            |w| w.starts_with("not PEM that can be read") || w.starts_with("the file holds no")
        ),
        "{named}, {fault}: {message}"
    );
    broken_pem::assert_no_content(message, fault);
}

/// The operator listener's files are named in the same way.
#[test]
fn an_unreadable_operator_certificate_or_key_is_named_without_its_content() {
    let s = setup();
    let (cert, key) = (
        s.dir.path().join("operator.pem"),
        s.dir.path().join("operator.key"),
    );
    let mut text = std::fs::read_to_string(&s.config).expect("read");
    text.push_str(&format!(
        "\n[operator]\nlisten = \"127.0.0.1:0\"\n[operator.tls]\ncert = {cert:?}\nkey = {key:?}\n"
    ));
    std::fs::write(&s.config, text).expect("write");
    for (path, label, named) in [
        (&cert, "CERTIFICATE", "operator.tls.cert"),
        (&key, "PRIVATE KEY", "operator.tls.key"),
    ] {
        for (from, to) in [
            (s.dir.path().join("cert.pem"), &cert),
            (s.tls_key.clone(), &key),
        ] {
            std::fs::copy(from, to).expect("copied");
        }
        for (fault, text) in broken_pem::unreadable(label) {
            std::fs::write(path, text).expect("write");
            let message = stderr(&refused(serve(&s)));
            assert!(
                message.contains("the operator listener's TLS"),
                "{fault}: {message}"
            );
            named_with_its_fault(&message, named, path, fault);
        }
    }
}

/// `jwk` names the file it cannot read, and prints nothing of it.
#[test]
fn jwk_names_an_unreadable_file_and_shows_no_content() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("key.pem");
    for label in ["PRIVATE KEY", "PUBLIC KEY", "CERTIFICATE"] {
        for (fault, text) in broken_pem::unreadable(label) {
            std::fs::write(&file, text).expect("write");
            let output = Command::new(env!("CARGO_BIN_EXE_vcon-server"))
                .arg("jwk")
                .arg(&file)
                .output()
                .expect("runs");
            assert!(!output.status.success(), "{label}, {fault}: refused");
            let message = stderr(&output);
            assert!(message.contains("key.pem: "), "{label}, {fault}: {message}");
            broken_pem::assert_no_content(&message, fault);
            let printed = String::from_utf8_lossy(&output.stdout);
            broken_pem::assert_no_content(&printed, fault);
        }
    }
}
