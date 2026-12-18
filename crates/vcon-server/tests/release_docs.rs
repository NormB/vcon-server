// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The site describes `main`, but the install page installs a release: the
//! `VERSION=` it pins. A reader who follows the site runs that release, so
//! every `vcon-server <command>` and every metric (`vcon_...`) the site's
//! pages name must exist in it, unless the text says which later release
//! brings it: "from 0.6.1" (or "from release 0.6.1"), with a version newer
//! than the pin, in the same paragraph, list item or table row, or for a
//! fenced block in the paragraph just before it or in the block itself.
//!
//! What the pinned release has is tests/data/release_surface.json: its
//! version, its commands (as contract/cli.json names them) and its metrics.
//! The pull request that moves the pin writes it again, from the code that
//! is released, with the command [`REGENERATE`] names.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The file that holds what the pinned release has.
const SURFACE: &str = "crates/vcon-server/tests/data/release_surface.json";

/// The one command that writes [`SURFACE`] again, for the version the
/// install page pins, from contract/cli.json and the metrics the code
/// writes. Run it in the pull request that moves the pin, which releases
/// the code it reads.
const REGENERATE: &str =
    "VCON_SERVER_WRITE_RELEASE_SURFACE=1 cargo test -p vcon-server --test release_docs";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// A version `x.y.z` as numbers, or `None` for anything else.
fn version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split('.');
    let parsed = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(parsed)
}

/// The release the install page pins: every `VERSION=` line it has.
fn pinned() -> String {
    let page = read(&root().join("website/content/docs/install.md"));
    let pins: BTreeSet<&str> = page
        .lines()
        .filter_map(|line| line.trim().strip_prefix("VERSION="))
        .collect();
    assert_eq!(
        pins.len(),
        1,
        "install.md pins one release with `VERSION=`, and pins it the same way everywhere: {pins:?}"
    );
    let pin = pins.into_iter().next().expect("one pin").to_owned();
    assert!(
        version(&pin).is_some(),
        "install.md's `VERSION={pin}` is a version x.y.z"
    );
    pin
}

/// The commands this build has, from contract/cli.json (which
/// tests/cli_contract.rs keeps equal to the binary's `--help`).
fn current_commands() -> BTreeSet<String> {
    let cli: serde_json::Value = serde_json::from_str(&read(&root().join("contract/cli.json")))
        .expect("contract/cli.json is JSON");
    cli["commands"]
        .as_object()
        .expect("contract/cli.json has `commands`")
        .keys()
        .cloned()
        .collect()
}

/// The metrics this build writes: each name src/metrics.rs gives its
/// `HELP` and `TYPE` lines, a string literal alone on its line.
fn current_metrics() -> BTreeSet<String> {
    read(&root().join("crates/vcon-server/src/metrics.rs"))
        .lines()
        .filter_map(|line| line.trim().strip_prefix("\"vcon_"))
        .filter_map(|rest| rest.strip_suffix("\","))
        .map(|name| format!("vcon_{name}"))
        .collect()
}

/// What the pinned release has.
struct Surface {
    version: String,
    commands: BTreeSet<String>,
    metrics: BTreeSet<String>,
}

fn surface() -> Surface {
    let text = read(&root().join(SURFACE));
    let json: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{SURFACE} is JSON: {e}"));
    let list = |key: &str| -> BTreeSet<String> {
        json[key]
            .as_array()
            .unwrap_or_else(|| panic!("{SURFACE} has a list `{key}`"))
            .iter()
            .map(|v| {
                v.as_str()
                    .unwrap_or_else(|| panic!("{SURFACE}: `{key}` holds strings"))
                    .to_owned()
            })
            .collect()
    };
    Surface {
        version: json["version"]
            .as_str()
            .unwrap_or_else(|| panic!("{SURFACE} has a `version`"))
            .to_owned(),
        commands: list("commands"),
        metrics: list("metrics"),
    }
}

/// One stretch of a page that a label covers: its lines, and the text a
/// label may be in.
struct Unit {
    lines: Vec<(usize, String)>,
    label: String,
}

/// Whether a line of prose starts a list item.
fn list_item(line: &str) -> bool {
    let line = line.trim_start();
    if line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ") {
        return true;
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && (line[digits..].starts_with(". ") || line[digits..].starts_with(") "))
}

/// Whether a line is an HTML comment alone, such as the docs-test runner's
/// `<!-- docs-test: only systemd -->` above a block.
fn comment(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("<!--") && line.ends_with("-->")
}

/// A page cut into units: each paragraph, list item and table row, and each
/// fenced block with the paragraph just before it (an HTML comment between
/// the two, such as a docs-test marker, does not part them).
fn units(text: &str) -> Vec<Unit> {
    fn joined(lines: &[(usize, String)]) -> String {
        lines
            .iter()
            .map(|(_, l)| l.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
    let mut units = Vec::new();
    let mut paragraph: Vec<(usize, String)> = Vec::new();
    // The paragraph just before the next line, while nothing but blank
    // lines followed it.
    let mut before = String::new();
    let mut fence: Option<(String, Vec<(usize, String)>)> = None;
    let flush =
        |paragraph: &mut Vec<(usize, String)>, units: &mut Vec<Unit>, before: &mut String| {
            if !paragraph.is_empty() {
                let text = joined(paragraph);
                *before = text.clone();
                units.push(Unit {
                    lines: std::mem::take(paragraph),
                    label: text,
                });
            }
        };
    for (n, line) in text.lines().enumerate() {
        let at = n + 1;
        let trimmed = line.trim_start();
        let marker = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m));
        if let Some((open, block)) = fence.as_mut() {
            if marker.is_some_and(|m| trimmed.starts_with(open.as_str()) && m == &open[..3]) {
                let (_, block) = fence.take().expect("a block");
                let label = format!("{before}\n{}", joined(&block));
                units.push(Unit {
                    lines: block,
                    label,
                });
                before.clear();
            } else {
                block.push((at, line.to_owned()));
            }
            continue;
        }
        if let Some(m) = marker {
            flush(&mut paragraph, &mut units, &mut before);
            let width = trimmed
                .bytes()
                .take_while(|&b| b == m.as_bytes()[0])
                .count();
            fence = Some((trimmed[..width].to_owned(), Vec::new()));
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut paragraph, &mut units, &mut before);
            continue;
        }
        if comment(line) && paragraph.is_empty() {
            continue;
        }
        before.clear();
        if trimmed.starts_with('|') {
            flush(&mut paragraph, &mut units, &mut before);
            paragraph.push((at, line.to_owned()));
            flush(&mut paragraph, &mut units, &mut before);
            continue;
        }
        if list_item(line) {
            flush(&mut paragraph, &mut units, &mut before);
            before.clear();
        }
        paragraph.push((at, line.to_owned()));
    }
    flush(&mut paragraph, &mut units, &mut before);
    units
}

/// Whether `text` says a release newer than `pin` brings what it names:
/// "from 0.6.1" or "from release 0.6.1", in any case, the words parted by
/// any white space, a line's end among it.
fn labelled(text: &str, pin: (u64, u64, u64)) -> bool {
    let lower = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    lower.match_indices("from ").any(|(at, _)| {
        let rest = &lower[at + 5..];
        let rest = rest.strip_prefix("release ").unwrap_or(rest);
        let word: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        version(word.trim_end_matches('.')).is_some_and(|v| v > pin)
    })
}

/// The commands a line runs or names: each `vcon-server` (alone or at the
/// end of a path) followed by words, as the longest command of `commands`
/// those words make.
fn commands_named(line: &str, commands: &BTreeSet<String>) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in line.match_indices("vcon-server") {
        let previous = line[..at].chars().next_back();
        if previous.is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')) {
            continue;
        }
        let rest = &line[at + "vcon-server".len()..];
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let mut words = rest
            .split_whitespace()
            .map(|w| {
                w.trim_matches(|c: char| {
                    matches!(
                        c,
                        '`' | '"' | '\'' | '(' | ')' | ',' | '.' | ':' | ';' | '*'
                    )
                })
            })
            .peekable();
        // `--config <file>` may come before the command.
        while words.peek().is_some_and(|w| w.starts_with("--config")) {
            if words.next() == Some("--config") {
                words.next();
            }
        }
        let mut path = String::from("vcon-server");
        let mut deepest = None;
        for word in words.take(3) {
            path = format!("{path} {word}");
            if commands.contains(&path) {
                deepest = Some(path.clone());
            } else {
                break;
            }
        }
        found.extend(deepest);
    }
    found
}

/// The metric names a line holds, of the ones `metrics` lists.
fn metrics_named(line: &str, metrics: &BTreeSet<String>) -> Vec<String> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| metrics.contains(*word))
        .map(str::to_owned)
        .collect()
}

/// Every page under website/content, recursively.
fn pages(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            pages(&path, found);
        } else if path.extension().is_some_and(|e| e == "md") {
            found.push(path);
        }
    }
}

#[test]
fn the_site_names_only_what_the_pinned_release_has() {
    let pin = pinned();
    let commands = current_commands();
    let metrics = current_metrics();
    assert!(
        metrics.len() >= 10,
        "src/metrics.rs names its metrics, each a string literal alone on its line: {metrics:?}"
    );
    if std::env::var_os("VCON_SERVER_WRITE_RELEASE_SURFACE").is_some() {
        let json = serde_json::json!({
            "version": pin,
            "commands": commands,
            "metrics": metrics,
        });
        let text = serde_json::to_string_pretty(&json).expect("JSON") + "\n";
        std::fs::write(root().join(SURFACE), text).expect("write the release surface");
    }
    let released = surface();
    assert_eq!(
        released.version, pin,
        "{SURFACE} describes release {}, but install.md pins {pin}; write it again for the new pin with: {REGENERATE}",
        released.version
    );
    let pin_number = version(&pin).expect("a version");
    let content = root().join("website/content");
    let mut files = Vec::new();
    pages(&content, &mut files);
    files.sort();
    assert!(
        files.len() > 60,
        "website/content holds the site's pages: {}",
        files.len()
    );
    let mut faults = Vec::new();
    for file in &files {
        let name = file
            .strip_prefix(&content)
            .expect("under content")
            .display()
            .to_string();
        for unit in units(&read(file)) {
            let label = labelled(&unit.label, pin_number);
            for (at, line) in &unit.lines {
                let newer = commands_named(line, &commands)
                    .into_iter()
                    .filter(|c| !released.commands.contains(c))
                    .chain(
                        metrics_named(line, &metrics)
                            .into_iter()
                            .filter(|m| !released.metrics.contains(m)),
                    );
                for missing in newer {
                    if !label {
                        faults.push(format!("{name}:{at}: `{missing}`"));
                    }
                }
            }
        }
    }
    assert!(
        faults.is_empty(),
        "these name a command or metric that release {pin}, which install.md installs, does not have; \
         say which release brings it (\"from <version>\", newer than {pin}) in the same paragraph, list \
         item or table row, or in the paragraph before the block:\n{}",
        faults.join("\n")
    );
}

#[test]
fn a_label_covers_its_own_unit_and_the_block_after_it() {
    let pin = (0, 6, 0);
    let page = "Stop it:\n\n```sh\nvcon-server stop\n```\n\nFrom 0.6.1, stop it:\n\n```sh\nvcon-server stop\n```\n\n| `vcon-server stop` | from 0.6.1 |\n| `vcon-server stop` | no |\n\n- from release\n  0.6.1, `vcon-server stop`\n- `vcon-server stop`\n\nFrom 0.6.0 `vcon-server stop`.\n\nFrom 0.6.1, stop it:\n\n<!-- docs-test: only systemd -->\n```sh\nvcon-server stop\n```\n";
    let labels: Vec<(usize, bool)> = units(page)
        .iter()
        .filter(|u| u.lines.iter().any(|(_, l)| l.contains("vcon-server stop")))
        .map(|u| (u.lines[0].0, labelled(&u.label, pin)))
        .collect();
    assert_eq!(
        labels,
        vec![
            (4, false),
            (10, true),
            (13, true),
            (14, false),
            (16, true),
            (18, false),
            (20, false),
            (26, true)
        ],
        "a label covers its paragraph, item or row and the block just after it (across an HTML comment), and only a version newer than the pin counts"
    );
    let commands: BTreeSet<String> = [
        "vcon-server stop",
        "vcon-server key",
        "vcon-server key create",
    ]
    .map(str::to_owned)
    .into();
    assert_eq!(
        commands_named(
            "sudo /usr/local/bin/vcon-server --config f.toml key create --tenant t; edit vcon-server.toml; vcon-server-0.6.0 stop",
            &commands
        ),
        vec!["vcon-server key create".to_owned()],
        "a command is the longest one its words make, after `--config <file>`, and a file named after the program is not it"
    );
}
