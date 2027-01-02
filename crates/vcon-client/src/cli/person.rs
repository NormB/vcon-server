// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `person find`: the list of the vCons a person is in. The list names
//! vCons of a person, so it is personal data: a file of it is for its owner
//! only. What was asked is read from a file or standard input, never from
//! the command line, which other users and the shell's history see, and no
//! line of the program repeats it.

use std::fs::{File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use clap::Args;
use serde_json::{Value, json};

use super::commands::Done;
use super::report::{self, Exit, Failure};
use crate::{Client, Error};

/// The longest person the server reads.
const MOST: u64 = 16 << 10;

#[derive(Args)]
pub(super) struct Find {
    /// Who: a JSON file, or - for standard input, with one or more of the
    /// lists tel, mailto, sip, name and did, and country, the country code
    /// of numbers written without one. Example: {"tel": ["+15555550101"],
    /// "country": "1"}
    #[arg(long, value_name = "FILE")]
    person: PathBuf,
    /// Write the list to this new file, for its owner only, and not to
    /// standard output. A file the shell makes with > may be open to others
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
    /// Go on where a run ended that did not come to its end: what it
    /// printed as next. The list then has the rest only
    #[arg(long, value_name = "CURSOR")]
    after: Option<String>,
}

/// Where the list goes, a line at a time: a run that is stopped leaves what
/// it found, without the last line.
enum List<'a> {
    Shown,
    File(&'a Path, File),
}

impl List<'_> {
    fn line(&mut self, members: Value) -> Result<(), Failure> {
        match self {
            List::Shown => report::result(members),
            List::File(path, file) => writeln!(file, "{}", report::ascii(&members.to_string()))
                .map_err(|error| cannot(path, &error)),
        }
    }

    fn end(self) -> Result<(), Failure> {
        match self {
            List::Shown => Ok(()),
            List::File(path, file) => file.sync_all().map_err(|error| cannot(path, &error)),
        }
    }
}

/// Whether users other than its owner can read `file`, if it is a file.
fn open_to_others(file: &File) -> bool {
    file.metadata()
        .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o044 != 0)
}

fn cannot(path: &Path, error: &std::io::Error) -> Failure {
    Failure::new(Exit::File, format!("{}: {error}", path.display()))
}

/// The person in the file, and whether others can read that too. An error
/// says what is wrong and never what is in it.
fn person(path: &Path) -> Result<(Value, bool), Failure> {
    let mut text = Vec::new();
    let mut open = false;
    let read = if path.as_os_str() == "-" {
        std::io::stdin().take(MOST + 1).read_to_end(&mut text)
    } else {
        File::open(path).and_then(|file| {
            open = open_to_others(&file);
            file.take(MOST + 1).read_to_end(&mut text)
        })
    };
    read.map_err(|error| cannot(path, &error))?;
    let wrong = |why: &str| {
        Failure::new(
            Exit::Settings,
            format!("the person in {}: {why}", path.display()),
        )
    };
    if text.len() as u64 > MOST {
        return Err(wrong("it is longer than 16384 bytes"));
    }
    match serde_json::from_slice(&text) {
        Ok(person @ Value::Object(_)) => Ok((person, open)),
        _ => Err(wrong("it is no JSON object")),
    }
}

/// What a run has found and left out so far.
#[derive(Default)]
struct Counts {
    looked_at: u64,
    certain: u64,
    possible: u64,
    mentioned: u64,
    left_out: u64,
    recordings_without_text: u64,
    files: u64,
    elsewhere: u64,
    not_attributed: u64,
}

impl Counts {
    fn named(&self) -> [(&'static str, u64); 8] {
        [
            ("looked_at", self.looked_at),
            ("certain", self.certain),
            ("possible", self.possible),
            ("mentioned", self.mentioned),
            ("not_looked_into", self.left_out),
            ("recordings_without_text", self.recordings_without_text),
            ("files", self.files),
            ("elsewhere", self.elsewhere),
        ]
    }

    /// What the list does not say, in words.
    fn notes(&self, ended: bool) -> Vec<String> {
        let mut notes = Vec::new();
        if !ended {
            notes.push("This list is not complete: the run ended before its end.".to_owned());
        }
        for (count, one, more) in [
            (
                self.left_out,
                "version was not looked into: see its line.",
                "versions were not looked into: see their lines.",
            ),
            (
                self.recordings_without_text,
                "recording has no transcript: what was said in it was not searched.",
                "recordings have no transcript: what was said in them was not searched.",
            ),
            (
                self.files,
                "part is no text that can be read, such as a picture: it was not searched.",
                "parts are no text that can be read, such as pictures: they were not searched.",
            ),
            (
                self.elsewhere,
                "body is held at a url and not in the vCon: it was not searched.",
                "bodies are held at a url and not in the vCon: they were not searched.",
            ),
            (
                self.not_attributed,
                "version names the person in a part that belongs to nobody. An erasure leaves \
                 that part: see not_attributed in its line.",
                "versions name the person in a part that belongs to nobody. An erasure leaves \
                 those parts: see not_attributed in their lines.",
            ),
        ] {
            match count {
                0 => {}
                1 => notes.push(format!("1 {one}")),
                _ => notes.push(format!("{count} {more}")),
            }
        }
        notes.push(
            "In a text, a name in another order or spelling, a number in words and a number of \
             fewer than eight digits can be missed."
                .to_owned(),
        );
        notes.push("Backups, exports and other systems were not searched.".to_owned());
        notes
    }
}

impl Find {
    pub(super) fn run(&self, client: &Client) -> Result<Done, Failure> {
        let (person, person_open) = person(&self.person)?;
        let mut list = match &self.out {
            None => List::Shown,
            // This fails for a file and for a symbolic link that is there.
            Some(path) => List::File(
                path,
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(path)
                    .map_err(|error| cannot(path, &error))?,
            ),
        };
        let mut counts = Counts::default();
        let mut after = self.after.clone();
        let mut stopped = walk(client, &person, &mut after, &mut list, &mut counts).err();
        let ended = stopped.is_none();
        let complete = ended && counts.left_out == 0;
        let mut notes = counts.notes(ended);
        if self.after.is_some() {
            notes.push("This list begins where another run ended: read both.".to_owned());
        }
        // Only what is a country code: the person is repeated nowhere.
        let country = person["country"].as_str().filter(|country| {
            let code = country.trim_start_matches('+');
            code.len() <= 3 && code.bytes().all(|b| b.is_ascii_digit())
        });
        match country {
            Some(country) => notes.push(format!(
                "Numbers without a country code were read as numbers of country {}.",
                country.trim_start_matches('+')
            )),
            None => notes.push(
                "No country was given: a number without its country code is only possible."
                    .to_owned(),
            ),
        }
        let shown = matches!(list, List::Shown)
            && std::io::stdout()
                .as_fd()
                .try_clone_to_owned()
                .is_ok_and(|out| open_to_others(&out.into()));
        for (open, what) in [(shown, "list"), (person_open, "person")] {
            if open {
                notes.push(format!(
                    "Other users can read the file of the {what}: change its mode."
                ));
            }
        }
        let mut done = Done::default();
        for (name, count) in counts.named() {
            done.count(name, count);
        }
        done.members.insert("complete".to_owned(), complete.into());
        done.members.insert("notes".to_owned(), json!(notes));
        if !ended {
            done.members.insert("next".to_owned(), json!(after));
        }
        let mut last = Value::Object(done.members.clone());
        last["result"] = "end".into();
        // Why the run stopped matters more than a list that cannot be closed.
        let closed = list.line(last).and_then(|()| list.end());
        if stopped.is_none() {
            stopped = closed.err();
        }
        done.partly = (!complete).then_some(Exit::LeftOut);
        done.stopped = stopped;
        Ok(done)
    }
}

/// Asks call after call, and lists what each one answers. `after` is where
/// the next call goes on, also when this ends early.
fn walk(
    client: &Client,
    person: &Value,
    after: &mut Option<String>,
    list: &mut List<'_>,
    counts: &mut Counts,
) -> Result<(), Failure> {
    loop {
        let part = client
            .person_find(person, after.as_deref())
            .map_err(failure)?;
        counts.looked_at += part.looked_at;
        counts.recordings_without_text += part.recordings_without_text;
        counts.files += part.files;
        counts.elsewhere += part.elsewhere;
        for mut found in part.found {
            match found["match"].as_str() {
                Some("certain") => counts.certain += 1,
                Some("mentioned") => counts.mentioned += 1,
                _ => counts.possible += 1,
            }
            if !found.is_object() {
                return Err(Error::Protocol("it lists no vCons".to_owned()).into());
            }
            if found["not_attributed"]
                .as_object()
                .is_some_and(|parts| !parts.is_empty())
            {
                counts.not_attributed += 1;
            }
            found["result"] = "found".into();
            list.line(found)?;
        }
        for (why, versions) in part.not_looked_into {
            for version in versions {
                counts.left_out += 1;
                list.line(json!({
                    "result": "not-looked-into", "why": why,
                    "uuid": version.uuid, "version": version.version,
                }))?;
            }
        }
        *after = part.next;
        if after.is_none() {
            return Ok(());
        }
    }
}

/// A refusal in words that fit this command.
fn failure(error: Error) -> Failure {
    let name = match &error {
        Error::Refused(problem)
        | Error::Busy {
            problem: Some(problem),
            ..
        } => problem.name().to_owned(),
        _ => String::new(),
    };
    let mut failure = Failure::from(error);
    match name.as_str() {
        "search-busy" => {
            failure.message = "other runs have all turns on this server: run it again later, or \
                 wait longer with --retry-for"
                .to_owned();
        }
        "no-route" => {
            failure.exit = Exit::Refused;
            failure.message = "this server cannot look for a person: update it".to_owned();
        }
        "bad-query" => {
            failure.message = "the server cannot read the person: give one or more of the lists \
                 tel, mailto, sip, name and did, each entry complete, and as country only a \
                 country code such as 1; and as --after only what a run printed as next"
                .to_owned();
        }
        _ => {}
    }
    failure
}
