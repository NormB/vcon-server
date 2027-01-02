// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The commands of the page website/content/docs/vcon-client.md, run from top
//! to bottom in one shell against a real server; each prints what the page
//! shows. The page's exit codes are those of `--help` and of the README's
//! example.

mod common;

use std::process::Command;

use common::{Server, program};

fn page() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../website/content/docs/vcon-client.md"
    );
    std::fs::read_to_string(path).expect("the page")
}

/// One command block of the page, and the output shown after it.
#[derive(Debug, PartialEq)]
struct Step {
    code: String,
    shown: Option<String>,
}

/// The `sh` blocks of `page` that no marker skips.
fn steps(page: &str) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    let mut skip = false;
    let mut lines = page.lines();
    while let Some(line) = lines.next() {
        let text = line.trim_start();
        let indent = line.len() - text.len();
        if text.starts_with("<!-- page-test: skip ") {
            skip = true;
        }
        let Some(kind) = text.strip_prefix("```") else {
            continue;
        };
        let block: String = lines
            .by_ref()
            .take_while(|line| line.trim_start() != "```")
            .map(|line| format!("{}\n", line.get(indent..).unwrap_or_default()))
            .collect();
        match kind {
            "sh" if !std::mem::take(&mut skip) => steps.push(Step {
                code: block,
                shown: None,
            }),
            "text" => steps.last_mut().expect("a step before it").shown = Some(block),
            _ => {}
        }
    }
    steps
}

#[test]
fn each_command_prints_what_the_page_shows() {
    let server = Server::start();
    let home = server.path("home");
    std::fs::create_dir(&home).expect("made");
    let bin = std::path::Path::new(env!("CARGO_BIN_EXE_vcon-client"));
    let steps = steps(&page());
    assert!(steps.len() >= 7, "the page's steps: {}", steps.len());
    let mut script = "set -euo pipefail\n".to_owned();
    for (at, step) in steps.iter().enumerate() {
        script.push_str(&step.code);
        // The step that a person does with an editor.
        if step.code.contains("chmod 600") {
            script.push_str("cat \"$TOKEN_FILE\" > ~/.config/vcon-client/client.token\n");
        }
        script.push_str(&format!("echo '== end of step {at}'\n"));
    }
    let ca = server.path("ca.pem").display().to_string();
    let script = script
        .replace("https://vcon.example.com:8443", &server.url())
        .replace("/usr/local/share/vcon-server/ca.pem", &ca);
    let path = std::env::var("PATH").expect("a path");
    let bin = bin.parent().expect("a folder").display();
    let output = Command::new("bash")
        .args(["-c", &script])
        .current_dir(&home)
        .env("HOME", &home)
        .env("TOKEN_FILE", server.path("client.token"))
        .env("PATH", format!("{bin}:{path}"))
        .output()
        .expect("bash runs");
    let printed = String::from_utf8(output.stdout).expect("text");
    assert!(
        output.status.success(),
        "every step ends well; printed so far:\n{printed}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut rest = printed.as_str();
    for (at, step) in steps.iter().enumerate() {
        let (this, after) = rest
            .split_once(&format!("== end of step {at}\n"))
            .expect("each step ends");
        assert_eq!(
            this,
            step.shown.as_deref().unwrap_or_default(),
            "what the page shows for:\n{}",
            step.code
        );
        rest = after;
    }
}

#[test]
fn the_page_and_the_help_list_the_same_exit_codes() {
    let page = page();
    let table = page
        .split("## Exit codes\n")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("the section");
    let on_page: Vec<&str> = table
        .lines()
        .filter_map(|line| line.strip_prefix("| ")?.split(" |").next())
        .filter(|cell| cell.parse::<u8>().is_ok())
        .collect();
    let help = program().arg("--help").output().expect("it runs");
    let help = String::from_utf8(help.stdout).expect("text");
    let in_help: Vec<&str> = help
        .split("Exit status:\n")
        .nth(1)
        .expect("the list")
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|word| word.parse::<u8>().is_ok())
        .collect();
    assert_eq!(on_page, in_help, "the same codes in the same order");
    assert_eq!(on_page.len(), 11, "0 to 10");
}

#[test]
fn the_reader_takes_each_block_with_its_output_and_skips_the_marked_ones() {
    let text = "a\n```sh\none\n```\n\n```text\nout\n```\n  <!-- page-test: skip why -->\n  \
                ```sh\n  two\n  ```\n- x\n  ```sh\n  three\n    in\n  ```\n";
    assert_eq!(
        steps(text),
        [
            Step {
                code: "one\n".to_owned(),
                shown: Some("out\n".to_owned())
            },
            Step {
                code: "three\n  in\n".to_owned(),
                shown: None
            }
        ],
        "indented blocks lose their indent"
    );
}
