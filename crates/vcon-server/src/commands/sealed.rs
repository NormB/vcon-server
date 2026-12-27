// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The commands of sealed backups that need no configuration and no server:
//! `backup keygen`, `backup verify` and `restore`. A custodian runs them on
//! a machine of their own (website/content/docs/sealed-backups.md).

use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::seal::Hex;
use crate::seal::crypto::{self, Failed, Signer};
use crate::seal::journal::Receipt;
use crate::seal::keys::{self, KeyFileError, SealKey, Verifier};
use crate::seal::manifest::{Kind, SourceEnd, Standing, Statement};
use crate::seal::restore::{self, NewDirectory, Nowhere, Opened, RestoreError, Signers};
use crate::seal::salvage::{SalvageError, salvage};
use crate::seal::stream::{OpenError, verify_receipt};

/// The most bytes a receipt file holds.
const RECEIPT_MAX: u64 = 128 << 10;

/// What `backup keygen` is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keygen {
    /// The private key's file; the public one is beside it, `<out>.pub`.
    pub out: PathBuf,
    /// Make a signing key for a server, not a seal key for a custodian.
    pub signing: bool,
    /// Where the private seal key's passphrase comes from.
    pub passphrase: PassphraseFrom,
}

/// Where the passphrase of a private seal key comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PassphraseFrom {
    /// The terminal: `keygen` makes one and shows it there, `restore` asks
    /// for it.
    Terminal,
    /// The one line of this file.
    File(PathBuf),
    /// None: whoever has the file has the key.
    None,
}

/// What `backup verify` is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verify {
    /// The backup's file, or `-` for standard input.
    pub backup: PathBuf,
    /// The public signing keys trusted.
    pub signers: Vec<PathBuf>,
    /// A receipt the backup must not be older than.
    pub newest: Option<PathBuf>,
    /// The ids of exactly the keys it must be sealed to, in any order.
    pub recipients: Vec<String>,
}

/// What `restore` is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restore {
    /// The backup's file, or `-` for standard input.
    pub backup: PathBuf,
    /// The new directory; none for a rehearsal.
    pub to: Option<PathBuf>,
    /// The private seal key's file.
    pub key: PathBuf,
    /// Where its passphrase comes from.
    pub passphrase: PassphraseFrom,
    /// The public signing keys trusted; none only with `unknown_signer`.
    pub signers: Vec<PathBuf>,
    /// Take a backup whose signer is not known.
    pub unknown_signer: bool,
    /// Write what can be read of a damaged backup.
    pub salvage: bool,
    /// A receipt the backup must not be older than.
    pub newest: Option<PathBuf>,
}

/// Why a command of sealed backups failed.
#[derive(Debug)]
pub enum SealedError {
    /// This key file cannot be used.
    KeyFile(PathBuf, KeyFileError),
    /// A key could not be made.
    KeyNotMade,
    /// This file cannot be written.
    Write(PathBuf, io::Error),
    /// There is no terminal to show or ask for a passphrase at.
    NoTerminal,
    /// The passphrase file does not hold one line.
    PassphraseFile(String),
    /// This text is not a key's id.
    NotAnId(String),
    /// The backup cannot be opened as a file.
    Backup(PathBuf, io::Error),
    /// The receipt cannot be used, and why.
    Receipt(PathBuf, String),
    /// The backup is refused.
    Open(OpenError),
    /// The backup is not restored.
    Restore(RestoreError),
    /// Nothing could be salvaged.
    Salvage(SalvageError),
    /// It stands so to the receipt.
    Standing(Standing),
    /// It is sealed to other keys than the ones asked for.
    Recipients,
    /// It was salvaged: written, and not whole.
    Incomplete,
    /// It is whole, and nothing shows who made it.
    OriginNotProven,
    /// Standard input was given where a file is needed, and for what.
    NeedsAFile(&'static str),
    /// The report could not be written.
    Output(io::Error),
}

impl fmt::Display for SealedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // The rule for secret files names the file itself.
            SealedError::KeyFile(_, e @ KeyFileError::Read(_)) => e.fmt(f),
            SealedError::KeyFile(path, e) => write!(f, "{}: {e}", path.display()),
            SealedError::KeyNotMade => {
                f.write_str("the key could not be made: its memory could not be locked")
            }
            SealedError::Write(path, e) => {
                write!(f, "{} cannot be written: {e}", path.display())
            }
            SealedError::NoTerminal => f.write_str(
                "there is no terminal to show or ask for the passphrase at: name a file with \
                 --passphrase-file, or use --no-passphrase",
            ),
            SealedError::PassphraseFile(why) => write!(f, "the passphrase file: {why}"),
            SealedError::NotAnId(text) => write!(
                f,
                "a key's id is 96 lower-case hex digits, as `backup keygen` prints them, and \
                 {} characters were given",
                text.chars().count()
            ),
            SealedError::Backup(path, e) => {
                write!(f, "the backup {} cannot be read: {e}", path.display())
            }
            SealedError::Receipt(path, why) => {
                write!(f, "the receipt {} cannot be used: {why}", path.display())
            }
            SealedError::Open(e) => e.fmt(f),
            SealedError::Restore(e) => e.fmt(f),
            SealedError::Salvage(e) => e.fmt(f),
            SealedError::Standing(standing) => f.write_str(match standing {
                Standing::Older => {
                    "the backup is older than the receipt: a newer one was made and this was \
                     put in its place, or the wrong file was given"
                }
                Standing::Fork => {
                    "the backup and the receipt are on two branches of one series: a server and \
                     its clone both made backups. Decide which server is the right one"
                }
                Standing::OtherSeries => {
                    "the backup is of another series than the receipt, so nothing shows which \
                     is newer: a new series begins when the server's journal is lost, or on \
                     another server"
                }
                Standing::Same | Standing::Newer => "the backup is not older than the receipt",
            }),
            SealedError::Recipients => f.write_str(
                "the backup is not sealed to exactly the keys given; its report names those it \
                 is sealed to",
            ),
            SealedError::Incomplete => f.write_str(
                "what could be read of the backup is written, and it is not whole: see the \
                 report, and look for another copy of the backup first",
            ),
            SealedError::OriginNotProven => f.write_str(
                "the backup is whole, and no signature was checked: anyone who has the public \
                 seal key can have made it",
            ),
            SealedError::NeedsAFile(what) => {
                write!(f, "{what} needs the backup as a file, not standard input")
            }
            SealedError::Output(e) => write!(f, "the output could not be written: {e}"),
        }
    }
}

impl From<Failed> for SealedError {
    fn from(_: Failed) -> SealedError {
        SealedError::KeyNotMade
    }
}

impl From<OpenError> for SealedError {
    fn from(e: OpenError) -> SealedError {
        SealedError::Open(e)
    }
}

impl From<RestoreError> for SealedError {
    fn from(e: RestoreError) -> SealedError {
        SealedError::Restore(e)
    }
}

fn report(out: &mut dyn Write, value: &Value) -> Result<(), SealedError> {
    writeln!(out, "{value}")
        .and_then(|()| out.flush())
        .map_err(SealedError::Output)
}

/// Writes a new file with `mode`, synced, and never over one that is there.
fn write_new(path: &Path, mode: u32, bytes: &[u8]) -> Result<(), SealedError> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .map_err(|e| SealedError::Write(path.to_owned(), e))
}

/// `<path>.pub`.
fn public_beside(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".pub");
    name.into()
}

/// The passphrase in the file at `path`.
fn passphrase_in(path: &Path) -> Result<Zeroizing<Vec<u8>>, SealedError> {
    let bytes =
        crate::secret_file::read(path, "--passphrase-file").map_err(SealedError::PassphraseFile)?;
    let bad = |why: &str| SealedError::PassphraseFile(format!("{}: {why}", path.display()));
    let text = std::str::from_utf8(&bytes).map_err(|_| bad("not text"))?;
    let line = crate::secret_file::secret_line(text).map_err(bad)?;
    Ok(Zeroizing::new(line.as_bytes().to_vec()))
}

/// The process's terminal.
fn terminal() -> Result<File, SealedError> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|_| SealedError::NoTerminal)
}

/// Asks for a passphrase at the terminal, which does not show it.
fn asked() -> Result<Zeroizing<Vec<u8>>, SealedError> {
    let mut tty = terminal()?;
    let was = tcgetattr(&tty).map_err(|_| SealedError::NoTerminal)?;
    let mut quiet = was.clone();
    quiet.local_modes.remove(LocalModes::ECHO);
    tcsetattr(&tty, OptionalActions::Flush, &quiet).map_err(|_| SealedError::NoTerminal)?;
    let typed = (|| {
        write!(tty, "Passphrase of the private key: ")?;
        let mut line = Zeroizing::new(Vec::with_capacity(1024));
        let mut byte = [0];
        while line.len() < 1024 && tty.read(&mut byte)? == 1 && byte[0] != b'\n' {
            line.push(byte[0]);
        }
        writeln!(tty)?;
        io::Result::Ok(line)
    })();
    // Best effort: a terminal that is gone needs no echo.
    let _ = tcsetattr(&tty, OptionalActions::Flush, &was);
    typed.map_err(|_| SealedError::NoTerminal)
}

/// `backup keygen`: makes a key pair in two new files, and prints the id
/// to compare over another channel.
///
/// # Errors
///
/// A [`SealedError`]; then no private file is left without its public one.
pub fn keygen(request: &Keygen, out: &mut dyn Write) -> Result<(), SealedError> {
    let public_at = public_beside(&request.out);
    let (private, public, id) = if request.signing {
        let seed = crypto::signing_private()?;
        let signer = Signer::new(&seed)?;
        (
            keys::signing_private_file(&seed)?,
            keys::signing_public_file(&signer.public),
            crypto::signer_id(&signer.public),
        )
    } else {
        let phrase = match &request.passphrase {
            PassphraseFrom::None => None,
            PassphraseFrom::File(path) => Some(passphrase_in(path)?),
            PassphraseFrom::Terminal => {
                let mut tty = terminal()?;
                let phrase = keys::passphrase()?;
                writeln!(
                    tty,
                    "The passphrase of the private key, shown this once. Write it down, and \
                     keep it apart from the file:\n\n    {}\n\nWithout it, or without the \
                     file, no backup sealed to this key alone can ever be opened.",
                    phrase.as_str()
                )
                .map_err(|_| SealedError::NoTerminal)?;
                Some(Zeroizing::new(phrase.as_bytes().to_vec()))
            }
        };
        let key = SealKey::generate()?;
        (
            key.file(phrase.as_ref().map(|p| p.as_slice()))?,
            keys::seal_public_file(&key.public),
            key.public.id(),
        )
    };
    // The public file first: a private key whose public half is lost can
    // be made of it again, and a run that fails here leaves no secret.
    write_new(&public_at, 0o644, &public)?;
    if let Err(e) = write_new(&request.out, crate::fs::FILE_MODE, &private) {
        // Best effort: the failure above is the one reported.
        let _ = std::fs::remove_file(&public_at);
        return Err(e);
    }
    report(
        out,
        &json!({
            "id": id.to_string(),
            "kind": if request.signing { "signing" } else { "seal" },
            "private": request.out.display().to_string(),
            "public": public_at.display().to_string(),
        }),
    )
}

/// The verifiers in `files`.
fn verifiers(files: &[PathBuf]) -> Result<Vec<Verifier>, SealedError> {
    files
        .iter()
        .map(|path| {
            keys::read_public(path)
                .and_then(|text| Verifier::parse(&text))
                .map_err(|e| SealedError::KeyFile(path.clone(), e))
        })
        .collect()
}

/// The receipt in the file at `path`, once one of `signers` is seen to
/// have signed it.
fn receipt_in(path: &Path, signers: &[Verifier]) -> Result<(Receipt, Statement), SealedError> {
    let bad = |why: String| SealedError::Receipt(path.to_owned(), why);
    let mut text = Vec::new();
    File::open(path)
        .and_then(|file| file.take(RECEIPT_MAX + 1).read_to_end(&mut text))
        .map_err(|e| bad(e.to_string()))?;
    if text.len() as u64 > RECEIPT_MAX {
        return Err(bad("too long for a receipt".to_owned()));
    }
    let receipt: Receipt =
        serde_json::from_slice(&text).map_err(|e| bad(crate::toml_file::reason(&e.to_string())))?;
    let statement = verify_receipt(&receipt, signers).map_err(|e| bad(e.to_string()))?;
    Ok((receipt, statement))
}

/// The backup at `path`, `-` for standard input, and its size when it is a
/// regular file.
fn backup_at(path: &Path) -> Result<(Box<dyn Read>, Option<u64>), SealedError> {
    if path.as_os_str() == "-" {
        return Ok((Box::new(io::stdin().lock()), None));
    }
    let fail = |e| SealedError::Backup(path.to_owned(), e);
    let file = File::open(path).map_err(fail)?;
    let of = file.metadata().map_err(fail)?;
    let size = of.is_file().then_some(of.len());
    // The small reads are of frames; a chunk is read past the buffer.
    Ok((Box::new(BufReader::new(file)), size))
}

/// The words of a report: what was shown, and what was not looked at.
const PROVEN: &str = "proven";
const NOT_PROVEN: &str = "not proven";
const NOT_CHECKED: &str = "not checked";

/// The part of a report that says which backup it is.
fn described(statement: &Statement) -> Value {
    let place = &statement.place;
    let at = place
        .claimed_at
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    json!({
        "backup": place.backup,
        "series": place.series,
        "number": place.number,
        "previous": place.previous.map(|p| p.number),
        "history": statement.history,
        "claimed_at": at,
        "signer": place.signer,
        "recipients": statement.recipients,
        "needs_root": statement.root,
        "bytes": statement.sealed_bytes,
    })
}

/// How the backup stands to the receipt in `newest`, if one was given.
fn standing(
    statement: &Statement,
    receipt: &Receipt,
    newest: Option<&(Receipt, Statement)>,
) -> Option<Standing> {
    newest.map(|(kept, old)| {
        Standing::of(
            (statement, receipt.statement.as_bytes()),
            (old, kept.statement.as_bytes()),
        )
    })
}

/// The word for the check against a receipt, and what a refusal says.
fn age(standing: Option<Standing>) -> (&'static str, Result<(), SealedError>) {
    match standing {
        None => (NOT_CHECKED, Ok(())),
        Some(standing) if standing.is_accepted() => (PROVEN, Ok(())),
        Some(standing) => (NOT_PROVEN, Err(SealedError::Standing(standing))),
    }
}

/// `backup verify`: what public keys alone can show of a backup.
///
/// # Errors
///
/// A [`SealedError`]; the report is printed first when the backup is whole
/// and a check against `newest` or `recipients` fails.
pub fn verify(request: &Verify, out: &mut dyn Write) -> Result<(), SealedError> {
    let mut wanted = request
        .recipients
        .iter()
        .map(|id| Hex::<48>::parse(id).ok_or_else(|| SealedError::NotAnId(id.clone())))
        .collect::<Result<Vec<_>, _>>()?;
    let signers = verifiers(&request.signers)?;
    let newest = request
        .newest
        .as_deref()
        .map(|path| receipt_in(path, &signers))
        .transpose()?;
    let (from, _) = backup_at(&request.backup)?;
    let (statement, receipt) = restore::verify(from, &signers)?;
    let (not_older, too_old) = age(standing(&statement, &receipt, newest.as_ref()));
    let mut found = statement.recipients.clone();
    found.sort_unstable();
    wanted.sort_unstable();
    let (sealed_to, others) = match (wanted.is_empty(), wanted == found) {
        (true, _) => (NOT_CHECKED, Ok(())),
        (false, true) => (PROVEN, Ok(())),
        (false, false) => (NOT_PROVEN, Err(SealedError::Recipients)),
    };
    let mut said = described(&statement);
    said["checks"] = json!({
        "signed_by_the_signer": PROVEN,
        "whole_and_unchanged": PROVEN,
        "sealed_to_the_recipients_given": sealed_to,
        "not_older_than_the_receipt": not_older,
        "opens_with_a_private_key": NOT_CHECKED,
        "opens_under_the_root_key": NOT_CHECKED,
    });
    report(out, &said)?;
    too_old.and(others)
}

/// The private seal key a restore needs.
fn seal_key(path: &Path, from: &PassphraseFrom) -> Result<SealKey, SealedError> {
    let fail = |e| SealedError::KeyFile(path.to_owned(), e);
    let text = keys::read_private(path, "--key").map_err(fail)?;
    let mut missing = None;
    let key = SealKey::parse(&text, &mut || {
        let phrase = match from {
            PassphraseFrom::Terminal => asked(),
            PassphraseFrom::File(path) => passphrase_in(path),
            PassphraseFrom::None => return None,
        };
        phrase.map_err(|e| missing = Some(e)).ok()
    });
    match missing {
        Some(e) => Err(e),
        None => key.map_err(fail),
    }
}

/// `restore`: opens a backup, checks all of it, and writes it to a new
/// directory, or for a rehearsal nowhere.
///
/// # Errors
///
/// A [`SealedError`]. [`SealedError::Incomplete`] and
/// [`SealedError::OriginNotProven`] come after the directory was written
/// and the report printed.
pub fn restore(request: &Restore, out: &mut dyn Write) -> Result<(), SealedError> {
    let from_stdin = request.backup.as_os_str() == "-";
    if from_stdin && request.unknown_signer {
        return Err(SealedError::NeedsAFile("--unknown-signer"));
    }
    if from_stdin && request.salvage {
        return Err(SealedError::NeedsAFile("--salvage"));
    }
    let known = verifiers(&request.signers)?;
    let signers = if request.unknown_signer {
        Signers::Unknown
    } else {
        Signers::Known(&known)
    };
    let newest = request
        .newest
        .as_deref()
        .map(|path| receipt_in(path, &known))
        .transpose()?;
    let key = seal_key(&request.key, &request.passphrase)?;
    // clap asks for the directory with --salvage: a rehearsal of it would
    // say nothing that `restore --rehearse` does not.
    if let (true, Some(to)) = (request.salvage, &request.to) {
        return salvaged(request, to, &key, signers, out);
    }
    let (from, size) = backup_at(&request.backup)?;
    let opened;
    let too_old;
    let not_older;
    if let Some(to) = &request.to {
        let mut directory = NewDirectory::begin(to)?;
        directory.make_sure_of_room(size.unwrap_or(0))?;
        opened = restore::open(from, &key, signers, &mut directory)?;
        (not_older, too_old) = age(standing(
            &opened.statement,
            &opened.receipt,
            newest.as_ref(),
        ));
        // A backup older than the receipt is not given its name.
        if too_old.is_ok() {
            directory.publish()?;
        }
    } else {
        opened = restore::open(from, &key, signers, &mut Nowhere)?;
        (not_older, too_old) = age(standing(
            &opened.statement,
            &opened.receipt,
            newest.as_ref(),
        ));
    }
    let written = request.to.as_ref().filter(|_| too_old.is_ok());
    report(out, &restored(&opened, not_older, written))?;
    too_old?;
    if opened.signer.is_none() {
        return Err(SealedError::OriginNotProven);
    }
    Ok(())
}

/// The report of a backup that opened.
fn restored(opened: &Opened, not_older: &str, to: Option<&PathBuf>) -> Value {
    let manifest = &opened.manifest;
    let signed = if opened.signer.is_some() {
        PROVEN
    } else {
        NOT_CHECKED
    };
    let mut said = described(&opened.statement);
    said["contents"] = json!({
        "kind": manifest.kind,
        "server_version": manifest.server_version,
        "data": manifest.data,
        "files": manifest.files,
        "dropped": manifest.dropped,
        "bytes": manifest.bytes,
    });
    said["to"] = json!(to.map(|to| to.display().to_string()));
    let mut checks = json!({
        "signed_by_the_signer": signed,
        "whole_and_unchanged": PROVEN,
        "not_older_than_the_receipt": not_older,
        "opens_with_a_private_key": PROVEN,
        "every_file_as_it_was_read": PROVEN,
        "opens_under_the_root_key": NOT_CHECKED,
    });
    if manifest.kind == Kind::Files {
        let end = match manifest.source_end {
            SourceEnd::NotChecked => NOT_CHECKED,
            SourceEnd::Files | SourceEnd::ProgramSucceeded => PROVEN,
        };
        checks["source_read_to_its_end"] = end.into();
        checks["contents_examined"] = NOT_CHECKED.into();
    }
    said["checks"] = checks;
    said
}

/// `restore --salvage`.
fn salvaged(
    request: &Restore,
    to: &Path,
    key: &SealKey,
    signers: Signers<'_>,
    out: &mut dyn Write,
) -> Result<(), SealedError> {
    let fail = |e| SealedError::Backup(request.backup.clone(), e);
    let mut from = BufReader::new(File::open(&request.backup).map_err(fail)?);
    let mut directory = NewDirectory::begin(to)?;
    let found = salvage(&mut from, key, signers, &mut directory).map_err(SealedError::Salvage)?;
    // The directory carries the mark with it, whoever finds it later.
    let (mark, path) = free_mark(directory.partial())?;
    let said = json!({
        "to": to.display().to_string(),
        "mark": mark,
        "files": found.files,
        "held": found.held,
        "damaged": found.damaged,
        "lost_chunks": found.lost_chunks,
        "second_header": found.second_header,
        "checks": {
            "whole_and_unchanged": NOT_PROVEN,
            "made_by_the_signer": NOT_PROVEN,
            "each_file_as_its_record_states": PROVEN,
        },
        "warning": "not whole, and not proven to be the signer's: any recipient could have \
                    made these files",
    });
    write_new(&path, crate::fs::FILE_MODE, format!("{said}\n").as_bytes())?;
    directory.publish()?;
    report(out, &said)?;
    Err(SealedError::Incomplete)
}

/// The file that marks a directory as salvaged: its report.
pub const SALVAGED: &str = "SALVAGED.json";

/// The name of the mark in `directory`, which no other process writes to,
/// and its path: [`SALVAGED`], or `SALVAGED-1.json` and on where the backup
/// held files of these names.
fn free_mark(directory: &Path) -> Result<(String, PathBuf), SealedError> {
    let mut name = SALVAGED.to_owned();
    let mut n = 0_u64;
    loop {
        let path = directory.join(&name);
        match path.symlink_metadata() {
            Ok(_) => {
                n += 1;
                name = format!("SALVAGED-{n}.json");
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((name, path)),
            Err(e) => return Err(SealedError::Write(path, e)),
        }
    }
}

#[cfg(test)]
#[path = "sealed_tests.rs"]
mod tests;
