// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! No registry transaction opens a Store or reads the registry while it
//! is held. Opening a Store reads the registry, and a registry's
//! transaction holds its connection, so such a call waits on its own
//! thread and never returns: `tenant limits <id>` hung that way until the
//! Store was opened before the transaction (`Tenants::limits_and_usage`,
//! `Tenants::usage`).
//!
//! The scan reads every source file of the crate but the tests. It
//! follows each transaction held in a variable named `tx` (`let ... tx =
//! ...registry.immediate()`, `.snapshot()` or `self.begin(`) up to its
//! end (`commit(tx`, `self.end(tx`, `tx.commit(`, `drop(tx)`, or the end
//! of its function), and finds any line between that opens a Store or the
//! registry, directly or through a method whose body does, at any depth.
//! A snapshot used and dropped in one statement is not held, so it is not
//! followed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The calls that open a Store or the registry themselves.
const DIRECT: [&str; 5] = [
    "self.store(",
    ".open_store(",
    "registry.snapshot()",
    "registry.immediate()",
    "self.begin(",
];

/// The calls that end a held transaction.
const ENDS: [&str; 4] = ["commit(tx", "self.end(tx", "tx.commit(", "drop(tx)"];

/// The code of a line, without a comment that starts it.
fn code(line: &str) -> &str {
    if line.trim_start().starts_with("//") {
        ""
    } else {
        line
    }
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// The name a line declares a function of, if it does.
fn fn_name(line: &str) -> Option<&str> {
    let mut rest = line.trim_start();
    for word in ["pub(crate) ", "pub(super) ", "pub ", "async "] {
        rest = rest.strip_prefix(word).unwrap_or(rest);
    }
    let name = rest.strip_prefix("fn ")?;
    let end = name
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(name.len());
    (end > 0).then(|| &name[..end])
}

/// Each function of `lines`: its name and the range of its lines, to the
/// closing brace at its own indentation.
fn functions(lines: &[&str]) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    for (start, line) in lines.iter().enumerate() {
        let Some(name) = fn_name(line) else { continue };
        let end = (start + 1..lines.len())
            .find(|&k| lines[k].trim() == "}" && indent(lines[k]) == indent(line))
            .unwrap_or(lines.len() - 1);
        out.push((name.to_owned(), start, end));
    }
    out
}

/// Whether `line` holds a registry transaction in `tx`.
fn holds(line: &str) -> bool {
    let line = code(line).trim_start();
    let Some((left, right)) = line.split_once('=') else {
        return false;
    };
    left.starts_with("let ")
        && left
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|word| word == "tx")
        && (right.contains("registry.immediate()")
            || right.contains("registry.snapshot()")
            || right.contains("self.begin("))
}

/// The lines of `files` (name, text) that open a Store or the registry in
/// a held registry transaction, as `name:line (fn): text`.
fn findings(files: &[(String, String)]) -> Vec<String> {
    let split: Vec<(&str, Vec<&str>)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.lines().collect()))
        .collect();
    let mut bodies: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (_, lines) in &split {
        for (name, start, end) in functions(lines) {
            let body: Vec<&str> = lines[start + 1..end].iter().map(|l| code(l)).collect();
            bodies.entry(name).or_default().push(body.join("\n"));
        }
    }
    let calls = |body: &str, names: &BTreeSet<String>| {
        names.iter().any(|n| body.contains(&format!("self.{n}(")))
    };
    let mut openers: BTreeSet<String> = bodies
        .iter()
        .filter(|(_, bs)| bs.iter().any(|b| DIRECT.iter().any(|d| b.contains(d))))
        .map(|(n, _)| n.clone())
        .collect();
    loop {
        let more: Vec<String> = bodies
            .iter()
            .filter(|(n, bs)| !openers.contains(*n) && bs.iter().any(|b| calls(b, &openers)))
            .map(|(n, _)| n.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        openers.extend(more);
    }
    let mut out = Vec::new();
    for (file, lines) in &split {
        for (name, start, end) in functions(lines) {
            let body = &lines[..=end];
            for (held, line) in body.iter().enumerate().skip(start) {
                if !holds(line) {
                    continue;
                }
                for (at, line) in body.iter().enumerate().skip(held + 1) {
                    let text = code(line);
                    if ENDS.iter().any(|e| text.contains(e)) {
                        break;
                    }
                    if DIRECT.iter().any(|d| text.contains(d)) || calls(text, &openers) {
                        out.push(format!("{file}:{} ({name}): {}", at + 1, text.trim()));
                    }
                }
            }
        }
    }
    out
}

/// Every source file of the crate but its tests, as (name, text).
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read the directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "tests") {
                    walk(&path, out);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let mut paths = Vec::new();
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut paths,
    );
    paths.sort();
    paths
        .into_iter()
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            !(name.ends_with("_tests.rs") || name == "tests.rs")
        })
        .map(|p| {
            let text = std::fs::read_to_string(&p).expect("read a source file");
            (p.display().to_string(), text)
        })
        .collect()
}

fn one(text: &str) -> Vec<(String, String)> {
    vec![("a.rs".to_owned(), text.to_owned())]
}

/// `Tenants::limits_and_usage` as it was first written: the Store opened
/// inside the transaction `begin` holds.
const USAGE_FIRST_WRITTEN: &str = "\
impl Tenants {
    pub fn limits_and_usage(&self, who: Actor, id: TenantId) -> Result<(), TenantError> {
        let (mut tx, _) = self.begin(id, entry)?;
        let limits = TenantLimits::from_rows(&tx.limits(id)?).map_err(TenantError::BadLimit)?;
        let usage = self.store(id)?.usage().map_err(io)?;
        self.record(&mut tx, &entry(200))?;
        commit(tx)?;
        Ok(())
    }
}
";

/// `Tenants::usage` as it was first written.
const TENANT_USAGE_FIRST_WRITTEN: &str = "\
impl Tenants {
    pub fn usage(&self, who: Actor, tenant: TenantId) -> Result<(), TenantError> {
        let (mut tx, _) = self.begin(tenant, entry)?;
        let limits =
            TenantLimits::from_rows(&tx.limits(tenant)?).map_err(TenantError::BadLimit)?;
        let usage = self.store(tenant)?.usage().map_err(io)?;
        self.end(tx, tenant, &entry(200))?;
        Ok(())
    }
}
";

// Success.

#[test]
fn no_source_file_opens_a_store_inside_a_registry_transaction() {
    let found = findings(&sources());
    assert!(
        found.is_empty(),
        "calls that wait on their own thread: {found:#?}"
    );
}

#[test]
fn the_scan_reads_the_source_and_follows_its_transactions() {
    let files = sources();
    assert!(files.len() > 100, "the crate's source: {}", files.len());
    let held = files
        .iter()
        .flat_map(|(_, text)| text.lines())
        .filter(|line| holds(line))
        .count();
    assert!(held > 30, "the transactions it follows: {held}");
    assert!(
        files.iter().all(|(name, _)| !name.ends_with("_tests.rs")),
        "and no test file"
    );
}

#[test]
fn a_store_opened_before_the_transaction_is_not_a_finding() {
    let fixed = USAGE_FIRST_WRITTEN.replace(
        "        let (mut tx, _) = self.begin(id, entry)?;\n",
        "        let store = self.store(id);\n        let (mut tx, _) = self.begin(id, entry)?;\n",
    );
    let fixed = fixed.replace("self.store(id)?.usage()", "store?.usage()");
    assert_eq!(findings(&one(&fixed)), Vec::<String>::new(), "{fixed}");
}

#[test]
fn a_store_opened_after_the_commit_is_not_a_finding() {
    let text = "\
fn f(&self) {
    let mut tx = self.registry.immediate()?;
    tx.put(1)?;
    commit(tx)?;
    self.store(id)?.usage()?;
}
";
    assert_eq!(findings(&one(text)), Vec::<String>::new(), "after the end");
}

// Failure: the planted cases.

#[test]
fn the_operator_s_usage_read_as_first_written_is_found() {
    assert_eq!(
        findings(&one(USAGE_FIRST_WRITTEN)),
        ["a.rs:5 (limits_and_usage): let usage = self.store(id)?.usage().map_err(io)?;"],
        "the first defect"
    );
}

#[test]
fn the_tenant_admin_s_usage_read_as_first_written_is_found() {
    assert_eq!(
        findings(&one(TENANT_USAGE_FIRST_WRITTEN)),
        ["a.rs:6 (usage): let usage = self.store(tenant)?.usage().map_err(io)?;"],
        "the second defect"
    );
}

#[test]
fn a_method_that_opens_a_store_is_found_where_it_is_called() {
    let text = "\
fn outer(&self) {
    let mut tx = self.registry.immediate()?;
    self.helper(id)?;
    commit(tx)?;
}

fn helper(&self, id: TenantId) {
    self.store(id)?;
}
";
    assert_eq!(
        findings(&one(text)),
        ["a.rs:3 (outer): self.helper(id)?;"],
        "one level down"
    );
}

#[test]
fn a_second_registry_read_in_a_transaction_is_found() {
    let text = "\
fn f(&self) {
    let mut tx = self.registry.immediate()?;
    let rows = self.registry.snapshot()?.tenants()?;
    commit(tx)?;
}
";
    assert_eq!(
        findings(&one(text)).len(),
        1,
        "the snapshot waits on the held connection"
    );
}

#[test]
fn a_call_two_levels_down_is_found() {
    let text = "\
fn outer(&self) {
    let (mut tx, _) = self.begin(id, entry)?;
    self.middle()?;
    self.end(tx, id, &entry(200))?;
}

fn middle(&self) {
    self.inner()?;
}

fn inner(&self) {
    let s = self.store(id)?;
}
";
    assert_eq!(findings(&one(text)).len(), 1, "through two methods");
}

// Edges.

#[test]
fn a_temporary_snapshot_is_not_followed() {
    let text = "\
fn f(&self) {
    let rows = self.registry.snapshot()?.tenants()?;
    for row in rows {
        self.store(row.id)?;
    }
}
";
    assert_eq!(
        findings(&one(text)),
        Vec::<String>::new(),
        "dropped at the end of its statement"
    );
}

#[test]
fn a_call_in_a_comment_is_not_a_finding() {
    let text = "\
fn f(&self) {
    let mut tx = self.registry.immediate()?;
    // self.store(id) would wait here.
    commit(tx)?;
}
";
    assert_eq!(findings(&one(text)), Vec::<String>::new(), "a comment");
}

#[test]
fn end_ends_the_transaction_as_commit_does() {
    let text = "\
fn f(&self) {
    let (mut tx, _) = self.begin(id, entry)?;
    self.end(tx, id, &entry(200))?;
    self.store(id)?;
}
";
    assert_eq!(findings(&one(text)), Vec::<String>::new(), "after end");
}

#[test]
fn a_transaction_left_open_is_followed_to_the_end_of_its_function() {
    let text = "\
fn f(&self) {
    let mut tx = self.registry.snapshot()?;
    let a = tx.tenants()?;
    let b = self.store(id)?;
}

fn g(&self) {
    self.store(id)?;
}
";
    assert_eq!(
        findings(&one(text)),
        ["a.rs:4 (f): let b = self.store(id)?;"],
        "to f's closing brace, not into g"
    );
}

// The same rule at run time (lock_rank.rs): what the scan cannot follow,
// a debug build stops where it happens, before it waits.

/// The message `f` panicked with, or None if it returned.
fn panic_of(f: impl FnOnce()) -> Option<String> {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).err()?;
    Some(
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default(),
    )
}

/// The quotas self-deadlock replayed on server.sqlite: a Store opened
/// while the thread holds a registry transaction. Unchecked, it waits on
/// its own connection for good.
#[cfg(debug_assertions)]
#[test]
fn a_store_opened_inside_a_registry_transaction_panics_instead_of_waiting() {
    let f = super::tests::fixture();
    let id = f
        .tenants
        .create(crate::audit::Actor::Cli, "acme", None)
        .expect("made");
    let tx = f.tenants.registry.immediate().expect("a write begins");
    let message = panic_of(|| drop(f.tenants.store(id))).expect("the open panics");
    drop(tx);
    assert!(
        message.contains("opening a Store while it holds a registry transaction"),
        "the message names the open and the lock: {message}"
    );
    assert!(
        f.tenants.store(id).is_ok(),
        "with the transaction ended the Store opens"
    );
}

/// A second registry transaction on the thread that holds one: on
/// server.sqlite it would wait on the connection the first holds.
#[cfg(debug_assertions)]
#[test]
fn a_registry_transaction_inside_another_panics_naming_both() {
    let f = super::tests::fixture();
    let tx = f.tenants.registry.snapshot().expect("a read begins");
    let message = panic_of(|| drop(f.tenants.registry.snapshot())).expect("the second one panics");
    drop(tx);
    assert!(
        message.contains("takes a registry transaction while it holds a registry transaction"),
        "the message names both: {message}"
    );
}
