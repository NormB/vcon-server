// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! Who may use the data directory at once. `serve` runs alone among
//! servers; a command that rewrites the registry or the tenants' catalogs
//! runs alone; the other commands run beside a server and beside each
//! other, but never beside a command that runs alone.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt};
use std::path::Path;
use std::time::{Duration, Instant};
use std::{fmt, io};

/// How a process shares the data directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sharing {
    /// A server: never beside another server or a command that runs alone.
    /// Two servers on one directory would each recover its tenants at open,
    /// and one's recovery could remove a write the other has under way.
    Serve,
    /// A command that runs with nothing else in the data directory.
    Alone,
    /// A command that runs beside a server and other such commands.
    Beside,
}

/// The work a process does in the data directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Serve,
    TenantCreate,
    TenantList,
    TenantSetRetention,
    TenantRemove,
    TenantSetMetadata,
    TenantLimits,
    TenantRecount,
    TenantSetRoleCap,
    TenantRoleCap,
    ExportParquet,
    KeyCreate,
    KeyList,
    KeyRevoke,
    UserAdd,
    UserList,
    UserDeactivate,
    MembershipGrant,
    MembershipRevoke,
    RekeyTenant,
    RekeyMaster,
    AuditExport,
    AuditVerify,
    AuditErasuresMissing,
    Check,
    Recheck,
    Backup,
    StorageMoveObjects,
    CatalogMove,
}

impl Work {
    /// How this work shares the data directory.
    pub fn sharing(self) -> Sharing {
        match self {
            Work::Serve => Sharing::Serve,
            Work::TenantCreate
            | Work::TenantRemove
            | Work::RekeyTenant
            | Work::RekeyMaster
            | Work::Check
            | Work::Recheck
            | Work::AuditErasuresMissing
            | Work::StorageMoveObjects
            | Work::CatalogMove => Sharing::Alone,
            Work::TenantList
            | Work::TenantSetRetention
            | Work::KeyCreate
            | Work::KeyList
            | Work::KeyRevoke
            | Work::UserAdd
            | Work::UserList
            | Work::UserDeactivate
            | Work::MembershipGrant
            | Work::MembershipRevoke
            | Work::AuditExport
            | Work::AuditVerify
            | Work::Backup
            | Work::TenantSetMetadata
            | Work::TenantLimits
            | Work::TenantRecount
            | Work::TenantSetRoleCap
            | Work::TenantRoleCap
            | Work::ExportParquet => Sharing::Beside,
        }
    }
}

/// The data directory's locks, held while this value lives: the open files
/// are kept only for their locks.
#[derive(Debug)]
pub struct DataDirLock {
    _held: Vec<File>,
}

/// Why the data directory could not be taken.
#[derive(Debug)]
pub enum LockError {
    /// Something that may not run beside this `Sharing` holds it.
    InUse(Sharing),
    /// A lock file could not be opened or locked.
    Io(io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockError::InUse(Sharing::Serve) => f.write_str(
                "the data directory is in use by another vcon-server or a command that runs alone",
            ),
            LockError::InUse(Sharing::Alone) => f.write_str(
                "the data directory is in use; stop the server and any other command first",
            ),
            LockError::InUse(Sharing::Beside) => {
                f.write_str("the data directory is in use by a command that runs alone")
            }
            LockError::Io(e) => write!(f, "the data directory cannot be locked: {e}"),
        }
    }
}

/// Takes the data directory for work that shares it as `sharing`, or says
/// what holds it.
///
/// Two lock files carry the rule: `lock`, taken exclusively by a server and
/// by a command that runs alone, and `lock.commands`, shared by commands
/// that run beside a server and taken exclusively by one that runs alone.
///
/// While it holds `lock`, a server keeps its process id in it, for the
/// reader. Only a server writes it: a command, even one that runs alone,
/// leaves both lock files as it found them, so a command that changes no
/// data (`check`) changes no byte of the data directory. An id that a
/// server which was killed left there stays until the next server writes
/// its own; [`stop`] never reads it, as it finds the holder in
/// `/proc/locks` and checks that it serves.
pub fn lock(dir: &Path, sharing: Sharing) -> Result<DataDirLock, LockError> {
    let take = |name: &str, how| {
        flock(&dir.join(name), how).map_err(|e| match e.kind() {
            io::ErrorKind::WouldBlock => LockError::InUse(sharing),
            _ => LockError::Io(e),
        })
    };
    let held = match sharing {
        Sharing::Serve => {
            let mut servers = take(SERVERS, libc::LOCK_EX)?;
            record(&mut servers, &format!("{}\n", std::process::id())).map_err(LockError::Io)?;
            vec![servers]
        }
        Sharing::Alone => vec![
            take(SERVERS, libc::LOCK_EX)?,
            take(COMMANDS, libc::LOCK_EX)?,
        ],
        Sharing::Beside => vec![take(COMMANDS, libc::LOCK_SH)?],
    };
    Ok(DataDirLock { _held: held })
}

/// Replaces what the held lock file `file` says with `text`.
fn record(file: &mut File, text: &str) -> io::Result<()> {
    file.set_len(0)?;
    // The file was opened without append, at offset 0, and only this
    // function writes it.
    file.write_all(text.as_bytes())
}

/// What [`stop`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    /// No server held the data directory.
    NoServer,
    /// The server with this process id was sent SIGTERM and has exited.
    Server(u32),
}

/// Why [`stop`] did not stop a server.
#[derive(Debug)]
pub enum StopError {
    /// `lock` is held, but not by a process of this PID namespace that
    /// keeps its id there: a command that runs alone, or a server in a
    /// container.
    NotAServer,
    /// The server was sent SIGTERM and still held the data directory after
    /// the wait.
    StillRunning(u32, Duration),
    /// A file or a signal failed.
    Io(io::Error),
}

impl fmt::Display for StopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StopError::NotAServer => f.write_str(
                "the data directory is held, but not by a server this command can see: a \
                 command that runs alone, or a server in another PID namespace such as a \
                 container; stop that one where it runs",
            ),
            StopError::StillRunning(pid, waited) => write!(
                f,
                "the server (process {pid}) was sent SIGTERM and has not stopped after {} \
                 seconds; it finishes the purge or pack item it is on first, so run stop again \
                 to wait longer",
                waited.as_secs()
            ),
            StopError::Io(e) => write!(f, "the server cannot be stopped: {e}"),
        }
    }
}

/// Stops the server that holds the data directory `dir`, and only it:
/// sends SIGTERM to the process that `/proc/locks` shows holding `lock`,
/// once its command line is seen to be `serve`, then waits up to `wait`
/// until the lock is free and the process has exited. Another vcon-server
/// on the host, with another data directory or in a container, is never
/// signalled. A server of a release before this one, which kept no id in
/// `lock`, is found the same way.
///
/// # Errors
///
/// A [`StopError`]: the directory is held by something that is not a
/// server this command can see, the server outlived the wait, or a file
/// or the signal failed.
pub fn stop(dir: &Path, wait: Duration) -> Result<Stopped, StopError> {
    let path = dir.join(SERVERS);
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Stopped::NoServer),
        Err(e) => return Err(StopError::Io(e)),
    };
    if try_flock(&file).map_err(StopError::Io)? {
        return Ok(Stopped::NoServer);
    }
    let held = file.metadata().map_err(StopError::Io)?;
    let locks = std::fs::read_to_string("/proc/locks").map_err(StopError::Io)?;
    let pid = holder(&locks, held.ino()).ok_or(StopError::NotAServer)?;
    let serves = std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| serving(&c));
    if !serves {
        return Err(StopError::NotAServer);
    }
    let signed = i32::try_from(pid).map_err(|_| StopError::NotAServer)?;
    // SAFETY: kill takes a process id and a signal number, no memory.
    if unsafe { libc::kill(signed, libc::SIGTERM) } != 0 {
        return Err(StopError::Io(io::Error::last_os_error()));
    }
    let until = Instant::now() + wait;
    loop {
        if try_flock(&file).map_err(StopError::Io)? && !alive(pid) {
            return Ok(Stopped::Server(pid));
        }
        if Instant::now() >= until {
            return Err(StopError::StillRunning(pid, wait));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether an exclusive lock on `file` could be taken; it is given up at
/// once, so a server may start right after.
fn try_flock(file: &File) -> io::Result<bool> {
    // SAFETY: the descriptor is this open file's, and flock takes only it
    // and flags.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        // SAFETY: as above.
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
        return Ok(true);
    }
    let e = io::Error::last_os_error();
    match e.kind() {
        io::ErrorKind::WouldBlock => Ok(false),
        _ => Err(e),
    }
}

/// The process that `/proc/locks` (its text, `locks`) shows holding the
/// exclusive flock on the file with inode `ino`. The kernel shows each
/// holder's id in the reader's PID namespace, and 0 for one outside it,
/// such as a server in a container: none then. A server's memory is not
/// dumpable, so its `/proc/<pid>/fd` is closed even to its own account;
/// `/proc/locks` is open to every account.
fn holder(locks: &str, ino: u64) -> Option<u32> {
    locks.lines().find_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        // "1: FLOCK  ADVISORY  WRITE 1234 08:02:5678 0 EOF"; a waiter's
        // line has "->" after the number.
        match fields.as_slice() {
            [_, "FLOCK", _, "WRITE", pid, file, ..]
                if file.rsplit(':').next().and_then(|i| i.parse().ok()) == Some(ino) =>
            {
                pid.parse().ok().filter(|&pid| pid != 0)
            }
            _ => None,
        }
    })
}

/// Whether a command line (`/proc/<pid>/cmdline`, NUL-separated) runs the
/// `serve` subcommand: its first word after the program and `--config`.
fn serving(cmdline: &[u8]) -> bool {
    let mut words = cmdline.split(|&b| b == 0).skip(1);
    while let Some(word) = words.next() {
        match word {
            b"--config" => {
                words.next();
            }
            w if w.starts_with(b"--config=") => {}
            w => return w == b"serve",
        }
    }
    false
}

/// Whether process `pid` still runs: it exists and is not a zombie that
/// its parent has yet to reap.
fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        // The state follows the command name's closing parenthesis.
        stat.rsplit_once(')')
            .and_then(|(_, rest)| rest.trim_start().chars().next())
            .is_some_and(|state| state != 'Z' && state != 'X')
    })
}

const SERVERS: &str = "lock";
const COMMANDS: &str = "lock.commands";

/// Opens `path`, made if missing, and locks it without waiting.
fn flock(path: &Path, how: libc::c_int) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(crate::fs::FILE_MODE)
        .open(path)?;
    // SAFETY: the descriptor is this open file's, and flock takes only it
    // and flags.
    if unsafe { libc::flock(file.as_raw_fd(), how | libc::LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each kind of work and how it shares the data directory, as the
    /// command-line page documents it: the server alone with others beside
    /// it, the commands that change tenants or keys under them alone, and
    /// the rest beside a server. The match has no catch-all arm, so a new
    /// kind of work fails to compile here until its sharing is written down.
    #[test]
    fn every_kind_of_work_shares_the_directory_as_documented() {
        let documented = |work: Work| match work {
            Work::Serve => Sharing::Serve,
            Work::TenantCreate => Sharing::Alone,
            Work::TenantList => Sharing::Beside,
            Work::TenantSetRetention => Sharing::Beside,
            Work::TenantRemove => Sharing::Alone,
            Work::KeyCreate => Sharing::Beside,
            Work::KeyList => Sharing::Beside,
            Work::KeyRevoke => Sharing::Beside,
            Work::UserAdd => Sharing::Beside,
            Work::UserList => Sharing::Beside,
            Work::UserDeactivate => Sharing::Beside,
            Work::MembershipGrant => Sharing::Beside,
            Work::MembershipRevoke => Sharing::Beside,
            Work::RekeyTenant => Sharing::Alone,
            Work::RekeyMaster => Sharing::Alone,
            Work::AuditExport => Sharing::Beside,
            Work::AuditVerify => Sharing::Beside,
            Work::AuditErasuresMissing => Sharing::Alone,
            Work::Check => Sharing::Alone,
            Work::Recheck => Sharing::Alone,
            Work::Backup => Sharing::Beside,
            Work::TenantSetMetadata => Sharing::Beside,
            Work::TenantLimits => Sharing::Beside,
            Work::TenantRecount => Sharing::Beside,
            Work::TenantSetRoleCap => Sharing::Beside,
            Work::TenantRoleCap => Sharing::Beside,
            Work::ExportParquet => Sharing::Beside,
            Work::StorageMoveObjects => Sharing::Alone,
            Work::CatalogMove => Sharing::Alone,
        };
        for work in [
            Work::Serve,
            Work::TenantCreate,
            Work::TenantList,
            Work::TenantSetRetention,
            Work::TenantRemove,
            Work::KeyCreate,
            Work::KeyList,
            Work::KeyRevoke,
            Work::UserAdd,
            Work::UserList,
            Work::UserDeactivate,
            Work::MembershipGrant,
            Work::MembershipRevoke,
            Work::RekeyTenant,
            Work::RekeyMaster,
            Work::AuditExport,
            Work::AuditVerify,
            Work::AuditErasuresMissing,
            Work::Check,
            Work::Recheck,
            Work::Backup,
            Work::TenantSetMetadata,
            Work::TenantLimits,
            Work::TenantRecount,
            Work::TenantSetRoleCap,
            Work::TenantRoleCap,
            Work::ExportParquet,
            Work::StorageMoveObjects,
            Work::CatalogMove,
        ] {
            assert_eq!(work.sharing(), documented(work), "{work:?}");
        }
    }

    /// Each pair: what holds the directory, what asks for it next, and
    /// whether that is allowed.
    #[test]
    fn who_may_run_beside_whom() {
        use Sharing::{Alone, Beside, Serve};
        for (first, second, allowed) in [
            (Serve, Serve, false),
            (Serve, Alone, false),
            (Serve, Beside, true),
            (Alone, Serve, false),
            (Alone, Alone, false),
            (Alone, Beside, false),
            (Beside, Serve, true),
            (Beside, Alone, false),
            (Beside, Beside, true),
        ] {
            let dir = tempfile::tempdir().expect("temp dir");
            let held = lock(dir.path(), first).expect("the first lock");
            match lock(dir.path(), second) {
                Ok(_) => assert!(allowed, "{second:?} beside {first:?}"),
                Err(LockError::InUse(asked)) => {
                    assert!(!allowed, "{second:?} refused beside {first:?}");
                    assert_eq!(asked, second);
                }
                Err(e) => panic!("{first:?} then {second:?}: {e}"),
            }
            drop(held);
            assert!(lock(dir.path(), second).is_ok(), "{second:?} once free");
        }
    }

    /// A refused command that runs alone leaves nothing held: a server can
    /// still start once the beside command ends.
    #[test]
    fn a_refused_lock_holds_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let beside = lock(dir.path(), Sharing::Beside).expect("beside");
        assert!(lock(dir.path(), Sharing::Alone).is_err());
        let server = lock(dir.path(), Sharing::Serve).expect("serve beside");
        drop((beside, server));
        assert!(lock(dir.path(), Sharing::Alone).is_ok());
    }

    #[test]
    fn each_refusal_says_what_holds_the_directory() {
        for (sharing, words) in [
            (Sharing::Serve, "another vcon-server or a command"),
            (Sharing::Alone, "stop the server"),
            (Sharing::Beside, "runs alone"),
        ] {
            let text = LockError::InUse(sharing).to_string();
            assert!(
                text.contains(words),
                "{sharing:?} names what holds it: {text}"
            );
        }
    }

    /// A server keeps its process id in `lock`, in place of a stale one.
    #[test]
    fn a_server_keeps_its_id_in_the_lock() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join(SERVERS), "4242424\n").expect("a stale id");
        let server = lock(dir.path(), Sharing::Serve).expect("serve");
        let text = std::fs::read_to_string(dir.path().join(SERVERS)).expect("the lock file");
        assert_eq!(text, format!("{}\n", std::process::id()), "the server's id");
        drop(server);
    }

    /// A command, alone or beside a server, writes neither lock file:
    /// `check` must leave the data directory byte for byte as it was
    /// (issue #449), whether `lock` is empty, holds the id a stopped
    /// server left, or is missing its trailing newline.
    #[test]
    fn a_command_leaves_both_lock_files_as_they_were() {
        for sharing in [Sharing::Alone, Sharing::Beside] {
            for text in ["", "4242424\n", "17"] {
                let dir = tempfile::tempdir().expect("temp dir");
                std::fs::write(dir.path().join(SERVERS), text).expect("lock");
                std::fs::write(dir.path().join(COMMANDS), "").expect("lock.commands");
                let held = lock(dir.path(), sharing).expect("the lock");
                drop(held);
                assert_eq!(
                    std::fs::read_to_string(dir.path().join(SERVERS)).expect("lock"),
                    text,
                    "{sharing:?} left `lock` holding {text:?}"
                );
                assert_eq!(
                    std::fs::read_to_string(dir.path().join(COMMANDS)).expect("lock.commands"),
                    "",
                    "{sharing:?} left `lock.commands` empty"
                );
            }
        }
    }

    /// Nothing to stop: no lock file, or one no one holds, with a stale id.
    #[test]
    fn stop_with_no_server_signals_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(
            stop(dir.path(), Duration::ZERO).expect("no file"),
            Stopped::NoServer,
            "no lock file"
        );
        std::fs::write(dir.path().join(SERVERS), "1\n").expect("a stale id");
        assert_eq!(
            stop(dir.path(), Duration::ZERO).expect("free"),
            Stopped::NoServer,
            "a free lock"
        );
    }

    /// The directory held by a command that runs alone, or under an id
    /// whose process does not hold the file: refused, and nothing is sent.
    #[test]
    fn stop_refuses_a_holder_that_is_not_a_server() {
        let dir = tempfile::tempdir().expect("temp dir");
        // A stopped server's id stays in the file; the command alone that
        // holds it now is still not taken for a server.
        std::fs::write(
            dir.path().join(SERVERS),
            format!("{}\n", std::process::id()),
        )
        .expect("a stale id");
        let alone = lock(dir.path(), Sharing::Alone).expect("alone");
        assert!(
            matches!(stop(dir.path(), Duration::ZERO), Err(StopError::NotAServer)),
            "a command alone, under a stale id"
        );
        drop(alone);
        let mut held = flock(&dir.path().join(SERVERS), libc::LOCK_EX).expect("held");
        // The id says process 1, but this test holds the lock, and its
        // command line is not serve.
        record(&mut held, "1\n").expect("an id another process has");
        assert!(
            matches!(stop(dir.path(), Duration::ZERO), Err(StopError::NotAServer)),
            "a holder that does not serve"
        );
    }

    /// Only the exclusive flock line of the inode names the holder; a
    /// waiter's line, a shared or POSIX lock, and a holder in another PID
    /// namespace (0) do not.
    #[test]
    fn the_holder_is_read_from_proc_locks() {
        let locks = "1: FLOCK  ADVISORY  WRITE 4242 fd:01:777 0 EOF\n\
                     1: -> FLOCK  ADVISORY  WRITE 99 fd:01:777 0 EOF\n\
                     2: FLOCK  ADVISORY  READ 4343 fd:01:888 0 EOF\n\
                     3: POSIX  ADVISORY  WRITE 4444 fd:01:999 0 EOF\n\
                     4: FLOCK  ADVISORY  WRITE 0 fd:01:555 0 EOF\n";
        assert_eq!(
            holder(locks, 777),
            Some(4242),
            "the holder of 777, not its waiter"
        );
        assert_eq!(holder(locks, 888), None, "a shared lock is not a server's");
        assert_eq!(
            holder(locks, 999),
            None,
            "a POSIX lock is not the server's flock"
        );
        assert_eq!(
            holder(locks, 555),
            None,
            "a holder in another PID namespace"
        );
        assert_eq!(holder(locks, 1), None, "no lock on the file");
    }

    /// The subcommand, after `--config` in either form, decides.
    #[test]
    fn only_a_serve_command_line_is_a_server() {
        for (cmdline, serves) in [
            (&b"vcon-server\0serve\0--config\0/etc/v.toml\0"[..], true),
            (
                b"/usr/local/bin/vcon-server\0--config\0/etc/v.toml\0serve\0",
                true,
            ),
            (b"vcon-server\0--config=/etc/v.toml\0serve\0", true),
            (b"vcon-server\0rekey\0master\0--config\0serve\0", false),
            (b"vcon-server\0--config\0serve\0check\0", false),
            (b"vcon-server\0", false),
        ] {
            assert_eq!(
                serving(cmdline),
                serves,
                "{}",
                String::from_utf8_lossy(cmdline)
            );
        }
    }

    /// A server process (a child holding `lock`, whose command line's first
    /// word is `serve`) is sent SIGTERM, and stop returns once it has
    /// exited and the lock is free; the server of another directory runs on.
    #[test]
    #[cfg_attr(miri, ignore = "Miri cannot start another program, here python3")]
    fn stop_sends_sigterm_to_the_server_of_this_directory_only() {
        let dir = tempfile::tempdir().expect("temp dir");
        let other = tempfile::tempdir().expect("another server's dir");
        // A process that locks the file itself and writes its id there, as
        // a server does, then sleeps until SIGTERM: `python3 serve <lock>`,
        // with the script in a file named serve.
        let scripts = tempfile::tempdir().expect("script dir");
        std::fs::write(
            scripts.path().join("serve"),
            "import fcntl, os, sys, time\n\
             f = open(sys.argv[1], 'a+')\n\
             fcntl.flock(f, fcntl.LOCK_EX)\n\
             f.write(str(os.getpid()) + '\\n')\n\
             f.flush()\n\
             time.sleep(60)\n",
        )
        .expect("the script");
        let hold = |dir: &Path| {
            std::process::Command::new("python3")
                .current_dir(scripts.path())
                .arg("serve")
                .arg(dir.join(SERVERS))
                .spawn()
                .expect("python3")
        };
        let mut this = hold(dir.path());
        let mut that = hold(other.path());
        let started = Instant::now();
        let written = |dir: &Path| {
            std::fs::read_to_string(dir.join(SERVERS)).is_ok_and(|t| !t.trim().is_empty())
        };
        // The child writes its id once flock holds the file.
        while !(written(dir.path()) && written(other.path()))
            && started.elapsed() < Duration::from_secs(10)
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        let pid: u32 = std::fs::read_to_string(dir.path().join(SERVERS))
            .expect("the id")
            .trim()
            .parse()
            .expect("a number");
        // Reaped as it exits, as a shell reaps its job.
        let reaper = std::thread::spawn(move || this.wait().expect("waited"));
        assert_eq!(
            stop(dir.path(), Duration::from_secs(10)).expect("stopped"),
            Stopped::Server(pid),
            "this directory's holder"
        );
        let status = reaper.join().expect("the reaper");
        assert!(!status.success(), "it ended on SIGTERM: {status:?}");
        assert!(
            that.try_wait().expect("polled").is_none(),
            "the other directory's holder still runs"
        );
        that.kill().expect("killed");
        that.wait().expect("reaped");
    }

    #[test]
    fn a_data_directory_that_cannot_hold_a_lock_file_is_an_error() {
        let missing = Path::new("/nonexistent/vcon-server-data");
        for sharing in [Sharing::Serve, Sharing::Alone, Sharing::Beside] {
            assert!(matches!(lock(missing, sharing), Err(LockError::Io(_))));
        }
    }
}
