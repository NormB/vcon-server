// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! `vcon-server audit verify`: checks an audit log end to end against its
//! leaves and signed checkpoints and names the first record that breaks
//! it.
//!
//! The log is a tenant's or the admin log, read live from the catalogs
//! beside a serving server, or an export of it in a file with the
//! checkpoints and keys that `GET /audit/checkpoints` and
//! `GET /audit/checkpoint-keys` served. Live, the checkpoints and keys are
//! read before the records, so every checkpoint covers records the read
//! holds. Either way the records are checked as they are read, never held
//! whole, and the read stops at the first break.
//!
//! A witness is a copy of checkpoint lines kept outside the server: the
//! root at each of its places must be the log's. It shows a log that was
//! rewritten and signed again by someone who holds the signing key.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::json;

use super::{CommandError, Log, line, tenant_id};
use crate::audit::AuditError;
use crate::audit::chain::{self, Log as AuditLog};
use crate::audit::checkpoint::{Payload, SignatureScheme};
use crate::audit::lines::{self, LineError};
use crate::audit::verify::{
    Break, BreakKind, Key, Report, Setup, Signed, Verifier, Warning, Witness,
};
use crate::ids::TenantId;
use crate::tenants::{TenantError, Tenants};

/// What to check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub log: Log,
    /// An export of the log and its checkpoints and keys, in files, in
    /// place of the live log.
    pub files: Option<Files>,
    /// Files of checkpoint lines kept outside the server.
    pub witnesses: Vec<PathBuf>,
    /// The public keys, in hex, that alone may sign; any published key
    /// when none is given.
    pub trusted: Vec<String>,
}

/// An export and what checks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    /// What `audit export` wrote.
    pub log: PathBuf,
    /// What `GET /audit/checkpoints` served; with none, every record is
    /// in the unsigned tail.
    pub checkpoints: Option<PathBuf>,
    /// What `GET /audit/checkpoint-keys` served.
    pub keys: Option<PathBuf>,
}

/// Checks the live log the request names, in the catalogs `tenants`
/// opened, and writes the report.
pub fn live(tenants: &Tenants, request: &Request, out: &mut dyn Write) -> Result<(), CommandError> {
    let audit_failed = |_| CommandError::Tenant(TenantError::Io);
    let (log, store, (stored, published)) = match &request.log {
        Log::Admin => (
            AuditLog::Admin,
            None,
            tenants.admin_checkpoints(0).map_err(CommandError::Tenant)?,
        ),
        Log::Tenant(id) => {
            let id = tenant_id(id)?;
            let store = tenants.store(id)?;
            let read = store.checkpoints(0).map_err(audit_failed)?;
            (AuditLog::Tenant(id), Some(store), read)
        }
    };
    let keys: Vec<Key> = published
        .iter()
        .map(|k| Key {
            key_id: k.key_id,
            public: k.public.clone(),
        })
        .collect();
    let mut checkpoints = Vec::with_capacity(stored.len());
    for c in stored {
        match Payload::from_bytes(&c.payload) {
            Ok(payload) => checkpoints.push(Signed {
                payload,
                signature: c.signature,
            }),
            // Bytes that are no payload were signed by no key.
            Err(_) => {
                let report = Report {
                    broken: Some(Break {
                        kind: BreakKind::Signature,
                        n: c.n,
                        seq: None,
                    }),
                    ..Report::default()
                };
                return broken(log, report, out);
            }
        }
    }
    let witnesses = witnesses(log, &request.witnesses)?;
    let trusted = trusted(&request.trusted)?;
    let mut feed = Feed::new(Verifier::new(Setup {
        log,
        checkpoints: &checkpoints,
        keys: &keys,
        trusted: trusted.as_deref(),
        witnesses: &witnesses,
        from: None,
    }));
    let read = match &store {
        Some(store) => store.export(None, &mut feed),
        None => tenants.export_admin(None, &mut feed),
    };
    match read {
        Ok(()) => {}
        // The feed stopped the read at a break.
        Err(AuditError::Write(_)) if feed.stopped => {}
        Err(AuditError::Write(e)) => return Err(CommandError::Output(e)),
        Err(AuditError::Sqlite(_) | AuditError::Database(_) | AuditError::CountTooLarge) => {
            return Err(CommandError::Tenant(TenantError::Io));
        }
    }
    // A line the catalog wrote that does not read back is the catalog's
    // fault, not the check's input.
    let report = feed
        .finish()
        .map_err(|_| CommandError::Tenant(TenantError::Io))?;
    broken(log, report, out)
}

/// Checks the export the request's files hold, and writes the report. It
/// opens no data directory and reads no key.
pub fn files(request: &Request, out: &mut dyn Write) -> Result<(), CommandError> {
    let Some(files) = &request.files else {
        unreachable!("a request with files")
    };
    let log = match &request.log {
        Log::Admin => AuditLog::Admin,
        Log::Tenant(id) => AuditLog::Tenant(TenantId::parse(id).ok_or_else(|| {
            CommandError::AuditVerify(format!("--tenant {id} is not a tenant id"))
        })?),
    };
    let checkpoints = match &files.checkpoints {
        Some(path) => each_line(path, "checkpoint lines", lines::checkpoint)?,
        None => Vec::new(),
    };
    let keys = match &files.keys {
        Some(path) => each_line(path, "checkpoint key lines", lines::key)?,
        None => Vec::new(),
    };
    let witnesses = witnesses(log, &request.witnesses)?;
    let trusted = trusted(&request.trusted)?;
    let mut feed = Feed::new(Verifier::new(Setup {
        log,
        checkpoints: &checkpoints,
        keys: &keys,
        trusted: trusted.as_deref(),
        witnesses: &witnesses,
        from: None,
    }));
    let bad = |why: String| CommandError::VerifyFile {
        path: files.log.clone(),
        what: "an audit export",
        why,
    };
    let file = std::fs::File::open(&files.log).map_err(|e| bad(e.to_string()))?;
    // The feed stops the read at a break or at a line that is no record.
    if let Err(e) = io::copy(&mut io::BufReader::new(file), &mut feed)
        && !feed.stopped
    {
        return Err(bad(e.to_string()));
    }
    let report = feed.finish().map_err(|e| bad(e.to_string()))?;
    broken(log, report, out)
}

/// Writes the report's line, and answers the break as the command's
/// error, so the command exits 1.
fn broken(log: AuditLog, report: Report, out: &mut dyn Write) -> Result<(), CommandError> {
    line(out, &report_line(log, &report))?;
    match report.broken {
        None => Ok(()),
        Some(broken) => Err(CommandError::AuditBroken(broken)),
    }
}

/// The report as `audit verify` prints it.
fn report_line(log: AuditLog, report: &Report) -> serde_json::Value {
    let log = match log {
        AuditLog::Admin => "admin".to_owned(),
        AuditLog::Tenant(id) => id.to_string(),
    };
    let warnings: Vec<_> = report
        .warnings
        .iter()
        .map(|w| match w {
            Warning::ClockBack { n } => json!({"kind": "clock-back", "n": n}),
        })
        .collect();
    json!({
        "log": log,
        "records": report.records,
        "legacy": report.legacy,
        "checkpoints": report.checkpoints,
        "verified_to": report.verified_to,
        "signed_by": report.signed_by.map(|by| json!({
            "key_id": chain::hex(&by.key_id),
            "alg": by.scheme.name(),
        })),
        "unsigned_tail": report.unsigned_tail,
        "open_counts": report.open_counts,
        "warnings": warnings,
        "break": report.broken.map(|b| json!({"kind": b.kind.as_str(), "n": b.n, "seq": b.seq})),
    })
}

/// Every line of the file at `path`, each read by `read`.
fn each_line<T>(
    path: &Path,
    what: &'static str,
    read: fn(usize, &str) -> Result<T, LineError>,
) -> Result<Vec<T>, CommandError> {
    let bad = |why: String| CommandError::VerifyFile {
        path: path.to_owned(),
        what,
        why,
    };
    let file = std::fs::File::open(path).map_err(|e| bad(e.to_string()))?;
    io::BufReader::new(file)
        .lines()
        .enumerate()
        .map(|(i, text)| {
            let text = text.map_err(|e| bad(e.to_string()))?;
            read(i + 1, &text).map_err(|e| bad(e.to_string()))
        })
        .collect()
}

/// The roots at each place the witness files name, each of `log`.
fn witnesses(log: AuditLog, paths: &[PathBuf]) -> Result<Vec<Witness>, CommandError> {
    let mut witnesses = Vec::new();
    for path in paths {
        for (i, signed) in each_line(path, "checkpoint lines", lines::checkpoint)?
            .into_iter()
            .enumerate()
        {
            if signed.payload.log != log {
                return Err(CommandError::VerifyFile {
                    path: path.clone(),
                    what: "checkpoint lines of this log",
                    why: format!("line {} is a checkpoint of another log", i + 1),
                });
            }
            witnesses.push(Witness {
                n: signed.payload.n,
                root: signed.payload.root,
            });
        }
    }
    Ok(witnesses)
}

/// The keys `--trusted-key` names; None when it names none.
fn trusted(hex: &[String]) -> Result<Option<Vec<Vec<u8>>>, CommandError> {
    if hex.is_empty() {
        return Ok(None);
    }
    hex.iter()
        .enumerate()
        .map(|(at, key)| {
            lines::unhex_bytes(key)
                .filter(|public| SignatureScheme::of_public(public).is_some())
                .ok_or_else(|| {
                    CommandError::AuditVerify(format!(
                        "--trusted-key number {} is not a public key: the lowercase hex digits \
                         of an Ed25519 or an ML-DSA key",
                        at + 1
                    ))
                })
        })
        .collect::<Result<_, _>>()
        .map(Some)
}

/// What an export writes, read line by line as it is written and checked
/// at once; it refuses more once the check broke, which stops the read.
struct Feed<'a> {
    verifier: Verifier<'a>,
    /// The start of a line whose end is not written yet.
    partial: Vec<u8>,
    /// The lines read.
    number: usize,
    /// The first line that is not a record.
    bad: Option<LineError>,
    /// Whether it refused more.
    stopped: bool,
}

impl<'a> Feed<'a> {
    fn new(verifier: Verifier<'a>) -> Self {
        Feed {
            verifier,
            partial: Vec::new(),
            number: 0,
            bad: None,
            stopped: false,
        }
    }

    /// Reads one line, without its newline.
    fn line(&mut self, text: &[u8]) -> io::Result<()> {
        self.number += 1;
        let read = std::str::from_utf8(text)
            .map_err(|_| LineError {
                line: self.number,
                what: lines::Wrong::NotAnObject,
            })
            .and_then(|text| lines::parse_line(self.number, text));
        match read {
            Ok(line) => match line.entry() {
                Some(entry) => self.verifier.entry(&entry),
                None => self.verifier.legacy(&line.record()),
            },
            Err(e) => self.bad = Some(e),
        }
        if self.bad.is_some() || self.verifier.is_broken() {
            self.stopped = true;
            return Err(io::Error::other("the check stopped"));
        }
        Ok(())
    }

    /// The report, once the last line was written; a line not ended by a
    /// newline is read too.
    fn finish(mut self) -> Result<Report, LineError> {
        if !self.stopped && !self.partial.is_empty() {
            let last = std::mem::take(&mut self.partial);
            let _ = self.line(&last);
        }
        match self.bad {
            Some(e) => Err(e),
            None => Ok(self.verifier.finish()),
        }
    }
}

impl Write for Feed<'_> {
    fn write(&mut self, mut buf: &[u8]) -> io::Result<usize> {
        if self.stopped {
            return Err(io::Error::other("the check stopped"));
        }
        let written = buf.len();
        while let Some(end) = buf.iter().position(|&b| b == b'\n') {
            let (text, rest) = buf.split_at(end);
            if self.partial.is_empty() {
                self.line(text)?;
            } else {
                let mut whole = std::mem::take(&mut self.partial);
                whole.extend_from_slice(text);
                self.line(&whole)?;
                whole.clear();
                self.partial = whole;
            }
            buf = &rest[1..];
        }
        self.partial.extend_from_slice(buf);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
