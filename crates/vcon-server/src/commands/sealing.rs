// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `backup` sealed to its recipients, and `backup seal`, which seals files
//! other programs made: the part of sealed backups that runs on the server
//! (website/content/docs/sealed-backups.md).

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command as Program, Stdio};

use serde_json::json;
use time::OffsetDateTime;

use super::CommandError;
use crate::audit::Actor;
use crate::config::{Config, ObjectStore, SEAL_TO_MOST, TransitSettings};
use crate::seal::Hex;
use crate::seal::crypto::{self, Failed, SealPublic, Signer, signer_id};
use crate::seal::header::Header;
use crate::seal::journal::{Journal, JournalError, Next, Receipt};
use crate::seal::keys::{self, KeyFileError};
use crate::seal::manifest::{
    DataDirectory, Kind, Last, MANIFEST_FORMAT, Manifest, Place, Root, STATEMENT_FORMAT, SourceEnd,
    Statement,
};
use crate::seal::paths::{Broken, Paths};
use crate::seal::records::{WriteError, Writer};
use crate::seal::restore::rename_new;
use crate::seal::stream::{Sealer, sign};
use crate::tenants::{BackupError, OpensWith, SealError, Tenants};

/// What the catalogs of a sealed backup are copied into, in the data
/// directory: never beside the backup, whose storage must hold nothing that
/// the master key opens.
pub const SCRATCH: &str = "backup-scratch";

/// How a backup is sealed, as the command line says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sealing {
    /// Public seal keys, in place of `backup.recipients`.
    pub seal_to: Vec<PathBuf>,
    /// One recipient is enough.
    pub single_recipient: bool,
    /// The private signing key, in place of `backup.signing_key`.
    pub signing_key: Option<PathBuf>,
    /// Where the receipt is written, besides the output.
    pub receipt: Option<PathBuf>,
}

/// What `backup seal` seals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// These files, and those below these directories.
    Files(Vec<PathBuf>),
    /// The standard input, under this name.
    Input(String),
    /// What this program writes, under this name, once it ended with 0.
    Program(String, Vec<String>),
}

/// Why a backup was not sealed.
#[derive(Debug)]
pub enum NotSealed {
    /// `--plain`, or no recipient, and `backup.require_sealed` is set.
    PlainRefused,
    /// Nothing names a recipient.
    NoRecipient,
    /// One recipient, and nothing says that one is enough.
    OneRecipient,
    /// More than the format holds.
    TooManyRecipients(usize),
    /// Two files hold one key.
    SameRecipient(Hex<48>),
    /// The key in this file is not the one `backup.recipients` names.
    AnotherKey(PathBuf, Hex<48>),
    /// Nothing names a signing key.
    NoSigningKey,
    /// This key file cannot be used.
    KeyFile(PathBuf, KeyFileError),
    /// The journal cannot be used.
    Journal(JournalError),
    /// Something is at the backup's path already.
    Exists(PathBuf),
    /// This file cannot be written.
    Write(PathBuf, io::Error),
    /// The stream cannot be written.
    Stream(io::Error),
    /// This file cannot be read.
    Read(PathBuf, io::Error),
    /// A name no backup may hold beside the others.
    Name(Broken),
    /// This file, or the name given for it, cannot be a name in a backup.
    BadName(PathBuf),
    /// The scratch directory's filesystem has no room for the catalogs.
    NoRoom {
        path: PathBuf,
        needed: u64,
        free: u64,
    },
    /// The backup is made and recorded, and its receipt could not be
    /// written here.
    Receipt(PathBuf, io::Error),
    /// The backup is made and recorded, and the directory that names it
    /// could not be synced.
    NotSynced(PathBuf, io::Error),
    /// This path is neither a file nor a directory: a link or a device.
    NotAFile(PathBuf),
    /// The program could not be run, or did not end with 0.
    Program(String, String),
    /// The keys could not be used.
    Failed,
}

impl fmt::Display for NotSealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotSealed::PlainRefused => f.write_str(
                "backup.require_sealed is set, and this backup would not be sealed: name its \
                 recipients in backup.recipients or with --seal-to",
            ),
            NotSealed::NoRecipient => {
                f.write_str("nothing says whom to seal to: set backup.recipients, or use --seal-to")
            }
            NotSealed::OneRecipient => f.write_str(
                "one recipient: if its private key is lost, this backup is lost. Seal to a \
                 second custodian's key too, or say --single-recipient",
            ),
            NotSealed::TooManyRecipients(n) => write!(
                f,
                "{n} recipients: a backup is sealed to {SEAL_TO_MOST} at most"
            ),
            NotSealed::SameRecipient(id) => {
                write!(f, "two of the public key files hold the same key, {id}")
            }
            NotSealed::AnotherKey(path, id) => write!(
                f,
                "{} holds the key {id}, not the one backup.recipients names for it: the file \
                 was replaced, or the configuration has another key's id",
                path.display()
            ),
            NotSealed::NoSigningKey => f.write_str(
                "a sealed backup is signed: make a key with `vcon-server backup keygen \
                 --signing`, and name it in backup.signing_key or with --signing-key",
            ),
            NotSealed::KeyFile(_, e @ KeyFileError::Read(_)) => e.fmt(f),
            NotSealed::KeyFile(path, e) => write!(f, "{}: {e}", path.display()),
            NotSealed::Journal(e) => e.fmt(f),
            NotSealed::Exists(path) => write!(
                f,
                "{} already exists; a backup is written to a new file",
                path.display()
            ),
            NotSealed::Write(path, e) => write!(f, "{} cannot be written: {e}", path.display()),
            NotSealed::Stream(e) => write!(f, "the backup cannot be written: {e}"),
            NotSealed::Read(path, e) => write!(f, "{} cannot be read: {e}", path.display()),
            NotSealed::Name(broken) => broken.fmt(f),
            NotSealed::BadName(path) => write!(
                f,
                "{}: a name in a backup is made of letters, digits, '.', '_' and '-'",
                path.display()
            ),
            NotSealed::NoRoom { path, needed, free } => write!(
                f,
                "{}: the copies of the catalogs need {needed} bytes, and {free} are free there",
                path.display()
            ),
            NotSealed::Receipt(path, e) => write!(
                f,
                "the backup is made, but its receipt cannot be written to {}: {e}. The report \
                 holds the receipt: keep it from there",
                path.display()
            ),
            NotSealed::NotSynced(path, e) => write!(
                f,
                "the backup is made, but the directory of {} cannot be synced: {e}. A power \
                 failure now can lose it",
                path.display()
            ),
            NotSealed::NotAFile(path) => write!(
                f,
                "{} is neither a file nor a directory; a backup holds no links and no devices",
                path.display()
            ),
            NotSealed::Program(name, why) => {
                write!(
                    f,
                    "{name} {why}: what it wrote is not whole, and is not sealed"
                )
            }
            NotSealed::Failed => {
                f.write_str("the backup's keys could not be made: their memory could not be locked")
            }
        }
    }
}

impl From<Failed> for NotSealed {
    fn from(_: Failed) -> NotSealed {
        NotSealed::Failed
    }
}

impl From<NotSealed> for CommandError {
    fn from(e: NotSealed) -> CommandError {
        CommandError::NotSealed(Box::new(e))
    }
}

impl From<SealError> for CommandError {
    fn from(e: SealError) -> CommandError {
        match e {
            SealError::Backup(e) => CommandError::Backup(e),
            SealError::Stream(e) => NotSealed::Stream(e).into(),
        }
    }
}

impl From<WriteError> for NotSealed {
    fn from(e: WriteError) -> NotSealed {
        match e {
            WriteError::Stream(e) => NotSealed::Stream(e),
            WriteError::Source(e) => NotSealed::Read(PathBuf::from("the source"), e),
            WriteError::Path(_) => NotSealed::Name(Broken::NotAPath),
        }
    }
}

/// Whether `backup` seals: the configuration names a recipient, or a flag
/// about sealing is given, and `plain` is not asked for. A flag without a
/// recipient is refused then, not passed over.
#[must_use]
pub fn seals(config: &Config, how: &Sealing, plain: bool) -> bool {
    !plain && (*how != Sealing::default() || !config.backup.recipients.is_empty())
}

/// What a plain backup is warned of; refused when `backup.require_sealed`
/// is set.
///
/// # Errors
///
/// [`NotSealed::PlainRefused`].
pub fn plain(config: &Config) -> Result<&'static str, NotSealed> {
    if config.backup.require_sealed {
        return Err(NotSealed::PlainRefused);
    }
    Ok(
        "warning: this backup is not sealed: whoever has it and the master key, or the right to \
         use the transit key, can read all of it, and nothing proves later that it is whole. From \
         1.0 on it is refused unless backup.require_sealed = false is written. See \
         https://vcon-server.com/docs/sealed-backups/",
    )
}

/// Everything a sealed backup needs, checked before a byte is copied.
struct Ready {
    recipients: Vec<SealPublic>,
    signer: Signer,
    journal: Journal,
}

fn ready(config: &Config, how: &Sealing) -> Result<Ready, NotSealed> {
    let settings = &config.backup;
    let files: Vec<(&Path, Option<Hex<48>>)> = if how.seal_to.is_empty() {
        let of = settings.recipients.iter();
        of.map(|r| (r.file.as_path(), Some(r.id))).collect()
    } else {
        how.seal_to.iter().map(|file| (&**file, None)).collect()
    };
    let mut recipients: Vec<SealPublic> = Vec::with_capacity(files.len());
    for (file, id) in files {
        let public = keys::read_public(file)
            .and_then(|text| keys::parse_seal_public(&text))
            .map_err(|e| NotSealed::KeyFile(file.to_owned(), e))?;
        if id.is_some_and(|id| id != public.id()) {
            return Err(NotSealed::AnotherKey(file.to_owned(), public.id()));
        }
        if recipients.iter().any(|other| other.id() == public.id()) {
            return Err(NotSealed::SameRecipient(public.id()));
        }
        recipients.push(public);
    }
    match recipients.len() {
        0 => return Err(NotSealed::NoRecipient),
        1 if !(how.single_recipient || settings.single_recipient) => {
            return Err(NotSealed::OneRecipient);
        }
        n if n > SEAL_TO_MOST => return Err(NotSealed::TooManyRecipients(n)),
        _ => {}
    }
    let key = how
        .signing_key
        .as_ref()
        .or(settings.signing_key.as_ref())
        .ok_or(NotSealed::NoSigningKey)?;
    let signer = keys::read_private(key, "backup.signing_key")
        .and_then(|text| keys::parse_signer(&text))
        .map_err(|e| NotSealed::KeyFile(key.clone(), e))?;
    let journal = Journal::open(&Journal::beside(key)).map_err(NotSealed::Journal)?;
    Ok(Ready {
        recipients,
        signer,
        journal,
    })
}

/// Where a backup is written.
enum Target {
    /// `-`: the standard output. The report goes to standard error.
    Output,
    /// A new file, written as `<name>.partial`.
    File { to: PathBuf, partial: PathBuf },
}

impl Target {
    /// The target `to` for the backup number `number` made at `at`: a
    /// directory gets a file named for both.
    fn new(to: &Path, number: u64, at: OffsetDateTime) -> Result<Target, NotSealed> {
        if to.as_os_str() == "-" {
            return Ok(Target::Output);
        }
        let to = if to.is_dir() {
            let (date, time) = (at.date(), at.time());
            to.join(format!(
                "vcon-backup-{:04}{:02}{:02}T{:02}{:02}{:02}Z-{number}.sealed",
                date.year(),
                u8::from(date.month()),
                date.day(),
                time.hour(),
                time.minute(),
                time.second()
            ))
        } else {
            to.to_owned()
        };
        if to.symlink_metadata().is_ok() {
            return Err(NotSealed::Exists(to));
        }
        let mut partial = to.clone().into_os_string();
        partial.push(".partial");
        Ok(Target::File {
            to,
            partial: partial.into(),
        })
    }

    /// Opens it for writing. What a killed run left of a file is written
    /// over.
    fn open(&self) -> Result<File, NotSealed> {
        match self {
            // A descriptor of its own, unbuffered: whole chunks are written.
            Target::Output => {
                use std::os::fd::AsFd as _;
                let fd = io::stdout().as_fd().try_clone_to_owned();
                fd.map(File::from).map_err(NotSealed::Stream)
            }
            Target::File { partial, .. } => std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(crate::fs::FILE_MODE)
                .custom_flags(libc::O_NOFOLLOW)
                .open(partial)
                .map_err(|e| NotSealed::Write(partial.clone(), e)),
        }
    }

    /// Gives the written file its name. From then on the backup is made.
    fn publish(&self, file: &File) -> Result<(), NotSealed> {
        let Target::File { to, partial } = self else {
            return Ok(());
        };
        file.sync_all()
            .map_err(|e| NotSealed::Write(partial.clone(), e))?;
        rename_new(partial, to).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => NotSealed::Exists(to.clone()),
            _ => NotSealed::Write(to.clone(), e),
        })
    }

    /// Makes the name durable.
    fn sync_name(&self) -> Result<(), NotSealed> {
        match self {
            Target::Output => Ok(()),
            Target::File { to, .. } => {
                sync_parent(to).map_err(|e| NotSealed::NotSynced(to.clone(), e))
            }
        }
    }

    fn abandon(&self) {
        if let Target::File { partial, .. } = self {
            // Best effort: the failure before it is the one reported.
            let _ = std::fs::remove_file(partial);
        }
    }
}

fn sync_parent(path: &Path) -> io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    File::open(parent.unwrap_or(Path::new(".")))?.sync_all()
}

/// Writes the receipt to `path`. One that is there, which may be the newest
/// anyone has, is whole until the new one is.
fn write_receipt(path: &Path, receipt: &Receipt) -> io::Result<()> {
    // A link is followed: what it names is replaced, not the link.
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    // A rename would put a file in the place of a device or a pipe.
    if path.metadata().is_ok_and(|there| !there.is_file()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "it is there, and not a regular file",
        ));
    }
    let partial = crate::catalog::sibling(&path, ".partial");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&partial)?;
    let text = serde_json::to_vec(receipt).expect("text is always JSON");
    let done = file
        .write_all(&text)
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&partial, &path));
    if let Err(e) = done {
        // Best effort: the failure before it is the one reported.
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    sync_parent(&path)
}

/// The scratch directory, empty, and removed when dropped. Its lock keeps
/// two backups under two signing keys out of each other's way.
struct Scratch {
    path: PathBuf,
    _held: File,
}

impl Scratch {
    fn begin(data: &Path) -> Result<Scratch, NotSealed> {
        let path = data.join(SCRATCH);
        let fail = |e| NotSealed::Write(path.clone(), e);
        match std::fs::DirBuilder::new()
            .mode(crate::fs::DIR_MODE)
            .create(&path)
        {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(fail(e)),
            _ => {}
        }
        let held = File::open(&path).map_err(fail)?;
        // SAFETY: the descriptor is this open file's, and flock takes only
        // it and flags.
        if unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(NotSealed::Journal(JournalError::Busy(path)));
        }
        // What a killed run left.
        for entry in std::fs::read_dir(&path).map_err(fail)? {
            let entry = entry.map_err(fail)?.path();
            if entry.is_dir() {
                std::fs::remove_dir_all(&entry).map_err(fail)?;
            } else {
                std::fs::remove_file(&entry).map_err(fail)?;
            }
        }
        Ok(Scratch { path, _held: held })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: what is left is encrypted, and the next run removes
        // it.
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// What the manifest and the statement say besides the counts.
struct Contents {
    kind: Kind,
    source_end: SourceEnd,
    data: Option<DataDirectory>,
    root: Option<Root>,
}

type Records = Writer<Sealer<File>>;

/// Makes a sealed backup at `to` of what `send` writes, and records it.
fn seal(
    (config, how, tenants): (&Config, &Sealing, &Tenants),
    to: &Path,
    out: &mut dyn Write,
    send: impl FnOnce(&mut Records) -> Result<Contents, CommandError>,
) -> Result<(), CommandError> {
    let mut ready = ready(config, how)?;
    let last = tenants.last_sealed().map_err(CommandError::Backup)?;
    let at = OffsetDateTime::now_utc();
    let next = ready
        .journal
        .reserve(last, Hex(crypto::random()))
        .map_err(NotSealed::Journal)?;
    let target = match Target::new(to, next.number, at) {
        Ok(target) => target,
        Err(refused) => {
            tenants
                .record_sealed(Actor::Cli, Err(409))
                .map_err(CommandError::Backup)?;
            return Err(refused.into());
        }
    };
    let done = write(&mut ready, &next, at, &target, how, send);
    let recorded = match &done {
        Ok(made) => Ok(made.last),
        Err(CommandError::Backup(BackupError::KeptChanging)) => Err(503),
        Err(CommandError::Backup(BackupError::NoFileBackup)) => Err(501),
        Err(_) => Err(500),
    };
    if recorded.is_err() {
        target.abandon();
    }
    tenants
        .record_sealed(Actor::Cli, recorded)
        .map_err(CommandError::Backup)?;
    let Made {
        mut report, after, ..
    } = done?;
    if let Target::File { to, .. } = &target {
        report["to"] = to.display().to_string().into();
        super::line(out, &report)?;
    } else {
        crate::stderr::line(&report.to_string());
    }
    after.map_err(CommandError::from)
}

/// A backup that has its name and is in the journal.
struct Made {
    /// What the admin log records of it.
    last: Last,
    report: serde_json::Value,
    /// What failed after it was made: it is a backup all the same.
    after: Result<(), NotSealed>,
}

/// Writes the backup and its statement.
fn write(
    ready: &mut Ready,
    next: &Next,
    at: OffsetDateTime,
    target: &Target,
    how: &Sealing,
    send: impl FnOnce(&mut Records) -> Result<Contents, CommandError>,
) -> Result<Made, CommandError> {
    let backup = Hex(crypto::random());
    let made = Header::make(
        (backup, next.series, next.number),
        &ready.recipients,
        &ready.signer,
    )
    .map_err(NotSealed::from)?;
    let recipients = made.0.recipients.clone();
    let place = Place {
        backup,
        series: next.series,
        number: next.number,
        signer: signer_id(&ready.signer.public),
        previous: next.previous,
        claimed_at: at,
    };
    let sealer = Sealer::new(target.open()?, made).map_err(NotSealed::Stream)?;
    let mut records = Writer::new(sealer);
    let contents = send(&mut records)?;
    let mut counted = json!({});
    let sealer = records
        .finish(|totals| {
            counted = json!({
                "files": totals.files,
                "dropped": totals.dropped,
                "bytes": totals.bytes,
            });
            Manifest {
                format: MANIFEST_FORMAT.to_owned(),
                place: place.clone(),
                server_version: env!("CARGO_PKG_VERSION").to_owned(),
                kind: contents.kind,
                data: contents.data.clone(),
                source_end: contents.source_end,
                files: totals.files,
                dropped: totals.dropped,
                bytes: totals.bytes,
                list_sha384: totals.list_sha384,
            }
            .to_bytes()
        })
        .map_err(NotSealed::from)?;
    let (sent, unsigned) = sealer.finish().map_err(NotSealed::Stream)?;
    let statement = Statement {
        format: STATEMENT_FORMAT.to_owned(),
        place,
        history: next.history,
        root: contents.root,
        recipients,
        chunks: sent.chunks,
        sealed_bytes: sent.bytes,
        sealed_sha384: sent.sha384,
    };
    let receipt = sign(&statement, &ready.signer).map_err(NotSealed::from)?;
    let last = Last::of(&statement.place, receipt.statement.as_bytes());
    // Kept before it is given out: a statement the journal does not know
    // would look like a clone's.
    ready
        .journal
        .made(receipt.clone())
        .map_err(NotSealed::Journal)?;
    let file = unsigned.finish(&receipt).map_err(NotSealed::Stream)?;
    target.publish(&file)?;
    let named = target.sync_name();
    let kept = how.receipt.as_ref().map_or(Ok(()), |path| {
        write_receipt(path, &receipt).map_err(|e| NotSealed::Receipt(path.clone(), e))
    });
    let mut report = json!({
        "made": true,
        "backup": backup,
        "series": next.series,
        "number": next.number,
        "history": next.history,
        "sealed_to": statement.recipients,
        "needs_root": statement.root,
        "sealed_bytes": sent.bytes,
        "receipt": receipt,
    });
    report["contents"] = counted;
    if let Some(data) = &contents.data {
        report["contents"]["tenants"] = data.tenants.into();
        report["contents"]["versions"] = data.versions.into();
    }
    Ok(Made {
        last,
        report,
        after: match (named, kept) {
            // One is the command's error; the other is said here.
            (Err(named), Err(kept)) => {
                crate::stderr::line(&format!("vcon-server: {named}"));
                Err(kept)
            }
            (named, kept) => named.and(kept),
        },
    })
}

/// The table of the transit engine that holds the root key.
fn transit_of(config: &Config) -> Option<&TransitSettings> {
    let of = &config.key_wrap;
    of.backend.and_then(|kind| of.transit(kind))
}

/// The root key a copy opens with, as a statement names it.
fn root_named(key: &OpensWith) -> Root {
    match key {
        OpensWith::MasterKey(id) => Root {
            backend: "file".to_owned(),
            key: id.to_string(),
            mount: None,
            versions: Vec::new(),
        },
        OpensWith::Backend { key, versions } => {
            // The reference is `<mount>/<key>`; a key's name has no slash.
            let (mount, name) = key.key().rsplit_once('/').unwrap_or(("", key.key()));
            Root {
                backend: key.kind().name().to_owned(),
                key: name.to_owned(),
                mount: Some(mount.to_owned()),
                versions: versions.clone(),
            }
        }
    }
}

/// `backup` sealed: the data directory of `tenants` to `to`.
///
/// # Errors
///
/// A [`CommandError`].
pub fn backup(
    config: &Config,
    tenants: &Tenants,
    how: &Sealing,
    to: &Path,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    seal((config, how, tenants), to, out, |records| {
        let scratch = Scratch::begin(&config.data_dir)?;
        // A full disk would also stop the server that writes beside this.
        let needed = tenants
            .scratch_size(&config.data_dir)
            .map_err(CommandError::Backup)?;
        let space = crate::fs::space(&scratch.path)
            .map_err(|e| NotSealed::Write(scratch.path.clone(), e))?;
        if space.free < needed {
            return Err(NotSealed::NoRoom {
                path: scratch.path.clone(),
                needed,
                free: space.free,
            }
            .into());
        }
        let done = tenants.send_to(&scratch.path, records)?;
        let objects_from = match &config.storage.objects {
            ObjectStore::Local => None,
            ObjectStore::S3(s3) => Some(format!("s3://{}/{}", s3.bucket, s3.prefix)),
        };
        let transit = transit_of(config);
        Ok(Contents {
            kind: Kind::DataDirectory,
            source_end: SourceEnd::Files,
            data: Some(DataDirectory {
                catalog_version: crate::catalog::SCHEMA_VERSION.unsigned_abs(),
                transit_address: transit.map(|t| t.address.clone()),
                tenants: done.tenants,
                versions: done.versions,
                objects_from,
            }),
            root: Some(root_named(&done.key)),
        })
    })
}

/// The files below `source`, by the name each gets in the backup.
fn files_below(source: &Path, found: &mut Vec<(String, PathBuf)>) -> Result<(), NotSealed> {
    let not_a_path = || NotSealed::BadName(source.to_owned());
    let of = source
        .symlink_metadata()
        .map_err(|e| NotSealed::Read(source.to_owned(), e))?;
    // `.` and `..` have a name once the path is resolved.
    let whole = source
        .canonicalize()
        .map_err(|e| NotSealed::Read(source.to_owned(), e))?;
    let name = whole.file_name().ok_or_else(not_a_path)?;
    let name = name.to_str().ok_or_else(not_a_path)?.to_owned();
    if of.is_file() {
        found.push((name, source.to_owned()));
        return Ok(());
    }
    if !of.is_dir() {
        return Err(NotSealed::NotAFile(source.to_owned()));
    }
    let mut open = vec![(name, source.to_owned())];
    while let Some((name, directory)) = open.pop() {
        let fail = |e| NotSealed::Read(directory.clone(), e);
        for entry in std::fs::read_dir(&directory).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let text = entry.file_name();
            let text = text
                .to_str()
                .ok_or_else(|| NotSealed::BadName(entry.path()))?;
            let below = (format!("{name}/{text}"), entry.path());
            let kind = entry.file_type().map_err(fail)?;
            if kind.is_dir() {
                open.push(below);
            } else if kind.is_file() {
                found.push(below);
            } else {
                return Err(NotSealed::NotAFile(entry.path()));
            }
        }
    }
    Ok(())
}

/// `backup seal`: files other programs made, sealed as they are.
///
/// # Errors
///
/// A [`CommandError`].
pub fn seal_files(
    config: &Config,
    tenants: &Tenants,
    how: &Sealing,
    source: &Source,
    to: &Path,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    // Every name is held to the rules before a byte is written.
    let mut files = Vec::new();
    match source {
        Source::Files(paths) => {
            for path in paths {
                files_below(path, &mut files)?;
            }
            files.sort_unstable();
        }
        Source::Input(name) | Source::Program(name, _) => {
            files.push((name.clone(), PathBuf::new()));
        }
    }
    let mut names = Paths::default();
    for (name, path) in &files {
        names.file(name).map_err(|broken| match broken {
            Broken::NotAPath if path.as_os_str().is_empty() => NotSealed::BadName(name.into()),
            Broken::NotAPath => NotSealed::BadName(path.clone()),
            broken => NotSealed::Name(broken),
        })?;
    }
    seal((config, how, tenants), to, out, |records| {
        let source_end = match source {
            Source::Files(_) => {
                for (name, path) in &files {
                    let fail = |e| NotSealed::Read(path.clone(), e);
                    let mut file = std::fs::OpenOptions::new()
                        .read(true)
                        .custom_flags(libc::O_NOFOLLOW)
                        .open(path)
                        .map_err(fail)?;
                    records.file(name, &mut file).map_err(|e| match e {
                        WriteError::Source(e) => fail(e),
                        e => e.into(),
                    })?;
                }
                SourceEnd::Files
            }
            Source::Input(name) => {
                records
                    .file(name, &mut io::stdin().lock())
                    .map_err(NotSealed::from)?;
                SourceEnd::NotChecked
            }
            Source::Program(name, words) => {
                from_program(words, |from| {
                    records.file(name, from).map_err(NotSealed::from).map(drop)
                })?;
                SourceEnd::ProgramSucceeded
            }
        };
        Ok(Contents {
            kind: Kind::Files,
            source_end,
            data: None,
            root: None,
        })
    })
}

/// Runs the program `words` and gives `take` what it writes; an error when
/// it does not end with 0.
fn from_program(
    words: &[String],
    take: impl FnOnce(&mut dyn Read) -> Result<(), NotSealed>,
) -> Result<(), NotSealed> {
    let (name, arguments) = words
        .split_first()
        .ok_or_else(|| NotSealed::Program("the program".to_owned(), "is not named".to_owned()))?;
    let fail = |why: String| NotSealed::Program(name.clone(), why);
    let mut child = Program::new(name)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| fail(format!("could not be run ({e})")))?;
    let taken = match child.stdout.take() {
        Some(mut from) => take(&mut from),
        None => Err(fail("has no output".to_owned())),
    };
    if taken.is_err() {
        // It would wait for ever on a pipe no one reads.
        let _ = child.kill();
    }
    let ended = child
        .wait()
        .map_err(|e| fail(format!("could not be waited for ({e})")))?;
    taken?;
    if ended.success() {
        Ok(())
    } else {
        Err(fail(format!("failed ({ended})")))
    }
}

/// The backups `rekey master` makes unreadable once the old key is gone:
/// one line for each the journal knows, and a refusal unless
/// `acknowledged`. One that `backup seal` made of files may need it too, and
/// is counted. Where there is no journal to read, standard error says so.
///
/// # Errors
///
/// [`CommandError::NeedOldRoot`] with their number.
pub fn needing_old_root(
    config: &Config,
    root: &Root,
    acknowledged: bool,
    out: &mut dyn Write,
) -> Result<(), CommandError> {
    let unread = |why: &str| {
        crate::stderr::line(&format!(
            "vcon-server: warning: no journal of sealed backups was read: {why}. Sealed backups \
             that need the old root key, if there are any, cannot be listed: look for them before \
             you destroy that key"
        ));
        Ok(())
    };
    let Some(key) = &config.backup.signing_key else {
        return unread("backup.signing_key is not set");
    };
    let path = Journal::beside(key);
    if !path.exists() {
        return unread(&format!("{} is not there", path.display()));
    }
    let journal = Journal::open(&path).map_err(NotSealed::Journal)?;
    let since = journal.begins().map(|s| s.place.number);
    let mut n = 0;
    for statement in journal.needing(root) {
        n += 1;
        super::line(
            out,
            &json!({
                "backup_needs_the_old_root": statement.place.number,
                "series": statement.place.series,
                "claimed_at": statement.place.claimed_at.date().to_string(),
                "root": statement.root.as_ref().map_or_else(|| json!("not known"), |r| json!(r)),
                "journal_begins_with": since,
            }),
        )?;
    }
    if n > 0 && !acknowledged {
        return Err(CommandError::NeedOldRoot(n));
    }
    Ok(())
}

/// The root key the configuration names, as a statement names it.
#[must_use]
pub fn root_of(root: &crate::key_wrap::Root, config: &Config) -> Option<Root> {
    match root {
        crate::key_wrap::Root::File(master) => Some(Root {
            backend: "file".to_owned(),
            key: master.id().to_string(),
            mount: None,
            versions: Vec::new(),
        }),
        crate::key_wrap::Root::Transit(_) => transit_of(config).map(|t| Root {
            backend: t.kind.name().to_owned(),
            key: t.key.clone(),
            mount: Some(t.mount.clone()),
            versions: Vec::new(),
        }),
    }
}

#[cfg(test)]
#[path = "sealing_tests.rs"]
mod tests;
