// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Sealed backups through the program itself: what each command prints and
//! exits with, a backup through standard output and input, and the memory
//! a large one takes.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

struct World {
    dir: tempfile::TempDir,
}

fn server(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vcon-server"));
    command.args(args);
    command
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// The report of a command that must exit 0.
fn ok(command: &mut Command) -> Value {
    let out = command.output().expect("the binary runs");
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    serde_json::from_slice(&out.stdout).expect("one line of JSON")
}

impl World {
    /// A server with a tenant, two custodians, and sealing configured.
    fn new() -> World {
        use std::os::unix::fs::PermissionsExt as _;
        let world = World {
            dir: tempfile::tempdir().expect("dir"),
        };
        std::fs::create_dir(world.at("data")).expect("data");
        std::fs::write(world.at("master.key"), [0x42; 32]).expect("the master key");
        std::fs::set_permissions(
            world.at("master.key"),
            std::fs::Permissions::from_mode(0o600),
        )
        .expect("chmod");
        let made = |name: &str, more: &[&str]| -> String {
            let path = world.path(name);
            let said = ok(server(&["backup", "keygen", "--out", &path]).args(more));
            said["id"].as_str().expect("an id").to_owned()
        };
        let a = made("a.key", &["--no-passphrase"]);
        let b = made("b.key", &["--no-passphrase"]);
        made("server.key", &["--signing"]);
        std::fs::write(
            world.at("vcon-server.toml"),
            format!(
                "listen = \"127.0.0.1:1\"\ndata_dir = {:?}\nmaster_key = {:?}\n\
                 [tls]\ncert = \"unused.pem\"\nkey = \"unused.pem\"\n\
                 [backup]\nrequire_sealed = true\nsigning_key = {:?}\n\
                 recipients = [{{ file = {:?}, id = \"{a}\" }}, {{ file = {:?}, id = \"{b}\" }}]\n",
                world.at("data"),
                world.at("master.key"),
                world.at("server.key"),
                world.at("a.key.pub"),
                world.at("b.key.pub"),
            ),
        )
        .expect("the configuration");
        ok(&mut world.configured(&["tenant", "create", "acme"]));
        world
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn path(&self, name: &str) -> String {
        self.at(name).to_str().expect("UTF-8").to_owned()
    }

    fn configured(&self, args: &[&str]) -> Command {
        let mut command = server(args);
        command.arg("--config").arg(self.at("vcon-server.toml"));
        command
    }

    /// The custodian's part of a command line.
    fn keys(&self) -> Vec<String> {
        vec![
            "--key".to_owned(),
            self.path("a.key"),
            "--signer".to_owned(),
            self.path("server.key.pub"),
        ]
    }
}

#[test]
fn a_backup_goes_from_the_server_to_a_checked_directory() {
    let world = World::new();
    let to = world.path("backup.sealed");
    let made = ok(&mut world.configured(&["backup", &to]));
    assert_eq!(
        (&made["made"], &made["number"], &made["to"]),
        (&Value::Bool(true), &Value::from(1), &Value::from(&*to)),
        "what was made, and where"
    );
    let signer = world.path("server.key.pub");
    let verified = ok(&mut server(&["backup", "verify", &to, "--signer", &signer]));
    assert_eq!(verified["backup"], made["backup"], "the same backup");
    let restored = world.path("restored");
    ok(server(&["restore", &to, &restored]).args(world.keys()));
    let checked = world
        .configured(&["check", "--restored", &restored])
        .output()
        .expect("runs");
    assert_eq!(
        checked.status.code(),
        Some(0),
        "the restored directory is whole: {}",
        stderr(&checked)
    );
}

/// Through a pipe both ways: nothing but the backup is on standard output.
#[test]
fn a_backup_goes_through_standard_output_and_input() {
    let world = World::new();
    let made = world.configured(&["backup", "-"]).output().expect("runs");
    assert_eq!(made.status.code(), Some(0), "{}", stderr(&made));
    let report: Value = serde_json::from_str(stderr(&made).trim()).expect("the report");
    assert_eq!(report["made"], true, "it goes to standard error");
    let feed = |bytes: &[u8]| {
        let mut child = server(&["restore", "-", "--rehearse"])
            .args(world.keys())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("runs");
        let mut to = child.stdin.take().expect("its input");
        // A refusal may close the pipe before the end.
        let _ = to.write_all(bytes);
        drop(to);
        child.wait_with_output().expect("ends")
    };
    let whole = feed(&made.stdout);
    assert_eq!(whole.status.code(), Some(0), "{}", stderr(&whole));
    let cut = feed(&made.stdout[..made.stdout.len() - 1]);
    assert_eq!(cut.status.code(), Some(1), "cut short");
    assert!(cut.stdout.is_empty(), "no report of a backup refused");
    assert!(stderr(&cut).contains("cut short"), "{}", stderr(&cut));
}

/// A disk that fills up while a backup is made or restored: nothing has the
/// name asked for, and nothing is left. `ulimit -f` stands for the full
/// disk, with its signal ignored, so that the write fails as it does there.
/// With the signal, the program is killed half way: what it leaves has
/// another name, and the next run removes it.
#[test]
fn a_full_disk_or_a_killed_run_leaves_nothing_under_the_name() {
    let world = World::new();
    std::fs::write(world.at("source"), vec![7; 3 << 20]).expect("written");
    let (to, source) = (world.path("backup.sealed"), world.path("source"));
    let restored = world.path("restored");
    let limited = |ignored: &str, command: &Command| {
        let mut shell = Command::new("sh");
        shell
            .args([
                "-c",
                &format!("{ignored} ulimit -c 0; ulimit -f 2048; exec \"$@\""),
                "sh",
            ])
            .arg(command.get_program())
            .args(command.get_args());
        shell.output().expect("runs")
    };
    let seal = world.configured(&["backup", "seal", &to, &source]);
    let mut restore = server(&["restore", &to, &restored]);
    restore.args(world.keys());
    let there = |name: &str| world.at(name).exists();

    let out = limited("trap '' XFSZ;", &seal);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        !there("backup.sealed") && !there("backup.sealed.partial"),
        "no backup, and no part of one"
    );
    let out = limited("", &seal);
    assert_eq!(out.status.code(), None, "killed by the signal");
    assert!(!there("backup.sealed"), "no backup of that name");
    ok(&mut world.configured(&["backup", "seal", &to, &source]));
    assert!(!there("backup.sealed.partial"), "what was left is gone");

    let out = limited("trap '' XFSZ;", &restore);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        !there("restored") && !there("restored.partial"),
        "no directory, and no part of one"
    );
    let out = limited("", &restore);
    assert_eq!(out.status.code(), None, "killed by the signal");
    assert!(!there("restored"), "no directory of that name");
    ok(&mut restore);
    assert!(
        there("restored/source") && !there("restored.partial"),
        "the next restore is whole, and what was left is gone"
    );
}

#[test]
fn a_plain_backup_is_refused_where_sealing_is_required() {
    let world = World::new();
    let to = world.path("plain");
    let out = world
        .configured(&["backup", &to, "--plain"])
        .output()
        .expect("runs");
    assert_eq!(out.status.code(), Some(1), "refused");
    assert!(
        stderr(&out).contains("backup.require_sealed is set"),
        "{}",
        stderr(&out)
    );
    assert!(!Path::new(&to).exists(), "nothing is written");
}

#[test]
fn a_command_line_that_leaves_out_what_it_needs_does_not_parse() {
    for args in [
        &["backup"][..],
        &["backup", "verify", "x"],
        &["backup", "keygen"],
        &["restore", "x", "y", "--key", "k"],
        &["restore", "x", "--key", "k", "--signer", "s"],
        &[
            "restore",
            "x",
            "y",
            "--rehearse",
            "--key",
            "k",
            "--signer",
            "s",
        ],
        &[
            "restore",
            "x",
            "y",
            "--key",
            "k",
            "--signer",
            "s",
            "--unknown-signer",
        ],
        &[
            "restore", "x", "y", "--key", "k", "--signer", "s", "--config", "c",
        ],
        &["backup", "x", "--plain", "--seal-to", "a", "--config", "c"],
        &["backup", "seal", "x", "--config", "c"],
        &["backup", "seal", "x", "--config", "c", "--", "true"],
    ] {
        let out = server(args).output().expect("runs");
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
    }
}

/// The largest resident size of a child that ran `command`, in KiB, by
/// `wait4`.
#[expect(
    clippy::zombie_processes,
    reason = "wait4 below waits for the child, and gives its resource usage too"
)]
fn peak(command: &mut Command) -> i64 {
    let child = command.stdout(Stdio::null()).spawn().expect("runs");
    let pid = i32::try_from(child.id()).expect("a process id");
    let mut status = 0;
    // SAFETY: rusage is plain numbers, for which zero is a value.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: the child is this process's own and not waited for before;
    // both pointers are to values that outlive the call.
    let waited = unsafe { libc::wait4(pid, &raw mut status, 0, &raw mut usage) };
    assert_eq!(waited, pid, "waited for the child");
    assert_eq!(status, 0, "it exited 0");
    usage.ru_maxrss
}

/// A backup of any size takes the memory of a small one, to make, to verify
/// and to open. `VCON_SERVER_SEALED_MIB` sets the large one's size: 10240
/// before a release, on a machine with that much disk.
///
/// The prefix `resident_memory_` keeps it out of the AddressSanitizer job
/// (.github/workflows/sanitizers.yml): the sanitizer's allocator holds freed
/// memory back, so the resident size there is not what the program needs.
#[test]
fn resident_memory_does_not_grow_with_the_backup() {
    let world = World::new();
    let large = std::env::var("VCON_SERVER_SEALED_MIB")
        .map_or(192, |mib| mib.parse().expect("a number of MiB"));
    let peaks = |mib: u64| -> [i64; 3] {
        let (source, to) = (world.path("source"), world.path("large.sealed"));
        // A file without data on disk: only its size matters.
        let file = std::fs::File::create(&source).expect("made");
        file.set_len(mib << 20).expect("sized");
        let made = peak(&mut world.configured(&["backup", "seal", &to, &source]));
        let signer = world.path("server.key.pub");
        let verified = peak(&mut server(&["backup", "verify", &to, "--signer", &signer]));
        let opened = peak(server(&["restore", &to, "--rehearse"]).args(world.keys()));
        std::fs::remove_file(&to).expect("removed");
        [made, verified, opened]
    };
    let (small, big) = (peaks(8), peaks(large));
    for ((small, big), what) in small.iter().zip(big).zip(["made", "verified", "opened"]) {
        assert!(
            big - small < 8 << 10,
            "{what}: {small} KiB for 8 MiB, {big} KiB for {large} MiB"
        );
    }
}

/// A rotation that cannot list the backups that need the old root key says
/// so: whoever destroys that key must look for them.
#[test]
fn a_rotation_without_a_journal_says_that_it_lists_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    let world = World::new();
    let whole = std::fs::read_to_string(world.at("vcon-server.toml")).expect("the configuration");
    let (without, _) = whole.split_once("[backup]").expect("its table");
    let mut configuration = whole.clone();
    for (n, why) in [
        "backup-journal.jsonl is not there",
        "signing_key is not set",
    ]
    .into_iter()
    .enumerate()
    {
        std::fs::write(world.at("vcon-server.toml"), &configuration).expect("written");
        let new = world.path(&format!("new-{n}.key"));
        std::fs::write(&new, [n as u8 + 1; 32]).expect("a key");
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        let out = world
            .configured(&["rekey", "master", "--new-master", &new])
            .output()
            .expect("runs");
        assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
        assert!(
            stderr(&out).contains(why) && stderr(&out).contains("cannot be listed"),
            "{}",
            stderr(&out)
        );
        configuration = without.replace(&world.path("master.key"), &new);
    }
}
