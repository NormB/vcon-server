// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The two files the command line names, one flag each. `--config` is the
//! server configuration file, for every command but `mcp` and `tui`;
//! `--client` is the client file those two read. For one release `--config`
//! on `mcp` and `tui` still names the client file, with a warning.
//!
//! This module holds the rules: which file a command reads, the refusal for
//! a command without it, the kind a file is, decided from its keys, and the
//! refusal for a file of the wrong kind. `main.rs` applies them.

use std::path::{Path, PathBuf};

use crate::config::{REQUIRED_SERVER_KEYS, SERVER_KEYS};
use crate::mcp::stdio::CLIENT_KEYS;

/// The two kinds of file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The server configuration file: `listen`, `tls`, `data_dir`,
    /// `master_key` and the rest (website/content/docs/configuration.md).
    Server,
    /// The client file of `mcp` and `tui`: `url`, `key_file`, `ca`,
    /// `tls_profile` and `allow_classical_tls`.
    Client,
    /// The hosts file of `fleet inventory`, which its `--hosts` names: a
    /// `[[server]]` table for each server.
    Hosts,
}

/// The commands that read a client file rather than the server
/// configuration file.
const CLIENT_COMMANDS: &[&str] = &["mcp", "tui"];

/// The keys of `keys` that the top level of `text` has, in the order of
/// `keys`; `None` for text that is not TOML.
fn present(text: &str, keys: &'static [&'static str]) -> Option<Vec<&'static str>> {
    let table: toml::Table = toml::from_str(text).ok()?;
    Some(
        keys.iter()
            .copied()
            .filter(|key| table.contains_key(*key))
            .collect(),
    )
}

/// The kind of file `text` is, from its top-level keys: a server
/// configuration file when it has keys of the server configuration and none
/// of a client file, a client file the other way round. `None` for text that
/// is not TOML, has neither kind's keys, or has keys of both.
#[must_use]
pub fn kind_of(text: &str) -> Option<Kind> {
    let server = present(text, SERVER_KEYS)?;
    let client = present(text, CLIENT_KEYS)?;
    match (server.is_empty(), client.is_empty()) {
        (false, true) => Some(Kind::Server),
        (true, false) => Some(Kind::Client),
        _ => None,
    }
}

/// The refusal for a file at `path`, holding `text`, that is not of the
/// kind `wanted` but of the other: which kind it is, by the keys it has,
/// and which kind was wanted. `None` when the file is of the kind wanted
/// or of neither kind, so the parser's own error stands.
#[must_use]
pub fn wrong_kind(path: &Path, text: &str, wanted: Kind) -> Option<String> {
    let is = kind_of(text)?;
    if is == wanted {
        return None;
    }
    let path = path.display();
    Some(match is {
        Kind::Client => format!(
            "{path} is a client file (it has {}), not the server configuration file \
             --config names ({}); mcp and tui read a client file, with --client",
            present(text, CLIENT_KEYS)?.join(", "),
            REQUIRED_SERVER_KEYS.join(", "),
        ),
        Kind::Server => format!(
            "{path} is a server configuration file (it has {}), not a client file ({}); \
             the other commands read it, with --config",
            present(text, SERVER_KEYS)?.join(", "),
            CLIENT_KEYS.join(", "),
        ),
        // kind_of tells only the other two apart.
        Kind::Hosts => return None,
    })
}

/// The file a command reads, and the warning to print first, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// The file.
    pub file: PathBuf,
    /// The kind of file the command reads.
    pub kind: Kind,
    /// One line to print on standard error before the command runs.
    pub warning: Option<String>,
}

/// The file the command `path` (its words after `vcon-server`) reads, from
/// `--config` and `--client`.
///
/// # Errors
///
/// The refusal, which names the flag to add or drop, for a command without
/// its file, or `mcp` or `tui` given both flags.
pub fn choose(
    path: &[&str],
    config: Option<PathBuf>,
    client: Option<PathBuf>,
) -> Result<Chosen, String> {
    let name = path.join(" ");
    let reads_client = path.first().is_some_and(|c| CLIENT_COMMANDS.contains(c));
    match (reads_client, config, client) {
        (false, Some(file), None) => Ok(Chosen {
            file,
            kind: Kind::Server,
            warning: None,
        }),
        (false, None, None) => Err(format!(
            "`vcon-server {name}` reads the server configuration file: add --config FILE"
        )),
        (false, _, Some(_)) => Err(server_command_given_client(&name)),
        (true, None, Some(file)) => Ok(Chosen {
            file,
            kind: Kind::Client,
            warning: None,
        }),
        (true, Some(file), None) => Ok(Chosen {
            file,
            kind: Kind::Client,
            warning: Some(format!(
                "--config on {name} names the client file; use --client"
            )),
        }),
        (true, None, None) => Err(format!(
            "`vcon-server {name}` reads a client file: add --client FILE"
        )),
        (true, Some(_), Some(_)) => Err(format!(
            "`vcon-server {name}` reads only the client file (--client); drop --config, \
             which names the server configuration file"
        )),
    }
}

/// The refusal for `--client` on the command `name`, which reads the
/// server configuration file.
fn server_command_given_client(name: &str) -> String {
    format!(
        "`vcon-server {name}` reads the server configuration file: use --config FILE, not --client"
    )
}

/// The refusal for `--client` where it is not taken, from the command line
/// `args` (after the program name) and the command tree `root`: before any
/// subcommand, it says to put it after `mcp` or `tui`; after another
/// command, it names `--config`. `None` when `args` has no misplaced
/// `--client`.
#[must_use]
pub fn misplaced_client(root: &clap::Command, args: &[String]) -> Option<String> {
    let mut command = root;
    let mut path: Vec<&str> = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == "--client" || word.starts_with("--client=") {
            return match path.first() {
                None => {
                    Some("--client goes after mcp or tui: vcon-server mcp --client FILE".to_owned())
                }
                Some(first) if CLIENT_COMMANDS.contains(first) => None,
                Some(_) => Some(server_command_given_client(&path.join(" "))),
            };
        }
        if word == "--config" {
            // Its value, whatever it reads like.
            words.next();
        } else if !word.starts_with('-')
            && let Some(sub) = command.get_subcommands().find(|s| s.get_name() == word)
        {
            path.push(sub.get_name());
            command = sub;
        }
    }
    None
}

/// The refusal for `--config` given more than once in the command line
/// `args` (after the program name), before or after the subcommand: clap
/// would keep the last one and say nothing. `None` for once or not at all.
#[must_use]
pub fn repeated_config(args: &[String]) -> Option<String> {
    let mut given = 0;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == "--" {
            break;
        }
        if word == "--config" {
            // Its value, whatever it reads like.
            words.next();
            given += 1;
        } else if word.starts_with("--config=") {
            given += 1;
        }
    }
    (given > 1)
        .then(|| "--config is given twice: give the server configuration file once".to_owned())
}

#[cfg(test)]
mod tests;
