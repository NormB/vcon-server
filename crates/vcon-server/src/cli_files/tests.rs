// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
use std::path::{Path, PathBuf};

use super::{Chosen, Kind, choose, kind_of, misplaced_client, repeated_config, wrong_kind};

const CLIENT: &str = "url = \"https://vcon.example.com:8443/mcp\"\nkey_file = \"agent.token\"\n";

const SERVER: &str = "listen = \"192.0.2.10:8443\"\n\
                      data_dir = \"/var/lib/vcon-server\"\n\
                      master_key = \"/etc/vcon-server/master.key\"\n\
                      [tls]\n\
                      cert = \"cert.pem\"\n\
                      key = \"key.pem\"\n";

// kind_of: success

#[test]
fn a_client_file_is_a_client_file() {
    assert_eq!(kind_of(CLIENT), Some(Kind::Client), "url and key_file");
}

#[test]
fn a_file_with_only_ca_is_a_client_file() {
    assert_eq!(
        kind_of("ca = \"ca.pem\"\n"),
        Some(Kind::Client),
        "ca is a client file's key and no server key"
    );
}

#[test]
fn a_server_file_is_a_server_file() {
    assert_eq!(
        kind_of(SERVER),
        Some(Kind::Server),
        "listen, tls and the rest"
    );
}

#[test]
fn a_file_with_only_a_server_table_is_a_server_file() {
    assert_eq!(
        kind_of("[storage]\nobjects = \"s3\"\n"),
        Some(Kind::Server),
        "a table only the server configuration has"
    );
}

#[test]
fn a_file_with_only_the_tls_table_is_a_server_file() {
    assert_eq!(
        kind_of("[tls]\ncert = \"c.pem\"\n"),
        Some(Kind::Server),
        "tls is a server key"
    );
}

#[test]
fn a_client_file_with_a_misspelt_key_is_still_a_client_file() {
    let text = format!("{CLIENT}cafile = \"ca.pem\"\n");
    assert_eq!(
        kind_of(&text),
        Some(Kind::Client),
        "a key of neither kind does not change the kind"
    );
}

// kind_of: edge

#[test]
fn an_empty_file_is_of_neither_kind() {
    assert_eq!(kind_of(""), None, "no keys");
}

#[test]
fn text_that_is_not_toml_is_of_neither_kind() {
    assert_eq!(kind_of("url = \n[[["), None, "the parser's error stands");
}

#[test]
fn a_file_with_keys_of_both_kinds_is_of_neither_kind() {
    let text = format!("{CLIENT}listen = \"192.0.2.10:8443\"\n");
    assert_eq!(kind_of(&text), None, "both kinds' keys");
}

#[test]
fn a_file_of_another_program_is_of_neither_kind() {
    assert_eq!(
        kind_of("[capture]\ninterface = \"any\"\n"),
        None,
        "no key of either kind"
    );
}

#[test]
fn a_client_key_inside_a_table_does_not_count() {
    assert_eq!(
        kind_of("[mcp]\nurl = \"https://vcon.example.com\"\n"),
        Some(Kind::Server),
        "only top-level keys decide; mcp is a server table"
    );
}

// wrong_kind

#[test]
fn a_client_file_wanted_as_server_file_names_both_kinds() {
    assert_eq!(
        wrong_kind(Path::new("client.toml"), CLIENT, Kind::Server).as_deref(),
        Some(
            "client.toml is a client file (it has url, key_file), not the server \
             configuration file --config names (listen, tls, data_dir, master_key); \
             mcp and tui read a client file, with --client"
        ),
        "the kind it is, by its keys, and the kind wanted"
    );
}

#[test]
fn a_server_file_wanted_as_client_file_names_both_kinds() {
    assert_eq!(
        wrong_kind(Path::new("server.toml"), SERVER, Kind::Client).as_deref(),
        Some(
            "server.toml is a server configuration file (it has listen, tls, data_dir, \
             master_key), not a client file (url, key_file, ca, tls_profile, allow_classical_tls); the other commands \
             read it, with --config"
        ),
        "the kind it is, by its keys, and the kind wanted"
    );
}

#[test]
fn the_keys_named_are_in_the_kinds_order_not_the_files() {
    let text = "key_file = \"t\"\nca = \"c\"\nurl = \"https://vcon.example.com\"\n";
    let refusal = wrong_kind(Path::new("c.toml"), text, Kind::Server).expect("refused");
    assert!(
        refusal.contains("(it has url, key_file, ca)"),
        "url, key_file, ca: {refusal}"
    );
}

#[test]
fn only_the_kinds_own_keys_are_named() {
    let text = format!("{CLIENT}cafile = \"ca.pem\"\n");
    let refusal = wrong_kind(Path::new("c.toml"), &text, Kind::Server).expect("refused");
    assert!(
        refusal.contains("(it has url, key_file)") && !refusal.contains("cafile"),
        "a key of neither kind is not named: {refusal}"
    );
}

#[test]
fn a_file_of_the_kind_wanted_is_not_refused_here() {
    assert_eq!(
        wrong_kind(Path::new("c.toml"), CLIENT, Kind::Client),
        None,
        "client file wanted, client file given"
    );
    assert_eq!(
        wrong_kind(Path::new("s.toml"), SERVER, Kind::Server),
        None,
        "server file wanted, server file given"
    );
}

#[test]
fn a_file_of_neither_kind_is_not_refused_here() {
    assert_eq!(
        wrong_kind(Path::new("x.toml"), "[capture]\n", Kind::Server),
        None,
        "the parser's own error stands"
    );
    assert_eq!(
        wrong_kind(Path::new("x.toml"), "not toml [[[", Kind::Client),
        None,
        "the parser's own error stands"
    );
}

// choose: success

#[test]
fn a_server_command_reads_config() {
    assert_eq!(
        choose(&["tenant", "list"], Some(PathBuf::from("s.toml")), None),
        Ok(Chosen {
            file: PathBuf::from("s.toml"),
            kind: Kind::Server,
            warning: None,
        }),
        "--config, the server file, no warning"
    );
}

#[test]
fn mcp_reads_client() {
    assert_eq!(
        choose(&["mcp"], None, Some(PathBuf::from("c.toml"))),
        Ok(Chosen {
            file: PathBuf::from("c.toml"),
            kind: Kind::Client,
            warning: None,
        }),
        "--client, the client file, no warning"
    );
}

#[test]
fn tui_reads_client() {
    assert_eq!(
        choose(&["tui"], None, Some(PathBuf::from("c.toml"))).map(|c| (c.file, c.kind)),
        Ok((PathBuf::from("c.toml"), Kind::Client)),
        "--client, the client file"
    );
}

#[test]
fn config_on_mcp_is_the_client_file_with_one_warning() {
    assert_eq!(
        choose(&["mcp"], Some(PathBuf::from("c.toml")), None),
        Ok(Chosen {
            file: PathBuf::from("c.toml"),
            kind: Kind::Client,
            warning: Some("--config on mcp names the client file; use --client".to_owned()),
        }),
        "the old form still works, and says what to type"
    );
}

#[test]
fn config_on_tui_is_the_client_file_with_one_warning() {
    assert_eq!(
        choose(&["tui"], Some(PathBuf::from("c.toml")), None)
            .ok()
            .and_then(|c| c.warning),
        Some("--config on tui names the client file; use --client".to_owned()),
        "the warning names tui"
    );
}

// choose: failure

#[test]
fn a_server_command_without_config_names_the_flag() {
    assert_eq!(
        choose(&["tenant", "list"], None, None),
        Err(
            "`vcon-server tenant list` reads the server configuration file: add --config FILE"
                .to_owned()
        ),
        "names the command and the flag"
    );
}

#[test]
fn serve_without_config_names_the_flag() {
    assert_eq!(
        choose(&["serve"], None, None),
        Err(
            "`vcon-server serve` reads the server configuration file: add --config FILE".to_owned()
        ),
        "names serve"
    );
}

#[test]
fn mcp_without_a_file_names_client() {
    assert_eq!(
        choose(&["mcp"], None, None),
        Err("`vcon-server mcp` reads a client file: add --client FILE".to_owned()),
        "names --client, not --config"
    );
}

#[test]
fn tui_without_a_file_names_client() {
    assert_eq!(
        choose(&["tui"], None, None),
        Err("`vcon-server tui` reads a client file: add --client FILE".to_owned()),
        "names --client"
    );
}

#[test]
fn mcp_given_both_refuses_config() {
    assert_eq!(
        choose(
            &["mcp"],
            Some(PathBuf::from("s.toml")),
            Some(PathBuf::from("c.toml"))
        ),
        Err(
            "`vcon-server mcp` reads only the client file (--client); drop --config, \
             which names the server configuration file"
                .to_owned()
        ),
        "one file, one flag"
    );
}

#[test]
fn tui_given_both_refuses_config() {
    assert!(
        choose(
            &["tui"],
            Some(PathBuf::from("s.toml")),
            Some(PathBuf::from("c.toml"))
        )
        .is_err_and(|e| e.starts_with("`vcon-server tui` reads only the client file")),
        "one file, one flag"
    );
}

#[test]
fn a_server_command_given_a_client_flag_names_config() {
    assert_eq!(
        choose(&["check"], None, Some(PathBuf::from("c.toml"))),
        Err("`vcon-server check` reads the server configuration file: use --config FILE, not --client".to_owned()),
        "a client flag on a server command is refused"
    );
}

// misplaced_client

fn tree() -> clap::Command {
    clap::Command::new("vcon-server")
        .arg(clap::Arg::new("config").long("config").global(true))
        .subcommand(clap::Command::new("mcp").arg(clap::Arg::new("client").long("client")))
        .subcommand(clap::Command::new("tui").arg(clap::Arg::new("client").long("client")))
        .subcommand(
            clap::Command::new("tenant")
                .subcommand(clap::Command::new("list"))
                .subcommand(clap::Command::new("remove").arg(clap::Arg::new("id"))),
        )
}

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

const BEFORE: &str = "--client goes after mcp or tui: vcon-server mcp --client FILE";

#[test]
fn client_before_any_subcommand_says_where_it_goes() {
    assert_eq!(
        misplaced_client(&tree(), &args(&["--client", "c.toml", "mcp"])).as_deref(),
        Some(BEFORE),
        "--client first"
    );
}

#[test]
fn client_with_an_equals_sign_before_any_subcommand_says_where_it_goes() {
    assert_eq!(
        misplaced_client(&tree(), &args(&["--client=c.toml", "tui"])).as_deref(),
        Some(BEFORE),
        "--client=FILE first"
    );
}

#[test]
fn client_after_config_and_before_the_subcommand_says_where_it_goes() {
    assert_eq!(
        misplaced_client(&tree(), &args(&["--config", "mcp", "--client", "c", "mcp"])).as_deref(),
        Some(BEFORE),
        "a --config value that reads like a subcommand is a value"
    );
}

#[test]
fn client_after_a_server_command_names_config() {
    assert_eq!(
        misplaced_client(&tree(), &args(&["tenant", "list", "--client", "c.toml"])).as_deref(),
        Some(
            "`vcon-server tenant list` reads the server configuration file: use --config FILE, not --client"
        ),
        "the command's words, not its arguments"
    );
}

#[test]
fn an_argument_before_client_is_not_named_as_a_command() {
    assert_eq!(
        misplaced_client(
            &tree(),
            &args(&["--config=s.toml", "tenant", "remove", "t1", "--client", "c"])
        )
        .as_deref(),
        Some(
            "`vcon-server tenant remove` reads the server configuration file: use --config FILE, not --client"
        ),
        "t1 is the tenant's id"
    );
}

#[test]
fn client_after_mcp_or_tui_is_not_misplaced() {
    assert_eq!(
        misplaced_client(&tree(), &args(&["mcp", "--client", "c.toml"])),
        None,
        "mcp takes --client"
    );
    assert_eq!(
        misplaced_client(&tree(), &args(&["tui", "--client=c.toml"])),
        None,
        "tui takes --client"
    );
}

#[test]
fn no_client_is_not_misplaced() {
    assert_eq!(
        misplaced_client(&tree(), &args(&["tenant", "list", "--colour"])),
        None,
        "another unknown flag keeps clap's error"
    );
}

#[test]
fn a_value_named_client_is_not_the_flag() {
    assert_eq!(
        misplaced_client(&tree(), &args(&["--config", "--client", "tenant", "list"])),
        None,
        "the value of --config"
    );
}

// repeated_config

const TWICE: &str = "--config is given twice: give the server configuration file once";

#[test]
fn config_before_and_after_the_subcommand_is_given_twice() {
    assert_eq!(
        repeated_config(&args(&[
            "--config", "a.toml", "check", "--config", "b.toml"
        ]))
        .as_deref(),
        Some(TWICE),
        "clap would keep the last one without a word"
    );
}

#[test]
fn config_twice_with_equals_signs_is_given_twice() {
    assert_eq!(
        repeated_config(&args(&[
            "--config=a.toml",
            "tenant",
            "list",
            "--config=b.toml"
        ]))
        .as_deref(),
        Some(TWICE),
        "both forms count"
    );
}

#[test]
fn config_once_is_not_given_twice() {
    assert_eq!(
        repeated_config(&args(&["tenant", "list", "--config", "a.toml"])),
        None,
        "once, after"
    );
    assert_eq!(
        repeated_config(&args(&["--config=a.toml", "check"])),
        None,
        "once, before"
    );
}

#[test]
fn a_config_value_that_reads_like_the_flag_counts_once() {
    assert_eq!(
        repeated_config(&args(&["--config", "--config", "check"])),
        None,
        "the second word is the file's name"
    );
}

#[test]
fn config_after_a_double_dash_is_not_the_flag() {
    assert_eq!(
        repeated_config(&args(&["--config", "a.toml", "backup", "--", "--config"])),
        None,
        "after --, a word is an argument"
    );
}

// The key lists against the parsers they describe.

/// The keys serde names as expected when `text`'s parser meets the unknown
/// key `no_such_key`.
fn expected_keys(error: &str) -> Vec<String> {
    let list = error
        .split("expected one of ")
        .nth(1)
        .unwrap_or_else(|| panic!("serde lists the keys: {error}"));
    list.split(',')
        .map(|k| {
            k.trim()
                .trim_matches('`')
                .trim_end_matches(['\n', '`'])
                .to_owned()
        })
        .map(|k| k.split('`').next().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn the_server_keys_are_every_key_the_configuration_takes() {
    let error = crate::config::parse("no_such_key = 1\n")
        .expect_err("an unknown key")
        .0;
    assert_eq!(
        expected_keys(&error),
        crate::config::SERVER_KEYS.to_vec(),
        "config::SERVER_KEYS is the top level of config::parse"
    );
}

#[test]
fn the_client_keys_are_every_key_the_client_file_takes() {
    let error = crate::mcp::stdio::parse_client("no_such_key = 1\n")
        .expect_err("an unknown key")
        .0;
    assert_eq!(
        expected_keys(&error),
        crate::mcp::stdio::CLIENT_KEYS.to_vec(),
        "stdio::CLIENT_KEYS is the top level of parse_client"
    );
}

#[test]
fn the_required_server_keys_are_each_required() {
    assert!(
        !crate::config::REQUIRED_SERVER_KEYS.is_empty(),
        "the list names the required keys"
    );
    for key in crate::config::REQUIRED_SERVER_KEYS {
        let text: String = SERVER
            .split_inclusive('\n')
            .filter(|line| {
                !line.starts_with(&format!("{key} ")) && !line.starts_with(&format!("[{key}]"))
            })
            .filter(|line| *key != "tls" || !(line.starts_with("cert") || line.starts_with("key ")))
            .collect();
        let error = crate::config::parse(&text)
            .expect_err("a required key missing")
            .0;
        assert!(
            error.contains(&format!("missing field `{key}`")),
            "{key} is required: {error}"
        );
    }
}
