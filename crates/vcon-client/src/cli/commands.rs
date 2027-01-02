// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The commands and their options.

use std::fs::{File, OpenOptions};
use std::io::{IsTerminal as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{ArgGroup, Args, Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};

use super::inputs::{self, Input, Inputs, Skipped};
use super::person::Find;
use super::report::{self, Exit, Failure, Members};
use crate::http::base;
use crate::journal::{Digest, digest, hex};
use crate::{
    Allow, Client, ClientFile, Confirmed, Error, Filter, Form, Journal, Key, Options, Problem,
    Profile, Records, Rules, Uuid, check, read_ca,
};

const AFTER_HELP: &str = "\
The server and the key come from a client file, the one `vcon-server tui` and
`vcon-server mcp` read (--client), or from --url and --key-file or --key-fd. No option
takes the key itself.

Results go to standard output, one JSON object a line; `get` writes the vCon. The last
line of standard error is the report, one JSON object. After an error, the report of
`store` holds the command to run again (run_again). A command line that is wrong has no
report.

Exit status:
   0  Everything was done, and everything compared is the same
   1  A file could not be read or written
   2  The command line, the client file, the key, the journal or the authorities
      are wrong
   3  At least one vCon is refused: by `check`, or by the server
   4  verify: at least one vCon differs, or is not proven to be the same
   5  The server refuses the request: the key, its scopes, consent or a quota
   6  The server has no such vCon, or it was deleted
   7  No answer in time, or a server that is too busy or failed. Run the command again:
      nothing is stored twice
   8  The answer is not one of a vcon-server
   9  Something is to be repaired first: the certificate is not trusted, or a vCon is
      damaged on the server
  10  person find: the list is there, but not everything could be looked into

This program is for github.com/NormB/vcon-server. It does not work with the Conserver,
the vcon-server of vcon-dev, whose API differs.";

/// Store, read, list, check and compare vCons on a NormB/vcon-server from
/// another machine. Not for the Conserver of vcon-dev
#[derive(Parser)]
#[command(version, after_help = AFTER_HELP)]
pub(crate) struct Cli {
    #[command(flatten)]
    connection: Connection,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
#[command(next_help_heading = "The server")]
struct Connection {
    /// The client file: TOML with url, key_file, and optionally ca,
    /// tls_profile and allow_classical_tls. Each option below wins over it
    #[arg(long, global = true, value_name = "FILE")]
    client: Option<PathBuf>,
    /// The server, as https://host:port
    #[arg(long, global = true)]
    url: Option<String>,
    /// A file that holds the API key alone and that other users cannot read
    #[arg(long, global = true, value_name = "FILE")]
    key_file: Option<PathBuf>,
    /// Read the API key from this open file descriptor, 3 or more
    #[arg(
        long,
        global = true,
        value_name = "NUMBER",
        conflicts_with = "key_file"
    )]
    key_fd: Option<u32>,
    /// Trust only the certificate authorities in this PEM file, not those of
    /// the system
    #[arg(long, global = true, value_name = "PEM")]
    ca: Option<PathBuf>,
    /// hybrid (X25519MLKEM768 first), approved (that without X25519 alone
    /// and ChaCha20-Poly1305) or cnsa2 (ML-KEM-1024 and ML-DSA-87
    /// only)
    #[arg(long, global = true, value_name = "PROFILE")]
    tls_profile: Option<String>,
    /// Refuse a server that has no post-quantum key exchange: only TLS 1.3
    /// with X25519MLKEM768 or SecP256r1MLKEM768 (ML-KEM, FIPS 203)
    #[arg(long, global = true, overrides_with = "allow_classical_tls")]
    no_classical_tls: bool,
    /// Take a server without a post-quantum key exchange, even when the
    /// client file says allow_classical_tls = false. This is the default;
    /// the last of the two typed wins
    #[arg(long, global = true, overrides_with = "no_classical_tls")]
    allow_classical_tls: bool,
    /// The longest time for one request [default: 60]
    #[arg(long, global = true, value_name = "SECONDS",
          value_parser = clap::value_parser!(u64).range(1..=3600))]
    timeout: Option<u64>,
    /// How long to repeat one request while the server is busy or does not
    /// answer; 0 repeats nothing [default: 60]
    #[arg(long, global = true, value_name = "SECONDS",
          value_parser = clap::value_parser!(u64).range(0..=86400))]
    retry_for: Option<u64>,
    /// The largest vCon that is read, in bytes [default: 67108864, and
    /// 16777216, the server's default, for check]
    #[arg(long, global = true, value_name = "BYTES",
          value_parser = clap::value_parser!(u64).range(1..=1 << 32))]
    max_size: Option<u64>,
    /// The most bytes a gzipped vCon may inflate to, limits.inflated of the
    /// server
    #[arg(long, global = true, value_name = "BYTES", default_value_t = 64 << 20,
          value_parser = clap::value_parser!(u64).range(1..=1 << 32))]
    max_inflated: u64,
}

#[derive(Subcommand)]
enum Command {
    /// Store vCons. The same bytes can be sent again: nothing is stored
    /// twice
    Store(Store),
    /// Read a vCon, byte for byte as it was stored
    Get(Get),
    /// List the vCons of the key's tenant, newest first
    List(ListArgs),
    /// Check vCons without a network, by the rules and in the words of the
    /// server
    Check(Check),
    /// Compare files with the server, with a journal, or with both, byte for
    /// byte. No signature is verified and nothing is decrypted
    Verify(Verify),
    /// Find the vCons of a person who asks for access or erasure
    #[command(subcommand)]
    Person(PersonCommand),
}

#[derive(Subcommand)]
enum PersonCommand {
    /// Look for a person in every version the server keeps: live, replaced
    /// and deleted, also where consent was withdrawn. It changes nothing.
    /// The key needs the scope legal
    Find(Find),
}

#[derive(Args)]
struct Paths {
    /// A file, a folder (its files that end in .vcon, .json, .vcon.gz or
    /// .json.gz, without its subfolders), or - for standard input
    #[arg(required = true, value_name = "PATH")]
    paths: Vec<PathBuf>,
}

#[derive(Args)]
struct Store {
    #[command(flatten)]
    paths: Paths,
    /// Note here what the server confirmed, and skip what is noted already.
    /// The file is made when it is not there
    #[arg(long, value_name = "FILE")]
    journal: Option<PathBuf>,
}

#[derive(Args)]
struct Get {
    /// The uuid of the vCon
    #[arg(value_parser = uuid)]
    uuid: Uuid,
    /// Write it to this new file, for its owner only, and not to standard
    /// output
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
    /// Read the masked view: what it holds, with no name, number or content
    #[arg(long)]
    masked: bool,
    /// What it is read for, when the tenant requires consent
    #[arg(long, value_name = "WORD")]
    purpose: Option<String>,
}

#[derive(Args)]
struct ListArgs {
    /// Only those first stored at this time or later, such as
    /// 2026-10-25T00:00:00Z
    #[arg(long, value_name = "TIME")]
    since: Option<String>,
    /// Only those first stored before this time
    #[arg(long, value_name = "TIME")]
    until: Option<String>,
    /// Stop after this many. The report then holds the cursor to go on from
    #[arg(long, value_name = "NUMBER", value_parser = clap::value_parser!(u64).range(1..))]
    max: Option<u64>,
    /// Go on from the cursor of an earlier report, with the same times
    #[arg(long)]
    cursor: Option<String>,
    /// What they are listed for, when the tenant requires consent
    #[arg(long, value_name = "WORD")]
    purpose: Option<String>,
}

#[derive(Args)]
struct Check {
    #[command(flatten)]
    paths: Paths,
    /// An extension that the server supports in `critical`; can be repeated
    #[arg(long, value_name = "NAME")]
    supports: Vec<String>,
    /// What the tenant is set to take; can be repeated
    #[arg(long, value_name = "WHAT")]
    allow: Vec<Relaxed>,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Relaxed {
    /// vCons without the member vcon (unversioned_vcons = accept)
    Unversioned,
    /// Members that no draft defines and extensions does not list
    /// (unlisted_members = accept)
    UnlistedMembers,
}

#[derive(Args)]
#[command(group = ArgGroup::new("with").required(true).multiple(true).args(["server", "journal"]))]
struct Verify {
    #[command(flatten)]
    paths: Paths,
    /// Compare with what the server returns now
    #[arg(long)]
    server: bool,
    /// Compare with what the server confirmed when `store --journal` ran
    #[arg(long, value_name = "FILE")]
    journal: Option<PathBuf>,
    /// What they are read for, when the tenant requires consent
    #[arg(long, value_name = "WORD", requires = "server")]
    purpose: Option<String>,
}

fn uuid(text: &str) -> Result<Uuid, String> {
    vcon::parse_uuid(text).ok_or_else(|| "it is not 8-4-4-4-12 hexadecimal digits".to_owned())
}

/// The outcome of a command: what the report counts, and how it ended.
#[derive(Default)]
pub(super) struct Done {
    pub(super) members: Members,
    pub(super) partly: Option<Exit>,
    pub(super) stopped: Option<Failure>,
}

impl Done {
    pub(super) fn count(&mut self, name: &str, count: u64) {
        self.members.insert(name.to_owned(), count.into());
    }

    /// Whether the same command can do better the next time: something was
    /// left undone, and the command itself is not what is wrong.
    fn can_run_again(&self) -> bool {
        self.stopped
            .as_ref()
            .map_or(self.partly.is_some(), |failure| {
                failure.exit != Exit::Settings
            })
    }

    /// Notes what a run over files left out, and whether it was stopped.
    fn finish(mut self, skipped: &Skipped, run: Result<(), Failure>) -> Done {
        self.count("ignored", skipped.ignored);
        self.count("unreadable", skipped.unreadable);
        if skipped.unreadable > 0 {
            self.partly = Some(Exit::File);
        }
        self.stopped = run.err();
        self
    }
}

impl Cli {
    pub(crate) fn run(&self) -> ExitCode {
        let (name, done) = match &self.command {
            Command::Store(options) => ("store", self.connection.store(options)),
            Command::Get(options) => ("get", self.connection.get(options)),
            Command::List(options) => ("list", self.connection.list(options)),
            Command::Check(options) => ("check", self.connection.check(options)),
            Command::Verify(options) => ("verify", self.connection.verify(options)),
            Command::Person(PersonCommand::Find(options)) => (
                "person find",
                self.connection
                    .open()
                    .and_then(|client| options.run(&client)),
            ),
        };
        let mut done = done.unwrap_or_else(|failure| Done {
            stopped: Some(failure),
            ..Done::default()
        });
        if let Command::Store(options) = &self.command
            && done.can_run_again()
            && !inputs::have_stdin(&options.paths.paths)
        {
            done.members
                .insert("run_again".to_owned(), this_command().into());
        }
        report::close(name, done.members, done.partly, done.stopped)
    }
}

impl Connection {
    fn open(&self) -> Result<Client, Failure> {
        let file = self.client.as_deref().map(ClientFile::read).transpose()?;
        let missing =
            |what: &str| Failure::new(Exit::Settings, format!("give --client, or {what}"));
        let url = self
            .url
            .as_deref()
            .or(file.as_ref().map(|file| file.url.as_str()))
            .ok_or_else(|| missing("--url"))?;
        // Before the key and the authorities are read.
        base(url)?;
        let mut options = match (&file, &self.ca) {
            // The file's own authorities are not even read when --ca wins.
            (Some(file), None) => Options::from_file(file)?,
            _ => Options::default(),
        };
        if let Some(ca) = &self.ca {
            options.ca = Some(read_ca(ca)?);
        }
        if let Some(file) = &file {
            options.tls_profile = file.tls_profile;
            options.allow_classical_tls = file.allow_classical_tls;
        }
        if let Some(profile) = &self.tls_profile {
            options.tls_profile = Profile::parse(profile)?;
        }
        if self.no_classical_tls || self.allow_classical_tls {
            options.allow_classical_tls = self.allow_classical_tls;
        }
        if let Some(seconds) = self.timeout {
            options.timeout = Duration::from_secs(seconds);
        }
        if let Some(seconds) = self.retry_for {
            options.retry_for = Duration::from_secs(seconds);
        }
        options.max_answer = self.max_size();
        options.max_inflated = self.max_inflated;
        let key_file = self
            .key_file
            .as_deref()
            .or(file.as_ref().map(|file| file.key_file.as_path()));
        let key = match (self.key_fd, key_file) {
            (Some(number), _) => Key::from_descriptor(number)?,
            (None, Some(path)) => Key::from_file(path)?,
            (None, None) => return Err(missing("--key-file or --key-fd")),
        };
        let mut client = Client::new(url, &key, &options)?;
        client.on_repeat(report::repeating);
        Ok(client)
    }

    fn max_size(&self) -> u64 {
        self.max_size.unwrap_or(64 << 20)
    }

    fn store(&self, options: &Store) -> Result<Done, Failure> {
        let mut inputs = Inputs::new(&options.paths.paths, self.max_size())?;
        let client = self.open()?;
        let mut journal = match &options.journal {
            None => None,
            Some(path) => {
                let tenant = client.tenant()?.ok_or_else(|| {
                    Failure::new(Exit::Refused, "an operator's key stores no vCons")
                })?;
                let journal = Journal::open(path, client.url(), &tenant)?;
                inputs.without(journal.metadata().map_err(|error| {
                    Failure::new(Exit::File, format!("journal {}: {error}", path.display()))
                })?);
                Some(journal)
            }
        };
        let (mut new, mut held, mut noted, mut refused, mut damaged) = (0, 0, 0, 0, 0);
        let mut skipped = Skipped::default();
        let run = inputs.each(&mut skipped, |file, input| {
            let vcon = match input {
                Input::Read(vcon) => vcon,
                Input::TooLong => {
                    refused += 1;
                    return report::result(too_long(file, self.max_size()));
                }
                Input::Unreadable(error) => return report::result(unreadable(file, &error)),
            };
            let digest = journal.as_ref().map(|_| digest(vcon));
            if let Some(found) = journal.as_ref().zip(digest).and_then(|(j, d)| j.of(&d)) {
                noted += 1;
                return report::result(json!({
                    "file": file, "result": "in-journal",
                    "uuid": found.uuid(), "version": found.version(),
                }));
            }
            match client.store(vcon) {
                Ok(stored) => {
                    *(if stored.new { &mut new } else { &mut held }) += 1;
                    let warnings: Vec<&Value> =
                        stored.warnings.iter().map(|w| w.document()).collect();
                    report::result(json!({
                        "file": file,
                        "result": if stored.new { "stored" } else { "already-stored" },
                        "uuid": stored.uuid, "version": stored.version, "warnings": warnings,
                    }))?;
                    // Last: what was stored is told even when this fails.
                    if let (Some(journal), Some(digest)) = (&mut journal, digest) {
                        journal.record_digest(digest, &stored, file)?;
                    }
                    Ok(())
                }
                Err(Error::Refused(problem)) if problem.is_about_the_vcon() => {
                    refused += 1;
                    report::result(problem_line(file, "refused", &problem))
                }
                // The server holds the uuid and cannot read what it holds.
                Err(Error::Refused(problem)) if problem.name() == "damaged" => {
                    damaged += 1;
                    report::result(problem_line(file, "damaged", &problem))
                }
                Err(error) => {
                    let mut failure = Failure::from(error);
                    failure.message = format!("{file}: {}", failure.message);
                    Err(failure)
                }
            }
        });
        let mut done = Done::default();
        done.count("stored", new);
        done.count("already_stored", held);
        done.count("in_journal", noted);
        done.count("refused", refused);
        done.count("damaged", damaged);
        done.partly = match (damaged, refused) {
            (1.., _) => Some(Exit::Broken),
            (0, 1..) => Some(Exit::Vcon),
            (0, 0) => None,
        };
        Ok(done.finish(&skipped, run))
    }

    fn get(&self, options: &Get) -> Result<Done, Failure> {
        let client = self.open()?;
        // Before the request, which the server records as a read.
        if let Some(out) = &options.out
            && out.symlink_metadata().is_ok()
        {
            let why = format!("{}: it is there, and is not written over", out.display());
            return Err(Failure::new(Exit::File, why));
        }
        // Made and removed again, so that a stopped run leaves nothing.
        if let Some(out) = &options.out {
            drop(NewFile::create(out)?);
        }
        let purpose = options.purpose.as_deref();
        let mut done = Done::default();
        let bytes = if options.masked {
            let view = client.masked(options.uuid, purpose)?.to_string();
            let view = report::ascii(&view) + "\n";
            if options.out.is_none() {
                report::bytes(view.as_bytes())?;
            }
            view.into_bytes()
        } else {
            let fetched = client.get(options.uuid, purpose)?;
            if options.out.is_none() {
                if std::io::stdout().is_terminal() && !is_plain_text(&fetched.bytes) {
                    return Err(Failure::new(
                        Exit::Settings,
                        "the vCon has bytes that could control a terminal; give --out, or \
                         send it to a program",
                    ));
                }
                report::bytes(&fetched.bytes)?;
            }
            done.members
                .insert("version".to_owned(), fetched.version.into());
            done.members.insert("gzip".to_owned(), fetched.gzip.into());
            fetched.bytes
        };
        if let Some(out) = &options.out {
            NewFile::create(out)?.keep(&bytes)?;
        }
        done.members.insert("uuid".to_owned(), json!(options.uuid));
        done.members
            .insert("masked".to_owned(), options.masked.into());
        done.members
            .insert("sha256".to_owned(), hex(&digest(&bytes)).into());
        done.count("bytes", bytes.len() as u64);
        Ok(done)
    }

    fn list(&self, options: &ListArgs) -> Result<Done, Failure> {
        let client = self.open()?;
        let mut filter = Filter::default();
        filter.since.clone_from(&options.since);
        filter.until.clone_from(&options.until);
        filter.purpose.clone_from(&options.purpose);
        let mut cursor = options.cursor.clone();
        let mut left = options.max.unwrap_or(u64::MAX);
        let mut listed = 0;
        let mut run = || -> Result<(), Failure> {
            loop {
                let limit = u16::try_from(left.min(1000)).unwrap_or(1000);
                let page = client.page(&filter, limit, cursor.as_deref())?;
                for entry in &page.vcons {
                    report::result(json!({
                        "uuid": entry.uuid, "version": entry.version,
                        "stored_at": entry.stored_at, "updated_at": entry.updated_at,
                    }))?;
                    listed += 1;
                }
                left = left.saturating_sub(page.vcons.len() as u64);
                cursor = page.next;
                if cursor.is_none() || left == 0 {
                    return Ok(());
                }
            }
        };
        let stopped = run().err();
        let mut done = Done {
            stopped,
            ..Done::default()
        };
        done.count("listed", listed);
        done.members.insert("next".to_owned(), cursor.into());
        Ok(done)
    }

    fn check(&self, options: &Check) -> Result<Done, Failure> {
        let mut rules = Rules::default();
        rules.body = self.max_size.unwrap_or(rules.body);
        rules.inflated = self.max_inflated;
        rules.supported.extend(options.supports.iter().cloned());
        rules.allow = Allow::default()
            .with_unversioned(options.allow.contains(&Relaxed::Unversioned))
            .with_unlisted_members(options.allow.contains(&Relaxed::UnlistedMembers));
        let inputs = Inputs::new(&options.paths.paths, rules.body)?;
        let (mut good, mut refused) = (0, 0);
        let mut skipped = Skipped::default();
        let run = inputs.each(&mut skipped, |file, input| {
            let vcon = match input {
                Input::Read(vcon) => vcon,
                Input::TooLong => {
                    refused += 1;
                    return report::result(too_long(file, rules.body));
                }
                Input::Unreadable(error) => return report::result(unreadable(file, &error)),
            };
            match check(vcon, &rules) {
                Ok(found) => {
                    good += 1;
                    let warnings: Vec<&Value> =
                        found.warnings.iter().map(|w| w.document()).collect();
                    report::result(json!({
                        "file": file, "result": "ok", "uuid": found.uuid,
                        "form": found.form.as_str(), "gzip": found.gzip,
                        "syntax": found.syntax.as_str(), "warnings": warnings,
                    }))
                }
                Err(problem) => {
                    refused += 1;
                    report::result(problem_line(file, "refused", &problem))
                }
            }
        });
        let mut done = Done::default();
        done.count("ok", good);
        done.count("refused", refused);
        done.partly = (refused > 0).then_some(Exit::Vcon);
        Ok(done.finish(&skipped, run))
    }

    fn verify(&self, options: &Verify) -> Result<Done, Failure> {
        let inputs = Inputs::new(&options.paths.paths, self.max_size())?;
        let client = options.server.then(|| self.open()).transpose()?;
        let records = options.journal.as_deref().map(Records::read).transpose()?;
        if let (Some(client), Some(records)) = (&client, &records) {
            let tenant = client.tenant()?.unwrap_or_default();
            if !records.is_of(client.url(), &tenant) {
                return Err(Failure::new(
                    Exit::Settings,
                    "the journal is of another server or tenant",
                ));
            }
        }
        let (mut same, mut other) = (0, 0);
        let mut skipped = Skipped::default();
        let run = inputs.each(&mut skipped, |file, input| {
            let vcon = match input {
                Input::Read(vcon) => vcon,
                Input::TooLong => {
                    other += 1;
                    return report::result(too_long(file, self.max_size()));
                }
                Input::Unreadable(error) => return report::result(unreadable(file, &error)),
            };
            let digest = digest(vcon);
            let noted = records.as_ref().map(|records| records.of(&digest));
            let line = match &client {
                Some(client) => with_server(client, vcon, noted, options)?,
                None => with_journal(noted.flatten()),
            };
            let line = Compared {
                file,
                digest,
                noted,
            }
            .line(line);
            *(if line["result"] == "same" {
                &mut same
            } else {
                &mut other
            }) += 1;
            report::result(line)
        });
        let mut done = Done::default();
        done.count("same", same);
        done.count("not_same", other);
        done.partly = (other > 0).then_some(Exit::Differs);
        Ok(done.finish(&skipped, run))
    }
}

/// What every line of `verify` says beside its result.
struct Compared<'a> {
    file: &'a str,
    digest: Digest,
    /// `None` without a journal; `Some(None)` when it lacks these bytes.
    noted: Option<Option<Confirmed>>,
}

impl Compared<'_> {
    fn line(&self, mut line: Value) -> Value {
        line["file"] = self.file.into();
        line["sha256"] = hex(&self.digest).into();
        if let Some(noted) = self.noted {
            line["journal_version"] = json!(noted.map(|noted| noted.version()));
        }
        line
    }
}

/// Compares with the journal alone.
fn with_journal(noted: Option<Confirmed>) -> Value {
    match noted {
        Some(noted) => json!({
            "result": "same", "uuid": noted.uuid(), "compared_with": "journal",
        }),
        None => json!({ "result": "not-in-journal", "compared_with": "journal" }),
    }
}

/// Compares with what the server returns, and its version with the one
/// noted when these bytes were stored. With a journal, only bytes that it
/// has can be `same`.
fn with_server(
    client: &Client,
    vcon: &[u8],
    noted: Option<Option<Confirmed>>,
    options: &Verify,
) -> Result<Value, Failure> {
    let found = match client.verify(vcon, options.purpose.as_deref()) {
        Ok(found) => found,
        Err(Error::NotAVcon(problem)) => return Ok(refused_as("not-a-vcon", &problem)),
        Err(Error::Refused(problem)) => {
            let result = match (problem.status(), problem.name()) {
                (404 | 410, _) => "missing",
                (_, "damaged") => "damaged",
                (_, "consent-required" | "consent-scope" | "purpose-not-allowed") => "not-proven",
                _ => return Err(Error::Refused(problem).into()),
            };
            return Ok(refused_as(result, &problem));
        }
        Err(error @ Error::TooLong { .. }) => {
            return Ok(json!({ "result": "not-proven", "message": error.to_string() }));
        }
        Err(error) => return Err(error.into()),
    };
    let result = match (found.same, noted) {
        (false, _) => "differs",
        (true, Some(None)) => "not-in-journal",
        (true, Some(Some(noted))) if noted.version() != found.version => "replaced",
        (true, _) => "same",
    };
    let not_checked = match found.local.form {
        Form::Signed => json!(["signature"]),
        Form::Encrypted => json!(["signature", "content"]),
        _ => json!([]),
    };
    Ok(json!({
        "result": result, "uuid": found.local.uuid, "version": found.version,
        "server_sha256": hex(&found.remote_sha256), "form": found.local.form.as_str(),
        "not_checked": not_checked, "compared_with": "server",
    }))
}

fn refused_as(result: &str, problem: &Problem) -> Value {
    json!({ "result": result, "problem": problem.document() })
}

fn problem_line(file: &str, result: &str, problem: &Problem) -> Value {
    json!({ "file": file, "result": result, "problem": problem.document() })
}

fn too_long(file: &str, max: u64) -> Value {
    json!({
        "file": file, "result": "refused",
        "message": format!("it is longer than {max} bytes, the limit of --max-size"),
        "problem": Problem::too_large().document(),
    })
}

fn unreadable(file: &str, error: &std::io::Error) -> Value {
    json!({ "file": file, "result": "unreadable", "message": error.to_string() })
}

/// The command line that this run was started with, for a shell.
fn this_command() -> String {
    let words: Vec<String> = std::env::args_os()
        .map(|word| quoted(&word.to_string_lossy()))
        .collect();
    words.join(" ")
}

/// Whether a terminal shows `bytes` and does nothing else: text without
/// control characters but the white space of JSON.
fn is_plain_text(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok_and(|text| {
        !text
            .chars()
            .any(|c| c.is_control() && !"\t\n\r".contains(c))
    })
}

/// `word` as a shell reads it back.
fn quoted(word: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_./:=@%+,".contains(&byte);
    if !word.is_empty() && word.bytes().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// A new file for its owner only. Dropped before [`keep`](Self::keep), it is
/// removed again.
struct NewFile<'a> {
    path: &'a Path,
    file: File,
    done: bool,
}

impl<'a> NewFile<'a> {
    fn create(path: &'a Path) -> Result<NewFile<'a>, Failure> {
        // This fails for a file and for a symbolic link that is there.
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(|error| Failure::new(Exit::File, format!("{}: {error}", path.display())))?;
        Ok(NewFile {
            path,
            file,
            done: false,
        })
    }

    fn keep(mut self, bytes: &[u8]) -> Result<(), Failure> {
        self.file
            .write_all(bytes)
            .and_then(|()| self.file.sync_all())
            .map_err(|error| {
                Failure::new(Exit::File, format!("{}: {error}", self.path.display()))
            })?;
        self.done = true;
        Ok(())
    }
}

impl Drop for NewFile<'_> {
    fn drop(&mut self) {
        if !self.done {
            // This run made it. The error that led here is the one to tell.
            let _ = std::fs::remove_file(self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    use super::*;

    #[test]
    fn the_command_line_is_well_formed() {
        Cli::command().debug_assert();
    }

    #[test]
    fn text_with_a_control_character_is_not_plain() {
        for text in ["{\"a\":\"\u{e9}\"}\r\n\t", ""] {
            assert!(is_plain_text(text.as_bytes()), "{text:?} does nothing");
        }
        for bytes in [
            &b"\x1b[2J"[..],
            b"\x07",
            b"\x7f",
            "\u{9b}2J".as_bytes(),
            b"\x1f\x8b",
            b"\xff",
        ] {
            assert!(!is_plain_text(bytes), "{bytes:?} may do something");
        }
    }

    #[test]
    fn a_file_that_came_there_during_the_request_is_not_written_over() {
        let dir = tempfile::tempdir().expect("a directory");
        let (file, link) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&file, "mine").expect("written");
        std::os::unix::fs::symlink(&file, &link).expect("a link");
        for path in [&file, &link] {
            assert!(NewFile::create(path).is_err(), "it is refused");
        }
        assert_eq!(std::fs::read(&file).expect("reads"), b"mine", "it is kept");
    }

    #[test]
    fn a_word_is_quoted_when_a_shell_would_read_another() {
        for (word, shown) in [
            ("--journal", "--journal"),
            ("a b", "'a b'"),
            ("it's", "'it'\\''s'"),
            ("$x", "'$x'"),
            ("", "''"),
        ] {
            assert_eq!(quoted(word), shown, "the shell reads {word:?} back");
        }
    }
}
