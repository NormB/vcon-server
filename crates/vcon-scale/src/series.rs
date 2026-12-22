// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The series file of a run, `<result>-series.jsonl` beside the result
//! file: one JSON object a line, written as the run goes, so a run that is
//! cut off leaves what it measured until then. Each failed request has a
//! `failure` line with the time it failed at, and each minute of a phase a
//! `minute` line with the requests that ended in it, their rate and their
//! latencies. A minute in which no request ended has its line too: that is
//! what a stall of the server looks like.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::stats;

/// The length of a minute, in seconds.
const MINUTE: u64 = 60;

/// The series file of the result file `out`.
#[must_use]
pub fn path_beside(out: &Path) -> PathBuf {
    let stem = out.file_stem().unwrap_or_default().to_string_lossy();
    out.with_file_name(format!("{stem}-series.jsonl"))
}

/// One request that ended.
#[derive(Debug, Clone, Copy)]
pub struct Ended<'a> {
    /// When, since its phase began.
    pub after: Duration,
    /// When, by the clock.
    pub at: OffsetDateTime,
    /// Its number in the phase.
    pub index: u64,
    /// How long it took, in microseconds.
    pub latency_us: u64,
    /// Why it failed, if it did.
    pub error: Option<&'a str>,
}

/// One phase's series, written to `out`.
#[derive(Debug)]
pub struct Series<W> {
    out: W,
    phase: &'static str,
    /// The minute being counted, from 0.
    minute: u64,
    latencies: Vec<u64>,
    errors: u64,
}

impl<W: Write> Series<W> {
    /// The series of `phase`, which begins now.
    pub fn new(out: W, phase: &'static str) -> Series<W> {
        Series {
            out,
            phase,
            minute: 0,
            latencies: Vec::new(),
            errors: 0,
        }
    }

    /// Adds a request that ended, and writes the line of every minute that
    /// was over by then. A request that ended in a minute already written,
    /// as two clients' may cross, is counted in the present one.
    ///
    /// # Errors
    ///
    /// The error of a line that could not be written.
    pub fn ended(&mut self, request: &Ended<'_>) -> io::Result<()> {
        self.close_until(request.after.as_secs() / MINUTE)?;
        self.latencies.push(request.latency_us);
        if let Some(why) = request.error {
            self.errors += 1;
            let line = json!({
                "event": "failure",
                "phase": self.phase,
                "at": request.at.format(&Rfc3339).unwrap_or_default(),
                "index": request.index,
                "latency_us": request.latency_us,
                "error": why,
            });
            self.line(&line)?;
        }
        Ok(())
    }

    /// Writes the last minute, which ended with the phase, `after` its
    /// begin.
    ///
    /// # Errors
    ///
    /// The error of a line that could not be written.
    pub fn finish(mut self, after: Duration) -> io::Result<()> {
        self.close_until(after.as_secs() / MINUTE)?;
        let rest = after.saturating_sub(Duration::from_secs(self.minute * MINUTE));
        if self.latencies.is_empty() && rest.is_zero() {
            return Ok(());
        }
        self.close(rest)
    }

    fn close_until(&mut self, minute: u64) -> io::Result<()> {
        while self.minute < minute {
            self.close(Duration::from_secs(MINUTE))?;
        }
        Ok(())
    }

    /// Writes the present minute, `long`, and begins the next.
    fn close(&mut self, long: Duration) -> io::Result<()> {
        let micros = u64::try_from(long.as_micros()).unwrap_or(u64::MAX);
        let ended = self.latencies.len() as u64;
        let line = json!({
            "event": "minute",
            "phase": self.phase,
            "minute": self.minute,
            "seconds": long.as_secs_f64(),
            "requests": ended,
            "errors": self.errors,
            "per_second": stats::per_second(ended, micros),
            "latency_us": stats::summarize(&mut self.latencies).map(stats::Summary::json),
        });
        self.latencies.clear();
        self.errors = 0;
        self.minute += 1;
        self.line(&line)
    }

    fn line(&mut self, line: &Value) -> io::Result<()> {
        writeln!(self.out, "{line}")?;
        self.out.flush()
    }
}
