// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The two files the command line names, each with one flag of its own:
//! `--config` is always the server configuration file and is taken before
//! or after any subcommand; `--client` is the client file of `mcp` and
//! `tui`. `--config` on `mcp` and `tui` still names the client file for one
//! release, with a warning. A file of the wrong kind is refused with the
//! kind it is and the kind wanted, and a command without its file names
//! the flag to add (website/content/docs/command-line.md).

use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Output, Stdio};

#[path = "support/cli_help.rs"]
mod cli_help;

/// A server configuration file name no test creates.
const MISSING: &str = "no-such-server.toml";

/// A client file name no test creates.
const MISSING_CLIENT: &str = "no-such-client.toml";

/// The text of a client file, with the keys the client file has.
const CLIENT_FILE: &str = "url = \"https://vcon.example.com:8443/mcp\"\n\
                           key_file = \"agent.token\"\n";

/// The text of a server configuration file, with its required keys.
const SERVER_FILE: &str = "listen = \"192.0.2.10:8443\"\n\
                           data_dir = \"/var/lib/vcon-server\"\n\
                           master_key = \"/etc/vcon-server/master.key\"\n\
                           [tls]\n\
                           cert = \"/etc/vcon-server/cert.pem\"\n\
                           key = \"/etc/vcon-server/key.pem\"\n";

/// Runs the binary in `dir` with `args`, standard input closed.
fn run_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vcon-server"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .expect("the binary runs")
}

/// Runs the binary in a new empty directory.
fn run(args: &[&str]) -> Output {
    let dir = tempfile::tempdir().expect("a directory");
    run_in(dir.path(), args)
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// `words` with `--config MISSING` first, then the subcommand and its
/// required arguments.
fn before<'a>(words: &[&'a str], extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["--config", MISSING];
    args.extend_from_slice(words);
    args.extend_from_slice(extra);
    args
}

/// `words` and their required arguments, then `--config MISSING`.
fn after<'a>(words: &[&'a str], extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = words.to_vec();
    args.extend_from_slice(extra);
    args.extend_from_slice(&["--config", MISSING]);
    args
}

/// The command parsed and went on to read the server configuration file
/// `--config` named: it exits 1 because that file does not exist.
fn reads_the_server_file(args: &[&str]) {
    let out = run(args);
    let err = stderr(&out);
    assert_eq!(
        out.status.code(),
        Some(1),
        "`vcon-server {}` parses and fails only on the missing file: {err}",
        args.join(" ")
    );
    assert!(
        err.starts_with(&format!("vcon-server: configuration: {MISSING}: ")),
        "`vcon-server {}` reads the file --config names: {err}",
        args.join(" ")
    );
    assert!(
        !err.contains("warning"),
        "`vcon-server {}` warns about nothing: {err}",
        args.join(" ")
    );
}

/// The command without `--config` exits 2 and names the flag to add.
fn names_the_missing_config(words: &[&str], extra: &[&str]) {
    let mut args = words.to_vec();
    args.extend_from_slice(extra);
    let out = run(&args);
    let err = stderr(&out);
    assert_eq!(
        out.status.code(),
        Some(2),
        "`vcon-server {}` without --config does not parse: {err}",
        args.join(" ")
    );
    let wanted = format!(
        "`vcon-server {}` reads the server configuration file: add --config FILE",
        words.join(" ")
    );
    assert!(err.contains(&wanted), "the refusal says {wanted:?}: {err}");
}

/// Three tests for one command that reads the server configuration file:
/// `--config` before the subcommand, after it, and missing.
macro_rules! server_command {
    ($name:ident: [$($word:literal),+] [$($extra:literal),*]) => {
        mod $name {
            use super::*;

            const WORDS: &[&str] = &[$($word),+];
            const EXTRA: &[&str] = &[$($extra),*];

            #[test]
            fn config_before_the_subcommand_is_the_server_file() {
                reads_the_server_file(&before(WORDS, EXTRA));
            }

            #[test]
            fn config_after_the_subcommand_is_the_server_file() {
                reads_the_server_file(&after(WORDS, EXTRA));
            }

            #[test]
            fn without_config_the_refusal_names_the_flag() {
                names_the_missing_config(WORDS, EXTRA);
            }
        }
    };
}

/// Every command that reads the server configuration file, with the
/// arguments it requires besides `--config`.
const SERVER_COMMANDS: &[&[&str]] = &[
    &["serve"],
    &["stop"],
    &["migrate"],
    &["convert"],
    &["check"],
    &["recheck"],
    &["backup"],
    &["backup", "seal"],
    &["tenant", "create"],
    &["tenant", "list"],
    &["tenant", "set-retention"],
    &["tenant", "set-metadata"],
    &["tenant", "limits"],
    &["tenant", "recount"],
    &["tenant", "set-role-cap"],
    &["tenant", "role-cap"],
    &["tenant", "remove"],
    &["key", "create"],
    &["key", "list"],
    &["key", "revoke"],
    &["user", "add"],
    &["user", "list"],
    &["user", "deactivate"],
    &["membership", "grant"],
    &["membership", "revoke"],
    &["audit", "export"],
    &["audit", "verify"],
    &["audit", "erasures-missing"],
    &["rekey", "tenant"],
    &["rekey", "master"],
    &["export", "parquet"],
    &["storage", "move-objects"],
    &["catalog", "move"],
];

server_command!(serve: ["serve"] []);
server_command!(stop: ["stop"] []);
server_command!(migrate: ["migrate"] []);
server_command!(convert: ["convert"] ["old.vcon"]);
server_command!(check: ["check"] []);
server_command!(recheck: ["recheck"] []);
server_command!(backup: ["backup"] ["backup-dir"]);
server_command!(backup_seal: ["backup", "seal"] ["to", "file"]);
server_command!(tenant_create: ["tenant", "create"] ["acme"]);
server_command!(tenant_list: ["tenant", "list"] []);
server_command!(tenant_set_retention: ["tenant", "set-retention"] ["t1", "7y"]);
server_command!(tenant_set_metadata: ["tenant", "set-metadata"] ["t1", "none"]);
server_command!(tenant_limits: ["tenant", "limits"] ["t1"]);
server_command!(tenant_recount: ["tenant", "recount"] ["t1"]);
server_command!(tenant_set_role_cap: ["tenant", "set-role-cap"] ["t1", "--all"]);
server_command!(tenant_role_cap: ["tenant", "role-cap"] ["t1"]);
server_command!(tenant_remove: ["tenant", "remove"] ["t1"]);
server_command!(key_create: ["key", "create"] ["--operator", "--label", "ops"]);
server_command!(key_list: ["key", "list"] []);
server_command!(key_revoke: ["key", "revoke"] ["k1"]);
server_command!(user_add: ["user", "add"] ["ops-user"]);
server_command!(user_list: ["user", "list"] []);
server_command!(user_deactivate: ["user", "deactivate"] ["u1"]);
server_command!(membership_grant: ["membership", "grant"] ["u1", "--operator"]);
server_command!(membership_revoke: ["membership", "revoke"] ["u1", "--operator"]);
server_command!(audit_export: ["audit", "export"] ["--admin"]);
server_command!(audit_verify: ["audit", "verify"] ["--admin"]);
server_command!(audit_erasures_missing: ["audit", "erasures-missing"] ["--tenant", "t1", "--log", "log.jsonl"]);
server_command!(rekey_tenant: ["rekey", "tenant"] ["t1"]);
server_command!(rekey_master: ["rekey", "master"] ["--new-master", "new.key"]);
server_command!(export_parquet: ["export", "parquet"] ["--tenant", "t1", "--to", "out"]);
server_command!(storage_move_objects: ["storage", "move-objects"] []);
server_command!(catalog_move: ["catalog", "move"] ["--to", "postgres", "--dry-run"]);

/// The list above, and so the macro calls beside it, holds every command
/// of the binary but the two that read a client file, `fleet inventory`,
/// which reads a hosts file, and those of [`NO_FILE`].
#[test]
fn every_command_that_reads_the_server_file_is_tested() {
    let mut cache = HashMap::new();
    let mut leaves: Vec<Vec<String>> = cli_help::leaves(Vec::new(), &mut cache)
        .into_iter()
        .filter(|leaf| leaf != &["mcp"] && leaf != &["tui"] && leaf != &["fleet", "inventory"])
        .filter(|leaf| NO_FILE.iter().all(|(words, _)| leaf != words))
        .collect();
    leaves.sort();
    let mut tested: Vec<Vec<String>> = SERVER_COMMANDS
        .iter()
        .map(|words| words.iter().map(|w| (*w).to_owned()).collect())
        .collect();
    tested.sort();
    assert_eq!(
        tested, leaves,
        "each command but mcp and tui has a server_command! test"
    );
}

/// The commands that read no configuration, with the arguments each needs:
/// `cert create`, `jwk`, and those a custodian runs on a machine that has
/// none.
const NO_FILE: &[(&[&str], &[&str])] = &[
    (
        &["cert", "create"],
        &["--name", "a.example.com", "--dir", "d"],
    ),
    (&["jwk"], &["key.pem"]),
    (&["backup", "keygen"], &["--out", "a.key"]),
    (&["backup", "verify"], &["b", "--signer", "s"]),
    (&["restore"], &["b", "to", "--key", "k", "--signer", "s"]),
];

#[test]
fn a_command_that_reads_no_configuration_refuses_config() {
    for (words, arguments) in NO_FILE {
        for args in [
            [words, *arguments, &["--config", "c.toml"]].concat(),
            [&["--config", "c.toml"], *words, *arguments].concat(),
        ] {
            let out = run(&args);
            assert_eq!(out.status.code(), Some(2), "{args:?} does not parse");
            assert!(
                stderr(&out).contains("reads no configuration: drop --config"),
                "{args:?} says why: {}",
                stderr(&out)
            );
        }
    }
}

/// The warning `--config` on `command` prints, as one line.
fn alias_warning(command: &str) -> String {
    format!("vcon-server: warning: --config on {command} names the client file; use --client\n")
}

/// The command read the client file at `path` and failed only because it
/// does not exist.
fn reads_the_client_file(out: &Output, path: &str) {
    let err = stderr(out);
    assert_eq!(
        out.status.code(),
        Some(1),
        "the command parses and fails only on the missing client file: {err}"
    );
    assert!(
        err.contains(&format!("vcon-server: client file: {path}: ")),
        "the command reads the client file at {path}: {err}"
    );
}

#[test]
fn mcp_reads_the_client_file_client_names() {
    let out = run(&["mcp", "--client", MISSING_CLIENT]);
    reads_the_client_file(&out, MISSING_CLIENT);
    assert!(
        !stderr(&out).contains("warning"),
        "no warning: {}",
        stderr(&out)
    );
}

#[test]
fn tui_reads_the_client_file_client_names() {
    let out = run(&["tui", "--client", MISSING_CLIENT]);
    reads_the_client_file(&out, MISSING_CLIENT);
    assert!(
        !stderr(&out).contains("warning"),
        "no warning: {}",
        stderr(&out)
    );
}

#[test]
fn client_with_an_equals_sign_is_read() {
    let arg = format!("--client={MISSING_CLIENT}");
    reads_the_client_file(&run(&["mcp", &arg]), MISSING_CLIENT);
}

#[test]
fn config_after_mcp_still_names_the_client_file_and_warns_once() {
    let out = run(&["mcp", "--config", MISSING_CLIENT]);
    reads_the_client_file(&out, MISSING_CLIENT);
    let err = stderr(&out);
    assert_eq!(err.matches("warning").count(), 1, "one warning line: {err}");
    assert!(
        err.starts_with(&alias_warning("mcp")),
        "the warning comes first, as one line: {err}"
    );
}

#[test]
fn config_before_mcp_still_names_the_client_file_and_warns_once() {
    let out = run(&["--config", MISSING_CLIENT, "mcp"]);
    reads_the_client_file(&out, MISSING_CLIENT);
    assert!(
        stderr(&out).starts_with(&alias_warning("mcp")),
        "the warning comes first: {}",
        stderr(&out)
    );
}

#[test]
fn config_after_tui_still_names_the_client_file_and_warns_once() {
    let out = run(&["tui", "--config", MISSING_CLIENT]);
    reads_the_client_file(&out, MISSING_CLIENT);
    let err = stderr(&out);
    assert_eq!(err.matches("warning").count(), 1, "one warning line: {err}");
    assert!(
        err.starts_with(&alias_warning("tui")),
        "the warning names tui: {err}"
    );
}

#[test]
fn config_before_tui_still_names_the_client_file_and_warns_once() {
    let out = run(&["--config", MISSING_CLIENT, "tui"]);
    reads_the_client_file(&out, MISSING_CLIENT);
    assert!(
        stderr(&out).starts_with(&alias_warning("tui")),
        "the warning names tui: {}",
        stderr(&out)
    );
}

/// `command` given neither `--client` nor `--config` exits 2 and names
/// `--client`.
fn names_the_missing_client(command: &str) {
    let out = run(&[command]);
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(2), "it does not parse: {err}");
    let wanted = format!("`vcon-server {command}` reads a client file: add --client FILE");
    assert!(err.contains(&wanted), "the refusal says {wanted:?}: {err}");
}

#[test]
fn mcp_without_a_client_file_names_client() {
    names_the_missing_client("mcp");
}

#[test]
fn tui_without_a_client_file_names_client() {
    names_the_missing_client("tui");
}

/// `args` exit 2 with a refusal that contains `wanted`.
fn refused_with(args: &[&str], wanted: &str) {
    let out = run(args);
    let err = stderr(&out);
    assert_eq!(
        out.status.code(),
        Some(2),
        "`vcon-server {}` does not parse: {err}",
        args.join(" ")
    );
    assert!(err.contains(wanted), "the refusal says {wanted:?}: {err}");
}

#[test]
fn audit_verify_of_an_export_reads_no_configuration() {
    let out = run(&["audit", "verify", "--admin", "--log", "missing.jsonl"]);
    let err = stderr(&out);
    assert_eq!(
        out.status.code(),
        Some(1),
        "it runs, and fails on the file: {err}"
    );
    assert!(
        err.starts_with("vcon-server: missing.jsonl is not an audit export: "),
        "it read the export and no configuration: {err}"
    );
}

#[test]
fn audit_verify_of_an_export_refuses_config() {
    for args in [
        &[
            "audit", "verify", "--admin", "--log", "a.jsonl", "--config", MISSING,
        ][..],
        &[
            "--config", MISSING, "audit", "verify", "--admin", "--log", "a.jsonl",
        ][..],
    ] {
        refused_with(
            args,
            "`vcon-server audit verify --log` reads only the files it names: drop --config",
        );
    }
}

#[test]
fn mcp_given_both_files_refuses_config() {
    refused_with(
        &["mcp", "--client", MISSING_CLIENT, "--config", MISSING],
        "`vcon-server mcp` reads only the client file (--client); drop --config",
    );
}

#[test]
fn tui_given_both_files_with_config_first_refuses_config() {
    refused_with(
        &["--config", MISSING, "tui", "--client", MISSING_CLIENT],
        "`vcon-server tui` reads only the client file (--client); drop --config",
    );
}

#[test]
fn client_before_mcp_says_where_it_goes() {
    refused_with(
        &["--client", MISSING_CLIENT, "mcp"],
        "--client goes after mcp or tui: vcon-server mcp --client FILE",
    );
}

#[test]
fn client_on_a_server_command_names_config() {
    refused_with(
        &["tenant", "list", "--client", MISSING_CLIENT],
        "`vcon-server tenant list` reads the server configuration file: use --config FILE, not --client",
    );
}

#[test]
fn config_twice_is_refused() {
    refused_with(
        &["--config", MISSING, "check", "--config", "other.toml"],
        "--config is given twice: give the server configuration file once",
    );
}

#[test]
fn config_twice_after_the_subcommand_is_refused() {
    refused_with(
        &["tenant", "list", "--config=a.toml", "--config", "b.toml"],
        "--config is given twice: give the server configuration file once",
    );
}

#[test]
fn config_with_an_equals_sign_before_the_subcommand_is_read() {
    let arg = format!("--config={MISSING}");
    reads_the_server_file(&[arg.as_str(), "check"]);
}

/// A directory holding a client file and a server configuration file.
fn files() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::write(dir.path().join("client.toml"), CLIENT_FILE).expect("written");
    std::fs::write(dir.path().join("server.toml"), SERVER_FILE).expect("written");
    dir
}

/// `args`, run beside the two files, exit 1 with `wanted` on standard
/// error.
fn refused_as_wrong_kind(args: &[&str], wanted: &[&str]) {
    let dir = files();
    let out = run_in(dir.path(), args);
    let err = stderr(&out);
    assert_eq!(
        out.status.code(),
        Some(1),
        "`vcon-server {}` is refused: {err}",
        args.join(" ")
    );
    for w in wanted {
        assert!(err.contains(w), "the refusal says {w:?}: {err}");
    }
}

/// What the refusal of a client file given to `--config` says.
const CLIENT_GIVEN_TO_CONFIG: &[&str] = &[
    "vcon-server: configuration: client.toml is a client file (it has url, key_file)",
    "not the server configuration file --config names (listen, tls, data_dir, master_key)",
    "mcp and tui read a client file, with --client",
];

/// What the refusal of a server configuration file given as a client file
/// says.
const SERVER_GIVEN_AS_CLIENT: &[&str] = &[
    "vcon-server: client file: server.toml is a server configuration file (it has listen, tls, data_dir, master_key)",
    "not a client file (url, key_file, ca, tls_profile, allow_classical_tls)",
    "the other commands read it, with --config",
];

#[test]
fn a_client_file_given_to_config_on_check_names_both_kinds() {
    refused_as_wrong_kind(
        &["check", "--config", "client.toml"],
        CLIENT_GIVEN_TO_CONFIG,
    );
}

#[test]
fn a_client_file_given_to_config_on_serve_names_both_kinds() {
    refused_as_wrong_kind(
        &["--config", "client.toml", "serve"],
        CLIENT_GIVEN_TO_CONFIG,
    );
}

#[test]
fn a_client_file_given_to_config_on_tenant_list_names_both_kinds() {
    refused_as_wrong_kind(
        &["tenant", "list", "--config", "client.toml"],
        CLIENT_GIVEN_TO_CONFIG,
    );
}

#[test]
fn a_client_file_given_to_config_on_migrate_names_both_kinds() {
    refused_as_wrong_kind(
        &["migrate", "--config", "client.toml"],
        CLIENT_GIVEN_TO_CONFIG,
    );
}

#[test]
fn a_server_file_given_to_client_on_mcp_names_both_kinds() {
    refused_as_wrong_kind(&["mcp", "--client", "server.toml"], SERVER_GIVEN_AS_CLIENT);
}

#[test]
fn a_server_file_given_to_client_on_tui_names_both_kinds() {
    refused_as_wrong_kind(&["tui", "--client", "server.toml"], SERVER_GIVEN_AS_CLIENT);
}

#[test]
fn a_server_file_given_to_config_before_mcp_names_both_kinds_after_the_warning() {
    refused_as_wrong_kind(&["--config", "server.toml", "mcp"], SERVER_GIVEN_AS_CLIENT);
}

#[test]
fn a_file_with_keys_of_both_kinds_gets_the_parser_error() {
    let dir = tempfile::tempdir().expect("a directory");
    let both = format!("{CLIENT_FILE}listen = \"192.0.2.10:8443\"\n");
    std::fs::write(dir.path().join("both.toml"), both).expect("written");
    let out = run_in(dir.path(), &["check", "--config", "both.toml"]);
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(1), "refused: {err}");
    assert!(
        !err.contains("is a client file") && !err.contains("is a server configuration file"),
        "a file of neither kind is not named as one: {err}"
    );
    assert!(
        err.contains("unknown field"),
        "the parser's own error: {err}"
    );
}

/// The help `args` print, exit 0.
fn help_text(args: &[&str]) -> String {
    let out = run(args);
    assert_eq!(
        out.status.code(),
        Some(0),
        "`vcon-server {}` prints help: {}",
        args.join(" "),
        stderr(&out)
    );
    String::from_utf8(out.stdout).expect("text")
}

#[test]
fn config_before_help_prints_the_help() {
    let text = help_text(&["--config", "vcon-server.toml", "--help"]);
    assert!(text.contains("Usage: vcon-server"), "the top help: {text}");
}

#[test]
fn config_before_a_subcommands_help_prints_its_help() {
    let text = help_text(&["--config", "vcon-server.toml", "tenant", "list", "--help"]);
    assert!(
        text.contains("Usage: vcon-server tenant list"),
        "tenant list's help: {text}"
    );
}

#[test]
fn help_before_config_prints_the_subcommands_help() {
    let text = help_text(&["check", "--help", "--config", "vcon-server.toml"]);
    assert!(
        text.contains("Usage: vcon-server check"),
        "check's help: {text}"
    );
}

#[test]
fn config_before_version_prints_the_version() {
    let out = run(&["--config", "vcon-server.toml", "--version"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(
        String::from_utf8_lossy(&out.stdout).starts_with("vcon-server "),
        "the version line"
    );
}

#[test]
fn each_server_command_help_says_config_is_the_server_file() {
    for words in SERVER_COMMANDS {
        let mut args = words.to_vec();
        args.push("--help");
        let text = help_text(&args);
        assert!(
            text.contains("--config <FILE>") && text.contains("The server configuration file"),
            "`vcon-server {}` --help states the file --config names: {text}",
            words.join(" ")
        );
    }
}

#[test]
fn mcp_and_tui_help_say_client_is_the_client_file() {
    for command in ["mcp", "tui"] {
        let text = help_text(&[command, "--help"]);
        assert!(
            text.contains("--client <FILE>")
                && text.contains("The client file: the server's URL, the key file and the CA"),
            "`vcon-server {command} --help` states the file --client names: {text}"
        );
    }
}

#[test]
fn the_top_help_says_which_commands_read_which_file() {
    let text = help_text(&["--help"]);
    assert!(
        text.contains("--config <FILE>") && text.contains("mcp and tui read a client file"),
        "the top help states both files: {text}"
    );
}
