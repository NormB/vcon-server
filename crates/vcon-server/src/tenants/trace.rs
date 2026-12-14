// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A recorder of the audit chain's observable steps, for tests only.
//!
//! `tenants.rs` declares this module under `#[cfg(test)]`, so a normal
//! build holds no recorder and no call to it: every call in production
//! code sits under `#[cfg(test)]` too (held by
//! `trace_tests::production_code_reaches_the_recorder_only_under_cfg_test`),
//! and a call without it would not compile. In a test build an event made
//! while no test records is dropped at the cost of one thread-local read.
//!
//! A test wrapped in [`traced`] records, on its own thread, the steps the
//! TLA+ model of docs/formal/AuditChain.tla can observe, and writes them to
//! docs/formal/traces/<test>.jsonl (`AUDIT_TLA_TRACES=1`) or compares them
//! with that file. `python3 -I docs/formal/check.py` then asks TLC whether
//! each trace is a behaviour of the model (docs/formal/README.md, "Trace
//! check").

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::audit::server::Standing;
use crate::ids::TenantId;

/// One step the model can observe. Tenants are named in a trace `t1`,
/// `t2` and so on, in the order of their names, the order
/// `Tenants::ids()` lists them in and the model's ticks go through them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    /// The start's check passed: the tenants it refused, and those it
    /// could not read.
    Start {
        refused: Vec<TenantId>,
        unchecked: Vec<TenantId>,
    },
    /// The start's anchor check refused the start.
    StartRefused(Standing),
    /// A record appended to a tenant's log.
    Append(TenantId),
    /// A record appended to the admin log.
    Admin,
    /// A tenant log's checkpoint, committed.
    Cp(TenantId),
    /// The admin log's checkpoint, committed.
    AdminCp,
    /// The server checkpoint numbered n, committed.
    ServerCp(u64),
    /// A whole line appended to the anchor file and synced.
    Anchor,
    /// The process stopped.
    Stop,
    /// A tenant catalog put back from the copy [`copied`] noted last.
    RestoreTenant(TenantId),
    /// server.sqlite put back to a copy holding `scps` server checkpoints.
    RestoreServer { scps: u64 },
}

impl Event {
    /// The start of the standing check's answer `named`: a tenant behind
    /// or different is refused, one it could not read is unchecked, and a
    /// whole one is neither.
    pub(crate) fn start_of(named: &[(TenantId, Standing)]) -> Event {
        let with = |wanted: &dyn Fn(Standing) -> bool| -> Vec<TenantId> {
            named
                .iter()
                .filter(|(_, standing)| wanted(*standing))
                .map(|(id, _)| *id)
                .collect()
        };
        Event::Start {
            refused: with(&|s| matches!(s, Standing::Behind | Standing::Differs)),
            unchecked: with(&|s| s == Standing::Unchecked),
        }
    }
}

/// Records `event` when `when` holds and this thread records.
pub(crate) fn emit_when(when: bool, event: Event) {
    if when {
        emit(event);
    }
}

/// How many appends and checkpoints a tenant's catalog holds, in the
/// model's units.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Counts {
    log: u64,
    cps: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Recorded {
    Event(Event),
    Restore(TenantId, Counts),
}

#[derive(Debug, Default)]
struct Recorder {
    events: Vec<Recorded>,
    names: Vec<(String, TenantId)>,
    counts: HashMap<TenantId, Counts>,
    copies: HashMap<TenantId, Counts>,
}

thread_local! {
    static RECORDER: RefCell<Option<Recorder>> = const { RefCell::new(None) };
}

/// Runs `f` on this thread's recording, if one is on.
fn with<R>(f: impl FnOnce(&mut Recorder) -> R) -> Option<R> {
    RECORDER.with(|recorder| recorder.borrow_mut().as_mut().map(f))
}

/// Records `event` when this thread records; does nothing otherwise.
pub(crate) fn emit(event: Event) {
    with(|rec| {
        match &event {
            Event::Append(id) => rec.counts.entry(*id).or_default().log += 1,
            Event::Cp(id) => rec.counts.entry(*id).or_default().cps += 1,
            Event::RestoreTenant(id) => {
                let copy = rec.copies.get(id).copied().unwrap_or_else(|| {
                    panic!("tenant {id} restored with no copy taken (trace::copied)")
                });
                rec.counts.insert(*id, copy);
                rec.events.push(Recorded::Restore(*id, copy));
                return;
            }
            _ => {}
        }
        rec.events.push(Recorded::Event(event));
    });
}

/// Tells the recording tenant `id`'s name, which decides its trace name.
pub(crate) fn tenant(id: TenantId, name: &str) {
    with(|rec| {
        for (known, known_id) in &rec.names {
            if *known_id == id {
                assert!(
                    known == name,
                    "two names for one tenant: {known:?} and {name:?}"
                );
                return;
            }
            assert!(
                known != name,
                "one name for two tenants: {name:?} ({known_id} and {id})"
            );
        }
        rec.names.push((name.to_string(), id));
    });
}

/// Notes that tenant `id`'s catalog was copied now; the next
/// [`Event::RestoreTenant`] of it puts this copy back.
pub(crate) fn copied(id: TenantId) {
    with(|rec| {
        let now = rec.counts.get(&id).copied().unwrap_or_default();
        rec.copies.insert(id, now);
    });
}

/// Starts this thread's recording with the start the test runs in.
pub(crate) fn start() {
    RECORDER.with(|recorder| {
        let mut recorder = recorder.borrow_mut();
        assert!(recorder.is_none(), "already recording on this thread");
        *recorder = Some(Recorder {
            events: vec![Recorded::Event(Event::Start {
                refused: Vec::new(),
                unchecked: Vec::new(),
            })],
            ..Recorder::default()
        });
    });
}

/// Ends this thread's recording and answers its lines.
pub(crate) fn finish() -> Vec<String> {
    let rec = RECORDER
        .with(|recorder| recorder.borrow_mut().take())
        .expect("not recording on this thread");
    rec.render()
}

/// Whether this thread records.
pub(crate) fn recording() -> bool {
    RECORDER.with(|recorder| recorder.borrow().is_some())
}

/// The trace names of the tenants the recording knows, in order.
pub(crate) fn names() -> Vec<String> {
    with(|rec| (1..=rec.names.len()).map(|i| format!("t{i}")).collect()).unwrap_or_default()
}

impl Recorder {
    /// Each known tenant's trace name: `t1` for the first by name.
    fn trace_names(&self) -> HashMap<TenantId, String> {
        let mut by_name: Vec<&(String, TenantId)> = self.names.iter().collect();
        by_name.sort_by(|a, b| a.0.cmp(&b.0));
        by_name
            .into_iter()
            .enumerate()
            .map(|(i, (_, id))| (*id, format!("t{}", i + 1)))
            .collect()
    }

    fn render(&self) -> Vec<String> {
        let names = self.trace_names();
        let name = |id: &TenantId| -> String {
            names.get(id).cloned().unwrap_or_else(|| {
                panic!("a tenant the trace was not told the name of: {id} (trace::tenant)")
            })
        };
        let list = |ids: &[TenantId]| -> String {
            let mut named: Vec<String> = ids.iter().map(name).collect();
            named.sort_by_key(|n| n[1..].parse::<usize>().unwrap_or(usize::MAX));
            let quoted: Vec<String> = named.iter().map(|n| format!("\"{n}\"")).collect();
            format!("[{}]", quoted.join(", "))
        };
        self.events
            .iter()
            .map(|recorded| match recorded {
                Recorded::Restore(id, c) => format!(
                    r#"{{"e": "restore_tenant", "t": "{}", "log": {}, "cps": {}}}"#,
                    name(id),
                    c.log,
                    c.cps
                ),
                Recorded::Event(event) => match event {
                    Event::Start { refused, unchecked } => format!(
                        r#"{{"e": "start", "refused": {}, "unchecked": {}}}"#,
                        list(refused),
                        list(unchecked)
                    ),
                    Event::StartRefused(standing) => format!(
                        r#"{{"e": "start_refused", "result": "{}"}}"#,
                        standing.as_str()
                    ),
                    Event::Append(id) => format!(r#"{{"e": "append", "t": "{}"}}"#, name(id)),
                    Event::Admin => r#"{"e": "admin"}"#.to_string(),
                    Event::Cp(id) => format!(r#"{{"e": "cp", "t": "{}"}}"#, name(id)),
                    Event::AdminCp => r#"{"e": "admin_cp"}"#.to_string(),
                    Event::ServerCp(n) => format!(r#"{{"e": "server_cp", "n": {n}}}"#),
                    Event::Anchor => r#"{"e": "anchor"}"#.to_string(),
                    Event::Stop => r#"{"e": "stop"}"#.to_string(),
                    Event::RestoreTenant(_) => unreachable!("kept as Recorded::Restore"),
                    Event::RestoreServer { scps } => {
                        format!(r#"{{"e": "restore_server", "scps": {scps}}}"#)
                    }
                },
            })
            .collect()
    }
}

/// docs/formal/traces, where the model's check reads the traces.
pub(crate) fn traces_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/formal/traces")
}

/// Writes `lines` to `<dir>/<name>.jsonl` when `write`, or compares them
/// with that file; the error says what differs and what to run.
pub(crate) fn settle(dir: &Path, name: &str, lines: &[String], write: bool) -> Result<(), String> {
    let good = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if !good {
        return Err(format!(
            "a trace name holds only a-z, 0-9, _ and -, and is not empty: {name:?}"
        ));
    }
    if name.starts_with("wrong-") {
        return Err(format!(
            "a trace name starting wrong- is kept for a hand-written trace the model must refuse: {name:?}"
        ));
    }
    let path = dir.join(format!("{name}.jsonl"));
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let again = "write it again with AUDIT_TLA_TRACES=1 and the same cargo test, \
                 then check it with python3 -I docs/formal/check.py --tools <dir>";
    if write {
        return std::fs::write(&path, &text).map_err(|e| format!("{}: {e}", path.display()));
    }
    let held = match std::fs::read_to_string(&path) {
        Ok(held) => held,
        Err(e) => {
            return Err(format!("no trace at {}: {e}; {again}", path.display()));
        }
    };
    if held == text {
        return Ok(());
    }
    let old: Vec<&str> = held.lines().collect();
    for i in 0..old.len().max(lines.len()) {
        let was = old.get(i).copied();
        let now = lines.get(i).map(String::as_str);
        if was != now {
            return Err(format!(
                "line {} of {} differs: the file holds {}, the test made {}; {again}",
                i + 1,
                path.display(),
                was.map_or("nothing".to_string(), |l| format!("{l:?}")),
                now.map_or("nothing".to_string(), |l| format!("{l:?}")),
            ));
        }
    }
    Err(format!(
        "{} differs only in its line ends: each line, the last too, ends with a newline; {again}",
        path.display()
    ))
}

/// Clears this thread's recording when a traced body panics.
struct Clear;

impl Drop for Clear {
    fn drop(&mut self) {
        RECORDER.with(|recorder| {
            if let Ok(mut recorder) = recorder.try_borrow_mut() {
                recorder.take();
            }
        });
    }
}

/// Runs a test's `body` while recording, then writes or compares its
/// trace, docs/formal/traces/<name>.jsonl: written when
/// `AUDIT_TLA_TRACES=1`, compared otherwise.
pub(crate) fn traced(name: &str, body: impl FnOnce()) {
    let write = std::env::var_os("AUDIT_TLA_TRACES").is_some_and(|v| v == "1");
    traced_in(&traces_dir(), name, write, body);
}

/// [`traced`] with the directory and the choice to write given.
pub(crate) fn traced_in(dir: &Path, name: &str, write: bool, body: impl FnOnce()) {
    start();
    let clear = Clear;
    body();
    let lines = finish();
    drop(clear);
    settle(dir, name, &lines, write).unwrap_or_else(|e| panic!("{e}"));
}

/// Each `path:line` under `src` that names the recorder (`trace::`) in a
/// file a normal build compiles, without `#[cfg(test)]` on the line
/// before. Files only tests compile (`*_tests.rs`, `tests.rs`, anything
/// under a `tests` directory) and the recorder itself are not read.
pub(crate) fn uses_outside_cfg_test(src: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut dirs = vec![src.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for path in entries {
            let file = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if path.is_dir() {
                if file != "tests" {
                    dirs.push(path);
                }
                continue;
            }
            let test_only = file.ends_with("_tests.rs") || file == "tests.rs" || file == "trace.rs";
            if !file.ends_with(".rs") || test_only {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let mut before = "";
            for (i, line) in text.lines().enumerate() {
                let trimmed = line.trim();
                if names_recorder(trimmed) && !trimmed.starts_with("//") && before != "#[cfg(test)]"
                {
                    found.push(format!("{}:{}", path.display(), i + 1));
                }
                if !trimmed.is_empty() {
                    before = trimmed;
                }
            }
        }
    }
    found
}

/// Whether `line` names the recorder: `trace::` not inside a longer word
/// (`backtrace::` is not it).
fn names_recorder(line: &str) -> bool {
    line.match_indices("trace::").any(|(at, _)| {
        line[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
    })
}
